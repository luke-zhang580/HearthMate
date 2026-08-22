/**
 * 今日会话摘要：本地日历日的 W-L、连胜、战棋场均名次 / 名次墙。
 */
import { matchStreakFrom, todayRecordFrom } from './matchRecord';
import type { SessionRecapVM } from './types';

export function sessionRecapFrom(
  matches: readonly { ts: number; result: string; bgPlace?: number; bgRating?: number }[],
  now = Date.now(),
): SessionRecapVM {
  const wl = todayRecordFrom(matches, now);
  const start = new Date(now);
  start.setHours(0, 0, 0, 0);
  const startTs = start.getTime();
  const today = matches.filter((m) => m.ts >= startTs);
  let tied = 0;
  let bgSum = 0;
  let bgGames = 0;
  let bgTop1 = 0;
  let bgTop4 = 0;
  const bgPlaces = [0, 0, 0, 0, 0, 0, 0, 0];
  const rated: { ts: number; rating: number }[] = [];
  for (const m of today) {
    if (m.result === 'TIED') tied++;
    if (m.bgPlace != null && m.bgPlace > 0) {
      bgSum += m.bgPlace;
      bgGames++;
      const idx = Math.min(8, Math.max(1, Math.floor(m.bgPlace))) - 1;
      bgPlaces[idx]++;
      if (m.bgPlace === 1) bgTop1++;
      if (m.bgPlace <= 4) bgTop4++;
    }
    if (m.bgRating != null && Number.isFinite(m.bgRating) && m.bgRating > 0) {
      rated.push({ ts: m.ts, rating: m.bgRating });
    }
  }
  const streak = matchStreakFrom(today);
  let bgRatingDelta: number | undefined;
  if (rated.length >= 2) {
    rated.sort((a, b) => a.ts - b.ts);
    bgRatingDelta = rated[rated.length - 1]!.rating - rated[0]!.rating;
  }
  return {
    wins: wl.w,
    losses: wl.l,
    tied,
    ...(streak ? { streak } : {}),
    bgGames,
    ...(bgGames ? { bgAvgPlace: Math.round((bgSum / bgGames) * 10) / 10 } : {}),
    ...(bgGames ? { bgPlaces, bgTop1, bgTop4 } : {}),
    ...(bgRatingDelta != null ? { bgRatingDelta } : {}),
  };
}
