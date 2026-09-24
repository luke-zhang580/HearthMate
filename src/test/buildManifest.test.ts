import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import { pathToFileURL } from 'node:url';
import { spawnSync } from 'node:child_process';

/** 编译产物在 .test-dist/test 下，回溯两层到仓库根 */
const REPO_ROOT = path.join(__dirname, '..', '..');
const scriptUrl = (rel: string) => pathToFileURL(path.join(REPO_ROOT, 'scripts', rel)).href;

interface BuildTreeLib {
  BUILD_TREES: { src: string; out: string; esm: boolean; exclude?: (rel: string) => boolean }[];
  expectedProducts(tree: { exclude?: (rel: string) => boolean }, sources: string[]): string[];
  importSpecifiers(source: string): string[];
  resolveRelativeImport(
    fromDir: string,
    spec: string,
    exists: (p: string) => boolean,
    opts?: {
      esm?: boolean;
      pathApi?: { join: (...args: string[]) => string; normalize: (p: string) => string };
    },
  ): string | null;
}
interface RunTestsLib {
  TEST_ROOT: string;
  MEASURED: { files: number; tests: number; at: string };
  FLOOR_RATIO: number;
  STALE_RATIO: number;
  MIN_TEST_FILES: number;
  MIN_TESTS: number;
  TEST_TIMEOUT_MS: number;
  COVERAGE_LCOV: string;
  nodeTestArgs(
    files: string[],
    opts: { tapPath: string; timeoutMs?: number; lcovPath?: string },
  ): string[];
  collectTestFiles(root: string): string[];
  countSourceTestFiles(root: string): number;
  parseTapCounts(tap: string): { tests: number | null; pass: number | null; fail: number | null };
  guardViolations(input: {
    fileCount: number;
    sourceFileCount?: number;
    counts?: { tests: number | null; fail: number | null };
  }): string[];
}
interface UnusedExportsLib {
  groupByFile(report: {
    zero: { file: string; name: string }[];
    testOnly: { file: string; name: string; tests: string[] }[];
  }): { file: string; zero: string[]; testOnly: string[]; total: number }[];
  renderText(
    report: {
      zero: { file: string; name: string }[];
      testOnly: { file: string; name: string; tests: string[] }[];
      totalExports: number;
    },
    opts?: { byFile?: boolean },
  ): string;
}
interface TestDistLib {
  TEST_DIST_TREES: { out: string; src: string }[];
  productSourcePath(rel: string): string | null;
  stalePaths(products: string[], sourceExists: (srcRel: string) => boolean): string[];
}

const loadBuildTree = () => import(scriptUrl('lib/buildTree.mjs')) as Promise<BuildTreeLib>;
const loadTestDist = () => import(scriptUrl('lib/testDist.mjs')) as Promise<TestDistLib>;
const loadRunTests = () => import(scriptUrl('run-tests.mjs')) as Promise<RunTestsLib>;
const loadUnusedExports = () =>
  import(scriptUrl('unused-exports.mjs')) as Promise<UnusedExportsLib>;

const readPkg = () =>
  JSON.parse(fs.readFileSync(path.join(REPO_ROOT, 'package.json'), 'utf8')) as {
    scripts: Record<string, string>;
  };

/* ---------------- E-10：unused-exports 的按文件分组（WP-H2 的输入） ---------------- */

