/** overlay / 剪贴板轮询策略，无 electron 依赖。 */
import type { SidecarHsWindow } from './memoryReader';
import type { DipRect, HsWindowVM } from './types';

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

export function instancePresent<T extends object>(instance: T | null | undefined): instance is T {
  return !!instance;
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
  /**
   * 炉石是否在前台（侧车协议 v2 §3）。**undefined = 未知**（老侧车 / 侧车关闭 / 窗口没找到），
   * 未知时一律不因失焦隐藏——宁可多显示也不要因为读不到状态把悬浮层整层吞掉（O1 fail-open）。
   */
  hsForeground?: boolean;
  /** 炉石是否最小化；未知同上 */
  hsMinimized?: boolean;
  /** 设置项 overlayHideWhenUnfocused */
  hideWhenUnfocused?: boolean;
  /** 主播模式：遮罩必须常驻，不随失焦消失 */
  streamerMode?: boolean;
  /**
   * 前台是本应用窗口。侧车 GetForegroundWindow 只认炉石进程，
   * 点开状态页会被判成 hsForeground=false；那种情况不得藏悬浮层。
   */
  companionForeground?: boolean;
}): boolean {
  if (!opts.overlayEnabled) return false;
  if (opts.overlayPreview) return true;
  if (opts.hideWhenHsExited) return false;
  if (!(opts.inGame || opts.sceneGameplay || !!opts.arenaDrafting)) return false;
  // 最小化：游戏画面根本不在屏幕上，盖着的只会是别的窗口，与设置项无关
  if (opts.hsMinimized === true) return false;
  if (opts.streamerMode) return true;
  if (overlayUnfocusedShouldHide(opts)) return false;
  return true;
}

/** 「炉石不在前台时隐藏」：真正切到其它应用才藏；本应用抢焦点不算失焦。 */
export function overlayUnfocusedShouldHide(opts: {
  hideWhenUnfocused?: boolean;
  hsForeground?: boolean;
  companionForeground?: boolean;
}): boolean {
  if (!opts.hideWhenUnfocused) return false;
  if (opts.hsForeground !== false) return false;
  if (opts.companionForeground) return false;
  return true;
}

/** 侧车 VM 叠上「本应用在前台」；不改缓存对象，避免污染指纹。 */
export function withCompanionForeground(
  vm: HsWindowVM | undefined,
  companionForeground: boolean,
): HsWindowVM | undefined {
  if (!vm) return undefined;
  if (companionForeground) {
    return vm.companionForeground ? vm : { ...vm, companionForeground: true };
  }
  if (!vm.companionForeground) return vm;
  const next = { ...vm };
  delete next.companionForeground;
  return next;
}

/* ────────────────── 侧车跟窗（协议 v2 §4 / M2 / O1-O4） ────────────────── */

/** 悬浮层跟窗的最小客户区（DIP）：比这更小多半是登录/加载期的过渡窗口，宁可回落按显示器 */
const HS_WINDOW_MIN_FOLLOW_SIDE = 200;

/**
 * 跟窗快照的新鲜度（ms）。侧车每 150 ms 采样、变化才发，再加进程卡顿余量取 15 s：
 * 超期即当作「读不到窗口」回落按显示器逻辑，而不是一直贴在一个早就不存在的矩形上。
 */
export const HS_WINDOW_STALE_MS = 15_000;

export function hsWindowFresh(
  vm: { updatedAt: number } | undefined,
  now: number,
  ttlMs = HS_WINDOW_STALE_MS,
): boolean {
  return !!vm && now - vm.updatedAt < ttlMs;
}

/**
 * 内容指纹：侧车帧带自增 `ts`，直接比对对象会让 updatedAt 每帧变化 → state 指纹每帧变 → 广播风暴。
 * 只把真正影响显隐与几何的字段入纹。
 */
export function hsWindowFingerprint(raw: SidecarHsWindow | undefined): string {
  if (!raw) return '';
  if (!raw.present) return 'absent';
  const c = raw.client;
  const m = raw.monitor;
  return [
    c ? `${c.x},${c.y},${c.w},${c.h}` : '',
    m ? `${m.workX},${m.workY},${m.workW},${m.workH}` : '',
    raw.foreground === undefined ? '?' : raw.foreground ? 'fg' : 'bg',
    raw.minimized === undefined ? '?' : raw.minimized ? 'min' : 'norm',
    raw.mode ?? '?',
    raw.dpi ?? '?',
  ].join('|');
}

