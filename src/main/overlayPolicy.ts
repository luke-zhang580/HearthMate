/** overlay / 剪贴板轮询策略，无 electron 依赖。 */

export function clipboardPollIntervalMs(hiddenToTray: boolean, hsRunning: boolean): number {
  if (hiddenToTray && !hsRunning) return 8000;
  return 2000;
}

export function clipboardHiddenToTray(
  minimizeToTray: boolean,
  windowOpen: boolean,
  visible: boolean,
): boolean {
  return minimizeToTray && windowOpen && !visible;
}

export function clipboardWatchEnabled(enabled: boolean | undefined): boolean {
  return !!enabled;
}

export function instancePresent<T extends object>(instance: T | null | undefined): instance is T {
  return !!instance;
}

export function trayShouldCreate(minimizeToTray: boolean): boolean {
  return !!minimizeToTray;
}

export function trayIconNeedsEmptyFallback(empty: boolean): boolean {
  return empty;
}

export function trayDisabledShouldRevealMain(
  windowOpen: boolean,
  visible: boolean,
  smoke: boolean,
): boolean {
  return windowOpen && !visible && !smoke;
}

export function gameIsMyTurn(
  game: { inGame?: boolean; myTurn?: boolean } | null | undefined,
): boolean {
  return !!(game?.inGame && game.myTurn);
}

export function gameIsInProgress(game: { inGame?: boolean } | null | undefined): boolean {
  return !!game?.inGame;
}

export function gameHasResult(game: { result?: unknown } | null | undefined): boolean {
  return !!game?.result;
}

export function settingEnabled(enabled: boolean | undefined): boolean {
  return !!enabled;
}

export function overlayShouldShow(opts: {
  overlayEnabled: boolean;
  overlayPreview: boolean;
  hideWhenHsExited: boolean;
  inGame: boolean;
  sceneGameplay: boolean;
  /** LoadingScreen DRAFT 或内存侧车读到三张候选 */
  arenaDrafting?: boolean;
}): boolean {
  if (!opts.overlayEnabled) return false;
  if (opts.overlayPreview) return true;
  if (opts.hideWhenHsExited) return false;
  return opts.inGame || opts.sceneGameplay || !!opts.arenaDrafting;
}

export type OppDeckRowPctKind = 'draw' | 'holdKnown' | 'none';

/**
 * overlay 对手卡组百分比列只表达一种含义：
 * 有剩余且模型可信 → 下一抽；已揭示在手 → 短标记；持有%只进 tooltip，不与抽牌%并列。
 */
export function oppDeckRowPctKind(opts: {
  remaining: number;
  deckModelReliable: boolean;
  holdChance?: number;
}): OppDeckRowPctKind {
  if (opts.remaining > 0 && opts.deckModelReliable) return 'draw';
  if (opts.remaining === 0 && opts.holdChance === 100) return 'holdKnown';
  return 'none';
}

/** 仅本地 file:// 页面允许写入已净化剪贴板；其它权限一律拒绝 */
export function rendererClipboardWriteAllowed(url: string, permission: string): boolean {
  return url.startsWith('file://') && permission === 'clipboard-sanitized-write';
}

export function webContentsUrlOrEmpty(url: string | undefined | null): string {
  return url ?? '';
}

/** 主窗口 / overlay / 独立面板共用：沙箱 + 隔离 + 禁 node；打包后关 DevTools */
export function rendererWebPreferences(
  preload: string,
  packaged: boolean,
): {
  preload: string;
  contextIsolation: true;
  nodeIntegration: false;
  sandbox: true;
  devTools: boolean;
} {
  return {
    preload,
    contextIsolation: true,
    nodeIntegration: false,
    sandbox: true,
    devTools: !packaged,
  };
}

/**
 * 独立面板与全屏 overlay 互斥；主播遮罩只能画在全屏层，因此 streamerMode 时仍显示全屏。
 */
export function fullscreenOverlayShouldShow(opts: {
  extraWindows: boolean;
  streamerMode: boolean;
  overlayShouldShow: boolean;
}): boolean {
  if (opts.extraWindows && !opts.streamerMode) return false;
  return opts.overlayShouldShow;
}

/** 锁定穿透时永远忽略鼠标；否则跟 hover 请求走 */
export function overlayClickThroughIgnore(locked: boolean, ignore: boolean): boolean {
  return locked || ignore;
}

export function overlayIgnoreUnchanged(next: boolean, current: boolean): boolean {
  return next === current;
}

