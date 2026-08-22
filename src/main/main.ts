import {
  app,
  BrowserWindow,
  clipboard,
  dialog,
  globalShortcut,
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
import {
  ArenaStore,
  sortArenaRunsChronologically,
  arenaRunWindowRecord,
  arenaModeFromGameType,
  arenaModeKnown,
  arenaModeShouldApplyOnMatch,
  arenaModeDidChange,
  arenaFlushOk,
  arenaRunNextStartTs,
  arenaHeroDisplayName,
  arenaRunRefCards,
  arenaPickDisplayName,
  arenaRunListExtras,
  arenaMatchesOf,
  arenaRunsNewestFirst,
} from './arenaStore';
import { ArchetypeDb } from './archetypes';
import { CardsDb, cardDetailsPayload, cardDetailsDynamic, cardsLoadOnReady } from './cards';
import { analyzeDeck } from './deckAnalysis';
import { DeckLibrary, deckLibDisplayName, deckHeroClassFromDbf } from './deckLibrary';
import {
  decodeDeckstring,
  encodeDeckstring,
  extractDeckstring,
  clipboardDeckIfChanged,
  clipboardDeckShouldNotify,
  preferredDeckstring,
  preferredDeckstringOrNull,
  matchesShareDeckList,
} from './deckstring';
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
  resolveArenaCloudSlice,
  loadCloudEndpointsConfig,
  cloudEndpointsFromFirestonePack,
  mergeCloudEndpoints,
  firestonePatchesUrl,
  DEFAULT_CLOUD_ENDPOINTS,
  CLOUD_ENDPOINTS_FILE,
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
  arenaClassWinrate,
  arenaClassLadderOf,
  type ArenaCardCloudStat,
  type ArenaClassCloudStat,
  type BgHeroCloudStat,
  type ConstructedArchetypeCloudStat,
  type ConstructedMulliganSlice,
} from './cloudStats';
import { officialGoldImageShouldFetch, officialImages } from './officialCards';
import { QualityStore } from './quality';
import {
  defaultSettings,
  SettingsStore,
  wrapEncryptedSecret,
  unwrapEncryptedSecret,
  secretDecryptReady,
  secretEncryptAvailable,
} from './settings';
import {
  redactSettings,
  restrictSettingsPatchToOverlayKeys,
  sanitizeSettingsPatch,
  autoLaunchLoginSettings,
  settingsPatchEmpty,
  settingsPatchHasAny,
  settingsPatchHasKey,
  settingsPatchHotkeyChanged,
  settingsPatchShouldScheduleUpdates,
  settingsPatchStreamerFlush,
  SETTINGS_OBS_SYNC_KEYS,
  SETTINGS_TWITCH_SYNC_KEYS,
  SETTINGS_HTTP_OVERLAY_SYNC_KEYS,
  SETTINGS_CLOUD_SYNC_KEYS,
} from './settingsSchema';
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
  parseEncodeDeck,
  parseCardSearch,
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
  ipcSenderIsMain,
} from './ipcSchema';
import {
  HttpOverlayServer,
  deckToOverlayJson,
  overlayDeckFromTracker,
  decodeHttpOverlayTokenFromDisk,
  encodeHttpOverlayTokenForDisk,
  httpOverlayCanRotate,
  httpOverlayListenLooksFailed,
  httpOverlayListenPort,
  httpOverlayListenReady,
  httpOverlayPersistedToken,
  httpOverlayRotateOk,
  httpOverlayShouldListen,
  httpOverlayTokenFileBody,
  httpOverlayTokenFileReadable,
  httpOverlayTokenNeedsEncryptMigration,
  httpOverlayTokenNeedsPersist,
  httpOverlayUrlIfReady,
  HTTP_OVERLAY_READY_POLL_MS,
} from './httpOverlay';
import {
  MemoryReaderService,
  memoryReaderStateOrDetached,
  rankForFormat,
  resolveSidecarManifest,
} from './memoryReader';
import {
  pickArenaStatBundle,
  arenaHeroCardClass,
  arenaClassContext,
  arenaCurrentOffer,
  arenaOfferLookupFromCard,
  arenaStatsAsMeta,
  mergeArenaMetaInto,
  resolveArenaLiveOffer,
  type ArenaOfferVM,
} from './arenaPickScore';
import { buildArenaOfferFrom, scoreArenaRunPicks } from './arenaLive';
import { arenaPatchDateMs, arenaRunScoreAvg, arenaSeasonRecap, arenaSeasonStartTs } from './arenaSeason';
import { searchBestBgLineup } from './bgBestPos';
import {
  BG_LEADERBOARD_REGIONS,
  bgLeaderboardUrl,
  lookupOppMmr,
  parseBgLeaderboardRows,
  type BgLeaderboardRow,
} from './bgLeaderboard';
import {
  applyOverlayDisplayForPoint,
  applyOverlayIgnore,
  createMainWindow,
  createOverlayWindow,
  destroyExtraWindows,
  extraDeckWindowReady,
  hsWindowCenter,
  initMainWindows,
  liveAppWindows,
  mainWin,
  overlayWin,
  seedOverlayIgnoring,
  syncExtraWindows,
  syncOverlayToHearthstoneDisplay,
  updateOverlayVisibility,
} from './mainWindows';
import { handleIpc, ipcSenderRole, onIpc, registerIpcSenderRole } from './mainIpc';
import {
  OBS_SETTLE_QUIT_MS,
  OBS_STOP_DELAY_MS,
  ObsClient,
  obsClientConfigFromSettings,
  obsClientConnected,
  obsEffectiveInGame,
  obsForeignRecordingFlag,
  obsHoldQuitShouldBlock,
  obsProcessAllowsRecording,
  obsRecordClientReady,
  obsRecordShouldStart,
  obsRecordShouldStop,
  obsRecordShouldStopDelayed,
  obsRecordTransition,
  obsShouldClearAwaitingFresh,
} from './obs';
import {
  BACKUP_USER_DATA_FILES,
  backupCopyUserDataFiles,
  backupDestDir,
  backupDirStamp,
  backupIpcCanceled,
  backupIpcFailed,
  backupIpcOk,
  backupManifestJson,
  backupOpenDialogOpts,
  backupStagingDir,
  firestonePackJsonPaths,
  relatedCardsJsonPaths,
  userDataFile,
  userThenBundledJson,
  writeFileAtomic,
  writeJsonAtomic,
} from './fsSafe';
import {
  compareFirestoneVersion,
  extractFirestonePackFromInstall,
  findLocalFirestone,
  type FirestonePack,
} from './firestoneExtract';
import { loadFirestonePack } from './firestonePack';
import { fetchJsonLimited, HEARTHMATE_USER_AGENT, readJsonResponseLimited } from './fetchSafe';
import { MatchStore, matchRecordKey, matchesToCsv } from './stats';
import {
  formatMaskOpponentN,
  maskOpponentNames,
  streamerShouldMaskState,
  visibleMatchRecords,
} from './streamerMode';
import {
  pickHsInstallDir,
  hsInstallCandidates,
  hsLogsDirKnown,
  hsPathIfKnown,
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
  resolveHsLogsDir,
  tasklistExePath,
} from './hsPath';
import { powerCatchupFinal, shouldPersistMatch, Tracker } from './tracker';
import { TwitchBot, twitchBotConnected, twitchBotSyncArgs, twitchDeckShare } from './twitchBot';
import { getBgDamageCap, simulateBattle, summarizeSimResult } from './bgSim';
import {
  parseSimBattlePayload,
  simBasicFallbackAllowed,
  simDamageCapKnown,
  simKnownHealth,
  simProAllowed,
  simProResultReady,
} from './bgSimSanitize';
import {
  setBgSimProCacheDir,
  setBgSimProEnabled,
  shutdownBgSimPro,
  simulateBattleProRaced,
} from './bgSimPro';
import {
  rematchHistoryFrom,
  rematchCacheHit,
  todayRecordFrom,
  matchPageFilterOf,
  matchPagePayload,
  withOptionalHistory,
  oppHasName,
  matchWlOf,
} from './matchRecord';
import { sessionRecapFrom } from './sessionRecap';
import { buildCollectionLedger, heroDbfForClass, playedToDeckCards } from './collectionLedger';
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
  overlayIgnoringForceRefreshSeed,
  rendererClipboardWriteAllowed,
  webContentsUrlOrEmpty,
  shouldFlashTurn,
  extraWindowsShouldOpen,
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
  mainWindowNeedsRestore,
  stateContentKeyReady,
  whenEnabled,
  shouldStayAliveForTray,
  windowIsOpen,
  windowIsVisible,
  windowContentsSendable,
  nativeDialogParent,
  BROADCAST_DEBOUNCE_MS,
  serviceWorkStillWanted,
  stateContentUnchanged,
  skipUnchangedStatePush,
  updateCheckShouldSchedule,
  clipboardPollIntervalUnchanged,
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
import {
  githubReleaseTagName,
  githubReleasesFetchHeaders,
  githubReleasesLatestUrl,
  githubReleaseFetchOk,
  githubReleaseShouldNotify,
  newerReleaseTag,
  readPackageVersion,
  UPDATE_CHECK_DELAY_MS,
  updateCheckAllowed,
  updateSourceConfigured,
} from './version';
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

