/**
 * R12-X1 / r11 NEW-02：hm-ui 两包体积门禁的锁。
 *
 * - 判定逻辑（预算校验 / 产物断言 / 路径残留 / 超限 · 预警 · 可下调 / --update / --base 新旧比较 / 命令行）走跨语言向量
 *   `xtask/fixtures/ui-size-vectors.json`——xtask 的 `ui_size.rs` 单测读同一份，两份实现的判定与文案逐字一致
 *   （r15-xtask-finish 从 src/test/fixtures 搬到 xtask 侧：删 src/test 之后向量随 Rust 用例留下）；
 * - 仓库里的预算文件 `crates/hm-ui/size-budget.json` 合法、写回格式与提交的字节一致；
 * - `scripts/build-ui.mjs` 的路径前缀映射（只在 release 档、追加不覆盖已有 RUSTFLAGS）与 cargo 配置无 rustflags 的前提；
 * - `crates/hm-ui/tools/measure.mjs` 不再自带 600 KB 的旧口径；
 * - R13-X1：跟主窗开关走——主窗为 TS（回退）时校验完预算即跳过、退出 0（`--force` 照量）；判定 / 文案走同一份向量的
 *   `mainWindow` 组，另在临时目录里用子进程跑真脚本锁退出码。
 *
 * 只用字符串 / 内存夹具与临时目录，不跑 gzip / trunk（windows-verify 也在 Windows 上跑本文件）。CI 作业的锁在 ciWorkflows.test.ts。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import { pathToFileURL } from 'node:url';

const ROOT = path.resolve(__dirname, '../..');
const read = (rel: string) => fs.readFileSync(path.join(ROOT, rel), 'utf8');
const loadScript = <T>(rel: string): Promise<T> =>
  import(pathToFileURL(path.join(ROOT, rel)).href) as Promise<T>;

type Json = null | boolean | number | string | Json[] | { [k: string]: Json };
type Obj = { [k: string]: Json };
const isObj = (v: unknown): v is Obj => v !== null && typeof v === 'object' && !Array.isArray(v);

/** JSON Merge Patch（RFC 7386）：对象逐键合并、null 删键、其余（含数组）整体替换。 */
function mergePatch(target: Json | undefined, patch: Json): Json {
  if (!isObj(patch)) return structuredClone(patch);
  const out: Obj = isObj(target) ? structuredClone(target) : {};
  for (const [k, v] of Object.entries(patch)) {
    if (v === null) delete out[k];
    else out[k] = mergePatch(out[k], v);
  }
  return out;
}

interface Line {
  level: 'info' | 'warn' | 'error';
  text: string;
}
interface Measured {
  [name: string]: { file: string; gz: number; raw: number };
}
interface Prefix {
  from: string;
  to: string;
}
interface CheckLib {
  BUDGET_FILE: string;
  DIST_DIR: string;
  METHOD_ID: string;
  GZIP_ARGS: string[];
  MIN_REASON_CHARS: number;
  /** R13-X7：静态校验 max − last.gz > step 的预警行 */
  staleMaxWarnings(budget: Json): string[];
  /** R13-X7：--base 基线无预算文件时的输出行（含一条预警） */
  baseMissingLines(rev: string): Line[];
  /** R13-X7：ruleChanges 的路径是否覆盖改动处 */
  ruleCovers(rule: string, path: string): boolean;
  validateBudget(raw: unknown): string[];
  findArtifacts(
    names: string[],
    budget: Json,
  ): { files: Record<string, string | null>; problems: string[] };
  countOccurrences(bytes: Buffer, needle: Buffer): number;
  leakProblems(input: {
    label: string;
    file: string;
    bytes: Buffer;
    prefixes: Prefix[];
    sep: string;
  }): string[];
  lowerTarget(gz: number, margin: number, roundTo: number): number;
  evaluate(
    budget: Json,
    measured: Measured,
  ): { lines: Line[]; proposals: { name: string; from: number; to: number }[] };
  applyUpdate(
    budget: Json,
    measured: Measured,
    meta: { date: string; commit: string },
  ): { budget: Json; changes: string[] };
  serializeBudget(budget: Json): string;
  jsonEqual(a: unknown, b: unknown): boolean;
  compareWithBase(base: unknown, cur: Json, rev: string): { errors: string[]; infos: string[] };
  parseCli(argv: string[]): { opts?: Record<string, string | boolean | null>; error?: string };
  mainWindowSkip(build: 'wasm' | 'ts', opts?: { force?: boolean }): string | null;
}
interface BuildUiLib {
  REMAP_REPO: string;
  REMAP_CARGO_HOME: string;
  REMAP_RUSTUP_HOME: string;
  remapPrefixes(input: {
    root: string;
    env?: Record<string, string | undefined>;
    platform?: string;
  }): Prefix[];
  remapFlags(prefixes: Prefix[]): string[];
  withRustflags(
    env: Record<string, string | undefined>,
    extra: string[],
  ): Record<string, string | undefined>;
  trunkEnv(
    env: Record<string, string | undefined>,
    opts?: { dev?: boolean; root?: string; platform?: string },
  ): Record<string, string | undefined>;
}

