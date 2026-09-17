/** Worker 内存卡库 freshness：7 天内且未标 stale 才复用 */
export const BG_SIM_CARDS_TTL_MS = 7 * 24 * 60 * 60 * 1000;
/** 刷新失败后的最短再试间隔，避免断网时每局打官方接口 */
export const BG_SIM_CARDS_REFRESH_RETRY_MS = 30 * 60 * 1000;

/** pro worker 是否该重新抓卡库（无卡 / TTL 过期 / 已陈旧且过了再试窗）。 */
export function bgSimCardsNeedRefresh(opts: {
  hasCards: boolean;
  fetchedAt: number;
  stale: boolean;
  lastAttempt: number;
  now: number;
  ttlMs?: number;
  retryMs?: number;
}): boolean {
  if (!opts.hasCards) return true;
  const ttl = opts.ttlMs ?? BG_SIM_CARDS_TTL_MS;
  const retry = opts.retryMs ?? BG_SIM_CARDS_REFRESH_RETRY_MS;
  const fresh = opts.fetchedAt > 0 && opts.now - opts.fetchedAt <= ttl && !opts.stale;
  if (fresh) return false;
  return opts.now - opts.lastAttempt >= retry;
}
