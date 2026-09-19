/**
 * 往产物目录写 ESM 标记（{"type":"module"}），让 Node 按 ESM 加载该目录下的 .js。
 *
 * 为什么只有 .test-dist/renderer/js 需要：生产的 dist/renderer/js 由 index.html /
 * overlay.html 的 <script type="module"> 加载，模块格式由标签声明，目录里不需要标记
 * （scripts/verify-production-build.mjs 的产物树一一对应断言也不允许多出这个文件）；
 * 而 npm test 里同一棵产物由 Node 直接 import，Node 只认最近一层 package.json 的
 * "type" 字段——仓库根的 package.json 没有该字段（主进程产物是 CJS），不补标记就会
 * 按 CommonJS 解析，import 语句当场报 SyntaxError。
 *
 * shared 树走 scripts/copy-shared-marker.mjs：那份标记是 src/shared/package.json 的
 * 副本（源码目录本身就是 ESM 包），语义是「复制」而不是「生成」，两者不合并。
 *
 * 用法：node scripts/write-esm-marker.mjs <outDir>；<outDir> 相对仓库根解析，不依赖 CWD（E-15）。
 */
import { mkdirSync, writeFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import path from 'node:path';

const projectRoot = fileURLToPath(new URL('..', import.meta.url));
const outArg = process.argv[2];
if (!outArg) {
  console.error('usage: write-esm-marker.mjs <outDir>');
  process.exit(1);
}
const outDir = path.resolve(projectRoot, outArg);
mkdirSync(outDir, { recursive: true });
writeFileSync(
  path.join(outDir, 'package.json'),
  `${JSON.stringify({ type: 'module' }, null, 2)}\n`,
);
console.log(`ESM marker written to ${path.relative(projectRoot, outDir) || '.'}`);
