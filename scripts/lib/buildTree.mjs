/**
 * 生产产物树的结构约定（E-03）：每棵源码树对应一棵产物树，源文件 ↔ 产物一一对应。
 */
import path from 'node:path';

/** @type {readonly { src: string; out: string; exclude?: (rel: string) => boolean }[]} */
export const BUILD_TREES = Object.freeze([
  // tsconfig.main.prod.json：src/main 去掉 test/
  { src: 'src/main', out: 'dist/main', exclude: (rel) => rel.startsWith('test/') },
  // tsconfig.shared.json
  { src: 'src/shared', out: 'dist/shared' },
  // tsconfig.renderer.json：.d.ts 只参与类型检查，不产出
  { src: 'src/renderer/src', out: 'dist/renderer/js', exclude: (rel) => rel.endsWith('.d.ts') },
]);

/** 源码相对路径列表 → 期望的 .js 产物相对路径列表 */
export function expectedProducts(tree, sourceRelPaths) {
  return sourceRelPaths
    .filter((rel) => rel.endsWith('.ts') && !(tree.exclude?.(rel) ?? false))
    .map((rel) => rel.replace(/\.ts$/, '.js'));
}

const SPEC_RE =
  /(?:\bfrom\s*|\bimport\s*|\bimport\s*\(\s*|\brequire\s*\(\s*)['"](\.{1,2}\/[^'"]*)['"]/g;

/** 抽出一份 JS 产物里全部相对模块说明符（静态 import / 动态 import() / require()） */
export function importSpecifiers(source) {
  const out = [];
  for (const m of source.matchAll(SPEC_RE)) out.push(m[1]);
  return out;
}

/**
 * 按 Node 的相对解析规则找文件：原样 → .js → .json → /index.js。
 * @returns {string | null} 解析到的绝对路径；找不到返回 null
 */
export function resolveRelativeImport(fromDir, spec, exists) {
  const base = path.normalize(path.join(fromDir, spec));
  for (const candidate of [base, `${base}.js`, `${base}.json`, path.join(base, 'index.js')]) {
    if (exists(candidate)) return candidate;
  }
  return null;
}