/**
 * 侧车快照（物理像素）→ AppState.hs.hsWindow（DIP）。
 * `toDip` 由调用方注入（生产是 Electron `screen.screenToDipRect`，非 Windows 与测试用恒等），
 * 本函数因此不依赖 electron，可直接单测。
 */
export function hsWindowToVM(
  raw: SidecarHsWindow | undefined,
  toDip: (rect: DipRect) => DipRect,
  now: number,
): HsWindowVM | undefined {
  if (!raw?.present || !raw.client) return undefined;
  if (raw.client.w <= 0 || raw.client.h <= 0) return undefined;
  const client = toDip({
    x: raw.client.x,
    y: raw.client.y,
    width: raw.client.w,
    height: raw.client.h,
  });
  const vm: HsWindowVM = { client, updatedAt: now };
  if (raw.monitor) {
    vm.monitorWork = toDip({
      x: raw.monitor.workX,
      y: raw.monitor.workY,
      width: raw.monitor.workW,
      height: raw.monitor.workH,
    });
  }
  if (raw.foreground !== undefined) vm.foreground = raw.foreground;
  if (raw.minimized !== undefined) vm.minimized = raw.minimized;
  if (raw.mode !== undefined) vm.mode = raw.mode;
  if (raw.dpi !== undefined) vm.dpi = raw.dpi;
  return vm;
}

/**
 * 全屏透明窗的目标矩形：能跟窗就贴炉石客户区（O2/O3——舞台按客户区算，任务栏不再啃掉 40px），
 * 否则回落到显示器工作区（侧车关闭 / present=false / 快照过期 / 客户区过小）。
 */
export function overlayTargetBounds(opts: {
  hsWindow?: HsWindowVM;
  fallbackWorkArea: DipRect;
  now: number;
  staleMs?: number;
  minSide?: number;
}): DipRect {
  const vm = opts.hsWindow;
  const minSide = opts.minSide ?? HS_WINDOW_MIN_FOLLOW_SIDE;
  if (
    hsWindowFresh(vm, opts.now, opts.staleMs) &&
    vm &&
    vm.client.width >= minSide &&
    vm.client.height >= minSide
  ) {
    return vm.client;
  }
  return opts.fallbackWorkArea;
}

/** 独占全屏：Electron 置顶窗画不上去，状态页据此提示改无边框窗口（O4） */
export function hsWindowExclusiveFullscreen(vm: HsWindowVM | undefined): boolean {
  return vm?.mode === 'fullscreen';
}

/** 仅本地 file:// 页面允许写入已净化剪贴板；其它权限一律拒绝 */
export function rendererClipboardWriteAllowed(url: string, permission: string): boolean {
  return url.startsWith('file://') && permission === 'clipboard-sanitized-write';
}

/**
 * 主窗口 / overlay / 独立面板共用：沙箱 + 隔离 + 禁 node；打包后关 DevTools。
 * spellcheck 必须显式关（M9）：Windows 上 Chromium 默认会去 Google CDN 下词典，
 * CSP 不约束这一层；本应用没有长文本输入，拼写检查毫无收益却多一条出网。
 */
export function rendererWebPreferences(
  preload: string,
  packaged: boolean,
): {
  preload: string;
  contextIsolation: true;
  nodeIntegration: false;
  sandbox: true;
  devTools: boolean;
  spellcheck: false;
} {
  return {
    preload,
    contextIsolation: true,
    nodeIntegration: false,
    sandbox: true,
    devTools: !packaged,
    spellcheck: false,
  };
}

/**
 * 全屏 overlay 是否显示。
 *
 * 原实现里独立面板与全屏层**互斥**：一开独立面板就把整个全屏层关掉，于是留牌舞台、
 * 竞技场评分舞台、对手手牌标记条、主播遮罩这些只存在于全屏层的东西一起没了——
 * 双屏用户想要的只是「把卡组面板挪到副屏」，不是「放弃游戏画面上的一切」。
 * 改为可并存：全屏层只按 overlayShouldShow 走，独立面板是额外的窗口而不是替代品。
 * （面板本身在两处重复显示的问题由渲染层按 solo-panel 决定，不在这一层。）
 */
