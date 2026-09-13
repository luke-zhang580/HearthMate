/**
 * 卡牌行构建（app.ts 的 mkDeckRow 与 overlay.ts 的 mkRow 共用核心）。
 *
 * 槽位按 FINAL-SPEC v1.1 §6.3 固定：
 *   `[.shade][.gem][.name][.marks][.cnt][.pct]`
 * 语义五通道（§6.5）在此落位：
 *   ① 关联 `.linked`（CSS 出左缘 2px accent 线）
 *   ② 品质 `.q-1/2/3`（宝石 2px 内环 + marks 槽同色图标）
 *   ③ 费用变化 `.cost-down / .cost-up`（宝石数字色 + 角标，宝石底不换色）
 *   ④ 不可用 `.depleted / .excluded / .guessSeen`；概率不可靠 `.pct.unreliable`
 *   ⑤ 焦点 `.arena-offer-best`（+ `.cnt.best`）
 * 来源标记一律走 `.marks` 槽的 14px 单色图标（§6.3），不再用行边框、也不用字符图形。
 *
 * 两窗口差异经 CardRowStyle 注入：行根 class（deck-row / row）与
 * 品质卡名 tooltip 文案（deck.nameWithQuality / overlay.premiumName）。
 */

import { t } from './i18n.js';
import { hsArtTileCss, type TileLazyLoader } from './dom.js';
import { setTip } from '../ui/tip.js';
import { qualityGlyph } from '../../../shared/overlay.js';

const SVG_NS = 'http://www.w3.org/2000/svg';

/**
 * `<svg class="ic"><use href="#i-x"></use></svg>`（§0.1 #4：图标一律造 SVG 元素，
 * 不拼 innerHTML、不用 emoji / Unicode 字符）。`cls` 可带尺寸档（'ic sm' / 'ic xs'）。
 * 放在本模块是因为卡牌行 / 卡牌弹层 / 战棋面板三处共用同一份，且都归本组维护。
 */
export function svgIcon(id: string, cls = 'ic'): SVGSVGElement {
  const svg = document.createElementNS(SVG_NS, 'svg');
  svg.setAttribute('class', cls);
  svg.setAttribute('aria-hidden', 'true');
  const use = document.createElementNS(SVG_NS, 'use');
  use.setAttribute('href', `#${id}`);
  svg.append(use);
  return svg;
}

/** 数据语义形状（§3.8）：▲▼●?○ 由 CSS `.shape::after` 生成，TS 只加类 */
export type ShapeTone = 'good' | 'bad' | 'neutral' | 'unknown' | 'sample';
export function shapeMark(tone: ShapeTone, cls = ''): HTMLElement {
  const el = document.createElement('span');
  el.className = `shape ${tone}${cls ? ` ${cls}` : ''}`;
  el.setAttribute('aria-hidden', 'true');
  return el;
}

/** 品质标记：1/缺省 ★，2 ◆，3 ✦。单源：src/shared/overlay.qualityGlyph（R-14） */
export const QUALITY_GLYPH: Readonly<Record<number, string>> = {
  1: qualityGlyph(1),
  2: qualityGlyph(2),
  3: qualityGlyph(3),
};

/**
 * 品质 → marks 槽图标（§3.3）。金卡 `i-star-f` / 钻石 `i-diamond-f` / 异画 `i-brush-f`；
 * 异画与「生成」`i-sparkle` 彻底分离。字符版 QUALITY_GLYPH 只留给非 DOM 场合。
 */
export const QUALITY_ICON: Readonly<Record<1 | 2 | 3, string>> = {
  1: 'i-star-f',
  2: 'i-diamond-f',
  3: 'i-brush-f',
};

/**
 * rarity 拼 className 白名单（评审 2.3 残余项，纵深防御）：
 * 仅已知稀有度进 class，未知值不拼接（fail-close，不产生任意 class 名）。
 */
const RARITY_CLASS: ReadonlySet<string> = new Set(['FREE', 'COMMON', 'RARE', 'EPIC', 'LEGENDARY']);

/** rarity → ' r-XXX' class 片段；不在白名单返回空串 */
export function rarityClass(rarity?: string): string {
  return rarity && RARITY_CLASS.has(rarity) ? ` r-${rarity}` : '';
}

/** premium 白名单：仅 1/2/3 为有效品质档，其余（含 NaN/越界）按普通卡处理 */
export function premiumTier(premium?: number): 0 | 1 | 2 | 3 {
  return premium === 1 || premium === 2 || premium === 3 ? premium : 0;
}

/** 留 / 换 / 中三态（§3.5）；`none` = 无数据 */
export type MullTone = 'keep' | 'swap' | 'mid' | 'none';

/**
 * 调度阈值单源（§3.5）：≥.55 留 / ≤.45 换 / 其余 中。主窗与悬浮层同一份。
 * 入参可以是 0–1 的比率，也可以是 0–100 的百分数（>1 视为百分数）。
 */
