/* global document, performance, window, URL, location, fetch, console, localStorage -- 浏览器模块脚本（trunk 拷进 dist，由 index.html / overlay.html 引用），不是 Node 脚本 */
// hm-ui 引导脚本：trunk 的 pattern_script（见 Trunk.toml）把默认的内联 <script type="module"> 换成
// <script type="module" src="boot.js" data-hm-boot data-js=… data-wasm=…>，这里按那两个属性加载
// wasm-bindgen 生成的 JS 胶水并初始化 wasm（CSP script-src 'self' 不放行内联脚本）。
//
// 两个 wasm 包（README「结构」）：overlay.html 的标签带 data-entry="overlay"，直接载悬浮层包；index.html 的标签由
// trunk 注入（主窗包带 hash 的文件名），本页若要的是悬浮层 / 状态页 PoC 就改载悬浮层包——规则与
// src/boot.rs 的 Params::parse / Page::for_window 相同：URL 里有 `page` 参数（取最后一个）时只看它，
// overlay / status → 悬浮层包；没有时看 Tauri 窗口 label，存在且不是 main → 悬浮层包；其余主窗包。
// 悬浮层包的文件名固定（trunk 第二条 rel="rust" 链接的产物不加 hash），与主窗胶水 JS 同目录。
// 两侧规则的对拍：共享向量 boot-vectors.json 的 page 段由 Rust 原生单测 boot::tests::page_rules_match_the_shared_boot_vectors
// 读，JS 一侧由 hm-browser 冒烟（smoke/tsport_b.rs）截取下面两行标记之间的三个函数放进沙箱逐条跑（同一份产物 boot.js）。段内只放
// 只读 location / window 的纯函数、别引用段外的名字，沙箱才跑得起来。
const el = document.querySelector('script[data-hm-boot]');

// <boot-rules>
function pageParam() {
  let page = null;
  for (const pair of location.search.replace(/^\?+/, '').split('&')) {
    if (!pair) continue;
    const at = pair.indexOf('=');
    if ((at < 0 ? pair : pair.slice(0, at)) === 'page') page = at < 0 ? '' : pair.slice(at + 1);
  }
  return page;
}

// 同 bridge.rs current_window_label：先问 webviewWindow API，取不到再读 __TAURI_INTERNALS__；空串视为没有
function windowLabel() {
  let label = null;
  try {
    const current = window.__TAURI__?.webviewWindow?.getCurrentWebviewWindow?.();
    if (typeof current?.label === 'string') label = current.label;
  } catch {
    label = null;
  }
  if (label === null) {
    const meta = window.__TAURI_INTERNALS__?.metadata?.currentWebview?.label;
    if (typeof meta === 'string') label = meta;
  }
  return label === '' ? null : label;
}

function wantsOverlay() {
  const page = pageParam();
  if (page !== null) return page === 'overlay' || page === 'status';
  const label = windowLabel();
  return label !== null && label !== 'main';
}
// </boot-rules>

// 首屏预写皮肤（R13-X2；同 TS `skin.ts` primeSkinFromCache 与 src/skin.rs prime_from_cache 的口径）：主窗包在 import
// 胶水 JS 之前就把上次生效的 token 铺到 <html> 上。此前只有挂载时的 prime_from_cache，要等 wasm 下载、编译、挂载之后才跑，
// 浅色 / 自定义皮肤每次冷启动先看一段 tokens 默认深色。规则逐项同 TS：`hm.skin.enabled` 为 "false" 不写；`hm.skin.vars`
// 只收键名合 `^--hm-[a-z0-9-]+$`、值是字符串且不超过 200 个 UTF-16 码元的项（防被篡改的 localStorage 注入任意 CSS 属性；
// 与 src/skin.rs 读同一份向量 boot-vectors.json 的 skinVars 段，hm-browser 冒烟在 Chromium 里对拍）；
// `hm.skin.meta` 的 base=light 挂 data-base 与 color-scheme，classScheme=frame 挂 data-class-scheme。localStorage 读不到、
// 缓存损坏都静默跳过。悬浮层 / 状态页包不预写（TS 悬浮层本来就不调：缓存各宿主共用，面板面明暗按宿主而异）。
// 挂载后 prime_from_cache 再按同一份缓存写一遍（幂等），并接手「上一批键」的记账。CSSOM 写法在 CSP style-src 'self' 下合法。
function primeSkin() {
  try {
    if (localStorage.getItem('hm.skin.enabled') === 'false') return;
    const raw = localStorage.getItem('hm.skin.vars');
    if (!raw) return;
    const vars = JSON.parse(raw);
    if (!vars || typeof vars !== 'object' || Array.isArray(vars)) return;
    const root = document.documentElement;
    for (const [key, value] of Object.entries(vars)) {
      if (/^--hm-[a-z0-9-]+$/.test(key) && typeof value === 'string' && value.length <= 200)
        root.style.setProperty(key, value);
    }
    const meta = JSON.parse(localStorage.getItem('hm.skin.meta') ?? '{}');
    if (meta?.base === 'light') {
      root.dataset.base = 'light';
      root.style.setProperty('color-scheme', 'light');
    }
    if (meta?.classScheme === 'frame') root.dataset.classScheme = 'frame';
  } catch {
    // 缓存损坏 / localStorage 不可用：照常等挂载后的注入
  }
}

