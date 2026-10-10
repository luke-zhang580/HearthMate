//! 竞技场内存卡组（L1 存储）：从内存侧车读到的竞技场卡组的挑选（[`pick_arena_memory_deck`]）、
//! 帧统计与套用（[`apply_memory_arena_deck`]）。
//!
//! 从 `src/memory.rs` 搬来（WP-2C W1 / P1-4，切法 B5），memory.rs 暂留 `pub use`（调用方不动）。
//!
//! 本模块**不引用 `crate::stores`**：套用要的四个存储口子经 [`ArenaDeckStore`] 拿，由
//! `Stores` 实现（stores.rs）——存储层持有 [`ArenaMemoryDeckApply`] 是向下依赖，反向的那条边切掉后
//! 这里与 stores 不成环（`cargo xtask mod-cycles`）。搬迁不改锁：trait 方法只是转调 `Stores` 的同名
//! 方法，锁序仍是 `arena_mem_deck` → `arena` / `arena_frame_stats`。

use indexmap::IndexMap;

/// 侧车牌集套用要的存储口子（由 `crate::stores::Stores` 实现，方法名与 `Stores` 的同名方法一一对应）。
///
/// 只做静态分派（方法带泛型），不拿来做 `dyn`。
pub trait ArenaDeckStore {
    /// 在 `ArenaStore` 上跑一段闭包（`Stores::with_arena`）。
    fn with_arena<R, F: FnOnce(&mut hm_data::arena::store::ArenaStore) -> R>(&self, f: F) -> R;
    /// 竞技场版本号 +1（`Stores::bump_arena_revision`），返回新版本号。
    fn bump_arena_revision(&self) -> i64;
    /// 侧车权威牌集写进进行中轮次（`Stores::apply_memory_arena_deck`）；返回是否真的写了。
    fn apply_memory_arena_deck(&self, card_ids: &[String], run_id: Option<&str>) -> bool;
    /// 在去重状态上投一帧并按需发布帧计数快照（`Stores::with_arena_mem_deck`）。
    fn with_arena_mem_deck<F: FnOnce(&mut ArenaMemoryDeckApply) -> bool>(&self, f: F) -> bool;
}

/// TS `pickArenaMemoryDeck`：按 Firestone `ReadArenaDeck` 规则挑当前权威 slots。
///
/// 模式已知时**禁止跨普通 / 地下回退**（宁可不写，也不能用错模式的牌集覆盖 `ArenaStore`，
/// A-06）；只有模式未知时才保留启发式回退。`redraft` 只在地下模式有意义。
#[must_use]
pub fn pick_arena_memory_deck(
    decks: &hm_memory::protocol::ArenaDecks,
    underground_active: Option<bool>,
    redrafting: bool,
    mode: Option<hm_core::types::ArenaMode>,
) -> Option<&hm_memory::protocol::DeckSlots> {
    use hm_core::types::ArenaMode;
    let known_normal = mode == Some(ArenaMode::Normal);
    let known_underground = mode == Some(ArenaMode::Underground)
        || (mode.is_none() && underground_active == Some(true));

    if known_normal {
        return decks.draft.as_ref();
    }
    if known_underground {
        if redrafting {
            if let Some(d) = decks.underground_redraft.as_ref() {
                return Some(d);
            }
        }
        return decks
            .underground_draft
            .as_ref()
            .or(decks.underground_redraft.as_ref());
    }
    if redrafting {
        if let Some(d) = decks.underground_redraft.as_ref() {
            return Some(d);
        }
    }
    // 模式未知且只有地下牌集：按地下走
    if mode.is_none() && decks.underground_draft.is_some() && decks.draft.is_none() {
        return decks
            .underground_draft
            .as_ref()
            .or(decks.underground_redraft.as_ref());
    }
    decks
        .draft
        .as_ref()
        .or(decks.underground_draft.as_ref())
        .or(decks.underground_redraft.as_ref())
}

/// TS `arenaDeckFingerprint`：`cardIdxcount|…`。
#[must_use]
fn arena_deck_fingerprint(slots: &[hm_memory::protocol::DeckSlot]) -> String {
    slots
        .iter()
        .map(|s| format!("{}x{}", s.card_id, s.count))
        .collect::<Vec<_>>()
        .join("|")
}

