//! 竞技场内存牌表的选择、去重、规范化与低频帧统计。
//!
//! 输入只含数据层需要的牌表与模式旗标；服务持同一状态锁调用 `apply`，
//! 将轮次写入和去重记账作为一次操作完成。

use super::{deckstring_covers_deck, ArenaStore};
use hm_contract::types::ArenaDeckEntry;
use indexmap::IndexMap;

/// 侧车帧中与权威牌表相关的输入。
#[derive(Debug, Clone, Default)]
pub struct ArenaMemoryDraft {
    pub underground_active: Option<bool>,
    pub decks: Option<ArenaMemoryDecks>,
}

/// 普通选秀、地下选秀与地下重抽各自读到的牌表。
#[derive(Debug, Clone, Default)]
pub struct ArenaMemoryDecks {
    pub draft: Option<ArenaMemoryDeck>,
    pub underground_draft: Option<ArenaMemoryDeck>,
    pub underground_redraft: Option<ArenaMemoryDeck>,
}

#[derive(Debug, Clone, Default)]
pub struct ArenaMemoryDeck {
    pub cards: Vec<ArenaDeckEntry>,
    pub deck_id: Option<i64>,
    pub hero_power_card_id: Option<String>,
}

/// 轮次变化使评分缓存失效，统计发布只需要推送状态帧。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ArenaMemoryApplyOutcome {
    pub store_changed: bool,
    pub published_changed: bool,
}

impl ArenaMemoryApplyOutcome {
    #[must_use]
    pub fn changed(self) -> bool {
        self.store_changed || self.published_changed
    }
}

/// 从当前模式和重抽阶段对应的 DraftManager 槽读取牌表。
///
/// 模式未知时只在两个初选槽之间回退。重抽槽可能保留上一轮的牌，必须有本轮重抽记录。
#[must_use]
pub fn pick_arena_memory_deck(
    decks: &ArenaMemoryDecks,
    underground_active: Option<bool>,
    redraft_slot: bool,
    mode: Option<hm_contract::types::ArenaMode>,
) -> Option<&ArenaMemoryDeck> {
    use hm_contract::types::ArenaMode;
    let mode = mode.or_else(|| {
        underground_active.map(|active| {
            if active {
                ArenaMode::Underground
            } else {
                ArenaMode::Normal
            }
        })
    });
    match mode {
        Some(ArenaMode::Normal) => decks.draft.as_ref(),
        _ if redraft_slot => decks.underground_redraft.as_ref(),
        Some(ArenaMode::Underground) => decks.underground_draft.as_ref(),
        None => decks.draft.as_ref().or(decks.underground_draft.as_ref()),
    }
}

/// 牌集指纹：`cardIdxcount|…`。
#[must_use]
fn arena_deck_fingerprint(slots: &[ArenaDeckEntry]) -> String {
    slots
        .iter()
        .map(|s| format!("{}x{}", s.card_id, s.count))
        .collect::<Vec<_>>()
        .join("|")
}

/// 侧车牌表归一到**并入前的主牌区**：`m_draftDeck` 带不带贝阿特丽克丝组卡并入的复制还待真机
/// 确认（⏳），按轮次备牌区里的并入类条目剥掉（[`super::strip_merged_sideboard_copies`]），与
/// `ArenaRun.deck` 同口径比指纹、写入——两种口径的同一副牌不会被当成「牌集变了」来回改写。
fn arena_memory_main_slots(
    slots: &[ArenaDeckEntry],
    sideboards: &[hm_contract::types::ArenaSideboardEntry],
) -> Vec<ArenaDeckEntry> {
    if !sideboards.iter().any(|entry| entry.merge_copies.is_some()) {
        return slots.to_vec();
    }
    super::strip_merged_sideboard_copies(slots, sideboards)
}

/// 牌表 → `apply_authoritative_card_ids` 要的逐张 id 列表。
#[must_use]
fn expand_slots(slots: &[ArenaDeckEntry]) -> Vec<String> {
    let mut out = Vec::new();
    for s in slots {
        for _ in 0..s.count.max(0) {
            out.push(s.card_id.clone());
        }
    }
    out
}

/// 帧计数表（`HsVM.memoryReader.arenaDeckFrameStats`）：键 → 帧数与首末时刻。
pub type ArenaDeckFrameStats = IndexMap<String, hm_contract::types::ArenaDeckFrameStat>;

