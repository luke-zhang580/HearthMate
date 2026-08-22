/**
 * 衍生卡关系数据：来自炉石官网卡牌库的内部 API（hearthstone.blizzard.com/en-us/api/cards），
 * 该数据源与 develop.battle.net 官方 Game Data API 同构，包含：
 * - childIds：母卡 → 衍生卡（如 动物伙伴 → 迅猛豹/雷欧克/米沙）
 * - parentId：衍生卡 → 母卡
 * 均以 dbfId 表示。项目内置一份快照（data/related-cards.json），
 * 应用内点击"刷新卡牌数据"或运行 `npm run fetch-related` 可更新。
 *
 * 关于增量刷新（P2-23a，2026-08-15 实测结论）：官网 API 响应带稳定弱 ETag
 * （W/"..."，同一页两次请求一致），但服务端不处理条件请求——携带原 ETag 的
 * If-None-Match 仍返回 200 全量（node fetch 精确复验，排除代理/引号转义因素），
 * 也没有 Last-Modified。因此维持全量分页重拉（约 4MB/40 请求，仅手动触发）。
 * 若官方将来支持 304：在 fetchPage 记录 page=1 的 ETag，refreshRelated 先对
 * page=1 发条件请求，304 则整轮短路。
 */

import { HEARTHMATE_USER_AGENT, readJsonResponseLimited } from './fetchSafe';

export interface RelatedData {
  /** dbfId -> 衍生卡 dbfId 列表 */
  children: Record<string, number[]>;
  /** dbfId -> 母卡 dbfId */
  parents: Record<string, number>;
}

export function emptyRelatedData(): RelatedData {
  return { children: {}, parents: {} };
}

const MAX_CHILDREN_PER_CARD = 1_000;
const MAX_RELATED_ENTRIES = 50_000;
const MAX_RELATED_EDGES = 250_000;

function isDbfId(v: unknown): v is number {
  return typeof v === 'number' && Number.isSafeInteger(v) && v > 0;
}

function isDbfKey(v: string): boolean {
  return /^[1-9]\d*$/.test(v) && Number.isSafeInteger(Number(v));
}

/**
 * RelatedData 结构校验：children 为 dbfId -> number[]、parents 为 dbfId -> number。
 * 供 CardsDb.loadRelated 在读入磁盘快照时防御截断/损坏的 JSON。
 */
export function isValidRelatedData(v: unknown): v is RelatedData {
  if (!v || typeof v !== 'object' || Array.isArray(v)) return false;
  const o = v as Record<string, unknown>;
  const children = o.children;
  const parents = o.parents;
  if (!children || typeof children !== 'object' || Array.isArray(children)) return false;
  if (!parents || typeof parents !== 'object' || Array.isArray(parents)) return false;
  const childEntries = Object.entries(children as Record<string, unknown>);
  const parentEntries = Object.entries(parents as Record<string, unknown>);
  if (childEntries.length + parentEntries.length > MAX_RELATED_ENTRIES) return false;
  let edgeCount = 0;
  for (const [id, kids] of childEntries) {
    if (!isDbfKey(id) || !Array.isArray(kids) || kids.length > MAX_CHILDREN_PER_CARD) return false;
    edgeCount += kids.length;
    if (edgeCount > MAX_RELATED_EDGES) return false;
    for (const k of kids) if (!isDbfId(k)) return false;
  }
  for (const [id, p] of parentEntries) {
    if (!isDbfKey(id) || !isDbfId(p)) return false;
  }
  return true;
}

/**
 * 抓取失败时抛出的结构化错误：携带失败页码与已尝试次数，
 * 便于上层（CardsDb.refreshRelated）区分瞬时网络故障与持续性问题。
 */
export class RelatedFetchError extends Error {
  constructor(
    message: string,
    readonly page: number,
    readonly attempts: number,
    cause?: unknown,
  ) {
    super(message, { cause });
    this.name = 'RelatedFetchError';
  }
}

const API = 'https://hearthstone.blizzard.com/en-us/api/cards';
const PAGE_SIZE = 500;
const DEFAULT_PAGE_TIMEOUT_MS = 15_000;
/** 每页最多尝试次数（1 次首发 + 2 次重试） */
const DEFAULT_PAGE_MAX_ATTEMPTS = 3;
/** 重试指数退避基数：500ms、1s、2s… */
const DEFAULT_RETRY_BASE_DELAY_MS = 500;
/** 防止异常 pageCount 驱动无界请求。 */
const MAX_PAGE_COUNT = 100;
/** API 请求固定 pageSize=500，响应不得突破该上限。 */
const MAX_CARDS_PER_PAGE = PAGE_SIZE;
/** 即使服务端分页异常，聚合过程也有独立总量上限。 */
const MAX_TOTAL_CARDS = 40_000;

interface CardsPage {
  pageCount: number;
  cards: { id: number; childIds?: number[]; parentId?: number }[];
}