const check = () => loadScript<CheckLib>('scripts/check-ui-size.mjs');
const buildUi = () => loadScript<BuildUiLib>('scripts/build-ui.mjs');

interface Vectors {
  budget: Obj;
  validate: { name: string; budget?: Json; raw?: Json; problems: string[] }[];
  artifacts: {
    name: string;
    names: string[];
    files: Record<string, string | null>;
    problems: string[];
  }[];
  leak: {
    name: string;
    bytes: string;
    prefixes: Prefix[];
    sep: string;
    label: string;
    file: string;
    problems: string[];
  }[];
  evaluate: {
    name: string;
    budget: Json;
    measured: Measured;
    lines: Line[];
    proposals: { name: string; from: number; to: number }[];
  }[];
  lower: { gz: number; margin: number; roundTo: number; to: number }[];
  stale: { name: string; budget: Json; warnings: string[] }[];
  baseMissing: { rev: string; lines: Line[] }[];
  covers: { rule: string; path: string; covered: boolean }[];
  update: {
    name: string;
    budget: Json;
    measured: Measured;
    date: string;
    commit: string;
    expect: Json;
    changes: string[];
  }[];
  base: {
    name: string;
    rev: string;
    baseBudget?: Json;
    baseRaw?: Json;
    budget: Json;
    errors: string[];
    infos: string[];
  }[];
  cli: { argv: string[]; error?: string; opts?: Record<string, string | boolean | null> }[];
  mainWindow: { build: 'wasm' | 'ts'; force: boolean; skip: string | null }[];
}
const VECTORS = JSON.parse(read('xtask/fixtures/ui-size-vectors.json')) as Vectors;
const budgetOf = (patch: Json | undefined) => mergePatch(VECTORS.budget, patch ?? {});

test('R12-X1 向量：预算文件校验（字段 / 链 / 上调须 reason + approvedBy / max 必须等于 history 末条）', async () => {
  const { validateBudget } = await check();
  assert.ok(VECTORS.validate.length >= 10);
  for (const v of VECTORS.validate) {
    const raw = v.raw !== undefined ? v.raw : budgetOf(v.budget);
    assert.deepEqual(validateBudget(raw), v.problems, v.name);
  }
});

test('R12-X1 向量：产物断言（主窗 wasm 恰好一个、overlay.html / 悬浮层 JS 在位）', async () => {
  const { findArtifacts } = await check();
  const budget = budgetOf({});
  for (const v of VECTORS.artifacts) {
    const r = findArtifacts(v.names, budget);
    assert.deepEqual(r.problems, v.problems, v.name);
    assert.deepEqual(r.files, v.files, v.name);
  }
});

test('R12-X1 向量：wasm 里残留构建机绝对路径即不作数（POSIX / Windows 分隔符）', async () => {
  const { leakProblems, countOccurrences } = await check();
  for (const v of VECTORS.leak) {
    const bytes = Buffer.from(v.bytes, 'utf8');
    assert.deepEqual(
      leakProblems({ label: v.label, file: v.file, bytes, prefixes: v.prefixes, sep: v.sep }),
      v.problems,
      v.name,
    );
  }
  assert.equal(countOccurrences(Buffer.from('aaaa'), Buffer.from('aa')), 2, '不重叠计数');
});

