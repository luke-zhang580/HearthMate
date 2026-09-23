/**
 * 确认对话框（FINAL-SPEC v1.1 §4.3 四通道之一）。
 *
 * 规格：`<dialog class="hm-modal">` 420 宽、radius 12、底 `--hm-base-elevated`、
 * 1px `--hm-line-strong`、`--hm-shadow-pop`、`::backdrop rgba(0,0,0,.5)`；
 * 标题 15/600 + 正文 13 `--hm-text-2` + 按钮行右对齐；**取消默认聚焦**（§4.3，B 的意见）；
 * Esc / 点遮罩关闭；焦点陷阱由 `<dialog showModal()>` 原生提供；关闭后焦点回到触发元素
 * （触发元素已失效时按 data-focus-key / fallbackFocus / 当前页标题兜底）。
 *
 * 替换 §4.3 点名的五处 `confirm()` / `showMessageBox`：
 * 清除卡组、清除对手卡组、重置布局、清除战绩、轮换令牌。
 *
 * 没有 `#hm-modal` 节点时（老 HTML）回退到 `window.confirm`，不让破坏性动作变成静默执行。
 */
import { t, tOr } from '../shared/i18n.js';
import { focusHeading, focusKeyOf, refocusKey } from '../shared/dom.js';

interface ConfirmOptions {
  title: string;
  body: string;
  /** 确认按钮文案；缺省 `modal.confirm` */
  confirmLabel?: string;
  /** 取消按钮文案；缺省 `modal.cancel` */
  cancelLabel?: string;
  /** 破坏性动作：确认键走 `.btn.danger`（§4.3 / §10「破坏性动作 danger + 二次确认」） */
  danger?: boolean;
  /** 触发元素关闭时已不可聚焦（被删 / 被重建 / 被收起）时的落点；缺省为当前页标题 */
  fallbackFocus?: () => HTMLElement | null;
}

interface ModalParts {
  dialog: HTMLDialogElement;
  title: HTMLElement;
  body: HTMLElement;
  confirm: HTMLButtonElement;
  cancel: HTMLButtonElement;
  /** 取名类对话框的输入框（D1-18）；老 HTML 没有它时 promptModal 退回 window.prompt */
  input: HTMLInputElement | null;
}

function parts(): ModalParts | null {
  const dialog = document.getElementById('hm-modal');
  if (!(dialog instanceof HTMLDialogElement)) return null;
  const title = document.getElementById('hm-modal-title');
  const body = document.getElementById('hm-modal-body');
  const confirm = document.getElementById('hm-modal-confirm');
  const cancel = document.getElementById('hm-modal-cancel');
  const input = document.getElementById('hm-modal-input');
  if (
    !title ||
    !body ||
    !(confirm instanceof HTMLButtonElement) ||
    !(cancel instanceof HTMLButtonElement)
  )
    return null;
  return {
    dialog,
    title,
    body,
    confirm,
    cancel,
    input: input instanceof HTMLInputElement ? input : null,
  };
}

/**
 * 点击是否落在对话框外（= 点遮罩，D1-04）。
 *
 * `showModal()` 的遮罩点击在事件上表现为 target === dialog，但框内 padding、段落间隙的点击
 * **同样**是 target === dialog——只看 target，用户想点确认时手一偏整框就消失。按坐标判：
 * 落在 dialog 的包围盒外才算遮罩。
 */
function outsideDialog(dialog: HTMLDialogElement, e: MouseEvent): boolean {
  const r = dialog.getBoundingClientRect();
  return e.clientX < r.left || e.clientX > r.right || e.clientY < r.top || e.clientY > r.bottom;
}

/**
 * 弹确认框。`true` = 用户点了确认；Esc / 取消 / 点遮罩都算 `false`。
 * 同一时刻只允许一个：已经开着就直接回 false，避免两个破坏性确认叠在一起。
 */
export function confirmModal(opts: ConfirmOptions): Promise<boolean> {
  const p = parts();
  if (!p) return Promise.resolve(window.confirm(`${opts.title}\n\n${opts.body}`));
  return openModal(p, opts, false);
}

interface PromptOptions {
  title: string;
  /** 可选说明；缺省不显示正文 */
  body?: string;
  /** 输入框初值 */
  value?: string;
  maxLength?: number;
  confirmLabel?: string;
  fallbackFocus?: () => HTMLElement | null;
}

/**
 * 带输入框的对话框（D1-18，替换皮肤预设命名处的 `window.prompt`：WebView2 原生框的标题带宿主
 * 来源、样式与主题都不一致，规范 §4.3 要求 modal 取代原生对话框）。
 * @returns 去掉首尾空白的输入；取消 / Esc / 点遮罩回 null
 */
