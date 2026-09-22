//! 对手原型库与半自动刷新。
//!
//! | TS | Rust |
//! | --- | --- |
//! | `archive/electron-ts:src/main/archetypes.ts` | [`db`] |
//! | `archive/electron-ts:src/main/archetypesRefresh.ts` | [`refresh`] |

pub mod db;
pub mod refresh;

pub use db::{ArchetypeDb, ARCHETYPE_CONFIDENCE_GATE, SINGLE_HIT_MIN_WEIGHT};

/// 去掉 `CORE_` / `VAN_` 前缀，便于核心系列与经典 id 对齐比较。
///
/// 口径与 [`crate::cards::strip_set_prefix`] 同一源（TS 的 `normalizeCardId` 就是它的别名）。
#[must_use]
pub fn normalize_card_id(card_id: &str) -> &str {
    crate::cards::strip_set_prefix(card_id)
}
