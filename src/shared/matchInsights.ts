/**
 * 战绩页二次统计的纯函数（WP-4B）：单局「留牌对比」（F1-02）、战棋 MMR 曲线（F1-04）。
 *
 * 渲染层 appMatches/{mulligan,bgInsights}.ts 与 src/test 共用；不碰 DOM、不读全局状态。
 * 跨局的留牌统计在 Rust（hm-data matches/insights.rs，进 get-match-summary 的 mulligan），
 * 这里只处理一局记录本身。
 */
import { isBattlegroundsType } from './matches.js';
import type { MatchMulligan, MulliganAdvice } from './contract/index.js';

/** 起手里一张牌的调度决策（同名多张按顺序逐张判定：换掉的张数从前往后扣） */
export interface MulliganDecision {
  cardId: string;
  name: string;
  kept: boolean;
  advice?: MulliganAdvice;
  /** 与建议一致：建议留且留下 / 建议换且换掉；中性或无建议时缺省 */
  agree?: boolean;
}

/** 百分比整数；分母为 0 返回 null（界面写「—」） */
export function pctOrNull(num: number, den: number): number | null {
  return den > 0 ? Math.round((num / den) * 100) : null;
}

/** 一局的逐张决策（按起手顺序）。同名多张时，前面的先记为换掉，张数与 replaced 一致 */
export function mulliganDecisions(m: MatchMulligan): MulliganDecision[] {
  const toReplace = new Map<string, number>();
  for (const c of m.replaced) toReplace.set(c.cardId, (toReplace.get(c.cardId) ?? 0) + 1);
  return m.initial.map((c) => {
    const left = toReplace.get(c.cardId) ?? 0;
    const kept = left <= 0;
    if (!kept) toReplace.set(c.cardId, left - 1);
    const agree = c.advice === 'keep' ? kept : c.advice === 'swap' ? !kept : undefined;
    const out: MulliganDecision = { cardId: c.cardId, name: c.name, kept };
    if (c.advice) out.advice = c.advice;
    if (agree !== undefined) out.agree = agree;
    return out;
  });
}

/** 换入的牌：调度后手牌减去留下的起手（多重集差，保序） */
export function mulliganDrawn(m: MatchMulligan): { cardId: string; name: string }[] {
  const keptLeft = new Map<string, number>();
  for (const d of mulliganDecisions(m)) {
    if (d.kept) keptLeft.set(d.cardId, (keptLeft.get(d.cardId) ?? 0) + 1);
  }
  const out: { cardId: string; name: string }[] = [];
  for (const c of m.final) {
    const left = keptLeft.get(c.cardId) ?? 0;
    if (left > 0) {
      keptLeft.set(c.cardId, left - 1);
      continue;
    }
    out.push({ cardId: c.cardId, name: c.name });
  }
  return out;
}

/** 一局里与建议一致的张次 / 有建议（留 / 换）的张次 */
export function mulliganAdviceAgreement(m: MatchMulligan): { agree: number; n: number } {
  let agree = 0;
  let n = 0;
  for (const d of mulliganDecisions(m)) {
    if (d.agree === undefined) continue;
    n++;
    if (d.agree) agree++;
  }
  return { agree, n };
}

/* ───────────────────────── 战棋 MMR 曲线（F1-04） ───────────────────────── */

/** 战棋 Duo（与 Rust `hm_core::game_type::is_battlegrounds_duo` 同口径：含 BATTLEGROUNDS_DUO） */
export function isBattlegroundsDuoType(gt?: string): boolean {
  return !!gt && gt.includes('BATTLEGROUNDS_DUO');
}

/** MMR 曲线上的一个点（一局结算时侧车读到的分） */
export interface RatingPoint {
  ts: number;
  rating: number;
}

/**
 * 战棋记录 → 单人 / Duo 两条 MMR 序列（按时间升序）。Duo 分是独立的一套（B3-11），不能画在一条线上；
 * 没读到分（缺省 / 0 / 非有限数）的局跳过，与今日会话的分差口径一致。
 */
