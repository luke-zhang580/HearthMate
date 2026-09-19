/**
 * 卡图地址与磁盘缓存键的**唯一纯函数实现**（主进程协议处理与渲染层共用）。
 *
 * 现状：渲染层每次渲染都直接指向 CDN（art.hearthstonejson.com / static.firestoneapp.com），
 * 同一张卡在牌库面板、对手面板、悬停浮窗里反复走网络；离线时整屏空白。
 * 本模块给出稳定的缓存键（cardId + 品质 + 语言 + 尺寸），主进程按键落盘到
 * userData/cards/art 并通过 `card-art://` 自定义协议回给渲染层，未命中时由主进程回源。
 *
 * 注意：小图（tile）没有语言也没有品质维度，键里不带这两项——否则同一张小图会被
 * 按语言 × 品质缓存出 8 份。
 */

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

/** 自定义协议名：主进程 protocol.handle 注册，renderer 的 img-src CSP 需放行 */
export const CARD_ART_SCHEME = 'card-art';

/**
 * 卡图协议 URL 的**来源前缀**（含末尾分隔符），由宿主在启动时注入。
 *
 * 三种形态（差异表见 docs/rust/01-前端桥.md）：
 *   · Electron：`card-art://` —— registerSchemesAsPrivileged({ standard: true }) 后
 *     `card-art://tile/X.png` 的首段 `tile` 落在 host 上，主进程按 `host + pathname` 还原键；
 *   · Tauri（Linux / macOS）：`card-art://localhost/` —— wry 的自定义协议固定带 host；
 *   · Tauri（Windows / Android）：`http://card-art.localhost/` —— WebView2 不支持自定义 scheme，
 *     Tauri 把它降级成 `.localhost` 子域（tauri 2.11.5 `src/plugin.rs:632` 的文档，
 *     形态由 `window.__TAURI__.core.convertFileSrc(path, 'card-art')` 产出）。
 *
 * 两种 Tauri 形态下键都整段落在 pathname 上，Rust 侧 `register_uri_scheme_protocol`
 * 统一取 `request.uri().path()` 去掉前导 `/` 即缓存键，不必分平台判 host。
 */
let artOrigin = `${CARD_ART_SCHEME}://`;

/** 当前生效的来源前缀（默认 Electron 形态）。 */
export function artScheme(): string {
  return artOrigin;
}

/**
 * 注入来源前缀。唯一调用点是 `src/renderer/src/shared/bridge.ts`（按宿主选桥的那一处）；
 * 主进程从不调用，因此 Electron 侧恒为默认值。传空串即复位为默认。
 */
export function setArtScheme(origin: string): void {
  artOrigin = origin || `${CARD_ART_SCHEME}://`;
}

/** 允许的 render 尺寸；其余一律夹到 256，避免缓存键被任意数字撑爆 */
const CARD_ART_SIZES = [256, 512] as const;

/** 允许的语言码（与 CardsDb.localeOf 同口径） */
const CARD_ART_LOCALES = ['zhCN', 'enUS'] as const;

/** cardId 白名单：HearthstoneJSON id 只含大小写字母、数字与下划线 */
const CARD_ID_RE = /^[A-Za-z0-9_]{1,64}$/;

function isValidCardArtId(cardId: string): boolean {
  return CARD_ID_RE.test(cardId);
}

function cardArtPremiumOf(premium: number | undefined): CardArtPremium {
  return premium === 1 || premium === 2 || premium === 3 ? premium : 0;
}

function cardArtLocaleOf(locale: string | undefined): (typeof CARD_ART_LOCALES)[number] {
  return locale === 'enUS' ? 'enUS' : 'zhCN';
}

