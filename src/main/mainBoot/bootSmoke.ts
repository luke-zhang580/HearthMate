/**
 * onAppReady 步骤（仅 --smoke）：给主窗 / 悬浮层 webContents 装渲染器探针——
 * 控制台转发、加载失败 / preload 错误 / 渲染进程崩溃即判失败，超时兜底。
 */
import type { WebContents } from 'electron';
import type { AppContext } from '../mainContext';
import { mainWin, overlayWin } from '../mainWindows';
import { windowIsOpen } from '../overlayPolicy';
import {
  smokeConsoleMessagePayload,
  smokeFailLoadIsMainFrame,
  smokePendingCleared,
  smokeRendererNeedsPending,
  smokeShouldNoteRenderer,
  smokeTimeoutPendingCount,
  SMOKE_RENDERER_TIMEOUT_MS,
} from '../smokeArgs';

export function installSmokeRendererProbes(
  ctx: AppContext,
  smoke: boolean,
  finishSmoke: (ok: boolean, detail?: string) => void,
): void {
  if (!smokeShouldNoteRenderer(smoke)) return;
  ctx.smokePendingContents = new Set<WebContents>();
  for (const w of [mainWin, overlayWin]) {
    if (!windowIsOpen(w)) continue;
    const wc = w.webContents;
    if (smokeRendererNeedsPending(ctx.smokeReadyContents, wc)) ctx.smokePendingContents.add(wc);
    // eslint-disable-next-line @typescript-eslint/no-explicit-any
    (wc as any).on('console-message', (...args: unknown[]) => {
      const d = args[1] as { level?: unknown; message?: unknown } | unknown;
      if (smokeConsoleMessagePayload(d)) {
        console.log(`[renderer:${String(d.level)}] ${String(d.message)}`);
      } else {
        console.log('[renderer]', args.slice(1, 3).map(String).join(' '));
      }
    });
    wc.on('did-fail-load', (_event, errorCode, errorDescription, validatedUrl, isMainFrame) => {
      if (smokeFailLoadIsMainFrame(isMainFrame)) {
        finishSmoke(false, `${errorCode} ${errorDescription} ${validatedUrl}`);
      }
    });
    wc.on('preload-error', (_event, preloadPath, error) => {
      finishSmoke(false, `preload-error ${preloadPath} ${String(error)}`);
    });
    wc.on('render-process-gone', (_event, details) => {
      finishSmoke(false, `render-process-gone ${details.reason} ${details.exitCode}`);
    });
  }
  if (smokePendingCleared(ctx.smokePendingContents)) {
    finishSmoke(true);
  } else {
    ctx.smokeExitTimer = setTimeout(() => {
      finishSmoke(false, `timeout pending=${smokeTimeoutPendingCount(ctx.smokePendingContents)}`);
    }, SMOKE_RENDERER_TIMEOUT_MS);
  }
}
