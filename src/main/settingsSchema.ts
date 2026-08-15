import { defaultCounterModes, sanitizeCounterModes } from './hs/specialCounters';
import {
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

/** set-setting 白名单：AppSettings 全键 → 校验类别（Record 保证键增删时编译期报错） */
export type SettingKind = 'lang' | 'bool' | 'num' | 'str' | 'pos' | 'size' | 'bounds' | 'counterModes';

export const SETTING_SCHEMA: Record<keyof AppSettings, SettingKind> = {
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
  autoDetectDeck: 'bool',
  hsPath: 'str',
  overlayPosDeck: 'pos',
  overlayPosOpp: 'pos',
  overlayPosBg: 'pos',
  overlayPosArena: 'pos',
  overlayPosHandMarks: 'pos',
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
  obsEnabled: 'bool',
  obsUrl: 'str',
  obsPassword: 'str',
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
  memoryReaderEnabled: 'bool',
  streamerMode: 'bool',
  streamerMaskAlways: 'bool',
  overlayPosStreamerMask: 'pos',
  overlayPosStreamerMaskBg: 'pos',
};

export const MAX_SETTING_STR_LEN = 4096;
export const MAX_SETTING_NUM = 1e9;

function finiteNum(v: unknown): number | undefined {
  return typeof v === 'number' && Number.isFinite(v) && Math.abs(v) <= MAX_SETTING_NUM
    ? v
    : undefined;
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
        v = finiteNum(value);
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
                    : typeof value === 'string' && value.length <= MAX_SETTING_STR_LEN
                      ? value
                      : undefined;
        break;
      case 'pos': {
        const o = value as { x?: unknown; y?: unknown } | null;
        const x = finiteNum(o?.x);
        const y = finiteNum(o?.y);
        v = x !== undefined && y !== undefined ? { x, y } : undefined;
        break;
      }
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

export const SETTINGS_OBS_SYNC_KEYS = ['obsEnabled', 'obsUrl', 'obsPassword'] as const;
export const SETTINGS_TWITCH_SYNC_KEYS = ['twitchEnabled', 'twitchChannel', 'twitchNick', 'twitchOauth'] as const;
export const SETTINGS_HTTP_OVERLAY_SYNC_KEYS = ['httpOverlayEnabled', 'httpOverlayPort'] as const;
export const SETTINGS_CLOUD_SYNC_KEYS = [
  'cloudStatsEnabled',
  'constructedRank',
  'constructedTime',
  'bgMmrSlice',
  'bgTimeSlice',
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
