/**
 * 实验性只读内存侧车管理器（unityspy 风格）。
 * 默认开启；启用后 spawn sidecar/HmReader.exe，解析 stdout JSON 行。
 * 不注入、不修改游戏；找不到 exe / 编译失败时写 state.error 并降级，不弹窗。
 */
import { spawn, type ChildProcessWithoutNullStreams } from 'node:child_process';
import { createHash } from 'node:crypto';
import * as fs from 'node:fs';
import * as path from 'node:path';
import {
  isArenaCardId,
  parseArenaDraftChoices,
  parseArenaDraftPackages,
  parseArenaPackagePopup,
} from './arenaPickScore';
import { parseMemRaceInts } from '../shared/bgTribes.js';
import type { RankDetail, RankMedal } from '../shared/types.js';
import { powershellExePath, windowsSystem32Path } from './hsPath';

export interface MemReaderState {
  attached: boolean;
  scene?: number;
  rank?: string;
  bgRating?: number;
  /** 竞技场当前三选一（仅内存读到恰好 3 张时） */
  arenaChoices?: string[];
  /** 与三选一对齐的礼包子卡（Firestone PackageCardIds） */
  arenaPackages?: string[][];
  /** 礼包弹层当前列表（Firestone ArenaPackageCardOptions） */
  arenaPackagePopup?: string[];
  /**
   * Firestone ReadArenaDeck：DraftManager.m_*DraftDeck.m_slots。
   * 某键存在表示本轮成功读到该对象（slots 可为空）；缺键表示未读到，不得覆盖旧权威牌集。
   */
  arenaDecks?: {
    draft?: { cardId: string; count: number }[];
    undergroundDraft?: { cardId: string; count: number }[];
    undergroundRedraft?: { cardId: string; count: number }[];
  };
  /** DraftManager.m_undergroundActive */
  arenaUndergroundActive?: boolean;
  /** 炉石窗口当前悬停卡 */
  hoverCardId?: string;
  /** 内存读到的商店 cardId */
  bgShop?: string[];
  /** 内存读到的本局可用部落（已映射种族名） */
  bgRaces?: string[];
  /**
   * 协议 v2 §3 的炉石窗口快照（物理像素、屏幕坐标）。
   * 侧车只在几何/前台/最小化/模式变化时上报，因此帧间按上一帧沿用（见 mergeSidecarFrame）。
   */
  hsWindow?: SidecarHsWindow;
  rankDetail?: RankDetail;
  /** 侧车不可用 / 编译失败 / 放弃重启时供状态页展示 */
  error?: string;
  /** 握手上报：侧车自身版本；老侧车（无握手行）缺省 */
  sidecarVersion?: string;
  /** 握手上报：侧车内置 Unity/Mono 偏移方案版本（如 "unity2019-22/v1"）；老侧车缺省 */
  offsetsSchema?: string;
  /** 握手上报：侧车声明的读取能力（如 scene/rank/bgRating/arenaDraft）；老侧车缺省 */
  capabilities?: string[];
  /** 握手上报：侧车实现（rust / 旧 C# 缺省）与偏移表来源；仅诊断用 */
  sidecarImpl?: string;
  offsetsSource?: string;
  /**
   * 侧车诊断：连续多次轮询 attached 但关键读取（scene/rank/bgRating/arenaDraft）全空，
   * 疑似偏移方案与当前游戏版本不匹配——UI 可据此提示「等待适配」。
   * 只加信息不改行为（fail-safe）；任一关键字段恢复后自动清除。
   */
  offsetsSuspect?: boolean;
  /** A-01 影响度量（低频快照）；由 withArenaDeckFrameStats 在 buildState 挂上 */
  arenaDeckFrameStats?: ArenaDeckFrameStats;
}

/** 把影响度量快照挂到侧车状态上；无数据时原样返回同一引用 */
export function withArenaDeckFrameStats(
  st: MemReaderState,
  stats: ArenaDeckFrameStats | undefined,
): MemReaderState {
  if (!stats || !Object.keys(stats).length) return st;
  return { ...st, arenaDeckFrameStats: stats };
}

/**
 * 下发到渲染层的侧车快照：窗口信息另走 `hs.hsWindow`（已转 DIP），
 * 这里不再重复带一份物理像素副本——否则同一矩形在 state 里存两遍，指纹也多一处抖动源。
 */
export function memStateForWire(st: MemReaderState): MemReaderState {
  if (!st.hsWindow) return st;
  const out: MemReaderState = { ...st };
  delete out.hsWindow;
  return out;
}

export function memoryReaderStateOrDetached(
  current: MemReaderState | null | undefined,
): MemReaderState {
  return current ?? { attached: false };
}

/** 侧车 JSON 行里的段位原始形状：与共享 RankMedal 同键，但允许 null（medalFromRaw 归一） */
type RankMedalRaw = { [K in keyof RankMedal]?: RankMedal[K] | null };

export interface SidecarLine {
  ok?: boolean;
  err?: string;
  /** 握手行标记：新版侧车启动时的首行输出；老侧车没有这一行 */
  hello?: boolean;
  /** 握手：侧车自身版本（运行时未校验类型，解析时再验证） */
  sidecarVersion?: unknown;
  /** 握手：偏移方案版本 */
  offsetsSchema?: unknown;
  /** 握手：能力清单 */
  capabilities?: unknown;
  /** 握手：侧车实现（协议 v2 §2） */
  impl?: unknown;
  /** 握手：偏移表来源（协议 v2 §2） */
  offsetsSource?: unknown;
  /** 一次性诊断（如 "offsets-suspect"）；只加信息不改行为 */
  diag?: unknown;
  attached?: boolean;
  pid?: number | null;
  module?: string | null;
  assemblies?: number;
  assemblyCSharp?: boolean;
  scene?: number;
  rank?: {
    standard?: RankMedalRaw;
    wild?: RankMedalRaw;
  };
  bgRating?: number;
  arenaChoices?: unknown;
  arenaDraft?: {
    choices?: unknown;
    packages?: unknown;
    packagePopup?: unknown;
    undergroundActive?: unknown;
    decks?: {
      draft?: unknown;
      undergroundDraft?: unknown;
      undergroundRedraft?: unknown;
    };
  };
  hoverCard?: unknown;
  bgShop?: unknown;
  bgRaces?: unknown;
  /** 协议 v2 §3 新增：炉石窗口矩形 / 前台 / 最小化 / 显示模式 */
  hsWindow?: unknown;
}

/** 解析侧车 stdout 的一行 JSON（纯函数，便于单测） */
export function parseSidecarLine(line: string): SidecarLine | null {
  const t = String(line ?? '').trim();
  if (!t || t[0] !== '{') return null;
  try {
    const j = JSON.parse(t) as SidecarLine;
    if (j && typeof j === 'object') return j;
  } catch {
    /* 非 JSON 行忽略 */
  }
  return null;
}

/** 侧车诊断值：连续多次轮询 attached 但关键读取全空（疑似偏移不匹配） */
const DIAG_OFFSETS_SUSPECT = 'offsets-suspect';

interface SidecarHandshake {
  sidecarVersion?: string;
  offsetsSchema?: string;
  capabilities?: string[];
  /** 协议 v2 §2 新增：侧车实现（"rust" / 旧 C# 缺省） */
  impl?: string;
  /** 协议 v2 §2 新增：偏移表来源（embedded / file:<path>） */
  offsetsSource?: string;
}

