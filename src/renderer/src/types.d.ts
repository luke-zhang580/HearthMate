/**
 * 渲染层全局类型：与主进程共享的 VM 形状直接来自 src/shared/types.ts（import() 类型别名，
 * 不再手工镜像）；本文件只保留渲染层独有的声明（ArenaPickVM/ArenaRunVM、宿主桥 API）。
 */
type CardVM = import('../../shared/types.js').CardVM;

type CreatedCardVM = import('../../shared/types.js').CreatedCardVM;

type SideboardGroupVM = import('../../shared/types.js').SideboardGroupVM;

type DeckVM = import('../../shared/types.js').DeckVM;

type OwnHandCardVM = import('../../shared/types.js').OwnHandCardVM;

type OppCardVM = import('../../shared/types.js').OppCardVM;

type PossibleCardVM = import('../../shared/types.js').PossibleCardVM;

type OppHandCardVM = import('../../shared/types.js').OppHandCardVM;

type OppSummonedVM = import('../../shared/types.js').OppSummonedVM;

type OppVM = import('../../shared/types.js').OppVM;

type DeckKnownCardVM = import('../../shared/types.js').DeckKnownCardVM;

type GameVM = import('../../shared/types.js').GameVM;

type DiscoverCardVM = import('../../shared/types.js').DiscoverCardVM;

type DiscoverVM = import('../../shared/types.js').DiscoverVM;

type SessionRecapVM = import('../../shared/types.js').SessionRecapVM;

/* ---- 计数器显隐模式（与 hs/specialCounters 同口径；typecheck 契约锁定） ---- */
type CounterVis = 'auto' | 'always' | 'never';
type SpecialCounterId = import('../../shared/counters.js').SpecialCounterId;
type CounterSideModes = import('../../shared/counters.js').CounterSideModes;
type CounterModes = import('../../shared/counters.js').CounterModes;

type AppSettings = import('../../shared/types.js').AppSettings;
type UserSkinPreset = import('../../shared/skin.js').UserSkinPreset;
type UserSkinPresetSelection = import('../../shared/skin.js').UserSkinPresetSelection;

type SecretCardVM = import('../../shared/types.js').SecretCardVM;

type SecretVM = import('../../shared/types.js').SecretVM;

type GraveCardVM = import('../../shared/types.js').GraveCardVM;

type GravePoolCardVM = import('../../shared/types.js').GravePoolCardVM;

type GravePoolBadgeVM = import('../../shared/types.js').GravePoolBadgeVM;

type GravePoolsVM = import('../../shared/types.js').GravePoolsVM;

type GraveVM = import('../../shared/types.js').GraveVM;

type BoardMinionVM = import('../../shared/types.js').BoardMinionVM;

type BoardVM = import('../../shared/types.js').BoardVM;

type CountersVM = import('../../shared/types.js').CountersVM;

type EffectVM = import('../../shared/types.js').EffectVM;

type EffectsVM = import('../../shared/types.js').EffectsVM;

type BgBoardCardVM = import('../../shared/types.js').BgBoardCardVM;

type SimPayloadMinion = import('../../shared/types.js').SimMinion;

type BgBoardSnapVM = import('../../shared/types.js').BgBoardSnapVM;

type BgDuoBoardVM = import('../../shared/types.js').BgDuoBoardVM;

type BgSimResultVM = import('../../shared/types.js').BgSimResultVM;

type BgHeroVM = import('../../shared/types.js').BgHeroVM;

type BgVM = import('../../shared/types.js').BgVM;

type BgPoolVM = import('../../shared/types.js').BgPoolVM;

type CardLiteVM = import('../../shared/types.js').CardLiteVM;

type DynamicRelatedVM = import('../../shared/types.js').DynamicRelatedVM;

type CardDetailVM = import('../../shared/types.js').CardDetailVM;

type MatchPlayedCard = import('../../shared/types.js').MatchPlayedCard;

type MatchTimelinePlay = import('../../shared/types.js').MatchTimelinePlay;

type MatchBgCombatMinion = import('../../shared/types.js').MatchBgCombatMinion;

type MatchBgCombat = import('../../shared/types.js').MatchBgCombat;

/** get-match-page 经 attachMatchRecordKeys 附加 recordKey（必有）；渲染层按防御口径声明为可选。 */
type MatchRecord = import('../../shared/types.js').MatchRecord & { recordKey?: string };

