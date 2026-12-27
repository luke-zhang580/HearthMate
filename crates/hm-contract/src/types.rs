//! 渲染契约的顶层聚合与兼容入口：AppState、AppSettings、战绩 / 竞技场 / 卡组库记录、卡面详情。
//!
//! 共用展示原语及战棋、留牌、计数器、皮肤、战绩展示类型由各领域模块定义；本模块重导出旧路径。
//! 领域模块直接依赖所属类型，不反向依赖应用状态聚合；每种契约仍只有一份定义。
//!
//! 宿主与 WASM 渲染层直接共享这些 Rust 类型。更改线上形状时同步契约饱和夹具与消费者。
//! 本模块保留契约聚合路径；调用方也可直接从各领域定义模块引入类型。
//!
//! # 序列化约束
//!
//! - 仅内部使用的字段标 `#[serde(skip)]`；可空且键恒存在的字段不带 `skip_serializing_if`。
//! - 可缺省字段用 `Option<T>` 配合 `skip_serializing_if = "Option::is_none"`；缺省与显式 `null` 分开约定。
//! - 对象字段采用 camelCase，枚举的线上字面量由 serde rename 指定。
//! - 依赖键序的映射使用 [`indexmap::IndexMap`]；共享字段直接平铺，便于字段表和契约路径检查。
//!
//! # 数字类型选择
//!
//! - **`i64`**：离散计数、标识、序号、修订号与 epoch 毫秒时间戳；有符号类型也能表示负差值。
//! - **`f64`**：比率、百分比、均值、几何量、透明度与比例坐标，保留小数。
//!
//! 金标比较将数值 `1` 与 `1.0` 视为相等，见 `hm_golden::json_eq_canonical`。

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};

// 兼容既有调用路径；内部模块直接引用领域类型，避免依赖顶层聚合。
pub use crate::bg::{
    BgBoardCardVM, BgBoardSnapVM, BgCardRefVM, BgDuoBoardVM, BgDuoBoardsVM, BgHeroPickVM, BgHeroVM,
    BgHpCurvePointVM, BgOfferCandidateVM, BgOfferKind, BgOfferVM, BgOppMmrVM, BgPoolMinionVM,
    BgPoolTierVM, BgPoolVM, BgTierUpVM, MatchBgCombat, MatchBgCombatMinion, MatchBgOfferPick,
    SessionBgBucket,
};
pub use crate::counters::{
    default_counter_modes, CounterModes, CounterSideModes, CounterVis, SpecialCounterId,
    SPECIAL_COUNTER_IDS,
};
pub use crate::match_views::{WlBarRowVM, WrTone};
pub use crate::mulligan::{
    MatchMulligan, MatchMulliganCard, MatchMulliganViewVM, MulliganAdvice, MulliganCardStat,
    MulliganDecisionVM, MulliganGroupStat, MulliganSummary,
};
pub use crate::presentation::{StatusTone, UiText, UiTextFormat};
pub use crate::skin::{SkinBase, SkinBgFit, SkinBgMode, SkinClassScheme, SkinSemanticScheme};

use crate::macros::{contract, contract_custom_default};
use crate::skin::SkinSettings;

use crate::match_views::{MatchBarRowsVM, MatchBgStatsVM, PlaceTone};

