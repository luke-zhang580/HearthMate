//! `archive/electron-ts:src/main/trackerReconnect.ts` 的机械翻译：一份重连快照 + 三张白名单。
//!
//! TS 侧用 `as const satisfies readonly (keyof ConstructedSession)[]` 三张键清单 +
//! 按清单循环拷贝；Rust 有结构体字段，直接**逐字段写出**即可，漏字段由
//! `#[derive(Default)]` 之外的显式构造与本文件的注释清单兜住。
//!
//! 三组的**恢复策略**不同（这才是分组的意义）：
//!
//! | 组 | 键 | 策略 |
//! | --- | --- | --- |
//! | history | 42 项（标量 / Map / Set / 深拷贝） | 合成局无条件恢复 |
//! | oracle | `myPlayed` / `oppPlayed` / `playTimeline` / `heldSpellCasts` / `fizzleSnapshot` / `lastBattlecryCardId`（Rust 另加调度记录 `mulligan_capture`，WP-4B） | 无条件恢复 |
//! | deck | `created` / `myDeckOrigin` / `myDeckDebited` / `myDeckGenerated` / `pendingDeckExit` | 仅当 `activeCode` 与快照一致 |
//!
//! `oppHand` / `myHandGained` **不整表还原**（断线期间离手的牌不会再有 `from:'HAND'` 事件，
//! 整表还原会留幽灵条目）：改放 `reconnect_*_replay`，由合成重放逐张命中时恢复。

use indexmap::{IndexMap, IndexSet};

use super::session::ConstructedSession;

/// 重连快照的会话 / 时间印记（T-03）。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ReconnectStamp {
    pub log_session_key: String,
    pub wall: i64,
}

/// 崩溃→重启→重连整个流程通常 1–3 分钟；超过此窗口的快照视为陈旧。
pub const RECONNECT_SNAPSHOT_TTL_MS: i64 = 15 * 60 * 1000;

/// TS `reconnectSnapshotUsable`。
#[must_use]
pub fn reconnect_snapshot_usable(stamp: Option<&ReconnectStamp>, now: i64, ttl_ms: i64) -> bool {
    stamp.is_some_and(|s| now - s.wall <= ttl_ms)
}

/// 一份重连快照 = 一次深拷贝 + 三张白名单（TS `ReconnectSnapshot`）。
#[derive(Debug, Clone, Default)]
pub struct ReconnectSnapshot {
    pub stamp: ReconnectStamp,
    /// 断线前对手牌库模型已被变形污染：合成局必须继承。
    pub opp_deck_model_tainted: bool,
    /// 我方同上（B2-16）。
    pub my_deck_model_tainted: bool,
    pub history: ReconnectHistory,
    pub oracle: ReconnectOracle,
    /// 断线时仍在手的 held oracle 实体。
    pub held_in_hand: IndexSet<i64>,
    /// 我方卡组快照；无 `activeCode` 时为 `None`。
    pub deck: Option<ReconnectDeck>,
    /// 断线前这一局的战绩来源键（`cs.match_source_key`）。只在「离场后重连」（B1-03）时沿用：
    /// 同一局重打的 CREATE_GAME 行时刻不同，重算会得到另一个键。
    pub match_source_key: Option<String>,
    /// 断线前这一局的开局日志时刻（同上，时长按整局算）。
    pub game_start_log_ts: Option<i64>,
    /// 断线前这一局的开局墙钟（`GameVM.matchStartedAt` 的兜底）。
    pub game_start_wall: i64,
}

