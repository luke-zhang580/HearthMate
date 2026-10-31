//! 竞技场轮次存储与相关纯逻辑（TS：`archive/electron-ts:src/main/arena{Store,Runs,Repair,Season,Live,DeckSync}.ts`
//! + `src/shared/arena.ts`）。
//!
//! | 子模块 | 管什么 |
//! | --- | --- |
//! | [`events`] | 输入事件契约（`Arena.log` / `Decks.log` 解析结果的形状） |
//! | [`store`] | [`ArenaStore`]：轮次状态机、快照合并、拒写闸门、`arena.json` 读写 |
//! | [`deck_sync`] | 开局码 / 侧车 slots → 权威牌集；选牌的张数与传说团队预览规范化 |
//! | [`runs`] | 轮次排序、对局归属（指纹优先 / 时间窗兜底）、W/L 按模式分账 |
//! | [`season`] | 赛季窗口与摘要（补丁日或回退 30 天） |
//! | [`view`] | 轮次展示服务：逐抓评分、备牌区、重抽、参考榜与类型化行 |
//! | [`service`] | 具体服务：持有状态/IO/修订号/静默窗/缓存，锁序在领域内部闭合 |
//! | [`memory_deck`] | 侧车牌表选择与去重，主牌规范化、低频帧统计 |
//! | [`live`] | 直播选秀态（进行中轮次、已入组牌、三选一取用优先级） |
//! | [`repair`] | 一次性历史修复的门禁、会话目录枚举、事件重放接线 |
//! | [`packages`] | 本机「传说 → 组卡」表（`arena-packages.json`）与对手传说组提示判定（WP-4D，F1-06 c） |
//! | [`draft_view`] | 竞技场选秀悬浮层的展示投影 `AppState.arenaDraft`（WASM 批 5 O-06：舞台评分格 / 原因胶囊 / 列表行文案） |
//!
//! # 一条贯穿全模块的口径：时间用日志钟，不用墙钟
//!
//! 轮次的 `startTs` 优先取日志事件时间（规格 P1-5）。W/L 窗口按对局的日志时间过滤，
//! 两者必须同钟——否则冷启动 catchup 快放历史日志时，轮次窗口会整体错位、
//! W/L 绑到错的轮次上。只有拿不到可靠日志时间时才回退墙钟。

pub mod deck_sync;
pub mod draft_view;
pub mod events;
pub mod live;
pub mod memory_deck;
pub mod packages;
pub mod repair;
pub mod runs;
pub mod season;
pub mod service;
pub mod store;
pub mod view;

pub use service::ArenaService;

pub use deck_sync::{
    arena_deck_with_sideboards, collapse_arena_legendary_browse_prefix, deckstring_covers_deck,
    decode_arena_deckstring, decode_arena_deckstring_full, normalize_arena_picks,
    strip_merged_sideboard_copies, ArenaDeckDecode, SideboardMergeCopiesFn,
    ARENA_DECK_SOURCE_RULES,
};
pub use events::{
    arena_draft_mode_ends_run, arena_offer_ui_drafting, arena_should_flush_contains_on_event,
    ArenaEvent, DeckBlock, DeckQueueKind, DeckTrigger, ARENA_CONTAINS_SETTLE_MS,
};
pub use packages::{
    arena_package_book_file, arena_package_hints, learn_arena_package_groups, ArenaPackageBook,
    ArenaPackageGroup, ArenaPackageIndex, ARENA_PACKAGE_BOOK_FILE,
};
pub use repair::{
    list_arena_session_dirs, replay_arena_events, replay_deck_blocks, replay_decks_log_text,
    should_repair_arena_from_logs, ArenaRepairCounts, ARENA_REPAIR_FLAG,
};
pub use runs::{
    arena_mode_from_game_type, arena_run_record_from_matches, group_arena_matches_by_run,
    is_arena_match_game_type, sort_arena_runs_chronologically, ArenaMatchRef, ArenaRunRecord,
};
pub use season::{
    arena_high_wins_threshold, arena_patch_date_ms, arena_run_format, arena_season_clock,
    arena_season_recap, arena_season_start_ts, ArenaSeasonModeRecap, ArenaSeasonRecap,
    ArenaSeasonRow, ARENA_CLASS_CONTEXTS,
};
pub use store::{
    arena_pre_clear_backup_file, merge_arena_snapshot_counts, ArenaStore, ArenaStoreOptions,
    AuthoritativeDeckOpts, PackageMembers, RarityLookup, SetRunModeResult,
    DEFAULT_PERSIST_DEBOUNCE_MS,
};
