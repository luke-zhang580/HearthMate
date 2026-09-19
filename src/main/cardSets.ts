/**
 * 标准 / 竞技场卡池的运行期派生（审阅 L5 / D2 邻项）。
 *
 * 此前两套卡池都是 cards.ts 里手写的系列码白名单：三月轮换或赛季轮换当天不更新仓库，
 * 奥秘助手候选池与生成 / 发现池就系统性错池，且只有「新扩展上线」能被哨兵发现。
 *
 * 现在改为派生 + 回落：
 * - 标准：官网卡牌库 `?set=standard` 列出当前标准合法卡（无需鉴权，带 locale 后每页约 380 KB），
 *   取其 dbfId 回查本地卡表的 set 码即得系列集合；
 * - 竞技场：复用已经在抓的 Firestone `arena/stats/discover/latest`（arenaDiscoverPool）卡 id 反推。
 * 两者都写进 <cacheDir>/card-sets-v1.json，离线启动直接读缓存；
 * 派生失败（上游改版、命中太少、系列数离谱）一律回落 cards.ts 的常量并计 diag，绝不半信半疑地上屏。
 */
import type { CardData } from './cards';

export const CARD_SETS_CACHE_VERSION = 1;

/**
 * 派生结果的可信闸门。上游改版 / 分页截断的表现都是「命中骤减」，用同一道数量闸门覆盖：
 * 标准可收藏卡实测 1200+ 张、系列 5–8 个；竞技场发现池实测数千张、系列 7 个左右。
 * 阈值取得比实测低一档，宁可偶尔回落常量，也不拿半份池子当全量。
 */
export const STANDARD_SETS_MIN_MATCHED = 400;
export const ARENA_SETS_MIN_MATCHED = 150;
export const CARD_SETS_MIN_DISTINCT = 3;
export const CARD_SETS_MAX_DISTINCT = 20;

export type CardSetsSource = 'derived' | 'cache' | 'builtin';

export interface CardSetsDerivation {
  sets: string[];
  /** 回查到 set 码的卡数（诊断用：突然变小就是上游改版或卡表没跟上） */
  matched: number;
}

export type CardSetsDeriveResult =
  ({ ok: true } & CardSetsDerivation) | { ok: false; reason: string; matched: number };

/**
 * 由「一组卡（dbfId 或 cardId）」反推系列集合。setOf 回查不到的卡直接跳过——
 * 本地卡表比上游旧一个补丁时，新卡查不到很正常，闸门看的是命中数而不是缺口数。
 */
export function deriveSetsFrom<T>(
  items: Iterable<T>,
  setOf: (item: T) => string | undefined,
  minMatched: number,
): CardSetsDeriveResult {
  const sets = new Set<string>();
  let matched = 0;
  for (const item of items) {
    const set = setOf(item);
    if (!set) continue;
    matched++;
    sets.add(set);
  }
  if (matched < minMatched) {
    return { ok: false, reason: `matched ${matched} < ${minMatched}`, matched };
  }
  if (sets.size < CARD_SETS_MIN_DISTINCT || sets.size > CARD_SETS_MAX_DISTINCT) {
    return { ok: false, reason: `distinct sets ${sets.size} out of range`, matched };
  }
  return { ok: true, sets: [...sets].sort(), matched };
}

/* ---------------------------------------------------------------------------
 * 官网卡牌库：当前标准合法卡
 * ------------------------------------------------------------------------- */

/** 与 officialCards.ts 同一个公开端点；`set=standard` 由暴雪按轮换维护，不需要我们跟版本 */
export const OFFICIAL_CARDS_API = 'https://hearthstone.blizzard.com/en-us/api/cards';
/** 带 locale 时文本字段只返回一种语言，整页从 2.8 MB 降到约 380 KB */
export const OFFICIAL_STANDARD_PAGE_SIZE = 500;
export const OFFICIAL_STANDARD_MAX_PAGES = 8;
export const OFFICIAL_STANDARD_MAX_BYTES = 8 * 1024 * 1024;

