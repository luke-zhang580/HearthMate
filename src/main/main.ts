import {
  app,
  BrowserWindow,
  crashReporter,
  dialog,
  globalShortcut,
  protocol,
  screen,
  type WebContents,
} from 'electron';
import { CardArtCache } from './cardArtCache';
import { CARD_ART_SCHEME } from '../shared/cardArt.js';
import { execFile, spawn } from 'node:child_process';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import { arenaModeFromGameType } from './arenaStore';
import { matchesShareDeckList } from './deckstring';
import { LogWatcher, logIngestErrorText } from './hs/logWatcher';
import { metaStatsOrNull, metaStatsSampleFlag } from './metaStats';
import {
  mergeBgHeroCloudStats,
  withMergedBgHeroCloud,
  cloudArchetypesRecord,
  cloudConstructedView,
  cloudStateShouldAttach,
  cloudConstructedSliceShouldAttach,
  cloudMapIfNonEmpty,
  cloudMapSize,
  arenaClassLadderOf,
} from './cloudStats';
import { redactSettings } from './settingsSchema';
import { LOG_DIR_NAME, RollingFileLogger, installConsoleFileLogger } from './logFile';
import { httpOverlayListenReady } from './httpOverlay';
import {
  memStateForWire,
  memoryReaderStateOrDetached,
  resolveSidecarManifest,
  withArenaDeckFrameStats,
} from './memoryReader';
import { arenaRunsView } from './arenaRuns';
import { pickArenaStatBundle, arenaStatsAsMeta, mergeArenaMetaInto } from './arenaPickScore';
import { lookupOppMmr } from './bgLeaderboard';
import {
  applyOverlayGeometry,
  createMainWindow,
  createOverlayWindow,
  destroyExtraWindows,
  extraDeckWindowReady,
  hsWindowVM,
  initMainWindows,
  liveAppWindows,
  mainWin,
  refitExtraWindowsToDisplays,
  syncExtraWindows,
  updateOverlayVisibility,
} from './mainWindows';
import { registerIpcSenderRole } from './mainIpc';
import { registerAppIpc } from './mainIpcHandlers';
import {
  cancelArenaContainsTimer,
  initArenaParser,
  wireArenaQueuedDeck,
} from './mainBoot/bootArena';
import { ensureHsLogConfig, hardenRendererSession } from './mainBoot/bootEnv';
import { installSmokeRendererProbes } from './mainBoot/bootSmoke';
import { initStatsServices } from './mainBoot/bootStats';
import { initAppStores, loadCardsOnReady, runDeferredStoreBoot } from './mainBoot/bootStores';
import { initTracker } from './mainBoot/bootTracker';
import {
  initMainCloud,
  refreshBgLeaderboard,
  stopCloudStats,
  scheduleConstructedDeckRefresh,
  syncCloudStats,
  arenaStatMaps,
  buildArenaOffer,
  currentArenaHeroClass,
  ensureArenaClassStats,
} from './mainCloud';
import {
  applyNetworkFetch,
  applyProxySettings,
  initMainIntegrations,
  maybeObsRecord,
  syncObsClient,
  syncTwitchBot,
  encryptSecretForDisk,
  syncHttpOverlay,
  syncMemoryReader,
} from './mainIntegrations';
import {
  initMainShell,
  registerOverlayHotkey,
  createTray,
  destroyTray,
  syncTray,
  syncTrayMenu,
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
import { userThenBundledJson } from './fsSafe';
import { formatMaskOpponentN, maskOpponentNames, streamerShouldMaskState } from './streamerMode';
import {
  detectHsInstallDirsAsync,
  hsDirCacheFresh,
  pickHsInstallDir,
  hsInstallCandidates,
  hsPathIfKnown,
  hsProcessAllowsAction,
  hsProcessCheckAllowed,
  hsProcessErrorShouldAnnounce,
  hsProcessExecFailed,
  hsProcessJustExited,
  hsProcessListedInTasklist,
  hsProcessStateShouldBroadcast,
  stdoutOrEmpty,
  HS_PROCESS_CHECK_MS,
  HS_TASKLIST_TIMEOUT_MS,
  tasklistExePath,
  type HsDirCacheEntry,
} from './hsPath';
import { powerCatchupFinal } from './tracker';
import { twitchBotConnected } from './twitchBot';
import { shutdownBgSimPro } from './bgSimPro';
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
  shouldFlashTurn,
  stateContentKey,
  hasActiveTimer,
  processIsQuitting,
  whenEnabled,
  shouldStayAliveForTray,
  windowIsOpen,
  windowContentsSendable,
  BROADCAST_DEBOUNCE_MS,
} from './overlayPolicy';
import {
  parseSmokeResultFile,
  smokeCleanupScript,
  smokeCoverageLine,
  smokeExitLogLine,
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
  secondInstanceShouldRefreshSidecar,
} from './smokeArgs';
import { readPackageVersion, resolveUpdateRepo, updateSourceConfigured } from './version';
import type { AppSettings, AppState, DeckVM, GameVM, OppVM, StoreIssue } from './types';
import { createAppContext, type AppContext, type AppStateWire } from './mainContext';
import { MemoCell, dayKeyOf, memoKey, refId } from './mainState';
import {
  STATE_SHARD_CHANNEL,
  mergeSentShards,
  splitStateShards,
  stateShardDelta,
  type StateShards,
} from './stateShards';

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