export function fullscreenOverlayShouldShow(opts: {
  extraWindows: boolean;
  streamerMode: boolean;
  overlayShouldShow: boolean;
}): boolean {
  return opts.overlayShouldShow;
}

/** 锁定穿透时永远忽略鼠标；否则跟 hover 请求走 */
export function overlayClickThroughIgnore(locked: boolean, ignore: boolean): boolean {
  return locked || ignore;
}

/** 强制刷新穿透：先写成与锁定态相反，applyOverlayIgnore 才会真正 setIgnoreMouseEvents */
export function overlayIgnoringForceRefreshSeed(locked: boolean): boolean {
  return !locked;
}

export function isDevToolsToggleKey(input: { key?: string; type?: string }): boolean {
  return input.key === 'F12' && input.type === 'keyDown';
}

/**
 * 托盘模式：非退出关闭改隐藏。
 * `trayPresent` 是硬前提——托盘建不出来时仍去隐藏，会得到一个「窗口没了、托盘也没有」
 * 的僵尸进程（close 被 preventDefault，window-all-closed 永不触发，M-02 那一类）。
 * 2026-09-19 缺省翻到 true 之后这条路径成了默认路径，所以前提必须显式传进来。
 */
export function mainWindowCloseShouldHide(
  isQuitting: boolean,
  minimizeToTray: boolean,
  trayPresent: boolean,
): boolean {
  return !isQuitting && minimizeToTray && trayPresent;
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

const EXTRA_PANEL_META: Record<
  ExtraPanel,
  {
    search: string;
    titleKey:
      'win.extraDeckTitle' | 'win.extraOppTitle' | 'win.extraBgTitle' | 'win.extraArenaTitle';
    titleFallback: string;
    boundsKey:
      'extraWinDeckBounds' | 'extraWinOppBounds' | 'extraWinBgBounds' | 'extraWinArenaBounds';
  }
> = {
  deck: {
    search: 'panel=deck',
    titleKey: 'win.extraDeckTitle',
    titleFallback: 'HearthMate — Deck',
    boundsKey: 'extraWinDeckBounds',
  },
  opp: {
    search: 'panel=opp',
    titleKey: 'win.extraOppTitle',
    titleFallback: 'HearthMate — Opponent',
    boundsKey: 'extraWinOppBounds',
  },
  bg: {
    search: 'panel=bg',
    titleKey: 'win.extraBgTitle',
    titleFallback: 'HearthMate — Battlegrounds',
    boundsKey: 'extraWinBgBounds',
  },
  arena: {
    search: 'panel=arena',
    titleKey: 'win.extraArenaTitle',
    titleFallback: 'HearthMate — Arena',
    boundsKey: 'extraWinArenaBounds',
  },
};

/** 独立面板 URL：只放行登记过的面板名 */
export function extraPanelSearch(panel: ExtraPanel): string {
  return EXTRA_PANEL_META[panel].search;
}

/**
 * 广播去重指纹：剥离每次必变的 seq 与仅随语言切换的 i18n 字典（字典已不随每帧下发，
 * 语言仍由 state.lang 参与比对）。`versioned` 里的字段以「版本号」替代内容参与比对——
 * 这些字段（metaStats / cloud.archetypes 等）在 buildState 里按版本号记忆化，内容只随
 * 版本号变，用版本号当脏标记就够了，不必每帧把上千键序列化一遍。
 */
export function stateContentKey<T extends { seq: number; i18n?: unknown }>(
  state: T,
  versioned: Record<string, string | number> = {},
): string {
  const probe: Record<string, unknown> = { ...state, seq: 0, i18n: undefined };
  for (const [field, version] of Object.entries(versioned)) {
    if (field in probe) probe[field] = `#v${version}`;
  }
  return JSON.stringify(probe);
}

/** 热键加速键：空白视为未配置 */
export function overlayHotkeyAccel(raw: string | undefined | null): string {
  return raw?.trim() ?? '';
}

/* ────────────────── 热键组（O5）：主进程 → 悬浮层推送 ────────────────── */

export const OVERLAY_HOTKEY_CHANNEL = 'overlay-hotkey';

type OverlayHotkeyAction = 'toggle-lock' | 'toggle-panel' | 'next-deck';

export interface OverlayHotkeyPayload {
  action: OverlayHotkeyAction;
  panel?: ExtraPanel;
}

/**
 * 热键设置键 → 动作。
 * toggle-lock 与 next-deck 的**权威动作在主进程**（改设置 / 换卡组），推送只是让悬浮层
 * 能就地给一句反馈；toggle-panel 纯粹是渲染层的显隐，主进程只转发。
 */
export const OVERLAY_HOTKEY_BINDINGS: readonly {
  setting:
    | 'hotkeyToggleLock'
    | 'hotkeyPanelDeck'
    | 'hotkeyPanelOpp'
    | 'hotkeyPanelBg'
    | 'hotkeyPanelArena'
    | 'hotkeyNextDeck';
  payload: OverlayHotkeyPayload;
}[] = [
  { setting: 'hotkeyToggleLock', payload: { action: 'toggle-lock' } },
  { setting: 'hotkeyPanelDeck', payload: { action: 'toggle-panel', panel: 'deck' } },
  { setting: 'hotkeyPanelOpp', payload: { action: 'toggle-panel', panel: 'opp' } },
  { setting: 'hotkeyPanelBg', payload: { action: 'toggle-panel', panel: 'bg' } },
  { setting: 'hotkeyPanelArena', payload: { action: 'toggle-panel', panel: 'arena' } },
  { setting: 'hotkeyNextDeck', payload: { action: 'next-deck' } },
];

/**
 * 渲染层侧的入参校验（preload-overlay 内联同一口径）：推送通道虽然只来自主进程，
 * 但 overlay.ts 拿到的 payload 仍要过一道形状检查，免得一个笔误把 panel 名当选择器用。
 */
export function parseOverlayHotkeyPayload(raw: unknown): OverlayHotkeyPayload | null {
  const o = raw as { action?: unknown; panel?: unknown } | null;
  const action = o?.action;
  if (action !== 'toggle-lock' && action !== 'toggle-panel' && action !== 'next-deck') return null;
  if (action !== 'toggle-panel') return { action };
  const panel = o?.panel;
  if (typeof panel !== 'string' || !(EXTRA_PANELS as readonly string[]).includes(panel))
    return null;
  return { action, panel: panel as ExtraPanel };
}

/** 卡组库里的下一套：当前不在库里（或库为空）时回到第一套 */
export function nextDeckCode(
  decks: readonly { code: string }[],
  currentCode: string | undefined,
): string | undefined {
  if (!decks.length) return undefined;
  const idx = decks.findIndex((d) => d.code === currentCode);
  return decks[(idx + 1) % decks.length]?.code;
}

export function hasActiveTimer<T>(timer: T | null | undefined): timer is T {
  return timer != null;
}

export function timerShouldUnref<T extends { unref?: () => unknown }>(
  timer: T | null | undefined,
): timer is T & { unref: () => unknown } {
  return typeof timer?.unref === 'function';
}

export function processIsQuitting(isQuitting: boolean): boolean {
  return isQuitting;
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

/** 开关关闭时不下发该状态字段（obs/twitch/http overlay/内存侧车） */
export function whenEnabled<T>(enabled: boolean, value: T): T | undefined {
  return enabled ? value : undefined;
}

/** 托盘驻留：有托盘且非退出时，窗口全关也不退出 */
export function shouldStayAliveForTray(hasTray: boolean, isQuitting: boolean): boolean {
  return hasTray && !isQuitting;
}

export const OVERLAY_ALWAYS_ON_TOP_LEVEL = 'screen-saver' as const;

export function overlayIgnoreMouseOpts(): { forward: true } {
  return { forward: true };
}

export function windowOpenHandlerDeny(): { action: 'deny' } {
  return { action: 'deny' };
}

export function serviceWorkStillWanted(isQuitting: boolean, enabled: boolean): boolean {
  return !isQuitting && enabled;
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
  return !!win && !win.isDestroyed();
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
interface RecoverableWindowLike {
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

interface LostWindowRebuildScheduler {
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
