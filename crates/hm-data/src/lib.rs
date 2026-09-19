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
//! # 缓存文件名与格式（**必须与 TS 逐字节兼容**）
//!
//! 老用户升级后要能**直接读**现有文件，不做任何迁移。W1-cards-cloud 负责的全部文件：
//!
//! | 路径 | 正文 | 版本闸门 | 详见 |
//! | --- | --- | --- | --- |
//! | `<cacheDir>/cards-<locale>-v6.json` | **裸** `CardData[]`（无外层信封） | 文件名带 v6；深校验不过即删文件自愈 | [`cards::snapshot`] |
//! | `<cacheDir>/cards-<locale>-v6.meta.json` | `{ v: 1, build?: number, fetchedAt: number }` | `v != 1` 直接忽略 | [`cards::db`] |
//! | `<cacheDir>/cards-<locale>-v5.json` | 旧版（缺 `attack`） | 只读兼容；v6 写盘成功后删除 | [`cards::db`] |
//! | `<cacheDir>/card-sets-v1.json` | `{ v: 1, build?, standard?: string[], arena?: string[] }`（两表写前排序） | `v != 1` 忽略 | [`cards::sets`] |
//! | `data/cards-snapshot-<locale>.json.gz` | gzip 的 `{ v, locale, build, generatedAt, cards }` | `v != 1` 忽略 | [`cards::snapshot`] |
//! | `<userData>/related-cards.json`、`data/related-cards.json` | `{ children: {dbfId: number[]}, parents: {dbfId: number} }`（键是字符串化 dbfId） | 无版本；深校验 + 条目数闸门 | [`cards::related`] |
//! | `<userData>/firestone-pack.json`、`data/firestone-pack.json` | `{ version, extractedAt, related, groups, endpoints? }` | 按 `version` 择优 | [`cards::firestone`] |
//! | `<userData>/meta-stats.json`、`data/meta-stats.json` | `{ version?, _sample?, cards: {id: MetaCardStats} }` | 无版本；逐条 sanitize | [`meta`] |
//! | `<userData>/archetypes.json`、`data/archetypes.json` | `{ version?, patch?, archetypes: [] }`（`coreCards` 兼容 v2/v3） | 无版本；逐条校验，半合法条目整条丢 | [`archetypes::db`] |
//! | `<userData>/cloud-endpoints.json` | `CloudEndpointsConfig` 的**部分**字段 | 无版本；逐字段校验，非法回退内置 | [`cloud::endpoints`] |
//! | `<cacheDir>/cloud-cache/<key>.json` | `{"fetchedAt":<number>,"data":<端点原始载荷>}` | 无版本；`fetchedAt` 固定写在最前 | [`cloud::service`] |
//! | `<userData>/cards/art/<压平的缓存键>.png` | 裸 PNG/JPEG/WebP 字节 | 无版本；魔数校验 | [`art::cache`] |
//!
//! 两个共同口径：
//!
//! 1. **整值 `f64` 写成整数**。TS 的 `JSON.stringify(4)` 出 `4`，Rust 的 `f64` 默认出
//!    `4.0`；`cost` / `attack` / `health` / `techLevel` / `runeCost.*` / `fetchedAt` /
//!    metaStats 的三个 `*N` 都过 `cards::serialize_f64_compact`，字节形态与 TS 一致。
//! 2. **缺省即不写**。TS 里 `undefined` 的可选字段在 JSON 里不出现，Rust 侧一律
//!    `Option<T>` + `skip_serializing_if`（规格 §2.1）。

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