/**
 * 解析握手行（新版侧车启动首行，hello:true）；非握手行返回 null。
 * 老侧车没有握手行——所有字段可选，缺失时上层保持 undefined，行为与旧协议完全一致。
 * 字段做类型与长度校验：畸形值单独忽略，不影响其余字段。
 */
export function parseSidecarHandshake(line: SidecarLine): SidecarHandshake | null {
  if (line.hello !== true) return null;
  const hs: SidecarHandshake = {};
  if (
    typeof line.sidecarVersion === 'string' &&
    line.sidecarVersion.length > 0 &&
    line.sidecarVersion.length <= 64
  ) {
    hs.sidecarVersion = line.sidecarVersion;
  }
  if (
    typeof line.offsetsSchema === 'string' &&
    line.offsetsSchema.length > 0 &&
    line.offsetsSchema.length <= 64
  ) {
    hs.offsetsSchema = line.offsetsSchema;
  }
  if (Array.isArray(line.capabilities)) {
    const caps = line.capabilities
      .filter((c): c is string => typeof c === 'string' && c.length > 0 && c.length <= 32)
      .slice(0, 16);
    if (caps.length > 0) hs.capabilities = caps;
  }
  if (typeof line.impl === 'string' && line.impl.length > 0 && line.impl.length <= 32) {
    hs.impl = line.impl;
  }
  if (
    typeof line.offsetsSource === 'string' &&
    line.offsetsSource.length > 0 &&
    line.offsetsSource.length <= 260
  ) {
    hs.offsetsSource = line.offsetsSource;
  }
  return hs;
}

/** 当前侧车偏移方案族；hello 行必须落在此前缀下，否则视为协议不兼容 */
const SIDECAR_OFFSETS_FAMILY = 'unity2019-22/';

export function sidecarHandshakeCompatible(hs: SidecarHandshake): boolean {
  return (
    typeof hs.offsetsSchema === 'string' && hs.offsetsSchema.startsWith(SIDECAR_OFFSETS_FAMILY)
  );
}

/** 快照是否带任一关键读取字段（scene/rank/bgRating/arenaChoices）——用于撤销偏移疑点 */
export function memStateHasCriticalData(st: MemReaderState): boolean {
  return (
    st.scene !== undefined ||
    st.rank !== undefined ||
    st.bgRating !== undefined ||
    st.arenaChoices !== undefined ||
    st.arenaPackagePopup !== undefined ||
    st.arenaDecks !== undefined
  );
}

/* ────────────────── 协议 v2 §3-4：炉石窗口跟踪（hsWindow） ────────────────── */

/** 侧车上报的矩形：物理像素、屏幕坐标 */
interface SidecarRect {
  x: number;
  y: number;
  w: number;
  h: number;
}

/** MonitorFromWindow 的 rcMonitor + rcWork */
interface SidecarMonitorRect extends SidecarRect {
  workX: number;
  workY: number;
  workW: number;
  workH: number;
}

const HS_WINDOW_MODES = ['windowed', 'borderless', 'fullscreen', 'unknown'] as const;
type HsWindowMode = (typeof HS_WINDOW_MODES)[number];

export interface SidecarHsWindow {
  present: boolean;
  pid?: number;
  hwnd?: string;
  frame?: SidecarRect;
  client?: SidecarRect;
  monitor?: SidecarMonitorRect;
  dpi?: number;
  foreground?: boolean;
  minimized?: boolean;
  mode?: HsWindowMode;
  ts?: number;
}

/** 协议 v2 §4 的范围校验：坐标 ±32768、尺寸 ≤16384、dpi 48–480 */
const HS_WINDOW_MAX_COORD = 32768;
const HS_WINDOW_MAX_SIZE = 16384;
const HS_WINDOW_MIN_DPI = 48;
const HS_WINDOW_MAX_DPI = 480;

function hsCoordOk(v: unknown): v is number {
  return typeof v === 'number' && Number.isFinite(v) && Math.abs(v) <= HS_WINDOW_MAX_COORD;
}

function hsSizeOk(v: unknown): v is number {
  return typeof v === 'number' && Number.isFinite(v) && v >= 0 && v <= HS_WINDOW_MAX_SIZE;
}

/** 单个矩形：四个字段必须齐备且在范围内，否则 undefined（调用方按「整字段丢弃」处理） */
export function parseSidecarRect(raw: unknown): SidecarRect | undefined {
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return undefined;
  const r = raw as Record<string, unknown>;
  if (!hsCoordOk(r.x) || !hsCoordOk(r.y) || !hsSizeOk(r.w) || !hsSizeOk(r.h)) return undefined;
  return { x: Math.round(r.x), y: Math.round(r.y), w: Math.round(r.w), h: Math.round(r.h) };
}

export function parseSidecarMonitorRect(raw: unknown): SidecarMonitorRect | undefined {
  const base = parseSidecarRect(raw);
  if (!base) return undefined;
  const r = raw as Record<string, unknown>;
  if (!hsCoordOk(r.workX) || !hsCoordOk(r.workY) || !hsSizeOk(r.workW) || !hsSizeOk(r.workH)) {
    return undefined;
  }
  return {
    ...base,
    workX: Math.round(r.workX),
    workY: Math.round(r.workY),
    workW: Math.round(r.workW),
    workH: Math.round(r.workH),
  };
}

/**
 * 解析协议 v2 §3 的 `hsWindow`。口径（§4）：**给了但非法 → 整个字段丢弃**（返回 undefined，
 * 调用方计 diag）；没给的可选子字段按「未知」缺省，不影响其余字段。
 * present=true 时 `client` 是跟窗的最小充分集，缺它等于跟不了窗，同样整字段丢弃。
 */
export function parseSidecarHsWindow(raw: unknown): SidecarHsWindow | undefined {
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return undefined;
  const src = raw as Record<string, unknown>;
  if (typeof src.present !== 'boolean') return undefined;
  if (!src.present) return { present: false };

  const client = parseSidecarRect(src.client);
  if (!client) return undefined;
  const out: SidecarHsWindow = { present: true, client };

  if (src.frame !== undefined) {
    const frame = parseSidecarRect(src.frame);
    if (!frame) return undefined;
    out.frame = frame;
  }
  if (src.monitor !== undefined) {
    const monitor = parseSidecarMonitorRect(src.monitor);
    if (!monitor) return undefined;
    out.monitor = monitor;
  }
  if (src.dpi !== undefined) {
    const dpi = src.dpi;
    if (
      typeof dpi !== 'number' ||
      !Number.isFinite(dpi) ||
      dpi < HS_WINDOW_MIN_DPI ||
      dpi > HS_WINDOW_MAX_DPI
    ) {
      return undefined;
    }
    out.dpi = Math.round(dpi);
  }
  if (src.foreground !== undefined) {
    if (typeof src.foreground !== 'boolean') return undefined;
    out.foreground = src.foreground;
  }
  if (src.minimized !== undefined) {
    if (typeof src.minimized !== 'boolean') return undefined;
    out.minimized = src.minimized;
  }
  if (src.mode !== undefined) {
    if (
      typeof src.mode !== 'string' ||
      !(HS_WINDOW_MODES as readonly string[]).includes(src.mode)
    ) {
      return undefined;
    }
    out.mode = src.mode as HsWindowMode;
  }
  if (src.pid !== undefined) {
    if (typeof src.pid !== 'number' || !Number.isFinite(src.pid) || src.pid < 0) return undefined;
    out.pid = Math.floor(src.pid);
  }
  if (src.hwnd !== undefined) {
    if (typeof src.hwnd !== 'string' || src.hwnd.length > 32) return undefined;
    out.hwnd = src.hwnd;
  }
  if (src.ts !== undefined) {
    if (typeof src.ts !== 'number' || !Number.isFinite(src.ts) || src.ts < 0) return undefined;
    out.ts = Math.floor(src.ts);
  }
  return out;
}