test('R12-X1 向量：超上限红、余量 < warnRatio × margin 预警、较 last 涨超步长预警、低于上限超过步长提示下调', async () => {
  const { evaluate, lowerTarget } = await check();
  for (const v of VECTORS.evaluate) {
    const r = evaluate(budgetOf(v.budget), v.measured);
    assert.deepEqual(r.lines, v.lines, v.name);
    assert.deepEqual(r.proposals, v.proposals, v.name);
  }
  for (const v of VECTORS.lower) {
    assert.equal(lowerTarget(v.gz, v.margin, v.roundTo), v.to, JSON.stringify(v));
    assert.ok(v.to >= v.gz && v.to <= v.gz + v.margin, '下调后的上限落在 [实测, 实测 + 余量]');
  }
});

test('R12-X1 向量：--update 下调并追加 history、改写 last，不改入参，写回后仍合法', async () => {
  const { applyUpdate, validateBudget, jsonEqual, evaluate } = await check();
  for (const v of VECTORS.update) {
    const before = budgetOf(v.budget);
    const snapshot = JSON.stringify(before);
    const r = applyUpdate(before, v.measured, { date: v.date, commit: v.commit });
    assert.equal(JSON.stringify(before), snapshot, `${v.name}：入参被改了`);
    assert.ok(jsonEqual(r.budget, budgetOf(v.expect)), `${v.name}\n${JSON.stringify(r.budget)}`);
    assert.deepEqual(r.changes, v.changes, v.name);
    assert.deepEqual(validateBudget(r.budget), [], v.name);
    // 下调之后不会立刻再提示下调（max − gz ≤ margin ≤ step）
    assert.deepEqual(evaluate(r.budget, v.measured).proposals, [], v.name);
  }
});

test('NEW-c13ci-03：warnRatio ≤ 1 − roundTo / margin 自检——满足时最差的下调也不预警，不满足判配置错误（下调完即预警）；仓库预算两包满足', async () => {
  const { validateBudget, applyUpdate, evaluate } = await check();
  // 最差实测：gz + margin 比 roundTo 的整数倍少 1 B → 下调后余量只剩 margin − roundTo + 1 = 4001 B（悬浮层 5000 / 1000）
  const worst: Measured = { overlay: { file: 'hm-ui-overlay_bg.wasm', gz: 135999, raw: 300000 } };
  const warnsAfterUpdate = (budget: Json) => {
    const r = applyUpdate(budget, worst, { date: '2026-10-10', commit: 'cccc3333' });
    assert.deepEqual(
      r.changes,
      ['已下调：悬浮层包 上限 150000 → 140000 B'],
      '夹具：悬浮层按棘轮下调',
    );
    return evaluate(r.budget, worst).lines.filter((l) => l.level === 'warn');
  };
  // 满足：向量夹具 warnRatio 0.8，悬浮层恰在边界（0.8 = 1 − 1000 / 5000）——校验通过，4001 B ≥ 4000 B 不预警
  const ok = budgetOf({});
  assert.deepEqual(validateBudget(ok), []);
  assert.deepEqual(warnsAfterUpdate(ok), []);
  // 不满足：0.9 > 1 − 1000 / 5000——校验报配置错误并说明原因；照这份配置下调，4001 B < 4500 B 立刻预警
  const bad = budgetOf({ warnRatio: 0.9 });
  const problems = validateBudget(bad);
  assert.equal(problems.length, 1, problems.join('\n'));
  assert.match(problems[0], /^packages\.overlay\.margin 与 warnRatio、roundTo 不相容/);
  assert.ok(problems[0].includes('warnRatio ≤ 1 − roundTo / margin'), problems[0]);
  assert.ok(problems[0].includes('（现为 0.9 > 1 − 1000 / 5000）'), problems[0]);
  assert.ok(problems[0].includes('每次下调完都会预警（配置错误）'), problems[0]);
  assert.deepEqual(
    warnsAfterUpdate(bad).map((l) => l.text),
    ['预警：悬浮层包 余量 4001 B，已不足余量基准 5000 B 的 90%（已到上限的 97.1%）'],
  );
  // 仓库预算：warnRatio 0.5，主窗 0.5 ≤ 1 − 1000 / 10000 = 0.9，悬浮层 0.5 ≤ 1 − 1000 / 5000 = 0.8
  const repo = JSON.parse(read('crates/hm-ui/size-budget.json')) as {
    warnRatio: number;
    roundTo: number;
    packages: Record<string, { margin: number }>;
  };
  for (const [name, pkg] of Object.entries(repo.packages))
    assert.ok(
      repo.warnRatio * pkg.margin <= pkg.margin - repo.roundTo,
      `${name}：warnRatio ${repo.warnRatio} > 1 − ${repo.roundTo} / ${pkg.margin}`,
    );
});

