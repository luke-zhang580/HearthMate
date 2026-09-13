/**
 * 致命错误兜底（R-02 / O-02；主窗 app.ts 与悬浮层 overlay.ts 共用）：
 * - main().catch(showFatalBanner)：入口初始化失败（getState 拒绝、事件绑定抛错）；
 * - 全局 unhandledrejection / error：任何未处理的 Promise 拒绝与未捕获异常。
 * 提示落在页面顶部可见横幅；state 可能为 null（getState 失败），文案走 fmtOr 英文回退，
 * locale 就绪时双语（fatal.init / fatal.unhandled / fatal.dismiss）。
 * 页面没有 #fatal-banner 节点时动态创建（悬浮层 HTML 无需改动，样式由各窗口 CSS 的 .fatal-banner 提供）。
 */
import { fmtOr, tOr } from './i18n.js';
import { errorText } from '../../../shared/format.js';

export type FatalKind = 'init' | 'unhandled';

function ensureBanner(): { banner: HTMLElement; text: HTMLElement } {
  let banner = document.getElementById('fatal-banner');
  let text = document.getElementById('fatal-banner-text');
  if (banner && text) return { banner, text };
  banner = document.createElement('div');
  banner.id = 'fatal-banner';
  // FINAL-SPEC §4.3「Banner」：横幅统一走 .banner.err，高 44、左 20px 图标、-soft 底 + 下 1px -line。
  // 旧类名 .fatal-banner 保留（各窗口 CSS 与测试都认它）。
  banner.className = 'banner err fatal fatal-banner hidden';
  banner.setAttribute('role', 'alert');
  // 无对应 CSS 的窗口也要可见：最小内联样式。颜色改走 token，值与 .banner.err 同口径；
  // token 取不到时（tokens.css 没加载）由 color-mix 的第二参数与 currentColor 兜底成深红。
  banner.style.cssText =
    'position:fixed;top:0;left:0;right:0;z-index:var(--z-fatal,1100);display:flex;' +
    'align-items:center;gap:12px;min-height:44px;padding:0 16px;' +
    'background:var(--hm-err-soft,rgba(120,24,32,.94));color:var(--hm-err-text,#fff);' +
    'border-bottom:1px solid var(--hm-err-line,transparent);' +
    'font:13px/1.4 var(--hm-font,sans-serif)';
  const icon = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
  icon.setAttribute('class', 'ic lg f');
  icon.setAttribute('aria-hidden', 'true');
  const use = document.createElementNS('http://www.w3.org/2000/svg', 'use');
  use.setAttribute('href', '#i-err-f');
  icon.append(use);
  text = document.createElement('span');
  text.id = 'fatal-banner-text';
  text.className = 'txt';
  const dismiss = document.createElement('button');
  dismiss.type = 'button';
  dismiss.id = 'fatal-banner-dismiss';
  dismiss.className = 'btn ghost';
  // 文案槽结构与 index.html 一致：图标是兄弟 <svg>，文案在内层 <span>（§2.4 按钮结构）
  const closeIcon = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
  closeIcon.setAttribute('class', 'ic');
  closeIcon.setAttribute('aria-hidden', 'true');
  const closeUse = document.createElementNS('http://www.w3.org/2000/svg', 'use');
  closeUse.setAttribute('href', '#i-close');
  closeIcon.append(closeUse);
  const label = document.createElement('span');
  label.textContent = tOr('fatal.dismiss', 'Dismiss');
  dismiss.append(closeIcon, label);
  banner.append(icon, text, dismiss);
  document.body.prepend(banner);
  bindDismiss(dismiss);
  return { banner, text };
}

let dismissBound: HTMLElement | null = null;
function bindDismiss(btn: HTMLElement | null): void {
  if (!btn || dismissBound === btn) return;
  dismissBound = btn;
  btn.addEventListener('click', () => {
    document.getElementById('fatal-banner')?.classList.add('hidden');
  });
}

/** 页面顶部可见提示；重复调用覆盖为最新一条 */
export function showFatalBanner(err: unknown, kind: FatalKind = 'init'): void {
  console.error('[renderer] fatal', kind, err);
  let nodes: { banner: HTMLElement; text: HTMLElement };
  try {
    nodes = ensureBanner();
  } catch {
    return;
  }
  const detail = errorText(err);
  nodes.text.textContent =
    kind === 'init'
      ? fmtOr('fatal.init', 'HearthMate failed to initialize: {err}', { err: detail })
      : fmtOr('fatal.unhandled', 'Unexpected error: {err}', { err: detail });
  nodes.banner.classList.remove('hidden');
  // .hidden 由各窗口 CSS 定义；动态创建的横幅用内联 display 兜底
  nodes.banner.style.display = '';
}

/** 全局兜底：在入口模块顶层调用一次（main() 之前） */
export function bindFatalHandlers(): void {
  window.addEventListener('unhandledrejection', (e) => {
    showFatalBanner(e.reason, 'unhandled');
  });
  window.addEventListener('error', (e) => {
    showFatalBanner(e.error ?? e.message, 'unhandled');
  });
  bindDismiss(document.getElementById('fatal-banner-dismiss'));
}
