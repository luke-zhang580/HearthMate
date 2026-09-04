/**
 * onAppReady 步骤：进程环境——渲染器菜单/权限收紧，以及炉石日志开关自检。
 * 只写 ctx 的诊断字段，不广播。
 */
import { Menu, session } from 'electron';
import {
  ensureLogConfig,
  clipLogConfigError,
  logConfigHasLocalAppData,
  logConfigShouldEnsure,
  LOG_CONFIG_NO_LOCALAPPDATA,
} from '../hs/logConfig';
import type { AppContext } from '../mainContext';
import {
  rendererClipboardWriteAllowed,
  runningPackagedBuild,
  webContentsUrlOrEmpty,
} from '../overlayPolicy';

/**
 * 打包后去掉默认应用菜单（否则 View → Toggle Developer Tools / Ctrl+Shift+I
 * 仍可打开 DevTools）。开发环境保留默认菜单便于调试。
 *
 * 默认 session 显式拒绝渲染器权限；仅保留本地页面的“写入已净化文本到剪贴板”，
 * 供复制卡组码使用。剪贴板读取、媒体、通知、定位等一律拒绝。
 */
export function hardenRendererSession(packaged: boolean): void {
  if (runningPackagedBuild(packaged)) Menu.setApplicationMenu(null);

  const allowPermission = (url: string, permission: string): boolean =>
    rendererClipboardWriteAllowed(url, permission);
  session.defaultSession.setPermissionRequestHandler((wc, permission, callback) => {
    callback(allowPermission(wc.getURL(), permission));
  });
  session.defaultSession.setPermissionCheckHandler((wc, permission) =>
    allowPermission(webContentsUrlOrEmpty(wc?.getURL()), permission),
  );
}

/** 确保炉石日志开关打开（修改后需重启炉石生效）；smoke 不碰用户机器配置。 */
export function ensureHsLogConfig(ctx: AppContext, smoke: boolean): void {
  if (logConfigShouldEnsure(smoke)) {
    const localAppData = process.env.LOCALAPPDATA;
    if (!logConfigHasLocalAppData(localAppData)) {
      ctx.logConfigError = LOG_CONFIG_NO_LOCALAPPDATA;
    } else {
      try {
        ctx.logConfigChanged = ensureLogConfig(localAppData).changed;
        ctx.logConfigError = undefined;
      } catch (err) {
        // 不阻塞启动，但必须显式下发错误；false 不能伪装成“配置正常”。
        ctx.logConfigError = clipLogConfigError(err);
      }
    }
  }
}