/** 强制刷新穿透：先写成与锁定态相反，applyOverlayIgnore 才会真正 setIgnoreMouseEvents */
export function overlayIgnoringForceRefreshSeed(locked: boolean): boolean {
  return !locked;
}

export function isDevToolsToggleKey(input: { key?: string; type?: string }): boolean {
  return input.key === 'F12' && input.type === 'keyDown';
}

export function devToolsToggleShouldBind(packaged: boolean): boolean {
  return !packaged;
}

/** 托盘模式：非退出关闭改隐藏 */
export function mainWindowCloseShouldHide(isQuitting: boolean, minimizeToTray: boolean): boolean {
  return !isQuitting && minimizeToTray;
}

/** inGame 且 myTurn 从 false→true 时任务栏闪烁 */
export function shouldFlashTurn(
  notifyEnabled: boolean,
  myTurn: boolean,
  lastMyTurn: boolean,
): boolean {
  return notifyEnabled && myTurn && !lastMyTurn;
}

export const EXTRA_PANELS = ['deck', 'opp', 'bg', 'arena'] as const;
export type ExtraPanel = (typeof EXTRA_PANELS)[number];

export function isExtraPanel(v: string | null | undefined): v is ExtraPanel {
  return v === 'deck' || v === 'opp' || v === 'bg' || v === 'arena';
}

const EXTRA_PANEL_META: Record<
  ExtraPanel,
  {
    search: string;
    titleKey:
      'win.extraDeckTitle' | 'win.extraOppTitle' | 'win.extraBgTitle' | 'win.extraArenaTitle';
    titleFallback: string;
    boundsKey:
      'extraWinDeckBounds' | 'extraWinOppBounds' | 'extraWinBgBounds' | 'extraWinArenaBounds';
    offsetX: number;
  }
> = {
  deck: {
    search: 'panel=deck',
    titleKey: 'win.extraDeckTitle',
    titleFallback: 'HearthMate — Deck',
    boundsKey: 'extraWinDeckBounds',
    offsetX: -170,
  },
  opp: {
    search: 'panel=opp',
    titleKey: 'win.extraOppTitle',
    titleFallback: 'HearthMate — Opponent',
    boundsKey: 'extraWinOppBounds',
    offsetX: 170,
  },
  bg: {
    search: 'panel=bg',
    titleKey: 'win.extraBgTitle',
    titleFallback: 'HearthMate — Battlegrounds',
    boundsKey: 'extraWinBgBounds',
    offsetX: -340,
  },
  arena: {
    search: 'panel=arena',
    titleKey: 'win.extraArenaTitle',
    titleFallback: 'HearthMate — Arena',
    boundsKey: 'extraWinArenaBounds',
    offsetX: 340,
  },
};

/** 独立面板 URL：只放行登记过的面板名 */
export function extraPanelSearch(panel: ExtraPanel): string {
  return EXTRA_PANEL_META[panel].search;
}

export function extraWindowsShouldOpen(enabled: boolean): boolean {
  return !!enabled;
}

export function extraWindowsShouldClose(enabled: boolean): boolean {
  return !enabled;
}

/**
 * 广播去重：剥离每次必变的 seq，以及仅随语言切换的 i18n 全字典。
 * 语言仍由 state.lang 参与比对；实际发送仍带完整 i18n。
 */
export function stateContentKey<T extends { seq: number; i18n?: unknown }>(state: T): string {
  return JSON.stringify({ ...state, seq: 0, i18n: undefined });
}

/** 热键加速键：空白视为未配置 */
export function overlayHotkeyAccel(raw: string | undefined | null): string {
  return raw?.trim() ?? '';
}

export function overlayHotkeyShouldRegister(accel: string): boolean {
  return !!accel;
}

export function lastSentStateMissing(state: unknown): boolean {
  return !state;
}

export function overlayHotkeyRegisterFailed(ok: boolean): boolean {
  return !ok;
}

export function runningPackagedBuild(packaged: boolean): boolean {
  return packaged;
}

export function hasActiveTimer<T>(timer: T | null | undefined): timer is T {
  return timer != null;
}

export function timerShouldUnref<T extends { unref?: () => unknown }>(
  timer: T | null | undefined,
): timer is T & { unref: () => unknown } {
  return typeof timer?.unref === 'function';
}

export function broadcastAlreadyScheduled(timer: unknown): boolean {
  return hasActiveTimer(timer);
}

export function shutdownAlreadyDone(didShutdown: boolean): boolean {
  return didShutdown;
}

export function processIsQuitting(isQuitting: boolean): boolean {
  return isQuitting;
}

export function extraPanelNeedsCreate(open: boolean): boolean {
  return !open;
}

