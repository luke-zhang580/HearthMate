//! IPC 返回类型与状态流协议。
//!
//! 宿主按这些类型构造回包，`hm-ui` 按同一份类型解码。成功数据与失败信封的组合由
//! [`crate::ipc::IpcReply`] 表示；可选字段按各自 serde 属性区分缺省与显式 `null`。
//!
//! 这里只定义纯类型与无业务计算的构造辅助；派生计算由调用方完成，例如
//! `hm_core::ipc::archive_summary_from_index` 构造归档概览。

use indexmap::IndexMap;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

pub use crate::counters::CounterSide;
pub use crate::skin::draft::{SkinBuiltinPreset, SkinDraftInput, SkinDraftReply};

use crate::match_views::ArchetypeCellVM;
use crate::types::{
    CoinPlay, MatchMulliganViewVM, MatchPlayedCard, MatchSummaryBucket, MatchTimelinePlay, UiText,
    WlBarRowVM,
};

/// 本模块结构体共用的 derive 组合，与 `crate::macros::contract` 一致。
macro_rules! ipc_contract {
    ($(#[$meta:meta])* pub struct $name:ident { $($body:tt)* }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
        #[serde(rename_all = "camelCase")]
        pub struct $name { $($body)* }
    };
}

mod envelope;
pub use envelope::{IpcApplied, IpcErrorCode, IpcOpenResult, IpcReply, IpcResult, IpcSavedPath};

mod matches;
pub use matches::{
    ArchiveSummaryReply, ClearMatchesReply, MatchDetailReply, MatchPageReply, MatchPageRow,
    MatchReplayReply, MATCH_PAGE_DEFAULT_LIMIT, MATCH_PAGE_MAX_LIMIT,
};

mod deck;
pub use deck::{
    DeckConstructionCard, DeckSideboardCard, DeckStats, DeckStatsBatchQuery, DeckStatsBatchReply,
    DeckStatsReply, DecodeDeckReply, DecodedDeckCard, EncodeDeckReply, MetaDecksReply,
    SideboardRule,
};

mod cards;
pub use cards::{HeroDbfReply, SearchCardRow, SearchCardsReply};

mod archetypes;
pub use archetypes::{
    ArchetypeDiffReport, ArchetypeLibraryInfo, ArchetypeMatrix, ArchetypeMatrixDeck,
    ArchetypeMatrixRow, ArchetypeOrigin, ArchetypeRefreshApplied, ArchetypeRefreshReply,
    ArchetypeRefreshReport, ArchetypeRefreshReverted, DraftAddition, DraftAdditionCard,
    DraftSkipReason, DraftSkipped, DraftSlice, MissingLocal, StaleLocal, UnknownCoreCard,
};

mod arena;
pub use arena::{
    ArenaModeSetResult, ArenaRecordTone, ArenaRefCard, ArenaRunRow, ArenaRunSideboardRow,
};

mod data;
pub use data::{
    BackupDataReply, BackupPackageInfo, BackupUsage, BackupUsageReply, DeleteBackupsReply,
    DiagnosticsExportReply, RestoreDataAction, RestoreDataOptions, RestoreDataReply,
    RestoreEntryKind, RestorePreview, RestorePreviewEntry, RestoreSkippedLines,
};

mod shell;
pub use shell::{
    AboutInfo, AppStateSnapshot, PickHsInstallDirReply, RecheckLogConfigReply,
    RotateHttpOverlayTokenReply,
};

mod skin_replies;
pub use skin_replies::{
    SkinImportReply, SkinPickImageReply, SkinPresetListReply, SkinPresetRenameReply,
    SkinPresetSelectionReply, UserSkinPreset,
};

mod stream;
pub use stream::{
    commands, decode_stream_message, encode_stream_message, events, StateStreamSubscribed,
    StreamKind, MAIN_PROJECTION_KEYS, STATE_STREAM_ACK_HEARTBEAT_MS, STATE_STREAM_ACK_THROTTLE_MS,
    STATE_STREAM_AUDIENCE_MAIN, STATE_STREAM_FORMAT, STATE_STREAM_MAX_UNACKED,
    STATE_STREAM_MAX_UNACKED_BYTES,
};

mod ui_mode;
pub use ui_mode::{CounterModeOverride, SetUiModeReply, SetUiModeRequest, UiModeSource};

mod twitch;
pub use twitch::{TwitchAuthAction, TwitchAuthPhase, TwitchAuthReply, TwitchAuthRequest};

#[cfg(test)]
#[path = "ipc_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "ipc_r7_infra_tests.rs"]
mod r7_infra_tests;

#[cfg(test)]
#[path = "ipc_w0_typed_a_tests.rs"]
mod w0_typed_a_tests;

#[cfg(test)]
#[path = "ipc_w0_typed_b_tests.rs"]
mod w0_typed_b_tests;

#[cfg(test)]
#[path = "ipc_w0_channel_tests.rs"]
mod w0_channel_tests;

#[cfg(test)]
#[path = "ipc_r14_frame_keys_tests.rs"]
mod r14_frame_keys_tests;

#[cfg(test)]
#[path = "ipc_w2_host_status_tests.rs"]
mod w2_host_status_tests;

#[cfg(test)]
#[path = "ipc_twitch_auth_tests.rs"]
mod twitch_auth_tests;
