/**
 * IPC 注册面：sender ACL + handle/on 包装。
 * 通道集合由 mainIpcHandlers.registerAppIpc() 登记；main.ts 的 registerIpc() 只负责注入 host。
 */
import {
  ipcMain,
  type BrowserWindow,
  type IpcMainEvent,
  type IpcMainInvokeEvent,
  type WebContents,
} from 'electron';
import {
  IPC_CHANNEL_POLICY,
  applyIpcChannelArgs,
  ipcForbidden,
  ipcSenderAllowed,
  type IpcHandleChannel,
  type IpcOnChannel,
  type IpcRole,
} from './ipcSchema';

const ipcSenderRoles = new Map<number, IpcRole>();

export function registerIpcSenderRole(win: BrowserWindow, role: IpcRole): void {
  const contents = win.webContents;
  const id = contents.id;
  ipcSenderRoles.set(id, role);
  contents.once('destroyed', () => {
    ipcSenderRoles.delete(id);
  });
}

export function ipcSenderRole(event: { sender: WebContents }): IpcRole | undefined {
  return ipcSenderRoles.get(event.sender.id);
}

/**
 * ipcMain.handle 的统一注册面：通道必须先在 IPC_CHANNEL_POLICY 登记（编译期 keyof 约束，
 * 测试另扫描 mainIpcHandlers 与 main.ts 的 registerAppIpc 接线），按 sender 角色做 ACL，
 * 未授权调用返回统一 ipcErr('forbidden')。ACL 通过后按策略表顺序自动应用 validators，
 * 再交给 handler。handler 内部既有的同函数调用保留（均为幂等净化，重复应用无害）。
 */
export function handleIpc(
  channel: IpcHandleChannel,
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  handler: (event: IpcMainInvokeEvent, ...args: any[]) => unknown,
): void {
  const roles = IPC_CHANNEL_POLICY[channel].roles;
  ipcMain.handle(channel, (event, ...args) => {
    if (!ipcSenderAllowed(ipcSenderRole(event), roles)) {
      console.warn('[ipc] forbidden channel for sender', channel, event.sender.id);
      return ipcForbidden();
    }
    return handler(event, ...applyIpcChannelArgs(channel, args));
  });
}

/** ipcMain.on 的统一注册面：ACL 通过后同样自动套 validators；未授权调用直接丢弃 */
export function onIpc(
  channel: IpcOnChannel,
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  listener: (event: IpcMainEvent, ...args: any[]) => void,
): void {
  const roles = IPC_CHANNEL_POLICY[channel].roles;
  ipcMain.on(channel, (event, ...args) => {
    if (!ipcSenderAllowed(ipcSenderRole(event), roles)) return;
    listener(event, ...applyIpcChannelArgs(channel, args));
  });
}