/**
 * 崩溃转储落盘（M8）。
 *
 * 原生崩溃（GPU / 渲染进程 OOM / Chromium 内部）在 JS 层完全看不到，日志文件里
 * 只会是「上一行之后什么都没有」。crashReporter 把 minidump 写到 userData/Crashpad，
 * 与诊断包里的日志合在一起才够定位。**绝不上传**：没有服务端，也不该有。
 * 必须在 app ready 之前 start。
 */
try {
  crashReporter.start({ uploadToServer: false, compress: true });
} catch (err) {
  console.warn('[boot] crashReporter unavailable', err instanceof Error ? err.message : err);
}

/**
 * 日志落盘（M1）必须在这里装：smoke 已经把 userData 换到临时目录，而下面的
 * UPDATE_REPO 解析、bootstrap、whenReady 链都会 console，装晚一行就取不到证。
 */
try {
  appCtx.logger = new RollingFileLogger(path.join(app.getPath('userData'), LOG_DIR_NAME));
  installConsoleFileLogger(appCtx.logger);
} catch {
  /* 日志目录不可写（只读介质 / 权限）：降级为纯 console，绝不因此起不来 */
}

/** 更新检查源（GitHub releases/latest）；空串则跳过更新检查（设置页开关呈禁用态）。
 * 2026-09-03 裁决：仓库私有（匿名 API 404）、放弃发版流程 → 按 D3「收费即弃用」默认不配置。
 * E-07：不再硬编码——环境变量 HEARTHMATE_UPDATE_REPO 优先，其次 package.json `hearthmate.updateRepo`
 * （构建期常量），见 version.ts resolveUpdateRepo 与 README「更新检查源」；404 已按无发行版静默。 */
const UPDATE_REPO = resolveUpdateRepo(process.env, () =>
  fs.readFileSync(path.join(app.getAppPath(), 'package.json'), 'utf8'),
);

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
    if (app.isPackaged) {
      const sidecar = resolveSidecarManifest(path.join(process.resourcesPath, 'sidecar'));
      if (smokePackagedSidecarMissing(app.isPackaged, sidecar)) {
        finishSmoke(false, 'sidecar-manifest');
        return;
      }
    }
    finishSmoke(true);
  }
}

/**
 * 炉石安装目录解析（M5）。
 *
 * 此前：命中与未命中都只缓存 5 s，于是没装炉石（或装在非常规路径）的机器上，
 * 每 5 s 就在主线程同步扫 125 条候选路径、再同步整读数 MB 的 Battle.net product.db。
 * 现在：命中给 10 min 长缓存；未命中按 2 的幂退避到 5 min 封顶；product.db 改成
 * **异步**探测，结果缓存下来供下一次 pick 使用，主线程里再不做那次大文件读。
 */
function resolveHsDir(): string {
  const settingsPath = appCtx.settings.all.hsPath;
  const now = Date.now();
  const prev = hsDirCache;
  if (prev && hsDirCacheFresh(prev, settingsPath, now)) return prev.dir;
  const dir = pickHsInstallDir(
    hsInstallCandidates(settingsPath),
    (p) => fs.existsSync(p),
    // 只用上一次异步探测的结果；绝不在这里同步读 product.db
    () => productDbDirs,
  );
  const missStreak = dir ? 0 : (prev?.settingsPath === settingsPath ? prev.missStreak : 0) + 1;
  hsDirCache = { settingsPath, dir, at: now, missStreak };
  if (!dir) scheduleProductDbProbe();
  return dir;
}

/**
 * 异步探一次 product.db（M5）：同一时刻只跑一个，拿到新结果才作废缓存并广播，
 * 让下一次 resolveHsDir 把它并进候选。探不到就什么也不做，等退避到期再说。
 */