export function officialStandardPageUrl(page: number): string {
  return (
    `${OFFICIAL_CARDS_API}?set=standard&collectible=1&locale=en_US` +
    `&pageSize=${OFFICIAL_STANDARD_PAGE_SIZE}&page=${page}`
  );
}

export interface OfficialCardsPage {
  dbfIds: number[];
  pageCount: number;
}

/** 解析一页官网卡表；结构不符返回 undefined（调用方视为派生失败，回落常量）。 */
export function parseOfficialCardsPage(json: unknown): OfficialCardsPage | undefined {
  if (!json || typeof json !== 'object' || Array.isArray(json)) return undefined;
  const o = json as Record<string, unknown>;
  if (!Array.isArray(o.cards)) return undefined;
  const pageCount =
    typeof o.pageCount === 'number' && Number.isSafeInteger(o.pageCount) && o.pageCount > 0
      ? o.pageCount
      : 1;
  const dbfIds: number[] = [];
  for (const item of o.cards) {
    if (!item || typeof item !== 'object' || Array.isArray(item)) return undefined;
    const id = (item as Record<string, unknown>).id;
    if (typeof id !== 'number' || !Number.isSafeInteger(id) || id <= 0) return undefined;
    dbfIds.push(id);
  }
  return { dbfIds, pageCount: Math.min(pageCount, OFFICIAL_STANDARD_MAX_PAGES) };
}

/* ---------------------------------------------------------------------------
 * 磁盘缓存
 * ------------------------------------------------------------------------- */

export interface CardSetsCache {
  v: number;
  /** 派生时的 HearthstoneJSON build；build 未变就不必重新派生 */
  build?: number;
  standard?: string[];
  arena?: string[];
}

function sanitizeSetList(v: unknown): string[] | undefined {
  if (!Array.isArray(v)) return undefined;
  if (v.length < CARD_SETS_MIN_DISTINCT || v.length > CARD_SETS_MAX_DISTINCT) return undefined;
  const out: string[] = [];
  for (const item of v) {
    if (typeof item !== 'string' || !item || item.length > 64) return undefined;
    out.push(item);
  }
  return out;
}

export function decodeCardSetsCache(text: string): CardSetsCache | undefined {
  let parsed: unknown;
  try {
    parsed = JSON.parse(text) as unknown;
  } catch {
    return undefined;
  }
  if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) return undefined;
  const o = parsed as Record<string, unknown>;
  if (o.v !== CARD_SETS_CACHE_VERSION) return undefined;
  const build =
    typeof o.build === 'number' && Number.isSafeInteger(o.build) && o.build > 0
      ? o.build
      : undefined;
  const standard = sanitizeSetList(o.standard);
  const arena = sanitizeSetList(o.arena);
  if (!standard && !arena) return undefined;
  return {
    v: CARD_SETS_CACHE_VERSION,
    ...(build !== undefined ? { build } : {}),
    ...(standard ? { standard } : {}),
    ...(arena ? { arena } : {}),
  };
}

/* ---------------------------------------------------------------------------
 * 诊断
 * ------------------------------------------------------------------------- */

export interface CardSetsPoolStatus {
  source: CardSetsSource;
  /** 当前生效的系列码（已排序），供状态页与测试比对 */
  sets: string[];
  matched?: number;
  /** 最近一次派生失败的原因；成功或从未尝试时缺省 */
  lastError?: string;
  /** 累计派生失败次数（diag：上游长期改版时会一路涨） */
  failures: number;
}

export interface CardSetsStatus {
  standard: CardSetsPoolStatus;
  arena: CardSetsPoolStatus;
}

/** 由 cards.ts 复用：把 CardData 的 set 字段取出来（跳过无 set 的卡） */
export function setOfCard(card: Pick<CardData, 'set'> | undefined): string | undefined {
  return card?.set || undefined;
}
