//! 日志事件 → [`ArenaStore`] 的接线：实时路径与冷启动追赶共用 [`apply_arena_event`]。
//!
//! 逐行解析在 `hm_core::log::arena`；这里只把解析器发出的 [`ArenaEvent`] 交给存储的对应方法
//! （对照表见 [`super::events`] 模块头）。

use super::events::{arena_draft_mode_ends_run, ArenaEvent};
use super::store::ArenaStore;

/// 事件 → store 的接线。
///
/// `reset_picks` 在冷启动追赶（从头重放本会话日志）时为真：`Begin` 先清掉本轮已记的选牌，
/// 重启多少次都不会把同一次选择叠成多份；实时事件传 `false`。
pub fn apply_arena_event(store: &mut ArenaStore, event: &ArenaEvent, reset_picks: bool) {
    match event {
        ArenaEvent::Begin { run_key, ts } => {
            store.begin_run(run_key.as_deref(), *ts, reset_picks);
        }
        ArenaEvent::RedraftBegin { ts } => store.begin_redraft(*ts),
        ArenaEvent::Hero {
            hero_card_id,
            snapshot,
            ts,
        } => store.set_hero(hero_card_id, *snapshot == Some(true), *ts),
        ArenaEvent::Pick { card_id, name, ts } => store.add_pick(card_id, name, *ts),
        ArenaEvent::ContainsBegin {
            run_key,
            related_run_key,
            ts,
        } => store.begin_contains(run_key.as_deref(), related_run_key.as_deref(), *ts),
        ArenaEvent::Contains { card_id, .. } => store.add_contains(card_id),
        ArenaEvent::Mode { mode, ts } => {
            store.set_draft_mode(Some(mode));
            if arena_draft_mode_ends_run(mode) {
                store.mark_done(Some(mode));
            } else if mode == "ACTIVE_DRAFT_DECK" {
                store.mark_ready();
            } else if mode == hm_core::log::arena::ARENA_REDRAFTING_MODE
                && store.current().is_none_or(|r| r.redrafting != Some(true))
            {
                // 重抽开始的冗余信号：客户端没打 `OnRedraftBegin` 时照样进重抽，
                // 随后的快照才会整表替换；已在重抽中就不重复置位
                store.begin_redraft(*ts);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::arena::store::ArenaStoreOptions;
    use crate::clock::Clock;

    fn opts() -> ArenaStoreOptions {
        ArenaStoreOptions {
            persist_debounce_ms: 0,
            clock: Clock::Fixed(1_789_819_200_000),
            rarity_of: None,
        }
    }

    /// 冷启动追赶每次启动都从头重放本会话日志：`Begin` 带 `reset_picks` 清掉本轮旧选牌，
    /// 重启后再喂一遍同样的事件不叠成两份（进程内的选牌去重表随重启清空，靠不上它）。
    #[test]
    fn catchup_begin_resets_picks_across_restarts() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("arena.json");
        let events = [
            ArenaEvent::Begin {
                run_key: Some("draft:1".into()),
                ts: Some(100),
            },
            ArenaEvent::Pick {
                card_id: "A".into(),
                name: "火球术".into(),
                ts: Some(110),
            },
        ];
        for _ in 0..2 {
            let mut store = ArenaStore::open(&file, opts());
            for event in &events {
                apply_arena_event(&mut store, event, true);
            }
        }
        let store = ArenaStore::open(&file, opts());
        assert_eq!(store.list().len(), 1, "同键复用同一轮");
        assert_eq!(
            store.list()[0].picks.len(),
            1,
            "重启后再追赶一遍不得把选择叠成两份"
        );
    }
}
