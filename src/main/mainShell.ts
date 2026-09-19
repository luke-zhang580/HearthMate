/**
 * 托盘、热键、剪贴板卡组码、开机启动、GitHub 更新检查。
 */
import { app, clipboard, globalShortcut, Menu, nativeImage, Tray } from 'electron';
import type { AppContext } from './mainContext';
import {
  githubReleaseShouldNotify,
  githubReleasesLatestUrl,
  runGithubUpdateCheck,
  UPDATE_CHECK_DELAY_MS,
  updateCheckAllowed,
} from './version';
import { fetchJsonLimited } from './fetchSafe';
import { clipboardDeckIfChanged, clipboardDeckShouldNotify } from './deckstring';
import { autoLaunchLoginSettings, autoLaunchNeedsWrite } from './settingsSchema';
import { applyOverlayIgnore, mainWin, seedOverlayIgnoring, sendOverlayHotkey } from './mainWindows';
import { trayIconDataUrl } from './trayIcon';
import {
  clipboardPollIntervalMs,
  clipboardHiddenToTray,
  instancePresent,
  trayDisabledShouldRevealMain,
  overlayHotkeyAccel,
  overlayIgnoringForceRefreshSeed,
  nextDeckCode,
  OVERLAY_HOTKEY_BINDINGS,
  hasActiveTimer,
  windowIsOpen,
  settingEnabled,
  clipboardPollIntervalUnchanged,
  updateCheckShouldSchedule,
} from './overlayPolicy';

/** 托盘图标尺寸：Windows 托盘按 DPI 取 16/20/24/32，给 32 让系统自己缩 */
const TRAY_ICON_SIZE = 32;

export interface MainShellHost {
  ctx: AppContext;
  smoke: boolean;
  broadcast(): void;
  readAppVersion(): string;
  updateRepo: string;
  updateCheckMaxBytes: number;
}

let host: MainShellHost;

export function initMainShell(h: MainShellHost): void {
  host = h;
}

/**
 * 注册全部全局热键（O5）：整层开关 + 锁定穿透 + 逐面板显隐 + 切换下一套卡组。
 *
 * 失败（被别的程序占用）只记第一个失败的加速键给状态页，其余照常注册——
 * 一个键被占用不该把整组热键都废掉。
 */
export function registerOverlayHotkey(): void {
  try {
    globalShortcut.unregisterAll();
  } catch {
    /* ignore */
  }
  let firstFailed: string | undefined;
  const register = (raw: string | undefined, run: () => void): void => {
    const accel = overlayHotkeyAccel(raw);
    if (!accel) return;
    try {
      const ok = globalShortcut.register(accel, () => {
        try {
          run();
        } catch (err) {
          // settings 读失败拒写会抛；未捕获会打穿主进程
          console.warn('[hotkey] action failed', accel, err);
        }
      });
      if (ok) return;
      console.warn('[hotkey] register failed:', accel);
    } catch (err) {
      console.warn('[hotkey] register error:', accel, err);
    }
    firstFailed ??= accel;
  };

  const s = host.ctx.settings.all;
  register(s.hotkeyToggleOverlay, () => {
    host.ctx.settings.set({ overlayEnabled: !host.ctx.settings.all.overlayEnabled });
    syncTrayMenu();
    host.broadcast();
  });
  for (const binding of OVERLAY_HOTKEY_BINDINGS) {
    register(s[binding.setting], () => {
      if (binding.payload.action === 'toggle-lock') toggleClickThroughLock();
      else if (binding.payload.action === 'next-deck') switchToNextDeck();
      sendOverlayHotkey(binding.payload);
    });
  }
  setHotkeyRegisterError(firstFailed);
}

/** 锁定 / 解锁鼠标穿透（O5）：权威动作在主进程，改设置后立即应用到悬浮层 */
export function toggleClickThroughLock(): void {
  const locked = !host.ctx.settings.all.clickThroughLocked;
  host.ctx.settings.set({ clickThroughLocked: locked });
  // 与 set-setting 同口径：先把 ignoring 置成与目标相反，applyOverlayIgnore 才会真的下发
  seedOverlayIgnoring(overlayIgnoringForceRefreshSeed(locked));
  applyOverlayIgnore(true);
  syncTrayMenu();
  host.broadcast();
}

