/**
 * onAppReady 步骤：Arena.log 解析器接线（轮次 / 重抽 / 英雄 / 选牌 / 牌集快照静默提交 / 模式），
 * 以及 contains 快照的静默窗计时器——watcher 会话切换时也要取消，故单独导出。
 */
import { flushPendingArenaQueueCodes, bindArenaQueueDeck } from '../arenaDeckSync';
import { arenaHeroCardClass } from '../arenaPickScore';
import { arenaPickDisplayName } from '../arenaStore';
import {
  ArenaLogParser,
  ARENA_CONTAINS_SETTLE_MS,
  arenaDraftModeEndsRun,
  arenaEventIs,
  arenaShouldFlushContainsOnEvent,
} from '../hs/arenaLog';
import { ensureArenaClassStats } from '../mainCloud';
import type { AppContext } from '../mainContext';
import { generationStillCurrent, hasActiveTimer, timerShouldUnref } from '../overlayPolicy';

function flushArenaQueueDeckCodes(ctx: AppContext): boolean {
  return flushPendingArenaQueueCodes({
    store: ctx.arenaStore,
    cardIdOf: (dbf) => ctx.cardsDb.getByDbf(dbf)?.id,
    pendingCodes: ctx.arenaQueueDeckCodes,
  });
}

/** Tracker 建好后接线：竞技场开局码写入匹配轮次。 */
export function wireArenaQueuedDeck(ctx: AppContext, broadcast: () => void): void {
  const prev = ctx.tracker.decks.onQueued;
  ctx.tracker.decks.onQueued = (block) => {
    prev?.(block);
    if (block.queueKind !== 'arena') return;
    const changed = bindArenaQueueDeck({
      store: ctx.arenaStore,
      deckId: block.deckId,
      code: block.code,
      cardIdOf: (dbf) => ctx.cardsDb.getByDbf(dbf)?.id,
      pendingCodes: ctx.arenaQueueDeckCodes,
    });
    if (changed) {
      ctx.arenaRevision++;
      broadcast();
    }
  };
}

/** 取消待提交的 contains 快照静默窗（并使在途回调失效）。 */
export function cancelArenaContainsTimer(ctx: AppContext): void {
  ctx.arenaContainsGeneration++;
  if (hasActiveTimer(ctx.arenaContainsTimer)) clearTimeout(ctx.arenaContainsTimer);
  ctx.arenaContainsTimer = null;
}

function scheduleArenaContainsFinish(ctx: AppContext, broadcast: () => void): void {
  cancelArenaContainsTimer(ctx);
  const generation = ctx.arenaContainsGeneration;
  ctx.arenaContainsTimer = setTimeout(() => {
    if (!generationStillCurrent(generation, ctx.arenaContainsGeneration)) return;
    ctx.arenaContainsTimer = null;
    ctx.arenaStore.finishContains();
    ctx.arenaRevision++;
    broadcast();
  }, ARENA_CONTAINS_SETTLE_MS);
  if (timerShouldUnref(ctx.arenaContainsTimer)) ctx.arenaContainsTimer.unref();
}

export function initArenaParser(ctx: AppContext, broadcast: () => void): void {
  ctx.arenaParser = new ArenaLogParser();
  ctx.arenaParser.onEvent = (ev) => {
    // 快照逐行 contains 不单独抬 revision / 广播：静默窗结束 finishContains 时一次性广播（A-05）。
    let broadcastNow = true;
    if (arenaShouldFlushContainsOnEvent(ev, hasActiveTimer(ctx.arenaContainsTimer))) {
      cancelArenaContainsTimer(ctx);
      ctx.arenaStore.finishContains();
    }
    if (arenaEventIs(ev, 'begin')) {
      // ev.ts：日志事件时间（与战绩 m.ts 同钟），缺省时 store 回退墙钟（P1-5）
      // catchup 整文件重放必须先清空该 run 的 picks，否则每次启动会把同一选择叠加。
      ctx.arenaStore.beginRun(ev.runKey, ev.ts, {
        resetPicks: ctx.arenaParser.isCatchup,
      });
    } else if (arenaEventIs(ev, 'redraftBegin')) {
      // 重抽：当前 run 显式置位 redrafting（get-arena-runs 透出给前端）；
      // 随后的 OnChoicesAndContents 快照整体替换牌集时自动清除
      ctx.arenaStore.beginRedraft(ev.ts);
    } else if (arenaEventIs(ev, 'hero')) {
      ctx.arenaStore.setHero(ev.heroCardId, ev.snapshot, ev.ts);
      void ensureArenaClassStats(
        arenaHeroCardClass(ev.heroCardId, (id) => ctx.cardsDb.get(id)?.cardClass),
      );
    } else if (arenaEventIs(ev, 'pick')) {
      // 内存侧车若正显示三选一礼包，提交团队面卡时可带上子卡
      const choices = ctx.memoryReader?.current.arenaChoices;
      const packages = ctx.memoryReader?.current.arenaPackages;
      if (choices?.length === 3 && packages?.length === 3) {
        ctx.arenaStore.setPackageMembersOf((faceId) => {
          const idx = choices.indexOf(faceId);
          if (idx < 0) return undefined;
          return packages[idx];
        });
      } else {
        ctx.arenaStore.setPackageMembersOf(undefined);
      }
      const name = arenaPickDisplayName(ev.name, ctx.cardsDb.get(ev.cardId)?.name, ev.cardId);
      ctx.arenaStore.addPick(ev.cardId, name, ev.ts);
    } else if (arenaEventIs(ev, 'containsBegin')) {
      cancelArenaContainsTimer(ctx);
      ctx.arenaStore.beginContains(ev.runKey, ev.relatedRunKey, ev.ts);
      // header-only 也是权威空快照，必须在静默窗后提交。
      scheduleArenaContainsFinish(ctx, broadcast);
      broadcastNow = false;
    } else if (arenaEventIs(ev, 'contains')) {
      ctx.arenaStore.addContains(ev.cardId);
      // OnChoicesAndContents 没有显式结束行；短暂无新 contains 后提交完整快照。
      scheduleArenaContainsFinish(ctx, broadcast);
      broadcastNow = false;
    } else if (arenaEventIs(ev, 'mode')) {
      ctx.arenaStore.setDraftMode(ev.mode);
      if (arenaDraftModeEndsRun(ev.mode)) {
        cancelArenaContainsTimer(ctx);
        ctx.arenaStore.markDone(ev.mode);
      }
    }
    if (flushArenaQueueDeckCodes(ctx)) broadcastNow = true;
    if (!broadcastNow) return;
    ctx.arenaRevision++;
    broadcast();
  };
}