export function mullTone(keepRate: number): MullTone {
  if (!Number.isFinite(keepRate)) return 'none';
  const rate = keepRate > 1 ? keepRate / 100 : keepRate;
  if (rate >= 0.55) return 'keep';
  if (rate <= 0.45) return 'swap';
  return 'mid';
}

/** 既有调用方的 high/mid/low 口径 → §3.5 的 keep/swap/mid（同一阈值，只是命名） */
const LEGACY_MULL_TONE: Readonly<Record<'high' | 'mid' | 'low' | 'none', MullTone>> = {
  high: 'keep',
  mid: 'mid',
  low: 'swap',
  none: 'none',
};

const MULL_LABEL_KEY: Readonly<Record<MullTone, string>> = {
  keep: 'overlay.mullAdvKeep',
  swap: 'overlay.mullAdvSwap',
  mid: 'overlay.mullAdvMid',
  none: 'overlay.mullNoData',
};

const MULL_SHAPE: Readonly<Record<MullTone, ShapeTone>> = {
  keep: 'good',
  swap: 'bad',
  mid: 'neutral',
  none: 'unknown',
};

/** `.marks` 槽里的一枚 14px 图标（§6.3；最多 2 枚，其余进「+n」） */
export interface RowMark {
  /** icons.svg 里存在的 symbol id（如 i-sparkle / i-gift / i-forge / i-steal / i-buff / i-link） */
  id: string;
  /** 品质档：只有品质图标用 `--hm-q-*` 三色，其余一律单色 `--hm-mark` */
  quality?: 1 | 2 | 3;
  /** 悬停说明（走 setTip，不写 .title） */
  label?: string;
}

export interface CardRowOpts {
  cost: number;
  name: string;
  right: string;
  pct?: string;
  /** pct 附加 class（如竞技场胜率着色；主窗用） */
  pctClass?: string;
  /** pct 悬停提示（悬浮层用） */
  pctTitle?: string;
  /** 通道 ④：概率不可靠 → `.pct.unreliable`（CSS 出「≤」前缀，34px 槽位不塌） */
  pctUnreliable?: boolean;
  cardId?: string;
  rarity?: string;
  depleted?: boolean;
  premium?: number;
  /** 通道 ①：关联 / 已知 → 左缘 2px accent 线 + `i-link` 标记 */
  linked?: boolean;
  /** 通道 ④：奥秘已排除（淡化 + 灰度 + 删除线） */
  excluded?: boolean;
  /** 通道 ④：对手牌库推算「已见」 */
  guessSeen?: boolean;
  /** 通道 ⑤：焦点行（推荐）→ 1px ok 外框 + `.cnt.best` 胶囊 */
  best?: boolean;
  /** 通道 ③：费用变化 → 宝石数字色 + 6px 角标（宝石底不换色） */
  costDelta?: 'down' | 'up';
  /** `.cnt` 是不确定上界「≤2」（`--hm-text-2`，不用 warn 字） */
  cntUpper?: boolean;
  /** marks 槽来源标记；品质 / 关联由本模块按优先级自动前置（品质 > 关联 > 来源） */
  marks?: readonly RowMark[];
  /** 调度期留牌率（如 61%）；有值才渲染 `.mull-pill`（悬浮层用） */
  mullKeepBadge?: string;
  mullKeepTitle?: string;
  /** high≥55 / mid / low≤45（口径单源 mullTone） */
  mullKeepTone?: 'high' | 'mid' | 'low' | 'none';
}

export interface CardRowStyle {
  /** 行根 class：主窗 'deck-row'，悬浮层 'row' */
  rowClass: string;
  /** 品质卡的 name tooltip 文案（两窗口 i18n key 不同） */
  premiumNameTitle: (name: string, qualityLabel: string) => string;
}

/** marks 槽：最多 2 枚 14px 图标，超出的合成「+n」（§6.3） */
function buildMarks(marks: readonly RowMark[]): HTMLElement {
  const host = document.createElement('div');
  host.className = 'marks';
  const shown = marks.slice(0, 2);
  for (const m of shown) {
    const cls = m.quality ? `ic q q-${m.quality}` : 'ic';
    const svg = svgIcon(m.id, cls);
    if (m.label) setTip(svg, m.label);
    host.append(svg);
  }
  if (marks.length > shown.length) {
    const more = document.createElement('span');
    more.className = 'more';
    more.textContent = `+${marks.length - shown.length}`;
    setTip(
      more,
      marks
        .slice(shown.length)
        .map((m) => m.label)
        .filter(Boolean)
        .join(' · '),
    );
    host.append(more);
  }
  return host;
}

/** 留 / 换 / 中胶囊（§3.5）：留牌率 tabular 34px 在左，胶囊占 pct 槽 */
function appendMullPill(row: HTMLElement, opts: CardRowOpts): void {
  const tone = LEGACY_MULL_TONE[opts.mullKeepTone ?? 'mid'];
  row.classList.add('mull-row');
  const rate = document.createElement('div');
  rate.className = 'keep-rate';
  rate.textContent = opts.mullKeepBadge ?? '';
  const pill = document.createElement('div');
  pill.className = `mull-pill ${tone}`;
  const label = document.createElement('span');
  label.textContent = t(MULL_LABEL_KEY[tone]);
  pill.append(label, shapeMark(MULL_SHAPE[tone]));
  if (opts.mullKeepTitle) {
    setTip(pill, opts.mullKeepTitle);
    setTip(rate, opts.mullKeepTitle);
  }
  row.append(rate, pill);
}

