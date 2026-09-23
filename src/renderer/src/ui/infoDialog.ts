/**
 * 说明型对话框（F2-12 恢复说明、F2-14 关于）：标题 + 任意正文 + 一排动作按钮 + 「关闭」。
 *
 * 与 ui/modal.ts 的确认框分开：确认框只有「确认 / 取消」两个结果、正文是一段纯文本；
 * 说明框的正文是结构化节点（段落、目录行、来源列表），动作按钮各做各的事。
 * 宿主 `<dialog id="hm-info">` 在 index.html；没有宿主（旧 HTML / 独立面板窗）时返回 false，
 * 调用方自己降级。Esc 关闭与焦点陷阱由 `<dialog>.showModal()` 原生提供，关闭后焦点回到触发元素。
 */
import { t } from '../shared/i18n.js';

export interface InfoDialogAction {
  /** 按钮文案键 */
  labelKey: string;
  run: () => void | Promise<void>;
  /** 点完顺带关框（跳页一类的动作） */
  closes?: boolean;
}

export interface InfoDialogOptions {
  title: string;
  /** 往正文宿主里铺内容（宿主每次打开前清空） */
  build: (body: HTMLElement) => void;
  actions?: readonly InfoDialogAction[];
}

interface InfoParts {
  dialog: HTMLDialogElement;
  title: HTMLElement;
  body: HTMLElement;
  actions: HTMLElement;
  close: HTMLButtonElement;
}

function parts(): InfoParts | null {
  const dialog = document.getElementById('hm-info');
  if (!(dialog instanceof HTMLDialogElement)) return null;
  const title = document.getElementById('hm-info-title');
  const body = document.getElementById('hm-info-body');
  const actions = document.getElementById('hm-info-actions');
  const close = document.getElementById('hm-info-close');
  if (!title || !body || !actions || !(close instanceof HTMLButtonElement)) return null;
  return { dialog, title, body, actions, close };
}

let bound = false;

/** 打开说明框；宿主缺失返回 false */
export function showInfoDialog(opts: InfoDialogOptions): boolean {
  const p = parts();
  if (!p) return false;
  const opener = document.activeElement instanceof HTMLElement ? document.activeElement : null;
  if (!bound) {
    bound = true;
    p.close.addEventListener('click', () => p.dialog.close());
  }
  p.title.textContent = opts.title;
  p.body.replaceChildren();
  opts.build(p.body);
  // 动作按钮排在「关闭」之前；「关闭」常驻
  for (const old of Array.from(p.actions.querySelectorAll('[data-info-action]'))) old.remove();
  for (const act of opts.actions ?? []) {
    const btn = document.createElement('button');
    btn.type = 'button';
    btn.className = 'btn secondary';
    btn.dataset.infoAction = act.labelKey;
    btn.textContent = t(act.labelKey);
    btn.addEventListener('click', () => {
      if (act.closes) p.dialog.close();
      void act.run();
    });
    p.actions.insertBefore(btn, p.close);
  }
  p.dialog.addEventListener('close', () => opener?.isConnected && opener.focus(), { once: true });
  if (!p.dialog.open) {
    if (typeof p.dialog.showModal === 'function') p.dialog.showModal();
    else p.dialog.setAttribute('open', '');
  }
  p.close.focus();
  return true;
}

/** 正文里的一个段落 */
export function infoParagraph(text: string, className = ''): HTMLParagraphElement {
  const p = document.createElement('p');
  if (className) p.className = className;
  p.textContent = text;
  return p;
}
