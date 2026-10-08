/**
 * r7-ui-a 文案 / 元数据类修复的锁（IR2 第二轮审阅，D / G 组）。
 *
 * 只断言「说哪一句、挂哪个键」：行为类断言在悬浮层用例（overlayR7Dom.test.ts 等）；主窗那一半（原 mainR7aDom.test.ts）
 * 随 TS 主窗在 r15 删除，落点见 hm-ui / hm-app 的平移用例（impl/r14/reports/r15-del-main-ts.md）。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as path from 'node:path';
import { EN, ZH } from './fixtures/entry';
import { CONTRACT_VECTORS } from '../shared/contract/vectors.js';
import type { SettingRowSchema } from '../shared/contract/index.js';

/**
 * 设置页行表：r15 起唯一来源是宿主 `settings_ui_schema().rows`（TS `settingsMeta.SETTING_ROWS` 随主窗删除），
 * 经 ts_contract 生成的对拍向量读（宿主改行表不 bless 即红）。
 */
const SETTING_ROWS = (CONTRACT_VECTORS as unknown as { settingsUiRows: SettingRowSchema[] })
  .settingsUiRows;

const ROOT = path.resolve(__dirname, '../..');
const read = (rel: string): string => fs.readFileSync(path.join(ROOT, rel), 'utf8');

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

test('IR2-G-10：清除确认说明可撤销且撤销会重启；撤销走自己的确认文案，不再与目录恢复同一句', () => {
  for (const [lang, dict] of [
    ['zh-CN', ZH],
    ['en-US', EN],
  ] as const) {
    const body = dict['modal.clearMatches.body'] ?? '';
    assert.match(
      body,
      lang === 'zh-CN' ? /撤销[^。]*重启/ : /undo[^.]*restart/i,
      `${lang} 清除确认没说撤销会重启`,
    );
    for (const key of ['title', 'message', 'confirm']) {
      const undo = dict[`dialog.restore.undoClear.${key}`];
      assert.ok(undo, `${lang} 缺 dialog.restore.undoClear.${key}`);
      assert.notEqual(
        undo,
        dict[`dialog.restore.${key}`],
        `${lang} 撤销与目录恢复的 ${key} 同一句`,
      );
    }
    assert.match(
      dict['dialog.restore.undoClear.message']!,
      lang === 'zh-CN' ? /撤销.*重启/ : /Undo.*restart/,
    );
  }
  // 宿主按 preClear 选键（行为锁在 hm-app ipc::data::tests::undo_clear_restore_dialog_has_its_own_copy）
  const rs = read('crates/hm-app/src/ipc/data.rs');
  assert.ok(rs.includes('"dialog.restore.undoClear.message"'), 'data.rs 没用撤销专用文案键');
  assert.match(rs, /restore_dialog_keys\(pre_clear\)/, 'restore_data 没按 preClear 选确认文案');
});