/**
 * 构建一行卡牌条。lazyTiles 传入时卡图背景走懒加载（进入视口再回填），
 * 缺省保持原同步写入行为。
 */
export function buildCardRow(
  style: CardRowStyle,
  opts: CardRowOpts,
  lazyTiles?: TileLazyLoader | null,
): HTMLElement {
  const row = document.createElement('div');
  row.className = style.rowClass;
  // 通道 ④ / ⑤ / ①：行级语义类（CSS 各出一处表现，互不叠加装饰框）
  if (opts.depleted) row.classList.add('depleted');
  if (opts.excluded) row.classList.add('excluded');
  if (opts.guessSeen) row.classList.add('guessSeen');
  if (opts.linked) row.classList.add('linked');
  if (opts.best) row.classList.add('arena-offer-best');
  if (opts.cardId) {
    row.dataset.cardId = opts.cardId;
    if (lazyTiles) lazyTiles.prepare(row, opts.cardId);
    else row.style.backgroundImage = hsArtTileCss(opts.cardId);
  }
  const shade = document.createElement('div');
  shade.className = 'shade';
  // 品质标识（1 金色 / 2 钻石 / 3 异画）；白名单外一律按普通卡
  const p = premiumTier(opts.premium);
  const gem = document.createElement('div');
  gem.className =
    'gem' +
    rarityClass(opts.rarity) +
    (p > 0 ? ` q-${p}` : '') +
    (opts.costDelta === 'down' ? ' cost-down' : opts.costDelta === 'up' ? ' cost-up' : '');
  gem.textContent = String(opts.cost);
  const name = document.createElement('div');
  name.className = 'name';
  // 文案进内层 <span>：浅色皮肤下 CSS 只给这层加 --hm-tile-text-bg 底衬（§6.3）
  const nameLabel = document.createElement('span');
  nameLabel.textContent = opts.name;
  name.append(nameLabel);
  setTip(name, opts.name);
  const cnt = document.createElement('div');
  cnt.className = 'cnt' + (opts.cntUpper ? ' upper' : '') + (opts.best ? ' best' : '');
  cnt.textContent = opts.right;
  row.append(shade, gem, name);

  // marks 槽（§6.3 优先级：品质 > 关联 > 来源）
  const marks: RowMark[] = [];
  if (p !== 0) marks.push({ id: QUALITY_ICON[p], quality: p, label: t(`quality.${p}`) });
  if (opts.linked) marks.push({ id: 'i-link', label: t('legend.mark.linked') });
  if (opts.marks?.length) marks.push(...opts.marks);
  if (marks.length) row.append(buildMarks(marks));
  row.append(cnt);

  if (p > 0) {
    row.classList.add(`q-${p}`);
    row.dataset.premium = String(p);
    setTip(name, style.premiumNameTitle(opts.name, t(`quality.${p}`)));
  }
  // 空 pct 槽平时保留 34px 占位（不抖动）；有留换胶囊时胶囊本身就占这个槽，
  // 再留一个空占位会把行右端撑宽，故只在真有数值时才建节点（§3.5 / §6.3）
  if (opts.pct || !opts.mullKeepBadge) {
    const pct = document.createElement('div');
    pct.className =
      'pct' +
      (opts.pctClass ? ` ${opts.pctClass}` : '') +
      (opts.pctUnreliable ? ' unreliable' : '');
    pct.textContent = opts.pct ?? '';
    if (opts.pctTitle) setTip(pct, opts.pctTitle);
    row.append(pct);
  }
  // 调度指导：留 / 换 / 中胶囊（占 pct 槽，留牌率 tabular 在其左 34px）
  if (opts.mullKeepBadge) appendMullPill(row, opts);
  return row;
}

/** 「未知牌 ×N」行（裂魂者敌方复制、隐藏洗入等；无具体 cardId 故不带悬停） */
export function buildUnknownRow(rowClass: string, count: number): HTMLElement {
  const row = document.createElement('div');
  row.className = `${rowClass} unknown`;
  const shade = document.createElement('div');
  shade.className = 'shade';
  const gem = document.createElement('div');
  // §3.2：未知牌宝石走 --hm-gem-unknown（灰底 + 1px dashed 外环），数字为「?」
  gem.className = 'gem r-unknown';
  gem.textContent = '?';
  const name = document.createElement('div');
  name.className = 'name';
  const label = document.createElement('span');
  label.textContent = t('deck.unknown');
  name.append(label);
  const cnt = document.createElement('div');
  cnt.className = 'cnt';
  cnt.textContent = `×${count}`;
  row.append(shade, gem, name, cnt);
  return row;
}
