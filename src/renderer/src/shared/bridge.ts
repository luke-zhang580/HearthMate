/**
 * 宿主桥（Tauri shim）。
 *
 * 渲染层只在两个地方感知宿主：
 *   ① `app.ts` / `overlay.ts` 顶部取 `api` 的那一行 —— `initMainBridge()` / `initOverlayBridge()`；
 *   ② 两处 URL 生成注入点 —— 卡图协议前缀（`shared/cardArt.artScheme`）与皮肤底图
 *      （`skin.ts` 的 `--hm-panel-image`，见 `hostBgImageCss`）。
 * 其余业务代码一律不 import 本模块。
 *
 * 判据是 `window.__TAURI__`（`tauri.conf.json` 的 `app.withGlobalTauri: true` 注入）。缺失即配置错，
 * 取桥时（`tauri/api.ts` 的 `requireTauri`）直接抛而不是静默空跑；Electron 的 `window.api` 回退随 TS 主进程归档到
 * `archive/electron-ts` 一并删除。单测（happy-dom，无宿主）只会走到②，那里无宿主时原样返回。
 *
 * 前端桥的约定见 `docs/rust/01-前端桥.md`。
 */
import { CARD_ART_SCHEME, setArtScheme } from '../../../shared/cardArt.js';
import {
  createTauriMainApi,
  createTauriOverlayApi,
  tauriGlobal,
  type TauriGlobal,
} from '../tauri/api.js';

/** 本窗口的 Tauri 全局面；只有无宿主的单测环境为 undefined。模块加载即定，运行期不变。 */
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

/** 主窗口桥：`tauri/api.ts` 的 shim（无 `__TAURI__` 时由 shim 抛错）。 */
export function initMainBridge(): MainApi {
  return createTauriMainApi(TAURI);
}

/** 悬浮层 / 独立面板窗口桥：同上，暴露面收敛到 OverlayApi。 */
export function initOverlayBridge(): OverlayApi {
  return createTauriOverlayApi(TAURI);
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
 * 小体积 `data:`。Tauri 的 webview **不允许** `file://`（WebView2 / WebKitGTK 都按跨源拦截），
 * 必须换成 `convertFileSrc()` 给出的资产协议地址。`data:` 与 `asset:` 原样放行；
 * 无宿主（单测）时整值原样返回。
 */
export function hostBgImageCss(value: string): string {
  const m = /^url\("(.*)"\)$/.exec(value.trim());
  const src = m?.[1];
  if (!src) return value;
  // 内置纹理（D2-26）：`asset:<名>` 是 skin JSON 里的不透明引用，随包放在 renderer/assets/skins/，
  // 映射成与页面同源的绝对地址（写进自定义属性的相对 url() 按谁解析各引擎不一，绝对地址最稳）。
  // 与宿主无关：Tauri 的 frontendDist 与本地静态页都能取到；此前两边都解析不到，一选就回退纯色。
  const asset = /^asset:([A-Za-z0-9._-]{1,64})$/.exec(src);
  if (asset && typeof document !== 'undefined') {
    return `url("${new URL(`assets/skins/${asset[1]}`, document.baseURI).href}")`;
  }
  if (!TAURI || !src.startsWith('file://')) return value;
  return `url("${TAURI.core.convertFileSrc(filePathFromFileUrl(src))}")`;
}
