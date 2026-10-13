//! 一次性历史修复：用磁盘上的 `Arena.log` / `Decks.log` 重放修好 `arena.json`
//! （TS：`archive/electron-ts:src/main/arenaRepair.ts`）。
//!
//! # 它修的是什么
//!
//! - 多次 catchup 把同一次选择叠成多份 picks；
//! - 礼包阶段 `Client chooses` 把传说记多份；
//! - v2（规格 D3）：历史轮次没有开局卡组码，对局只能按时间窗归属。
//!
//! 这是**一次性**修复，与实时路径「权威牌集改走内存 `m_slots`、不再整份 Arena.log 重放」
//! 不冲突：启动时若尚无当前版本标记才跑一遍，之后仍由侧车维护进行中牌集。
//! 标记名是 [`ARENA_REPAIR_FLAG`]；v1 → v2 换了名字，让已修过 v1 的用户再跑一次；
//! v2 → v3（A1-07）：Rust 版的 v2 只重放了 Arena.log、没读 Decks.log，也没做跨日锚定，
//! 已经跑过 v2 的用户补跑一次（修复本身幂等）。
//!
//! # 重放的两条纪律
//!
//! 1. `Begin` 事件带 `reset_picks = true`——不清就等于把上次修复的结果又叠一遍；
//! 2. 每份文件结束时 [`super::store::ArenaStore::end_replay_session`]——
//!    mode 队列 / 结束边沿 / 传说预览 / 快照暂存都只在单个会话内有意义，
//!    不重置会让上一会话未消费的快照队列吞掉本会话的结束信号。
//!
//! 顺序也不是随意的：**先 Arena.log 再 Decks.log**。轮次由前者建起来，
//! 开局码才落得到对应轮；反过来只会全部挂起。
//!
//! # 本模块的边界
//!
//! 逐行解析在 `hm_core::log::arena`。这里提供「会话目录枚举 + 门禁 + 事件重放接线」，
//! 由调用方（hm-app / 金标测试）把行喂给解析器、再把事件交给 [`replay_arena_events`]。

use std::path::{Path, PathBuf};

use super::events::{arena_draft_mode_ends_run, ArenaEvent, DeckBlock};
use super::store::ArenaStore;

/// userData 下的一次性修复标记（TS `ARENA_REPAIR_FLAG`）。
///
/// v2（规格 D3）新增 Decks.log 开局码重绑，因此换了标记名；v3（A1-07）是 Rust 版把 v2 真正补齐
/// （Decks.log 重绑 + Arena.log 跨日锚定）后再换一次，让跑过缺口版 v2 的用户补跑。
pub const ARENA_REPAIR_FLAG: &str = "arena-repaired-v3";

/// 默认扫描的会话目录数上限（TS `opts.sessionLimit ?? 40`）。
pub const DEFAULT_SESSION_LIMIT: usize = 40;

/// 启动门禁（TS `shouldRepairArenaFromLogs`）：标记已在则跳过；
/// Logs 根拿不到则跳过**且不写标记**（hm-app 在本次运行内隔一会再取，缺陷 #2）。
/// 根在但没有可修的会话不算「拿不到」：照样写标记（`files=0`）。
#[must_use]
pub fn should_repair_arena_from_logs(flag_exists: bool, logs_root: Option<&Path>) -> bool {
    !flag_exists && logs_root.is_some()
}

/// 一次性修复的结构化结果（TS `ArenaRepairCounts`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ArenaRepairCounts {
    /// 尝试过的会话目录数。
    pub scanned: usize,
    /// 缺文件 / 空日志（与「本来没有」同类，非异常）。
    pub skipped: usize,
    /// 读目录或读文件抛错。
    pub failed: usize,
    /// 成功读入并喂进 store 的文件数。
    pub ok: usize,
}

/// 最近若干会话目录，按目录名时间序（旧→新）（TS `listArenaSessionDirs`）。
///
/// 只认 `Hearthstone_` 前缀；读目录失败时 `failed = true` 且返回空表。
#[must_use]
pub fn list_arena_session_dirs(logs_root: &Path, limit: usize) -> (Vec<PathBuf>, bool) {
    if logs_root.as_os_str().is_empty() || !logs_root.exists() {
        return (Vec::new(), false);
    }
    let Ok(entries) = std::fs::read_dir(logs_root) else {
        return (Vec::new(), true);
    };
    let mut names: Vec<String> = entries
        .flatten()
        .filter_map(|e| e.file_name().to_str().map(str::to_string))
        .filter(|n| n.starts_with("Hearthstone_"))
        .collect();
    names.sort();
    if names.len() > limit {
        names.drain(..names.len() - limit);
    }
    (
        names.into_iter().map(|n| logs_root.join(n)).collect(),
        false,
    )
}

/// 事件 → store 的接线（TS `feedArenaLogText` / 金标 `feedArenaLog` 的同一份）。
///
/// `reset_picks` 只在一次性修复（catchup 整文件重放）时为真；
/// 实时接线（`mainBoot/bootArena.ts`）传 `false`。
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
            } else if mode == hm_core::log::arena::ARENA_REDRAFTING_MODE
                && store.current().is_none_or(|r| r.redrafting != Some(true))
            {
                // 重抽开始的冗余信号（B3-12）：客户端没打 `OnRedraftBegin` 时照样进重抽，
                // 随后的快照才会整表替换；已在重抽中就不重复置位
                store.begin_redraft(*ts);
            }
        }
    }
}

