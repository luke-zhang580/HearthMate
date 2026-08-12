import {
  app,
  BrowserWindow,
  clipboard,
  dialog,
  globalShortcut,
  ipcMain,
  Menu,
  nativeImage,
  screen,
  shell,
  Tray,
} from 'electron';
import { exec } from 'node:child_process';
import * as fs from 'node:fs';
import * as path from 'node:path';
import { ArenaStore } from './arenaStore';
import { ArchetypeDb } from './archetypes';
import { CardsDb } from './cards';
import { analyzeDeck } from './deckAnalysis';
import { DeckLibrary } from './deckLibrary';
import { decodeDeckstring, extractDeckstring } from './deckstring';
import { ArenaLogParser } from './hs/arenaLog';
import { ensureLogConfig } from './hs/logConfig';
import { LogWatcher } from './hs/logWatcher';
import { I18n } from './i18n';
import { MetaStatsDb } from './metaStats';
import {
  CloudStatsService,
  CLOUD_CACHE_TTL_MS,
  type ArenaCardCloudStat,
  type BgHeroCloudStat,
  type ConstructedArchetypeCloudStat,
} from './cloudStats';
import { officialImages } from './officialCards';
import { QualityStore } from './quality';
import { defaultSettings, SettingsStore } from './settings';
import { HttpOverlayServer } from './httpOverlay';
import { MemoryReaderService } from './memoryReader';
import { ObsClient } from './obs';
import { MatchStore, matchesToCsv } from './stats';
import { Tracker } from './tracker';
import { TwitchBot } from './twitchBot';
import { simulateBattle, type SimMinion } from './bgSim';
import { setBgSimProCacheDir, setBgSimProEnabled, simulateBattlePro } from './bgSimPro';
import type { AppState, OppVM } from './types';

const SMOKE = process.argv.includes('--smoke');

/** 填 owner/repo 后生效（如 yourname/hearthmate）；为空则跳过更新检查 */
const UPDATE_REPO = '';

/** 16×16 金色方块托盘图标（内联 dataURL，避免依赖额外资源文件） */
const TRAY_ICON_DATA_URL =
  'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAABAAAAAQCAYAAAAf8/9hAAAAGklEQVR42mO4sj7rPyWYYdSAUQNGDRguBgAAnxHsH5bn4tsAAAAASUVORK5CYII=';

const HS_CANDIDATES = [
  'C:\\Program Files (x86)\\Hearthstone',
  'C:\\Program Files\\Hearthstone',
  'D:\\Program Files (x86)\\Hearthstone',
  'D:\\Hearthstone',
  'E:\\Hearthstone',
];

let mainWin: BrowserWindow | null = null;
let overlayWin: BrowserWindow | null = null;
/** HDT 式独立面板窗口（双屏） */
let extraDeckWin: BrowserWindow | null = null;
let extraOppWin: BrowserWindow | null = null;
let settings: SettingsStore;
let i18n: I18n;
let cardsDb: CardsDb;
let metaStats: MetaStatsDb;
/** Firestone 公开统计服务（可选） */
let cloudStats: CloudStatsService | null = null;
let cloudBgHeroes: Map<string, BgHeroCloudStat> | null = null;
let cloudArenaCards: Map<string, ArenaCardCloudStat> | null = null;
let cloudArenaUgCards: Map<string, ArenaCardCloudStat> | null = null;
let cloudArchetypes: Map<string, ConstructedArchetypeCloudStat> | null = null;
let cloudStatsUpdatedAt: number | undefined;
let cloudRefreshTimer: ReturnType<typeof setInterval> | null = null;
/** 实验性只读内存侧车 */
let memoryReader: MemoryReaderService | null = null;
let cloudStartupTimer: ReturnType<typeof setTimeout> | null = null;
let tracker: Tracker;
let matches: MatchStore;
let deckLib: DeckLibrary;
let arenaStore: ArenaStore;
let arenaParser: ArenaLogParser;
let watcher: LogWatcher;
let hsProcessRunning = false;
let logConfigChanged = false;
let overlayIgnoring = true;
/** 真正退出中（避免托盘 hide 与 quit 互相死循环） */
let isQuitting = false;
let tray: Tray | null = null;
/** 上一帧 myTurn，用于回合闪烁检测 */
let lastMyTurn = false;
/** 上一帧 inGame，用于 OBS 自动录制起停 */
let lastInGame = false;
let updateAvailable: string | undefined;
let clipboardTimer: ReturnType<typeof setInterval> | null = null;
let lastClipboardText = '';
let lastClipboardDeck = '';
let updateCheckScheduled = false;
let obsClient: ObsClient | null = null;
let obsStopTimer: ReturnType<typeof setTimeout> | null = null;
let twitchBot: TwitchBot | null = null;
let httpOverlay: HttpOverlayServer | null = null;
/** HTTP overlay 启动失败标记（端口占用等） */
let httpOverlayFailed = false;

if (!app.requestSingleInstanceLock()) {
  app.quit();
} else {
  app.on('second-instance', () => {
    if (mainWin) {
      if (mainWin.isMinimized()) mainWin.restore();
      mainWin.show();
      mainWin.focus();
    }
  });
}

function resolveHsDir(): string {
  const custom = settings.all.hsPath?.trim();
  const candidates = custom ? [custom, ...HS_CANDIDATES] : HS_CANDIDATES;
  for (const c of candidates) {
    try {
      if (fs.existsSync(path.join(c, 'Hearthstone.exe')) || fs.existsSync(path.join(c, 'Logs'))) return c;
    } catch {
      /* ignore */
    }
  }
  return '';
}

/** 对手重逢战绩缓存：仅在 oppName 变化或新战绩写入时重算 */
let rematchCache: { name: string; history?: { wins: number; losses: number } } | null = null;

function rematchHistory(oppName: string): { wins: number; losses: number } | undefined {
  if (rematchCache?.name === oppName) return rematchCache.history;
  let wins = 0;
  let losses = 0;
  // matches.list() 仅含已结束对局，天然排除进行中对局
  for (const m of matches.list()) {
    if (m.oppName !== oppName) continue;
    if (m.result === 'WON') wins++;
    else if (m.result === 'LOST') losses++;
  }
  const history = wins || losses ? { wins, losses } : undefined;
  rematchCache = { name: oppName, history };
  return history;
}

