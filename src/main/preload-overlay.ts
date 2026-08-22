import { contextBridge, ipcRenderer, type IpcRendererEvent } from 'electron';

/**
 * 悬浮层 / 独立面板窗口专用最小权限 preload。
 *
 * 仅暴露 overlay.ts 实际调用的 7 个 API（getState / onState / setSetting /
 * overlaySetIgnore / getCardDetails / toggleSecret / simulateBgBattle）。
 * 文件对话框、CSV 导出、数据备份、卡组库 CRUD、剪贴板订阅等特权 API
 * 一概不下发到悬浮层窗口。
 */

/** 缓存已知最新的主进程快照（按 state.seq 单调合并），刷新/晚订阅时立刻回放 */
let lastPushed: unknown;
const seqOf = (s: unknown): number => (s as { seq?: number } | undefined)?.seq ?? 0;
const keepNewest = (s: unknown): void => {
  if (seqOf(s) >= seqOf(lastPushed)) lastPushed = s;
};
ipcRenderer.on('state', (_e, s) => {
  keepNewest(s);
});

contextBridge.exposeInMainWorld('api', {
  getState: async () => {
    const s = await ipcRenderer.invoke('get-state');
    // 并入回放缓存：防止订阅时把比 getState 更旧的推送快照回放出去（旧盖新）
    keepNewest(s);
    return lastPushed;
  },
  rendererReady: () => ipcRenderer.send('renderer-ready'),
  /** 订阅状态推送；返回 unsubscribe，调用后移除监听（防重复订阅泄漏） */
  onState: (cb: (s: unknown) => void) => {
    let deliveredSeq = -1;
    const deliver = (s: unknown) => {
      const seq = seqOf(s);
      if (seq <= deliveredSeq) return;
      deliveredSeq = seq;
      cb(s);
    };
    const listener = (_e: IpcRendererEvent, s: unknown) => {
      keepNewest(s);
      deliver(lastPushed);
    };
    ipcRenderer.on('state', listener);
    if (lastPushed !== undefined) deliver(lastPushed);
    return () => {
      ipcRenderer.removeListener('state', listener);
    };
  },
  /**
   * 悬浮层只允许写面板位置/尺寸类设置（overlayPos* / overlaySize*）。
   * 其余键（含 obsPassword/twitchOauth/memoryReaderEnabled 等敏感项）在
   * preload 层直接丢弃，悬浮层被注入也无法篡改集成配置（最小权限）。
   */
  setSetting: (patch: Record<string, unknown>) => {
    const filtered: Record<string, unknown> = {};
    for (const [k, v] of Object.entries(patch ?? {})) {
      if (k.startsWith('overlayPos') || k.startsWith('overlaySize')) filtered[k] = v;
    }
    if (Object.keys(filtered).length === 0) return Promise.resolve(undefined);
    return ipcRenderer.invoke('set-setting', filtered);
  },
  overlaySetIgnore: (ignore: boolean) => ipcRenderer.invoke('overlay-set-ignore', ignore),
  getCardDetails: (cardId: string, premium?: number) =>
    ipcRenderer.invoke('get-card-details', cardId, premium),
  toggleSecret: (cardId: string) => ipcRenderer.invoke('toggle-secret', cardId),
  simulateBgBattle: (payload: {
    mine: unknown[];
    opp: unknown[];
    myTier?: number;
    oppTier?: number;
    iterations?: number;
    myHero?: string;
    oppHero?: string;
    myHealth?: number;
    oppHealth?: number;
    currentTurn?: number;
    numberOfPlayersAlive?: number;
    searchBest?: boolean;
  }) => ipcRenderer.invoke('simulate-bg-battle', payload),
});
