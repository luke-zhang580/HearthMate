/**
 * 主窗 tooltip（FINAL-SPEC v1.1 §6.10 / §8）。
 *
 * 一个全局 `#hm-tip` + 事件委托，替代 94 处原生 `title`。三种模板：
 *   · 文本：`data-tip="纯文字"`
 *   · 键值表：`data-tip-kv='[["生命","24"],["护甲","0"]]'`（key 11 左 / value 12 右）
 *   · 图例列表：`data-tip-legend='[["i-sparkle","生成"],["i-gift","获得"]]'`
 * 350ms 延迟、160ms 淡入、`pointer-events: none`、`z-index: var(--z-tip)`。
 *
 * 迁移策略（§0.1 #15）是**增量**的：TS 同时写 `data-tip` 与 `title`，
 * `title` 留给独立面板窗与现有测试，两者并存不冲突（有 `data-tip` 时本模块
 * 会在 hover 期间摘掉 `title`，避免系统气泡和自绘 tip 同时出现，移开再装回去）。
 *
 * 回退开关：`legacyTooltips`（localStorage `hm.tip.legacy` = 'true'）时完全不接管，
 * 界面退回原生 title（§9.5）。
 */
import { svgIcon } from '../shared/dom.js';

const SHOW_DELAY_MS = 350;
const EDGE = 8;

let tipEl: HTMLElement | null = null;
let timer: ReturnType<typeof setTimeout> | undefined;
let anchor: HTMLElement | null = null;
/** hover 期间被摘下的原生 title，移开时装回去 */
let stashedTitle: string | null = null;
let bound = false;

function legacy(): boolean {
  try {
    return localStorage.getItem('hm.tip.legacy') === 'true';
  } catch {
    return false;
  }
}

function ensureEl(): HTMLElement | null {
  if (tipEl?.isConnected) return tipEl;
  const el = document.getElementById('hm-tip');
  tipEl = el instanceof HTMLElement ? el : null;
  return tipEl;
}

/** tooltip 里的小图标；实现单源：shared/dom.svgIcon */
const icon = (name: string): SVGSVGElement => svgIcon(name, 'ic sm');

/** 安全解析 data-tip-kv / data-tip-legend：坏 JSON 当没写，不抛 */
function pairs(raw: string | null): [string, string][] {
  if (!raw) return [];
  try {
    const parsed: unknown = JSON.parse(raw);
    if (!Array.isArray(parsed)) return [];
    return parsed
      .filter((p): p is [string, string] => Array.isArray(p) && p.length >= 2)
      .map(([a, b]) => [String(a), String(b)]);
  } catch {
    return [];
  }
}

/** 按三模板渲染内容；返回是否真的有东西可显示 */
function render(el: HTMLElement, target: HTMLElement): boolean {
  el.replaceChildren();
  const title = target.dataset.tipTitle;
  if (title) {
    const h = document.createElement('div');
    h.className = 'tip-title';
    h.textContent = title;
    el.append(h);
  }

  const kv = pairs(target.getAttribute('data-tip-kv'));
  if (kv.length) {
    const tbl = document.createElement('div');
    tbl.className = 'kv-tbl';
    for (const [k, v] of kv) {
      const key = document.createElement('span');
      key.className = 'key';
      key.textContent = k;
      const val = document.createElement('span');
      val.className = 'val';
      val.textContent = v;
      tbl.append(key, val);
    }
    el.append(tbl);
    return true;
  }

  const legend = pairs(target.getAttribute('data-tip-legend'));
  if (legend.length) {
    for (const [ic, text] of legend) {
      const row = document.createElement('div');
      row.className = 'legend-row';
      row.append(icon(ic));
      const span = document.createElement('span');
      span.textContent = text;
      row.append(span);
      el.append(row);
    }
    return true;
  }

  const text = target.dataset.tip;
  if (text) {
    const p = document.createElement('div');
    p.textContent = text;
    el.append(p);
    return true;
  }
  return !!title;
}

/** 贴着锚点上方居中；越界时翻到下方 / 夹进视口 */
function place(el: HTMLElement, target: HTMLElement): void {
  const r = target.getBoundingClientRect();
  // 先量自身尺寸：display 由 .show 控制，这里临时显形量完再定位
  el.style.left = '0px';
  el.style.top = '0px';
  el.classList.add('show');
  const box = el.getBoundingClientRect();

  let left = r.left + r.width / 2 - box.width / 2;
  left = Math.max(EDGE, Math.min(left, window.innerWidth - box.width - EDGE));

  let top = r.top - box.height - 8;
  if (top < EDGE) top = r.bottom + 8;
  top = Math.max(EDGE, Math.min(top, window.innerHeight - box.height - EDGE));

  el.style.left = `${Math.round(left)}px`;
  el.style.top = `${Math.round(top)}px`;
}

export function hideTip(): void {
  if (timer) {
    clearTimeout(timer);
    timer = undefined;
  }
  if (anchor && stashedTitle !== null) {
    anchor.setAttribute('title', stashedTitle);
    stashedTitle = null;
  }
  anchor = null;
  const el = ensureEl();
  if (!el) return;
  el.classList.remove('show');
  el.hidden = true;
}

/**
 * `data-tip-overflow`：只在内容真被截断时才出 tip（卡名：没截断时行本身和卡牌大图都已给全，
 * 再叠一个 tip 只是重复还盖住相邻行，D2-28）。显示前量一次 scrollWidth / clientWidth。
 */
