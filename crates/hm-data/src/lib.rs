//! # hm-data
//!
//! HearthMate 的**数据层**：卡库（含内置快照与 build 探测）、云统计、战绩 / 竞技场 /
//! 卡组库 / 品质存储、原型库、meta、卡图缓存、原子写与受限 fetch。
//!
//! 依赖方向是 `hm-data → hm-core`：本 crate 为 [`hm_core::CardsDb`] 提供实现，
//! 反过来 hm-core 不认识这里的任何类型。
//!
//! 模块划分见 `docs/rust/00-架构与阶段.md` §3，均由波次 1 填充。
//!
//! # W1-cards-cloud 的 TS → Rust 总表
//!
//! | TS | Rust |
//! | --- | --- |
//! | `src/main/cards.ts`（`CardsDb` 类） | [`cards::db`] |
//! | `src/main/cardsSnapshot.ts` | [`cards::snapshot`] |
//! | `src/main/cardSets.ts` | [`cards::sets`] |
//! | `src/main/officialCards.ts` | [`cards::official`] |
//! | `src/main/relatedData.ts` | [`cards::related`] |
//! | `src/main/firestonePack.ts` / `firestoneExtract.ts` | [`cards::firestone`] |
//! | `src/main/deckAnalysis.ts` | [`cards::analysis`] |
//! | `src/shared/cardArt.ts` | [`art::url`] |
//! | `src/main/cardArtCache.ts` | [`art::cache`] |
//! | `src/main/cloudParse.ts` | [`cloud::parse`] |
//! | `src/main/cloudSlices.ts` | [`cloud::slices`] |
//! | `src/main/cloudEndpoints.ts` | [`cloud::endpoints`] |
//! | `src/main/cloudStats.ts`（`CloudStatsService`） | [`cloud::service`] |
//! | `src/main/mainCloud.ts` 的编排 | [`cloud::orchestrate`] |
//! | `src/main/bgLeaderboard.ts` | [`cloud::leaderboard`] |
//! | `src/main/metaStats.ts` | [`meta`] |
//! | `src/main/archetypes.ts` | [`archetypes::db`] |
//! | `src/main/archetypesRefresh.ts` | [`archetypes::refresh`] |
//! | `src/main/arenaPickScore.ts` | [`arena_pick_score`] |
//! | `src/main/fetchSafe.ts`（受限 fetch 的注入面） | [`net::http_client`] |
//!
//! # 磁盘格式兼容
//!
//! 老用户升级后必须能**直接读**现有文件，不做任何迁移。逐字节兼容的清单见
//! [`cards::db::CardsDb`]、[`cards::sets`]、[`cloud::service::CloudStatsService`]
//! 与 [`art::cache::CardArtCache`] 的文档注释。

#![deny(unsafe_code)]
#![deny(missing_debug_implementations)]

pub mod archetypes;
pub mod arena_pick_score;
pub mod art;
pub mod cards;
pub mod cloud;
pub mod meta;

pub mod matches {
    //! 战绩存储：WAL v2 检查点、归档索引、受控重试队列。W1-stores 填充。
}

pub mod arena {
    //! 竞技场轮次存储与修复、赛季窗口、开局码绑定。W1-stores 填充。
}

pub mod fs {
    //! 原子写 + fsync 档位 + `.corrupt-<ts>` 备份口径（`src/main/fsSafe.ts`）。W1-stores 填充。
}

pub mod net {
    //! 受限 fetch：重定向白名单 / 5 跳 / 体积上限 / 超时（`src/main/fetchSafe.ts`）。
    //!
    //! 本模块归 **W1-stores**；W1-cards-cloud 只先落地 [`http_client`] 这一个文件
    //! （trait + 生产 reqwest 实现），其余（`fsSafe` 对应的原子写等）由 W1-stores 填充。
    pub mod http_client;

    pub use http_client::{HttpClient, HttpError, HttpRequest, RedirectPolicy};
}
