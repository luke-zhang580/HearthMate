/**
 * onAppReady 步骤：构造 Tracker 并接线 onChange / onMatch（竞技场模式同步、好友局过滤、
 * 段位/战棋分数补录、侧车补录排队、战绩落库）与卡库 onChange。
 */
import type { ArchetypeDb } from '../archetypes';
import { retryPendingArenaDecks } from '../arenaDeckSync';
import { arenaModeFromGameType, arenaModeKnown } from '../arenaStore';
import { userDataFile } from '../fsSafe';
import type { AppContext } from '../mainContext';
import { rememberPendingSidecarEnrichment } from '../mainIntegrations';
import { rankForFormat } from '../memoryReader';
import { PENDING_MATCHES_FILE, PendingMatchSpill } from '../pendingMatches';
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
  ctx.tracker.matchSpill = new PendingMatchSpill(userDataFile(deps.userData, PENDING_MATCHES_FILE));
  ctx.tracker.onMatch = (m) => {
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
    // 落库先于一切副作用（T-25）：appendUnique 抛错进入 tracker 的重试队列，
    // 重试时不会重放竞技场模式切换 / revision 递增 / 侧车补录排队。
    ctx.matches.appendUnique(m);
    // 冷启动 catchup 重放同样回写模式（A-07）：setCurrentMode 按对局时间定位轮次，
    // 历史对局不会误改活跃轮，因此无需再按 context.catchup 分支
    const arenaMode = arenaModeFromGameType(m.gameType);
    if (arenaModeKnown(arenaMode) && ctx.arenaStore.setCurrentMode(arenaMode, m.ts)) {
      ctx.arenaRevision++;
    }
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
    retryPendingArenaDecks({
      store: ctx.arenaStore,
      cardIdOf: (dbf) => ctx.cardsDb.getByDbf(dbf)?.id,
      pendingCodes: ctx.arenaQueueDeckCodes,
      rarityOf: (id) => ctx.cardsDb.get(id)?.rarity,
    });
    ctx.arenaRevision++;
    broadcast();
  };
  // 上次退出时落库失败并 spill 的战绩：onMatch 接线完成后立即重投（T-02）
  ctx.tracker.replayPendingMatchSpill();
}