function scheduleProductDbProbe(): void {
  if (productDbProbeInFlight) return;
  productDbProbeInFlight = true;
  void detectHsInstallDirsAsync()
    .then((dirs) => {
      productDbProbeInFlight = false;
      if (dirs.length === productDbDirs.length && dirs.every((d, i) => d === productDbDirs[i])) {
        return;
      }
      productDbDirs = dirs;
      hsDirCache = null;
      broadcast();
    })
    .catch(() => {
      productDbProbeInFlight = false;
    });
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
  const src = appCtx.settings.all;
  if (redactedSettingsMemo?.src === src) return redactedSettingsMemo.out;
  const out = redactSettings(src);
  redactedSettingsMemo = { src, out };
  return out;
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

let cachedAppVersion: string | undefined;
let hsDirCache: HsDirCacheEntry | null = null;
/** product.db 异步探测的最近结果（M5）；空数组表示还没探到 */
let productDbDirs: string[] = [];
let productDbProbeInFlight = false;
let deckRecordMemo: {
  key: string;
  record: { w: number; l: number; rate: number } | undefined;
} | null = null;
/** 按版本号记忆化的重字段（M-04 / M-08 / M-19）：内容只随 key 变，帧间复用同一引用 */
const metaStatsMemo = new MemoCell<AppStateWire['metaStats']>();
const metaSourcesMemo = new MemoCell<AppStateWire['metaStatsSources']>();
const cloudArchetypesMemo = new MemoCell<NonNullable<AppStateWire['cloud']>['archetypes']>();
const sessionMemo = new MemoCell<AppStateWire['session']>();
/** M3：整块 cloud 按输入键记忆化，分片广播靠引用不变判定「未变」 */
const cloudMemo = new MemoCell<AppStateWire['cloud']>();
/** 脱敏设置按源对象引用记忆化：SettingsStore.all 只在 set() 时换引用 */
let redactedSettingsMemo: { src: AppSettings; out: AppSettings } | null = null;

/** 本地 meta（可选叠加当前竞技场模式的云表）：metaStatsRevision / 模式 / 职业 / arenaRevision 变化才重算 */
function buildMetaStats(game: GameVM): AppStateWire['metaStats'] {
  const mode = arenaModeFromGameType(game.gameType);
  const key = memoKey(
    appCtx.metaStatsRevision,
    mode,
    mode ? game.myClass : '',
    appCtx.arenaRevision,
  );
  return metaStatsMemo.get(key, () => {
    const base = metaStatsOrNull(appCtx.metaStats.isEmpty(), appCtx.metaStats.toMap());
    if (!mode) return base;
    return mergeArenaMetaInto(
      base,
      arenaStatsAsMeta(
        pickArenaStatBundle({ runMode: mode, heroClass: game.myClass, maps: arenaStatMaps() }).map,
      ),
    );
  });
}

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

/**
 * 战绩 / 卡组库 / 品质档案 / 竞技场的存档问题（D-02 / D-09 / D-01，竞技场为 2026-09-10 审阅 P2-16）；
 * 无问题时缺省，避免每帧多一个空数组
 */
function storeIssuesOf(ctx: AppContext): StoreIssue[] | undefined {
  const issues = [
    ...(ctx.matches?.issues() ?? []),
    ...(ctx.deckLib?.issues() ?? []),
    ...(ctx.tracker?.quality.issues() ?? []),
    ...(ctx.arenaStore?.issues() ?? []),
    ...(ctx.settings?.issues() ?? []),
  ];
  return issues.length ? issues : undefined;
}

/** 完整快照（含 i18n 字典）：get-state 用；广播帧走 buildState（字典另经 'i18n' 通道按需补发） */
function buildFullState(): AppState {
  return { ...buildState(), i18n: appCtx.i18n.all };
}

/** AppState.cloud 的构造（由 buildState 按输入键记忆化调用，M3） */
function buildCloudState(): AppState['cloud'] {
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
      // Map 实例随云刷新整体替换：以 cloudRefreshGeneration + 尺寸为版本，不再每帧重建 Record
      cloud.archetypes = cloudArchetypesMemo.get(
        memoKey(appCtx.cloudRefreshGeneration, archetypesMap.size, appCtx.cloudStatsFetchedAt),
        () => cloudArchetypesRecord(archetypesMap),
      );
    }
    if (cloudConstructedSliceShouldAttach(appCtx.cloudConstructedLoaded)) {
      cloud.constructed = cloudConstructedView({
        format: appCtx.cloudConstructedFormat,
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
  // D12：原型库按补丁比对给过期提醒——archetypes.json 的 patch 与上游 currentArenaMetaPatch
  // 主版本不同即视为过期（小版本只动数值平衡，不算）。信息不全时不下结论。
  if (appCtx.tracker?.archetypes?.isStale(appCtx.upstreamConstructedPatch)) {
    (cloud ??= {}).archetypesStale = true;
    // 状态页文案要说清「标注补丁 {p}」，否则用户无从判断本地库落后多少
    const patch = appCtx.tracker.archetypes.patchTag();
    if (patch) cloud.archetypesPatch = patch;
  }
  return cloud;
}

function buildState(): AppStateWire {
  const now = Date.now();
  // 每帧只取一次（M-11 / T-19 / T-06）：gameVM / effects / board 多处复用，不重算
  const game = appCtx.tracker.gameVM();
  const deck = withDeckRecord(appCtx.tracker.deckVM());
  const effects = appCtx.tracker.effectsVM();
  const board = appCtx.tracker.boardVM();
  // 同理只取一次：hs.arenaSeason 与 hs.arenaRunsTotal 都从这一份里拿
  const arenaRuns = appCtx.arenaStore ? arenaRunsView(appCtx) : undefined;
  let bg = appCtx.tracker.bgVM();
  // 注入 Firestone 战棋英雄场均/前四（仅展示用，不影响本地模拟）
  if (instancePresent(bg)) {
    bg = withMergedBgHeroCloud(bg, mergeBgHeroCloudStats(bg.heroes, appCtx.cloudBgHeroes));
    // 英雄选择阶段的候选也要叠同一份云端场均，决策就发生在选之前（WP-D）
    if (bg.heroPicks?.length) {
      bg = { ...bg, heroPicks: mergeBgHeroCloudStats(bg.heroPicks, appCtx.cloudBgHeroes) };
    }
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
  // M3：整块按「输入引用 + 标量」记忆化——输入没变就复用同一引用，分片广播据此判定未变，
  // 不再每帧重建对象、也不再参与任何序列化。
  const cloud = cloudMemo.get(
    memoKey(
      appCtx.settings.all.cloudStatsEnabled,
      !!appCtx.cloudStats?.cloudDegraded(),
      appCtx.cloudRefreshGeneration,
      refId(appCtx.cloudArchetypes),
      cloudMapSize(appCtx.cloudArchetypes),
      appCtx.cloudStatsFetchedAt,
      appCtx.cloudStatsUpdatedAt,
      appCtx.cloudConstructedLoaded,
      appCtx.cloudConstructedFormat,
      appCtx.settings.all.constructedRank,
      appCtx.settings.all.constructedTime,
      refId(appCtx.cloudConstructedSelection),
      refId(appCtx.cloudArenaClassOverviewUg),
      refId(appCtx.cloudArenaClassOverviewNormal),
      appCtx.upstreamConstructedPatch,
    ),
    () => buildCloudState(),
  );
  const state: AppStateWire = {
    seq: ++appCtx.stateSeq,
    arenaRevision: appCtx.arenaRevision,
    matchesRevision: appCtx.matchesRevision,
    lang: appCtx.i18n.lang,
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
      logIngestError: logIngestErrorText(
        appCtx.watcher?.ingestError,
        appCtx.tracker?.power.parseErrorReport(),
      ),
      // 冷启动追赶已分块让出主线程（L1）：进度随 status 帧透出，状态页可见「在追赶」
      catchup: appCtx.watcher?.catchupProgress,
      updateAvailable: appCtx.updateAvailable,
      updateCheckError: appCtx.updateCheckError,
      hotkeyRegisterError: appCtx.hotkeyRegisterError,
      autoLaunchError: appCtx.autoLaunchError,
      pendingMatchWrites: appCtx.tracker.pendingMatchWritesVM(),
      storeIssues: storeIssuesOf(appCtx),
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
      // Twitch 登录失败（已停重连）：状态页据此提示换 OAuth 令牌（A-17）
      twitchAuthError: whenEnabled(appCtx.settings.all.twitchEnabled, appCtx.twitchBot?.authError),
      // OBS 非本机地址未 opt-in 被拒连：明确提示而非只在控制台 warn（A-18）
      obsRemoteBlocked: whenEnabled(
        appCtx.settings.all.obsEnabled,
        appCtx.obsClient?.isRemoteBlocked ?? false,
      ),
      // 带 token 的地址不再广播（悬浮层窗口/截图无需知道）；就绪态供状态页展示，
      // 主窗口用 get-http-overlay-url 按需取完整 URL
      httpOverlayReady: whenEnabled(
        appCtx.settings.all.httpOverlayEnabled,
        httpOverlayListenReady(appCtx.httpOverlayFailed, appCtx.httpOverlay?.url),
      ),
      // 跨机器恢复的 token 解不开而重生成：OBS 浏览器源旧地址失效（M-28）
      httpOverlayTokenReset: whenEnabled(
        appCtx.settings.all.httpOverlayEnabled && appCtx.httpOverlayTokenReset,
        true,
      ),
      cloudStatsUpdatedAt: appCtx.cloudStatsUpdatedAt,
      cloudStatsFetchedAt: appCtx.cloudStatsFetchedAt,
      cloudStatsStaleAt: appCtx.cloudStatsStaleAt,
      memReader: whenEnabled(
        appCtx.settings.all.memoryReaderEnabled,
        withArenaDeckFrameStats(
          memStateForWire(memoryReaderStateOrDetached(appCtx.memoryReader?.current)),
          appCtx.arenaDeckFrameStatsPublished,
        ),
      ),
      // 跟窗快照（DIP）：状态页据 mode==='fullscreen' 提示改无边框窗口（O4）
      hsWindow: hsWindowVM(),
      arenaOffer: buildArenaOffer(),
      arenaDraftMode: appCtx.arenaStore?.draftMode(),
      // 按 arenaRevision 等记忆化（arenaRuns.ts）：竞技场页打开前就有值（A-30 / M-08）
      arenaSeason: arenaRuns?.season,
      // 全量轮次数（不限赛季窗口）：普通模式侧栏靠它判断该不该露出竞技场入口。
      // 与 arenaSeason 同一次调用（buildState 按帧跑，别让它算两遍记忆化键）。
      arenaRunsTotal: arenaRuns?.rows.length,
      // 卡牌库哨兵发现未登记新系列：组卡器标准过滤可能已过期，提示位（X-07）；未降级时缺省
      cardSetsDegraded: whenEnabled(appCtx.cardsDb.arenaSetsStatus().degraded, true),
    },
    cardsDb: {
      status: appCtx.cardsDb.status,
      locale: appCtx.cardsDb.locale,
      count: appCtx.cardsDb.count,
      error: appCtx.cardsDb.error,
      relatedError: appCtx.cardsDb.lastRelatedError,
      ...(appCtx.cardsDb.source ? { source: appCtx.cardsDb.source } : {}),
      ...(appCtx.cardsDb.build !== undefined ? { build: appCtx.cardsDb.build } : {}),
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
    game,
    secrets: appCtx.tracker.secretVM(),
    grave: appCtx.tracker.graveVM(),
    board,
    counters: appCtx.tracker.countersVM(),
    effects,
    discover: (() => {
      const d = appCtx.tracker.discoverVM();
      if (!d) return null;
      return { ...d, cards: appCtx.metaStats.attachDiscoverWr(d.cards) };
    })(),
    // 今日会话只随战绩与日历日变（M-19）
    session: appCtx.settings.all.showSession
      ? sessionMemo.get(memoKey(appCtx.matchesRevision, dayKeyOf(now)), () =>
          sessionRecapFrom(appCtx.matches.list(), now),
        )
      : null,
    bg,
    bgPool: appCtx.tracker.bgPoolVM(),
    metaStats: buildMetaStats(game),
    metaStatsSources: metaSourcesMemo.get(memoKey(appCtx.metaStatsRevision), () =>
      metaStatsOrNull(appCtx.metaStats.isEmpty(), appCtx.metaStats.toSourceMap()),
    ),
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

/**
 * i18n 字典不随每帧广播（M-04）：某窗口上次拿到的字典语言与本帧 state.lang 不一致时，
 * 先在同一 IPC 顺序流上补发 'i18n'，preload 端把字典合回 AppState，渲染层契约不变。
 */
function ensureI18nPushed(contents: WebContents, lang: string): void {
  if (appCtx.i18nPushedLang.get(contents) === lang) return;
  contents.send('i18n', appCtx.i18n.all);
  appCtx.i18nPushedLang.set(contents, lang);
}

function noteI18nPushed(contents: WebContents, lang: string): void {
  appCtx.i18nPushedLang.set(contents, lang);
}

/**
 * 单窗口下发（M3）：先补字典、再补该窗口还没拿到的低频分片，最后才推热帧。
 * 顺序不能反——preload 靠「分片先到」把它们合回 AppState，渲染层才看得到 state.settings。
 */
function sendStateToWindow(
  win: BrowserWindow,
  hot: Record<string, unknown>,
  shards: StateShards,
): void {
  if (!windowContentsSendable(win)) return;
  try {
    ensureI18nPushed(win.webContents, String(hot.lang ?? ''));
    const sent = appCtx.shardsPushedTo.get(win.webContents);
    const delta = stateShardDelta(sent, shards);
    if (delta) {
      win.webContents.send(STATE_SHARD_CHANNEL, delta);
      appCtx.shardsPushedTo.set(win.webContents, mergeSentShards(sent, delta));
    }
    win.webContents.send('state', hot);
    appCtx.statePushedTo.add(win.webContents);
  } catch (err) {
    console.warn('[broadcast] send', err);
  }
}

/**
 * 去重指纹：只序列化热帧（对局态）。低频分片已从热帧里拆走，按引用比对，
 * 于是每帧序列化的体量从「settings + metaStats 全表 + cloud + bgPool + 对局态」
 * 降到只剩对局态那几十个字段。
 */
function stateFingerprint(hot: Record<string, unknown>): string {
  return stateContentKey(hot as { seq: number; i18n?: unknown });
}

/** 新窗口 / 刷新后立即补发当前快照（不依赖后续 broadcast） */
function pushStateToWindow(win: BrowserWindow | null): void {
  if (!windowIsOpen(win)) return;
  const state = appCtx.lastSentState ?? buildState();
  const { hot, shards } = splitStateShards(state as unknown as Record<string, unknown>);
  if (!appCtx.lastSentState) {
    appCtx.lastSentState = state;
    try {
      // 与 flushState 同口径：剥离单调 seq 后比对（否则内容去重永远失效）
      appCtx.lastSentJson = stateFingerprint(hot);
    } catch {
      /* stringify 失败则下次 broadcast 全量推 */
    }
  }
  sendStateToWindow(win, hot, shards);
}

function attachRendererSync(win: BrowserWindow): void {
  win.webContents.on('did-finish-load', () => {
    if (!windowIsOpen(win)) return;
    pushStateToWindow(win);
    updateOverlayVisibility();
  });
}

function flushState(state: AppStateWire): void {
  // 云侧刷新调度从 buildState 挪出（REVIEW S1 / M-12：build 不再有网络副作用）。
  // 挂在每次状态下发上（含内容未变的去抖帧），触发节奏与旧行为一致。
  try {
    scheduleConstructedDeckRefresh(state.deck);
    // 模式判定收在 refreshBgLeaderboard 里（bgLeaderboardWanted）：这里再挡一道就有两个真相
    void refreshBgLeaderboard();
    // 竞技场职业云表：缓存缺失时才真正发请求（内部按 ctx/slice 去重在途）
    void ensureArenaClassStats(currentArenaHeroClass());
  } catch (err) {
    console.warn('[flushState] refresh scheduling', err);
  }
  const { hot, shards } = splitStateShards(state as unknown as Record<string, unknown>);
  let json: string | undefined;
  try {
    // 比对内容时剥离单调 seq（seq 每次 build 必变，带上它去重就永远失效）；
    // 实际发送仍用带真实 seq 的热帧，供 preload 端做乱序丢弃
    json = stateFingerprint(hot);
  } catch {
    json = undefined;
  }
  const unchanged = json !== undefined && json === appCtx.lastSentJson;
  appCtx.lastSentState = state;
  if (json !== undefined) appCtx.lastSentJson = json;

  for (const w of liveWindows()) {
    // 热帧没变也要看分片：settings / metaStats 变了而对局态没变是常态（改个设置、云刷新）
    const shardsPending =
      stateShardDelta(appCtx.shardsPushedTo.get(w.webContents), shards) !== null;
    if (unchanged && !shardsPending && appCtx.statePushedTo.has(w.webContents)) continue;
    sendStateToWindow(w, hot, shards);
  }
}

function broadcast(): void {
  if (hasActiveTimer(appCtx.broadcastTimer)) return;
  appCtx.broadcastTimer = setTimeout(() => {
    appCtx.broadcastTimer = null;
    try {
      const state = buildState();
      maybeFlashTurn(state.game);
      maybeObsRecord();
      flushState(state);
      updateOverlayVisibility();
    } catch (err) {
      console.warn('[broadcast]', err);
    }
  }, BROADCAST_DEBOUNCE_MS);
}

/** inGame 且 myTurn 从 false→true 时任务栏闪烁（game 由本帧 buildState 传入，M-11） */
function maybeFlashTurn(game: GameVM): void {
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
    // 读不到也要缓存兜底值（M-10）：否则每帧 buildState 都重复同步读 package.json
    cachedAppVersion = '0.0.0';
    return cachedAppVersion;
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
          const wasRunning = appCtx.hsProcessRunning;
          if (hsProcessStateShouldBroadcast(running, wasRunning, hadDetectionError)) {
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
    buildFullState,
    buildState,
    broadcast,
    flushState,
    noteI18nPushed,
    noteSmokeRendererReady,
    destroyTray,
    createTray,
    registerOverlayHotkey,
    syncTray,
    syncTrayMenu,
    applyAutoLaunch,
    syncClipboardWatch,
    scheduleUpdateCheck,
    syncObsClient,
    syncTwitchBot,
    syncHttpOverlay,
    syncCloudStats,
    applyProxySettings,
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
    // 侧车关闭 / 设置关掉时返回 undefined：跟窗与失焦隐藏自动回落到按显示器逻辑
    hsWindow: () =>
      appCtx.settings.all.memoryReaderEnabled ? appCtx.memoryReader?.current.hsWindow : undefined,
    // 没有托盘时绝不隐藏启动：那等于应用打开了却什么都看不见
    startHidden: () => appCtx.settings.all.startMinimized && appCtx.settings.all.minimizeToTray,
    // 关窗改隐藏之前先确认托盘真在：托盘建失败时照常退出，不留无窗口无托盘的僵尸进程
    trayPresent: () => instancePresent(appCtx.tray),
    isQuitting: () => appCtx.isQuitting,
    registerIpcSenderRole,
    attachRendererSync,
    pollClipboard,
    syncClipboardWatch,
    broadcast,
  });
  hardenRendererSession(app.isPackaged);

  const userData = app.getPath('userData');
  // 卡图磁盘缓存：命中即本地读（离线也有图），未命中才由主进程回源并落盘。
  // 渲染层只需把 img.src 指向 cardArtUrl() 给出的 card-art:// 地址（接线属 WP-F/WP-G）。
  appCtx.cardArt = new CardArtCache(userData);
  protocol.handle(CARD_ART_SCHEME, async (request) => {
    try {
      const url = new URL(request.url);
      // standard scheme 下 `card-art://tile/XXX.png` 的 tile 落在 host 上，其余在 pathname
      const hit = await appCtx.cardArt?.resolvePath(`${url.hostname}${url.pathname}`);
      if (!hit) return new Response(null, { status: 404 });
      return new Response(new Uint8Array(hit.bytes), {
        status: 200,
        headers: { 'Content-Type': 'image/png', 'Cache-Control': 'max-age=86400' },
      });
    } catch (err) {
      console.warn('[card-art]', err instanceof Error ? err.message : err);
      return new Response(null, { status: 500 });
    }
  });
  const appPath = app.getAppPath();
  const storeDeps = { userData, appPath, locale: app.getLocale(), resolveHsDir };
  initAppStores(appCtx, storeDeps);
  // 出网切 Electron net.fetch 并应用代理设置（M4）：必须在 settings 就绪之后、任何云/卡库请求之前
  applyNetworkFetch();
  initArenaParser(appCtx, broadcast);
  const archetypes = initStatsServices(appCtx, { userData, appPath });
  initTracker(appCtx, { userData, archetypes, broadcast });
  wireArenaQueuedDeck(appCtx, broadcast);
  ensureHsLogConfig(appCtx, SMOKE);

  appCtx.watcher = new LogWatcher(
    () => resolveHsDir(),
    () => hsProcessAllowsAction(process.platform, appCtx.hsProcessRunning),
  );
  appCtx.watcher.on('session', (dir: string) => {
    appCtx.tracker.resetSession(dir);
    cancelArenaContainsTimer(appCtx);
    appCtx.arenaQueueDeckCodes.clear();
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
  // L-16：追赶期观战守卫走显式事件，不再由合成日志行经 power-lines 传控制信号
  appCtx.watcher.on('spectate-guard', (begin: boolean) => appCtx.tracker.setSpectateGuard(begin));
  appCtx.watcher.on('power-catchup-end', () => appCtx.tracker.finishPowerCatchup());
  appCtx.watcher.on('status', () => broadcast());

  registerIpc();
  createMainWindow();
  createOverlayWindow();
  // 先开窗再做重 I/O（D-06 / M-09 / A-14）：Firestone 本机解包、Arena.log 一次性修复后台跑，
  // 完成后抬 arenaRevision 广播，窗口与 ctx 保持一致
  runDeferredStoreBoot(appCtx, storeDeps, broadcast);
  const refitOverlayDisplay = () => {
    // 显示器增删 / 分辨率变化：悬浮层重贴跟窗目标（侧车不可用时即主显示器工作区），
    // 独立面板重新夹进可用工作区（M-05）
    applyOverlayGeometry();
    refitExtraWindowsToDisplays();
  };
  screen.on('display-added', refitOverlayDisplay);
  screen.on('display-removed', refitOverlayDisplay);
  screen.on('display-metrics-changed', refitOverlayDisplay);
  if (appRuntimeShouldStart(SMOKE)) {
    if (appCtx.settings.all.extraWindows) syncExtraWindows();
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
  } else {
    startSmokeCoverage();
  }

  loadCardsOnReady(appCtx, SMOKE, broadcast);

  installSmokeRendererProbes(appCtx, SMOKE, finishSmoke);
}

/**
 * smoke 覆盖面（M-13）：除页面能开、renderer-ready、打包版 manifest 外，再实际启动日志 watcher、
 * 创建托盘、注册全局热键——任一步抛错即 SMOKE_FAIL。覆盖面以 SMOKE_COVERAGE 行如实打印；
 * 云 / 侧车 / OBS / Twitch / 进程轮询仍不在 smoke 内（需要外部服务或 Windows 真机）。
 */
function startSmokeCoverage(): void {
  const coverage: Record<string, string> = {};
  const step = (name: string, run: () => void): boolean => {
    try {
      run();
      coverage[name] = 'ok';
      return true;
    } catch (err) {
      coverage[name] = 'fail';
      finishSmoke(false, `coverage-${name} ${err instanceof Error ? err.message : String(err)}`);
      return false;
    }
  };
  if (!step('watcher', () => appCtx.watcher?.start())) return;
  if (!step('tray', () => createTray())) return;
  if (!step('hotkey', () => registerOverlayHotkey())) return;
  // 热键被其它程序占用不算 smoke 失败（环境问题），但要如实标出
  if (appCtx.hotkeyRegisterError) coverage.hotkey = `busy:${appCtx.hotkeyRegisterError}`;
  coverage.skipped = 'cloud,sidecar,obs,twitch,hsProcessPoll';
  console.log(smokeCoverageLine(coverage));
}

/** 停止主进程常驻资源；可重入 */
function shutdown(): void {
  if (appCtx.didShutdown) return;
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
  // 设置的合并写（M6）同样有防抖：退出前冲刷，否则最后一次面板位置丢失
  try {
    appCtx.settings?.flush();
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
  // 日志最后关：上面每一步的失败都要能落盘
  try {
    appCtx.logger?.close();
  } catch {
    /* ignore */
  }
}

/**
 * 进程引导（单实例守卫）：拿不到锁说明已有主实例在运行——立即 app.exit(0) 并
 * return，不注册 whenReady、不建窗、不写 settings、不起任何服务；
 * whenReady 初始化（onAppReady）只会在持锁的主实例上执行。
 */
function bootstrap(): void {
  // 自定义协议必须在 app ready 之前登记（Electron 硬性要求）。
  // standard + secure：让 card-art:// 走标准 URL 解析（有 host/path）且不被当成不安全源。
  protocol.registerSchemesAsPrivileged([
    {
      scheme: CARD_ART_SCHEME,
      privileges: { standard: true, secure: true, supportFetchAPI: true },
    },
  ]);
  if (!singleInstanceLockAcquired(app.requestSingleInstanceLock())) {
    // M-14：smoke 在 bootstrap 前已切到唯一临时 userData，锁按 userData 建立，
    // 所以本分支在 smoke 下实际不可达（smoke 不覆盖单实例互斥）；保留 exit(1) 只是兜底。
    if (smokeShouldNoteRenderer(SMOKE)) console.log('SMOKE_FAIL single-instance-lock');
    app.exit(smokeSingleInstanceExitCode(SMOKE));
    return;
  }

  /**
   * 子进程消亡（M8）：GPU / 工具进程崩了不会走 render-process-gone，
   * 此前完全静默——用户只看到「悬浮层花屏」。至少要留一行可取证的记录。
   */
  app.on('child-process-gone', (_e, details) => {
    console.error(
      `[process] child-process-gone type=${details.type} reason=${details.reason}` +
        (details.exitCode !== undefined ? ` exit=${details.exitCode}` : ''),
    );
    appCtx.logger?.flushSync();
  });

  app.on('render-process-gone', (_e, _contents, details) => {
    console.error(
      `[process] render-process-gone reason=${details.reason} exit=${details.exitCode}`,
    );
    appCtx.logger?.flushSync();
  });

  app.on('second-instance', () => {
    // npm start 会先编新侧车再拉第二实例；主实例不重解析 current.json 就会继续跑旧 HmReader，
    // 状态页停在「未附着 / 未跟随」，悬浮层按工作区铺满，对战面板看起来像消失了。
    if (secondInstanceShouldRefreshSidecar(appCtx.settings.all.memoryReaderEnabled)) {
      appCtx.memoryReader?.setEnabled(true);
    }
    if (windowIsOpen(mainWin)) {
      if (mainWin.isMinimized()) mainWin.restore();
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

  // 初始化任一步抛错不能被进程级「续命」兜底吞掉成无窗口无托盘的僵尸进程（M-02）：
  // 显式提示后退出，再启动时单实例锁也随之释放。
  app
    .whenReady()
    .then(onAppReady)
    .catch((err: unknown) => {
      const message = err instanceof Error ? (err.stack ?? err.message) : String(err);
      console.error('[boot] onAppReady failed:', message);
      if (SMOKE) {
        finishSmoke(false, `onAppReady ${message.split('\n')[0] ?? ''}`);
        return;
      }
      try {
        dialog.showErrorBox('HearthMate failed to start', message);
      } catch {
        /* 无显示环境时仍要退出 */
      }
      shutdown();
      app.exit(1);
    });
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
  // 续命之后可能马上又崩：立刻冲刷，别把最要紧的几行留在队列里
  appCtx.logger?.flushSync();
});
process.on('uncaughtException', (err) => {
  if (SMOKE) {
    console.log('SMOKE_FAIL uncaught-exception');
    console.error(err);
    app.exit(1);
    return;
  }
  console.error('[process] uncaughtException:', err);
  appCtx.logger?.flushSync();
});

bootstrap();