/** 握手 capabilities 是否声明跟窗能力（协议 v2 §2）；老侧车缺省 → false */
export function sidecarSupportsHsWindow(capabilities: readonly string[] | undefined): boolean {
  return !!capabilities?.includes('hsWindow');
}

/** v1 载荷键：帧里出现任一即为完整快照帧，否则是只带窗口的增量帧（协议 v2 §3 节奏） */
const SIDECAR_PAYLOAD_KEYS = [
  'scene',
  'rank',
  'bgRating',
  'arenaChoices',
  'arenaDraft',
  'hoverCard',
  'bgShop',
  'bgRaces',
] as const;

export function sidecarFrameIsWindowOnly(line: SidecarLine): boolean {
  if (line.hsWindow === undefined) return false;
  const src = line as unknown as Record<string, unknown>;
  return !SIDECAR_PAYLOAD_KEYS.some((k) => src[k] !== undefined);
}

/** 上一帧里属于「进程级元信息」而非快照内容的字段：合并增量帧时不能被带过来当快照 */
function stripSidecarMeta(st: MemReaderState): MemReaderState {
  const out: MemReaderState = { ...st };
  delete out.sidecarVersion;
  delete out.offsetsSchema;
  delete out.capabilities;
  delete out.sidecarImpl;
  delete out.offsetsSource;
  delete out.offsetsSuspect;
  delete out.arenaDeckFrameStats;
  delete out.error;
  return out;
}

/**
 * 帧 → 新快照。协议 v2 起窗口只在变化时上报，于是出现两类帧：
 * - 只带 hsWindow（+attached）的增量帧：不能当「其余字段全空」的完整快照把上一帧抹掉；
 * - 不带 hsWindow 的 v1 心跳帧：窗口信息沿用上一帧，否则 2 s 心跳会把跟窗信息清掉。
 */
export function mergeSidecarFrame(prev: MemReaderState, line: SidecarLine): MemReaderState {
  const next = lineToMemState(line);
  if (line.ok === false) return next;
  if (sidecarFrameIsWindowOnly(line)) {
    const merged = stripSidecarMeta(prev);
    merged.attached = typeof line.attached === 'boolean' ? line.attached : prev.attached;
    if (next.hsWindow) merged.hsWindow = next.hsWindow;
    return merged;
  }
  if (!next.hsWindow && prev.hsWindow) next.hsWindow = prev.hsWindow;
  return next;
}

/** 解析 Firestone 风格 slots：[{cardId,count}]；对象缺失返回 undefined（未读到）。 */
export function parseArenaDeckSlots(raw: unknown): { cardId: string; count: number }[] | undefined {
  if (raw == null || typeof raw !== 'object' || Array.isArray(raw)) return undefined;
  const slotsRaw = (raw as { slots?: unknown }).slots;
  if (!Array.isArray(slotsRaw)) return undefined;
  const out: { cardId: string; count: number }[] = [];
  for (const item of slotsRaw.slice(0, 40)) {
    if (!item || typeof item !== 'object' || Array.isArray(item)) continue;
    const cardId = (item as { cardId?: unknown }).cardId;
    const count = (item as { count?: unknown }).count;
    if (typeof cardId !== 'string' || !isArenaCardId(cardId)) continue;
    const n =
      typeof count === 'number' && Number.isFinite(count)
        ? Math.max(1, Math.min(30, Math.floor(count)))
        : 1;
    out.push({ cardId, count: n });
  }
  return out;
}

export function parseArenaDraftDecks(raw: unknown): MemReaderState['arenaDecks'] | undefined {
  if (raw == null || typeof raw !== 'object' || Array.isArray(raw)) return undefined;
  const src = raw as {
    draft?: unknown;
    undergroundDraft?: unknown;
    undergroundRedraft?: unknown;
  };
  const out: NonNullable<MemReaderState['arenaDecks']> = {};
  const draft = parseArenaDeckSlots(src.draft);
  const undergroundDraft = parseArenaDeckSlots(src.undergroundDraft);
  const undergroundRedraft = parseArenaDeckSlots(src.undergroundRedraft);
  if (draft) out.draft = draft;
  if (undergroundDraft) out.undergroundDraft = undergroundDraft;
  if (undergroundRedraft) out.undergroundRedraft = undergroundRedraft;
  return out.draft || out.undergroundDraft || out.undergroundRedraft ? out : undefined;
}

/**
 * 按 Firestone ReadArenaDeck 规则挑选当前权威 slots。
 * 模式已知时禁止跨普通/地下回退（宁可不写，避免错误模式牌集覆盖 ArenaStore）；
 * 仅模式未知时保留启发式回退。redraft 只在地下模式有意义，普通场不得吃 undergroundRedraft。
 */
export function pickArenaMemoryDeck(opts: {
  decks: MemReaderState['arenaDecks'] | undefined;
  undergroundActive?: boolean;
  redrafting?: boolean;
  mode?: 'normal' | 'underground' | '';
}): { cardId: string; count: number }[] | undefined {
  const decks = opts.decks;
  if (!decks) return undefined;
  // A-06：run.mode 是最高优先级（手选 / 对局 gameType 已定），侧车旗标只在模式未知时参与判断；
  // 否则陈旧的 undergroundActive=true 会把地下牌集写成普通 run 的权威牌集。
  const knownNormal = opts.mode === 'normal';
  const knownUnderground =
    opts.mode === 'underground' || (!opts.mode && opts.undergroundActive === true);

  if (knownNormal) {
    return decks.draft;
  }
  if (knownUnderground) {
    if (opts.redrafting && decks.undergroundRedraft) return decks.undergroundRedraft;
    if (decks.undergroundDraft) return decks.undergroundDraft;
    if (decks.undergroundRedraft) return decks.undergroundRedraft;
    return undefined;
  }

  if (opts.redrafting && decks.undergroundRedraft) return decks.undergroundRedraft;
  const ug = !opts.mode && !!decks.undergroundDraft && !decks.draft;
  if (ug) {
    if (decks.undergroundDraft) return decks.undergroundDraft;
    if (decks.undergroundRedraft) return decks.undergroundRedraft;
  }
  if (decks.draft) return decks.draft;
  if (decks.undergroundDraft) return decks.undergroundDraft;
  return decks.undergroundRedraft;
}

export function arenaDeckFingerprint(
  slots: readonly { cardId: string; count: number }[] | undefined,
): string {
  if (!slots?.length) return '';
  return slots.map((s) => `${s.cardId}x${s.count}`).join('|');
}

/* ---------- A-01：侧车权威牌集写入门禁 + 影响度量 ---------- */

type ArenaDeckFrameStat = { frames: number; firstTs: number; lastTs: number };
/** 键：`<run|noRun>/<none|empty|nonEmpty>/scene<n|?>`（有无进行中轮次 × 快照 × 侧车场景） */
export type ArenaDeckFrameStats = Record<string, ArenaDeckFrameStat>;

function arenaDeckFrameStatKey(opts: {
  hasRun: boolean;
  slots: 'none' | 'empty' | 'nonEmpty';
  scene: number | undefined;
}): string {
  return `${opts.hasRun ? 'run' : 'noRun'}/${opts.slots}/scene${opts.scene ?? '?'}`;
}

