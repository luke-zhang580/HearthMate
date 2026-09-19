import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import { pathToFileURL } from 'node:url';
import { spawnSync } from 'node:child_process';
import { createRequire } from 'node:module';

/** 编译产物在 .test-dist/main/test 下，回溯三层到仓库根 */
const REPO_ROOT = path.join(__dirname, '..', '..', '..');
const scriptUrl = (rel: string) => pathToFileURL(path.join(REPO_ROOT, 'scripts', rel)).href;

interface PackageFilesLib {
  verifyPackageFiles(build: { files: string[]; directories?: Record<string, string> }): string[];
  createAppFilter(files: string[]): (file: string, stat: { isDirectory(): boolean }) => boolean;
  packageIncludes(filter: unknown, rel: string): boolean;
  PACKAGE_FILE_EXPECTATIONS: { appIncluded: string[]; appExcluded: string[] };
  verifyPackageLayout(build: unknown, scripts?: Record<string, string>): string[];
  createExtraResourceFilter(fromDir: string, patterns: string[]): (rel: string) => boolean;
  SIDECAR_LAYOUT: {
    resourcesDir: string;
    buildDir: string;
    mustShip: string[];
    mustNotShip: string[];
  };
}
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
  MIN_TEST_FILES: number;
  MIN_TESTS: number;
  TEST_TIMEOUT_MS: number;
  COVERAGE_LCOV: string;
  nodeTestArgs(
    files: string[],
    opts: { tapPath: string; timeoutMs?: number; lcovPath?: string },
  ): string[];
  collectTestFiles(root: string): string[];
  parseTapCounts(tap: string): { tests: number | null; pass: number | null; fail: number | null };
  guardViolations(input: {
    fileCount: number;
    counts?: { tests: number | null; fail: number | null };
  }): string[];
}
interface GlobFilterLib {
  EXCLUDED_EXTS: string;
  EXCLUDED_NAMES: string;
  expandBraces(pattern: string): string[];
  hasMagic(pattern: string): boolean;
  FileMatcher: new (
    from: string,
    patterns?: string[],
  ) => {
    patterns: string[];
    isEmpty(): boolean;
    containsOnlyIgnore(): boolean;
    addPattern(p: string): void;
    prependPattern(p: string): void;
    createFilter(): (file: string, stat: { isDirectory(): boolean }) => boolean;
  };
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

const loadPackageFiles = () =>
  import(scriptUrl('lib/packageFiles.mjs')) as Promise<PackageFilesLib>;
const loadBuildTree = () => import(scriptUrl('lib/buildTree.mjs')) as Promise<BuildTreeLib>;
const loadTestDist = () => import(scriptUrl('lib/testDist.mjs')) as Promise<TestDistLib>;
const loadRunTests = () => import(scriptUrl('run-tests.mjs')) as Promise<RunTestsLib>;
const loadGlobFilter = () => import(scriptUrl('lib/globFilter.mjs')) as Promise<GlobFilterLib>;
const loadUnusedExports = () =>
  import(scriptUrl('unused-exports.mjs')) as Promise<UnusedExportsLib>;

const readPkg = () =>
  JSON.parse(fs.readFileSync(path.join(REPO_ROOT, 'package.json'), 'utf8')) as {
    build: { files: string[]; directories?: Record<string, string> };
    scripts: Record<string, string>;
  };

/** package.json build 里 files 之外的打包布局字段（E-14 用） */
interface BuildLayout {
  directories: { output?: string };
  asar?: boolean;
  asarUnpack?: string[];
  extraResources: { from: string; to: string; filter: string[] }[];
  win: { target: string[] };
  nsis: { oneClick: boolean; allowToChangeInstallationDirectory: boolean };
}
/** 每次返回一份独立深拷贝，改坏用例之间互不影响 */
const readBuildLayout = (): BuildLayout =>
  JSON.parse(JSON.stringify(readPkg().build)) as BuildLayout;

/* ---------------- E-02：electron-builder files 过滤 ---------------- */

test('E-02：当前 package.json 的 build.files 通过打包面断言（草稿 / 工具 / 测试 / .map 不入包）', async () => {
  const lib = await loadPackageFiles();
  assert.deepEqual(lib.verifyPackageFiles(readPkg().build), []);
});

test('E-02：基线 cce267f 的排序（"!" 在正向模式之前）会被断言抓住——draft / tools / .map 漏进包', async () => {
  const lib = await loadPackageFiles();
  const baseline = [
    'dist/**/*',
    '!dist/main/test{,/**/*}',
    '!data/archetypes.draft.json',
    '!**/*.map',
    '!node_modules/**/*.ts',
    'locales/**/*',
    'data/**/*',
    'package.json',
  ];
  const violations = lib.verifyPackageFiles({ files: baseline });
  const joined = violations.join('\n');
  assert.match(joined, /data\/archetypes\.draft\.json/);
  assert.match(joined, /dist\/main\/tools\/replay\.js/);
  assert.match(joined, /locales\/zh-CN\.json\.map/);
  assert.match(joined, /"!" 模式必须全部排在正向模式之后/);
});

test('E-02：缺少 !**/*.map 时 dist 与 node_modules 的 .map 都会被打进包（该模式不是空规则）', async () => {
  const lib = await loadPackageFiles();
  const files = readPkg().build.files.filter((p) => p !== '!**/*.map');
  const joined = lib.verifyPackageFiles({ files }).join('\n');
  assert.match(joined, /dist\/main\/main\.js\.map/);
  assert.match(joined, /node_modules\/rxjs\/dist\/cjs\/index\.js\.map/);
});

test('E-02：缺少 !dist/main/tools 时开发工具会入包；electron-builder 默认排除 .d.ts / lockfile', async () => {
  const lib = await loadPackageFiles();
  const files = readPkg().build.files.filter((p) => !p.startsWith('!dist/main/tools'));
  const joined = lib.verifyPackageFiles({ files }).join('\n');
  assert.match(joined, /dist\/main\/tools\/fetchRelated\.js/);
  const filter = lib.createAppFilter(readPkg().build.files);
  assert.equal(lib.packageIncludes(filter, 'dist/shared/types.d.ts'), false);
  assert.equal(lib.packageIncludes(filter, 'package-lock.json'), false);
  assert.equal(lib.packageIncludes(filter, 'dist/main/main.js'), true);
});

/* ---------------- E-14：files 之外的打包布局（asar / extraResources / win） ---------------- */

test('E-14：当前 package.json 的打包布局通过断言（asar / 输出目录 / 侧车 extraResources / win 目标）', async () => {
  const lib = await loadPackageFiles();
  const pkg = readPkg();
  assert.deepEqual(lib.verifyPackageLayout(pkg.build, pkg.scripts), []);
  // 侧车目录名是三处共同的硬契约：build-sidecar.mjs 的输出、extraResources.to、
  // 以及 memoryReader 的 path.join(process.resourcesPath, 'sidecar')
  assert.equal(lib.SIDECAR_LAYOUT.resourcesDir, 'sidecar');
  assert.equal(lib.SIDECAR_LAYOUT.buildDir, 'build/sidecar-dist');
  assert.match(pkg.scripts['build:sidecar']!, /build[\\/]sidecar-dist/);
});

test('E-14：侧车 filter 只放行不可变产物与 manifest（源码 / pdb / 旧命名 / 临时文件挡在包外）', async () => {
  const lib = await loadPackageFiles();
  const entry = readBuildLayout().extraResources[0]!;
  const matches = lib.createExtraResourceFilter(entry.from, entry.filter);
  assert.equal(matches('HmReader.0123456789abcdef.exe'), true);
  assert.equal(matches('current.json'), true);
  // 崩溃残留的 .HmReader.<pid>.<guid>.tmp.exe 与旧命名 HmReader.exe 都不匹配 HmReader.*.exe
  assert.equal(matches('HmReader.exe'), false);
  assert.equal(matches('.HmReader.4242.0123456789abcdef0123456789abcdef.tmp.exe'), false);
  assert.equal(matches('HmReader.cs'), false);
  assert.equal(matches('HmReader.pdb'), false);
});

test('E-14：打包布局断言不是空转——逐项改坏都必须被抓住', async () => {
  const lib = await loadPackageFiles();
  const pkg = readPkg();
  const mutate = (fn: (b: BuildLayout) => void): string[] => {
    const build = readBuildLayout();
    fn(build);
    return lib.verifyPackageLayout(build, pkg.scripts);
  };
  // 侧车落到别的 resources 子目录 → 打包版 findExe() 永远找不到
  assert.notEqual(mutate((b) => (b.extraResources[0].to = 'sidecar-bin')).length, 0);
  // 侧车从别的目录取 → npm run build:sidecar 的产物根本没进包
  assert.notEqual(mutate((b) => (b.extraResources[0].from = 'build/sidecar-dev')).length, 0);
  // filter 放宽 → 源码 / pdb 一起进安装包
  assert.notEqual(mutate((b) => (b.extraResources[0].filter = ['*'])).length, 0);
  // manifest 漏掉 → resolveSidecarManifest 读不到 current.json，侧车整体降级
  assert.notEqual(mutate((b) => (b.extraResources[0].filter = ['HmReader.*.exe'])).length, 0);
  // directories.output 缺省即 'dist'，会让 electron-builder 把 tsc 产物整个排除出包
  assert.notEqual(mutate((b) => delete b.directories.output).length, 0);
  assert.notEqual(mutate((b) => (b.directories.output = 'dist')).length, 0);
  assert.notEqual(mutate((b) => (b.asar = false)).length, 0);
  assert.notEqual(mutate((b) => (b.asarUnpack = ['**/*.node'])).length, 0);
  assert.notEqual(mutate((b) => (b.win.target = ['nsis'])).length, 0);
  assert.notEqual(mutate((b) => (b.nsis.oneClick = true)).length, 0);
  assert.notEqual(mutate((b) => (b.nsis.allowToChangeInstallationDirectory = false)).length, 0);
});

/* ---------------- Q8：打包过滤器不再依赖 electron-builder 内部路径 ---------------- */

const FILE = { isDirectory: () => false };
const DIR = { isDirectory: () => true };

test('Q8：打包过滤器不再引用 electron-builder 的内部模块 / 未声明的依赖', () => {
  // 只看代码，不看注释——两个文件的注释里都写着当初 require 的是哪条内部路径
  const codeOf = (rel: string) =>
    fs
      .readFileSync(path.join(REPO_ROOT, rel), 'utf8')
      .replace(/\/\*[\s\S]*?\*\//g, '')
      .replace(/^\s*\/\/.*$/gm, '');
  for (const rel of ['scripts/lib/packageFiles.mjs', 'scripts/lib/globFilter.mjs']) {
    const code = codeOf(rel);
    assert.doesNotMatch(
      code,
      /app-builder-lib/,
      `${rel}：app-builder-lib/out/* 是内部路径，升级即碎（docs/12 §5 Q8）`,
    );
    // minimatch 只是 electron-builder 的传递依赖，没写进 package.json，同样不能直接用
    assert.doesNotMatch(code, /['"]minimatch['"]/, `${rel}：minimatch 不是本仓库的直接依赖`);
  }
});

test('Q8：自实现 glob —— 花括号展开、通配判定、`**` 与目录 partial、否定取反', async () => {
  const lib = await loadGlobFilter();
  // `{,/**/*}` 的空分支：electron-builder 用它表达「目录本身 + 目录下全部」
  assert.deepEqual(lib.expandBraces('build{,/**/*}'), ['build', 'build/**/*']);
  assert.deepEqual(lib.expandBraces('a.{js,d.ts}'), ['a.js', 'a.d.ts']);
  assert.deepEqual(lib.expandBraces('plain/path'), ['plain/path']);
  // 无配对的 } 按字面量处理，不得悄悄吞掉模式
  assert.deepEqual(lib.expandBraces('a{b'), ['a{b']);
  assert.equal(lib.hasMagic('dist'), false);
  assert.equal(lib.hasMagic('dist/**/*'), true);
  assert.equal(lib.hasMagic('build{,/**/*}'), true);

  const root = path.resolve(path.sep, 'hm-app');
  const abs = (rel: string) => path.join(root, ...rel.split('/'));
  const filter = new lib.FileMatcher(root, ['dist/**/*', '!dist/**/*.map']).createFilter();
  // 目录必须 partial 命中，否则 walk 到 dist 就被剪掉、dist/** 永远走不到
  assert.equal(filter(abs('dist'), DIR), true);
  assert.equal(filter(abs('dist/main/main.js'), FILE), true);
  assert.equal(filter(abs('dist/main/main.js.map'), FILE), false);
  assert.equal(filter(abs('src/main.ts'), FILE), false);
  // 点开头的文件同样算（dot: true）
  assert.equal(filter(abs('dist/.hidden/x.js'), FILE), true);
  // 根 node_modules 恒被剔除；子目录里的 node_modules 交给模式判断
  const nm = new lib.FileMatcher(root, ['**/*']).createFilter();
  assert.equal(nm(abs('node_modules'), DIR), false);
  assert.equal(nm(abs('a/node_modules/b.js'), FILE), true);
  // 无点号无通配的模式会自动补 `<pattern>/**/*`（electron-builder issue #545）
  const bare = new lib.FileMatcher(root, ['locales']).createFilter();
  assert.equal(bare(abs('locales'), DIR), true);
  assert.equal(bare(abs('locales/zh-CN.json'), FILE), true);
  // minimatch-all：`!` 排在它要否定的正向模式之前就会被静默忽略
  const wrongOrder = new lib.FileMatcher(root, ['!dist/**/*.map', 'dist/**/*']).createFilter();
  assert.equal(wrongOrder(abs('dist/main/main.js.map'), FILE), true);
});

test('Q8：与 app-builder-lib 的实现逐条比对（解析得到内部模块时才跑，用于升级漂移报警）', async (t) => {
  const lib = await loadGlobFilter();
  const req = createRequire(__filename);
  let old: {
    FileMatcher: new (
      from: string,
      to: string,
      macroExpander: (s: string) => string,
      patterns?: string[],
    ) => { createFilter(): (file: string, stat: { isDirectory(): boolean }) => boolean };
    excludedExts: string;
    excludedNames: string;
  };
  try {
    old = req('app-builder-lib/out/fileMatcher') as typeof old;
  } catch {
    // 正是这条 require 会随 electron-builder 升级消失——所以生产代码不再用它，这里只做差分
    t.skip('app-builder-lib/out/fileMatcher 不可解析，跳过差分');
    return;
  }
  assert.equal(lib.EXCLUDED_EXTS, old.excludedExts, 'electron-builder 的默认排除扩展名变了');
  assert.equal(lib.EXCLUDED_NAMES, old.excludedNames, 'electron-builder 的默认排除文件名变了');

  const root = path.resolve(path.sep, 'hm-app');
  const patternSets: string[][] = [
    readPkg().build.files,
    [
      '**/*',
      '!**/node_modules/**',
      `!**/*.{${lib.EXCLUDED_EXTS},pdb}`,
      `!**/{${lib.EXCLUDED_NAMES}}`,
    ],
    ['dist', 'locales', 'data'],
    ['!build{,/**/*}', '!release{,/**/*}', 'dist/**/*', 'package.json'],
    ['HmReader.*.exe', 'current.json'],
    ['*'],
  ];
  const corpus = [
    'package.json',
    'package-lock.json',
    '.github/workflows/ci.yml',
    'dist',
    'dist/main',
    'dist/main/main.js',
    'dist/main/main.js.map',
    'dist/main/test/tracker.test.js',
    'dist/main/tools/replay.js',
    'dist/shared/types.d.ts',
    'dist/._hidden.js',
    'dist/main/.hidden/secret.js',
    'locales/zh-CN.json',
    'data/archetypes.draft.json',
    'build/sidecar-dist/HmReader.exe',
    'release/win-unpacked/HearthMate.exe',
    'src/main/main.ts',
    'node_modules',
    'node_modules/rxjs/dist/cjs/index.js',
    'node_modules/rxjs/src/Observable.ts',
    'node_modules/a/node_modules/b/index.js',
    'a/b/c.pdb',
    'HmReader.0123456789abcdef.exe',
    '.HmReader.4242.0123456789abcdef0123456789abcdef.tmp.exe',
    'current.json',
    'notes.txt',
  ];
  let compared = 0;
  for (const patterns of patternSets) {
    const a = new old.FileMatcher(root, root, (x) => x, [...patterns]).createFilter();
    const b = new lib.FileMatcher(root, [...patterns]).createFilter();
    for (const rel of corpus) {
      const abs = path.join(root, ...rel.split('/'));
      for (const stat of [FILE, DIR]) {
        compared += 1;
        assert.equal(
          b(abs, stat),
          a(abs, stat),
          `模式 [${patterns.join(' ')}] 对 ${rel}（${stat.isDirectory() ? '目录' : '文件'}）判定不一致`,
        );
      }
    }
  }
  assert.ok(compared >= 300, `差分语料太小：${compared}`);
});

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
      { file: 'src/b.ts', name: 'w', tests: ['src/main/test/t.test.ts'] },
      { file: 'src/c.ts', name: 'q', tests: ['src/main/test/t.test.ts'] },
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

test('E-03：三棵构建树覆盖全部 tsconfig 输出，worker 入口在 main 树的期望产物里', async () => {
  const lib = await loadBuildTree();
  // out 顺序 + 模块格式（esm 决定可解析性用哪套规则，见下一条用例）
  assert.deepEqual(
    lib.BUILD_TREES.map((t) => [t.out, t.esm]),
    [
      ['dist/main', false],
      ['dist/shared', true],
      ['dist/renderer/js', true],
    ],
  );
  const main = lib.BUILD_TREES[0]!;
  const products = lib.expectedProducts(main, [
    'main.ts',
    'bgSimPro.worker.ts',
    'hs/powerLog.ts',
    'test/tracker.test.ts',
    'test/fixtures/powerLog.ts',
    'tools/replay.ts',
    'globals.d.ts',
    'notes.md',
  ]);
  assert.deepEqual(products, [
    'main.js',
    'bgSimPro.worker.js',
    'hs/powerLog.js',
    'tools/replay.js',
  ]);
  // .d.ts 是纯声明，tsc 不会为它产出 .js —— 三棵树口径一致，且与 tsconfig.dts.json
  //（include: src/**/*.d.ts，即 src 下任意位置都可以放）不冲突
  const shared = lib.BUILD_TREES[1]!;
  assert.deepEqual(lib.expectedProducts(shared, ['format.ts', 'env.d.ts']), ['format.js']);
  const renderer = lib.BUILD_TREES[2]!;
  assert.deepEqual(lib.expectedProducts(renderer, ['app.ts', 'types.d.ts']), ['app.js']);
  // 真实源码树里 worker 确实存在（bgSimPro.ts 以文件名硬引用）
  assert.ok(fs.existsSync(path.join(REPO_ROOT, 'src', 'main', 'bgSimPro.worker.ts')));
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

test('E-04：prune 覆盖 main / shared / renderer 三棵树；产物 → 源码映射跳过 tsbuildinfo 与 ESM 标记', async () => {
  const lib = await loadTestDist();
  assert.deepEqual(
    lib.TEST_DIST_TREES.map((t) => [t.out, t.src]),
    [
      ['.test-dist/main', 'src/main'],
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
  // 独立检查生产渲染层工程：先出 shared 声明再 --noEmit
  assert.match(
    pkg.scripts['typecheck:renderer']!,
    /tsconfig\.shared\.json.*tsconfig\.renderer\.json --noEmit/,
  );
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

test('E-12：npm start 的侧车步骤可选；typecheck:dts 独立存在', () => {
  const pkg = readPkg();
  assert.match(pkg.scripts.start!, /scripts\/sidecar-dev\.mjs/);
  assert.doesNotMatch(pkg.scripts.start!, /build:sidecar/);
  assert.equal(pkg.scripts['typecheck:dts'], 'tsc -p tsconfig.dts.json');
  assert.ok(fs.existsSync(path.join(REPO_ROOT, 'scripts', 'sidecar-dev.mjs')));
});
