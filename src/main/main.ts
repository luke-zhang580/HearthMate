import {
  app,
  BrowserWindow,
  globalShortcut,
  Menu,
  screen,
  session,
  type WebContents,
} from 'electron';
import { execFile, spawn } from 'node:child_process';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import {
  ArenaStore,
  arenaModeFromGameType,
  arenaModeKnown,
  arenaModeShouldApplyOnMatch,
  arenaPickDisplayName,
} from './arenaStore';
import { ArchetypeDb } from './archetypes';
import { CardsDb, cardsLoadOnReady } from './cards';
import { DeckLibrary } from './deckLibrary';
import { matchesShareDeckList } from './deckstring';
import {
  ArenaLogParser,
  ARENA_CONTAINS_SETTLE_MS,
  arenaDraftModeEndsRun,
  arenaEventIs,
  arenaShouldFlushContainsOnEvent,
} from './hs/arenaLog';
import {
  ensureLogConfig,
  clipLogConfigError,
  logConfigHasLocalAppData,
  logConfigShouldEnsure,
  LOG_CONFIG_NO_LOCALAPPDATA,
} from './hs/logConfig';
import { LogWatcher } from './hs/logWatcher';
import { I18n } from './i18n';
import { MetaStatsDb, metaStatsOrNull, metaStatsSampleFlag } from './metaStats';
import {
  CloudStatsService,
  CONSTRUCTED_FORMAT,
  mergeBgHeroCloudStats,
  withMergedBgHeroCloud,
  cloudArchetypesRecord,
  cloudConstructedView,
  cloudStateShouldAttach,
  cloudConstructedSliceShouldAttach,
  cloudSliceFromSettings,
  loadCloudEndpointsConfig,
  cloudEndpointsFromFirestonePack,
  mergeCloudEndpoints,
  firestonePatchesUrl,
  DEFAULT_CLOUD_ENDPOINTS,
  CLOUD_ENDPOINTS_FILE,
  cloudMapIfNonEmpty,
  cloudMapSize,
  cloudStatsShouldEnable,
  arenaClassLadderOf,
} from './cloudStats';
import { QualityStore } from './quality';
import { defaultSettings, SettingsStore } from './settings';
import { redactSettings } from './settingsSchema';
import { httpOverlayListenReady } from './httpOverlay';
import { memoryReaderStateOrDetached, rankForFormat, resolveSidecarManifest } from './memoryReader';
import {
  pickArenaStatBundle,
  arenaHeroCardClass,
  arenaStatsAsMeta,
  mergeArenaMetaInto,
} from './arenaPickScore';
import { lookupOppMmr } from './bgLeaderboard';
import {
  applyOverlayDisplayForPoint,
  createMainWindow,
  createOverlayWindow,
  destroyExtraWindows,
  extraDeckWindowReady,
  hsWindowCenter,
  initMainWindows,
  liveAppWindows,
  mainWin,
  overlayWin,
  syncExtraWindows,
  syncOverlayToHearthstoneDisplay,
  updateOverlayVisibility,
} from './mainWindows';
import { registerIpcSenderRole } from './mainIpc';
import { registerAppIpc } from './mainIpcHandlers';
import {
  initMainCloud,
  refreshBgLeaderboard,
  stopCloudStats,
  scheduleConstructedDeckRefresh,
  syncCloudStats,
  arenaStatMaps,
  buildArenaOffer,
  ensureArenaClassStats,
} from './mainCloud';
import {
  initMainIntegrations,
  maybeObsRecord,
  syncObsClient,
  syncTwitchBot,
  encryptSecretForDisk,
  decryptSecretFromDisk,
  syncHttpOverlay,
  syncMemoryReader,
  rememberPendingSidecarEnrichment,
} from './mainIntegrations';
import {
  initMainShell,
  registerOverlayHotkey,
  createTray,
  destroyTray,
  syncTray,
  applyAutoLaunch,
  pollClipboard,
  syncClipboardWatch,
  scheduleUpdateCheck,
} from './mainShell';
import {
  OBS_SETTLE_QUIT_MS,
  obsClientConnected,
  obsForeignRecordingFlag,
  obsHoldQuitShouldBlock,
} from './obs';
import {
  firestonePackJsonPaths,
  relatedCardsJsonPaths,
  userDataFile,
  userThenBundledJson,
  writeJsonAtomic,
} from './fsSafe';
import {
  compareFirestoneVersion,
  extractFirestonePackFromInstall,
  findLocalFirestone,
} from './firestoneExtract';
import { loadFirestonePack } from './firestonePack';
import {
  ARENA_REPAIR_FLAG,
  repairArenaStoreFromLogs,
  shouldRepairArenaFromLogs,
} from './arenaRepair';
import { MatchStore, matchRecordKey, shouldEnqueueSidecarEnrichment } from './stats';
import { formatMaskOpponentN, maskOpponentNames, streamerShouldMaskState } from './streamerMode';
import {
  pickHsInstallDir,
  hsInstallCandidates,
  hsPathIfKnown,
  resolveHsLogsDir,
  hsProcessAllowsAction,
  hsProcessCheckAllowed,
  hsProcessErrorShouldAnnounce,
  hsProcessExecFailed,
  hsProcessJustExited,
  hsProcessListedInTasklist,
  hsProcessStateShouldBroadcast,
  overlayShouldFollowHsProcess,
  stdoutOrEmpty,
  HS_PROCESS_CHECK_MS,
  HS_TASKLIST_TIMEOUT_MS,
  tasklistExePath,
} from './hsPath';
import { powerCatchupFinal, shouldPersistMatch, Tracker } from './tracker';
import { twitchBotConnected } from './twitchBot';
import { setBgSimProCacheDir, setBgSimProEnabled, shutdownBgSimPro } from './bgSimPro';
import {
  rematchHistoryFrom,
  rematchCacheHit,
  withOptionalHistory,
  oppHasName,
  matchWlOf,
} from './matchRecord';
import { sessionRecapFrom } from './sessionRecap';
import {
  instancePresent,
  gameIsMyTurn,
  settingEnabled,
  rendererClipboardWriteAllowed,
  webContentsUrlOrEmpty,
  shouldFlashTurn,
  extraWindowsShouldOpen,
  stateContentKey,
  lastSentStateMissing,
  runningPackagedBuild,
  hasActiveTimer,
  timerShouldUnref,
  broadcastAlreadyScheduled,
  shutdownAlreadyDone,
  processIsQuitting,
  mainWindowNeedsRestore,
  stateContentKeyReady,
  whenEnabled,
  shouldStayAliveForTray,
  windowIsOpen,
  windowContentsSendable,
  BROADCAST_DEBOUNCE_MS,
  stateContentUnchanged,
  skipUnchangedStatePush,
  generationStillCurrent,
} from './overlayPolicy';
import {
  parseSmokeResultFile,
  smokeCleanupScript,
  smokeConsoleMessagePayload,
  smokeExitLogLine,
  smokeFailLoadIsMainFrame,
  smokeFinishShouldSkip,
  smokePackagedSidecarMissing,
  smokePendingCleared,
  smokeProcessExitCode,
  smokeResultFileBody,
  smokeResultFilePresent,
  smokeSingleInstanceExitCode,
  smokeUserDataParent,
  appRuntimeShouldStart,
  smokeShouldNoteRenderer,
  smokeCleanupHasTarget,
  singleInstanceLockAcquired,
  smokeTimeoutPendingCount,
  smokeRendererNeedsPending,
  SMOKE_RENDERER_TIMEOUT_MS,
} from './smokeArgs';
import { readPackageVersion, updateSourceConfigured } from './version';
import { hsWindowCenterKnown } from './windowBounds';
import type { AppSettings, AppState, DeckVM, OppVM } from './types';
import { createAppContext } from './mainContext';

