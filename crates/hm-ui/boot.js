/* global document, performance, window, URL -- 浏览器模块脚本（trunk 拷进 dist，由 index.html 引用），不是 Node 脚本 */
// hm-ui 引导脚本：trunk 的 pattern_script（见 Trunk.toml）把默认的内联 <script type="module"> 换成
// <script type="module" src="boot.js" data-hm-boot data-js=… data-wasm=…>，这里按那两个属性加载
// wasm-bindgen 生成的 JS 胶水并初始化 wasm（CSP script-src 'self' 不放行内联脚本）。
const el = document.querySelector('script[data-hm-boot]');
const jsUrl = new URL(el?.dataset.js ?? './hm-ui.js', document.baseURI).href;
const wasmUrl = new URL(el?.dataset.wasm ?? './hm-ui_bg.wasm', document.baseURI);
const t0 = performance.now();
const { default: init } = await import(jsUrl);
await init({ module_or_path: wasmUrl });
// 冷启动：取 JS 胶水 + 取 wasm + 编译实例化 + main() 同步部分（首帧数据是异步的，不含在内）
window.__HM_BOOT__ = { initMs: performance.now() - t0 };
