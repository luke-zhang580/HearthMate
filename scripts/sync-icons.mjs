/**
 * 图标 sprite 注入（FINAL-SPEC v1.1 §2.4）。
 *
 * `src/renderer/icons.svg` 是唯一图标源；`<use href="#i-*">` 只能引用**同文档**内的
 * `<symbol>`（Chromium 不支持 `<use>` 跨文档取外部 SVG），所以 sprite 必须内联进两份
 * HTML 的 body 顶部。本脚本把 icons.svg 全文写进 `icons:start` / `icons:end` 标记之间。
 *
 * 用法：`node scripts/sync-icons.mjs`（改过 icons.svg 后跑）；
 *       `node scripts/sync-icons.mjs --check` 只校验、不写（CI / 测试用），不一致时退出码 1。
 */
import { readFileSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const projectRoot = fileURLToPath(new URL('..', import.meta.url));
const at = (...p) => path.join(projectRoot, ...p);

export const ICONS_SRC = 'src/renderer/icons.svg';
export const ICON_HOSTS = ['src/renderer/index.html', 'src/renderer/overlay.html'];
export const MARK_START = '<!-- icons:start';
export const MARK_END = '<!-- icons:end -->';

/** 把 sprite 缩进到 body 内的层级，保持 prettier 稳定 */
const indent = (svg) =>
  svg
    .replace(/\r\n/g, '\n')
    .trimEnd()
    .split('\n')
    .map((line) => (line.length ? `    ${line}` : ''))
    .join('\n');

/** @returns {string} 注入后的 HTML 全文 */
export function injectSprite(html, svg) {
  const startAt = html.indexOf(MARK_START);
  const endAt = html.indexOf(MARK_END);
  if (startAt < 0 || endAt < 0 || endAt < startAt)
    throw new Error(`HTML 缺少 ${MARK_START} … ${MARK_END} 标记`);
  const startLineEnd = html.indexOf('\n', startAt);
  return `${html.slice(0, startLineEnd + 1)}${indent(svg)}\n    ${html.slice(endAt)}`;
}

/** 注入后 prettier 会重排这段 SVG，所以一致性按「去空白后的内容」比，而不是逐字节比 */
const normalize = (s) =>
  s
    .replace(/>\s+</g, '><')
    .replace(/\s+/g, ' ')
    .replace(/\s*\/>/g, '/>') // prettier 会写成 `… />`，源文件是 `…/>`
    .trim();

/** @returns {string} HTML 里当前内联的 sprite（不含标记行本身） */
export function currentSprite(html) {
  const startAt = html.indexOf(MARK_START);
  const endAt = html.indexOf(MARK_END);
  if (startAt < 0 || endAt < 0) throw new Error(`HTML 缺少 ${MARK_START} … ${MARK_END} 标记`);
  return html.slice(html.indexOf('\n', startAt) + 1, endAt);
}

const check = process.argv.includes('--check');
const svg = readFileSync(at(ICONS_SRC), 'utf8');
let dirty = 0;
for (const host of ICON_HOSTS) {
  const before = readFileSync(at(host), 'utf8');
  if (normalize(currentSprite(before)) === normalize(svg)) continue;
  dirty += 1;
  if (!check) writeFileSync(at(host), injectSprite(before, svg));
  console.log(`${check ? 'stale' : 'updated'}: ${host}`);
}
if (check && dirty) {
  console.error('图标 sprite 与 icons.svg 不一致，请运行 `node scripts/sync-icons.mjs`');
  process.exit(1);
}
console.log(check ? 'icons in sync' : `icons synced (${dirty} file(s) written)`);
