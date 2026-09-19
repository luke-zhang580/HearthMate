import { contextBridge, ipcRenderer, type IpcRendererEvent } from 'electron';

/**
 * 悬浮层 / 独立面板窗口专用最小权限 preload。
 *
 * 仅暴露 overlay.ts 实际调用的成员（getState / rendererReady / onState / setSetting /
 * overlaySetIgnore / getCardDetails / toggleSecret / simulateBgBattle / focusMain /
 * overlayHintShown / notifyMain，外加 2026-09-19「悬浮层内切换卡组」的
 * deckLibList / importDeck），onState 是推送订阅、不走 invoke。
 * 文件对话框、CSV 导出、数据备份、卡组库**写**操作、剪贴板订阅等特权 API
 * 一概不下发到悬浮层窗口。
 */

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
  /**
   * 悬浮层只允许写面板位置/尺寸类设置（overlayPos* / overlaySize*），外加就地工具条的
   * 三个**显式枚举**键（FINAL-SPEC §6.1 / §0.1 #17：不透明度 / 字号 / 锁定穿透）。
   * 其余键（含 obsPassword/twitchOauth/memoryReaderEnabled 等敏感项）在
   * preload 层直接丢弃，悬浮层被注入也无法篡改集成配置（最小权限）。
   * overlayScale 影响窗口几何，默认不放行（§11 开放项 INPANEL_SCALE）。
   * 主进程侧还会按角色再过滤一次（settingsSchema.restrictSettingsPatchToOverlayKeys），构成纵深。
   */
  setSetting: (patch: Record<string, unknown>) => {
    const inPanel = ['overlayOpacity', 'overlayFontScale', 'clickThroughLocked'];
    const filtered: Record<string, unknown> = {};
    for (const [k, v] of Object.entries(patch ?? {})) {
      if (k.startsWith('overlayPos') || k.startsWith('overlaySize') || inPanel.includes(k))
        filtered[k] = v;
    }
    if (Object.keys(filtered).length === 0) return Promise.resolve(undefined);
    return ipcRenderer.invoke('set-setting', filtered);
  },
  /** 「更多设置…」退化路径：把主窗拉到前台并跳到目标设置行（§6.1 工具 1） */
  focusMain: (tab: string, anchor?: string) => ipcRenderer.invoke('focus-main', { tab, anchor }),
  /** 教练提示已展示一次：悬浮层不直写 overlayHintsSeen，由主进程自增（§7.5） */
  overlayHintShown: () => ipcRenderer.invoke('overlay-hint-shown'),
  /** 锁定穿透后在主窗补一条 toast（用户此刻在游戏里，主窗在后台）（§6.1 工具 3） */
  notifyMain: (kind: string, key: string) => ipcRenderer.invoke('overlay-notify', { kind, key }),
  /**
   * 全局热键事件（O5）：主进程按设置注册加速键后推过来，悬浮层据此就地反馈 /
   * 逐面板显隐。payload 形状在这里先过一道（口径同 overlayPolicy.parseOverlayHotkeyPayload），
   * 非法帧直接丢弃。返回 unsubscribe。
   */
  onOverlayHotkey: (cb: (payload: { action: string; panel?: string }) => void) => {
    const PANELS = ['deck', 'opp', 'bg', 'arena'];
    const listener = (_e: IpcRendererEvent, raw: unknown) => {
      const o = raw as { action?: unknown; panel?: unknown } | null;
      const action = o?.action;
      if (action !== 'toggle-lock' && action !== 'toggle-panel' && action !== 'next-deck') return;
      if (action !== 'toggle-panel') {
        cb({ action });
        return;
      }
      const panel = o?.panel;
      if (typeof panel !== 'string' || !PANELS.includes(panel)) return;
      cb({ action, panel });
    };
    ipcRenderer.on('overlay-hotkey', listener);
    return () => {
      ipcRenderer.removeListener('overlay-hotkey', listener);
    };
  },
  overlaySetIgnore: (ignore: boolean) => ipcRenderer.invoke('overlay-set-ignore', ignore),
  getCardDetails: (cardId: string, premium?: number) =>
    ipcRenderer.invoke('get-card-details', cardId, premium),
  toggleSecret: (cardId: string) => ipcRenderer.invoke('toggle-secret', cardId),
  /** 跨包（WP-G）：悬浮层内切换卡组——列出卡组库、换上指定一套 */
  deckLibList: () => ipcRenderer.invoke('deck-lib-list'),
  importDeck: (text: string) => ipcRenderer.invoke('import-deck', text),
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
