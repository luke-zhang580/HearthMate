import { contextBridge, ipcRenderer, type IpcRendererEvent } from 'electron';
// 仅类型导入：tsc 会整段擦除，sandbox preload 运行时不会 require 本地模块。
import type { MatchFilter } from './stats';

/** 缓存已知最新的主进程快照（按 state.seq 单调合并），刷新/晚订阅时立刻回放 */
let lastPushed: unknown;
/**
 * i18n 字典不随每帧 state 下发（M-04）：主进程在同一 IPC 顺序流上、state.lang 变化前先推 'i18n'；
 * get-state 的完整快照自带字典。这里把最近字典合回每个交付给渲染层的 state，渲染层契约不变。
 */
let lastI18n: Record<string, string> | undefined;
/**
 * 低频分片（M3）：settings / metaStats / cloud / bgPool 不再随每帧 state 下发，
 * 主进程只在内容变化时经 'state-shard' 推一次。这里把最近一份合回交付给渲染层的
 * AppState——渲染层读 state.settings / state.metaStats 的 30 多处路径契约不变。
 * 键表与 src/main/stateShards.ts 的 STATE_SHARD_KEYS 一一对应（stateShards.test 锁定两边一致）。
 */
const SHARD_KEYS = [
  'settings',
  'metaStats',
  'metaStatsSources',
  'metaStatsSample',
  'cloud',
  'bgPool',
] as const;
const shards: Record<string, unknown> = {};
const adoptShards = (s: unknown): void => {
  if (!s || typeof s !== 'object') return;
  const src = s as Record<string, unknown>;
  for (const k of SHARD_KEYS) {
    if (k in src) shards[k] = src[k];
  }
};
const seqOf = (s: unknown): number => (s as { seq?: number } | undefined)?.seq ?? 0;
const keepNewest = (s: unknown): void => {
  const dict = (s as { i18n?: unknown } | undefined)?.i18n;
  if (dict && typeof dict === 'object') lastI18n = dict as Record<string, string>;
  // get-state 的完整快照自带分片：并入缓存，免得随后的热帧把它们补成旧值
  adoptShards(s);
  if (seqOf(s) >= seqOf(lastPushed)) lastPushed = s;
};
const withI18n = (s: unknown): unknown => {
  if (!s || typeof s !== 'object') return s;
  const src = s as Record<string, unknown>;
  let out: Record<string, unknown> | undefined;
  if (!('i18n' in src)) out = { ...src, i18n: lastI18n ?? {} };
  for (const k of SHARD_KEYS) {
    if (k in src) continue;
    if (!(k in shards)) continue;
    out ??= { ...src };
    out[k] = shards[k];
  }
  return out ?? s;
};
ipcRenderer.on('i18n', (_e, dict: unknown) => {
  if (dict && typeof dict === 'object') lastI18n = dict as Record<string, string>;
});
ipcRenderer.on('state-shard', (_e, delta: unknown) => {
  adoptShards(delta);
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
  setLang: (lang: string) => ipcRenderer.invoke('set-lang', lang),
  setSetting: (patch: Record<string, unknown>) => ipcRenderer.invoke('set-setting', patch),
  importDeck: (text: string) => ipcRenderer.invoke('import-deck', text),
  clearDeck: () => ipcRenderer.invoke('clear-deck'),
  importOppDeck: (text: string) => ipcRenderer.invoke('import-opp-deck', text),
  clearOppDeck: () => ipcRenderer.invoke('clear-opp-deck'),
  refreshCards: () => ipcRenderer.invoke('refresh-cards'),
  getMatchPage: (
    query: MatchFilter & {
      offset?: number;
      limit?: number;
      before?: string;
      /** D4：翻到活动集之外时置 true，主进程才把归档拼进来 */
      includeArchived?: boolean;
    },
  ) => ipcRenderer.invoke('get-match-page', query),
  getMatchSummary: (query: MatchFilter & { includeArchived?: boolean }) =>
    ipcRenderer.invoke('get-match-summary', query),
  /** 归档概览（局数 + 按月胜负）：只读索引，不解析整份归档 */
  getArchiveSummary: () => ipcRenderer.invoke('get-archive-summary'),
  getArenaRuns: () => ipcRenderer.invoke('get-arena-runs'),
  // R-21：主进程返回 'ok' | 'unchanged' | 'notfound'（不是布尔），渲染层据此决定是否回滚下拉
  setArenaMode: (
    runId: string,
    mode: 'normal' | 'underground',
  ): Promise<'ok' | 'unchanged' | 'notfound'> =>
    ipcRenderer.invoke('set-arena-mode', { runId, mode }),
  setMatchNote: (key: string, note: string) => ipcRenderer.invoke('set-match-note', { key, note }),
  /** 主播模式下默认脱敏；只有 preserveRealNames === true 才保留真实名称。 */
  exportMatchesCsv: (opts?: {
    filter?: MatchFilter;
    includeArchived?: boolean;
    preserveRealNames?: boolean;
  }) => ipcRenderer.invoke('export-matches-csv', opts),
  backupData: () => ipcRenderer.invoke('backup-data'),
  /** 状态页「导出诊断包」：主进程弹目录选择，落 日志 + 脱敏设置 + 环境说明（M1） */
  exportDiagnostics: () => ipcRenderer.invoke('export-diagnostics'),
  /** 状态页「从备份恢复」：选备份目录 → 回填 userData → 提示重启（M8） */
  restoreData: () => ipcRenderer.invoke('restore-data'),
  /** 手动清除全部战绩：主进程弹二次确认、先备份再清空（M-01） */
  clearMatches: () => ipcRenderer.invoke('clear-matches'),
  encodeDeck: (payload: {
    format: number;
    heroes: number[];
    cards: [number, number][];
    sideboards?: { card: number; owner: number; count: number }[];
  }) => ipcRenderer.invoke('encode-deck', payload),
  /** 组卡器载入已有卡组码（可含整段分享文本） */
  decodeDeck: (text: string) => ipcRenderer.invoke('decode-deck', text),
  importOppFromMatch: (key: string) => ipcRenderer.invoke('import-opp-from-match', key),
  exportMatchReplay: (key: string, preserveRealNames = false) =>
    ipcRenderer.invoke('export-match-replay', { key, preserveRealNames }),
  searchCards: (
    query:
      | string
      | {
          query?: string;
          cardClass?: string;
          rarity?: string;
          type?: string;
          cost?: string;
          format?: number;
        },
  ) => ipcRenderer.invoke('search-cards', query),
  heroDbfForClass: (cardClass: string) => ipcRenderer.invoke('hero-dbf-for-class', cardClass),
  /** deckName 给了就按「同名 ∪ 同牌表」聚合，改一张牌统计不再归零 */
  getDeckStats: (deckCode: string, deckName?: string) =>
    ipcRenderer.invoke('get-deck-stats', { deckCode, deckName }),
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
  openBackupsDir: () => ipcRenderer.invoke('open-backups-dir'),
  /** 重跑 log.config 自检（引导第 2 步「我已重启」）；主进程据此重算 logConfigChanged */
  recheckLogConfig: () => ipcRenderer.invoke('recheck-log-config'),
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
  /* ---- 皮肤文件面（FINAL-SPEC §7.1-3 / §7.4）：对话框与磁盘写入只在主窗口暴露 ---- */
  skinPickImage: () => ipcRenderer.invoke('skin-pick-image'),
  skinRemoveImage: () => ipcRenderer.invoke('skin-remove-image'),
  skinExport: (payload: { name: string; json: string }) =>
    ipcRenderer.invoke('skin-export', payload),
  skinImport: () => ipcRenderer.invoke('skin-import'),
  skinPresetList: () => ipcRenderer.invoke('skin-preset-list'),
  skinPresetSave: (payload: { id?: string; name: string; json: string; image?: string }) =>
    ipcRenderer.invoke('skin-preset-save', payload),
  skinPresetRename: (payload: { id: string; name: string }) =>
    ipcRenderer.invoke('skin-preset-rename', payload),
  skinPresetDelete: (id: string) => ipcRenderer.invoke('skin-preset-delete', id),
  skinPresetSelect: (id: string) => ipcRenderer.invoke('skin-preset-select', id),
  /** 悬浮层「更多设置…」深链落到主窗：跳页签 + 高亮锚点行（§6.1 工具 1 / §4.3 深链高亮） */
  onFocusMain: (cb: (target: { tab: string; anchor?: string }) => void) => {
    const listener = (_e: IpcRendererEvent, target: { tab: string; anchor?: string }) => cb(target);
    ipcRenderer.on('focus-main', listener);
    return () => {
      ipcRenderer.removeListener('focus-main', listener);
    };
  },
  /** 悬浮层锁定穿透后的次要提示（§6.1 工具 3）：只收状态 + i18n 键 */
  onOverlayNotify: (cb: (notice: { kind: string; key: string }) => void) => {
    const listener = (_e: IpcRendererEvent, notice: { kind: string; key: string }) => cb(notice);
    ipcRenderer.on('overlay-notify', listener);
    return () => {
      ipcRenderer.removeListener('overlay-notify', listener);
    };
  },
});
