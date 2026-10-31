//! 对手原型库与半自动刷新。
//!
//! | TS | Rust |
//! | --- | --- |
//! | `archive/electron-ts:src/main/archetypes.ts` | [`db`] |
//! | `archive/electron-ts:src/main/archetypesRefresh.ts` | [`refresh`] |
//!
//! WP-4A（F1-03 / F1-09，PR-01 / 02 / 05）新增、TS 版没有的四块：
//!
//! | 模块 | 内容 |
//! | --- | --- |
//! | [`classify`] | 结算写入战绩与历史离线回填共用的判定纯函数（证据不足 = 未知，并列不入库） |
//! | [`predict`] | 对手剩余牌逐张推测（核心牌先验 + 本机历史出现频率，界面标「推测」） |
//! | [`matrix`] | 「对手原型 × 我的卡组」对阵矩阵 |
//! | [`draft`] | 应用内刷新：云端草稿 → 合并候选库 + 差异报告（确认后才落盘）、来源排序 |

pub mod classify;
pub mod db;
pub mod draft;
pub mod matrix;
pub mod predict;
pub mod refresh;

pub use db::{ArchetypeDb, ARCHETYPE_CONFIDENCE_GATE, SINGLE_HIT_MIN_WEIGHT};

/// 去掉 `CORE_` / `VAN_` 前缀，便于核心系列与经典 id 对齐比较。
///
/// 口径与 [`crate::cards::strip_set_prefix`] 同一源（TS 的 `normalizeCardId` 就是它的别名）。
#[must_use]
pub fn normalize_card_id(card_id: &str) -> &str {
    crate::cards::strip_set_prefix(card_id)
}