let jsUrl = new URL(el?.dataset.js ?? './hm-ui.js', document.baseURI).href;
let wasmUrl = new URL(el?.dataset.wasm ?? './hm-ui_bg.wasm', document.baseURI);
const overlayPackage = el?.dataset.entry === 'overlay' || wantsOverlay();
if (el?.dataset.entry !== 'overlay' && overlayPackage) {
  wasmUrl = new URL('hm-ui-overlay_bg.wasm', jsUrl);
  jsUrl = new URL('hm-ui-overlay.js', jsUrl).href;
}
if (!overlayPackage) primeSkin();
// 图标 sprite（r13 w3-parity-fix P2-1）：与胶水 JS 并行取，赶在 wasm 挂载页面之前注入 body 最前——页面一挂上 `<use>`
// 就能解析，不再先空一拍。改写同 src/boot.rs inject_icons：根元素 style="display: none" 在 CSP style-src 'self' 下
// 被拦，换成 class="hidden"。取不到（null）就交给 boot.rs 照旧补取；boot.rs 见到 `body > svg > symbol` 就不再取。
const icons = fetch(new URL('icons.svg', document.baseURI))
  .then((res) => (res.ok ? res.text() : null))
  .catch(() => null);
// wasm 起不来（胶水 JS / wasm 404、CSP 拦下 WebAssembly 编译、wasm 校验或实例化失败、main() 同步段 panic 后 trap）时，
// wasm 里的致命兜底（src/fatal.rs）还没装上或已随 trap 停摆（r13 w3-parity-fix P2-2）。这里尽力经 renderer_log 落主进程
// 日志（参数形状同 fatal.rs report：{ payload: { level, message } }），再往 body 写一条静态横幅：id / 类名 / role 同
// fatal.rs ensure_banner（banner err fatal fatal-banner），英文、中文各一句，不依赖字典；兜底内联样式经 CSSOM 写（CSP
// style-src 'self' 下合法，与 fatal.rs FALLBACK_CSS 逐字相同）。wasm 的 panic 兜底已经挂出横幅时不覆盖它。
const FALLBACK_CSS =
  'position:fixed;top:0;left:0;right:0;z-index:var(--z-fatal,1100);display:flex;' +
  'align-items:center;gap:12px;min-height:44px;padding:0 16px;' +
  'background:var(--hm-err-soft,rgba(120,24,32,.94));color:var(--hm-err-text,#fff);' +
  'border-bottom:1px solid var(--hm-err-line,transparent);' +
  'font:13px/1.4 var(--hm-font,sans-serif)';

// 横幅上的「打开日志目录」「导出诊断」（外部审阅 U7）：「打开日志目录」经 open_app_dir { kind: 'logs' } 打开应用自己的
// 日志目录（上面那条 renderer_log 与 panic 记录都落在那里；open_logs_dir 开的是炉石日志目录，不是这里要的）；「导出诊断」
// 经 export_diagnostics 让用户选目录落诊断包（同状态页「导出诊断包」）。只在主窗包且有 Tauri 宿主时加——宿主只对主窗
// 放行这两个通道（IPC_CHANNEL_POLICY），悬浮层窗口点了也是越权。按钮形状同 fatal.rs reload_button（.btn.secondary，
// 第一颗经 CSSOM 写 margin-left:auto），插在「关闭」之前；已经有就不再加。
// 结果写成横幅里的一句短话（#fatal-banner-note，插在按钮前）：打开日志目录失败（{ ok: false } / 拒绝 / 桥同步抛）时说明
// 失败并给出日志路径（经 get_about_info 取 logsDir，取不到就不带路径）；导出诊断成功给落地目录，失败说一句，用户取消
// 不提示。wasm 没起来、没有字典，文案两语写死，同横幅文案。
const LOGS_FAILED = 'Could not open the logs folder. 无法打开日志目录。';
const DIAG_FAILED = 'Could not export diagnostics. 导出诊断失败。';

