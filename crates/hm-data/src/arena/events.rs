//! 竞技场存储的**输入**事件（TS：`archive/electron-ts:src/main/hs/arenaLog.ts` 的 `ArenaEvent`）。
//!
//! # 为什么在这里而不是在解析器里
//!
//! `Arena.log` 的逐行解析在 `hm_core::log::arena`，本包只消费它发出的事件：`ArenaEvent` 直接
//! re-export 解析器的那一个类型。
//!
//! # 事件 → store 方法的接线（TS `mainBoot/bootArena.ts`，金标 `feedArenaLog` 同一份）
//!
//! | 事件 | 调用 |
//! | --- | --- |
//! | `Begin` | `begin_run(run_key, ts, resetPicks?)` |
//! | `RedraftBegin` | `begin_redraft(ts)` |
//! | `Hero` | `set_hero(hero_card_id, snapshot, ts)` |
//! | `Pick` | `add_pick(card_id, name, ts)` |
//! | `ContainsBegin` | `begin_contains(run_key, related_run_key, ts)` |
//! | `Contains` | `add_contains(card_id)` |
//! | `Mode` | `set_draft_mode(mode)`；`arena_draft_mode_ends_run` 为真时再 `mark_done(mode)` |
//!
//! 冷启动追赶（从头重放本会话日志）走同一张表，只是 `Begin` 带 `resetPicks: true`。

/// `Arena.log` 事件与三个判定函数单源在解析器侧（TD-02）：本包直接消费
/// [`hm_core::log::arena::ArenaEvent`]，不再维护一份字段相同的镜像枚举。
pub use hm_core::log::arena::{
    arena_draft_mode_ends_run, arena_offer_ui_drafting, arena_should_flush_contains_on_event,
    ArenaEvent, ARENA_CONTAINS_SETTLE_MS,
};
