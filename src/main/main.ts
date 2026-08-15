import {
  app,
  BrowserWindow,
  clipboard,
  dialog,
  globalShortcut,
  ipcMain,
  Menu,
  nativeImage,
  safeStorage,
  screen,
  session,
  shell,
  Tray,
  type WebContents,
} from 'electron';
import { execFile, spawn } from 'node:child_process';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import { ArenaStore, sortArenaRunsChronologically, arenaRunWindowRecord, arenaModeFromGameType, arenaModeKnown, arenaModeShouldApplyOnMatch, arenaModeDidChange, arenaFlushOk, arenaStatsModeField, arenaRunNextStartTs, arenaHeroDisplayName, arenaRunPickRows, arenaRunHeroClass, arenaRunRefCards, arenaPickDisplayName, arenaRunListExtras, arenaMatchesOf, arenaRunsNewestFirst } from './arenaStore';
import { ArchetypeDb } from './archetypes';
import { CardsDb, cardDetailsPayload, cardDetailsDynamic, cardsLoadOnReady } from './cards';
import { analyzeDeck } from './deckAnalysis';
import { DeckLibrary, deckLibDisplayName, deckHeroClassFromDbf } from './deckLibrary';
import { decodeDeckstring, extractDeckstring, clipboardDeckIfChanged, clipboardDeckShouldNotify, preferredDeckstring, preferredDeckstringOrNull } from './deckstring';
import { ArenaLogParser, ARENA_CONTAINS_SETTLE_MS, arenaDraftModeEndsRun, arenaEventIs, arenaShouldFlushContainsOnEvent } from './hs/arenaLog';
import { ensureLogConfig, clipLogConfigError, logConfigHasLocalAppData, logConfigShouldEnsure, LOG_CONFIG_NO_LOCALAPPDATA } from './hs/logConfig';
import { LogWatcher } from './hs/logWatcher';
import { I18n, normalizeLang } from './i18n';
import { MetaStatsDb, metaStatsOrNull, metaStatsSampleFlag } from './metaStats';
import {
  CloudStatsService,
  CLOUD_CACHE_TTL_MS,
  CLOUD_STATS_RETRY_MS,
  CLOUD_DECK_REFRESH_MS,
  CONSTRUCTED_FORMAT,
  constructedDeckCardIds,
  constructedMulliganSliceFrom,
  buildConstructedRefreshKey,
  cloudFetchHasAny,
  cloudFetchIncomplete,
  mergeBgHeroCloudStats,
  withMergedBgHeroCloud,
  cloudArchetypesRecord,
  cloudConstructedView,
  cloudStateShouldAttach,
  cloudConstructedSliceShouldAttach,
  cloudSliceFromSettings,
  cloudRetryShouldSchedule,
  constructedDeckKeyUnchanged,
  cloudRefreshAllowed,
  cloudRefreshStillCurrent,
  constructedStatsNonEmpty,
  cloudMapIfNonEmpty,
  cloudKeepIfNonEmpty,
  cloudMapSize,
  arenaCloudShouldBumpRevision,
  cloudServicePresent,
  cloudStatsShouldEnable,
  topArenaCardsForClass,
  type ArenaCardCloudStat,
  type BgHeroCloudStat,
  type ConstructedArchetypeCloudStat,
  type ConstructedMulliganSlice,
} from './cloudStats';
import { officialGoldImageShouldFetch, officialImages } from './officialCards';
import { QualityStore } from './quality';
import { defaultSettings, SettingsStore, wrapEncryptedSecret, unwrapEncryptedSecret, secretDecryptReady, secretEncryptAvailable } from './settings';
import { redactSettings, sanitizeSettingsPatch, autoLaunchLoginSettings, settingsPatchEmpty, settingsPatchHasAny, settingsPatchHasKey, settingsPatchHotkeyChanged, settingsPatchShouldScheduleUpdates, settingsPatchStreamerFlush, SETTINGS_OBS_SYNC_KEYS, SETTINGS_TWITCH_SYNC_KEYS, SETTINGS_HTTP_OVERLAY_SYNC_KEYS, SETTINGS_CLOUD_SYNC_KEYS } from './settingsSchema';
import {
  parseArenaModePayload,
  parseCardId,
  parseDeckLibSave,
  parseDeckLibUpdate,
  parseDeckText,
  parseMatchFilter,
  parseMatchNotePayload,
  parseMatchPageQuery,
  parseOverlayIgnore,
  parsePremium,
  parseShareImageDataUrl,
  sharePngSaveDialogOpts,
  matchesCsvSaveDialogOpts,
  saveDialogFilePath,
  openDialogDir,
  ipcCaughtError,
  ipcOk,
  ipcErr,
  ipcImportResult,
  ipcCanceled,
  ipcSavedPath,
  ipcBadData,
  ipcOkFlag,
  ipcOkOrNotFound,
  ipcOpenDirResult,
  ipcBadCode,
  ipcNoDeck,
  ipcInvalid,
  ipcNotFound,
  ipcUnavailable,
  ipcWrite,
  ipcPayloadParsed,
  ipcNonEmpty,
  ipcHasDeckCode,
  shareImageRejectReason,
} from './ipcSchema';
import { HttpOverlayServer, deckToOverlayJson, overlayDeckFromTracker, httpOverlayCanRotate, httpOverlayListenLooksFailed, httpOverlayListenPort, httpOverlayListenReady, httpOverlayPersistedToken, httpOverlayRotateOk, httpOverlayShouldListen, httpOverlayTokenFileBody, httpOverlayTokenFileReadable, httpOverlayTokenNeedsPersist, httpOverlayUrlIfReady, HTTP_OVERLAY_READY_POLL_MS } from './httpOverlay';
import { MemoryReaderService, memoryReaderStateOrDetached, resolveSidecarManifest } from './memoryReader';
import { parseArenaDraftChoices, pickArenaCloudMap, scoreArenaOffer, withArenaCloudWr, arenaListCloudMap, arenaCurrentOffer, arenaOfferLookupFromCard, arenaPickedCardIds, arenaActiveDraftRun, arenaOfferCanBuild, arenaCloudStatsOrEmpty, arenaHasDraftChoices, arenaCardCost, type ArenaOfferVM } from './arenaPickScore';
import { OBS_SETTLE_QUIT_MS, OBS_STOP_DELAY_MS, ObsClient, obsClientConfigFromSettings, obsClientConnected, obsEffectiveInGame, obsHoldQuitShouldBlock, obsProcessAllowsRecording, obsRecordClientReady, obsRecordShouldStart, obsRecordShouldStop, obsRecordShouldStopDelayed, obsRecordTransition, obsShouldClearAwaitingFresh } from './obs';
import { BACKUP_USER_DATA_FILES, backupCopyUserDataFiles, backupDestDir, backupDirStamp, backupIpcCanceled, backupIpcFailed, backupIpcOk, backupManifestJson, backupOpenDialogOpts, backupStagingDir, relatedCardsJsonPaths, userDataFile, userThenBundledJson, writeFileAtomic } from './fsSafe';
import { MatchStore, matchRecordKey, matchesToCsv } from './stats';
import { formatMaskOpponentN, maskOpponentNames, streamerShouldMaskState, visibleMatchRecords } from './streamerMode';
import { pickHsInstallDir, hsInstallCandidates, hsLogsDirKnown, hsPathIfKnown, hsProcessAllowsAction, hsProcessCheckAllowed, hsProcessErrorShouldAnnounce, hsProcessExecFailed, hsProcessJustExited, hsProcessListedInTasklist, hsProcessStateShouldBroadcast, overlayDisplaySyncAllowed, overlayHsCenterCallbackOk, overlayShouldFollowHsProcess, stdoutOrEmpty, HS_POWERSHELL_TIMEOUT_MS, HS_PROCESS_CHECK_MS, HS_TASKLIST_TIMEOUT_MS, powershellExePath, resolveHsLogsDir, tasklistExePath } from './hsPath';
import { powerCatchupFinal, shouldPersistMatch, Tracker } from './tracker';
import { TwitchBot, twitchBotConnected, twitchBotSyncArgs, twitchDeckShare } from './twitchBot';
import { getBgDamageCap, simulateBattle, summarizeSimResult } from './bgSim';
import { parseSimBattlePayload, simDamageCapKnown, simKnownHealth, simProAllowed, simProResultReady } from './bgSimSanitize';
import {
  BG_SIM_PRO_TIMEOUT_MS,
  setBgSimProCacheDir,
  setBgSimProEnabled,
  shutdownBgSimPro,
  simulateBattlePro,
} from './bgSimPro';
import { rematchHistoryFrom, rematchCacheHit, todayRecordFrom, matchPageFilterOf, matchPagePayload, withOptionalHistory, oppHasName } from './matchRecord';
import {
  clipboardPollIntervalMs,
  clipboardHiddenToTray,
  clipboardWatchEnabled,
  instancePresent,
  trayShouldCreate,
  trayIconNeedsEmptyFallback,
  trayDisabledShouldRevealMain,
  gameIsMyTurn,
  gameIsInProgress,
  gameHasResult,
  settingEnabled,
  fullscreenOverlayShouldShow,
  isDevToolsToggleKey,
  devToolsToggleShouldBind,
  mainWindowCloseShouldHide,
  overlayClickThroughIgnore,
  overlayIgnoringForceRefreshSeed,
  overlayShouldShow as overlayShouldShowPolicy,
  rendererClipboardWriteAllowed,
  webContentsUrlOrEmpty,
  rendererWebPreferences,
  shouldFlashTurn,
  extraPanelSearch,
  extraWindowsShouldOpen,
  extraWindowsShouldClose,
  stateContentKey,
  overlayHotkeyAccel,
  overlayHotkeyShouldRegister,
  overlayHotkeyRegisterFailed,
  lastSentStateMissing,
  runningPackagedBuild,
  hasActiveTimer,
  timerShouldUnref,
  broadcastAlreadyScheduled,
  shutdownAlreadyDone,
  processIsQuitting,
  extraPanelNeedsCreate,
  extraPanelIsDeck,
  extraPanelTitleKey,
  extraPanelTitleFallback,
  extraPanelBoundsSettingKey,
  overlayBoundsNeedFit,
  mainWindowNeedsRestore,
  stateContentKeyReady,
  overlayIgnoreUnchanged,
  whenEnabled,
  shouldStayAliveForTray,
  windowIsOpen,
  windowIsVisible,
  windowContentsSendable,
  nativeDialogParent,
  windowVisibilityAction,
  windowVisibilityShouldShow,
  windowVisibilityShouldHide,
  BROADCAST_DEBOUNCE_MS,
  hideOverlayWhenHsExited,
  overlaySceneFlags,
  OVERLAY_ALWAYS_ON_TOP_LEVEL,
  overlayIgnoreMouseOpts,
  windowOpenHandlerDeny,
  mainWindowReadyShouldShow,
  serviceWorkStillWanted,
  stateContentUnchanged,
  skipUnchangedStatePush,
  updateCheckShouldSchedule,
  clipboardPollIntervalUnchanged,
  generationStillCurrent,
} from './overlayPolicy';
import { parseSmokeResultFile, smokeCleanupScript, smokeConsoleMessagePayload, smokeExitLogLine, smokeFailLoadIsMainFrame, smokeFinishShouldSkip, smokePackagedSidecarMissing, smokePendingCleared, smokeProcessExitCode, smokeResultFileBody, smokeResultFilePresent, smokeSingleInstanceExitCode, smokeUserDataParent, appRuntimeShouldStart, smokeShouldNoteRenderer, smokeCleanupHasTarget, singleInstanceLockAcquired, smokeTimeoutPendingCount, smokeRendererNeedsPending, SMOKE_RENDERER_TIMEOUT_MS } from './smokeArgs';
import { githubReleaseTagName, githubReleasesFetchHeaders, githubReleasesLatestUrl, githubReleaseFetchOk, githubReleaseShouldNotify, newerReleaseTag, readPackageVersion, UPDATE_CHECK_DELAY_MS, updateCheckAllowed, updateSourceConfigured } from './version';
import { EXTRA_PANEL_BOUNDS_SAVE_MS, EXTRA_WIN_MIN_HEIGHT, EXTRA_WIN_MIN_WIDTH, extraPanelBoundsPatch, extraPanelOffsetX, extraPanelRequestedSize, extraPanelSavedIsSentinel, overlayBoundsMatchWorkArea, parseHsWindowCenter, hsWindowCenterKnown, resolveExtraPanelBounds } from './windowBounds';
import type { AppSettings, AppState, DeckVM, OppVM } from './types';