const SMOKE = process.argv.includes('--smoke');
const smokeResultFile = parseSmokeResultFile(process.argv);

/** 主进程运行时状态：bootstrap 起存在；stores 在 onAppReady 写入。 */
const appCtx = createAppContext();

function scheduleSmokeUserDataCleanup(target: string): void {
  if (!smokeCleanupHasTarget(target)) return;
  const parentPid = process.pid;
  try {
    const child = spawn(process.execPath, ['-e', smokeCleanupScript(), String(parentPid), target], {
      detached: true,
      stdio: 'ignore',
      windowsHide: true,
      env: { ...process.env, ELECTRON_RUN_AS_NODE: '1' },
    });
    child.unref();
  } catch {
    // process exit 钩子仍会作一次同步兜底。
  }
}

if (smokeShouldNoteRenderer(SMOKE)) {
  // 环境变量仅指定父目录；永不递归删除调用方给出的路径。
  const parent = smokeUserDataParent(process.env.HEARTHMATE_SMOKE_USER_DATA, os.tmpdir());
  fs.mkdirSync(parent, { recursive: true });
  appCtx.smokeUserDataDir = fs.mkdtempSync(path.join(parent, 'hearthmate-smoke-'));
  app.setPath('userData', appCtx.smokeUserDataDir);
  // 独立 Node 子进程等待本进程完全退出后重试删除，避开 Chromium 的延迟文件锁。
  scheduleSmokeUserDataCleanup(appCtx.smokeUserDataDir);
  process.once('exit', () => {
    try {
      fs.rmSync(appCtx.smokeUserDataDir, { recursive: true, force: true });
    } catch {
      /* 退出清理失败不覆盖 smoke 结果 */
    }
  });
}

/** 更新检查源（GitHub releases/latest）；置空则跳过更新检查（设置页开关呈禁用态）。
 * 2026-09-03 裁决：仓库私有（匿名 API 404）、放弃发版流程 → 按 D3「收费即弃用」清空。
 * 若将来仓库公开并有 release，填回 'owner/repo' 即可整链生效（404 已按无发行版静默）。 */
const UPDATE_REPO = '';

/** 更新检查响应上限：releases/latest 正常几 KB，2MB 已含超长 release notes 余量（P3-27） */
const UPDATE_CHECK_MAX_BYTES = 2 * 1024 * 1024;

function finishSmoke(ok: boolean, detail?: string): void {
  if (smokeFinishShouldSkip(SMOKE, appCtx.smokeFinished)) return;
  appCtx.smokeFinished = true;
  if (hasActiveTimer(appCtx.smokeExitTimer)) clearTimeout(appCtx.smokeExitTimer);
  appCtx.smokeExitTimer = null;
  let finalOk = ok;
  const message = smokeResultFileBody(ok, detail);
  if (smokeResultFilePresent(smokeResultFile)) {
    try {
      fs.writeFileSync(smokeResultFile, message, 'utf8');
    } catch {
      finalOk = false;
    }
  }
  console.log(smokeExitLogLine(finalOk, ok, detail));
  shutdown();
  app.exit(smokeProcessExitCode(finalOk));
}

function noteSmokeRendererReady(contents: WebContents): void {
  appCtx.smokeReadyContents.add(contents);
  appCtx.smokePendingContents?.delete(contents);
  if (smokePendingCleared(appCtx.smokePendingContents)) {
    if (runningPackagedBuild(app.isPackaged)) {
      const sidecar = resolveSidecarManifest(path.join(process.resourcesPath, 'sidecar'));
      if (smokePackagedSidecarMissing(app.isPackaged, sidecar)) {
        finishSmoke(false, 'sidecar-manifest');
        return;
      }
    }
    finishSmoke(true);
  }
}

function resolveHsDir(): string {
  const settingsPath = appCtx.settings.all.hsPath;
  const now = Date.now();
  if (
    hsDirCache &&
    hsDirCache.settingsPath === settingsPath &&
    now - hsDirCache.at < HS_DIR_CACHE_MS
  ) {
    return hsDirCache.dir;
  }
  const dir = pickHsInstallDir(hsInstallCandidates(settingsPath), (p) => fs.existsSync(p));
  hsDirCache = { settingsPath, dir, at: now };
  return dir;
}

function rematchHistory(oppName: string): { wins: number; losses: number } | undefined {
  if (rematchCacheHit(appCtx.rematchCache, oppName)) return appCtx.rematchCache.history;
  // matches.list() 仅含已结束对局，天然排除进行中对局
  const history = rematchHistoryFrom(appCtx.matches.list(), oppName);
  appCtx.rematchCache = { name: oppName, history };
  return history;
}

function bundledDataFiles(fileName: string): string[] {
  return userThenBundledJson(app.getPath('userData'), app.getAppPath(), fileName);
}

function buildOppState(): OppVM {
  const opp = appCtx.tracker.oppVM();
  if (!oppHasName(opp.name)) return opp;
  const history = rematchHistory(opp.name);
  return withOptionalHistory(opp, history);
}

/**
 * 下发到渲染进程的脱敏设置副本：obsPassword / twitchOauth 一律以
 * SECRET_PLACEHOLDER（'••••••'）占位（为空则空串），真实密钥仅主进程持有。
 */
function redactedSettings(): AppSettings {
  return redactSettings(appCtx.settings.all);
}

/** 主播模式脱敏文案（i18n 解析后交给纯函数；{n} 为序号占位） */
function streamerMaskLabels(): {
  opponent: string;
  opponentN: (n: number) => string;
  myName?: string;
} {
  const opponent = appCtx.i18n.t('mask.opponent', '对手');
  const tpl = appCtx.i18n.t('mask.opponentN', '对手 {n}');
  return {
    opponent,
    opponentN: (n: number) => formatMaskOpponentN(tpl, n),
    myName: appCtx.tracker?.localPlayerName,
  };
}

const HS_DIR_CACHE_MS = 5000;
let cachedAppVersion: string | undefined;
let hsDirCache: { settingsPath: string; dir: string; at: number } | null = null;
let deckRecordMemo: {
  key: string;
  record: { w: number; l: number; rate: number } | undefined;
} | null = null;