type MatchSummaryBucket = import('../../shared/types.js').MatchSummaryBucket;

type MatchSummary = import('../../shared/types.js').MatchSummary;

type SavedDeck = import('../../shared/types.js').SavedDeck;

type DeckAnalysis = import('../../shared/types.js').DeckAnalysis;

type ArenaOfferCardVM = import('../../shared/types.js').ArenaOfferCard;

type ArenaOfferVM = import('../../shared/types.js').ArenaOfferVM;

interface ArenaPickVM {
  cardId: string;
  name: string;
  cost: number;
  wr?: number;
  /** 当前 wr 指标的样本量（宿主序列化自 ArenaOfferCard.n） */
  n?: number;
  wrKind?: 'deck' | 'drawn';
  wrLowerBound?: number;
  deckAdj?: number;
  rankScore?: number;
  pickRate?: number;
  synergies?: string[];
}

interface ArenaRunVM {
  id: string;
  startTs: number;
  heroCardId?: string;
  heroName?: string;
  picks: ArenaPickVM[];
  done?: boolean;
  mode?: 'normal' | 'underground';
  /** 赛制（D-15）：宿主按轮次模式 / 对局 gameType / 战绩定出的普通或地下，决定 W-L 判色与赛季分列 */
  format?: 'normal' | 'underground';
  /** 实际使用的云统计模式；缺失表示没有跨模式回退。 */
  statsMode?: 'normal' | 'underground';
  wins: number;
  losses: number;
  /** 本地三选一投影套分均值；无评分缺省 */
  score?: number;
  /** 地下竞技场重抽（redraft）进行中 */
  redrafting?: boolean;
  /** 权威卡组快照；旧存档可缺省。 */
  deck?: { cardId: string; count: number }[];
  /** 当前三选一评分（仅进行中且内存读到候选） */
  offer?: ArenaOfferVM;
  /** 进行中 run 的云端高胜率参考（职业+中立，按 wr 降序最多 30） */
  refCards?: {
    cardId: string;
    name: string;
    cost: number;
    klass: string;
    wr: number;
    /** 当前 wr 指标的样本量 */
    n: number;
    /** 当前模式中被提供的次数（牌池合法性依据） */
    offeredN: number;
    pickRate?: number;
    /** wr 取值来源：deckWr 优先于 drawnWr */
    wrKind?: 'deck' | 'drawn';
  }[];
}

type AppState = import('../../shared/types.js').AppState;

/* ---- WP-4A（PR-02 / PR-01）：对阵矩阵与应用内刷新原型库（IPC 返回形状，定义在 hm-data） ---- */

/** 当前生效的原型库：来源（随包 / 用户手工 / 应用内刷新）、条目数、标注补丁号 */
interface ArchetypeLibraryVM {
  origin: 'none' | 'bundled' | 'user' | 'refreshed';
  count: number;
  patch?: string;
}

/** 对阵矩阵的一列：我的卡组（同牌表合并）；`other` = 场次少的卡组合并列 */
interface ArchetypeMatrixDeckVM {
  key: string;
  name?: string;
  klass?: string;
  games: number;
  other?: boolean;
}

/** 对阵矩阵的一行：对手原型；`id` 为空串 = 未识别 */
interface ArchetypeMatrixRowVM {
  id: string;
  name: string;
  klass?: string;
  total: MatchSummaryBucket;
  /** 与 decks 逐列对齐 */
  cells: MatchSummaryBucket[];
  /** 其中离线回填的局数 */
  backfilled: number;
  /** 其中判定存疑的局数 */
  ambiguous: number;
}

/** `get-archetype-matrix`（裸对象） */
interface ArchetypeMatrixVM {
  decks: ArchetypeMatrixDeckVM[];
  rows: ArchetypeMatrixRowVM[];
  /** 范围内命中筛选的构筑 PvP 对局数 */
  total: number;
  identified: number;
  backfilled: number;
  scope: string;
  library?: ArchetypeLibraryVM;
}