export function extraPanelIsDeck(panel: ExtraPanel): boolean {
  return panel === 'deck';
}

export function extraPanelTitleKey(
  panel: ExtraPanel,
): 'win.extraDeckTitle' | 'win.extraOppTitle' | 'win.extraBgTitle' | 'win.extraArenaTitle' {
  return EXTRA_PANEL_META[panel].titleKey;
}

export function extraPanelTitleFallback(panel: ExtraPanel): string {
  return EXTRA_PANEL_META[panel].titleFallback;
}

export function extraPanelBoundsSettingKey(
  panel: ExtraPanel,
): 'extraWinDeckBounds' | 'extraWinOppBounds' | 'extraWinBgBounds' | 'extraWinArenaBounds' {
  return EXTRA_PANEL_META[panel].boundsKey;
}

export function extraPanelOffsetXOf(panel: ExtraPanel): number {
  return EXTRA_PANEL_META[panel].offsetX;
}

export function overlayBoundsNeedFit(match: boolean): boolean {
  return !match;
}

export function mainWindowNeedsRestore(minimized: boolean): boolean {
  return minimized;
}

export function stateContentKeyReady(json: string | undefined): json is string {
  return json !== undefined;
}

/** 开关关闭时不下发该状态字段（obs/twitch/http overlay/内存侧车） */
export function whenEnabled<T>(enabled: boolean, value: T): T | undefined {
  return enabled ? value : undefined;
}

/** 托盘驻留：有托盘且非退出时，窗口全关也不退出 */
export function shouldStayAliveForTray(hasTray: boolean, isQuitting: boolean): boolean {
  return hasTray && !isQuitting;
}

export function extraWindowReady(exists: boolean, destroyed: boolean): boolean {
  return exists && !destroyed;
}

export const OVERLAY_ALWAYS_ON_TOP_LEVEL = 'screen-saver' as const;

export function overlayIgnoreMouseOpts(): { forward: true } {
  return { forward: true };
}

export function windowOpenHandlerDeny(): { action: 'deny' } {
  return { action: 'deny' };
}

export function mainWindowReadyShouldShow(smoke: boolean): boolean {
  return !smoke;
}

export function serviceWorkStillWanted(isQuitting: boolean, enabled: boolean): boolean {
  return !isQuitting && enabled;
}

export function stateContentUnchanged(json: string | undefined, lastJson: string): boolean {
  return json !== undefined && json === lastJson;
}

export function skipUnchangedStatePush(unchanged: boolean, alreadyPushed: boolean): boolean {
  return unchanged && alreadyPushed;
}

export function updateCheckShouldSchedule(
  checkUpdates: boolean,
  alreadyScheduled: boolean,
): boolean {
  return checkUpdates && !alreadyScheduled;
}

export function clipboardPollIntervalUnchanged(
  hasTimer: boolean,
  currentMs: number,
  nextMs: number,
): boolean {
  return hasTimer && currentMs === nextMs;
}

export function generationStillCurrent(generation: number, current: number): boolean {
  return generation === current;
}

export function windowIsOpen<T extends { isDestroyed(): boolean }>(
  win: T | null | undefined,
): win is T {
  return extraWindowReady(!!win, !!win?.isDestroyed());
}

export function windowIsVisible(visible: boolean | undefined): boolean {
  return !!visible;
}

export function nativeDialogParent<T extends { isDestroyed(): boolean }>(
  win: T | null | undefined,
): T | undefined {
  return windowIsOpen(win) ? win : undefined;
}

export function windowContentsSendable<
  T extends { isDestroyed(): boolean; webContents: { isDestroyed(): boolean } },
>(win: T | null | undefined): win is T {
  return windowIsOpen(win) && !win.webContents.isDestroyed();
}

/** 独立面板 / 全屏 overlay 的 showInactive / hide，避免无变化时反复调用 */
export function windowVisibilityAction(
  shouldShow: boolean,
  isVisible: boolean,
): 'show' | 'hide' | 'none' {
  if (shouldShow && !isVisible) return 'show';
  if (!shouldShow && isVisible) return 'hide';
  return 'none';
}

export function windowVisibilityShouldShow(action: 'show' | 'hide' | 'none'): boolean {
  return action === 'show';
}

export function windowVisibilityShouldHide(action: 'show' | 'hide' | 'none'): boolean {
  return action === 'hide';
}

/** 多窗口 state 推送合并窗口 */
export const BROADCAST_DEBOUNCE_MS = 80;

