/**
 * 卡库 ready 时的状态行（IR-C-09 ③ / IR-E-13）：ui/cardsStatus.cardsReadyRow。
 *
 * 旧实现卡库落后于游戏一律 warn「正在后台更新」：宿主按 30 min 节流、HearthstoneJSON 没发布新 build 时
 * 只探不下，整个补丁日都在「更新」，这一行又没有动作，却计入结论条「有 1 项需要处理」；B4-19 拒收 /
 * 下载失败保留旧库时 status 仍是 ready，原因只在 cardsDb.error，界面不显示。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import { importRenderer } from './fixtures/dom';

interface Row {
  text: string;
  kind: 'ok' | 'warn' | 'info';
  refresh: boolean;
}

interface CardsStatusModule {
  cardsReadyRow(
    db: Record<string, unknown>,
    lang: string,
    plural: (key: string, n: number, vars: Record<string, string | number>) => string,
    fmt: (key: string, vars: Record<string, string | number>) => string,
  ): Row;
}

const fmt = (key: string, vars: Record<string, string | number>): string =>
  `${key}:${Object.keys(vars).sort().join(',')}`;
/** 复数插值替身：记下传进来的计数，文案形状同 fmt（便于断言调用点确实走复数路径） */
const pluralCalls: Array<[string, number]> = [];
const plural = (key: string, n: number, vars: Record<string, string | number>): string => {
  pluralCalls.push([key, n]);
  return fmt(key, vars);
};

const READY = { status: 'ready', locale: 'zhCN', count: 1000, build: 100 };
const NEXT_AT = Date.UTC(2026, 8, 24, 12, 30);

test('落后于游戏：等待数据源是 info（不计入待处理）、连不上是 warn（IR2-E-18 数据降级），都给下次时刻与立即刷新', async () => {
  const { cardsReadyRow } = await importRenderer<CardsStatusModule>('ui/cardsStatus.js');
  const waiting = cardsReadyRow(
    { ...READY, gameBuild: 101, latestBuild: 100, catchupNextAt: NEXT_AT },
    'zh-CN',
    plural,
    fmt,
  );
  assert.equal(waiting.kind, 'info', '等待数据源不是需要用户处理的问题');
  assert.ok(waiting.text.startsWith('cards.behindGameWaiting:'), waiting.text);
  assert.ok(waiting.text.includes('cards.nextCheck:time'), `要给下次自动检查时刻：${waiting.text}`);
  assert.equal(waiting.refresh, true, '给「立即刷新」');

  const offline = cardsReadyRow({ ...READY, gameBuild: 101 }, 'zh-CN', plural, fmt);
  // IR2-E-18：落后且连不上数据源是数据降级（新卡显示成编号、不会自己好）——至少 warn，计入待处理
  assert.equal(offline.kind, 'warn');
  assert.equal(offline.refresh, true);
  assert.ok(offline.text.startsWith('cards.behindGameOffline:'), offline.text);
  assert.ok(!offline.text.includes('cards.nextCheck'), '还没试过就不编一个时刻');

  const updating = cardsReadyRow(
    { ...READY, gameBuild: 101, latestBuild: 101 },
    'zh-CN',
    plural,
    fmt,
  );
  assert.ok(updating.text.startsWith('cards.behindGame:'), '数据源已有新 build：正在后台更新');
  assert.equal(updating.kind, 'info');
});

test('上次更新失败（B4-19 拒收 / 下载失败）：ready 下也把原因上屏，warn + 立即刷新', async () => {
  const { cardsReadyRow } = await importRenderer<CardsStatusModule>('ui/cardsStatus.js');
  const behind = cardsReadyRow(
    {
      ...READY,
      gameBuild: 101,
      latestBuild: 101,
      catchupNextAt: NEXT_AT,
      error: 'card table: entry count collapsed',
    },
    'zh-CN',
    plural,
    fmt,
  );
  assert.equal(behind.kind, 'warn');
  assert.ok(behind.text.startsWith('cards.behindGameFailed:'), behind.text);
  assert.ok(behind.text.includes('err'), '文案要带原因');
  assert.equal(behind.refresh, true);

  const current = cardsReadyRow({ ...READY, error: 'HTTP 503' }, 'zh-CN', plural, fmt);
  assert.equal(current.kind, 'warn');
  assert.ok(current.text.startsWith('cards.readyWithError:'), current.text);
  assert.ok(current.text.includes('err'));
  // D1-10：带计数的 readyWithError 走复数插值（英文 n = 1 取 .one），计数就是卡库张数
  assert.deepEqual(pluralCalls.at(-1), ['cards.readyWithError', 1000]);

  const ok = cardsReadyRow(READY, 'zh-CN', plural, fmt);
  assert.deepEqual(ok, { text: 'cards.ready:count,locale', kind: 'ok', refresh: false });
});