export function bgRatingSeries(
  recs: readonly { ts: number; gameType?: string; bgRating?: number }[],
): { solo: RatingPoint[]; duo: RatingPoint[] } {
  const solo: RatingPoint[] = [];
  const duo: RatingPoint[] = [];
  for (const m of recs) {
    if (!isBattlegroundsType(m.gameType)) continue;
    const rating = m.bgRating;
    if (rating == null || !Number.isFinite(rating) || rating <= 0) continue;
    (isBattlegroundsDuoType(m.gameType) ? duo : solo).push({ ts: m.ts, rating });
  }
  const byTs = (a: RatingPoint, b: RatingPoint): number => a.ts - b.ts;
  solo.sort(byTs);
  duo.sort(byTs);
  return { solo, duo };
}

/** 一条 MMR 序列的首末 / 区间变化 / 最低最高；空序列返回 null */
export function ratingSeriesStats(
  points: readonly RatingPoint[],
): { first: number; last: number; delta: number; min: number; max: number } | null {
  if (!points.length) return null;
  const values = points.map((p) => p.rating);
  const first = values[0]!;
  const last = values[values.length - 1]!;
  return {
    first,
    last,
    delta: last - first,
    min: Math.min(...values),
    max: Math.max(...values),
  };
}

/** 带符号的整数差：+86 / -50 / 0；缺省写「—」 */
export function signedDelta(n: number | null | undefined): string {
  if (n == null || !Number.isFinite(n)) return '—';
  return n > 0 ? `+${n}` : String(n);
}

/* ───────────────────────── 战棋拆出总胜负（IR-H2-04） ───────────────────────── */

/**
 * 摘要里的战棋局数（单人 + Duo）。用户拍板「战棋从总胜负里拆出来」之后，宿主摘要的顶层
 * w / l / tied / total 与 months / streak 只算非战棋局（Rust `MatchStore::summary`），
 * 筛选范围内的全部局数 = `total + summaryBgGames(summary)`。
 */
export function summaryBgGames(summary: {
  bg?: { games: number } | null;
  bgDuo?: { games: number } | null;
}): number {
  return (summary.bg?.games ?? 0) + (summary.bgDuo?.games ?? 0);
}

/** 战棋名次指标：场均名次 + 前四率（Duo 为前二率）+ 样本局数（有名次的局） */
export interface BgPlaceHeadline {
  avg: number;
  /** 0–100 的整数百分比：单人前四率 / Duo 前二率 */
  rate: number;
  n: number;
  duo: boolean;
}

/**
 * 一个战棋桶的最佳名次（IR2-E-23：只有战棋局时顶部四格的第④格）：名次墙（`places`，索引 0 = 第 1 名，
 * 宿主全量口径）里第一个非零档；没有名次墙时有第一名记 1，否则判不出（null，界面写「—」）。
 */
export function bgBestPlace(bucket: {
  places?: readonly number[] | null;
  top1: number;
}): number | null {
  const places = bucket.places;
  if (Array.isArray(places) && places.length > 0) {
    const at = places.findIndex((n) => n > 0);
    return at >= 0 ? at + 1 : null;
  }
  return bucket.top1 > 0 ? 1 : null;
}

/**
 * 战绩页指标卡④ / 分享图的战棋一格：有单人名次看单人（前四率），只打 Duo 时看 Duo（前二率，
 * 与 B3-11 / IR-B-06 的 Duo 口径一致）；两桶都没有有名次的局时返回 null（写「—」）。
 */
export function bgPlaceHeadline(
  solo: { placeN: number; placeSum: number; top4: number } | null | undefined,
  duo: { placeN: number; placeSum: number; top2?: number } | null | undefined,
): BgPlaceHeadline | null {
  if (solo && solo.placeN > 0) {
    return {
      avg: solo.placeSum / solo.placeN,
      rate: Math.round((solo.top4 / solo.placeN) * 100),
      n: solo.placeN,
      duo: false,
    };
  }
  if (duo && duo.placeN > 0) {
    return {
      avg: duo.placeSum / duo.placeN,
      rate: Math.round(((duo.top2 ?? 0) / duo.placeN) * 100),
      n: duo.placeN,
      duo: true,
    };
  }
  return null;
}
