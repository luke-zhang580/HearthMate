/**
 * 主窗 / 悬浮层 / 独立面板窗口生命周期。
 * 资源路径一律相对 mainDir（main.ts 的 __dirname），避免本文件编译到子目录后找错 preload。
 */
import { BrowserWindow, dialog, screen } from 'electron';
import * as path from 'path';
import { execFile } from 'node:child_process';
import { arenaHasDraftChoices } from './arenaPickScore';
import type { IpcRole } from './ipcSchema';
import {
  EXTRA_PANEL_BOUNDS_SAVE_MS,
  EXTRA_WIN_MIN_HEIGHT,
  EXTRA_WIN_MIN_WIDTH,
  extraPanelBoundsPatch,
  extraPanelOffsetX,
  extraPanelRequestedSize,
  extraPanelSavedIsSentinel,
  overlayBoundsMatchWorkArea,
  parseHsWindowCenter,
  hsWindowCenterKnown,
  resolveExtraPanelBounds,
} from './windowBounds';
import {
  extraPanelSearch,
  extraPanelTitleFallback,
  extraPanelTitleKey,
  extraPanelBoundsSettingKey,
  EXTRA_PANELS,
  type ExtraPanel,
  fullscreenOverlayShouldShow,
  attachLostWindowWatchers,
  lostWindowRebuildAllowed,
  LostWindowRebuildGate,
  hasActiveTimer,
  hideOverlayWhenHsExited,
  isDevToolsToggleKey,
  mainWindowCloseShouldHide,
  overlayClickThroughIgnore,
  overlayIgnoreMouseOpts,
  overlaySceneFlags,
  overlayShouldShow as overlayShouldShowPolicy,
  OVERLAY_ALWAYS_ON_TOP_LEVEL,
  rendererWebPreferences,
  windowIsOpen,
  windowOpenHandlerDeny,
  windowVisibilityAction,
} from './overlayPolicy';
import {
  HS_DISPLAY_SYNC_TTL_MS,
  HS_POWERSHELL_TIMEOUT_MS,
  overlayDisplaySyncAllowed,
  overlayDisplaySyncDue,
  overlayHsCenterCallbackOk,
  powershellExePath,
} from './hsPath';
import { overlayDisplayProbeTtlMs } from '../shared/overlay.js';
import type { AppSettings } from './types';

export interface MainWindowsHooks {
  mainDir: string;
  packaged: boolean;
  smoke: boolean;
  settings(): AppSettings;
  setSettings(patch: Partial<AppSettings>): void;
  t(key: string, fallback: string): string;
  trackerScene(): string | undefined;
  gameInGame(): boolean;
  memoryChoices(): unknown;
  arenaDraftMode(): string | undefined;
  hsProcessRunning(): boolean;
  isQuitting(): boolean;
  registerIpcSenderRole(win: BrowserWindow, role: IpcRole): void;
  attachRendererSync(win: BrowserWindow): void;
  pollClipboard(): void;
  syncClipboardWatch(): void;
  broadcast(): void;
}

let hooks: MainWindowsHooks | undefined;

export let mainWin: BrowserWindow | null = null;
export let overlayWin: BrowserWindow | null = null;
export let extraDeckWin: BrowserWindow | null = null;
export let extraOppWin: BrowserWindow | null = null;
export let extraBgWin: BrowserWindow | null = null;
export let extraArenaWin: BrowserWindow | null = null;

function extraWinOf(panel: ExtraPanel): BrowserWindow | null {
  if (panel === 'deck') return extraDeckWin;
  if (panel === 'opp') return extraOppWin;
  if (panel === 'bg') return extraBgWin;
  return extraArenaWin;
}

function setExtraWin(panel: ExtraPanel, win: BrowserWindow | null): void {
  if (panel === 'deck') extraDeckWin = win;
  else if (panel === 'opp') extraOppWin = win;
  else if (panel === 'bg') extraBgWin = win;
  else extraArenaWin = win;
}