function noteArenaDeckFrame(
  stats: ArenaDeckFrameStats,
  key: string,
  now: number,
): ArenaDeckFrameStat {
  const cur = stats[key];
  if (cur) {
    cur.frames++;
    cur.lastTs = now;
    return cur;
  }
  const next: ArenaDeckFrameStat = { frames: 1, firstTs: now, lastTs: now };
  stats[key] = next;
  return next;
}

/** 汇总日志 / 状态页一行："run/nonEmpty/scene10×120 · noRun/empty/scene3×30" */
export function formatArenaDeckFrameStats(stats: ArenaDeckFrameStats | undefined): string {
  if (!stats) return '';
  return Object.entries(stats)
    .sort((a, b) => b[1].frames - a[1].frames)
    .map(([k, v]) => `${k}×${v.frames}`)
    .join(' · ');
}

/** 汇总日志节流：每 60 s 或键集合变化时打一条 */
export const ARENA_DECK_FRAME_LOG_MS = 60_000;

export function arenaDeckFrameStatsShouldLog(opts: {
  now: number;
  lastLogAt: number;
  keyCount: number;
  lastKeyCount: number;
}): boolean {
  return (
    opts.keyCount !== opts.lastKeyCount || opts.now - opts.lastLogAt >= ARENA_DECK_FRAME_LOG_MS
  );
}

/** applyMemoryArenaDeck 所需的 ArenaStore 子集（结构类型，便于测试与解耦）。 */
interface ArenaMemoryDeckStore {
  current():
    | {
        id: string;
        deck?: readonly { cardId: string; count: number }[];
        redrafting?: boolean;
        mode?: 'normal' | 'underground';
      }
    | undefined;
  applyAuthoritativeSlots(
    slots: readonly { cardId: string; count: number }[],
    opts?: { clearRedrafting?: boolean },
  ): boolean;
  setCurrentMode(mode: 'normal' | 'underground', matchTs?: number): boolean;
}

/** 进程内状态：上次写入指纹按 run 复位；stats 为影响度量。 */
export type ArenaMemoryDeckApplyState = {
  lastFp: string;
  lastRunId: string;
  stats: ArenaDeckFrameStats;
};

export function createArenaMemoryDeckApplyState(): ArenaMemoryDeckApplyState {
  return { lastFp: '', lastRunId: '', stats: {} };
}

/**
 * 侧车快照 → 当前 run 权威牌集（纯函数化的写入门禁，A-01 / A-04）：
 * - 无进行中轮次：只计数，直接返回，绝不建轮；
 * - 空 / 缺失 slots：只计数，不写（空快照的权威来源仍是 Arena.log OnChoicesAndContents）；
 * - 侧车 m_undergroundActive 只补写 run.mode 未知的进行中轮次，不覆盖手选 / 对局 gameType；
 * - 指纹按 run 复位：换轮后相同 slots 仍会写入。
 */
export function applyMemoryArenaDeck(opts: {
  store: ArenaMemoryDeckStore;
  mem: Pick<MemReaderState, 'arenaDecks' | 'arenaUndergroundActive' | 'scene'>;
  state: ArenaMemoryDeckApplyState;
  now: number;
}): { deckChanged: boolean; modeChanged: boolean; key?: string } {
  const { store, mem, state } = opts;
  if (!mem.arenaDecks && typeof mem.arenaUndergroundActive !== 'boolean') {
    return { deckChanged: false, modeChanged: false };
  }
  const run = store.current();
  let modeChanged = false;
  if (run && !run.mode && typeof mem.arenaUndergroundActive === 'boolean') {
    modeChanged = store.setCurrentMode(mem.arenaUndergroundActive ? 'underground' : 'normal');
  }
  if (!mem.arenaDecks) return { deckChanged: false, modeChanged };
  const slots = pickArenaMemoryDeck({
    decks: mem.arenaDecks,
    undergroundActive: mem.arenaUndergroundActive,
    redrafting: run?.redrafting,
    mode: run?.mode ?? '',
  });
  const key = arenaDeckFrameStatKey({
    hasRun: !!run,
    slots: !slots ? 'none' : slots.length ? 'nonEmpty' : 'empty',
    scene: mem.scene,
  });
  noteArenaDeckFrame(state.stats, key, opts.now);
  if (!run || !slots?.length) return { deckChanged: false, modeChanged, key };
  if (state.lastRunId !== run.id) {
    state.lastRunId = run.id;
    state.lastFp = '';
  }
  const fp = arenaDeckFingerprint(slots);
  if (fp === state.lastFp && arenaDeckFingerprint(run.deck) === fp) {
    return { deckChanged: false, modeChanged, key };
  }
  // 侧车是完整牌集来源：重抽期与非重抽期都整表替换（replace 默认 true，X-01），
  // 陈旧帧写错一次，下一帧正确快照即可纠正；合并只留给 Arena.log contains 快照。
  // 清 redrafting 只由 Arena.log finishContains 负责，避免陈旧侧车帧提前结束重抽。
  const changed = store.applyAuthoritativeSlots(slots, { clearRedrafting: false });
  if (changed) state.lastFp = fp;
  return { deckChanged: changed, modeChanged, key };
}

function medalFromRaw(m?: RankMedalRaw): RankMedal | undefined {
  if (!m) return undefined;
  const out: RankMedal = {};
  if (typeof m.league === 'number' && Number.isFinite(m.league)) out.league = Math.floor(m.league);
  if (typeof m.stars === 'number' && Number.isFinite(m.stars)) out.stars = Math.floor(m.stars);
  if (typeof m.legend === 'number' && Number.isFinite(m.legend) && m.legend > 0) {
    out.legend = Math.floor(m.legend);
  }
  return out.league != null || out.stars != null || out.legend != null ? out : undefined;
}

export function rankDetailFromLine(
  rank: SidecarLine['rank'],
): MemReaderState['rankDetail'] | undefined {
  if (!rank) return undefined;
  const standard = medalFromRaw(rank.standard);
  const wild = medalFromRaw(rank.wild);
  if (!standard && !wild) return undefined;
  return { ...(standard ? { standard } : {}), ...(wild ? { wild } : {}) };
}

export function rankForFormat(
  detail: MemReaderState['rankDetail'] | undefined,
  formatType: string | undefined,
): RankMedal | undefined {
  if (!detail) return undefined;
  if (formatType === 'FT_WILD') return detail.wild ?? detail.standard;
  return detail.standard ?? detail.wild;
}

function formatRank(rank: SidecarLine['rank']): string | undefined {
  if (!rank) return undefined;
  const parts: string[] = [];
  const fmt = (label: string, m?: RankMedalRaw) => {
    if (!m) return;
    if (m.legend != null && m.legend > 0) {
      parts.push(`${label}传奇#${m.legend}`);
    } else if (m.league != null || m.stars != null) {
      parts.push(`${label}段${m.league ?? '?'}★${m.stars ?? '?'}`);
    }
  };
  fmt('标准', rank.standard);
  fmt('狂野', rank.wild);
  return parts.length ? parts.join(' / ') : undefined;
}

