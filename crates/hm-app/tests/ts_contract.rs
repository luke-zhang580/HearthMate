//! 契约 TS 形状（D-1 起 Rust 契约类型 → ts-rs → `src/shared/contract/*.ts`）的**内存渲染**用例。
//!
//! # r15-prep-stack：生成物随 TS 渲染层删除
//!
//! r15 删掉 TS 主窗（r15-rebase-main）、TS 悬浮层（r15-del-ovl-ts）与两窗共用的共享 TS（r15-de-npm），
//! 仓库里不再有 `src/shared/contract/*.ts`、`vectors.ts`、`skinMatrix.json` 这些 ts-rs / Rust 生成物，也不再有读它们的
//! TS 用例。原先的「生成物与 Rust 重新渲染逐字节相同」门禁（`generated_contract_is_up_to_date`，`HM_TS_BLESS=1` 写回）、
//! 对拍向量（`render_vectors` → `vectors.ts`）与皮肤全矩阵（`render_skin_matrix` → `skinMatrix.json`）随之删除；
//! 运行期契约测试早在 r15-contract-rs 就改读 Rust 真源字段表（`test_support::contract_fields`）。
//!
//! 留下的只在内存里用 ts-rs 渲染、**不读写任何文件**（`ts-export` feature 仍在，待编排者裁定去留，见
//! `impl/r15/reports/r15-prep-stack.md`）：
//! - IR-G-11 [`appstate_sample_covers_every_contract_path`]：往返夹具 `appstate.sample.json` 覆盖契约的每一条字段路径
//!   ——这是删掉 ts-rs 之前唯一要先找到替代（追踪型 serde Deserializer）的一条；
//! - 契约类型图的自洽（每个被引用的类型都有人导出、名字等于 ts-rs 名）与渲染口径（`i64` 不出 `bigint`、
//!   可空字段出 `T | null`）；
//! - 皮肤全矩阵的输入表与验收 harness 一致（纯 Rust）。
//!
//! 渲染口径（ts-rs 原样输出之外只做三件事）：`i64` 的 `bigint` 改写成 `number`；`IndexMap<K, V>` 的可选映射类型
//! 改写成 `Record<K, V>`；每份模块按 ts-rs 依赖补 `import type`。可选性来自 Rust：`contract!` 宏给结构体打
//! `ts(optional_fields)`，`Option` 字段一律 `f?: T`；真正序列化出 `null` 的字段逐个标 `ts(optional = false)`。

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
    BoardKeywordMark, GravePoolKey, OppHandSource, OppHandTurnKind, OppHandTurnLabelVM, OppKvRowVM,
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
    SkinFrameVM, SkinHostsVM, SkinIssueCode, SkinIssueParam, SkinIssueVM, SkinSettings, SkinTone,
    SkinVM,
};
use hm_core::types::*;
use ts_rs::TS;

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
                AssembleComponentVM,
                AssemblePoolVM,
                DynamicRelatedVM,
                CardDetailVM,
                CardDynamicPartVM,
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
                // r14-host-gaps：对手面板推测分节的键值提示一行（OppPanelVM.guessTip）
                OppKvRowVM,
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
                // C8：本次运行没能保存的对局
                LostMatchesVM,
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
                // OBS 浏览器源 HTTP 服务启动失败的原因
                HttpOverlayErrorKind,
                HttpOverlayErrorVM,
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
                OnboardToggleVM,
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
                SkinSettings,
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
                // WASM 批 2：单局「留牌对比」（get-match-detail 的 mulliganView）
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
                MatchDetailReply,
                DeckConstructionCard,
                SideboardRule,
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
                RestoreDataAction,
                RestoreDataOptions,
                RestoreEntryKind,
                RestorePreviewEntry,
                RestoreSkippedLines,
                RestorePreview,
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
                SkinDraftInput,
                SkinDraftReply,
                SkinBuiltinPreset,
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
                // r15 外部审阅 U6：twitch-auth（Device Code 授权）的入参与回包
                TwitchAuthAction,
                TwitchAuthPhase,
                TwitchAuthRequest,
                TwitchAuthReply,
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
                // r14-p3-settings：页面现场填字槽的文案（行的 labelText / hintText）
                SettingSlotText,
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
/// `ts(type = "…")` 整型覆写的类型没有 ts-rs 依赖信息，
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

/// 皮肤全矩阵的一组输入：名字 + 压在 13 个皮肤设置键（[`hm_app::skin_vm::SKIN_FP_KEYS`]）出厂值上的补丁。
type SkinMatrixCase = (String, serde_json::Value);