/// history 组（TS `RECONNECT_HISTORY_*_KEYS` 四张表合起来的 41 个字段）。
#[derive(Debug, Clone, Default)]
pub struct ReconnectHistory {
    // ── 标量（TS `RECONNECT_HISTORY_SCALAR_KEYS`，37 项）──
    pub death_seq: i64,
    pub my_minions_died: i64,
    pub opp_minions_died: i64,
    pub my_cards_drawn: i64,
    pub opp_cards_drawn: i64,
    pub my_dragons_played: i64,
    pub opp_dragons_played: i64,
    pub my_class_played: i64,
    pub opp_class_played: i64,
    pub my_hero_attacks: i64,
    pub opp_hero_attacks: i64,
    pub my_damage_on_turn: i64,
    pub opp_damage_on_turn: i64,
    pub my_shuffled: i64,
    pub opp_shuffled: i64,
    pub my_locations_used: i64,
    pub opp_locations_used: i64,
    pub my_discovers: i64,
    pub my_elemental_streak: i64,
    pub opp_elemental_streak: i64,
    pub my_dragons_summoned: i64,
    pub opp_dragons_summoned: i64,
    pub my_pirates_summoned: i64,
    pub opp_pirates_summoned: i64,
    pub my_treants: i64,
    pub opp_treants: i64,
    pub my_earthen_golems: i64,
    pub opp_earthen_golems: i64,
    pub my_spell_mana: i64,
    pub opp_spell_mana: i64,
    pub my_not_in_deck_played: i64,
    pub opp_not_in_deck_played: i64,
    pub opp_deck_imported: bool,
    pub mulligan_count: i64,
    pub opening_coin_play: Option<crate::types::CoinPlay>,
    // ── 值为不可变标量的 Map（TS `RECONNECT_HISTORY_MAP_KEYS`）──
    pub my_spell_schools: IndexMap<String, i64>,
    pub opp_spell_schools: IndexMap<String, i64>,
    pub opp_deck_origin: IndexMap<i64, String>,
    pub opp_premium: IndexMap<String, i64>,
    pub my_hand_creator: IndexMap<i64, String>,
    // ── Set（TS `RECONNECT_HISTORY_SET_KEYS`）──
    pub opp_deck_debited: IndexSet<i64>,
    pub opp_deck_generated: IndexSet<i64>,
    pub stolen_hand: IndexSet<i64>,
    pub my_stolen_hand: IndexSet<i64>,
    pub secret_manual_excluded: IndexSet<String>,
    // ── 深拷贝（TS `RECONNECT_HISTORY_DEEP_KEYS`）──
    pub my_grave: IndexMap<String, super::model::GraveEntry>,
    pub opp_grave: IndexMap<String, super::model::GraveEntry>,
    pub opp_entries: IndexMap<i64, super::model::DeckEntry>,
    pub opp_hand: IndexMap<i64, super::session::OppHandRec>,
    pub opp_summoned: IndexMap<String, super::session::OppSummonedRec>,
    pub opp_hand_buffs: IndexMap<i64, IndexMap<i64, String>>,
    pub my_hand_gained: IndexMap<i64, super::session::HandGained>,
    pub my_deck_known: IndexMap<i64, super::session::DeckKnownEntry>,
    pub opp_deck_known: IndexMap<i64, super::session::DeckKnownEntry>,
}

/// oracle 组（TS `RECONNECT_ORACLE_KEYS`）。
#[derive(Debug, Clone, Default)]
pub struct ReconnectOracle {
    pub my_played: IndexMap<String, i64>,
    pub opp_played: IndexMap<String, i64>,
    pub play_timeline: Vec<crate::types::MatchTimelinePlay>,
    pub held_spell_casts: IndexMap<i64, super::session::HeldSpellCasts>,
    pub fizzle_snapshot: Option<Vec<String>>,
    pub last_battlecry_card_id: Option<String>,
    /// 我方调度记录（WP-4B，F1-02）：离场后重连 / 崩溃重连的同一局，战绩照样带起手
    pub mulligan_capture: super::mulligan::MulliganCapture,
}

/// deck 组（TS `ReconnectSnapshot['deck']`）。
#[derive(Debug, Clone, Default)]
pub struct ReconnectDeck {
    pub code: String,
    /// dbfId → 剩余张数。
    pub entries: IndexMap<i64, i64>,
    pub my_deck_count: i64,
    pub state: ReconnectDeckState,
}

/// TS `RECONNECT_DECK_KEYS`。
#[derive(Debug, Clone, Default)]
pub struct ReconnectDeckState {
    pub created: IndexMap<String, i64>,
    pub my_deck_origin: IndexMap<i64, String>,
    pub my_deck_debited: IndexSet<i64>,
    pub my_deck_generated: IndexSet<i64>,
    pub pending_deck_exit: IndexMap<i64, super::session::PendingDeckExit>,
}

