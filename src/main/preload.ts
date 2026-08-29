import { contextBridge, ipcRenderer, type IpcRendererEvent } from 'electron';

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
  setLang: (lang: string) => ipcRenderer.invoke('set-lang', lang),
  setSetting: (patch: Record<string, unknown>) => ipcRenderer.invoke('set-setting', patch),
  importDeck: (text: string) => ipcRenderer.invoke('import-deck', text),
  clearDeck: () => ipcRenderer.invoke('clear-deck'),
  importOppDeck: (text: string) => ipcRenderer.invoke('import-opp-deck', text),
  clearOppDeck: () => ipcRenderer.invoke('clear-opp-deck'),
  refreshCards: () => ipcRenderer.invoke('refresh-cards'),
  getMatchPage: (query: {
    offset?: number;
    limit?: number;
    gameType?: string;
    myClass?: string;
    result?: string;
    oppName?: string;
    formatType?: string;
    month?: string;
    oppClass?: string;
    note?: string;
    coinPlay?: string;
    duration?: string;
  }) => ipcRenderer.invoke('get-match-page', query),
  getMatchSummary: (query: {
    gameType?: string;
    myClass?: string;
    result?: string;
    oppName?: string;
    formatType?: string;
    month?: string;
    oppClass?: string;
    note?: string;
    coinPlay?: string;
    duration?: string;
  }) => ipcRenderer.invoke('get-match-summary', query),
  getArenaRuns: () => ipcRenderer.invoke('get-arena-runs'),
  setArenaMode: (runId: string, mode: 'normal' | 'underground') =>
    ipcRenderer.invoke('set-arena-mode', { runId, mode }),
  setMatchNote: (key: string, note: string) => ipcRenderer.invoke('set-match-note', { key, note }),
  exportMatchesCsv: () => ipcRenderer.invoke('export-matches-csv'),
  backupData: () => ipcRenderer.invoke('backup-data'),
  encodeDeck: (payload: {
    format: number;
    heroes: number[];
    cards: [number, number][];
    sideboards?: { card: number; owner: number; count: number }[];
  }) => ipcRenderer.invoke('encode-deck', payload),
  importOppFromMatch: (key: string) => ipcRenderer.invoke('import-opp-from-match', key),
  exportMatchReplay: (key: string) => ipcRenderer.invoke('export-match-replay', key),
  getCollection: () => ipcRenderer.invoke('get-collection'),
  searchCards: (
    query:
      | string
      | { query?: string; cardClass?: string; rarity?: string; type?: string; cost?: string },
  ) => ipcRenderer.invoke('search-cards', query),
  saveShareImage: (dataURL: string) => {
    const raw = String(dataURL ?? '');
    if (!raw.startsWith('data:image/png;base64,') || raw.length > 12 * 1024 * 1024) {
      return Promise.resolve({ ok: false, error: 'baddata' });
    }
    return ipcRenderer.invoke('save-share-image', raw);
  },
  deckLibList: () => ipcRenderer.invoke('deck-lib-list'),
  analyzeDeck: (code: string) => ipcRenderer.invoke('analyze-deck', code),
  deckLibSave: (payload: { name: string; code: string; tags?: string[]; notes?: string }) =>
    ipcRenderer.invoke('deck-lib-save', payload),
  deckLibUpdate: (payload: { id: string; patch: Record<string, unknown> }) =>
    ipcRenderer.invoke('deck-lib-update', payload),
  deckLibDelete: (id: string) => ipcRenderer.invoke('deck-lib-delete', id),
  deckLibSaveCurrent: () => ipcRenderer.invoke('deck-lib-save-current'),
  overlaySetIgnore: (ignore: boolean) => ipcRenderer.invoke('overlay-set-ignore', ignore),
  openLogsDir: () => ipcRenderer.invoke('open-logs-dir'),
  /** OBS 浏览器源完整地址（含 token）；未启用/失败时 null。仅主窗口可取（悬浮层 preload 不暴露） */
  getHttpOverlayUrl: (): Promise<string | null> => ipcRenderer.invoke('get-http-overlay-url'),
  rotateHttpOverlayToken: () => ipcRenderer.invoke('rotate-http-overlay-token'),
  getCardDetails: (cardId: string, premium?: number) =>
    ipcRenderer.invoke('get-card-details', cardId, premium),
  // toggleSecret / simulateBgBattle 仅悬浮层使用（见 preload-overlay.ts），主窗口不暴露以收敛权限面
  /** 订阅剪贴板卡组码；返回 unsubscribe，调用后移除监听 */
  onClipboardDeck: (cb: (code: string) => void) => {
    const listener = (_e: IpcRendererEvent, code: string) => cb(code);
    ipcRenderer.on('clipboard-deck', listener);
    return () => {
      ipcRenderer.removeListener('clipboard-deck', listener);
    };
  },
});