function extraWindowsList(): BrowserWindow[] {
  return [extraDeckWin, extraOppWin, extraBgWin, extraArenaWin].filter((w): w is BrowserWindow =>
    windowIsOpen(w),
  );
}
export let overlayIgnoring = true;
export let hsBoundsCheckInFlight = false;
export let hsWindowCenter: { x: number; y: number } | null = null;
/**
 * 最近一次**成功**探到炉石窗口中心的时刻（0 = 从未）。
 * 节流水位自 P2-34 起改看 hsDisplayProbedAt，这里只留作诊断/排障口径（M-03 保留字段）。
 */
export let hsDisplaySyncedAt = 0;
/**
 * 最近一次「发起」跟屏探测的时刻（成功与否都记；0 = 从未）。
 * 节流水位必须记尝试而不是成功，否则失败时 lastSyncAt 恒为 0、
 * overlayDisplaySyncDue 无条件放行，调用点每 8 s 就起一个现场编译 C# 的 powershell（P2-34）。
 */
export let hsDisplayProbedAt = 0;
/** 连续探测失败次数：驱动 overlayDisplayProbeTtlMs 的指数退避，成功即清零 */
export let hsDisplayFailStreak = 0;

/**
 * 我方主动 destroy 的窗口实例（主窗关闭 / 退出 / 崩溃清理）：closed 回调按实例查表，
 * 不依赖 destroy() 是否同步派发 closed（M-24），也不会误标成用户关闭。
 */
const ownedClosing = new WeakSet<BrowserWindow>();
const overlayRebuildGate = new LostWindowRebuildGate();
const extraUserClosing = new Set<ExtraPanel>();
/** 渲染进程崩溃：closed 到达时必须再建，不能当成 owned 吞掉 */
const extraCrashPending = new Set<ExtraPanel>();
const extraRebuildPending = new Set<ExtraPanel>();
const extraRebuildGate = new LostWindowRebuildGate();
/** 主窗渲染进程崩溃后的限频重载闸门（与悬浮层/独立面板的再建同一套预算口径，M-35） */
const mainReloadGate = new LostWindowRebuildGate();
/** 主窗首帧加载失败只弹一次错误框，避免重试风暴里刷屏 */
let mainLoadFailureAnnounced = false;

export function initMainWindows(next: MainWindowsHooks): void {
  hooks = next;
}

export function seedOverlayIgnoring(value: boolean): void {
  overlayIgnoring = value;
}

function h(): MainWindowsHooks {
  if (!hooks) throw new Error('mainWindows: initMainWindows not called');
  return hooks;
}

export function overlayShouldShow(): boolean {
  const s = h().settings();
  const scene = overlaySceneFlags(
    h().trackerScene(),
    arenaHasDraftChoices(h().memoryChoices()),
    h().arenaDraftMode(),
  );
  return overlayShouldShowPolicy({
    overlayEnabled: s.overlayEnabled,
    overlayPreview: s.overlayPreview,
    hideWhenHsExited: hideOverlayWhenHsExited(process.platform, h().hsProcessRunning()),
    inGame: h().gameInGame(),
    ...scene,
  });
}

export function applyWindowVisibility(win: BrowserWindow, shouldShow: boolean): void {
  const action = windowVisibilityAction(shouldShow, win.isVisible());
  if (action === 'show') win.showInactive();
  else if (action === 'hide') win.hide();
}

function fullscreenOverlayWanted(): boolean {
  return fullscreenOverlayShouldShow({
    extraWindows: h().settings().extraWindows,
    streamerMode: h().settings().streamerMode,
    overlayShouldShow: overlayShouldShow(),
  });
}

/** 意外丢失的窗口能否重建：退出中不建；这里只处理非我方关闭、非用户关闭的丢失。 */
function lostRebuildAllowed(shouldBeVisible: boolean): boolean {
  return lostWindowRebuildAllowed({
    isQuitting: h().isQuitting(),
    ownedClose: false,
    userClosed: false,
    shouldBeVisible,
  });
}

function scheduleOverlayRebuild(): void {
  if (!lostRebuildAllowed(fullscreenOverlayWanted())) return;
  const accepted = overlayRebuildGate.request(() => {
    if (h().isQuitting()) return;
    if (windowIsOpen(overlayWin)) return;
    if (!lostRebuildAllowed(fullscreenOverlayWanted())) return;
    try {
      createOverlayWindow();
      if (windowIsOpen(overlayWin)) {
        applyWindowVisibility(overlayWin, fullscreenOverlayWanted());
      }
    } catch (err) {
      console.warn('[overlay] rebuild failed', err instanceof Error ? err.message : err);
    }
  });
  if (!accepted) {
    console.warn('[overlay] rebuild suppressed (crash storm)');
  }
}