/// 汇总日志节流：每 60 s 或键集合变化时打一条。
pub const ARENA_DECK_FRAME_LOG_MS: i64 = 60_000;

/// 侧车牌集写入的去重状态，以及「只读不写」门禁各分支的命中度量（帧计数）。
#[derive(Debug, Default)]
pub struct ArenaMemoryDeckApply {
    last_run_id: String,
    last_fp: String,
    /// 帧计数：进程内累计，用于核对各门禁分支的命中情况。
    stats: ArenaDeckFrameStats,
    /// 上次打汇总日志 / 发布快照的时刻与当时的键数。
    log_at: i64,
    log_keys: usize,
    /// 低频快照（随 `hs.memReader.arenaDeckFrameStats` 下发）；`None` = 还没发布过。
    published: Option<ArenaDeckFrameStats>,
}

impl ArenaMemoryDeckApply {
    /// 投一帧，分别报告轮次内容和已发布统计的变化。
    ///
    /// 门禁：无进行中轮次 / 空快照**只读不写、绝不建轮**；
    /// 侧车的 `m_undergroundActive` 只补写模式未知的进行中轮次，不覆盖手选与对局 gameType。
    ///
    /// `scene` 是同一拍 `hs.memReader.scene`（帧计数的第三维），`now` 是 epoch ms。
    pub fn apply(
        &mut self,
        arena: &mut ArenaStore,
        draft: &ArenaMemoryDraft,
        scene: Option<i64>,
        now: i64,
    ) -> ArenaMemoryApplyOutcome {
        use hm_contract::types::ArenaMode;
        if arena.draft_mode() == Some("NO_ACTIVE_DRAFT") {
            return ArenaMemoryApplyOutcome::default();
        }
        let (run_id, run_mode, redrafting, redrafted, run_deck_fp, run_sideboards) = arena
            .current()
            .map_or((None, None, false, false, String::new(), Vec::new()), |r| {
                (
                    Some(r.id.clone()),
                    r.mode,
                    r.redrafting == Some(true),
                    r.redrafted == Some(true),
                    arena_deck_fingerprint(r.deck.as_deref().unwrap_or_default()),
                    r.sideboards.clone().unwrap_or_default(),
                )
            });
        let mut outcome = ArenaMemoryApplyOutcome::default();
        let selected_mode = draft.underground_active.map(|underground| {
            if underground {
                ArenaMode::Underground
            } else {
                ArenaMode::Normal
            }
        });
        if run_mode
            .zip(selected_mode)
            .is_some_and(|(run, selected)| run != selected)
        {
            return outcome;
        }
        let redraft_slot =
            (redrafting || redrafted) && run_mode.or(selected_mode) != Some(ArenaMode::Normal);
        let picked = draft.decks.as_ref().and_then(|decks| {
            pick_arena_memory_deck(decks, draft.underground_active, redraft_slot, run_mode)
        });
        let slots = picked.map(|deck| deck.cards.as_slice());
        // 门禁之前计数，挡下的帧也要记；统计发布不代表轮次内容改变。
        if draft.decks.is_some() {
            outcome.published_changed =
                self.note_frame(&arena_deck_frame_key(run_id.is_some(), slots, scene), now);
        }
        // 无进行中轮次只计数，不建幽灵轮。
        let Some(run_id) = run_id else { return outcome };
        let mut identified = false;
        if let (Some(run), Some(deck_id)) = (arena.current(), picked.and_then(|deck| deck.deck_id))
        {
            let matches = |id| ArenaStore::has_run_key(run, &format!("draft:{id}"));
            identified = matches(deck_id)
                || (redraft_slot
                    && draft
                        .decks
                        .as_ref()
                        .and_then(|decks| decks.underground_draft.as_ref())
                        .and_then(|deck| deck.deck_id)
                        .is_some_and(matches));
            if run.run_key.is_some() && !identified {
                return outcome;
            }
        }
        // 内存旗标只补未知模式，不覆盖手选或对局 gameType。
        if let Some(next) = selected_mode.filter(|_| run_mode.is_none()) {
            outcome.store_changed = arena.set_current_mode(next, None);
        }
        if identified {
            if let Some(power) = picked.and_then(|deck| deck.hero_power_card_id.as_deref()) {
                outcome.store_changed |= arena.set_current_hero_power(power);
            }
        }
        let Some(slots) = slots.filter(|d| !d.is_empty()) else {
            return outcome;
        };
        if self.last_run_id != run_id {
            self.last_run_id.clone_from(&run_id);
            self.last_fp.clear();
        }
        let main_slots = arena_memory_main_slots(slots, &run_sideboards);
        // 重抽结算后的快照有权确认换入牌。迟到的内存帧只能补齐缺张，
        // 与开局码的重抽保护采用相同的逐卡数量口径。
        if redrafted
            && !redrafting
            && !deckstring_covers_deck(
                &main_slots,
                arena.current().and_then(|run| run.deck.as_deref()),
            )
        {
            return outcome;
        }
        let fp = arena_deck_fingerprint(&main_slots);
        // 日志或开局码改过当前牌组后，相同侧车帧仍要纠正回来。
        if fp == self.last_fp && run_deck_fp == fp {
            return outcome;
        }
        let card_ids = expand_slots(&main_slots);
        if !card_ids.is_empty()
            && arena.apply_authoritative_card_ids(
                &card_ids,
                super::AuthoritativeDeckOpts {
                    run_id: Some(&run_id),
                    ts: None,
                    clear_redrafting: false,
                    create_run: false,
                    replace: true,
                },
            )
        {
            // 只有真正写成才记指纹，门禁挡下的帧下次仍会重试。
            self.last_fp = fp;
            outcome.store_changed = true;
        }
        outcome
    }
}