/** `refresh-archetypes { action: 'draft' }` 的报告（不含候选库本体） */
interface ArchetypeRefreshReportVM {
  ok: true;
  draftId: string;
  generatedAt: number;
  source: string;
  slice: { format: string; rank: string; time: string };
  basePatch?: string;
  upstreamPatch?: string;
  localCount: number;
  cloudCount: number;
  report: {
    likelyStale: { id: string; nameEn?: string }[];
    missingLocally: { cloudId: number; name: string; totalGames: number }[];
    unknownCoreCards: { archetypeId: string; cardId: string }[];
  };
  additions: {
    id: string;
    cloudId: number;
    klass: string;
    name: string;
    coreCards: { id: string; name?: string; perGame: number }[];
    totalGames: number;
    winrate?: number;
    droppedOverlap?: string[];
  }[];
  skipped: {
    cloudId: number;
    name: string;
    totalGames: number;
    reason: 'detail' | 'class' | 'cores' | 'invalid';
  }[];
  detailFailures: number[];
}

type ArchetypeRefreshFail = { ok: false; error: string };

/**
 * 主窗口宿主桥（`tauri/api.ts` 的 `createTauriMainApi`）的真实暴露面。
 * toggleSecret / simulateBgBattle 仅悬浮层暴露，主窗不可调（见 OverlayApi）。
 */
