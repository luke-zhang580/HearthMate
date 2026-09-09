/**
 * 战棋官方榜 MMR：公开 leaderboardsData，失败不下伪分。
 *
 * 【真实响应形状】（2026-09-09 实测 hearthstone.blizzard.com，US / CN 均可）：
 * `{ seasonId, leaderboard: { rows: [{ rank, accountid, rating }, …] }, regions, region }`
 * `accountid` 是 BattleTag 的昵称部分，**不含** `#discriminator`；每页 25 行，无分页元数据。
 * Power.log 里的玩家名是完整 BattleTag（`Foo#1234`），因此匹配必须按 `#` 前昵称归一
 * （B-03）；旧实现要求完整 BattleTag 精确相等，实际几乎恒不命中。
 * 代价：昵称跨区不唯一，同名玩家取榜单顺序里的第一条（不可避免，UI 只作参考）。
 */
export const BG_LEADERBOARD_REGIONS = ['US', 'EU', 'AP', 'CN'] as const;
export type BgLeaderboardRegion = (typeof BG_LEADERBOARD_REGIONS)[number];

/** 每页固定 25 行（实测）；少于 25 行即视为最后一页 */
export const BG_LEADERBOARD_PAGE_SIZE = 25;
/**
 * 每区最多抓取的页数（B-23）：以前只抓第 1 页 25 行（US 区实测 32 页），命中率极低。
 * 8 页 = 200 行 / 区，4 区共 32 次请求 / 30 分钟，与 bgLeaderboardUrl 的钳制上限一致。
 */
export const BG_LEADERBOARD_MAX_PAGES = 8;

export interface BgLeaderboardRow {
  name: string;
  rating: number;
  rank?: number;
}

export function bgLeaderboardUrl(region: BgLeaderboardRegion, page: number): string {
  const p = Math.min(BG_LEADERBOARD_MAX_PAGES, Math.max(1, Math.floor(page)));
  return `https://hearthstone.blizzard.com/en-us/api/community/leaderboardsData?region=${region}&leaderboardId=battlegrounds&page=${p}`;
}

export function parseBgLeaderboardRows(json: unknown): BgLeaderboardRow[] {
  if (!json || typeof json !== 'object') return [];
  const board = (json as { leaderboard?: unknown }).leaderboard;
  const rows = board && typeof board === 'object' ? (board as { rows?: unknown }).rows : undefined;
  if (!Array.isArray(rows)) return [];
  const out: BgLeaderboardRow[] = [];
  for (const row of rows) {
    if (!row || typeof row !== 'object') continue;
    const r = row as { accountid?: unknown; rating?: unknown; rank?: unknown };
    const name = typeof r.accountid === 'string' ? r.accountid.trim() : '';
    const rating = typeof r.rating === 'number' && Number.isFinite(r.rating) ? r.rating : NaN;
    if (!name || name.length > 64 || !Number.isFinite(rating) || rating <= 0) continue;
    const entry: BgLeaderboardRow = { name, rating: Math.round(rating) };
    if (typeof r.rank === 'number' && Number.isFinite(r.rank) && r.rank > 0) {
      entry.rank = Math.floor(r.rank);
    }
    out.push(entry);
    if (out.length >= 200) break;
  }
  return out;
}

/**
 * 匹配键：去掉 `#discriminator`、去首尾空白、小写。
 * 榜单 accountid 本就无 `#`，Power.log 的 `Foo#1234` 归一后同为 `foo`。
 */
export function leaderboardNameKey(rawName: string | undefined | null): string {
  if (!rawName) return '';
  const hash = rawName.indexOf('#');
  return (hash >= 0 ? rawName.slice(0, hash) : rawName).trim().toLowerCase();
}

/** 榜单索引：按 rows 数组身份缓存（B-23：每次广播不再全表 toLowerCase） */
const indexCache = new WeakMap<readonly BgLeaderboardRow[], Map<string, BgLeaderboardRow>>();

export function leaderboardIndex(
  rows: readonly BgLeaderboardRow[],
): ReadonlyMap<string, BgLeaderboardRow> {
  const cached = indexCache.get(rows);
  if (cached) return cached;
  const index = new Map<string, BgLeaderboardRow>();
  for (const row of rows) {
    const key = leaderboardNameKey(row.name);
    // 同名取榜单顺序里的第一条（合并时按区顺序 / 名次顺序）
    if (key && !index.has(key)) index.set(key, row);
  }
  indexCache.set(rows, index);
  return index;
}

export function matchLeaderboardName(
  rows: readonly BgLeaderboardRow[],
  rawName: string | undefined,
): BgLeaderboardRow | undefined {
  const want = leaderboardNameKey(rawName);
  if (!want) return undefined;
  return leaderboardIndex(rows).get(want);
}

export function lookupOppMmr(
  rows: readonly BgLeaderboardRow[],
  names: readonly (string | undefined)[],
): { name: string; rating: number; rank?: number }[] {
  const out: { name: string; rating: number; rank?: number }[] = [];
  const seen = new Set<string>();
  for (const name of names) {
    const hit = matchLeaderboardName(rows, name);
    if (!hit) continue;
    const key = leaderboardNameKey(hit.name);
    if (seen.has(key)) continue;
    seen.add(key);
    out.push({
      name: hit.name,
      rating: hit.rating,
      ...(hit.rank != null ? { rank: hit.rank } : {}),
    });
  }
  return out;
}

/**
 * 合并多区多页：按归一键去重（先到先得）。返回新数组，便于 leaderboardIndex 按身份缓存。
 */
export function mergeBgLeaderboardRows(
  pages: readonly (readonly BgLeaderboardRow[])[],
): BgLeaderboardRow[] {
  const merged: BgLeaderboardRow[] = [];
  const seen = new Set<string>();
  for (const page of pages) {
    for (const row of page) {
      const key = leaderboardNameKey(row.name);
      if (!key || seen.has(key)) continue;
      seen.add(key);
      merged.push(row);
    }
  }
  return merged;
}

/**
 * 顺序抓取一个区的多页：某页失败或不足一页即停（后续页无意义）。
 * fetchPage 抛错时视为该页失败；至少一页成功即返回已得行，全部失败返回 null。
 */
export async function fetchBgLeaderboardRegion(
  region: BgLeaderboardRegion,
  fetchPage: (url: string) => Promise<unknown>,
  maxPages: number = BG_LEADERBOARD_MAX_PAGES,
): Promise<BgLeaderboardRow[] | null> {
  const pages: BgLeaderboardRow[][] = [];
  let anyOk = false;
  for (let page = 1; page <= Math.max(1, maxPages); page++) {
    let rows: BgLeaderboardRow[];
    try {
      rows = parseBgLeaderboardRows(await fetchPage(bgLeaderboardUrl(region, page)));
    } catch {
      break;
    }
    anyOk = true;
    pages.push(rows);
    if (rows.length < BG_LEADERBOARD_PAGE_SIZE) break;
  }
  return anyOk ? mergeBgLeaderboardRows(pages) : null;
}
