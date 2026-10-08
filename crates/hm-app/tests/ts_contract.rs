//! 契约生成（D-1）：Rust 契约类型 → ts-rs → `src/shared/contract/*.ts`（入库，前端 import）。
//!
//! # 单源
//!
//! 渲染层与宿主之间的全部形状（`state` 帧 `AppState` 及其子 VM、设置、战绩 / 竞技场 / 卡组库记录、
//! 卡面详情）只在 Rust 里定义一次：`crates/hm-contract/src/{types,ipc}.rs`（2026-09-24 从 hm-core 抽出，
//! `hm_core::types` / `hm_core::ipc` 全量重导出，本文件照旧按旧路径 import）。本测试用 ts-rs 把它们渲染成 TS，
//! 按领域拆成几份模块文件（减少并行开发时的合并冲突），外加汇总出口 `index.ts`。手写的
//! `src/shared/types.ts` 随之删除；渲染层私有的声明（宿主桥 `MainApi` / `OverlayApi`）留在
//! `src/renderer/src/types.d.ts`。
//!
//! # 门禁：没重新生成就红
//!
//! [`generated_contract_is_up_to_date`] 在内存里重新渲染一遍，与仓库里的文件逐字节比对：
//! 改了 Rust 契约却没重新生成、手改了生成物、生成目录里多出 / 缺了文件，都红。
//! 重新生成（写回工作区，随改动一起提交）：
//!
//! ```text
//! HM_TS_BLESS=1 cargo test -p hm-app --test ts_contract
//! ```
//!
//! # 渲染口径（ts-rs 原样输出之外只做三件事）
//!
//! 1. Rust 的 `i64` 被 ts-rs 渲染成 `bigint`，契约里那些都是普通 JSON 整数，改写成 `number`；
//! 2. `IndexMap<K, V>` 被渲染成可选映射类型 `{ [key in K]?: V }`，按契约口径（与原 types.ts 一致）
//!    改写成 `Record<K, V>`；
//! 3. 每份模块文件按 ts-rs 给出的依赖补 `import type`，文件头写明生成来源。
//!
//! 可选性来自 Rust：`contract!` 宏给结构体打 `ts(optional_fields)`，`Option` 字段一律 `f?: T`；
//! 真正序列化出 `null` 的字段（`AppState.deck` 等）逐个标 `ts(optional = false)`，渲染成 `f: T | null`。
//!
//! 运行期契约测试（`app.rs` 的 `production_hs_covers_every_ts_field`、`stores.rs` 的卡库帧测试）
//! 读的也是这里的生成物（`test_support::ts_contract_fields`），不是手写 TS。
//!
//! # Rust 不读手写 TS（r7-wasm0a，WASM 重写批 0）
//!
//! Rust 是唯一真源：Rust 测试不再读 `src/**` 的手写 TS。原先靠读 TS 源码对拍的登记表
//!（计数器 id 表、出厂模块开关 ↔ `uiModeShowPatch('normal')`、IPC 入参名 ↔ `IPC_ARG_NAMES`、
//! 手写 `types.d.ts` 不得重复声明契约类型）改为由 [`render_vectors`] 把 Rust 侧的值写进
//! `vectors.ts`，TS 用例读生成物逐条比对（`src/test/contractVectors.test.ts`、`tauriBridge.test.ts`）。

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

// WASM 批 5 O-06：竞技场选秀悬浮层的契约在 `hm_contract::arena_draft`（hm-core 经 `arena_draft` 重导出）
use hm_core::arena_draft::{
    ArenaDraftListKind, ArenaDraftListVM, ArenaDraftRedraftRowVM, ArenaDraftRedraftVM,
    ArenaDraftRowVM, ArenaDraftStageKind, ArenaDraftStageVM, ArenaDraftStatVM, ArenaDraftVM,
    ArenaDraftWidgetVM, ArenaStatTone,
};
// WASM 批 5 O-05：战棋面板与 bg-pin 的契约在 `hm_contract::bg_panel`（hm-core 经 `bg::panel` 重导出）
use hm_core::bg::panel::{
    BgCombatColumnVM, BgCombatSide, BgEnvVM, BgHeroBoardVM, BgHeroCloudVM, BgHeroPickRowVM,
    BgHeroRowVM, BgHeroTierVM, BgHpCurveVM, BgKvRowVM, BgKvTipVM, BgLastCombatVM, BgOfferPanelVM,
    BgOfferRowVM, BgPanelVM, BgPinKind, BgPinOp, BgPinReply, BgPinRequest, BgPinsVM, BgPlaceTone,
    BgPlaceVM, BgPoolPanelVM, BgPoolPinnedVM, BgRaceChipVM, BgRecentBoardVM, BgSessionLineVM,
    BgSessionMetricVM, BgShopChipVM, BgSubChipKind, BgSubChipVM, BgTribesVM,
};
use hm_core::counters::badges::{CounterBadgeTone, CounterBadgeVM};
// WASM 批 4 O-01：悬浮层构筑·卡组面板的契约在 `hm_contract::deck_panel`（hm-core 经 `deck_panel` 重导出）
use hm_core::deck_panel::{
    CardMetaVM, DeckPanelVM, DrawOddsVM, DrawWithinVM, HandCostDelta, MetaNoteKind, MetaNotesVM,
    OwnHandSourceKind, PanelAlertVM, SessionPillRowVM, SessionPillVM,
};
use hm_core::ipc::*;
// WASM 批 4 O-00：悬浮层阶段机的契约在 `hm_contract::overlay`（hm-core 经 `overlay_vm` 重导出）
use hm_core::match_views::*;
// WASM 批 4 O-02：对手面板的契约在 `hm_contract::opp_panel`（hm-core 经 `opp_panel` 重导出）
use hm_core::opp_panel::{
    BoardKeywordMark, GravePoolKey, OppHandSource, OppHandTurnKind, OppHandTurnLabelVM,
    OppPanelSectionsVM, OppPanelVM, OppSecretsVM, OppSubChipKind, OppSubChipVM,
};
use hm_core::overlay_vm::{
    OverlayFoldKey, OverlayPanelsVM, OverlayPhase, OverlayScene, OverlaySoloVM, OverlayVM,
};
// WASM 批 4 O-04 / O-07d：贴屏部件内容（OverlayVM.mulligan / .handMarkers）的契约在 `hm_contract::overlay_stage`
use hm_core::overlay_stage::{
    MulliganStageCardVM, MulliganStageVM, OppHandMarkerBadge, OppHandMarkerChipVM, OppHandMarkersVM,
};
use hm_core::prev_settings::{
    RestorePrevSettingsReply, RestorePrevSettingsRequest, SettingsSnapshotKind,
};
use hm_core::settings_ui::*;
use hm_core::skin::{
    SkinFrameVM, SkinHostsVM, SkinIssueCode, SkinIssueParam, SkinIssueVM, SkinTone, SkinVM,
};
use hm_core::types::*;
use ts_rs::TS;

/// 生成物目录（相对仓库根）。
const CONTRACT_DIR: &str = "src/shared/contract";

/// 重新生成的开关。
const BLESS_ENV: &str = "HM_TS_BLESS";

/// 仓库根：`CARGO_MANIFEST_DIR` 是 `crates/hm-app`，向上两级。
fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .canonicalize()
        .expect("解析仓库根失败")
}

/// 一个被导出的契约类型。
struct Exported {
    /// TS 名（= Rust 类型名，见 [`type_names_match_ts_rs_idents`]）
    name: &'static str,
    /// ts-rs 的 `ident()`，用来核对 `name`
    ident: String,
    /// `type X = …;`（ts-rs 原样）
    decl: String,
    /// 直接依赖的契约类型（ts-rs 的 `dependencies()`）
    deps: Vec<String>,
}

macro_rules! exported {
    ($($t:ty),+ $(,)?) => {
        vec![$(Exported {
            name: stringify!($t),
            ident: <$t as TS>::ident(),
            decl: <$t as TS>::decl(),
            deps: <$t as TS>::dependencies().into_iter().map(|d| d.ts_name).collect(),
        }),+]
    };
}

/// 一份模块文件。
struct Module {
    file: &'static str,
    title: &'static str,
    types: Vec<Exported>,
}