interface MainApi {
  getState(): Promise<AppState>;
  rendererReady(): void;
  /**
   * 渲染层异常落主进程日志（EN-07，`renderer-log`）：所有窗口可用，主进程按条数 / 秒限流，
   * 超额只计数（`dropped`）不落盘。只用于诊断，调用方不关心返回值。
   */
  rendererLog(level: 'error' | 'warn', message: string): Promise<unknown>;
  /** 订阅状态推送；返回 unsubscribe（与 `tauri/api.ts` 实现一致，现有调用可忽略返回值） */
  onState(cb: (s: AppState) => void): () => void;
  setLang(lang: string): Promise<{ ok: boolean; error: string | null; applyErrors?: string[] }>;
  setSetting(
    patch: Partial<AppSettings>,
  ): Promise<{ ok: boolean; error: string | null; applyErrors?: string[] }>;
  importDeck(text: string): Promise<{ ok: boolean; error: string | null }>;
  clearDeck(): Promise<void>;
  importOppDeck(text: string): Promise<{ ok: boolean; error: string | null }>;
  clearOppDeck(): Promise<void>;
  refreshCards(): Promise<void>;
  getMatchPage(query: {
    offset?: number;
    limit?: number;
    /** 游标：本地缓存里最旧记录的 recordKey（R-28）；命中则服务端严格取其之前的记录 */
    before?: string;
    gameType?: string;
    myClass?: string;
    result?: string;
    oppName?: string;
    formatType?: string;
    month?: string;
    oppClass?: string;
    note?: string;
    coinPlay?: string;
    duration?: string;
    /** D4：翻到活动集之外时置 true，主进程把已归档历史拼进同一条时间线 */
    includeArchived?: boolean;
  }): Promise<{ records: MatchRecord[]; total: number; archived?: number }>;
  getMatchSummary(query: {
    gameType?: string;
    myClass?: string;
    result?: string;
    oppName?: string;
    formatType?: string;
    month?: string;
    oppClass?: string;
    note?: string;
    coinPlay?: string;
    duration?: string;
    /** D4：摘要是否含已归档历史 */
    includeArchived?: boolean;
  }): Promise<MatchSummary>;
  /** 归档概览（D4）：局数与按月胜负，读的是按月聚合索引而非整份归档 */
  getArchiveSummary(): Promise<{ total: number; months: Record<string, MatchSummaryBucket> }>;
  getArenaRuns(): Promise<ArenaRunVM[]>;
  /** R-21：'ok' 已写入 / 'unchanged' 轮次在但值没变 / 'notfound' 轮次不存在（UI 回滚下拉） */
  setArenaMode(
    runId: string,
    mode: 'normal' | 'underground',
  ): Promise<'ok' | 'unchanged' | 'notfound'>;
  setMatchNote(key: string, note: string): Promise<boolean>;
  /** 主播模式下默认脱敏；只有 preserveRealNames === true 才保留真实名称。 */
  exportMatchesCsv(opts?: {
    filter?: {
      gameType?: string;
      myClass?: string;
      result?: string;
      oppName?: string;
      formatType?: string;
      month?: string;
      oppClass?: string;
      note?: string;
      coinPlay?: string;
      duration?: string;
    };
    includeArchived?: boolean;
    preserveRealNames?: boolean;
  }): Promise<{ ok: boolean; path?: string; error?: string }>;
  backupData(): Promise<{ ok: boolean; copied: string[]; path?: string; error?: string }>;
  /** 手动清除全部战绩：主进程二次确认、先备份再清空；失败时带回已执行步骤与备份路径（N07） */
  clearMatches(): Promise<{
    ok: boolean;
    cleared: number;
    backupPath?: string;
    backups?: string[];
    steps?: string[];
    detail?: string;
    error?: string;
    /** 清除前自动写的标准备份包（F2-13）；toast 的「撤销」恢复它 */
    undoBackup?: string;
  }>;
  /** 保存并复制战绩分享图（dataURL → PNG） */
  encodeDeck(payload: {
    format: number;
    heroes: number[];
    cards: [number, number][];
    sideboards?: { card: number; owner: number; count: number }[];
  }): Promise<{ ok: boolean; code?: string; error?: string | null }>;
  /**
   * 组卡器载入已有卡组码（可含整段分享文本）；失败时 error 为原因。
   * cards 带卡牌明细：渲染层没有按 dbfId 反查卡库的通道，卡库未就绪时
   * cardId / name 为空串、cost 为 0，由调用方按 dbfId 降级显示。
   */
  decodeDeck(text: string): Promise<{
    ok: boolean;
    format?: number;
    heroes?: number[];
    heroClass?: string;
    cards?: {
      dbfId: number;
      count: number;
      cardId: string;
      name: string;
      cost: number;
      rarity?: string;
      cardClass?: string;
    }[];
    sideboards?: { card: number; owner: number; count: number }[];
    error?: string | null;
  }>;
  importOppFromMatch(key: string): Promise<{ ok: boolean; error?: string | null }>;
  exportMatchReplay(
    key: string,
    preserveRealNames?: boolean,
  ): Promise<{ ok: boolean; path?: string; error?: string }>;
  searchCards(
    query:
      | string
      | {
          query?: string;
          cardClass?: string;
          rarity?: string;
          type?: string;
          cost?: string;
          format?: number;
        },
  ): Promise<{
    cards: {
      cardId: string;
      name: string;
      cost: number;
      dbfId?: number;
      rarity?: string;
      cardClass?: string;
      type?: string;
    }[];
    /** 主进程按上限截断了结果（还有更多匹配） */
    truncated: boolean;
  }>;
  heroDbfForClass(cardClass: string): Promise<{ ok: boolean; dbfId?: number; error?: string }>;
  /** deckName 给了就按「同名 ∪ 同牌表」聚合（U8）；省略时退回纯牌表匹配 */
  getDeckStats(
    deckCode: string,
    deckName?: string,
  ): Promise<
    | {
        ok: true;
        error: null;
        stats: {
          scope: 'active';
          activeLimit: number;
          listKey: string;
          w: number;
          l: number;
          tied: number;
          total: number;
          rate: number;
          byOpp: Record<string, { w: number; l: number; tied: number; total: number }>;
          /** 有多少局是靠卡组名聚进来的（牌表指纹对不上）；0 表示纯精确匹配 */
          byNameCount: number;
        };
      }
    | { ok: false; error: string }
  >;
  saveShareImage(dataURL: string): Promise<{ ok: boolean; path?: string; error?: string }>;
  deckLibList(): Promise<SavedDeck[]>;
  /** 分析卡组码：曲线/类型/尘/符文；解析失败返回 null */
  analyzeDeck(code: string): Promise<DeckAnalysis | null>;
  deckLibSave(payload: {
    name: string;
    code: string;
    tags?: string[];
    notes?: string;
  }): Promise<{ ok: boolean; error: string | null }>;
  deckLibUpdate(payload: {
    id: string;
    patch: Partial<Pick<SavedDeck, 'name' | 'code' | 'klass' | 'tags' | 'notes'>>;
  }): Promise<{ ok: boolean; error: string | null }>;
  deckLibDelete(id: string): Promise<{ ok: boolean; error: string | null }>;
  deckLibSaveCurrent(): Promise<{ ok: boolean; error: string | null }>;
  overlaySetIgnore(ignore: boolean): Promise<void>;
  openLogsDir(): Promise<{ ok: boolean; error?: string }>;
  openBackupsDir(): Promise<{ ok: boolean; error?: string }>;
  /** 导出诊断包（M1）：日志 + 脱敏设置 + 环境说明；ok 时 path 为落地目录 */
  exportDiagnostics(): Promise<{
    ok: boolean;
    path?: string;
    files?: string[];
    error?: string;
  }>;
  /**
   * 从备份恢复（M8 / CR-44）：ok 时 restored 为已暂存的文件名，restarting 为真表示应用即将自动重启换入。
   * `{ preClear: true }`：不开目录选择器，直接恢复最新一份清除前备份（清除战绩的「撤销」，F2-13）
   */
  restoreData(opts?: { preClear?: boolean }): Promise<{
    ok: boolean;
    restored?: string[];
    restarting?: boolean;
    error?: string;
  }>;
  /**
   * 当场探一次炉石进程并重跑 log.config 自检；`changed` 为真表示炉石仍需重启（进程创建早于写入，
   * F2-01）。`config` 是所需的最小配置全文、`path` 是 log.config 路径（写入失败时「复制配置」用）。
   */
  recheckLogConfig(): Promise<{
    ok: boolean;
    changed?: boolean;
    error?: string | null;
    path?: string | null;
    config?: string;
  }>;
  /**
   * 设置页「浏览…」选炉石安装目录（F2-05）：主进程弹目录选择并校验；合格即写 hsPath。
   * 失败 `error` 为 `cancel` / `shape` / `missing` / `notHs`（附选中的 `path`）/ 写入失败码。
   */
  pickHsInstallDir(): Promise<{ ok: boolean; error?: string | null; path?: string }>;
  /** 「关于」页（F2-14）：版本 / 构建提交与日期 / 数据与应用日志目录 / 发布源（未配置为空串） */
  getAboutInfo(): Promise<import('./ui/about.js').AboutInfo>;
  /** 「关于」页打开数据目录或应用日志目录（白名单两种） */
  openAppDir(kind: 'data' | 'logs'): Promise<{ ok: boolean; error?: string }>;
  /** WP-4A（PR-02）：「对手原型 × 我的卡组」对阵矩阵；入参同 getMatchSummary */
  getArchetypeMatrix(query: {
    gameType?: string;
    myClass?: string;
    result?: string;
    oppName?: string;
    formatType?: string;
    month?: string;
    oppClass?: string;
    note?: string;
    coinPlay?: string;
    duration?: string;
    includeArchived?: boolean;
  }): Promise<ArchetypeMatrixVM>;
  /**
   * WP-4A（PR-01）：应用内刷新原型库。`draft` 拉云端生成草稿与差异报告（不改原型库；云统计关着时
   * `cloudDisabled`）；`apply` 用户确认后写入（`draftId` 必须对得上）；`revert` 撤销应用内刷新
   */
  refreshArchetypes(
    payload: { action: 'draft' } | { action: 'apply'; draftId: string } | { action: 'revert' },
  ): Promise<
    | ArchetypeRefreshReportVM
    | { ok: true; added?: number; count?: number; origin?: ArchetypeLibraryVM['origin'] }
    | ArchetypeRefreshFail
  >;
  /** OBS 浏览器源地址；服务未就绪/启动失败时为 null（仅主窗桥暴露） */
  getHttpOverlayUrl(): Promise<string | null>;
  rotateHttpOverlayToken(): Promise<{ ok: boolean; url?: string | null; error?: string | null }>;
  getCardDetails(cardId: string, premium?: number): Promise<CardDetailVM>;
  /** 剪贴板检测到卡组码时回调；返回 unsubscribe（与 `tauri/api.ts` 实现一致） */
  onClipboardDeck(cb: (code: string) => void): () => void;
  /* ---- 皮肤文件面（FINAL-SPEC v1.1 §7.1-3 / §7.4，主窗独占） ---- */
  /** 选底图 → 主进程复制进 userData/skins/current/ 并提交设置后回 file:// */
  skinPickImage(): Promise<{ ok: true; url: string } | { ok: false; error: string }>;
  skinRemoveImage(): Promise<{ ok: boolean; error: string | null }>;
  skinExport(payload: {
    name: string;
    json: string;
  }): Promise<{ ok: true; path: string } | { ok: false; error: string }>;
  skinImport(): Promise<{ ok: true; json: string } | { ok: false; error: string }>;
  skinPresetList(): Promise<
    { ok: true; schemaVersion: 1; presets: UserSkinPreset[] } | { ok: false; error: string }
  >;
  skinPresetSave(payload: {
    id?: string;
    name: string;
    json: string;
    image?: string;
  }): Promise<({ ok: true } & UserSkinPresetSelection) | { ok: false; error: string }>;
  skinPresetRename(payload: {
    id: string;
    name: string;
  }): Promise<{ ok: true; preset: UserSkinPreset } | { ok: false; error: string }>;
  skinPresetDelete(id: string): Promise<{ ok: boolean; error: string | null }>;
  skinPresetSelect(
    id: string,
  ): Promise<({ ok: true } & UserSkinPresetSelection) | { ok: false; error: string }>;
  /** 悬浮层「更多设置…」深链：跳页签并高亮目标行（§6.1 工具 1 / §4.3 深链高亮） */
  onFocusMain(cb: (target: { tab: string; anchor?: string }) => void): () => void;
  /** 悬浮层锁定穿透后的次要提示（§6.1 工具 3）：只收状态 + i18n 键 */
  onOverlayNotify(cb: (notice: { kind: string; key: string }) => void): () => void;
}