/** 填 owner/repo 后生效（如 yourname/hearthmate）；为空则跳过更新检查 */
const UPDATE_REPO = '';

/** 更新检查响应上限：releases/latest 正常几 KB，2MB 已含超长 release notes 余量（P3-27） */
const UPDATE_CHECK_MAX_BYTES = 2 * 1024 * 1024;

/** 16×16 金色方块托盘图标（内联 dataURL，避免依赖额外资源文件） */
const TRAY_ICON_DATA_URL =
  'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAABAAAAAQCAYAAAAf8/9hAAAAGklEQVR42mO4sj7rPyWYYdSAUQNGDRguBgAAnxHsH5bn4tsAAAAASUVORK5CYII=';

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
  return pickHsInstallDir(hsInstallCandidates(appCtx.settings.all.hsPath), (p) => fs.existsSync(p));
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

async function refreshBgLeaderboard(): Promise<void> {
  const now = Date.now();
  if (now - appCtx.bgLeaderboardFetchedAt < 30 * 60 * 1000) return;
  appCtx.bgLeaderboardFetchedAt = now;
  try {
    const pages = await Promise.allSettled(
      BG_LEADERBOARD_REGIONS.map((region) =>
        fetchJsonLimited(bgLeaderboardUrl(region, 1), {
          maxBytes: 512_000,
          timeoutMs: 8000,
          userAgent: HEARTHMATE_USER_AGENT,
        }),
      ),
    );
    const merged: BgLeaderboardRow[] = [];
    const seen = new Set<string>();
    for (const page of pages) {
      if (page.status !== 'fulfilled') continue;
      for (const row of parseBgLeaderboardRows(page.value)) {
        const key = row.name.toLowerCase();
        if (seen.has(key)) continue;
        seen.add(key);
        merged.push(row);
      }
    }
    if (merged.length) {
      appCtx.bgLeaderboardRows = merged;
      broadcast();
    }
  } catch {
    /* 官方榜失败不下伪分 */
  }
}

function withDeckRecord(deck: DeckVM | null): DeckVM | null {
  if (!deck?.code) return deck;
  const recs = appCtx.matches.list().filter((m) => matchesShareDeckList(m.deckCode, deck.code));
  const wl = matchWlOf(recs);
  if (!wl.total) return deck;
  return { ...deck, record: { w: wl.w, l: wl.l, rate: wl.rate } };
}

function buildState(): AppState {
  const deck = withDeckRecord(appCtx.tracker.deckVM());
  scheduleConstructedDeckRefresh(deck);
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
    void refreshBgLeaderboard();
  }
  // 云端原型胜率 → AppState.cloud（供悬浮层 #opp-sub title）
  let cloud: AppState['cloud'] = null;
  // 数据源降级徽标（P2-20c）：云开启且任一端点降级时必须可见——
  // 即使全部端点无数据（cloud 本会是 null），也要挂出 degraded 供 UI 提示
  const cloudIsDegraded = appCtx.settings.all.cloudStatsEnabled && !!appCtx.cloudStats?.cloudDegraded();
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
      updateSourceConfigured: updateSourceConfigured(UPDATE_REPO),
      obsConnected: whenEnabled(
        appCtx.settings.all.obsEnabled,
        obsClientConnected(appCtx.obsClient?.isConnected),
      ),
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
      memReader: whenEnabled(
        appCtx.settings.all.memoryReaderEnabled,
        memoryReaderStateOrDetached(appCtx.memoryReader?.current),
      ),
      arenaOffer: buildArenaOffer(),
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
  if (shouldFlashTurn(settingEnabled(appCtx.settings?.all.notifyTurnFlash), myTurn, appCtx.lastMyTurn)) {
    if (windowIsOpen(mainWin)) mainWin.flashFrame(true);
  }
  appCtx.lastMyTurn = myTurn;
}

/** 对局开始 StartRecord；对局结束且有 result 时延迟停录 */
function maybeObsRecord(): void {
  try {
    if (processIsQuitting(appCtx.isQuitting)) return;
    if (!obsRecordClientReady(settingEnabled(appCtx.settings?.all.obsEnabled), appCtx.obsClient)) {
      appCtx.lastInGame = gameIsInProgress(appCtx.tracker?.gameVM());
      return;
    }
    const game = appCtx.tracker?.gameVM();
    const trackerInGame = gameIsInProgress(game);
    if (obsShouldClearAwaitingFresh(appCtx.obsAwaitingFreshGameState, trackerInGame)) {
      appCtx.obsAwaitingFreshGameState = false;
    }
    const inGame = obsEffectiveInGame({
      trackerInGame,
      processAllowsRecording: obsProcessAllowsRecording(process.platform, appCtx.hsProcessRunning),
      awaitingFreshGameState: appCtx.obsAwaitingFreshGameState,
    });
    const action = obsRecordTransition(appCtx.lastInGame, inGame, gameHasResult(game));
    if (obsRecordShouldStart(action)) {
      if (hasActiveTimer(appCtx.obsStopTimer)) {
        clearTimeout(appCtx.obsStopTimer);
        appCtx.obsStopTimer = null;
      }
      appCtx.obsClient.startRecord();
    } else if (obsRecordShouldStop(action)) {
      if (hasActiveTimer(appCtx.obsStopTimer)) clearTimeout(appCtx.obsStopTimer);
      const stop = () => {
        appCtx.obsStopTimer = null;
        try {
          appCtx.obsClient?.stopRecord();
        } catch (err) {
          console.warn('[obs] stopRecord', err);
        }
      };
      if (obsRecordShouldStopDelayed(action)) {
        appCtx.obsStopTimer = setTimeout(stop, OBS_STOP_DELAY_MS);
      } else {
        stop();
      }
    }
    appCtx.lastInGame = inGame;
  } catch (err) {
    console.warn('[obs] maybeObsRecord', err);
  }
}

function syncObsClient(): void {
  try {
    if (!instancePresent(appCtx.obsClient)) {
      appCtx.obsClient = new ObsClient();
      appCtx.obsClient.onStatusChange = () => broadcast();
    }
    appCtx.obsClient.configure(obsClientConfigFromSettings(appCtx.settings.all));
  } catch (err) {
    console.warn('[obs] syncObsClient', err);
  }
}

/** 今日战绩：按本地日历日过滤 matches.list() */
function todayRecord(): { w: number; l: number } {
  return todayRecordFrom(appCtx.matches.list());
}