impl ArenaMemoryDeckApply {
    /// 记一帧并按节流发布快照、打汇总日志。
    /// 返回快照是否刚更新（调用方据此广播，让状态页拿到新数字）。
    fn note_frame(&mut self, key: &str, now: i64) -> bool {
        match self.stats.get_mut(key) {
            Some(cur) => {
                cur.frames += 1;
                cur.last_ts = now;
            }
            None => {
                self.stats.insert(
                    key.to_string(),
                    hm_contract::types::ArenaDeckFrameStat {
                        frames: 1,
                        first_ts: now,
                        last_ts: now,
                    },
                );
            }
        }
        let keys = self.stats.len();
        if !arena_deck_frame_stats_should_log(now, self.log_at, keys, self.log_keys) {
            return false;
        }
        self.log_at = now;
        self.log_keys = keys;
        self.published = Some(self.stats.clone());
        tracing::info!(
            "[arena] sidecar deck frames: {}",
            format_arena_deck_frame_stats(&self.stats)
        );
        true
    }

    /// 最近一次发布的帧计数快照。
    #[must_use]
    pub fn published(&self) -> Option<&ArenaDeckFrameStats> {
        self.published.as_ref()
    }
}

/// 汇总日志 / 状态页一行：按帧数降序（同数保持出现顺序），
/// `键×帧数` 以 ` · ` 相连。
#[must_use]
pub fn format_arena_deck_frame_stats(stats: &ArenaDeckFrameStats) -> String {
    let mut rows: Vec<(&String, i64)> = stats.iter().map(|(k, v)| (k, v.frames)).collect();
    // 稳定排序：同帧数保持出现顺序
    rows.sort_by_key(|r| std::cmp::Reverse(r.1));
    rows.iter()
        .map(|(k, n)| format!("{k}×{n}"))
        .collect::<Vec<_>>()
        .join(" · ")
}

/// 汇总日志节流。
#[must_use]
pub fn arena_deck_frame_stats_should_log(
    now: i64,
    last_log_at: i64,
    key_count: usize,
    last_key_count: usize,
) -> bool {
    key_count != last_key_count || now - last_log_at >= ARENA_DECK_FRAME_LOG_MS
}

