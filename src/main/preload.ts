import { contextBridge, ipcRenderer } from 'electron';

contextBridge.exposeInMainWorld('api', {
  getState: () => ipcRenderer.invoke('get-state'),
  onState: (cb: (s: unknown) => void) => {
    ipcRenderer.on('state', (_e, s) => cb(s));
  },
  setLang: (lang: string) => ipcRenderer.invoke('set-lang', lang),
  setSetting: (patch: Record<string, unknown>) => ipcRenderer.invoke('set-setting', patch),
  importDeck: (text: string) => ipcRenderer.invoke('import-deck', text),
  clearDeck: () => ipcRenderer.invoke('clear-deck'),
  importOppDeck: (text: string) => ipcRenderer.invoke('import-opp-deck', text),
  clearOppDeck: () => ipcRenderer.invoke('clear-opp-deck'),
  refreshCards: () => ipcRenderer.invoke('refresh-cards'),
  getMatches: () => ipcRenderer.invoke('get-matches'),
  getArenaRuns: () => ipcRenderer.invoke('get-arena-runs'),
  setMatchNote: (ts: number, note: string) => ipcRenderer.invoke('set-match-note', { ts, note }),
  exportMatchesCsv: () => ipcRenderer.invoke('export-matches-csv'),
  backupData: () => ipcRenderer.invoke('backup-data'),
  saveShareImage: (dataURL: string) => ipcRenderer.invoke('save-share-image', dataURL),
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
  getCardDetails: (cardId: string, premium?: number) => ipcRenderer.invoke('get-card-details', cardId, premium),
  toggleSecret: (cardId: string) => ipcRenderer.invoke('toggle-secret', cardId),
  simulateBgBattle: (payload: {
    mine: unknown[];
    opp: unknown[];
    myTier?: number;
    oppTier?: number;
    iterations?: number;
  }) => ipcRenderer.invoke('simulate-bg-battle', payload),
  onClipboardDeck: (cb: (code: string) => void) => {
    ipcRenderer.on('clipboard-deck', (_e, code: string) => cb(code));
  },
});
