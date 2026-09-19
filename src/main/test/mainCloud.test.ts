import test from 'node:test';
import assert from 'node:assert/strict';
import { createAppContext } from '../mainContext';
import {
  initMainCloud,
  bgLeaderboardWanted,
  refreshBgLeaderboard,
  resetBgLeaderboardBackoff,
  bgLeaderboardRefreshBlocked,
  BG_LEADERBOARD_REFRESH_MS,
  BG_LEADERBOARD_RETRY_MS,
} from '../mainCloud';
import { BG_LEADERBOARD_MAX_PAGES } from '../bgLeaderboard';
import type { Tracker } from '../tracker';

/** 只提供战棋榜调度会问到的两件事；其余一律不该被碰 */
function trackerStub(opts: { bg?: boolean; gameType?: string }): Tracker {
  return {
    bgVM: () => (opts.bg ? ({} as never) : null),
    gameTypeNow: () => opts.gameType,
  } as unknown as Tracker;
}

test('bgLeaderboardRefreshBlocked：成功锁 60 分钟，失败只锁短窗口', () => {
  assert.equal(BG_LEADERBOARD_REFRESH_MS, 60 * 60 * 1000);
  assert.equal(BG_LEADERBOARD_RETRY_MS, 2 * 60 * 1000);
  const now = 10_000_000;
  assert.equal(bgLeaderboardRefreshBlocked(now, 0, 0), false, '从未成功不得当成刚刷新');
  assert.equal(bgLeaderboardRefreshBlocked(now, now - 60_000, 0), true);
  assert.equal(bgLeaderboardRefreshBlocked(now, 0, now - 60_000), true);
  assert.equal(bgLeaderboardRefreshBlocked(now, 0, now - BG_LEADERBOARD_RETRY_MS - 1), false);
  assert.equal(bgLeaderboardRefreshBlocked(now, now - BG_LEADERBOARD_REFRESH_MS - 1, 0), false);
});

test('refreshBgLeaderboard：全失败不更新成功时间戳，短窗口后允许重试', async () => {
  resetBgLeaderboardBackoff();
  const ctx = createAppContext();
  ctx.tracker = trackerStub({ bg: true });
  let broadcasts = 0;
  initMainCloud({
    ctx,
    broadcast() {
      broadcasts += 1;
    },
    bundledDataFiles: () => [],
  });
  const origFetch = globalThis.fetch;
  let fetchCount = 0;
  globalThis.fetch = (async () => {
    fetchCount += 1;
    throw new Error('leaderboard down');
  }) as typeof fetch;
  const warn = console.warn;
  const warnings: string[] = [];
  console.warn = (...args: unknown[]) => {
    warnings.push(args.map(String).join(' '));
  };
  try {
    await refreshBgLeaderboard(1_000);
    assert.equal(ctx.bgLeaderboardFetchedAt, 0, '全失败不得盖章成功时间戳');
    assert.equal(ctx.bgLeaderboardRows.length, 0);
    assert.equal(broadcasts, 0);
    assert.ok(warnings.some((w) => /bg leaderboard/.test(w)));
    const afterFail = fetchCount;
    assert.ok(afterFail >= 1);
    await refreshBgLeaderboard(1_000 + 60_000);
    assert.equal(fetchCount, afterFail, '短退避窗口内不得重试');
    await refreshBgLeaderboard(1_000 + BG_LEADERBOARD_RETRY_MS + 1);
    assert.ok(fetchCount > afterFail, '短窗口过后应允许再拉');
    assert.equal(ctx.bgLeaderboardFetchedAt, 0);
  } finally {
    console.warn = warn;
    globalThis.fetch = origFetch;
    resetBgLeaderboardBackoff();
  }
});

test('战棋榜只在战棋模式下刷新：非战棋时一次请求也不发（WP-D 未完成项 2）', async () => {
  resetBgLeaderboardBackoff();
  const ctx = createAppContext();
  initMainCloud({ ctx, broadcast() {}, bundledDataFiles: () => [] });
  const origFetch = globalThis.fetch;
  let fetchCount = 0;
  globalThis.fetch = (async () => {
    fetchCount += 1;
    throw new Error('should not be called');
  }) as typeof fetch;
  try {
    // 构筑对局：bgVM 为空、gameType 也不是战棋
    ctx.tracker = trackerStub({ bg: false, gameType: 'GT_RANKED' });
    await refreshBgLeaderboard(1_000);
    assert.equal(fetchCount, 0, '非战棋模式不得向暴雪官网发请求');
    assert.equal(ctx.bgLeaderboardFetchedAt, 0, '连时间戳都不该被这条路径碰');

    // bgVM 尚未成形（刚进本局），但对局元数据已经写明是战棋：照常刷
    ctx.tracker = trackerStub({ bg: false, gameType: 'GT_BATTLEGROUNDS_DUO' });
    await refreshBgLeaderboard(2_000);
    assert.ok(fetchCount > 0, 'gameType 已是战棋时应当开始拉榜');
  } finally {
    globalThis.fetch = origFetch;
    resetBgLeaderboardBackoff();
  }
});

test('bgLeaderboardWanted：bgVM 与 gameType 取并集，两者都不成立才跳过', () => {
  assert.equal(bgLeaderboardWanted(true, undefined), true);
  assert.equal(bgLeaderboardWanted(false, 'GT_BATTLEGROUNDS'), true);
  assert.equal(bgLeaderboardWanted(false, 'GT_BATTLEGROUNDS_DUO'), true);
  assert.equal(bgLeaderboardWanted(false, 'GT_RANKED'), false);
  assert.equal(bgLeaderboardWanted(false, undefined), false);
});

test('每区页数降到 4 页：请求预算是原先的一半（B-23 的续）', () => {
  assert.equal(BG_LEADERBOARD_MAX_PAGES, 4);
});