/// 模块划分与每个模块导出的类型（顺序即文件里的顺序）。
fn modules() -> Vec<Module> {
    vec![
        Module {
            file: "cards.ts",
            title: "卡牌与我方卡组：记牌器、手牌、卡组分析、卡面详情与动态关联",
            types: exported![
                CardVM,
                CreatedCardVM,
                SideboardGroupVM,
                OwnHandCardVM,
                DeckSource,
                DeckRunes,
                DeckRecord,
                DeckVM,
                DeckAnalysisTypes,
                DeckAnalysisRarity,
                DeckAnalysisSideboard,
                DeckAnalysis,
                DeckKnownSource,
                DeckPosition,
                DeckPositionNamed,
                DeckKnownCardVM,
                CardLiteVM,
                DynamicRelatedKind,
                OracleKind,
                AffectKind,
                PoolSource,
                DynamicRelatedBranchVM,
                DynamicRelatedVM,
                CardDetailVM,
                TrackedMechanic,
            ],
        },
        Module {
            file: "constructed.ts",
            title: "构筑对局：对手、奥秘、墓地、场面、计数器、持续物、发现、对局与今日会话",
            types: exported![
                OppCardVM,
                PossibleCardVM,
                OppHandOrigin,
                CardBuffVM,
                // WASM 批 4（w4-host-opppanel，O-02）：对手手牌的来源 / 入手回合（OppHandCardVM.sourceKind / turnLabel）
                OppHandSource,
                OppHandTurnKind,
                OppHandTurnLabelVM,
                OppHandCardVM,
                OppSummonedVM,
                OppArchetypeVM,
                OppGuessCardVM,
                OppHistoryVM,
                // WP-4D（F1-06 c）：对手传说组提示
                ArenaPackageHintVM,
                OppVM,
                SecretCardVM,
                SecretVM,
                // WASM 批 4（w4-host-opppanel，O-02）：对手面板（AppState.oppPanel）
                OppSubChipKind,
                OppSubChipVM,
                OppPanelSectionsVM,
                OppSecretsVM,
                OppPanelVM,
                GraveKind,
                // WASM 批 4（O-02）：墓地机制池键（GravePoolsVM.badges / GraveCardVM.poolMarks）
                GravePoolKey,
                GraveCardVM,
                GravePoolCardVM,
                GravePoolBadgeVM,
                GravePoolsVM,
                GraveVM,
                // WASM 批 4（O-02）：入场序关键词短标（BoardMinionVM.marks）
                BoardKeywordMark,
                BoardMinionVM,
                BoardVM,
                SpellSchoolCountVM,
                CountersVM,
                // WASM 批 4（w4-host-badges，O-03）：悬浮层计数徽章（AppState.counterBadges）
                CounterBadgeTone,
                CounterBadgeVM,
                EffectKind,
                EffectVM,
                EffectsVM,
                CoinPlay,
                UnsupportedMode,
                GameVM,
                DiscoverCardVM,
                DiscoverVM,
                StreakResult,
                StreakVM,
                SessionRecapVM,
            ],
        },
        Module {
            file: "battlegrounds.ts",
            title: "酒馆战棋：英雄行、阵容、面板与随从池",
            types: exported![
                BgBoardCardVM,
                BgBoardSnapVM,
                BgDuoBoardVM,
                BgCardRefVM,
                BgDuoBoardsVM,
                BgHpCurvePointVM,
                BgOppMmrVM,
                BgTierUpVM,
                BgHeroPickVM,
                BgHeroVM,
                // WP-4C（F1-07）：饰品 / 黑暗赠礼选择
                BgOfferKind,
                BgOfferCandidateVM,
                BgOfferVM,
                BgVM,
                BgPoolMinionVM,
                BgPoolTierVM,
                BgPoolRemainingDoubt,
                BgPoolVM,
                // WASM 批 5（w5-host-bg，O-05）：战棋面板 AppState.bgPanel 与 bg-pin 的入参 / 回包（类型在 hm-contract::bg_panel）
                BgPinKind,
                BgPinOp,
                BgSubChipKind,
                BgPlaceTone,
                BgCombatSide,
                BgKvRowVM,
                BgKvTipVM,
                BgPinsVM,
                BgRaceChipVM,
                BgSubChipVM,
                BgTribesVM,
                BgShopChipVM,
                BgEnvVM,
                BgHpCurveVM,
                BgHeroPickRowVM,
                BgOfferRowVM,
                BgOfferPanelVM,
                BgPlaceVM,
                BgHeroTierVM,
                BgHeroCloudVM,
                BgRecentBoardVM,
                BgHeroBoardVM,
                BgHeroRowVM,
                BgCombatColumnVM,
                BgLastCombatVM,
                BgSessionMetricVM,
                BgSessionLineVM,
                BgPoolPinnedVM,
                BgPoolPanelVM,
                BgPanelVM,
                BgPinRequest,
                BgPinReply,
            ],
        },
        Module {
            file: "state.ts",
            title: "整帧状态 AppState 与宿主面：炉石 / 侧车 / 存档问题 / 卡库 / 云统计 / meta",
            types: exported![
                StoreKind,
                StoreIssueKind,
                SecretIssueKind,
                RestoreNoticeKind,
                RestoreNoticeVM,
                StoreIssue,
                DipRect,
                HsWindowMode,
                HsWindowVM,
                RankMedal,
                RankDetail,
                // WASM 批 2：可读段位（战绩页段位折线的末点标注，IR2-C-01）
                RankTier,
                RankLabelVM,
                ArenaDeckFrameStat,
                MemReaderVM,
                LoopHealthVM,
                LoopHealthEntryVM,
                PendingMatchWritesVM,
                ArenaSeasonVM,
                ArenaSeasonModeVM,
                CatchupPhase,
                CatchupVM,
                // WP-4F（F1-08）：数据源网络状况
                NetHealthVM,
                // IR-E-05 / IR-E-08：日志摄入故障与热键注册失败的结构化形态（IR2-J-12：失败原因）
                IngestIssueKind,
                IngestIssue,
                HotkeyFailureReason,
                HotkeyRegisterFailure,
                HsVM,
                CardsDbStatus,
                CardsDbSource,
                CardsDbRelatedError,
                CardsDbFirestone,
                CardsDbVM,
                MetaStatEntry,
                MetaStatSource,
                MetaStatSourceEntry,
                CloudArchetypeStat,
                CloudSource,
                CloudConstructedVM,
                CloudArenaClassRow,
                CloudArenaClassesVM,
                CloudVM,
                // WASM 批 1：主窗壳的宿主 VM（AppState.status：健康汇总 / 竞技场上下文）
                StatusGroup,
                StatusRowKind,
                StatusHealthKind,
                StatusHealthRowVM,
                StatusGroupHealthVM,
                StatusPillVM,
                StatusHealthVM,
                StatusVM,
                // WASM 批 2（w2-host-status）：状态页整页 StatusPageVM 与首启引导 OnboardingVM（StatusVM.page / .onboarding）
                StatusTone,
                UiTextFormat,
                UiText,
                StatusActionKind,
                StatusActionVM,
                StatusPageRowVM,
                StatusPageGroupVM,
                StatusHeroVM,
                StatusPreviewVM,
                SessionBgBucket,
                StatusSessionMetricVM,
                StatusSessionVM,
                StatusToastVM,
                StatusPageVM,
                OnboardStepVM,
                OnboardingVM,
                AppState,
            ],
        },
        Module {
            file: "settings.ts",
            title: "设置 AppSettings 与悬浮层几何 / 皮肤 / 云统计切片 / 计数器显隐等枚举",
            types: exported![
                OverlayPos,
                OverlaySize,
                // WP-3A（D-7）：悬浮层位置的锚边 + 比例
                OverlayAnchorEdge,
                OverlayAnchor,
                OverlayPixelPos,
                OverlayRatioPos,
                ExtraWinBounds,
                OverlayPixelPosKey,
                OverlayRatioPosKey,
                Lang,
                ProxyMode,
                ConstructedRankSlice,
                ConstructedTimeSlice,
                BgMmrSlice,
                BgTimeSlice,
                ArenaTimeSlice,
                SkinBase,
                SkinBgMode,
                SkinBgFit,
                SkinClassScheme,
                SkinSemanticScheme,
                // w3-host-skin（WASM 批 3，M-08）：宿主出的皮肤 VM（AppState.skin 低频分片）
                SkinTone,
                SkinVM,
                SkinHostsVM,
                SkinFrameVM,
                // r10-accept-fix4（R10-X1）：宿主皮肤闸的原因（skin-import / set-setting / restore-prev-settings 回包）
                SkinIssueCode,
                SkinIssueParam,
                SkinIssueVM,
                UiMode,
                CounterVis,
                CounterSideModes,
                SpecialCounterId,
                AppSettings,
            ],
        },
        Module {
            file: "records.ts",
            title: "持久化记录：战绩、战绩摘要、卡组库、竞技场三选一评分与轮次",
            types: exported![
                MatchBgCombatMinion,
                MatchBgCombat,
                MatchPlayedCard,
                MatchSide,
                MatchTimelinePlay,
                // WP-4A（F1-03）：战绩里的对手原型
                MatchOppArchetype,
                // WP-4B（F1-02）：调度记录
                MulliganAdvice,
                MatchMulliganCard,
                MatchMulligan,
                // WASM 批 2：单局「留牌对比」（get-match-page 行的 mulliganView）
                MulliganDecisionVM,
                MatchMulliganViewVM,
                // WP-4C（F1-07）
                MatchBgOfferPick,
                MatchRecord,
                MatchSummaryBucket,
                MatchSummaryFacets,
                MatchSummaryBgHero,
                MatchSummaryBg,
                MatchSummaryScope,
                // WP-4B（F1-02）：留牌统计
                MulliganCardStat,
                MulliganGroupStat,
                MulliganSummary,
                // WASM 批 1：分桶条行与分享图数字（宿主从摘要派生）
                WlBarRowVM,
                BgPlaceHeadlineVM,
                MatchShareBgHeroVM,
                MatchShareCardVM,
                // WASM 批 2：战绩页逐局序列与图表数值（段位折线 / MMR 曲线 / 月度趋势 / 战棋四格）
                MatchRankPointVM,
                MatchRankSeriesVM,
                MatchRatingPointVM,
                MatchRatingStatsVM,
                MatchRatingCurveVM,
                MatchBgRatingSeriesVM,
                TrendTickVM,
                MatchMonthBarVM,
                MatchMonthTrendVM,
                MatchBgOnlyMetricsVM,
                // r10 补缺（hm_contract::match_views）：名次色档 / 四宫格行 / 战棋统计卡
                PlaceTone,
                MatchBarRowsVM,
                MatchBgHeroRowVM,
                MatchBgBucketStatsVM,
                MatchBgStatsVM,
                MatchSummary,
                SavedDeck,
                ArenaWrKind,
                // WASM 批 1：胜率色阶（选牌 / 参考榜 / 梯队 / 卡组战绩 / 战绩分桶条共用）
                WrTone,
                ArenaOfferCard,
                ArenaOfferSource,
                ArenaStatsMode,
                ArenaStatContext,
                ArenaOfferVM,
                // WP-4D（F1-06 b）：重抽整副排序
                ArenaRedraftCardVM,
                ArenaRedraftVM,
                ArenaPick,
                ArenaDeckEntry,
                ArenaMode,
                ArenaRun,
                // IR2-I-05：轮次胜负固化
                ArenaRunTally,
                // IR2-I-08：开局码备牌区
                ArenaSideboardEntry,
            ],
        },
        Module {
            file: "ipc.ts",
            title: "IPC 返回形状（宿主自己拼的那些；返回裸契约类型的命令直接用上面各模块的类型）",
            types: exported![
                IpcResult,
                IpcApplied,
                IpcSavedPath,
                IpcOpenResult,
                MatchPageRow,
                MatchPageReply,
                SearchCardRow,
                SearchCardsReply,
                HeroDbfReply,
                // WP-4E / F1-10：回放与环境卡组（get-match-replay / get-meta-decks 的返回体）
                ReplayCardVM,
                ReplaySideVM,
                ReplayBgVM,
                ReplayTurnVM,
                MatchReplayVM,
                MetaDeckVM,
                MetaDecksVM,
                // r6-archive（IR2-D-05 / C2-11）：get-archive-summary 的返回体（战绩页「归档概览」）
                ArchiveSummaryReply,
                // r7-infra（IR2-A-04 / IR2-C-05）：此前渲染层手写形状的四类回包——原型对阵矩阵、
                // 原型库刷新报告、卡组战绩、竞技场轮次行
                ArchetypeOrigin,
                ArchetypeLibraryInfo,
                ArchetypeMatrixDeck,
                // r10 补缺（hm_contract::match_views）：原型对阵格的展示投影
                ArchetypeCellVM,
                ArchetypeMatrixRow,
                ArchetypeMatrix,
                DraftSlice,
                DraftAdditionCard,
                DraftAddition,
                DraftSkipReason,
                DraftSkipped,
                StaleLocal,
                MissingLocal,
                UnknownCoreCard,
                ArchetypeDiffReport,
                ArchetypeRefreshReport,
                ArchetypeRefreshApplied,
                ArchetypeRefreshReverted,
                DeckStats,
                DeckStatsReply,
                ArenaRefCard,
                ArenaRunSideboardRow,
                // WASM 批 1：轮次行 W-L 判色（ArenaRunRow.tone）
                ArenaRecordTone,
                ArenaRunRow,
                // w0-typed-a（WASM 批 0 ①）：ipc/{data,deck,cards,replay}.rs 其余命令的回包——组卡器
                // 编解码、竞技场改模式、备份 / 恢复 / 清除 / 诊断包、回放与环境卡组的成功形状
                EncodeDeckReply,
                DecodedDeckCard,
                DeckSideboardCard,
                DecodeDeckReply,
                ArenaModeSetResult,
                BackupDataReply,
                RestoreDataReply,
                ClearMatchesReply,
                DiagnosticsExportReply,
                MatchReplayReply,
                MetaDecksReply,
                // w0-typed-b（WASM 批 0 ①）：壳 / 设置 / 皮肤命令此前手拼的回包（`get-state` 的
                // `AppStateSnapshot` 不导出：渲染层按 `AppState` 声明）
                AboutInfo,
                RecheckLogConfigReply,
                PickHsInstallDirReply,
                RotateHttpOverlayTokenReply,
                SkinPickImageReply,
                SkinImportReply,
                UserSkinPreset,
                SkinPresetListReply,
                SkinPresetSelectionReply,
                SkinPresetRenameReply,
                // w0-channel（WASM 批 0 ②）：subscribe-state-stream 的成功回包
                StateStreamSubscribed,
                // w2-host-status（WASM 批 2，M-02）：set-ui-mode 的入参与回包
                UiModeSource,
                CounterSide,
                CounterModeOverride,
                SetUiModeRequest,
                SetUiModeReply,
                // w3-host-counters（WASM 批 3，M-08 ③）：restore-prev-settings 的入参与回包（类型在 hm-contract::prev_settings）
                SettingsSnapshotKind,
                RestorePrevSettingsRequest,
                RestorePrevSettingsReply,
            ],
        },
        Module {
            file: "overlay.ts",
            title: "悬浮层阶段机 AppState.overlay（WASM 批 4 O-00）：场景 / 卡组面板阶段标记 / 面板显隐 / 自动展开 / 留牌舞台与手牌标记的内容",
            types: exported![
                OverlayScene,
                OverlayPhase,
                OverlayFoldKey,
                OverlayPanelsVM,
                OverlaySoloVM,
                // w4-host-stage（O-04 / O-07d）：留牌舞台逐格评分与对手手牌标记胶囊
                MulliganStageCardVM,
                MulliganStageVM,
                OppHandMarkerBadge,
                OppHandMarkerChipVM,
                OppHandMarkersVM,
                OverlayVM,
            ],
        },
        // w5-host-arena（WASM 批 5，O-06）：竞技场选秀悬浮层 AppState.arenaDraft
        Module {
            file: "arenaDraft.ts",
            title: "竞技场选秀悬浮层 AppState.arenaDraft（WASM 批 5 O-06）：全屏舞台的评分格 / 原因胶囊 / 重抽建议行与独立竞技场窗的列表行文案",
            types: exported![
                ArenaDraftStageKind,
                ArenaDraftListKind,
                ArenaStatTone,
                ArenaDraftStatVM,
                ArenaDraftWidgetVM,
                ArenaDraftStageVM,
                ArenaDraftRowVM,
                ArenaDraftRedraftRowVM,
                ArenaDraftRedraftVM,
                ArenaDraftListVM,
                ArenaDraftVM,
            ],
        },
        // w3-host-schema（WASM 批 3，M-08）：get-settings-ui-schema 的回包（设置页宿主元数据）
        Module {
            file: "settingsUi.ts",
            title: "设置页宿主元数据（M-08）：get-settings-ui-schema 的回包——行 / 控件 / 依赖规则 / 普通模式排布",
            types: exported![
                SettingGroup,
                SettingGroupSchema,
                SettingRowTag,
                SettingRowMode,
                SettingNormalWhen,
                SettingNoteTone,
                SettingButtonVariant,
                SettingOption,
                SettingLangOption,
                SettingColorDot,
                SettingButton,
                SettingAside,
                SettingDetailLevel,
                SettingExpertActiveEntry,
                SettingControl,
                SettingRowSchema,
                SettingDepRule,
                SettingsUiSchema,
            ],
        },
        // w4-host-deckpanel（WASM 批 4，O-01）：卡组面板的逐行口径类型与 AppState.deckPanel
        Module {
            file: "deckPanel.ts",
            title: "悬浮层构筑·卡组面板（WASM 批 4 O-01）：抽牌概率 / meta 胜率行与来源注记 / 手牌来源与费用档 / 告警行与底栏胶囊",
            types: exported![
                DrawWithinVM,
                DrawOddsVM,
                MetaNoteKind,
                CardMetaVM,
                MetaNotesVM,
                OwnHandSourceKind,
                HandCostDelta,
                PanelAlertVM,
                SessionPillRowVM,
                SessionPillVM,
                DeckPanelVM,
            ],
        },
    ]
}

