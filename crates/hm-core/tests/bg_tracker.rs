//! 战棋经 [`Tracker`] 的生产路径（`constructed.rs` / `mod.rs` 的回合与首攻分支 →
//! `bg::tracker_bridge` 细口）回归。`bg::ops` 的单测走 `handle_game_event`，
//! 两条路径的回合 / 首攻状态机是分开写的，这里补一条整链路（CR-14）。

use hm_core::cards_db::CardData;
use hm_core::events::PowerEvent;
use hm_core::test_support::{BgPoolRule, MapCardsDb};
use hm_core::tracker::Tracker;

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
    // 共用替身（C3-14）：战棋随从池按 `bg_pool` 标记与 techLevel 分桶
    let db = MapCardsDb {
        bg_pool: BgPoolRule::BgPoolFlag,
        ..MapCardsDb::from_cards([minion("BG_A")])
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
        block_ctx: None,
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
    let db = MapCardsDb {
        bg_pool: BgPoolRule::BgPoolFlag,
        ..MapCardsDb::from_cards([murloc, mech, minion("BG_N")])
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

/// 开一局单人战棋、认领本地玩家、进第 1 个商店阶段。
fn start_bg(t: &mut Tracker) {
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
        ],
        false,
        true,
    );
}

fn triples_near(t: &mut Tracker) -> Vec<String> {
    t.bg_vm()
        .and_then(|vm| vm.triples_near)
        .unwrap_or_default()
        .into_iter()
        .map(|c| c.card_id)
        .collect()
}

/// IR-B-11：退役合成金标 battlegrounds-45cd7f6087fa 护的那条——卡库查不到的手牌随从（新卡 /
/// 卡库未就绪）靠日志 `CARDTYPE=MINION` 照样提示三连。改写后的 `bg::ops` 单测里所有卡都在假卡库里，
/// 这条分支（`known_minion` 且卡库无类型）没人护。经 Tracker 生产入口。
#[test]
fn triples_near_counts_unknown_hand_minions_by_log_cardtype() {
    let mut t = tracker();
    start_bg(&mut t);
    t.feed_power_events(
        &[
            zone(60, "X_NEW", "SETASIDE", "HAND"),
            zone(61, "X_NEW", "SETASIDE", "HAND"),
        ],
        false,
        true,
    );
    assert_eq!(triples_near(&mut t), vec!["X_NEW".to_owned()]);
}

/// IR-B-11：金卡 id（`_G` 后缀）不计三连——与 PREMIUM 标记是两条路，改写后的单测只测了后者。
#[test]
fn golden_card_ids_do_not_count_toward_triples() {
    let db = MapCardsDb {
        bg_pool: BgPoolRule::BgPoolFlag,
        ..MapCardsDb::from_cards([minion("BG_A"), minion("BG_A_G")])
    };
    let mut t = Tracker::new(Box::new(db))
        .with_bg(Box::new(hm_core::bg::BgOps::new()))
        .with_now(Box::new(|| 1_789_819_200_000));
    start_bg(&mut t);
    t.feed_power_events(
        &[
            zone(62, "BG_A_G", "SETASIDE", "HAND"),
            zone(63, "BG_A_G", "SETASIDE", "HAND"),
        ],
        false,
        true,
    );
    assert!(triples_near(&mut t).is_empty(), "两张金卡不是差一张三连");
    // 反面：同样两张普通卡要提示（这条通路确实在工作）
    t.feed_power_events(
        &[
            zone(64, "BG_A", "SETASIDE", "HAND"),
            zone(65, "BG_A", "SETASIDE", "HAND"),
        ],
        false,
        true,
    );
    assert_eq!(triples_near(&mut t), vec!["BG_A".to_owned()]);
}

/// IR2-I2-05：血线只在 `TURN` 事件采样，最后一场战斗之后没有下一个 `TURN`——结算时补采一点
/// （同一轮就地覆盖末点），出局时曲线末点与英雄表一致是 0 血，而不是停在开战前的血量。
#[test]
fn hp_curve_takes_a_final_sample_at_game_over() {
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
        ],
        false,
        true,
    );
    let hero = |eid: i64, pid: i64| hm_core::bg::BgHeroEntry {
        entity_id: eid,
        player_id: pid,
        hero_card_id: format!("TB_BaconShop_HERO_{eid}"),
        health: 30,
        health_known: true,
        ..hm_core::bg::BgHeroEntry::default()
    };
    t.bg.heroes_bg.insert(10, hero(10, 1));
    t.bg.heroes_bg.insert(11, hero(11, 2));
    t.bg.bg_player_hero.insert(1, 10);
    t.bg.bg_player_hero.insert(2, 11);
    t.bg.bg_next_opp_pid = 2;
    // 第 2 轮战斗开始：采到开战前的血量
    t.feed_power_events(&[turn(4, 1)], false, true);
    let before: Vec<(i64, i64, Option<i64>)> =
        t.bg.bg_hp_curve
            .iter()
            .map(|p| (p.turn, p.mine, p.opp))
            .collect();
    assert_eq!(
        before.last(),
        Some(&(4, 30, Some(30))),
        "前置：开战前的一点"
    );
    // 这一场战斗我方出局，随后直接结算（没有下一个 TURN）
    t.bg.heroes_bg.get_mut(&10).expect("我方英雄").damage = 30;
    t.feed_power_events(
        &[PowerEvent::GameOver {
            result: "LOST".into(),
            turns: 4,
            my_name: None,
            opp_name: None,
            local_resolved: true,
            log_time: None,
            spectated: None,
        }],
        false,
        true,
    );
    let after: Vec<(i64, i64, Option<i64>)> =
        t.bg.bg_hp_curve
            .iter()
            .map(|p| (p.turn, p.mine, p.opp))
            .collect();
    assert_eq!(after.len(), before.len(), "同一轮就地覆盖，不另起一点");
    assert_eq!(after.last(), Some(&(4, 0, Some(30))), "终局一点：我方 0 血");
}
