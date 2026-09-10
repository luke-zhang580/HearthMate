import { sanitizeCounterModes } from './hs/specialCounters';
import {
  parseArenaTimeSlice,
  parseBgMmrSlice,
  parseBgTimeSlice,
  parseConstructedRank,
  parseConstructedTime,
} from './cloudSlices';
import type { AppSettings } from './types';
import * as path from 'node:path';

/**
 * 设置补丁净化（set-setting IPC 白名单）。
 *
 * 独立成模块以便单测：**不得 import electron**（Node 纯逻辑，测试直接跑）。
 */

/**
 * 渲染进程看到的密钥占位符；IPC 写入时同值会被丢弃，防止占位符回写覆盖真实密钥。
 * 取六个 U+2022（'••••••'）：正常用户几乎不可能把它当真实密码输入，避免与
 * 曾经的 '***' 这类常见掩码字符串碰撞（用户真输 '***' 会被误丢弃）。
 */
export const SECRET_PLACEHOLDER = '••••••';

/**
 * set-setting 白名单：AppSettings 全键 → 校验类别（Record 保证键增删时编译期报错）。
 * 位置类拆成两种语义（O-12）：posPx = 像素坐标（任意有限数）；posRatio = 屏幕比例，
 * 只接受 0≤x,y≤1 或哨兵 (-1,-1)，越界拒收而非透传。
 */
export type SettingKind =
  | 'lang'
  | 'bool'
  | 'num'
  | 'str'
  | 'posPx'
  | 'posRatio'
  | 'size'
  | 'bounds'
  | 'counterModes'
  | 'version';

export const SETTING_SCHEMA = {
  lang: 'lang',
  overlayEnabled: 'bool',
  overlayPreview: 'bool',
  overlayScale: 'num',
  overlayOpacity: 'num',
  overlayFontScale: 'num',
  clickThroughLocked: 'bool',
  showOpponentPanel: 'bool',
  showSecrets: 'bool',
  showOppHand: 'bool',
  showOppHandMarks: 'bool',
  showCounters: 'bool',
  counterModes: 'counterModes',
  showGrave: 'bool',
  showTimer: 'bool',
  showOppDeckGuess: 'bool',
  showEffects: 'bool',
  showPlayOrder: 'bool',
  showBgPanel: 'bool',
  showBgSim: 'bool',
  showDiscover: 'bool',
  showSession: 'bool',
  autoDetectDeck: 'bool',
  hsPath: 'str',
  overlayPosDeck: 'posPx',
  overlayPosOpp: 'posPx',
  overlayPosBg: 'posPx',
  overlayPosArena: 'posPx',
  overlayPosHandMarks: 'posPx',
  overlaySizeDeck: 'size',
  overlaySizeOpp: 'size',
  notifyTurnFlash: 'bool',
  hotkeyToggleOverlay: 'str',
  minimizeToTray: 'bool',
  autoLaunch: 'bool',
  clipboardWatch: 'bool',
  checkUpdates: 'bool',
  recordFriendlyMatches: 'bool',
  extraWindows: 'bool',
  extraWinDeckBounds: 'bounds',
  extraWinOppBounds: 'bounds',
  extraWinBgBounds: 'bounds',
  extraWinArenaBounds: 'bounds',
  obsEnabled: 'bool',
  obsUrl: 'str',
  obsPassword: 'str',
  obsAllowRemote: 'bool',
  turnSound: 'bool',
  turnSoundVolume: 'num',
  twitchEnabled: 'bool',
  twitchChannel: 'str',
  twitchNick: 'str',
  twitchOauth: 'str',
  httpOverlayEnabled: 'bool',
  httpOverlayPort: 'num',
  cloudStatsEnabled: 'bool',
  constructedRank: 'str',
  constructedTime: 'str',
  bgMmrSlice: 'str',
  bgTimeSlice: 'str',
  arenaTimeSlice: 'str',
  memoryReaderEnabled: 'bool',
  streamerMode: 'bool',
  streamerMaskAlways: 'bool',
  overlayPosStreamerMask: 'posRatio',
  overlayPosStreamerMaskBg: 'posRatio',
  settingsVersion: 'version',
} as const satisfies Record<keyof AppSettings, SettingKind>;