/// 把 `word` 作为完整标识符替换（前后都不是标识符字符）。
fn replace_word(src: &str, word: &str, with: &str) -> String {
    let is_ident = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '$';
    let mut out = String::with_capacity(src.len());
    let mut rest = src;
    while let Some(pos) = rest.find(word) {
        let before = rest[..pos].chars().next_back();
        let after = rest[pos + word.len()..].chars().next();
        out.push_str(&rest[..pos]);
        if before.is_some_and(is_ident) || after.is_some_and(is_ident) {
            out.push_str(word);
        } else {
            out.push_str(with);
        }
        rest = &rest[pos + word.len()..];
    }
    out.push_str(rest);
    out
}

/// `{ [key in K]?: V }` → `Record<K, V>`（可嵌套；V 里的括号按深度配对）。
fn rewrite_mapped_types(src: &str) -> String {
    const OPEN: &str = "{ [key in ";
    let mut out = String::with_capacity(src.len());
    let mut rest = src;
    while let Some(pos) = rest.find(OPEN) {
        out.push_str(&rest[..pos]);
        let after_open = &rest[pos + OPEN.len()..];
        let Some(key_end) = after_open.find("]?: ") else {
            out.push_str(OPEN);
            rest = after_open;
            continue;
        };
        let key = &after_open[..key_end];
        let value_src = &after_open[key_end + "]?: ".len()..];
        let mut depth = 0usize;
        let mut end = None;
        for (i, ch) in value_src.char_indices() {
            match ch {
                '{' | '[' | '(' | '<' => depth += 1,
                '}' if depth == 0 => {
                    end = Some(i);
                    break;
                }
                '}' | ']' | ')' | '>' => depth = depth.saturating_sub(1),
                _ => {}
            }
        }
        let Some(end) = end else {
            out.push_str(OPEN);
            rest = after_open;
            continue;
        };
        let value = rewrite_mapped_types(value_src[..end].trim());
        let _ = write!(out, "Record<{key}, {value}>");
        rest = &value_src[end + 1..];
    }
    out.push_str(rest);
    out
}

/// 一条 ts-rs 声明的最终渲染。
fn render_decl(decl: &str) -> String {
    rewrite_mapped_types(&replace_word(decl, "bigint", "number"))
}

/// 渲染结果里出现的标识符（去掉块注释与字符串字面量）。
///
/// `ts(type = "…")` 整型覆写的类型没有 ts-rs 依赖信息（如 `MatchPageRow` 引用 `MatchRecord`），
/// import 按名字补；普通类型的 ts-rs 依赖本来就都出现在文本里，两者取并集。
fn referenced_names(decl: &str) -> BTreeSet<String> {
    let mut code = String::with_capacity(decl.len());
    let mut rest = decl;
    while let Some(start) = rest.find("/*") {
        code.push_str(&rest[..start]);
        rest = match rest[start..].find("*/") {
            Some(end) => &rest[start + end + 2..],
            None => "",
        };
    }
    code.push_str(rest);
    let mut out = BTreeSet::new();
    let mut ident = String::new();
    let mut quote: Option<char> = None;
    let flush = |ident: &mut String, out: &mut BTreeSet<String>| {
        if ident.chars().next().is_some_and(|c| !c.is_ascii_digit()) {
            out.insert(std::mem::take(ident));
        }
        ident.clear();
    };
    for ch in code.chars() {
        if let Some(q) = quote {
            if ch == q {
                quote = None;
            }
            continue;
        }
        if ch == '"' || ch == '\'' {
            flush(&mut ident, &mut out);
            quote = Some(ch);
        } else if ch.is_ascii_alphanumeric() || ch == '_' {
            ident.push(ch);
        } else {
            flush(&mut ident, &mut out);
        }
    }
    flush(&mut ident, &mut out);
    out
}

const HEADER: &str = "// 本文件由 ts-rs 从 Rust 契约类型生成（D-1），不要手改。\n\
// 重新生成：HM_TS_BLESS=1 cargo test -p hm-app --test ts_contract（生成物与提交内容不一致时该测试失败）。\n";

/// 类型名 → 所在模块文件。
fn owners(mods: &[Module]) -> BTreeMap<String, &'static str> {
    let mut map = BTreeMap::new();
    for m in mods {
        for e in &m.types {
            let prev = map.insert(e.name.to_string(), m.file);
            assert!(prev.is_none(), "{} 在两个模块里导出", e.name);
        }
    }
    map
}

fn render_module(m: &Module, owner: &BTreeMap<String, &'static str>) -> String {
    let mut out = String::new();
    out.push_str(HEADER);
    let _ = writeln!(out, "// {}", m.title);
    out.push('\n');
    let mut imports: BTreeMap<&str, BTreeSet<String>> = BTreeMap::new();
    for e in &m.types {
        let mut names: BTreeSet<String> = e.deps.iter().cloned().collect();
        names.extend(referenced_names(&render_decl(&e.decl)));
        for dep in names {
            if dep == e.name {
                continue;
            }
            let Some(file) = owner.get(&dep) else {
                // 缺导出由 every_dependency_is_exported 报；不认识的标识符（关键字 / 字段名）直接跳过
                continue;
            };
            if *file != m.file {
                imports.entry(*file).or_default().insert(dep);
            }
        }
    }
    if !imports.is_empty() {
        for (file, names) in &imports {
            let names: Vec<&str> = names.iter().map(String::as_str).collect();
            let _ = writeln!(
                out,
                "import type {{ {} }} from './{}.js';",
                names.join(", "),
                file.trim_end_matches(".ts")
            );
        }
        out.push('\n');
    }
    let body: Vec<String> = m
        .types
        .iter()
        .map(|e| format!("export {}", render_decl(&e.decl)))
        .collect();
    out.push_str(&body.join("\n\n"));
    out.push('\n');
    out
}

