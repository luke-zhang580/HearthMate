/**
 * 生产构建自检（npm run build 末步）。
 * - 清单：package.json / lockfile / tsconfig 的一致性；
 * - 打包面（E-02）：用 app-builder-lib 复现 electron-builder 的 files 过滤，断言测试 / 工具 / 草稿 / .map 不入包；
 * - 打包布局（E-14）：asar、输出目录、侧车 extraResources（from/to/filter）与 win/nsis 目标——
 *   这些是真机 `npm run dist` 才会暴露的路径契约，这里按声明做静态核对；
 * - 结构（E-03）：三棵产物树与源码树一一对应（源文件数 == 产物数，无缺失无僵尸），worker 入口必在；
 * - 可解析性：dist/main（CJS，允许 .js / index.js 兜底）与 dist/shared、dist/renderer/js
 *   （ESM，说明符必须原样存在）的相对 import / require 全部能落到文件；
 * - HTML 引用的脚本存在且为 type=module。
 */
import assert from 'node:assert/strict';
import { existsSync, readdirSync, readFileSync, statSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { verifyPackageFiles, verifyPackageLayout } from './lib/packageFiles.mjs';
import {
  BUILD_TREES,
  expectedProducts,
  resolveRelativeImport,
  importSpecifiers,
} from './lib/buildTree.mjs';

const projectRoot = fileURLToPath(new URL('..', import.meta.url));
const readJson = (relativePath) =>
  JSON.parse(readFileSync(path.join(projectRoot, relativePath), 'utf8'));
const walk = (dir, acc = []) => {
  if (!existsSync(dir)) return acc;
  for (const name of readdirSync(dir)) {
    const full = path.join(dir, name);
    if (statSync(full).isDirectory()) walk(full, acc);
    else acc.push(full);
  }
  return acc;
};
const rel = (abs) => path.relative(projectRoot, abs).replaceAll('\\', '/');

/* ---------- 清单一致性 ---------- */
const pkg = readJson('package.json');
const lock = readJson('package-lock.json');
const prodTsconfig = readJson('tsconfig.main.prod.json');
const rootLock = lock.packages?.[''];

assert.equal(lock.version, pkg.version, 'package-lock 顶层版本必须与 package.json 一致');
assert.equal(rootLock?.version, pkg.version, 'package-lock 根包版本必须与 package.json 一致');
assert.equal(
  rootLock?.dependencies?.['@firestone-hs/reference-data'],
  pkg.dependencies?.['@firestone-hs/reference-data'],
  'reference-data 必须是同步到 lockfile 的直接依赖',
);
assert.equal(rootLock?.engines?.node, pkg.engines?.node, 'Node engines 必须同步到 lockfile');
assert.ok(
  prodTsconfig.exclude?.includes('src/main/test/**/*'),
  '生产 tsconfig 必须明确排除主进程测试',
);

/* ---------- 打包面（E-02） ---------- */
const packageViolations = verifyPackageFiles(pkg.build);
assert.equal(
  packageViolations.length,
  0,
  `electron-builder files 过滤不符合预期:\n  ${packageViolations.join('\n  ')}`,
);

/* ---------- 打包布局（E-14）：asar / 输出目录 / 侧车 extraResources / win 目标 ---------- */
const layoutViolations = verifyPackageLayout(pkg.build, pkg.scripts);
assert.equal(
  layoutViolations.length,
  0,
  `electron-builder 打包布局不符合预期:\n  ${layoutViolations.join('\n  ')}`,
);

/* ---------- 内置卡库快照（D1）：文件在位且没有悄悄撑大安装包 ---------- */
const CARDS_SNAPSHOT_MAX_BYTES = 3 * 1024 * 1024;
for (const locale of ['zhCN', 'enUS']) {
  const snapshot = path.join(projectRoot, 'data', `cards-snapshot-${locale}.json.gz`);
  assert.ok(
    existsSync(snapshot),
    `缺内置卡库快照 data/cards-snapshot-${locale}.json.gz（npm run build:cards-snapshot 生成）`,
  );
  const bytes = statSync(snapshot).size;
  assert.ok(
    bytes > 0 && bytes <= CARDS_SNAPSHOT_MAX_BYTES,
    `内置卡库快照 ${locale} 体积 ${bytes} 字节超出 ${CARDS_SNAPSHOT_MAX_BYTES}`,
  );
}

/* ---------- 结构：源码树 ↔ 产物树（E-03） ---------- */
for (const tree of BUILD_TREES) {
  const srcRoot = path.join(projectRoot, tree.src);
  const outRoot = path.join(projectRoot, tree.out);
  const sources = walk(srcRoot)
    .map((f) => path.relative(srcRoot, f).replaceAll('\\', '/'))
    .filter((f) => f.endsWith('.ts'));
  const expected = new Set(expectedProducts(tree, sources));
  const actual = new Set(
    walk(outRoot)
      .map((f) => path.relative(outRoot, f).replaceAll('\\', '/'))
      .filter((f) => f.endsWith('.js')),
  );
  const missing = [...expected].filter((f) => !actual.has(f));
  const zombies = [...actual].filter((f) => !expected.has(f));
  assert.equal(missing.length, 0, `${tree.out} 缺少源文件对应的产物: ${missing.join(', ')}`);
  assert.equal(
    zombies.length,
    0,
    `${tree.out} 存在无源文件的僵尸产物（测试 / 已删模块残留）: ${zombies.join(', ')}`,
  );
  assert.equal(
    expected.size,
    actual.size,
    `${tree.out} 产物数 ${actual.size} != 源文件数 ${expected.size}`,
  );
}

/* ---------- 关键入口（结构断言之外的显式点名，便于失败可读） ---------- */
for (const [relativePath, description] of [
  ['dist/main/main.js', '主进程入口'],
  ['dist/main/preload.js', '主窗口 preload'],
  ['dist/main/preload-overlay.js', 'overlay preload'],
  [
    'dist/main/bgSimPro.worker.js',
    '战棋 pro 模拟 worker（bgSimPro.ts 以文件名硬引用，asar 内 worker_threads 有历史坑）',
  ],
  ['dist/renderer/index.html', '主窗口 HTML'],
  ['dist/renderer/overlay.html', 'overlay HTML'],
  ['dist/renderer/js/app.js', '主窗口脚本'],
  ['dist/renderer/js/overlay.js', 'overlay 脚本'],
  ['dist/renderer/styles/tokens.css', '设计令牌（两个宿主都先引它，缺了整套界面退回无样式）'],
  ['dist/renderer/styles/components-main.css', '主窗组件层（index.html 在 main.css 之前引）'],
  [
    'dist/renderer/styles/components-overlay.css',
    '悬浮层组件层（overlay.html 在 overlay.css 之前引）',
  ],
  ['dist/renderer/styles/main.css', '主窗口样式'],
  ['dist/renderer/styles/overlay.css', 'overlay 样式'],
  ['dist/shared/package.json', '共享目录 ESM 标记'],
]) {
  assert.ok(existsSync(path.join(projectRoot, relativePath)), `生产构建缺少${description}`);
}
assert.match(
  readFileSync(path.join(projectRoot, 'dist/main/bgSimPro.js'), 'utf8'),
  /bgSimPro\.worker\.js/,
  'bgSimPro.js 必须按文件名引用 bgSimPro.worker.js',
);
assert.equal(
  existsSync(path.join(projectRoot, 'dist', 'main', 'test')),
  false,
  '生产构建不得生成 dist/main/test',
);

/* ---------- 相对 import 可解析性（三棵树） ---------- */
const missingImports = [];
for (const tree of BUILD_TREES) {
  const outRoot = path.join(projectRoot, tree.out);
  for (const file of walk(outRoot).filter((f) => f.endsWith('.js'))) {
    const src = readFileSync(file, 'utf8');
    for (const spec of importSpecifiers(src)) {
      const resolved = resolveRelativeImport(path.dirname(file), spec, existsSync, {
        esm: tree.esm,
      });
      if (!resolved) {
        missingImports.push(
          `${rel(file)} -> ${spec}${tree.esm ? '（ESM 树：说明符必须带扩展名、原样存在）' : ''}`,
        );
      }
    }
  }
}
assert.equal(missingImports.length, 0, `产物相对 import 无法解析: ${missingImports.join(', ')}`);

/* ---------- HTML 脚本引用 ---------- */
for (const htmlRel of ['dist/renderer/index.html', 'dist/renderer/overlay.html']) {
  const htmlPath = path.join(projectRoot, htmlRel);
  const html = readFileSync(htmlPath, 'utf8');
  for (const tag of html.matchAll(/<script\b[^>]*>/gi)) {
    const src = /(?:^|\s)src=["']([^"']+)["']/i.exec(tag[0])?.[1];
    if (!src) continue;
    const resolved = path.normalize(path.join(path.dirname(htmlPath), src));
    assert.ok(existsSync(resolved), `${htmlRel} 引用的脚本不存在: ${src}`);
    assert.match(tag[0], /type=["']module["']/i, `${htmlRel} 的 ${src} 必须是 type=module`);
  }
}

console.log('production build manifest verified');