/// 重放一份 `Arena.log` 的全部事件（TS `feedArenaLogText`）。
///
/// 进出各一次 `begin_replay_session` / `end_replay_session`——后者不调用，
/// 相邻会话的信号会串连。
pub fn replay_arena_events(store: &mut ArenaStore, events: &[ArenaEvent], reset_picks: bool) {
    store.begin_replay_session();
    for event in events {
        apply_arena_event(store, event, reset_picks);
    }
    store.end_replay_session();
}

/// 解析一份 `Decks.log` 全文，把竞技场排队块的开局码记到对应轮次（TS `feedDecksLogText`，
/// 规格 D3 / A1-07）。解析器是生产的 [`hm_core::log::decks::DecksLogParser`]；返回写进去了几条。
pub fn replay_decks_log_text(store: &mut ArenaStore, text: &str) -> usize {
    let mut parser = hm_core::log::decks::DecksLogParser::new();
    parser.reset();
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let blocks: Vec<DeckBlock> = text
        .split('\n')
        .map(|l| l.strip_suffix('\r').unwrap_or(l))
        .filter_map(|line| parser.handle_line(line))
        .map(|b| DeckBlock::from(&b))
        .collect();
    replay_deck_blocks(store, &blocks)
}

/// 把一份 `Decks.log` 的竞技场排队块记到对应轮次（TS `feedDecksLogText`，规格 D3）。
///
/// **只存码不解牌**，因此卡库未就绪时也安全。返回写进去了几条。
pub fn replay_deck_blocks(store: &mut ArenaStore, blocks: &[DeckBlock]) -> usize {
    let mut written = 0usize;
    for block in blocks {
        if !block.is_arena_queue() {
            continue;
        }
        if store.note_queued_arena_deck_code(&block.deck_id, &block.code) {
            written += 1;
        }
    }
    written
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::arena::events::{DeckQueueKind, DeckTrigger};
    use crate::arena::store::ArenaStoreOptions;
    use crate::clock::Clock;

    fn opts() -> ArenaStoreOptions {
        ArenaStoreOptions {
            persist_debounce_ms: 0,
            clock: Clock::Fixed(1_789_819_200_000),
            rarity_of: None,
        }
    }

    #[test]
    fn gate_needs_both_a_missing_flag_and_a_logs_root() {
        let root = Path::new("/logs");
        assert!(should_repair_arena_from_logs(false, Some(root)));
        assert!(!should_repair_arena_from_logs(true, Some(root)));
        assert!(!should_repair_arena_from_logs(false, None));
    }

    #[test]
    fn session_dirs_are_sorted_and_tail_limited() {
        let dir = tempfile::tempdir().expect("临时目录");
        for name in [
            "Hearthstone_2026_09_01_10_00_00",
            "Hearthstone_2026_09_03_10_00_00",
            "Hearthstone_2026_09_02_10_00_00",
            "NotAHearthstoneDir",
        ] {
            std::fs::create_dir(dir.path().join(name)).expect("建目录");
        }
        let (dirs, failed) = list_arena_session_dirs(dir.path(), 2);
        assert!(!failed);
        assert_eq!(dirs.len(), 2, "只留最近 N 个");
        assert!(dirs[0].ends_with("Hearthstone_2026_09_02_10_00_00"));
        assert!(dirs[1].ends_with("Hearthstone_2026_09_03_10_00_00"));
        // 不存在的根：不算失败（与「本来没有」同类）
        let (dirs, failed) = list_arena_session_dirs(&dir.path().join("nope"), 40);
        assert!(dirs.is_empty());
        assert!(!failed);
    }

    #[test]
    fn replay_resets_picks_so_repeats_do_not_stack() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("arena.json");
        let events = vec![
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
        let mut store = ArenaStore::open(&file, opts());
        replay_arena_events(&mut store, &events, true);
        replay_arena_events(&mut store, &events, true);
        let run = store.current().expect("有轮次");
        assert_eq!(store.list().len(), 1, "同键复用同一轮");
        assert_eq!(run.picks.len(), 1, "重放两遍不得把选择叠成两份");
    }

    #[test]
    fn deck_blocks_only_feed_arena_queue_codes() {
        let dir = tempfile::tempdir().expect("临时目录");
        let mut store = ArenaStore::open(&dir.path().join("arena.json"), opts());
        store.begin_run(Some("draft:1"), Some(100), false);
        let blocks = vec![
            DeckBlock {
                name: "arena".into(),
                deck_id: "1".into(),
                code: "AAEB".into(),
                trigger: DeckTrigger::Queue,
                queue_kind: Some(DeckQueueKind::Arena),
                seq: 1,
            },
            DeckBlock {
                name: "ladder".into(),
                deck_id: "2".into(),
                code: "AAEC".into(),
                trigger: DeckTrigger::Queue,
                queue_kind: Some(DeckQueueKind::Constructed),
                seq: 2,
            },
        ];
        assert_eq!(replay_deck_blocks(&mut store, &blocks), 1);
        assert_eq!(
            store.current().and_then(|r| r.deck_codes.clone()),
            Some(vec!["AAEB".to_string()])
        );
    }
}
