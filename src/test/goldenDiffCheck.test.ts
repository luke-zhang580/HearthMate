import test from 'node:test';
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import * as fs from 'node:fs';
import * as os from 'node:os';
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
  exact: RegExp;
}
interface AuditedCommit {
  sha: string | null;
  subject: string;
  verdict: string;
  offenders: string[];
  via?: string;
  waiver?: string;
  waivedVerdict?: string;
}
interface AuditResult {
  bad: number;
  commits: AuditedCommit[];
  worktree: AuditedCommit | null;
  intro: string | null;
  waiveErrors: string[];
}
interface GoldenDiffCheckLib {
  BLESS_ALLOW_FILE: string;
  AUDIT_WAIVE_FILE: string;
  parseBlessAllow(text: string, opts?: { strict?: boolean }): BlessAllow;
  parseAuditWaive(text: string): { waived: Map<string, string>; errors: string[] };
  planAudit(changes: Change[], allow: BlessAllow, opts?: { strict?: boolean }): AuditPlan;
  compileRule(text: string): Rule;
  diffPaths(
    a: unknown,
    b: unknown,
    prefix: string,
    out: DiffEntry[],
    opts?: { elementwise?: boolean },
  ): DiffEntry[];
  isAllowed(rules: Rule[], entry: DiffEntry, reordered?: string[]): boolean;
  isReordering(a: unknown[], b: unknown[]): boolean;
  reorderedPaths(before: unknown, after: unknown, rules: Rule[]): string[];
  auditHistory(opts: {
    cwd: string;
    excludes: string[];
    head?: string;
    worktree?: boolean;
    log?: (line: string) => void;
  }): AuditResult;
  resolveAuditExcludes(opts: {
    cwd: string;
    prBase?: string;
    pushBefore?: string;
    branch?: string;
  }): { excludes: string[]; reason: string };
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

test('IR-G-01：raw 行不该放行「修改」过的 vm.json / records.json（JSON 比对管得到的文件）', async () => {
  const lib = await load();
  // README 的口径：raw 只放行 JSON 比对管不到的文件、或新增 / 删除整份 case；
  // 027c7f2 一类的真实 bless 提交却写了能覆盖整个 case 目录的 raw glob，vm.json 的
  // 「修改」（M）也被一起放行，字段级审计对它形同虚设。
  const VM_1 = 'fixtures/golden/power/real-bg-1/vm.json';
  const RECORDS = 'fixtures/golden/power/real-bg-1/records.json';
  const allow = lib.parseBlessAllow('raw power/real-bg-1/**\nchanged:game.result\n');
  const plan = lib.planAudit(
    [
      { status: 'M', path: ALLOW },
      { status: 'M', path: VM_1 },
      { status: 'M', path: RECORDS },
    ],
    allow,
  );
  // 修复前：raw 命中即放行，plan.raw 里有这两份文件、compare 是空的。
  assert.equal(plan.raw.length, 0, 'raw 不该放行状态为 M 的可比对 JSON');
  assert.deepEqual(
    [...plan.compare.entries()],
    [['power', [VM_1, RECORDS]]],
    'vm.json 与 records.json 的修改都应进入逐路径比对（该不该放行由 power 的规则说了算），而不是被 raw 放行',
  );

  // 没有 power 规则时改按「越界」处理，不再是「raw 放行」：raw 只兜底 JSON 比对管不到的文件。
  const noRule = lib.planAudit(
    [
      { status: 'M', path: ALLOW },
      { status: 'M', path: VM_1 },
    ],
    lib.parseBlessAllow('raw power/real-bg-1/**\n'),
  );
  assert.deepEqual(noRule.raw, []);
  assert.ok(noRule.offenders.some((o) => o.includes('没有 power 的规则')));

  // strict:false（IR-G-01 的迁移开关）复原旧口径：raw 命中即放行，records.json 不算可比对文件，
  // 只给 auditHistory 判定「新口径生效之前」的历史提交用，不给别处调。
  const legacy = lib.planAudit(
    [
      { status: 'M', path: ALLOW },
      { status: 'M', path: VM_1 },
      { status: 'M', path: RECORDS },
    ],
    lib.parseBlessAllow('raw power/real-bg-1/**\n'),
    { strict: false },
  );
  assert.deepEqual(legacy.offenders, []);
  assert.equal(legacy.raw.length, 2);
  assert.equal(legacy.compare.size, 0);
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

test('A1-04（IR2-B-08 之前的旧口径）：数组长度变化记在数组自身的路径上，精确规则放得行、长度写进 detail', async () => {
  const lib = await load();
  const legacy = { elementwise: false };
  // CR-47 那一轮的真实形态：myTribes [MECH]→[]、mySpellSchools [FIRE]→[]
  const before = { counters: { myTribes: ['MECH'], mySpellSchools: ['FIRE'], ceaseless: 2 } };
  const after = { counters: { myTribes: [], mySpellSchools: ['FIRE', 'FROST'], ceaseless: 1 } };
  const entries = lib.diffPaths(before, after, '', [], legacy);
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
  assert.deepEqual(lib.diffPaths([1], [1, 2], '', [], legacy), [
    { kind: 'changed', path: '', detail: '长度 1→2' },
  ]);
});

test('IR2-B-08：数组长度变化逐下标比公共前缀，多出的记 added、少掉的记 removed（追加一行时顺手改旧元素也看得见）', async () => {
  const lib = await load();
  assert.deepEqual(lib.diffPaths([1, 2, 3], [9, 2, 3, 4], '', []), [
    { kind: 'changed', path: '[0]' },
    { kind: 'added', path: '[3]' },
  ]);
  assert.deepEqual(lib.diffPaths({ x: ['a', 'b'] }, { x: ['a'] }, '', []), [
    { kind: 'removed', path: 'x[1]' },
  ]);
  // CR-47 那一轮：myTribes [MECH]→[] 现在是 removed [0]，mySpellSchools 多一项是 added [1]
  const entries = lib.diffPaths(
    { counters: { myTribes: ['MECH'], mySpellSchools: ['FIRE'] } },
    { counters: { myTribes: [], mySpellSchools: ['FIRE', 'FROST'] } },
    '',
    [],
  );
  assert.deepEqual(entries, [
    { kind: 'removed', path: 'counters.myTribes[0]' },
    { kind: 'added', path: 'counters.mySpellSchools[1]' },
  ]);
  // c60d77f 的真实形态：根数组 4→7、原 4 条不动——只报 3 条 added，不再整份放行
  const four = [{ id: 1 }, { id: 2 }, { id: 3 }, { id: 4 }];
  const seven = [...four, { id: 5 }, { id: 6 }, { id: 7 }];
  assert.deepEqual(
    lib.diffPaths(four, seven, '', []).map((e) => `${e.kind} ${e.path}`),
    ['added [4]', 'added [5]', 'added [6]'],
  );
  const tampered = [{ id: 1 }, { id: 99 }, ...seven.slice(2)];
  const rules = ['added:[*]'].map(lib.compileRule);
  const bad = lib.diffPaths(four, tampered, '', []).filter((e) => !lib.isAllowed(rules, e));
  assert.deepEqual(bad, [{ kind: 'changed', path: '[1].id' }], '追加的同时改了旧元素要越界');
});

test('IR2-B-08：路径为空的规则（`cloud changed:`）判清单语法错误，旧口径（strict:false）照读', async () => {
  const lib = await load();
  const strictParse = lib.parseBlessAllow('cloud changed:\nchanged:\nmatches changed:summary.l\n');
  assert.equal(strictParse.errors.length, 2, strictParse.errors.join(' / '));
  assert.match(strictParse.errors[0]!, /第 1 行.*路径为空/);
  assert.deepEqual(strictParse.rules.get('matches'), ['changed:summary.l']);
  assert.equal(strictParse.rules.has('cloud'), false, '空路径规则不进规则表');
  const legacy = lib.parseBlessAllow('cloud changed:\n', { strict: false });
  assert.deepEqual(legacy.errors, []);
  assert.deepEqual(legacy.rules.get('cloud'), ['changed:']);
});

// r13-xtask ⑤：与 xtask golden_diff.rs 的 reordered_rule_allows_pure_permutation_only 同组样本、同口径
test('r13-xtask ⑤：reordered 只放行精确路径上数组的纯重排（元素多重集合不变），内容 / 长度 / 多重集合变了都不算', async () => {
  const lib = await load();
  const rules = [lib.compileRule('reordered:secrets.candidates')];
  assert.deepEqual(rules[0]!.kinds, ['reordered']);
  const aEl = { cardId: 'A', possible: false, triggers: ['X'] };
  const bEl = { cardId: 'B', possible: true };
  // 键序不同不算内容变化（canonical JSON 本就排序，这里锁判等口径）
  const bElKeys = { possible: true, cardId: 'B' };
  const doc = (items: unknown[]) => ({ secrets: { candidates: items, count: 1 } });
  const before = doc([aEl, bEl, aEl]);
  // 稳定划分：仍可能的在前
  const after = doc([bElKeys, aEl, aEl]);
  const reordered = lib.reorderedPaths(before, after, rules);
  assert.deepEqual(reordered, ['secrets.candidates']);
  const entries = lib.diffPaths(before, after, '', []);
  assert.equal(entries.length, 6, JSON.stringify(entries));
  for (const e of entries) {
    assert.equal(lib.isAllowed(rules, e), false, `reordered 不直接命中任何 diff 条目：${e.path}`);
    assert.equal(lib.isAllowed(rules, e, reordered), true, e.path);
  }
  assert.equal(
    lib.isAllowed(rules, { kind: 'changed', path: 'secrets.candidatesX[0]' }, reordered),
    false,
  );
  assert.equal(lib.isAllowed(rules, { kind: 'added', path: 'secrets.count' }, reordered), false);

  // 多重集合不同（A 两个 → 一个）、换序同时改了元素内容、长度变化、原样未动：都不算重排
  const tweaked = { ...bEl, possible: false };
  for (const other of [
    doc([bEl, aEl, bEl]),
    doc([tweaked, aEl, aEl]),
    doc([bEl, aEl]),
    JSON.parse(JSON.stringify(before)) as unknown,
  ]) {
    assert.deepEqual(lib.reorderedPaths(before, other, rules), [], JSON.stringify(other));
  }
  assert.equal(lib.isReordering([1, 2, 2], [2, 1, 2]), true);
  assert.equal(lib.isReordering([1, 1, 2], [1, 2, 2]), false);
  assert.equal(lib.isReordering([1, 2], [1, 2]), false, '恒等排列不算重排');
  // 路径精确：写在父对象上不放行其下数组的重排；数字按值判等
  assert.deepEqual(lib.reorderedPaths(before, after, [lib.compileRule('reordered:secrets')]), []);
  assert.deepEqual(
    lib.reorderedPaths({ n: [1, 2.0] }, { n: [2, 1] }, [lib.compileRule('reordered:n')]),
    ['n'],
  );
  // [*] 嵌套：各行的数组各自判
  assert.deepEqual(
    lib.reorderedPaths(
      { rows: [{ cards: [1, 2] }, { cards: [3, 4] }, { cards: [5, 6] }] },
      { rows: [{ cards: [2, 1] }, { cards: [3, 4] }, { cards: [6, 7] }] },
      [lib.compileRule('reordered:rows[*].cards')],
    ),
    ['rows[0].cards'],
  );
  // 与别的种类合写：added 照常按子树放行
  const mixed = lib.compileRule('added+reordered:x');
  assert.deepEqual(mixed.kinds, ['added', 'reordered']);
  assert.equal(lib.isAllowed([mixed], { kind: 'added', path: 'x[0].y' }), true);
  // 空路径的 reordered 同样判语法错误
  assert.equal(lib.parseBlessAllow('reordered:\n').errors.length, 1);
});

// ── A3-01：逐提交审计（在临时 git 仓库里造真实历史，跑真的 auditHistory） ──────────────

// 从 git 钩子里跑（scripts/pre-push.sh → npm test）时，环境里带着 GIT_DIR 等指向真仓库的变量：
// 不剥掉，下面这些「临时仓库」里的提交、推送会落到真仓库上。GIT_* 一律不继承。
const GIT_ENV = {
  ...Object.fromEntries(Object.entries(process.env).filter(([k]) => !k.startsWith('GIT_'))),
  GIT_AUTHOR_NAME: 'golden-audit-test',
  GIT_AUTHOR_EMAIL: 'golden-audit-test@example.invalid',
  GIT_COMMITTER_NAME: 'golden-audit-test',
  GIT_COMMITTER_EMAIL: 'golden-audit-test@example.invalid',
};

/** 一次性 git 仓库：不读全局钩子 / 签名 / autocrlf，Windows runner 上照样可跑。 */
class TempRepo {
  readonly dir: string;
  constructor(prefix = 'hm-golden-audit-') {
    this.dir = fs.mkdtempSync(path.join(os.tmpdir(), prefix));
    this.git('init', '-q', '-b', 'main');
    this.git('config', 'core.autocrlf', 'false');
    this.git('config', 'commit.gpgsign', 'false');
  }
  git(...args: string[]): string {
    return execFileSync('git', args, {
      cwd: this.dir,
      encoding: 'utf8',
      env: GIT_ENV,
      stdio: ['ignore', 'pipe', 'pipe'],
    }).trim();
  }
  write(rel: string, content: string | object): void {
    const full = path.join(this.dir, rel);
    fs.mkdirSync(path.dirname(full), { recursive: true });
    fs.writeFileSync(full, typeof content === 'string' ? content : `${JSON.stringify(content)}\n`);
  }
  /** when：提交时间（Unix 秒，author 与 committer 同设）；缺省取当前时间。 */
  commit(message: string, when?: number): string {
    this.git('add', '-A');
    const env =
      when === undefined
        ? GIT_ENV
        : { ...GIT_ENV, GIT_AUTHOR_DATE: `@${when} +0000`, GIT_COMMITTER_DATE: `@${when} +0000` };
    execFileSync('git', ['commit', '-q', '--no-verify', '-m', message], {
      cwd: this.dir,
      encoding: 'utf8',
      env,
      stdio: ['ignore', 'pipe', 'pipe'],
    });
    return this.git('rev-parse', 'HEAD');
  }
  /** `git merge --no-ff`；有冲突时交给 resolve 写出解决结果再提交。 */
  merge(branch: string, message: string, resolve?: () => void): string {
    try {
      this.git('merge', '-q', '--no-ff', '--no-verify', '-m', message, branch);
    } catch (err) {
      if (!resolve) throw err;
      resolve();
      this.git('add', '-A');
      this.git('commit', '-q', '--no-verify', '-m', message);
    }
    return this.git('rev-parse', 'HEAD');
  }
  dispose(): void {
    removeQuietly(this.dir);
  }
}

/** 清临时目录；清不掉（Windows 上 git 对象只读 / 偶发占用）不影响断言结论。 */
function removeQuietly(dir: string): void {
  try {
    fs.rmSync(dir, { recursive: true, force: true, maxRetries: 3 });
  } catch {
    // 留给系统临时目录清理
  }
}

const VM_A = 'fixtures/golden/power/case-a/vm.json';
const VM_B = 'fixtures/golden/power/case-b/vm.json';
const VM_C = 'fixtures/golden/power/case-c/vm.json';
const DECKS = 'fixtures/golden/deckstring/vectors.json';
const quiet = { log: () => {} };
const verdicts = (r: AuditResult) => r.commits.map((c) => [c.sha, c.verdict]);

test('IR-G-01：raw 的新口径（不放行 M 状态可比对 JSON）只对新提交生效，历史 bless 不追溯越界', async () => {
  const lib = await load();
  const repo = new TempRepo();
  try {
    repo.write(VM_A, { counters: { x: 0 } });
    repo.write(ALLOW, '# 当前：无金标变动\n');
    const intro = repo.commit('引入清单 + 初版 vm.json');
    // 历史提交：靠旧口径的 raw 整目录放行 vm.json 的「修改」——027c7f2 一类真实提交当时就是
    // 这么过审的，且真的通过了那时的 CI。
    repo.write(VM_A, { counters: { x: 1 } });
    repo.write(ALLOW, 'raw power/case-a/**\n');
    const legacyBless = repo.commit('历史 bless：raw 整目录放行修改（旧口径下合规）');
    // 模拟「IR-G-01 新口径落地」：脚本自己的源码里出现这个标记字符串的那个提交，就是
    // rawStrictSinceCommit 认定的分界点（不影响 fixtures/golden，不出现在审计范围内）。
    repo.write('scripts/golden-diff-check.mjs', '// IR-G-01:raw-strict-since\n');
    repo.commit('落地 IR-G-01：raw 不再放行 M 状态可比对 JSON');
    // 新提交：还想用同一招（raw 整目录放行「修改」），新口径下必须越界。
    repo.write(VM_A, { counters: { x: 2 } });
    repo.write(ALLOW, 'raw power/case-a/**\n# 本轮：IR-G-01 自测\n');
    const newBless = repo.commit('新提交：还想用 raw 整目录放行修改（新口径下应越界）');

    const r = lib.auditHistory({ cwd: repo.dir, excludes: [intro], ...quiet });
    const byShaVerdict = new Map(verdicts(r) as [string, string][]);
    assert.equal(byShaVerdict.get(legacyBless), 'pass', '新口径落地之前的历史 bless 不追溯越界');
    assert.equal(
      byShaVerdict.get(newBless),
      'fail',
      '新口径落地之后，raw 不能再放行 M 状态的可比对 JSON（也没有 power 的逐路径规则兜底）',
    );
  } finally {
    repo.dispose();
  }
});

test('IR2-B-08：逐下标求差与空路径规则判错只对新提交生效，历史 bless 不追溯越界', async () => {
  const lib = await load();
  const repo = new TempRepo();
  const CLOUD = 'fixtures/golden/cloud/pool/parsed.json';
  try {
    repo.write(CLOUD, [{ id: 1 }, { id: 2 }]);
    repo.write(VM_A, { bg: { hpCurve: [30, 25] } });
    repo.write(ALLOW, '# 当前：无金标变动\n');
    const intro = repo.commit('引入清单 + 初版');
    // 历史提交：c60d77f 一类 `cloud changed:` 放行整份、8a96815 一类 `changed:bg.hpCurve` 放行变长的血线
    repo.write(CLOUD, [{ id: 1 }, { id: 2 }, { id: 3 }]);
    repo.write(VM_A, { bg: { hpCurve: [30, 25, 20] } });
    repo.write(ALLOW, 'cloud changed:\nchanged:bg.hpCurve\n');
    const legacyBless = repo.commit('历史 bless：旧粒度的清单（当时合规）');
    // 分界：脚本源码里出现 IR2-B-08 的标记（不影响 fixtures/golden）
    repo.write('scripts/golden-diff-check.mjs', '// IR2-B-08:diff-strict-since\n');
    repo.commit('落地 IR2-B-08');
    // 新提交还用同样的清单：空路径规则判错；血线逐下标报 added [3]，`changed:` 规则放不行
    repo.write(CLOUD, [{ id: 1 }, { id: 2 }, { id: 3 }, { id: 4 }]);
    repo.write(VM_A, { bg: { hpCurve: [30, 25, 20, 15] } });
    repo.write(ALLOW, 'cloud changed:\nchanged:bg.hpCurve\n# 本轮：IR2-B-08 自测\n');
    const newBless = repo.commit('新提交：还用旧粒度的清单（应越界）');
    // 写到下标一级的清单：通过
    repo.write(CLOUD, [{ id: 1 }, { id: 2 }, { id: 3 }, { id: 4 }, { id: 5 }]);
    repo.write(VM_A, { bg: { hpCurve: [30, 25, 20, 15, 10] } });
    repo.write(ALLOW, 'cloud added:[*]\nadded:bg.hpCurve[*]\n');
    const precise = repo.commit('新提交：逐下标的清单');

    const r = lib.auditHistory({ cwd: repo.dir, excludes: [intro], ...quiet });
    const byShaVerdict = new Map(verdicts(r) as [string, string][]);
    assert.equal(byShaVerdict.get(legacyBless), 'pass', '分界之前的历史 bless 按旧口径审');
    assert.equal(byShaVerdict.get(newBless), 'fail');
    const offenders = r.commits.find((c) => c.sha === newBless)!.offenders.join('\n');
    assert.match(offenders, /路径为空/);
    assert.match(offenders, /added bg\.hpCurve\[3\]/);
    assert.equal(byShaVerdict.get(precise), 'pass');
  } finally {
    repo.dispose();
  }
});

test('A3-01：跨多轮 bless 的推送逐提交审计，每轮用自己提交里的清单（整段拿最新清单审必红）', async () => {
  const lib = await load();
  const repo = new TempRepo();
  try {
    repo.write(VM_A, { game: { result: 'WON' }, counters: { x: 1, y: 1 } });
    repo.write(VM_B, { game: { result: 'LOST' } });
    repo.write(DECKS, { cases: [{ code: 'AAE' }] });
    const root = repo.commit('金标首版');
    repo.write(VM_B, { game: { result: 'UNKNOWN' } });
    const historical = repo.commit('清单引入之前的一轮 bless（没有清单可写）');
    repo.write(ALLOW, '# 当前：无金标变动\n');
    const intro = repo.commit('EN-13c 引入 BLESS.allow');
    repo.write(VM_A, { game: { result: 'WON' }, counters: { x: 2, y: 1 } });
    repo.write(ALLOW, 'changed:counters.x\n');
    const round1 = repo.commit('第一轮 bless');
    // 第二轮按 R7 覆盖重写清单：第一轮的 counters.x 已不在清单里
    repo.write(VM_A, { game: { result: 'WON' }, counters: { x: 2, y: 5 } });
    repo.write(DECKS, { cases: [{ code: 'AAEA' }] });
    repo.write(ALLOW, 'changed:counters.y\ndeckstring changed:cases[*].code\n');
    const round2 = repo.commit('第二轮 bless');

    const r = lib.auditHistory({ cwd: repo.dir, excludes: [root], ...quiet });
    assert.equal(r.bad, 0, JSON.stringify(r.commits, null, 1));
    assert.equal(r.intro, intro);
    assert.deepEqual(verdicts(r), [
      [historical, 'historical'],
      [intro, 'no-golden'],
      [round1, 'pass'],
      [round2, 'pass'],
    ]);
    assert.equal(r.worktree, null, '工作区干净时不产生工作区条目');
  } finally {
    repo.dispose();
  }
});

test('A3-01：清单没随提交改、清单引入后另起旧基线不带清单、删清单、工作区未提交的 bless 都越界', async () => {
  const lib = await load();
  const repo = new TempRepo();
  try {
    repo.write(VM_A, { counters: { x: 1 } });
    repo.write(VM_C, { counters: { z: 1 } });
    const root = repo.commit('金标首版');
    repo.write(ALLOW, 'changed:counters.x\n');
    repo.write(VM_A, { counters: { x: 2 } });
    const intro = repo.commit('引入清单并 bless');
    // 上一轮的清单恰好也覆盖这条路径，但清单没随本次提交改：不得自动放行
    repo.write(VM_A, { counters: { x: 3 } });
    const stale = repo.commit('bless 但没改清单');
    // 从清单引入之前的旧提交另起分支，改金标不写清单，再合回来
    repo.git('checkout', '-q', '-b', 'old', root);
    repo.write(VM_C, { counters: { z: 2 } });
    const oldBase = repo.commit('旧基线上的 bless');
    repo.git('checkout', '-q', 'main');
    const merge = repo.merge('old', '合入旧基线分支');
    // 删掉清单之后再改金标
    fs.rmSync(path.join(repo.dir, ALLOW));
    const drop = repo.commit('删掉清单');
    repo.write(VM_A, { counters: { x: 4 } });
    const noAllow = repo.commit('没有清单的 bless');

    const r = lib.auditHistory({ cwd: repo.dir, excludes: [intro], ...quiet });
    // stale 与 oldBase 在两条平行的线上，先后不定：按提交比对
    assert.deepEqual(
      new Map(verdicts(r) as [string, string][]),
      new Map([
        [stale, 'fail'],
        [oldBase, 'fail'],
        [merge, 'merge-inherited'],
        [drop, 'fail'],
        [noAllow, 'fail'],
      ]),
    );
    assert.equal(r.bad, 4);
    const offenders = (sha: string) => r.commits.find((c) => c.sha === sha)!.offenders.join('\n');
    assert.match(offenders(stale), /未随本次/);
    assert.match(offenders(oldBase), /没有 fixtures\/golden\/BLESS\.allow/);
    assert.match(offenders(drop), /删除/);

    // 工作区（本地提交前自查）：改了金标没改清单 → 越界；清单写上本轮规则 → 通过
    repo.git('reset', '-q', '--hard', stale);
    repo.write(VM_A, { counters: { x: 9 } });
    const dirty = lib.auditHistory({ cwd: repo.dir, excludes: ['HEAD'], ...quiet });
    assert.equal(dirty.commits.length, 0);
    assert.equal(dirty.worktree?.verdict, 'fail');
    assert.equal(dirty.bad, 1);
    repo.write(ALLOW, 'changed:counters.x\n# 本轮：工作区自查\n');
    const fixed = lib.auditHistory({ cwd: repo.dir, excludes: ['HEAD'], ...quiet });
    assert.equal(fixed.worktree?.verdict, 'pass');
    assert.equal(fixed.bad, 0);
  } finally {
    repo.dispose();
  }
});

test('A3-01 / IR-G2-02 / IR2-B-01：push（含首推）审全部历史——不按 before 取范围、不排除远端其它分支，feat 上早已推送的越界提交照样审到', async () => {
  const lib = await load();
  const origin = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-golden-origin-'));
  const repo = new TempRepo();
  try {
    execFileSync('git', ['init', '-q', '--bare', origin], { env: GIT_ENV, stdio: 'ignore' });
    repo.git('remote', 'add', 'origin', origin);
    repo.write(VM_A, { counters: { x: 1 } });
    const root = repo.commit('金标首版');
    repo.git('push', '-q', '--no-verify', 'origin', 'main');
    // feat 已推送：清单引入 + 一个当年 CI 红着推上去的越界提交
    repo.git('checkout', '-q', '-b', 'feat');
    repo.write(ALLOW, '# 当前：无金标变动\n');
    const intro = repo.commit('引入清单');
    repo.write(VM_A, { counters: { x: 2 } });
    const featBad = repo.commit('feat 上的越界 bless');
    repo.git('push', '-q', '--no-verify', 'origin', 'feat');
    // wp 从 feat 分出，这一轮 bless 合规
    repo.git('checkout', '-q', '-b', 'wp');
    repo.write(VM_A, { counters: { x: 3 } });
    repo.write(ALLOW, 'changed:counters.x\n');
    const wp1 = repo.commit('wp 的 bless');
    repo.git('push', '-q', '--no-verify', 'origin', 'wp');
    repo.git('fetch', '-q', 'origin');
    repo.git('remote', 'set-head', 'origin', 'main');

    const first = lib.resolveAuditExcludes({
      cwd: repo.dir,
      prBase: '',
      pushBefore: '0'.repeat(40),
      branch: 'wp',
    });
    // IR2-B-01：原先排除 origin/feat、origin/main 上已有的提交，feat 上那个越界提交在 wp 的推送审计里
    // 看不见（判 pass 洗绿）；现在审全部历史，它在任何一次推送里都红。
    assert.deepEqual(first.excludes, []);
    const r = lib.auditHistory({ cwd: repo.dir, excludes: first.excludes, ...quiet });
    assert.deepEqual(verdicts(r), [
      [root, 'historical'],
      [intro, 'no-golden'],
      [featBad, 'fail'],
      [wp1, 'pass'],
    ]);
    assert.equal(r.bad, 1);

    // IR-G2-02：普通推送不按 before 取范围——before 有效、失效还是全 0 都一样；PR 仍然只审 base
    // 之后的提交（快速反馈），合并后目标分支的 push 事件再审全部历史。
    const pushed = lib.resolveAuditExcludes({ cwd: repo.dir, pushBefore: root, branch: 'wp' });
    assert.deepEqual(pushed.excludes, first.excludes);
    const gone = lib.resolveAuditExcludes({
      cwd: repo.dir,
      pushBefore: 'f'.repeat(40),
      branch: 'wp',
    });
    assert.deepEqual(gone.excludes, first.excludes);
    assert.deepEqual(lib.resolveAuditExcludes({ cwd: repo.dir, prBase: root }).excludes, [root]);
  } finally {
    repo.dispose();
    removeQuietly(origin);
  }
});

test('IR2-B-01：红测——越界提交先推到分支 X（红），再合进 Y（非快进 / 快进）推送，或别的远端分支也含它，推送审计仍判越界', async () => {
  const lib = await load();
  const origin = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-golden-origin-'));
  const repo = new TempRepo();
  try {
    execFileSync('git', ['init', '-q', '--bare', origin], { env: GIT_ENV, stdio: 'ignore' });
    repo.git('remote', 'add', 'origin', origin);
    repo.write(VM_A, { counters: { x: 1 } });
    repo.commit('金标首版');
    repo.write(ALLOW, '# 当前：无金标变动\n');
    repo.commit('引入清单');
    repo.git('push', '-q', '--no-verify', 'origin', 'main');
    // X：清单没随本次提交改的越界 bless，推上去（CI 红）
    repo.git('checkout', '-q', '-b', 'x');
    repo.write(VM_A, { counters: { x: 2 } });
    const bad = repo.commit('越界 bless（清单没覆盖）');
    repo.git('push', '-q', '--no-verify', 'origin', 'x');
    const auditPush = (branch: string) => {
      repo.git('fetch', '-q', 'origin');
      const { excludes } = lib.resolveAuditExcludes({
        cwd: repo.dir,
        pushBefore: '0'.repeat(40),
        branch,
      });
      return lib.auditHistory({ cwd: repo.dir, excludes, worktree: false, ...quiet });
    };
    const judged = (r: AuditResult) => r.commits.find((c) => c.sha === bad)?.verdict;
    const onX = auditPush('x');
    assert.equal(judged(onX), 'fail', 'X 自己的推送判越界');
    assert.ok(onX.bad >= 1);

    // Y：从 main 分出、非快进合并 X 再推送——合并提交的金标等于父提交 X（merge-inherited），
    // 原先 Y 的范围又排除了 origin/x 已有的提交，越界 bless 在这里洗绿。
    repo.git('checkout', '-q', '-b', 'y', 'main');
    repo.merge('x', '合入 x（非快进）');
    repo.git('push', '-q', '--no-verify', 'origin', 'y');
    const onY = auditPush('y');
    assert.equal(
      judged(onY),
      'fail',
      `非快进合并后的推送仍要审到越界提交：${JSON.stringify(verdicts(onY))}`,
    );
    assert.ok(onY.bad >= 1);

    // Z：快进合并——头就是越界提交本身，但它已在 origin/x（与 origin/y）上
    repo.git('checkout', '-q', '-b', 'z', 'main');
    repo.git('merge', '-q', '--ff-only', 'x');
    repo.git('push', '-q', '--no-verify', 'origin', 'z');
    const onZ = auditPush('z');
    assert.equal(
      judged(onZ),
      'fail',
      `快进合并后的推送仍要审到越界提交：${JSON.stringify(verdicts(onZ))}`,
    );
    assert.ok(onZ.bad >= 1);

    // 不合并也能洗：有人从 X 分出 W 并推送，此后 X 自己的推送范围原先会排除 origin/w 已有的提交
    repo.git('checkout', '-q', '-b', 'w', 'x');
    repo.git('push', '-q', '--no-verify', 'origin', 'w');
    repo.git('checkout', '-q', 'x');
    const again = auditPush('x');
    assert.equal(judged(again), 'fail', '别的远端分支也含它时，X 之后的推送仍红（粘滞）');
  } finally {
    repo.dispose();
    removeQuietly(origin);
  }
});

test('IR2-B-01：红测——strictSince 之前的旧基线分出的分支上、之后才写的 raw 不能放行 M 状态的 vm.json', async () => {
  const lib = await load();
  const repo = new TempRepo();
  const T = 1_700_000_000;
  try {
    repo.write(VM_A, { counters: { x: 0 } });
    repo.write(ALLOW, '# 当前：无金标变动\n');
    const intro = repo.commit('引入清单 + 初版 vm.json', T);
    // 旧基线分支：在新口径落地之前分出
    repo.git('checkout', '-q', '-b', 'old');
    repo.write(VM_A, { counters: { x: 1 } });
    repo.write(ALLOW, 'raw power/case-a/**\n');
    const legacy = repo.commit('新口径落地之前写的 raw bless（旧口径下合规）', T + 10);
    // main：落地 IR-G-01 新口径（脚本源码里出现标记字符串的提交）
    repo.git('checkout', '-q', 'main');
    repo.write('scripts/golden-diff-check.mjs', '// IR-G-01:raw-strict-since\n');
    repo.commit('落地 IR-G-01：raw 不再放行 M 状态可比对 JSON', T + 20);
    // 旧基线分支上、新口径落地**之后**才写的 bless：拓扑上不是 strictSince 的后代
    repo.git('checkout', '-q', 'old');
    repo.write(VM_A, { counters: { x: 2 } });
    repo.write(ALLOW, 'raw power/case-a/**\n# 本轮：旧基线上的新 bless\n');
    const late = repo.commit('新口径落地之后在旧基线上写的 raw bless', T + 30);
    repo.git('checkout', '-q', 'main');
    repo.merge('old', '合入旧基线分支');

    const r = lib.auditHistory({ cwd: repo.dir, excludes: [intro], worktree: false, ...quiet });
    const byShaVerdict = new Map(verdicts(r) as [string, string][]);
    assert.equal(byShaVerdict.get(legacy), 'pass', '落地之前写的历史 bless 仍按旧口径（不追溯）');
    assert.equal(
      byShaVerdict.get(late),
      'fail',
      '落地之后写的 bless 即便分自旧基线，raw 也不能放行 M 状态的 vm.json',
    );
  } finally {
    repo.dispose();
  }
});

test('IR2-B-01：AUDIT.waive——按完整提交号登记理由的越界提交判 waived、不计 bad；简写 / 缺理由报错并计 bad', async () => {
  const lib = await load();
  assert.equal(lib.AUDIT_WAIVE_FILE, 'fixtures/golden/AUDIT.waive');
  const full = 'a'.repeat(40);
  const parsed = lib.parseAuditWaive(
    [
      '# 注释',
      '',
      `${full}   已复核：只改了 counters.x`,
      'abc1234 简写不认',
      `${'b'.repeat(40)}`,
    ].join('\n'),
  );
  assert.deepEqual([...parsed.waived.entries()], [[full, '已复核：只改了 counters.x']]);
  assert.equal(parsed.errors.length, 2, parsed.errors.join(' / '));

  const repo = new TempRepo();
  try {
    repo.write(VM_A, { counters: { x: 1 } });
    repo.commit('金标首版');
    repo.write(ALLOW, '# 当前：无金标变动\n');
    const intro = repo.commit('引入清单');
    repo.write(VM_A, { counters: { x: 2 } });
    const bad = repo.commit('越界 bless');
    const red = lib.auditHistory({ cwd: repo.dir, excludes: [intro], ...quiet });
    assert.equal(red.bad, 1);

    // 豁免清单本身不算金标变动（与 BLESS.allow / README 同列）
    repo.write(
      'fixtures/golden/AUDIT.waive',
      `${bad} 已推送的越界 bless，逐字段复核无误（评审：x）\n`,
    );
    const waivedAt = repo.commit('登记豁免');
    const ok = lib.auditHistory({ cwd: repo.dir, excludes: [intro], ...quiet });
    assert.equal(ok.bad, 0, JSON.stringify(ok.commits, null, 1));
    const entry = ok.commits.find((c) => c.sha === bad)!;
    assert.equal(entry.verdict, 'waived');
    assert.equal(entry.waivedVerdict, 'fail');
    assert.match(entry.waiver ?? '', /逐字段复核/);
    assert.equal(
      ok.commits.find((c) => c.sha === waivedAt)?.verdict,
      'no-golden',
      '只改豁免清单的提交不算金标变动',
    );

    // 写错的豁免清单不能静默生效
    repo.write('fixtures/golden/AUDIT.waive', `${bad.slice(0, 7)} 简写\n`);
    repo.commit('豁免写成简写');
    const broken = lib.auditHistory({ cwd: repo.dir, excludes: [intro], ...quiet });
    assert.equal(broken.waiveErrors.length, 1);
    assert.equal(broken.bad, 2, '越界提交不再被豁免 + 清单有误本身计一次');
  } finally {
    repo.dispose();
  }
});

test('IR-G2-02：红测——push 按 before 取范围不粘滞，上一次推送越界的提交在下一次推送里再也审不到', async () => {
  const lib = await load();
  const repo = new TempRepo();
  try {
    repo.write(ALLOW, '# 当前：无金标变动\n');
    repo.commit('引入清单');
    // 第一次推送：一次清单没覆盖的越界 bless（可能是 CI 被 cancel-in-progress 取消、或还没来得
    // 及标红就有了下一次推送——不管哪种，它当时都没有真正被判过）。
    repo.write(VM_A, { counters: { x: 1 } });
    const bad = repo.commit('越界 bless（清单没覆盖，第一次推送）');
    // 第二次推送：新的合规 bless。before 是上一次推送后的位置，也就是 bad 本身。
    repo.write(VM_A, { counters: { x: 2 } });
    repo.write(ALLOW, 'changed:counters.x\n');
    repo.commit('合规 bless（第二次推送）');

    const { excludes } = lib.resolveAuditExcludes({
      cwd: repo.dir,
      pushBefore: bad,
      branch: 'main',
    });
    const r = lib.auditHistory({ cwd: repo.dir, excludes, worktree: false, ...quiet });
    // 现状（修复前）：excludes=[bad] 把 bad 排除在审计范围之外——它的越界永远不会被发现，
    // 这条断言现在应为红。
    assert.ok(
      r.commits.some((c) => c.sha === bad && c.verdict === 'fail'),
      `bad 提交应在后续推送里仍被审到并判越界，实际只审到：${JSON.stringify(verdicts(r))}`,
    );
  } finally {
    repo.dispose();
  }
});

test('A3-01：合并提交——改动都来自父提交时交给原提交审；解决冲突新产生的改动要被合并的清单放行', async () => {
  const lib = await load();
  const repo = new TempRepo();
  try {
    repo.write(VM_A, { counters: { x: 1, y: 1 } });
    repo.write(VM_B, { game: { result: 'WON' } });
    repo.write(ALLOW, '# 当前：无金标变动\n');
    const root = repo.commit('金标首版 + 清单');
    // 两边各 bless 不同的文件，清单冲突按一侧解决：合并本身没有新改动
    repo.git('checkout', '-q', '-b', 'side');
    repo.write(VM_B, { game: { result: 'UNKNOWN' } });
    repo.write(ALLOW, 'changed:game.result\n');
    const side1 = repo.commit('side：bless game.result');
    repo.git('checkout', '-q', 'main');
    repo.write(VM_A, { counters: { x: 2, y: 1 } });
    repo.write(ALLOW, 'changed:counters.x\n');
    const main1 = repo.commit('main：bless counters.x');
    const clean = repo.merge('side', '合入 side（清单冲突取 main 一侧）', () =>
      repo.write(ALLOW, 'changed:counters.x\n'),
    );
    // 两边都 bless 了同一份单行 JSON：合并时重新 bless，清单写两边规则的并集
    const base2 = clean;
    repo.git('checkout', '-q', '-b', 'side2');
    repo.write(VM_A, { counters: { x: 2, y: 5 } });
    repo.write(ALLOW, 'changed:counters.y\n');
    const side2 = repo.commit('side2：bless counters.y');
    repo.git('checkout', '-q', 'main');
    repo.write(VM_A, { counters: { x: 3, y: 1 } });
    // 规则与上一轮相同时，靠「本轮」注释让清单确实随本提交改过（否则 git 看不到清单变动）
    repo.write(ALLOW, '# 本轮：main 第二轮\nchanged:counters.x\n');
    const main2 = repo.commit('main：再 bless counters.x');
    const rebless = repo.merge('side2', '合入 side2（重新 bless）', () => {
      repo.write(VM_A, { counters: { x: 3, y: 5 } });
      repo.write(ALLOW, 'changed:counters.x\nchanged:counters.y\n');
    });

    const r = lib.auditHistory({ cwd: repo.dir, excludes: [root], ...quiet });
    assert.equal(r.bad, 0, JSON.stringify(r.commits, null, 1));
    const byVerdict = new Map(r.commits.map((c) => [c.sha, c.verdict]));
    assert.equal(byVerdict.get(side1), 'pass');
    assert.equal(byVerdict.get(main1), 'pass');
    assert.equal(byVerdict.get(clean), 'merge-inherited');
    assert.equal(byVerdict.get(side2), 'pass');
    assert.equal(byVerdict.get(main2), 'pass');
    assert.equal(byVerdict.get(rebless), 'merge-pass');

    // 同样的冲突，解决时顺手多改了一条清单没写的路径：合并提交越界
    repo.git('reset', '-q', '--hard', main2);
    const sneaky = repo.merge('side2', '合入 side2（夹带改动）', () => {
      repo.write(VM_A, { counters: { x: 3, y: 5, z: 7 } });
      repo.write(ALLOW, 'changed:counters.x\nchanged:counters.y\n');
    });
    const bad = lib.auditHistory({ cwd: repo.dir, excludes: [base2], ...quiet });
    assert.deepEqual(
      bad.commits.map((c) => c.verdict),
      ['pass', 'pass', 'merge-fail'],
      JSON.stringify(bad.commits, null, 1),
    );
    assert.equal(bad.commits[2]!.sha, sneaky);
    assert.match(bad.commits[2]!.offenders.join('\n'), /counters\.z/);
  } finally {
    repo.dispose();
  }
});

test('r13-xtask ⑤：审计里 reordered 只放行纯重排，换序时夹带改值越界；旧的宽规则照旧放行（历史提交审计结论不变）', async () => {
  const lib = await load();
  const repo = new TempRepo();
  const a = { cardId: 'A', cost: 1, possible: false };
  const b = { cardId: 'B', cost: 3, possible: true };
  const vm = (candidates: object[], extra: object = {}) => ({
    secrets: { candidates, count: 1, ...extra },
  });
  try {
    repo.write(VM_A, vm([a, b]));
    repo.write(ALLOW, '# 当前：无金标变动\n');
    const intro = repo.commit('引入清单 + 初版');
    // r10b 那一轮的真实形态：仍可能的在前（纯重排）+ 同轮新增 possibleCount
    repo.write(VM_A, vm([b, a], { possibleCount: 1 }));
    repo.write(ALLOW, 'reordered:secrets.candidates\nadded:secrets.possibleCount\n');
    const pure = repo.commit('只换序 + 新增字段');
    // 换回去的同时改了一个元素的 cost：不再是纯重排，越界
    repo.write(VM_A, vm([a, { ...b, cost: 9 }], { possibleCount: 1 }));
    repo.write(ALLOW, 'reordered:secrets.candidates\n# 本轮：夹带改值\n');
    const sneaky = repo.commit('换序时夹带改值');
    // 同样的改动写旧的宽规则 added+removed+changed：照旧放行——新种类不改变既有种类的口径，
    // 历史提交（按各自提交里的 BLESS.allow 审）的结论不变
    repo.write(
      VM_A,
      vm(
        [
          { ...b, cost: 9 },
          { ...a, cost: 2 },
        ],
        { possibleCount: 1 },
      ),
    );
    repo.write(ALLOW, 'added+removed+changed:secrets.candidates\n');
    const wide = repo.commit('旧的宽规则');

    const r = lib.auditHistory({ cwd: repo.dir, excludes: [intro], ...quiet });
    const byShaVerdict = new Map(verdicts(r) as [string, string][]);
    assert.equal(byShaVerdict.get(pure), 'pass', JSON.stringify(r.commits, null, 1));
    assert.equal(byShaVerdict.get(sneaky), 'fail');
    assert.match(
      r.commits.find((c) => c.sha === sneaky)!.offenders.join('\n'),
      /changed secrets\.candidates\[\d\]\.(cardId|cost)/,
    );
    assert.equal(byShaVerdict.get(wide), 'pass');
    assert.equal(r.bad, 1);
  } finally {
    repo.dispose();
  }
});
