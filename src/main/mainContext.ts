/**
 * 主进程运行时状态。bootstrap 立刻构造；Settings / Tracker 等 store 由
 * onAppReady 写入。函数显式读写这个对象，不再散落 40+ 个模块级 let。
 *
 * 字段按「谁拥有写权」分组（M-17）：每组注释标出负责写入的模块，其它模块只读；
 * 发现跨组写入（如读接口暗改别组字段）即视为 M-08 类问题。
 */
import type { Tray, WebContents } from 'electron';
import type { ArenaRunsMemo, ArenaRunScoreCache } from './arenaRuns';
import type { ArenaStore } from './arenaStore';
import type { BgLeaderboardRow } from './bgLeaderboard';
import type { CardsDb } from './cards';
import type {
  ArenaCardCloudStat,
  ArenaClassCloudStat,
  BgHeroCloudStat,
  CloudStatsService,
  ConstructedArchetypeCloudStat,
} from './cloudStats';
import type { DeckLibrary } from './deckLibrary';
import type { FirestonePack } from './firestoneExtract';
import type { ArenaLogParser } from './hs/arenaLog';
import type { LogWatcher } from './hs/logWatcher';
import type { HttpOverlayServer } from './httpOverlay';
import type { I18n } from './i18n';
import type { RollingFileLogger } from './logFile';
import {
  createArenaMemoryDeckApplyState,
  type ArenaDeckFrameStats,
  type ArenaMemoryDeckApplyState,
  type MemoryReaderService,
} from './memoryReader';
import type { MetaStatsDb } from './metaStats';
import type { ObsClient } from './obs';
import type { SettingsStore } from './settings';
import type { StateShards } from './stateShards';
import type { MatchStore } from './stats';
import type { Tracker } from './tracker';
import type { TwitchBot } from './twitchBot';
import type { AppState } from './types';

/** 下发到窗口的 state：i18n 字典不随每帧广播，另走 'i18n' 通道（M-04），preload 端合并回 AppState */
export type AppStateWire = Omit<AppState, 'i18n'>;

export class AppContext {
  // --- bootstrap / smoke（写：main.ts bootstrap / finishSmoke；onAppReady 之前就会碰到） ---
  smokeUserDataDir = '';
  smokeExitTimer: ReturnType<typeof setTimeout> | null = null;
  readonly smokeReadyContents = new WeakSet<WebContents>();
  smokePendingContents: Set<WebContents> | null = null;
  smokeFinished = false;
  /** 退出清理只跑一次（before-quit / will-quit 都可能进） */
  didShutdown = false;
  /** 滚动文件日志（M1）：bootstrap 期装好，console.* 全走它 */
  logger: RollingFileLogger | null = null;

  // --- 核心 store（写：mainBoot/bootStores / bootStats / bootTracker / bootArena，onAppReady 赋值一次） ---
  settings!: SettingsStore;
  i18n!: I18n;
  cardsDb!: CardsDb;
  metaStats!: MetaStatsDb;
  /**
   * metaStats 内容版本：loadFromFiles / mergeExternal 之后由写入方 +1（mainCloud / refresh-cards），
   * buildState 据此记忆化 toMap()/toSourceMap()（M-04）。
   */
  metaStatsRevision = 0;
  /** metaStats 当前是否已合并过云数据（true 才需要在卡组切换时重读本地文件，M-26） */
  metaStatsHasCloud = false;
  tracker!: Tracker;
  matches!: MatchStore;
  /** matches.json 绝对路径（clear-matches 备份用；与 MatchStore 构造参数同源） */
  matchesFile = '';
  deckLib!: DeckLibrary;
  arenaStore!: ArenaStore;
  arenaParser!: ArenaLogParser;