function scheduleExtraRebuild(panel: ExtraPanel): void {
  if (!lostRebuildAllowed(h().settings().extraWindows)) return;
  extraRebuildPending.add(panel);
  const accepted = extraRebuildGate.request(() => {
    const panels = [...extraRebuildPending];
    extraRebuildPending.clear();
    if (h().isQuitting() || !h().settings().extraWindows) return;
    const show = overlayShouldShow();
    for (const p of panels) {
      if (windowIsOpen(extraWinOf(p))) continue;
      try {
        setExtraWin(p, createExtraPanelWindow(p));
        const w = extraWinOf(p);
        if (windowIsOpen(w)) applyWindowVisibility(w, show);
      } catch (err) {
        console.warn('[overlay] extra rebuild failed', p, err instanceof Error ? err.message : err);
      }
    }
  });
  if (!accepted) {
    extraRebuildPending.delete(panel);
    console.warn('[overlay] extra rebuild suppressed (crash storm)', panel);
  }
}

function attachOverlayRecovery(): void {
  if (!overlayWin) return;
  const win = overlayWin;
  attachLostWindowWatchers(win, {
    onClosed: () => {
      const owned = ownedClosing.has(win);
      ownedClosing.delete(win);
      if (overlayWin === win) overlayWin = null;
      if (!owned && !h().isQuitting() && !windowIsOpen(overlayWin)) scheduleOverlayRebuild();
    },
    onRenderGone: () => {
      if (h().isQuitting()) return;
      console.warn('[overlay] render-process-gone');
      ownedClosing.add(win);
      try {
        if (windowIsOpen(win)) win.destroy();
      } catch {
        /* destroy 失败仍清引用并尝试再建 */
      }
      if (overlayWin === win) overlayWin = null;
      scheduleOverlayRebuild();
    },
  });
}

export function updateOverlayVisibility(): void {
  const show = overlayShouldShow();
  for (const w of extraWindowsList()) {
    applyWindowVisibility(w, show);
  }
  const overlayShow = fullscreenOverlayShouldShow({
    extraWindows: h().settings().extraWindows,
    streamerMode: h().settings().streamerMode,
    overlayShouldShow: show,
  });
  if (!windowIsOpen(overlayWin)) {
    if (overlayShow && !h().isQuitting()) scheduleOverlayRebuild();
    return;
  }
  applyWindowVisibility(overlayWin, overlayShow);
}

export function applyOverlayIgnore(ignore: boolean): void {
  if (!windowIsOpen(overlayWin)) return;
  const finalIgnore = overlayClickThroughIgnore(h().settings().clickThroughLocked, ignore);
  if (finalIgnore === overlayIgnoring) return;
  overlayIgnoring = finalIgnore;
  overlayWin.setIgnoreMouseEvents(finalIgnore, overlayIgnoreMouseOpts());
}

/**
 * 渲染器只加载本地 file:// 页面：拒绝弹新窗、顶层与子框架导航、以及 <webview> 挂载（M-23）。
 * 当前没有远程内容，这些是纵深防御，不改变现有页面行为。
 */
export function hardenWindow(win: BrowserWindow): void {
  win.webContents.setWindowOpenHandler(() => windowOpenHandlerDeny());
  win.webContents.on('will-navigate', (e) => {
    e.preventDefault();
  });
  win.webContents.on('will-frame-navigate', (e) => {
    e.preventDefault();
  });
  win.webContents.on('will-attach-webview', (e) => {
    e.preventDefault();
  });
}

/**
 * 主窗渲染进程崩溃 / 首帧加载失败的恢复与透出（P2-35）。
 *
 * 此前 createMainWindow 只挂了 ready-to-show/show/hide/focus/close/closed：
 * webContents 上既没有 render-process-gone 也没有 did-fail-load，loadFile 还是
 * fire-and-forget。渲染进程 OOM / GPU 崩溃后 BrowserWindow 还在、页面变空白，
 * 托盘「显示主窗口」只会把白屏窗拿到前台，state 广播照发给一个已死的 webContents，
 * 用户没有任何提示。悬浮层（attachOverlayRecovery）与独立面板（attachLostWindowWatchers）
 * 早就有这套，主窗是唯一缺口。
 */