function buildOppState(): OppVM {
  const opp = tracker.oppVM();
  if (!opp.name) return opp;
  const history = rematchHistory(opp.name);
  return history ? { ...opp, history } : opp;
}

function buildState(): AppState {
  let bg = tracker.bgVM();
  // 注入 Firestone 战棋英雄场均/前四（仅展示用，不影响本地模拟）
  if (bg && cloudBgHeroes && cloudBgHeroes.size > 0) {
    bg = {
      ...bg,
      heroes: bg.heroes.map((h) => {
        const st = cloudBgHeroes!.get(h.heroCardId);
        if (!st) return h;
        return {
          ...h,
          avgPlace: st.avgPlace,
          top4Pct: st.top4,
          // 兼容旧字段名
          cloudAvgPlace: st.avgPlace,
          cloudTop4: st.top4,
        };
      }),
    };
  }
  // 云端原型胜率 → AppState.cloud（供悬浮层 #opp-sub title）
  let cloud: AppState['cloud'] = null;
  if (settings.all.cloudStatsEnabled && cloudArchetypes && cloudArchetypes.size > 0) {
    const archetypes: Record<string, number> = {};
    for (const [name, st] of cloudArchetypes) archetypes[name] = st.wr;
    cloud = { archetypes };
  }
  return {
    lang: settings.all.lang,
    i18n: i18n.all,
    settings: settings.all,
    hs: {
      hsPath: resolveHsDir() || undefined,
      logsDir: watcher?.logsDir,
      scene: tracker?.scene,
      processRunning: hsProcessRunning,
      logConfigChanged,
      updateAvailable,
      obsConnected: settings.all.obsEnabled ? !!obsClient?.isConnected : undefined,
      twitchConnected: settings.all.twitchEnabled ? !!twitchBot?.connected : undefined,
      httpOverlayUrl: settings.all.httpOverlayEnabled
        ? httpOverlayFailed
          ? undefined
          : httpOverlay?.url
        : undefined,
      cloudStatsUpdatedAt,
      memReader: settings.all.memoryReaderEnabled
        ? memoryReader?.current ?? { attached: false }
        : undefined,
    },
    cardsDb: {
      status: cardsDb.status,
      locale: cardsDb.locale,
      count: cardsDb.count,
      error: cardsDb.error,
    },
    deck: tracker.deckVM(),
    opp: buildOppState(),
    game: tracker.gameVM(),
    secrets: tracker.secretVM(),
    grave: tracker.graveVM(),
    counters: tracker.countersVM(),
    effects: tracker.effectsVM(),
    bg,
    bgPool: tracker.bgPoolVM(),
    metaStats: metaStats.isEmpty() ? null : metaStats.toMap(),
    cloud,
  };
}

let broadcastTimer: ReturnType<typeof setTimeout> | null = null;
function broadcast(): void {
  if (broadcastTimer) return;
  broadcastTimer = setTimeout(() => {
    broadcastTimer = null;
    maybeFlashTurn();
    maybeObsRecord();
    const state = buildState();
    const targets = [mainWin, overlayWin, extraDeckWin, extraOppWin].filter(
      (w): w is BrowserWindow => !!w && !w.isDestroyed(),
    );
    for (const w of targets) {
      w.webContents.send('state', state);
    }
    updateOverlayVisibility();
  }, 80);
}

/** inGame 且 myTurn 从 false→true 时任务栏闪烁 */
function maybeFlashTurn(): void {
  const game = tracker?.gameVM();
  const myTurn = !!(game?.inGame && game.myTurn);
  if (settings?.all.notifyTurnFlash && myTurn && !lastMyTurn) {
    mainWin?.flashFrame(true);
  }
  lastMyTurn = myTurn;
}

/** 对局开始 StartRecord；对局结束且有 result 时延迟 3s StopRecord */
function maybeObsRecord(): void {
  try {
    if (!settings?.all.obsEnabled || !obsClient) {
      lastInGame = !!(tracker?.gameVM()?.inGame);
      return;
    }
    const game = tracker?.gameVM();
    const inGame = !!game?.inGame;
    if (!lastInGame && inGame) {
      if (obsStopTimer) {
        clearTimeout(obsStopTimer);
        obsStopTimer = null;
      }
      obsClient.startRecord();
    } else if (lastInGame && !inGame && game?.result) {
      if (obsStopTimer) clearTimeout(obsStopTimer);
      obsStopTimer = setTimeout(() => {
        obsStopTimer = null;
        try {
          obsClient?.stopRecord();
        } catch (err) {
          console.warn('[obs] stopRecord', err);
        }
      }, 3000);
    }
    lastInGame = inGame;
  } catch (err) {
    console.warn('[obs] maybeObsRecord', err);
  }
}

function syncObsClient(): void {
  try {
    if (!obsClient) {
      obsClient = new ObsClient();
      obsClient.onStatusChange = () => broadcast();
    }
    obsClient.configure({
      enabled: !!settings.all.obsEnabled,
      url: settings.all.obsUrl,
      password: settings.all.obsPassword,
    });
  } catch (err) {
    console.warn('[obs] syncObsClient', err);
  }
}

/** 今日战绩：按本地日历日过滤 matches.list() */
function todayRecord(): { w: number; l: number } {
  const start = new Date();
  start.setHours(0, 0, 0, 0);
  const startTs = start.getTime();
  let w = 0;
  let l = 0;
  for (const m of matches.list()) {
    if (m.ts < startTs) continue;
    if (m.result === 'WON') w++;
    else if (m.result === 'LOST') l++;
  }
  return { w, l };
}

function syncTwitchBot(): void {
  try {
    if (!twitchBot) {
      twitchBot = new TwitchBot(
        () => {
          const d = tracker?.deckVM();
          if (!d) return null;
          return { name: d.name, code: d.code };
        },
        () => todayRecord(),
      );
      twitchBot.setStatusListener(() => broadcast());
    }
    twitchBot.sync(
      !!settings.all.twitchEnabled,
      settings.all.twitchChannel ?? '',
      settings.all.twitchOauth ?? '',
    );
  } catch (err) {
    console.warn('[twitch] syncTwitchBot', err);
  }
}

