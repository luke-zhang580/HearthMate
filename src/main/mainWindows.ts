/**
 * 主窗 / 悬浮层 / 独立面板窗口生命周期。
 * 资源路径一律相对 mainDir（main.ts 的 __dirname），避免本文件编译到子目录后找错 preload。
 */
import { BrowserWindow, dialog, screen } from 'electron';
import * as path from 'path';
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
  withCompanionForeground,
  windowContentsSendable,
  OVERLAY_HOTKEY_CHANNEL,
  type OverlayHotkeyPayload,
  hsWindowFingerprint,
  hsWindowToVM,
  overlayTargetBounds,
  OVERLAY_ALWAYS_ON_TOP_LEVEL,
  rendererWebPreferences,
  windowIsOpen,
  windowOpenHandlerDeny,
  windowVisibilityAction,
} from './overlayPolicy';
import type { SidecarHsWindow } from './memoryReader';
import type { AppSettings, DipRect, HsWindowVM } from './types';

interface MainWindowsHooks {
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
  /** 侧车最近一帧的炉石窗口快照（物理像素）；未启用 / 读不到时 undefined */
  hsWindow(): SidecarHsWindow | undefined;
  /** 测试注入：本应用是否持有前台。缺省走 BrowserWindow.getFocusedWindow() */
  companionForeground?(): boolean;
  /** 启动时是否直接最小化到托盘（startMinimized 且有托盘） */
  startHidden(): boolean;
  /** 托盘实例是否真的建起来了：关窗改隐藏的硬前提（见 mainWindowCloseShouldHide） */
  trayPresent(): boolean;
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
let extraOppWin: BrowserWindow | null = null;
let extraBgWin: BrowserWindow | null = null;
let extraArenaWin: BrowserWindow | null = null;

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
let overlayIgnoring = true;

/**
 * 跟窗快照缓存（M2）。VM 的 `updatedAt` 只能在内容真变化时推进：侧车帧自带递增 `ts`，
 * 若每次 buildState 都重算 updatedAt，state 指纹每帧都变，广播去重会整个失效。
 */
let hsWindowCache: { key: string; vm: HsWindowVM | undefined } = { key: '\u0000', vm: undefined };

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

/**
 * 侧车快照 → DIP 视图，按内容指纹缓存（协议 v2 §4）。
 * `screen.screenToDipRect` 只在 Windows 上存在，其它平台（本机测试 / macOS）退化为恒等。
 */
export function hsWindowVM(): HsWindowVM | undefined {
  const raw = h().hsWindow();
  const key = hsWindowFingerprint(raw);
  if (key !== hsWindowCache.key) {
    hsWindowCache = { key, vm: hsWindowToVM(raw, toDipRect, Date.now()) };
  }
  return withCompanionForeground(hsWindowCache.vm, companionIsForeground());
}

function companionIsForeground(): boolean {
  const fromHook = h().companionForeground?.();
  if (fromHook !== undefined) return fromHook;
  try {
    const focused = BrowserWindow.getFocusedWindow();
    return !!focused && !focused.isDestroyed();
  } catch {
    return false;
  }
}

/** 本应用焦点变化不会改侧车帧，必须立刻重算显隐，否则切到浏览器会继续盖着。 */
function onCompanionFocusChange(): void {
  updateOverlayVisibility();
  h().broadcast();
}

function toDipRect(rect: DipRect): DipRect {
  const convert = (screen as { screenToDipRect?: (w: null, r: DipRect) => DipRect })
    .screenToDipRect;
  if (process.platform !== 'win32' || typeof convert !== 'function') return rect;
  try {
    return convert.call(screen, null, rect);
  } catch {
    // 显示器刚被拔掉等：退回物理像素，最坏是贴错一次，下一帧即纠正
    return rect;
  }
}

export function overlayShouldShow(): boolean {
  const s = h().settings();
  const scene = overlaySceneFlags(
    h().trackerScene(),
    arenaHasDraftChoices(h().memoryChoices()),
    h().arenaDraftMode(),
  );
  const win = hsWindowVM();
  return overlayShouldShowPolicy({
    overlayEnabled: s.overlayEnabled,
    overlayPreview: s.overlayPreview,
    hideWhenHsExited: hideOverlayWhenHsExited(process.platform, h().hsProcessRunning()),
    inGame: h().gameInGame(),
    ...scene,
    hsForeground: win?.foreground,
    companionForeground: win?.companionForeground,
    hsMinimized: win?.minimized,
    hideWhenUnfocused: s.overlayHideWhenUnfocused,
    streamerMode: s.streamerMode,
  });
}

function applyWindowVisibility(win: BrowserWindow, shouldShow: boolean): void {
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
  // 先贴窗再显隐：showInactive 之前就位，避免用户看到一帧旧位置
  if (overlayShow) applyOverlayGeometry();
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
    // 「启动时最小化到托盘」：没有托盘就必须照常显示，否则应用等于没启动
    if (!smoke && !h().startHidden()) mainWin?.show();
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
    onCompanionFocusChange();
  });
  mainWin.on('blur', () => {
    onCompanionFocusChange();
  });
  mainWin.on('close', (e) => {
    if (
      mainWindowCloseShouldHide(h().isQuitting(), h().settings().minimizeToTray, h().trayPresent())
    ) {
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
  // 建窗即贴炉石客户区（侧车已就绪时）；读不到窗口才回落主显示器工作区
  const wa = overlayBoundsTarget();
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

/** 跟窗目标矩形：侧车给了新鲜且够大的客户区就贴它，否则主显示器工作区（O2 回落） */
function overlayBoundsTarget(): DipRect {
  return overlayTargetBounds({
    hsWindow: hsWindowVM(),
    fallbackWorkArea: screen.getPrimaryDisplay().workArea,
    now: Date.now(),
  });
}

/**
 * 把全屏透明窗贴到炉石客户区（M2/O2/O3）。
 *
 * 此前这里贴的是显示器 workArea：窄边框全屏 + 可见任务栏时窗口比游戏矮约 40px，
 * 而留牌 / 竞技场舞台按窗口 innerHeight 算 1.4H×H，卡位整体偏移，用户只能手拖修正。
 * 贴客户区之后 innerHeight 就是游戏客户区高度，舞台几何自然对齐，不必再改舞台纯函数。
 */
export function applyOverlayGeometry(): void {
  if (!windowIsOpen(overlayWin)) return;
  const target = overlayBoundsTarget();
  const current = overlayWin.getBounds();
  if (overlayBoundsMatchWorkArea(current, target)) return;
  try {
    overlayWin.setBounds(target, false);
  } catch (err) {
    // 显示器刚被拔掉 / 窗口正在销毁：保留上次几何，不要把异常抛回广播链
    console.warn('[overlay] follow window failed', err instanceof Error ? err.message : err);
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

function resolveExtraBounds(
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
  win.on('focus', () => {
    onCompanionFocusChange();
  });
  win.on('blur', () => {
    onCompanionFocusChange();
  });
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

/**
 * 把热键事件推给悬浮层与独立面板（O5）。
 * 主窗不在收件人里：它自己有完整界面，用不着热键事件。
 */
export function sendOverlayHotkey(payload: OverlayHotkeyPayload): void {
  for (const win of [overlayWin, ...extraWindowsList()]) {
    if (!windowContentsSendable(win)) continue;
    try {
      win.webContents.send(OVERLAY_HOTKEY_CHANNEL, payload);
    } catch (err) {
      console.warn('[hotkey] push failed', err instanceof Error ? err.message : err);
    }
  }
}

export function extraDeckWindowReady(): boolean {
  return windowIsOpen(extraDeckWin);
}

export function liveAppWindows(): BrowserWindow[] {
  return [mainWin, overlayWin, extraDeckWin, extraOppWin, extraBgWin, extraArenaWin].filter(
    (w): w is BrowserWindow => windowIsOpen(w),
  );
}