function withDeckRecord(deck: DeckVM | null): DeckVM | null {
  if (!deck?.code) return deck;
  const key = `${deck.code}\0${appCtx.matchesRevision}`;
  if (deckRecordMemo?.key === key) {
    return deckRecordMemo.record ? { ...deck, record: deckRecordMemo.record } : deck;
  }
  const recs = appCtx.matches.list().filter((m) => matchesShareDeckList(m.deckCode, deck.code));
  const wl = matchWlOf(recs);
  const record = wl.total ? { w: wl.w, l: wl.l, rate: wl.rate } : undefined;
  deckRecordMemo = { key, record };
  return record ? { ...deck, record } : deck;
}

function buildState(): AppState {
  const deck = withDeckRecord(appCtx.tracker.deckVM());
  let bg = appCtx.tracker.bgVM();
  // 注入 Firestone 战棋英雄场均/前四（仅展示用，不影响本地模拟）
  if (instancePresent(bg)) {
    bg = withMergedBgHeroCloud(bg, mergeBgHeroCloudStats(bg.heroes, appCtx.cloudBgHeroes));
    const memShop = appCtx.memoryReader?.current?.bgShop;
    if (memShop?.length) {
      bg = {
        ...bg,
        shop: memShop.map((id) => {
          const card = appCtx.cardsDb.getByAlias(id);
          return { cardId: id, name: card?.name ?? id, cost: card?.cost ?? 0 };
        }),
      };
    }
    const memRaces = appCtx.memoryReader?.current?.bgRaces;
    if (memRaces?.length && !bg.availableRaces?.length) {
      bg = { ...bg, availableRaces: memRaces };
    }
    if (appCtx.bgLeaderboardRows.length) {
      const names = bg.heroes.filter((h) => !h.isMine).map((h) => h.playerName);
      const mmr = lookupOppMmr(appCtx.bgLeaderboardRows, names);
      if (mmr.length) bg = { ...bg, oppMmr: mmr };
    }
  }
  // 云端原型胜率 → AppState.cloud（供悬浮层 #opp-sub title）
  let cloud: AppState['cloud'] = null;
  // 数据源降级徽标（P2-20c）：云开启且任一端点降级时必须可见——
  // 即使全部端点无数据（cloud 本会是 null），也要挂出 degraded 供 UI 提示
  const cloudIsDegraded =
    appCtx.settings.all.cloudStatsEnabled && !!appCtx.cloudStats?.cloudDegraded();
  if (
    cloudStateShouldAttach(
      appCtx.settings.all.cloudStatsEnabled,
      cloudMapSize(appCtx.cloudArchetypes),
      appCtx.cloudConstructedLoaded,
    )
  ) {
    cloud = {};
    const archetypesMap = cloudMapIfNonEmpty(appCtx.cloudArchetypes);
    if (instancePresent(archetypesMap)) {
      cloud.archetypes = cloudArchetypesRecord(archetypesMap);
    }
    if (cloudConstructedSliceShouldAttach(appCtx.cloudConstructedLoaded)) {
      cloud.constructed = cloudConstructedView({
        format: CONSTRUCTED_FORMAT,
        rank: appCtx.settings.all.constructedRank,
        time: appCtx.settings.all.constructedTime,
        updatedAt: appCtx.cloudStatsUpdatedAt,
        fetchedAt: appCtx.cloudStatsFetchedAt,
        selection: appCtx.cloudConstructedSelection,
      });
    }
  }
  if (appCtx.settings.all.cloudStatsEnabled) {
    const ugLadder = arenaClassLadderOf(appCtx.cloudArenaClassOverviewUg);
    const nrmLadder = arenaClassLadderOf(appCtx.cloudArenaClassOverviewNormal);
    if (ugLadder.length || nrmLadder.length) {
      (cloud ??= {}).arenaClasses = {
        ...(ugLadder.length ? { underground: ugLadder } : {}),
        ...(nrmLadder.length ? { normal: nrmLadder } : {}),
      };
    }
  }
  if (cloudIsDegraded) {
    (cloud ??= {}).degraded = true;
  }
  const state: AppState = {
    seq: ++appCtx.stateSeq,
    arenaRevision: appCtx.arenaRevision,
    matchesRevision: appCtx.matchesRevision,
    lang: appCtx.settings.all.lang,
    i18n: appCtx.i18n.all,
    settings: redactedSettings(),
    hs: {
      appVersion: readAppVersion(),
      hsPath: hsPathIfKnown(resolveHsDir()),
      logsDir: appCtx.watcher?.logsDir,
      scene: appCtx.tracker?.scene,
      processRunning: appCtx.hsProcessRunning,
      processDetectionError: appCtx.hsProcessDetectionError,
      logConfigChanged: appCtx.logConfigChanged,
      logConfigError: appCtx.logConfigError,
      updateAvailable: appCtx.updateAvailable,
      updateCheckError: appCtx.updateCheckError,
      hotkeyRegisterError: appCtx.hotkeyRegisterError,
      autoLaunchError: appCtx.autoLaunchError,
      updateSourceConfigured: updateSourceConfigured(UPDATE_REPO),
      obsConnected: whenEnabled(
        appCtx.settings.all.obsEnabled,
        obsClientConnected(appCtx.obsClient?.isConnected),
      ),
      // OBS 认证熔断（错密码/缺密码）：已停重连，状态页据此提示用户检查密码
      obsAuthError: whenEnabled(appCtx.settings.all.obsEnabled, appCtx.obsClient?.authErrorI18nKey),
      // 他人已在 OBS 录像（本端不认领不打断，P3-28）：仅提示位，未启用 OBS 时缺省
      obsForeignRecording: whenEnabled(
        appCtx.settings.all.obsEnabled,
        obsForeignRecordingFlag(appCtx.obsClient?.isForeignRecording),
      ),
      extraDeckWindowReady: extraDeckWindowReady(),
      twitchConnected: whenEnabled(
        appCtx.settings.all.twitchEnabled,
        twitchBotConnected(appCtx.twitchBot?.connected),
      ),
      // 带 token 的地址不再广播（悬浮层窗口/截图无需知道）；就绪态供状态页展示，
      // 主窗口用 get-http-overlay-url 按需取完整 URL
      httpOverlayReady: whenEnabled(
        appCtx.settings.all.httpOverlayEnabled,
        httpOverlayListenReady(appCtx.httpOverlayFailed, appCtx.httpOverlay?.url),
      ),
      cloudStatsUpdatedAt: appCtx.cloudStatsUpdatedAt,
      cloudStatsFetchedAt: appCtx.cloudStatsFetchedAt,
      memReader: whenEnabled(
        appCtx.settings.all.memoryReaderEnabled,
        memoryReaderStateOrDetached(appCtx.memoryReader?.current),
      ),
      arenaOffer: buildArenaOffer(),
      arenaDraftMode: appCtx.arenaStore?.draftMode(),
      arenaSeason: appCtx.arenaSeasonCache,
    },
    cardsDb: {
      status: appCtx.cardsDb.status,
      locale: appCtx.cardsDb.locale,
      count: appCtx.cardsDb.count,
      error: appCtx.cardsDb.error,
      relatedError: appCtx.cardsDb.lastRelatedError,
      ...(appCtx.cardsDb.firestoneVersion
        ? {
            firestone: {
              version: appCtx.cardsDb.firestoneVersion,
              related: appCtx.cardsDb.firestoneRelatedCount,
            },
          }
        : {}),
    },
    deck,
    opp: buildOppState(),
    game: appCtx.tracker.gameVM(),
    secrets: appCtx.tracker.secretVM(),
    grave: appCtx.tracker.graveVM(),
    board: appCtx.tracker.boardVM(),
    counters: appCtx.tracker.countersVM(),
    effects: appCtx.tracker.effectsVM(),
    gameChangers: appCtx.tracker.gameChangersVM(),
    discover: (() => {
      const d = appCtx.tracker.discoverVM();
      if (!d) return null;
      return { ...d, cards: appCtx.metaStats.attachDiscoverWr(d.cards) };
    })(),
    session: appCtx.settings.all.showSession ? sessionRecapFrom(appCtx.matches.list()) : null,
    bg,
    bgPool: appCtx.tracker.bgPoolVM(),
    metaStats: (() => {
      const base = metaStatsOrNull(appCtx.metaStats.isEmpty(), appCtx.metaStats.toMap());
      const gt = appCtx.tracker.gameVM().gameType;
      const mode = arenaModeFromGameType(gt);
      if (!mode) return base;
      return mergeArenaMetaInto(
        base,
        arenaStatsAsMeta(
          pickArenaStatBundle({
            runMode: mode,
            heroClass: appCtx.tracker.gameVM().myClass,
            maps: arenaStatMaps(),
          }).map,
        ),
      );
    })(),
    metaStatsSources: metaStatsOrNull(appCtx.metaStats.isEmpty(), appCtx.metaStats.toSourceMap()),
    metaStatsSample: metaStatsSampleFlag(appCtx.metaStats.isEmpty(), appCtx.metaStats.isSample()),
    cloud,
  };
  // 主播模式：出口脱敏对手名（仅替换下发副本，底层 tracker/存储不动）
  return streamerShouldMaskState(appCtx.settings.all.streamerMode)
    ? maskOpponentNames(state, streamerMaskLabels())
    : state;
}