fn render_index(mods: &[Module]) -> String {
    let mut out = String::new();
    out.push_str(HEADER);
    out.push_str("// 汇总出口：渲染层与 src/shared 一律从这里 import 契约类型。\n\n");
    let mut files: Vec<&str> = mods.iter().map(|m| m.file).collect();
    files.sort_unstable();
    for file in files {
        let _ = writeln!(
            out,
            "export type * from './{}.js';",
            file.trim_end_matches(".ts")
        );
    }
    out
}

/// C1-11：渲染层复刻的展示口径函数（`src/shared/matches.ts` / `cardId.ts` / `arena.ts` / `cardArt.ts` /
/// `curve.ts` / `settingsMeta.ts`）的对拍向量。
///
/// 口径源是 Rust（`hm_data::matches::record`、`hm_core::card_id`、`hm_core::game_type`、
/// `hm_data::arena::season`、`hm_data::art::url`、`hm_data::cards::analysis`、`hm_app::settings`）：
/// 这里用 Rust 实现把一组输入算成期望值，生成到
/// `src/shared/contract/vectors.ts`（运行期常量，不进 `index.ts` 的类型出口）；
/// `src/test/contractVectors.test.ts` 用同一组输入跑 TS 复刻逐条比对。任一侧改口径、另一侧没跟，
/// 不是这里的门禁红（Rust 变了没重新生成），就是那边的 TS 用例红（TS 变了）——此前两边只靠
/// 「TS 注释写着单源、Rust 注释写着照抄 TS」维持一致，没有任何测试把它们连起来。
fn render_vectors() -> String {
    use hm_app::ipc::IPC_CHANNEL_POLICY;
    use hm_app::settings::{default_settings_map, hs_path_shape_valid};
    use hm_core::card_id::{card_id_lookup_keys, is_the_coin, strip_set_prefix};
    use hm_core::game_type::is_battlegrounds_type;
    use hm_data::arena::season::{arena_high_wins_threshold, arena_run_format};
    use hm_data::art::url::{
        card_art_cache_key, card_art_upstream_urls, normalize_card_art, CardArtKind,
    };
    use hm_data::cards::analysis::mana_curve_bucket;
    use hm_data::clock::LocalTz;
    use hm_data::matches::record::{
        match_duration_bucket, match_month_key, match_opp_name_hits, match_rate_from_wl,
        match_wl_of,
    };
    use serde_json::{json, Value};

    let rate: Vec<Value> = [
        (0, 0),
        (3, 1),
        (1, 2),
        (2, 1),
        (1, 1),
        (5, 3),
        (1, 6),
        (7, 2),
        (2, 5),
    ]
    .into_iter()
    .map(|(w, l)| json!([w, l, match_rate_from_wl(w, l)]))
    .collect();
    let wl_inputs: [&[&str]; 4] = [
        &[],
        &["WON", "LOST", "TIED", "WON"],
        &["LOST", "LOST", "WON"],
        &["WON", "UNKNOWN"],
    ];
    let wl: Vec<Value> = wl_inputs
        .iter()
        .map(|results| {
            let o = match_wl_of(results);
            json!({
                "results": results,
                "out": {
                    "w": o.w,
                    "l": o.l,
                    "tied": o.tied,
                    "decided": o.decided,
                    "total": o.total,
                    "rate": o.rate,
                },
            })
        })
        .collect();
    let duration: Vec<Value> = [0, 299, 300, 900, 901, 3600]
        .into_iter()
        .map(|sec| json!([sec, match_duration_bucket(sec)]))
        .collect();
    // 各月 15 日 12:00 UTC：任何时区下都落在同一个自然月（TS 用本地时区算）
    let month: Vec<Value> = [
        945_259_200_000_i64,
        1_700_049_600_000,
        1_705_320_000_000,
        1_789_473_600_000,
    ]
    .into_iter()
    .map(|ts| json!([ts, match_month_key(ts, LocalTz::Fixed(0))]))
    .collect();
    let opp: Vec<Value> = [
        (Some("Foo#1234"), "foo"),
        (Some("Foo#1234"), "1234"),
        (Some("Foo#1234"), "bar"),
        (Some("Foo#1234"), "  FOO#12  "),
        (None, "x"),
        (None, ""),
        (Some("Bar"), "   "),
    ]
    .into_iter()
    .map(|(name, q)| json!([name, q, match_opp_name_hits(name, q)]))
    .collect();
    let bg: Vec<Value> = [
        Some("GT_BATTLEGROUNDS"),
        Some("GT_BATTLEGROUNDS_DUO_FRIENDLY"),
        Some("GT_RANKED"),
        Some(""),
        None,
    ]
    .into_iter()
    .map(|gt| json!([gt, is_battlegrounds_type(gt)]))
    .collect();
    let ids = [
        "CORE_CS2_029",
        "VAN_EX1_001",
        "core_EX1_002",
        "CS2_029",
        "CORE",
        "",
    ];
    let strip: Vec<Value> = ids
        .into_iter()
        .map(|id| json!([id, strip_set_prefix(id)]))
        .collect();
    let lookup: Vec<Value> = ids
        .into_iter()
        .map(|id| json!([id, card_id_lookup_keys(id)]))
        .collect();
    let coin: Vec<Value> = [
        "GAME_005",
        "CORE_GAME_005",
        "REV_COIN2",
        "TLC_COIN1",
        "JAIL_EVENT_COIN",
        "GAME_005e",
        "CS2_029",
        "",
    ]
    .into_iter()
    .map(|id| json!([id, is_the_coin(id)]))
    .collect();
    let format: Vec<Value> = [
        (None, 3, 1),
        (None, 5, 2),
        (None, 6, 0),
        (None, 2, 3),
        (Some(ArenaMode::Normal), 7, 0),
        (Some(ArenaMode::Underground), 1, 1),
    ]
    .into_iter()
    .map(|(mode, wins, losses)| json!([mode, wins, losses, arena_run_format(mode, wins, losses)]))
    .collect();
    let threshold: Vec<Value> = [ArenaMode::Normal, ArenaMode::Underground]
        .into_iter()
        .map(|mode| json!([mode, arena_high_wins_threshold(mode)]))
        .collect();
    // IR-G3-10：卡图回源链。渲染层 `<img>` 回退链（shared/cardArt.cardArtUpstreamUrls，
    // renderer shared/dom.ts 与 cardPop 都经它）与宿主 `card-art` 协议未命中时的回源同一口径；
    // IR-G3-02：同一组输入的缓存键（shared/cardArt.cardArtCacheKey ↔ card_art_cache_key）。
    // 第 7–10 条是非法品质 / 语言 / 尺寸、tile 忽略维度、首尾空白与非法 cardId 的归一
    // (cardId, 种类, 品质, 语言, 尺寸)
    type ArtInput<'a> = (
        &'a str,
        CardArtKind,
        Option<i64>,
        Option<&'a str>,
        Option<i64>,
    );
    let art_inputs: [ArtInput<'_>; 10] = [
        ("CS2_029", CardArtKind::Tile, None, None, None),
        (
            "CS2_029",
            CardArtKind::Render,
            Some(0),
            Some("zhCN"),
            Some(256),
        ),
        (
            "EX1_145",
            CardArtKind::Render,
            Some(0),
            Some("enUS"),
            Some(512),
        ),
        (
            "EX1_145",
            CardArtKind::Render,
            Some(1),
            Some("zhCN"),
            Some(512),
        ),
        (
            "EX1_145",
            CardArtKind::Render,
            Some(2),
            Some("enUS"),
            Some(256),
        ),
        (
            "EX1_145",
            CardArtKind::Render,
            Some(3),
            Some("zhCN"),
            Some(512),
        ),
        (
            "EX1_145",
            CardArtKind::Render,
            Some(9),
            Some("frFR"),
            Some(128),
        ),
        (
            "CS2_029",
            CardArtKind::Tile,
            Some(1),
            Some("enUS"),
            Some(512),
        ),
        (
            "  CS2_029  ",
            CardArtKind::Render,
            Some(1),
            Some("enUS"),
            Some(512),
        ),
        ("bad id", CardArtKind::Tile, None, None, None),
    ];
    let art: Vec<Value> = art_inputs
        .iter()
        .map(|&(id, kind, premium, locale, size)| {
            let urls = normalize_card_art(id, kind, premium, locale, size)
                .map(|a| card_art_upstream_urls(&a))
                .unwrap_or_default();
            json!([id, kind, premium, locale, size, urls])
        })
        .collect();
    let art_keys: Vec<Value> = art_inputs
        .iter()
        .map(|&(id, kind, premium, locale, size)| {
            let key =
                normalize_card_art(id, kind, premium, locale, size).map(|a| card_art_cache_key(&a));
            json!([id, kind, premium, locale, size, key])
        })
        .collect();
    // IR-G3-02：设置页安装目录的即时形状校验（shared/settingsMeta.hsPathShapeValid）与宿主
    // settings::hs_path_shape_valid 同口径（U+FEFF 这类 JS / Rust trim 口径不同的输入不收进来）
    let hs_path: Vec<Value> = [
        "",
        "   ",
        "C:\\Games\\Hearthstone",
        "c:/Games/Hearthstone",
        "D:\\",
        "  E:\\Hearthstone  ",
        "\\\\server\\share\\Hearthstone",
        "//server/share",
        "\\\\?\\C:\\Hearthstone",
        "C:Games",
        "Games\\Hearthstone",
        "/usr/games/hs",
        "C:\\bad\0path",
        "1:\\x",
    ]
    .into_iter()
    .map(|p| json!([p, hs_path_shape_valid(p)]))
    .collect();
    // IR-G3-02：法力曲线分桶（shared/curve.manaCurveBucket ↔ cards::analysis::mana_curve_bucket）
    let curve: Vec<Value> = [-1.0, 0.0, 0.5, 1.0, 3.0, 6.9, 7.0, 12.0]
        .into_iter()
        .map(|cost: f64| json!([cost, mana_curve_bucket(cost)]))
        .collect();
    // r7-wasm0a：下面四组不是口径函数，是 Rust 单源的登记表——此前由 Rust 测试读 TS 源码对拍，
    // 现在 Rust 只写出自己的值，由 TS 用例读生成物比对（删 TS 源码不再让 cargo test panic）。
    // ① 计数器 id 表（原 hm-core counters::tests 读 src/shared/counters.ts）：设置 counterModes 的键序
    let counter_ids: Vec<&str> = SPECIAL_COUNTER_IDS.iter().map(|c| c.as_str()).collect();
    // ② 出厂模块开关（原 hm-app settings::tests 读 src/shared/uiMode.ts）：`AppSettings::default()`
    //    里的 `show*` 布尔键，按字段序；TS 侧逐键对 UI_MODE_SHOW_KEYS / NORMAL_MODULE_OFF
    let show_defaults: Vec<Value> = default_settings_map()
        .into_iter()
        .filter(|(key, value)| key.starts_with("show") && value.is_boolean())
        .map(|(key, value)| json!([key, value]))
        .collect();
    // ③ IPC 入参名（原 hm-app ipc::tests::arg_names_match_frontend_shim 读 tauri/api.ts）：
    //    通道登记面的 (通道, 入参名)，按登记序；TS 侧与 IPC_ARG_NAMES 逐条比对
    let ipc_args: Vec<Value> = IPC_CHANNEL_POLICY
        .iter()
        .map(|p| json!([p.channel, p.args]))
        .collect();
    // ④ 契约类型名（原本文件 hand_written_ts_does_not_redeclare_contract_types 读 types.d.ts）：
    //    全部生成的类型名（字典序）；TS 侧扫 types.d.ts，不许手写同名 interface / type
    let type_names: Vec<String> = owners(&modules()).into_keys().collect();
    // w3-host-schema（WASM 批 3，M-08）：设置页宿主元数据的行表（`hm_app::settings::ui_schema`，76 行）。TS 侧
    // （contractVectors.test.ts）把其中 72 行投影回 `settingsMeta.SETTING_ROWS` 的形状逐行比对——批 3 切换前两份并存
    let settings_ui_rows =
        serde_json::to_value(hm_app::settings::ui_schema::settings_ui_schema().rows)
            .expect("序列化设置页行表");
    // WASM 批 2（w2-host-status）：普通 / 专家模式补丁（`hm_app::onboarding` 平移 `shared/uiMode.ts`，`set-ui-mode` 宿主拼补丁的口径）。
    // TS 侧（contractVectors.test.ts）用同一组输入跑 `uiModeShowPatch` / `uiModeCounterModes` 逐条比对
    let ui_mode_show: Vec<Value> = [UiMode::Normal, UiMode::Expert]
        .into_iter()
        .map(|mode| {
            let patch: Vec<Value> = hm_app::onboarding::ui_mode_show_patch(mode)
                .into_iter()
                .map(|(key, on)| json!([key, on]))
                .collect();
            json!([mode, patch])
        })
        .collect();
    let counter_sample = [
        SpecialCounterId::Fatigue,
        SpecialCounterId::Drawn,
        SpecialCounterId::Ceaseless,
        SpecialCounterId::Discovers,
        SpecialCounterId::DragonsInHand,
    ];
    let ui_mode_counters: Vec<Value> = [
        (UiMode::Normal, CounterVis::Auto),
        (UiMode::Normal, CounterVis::Never),
        (UiMode::Expert, CounterVis::Auto),
        (UiMode::Expert, CounterVis::Never),
    ]
    .into_iter()
    .map(|(mode, read)| {
        let modes = hm_app::onboarding::ui_mode_counter_modes(mode, |_, _| read);
        let rows: Vec<Value> = counter_sample
            .iter()
            .map(|id| json!([id, modes[id].mine, modes[id].opp]))
            .collect();
        json!([mode, read, rows])
    })
    .collect();
    // WASM 批 3（w3-host-counters，M-08 ①）：设置页计数器表的小节归属与对手侧可得（`hm_contract::counters_ui`，hm-ui
    // 设置页直接调、宿主 set-ui-mode 补丁同一份）。TS 侧（contractVectors.test.ts）对 `SPECIAL_COUNTER_TONE` /
    // `counterSideAvailable` 逐项比对：[id, 小节, 对手侧可设置]，按 SPECIAL_COUNTER_IDS 的顺序
    let counter_sections: Vec<Value> = SPECIAL_COUNTER_IDS
        .iter()
        .map(|&id| {
            json!([
                id,
                hm_core::counters_ui::counter_section(id).as_str(),
                hm_core::counters_ui::counter_side_available(id, CounterSide::Opp),
            ])
        })
        .collect();
    // r11-host-p3（D-18 / NEW-w2-deck-matches-03）：组卡器规则（`hm_contract::deck_rules`，经 `hm_core::deck_rules`
    // 重导出）与 TS `src/shared/deckBuilder.ts` 在批 3 切换前两份并存。同一组输入的期望值由 Rust 算出，
    // contractVectors.test.ts 逐条跑 deckBuilder.ts 对拍：合法性七问题、份数上限 / 传说、40 张、职业冲突（含双职业）、
    // 标准过期提示、常量
    let deck_rules = deck_rules_vectors();
    // r10-accept-fix4（P3-3）：宿主皮肤 VM（`hm_core::skin::skin_frame_vm`，输入经 `hm_app::skin_vm::skin_inputs` 从设置 JSON
    // 取——与帧装配同一条路径）。TS 侧（contractVectors.test.ts）用同一份设置跑 shared/skin.ts + 注入器口径
    // （resolveSkin → skinToCssVars / resolvedSurfaceTone / tileSurfaceTone / clampPanelAlpha）逐键比对：TS 悬浮层改读
    // SkinVM 之前两份实现并存，这组向量是它们之间唯一的连线。覆盖：预设 × 深 / 浅 / 跟随系统 × 简单层 / 高级层
    //（含高级层不合法回落、成对颜色只有一侧合法、底图、色盲方案、alpha 钳制）。值只能由 Rust 引擎算，不能手写
    let skin_defaults = default_settings_map();
    let skin_cases: [(&str, Value); 13] = [
        ("slate·深·简单层（出厂）", json!({})),
        (
            "slate·浅·简单层（出厂深底色随基底换浅，D2-01）",
            json!({ "skinBase": "light" }),
        ),
        (
            "ivory·深·简单层（主窗深底、面板浅面）",
            json!({ "skinPreset": "ivory" }),
        ),
        (
            "ivory·浅·简单层（悬浮层 alpha 低于浅色下限被钳）",
            json!({ "skinPreset": "ivory", "skinBase": "light", "overlayOpacity": 0.3 }),
        ),
        (
            "high-contrast·深·色盲方案 + 边框职业色",
            json!({
                "skinPreset": "high-contrast",
                "skinSemanticScheme": "deuteranopia",
                "skinClassScheme": "frame",
            }),
        ),
        (
            "streamer·浅·琥珀强调色（warn 守卫）",
            json!({ "skinPreset": "streamer", "skinBase": "light", "skinAccent": "#e0a13a" }),
        ),
        (
            "photo·深·底图（contain / 罩 .7 / 模糊 12）",
            json!({
                "skinPreset": "photo",
                "skinBgMode": "image",
                "skinBgImage": "file:///C:/Users/u/AppData/Roaming/HearthMate/skins/current/bg-1.png",
                "skinBgMask": 0.7,
                "skinBgBlur": 12,
                "skinBgFit": "contain",
                "overlayOpacity": 0.5,
            }),
        ),
        (
            "charcoal-gold·跟随系统·简单层",
            json!({ "skinPreset": "charcoal-gold", "skinBase": "auto" }),
        ),
        (
            "slate·深·高级层（强调 / 状态 / 悬浮层 / 圆角 / 动效）",
            json!({
                "skinAdvancedJson": json!({
                    "accent": { "color": "#d94f9a", "softPct": 18 },
                    "status": { "ok": "#2fa36b", "info": "#6a7fe0" },
                    "overlay": { "surfaceRgb": "10 12 18", "blur": 20, "chipAlpha": 0.8 },
                    "shape": { "radiusMd": 10, "radiusPanel": 14 },
                    "motion": { "reduce": true },
                })
                .to_string(),
            }),
        ),
        (
            "ivory·浅·高级层「浅基底 + 深底色」（D2-01）",
            json!({
                "skinPreset": "ivory",
                "skinBase": "light",
                "skinAdvancedJson": json!({ "base": "light", "surface": { "baseColor": "#1b1d24" } })
                    .to_string(),
            }),
        ),
        (
            "deep-sea·深·高级层不合法（整份回落简单层）",
            json!({
                "skinPreset": "deep-sea",
                "skinAdvancedJson": r#"{"surface":{"baseColor":"url(x)"}}"#,
            }),
        ),
        (
            "colorblind·跟随系统·高级层成对颜色 + tritanopia",
            json!({
                "skinPreset": "colorblind",
                "skinBase": "auto",
                "skinSemanticScheme": "tritanopia",
                "skinAdvancedJson": json!({
                    "surface": { "baseColor": { "dark": "#101418", "light": "#f5f7fa" } },
                    "text": { "primary": { "dark": "#f0f0f0", "light": "#1a1a1a" } },
                })
                .to_string(),
            }),
        ),
        (
            "slate·跟随系统·成对颜色只有浅侧合法（深色那两套回落简单层）",
            json!({
                "skinBase": "auto",
                "skinAdvancedJson": json!({
                    "surface": { "baseColor": { "light": "#fafafa", "dark": "url(x)" } },
                })
                .to_string(),
            }),
        ),
    ];
    let skin_vms: Vec<Value> = skin_cases
        .into_iter()
        .map(|(name, patch)| {
            let mut settings = serde_json::Map::new();
            for key in hm_app::skin_vm::SKIN_FP_KEYS {
                let value = skin_defaults.get(key).cloned().unwrap_or(Value::Null);
                settings.insert(key.to_string(), value);
            }
            if let Value::Object(patch) = patch {
                settings.extend(patch);
            }
            let settings = Value::Object(settings);
            let (inputs, opacity) = hm_app::skin_vm::skin_inputs(&settings);
            json!({
                "name": name,
                "settings": settings,
                "vm": hm_core::skin::skin_frame_vm(&inputs, opacity),
            })
        })
        .collect();
    let vectors = json!({
        "matchRateFromWl": rate,
        "matchWlOf": wl,
        "matchDurationBucket": duration,
        "matchMonthKey": month,
        "matchOppNameHits": opp,
        "isBattlegroundsType": bg,
        "stripSetPrefix": strip,
        "cardIdLookupKeys": lookup,
        "isTheCoin": coin,
        "arenaRunFormat": format,
        "arenaHighWinsThreshold": threshold,
        "cardArtUpstreamUrls": art,
        "cardArtCacheKey": art_keys,
        "hsPathShapeValid": hs_path,
        "manaCurveBucket": curve,
        "uiModeShowPatch": ui_mode_show,
        "uiModeCounterModes": ui_mode_counters,
        "counterSections": counter_sections,
        "settingsUiRows": settings_ui_rows,
        "builderConstants": deck_rules.constants,
        "builderDraftProblems": deck_rules.draft_problems,
        "builderDraftProblemsByKinds": deck_rules.by_kinds,
        "builderCanAdd": deck_rules.can_add,
        "builderMaxCopies": deck_rules.max_copies,
        "builderCapFor": deck_rules.cap_for,
        "builderStandardSetsStaleVisible": deck_rules.stale_hint,
        "skinFrameVm": skin_vms,
        "specialCounterIds": counter_ids,
        "defaultShowSettings": show_defaults,
        "ipcArgNames": ipc_args,
        "contractTypeNames": type_names,
    });
    let mut out = String::new();
    out.push_str(HEADER);
    out.push_str(
        "// 展示口径对拍向量（C1-11）：Rust 实现算出的期望值；src/test/contractVectors.test.ts 用同一组输入跑 TS 复刻逐条比对。\n",
    );
    out.push_str(
        "// 末尾四组是 Rust 单源登记表（r7-wasm0a）：计数器 id / 出厂模块开关 / IPC 入参名 / 契约类型名，由 TS 用例读来对拍。\n\n",
    );
    let _ = writeln!(
        out,
        "export const CONTRACT_VECTORS = {};",
        serde_json::to_string_pretty(&vectors).expect("序列化对拍向量")
    );
    out
}