export const MAX_SETTING_STR_LEN = 4096;
export const MAX_SETTING_NUM = 1e9;

/** 比例位置：0≤x,y≤1，或整体哨兵 (-1,-1)；其余（含单边 -1、像素坐标误写）拒收 */
export function sanitizeRatioPos(value: unknown): { x: number; y: number } | undefined {
  const o = value as { x?: unknown; y?: unknown } | null;
  const x = finiteNum(o?.x);
  const y = finiteNum(o?.y);
  if (x === undefined || y === undefined) return undefined;
  if (x === -1 && y === -1) return { x, y };
  if (x < 0 || x > 1 || y < 0 || y > 1) return undefined;
  return { x, y };
}

function finiteNum(v: unknown): number | undefined {
  return typeof v === 'number' && Number.isFinite(v) && Math.abs(v) <= MAX_SETTING_NUM
    ? v
    : undefined;
}

/** SETTING_SCHEMA 里登记为 'num' 的键集合（下方 Record 强制每个 num 键都声明语义范围） */
export type NumSettingKey = {
  [K in keyof AppSettings]: (typeof SETTING_SCHEMA)[K] extends 'num' ? K : never;
}[keyof AppSettings];

export interface SettingNumRange {
  min: number;
  max: number;
  /** 端口等整数键：clamp 后再取整 */
  integer?: boolean;
}

/**
 * 数值设置的语义范围（P3-27），与 renderer/index.html 对应 input 的 min/max 对齐
 * （2026-08-15 核实：#set-scale 0.7-1.6 / #set-opacity 0.4-1 / #set-font-scale 0.85-1.3 /
 * #set-turn-volume 0.1-1 / #set-http-overlay-port 1024-65535）。
 * 越界的有限数 clamp 进范围而非拒绝：拒绝会静默回退默认值、丢掉用户/磁盘意图；
 * NaN / Infinity / 非数值仍整体丢弃（类型错误没有可挽救的意图）。
 */
export const SETTING_NUM_RANGES: Record<NumSettingKey, SettingNumRange> = {
  overlayScale: { min: 0.7, max: 1.6 },
  overlayOpacity: { min: 0.4, max: 1 },
  overlayFontScale: { min: 0.85, max: 1.3 },
  turnSoundVolume: { min: 0.1, max: 1 },
  httpOverlayPort: { min: 1024, max: 65535, integer: true },
};

/** 数值设置净化：有限数 clamp 进语义范围；类型错误 / 非有限数返回 undefined（丢弃） */
export function clampSettingNum(key: NumSettingKey, value: unknown): number | undefined {
  if (typeof value !== 'number' || !Number.isFinite(value)) return undefined;
  const range = SETTING_NUM_RANGES[key];
  const clamped = Math.min(range.max, Math.max(range.min, value));
  return range.integer ? Math.round(clamped) : clamped;
}

/** Hearthstone 安装目录仅允许本地盘符绝对路径；空串表示自动探测。 */
export function sanitizeHsPath(value: unknown): string | undefined {
  if (typeof value !== 'string' || value.length > MAX_SETTING_STR_LEN || value.includes('\0')) {
    return undefined;
  }
  const trimmed = value.trim();
  if (!trimmed) return '';
  // 显式拒绝 UNC、扩展长度/device 路径及 drive-relative（C:foo）。
  if (/^[\\/]{2}/.test(trimmed) || !/^[A-Za-z]:[\\/]/.test(trimmed)) return undefined;
  const normalized = path.win32.normalize(trimmed);
  return /^[A-Za-z]:\\/.test(normalized) && path.win32.isAbsolute(normalized)
    ? normalized
    : undefined;
}

