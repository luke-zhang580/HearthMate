/**
 * DOM 级共享工具：滚动位置保持、tile 背景懒加载、卡图地址。
 *
 * 卡图一律先走 `card-art://`（shared/cardArt.cardArtUrl）：主进程命中磁盘缓存即本地读，
 * 未命中才回源并落盘，于是同一张卡在牌库面板 / 对手面板 / 悬停浮窗里只走一次网络，
 * 离线时也还有图。CDN 直连保留为回退链的后几档，一律取 shared/cardArt.cardArtUpstreamUrls
 * ——与宿主回源同一份口径（IR-G3-10，Rust 对拍见 src/test/rendererCardArt.test.ts）。
 */
import {
  cardArtCss,
  cardArtUpstreamUrls,
  cardArtUrl,
  normalizeCardArt,
} from '../../../shared/cardArt.js';
import { hsArtTileCss } from '../../../shared/overlay.js';

type CardArtReq = Parameters<typeof normalizeCardArt>[0];

/** `card-art://` 在前、上游 CDN 回源链在后；cardId 不过白名单时为空（拼不出合法地址）。 */
function cardArtUrlChain(req: CardArtReq): string[] {
  const art = normalizeCardArt(req);
  if (!art) return [];
  return [cardArtUrl(req), ...cardArtUpstreamUrls(art)];
}

/**
 * 列表行的小图背景。
 *
 * 背景图没有 error 事件，给不了 `<img>` 那样的多级回退：cardId 不合法被 cardArtUrl 拒掉
 * 时退回 CDN 直连，其余情况一律走缓存协议——
 * 宿主在缓存未命中时会自己回源，所以「协议可用但磁盘没有」并不需要渲染层兜底。
 */
export function cardArtTileCss(cardId: string): string {
  return cardArtCss({ cardId, kind: 'tile' }) || hsArtTileCss(cardId);
}

/** 小图 `<img>` 的安全回退链：本地缓存协议失败后退 HearthstoneJSON。 */
export function cardArtTileUrls(cardId: string): string[] {
  return cardArtUrlChain({ cardId, kind: 'tile' });
}

/**
 * 页头粘顶偏移（IR-E2-10）：卡组库锚点滚动、设置页深链滚动共用一份口径，别再各自硬编码
 * 72（56 页头 + 16 栅格间距）。`≤640` 宽度下页头改 `position:relative`（不再 sticky，
 * §2.3），此时没人再挡在内容上方，只留 16px 呼吸位——继续按 72 会把目标顶进上一段尾巴里。
 * @param tabId 页面 `<section class="tab">` 的 id（如 `tab-settings` / `tab-decklib`）
 */
export function pageStickyOffsetPx(tabId: string): number {
  const tab = document.getElementById(tabId);
  const head = tab?.querySelector<HTMLElement>('.page-head');
  if (!tab || !head) return 72;
  if (getComputedStyle(head).position !== 'sticky') return 16;
  const style = getComputedStyle(tab);
  const h = Number.parseFloat(style.getPropertyValue('--hm-page-head-h')) || 56;
  const gap = Number.parseFloat(style.getPropertyValue('--hm-tab-gap')) || 16;
  return h + gap;
}

/**
 * 整卡渲染图的回退链（交给 bindImgSrcFallback 逐档尝试）：
 * `card-art://` → 品质卡的 Firestone 两档 → HearthstoneJSON 普图（按请求尺寸）。
 * 第一档在协议不可用或宿主回源全失败时才轮空；后面几档就是宿主回源的那一串
 * （IR-G3-10：此前这里自拼一份，HearthstoneJSON 普图恒为 256x，宿主按 512 请求时拼 512x）。
 */
export function cardArtRenderUrls(
  locale: string,
  cardId: string,
  premium = 0,
  size: 256 | 512 = 512,
): string[] {
  return cardArtUrlChain({ cardId, kind: 'render', premium, locale, size });
}

/**
 * 悬停浮窗的整卡图回退链（IR2-A-15）。普通卡就是 {@link cardArtRenderUrls}；品质卡：
 * 品质图的 `card-art://`（宿主经手动代理 / 国服镜像 / 磁盘缓存回源；品质键只收 Firestone 品质图，
 * 没有就 404）→ 普通卡的 `card-art://`（与普通浮窗同一张缓存）→ 品质卡的 CDN 直连回退
 * （Firestone 两档 → HearthstoneJSON 普图，与宿主回源同一份口径）。
 * 首档恒为缓存协议：此前品质卡首档就直连 CDN，手动代理与镜像覆盖对它无效。cardId 不合法时为空。
 */
export function cardArtPopUrls(locale: string, cardId: string, premium = 0): string[] {
  const plain = cardArtRenderUrls(locale, cardId, 0);
  if (premium <= 0) return plain;
  const [premiumCached, ...premiumCdn] = cardArtRenderUrls(locale, cardId, premium, 256);
  return [premiumCached, plain[0], ...premiumCdn].filter((u): u is string => !!u);
}

