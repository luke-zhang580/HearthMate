/**
 * Firestone 公开统计切片白名单。
 * 时间窗来自 Firestone 开发者文档：last-patch / past-seven / past-three（构筑与战棋）。
 * 构筑段位：本仓库已核实 legend-diamond 与 legend 两条路径（不得混用概览/明细）。
 * 战棋 MMR 目前只核实 mmr-100。
 * 竞技场时间窗与构筑/战棋不同，见下方 ARENA_TIME_SLICES 的实测说明。
 */

export const CONSTRUCTED_RANKS = ['legend-diamond', 'legend'] as const;
export type ConstructedRank = (typeof CONSTRUCTED_RANKS)[number];
export const CONSTRUCTED_RANK: ConstructedRank = 'legend-diamond';

export const CONSTRUCTED_TIMES = ['last-patch', 'past-seven', 'past-three'] as const;
export type ConstructedTime = (typeof CONSTRUCTED_TIMES)[number];
export const CONSTRUCTED_TIME: ConstructedTime = 'last-patch';

export const BG_MMR_SLICES = ['mmr-100'] as const;
export type BgMmrSlice = (typeof BG_MMR_SLICES)[number];
export const BG_MMR_SLICE: BgMmrSlice = 'mmr-100';

export const BG_TIME_SLICES = ['last-patch', 'past-seven', 'past-three'] as const;
export type BgTimeSlice = (typeof BG_TIME_SLICES)[number];
export const BG_TIME_SLICE: BgTimeSlice = 'last-patch';

/**
 * 竞技场时间窗白名单（对照本机 Firestone 18.13.9 + 2026-08-18 实测）：
 * last-patch / current-season / past-3 / past-7 / past-20 均 200。
 * past-three / past-seven（构筑拼写）仍 403，不得照搬。
 * Firestone overlay：补丁不足 3 天用 past-3，否则 last-patch。
 */
export const ARENA_TIME_SLICES = [
  'last-patch',
  'current-season',
  'past-3',
  'past-7',
  'past-20',
] as const;
export type ArenaTimeSlice = (typeof ARENA_TIME_SLICES)[number];
export const ARENA_TIME_SLICE: ArenaTimeSlice = 'last-patch';

/** Firestone PatchesConfigService 同源。 */
export const PATCHES_CONFIG_URL = 'https://static.zerotoheroes.com/hearthstone/data/patches.json';
/** Firestone overlay：currentArenaMetaPatch.date 距今不足 3 天则改拉 past-3。 */
export const ARENA_PATCH_TOO_RECENT_MS = 3 * 24 * 60 * 60 * 1000;

export function parseArenaMetaPatch(json: unknown): { number: number; date: string } | undefined {
  if (!json || typeof json !== 'object') return undefined;
  const o = json as { currentArenaMetaPatch?: unknown; patches?: unknown };
  if (typeof o.currentArenaMetaPatch !== 'number' || !Number.isFinite(o.currentArenaMetaPatch)) {
    return undefined;
  }
  if (!Array.isArray(o.patches)) return undefined;
  const hit = o.patches.find(
    (row) =>
      row &&
      typeof row === 'object' &&
      (row as { number?: unknown }).number === o.currentArenaMetaPatch,
  );
  if (!hit || typeof hit !== 'object') return undefined;
  const date = (hit as { date?: unknown }).date;
  if (typeof date !== 'string' || !date.trim()) return undefined;
  return { number: o.currentArenaMetaPatch, date };
}

/**
 * Firestone ArenaOverlayDraftStatsService 时间窗：
 * 用户显式选了非 last-patch 则尊重；默认 last-patch 且补丁不足 3 天 → past-3。
 */
export function arenaOverlayTimeSlice(opts: {
  userSlice?: ArenaTimeSlice;
  patchDate?: string | number | Date | null;
  now?: number;
}): ArenaTimeSlice {
  const user = opts.userSlice ?? ARENA_TIME_SLICE;
  if (user !== 'last-patch') return user;
  if (opts.patchDate == null || opts.patchDate === '') return user;
  const t =
    typeof opts.patchDate === 'number' ? opts.patchDate : new Date(opts.patchDate).getTime();
  if (!Number.isFinite(t)) return user;
  const now = opts.now ?? Date.now();
  return now - t < ARENA_PATCH_TOO_RECENT_MS ? 'past-3' : 'last-patch';
}

function pick<T extends string>(allowed: readonly T[], value: unknown): T | undefined {
  return typeof value === 'string' && (allowed as readonly string[]).includes(value)
    ? (value as T)
    : undefined;
}

export function parseConstructedRank(value: unknown): ConstructedRank | undefined {
  return pick(CONSTRUCTED_RANKS, value);
}
export function parseConstructedTime(value: unknown): ConstructedTime | undefined {
  return pick(CONSTRUCTED_TIMES, value);
}
export function parseBgMmrSlice(value: unknown): BgMmrSlice | undefined {
  return pick(BG_MMR_SLICES, value);
}
export function parseBgTimeSlice(value: unknown): BgTimeSlice | undefined {
  return pick(BG_TIME_SLICES, value);
}
export function parseArenaTimeSlice(value: unknown): ArenaTimeSlice | undefined {
  return pick(ARENA_TIME_SLICES, value);
}

export interface CloudSlice {
  constructedRank: ConstructedRank;
  constructedTime: ConstructedTime;
  /** 构筑环境。设置页没有这项：由对局 formatType 注入，缺省 standard。 */
  constructedFormat?: 'standard' | 'wild';
  bgMmrSlice: BgMmrSlice;
  bgTimeSlice: BgTimeSlice;
  /**
   * 竞技场时间窗。设置页 `arenaTimeSlice` 透传。
   * last-patch（默认）会再按 Firestone overlay 规则看补丁龄，不足 3 天改 past-3。
   */
  arenaTimeSlice?: ArenaTimeSlice;
}

export function defaultCloudSlice(): CloudSlice {
  return {
    constructedRank: CONSTRUCTED_RANK,
    constructedTime: CONSTRUCTED_TIME,
    bgMmrSlice: BG_MMR_SLICE,
    bgTimeSlice: BG_TIME_SLICE,
    arenaTimeSlice: ARENA_TIME_SLICE,
  };
}

/** overlay 云切片尾注：先后手 + 对手职业键（职业名由 renderer 翻译） */
export function constructedSliceFlags(source: { coinPlay?: string; opponentClass?: string }): {
  play: boolean;
  coin: boolean;
  vsClass?: string;
} {
  const klass = source.opponentClass?.replace(/[^a-z]/gi, '').toUpperCase();
  return {
    play: source.coinPlay === 'play',
    coin: source.coinPlay === 'coin',
    ...(klass ? { vsClass: klass } : {}),
  };
}

/** 云切片尾注文案：有 bits 才加 ` · a · b` */
export function constructedSliceSuffixText(bits: readonly string[]): string {
  return bits.length ? ` · ${bits.join(' · ')}` : '';
}
