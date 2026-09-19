//! # hm-data
//!
//! HearthMate 的**数据层**：卡库（含内置快照与 build 探测）、云统计、战绩 / 竞技场 /
//! 卡组库 / 品质存储、原型库、meta、卡图缓存、原子写与受限 fetch。
//!
//! 依赖方向是 `hm-data → hm-core`：本 crate 为 [`hm_core::CardsDb`] 提供实现，
//! 反过来 hm-core 不认识这里的任何类型。
//!
//! 模块划分见 `docs/rust/00-架构与阶段.md` §3，均由波次 1 填充。

#![deny(unsafe_code)]
#![deny(missing_debug_implementations)]

pub mod cards {
    //! 卡库 / 内置快照 / 卡牌系列 / 官方卡表 / 衍生关系 / 品质 / 卡组分析 / 卡组库。
    //! W1-cards-cloud 与 W1-stores 填充。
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
    //! 受限 fetch：重定向白名单 / 5 跳 / 体积上限 / 超时（`src/main/fetchSafe.ts`）。W1-stores 填充。
}
