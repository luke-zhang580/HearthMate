/**
 * Firestone 公开统计切片白名单。
 * 时间窗来自 Firestone 开发者文档：last-patch / past-seven / past-three。
 * 构筑段位：本仓库已核实 legend-diamond 与 legend 两条路径（不得混用概览/明细）。
 * 战棋 MMR 目前只核实 mmr-100。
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

export interface CloudSlice {
  constructedRank: ConstructedRank;
  constructedTime: ConstructedTime;
  bgMmrSlice: BgMmrSlice;
  bgTimeSlice: BgTimeSlice;
}

export function defaultCloudSlice(): CloudSlice {
  return {
    constructedRank: CONSTRUCTED_RANK,
    constructedTime: CONSTRUCTED_TIME,
    bgMmrSlice: BG_MMR_SLICE,
    bgTimeSlice: BG_TIME_SLICE,
  };
}

/** overlay 云切片尾注：先后手 + 对手职业键（职业名由 renderer 翻译） */
export function constructedSliceFlags(source: {
  coinPlay?: string;
  opponentClass?: string;
}): { play: boolean; coin: boolean; vsClass?: string } {
  const klass = source.opponentClass?.replace(/[^a-z]/gi, '').toUpperCase();
  return {
    play: source.coinPlay === 'play',
    coin: source.coinPlay === 'coin',
    ...(klass ? { vsClass: klass } : {}),
  };
}