function announceMainLoadFailure(detail: string): void {
  if (mainLoadFailureAnnounced || h().isQuitting() || h().smoke) return;
  mainLoadFailureAnnounced = true;
  const title = h().t('win.mainLoadFailedTitle', 'HearthMate failed to load');
  const body = h().t(
    'win.mainLoadFailedBody',
    'The main window could not load its interface. Please restart HearthMate.',
  );
  try {
    dialog.showErrorBox(title, `${body}\n\n${detail}`);
  } catch (err) {
    console.warn('[main] showErrorBox failed', err instanceof Error ? err.message : err);
  }
}

function attachMainWindowRecovery(win: BrowserWindow): void {
  win.webContents.on('render-process-gone', (_e, details) => {
    if (h().isQuitting()) return;
    console.warn('[main] render-process-gone', details.reason);
    const accepted = mainReloadGate.request(() => {
      if (h().isQuitting() || !windowIsOpen(win)) return;
      try {
        win.reload();
      } catch (err) {
        console.warn('[main] reload failed', err instanceof Error ? err.message : err);
      }
    });
    if (!accepted) {
      console.warn('[main] reload suppressed (crash storm)');
      announceMainLoadFailure(`render-process-gone: ${details.reason}`);
    }
  });
  win.webContents.on('did-fail-load', (_e, code, desc, url, isMainFrame) => {
    // ERR_ABORTED(-3)：hardenWindow 拦下的导航等，不是加载失败
    if (!isMainFrame || code === -3 || h().isQuitting()) return;
    console.warn(`[main] did-fail-load ${code} ${desc} ${url}`);
    announceMainLoadFailure(`${desc || 'load failed'} (${code})`);
  });
}

/** loadFile 是 Promise：不接管就落到 unhandledRejection，生产分支只剩一行 warn */
function loadRendererPage(
  win: BrowserWindow,
  file: string,
  opts: { search?: string } | undefined,
  tag: string,
  onFail?: (detail: string) => void,
): void {
  const p = opts ? win.loadFile(file, opts) : win.loadFile(file);
  void p.catch((err: unknown) => {
    const detail = err instanceof Error ? err.message : String(err);
    console.warn(`[${tag}] loadFile failed:`, detail);
    onFail?.(detail);
  });
}

export function createMainWindow(): void {
  const { mainDir, packaged, smoke } = h();
  mainWin = new BrowserWindow({
    width: 1000,
    height: 700,
    minWidth: 820,
    minHeight: 600,
    show: false,
    autoHideMenuBar: true,
    backgroundColor: '#151517',
    title: 'HearthMate',
    webPreferences: rendererWebPreferences(path.join(mainDir, 'preload.js'), packaged),
  });
  hardenWindow(mainWin);
  attachMainWindowRecovery(mainWin);
  h().registerIpcSenderRole(mainWin, 'main');
  loadRendererPage(
    mainWin,
    path.join(mainDir, '../renderer/index.html'),
    undefined,
    'main',
    announceMainLoadFailure,
  );
  h().attachRendererSync(mainWin);
  mainWin.once('ready-to-show', () => {
    if (!smoke) mainWin?.show();
  });
  mainWin.on('show', () => {
    if (h().settings().clipboardWatch) h().pollClipboard();
    h().syncClipboardWatch();
  });
  mainWin.on('hide', () => {
    h().syncClipboardWatch();
  });
  if (!packaged) {
    mainWin.webContents.on('before-input-event', (_e, input) => {
      if (isDevToolsToggleKey(input)) {
        mainWin?.webContents.toggleDevTools();
      }
    });
  }
  mainWin.on('focus', () => {
    mainWin?.flashFrame(false);
  });
  mainWin.on('close', (e) => {
    if (mainWindowCloseShouldHide(h().isQuitting(), h().settings().minimizeToTray)) {
      e.preventDefault();
      mainWin?.hide();
    }
  });
  mainWin.on('closed', () => {
    mainWin = null;
    overlayRebuildGate.cancelPending();
    extraRebuildGate.cancelPending();
    mainReloadGate.cancelPending();
    if (windowIsOpen(overlayWin)) {
      ownedClosing.add(overlayWin);
      overlayWin.destroy();
    }
    overlayWin = null;
    destroyExtraWindows();
  });
}