test('E-10：unused-exports 可被 import（加载不触发分析），按文件分组按条数降序', async () => {
  // 模块加载本身若跑分析并 console.log，会把 TAP 流冲掉——所以 CLI 必须有直接执行守卫
  const lib = await loadUnusedExports();
  const report = {
    zero: [
      { file: 'src/a.ts', name: 'x' },
      { file: 'src/a.ts', name: 'y' },
      { file: 'src/b.ts', name: 'z' },
    ],
    testOnly: [
      { file: 'src/b.ts', name: 'w', tests: ['src/test/t.test.ts'] },
      { file: 'src/c.ts', name: 'q', tests: ['src/test/t.test.ts'] },
    ],
    totalExports: 10,
  };
  const groups = lib.groupByFile(report);
  assert.deepEqual(
    groups.map((g) => [g.file, g.total]),
    [
      ['src/a.ts', 2],
      ['src/b.ts', 2],
      ['src/c.ts', 1],
    ],
    '按条数降序、同条数按路径升序（输出要稳定可 diff）',
  );
  assert.deepEqual(groups[1], {
    file: 'src/b.ts',
    zero: ['z'],
    testOnly: ['w'],
    total: 2,
  });
  // 两类合计不得丢条目
  assert.equal(
    groups.reduce((n, g) => n + g.total, 0),
    report.zero.length + report.testOnly.length,
  );

  const byCategory = lib.renderText(report);
  assert.match(byCategory, /零 import 的导出：3/);
  assert.match(byCategory, /只被测试 import 的导出：2/);
  const byFile = lib.renderText(report, { byFile: true });
  assert.match(byFile, /src\/a\.ts {2}\[2\]/);
  assert.match(byFile, /仅测试 import：w/);
  assert.match(byFile, /有死导出的文件：3/);
});

/* ---------------- E-03：源码树 ↔ 产物树 ---------------- */

test('E-03：两棵构建树覆盖全部 tsconfig 输出，.d.ts 不产 .js', async () => {
  const lib = await loadBuildTree();
  // out 顺序 + 模块格式（esm 决定可解析性用哪套规则，见下一条用例）。
  // 2026-09-22 归档 Electron 主进程后 dist/main（CJS）那棵树整个消失，只剩两棵 ESM 树。
  assert.deepEqual(
    lib.BUILD_TREES.map((t) => [t.out, t.esm]),
    [
      ['dist/shared', true],
      ['dist/renderer/js', true],
    ],
  );
  // .d.ts 是纯声明，tsc 不会为它产出 .js —— 两棵树口径一致，且与 tsconfig.dts.json
  //（include: src/**/*.d.ts，即 src 下任意位置都可以放）不冲突
  const shared = lib.BUILD_TREES[0]!;
  assert.deepEqual(lib.expectedProducts(shared, ['format.ts', 'env.d.ts', 'notes.md']), [
    'format.js',
  ]);
  // shared 的 exclude 跳过 generated/（ts-rs 契约导出物，未入版本库）
  assert.deepEqual(lib.expectedProducts(shared, ['generated/AppState.ts', 'types.ts']), [
    'types.js',
  ]);
  const renderer = lib.BUILD_TREES[1]!;
  assert.deepEqual(lib.expectedProducts(renderer, ['app.ts', 'types.d.ts']), ['app.js']);
});

