/**
 * r7-ui-a 文案 / 元数据类修复的锁（IR2 第二轮审阅，D / G 组）。
 *
 * 只断言「说哪一句、挂哪个键」：行为类断言在 mainR7aDom.test.ts（主窗）与 overlayR7aDom.test.ts（悬浮层）。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import { EN, ZH } from './fixtures/entry';
import { SETTING_ROWS } from '../shared/settingsMeta.js';

const fill = (tpl: string, vars: Record<string, string | number>): string =>
  tpl.replace(/\{(\w+)\}/g, (_m, k: string) => String(vars[k] ?? `{${k}}`));

test('IR2-D-11：对手面板「重逢战绩」主语是我方，英文不再读作对手对你的战绩', () => {
  for (const [lang, dict] of [
    ['zh-CN', ZH],
    ['en-US', EN],
  ] as const) {
    const tpl = dict['overlay.rematch'];
    assert.ok(tpl, `${lang} 缺 overlay.rematch`);
    assert.match(tpl, /\{w\}/, `${lang} 丢了 {w}`);
    assert.match(tpl, /\{l\}/, `${lang} 丢了 {l}`);
  }
  // 「vs you」挂在对手面板上，主语是对手：3 胜 2 负会被读成对手赢了 3 局
  assert.doesNotMatch(EN['overlay.rematch']!, /vs you/i);
  assert.match(fill(EN['overlay.rematch']!, { w: 3, l: 2 }), /^Your record vs this player: 3W-2L$/);
  assert.match(ZH['overlay.rematch']!, /^你与其交手/);
});

test('IR2-D-12：「战棋时间窗」行的说明是时间窗自己的，不再借挂 MMR 的「无其它可选切片」', () => {
  const row = SETTING_ROWS.find((r) => r.key === 'bgTimeSlice');
  assert.ok(row, 'SETTING_ROWS 里找不到 bgTimeSlice 行');
  assert.equal(row.hintKey, 'settings.bgTimeSliceHint');
  assert.equal(row.control.kind, 'select');
  const options = row.control.kind === 'select' ? row.control.options.length : 0;
  assert.equal(options, 3, '时间窗应有三个可选项');
  for (const dict of [ZH, EN]) {
    const hint = dict['settings.bgTimeSliceHint'];
    assert.ok(hint, '缺 settings.bgTimeSliceHint');
    assert.doesNotMatch(hint, /无其它可选切片|no other slice/i);
    assert.match(hint, /mmr-100/);
  }
  assert.equal(ZH['settings.bgMmrHint'], undefined, '旧键已改名，不该留成孤儿');
});
