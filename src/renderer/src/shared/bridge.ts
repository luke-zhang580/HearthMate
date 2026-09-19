/**
 * 宿主桥选择（Electron preload / Tauri shim 二选一）。
 *
 * 渲染层只在两个地方感知宿主：
 *   ① `app.ts` / `overlay.ts` 顶部取 `api` 的那一行 —— 改成 `initMainBridge()` / `initOverlayBridge()`；
 *   ② 两处 URL 生成注入点 —— 卡图协议前缀（`shared/cardArt.artScheme`）与皮肤底图
 *      （`skin.ts` 的 `--hm-panel-image`，见 `hostBgImageCss`）。
 * 其余业务代码一律不 import 本模块，也看不出自己跑在哪个宿主上。
 *
 * 判据是 `window.__TAURI__` 是否存在（`tauri.conf.json` 的 `app.withGlobalTauri: true` 注入）。
 * Electron 侧 preload 注入 `window.api`，两者互斥；都没有就是配置错，直接抛而不是静默空跑。
 *
 * 宿主差异表见 `docs/rust/01-前端桥.md`。
 */
import { CARD_ART_SCHEME, setArtScheme } from '../../../shared/cardArt.js';
import {
  createTauriMainApi,
  createTauriOverlayApi,
  tauriGlobal,
  type TauriGlobal,
} from '../tauri/api.js';

/** 本窗口的 Tauri 全局面；非 Tauri 宿主为 undefined。模块加载即定，运行期不变。 */
const TAURI: TauriGlobal | undefined = tauriGlobal();

/**
 * 卡图协议前缀注入（模块加载即生效，早于任何一次 `cardArtUrl()` 调用）。
 *
 * `convertFileSrc('', 'card-art')` 产出的正是当前平台该协议的**根 URL**：
 * Windows / Android `http://card-art.localhost/`，其余 `card-art://localhost/`
 * （tauri 2.11.5 `scripts/core.js:13-20`）。缓存键整段拼在其后，
 * Rust 侧 `register_uri_scheme_protocol("card-art")` 取 `uri().path()` 去掉前导 `/` 即得键。
 */
if (TAURI) setArtScheme(TAURI.core.convertFileSrc('', CARD_ART_SCHEME));

/** 本窗口是否跑在 Tauri 宿主下。 */
export function isTauriHost(): boolean {
  return TAURI !== undefined;
}

/** 主窗口桥：Tauri 下是 shim，Electron 下是 preload.ts 注入的 `window.api`。 */
export function initMainBridge(): MainApi {
  if (TAURI) return createTauriMainApi(TAURI);
  const api = (window as Window & { api?: MainApi | OverlayApi }).api;
  if (!api) throw new Error('window.api 缺失：preload 未注入，且本窗口也不是 Tauri 宿主');
  return api as MainApi;
}

/** 悬浮层 / 独立面板窗口桥：同上，暴露面收敛到 OverlayApi。 */
export function initOverlayBridge(): OverlayApi {
  if (TAURI) return createTauriOverlayApi(TAURI);
  const api = (window as Window & { api?: MainApi | OverlayApi }).api;
  if (!api) throw new Error('window.api 缺失：preload-overlay 未注入，且本窗口也不是 Tauri 宿主');
  return api as OverlayApi;
}

/**
 * `file:///…` → 可被 Tauri 资产协议取用的路径。
 *
 * `convertFileSrc` 收的是**文件系统路径**而不是 file URL（Rust 侧 `protocol/asset.rs`
 * 对 `uri().path()` 做一次百分号解码后直接 `File::open`），所以要先把 file URL 还原：
 * 去掉 `file://` 前缀、去掉 Windows 盘符前那个多余的 `/`、再百分号解码。
 * 正斜杠在 Windows 上同样可以打开，无需转成反斜杠。
 */
function filePathFromFileUrl(url: string): string {
  let path = url.slice('file://'.length);
  // `file:///C:/x` → `/C:/x` → `C:/x`
  if (/^\/[A-Za-z]:/.test(path)) path = path.slice(1);
  try {
    return decodeURIComponent(path);
  } catch {
    // 非法百分号序列：原样交出去，让资产协议自己 404，不在这里抛
    return path;
  }
}

/**
 * 皮肤底图的 `--hm-panel-image` 值按宿主改写。
 *
 * `shared/skin.skinToCssVars` 产出的恒是 `none` 或 `url("<src>")`，其中 `<src>` 只有三种：
 * 内置纹理 `asset:xxx.jpg`、用户选图 `file://…`（主进程复制进 userData/skins 后回的地址）、
 * 小体积 `data:`。Electron 下三者都能直接用；Tauri 的 webview **不允许** `file://`
 * （WebView2 / WebKitGTK 都按跨源拦截），必须换成 `convertFileSrc()` 给出的资产协议地址。
 * `data:` 与 `asset:` 原样放行。
 */
export function hostBgImageCss(value: string): string {
  if (!TAURI) return value;
  const m = /^url\("(.*)"\)$/.exec(value.trim());
  const src = m?.[1];
  if (!src || !src.startsWith('file://')) return value;
  return `url("${TAURI.core.convertFileSrc(filePathFromFileUrl(src))}")`;
}
