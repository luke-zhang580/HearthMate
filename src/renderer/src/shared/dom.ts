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
 * Firestone 整卡渲染（含金色/钻石/异画）。
 * 路径实测：`/cards/{locale}/{256|512}/{cardId}[_{golden|diamond|signature}].png`
 */
export function firestonePremiumSuffix(
  premium: number,
): 'golden' | 'diamond' | 'signature' | null {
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
  return `https://static.firestoneapp.com/cards/${locale}/${size}/${file}`;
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