/**
 * IPC 层设置补丁净化：未知键、类型不符、非有限数/超大数、超长字符串一律丢弃；
 * pos/size/bounds 只保留期望的数值字段（防持久化多余属性）。
 * 密钥字段若等于脱敏占位符 SECRET_PLACEHOLDER 也丢弃（设置页回显值防覆盖）。
 */
function sanitizeSettings(raw: unknown, dropSecretPlaceholders: boolean): Partial<AppSettings> {
  const out: Partial<AppSettings> = {};
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return out;
  for (const [key, value] of Object.entries(raw as Record<string, unknown>)) {
    if (!Object.prototype.hasOwnProperty.call(SETTING_SCHEMA, key)) continue;
    const k = key as keyof AppSettings;
    let v: unknown;
    switch (SETTING_SCHEMA[k]) {
      case 'lang':
        v = value === 'zh-CN' || value === 'en-US' ? value : undefined;
        break;
      case 'bool':
        v = typeof value === 'boolean' ? value : undefined;
        break;
      case 'num':
        // SETTING_SCHEMA[k]==='num' ⇒ k 必在 SETTING_NUM_RANGES（Record<NumSettingKey> 编译期保证）
        v = clampSettingNum(k as NumSettingKey, value);
        break;
      case 'str':
        v =
          k === 'hsPath'
            ? sanitizeHsPath(value)
            : k === 'constructedRank'
              ? parseConstructedRank(value)
              : k === 'constructedTime'
                ? parseConstructedTime(value)
                : k === 'bgMmrSlice'
                  ? parseBgMmrSlice(value)
                  : k === 'bgTimeSlice'
                    ? parseBgTimeSlice(value)
                    : k === 'arenaTimeSlice'
                      ? parseArenaTimeSlice(value)
                      : typeof value === 'string' && value.length <= MAX_SETTING_STR_LEN
                        ? value
                        : undefined;
        break;
      case 'posPx': {
        const o = value as { x?: unknown; y?: unknown } | null;
        const x = finiteNum(o?.x);
        const y = finiteNum(o?.y);
        v = x !== undefined && y !== undefined ? { x, y } : undefined;
        break;
      }
      case 'posRatio':
        v = sanitizeRatioPos(value);
        break;
      case 'size': {
        const o = value as { w?: unknown; h?: unknown } | null;
        const w = finiteNum(o?.w);
        const h = finiteNum(o?.h);
        v = w !== undefined && h !== undefined ? { w, h } : undefined;
        break;
      }
      case 'bounds': {
        const o = value as { x?: unknown; y?: unknown; w?: unknown; h?: unknown } | null;
        const x = finiteNum(o?.x);
        const y = finiteNum(o?.y);
        const w = finiteNum(o?.w);
        const h = finiteNum(o?.h);
        v =
          x !== undefined && y !== undefined && w !== undefined && h !== undefined
            ? { x, y, w, h }
            : undefined;
        break;
      }
      case 'counterModes':
        v = sanitizeCounterModes(value);
        break;
      case 'version':
        // 磁盘接受正整数版本；IPC 补丁一律丢弃，防止渲染进程改写迁移水位。
        v =
          !dropSecretPlaceholders &&
          typeof value === 'number' &&
          Number.isInteger(value) &&
          value >= 1 &&
          value <= MAX_SETTING_NUM
            ? value
            : undefined;
        break;
    }
    if (v === undefined) continue;
    if (
      dropSecretPlaceholders &&
      (k === 'obsPassword' || k === 'twitchOauth') &&
      v === SECRET_PLACEHOLDER
    ) {
      continue;
    }
    (out as Record<string, unknown>)[k] = v;
  }
  return out;
}

export function sanitizeSettingsPatch(raw: unknown): Partial<AppSettings> {
  return sanitizeSettings(raw, true);
}

/** 磁盘设置加载使用完整值校验，但不套用 renderer 密钥占位符语义。 */
export function sanitizeStoredSettings(raw: unknown): Partial<AppSettings> {
  return sanitizeSettings(raw, false);
}

