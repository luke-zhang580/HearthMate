/**
 * 卡图地址与磁盘缓存键的渲染层纯函数实现（Rust 宿主的 `card-art` 协议按同一键口径落盘）。
 *
 * 回源链（{@link cardArtUpstreamUrls}）是渲染层唯一一份（IR-G3-10）：renderer `shared/dom.ts` 的
 * `<img>` 回退链与 cardPop 的品质卡直连都经它，URL 各段的拼法取 `overlay/pop.ts` 的三家 CDN
 * 格式化函数；与宿主 `hm_data::art::url::card_art_upstream_urls` 按
 * `src/shared/contract/vectors.ts` 的 `cardArtUpstreamUrls`（Rust 算的期望值）逐条对拍。
 *
 * 现状：渲染层每次渲染都直接指向 CDN（art.hearthstonejson.com / static.firestoneapp.com），
 * 同一张卡在牌库面板、对手面板、悬停浮窗里反复走网络；离线时整屏空白。
 * 本模块给出稳定的缓存键（cardId + 品质 + 语言 + 尺寸），宿主按键落盘到
 * userData/cards/art 并通过 `card-art` 自定义协议回给渲染层，未命中时由宿主回源。
 *
 * 注意：小图（tile）没有语言也没有品质维度，键里不带这两项——否则同一张小图会被
 * 按语言 × 品质缓存出 8 份。
 */

import { firestoneCardRenderUrl, hsArtRenderUrl, hsArtTileUrl } from './overlay/pop.js';

/** 卡图种类：列表行背景小图 / 整卡渲染图 */
type CardArtKind = 'tile' | 'render';

/** 品质：0 普通、1 金色、2 钻石、3 异画（与 overlay.firestonePremiumSuffix 同口径） */
type CardArtPremium = 0 | 1 | 2 | 3;

interface CardArtRequest {
  cardId: string;
  kind: CardArtKind;
  /** render 专用；tile 忽略 */
  premium?: number;
  /** render 专用；tile 忽略。HearthstoneJSON / Firestone 的语言码（zhCN / enUS） */
  locale?: string;
  /** render 专用像素宽；默认 256 */
  size?: number;
}

/** 自定义协议名：Rust 宿主 `register_uri_scheme_protocol` 注册，renderer 的 img-src CSP 需放行 */
export const CARD_ART_SCHEME = 'card-art';

/**
 * 卡图协议 URL 的**来源前缀**（含末尾分隔符），由宿主在启动时注入。
 *
 * 两种形态（差异表见 docs/rust/01-前端桥.md）：
 *   · Linux / macOS：`card-art://localhost/` —— wry 的自定义协议固定带 host；
 *   · Windows / Android：`http://card-art.localhost/` —— WebView2 不支持自定义 scheme，
 *     Tauri 把它降级成 `.localhost` 子域（tauri 2.11.5 `src/plugin.rs:632` 的文档，
 *     形态由 `window.__TAURI__.core.convertFileSrc(path, 'card-art')` 产出）。
 *
 * 两种形态下键都整段落在 pathname 上，Rust 侧 `register_uri_scheme_protocol`
 * 统一取 `request.uri().path()` 去掉前导 `/` 即缓存键，不必分平台判 host。
 */
const DEFAULT_ART_ORIGIN = `${CARD_ART_SCHEME}://localhost/`;
let artOrigin = DEFAULT_ART_ORIGIN;

/** 当前生效的来源前缀（未注入时为 Linux / macOS 形态，单测即走这一支）。 */
export function artScheme(): string {
  return artOrigin;
}

/**
 * 注入来源前缀。唯一调用点是 `src/renderer/src/shared/bridge.ts`（模块加载即注入）。
 * 传空串即复位为默认。
 */
export function setArtScheme(origin: string): void {
  artOrigin = origin || DEFAULT_ART_ORIGIN;
}

/** 允许的 render 尺寸；其余一律夹到 256，避免缓存键被任意数字撑爆 */
type CardArtSize = 256 | 512;

/** 允许的语言码（与 CardsDb.localeOf 同口径） */
type CardArtLocale = 'zhCN' | 'enUS';

/** cardId 白名单：HearthstoneJSON id 只含大小写字母、数字与下划线 */
const CARD_ID_RE = /^[A-Za-z0-9_]{1,64}$/;

function isValidCardArtId(cardId: string): boolean {
  return CARD_ID_RE.test(cardId);
}

function cardArtPremiumOf(premium: number | undefined): CardArtPremium {
  return premium === 1 || premium === 2 || premium === 3 ? premium : 0;
}