function cardArtSizeOf(size: number | undefined): (typeof CARD_ART_SIZES)[number] {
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
  locale: (typeof CARD_ART_LOCALES)[number];
  size: (typeof CARD_ART_SIZES)[number];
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

/** 磁盘文件名：把键里的 `/` 压平，只保留白名单字符（键本身已受白名单约束） */
export function cardArtFileName(key: string): string {
  return `${key.replace(/\//g, '_')}.png`;
}

/** 反解协议 URL 的路径为请求；非法路径返回 undefined（协议处理器据此 400） */
export function parseCardArtKey(pathname: string): NormalizedCardArt | undefined {
  const parts = String(pathname ?? '')
    .replace(/^\/+/, '')
    .replace(/\.png$/i, '')
    .split('/');
  if (parts[0] === 'tile' && parts.length === 2) {
    return normalizeCardArt({ cardId: parts[1]!, kind: 'tile' });
  }
  if (parts[0] === 'render' && parts.length === 4) {
    const [, locale, sizeText, file] = parts as [string, string, string, string];
    if (!CARD_ART_LOCALES.includes(locale as (typeof CARD_ART_LOCALES)[number])) return undefined;
    const size = Number(sizeText);
    if (!CARD_ART_SIZES.includes(size as (typeof CARD_ART_SIZES)[number])) return undefined;
    for (const premium of [3, 2, 1] as const) {
      const suffix = cardArtPremiumSuffix(premium);
      if (file.endsWith(suffix)) {
        return normalizeCardArt({
          cardId: file.slice(0, -suffix.length),
          kind: 'render',
          premium,
          locale,
          size,
        });
      }
    }
    return normalizeCardArt({ cardId: file, kind: 'render', premium: 0, locale, size });
  }
  return undefined;
}

const HS_ART_TILE_BASE = 'https://art.hearthstonejson.com/v1/tiles/';
const HS_ART_RENDER_BASE = 'https://art.hearthstonejson.com/v1/render/latest/';
const FIRESTONE_CARD_RENDER_BASE = 'https://static.firestoneapp.com/cards/';

/**
 * 回源候选（按优先级）。品质卡先试 Firestone 的品质渲染图，再退回 HearthstoneJSON 普图——
 * 与渲染层现有的 bindImgSrcFallback 链同一口径，只是把「逐个试」搬到了主进程。
 */
export function cardArtUpstreamUrls(art: NormalizedCardArt): string[] {
  if (art.kind === 'tile') {
    return [`${HS_ART_TILE_BASE}${encodeURIComponent(art.cardId)}.png`];
  }
  const plain = `${HS_ART_RENDER_BASE}${art.locale}/${art.size}x/${encodeURIComponent(art.cardId)}.png`;
  const suffix = cardArtPremiumSuffix(art.premium);
  if (!suffix) return [plain];
  const premiumFile = `${encodeURIComponent(art.cardId)}${suffix}.png`;
  return [
    `${FIRESTONE_CARD_RENDER_BASE}${art.locale}/512/${premiumFile}`,
    `${FIRESTONE_CARD_RENDER_BASE}${art.locale}/256/${premiumFile}`,
    plain,
  ];
}

/**
 * 渲染层用的卡图地址。
 * - 默认给 `card-art://` 协议地址：主进程命中磁盘缓存即本地读，未命中才回源，离线也有图；
 * - `direct: true` 时直接给上游 CDN 地址（协议未注册、或调用方自己要做回退链时用）。
 * 参数非法返回空串——调用方据此跳过渲染，不要拼出半截 URL。
 */
export function cardArtUrl(req: CardArtRequest, opts?: { direct?: boolean }): string {
  const art = normalizeCardArt(req);
  if (!art) return '';
  if (opts?.direct) return cardArtUpstreamUrls(art)[0] ?? '';
  return `${artScheme()}${cardArtCacheKey(art)}.png`;
}

/**
 * 背景图 CSS 值。双引号包裹的理由同 shared/overlay.hsArtTileCss：
 * encodeURIComponent 不转义 `(` `)` `'`，裸 url(...) 里一个 `)` 就能截断声明。
 */
export function cardArtCss(req: CardArtRequest, opts?: { direct?: boolean }): string {
  const url = cardArtUrl(req, opts);
  return url ? `url("${url}")` : '';
}
