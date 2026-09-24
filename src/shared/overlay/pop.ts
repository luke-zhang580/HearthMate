/**
 * 卡牌弹层与生成池浏览器：落位、分页、筛选、卡图 URL、关联卡收纳。
 * 卡图 URL 三家（HSJSON tile / HSJSON render / Firestone）的格式化函数都在这里，改 CSP 时一并看；
 * 回退链的组合顺序只在 shared/cardArt.cardArtUpstreamUrls 一处（与宿主 Rust 回源对拍，IR-G3-10），
 * 别在调用方再按品质手拼一串。
 */
import { stripSetPrefix } from '../cardId.js';

/** state.lang → 卡图 CDN 路径段。缺省/非 en-US 用 zhCN（与 CardsDb.localeOf 的非中文→enUS 不同） */
export function overlayArtLocale(lang: string | undefined): string {
  return lang === 'en-US' ? 'enUS' : 'zhCN';
}

/** 品质标记：1/缺省 ★，2 ◆，3 ✦ */
export function qualityGlyph(premium: number): string {
  if (premium === 2) return '◆';
  if (premium === 3) return '✦';
  return '★';
}

const GEN_POOL_HEADING_KEYS: Record<string, string> = {
  deck: 'pop.genPoolDeck',
  hand: 'pop.genPoolHand',
  died: 'pop.genPoolDied',
  oppDied: 'pop.genPoolOppDied',
  oppDeck: 'pop.genPoolOppDeck',
  oppClass: 'pop.genPoolOppClass',
  played: 'pop.genPoolPlayed',
  oppPlayed: 'pop.genPoolOppPlayed',
  discarded: 'pop.genPoolDiscarded',
};

export function genPoolHeadingKey(poolSource: string | undefined): string {
  return (poolSource && GEN_POOL_HEADING_KEYS[poolSource]) || 'pop.genPool';
}

/**
 * 空池文案按来源分（IR-A2-07）：对局内来源（牌库 / 手牌 / 阵亡 / 已打出 / 弃牌）的空池说的是
 * 「本局还没有」，不能退回收藏池那句「当前格式下没有符合条件的可收藏牌」。
 * collectible / oppClass 走缺省那句：对手职业未知时 Rust 侧整块隐藏（C-09），
 * 能显示出来的 oppClass 空池只可能是「该职业下没有符合条件的牌」。
 */
const GEN_POOL_EMPTY_KEYS: Record<string, string> = {
  deck: 'pop.genPoolDeckEmpty',
  hand: 'pop.genPoolHandEmpty',
  died: 'pop.genPoolDiedEmpty',
  oppDied: 'pop.genPoolOppDiedEmpty',
  oppDeck: 'pop.genPoolNeedOppDeck',
  played: 'pop.genPoolPlayedEmpty',
  oppPlayed: 'pop.genPoolOppPlayedEmpty',
  discarded: 'pop.genPoolDiscardedEmpty',
};

export function genPoolEmptyKey(poolSource: string | undefined): string {
  return (poolSource && GEN_POOL_EMPTY_KEYS[poolSource]) || 'pop.genPoolEmpty';
}

const ORACLE_POP_DEFAULT = {
  title: 'pop.oracle',
  empty: 'pop.oracleEmpty',
  unknown: 'pop.oracleUnknown',
};

const ORACLE_POP_KEYS: Record<string, { title: string; empty: string; unknown: string }> = {
  mixtape: {
    title: 'pop.oracleMixtape',
    empty: 'pop.oracleMixtapeEmpty',
    unknown: 'pop.oracleMixtapeUnknown',
  },
  held3: { title: 'pop.oracleHeld', empty: 'pop.oracleHeldEmpty', unknown: 'pop.oracleIdUnknown' },
  fizzle: {
    title: 'pop.oracleFizzle',
    empty: 'pop.oracleFizzleEmpty',
    unknown: 'pop.oracleIdUnknown',
  },
  macaw: {
    title: 'pop.oracleMacaw',
    empty: 'pop.oracleMacawEmpty',
    unknown: 'pop.oracleIdUnknown',
  },
};

/** tess / 缺省走通用 Oracle 键；其余按 kind 分标题/空态/未知 */
export function oraclePopKeys(kind?: string): { title: string; empty: string; unknown: string } {
  return (kind && ORACLE_POP_KEYS[kind]) || ORACLE_POP_DEFAULT;
}

