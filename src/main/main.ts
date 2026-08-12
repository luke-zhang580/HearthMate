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
import { ArchetypeDb } from './archetypes';
import { CardsDb } from './cards';
import { DeckLibrary } from './deckLibrary';
import { decodeDeckstring, extractDeckstring } from './deckstring';
import { ensureLogConfig } from './hs/logConfig';
import { LogWatcher } from './hs/logWatcher';
import { I18n } from './i18n';
import { officialImages } from './officialCards';
import { QualityStore } from './quality';
import { defaultSettings, SettingsStore } from './settings';
import { MatchStore, matchesToCsv } from './stats';
import { Tracker } from './tracker';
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
let settings: SettingsStore;
let i18n: I18n;
let cardsDb: CardsDb;
let tracker: Tracker;
let matches: MatchStore;
let deckLib: DeckLibrary;
let watcher: LogWatcher;
let hsProcessRunning = false;
let logConfigChanged = false;
let overlayIgnoring = true;
/** 真正退出中（避免托盘 hide 与 quit 互相死循环） */
let isQuitting = false;
let tray: Tray | null = null;
/** 上一帧 myTurn，用于回合闪烁检测 */
let lastMyTurn = false;
let updateAvailable: string | undefined;
let clipboardTimer: ReturnType<typeof setInterval> | null = null;
let lastClipboardText = '';
let lastClipboardDeck = '';
let updateCheckScheduled = false;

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
  };
}

let broadcastTimer: ReturnType<typeof setTimeout> | null = null;
function broadcast(): void {
  if (broadcastTimer) return;
  broadcastTimer = setTimeout(() => {
    broadcastTimer = null;
    const state = buildState();
    for (const w of [mainWin, overlayWin]) {
      if (w && !w.isDestroyed()) w.webContents.send('state', state);
    }
    updateOverlayVisibility();
  }, 80);
}

function overlayShouldShow(): boolean {
  const s = settings.all;
  if (!s.overlayEnabled) return false;
  if (s.overlayPreview) return true;
  const game = tracker.gameVM();
  return game.inGame || tracker.scene === 'GAMEPLAY';
}

function updateOverlayVisibility(): void {
  if (!overlayWin || overlayWin.isDestroyed()) return;
  const show = overlayShouldShow();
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
  mainWin.on('closed', () => {
    mainWin = null;
    if (overlayWin && !overlayWin.isDestroyed()) overlayWin.destroy();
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
    broadcast();
    void cardsDb.load(CardsDb.localeOf(lang)).then(() => broadcast());
  });

  ipcMain.handle('set-setting', (_e, patch: Record<string, unknown>) => {
    settings.set(patch);
    if ('clickThroughLocked' in patch) {
      overlayIgnoring = !patch.clickThroughLocked; // 强制刷新
      applyOverlayIgnore(true);
    }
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
    broadcast();
  });

  ipcMain.handle('get-matches', () => matches.list());

  ipcMain.handle('set-match-note', (_e, payload: { ts: number; note: string }) => {
    return matches.setNote(Number(payload?.ts), String(payload?.note ?? ''));
  });

  ipcMain.handle('deck-lib-list', () => deckLib.list());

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
    return {
      card: card ? lite(card) : null,
      parents: rel.parents.map(lite),
      related: rel.tokens.map(lite),
      goldImage,
    };
  });

  ipcMain.handle('toggle-secret', (_e, cardId: string) => {
    tracker.toggleSecret(String(cardId));
  });

  ipcMain.handle('export-matches-csv', async () => {
    const res = await dialog.showSaveDialog(mainWin ?? undefined!, {
      defaultPath: 'hearthmate-matches.csv',
      filters: [{ name: 'CSV', extensions: ['csv'] }],
    });
    if (res.canceled || !res.filePath) return { ok: false };
    fs.writeFileSync(res.filePath, matchesToCsv(matches.list()), 'utf8');
    return { ok: true, path: res.filePath };
  });

  ipcMain.handle('backup-data', async () => {
    const res = await dialog.showOpenDialog(mainWin ?? undefined!, {
      properties: ['openDirectory', 'createDirectory'],
    });
    if (res.canceled || !res.filePaths[0]) return { ok: false, copied: [] as string[] };
    const destDir = res.filePaths[0];
    const userData = app.getPath('userData');
    const copied: string[] = [];
    for (const name of ['matches.json', 'decks.json', 'settings.json']) {
      const src = path.join(userData, name);
      if (!fs.existsSync(src)) continue;
      fs.copyFileSync(src, path.join(destDir, name));
      copied.push(name);
    }
    return { ok: true, copied };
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
  // 衍生卡关系数据：优先用户目录的最新数据，其次应用内置快照（来源：官网卡牌库 API）
  cardsDb.loadRelated([
    path.join(userData, 'cards', 'related-cards.json'),
    path.join(app.getAppPath(), 'data', 'related-cards.json'),
  ]);
  matches = new MatchStore(path.join(userData, 'matches.json'));
  deckLib = new DeckLibrary(path.join(userData, 'decks.json'));
  // 对手原型：优先用户目录，其次应用内置快照（社区可直接编辑）
  const archetypes = new ArchetypeDb();
  archetypes.loadFromFiles([
    path.join(userData, 'archetypes.json'),
    path.join(app.getAppPath(), 'data', 'archetypes.json'),
  ]);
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
    broadcast();
  });
  watcher.on('decks-lines', (lines: string[]) => tracker.feedDecks(lines));
  watcher.on('loading-lines', (lines: string[]) => tracker.feedLoading(lines));
  watcher.on('power-lines', (lines: string[], catchup: boolean) => tracker.feedPower(lines, catchup));
  watcher.on('status', () => broadcast());

  registerIpc();
  createMainWindow();
  createOverlayWindow();
  watcher.start();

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

app.on('window-all-closed', () => {
  app.quit();
});