function hiddenUnlessTruncated(target: HTMLElement): boolean {
  return target.hasAttribute('data-tip-overflow') && target.scrollWidth <= target.clientWidth;
}

/**
 * `data-tip-when-iconic`：按钮文案可见时不出 tip，只在窄宽规则把文案裁成 1px、按钮只剩图标时才出
 * （IR2-E-11：战绩页页头「导出 CSV / 备份 / 分享图」在最小尺寸 820×600 只剩三枚图标、又没有 tip；
 * 文案可见时再叠一个同文 tip 只是重复，同 D2-28 的取舍）。文案槽是按钮的直接子 span（§2.4）。
 */
function hiddenWhileLabelShown(target: HTMLElement): boolean {
  if (!target.hasAttribute('data-tip-when-iconic')) return false;
  const label = target.querySelector<HTMLElement>(':scope > span');
  return !!label && label.getBoundingClientRect().width > 1;
}

/** hover 期间摘掉原生 title（移开时 hideTip 装回去）：自绘 tip 与系统气泡不能同时 / 替补出现 */
function stashNativeTitle(target: HTMLElement): void {
  const native = target.getAttribute('title');
  if (native !== null) {
    stashedTitle = native;
    target.removeAttribute('title');
  }
}

function showFor(target: HTMLElement): void {
  const el = ensureEl();
  if (!el) return;
  if (hiddenUnlessTruncated(target) || hiddenWhileLabelShown(target)) {
    // 不出自绘 tip，也不让原生 title 在 ~1 s 后顶上来当替补
    stashNativeTitle(target);
    return;
  }
  el.hidden = false;
  if (!render(el, target)) {
    el.hidden = true;
    return;
  }
  place(el, target);
  stashNativeTitle(target);
}

function tipTarget(node: EventTarget | null): HTMLElement | null {
  if (!(node instanceof Element)) return null;
  return node.closest<HTMLElement>(
    '[data-tip], [data-tip-kv], [data-tip-legend], [data-tip-title]',
  );
}

function onOver(e: Event): void {
  const target = tipTarget(e.target);
  if (!target || target === anchor) return;
  hideTip();
  anchor = target;
  timer = setTimeout(() => showFor(target), SHOW_DELAY_MS);
}

function onOut(e: Event): void {
  const related = (e as MouseEvent).relatedTarget;
  if (related instanceof Node && anchor?.contains(related)) return;
  hideTip();
}

/**
 * 安装全局委托。幂等：重复调用只绑一次。
 * 焦点也触发（键盘用户拿得到同一份说明），滚动 / 失焦立即收起。
 */
export function installTips(): void {
  if (bound || legacy()) return;
  bound = true;
  document.addEventListener('mouseover', onOver, true);
  document.addEventListener('mouseout', onOut, true);
  document.addEventListener('focusin', onOver, true);
  document.addEventListener('focusout', onOut, true);
  document.addEventListener('scroll', hideTip, true);
  window.addEventListener('blur', hideTip);
  document.addEventListener('keydown', (e) => {
    if ((e as KeyboardEvent).key === 'Escape') hideTip();
  });
}

/**
 * 按坐标命中并**立即**显示（无 350ms 延迟）。
 *
 * 给穿透悬浮层用：锁定穿透时 webview 收不到 mouseover / mouseenter（Tauri 的
 * `set_ignore_cursor_events` 下只靠 Rust 侧轮询光标做命中测试），事件委托那条路整条失效
 *（同 cardPop 用 mousemove.ctrlKey 模拟 Ctrl 的处境）。
 * 调用方在 mousemove 上判「按住了 Alt」再调这里，坐标交给 elementFromPoint 定位。
 * 不走延迟是因为用户已经主动按住 Alt 了——那本身就是「我现在就要看」。
 *
 * @returns 命中并显示为 true；未命中会顺手收起当前 tip
 */
export function showTipAtPoint(x: number, y: number): boolean {
  if (legacy()) return false;
  const target = tipTarget(document.elementFromPoint(x, y));
  if (!target) {
    hideTip();
    return false;
  }
  if (target === anchor) return true;
  hideTip();
  anchor = target;
  showFor(target);
  return true;
}

/**
 * 写 tooltip 的统一入口（94 处 `.title =` 的迁移目标）。
 * **同时**写 `data-tip` 与 `title`：前者给主窗自绘 tip，后者留给独立面板窗与既有测试（§0.1 #15）。
 * 只该在截断时出的说明（卡名）另挂 `data-tip-overflow`，见 hiddenUnlessTruncated。
 */
export function setTip(el: Element | null, text: string): void {
  if (!el) return;
  if (text) {
    el.setAttribute('data-tip', text);
    el.setAttribute('title', text);
  } else {
    el.removeAttribute('data-tip');
    el.removeAttribute('title');
  }
}

/** 键值表模板（§10「长文案处理」：>30 字的说明一律拆成键值两列） */
export function setTipKv(el: Element | null, rows: [string, string][], title?: string): void {
  if (!el) return;
  if (!rows.length) {
    el.removeAttribute('data-tip-kv');
    return;
  }
  el.setAttribute('data-tip-kv', JSON.stringify(rows));
  if (title) el.setAttribute('data-tip-title', title);
  // 降级：没有 #hm-tip 时原生 title 仍要能读到同样的内容
  el.setAttribute('title', rows.map(([k, v]) => `${k} ${v}`).join('\n'));
}
