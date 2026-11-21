//! 内存侧车协议到竞技场服务输入的转换。

pub use hm_data::arena::memory_deck::ArenaDeckFrameStats;
use hm_data::arena::memory_deck::{ArenaMemoryDeck, ArenaMemoryDecks, ArenaMemoryDraft};

fn memory_deck(slots: &hm_memory::protocol::DeckSlots) -> ArenaMemoryDeck {
    ArenaMemoryDeck {
        cards: slots
            .slots
            .iter()
            .map(|slot| hm_contract::types::ArenaDeckEntry {
                card_id: slot.card_id.clone(),
                count: i64::from(slot.count),
            })
            .collect(),
        deck_id: slots.deck_id,
        hero_power_card_id: slots.hero_power_card_id.clone(),
    }
}

/// 将侧车协议转换为数据层输入；去重、模式选择和帧统计由服务统一维护。
pub fn apply_memory_arena_deck(
    stores: &crate::stores::Stores,
    draft: &hm_memory::protocol::ArenaDraft,
    scene: Option<i64>,
    now: i64,
) -> bool {
    let input = ArenaMemoryDraft {
        underground_active: draft.underground_active,
        decks: draft.decks.as_ref().map(|decks| ArenaMemoryDecks {
            draft: decks.draft.as_ref().map(memory_deck),
            underground_draft: decks.underground_draft.as_ref().map(memory_deck),
            underground_redraft: decks.underground_redraft.as_ref().map(memory_deck),
        }),
    };
    stores.arena().apply_memory_draft(&input, scene, now)
}

#[cfg(test)]
mod tests {
    use hm_memory::protocol::{ArenaDecks, DeckSlot, DeckSlots};

    fn slots(tag: &str) -> DeckSlots {
        DeckSlots {
            slots: vec![DeckSlot {
                card_id: tag.to_string(),
                count: 2,
            }],
            ..DeckSlots::default()
        }
    }

    fn run_state(s: &crate::stores::Stores) -> (Option<bool>, Vec<String>) {
        s.with_arena(|a| {
            a.current().map_or((None, Vec::new()), |r| {
                (
                    r.redrafting,
                    r.deck
                        .as_deref()
                        .unwrap_or_default()
                        .iter()
                        .map(|d| format!("{}x{}", d.card_id, d.count))
                        .collect(),
                )
            })
        })
    }

    #[test]
    fn sidecar_deck_write_keeps_redrafting() {
        let dir = tempfile::tempdir().expect("临时目录");
        let s = crate::stores::test_stores(dir.path());
        let now = hm_data::clock::system_now_ms();
        s.with_arena(|a| {
            a.begin_run(Some("draft:1"), Some(now), false);
            a.begin_redraft(Some(now));
        });
        assert_eq!(run_state(&s).0, Some(true), "前提：重抽中");
        let draft = hm_memory::protocol::ArenaDraft {
            underground_active: Some(true),
            decks: Some(ArenaDecks {
                underground_redraft: Some(slots("CS2_029")),
                ..ArenaDecks::default()
            }),
            ..hm_memory::protocol::ArenaDraft::default()
        };
        assert!(
            super::apply_memory_arena_deck(&s, &draft, None, 0),
            "侧车牌集该写入"
        );
        let (redrafting, deck) = run_state(&s);
        assert_eq!(deck, vec!["CS2_029x2".to_string()]);
        assert_eq!(redrafting, Some(true), "侧车写入不得清掉 redrafting");
    }