function overlayDeckJson() {
  const d = tracker?.deckVM();
  if (!d) return null;
  return {
    name: d.name,
    totalRemaining: d.totalRemaining,
    cards: d.cards.map((c) => ({ name: c.name, remaining: c.remaining })),
  };
}

function syncHttpOverlay(): void {
  try {
    if (!httpOverlay) httpOverlay = new HttpOverlayServer();
    if (!settings.all.httpOverlayEnabled) {
      httpOverlay.stop();
      httpOverlayFailed = false;
      return;
    }
    const port = Number(settings.all.httpOverlayPort) || 9666;
    httpOverlayFailed = false;
    httpOverlay.start(port, () => overlayDeckJson());
    // listen 是异步的：短暂轮询后把失败/URL 刷到状态页
    setTimeout(() => {
      if (!settings.all.httpOverlayEnabled) return;
      if (httpOverlay?.failed || !httpOverlay?.url) {
        httpOverlayFailed = true;
        console.warn('[httpOverlay] port busy or listen failed:', port);
      } else {
        httpOverlayFailed = false;
      }
      broadcast();
    }, 150);
  } catch (err) {
    httpOverlayFailed = true;
    console.warn('[httpOverlay] syncHttpOverlay', err);
  }
}

/** 停止云统计定时器并清空内存态 */
function stopCloudStats(): void {
  if (cloudStartupTimer) {
    clearTimeout(cloudStartupTimer);
    cloudStartupTimer = null;
  }
  if (cloudRefreshTimer) {
    clearInterval(cloudRefreshTimer);
    cloudRefreshTimer = null;
  }
  cloudBgHeroes = null;
  cloudArenaCards = null;
  cloudArenaUgCards = null;
  cloudArchetypes = null;
  cloudStatsUpdatedAt = undefined;
}

/** 拉取并注入 BG / 竞技场 / 原型云统计 */
async function refreshCloudStats(): Promise<void> {
  if (!settings.all.cloudStatsEnabled || !cloudStats) return;
  cloudStats.enabled = true;
  try {
    const [bg, arena, arenaUg, archetypes, constructed] = await Promise.all([
      cloudStats.bgHeroStats(),
      cloudStats.arenaCardStats('arena'),
      cloudStats.arenaCardStats('underground'),
      cloudStats.constructedArchetypes(),
      cloudStats.getConstructedCardStats(),
    ]);
    if (!settings.all.cloudStatsEnabled) return;
    cloudBgHeroes = bg;
    cloudArenaCards = arena;
    cloudArenaUgCards = arenaUg;
    cloudArchetypes = archetypes;
    // 先重载本地 meta，再合入云端卡牌表现（避免重复叠加）
    metaStats.loadFromFiles([
      path.join(app.getPath('userData'), 'meta-stats.json'),
      path.join(app.getAppPath(), 'data', 'meta-stats.json'),
    ]);
    if (constructed && Object.keys(constructed).length > 0) {
      metaStats.mergeExternal(constructed);
    }
    cloudStatsUpdatedAt = cloudStats.updatedAt ?? Date.now();
    broadcast();
  } catch {
    /* 静默：网络失败不影响主流程 */
  }
}

/**
 * 设置开关驱动：开启后立即预热（smoke 无延迟），并每 12h 刷新；关闭则清空。
 */
function syncCloudStats(): void {
  stopCloudStats();
  if (!cloudStats) return;
  if (!settings.all.cloudStatsEnabled) {
    cloudStats.enabled = false;
    // 关闭时恢复纯本地 meta
    if (metaStats) {
      metaStats.loadFromFiles([
        path.join(app.getPath('userData'), 'meta-stats.json'),
        path.join(app.getAppPath(), 'data', 'meta-stats.json'),
      ]);
    }
    broadcast();
    return;
  }
  cloudStats.enabled = true;
  const delay = 0; // 启动后立即预热
  cloudStartupTimer = setTimeout(() => {
    cloudStartupTimer = null;
    void refreshCloudStats();
  }, delay);
  cloudRefreshTimer = setInterval(() => {
    void refreshCloudStats();
  }, CLOUD_CACHE_TTL_MS);
}

function syncMemoryReader(): void {
  if (!memoryReader) {
    memoryReader = new MemoryReaderService();
    memoryReader.onChange = () => broadcast();
  }
  memoryReader.setEnabled(!!settings.all.memoryReaderEnabled);
}

function readAppVersion(): string {
  try {
    const pkg = JSON.parse(fs.readFileSync(path.join(app.getAppPath(), 'package.json'), 'utf8')) as {
      version?: string;
    };
    return String(pkg.version ?? '0.0.0');
  } catch {
    return '0.0.0';
  }
}

function registerOverlayHotkey(): void {
  try {
    globalShortcut.unregisterAll();
  } catch {
    /* ignore */
  }
  const accel = settings.all.hotkeyToggleOverlay?.trim();
  if (!accel) return;
  try {
    const ok = globalShortcut.register(accel, () => {
      settings.set({ overlayEnabled: !settings.all.overlayEnabled });
      broadcast();
    });
    if (!ok) console.warn('[hotkey] register failed:', accel);
  } catch (err) {
    console.warn('[hotkey] register error:', accel, err);
  }
}

function showMainWindow(): void {
  if (!mainWin || mainWin.isDestroyed()) return;
  if (mainWin.isMinimized()) mainWin.restore();
  mainWin.show();
  mainWin.focus();
}

function createTray(): void {
  if (tray) return;
  const icon = nativeImage.createFromDataURL(TRAY_ICON_DATA_URL);
  tray = new Tray(icon.isEmpty() ? nativeImage.createEmpty() : icon);
  tray.setToolTip('HearthMate');
  tray.setContextMenu(
    Menu.buildFromTemplate([
      {
        label: i18n.t('tray.show'),
        click: () => showMainWindow(),
      },
      {
        label: i18n.t('tray.quit'),
        click: () => {
          isQuitting = true;
          app.quit();
        },
      },
    ]),
  );
  tray.on('double-click', () => showMainWindow());
}

function destroyTray(): void {
  if (!tray) return;
  tray.destroy();
  tray = null;
}

