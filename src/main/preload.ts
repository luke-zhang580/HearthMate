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
  refreshCards: () => ipcRenderer.invoke('refresh-cards'),
  getMatches: () => ipcRenderer.invoke('get-matches'),
  overlaySetIgnore: (ignore: boolean) => ipcRenderer.invoke('overlay-set-ignore', ignore),
  openLogsDir: () => ipcRenderer.invoke('open-logs-dir'),
  getCardDetails: (cardId: string) => ipcRenderer.invoke('get-card-details', cardId),
  toggleSecret: (cardId: string) => ipcRenderer.invoke('toggle-secret', cardId),
});
