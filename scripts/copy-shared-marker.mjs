/**
 * 把 src/shared/package.json（{"type":"module"}）复制到 shared 的输出目录，
 * 让 Node / Electron 按 ESM 加载编译产物，而不是依赖模块语法自动探测。
 * 用法：node scripts/copy-shared-marker.mjs <outDir>（build → dist/shared，build:test → .test-dist/shared）
 */
import { cpSync, mkdirSync } from 'node:fs';
import path from 'node:path';

const outDir = process.argv[2];
if (!outDir) {
  console.error('usage: copy-shared-marker.mjs <outDir>');
  process.exit(1);
}
mkdirSync(outDir, { recursive: true });
cpSync('src/shared/package.json', path.join(outDir, 'package.json'));
console.log(`shared ESM marker copied to ${outDir}`);