    #[test]
    fn sidecar_deck_is_rewritten_after_another_source_changed_the_run() {
        let dir = tempfile::tempdir().expect("临时目录");
        let s = crate::stores::test_stores(dir.path());
        let now = hm_data::clock::system_now_ms();
        s.with_arena(|a| {
            a.begin_run(Some("draft:1"), Some(now), false);
        });
        let draft = hm_memory::protocol::ArenaDraft {
            underground_active: Some(false),
            decks: Some(ArenaDecks {
                draft: Some(slots("CS2_029")),
                ..ArenaDecks::default()
            }),
            ..hm_memory::protocol::ArenaDraft::default()
        };
        assert!(super::apply_memory_arena_deck(&s, &draft, None, 0));
        assert_eq!(run_state(&s).1, vec!["CS2_029x2".to_string()]);
        // 别的来源把牌集改了
        s.with_arena(|a| {
            a.apply_authoritative_card_ids(
                &["CS2_213".to_string()],
                hm_data::arena::AuthoritativeDeckOpts {
                    run_id: None,
                    ts: None,
                    clear_redrafting: false,
                    create_run: false,
                    replace: true,
                },
            )
        });
        assert_eq!(run_state(&s).1, vec!["CS2_213x1".to_string()]);
        // 同一侧车帧再来：要纠正回来
        assert!(
            super::apply_memory_arena_deck(&s, &draft, None, 0),
            "轮次牌集已被改写，同指纹也要重写"
        );
        assert_eq!(run_state(&s).1, vec!["CS2_029x2".to_string()]);
        // 这回真的相同：跳过
        assert!(!super::apply_memory_arena_deck(&s, &draft, None, 0));
    }

    #[test]
    fn sidecar_deck_with_or_without_merged_sideboard_copies_reads_as_the_same_deck() {
        let dir = tempfile::tempdir().expect("临时目录");
        let s = crate::stores::test_stores(dir.path());
        let now = hm_data::clock::system_now_ms();
        let entry = |id: &str, count: i64| hm_contract::types::ArenaDeckEntry {
            card_id: id.to_string(),
            count,
        };
        let decoded = hm_data::arena::ArenaDeckDecode {
            slots: vec![entry("JAIL_397", 1), entry("CS2_029", 2)],
            total_cards: 3,
            mapped_cards: 3,
            missing_dbfs: Vec::new(),
            complete: true,
            sideboards: vec![hm_contract::types::ArenaSideboardEntry {
                owner_card_id: "JAIL_397".to_string(),
                card_id: "SB_MINI".to_string(),
                count: 1,
                merge_copies: Some(10),
            }],
        };
        s.with_arena(|a| {
            a.begin_run(Some("draft:1"), Some(now), false);
            a.bind_decoded_arena_deck("1", "AAEC", &decoded);
        });
        let main = vec!["JAIL_397x1".to_string(), "CS2_029x2".to_string()];
        assert_eq!(run_state(&s).1, main, "前提：开局码的主牌区");
        let frame = |cards: &[(&str, i32)]| hm_memory::protocol::ArenaDraft {
            decks: Some(ArenaDecks {
                draft: Some(DeckSlots {
                    slots: cards
                        .iter()
                        .map(|(id, count)| DeckSlot {
                            card_id: (*id).to_string(),
                            count: *count,
                        })
                        .collect(),
                    ..DeckSlots::default()
                }),
                ..ArenaDecks::default()
            }),
            ..hm_memory::protocol::ArenaDraft::default()
        };
        let without: &[(&str, i32)] = &[("JAIL_397", 1), ("CS2_029", 2)];
        let with: &[(&str, i32)] = &[("JAIL_397", 1), ("CS2_029", 2), ("SB_MINI", 10)];
        let rev = s.arena_revision();
        for (i, cards) in [without, with, with, without].into_iter().enumerate() {
            let _ = super::apply_memory_arena_deck(&s, &frame(cards), None, i as i64);
            assert_eq!(run_state(&s).1, main, "第 {i} 帧：同一副牌不改写轮次牌集");
        }
        assert_eq!(
            s.arena_revision(),
            rev,
            "两种口径之间不来回改写（不抬 arenaRevision）"
        );
        // 真的换了牌（含并入复制的口径）：整表替换，写进去的仍是并入前的主牌区
        let changed: &[(&str, i32)] = &[("JAIL_397", 1), ("CS2_213", 2), ("SB_MINI", 10)];
        assert!(super::apply_memory_arena_deck(
            &s,
            &frame(changed),
            None,
            10
        ));
        assert_eq!(
            run_state(&s).1,
            vec!["JAIL_397x1".to_string(), "CS2_213x2".to_string()]
        );
    }

