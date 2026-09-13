/**
 * 战绩页分节共用的小工具：图标节点、语义形状（§3.6 / §3.8）、筛选控件集合、表格加载态。
 *
 * 这里只放 appMatches/ 自己用的东西；跨页共享的 toast / modal / tip 在 src/renderer/src/ui/。
 * 所有查询都返回可空值：独立面板窗与旧 HTML 可能缺节点，调用方一律跳过而不是抛。
 */
import { fmt } from '../shared/i18n.js';
import { wrTone } from '../shared/format.js';

const SVG_NS = 'http://www.w3.org/2000/svg';

/** 样本量阈值（§3.6）：<200 叠 ○ +「样本 n」，数值本身不变灰（§4.2） */
export const SAMPLE_MIN = 200;

/** 语义形状（§3.8）：good ▲ / bad ▼ / neutral ● / unknown ? / sample ○ */
export type ShapeTone = 'good' | 'bad' | 'neutral' | 'unknown' | 'sample';

/** `<svg class="ic"><use href="#i-x"></use></svg>`；只用 icons.svg 里存在的 id */
export function icon(name: string, cls = 'ic'): SVGSVGElement {
  const svg = document.createElementNS(SVG_NS, 'svg');
  svg.setAttribute('class', cls);
  svg.setAttribute('aria-hidden', 'true');
  const use = document.createElementNS(SVG_NS, 'use');
  use.setAttribute('href', `#${name}`);
  svg.append(use);
  return svg;
}

/**
 * 按 §2.4 按钮结构建按钮：`<svg class="ic">` + `<span>` 文案槽。
 * TS 新建的按钮必须走这里，否则 btnLabel 退回按钮本体、后续写文案会抹掉图标。
 */
export function makeButton(
  label: string,
  opts: { className?: string; icon?: string } = {},
): HTMLButtonElement {
  const btn = document.createElement('button');
  btn.type = 'button';
  btn.className = opts.className ?? 'btn';
  if (opts.icon) btn.append(icon(opts.icon));
  const span = document.createElement('span');
  span.textContent = label;
  btn.append(span);
  return btn;
}

/** 换掉按钮的前置图标（传 null 摘掉）；文案槽不动 */
export function setButtonIcon(btn: HTMLElement, name: string | null): void {
  btn.querySelector(':scope > svg')?.remove();
  if (name) btn.prepend(icon(name, 'ic f'));
}

/** 可空查询：缺节点就跳过（铁律 5） */
export function q<T extends HTMLElement = HTMLElement>(sel: string): T | null {
  return document.querySelector<T>(sel);
}

/** 胜率三档形状，与 wrTone(≥56 / ≥45) 同阈值（§3.6） */
export function wrShape(rate: number): ShapeTone {
  const tone = wrTone(rate);
  return tone === 'wr-high' ? 'good' : tone === 'wr-low' ? 'bad' : 'neutral';
}

/** 战棋场均名次：≤3.5 ok / ≥5 err / 其余中（§3.6） */
export function placeShape(avg: number): ShapeTone {
  if (avg <= 3.5) return 'good';
  if (avg >= 5) return 'bad';
  return 'neutral';
}

/** 战棋单局名次：1–4 ok / 5–8 err（§3.6） */
export function placeResultClass(place: number): string {
  return place <= 4 ? 'res-win' : 'res-loss';
}

/** 胜 / 负 / 平结果列类（§3.6，永远带字） */
export function resultClass(result: string): string {
  return result === 'WON' ? 'res-win' : result === 'LOST' ? 'res-loss' : 'res-tie';
}

/** 样本不足提示：`○ 样本 131`（形状用 .shape.pre，文字紧跟其后） */
export function sampleMark(n: number): HTMLElement {
  const span = document.createElement('span');
  span.className = 'shape pre sample';
  span.textContent = fmt('state.sampleN', { n });
  return span;
}

/** 常显第一行筛选（§5.5） */
export const BASE_FILTER_IDS = [
  '#match-filter-mode',
  '#match-filter-class',
  '#match-filter-oppclass',
  '#match-filter-result',
] as const;

/** 展开后的第二行筛选（§5.5，「更多筛选 · n」的 n 只数这一行） */
export const MORE_FILTER_IDS = [
  '#match-filter-format',
  '#match-filter-month',
  '#match-filter-coinplay',
  '#match-filter-duration',
  '#match-filter-opp',
  '#match-filter-note',
] as const;

/** 十个筛选控件（清除筛选的作用域） */
export const ALL_FILTER_IDS = [...BASE_FILTER_IDS, ...MORE_FILTER_IDS];

function filterValue(sel: string): string {
  const el = q<HTMLInputElement | HTMLSelectElement>(sel);
  return el?.value.trim() ?? '';
}

/** 第二行已激活的筛选数（缺节点算未激活） */
export function moreFilterActiveCount(): number {
  return MORE_FILTER_IDS.filter((sel) => filterValue(sel) !== '').length;
}

/** 十个控件里有没有值（空态该显示哪一份 data-variant） */
export function anyFilterActive(): boolean {
  return ALL_FILTER_IDS.some((sel) => filterValue(sel) !== '');
}

/** 把十个控件置空；返回是否真的改动过（没改就不必重新拉取） */
export function clearMatchFilterControls(): boolean {
  let changed = false;
  for (const sel of ALL_FILTER_IDS) {
    const el = q<HTMLInputElement | HTMLSelectElement>(sel);
    if (!el || el.value === '') continue;
    el.value = '';
    changed = true;
  }
  return changed;
}

/** 表格区加载态（§5.5：bumpMatchFilters 期间 `.is-loading` 5 行骨架） */
export function setMatchesLoading(on: boolean): void {
  q('#matches-table')?.classList.toggle('is-loading', on);
  q('#matches-table-card')?.classList.toggle('is-loading', on);
}

export function matchesLoading(): boolean {
  return !!q('#matches-table')?.classList.contains('is-loading');
}

/** 加载骨架：5 行 × 表头列数，每格一条 .skel（CSS 有 .table.is-loading 时由它接管观感） */
export function fillSkeletonRows(body: HTMLElement, cols: number, rows = 5): void {
  for (let r = 0; r < rows; r++) {
    const tr = document.createElement('tr');
    tr.className = 'skel-tr';
    tr.setAttribute('aria-hidden', 'true');
    for (let c = 0; c < cols; c++) {
      const td = document.createElement('td');
      const bar = document.createElement('span');
      bar.className = 'skel';
      td.append(bar);
      tr.append(td);
    }
    body.append(tr);
  }
}

/**
 * 读一个主题变量的当前值（换肤后跟着变）；读不到回退到调用方给的硬编码值。
 * 分享图画布用：canvas 不认 `var(--x)`，必须先解析成具体颜色。
 */
export function cssVarColor(name: string, fallback: string): string {
  try {
    const raw = getComputedStyle(document.documentElement).getPropertyValue(name).trim();
    return raw || fallback;
  } catch {
    return fallback;
  }
}
