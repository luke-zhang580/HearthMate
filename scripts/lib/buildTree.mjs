/**
 * 生产产物树的结构约定（E-03）：每棵源码树对应一棵产物树，源文件 ↔ 产物一一对应。
 */
import path from 'node:path';

/**
 * `esm` 标记产物树的模块格式，决定相对说明符按哪套规则判「可解析」：
 *   false（CJS，dist/main）—— 允许 Node CJS 的 `.js` / `.json` / `index.js` 兜底；
 *   true （ESM，dist/shared 与 dist/renderer/js）—— 说明符必须原样落到文件，无任何兜底。
 * @type {readonly { src: string; out: string; esm: boolean; exclude?: (rel: string) => boolean }[]}
 */
export const BUILD_TREES = Object.freeze([
  // tsconfig.main.prod.json：src/main 去掉 test/；无 type=module 标记，产物是 CJS
  { src: 'src/main', out: 'dist/main', esm: false, exclude: (rel) => rel.startsWith('test/') },
  // tsconfig.shared.json：src/shared/package.json 带 "type": "module"，产物按 ESM 加载。
  // generated/ 是 `cargo test -p hm-app --test ts_contract` 写出的 Rust↔TS 契约对照件
  //（未入版本库、前端不 import），tsconfig.shared.json 的 exclude 同样跳过它——
  // 两处必须同口径，否则「跑过一次 cargo test」就会让 npm run build 报「缺产物」。
  {
    src: 'src/shared',
    out: 'dist/shared',
    esm: true,
    exclude: (rel) => rel.startsWith('generated/'),
  },
  // tsconfig.renderer.json：module=ES2022，由 <script type="module"> 加载
  { src: 'src/renderer/src', out: 'dist/renderer/js', esm: true },
]);

/**
 * 源码相对路径列表 → 期望的 .js 产物相对路径列表。
 * `.d.ts` 是纯声明，任何一棵树的 tsc 都不会为它产出 .js（tsconfig.dts.json 又明确允许
 * src 下任意位置放 .d.ts），所以在这里统一排除，不靠各棵树自己写 exclude。
 */
export function expectedProducts(tree, sourceRelPaths) {
  return sourceRelPaths
    .filter(
      (rel) => rel.endsWith('.ts') && !rel.endsWith('.d.ts') && !(tree.exclude?.(rel) ?? false),
    )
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
 * 按模块格式找文件。
 * - CJS（默认）：原样 → .js → .json → /index.js，即 Node 的 CommonJS 相对解析；
 * - ESM（`{ esm: true }`）：只认原样路径。ESM 没有扩展名补全，也没有目录 index 解析，
 *   所以 `./x`（tsc 在 moduleResolution=Bundler 下不会补 .js）在浏览器 / 渲染进程里必然 404，
 *   必须在构建自检里判为不可解析。
 * @returns {string | null} 解析到的绝对路径；找不到返回 null
 */
export function resolveRelativeImport(fromDir, spec, exists, { esm = false, pathApi = path } = {}) {
  const base = pathApi.normalize(pathApi.join(fromDir, spec));
  const candidates = esm
    ? [base]
    : [base, `${base}.js`, `${base}.json`, pathApi.join(base, 'index.js')];
  for (const candidate of candidates) {
    if (exists(candidate)) return candidate;
  }
  return null;
}