/** 将侧车行转为 AppState.hs.memReader */
export function lineToMemState(line: SidecarLine): MemReaderState {
  if (line.ok === false) {
    return { attached: false, error: line.err || 'sidecar error' };
  }
  const st: MemReaderState = { attached: !!line.attached };
  if (typeof line.scene === 'number') st.scene = line.scene;
  const rank = formatRank(line.rank);
  if (rank) st.rank = rank;
  const rankDetail = rankDetailFromLine(line.rank);
  if (rankDetail) st.rankDetail = rankDetail;
  if (typeof line.bgRating === 'number') st.bgRating = line.bgRating;
  const choices = parseArenaDraftChoices(line.arenaDraft?.choices ?? line.arenaChoices);
  if (choices) st.arenaChoices = choices;
  const packages = parseArenaDraftPackages(line.arenaDraft?.packages);
  if (packages) st.arenaPackages = packages;
  const popup = parseArenaPackagePopup(line.arenaDraft?.packagePopup);
  if (popup) st.arenaPackagePopup = popup;
  if (line.arenaDraft?.undergroundActive === true) st.arenaUndergroundActive = true;
  else if (line.arenaDraft?.undergroundActive === false) st.arenaUndergroundActive = false;
  const decks = parseArenaDraftDecks(line.arenaDraft?.decks);
  if (decks) st.arenaDecks = decks;
  if (typeof line.hoverCard === 'string' && isArenaCardId(line.hoverCard)) {
    st.hoverCardId = line.hoverCard;
  }
  if (Array.isArray(line.bgShop)) {
    const shop: string[] = [];
    for (const id of line.bgShop) {
      if (typeof id === 'string' && isArenaCardId(id)) shop.push(id);
      if (shop.length >= 7) break;
    }
    if (shop.length) st.bgShop = shop;
  }
  const races = parseMemRaceInts(line.bgRaces);
  if (races.length) st.bgRaces = races;
  const hsWindow = parseSidecarHsWindow(line.hsWindow);
  if (hsWindow) st.hsWindow = hsWindow;
  return st;
}

/**
 * 受信根目录，仅限应用自身安装位置：
 *  - process.resourcesPath（打包后 extraResources 的落点，真实磁盘路径可 spawn）；
 *  - 编译产物推导的包根 dist/main/../..（开发环境即项目根，等价 app.getAppPath()）。
 * 明确不含 process.cwd()：工作目录可被启动方式（快捷方式/命令行）任意指定，
 * 从那里解析可执行文件或脚本等于把执行权交给不受信目录。
 * 同时剔除 .asar 虚拟路径——其中的 exe/ps1 无法被 spawn/powershell 使用。
 */
function trustedRoots(): string[] {
  const roots: string[] = [];
  const res = (process as NodeJS.Process & { resourcesPath?: string }).resourcesPath;
  if (typeof res === 'string' && res) roots.push(res);
  roots.push(path.resolve(__dirname, '..', '..'));
  return [...new Set(roots)].filter((r) => !/\.asar([\\/]|$)/i.test(r));
}

function sidecarDirs(): string[] {
  return trustedRoots().flatMap((root) => [
    path.join(root, 'sidecar'),
    path.join(root, 'build', 'sidecar-dev'),
    path.join(root, 'build', 'sidecar-dist'),
  ]);
}

/** 读取不可变 sidecar 发布指针；仅接受当前目录内的安全文件名。 */
export function resolveSidecarManifest(dir: string): string | null {
  try {
    const manifest = path.join(dir, 'current.json');
    if (fs.statSync(manifest).size > 4096) return null;
    const raw = JSON.parse(fs.readFileSync(manifest, 'utf8')) as {
      file?: unknown;
      binaryHash?: unknown;
    };
    if (
      typeof raw.file !== 'string' ||
      typeof raw.binaryHash !== 'string' ||
      !/^[a-f0-9]{64}$/i.test(raw.binaryHash) ||
      path.basename(raw.file) !== raw.file ||
      !/^HmReader\.[a-f0-9]{16}\.exe$/i.test(raw.file) ||
      raw.file.slice('HmReader.'.length, 'HmReader.'.length + 16).toLowerCase() !==
        raw.binaryHash.slice(0, 16).toLowerCase()
    ) {
      return null;
    }
    const candidate = path.resolve(dir, raw.file);
    if (path.dirname(candidate) !== path.resolve(dir)) return null;
    const stat = fs.statSync(candidate);
    if (!stat.isFile() || stat.size <= 0 || stat.size > 64 * 1024 * 1024) return null;
    const actualHash = createHash('sha256').update(fs.readFileSync(candidate)).digest('hex');
    return actualHash.toLowerCase() === raw.binaryHash.toLowerCase() ? candidate : null;
  } catch {
    return null;
  }
}

function candidatesExe(): string[] {
  return sidecarDirs().flatMap((dir) => {
    const current = resolveSidecarManifest(dir);
    return current ? [current] : [];
  });
}

function findExe(): string | null {
  for (const p of candidatesExe()) {
    if (fs.existsSync(p)) return p;
  }
  return null;
}

/**
 * Rust 侧车 crate 根目录（WP-B）；不存在（打包运行）返回 null。
 * 2026-09-19 起 crate 在 `crates/hm-memory`（Cargo 工作区成员）；仍认老路径
 * `sidecar-rs`，这样 Rust 重构分支与 master 之间来回切时开发态不会误判重编。
 */
const SIDECAR_CRATE_DIRS = [path.join('crates', 'hm-memory'), 'sidecar-rs'];
function sidecarSourceDir(): string | null {
  for (const r of trustedRoots()) {
    for (const rel of SIDECAR_CRATE_DIRS) {
      const p = path.join(r, rel);
      try {
        if (fs.statSync(p).isDirectory()) return p;
      } catch {
        /* 下一个候选 */
      }
    }
  }
  return null;
}

/** 不参与源码指纹的目录：cargo 产物与版本控制元数据 */
const SIDECAR_SOURCE_SKIP_DIRS = new Set(['target', '.git', 'node_modules']);
/** 指纹的文件数上限：crate 正常在百来个文件，超限说明扫到了产物目录，直接放弃判定 */
const SIDECAR_SOURCE_MAX_FILES = 2000;

/**
 * crate 全部输入的有序指纹，与 scripts/build-sidecar.mjs 写进 current.json 的 `sourceHash`
 * **逐字节同口径**：文件集 = Cargo.toml、Cargo.lock（存在才算）+ src/**、offsets/**（跳过 target/），
 * 按 POSIX 相对路径升序，对每个文件依次喂 `<relPath>`、`\0`、文件内容、`\0`，最后整体 sha256。
 * 两边算法若分叉，开发态每次启动都会把产物判成过期而重编，所以改这里必须同步改脚本。
 * 扫描失败 / 文件数超限 / 没有任何输入文件时返回 null，调用方按「判不出 → 不算过期」处理。
 */
export function sidecarSourceFingerprint(dir: string): string | null {
  const files: string[] = [];
  const walk = (current: string, rel: string): boolean => {
    let names: fs.Dirent[];
    try {
      names = fs.readdirSync(current, { withFileTypes: true });
    } catch {
      return false;
    }
    for (const entry of names) {
      const childRel = `${rel}/${entry.name}`;
      if (entry.isDirectory()) {
        if (SIDECAR_SOURCE_SKIP_DIRS.has(entry.name)) continue;
        if (!walk(path.join(current, entry.name), childRel)) return false;
        continue;
      }
      if (!entry.isFile()) continue;
      if (files.length >= SIDECAR_SOURCE_MAX_FILES) return false;
      files.push(childRel);
    }
    return true;
  };
  for (const rel of ['Cargo.toml', 'Cargo.lock']) {
    try {
      if (fs.statSync(path.join(dir, rel)).isFile()) files.push(rel);
    } catch {
      /* 可选输入 */
    }
  }
  for (const rel of ['src', 'offsets']) {
    let isDir = false;
    try {
      isDir = fs.statSync(path.join(dir, rel)).isDirectory();
    } catch {
      /* 可选输入 */
    }
    if (isDir && !walk(path.join(dir, rel), rel)) return null;
  }
  if (!files.length) return null;
  files.sort();
  const hash = createHash('sha256');
  for (const rel of files) {
    let body: Buffer;
    try {
      body = fs.readFileSync(path.join(dir, ...rel.split('/')));
    } catch {
      return null;
    }
    hash.update(rel);
    hash.update('\0');
    hash.update(body);
    hash.update('\0');
  }
  return hash.digest('hex');
}

