/**
 * 战绩页二次统计的纯函数（WP-4B）：单局「留牌对比」（F1-02）。
 *
 * 渲染层 appMatches/mulligan.ts 与 src/test 共用；不碰 DOM、不读全局状态。
 * 跨局的留牌统计在 Rust（hm-data matches/insights.rs，进 get-match-summary 的 mulligan），
 * 这里只处理一局记录本身。
 */
import type { MatchMulligan, MulliganAdvice } from './types.js';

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