/// D-18（NEW-w2-deck-matches-03）：组卡器规则的对拍向量，见 [`render_vectors`] 里的说明。每组都是非空数组
/// （contractVectors.test.ts 的首条用例要求）。
struct DeckRulesVectors {
    /// `[TS 常量名, 值]`
    constants: serde_json::Value,
    /// `{ klass, cards, problems, encodeProblem, canEncode, legal }`
    draft_problems: serde_json::Value,
    /// `[卡种数, 每种份数, klass, problems]`：卡 = dbfId 1..=卡种数、无职业（卡种 / 总量上限的大草稿不逐张写出）
    by_kinds: serde_json::Value,
    /// `{ cards, dbfId, rarity, verdict }`
    can_add: serde_json::Value,
    /// `[rarity, 上限]`
    max_copies: serde_json::Value,
    /// `[总量, 分母]`
    cap_for: serde_json::Value,
    /// `[format, cardSetsDegraded, 显示]`
    stale_hint: serde_json::Value,
}

fn deck_rules_vectors() -> DeckRulesVectors {
    use hm_core::deck_rules::{
        can_add, can_encode, cap_for, draft_problems, encode_problem, is_legal_deck, max_copies,
        standard_sets_stale_visible, AddVerdict, DraftCard, DraftProblem, BUILDER_FORMAT_STANDARD,
        BUILDER_FORMAT_WILD, DECK_MAX_SIZE, DECK_STANDARD_SIZE,
    };
    use serde_json::{json, Map, Value};

    /// `(dbfId, 份数, cardClass, classes)`
    type Spec = (
        i64,
        i64,
        Option<&'static str>,
        Option<&'static [&'static str]>,
    );
    const DK_HUNTER: &[&str] = &["DEATHKNIGHT", "HUNTER"];
    const MAGE_HUNTER_LOWER: &[&str] = &["mage", "hunter"];
    const NO_CLASSES: &[&str] = &[];
    const NEUTRAL_ONLY: &[&str] = &["NEUTRAL"];

    fn draft(specs: &[Spec]) -> Vec<DraftCard> {
        specs
            .iter()
            .map(|&(dbf_id, count, card_class, classes)| DraftCard {
                dbf_id,
                count,
                card_class: card_class.map(str::to_string),
                classes: classes.map(|ks| ks.iter().map(|k| (*k).to_string()).collect()),
                ..DraftCard::default()
            })
            .collect()
    }
    /// TS `BuilderCardLike` 的形状：`{ dbfId, count, cardClass?, classes? }`（缺省不写）。
    fn cards_json(cards: &[DraftCard]) -> Value {
        cards
            .iter()
            .map(|c| {
                let mut m = Map::new();
                m.insert("dbfId".to_string(), json!(c.dbf_id));
                m.insert("count".to_string(), json!(c.count));
                if let Some(k) = &c.card_class {
                    m.insert("cardClass".to_string(), json!(k));
                }
                if let Some(ks) = &c.classes {
                    m.insert("classes".to_string(), json!(ks));
                }
                Value::Object(m)
            })
            .collect()
    }
    fn problems_json(problems: &[DraftProblem]) -> Value {
        problems.iter().map(|p| json!(p.as_str())).collect()
    }

    let constants = json!([
        ["DECK_STANDARD_SIZE", DECK_STANDARD_SIZE],
        ["DECK_MAX_SIZE", DECK_MAX_SIZE],
        ["BUILDER_FORMAT_WILD", BUILDER_FORMAT_WILD],
        ["BUILDER_FORMAT_STANDARD", BUILDER_FORMAT_STANDARD],
    ]);

    let base: [Spec; 3] = [
        (1, 10, Some("MAGE"), None),
        (2, 10, Some("NEUTRAL"), None),
        (3, 10, None, None),
    ];
    let wrong: [Spec; 3] = [
        (1, 10, Some("ROGUE"), None),
        (2, 10, None, None),
        (3, 10, None, None),
    ];
    let dual: [Spec; 2] = [(1, 2, Some("HUNTER"), Some(DK_HUNTER)), (2, 28, None, None)];
    let problem_cases: Vec<(&str, Vec<DraftCard>)> = vec![
        ("", draft(&[])),
        ("MAGE", draft(&[])),
        ("MAGE", draft(&base)),
        (" mage ", draft(&base)),
        ("   ", draft(&base)),
        ("MAGE", draft(&wrong)),
        // NEW-w2-deck-matches-01：双职业牌任一职业命中即不冲突
        ("DEATHKNIGHT", draft(&dual)),
        ("MAGE", draft(&dual)),
        (
            "Mage",
            draft(&[
                (1, 2, Some("HUNTER"), Some(MAGE_HUNTER_LOWER)),
                (2, 28, None, None),
            ]),
        ),
        ("MAGE", draft(&[(1, 30, Some("ROGUE"), Some(NO_CLASSES))])),
        (
            "PRIEST",
            draft(&[(1, 2, None, Some(NEUTRAL_ONLY)), (2, 28, None, None)]),
        ),
        (
            "MAGE",
            draft(&[(1, 2, Some(""), None), (2, 28, None, None)]),
        ),
        ("MAGE", draft(&[(1, 2, None, None)])),
        ("WARRIOR", draft(&[(1, 2, Some("MAGE"), None)])),
        ("", draft(&[(1, 0, Some("ROGUE"), None)])),
        ("MAGE", draft(&[(-3, 1, None, None)])),
        ("MAGE", draft(&[(1, 41, None, None)])),
        ("MAGE", draft(&[(1, 21, None, None), (2, 20, None, None)])),
        ("MAGE", draft(&[(1, 20, None, None), (2, 20, None, None)])),
        ("MAGE", draft(&[(1, 31, None, None)])),
        // R11-X1：cardClass 缺省或 NEUTRAL 的多职业牌，classes 不含所选职业 -> classConflict（修前不报）；
        // 所选职业在 classes 里则不冲突。预期：MAGE x2 -> ["classConflict"]，HUNTER x2 -> []
        (
            "MAGE",
            draft(&[(1, 2, None, Some(DK_HUNTER)), (2, 28, None, None)]),
        ),
        (
            "MAGE",
            draft(&[
                (1, 2, Some("NEUTRAL"), Some(DK_HUNTER)),
                (2, 28, None, None),
            ]),
        ),
        (
            "HUNTER",
            draft(&[(1, 2, None, Some(DK_HUNTER)), (2, 28, None, None)]),
        ),
        (
            "hunter",
            draft(&[
                (1, 2, Some("NEUTRAL"), Some(DK_HUNTER)),
                (2, 28, None, None),
            ]),
        ),
    ];
    let draft_problem_rows: Vec<Value> = problem_cases
        .iter()
        .map(|(klass, cards)| {
            let problems = draft_problems(cards, klass);
            json!({
                "klass": klass,
                "cards": cards_json(cards),
                "problems": problems_json(&problems),
                "encodeProblem": encode_problem(cards).map(|p| DraftProblem::from(p).as_str()),
                "canEncode": can_encode(&problems),
                "legal": is_legal_deck(&problems),
            })
        })
        .collect();

    let by_kinds: Vec<Value> = [
        (40, 1, "MAGE"),
        (41, 1, "MAGE"),
        (120, 1, "MAGE"),
        (121, 1, "MAGE"),
        (121, 0, ""),
        (15, 2, "MAGE"),
        (29, 1, "PRIEST"),
        (0, 1, "MAGE"),
    ]
    .into_iter()
    .map(|(kinds, each, klass): (i64, i64, &str)| {
        let cards: Vec<DraftCard> = (1..=kinds)
            .map(|dbf_id| DraftCard {
                dbf_id,
                count: each,
                ..DraftCard::default()
            })
            .collect();
        json!([
            kinds,
            each,
            klass,
            problems_json(&draft_problems(&cards, klass))
        ])
    })
    .collect();

    let verdict = |v: AddVerdict| match v {
        AddVerdict::Ok => "ok",
        AddVerdict::Copies => "copies",
        AddVerdict::Full => "full",
    };
    let add_cases: [(Vec<DraftCard>, i64, Option<&str>); 11] = [
        (draft(&[]), 1, None),
        (draft(&[(1, 1, None, None)]), 1, Some("LEGENDARY")),
        (draft(&[(1, 1, None, None)]), 1, Some("legendary")),
        (draft(&[(1, 1, None, None)]), 1, Some("EPIC")),
        (draft(&[(1, 2, None, None)]), 1, None),
        (draft(&[(1, 2, None, None)]), 2, None),
        (draft(&[(1, 20, None, None), (2, 20, None, None)]), 3, None),
        (
            draft(&[(1, 20, None, None), (2, 20, None, None)]),
            1,
            Some("LEGENDARY"),
        ),
        (draft(&[(1, 20, None, None), (2, 19, None, None)]), 3, None),
        // 畸形草稿（同 dbfId 两行）：按第一条同 dbfId 的行判（TS `find`）
        (draft(&[(1, 1, None, None), (1, 1, None, None)]), 1, None),
        (draft(&[(1, 1, None, None)]), 1, Some("")),
    ];
    let can_add_rows: Vec<Value> = add_cases
        .iter()
        .map(|(cards, dbf_id, rarity)| {
            json!({
                "cards": cards_json(cards),
                "dbfId": dbf_id,
                "rarity": rarity,
                "verdict": verdict(can_add(cards, *dbf_id, *rarity)),
            })
        })
        .collect();

    let max_copies_rows: Vec<Value> = [
        None,
        Some("LEGENDARY"),
        Some("legendary"),
        Some("Legendary"),
        Some("EPIC"),
        Some("FREE"),
        Some(""),
    ]
    .into_iter()
    .map(|rarity: Option<&str>| json!([rarity, max_copies(rarity)]))
    .collect();
    let cap_for_rows: Vec<Value> = [0, 1, 29, 30, 31, 40, 41]
        .into_iter()
        .map(|total: i64| json!([total, cap_for(total)]))
        .collect();
    let stale_rows: Vec<Value> = [
        (BUILDER_FORMAT_STANDARD, Some(true)),
        (BUILDER_FORMAT_STANDARD, Some(false)),
        (BUILDER_FORMAT_STANDARD, None),
        (BUILDER_FORMAT_WILD, Some(true)),
        (BUILDER_FORMAT_WILD, Some(false)),
        (BUILDER_FORMAT_WILD, None),
        (0, Some(true)),
    ]
    .into_iter()
    .map(|(format, degraded): (i64, Option<bool>)| {
        json!([
            format,
            degraded,
            standard_sets_stale_visible(format, degraded)
        ])
    })
    .collect();

    DeckRulesVectors {
        constants,
        draft_problems: Value::Array(draft_problem_rows),
        by_kinds: Value::Array(by_kinds),
        can_add: Value::Array(can_add_rows),
        max_copies: Value::Array(max_copies_rows),
        cap_for: Value::Array(cap_for_rows),
        stale_hint: Value::Array(stale_rows),
    }
}

