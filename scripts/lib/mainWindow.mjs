/**
 * 主窗切换（r13 w3-switch）：唯一开关与 hm-ui 产物口径。
 *
 * **唯一开关**是 `crates/hm-app/tauri.conf.json` 里 label = `main` 那扇窗的 `url`（相对 frontendDist）：
 *   - `index.html`          → WASM 主窗（hm-ui 主窗包；trunk 产物装配在 `dist/tauri` 根，`Trunk.toml` 的
 *                             `public_url = "/"` 与之对应）；
 *   - `renderer/index.html` → TS 主窗（回退）。
 * `scripts/build-ui.mjs`（要不要跑 trunk）、`scripts/stage-tauri-frontend.mjs`（要不要装配 hm-ui）、
 * `scripts/verify-production-build.mjs`（要不要核 hm-ui 产物）、`scripts/check-ui-size.mjs` / `cargo xtask ui-size`（要不要
 * 量体积，R13-X1）、`crates/hm-app/build.rs`（编译期核哪个入口）、`scripts/cascade-smoke`（缺省开哪个主窗）都从这一行推出来，
 * 所以回退只改这一行、CI 工作流不用动。这一条成立的前提是**凡读 hm-ui 产物的脚本 / CI 步骤都先经本模块判开关**：r13 首版
 * `rust.yml` windows 作业的「hm-ui size budget」步骤没接开关，回退后 build:ui 跳过、该步骤因产物不存在退出 1，作业红、
 * release.yml 的 ci-gate 拦发版（R13-X1，已修）。以后新加读 hm-ui 产物的地方同样要判开关（docs/rust/main-window-switch.md §4）。
 *
 * 悬浮层 / 独立面板出货仍是 TS（`crates/hm-app/src/windows.rs` 的 `OVERLAY_PAGE`），不受主窗开关影响。
 * r14-ovl-trial：主窗是 WASM 时 hm-ui 悬浮层页 `overlay.html` 与悬浮层包也装配进 `dist/tauri` 根（与 TS 的
 * `renderer/overlay.html` 不同名），供隐藏设置键 `overlayEngine = "wasm"` 的真机试用；开关缺省 `ts`，悬浮层窗口照旧载 TS 页
 * （`windows.rs` 的 `overlay_page_choice`，docs/Windows真机验收计划-2026-09-22.md §3.11）。
 *
 * 纯函数为主（文件访问由调用方注入），src/test/mainWindowSwitch.test.ts 直接锁它们。
 */
import { readFileSync } from 'node:fs';
import path from 'node:path';

/** tauri 配置（相对仓库根）。 */
export const TAURI_CONF = 'crates/hm-app/tauri.conf.json';
/** 主窗 label（与 `windows.rs` 的 `MAIN_LABEL` 一致）。 */
export const MAIN_LABEL = 'main';
/** 两种主窗页（相对 frontendDist）。 */
export const MAIN_PAGES = Object.freeze({ wasm: 'index.html', ts: 'renderer/index.html' });
/** 悬浮层 / 独立面板页（相对 frontendDist；出货仍是 TS，同 `windows.rs` 的 `OVERLAY_PAGE`）。 */
export const OVERLAY_PAGE = 'renderer/overlay.html';
/**
 * r14 悬浮层试用页（相对 frontendDist 根；同 `windows.rs` 的 `OVERLAY_PAGE_WASM`）：hm-ui 的 `overlay.html`，只在设置
 * `overlayEngine = "wasm"` 时由悬浮层 / 面板窗加载。与 {@link OVERLAY_PAGE} 不同名，装配不会互相覆盖。
 */
export const OVERLAY_PAGE_WASM = 'overlay.html';
/** hm-ui crate 与它的 trunk 产物目录（相对仓库根）。 */
export const HM_UI_DIR = 'crates/hm-ui';
export const HM_UI_DIST = 'crates/hm-ui/dist';
/** hm-ui 主窗页的源码（CSP meta 的源头）。 */
export const HM_UI_INDEX_SRC = 'crates/hm-ui/index.html';
/** hm-ui 悬浮层页的源码（trunk copy-file 原样拷进 dist，CSP meta 须与主窗页源码逐字相同）。 */
export const HM_UI_OVERLAY_SRC = 'crates/hm-ui/overlay.html';

