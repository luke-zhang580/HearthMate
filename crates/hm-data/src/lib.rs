//! # hm-data
//!
//! HearthMate 的**数据层**：卡库（含内置快照与 build 探测）、云统计、战绩 / 竞技场 /
//! 卡组库 / 品质存储、原型库、meta、卡图缓存、原子写与受限 fetch。
//!
//! 依赖方向是 `hm-data → hm-core`：本 crate 为 [`hm_core::CardsDb`] 提供实现，
//! 反过来 hm-core 不认识这里的任何类型。
//!
//! 模块划分见 `docs/rust/00-架构与阶段.md` §3。
//!
//! ## 存储的文件全景
//!
//! ```text
//! %APPDATA%\HearthMate\
//!   matches.json                    活动集快照（JSON 数组，JSON.stringify(_, null, 1)）
//!   matches.json.wal                WAL：每条前置换行，见 matches::store
//!   matches.archive.jsonl           滚动归档（append-only JSONL，批次前置换行）
//!   matches.archive.index.json      归档按月聚合索引（v1；size 即指纹）
//!   matches.clear-journal.json      clearAll 事务日志（崩溃后启动时回滚）
//!   matches.pre-clear-<ts>.json     旧版清除前备份（IR2-I-06 起只在无标准包时写；已有的不动）
//!   backups/hearthmate-backup-<stamp>-pre-clear/  清除前标准备份包（「撤销」恢复它，保留最近 3 份）
//!   pending-matches.json            落库失败的受控重试队列（v1）
//!   decks.json / decks.json.wal     卡组库快照 + 增量
//!   arena.json                      竞技场轮次（{ runs: [...] }；别的根形状按损坏改名留底）
//!   arena-packages.json             本机「传说 → 组卡」表（{ version: 1, groups: {...} }；WP-4D，缺文件即空表）
//!   quality.json                    品质档案 v2（{ version: 2, global: { dbfId: premium } }）
//!   store-versions.json             上面三类存储的格式版本（D-2；缺文件 = 全部 v1，见 fs::store_versions）
//!   replays/<sourceKey>.log.gz      每局 Power.log 片段（WP-4E，新文件；缺失即「无回放」，见 matches::snippet）
//!   <任意上述文件>.corrupt-<ts>     损坏备份（最多保留 5 份）
//!   .<文件名>.<pid>.<hex8>.tmp      原子写临时文件（启动期清理超龄的）
//! ```
//!
//! **向后兼容是硬约束**（规格 §0.1 第 3 条）：上面每个文件的字节级格式都与 TS 版一致，
//! 老用户升级零迁移。逐项字节说明见各子模块的模块级文档。
//!
//! # 卡库 / 云统计的 TS → Rust 总表
//!
//! | TS | Rust |
//! | --- | --- |
//! | `archive/electron-ts:src/main/cards.ts`（`CardsDb` 类） | [`cards::db`] |
//! | `archive/electron-ts:src/main/cardsSnapshot.ts` | [`cards::snapshot`] |
//! | `archive/electron-ts:src/main/cardSets.ts` | [`cards::sets`] |
//! | `archive/electron-ts:src/main/officialCards.ts` | [`cards::official`] |
//! | `archive/electron-ts:src/main/relatedData.ts` | [`cards::related`] |
//! | `archive/electron-ts:src/main/firestonePack.ts` / `firestoneExtract.ts` | [`cards::firestone`] |
//! | `archive/electron-ts:src/main/deckAnalysis.ts` | [`cards::analysis`] |
//! | `src/shared/cardArt.ts` | [`art::url`] |
//! | `archive/electron-ts:src/main/cardArtCache.ts` | [`art::cache`] |
//! | `archive/electron-ts:src/main/cloudParse.ts` | [`cloud::parse`] |
//! | `archive/electron-ts:src/main/cloudSlices.ts` | [`cloud::slices`] |
//! | `archive/electron-ts:src/main/cloudEndpoints.ts` | [`cloud::endpoints`] |
//! | `archive/electron-ts:src/main/cloudStats.ts`（`CloudStatsService`） | [`cloud::service`] |
//! | `archive/electron-ts:src/main/mainCloud.ts` 的编排 | [`cloud::orchestrate`] |
//! | `archive/electron-ts:src/main/bgLeaderboard.ts` | [`cloud::leaderboard`] |
//! | `archive/electron-ts:src/main/metaStats.ts` | [`meta`] |
//! | `archive/electron-ts:src/main/archetypes.ts` | [`archetypes::db`] |
//! | `archive/electron-ts:src/main/archetypesRefresh.ts` | [`archetypes::refresh`] |
//! | `archive/electron-ts:src/main/arenaPickScore.ts` | [`arena_pick_score`] |
//! | `archive/electron-ts:src/main/fetchSafe.ts`（受限 fetch 的注入面） | [`net::http_client`] |
//!
//! # 缓存文件名与格式（**必须与 TS 逐字节兼容**）
//!
//! 老用户升级后要能**直接读**现有文件，不做任何迁移。卡库 / 云统计涉及的全部文件：
//!
//! | 路径 | 正文 | 版本闸门 | 详见 |
//! | --- | --- | --- | --- |
//! | `<cacheDir>/cards-<locale>-v6.json` | **裸** `CardData[]`（无外层信封） | 文件名带 v6；深校验不过即删文件自愈 | [`cards::snapshot`] |
//! | `<cacheDir>/cards-<locale>-v6.meta.json` | `{ v: 1, build?: number, fetchedAt: number }` | `v != 1` 直接忽略 | [`cards::db`] |
//! | `<cacheDir>/cards-<locale>-v5.json` | 旧版（缺 `attack`） | 只读兼容；v6 写盘成功后删除 | [`cards::db`] |
//! | `<cacheDir>/card-sets-v1.json` | `{ v: 1, standardBuild?, arenaBuild?, standard?: string[], arena?: string[] }`（两表写前排序） | `v != 1` 忽略 | [`cards::sets`] |
//! | `data/cards-snapshot-<locale>.json.gz` | gzip 的 `{ v, locale, build, generatedAt, cards }` | `v != 1` 忽略 | [`cards::snapshot`] |
//! | `<userData>/cards/related-cards.json`、`data/related-cards.json` | `{ children: {dbfId: number[]}, parents: {dbfId: number} }`（键是字符串化 dbfId） | 无版本；深校验 + 条目数闸门 | [`cards::related`] |
//! | `<userData>/firestone-pack.json`、`data/firestone-pack.json` | `{ version, extractedAt, related, groups, endpoints? }` | 按 `version` 择优 | [`cards::firestone`] |
//! | `<userData>/meta-stats.json`、`data/meta-stats.json` | `{ version?, _sample?, cards: {id: MetaCardStats} }` | 无版本；逐条 sanitize | [`meta`] |
//! | `<userData>/archetypes.json`、`data/archetypes.json` | `{ version?, patch?, archetypes: [] }`（`coreCards` 兼容 v2/v3） | 无版本；逐条校验，半合法条目整条丢 | [`archetypes::db`] |
//! | `<userData>/cloud-endpoints.json` | `CloudEndpointsConfig` 的**部分**字段；另有数据源基址四键 `cardsApiBase` / `cardArtBase` / `premiumArtBase` / `cnCardsApiBase`（WP-4F，两个加载器互不认对方的键） | 无版本；逐字段校验，非法回退内置 | [`cloud::endpoints`]、[`net::sources`] |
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
pub mod arena;
pub mod arena_pick_score;
pub mod art;
pub mod cards;
pub mod clock;
pub mod cloud;
pub mod decklib;
pub mod fs;
pub mod matches;
pub mod meta;
pub mod net;
pub mod quality;
pub mod restore_checks;
pub mod state_view;
mod unknown_fields;