/// 全部生成物：文件名 → 内容。
fn render_all() -> BTreeMap<String, String> {
    let mods = modules();
    let owner = owners(&mods);
    let mut files = BTreeMap::new();
    for m in &mods {
        files.insert(m.file.to_string(), render_module(m, &owner));
    }
    files.insert("index.ts".to_string(), render_index(&mods));
    files.insert("vectors.ts".to_string(), render_vectors());
    files
}

fn bless_requested() -> bool {
    matches!(std::env::var(BLESS_ENV).as_deref(), Ok("1" | "true"))
}

/// 生成物目录里现有的 `.ts` 文件名。
fn existing_files(dir: &Path) -> BTreeSet<String> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return BTreeSet::new();
    };
    entries
        .flatten()
        .filter_map(|e| e.file_name().to_str().map(str::to_owned))
        .filter(|n| n.ends_with(".ts"))
        .collect()
}

/// 门禁：仓库里的生成物必须等于从 Rust 类型重新渲染的结果（`HM_TS_BLESS=1` 时改为写回）。
#[test]
fn generated_contract_is_up_to_date() {
    let dir = repo_root().join(CONTRACT_DIR);
    let files = render_all();
    if bless_requested() {
        std::fs::create_dir_all(&dir).expect("创建生成物目录失败");
        for (name, content) in &files {
            std::fs::write(dir.join(name), content).expect("写生成物失败");
        }
        for stale in existing_files(&dir) {
            if !files.contains_key(&stale) {
                std::fs::remove_file(dir.join(&stale)).expect("删除过期生成物失败");
            }
        }
        return;
    }
    let mut problems = Vec::new();
    for (name, want) in &files {
        match std::fs::read_to_string(dir.join(name)) {
            // .gitattributes 已统一 LF；仍按 LF 比，免得 CRLF 检出误报
            Ok(have) if have.replace("\r\n", "\n") == *want => {}
            Ok(_) => problems.push(format!("{name}：与 Rust 类型重新渲染的结果不一致")),
            Err(e) => problems.push(format!("{name}：读不到（{e}）")),
        }
    }
    for extra in existing_files(&dir) {
        if !files.contains_key(&extra) {
            problems.push(format!("{extra}：不是生成物（生成目录里只许有生成的文件）"));
        }
    }
    assert!(
        problems.is_empty(),
        "{CONTRACT_DIR} 过期（{} 处）：\n{}\n改了 Rust 契约类型后执行 `{BLESS_ENV}=1 cargo test -p hm-app --test ts_contract` 重新生成并提交",
        problems.len(),
        problems.join("\n")
    );
}

