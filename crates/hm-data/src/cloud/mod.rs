//! Firestone 公开统计抓取与解析（12 h 信封缓存、端点覆盖文件）。
//!
//! | TS | Rust |
//! | --- | --- |
//! | `src/main/cloudParse.ts` | [`parse`] |
//! | `src/main/cloudSlices.ts` | [`slices`] |
//! | `src/main/cloudEndpoints.ts` | [`endpoints`] |
//! | `src/main/cloudStats.ts`（`CloudStatsService`） | [`service`] |
//! | `src/main/mainCloud.ts` 的编排 | [`orchestrate`] |
//! | `src/main/bgLeaderboard.ts` | [`leaderboard`] |

pub mod endpoints;
pub mod leaderboard;
pub mod orchestrate;
pub mod parse;
pub mod service;
pub mod slices;

pub use service::CloudStatsService;
pub use slices::CloudSlice;
