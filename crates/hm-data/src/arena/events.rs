//! 竞技场存储的**输入**事件（TS：`archive/electron-ts:src/main/hs/arenaLog.ts` 的 `ArenaEvent`
//! 与 `archive/electron-ts:src/main/hs/decksLog.ts` 的 `DeckBlock`）。
//!
//! # 为什么在这里而不是在解析器里
//!
//! `Arena.log` / `Decks.log` 的逐行解析在 `hm_core::log::{arena,decks}`，本包只消费它
//! 发出的事件：`ArenaEvent` 直接 re-export 解析器的那一个类型，`DeckBlock` 仍按 TS 接口的
//! 字段名在这里定义。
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
//! 一次性修复（`arenaRepair`）走同一张表，只是 `Begin` 带 `resetPicks: true`。

use serde::{Deserialize, Serialize};

/// `Arena.log` 事件与三个判定函数单源在解析器侧（TD-02）：本包直接消费
/// [`hm_core::log::arena::ArenaEvent`]，不再维护一份字段相同的镜像枚举。
pub use hm_core::log::arena::{
    arena_draft_mode_ends_run, arena_offer_ui_drafting, arena_should_flush_contains_on_event,
    ArenaEvent, ARENA_CONTAINS_SETTLE_MS,
};

/// `Decks.log` 的一段卡组块（TS `DeckBlock`）。
///
/// 竞技场只关心 `trigger = "queue"` 且 `queue_kind = "arena"` 的块：
/// 它的 `deck_id` 就是 `Draft Deck ID`，`code` 是排队进对局用的开局卡组码。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeckBlock {
    /// 卡组名。
    pub name: String,
    /// `# Deck ID: <n>`。
    pub deck_id: String,
    /// 卡组码。
    pub code: String,
    /// 触发来源。
    pub trigger: DeckTrigger,
    /// 仅 `queue`：区分竞技场开局码与构筑 / 决斗排队。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub queue_kind: Option<DeckQueueKind>,
    /// 文件内序号（跨会话保留，供乱斗守卫）。
    pub seq: i64,
}

/// `DeckBlock.trigger`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DeckTrigger {
    /// 排队进对局。
    Queue,
    /// 收藏界面编辑保存。
    Edit,
    /// 登录时收到收藏列表。
    Library,
}

/// `DeckBlock.queueKind`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DeckQueueKind {
    /// 竞技场。
    Arena,
    /// 决斗。
    Duels,
    /// 构筑。
    Constructed,
}

impl From<&hm_core::log::decks::DeckBlock> for DeckBlock {
    /// 解析器的块 → 本包的块（字段逐一对应；A1-07 一次性修复读 Decks.log 用）。
    fn from(b: &hm_core::log::decks::DeckBlock) -> Self {
        use hm_core::log::decks::{DeckTrigger as T, QueueKind as Q};
        Self {
            name: b.name.clone(),
            deck_id: b.deck_id.clone(),
            code: b.code.clone(),
            trigger: match b.trigger {
                T::Queue => DeckTrigger::Queue,
                T::Edit => DeckTrigger::Edit,
                T::Library => DeckTrigger::Library,
            },
            queue_kind: b.queue_kind.map(|q| match q {
                Q::Arena => DeckQueueKind::Arena,
                Q::Duels => DeckQueueKind::Duels,
                Q::Constructed => DeckQueueKind::Constructed,
            }),
            seq: b.seq,
        }
    }
}

impl DeckBlock {
    /// 是否是「竞技场排队块」——只有这种才往轮次上记开局码（TS `feedDecksLogText` 的守卫）。
    #[must_use]
    pub fn is_arena_queue(&self) -> bool {
        self.trigger == DeckTrigger::Queue
            && self.queue_kind == Some(DeckQueueKind::Arena)
            && !self.deck_id.is_empty()
            && !self.code.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_arena_queue_blocks_carry_deck_codes() {
        let mut block = DeckBlock {
            name: "x".into(),
            deck_id: "1000".into(),
            code: "AAEB".into(),
            trigger: DeckTrigger::Queue,
            queue_kind: Some(DeckQueueKind::Arena),
            seq: 1,
        };
        assert!(block.is_arena_queue());
        block.queue_kind = Some(DeckQueueKind::Constructed);
        assert!(!block.is_arena_queue());
        block.queue_kind = Some(DeckQueueKind::Arena);
        block.trigger = DeckTrigger::Library;
        assert!(!block.is_arena_queue());
    }
}
