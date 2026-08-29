/**
 * IPC 注册面：sender ACL + handle/on 包装。
 * 通道集合仍由 main.ts 的 registerIpc() 登记（测试锁源码路径）。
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
 * 测试另扫描 main.ts 源码锁定集合一致），按 sender 角色做 ACL，未授权调用返回统一
 * ipcErr('forbidden')。只包 ACL / 登记，不改各 handler 业务语义；入参校验仍由 handler
 * 内部执行（校验器与策略表登记的是同一函数）。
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
    return handler(event, ...args);
  });
}

/** ipcMain.on 的统一注册面：未授权调用直接丢弃（无返回值可用） */
export function onIpc(
  channel: IpcOnChannel,
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  listener: (event: IpcMainEvent, ...args: any[]) => void,
): void {
  const roles = IPC_CHANNEL_POLICY[channel].roles;
  ipcMain.on(channel, (event, ...args) => {
    if (!ipcSenderAllowed(ipcSenderRole(event), roles)) return;
    listener(event, ...args);
  });
}
