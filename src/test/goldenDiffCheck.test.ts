import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as path from 'node:path';
import { pathToFileURL } from 'node:url';

const REPO_ROOT = path.join(__dirname, '..', '..');

interface BlessAllow {
  rules: Map<string, string[]>;
  raw: { text: string; re: RegExp }[];
  errors: string[];
}
interface Change {
  status: string;
  path: string;
}
interface AuditPlan {
  skip: boolean;
  compare: Map<string, string[]>;
  raw: (Change & { glob: string })[];
  offenders: string[];
}
interface DiffEntry {
  kind: string;
  path: string;
  detail?: string;
}
interface Rule {
  kinds: string[];
  text: string;
  re: RegExp;
}
interface GoldenDiffCheckLib {
  BLESS_ALLOW_FILE: string;
  parseBlessAllow(text: string): BlessAllow;
  planAudit(changes: Change[], allow: BlessAllow): AuditPlan;
  compileRule(text: string): Rule;
  diffPaths(a: unknown, b: unknown, prefix: string, out: DiffEntry[]): DiffEntry[];
  isAllowed(rules: Rule[], entry: DiffEntry): boolean;
}
const load = () =>
  import(
    pathToFileURL(path.join(REPO_ROOT, 'scripts', 'golden-diff-check.mjs')).href
  ) as Promise<GoldenDiffCheckLib>;

const ALLOW = 'fixtures/golden/BLESS.allow';
const VM = 'fixtures/golden/power/case-a/vm.json';

test('EN-13c：仓库里的 BLESS.allow 可解析且无语法错误', async () => {
  const lib = await load();
  assert.equal(lib.BLESS_ALLOW_FILE, ALLOW);
  const text = fs.readFileSync(path.join(REPO_ROOT, ALLOW), 'utf8');
  assert.deepEqual(lib.parseBlessAllow(text).errors, []);
});

test('EN-13c：BLESS.allow 语法——缺省 power、子目录前缀、raw glob、注释与错误行', async () => {
  const lib = await load();
  const allow = lib.parseBlessAllow(
    [
      '# 本轮：CR-99',
      'added:deck.hand   # 行尾注释',
      'deckstring changed:vectors[*].reencoded',
      'raw power/*/events.jsonl',
      'raw arena/**',
      '',
      'a b c',
      'bad/dir changed:x',
    ].join('\n'),
  );
  assert.deepEqual(allow.rules.get('power'), ['added:deck.hand']);
  assert.deepEqual(allow.rules.get('deckstring'), ['changed:vectors[*].reencoded']);
  assert.equal(allow.raw.length, 2);
  assert.ok(allow.raw[0].re.test('power/x/events.jsonl'));
  assert.ok(!allow.raw[0].re.test('power/x/y/events.jsonl'), '* 不跨目录');
  assert.ok(allow.raw[1].re.test('arena/draft-basic/Arena.log'), '** 跨目录');
  assert.equal(allow.errors.length, 2, allow.errors.join(' / '));
});

test('EN-13c：审计计划——无金标变动跳过；清单与 README 自身不算变动', async () => {
  const lib = await load();
  const allow = lib.parseBlessAllow('');
  assert.equal(lib.planAudit([], allow).skip, true);
  const onlyDocs = [
    { status: 'M', path: ALLOW },
    { status: 'M', path: 'fixtures/golden/README.md' },
  ];
  assert.equal(lib.planAudit(onlyDocs, allow).skip, true);
});

