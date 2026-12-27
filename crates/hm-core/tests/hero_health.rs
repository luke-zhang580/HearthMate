//! 英雄生命上限跟踪：吸取上限、治疗、护甲、换英雄与战棋边界。
use hm_core::{events::PowerEvent, test_support::MapCardsDb, tracker::Tracker};

fn vital(entity_id: i64, controller: i64, tag: &str, value: i64) -> PowerEvent {
    PowerEvent::EntityTag {
        pending_one_mana_cancelled: false,
        pending_two_mana_cancelled: false,
        cached_cost: false,
        whispers_cost_blocks: Vec::new(),
        entity_id,
        controller,
        card_id: format!("HERO_{controller}"),
        tag: tag.into(),
        value,
        card_type: Some("HERO".into()),
        zone: Some("PLAY".into()),
    }
}

#[test]
fn maximum_health_tracks_stolen_health_separately_from_damage_and_armor() {
    let mut t = Tracker::new(Box::new(MapCardsDb::default()));
    t.feed_power_events(
        &[
            PowerEvent::GameStart {
                synthesized: None,
                reconnect: None,
                log_time: None,
            },
            PowerEvent::LocalPlayer {
                player_id: 1,
                name: None,
            },
            PowerEvent::Hero {
                player_id: 1,
                hero_card_id: "HERO_09aa".into(),
                card_class: Some("PRIEST".into()),
            },
            PowerEvent::Hero {
                player_id: 2,
                hero_card_id: "HERO_11s_Scarlet_hls".into(),
                card_class: Some("DEATHKNIGHT".into()),
            },
            vital(58, 1, "DAMAGE", 7),
        ],
        false,
        true,
    );
    assert_eq!(
        t.game_vm().my_hero_max_hp,
        None,
        "没有 HEALTH 时不猜默认上限"
    );
    t.feed_power_events(
        &[vital(58, 1, "HEALTH", 40), vital(60, 2, "HEALTH", 30)],
        false,
        true,
    );
    let g = t.game_vm();
    assert_eq!((g.my_hero_hp, g.my_hero_max_hp), (Some(33), Some(40)));

    // 2026-10-31 真实对局中，生命上限由 40 降至 32，死亡骑士一侧增至 45。
    t.feed_power_events(
        &[
            vital(58, 1, "HEALTH", 32),
            vital(60, 2, "HEALTH", 45),
            vital(58, 1, "ARMOR", 5),
        ],
        false,
        true,
    );
    let g = t.game_vm();
    assert_eq!(
        (g.my_hero_hp, g.my_hero_max_hp, g.my_hero_armor),
        (Some(25), Some(32), Some(5))
    );
    assert_eq!((g.opp_hero_hp, g.opp_hero_max_hp), (Some(45), Some(45)));
    t.feed_power_events(
        &[vital(58, 1, "DAMAGE", 0), vital(58, 1, "HEALTH", 33)],
        false,
        true,
    );
    let g = t.game_vm();
    assert_eq!((g.my_hero_hp, g.my_hero_max_hp), (Some(33), Some(33)));
    let json = serde_json::to_value(g).expect("序列化对局状态");
    assert_eq!(json["myHeroMaxHp"], 33);
    assert_eq!(json["oppHeroMaxHp"], 45);

    t.feed_power_events(&[vital(99, 1, "HEALTH", 30)], false, true);
    let g = t.game_vm();
    assert_eq!(
        (g.my_hero_max_hp, g.my_hero_armor),
        (Some(30), None),
        "换英雄后等待实际护甲标签"
    );
    t.bg.bg_mode = true;
    let g = t.game_vm();
    assert_eq!(
        (g.my_hero_max_hp, g.opp_hero_max_hp),
        (None, None),
        "战棋不透出构筑生命上限"
    );
}
