import assert from 'node:assert/strict';
import { existsSync, readdirSync, readFileSync, statSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const projectRoot = fileURLToPath(new URL('..', import.meta.url));
const readJson = (relativePath) =>
  JSON.parse(readFileSync(path.join(projectRoot, relativePath), 'utf8'));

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
assert.ok(
  pkg.build?.files?.includes('!dist/main/test{,/**/*}'),
  'electron-builder 必须显式排除 dist/main/test',
);
for (const [relativePath, description] of [
  ['dist/main/main.js', '主进程入口'],
  ['dist/main/preload.js', '主窗口 preload'],
  ['dist/main/preload-overlay.js', 'overlay preload'],
  ['dist/renderer/index.html', '主窗口 HTML'],
  ['dist/renderer/overlay.html', 'overlay HTML'],
  ['dist/renderer/js/app.js', '主窗口脚本'],
  ['dist/renderer/js/overlay.js', 'overlay 脚本'],
  ['dist/renderer/js/shared/cardPop.js', '共享卡图弹层'],
  ['dist/renderer/js/shared/cardRow.js', '共享卡行'],
  ['dist/renderer/js/shared/context.js', '共享窗口状态'],
  ['dist/renderer/js/shared/dom.js', '共享 DOM 工具'],
  ['dist/renderer/js/shared/i18n.js', '共享 i18n'],
  ['dist/renderer/js/shared/schedule.js', '共享渲染调度'],
  ['dist/renderer/styles/main.css', '主窗口样式'],
  ['dist/renderer/styles/overlay.css', 'overlay 样式'],
  ['dist/shared/format.js', '主进程/渲染层共享纯函数（ESM）'],
  ['dist/shared/overlay.js', '主进程/渲染层共享悬浮层逻辑（ESM）'],
  ['dist/shared/cardId.js', '主进程/渲染层共享卡牌 id 归一（ESM）'],
  ['dist/shared/bgTribes.js', '主进程/渲染层共享战棋部落表（ESM）'],
  ['dist/shared/matches.js', '共享战绩纯函数（ESM）'],
  ['dist/shared/hypergeom.js', '共享超几何（ESM）'],
  ['dist/shared/package.json', '共享目录 ESM 标记'],
]) {
  assert.ok(existsSync(path.join(projectRoot, relativePath)), `生产构建缺少${description}`);
}

const rendererJsRoot = path.join(projectRoot, 'dist', 'renderer', 'js');
const walkJs = (dir) => {
  const files = [];
  if (!existsSync(dir)) return files;
  for (const name of readdirSync(dir)) {
    const full = path.join(dir, name);
    if (statSync(full).isDirectory()) files.push(...walkJs(full));
    else if (name.endsWith('.js')) files.push(full);
  }
  return files;
};
const IMPORT_RE = /(?:from|import)\s+['"](\.[^'"]+)['"]/g;
const missingImports = [];
for (const file of walkJs(rendererJsRoot)) {
  const src = readFileSync(file, 'utf8');
  for (const match of src.matchAll(IMPORT_RE)) {
    const resolved = path.normalize(path.join(path.dirname(file), match[1]));
    if (!existsSync(resolved)) {
      missingImports.push(`${path.relative(projectRoot, file)} -> ${match[1]}`);
    }
  }
}
assert.equal(missingImports.length, 0, `渲染层相对 import 无法解析: ${missingImports.join(', ')}`);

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
assert.equal(
  existsSync(path.join(projectRoot, 'dist', 'main', 'test')),
  false,
  '生产构建不得生成 dist/main/test',
);
const distMain = path.join(projectRoot, 'dist', 'main');
const zombieTests = [];
const walkDist = (dir) => {
  if (!existsSync(dir)) return;
  for (const name of readdirSync(dir)) {
    const full = path.join(dir, name);
    if (statSync(full).isDirectory()) walkDist(full);
    else if (/\.test\.js$/i.test(name)) zombieTests.push(path.relative(projectRoot, full));
  }
};
walkDist(distMain);
assert.equal(zombieTests.length, 0, `生产构建不得残留测试 js: ${zombieTests.join(', ')}`);

console.log('production build manifest verified');