/** 切换到卡组库里的下一套（O5）；库为空时什么也不做 */
export function switchToNextDeck(): void {
  const decks = host.ctx.deckLib?.list() ?? [];
  const code = nextDeckCode(decks, host.ctx.tracker?.deckVM()?.code);
  if (!code) return;
  const err = host.ctx.tracker.importDeck(code);
  if (err) {
    console.warn('[hotkey] next deck import failed:', err);
    return;
  }
  host.broadcast();
}

/** 状态页透出（D4）：仅在值变化时广播，避免设置保存路径上的重复推送 */
function setHotkeyRegisterError(accel: string | undefined): void {
  if (host.ctx.hotkeyRegisterError === accel) return;
  host.ctx.hotkeyRegisterError = accel;
  host.broadcast();
}

export function showMainWindow(): void {
  if (!windowIsOpen(mainWin)) return;
  if (mainWin.isMinimized()) mainWin.restore();
  mainWin.show();
  mainWin.focus();
}

export function createTray(): void {
  if (instancePresent(host.ctx.tray)) return;
  const icon = nativeImage.createFromDataURL(trayIconDataUrl(TRAY_ICON_SIZE));
  host.ctx.tray = new Tray(icon.isEmpty() ? nativeImage.createEmpty() : icon);
  host.ctx.tray.setToolTip('HearthMate');
  syncTrayMenu();
  host.ctx.tray.on('double-click', () => showMainWindow());
}

/**
 * 托盘菜单：显示主窗口 / 悬浮层开关 / 锁定穿透 / 退出。
 * 两个勾选项要跟设置走，所以每次相关设置变化都要重建一次菜单
 *（Electron 的 Menu 是不可变模板，改不了单项状态）。
 */
export function syncTrayMenu(): void {
  const tray = host.ctx.tray;
  if (!instancePresent(tray)) return;
  const s = host.ctx.settings.all;
  tray.setContextMenu(
    Menu.buildFromTemplate([
      { label: host.ctx.i18n.t('tray.show'), click: () => showMainWindow() },
      { type: 'separator' },
      {
        label: host.ctx.i18n.t('tray.overlay'),
        type: 'checkbox',
        checked: !!s.overlayEnabled,
        click: () => {
          try {
            host.ctx.settings.set({ overlayEnabled: !host.ctx.settings.all.overlayEnabled });
            syncTrayMenu();
            host.broadcast();
          } catch (err) {
            console.warn('[tray] toggle overlay', err);
          }
        },
      },
      {
        label: host.ctx.i18n.t('tray.lockClickThrough'),
        type: 'checkbox',
        checked: !!s.clickThroughLocked,
        click: () => {
          try {
            toggleClickThroughLock();
          } catch (err) {
            console.warn('[tray] toggle lock', err);
          }
        },
      },
      { type: 'separator' },
      {
        label: host.ctx.i18n.t('tray.quit'),
        click: () => {
          host.ctx.isQuitting = true;
          app.quit();
        },
      },
    ]),
  );
}

export function destroyTray(): void {
  if (!instancePresent(host.ctx.tray)) return;
  host.ctx.tray.destroy();
  host.ctx.tray = null;
}

export function syncTray(): void {
  if (host.ctx.settings.all.minimizeToTray) {
    createTray();
    // 已存在托盘时 createTray 直接返回，勾选态仍要刷新
    syncTrayMenu();
  } else {
    destroyTray();
    if (trayDisabledShouldRevealMain(windowIsOpen(mainWin), !!mainWin?.isVisible(), host.smoke)) {
      mainWin?.show();
    }
  }
}

/**
 * 开机自启（M8）：只在值真的变化时写登录项。
 * 原实现每次启动都无条件 setLoginItemSettings，等于每次启动都动一次注册表 Run 项。
 */