const SVG_NS = 'http://www.w3.org/2000/svg';

/**
 * `<svg class="ic"><use href="#i-x"></use></svg>`。
 *
 * 主窗此前有 7 份逐字相同的实现（app / appSettings / appDeckLib / appMatches.ui /
 * ui.toast / ui.tip / settingsRows），只有默认 class 不同。一律 createElementNS，
 * 不拼 innerHTML、不用 emoji 或 Unicode 字符当图标（§2.4 / 铁律 4）；
 * `name` 必须是 icons.svg 里真实存在的 symbol id（domI18n 测试会核）。
 *
 * 悬浮层侧原先在 shared/cardRow.ts 里还有第 8 份逐字相同的实现，已收编到这里：
 * cardRow / cardPop / overlayBg 的三个模块一律从本文件取。
 */
export function svgIcon(name: string, cls = 'ic'): SVGSVGElement {
  const svg = document.createElementNS(SVG_NS, 'svg');
  svg.setAttribute('class', cls);
  svg.setAttribute('aria-hidden', 'true');
  const use = document.createElementNS(SVG_NS, 'use');
  use.setAttribute('href', `#${name}`);
  svg.append(use);
  return svg;
}

/** 按钮文案槽：图标是兄弟 <svg>，文案在内层 <span>（FINAL-SPEC §2.4），没有 span 时退回按钮本体 */
export function btnLabel(el: HTMLElement): HTMLElement {
  return el.querySelector<HTMLElement>(':scope > span') ?? el;
}

/** 为大图 img 设置多级回退 src（按序尝试，全部失败则 onExhausted） */
export function bindImgSrcFallback(
  img: HTMLImageElement,
  urls: string[],
  onExhausted: () => void,
): void {
  const list = urls.filter(Boolean);
  let i = 0;
  if (list.length === 0) {
    onExhausted();
    return;
  }
  img.onerror = () => {
    i += 1;
    if (i < list.length) img.src = list[i]!;
    else onExhausted();
  };
  img.src = list[0]!;
}

/**
 * 重建容器内容时保持滚动位置：innerHTML 清空瞬间内容高度塌缩会把
 * scrollTop 钳到 0，重建后不会自动恢复。重建完成后按需回写（浏览器自动夹紧）。
 */
export function preserveScrollTop(el: HTMLElement | null, rebuild: () => void): void {
  if (!el) {
    rebuild();
    return;
  }
  const st = el.scrollTop;
  rebuild();
  if (st > 0 && el.scrollTop !== st) el.scrollTop = st;
}

/** preserveScrollTop 的两段式变体：多出口重建函数先记 scrollTop，各出口处恢复 */
export function restoreScrollTop(el: HTMLElement, st: number): void {
  if (st > 0 && el.scrollTop !== st) el.scrollTop = st;
}

/* ---------- 整块重建时的键盘焦点（改进计划 UI-10） ---------- */

/**
 * 焦点身份：`data-focus-key` 是「重建前后指同一个东西」的稳定键（如 `decklib:use:<id>`）。
 * `data-focus-return` 用于菜单项这类重建后会被收起的节点：焦点回到它指定的键（通常是
 * 打开菜单的那枚按钮），而不是一个看不见、聚焦不了的菜单项。
 */
export function focusKeyOf(el: Element | null): string | null {
  const owner = el?.closest<HTMLElement>('[data-focus-return], [data-focus-key]');
  if (!owner) return null;
  return owner.dataset.focusReturn || owner.dataset.focusKey || null;
}

/** 在 root 里按键找节点并聚焦；返回焦点是否真的落上去了 */
export function refocusKey(root: ParentNode, key: string): boolean {
  for (const el of root.querySelectorAll<HTMLElement>('[data-focus-key]')) {
    if (el.dataset.focusKey !== key) continue;
    el.focus({ preventScroll: true });
    if (document.activeElement === el) return true;
  }
  return false;
}

/**
 * 聚焦一页（或一个区块）的标题：`<h1>` 本不可聚焦，补 `tabindex="-1"`（只能程序化聚焦，
 * 不进 Tab 序）。切 tab、modal 返回目标丢失时用它，读屏会先念新页标题。
 */
export function focusHeading(scope: ParentNode | null): boolean {
  const h = scope?.querySelector<HTMLElement>('h1, h2');
  if (!h) return false;
  if (!h.hasAttribute('tabindex')) h.tabIndex = -1;
  h.focus({ preventScroll: true });
  return document.activeElement === h;
}