function liveWindows(): BrowserWindow[] {
  return liveAppWindows();
}

function sendStateToWindow(win: BrowserWindow, state: AppState): void {
  if (!windowContentsSendable(win)) return;
  try {
    win.webContents.send('state', state);
    appCtx.statePushedTo.add(win.webContents);
  } catch (err) {
    console.warn('[broadcast] send', err);
  }
}

/** 新窗口 / 刷新后立即补发当前快照（不依赖后续 broadcast） */
function pushStateToWindow(win: BrowserWindow | null): void {
  if (!windowIsOpen(win)) return;
  const state = appCtx.lastSentState ?? buildState();
  if (lastSentStateMissing(appCtx.lastSentState)) {
    appCtx.lastSentState = state;
    try {
      // 与 flushState 同口径：剥离单调 seq 后比对（否则内容去重永远失效）
      appCtx.lastSentJson = stateContentKey(state);
    } catch {
      /* stringify 失败则下次 broadcast 全量推 */
    }
  }
  sendStateToWindow(win, state);
}

function attachRendererSync(win: BrowserWindow): void {
  win.webContents.on('did-finish-load', () => {
    if (!windowIsOpen(win)) return;
    pushStateToWindow(win);
    updateOverlayVisibility();
  });
}

function flushState(state: AppState): void {
  // 云侧刷新调度从 buildState 挪出（REVIEW S1：build 不再有网络副作用）。
  // 挂在每次状态下发上（含内容未变的去抖帧），触发节奏与旧行为一致。
  try {
    scheduleConstructedDeckRefresh(state.deck);
    if (instancePresent(state.bg)) void refreshBgLeaderboard();
  } catch (err) {
    console.warn('[flushState] refresh scheduling', err);
  }
  let json: string | undefined;
  try {
    // 比对内容时剥离单调 seq（seq 每次 build 必变，带上它去重就永远失效）；
    // 实际发送仍用带真实 seq 的 state，供 preload 端做乱序丢弃
    json = stateContentKey(state);
  } catch {
    json = undefined;
  }
  const unchanged = stateContentUnchanged(json, appCtx.lastSentJson);
  appCtx.lastSentState = state;
  if (stateContentKeyReady(json)) appCtx.lastSentJson = json;

  for (const w of liveWindows()) {
    if (skipUnchangedStatePush(unchanged, appCtx.statePushedTo.has(w.webContents))) continue;
    sendStateToWindow(w, state);
  }
}

function broadcast(): void {
  if (broadcastAlreadyScheduled(appCtx.broadcastTimer)) return;
  appCtx.broadcastTimer = setTimeout(() => {
    appCtx.broadcastTimer = null;
    try {
      maybeFlashTurn();
      maybeObsRecord();
      flushState(buildState());
      updateOverlayVisibility();
    } catch (err) {
      console.warn('[broadcast]', err);
    }
  }, BROADCAST_DEBOUNCE_MS);
}

/** inGame 且 myTurn 从 false→true 时任务栏闪烁 */
function maybeFlashTurn(): void {
  const game = appCtx.tracker?.gameVM();
  const myTurn = gameIsMyTurn(game);
  if (
    shouldFlashTurn(settingEnabled(appCtx.settings?.all.notifyTurnFlash), myTurn, appCtx.lastMyTurn)
  ) {
    if (windowIsOpen(mainWin)) mainWin.flashFrame(true);
  }
  appCtx.lastMyTurn = myTurn;
}

function readAppVersion(): string {
  if (cachedAppVersion !== undefined) return cachedAppVersion;
  try {
    cachedAppVersion = readPackageVersion(
      fs.readFileSync(path.join(app.getAppPath(), 'package.json'), 'utf8'),
    );
    return cachedAppVersion;
  } catch {
    return '0.0.0';
  }
}

function checkHsProcess(): void {
  if (!hsProcessCheckAllowed(process.platform, appCtx.isQuitting, appCtx.hsProcessCheckInFlight))
    return;
  appCtx.hsProcessCheckInFlight = true;
  try {
    const tasklist = tasklistExePath(process.env.SystemRoot);
    execFile(
      tasklist,
      ['/FI', 'IMAGENAME eq Hearthstone.exe', '/NH'],
      { windowsHide: true, timeout: HS_TASKLIST_TIMEOUT_MS },
      (error, stdout) => {
        appCtx.hsProcessCheckInFlight = false;
        if (processIsQuitting(appCtx.isQuitting)) return;
        try {
          if (hsProcessExecFailed(error)) {
            console.warn('[hs] tasklist failed; retaining last known process state', error.message);
            if (hsProcessErrorShouldAnnounce(appCtx.hsProcessDetectionError)) {
              appCtx.hsProcessDetectionError = true;
              broadcast();
            }
            return;
          }
          const hadDetectionError = appCtx.hsProcessDetectionError;
          appCtx.hsProcessDetectionError = false;
          const running = hsProcessListedInTasklist(stdoutOrEmpty(stdout));
          if (hsProcessStateShouldBroadcast(running, appCtx.hsProcessRunning, hadDetectionError)) {
            const wasRunning = appCtx.hsProcessRunning;
            appCtx.hsProcessRunning = running;
            if (hsProcessJustExited(wasRunning, running)) {
              appCtx.obsAwaitingFreshGameState = true;
              if (hasActiveTimer(appCtx.obsStopTimer)) {
                clearTimeout(appCtx.obsStopTimer);
                appCtx.obsStopTimer = null;
              }
              appCtx.obsClient?.stopRecord();
            }
            syncClipboardWatch();
            broadcast();
          }
          if (overlayShouldFollowHsProcess(running)) syncOverlayToHearthstoneDisplay();
        } catch (err) {
          console.warn('[hs] checkHsProcess', err);
        }
      },
    );
  } catch (err) {
    appCtx.hsProcessCheckInFlight = false;
    console.warn('[hs] checkHsProcess exec', err);
  }
}

