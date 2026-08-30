/**
 * 主窗 / 悬浮层 / 独立面板窗口生命周期。
 * 资源路径一律相对 mainDir（main.ts 的 __dirname），避免本文件编译到子目录后找错 preload。
 */
import { BrowserWindow, screen, type WebContents } from 'electron';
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
  clipboardWatchEnabled,
  extraPanelNeedsCreate,
  extraPanelSearch,
  extraPanelTitleFallback,
  extraPanelTitleKey,
  extraWindowsShouldClose,
  extraPanelBoundsSettingKey,
  EXTRA_PANELS,
  type ExtraPanel,
  fullscreenOverlayShouldShow,
  hasActiveTimer,
  hideOverlayWhenHsExited,
  isDevToolsToggleKey,
  devToolsToggleShouldBind,
  mainWindowCloseShouldHide,
  mainWindowReadyShouldShow,
  overlayBoundsNeedFit,
  overlayClickThroughIgnore,
  overlayIgnoreMouseOpts,
  overlayIgnoreUnchanged,
  overlaySceneFlags,
  overlayShouldShow as overlayShouldShowPolicy,
  OVERLAY_ALWAYS_ON_TOP_LEVEL,
  rendererWebPreferences,
  windowIsOpen,
  windowOpenHandlerDeny,
  windowVisibilityAction,
  windowVisibilityShouldHide,
  windowVisibilityShouldShow,
} from './overlayPolicy';
import {
  HS_POWERSHELL_TIMEOUT_MS,
  overlayDisplaySyncAllowed,
  overlayHsCenterCallbackOk,
  powershellExePath,
} from './hsPath';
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
  return [extraDeckWin, extraOppWin, extraBgWin, extraArenaWin].filter(
    (w): w is BrowserWindow => windowIsOpen(w),
  );
}
export let overlayIgnoring = true;
export let hsBoundsCheckInFlight = false;
export let hsWindowCenter: { x: number; y: number } | null = null;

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
  if (windowVisibilityShouldShow(action)) win.showInactive();
  else if (windowVisibilityShouldHide(action)) win.hide();
}

export function updateOverlayVisibility(): void {
  const show = overlayShouldShow();
  for (const w of extraWindowsList()) {
    applyWindowVisibility(w, show);
  }
  if (!windowIsOpen(overlayWin)) return;
  const overlayShow = fullscreenOverlayShouldShow({
    extraWindows: h().settings().extraWindows,
    streamerMode: h().settings().streamerMode,
    overlayShouldShow: show,
  });
  applyWindowVisibility(overlayWin, overlayShow);
}

export function applyOverlayIgnore(ignore: boolean): void {
  if (!windowIsOpen(overlayWin)) return;
  const finalIgnore = overlayClickThroughIgnore(h().settings().clickThroughLocked, ignore);
  if (overlayIgnoreUnchanged(finalIgnore, overlayIgnoring)) return;
  overlayIgnoring = finalIgnore;
  overlayWin.setIgnoreMouseEvents(finalIgnore, overlayIgnoreMouseOpts());
}

export function hardenWindow(win: BrowserWindow): void {
  win.webContents.setWindowOpenHandler(() => windowOpenHandlerDeny());
  win.webContents.on('will-navigate', (e) => {
    e.preventDefault();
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
    backgroundColor: '#131120',
    title: 'HearthMate',
    webPreferences: rendererWebPreferences(path.join(mainDir, 'preload.js'), packaged),
  });
  hardenWindow(mainWin);
  h().registerIpcSenderRole(mainWin, 'main');
  void mainWin.loadFile(path.join(mainDir, '../renderer/index.html'));
  h().attachRendererSync(mainWin);
  mainWin.once('ready-to-show', () => {
    if (mainWindowReadyShouldShow(smoke)) mainWin?.show();
  });
  mainWin.on('show', () => {
    if (clipboardWatchEnabled(h().settings().clipboardWatch)) h().pollClipboard();
    h().syncClipboardWatch();
  });
  mainWin.on('hide', () => {
    h().syncClipboardWatch();
  });
  if (devToolsToggleShouldBind(packaged)) {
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
    if (windowIsOpen(overlayWin)) overlayWin.destroy();
    overlayWin = null;
    destroyExtraWindows();
  });
}

