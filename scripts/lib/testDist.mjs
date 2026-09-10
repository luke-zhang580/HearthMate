/**
 * .test-dist 增量清理的纯逻辑（E-04）。
 * 两棵产物树：.test-dist/main ← src/main（含 test/）、.test-dist/shared ← src/shared。
 */

/** @type {readonly { out: string; src: string }[]} */
export const TEST_DIST_TREES = Object.freeze([
  { out: '.test-dist/main', src: 'src/main' },
  { out: '.test-dist/shared', src: 'src/shared' },
]);

/**
 * 产物相对路径 → 对应源码相对路径；不是 tsc 产物（tsbuildinfo、ESM 标记 package.json）返回 null。
 * shared 的 tsbuildinfo 就在 .test-dist/shared/.tsbuildinfo（outRoot 之内），必须跳过；
 * main 的在 .test-dist/main.tsbuildinfo（outRoot 之外），walk 不会遇到。
 */
export function productSourcePath(productRel) {
  const base = productRel.split('/').pop() ?? productRel;
  if (base.endsWith('.tsbuildinfo')) return null;
  if (base === 'package.json') return null;
  for (const [suffix, replacement] of [
    ['.d.ts.map', '.ts'],
    ['.d.ts', '.ts'],
    ['.js.map', '.ts'],
    ['.js', '.ts'],
  ]) {
    if (productRel.endsWith(suffix)) return productRel.slice(0, -suffix.length) + replacement;
  }
  return productRel;
}

/**
 * 给定产物相对路径列表与「源码是否存在」谓词，返回应删除的产物相对路径。
 * @param {string[]} products
 * @param {(srcRel: string) => boolean} sourceExists
 */
export function stalePaths(products, sourceExists) {
  const stale = [];
  for (const rel of products) {
    const src = productSourcePath(rel);
    if (src == null) continue;
    if (!sourceExists(src)) stale.push(rel);
  }
  return stale;
}