/// TS `captureReconnectHistory`。
#[must_use]
pub fn capture_reconnect_history(cs: &ConstructedSession) -> ReconnectHistory {
    ReconnectHistory {
        death_seq: cs.death_seq,
        my_minions_died: cs.my_minions_died,
        opp_minions_died: cs.opp_minions_died,
        my_cards_drawn: cs.my_cards_drawn,
        opp_cards_drawn: cs.opp_cards_drawn,
        my_dragons_played: cs.my_dragons_played,
        opp_dragons_played: cs.opp_dragons_played,
        my_class_played: cs.my_class_played,
        opp_class_played: cs.opp_class_played,
        my_hero_attacks: cs.my_hero_attacks,
        opp_hero_attacks: cs.opp_hero_attacks,
        my_damage_on_turn: cs.my_damage_on_turn,
        opp_damage_on_turn: cs.opp_damage_on_turn,
        my_shuffled: cs.my_shuffled,
        opp_shuffled: cs.opp_shuffled,
        my_locations_used: cs.my_locations_used,
        opp_locations_used: cs.opp_locations_used,
        my_discovers: cs.my_discovers,
        my_elemental_streak: cs.my_elemental_streak,
        opp_elemental_streak: cs.opp_elemental_streak,
        my_dragons_summoned: cs.my_dragons_summoned,
        opp_dragons_summoned: cs.opp_dragons_summoned,
        my_pirates_summoned: cs.my_pirates_summoned,
        opp_pirates_summoned: cs.opp_pirates_summoned,
        my_treants: cs.my_treants,
        opp_treants: cs.opp_treants,
        my_earthen_golems: cs.my_earthen_golems,
        opp_earthen_golems: cs.opp_earthen_golems,
        my_spell_mana: cs.my_spell_mana,
        opp_spell_mana: cs.opp_spell_mana,
        my_not_in_deck_played: cs.my_not_in_deck_played,
        opp_not_in_deck_played: cs.opp_not_in_deck_played,
        opp_deck_imported: cs.opp_deck_imported,
        mulligan_count: cs.mulligan_count,
        opening_coin_play: cs.opening_coin_play,
        my_spell_schools: cs.my_spell_schools.clone(),
        opp_spell_schools: cs.opp_spell_schools.clone(),
        opp_deck_origin: cs.opp_deck_origin.clone(),
        opp_premium: cs.opp_premium.clone(),
        my_hand_creator: cs.my_hand_creator.clone(),
        opp_deck_debited: cs.opp_deck_debited.clone(),
        opp_deck_generated: cs.opp_deck_generated.clone(),
        stolen_hand: cs.stolen_hand.clone(),
        my_stolen_hand: cs.my_stolen_hand.clone(),
        secret_manual_excluded: cs.secret_manual_excluded.clone(),
        my_grave: cs.my_grave.clone(),
        opp_grave: cs.opp_grave.clone(),
        opp_entries: cs.opp_entries.clone(),
        opp_hand: cs.opp_hand.clone(),
        opp_summoned: cs.opp_summoned.clone(),
        opp_hand_buffs: cs.opp_hand_buffs.clone(),
        my_hand_gained: cs.my_hand_gained.clone(),
        my_deck_known: cs.my_deck_known.clone(),
        opp_deck_known: cs.opp_deck_known.clone(),
    }
}