  // --- 云统计（写：mainCloud.ts；bootStats 构造 cloudStats） ---
  /** Firestone 公开统计服务（可选） */
  cloudStats: CloudStatsService | null = null;
  firestonePack: FirestonePack | undefined;
  cloudBgHeroes: Map<string, BgHeroCloudStat> | null = null;
  bgLeaderboardRows: BgLeaderboardRow[] = [];
  bgLeaderboardFetchedAt = 0;
  /** Firestone patches 配置里的当前补丁日（ms）；赛季摘要窗口起点 */
  arenaPatchStartMs: number | undefined;
  /** 上游当前构筑补丁版本（patches.json 的 version，如 `36.6`）；原型库过期判定只比它的主版本 */
  upstreamConstructedPatch: string | undefined;
  cloudArenaCards: Map<string, ArenaCardCloudStat> | null = null;
  cloudArenaUgCards: Map<string, ArenaCardCloudStat> | null = null;
  cloudArenaClassNormal = new Map<string, Map<string, ArenaCardCloudStat>>();
  cloudArenaClassUg = new Map<string, Map<string, ArenaCardCloudStat>>();
  cloudArenaClassOverviewNormal: Map<string, ArenaClassCloudStat> | null = null;
  cloudArenaClassOverviewUg: Map<string, ArenaClassCloudStat> | null = null;
  arenaClassFetchKey: string | null = null;
  cloudArchetypes: Map<string, ConstructedArchetypeCloudStat> | null = null;
  cloudConstructedLoaded = false;
  cloudConstructedFormat: 'standard' | 'wild' = 'standard';
  cloudConstructedSelection: CloudStatsService['constructedSelection'];
  cloudStatsUpdatedAt: number | undefined;
  cloudStatsFetchedAt: number | undefined;
  /** 全部端点 stale 回落时所用缓存的落盘时间；与 fetchedAt 严格分离，不得互相冒充 */
  cloudStatsStaleAt: number | undefined;
  /** 卡图磁盘缓存（card-art:// 协议的数据层）；app ready 后建立 */
  cardArt: import('./cardArtCache').CardArtCache | undefined;
  cloudRefreshTimer: ReturnType<typeof setInterval> | null = null;
  cloudDeckRefreshTimer: ReturnType<typeof setTimeout> | null = null;
  cloudConstructedDeckKey = '';
  cloudRefreshGeneration = 0;
  cloudStartupTimer: ReturnType<typeof setTimeout> | null = null;

  // --- 竞技场 / 战绩修订（写：bootArena / bootTracker / mainIntegrations / mainIpcHandlers / mainCloud 抬版本） ---
  arenaContainsTimer: ReturnType<typeof setTimeout> | null = null;
  arenaContainsGeneration = 0;
  arenaRevision = 0;
  matchesRevision = 0;
  /** get-arena-runs / hs.arenaSeason 共用的记忆化结果（按 arenaRevision + matchesRevision 等键），见 arenaRuns.ts */
  arenaRunsMemo: ArenaRunsMemo | null = null;
  /** 每轮评分缓存（run id → 输入指纹 + 评分结果），只重算输入变化的轮次 */
  readonly arenaRunScoreCache: ArenaRunScoreCache = new Map();
  /** 侧车权威牌集写入状态（上次指纹按 run 复位）+ A-01 影响度量计数 */
  readonly arenaMemoryDeckApply: ArenaMemoryDeckApplyState = createArenaMemoryDeckApplyState();
  /** 影响度量的低频快照：只在汇总日志节拍刷新，避免每帧 state 变化 */
  arenaDeckFrameStatsPublished: ArenaDeckFrameStats | undefined;
  arenaDeckFrameStatsLogAt = 0;
  arenaDeckFrameStatsLogKeys = 0;
  /** Decks.log 竞技场开局码：卡库未就绪时先挂 deckId→code，load 后再冲刷 */
  readonly arenaQueueDeckCodes = new Map<string, string>();

