/**
 * IR2-B-09：Rust 生产不可达的 `pub fn` 棘轮（`scripts/dead-pub-fns.mjs`）。
 * 审阅在 4fe3aac 数出 58 个（11 零引用、47 仅测试引用）；本轮删掉一批后按数量只降不升。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import * as path from 'node:path';
import { pathToFileURL } from 'node:url';

const REPO_ROOT = path.join(__dirname, '..', '..');

interface DeadFn {
  name: string;
  file: string;
  line: number;
}
interface DeadPubFnsLib {
  DEAD_PUB_FN_MAX: number;
  isTestFile(rel: string): boolean;
  cfgTestLineMask(masked: string): boolean[];
  scanDeadPubFns(root?: string): { dead: DeadFn[]; testOnly: DeadFn[]; defs: number };
  STRING_ERROR_RESULT_MAX: number;
  stringErrorResultsIn(line: string): number;
  scanStringErrorResults(root?: string): { file: string; line: number }[];
}
const load = () =>
  import(
    pathToFileURL(path.join(REPO_ROOT, 'scripts', 'dead-pub-fns.mjs')).href
  ) as Promise<DeadPubFnsLib>;

test('IR2-B-09：#[cfg(test)] 条目（带花括号的模块 / 单个 use）逐行标成测试代码，测试文件按路径认', async () => {
  const lib = await load();
  const src = [
    'pub fn live() {}',
    '#[cfg(test)]',
    'use super::x;',
    'fn after_use() {}',
    '#[cfg(all(test, windows))]',
    'mod tests {',
    '    fn t() { if x { y(); } }',
    '}',
    'fn tail() {}',
  ].join('\n');
  assert.deepEqual(lib.cfgTestLineMask(src), [
    false,
    true,
    true,
    false,
    true,
    true,
    true,
    true,
    false,
  ]);
  // 结构体字段 / 结构体字面量里的一项：到圆括号外的逗号（或所在块的 `}`）为止，不许一路扫进后面的生产代码
  const fields = [
    'struct S {',
    '    a: u8,',
    '    #[cfg(test)]',
    '    flag: bool,',
    '    b: u8,',
    '    #[cfg(test)]',
    '    last: [u8; 2]',
    '}',
    'pub fn live2(x: S) -> S { S { a: 1, #[cfg(test)] flag: false, b: f(1, 2) } }',
    '#[cfg(test)]',
    'const T: [u8; 2] = [1, 2];',
    'fn tail2() {}',
  ].join('\n');
  assert.deepEqual(lib.cfgTestLineMask(fields), [
    false,
    false,
    true,
    true,
    false,
    true,
    true,
    true,
    true,
    true,
    true,
    false,
  ]);
  assert.ok(lib.isTestFile('crates/hm-app/tests/ts_contract.rs'));
  assert.ok(lib.isTestFile('crates/hm-app/src/app_drain_tests.rs'));
  assert.ok(lib.isTestFile('crates/hm-core/src/test_support.rs'));
  assert.ok(lib.isTestFile('crates/hm-golden/src/lib.rs'));
  assert.ok(!lib.isTestFile('crates/hm-core/src/replay.rs'));
});

test('IR2-B-09：生产不可达的 pub fn 只降不升（零引用 + 仅测试引用 ≤ 上限），本轮删掉的不许回来', async () => {
  const lib = await load();
  const { dead, testOnly, defs } = lib.scanDeadPubFns(REPO_ROOT);
  assert.ok(defs > 500, `只扫到 ${defs} 个 pub fn，扫描不作数`);
  const all = [...dead, ...testOnly];
  const list = all.map((d) => `${d.file}:${d.line} ${d.name}`).join('\n');
  assert.ok(
    all.length <= lib.DEAD_PUB_FN_MAX,
    `生产不可达的 pub fn ${all.length} 个，超过上限 ${lib.DEAD_PUB_FN_MAX}：\n${list}`,
  );
  // 本轮删掉 / 改打生产入口的：再出现就是回流
  const names = new Set(all.map((d) => d.name));
  for (const gone of [
    'replay_with_report',
    'fetch_card_art_upstream',
    'list_corrupt_backups',
    'meta_stats_or_null',
    'demo_mode_enabled',
    'to_vm_map',
    'restore_user_data_files',
    'allows_host',
    'apply_bacon_subset_tag',
    'fetch_bg_leaderboard_region',
    'match_streak_from',
  ]) {
    assert.ok(!names.has(gone), `${gone} 又成了生产不可达的 pub fn`);
  }
  // serde 属性里按字符串引用的函数（serialize_with = "…"）不算死代码
  assert.ok(!names.has('serialize_opt_f64_compact'), list);
});

test('IR2-B-04：生产代码的 Result<_, String> 只减不增（按行计，形参 / 类型别名也算）', async () => {
  const lib = await load();
  assert.equal(lib.stringErrorResultsIn('pub fn f() -> Result<(), String> {'), 1);
  assert.equal(lib.stringErrorResultsIn('fn g(r: Result<(Vec<u8>, Option<i64>), String>) {}'), 1);
  assert.equal(lib.stringErrorResultsIn('let x: Option<Result<a::B, String>> = None;'), 1);
  assert.equal(lib.stringErrorResultsIn('fn h() -> Result<BTreeMap<String, String>, Error> {'), 0);
  assert.equal(lib.stringErrorResultsIn('type F = fn(&Path) -> Result<(), String>;'), 1);
  assert.equal(lib.stringErrorResultsIn('fn k() -> Result<String, MyError> {'), 0);
  const hits = lib.scanStringErrorResults(REPO_ROOT);
  assert.ok(
    hits.length <= lib.STRING_ERROR_RESULT_MAX,
    `Result<_, String> ${hits.length} 处，超过上限 ${lib.STRING_ERROR_RESULT_MAX}：\n` +
      hits.map((h) => `${h.file}:${h.line}`).join('\n'),
  );
  assert.ok(hits.length > 0, '扫描失灵：一处都没找到（基线是 43）');
});
