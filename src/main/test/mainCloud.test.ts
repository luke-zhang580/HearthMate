import test from 'node:test';
import assert from 'node:assert/strict';
import { createAppContext } from '../mainContext';
import {
  initMainCloud,
  refreshBgLeaderboard,
  resetBgLeaderboardBackoff,
  bgLeaderboardRefreshBlocked,
  BG_LEADERBOARD_REFRESH_MS,
  BG_LEADERBOARD_RETRY_MS,
} from '../mainCloud';

test('bgLeaderboardRefreshBlocked：成功锁 30 分钟，失败只锁短窗口', () => {
  assert.equal(BG_LEADERBOARD_REFRESH_MS, 30 * 60 * 1000);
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