test('R13-X7 向量：静态校验 max − last.gz > step 记预警；基线无预算文件明说跳过并记预警；ruleChanges 路径覆盖', async () => {
  const { staleMaxWarnings, baseMissingLines, ruleCovers } = await check();
  assert.ok(VECTORS.stale.some((v) => v.warnings.length > 0));
  for (const v of VECTORS.stale)
    assert.deepEqual(staleMaxWarnings(budgetOf(v.budget)), v.warnings, v.name);
  for (const v of VECTORS.baseMissing) {
    const lines = baseMissingLines(v.rev);
    assert.deepEqual(lines, v.lines, v.rev);
    assert.ok(
      lines.some((l) => l.level === 'warn'),
      '基线无预算文件不能静默跳过：须记一条预警',
    );
  }
  for (const v of VECTORS.covers)
    assert.equal(ruleCovers(v.rule, v.path), v.covered, `${v.rule} ⊇ ${v.path}`);
});

test('R13-X7：--base 比较锁全字段——向量覆盖 step / margin / warnRatio / 正则 / companions / method / 新增包 / 删字段，且仓库预算对自身无改动', async () => {
  const { compareWithBase } = await check();
  const names = VECTORS.base.map((v) => v.name).join('\n');
  for (const what of ['warnRatio', 'step', 'margin', '正则', 'ruleChanges', '新增包', '删字段'])
    assert.ok(names.includes(what), `--base 向量缺「${what}」一类`);
  const flagged = VECTORS.base.flatMap((v) => v.errors).join('\n');
  for (const path of [
    'warnRatio',
    'packages.main.step',
    'packages.main.margin',
    'packages.overlay.wasm',
    'packages.main.companions',
    'method.description',
    'packages.side',
  ])
    assert.ok(flagged.includes(`：${path} 被改动`), `--base 向量没锁到 ${path} 的改动`);
  const repo = JSON.parse(read('crates/hm-ui/size-budget.json')) as Json;
  assert.deepEqual(compareWithBase(repo, repo, 'HEAD'), { errors: [], infos: [] });
});

test('R12-X1 向量：--base 新旧比较（history 只许追加、包不许删、列出上限变化；键序不算改动）', async () => {
  const { compareWithBase, jsonEqual } = await check();
  for (const v of VECTORS.base) {
    const base = v.baseRaw !== undefined ? v.baseRaw : budgetOf(v.baseBudget);
    const r = compareWithBase(base, budgetOf(v.budget), v.rev);
    assert.deepEqual(r.errors, v.errors, v.name);
    assert.deepEqual(r.infos, v.infos, v.name);
  }
  assert.ok(jsonEqual({ a: 1, b: [1, { c: null }] }, { b: [1, { c: null }], a: 1 }));
  assert.ok(!jsonEqual({ a: 1 }, { a: 1, b: 2 }));
  assert.ok(!jsonEqual([1, 2], [2, 1]));
  assert.ok(!jsonEqual({ a: [] }, { a: {} }));
});