export function createOverlayWindow(): void {
  if (windowIsOpen(overlayWin)) return;
  const { mainDir, packaged } = h();
  const wa = screen.getPrimaryDisplay().workArea;
  overlayWin = new BrowserWindow({
    x: wa.x,
    y: wa.y,
    width: wa.width,
    height: wa.height,
    transparent: true,
    frame: false,
    resizable: false,
    movable: false,
    skipTaskbar: true,
    focusable: false,
    hasShadow: false,
    show: false,
    webPreferences: rendererWebPreferences(path.join(mainDir, 'preload-overlay.js'), packaged),
  });
  hardenWindow(overlayWin);
  h().registerIpcSenderRole(overlayWin, 'overlay');
  overlayWin.setAlwaysOnTop(true, OVERLAY_ALWAYS_ON_TOP_LEVEL);
  overlayWin.setIgnoreMouseEvents(true, overlayIgnoreMouseOpts());
  overlayIgnoring = true;
  loadRendererPage(
    overlayWin,
    path.join(mainDir, '../renderer/overlay.html'),
    undefined,
    'overlay',
  );
  h().attachRendererSync(overlayWin);
  attachOverlayRecovery();
}

export function applyOverlayDisplayForPoint(point: { x: number; y: number }): void {
  if (!windowIsOpen(overlayWin)) return;
  const wa = screen.getDisplayNearestPoint(point).workArea;
  const current = overlayWin.getBounds();
  if (!overlayBoundsMatchWorkArea(current, wa)) {
    overlayWin.setBounds(wa, false);
  }
}

/**
 * 显示器增删 / 分辨率变化后：把每个独立面板按当前坐标重新夹进最近的可用工作区（M-05）。
 * 面板 move 事件会触发既有的 500ms 防抖落盘，写回的就是修正后的坐标。
 */
export function refitExtraWindowsToDisplays(): void {
  for (const panel of EXTRA_PANELS) {
    const win = extraWinOf(panel);
    if (!windowIsOpen(win)) continue;
    const b = win.getBounds();
    const next = resolveExtraBounds(
      { x: b.x, y: b.y, w: b.width, h: b.height },
      extraPanelOffsetX(panel),
    );
    if (next.x !== b.x || next.y !== b.y || next.width !== b.width || next.height !== b.height) {
      win.setBounds(next, false);
    }
  }
}

/**
 * 跟随炉石窗口所在显示器（M-03）：只在炉石进程状态变化 / display 事件（force）或 TTL 到期时
 * 才 spawn PowerShell；悬浮层根本不需要显示时一律不探。
 */