function bannerNote(banner, text) {
  let note = document.getElementById('fatal-banner-note');
  if (!note) {
    note = document.createElement('span');
    note.id = 'fatal-banner-note';
    const first = document.getElementById('fatal-banner-logs');
    if (first?.parentNode === banner) banner.insertBefore(note, first);
    else banner.append(note);
  }
  note.textContent = text;
}

async function openLogs(banner) {
  try {
    const res = await window.__TAURI__.core.invoke('open_app_dir', { kind: 'logs' });
    if (res?.ok !== false) return;
  } catch {
    // 越权 / 打开失败 / 桥同步抛：一样按失败说
  }
  let dir = '';
  try {
    const info = await window.__TAURI__.core.invoke('get_about_info');
    if (typeof info?.logsDir === 'string') dir = info.logsDir;
  } catch {
    // 取不到路径就只说失败
  }
  bannerNote(banner, dir ? `${LOGS_FAILED} Logs / 日志：${dir}` : LOGS_FAILED);
}

async function exportDiagnostics(banner) {
  let res;
  try {
    res = await window.__TAURI__.core.invoke('export_diagnostics');
  } catch {
    // 桥失败：按导出失败说
  }
  if (res?.ok && res.path) bannerNote(banner, `Diagnostics saved / 诊断包已导出：${res.path}`);
  else if (res?.error !== 'cancel') bannerNote(banner, DIAG_FAILED);
}

function addHostButton(banner, id, label, onClick) {
  if (document.getElementById(id)) return null;
  const button = document.createElement('button');
  button.type = 'button';
  button.id = id;
  button.className = 'btn secondary';
  button.textContent = label;
  button.addEventListener('click', () => onClick(banner));
  const dismiss = document.getElementById('fatal-banner-dismiss');
  if (dismiss?.parentNode === banner) banner.insertBefore(button, dismiss);
  else banner.append(button);
  return button;
}

function addHostButtons(banner) {
  if (overlayPackage || typeof window.__TAURI__?.core?.invoke !== 'function') return;
  const logs = addHostButton(
    banner,
    'fatal-banner-logs',
    'Open logs folder / 打开日志目录',
    openLogs,
  );
  logs?.style.setProperty('margin-left', 'auto');
  addHostButton(banner, 'fatal-banner-diag', 'Export diagnostics / 导出诊断', exportDiagnostics);
}

function bootFailed(err) {
  console.error('[hm-ui] boot failed', err);
  let detail = String(err?.message ?? err ?? '')
    .replace(/\s+/g, ' ')
    .trim();
  if (!detail) detail = 'Unknown error';
  try {
    const message = `[hm-ui] boot: ${detail}${err?.stack ? `\n${err.stack}` : ''}`.slice(0, 4000);
    window.__TAURI__?.core
      ?.invoke?.('renderer_log', { payload: { level: 'error', message } })
      ?.catch?.(() => {});
  } catch {
    // 日志通道本身失败不再上报
  }
  let banner = document.getElementById('fatal-banner');
  if (banner && !banner.classList.contains('hidden')) return;
  if (!banner) {
    banner = document.createElement('div');
    banner.id = 'fatal-banner';
    banner.className = 'banner err fatal fatal-banner';
    banner.setAttribute('role', 'alert');
    banner.style.cssText = FALLBACK_CSS;
    document.body.prepend(banner);
  }
  const shown = detail.length > 200 ? `${detail.slice(0, 199)}…` : detail;
  (document.getElementById('fatal-banner-text') ?? banner).textContent =
    `HearthMate failed to start: ${shown}. Restart the app; if this keeps happening, check the logs folder. ` +
    'HearthMate 界面启动失败，请重启应用；若持续出现，请查看日志目录。';
  // 写文案之后再加（新造的横幅文案直接写在外框上，先加的钮会被 textContent 冲掉）
  try {
    addHostButtons(banner);
  } catch {
    // 加钮失败不影响横幅本身
  }
  banner.classList.remove('hidden');
}

try {
  const t0 = performance.now();
  const { default: init } = await import(jsUrl);
  const svg = await icons;
  if (svg)
    document.body.insertAdjacentHTML(
      'afterbegin',
      svg.replace('style="display: none"', 'class="hidden"'),
    );
  await init({ module_or_path: wasmUrl });
  // 冷启动：取 JS 胶水 + 取 wasm + 编译实例化 + main() 同步部分（首帧数据是异步的，不含在内）；r13 起含等图标 sprite
  // 与注入它（与胶水 JS 并行取，通常先到；注入原先在 main() 之后异步做）
  window.__HM_BOOT__ = { initMs: performance.now() - t0 };
} catch (err) {
  bootFailed(err);
}
