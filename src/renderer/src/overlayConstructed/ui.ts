/**
 * 悬浮层 DOM 小工具（FINAL-SPEC v1.1 §6 / §2.4）。
 *
 * 只做「造节点」这一件事，不读 state、不写设置，因而是整个悬浮层的叶子模块
 * （overlay.ts / overlayHud.ts / overlayFrame.ts / overlayConstructed/* 都可安全引用）。
 *
 * 三条硬约束（§0.1 #4 / #6 / #14）：
 *   · 图标一律 `document.createElementNS` 造 `<svg><use href="#i-x">`，不拼 innerHTML、不用 emoji；
 *   · 数据语义形状（▲▼●?○）一律 `.shape` + good/bad/neutral/unknown/sample，由 CSS ::after 生成；
 *   · 所有 helper 在节点缺失（旧 HTML / 独立面板窗）时静默跳过，不抛。
 */

import { svgIcon } from '../shared/dom.js';
import { fmtOr } from '../shared/i18n.js';
import { marksShownCount, type CardRowStyle } from '../shared/cardRow.js';

/**
 * 悬浮层卡牌行样式：行根 class 与品质卡名 title 文案（与主窗 mkDeckRow 的差异点）。
 * overlay.ts 的 mkRow 与贴屏奥秘浮窗共用这一份（IR-F-21：浮窗原先抄了一份）。
 */
export const OVERLAY_ROW_STYLE: CardRowStyle = {
  rowClass: 'row',
  premiumNameTitle: (name, quality) =>
    fmtOr('overlay.premiumName', '{name} ({quality})', { name, quality }),
};

const SVG_NS = 'http://www.w3.org/2000/svg';

/**
 * `<svg class="ic"><use href="#i-x"></use></svg>`；cls 可加尺寸档（'ic xs' / 'ic sm'）。
 * 单源 shared/dom.svgIcon（UI-19：此前这里是第四份逐字相同的实现）。
 */
export const icon: (id: string, cls?: string) => SVGSVGElement = svgIcon;

/** 原位换 `<use href>`（不重建节点，保留 class 与位置）；缺 use 时补一个 */
export function setIconId(svg: Element | null, id: string): void {
  if (!svg) return;
  let use = svg.querySelector('use');
  if (!use) {
    use = document.createElementNS(SVG_NS, 'use');
    svg.append(use);
  }
  use.setAttribute('href', `#${id}`);
}

/** 数据语义形状：`.shape.good` 等，CSS ::after 生成 ▲▼●?○ */
export type ShapeTone = 'good' | 'bad' | 'neutral' | 'unknown' | 'sample';
export function shape(tone: ShapeTone, cls = ''): HTMLElement {
  const el = document.createElement('span');
  el.className = `shape ${tone}${cls ? ` ${cls}` : ''}`;
  el.setAttribute('aria-hidden', 'true');
  return el;
}

/**
 * 折叠标题前插 `<svg class="chev">`（§6.4）。
 * 调用方直接写标题文字、不再先拼 ▸ / ▾ 字符再由这里正则换掉（UI-19）。
 * 幂等：已经有 `.chev` 时只换 `href`。
 */
export function chevronize(head: HTMLElement | null, collapsed: boolean): void {
  if (!head) return;
  const id = collapsed ? 'i-chevron-right' : 'i-chevron-down';
  const existing = head.querySelector('.chev');
  if (existing) {
    setIconId(existing, id);
    return;
  }
  const svg = icon(id, 'ic chev');
  head.prepend(svg);
}

/**
 * 行内标记槽（§6.3 `.marks`）：事后补的标记插在 `.cnt` 之前，与行里已有的标记合并计数——
 * ≤2 枚原样，超过 2 枚只留 1 枚图标、其余合成「+n」（口径单源 shared/cardRow.marksShownCount，IR-H2-06）。
 */
