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
import { t } from '../shared/i18n.js';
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
}

function parts(): ModalParts | null {
  const dialog = document.getElementById('hm-modal');
  if (!(dialog instanceof HTMLDialogElement)) return null;
  const title = document.getElementById('hm-modal-title');
  const body = document.getElementById('hm-modal-body');
  const confirm = document.getElementById('hm-modal-confirm');
  const cancel = document.getElementById('hm-modal-cancel');
  if (
    !title ||
    !body ||
    !(confirm instanceof HTMLButtonElement) ||
    !(cancel instanceof HTMLButtonElement)
  )
    return null;
  return { dialog, title, body, confirm, cancel };
}

/**
 * 弹确认框。`true` = 用户点了确认；Esc / 取消 / 点遮罩都算 `false`。
 * 同一时刻只允许一个：已经开着就直接回 false，避免两个破坏性确认叠在一起。
 */
export function confirmModal(opts: ConfirmOptions): Promise<boolean> {
  const p = parts();
  if (!p) return Promise.resolve(window.confirm(`${opts.title}\n\n${opts.body}`));
  if (p.dialog.open) return Promise.resolve(false);

  const returnFocus = document.activeElement instanceof HTMLElement ? document.activeElement : null;
  // 触发元素的稳定身份：关闭时它可能已被整块重建换掉（UI-10），按键再找一次
  const returnKey = focusKeyOf(returnFocus);

  p.title.textContent = opts.title;
  p.body.textContent = opts.body;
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
    /** 点遮罩关闭：dialog 本体的点击落在 backdrop 上（内容区是子元素） */
    const onBackdrop = (e: MouseEvent): void => {
      if (e.target === p.dialog) finish(false);
    };

    p.confirm.addEventListener('click', onConfirm);
    p.cancel.addEventListener('click', onCancel);
    p.dialog.addEventListener('close', onClose);
    p.dialog.addEventListener('click', onBackdrop);

    p.dialog.showModal();
    // 默认焦点给「取消」：破坏性动作不该一个回车就执行（§4.3）
    p.cancel.focus();
  });
}

/** i18n 键成对的简写：`modal.<id>.title` / `modal.<id>.body` */
export function confirmByKey(id: string, danger = true): Promise<boolean> {
  return confirmModal({
    title: t(`modal.${id}.title`),
    body: t(`modal.${id}.body`),
    confirmLabel: danger ? t('modal.danger') : t('modal.confirm'),
    danger,
  });
}
