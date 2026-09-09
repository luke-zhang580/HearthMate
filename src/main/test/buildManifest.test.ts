import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import { pathToFileURL } from 'node:url';

/** 编译产物在 .test-dist/main/test 下，回溯三层到仓库根 */
const REPO_ROOT = path.join(__dirname, '..', '..', '..');
const scriptUrl = (rel: string) => pathToFileURL(path.join(REPO_ROOT, 'scripts', rel)).href;

interface PackageFilesLib {
  verifyPackageFiles(build: { files: string[]; directories?: Record<string, string> }): string[];
  createAppFilter(files: string[]): (file: string, stat: { isDirectory(): boolean }) => boolean;
  packageIncludes(filter: unknown, rel: string): boolean;
  PACKAGE_FILE_EXPECTATIONS: { appIncluded: string[]; appExcluded: string[] };
}
interface BuildTreeLib {
  BUILD_TREES: { src: string; out: string; exclude?: (rel: string) => boolean }[];
  expectedProducts(tree: { exclude?: (rel: string) => boolean }, sources: string[]): string[];
  importSpecifiers(source: string): string[];
  resolveRelativeImport(
    fromDir: string,
    spec: string,
    exists: (p: string) => boolean,
  ): string | null;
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

const readPkg = () =>
  JSON.parse(fs.readFileSync(path.join(REPO_ROOT, 'package.json'), 'utf8')) as {
    build: { files: string[]; directories?: Record<string, string> };
    scripts: Record<string, string>;
  };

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

/* ---------------- E-03：源码树 ↔ 产物树 ---------------- */

test('E-03：三棵构建树覆盖全部 tsconfig 输出，worker 入口在 main 树的期望产物里', async () => {
  const lib = await loadBuildTree();
  assert.deepEqual(
    lib.BUILD_TREES.map((t) => t.out),
    ['dist/main', 'dist/shared', 'dist/renderer/js'],
  );
  const main = lib.BUILD_TREES[0]!;
  const products = lib.expectedProducts(main, [
    'main.ts',
    'bgSimPro.worker.ts',
    'hs/powerLog.ts',
    'test/tracker.test.ts',
    'test/fixtures/powerLog.ts',
    'tools/replay.ts',
    'notes.md',
  ]);
  assert.deepEqual(products, [
    'main.js',
    'bgSimPro.worker.js',
    'hs/powerLog.js',
    'tools/replay.js',
  ]);
  const renderer = lib.BUILD_TREES[2]!;
  assert.deepEqual(lib.expectedProducts(renderer, ['app.ts', 'types.d.ts']), ['app.js']);
  // 真实源码树里 worker 确实存在（bgSimPro.ts 以文件名硬引用）
  assert.ok(fs.existsSync(path.join(REPO_ROOT, 'src', 'main', 'bgSimPro.worker.ts')));
});

test('E-03：相对 import 抽取覆盖 CJS require / ESM from / 动态 import()，解析按 .js / index.js 兜底', async () => {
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
  const files = new Set(['/d/tracker.js', '/d/lazy/index.js', '/shared/format.js']);
  const exists = (p: string) => files.has(p);
  assert.equal(lib.resolveRelativeImport('/d', './tracker', exists), '/d/tracker.js');
  assert.equal(lib.resolveRelativeImport('/d', './lazy', exists), '/d/lazy/index.js');
  assert.equal(lib.resolveRelativeImport('/d', '../shared/format.js', exists), '/shared/format.js');
  assert.equal(lib.resolveRelativeImport('/d', './missing', exists), null);
});

/* ---------------- E-04：.test-dist 增量清理同时覆盖 shared ---------------- */

test('E-04：prune 覆盖 main 与 shared 两棵树；产物 → 源码映射跳过 tsbuildinfo 与 ESM 标记', async () => {
  const lib = await loadTestDist();
  assert.deepEqual(
    lib.TEST_DIST_TREES.map((t) => t.out),
    ['.test-dist/main', '.test-dist/shared'],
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

test('E-05：npm test 只写 .test-dist（渲染层检查走 tsconfig.renderer.test.json → .test-dist/shared）', () => {
  const pkg = readPkg();
  assert.doesNotMatch(pkg.scripts['build:test']!, /(^|\s)dist\/shared|tsconfig\.shared\.json\b/);
  assert.match(pkg.scripts['build:test']!, /tsconfig\.renderer\.test\.json/);
  const rendererTest = JSON.parse(
    fs.readFileSync(path.join(REPO_ROOT, 'tsconfig.renderer.test.json'), 'utf8'),
  ) as { compilerOptions: { noEmit?: boolean }; references: { path: string }[] };
  assert.equal(rendererTest.compilerOptions.noEmit, true);
  assert.deepEqual(
    rendererTest.references.map((r) => r.path),
    ['./tsconfig.shared.test.json'],
  );
  // 独立检查生产渲染层工程：先出 shared 声明再 --noEmit
  assert.match(
    pkg.scripts['typecheck:renderer']!,
    /tsconfig\.shared\.json.*tsconfig\.renderer\.json --noEmit/,
  );
});

test('E-12：测试 glob 递归；npm start 的侧车步骤可选；typecheck:dts 独立存在', () => {
  const pkg = readPkg();
  assert.match(pkg.scripts.test!, /\*\*\/\*\.test\.js/);
  assert.match(pkg.scripts.start!, /scripts\/sidecar-dev\.mjs/);
  assert.doesNotMatch(pkg.scripts.start!, /build:sidecar/);
  assert.equal(pkg.scripts['typecheck:dts'], 'tsc -p tsconfig.dts.json');
  assert.ok(fs.existsSync(path.join(REPO_ROOT, 'scripts', 'sidecar-dev.mjs')));
});