function readManifestSourceHash(dir: string): string | null {
  try {
    const raw = JSON.parse(fs.readFileSync(path.join(dir, 'current.json'), 'utf8')) as {
      sourceHash?: unknown;
    };
    return typeof raw.sourceHash === 'string' && /^[a-f0-9]{64}$/i.test(raw.sourceHash)
      ? raw.sourceHash.toLowerCase()
      : null;
  } catch {
    return null;
  }
}

/**
 * 开发态：磁盘存在侧车 crate 且已发布产物的 sourceHash 与 crate 当前指纹不一致时需重编。
 * 无源码（打包运行）、指纹算不出、尚无产物时返回 false，交给原有「缺失→编译」路径——
 * 判不出就不算过期，宁可用旧产物，也不要每次启动都去跑一遍构建。
 */
export function sidecarArtifactStale(): boolean {
  const dir = sidecarSourceDir();
  if (!dir) return false;
  const srcHash = sidecarSourceFingerprint(dir);
  if (!srcHash) return false;
  let sawManifest = false;
  for (const dir of sidecarDirs()) {
    if (!resolveSidecarManifest(dir)) continue;
    sawManifest = true;
    const manHash = readManifestSourceHash(dir);
    if (manHash === srcHash) return false;
  }
  return sawManifest;
}

/** 仅在受信根目录中查找随包构建脚本；找不到即放弃（绝不回落 cwd） */
function findBuildScript(): string | null {
  for (const r of trustedRoots()) {
    const p = path.join(r, 'scripts', 'build-sidecar.ps1');
    if (fs.existsSync(p)) return p;
  }
  return null;
}

/** 开发态现场编译上限；超时杀掉 powershell 并按失败处理 */
const SIDECAR_BUILD_TIMEOUT_MS = 60_000;

/**
 * 尝试编译侧车（异步，A-20：不再 spawnSync 冻结主进程）；失败 resolve false（静默降级）。
 * 只执行受信目录里的随包脚本，杜绝「cwd 放同名脚本诱导 Bypass 执行」的劫持。
 */