/**
 * 整块重建（`innerHTML = ''` + 重新 append）时保住键盘焦点。
 *
 * 焦点在容器内才接管：重建前按 focusKeyOf 记下身份，重建后在容器里按键找回；
 * 找不到（那一项被删了）就交给 fallback，再不行聚焦容器本身——总之不掉回 `<body>`，
 * 否则键盘用户要从页首重新 Tab 过来。焦点不在容器内时原样重建，不抢焦点。
 */
export function preserveFocus(
  container: HTMLElement,
  rebuild: () => void,
  fallback?: () => HTMLElement | null,
): void {
  const active = document.activeElement;
  const inside =
    active instanceof HTMLElement && active !== container && container.contains(active);
  const key = inside ? focusKeyOf(active) : null;
  rebuild();
  if (!inside) return;
  // 原节点还在（重建没动它）就什么都不用做
  if (active.isConnected && document.activeElement === active) return;
  if (key && refocusKey(container, key)) return;
  const fb = fallback?.();
  if (fb) {
    fb.focus({ preventScroll: true });
    if (document.activeElement === fb) return;
  }
  if (!container.hasAttribute('tabindex')) container.tabIndex = -1;
  container.focus({ preventScroll: true });
}

/** 重建 <select> 选项并尽量保留当前值 */
export function fillSelect(
  sel: HTMLSelectElement,
  options: { value: string; label: string }[],
  keep: string,
): void {
  const prev = keep || sel.value;
  sel.innerHTML = '';
  for (const o of options) {
    const opt = document.createElement('option');
    opt.value = o.value;
    opt.textContent = o.label;
    sel.append(opt);
  }
  if ([...sel.options].some((o) => o.value === prev)) sel.value = prev;
}

/**
 * 卡行 tile 背景懒加载器（战棋随从池 IntersectionObserver 方案的共享化）：
 * 行进入可视区（含 rootMargin 预读）才写 background-image。
 *
 * - 每个会整体重建的容器持有一个实例；重建前调用 reset() 断开旧观察目标，
 *   不留 detached 节点在观察器里；
 * - root 用视口（null）：观察目标被 overflow 祖先裁剪时同样报告不可见，
 *   与战棋池原实现（root 为面板 body）行为一致且不依赖特定容器；
 * - 环境无 IntersectionObserver 时退化为同步写背景（与战棋池原兜底一致）。
 */
export interface TileLazyLoader {
  /** 挂到行上：清掉同步背景，进入视口再回填 */
  prepare(row: HTMLElement, cardId: string): void;
  /** 宿主重建前调用：断开全部观察目标 */
  reset(): void;
}

export function makeTileLazyLoader(rootMargin = '120px'): TileLazyLoader {
  if (typeof IntersectionObserver === 'undefined') {
    return {
      prepare(row: HTMLElement, cardId: string): void {
        row.style.backgroundImage = cardArtTileCss(cardId);
      },
      reset(): void {},
    };
  }
  /**
   * 本宿主已经回填过的卡图（IR2-H-14）：面板整建（手牌进出、入场序攻血变化都会触发）后同一张牌的
   * 新行直接写背景，不再先清空、等观察器下一帧回填——此前每次整建整批图块闪一下空底。
   * 只记 cardId（字符串，上限 = 本局出现过的不同卡牌数），reset() 不清：它断开的是旧 DOM 节点。
   */
  const loaded = new Set<string>();
  const observer = new IntersectionObserver(
    (entries) => {
      for (const en of entries) {
        if (!en.isIntersecting) continue;
        const el = en.target as HTMLElement;
        const id = el.dataset.tileSrc;
        if (id) {
          el.style.backgroundImage = cardArtTileCss(id);
          loaded.add(id);
          delete el.dataset.tileSrc;
        }
        observer.unobserve(el);
      }
    },
    { rootMargin },
  );
  return {
    prepare(row: HTMLElement, cardId: string): void {
      if (loaded.has(cardId)) {
        row.style.backgroundImage = cardArtTileCss(cardId);
        delete row.dataset.tileSrc;
        return;
      }
      row.style.backgroundImage = '';
      row.dataset.tileSrc = cardId;
      observer.observe(row);
    },
    reset(): void {
      observer.disconnect();
    },
  };
}

/**
 * async 事件处理器的注册入口：Promise 在这里显式丢弃（E-06 `no-misused-promises`），
 * 处理器自身负责 try/catch 给 UI 反馈；漏网的拒绝走全局 unhandledrejection 兜底横幅（R-02）。
 * 目标为 null 时不注册（与 `el?.addEventListener` 的可选链语义一致）。
 */
export function onAsync<K extends keyof HTMLElementEventMap>(
  el: EventTarget | null | undefined,
  type: K,
  handler: (ev: HTMLElementEventMap[K]) => Promise<void>,
): void {
  el?.addEventListener(type, (ev) => {
    void handler(ev as HTMLElementEventMap[K]);
  });
}
