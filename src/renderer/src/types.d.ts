/**
 * 渲染层全局类型——**手写 / 生成的分界**（D-1）：
 *
 * - 与宿主共享的形状一律来自生成物 `src/shared/contract/`（Rust `hm_core::types` 经 ts-rs 生成，
 *   `HM_TS_BLESS=1 cargo test -p hm-app --test ts_contract` 重新生成），这里只写 `import()` 类型别名，
 *   不得手写同名 interface / type（`tests/ts_contract.rs` 的 `hand_written_ts_does_not_redeclare_contract_types` 拦）；
 * - 本文件自己声明的只有渲染层私有的东西：宿主桥暴露面 `MainApi` / `OverlayApi`。
 */
type CardVM = import('../../shared/contract/index.js').CardVM;

type CreatedCardVM = import('../../shared/contract/index.js').CreatedCardVM;

type SideboardGroupVM = import('../../shared/contract/index.js').SideboardGroupVM;

type DeckVM = import('../../shared/contract/index.js').DeckVM;

type OwnHandCardVM = import('../../shared/contract/index.js').OwnHandCardVM;

type OppCardVM = import('../../shared/contract/index.js').OppCardVM;

type PossibleCardVM = import('../../shared/contract/index.js').PossibleCardVM;

type OppHandCardVM = import('../../shared/contract/index.js').OppHandCardVM;

type OppSummonedVM = import('../../shared/contract/index.js').OppSummonedVM;

type OppVM = import('../../shared/contract/index.js').OppVM;

type DeckKnownCardVM = import('../../shared/contract/index.js').DeckKnownCardVM;

type GameVM = import('../../shared/contract/index.js').GameVM;

type DiscoverCardVM = import('../../shared/contract/index.js').DiscoverCardVM;

type DiscoverVM = import('../../shared/contract/index.js').DiscoverVM;

type SessionRecapVM = import('../../shared/contract/index.js').SessionRecapVM;

/* ---- 计数器显隐模式（契约单源在 Rust，D-1） ---- */
type CounterVis = import('../../shared/contract/index.js').CounterVis;
type SpecialCounterId = import('../../shared/contract/index.js').SpecialCounterId;
type CounterSideModes = import('../../shared/contract/index.js').CounterSideModes;
type CounterModes = import('../../shared/counters.js').CounterModes;

type AppSettings = import('../../shared/contract/index.js').AppSettings;
type UserSkinPreset = import('../../shared/skin.js').UserSkinPreset;
type UserSkinPresetSelection = import('../../shared/skin.js').UserSkinPresetSelection;

type SecretCardVM = import('../../shared/contract/index.js').SecretCardVM;

type SecretVM = import('../../shared/contract/index.js').SecretVM;

type GraveCardVM = import('../../shared/contract/index.js').GraveCardVM;

type GravePoolCardVM = import('../../shared/contract/index.js').GravePoolCardVM;

type GravePoolBadgeVM = import('../../shared/contract/index.js').GravePoolBadgeVM;

type GravePoolsVM = import('../../shared/contract/index.js').GravePoolsVM;

type GraveVM = import('../../shared/contract/index.js').GraveVM;

type BoardMinionVM = import('../../shared/contract/index.js').BoardMinionVM;

type BoardVM = import('../../shared/contract/index.js').BoardVM;

type CountersVM = import('../../shared/contract/index.js').CountersVM;

type EffectVM = import('../../shared/contract/index.js').EffectVM;

type EffectsVM = import('../../shared/contract/index.js').EffectsVM;

type BgBoardCardVM = import('../../shared/contract/index.js').BgBoardCardVM;

type BgBoardSnapVM = import('../../shared/contract/index.js').BgBoardSnapVM;

type BgDuoBoardVM = import('../../shared/contract/index.js').BgDuoBoardVM;

type BgHeroVM = import('../../shared/contract/index.js').BgHeroVM;

type BgVM = import('../../shared/contract/index.js').BgVM;

type BgPoolVM = import('../../shared/contract/index.js').BgPoolVM;

type CardLiteVM = import('../../shared/contract/index.js').CardLiteVM;

type DynamicRelatedVM = import('../../shared/contract/index.js').DynamicRelatedVM;

