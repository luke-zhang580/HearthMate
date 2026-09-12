/**
 * 组卡器纯规则（渲染层 appBuilder 用；与主进程 ipcSchema.parseEncodeDeck 口径一致）。
 * parseEncodeDeck：≤120 种、单种 1..40 张；组卡器在此之上加总量上限（R-11）。
 */

/** 标准卡组 30 张 */
export const DECK_STANDARD_SIZE = 30;
/** 雷纳索尔 40 张卡组：组卡器总量硬上限 */
export const DECK_MAX_SIZE = 40;
/** 与 ipcSchema.parseEncodeDeck 同口径：卡种上限 / 单种张数上限 */
export const ENCODE_MAX_KINDS = 120;
export const ENCODE_MAX_COPIES = 40;

export interface BuilderCardLike {
  dbfId: number;
  count: number;
  cardClass?: string;
}

export type BuilderDraftProblem =
  'empty' | 'noClass' | 'tooMany' | 'tooManyKinds' | 'badCount' | 'classConflict' | 'incomplete';

export function builderCardClassConflict(
  cards: readonly BuilderCardLike[],
  klass: string,
): boolean {
  const want = klass.trim().toUpperCase();
  if (!want) return false;
  return cards.some((c) => {
    const have = (c.cardClass ?? '').toUpperCase();
    return !!have && have !== want && have !== 'NEUTRAL';
  });
}

/** 编码成功 ≠ 合法性通过：区分可编码草稿与可用卡组 */
export function builderDraftProblems(
  cards: readonly BuilderCardLike[],
  klass: string,
): BuilderDraftProblem[] {
  const problems: BuilderDraftProblem[] = [];
  if (!klass.trim()) problems.push('noClass');
  const encode = builderEncodeProblem(cards);
  if (encode) problems.push(encode);
  if (builderCardClassConflict(cards, klass)) problems.push('classConflict');
  const n = builderTotal(cards);
  if (n > 0 && n < DECK_STANDARD_SIZE) problems.push('incomplete');
  return problems;
}

export function builderCanEncode(problems: readonly BuilderDraftProblem[]): boolean {
  return !problems.some(
    (p) =>
      p === 'empty' ||
      p === 'noClass' ||
      p === 'tooMany' ||
      p === 'tooManyKinds' ||
      p === 'badCount',
  );
}

export function builderIsLegalDeck(problems: readonly BuilderDraftProblem[]): boolean {
  return problems.length === 0;
}

export function builderTotal(cards: readonly BuilderCardLike[]): number {
  return cards.reduce((s, c) => s + c.count, 0);
}

/** 传说 1 张，其余 2 张 */
export function builderMaxCopies(rarity: string | undefined): number {
  return (rarity ?? '').toUpperCase() === 'LEGENDARY' ? 1 : 2;
}

/** `n / cap` 文案的分母：≤30 按标准卡组，超过按 40 张卡组 */
export function builderCapFor(total: number): number {
  return total <= DECK_STANDARD_SIZE ? DECK_STANDARD_SIZE : DECK_MAX_SIZE;
}

export type BuilderAddVerdict = 'ok' | 'copies' | 'full';

/** 再加一张能否放进卡组：总量满 → full；该卡已达份数上限 → copies */
export function builderCanAdd(
  cards: readonly BuilderCardLike[],
  dbfId: number,
  rarity: string | undefined,
): BuilderAddVerdict {
  if (builderTotal(cards) >= DECK_MAX_SIZE) return 'full';
  const exist = cards.find((c) => c.dbfId === dbfId);
  if (exist && exist.count >= builderMaxCopies(rarity)) return 'copies';
  return 'ok';
}

/** 组卡器格式下拉：2 = 标准（默认）、1 = 狂野；与 ipcSchema.parseSearchCards 同口径 */
export const BUILDER_FORMAT_WILD = 1;
export const BUILDER_FORMAT_STANDARD = 2;

/**
 * 「标准过滤表可能过期」提示是否显示（X-07）：主进程 search-cards 在标准格式下按手维护的
 * STANDARD_SETS 过滤，卡牌库出现基线外新系列（cards.arenaSetsSentinel 置 degraded）时新扩展
 * 的牌会在默认搜索里静默消失；只在「标准 + 哨兵降级」时提示，狂野下全部可见无需提示。
 */
export function builderStandardSetsStaleVisible(
  format: number,
  cardSetsDegraded: boolean | undefined,
): boolean {
  return format === BUILDER_FORMAT_STANDARD && cardSetsDegraded === true;
}

export type BuilderEncodeProblem = 'empty' | 'tooMany' | 'tooManyKinds' | 'badCount';

/** 编码前本地预检：与 parseEncodeDeck 的拒绝条件一致，另加总量上限，避免生成非法卡组码 */
export function builderEncodeProblem(
  cards: readonly BuilderCardLike[],
): BuilderEncodeProblem | null {
  if (!cards.length) return 'empty';
  if (cards.length > ENCODE_MAX_KINDS) return 'tooManyKinds';
  for (const c of cards) {
    if (!Number.isInteger(c.count) || c.count <= 0 || c.count > ENCODE_MAX_COPIES)
      return 'badCount';
    if (!Number.isInteger(c.dbfId) || c.dbfId <= 0) return 'badCount';
  }
  if (builderTotal(cards) > DECK_MAX_SIZE) return 'tooMany';
  return null;
}