export function addMarks(row: HTMLElement | null, iconIds: readonly string[]): void {
  if (!row || !iconIds.length) return;
  let found = row.querySelector<HTMLElement>('.marks');
  if (!found) {
    found = document.createElement('span');
    found.className = 'marks';
    const cnt = row.querySelector('.cnt');
    if (cnt) row.insertBefore(found, cnt);
    else row.append(found);
  }
  const marks: HTMLElement = found;
  const oldMore = marks.querySelector<HTMLElement>('.more');
  const hiddenBefore = oldMore ? Number((oldMore.textContent ?? '').replace('+', '')) || 0 : 0;
  oldMore?.remove();
  const icons: Element[] = [...marks.querySelectorAll('svg'), ...iconIds.map((id) => icon(id))];
  const total = icons.length + hiddenBefore;
  const shown = marksShownCount(total);
  icons.forEach((svg, i) => {
    if (i < shown) marks.append(svg);
    else svg.remove();
  });
  if (total > shown) {
    const more = document.createElement('span');
    more.className = 'more';
    more.textContent = `+${total - shown}`;
    marks.append(more);
  }
}

/* ---------- §6.4 告警行（四个 .placeholder 合并成 1 行） ---------- */
type AlertState = 'ok' | 'warn' | 'err' | 'info' | 'sample' | 'unknown';

export interface AlertItem {
  state: AlertState;
  text: string;
}

const ALERT_ICON: Readonly<Record<AlertState, string>> = {
  ok: 'i-ok-f',
  warn: 'i-warn-f',
  err: 'i-err-f',
  info: 'i-info-f',
  sample: 'i-sample-f',
  unknown: 'i-unknown',
};
/** 数字越大越紧要：最紧要的一条上行，其余进「+n」与提示 */
const ALERT_RANK: Readonly<Record<AlertState, number>> = {
  err: 6,
  warn: 5,
  unknown: 4,
  sample: 3,
  info: 2,
  ok: 1,
};
/**
 * 把一组告警压成一行：图标按六态换 use、最紧要一条正文、「+n」。
 * 正文整句写进 `.txt`，放不下时由 CSS（`.alert-line .txt` 的 ellipsis）按**实际宽度**在行尾省略，
 * 完整的全部告警进 tooltip。§6.4「≤12 字」是中文口径：此前 JS 按 12 个 UTF-16 单元硬截，
 * 英文只剩「Log issue · …」「Local player…」，行里还空着一大截（IR-F-12）。
 * 空集合时整行 `.hidden`（CSS `:empty` 折 0 对带常驻子节点的行不生效）。
 */
export function renderAlertLine(
  line: HTMLElement | null,
  alerts: readonly AlertItem[],
  setTipFn?: (el: Element | null, text: string) => void,
): boolean {
  if (!line) return false;
  if (!alerts.length) {
    line.classList.add('hidden');
    line.removeAttribute('data-state');
    const txt = line.querySelector<HTMLElement>('.txt');
    if (txt) txt.textContent = '';
    const more = line.querySelector<HTMLElement>('.more');
    if (more) more.textContent = '';
    return true;
  }
  const sorted = [...alerts].sort((a, b) => ALERT_RANK[b.state] - ALERT_RANK[a.state]);
  const top = sorted[0]!;
  line.classList.remove('hidden');
  line.dataset.state = top.state;
  setIconId(line.querySelector('.ic'), ALERT_ICON[top.state]);
  const txt = line.querySelector<HTMLElement>('.txt');
  if (txt) txt.textContent = top.text;
  const more = line.querySelector<HTMLElement>('.more');
  if (more) more.textContent = sorted.length > 1 ? `+${sorted.length - 1}` : '';
  setTipFn?.(line, sorted.map((a) => a.text).join(' · '));
  return true;
}

/**
 * 告警行节点缺失（旧 HTML）时的降级：仍把每条告警作为 `.placeholder` 落回列表顶部，
 * 不让提示凭空消失（铁律 5）。
 */
export function fallbackAlertPlaceholders(
  body: HTMLElement,
  alerts: readonly AlertItem[],
  order: number,
): void {
  for (const a of alerts) {
    const ph = document.createElement('div');
    ph.className = 'placeholder';
    ph.dataset.state = a.state;
    ph.textContent = a.text;
    setOrder(ph, order);
    body.append(ph);
  }
}