/** Windows 上炉石已退出则隐藏 overlay；其它平台不跟进程走 */
export function hideOverlayWhenHsExited(platform: string, hsProcessRunning: boolean): boolean {
  return platform === 'win32' && !hsProcessRunning;
}

export function overlaySceneFlags(
  scene: string | undefined,
  hasArenaChoices: boolean,
  draftMode?: string | null,
): { sceneGameplay: boolean; arenaDrafting: boolean } {
  // Arena.log 已离开 DRAFTING（做好准备等）时，勿因 Mono 残留三选一或 DRAFT 场景吊着悬浮层
  if (draftMode != null && draftMode !== '' && draftMode !== 'DRAFTING') {
    return { sceneGameplay: scene === 'GAMEPLAY', arenaDrafting: false };
  }
  return {
    sceneGameplay: scene === 'GAMEPLAY',
    arenaDrafting: scene === 'DRAFT' || hasArenaChoices,
  };
}

/** 异常丢失后防抖再建，避免崩溃风暴连打 BrowserWindow */
export const LOST_WINDOW_REBUILD_DEBOUNCE_MS = 400;
/** 同一时间窗内最多再建次数 */
export const LOST_WINDOW_REBUILD_MAX = 5;
/** 再建次数统计窗口 */
export const LOST_WINDOW_REBUILD_WINDOW_MS = 60_000;

/**
 * 窗口丢失后是否允许再建。
 * 应用退出 / 我方主动 destroy / 用户点关闭 → 绝不再建（避免退出死循环）。
 */
export function lostWindowRebuildAllowed(opts: {
  isQuitting: boolean;
  ownedClose: boolean;
  userClosed: boolean;
  shouldBeVisible: boolean;
}): boolean {
  if (opts.isQuitting || opts.ownedClose || opts.userClosed) return false;
  return opts.shouldBeVisible;
}

/** 时间窗耗尽则重置计数；窗内超过上限则拒绝 */
export function lostWindowRebuildBudgetOk(
  attempts: number,
  windowStartMs: number,
  nowMs: number,
  maxAttempts = LOST_WINDOW_REBUILD_MAX,
  windowMs = LOST_WINDOW_REBUILD_WINDOW_MS,
): { ok: boolean; resetWindow: boolean } {
  if (windowStartMs <= 0 || nowMs - windowStartMs >= windowMs) {
    return { ok: true, resetWindow: true };
  }
  return { ok: attempts < maxAttempts, resetWindow: false };
}

/** 可注入的窗口外形：测试用 EventEmitter 风格 fake，生产用 BrowserWindow */
export interface RecoverableWindowLike {
  on(event: string, listener: (...args: unknown[]) => void): void;
  webContents: {
    on(event: string, listener: (...args: unknown[]) => void): void;
  };
}

export function attachLostWindowWatchers(
  win: RecoverableWindowLike,
  handlers: { onClosed: () => void; onRenderGone: () => void },
): void {
  win.on('closed', handlers.onClosed);
  win.webContents.on('render-process-gone', handlers.onRenderGone);
}

export interface LostWindowRebuildScheduler {
  now(): number;
  schedule(fn: () => void, ms: number): unknown;
  cancel(id: unknown): void;
}

/** 防抖 + 次数上限的再建闸门；调度器可注入，便于单测不碰真实定时器 */
export class LostWindowRebuildGate {
  private attempts = 0;
  private windowStart = 0;
  private timer: unknown = null;

  constructor(
    private readonly scheduler: LostWindowRebuildScheduler = {
      now: () => Date.now(),
      schedule: (fn, ms) => setTimeout(fn, ms),
      cancel: (id) => {
        if (typeof id === 'object' || typeof id === 'number')
          clearTimeout(id as ReturnType<typeof setTimeout>);
      },
    },
    private readonly debounceMs = LOST_WINDOW_REBUILD_DEBOUNCE_MS,
  ) {}

  get pending(): boolean {
    return this.timer !== null;
  }

  request(rebuild: () => void): boolean {
    const now = this.scheduler.now();
    const budget = lostWindowRebuildBudgetOk(this.attempts, this.windowStart, now);
    if (budget.resetWindow) {
      this.attempts = 0;
      this.windowStart = now;
    }
    if (!budget.ok) return false;
    if (this.timer !== null) return true;
    this.timer = this.scheduler.schedule(() => {
      this.timer = null;
      this.attempts += 1;
      rebuild();
    }, this.debounceMs);
    return true;
  }

  cancelPending(): void {
    if (this.timer === null) return;
    this.scheduler.cancel(this.timer);
    this.timer = null;
  }
}