/// 每个被引用的契约类型都得有人导出——否则生成物里是悬空的名字，前端编译才发现。
#[test]
fn every_dependency_is_exported() {
    let mods = modules();
    let owner = owners(&mods);
    let mut missing = BTreeSet::new();
    for m in &mods {
        for e in &m.types {
            for dep in &e.deps {
                if !owner.contains_key(dep) {
                    missing.insert(format!("{dep}（被 {} 引用）", e.name));
                }
            }
        }
    }
    assert!(
        missing.is_empty(),
        "这些类型被引用了却没在 modules() 里导出：\n{}",
        missing.into_iter().collect::<Vec<_>>().join("\n")
    );
}

/// 模块表里的名字就是 ts-rs 的名字（没有 `ts(rename)` 之类的偏差）。
#[test]
fn type_names_match_ts_rs_idents() {
    for m in modules() {
        for e in &m.types {
            assert_eq!(e.name, e.ident, "{} 的 ts-rs 名不同", e.name);
            assert!(
                e.decl.starts_with(&format!("type {} ", e.name)),
                "{} 的声明形状异常：{}",
                e.name,
                e.decl
            );
        }
    }
}

/// 渲染口径：`i64` 不得以 `bigint` 出现；映射类型全部改写成 `Record`。
#[test]
fn rendered_contract_has_no_bigint_or_optional_maps() {
    for (name, content) in render_all() {
        let code: String = content
            .lines()
            .filter(|l| {
                let t = l.trim_start();
                !(t.starts_with("//") || t.starts_with('*') || t.starts_with("/*"))
            })
            .collect::<Vec<_>>()
            .join("\n");
        assert_eq!(
            replace_word(&code, "bigint", "\u{0}"),
            code,
            "{name} 里还有 bigint"
        );
        assert!(!code.contains("[key in "), "{name} 里还有未改写的映射类型");
    }
}

/// 可空字段按 Rust 的序列化口径出 `T | null`（D-1 之前手写 types.ts 的口径，一处不少）。
#[test]
fn nullable_fields_render_as_null_unions() {
    let files = render_all();
    let state = &files["state.ts"];
    for field in [
        "deck: DeckVM | null",
        "secrets: SecretVM | null",
        "grave: GraveVM | null",
        "board: BoardVM | null",
        "counters: CountersVM | null",
        "effects: EffectsVM | null",
        "discover: DiscoverVM | null",
        "session: SessionRecapVM | null",
        "bg: BgVM | null",
        "bgPool: BgPoolVM | null",
        "metaStats: Record<string, MetaStatEntry> | null",
        "metaStatsSources: Record<string, MetaStatSourceEntry> | null",
        "cloud: CloudVM | null",
    ] {
        assert!(state.contains(field), "state.ts 缺 `{field}`");
    }
    let cards = &files["cards.ts"];
    assert!(cards.contains("card: CardLiteVM | null"));
    assert!(cards.contains("dynamic?: DynamicRelatedVM | null"));
    // 品牌字段（O-12）随整型覆写带过去
    let settings = &files["settings.ts"];
    assert!(settings.contains("readonly __unit?: 'px'"));
    assert!(settings.contains("readonly __unit?: 'ratio'"));
    assert!(settings.contains("counterModes: Record<SpecialCounterId, CounterSideModes>"));
}

// 「手写 TS 不得再声明契约类型」（原 `hand_written_ts_does_not_redeclare_contract_types`，读
// `src/renderer/src/types.d.ts`）r7-wasm0a 起移到 TS 侧：`src/test/contractVectors.test.ts` 按对拍向量
// `contractTypeNames`（上面 render_vectors ④）扫 types.d.ts，并断言 `src/shared/types.ts` 不存在。

/* ───────────── IR-G-11：往返夹具覆盖契约的每一条字段路径 ───────────── */

/// hm-core 契约往返测试的饱和样本（`node scripts/gen-rust-contract-fixture.mjs` 生成）。
const APPSTATE_SAMPLE: &str = "crates/hm-core/tests/fixtures/appstate.sample.json";

/// 去掉块注释（ts-rs 的字段文档是 `/** … */`）。
fn strip_block_comments(src: &str) -> String {
    let mut out = String::with_capacity(src.len());
    let mut rest = src;
    while let Some(start) = rest.find("/*") {
        out.push_str(&rest[..start]);
        rest = match rest[start..].find("*/") {
            Some(end) => &rest[start + end + 2..],
            None => "",
        };
    }
    out.push_str(rest);
    out
}

/// 按顶层（括号 / 引号深度为 0）的 `sep` 切分，去空段。
fn split_top(src: &str, sep: char) -> Vec<String> {
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    for ch in src.chars() {
        if let Some(q) = quote {
            cur.push(ch);
            if ch == q {
                quote = None;
            }
            continue;
        }
        match ch {
            '"' | '\'' => {
                quote = Some(ch);
                cur.push(ch);
            }
            '{' | '[' | '(' | '<' => {
                depth += 1;
                cur.push(ch);
            }
            '}' | ']' | ')' | '>' => {
                depth -= 1;
                cur.push(ch);
            }
            c if c == sep && depth == 0 => out.push(std::mem::take(&mut cur)),
            c => cur.push(c),
        }
    }
    out.push(cur);
    out.into_iter()
        .map(|seg| seg.trim().to_string())
        .filter(|seg| !seg.is_empty())
        .collect()
}

