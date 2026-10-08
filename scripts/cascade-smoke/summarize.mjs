/**
 * IR-E2-08-r2：把 cascade-smoke 的结果写成「作业摘要 + 注解」，让可选作业的失败在 PR 上看得见。
 *
 * 此前工作流是作业级 `continue-on-error: true`：断言失败不改作业结论，PR 检查面上一片绿，
 * 只有点进作业日志才看得到 FAIL。现在「跑」与「汇总」拆成两步：跑的那一步是 step 级
 * continue-on-error（作业仍不红、不进 release.yml 的 ci-gate），失败明细由本脚本露出：
 *   - `$GITHUB_STEP_SUMMARY`：每条断言一行 PASS / **FAIL**，失败的附期望与实测；
 *   - 每条 FAIL 发一条 `::error` 注解（PR 的 Checks 页、作业页顶部都会列出）；
 *   - `out/summary.json` 缺失（套件中途崩了 / Playwright 没装上）同样按失败报；
 *   - 每条 SKIP（CI 没有宿主 settings schema 时设置页四条）发一条 `::warning` 注解，摘要顶部与「SKIP」一节单列。
 * 退出码：有失败 → 1（本步也是 continue-on-error：只把这一步标红，不改作业结论）；全过 → 0。
 * 本机手动跑（没有 GITHUB_STEP_SUMMARY）时只打印到 stdout：`node scripts/cascade-smoke/summarize.mjs`。
 */
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const OUT_DIR = path.join(path.dirname(fileURLToPath(import.meta.url)), 'out');
const SUMMARY_FILE = path.join(OUT_DIR, 'summary.json');
/** 工作流传进来的「跑」那一步的结论（success / failure / cancelled / skipped） */
const RUN_OUTCOME = process.env.SMOKE_OUTCOME || '';

/** Markdown 表格单元格转义 */
const cell = (s) =>
  String(s ?? '')
    .replace(/\|/g, '\\|')
    .replace(/\r?\n/g, ' ');
/** 工作流命令（`::error::`）的消息转义 */
const annot = (s) =>
  String(s ?? '')
    .replace(/%/g, '%25')
    .replace(/\r/g, '%0D')
    .replace(/\n/g, '%0A');

/**
 * 结果 → 作业摘要 Markdown、要打印的工作流命令（注解）与失败数。纯函数：`src/test/cascadeSmokeSummary.test.ts` 用内存
 * 结果锁口径。`results` 为 null 时按「套件没跑完」报（`loadError` 是原因）。
 *
 * SKIP（r13 验收 §5 / §6.3，P3）：WASM 设置页四条要宿主 `settings_ui_schema()` 的真实产出（`HM_SMOKE_SETTINGS_SCHEMA`），
 * CI 不提供这份夹具，于是在 CI 上永远 SKIP——不算失败，但每条发一条 `::warning` 注解，并在摘要顶部与单独一节列出，
 * 免得「出货主窗的这几条从没在 CI 上跑过」被一片 PASS 盖住。
 */
export function summarize(results, { loadError = '', runOutcome = '' } = {}) {
  const lines = ['## Cascade smoke（可选作业，不阻塞 ci-gate）', ''];
  const annotations = [];
  if (!results) {
    lines.push(
      `**FAIL**：没读到 \`scripts/cascade-smoke/out/summary.json\`（${cell(loadError)}）——套件没跑完，` +
        `见「Run cascade smoke」步骤日志（该步结论：${runOutcome || '未知'}）。`,
    );
    annotations.push(
      `::error title=cascade-smoke::套件没跑完，没读到 summary.json（${annot(loadError)}）`,
    );
    return { md: `${lines.join('\n')}\n`, annotations, failed: 1 };
  }
  // r13 w3-switch：`skip` 的条目（WASM 设置页缺宿主元数据夹具）不算失败，单列 SKIP
  const bad = results.filter((r) => !r.pass && !r.skip);
  const skipped = results.filter((r) => r.skip);
  const ran = results.length - skipped.length;
  const main = results.find((r) => r.main)?.main;
  const skipReason = (r) => r.detail?.reason || '未写原因';
  lines.push(
    `主窗：${main ? cell(main) : '未知'}${skipped.length ? `；${skipped.length} 条 SKIP（见表）` : ''}`,
    '',
    bad.length
      ? `**${bad.length} / ${ran} 条 FAIL**（「Run cascade smoke」步骤结论：${runOutcome || '未知'}）`
      : `已跑的 ${ran} 条全部 PASS`,
    '',
  );
  if (skipped.length) {
    lines.push(
      `**${skipped.length} 条 SKIP（没跑，不算失败；这几条本次没有真层叠覆盖）**：` +
        `${skipped.map((r) => cell(r.id)).join('、')}——原因见下方「SKIP」一节`,
      '',
    );
  }
  lines.push('| 结果 | 条目 | 说明 |', '| --- | --- | --- |');
  for (const r of results) {
    const mark = r.pass ? 'PASS' : r.skip ? 'SKIP' : '**FAIL**';
    const why = r.skip && r.detail?.reason ? `（SKIP：${r.detail.reason}）` : '';
    lines.push(`| ${mark} | ${cell(r.id)} | ${cell(r.title)}${cell(why)} |`);
  }
  if (skipped.length) {
    lines.push('', '### SKIP（本次没跑）', '', '| 条目 | 说明 | 原因 |', '| --- | --- | --- |');
    for (const r of skipped) {
      lines.push(`| ${cell(r.id)} | ${cell(r.title)} | ${cell(skipReason(r))} |`);
      annotations.push(
        `::warning title=cascade-smoke SKIP ${annot(r.id)}::${annot(r.title)}（SKIP：${annot(skipReason(r))}）`,
      );
    }
  }
  for (const r of bad) {
    lines.push(
      '',
      `### FAIL ${cell(r.id)}`,
      '',
      `期望：${cell(r.expect)}`,
      '',
      '```json',
      JSON.stringify(r.detail ?? null, null, 1).slice(0, 8000),
      '```',
    );
    annotations.push(
      `::error title=cascade-smoke ${annot(r.id)}::${annot(r.title)}（期望：${annot(r.expect)}）`,
    );
  }
  return { md: `${lines.join('\n')}\n`, annotations, failed: bad.length };
}

function cli() {
  let results = null;
  let loadError = '';
  try {
    const parsed = JSON.parse(fs.readFileSync(SUMMARY_FILE, 'utf8'));
    if (!Array.isArray(parsed) || parsed.length === 0)
      throw new Error('summary.json 为空或不是数组');
    results = parsed;
  } catch (err) {
    loadError = String(err && err.message ? err.message : err);
  }
  const { md, annotations, failed } = summarize(results, { loadError, runOutcome: RUN_OUTCOME });
  for (const line of annotations) console.log(line);
  if (process.env.GITHUB_STEP_SUMMARY) fs.appendFileSync(process.env.GITHUB_STEP_SUMMARY, md);
  else process.stdout.write(md);
  if (failed > 0) process.exitCode = 1;
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) cli();