export async function promptModal(opts: PromptOptions): Promise<string | null> {
  const p = parts();
  if (!p || !p.input) {
    const raw = window.prompt(opts.title, opts.value ?? '');
    return raw === null ? null : raw.trim();
  }
  p.input.value = opts.value ?? '';
  if (opts.maxLength) p.input.maxLength = opts.maxLength;
  else p.input.removeAttribute('maxlength');
  const ok = await openModal(p, { ...opts, body: opts.body ?? '' }, true);
  return ok ? p.input.value.trim() : null;
}

function openModal(p: ModalParts, opts: ConfirmOptions, withInput: boolean): Promise<boolean> {
  if (p.dialog.open) return Promise.resolve(false);

  const returnFocus = document.activeElement instanceof HTMLElement ? document.activeElement : null;
  // 触发元素的稳定身份：关闭时它可能已被整块重建换掉（UI-10），按键再找一次
  const returnKey = focusKeyOf(returnFocus);

  p.title.textContent = opts.title;
  p.body.textContent = opts.body;
  p.body.classList.toggle('hidden', !opts.body);
  p.input?.classList.toggle('hidden', !withInput);
  p.confirm.textContent = opts.confirmLabel ?? t('modal.confirm');
  p.cancel.textContent = opts.cancelLabel ?? t('modal.cancel');
  p.confirm.className = opts.danger ? 'btn danger' : 'btn primary';

  return new Promise<boolean>((resolve) => {
    let settled = false;
    const finish = (value: boolean): void => {
      if (settled) return;
      settled = true;
      p.confirm.removeEventListener('click', onConfirm);
      p.cancel.removeEventListener('click', onCancel);
      p.dialog.removeEventListener('close', onClose);
      p.dialog.removeEventListener('click', onBackdrop);
      p.input?.removeEventListener('keydown', onInputKey);
      if (p.dialog.open) p.dialog.close();
      restoreFocus();
      resolve(value);
    };
    /**
     * 焦点回触发元素；它已脱离文档 / 聚焦不上（菜单项随菜单收起）时依次退到：
     * 同 data-focus-key 的新节点 → 调用方给的落点 → 当前页标题。不让焦点掉回 <body>（UI-10）。
     */
    const restoreFocus = (): void => {
      if (returnFocus?.isConnected) {
        returnFocus.focus();
        if (document.activeElement === returnFocus) return;
      }
      if (returnKey && refocusKey(document, returnKey)) return;
      const fb = opts.fallbackFocus?.();
      if (fb) {
        fb.focus();
        if (document.activeElement === fb) return;
      }
      focusHeading(document.querySelector('.tab.active'));
    };
    const onConfirm = (): void => finish(true);
    const onCancel = (): void => finish(false);
    /** Esc 走原生 close 事件，落在「取消」语义上 */
    const onClose = (): void => finish(false);
    /** 点遮罩关闭：目标是 dialog 本体**且**坐标在框外（框内 padding 也是 dialog 本体） */
    const onBackdrop = (e: MouseEvent): void => {
      if (e.target === p.dialog && outsideDialog(p.dialog, e)) finish(false);
    };
    /** 输入框里回车 = 确认（原生 prompt 的肌肉记忆） */
    const onInputKey = (e: KeyboardEvent): void => {
      if (e.key !== 'Enter' || e.isComposing) return;
      e.preventDefault();
      finish(true);
    };

    p.confirm.addEventListener('click', onConfirm);
    p.cancel.addEventListener('click', onCancel);
    p.dialog.addEventListener('close', onClose);
    p.dialog.addEventListener('click', onBackdrop);
    if (withInput) p.input?.addEventListener('keydown', onInputKey);

    p.dialog.showModal();
    if (withInput && p.input) {
      // 取名框：焦点给输入框并全选初值，直接打字即替换
      p.input.focus();
      p.input.select();
    } else {
      // 默认焦点给「取消」：破坏性动作不该一个回车就执行（§4.3）
      p.cancel.focus();
    }
  });
}

/**
 * i18n 键成对的简写：`modal.<id>.title` / `modal.<id>.body`。
 *
 * IR-E-01：确认键此前 danger 时一律写「此操作不可撤销」，与很多破坏性动作其实可以撤销
 * 的事实矛盾（清除战绩成功后就给「撤销」）。改成动作词：`modal.<id>.confirm`（如「清除」/
 * 「轮换」），没单独收录该键的 id 退回通用的 `modal.confirm`（「确定」），不再假定「不可撤销」。
 */
export function confirmByKey(id: string, danger = true): Promise<boolean> {
  return confirmModal({
    title: t(`modal.${id}.title`),
    body: t(`modal.${id}.body`),
    confirmLabel: danger ? tOr(`modal.${id}.confirm`, t('modal.confirm')) : t('modal.confirm'),
    danger,
  });
}