type CardDetailVM = import('../../shared/contract/index.js').CardDetailVM;

type MatchPlayedCard = import('../../shared/contract/index.js').MatchPlayedCard;

type MatchTimelinePlay = import('../../shared/contract/index.js').MatchTimelinePlay;

type MatchBgCombatMinion = import('../../shared/contract/index.js').MatchBgCombatMinion;

type MatchBgCombat = import('../../shared/contract/index.js').MatchBgCombat;

/**
 * get-match-page 的一行（契约 MatchPageRow）：记录 + recordKey（必有；渲染层按防御口径声明为可选）
 * + archived（「含归档」范围里来自归档的行，IR-E-09）。
 */
type MatchRecord = import('../../shared/contract/index.js').MatchPageRow;

type MatchSummaryBucket = import('../../shared/contract/index.js').MatchSummaryBucket;

/* ---- WP-4E / F1-10：战绩回放与环境卡组 ---- */
type ReplayCardVM = import('../../shared/contract/index.js').ReplayCardVM;

type ReplaySideVM = import('../../shared/contract/index.js').ReplaySideVM;

type ReplayTurnVM = import('../../shared/contract/index.js').ReplayTurnVM;

type MatchReplayVM = import('../../shared/contract/index.js').MatchReplayVM;

type MetaDeckVM = import('../../shared/contract/index.js').MetaDeckVM;

type MetaDecksVM = import('../../shared/contract/index.js').MetaDecksVM;

type MatchSummary = import('../../shared/contract/index.js').MatchSummary;

type SavedDeck = import('../../shared/contract/index.js').SavedDeck;

type DeckAnalysis = import('../../shared/contract/index.js').DeckAnalysis;

type ArenaOfferCardVM = import('../../shared/contract/index.js').ArenaOfferCard;

type ArenaOfferVM = import('../../shared/contract/index.js').ArenaOfferVM;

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
  /**
   * 开局码里的备牌区（IR2-I-08）：只列主人仍在牌表里的条目；宿主已补卡名 / 费用 / 主人名。
   * `mergeCopies` 只在「组卡时并入牌库」类（指挥官贝阿特丽克丝）出现：每张并入的份数
   */
  sideboards?: {
    ownerCardId: string;
    ownerName: string;
    cardId: string;
    name: string;
    cost: number;
    count: number;
    mergeCopies?: number;
  }[];
}

type AppState = import('../../shared/contract/index.js').AppState;