/** tauri 配置对象 → 主窗的 `url`；窗口没写 `url` 时按 Tauri 缺省 `index.html`。 */
export function mainWindowUrl(conf) {
  const windows = conf?.app?.windows;
  if (!Array.isArray(windows)) throw new Error(`${TAURI_CONF} 缺 app.windows`);
  const main = windows.find((w) => w?.label === MAIN_LABEL);
  if (!main) throw new Error(`${TAURI_CONF} 的 app.windows 里没有 label="${MAIN_LABEL}" 的窗口`);
  return typeof main.url === 'string' ? main.url : MAIN_PAGES.wasm;
}

/**
 * 主窗 `url` → `'wasm'` / `'ts'`。认不出的一律抛：宁可构建期红，也不装配出一个主窗页不存在的 frontendDist
 * （Tauri 找不到资源时回落根 `index.html`，主窗会悄悄换成别的页面或白屏）。
 */
export function mainBuildOf(url) {
  const clean = String(url ?? '')
    .replace(/^\/+/, '')
    .split(/[?#]/)[0];
  for (const [build, page] of Object.entries(MAIN_PAGES)) if (clean === page) return build;
  throw new Error(
    `${TAURI_CONF} 的主窗 url「${url}」既不是 WASM 主窗（${MAIN_PAGES.wasm}）也不是 TS 主窗（${MAIN_PAGES.ts}）`,
  );
}

/** 读仓库里的 tauri 配置。 */
export function readTauriConf(root) {
  return JSON.parse(readFileSync(path.join(root, TAURI_CONF), 'utf8'));
}

/** 仓库当前的主窗构建（`'wasm'` / `'ts'`）。 */
export function mainBuild(root) {
  return mainBuildOf(mainWindowUrl(readTauriConf(root)));
}

/* ───────────────────────── hm-ui 产物的装配口径 ───────────────────────── */

/**
 * hm-ui 产物里**不进** frontendDist 的路径（相对 `crates/hm-ui/dist`，`/` 分隔）。
 * 产物整棵按「排除表」装配（不是白名单）：trunk 以后多拷一个运行期要用的目录也不会被静默漏掉，
 * 运行期必需的文件另由 {@link HM_UI_REQUIRED} / {@link HM_UI_OVERLAY_REQUIRED} 点名核对。
 *
 * r14-ovl-trial：悬浮层页 `overlay.html` 与悬浮层包 `hm-ui-overlay.js` / `hm-ui-overlay_bg.wasm` 从本表移出、随包
 * （r13 时它们是没有窗口加载的 PoC，排除在外）。改回「不随包」只需把那两条规则加回来，并把 stage / verify 的悬浮层页自检
 * 拿掉——宿主见包里没有 {@link OVERLAY_PAGE_WASM} 时回落 TS 悬浮层并告警，不会白屏。
 */
export const HM_UI_SKIP = Object.freeze([
  { re: /(^|\/)\./, why: '隐藏文件 / trunk 中断后残留的 .stage' },
  { re: /^fixtures\//, why: '悬浮层 / 状态页 PoC 的样例帧（测试夹具，bundleGuard 也会拦）' },
  { re: /^samples\//, why: '无宿主时的样例整帧（Tauri 下恒有宿主）' },
  {
    re: /^locales\//,
    why: '无宿主时才读的字典（有宿主时字典随 get-state 来；随包字典另在 bundle.resources）',
  },
]);

/** 装配计划：`keep` 进 frontendDist，`skip` 附原因。 */
export function hmUiStagePlan(relPaths) {
  const keep = [];
  const skip = [];
  for (const raw of relPaths) {
    const rel = String(raw).replaceAll('\\', '/');
    const hit = HM_UI_SKIP.find((rule) => rule.re.test(rel));
    if (hit) skip.push({ rel, why: hit.why });
    else keep.push(rel);
  }
  return { keep, skip };
}

/**
 * 主窗包运行期按相对路径取、却不在 index.html 里引用的文件（相对页面目录）：
 * - 三张样式表：`crates/hm-ui/src/boot.rs` 按页插入（`./styles/<名>`）；
 * - 图标 sprite：同上，启动时 fetch 后注入；
 * - 内置纹理：皮肤预设「photo」的 `asset:texture-1.jpg`，`src/skin.rs` 的 `asset_url` 按页面 baseURI
 *   解析成 `<页面目录>/assets/skins/texture-1.jpg`（r13 parity P1-①）。
 */
export const HM_UI_REQUIRED = Object.freeze([
  ['styles/tokens.css', '设计令牌（boot.rs 插入）'],
  ['styles/components-main.css', '主窗组件层（boot.rs 插入）'],
  ['styles/main.css', '主窗样式（boot.rs 插入）'],
  ['icons.svg', '图标 sprite（boot.rs 注入）'],
  ['assets/skins/texture-1.jpg', '皮肤内置纹理（skin.rs asset_url）'],
]);

/**
 * 悬浮层页（{@link OVERLAY_PAGE_WASM}）运行期按相对路径取的文件（相对页面目录，即 frontendDist 根）：
 * - 悬浮层三张样式表：`crates/hm-ui/src/boot.rs` 的 `Page::Overlay` 按页插入（与主窗三张互斥）；
 * - 图标 sprite：boot.js / boot.rs 注入；
 * - 内置纹理：皮肤「photo」预设在悬浮层同样经 `skin.rs` 的 `asset_url` 按页面 baseURI 取。
 */
export const HM_UI_OVERLAY_REQUIRED = Object.freeze([
  ['styles/tokens.css', '设计令牌（boot.rs 插入）'],
  ['styles/components-overlay.css', '悬浮层组件层（boot.rs 插入）'],
  ['styles/overlay.css', '悬浮层样式（boot.rs 插入）'],
  ['icons.svg', '图标 sprite（boot.js / boot.rs 注入）'],
  ['assets/skins/texture-1.jpg', '皮肤内置纹理（skin.rs asset_url）'],
]);

/**
 * 开标签里某属性的值：兼容双引号 / 单引号 / 不加引号（trunk `--release` 的 minify 会去掉能去的引号，
 * 如 `<script data-hm-boot data-js=/hm-ui-….js src=/boot.js type=module>`）。无值属性返回 `''`，没有返回 `null`。
 */
export function tagAttr(tag, name) {
  const escaped = name.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
  const re = new RegExp(
    `\\s${escaped}(?:\\s*=\\s*(?:"([^"]*)"|'([^']*)'|([^\\s"'=<>\`]+)))?(?=[\\s/>])`,
    'i',
  );
  const m = re.exec(tag);
  if (!m) return null;
  return m[1] ?? m[2] ?? m[3] ?? '';
}

/** HTML 里那条 CSP meta 的内容（与 `stageHtml` 同一口径：`content="…default-src…"`）；没有返回 `null`。 */
export function cspOf(html) {
  return /content="([^"]*default-src[^"]*)"/.exec(html)?.[1] ?? null;
}

/** 给 CSP 的某条指令追加一个来源（已有则原样返回；指令不存在时抛）。 */
export function cspAddToken(csp, directive, token) {
  let found = false;
  const out = csp
    .split(';')
    .map((part) => part.trim())
    .filter(Boolean)
    .map((part) => {
      const [name, ...tokens] = part.split(/\s+/);
      if (name !== directive) return part;
      found = true;
      return tokens.includes(token) ? part : [name, ...tokens, token].join(' ');
    });
  if (!found) throw new Error(`CSP 里没有 ${directive}`);
  return out.join('; ');
}

/** 页面里的引用 → 相对页面目录的文件路径（`public_url = "/"` 的 `/x`、`./x` 都去掉前缀）；带 scheme 的（含 `data:`）返回 `null`。 */
export function distRelOf(ref) {
  if (ref === null || ref === undefined || ref === '') return null;
  if (/^[a-z][a-z0-9+.-]*:/i.test(ref)) return null;
  return ref.replace(/^\.?\/+/, '').split(/[?#]/)[0];
}

/**
 * hm-ui 主窗页里的入口引用：全部脚本、data-hm-boot 引导脚本、预载链接、CSP。
 * 先去掉 HTML 注释再扫：trunk dev 档（CI 的 `build:ui -- --dev`）不压缩、保留注释，`index.html` 的说明注释里
 * 出现过字面 `<script type="module">`，不去注释时正则会从注释吞到真正引导脚本的 `</script>`，误判「有内联脚本、
 * 引导脚本 0 个」（release 档压缩掉注释所以不触发）。
 */
export function hmUiEntryRefs(rawHtml) {
  const html = rawHtml.replace(/<!--[\s\S]*?-->/g, '');
  const scripts = [...html.matchAll(/<script\b([^>]*)>([\s\S]*?)<\/script\s*>/gi)].map((m) => {
    const tag = `<script ${m[1]}>`;
    return {
      src: tagAttr(tag, 'src'),
      type: tagAttr(tag, 'type'),
      boot: tagAttr(tag, 'data-hm-boot') !== null,
      js: tagAttr(tag, 'data-js'),
      wasm: tagAttr(tag, 'data-wasm'),
      entry: tagAttr(tag, 'data-entry'),
      inline: m[2].trim().length > 0,
    };
  });
  const preloads = [...html.matchAll(/<link\b[^>]*>/gi)]
    .map((m) => m[0])
    .filter((tag) => /^(modulepreload|preload)$/i.test(tagAttr(tag, 'rel') ?? ''))
    .map((tag) => tagAttr(tag, 'href'));
  const boots = scripts.filter((s) => s.boot);
  return {
    scripts,
    boot: boots.length === 1 ? boots[0] : null,
    bootCount: boots.length,
    preloads,
    csp: cspOf(html),
  };
}

/** 主窗包胶水 JS / wasm 的文件名（trunk `filehash = true` 时带 16 位十六进制；悬浮层包 `hm-ui-overlay*` 不算）。 */
export const MAIN_JS_RE = /(^|\/)hm-ui(-[0-9a-f]+)?\.js$/;
export const MAIN_WASM_RE = /(^|\/)hm-ui(-[0-9a-f]+)?_bg\.wasm$/;
/** 悬浮层包胶水 JS / wasm 的文件名（trunk 对 `data-type="worker"` 的链接不加 hash，固定名）。 */
export const OVERLAY_JS_RE = /(^|\/)hm-ui-overlay\.js$/;
export const OVERLAY_WASM_RE = /(^|\/)hm-ui-overlay_bg\.wasm$/;

/**
 * hm-ui 的两个入口页的核对口径：页面（相对 frontendDist）、问题清单里的称呼、引导脚本要指向的包、`data-entry`
 * （主窗页由 trunk 注入的引导脚本不带；悬浮层页固定 `overlay`，boot.js 据此直接载悬浮层包）、运行期必需文件。
 */
export const HM_UI_PAGES = Object.freeze({
  main: Object.freeze({
    page: MAIN_PAGES.wasm,
    label: '主窗',
    js: MAIN_JS_RE,
    wasm: MAIN_WASM_RE,
    entry: null,
    required: HM_UI_REQUIRED,
  }),
  overlay: Object.freeze({
    page: OVERLAY_PAGE_WASM,
    label: '悬浮层',
    js: OVERLAY_JS_RE,
    wasm: OVERLAY_WASM_RE,
    entry: 'overlay',
    required: HM_UI_OVERLAY_REQUIRED,
  }),
});

/**
 * 核一棵含 hm-ui 入口页的目录（`crates/hm-ui/dist`，或装配后的 `dist/tauri`）：返回问题清单，空 = 通过。
 * - `html`：入口页全文；`exists(rel)`：相对页面目录的文件是否存在；
 * - `expectCsp`：给了就要求页面 CSP 与它逐字相同（产物 = 源码 meta；装配后 = tauri.conf.json 的 csp）；
 * - `entry`：`'main'`（缺省，主窗页）/ `'overlay'`（r14 悬浮层试用页），口径见 {@link HM_UI_PAGES}。
 */
export function hmUiPageProblems({ html, exists, expectCsp, entry = 'main' }) {
  const spec = Object.hasOwn(HM_UI_PAGES, entry) ? HM_UI_PAGES[entry] : null;
  if (!spec)
    throw new Error(`hm-ui 入口页只认 ${Object.keys(HM_UI_PAGES).join(' / ')}（实得「${entry}」）`);
  const { label } = spec;
  const out = [];
  const refs = hmUiEntryRefs(html);
  for (const s of refs.scripts) {
    if (s.inline) out.push(`${label}页有内联脚本（CSP script-src 不放行内联，会被拦下）`);
    if (s.src !== null && String(s.type).toLowerCase() !== 'module')
      out.push(`脚本 ${s.src} 必须是 type=module`);
  }
  if (refs.bootCount !== 1) {
    out.push(`${label}页应有且只有一个 data-hm-boot 引导脚本（实得 ${refs.bootCount}）`);
  } else {
    for (const [attr, ref, re] of [
      ['src', refs.boot.src, /(^|\/)boot\.js$/],
      ['data-js', refs.boot.js, spec.js],
      ['data-wasm', refs.boot.wasm, spec.wasm],
    ]) {
      const rel = distRelOf(ref);
      if (!rel || !re.test(rel)) out.push(`引导脚本的 ${attr}「${ref}」不是${label}包产物`);
      else if (!exists(rel)) out.push(`引导脚本的 ${attr} 指向的 ${rel} 不存在`);
    }
    if ((refs.boot.entry ?? null) !== spec.entry)
      out.push(
        `${label}页引导脚本的 data-entry 应为 ${spec.entry ?? '（不带）'}（实得 ${refs.boot.entry ?? '（不带）'}）`,
      );
  }
  for (const ref of refs.preloads) {
    const rel = distRelOf(ref);
    if (rel && !exists(rel)) out.push(`预载链接 ${ref} 指向的文件不存在`);
  }
  for (const [rel, why] of spec.required) if (!exists(rel)) out.push(`缺 ${rel}（${why}）`);
  if (refs.csp === null) out.push(`${label}页缺 CSP meta`);
  else if (expectCsp !== undefined && refs.csp !== expectCsp)
    out.push(`${label}页 CSP 与期望不一致\n    实际：${refs.csp}\n    期望：${expectCsp}`);
  return out;
}

/* ───────────────────────── cascade-smoke 开哪个主窗 ───────────────────────── */

/**
 * cascade-smoke 的主窗页（相对 `dist/tauri`）：`--main ts|wasm`（或环境变量 `HM_SMOKE_MAIN`）优先，
 * 缺省跟 tauri.conf.json 的主窗走（出货的那个）。TS 主窗本波仍随 stage 产出，`ts` 供对照。
 */
export function smokeMainBuild(argv, env, confBuild) {
  const i = argv.indexOf('--main');
  const flag = i >= 0 ? argv[i + 1] : argv.find((a) => a.startsWith('--main='))?.slice(7);
  const want = flag ?? env.HM_SMOKE_MAIN ?? confBuild;
  if (!Object.hasOwn(MAIN_PAGES, want))
    throw new Error(`cascade-smoke 的主窗只认 wasm / ts（实得「${want}」）`);
  return want;
}
