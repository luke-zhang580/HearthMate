/**
 * onAppReady 步骤：构造 Tracker 并接线 onChange / onMatch（竞技场模式同步、好友局过滤、
 * 段位/战棋分数补录、侧车补录排队、战绩落库）与卡库 onChange。
 */
import type { ArchetypeDb } from '../archetypes';
import { arenaModeFromGameType, arenaModeKnown, arenaModeShouldApplyOnMatch } from '../arenaStore';
import { userDataFile } from '../fsSafe';
import type { AppContext } from '../mainContext';
import { rememberPendingSidecarEnrichment } from '../mainIntegrations';
import { rankForFormat } from '../memoryReader';
import { QualityStore } from '../quality';
import { matchRecordKey, shouldEnqueueSidecarEnrichment } from '../stats';
import { shouldPersistMatch, Tracker } from '../tracker';

export function initTracker(
  ctx: AppContext,
  deps: { userData: string; archetypes: ArchetypeDb; broadcast: () => void },
): void {
  const { broadcast } = deps;
  ctx.tracker = new Tracker(
    ctx.cardsDb,
    () => ctx.settings.all,
    new QualityStore(userDataFile(deps.userData, 'quality.json')),
    deps.archetypes,
  );
  ctx.tracker.onChange = broadcast;
  ctx.tracker.onMatch = (m, context) => {
    if (arenaModeShouldApplyOnMatch(context.catchup)) {
      const mode = arenaModeFromGameType(m.gameType);
      if (arenaModeKnown(mode) && ctx.arenaStore.setCurrentMode(mode, m.ts)) ctx.arenaRevision++;
    }
    // 好友挑战按设置过滤：不落库（对局内记牌与结果展示不受影响）
    if (!shouldPersistMatch(m, ctx.settings.all)) {
      broadcast();
      return;
    }
    if (m.gameType?.startsWith('GT_BATTLEGROUNDS')) {
      const rating = ctx.memoryReader?.current?.bgRating;
      if (typeof rating === 'number' && Number.isFinite(rating) && rating > 0) {
        m = { ...m, bgRating: Math.max(0, Math.min(30_000, Math.round(rating))) };
      }
    } else {
      const medal = rankForFormat(ctx.memoryReader?.current?.rankDetail, m.formatType);
      if (medal) m = { ...m, rank: medal };
    }
    ctx.matches.appendUnique(m);
    const enrichKind = m.gameType?.startsWith('GT_BATTLEGROUNDS') ? 'bg' : 'ladder';
    if (
      shouldEnqueueSidecarEnrichment({
        endedAt: m.ts,
        now: Date.now(),
        kind: enrichKind,
        bgRating: m.bgRating,
        rank: m.rank,
      })
    ) {
      rememberPendingSidecarEnrichment({
        key: matchRecordKey(m),
        kind: enrichKind,
        formatType: m.formatType,
      });
    }
    ctx.matchesRevision++;
    // 竞技场 W/L 来自全历史战绩；同模式的后续比赛也必须让页面重新取数。
    ctx.arenaRevision++;
    ctx.rematchCache = null;
    broadcast();
  };
  ctx.cardsDb.onChange = () => {
    ctx.tracker.refreshNames();
    ctx.arenaRevision++;
    broadcast();
  };
}