/// 轮次已存牌集的指纹，与 [`arena_deck_fingerprint`] 同口径（TS `arenaDeckFingerprint(run.deck)`）。
#[must_use]
fn run_deck_fingerprint(deck: &[hm_core::types::ArenaDeckEntry]) -> String {
    deck.iter()
        .map(|d| format!("{}x{}", d.card_id, d.count))
        .collect::<Vec<_>>()
        .join("|")
}

/// 侧车牌表归一到**并入前的主牌区**（IR2-I-08）：`m_draftDeck` 带不带贝阿特丽克丝组卡并入的复制还待真机
/// 确认（⏳），按轮次备牌区里的并入类条目剥掉（[`hm_data::arena::strip_merged_sideboard_copies`]），与
/// `ArenaRun.deck` 同口径比指纹、写入——两种口径的同一副牌不会被当成「牌集变了」来回改写。
fn arena_memory_main_slots(
    slots: &[hm_memory::protocol::DeckSlot],
    sideboards: &[hm_core::types::ArenaSideboardEntry],
) -> Vec<hm_memory::protocol::DeckSlot> {
    if !sideboards.iter().any(|e| e.merge_copies.is_some()) {
        return slots.to_vec();
    }
    let rows: Vec<hm_core::types::ArenaDeckEntry> = slots
        .iter()
        .map(|s| hm_core::types::ArenaDeckEntry {
            card_id: s.card_id.clone(),
            count: i64::from(s.count),
        })
        .collect();
    hm_data::arena::strip_merged_sideboard_copies(&rows, sideboards)
        .into_iter()
        .map(|e| hm_memory::protocol::DeckSlot {
            // 只减不增：不会超出原来的 i32
            count: i32::try_from(e.count).unwrap_or(i32::MAX),
            card_id: e.card_id,
        })
        .collect()
}

/// `DeckSlots` → `apply_authoritative_card_ids` 要的逐张 id 列表。
#[must_use]
fn expand_slots(slots: &[hm_memory::protocol::DeckSlot]) -> Vec<String> {
    let mut out = Vec::new();
    for s in slots {
        for _ in 0..s.count.max(0) {
            out.push(s.card_id.clone());
        }
    }
    out
}

/// 帧计数表（`HsVM.memoryReader.arenaDeckFrameStats`）：键 → 帧数与首末时刻。
pub type ArenaDeckFrameStats = IndexMap<String, hm_core::types::ArenaDeckFrameStat>;

/// 汇总日志节流（TS `ARENA_DECK_FRAME_LOG_MS`）：每 60 s 或键集合变化时打一条。
pub const ARENA_DECK_FRAME_LOG_MS: i64 = 60_000;

/// TS `applyMemoryArenaDeck` 的去重状态与 A-01 影响度量（TS 的 `ctx.arenaMemoryDeckApply`
/// + `arenaDeckFrameStats*` 三个字段）。
#[derive(Debug, Default)]
pub struct ArenaMemoryDeckApply {
    last_run_id: String,
    last_fp: String,
    /// 帧计数（Q6 的裁决依据，CR-28）：进程内累计。
    stats: ArenaDeckFrameStats,
    /// 上次打汇总日志 / 发布快照的时刻与当时的键数。
    log_at: i64,
    log_keys: usize,
    /// 低频快照（随 `hs.memReader.arenaDeckFrameStats` 下发）；`None` = 还没发布过。
    published: Option<ArenaDeckFrameStats>,
}