function registerIpc(): void {
  registerAppIpc({
    ctx: appCtx,
    smoke: SMOKE,
    buildState,
    broadcast,
    flushState,
    noteSmokeRendererReady,
    destroyTray,
    createTray,
    registerOverlayHotkey,
    syncTray,
    applyAutoLaunch,
    syncClipboardWatch,
    scheduleUpdateCheck,
    syncObsClient,
    syncTwitchBot,
    syncHttpOverlay,
    syncCloudStats,
    syncMemoryReader,
    bundledDataFiles,
    streamerMaskLabels,
    arenaStatMaps,
    buildArenaOffer,
    resolveHsDir,
    encryptSecretForDisk,
  });
}

/** 主实例初始化：仅在拿到单实例锁后由 bootstrap 注册到 whenReady */
function onAppReady(): void {
  initMainWindows({
    mainDir: __dirname,
    packaged: app.isPackaged,
    smoke: SMOKE,
    settings: () => appCtx.settings.all,
    setSettings: (patch) => appCtx.settings.set(patch),
    t: (key, fallback) => appCtx.i18n.t(key, fallback),
    trackerScene: () => appCtx.tracker?.scene,
    gameInGame: () => !!appCtx.tracker?.gameVM().inGame,
    memoryChoices: () => appCtx.memoryReader?.current.arenaChoices,
    arenaDraftMode: () => appCtx.arenaStore?.draftMode(),
    hsProcessRunning: () => appCtx.hsProcessRunning,
    isQuitting: () => appCtx.isQuitting,
    registerIpcSenderRole,
    attachRendererSync,
    pollClipboard,
    syncClipboardWatch,
    broadcast,
  });
  // 打包后去掉默认应用菜单（否则 View → Toggle Developer Tools / Ctrl+Shift+I
  // 仍可打开 DevTools）。开发环境保留默认菜单便于调试。
  if (runningPackagedBuild(app.isPackaged)) Menu.setApplicationMenu(null);

  // 默认 session 显式拒绝渲染器权限；仅保留本地页面的“写入已净化文本到剪贴板”，
  // 供复制卡组码使用。剪贴板读取、媒体、通知、定位等一律拒绝。
  const allowPermission = (url: string, permission: string): boolean =>
    rendererClipboardWriteAllowed(url, permission);
  session.defaultSession.setPermissionRequestHandler((wc, permission, callback) => {
    callback(allowPermission(wc.getURL(), permission));
  });
  session.defaultSession.setPermissionCheckHandler((wc, permission) =>
    allowPermission(webContentsUrlOrEmpty(wc?.getURL()), permission),
  );

  const userData = app.getPath('userData');
  appCtx.httpOverlayTokenFile = userDataFile(userData, 'http-overlay.token');
  appCtx.settings = new SettingsStore(
    userDataFile(userData, 'settings.json'),
    defaultSettings(app.getLocale()),
    // 与 httpOverlay token 共用同一 safeStorage 编解码（语义见函数注释）
    { encrypt: encryptSecretForDisk, decrypt: decryptSecretFromDisk },
  );
  appCtx.i18n = new I18n(path.join(app.getAppPath(), 'locales'));
  // I18n.load 内部白名单归一化并兜底默认语言，永不抛异常
  appCtx.i18n.load(appCtx.settings.all.lang);

  appCtx.cardsDb = new CardsDb(userDataFile(userData, 'cards'));
  setBgSimProCacheDir(userDataFile(userData, 'cards'));
  setBgSimProEnabled(true);
  // 衍生卡关系数据：优先用户目录的最新数据，其次应用内置快照（来源：官网卡牌库 API）
  appCtx.cardsDb.loadRelated(relatedCardsJsonPaths(userData, app.getAppPath()));
  {
    const packPaths = firestonePackJsonPaths(userData, app.getAppPath());
    let pack = loadFirestonePack(packPaths);
    try {
      const local = findLocalFirestone();
      if (local && compareFirestoneVersion(local.version, pack.version) > 0) {
        const extracted = extractFirestonePackFromInstall(local);
        if (Object.keys(extracted.related).length > 0) {
          writeJsonAtomic(packPaths[0]!, extracted);
          pack = extracted;
        }
      }
    } catch {
      /* 本机没有 Firestone 或解包失败：用捆绑快照 */
    }
    appCtx.firestonePack = pack;
    appCtx.cardsDb.loadFirestonePack(pack);
  }
  appCtx.matches = new MatchStore(userDataFile(userData, 'matches.json'));
  appCtx.deckLib = new DeckLibrary(userDataFile(userData, 'decks.json'));
  appCtx.arenaStore = new ArenaStore(userDataFile(userData, 'arena.json'), {
    rarityOf: (id) => appCtx.cardsDb.get(id)?.rarity,
  });
  // 一次性清掉错误的历史战绩 / 已结束竞技场记牌（功能保留；进行中轮次不动）
  try {
    const wipeFlag = userDataFile(userData, 'history-wiped-v1');
    if (!fs.existsSync(wipeFlag)) {
      const clearedMatches = appCtx.matches.clearAll();
      const clearedArena = appCtx.arenaStore.clearCompletedRuns();
      appCtx.arenaStore.flush();
      fs.writeFileSync(
        wipeFlag,
        `${Date.now()}\nmatches=${clearedMatches}\narena=${clearedArena}\n`,
      );
      if (clearedMatches || clearedArena) {
        appCtx.matchesRevision++;
        appCtx.arenaRevision++;
      }
    }
  } catch (err) {
    console.warn('[history] wipe failed', err instanceof Error ? err.message : err);
  }
  // 一次性历史修复：旧版多次 catchup / 礼包传说重复叠坏的 picks。
  // 实时权威牌集仍走内存 m_slots，不再整份 Arena.log 重放——与这里不冲突。
  try {
    const repairFlag = userDataFile(userData, ARENA_REPAIR_FLAG);
    const logsRoot = resolveHsLogsDir(undefined, resolveHsDir(), (p) => fs.existsSync(p));
    if (shouldRepairArenaFromLogs({ flagExists: fs.existsSync(repairFlag), logsRoot })) {
      const files = repairArenaStoreFromLogs(appCtx.arenaStore, logsRoot);
      appCtx.arenaStore.clampAllPicks();
      appCtx.arenaStore.flush();
      fs.writeFileSync(repairFlag, `${Date.now()}\nfiles=${files}\n`);
      if (files) appCtx.arenaRevision++;
    }
  } catch (err) {
    console.warn('[arena] repair failed', err instanceof Error ? err.message : err);
  }
  appCtx.arenaParser = new ArenaLogParser();
  const cancelArenaContainsTimer = () => {
    appCtx.arenaContainsGeneration++;
    if (hasActiveTimer(appCtx.arenaContainsTimer)) clearTimeout(appCtx.arenaContainsTimer);
    appCtx.arenaContainsTimer = null;
  };
  const scheduleArenaContainsFinish = () => {
    cancelArenaContainsTimer();
    const generation = appCtx.arenaContainsGeneration;
    appCtx.arenaContainsTimer = setTimeout(() => {
      if (!generationStillCurrent(generation, appCtx.arenaContainsGeneration)) return;
      appCtx.arenaContainsTimer = null;
      appCtx.arenaStore.finishContains();
      appCtx.arenaRevision++;
      broadcast();
    }, ARENA_CONTAINS_SETTLE_MS);
    if (timerShouldUnref(appCtx.arenaContainsTimer)) appCtx.arenaContainsTimer.unref();
  };
  appCtx.arenaParser.onEvent = (ev) => {
    if (arenaShouldFlushContainsOnEvent(ev, hasActiveTimer(appCtx.arenaContainsTimer))) {
      cancelArenaContainsTimer();
      appCtx.arenaStore.finishContains();
    }
    if (arenaEventIs(ev, 'begin')) {
      // ev.ts：日志事件时间（与战绩 m.ts 同钟），缺省时 store 回退墙钟（P1-5）
      // catchup 整文件重放必须先清空该 run 的 picks，否则每次启动会把同一选择叠加。
      appCtx.arenaStore.beginRun(ev.runKey, ev.ts, {
        resetPicks: appCtx.arenaParser.isCatchup,
      });
    } else if (arenaEventIs(ev, 'redraftBegin')) {
      // 重抽：当前 run 显式置位 redrafting（get-arena-runs 透出给前端）；
      // 随后的 OnChoicesAndContents 快照整体替换牌集时自动清除
      appCtx.arenaStore.beginRedraft(ev.ts);
    } else if (arenaEventIs(ev, 'hero')) {
      appCtx.arenaStore.setHero(ev.heroCardId, ev.snapshot, ev.ts);
      void ensureArenaClassStats(
        arenaHeroCardClass(ev.heroCardId, (id) => appCtx.cardsDb.get(id)?.cardClass),
      );
    } else if (arenaEventIs(ev, 'pick')) {
      // 内存侧车若正显示三选一礼包，提交团队面卡时可带上子卡
      const choices = appCtx.memoryReader?.current.arenaChoices;
      const packages = appCtx.memoryReader?.current.arenaPackages;
      if (choices?.length === 3 && packages?.length === 3) {
        appCtx.arenaStore.setPackageMembersOf((faceId) => {
          const idx = choices.indexOf(faceId);
          if (idx < 0) return undefined;
          return packages[idx];
        });
      } else {
        appCtx.arenaStore.setPackageMembersOf(undefined);
      }
      const name = arenaPickDisplayName(ev.name, appCtx.cardsDb.get(ev.cardId)?.name, ev.cardId);
      appCtx.arenaStore.addPick(ev.cardId, name, ev.ts);
    } else if (arenaEventIs(ev, 'containsBegin')) {
      cancelArenaContainsTimer();
      appCtx.arenaStore.beginContains(ev.runKey, ev.relatedRunKey, ev.ts);
      // header-only 也是权威空快照，必须在静默窗后提交。
      scheduleArenaContainsFinish();
    } else if (arenaEventIs(ev, 'contains')) {
      appCtx.arenaStore.addContains(ev.cardId);
      // OnChoicesAndContents 没有显式结束行；短暂无新 contains 后提交完整快照。
      scheduleArenaContainsFinish();
    } else if (arenaEventIs(ev, 'mode')) {
      appCtx.arenaStore.setDraftMode(ev.mode);
      if (arenaDraftModeEndsRun(ev.mode)) {
        cancelArenaContainsTimer();
        appCtx.arenaStore.markDone(ev.mode);
      }
    }
    appCtx.arenaRevision++;
    broadcast();
  };
  // 对手原型：优先用户目录，其次应用内置快照（社区可直接编辑）
  const archetypes = new ArchetypeDb();
  archetypes.loadFromFiles(userThenBundledJson(userData, app.getAppPath(), 'archetypes.json'));
  // 本地 meta 表现：用户目录优先，内置模板兜底（cards 为空则功能隐藏）
  appCtx.metaStats = new MetaStatsDb();
  appCtx.metaStats.loadFromFiles(
    userThenBundledJson(userData, app.getAppPath(), 'meta-stats.json'),
  );
  // Firestone 公开统计（默认开启；缓存目录 cloud-cache）
  // 端点模板：内置默认 + 用户覆盖文件（cloud-endpoints.json，逐字段校验非法回退）。
  // 上游改路径时用户可热修而不必等版本更新（P2-20b）。
  const fromPack = cloudEndpointsFromFirestonePack(appCtx.firestonePack);
  const endpointsLoad = loadCloudEndpointsConfig(
    userDataFile(userData, CLOUD_ENDPOINTS_FILE),
    mergeCloudEndpoints(DEFAULT_CLOUD_ENDPOINTS, fromPack.config),
  );
  if (fromPack.applied.length) {
    console.warn('[cloud] firestone unpack endpoints', { applied: fromPack.applied });
  }
  if (endpointsLoad.overridden.length || endpointsLoad.rejected.length) {
    console.warn('[cloud] endpoints override', {
      overridden: endpointsLoad.overridden,
      rejected: endpointsLoad.rejected,
    });
  }
  appCtx.cloudStats = new CloudStatsService(userDataFile(userData, 'cloud-cache'), {
    enabled: cloudStatsShouldEnable(appCtx.settings.all.cloudStatsEnabled),
    endpoints: endpointsLoad.config,
    patchesUrl: firestonePatchesUrl(appCtx.firestonePack),
  });
  appCtx.cloudStats.configureSlice(cloudSliceFromSettings(appCtx.settings.all));
  appCtx.tracker = new Tracker(
    appCtx.cardsDb,
    () => appCtx.settings.all,
    new QualityStore(userDataFile(userData, 'quality.json')),
    archetypes,
  );
  appCtx.tracker.onChange = broadcast;
  appCtx.tracker.onMatch = (m, context) => {
    if (arenaModeShouldApplyOnMatch(context.catchup)) {
      const mode = arenaModeFromGameType(m.gameType);
      if (arenaModeKnown(mode) && appCtx.arenaStore.setCurrentMode(mode, m.ts))
        appCtx.arenaRevision++;
    }
    // 好友挑战按设置过滤：不落库（对局内记牌与结果展示不受影响）
    if (!shouldPersistMatch(m, appCtx.settings.all)) {
      broadcast();
      return;
    }
    if (m.gameType?.startsWith('GT_BATTLEGROUNDS')) {
      const rating = appCtx.memoryReader?.current?.bgRating;
      if (typeof rating === 'number' && Number.isFinite(rating) && rating > 0) {
        m = { ...m, bgRating: Math.max(0, Math.min(30_000, Math.round(rating))) };
      }
    } else {
      const medal = rankForFormat(appCtx.memoryReader?.current?.rankDetail, m.formatType);
      if (medal) m = { ...m, rank: medal };
    }
    appCtx.matches.appendUnique(m);
    const enrichKind = m.gameType?.startsWith('GT_BATTLEGROUNDS') ? 'bg' : 'ladder';
    if (
      shouldEnqueueSidecarEnrichment({
        endedAt: m.ts,
        now: Date.now(),
        kind: enrichKind,
        bgRating: m.bgRating,
        rank: m.rank,
      })
    ) {
      rememberPendingSidecarEnrichment({
        key: matchRecordKey(m),
        kind: enrichKind,
        formatType: m.formatType,
      });
    }
    appCtx.matchesRevision++;
    // 竞技场 W/L 来自全历史战绩；同模式的后续比赛也必须让页面重新取数。
    appCtx.arenaRevision++;
    appCtx.rematchCache = null;
    broadcast();
  };
  appCtx.cardsDb.onChange = () => {
    appCtx.tracker.refreshNames();
    appCtx.arenaRevision++;
    broadcast();
  };

  // 确保炉石日志开关打开（修改后需重启炉石生效）
  if (logConfigShouldEnsure(SMOKE)) {
    const localAppData = process.env.LOCALAPPDATA;
    if (!logConfigHasLocalAppData(localAppData)) {
      appCtx.logConfigError = LOG_CONFIG_NO_LOCALAPPDATA;
    } else {
      try {
        appCtx.logConfigChanged = ensureLogConfig(localAppData).changed;
        appCtx.logConfigError = undefined;
      } catch (err) {
        // 不阻塞启动，但必须显式下发错误；false 不能伪装成“配置正常”。
        appCtx.logConfigError = clipLogConfigError(err);
      }
    }
  }

  appCtx.watcher = new LogWatcher(
    () => resolveHsDir(),
    () => hsProcessAllowsAction(process.platform, appCtx.hsProcessRunning),
  );
  appCtx.watcher.on('session', (dir: string) => {
    appCtx.tracker.resetSession(dir);
    cancelArenaContainsTimer();
    appCtx.arenaStore.finishContains();
    // 传入会话目录：竞技场解析器据此锚定日志时间（Arena.log mtime / 目录名日期），P1-5
    appCtx.arenaParser.reset(dir);
    broadcast();
  });
  appCtx.watcher.on('session-detached', () => {
    appCtx.tracker.detachSession();
    broadcast();
  });
  appCtx.watcher.on('decks-lines', (lines: string[]) => appCtx.tracker.feedDecks(lines));
  appCtx.watcher.on('loading-lines', (lines: string[]) => appCtx.tracker.feedLoading(lines));
  appCtx.watcher.on('arena-lines', (lines: string[], catchup: boolean) => {
    // catchup 标志决定时间锚：实时行锚墙钟，追赶行锚 Arena.log mtime（P1-5）
    for (const line of lines) appCtx.arenaParser.handleLine(line, catchup);
  });
  appCtx.watcher.on('power-lines', (lines: string[], catchup: boolean, catchupFinal?: boolean) =>
    appCtx.tracker.feedPower(lines, catchup, powerCatchupFinal(catchupFinal)),
  );
  appCtx.watcher.on('power-catchup-end', () => appCtx.tracker.finishPowerCatchup());
  appCtx.watcher.on('status', () => broadcast());

  registerIpc();
  createMainWindow();
  createOverlayWindow();
  const refitOverlayDisplay = () => {
    if (hsWindowCenterKnown(hsWindowCenter)) applyOverlayDisplayForPoint(hsWindowCenter);
    if (overlayShouldFollowHsProcess(appCtx.hsProcessRunning)) syncOverlayToHearthstoneDisplay();
  };
  screen.on('display-added', refitOverlayDisplay);
  screen.on('display-removed', refitOverlayDisplay);
  screen.on('display-metrics-changed', refitOverlayDisplay);
  if (appRuntimeShouldStart(SMOKE)) {
    if (extraWindowsShouldOpen(appCtx.settings.all.extraWindows)) syncExtraWindows();
    appCtx.watcher.start();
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
    appCtx.hsCheckTimer = setInterval(checkHsProcess, HS_PROCESS_CHECK_MS);
    checkHsProcess();
  }

  const locale = CardsDb.localeOf(appCtx.settings.all.lang);
  if (cardsLoadOnReady(SMOKE, appCtx.cardsDb.hasCache(locale))) {
    void appCtx.cardsDb.load(locale).then(() => {
      // 权威牌集改走内存 m_slots；实时路径不再整份 Arena.log 重放。
      // 启动一次性历史修复见上方 arena-repaired-v1，与此不冲突。
      appCtx.arenaStore.setRarityOf((id) => appCtx.cardsDb.get(id)?.rarity);
      if (appCtx.arenaStore.clampAllPicks()) appCtx.arenaRevision++;
      broadcast();
    });
  }

  if (smokeShouldNoteRenderer(SMOKE)) {
    appCtx.smokePendingContents = new Set<WebContents>();
    for (const w of [mainWin, overlayWin]) {
      if (!windowIsOpen(w)) continue;
      const wc = w.webContents;
      if (smokeRendererNeedsPending(appCtx.smokeReadyContents, wc))
        appCtx.smokePendingContents.add(wc);
      // eslint-disable-next-line @typescript-eslint/no-explicit-any
      (wc as any).on('console-message', (...args: unknown[]) => {
        const d = args[1] as { level?: unknown; message?: unknown } | unknown;
        if (smokeConsoleMessagePayload(d)) {
          console.log(`[renderer:${String(d.level)}] ${String(d.message)}`);
        } else {
          console.log('[renderer]', args.slice(1, 3).map(String).join(' '));
        }
      });
      wc.on('did-fail-load', (_event, errorCode, errorDescription, validatedUrl, isMainFrame) => {
        if (smokeFailLoadIsMainFrame(isMainFrame)) {
          finishSmoke(false, `${errorCode} ${errorDescription} ${validatedUrl}`);
        }
      });
      wc.on('preload-error', (_event, preloadPath, error) => {
        finishSmoke(false, `preload-error ${preloadPath} ${String(error)}`);
      });
      wc.on('render-process-gone', (_event, details) => {
        finishSmoke(false, `render-process-gone ${details.reason} ${details.exitCode}`);
      });
    }
    if (smokePendingCleared(appCtx.smokePendingContents)) {
      finishSmoke(true);
    } else {
      appCtx.smokeExitTimer = setTimeout(() => {
        finishSmoke(
          false,
          `timeout pending=${smokeTimeoutPendingCount(appCtx.smokePendingContents)}`,
        );
      }, SMOKE_RENDERER_TIMEOUT_MS);
    }
  }
}

