/**
 * IR-E2-09：入口 DOM 用例的假桥（fixtures/entry.ts `fakeBridge`）缺省回包必须与宿主（Rust handler）同形。
 *
 * 旧版「其余方法一律 `{ ok: true, error: null }`」让没显式 `reply()` 的用例测的是宿主不会发出的形状：
 * `set-match-note` / `analyze-deck` 宿主回裸值，假桥回信封对象（对象真值让笔记分支误判成功）；
 * `get-deck-stats` 缺 `stats`、`backup-data` 缺 `copied` / `path`（io.ts 直接读 `res.copied.length`）、
 * 摘要的 `bg` 缺 `placeSum / top4 / top1 / heroes`；`get-card-details` 直接 reject（宿主从不 reject）。
 * 契约类型能约束的回包在 entry.ts 里 `satisfies` 生成物（编译期防漂移），这里锁住运行期形状。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import { baseState, fakeBridge } from './fixtures/entry';

interface Api {
  setMatchNote(key: string, note: string): Promise<unknown>;
  analyzeDeck(code: string): Promise<unknown>;
  getDeckStats(code: string): Promise<Record<string, unknown>>;
  backupData(): Promise<Record<string, unknown>>;
  getMatchSummary(q: unknown): Promise<Record<string, unknown>>;
  getCardDetails(cardId: string): Promise<Record<string, unknown>>;
  somethingElse(): Promise<Record<string, unknown>>;
}

test('假桥缺省回包与宿主同形：裸值不包信封、必读字段齐全、卡面详情不 reject', async () => {
  const { api } = fakeBridge<Api>(baseState());

  assert.equal(await api.setMatchNote('k', 'n'), true, 'set-match-note 回裸 bool');
  assert.equal(await api.analyzeDeck('AAE'), null, 'analyze-deck 回裸 DeckAnalysis | null');

  const stats = await api.getDeckStats('AAE');
  assert.equal(stats.ok, true);
  const body = stats.stats as Record<string, unknown>;
  assert.ok(body, 'get-deck-stats 带 stats');
  for (const key of [
    'scope',
    'activeLimit',
    'listKey',
    'w',
    'l',
    'tied',
    'total',
    'rate',
    'byOpp',
  ]) {
    assert.ok(key in body, `stats 缺 ${key}`);
  }

  const backup = await api.backupData();
  assert.ok(Array.isArray(backup.copied), 'backup-data 带 copied 数组');
  assert.equal(typeof backup.path, 'string', 'backup-data 带 path');

  const summary = await api.getMatchSummary({});
  const bg = summary.bg as Record<string, unknown>;
  for (const key of ['games', 'placeN', 'placeSum', 'top4', 'top1', 'heroes']) {
    assert.ok(key in bg, `摘要 bg 缺必填字段 ${key}`);
  }

  const details = await api.getCardDetails('CS2_029');
  assert.equal(details.card, null, '未命中回 card: null');
  assert.deepEqual(details.parents, []);
  assert.deepEqual(details.related, []);

  assert.deepEqual(await api.somethingElse(), { ok: true, error: null }, '其余方法仍是通用信封');
});