export function applyAutoLaunch(): void {
  try {
    const desired = autoLaunchLoginSettings(
      settingEnabled(host.ctx.settings.all.autoLaunch),
      process.env.PORTABLE_EXECUTABLE_FILE,
    );
    let current: { openAtLogin?: boolean; path?: string } | null = null;
    try {
      current = app.getLoginItemSettings(desired.path ? { path: desired.path } : undefined);
    } catch {
      // 读不到就当需要写（Linux 上 getLoginItemSettings 可能不可用）
      current = null;
    }
    if (autoLaunchNeedsWrite(current, desired)) app.setLoginItemSettings(desired);
    setAutoLaunchError(undefined);
  } catch (err) {
    console.warn('[autoLaunch]', err);
    setAutoLaunchError(err instanceof Error ? err.message : String(err));
  }
}

/** 状态页透出（D4）：仅在值变化时广播 */
function setAutoLaunchError(msg: string | undefined): void {
  if (host.ctx.autoLaunchError === msg) return;
  host.ctx.autoLaunchError = msg;
  host.broadcast();
}

export function pollClipboard(): void {
  try {
    const text = clipboard.readText();
    const result = clipboardDeckIfChanged(
      text,
      host.ctx.lastClipboardText,
      host.ctx.tracker?.deckVM()?.code,
    );
    host.ctx.lastClipboardText = result.lastText;
    if (!clipboardDeckShouldNotify(result.notify)) return;
    if (windowIsOpen(mainWin)) {
      mainWin.webContents.send('clipboard-deck', result.notify);
    }
  } catch {
    /* 剪贴板读取失败静默忽略 */
  }
}

/** 托盘隐藏且炉石未运行时降频；窗口重新显示时立即扫一次，避免漏掉卡组码 */
export function clipboardPollMs(): number {
  const hiddenToTray = clipboardHiddenToTray(
    settingEnabled(host.ctx.settings?.all.minimizeToTray),
    windowIsOpen(mainWin),
    !!mainWin?.isVisible(),
  );
  return clipboardPollIntervalMs(hiddenToTray, host.ctx.hsProcessRunning);
}

export function syncClipboardWatch(): void {
  if (!host.ctx.settings?.all.clipboardWatch) {
    if (hasActiveTimer(host.ctx.clipboardTimer)) {
      clearInterval(host.ctx.clipboardTimer);
      host.ctx.clipboardTimer = null;
    }
    host.ctx.clipboardPollInterval = 0;
    return;
  }
  const ms = clipboardPollMs();
  if (
    clipboardPollIntervalUnchanged(
      hasActiveTimer(host.ctx.clipboardTimer),
      host.ctx.clipboardPollInterval,
      ms,
    )
  )
    return;
  if (hasActiveTimer(host.ctx.clipboardTimer)) clearInterval(host.ctx.clipboardTimer);
  host.ctx.clipboardPollInterval = ms;
  host.ctx.clipboardTimer = setInterval(pollClipboard, ms);
}

export async function checkForUpdates(): Promise<void> {
  const url = githubReleasesLatestUrl(host.updateRepo);
  if (!updateCheckAllowed(url, host.ctx.settings.all.checkUpdates)) return;
  const result = await runGithubUpdateCheck({
    url,
    localVersion: host.readAppVersion(),
    maxBytes: host.updateCheckMaxBytes,
    fetchJson: fetchJsonLimited,
  });
  if (result.error) {
    console.warn('[update] check failed', result.error);
    host.ctx.updateCheckError = result.error;
    host.broadcast();
    return;
  }
  host.ctx.updateCheckError = undefined;
  if (!githubReleaseShouldNotify(result.available)) {
    host.broadcast();
    return;
  }
  console.log(
    `[update] new version available: ${result.available} (current ${host.readAppVersion()})`,
  );
  host.ctx.updateAvailable = result.available;
  host.broadcast();
}

export function scheduleUpdateCheck(): void {
  if (!updateCheckShouldSchedule(host.ctx.settings.all.checkUpdates, host.ctx.updateCheckScheduled))
    return;
  host.ctx.updateCheckScheduled = true;
  if (hasActiveTimer(host.ctx.updateCheckTimer)) clearTimeout(host.ctx.updateCheckTimer);
  host.ctx.updateCheckTimer = setTimeout(() => {
    host.ctx.updateCheckTimer = null;
    host.ctx.updateCheckScheduled = false;
    void checkForUpdates();
  }, UPDATE_CHECK_DELAY_MS);
}