function syncTwitchBot(): void {
  try {
    if (!instancePresent(appCtx.twitchBot)) {
      appCtx.twitchBot = new TwitchBot(
        () => twitchDeckShare(appCtx.tracker?.deckVM()),
        () => todayRecord(),
      );
      appCtx.twitchBot.setStatusListener(() => broadcast());
    }
    const twitch = twitchBotSyncArgs(appCtx.settings.all);
    appCtx.twitchBot.sync(twitch.enabled, twitch.channel, twitch.oauth, twitch.nick);
  } catch (err) {
    console.warn('[twitch] syncTwitchBot', err);
  }
}

function overlayDeckJson() {
  return deckToOverlayJson(overlayDeckFromTracker(appCtx.tracker));
}

/**
 * settings 密钥与 httpOverlay token 共用的 safeStorage 编解码（前缀 safeStorage:v1:）。
 * encrypt：加密不可用返回 undefined（SettingsStore 对新密钥拒写；httpOverlay token 降级保留明文）。
 * decrypt：非密文前缀 / 解密器不可用 / 解密失败一律 undefined，由调用方决定回退语义。
 */
function encryptSecretForDisk(value: string): string | undefined {
  if (!secretEncryptAvailable(safeStorage.isEncryptionAvailable())) return undefined;
  return wrapEncryptedSecret(safeStorage.encryptString(value).toString('base64'));
}

function decryptSecretFromDisk(value: string): string | undefined {
  const payload = unwrapEncryptedSecret(value);
  if (!secretDecryptReady(safeStorage.isEncryptionAvailable(), payload)) {
    return undefined;
  }
  try {
    return safeStorage.decryptString(Buffer.from(payload, 'base64'));
  } catch {
    return undefined;
  }
}

function syncHttpOverlay(): void {
  try {
    if (!instancePresent(appCtx.httpOverlay)) {
      let persistedRaw = '';
      let persistedToken = '';
      try {
        persistedRaw = httpOverlayPersistedToken(
          httpOverlayTokenFileReadable(appCtx.httpOverlayTokenFile)
            ? fs.readFileSync(appCtx.httpOverlayTokenFile, 'utf8')
            : '',
        );
        // 磁盘形态：safeStorage 密文（safeStorage:v1:）或旧明文；解不开视为无 token 重新生成
        persistedToken = decodeHttpOverlayTokenFromDisk(persistedRaw, decryptSecretFromDisk);
      } catch {
        persistedToken = '';
      }
      const candidate = new HttpOverlayServer(persistedToken);
      if (
        httpOverlayTokenNeedsPersist(appCtx.httpOverlayTokenFile, persistedToken, candidate.accessToken) ||
        httpOverlayTokenNeedsEncryptMigration(
          persistedRaw,
          secretEncryptAvailable(safeStorage.isEncryptionAvailable()),
        )
      ) {
        writeFileAtomic(
          appCtx.httpOverlayTokenFile,
          httpOverlayTokenFileBody(
            encodeHttpOverlayTokenForDisk(candidate.accessToken, encryptSecretForDisk),
          ),
        );
      }
      // token 已成功持久化后才发布实例；失败时下次 sync 会重新尝试。
      appCtx.httpOverlay = candidate;
    }
    if (!httpOverlayShouldListen(appCtx.settings.all.httpOverlayEnabled)) {
      appCtx.httpOverlay.stop();
      appCtx.httpOverlayFailed = false;
      return;
    }
    const port = httpOverlayListenPort(appCtx.settings.all.httpOverlayPort);
    appCtx.httpOverlayFailed = false;
    appCtx.httpOverlay.lang = appCtx.settings.all.lang;
    appCtx.httpOverlay.start(port, () => overlayDeckJson());
    // listen 是异步的：短暂轮询后把失败/URL 刷到状态页
    if (hasActiveTimer(appCtx.httpOverlayReadyTimer)) clearTimeout(appCtx.httpOverlayReadyTimer);
    appCtx.httpOverlayReadyTimer = setTimeout(() => {
      appCtx.httpOverlayReadyTimer = null;
      if (!serviceWorkStillWanted(appCtx.isQuitting, appCtx.settings.all.httpOverlayEnabled)) return;
      if (httpOverlayListenLooksFailed(appCtx.httpOverlay?.failed, appCtx.httpOverlay?.url)) {
        appCtx.httpOverlayFailed = true;
        console.warn('[httpOverlay] port busy or listen failed:', port);
      } else {
        appCtx.httpOverlayFailed = false;
      }
      broadcast();
    }, HTTP_OVERLAY_READY_POLL_MS);
  } catch (err) {
    appCtx.httpOverlayFailed = true;
    console.warn('[httpOverlay] syncHttpOverlay', err);
  }
}

/** 停止云统计定时器并清空内存态 */
function stopCloudStats(): void {
  appCtx.cloudRefreshGeneration++;
  if (hasActiveTimer(appCtx.cloudStartupTimer)) {
    clearTimeout(appCtx.cloudStartupTimer);
    appCtx.cloudStartupTimer = null;
  }
  if (hasActiveTimer(appCtx.cloudRefreshTimer)) {
    clearInterval(appCtx.cloudRefreshTimer);
    appCtx.cloudRefreshTimer = null;
  }
  if (hasActiveTimer(appCtx.cloudDeckRefreshTimer)) {
    clearTimeout(appCtx.cloudDeckRefreshTimer);
    appCtx.cloudDeckRefreshTimer = null;
  }
  appCtx.cloudBgHeroes = null;
  appCtx.cloudArenaCards = null;
  appCtx.cloudArenaUgCards = null;
  appCtx.cloudArenaClassNormal = new Map();
  appCtx.cloudArenaClassUg = new Map();
  appCtx.cloudArenaClassOverviewNormal = null;
  appCtx.cloudArenaClassOverviewUg = null;
  appCtx.arenaClassFetchKey = null;
  appCtx.cloudArchetypes = null;
  appCtx.cloudConstructedLoaded = false;
  appCtx.cloudConstructedSelection = undefined;
  appCtx.cloudConstructedDeckKey = '';
  appCtx.cloudStatsUpdatedAt = undefined;
  appCtx.cloudStatsFetchedAt = undefined;
}

function scheduleCloudStatsRetry(): void {
  if (
    !cloudRetryShouldSchedule(
      hasActiveTimer(appCtx.cloudStartupTimer),
      cloudStatsShouldEnable(appCtx.settings.all.cloudStatsEnabled),
    )
  )
    return;
  appCtx.cloudStartupTimer = setTimeout(() => {
    appCtx.cloudStartupTimer = null;
    void refreshCloudStats();
  }, CLOUD_STATS_RETRY_MS);
  if (timerShouldUnref(appCtx.cloudStartupTimer)) appCtx.cloudStartupTimer.unref();
}

function constructedMulliganSlice(): ConstructedMulliganSlice {
  if (!instancePresent(appCtx.tracker)) return {};
  return constructedMulliganSliceFrom(appCtx.tracker.gameVM().coinPlay, appCtx.tracker.oppVM().klass);
}