impl ArenaMemoryDeckApply {
    /// 投一帧。返回是否有变化（调用方据此抬版本号 / 广播）。
    ///
    /// 门禁与 TS 一致：无进行中轮次 / 空快照**只读不写、绝不建轮**（A-01）；
    /// 侧车的 `m_undergroundActive` 只补写模式未知的进行中轮次，不覆盖手选与对局 gameType。
    ///
    /// `scene` 是同一拍 `hs.memReader.scene`（帧计数的第三维），`now` 是 epoch ms。
    pub fn apply<S: ArenaDeckStore>(
        &mut self,
        stores: &S,
        draft: &hm_memory::protocol::ArenaDraft,
        scene: Option<i64>,
        now: i64,
    ) -> bool {
        use hm_core::types::ArenaMode;
        let (run_id, run_mode, redrafting, run_deck_fp, run_sideboards) = stores.with_arena(|a| {
            a.current()
                .map_or((None, None, false, String::new(), Vec::new()), |r| {
                    (
                        Some(r.id.clone()),
                        r.mode,
                        r.redrafting == Some(true),
                        run_deck_fingerprint(r.deck.as_deref().unwrap_or_default()),
                        r.sideboards.clone().unwrap_or_default(),
                    )
                })
        });
        let mut changed = false;
        // 模式回写（run.mode 未知时才写）
        if run_id.is_some() && run_mode.is_none() {
            if let Some(ug) = draft.underground_active {
                let next = if ug {
                    ArenaMode::Underground
                } else {
                    ArenaMode::Normal
                };
                if stores.with_arena(|a| a.set_current_mode(next, None)) {
                    stores.bump_arena_revision();
                    changed = true;
                }
            }
        }
        let Some(decks) = draft.decks.as_ref() else {
            return changed;
        };
        let picked = pick_arena_memory_deck(decks, draft.underground_active, redrafting, run_mode);
        // A-01 影响度量（CR-28）：门禁之前计数，挡下的帧也要记（Q6 要看的正是这部分）
        changed |= self.note_frame(&arena_deck_frame_key(run_id.is_some(), picked, scene), now);
        let Some(slots) = picked.filter(|d| !d.slots.is_empty()) else {
            return changed;
        };
        // 无进行中轮次：只读不写（建幽灵轮会截胡后续 add_pick）
        let Some(run_id) = run_id else { return changed };
        // 指纹按 run 复位：换轮后相同 slots 仍要写一次
        if self.last_run_id != run_id {
            self.last_run_id.clone_from(&run_id);
            self.last_fp.clear();
        }
        // IR2-I-08：按并入前的主牌区比指纹 / 写入（侧车含不含并入的复制都读成同一副）
        let main_slots = arena_memory_main_slots(&slots.slots, &run_sideboards);
        let fp = arena_deck_fingerprint(&main_slots);
        // 跳过条件与 TS 同（CR-27）：与上次写入相同**且**轮次当前牌集也相同。
        // 只比 last_fp 的话，牌集被开局码 / 日志快照改写后同一侧车帧永远不会再纠正
        if fp == self.last_fp && run_deck_fp == fp {
            return changed;
        }
        // 只在真的写入后记指纹：没写成（内容相同 / 门禁挡下）的下一帧还要再试
        if stores.apply_memory_arena_deck(&expand_slots(&main_slots), Some(&run_id)) {
            self.last_fp = fp;
            changed = true;
        }
        changed
    }
}

