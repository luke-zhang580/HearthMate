/**
 * 战棋官方榜 MMR：公开 leaderboardsData，失败不下伪分。
 */
export const BG_LEADERBOARD_REGIONS = ['US', 'EU', 'AP'] as const;
export type BgLeaderboardRegion = (typeof BG_LEADERBOARD_REGIONS)[number];

export interface BgLeaderboardRow {
  name: string;
  rating: number;
  rank?: number;
}

export function isBgLeaderboardRegion(v: unknown): v is BgLeaderboardRegion {
  return v === 'US' || v === 'EU' || v === 'AP';
}

export function bgLeaderboardUrl(region: BgLeaderboardRegion, page: number): string {
  const p = Math.min(10, Math.max(1, Math.floor(page)));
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

export function matchLeaderboardName(
  rows: readonly BgLeaderboardRow[],
  rawName: string | undefined,
): BgLeaderboardRow | undefined {
  if (!rawName) return undefined;
  const want = rawName.trim().toLowerCase();
  if (!want) return undefined;
  for (const row of rows) {
    if (row.name.toLowerCase() === want) return row;
  }
  return undefined;
}

export function lookupOppMmr(
  rows: readonly BgLeaderboardRow[],
  names: readonly (string | undefined)[],
): { name: string; rating: number; rank?: number }[] {
  const out: { name: string; rating: number; rank?: number }[] = [];
  const seen = new Set<string>();
  for (const name of names) {
    const hit = matchLeaderboardName(rows, name);
    if (!hit || seen.has(hit.name.toLowerCase())) continue;
    seen.add(hit.name.toLowerCase());
    out.push({
      name: hit.name,
      rating: hit.rating,
      ...(hit.rank != null ? { rank: hit.rank } : {}),
    });
  }
  return out;
}