function syncTray(): void {
  if (settings.all.minimizeToTray) {
    createTray();
  } else {
    destroyTray();
    if (mainWin && !mainWin.isDestroyed() && !mainWin.isVisible() && !SMOKE) {
      mainWin.show();
    }
  }
}

function applyAutoLaunch(): void {
  try {
    app.setLoginItemSettings({ openAtLogin: !!settings.all.autoLaunch });
  } catch (err) {
    console.warn('[autoLaunch]', err);
  }
}

function syncClipboardWatch(): void {
  if (clipboardTimer) {
    clearInterval(clipboardTimer);
    clipboardTimer = null;
  }
  if (!settings.all.clipboardWatch) return;
  clipboardTimer = setInterval(() => {
    try {
      const text = clipboard.readText();
      if (text === lastClipboardText) return;
      lastClipboardText = text;
      const code = extractDeckstring(text);
      if (!code) return;
      const current = tracker?.deckVM()?.code;
      const currentNorm = current ? extractDeckstring(current) ?? current : '';
      if (code === lastClipboardDeck || code === currentNorm) return;
      lastClipboardDeck = code;
      if (mainWin && !mainWin.isDestroyed()) {
        mainWin.webContents.send('clipboard-deck', code);
      }
    } catch {
      /* 剪贴板读取失败静默忽略 */
    }
  }, 2000);
}

async function checkForUpdates(): Promise<void> {
  if (!UPDATE_REPO || !settings.all.checkUpdates) return;
  try {
    const res = await fetch(`https://api.github.com/repos/${UPDATE_REPO}/releases/latest`, {
      headers: { Accept: 'application/vnd.github+json', 'User-Agent': 'HearthMate' },
    });
    if (!res.ok) return;
    const data = (await res.json()) as { tag_name?: string };
    const tag = String(data.tag_name ?? '').trim();
    if (!tag) return;
    const remote = tag.replace(/^v/i, '');
    const local = readAppVersion().replace(/^v/i, '');
    if (!remote || remote === local) return;
    const ver = tag.startsWith('v') || tag.startsWith('V') ? `v${remote}` : `v${remote}`;
    console.log(`[update] new version available: ${ver} (current ${local})`);
    updateAvailable = ver;
    broadcast();
  } catch {
    /* 更新检查失败静默 */
  }
}

function scheduleUpdateCheck(): void {
  if (!settings.all.checkUpdates || updateCheckScheduled) return;
  updateCheckScheduled = true;
  setTimeout(() => {
    updateCheckScheduled = false;
    void checkForUpdates();
  }, 10000);
}

function overlayShouldShow(): boolean {
  const s = settings.all;
  if (!s.overlayEnabled) return false;
  if (s.overlayPreview) return true;
  const game = tracker.gameVM();
  return game.inGame || tracker.scene === 'GAMEPLAY';
}

function updateOverlayVisibility(): void {
  // 独立面板窗口：同步显隐；全屏 overlay 强制隐藏
  const show = overlayShouldShow();
  for (const w of [extraDeckWin, extraOppWin]) {
    if (!w || w.isDestroyed()) continue;
    if (show && !w.isVisible()) w.showInactive();
    else if (!show && w.isVisible()) w.hide();
  }
  if (!overlayWin || overlayWin.isDestroyed()) return;
  if (settings.all.extraWindows) {
    if (overlayWin.isVisible()) overlayWin.hide();
    return;
  }
  if (show && !overlayWin.isVisible()) overlayWin.showInactive();
  else if (!show && overlayWin.isVisible()) overlayWin.hide();
}

function applyOverlayIgnore(ignore: boolean): void {
  if (!overlayWin || overlayWin.isDestroyed()) return;
  const finalIgnore = settings.all.clickThroughLocked ? true : ignore;
  if (finalIgnore === overlayIgnoring) return;
  overlayIgnoring = finalIgnore;
  overlayWin.setIgnoreMouseEvents(finalIgnore, { forward: true });
}

function createMainWindow(): void {
  mainWin = new BrowserWindow({
    width: 1000,
    height: 700,
    minWidth: 820,
    minHeight: 600,
    show: false,
    autoHideMenuBar: true,
    backgroundColor: '#131120',
    title: 'HearthMate',
    webPreferences: {
      preload: path.join(__dirname, 'preload.js'),
      contextIsolation: true,
      nodeIntegration: false,
    },
  });
  mainWin.loadFile(path.join(__dirname, '../renderer/index.html'));
  mainWin.once('ready-to-show', () => {
    if (!SMOKE) mainWin?.show();
  });
  mainWin.webContents.on('before-input-event', (_e, input) => {
    if (input.key === 'F12' && input.type === 'keyDown') {
      mainWin?.webContents.toggleDevTools();
    }
  });
  // 获得焦点时停止任务栏闪烁
  mainWin.on('focus', () => {
    mainWin?.flashFrame(false);
  });
  // 托盘模式下关闭改为隐藏
  mainWin.on('close', (e) => {
    if (!isQuitting && settings.all.minimizeToTray) {
      e.preventDefault();
      mainWin?.hide();
    }
  });
  mainWin.on('closed', () => {
    mainWin = null;
    if (overlayWin && !overlayWin.isDestroyed()) overlayWin.destroy();
    destroyExtraWindows();
  });
}

function createOverlayWindow(): void {
  const wa = screen.getPrimaryDisplay().workArea;
  overlayWin = new BrowserWindow({
    x: wa.x,
    y: wa.y,
    width: wa.width,
    height: wa.height,
    transparent: true,
    frame: false,
    resizable: false,
    movable: false,
    skipTaskbar: true,
    focusable: false,
    hasShadow: false,
    show: false,
    webPreferences: {
      preload: path.join(__dirname, 'preload.js'),
      contextIsolation: true,
      nodeIntegration: false,
    },
  });
  overlayWin.setAlwaysOnTop(true, 'screen-saver');
  overlayWin.setIgnoreMouseEvents(true, { forward: true });
  overlayIgnoring = true;
  overlayWin.loadFile(path.join(__dirname, '../renderer/overlay.html'));
}

