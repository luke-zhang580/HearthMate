/**
 * 增量测试构建：删掉源文件已不存在的 .test-dist 产物，保留 tsbuildinfo。
 * 全量 rm 见 clean-test-dist.mjs。
 */
import { existsSync, readdirSync, rmSync, statSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import path from 'node:path';

const projectRoot = fileURLToPath(new URL('..', import.meta.url));
const outRoot = path.join(projectRoot, '.test-dist', 'main');
const srcRoot = path.join(projectRoot, 'src', 'main');

function walk(dir, acc = []) {
  if (!existsSync(dir)) return acc;
  for (const name of readdirSync(dir)) {
    const full = path.join(dir, name);
    if (statSync(full).isDirectory()) walk(full, acc);
    else acc.push(full);
  }
  return acc;
}

if (!existsSync(outRoot)) {
  console.log('test dist prune: nothing to do');
  process.exit(0);
}

let removed = 0;
for (const file of walk(outRoot)) {
  const rel = path.relative(outRoot, file).replaceAll('\\', '/');
  if (rel.endsWith('.tsbuildinfo')) continue;
  const srcTs = path.join(srcRoot, rel.replace(/\.js\.map$/i, '.ts').replace(/\.js$/i, '.ts'));
  if (existsSync(srcTs)) continue;
  rmSync(file, { force: true });
  removed += 1;
}

function pruneEmptyDirs(dir) {
  if (!existsSync(dir) || !statSync(dir).isDirectory()) return;
  for (const name of readdirSync(dir)) {
    pruneEmptyDirs(path.join(dir, name));
  }
  if (dir !== outRoot && readdirSync(dir).length === 0) {
    rmSync(dir, { recursive: true, force: true });
  }
}
pruneEmptyDirs(outRoot);

console.log(`test dist pruned (${removed} stale)`);
