import { contextBridge, ipcRenderer, type IpcRendererEvent } from 'electron';

/**
 * 悬浮层 / 独立面板窗口专用最小权限 preload。
 *
 * 仅暴露 overlay.ts 实际调用的 8 个成员（getState / rendererReady / onState / setSetting /
 * overlaySetIgnore / getCardDetails / toggleSecret / simulateBgBattle），对应 7 条 IPC 通道
 * （onState 是推送订阅，不走 invoke）。
 * 文件对话框、CSV 导出、数据备份、卡组库 CRUD、剪贴板订阅等特权 API
 * 一概不下发到悬浮层窗口。
 */

/** 缓存已知最新的主进程快照（按 state.seq 单调合并），刷新/晚订阅时立刻回放 */
let lastPushed: unknown;
/**
 * i18n 字典不随每帧 state 下发（M-04）：主进程在同一 IPC 顺序流上、state.lang 变化前先推 'i18n'；
 * get-state 的完整快照自带字典。这里把最近字典合回每个交付给渲染层的 state，渲染层契约不变。
 */
let lastI18n: Record<string, string> | undefined;
const seqOf = (s: unknown): number => (s as { seq?: number } | undefined)?.seq ?? 0;
const keepNewest = (s: unknown): void => {
  const dict = (s as { i18n?: unknown } | undefined)?.i18n;
  if (dict && typeof dict === 'object') lastI18n = dict as Record<string, string>;
  if (seqOf(s) >= seqOf(lastPushed)) lastPushed = s;
};
const withI18n = (s: unknown): unknown => {
  if (!s || typeof s !== 'object' || 'i18n' in s) return s;
  return { ...(s as object), i18n: lastI18n ?? {} };
};
ipcRenderer.on('i18n', (_e, dict: unknown) => {
  if (dict && typeof dict === 'object') lastI18n = dict as Record<string, string>;
});
ipcRenderer.on('state', (_e, s) => {
  keepNewest(s);
});

contextBridge.exposeInMainWorld('api', {
  getState: async () => {
    const s = await ipcRenderer.invoke('get-state');
    // 并入回放缓存：防止订阅时把比 getState 更旧的推送快照回放出去（旧盖新）
    keepNewest(s);
    return withI18n(lastPushed);
  },
  rendererReady: () => ipcRenderer.send('renderer-ready'),
  /** 订阅状态推送；返回 unsubscribe，调用后移除监听（防重复订阅泄漏） */
  onState: (cb: (s: unknown) => void) => {
    let deliveredSeq = -1;
    const deliver = (s: unknown) => {
      const seq = seqOf(s);
      if (seq <= deliveredSeq) return;
      deliveredSeq = seq;
      cb(withI18n(s));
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