export function syncOverlayToHearthstoneDisplay(
  opts: { force?: boolean; now?: number } = {},
): void {
  if (!overlayDisplaySyncAllowed(process.platform, hsBoundsCheckInFlight, h().isQuitting())) return;
  const now = opts.now ?? Date.now();
  if (
    !overlayDisplaySyncDue({
      hsRunning: h().hsProcessRunning(),
      overlayWanted: windowIsOpen(overlayWin) && overlayShouldShow(),
      force: !!opts.force,
      // 水位取「上次尝试」而非「上次成功」：失败也算探过一次（P2-34）
      lastSyncAt: hsDisplayProbedAt,
      now,
      ttlMs: overlayDisplayProbeTtlMs(hsDisplayFailStreak, HS_DISPLAY_SYNC_TTL_MS),
    })
  ) {
    return;
  }
  hsBoundsCheckInFlight = true;
  hsDisplayProbedAt = now;
  const powershell = powershellExePath(process.env.SystemRoot);
  const script =
    "$sig='using System; using System.Runtime.InteropServices; public static class HMWin { " +
    '[StructLayout(LayoutKind.Sequential)] public struct RECT { public int L,T,R,B; } ' +
    '[DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r); }\';' +
    'Add-Type -TypeDefinition $sig -ErrorAction SilentlyContinue;' +
    '$p=Get-Process Hearthstone -ErrorAction SilentlyContinue | Where-Object {$_.MainWindowHandle -ne 0} | Select-Object -First 1;' +
    'if($p){$r=New-Object HMWin+RECT;if([HMWin]::GetWindowRect($p.MainWindowHandle,[ref]$r)){' +
    '@{x=[int](($r.L+$r.R)/2);y=[int](($r.T+$r.B)/2)}|ConvertTo-Json -Compress}}';
  execFile(
    powershell,
    ['-NoLogo', '-NoProfile', '-NonInteractive', '-Command', script],
    { windowsHide: true, timeout: HS_POWERSHELL_TIMEOUT_MS },
    (error, stdout) => {
      hsBoundsCheckInFlight = false;
      if (!overlayHsCenterCallbackOk(error, h().isQuitting())) {
        // 退出中不计账（不是探测失败）；execFile 出错（超时 / 受限执行策略）才退避
        if (!h().isQuitting()) hsDisplayFailStreak += 1;
        return;
      }
      let center: { x: number; y: number } | undefined;
      try {
        center = parseHsWindowCenter(String(stdout));
      } catch {
        center = undefined;
      }
      if (!hsWindowCenterKnown(center)) {
        // 登录/加载期 MainWindowHandle 仍为 0 等：保留上次 display，并退避下一次探测
        hsDisplayFailStreak += 1;
        return;
      }
      hsDisplayFailStreak = 0;
      hsWindowCenter = center;
      hsDisplaySyncedAt = Date.now();
      try {
        applyOverlayDisplayForPoint(hsWindowCenter);
      } catch (err) {
        // 显示器刚被拔掉等：保留上次 display，别让 execFile 回调里抛出去
        console.warn('[overlay] follow display failed', err instanceof Error ? err.message : err);
      }
    },
  );
}

export function resolveExtraBounds(
  saved: { x: number; y: number; w: number; h: number },
  offsetX: number,
): { x: number; y: number; width: number; height: number } {
  const { width: requestedWidth, height: requestedHeight } = extraPanelRequestedSize(saved);
  const wa = extraPanelSavedIsSentinel(saved)
    ? screen.getPrimaryDisplay().workArea
    : screen.getDisplayMatching({
        x: saved.x,
        y: saved.y,
        width: requestedWidth,
        height: requestedHeight,
      }).workArea;
  return resolveExtraPanelBounds(saved, offsetX, wa);
}

