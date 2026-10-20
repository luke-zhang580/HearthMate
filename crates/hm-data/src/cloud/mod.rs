//! Firestone 公开统计抓取与解析（12 h 信封缓存、端点覆盖文件）。
//!
//! | TS | Rust |
//! | --- | --- |
//! | `archive/electron-ts:src/main/cloudParse.ts` | [`parse`] |
//! | `archive/electron-ts:src/main/cloudSlices.ts` | [`slices`] |
//! | `archive/electron-ts:src/main/cloudEndpoints.ts` | [`endpoints`] |
//! | `archive/electron-ts:src/main/cloudStats.ts`（`CloudStatsService`） | [`service`] |
//! | `archive/electron-ts:src/main/mainCloud.ts` 的编排 | [`orchestrate`] |
//! | `archive/electron-ts:src/main/bgLeaderboard.ts` | [`leaderboard`] |
//! | （Rust 新增，WP-4C）战棋饰品统计 | [`bg_trinkets`] |
//! | —（WP-4E 新增，环境卡组榜） | [`meta_decks`] |

pub mod bg_trinkets;
pub mod endpoints;
pub mod leaderboard;
pub mod meta_decks;
pub mod orchestrate;
pub mod parse;
pub mod runtime;
pub mod service;
pub mod slices;

pub use service::CloudStatsService;
pub use slices::CloudSlice;