const SMOKE = process.argv.includes('--smoke');
const smokeResultFile = parseSmokeResultFile(process.argv);
let smokeUserDataDir = '';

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
  smokeUserDataDir = fs.mkdtempSync(path.join(parent, 'hearthmate-smoke-'));
  app.setPath('userData', smokeUserDataDir);
  // 独立 Node 子进程等待本进程完全退出后重试删除，避开 Chromium 的延迟文件锁。
  scheduleSmokeUserDataCleanup(smokeUserDataDir);
  process.once('exit', () => {
    try {
      fs.rmSync(smokeUserDataDir, { recursive: true, force: true });
    } catch {
      /* 退出清理失败不覆盖 smoke 结果 */
    }
  });
}

/** 填 owner/repo 后生效（如 yourname/hearthmate）；为空则跳过更新检查 */
const UPDATE_REPO = '';

/** 16×16 金色方块托盘图标（内联 dataURL，避免依赖额外资源文件） */
const TRAY_ICON_DATA_URL =
  'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAABAAAAAQCAYAAAAf8/9hAAAAGklEQVR42mO4sj7rPyWYYdSAUQNGDRguBgAAnxHsH5bn4tsAAAAASUVORK5CYII=';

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
let cloudConstructedLoaded = false;
let cloudConstructedSelection: CloudStatsService['constructedSelection'];
let cloudStatsUpdatedAt: number | undefined;
let cloudStatsFetchedAt: number | undefined;
let cloudRefreshTimer: ReturnType<typeof setInterval> | null = null;
let cloudDeckRefreshTimer: ReturnType<typeof setTimeout> | null = null;
let cloudConstructedDeckKey = '';
let cloudRefreshGeneration = 0;
/** 实验性只读内存侧车 */
let memoryReader: MemoryReaderService | null = null;
let cloudStartupTimer: ReturnType<typeof setTimeout> | null = null;
let tracker: Tracker;
let matches: MatchStore;
let deckLib: DeckLibrary;
let arenaStore: ArenaStore;
let arenaParser: ArenaLogParser;
let arenaContainsTimer: ReturnType<typeof setTimeout> | null = null;
let arenaContainsGeneration = 0;
let arenaRevision = 0;
let matchesRevision = 0;
let watcher: LogWatcher | null = null;
let hsProcessRunning = false;
let hsProcessCheckInFlight = false;
let hsProcessDetectionError = false;
let hsBoundsCheckInFlight = false;
let hsWindowCenter: { x: number; y: number } | null = null;
let logConfigChanged = false;
let logConfigError: string | undefined;
let overlayIgnoring = true;
/** 真正退出中（避免托盘 hide 与 quit 互相死循环） */
let isQuitting = false;
let tray: Tray | null = null;
/** 上一帧 myTurn，用于回合闪烁检测 */
let lastMyTurn = false;
/** 上一帧 inGame，用于 OBS 自动录制起停 */
let lastInGame = false;
/** 炉石强退后必须先观察到 tracker 清场，防止重启时旧 inGame 状态重新开录。 */
let obsAwaitingFreshGameState = false;
let updateAvailable: string | undefined;
let clipboardTimer: ReturnType<typeof setInterval> | null = null;
/** 当前剪贴板轮询间隔，避免无谓重建 timer */
let clipboardPollInterval = 0;
let lastClipboardText = '';
let updateCheckScheduled = false;
let updateCheckTimer: ReturnType<typeof setTimeout> | null = null;
let obsClient: ObsClient | null = null;
let obsStopTimer: ReturnType<typeof setTimeout> | null = null;
let obsQuitSettled = false;
let twitchBot: TwitchBot | null = null;
let httpOverlay: HttpOverlayServer | null = null;
let httpOverlayTokenFile = '';
/** HTTP overlay 启动失败标记（端口占用等） */
let httpOverlayFailed = false;
let httpOverlayReadyTimer: ReturnType<typeof setTimeout> | null = null;
let hsCheckTimer: ReturnType<typeof setInterval> | null = null;
let smokeExitTimer: ReturnType<typeof setTimeout> | null = null;
const smokeReadyContents = new WeakSet<WebContents>();
let smokePendingContents: Set<WebContents> | null = null;
let smokeFinished = false;
/** 退出清理只跑一次（before-quit / will-quit 都可能进） */
let didShutdown = false;

