/**
 * `.seg[role=radiogroup]` 的交互与选中态同步（主窗共用）。
 *
 * 分段控件此前只绑 click：键盘用户按 Tab 进入后没有任何方式换档，而选中项之外的项
 * `tabindex=-1`，「显示内容」这类值可能落在三档之外（自定义组合时 `detailLevelOf` 返回空串）
 * 的分段甚至整组都取不到焦点。这里统一补齐：
 *
 * - **所有项可 Tab**：不用 roving tabindex。roving 的前提是「总有一项被选中」，
 *   本仓库的分段做不到这点（空值分段会让整组 `tabindex=-1` 而从 Tab 序里消失）；
 *   全项 tabindex=0 后每一档都能独立到达，方向键只是更快的通道而不是唯一通道。
 * - **方向键 / Home / End**：焦点移动的同时选中该项（ARIA radiogroup 的既定语义），
 *   左右与上下等价，两端回环。
 *
 * 值的读取口径由调用方给（皮肤分段读 `data-value`，引导档位读 `data-level`），
 * 选中态一律写 `aria-checked` + `.on`（CSS 认这两者）。
 */

/** 分段项：直接子节点里的按钮 / `.seg-item`，禁用项不参与 */
export function segItems(seg: HTMLElement): HTMLElement[] {
  const out: HTMLElement[] = [];
  for (const child of Array.from(seg.children)) {
    if (!(child instanceof HTMLElement)) continue;
    if (!child.classList.contains('seg-item') && child.tagName !== 'BUTTON') continue;
    if (child.hasAttribute('disabled') || child.getAttribute('aria-disabled') === 'true') continue;
    out.push(child);
  }
  return out;
}

/** 默认取值口径：`data-value` */
const byDataValue = (item: HTMLElement): string => item.dataset.value ?? '';

export interface SegBinding {
  /** 取一项的值；缺省读 `data-value` */
  readonly value?: (item: HTMLElement) => string;
  /** 用户选定一项（点击或方向键）后的动作，通常是本地高亮 + 落盘 */
  readonly select: (value: string, item: HTMLElement) => void;
}

/**
 * 给一个分段挂上点击与键盘处理，重复调用只生效一次。
 * 调用方不需要再自己判重：`data-seg-bound` 就是那道闸。
 */
export function bindSeg(seg: HTMLElement | null, binding: SegBinding): void {
  if (!seg || seg.dataset.segBound) return;
  seg.dataset.segBound = '1';
  const valueOf = binding.value ?? byDataValue;
  const fire = (item: HTMLElement): void => {
    const value = valueOf(item);
    if (value) binding.select(value, item);
  };

  seg.addEventListener('click', (e) => {
    const target = e.target as HTMLElement | null;
    const item = segItems(seg).find((el) => el === target || el.contains(target));
    if (item) fire(item);
  });

  seg.addEventListener('keydown', (e) => {
    const ev = e as KeyboardEvent;
    const step = SEG_STEP[ev.key];
    if (step === undefined) return;
    const items = segItems(seg);
    if (!items.length) return;
    const target = ev.target as HTMLElement | null;
    const at = items.findIndex((el) => el === target || el.contains(target));
    const next =
      step === 'first'
        ? items[0]!
        : step === 'last'
          ? items[items.length - 1]!
          : items[((((at < 0 ? 0 : at) + step) % items.length) + items.length) % items.length]!;
    ev.preventDefault();
    next.focus();
    fire(next);
  });

  // 全项可 Tab：新项由 syncSeg 兜底，这里先给静态项铺一遍
  for (const item of segItems(seg)) item.tabIndex = 0;
}

/** 方向键 → 位移；Home / End 直接定位两端 */
const SEG_STEP: Readonly<Record<string, number | 'first' | 'last' | undefined>> = {
  ArrowRight: 1,
  ArrowDown: 1,
  ArrowLeft: -1,
  ArrowUp: -1,
  Home: 'first',
  End: 'last',
};

/** 同步选中态：`aria-checked` + `.on`，并保证每项都留在 Tab 序里 */
export function syncSeg(
  seg: HTMLElement | null,
  value: string,
  valueOf: (item: HTMLElement) => string = byDataValue,
): void {
  if (!seg) return;
  for (const item of segItems(seg)) {
    const on = valueOf(item) === value;
    item.setAttribute('aria-checked', String(on));
    item.classList.toggle('on', on);
    item.tabIndex = 0;
  }
}

/**
 * 把分段接到它所属设置行的标签上（`aria-labelledby`）。
 * 屏幕阅读器读 radiogroup 时会先播组名，没有这条就只剩「单选组」三个字。
 */
export function labelSeg(seg: HTMLElement | null, labelSel = '.lbl'): void {
  if (!seg || seg.getAttribute('aria-labelledby')) return;
  const row = seg.closest('.setting-row, .row, .step');
  const label = row?.querySelector<HTMLElement>(labelSel);
  if (!label) return;
  if (!label.id) label.id = `${seg.id || 'seg'}-lbl`;
  seg.setAttribute('aria-labelledby', label.id);
}