impl ArenaMemoryDeckApply {
    /// 记一帧并按节流发布快照、打汇总日志（TS `noteArenaDeckFrame` + `publishArenaDeckFrameStats`）。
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
                    hm_core::types::ArenaDeckFrameStat {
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

    /// 最近一次发布的帧计数快照（TS `ctx.arenaDeckFrameStatsPublished`）。
    #[must_use]
    pub fn published(&self) -> Option<&ArenaDeckFrameStats> {
        self.published.as_ref()
    }
}

/// 汇总日志 / 状态页一行（TS `formatArenaDeckFrameStats`）：按帧数降序（同数保持出现顺序），
/// `键×帧数` 以 ` · ` 相连。
#[must_use]
pub fn format_arena_deck_frame_stats(stats: &ArenaDeckFrameStats) -> String {
    let mut rows: Vec<(&String, i64)> = stats.iter().map(|(k, v)| (k, v.frames)).collect();
    // 稳定排序：同帧数保持出现顺序（JS `Array.prototype.sort` 同样稳定）
    rows.sort_by_key(|r| std::cmp::Reverse(r.1));
    rows.iter()
        .map(|(k, n)| format!("{k}×{n}"))
        .collect::<Vec<_>>()
        .join(" · ")
}

/// 汇总日志节流（TS `arenaDeckFrameStatsShouldLog`）。
#[must_use]
pub fn arena_deck_frame_stats_should_log(
    now: i64,
    last_log_at: i64,
    key_count: usize,
    last_key_count: usize,
) -> bool {
    key_count != last_key_count || now - last_log_at >= ARENA_DECK_FRAME_LOG_MS
}

/// 帧计数的键（TS `arenaDeckFrameStatKey`）：`<run|noRun>/<none|empty|nonEmpty>/scene<n|?>`。
#[must_use]
fn arena_deck_frame_key(
    has_run: bool,
    slots: Option<&hm_memory::protocol::DeckSlots>,
    scene: Option<i64>,
) -> String {
    let slots = match slots {
        None => "none",
        Some(d) if d.slots.is_empty() => "empty",
        Some(_) => "nonEmpty",
    };
    let scene = scene.map_or_else(|| "?".to_string(), |n| n.to_string());
    format!(
        "{}/{slots}/scene{scene}",
        if has_run { "run" } else { "noRun" }
    )
}

/// [`crate::drain::drain_engine`] 的入口：把内存侧车读到的牌集投给 `ArenaStore`。
///
/// 去重状态（TS 里挂在 `AppContext` 上的 `arenaMemoryDeckApply`）与帧计数的已发布快照住在
/// [`crate::stores::Stores`] 里（C1-10）：原先是两个进程级 `static`，同进程的多份存储
/// （并行单测）共用一份去重指纹与计数，互相串味；状态帧还要在 `Ctx` 锁内再取一把全局锁。
/// 快照的读者见 [`crate::stores::Stores::arena_deck_frame_stats`]。
pub fn apply_memory_arena_deck<S: ArenaDeckStore>(
    stores: &S,
    draft: &hm_memory::protocol::ArenaDraft,
    scene: Option<i64>,
    now: i64,
) -> bool {
    stores.with_arena_mem_deck(|state| state.apply(stores, draft, scene, now))
}

#[cfg(test)]
mod tests {
    use super::{arena_deck_fingerprint, expand_slots, pick_arena_memory_deck};
    use hm_core::types::ArenaMode;
    use hm_memory::protocol::{ArenaDecks, DeckSlot, DeckSlots};

    fn slots(tag: &str) -> DeckSlots {
        DeckSlots {
            slots: vec![DeckSlot {
                card_id: tag.to_string(),
                count: 2,
            }],
        }
    }

