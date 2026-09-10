import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as path from 'node:path';
import { pathToFileURL } from 'node:url';

const REPO_ROOT = path.join(__dirname, '..', '..', '..');

interface LintBaselineLib {
  parseLedger(configText: string): Map<string, number> | null;
  renderLedger(counts: Map<string, number>, dateIso: string, indent?: string): string;
  compareLedger(
    actual: Map<string, number>,
    ledger: Map<string, number>,
    opts?: { strict?: boolean },
  ): { failures: string[]; notices: string[] };
}
const load = () =>
  import(
    pathToFileURL(path.join(REPO_ROOT, 'scripts', 'lint-baseline.mjs')).href
  ) as Promise<LintBaselineLib>;

test('E-06：eslint.config.mjs 内的账本块可被机器解析，且只记 warn 规则', async () => {
  const lib = await load();
  const text = fs.readFileSync(path.join(REPO_ROOT, 'eslint.config.mjs'), 'utf8');
  const ledger = lib.parseLedger(text);
  assert.ok(ledger, '缺少 LINT_BASELINE_BEGIN/END 块');
  // 2026-09-10 起账本清零（全部规则升回 error），空块必须仍可解析；有内容时逐条校验格式
  for (const [rule, n] of ledger) {
    assert.match(rule, /^[@a-z][\w/-]*$/, rule);
    assert.ok(Number.isInteger(n) && n >= 0, `${rule}: ${n}`);
  }
  // 账本外的说明性注释（如 2026-08-15 首跑数字）不得被当成账本
  assert.equal(ledger.has('no-unused-vars'), false);
});

test('E-06：比对语义——新增债务失败、减少只提示、strict 下任何差异失败、账本外规则失败', async () => {
  const lib = await load();
  const ledger = new Map([
    ['prefer-const', 12],
    ['no-useless-assignment', 8],
  ]);
  const same = lib.compareLedger(new Map(ledger), ledger);
  assert.deepEqual(same, { failures: [], notices: [] });

  const worse = lib.compareLedger(
    new Map([
      ['prefer-const', 13],
      ['no-useless-assignment', 8],
    ]),
    ledger,
  );
  assert.equal(worse.failures.length, 1);
  assert.match(worse.failures[0]!, /prefer-const: 12 → 13/);

  const better = lib.compareLedger(
    new Map([
      ['prefer-const', 0],
      ['no-useless-assignment', 8],
    ]),
    ledger,
  );
  assert.equal(better.failures.length, 0);
  assert.equal(better.notices.length, 1);
  assert.match(better.notices[0]!, /lint:baseline:write/);

  const strict = lib.compareLedger(
    new Map([
      ['prefer-const', 0],
      ['no-useless-assignment', 8],
    ]),
    ledger,
    {
      strict: true,
    },
  );
  assert.equal(strict.failures.length, 1);

  const extra = lib.compareLedger(new Map([...ledger, ['no-console', 1]]), ledger);
  assert.equal(extra.failures.length, 1);
  assert.match(extra.failures[0]!, /账本外的规则.*no-console/);
});

test('E-06：渲染账本按规则名排序、保留缩进，且能被 parseLedger 原样读回', async () => {
  const lib = await load();
  const counts = new Map([
    ['prefer-const', 12],
    ['@typescript-eslint/no-misused-promises', 22],
  ]);
  const block = lib.renderLedger(counts, '2026-09-09', '      ');
  const lines = block.split('\n');
  assert.equal(lines[0], '// LINT_BASELINE_BEGIN 2026-09-09');
  assert.equal(lines[1], '      //   @typescript-eslint/no-misused-promises: 22');
  assert.equal(lines[2], '      //   prefer-const: 12');
  assert.equal(lines[3], '      // LINT_BASELINE_END');
  assert.deepEqual(
    [...lib.parseLedger(block)!],
    [...counts].sort((a, b) => a[0].localeCompare(b[0])),
  );
});