/* ---------- §6.2 副标题 chip 行 ---------- */
export interface SubChip {
  text: string;
  /**
   * 保留优先级：数字越小越先被截掉。
   * 卡组面板：职业 1 < 格式 2 < W-L 3 < 先后手 4；对手面板：疑似套路 1 < 历史 2 < 昵称 3 < 职业 4
   */
  prio: number;
  cls?: string;
  /** 前置 12px 图标（icons.svg 的 symbol id）；不用 ⚔ 之类的字符当图标（§2.4 铁律） */
  icon?: string;
}

/**
 * `#deck-sub` chip 化 + 溢出截断。
 * CSS 已给 `.panel-sub-row` 常驻右侧 92px 工具条预留位，这里只负责在真的放不下时
 * 按保留优先级从低到高摘掉 chip（测不到宽度——面板隐藏时——就全渲染，交给 CSS 裁切）。
 */
export function renderSubChips(host: HTMLElement | null, chips: readonly SubChip[]): void {
  if (!host) return;
  host.replaceChildren();
  const els: { el: HTMLElement; prio: number }[] = [];
  for (const c of chips) {
    if (!c.text) continue;
    const el = document.createElement('span');
    el.className = c.cls ? `sub-chip ${c.cls}` : 'sub-chip';
    if (c.icon) {
      el.append(icon(c.icon, 'ic xs'));
      const label = document.createElement('span');
      label.textContent = c.text;
      el.append(label);
    } else {
      el.textContent = c.text;
    }
    el.dataset.prio = String(c.prio);
    host.append(el);
    els.push({ el, prio: c.prio });
  }
  if (!host.clientWidth) return;
  els.sort((a, b) => a.prio - b.prio);
  for (const item of els) {
    if (host.scrollWidth <= host.clientWidth) break;
    item.el.remove();
  }
}

/** §6.1 槽⑦ 底栏胶囊：12px 图标 + 文案 */
export function footPill(iconId: string, text: string, cls = ''): HTMLElement {
  const pill = document.createElement('span');
  pill.className = cls ? `foot-pill ${cls}` : 'foot-pill';
  pill.append(icon(iconId));
  const span = document.createElement('span');
  span.textContent = text;
  pill.append(span);
  return pill;
}

/** flex order（§6.4 区块顺序）；null 安全 */
export function setOrder(el: HTMLElement | null | undefined, order: number): void {
  if (!el) return;
  el.style.order = String(order);
}

/** 给一串同级节点写同一个 order（`.sep` + 其下裸行属于同一区段时用） */
export function orderAll(els: readonly (HTMLElement | null | undefined)[], order: number): void {
  for (const el of els) setOrder(el, order);
}

/**
 * §6.4 卡组面板区块顺序。
 * 数值必须与 overlay.css 的 class 级 order 规则同一坐标系（-3 等待卡 / -2 告警与占位 /
 * -1 阶段区块 / 0 主列表 / ≥1 C 级折叠），否则内联 order 会把阶段区块甩到主列表之后。
 */
export const DECK_ORDER = {
  waiting: -3,
  placeholder: -2,
  stage: -1,
  session: -1,
  /** 我方手牌区：与 OPP_ORDER.hand 对称，排在主列表之前（同档内按 append 顺序落在阶段区块之后） */
  hand: -1,
  main: 0,
  /** 牌库顶 / 底已知牌：紧跟主列表（说的是「下一抽是什么」，离剩余列表越近越有用） */
  known: 1,
  spare: 2,
  gained: 3,
  board: 5,
  playOrder: 6,
  grave: 8,
} as const;

/** §6.4 对手面板：告警 → 奥秘 → 手牌 chips → 已使用 → 牌库推算 → 衍生 / 召唤 → 墓地 */
export const OPP_ORDER = {
  placeholder: -2,
  secrets: -2,
  hand: -1,
  played: 0,
  /**
   * 对手牌库已知牌：与牌库推算同档，靠 append 顺序排在它之前
   * （「已经确定在牌库里的」先于「按原型猜的」）。
   */
  deckKnown: 1,
  guess: 1,
  summoned: 2,
  board: 5,
  playOrder: 6,
  grave: 8,
} as const;