/// 契约类型名 → 渲染后的声明体（`type X = <body>;` 里的 `<body>`，块注释已去掉）。
fn contract_decls() -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for m in modules() {
        for e in &m.types {
            let decl = strip_block_comments(&render_decl(&e.decl));
            let head = format!("type {} = ", e.name);
            let body = decl
                .trim()
                .strip_prefix(&head)
                .unwrap_or(decl.trim())
                .trim()
                .trim_end_matches(';')
                .trim()
                .to_string();
            out.insert(e.name.to_string(), body);
        }
    }
    out
}

/// 对象字面量类型 `{ a: T, b?: U, readonly __unit?: 'px' }` → `(名字, 类型)`。
fn object_fields(obj: &str) -> Vec<(String, String)> {
    let inner = obj
        .trim()
        .strip_prefix('{')
        .and_then(|rest| rest.strip_suffix('}'))
        .unwrap_or("");
    split_top(inner, ',')
        .into_iter()
        .filter_map(|seg| {
            let (name, ty) = seg.split_once(':')?;
            let name = name
                .trim()
                .trim_start_matches("readonly ")
                .trim()
                .trim_end_matches('?')
                .trim()
                .to_string();
            Some((name, ty.trim().to_string()))
        })
        .collect()
}

/// `Array<T>` / `Record<K, V>` 的尖括号内文。
fn generic_inner<'a>(ty: &'a str, head: &str) -> Option<&'a str> {
    ty.strip_prefix(head)
        .and_then(|rest| rest.strip_prefix('<'))
        .and_then(|rest| rest.strip_suffix('>'))
}

/// 类型（去掉 `| null` 后）是否是有字段可查的对象（含数组 / 映射的元素）。
fn is_object_type(decls: &BTreeMap<String, String>, ty: &str, depth: usize) -> bool {
    if depth > 16 {
        return false;
    }
    let alts = split_top(ty, '|');
    let non_null: Vec<&String> = alts.iter().filter(|a| a.as_str() != "null").collect();
    let [t] = non_null.as_slice() else {
        return false;
    };
    let t = t.as_str();
    if t.starts_with('{') || split_top(t, '&').len() > 1 {
        return true;
    }
    if let Some(el) = generic_inner(t, "Array") {
        return is_object_type(decls, el, depth + 1);
    }
    if let Some(args) = generic_inner(t, "Record") {
        return split_top(args, ',')
            .last()
            .is_some_and(|value| is_object_type(decls, value, depth + 1));
    }
    decls
        .get(t)
        .is_some_and(|body| is_object_type(decls, body, depth + 1))
}

/// 路径覆盖记账：`seen` 是按契约应当出现的路径（数组元素记 `[]`、映射值记 `{}`），`present` 是
/// 夹具里至少出现过一次的。
#[derive(Default)]
struct PathCoverage {
    seen: BTreeSet<String>,
    present: BTreeSet<String>,
    /// 正在展开的具名声明（祖先链），递归类型的守卫
    stack: Vec<String>,
}

impl PathCoverage {
    fn note(&mut self, path: String, present: bool) {
        if present {
            self.present.insert(path.clone());
        }
        self.seen.insert(path);
    }

    /// 按类型 `ty` 遍历夹具里的值 `v`。
    fn walk(
        &mut self,
        decls: &BTreeMap<String, String>,
        v: &serde_json::Value,
        ty: &str,
        path: &str,
    ) {
        let alts = split_top(ty, '|');
        let non_null: Vec<&String> = alts.iter().filter(|a| a.as_str() != "null").collect();
        if v.is_null() {
            // `T | null` 的对象字段要给非空值，否则下面整棵都没覆盖
            if let [t] = non_null.as_slice() {
                if is_object_type(decls, t, 0) {
                    self.note(format!("{path} (non-null)"), false);
                }
            }
            return;
        }
        // 字面量联合 / 基本类型：没有下一层
        let [t] = non_null.as_slice() else {
            return;
        };
        let t = t.as_str();
        let parts = split_top(t, '&');
        if parts.len() > 1 {
            for part in &parts {
                self.walk(decls, v, part, path);
            }
            return;
        }
        if t.starts_with('{') {
            let Some(obj) = v.as_object() else {
                return;
            };
            for (name, field_ty) in object_fields(t) {
                // TS 品牌字段（`__unit`）只在编译期存在
                if name.starts_with("__") {
                    continue;
                }
                let child_path = format!("{path}.{name}");
                self.note(child_path.clone(), obj.contains_key(&name));
                if let Some(child) = obj.get(&name) {
                    self.walk(decls, child, &field_ty, &child_path);
                }
            }
            return;
        }
        if let Some(el) = generic_inner(t, "Array") {
            let Some(items) = v.as_array() else {
                return;
            };
            if is_object_type(decls, el, 0) {
                self.note(format!("{path}[] (non-empty)"), !items.is_empty());
            }
            let item_path = format!("{path}[]");
            for item in items {
                self.walk(decls, item, el, &item_path);
            }
            return;
        }
        if let Some(args) = generic_inner(t, "Record") {
            let Some(obj) = v.as_object() else {
                return;
            };
            let args = split_top(args, ',');
            let Some(value_ty) = args.last() else {
                return;
            };
            if is_object_type(decls, value_ty, 0) {
                self.note(format!("{path}{{}} (non-empty)"), !obj.is_empty());
            }
            let value_path = format!("{path}{{}}");
            for value in obj.values() {
                self.walk(decls, value, value_ty, &value_path);
            }
            return;
        }
        if let Some(body) = decls.get(t) {
            // 递归类型（`UiText.fallback: UiText`、`parts: Array<UiText>`）：同一声明在祖先链上已展开过就不再
            // 下钻——否则「每条路径都出现」要求夹具无限嵌套。递归位置本身（非空 / 非空数组）照样记账
            if self.stack.iter().any(|s| s == t) {
                return;
            }
            self.stack.push(t.to_owned());
            self.walk(decls, v, body, path);
            self.stack.pop();
        }
    }
}

/// IR-G-11：往返夹具头注释称「每个可选字段都有值」，实缺 82 条路径（`hs.loopHealth` /
/// `hs.restoreNotice` 整棵、`arenaSeason.normal/underground`、`cardsDb.downloadedBytes/totalBytes/
/// gameBuild`、`session.bgDuo*` 等）——嵌套结构体加 / 改字段时往返测试照绿。现在按生成物（前端 import 的
/// 同一份声明）从 `AppState` 逐层遍历：每条字段路径（数组元素 / 映射值里的嵌套字段按「任一实例出现即算」）
/// 在夹具里至少出现一次，`T | null` 的对象字段与对象数组 / 映射至少给一个非空值。契约加了字段而夹具没补，
/// 这里红；补法见 `scripts/gen-rust-contract-fixture.mjs`。
#[test]
fn appstate_sample_covers_every_contract_path() {
    let decls = contract_decls();
    assert!(
        decls.get("AppState").is_some_and(|b| b.starts_with('{')),
        "生成物里找不到 AppState 的对象声明"
    );
    let text = std::fs::read_to_string(repo_root().join(APPSTATE_SAMPLE))
        .unwrap_or_else(|e| panic!("读 {APPSTATE_SAMPLE} 失败：{e}"));
    let sample: serde_json::Value =
        serde_json::from_str(&text).unwrap_or_else(|e| panic!("{APPSTATE_SAMPLE} 不是 JSON：{e}"));
    let mut coverage = PathCoverage::default();
    coverage.walk(&decls, &sample, "AppState", "$");
    assert!(
        coverage.seen.len() > 1000,
        "遍历失灵：只见到 {} 条路径",
        coverage.seen.len()
    );
    let missing: Vec<&String> = coverage
        .seen
        .iter()
        // 字典另走 `i18n` 事件（M-04），样本里只放两条示意
        .filter(|p| !coverage.present.contains(*p) && !p.starts_with("$.i18n"))
        .collect();
    assert!(
        missing.is_empty(),
        "{APPSTATE_SAMPLE} 没覆盖 {} 条契约路径（改 scripts/gen-rust-contract-fixture.mjs 补值后重跑）：\n{}",
        missing.len(),
        missing
            .iter()
            .map(|p| p.as_str())
            .collect::<Vec<_>>()
            .join("\n")
    );
}

/// 覆盖遍历的口径自测：缺字段、空对象数组、`T | null` 取 null 都记为未覆盖；品牌字段不算。
#[test]
fn path_coverage_walker_flags_gaps() {
    let mut decls = BTreeMap::new();
    decls.insert(
        "Root".to_string(),
        "{ a: number, b?: Inner, list: Array<Inner>, map: Record<string, Inner>, n: Inner | null, lit?: \"x\" | \"y\", readonly __unit?: 'px' }"
            .to_string(),
    );
    decls.insert(
        "Inner".to_string(),
        "{ c?: string, d: boolean }".to_string(),
    );
    let sample = serde_json::json!({
        "a": 1,
        "list": [{ "d": true }, { "c": "x", "d": false }],
        "map": {},
        "n": null,
    });
    let mut coverage = PathCoverage::default();
    coverage.walk(&decls, &sample, "Root", "$");
    let missing: BTreeSet<&str> = coverage
        .seen
        .iter()
        .filter(|p| !coverage.present.contains(*p))
        .map(String::as_str)
        .collect();
    let want: BTreeSet<&str> = ["$.b", "$.map{} (non-empty)", "$.n (non-null)", "$.lit"]
        .into_iter()
        .collect();
    assert_eq!(missing, want);
    assert!(
        coverage.present.contains("$.list[].c"),
        "数组元素按任一实例出现即算覆盖"
    );
    assert!(!coverage.seen.iter().any(|p| p.contains("__unit")));
}

#[test]
fn render_helpers() {
    let names = referenced_names(
        "type A = { \n/**\n * 见 `CardVM`\n */\nb: B | \"CardVM\", c: Array<C1>, d: 'X' };",
    );
    assert!(names.contains("B") && names.contains("C1") && names.contains("A"));
    assert!(
        !names.contains("CardVM"),
        "注释与字符串里的名字不算引用：{names:?}"
    );
    assert!(!names.contains("X"));
    assert_eq!(
        replace_word("a: bigint, bigints: x", "bigint", "number"),
        "a: number, bigints: x"
    );
    assert_eq!(
        rewrite_mapped_types("m: { [key in string]?: Array<{ a: number, }> }, n: number"),
        "m: Record<string, Array<{ a: number, }>>, n: number"
    );
    assert_eq!(
        rewrite_mapped_types("{ [key in string]?: { [key in K]?: V } } | null"),
        "Record<string, Record<K, V>> | null"
    );
}