function tryBuildSidecar(): Promise<boolean> {
  const script = findBuildScript();
  if (!script) return Promise.resolve(false);
  return new Promise<boolean>((resolve) => {
    let settled = false;
    let timer: ReturnType<typeof setTimeout> | null = null;
    const finish = (ok: boolean) => {
      if (settled) return;
      settled = true;
      if (timer) clearTimeout(timer);
      resolve(ok && !!findExe());
    };
    let child: ReturnType<typeof spawn>;
    try {
      child = spawn(
        powershellExePath(process.env.SystemRoot),
        ['-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'RemoteSigned', '-File', script],
        { windowsHide: true, stdio: 'ignore' },
      );
    } catch {
      finish(false);
      return;
    }
    timer = setTimeout(() => {
      try {
        child.kill();
      } catch {
        /* ignore */
      }
      finish(false);
    }, SIDECAR_BUILD_TIMEOUT_MS);
    timer.unref?.();
    child.on('error', () => finish(false));
    child.on('exit', (code) => finish(code === 0));
  });
}

type MemReaderListener = () => void;

/**
 * stdout 单行长度上限（同时是无换行缓冲上限）：超限整行丢弃并计数警告，
 * 防止损坏/失控的侧车用超长输出拖垮主进程内存。正常快照行 < 2KB。
 */
export const MAX_STDOUT_BUF = 256 * 1024;
/** 连续无效 stdout 行达到该阈值则置 error 并重启侧车 */
export const SIDECAR_INVALID_LINE_LIMIT = 50;
/**
 * killChild 的退出观察窗（A-20 同口径的异步收尾，P2-36）：
 * SIGTERM + Windows taskkill /f /t 都发出去之后，还没等到 exit 就补一发 SIGKILL。
 * 定时器 unref，不会拖住主进程退出。
 */
export const SIDECAR_KILL_TIMEOUT_MS = 3000;

/** 可注入的进程退出动作：测试用适配器验证超时升级，不依赖 POSIX SIGTERM 语义 */
type SidecarChildHandle = {
  pid?: number;
  exitCode: number | null;
  signalCode: NodeJS.Signals | null;
  kill(signal?: NodeJS.Signals): boolean;
};

type SidecarKillAdapter = {
  terminate(child: SidecarChildHandle): void;
  forceKill(child: SidecarChildHandle): void;
  killTree?(pid: number): void;
};

export function defaultSidecarKillAdapter(): SidecarKillAdapter {
  return {
    terminate: (child) => {
      child.kill('SIGTERM');
    },
    forceKill: (child) => {
      child.kill('SIGKILL');
    },
    killTree: (pid) => {
      if (process.platform !== 'win32' || !pid) return;
      try {
        const killer = spawn(
          windowsSystem32Path(process.env.SystemRoot, 'taskkill.exe'),
          ['/pid', String(pid), '/f', '/t'],
          { windowsHide: true, stdio: 'ignore' },
        );
        killer.on('error', () => undefined);
        killer.unref();
      } catch {
        /* taskkill 缺失时仍走 SIGKILL 兜底 */
      }
    },
  };
}
/** 保留的 stderr 尾部字节数（摘要写入 state.error） */
const SIDECAR_STDERR_TAIL = 2048;
const DEFAULT_STABLE_MS = 60_000;

/**
 * 管理侧车生命周期：启用 spawn、解析 JSON、崩溃重启（30s，最多 5 次）、停用 kill。
 * spawnCommand 可注入（测试用假脚本）。
 */
export class MemoryReaderService {
  private enabled = false;
  private child: ChildProcessWithoutNullStreams | null = null;
  private buf = '';
  /** 已进入超长行：丢弃后续片段直到下一个换行，防止行尾垃圾被当成新行解析 */
  private dropUntilNewline = false;
  /** 因超过单行上限被丢弃的行数（跨子进程累计） */
  private overlongDrops = 0;
  private warnedOverlong = false;
  /** 连续 parseSidecarLine 失败的行数；成功解析一行即清零 */
  private invalidLineStreak = 0;
  /** 当前子进程 stderr 尾部（约 2KB） */
  private stderrTail = '';
  /** 当前子进程的握手元信息（版本/偏移方案/能力）；每次 start 重置 */
  private handshake: SidecarHandshake | null = null;
  /** 侧车报告 offsets-suspect 后置位；任一关键字段恢复或子进程更替后清除 */
  private offsetsSuspect = false;
  private warnedOffsetsSuspect = false;
  /** 协议 v2 §4：hsWindow 给了但范围校验不过而被整字段丢弃的次数（跨子进程累计，诊断用） */
  private hsWindowRejects = 0;
  private warnedHsWindowReject = false;
  private restartCount = 0;
  private restartTimer: ReturnType<typeof setTimeout> | null = null;
  private intentionalStop = false;
  private state: MemReaderState = { attached: false };
  private spawnCommand: string | null;
  private spawnArgs: string[];
  private restartDelayMs: number;
  private allowBuildSidecar: boolean;
  private findExecutable: () => string | null;
  /** 同步或异步均可；异步编译期间 stop/重启会使在途结果作废（startGeneration） */
  private buildSidecar: () => boolean | Promise<boolean>;
  private startGeneration = 0;
  /** 进程存活超过此时长后才把重启计数清零，避免「打一行就崩」绕过上限 */
  private stableMs: number;
  /** killChild 的退出观察窗；<=0 关闭升级（测试可注入更短的值） */
  private killTimeoutMs: number;
  private killAdapter: SidecarKillAdapter;
  private childStartedAt = 0;
  onChange: MemReaderListener | null = null;

  constructor(opts?: {
    spawnCommand?: string;
    spawnArgs?: string[];
    restartDelayMs?: number;
    stableMs?: number;
    /** killChild 发完 SIGTERM 后等多久补 SIGKILL（P2-36） */
    killTimeoutMs?: number;
    killAdapter?: SidecarKillAdapter;
    /** 仅开发环境允许现场编译；打包版缺失 exe 必须立即降级。 */
    allowBuildSidecar?: boolean;
    findExecutable?: () => string | null;
    buildSidecar?: () => boolean | Promise<boolean>;
  }) {
    this.spawnCommand = opts?.spawnCommand ?? null;
    this.spawnArgs = opts?.spawnArgs ?? [];
    this.restartDelayMs = opts?.restartDelayMs ?? 30_000;
    this.stableMs = opts?.stableMs ?? DEFAULT_STABLE_MS;
    this.killTimeoutMs = opts?.killTimeoutMs ?? SIDECAR_KILL_TIMEOUT_MS;
    this.killAdapter = opts?.killAdapter ?? defaultSidecarKillAdapter();
    this.allowBuildSidecar = opts?.allowBuildSidecar ?? true;
    this.findExecutable = opts?.findExecutable ?? findExe;
    this.buildSidecar = opts?.buildSidecar ?? tryBuildSidecar;
  }

  get current(): MemReaderState {
    return this.state;
  }

  /** 因超过单行上限而被丢弃的 stdout 行数（诊断/测试用） */
  get overlongLineDrops(): number {
    return this.overlongDrops;
  }

  /** hsWindow 因非法被整字段丢弃的次数（协议 v2 §4 的 diag 口径） */
  get hsWindowRejectCount(): number {
    return this.hsWindowRejects;
  }

  /** 按设置启用/禁用 */
  setEnabled(enabled: boolean): void {
    this.enabled = !!enabled;
    if (!this.enabled) {
      this.stop();
      this.state = { attached: false };
      this.restartCount = 0;
      this.emit();
      return;
    }
    this.restartCount = 0;
    this.start();
  }

  stop(): void {
    this.intentionalStop = true;
    // 在途的异步编译结果作废
    this.startGeneration++;
    if (this.restartTimer) {
      clearTimeout(this.restartTimer);
      this.restartTimer = null;
    }
    this.killChild();
    this.buf = '';
    this.dropUntilNewline = false;
    this.invalidLineStreak = 0;
    this.stderrTail = '';
    // 不在此处清 intentionalStop：exit 是异步的，过早复位会在仍 enabled 时误重启
  }

  private emit(): void {
    try {
      this.onChange?.();
    } catch {
      /* ignore */
    }
  }

  private killChild(): void {
    if (!this.child) return;
    const c = this.child;
    this.child = null;
    try {
      c.stdout.removeAllListeners();
      c.stdout.on('error', () => undefined);
    } catch {
      /* ignore */
    }
    try {
      c.stderr.removeAllListeners();
      c.stderr.on('error', () => undefined);
    } catch {
      /* ignore */
    }
    try {
      // 摘除业务监听后必须保留 error 兜底：spawn 的 ENOENT 等错误是异步到达的，
      // 无监听会升级为 uncaughtException 崩掉主进程
      c.removeAllListeners();
      c.on('error', () => undefined);
    } catch {
      /* ignore */
    }
    try {
      c.stdin.on('error', () => undefined);
      c.stdin.write('exit\n');
      c.stdin.end();
    } catch {
      /* ignore */
    }
    try {
      this.killAdapter.terminate(c);
    } catch {
      /* ignore */
    }
    // Windows 上再兜底杀进程树，避免测试/主进程被孤儿侧车拖住。
    // 必须异步：spawnSync 会同步阻塞 Electron 主进程事件循环（最长到 timeout），
    // 而调用点之一 noteInvalidLine 挂在 child.stdout 的 data 回调链上——侧车狂刷无效行时
    // IPC / state 广播 / 悬浮层重绘 / 托盘会整体停摆（P2-36，与 619 行 A-20 注释同口径）。
    if (process.platform === 'win32' && c.pid) {
      try {
        this.killAdapter.killTree?.(c.pid);
      } catch {
        /* ignore */
      }
    }
    // 退出等待的超时兜底：观察窗内仍未 exit 就硬杀，杜绝「异步了但进程根本没死」
    this.scheduleKillEscalation(c);
  }

  /**
   * SIGTERM/taskkill 之后的兜底：到点仍未退出就 SIGKILL。
   * 监听器已全部摘除，进程是否已退出改看 exitCode/signalCode（node 内部照常回填）。
   */
  private scheduleKillEscalation(c: ChildProcessWithoutNullStreams): void {
    if (this.killTimeoutMs <= 0) return;
    const timer = setTimeout(() => {
      if (c.exitCode !== null || c.signalCode !== null) return;
      try {
        this.killAdapter.forceKill(c);
      } catch {
        /* 进程已消失 */
      }
    }, this.killTimeoutMs);
    timer.unref?.();
  }

  /**
   * 决定可执行文件并启动。缺产物 / 源码变更时的现场编译是异步的（A-20）；
   * 无需编译的路径保持同步，状态（sidecar missing 等）立即可见。
   */
  private start(): void {
    if (!this.enabled) return;
    this.intentionalStop = false;
    this.killChild();
    if (this.spawnCommand) {
      this.spawnChild({ cmd: this.spawnCommand, args: this.spawnArgs });
      return;
    }
    const exe = this.findExecutable();
    const needsBuild = !exe || (this.allowBuildSidecar && sidecarArtifactStale());
    if (!needsBuild) {
      this.spawnChild({ cmd: exe!, args: [] });
      return;
    }
    if (!this.allowBuildSidecar) {
      this.state = { attached: false, error: 'sidecar missing' };
      this.emit();
      return;
    }
    const generation = ++this.startGeneration;
    let built: boolean | Promise<boolean>;
    try {
      built = this.buildSidecar();
    } catch {
      built = false;
    }
    void Promise.resolve(built)
      .catch(() => false)
      .then((ok) => {
        if (generation !== this.startGeneration || !this.enabled || this.intentionalStop) return;
        // 源码变更后重编失败：若仍有旧产物则继续用（降级），完全缺失才报错
        const target = ok ? (this.findExecutable() ?? exe) : exe;
        if (!target) {
          this.state = { attached: false, error: ok ? 'sidecar missing' : 'sidecar build failed' };
          this.emit();
          return;
        }
        this.spawnChild({ cmd: target, args: [] });
      });
  }

  private spawnChild(spec: { cmd: string; args: string[] }): void {
    if (!this.enabled || this.intentionalStop) return;
    this.killChild();
    try {
      const child = spawn(spec.cmd, spec.args, {
        stdio: ['pipe', 'pipe', 'pipe'],
        windowsHide: true,
      });
      this.child = child;
      this.buf = '';
      this.dropUntilNewline = false;
      this.invalidLineStreak = 0;
      this.stderrTail = '';
      // 握手与偏移疑点都属于单个进程实例：新进程重新上报、重新诊断
      this.handshake = null;
      this.offsetsSuspect = false;
      this.warnedOffsetsSuspect = false;
      this.childStartedAt = Date.now();

      child.stdout.setEncoding('utf8');
      child.stdout.on('data', (chunk: string) => {
        if (this.child !== child) return;
        this.onStdout(chunk);
      });
      child.stderr.setEncoding('utf8');
      child.stderr.on('data', (chunk: string) => {
        if (this.child !== child) return;
        this.appendStderr(chunk);
      });
      // 向已死进程写 stdin（如 killChild 的 exit 指令）会异步触发 EPIPE，必须有监听
      child.stdin.on('error', () => undefined);
      child.on('error', (err) => {
        if (this.child !== child) return;
        this.state = { attached: false, error: String(err?.message || err) };
        this.emit();
        this.scheduleRestart();
      });
      child.on('exit', () => {
        if (this.child !== child) return;
        this.child = null;
        if (!this.intentionalStop && this.enabled) {
          this.state = { attached: false };
          this.emit();
          this.scheduleRestart();
        }
      });
    } catch (err) {
      this.state = { attached: false, error: String((err as Error)?.message || err) };
      this.emit();
      this.scheduleRestart();
    }
  }

  private onStdout(chunk: string): void {
    // 超长行防御第二段：已判定为超长的行，其后续片段（直到换行）一并丢弃。
    // 只清缓冲不记行边界的话，超长行的尾部会被误当成新行解析。
    if (this.dropUntilNewline) {
      const nl = chunk.indexOf('\n');
      if (nl < 0) return;
      chunk = chunk.slice(nl + 1);
      this.dropUntilNewline = false;
    }
    this.buf += chunk;
    let idx: number;
    while ((idx = this.buf.indexOf('\n')) >= 0) {
      const line = this.buf.slice(0, idx);
      this.buf = this.buf.slice(idx + 1);
      if (line.length > MAX_STDOUT_BUF) {
        this.noteOverlongLine();
        continue;
      }
      const parsed = parseSidecarLine(line);
      if (!parsed) {
        this.noteInvalidLine();
        continue;
      }
      this.invalidLineStreak = 0;
      this.applyLine(parsed);
      // 仅在进程已稳定运行后清零，防止「输出一行立刻退出」无限重启
      if (parsed.ok !== false && Date.now() - this.childStartedAt >= this.stableMs) {
        this.restartCount = 0;
      }
      this.emit();
    }
    if (this.buf.length > MAX_STDOUT_BUF) {
      this.buf = '';
      this.dropUntilNewline = true;
      this.noteOverlongLine();
    }
  }

  /** 单行落账：握手行只更新元信息；快照行经 lineToMemState 后叠加握手/诊断状态 */
  private applyLine(parsed: SidecarLine): void {
    const handshake = parseSidecarHandshake(parsed);
    if (handshake) {
      if (!sidecarHandshakeCompatible(handshake)) {
        this.state = {
          attached: false,
          error: `sidecar protocol: incompatible handshake offsetsSchema=${handshake.offsetsSchema ?? 'missing'}`,
        };
        this.killChild();
        return;
      }
      this.handshake = handshake;
      this.state = this.withMeta(this.state);
      return;
    }
    if (parsed.hsWindow !== undefined && !parseSidecarHsWindow(parsed.hsWindow)) {
      this.noteHsWindowReject();
    }
    const next = mergeSidecarFrame(this.state, parsed);
    if (parsed.diag === DIAG_OFFSETS_SUSPECT) {
      this.offsetsSuspect = true;
      if (!this.warnedOffsetsSuspect) {
        this.warnedOffsetsSuspect = true;
        console.warn(
          '[memoryReader] 侧车诊断 offsets-suspect：连续关键读取全空，疑似偏移方案与游戏版本不匹配' +
            `（offsetsSchema=${this.handshake?.offsetsSchema ?? 'unknown'}, ` +
            `sidecarVersion=${this.handshake?.sidecarVersion ?? 'unknown'}）`,
        );
      }
    } else if (memStateHasCriticalData(next)) {
      // 任一关键字段恢复即撤销疑点（此前可能只是场景加载期的误报）
      this.offsetsSuspect = false;
    }
    this.state = this.withMeta(next);
  }

  /** 快照状态叠加握手元信息与诊断标志。fail-safe：只加字段，不改动快照本身的降级语义 */
  private withMeta(st: MemReaderState): MemReaderState {
    const out: MemReaderState = { ...st };
    if (this.handshake) {
      if (this.handshake.sidecarVersion) out.sidecarVersion = this.handshake.sidecarVersion;
      if (this.handshake.offsetsSchema) out.offsetsSchema = this.handshake.offsetsSchema;
      if (this.handshake.capabilities) out.capabilities = this.handshake.capabilities;
      if (this.handshake.impl) out.sidecarImpl = this.handshake.impl;
      if (this.handshake.offsetsSource) out.offsetsSource = this.handshake.offsetsSource;
    }
    if (this.offsetsSuspect) out.offsetsSuspect = true;
    return out;
  }

  /** 非法 hsWindow：整字段丢弃后只记数 + 首次告警，绝不影响其余字段与跟窗降级路径 */
  private noteHsWindowReject(): void {
    this.hsWindowRejects += 1;
    if (this.warnedHsWindowReject) return;
    this.warnedHsWindowReject = true;
    console.warn(
      `[memoryReader] 侧车 hsWindow 范围校验未通过，已整字段丢弃（累计 ${this.hsWindowRejects} 次）`,
    );
  }

  private noteOverlongLine(): void {
    this.overlongDrops += 1;
    if (!this.warnedOverlong) {
      this.warnedOverlong = true;
      console.warn(
        `[memoryReader] 侧车 stdout 单行超过 ${MAX_STDOUT_BUF} 字节，已丢弃（累计 ${this.overlongDrops} 行）`,
      );
    }
  }

  private appendStderr(chunk: string): void {
    const next = this.stderrTail + String(chunk ?? '');
    this.stderrTail = next.length > SIDECAR_STDERR_TAIL ? next.slice(-SIDECAR_STDERR_TAIL) : next;
  }

  private noteInvalidLine(): void {
    this.invalidLineStreak += 1;
    if (this.invalidLineStreak < SIDECAR_INVALID_LINE_LIMIT) return;
    const tail = this.stderrTail.replace(/\s+/g, ' ').trim();
    const detail = tail ? `；stderr: ${tail}` : '';
    this.state = {
      ...this.state,
      attached: false,
      error: `sidecar protocol: ${this.invalidLineStreak} consecutive invalid lines${detail}`,
    };
    this.emit();
    this.invalidLineStreak = 0;
    // A-28：先杀掉仍在输出垃圾的旧子进程，再排期重启；否则 30 s 内旧进程继续刷无效行
    this.killChild();
    this.scheduleRestart();
  }

  private scheduleRestart(): void {
    if (!this.enabled || this.intentionalStop) return;
    if (this.restartCount >= 5) {
      this.state = {
        ...this.state,
        attached: false,
        error: this.state.error || 'sidecar abandoned after 5 restarts',
      };
      this.emit();
      return;
    }
    if (this.restartTimer) return;
    this.restartCount += 1;
    this.restartTimer = setTimeout(() => {
      this.restartTimer = null;
      if (this.enabled && !this.intentionalStop) this.start();
    }, this.restartDelayMs);
    this.restartTimer.unref?.();
  }
}