/** 卡牌弹窗坐标：overlay 优先左侧，主窗优先右侧；都夹进视口边距 8 */
export function cardPopPosition(opts: {
  prefer: 'left' | 'right';
  anchorLeft: number;
  anchorRight: number;
  anchorTop: number;
  popW: number;
  popH: number;
  innerW: number;
  innerH: number;
  gap?: number;
  margin?: number;
}): { x: number; y: number } {
  const gap = opts.gap ?? 10;
  const margin = opts.margin ?? 8;
  let x = opts.prefer === 'left' ? opts.anchorLeft - opts.popW - gap : opts.anchorRight + gap;
  if (opts.prefer === 'left') {
    if (x < margin) x = opts.anchorRight + gap;
    if (x + opts.popW > opts.innerW - margin)
      x = Math.max(margin, opts.innerW - opts.popW - margin);
  } else {
    if (x + opts.popW > opts.innerW - margin) x = opts.anchorLeft - opts.popW - gap;
    if (x < margin) x = Math.max(margin, opts.innerW - opts.popW - margin);
  }
  let y = opts.anchorTop;
  if (y + opts.popH > opts.innerH - margin) y = Math.max(margin, opts.innerH - opts.popH - margin);
  if (y < margin) y = margin;
  return { x, y };
}

/** 弹窗超高时按行估算：删 needRows 行后保留 keepItems 张 */
export function fitPopKeepItems(opts: {
  items: number;
  cols: number;
  overflow: number;
  rowH: number;
}): { needRows: number; keepItems: number } {
  const rows = Math.ceil(opts.items / opts.cols);
  const needRows = Math.min(rows, Math.ceil(opts.overflow / opts.rowH));
  const keepItems = Math.max(0, Math.min(opts.items, (rows - needRows) * opts.cols));
  return { needRows, keepItems };
}

/** 弹窗相关卡上限 / 生成池每页（overlay 与主窗同口径） */
export const POP_REL_MAX = 16;

export const GEN_PAGE = 16;

/** 收藏式完整卡面网格：最多 4 列，对齐官服收藏相关卡 */
const POP_REL_GALLERY_MAX_COLS = 4;

export function popRelGalleryCols(count: number, maxCols = POP_REL_GALLERY_MAX_COLS): number {
  if (count <= 0) return 1;
  return Math.min(maxCols, count);
}

export function genPoolPageCount(shown: number, pageSize = GEN_PAGE): number {
  return Math.max(1, Math.ceil(shown / pageSize));
}

export function genPoolPageSlice<T>(shown: readonly T[], page: number, pageSize = GEN_PAGE): T[] {
  return shown.slice(page * pageSize, page * pageSize + pageSize);
}

const HS_ART_TILE_BASE = 'https://art.hearthstonejson.com/v1/tiles/';

export function hsArtTileUrl(cardId: string): string {
  return `${HS_ART_TILE_BASE}${encodeURIComponent(cardId)}.png`;
}

/**
 * 背景图 CSS 值。双引号包裹：encodeURIComponent 不转义 `(` `)` `'` `!` `*`，
 * 裸 url(...) 里一个 `)` 就能截断声明（R-24；`"` 会被 encodeURIComponent 编成 %22，包裹安全）。
 */
export function hsArtTileCss(cardId: string): string {
  return `url("${hsArtTileUrl(cardId)}")`;
}

const HS_ART_RENDER_BASE = 'https://art.hearthstonejson.com/v1/render/latest/';

export function hsArtRenderUrl(locale: string, cardId: string, size = '256x'): string {
  return `${HS_ART_RENDER_BASE}${locale}/${size}/${encodeURIComponent(cardId)}.png`;
}

/** Firestone 整卡渲染 CDN（含 _golden / _diamond / _signature） */
const FIRESTONE_CARD_RENDER_BASE = 'https://static.firestoneapp.com/cards/';

export function firestonePremiumSuffix(premium: number): 'golden' | 'diamond' | 'signature' | null {
  if (premium === 1) return 'golden';
  if (premium === 2) return 'diamond';
  if (premium === 3) return 'signature';
  return null;
}

export function firestoneCardRenderUrl(
  locale: string,
  cardId: string,
  opts?: { size?: 256 | 512; premium?: number },
): string {
  const size = opts?.size ?? 512;
  const suf = opts?.premium != null ? firestonePremiumSuffix(opts.premium) : null;
  const file = suf
    ? `${encodeURIComponent(cardId)}_${suf}.png`
    : `${encodeURIComponent(cardId)}.png`;
  return `${FIRESTONE_CARD_RENDER_BASE}${locale}/${size}/${file}`;
}

export function genPoolQueryMatch(name: string, cardId: string, query: string): boolean {
  const q = query.toLowerCase();
  return name.toLowerCase().includes(q) || cardId.toLowerCase().includes(q);
}

export function genPoolCostKey(cost: number): string {
  return String(Math.max(0, Math.floor(cost)));
}

export function genPoolStatMatch(value: number | undefined, selected: string): boolean {
  if (selected === '6+') return (value ?? -1) >= 6;
  return String(value ?? '') === selected;
}

