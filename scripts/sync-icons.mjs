/**
 * 图标 sprite 注入（FINAL-SPEC v1.1 §2.4）。
 *
 * `src/renderer/icons.svg` 是唯一图标源，本脚本把它全文写进 TS 宿主 HTML（r15 起只剩 overlay.html）的
 * `icons:start` / `icons:end` 标记之间。
 *
 * 用法：`node scripts/sync-icons.mjs`（改过 icons.svg 后跑）；
 *       `node scripts/sync-icons.mjs --check` 只校验、不写（CI / 测试用），不一致时退出码 1。
 *
 * ── 关于「为什么内联而不是外链 icons.svg#i-*」（docs/12 整改期实测复核，2026-09-19）──
 * 这里原先写的理由是「Chromium 不支持 `<use>` 跨文档取外部 SVG」，**这条不成立**：
 * Chromium 自 Chrome 22 起支持外链 `<use>`（MDN browser-compat-data
 * `svg/elements/use.json` 的 `external_uri`），限制是**同源**，而不是不支持
 * （Blink 的 SVGUseElement 以 RequestMode::kSameOrigin 取资源，`<use>` 也没有
 * crossorigin 属性可放宽）。常被引用的 crbug/109212 说的是 external SVG **filter**，
 * crbug/470601 说的是**跨域** use，都不是这件事。
 *
 * 真正的理由是风险，不是能力：
 * 1. file:// 之间算不算同源，取决于 Electron 的 `grantFileProtocolExtraPrivileges`
 *    fuse（默认开）。Electron 官方文档反过来建议「不从 file:// 提供页面就关掉它」；
 *    把它关掉后外链当场变成 `Unsafe attempt to load URL … 'file:' URLs are treated as
 *    unique security origins.`，图标全部消失。
 * 2. **外链失败是静默的**：目标文件不存在时控制台一条日志都没有，图标直接不画。
 *    要改就必须同时钉死那个 fuse 并补一条 e2e 断言（检查若干 `<use>` 的 getBBox().width>0），
 *    否则回归极难发现。
 * 3. 构建链目前不拷 icons.svg 到 dist/renderer（copy-assets.mjs 只拷宿主 HTML 与 styles/），
 *    改之前要先补。
 *
 * 换算下来两份 HTML 合计可省约 70 KB。真要做，正路是迁到自定义 `app://` 协议
 * （standard + secure scheme 下所有资源共享真实 origin，外链天然合法、不依赖任何 fuse），
 * 那是一次独立的架构改动，不该和图标改动混在一起。
 */
import { existsSync, readFileSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const projectRoot = fileURLToPath(new URL('..', import.meta.url));
const at = (...p) => path.join(projectRoot, ...p);

export const ICONS_SRC = 'src/renderer/icons.svg';
// r15：TS 主窗页 index.html 已删（hm-ui 主窗启动时由 boot.js / boot.rs 注入同一份 icons.svg），只剩悬浮层页
export const ICON_HOSTS = ['src/renderer/overlay.html'];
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
const written = [];
for (const host of ICON_HOSTS) {
  const before = readFileSync(at(host), 'utf8');
  if (normalize(currentSprite(before)) === normalize(svg)) continue;
  dirty += 1;
  if (!check) {
    writeFileSync(at(host), injectSprite(before, svg));
    written.push(host);
  }
  console.log(`${check ? 'stale' : 'updated'}: ${host}`);
}
// 注入的是 icons.svg 的紧凑原文，而入库的 HTML 里 sprite 是 prettier 展开过的形态。
// 不在这里补一次格式化，就会凭空多出几千行纯排版 diff、并让 format:check 变红；
// --check 走的是去空白比较，察觉不到这个差异，所以只能在写盘这一侧收口。
if (written.length) {
  const { spawnSync } = await import('node:child_process');
  // 直连 node_modules/.bin 里的本地 prettier，不走 npx：npx 在包缺失时会**静默联网下载**
  // （沙箱 / 离线机器上表现为长时间卡住或莫名其妙的网络错误），而这里要的只是仓库自带的那份。
  // 同时避开 shell:true —— Windows 上仓库路径带空格时 cmd.exe 的转义并不可靠。
  const bin = at(
    'node_modules',
    '.bin',
    process.platform === 'win32' ? 'prettier.cmd' : 'prettier',
  );
  if (!existsSync(bin)) {
    console.error(`找不到本地 prettier（${bin}）：请先 npm install，或手动跑 npx prettier --write`);
    process.exit(1);
  }
  const r = spawnSync(bin, ['--write', ...written.map((h) => at(h))], {
    cwd: projectRoot,
    encoding: 'utf8',
  });
  if (r.status !== 0) {
    console.error(r.stderr || r.stdout || '');
    console.error('prettier 格式化失败，请手动跑：npx prettier --write ' + written.join(' '));
    process.exit(1);
  }
  console.log(`formatted: ${written.join(', ')}`);
}
if (check && dirty) {
  console.error('图标 sprite 与 icons.svg 不一致，请运行 `node scripts/sync-icons.mjs`');
  process.exit(1);
}
console.log(check ? 'icons in sync' : `icons synced (${dirty} file(s) written)`);