/// TS `restoreReconnectHistory`。
pub fn restore_reconnect_history(cs: &mut ConstructedSession, h: &ReconnectHistory) {
    cs.death_seq = h.death_seq;
    cs.my_minions_died = h.my_minions_died;
    cs.opp_minions_died = h.opp_minions_died;
    cs.my_cards_drawn = h.my_cards_drawn;
    cs.opp_cards_drawn = h.opp_cards_drawn;
    cs.my_dragons_played = h.my_dragons_played;
    cs.opp_dragons_played = h.opp_dragons_played;
    cs.my_class_played = h.my_class_played;
    cs.opp_class_played = h.opp_class_played;
    cs.my_hero_attacks = h.my_hero_attacks;
    cs.opp_hero_attacks = h.opp_hero_attacks;
    cs.my_damage_on_turn = h.my_damage_on_turn;
    cs.opp_damage_on_turn = h.opp_damage_on_turn;
    cs.my_shuffled = h.my_shuffled;
    cs.opp_shuffled = h.opp_shuffled;
    cs.my_locations_used = h.my_locations_used;
    cs.opp_locations_used = h.opp_locations_used;
    cs.my_discovers = h.my_discovers;
    cs.my_elemental_streak = h.my_elemental_streak;
    cs.opp_elemental_streak = h.opp_elemental_streak;
    cs.my_dragons_summoned = h.my_dragons_summoned;
    cs.opp_dragons_summoned = h.opp_dragons_summoned;
    cs.my_pirates_summoned = h.my_pirates_summoned;
    cs.opp_pirates_summoned = h.opp_pirates_summoned;
    cs.my_treants = h.my_treants;
    cs.opp_treants = h.opp_treants;
    cs.my_earthen_golems = h.my_earthen_golems;
    cs.opp_earthen_golems = h.opp_earthen_golems;
    cs.my_spell_mana = h.my_spell_mana;
    cs.opp_spell_mana = h.opp_spell_mana;
    cs.my_not_in_deck_played = h.my_not_in_deck_played;
    cs.opp_not_in_deck_played = h.opp_not_in_deck_played;
    cs.opp_deck_imported = h.opp_deck_imported;
    cs.mulligan_count = h.mulligan_count;
    cs.opening_coin_play = h.opening_coin_play;
    cs.my_spell_schools = h.my_spell_schools.clone();
    cs.opp_spell_schools = h.opp_spell_schools.clone();
    cs.opp_deck_origin = h.opp_deck_origin.clone();
    cs.opp_premium = h.opp_premium.clone();
    cs.my_hand_creator = h.my_hand_creator.clone();
    cs.opp_deck_debited = h.opp_deck_debited.clone();
    cs.opp_deck_generated = h.opp_deck_generated.clone();
    cs.stolen_hand = h.stolen_hand.clone();
    cs.my_stolen_hand = h.my_stolen_hand.clone();
    cs.secret_manual_excluded = h.secret_manual_excluded.clone();
    cs.my_grave = h.my_grave.clone();
    cs.opp_grave = h.opp_grave.clone();
    cs.opp_entries = h.opp_entries.clone();
    // opp_entries 变更须清 dbf 缓存（T-08 单写端约定）
    cs.opp_dbf_by_card_id.clear();
    cs.opp_summoned = h.opp_summoned.clone();
    cs.opp_hand_buffs = h.opp_hand_buffs.clone();
    cs.reconnect_opp_hand_replay = h.opp_hand.clone();
    cs.reconnect_my_hand_gained_replay = h.my_hand_gained.clone();
    // 牌库已知牌整表还原
    cs.my_deck_known = h.my_deck_known.clone();
    cs.opp_deck_known = h.opp_deck_known.clone();
}

/// TS `cloneOracle`。
fn capture_oracle(cs: &ConstructedSession) -> ReconnectOracle {
    ReconnectOracle {
        my_played: cs.my_played.clone(),
        opp_played: cs.opp_played.clone(),
        play_timeline: cs.play_timeline.clone(),
        held_spell_casts: cs.held_spell_casts.clone(),
        fizzle_snapshot: cs.fizzle_snapshot.clone(),
        last_battlecry_card_id: cs.last_battlecry_card_id.clone(),
        mulligan_capture: cs.mulligan_capture.clone(),
    }
}

/// TS `cloneDeckState`。
fn capture_deck_state(cs: &ConstructedSession) -> ReconnectDeckState {
    ReconnectDeckState {
        created: cs.created.clone(),
        my_deck_origin: cs.my_deck_origin.clone(),
        my_deck_debited: cs.my_deck_debited.clone(),
        my_deck_generated: cs.my_deck_generated.clone(),
        pending_deck_exit: cs.pending_deck_exit.clone(),
    }
}

/// TS `captureReconnectSnapshot`。
#[must_use]
pub fn capture_reconnect_snapshot(
    cs: &ConstructedSession,
    log_session_key: &str,
    wall: i64,
    active_code: Option<&str>,
    deck_remaining: &IndexMap<i64, i64>,
) -> ReconnectSnapshot {
    ReconnectSnapshot {
        stamp: ReconnectStamp {
            log_session_key: log_session_key.to_string(),
            wall,
        },
        opp_deck_model_tainted: cs.opp_deck_model_tainted,
        my_deck_model_tainted: cs.my_deck_model_tainted,
        history: capture_reconnect_history(cs),
        oracle: capture_oracle(cs),
        held_in_hand: cs
            .held_spell_casts
            .keys()
            .copied()
            .filter(|eid| cs.my_hand.contains_key(eid))
            .collect(),
        deck: active_code.map(|code| ReconnectDeck {
            code: code.to_string(),
            entries: deck_remaining.clone(),
            my_deck_count: cs.counts.my_deck,
            state: capture_deck_state(cs),
        }),
        // 以下三项由 Tracker 在 capture 之后补填（它们不在 ConstructedSession 上）
        match_source_key: None,
        game_start_log_ts: None,
        game_start_wall: 0,
    }
}

