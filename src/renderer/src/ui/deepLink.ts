/**
 * 深链（FINAL-SPEC §4.3）：切页 → 展开折叠 → 滚到锚点 → 1.2s `.deeplink-hit` 渐隐。
 *
 * 此前 app.ts 与 appArena.ts 各有一份：appArena 那份是因为 app.ts 的 deepLink 没导出而
 * 照抄的，且漏了连点同一个深链时的定时器去重（第二次点击动画不重放）。
 * 现在只此一份；切页动作由入口注入——app.ts 的 activateTab 还要管滚动复位、
 * 懒加载重拉、按指纹补渲染，不是点一下导航按钮那么简单。
 */
import { revealSettingAnchor } from '../appSettings.js';

/** 每个高亮宿主一个定时器：连点同一个深链时先清旧的，动画才会重放 */
const deeplinkTimers = new WeakMap<Element, number>();

type TabActivator = (tab: string) => void;

/** 入口注入的切页动作；未注入时退回点导航按钮（独立面板窗 / 旧壳） */
let activateTab: TabActivator = (tab) => {
  document.querySelector<HTMLButtonElement>(`.nav-btn[data-tab="${tab}"]`)?.click();
};

export function initDeepLink(activator: TabActivator): void {
  activateTab = activator;
}

/**
 * 滚到锚点并高亮。调用方须保证目标页已经激活。
 * 折在 `<details>` 里的设置行先展开；普通模式下还要摘掉整组的 `.hidden`，
 * 否则 scrollIntoView 落在一个 display:none 的壳上、页面看着毫无反应（D3）。
 */
function highlightAnchor(anchor: string): void {
  requestAnimationFrame(() => {
    if (!revealSettingAnchor(anchor)) return;
    const el = document.getElementById(anchor);
    if (!el) return;
    const hit = el.closest('.setting-row, .kv, .fold, .card') ?? el;
    el.scrollIntoView({ block: 'center' });
    const prev = deeplinkTimers.get(hit);
    if (prev != null) window.clearTimeout(prev);
    hit.classList.remove('deeplink-hit');
    // 读一次布局强制回流：连点同一个深链时动画能重放
    hit.getBoundingClientRect();
    hit.classList.add('deeplink-hit');
    deeplinkTimers.set(
      hit,
      window.setTimeout(() => {
        deeplinkTimers.delete(hit);
        hit.classList.remove('deeplink-hit');
      }, 1200),
    );
  });
}

/** 切到目标页（可选再滚到锚点） */
export function deepLink(tab: string, anchor?: string): void {
  activateTab(tab);
  if (anchor) highlightAnchor(anchor);
}

/** 设置页深链的简写（竞技场 / 状态页的排障入口都是往设置页跳） */
export function deepLinkSetting(anchor: string): void {
  deepLink('settings', anchor);
}