function cardArtLocaleOf(locale: string | undefined): CardArtLocale {
  return locale === 'enUS' ? 'enUS' : 'zhCN';
}

function cardArtSizeOf(size: number | undefined): CardArtSize {
  return size === 512 ? 512 : 256;
}

/** 品质后缀（Firestone CDN 文件名约定）；普通无后缀 */
function cardArtPremiumSuffix(premium: CardArtPremium): '' | '_golden' | '_diamond' | '_signature' {
  if (premium === 1) return '_golden';
  if (premium === 2) return '_diamond';
  if (premium === 3) return '_signature';
  return '';
}

/**
 * 归一化后的请求：所有派生值（键、URL、文件名）都只由它决定，
 * 调用方传什么脏参数都不会产生两个等价但不同的缓存键。
 */
export interface NormalizedCardArt {
  cardId: string;
  kind: CardArtKind;
  premium: CardArtPremium;
  locale: CardArtLocale;
  size: CardArtSize;
}

export function normalizeCardArt(req: CardArtRequest): NormalizedCardArt | undefined {
  const cardId = String(req.cardId ?? '').trim();
  if (!isValidCardArtId(cardId)) return undefined;
  const kind: CardArtKind = req.kind === 'tile' ? 'tile' : 'render';
  // tile 没有语言与品质维度：强制归一，否则同一张小图会被缓存出 8 份
  return {
    cardId,
    kind,
    premium: kind === 'tile' ? 0 : cardArtPremiumOf(req.premium),
    locale: kind === 'tile' ? 'zhCN' : cardArtLocaleOf(req.locale),
    size: kind === 'tile' ? 256 : cardArtSizeOf(req.size),
  };
}

/**
 * 缓存键 = 协议 URL 的路径部分，也是磁盘文件名的来源。
 * tile：`tile/<cardId>`；render：`render/<locale>/<size>/<cardId><品质后缀>`。
 */
export function cardArtCacheKey(art: NormalizedCardArt): string {
  if (art.kind === 'tile') return `tile/${art.cardId}`;
  return `render/${art.locale}/${art.size}/${art.cardId}${cardArtPremiumSuffix(art.premium)}`;
}

/**
 * 回源候选（按优先级）：tile 只有 HearthstoneJSON 小图；render 普通卡是 HearthstoneJSON 按请求尺寸
 * 的整卡图，品质卡先试 Firestone 的 512 / 256 品质渲染图，再退回 HearthstoneJSON 普图。
 * 宿主 `card-art` 协议未命中时按同一顺序回源（Rust `card_art_upstream_urls`），渲染层在协议那一档
 * 失败后接着试的也是这一串——两边不一致时，同一张图宿主取得到、渲染层回退取不到（或反过来）。
 * 例外（IR2-A-15）：宿主的品质键只收品质图、不落末档普图（`card_art::premium_only_upstream_urls`），
 * 渲染层据 404 接着试普通键（`renderer/shared/dom.cardArtPopUrls`）。
 */
export function cardArtUpstreamUrls(art: NormalizedCardArt): string[] {
  if (art.kind === 'tile') return [hsArtTileUrl(art.cardId)];
  const plain = hsArtRenderUrl(art.locale, art.cardId, `${art.size}x`);
  if (art.premium === 0) return [plain];
  return [
    firestoneCardRenderUrl(art.locale, art.cardId, { size: 512, premium: art.premium }),
    firestoneCardRenderUrl(art.locale, art.cardId, { size: 256, premium: art.premium }),
    plain,
  ];
}

/**
 * 渲染层用的卡图地址：`card-art://` 协议地址，主进程命中磁盘缓存即本地读，未命中才回源，
 * 离线也有图。参数非法返回空串——调用方据此跳过渲染，不要拼出半截 URL。
 *
 * IR-G3-10：此前还有一个 `direct: true` 直接给上游 CDN 地址的分支，全仓没有调用方，
 * 却是与宿主回源口径逐行对应的第三份副本；已删。要 CDN 直连的一律经 {@link cardArtUpstreamUrls}。
 */
export function cardArtUrl(req: CardArtRequest): string {
  const art = normalizeCardArt(req);
  if (!art) return '';
  return `${artScheme()}${cardArtCacheKey(art)}.png`;
}

/**
 * 背景图 CSS 值。双引号包裹的理由同 shared/overlay.hsArtTileCss：
 * encodeURIComponent 不转义 `(` `)` `'`，裸 url(...) 里一个 `)` 就能截断声明。
 */
export function cardArtCss(req: CardArtRequest): string {
  const url = cardArtUrl(req);
  return url ? `url("${url}")` : '';
}
