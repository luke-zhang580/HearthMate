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

pub mod endpoints;
pub mod leaderboard;
pub mod orchestrate;
pub mod parse;
pub mod service;
pub mod slices;

pub use service::CloudStatsService;
pub use slices::CloudSlice;
