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
import { mainWin } from './mainWindows';
import {
  clipboardPollIntervalMs,
  clipboardHiddenToTray,
  instancePresent,
  trayDisabledShouldRevealMain,
  overlayHotkeyAccel,
  hasActiveTimer,
  windowIsOpen,
  settingEnabled,
  clipboardPollIntervalUnchanged,
  updateCheckShouldSchedule,
} from './overlayPolicy';

/** 16×16 金色方块托盘图标（内联 dataURL，避免依赖额外资源文件） */
const TRAY_ICON_DATA_URL =
  'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAABAAAAAQCAYAAAAf8/9hAAAAGklEQVR42mO4sj7rPyWYYdSAUQNGDRguBgAAnxHsH5bn4tsAAAAASUVORK5CYII=';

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

export function registerOverlayHotkey(): void {
  try {
    globalShortcut.unregisterAll();
  } catch {
    /* ignore */
  }
  const accel = overlayHotkeyAccel(host.ctx.settings.all.hotkeyToggleOverlay);
  if (!accel) {
    setHotkeyRegisterError(undefined);
    return;
  }
  try {
    const ok = globalShortcut.register(accel, () => {
      try {
        host.ctx.settings.set({ overlayEnabled: !host.ctx.settings.all.overlayEnabled });
        host.broadcast();
      } catch (err) {
        // settings 读失败拒写会抛；未捕获会打穿主进程
        console.warn('[hotkey] toggle overlay', err);
      }
    });
    if (!ok) {
      console.warn('[hotkey] register failed:', accel);
      setHotkeyRegisterError(accel);
    } else {
      setHotkeyRegisterError(undefined);
    }
  } catch (err) {
    console.warn('[hotkey] register error:', accel, err);
    setHotkeyRegisterError(accel);
  }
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
  const icon = nativeImage.createFromDataURL(TRAY_ICON_DATA_URL);
  host.ctx.tray = new Tray(icon.isEmpty() ? nativeImage.createEmpty() : icon);
  host.ctx.tray.setToolTip('HearthMate');
  host.ctx.tray.setContextMenu(
    Menu.buildFromTemplate([
      {
        label: host.ctx.i18n.t('tray.show'),
        click: () => showMainWindow(),
      },
      {
        label: host.ctx.i18n.t('tray.quit'),
        click: () => {
          host.ctx.isQuitting = true;
          app.quit();
        },
      },
    ]),
  );
  host.ctx.tray.on('double-click', () => showMainWindow());
}

export function destroyTray(): void {
  if (!instancePresent(host.ctx.tray)) return;
  host.ctx.tray.destroy();
  host.ctx.tray = null;
}

export function syncTray(): void {
  if (host.ctx.settings.all.minimizeToTray) {
    createTray();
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
