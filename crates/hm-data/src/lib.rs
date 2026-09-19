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
//! ## 存储包（W1-stores）的文件全景
//!
//! ```text
//! %APPDATA%\HearthMate\
//!   matches.json                    活动集快照（JSON 数组，JSON.stringify(_, null, 1)）
//!   matches.json.wal                WAL：每条前置换行，见 matches::store
//!   matches.archive.jsonl           滚动归档（append-only JSONL，批次前置换行）
//!   matches.archive.index.json      归档按月聚合索引（v1；size 即指纹）
//!   matches.clear-journal.json      clearAll 事务日志（崩溃后启动时回滚）
//!   matches.pre-clear-<ts>.json     清除前备份（用户改名即可恢复）
//!   pending-matches.json            落库失败的受控重试队列（v1）
//!   decks.json / decks.json.wal     卡组库快照 + 增量
//!   arena.json                      竞技场轮次（{ runs: [...] }；旧版裸数组也读）
//!   quality.json                    品质档案 v2（{ version: 2, global: { dbfId: premium } }）
//!   <任意上述文件>.corrupt-<ts>     损坏备份（最多保留 5 份）
//!   .<文件名>.<pid>.<hex8>.tmp      原子写临时文件（启动期清理超龄的）
//! ```
//!
//! **向后兼容是硬约束**（规格 §0.1 第 3 条）：上面每个文件的字节级格式都与 TS 版一致，
//! 老用户升级零迁移。逐项字节说明见各子模块的模块级文档。

#![deny(unsafe_code)]
#![deny(missing_debug_implementations)]

pub mod clock;

pub mod cards {
    //! 卡库 / 内置快照 / 卡牌系列 / 官方卡表 / 衍生关系 / 品质 / 卡组分析。
    //! W1-cards-cloud 填充（卡组库见 [`crate::decklib`]，品质档案见 [`crate::quality`]）。
}

pub mod art {
    //! 卡图缓存（`card-art:` 协议的磁盘侧）。W1-cards-cloud 填充。
}

pub mod cloud {
    //! Firestone 公开统计抓取与解析（12 h 信封缓存、端点覆盖文件）。W1-cards-cloud 填充。
}

pub mod meta {
    //! 本地 meta 卡牌表现（`metaStats`）。W1-cards-cloud 填充。
}

pub mod archetypes {
    //! 原型库与刷新（`data/archetypes.json`）。W1-cards-cloud 填充。
}

pub mod arena;
pub mod decklib;
pub mod fs;
pub mod matches;
pub mod net;
pub mod quality;