function scheduleConstructedDeckRefresh(deck: DeckVM | null): void {
  if (!cloudRefreshAllowed(appCtx.settings.all.cloudStatsEnabled, appCtx.cloudStats)) return;
  const key = buildConstructedRefreshKey(
    constructedDeckCardIds(deck?.cards),
    constructedMulliganSlice(),
  );
  if (constructedDeckKeyUnchanged(appCtx.cloudConstructedDeckKey, key)) return;
  // 卡组变化立刻使旧异步请求和旧建议失效；500ms 仅合并新请求，不继续展示 A 卡组切片。
  appCtx.cloudRefreshGeneration++;
  appCtx.cloudConstructedDeckKey = key;
  appCtx.cloudConstructedLoaded = false;
  appCtx.cloudConstructedSelection = undefined;
  appCtx.cloudStatsUpdatedAt = undefined;
  appCtx.cloudStatsFetchedAt = undefined;
  appCtx.metaStats.loadFromFiles(bundledDataFiles('meta-stats.json'));
  if (hasActiveTimer(appCtx.cloudDeckRefreshTimer)) clearTimeout(appCtx.cloudDeckRefreshTimer);
  appCtx.cloudDeckRefreshTimer = setTimeout(() => {
    appCtx.cloudDeckRefreshTimer = null;
    if (serviceWorkStillWanted(appCtx.isQuitting, appCtx.settings.all.cloudStatsEnabled))
      void refreshCloudStats();
  }, CLOUD_DECK_REFRESH_MS);
  if (timerShouldUnref(appCtx.cloudDeckRefreshTimer)) appCtx.cloudDeckRefreshTimer.unref();
}

/** 拉取并注入 BG / 竞技场 / 原型云统计 */
async function refreshCloudStats(): Promise<void> {
  if (!cloudRefreshAllowed(appCtx.settings.all.cloudStatsEnabled, appCtx.cloudStats)) return;
  const generation = ++appCtx.cloudRefreshGeneration;
  appCtx.cloudStats.enabled = true;
  try {
    const currentDeck = instancePresent(appCtx.tracker) ? appCtx.tracker.deckVM() : null;
    const preferredCardIds = constructedDeckCardIds(currentDeck?.cards);
    const mulliganSlice = constructedMulliganSlice();
    appCtx.cloudConstructedDeckKey = buildConstructedRefreshKey(preferredCardIds, mulliganSlice);
    let constructedSelection: CloudStatsService['constructedSelection'];
    let constructedSourceUpdatedAt: number | undefined;
    let constructedFetchedAt: number | undefined;
    const svc = appCtx.cloudStats;
    svc.configureSlice(
      await resolveArenaCloudSlice(appCtx.settings.all, async () => {
        const p = await svc.loadArenaMetaPatch();
        const ms = arenaPatchDateMs(p?.date, Date.now());
        if (ms != null && ms !== appCtx.arenaPatchStartMs) {
          appCtx.arenaPatchStartMs = ms;
          appCtx.arenaRevision++;
        }
        return p;
      }),
    );
    const [bg, arena, arenaUg, archetypes, arenaClass, arenaClassUg, arenaDiscover] =
      await Promise.all([
        svc.bgHeroStats(),
        svc.arenaCardStats('arena'),
        svc.arenaCardStats('underground'),
        svc.constructedArchetypes(),
        svc.arenaClassStats('arena'),
        svc.arenaClassStats('underground'),
        svc.arenaDiscoverPool(),
      ]);
    if (
      !cloudRefreshStillCurrent(appCtx.settings.all.cloudStatsEnabled, generation, appCtx.cloudRefreshGeneration)
    )
      return;
    // overview 已由 constructedArchetypes 写入缓存；复用它，避免冷缓存并发请求两次同一端点。
    const constructed = await appCtx.cloudStats.getConstructedCardStats(
      preferredCardIds,
      (selection, timestamps) => {
        constructedSelection = selection;
        constructedSourceUpdatedAt = timestamps?.sourceUpdatedAt;
        constructedFetchedAt = timestamps?.fetchedAt;
      },
      mulliganSlice,
    );
    if (
      !cloudRefreshStillCurrent(appCtx.settings.all.cloudStatsEnabled, generation, appCtx.cloudRefreshGeneration)
    )
      return;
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
    appCtx.cloudBgHeroes = cloudKeepIfNonEmpty(bg, appCtx.cloudBgHeroes);
    appCtx.cloudArenaCards = cloudKeepIfNonEmpty(arena, appCtx.cloudArenaCards);
    appCtx.cloudArenaUgCards = cloudKeepIfNonEmpty(arenaUg, appCtx.cloudArenaUgCards);
    if (arenaClass?.size) appCtx.cloudArenaClassOverviewNormal = arenaClass;
    if (arenaClassUg?.size) appCtx.cloudArenaClassOverviewUg = arenaClassUg;
    if (arenaDiscover?.length) appCtx.tracker?.setArenaDiscoverIds(arenaDiscover);
    appCtx.cloudArenaClassNormal = new Map();
    appCtx.cloudArenaClassUg = new Map();
    appCtx.arenaClassFetchKey = null;
    if (arenaCloudShouldBumpRevision(cloudMapSize(arena), cloudMapSize(arenaUg))) appCtx.arenaRevision++;
    void ensureArenaClassStats(currentArenaHeroClass());
    appCtx.cloudArchetypes = cloudKeepIfNonEmpty(archetypes, appCtx.cloudArchetypes);
    if (constructedStatsNonEmpty(constructed)) {
      // 仅有有效新数据时重载本地再合并；部分网络失败保留上次有效 meta。
      appCtx.metaStats.loadFromFiles(bundledDataFiles('meta-stats.json'));
      appCtx.metaStats.mergeExternal(constructed);
      appCtx.cloudConstructedLoaded = true;
      appCtx.cloudConstructedSelection = constructedSelection;
      appCtx.cloudStatsUpdatedAt = constructedSourceUpdatedAt;
      appCtx.cloudStatsFetchedAt = constructedFetchedAt;
    }
    if (cloudFetchIncomplete(sizes)) {
      scheduleCloudStatsRetry();
    }
    broadcast();
  } catch {
    if (!generationStillCurrent(generation, appCtx.cloudRefreshGeneration)) return;
    /* 静默：网络失败不影响主流程 */
  }
}

/**
 * 设置开关驱动：开启后立即预热（smoke 无延迟），并每 12h 刷新；关闭则清空。
 */
function syncCloudStats(): void {
  stopCloudStats();
  if (!cloudServicePresent(appCtx.cloudStats)) return;
  appCtx.cloudStats.configureSlice(cloudSliceFromSettings(appCtx.settings.all));
  if (!cloudStatsShouldEnable(appCtx.settings.all.cloudStatsEnabled)) {
    appCtx.cloudStats.enabled = false;
    // 关闭时恢复纯本地 meta
    if (instancePresent(appCtx.metaStats)) {
      appCtx.metaStats.loadFromFiles(bundledDataFiles('meta-stats.json'));
    }
    broadcast();
    return;
  }
  appCtx.cloudStats.enabled = true;
  const delay = 0; // 启动后立即预热
  appCtx.cloudStartupTimer = setTimeout(() => {
    appCtx.cloudStartupTimer = null;
    void refreshCloudStats();
  }, delay);
  appCtx.cloudRefreshTimer = setInterval(() => {
    void refreshCloudStats();
  }, CLOUD_CACHE_TTL_MS);
}