test('EN-13c：审计计划——清单没随本次提交、目录无规则、非 JSON 未 raw 放行都算越界', async () => {
  const lib = await load();
  const allow = lib.parseBlessAllow('added:deck.hand\n');
  // 清单是上一轮留下的（本次没改）：不得自动放行
  const stale = lib.planAudit([{ status: 'M', path: VM }], allow);
  assert.equal(stale.skip, false);
  assert.ok(stale.offenders.some((o) => o.includes('未随本次')));

  const plan = lib.planAudit(
    [
      { status: 'M', path: ALLOW },
      { status: 'M', path: VM },
      { status: 'M', path: 'fixtures/golden/power/case-a/events.jsonl' },
      { status: 'M', path: 'fixtures/golden/deckstring/vectors.json' },
      { status: 'D', path: 'fixtures/golden/power/case-b/vm.json' },
    ],
    allow,
  );
  assert.deepEqual([...plan.compare.entries()], [['power', [VM]]]);
  assert.equal(plan.offenders.length, 3, plan.offenders.join('\n'));
  assert.ok(plan.offenders.some((o) => o.includes('events.jsonl')));
  assert.ok(plan.offenders.some((o) => o.includes('没有 deckstring 的规则')));
  assert.ok(
    plan.offenders.some((o) => o.includes('case-b')),
    '删除 case 需 raw 放行',
  );
});

test('EN-13c：审计计划——raw 行放行 JSON 比对管不到的文件', async () => {
  const lib = await load();
  const allow = lib.parseBlessAllow('raw power/*/events.jsonl\nraw power/case-b/**\n');
  const plan = lib.planAudit(
    [
      { status: 'M', path: ALLOW },
      { status: 'M', path: 'fixtures/golden/power/case-a/events.jsonl' },
      { status: 'D', path: 'fixtures/golden/power/case-b/vm.json' },
    ],
    allow,
  );
  assert.deepEqual(plan.offenders, []);
  assert.equal(plan.raw.length, 2);
  assert.equal(plan.compare.size, 0);
});

test('EN-13c：规则编译与手工模式同口径（[*] 只认下标，命中整棵子树）', async () => {
  const lib = await load();
  const r = lib.compileRule('changed+removed:opp.hand[*].turnsInHand');
  assert.deepEqual(r.kinds, ['changed', 'removed']);
  assert.ok(r.re.test('opp.hand[3].turnsInHand'));
  assert.ok(r.re.test('opp.hand[3].turnsInHand.x'));
  assert.ok(!r.re.test('opp.handX3.turnsInHand'));
  assert.deepEqual(lib.compileRule('deck.hand').kinds, ['added']);
});

test('A1-04：数组长度变化记在数组自身的路径上，精确规则放得行、长度写进 detail', async () => {
  const lib = await load();
  // CR-47 那一轮的真实形态：myTribes [MECH]→[]、mySpellSchools [FIRE]→[]
  const before = { counters: { myTribes: ['MECH'], mySpellSchools: ['FIRE'], ceaseless: 2 } };
  const after = { counters: { myTribes: [], mySpellSchools: ['FIRE', 'FROST'], ceaseless: 1 } };
  const entries = lib.diffPaths(before, after, '', []);
  assert.deepEqual(entries, [
    { kind: 'changed', path: 'counters.myTribes', detail: '长度 1→0' },
    { kind: 'changed', path: 'counters.mySpellSchools', detail: '长度 1→2' },
    { kind: 'changed', path: 'counters.ceaseless' },
  ]);
  // 只放行这两条数组与 ceaseless，不必放开整个 counters 子树
  const rules = [
    'changed+removed:counters.myTribes',
    'changed:counters.mySpellSchools',
    'changed:counters.ceaseless',
  ].map(lib.compileRule);
  for (const e of entries) assert.ok(lib.isAllowed(rules, e), `${e.path} 应被精确规则放行`);
  // 按下标写的元素级规则不放行长度变化（长度变了不是「某个元素改了值」）
  assert.equal(
    lib.isAllowed([lib.compileRule('changed:counters.myTribes[*]')], entries[0]!),
    false,
  );
  // 根本身是数组时路径为空串，照样带 detail
  assert.deepEqual(lib.diffPaths([1], [1, 2], '', []), [
    { kind: 'changed', path: '', detail: '长度 1→2' },
  ]);
});