/**
 * 悬浮层 / 独立面板窗口宿主桥（`tauri/api.ts` 的 `createTauriOverlayApi`）的最小暴露面。
 * 文件对话框、CSV 导出、卡组库 CRUD、剪贴板订阅等特权 API 不在此面上，
 * 类型层面即不可调用（消除旧「并集声明」的误导）。
 */
interface OverlayApi {
  getState(): Promise<AppState>;
  rendererReady(): void;
  /**
   * 渲染层异常落主进程日志（EN-07，`renderer-log`）：所有窗口可用，主进程按条数 / 秒限流，
   * 超额只计数（`dropped`）不落盘。只用于诊断，调用方不关心返回值。
   */
  rendererLog(level: 'error' | 'warn', message: string): Promise<unknown>;
  /** 订阅状态推送；返回 unsubscribe（与 `tauri/api.ts` 实现一致，现有调用可忽略返回值） */
  onState(cb: (s: AppState) => void): () => void;
  /**
   * 仅 overlayPos* / overlaySize* 与就地工具条三键（overlayOpacity / overlayFontScale /
   * clickThroughLocked，FINAL-SPEC §6.1）会透传（桥内过滤）；
   * patch 全部被过滤时不发 IPC，返回 undefined。
   */
  setSetting(
    patch: Partial<AppSettings>,
  ): Promise<{ ok: boolean; error: string | null; applyErrors?: string[] } | undefined>;
  overlaySetIgnore(ignore: boolean): Promise<void>;
  /** 「更多设置…」退化路径：把主窗拉到前台并跳到目标设置行 */
  focusMain(tab: string, anchor?: string): Promise<{ ok: boolean; error?: string | null }>;
  /** 教练提示已展示一次：悬浮层不直写 overlayHintsSeen，由主进程自增（上限 9） */
  overlayHintShown(): Promise<{ ok: boolean; error?: string | null }>;
  /** 锁定穿透后在主窗补一条 toast（用户此刻在游戏里，主窗在后台） */
  notifyMain(kind: string, key: string): Promise<{ ok: boolean; error?: string | null }>;
  getCardDetails(cardId: string, premium?: number): Promise<CardDetailVM>;
  toggleSecret(cardId: string): Promise<void>;
  /**
   * 全局热键推送（宿主事件 `overlay-hotkey`）。
   * 载荷交给 shared/overlay.parseOverlayHotkey 校验后再用，故形参是 unknown。
   */
  onOverlayHotkey(cb: (event: unknown) => void): (() => void) | void;
  /** 悬浮层内切换卡组：列出卡组库（只读） */
  deckLibList(): Promise<SavedDeck[]>;
  /** 悬浮层内切换卡组：换上指定一套（入参仍由主进程 parseDeckText 校验） */
  importDeck(text: string): Promise<{ ok: boolean; error: string | null }>;
  /** 战棋战斗模拟：Rust 宿主按裁决 R1 恒返回 unsupported，渲染层已无调用方，形状保留作契约 */
  simulateBgBattle(payload: {
    mine: SimPayloadMinion[];
    opp: SimPayloadMinion[];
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
    /** 白名单内异常 cardId；非白名单局 UI 已挡重摆 */
    anomalies?: string[];
    /** 本局可用部落（BACON_SUBSET 字符串）；sanitize 映射为 Race 整型 */
    availableRaces?: string[];
    /** 已映射的 Race 整型；与 availableRaces 二选一，空/未知不传 */
    validTribes?: number[];
  }): Promise<BgSimResultVM>;
}
