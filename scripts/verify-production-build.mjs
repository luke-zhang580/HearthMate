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
  ['dist/renderer/styles/main.css', '主窗口样式'],
  ['dist/renderer/styles/overlay.css', 'overlay 样式'],
]) {
  assert.ok(existsSync(path.join(projectRoot, relativePath)), `生产构建缺少${description}`);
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