export function genPoolPageClamp(page: number, shown: number, pageSize = GEN_PAGE): number {
  const pages = genPoolPageCount(shown, pageSize);
  if (page >= pages) return pages - 1;
  if (page < 0) return 0;
  return page;
}

export function dynamicEmptyOk(kind?: string, unknownCount?: number): boolean {
  return (
    kind === 'drawpool' ||
    kind === 'oracle' ||
    kind === 'genpool' ||
    !!(unknownCount && unknownCount > 0)
  );
}

export function relatedHiddenCount(
  total: number,
  shownParents: number,
  shownTokens: number,
): number {
  return total - shownParents - shownTokens;
}

/**
 * 生成池浏览器是否渲染搜索框（P2-24）。
 *
 * 全屏悬浮层窗口建在 `focusable:false`（Windows WS_EX_NOACTIVATE）上，永远拿不到键盘焦点：
 * 输入框能点出光标却一个字符也收不到，按键全被送进炉石本体。
 * 独立面板窗口（?panel=…）没有该限制，照常给搜索框。费用/属性 chip 与翻页是纯点击，两处都保留。
 */
export function genPoolSearchEnabled(soloPanel: string | null | undefined): boolean {
  return !!soloPanel;
}

/** O-15：「还有 N 张」累计——二次裁剪时不得用小数覆盖 */
export function fitMoreTotal(prevShown: number | undefined | null, trimmedNow: number): number {
  const prev = typeof prevShown === 'number' && Number.isFinite(prevShown) ? prevShown : 0;
  return Math.max(0, prev) + Math.max(0, trimmedNow);
}

/**
 * O-15：生成池仍超高时一次算出卡图 max-height（vh）：按超出像素直接减，
 * 6vh 步进向下取整，下限 16vh；不再在 while 里逐步减并反复读 offsetHeight。
 */
export function popArtMaxHeightVh(opts: {
  overPx: number;
  artPx: number;
  innerH: number;
  startVh?: number;
  minVh?: number;
  step?: number;
}): number {
  const start = opts.startVh ?? 52;
  const min = opts.minVh ?? 16;
  const step = opts.step ?? 6;
  if (opts.overPx <= 0 || opts.innerH <= 0 || opts.artPx <= 0) return start;
  const targetPx = opts.artPx - opts.overPx;
  const rawVh = (targetPx / opts.innerH) * 100;
  const stepped = Math.floor(rawVh / step) * step;
  return Math.max(min, Math.min(start, stepped));
}

/**
 * O-15：估算误差校正轮——按一次测量的超出像素与行高算出还要删的行数（≤ maxRows），
 * 不在 while 里每删一行读一次 offsetHeight。
 */
export function fitPopExtraRows(overPx: number, rowH: number, maxRows = 8): number {
  if (overPx <= 0 || rowH <= 0) return 0;
  return Math.max(0, Math.min(maxRows, Math.ceil(overPx / rowH)));
}

/**
 * O-13 / O-21：悬停协同高亮键集合（CORE_/VAN_ 归一）。
 * 渲染层只缓存这个 Set，不再长期持有整份 CardDetailVM；DOM 重建后按 Set 重涂。
 */
export function synergyKeySet(
  cardId: string,
  det: {
    related: readonly { cardId: string }[];
    parents: readonly { cardId: string }[];
    dynamic?: { cards?: readonly { cardId: string }[] } | null;
  },
  possibleIds: string,
): Set<string> {
  const ids = new Set<string>([stripSetPrefix(cardId)]);
  for (const c of det.related) ids.add(stripSetPrefix(c.cardId));
  for (const c of det.parents) ids.add(stripSetPrefix(c.cardId));
  for (const c of det.dynamic?.cards ?? []) ids.add(stripSetPrefix(c.cardId));
  for (const id of possibleIds.split(',')) {
    if (id) ids.add(stripSetPrefix(id));
  }
  return ids;
}

/** 某个 [data-card-id] 元素是否应带 .synergy（与 applyDeckSynergy 同口径） */
export function synergyLinked(opts: {
  elCardId: string | undefined;
  elPossibleIds: string | undefined;
  hoverKey: string;
  keys: ReadonlySet<string>;
  includeSelf: boolean;
}): boolean {
  if (!opts.elCardId) return false;
  const selfKey = stripSetPrefix(opts.elCardId);
  const selfOk = opts.includeSelf || selfKey !== opts.hoverKey;
  if (opts.keys.has(selfKey) && selfOk) return true;
  const poolKeys = (opts.elPossibleIds ?? '').split(',').filter(Boolean);
  return poolKeys.some((k) => stripSetPrefix(k) === opts.hoverKey);
}
