/**
 * lint 存量降级账本（E-06）：机器生成、机器比对，不再靠手抄注释。
 *
 * 账本写在 eslint.config.mjs 的注释块里（LINT_BASELINE_BEGIN … LINT_BASELINE_END），每行一条
 * `//   <ruleId>: <warn 计数>`。
 *
 * 用法：
 *   node scripts/lint-baseline.mjs           比对：任一规则 warn 数高于账本、或出现账本外的规则 → exit 1（新债务）；
 *                                            低于账本只提示（跑 --write 刷新，让账本只降不升）。
 *   node scripts/lint-baseline.mjs --write   按当前实测重写账本块。
 *   node scripts/lint-baseline.mjs --strict  任何差异都失败（合并后固化用）。
 */
import { readFileSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { ESLint } from 'eslint';

const projectRoot = fileURLToPath(new URL('..', import.meta.url));
const configPath = path.join(projectRoot, 'eslint.config.mjs');
const BEGIN = '// LINT_BASELINE_BEGIN';
const END = '// LINT_BASELINE_END';

const args = new Set(process.argv.slice(2));
const write = args.has('--write');
const strict = args.has('--strict');

/** 解析账本块 → Map<ruleId, count> */
export function parseLedger(configText) {
  const start = configText.indexOf(BEGIN);
  const end = configText.indexOf(END);
  if (start === -1 || end === -1 || end < start) return null;
  const ledger = new Map();
  for (const line of configText.slice(start, end).split('\n').slice(1)) {
    const m = /^\/\/\s+(\S+):\s+(\d+)\s*$/.exec(line.trim());
    if (m) ledger.set(m[1], Number(m[2]));
  }
  return ledger;
}

/** 生成账本块文本（含首尾标记行）；indent 为块所在位置的缩进，保持 prettier 口径 */
export function renderLedger(counts, dateIso, indent = '') {
  const lines = [`${BEGIN} ${dateIso}`];
  for (const [rule, n] of [...counts.entries()].sort((a, b) => a[0].localeCompare(b[0]))) {
    lines.push(`${indent}//   ${rule}: ${n}`);
  }
  lines.push(`${indent}${END}`);
  return lines.join('\n');
}

/**
 * 比对实测与账本。
 * @returns {{ failures: string[]; notices: string[] }}
 */
export function compareLedger(actual, ledger, { strict = false } = {}) {
  const failures = [];
  const notices = [];
  const rules = new Set([...actual.keys(), ...ledger.keys()]);
  for (const rule of [...rules].sort()) {
    const now = actual.get(rule) ?? 0;
    const was = ledger.get(rule) ?? 0;
    if (!ledger.has(rule) && now > 0) failures.push(`账本外的规则出现 warn: ${rule} ×${now}`);
    else if (now > was) failures.push(`${rule}: ${was} → ${now}（新增 ${now - was} 条债务）`);
    else if (now < was) {
      const msg = `${rule}: ${was} → ${now}（已减少，运行 npm run lint:baseline:write 刷新账本）`;
      if (strict) failures.push(msg);
      else notices.push(msg);
    }
  }
  return { failures, notices };
}

async function lintCounts() {
  const eslint = new ESLint({ cwd: projectRoot });
  const results = await eslint.lintFiles(['.']);
  const counts = new Map();
  let errors = 0;
  for (const r of results) {
    for (const m of r.messages) {
      if (m.severity === 2) {
        errors += 1;
        continue;
      }
      const id = m.ruleId ?? '(unused-disable-directive)';
      counts.set(id, (counts.get(id) ?? 0) + 1);
    }
  }
  return { counts, errors };
}

const isMain = process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url);
if (isMain) {
  const configText = readFileSync(configPath, 'utf8');
  const { counts, errors } = await lintCounts();
  const total = [...counts.values()].reduce((a, b) => a + b, 0);
  console.log(`lint: ${errors} error / ${total} warn`);
  for (const [rule, n] of [...counts.entries()].sort((a, b) => a[0].localeCompare(b[0]))) {
    console.log(`  ${rule}: ${n}`);
  }
  if (errors > 0) {
    console.error('lint 有 error，账本只记 warn；先修 error');
    process.exit(1);
  }
  if (write) {
    const start = configText.indexOf(BEGIN);
    const end = configText.indexOf(END);
    if (start === -1 || end === -1) {
      console.error(`eslint.config.mjs 缺少 ${BEGIN} / ${END} 标记块`);
      process.exit(1);
    }
    const indent = /[ \t]*$/.exec(configText.slice(0, start))?.[0] ?? '';
    const block = renderLedger(counts, new Date().toISOString().slice(0, 10), indent);
    const next = configText.slice(0, start) + block + configText.slice(end + END.length);
    writeFileSync(configPath, next, 'utf8');
    console.log('账本已写入 eslint.config.mjs');
    process.exit(0);
  }
  const ledger = parseLedger(configText);
  if (!ledger) {
    console.error(`eslint.config.mjs 缺少账本块（${BEGIN} … ${END}）；先跑 --write`);
    process.exit(1);
  }
  const { failures, notices } = compareLedger(counts, ledger, { strict });
  for (const n of notices) console.log(`notice: ${n}`);
  for (const f of failures) console.error(`FAIL: ${f}`);
  if (failures.length > 0) process.exit(1);
  console.log('lint baseline ok');
}