function finishSmoke(ok: boolean, detail?: string): void {
  if (smokeFinishShouldSkip(SMOKE, smokeFinished)) return;
  smokeFinished = true;
  if (hasActiveTimer(smokeExitTimer)) clearTimeout(smokeExitTimer);
  smokeExitTimer = null;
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
  smokeReadyContents.add(contents);
  smokePendingContents?.delete(contents);
  if (smokePendingCleared(smokePendingContents)) {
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
  return pickHsInstallDir(hsInstallCandidates(settings.all.hsPath), (p) => fs.existsSync(p));
}

/** 对手重逢战绩缓存：仅在 oppName 变化或新战绩写入时重算 */
let rematchCache: { name: string; history?: { wins: number; losses: number } } | null = null;

function rematchHistory(oppName: string): { wins: number; losses: number } | undefined {
  if (rematchCacheHit(rematchCache, oppName)) return rematchCache.history;
  // matches.list() 仅含已结束对局，天然排除进行中对局
  const history = rematchHistoryFrom(matches.list(), oppName);
  rematchCache = { name: oppName, history };
  return history;
}

function bundledDataFiles(fileName: string): string[] {
  return userThenBundledJson(app.getPath('userData'), app.getAppPath(), fileName);
}

function buildOppState(): OppVM {
  const opp = tracker.oppVM();
  if (!oppHasName(opp.name)) return opp;
  const history = rematchHistory(opp.name);
  return withOptionalHistory(opp, history);
}

/**
 * 下发到渲染进程的脱敏设置副本：obsPassword / twitchOauth 一律以
 * SECRET_PLACEHOLDER（'••••••'）占位（为空则空串），真实密钥仅主进程持有。
 */
function redactedSettings(): AppSettings {
  return redactSettings(settings.all);
}

/** 主播模式脱敏文案（i18n 解析后交给纯函数；{n} 为序号占位） */
function streamerMaskLabels(): { opponent: string; opponentN: (n: number) => string; myName?: string } {
  const opponent = i18n.t('mask.opponent', '对手');
  const tpl = i18n.t('mask.opponentN', '对手 {n}');
  return {
    opponent,
    opponentN: (n: number) => formatMaskOpponentN(tpl, n),
    myName: tracker?.localPlayerName,
  };
}

/** state 单调序号：渲染端/preload 用它丢弃乱序到达的旧快照（防"旧盖新"） */
let stateSeq = 0;

function buildState(): AppState {
  const deck = tracker.deckVM();
  scheduleConstructedDeckRefresh(deck);
  let bg = tracker.bgVM();
  // 注入 Firestone 战棋英雄场均/前四（仅展示用，不影响本地模拟）
  if (instancePresent(bg)) {
    bg = withMergedBgHeroCloud(bg, mergeBgHeroCloudStats(bg.heroes, cloudBgHeroes));
  }
  // 云端原型胜率 → AppState.cloud（供悬浮层 #opp-sub title）
  let cloud: AppState['cloud'] = null;
  if (
    cloudStateShouldAttach(settings.all.cloudStatsEnabled, cloudMapSize(cloudArchetypes), cloudConstructedLoaded)
  ) {
    cloud = {};
    const archetypesMap = cloudMapIfNonEmpty(cloudArchetypes);
    if (instancePresent(archetypesMap)) {
      cloud.archetypes = cloudArchetypesRecord(archetypesMap);
    }
    if (cloudConstructedSliceShouldAttach(cloudConstructedLoaded)) {
      cloud.constructed = cloudConstructedView({
        format: CONSTRUCTED_FORMAT,
        rank: settings.all.constructedRank,
        time: settings.all.constructedTime,
        updatedAt: cloudStatsUpdatedAt,
        fetchedAt: cloudStatsFetchedAt,
        selection: cloudConstructedSelection,
      });
    }
  }
  const state: AppState = {
    seq: ++stateSeq,
    arenaRevision,
    matchesRevision,
    lang: settings.all.lang,
    i18n: i18n.all,
    settings: redactedSettings(),
    hs: {
      appVersion: readAppVersion(),
      hsPath: hsPathIfKnown(resolveHsDir()),
      logsDir: watcher?.logsDir,
      scene: tracker?.scene,
      processRunning: hsProcessRunning,
      processDetectionError: hsProcessDetectionError,
      logConfigChanged,
      logConfigError,
      updateAvailable,
      updateSourceConfigured: updateSourceConfigured(UPDATE_REPO),
      obsConnected: whenEnabled(settings.all.obsEnabled, obsClientConnected(obsClient?.isConnected)),
      extraDeckWindowReady: windowIsOpen(extraDeckWin),
      twitchConnected: whenEnabled(settings.all.twitchEnabled, twitchBotConnected(twitchBot?.connected)),
      // 带 token 的地址不再广播（悬浮层窗口/截图无需知道）；就绪态供状态页展示，
      // 主窗口用 get-http-overlay-url 按需取完整 URL
      httpOverlayReady: whenEnabled(
        settings.all.httpOverlayEnabled,
        httpOverlayListenReady(httpOverlayFailed, httpOverlay?.url),
      ),
      cloudStatsUpdatedAt,
      memReader: whenEnabled(
        settings.all.memoryReaderEnabled,
        memoryReaderStateOrDetached(memoryReader?.current),
      ),
      arenaOffer: buildArenaOffer(),
    },
    cardsDb: {
      status: cardsDb.status,
      locale: cardsDb.locale,
      count: cardsDb.count,
      error: cardsDb.error,
      relatedError: cardsDb.lastRelatedError,
    },
    deck,
    opp: buildOppState(),
    game: tracker.gameVM(),
    secrets: tracker.secretVM(),
    grave: tracker.graveVM(),
    board: tracker.boardVM(),
    counters: tracker.countersVM(),
    effects: tracker.effectsVM(),
    bg,
    bgPool: tracker.bgPoolVM(),
    metaStats: metaStatsOrNull(metaStats.isEmpty(), metaStats.toMap()),
    metaStatsSources: metaStatsOrNull(metaStats.isEmpty(), metaStats.toSourceMap()),
    metaStatsSample: metaStatsSampleFlag(metaStats.isEmpty(), metaStats.isSample()),
    cloud,
  };
  // 主播模式：出口脱敏对手名（仅替换下发副本，底层 tracker/存储不动）
  return streamerShouldMaskState(settings.all.streamerMode)
    ? maskOpponentNames(state, streamerMaskLabels())
    : state;
}

let broadcastTimer: ReturnType<typeof setTimeout> | null = null;
/** 上次已推送状态的序列化，用于跳过无变化 IPC */
let lastSentJson = '';
let lastSentState: AppState | null = null;
/** 已收到过当前快照的 webContents（刷新后同一对象需靠 did-finish-load 补发） */
const statePushedTo = new WeakSet<WebContents>();

function liveWindows(): BrowserWindow[] {
  return [mainWin, overlayWin, extraDeckWin, extraOppWin].filter(
    (w): w is BrowserWindow => windowIsOpen(w),
  );
}

function sendStateToWindow(win: BrowserWindow, state: AppState): void {
  if (!windowContentsSendable(win)) return;
  try {
    win.webContents.send('state', state);
    statePushedTo.add(win.webContents);
  } catch (err) {
    console.warn('[broadcast] send', err);
  }
}

/** 新窗口 / 刷新后立即补发当前快照（不依赖后续 broadcast） */
function pushStateToWindow(win: BrowserWindow | null): void {
  if (!windowIsOpen(win)) return;
  const state = lastSentState ?? buildState();
  if (lastSentStateMissing(lastSentState)) {
    lastSentState = state;
    try {
      // 与 flushState 同口径：剥离单调 seq 后比对（否则内容去重永远失效）
      lastSentJson = stateContentKey(state);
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
  let json: string | undefined;
  try {
    // 比对内容时剥离单调 seq（seq 每次 build 必变，带上它去重就永远失效）；
    // 实际发送仍用带真实 seq 的 state，供 preload 端做乱序丢弃
    json = stateContentKey(state);
  } catch {
    json = undefined;
  }
  const unchanged = stateContentUnchanged(json, lastSentJson);
  lastSentState = state;
  if (stateContentKeyReady(json)) lastSentJson = json;

  for (const w of liveWindows()) {
    if (skipUnchangedStatePush(unchanged, statePushedTo.has(w.webContents))) continue;
    sendStateToWindow(w, state);
  }
}

function broadcast(): void {
  if (broadcastAlreadyScheduled(broadcastTimer)) return;
  broadcastTimer = setTimeout(() => {
    broadcastTimer = null;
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
    const game = tracker?.gameVM();
    const myTurn = gameIsMyTurn(game);
  if (shouldFlashTurn(settingEnabled(settings?.all.notifyTurnFlash), myTurn, lastMyTurn)) {
    if (windowIsOpen(mainWin)) mainWin.flashFrame(true);
  }
  lastMyTurn = myTurn;
}

/** 对局开始 StartRecord；对局结束且有 result 时延迟停录 */
function maybeObsRecord(): void {
  try {
    if (processIsQuitting(isQuitting)) return;
    if (!obsRecordClientReady(settingEnabled(settings?.all.obsEnabled), obsClient)) {
      lastInGame = gameIsInProgress(tracker?.gameVM());
      return;
    }
    const game = tracker?.gameVM();
    const trackerInGame = gameIsInProgress(game);
    if (obsShouldClearAwaitingFresh(obsAwaitingFreshGameState, trackerInGame)) {
      obsAwaitingFreshGameState = false;
    }
    const inGame = obsEffectiveInGame({
      trackerInGame,
      processAllowsRecording: obsProcessAllowsRecording(process.platform, hsProcessRunning),
      awaitingFreshGameState: obsAwaitingFreshGameState,
    });
    const action = obsRecordTransition(lastInGame, inGame, gameHasResult(game));
    if (obsRecordShouldStart(action)) {
      if (hasActiveTimer(obsStopTimer)) {
        clearTimeout(obsStopTimer);
        obsStopTimer = null;
      }
      obsClient.startRecord();
    } else if (obsRecordShouldStop(action)) {
      if (hasActiveTimer(obsStopTimer)) clearTimeout(obsStopTimer);
      const stop = () => {
        obsStopTimer = null;
        try {
          obsClient?.stopRecord();
        } catch (err) {
          console.warn('[obs] stopRecord', err);
        }
      };
      if (obsRecordShouldStopDelayed(action)) {
        obsStopTimer = setTimeout(stop, OBS_STOP_DELAY_MS);
      } else {
        stop();
      }
    }
    lastInGame = inGame;
  } catch (err) {
    console.warn('[obs] maybeObsRecord', err);
  }
}

function syncObsClient(): void {
  try {
    if (!instancePresent(obsClient)) {
      obsClient = new ObsClient();
      obsClient.onStatusChange = () => broadcast();
    }
    obsClient.configure(obsClientConfigFromSettings(settings.all));
  } catch (err) {
    console.warn('[obs] syncObsClient', err);
  }
}

/** 今日战绩：按本地日历日过滤 matches.list() */
function todayRecord(): { w: number; l: number } {
  return todayRecordFrom(matches.list());
}

function syncTwitchBot(): void {
  try {
    if (!instancePresent(twitchBot)) {
      twitchBot = new TwitchBot(
        () => twitchDeckShare(tracker?.deckVM()),
        () => todayRecord(),
      );
      twitchBot.setStatusListener(() => broadcast());
    }
    const twitch = twitchBotSyncArgs(settings.all);
    twitchBot.sync(twitch.enabled, twitch.channel, twitch.oauth, twitch.nick);
  } catch (err) {
    console.warn('[twitch] syncTwitchBot', err);
  }
}

function overlayDeckJson() {
  return deckToOverlayJson(overlayDeckFromTracker(tracker));
}

function syncHttpOverlay(): void {
  try {
    if (!instancePresent(httpOverlay)) {
      let persistedToken = '';
      try {
        persistedToken = httpOverlayPersistedToken(
          httpOverlayTokenFileReadable(httpOverlayTokenFile) ? fs.readFileSync(httpOverlayTokenFile, 'utf8') : '',
        );
      } catch {
        persistedToken = '';
      }
      const candidate = new HttpOverlayServer(persistedToken);
      if (httpOverlayTokenNeedsPersist(httpOverlayTokenFile, persistedToken, candidate.accessToken)) {
        writeFileAtomic(httpOverlayTokenFile, httpOverlayTokenFileBody(candidate.accessToken));
      }
      // token 已成功持久化后才发布实例；失败时下次 sync 会重新尝试。
      httpOverlay = candidate;
    }
    if (!httpOverlayShouldListen(settings.all.httpOverlayEnabled)) {
      httpOverlay.stop();
      httpOverlayFailed = false;
      return;
    }
    const port = httpOverlayListenPort(settings.all.httpOverlayPort);
    httpOverlayFailed = false;
    httpOverlay.start(port, () => overlayDeckJson());
    // listen 是异步的：短暂轮询后把失败/URL 刷到状态页
    if (hasActiveTimer(httpOverlayReadyTimer)) clearTimeout(httpOverlayReadyTimer);
    httpOverlayReadyTimer = setTimeout(() => {
      httpOverlayReadyTimer = null;
      if (!serviceWorkStillWanted(isQuitting, settings.all.httpOverlayEnabled)) return;
      if (httpOverlayListenLooksFailed(httpOverlay?.failed, httpOverlay?.url)) {
        httpOverlayFailed = true;
        console.warn('[httpOverlay] port busy or listen failed:', port);
      } else {
        httpOverlayFailed = false;
      }
      broadcast();
    }, HTTP_OVERLAY_READY_POLL_MS);
  } catch (err) {
    httpOverlayFailed = true;
    console.warn('[httpOverlay] syncHttpOverlay', err);
  }
}

/** 停止云统计定时器并清空内存态 */
function stopCloudStats(): void {
  cloudRefreshGeneration++;
  if (hasActiveTimer(cloudStartupTimer)) {
    clearTimeout(cloudStartupTimer);
    cloudStartupTimer = null;
  }
  if (hasActiveTimer(cloudRefreshTimer)) {
    clearInterval(cloudRefreshTimer);
    cloudRefreshTimer = null;
  }
  if (hasActiveTimer(cloudDeckRefreshTimer)) {
    clearTimeout(cloudDeckRefreshTimer);
    cloudDeckRefreshTimer = null;
  }
  cloudBgHeroes = null;
  cloudArenaCards = null;
  cloudArenaUgCards = null;
  cloudArchetypes = null;
  cloudConstructedLoaded = false;
  cloudConstructedSelection = undefined;
  cloudConstructedDeckKey = '';
  cloudStatsUpdatedAt = undefined;
  cloudStatsFetchedAt = undefined;
}

function scheduleCloudStatsRetry(): void {
  if (!cloudRetryShouldSchedule(hasActiveTimer(cloudStartupTimer), cloudStatsShouldEnable(settings.all.cloudStatsEnabled))) return;
  cloudStartupTimer = setTimeout(() => {
    cloudStartupTimer = null;
    void refreshCloudStats();
  }, CLOUD_STATS_RETRY_MS);
  if (timerShouldUnref(cloudStartupTimer)) cloudStartupTimer.unref();
}

function constructedMulliganSlice(): ConstructedMulliganSlice {
  if (!instancePresent(tracker)) return {};
  return constructedMulliganSliceFrom(tracker.gameVM().coinPlay, tracker.oppVM().klass);
}

function scheduleConstructedDeckRefresh(deck: DeckVM | null): void {
  if (!cloudRefreshAllowed(settings.all.cloudStatsEnabled, cloudStats)) return;
  const key = buildConstructedRefreshKey(constructedDeckCardIds(deck?.cards), constructedMulliganSlice());
  if (constructedDeckKeyUnchanged(cloudConstructedDeckKey, key)) return;
  // 卡组变化立刻使旧异步请求和旧建议失效；500ms 仅合并新请求，不继续展示 A 卡组切片。
  cloudRefreshGeneration++;
  cloudConstructedDeckKey = key;
  cloudConstructedLoaded = false;
  cloudConstructedSelection = undefined;
  cloudStatsUpdatedAt = undefined;
  cloudStatsFetchedAt = undefined;
  metaStats.loadFromFiles(bundledDataFiles('meta-stats.json'));
  if (hasActiveTimer(cloudDeckRefreshTimer)) clearTimeout(cloudDeckRefreshTimer);
  cloudDeckRefreshTimer = setTimeout(() => {
    cloudDeckRefreshTimer = null;
    if (serviceWorkStillWanted(isQuitting, settings.all.cloudStatsEnabled)) void refreshCloudStats();
  }, CLOUD_DECK_REFRESH_MS);
  if (timerShouldUnref(cloudDeckRefreshTimer)) cloudDeckRefreshTimer.unref();
}

/** 拉取并注入 BG / 竞技场 / 原型云统计 */
async function refreshCloudStats(): Promise<void> {
  if (!cloudRefreshAllowed(settings.all.cloudStatsEnabled, cloudStats)) return;
  const generation = ++cloudRefreshGeneration;
  cloudStats.enabled = true;
  try {
    const currentDeck = instancePresent(tracker) ? tracker.deckVM() : null;
    const preferredCardIds = constructedDeckCardIds(currentDeck?.cards);
    const mulliganSlice = constructedMulliganSlice();
    cloudConstructedDeckKey = buildConstructedRefreshKey(preferredCardIds, mulliganSlice);
    let constructedSelection: CloudStatsService['constructedSelection'];
    let constructedSourceUpdatedAt: number | undefined;
    let constructedFetchedAt: number | undefined;
    const [bg, arena, arenaUg, archetypes] = await Promise.all([
      cloudStats.bgHeroStats(),
      cloudStats.arenaCardStats('arena'),
      cloudStats.arenaCardStats('underground'),
      cloudStats.constructedArchetypes(),
    ]);
    if (!cloudRefreshStillCurrent(settings.all.cloudStatsEnabled, generation, cloudRefreshGeneration)) return;
    // overview 已由 constructedArchetypes 写入缓存；复用它，避免冷缓存并发请求两次同一端点。
    const constructed = await cloudStats.getConstructedCardStats(
      preferredCardIds,
      (selection, timestamps) => {
        constructedSelection = selection;
        constructedSourceUpdatedAt = timestamps?.sourceUpdatedAt;
        constructedFetchedAt = timestamps?.fetchedAt;
      },
      mulliganSlice,
    );
    if (!cloudRefreshStillCurrent(settings.all.cloudStatsEnabled, generation, cloudRefreshGeneration)) return;
    const hasConstructed = constructedStatsNonEmpty(constructed);
    const sizes = {
      bg: cloudMapSize(bg),
      arena: cloudMapSize(arena),
      arenaUg: cloudMapSize(arenaUg),
      archetypes: cloudMapSize(archetypes),
      constructed: hasConstructed,
    };
    if (!cloudFetchHasAny(sizes)) {
      // 全失败不得伪报“刚更新”；短退避重试，而不是等待下一个 12h 周期。
      scheduleCloudStatsRetry();
      broadcast();
      return;
    }
    cloudBgHeroes = cloudKeepIfNonEmpty(bg, cloudBgHeroes);
    cloudArenaCards = cloudKeepIfNonEmpty(arena, cloudArenaCards);
    cloudArenaUgCards = cloudKeepIfNonEmpty(arenaUg, cloudArenaUgCards);
    if (arenaCloudShouldBumpRevision(cloudMapSize(arena), cloudMapSize(arenaUg))) arenaRevision++;
    cloudArchetypes = cloudKeepIfNonEmpty(archetypes, cloudArchetypes);
    if (constructedStatsNonEmpty(constructed)) {
      // 仅有有效新数据时重载本地再合并；部分网络失败保留上次有效 meta。
      metaStats.loadFromFiles(bundledDataFiles('meta-stats.json'));
      metaStats.mergeExternal(constructed);
      cloudConstructedLoaded = true;
      cloudConstructedSelection = constructedSelection;
      cloudStatsUpdatedAt = constructedSourceUpdatedAt;
      cloudStatsFetchedAt = constructedFetchedAt;
    }
    if (cloudFetchIncomplete(sizes)) {
      scheduleCloudStatsRetry();
    }
    broadcast();
  } catch {
    if (!generationStillCurrent(generation, cloudRefreshGeneration)) return;
    /* 静默：网络失败不影响主流程 */
  }
}

/**
 * 设置开关驱动：开启后立即预热（smoke 无延迟），并每 12h 刷新；关闭则清空。
 */
function syncCloudStats(): void {
  stopCloudStats();
  if (!cloudServicePresent(cloudStats)) return;
  cloudStats.configureSlice(cloudSliceFromSettings(settings.all));
  if (!cloudStatsShouldEnable(settings.all.cloudStatsEnabled)) {
    cloudStats.enabled = false;
    // 关闭时恢复纯本地 meta
    if (instancePresent(metaStats)) {
      metaStats.loadFromFiles(bundledDataFiles('meta-stats.json'));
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
  if (!instancePresent(memoryReader)) {
    memoryReader = new MemoryReaderService({ allowBuildSidecar: !app.isPackaged });
    memoryReader.onChange = () => broadcast();
  }
  memoryReader.setEnabled(settingEnabled(settings.all.memoryReaderEnabled));
}

function readAppVersion(): string {
  try {
    return readPackageVersion(fs.readFileSync(path.join(app.getAppPath(), 'package.json'), 'utf8'));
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
  const accel = overlayHotkeyAccel(settings.all.hotkeyToggleOverlay);
  if (!overlayHotkeyShouldRegister(accel)) return;
  try {
    const ok = globalShortcut.register(accel, () => {
      settings.set({ overlayEnabled: !settings.all.overlayEnabled });
      broadcast();
    });
    if (overlayHotkeyRegisterFailed(ok)) console.warn('[hotkey] register failed:', accel);
  } catch (err) {
    console.warn('[hotkey] register error:', accel, err);
  }
}

function showMainWindow(): void {
  if (!windowIsOpen(mainWin)) return;
  if (mainWindowNeedsRestore(mainWin.isMinimized())) mainWin.restore();
  mainWin.show();
  mainWin.focus();
}

function createTray(): void {
  if (instancePresent(tray)) return;
  const icon = nativeImage.createFromDataURL(TRAY_ICON_DATA_URL);
  tray = new Tray(trayIconNeedsEmptyFallback(icon.isEmpty()) ? nativeImage.createEmpty() : icon);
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
  if (!instancePresent(tray)) return;
  tray.destroy();
  tray = null;
}

function syncTray(): void {
  if (trayShouldCreate(settings.all.minimizeToTray)) {
    createTray();
  } else {
    destroyTray();
    if (trayDisabledShouldRevealMain(windowIsOpen(mainWin), windowIsVisible(mainWin?.isVisible()), SMOKE)) {
      mainWin?.show();
    }
  }
}

function applyAutoLaunch(): void {
  try {
    app.setLoginItemSettings(autoLaunchLoginSettings(settingEnabled(settings.all.autoLaunch), process.env.PORTABLE_EXECUTABLE_FILE));
  } catch (err) {
    console.warn('[autoLaunch]', err);
  }
}

function pollClipboard(): void {
  try {
    const text = clipboard.readText();
    const result = clipboardDeckIfChanged(text, lastClipboardText, tracker?.deckVM()?.code);
    lastClipboardText = result.lastText;
    if (!clipboardDeckShouldNotify(result.notify)) return;
    if (windowIsOpen(mainWin)) {
      mainWin.webContents.send('clipboard-deck', result.notify);
    }
  } catch {
    /* 剪贴板读取失败静默忽略 */
  }
}

/** 托盘隐藏且炉石未运行时降频；窗口重新显示时立即扫一次，避免漏掉卡组码 */
function clipboardPollMs(): number {
  const hiddenToTray = clipboardHiddenToTray(
    settingEnabled(settings?.all.minimizeToTray),
    windowIsOpen(mainWin),
    windowIsVisible(mainWin?.isVisible()),
  );
  return clipboardPollIntervalMs(hiddenToTray, hsProcessRunning);
}

function syncClipboardWatch(): void {
  if (!clipboardWatchEnabled(settings?.all.clipboardWatch)) {
    if (hasActiveTimer(clipboardTimer)) {
      clearInterval(clipboardTimer);
      clipboardTimer = null;
    }
    clipboardPollInterval = 0;
    return;
  }
  const ms = clipboardPollMs();
  if (clipboardPollIntervalUnchanged(hasActiveTimer(clipboardTimer), clipboardPollInterval, ms)) return;
  if (hasActiveTimer(clipboardTimer)) clearInterval(clipboardTimer);
  clipboardPollInterval = ms;
  clipboardTimer = setInterval(pollClipboard, ms);
}

async function checkForUpdates(): Promise<void> {
  const url = githubReleasesLatestUrl(UPDATE_REPO);
  if (!updateCheckAllowed(url, settings.all.checkUpdates)) return;
  try {
    const res = await fetch(url, {
      headers: githubReleasesFetchHeaders(),
    });
    if (!githubReleaseFetchOk(res.ok)) return;
    const ver = newerReleaseTag(githubReleaseTagName(await res.json()), readAppVersion());
    if (!githubReleaseShouldNotify(ver)) return;
    console.log(`[update] new version available: ${ver} (current ${readAppVersion()})`);
    updateAvailable = ver;
    broadcast();
  } catch {
    /* 更新检查失败静默 */
  }
}

function scheduleUpdateCheck(): void {
  if (!updateCheckShouldSchedule(settings.all.checkUpdates, updateCheckScheduled)) return;
  updateCheckScheduled = true;
  if (hasActiveTimer(updateCheckTimer)) clearTimeout(updateCheckTimer);
  updateCheckTimer = setTimeout(() => {
    updateCheckTimer = null;
    updateCheckScheduled = false;
    void checkForUpdates();
  }, UPDATE_CHECK_DELAY_MS);
}

function arenaCloudMaps(): {
  normal: Map<string, ArenaCardCloudStat> | null;
  underground: Map<string, ArenaCardCloudStat> | null;
} {
  return { normal: cloudArenaCards, underground: cloudArenaUgCards };
}

function arenaCloudMapForRun(run?: { mode?: 'normal' | 'underground' }): {
  map: Map<string, ArenaCardCloudStat> | null;
  statsMode?: 'normal' | 'underground';
} {
  return pickArenaCloudMap(run?.mode, arenaCloudMaps(), { fallbackWhenUnknown: true });
}

function buildArenaOffer(): ArenaOfferVM | undefined {
  const cardIds = parseArenaDraftChoices(memoryReader?.current.arenaChoices);
  if (!arenaOfferCanBuild(cardIds, cardsDb)) return undefined;
  const run = arenaStore?.current();
  const active = arenaActiveDraftRun(run);
  const { map, statsMode } = arenaCloudMapForRun(active);
  const picked = arenaPickedCardIds(active?.picks);
  return {
    cards: scoreArenaOffer({
      cardIds,
      pickedCardIds: picked,
      stats: arenaCloudStatsOrEmpty(map),
      lookup: (id) => arenaOfferLookupFromCard(cardsDb.get(id)),
    }),
    source: 'memory',
    ...arenaStatsModeField(statsMode),
  };
}

function overlayShouldShow(): boolean {
  const s = settings.all;
  const game = tracker.gameVM();
  const scene = overlaySceneFlags(
    tracker.scene,
    arenaHasDraftChoices(memoryReader?.current.arenaChoices),
  );
  return overlayShouldShowPolicy({
    overlayEnabled: s.overlayEnabled,
    overlayPreview: s.overlayPreview,
    hideWhenHsExited: hideOverlayWhenHsExited(process.platform, hsProcessRunning),
    inGame: game.inGame,
    ...scene,
  });
}

function applyWindowVisibility(win: BrowserWindow, shouldShow: boolean): void {
  const action = windowVisibilityAction(shouldShow, win.isVisible());
  if (windowVisibilityShouldShow(action)) win.showInactive();
  else if (windowVisibilityShouldHide(action)) win.hide();
}

function updateOverlayVisibility(): void {
  // 独立面板窗口：同步显隐
  const show = overlayShouldShow();
  for (const w of [extraDeckWin, extraOppWin]) {
    if (!windowIsOpen(w)) continue;
    applyWindowVisibility(w, show);
  }
  if (!windowIsOpen(overlayWin)) return;
  // 双屏独立面板与全屏 overlay 互斥——唯主播模式例外：遮罩贴片只能画在全屏
  // overlay 上，此时保持其可见（renderer 在该场景只渲染遮罩、隐藏其他面板）。
  // show 已含 overlayEnabled 判定；穿透/点击逻辑（applyOverlayIgnore）不变。
  const overlayShow = fullscreenOverlayShouldShow({
    extraWindows: settings.all.extraWindows,
    streamerMode: settings.all.streamerMode,
    overlayShouldShow: show,
  });
  applyWindowVisibility(overlayWin, overlayShow);
}

function applyOverlayIgnore(ignore: boolean): void {
  if (!windowIsOpen(overlayWin)) return;
  const finalIgnore = overlayClickThroughIgnore(settings.all.clickThroughLocked, ignore);
  if (overlayIgnoreUnchanged(finalIgnore, overlayIgnoring)) return;
  overlayIgnoring = finalIgnore;
  overlayWin.setIgnoreMouseEvents(finalIgnore, overlayIgnoreMouseOpts());
}

/**
 * 窗口硬约束：拒绝渲染层新开窗口；拒绝一切整页导航。
 * 初始 loadFile 不触发 will-navigate，应用内也无任何合法整页跳转，
 * 因此一律 preventDefault——比"放行 file:"更严格（file://UNC、任意本地
 * HTML 均可携带同 session 的 preload 权限，不能放行）。
 */
function hardenWindow(win: BrowserWindow): void {
  win.webContents.setWindowOpenHandler(() => windowOpenHandlerDeny());
  win.webContents.on('will-navigate', (e) => {
    e.preventDefault();
  });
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
    webPreferences: rendererWebPreferences(path.join(__dirname, 'preload.js'), app.isPackaged),
  });
  hardenWindow(mainWin);
  mainWin.loadFile(path.join(__dirname, '../renderer/index.html'));
  attachRendererSync(mainWin);
  mainWin.once('ready-to-show', () => {
    if (mainWindowReadyShouldShow(SMOKE)) mainWin?.show();
  });
  // 托盘显隐时调整剪贴板轮询；显示时立即扫一次以免漏卡组码
  mainWin.on('show', () => {
    if (clipboardWatchEnabled(settings.all.clipboardWatch)) pollClipboard();
    syncClipboardWatch();
  });
  mainWin.on('hide', () => {
    syncClipboardWatch();
  });
  // 开发环境：F12 开关 DevTools。打包后 webPreferences.devTools=false，
  // 默认菜单也已移除，Ctrl+Shift+I / F12 均无效。
  if (devToolsToggleShouldBind(app.isPackaged)) {
    mainWin.webContents.on('before-input-event', (_e, input) => {
      if (isDevToolsToggleKey(input)) {
        mainWin?.webContents.toggleDevTools();
      }
    });
  }
  // 获得焦点时停止任务栏闪烁
  mainWin.on('focus', () => {
    mainWin?.flashFrame(false);
  });
  // 托盘模式下关闭改为隐藏
  mainWin.on('close', (e) => {
    if (mainWindowCloseShouldHide(isQuitting, settings.all.minimizeToTray)) {
      e.preventDefault();
      mainWin?.hide();
    }
  });
  mainWin.on('closed', () => {
    mainWin = null;
    if (windowIsOpen(overlayWin)) overlayWin.destroy();
    overlayWin = null;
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
    webPreferences: rendererWebPreferences(path.join(__dirname, 'preload-overlay.js'), app.isPackaged),
  });
  hardenWindow(overlayWin);
  overlayWin.setAlwaysOnTop(true, OVERLAY_ALWAYS_ON_TOP_LEVEL);
  overlayWin.setIgnoreMouseEvents(true, overlayIgnoreMouseOpts());
  overlayIgnoring = true;
  overlayWin.loadFile(path.join(__dirname, '../renderer/overlay.html'));
  attachRendererSync(overlayWin);
  overlayWin.on('closed', () => {
    overlayWin = null;
  });
}

function applyOverlayDisplayForPoint(point: { x: number; y: number }): void {
  if (!windowIsOpen(overlayWin)) return;
  const wa = screen.getDisplayNearestPoint(point).workArea;
  const current = overlayWin.getBounds();
  if (overlayBoundsNeedFit(overlayBoundsMatchWorkArea(current, wa))) {
    overlayWin.setBounds(wa, false);
  }
}

/** 获取炉石主窗口中心，用其所在 display 的 workArea 承载覆盖层（多屏/DPI 热插拔安全）。 */
function syncOverlayToHearthstoneDisplay(): void {
  if (!overlayDisplaySyncAllowed(process.platform, hsBoundsCheckInFlight, isQuitting)) return;
  hsBoundsCheckInFlight = true;
  const powershell = powershellExePath(process.env.SystemRoot);
  const script =
    '$sig=\'using System; using System.Runtime.InteropServices; public static class HMWin { ' +
    '[StructLayout(LayoutKind.Sequential)] public struct RECT { public int L,T,R,B; } ' +
    '[DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r); }\';' +
    'Add-Type -TypeDefinition $sig -ErrorAction SilentlyContinue;' +
    '$p=Get-Process Hearthstone -ErrorAction SilentlyContinue | Where-Object {$_.MainWindowHandle -ne 0} | Select-Object -First 1;' +
    'if($p){$r=New-Object HMWin+RECT;if([HMWin]::GetWindowRect($p.MainWindowHandle,[ref]$r)){' +
    '@{x=[int](($r.L+$r.R)/2);y=[int](($r.T+$r.B)/2)}|ConvertTo-Json -Compress}}';
  execFile(
    powershell,
    ['-NoLogo', '-NoProfile', '-NonInteractive', '-Command', script],
    { windowsHide: true, timeout: HS_POWERSHELL_TIMEOUT_MS },
    (error, stdout) => {
      hsBoundsCheckInFlight = false;
      if (!overlayHsCenterCallbackOk(error, isQuitting)) return;
      try {
        const center = parseHsWindowCenter(String(stdout));
        if (!hsWindowCenterKnown(center)) return;
        hsWindowCenter = center;
        applyOverlayDisplayForPoint(hsWindowCenter);
      } catch {
        /* 无可见主窗口时保留上次 display */
      }
    },
  );
}

/** 从设置恢复独立窗口 bounds；x=-1 时相对主屏工作区居中并加横向偏移 */
function resolveExtraBounds(
  saved: { x: number; y: number; w: number; h: number },
  offsetX: number,
): { x: number; y: number; width: number; height: number } {
  const { width: requestedWidth, height: requestedHeight } = extraPanelRequestedSize(saved);
  const wa = extraPanelSavedIsSentinel(saved)
    ? screen.getPrimaryDisplay().workArea
    : screen.getDisplayMatching({
        x: saved.x,
        y: saved.y,
        width: requestedWidth,
        height: requestedHeight,
      }).workArea;
  return resolveExtraPanelBounds(saved, offsetX, wa);
}

function createExtraPanelWindow(panel: 'deck' | 'opp'): BrowserWindow {
  const boundsKey = extraPanelBoundsSettingKey(panel);
  const b = resolveExtraBounds(settings.all[boundsKey], extraPanelOffsetX(panel));
  const win = new BrowserWindow({
    x: b.x,
    y: b.y,
    width: b.width,
    height: b.height,
    minWidth: EXTRA_WIN_MIN_WIDTH,
    minHeight: EXTRA_WIN_MIN_HEIGHT,
    frame: false,
    alwaysOnTop: true,
    skipTaskbar: false,
    resizable: true,
    backgroundColor: '#131120',
    show: false,
    title: i18n.t(extraPanelTitleKey(panel), extraPanelTitleFallback(panel)),
    webPreferences: rendererWebPreferences(path.join(__dirname, 'preload-overlay.js'), app.isPackaged),
  });
  hardenWindow(win);
  win.setAlwaysOnTop(true, OVERLAY_ALWAYS_ON_TOP_LEVEL);
  win.loadFile(path.join(__dirname, '../renderer/overlay.html'), {
    search: extraPanelSearch(panel),
  });

  // move/resize 防抖写回设置
  let saveTimer: ReturnType<typeof setTimeout> | null = null;
  const scheduleSaveBounds = () => {
    if (hasActiveTimer(saveTimer)) clearTimeout(saveTimer);
    saveTimer = setTimeout(() => {
      saveTimer = null;
      if (!windowIsOpen(win)) return;
      const bounds = win.getBounds();
      settings.set({
        [boundsKey]: extraPanelBoundsPatch(bounds),
      });
    }, EXTRA_PANEL_BOUNDS_SAVE_MS);
  };
  win.on('move', scheduleSaveBounds);
  win.on('resize', scheduleSaveBounds);
  win.on('close', () => {
    if (hasActiveTimer(saveTimer)) {
      clearTimeout(saveTimer);
      saveTimer = null;
    }
    const bounds = win.getBounds();
    settings.set({
      [boundsKey]: extraPanelBoundsPatch(bounds),
    });
  });
  attachRendererSync(win);
  // 关闭其一不退出应用；仅清空引用
  win.on('closed', () => {
    if (hasActiveTimer(saveTimer)) {
      clearTimeout(saveTimer);
      saveTimer = null;
    }
    if (extraPanelIsDeck(panel)) extraDeckWin = null;
    else extraOppWin = null;
    broadcast();
  });
  return win;
}

function destroyExtraWindows(): void {
  const windows: Array<[BrowserWindow | null, 'deck' | 'opp']> = [
    [extraDeckWin, 'deck'],
    [extraOppWin, 'opp'],
  ];
  for (const [w, panel] of windows) {
    if (windowIsOpen(w)) {
      try {
        const bounds = w.getBounds();
        settings.set({
          [extraPanelBoundsSettingKey(panel)]: extraPanelBoundsPatch(bounds),
        });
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
  if (extraWindowsShouldClose(settings.all.extraWindows)) {
    destroyExtraWindows();
  } else {
    if (extraPanelNeedsCreate(windowIsOpen(extraDeckWin))) {
      extraDeckWin = createExtraPanelWindow('deck');
    }
    if (extraPanelNeedsCreate(windowIsOpen(extraOppWin))) {
      extraOppWin = createExtraPanelWindow('opp');
    }
  }
  updateOverlayVisibility();
}

function checkHsProcess(): void {
  if (!hsProcessCheckAllowed(process.platform, isQuitting, hsProcessCheckInFlight)) return;
  hsProcessCheckInFlight = true;
  try {
    const tasklist = tasklistExePath(process.env.SystemRoot);
    execFile(
      tasklist,
      ['/FI', 'IMAGENAME eq Hearthstone.exe', '/NH'],
      { windowsHide: true, timeout: HS_TASKLIST_TIMEOUT_MS },
      (error, stdout) => {
      hsProcessCheckInFlight = false;
      if (processIsQuitting(isQuitting)) return;
      try {
        if (hsProcessExecFailed(error)) {
          console.warn('[hs] tasklist failed; retaining last known process state', error.message);
          if (hsProcessErrorShouldAnnounce(hsProcessDetectionError)) {
            hsProcessDetectionError = true;
            broadcast();
          }
          return;
        }
        const hadDetectionError = hsProcessDetectionError;
        hsProcessDetectionError = false;
        const running = hsProcessListedInTasklist(stdoutOrEmpty(stdout));
        if (hsProcessStateShouldBroadcast(running, hsProcessRunning, hadDetectionError)) {
          const wasRunning = hsProcessRunning;
          hsProcessRunning = running;
          if (hsProcessJustExited(wasRunning, running)) {
            obsAwaitingFreshGameState = true;
            if (hasActiveTimer(obsStopTimer)) {
              clearTimeout(obsStopTimer);
              obsStopTimer = null;
            }
            obsClient?.stopRecord();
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
    hsProcessCheckInFlight = false;
    console.warn('[hs] checkHsProcess exec', err);
  }
}

function registerIpc(): void {
  ipcMain.handle('get-state', () => buildState());
  ipcMain.on('renderer-ready', (event) => {
    if (smokeShouldNoteRenderer(SMOKE)) noteSmokeRendererReady(event.sender);
  });

  ipcMain.handle('set-lang', async (_e, lang: unknown) => {
    // 白名单归一化：非法值回退默认语言，不抛异常、不拼路径
    const safe = normalizeLang(lang);
    settings.set({ lang: safe });
    i18n.load(safe);
    // 语言变更后重建托盘菜单文案
    if (instancePresent(tray)) {
      destroyTray();
      createTray();
    }
    broadcast();
    void cardsDb.load(CardsDb.localeOf(safe)).then(() => broadcast());
  });

  ipcMain.handle('set-setting', (_e, rawPatch: Record<string, unknown>) => {
    const patch = sanitizeSettingsPatch(rawPatch);
    if (settingsPatchEmpty(patch)) return ipcInvalid();
    try {
      const prevHotkey = settings.all.hotkeyToggleOverlay;
      settings.set(patch);
      if (settingsPatchHasKey(patch, 'clickThroughLocked')) {
        overlayIgnoring = overlayIgnoringForceRefreshSeed(settingEnabled(patch.clickThroughLocked));
        applyOverlayIgnore(true);
      }
      if (settingsPatchHotkeyChanged(patch, prevHotkey)) {
        registerOverlayHotkey();
      }
      if (settingsPatchHasKey(patch, 'minimizeToTray')) syncTray();
      if (settingsPatchHasKey(patch, 'autoLaunch')) applyAutoLaunch();
      if (settingsPatchHasKey(patch, 'clipboardWatch')) syncClipboardWatch();
      if (settingsPatchShouldScheduleUpdates(patch)) scheduleUpdateCheck();
      if (settingsPatchHasKey(patch, 'extraWindows')) syncExtraWindows();
      if (settingsPatchHasAny(patch, SETTINGS_OBS_SYNC_KEYS)) syncObsClient();
      if (settingsPatchHasAny(patch, SETTINGS_TWITCH_SYNC_KEYS)) {
        syncTwitchBot();
      }
      if (settingsPatchHasAny(patch, SETTINGS_HTTP_OVERLAY_SYNC_KEYS)) syncHttpOverlay();
      if (settingsPatchHasAny(patch, SETTINGS_CLOUD_SYNC_KEYS)) {
        syncCloudStats();
      }
      if (settingsPatchHasKey(patch, 'memoryReaderEnabled')) syncMemoryReader();
      if (settingsPatchStreamerFlush(patch)) {
        // 隐私边界不走 80ms 合并：同步向 overlay/独立窗口推送已脱敏快照。
        if (hasActiveTimer(broadcastTimer)) {
          clearTimeout(broadcastTimer);
          broadcastTimer = null;
        }
        flushState(buildState());
        updateOverlayVisibility();
      } else {
        broadcast();
      }
      return ipcOk();
    } catch (error) {
      console.warn('[settings] save failed', error);
      return ipcWrite();
    }
  });

  ipcMain.handle('import-deck', (_e, text: unknown) => {
    const err = tracker.importDeck(parseDeckText(text));
    return ipcImportResult(err);
  });

  ipcMain.handle('clear-deck', () => {
    tracker.clearManualDeck();
  });

  ipcMain.handle('import-opp-deck', (_e, text: unknown) => {
    const err = tracker.importOpponentDeck(parseDeckText(text));
    return ipcImportResult(err);
  });

  ipcMain.handle('clear-opp-deck', () => {
    tracker.clearOpponentDeck();
  });

  ipcMain.handle('refresh-cards', async () => {
    // 后台同步刷新衍生卡关系（官网卡牌库 API；失败保留旧数据）
    void cardsDb
      .refreshRelated(relatedCardsJsonPaths(app.getPath('userData'), app.getAppPath())[0])
      .then(() => broadcast());
    await cardsDb.load(CardsDb.localeOf(settings.all.lang), true);
    // 重新加载本地 meta 表现（用户目录优先）
    metaStats.loadFromFiles(bundledDataFiles('meta-stats.json'));
    broadcast();
  });

  ipcMain.handle('get-match-page', (_e, raw?: unknown) => {
    const query = parseMatchPageQuery(raw);
    const page = matches.page(query.offset, query.limit, matchPageFilterOf(query));
    const visibleRecords = visibleMatchRecords(
      page.records,
      settings.all.streamerMode,
      streamerMaskLabels().opponent,
    );
    return matchPagePayload(page, visibleRecords, matchRecordKey);
  });
  ipcMain.handle('get-match-summary', (_e, raw?: unknown) => matches.summary(parseMatchFilter(raw)));

  /** 竞技场轮抽列表（倒序）+ 关联 GT_ARENA / GT_UNDERGROUND_ARENA 战绩 W/L */
  ipcMain.handle('get-arena-runs', () => {
    const runs = sortArenaRunsChronologically(arenaStore.list());
    const arenaMatches = arenaMatchesOf(matches.list());
    const out = runs.map((run, i) => {
      const nextStart = arenaRunNextStartTs(runs[i + 1]);
      const { wins, losses, observedMode } = arenaRunWindowRecord(
        run.startTs,
        nextStart,
        run.mode,
        arenaMatches,
      );
      const heroName = arenaHeroDisplayName(run.heroCardId, (id) => cardsDb.get(id));
      // 普通/地下竞技场口径不可互相回退；缺对应数据时明确无统计。
      const cloudMap = arenaListCloudMap(run.done, observedMode, arenaCloudMaps());
      const withWr = (cardId: string, name: string, cost: number) =>
        withArenaCloudWr(cardId, name, cost, cloudMap);
      // 有权威牌集快照（OnChoicesAndContents/重抽后）时优先展示；否则用选牌历史
      const picks = arenaRunPickRows({
        picks: run.picks,
        deck: run.deck,
        rowOf: (cardId, nameHint) => {
          const c = cardsDb.get(cardId);
          return withWr(cardId, arenaPickDisplayName(nameHint, c?.name, cardId), arenaCardCost(c?.cost));
        },
      });
      // 进行中 run 附带职业+中立高胜率参考；云端 Map 缺失则不带 refCards（前端空态）
      const runClass = arenaRunHeroClass(run.heroCardId, (id) => cardsDb.get(id));
      const refCards = arenaRunRefCards(run.done, cloudMap, runClass, (map, klass) =>
        topArenaCardsForClass(map, (id) => cardsDb.get(id), klass),
      );
      const offer = arenaCurrentOffer(run.done, run.id, arenaStore.current()?.id, () => buildArenaOffer());
      return {
        ...run,
        heroName,
        picks,
        wins,
        losses,
        ...arenaRunListExtras({
          cloudMap,
          observedMode,
          refCards,
          offer,
        }),
      };
    });
    return arenaRunsNewestFirst(out);
  });

  ipcMain.handle('set-arena-mode', (_e, raw: unknown) => {
    const parsed = parseArenaModePayload(raw);
    if (!ipcPayloadParsed(parsed)) return false;
    const changed = arenaStore.setRunMode(parsed.runId, parsed.mode);
    if (arenaModeDidChange(changed)) {
      arenaRevision++;
      broadcast();
    }
    return changed;
  });

  ipcMain.handle('set-match-note', (_e, payload: unknown) => {
    const parsed = parseMatchNotePayload(payload);
    if (!ipcPayloadParsed(parsed)) return false;
    return matches.setNote(parsed.key, parsed.note);
  });

  ipcMain.handle('deck-lib-list', () => deckLib.list());

  /** 卡组分析：解码卡组码后计算曲线/类型/尘/符文；失败返回 null */
  ipcMain.handle('analyze-deck', (_e, code: unknown) => {
    try {
      const raw = parseDeckText(code);
      const extracted = preferredDeckstringOrNull(raw);
      if (!ipcNonEmpty(extracted)) return null;
      const def = decodeDeckstring(extracted);
      return analyzeDeck(def, cardsDb);
    } catch {
      return null;
    }
  });

  ipcMain.handle('deck-lib-save', (_e, payload: unknown) => {
    try {
      const parsed = parseDeckLibSave(payload);
      if (!ipcPayloadParsed(parsed)) return ipcBadCode();
      const code = extractDeckstring(parsed.code);
      if (!ipcNonEmpty(code)) return ipcBadCode();
      const def = decodeDeckstring(code);
      const hero = def.heroes[0];
      const klass = deckHeroClassFromDbf(hero, (dbf) => cardsDb.getByDbf(dbf));
      deckLib.save({
        name: deckLibDisplayName(parsed.name, new Date().toLocaleString()),
        code,
        klass,
        tags: parsed.tags,
        notes: parsed.notes,
      });
      return ipcOk();
    } catch (err) {
      return ipcErr(ipcCaughtError(err));
    }
  });

  ipcMain.handle('deck-lib-update', (_e, payload: unknown) => {
    try {
      const parsed = parseDeckLibUpdate(payload);
      if (!ipcPayloadParsed(parsed)) return ipcNotFound();
      const updated = deckLib.update(parsed.id, parsed.patch);
      return ipcOkOrNotFound(updated);
    } catch {
      return ipcWrite();
    }
  });

  ipcMain.handle('deck-lib-delete', (_e, id: unknown) => {
    try {
      return ipcOkFlag(deckLib.remove(parseCardId(id)));
    } catch {
      return ipcWrite();
    }
  });

  ipcMain.handle('deck-lib-save-current', () => {
    try {
      const deck = tracker.deckVM();
      if (!ipcHasDeckCode(deck)) return ipcNoDeck();
      const code = preferredDeckstring(deck.code);
      let klass = tracker.gameVM().myClass;
      if (!ipcNonEmpty(klass)) {
        try {
          const hero = decodeDeckstring(code).heroes[0];
          klass = deckHeroClassFromDbf(hero, (dbf) => cardsDb.getByDbf(dbf));
        } catch {
          /* 解码失败时仍保存卡组，仅职业为空 */
        }
      }
      deckLib.save({
        name: deckLibDisplayName(deck.name, new Date().toLocaleString()),
        code,
        klass,
      });
      return ipcOk();
    } catch (err) {
      return ipcErr(ipcCaughtError(err));
    }
  });

  ipcMain.handle('overlay-set-ignore', (_e, ignore: boolean) => {
    applyOverlayIgnore(parseOverlayIgnore(ignore));
  });

  ipcMain.handle('open-logs-dir', () => {
    // 优先 watcher 已定位的日志目录；否则回退炉石安装目录下的 Logs 子目录（而非炉石根目录）
    const dir = resolveHsLogsDir(watcher?.logsDir, resolveHsDir(), (p) => fs.existsSync(p));
    if (hsLogsDirKnown(dir)) {
      void shell.openPath(dir);
      return ipcOpenDirResult(true);
    }
    if (windowIsOpen(mainWin)) {
      void dialog.showMessageBox(mainWin, {
        type: 'info',
        message: i18n.t('hs.logsDirMissing', '未找到炉石日志目录（Logs）。请先启动一次炉石传说。'),
      });
    }
    return ipcOpenDirResult(false);
  });

  ipcMain.handle('get-card-details', async (_e, cardId: unknown, premium?: unknown) => {
    const id = parseCardId(cardId);
    const quality = parsePremium(premium);
    const card = cardsDb.get(id);
    const rel = cardsDb.relatedGroupsOf(id);
    // 金色卡：尝试取官网的金色卡图（带缓存，失败静默回退普通图）
    let goldImage: string | undefined;
    if (officialGoldImageShouldFetch(card, quality)) {
      const imgs = await officialImages(card.dbfId, card.name, settings.all.lang);
      goldImage = imgs?.imageGold;
    }
    const dyn = tracker.dynamicRelated(id);
    return cardDetailsPayload({
      card,
      parents: rel.parents,
      related: rel.tokens,
      goldImage,
      dynamic: cardDetailsDynamic(dyn),
    });
  });

  ipcMain.handle('toggle-secret', (_e, cardId: unknown) => {
    const id = parseCardId(cardId);
    if (!ipcNonEmpty(id)) return;
    tracker.toggleSecret(id);
  });

  /**
   * OBS 浏览器源完整地址（含随机 token）。有意不进 buildState 广播（token 会
   * 流向悬浮层窗口与状态截图），仅主窗口 preload 暴露、用户点击复制时按需获取。
   * 未启用 / 启动失败 / 尚未监听时返回 null。
   */
  ipcMain.handle('get-http-overlay-url', () => {
    return httpOverlayUrlIfReady(
      settings.all.httpOverlayEnabled,
      httpOverlayFailed,
      httpOverlay?.url,
    );
  });
  ipcMain.handle('rotate-http-overlay-token', () => {
    if (!httpOverlayCanRotate(httpOverlay, httpOverlayTokenFile)) return ipcUnavailable();
    const previousToken = httpOverlay.accessToken;
    try {
      const token = httpOverlay.rotateToken();
      writeFileAtomic(httpOverlayTokenFile, httpOverlayTokenFileBody(token));
      broadcast();
      return httpOverlayRotateOk(httpOverlay.url);
    } catch {
      httpOverlay.rotateToken(previousToken);
      return ipcWrite();
    }
  });

  /** 战棋本地战斗模拟（悬浮层「重摆」重跑；pro 优先，失败回退 basic） */
  ipcMain.handle('simulate-bg-battle', async (_e, payload: unknown) => {
      const parsed = parseSimBattlePayload(payload);
      const { mine, opp, myTier, oppTier, iterations, myHealth, oppHealth, currentTurn, numberOfPlayersAlive } =
        parsed;
      const damageCap = getBgDamageCap(currentTurn, numberOfPlayersAlive, false);
      const damageCapKnown = simDamageCapKnown(damageCap);
      const knownHealth = simKnownHealth({ damageCapKnown, myHealth, oppHealth });
      try {
        const pro = simProAllowed(mine, opp)
          ? await Promise.race([
              simulateBattlePro(
                mine,
                opp,
                {
                  myHero: parsed.myHero,
                  oppHero: parsed.oppHero,
                  myTier,
                  oppTier,
                  myHealth,
                  oppHealth,
                  currentTurn,
                  numberOfPlayersAlive,
                  damageCapKnown,
                },
                iterations,
              ),
              new Promise<null>((resolve) => {
                const timer = setTimeout(() => resolve(null), BG_SIM_PRO_TIMEOUT_MS);
                if (timerShouldUnref(timer)) timer.unref();
              }),
            ])
          : null;
        if (simProResultReady(pro)) {
          return summarizeSimResult(pro, knownHealth);
        }
      } catch (e) {
        console.warn('[simulate-bg-battle] pro failed', e);
      }
      const r = simulateBattle(mine, opp, myTier, oppTier, iterations, undefined, {
        myHealth,
        oppHealth,
        damageCapKnown,
        damageCap,
      });
      return summarizeSimResult(r, knownHealth);
  });

  // 注意：CSV 导出**有意不做**主播模式脱敏——这是用户主动发起的本地数据导出，
  // 语义是"完整个人存档"，与屏幕/直播采集的展示口径（buildState/get-matches 已脱敏）不同。
  ipcMain.handle('export-matches-csv', async () => {
    try {
      const opts = matchesCsvSaveDialogOpts();
      const dialogParent = nativeDialogParent(mainWin);
      const res = dialogParent
        ? await dialog.showSaveDialog(dialogParent, opts)
        : await dialog.showSaveDialog(opts);
      const filePath = saveDialogFilePath(res);
      if (!ipcNonEmpty(filePath)) return ipcCanceled();
      writeFileAtomic(filePath, matchesToCsv(matches.list()));
      return ipcSavedPath(filePath);
    } catch (err) {
      console.warn('[export] csv', err);
      return ipcWrite();
    }
  });

  // 备份原样保留真实对手名；settings 密钥仍是 safeStorage 密文，跨机器恢复需重新输入。
  ipcMain.handle('backup-data', async () => {
    let tempDir = '';
    const copied: string[] = [];
    try {
      const opts = backupOpenDialogOpts();
      const dialogParent = nativeDialogParent(mainWin);
      const res = dialogParent
        ? await dialog.showOpenDialog(dialogParent, opts)
        : await dialog.showOpenDialog(opts);
      const parent = openDialogDir(res);
      if (!ipcNonEmpty(parent)) {
        return backupIpcCanceled(copied);
      }
      arenaContainsGeneration++;
      if (hasActiveTimer(arenaContainsTimer)) {
        clearTimeout(arenaContainsTimer);
        arenaContainsTimer = null;
      }
      if (!arenaFlushOk(arenaStore.flush())) throw new Error('arena flush failed');
      tracker.flushPersistence();
      const stamp = backupDirStamp(new Date().toISOString());
      const finalDir = backupDestDir(parent, stamp);
      tempDir = backupStagingDir(parent, process.pid, Date.now());
      fs.mkdirSync(tempDir, { recursive: false });
      const userData = app.getPath('userData');
      const copiedNames = backupCopyUserDataFiles(
        BACKUP_USER_DATA_FILES,
        userData,
        tempDir,
        {
          exists: (p) => fs.existsSync(p),
          copy: (src, dest) => fs.copyFileSync(src, dest, fs.constants.COPYFILE_EXCL),
        },
      );
      copied.push(...copiedNames);
      writeFileAtomic(
        path.join(tempDir, 'manifest.json'),
        backupManifestJson({
          version: app.getVersion(),
          createdAt: new Date().toISOString(),
          files: copied,
        }),
      );
      fs.renameSync(tempDir, finalDir);
      tempDir = '';
      return backupIpcOk(copied, finalDir);
    } catch (err) {
      console.warn('[backup]', err);
      if (tempDir) {
        try {
          fs.rmSync(tempDir, { recursive: true, force: true });
        } catch {
          /* ignore cleanup failure */
        }
      }
      return backupIpcFailed();
    }
  });

  /** 保存战绩分享图：弹保存对话框写 PNG，并复制到剪贴板 */
  ipcMain.handle('save-share-image', async (_e, dataURL: unknown) => {
    try {
      const raw = parseShareImageDataUrl(dataURL);
      const img = ipcNonEmpty(raw) ? nativeImage.createFromDataURL(raw) : nativeImage.createEmpty();
      const { width, height } = img.getSize();
      if (shareImageRejectReason({ parsed: raw, empty: img.isEmpty(), width, height })) {
        return ipcBadData();
      }
      try {
        clipboard.writeImage(img);
      } catch (err) {
        console.warn('[share] clipboard', err);
      }
      const opts = sharePngSaveDialogOpts(new Date().toISOString());
      const dialogParent = nativeDialogParent(mainWin);
      const res = dialogParent
        ? await dialog.showSaveDialog(dialogParent, opts)
        : await dialog.showSaveDialog(opts);
      const filePath = saveDialogFilePath(res);
      if (!ipcNonEmpty(filePath)) return ipcCanceled();
      const buf = img.toPNG();
      writeFileAtomic(filePath, buf);
      return ipcSavedPath(filePath);
    } catch (err) {
      console.warn('[share] save', err);
      return ipcErr('error');
    }
  });
}

/** 主实例初始化：仅在拿到单实例锁后由 bootstrap 注册到 whenReady */
function onAppReady(): void {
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
  httpOverlayTokenFile = userDataFile(userData, 'http-overlay.token');
  settings = new SettingsStore(
    userDataFile(userData, 'settings.json'),
    defaultSettings(app.getLocale()),
    {
      encrypt: (value) => {
        if (!secretEncryptAvailable(safeStorage.isEncryptionAvailable())) return undefined;
        return wrapEncryptedSecret(safeStorage.encryptString(value).toString('base64'));
      },
      decrypt: (value) => {
        const payload = unwrapEncryptedSecret(value);
        if (!secretDecryptReady(safeStorage.isEncryptionAvailable(), payload)) {
          return undefined;
        }
        try {
          return safeStorage.decryptString(Buffer.from(payload, 'base64'));
        } catch {
          return undefined;
        }
      },
    },
  );
  i18n = new I18n(path.join(app.getAppPath(), 'locales'));
  // I18n.load 内部白名单归一化并兜底默认语言，永不抛异常
  i18n.load(settings.all.lang);

  cardsDb = new CardsDb(userDataFile(userData, 'cards'));
  setBgSimProCacheDir(userDataFile(userData, 'cards'));
  setBgSimProEnabled(true);
  // 衍生卡关系数据：优先用户目录的最新数据，其次应用内置快照（来源：官网卡牌库 API）
  cardsDb.loadRelated(relatedCardsJsonPaths(userData, app.getAppPath()));
  matches = new MatchStore(userDataFile(userData, 'matches.json'));
  deckLib = new DeckLibrary(userDataFile(userData, 'decks.json'));
  arenaStore = new ArenaStore(userDataFile(userData, 'arena.json'));
  arenaParser = new ArenaLogParser();
  const cancelArenaContainsTimer = () => {
    arenaContainsGeneration++;
    if (hasActiveTimer(arenaContainsTimer)) clearTimeout(arenaContainsTimer);
    arenaContainsTimer = null;
  };
  const scheduleArenaContainsFinish = () => {
    cancelArenaContainsTimer();
    const generation = arenaContainsGeneration;
    arenaContainsTimer = setTimeout(() => {
      if (!generationStillCurrent(generation, arenaContainsGeneration)) return;
      arenaContainsTimer = null;
      arenaStore.finishContains();
      arenaRevision++;
      broadcast();
    }, ARENA_CONTAINS_SETTLE_MS);
    if (timerShouldUnref(arenaContainsTimer)) arenaContainsTimer.unref();
  };
  arenaParser.onEvent = (ev) => {
    if (arenaShouldFlushContainsOnEvent(ev, hasActiveTimer(arenaContainsTimer))) {
      cancelArenaContainsTimer();
      arenaStore.finishContains();
    }
    if (arenaEventIs(ev, 'begin')) {
      arenaStore.beginRun(ev.runKey);
    } else if (arenaEventIs(ev, 'redraftBegin')) {
      // 重抽：当前 run 显式置位 redrafting（get-arena-runs 透出给前端）；
      // 随后的 OnChoicesAndContents 快照整体替换牌集时自动清除
      arenaStore.beginRedraft();
    } else if (arenaEventIs(ev, 'hero')) {
      arenaStore.setHero(ev.heroCardId, ev.snapshot);
    } else if (arenaEventIs(ev, 'pick')) {
      const name = arenaPickDisplayName(ev.name, cardsDb.get(ev.cardId)?.name, ev.cardId);
      arenaStore.addPick(ev.cardId, name);
    } else if (arenaEventIs(ev, 'containsBegin')) {
      cancelArenaContainsTimer();
      arenaStore.beginContains(ev.runKey, ev.relatedRunKey);
      // header-only 也是权威空快照，必须在静默窗后提交。
      scheduleArenaContainsFinish();
    } else if (arenaEventIs(ev, 'contains')) {
      arenaStore.addContains(ev.cardId);
      // OnChoicesAndContents 没有显式结束行；短暂无新 contains 后提交完整快照。
      scheduleArenaContainsFinish();
    } else if (arenaEventIs(ev, 'mode')) {
      if (arenaDraftModeEndsRun(ev.mode)) {
        cancelArenaContainsTimer();
        arenaStore.markDone(ev.mode);
      }
    }
    arenaRevision++;
    broadcast();
  };
  // 对手原型：优先用户目录，其次应用内置快照（社区可直接编辑）
  const archetypes = new ArchetypeDb();
  archetypes.loadFromFiles(userThenBundledJson(userData, app.getAppPath(), 'archetypes.json'));
  // 本地 meta 表现：用户目录优先，内置模板兜底（cards 为空则功能隐藏）
  metaStats = new MetaStatsDb();
  metaStats.loadFromFiles(userThenBundledJson(userData, app.getAppPath(), 'meta-stats.json'));
  // Firestone 公开统计（默认关闭；缓存目录 cloud-cache）
  cloudStats = new CloudStatsService(userDataFile(userData, 'cloud-cache'), {
    enabled: cloudStatsShouldEnable(settings.all.cloudStatsEnabled),
  });
  cloudStats.configureSlice(cloudSliceFromSettings(settings.all));
  tracker = new Tracker(
    cardsDb,
    () => settings.all,
    new QualityStore(userDataFile(userData, 'quality.json')),
    archetypes,
  );
  tracker.onChange = broadcast;
  tracker.onMatch = (m, context) => {
    if (arenaModeShouldApplyOnMatch(context.catchup)) {
      const mode = arenaModeFromGameType(m.gameType);
      if (arenaModeKnown(mode) && arenaStore.setCurrentMode(mode, m.ts)) arenaRevision++;
    }
    // 好友挑战按设置过滤：不落库（对局内记牌与结果展示不受影响）
    if (!shouldPersistMatch(m, settings.all)) {
      broadcast();
      return;
    }
    matches.appendUnique(m);
    matchesRevision++;
    // 竞技场 W/L 来自全历史战绩；同模式的后续比赛也必须让页面重新取数。
    arenaRevision++;
    rematchCache = null;
    broadcast();
  };
  cardsDb.onChange = () => {
    tracker.refreshNames();
    arenaRevision++;
    broadcast();
  };

  // 确保炉石日志开关打开（修改后需重启炉石生效）
  if (logConfigShouldEnsure(SMOKE)) {
    const localAppData = process.env.LOCALAPPDATA;
    if (!logConfigHasLocalAppData(localAppData)) {
      logConfigError = LOG_CONFIG_NO_LOCALAPPDATA;
    } else {
      try {
        logConfigChanged = ensureLogConfig(localAppData).changed;
        logConfigError = undefined;
      } catch (err) {
        // 不阻塞启动，但必须显式下发错误；false 不能伪装成“配置正常”。
        logConfigError = clipLogConfigError(err);
      }
    }
  }

  watcher = new LogWatcher(
    () => resolveHsDir(),
    () => hsProcessAllowsAction(process.platform, hsProcessRunning),
  );
  watcher.on('session', (dir: string) => {
    tracker.resetSession(dir);
    cancelArenaContainsTimer();
    arenaStore.finishContains();
    arenaParser.reset();
    broadcast();
  });
  watcher.on('decks-lines', (lines: string[]) => tracker.feedDecks(lines));
  watcher.on('loading-lines', (lines: string[]) => tracker.feedLoading(lines));
  watcher.on('arena-lines', (lines: string[]) => {
    for (const line of lines) arenaParser.handleLine(line);
  });
  watcher.on(
    'power-lines',
    (lines: string[], catchup: boolean, catchupFinal?: boolean) =>
      tracker.feedPower(lines, catchup, powerCatchupFinal(catchupFinal)),
  );
  watcher.on('power-catchup-end', () => tracker.finishPowerCatchup());
  watcher.on('status', () => broadcast());

  registerIpc();
  createMainWindow();
  createOverlayWindow();
  const refitOverlayDisplay = () => {
    if (hsWindowCenterKnown(hsWindowCenter)) applyOverlayDisplayForPoint(hsWindowCenter);
    if (overlayShouldFollowHsProcess(hsProcessRunning)) syncOverlayToHearthstoneDisplay();
  };
  screen.on('display-added', refitOverlayDisplay);
  screen.on('display-removed', refitOverlayDisplay);
  screen.on('display-metrics-changed', refitOverlayDisplay);
  if (appRuntimeShouldStart(SMOKE)) {
    if (extraWindowsShouldOpen(settings.all.extraWindows)) syncExtraWindows();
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
    hsCheckTimer = setInterval(checkHsProcess, HS_PROCESS_CHECK_MS);
    checkHsProcess();
  }

  const locale = CardsDb.localeOf(settings.all.lang);
  if (cardsLoadOnReady(SMOKE, cardsDb.hasCache(locale))) {
    void cardsDb.load(locale).then(() => broadcast());
  }

  if (smokeShouldNoteRenderer(SMOKE)) {
    smokePendingContents = new Set<WebContents>();
    for (const w of [mainWin, overlayWin]) {
      if (!windowIsOpen(w)) continue;
      const wc = w.webContents;
      if (smokeRendererNeedsPending(smokeReadyContents, wc)) smokePendingContents.add(wc);
      // eslint-disable-next-line @typescript-eslint/no-explicit-any
      (wc as any).on('console-message', (...args: unknown[]) => {
        const d = args[1] as { level?: unknown; message?: unknown } | unknown;
        if (smokeConsoleMessagePayload(d)) {
          console.log(`[renderer:${String(d.level)}] ${String(d.message)}`);
        } else {
          console.log('[renderer]', args.slice(1, 3).map(String).join(' '));
        }
      });
      wc.on(
        'did-fail-load',
        (_event, errorCode, errorDescription, validatedUrl, isMainFrame) => {
          if (smokeFailLoadIsMainFrame(isMainFrame)) {
            finishSmoke(false, `${errorCode} ${errorDescription} ${validatedUrl}`);
          }
        },
      );
      wc.on('preload-error', (_event, preloadPath, error) => {
        finishSmoke(false, `preload-error ${preloadPath} ${String(error)}`);
      });
      wc.on('render-process-gone', (_event, details) => {
        finishSmoke(false, `render-process-gone ${details.reason} ${details.exitCode}`);
      });
    }
    if (smokePendingCleared(smokePendingContents)) {
      finishSmoke(true);
    } else {
      smokeExitTimer = setTimeout(() => {
        finishSmoke(false, `timeout pending=${smokeTimeoutPendingCount(smokePendingContents)}`);
      }, SMOKE_RENDERER_TIMEOUT_MS);
    }
  }
}

/** 停止主进程常驻资源；可重入 */
function shutdown(): void {
  if (shutdownAlreadyDone(didShutdown)) return;
  didShutdown = true;
  isQuitting = true;
  try {
    globalShortcut.unregisterAll();
  } catch {
    /* ignore */
  }
  if (hasActiveTimer(broadcastTimer)) {
    clearTimeout(broadcastTimer);
    broadcastTimer = null;
  }
  if (hasActiveTimer(clipboardTimer)) {
    clearInterval(clipboardTimer);
    clipboardTimer = null;
  }
  if (hasActiveTimer(hsCheckTimer)) {
    clearInterval(hsCheckTimer);
    hsCheckTimer = null;
  }
  if (hasActiveTimer(obsStopTimer)) {
    clearTimeout(obsStopTimer);
    obsStopTimer = null;
  }
  if (hasActiveTimer(httpOverlayReadyTimer)) {
    clearTimeout(httpOverlayReadyTimer);
    httpOverlayReadyTimer = null;
  }
  if (hasActiveTimer(updateCheckTimer)) {
    clearTimeout(updateCheckTimer);
    updateCheckTimer = null;
  }
  if (hasActiveTimer(smokeExitTimer)) {
    clearTimeout(smokeExitTimer);
    smokeExitTimer = null;
  }
  try {
    if (instancePresent(watcher)) watcher.stop();
  } catch {
    /* ignore */
  }
  try {
    if (instancePresent(obsClient)) obsClient.disconnect();
  } catch {
    /* ignore */
  }
  try {
    if (instancePresent(twitchBot)) twitchBot.stop();
  } catch {
    /* ignore */
  }
  try {
    if (instancePresent(httpOverlay)) httpOverlay.stop();
  } catch {
    /* ignore */
  }
  stopCloudStats();
  try {
    if (instancePresent(memoryReader)) memoryReader.stop();
  } catch {
    /* ignore */
  }
  // tracker 定时器（postGame 清场 / 战棋模拟防抖）与 bgSimPro worker 线程：
  // 不清理会让退出等待挂起回调 / worker 存活
  try {
    if (instancePresent(tracker)) tracker.dispose();
  } catch {
    /* ignore */
  }
  // 轮抽记录有 250ms 落盘防抖：退出前立即冲刷（process exit 钩子只是兜底）
  try {
    arenaContainsGeneration++;
    if (hasActiveTimer(arenaContainsTimer)) {
      clearTimeout(arenaContainsTimer);
      arenaContainsTimer = null;
    }
    if (instancePresent(arenaStore)) arenaStore.flush();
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
    isQuitting = true;
    const obs = obsClient;
    if (obsHoldQuitShouldBlock(obs, obsQuitSettled)) {
      event.preventDefault();
      obsQuitSettled = true;
      if (hasActiveTimer(obsStopTimer)) {
        clearTimeout(obsStopTimer);
        obsStopTimer = null;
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
    isQuitting = true;
    shutdown();
  });

  app.on('window-all-closed', () => {
    // 托盘驻留时不因窗口关闭而退出
    if (shouldStayAliveForTray(instancePresent(tray), isQuitting)) return;
    app.quit();
  });

  void app.whenReady().then(onAppReady);
}

bootstrap();
