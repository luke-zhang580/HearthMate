//! 战棋经 [`Tracker`] 的生产路径（`constructed.rs` / `mod.rs` 的回合与首攻分支 →
//! `bg::tracker_bridge` 细口）回归。`bg::ops` 的单测走 `handle_game_event`，
//! 两条路径的回合 / 首攻状态机是分开写的，这里补一条整链路（CR-14）。

use std::sync::Arc;

use hm_core::cards_db::{BgMinionPool, CardData, CardPoolFormat, CardsDb, RelatedGroups};
use hm_core::events::PowerEvent;
use hm_core::tracker::Tracker;
use indexmap::IndexMap;

#[derive(Debug, Default)]
struct BgDb {
    by_id: IndexMap<String, CardData>,
}

impl CardsDb for BgDb {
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
    fn secrets_of_class(&self, _class: &str, _format: CardPoolFormat) -> Vec<CardData> {
        Vec::new()
    }
    fn collectible_pool(
        &self,
        _filter: &hm_core::rules::gen_pool::GenPoolFilter,
        _format: CardPoolFormat,
        _klass: Option<&str>,
    ) -> Vec<CardData> {
        Vec::new()
    }
    fn class_of(&self, _card_id: &str) -> Option<String> {
        None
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
        let mut buckets: IndexMap<i64, Vec<hm_core::cards_db::BgCard>> = IndexMap::new();
        for c in self.by_id.values().filter(|c| c.bg_pool) {
            if let Some(tier) = c.tech_level {
                buckets.entry(tier).or_default().push(c.to_bg_card());
            }
        }
        Arc::new(buckets)
    }
}

fn minion(id: &str) -> CardData {
    CardData {
        id: id.into(),
        dbf_id: 1,
        name: format!("卡{id}"),
        card_type: Some("MINION".into()),
        tech_level: Some(1),
        bg_pool: true,
        ..CardData::default()
    }
}

fn tracker() -> Tracker {
    let db = BgDb {
        by_id: [minion("BG_A")]
            .into_iter()
            .map(|c| (c.id.clone(), c))
            .collect(),
    };
    Tracker::new(Box::new(db))
        .with_bg(Box::new(hm_core::bg::BgOps::new()))
        .with_now(Box::new(|| 1_789_819_200_000))
}

fn zone(entity_id: i64, card_id: &str, from: &str, to: &str) -> PowerEvent {
    PowerEvent::Zone {
        entity_id,
        card_id: card_id.into(),
        controller: 1,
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
        card_type: Some("MINION".into()),
        identity_changed: None,
        synthesized_snapshot: None,
        secret_triggered_in_play: None,
    }
}

fn turn(turn: i64, current_player_id: i64) -> PowerEvent {
    PowerEvent::Turn {
        turn,
        current_player_id,
    }
}

fn attack() -> PowerEvent {
    PowerEvent::Attack {
        attacker_controller: 1,
        attacker_is_hero: false,
        target_controller: 2,
        target_is_hero: false,
        target_has_divine_shield: None,
    }
}

fn remaining(t: &mut Tracker) -> Option<i64> {
    t.bg_pool_vm().expect("战棋局有池").tiers[0].minions[0].remaining
}

/// CR-14：经生产路径打完一场战斗回到商店，卖出回补、三连净 3 份（余 12）。
#[test]
fn shop_after_combat_releases_pool_holding_through_tracker() {
    let mut t = tracker();
    t.feed_power_events(
        &[
            PowerEvent::GameStart {
                synthesized: None,
                reconnect: None,
                log_time: None,
            },
            PowerEvent::GameMeta {
                build_number: None,
                game_type: Some("GT_BATTLEGROUNDS".into()),
                format_type: None,
                scenario_id: None,
            },
            PowerEvent::LocalPlayer {
                player_id: 1,
                name: Some("Me#1".into()),
            },
            turn(1, 1),
            zone(50, "BG_A", "HAND", "PLAY"),
            zone(51, "BG_A", "HAND", "PLAY"),
            zone(52, "BG_A", "HAND", "PLAY"),
            turn(2, 2),
            attack(),
            turn(3, 1),
        ],
        false,
        true,
    );
    assert!(!t.bg.bg_in_combat, "回到商店");
    assert_eq!(remaining(&mut t), Some(12));
    // 卖掉一张
    t.feed_power_events(&[zone(52, "BG_A", "PLAY", "SETASIDE")], false, true);
    assert_eq!(remaining(&mut t), Some(13), "卖出回补");
    // 买回并三连：三张普通离场、金卡入手
    t.feed_power_events(
        &[
            zone(53, "BG_A", "SETASIDE", "HAND"),
            zone(50, "BG_A", "PLAY", "SETASIDE"),
            zone(51, "BG_A", "PLAY", "SETASIDE"),
            zone(53, "BG_A", "HAND", "SETASIDE"),
            zone(60, "BG_A_G", "SETASIDE", "HAND"),
        ],
        false,
        true,
    );
    assert_eq!(remaining(&mut t), Some(12), "三连守恒：金卡 3 份");
}

/// B3-07：真实日志里 `BACON_SUBSET_*` 挂在随从上（标记随从属于哪个子集），GameEntity 上没有，
/// 本局可用种族只有内存侧车给得出（HDT 同口径）。侧车种族要进随从池过滤，而不只是展示字段。
#[test]
fn memory_races_filter_pool_through_tracker() {
    let mut murloc = minion("BG_M");
    murloc.races = Some(vec!["MURLOC".into()]);
    let mut mech = minion("BG_K");
    mech.races = Some(vec!["MECHANICAL".into()]);
    let db = BgDb {
        by_id: [murloc, mech, minion("BG_N")]
            .into_iter()
            .map(|c| (c.id.clone(), c))
            .collect(),
    };
    let mut t = Tracker::new(Box::new(db))
        .with_bg(Box::new(hm_core::bg::BgOps::new()))
        .with_now(Box::new(|| 1_789_819_200_000));
    t.feed_power_events(
        &[
            PowerEvent::GameStart {
                synthesized: None,
                reconnect: None,
                log_time: None,
            },
            PowerEvent::GameMeta {
                build_number: None,
                game_type: Some("GT_BATTLEGROUNDS".into()),
                format_type: None,
                scenario_id: None,
            },
            PowerEvent::LocalPlayer {
                player_id: 1,
                name: Some("Me#1".into()),
            },
        ],
        false,
        true,
    );
    let ids = |t: &mut Tracker| -> Vec<String> {
        t.bg_pool_vm()
            .expect("池")
            .tiers
            .into_iter()
            .flat_map(|tier| tier.minions)
            .map(|m| m.card_id)
            .collect()
    };
    assert_eq!(ids(&mut t).len(), 3, "种族未知时不过滤");
    t.note_bg_memory_races(&["MECH".to_string(), "NOT_A_TRIBE".to_string()]);
    assert_eq!(
        ids(&mut t),
        vec!["BG_K", "BG_N"],
        "轮出的鱼人不列，中立恒保留"
    );
    assert_eq!(
        t.bg_vm().and_then(|vm| vm.available_races),
        Some(vec!["MECH".to_string()])
    );
}
