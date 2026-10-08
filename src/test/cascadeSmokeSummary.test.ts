/**
 * r13 验收 §5 / §6.3（P3）：CI 不提供宿主 `settings_ui_schema()` 夹具（`HM_SMOKE_SETTINGS_SCHEMA`），cascade-smoke 的
 * WASM 设置页四条在 CI 上永远 SKIP——`scripts/cascade-smoke/summarize.mjs` 对每条 SKIP 发 `::warning` 注解，并在作业
 * 摘要顶部与「SKIP」一节单列；SKIP 不算失败，FAIL 照旧 `::error`、计失败。只喂内存结果，不起浏览器、不读 out/。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import * as path from 'node:path';
import { pathToFileURL } from 'node:url';

const ROOT = path.resolve(__dirname, '../..');

interface SmokeResult {
  id: string;
  title: string;
  main?: string;
  pass: boolean;
  skip?: boolean;
  detail?: unknown;
  expect?: string;
}
interface SummaryLib {
  summarize(
    results: SmokeResult[] | null,
    opts?: { loadError?: string; runOutcome?: string },
  ): { md: string; annotations: string[]; failed: number };
}
const lib = () =>
  import(
    pathToFileURL(path.join(ROOT, 'scripts/cascade-smoke/summarize.mjs')).href
  ) as Promise<SummaryLib>;

const REASON = '替身没有 get-settings-ui-schema 的回包';

test('cascade-smoke 汇总：每条 SKIP 发 ::warning:: 并在摘要里单列，SKIP 不算失败', async () => {
  const { summarize } = await lib();
  const r = summarize(
    [
      { id: 'IR-H-01', title: '模态框居中', main: 'wasm', pass: true },
      {
        id: 'IR2-E-04',
        title: '压暗行透明度链',
        main: 'wasm',
        pass: false,
        skip: true,
        detail: { reason: REASON },
      },
      { id: 'IR2-E-05', title: '取色复位按钮尺寸', main: 'wasm', pass: false, skip: true },
    ],
    { runOutcome: 'success' },
  );
  assert.equal(r.failed, 0, 'SKIP 不算失败');
  assert.deepEqual(r.annotations, [
    `::warning title=cascade-smoke SKIP IR2-E-04::压暗行透明度链（SKIP：${REASON}）`,
    '::warning title=cascade-smoke SKIP IR2-E-05::取色复位按钮尺寸（SKIP：未写原因）',
  ]);
  // 摘要顶部点名 SKIP 的条目，且有单独的 SKIP 一节（在逐条表之后）
  assert.match(
    r.md,
    /\*\*2 条 SKIP（没跑，不算失败；这几条本次没有真层叠覆盖）\*\*：IR2-E-04、IR2-E-05/,
  );
  const table = r.md.indexOf('| 结果 | 条目 | 说明 |');
  const section = r.md.indexOf('### SKIP（本次没跑）');
  assert.ok(table > 0 && section > table, r.md);
  assert.match(
    r.md.slice(section),
    new RegExp(`\\| IR2-E-04 \\| 压暗行透明度链 \\| ${REASON} \\|`),
  );
  assert.match(r.md, /已跑的 1 条全部 PASS/);
});

test('cascade-smoke 汇总：没有 SKIP 时不出 SKIP 一节；FAIL 发 ::error:: 并计失败；没读到 summary.json 按失败', async () => {
  const { summarize } = await lib();
  const ok = summarize([{ id: 'IR-H-01', title: '模态框居中', main: 'wasm', pass: true }]);
  assert.deepEqual(ok.annotations, []);
  assert.equal(ok.failed, 0);
  assert.doesNotMatch(ok.md, /SKIP/);

  const bad = summarize(
    [
      {
        id: 'IR-H-02',
        title: '结论条不溢出',
        main: 'wasm',
        pass: false,
        expect: '不溢出',
        detail: { w: 1 },
      },
    ],
    { runOutcome: 'failure' },
  );
  assert.equal(bad.failed, 1);
  assert.deepEqual(bad.annotations, [
    '::error title=cascade-smoke IR-H-02::结论条不溢出（期望：不溢出）',
  ]);
  assert.match(bad.md, /\*\*1 \/ 1 条 FAIL\*\*（「Run cascade smoke」步骤结论：failure）/);

  const missing = summarize(null, { loadError: 'ENOENT', runOutcome: 'cancelled' });
  assert.equal(missing.failed, 1);
  assert.deepEqual(missing.annotations, [
    '::error title=cascade-smoke::套件没跑完，没读到 summary.json（ENOENT）',
  ]);
  assert.match(missing.md, /该步结论：cancelled/);
});