/** 停止主进程常驻资源；可重入 */
function shutdown(): void {
  if (shutdownAlreadyDone(appCtx.didShutdown)) return;
  appCtx.didShutdown = true;
  appCtx.isQuitting = true;
  try {
    globalShortcut.unregisterAll();
  } catch {
    /* ignore */
  }
  if (hasActiveTimer(appCtx.broadcastTimer)) {
    clearTimeout(appCtx.broadcastTimer);
    appCtx.broadcastTimer = null;
  }
  if (hasActiveTimer(appCtx.clipboardTimer)) {
    clearInterval(appCtx.clipboardTimer);
    appCtx.clipboardTimer = null;
  }
  if (hasActiveTimer(appCtx.hsCheckTimer)) {
    clearInterval(appCtx.hsCheckTimer);
    appCtx.hsCheckTimer = null;
  }
  if (hasActiveTimer(appCtx.obsStopTimer)) {
    clearTimeout(appCtx.obsStopTimer);
    appCtx.obsStopTimer = null;
  }
  if (hasActiveTimer(appCtx.httpOverlayReadyTimer)) {
    clearTimeout(appCtx.httpOverlayReadyTimer);
    appCtx.httpOverlayReadyTimer = null;
  }
  if (hasActiveTimer(appCtx.updateCheckTimer)) {
    clearTimeout(appCtx.updateCheckTimer);
    appCtx.updateCheckTimer = null;
  }
  if (hasActiveTimer(appCtx.smokeExitTimer)) {
    clearTimeout(appCtx.smokeExitTimer);
    appCtx.smokeExitTimer = null;
  }
  try {
    if (instancePresent(appCtx.watcher)) appCtx.watcher.stop();
  } catch {
    /* ignore */
  }
  try {
    if (instancePresent(appCtx.obsClient)) appCtx.obsClient.disconnect();
  } catch {
    /* ignore */
  }
  try {
    if (instancePresent(appCtx.twitchBot)) appCtx.twitchBot.stop();
  } catch {
    /* ignore */
  }
  try {
    if (instancePresent(appCtx.httpOverlay)) appCtx.httpOverlay.stop();
  } catch {
    /* ignore */
  }
  stopCloudStats();
  try {
    if (instancePresent(appCtx.memoryReader)) appCtx.memoryReader.stop();
  } catch {
    /* ignore */
  }
  // tracker 定时器（postGame 清场 / 战棋模拟防抖）与 bgSimPro worker 线程：
  // 不清理会让退出等待挂起回调 / worker 存活
  try {
    if (instancePresent(appCtx.tracker)) appCtx.tracker.dispose();
  } catch {
    /* ignore */
  }
  // 轮抽记录有 250ms 落盘防抖：退出前立即冲刷（process exit 钩子只是兜底）
  try {
    appCtx.arenaContainsGeneration++;
    if (hasActiveTimer(appCtx.arenaContainsTimer)) {
      clearTimeout(appCtx.arenaContainsTimer);
      appCtx.arenaContainsTimer = null;
    }
    if (instancePresent(appCtx.arenaStore)) appCtx.arenaStore.flush();
  } catch {
    /* ignore */
  }
  // 同步部分立即失效在途任务/计时器；worker.terminate 异步收尾（进程退出兜底）
  void shutdownBgSimPro().catch(() => {
    /* ignore */
  });
  destroyExtraWindows();
  destroyTray();
}

