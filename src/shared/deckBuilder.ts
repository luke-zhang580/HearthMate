/**
 * 组卡器纯规则（渲染层 appBuilder 用；与主进程 ipcSchema.parseEncodeDeck 口径一致）。
 * parseEncodeDeck：≤120 种、单种 1..40 张；组卡器在此之上加总量上限（R-11）。
 */

/** 标准卡组 30 张 */
export const DECK_STANDARD_SIZE = 30;
/** 雷纳索尔 40 张卡组：组卡器总量硬上限 */
export const DECK_MAX_SIZE = 40;
/** 与 ipcSchema.parseEncodeDeck 同口径：卡种上限 / 单种张数上限 */
const ENCODE_MAX_KINDS = 120;
const ENCODE_MAX_COPIES = 40;

interface BuilderCardLike {
  dbfId: number;
  count: number;
  cardClass?: string;
  /** 多职业牌的全部职业（卡库 `classes`，宿主 search-cards / decode-deck 下发；NEW-w2-deck-matches-01） */
  classes?: readonly string[];
}

type BuilderDraftProblem =
  'empty' | 'noClass' | 'tooMany' | 'tooManyKinds' | 'badCount' | 'classConflict' | 'incomplete';

/**
 * 职业冲突（与 Rust `hm_contract::deck_rules::class_conflict` 同口径，contractVectors 对拍）：牌的职业集合 =
 * 非空的 `classes`（多职业牌），否则 `cardClass`；任一职业等于所选职业或中立即不冲突，集合为空也不冲突。
 * 此前只看单值 `cardClass`，而宿主搜卡按 `classes` 命中——选死亡骑士能搜到的双职业牌（HUNTER /
 * [DEATHKNIGHT, HUNTER]）一加进草稿就报冲突（NEW-w2-deck-matches-01）。
 */
function builderCardClassConflict(cards: readonly BuilderCardLike[], klass: string): boolean {
  const want = klass.trim().toUpperCase();
  if (!want) return false;
  return cards.some((c) => {
    const multi = (c.classes ?? []).filter((k) => !!k);
    const have = multi.length ? multi : c.cardClass ? [c.cardClass] : [];
    return (
      have.length > 0 &&
      !have.some((k) => {
        const up = k.toUpperCase();
        return up === want || up === 'NEUTRAL';
      })
    );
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

type BuilderAddVerdict = 'ok' | 'copies' | 'full';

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

/**
 * 卡名整理序（IR2-A-12）：与 Rust `hm_core::collate::compare_card_name` 同一口径——ICU `zh-Hans-CN`
 * 默认整理（汉字按拼音、汉字排在拉丁字母之前），**不随界面语言、也不随系统区域变**。卡组页 / 悬浮层
 * 记牌器的行由 Rust VM 按「费用 → 卡名」用它排好（`hm-core` `tracker/deck.rs`），组卡器草稿用同一口径
 * 才与之逐行一致。此前是无参 `localeCompare`：取 WebView2 的默认区域（= Windows 显示语言），英文系统 +
 * 中文界面时同费卡按码点 / 部首序排，与卡组页不同。Rust 侧注释写明其实现与
 * `Intl.Collator(['zh-Hans-CN','zh'])` 在 24796 个快照卡名上逐字一致。
 */
const CARD_NAME_COLLATOR = new Intl.Collator(['zh-Hans-CN', 'zh']);

/** 组卡器草稿行序：费用升序 → 卡名（IR2-A-12，与 Rust 卡组 VM 行同口径，见 CARD_NAME_COLLATOR） */
export function compareBuilderDraftCards(
  a: { cost: number; name: string },
  b: { cost: number; name: string },
): number {
  return a.cost - b.cost || CARD_NAME_COLLATOR.compare(a.name, b.name);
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

type BuilderEncodeProblem = 'empty' | 'tooMany' | 'tooManyKinds' | 'badCount';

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