export function createExtraPanelWindow(panel: ExtraPanel): BrowserWindow {
  const { mainDir, packaged } = h();
  const boundsKey = extraPanelBoundsSettingKey(panel);
  const b = resolveExtraBounds(h().settings()[boundsKey], extraPanelOffsetX(panel));
  const win = new BrowserWindow({
    x: b.x,
    y: b.y,
    width: b.width,
    height: b.height,
    minWidth: EXTRA_WIN_MIN_WIDTH,
    minHeight: EXTRA_WIN_MIN_HEIGHT,
    frame: false,
    alwaysOnTop: true,
    skipTaskbar: false,
    resizable: true,
    backgroundColor: '#151517',
    show: false,
    title: h().t(extraPanelTitleKey(panel), extraPanelTitleFallback(panel)),
    webPreferences: rendererWebPreferences(path.join(mainDir, 'preload-overlay.js'), packaged),
  });
  hardenWindow(win);
  h().registerIpcSenderRole(win, 'extra');
  win.setAlwaysOnTop(true, OVERLAY_ALWAYS_ON_TOP_LEVEL);
  loadRendererPage(
    win,
    path.join(mainDir, '../renderer/overlay.html'),
    { search: extraPanelSearch(panel) },
    `extra:${panel}`,
  );

  let saveTimer: ReturnType<typeof setTimeout> | null = null;
  const scheduleSaveBounds = () => {
    if (hasActiveTimer(saveTimer)) clearTimeout(saveTimer);
    saveTimer = setTimeout(() => {
      saveTimer = null;
      if (!windowIsOpen(win)) return;
      const bounds = win.getBounds();
      // setSettings 写盘失败会抛（含读失败会话的拒写）；定时器/Electron 事件回调
      // 里的未捕获异常会打穿主进程，这里降级为告警，边界丢失可容忍。
      try {
        h().setSettings({
          [boundsKey]: extraPanelBoundsPatch(bounds),
        });
      } catch (err) {
        console.warn('[extra] save bounds failed', err instanceof Error ? err.message : err);
      }
    }, EXTRA_PANEL_BOUNDS_SAVE_MS);
  };
  win.on('move', scheduleSaveBounds);
  win.on('resize', scheduleSaveBounds);
  win.on('close', () => {
    if (hasActiveTimer(saveTimer)) {
      clearTimeout(saveTimer);
      saveTimer = null;
    }
    // 先记录「用户主动关闭」再做可能抛错的落盘：否则保存失败会中断本回调，
    // 窗口被误判为异常消失而自动重建，用户关不掉面板。
    if (!ownedClosing.has(win) && !h().isQuitting()) extraUserClosing.add(panel);
    const bounds = win.getBounds();
    try {
      h().setSettings({
        [boundsKey]: extraPanelBoundsPatch(bounds),
      });
    } catch (err) {
      console.warn('[extra] save bounds on close failed', err instanceof Error ? err.message : err);
    }
  });
  h().attachRendererSync(win);
  attachLostWindowWatchers(win, {
    onClosed: () => {
      if (hasActiveTimer(saveTimer)) {
        clearTimeout(saveTimer);
        saveTimer = null;
      }
      const crashed = extraCrashPending.has(panel);
      extraCrashPending.delete(panel);
      const userClosed = extraUserClosing.has(panel);
      extraUserClosing.delete(panel);
      const owned = ownedClosing.has(win);
      ownedClosing.delete(win);
      if (extraWinOf(panel) === win) setExtraWin(panel, null);
      if (
        !h().isQuitting() &&
        !windowIsOpen(extraWinOf(panel)) &&
        (crashed || (!owned && !userClosed))
      ) {
        scheduleExtraRebuild(panel);
      }
      h().broadcast();
    },
    onRenderGone: () => {
      if (h().isQuitting()) return;
      console.warn('[overlay] extra render-process-gone', panel);
      extraUserClosing.delete(panel);
      extraCrashPending.add(panel);
      ownedClosing.add(win);
      try {
        if (windowIsOpen(win)) win.destroy();
      } catch {
        /* ignore */
      }
    },
  });
  return win;
}

/** 四个面板的边界先收齐再一次原子写 settings（M-16），随后逐个 destroy。 */
export function destroyExtraWindows(): void {
  extraRebuildGate.cancelPending();
  extraRebuildPending.clear();
  extraCrashPending.clear();
  const patch: Partial<AppSettings> = {};
  const open: { panel: ExtraPanel; win: BrowserWindow }[] = [];
  for (const panel of EXTRA_PANELS) {
    extraUserClosing.delete(panel);
    const w = extraWinOf(panel);
    if (!windowIsOpen(w)) continue;
    ownedClosing.add(w);
    open.push({ panel, win: w });
    try {
      patch[extraPanelBoundsSettingKey(panel)] = extraPanelBoundsPatch(w.getBounds());
    } catch {
      /* getBounds 失败：该面板边界不入本次落盘 */
    }
  }
  if (Object.keys(patch).length) {
    try {
      h().setSettings(patch);
    } catch (err) {
      console.warn(
        '[extra] save bounds on destroy failed',
        err instanceof Error ? err.message : err,
      );
    }
  }
  for (const { panel, win } of open) {
    try {
      win.destroy();
    } catch {
      /* ignore */
    }
    setExtraWin(panel, null);
  }
}

export function syncExtraWindows(): void {
  if (!h().settings().extraWindows) {
    destroyExtraWindows();
  } else {
    for (const panel of EXTRA_PANELS) {
      if (!windowIsOpen(extraWinOf(panel))) {
        setExtraWin(panel, createExtraPanelWindow(panel));
      }
    }
  }
  updateOverlayVisibility();
}

export function extraDeckWindowReady(): boolean {
  return windowIsOpen(extraDeckWin);
}

export function liveAppWindows(): BrowserWindow[] {
  return [mainWin, overlayWin, extraDeckWin, extraOppWin, extraBgWin, extraArenaWin].filter(
    (w): w is BrowserWindow => windowIsOpen(w),
  );
}
