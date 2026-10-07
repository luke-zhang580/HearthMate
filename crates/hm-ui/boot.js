/* global document, performance, window, URL, location -- 浏览器模块脚本（trunk 拷进 dist，由 index.html / overlay.html 引用），不是 Node 脚本 */
// hm-ui 引导脚本：trunk 的 pattern_script（见 Trunk.toml）把默认的内联 <script type="module"> 换成
// <script type="module" src="boot.js" data-hm-boot data-js=… data-wasm=…>，这里按那两个属性加载
// wasm-bindgen 生成的 JS 胶水并初始化 wasm（CSP script-src 'self' 不放行内联脚本）。
//
// 两个 wasm 包（README「结构」）：overlay.html 的标签带 data-entry="overlay"，直接载悬浮层包；index.html 的标签由
// trunk 注入（主窗包带 hash 的文件名），本页若要的是悬浮层 / 状态页 PoC 就改载悬浮层包——规则与
// src/boot.rs 的 Params::parse / Page::for_window 相同：URL 里有 `page` 参数（取最后一个）时只看它，
// overlay / status → 悬浮层包；没有时看 Tauri 窗口 label，存在且不是 main → 悬浮层包；其余主窗包。
// 悬浮层包的文件名固定（trunk 第二条 rel="rust" 链接的产物不加 hash），与主窗胶水 JS 同目录。
const el = document.querySelector('script[data-hm-boot]');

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

let jsUrl = new URL(el?.dataset.js ?? './hm-ui.js', document.baseURI).href;
let wasmUrl = new URL(el?.dataset.wasm ?? './hm-ui_bg.wasm', document.baseURI);
if (el?.dataset.entry !== 'overlay' && wantsOverlay()) {
  wasmUrl = new URL('hm-ui-overlay_bg.wasm', jsUrl);
  jsUrl = new URL('hm-ui-overlay.js', jsUrl).href;
}
const t0 = performance.now();
const { default: init } = await import(jsUrl);
await init({ module_or_path: wasmUrl });
// 冷启动：取 JS 胶水 + 取 wasm + 编译实例化 + main() 同步部分（首帧数据是异步的，不含在内）
window.__HM_BOOT__ = { initMs: performance.now() - t0 };
