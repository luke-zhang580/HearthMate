/**
 * 卡牌行构建（app.ts 的 mkDeckRow 与 overlay.ts 的 mkRow 共用核心）。
 *
 * 两窗口差异经 CardRowStyle 注入：行根 class（deck-row / row）与
 * 品质卡名 title 文案（deck.nameWithQuality / overlay.premiumName）。
 */

import { t } from './i18n.js';
import { hsArtTileCss, type TileLazyLoader } from './dom.js';
import { qualityGlyph } from '../../../shared/overlay.js';

/** 品质标记：1/缺省 ★，2 ◆，3 ✦。单源：src/shared/overlay.qualityGlyph（R-14） */
export const QUALITY_GLYPH: Readonly<Record<number, string>> = {
  1: qualityGlyph(1),
  2: qualityGlyph(2),
  3: qualityGlyph(3),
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

export interface CardRowOpts {
  cost: number;
  name: string;
  right: string;
  pct?: string;
  /** pct 附加 class（如竞技场胜率着色；主窗用） */
  pctClass?: string;
  /** pct 悬停提示（悬浮层用） */
  pctTitle?: string;
  cardId?: string;
  rarity?: string;
  depleted?: boolean;
  premium?: number;
  /** 调度期留牌率徽章文案（如 61%）；有值才渲染（悬浮层用） */
  mullKeepBadge?: string;
  mullKeepTitle?: string;
  /** high≥55 / mid / low≤45 */
  mullKeepTone?: 'high' | 'mid' | 'low';
}

export interface CardRowStyle {
  /** 行根 class：主窗 'deck-row'，悬浮层 'row' */
  rowClass: string;
  /** 品质卡的 name.title 文案（两窗口 i18n key 不同） */
  premiumNameTitle: (name: string, qualityLabel: string) => string;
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
  row.className = style.rowClass + (opts.depleted ? ' depleted' : '');
  if (opts.cardId) {
    row.dataset.cardId = opts.cardId;
    if (lazyTiles) lazyTiles.prepare(row, opts.cardId);
    else row.style.backgroundImage = hsArtTileCss(opts.cardId);
  }
  const shade = document.createElement('div');
  shade.className = 'shade';
  const gem = document.createElement('div');
  gem.className = 'gem' + rarityClass(opts.rarity);
  gem.textContent = String(opts.cost);
  const name = document.createElement('div');
  name.className = 'name';
  name.textContent = opts.name;
  name.title = opts.name;
  const cnt = document.createElement('div');
  cnt.className = 'cnt';
  cnt.textContent = opts.right;
  row.append(shade, gem, name, cnt);
  // 品质标识（1 金色 / 2 钻石 / 3 异画）；白名单外一律按普通卡
  const p = premiumTier(opts.premium);
  if (p > 0) {
    row.classList.add(`q-${p}`);
    row.dataset.premium = String(p);
    const qm = document.createElement('div');
    qm.className = `qmark qm-${p}`;
    qm.textContent = qualityGlyph(p);
    qm.title = t(`quality.${p}`);
    row.append(qm);
    name.title = style.premiumNameTitle(opts.name, t(`quality.${p}`));
  }
  const pct = document.createElement('div');
  pct.className = 'pct' + (opts.pctClass ? ` ${opts.pctClass}` : '');
  pct.textContent = opts.pct ?? '';
  if (opts.pctTitle) pct.title = opts.pctTitle;
  row.append(pct);
  // 调度指导：本地 meta 留牌率小徽章
  if (opts.mullKeepBadge) {
    const badge = document.createElement('div');
    badge.className = `meta-keep-badge meta-keep-${opts.mullKeepTone ?? 'mid'}`;
    badge.textContent = opts.mullKeepBadge;
    if (opts.mullKeepTitle) badge.title = opts.mullKeepTitle;
    row.append(badge);
  }
  return row;
}

/** 「未知牌 ×N」行（裂魂者敌方复制、隐藏洗入等；无具体 cardId 故不带悬停） */
export function buildUnknownRow(rowClass: string, count: number): HTMLElement {
  const row = document.createElement('div');
  row.className = `${rowClass} unknown`;
  const shade = document.createElement('div');
  shade.className = 'shade';
  const gem = document.createElement('div');
  gem.className = 'gem';
  gem.textContent = '?';
  const name = document.createElement('div');
  name.className = 'name';
  name.textContent = t('deck.unknown');
  const cnt = document.createElement('div');
  cnt.className = 'cnt';
  cnt.textContent = `×${count}`;
  row.append(shade, gem, name, cnt);
  return row;
}