/* ---- IPC 返回形状（D-1 / S7：Rust `hm_core::ipc` 生成；宿主桥的返回类型直接用它们） ---- */
type IpcResult = import('../../shared/contract/index.js').IpcResult;
type IpcApplied = import('../../shared/contract/index.js').IpcApplied;
type IpcSavedPath = import('../../shared/contract/index.js').IpcSavedPath;
type IpcOpenResult = import('../../shared/contract/index.js').IpcOpenResult;
type MatchPageReply = import('../../shared/contract/index.js').MatchPageReply;
type SearchCardsReply = import('../../shared/contract/index.js').SearchCardsReply;
type HeroDbfReply = import('../../shared/contract/index.js').HeroDbfReply;
type ArchiveSummaryReply = import('../../shared/contract/index.js').ArchiveSummaryReply;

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
 * toggleSecret 仅悬浮层暴露，主窗不可调（见 OverlayApi）。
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
  setLang(lang: string): Promise<IpcApplied>;
  setSetting(patch: Partial<AppSettings>): Promise<IpcApplied>;
  importDeck(text: string): Promise<IpcResult>;
  clearDeck(): Promise<void>;
  importOppDeck(text: string): Promise<IpcResult>;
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
  }): Promise<MatchPageReply>;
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
  /**
   * 归档概览（D4；r6-archive 起战绩页「归档概览」卡在用，IR2-D-05）：局数（含战棋）、非战棋按月胜负与
   * 月份范围，读的是按月聚合索引而非整份归档
   */
  getArchiveSummary(): Promise<ArchiveSummaryReply>;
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
  }): Promise<IpcSavedPath>;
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
  exportMatchReplay(key: string, preserveRealNames?: boolean): Promise<IpcSavedPath>;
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
  ): Promise<SearchCardsReply>;
  heroDbfForClass(cardClass: string): Promise<HeroDbfReply>;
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
  saveShareImage(dataURL: string): Promise<IpcSavedPath>;
  deckLibList(): Promise<SavedDeck[]>;
  /** 分析卡组码：曲线/类型/尘/符文；解析失败返回 null */
  analyzeDeck(code: string): Promise<DeckAnalysis | null>;
  deckLibSave(payload: {
    name: string;
    code: string;
    tags?: string[];
    notes?: string;
  }): Promise<IpcResult>;
  deckLibUpdate(payload: {
    id: string;
    patch: Partial<Pick<SavedDeck, 'name' | 'code' | 'klass' | 'tags' | 'notes'>>;
  }): Promise<IpcResult>;
  deckLibDelete(id: string): Promise<IpcResult>;
  deckLibSaveCurrent(): Promise<IpcResult>;
  openLogsDir(): Promise<IpcOpenResult>;
  openBackupsDir(): Promise<IpcOpenResult>;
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
  openAppDir(kind: 'data' | 'logs' | 'licenses'): Promise<IpcOpenResult>;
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
  /**
   * 战绩逐回合回放（WP-4E / F1-10）：本局保存的 Power.log 片段经 hm-core 重放出的快照 + 文字战报。
   * 失败 `error`：`notfound`（旧记录 / 没存下 / 已被淘汰）、`corrupt`（片段损坏）、`io`。
   */
  getMatchReplay(
    key: string,
  ): Promise<{ ok: true; error: null; replay: MatchReplayVM } | { ok: false; error: string }>;
  /**
   * 环境卡组榜（WP-4E / PR-09；Firestone 公开统计，云统计开关下）。云统计关着回
   * `disabled` 且主进程不发任何请求（D-11）；取不到回 `unavailable`。
   */
  getMetaDecks(
    format: 'standard' | 'wild',
  ): Promise<{ ok: true; error: null; data: MetaDecksVM } | { ok: false; error: string }>;
  /** OBS 浏览器源地址；服务未就绪/启动失败时为 null（仅主窗桥暴露） */
  getHttpOverlayUrl(): Promise<string | null>;
  rotateHttpOverlayToken(): Promise<{ ok: boolean; url?: string | null; error?: string | null }>;
  getCardDetails(cardId: string, premium?: number): Promise<CardDetailVM>;
  /** 剪贴板检测到卡组码时回调；返回 unsubscribe（与 `tauri/api.ts` 实现一致） */
  onClipboardDeck(cb: (code: string) => void): () => void;
  /* ---- 皮肤文件面（FINAL-SPEC v1.1 §7.1-3 / §7.4，主窗独占） ---- */
  /** 选底图 → 主进程复制进 userData/skins/current/ 并提交设置后回 file:// */
  skinPickImage(): Promise<{ ok: true; url: string } | { ok: false; error: string }>;
  skinRemoveImage(): Promise<IpcResult>;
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
  skinPresetDelete(id: string): Promise<IpcResult>;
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
   * clickThroughLocked，FINAL-SPEC §6.1）、战棋置顶三键（bgPinnedMinions / bgPinnedRaces /
   * bgPinsRemember，WP-4C）会透传（桥内过滤）；
   * patch 全部被过滤时不发 IPC，返回 undefined。
   */
  setSetting(patch: Partial<AppSettings>): Promise<IpcApplied | undefined>;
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
  /**
   * WP-3A（D-12）：锁定态「按住 Alt 临时交互」的进出（宿主事件 `overlay-peek`，载荷布尔）。
   * 退出时窗口已回到穿透、webview 收不到任何鼠标事件，Alt 唤出的说明 / 卡牌大图只能靠它收起。
   * 可选：独立面板窗与不带这条通道的宿主没有它，调用方一律 `?.`。
   */
  onOverlayPeek?(cb: (active: boolean) => void): () => void;
  /** 悬浮层内切换卡组：列出卡组库（只读） */
  deckLibList(): Promise<SavedDeck[]>;
  /** 悬浮层内切换卡组：换上指定一套（入参仍由主进程 parseDeckText 校验） */
  importDeck(text: string): Promise<IpcResult>;
}