    #[test]
    fn frame_stats_count_by_run_slots_and_scene() {
        use hm_data::arena::memory_deck::{format_arena_deck_frame_stats, ARENA_DECK_FRAME_LOG_MS};
        let dir = tempfile::tempdir().expect("临时目录");
        let s = crate::stores::test_stores(dir.path());
        let with_draft = |d: Option<DeckSlots>| hm_memory::protocol::ArenaDraft {
            decks: Some(ArenaDecks {
                draft: d,
                ..ArenaDecks::default()
            }),
            ..hm_memory::protocol::ArenaDraft::default()
        };
        let t0 = 1_000_000;
        // 无轮次、有牌集：只计数不建轮
        assert!(super::apply_memory_arena_deck(
            &s,
            &with_draft(Some(slots("CS2_029"))),
            Some(10),
            t0
        ));
        assert!(s.with_arena(|a| a.current().is_none()), "绝不建轮");
        let published = s.arena_deck_frame_stats().expect("首帧即发布");
        assert_eq!(published["noRun/nonEmpty/scene10"].frames, 1);
        // 同键再来一帧：计数涨，但 60 s 内不重发布
        assert!(!super::apply_memory_arena_deck(
            &s,
            &with_draft(Some(slots("CS2_029"))),
            Some(10),
            t0 + 1_000
        ));
        assert_eq!(
            s.arena_deck_frame_stats().expect("快照")["noRun/nonEmpty/scene10"].frames,
            1
        );
        // 有轮次、空 slots、场景未知：新键 → 立即再发布
        s.with_arena(|a| {
            a.begin_run(Some("draft:1"), Some(t0), false);
        });
        let empty = DeckSlots::default();
        assert!(super::apply_memory_arena_deck(
            &s,
            &with_draft(Some(empty)),
            None,
            t0 + 2_000
        ));
        let published = s.arena_deck_frame_stats().expect("快照");
        assert_eq!(published["noRun/nonEmpty/scene10"].frames, 2);
        assert_eq!(published["run/empty/scene?"].frames, 1);
        // 有 decks 但本模式挑不出牌集：none
        let _ = super::apply_memory_arena_deck(
            &s,
            &with_draft(None),
            Some(10),
            t0 + ARENA_DECK_FRAME_LOG_MS + 2_000,
        );
        let published = s.arena_deck_frame_stats().expect("快照");
        let none = &published["run/none/scene10"];
        assert_eq!(
            (none.frames, none.first_ts),
            (1, t0 + ARENA_DECK_FRAME_LOG_MS + 2_000)
        );
        assert_eq!(
            format_arena_deck_frame_stats(&published),
            "noRun/nonEmpty/scene10×2 · run/empty/scene?×1 · run/none/scene10×1"
        );
    }

    #[test]
    fn arena_memory_deck_state_is_per_stores() {
        let (d1, d2) = (
            tempfile::tempdir().expect("临时目录"),
            tempfile::tempdir().expect("临时目录"),
        );
        let a = crate::stores::test_stores(d1.path());
        let b = crate::stores::test_stores(d2.path());
        let draft = hm_memory::protocol::ArenaDraft {
            decks: Some(ArenaDecks {
                draft: Some(slots("CS2_029")),
                ..ArenaDecks::default()
            }),
            ..hm_memory::protocol::ArenaDraft::default()
        };
        assert!(
            super::apply_memory_arena_deck(&a, &draft, Some(10), 1_000_000),
            "首帧：帧计数立即发布"
        );
        let stats = a.arena_deck_frame_stats().expect("a 有计数");
        assert_eq!(stats["noRun/nonEmpty/scene10"].frames, 1);
        assert!(b.arena_deck_frame_stats().is_none(), "b 不受 a 影响");
        // b 自己的第一帧同样是「首帧」（去重 / 节流状态没被 a 推进过）
        assert!(super::apply_memory_arena_deck(
            &b,
            &draft,
            Some(10),
            1_000_000
        ));
        assert_eq!(
            b.arena_deck_frame_stats().expect("b 有计数")["noRun/nonEmpty/scene10"].frames,
            1
        );
    }
}
