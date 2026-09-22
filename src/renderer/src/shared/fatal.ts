/**
 * 致命错误兜底（R-02 / O-02；主窗 app.ts 与悬浮层 overlay.ts 共用）：
 * - main().catch(showFatalBanner)：入口初始化失败（getState 拒绝、事件绑定抛错）；
 * - 全局 unhandledrejection / error：任何未处理的 Promise 拒绝与未捕获异常。
 * 提示落在页面顶部可见横幅；state 可能为 null（getState 失败），文案走 fmtOr 英文回退，
 * locale 就绪时双语（fatal.init / fatal.unhandled / fatal.dismiss）。
 * 页面没有 #fatal-banner 节点时动态创建（悬浮层 HTML 无需改动，样式由各窗口 CSS 的 .fatal-banner 提供）。
 *
 * EN-07：release 包没有 stderr，渲染层异常只在 devtools 里可见。入口模块拿到 api 后调一次
 * `setRendererLogSink`，此后横幅之外每条异常同时经 `renderer-log` 落到主进程滚动日志
 * （主进程侧按条数 / 秒限流，超额只计数）。sink 就位前的异常先排进一个小缓冲，就位时补发。
 */
import { fmtOr, tOr } from './i18n.js';
import { errorText } from '../../../shared/format.js';
import { svgIcon } from './dom.js';

type FatalKind = 'init' | 'unhandled';

/** 渲染层日志出口：`api.rendererLog`。 */
export type RendererLogSink = (level: 'error' | 'warn', message: string) => unknown;

/** 单条上报的长度上限（主进程另有截断；这里先截，免得一条巨型栈占满 IPC）。 */
export const RENDERER_LOG_MAX_CHARS = 4000;
/** sink 就位前最多缓冲几条（入口模块初始化期的异常）。 */
const PENDING_MAX = 10;

let logSink: RendererLogSink | null = null;
const pending: Array<[level: 'error' | 'warn', message: string]> = [];

function deliver(sink: RendererLogSink, level: 'error' | 'warn', message: string): void {
  try {
    const out = sink(level, message);
    // 日志通道自己失败不能再制造一条未处理拒绝（否则 unhandledrejection → 上报 → 拒绝 … 循环）
    if (out && typeof (out as Promise<unknown>).catch === 'function') {
      (out as Promise<unknown>).catch(() => undefined);
    }
  } catch {
    // 同上：吞掉
  }
}

/** 设定 / 清除日志出口；设定时把缓冲里的早期异常按序补发。 */
export function setRendererLogSink(sink: RendererLogSink | null): void {
  logSink = sink;
  if (!sink) return;
  for (const [level, message] of pending.splice(0)) deliver(sink, level, message);
}

/** 一条异常的上报正文：`<kind>: <消息>` + 栈（有则附），截到上限。 */
export function rendererLogText(kind: string, err: unknown): string {
  const stack = err instanceof Error && typeof err.stack === 'string' ? `\n${err.stack}` : '';
  return `${kind}: ${errorText(err)}${stack}`.slice(0, RENDERER_LOG_MAX_CHARS);
}

/** 把一条渲染层异常交给主进程日志（sink 未就位时缓冲，满了丢最老的）。 */
export function reportRendererError(kind: string, err: unknown): void {
  const message = rendererLogText(kind, err);
  if (logSink) {
    deliver(logSink, 'error', message);
    return;
  }
  if (pending.length >= PENDING_MAX) pending.shift();
  pending.push(['error', message]);
}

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
  const icon = svgIcon('i-err-f', 'ic lg f');
  text = document.createElement('span');
  text.id = 'fatal-banner-text';
  text.className = 'txt';
  const dismiss = document.createElement('button');
  dismiss.type = 'button';
  dismiss.id = 'fatal-banner-dismiss';
  dismiss.className = 'btn ghost';
  // 文案槽结构与 index.html 一致：图标是兄弟 <svg>，文案在内层 <span>（§2.4 按钮结构）
  const closeIcon = svgIcon('i-close');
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
  reportRendererError(`[renderer] ${kind}`, err);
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
