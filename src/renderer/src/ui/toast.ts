/**
 * Toast（FINAL-SPEC v1.1 §4.3 四通道之一）。
 *
 * 规格：`#toast-host` 固定在 `#content` 右下 16px；单条 320 宽、min 44 高、radius 8、
 * 底 `--hm-base-elevated`、1px `--hm-line-strong`、`--hm-shadow-2`；左 20px 状态图标
 * （**只换图标色，没有左色条** —— §0.2 #25 否决了左 3px 色条）；可选一个文字动作。
 * 停留：ok / info 4s、warn 6s、**err 常驻带关闭键**；hover 暂停；最多叠 3 条；
 * `aria-live=polite`（err 用 assertive）。
 *
 * 叠满时挤掉的是**最旧的一条可自动消失、无动作**的 toast（IR2-G-09）：常驻条（err / sticky）
 * 是错误的唯一通道，带动作的条（清除战绩后的「撤销」、锁定后的「解锁」）是那个动作唯一的
 * 就地入口——此前按 DOM 顺序无条件删第一条，随后三句「已保存」就能把它们静默顶掉。
 * 全是受保护的条时允许暂时超过 3 条，到 {@link HARD_MAX_STACK} 才挤最旧的一条。
 *
 * 它替换的是 `flashStatusButton` / `flashElementText` 那种「把按钮文字换成结果」的反馈：
 * 按钮文字不再变，只进 loading 态（§4.3）。没有 `#toast-host` 时（老 HTML / solo 窗）
 * 回退到调用方给的 fallback，不静默吞掉消息。
 */
import { svgIcon } from '../shared/dom.js';
import { t } from '../shared/i18n.js';

export type ToastKind = 'ok' | 'warn' | 'err' | 'info' | 'sample' | 'unknown';

interface ToastAction {
  /** 动作文案（已翻译好的成品串） */
  label: string;
  onClick: () => void;
}

interface ToastOptions {
  action?: ToastAction;
  /** 强制常驻（err 默认常驻，无需显式传） */
  sticky?: boolean;
  /** 覆盖默认停留时长（ms） */
  durationMs?: number;
}

const ICONS: Record<ToastKind, string> = {
  ok: 'i-ok-f',
  warn: 'i-warn-f',
  err: 'i-err-f',
  info: 'i-info-f',
  sample: 'i-sample-f',
  unknown: 'i-unknown',
};

/** §4.3：ok / info 4s、warn 6s、err 常驻 */
const DURATION: Record<ToastKind, number> = {
  ok: 4000,
  info: 4000,
  sample: 4000,
  unknown: 4000,
  warn: 6000,
  err: 0,
};

const MAX_STACK = 3;
/** 受保护的条（常驻 / 带动作）全挤在栈里时的硬上限：再多就只能挤最旧的一条，免得刷屏 */
const HARD_MAX_STACK = 5;

function host(): HTMLElement | null {
  return document.getElementById('toast-host');
}

/** toast 的图标默认大一号带填充；实现单源：shared/dom.svgIcon */
const icon = (name: string, cls = 'ic lg f'): SVGSVGElement => svgIcon(name, cls);

/** 显示一条 toast；返回一个 dismiss 函数，调用即提前收起 */
export function toast(kind: ToastKind, text: string, opts: ToastOptions = {}): () => void {
  const stack = host();
  if (!stack) {
    // 没有宿主：至少留在控制台，不让失败反馈凭空消失
    console.warn(`[toast:${kind}]`, text);
    return () => {};
  }

  // 超过 3 条先挤掉最旧的一条可自动消失、无动作的（§4.3「最多叠 3 条」+ IR2-G-09）
  makeRoom(stack);

  const el = document.createElement('div');
  el.className = `toast ${kind}`;
  el.setAttribute('role', 'status');
  el.setAttribute('aria-live', kind === 'err' ? 'assertive' : 'polite');

  el.append(icon(ICONS[kind]));

  const txt = document.createElement('span');
  txt.className = 'txt';
  txt.textContent = text;
  el.append(txt);

  if (opts.action) {
    const btn = document.createElement('button');
    btn.type = 'button';
    btn.className = 'action';
    btn.textContent = opts.action.label;
    btn.addEventListener('click', () => {
      opts.action?.onClick();
      dismiss();
    });
    el.append(btn);
  }

  const duration = opts.sticky ? 0 : (opts.durationMs ?? DURATION[kind]);
  // 常驻条（err / sticky）与带动作的条受保护：叠满时不被后来的「已保存」之类挤掉
  if (duration <= 0 || opts.action) el.dataset.keep = '1';
  let timer: ReturnType<typeof setTimeout> | undefined;
  let closed = false;

  const dismiss = (): void => {
    if (closed) return;
    closed = true;
    if (timer) clearTimeout(timer);
    el.remove();
  };

  if (duration <= 0) {
    // 常驻条必须给关闭键，否则用户无法消掉（§4.3 err 常驻带 i-close）
    const close = document.createElement('button');
    close.type = 'button';
    close.className = 'close';
    // 读作「关闭」：常驻条没有什么可「取消」的（D1-05）
    close.setAttribute('aria-label', t('fatal.dismiss'));
    close.append(icon('i-close', 'ic sm'));
    close.addEventListener('click', dismiss);
    el.append(close);
  } else {
    const arm = (): void => {
      timer = setTimeout(dismiss, duration);
    };
    // hover 暂停：指针移开再重新计时，别让用户读到一半消失
    el.addEventListener('mouseenter', () => {
      if (timer) clearTimeout(timer);
    });
    el.addEventListener('mouseleave', arm);
    arm();
  }

  stack.append(el);
  return dismiss;
}

/**
 * 叠满时腾位置：先挤最旧的一条可挤的（非 `data-keep`）；一条可挤的都没有时，
 * 受保护的条允许叠到 {@link HARD_MAX_STACK}，再多才挤最旧的一条。
 */
function makeRoom(stack: HTMLElement): void {
  while (stack.children.length >= MAX_STACK) {
    const evictable = [...stack.children].find(
      (c): c is HTMLElement => c instanceof HTMLElement && c.dataset.keep !== '1',
    );
    if (evictable) {
      evictable.remove();
      continue;
    }
    if (stack.children.length < HARD_MAX_STACK) return;
    stack.firstElementChild?.remove();
  }
}

/** 常用简写：成功 / 失败 */
export const toastOk = (text: string, opts?: ToastOptions): (() => void) => toast('ok', text, opts);
export const toastErr = (text: string, opts?: ToastOptions): (() => void) =>
  toast('err', text, opts);

/**
 * 按钮 loading 态（§4.3「按钮 loading」）：前置 `i-loading` 旋转、disabled、**保持宽度**、
 * 文字不变。返回一个 restore 函数。
 */
export function setButtonLoading(btn: HTMLButtonElement, on: boolean): void {
  if (on) {
    if (btn.classList.contains('is-loading')) return;
    // 先量宽再切态：切完宽度会因为多了一枚图标而跳动
    btn.style.minWidth = `${btn.getBoundingClientRect().width}px`;
    btn.classList.add('is-loading');
    btn.disabled = true;
  } else {
    btn.classList.remove('is-loading');
    btn.disabled = false;
    btn.style.minWidth = '';
  }
}

/** 包一段异步动作：期间按钮 loading，结束后恢复（失败也恢复） */
export async function withButtonLoading<T>(
  btn: HTMLButtonElement | null,
  run: () => Promise<T>,
): Promise<T> {
  if (!btn) return run();
  setButtonLoading(btn, true);
  try {
    return await run();
  } finally {
    setButtonLoading(btn, false);
  }
}