test('R12-X1 向量：命令行（未知参数 / 缺值 / --date 格式 / R13-X1 --force）', async () => {
  const { parseCli } = await check();
  for (const v of VECTORS.cli) {
    const r = parseCli(v.argv);
    if (v.error !== undefined) assert.deepEqual(r, { error: v.error }, v.argv.join(' '));
    else assert.deepEqual(r, { opts: v.opts }, v.argv.join(' '));
  }
});

test('R13-X1 向量：主窗为 TS 时跳过（文案与 xtask 同一份），WASM 或 --force 照量', async () => {
  const { mainWindowSkip } = await check();
  assert.ok(VECTORS.mainWindow.some((v) => v.skip !== null));
  for (const v of VECTORS.mainWindow)
    assert.equal(
      mainWindowSkip(v.build, { force: v.force }),
      v.skip,
      `${v.build} force=${v.force}`,
    );
  assert.equal(mainWindowSkip('wasm'), null);
  assert.ok(mainWindowSkip('ts'));
});

test('R13-X1：主窗为 TS（回退）时体积门禁跳过且退出 0——临时目录里子进程跑真脚本、没有 hm-ui 产物', () => {
  // 脚本按自身位置定仓库根：把它与依赖的两份模块拷进临时树，配一份 TS 主窗的 tauri.conf.json 与仓库里的预算文件，
  // 不建 crates/hm-ui/dist（同 CI 新检出、build:ui 已跳过）。跳过发生在找 gzip 之前，所以不依赖本机有没有 GNU gzip
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-ui-size-switch-'));
  try {
    for (const rel of [
      'scripts/check-ui-size.mjs',
      'scripts/build-ui.mjs',
      'scripts/lib/mainWindow.mjs',
    ]) {
      fs.mkdirSync(path.dirname(path.join(tmp, rel)), { recursive: true });
      fs.copyFileSync(path.join(ROOT, rel), path.join(tmp, rel));
    }
    fs.mkdirSync(path.join(tmp, 'crates/hm-ui'), { recursive: true });
    fs.copyFileSync(
      path.join(ROOT, 'crates/hm-ui/size-budget.json'),
      path.join(tmp, 'crates/hm-ui/size-budget.json'),
    );
    const conf = JSON.parse(read('crates/hm-app/tauri.conf.json')) as {
      app: { windows: { label: string; url?: string }[] };
    };
    const writeConf = (url: string) => {
      for (const w of conf.app.windows) if (w.label === 'main') w.url = url;
      fs.mkdirSync(path.join(tmp, 'crates/hm-app'), { recursive: true });
      fs.writeFileSync(path.join(tmp, 'crates/hm-app/tauri.conf.json'), JSON.stringify(conf));
    };
    const run = (...args: string[]) =>
      spawnSync(process.execPath, [path.join(tmp, 'scripts/check-ui-size.mjs'), ...args], {
        cwd: tmp,
        encoding: 'utf8',
      });
    const skip = VECTORS.mainWindow.find((v) => v.build === 'ts' && !v.force)!.skip!;

    writeConf('renderer/index.html');
    const ts = run();
    assert.equal(ts.status, 0, `${ts.stdout}\n${ts.stderr}`);
    assert.equal(ts.stdout, `[ui-size] ${skip}\n`);
    assert.doesNotMatch(ts.stderr, /\[ui-size\]/);
    // --force 照量：没有产物 → 不通过（有 GNU gzip 时 1「产物目录不存在」，没有时 2「找不到 GNU gzip」）
    assert.notEqual(run('--force').status, 0);
    // 对照：主窗为 WASM 时同一棵树照常量，缺产物即红（回退前 CI 的 windows 作业就是这样红的）
    writeConf('index.html');
    const wasm = run();
    assert.notEqual(wasm.status, 0);
    assert.doesNotMatch(wasm.stdout, /主窗是 TS/);
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});

test('R12-X1：仓库里的预算文件合法；两包 / 量法 / 阈值口径；写回格式与提交的字节一致', async () => {
  const lib = await check();
  const { MAIN_WASM_RE, HM_UI_DIST } = await loadScript<{
    MAIN_WASM_RE: RegExp;
    HM_UI_DIST: string;
  }>('scripts/lib/mainWindow.mjs');
  assert.equal(lib.BUDGET_FILE, 'crates/hm-ui/size-budget.json');
  assert.equal(lib.DIST_DIR, HM_UI_DIST);
  assert.equal(lib.METHOD_ID, 'gnu-gzip-9n');
  assert.deepEqual(lib.GZIP_ARGS, ['-9', '-n', '-c']);
  const text = read(lib.BUDGET_FILE);
  const budget = JSON.parse(text) as {
    method: { id: string };
    warnRatio: number;
    packages: Record<string, { wasm: string; companions: { file: string }[]; max: number }>;
  };
  assert.deepEqual(lib.validateBudget(budget), []);
  assert.equal(
    lib.serializeBudget(budget as unknown as Json),
    text,
    '--update 写回的格式与提交的不同',
  );
  assert.deepEqual(Object.keys(budget.packages), ['main', 'overlay']);
  assert.equal(budget.method.id, lib.METHOD_ID);
  // 预警按余量：余量 < warnRatio × 该包 margin（棘轮把上限定在实测 + margin，按到上限的百分比预警会常驻）
  assert.equal(budget.warnRatio, 0.5, '余量不足 margin 一半才预警');
  // 两包的 wasm 正则互不误配，主窗包与 mainWindow.mjs 的主窗 wasm 口径一致
  const main = new RegExp(budget.packages.main!.wasm);
  const overlay = new RegExp(budget.packages.overlay!.wasm);
  for (const name of ['hm-ui-ada8928b823b07f5_bg.wasm', 'hm-ui-341cfd74561944d8_bg.wasm']) {
    assert.ok(main.test(name) && MAIN_WASM_RE.test(name) && !overlay.test(name), name);
  }
  assert.ok(overlay.test('hm-ui-overlay_bg.wasm') && !main.test('hm-ui-overlay_bg.wasm'));
  const companions = budget.packages.overlay!.companions.map((c) => new RegExp(c.file));
  for (const name of ['overlay.html', 'hm-ui-overlay.js'])
    assert.ok(
      companions.some((re) => re.test(name)),
      `悬浮层包缺 ${name} 断言`,
    );
  // 校验脚本读的是 build-ui 的同一份映射表（「未映射」断言与构建同源）
  assert.match(
    read('scripts/check-ui-size.mjs'),
    /import \{ remapPrefixes \} from '\.\/build-ui\.mjs';/,
  );
});

test('R12-X1：build:ui 的路径前缀映射（release 档才加、追加不覆盖、长前缀在后、Windows 语法）', async () => {
  const lib = await buildUi();
  assert.deepEqual(
    [lib.REMAP_REPO, lib.REMAP_CARGO_HOME, lib.REMAP_RUSTUP_HOME],
    ['/hm', '/cargo', '/rustup'],
  );
  const posix = lib.remapPrefixes({
    root: '/w/repo/',
    env: { HOME: '/home/u' },
    platform: 'linux',
  });
  assert.deepEqual(posix, [
    { from: '/w/repo', to: '/hm' },
    { from: '/home/u/.cargo', to: '/cargo' },
    { from: '/home/u/.rustup', to: '/rustup' },
  ]);
  assert.deepEqual(lib.remapFlags(posix.slice(0, 1)), ['--remap-path-prefix=/w/repo=/hm']);
  // 显式 CARGO_HOME 在仓库里：更长的放后面（rustc 取最后一条匹配的映射）；与仓库根相同的只映射一次
  assert.deepEqual(
    lib.remapPrefixes({
      root: '/w/repo',
      env: { CARGO_HOME: '/w/repo/.cargo-home', RUSTUP_HOME: '/w/repo' },
      platform: 'linux',
    }),
    [
      { from: '/w/repo', to: '/hm' },
      { from: '/w/repo/.cargo-home', to: '/cargo' },
    ],
  );
  // 取不到家目录：只映射仓库根
  assert.deepEqual(lib.remapPrefixes({ root: '/w/repo', env: {}, platform: 'linux' }), [
    { from: '/w/repo', to: '/hm' },
  ]);
  // Windows：家目录取 USERPROFILE（cargo / rustup 同口径），不看 HOME
  assert.deepEqual(
    lib.remapPrefixes({
      root: 'D:\\a\\HearthMate\\HearthMate\\',
      env: { USERPROFILE: 'C:\\Users\\runneradmin', HOME: '/c/Users/runneradmin' },
      platform: 'win32',
    }),
    [
      { from: 'D:\\a\\HearthMate\\HearthMate', to: '/hm' },
      { from: 'C:\\Users\\runneradmin\\.cargo', to: '/cargo' },
      { from: 'C:\\Users\\runneradmin\\.rustup', to: '/rustup' },
    ],
  );

  // 追加而不是覆盖：CARGO_ENCODED_RUSTFLAGS 优先（空串 = 无参数），否则 RUSTFLAGS 按空格切；RUSTFLAGS 不再下传
  const US = '\x1f';
  assert.deepEqual(lib.withRustflags({}, ['x']), { CARGO_ENCODED_RUSTFLAGS: 'x' });
  assert.deepEqual(lib.withRustflags({ RUSTFLAGS: ' -C  opt-level=z ', A: '1' }, ['x']), {
    A: '1',
    CARGO_ENCODED_RUSTFLAGS: ['-C', 'opt-level=z', 'x'].join(US),
  });
  assert.deepEqual(
    lib.withRustflags({ CARGO_ENCODED_RUSTFLAGS: `--cfg${US}a b`, RUSTFLAGS: '-C x' }, ['y']),
    { CARGO_ENCODED_RUSTFLAGS: ['--cfg', 'a b', 'y'].join(US) },
  );
  assert.deepEqual(lib.withRustflags({ CARGO_ENCODED_RUSTFLAGS: '' }, ['y']), {
    CARGO_ENCODED_RUSTFLAGS: 'y',
  });

  // trunkEnv：release 档带映射，--dev 原样；HM_UI_TARGET_DIR 照旧
  const env = { HOME: '/home/u', RUSTFLAGS: '-C debuginfo=0', HM_UI_TARGET_DIR: '/data/t' };
  const release = lib.trunkEnv(env, { root: '/w/repo', platform: 'linux' });
  assert.equal(release.CARGO_TARGET_DIR, '/data/t');
  assert.equal(release.RUSTFLAGS, undefined);
  assert.deepEqual(release.CARGO_ENCODED_RUSTFLAGS?.split(US), [
    '-C',
    'debuginfo=0',
    '--remap-path-prefix=/w/repo=/hm',
    '--remap-path-prefix=/home/u/.cargo=/cargo',
    '--remap-path-prefix=/home/u/.rustup=/rustup',
  ]);
  const dev = lib.trunkEnv(env, { dev: true, root: '/w/repo', platform: 'linux' });
  assert.equal(dev.CARGO_ENCODED_RUSTFLAGS, undefined, '--dev 不加映射');
  assert.equal(dev.RUSTFLAGS, '-C debuginfo=0');
  assert.equal(dev.CARGO_TARGET_DIR, '/data/t');
});

test('R12-X1：映射经环境变量传，cargo 配置文件里不能有 rustflags（否则会被静默盖掉）', () => {
  const uncommented = read('.cargo/config.toml')
    .split('\n')
    .filter((line) => !/^\s*#/.test(line))
    .join('\n');
  assert.doesNotMatch(
    uncommented,
    /rustflags/i,
    '.cargo/config.toml 写了 rustflags：build-ui 的映射会把它盖掉',
  );
  assert.equal(fs.existsSync(path.join(ROOT, 'crates/hm-ui/.cargo')), false);
});

test('R12-X1：measure.mjs 不再自带 600 KB 合包预算，体积门禁指向 check-ui-size', () => {
  const src = read('crates/hm-ui/tools/measure.mjs');
  assert.doesNotMatch(src, /600 \* 1024|WASM_GZ_BUDGET|withinBudget/);
  assert.match(src, /scripts\/check-ui-size\.mjs/);
  assert.match(src, /size-budget\.json/);
});