function sleep(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

async function fetchPage(page: number, timeoutMs: number): Promise<CardsPage> {
  const url = `${API}?locale=en_US&collectible=0,1&pageSize=${PAGE_SIZE}&page=${page}`;
  const ac = new AbortController();
  const timer = setTimeout(() => ac.abort(), timeoutMs);
  try {
    const res = await fetch(url, {
      headers: { 'User-Agent': HEARTHMATE_USER_AGENT },
      signal: ac.signal,
    });
    if (!res.ok) throw new Error(`HTTP ${res.status} (page ${page})`);
    const raw: unknown = await readJsonResponseLimited(res, 16 * 1024 * 1024);
    if (!raw || typeof raw !== 'object' || Array.isArray(raw)) {
      throw new Error(`invalid cards payload at page ${page}: root`);
    }
    const obj = raw as Record<string, unknown>;
    if (
      !Number.isInteger(obj.pageCount) ||
      (obj.pageCount as number) < 1 ||
      (obj.pageCount as number) > MAX_PAGE_COUNT
    ) {
      throw new Error(`invalid cards payload at page ${page}: pageCount`);
    }
    if (!Array.isArray(obj.cards) || obj.cards.length > MAX_CARDS_PER_PAGE) {
      throw new Error(`invalid cards payload at page ${page}: cards`);
    }
    const cards: CardsPage['cards'] = [];
    for (const value of obj.cards) {
      if (!value || typeof value !== 'object' || Array.isArray(value)) {
        throw new Error(`invalid cards payload at page ${page}: card`);
      }
      const card = value as Record<string, unknown>;
      if (!isDbfId(card.id)) {
        throw new Error(`invalid cards payload at page ${page}: card id`);
      }
      if (
        card.childIds !== undefined &&
        (!Array.isArray(card.childIds) ||
          card.childIds.length > MAX_CHILDREN_PER_CARD ||
          !card.childIds.every(isDbfId))
      ) {
        throw new Error(`invalid cards payload at page ${page}: childIds`);
      }
      if (card.parentId !== undefined && !isDbfId(card.parentId)) {
        throw new Error(`invalid cards payload at page ${page}: parentId`);
      }
      cards.push({
        id: card.id,
        childIds: card.childIds as number[] | undefined,
        parentId: card.parentId as number | undefined,
      });
    }
    return { pageCount: obj.pageCount as number, cards };
  } finally {
    clearTimeout(timer);
  }
}

/** 单页抓取带指数退避重试；全部失败时抛 RelatedFetchError */
async function fetchPageWithRetry(
  page: number,
  timeoutMs: number,
  maxAttempts: number,
  retryBaseDelayMs: number,
  expectedPageCount?: number,
): Promise<CardsPage> {
  let lastErr: unknown;
  for (let attempt = 1; attempt <= maxAttempts; attempt++) {
    try {
      const result = await fetchPage(page, timeoutMs);
      if (expectedPageCount !== undefined && result.pageCount !== expectedPageCount) {
        throw new Error(
          `inconsistent pageCount at page ${page}: expected ${expectedPageCount}, got ${result.pageCount}`,
        );
      }
      return result;
    } catch (e) {
      lastErr = e;
      if (attempt < maxAttempts) {
        await sleep(Math.min(30_000, retryBaseDelayMs * 2 ** (attempt - 1)));
      }
    }
  }
  const reason = lastErr instanceof Error ? lastErr.message : String(lastErr);
  throw new RelatedFetchError(
    `fetch related cards failed at page ${page} after ${maxAttempts} attempts: ${reason}`,
    page,
    maxAttempts,
    lastErr,
  );
}

export async function fetchRelatedFromBlizzard(
  onProgress?: (page: number, pageCount: number) => void,
  timeoutMs = DEFAULT_PAGE_TIMEOUT_MS,
  opts?: { maxAttempts?: number; retryBaseDelayMs?: number },
): Promise<RelatedData> {
  const requestedAttempts = opts?.maxAttempts ?? DEFAULT_PAGE_MAX_ATTEMPTS;
  const maxAttempts =
    Number.isFinite(requestedAttempts) && requestedAttempts > 0
      ? Math.min(10, Math.floor(requestedAttempts))
      : DEFAULT_PAGE_MAX_ATTEMPTS;
  const requestedDelay = opts?.retryBaseDelayMs ?? DEFAULT_RETRY_BASE_DELAY_MS;
  const retryBaseDelayMs =
    Number.isFinite(requestedDelay) && requestedDelay >= 0
      ? Math.min(30_000, requestedDelay)
      : DEFAULT_RETRY_BASE_DELAY_MS;
  const data = emptyRelatedData();
  let totalCards = 0;
  let totalEdges = 0;
  let pageCount: number | undefined;
  for (let page = 1; pageCount === undefined || page <= pageCount; page++) {
    const json = await fetchPageWithRetry(
      page,
      timeoutMs,
      maxAttempts,
      retryBaseDelayMs,
      pageCount,
    );
    if (pageCount === undefined) pageCount = json.pageCount;
    totalCards += json.cards.length;
    if (totalCards > MAX_TOTAL_CARDS) {
      throw new RelatedFetchError(
        `related cards payload exceeds ${MAX_TOTAL_CARDS} cards at page ${page}`,
        page,
        1,
      );
    }
    for (const c of json.cards) {
      if (Array.isArray(c.childIds) && c.childIds.length > 0) {
        totalEdges += c.childIds.length;
        if (totalEdges > MAX_RELATED_EDGES) {
          throw new RelatedFetchError(
            `related cards payload exceeds ${MAX_RELATED_EDGES} relationships at page ${page}`,
            page,
            1,
          );
        }
        data.children[String(c.id)] = c.childIds.slice();
      }
      if (c.parentId !== undefined) {
        data.parents[String(c.id)] = c.parentId;
      }
    }
    onProgress?.(page, pageCount);
  }
  return data;
}