/// TS `restoreReconnectSnapshot`。
///
/// 返回卡组组是否命中：命中时给出 `(dbfId → remaining, myDeckCount)`，
/// 由调用方写回 `DeckIndex`（TS 用的是 `applyDeckRemaining` 回调）。
pub fn restore_reconnect_snapshot(
    cs: &mut ConstructedSession,
    snapshot: &ReconnectSnapshot,
    active_code: Option<&str>,
) -> Option<(IndexMap<i64, i64>, i64)> {
    cs.opp_deck_model_tainted = snapshot.opp_deck_model_tainted;
    cs.my_deck_model_tainted = snapshot.my_deck_model_tainted;
    let mut deck_restore = None;
    if let Some(deck) = &snapshot.deck {
        if active_code == Some(deck.code.as_str()) {
            deck_restore = Some((deck.entries.clone(), deck.my_deck_count));
            cs.created = deck.state.created.clone();
            cs.my_deck_origin = deck.state.my_deck_origin.clone();
            cs.my_deck_debited = deck.state.my_deck_debited.clone();
            cs.my_deck_generated = deck.state.my_deck_generated.clone();
            cs.pending_deck_exit = deck.state.pending_deck_exit.clone();
        }
    }
    cs.my_played = snapshot.oracle.my_played.clone();
    cs.opp_played = snapshot.oracle.opp_played.clone();
    cs.play_timeline = snapshot.oracle.play_timeline.clone();
    cs.held_spell_casts = snapshot.oracle.held_spell_casts.clone();
    cs.fizzle_snapshot = snapshot.oracle.fizzle_snapshot.clone();
    cs.last_battlecry_card_id = snapshot.oracle.last_battlecry_card_id.clone();
    // 调度早已结束：恢复后冻结，重连重打的快照写不进起手（WP-4B）
    cs.mulligan_capture = snapshot.oracle.mulligan_capture.clone();
    cs.mulligan_capture.freeze();
    cs.reconnect_held_replay = snapshot.held_in_hand.clone();
    restore_reconnect_history(cs, &snapshot.history);
    deck_restore
}

#[cfg(test)]
mod tests {
    use super::{
        capture_reconnect_snapshot, reconnect_snapshot_usable, restore_reconnect_snapshot,
        ReconnectStamp, RECONNECT_SNAPSHOT_TTL_MS,
    };
    use crate::events::PowerEvent;
    use crate::tracker::session::ConstructedSession;
    use indexmap::IndexMap;

    /// WP-4B（F1-02）：调度记录跟着重连快照走（离场后重连 / 崩溃重连的同一局战绩照样带起手），
    /// 恢复后冻结——重连重打的快照写不进起手。
    #[test]
    fn mulligan_capture_survives_reconnect_snapshot() {
        let deal = |eid: i64, card: &str| -> PowerEvent {
            serde_json::from_value(serde_json::json!({
                "type": "zone", "entityId": eid, "cardId": card, "controller": 1,
                "from": "DECK", "to": "HAND", "duringMulligan": false,
                "beingPlayed": false, "setupPhase": true, "premium": 0
            }))
            .expect("zone 事件")
        };
        let mut cs = ConstructedSession::default();
        for (eid, card) in [(20, "A"), (21, "B"), (22, "C")] {
            cs.mulligan_capture.on_event(&deal(eid, card), 1);
        }
        let before = cs.mulligan_capture.hands();
        assert!(before.is_some(), "用例前提：有起手");
        let snap = capture_reconnect_snapshot(&cs, "sess", 0, None, &IndexMap::new());

        let mut fresh = ConstructedSession::default();
        let _ = restore_reconnect_snapshot(&mut fresh, &snap, None);
        assert_eq!(fresh.mulligan_capture.hands(), before);
        assert!(fresh.mulligan_capture.is_frozen());
        fresh.mulligan_capture.on_event(&deal(30, "D"), 1);
        assert_eq!(fresh.mulligan_capture.hands(), before, "恢复后不再收");
    }

    #[test]
    fn snapshot_ttl_gate() {
        let stamp = ReconnectStamp {
            log_session_key: "s".into(),
            wall: 1000,
        };
        assert!(reconnect_snapshot_usable(
            Some(&stamp),
            1000 + RECONNECT_SNAPSHOT_TTL_MS,
            RECONNECT_SNAPSHOT_TTL_MS
        ));
        assert!(!reconnect_snapshot_usable(
            Some(&stamp),
            1001 + RECONNECT_SNAPSHOT_TTL_MS,
            RECONNECT_SNAPSHOT_TTL_MS
        ));
        assert!(!reconnect_snapshot_usable(
            None,
            0,
            RECONNECT_SNAPSHOT_TTL_MS
        ));
    }
}
