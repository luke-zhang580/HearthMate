/**
 * 把 src/shared/package.json（{"type":"module"}）复制到 shared 的输出目录，
 * 让 Node / Electron 按 ESM 加载编译产物，而不是依赖模块语法自动探测。
 * 用法：node scripts/copy-shared-marker.mjs <outDir>（build → dist/shared，build:test → .test-dist/shared）
 * <outDir> 相对仓库根解析，不依赖 CWD（E-15）。
 */
import { cpSync, mkdirSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import path from 'node:path';

const projectRoot = fileURLToPath(new URL('..', import.meta.url));
const outArg = process.argv[2];
if (!outArg) {
  console.error('usage: copy-shared-marker.mjs <outDir>');
  process.exit(1);
}
const outDir = path.resolve(projectRoot, outArg);
mkdirSync(outDir, { recursive: true });
cpSync(path.join(projectRoot, 'src', 'shared', 'package.json'), path.join(outDir, 'package.json'));
console.log(`shared ESM marker copied to ${path.relative(projectRoot, outDir) || '.'}`);
