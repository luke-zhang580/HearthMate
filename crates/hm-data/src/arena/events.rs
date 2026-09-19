//! 竞技场存储的**输入**事件（TS：`src/main/hs/arenaLog.ts` 的 `ArenaEvent`
//! 与 `src/main/hs/decksLog.ts` 的 `DeckBlock`）。
//!
//! # 为什么在这里而不是在解析器里
//!
//! `Arena.log` / `Decks.log` 的逐行解析属于 **W1-parser**（`hm_core::log::{arena,decks}`），
//! 本包只消费它发出的事件。为了让两个包能并行落地，这里按 TS 接口的**字段名**
//! 定义输入结构体；波次 2 由 `hm_core` 侧加 `From<hm_core::log::arena::ArenaEvent>`
//! 接上真实解析器，本包的 [`super::store::ArenaStore`] 一行不用改。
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

/// `OnChoicesAndContents` 没有结束行；静默窗内其它事件要先提交快照
/// （TS `ARENA_CONTAINS_SETTLE_MS`）。
pub const ARENA_CONTAINS_SETTLE_MS: i64 = 1500;

/// `Arena.log` 事件（TS `ArenaEvent`，`type` 判别联合）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ArenaEvent {
    /// `DraftManager.OnBegin`：开新一轮。
    Begin {
        /// `Draft Deck ID` 派生的稳定键（`draft:<id>`）。
        #[serde(skip_serializing_if = "Option::is_none")]
        run_key: Option<String>,
        /// 行内时间锚出的绝对时刻。
        #[serde(skip_serializing_if = "Option::is_none")]
        ts: Option<i64>,
    },
    /// `DraftManager.OnRedraftBegin`：地下竞技场败后重抽。
    RedraftBegin {
        /// 行内时间。
        #[serde(skip_serializing_if = "Option::is_none")]
        ts: Option<i64>,
    },
    /// 选英雄；`snapshot = true` 表示来自 `OnChoicesAndContents` 头行。
    Hero {
        /// 英雄卡 id。
        hero_card_id: String,
        /// 是否来自快照头行。
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        snapshot: bool,
        /// 行内时间。
        #[serde(skip_serializing_if = "Option::is_none")]
        ts: Option<i64>,
    },
    /// `Client chooses: 名字 (CARD_ID)`。
    Pick {
        /// 卡 id。
        card_id: String,
        /// 卡名（本地化文本，可能为空）。
        name: String,
        /// 行内时间。
        #[serde(skip_serializing_if = "Option::is_none")]
        ts: Option<i64>,
    },
    /// 牌集快照开始（`OnChoicesAndContents` 头行）。
    ContainsBegin {
        /// 本快照的稳定键。
        #[serde(skip_serializing_if = "Option::is_none")]
        run_key: Option<String>,
        /// 解析器认定属于同一轮的另一个稳定键（`OnBegin` 时见过的那个）。
        #[serde(skip_serializing_if = "Option::is_none")]
        related_run_key: Option<String>,
        /// 行内时间。
        #[serde(skip_serializing_if = "Option::is_none")]
        ts: Option<i64>,
    },
    /// `Draft deck contains card <id>`。
    Contains {
        /// 卡 id。
        card_id: String,
        /// 行内时间。
        #[serde(skip_serializing_if = "Option::is_none")]
        ts: Option<i64>,
    },
    /// `SetDraftMode - <MODE>`。
    Mode {
        /// 模式名（`DRAFTING` / `ACTIVE_DRAFT_DECK` / `IN_REWARDS` / `NO_ACTIVE_DRAFT` …）。
        mode: String,
        /// 行内时间。
        #[serde(skip_serializing_if = "Option::is_none")]
        ts: Option<i64>,
    },
}

/// `SetDraftMode` 的 `IN_REWARDS` / `NO_ACTIVE_DRAFT` 表示本轮结束
/// （TS `arenaDraftModeEndsRun`）。
#[must_use]
pub fn arena_draft_mode_ends_run(mode: &str) -> bool {
    mode == "IN_REWARDS" || mode == "NO_ACTIVE_DRAFT"
}

/// 三选一评分 UI：仅 `DRAFTING` 显示（TS `arenaOfferUiDrafting`）。
///
/// `ACTIVE_DRAFT_DECK`（做好准备）/ `IN_REWARDS` / `NO_ACTIVE_DRAFT` 一律隐藏；
/// mode 未知时**不禁**（等 Arena.log 或侧车候选）。
#[must_use]
pub fn arena_offer_ui_drafting(mode: Option<&str>) -> bool {
    match mode {
        None | Some("") => true,
        Some(m) => m == "DRAFTING",
    }
}

/// 快照静默窗内是否该先提交当前批次（TS `arenaShouldFlushContainsOnEvent`）。
#[must_use]
pub fn arena_should_flush_contains_on_event(event: &ArenaEvent, timer_active: bool) -> bool {
    if !timer_active {
        return false;
    }
    match event {
        ArenaEvent::Contains { .. }
        | ArenaEvent::ContainsBegin { .. }
        | ArenaEvent::Mode { .. } => false,
        ArenaEvent::Hero { snapshot, .. } => !snapshot,
        _ => true,
    }
}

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
    fn mode_end_signals() {
        assert!(arena_draft_mode_ends_run("IN_REWARDS"));
        assert!(arena_draft_mode_ends_run("NO_ACTIVE_DRAFT"));
        assert!(!arena_draft_mode_ends_run("DRAFTING"));
        assert!(!arena_draft_mode_ends_run("ACTIVE_DRAFT_DECK"));
    }

    #[test]
    fn offer_ui_only_while_drafting_but_unknown_is_permissive() {
        assert!(arena_offer_ui_drafting(None));
        assert!(arena_offer_ui_drafting(Some("")));
        assert!(arena_offer_ui_drafting(Some("DRAFTING")));
        assert!(!arena_offer_ui_drafting(Some("ACTIVE_DRAFT_DECK")));
        assert!(!arena_offer_ui_drafting(Some("IN_REWARDS")));
    }

    #[test]
    fn snapshot_hero_does_not_flush_the_batch() {
        let snapshot_hero = ArenaEvent::Hero {
            hero_card_id: "HERO_01".into(),
            snapshot: true,
            ts: None,
        };
        let live_hero = ArenaEvent::Hero {
            hero_card_id: "HERO_01".into(),
            snapshot: false,
            ts: None,
        };
        assert!(!arena_should_flush_contains_on_event(&snapshot_hero, true));
        assert!(arena_should_flush_contains_on_event(&live_hero, true));
        assert!(
            !arena_should_flush_contains_on_event(&live_hero, false),
            "没有在跑的批次就无所谓提交"
        );
    }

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