test('E-03：相对 import 抽取覆盖 CJS require / ESM from / 动态 import()；CJS 树兜底、ESM 树不兜底', async () => {
  const lib = await loadBuildTree();
  const src = [
    `const a = require("./tracker");`,
    `const b = require('../shared/format.js');`,
    `import { x } from './hs/powerLog.js';`,
    `import './side-effect.js';`,
    `const c = await import('./lazy');`,
    `const notImport = path.join(__dirname, './bgSimPro.worker.js');`,
    `const external = require('electron');`,
  ].join('\n');
  assert.deepEqual(lib.importSpecifiers(src), [
    './tracker',
    '../shared/format.js',
    './hs/powerLog.js',
    './side-effect.js',
    './lazy',
  ]);
  const files = new Set(
    [
      path.normalize(path.join('/d', 'tracker.js')),
      path.normalize(path.join('/d', 'lazy', 'index.js')),
      path.normalize(path.join('/shared', 'format.js')),
    ].map((p) => path.normalize(p)),
  );
  const exists = (p: string) => files.has(path.normalize(p));
  // CJS 树（dist/main）：Node 的 CommonJS 解析，允许 .js / 目录 index.js 兜底
  assert.equal(
    lib.resolveRelativeImport('/d', './tracker', exists),
    path.normalize(path.join('/d', 'tracker.js')),
  );
  assert.equal(
    lib.resolveRelativeImport('/d', './lazy', exists),
    path.normalize(path.join('/d', 'lazy', 'index.js')),
  );
  assert.equal(
    lib.resolveRelativeImport('/d', '../shared/format.js', exists),
    path.normalize(path.join('/shared', 'format.js')),
  );
  assert.equal(lib.resolveRelativeImport('/d', './missing', exists), null);
  // ESM 树（dist/shared、dist/renderer/js）：没有扩展名补全、没有目录 index，
  // 无扩展名说明符在渲染进程 / 浏览器里必然 404，必须判不可解析。
  // 触发路径：renderer 的 moduleResolution=Bundler 允许源码写 `from './shared/dom'`，
  // tsc 零报错且原样输出说明符——只有这条门禁能拦住。
  assert.equal(lib.resolveRelativeImport('/d', './tracker', exists, { esm: true }), null);
  assert.equal(lib.resolveRelativeImport('/d', './lazy', exists, { esm: true }), null);
  assert.equal(
    lib.resolveRelativeImport('/d', './tracker.js', exists, { esm: true }),
    path.normalize(path.join('/d', 'tracker.js')),
  );
  assert.equal(
    lib.resolveRelativeImport('/d', '../shared/format.js', exists, { esm: true }),
    path.normalize(path.join('/shared', 'format.js')),
  );
});

test('E-03：resolveRelativeImport 分别按 path.posix / path.win32 归一', async () => {
  const lib = await loadBuildTree();
  const posixFiles = new Set(['/d/tracker.js', '/d/lazy/index.js', '/shared/format.js']);
  const posixExists = (p: string) => posixFiles.has(p);
  assert.equal(
    lib.resolveRelativeImport('/d', './tracker', posixExists, { pathApi: path.posix }),
    '/d/tracker.js',
  );
  assert.equal(
    lib.resolveRelativeImport('/d', './lazy', posixExists, { pathApi: path.posix }),
    '/d/lazy/index.js',
  );
  assert.equal(
    lib.resolveRelativeImport('/d', '../shared/format.js', posixExists, { pathApi: path.posix }),
    '/shared/format.js',
  );

  const winFiles = new Set(['\\d\\tracker.js', '\\d\\lazy\\index.js', '\\shared\\format.js']);
  const winExists = (p: string) => winFiles.has(p);
  assert.equal(
    lib.resolveRelativeImport('\\d', './tracker', winExists, { pathApi: path.win32 }),
    '\\d\\tracker.js',
  );
  assert.equal(
    lib.resolveRelativeImport('\\d', './lazy', winExists, { pathApi: path.win32 }),
    '\\d\\lazy\\index.js',
  );
  assert.equal(
    lib.resolveRelativeImport('\\d', '../shared/format.js', winExists, { pathApi: path.win32 }),
    '\\shared\\format.js',
  );
});

/* ---------------- E-04：.test-dist 增量清理同时覆盖 shared 与 renderer ---------------- */

test('E-04：prune 覆盖 test / shared / renderer 三棵树；产物 → 源码映射跳过 tsbuildinfo 与 ESM 标记', async () => {
  const lib = await loadTestDist();
  assert.deepEqual(
    lib.TEST_DIST_TREES.map((t) => [t.out, t.src]),
    [
      ['.test-dist/test', 'src/test'],
      ['.test-dist/shared', 'src/shared'],
      ['.test-dist/renderer/js', 'src/renderer/src'],
    ],
  );
  assert.equal(lib.productSourcePath('hs/powerLog.js'), 'hs/powerLog.ts');
  assert.equal(lib.productSourcePath('hs/powerLog.js.map'), 'hs/powerLog.ts');
  assert.equal(lib.productSourcePath('format.d.ts'), 'format.ts');
  assert.equal(lib.productSourcePath('.tsbuildinfo'), null);
  assert.equal(lib.productSourcePath('package.json'), null);
  const stale = lib.stalePaths(
    ['format.js', 'format.d.ts', 'gone.js', 'gone.d.ts', '.tsbuildinfo', 'package.json'],
    (src) => src === 'format.ts',
  );
  assert.deepEqual(stale, ['gone.js', 'gone.d.ts']);
});