function syncMemoryReader(): void {
  if (!instancePresent(appCtx.memoryReader)) {
    appCtx.memoryReader = new MemoryReaderService({ allowBuildSidecar: !app.isPackaged });
    appCtx.memoryReader.onChange = () => broadcast();
  }
  appCtx.memoryReader.setEnabled(settingEnabled(appCtx.settings.all.memoryReaderEnabled));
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
  const accel = overlayHotkeyAccel(appCtx.settings.all.hotkeyToggleOverlay);
  if (!overlayHotkeyShouldRegister(accel)) return;
  try {
    const ok = globalShortcut.register(accel, () => {
      appCtx.settings.set({ overlayEnabled: !appCtx.settings.all.overlayEnabled });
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
  if (instancePresent(appCtx.tray)) return;
  const icon = nativeImage.createFromDataURL(TRAY_ICON_DATA_URL);
  appCtx.tray = new Tray(trayIconNeedsEmptyFallback(icon.isEmpty()) ? nativeImage.createEmpty() : icon);
  appCtx.tray.setToolTip('HearthMate');
  appCtx.tray.setContextMenu(
    Menu.buildFromTemplate([
      {
        label: appCtx.i18n.t('tray.show'),
        click: () => showMainWindow(),
      },
      {
        label: appCtx.i18n.t('tray.quit'),
        click: () => {
          appCtx.isQuitting = true;
          app.quit();
        },
      },
    ]),
  );
  appCtx.tray.on('double-click', () => showMainWindow());
}

function destroyTray(): void {
  if (!instancePresent(appCtx.tray)) return;
  appCtx.tray.destroy();
  appCtx.tray = null;
}

function syncTray(): void {
  if (trayShouldCreate(appCtx.settings.all.minimizeToTray)) {
    createTray();
  } else {
    destroyTray();
    if (
      trayDisabledShouldRevealMain(
        windowIsOpen(mainWin),
        windowIsVisible(mainWin?.isVisible()),
        SMOKE,
      )
    ) {
      mainWin?.show();
    }
  }
}

function applyAutoLaunch(): void {
  try {
    app.setLoginItemSettings(
      autoLaunchLoginSettings(
        settingEnabled(appCtx.settings.all.autoLaunch),
        process.env.PORTABLE_EXECUTABLE_FILE,
      ),
    );
  } catch (err) {
    console.warn('[autoLaunch]', err);
  }
}

function pollClipboard(): void {
  try {
    const text = clipboard.readText();
    const result = clipboardDeckIfChanged(text, appCtx.lastClipboardText, appCtx.tracker?.deckVM()?.code);
    appCtx.lastClipboardText = result.lastText;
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
    settingEnabled(appCtx.settings?.all.minimizeToTray),
    windowIsOpen(mainWin),
    windowIsVisible(mainWin?.isVisible()),
  );
  return clipboardPollIntervalMs(hiddenToTray, appCtx.hsProcessRunning);
}

function syncClipboardWatch(): void {
  if (!clipboardWatchEnabled(appCtx.settings?.all.clipboardWatch)) {
    if (hasActiveTimer(appCtx.clipboardTimer)) {
      clearInterval(appCtx.clipboardTimer);
      appCtx.clipboardTimer = null;
    }
    appCtx.clipboardPollInterval = 0;
    return;
  }
  const ms = clipboardPollMs();
  if (clipboardPollIntervalUnchanged(hasActiveTimer(appCtx.clipboardTimer), appCtx.clipboardPollInterval, ms))
    return;
  if (hasActiveTimer(appCtx.clipboardTimer)) clearInterval(appCtx.clipboardTimer);
  appCtx.clipboardPollInterval = ms;
  appCtx.clipboardTimer = setInterval(pollClipboard, ms);
}

async function checkForUpdates(): Promise<void> {
  const url = githubReleasesLatestUrl(UPDATE_REPO);
  if (!updateCheckAllowed(url, appCtx.settings.all.checkUpdates)) return;
  try {
    const res = await fetch(url, {
      headers: githubReleasesFetchHeaders(),
    });
    if (!githubReleaseFetchOk(res.ok)) return;
    // res.json() 无字节上限：改走 fetchSafe 的流式限字节读取（超限抛错→静默放弃本次检查）
    const ver = newerReleaseTag(
      githubReleaseTagName(await readJsonResponseLimited(res, UPDATE_CHECK_MAX_BYTES)),
      readAppVersion(),
    );
    if (!githubReleaseShouldNotify(ver)) return;
    console.log(`[update] new version available: ${ver} (current ${readAppVersion()})`);
    appCtx.updateAvailable = ver;
    broadcast();
  } catch {
    /* 更新检查失败静默 */
  }
}

function scheduleUpdateCheck(): void {
  if (!updateCheckShouldSchedule(appCtx.settings.all.checkUpdates, appCtx.updateCheckScheduled)) return;
  appCtx.updateCheckScheduled = true;
  if (hasActiveTimer(appCtx.updateCheckTimer)) clearTimeout(appCtx.updateCheckTimer);
  appCtx.updateCheckTimer = setTimeout(() => {
    appCtx.updateCheckTimer = null;
    appCtx.updateCheckScheduled = false;
    void checkForUpdates();
  }, UPDATE_CHECK_DELAY_MS);
}

function arenaStatMaps(): {
  normal: {
    global: Map<string, ArenaCardCloudStat> | null;
    byClass: Map<string, Map<string, ArenaCardCloudStat>>;
  };
  underground: {
    global: Map<string, ArenaCardCloudStat> | null;
    byClass: Map<string, Map<string, ArenaCardCloudStat>>;
  };
} {
  return {
    normal: { global: appCtx.cloudArenaCards, byClass: appCtx.cloudArenaClassNormal },
    underground: { global: appCtx.cloudArenaUgCards, byClass: appCtx.cloudArenaClassUg },
  };
}

function currentArenaHeroClass(run = appCtx.arenaStore?.current()): string | undefined {
  return arenaHeroCardClass(run?.heroCardId, (id) => appCtx.cardsDb.get(id)?.cardClass);
}

async function ensureArenaClassStats(heroClass?: string): Promise<void> {
  const ctx = arenaClassContext(heroClass);
  if (!ctx || !appCtx.cloudStats || !appCtx.settings.all.cloudStatsEnabled) return;
  if (appCtx.cloudArenaClassNormal.has(ctx) || appCtx.cloudArenaClassUg.has(ctx)) return;
  const slice = appCtx.cloudStats.currentSlice().arenaTimeSlice ?? 'last-patch';
  const key = `${ctx}@${slice}`;
  if (appCtx.arenaClassFetchKey === key) return;
  appCtx.arenaClassFetchKey = key;
  try {
    const [normal, underground] = await Promise.all([
      appCtx.cloudStats.arenaCardStats('arena', ctx),
      appCtx.cloudStats.arenaCardStats('underground', ctx),
    ]);
    if (normal?.size) appCtx.cloudArenaClassNormal.set(ctx, normal);
    if (underground?.size) appCtx.cloudArenaClassUg.set(ctx, underground);
    if ((normal?.size ?? 0) > 0 || (underground?.size ?? 0) > 0) {
      appCtx.arenaRevision++;
      broadcast();
    }
  } catch {
    /* 职业表失败保持 global，不打断选秀 */
  } finally {
    if (appCtx.arenaClassFetchKey === key) appCtx.arenaClassFetchKey = null;
  }
}

function buildArenaOffer(): ArenaOfferVM | undefined {
  const run = appCtx.arenaStore?.current();
  const heroClass = currentArenaHeroClass(run);
  void ensureArenaClassStats(heroClass);
  const computed = buildArenaOfferFrom({
    rawChoices: appCtx.memoryReader?.current.arenaChoices,
    rawPackages: appCtx.memoryReader?.current.arenaPackages,
    rawPackagePopup: appCtx.memoryReader?.current.arenaPackagePopup,
    lookupCard: (id) => appCtx.cardsDb.get(id),
    cardsDbPresent: !!appCtx.cardsDb,
    currentRun: run,
    maps: arenaStatMaps(),
    classOverview: {
      normal: appCtx.cloudArenaClassOverviewNormal,
      underground: appCtx.cloudArenaClassOverviewUg,
    },
    heroClass,
    rootOf: (id) => appCtx.cardsDb.getRootCardId(id),
    relatedIdsOf: (id) => appCtx.cardsDb.firestoneRelatedIds(id),
  });
  const offer = resolveArenaLiveOffer({
    computed,
    liveOffer: appCtx.arenaStore?.liveOffer(),
    hasMemoryDraft: !!(
      appCtx.memoryReader?.current.arenaChoices?.length || appCtx.memoryReader?.current.arenaPackagePopup?.length
    ),
    scene: appCtx.tracker?.scene,
  });
  appCtx.arenaStore?.setLiveOffer(offer);
  return offer;
}

function checkHsProcess(): void {
  if (!hsProcessCheckAllowed(process.platform, appCtx.isQuitting, appCtx.hsProcessCheckInFlight)) return;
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
  handleIpc('get-state', () => buildState());
  onIpc('renderer-ready', (event) => {
    if (smokeShouldNoteRenderer(SMOKE)) noteSmokeRendererReady(event.sender);
  });

  handleIpc('set-lang', async (_e, lang: unknown) => {
    // 白名单归一化：非法值回退默认语言，不抛异常、不拼路径
    const safe = normalizeLang(lang);
    appCtx.settings.set({ lang: safe });
    appCtx.i18n.load(safe);
    // 语言变更后重建托盘菜单文案
    if (instancePresent(appCtx.tray)) {
      destroyTray();
      createTray();
    }
    broadcast();
    void appCtx.cardsDb.load(CardsDb.localeOf(safe)).then(() => broadcast());
  });

  handleIpc('set-setting', (e, rawPatch: Record<string, unknown>) => {
    // P1-7 纵深：preload-overlay.ts 已过滤一次，但主进程不信任 preload——非主窗角色
    // （overlay / extra）只允许写 overlayPos* / overlaySize*，其余键（含密钥/集成开关）丢弃。
    const scopedPatch = ipcSenderIsMain(ipcSenderRole(e))
      ? rawPatch
      : restrictSettingsPatchToOverlayKeys(rawPatch);
    const patch = sanitizeSettingsPatch(scopedPatch);
    if (settingsPatchEmpty(patch)) return ipcInvalid();
    try {
      const prevHotkey = appCtx.settings.all.hotkeyToggleOverlay;
      appCtx.settings.set(patch);
      if (settingsPatchHasKey(patch, 'clickThroughLocked')) {
        seedOverlayIgnoring(
          overlayIgnoringForceRefreshSeed(settingEnabled(patch.clickThroughLocked)),
        );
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
        if (hasActiveTimer(appCtx.broadcastTimer)) {
          clearTimeout(appCtx.broadcastTimer);
          appCtx.broadcastTimer = null;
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

  handleIpc('import-deck', (_e, text: unknown) => {
    const err = appCtx.tracker.importDeck(parseDeckText(text));
    return ipcImportResult(err);
  });

  handleIpc('clear-deck', () => {
    appCtx.tracker.clearManualDeck();
  });

  handleIpc('import-opp-deck', (_e, text: unknown) => {
    const err = appCtx.tracker.importOpponentDeck(parseDeckText(text));
    return ipcImportResult(err);
  });

  handleIpc('clear-opp-deck', () => {
    appCtx.tracker.clearOpponentDeck();
  });

  handleIpc('refresh-cards', async () => {
    // 后台同步刷新衍生卡关系（官网卡牌库 API；失败保留旧数据）
    void appCtx.cardsDb
      .refreshRelated(relatedCardsJsonPaths(app.getPath('userData'), app.getAppPath())[0])
      .then(() => broadcast());
    await appCtx.cardsDb.load(CardsDb.localeOf(appCtx.settings.all.lang), true);
    // 重新加载本地 meta 表现（用户目录优先）
    appCtx.metaStats.loadFromFiles(bundledDataFiles('meta-stats.json'));
    broadcast();
  });

  handleIpc('get-match-page', (_e, raw?: unknown) => {
    const query = parseMatchPageQuery(raw);
    const page = appCtx.matches.page(query.offset, query.limit, matchPageFilterOf(query));
    const visibleRecords = visibleMatchRecords(
      page.records,
      appCtx.settings.all.streamerMode,
      streamerMaskLabels().opponent,
    );
    return matchPagePayload(page, visibleRecords, matchRecordKey);
  });
  handleIpc('get-match-summary', (_e, raw?: unknown) => appCtx.matches.summary(parseMatchFilter(raw)));

  /** 竞技场轮抽列表（倒序）+ 关联 GT_ARENA / GT_UNDERGROUND_ARENA 战绩 W/L */
  handleIpc('get-arena-runs', () => {
    const runs = sortArenaRunsChronologically(appCtx.arenaStore.list());
    const arenaMatches = arenaMatchesOf(appCtx.matches.list());
    const out = runs.map((run, i) => {
      const nextStart = arenaRunNextStartTs(runs[i + 1]);
      const { wins, losses, observedMode } = arenaRunWindowRecord(
        run.startTs,
        nextStart,
        run.mode,
        arenaMatches,
      );
      const heroName = arenaHeroDisplayName(run.heroCardId, (id) => appCtx.cardsDb.get(id));
      // 普通/地下竞技场口径不可互相回退；缺对应数据时明确无统计。
      // 参考榜仍只给进行中；每抓评分对已结束 run 同样计算（历史选牌回顾）。
      const heroClass = arenaHeroCardClass(run.heroCardId, (id) => appCtx.cardsDb.get(id)?.cardClass);
      const scored = pickArenaStatBundle({
        runMode: observedMode,
        heroClass,
        maps: arenaStatMaps(),
      });
      const listMap = run.done ? null : scored.map;
      const scoreMap = scored.map;
      const cloudMap = listMap;
      const lookup = (id: string) => arenaOfferLookupFromCard(appCtx.cardsDb.get(id));
      // 有权威牌集快照时优先展示；每抓相对「选它当时已有的牌」打分（不是事后全套）。
      const namedPicks = run.picks.map((p) => ({
        cardId: p.cardId,
        name: arenaPickDisplayName(p.name, appCtx.cardsDb.get(p.cardId)?.name, p.cardId),
      }));
      const picks = scoreArenaRunPicks({
        picks: namedPicks,
        deck: run.deck,
        stats: scoreMap,
        globalStats:
          scored.statsContext && scored.statsContext !== 'global'
            ? scored.statsMode === 'underground'
              ? appCtx.cloudArenaUgCards
              : appCtx.cloudArenaCards
            : undefined,
        classWinrate: arenaClassWinrate(
          scored.statsMode === 'underground'
            ? appCtx.cloudArenaClassOverviewUg
            : appCtx.cloudArenaClassOverviewNormal,
          heroClass,
        ),
        lookup,
        rootOf: (id) => appCtx.cardsDb.getRootCardId(id),
        relatedIdsOf: (id) => appCtx.cardsDb.firestoneRelatedIds(id),
      });
      // 进行中 run 附带职业+中立高胜率参考；云端 Map 缺失则不带 refCards（前端空态）
      const runClass = heroClass;
      const refCards = arenaRunRefCards(run.done, cloudMap, runClass, (map, klass) =>
        topArenaCardsForClass(map, (id) => appCtx.cardsDb.get(id), klass),
      );
      const offer = arenaCurrentOffer(run.done, run.id, appCtx.arenaStore.current()?.id, () =>
        buildArenaOffer(),
      );
      const score = arenaRunScoreAvg(picks);
      return {
        ...run,
        heroName,
        picks,
        wins,
        losses,
        ...(score != null ? { score } : {}),
        ...arenaRunListExtras({
          cloudMap,
          observedMode,
          refCards,
          offer,
        }),
      };
    });
    const newest = arenaRunsNewestFirst(out);
    appCtx.arenaSeasonCache = arenaSeasonRecap(
      newest.map((r) => ({
        startTs: r.startTs,
        wins: r.wins,
        losses: r.losses,
        done: r.done,
        score: r.score,
      })),
      arenaSeasonStartTs(Date.now(), appCtx.arenaPatchStartMs),
    );
    return newest;
  });

  handleIpc('set-arena-mode', (_e, raw: unknown) => {
    const parsed = parseArenaModePayload(raw);
    if (!ipcPayloadParsed(parsed)) return false;
    const changed = appCtx.arenaStore.setRunMode(parsed.runId, parsed.mode);
    if (arenaModeDidChange(changed)) {
      appCtx.arenaRevision++;
      broadcast();
    }
    return changed;
  });

  handleIpc('set-match-note', (_e, payload: unknown) => {
    const parsed = parseMatchNotePayload(payload);
    if (!ipcPayloadParsed(parsed)) return false;
    return appCtx.matches.setNote(parsed.key, parsed.note);
  });

  handleIpc('deck-lib-list', () => appCtx.deckLib.list());

  /** 卡组分析：解码卡组码后计算曲线/类型/尘/符文；失败返回 null */
  handleIpc('analyze-deck', (_e, code: unknown) => {
    try {
      const raw = parseDeckText(code);
      const extracted = preferredDeckstringOrNull(raw);
      if (!ipcNonEmpty(extracted)) return null;
      const def = decodeDeckstring(extracted);
      return analyzeDeck(def, appCtx.cardsDb);
    } catch {
      return null;
    }
  });

  handleIpc('deck-lib-save', (_e, payload: unknown) => {
    try {
      const parsed = parseDeckLibSave(payload);
      if (!ipcPayloadParsed(parsed)) return ipcBadCode();
      const code = extractDeckstring(parsed.code);
      if (!ipcNonEmpty(code)) return ipcBadCode();
      const def = decodeDeckstring(code);
      const hero = def.heroes[0];
      const klass = deckHeroClassFromDbf(hero, (dbf) => appCtx.cardsDb.getByDbf(dbf));
      appCtx.deckLib.save({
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

  handleIpc('deck-lib-update', (_e, payload: unknown) => {
    try {
      const parsed = parseDeckLibUpdate(payload);
      if (!ipcPayloadParsed(parsed)) return ipcNotFound();
      const updated = appCtx.deckLib.update(parsed.id, parsed.patch);
      return ipcOkOrNotFound(updated);
    } catch {
      return ipcWrite();
    }
  });

  handleIpc('deck-lib-delete', (_e, id: unknown) => {
    try {
      return ipcOkFlag(appCtx.deckLib.remove(parseCardId(id)));
    } catch {
      return ipcWrite();
    }
  });

  handleIpc('deck-lib-save-current', () => {
    try {
      const deck = appCtx.tracker.deckVM();
      if (!ipcHasDeckCode(deck)) return ipcNoDeck();
      const code = preferredDeckstring(deck.code);
      let klass = appCtx.tracker.gameVM().myClass;
      if (!ipcNonEmpty(klass)) {
        try {
          const hero = decodeDeckstring(code).heroes[0];
          klass = deckHeroClassFromDbf(hero, (dbf) => appCtx.cardsDb.getByDbf(dbf));
        } catch {
          /* 解码失败时仍保存卡组，仅职业为空 */
        }
      }
      appCtx.deckLib.save({
        name: deckLibDisplayName(deck.name, new Date().toLocaleString()),
        code,
        klass,
      });
      return ipcOk();
    } catch (err) {
      return ipcErr(ipcCaughtError(err));
    }
  });

  handleIpc('overlay-set-ignore', (_e, ignore: boolean) => {
    applyOverlayIgnore(parseOverlayIgnore(ignore));
  });

  handleIpc('open-logs-dir', () => {
    // 优先 watcher 已定位的日志目录；否则回退炉石安装目录下的 Logs 子目录（而非炉石根目录）
    const dir = resolveHsLogsDir(appCtx.watcher?.logsDir, resolveHsDir(), (p) => fs.existsSync(p));
    if (hsLogsDirKnown(dir)) {
      void shell.openPath(dir);
      return ipcOpenDirResult(true);
    }
    if (windowIsOpen(mainWin)) {
      void dialog.showMessageBox(mainWin, {
        type: 'info',
        message: appCtx.i18n.t('hs.logsDirMissing', '未找到炉石日志目录（Logs）。请先启动一次炉石传说。'),
      });
    }
    return ipcOpenDirResult(false);
  });

  handleIpc('get-card-details', async (_e, cardId: unknown, premium?: unknown) => {
    const id = parseCardId(cardId);
    const quality = parsePremium(premium);
    const card = appCtx.cardsDb.get(id);
    const rel = appCtx.cardsDb.relatedGroupsOf(id);
    // 金色卡：尝试取官网的金色卡图（带缓存，失败静默回退普通图）
    let goldImage: string | undefined;
    if (officialGoldImageShouldFetch(card, quality)) {
      const imgs = await officialImages(card.dbfId, card.name, appCtx.settings.all.lang);
      goldImage = imgs?.imageGold;
    }
    const dyn = appCtx.tracker.dynamicRelated(id);
    return cardDetailsPayload({
      card,
      parents: rel.parents,
      related: rel.tokens,
      goldImage,
      dynamic: cardDetailsDynamic(dyn),
    });
  });

  handleIpc('toggle-secret', (_e, cardId: unknown) => {
    const id = parseCardId(cardId);
    if (!ipcNonEmpty(id)) return;
    appCtx.tracker.toggleSecret(id);
  });

  /**
   * OBS 浏览器源完整地址（含随机 token）。有意不进 buildState 广播（token 会
   * 流向悬浮层窗口与状态截图），仅主窗口 preload 暴露、用户点击复制时按需获取。
   * 未启用 / 启动失败 / 尚未监听时返回 null。
   */
  handleIpc('get-http-overlay-url', () => {
    return httpOverlayUrlIfReady(
      appCtx.settings.all.httpOverlayEnabled,
      appCtx.httpOverlayFailed,
      appCtx.httpOverlay?.url,
    );
  });
  handleIpc('rotate-http-overlay-token', () => {
    if (!httpOverlayCanRotate(appCtx.httpOverlay, appCtx.httpOverlayTokenFile)) return ipcUnavailable();
    const previousToken = appCtx.httpOverlay.accessToken;
    try {
      const token = appCtx.httpOverlay.rotateToken();
      writeFileAtomic(
        appCtx.httpOverlayTokenFile,
        httpOverlayTokenFileBody(encodeHttpOverlayTokenForDisk(token, encryptSecretForDisk)),
      );
      broadcast();
      return httpOverlayRotateOk(appCtx.httpOverlay.url);
    } catch {
      appCtx.httpOverlay.rotateToken(previousToken);
      return ipcWrite();
    }
  });

  /** 战棋本地战斗模拟（悬浮层「重摆」重跑；pro 优先，失败回退 basic） */
  handleIpc('simulate-bg-battle', async (_e, payload: unknown) => {
    const parsed = parseSimBattlePayload(payload);
    let {
      mine,
      opp,
      myTier,
      oppTier,
      iterations,
      myHealth,
      oppHealth,
      currentTurn,
      numberOfPlayersAlive,
    } = parsed;
    let bestMine: { cardId: string; atk: number; health: number }[] | undefined;
    if (parsed.searchBest) {
      const found = searchBestBgLineup(mine, opp, (m, o) => {
        const r = simulateBattle(m, o, myTier, oppTier, 80, undefined, {
          myHealth,
          oppHealth,
          damageCapKnown: false,
        });
        return { win: r.win, tie: r.tie, loss: r.loss };
      });
      if (found) {
        mine = found.mine;
        bestMine = found.mine.map((m) => ({ cardId: m.cardId, atk: m.atk, health: m.health }));
      }
    }
    const damageCap = getBgDamageCap(currentTurn, numberOfPlayersAlive, false);
    const damageCapKnown = simDamageCapKnown(damageCap);
    const knownHealth = simKnownHealth({ damageCapKnown, myHealth, oppHealth });
    try {
      // 交互线超时（默认 2.5s）由 simulateBattleProRaced 内部处理：超时即升代次
      // 作废底层作业，绝不让被放弃的作业空占 worker 至 90s 兜底线（P1-4）。
      const pro = simProAllowed(mine, opp)
        ? await simulateBattleProRaced(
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
              anomalies: parsed.anomalies,
            },
            iterations,
          )
        : null;
      if (simProResultReady(pro)) {
        const sum = summarizeSimResult(pro, knownHealth);
        return bestMine ? { ...sum, bestMine } : sum;
      }
    } catch (e) {
      console.warn('[simulate-bg-battle] pro failed', e);
    }
    // 异常局禁止回退 basic（P0-2）：basic 不建模异常，回退即系统性错报，宁可无结果
    if (!simBasicFallbackAllowed(parsed.anomalies)) return null;
    const r = simulateBattle(mine, opp, myTier, oppTier, iterations, undefined, {
      myHealth,
      oppHealth,
      damageCapKnown,
      damageCap,
    });
    const sum = summarizeSimResult(r, knownHealth);
    return bestMine ? { ...sum, bestMine } : sum;
  });

  // 注意：CSV 导出**有意不做**主播模式脱敏——这是用户主动发起的本地数据导出，
  // 语义是"完整个人存档"，与屏幕/直播采集的展示口径（buildState/get-matches 已脱敏）不同。
  handleIpc('export-matches-csv', async () => {
    try {
      const opts = matchesCsvSaveDialogOpts();
      const dialogParent = nativeDialogParent(mainWin);
      const res = dialogParent
        ? await dialog.showSaveDialog(dialogParent, opts)
        : await dialog.showSaveDialog(opts);
      const filePath = saveDialogFilePath(res);
      if (!ipcNonEmpty(filePath)) return ipcCanceled();
      writeFileAtomic(filePath, matchesToCsv(appCtx.matches.list()));
      return ipcSavedPath(filePath);
    } catch (err) {
      console.warn('[export] csv', err);
      return ipcWrite();
    }
  });

  // 备份原样保留真实对手名；settings 密钥仍是 safeStorage 密文，跨机器恢复需重新输入。
  handleIpc('backup-data', async () => {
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
      appCtx.arenaContainsGeneration++;
      if (hasActiveTimer(appCtx.arenaContainsTimer)) {
        clearTimeout(appCtx.arenaContainsTimer);
        appCtx.arenaContainsTimer = null;
      }
      if (!arenaFlushOk(appCtx.arenaStore.flush())) throw new Error('arena flush failed');
      appCtx.tracker.flushPersistence();
      const stamp = backupDirStamp(new Date().toISOString());
      const finalDir = backupDestDir(parent, stamp);
      tempDir = backupStagingDir(parent, process.pid, Date.now());
      fs.mkdirSync(tempDir, { recursive: false });
      const userData = app.getPath('userData');
      const copiedNames = backupCopyUserDataFiles(BACKUP_USER_DATA_FILES, userData, tempDir, {
        exists: (p) => fs.existsSync(p),
        copy: (src, dest) => fs.copyFileSync(src, dest, fs.constants.COPYFILE_EXCL),
      });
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
  handleIpc('save-share-image', async (_e, dataURL: unknown) => {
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

  handleIpc('encode-deck', (_e, raw: unknown) => {
    const def = parseEncodeDeck(raw);
    if (!def) return ipcBadData();
    try {
      return { ...ipcOk(), code: encodeDeckstring(def) };
    } catch (err) {
      return ipcErr(ipcCaughtError(err));
    }
  });

  handleIpc('import-opp-from-match', (_e, raw: unknown) => {
    const key = parseCardId(raw);
    const rec = appCtx.matches.list().find((m) => matchRecordKey(m) === key);
    if (!rec?.oppPlayed?.length) return ipcNotFound();
    const hero = heroDbfForClass(rec.oppClass, (id) => appCtx.cardsDb.get(id));
    if (!hero) return ipcBadCode();
    const cards = playedToDeckCards(rec.oppPlayed, (id) => appCtx.cardsDb.get(id));
    if (!cards.length) return ipcNoDeck();
    try {
      const code = encodeDeckstring({ format: 2, heroes: [hero], cards, sideboards: [] });
      const err = appCtx.tracker.importOpponentDeck(code);
      return ipcImportResult(err);
    } catch (err) {
      return ipcCaughtError(err);
    }
  });

  handleIpc('export-match-replay', async (_e, raw: unknown) => {
    const key = parseCardId(raw);
    const rec = appCtx.matches.list().find((m) => matchRecordKey(m) === key);
    if (!rec) return ipcNotFound();
    try {
      const opts = {
        title: 'HearthMate replay',
        defaultPath: `hearthmate-replay-${key.replace(/[^A-Za-z0-9_-]/g, '').slice(0, 24) || 'match'}.json`,
        filters: [{ name: 'JSON', extensions: ['json'] }],
      };
      const dialogParent = nativeDialogParent(mainWin);
      const res = dialogParent
        ? await dialog.showSaveDialog(dialogParent, opts)
        : await dialog.showSaveDialog(opts);
      const filePath = saveDialogFilePath(res);
      if (!ipcNonEmpty(filePath)) return ipcCanceled();
      writeFileAtomic(
        filePath,
        JSON.stringify(
          {
            version: 1,
            exportedAt: Date.now(),
            record: rec,
          },
          null,
          2,
        ),
      );
      return ipcSavedPath(filePath);
    } catch (err) {
      console.warn('[export] replay', err);
      return ipcWrite();
    }
  });

  handleIpc('search-cards', (_e, raw: unknown) => {
    const q = parseCardSearch(raw);
    if (q.query.length < 2 && !q.cardClass) return [];
    return appCtx.cardsDb.searchCollectible(q.query, 80, q).map((c) => ({
      cardId: c.id,
      name: c.name,
      cost: c.cost,
      dbfId: c.dbfId,
      ...(c.rarity ? { rarity: c.rarity } : {}),
      ...(c.cardClass ? { cardClass: c.cardClass } : {}),
      ...(c.type ? { type: c.type } : {}),
    }));
  });

  handleIpc('get-collection', () => {
    const decks = appCtx.deckLib.list().map((d) => {
      let cards: { cardId?: string; dbfId?: number; name?: string; cost?: number }[];
      try {
        cards = decodeDeckstring(d.code).cards.map(([dbf]) => {
          const c = appCtx.cardsDb.getByDbf(dbf);
          return { cardId: c?.id, dbfId: dbf, name: c?.name, cost: c?.cost };
        });
      } catch {
        cards = [];
      }
      return { cards };
    });
    return buildCollectionLedger({
      decks,
      matches: appCtx.matches.list(),
      lookup: (id) => {
        const c = appCtx.cardsDb.get(id);
        if (!c) return undefined;
        return {
          name: c.name,
          cost: c.cost,
          dbfId: c.dbfId,
          cardClass: c.cardClass,
          rarity: c.rarity,
          type: c.type,
        };
      },
    });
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
  appCtx.arenaStore = new ArenaStore(userDataFile(userData, 'arena.json'));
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
      appCtx.arenaStore.beginRun(ev.runKey, ev.ts);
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
  appCtx.metaStats.loadFromFiles(userThenBundledJson(userData, app.getAppPath(), 'meta-stats.json'));
  // Firestone 公开统计（默认关闭；缓存目录 cloud-cache）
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
      if (arenaModeKnown(mode) && appCtx.arenaStore.setCurrentMode(mode, m.ts)) appCtx.arenaRevision++;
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
    void appCtx.cardsDb.load(locale).then(() => broadcast());
  }

  if (smokeShouldNoteRenderer(SMOKE)) {
    appCtx.smokePendingContents = new Set<WebContents>();
    for (const w of [mainWin, overlayWin]) {
      if (!windowIsOpen(w)) continue;
      const wc = w.webContents;
      if (smokeRendererNeedsPending(appCtx.smokeReadyContents, wc)) appCtx.smokePendingContents.add(wc);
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
        finishSmoke(false, `timeout pending=${smokeTimeoutPendingCount(appCtx.smokePendingContents)}`);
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

bootstrap();