/** 从设置恢复独立窗口 bounds；x=-1 时相对主屏工作区居中并加横向偏移 */
function resolveExtraBounds(
  saved: { x: number; y: number; w: number; h: number },
  offsetX: number,
): { x: number; y: number; width: number; height: number } {
  const wa = screen.getPrimaryDisplay().workArea;
  const width = Math.max(240, saved.w > 0 ? saved.w : 300);
  const height = Math.max(300, saved.h > 0 ? saved.h : 600);
  let x = saved.x;
  let y = saved.y;
  if (x < 0 || y < 0) {
    x = wa.x + Math.floor((wa.width - width) / 2) + offsetX;
    y = wa.y + Math.floor((wa.height - height) / 2);
  }
  return { x, y, width, height };
}

function createExtraPanelWindow(
  panel: 'deck' | 'opp',
  boundsKey: 'extraWinDeckBounds' | 'extraWinOppBounds',
  offsetX: number,
): BrowserWindow {
  const b = resolveExtraBounds(settings.all[boundsKey], offsetX);
  const win = new BrowserWindow({
    x: b.x,
    y: b.y,
    width: b.width,
    height: b.height,
    minWidth: 240,
    minHeight: 300,
    frame: false,
    alwaysOnTop: true,
    skipTaskbar: false,
    resizable: true,
    backgroundColor: '#131120',
    show: false,
    title: panel === 'deck' ? 'HearthMate — Deck' : 'HearthMate — Opponent',
    webPreferences: {
      preload: path.join(__dirname, 'preload.js'),
      contextIsolation: true,
      nodeIntegration: false,
    },
  });
  win.setAlwaysOnTop(true, 'screen-saver');
  win.loadFile(path.join(__dirname, '../renderer/overlay.html'), {
    search: `panel=${panel}`,
  });

  // move/resize 防抖写回设置
  let saveTimer: ReturnType<typeof setTimeout> | null = null;
  const scheduleSaveBounds = () => {
    if (saveTimer) clearTimeout(saveTimer);
    saveTimer = setTimeout(() => {
      saveTimer = null;
      if (!win || win.isDestroyed()) return;
      const bounds = win.getBounds();
      settings.set({
        [boundsKey]: { x: bounds.x, y: bounds.y, w: bounds.width, h: bounds.height },
      });
    }, 500);
  };
  win.on('move', scheduleSaveBounds);
  win.on('resize', scheduleSaveBounds);
  // 关闭其一不退出应用；仅清空引用
  win.on('closed', () => {
    if (panel === 'deck') extraDeckWin = null;
    else extraOppWin = null;
  });
  return win;
}

function destroyExtraWindows(): void {
  for (const w of [extraDeckWin, extraOppWin]) {
    if (w && !w.isDestroyed()) {
      try {
        w.destroy();
      } catch {
        /* ignore */
      }
    }
  }
  extraDeckWin = null;
  extraOppWin = null;
}

/** 按 extraWindows 设置创建或销毁两个独立面板窗口 */
function syncExtraWindows(): void {
  if (settings.all.extraWindows) {
    if (!extraDeckWin || extraDeckWin.isDestroyed()) {
      extraDeckWin = createExtraPanelWindow('deck', 'extraWinDeckBounds', -170);
    }
    if (!extraOppWin || extraOppWin.isDestroyed()) {
      extraOppWin = createExtraPanelWindow('opp', 'extraWinOppBounds', 170);
    }
  } else {
    destroyExtraWindows();
  }
  updateOverlayVisibility();
}

function checkHsProcess(): void {
  if (process.platform !== 'win32') return;
  exec('tasklist /FI "IMAGENAME eq Hearthstone.exe" /NH', { windowsHide: true }, (_err, stdout) => {
    const running = (stdout || '').toLowerCase().includes('hearthstone.exe');
    if (running !== hsProcessRunning) {
      hsProcessRunning = running;
      broadcast();
    }
  });
}