  // --- 炉石进程 / 日志（写：main.ts checkHsProcess / bootEnv） ---
  watcher: LogWatcher | null = null;
  hsProcessRunning = false;
  hsProcessCheckInFlight = false;
  hsProcessDetectionError = false;
  logConfigChanged = false;
  logConfigError: string | undefined;
  hsCheckTimer: ReturnType<typeof setInterval> | null = null;

  // --- 窗口 / 托盘 / 剪贴板 / 更新（写：mainShell.ts；lastMyTurn / lastInGame 由 main.ts / mainIntegrations） ---
  /** 真正退出中（避免托盘 hide 与 quit 互相死循环） */
  isQuitting = false;
  tray: Tray | null = null;
  /** 上一帧 myTurn，用于回合闪烁检测 */
  lastMyTurn = false;
  /** 上一帧 inGame，用于 OBS 自动录制起停 */
  lastInGame = false;
  updateAvailable: string | undefined;
  /** 最近一次更新检查失败；成功后清掉 */
  updateCheckError: string | undefined;
  /** 全局热键注册失败时记录加速键串；注册成功或未配置时清空（D4） */
  hotkeyRegisterError: string | undefined;
  /** 开机自启设置写入失败信息；成功后清空（D4） */
  autoLaunchError: string | undefined;
  clipboardTimer: ReturnType<typeof setInterval> | null = null;
  /** 当前剪贴板轮询间隔，避免无谓重建 timer */
  clipboardPollInterval = 0;
  lastClipboardText = '';
  updateCheckScheduled = false;
  updateCheckTimer: ReturnType<typeof setTimeout> | null = null;
  /** 对手重逢战绩缓存：仅在 oppName 变化或新战绩写入时重算 */
  rematchCache: { name: string; history?: { wins: number; losses: number } } | null = null;

  // --- 集成（写：mainIntegrations.ts） ---
  /** 实验性只读内存侧车 */
  memoryReader: MemoryReaderService | null = null;
  /** 炉石强退后必须先观察到 tracker 清场，防止重启时旧 inGame 状态重新开录。 */
  obsAwaitingFreshGameState = false;
  obsClient: ObsClient | null = null;
  obsStopTimer: ReturnType<typeof setTimeout> | null = null;
  obsQuitSettled = false;
  twitchBot: TwitchBot | null = null;
  httpOverlay: HttpOverlayServer | null = null;
  httpOverlayTokenFile = '';
  /** HTTP overlay 启动失败标记（端口占用等） */
  httpOverlayFailed = false;
  httpOverlayReadyTimer: ReturnType<typeof setTimeout> | null = null;
  /**
   * http-overlay.token 曾持久化但本机解不开（跨机器恢复的 safeStorage 密文）而被重新生成：
   * OBS 浏览器源旧地址已失效，状态页据此提示（M-28）。用户轮换 token 或重启后清掉。
   */
  httpOverlayTokenReset = false;

  // --- 状态广播（写：main.ts flushState / pushStateToWindow） ---
  /** state 单调序号：渲染端/preload 用它丢弃乱序到达的旧快照（防"旧盖新"） */
  stateSeq = 0;
  broadcastTimer: ReturnType<typeof setTimeout> | null = null;
  /** 上次已推送状态的序列化，用于跳过无变化 IPC */
  lastSentJson = '';
  lastSentState: AppStateWire | null = null;
  /** 已收到过当前快照的 webContents（刷新后同一对象需靠 did-finish-load 补发） */
  readonly statePushedTo = new WeakSet<WebContents>();
  /** 各 webContents 最近收到的 i18n 字典语言；与 state.lang 不一致时先补发字典（M-04） */
  readonly i18nPushedLang = new WeakMap<WebContents, string>();
  /** 各 webContents 最近收到的低频分片（按引用比对，M3）；新窗口缺省即全量补发 */
  readonly shardsPushedTo = new WeakMap<WebContents, StateShards>();
}

export function createAppContext(): AppContext {
  return new AppContext();
}