/** 广播给渲染进程的设置：密钥换成占位符，空密钥保持空串 */
export function redactSettings(s: AppSettings): AppSettings {
  return {
    ...s,
    obsPassword: s.obsPassword ? SECRET_PLACEHOLDER : '',
    twitchOauth: s.twitchOauth ? SECRET_PLACEHOLDER : '',
  };
}

/**
 * 悬浮层 / 独立面板窗口允许写入的设置键前缀（与 preload-overlay.ts 的过滤同口径）。
 * preload 过滤只是第一道门：主进程不信任 preload（P1-7 纵深），set-setting 对非主窗
 * 角色再按本白名单过滤一次，敏感键（密钥 / 集成开关 / memoryReaderEnabled 等）
 * 即使悬浮层渲染进程被攻破也写不进来。
 */
export const OVERLAY_SETTING_KEY_PREFIXES = ['overlayPos', 'overlaySize'] as const;

export function overlaySettingKeyWritable(key: string): boolean {
  return OVERLAY_SETTING_KEY_PREFIXES.some((prefix) => key.startsWith(prefix));
}

/** 非主窗角色的 set-setting 补丁：只保留悬浮层可写键，其余静默丢弃（与 preload 行为一致） */
export function restrictSettingsPatchToOverlayKeys(raw: unknown): Record<string, unknown> {
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return {};
  const out: Record<string, unknown> = {};
  for (const [key, value] of Object.entries(raw as Record<string, unknown>)) {
    if (overlaySettingKeyWritable(key)) out[key] = value;
  }
  return out;
}

/** Portable 安装用 PORTABLE_EXECUTABLE_FILE 登记开机自启，避免指向临时解压目录 */
export function autoLaunchLoginSettings(
  autoLaunch: boolean,
  portableExe: string | undefined,
): { openAtLogin: boolean; path?: string } {
  const exe = portableExe?.trim();
  return {
    openAtLogin: !!autoLaunch,
    ...(exe ? { path: exe } : {}),
  };
}

export const SETTINGS_OBS_SYNC_KEYS = [
  'obsEnabled',
  'obsUrl',
  'obsPassword',
  // A-18：opt-in 开关改了也必须重配客户端，否则要重启才生效
  'obsAllowRemote',
] as const;
export const SETTINGS_TWITCH_SYNC_KEYS = [
  'twitchEnabled',
  'twitchChannel',
  'twitchNick',
  'twitchOauth',
] as const;
export const SETTINGS_HTTP_OVERLAY_SYNC_KEYS = ['httpOverlayEnabled', 'httpOverlayPort'] as const;
export const SETTINGS_CLOUD_SYNC_KEYS = [
  'cloudStatsEnabled',
  'constructedRank',
  'constructedTime',
  'bgMmrSlice',
  'bgTimeSlice',
  'arenaTimeSlice',
] as const;

export function settingsPatchHasAny(patch: object, keys: readonly string[]): boolean {
  return keys.some((k) => k in patch);
}

export function settingsPatchHasKey(patch: object, key: string): boolean {
  return key in patch;
}

export function settingsPatchHotkeyChanged(
  patch: { hotkeyToggleOverlay?: unknown },
  prevHotkey: unknown,
): boolean {
  return 'hotkeyToggleOverlay' in patch && patch.hotkeyToggleOverlay !== prevHotkey;
}

export function settingsPatchShouldScheduleUpdates(patch: { checkUpdates?: unknown }): boolean {
  return 'checkUpdates' in patch && !!patch.checkUpdates;
}

export function settingsPatchEmpty(patch: object): boolean {
  return Object.keys(patch).length === 0;
}

/** 打开主播模式必须立刻推脱敏快照，不能走 80ms 合并 */
export function settingsPatchStreamerFlush(patch: { streamerMode?: unknown }): boolean {
  return patch.streamerMode === true;
}