test('E-04：prune 脚本真删 .test-dist/shared 的陈旧产物（临时目录端到端）', async () => {
  const lib = await loadTestDist();
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-testdist-'));
  try {
    const out = path.join(tmp, '.test-dist', 'shared');
    const src = path.join(tmp, 'src', 'shared');
    fs.mkdirSync(out, { recursive: true });
    fs.mkdirSync(src, { recursive: true });
    fs.writeFileSync(path.join(src, 'keep.ts'), 'export {};');
    for (const f of [
      'keep.js',
      'keep.d.ts',
      'stale.js',
      'stale.d.ts',
      '.tsbuildinfo',
      'package.json',
    ]) {
      fs.writeFileSync(path.join(out, f), '');
    }
    const products = fs.readdirSync(out);
    const stale = lib.stalePaths(products, (rel) => fs.existsSync(path.join(src, rel)));
    for (const rel of stale) fs.rmSync(path.join(out, rel));
    assert.deepEqual(fs.readdirSync(out).sort(), [
      '.tsbuildinfo',
      'keep.d.ts',
      'keep.js',
      'package.json',
    ]);
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});

/* ---------------- E-05 / E-12：npm 脚本口径 ---------------- */

test('E-05：npm test 只写 .test-dist（渲染层产物落 .test-dist/renderer/js，声明只取 .test-dist/shared）', () => {
  const pkg = readPkg();
  assert.doesNotMatch(pkg.scripts['build:test']!, /(^|\s)dist\/shared|tsconfig\.shared\.json\b/);
  assert.match(pkg.scripts['build:test']!, /tsconfig\.renderer\.test\.json/);
  const rendererTest = JSON.parse(
    fs.readFileSync(path.join(REPO_ROOT, 'tsconfig.renderer.test.json'), 'utf8'),
  ) as { compilerOptions: { noEmit?: boolean; outDir?: string }; references: { path: string }[] };
  // 渲染层 DOM 用例 import 的就是这棵树；改回 noEmit 会让它们全部找不到产物
  assert.notEqual(rendererTest.compilerOptions.noEmit, true);
  assert.equal(rendererTest.compilerOptions.outDir, '.test-dist/renderer/js');
  assert.deepEqual(
    rendererTest.references.map((r) => r.path),
    ['./tsconfig.shared.test.json'],
  );
  // Node 只认最近一层 package.json 的 "type"，缺了这一步产物会被当 CJS 解析
  assert.match(
    pkg.scripts['build:test']!,
    /node scripts\/write-esm-marker\.mjs \.test-dist\/renderer\/js/,
  );
  // 独立检查生产渲染层工程：先出 shared 声明再 --noEmit。C3-21：声明走测试树
  // （.test-dist/shared），「类型检查」不得往生产 dist/ 里写东西（原先会写 dist/shared）
  assert.match(
    pkg.scripts['typecheck:renderer']!,
    /tsconfig\.shared\.test\.json.*tsconfig\.renderer\.test\.json --noEmit/,
  );
  assert.doesNotMatch(pkg.scripts['typecheck:renderer']!, /tsconfig\.shared\.json\b|\bdist\//);
});

test('C3-21：npm run build 末尾自带 stage:tauri，hm-app 不会内嵌过期前端', () => {
  const pkg = readPkg();
  // verify 在前、stage 在后：装配只接受已通过自检的产物
  assert.match(
    pkg.scripts.build!,
    /verify-production-build\.mjs && node scripts\/stage-tauri-frontend\.mjs$/,
  );
  // build.rs 在源树比 dist/tauri 新时告警（手工 tsc / 只跑了一半的构建）
  const buildRs = fs.readFileSync(path.join(REPO_ROOT, 'crates/hm-app/build.rs'), 'utf8');
  assert.match(buildRs, /rerun-if-changed=\.\.\/\.\.\/dist\/renderer/);
  assert.match(buildRs, /fn warn_if_stage_is_stale/);
  // 原型装配脚本有正式入口，产物不入版本库（依赖产品 CSS，入库即必然过期）
  assert.equal(pkg.scripts['build:prototype'], 'node scripts/build-prototype.mjs');
});

test('E-13：npm test 走用例数下限守卫，零匹配 / 零用例必须失败（旧写法在这里退出 0）', async () => {
  const pkg = readPkg();
  assert.match(pkg.scripts.test!, /node scripts\/run-tests\.mjs/);
  assert.doesNotMatch(pkg.scripts.test!, /node --test/, 'node --test 必须经守卫调用，不能裸跑');
  const guard = await loadRunTests();
  // 收集不到文件（tsconfig.main.test.json 被改坏 / test 目录改名 / 产物被外部删）
  assert.notEqual(guard.guardViolations({ fileCount: 0 }).length, 0);
  assert.notEqual(guard.guardViolations({ fileCount: guard.MIN_TEST_FILES - 1 }).length, 0);
  assert.deepEqual(guard.guardViolations({ fileCount: guard.MIN_TEST_FILES }), []);
  // 文件在、但里面一个用例都没跑
  const files = guard.MIN_TEST_FILES;
  assert.notEqual(
    guard.guardViolations({ fileCount: files, counts: { tests: 0, fail: 0 } }).length,
    0,
  );
  // reporter 汇总解析不出来也算失败（不能因为解析失败就默认放行）
  assert.notEqual(
    guard.guardViolations({ fileCount: files, counts: { tests: null, fail: null } }).length,
    0,
  );
  assert.deepEqual(
    guard.guardViolations({ fileCount: files, counts: { tests: guard.MIN_TESTS, fail: 0 } }),
    [],
  );
  // tap 汇总只认顶层（不缩进）的行，子测试的缩进同名行不得误命中
  assert.deepEqual(guard.parseTapCounts('    # tests 3\n# tests 1394\n# pass 1394\n# fail 0\n'), {
    tests: 1394,
    pass: 1394,
    fail: 0,
  });
  // 守卫在真实仓库里确实能收集到这批测试（路径 / 后缀口径没写错）
  assert.ok(
    guard.collectTestFiles(path.join(REPO_ROOT, guard.TEST_ROOT)).length >= guard.MIN_TEST_FILES,
  );
});

test('IR2-B-11：用例数下限跟着实测走——下限 ≥ 实测 × 0.95、删 10% 用例 / 文件即红、下限落后实测 10% 以上本身即红、产物少于源文件即红', async () => {
  const guard = await loadRunTests();
  const { files, tests } = guard.MEASURED;
  assert.equal(guard.FLOOR_RATIO, 0.95);
  assert.equal(guard.STALE_RATIO, 0.9);
  // 旧常量 80 / 550 对实测 111 / 813 只有 73% / 69%
  assert.ok(
    guard.MIN_TEST_FILES >= Math.floor(files * 0.95),
    `MIN_TEST_FILES=${guard.MIN_TEST_FILES}`,
  );
  assert.ok(guard.MIN_TESTS >= Math.floor(tests * 0.95), `MIN_TESTS=${guard.MIN_TESTS}`);
  assert.ok(guard.MIN_TEST_FILES <= files && guard.MIN_TESTS <= tests, '下限不得高于实测');
  // 删 10% 的文件 / 用例即红
  assert.notEqual(guard.guardViolations({ fileCount: Math.floor(files * 0.9) }).length, 0);
  assert.notEqual(
    guard.guardViolations({ fileCount: files, counts: { tests: Math.floor(tests * 0.9), fail: 0 } })
      .length,
    0,
  );
  // 实测本身放行
  assert.deepEqual(
    guard.guardViolations({ fileCount: files, sourceFileCount: files, counts: { tests, fail: 0 } }),
    [],
  );
  // 源文件没编译出产物：只少一个也红（与常量无关）
  assert.match(
    guard.guardViolations({ fileCount: files - 1, sourceFileCount: files }).join('\n'),
    /少于 src\/test/,
  );
  // 用例涨过 1/0.9 倍而常量没跟：门禁自己报出该调到多少
  const grown = Math.ceil(guard.MIN_TESTS / 0.9) + 1;
  assert.match(
    guard.guardViolations({ fileCount: files, counts: { tests: grown, fail: 0 } }).join('\n'),
    new RegExp(`用例数下限过时[\\s\\S]*MIN_TESTS 调到 ${Math.floor(grown * 0.95)}`),
  );
  assert.match(
    guard.guardViolations({ fileCount: 200, sourceFileCount: 200 }).join('\n'),
    /文件数下限过时/,
  );
  // 当前仓库：源文件数对得上下限（新加测试文件超过 1/0.9 倍而常量没跟时，这里先红）
  const src = guard.countSourceTestFiles(path.join(REPO_ROOT, 'src', 'test'));
  assert.ok(src >= guard.MIN_TEST_FILES, `src/test 只有 ${src} 个测试文件`);
  assert.deepEqual(
    guard
      .guardViolations({ fileCount: src, sourceFileCount: src })
      .filter((p) => p.includes('过时')),
    [],
  );
});

test('Q4：run-tests.mjs 给 node --test 传 --test-timeout，挂死的用例会超时变红', async (t) => {
  const guard = await loadRunTests();
  const args = guard.nodeTestArgs(['a.test.js'], { tapPath: '/tmp/run.tap' });
  assert.equal(guard.TEST_TIMEOUT_MS, 30_000);
  assert.ok(
    args.includes(`--test-timeout=${guard.TEST_TIMEOUT_MS}`),
    `node --test 参数里没有 --test-timeout：${args.join(' ')}`,
  );
  // 参数顺序无所谓，但文件必须在 flag 之后，否则 node 会把它们当 flag 的值
  assert.equal(args.at(-1), 'a.test.js');

  // 参数级断言证明不了「传了就会红」，所以真的跑一个永不 resolve 的用例：
  // 带 --test-timeout=300 必须自己失败退出；不带时只能靠外部 kill（证明这个 flag 是承重的）。
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-timeout-'));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  const hung = path.join(dir, 'hung.test.js');
  fs.writeFileSync(
    hung,
    "const test = require('node:test');\ntest('永不 resolve', () => new Promise(() => {}));\n",
    'utf8',
  );
  // node --test 会给测试文件子进程注入 NODE_TEST_CONTEXT=child-v8；它一路继承下去会让嵌套的
  // node --test 以为自己是被托管的子进程，立刻退出 0 而不跑任何用例（本用例第一版就这样假绿）。
  const env = { ...process.env };
  delete env.NODE_TEST_CONTEXT;
  const withTimeout = spawnSync(
    process.execPath,
    guard.nodeTestArgs([hung], { tapPath: path.join(dir, 'run.tap'), timeoutMs: 300 }),
    { encoding: 'utf8', timeout: 60_000, env },
  );
  assert.equal(withTimeout.error, undefined, '带 --test-timeout 时不该靠外部 kill 才结束');
  assert.notEqual(withTimeout.status, 0, '挂死的用例必须让 node --test 退出码非 0');
  assert.match(String(withTimeout.stdout), /test timed out after 300ms/);

  const withoutTimeout = spawnSync(process.execPath, ['--test', hung], {
    encoding: 'utf8',
    timeout: 1_500,
    env,
  });
  assert.equal(
    (withoutTimeout.error as NodeJS.ErrnoException | undefined)?.code,
    'ETIMEDOUT',
    '不带 --test-timeout 时 node --test 的默认超时是 Infinity，应当一直挂着直到被外部杀掉',
  );
});

test('Q3：npm test -- --coverage 产出 lcov，CI 按同一路径收 artifact（不设阈值）', async () => {
  const guard = await loadRunTests();
  const plain = guard.nodeTestArgs(['a.test.js'], { tapPath: '/tmp/run.tap' });
  // 默认不开：本地跑测试不该平白吃覆盖率的开销
  assert.equal(plain.includes('--experimental-test-coverage'), false);
  const withCov = guard.nodeTestArgs(['a.test.js'], {
    tapPath: '/tmp/run.tap',
    lcovPath: '/tmp/lcov.info',
  });
  assert.ok(withCov.includes('--experimental-test-coverage'));
  assert.ok(withCov.includes('--test-reporter=lcov'));
  assert.ok(withCov.includes('--test-reporter-destination=/tmp/lcov.info'));
  // spec / tap 两个既有 reporter 不能被覆盖率挤掉（人读的输出与用例数守卫都靠它们）
  assert.ok(withCov.includes('--test-reporter=spec') && withCov.includes('--test-reporter=tap'));
  const ci = fs.readFileSync(path.join(REPO_ROOT, '.github', 'workflows', 'ci.yml'), 'utf8');
  assert.match(ci, /npm test -- --coverage/);
  assert.ok(
    ci.includes(`path: ${guard.COVERAGE_LCOV}`),
    `ci.yml 收的 artifact 路径与 run-tests.mjs 的 ${guard.COVERAGE_LCOV} 不一致`,
  );
  // 不设阈值：CI 里不得出现覆盖率判绿的开关
  assert.doesNotMatch(ci, /--test-coverage-(lines|branches|functions)/);
  // 产物目录必须被 git 忽略，否则每次跑带覆盖率的测试都会脏工作区
  assert.match(fs.readFileSync(path.join(REPO_ROOT, '.gitignore'), 'utf8'), /^coverage\/$/m);
});

test('E-12：typecheck:dts 独立存在；Electron 时代的脚本与配置一个不剩', () => {
  const pkg = readPkg();
  assert.equal(pkg.scripts['typecheck:dts'], 'tsc -p tsconfig.dts.json');
  // 2026-09-22：TS 主进程归档到 archive/electron-ts。下面这些脚本 / 配置一旦复活，
  // 说明有人把 Electron 那条线又接了回来——那要走一次明确的决策，而不是悄悄加回 package.json。
  for (const name of [
    'start',
    'smoke',
    'dist',
    'test:e2e',
    'replay',
    'dump-golden',
    'fetch-related',
    'refresh-archetypes',
    'extract-firestone',
  ]) {
    assert.equal(pkg.scripts[name], undefined, `package.json 不该再有 ${name} 脚本`);
  }
  for (const rel of [
    'src/main',
    'tsconfig.main.json',
    'tsconfig.main.prod.json',
    'tsconfig.main.test.json',
    'scripts/start-electron.mjs',
    'scripts/e2e-electron.mjs',
    'scripts/sidecar-dev.mjs',
    'scripts/build-sidecar.ps1',
    'scripts/lib/packageFiles.mjs',
  ]) {
    assert.equal(fs.existsSync(path.join(REPO_ROOT, rel)), false, `${rel} 不该再存在`);
  }
  // HmReader（crates/hm-memory 的 bin）保留给外部工具，跨平台构建脚本必须还在；PowerShell 备选入口已删
  assert.ok(fs.existsSync(path.join(REPO_ROOT, 'scripts', 'build-sidecar.mjs')));
  assert.match(pkg.scripts['build:sidecar']!, /scripts\/build-sidecar\.mjs/);
});