/**
 * 进程引导（单实例守卫）：拿不到锁说明已有主实例在运行——立即 app.exit(0) 并
 * return，不注册 whenReady、不建窗、不写 settings、不起任何服务；
 * whenReady 初始化（onAppReady）只会在持锁的主实例上执行。
 */
function bootstrap(): void {
  if (!singleInstanceLockAcquired(app.requestSingleInstanceLock())) {
    if (smokeShouldNoteRenderer(SMOKE)) console.log('SMOKE_FAIL single-instance-lock');
    app.exit(smokeSingleInstanceExitCode(SMOKE));
    return;
  }

  app.on('second-instance', () => {
    if (windowIsOpen(mainWin)) {
      if (mainWindowNeedsRestore(mainWin.isMinimized())) mainWin.restore();
      mainWin.show();
      mainWin.focus();
    }
  });

  app.on('before-quit', (event) => {
    appCtx.isQuitting = true;
    const obs = appCtx.obsClient;
    if (obsHoldQuitShouldBlock(obs, appCtx.obsQuitSettled)) {
      event.preventDefault();
      appCtx.obsQuitSettled = true;
      if (hasActiveTimer(appCtx.obsStopTimer)) {
        clearTimeout(appCtx.obsStopTimer);
        appCtx.obsStopTimer = null;
      }
      void obs.settleAndDisconnect(OBS_SETTLE_QUIT_MS).finally(() => {
        shutdown();
        app.quit();
      });
      return;
    }
    shutdown();
  });

  app.on('will-quit', () => {
    appCtx.isQuitting = true;
    shutdown();
  });

  app.on('window-all-closed', () => {
    // 托盘驻留时不因窗口关闭而退出
    if (shouldStayAliveForTray(instancePresent(appCtx.tray), appCtx.isQuitting)) return;
    app.quit();
  });

  void app.whenReady().then(onAppReady);
}