/// r12 验收方全矩阵 harness（`matrix.mjs gen`，ACCEPTANCE-LOG-r12 §4）的 258 组，规则、名字与顺序照抄：
/// 9 预设 × 3 基底 × {出厂底色 / 预设底色}；× {深, 浅} × 不透明度 .3 / .4 / .7 / 1；职业 / 语义方案三组；
/// 自定义强调色；反档底色；photo 底图（内置纹理 / `file://` / `data:` × cover / contain / tile）；
/// 非 photo 的底图模式；高级层 5 种（方案 / 底色 / 坏颜色 / 坏 JSON / 越界 alpha）+ 跟随系统三组；
/// `custom:` 与未知预设。
fn skin_matrix_harness_cases() -> Vec<SkinMatrixCase> {
    use hm_core::skin::{preset_bg_color, PRESET_IDS};
    use serde_json::json;

    let mut out: Vec<SkinMatrixCase> = Vec::new();
    for p in PRESET_IDS {
        for b in ["dark", "light", "auto"] {
            // 跟随系统的预设底色按深色那一侧取（harness 同口径）
            let tone = if b == "light" {
                SkinTone::Light
            } else {
                SkinTone::Dark
            };
            out.push((
                format!("{p}/{b}/factoryBg"),
                json!({ "skinPreset": p, "skinBase": b }),
            ));
            out.push((
                format!("{p}/{b}/presetBg"),
                json!({ "skinPreset": p, "skinBase": b, "skinBgColor": preset_bg_color(p, tone) }),
            ));
        }
    }
    for p in PRESET_IDS {
        for b in ["dark", "light"] {
            for (tag, opacity) in [("0.3", 0.3), ("0.4", 0.4), ("0.7", 0.7), ("1", 1.0)] {
                out.push((
                    format!("{p}/{b}/opacity{tag}"),
                    json!({ "skinPreset": p, "skinBase": b, "overlayOpacity": opacity }),
                ));
            }
        }
    }
    for p in PRESET_IDS {
        for (class, semantic) in [
            ("frame", "deuteranopia"),
            ("frame", "tritanopia"),
            ("wow", "tritanopia"),
        ] {
            out.push((
                format!("{p}/dark/{class}-{semantic}"),
                json!({ "skinPreset": p, "skinClassScheme": class, "skinSemanticScheme": semantic }),
            ));
        }
    }
    for p in PRESET_IDS {
        for b in ["dark", "light"] {
            out.push((
                format!("{p}/{b}/customAccent"),
                json!({ "skinPreset": p, "skinBase": b, "skinAccent": "#e0a020" }),
            ));
        }
    }
    // 反档底色：浅基底 + 深底色 / 深基底 + 浅底色（用户自选，非出厂）
    for p in PRESET_IDS {
        out.push((
            format!("{p}/light/darkUserBg"),
            json!({ "skinPreset": p, "skinBase": "light", "skinBgColor": "#10141c" }),
        ));
        out.push((
            format!("{p}/dark/lightUserBg"),
            json!({ "skinPreset": p, "skinBase": "dark", "skinBgColor": "#f4f1ea" }),
        ));
    }
    // 底图：内置纹理 / 用户 file:// / data:，三种 fit，罩与模糊随 fit 变
    for b in ["dark", "light"] {
        for (image, tag) in [
            ("", "builtin"),
            ("file:///home/u/pic.png", "file"),
            ("data:image/png;base64,AAAA", "data"),
        ] {
            for fit in ["cover", "contain", "tile"] {
                let mask = if fit == "tile" { 0.2 } else { 0.55 };
                let blur = if fit == "contain" { 0.0 } else { 6.0 };
                out.push((
                    format!("photo/{b}/{tag}/{fit}"),
                    json!({
                        "skinPreset": "photo",
                        "skinBase": b,
                        "skinBgMode": "image",
                        "skinBgImage": image,
                        "skinBgFit": fit,
                        "skinBgMask": mask,
                        "skinBgBlur": blur,
                    }),
                ));
            }
        }
    }
    out.push((
        "slate/dark/imageModeNoPhoto".to_string(),
        json!({ "skinBgMode": "image", "skinBgImage": "file:///x.jpg" }),
    ));
    let surface = r##"{"surface":{"baseColor":"#0e1a2b"}}"##;
    let advanced = [
        (
            "semantic",
            r#"{"semantic":{"classScheme":"frame","semanticScheme":"tritanopia"}}"#,
        ),
        ("surface", surface),
        ("badColor", r#"{"surface":{"baseColor":"not-a-color"}}"#),
        ("badJson", "{not json"),
        ("hugeAlpha", r#"{"overlay":{"alpha":9}}"#),
    ];
    for p in PRESET_IDS {
        for (tag, text) in advanced {
            out.push((
                format!("{p}/dark/adv-{tag}"),
                json!({ "skinPreset": p, "skinAdvancedJson": text }),
            ));
        }
    }
    for p in ["slate", "ivory", "high-contrast"] {
        out.push((
            format!("{p}/auto/adv-surface"),
            json!({ "skinPreset": p, "skinBase": "auto", "skinAdvancedJson": surface }),
        ));
    }
    out.push((
        "custom:foo/dark".to_string(),
        json!({ "skinPreset": "custom:foo" }),
    ));
    out.push((
        "unknown-preset/dark".to_string(),
        json!({ "skinPreset": "no-such-preset" }),
    ));
    out
}

/// 设置页三档基底名 → 设置值。
fn skin_base_named(name: &str) -> SkinBase {
    match name {
        "light" => SkinBase::Light,
        "auto" => SkinBase::Auto,
        _ => SkinBase::Dark,
    }
}

/// 画廊点预设写下的那组简单层键（appSettings.presetPatch 同口径），再按设置页切「基底」的补丁切到 `next`
/// （overlayPanelToneSkin.test.ts `picked` / soloPanelSurfaceSkin.test.ts `ivoryThen`）。
fn skin_matrix_picked(preset: &str, next: &str, system_light: bool) -> serde_json::Value {
    use hm_core::skin::{base_switch_patch, preset_skin, resolve_color, SkinSettings};

    let skin = preset_skin(preset);
    let factory = SkinSettings::default();
    let accent = resolve_color(&skin.accent.color, skin.base, &factory.skin_accent);
    let bg = resolve_color(&skin.surface.base_color, skin.base, &factory.skin_bg_color);
    let chosen = SkinSettings {
        skin_preset: preset.to_string(),
        skin_base: if skin.base == SkinTone::Light {
            SkinBase::Light
        } else {
            SkinBase::Dark
        },
        skin_accent: accent.clone(),
        skin_bg_color: bg.clone(),
        ..factory
    };
    let switch = base_switch_patch(&chosen, skin_base_named(next), system_light);
    serde_json::json!({
        "skinPreset": preset,
        "skinBase": switch.skin_base,
        "skinAccent": accent,
        "skinBgColor": switch.skin_bg_color.unwrap_or(bg),
    })
}

/// 某预设在某基底（深 / 浅）下的出厂底色（soloPanelSurfaceSkin / overlayDimRowsContrast 的扫描口径）。
fn skin_matrix_preset_base(preset: &str, base: &str) -> serde_json::Value {
    let tone = if base == "light" {
        SkinTone::Light
    } else {
        SkinTone::Dark
    };
    serde_json::json!({
        "skinPreset": preset,
        "skinBase": base,
        "skinBgColor": hm_core::skin::preset_bg_color(preset, tone),
    })
}

/// 补丁再压一个 `overlayOpacity`（只影响悬浮层那套的 `panelAlpha`）。
fn skin_matrix_opacity(mut patch: serde_json::Value, opacity: f64) -> serde_json::Value {
    patch["overlayOpacity"] = serde_json::json!(opacity);
    patch
}

/// 对比度用例实际喂进注入器的设置（`contrast/*`）：全量锁覆盖到它们，对比度结论才能原样平移到出货的 Rust 产出。
/// harness 那 258 组用的是出厂强调色 / 出厂底色，覆盖不到「画廊点预设再切基底」与 .4 / .85 / .6 这几档；
/// skinMatrixParity.test.ts 用 TS 的派生函数把这几份设置重算一遍，逐份核对都在表里（两边派生不一致也会红）。
fn skin_matrix_contrast_cases() -> Vec<SkinMatrixCase> {
    use hm_core::skin::PRESET_IDS;
    use serde_json::json;

    let mut out: Vec<SkinMatrixCase> = Vec::new();
    // overlayPanelToneSkin.test.ts：ACCEPTANCE + MIRROR_AND_BASELINE 六组（全屏层 / 独立窗，注入 overlayOpacity .94）
    for (preset, next, system_light) in [
        ("slate", "light", false),
        ("slate", "auto", true),
        ("ivory", "dark", false),
        ("ivory", "auto", false),
        ("slate", "dark", false),
        ("ivory", "light", false),
    ] {
        let scheme = if system_light { "sysLight" } else { "sysDark" };
        out.push((
            format!("contrast/panelTone/{preset}-to-{next}/{scheme}"),
            skin_matrix_opacity(skin_matrix_picked(preset, next, system_light), 0.94),
        ));
    }
    // soloPanelSurfaceSkin.test.ts IR-H2-02-r2：象牙 → 深色 / 跟随系统（系统深色），与不回退组「石板浅色 + 出厂底色」，注入 .85
    for next in ["dark", "auto"] {
        out.push((
            format!("contrast/soloTile/ivory-to-{next}/sysDark"),
            skin_matrix_opacity(skin_matrix_picked("ivory", next, false), 0.85),
        ));
    }
    out.push((
        "contrast/soloTile/slate/light/presetBg".to_string(),
        skin_matrix_opacity(skin_matrix_preset_base("slate", "light"), 0.85),
    ));
    // overlayDimRowsContrast.test.ts combos()：全部预设 × 深 / 浅（出厂底色）× 滑杆下限 .4
    // （出厂 .94 那一档就是 harness 的 `<预设>/<基底>/presetBg`；soloPanelSurfaceSkin ① 同一组设置、不经不透明度）
    for p in PRESET_IDS {
        for b in ["dark", "light"] {
            out.push((
                format!("contrast/dimRows/{p}/{b}/opacity0.4"),
                skin_matrix_opacity(skin_matrix_preset_base(p, b), 0.4),
            ));
        }
    }
    // skinInjectDom.test.ts：出厂 .85、强调色 #1e9e5a × .85 / .6、高级层「名义浅基底 + 深底色」/「名义深基底 + 浅底色」
    out.push((
        "contrast/inject/factory".to_string(),
        json!({ "overlayOpacity": 0.85 }),
    ));
    out.push((
        "contrast/inject/accent".to_string(),
        json!({ "skinAccent": "#1e9e5a", "overlayOpacity": 0.85 }),
    ));
    out.push((
        "contrast/inject/accent/opacity0.6".to_string(),
        json!({ "skinAccent": "#1e9e5a", "overlayOpacity": 0.6 }),
    ));
    for (tag, base, color) in [
        ("lightBase-darkBg", "light", "#161820"),
        ("darkBase-lightBg", "dark", "#f5f5f8"),
    ] {
        out.push((
            format!("contrast/inject/adv-{tag}"),
            json!({
                "skinAdvancedJson": json!({ "base": base, "surface": { "baseColor": color } }).to_string(),
                "overlayOpacity": 0.85,
            }),
        ));
    }
    out
}

/// 皮肤全矩阵随预设列表扩展；原验收 harness 的组合保留，名字两两不同（按名字报错，
/// 重名会让失败定位到错的那一组），补丁都是对象。值本身由 skinMatrixParity.test.ts 与 TS 引擎逐键比对。
#[test]
fn skin_matrix_cases_match_acceptance_harness() {
    let harness = skin_matrix_harness_cases();
    let contrast = skin_matrix_contrast_cases();
    assert_eq!(harness.len(), 26 * hm_core::skin::PRESET_IDS.len() + 24);
    assert_eq!(contrast.len(), 2 * hm_core::skin::PRESET_IDS.len() + 14);
    let mut seen = BTreeSet::new();
    for (name, patch) in harness.iter().chain(&contrast) {
        assert!(seen.insert(name.as_str()), "皮肤矩阵用例重名：{name}");
        assert!(patch.is_object(), "{name}：补丁不是对象");
    }
    assert!(
        contrast
            .iter()
            .all(|(name, _)| name.starts_with("contrast/")),
        "对比度补的输入一律以 contrast/ 起头（与 harness 的名字区分开）"
    );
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
    files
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

// 「手写 TS 不得再声明契约类型」（原 `hand_written_ts_does_not_redeclare_contract_types`）r7-wasm0a 起移到 TS 侧，
// r15 随 TS 渲染层删除（`types.d.ts` 已不在）。

/* ───────────── IR-G-11：往返夹具覆盖契约的每一条字段路径 ───────────── */

/// hm-core 契约往返测试的饱和样本（`cargo xtask gen-contract-fixture` 生成）。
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
/// 这里红；补法见 `cargo xtask gen-contract-fixture`。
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
        "{APPSTATE_SAMPLE} 没覆盖 {} 条契约路径（改契约样本生成器补值后重跑 cargo xtask gen-contract-fixture）：\n{}",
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