function registerIpc(): void {
  ipcMain.handle('get-state', () => buildState());

  ipcMain.handle('set-lang', async (_e, lang: 'zh-CN' | 'en-US') => {
    settings.set({ lang });
    i18n.load(lang);
    // 语言变更后重建托盘菜单文案
    if (tray) {
      destroyTray();
      createTray();
    }
    broadcast();
    void cardsDb.load(CardsDb.localeOf(lang)).then(() => broadcast());
  });

  ipcMain.handle('set-setting', (_e, patch: Record<string, unknown>) => {
    const prevHotkey = settings.all.hotkeyToggleOverlay;
    settings.set(patch);
    if ('clickThroughLocked' in patch) {
      overlayIgnoring = !patch.clickThroughLocked; // 强制刷新
      applyOverlayIgnore(true);
    }
    if ('hotkeyToggleOverlay' in patch && patch.hotkeyToggleOverlay !== prevHotkey) {
      registerOverlayHotkey();
    }
    if ('minimizeToTray' in patch) syncTray();
    if ('autoLaunch' in patch) applyAutoLaunch();
    if ('clipboardWatch' in patch) syncClipboardWatch();
    if ('checkUpdates' in patch && patch.checkUpdates) scheduleUpdateCheck();
    if ('extraWindows' in patch) syncExtraWindows();
    if ('obsEnabled' in patch || 'obsUrl' in patch || 'obsPassword' in patch) syncObsClient();
    if (
      'twitchEnabled' in patch ||
      'twitchChannel' in patch ||
      'twitchOauth' in patch
    ) {
      syncTwitchBot();
    }
    if ('httpOverlayEnabled' in patch || 'httpOverlayPort' in patch) syncHttpOverlay();
    if ('cloudStatsEnabled' in patch) syncCloudStats();
    if ('memoryReaderEnabled' in patch) syncMemoryReader();
    broadcast();
  });

  ipcMain.handle('import-deck', (_e, text: string) => {
    const err = tracker.importDeck(String(text ?? ''));
    return { ok: !err, error: err };
  });

  ipcMain.handle('clear-deck', () => {
    tracker.clearManualDeck();
  });

  ipcMain.handle('import-opp-deck', (_e, text: string) => {
    const err = tracker.importOpponentDeck(String(text ?? ''));
    return { ok: !err, error: err };
  });

  ipcMain.handle('clear-opp-deck', () => {
    tracker.clearOpponentDeck();
  });

  ipcMain.handle('refresh-cards', async () => {
    // 后台同步刷新衍生卡关系（官网卡牌库 API；失败保留旧数据）
    void cardsDb
      .refreshRelated(path.join(app.getPath('userData'), 'cards', 'related-cards.json'))
      .then((ok) => {
        if (ok) broadcast();
      });
    await cardsDb.load(CardsDb.localeOf(settings.all.lang), true);
    // 重新加载本地 meta 表现（用户目录优先）
    metaStats.loadFromFiles([
      path.join(app.getPath('userData'), 'meta-stats.json'),
      path.join(app.getAppPath(), 'data', 'meta-stats.json'),
    ]);
    broadcast();
  });

  ipcMain.handle('get-matches', () => matches.list());

  /** 竞技场轮抽列表（倒序）+ 关联 GT_ARENA / GT_UNDERGROUND_ARENA 战绩 W/L */
  ipcMain.handle('get-arena-runs', () => {
    const runs = arenaStore.list();
    const arenaMatches = matches
      .list()
      .filter((m) => m.gameType === 'GT_ARENA' || m.gameType === 'GT_UNDERGROUND_ARENA');
    const out = runs.map((run, i) => {
      const nextStart = i + 1 < runs.length ? runs[i + 1].startTs : Number.POSITIVE_INFINITY;
      let wins = 0;
      let losses = 0;
      let useUnderground = false;
      for (const m of arenaMatches) {
        if (m.ts < run.startTs || m.ts >= nextStart) continue;
        if (m.result === 'WON') wins++;
        else if (m.result === 'LOST') losses++;
        if (m.gameType === 'GT_UNDERGROUND_ARENA') useUnderground = true;
      }
      const heroName = run.heroCardId
        ? cardsDb.get(run.heroCardId)?.name ?? run.heroCardId
        : undefined;
      // 进行中 run：优先地下竞技场统计，回落普通竞技场
      const cloudMap = !run.done
        ? useUnderground
          ? cloudArenaUgCards ?? cloudArenaCards
          : cloudArenaCards ?? cloudArenaUgCards
        : null;
      const withWr = (cardId: string, name: string, cost: number) => {
        const row: { cardId: string; name: string; cost: number; wr?: number } = {
          cardId,
          name,
          cost,
        };
        if (cloudMap) {
          const st = cloudMap.get(cardId);
          const wr = st?.drawnWr ?? st?.deckWr;
          if (wr != null && Number.isFinite(wr)) row.wr = wr;
        }
        return row;
      };
      // 有权威牌集快照（OnChoicesAndContents/重抽后）时优先展示；否则用选牌历史
      const picks = run.deck?.length
        ? run.deck.flatMap((d) => {
            const c = cardsDb.get(d.cardId);
            const row = withWr(d.cardId, c?.name ?? d.cardId, c?.cost ?? 0);
            return Array.from({ length: d.count }, () => row);
          })
        : run.picks.map((p) => {
            const c = cardsDb.get(p.cardId);
            return withWr(p.cardId, p.name || c?.name || p.cardId, c?.cost ?? 0);
          });
      picks.sort((a, b) => a.cost - b.cost || a.name.localeCompare(b.name));
      return { ...run, heroName, picks, wins, losses };
    });
    return out.reverse();
  });

  ipcMain.handle('set-match-note', (_e, payload: { ts: number; note: string }) => {
    return matches.setNote(Number(payload?.ts), String(payload?.note ?? ''));
  });

  ipcMain.handle('deck-lib-list', () => deckLib.list());

  /** 卡组分析：解码卡组码后计算曲线/类型/尘/符文；失败返回 null */
  ipcMain.handle('analyze-deck', (_e, code: string) => {
    try {
      const raw = String(code ?? '');
      const extracted = extractDeckstring(raw) ?? raw.trim();
      if (!extracted) return null;
      const def = decodeDeckstring(extracted);
      return analyzeDeck(def, cardsDb);
    } catch {
      return null;
    }
  });

  ipcMain.handle('deck-lib-save', (_e, payload: { name: string; code: string; tags?: string[]; notes?: string }) => {
    try {
      const code = extractDeckstring(String(payload?.code ?? ''));
      if (!code) return { ok: false, error: 'badcode' };
      const def = decodeDeckstring(code);
      const hero = def.heroes[0];
      const klass = hero != null ? cardsDb.getByDbf(hero)?.cardClass : undefined;
      deckLib.save({
        name: String(payload?.name ?? '').trim() || new Date().toLocaleString(),
        code,
        klass,
        tags: Array.isArray(payload?.tags) ? payload.tags.map(String) : [],
        notes: String(payload?.notes ?? ''),
      });
      return { ok: true, error: null };
    } catch (err) {
      return { ok: false, error: err instanceof Error ? err.message : 'error' };
    }
  });

  ipcMain.handle(
    'deck-lib-update',
    (_e, payload: { id: string; patch: { name?: string; tags?: string[]; notes?: string; code?: string; klass?: string } }) => {
      const id = String(payload?.id ?? '');
      const updated = deckLib.update(id, payload?.patch ?? {});
      return { ok: !!updated, error: updated ? null : 'notfound' };
    },
  );

  ipcMain.handle('deck-lib-delete', (_e, id: string) => {
    return { ok: deckLib.remove(String(id ?? '')), error: null };
  });

  ipcMain.handle('deck-lib-save-current', () => {
    try {
      const deck = tracker.deckVM();
      if (!deck?.code) return { ok: false, error: 'nodeck' };
      const code = extractDeckstring(deck.code) ?? deck.code;
      let klass = tracker.gameVM().myClass;
      if (!klass) {
        try {
          const hero = decodeDeckstring(code).heroes[0];
          klass = hero != null ? cardsDb.getByDbf(hero)?.cardClass : undefined;
        } catch {
          /* 解码失败时仍保存卡组，仅职业为空 */
        }
      }
      deckLib.save({
        name: deck.name?.trim() || new Date().toLocaleString(),
        code,
        klass,
      });
      return { ok: true, error: null };
    } catch (err) {
      return { ok: false, error: err instanceof Error ? err.message : 'error' };
    }
  });

  ipcMain.handle('overlay-set-ignore', (_e, ignore: boolean) => {
    applyOverlayIgnore(Boolean(ignore));
  });

  ipcMain.handle('open-logs-dir', () => {
    const dir = watcher.logsDir ?? resolveHsDir();
    if (dir) void shell.openPath(dir);
  });

  ipcMain.handle('get-card-details', async (_e, cardId: string, premium?: number) => {
    const lite = (c: { id: string; name: string; cost: number; type?: string; rarity?: string }) => ({
      cardId: c.id,
      name: c.name,
      cost: c.cost,
      type: c.type,
      rarity: c.rarity,
    });
    const card = cardsDb.get(String(cardId));
    const rel = cardsDb.relatedGroupsOf(String(cardId));
    // 金色卡：尝试取官网的金色卡图（带缓存，失败静默回退普通图）
    let goldImage: string | undefined;
    if (premium === 1 && card?.dbfId) {
      const imgs = await officialImages(card.dbfId, card.name, settings.all.lang);
      goldImage = imgs?.imageGold;
    }
    const dyn = tracker.dynamicRelated(String(cardId));
    return {
      card: card ? lite(card) : null,
      parents: rel.parents.map(lite),
      related: rel.tokens.map(lite),
      goldImage,
      dynamic: dyn ? { kind: dyn.kind, cards: dyn.cards.map(lite), unknownCount: dyn.unknownCount } : null,
    };
  });

  ipcMain.handle('toggle-secret', (_e, cardId: string) => {
    tracker.toggleSecret(String(cardId));
  });

  /** 战棋本地战斗模拟（悬浮层「重摆」重跑；pro 优先，失败回退 basic） */
  ipcMain.handle(
    'simulate-bg-battle',
    async (
      _e,
      payload: {
        mine: SimMinion[];
        opp: SimMinion[];
        myTier?: number;
        oppTier?: number;
        iterations?: number;
        myHero?: string;
        oppHero?: string;
      },
    ) => {
      const mine = Array.isArray(payload?.mine) ? payload.mine : [];
      const opp = Array.isArray(payload?.opp) ? payload.opp : [];
      const myTier = Math.max(1, payload?.myTier ?? 1);
      const oppTier = Math.max(1, payload?.oppTier ?? 1);
      const pct = (n: number, iters: number) => Math.round((n / iters) * 100);
      try {
        const pro = await simulateBattlePro(
          mine,
          opp,
          {
            myHero: payload?.myHero,
            oppHero: payload?.oppHero,
            myTier,
            oppTier,
          },
          payload?.iterations,
        );
        if (pro) {
          return {
            win: pct(pro.win, pro.iterations),
            tie: pct(pro.tie, pro.iterations),
            loss: pct(pro.loss, pro.iterations),
            engine: 'pro' as const,
          };
        }
      } catch (e) {
        console.warn('[simulate-bg-battle] pro failed', e);
      }
      const r = simulateBattle(mine, opp, myTier, oppTier, payload?.iterations);
      return {
        win: pct(r.win, r.iterations),
        tie: pct(r.tie, r.iterations),
        loss: pct(r.loss, r.iterations),
        engine: 'basic' as const,
      };
    },
  );

  ipcMain.handle('export-matches-csv', async () => {
    const opts = {
      defaultPath: 'hearthmate-matches.csv',
      filters: [{ name: 'CSV', extensions: ['csv'] }],
    };
    const res =
      mainWin && !mainWin.isDestroyed()
        ? await dialog.showSaveDialog(mainWin, opts)
        : await dialog.showSaveDialog(opts);
    if (res.canceled || !res.filePath) return { ok: false };
    fs.writeFileSync(res.filePath, matchesToCsv(matches.list()), 'utf8');
    return { ok: true, path: res.filePath };
  });

  ipcMain.handle('backup-data', async () => {
    const opts = { properties: ['openDirectory', 'createDirectory'] as const };
    const res =
      mainWin && !mainWin.isDestroyed()
        ? await dialog.showOpenDialog(mainWin, { ...opts, properties: [...opts.properties] })
        : await dialog.showOpenDialog({ properties: ['openDirectory', 'createDirectory'] });
    if (res.canceled || !res.filePaths[0]) return { ok: false, copied: [] as string[] };
    const destDir = res.filePaths[0];
    const userData = app.getPath('userData');
    const copied: string[] = [];
    for (const name of ['matches.json', 'decks.json', 'settings.json', 'arena.json']) {
      const src = path.join(userData, name);
      if (!fs.existsSync(src)) continue;
      fs.copyFileSync(src, path.join(destDir, name));
      copied.push(name);
    }
    return { ok: true, copied };
  });

  /** 保存战绩分享图：弹保存对话框写 PNG，并复制到剪贴板 */
  ipcMain.handle('save-share-image', async (_e, dataURL: string) => {
    try {
      const raw = String(dataURL ?? '');
      if (!raw.startsWith('data:image/')) return { ok: false, error: 'baddata' };
      const img = nativeImage.createFromDataURL(raw);
      if (img.isEmpty()) return { ok: false, error: 'baddata' };
      try {
        clipboard.writeImage(img);
      } catch (err) {
        console.warn('[share] clipboard', err);
      }
      const opts = {
        defaultPath: `hearthmate-share-${new Date().toISOString().slice(0, 10)}.png`,
        filters: [{ name: 'PNG', extensions: ['png'] }],
      };
      const res =
        mainWin && !mainWin.isDestroyed()
          ? await dialog.showSaveDialog(mainWin, opts)
          : await dialog.showSaveDialog(opts);
      if (res.canceled || !res.filePath) return { ok: false, error: 'cancel' };
      const buf = img.toPNG();
      fs.writeFileSync(res.filePath, buf);
      return { ok: true, path: res.filePath };
    } catch (err) {
      console.warn('[share] save', err);
      return { ok: false, error: 'error' };
    }
  });
}