export function createOverlayWindow(): void {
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
  void overlayWin.loadFile(path.join(mainDir, '../renderer/overlay.html'));
  h().attachRendererSync(overlayWin);
  overlayWin.on('closed', () => {
    overlayWin = null;
  });
}

export function applyOverlayDisplayForPoint(point: { x: number; y: number }): void {
  if (!windowIsOpen(overlayWin)) return;
  const wa = screen.getDisplayNearestPoint(point).workArea;
  const current = overlayWin.getBounds();
  if (overlayBoundsNeedFit(overlayBoundsMatchWorkArea(current, wa))) {
    overlayWin.setBounds(wa, false);
  }
}

export function syncOverlayToHearthstoneDisplay(): void {
  if (!overlayDisplaySyncAllowed(process.platform, hsBoundsCheckInFlight, h().isQuitting())) return;
  hsBoundsCheckInFlight = true;
  const powershell = powershellExePath(process.env.SystemRoot);
  const script =
    '$sig=\'using System; using System.Runtime.InteropServices; public static class HMWin { ' +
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
      if (!overlayHsCenterCallbackOk(error, h().isQuitting())) return;
      try {
        const center = parseHsWindowCenter(String(stdout));
        if (!hsWindowCenterKnown(center)) return;
        hsWindowCenter = center;
        applyOverlayDisplayForPoint(hsWindowCenter);
      } catch {
        /* 无可见主窗口时保留上次 display */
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
    backgroundColor: '#131120',
    show: false,
    title: h().t(extraPanelTitleKey(panel), extraPanelTitleFallback(panel)),
    webPreferences: rendererWebPreferences(path.join(mainDir, 'preload-overlay.js'), packaged),
  });
  hardenWindow(win);
  h().registerIpcSenderRole(win, 'extra');
  win.setAlwaysOnTop(true, OVERLAY_ALWAYS_ON_TOP_LEVEL);
  void win.loadFile(path.join(mainDir, '../renderer/overlay.html'), {
    search: extraPanelSearch(panel),
  });

  let saveTimer: ReturnType<typeof setTimeout> | null = null;
  const scheduleSaveBounds = () => {
    if (hasActiveTimer(saveTimer)) clearTimeout(saveTimer);
    saveTimer = setTimeout(() => {
      saveTimer = null;
      if (!windowIsOpen(win)) return;
      const bounds = win.getBounds();
      h().setSettings({
        [boundsKey]: extraPanelBoundsPatch(bounds),
      });
    }, EXTRA_PANEL_BOUNDS_SAVE_MS);
  };
  win.on('move', scheduleSaveBounds);
  win.on('resize', scheduleSaveBounds);
  win.on('close', () => {
    if (hasActiveTimer(saveTimer)) {
      clearTimeout(saveTimer);
      saveTimer = null;
    }
    const bounds = win.getBounds();
    h().setSettings({
      [boundsKey]: extraPanelBoundsPatch(bounds),
    });
  });
  h().attachRendererSync(win);
  win.on('closed', () => {
    if (hasActiveTimer(saveTimer)) {
      clearTimeout(saveTimer);
      saveTimer = null;
    }
    setExtraWin(panel, null);
    h().broadcast();
  });
  return win;
}

export function destroyExtraWindows(): void {
  for (const panel of EXTRA_PANELS) {
    const w = extraWinOf(panel);
    if (windowIsOpen(w)) {
      try {
        const bounds = w.getBounds();
        h().setSettings({
          [extraPanelBoundsSettingKey(panel)]: extraPanelBoundsPatch(bounds),
        });
        w.destroy();
      } catch {
        /* ignore */
      }
    }
    setExtraWin(panel, null);
  }
}

export function syncExtraWindows(): void {
  if (extraWindowsShouldClose(h().settings().extraWindows)) {
    destroyExtraWindows();
  } else {
    for (const panel of EXTRA_PANELS) {
      if (extraPanelNeedsCreate(windowIsOpen(extraWinOf(panel)))) {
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

export function windowContentsOf(win: BrowserWindow | null): WebContents | undefined {
  return windowIsOpen(win) ? win.webContents : undefined;
}

/** 仅给热键文案用，避免 overlayPolicy 的热键函数留在 main。 */