    fn first(d: Option<&DeckSlots>) -> Option<&str> {
        d.map(|d| d.slots[0].card_id.as_str())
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

    /// A-06：模式已知时禁止跨普通 / 地下回退——宁可不写，也不能写错模式的牌集。
    #[test]
    fn known_mode_never_falls_back_across_modes() {
        let only_ug = ArenaDecks {
            underground_draft: Some(slots("ug")),
            ..ArenaDecks::default()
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
        let only_normal = ArenaDecks {
            draft: Some(slots("n")),
            ..ArenaDecks::default()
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

    /// 重抽只在地下模式有意义，且优先于 undergroundDraft。
    #[test]
    fn redraft_wins_in_underground_only() {
        let decks = ArenaDecks {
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
    }

    /// 模式未知：侧车旗标参与判断，否则按「只有地下牌集就走地下」的启发式。
    #[test]
    fn unknown_mode_keeps_the_heuristics() {
        let both = ArenaDecks {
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
        let only_ug = ArenaDecks {
            underground_draft: Some(slots("ug")),
            ..ArenaDecks::default()
        };
        assert_eq!(
            first(pick_arena_memory_deck(&only_ug, None, false, None)),
            Some("ug"),
            "只有地下牌集：按地下"
        );
        assert!(pick_arena_memory_deck(&ArenaDecks::default(), None, false, None).is_none());
    }

    /// 指纹按 `cardIdxcount` 拼；展开按份数逐张。
    #[test]
    fn fingerprint_and_expansion_match_ts() {
        let s = vec![
            DeckSlot {
                card_id: "A".into(),
                count: 2,
            },
            DeckSlot {
                card_id: "B".into(),
                count: 1,
            },
        ];
        assert_eq!(arena_deck_fingerprint(&s), "Ax2|Bx1");
        assert_eq!(expand_slots(&s), vec!["A", "A", "B"]);
        assert_eq!(arena_deck_fingerprint(&[]), "");
        // 负数份数不展开成无限循环
        assert!(expand_slots(&[DeckSlot {
            card_id: "A".into(),
            count: -3
        }])
        .is_empty());
    }

    /// CR-26：侧车牌集写入**不得**结束重抽（TS `clearRedrafting: false`）——
    /// 结束重抽只由 Arena.log 的 `finishContains` 负责，否则陈旧侧车帧会提前关掉重抽，
    /// 地下竞技场重抽后退回旧牌组。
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
        let mut st = super::ArenaMemoryDeckApply::default();
        assert!(st.apply(&*s, &draft, None, 0), "侧车牌集该写入");
        let (redrafting, deck) = run_state(&s);
        assert_eq!(deck, vec!["CS2_029x2".to_string()]);
        assert_eq!(redrafting, Some(true), "侧车写入不得清掉 redrafting");
    }

    /// CR-27：同一帧侧车牌集被别的来源（开局码 / 日志快照）改写后，下一帧仍要纠正回来——
    /// 去重条件是「与上次写入相同 **且** 轮次当前牌集也相同」（TS 同）。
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
        let mut st = super::ArenaMemoryDeckApply::default();
        assert!(st.apply(&*s, &draft, None, 0));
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
            st.apply(&*s, &draft, None, 0),
            "轮次牌集已被改写，同指纹也要重写"
        );
        assert_eq!(run_state(&s).1, vec!["CS2_029x2".to_string()]);
        // 这回真的相同：跳过
        assert!(!st.apply(&*s, &draft, None, 0));
    }

    /// IR2-I-08（用户裁决 + ⏳ 真机待核）：侧车 `m_draftDeck` 带不带贝阿特丽克丝组卡并入的 10 张复制都要
    /// 读成同一副——按并入前的主牌区比指纹 / 写入：两种口径的同一副牌都不改写轮次牌集（不抬版本号、不来回翻）；
    /// 真的换了牌照常整表替换，写进去的仍是并入前的主牌区。
    #[test]
    fn sidecar_deck_with_or_without_merged_sideboard_copies_reads_as_the_same_deck() {
        let dir = tempfile::tempdir().expect("临时目录");
        let s = crate::stores::test_stores(dir.path());
        let now = hm_data::clock::system_now_ms();
        let entry = |id: &str, count: i64| hm_core::types::ArenaDeckEntry {
            card_id: id.to_string(),
            count,
        };
        let decoded = hm_data::arena::ArenaDeckDecode {
            slots: vec![entry("JAIL_397", 1), entry("CS2_029", 2)],
            total_cards: 3,
            mapped_cards: 3,
            missing_dbfs: Vec::new(),
            complete: true,
            sideboards: vec![hm_core::types::ArenaSideboardEntry {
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
                }),
                ..ArenaDecks::default()
            }),
            ..hm_memory::protocol::ArenaDraft::default()
        };
        let without: &[(&str, i32)] = &[("JAIL_397", 1), ("CS2_029", 2)];
        let with: &[(&str, i32)] = &[("JAIL_397", 1), ("CS2_029", 2), ("SB_MINI", 10)];
        let mut st = super::ArenaMemoryDeckApply::default();
        let rev = s.arena_revision();
        for (i, cards) in [without, with, with, without].into_iter().enumerate() {
            let _ = st.apply(&*s, &frame(cards), None, i as i64);
            assert_eq!(run_state(&s).1, main, "第 {i} 帧：同一副牌不改写轮次牌集");
        }
        assert_eq!(
            s.arena_revision(),
            rev,
            "两种口径之间不来回改写（不抬 arenaRevision）"
        );
        // 真的换了牌（含并入复制的口径）：整表替换，写进去的仍是并入前的主牌区
        let changed: &[(&str, i32)] = &[("JAIL_397", 1), ("CS2_213", 2), ("SB_MINI", 10)];
        assert!(st.apply(&*s, &frame(changed), None, 10));
        assert_eq!(
            run_state(&s).1,
            vec!["JAIL_397x1".to_string(), "CS2_213x2".to_string()]
        );
    }

    /// CR-28：Q6 的裁决依据——按「有无轮次 × slots none/empty/nonEmpty × scene」计数，
    /// 首帧（键集合变化）立即发布，之后每 60 s 或出现新键才再发布。
    #[test]
    fn frame_stats_count_by_run_slots_and_scene() {
        use super::{format_arena_deck_frame_stats, ArenaMemoryDeckApply, ARENA_DECK_FRAME_LOG_MS};
        let dir = tempfile::tempdir().expect("临时目录");
        let s = crate::stores::test_stores(dir.path());
        let with_draft = |d: Option<DeckSlots>| hm_memory::protocol::ArenaDraft {
            decks: Some(ArenaDecks {
                draft: d,
                ..ArenaDecks::default()
            }),
            ..hm_memory::protocol::ArenaDraft::default()
        };
        let mut st = ArenaMemoryDeckApply::default();
        let t0 = 1_000_000;
        // 无轮次、有牌集：只计数不建轮
        assert!(st.apply(&*s, &with_draft(Some(slots("CS2_029"))), Some(10), t0));
        assert!(s.with_arena(|a| a.current().is_none()), "绝不建轮");
        let published = st.published().expect("首帧即发布").clone();
        assert_eq!(published["noRun/nonEmpty/scene10"].frames, 1);
        // 同键再来一帧：计数涨，但 60 s 内不重发布
        assert!(!st.apply(
            &*s,
            &with_draft(Some(slots("CS2_029"))),
            Some(10),
            t0 + 1_000
        ));
        assert_eq!(
            st.published().expect("快照")["noRun/nonEmpty/scene10"].frames,
            1
        );
        // 有轮次、空 slots、场景未知：新键 → 立即再发布
        s.with_arena(|a| {
            a.begin_run(Some("draft:1"), Some(t0), false);
        });
        let empty = DeckSlots { slots: Vec::new() };
        assert!(st.apply(&*s, &with_draft(Some(empty)), None, t0 + 2_000));
        let published = st.published().expect("快照").clone();
        assert_eq!(published["noRun/nonEmpty/scene10"].frames, 2);
        assert_eq!(published["run/empty/scene?"].frames, 1);
        // 有 decks 但本模式挑不出牌集：none
        let _ = st.apply(
            &*s,
            &with_draft(None),
            Some(10),
            t0 + ARENA_DECK_FRAME_LOG_MS + 2_000,
        );
        let published = st.published().expect("快照").clone();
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

    /// 汇总日志节流：键数变化立即打，否则满 60 s 才打。
    #[test]
    fn frame_stats_log_throttle() {
        use super::arena_deck_frame_stats_should_log as should;
        assert!(should(0, 0, 1, 0), "首个键");
        assert!(!should(59_999, 0, 1, 1));
        assert!(should(60_000, 0, 1, 1));
        assert!(should(10, 0, 2, 1), "新键立即打");
    }

    /// C1-10：侧车牌集的去重状态与帧计数快照每份存储各一份。原先是两个进程级 static：
    /// 同进程并行的单测（各开各的临时存储）共用一份去重指纹与计数，b 会读到 a 发布的快照。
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
            super::apply_memory_arena_deck(&*a, &draft, Some(10), 1_000_000),
            "首帧：帧计数立即发布"
        );
        let stats = a.arena_deck_frame_stats().expect("a 有计数");
        assert_eq!(stats["noRun/nonEmpty/scene10"].frames, 1);
        assert!(b.arena_deck_frame_stats().is_none(), "b 不受 a 影响");
        // b 自己的第一帧同样是「首帧」（去重 / 节流状态没被 a 推进过）
        assert!(super::apply_memory_arena_deck(
            &*b,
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
