//! Firestone 公开统计抓取与解析（12 h 信封缓存、端点覆盖文件）。

pub mod arena_guides;
pub mod bg_trinkets;
pub mod endpoints;
pub mod leaderboard;
pub mod meta_decks;
pub mod orchestrate;
pub mod parse;
pub mod runtime;
pub mod service;
pub mod slices;

pub use service::{CloudStatsService, CompleteDeckArchetype};
pub use slices::CloudSlice;