/// 由同一张变体表生成 [`TrackedMechanic`]、[`TRACKED_MECHANICS`]（展示序即变体序）与 `as_str`，新增变体只改调用处一处。
macro_rules! tracked_mechanics {
    (
        $(#[$meta:meta])*
        pub enum $name:ident {
            $(#[serde(rename = $wire:tt)] $variant:ident,)+
        }
    ) => {
        $(#[$meta])*
        pub enum $name {
            $(#[serde(rename = $wire)] $variant,)+
        }

        /// 标记展示的稳定顺序；完整列表进入契约，紧凑布局由渲染层处理。
        pub const TRACKED_MECHANICS: [$name; [$($wire),+].len()] = [$($name::$variant),+];

        impl $name {
            /// 与卡库一致的机制名称（= serde 名）。
            #[must_use]
            pub const fn as_str(self) -> &'static str {
                match self {
                    $($name::$variant => $wire,)+
                }
            }
        }
    };
}

mod deck;
pub use deck::{
    CardVM, CreatedCardVM, DeckAnalysis, DeckAnalysisRarity, DeckAnalysisSideboard,
    DeckAnalysisTypes, DeckRecord, DeckRunes, DeckSource, DeckVM, OwnHandCardVM, SavedDeck,
    SideboardGroupVM,
};

mod opp;
pub use opp::{
    ArenaLegendaryBucketCardVM, ArenaLegendaryBucketVM, CardBuffVM, DeckKnownCardVM,
    DeckKnownSource, DeckPosition, DeckPositionNamed, IcebeltDrawHint, OppArchetypeVM, OppCardVM,
    OppGuessCardVM, OppHandCardVM, OppHandCostKind, OppHandOrigin, OppHistoryVM, OppSummonedVM,
    OppVM, PossibleCardVM,
};

mod board;
pub use board::{
    BoardMinionVM, BoardVM, CardLiteVM, EffectKind, EffectVM, EffectsVM, GraveCardVM, GraveKind,
    GravePoolBadgeVM, GravePoolCardVM, GravePoolsVM, GraveVM, SecretCardVM, SecretVM,
    SpecialZoneCardVM, SpecialZoneVM,
};

mod card_detail;
pub use card_detail::{
    AffectKind, AssembleComponentVM, AssembleOptionRateVM, AssemblePoolVM, CardDetailGroupVM,
    CardDetailStats, CardDetailVM, CardDynamicPartVM, CardQueryContext, DynamicRelatedBranchVM,
    DynamicRelatedKind, DynamicRelatedVM, HighlightTargetVM, HighlightTargetZone, HighlightVM,
    OracleKind, PoolSource, ORACLE_KINDS,
};

mod counters_vm;
pub use counters_vm::{CountersVM, SpellSchoolCountVM};

mod game;
pub use game::{
    BgVM, CoinPlay, DiscoverCardVM, DiscoverGiftVM, DiscoverVM, GameVM, SessionRecapVM,
    StreakResult, StreakVM, UnsupportedMode,
};

mod host;
pub use host::{
    ArenaDeckFrameStat, ArenaSeasonModeVM, ArenaSeasonVM, CardsDbFirestone, CardsDbRelatedError,
    CardsDbSource, CardsDbStatus, CardsDbVM, CatchupPhase, CatchupVM, DipRect, ErrKind,
    HostErrorVM, HotkeyFailureReason, HotkeyRegisterFailure, HsVM, HsWindowMode, HsWindowVM,
    HttpOverlayErrorKind, HttpOverlayErrorVM, IngestIssue, IngestIssueKind, LoopHealthEntryVM,
    LoopHealthVM, LostMatchesVM, MemReaderVM, NetHealthVM, PendingMatchWritesVM, RankDetail,
    RankLabelVM, RankMedal, RankTier, RestoreNoticeKind, RestoreNoticeVM, SecretIssueKind,
    StoreIssue, StoreIssueKind, StoreKind,
};

mod settings;
pub use settings::{
    AppSettings, ArenaTimeSlice, AssemblePoolSort, BgMmrSlice, BgTimeSlice, ConstructedRankSlice,
    ConstructedTimeSlice, ExtraWinBounds, Lang, MulliganCoinFilter, MulliganDataSource,
    MulliganLingerMode, MulliganOppFilter, OppArenaLegendaryBucketsMode, OverlayAnchor,
    OverlayAnchorEdge, OverlayCountersLayout, OverlayPixelPos, OverlayRatioPos, OverlaySize,
    ProxyMode, UiMode, CURRENT_SETTINGS_VERSION, TURN_CHIME_VOLUME_MAX, TURN_CHIME_VOLUME_MIN,
};

mod matches;
pub use matches::{
    BgPlaceHeadlineVM, MatchBgOnlyMetricsVM, MatchBgRatingSeriesVM, MatchMonthBarVM,
    MatchMonthTrendVM, MatchOppArchetype, MatchPlayedCard, MatchRankPointVM, MatchRankSeriesVM,
    MatchRatingCurveVM, MatchRatingPointVM, MatchRatingStatsVM, MatchRecord, MatchShareBgHeroVM,
    MatchShareCardVM, MatchSide, MatchSummary, MatchSummaryBg, MatchSummaryBgHero,
    MatchSummaryBucket, MatchSummaryFacets, MatchSummaryScope, MatchTimelinePlay, TrendTickVM,
};

mod arena;
pub use arena::{
    is_arena_hero_power_id, ArenaChoiceKind, ArenaDeckEntry, ArenaMode, ArenaOfferCard,
    ArenaOfferSource, ArenaOfferVM, ArenaPackageHintVM, ArenaPick, ArenaPowerSample,
    ArenaRedraftCardVM, ArenaRedraftVM, ArenaRun, ArenaRunTally, ArenaSideboardEntry,
    ArenaStatContext, ArenaStatsMode, ArenaWrKind, ARENA_RUN_MAX_DECK_CODES, MAX_ARENA_RUNS,
};

mod mechanics;
pub use mechanics::{TrackedMechanic, TRACKED_MECHANICS};

mod app_state;
pub use app_state::{
    AppState, CloudArchetypeStat, CloudArenaClassRow, CloudArenaClassesVM, CloudConstructedVM,
    CloudSource, CloudVM, MetaStatEntry, MetaStatSource, MetaStatSourceEntry, STATE_SHARD_KEYS,
};

mod status;
pub use status::{
    OnboardStepVM, OnboardToggleVM, OnboardingVM, StatusActionKind, StatusActionVM, StatusGroup,
    StatusGroupHealthVM, StatusHealthKind, StatusHealthRowVM, StatusHealthVM, StatusHeroVM,
    StatusPageGroupVM, StatusPageRowVM, StatusPageVM, StatusPillVM, StatusPreviewVM, StatusRowKind,
    StatusSessionMetricVM, StatusSessionVM, StatusToastVM, StatusVM,
};

mod replay;
pub use replay::{
    MatchReplayVM, MetaDeckVM, MetaDecksVM, ReplayBgVM, ReplayCardVM, ReplaySideVM, ReplayTurnVM,
};

#[cfg(test)]
#[path = "types_tests.rs"]
mod tests;
