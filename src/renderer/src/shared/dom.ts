/**
 * DOM 级共享工具：卡图 CDN 地址、滚动位置保持、tile 背景懒加载。
 */

/** 卡牌 tile 条图 URL（与 overlayCounters.hsArtTileUrl 同口径） */
export function hsArtTileUrl(cardId: string): string {
  return `https://art.hearthstonejson.com/v1/tiles/${encodeURIComponent(cardId)}.png`;
}

/** 卡牌大图渲染 URL（hsArtRenderUrl） */
export function hsArtRenderUrl(locale: string, cardId: string): string {
  return `https://art.hearthstonejson.com/v1/render/latest/${locale}/256x/${encodeURIComponent(cardId)}.png`;
}

/**
 * 绑定 async 事件处理器：addEventListener 期望回调返回 void，直接传 async 回调会
 * 让 promise 拒绝逃逸为 unhandled rejection（@typescript-eslint/no-misused-promises）。
 * 本包装把回调收敛为 void，并对拒绝兜底 console.error，符合 fail-close：宁可记一条
 * 错误也不静默丢失。el 允许 null（配合 getElementById 可选链场景）。
 */
export function onAsync<K extends keyof HTMLElementEventMap>(
  el: HTMLElement | null | undefined,
  type: K,
  handler: (ev: HTMLElementEventMap[K]) => Promise<void>,
): void {
  el?.addEventListener(type, (ev) => {
    void handler(ev).catch((err: unknown) => {
      console.error(`[onAsync:${type}]`, err);
    });
  });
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
        row.style.backgroundImage = `url(${hsArtTileUrl(cardId)})`;
      },
      reset(): void {},
    };
  }
  const observer = new IntersectionObserver(
    (entries) => {
      for (const en of entries) {
        if (!en.isIntersecting) continue;
        const el = en.target as HTMLElement;
        const id = el.dataset.tileSrc;
        if (id) {
          el.style.backgroundImage = `url(${hsArtTileUrl(id)})`;
          delete el.dataset.tileSrc;
        }
        observer.unobserve(el);
      }
    },
    { rootMargin },
  );
  return {
    prepare(row: HTMLElement, cardId: string): void {
      row.style.backgroundImage = '';
      row.dataset.tileSrc = cardId;
      observer.observe(row);
    },
    reset(): void {
      observer.disconnect();
    },
  };
}