initMainCloud({
  ctx: appCtx,
  broadcast,
  bundledDataFiles,
});
initMainIntegrations({
  ctx: appCtx,
  broadcast,
});
initMainShell({
  ctx: appCtx,
  smoke: SMOKE,
  broadcast,
  readAppVersion,
  updateRepo: UPDATE_REPO,
  updateCheckMaxBytes: UPDATE_CHECK_MAX_BYTES,
});

// 进程级兜底：侧车/OBS/Twitch/云统计等常驻异步链路的漏网异常不放倒主进程
// （Node ≥15 未处理的 rejection 默认终止进程）。smoke 模式不兜底——smoke 的
// 职责就是让崩溃显形。持久层全部原子写+WAL，续命不扩大落盘数据损伤；但
// uncaughtException 续命时 Tracker 内存态可能已半更新（D7 已裁决：续命——
// 保证记牌器继续可用优先于状态绝对精确；只记日志取证）。
process.on('unhandledRejection', (reason) => {
  if (SMOKE) {
    console.log('SMOKE_FAIL unhandled-rejection');
    console.error(reason);
    app.exit(1);
    return;
  }
  console.warn('[process] unhandledRejection:', reason);
});
process.on('uncaughtException', (err) => {
  if (SMOKE) {
    console.log('SMOKE_FAIL uncaught-exception');
    console.error(err);
    app.exit(1);
    return;
  }
  console.error('[process] uncaughtException:', err);
});

bootstrap();