/// 帧计数的键：`<run|noRun>/<none|empty|nonEmpty>/scene<n|?>`。
#[must_use]
fn arena_deck_frame_key(
    has_run: bool,
    slots: Option<&[ArenaDeckEntry]>,
    scene: Option<i64>,
) -> String {
    let slots = match slots {
        None => "none",
        Some([]) => "empty",
        Some(_) => "nonEmpty",
    };
    let scene = scene.map_or_else(|| "?".to_string(), |n| n.to_string());
    format!(
        "{}/{slots}/scene{scene}",
        if has_run { "run" } else { "noRun" }
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use hm_contract::types::ArenaMode;

    fn slots(tag: &str) -> ArenaMemoryDeck {
        ArenaMemoryDeck {
            cards: vec![ArenaDeckEntry {
                card_id: tag.to_string(),
                count: 2,
            }],
            ..ArenaMemoryDeck::default()
        }
    }

    fn first(d: Option<&ArenaMemoryDeck>) -> Option<&str> {
        d.map(|d| d.cards[0].card_id.as_str())
    }

    #[test]
    fn known_mode_never_falls_back_across_modes() {
        let only_ug = ArenaMemoryDecks {
            underground_draft: Some(slots("ug")),
            ..ArenaMemoryDecks::default()
        };
        // 已知普通场：只认 draft，没有就不写
        assert_eq!(
            first(pick_arena_memory_deck(
                &only_ug,
                Some(true),
                false,
                Some(ArenaMode::Normal)
            )),
            None,
            "普通 run 不得吃 undergroundDraft"
        );
        assert!(pick_arena_memory_deck(&only_ug, Some(false), false, None).is_none());
        let only_normal = ArenaMemoryDecks {
            draft: Some(slots("n")),
            ..ArenaMemoryDecks::default()
        };
        assert_eq!(
            first(pick_arena_memory_deck(
                &only_normal,
                None,
                false,
                Some(ArenaMode::Underground)
            )),
            None,
            "地下 run 不得吃 draft"
        );
    }

    #[test]
    fn redraft_wins_in_underground_only() {
        let decks = ArenaMemoryDecks {
            draft: Some(slots("n")),
            underground_draft: Some(slots("ug")),
            underground_redraft: Some(slots("re")),
        };
        assert_eq!(
            first(pick_arena_memory_deck(
                &decks,
                None,
                true,
                Some(ArenaMode::Underground)
            )),
            Some("re")
        );
        assert_eq!(
            first(pick_arena_memory_deck(
                &decks,
                None,
                false,
                Some(ArenaMode::Underground)
            )),
            Some("ug")
        );
        // 普通场即便 redrafting 也只认 draft
        assert_eq!(
            first(pick_arena_memory_deck(
                &decks,
                None,
                true,
                Some(ArenaMode::Normal)
            )),
            Some("n")
        );
        let only_redraft = ArenaMemoryDecks {
            underground_redraft: Some(slots("re")),
            ..ArenaMemoryDecks::default()
        };
        assert!(pick_arena_memory_deck(&only_redraft, Some(true), false, None).is_none());
        let only_initial = ArenaMemoryDecks {
            underground_draft: Some(slots("ug")),
            ..ArenaMemoryDecks::default()
        };
        assert!(pick_arena_memory_deck(&only_initial, Some(true), true, None).is_none());
    }

    #[test]
    fn unknown_mode_keeps_the_heuristics() {
        let both = ArenaMemoryDecks {
            draft: Some(slots("n")),
            underground_draft: Some(slots("ug")),
            underground_redraft: None,
        };
        assert_eq!(
            first(pick_arena_memory_deck(&both, Some(true), false, None)),
            Some("ug"),
            "旗标说地下就按地下"
        );
        assert_eq!(
            first(pick_arena_memory_deck(&both, None, false, None)),
            Some("n"),
            "两份都在且无旗标：按普通"
        );
        let only_ug = ArenaMemoryDecks {
            underground_draft: Some(slots("ug")),
            ..ArenaMemoryDecks::default()
        };
        assert_eq!(
            first(pick_arena_memory_deck(&only_ug, None, false, None)),
            Some("ug"),
            "只有地下牌集：按地下"
        );
        assert!(pick_arena_memory_deck(&ArenaMemoryDecks::default(), None, false, None).is_none());
    }

    #[test]
    fn fingerprint_and_expansion_match_ts() {
        let s = vec![
            ArenaDeckEntry {
                card_id: "A".into(),
                count: 2,
            },
            ArenaDeckEntry {
                card_id: "B".into(),
                count: 1,
            },
        ];
        assert_eq!(arena_deck_fingerprint(&s), "Ax2|Bx1");
        assert_eq!(expand_slots(&s), vec!["A", "A", "B"]);
        assert_eq!(arena_deck_fingerprint(&[]), "");
        // 负数份数不展开成无限循环
        assert!(expand_slots(&[ArenaDeckEntry {
            card_id: "A".into(),
            count: -3
        }])
        .is_empty());
    }

    #[test]
    fn frame_stats_log_throttle() {
        use super::arena_deck_frame_stats_should_log as should;
        assert!(should(0, 0, 1, 0), "首个键");
        assert!(!should(59_999, 0, 1, 1));
        assert!(should(60_000, 0, 1, 1));
        assert!(should(10, 0, 2, 1), "新键立即打");
    }
}
