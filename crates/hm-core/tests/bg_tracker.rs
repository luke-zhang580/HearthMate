//! 战棋经 [`Tracker`] 的生产路径（`constructed.rs` / `mod.rs` 的回合与首攻分支 →
//! `tracker::bg_impl` 细口）回归。`bg::ops` 的领域测试同样经 Tracker 分派，
//! 本文件保留跨多事件的回合 / 首攻状态机整链路回归。

use hm_core::cards_db::CardData;
use hm_core::events::PowerEvent;
use hm_core::log::power::PowerLogParser;
use hm_core::test_support::scenario::{header, lines, parse};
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
    // 共用替身：战棋随从池按 `bg_pool` 标记与 techLevel 分桶
    let db = MapCardsDb {
        bg_pool: BgPoolRule::BgPoolFlag,
        ..MapCardsDb::from_cards([minion("BG_A")])
    };
    Tracker::new(Box::new(db))
        .with_bg(Box::new(hm_core::bg::BgOps::new()))
        .with_now(Box::new(|| 1_789_819_200_000))
}

/// 解析器开一局单人战棋（本地玩家 1）：`minions`（`eid:card:zone`）是我方随从，开局阶段建在
/// 各自的起始区，随后进 MAIN_READY。
fn bg_game(t: &mut Tracker, minions: &str) -> PowerLogParser {
    let mut p = PowerLogParser::new();
    let mut evs = header(&mut p);
    parse(&mut p, &mut evs, "Game", "GameType=GT_BATTLEGROUNDS");
    evs.extend([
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
    ]);
    t.feed_power_events(&evs, false, true);
    let mut text = String::new();
    for spec in minions.split_whitespace() {
        let f: Vec<_> = spec.split(':').collect();
        let [eid, card, zone] = f[..] else {
            panic!("minion {spec:?} is not eid:card:zone");
        };
        text += &format!("+{eid} {card}\n:t=M\n:p=1\n:z={zone}\n");
    }
    text += "@1 STEP=MAIN_READY";
    log(&mut p, t, &text);
    p
}

/// 场景行经解析器喂给 tracker（一批）。
fn log(p: &mut PowerLogParser, t: &mut Tracker, text: &str) {
    t.feed_power_events(&lines(p, text), false, true);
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
        has_redirect_target: None,
        attack_resolution: None,
        secret_action: None,
    }
}

fn remaining(t: &mut Tracker) -> Option<i64> {
    t.bg_pool_vm().expect("战棋局有池").tiers[0].minions[0].remaining
}

/// 经生产路径打完一场战斗回到商店，卖出回补、三连净 3 份（余 12）。
#[test]
fn shop_after_combat_releases_pool_holding_through_tracker() {
    let mut t = tracker();
    let mut p = bg_game(
        &mut t,
        "50:BG_A:HAND 51:BG_A:HAND 52:BG_A:HAND 53:BG_A:SETASIDE 60:BG_A_G:SETASIDE",
    );
    t.feed_power_events(&[turn(1, 1)], false, true);
    log(&mut p, &mut t, "@50 z=PLAY\n@51 z=PLAY\n@52 z=PLAY");
    t.feed_power_events(&[turn(2, 2), attack(), turn(3, 1)], false, true);
    assert!(!t.bg.bg_in_combat, "回到商店");
    assert_eq!(remaining(&mut t), Some(12));
    // 卖掉一张
    log(&mut p, &mut t, "@52 z=SETASIDE");
    assert_eq!(remaining(&mut t), Some(13), "卖出回补");
    // 买回并三连：三张普通离场、金卡入手
    log(
        &mut p,
        &mut t,
        "@53 z=HAND\n@50 z=SETASIDE\n@51 z=SETASIDE\n@53 z=SETASIDE\n@60 z=HAND",
    );
    assert_eq!(remaining(&mut t), Some(12), "三连守恒：金卡 3 份");
}

/// 真实日志里 `BACON_SUBSET_*` 挂在随从上（标记随从属于哪个子集），GameEntity 上没有，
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

/// [`bg_game`] 之后进第 1 个商店阶段。
fn start_bg(t: &mut Tracker, minions: &str) -> PowerLogParser {
    let p = bg_game(t, minions);
    t.feed_power_events(&[turn(1, 1)], false, true);
    p
}

fn triples_near(t: &mut Tracker) -> Vec<String> {
    t.bg_vm()
        .and_then(|vm| vm.triples_near)
        .unwrap_or_default()
        .into_iter()
        .map(|c| c.card_id)
        .collect()
}

/// 退役合成金标 battlegrounds-45cd7f6087fa 护的那条——卡库查不到的手牌随从（新卡 /
/// 卡库未就绪）靠日志 `CARDTYPE=MINION` 照样提示三连。改写后的 `bg::ops` 单测里所有卡都在假卡库里，
/// 这条分支（`known_minion` 且卡库无类型）没人护。经 Tracker 生产入口。
#[test]
fn triples_near_counts_unknown_hand_minions_by_log_cardtype() {
    let mut t = tracker();
    let mut p = start_bg(&mut t, "60:X_NEW:SETASIDE 61:X_NEW:SETASIDE");
    log(&mut p, &mut t, "@60 z=HAND\n@61 z=HAND");
    assert_eq!(triples_near(&mut t), vec!["X_NEW".to_owned()]);
}

/// 金卡 id（`_G` 后缀）不计三连——与 PREMIUM 标记是两条路，改写后的单测只测了后者。
#[test]
fn golden_card_ids_do_not_count_toward_triples() {
    let db = MapCardsDb {
        bg_pool: BgPoolRule::BgPoolFlag,
        ..MapCardsDb::from_cards([minion("BG_A"), minion("BG_A_G")])
    };
    let mut t = Tracker::new(Box::new(db))
        .with_bg(Box::new(hm_core::bg::BgOps::new()))
        .with_now(Box::new(|| 1_789_819_200_000));
    let mut p = start_bg(
        &mut t,
        "62:BG_A_G:SETASIDE 63:BG_A_G:SETASIDE 64:BG_A:SETASIDE 65:BG_A:SETASIDE",
    );
    log(&mut p, &mut t, "@62 z=HAND\n@63 z=HAND");
    assert!(triples_near(&mut t).is_empty(), "两张金卡不是差一张三连");
    // 反面：同样两张普通卡要提示（这条通路确实在工作）
    log(&mut p, &mut t, "@64 z=HAND\n@65 z=HAND");
    assert_eq!(triples_near(&mut t), vec!["BG_A".to_owned()]);
}

/// 血线只在 `TURN` 事件采样，最后一场战斗之后没有下一个 `TURN`——结算时补采一点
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
