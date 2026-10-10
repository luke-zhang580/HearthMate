/**
 * IR-G1c-09：`prevSettingsSnapshot` 的 16 KB 上限按 **UTF-8 字节**计，与 Rust 净化
 * （`crates/hm-domain/src/settings_rules.rs` 的 `sanitize_setting_json`，单测
 * `json_setting_limit_counts_utf8_bytes`）同口径。
 *
 * 旧实现渲染层按 `json.length`（UTF-16 码元）判：中文值少算约两倍，渲染层以为没超、Rust 按字节
 * 判超限，只丢这一个键、补丁其余照写并回 ok，「恢复上一个」静默失效。两处写快照的地方
 * （外观预设 / 全部重置外观的 `snapshotOf`、首启选档的 `applyUiMode`）都改走
 * `snapshotFitsLimit`，超限时提示用户。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as path from 'node:path';
import { PREV_SETTINGS_SNAPSHOT_MAX_BYTES, snapshotFitsLimit } from '../shared/settingsMeta';

const ROOT = path.resolve(__dirname, '../..');
const read = (rel: string): string =>
  fs.readFileSync(path.join(ROOT, rel), 'utf8').replace(/\r\n/g, '\n');

test('按 UTF-8 字节判上限：UTF-16 码元没超、UTF-8 字节超了也算超', () => {
  assert.equal(PREV_SETTINGS_SNAPSHOT_MAX_BYTES, 16 * 1024);
  const snap = (n: number): string => JSON.stringify({ k: '中'.repeat(n) });
  const small = snap(5458); // 8 + 3×5458 = 16382 字节
  assert.ok(snapshotFitsLimit(small), '16382 字节在上限内');
  const big = snap(6000); // 6008 个 UTF-16 码元，却有 18008 字节
  assert.ok(big.length <= 16 * 1024, '前提：按 length 计没超');
  assert.equal(snapshotFitsLimit(big), false, '按字节计超限');
  // 纯 ASCII 的边界：恰好 16384 字节可写，多一个字节就不行
  assert.ok(snapshotFitsLimit(JSON.stringify({ a: 'x'.repeat(16 * 1024 - 8) })));
  assert.equal(snapshotFitsLimit(JSON.stringify({ a: 'x'.repeat(16 * 1024 - 7) })), false);
});

// IR2-G-03（用户裁决：恢复一键开启）：引导第 5 步首次选档照旧改写模块键并写 `mode` 快照，
// 两处写快照的地方都在（app.ts 经 appSettings.composeSnapshot 单源，IR2-G-25）。
test('两处写快照都走 snapshotFitsLimit（不再按 json.length），超限时提示', () => {
  assert.match(
    read('src/renderer/src/app.ts'),
    /composeSnapshot\(settings\.prevSettingsSnapshot, 'mode'/,
    'app.ts 引导第 5 步没写 mode 快照（IR2-G-03 裁决回到 r7 前口径）',
  );
  for (const rel of ['src/renderer/src/appSettings.ts', 'src/renderer/src/app.ts']) {
    const src = read(rel);
    assert.ok(src.includes('snapshotFitsLimit(json)'), `${rel}：没走 UTF-8 字节口径`);
    assert.ok(!/json\.length\s*<=\s*16\s*\*\s*1024/.test(src), `${rel}：仍按 UTF-16 码元计`);
    assert.ok(src.includes("'toast.snapshotTooLarge'"), `${rel}：超限没有提示`);
  }
});
