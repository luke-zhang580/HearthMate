/**
 * `<details>` 下拉菜单的收起约定（IR2-G-19）：结论条「更多」与卡组库行「⋯」。
 *
 * `<details>` 原生只在点 `<summary>` 时切换；这两处菜单此前只在点菜单项时收起——点页面别处、
 * 按 Esc、焦点离开都不收，看一眼没选就一直压在结论条下方（盖住「对局」组标题与计数）；
 * `role="menu"` 已挂上，读屏用户按 Esc 却没反应。
 *
 * 一处委托、整个文档生效（卡组库每次重建都会新建菜单节点，逐个绑定会漏、也会泄漏）：
 *   · 在菜单外按下指针 → 收起（不抢焦点）；
 *   · 焦点移到菜单外（Tab 走出去）→ 收起；
 *   · Esc → 收起所有展开的菜单；焦点原本在菜单里（或落在页面空处）时回到该菜单的 `<summary>`。
 */

/** 受管的下拉菜单；新增同类菜单把选择器加在这里 */
const DISCLOSURE_MENU_SELECTOR = 'details.hero-more, details.decklib-more';

let installed = false;

function openMenus(): HTMLDetailsElement[] {
  return [...document.querySelectorAll<HTMLDetailsElement>(DISCLOSURE_MENU_SELECTOR)].filter(
    (menu) => menu.open,
  );
}

/** 收起不包含 target 的展开菜单 */
function closeMenusOutside(target: EventTarget | null): void {
  for (const menu of openMenus()) {
    if (target instanceof Node && menu.contains(target)) continue;
    menu.open = false;
  }
}

function onKeydown(e: Event): void {
  if ((e as KeyboardEvent).key !== 'Escape') return;
  const menus = openMenus();
  if (!menus.length) return;
  const active = document.activeElement;
  for (const menu of menus) {
    const focusInside = !!active && menu.contains(active);
    menu.open = false;
    if (focusInside || !active || active === document.body) {
      menu.querySelector<HTMLElement>(':scope > summary')?.focus();
    }
  }
}

/** 装一次文档级委托（主窗入口 main() 调；重复调用无副作用） */
export function installDisclosureMenus(): void {
  if (installed) return;
  installed = true;
  document.addEventListener('pointerdown', (e) => closeMenusOutside(e.target), true);
  document.addEventListener('focusin', (e) => closeMenusOutside(e.target));
  document.addEventListener('keydown', onKeydown);
}
