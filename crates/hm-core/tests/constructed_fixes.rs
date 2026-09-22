//! 构筑追踪器的单点回归（2026-09-22 改进计划 §2.2 的 CR-10 / 13 / 47 / 48 / 49）。
//!
//! 每条先按旧行为写成红测，再修到绿；场景都用 [`PowerEvent`] 直接喂 [`Tracker`]，
//! 断言会话字段或 VM，出问题时能直接指到分支。

use hm_core::cards_db::{BgMinionPool, CardData, CardPoolFormat, CardsDb, RelatedGroups};
use hm_core::events::PowerEvent;
use hm_core::tracker::model::DeckEntry;
use hm_core::tracker::Tracker;
use hm_core::types::OppHandOrigin;
use indexmap::IndexMap;

#[derive(Debug, Default)]
struct TinyDb {
    by_id: IndexMap<String, CardData>,
}

impl CardsDb for TinyDb {
    fn get(&self, card_id: &str) -> Option<&CardData> {
        self.by_id.get(card_id)
    }
    fn get_by_alias(&self, card_id: &str) -> Option<&CardData> {
        self.by_id.get(card_id)
    }
    fn get_by_dbf(&self, dbf_id: i64) -> Option<&CardData> {
        self.by_id.values().find(|c| c.dbf_id == dbf_id)
    }
    fn related_groups_of(&self, _card_id: &str) -> RelatedGroups {
        RelatedGroups::default()
    }
    /// 奥秘池：卡库里所有带 SECRET 机制的牌（职业不分）。
    fn secrets_of_class(&self, _class: &str, _format: CardPoolFormat) -> Vec<CardData> {
        self.by_id
            .values()
            .filter(|c| c.has_mechanic("SECRET"))
            .cloned()
            .collect()
    }
    fn collectible_pool(
        &self,
        _filter: &hm_core::rules::gen_pool::GenPoolFilter,
        _format: CardPoolFormat,
        _klass: Option<&str>,
    ) -> Vec<CardData> {
        Vec::new()
    }
    fn class_of(&self, card_id: &str) -> Option<String> {
        self.by_id.get(card_id).and_then(|c| c.card_class.clone())
    }
    fn is_dark_gift(&self, _card_id: &str) -> bool {
        false
    }
    fn pool_looks_like_dark_gifts(&self, _ids: &[&str]) -> bool {
        false
    }
    fn special_pool_key(&self, _ids: &[&str]) -> Option<String> {
        None
    }
    fn is_standard_set(&self, _set: &str) -> bool {
        true
    }
    fn bg_minions_by_tier(&self) -> BgMinionPool {
        BgMinionPool::default()
    }
}

fn card(id: &str, dbf_id: i64, card_type: &str) -> CardData {
    CardData {
        id: id.into(),
        dbf_id,
        name: format!("卡{id}"),
        cost: 2,
        card_type: Some(card_type.into()),
        ..CardData::default()
    }
}

fn secret(id: &str, dbf_id: i64) -> CardData {
    CardData {
        mechanics: Some(vec!["SECRET".into()]),
        card_class: Some("MAGE".into()),
        ..card(id, dbf_id, "SPELL")
    }
}

fn tracker(cards: Vec<CardData>) -> Tracker {
    let db = TinyDb {
        by_id: cards.into_iter().map(|c| (c.id.clone(), c)).collect(),
    };
    Tracker::new(Box::new(db)).with_now(Box::new(|| 1_789_819_200_000))
}

fn zone(entity_id: i64, card_id: &str, controller: i64, from: &str, to: &str) -> PowerEvent {
    PowerEvent::Zone {
        entity_id,
        card_id: card_id.into(),
        controller,
        from: from.into(),
        to: to.into(),
        during_mulligan: false,
        being_played: false,
        setup_phase: false,
        premium: 0,
        creator_card_id: None,
        creator_dbf_id: None,
        from_controller: None,
        secret_triggered: None,
        dormant: None,
        deathrattle: None,
        reborn: None,
        card_type: None,
        identity_changed: None,
        synthesized_snapshot: None,
    }
}

/// 经 PLAY 块打出（`being_played`）。
fn played(entity_id: i64, card_id: &str, controller: i64, to: &str) -> PowerEvent {
    let mut ev = zone(entity_id, card_id, controller, "HAND", to);
    if let PowerEvent::Zone { being_played, .. } = &mut ev {
        *being_played = true;
    }
    ev
}

fn with_from_controller(mut ev: PowerEvent, from: i64) -> PowerEvent {
    if let PowerEvent::Zone {
        from_controller, ..
    } = &mut ev
    {
        *from_controller = Some(from);
    }
    ev
}

/// 开局到第 3 回合（我方回合），本地 = 1、对手 = 2。
fn started(cards: Vec<CardData>) -> Tracker {
    let mut t = tracker(cards);
    t.feed_power_events(
        &[
            PowerEvent::GameStart {
                synthesized: None,
                reconnect: None,
                log_time: None,
            },
            PowerEvent::LocalPlayer {
                player_id: 1,
                name: Some("Me#1".into()),
            },
            PowerEvent::Turn {
                turn: 3,
                current_player_id: 1,
            },
        ],
        false,
        true,
    );
    t
}

fn feed(t: &mut Tracker, evs: &[PowerEvent]) {
    t.feed_power_events(evs, false, true);
}

/// 对手导入了一副含 `card_id` ×2 的卡组。
fn import_opp_deck(t: &mut Tracker, dbf_id: i64) {
    t.cs.opp_deck_imported = true;
    t.cs.opp_dbf_by_card_id.clear();
    t.cs.opp_entries.insert(
        dbf_id,
        DeckEntry {
            dbf_id,
            initial: 2,
            remaining: 2,
            premium: None,
        },
    );
}

/* ─────────────── CR-47 ─────────────── */

/// CR-47：被效果从手牌拉上场（无 PLAY 块、`being_played=false`）不是「打出」。
#[test]
fn cr47_hand_to_play_without_play_block_is_not_a_play() {
    let mut t = started(vec![card("A", 11, "MINION")]);
    feed(
        &mut t,
        &[
            zone(10, "A", 1, "DECK", "HAND"),
            zone(10, "A", 1, "HAND", "PLAY"),
            zone(20, "A", 2, "DECK", "HAND"),
            zone(20, "A", 2, "HAND", "PLAY"),
        ],
    );
    assert_eq!(t.cs.my_played.get("A"), None, "我方被拉上场不计打出");
    assert_eq!(t.cs.opp_played.get("A"), None, "对手被拉上场不计打出");
    // 真打出照常计
    feed(
        &mut t,
        &[
            zone(11, "A", 1, "DECK", "HAND"),
            played(11, "A", 1, "PLAY"),
            zone(21, "A", 2, "DECK", "HAND"),
            played(21, "A", 2, "PLAY"),
        ],
    );
    assert_eq!(t.cs.my_played.get("A"), Some(&1));
    assert_eq!(t.cs.opp_played.get("A"), Some(&1));
}

/// CR-47：「获得」的牌被拉上场，也不计「打出非卡组牌」。
#[test]
fn cr47_pulled_gained_card_is_not_counted_as_not_in_deck_played() {
    let mut t = started(vec![card("A", 11, "MINION")]);
    feed(
        &mut t,
        &[
            zone(10, "A", 1, "SETASIDE", "HAND"),
            zone(10, "A", 1, "HAND", "PLAY"),
        ],
    );
    assert_eq!(t.cs.my_not_in_deck_played, 0);
}