app.whenReady().then(() => {
  const userData = app.getPath('userData');
  settings = new SettingsStore(path.join(userData, 'settings.json'), defaultSettings(app.getLocale()));
  i18n = new I18n(path.join(app.getAppPath(), 'locales'));
  try {
    i18n.load(settings.all.lang);
  } catch {
    i18n.load('en-US');
  }

  cardsDb = new CardsDb(path.join(userData, 'cards'));
  setBgSimProCacheDir(path.join(userData, 'cards'));
  setBgSimProEnabled(true);
  // 衍生卡关系数据：优先用户目录的最新数据，其次应用内置快照（来源：官网卡牌库 API）
  cardsDb.loadRelated([
    path.join(userData, 'cards', 'related-cards.json'),
    path.join(app.getAppPath(), 'data', 'related-cards.json'),
  ]);
  matches = new MatchStore(path.join(userData, 'matches.json'));
  deckLib = new DeckLibrary(path.join(userData, 'decks.json'));
  arenaStore = new ArenaStore(path.join(userData, 'arena.json'));
  arenaParser = new ArenaLogParser();
  arenaParser.onEvent = (ev) => {
    if (ev.type === 'begin') {
      arenaStore.beginRun();
    } else if (ev.type === 'redraftBegin') {
      // 重抽：随后的 OnChoicesAndContents 快照会整体替换牌集，此处无需动作
    } else if (ev.type === 'hero') {
      arenaStore.setHero(ev.heroCardId);
    } else if (ev.type === 'pick') {
      const name = ev.name || cardsDb.get(ev.cardId)?.name || ev.cardId;
      arenaStore.addPick(ev.cardId, name);
    } else if (ev.type === 'containsBegin') {
      arenaStore.beginContains();
    } else if (ev.type === 'contains') {
      arenaStore.addContains(ev.cardId);
    } else if (ev.type === 'mode') {
      if (ev.mode === 'IN_REWARDS' || ev.mode === 'NO_ACTIVE_DRAFT') arenaStore.markDone();
    }
    broadcast();
  };
  // 对手原型：优先用户目录，其次应用内置快照（社区可直接编辑）
  const archetypes = new ArchetypeDb();
  archetypes.loadFromFiles([
    path.join(userData, 'archetypes.json'),
    path.join(app.getAppPath(), 'data', 'archetypes.json'),
  ]);
  // 本地 meta 表现：用户目录优先，内置模板兜底（cards 为空则功能隐藏）
  metaStats = new MetaStatsDb();
  metaStats.loadFromFiles([
    path.join(userData, 'meta-stats.json'),
    path.join(app.getAppPath(), 'data', 'meta-stats.json'),
  ]);
  // Firestone 公开统计（默认关闭；缓存目录 cloud-cache）
  cloudStats = new CloudStatsService(path.join(userData, 'cloud-cache'), {
    enabled: !!settings.all.cloudStatsEnabled,
  });
  tracker = new Tracker(
    cardsDb,
    () => settings.all,
    new QualityStore(path.join(userData, 'quality.json')),
    archetypes,
  );
  tracker.onChange = broadcast;
  tracker.onMatch = (m) => {
    matches.append(m);
    rematchCache = null;
    broadcast();
  };
  cardsDb.onChange = () => {
    tracker.refreshNames();
    broadcast();
  };

  // 确保炉石日志开关打开（修改后需重启炉石生效）
  const localAppData = process.env.LOCALAPPDATA;
  if (localAppData) {
    try {
      logConfigChanged = ensureLogConfig(localAppData).changed;
    } catch {
      /* 权限等问题不阻塞启动 */
    }
  }

  watcher = new LogWatcher(() => resolveHsDir());
  watcher.on('session', () => {
    tracker.resetSession();
    arenaParser.reset();
    broadcast();
  });
  watcher.on('decks-lines', (lines: string[]) => tracker.feedDecks(lines));
  watcher.on('loading-lines', (lines: string[]) => tracker.feedLoading(lines));
  watcher.on('arena-lines', (lines: string[]) => {
    for (const line of lines) arenaParser.handleLine(line);
  });
  watcher.on('power-lines', (lines: string[], catchup: boolean) => tracker.feedPower(lines, catchup));
  watcher.on('status', () => broadcast());

  registerIpc();
  createMainWindow();
  createOverlayWindow();
  if (settings.all.extraWindows) syncExtraWindows();
  watcher.start();

  registerOverlayHotkey();
  syncTray();
  applyAutoLaunch();
  syncClipboardWatch();
  scheduleUpdateCheck();
  syncObsClient();
  syncTwitchBot();
  syncHttpOverlay();
  syncCloudStats();
  syncMemoryReader();

  setInterval(checkHsProcess, 8000);
  checkHsProcess();

  const locale = CardsDb.localeOf(settings.all.lang);
  if (!SMOKE || cardsDb.hasCache(locale)) {
    void cardsDb.load(locale).then(() => broadcast());
  }

  if (SMOKE) {
    for (const w of [mainWin, overlayWin]) {
      // eslint-disable-next-line @typescript-eslint/no-explicit-any
      (w?.webContents as any)?.on('console-message', (...args: unknown[]) => {
        const d = args[1] as { level?: unknown; message?: unknown } | unknown;
        if (d && typeof d === 'object' && 'message' in (d as object)) {
          const dd = d as { level?: unknown; message?: unknown };
          console.log(`[renderer:${String(dd.level)}] ${String(dd.message)}`);
        } else {
          console.log('[renderer]', args.slice(1, 3).map(String).join(' '));
        }
      });
    }
    setTimeout(() => {
      console.log('SMOKE_OK');
      app.exit(0);
    }, 4500);
  }
});

app.on('before-quit', () => {
  isQuitting = true;
  try {
    globalShortcut.unregisterAll();
  } catch {
    /* ignore */
  }
  if (clipboardTimer) {
    clearInterval(clipboardTimer);
    clipboardTimer = null;
  }
  if (obsStopTimer) {
    clearTimeout(obsStopTimer);
    obsStopTimer = null;
  }
  try {
    obsClient?.disconnect();
  } catch {
    /* ignore */
  }
  try {
    twitchBot?.stop();
  } catch {
    /* ignore */
  }
  try {
    httpOverlay?.stop();
  } catch {
    /* ignore */
  }
  stopCloudStats();
  try {
    memoryReader?.stop();
  } catch {
    /* ignore */
  }
  destroyExtraWindows();
  destroyTray();
});

app.on('window-all-closed', () => {
  // 托盘驻留时不因窗口关闭而退出
  if (tray && !isQuitting) return;
  app.quit();
});
