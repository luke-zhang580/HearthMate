/**
 * 增量测试构建：删掉源文件已不存在的 .test-dist 产物（main 与 shared 两棵树），保留 tsbuildinfo。
 * 需要全量重建时直接删除 .test-dist 目录即可。
 *
 * 用法：node scripts/prune-test-dist.mjs；纯逻辑在 scripts/lib/testDist.mjs（可测）。
 */
import { existsSync, readdirSync, rmSync, statSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import path from 'node:path';
import { TEST_DIST_TREES, stalePaths } from './lib/testDist.mjs';

const projectRoot = fileURLToPath(new URL('..', import.meta.url));

function walk(dir, acc = []) {
  if (!existsSync(dir)) return acc;
  for (const name of readdirSync(dir)) {
    const full = path.join(dir, name);
    if (statSync(full).isDirectory()) walk(full, acc);
    else acc.push(full);
  }
  return acc;
}

function pruneEmptyDirs(dir, root) {
  if (!existsSync(dir) || !statSync(dir).isDirectory()) return;
  for (const name of readdirSync(dir)) {
    pruneEmptyDirs(path.join(dir, name), root);
  }
  if (dir !== root && readdirSync(dir).length === 0) {
    rmSync(dir, { recursive: true, force: true });
  }
}

let removed = 0;
let touched = 0;
for (const tree of TEST_DIST_TREES) {
  const outRoot = path.join(projectRoot, tree.out);
  const srcRoot = path.join(projectRoot, tree.src);
  if (!existsSync(outRoot)) continue;
  touched += 1;
  const products = walk(outRoot).map((f) => path.relative(outRoot, f).replaceAll('\\', '/'));
  const stale = stalePaths(products, (srcRel) => existsSync(path.join(srcRoot, srcRel)));
  for (const rel of stale) {
    rmSync(path.join(outRoot, rel), { force: true });
    removed += 1;
  }
  pruneEmptyDirs(outRoot, outRoot);
}

if (touched === 0) {
  console.log('test dist prune: nothing to do');
} else {
  console.log(`test dist pruned (${removed} stale)`);
}
