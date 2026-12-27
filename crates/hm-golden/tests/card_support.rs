//! 全卡支持的集中行为回归（单文件；自设体积上限由本文件的 `size_budget` 用例核对）。

#![cfg(test)]

use hm_contract::types::{
    EffectKind,
    MatchSide::{Me, Opp},
};
use hm_core::test_support::scenario::*;
use hm_core::{
    events::PowerEvent as E,
    log::power::PowerLogParser as P,
    rules::RuleSet,
    tracker::{reconnect as rec, Tracker},
};
use hm_data::cards::db::PAST_SETS_BUILD;
use hm_golden::{load_rules as rules, repo_json as fixture_json, repo_root};
use serde_json as json;
macro_rules! eq {
    ($a:expr => $b:expr $(, $($msg:tt)*)?) => { assert_eq!($a, $b $(, $($msg)*)?) };
}

macro_rules! rows { ($($row:expr);* $(;)?) => { [$($row),*] }; }

fn own_source() -> String {
    let src = std::fs::read(repo_root().join(file!())).unwrap();
    String::from_utf8(src).unwrap().replace('\r', "")
}

/// Self-imposed budget: 128 KiB (`card-support-questions.md` Q15, ROADMAP §3.14), bytes without `\r`.
#[test]
fn size_budget() {
    let len = own_source().len();
    assert!(len <= 131_072, "{len} B (without CR) > 131072 B");
}

/// `min-tests` counts `#[test]` functions, not matrix rows: each `table!` keeps
/// at least the rows it had when the floor was last raised.
#[test]
fn matrix_case_floor() {
    let src = own_source();
    let rows: Vec<usize> = src
        .split("table!(\n")
        .skip(1)
        .map(|t| t[..t.find("\"\n    );").unwrap()].lines().count())
        .collect();
    assert!(
        rows.len() == 4 && rows.iter().zip(FLOOR).all(|(n, f)| *n >= f),
        "{rows:?} < {FLOOR:?}"
    );
}
const FLOOR: [usize; 4] = [140, 16, 134, 4];

fn prod() -> Tracker {
    let db = hm_golden::cards_fixture::bundled_production_db();
    ready(Tracker::new(Box::new(db)).with_rules(rules()))
}

#[test]
fn bundled_event_faces_resolve_with_their_reviewed_flags() {
    use hm_core::CardsDb as _;
    let db = hm_golden::cards_fixture::bundled_production_db();
    for (id, dbf, class) in [
        ("BE_EVENT_104", 132_666, "PALADIN"),
        ("BE_EVENT_105", 132_665, "MAGE"),
        ("BE_EVENT_106", 132_663, "DRUID"),
        ("BE_EVENT_107", 132_533, "WARRIOR"),
        ("BE_EVENT_108", 132_536, "ROGUE"),
    ] {
        let card = db.get_by_dbf(dbf).expect(id);
        eq!(card.id.as_str() => id);
        eq!(card.card_class.as_deref() => Some(class));
        eq!(card.set.as_deref() => Some("EVENT"));
        assert!(card.is_deck_eligible(), "{id}");
        eq!(card.has_mechanic("DONT_PICK_FROM_SUBSETS") => id == "BE_EVENT_106");
    }
    let discovery = db.highlight_tags("BE_EVENT_104").expect("exact 37.2 tags");
    assert!(discovery.iter().any(|tag| tag == "REF_DISCOVER"));
}

#[test]
fn weapon_durability_uses_the_printed_value_but_preserves_live_zero() {
    let mut tracker = prod();
    let mut p = P::new();
    tracker.feed_power_events(&ranked_header(&mut p), false, true);
    // HSJSON 用 health 表示炽炎战斧的印刷耐久，durability 字段为 0。
    log(&mut p, &mut tracker, "+20 CS2_106\n:p=1\n:t=WEAPON\n:z=HAND\n:ATK=3\n:DURABILITY=2\n@1 STEP=MAIN_ACTION\n@1 TURN=4");
    let delta = |t: &Tracker| {
        t.deck_vm()
            .unwrap()
            .hand
            .unwrap()
            .iter()
            .find(|c| c.entity_id == 20)
            .unwrap()
            .stat_change
    };
    assert_eq!(delta(&tracker), None);
    log(&mut p, &mut tracker, "@20 DURABILITY=3");
    assert_eq!(delta(&tracker), Some([0, 1]));
    log(&mut p, &mut tracker, "@20 DURABILITY=0");
    assert_eq!(delta(&tracker), Some([0, -2]));
}

#[test]
fn soot_spewer_requires_another_friendly_mech_at_that_play() {
    let mut t = prod();
    for (source, build, ally, active) in [
        ("GVG_123", 183_433, "friendly", false),
        ("GVG_123", 0, "friendly", false),
        ("GVG_123", 183_876, "friendly", true),
        ("GVG_123", PAST_SETS_BUILD, "none", false),
        ("GVG_123", PAST_SETS_BUILD, "enemy", false),
        ("WON_033", PAST_SETS_BUILD, "dormant", false),
        ("WON_033", PAST_SETS_BUILD, "dying", false),
        ("WON_033", PAST_SETS_BUILD, "friendly", true),
    ] {
        let mut p = P::new();
        let mut events = ranked_header(&mut p);
        events.push(E::GameMeta {
            build_number: (build > 0).then_some(build),
            game_type: Some("GT_RANKED".into()),
            format_type: Some("FT_WILD".into()),
            scenario_id: None,
        });
        t.feed_power_events(&events, false, true);
        let setup = match ally {
            "friendly" => "+79 GVG_002\n:t=M\n:p=2\n:z=PLAY\n",
            "enemy" => "+79 GVG_002\n:t=M\n:p=1\n:z=PLAY\n",
            "dormant" => "+79 GVG_002\n:t=M\n:p=2\n:z=PLAY\n@79 DORMANT=1\n",
            "dying" => "+79 GVG_002\n:t=M\n:p=2\n:z=PLAY\n@79 HEALTH=3\n@79 DAMAGE=3\n",
            _ => "",
        };
        power(&mut p, &mut t, &format!(
            "+5 HERO_08\n:t=H\n:p=2\n:z=PLAY\n@3 HERO_ENTITY=5\n@1 STEP=MAIN_READY\n@1 TURN=4\n@3 CURRENT_PLAYER=1\n\
             {setup}+80 {source}\n:p=2\n:t=M\n:z=HAND\n>PLAY 80 0\n@80 z=PLAY\n>POWER 80 0\n\
             +90\n:p=2\n:CREATOR=80\n:z=HAND\n.\n.\n@1 STEP=MAIN_ACTION"
        ), 1);
        let row = |t: &Tracker| t.opponent_row_details(source, Some(&ctx(Opp, None)));
        let slot = |t: &Tracker| {
            t.opp_vm()
                .hand
                .into_iter()
                .find(|c| c.entity_id == 90)
                .unwrap()
        };
        assert_eq!(
            slot(&t).live_creator_pool == Some(true),
            active,
            "hand {build} {ally}"
        );
        assert_eq!(row(&t).dynamic.is_some(), active, "row {build} {ally}");
        let change = if active {
            "@79 z=GRAVEYARD"
        } else {
            "+82 GVG_002\n:t=M\n:p=2\n:z=PLAY"
        };
        log(&mut p, &mut t, &format!("{change}\n@1 STEP=MAIN_ACTION"));
        let detail = t.card_related_context(source, Some(&ctx(Opp, Some(90))));
        assert_eq!(detail.dynamic.is_some(), active, "changed {build} {ally}");
        assert_eq!(row(&t).dynamic.is_some(), active, "history {build} {ally}");
        log(
            &mut p,
            &mut t,
            "~90 CS2_029\n:p=2\n:t=S\n:CREATOR=80\n:z=HAND\n@1 STEP=MAIN_ACTION",
        );
        let history = row(&t);
        assert_eq!(
            history.played_reveals.len(),
            usize::from(active),
            "result {build} {ally}"
        );
        if active {
            assert_eq!(history.played_reveals[0].card_id, "CS2_029");
        }
        // 同一印次的第二次打出不能借用第一次的场面。两个装置也是不同的机械实体。
        if build == PAST_SETS_BUILD && ally == "none" {
            log(
                &mut p,
                &mut t,
                &format!(
                    "@82 z=GRAVEYARD\n+83 {source}\n:p=2\n:t=M\n:z=HAND\n>PLAY 83 0\n@83 z=PLAY\n\
                 >POWER 83 0\n@80 z=GRAVEYARD\n\
                 +91 CS2_029\n:p=2\n:t=S\n:CREATOR=83\n:z=HAND\n\
                 +92 CS2_028\n:p=2\n:t=S\n:CREATOR=83\n:z=HAND\n.\n.\n@1 STEP=MAIN_ACTION"
                ),
            );
            let next = row(&t);
            assert!(next.dynamic.is_some());
            assert_eq!(next.played_reveals.len(), 1);
            assert_eq!(next.played_reveals[0].card_id, "CS2_029");
            assert!(next.earlier_play_reveals.is_empty());
        }
    }
}

#[test]
fn public_gifts_discount_only_the_casters_copy_after_the_relevant_patch() {
    let mut t = prod();
    for (build, source, kind, gift, printed, reduced) in [
        (183_433, "AT_007", "M", "CS2_029", 4, 4),
        (183_876, "AT_007", "M", "CS2_029", 4, 2),
        (PAST_SETS_BUILD, "WON_344", "M", "CS2_029", 4, 2),
        (PAST_SETS_BUILD, "TID_715", "S", "TID_712", 10, 8),
    ] {
        let mut p = P::new();
        let mut events = ranked_header(&mut p);
        events.push(E::GameMeta {
            build_number: Some(build),
            game_type: Some("GT_RANKED".into()),
            format_type: Some("FT_WILD".into()),
            scenario_id: None,
        });
        t.feed_power_events(&events, false, true);
        log(
            &mut p,
            &mut t,
            &format!(
                "@1 STEP=MAIN_READY\n@1 TURN=4\n@3 CURRENT_PLAYER=1\n\
             +80 {source}\n:p=2\n:t={kind}\n:z=HAND\n>PLAY 80 0\n@80 z=PLAY\n>POWER 80 0\n\
             +90 {gift}\n:p=2\n:CREATOR=80\n:z=HAND\n.\n.\n\
             @1 TURN=5\n@3 CURRENT_PLAYER=0\n@2 CURRENT_PLAYER=1\n\
             +81 {source}\n:p=1\n:t={kind}\n:z=HAND\n>PLAY 81 0\n@81 z=PLAY\n>POWER 81 0\n\
             +91 {gift}\n:p=2\n:CREATOR=81\n:z=HAND\n.\n.\n@1 STEP=MAIN_ACTION"
            ),
        );
        let hand = t.opp_vm().hand;
        for (entity, cost) in [(90, reduced), (91, printed)] {
            let slot = hand.iter().find(|c| c.entity_id == entity).unwrap();
            assert_eq!(slot.visible_cost(), Some(cost), "{source} {build} {entity}");
        }
    }
}

#[test]
fn planted_evidence_discounts_only_the_selected_spell_on_its_discovery_turn() {
    let mut t = prod();
    for source in ["REV_313", "CORE_REV_313"] {
        for public in [true, false] {
            let mut p = P::new();
            let mut events = ranked_header(&mut p);
            events.push(E::GameMeta {
                build_number: Some(PAST_SETS_BUILD),
                game_type: Some("GT_UNDERGROUND_ARENA".into()),
                format_type: None,
                scenario_id: None,
            });
            t.feed_power_events(&events, false, true);
            let face = if public { " CATA_134" } else { "" };
            log(&mut p, &mut t, &format!(
                "+5 HERO_06\n:p=2\n:t=H\n:z=PLAY\n@3 HERO_ENTITY=5\n@1 STEP=MAIN_READY\n@1 TURN=4\n@3 CURRENT_PLAYER=1\n\
                 +80 {source}\n:t=S\n:p=2\n:z=HAND\n+81 {source}\n:t=S\n:p=2\n:z=HAND\n\
                 >PLAY 80 0\n@80 z=PLAY\n>POWER 80 0\n\
                 +96{face}\n:p=2\n:CREATOR=80\n:z=SETASIDE\n@96 z=HAND\n\
                 +97\n:p=2\n:CREATOR=80\n:z=HAND\n@97 DISPLAYED_CREATOR=81\n.\n@80 z=GRAVEYARD\n.\n@1 STEP=MAIN_ACTION"
            ));
            let slot = |t: &Tracker, id| {
                t.opp_vm()
                    .hand
                    .into_iter()
                    .find(|c| c.entity_id == id)
                    .unwrap()
            };
            assert_eq!(slot(&t, 97).cost_delta, None);
            assert_eq!(
                slot(&t, 96).cost_delta,
                Some(-2),
                "{source} public={public}"
            );
            if !public {
                assert!(slot(&t, 96).card_id.is_none());
                let pool = t
                    .card_related_context(source, Some(&ctx(Opp, Some(96))))
                    .dynamic
                    .unwrap();
                assert_eq!(
                    pool.title_key.as_deref(),
                    Some("pop.spellsDiscountedOnDiscoveryTurn")
                );
                log(
                    &mut p,
                    &mut t,
                    "~96 CATA_134\n:p=2\n:t=S\n:CREATOR=80\n:z=HAND\n@1 STEP=MAIN_ACTION",
                );
            }
            assert_eq!(slot(&t, 96).visible_cost(), Some(2));
            if public {
                // dryscale 的旧版荒林怪圈实际为 3 → 1 费。显式费用优先，不能再按现版 4 费推导。
                log(&mut p, &mut t, "@96 COST=1\n@1 STEP=MAIN_ACTION");
                assert_eq!(slot(&t, 96).visible_cost(), Some(1));
            }
            log(&mut p, &mut t, "@1 TURN=5\n@1 STEP=MAIN_READY");
            assert_eq!(slot(&t, 96).cost_delta, None);
            if !public {
                assert_eq!(slot(&t, 96).visible_cost(), Some(4));
            }
        }
    }
}

#[test]
fn imposter_roll_keeps_its_public_effect_without_exposing_the_private_face() {
    let mut t = prod();
    for (source, form, cost, label, title) in [
        (
            "WON_026",
            "WON_025",
            3,
            "overlay.poisonousHandMinion",
            "pop.currentHandPoisonous",
        ),
        (
            "WON_039",
            "EX1_045",
            2,
            "overlay.spellDamageHandMinion",
            "pop.currentHandSpellDamage",
        ),
        (
            "WON_077",
            "CS2_182",
            4,
            "overlay.stealthHandMinion",
            "pop.currentHandStealth",
        ),
    ] {
        let mut p = P::new();
        let mut events = ranked_header(&mut p);
        events.push(E::GameMeta {
            build_number: Some(PAST_SETS_BUILD),
            game_type: Some("GT_RANKED".into()),
            format_type: Some("FT_WILD".into()),
            scenario_id: None,
        });
        t.feed_power_events(&events, false, true);
        log(&mut p, &mut t, &format!(
            "+5 HERO_09\n:t=H\n:p=2\n:z=PLAY\n@3 HERO_ENTITY=5\n@1 STEP=MAIN_READY\n@1 TURN=4\n@3 CURRENT_PLAYER=1\n\
             +70 {source}\n:p=2\n:t=M\n:z=HAND\n+71\n:p=2\n:z=HAND\n\
             +81 {source}e2\n:p=2\n:t=ENCHANTMENT\n:ATTACHED=71\n:z=PLAY\n\
             @1 STEP=MAIN_START_TRIGGERS\n>TRIGGER 70 0\n!70 {form}\n:t=M\n:z=HAND\n.\n@1 STEP=MAIN_ACTION"
        ));
        let slot = |t: &Tracker, eid| {
            t.opp_vm()
                .hand
                .into_iter()
                .find(|c| c.entity_id == eid)
                .unwrap()
        };
        // e2 只提供关键词，不能单独证明相邻的手牌也变过形。
        let other = slot(&t, 71);
        assert_eq!(
            (other.hidden_name_key, other.transformed_printed_cost),
            (None, None)
        );
        let hidden = slot(&t, 70);
        assert!(hidden.card_id.is_none() && hidden.name.is_none());
        assert_eq!(hidden.shifting_source_card_id.as_deref(), Some(source));
        assert_eq!(hidden.hidden_name_key.as_deref(), Some(label), "{source}");
        assert_eq!(hidden.transformed_printed_cost, Some(cost));
        assert_eq!(hidden.live_creator_pool, Some(true));
        let detail = t.card_related_context(source, Some(&ctx(Opp, Some(70))));
        assert!(detail.entity_pool_confirmed);
        let pool = detail.dynamic.unwrap();
        assert_eq!(pool.title_key.as_deref(), Some(title));
        assert!(pool.cards.iter().all(|c| c.cost == cost));
        log(
            &mut p,
            &mut t,
            "+82 OG_123e\n:p=2\n:t=ENCHANTMENT\n:ATTACHED=70\n:z=PLAY\n@1 STEP=MAIN_ACTION",
        );
        let conflict = slot(&t, 70);
        assert!(conflict.shifting_source_card_id.is_none());
        assert!(conflict.hidden_name_key.is_none() && conflict.transformed_printed_cost.is_none());
        log(&mut p, &mut t, "@82 z=GRAVEYARD\n@1 STEP=MAIN_ACTION");
        assert_eq!(slot(&t, 70).hidden_name_key.as_deref(), Some(label));
        log(
            &mut p,
            &mut t,
            &format!("~70 {form}\n:t=M\n:z=HAND\n@1 STEP=MAIN_ACTION"),
        );
        let revealed = slot(&t, 70);
        assert_eq!(revealed.card_id.as_deref(), Some(form));
        // 狂野候选按牌名归并重印。公开实体仍须保留上面核对的准确卡号。
        let candidate = pool
            .cards
            .iter()
            .find(|c| Some(&c.name) == revealed.name.as_ref())
            .expect(form);
        assert_eq!(
            candidate.card_id,
            if form == "WON_025" { "AT_063t" } else { form }
        );
        assert_eq!(
            (revealed.hidden_name_key, revealed.transformed_printed_cost),
            (None, None)
        );
    }
}

#[test]
fn nellie_prices_only_the_crew_generated_by_the_ship_in_each_format() {
    for locale in ["zhCN", "enUS"] {
        let path = repo_root().join(format!("data/cards-snapshot-{locale}.json.gz"));
        let cache = tempfile::tempdir().unwrap();
        let db = hm_golden::cards_fixture::production_snapshot_db(&path, cache.path()).unwrap();
        let mut t = ready(Tracker::new(Box::new(db)).with_rules(rules()));
        for (game, format) in [
            ("GT_RANKED", Some("FT_STANDARD")),
            ("GT_RANKED", Some("FT_WILD")),
            ("GT_ARENA", None),
            ("GT_UNDERGROUND_ARENA", None),
        ] {
            let mut p = P::new();
            let mut events = ranked_header(&mut p);
            events.push(E::GameMeta {
                build_number: Some(PAST_SETS_BUILD),
                game_type: Some(game.into()),
                format_type: format.map(str::to_owned),
                scenario_id: None,
            });
            events.push(E::Hero {
                player_id: 2,
                hero_card_id: "HERO_01".into(),
                card_class: Some("WARRIOR".into()),
            });
            t.feed_power_events(&events, false, true);
            // 从生产候选取三张不同的牌模拟亡语。这里不推断实战中的三次发现。
            let options = t
                .card_related_context("TSC_660", Some(&ctx(Opp, None)))
                .dynamic
                .unwrap();
            assert!(options.cards.iter().all(|c| c.generation_cost.is_none()));
            let crew: Vec<_> = options
                .cards
                .iter()
                .filter(|c| c.cost > 1)
                .take(3)
                .collect();
            assert_eq!(crew.len(), 3, "{locale} {game} {format:?}");
            log(&mut p, &mut t,
                "@1 STEP=MAIN_READY\n@1 TURN=4\n@3 CURRENT_PLAYER=1\n\
                 +80 TSC_660\n:p=2\n:t=M\n:z=HAND\n>PLAY 80 0\n@80 z=PLAY\n\
                 +81 TSC_660t\n:p=2\n:t=M\n:CREATOR=80\n:z=PLAY\n.\n@81 z=GRAVEYARD\n\
                 BLOCK_START BlockType=TRIGGER Entity=81 EffectCardId= EffectIndex=0 Target=0 TriggerKeyword=217\n\
                 +90\n:p=2\n:CREATOR=81\n:z=HAND\n+91\n:p=2\n:CREATOR=81\n:z=HAND\n\
                 +92\n:p=2\n:CREATOR=81\n:z=HAND\n.\n@1 STEP=MAIN_ACTION");
            let pool = t
                .card_related_context("TSC_660t", Some(&ctx(Opp, Some(90))))
                .dynamic
                .unwrap();
            assert_eq!(pool.cards.len(), options.cards.len());
            assert!(pool
                .cards
                .iter()
                .all(|c| c.generation_cost == Some(1) && c.generation_discount.is_none()));
            let hidden = t.opp_vm().hand;
            for (i, face) in crew.iter().enumerate() {
                let eid = 90 + i as i64;
                let row = hidden.iter().find(|c| c.entity_id == eid).unwrap();
                assert_eq!((row.card_id.as_ref(), row.generation_cost), (None, Some(1)));
                log(
                    &mut p,
                    &mut t,
                    &format!("~{eid} {}\n:p=2\n:t=M\n:CREATOR=81\n:z=HAND", face.card_id),
                );
            }
            let details = t.opponent_row_details("TSC_660t", Some(&ctx(Opp, None)));
            assert_eq!(details.trigger_reveals.len(), 3);
            for face in crew {
                let result = details
                    .trigger_reveals
                    .iter()
                    .find(|c| c.card_id == face.card_id)
                    .unwrap();
                assert_eq!((result.cost, result.generation_cost), (face.cost, Some(1)));
            }
        }
    }
}

#[test]
fn mage_studies_and_alter_time_use_the_reviewed_bilingual_pools() {
    for locale in ["zhCN", "enUS"] {
        let path = repo_root().join(format!("data/cards-snapshot-{locale}.json.gz"));
        let cache = tempfile::tempdir().unwrap();
        let db = hm_golden::cards_fixture::production_snapshot_db(&path, cache.path()).unwrap();
        for (id, cost) in [("BE_009", 10), ("TIME_713", 6), ("BE_EVENT_106", 5)] {
            assert_eq!(db.get(id).unwrap().cost, cost, "{locale} {id}");
        }
        assert_eq!(db.get("BE_349t").unwrap().health, Some(1));
        assert!(db.get("JAIL_734").unwrap().has_mechanic("TAUNT"));
        let mut t = ready(Tracker::new(Box::new(db)).with_rules(rules()));
        for (game, format, count, sif) in [
            ("GT_RANKED", Some("FT_STANDARD"), 4, false),
            ("GT_RANKED", Some("FT_WILD"), 36, true),
            ("GT_ARENA", None, 4, true),
            ("GT_UNDERGROUND_ARENA", None, 4, true),
        ] {
            let mut p = P::new();
            let mut events = ranked_header(&mut p);
            events.push(E::GameMeta {
                build_number: Some(PAST_SETS_BUILD),
                game_type: Some(game.into()),
                format_type: format.map(str::to_owned),
                scenario_id: None,
            });
            events.push(E::Hero {
                player_id: 1,
                hero_card_id: "HERO_08".into(),
                card_class: Some("MAGE".into()),
            });
            t.feed_power_events(&events, false, true);
            let studies = t.dynamic_related("SCH_270").unwrap().cards;
            assert_eq!(studies.len(), count, "{locale} {game} {format:?}");
            assert_eq!(studies.iter().any(|c| c.card_id == "TTN_071"), sif);
            let past = t.dynamic_related("TIME_857").unwrap().cards;
            assert_eq!(past.len(), 52, "{locale} {game} {format:?}");
            if format == Some("FT_STANDARD") {
                // HearthSim hdt-tests 662b364，四局中的法师选项。含后来才公开的实选实体，
                // 不把它们当作选择时可见的牌，也不猜未公开的实体 107。
                for id in "AT_004 AT_005 AV_212 BOT_101 BOT_257 BOT_453 BT_002 BT_006 BT_021 \
                           CFM_620 CFM_623 DAL_177 DAL_608 DED_517 ETC_205 ETC_532 EX1_180 \
                           EX1_277 EX1_294 FP1_018 GDB_133 MIS_107 NX2_001 OG_090 RLK_544 \
                           SCH_235 SCH_353 TID_708 TTN_085 ULD_726 UNG_024 UNG_941 WW_425 YOP_019"
                    .split_whitespace()
                {
                    assert!(past.iter().any(|c| c.card_id == id), "{locale} {id}");
                }
            }
            for id in ["SCH_270", "CFM_620", "BT_003"] {
                assert!(past.iter().any(|c| c.card_id == id), "{locale} {game} {id}");
            }
            if game == "GT_UNDERGROUND_ARENA" {
                check_alter_time_second_choice(&mut t, &mut p);
            }
        }
        check_alter_time_off_class(&mut t);
    }
}

// 选择编号、任务、首个实体、按顺序的卡号和原费、实选实体、入手费用。
type TimeOffer = (i64, i64, i64, &'static [(&'static str, i64)], i64, i64);

fn check_alter_time_off_class(t: &mut Tracker) {
    // 保留两局标准萨满与一局狂野牧师的原始实体号，按当前随包卡表复验候选。
    #[rustfmt::skip]
    const SHAMAN_FIRST: &[TimeOffer] = &[
        (6, 291, 124, &[("TOY_877", 7), ("SCH_270", 1), ("GDB_479", 9)], 124, 5),
        (7, 292, 128, &[("TOY_877", 7), ("GDB_479", 9), ("SCH_235", 1)], 129, 7),
    ];
    #[rustfmt::skip]
    const SHAMAN_SECOND: &[TimeOffer] = &[
        (8, 454, 155, &[("SCH_270", 1), ("SCH_235", 1), ("GDB_479", 9)], 156, 0),
        (9, 455, 159, &[("SCH_270", 1), ("SCH_235", 1), ("TOY_877", 7)], 160, 0),
    ];
    const PRIEST: &[TimeOffer] = &[
        (37, 1331, 409, &[("TTN_485", 3)], 409, 1),
        (38, 1338, 411, &[("TTN_485", 3)], 411, 1),
    ];

    for (hero, class, format, source, turn, offers) in [
        ("HERO_02c", "SHAMAN", "FT_STANDARD", 116, 9, SHAMAN_FIRST),
        ("HERO_02bx", "SHAMAN", "FT_STANDARD", 151, 12, SHAMAN_SECOND),
        ("HERO_09a", "PRIEST", "FT_WILD", 151, 22, PRIEST),
    ] {
        let mut p = P::new();
        let mut events = ranked_header(&mut p);
        events.push(E::GameMeta {
            build_number: Some(PAST_SETS_BUILD),
            game_type: Some("GT_RANKED".into()),
            format_type: Some(format.into()),
            scenario_id: None,
        });
        events.push(E::Hero {
            player_id: 1,
            hero_card_id: hero.into(),
            card_class: Some(class.into()),
        });
        t.feed_power_events(&events, false, true);
        let mut pool = t
            .dynamic_related("TIME_857")
            .unwrap()
            .cards
            .into_iter()
            .map(|card| card.card_id)
            .collect::<Vec<_>>();
        pool.sort();
        if class == "PRIEST" {
            assert_eq!(pool, ["TTN_485"]);
        } else {
            assert_eq!(pool, ["GDB_479", "SCH_235", "SCH_270", "TOY_877"]);
        }
        replay_alter_time(t, &mut p, source, turn, offers);
    }
}

// 复建 BV1LACuzLEkm 9:13 可见的一组。实体号是测试输入，未选择的研习没有继续施放。
fn check_alter_time_second_choice(t: &mut Tracker, p: &mut P) {
    let offer: TimeOffer = (
        2,
        33,
        60,
        &[("SCH_270", 1), ("CFM_620", 3), ("BT_003", 3)],
        62,
        1,
    );
    replay_alter_time(t, p, 22, 9, &[offer]);
}

fn replay_alter_time(t: &mut Tracker, p: &mut P, source: i64, turn: i64, offers: &[TimeOffer]) {
    log(p, t, &format!("+{source} TIME_857\n:p=1\n:t=S\n:z=HAND\n@1 STEP=MAIN_READY\n@1 TURN={turn}\n>PLAY {source} 0\n@{source} z=PLAY\n>POWER {source} 0"));
    for &(choice, task, first, cards, pick, cost) in offers {
        let mut events = Vec::new();
        for (entity, &(id, _)) in (first..).zip(cards) {
            events.extend(lines(
                p,
                &format!("+{entity} {id}\n:p=1\n:t=S\n:z=SETASIDE"),
            ));
        }
        parse(p, &mut events, "EntityChoices", &format!("id={choice} Player=Alice#111 TaskList={task} ChoiceType=GENERAL CountMin=1 CountMax=1"));
        parse(
            p,
            &mut events,
            "EntityChoices",
            &format!(
                "Source=[entityName=Card id={source} zone=PLAY zonePos=0 cardId=TIME_857 player=1]"
            ),
        );
        for (i, (entity, &(id, _))) in (first..).zip(cards).enumerate() {
            parse(p, &mut events, "EntityChoices", &format!("Entities[{i}]=[entityName=Card id={entity} zone=SETASIDE zonePos=0 cardId={id} player=1]"));
        }
        t.feed_power_events(&events, false, true);
        // 竞技场用实际选项替换动态池，构筑把它们放在单独的 observed_choices。
        let result = t.card_related_context("TIME_857", Some(&ctx(Me, Some(source))));
        let panel = result
            .observed_choices
            .or(result.dynamic)
            .unwrap_or_else(|| panic!("操控时间 {source} 未返回选择 {choice}"));
        assert_eq!(panel.title_key.as_deref(), Some("pop.arenaObservedChoices"));
        assert_eq!(
            panel
                .cards
                .iter()
                .map(|c| (c.card_id.as_str(), c.cost))
                .collect::<Vec<_>>(),
            cards
        );
        assert!(panel.cards.iter().all(|c| c.generation_discount == Some(2)));
        let mut chosen = Vec::new();
        parse(
            p,
            &mut chosen,
            "EntitiesChosen",
            &format!("id={choice} Player=Alice#111 EntitiesCount=1"),
        );
        parse(
            p,
            &mut chosen,
            "EntitiesChosen",
            &format!("Entities[0]={pick}"),
        );
        chosen.extend(lines(p, &format!("@{pick} COST={cost}\n@{pick} z=HAND")));
        t.feed_power_events(&chosen, false, true);
        assert!(t.discover_vm().is_none());
    }
    log(p, t, ".\n.");
    for &(_, _, first, cards, pick, cost) in offers {
        for (entity, &(id, _)) in (first..).zip(cards) {
            assert_eq!(
                t.cs.my_hand.get(&entity).map(String::as_str),
                (entity == pick).then_some(id)
            );
        }
        assert_eq!(t.cs.entity_cost.get(&pick), Some(&cost));
    }
}

#[test]
fn arena_discover_keeps_the_public_result_with_an_incomplete_payment_log() {
    use hm_contract::types::CardQueryContext;
    use std::io::{BufRead, BufReader};

    let path =
        repo_root().join("fixtures/golden/power/real-arena-underground-2026-09-10/input.log");
    let mut tracker = Tracker::new(Box::new(hm_golden::cards_fixture::bundled_production_db()))
        .with_now(Box::new(|| 1_789_819_200_000))
        .with_rules(rules());
    let mut parser = P::new();
    let mut events = Vec::new();
    for line in BufReader::new(std::fs::File::open(path).unwrap()).lines() {
        let line = line.unwrap();
        if line.starts_with("D 21:39:20.4541328")
            && line.contains("tag=NUM_RESOURCES_SPENT_THIS_GAME value=3")
        {
            continue;
        }
        parser.handle_line_into(&line, &mut events);
        for event in events.drain(..) {
            tracker.on_power(&event);
            if matches!(&event, E::Reveal { entity_id: 95, card_id, .. } if card_id == "JAIL_312") {
                let query = CardQueryContext {
                    side: Opp,
                    entity_id: None,
                    match_started_at: tracker.match_started_at().unwrap(),
                };
                let detail = tracker.opponent_row_details("TLC_461", Some(&query));
                assert!(detail.dynamic.is_none());
                let names: Vec<_> = detail
                    .played_reveals
                    .iter()
                    .map(|card| card.card_id.as_str())
                    .collect();
                assert_eq!(names, ["JAIL_312"]);
                return;
            }
        }
    }
    panic!("the discover result was never revealed");
}

fn close_def(text: &str) -> String {
    let last = text
        .lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("");
    if last.starts_with(':') || last.starts_with(['+', '~', '!', '%']) {
        format!("{}\n@1 STEP=MAIN_ACTION", text.trim_end())
    } else {
        text.to_string()
    }
}

fn log(p: &mut P, t: &mut Tracker, text: &str) {
    run!(*p, *t, usize::MAX; &close_def(text));
}

fn play(eid: i64) -> String {
    format!(">PLAY {eid} 0\n@{eid} z=PLAY\n.")
}

#[test]
fn played_discover_keeps_the_acting_hero_when_a_new_copy_uses_the_new_class() {
    // 模拟换英雄，仅验证历史行与新副本各自的职业。不能据此认定原局出选。
    for (game, format) in [
        ("GT_RANKED", Some("FT_STANDARD")),
        ("GT_RANKED", Some("FT_WILD")),
        ("GT_ARENA", None),
        ("GT_UNDERGROUND_ARENA", None),
    ] {
        let mut cases = Vec::new();
        if format == Some("FT_WILD") {
            cases.push((
                "TIME_857",
                "HERO_04",
                "HERO_03",
                "PALADIN",
                "ROGUE",
                Some("LOOT_106"),
            ));
        } else {
            for (hero, class) in [("HERO_03", "ROGUE"), ("HERO_04", "PALADIN")] {
                cases.push(("GIL_116", hero, "HERO_05", class, "HUNTER", None));
            }
        }
        if format != Some("FT_STANDARD") {
            cases.push((
                "SCH_270",
                "HERO_08",
                "HERO_09",
                "MAGE",
                "PRIEST",
                Some("TTN_071"),
            ));
        }
        for (source, first_hero, next_hero, first_class, next_class, candidate) in cases {
            let kind = if source == "GIL_116" { "M" } else { "S" };
            let mut tracker = prod();
            let mut parser = P::new();
            tracker.feed_power_events(&ranked_header(&mut parser), false, true);
            tracker.feed_power_events(
                &[
                    E::GameMeta {
                        build_number: Some(PAST_SETS_BUILD),
                        game_type: Some(game.into()),
                        format_type: format.map(str::to_owned),
                        scenario_id: None,
                    },
                    E::Hero {
                        player_id: 2,
                        hero_card_id: first_hero.into(),
                        card_class: Some(first_class.into()),
                    },
                ],
                false,
                true,
            );
            let start = "@1 STEP=MAIN_READY\n@1 TURN=4\n@3 CURRENT_PLAYER=1";
            log(
                &mut parser,
                &mut tracker,
                &format!(
                    "{start}\n+100\n:p=2\n:t={kind}\n:z=HAND\n~100 {source}\n{}",
                    play(100)
                ),
            );
            let played_pool = |t: &Tracker| {
                t.opponent_row_details(source, Some(&ctx(Opp, None)))
                    .dynamic
                    .unwrap()
            };
            let first = played_pool(&tracker);
            if let Some(candidate) = candidate {
                assert!(first.cards.iter().any(|card| card.card_id == candidate));
            } else {
                assert!(!first.cards.is_empty());
                assert!(first
                    .cards
                    .iter()
                    .all(|c| tracker.cards.class_of(&c.card_id).as_deref() == Some("MAGE")));
            }

            tracker.on_power(&E::CurrentHero {
                player_id: 2,
                hero_card_id: next_hero.into(),
                card_class: Some(next_class.into()),
                keep_prior_class: false,
            });
            log(
                &mut parser,
                &mut tracker,
                &format!("+101\n:p=2\n:t={kind}\n:z=HAND\n~101 {source}"),
            );
            let next = tracker
                .card_related_context(source, Some(&ctx(Opp, Some(101))))
                .dynamic
                .unwrap();
            if let Some(candidate) = candidate {
                assert!(next.cards.iter().all(|card| card.card_id != candidate));
            } else {
                assert!(!next.cards.is_empty());
                assert!(next
                    .cards
                    .iter()
                    .all(|c| tracker.cards.class_of(&c.card_id).as_deref() == Some("HUNTER")));
            }
            assert_eq!(played_pool(&tracker), first, "first cast of {source}");

            log(&mut parser, &mut tracker, &play(101));
            assert_eq!(played_pool(&tracker), next, "second cast of {source}");
        }
    }
}

fn put(eid: i64, card: &str, ctrl: i64, ty: &str, z: &str) -> String {
    format!("+{eid} {card}\n:t={ty}\n:p={ctrl}\n:z={z}")
}

#[rustfmt::skip]
fn pool(t: &Tracker, query: &str, want: &str) {
    let (want, samples) = want.split_once('~').unwrap_or((want, ""));
    let cards = pool_cards(t, query);
    if want == "?" { assert!(cards.is_none(), "{query}"); return; }
    let cards = cards.expect(query);
    for sample in samples.split_whitespace() {
        let id = sample.trim_start_matches('-');
        let name = &t.cards.get_by_alias(id).expect(id).name;
        eq!(cards.iter().any(|c| &c.name == name) => !sample.starts_with('-'), "{query}: {sample}");
    }
    let schools = want.starts_with('@');
    let costs = want.starts_with('$');
    let mut got: Vec<_> = cards.into_iter().map(|c| {
        if schools { t.cards.get(&c.card_id).expect(query).spell_school.clone().unwrap_or_default() }
        else if costs { c.cost.to_string() }
        else { c.card_id }
    }).collect();
    let mut want: Vec<_> = want.trim_start_matches(['@', '$']).split_whitespace().collect();
    got.sort();
    if schools || costs { got.dedup(); }
    want.sort();
    eq!(got => want, "{query}");
}

#[test]
fn plays() {
    for (actor, moves) in [(40, false), (42, false), (42, true)] {
        for (side, cost) in [(1, 0), (1, 1), (1, 2), (2, 0), (2, 1), (2, 2)] {
            for mode in 0..5 {
                nested_case(actor, moves, side, cost, mode);
            }
        }
    }
}
fn nested_case(actor: i64, moves: bool, side: i64, cost: i64, mode: i64) {
    let mut p = effect_parser();
    let mut c = card("CS2_029", 1, "SPELL");
    c.cost = 5;
    let mut t = started(vec![c]);
    for (id, card, zone, ctrl) in rows![
        (40, if mode == 0 { "CS2_029" } else { "" }, "HAND", side);
        (41, "EX1_287", "SECRET", 3 - side);
        (42, "CS2_024", "HAND", 1);
    ] {
        run!(p, t, 1; = "+{id} {card}
:z={zone}
:p={ctrl}
:t=S");
    }
    run!(p, t, 1; "@1 STEP=MAIN_READY");
    if mode == 0 {
        run!(p, t, 1; = "@40 COST={cost}");
    }
    run!(p, t, 1; ">PLAY 40 0");
    let entry = match mode {
        0 => "@40 z=PLAY".into(),
        2 => format!("~40 CS2_029\n:z=PLAY\n:COST={cost}"),
        _ => format!("~40 CS2_029\n:COST={cost}\n:z=PLAY"),
    };
    let mut ev = run!(p, t, 1; = "{entry}\n@40 COST=5\n>PLAY {actor} 0");
    if moves {
        ev.extend(run!(p, t, 1; "@42 z=PLAY\n@42 z=GRAVEYARD"));
    }
    ev.extend(run!(p, t, 1; "."));
    eq!(!ev.iter().any(|e| matches!(e, E::Zone { entity_id: 40, to, .. } if to == "PLAY" )) => true);
    ev.extend(run!(p, t, 1; ">TRIGGER 41 0"));
    if mode >= 3 {
        let tag = if mode == 3 { "CANT_PLAY" } else { "231" };
        ev.extend(run!(p, t, 1; = "@40 {tag}=1\n.\n@40 z=SETASIDE"));
    } else {
        ev.extend(run!(p, t, 1; "."));
    }
    ev.extend(run!(p, t, 1; "."));
    eq!(if side == 1 { t.cs.history.spell_mana.mine } else { t.cs.history.spell_mana.opp } => if mode >= 3 { 0 } else { cost }, "{side}/{cost}/{mode}");
    eq!(ev.iter().filter_map(|e| match e { E::Zone { entity_id: 40, to, secret_triggered_in_play: flag, .. } if to == "PLAY" => Some(*flag), _ => None }).collect::<Vec<_>>() => vec![true]);
}

#[test]
fn choices() {
    for (player, want) in rows![
        ("A S#111", Some(1));
        ("A S", Some(1));
        ("[entityName=A S#111 id=2 player=1]", Some(1));
        ("[entityName=B J#222 id=3 player=2]", Some(2));
        ("[entityName=B J#222 id=3]", Some(2));
        ("2", Some(1));
        ("3", Some(2));
        ("1", None);
        ("99", None);
    ] {
        for fields in ["", "TaskList=1 ", "TaskList=1 Extra=0 "] {
            let mut p = P::new();
            let mut ev = header(&mut p);
            for (kind, line) in rows![
                ("Game", "PlayerID=1, PlayerName=A S#111".into());
                ("Game", "PlayerID=2, PlayerName=B J#222".into());
                ("EntityChoices", format!("id=7 Player={player} {fields}ChoiceType=GENERAL CountMin=1 CountMax=1"));
                ("EntityChoices", "Entities[0]=[entityName=Fireball id=40 zone=SETASIDE zonePos=0 cardId=CS2_029 player=1]".into());
            ] {
                parse(&mut p, &mut ev, kind, &line);
            }
            assert!(ev.iter().any(|e| matches!(e, E::Discover { choice_id: 7, player_id, cards, .. } if *player_id == want && cards.len() == 1 && cards[0].card_id == "CS2_029" )), "{player:?}, {fields:?}: {ev:?}");
        }
    }
}

#[test]
fn moves() {
    let mut p = P::new();
    let mut t = empty(vec![card("A", 11, "MINION"), card("B", 12, "MINION")]);
    send!(t; &header(&mut p));
    send!(t; &[E::LocalPlayer { player_id: 1, name: Some("Alice#111".into()) }]);
    log(
        &mut p,
        &mut t,
        "+20 A
:t=M
:p=1
:z=DECK
+21 B
:t=M
:p=1
:z=DECK
@1 STEP=MAIN_READY
@1 TURN=3
@2 CURRENT_PLAYER=1
@20 z=HAND
>PLAY 20 0
@20 z=PLAY
.
@21 z=HAND
>GAME_RESET 0 0
@20 z=HAND
>PLAY 20 0
@20 z=PLAY
.
.",
    );
    eq!(t.cs.played.mine.get("A") => Some(&1));
    log(
        &mut p,
        &mut t,
        "@20 z=HAND
>PLAY 20 0
@20 z=PLAY
.
@21 z=DECK
@20 z=GRAVEYARD
@20 z=PLAY",
    );
    eq!(t.cs.played.mine.get("A") => Some(&2));
    eq!(t.cs.history.shuffled.mine => 1);
    eq!(t.cs.history.cards_drawn.mine => 2);
    eq!(t.cs.history.minions_died.mine => 1);
    eq!(t.cs.history.grave.mine.values().any(|g| g.card_id == "A" && g.count == 1) => true);
}

#[test]
fn pools() {
    let ids = "DRG_008 DRG_051 DRG_251 DRG_255 DRG_258 DRG_317 DRG_323 DRG_324 TLC_EVENT_400";
    let mut t = prod();
    let mut p = effect_parser();
    for player in [1, 2] {
        for (n, id) in ids.split_whitespace().enumerate() {
            let eid = player * 100 + n as i64;
            run!(p, t, 1; = "+{eid} {id}\n:t=S\n:p={player}\n:z=SECRET\n:QUEST_PROGRESS=2\n:QUEST_PROGRESS_TOTAL=3\n@1 TURN=3");
            let effect = &t.cs.effects[&eid];
            eq!((effect.kind, effect.progress, effect.total) => (EffectKind::Quest, Some(2), Some(3)), "{id}");
        }
    }
    eq!(t.cs.effects.len() => ids.split_whitespace().count() * 2);
    assert!(t.cs.active_secrets.is_empty());
    let cases = table!(
        "D1|CATA_820t DMF_054 DMF_054t EDR_843b CATA_820@deck|EX1_298 CS2_029|EX1_298
D1|TOY_801 TOY_801t TOY_801a EDR_843a|EX1_298 CS2_029|CS2_029
D1|BAR_536 BAR_536t BAR_536t2|CS2_172 EX1_008 CS2_029|CS2_172
D1|EDR_843 EDR_843t1|EX1_298 CS2_029 CS2_106|EX1_298 CS2_029
H1|CATA_820t2 CATA_820@hand|EX1_298 CS2_029|EX1_298
D1|TOY_801b|CS2_029|?
B1|TTN_855 TTN_855t|EX1_134 EX1_008 EX1_383|EX1_134|@100 z=GRAVEYARD;@101 z=GRAVEYARD;@102 z=GRAVEYARD
B2|^TTN_855 ^TTN_855t|EX1_134 EX1_008 EX1_383|EX1_134|@100 z=GRAVEYARD;@101 z=GRAVEYARD;@102 z=GRAVEYARD
P2|CS3_005|EX1_008 CS3_005|CS3_005
P2|TTN_859|EX1_008 TTN_859|TTN_859
P2|DINO_407|EX1_008 DINO_407 CS2_029|DINO_407
P1|CATA_560|EX1_008 CS2_005|EX1_008
P1|GIL_820|CS2_189 AV_258 TSC_086 GIL_820|CS2_189 AV_258 TSC_086
P1|DED_509|CS2_189 AV_258|AV_258
P1|DED_509|CS2_189 AV_258 TSC_086|TSC_086
P1|VAC_333|CS2_029 EX1_008 CS2_072|CS2_029
P1|DMF_188|DMF_054 DMF_054t DMF_054t DMF_117t DMF_117t2 DMF_188 EDR_846t2|DMF_054t DMF_117t DMF_117t2
H1|YOP_007|DMF_054 DMF_054t DMF_117t EDR_846t2 YOP_007|DMF_054 DMF_054t DMF_117t
H1|SW_109 EDR_259|CS2_029:1:0 CS2_024:2:0|CS2_024
H1|SW_109|CS2_029:7:0 CS2_029:1:0|CS2_029
H1|BAR_325 BAR_326|EX1_096:2:2 EX1_096:5:2|EX1_096
H1|UNG_086|EX1_096:3:5 CS2_200:6:2|EX1_096
X1|OG_121 WON_105|OG_121 CS2_029|OG_121 CS2_029
X2|OG_121 WON_105|CS2_029|
D1|BE_270/1 JAIL_462/1|CS2_029 EX1_008 CS2_106|CS2_029 EX1_008 CS2_106
D1|TLC_226/1 JAIL_379/1|CS2_029 EX1_008 CS2_106 CS2_024|CS2_029 CS2_024
D1|TIME_037/1|CS2_029 EX1_008 CS2_106|EX1_008
H1|FIR_952/2|BT_035 CS2_029 EX1_008|BT_035
H1|TIME_037/2|BT_035 CS2_029 EX1_008|EX1_008
D1|DED_002|DED_002 CS2_029 CS2_106 REV_290 EX1_043|DED_002 CS2_029 CS2_106 REV_290 EX1_043
D1|KAR_114 ICC_235 CORE_ICC_235 DAL_070 DMF_053 DMF_055|CS2_029 DMF_053 CS2_171|DMF_053 CS2_171
D1|TOY_351 TOY_351t|CS2_171 EX1_043 CS2_029|CS2_171
H1|RLK_713|EX1_295 CS2_029 EX1_043|EX1_295
H1|TRL_328|EX1_043 CS2_171 CS2_029|EX1_043
D1|AV_116|CS2_032 EX1_279 CS2_029 EX1_298|CS2_032 EX1_279
T1|MIS_914||
T1|MIS_914|EX1_287 EX1_287 EX1_289|EX1_287 EX1_289
T2|MIS_914|EX1_287|
T2|^MIS_914|EX1_287 EX1_289|EX1_287 EX1_289
P1|^CS3_005|EX1_008 CS3_005|CS3_005
P2|^GIL_820|CS2_189 AV_258 GIL_820|CS2_189 AV_258
S1|TRL_345 CORE_TRL_345|EX1_287:Q EX1_289:E|EX1_287|@1 TURN=4;@3 CURRENT_PLAYER=1
S1|REV_373 CORE_REV_373|EX1_302 EX1_621 EX1_622:C|EX1_302
S1|REV_373|EX1_302:C|
S2|^REV_373|EX1_302 EX1_622|EX1_622
S0|TTN_476 VAC_308||@ARCANE FIRE FROST NATURE HOLY SHADOW FEL
S1|TTN_476 VAC_308|GAME_005 CS2_029:C CS2_024:O CS2_013:G CS2_013:G|@ARCANE FIRE FROST NATURE HOLY SHADOW FEL
S1|TTN_476 VAC_308|CS2_029:C CS2_029 CS2_029|@ARCANE FROST NATURE HOLY SHADOW FEL
S1|TTN_476 VAC_308|EX1_277 CS2_029 CS2_024 CS2_013 EX1_621 EX1_302 BT_035|@
H1|WW_374 CORE_WW_374 LOOT_519 TRL_324 SCH_522 MEND_502 DEEP_003||?
H1|WW_374||?|@2 CORPSES=0
H1|^WW_374||?|@2 CORPSES=8
B1|LOOT_519 TRL_324|HERO_01|$0|@2 HERO_ENTITY=100;@100 ARMOR=0
B1|SCH_522|CS2_106:2:0|$0
H1|WW_814#100|WW_814:4:6 WW_814:4:4|$6~EX1_534 -CS2_200
H1|WW_814#101|WW_814:4:6 WW_814:4:4|$4
H1|WW_814 ^WW_814#100 WW_814#999|WW_814:4:6|?
H1|WW_814#100|WW_814:4:14|$
H1|BOT_256#100|BOT_256|$0
H1|CORE_BOT_256#100|CORE_BOT_256|$0
H1|BOT_256#100|BOT_256 CS2_029 CS2_029|?|@100 z=PLAY
H1|SW_035#100|SW_035:3:0:0|?
B1|REV_920 CORE_REV_920 REV_920t ICC_481 CORE_ICC_481 BT_042|CS2_200:12|$12
B1|YOD_020|CS2_200:9|$10
B1|TLC_235 BE_252|CS2_200:4|$|@100 ELUSIVE=1
B2|TLC_235|CS2_200:4|$|@100 STEALTH=1
B2|DMF_700|CS2_200:4|$4|@100 STEALTH=1
B1|OG_027|CS2_200:4|$|@100 DORMANT=1
H1|TTN_485|CS2_200:8|$10
H1|MIS_303 BE_009t3 JAIL_122 TOY_531 LOE_086 GDB_311 SCH_157|CS2_029:3|?
K1|LOOT_539@summonMinion|CS2_029:3|?
B1|TLC_461#100|TLC_461:0|?|@2 RESOURCES=10;@2 TEMP_RESOURCES=2;@2 RESOURCES_USED=3
H1|^MEND_502||?|@2 p=1;@2 4288=3
H1|MEND_502||?|@2 p=1;@2 4288=3junk
B1|OG_027|CS2_200:4|$1|@100 COST=0
B1|OG_027|CS2_200:4|?|@100 COST=-1
B1|OG_027|CS2_200:4|?|@100 COST=3junk
B1|OG_027|CS2_200:4|?|@100 COST=99999999999999999999
B1|OG_027|CS2_200:4|$8|!100 CS2_200;:COST=7;@1 TURN=4
K1|DMF_108|CS2_029:4|$3|@100 COST=0
K1|DMF_108|CS2_029:4|?|@100 COST=-1
K1|DMF_108|CS2_029:4|$5|!100 CS2_024;:COST=2;@1 TURN=4
H1|WW_814#100|CS2_200:4:6|$7|!100 WW_814;:ATK=7;@1 TURN=4
H1|WW_814#100|CS2_200:4:6|$6|!100 WW_814;@1 TURN=4
H1|OG_027|CS2_200:2|$3|@100 z=PLAY
B1|OG_027|CS2_200:4|?|+101;:t=LOCATION;:p=1;:z=PLAY;@1 TURN=4
B1|OG_027|CS2_200:4|$5|+101;:t=LOCATION;:p=2;:z=PLAY;@1 TURN=4
B1|DED_511|CS2_106 CS2_106|?
H1|DED_511||?
B1|BT_106#100|BT_106 CS2_200:4 EDR_520 CS2_200:9|?|@100 ZONE_POSITION=2;@101 ZONE_POSITION=1;@102 ZONE_POSITION=3;@103 ZONE_POSITION=4
B1|BT_106#100|BT_106 CS2_200:4|?|@100 ZONE_POSITION=1;@101 ZONE_POSITION=1
B1|BT_106#100|BT_106 CS2_200:4|?|@100 ZONE_POSITION=1;@101 ZONE_POSITION=3
B1|BT_106#100|BT_106 CS2_200:4|?|@100 ZONE_POSITION=1
B1|JAIL_EVENT_102@friendlyEvolve|CS2_200 CS2_200 CS2_200 CS2_200 CS2_200 CS2_200 CS2_200|$7
H1|MEND_502||$9|@2 p=1;@2 4288=3;@2 4288=0;@2 4288=-1;@2 4283=10
H1|MEND_502||?|+100;:4288=3;:t=M;:z=PLAY;@1 TURN=4
H1|WW_374 CORE_WW_374||$8|@2 CORPSES=11
B1|SCH_522|CS2_106:2:4|$4
B1|DED_511|CS2_106:2:4|$3
H1|BE_870#100|BE_870:4:9|$9~ULD_718 -EX1_562
H1|JAIL_732#100|JAIL_732:3:0:3|$3~EX1_301 -CS2_125
H1|JAIL_200#100|JAIL_200:3:0:3|$3
H1|EDR_445pt3#100|EDR_445pt3:3:0:9|$9~EX1_562 -ULD_718
H1|MEND_100t#100|MEND_100t:3:0:3|$3
H1|YOG_514#100|YOG_514:3:0:3|$3
H1|SW_035#100|SW_035:3:0:3|$3
B1|CATA_567 OG_027 DAL_071 LOOT_504 LOOT_504t REV_923 CORE_REV_923 ICC_481p BT_102|CS2_200:9|$10
B1|TLC_235 BE_252 DMF_700 AT_002|CS2_200:4|$4
B1|NX2_008 VAC_324|CS2_200:4|$5
B2|CFM_696 REV_924 CORE_REV_924|CS2_200:15|$13
B2|SCH_235|CS2_200:4|$1 2 3
B1|REV_924|CS2_200:4|$5
B1|GVG_108#100|GVG_108:4 CS2_200:2|?
B1|DAL_615#100|DAL_615:4 CS2_200:2|?
B1|OG_328#100|OG_328:4 CS2_200:2|?
B1|DEEP_999t5#100|DEEP_999t5:4 CS2_200:2|?
B1|VAC_450#100|VAC_450:4 CS2_200:2|$3
H1|GVG_108#100|GVG_108:4 CS2_200:2|$2|@101 z=PLAY
B1|GVG_108#100|GVG_108:4 CS2_200:2|?|@100 z=GRAVEYARD
B1|BE_870#100|BE_870:4:9|?
B1|WW_814#100|WW_814:4:6|$6
H1|JAIL_122#100|JAIL_122 CS2_029|$4|@100 z=PLAY
B1|TRL_082|CS2_200:9|$10
H1|JAIL_313#100|JAIL_313 CS2_029|$9
H1|RLK_545 BE_009t3|CS2_029|$7~CS2_032 -CS2_186
H1|TTN_485|CS2_200:4|$7~CS2_186 -CS2_032
H1|TTN_485|CS2_200:0|$3
H1|TTN_485|CS2_200:7|$10
H1|TTN_485|CS2_200:10|$10
H1|JAIL_458t4@TINY_PAL_AMMO||JAIL_458t1 JAIL_458t2 JAIL_458t3
H1|JAIL_458t4@TINY_PAL_BATTLECRY||$0 1 2 3 4 5 6 7 8 9 10 12 100~END_013 -CS2_182
H1|ULD_304 JAIL_122 TOY_531 LOE_086 GDB_311|CS2_029|$4~CS2_182 -CS2_029
H1|SCH_157|CS2_029|$4~CS2_029 -CS2_182
H1|MIS_303|CS2_029|$5
K1|DMF_108|CS2_029:3|$6
K1|LOOT_539@revealSpell|CS2_029|CS2_029
K1|LOOT_539@summonMinion|CS2_029|$4
H1|OG_101#100|OG_101:0|$9|@2 RESOURCES=10;@2 TEMP_RESOURCES=2;@2 RESOURCES_USED=3
H1|OG_101#100|OG_101:2|$4|@2 RESOURCES=6;@2 TEMP_RESOURCES=0;@2 RESOURCES_USED=0
H1|CATA_EVENT_400#100|CATA_EVENT_400:0|$9|@2 RESOURCES=10;@2 TEMP_RESOURCES=2;@2 RESOURCES_USED=3
H1|CATA_EVENT_400#100|CATA_EVENT_400:3|$4|@2 RESOURCES=7;@2 TEMP_RESOURCES=1;@2 RESOURCES_USED=1
H1|CATA_EVENT_400#100|CATA_EVENT_400:2|$5|@2 RESOURCES=7;@2 TEMP_RESOURCES=0;@2 RESOURCES_USED=0
H1|CATA_EVENT_400#100|CATA_EVENT_400:3|?|@2 RESOURCES=3;@2 TEMP_RESOURCES=0;@2 RESOURCES_USED=0
H1|CATA_EVENT_400#100|CATA_EVENT_400:3|?|@2 RESOURCES=7;@2 TEMP_RESOURCES=0;@2 RESOURCES_USED=0;@100 CARD_ALTERNATE_COST=99
H1|YOP_029#100|YOP_029:0|$9|@2 RESOURCES=10;@2 TEMP_RESOURCES=2;@2 RESOURCES_USED=3
H1|YOP_029#100|YOP_029:1|$9|@2 RESOURCES=10;@2 TEMP_RESOURCES=0;@2 RESOURCES_USED=0
H1|TLC_461#100|TLC_461:2|$4|@2 RESOURCES=7;@2 TEMP_RESOURCES=1;@2 RESOURCES_USED=2
H1|YOP_029#100|YOP_029:1|$0|@2 RESOURCES=1;@2 TEMP_RESOURCES=0;@2 RESOURCES_USED=0
H1|YOP_029#100|YOP_029:2|?|@2 RESOURCES=1;@2 TEMP_RESOURCES=0;@2 RESOURCES_USED=0
H1|YOP_029#100|YOP_029:1|?|@2 RESOURCES=10;@2 TEMP_RESOURCES=0;@2 RESOURCES_USED=0;@100 CARD_ALTERNATE_COST=99
H1|YOP_029#100|YOP_029:1|$9|@2 RESOURCES=10;@2 TEMP_RESOURCES=0;@2 RESOURCES_USED=0;@100 CARD_ALTERNATE_COST=1;@100 CARD_ALTERNATE_COST=0
B1|EDR_520#100|EDR_520:1|$9|@2 RESOURCES=10;@2 TEMP_RESOURCES=2;@2 RESOURCES_USED=3
H1|JAIL_EVENT_102@cost2||$2
H1|JAIL_EVENT_102@friendlyEvolve||$3
B1|LOOT_519|HERO_01|?|@100 ARMOR=oops
H1|WW_814#100|WW_814:4:6|?|@100 ATK=3junk
B1|SCH_522|CS2_106:2:4|?|@100 ATK=-1
H1|WW_814#100|WW_814:4:6|$4|@100 ATK=oops;@100 ATK=4
H1|WW_374||?|@2 CORPSES=3junk
H1|OG_101#100|OG_101:0|?|@2 RESOURCES=10;@2 TEMP_RESOURCES=0;@2 RESOURCES_USED=oops
H1|MEND_100t#100|MEND_100t:3:0:3|?|@100 TAG_SCRIPT_DATA_NUM_1=3junk"
    );
    check_table(cases, |row| {
        let f: Vec<_> = row.split('|').collect();
        prepare_pool(&mut t, f[0], f[2], f.get(4).copied());
        // 本表在随包卡库快照上集中检验各批规则。
        t.cs.meta.build_number = Some(PAST_SETS_BUILD);
        for query in f[1].split_whitespace() {
            pool(&t, query, f[3]);
        }
    });
    for id in "TSC_087 VAC_304 TSC_658 DEEP_004".split_whitespace() {
        t = ready(t);
        let mut p = effect_parser();
        let ty = t
            .cards
            .get(id)
            .and_then(|c| c.card_type.clone())
            .unwrap_or_else(|| "MINION".into());
        log(
            &mut p,
            &mut t,
            &format!(
                "{}\n{}\n{}\n{}",
                put(90, id, 1, &ty, "HAND"),
                put(95, "CS2_029", 1, "S", "HAND"),
                play(95),
                put(91, id, 1, &ty, "HAND")
            ),
        );
        for (suffix, want) in rows![("#90", "CS2_029"); ("#91", ""); ("", "?"); ("#99", "?")] {
            pool(&t, &format!("{id}{suffix}"), want);
        }
        t.cs.held_spell_casts.get_mut(&91).unwrap().spells = vec!["CS2_029".into()];
        pool(&t, id, "CS2_029");
        t.cs.my_hand.shift_remove(&90);
        t.cs.held_spell_casts.shift_remove(&91);
        for suffix in ["#90", "#91", ""] {
            pool(&t, &format!("{id}{suffix}"), "?");
        }
        pool(&t, &format!("^{id}#90"), "?");
    }
    t.cs.heroes.clear();
    assert!(t.dynamic_related("VAC_333").is_none());
    t = ready(t);
    let mut p = effect_parser();
    for (n, id) in ["CS2_232", "LOOT_314", "TRL_513", "ULD_253", "CS2_179"]
        .into_iter()
        .enumerate()
    {
        let eid = 120 + n as i64;
        log(
            &mut p,
            &mut t,
            &format!(
                "{}\n@{eid} z=PLAY\n@{eid} z=GRAVEYARD",
                put(eid, id, 1, "M", "HAND")
            ),
        );
    }
    let pool = t.dynamic_related("VAC_948").unwrap().cards;
    eq!(pool.len() => 4);
    assert!(pool.iter().all(|c| c.cost == 8));
    use hm_core::{cards_db::CardPoolFormat::Wild, rules::gen_pool::GenPoolFilter};
    let mut filter: GenPoolFilter = json::from_str(r#"{"anyClass":true}"#).unwrap();
    let banned = [
        "TTN_960", "YOG_516", "RLK_063", "ETC_210", "BE_009", "BE_013", "BE_017", "BE_784",
    ];
    for explicit in [false, true, false] {
        filter.ids = explicit.then(|| banned.iter().map(|id| (*id).into()).collect());
        let pool = t.cards.collectible_pool(&filter, Wild, None);
        for id in banned {
            eq!(pool.iter().any(|c| hm_core::card_id::strip_set_prefix(&c.id) == id) => explicit, "{id}");
        }
        if !explicit {
            assert!(pool.iter().any(|c| c.id == "RLK_025"));
        }
    }
}

#[test]
fn cast_history() {
    let mut t = prod();
    let cases = table!(
        "M|1|90||CS2_061|
H|1|90|@90 p=2;@100 267=90|CS2_061|
M|2|0|@100 CARD_TARGET=90||CS2_061
M|1|90|@90 z=GRAVEYARD|CS2_061|
M|0|90||?|?
?|1|90||?|?
LOCATION|1|90|||
LOCATION|2|90|||?
M|1|0|||
M|1|90|@100 CARD_TARGET=0|CS2_061|
M|1|90|@100 CARD_TARGET=91;@100 CARD_TARGET=90|CS2_061|
M|1|90|@100 CANT_PLAY=1||
M|1|90|@100 231=1||
M|1|90|@100 340=1||
M|1|90|@100 COUNTER=1||
M|1|90|@100 231=1;@100 COUNTER=0|CS2_061|"
    );
    check_table(cases, |row| {
        let f: Vec<_> = row.split('|').collect();
        for (side, prefix) in [(1, ""), (2, "^")] {
            for chunk in [1, usize::MAX] {
                let target = rows![f[0]; f[1]; f[2]; "+80 TSC_087\n:t=M\n:p=1\n:z=HAND"];
                let mut p = stage_cast(&mut t, side, "CS2_061", &target, f[3], chunk, true);
                // Not a no-op: RecordedCast::clone detaches the live target handle.
                t.cs.play_timeline = t.cs.play_timeline.clone();
                for (id, want) in [("BT_334", f[4]), ("CORE_BT_334", f[4]), ("VAC_407", f[5])] {
                    pool(&t, &format!("{prefix}{id}"), want);
                }
                let n = i64::from(!f[3].ends_with("=1"));
                let cast = |hit: bool| if hit { "CS2_061" } else { "" };
                eq!(cast_stats(&t,side) => (n,3*n,n));
                pool(&t, "TSC_087#80", cast(side == 1 && n == 1));
                pool(&t, &format!("{prefix}ETC_532"), cast(n == 1));
                run!(p,t,chunk; = "@1 TURN=4\n@{} CURRENT_PLAYER=1", side+1);
                pool(&t, &format!("{prefix}TRL_345"), cast(n == 1));
            }
        }
    });
    let mut p = effect_parser();
    seed_pool(&mut t, &mut p, "S", 1, 200, "EX1_622");
    pool(&t, "REV_373", "EX1_622");
    pool(&t, "REV_373t", "?");
    send!(t; &[E::GameStart { synthesized: None, reconnect: Some(true), log_time: None }]);
    pool(&t, "REV_373", "?");
    pool(&t, "REV_373t", "?");
    seed_pool(&mut t, &mut p, "S", 1, 201, "EX1_302");
    pool(&t, "REV_373", "EX1_302");
    pool(&t, "REV_373t", "?");
    pool(&t, "BT_334", "?");
    let mut p = stage_cast(&mut t, 1, "EX1_302", &["M", "1", "90"], "", 1, false);
    pool(&t, "REV_373", "?");
    eq!(t.counters_vm().unwrap().my_spells_played => 0);
    let pending = t.cs.clone();
    run!(p,t,1; ".");
    pool(&t, "BT_334", "EX1_302");
    t.cs = pending;
    eq!(cast_stats(&t,1) => (0,0,0));
    pool(&t, "REV_373", "?");
    t = ready(t);
    let mut p = effect_parser();
    let mut body = format!("{}\n{}\n", put(10, "EX1_302", 1, "S", "HAND"), play(10));
    for n in 20..420 {
        body += &format!("{}\n{}\n", put(n, "EX1_621", 1, "S", "HAND"), play(n));
    }
    log(&mut p, &mut t, &body);
    pool(&t, "REV_373", "?");
    for turn in [4, 5, 6] {
        send!(t; &[E::Turn { turn, current_player_id: if turn==5 {1} else {2} }]);
        if turn == 5 {
            log(
                &mut p,
                &mut t,
                &format!("{}\n{}", put(500, "EX1_622", 1, "S", "HAND"), play(500)),
            );
        }
        pool(&t, "TRL_345", if turn == 6 { "EX1_622" } else { "?" });
    }
}

#[test]
fn generated_pools() {
    let mut t = prod();
    t.cs.heroes.insert(2, "HERO_01".into());
    t.deck.clear();
    t.deck.add(t.cards.get("CS2_172").unwrap().dbf_id, 1);
    let samples: Vec<_> = "CS2_172 CS2_029 CS2_150 CS2_182 CS2_117 EX1_008 EX1_096 RLK_024 RLK_015 BE_571 RLK_063 CS2_032 BAR_328 AV_209 CS2_106 BT_732 CFM_651 CATA_151 TSC_029 GIL_681 CS2_120 AT_037 CS2_200 AT_058 EX1_610 EX1_287 AV_244 AT_003 CS2_025 BAR_854 CS2_062 AT_063 TSC_639 EX1_298 AT_094 SCH_427 TTN_908 BE_005 EX1_621 AT_016 CS2_013 AT_051 AT_123 AV_133 EX1_402 EX1_410 CS2_024 TTN_429 EX1_562 WW_824 CATA_139 TIME_003 CS2_065 CS2_186 CS2_171 CS2_108 CS1_130 CS2_125 EX1_189 EX1_283 EX1_016 EX1_160 CS2_009 BT_035 EX1_561 EX1_613 EX1_559 CS2_173 EX1_116 EX1_543 EX1_082 CS2_008 BOT_544 EX1_017 BT_715 AV_133 AT_120 AT_017 NEW1_030 CS2_005 GIL_549 ICC_910 UNG_208 TSC_937 BOT_906 CS2_097 EX1_350 ICC_834 CS2_045 HERO_04ay DRG_660 EX1_130 MIS_006 EX1_164 EX1_279 NX2_037 TIME_034".split_whitespace().collect();
    let cases = table!(
        "TTN_039 TTN_039t|38|1
TTN_076 TTN_076t|1|38
TOY_307 TOY_307t|8 46|1
DAL_141 DAL_141ts|91|25
MIS_006 MIS_006t|60|92|K
JAIL_879 JAIL_879t|72|0
FIR_900|0|1
TOY_830@cost5|2|3
TOY_830@cost3|4|0
TOY_830@cost1|5|6
RLK_066|7|8
RLK_116|9|7
RLK_025 TLC_435|8|7 10
BE_298|7 8 9|3
TOY_822|1|11
RLK_215|12|1
ETC_400|13|14
EDR_882 TIME_446|15|6
CATA_527t2 WORK_012|16|17
CATA_136|18|6
SCH_606@cost2 TLC_824|0|4
TLC_824|19|20
EDR_273|21|1
UNG_078|22|0
ULD_429@beast|23|0
ULD_429@secret|24|25
ULD_429@weapon|26|14
DEEP_001@beast|0|27
DEEP_001@undead|27|0
TID_707|28|1
ETC_535@cost1|29|0
TLC_462@noDiscoverThisTurn|6|3
TLC_462@discoveredThisTurn|3|6
JAM_032@mage BT_028t LOOT_104 ETC_088 GDB_227 JAIL_319 ULD_209|1|30
JAM_032@warlock|30|1
DINO_430|31|32
VAC_959t05t BOT_245 DRG_092 ICC_838t TOY_806 DINO_424 EDR_102|33|3
GDB_723 GDB_462|34|0
YOP_018|35|1
DRG_062|1|3
CATA_621|36|37
TLC_814@holy|38|1
TLC_814@shadow|39|38
WW_416@common|21|1
FIR_920|4|3
CATA_569@cost3|4|6
YOG_524|41|1
VAC_329@naga|16|1
VAC_329@spell|1|16
TOY_506@dragon|19|4
ETC_370@cost6 TTN_429t3|22|2
DINO_412|19 42|0
TID_715|18|3
DINO_433@cost6|43|6
TSC_660|16|0
FIR_939 CS3_009@minion|44|0
CS3_009@spell|45|1
CS3_009@weapon|14|26
WW_400t6|22|6
TSC_772t@fire|1|46
TSC_772t@frost TOY_307|46|1
WW_001t24|47|33
WW_824t|48|49
WW_415|50|18
AV_107 AT_018 WON_063|33|18
END_036|96|0 51
TIME_035|51 96|0
AT_044 OG_123|52|1
BE_183 JAIL_735 GDB_479 WW_001t27|33|53
BE_265 LOOT_154 TIME_872 END_013 ETC_506t TLC_449 WW_400t1|54|0
BOT_087|55|3
BT_254|56|1
CAP_405t6 GDB_233 GIL_213 TLC_469 WON_039 WW_001t16 WW_001t3 WW_400t2|0|57
CATA_140 DRG_320t EDR_465 END_037 SW_078 DRG_086 EDR_456 WW_824t|58|54
DRG_086|48|95|K
BE_781t10|48 64|2
BE_781t9 BE_781t16 BE_781t19|22|83 50
BE_781t1 BE_781t8 BE_781t12 BE_781t14 BE_781t17 BE_781t18|4|2
CATA_488t CATA_488t2 FIR_959 GDB_301 GDB_303|30|46
CFM_697 EDR_461t|22|53
CFM_781 WW_364t|55|1 3
CORE_EDR_004 CORE_EDR_004_2026|54|3
DEEP_037 DEEP_999t3 FIR_913|59|3
DMF_081 TTN_060t10t VAC_959t06t WON_077 WW_400t4|3|57
EDR_105 TOY_374 JAIL_458t3 LOOT_079 WON_026 WW_001t9 WW_400t3|57|3
EDR_488 RLK_122 TIME_615|60|3
EDR_493|52|54
ETC_028 TTN_302 TTN_302t UNG_011|25|1
ETC_098t GVG_119 OG_220 TIME_034|14|55
ICC_811|55|14 1
JAIL_861 ONY_019 ULD_136|61|62|D
JAIL_892|63|1
LOOT_106t OG_134 RLK_590 TIME_211t1t TTN_090 ULD_209t ULD_216 WW_001t23|30|3
MIS_305|64|53
OG_087|11|1
REV_365|62|1
REV_951t WW_415|65|33 66
SC_013 ULD_172 ULD_289 UNG_942t|67|54
SW_034 TIME_049|68|22
TIME_055|53|22
TLC_830t@atk8|69|0
TRL_077|70|3
TTN_317|62|71|D
TTN_429|65|3
VAC_702t|66|65 3
VAC_702t|65|66 3|R
WW_001t14 WW_400t5|68|3
TLC_830t@atk6|72|69 0
TLC_830t@atk4|73|72 0
CFM_313|41|1
ETC_375@discoverBeast|0|3
ETC_375@drawBeast|0|20
JAIL_507@below10Mana|74|75
JAIL_507@atLeast10Mana|75|74
TIME_859@cost10|76|22
TIME_859@cost1|5|6
TOY_643@randomDemons|52|1
TOY_643@outcastDemons|15|52
WW_821@costAtMost5|77|42
WW_821@costAtLeast6|42|77
TIME_444|52|1|P
TIME_707|93|1|P
GDB_857|78|3|P
TIME_704|94|1|P
TOY_355|69|3|P
TIME_857|28|1|P
WON_040|91|1|P
NX2_001|28|79|P
TIME_861|79|51|P
GIL_549||51 80|P
TIME_052|81|51 18 32 83|P
WW_428|82 19|0|P
TIME_040 ETC_349|81|4|P
CATA_EVENT_000|83|51|P
TIME_016|84|0|P
MIS_700|85|14|P
TTN_484|86|80|P
END_027|77|1|P
TIME_711|5|6|P
VAC_336|87|89 90|P
TIME_013|88|1|P
MIS_701|80|51 18 32 83|P"
    );
    check_table(cases, |row| {
        let f: Vec<_> = row.split('|').collect();
        let hero = match f.get(3) {
            Some(&"D") => "HERO_06",
            Some(&"K") => "HERO_11",
            Some(&"R") => "HERO_03",
            _ => "HERO_08",
        };
        t.cs.heroes.insert(1, hero.into());
        let mut failures = Vec::new();
        for query in f[0].split_whitespace() {
            let (id, branch) = query
                .split_once('@')
                .map_or((query, None), |(i, b)| (i, Some(b)));
            let vm = t.dynamic_related(id).expect(query);
            if f.get(3) == Some(&"P") {
                t.cs.meta.format_type = Some("FT_STANDARD".into());
                let standard = t.dynamic_related(id);
                t.cs.meta.format_type = None;
                eq!(standard.as_ref() => Some(&vm));
                eq!(vm.cards.iter().all(|c| !matches!( t.cards.get(&c.card_id).unwrap().set.as_deref(), Some("CORE" | "CORE_HIDDEN" | "VANILLA" | "HERO_SKINS") )) => true);
            }
            let cards = match branch {
                Some(label) => {
                    &vm.branches
                        .as_ref()
                        .unwrap()
                        .iter()
                        .find(|b| b.label == label)
                        .unwrap()
                        .cards
                }
                None => &vm.cards,
            };
            for (n, indices) in f[1..3].iter().enumerate() {
                for i in indices.split_whitespace() {
                    let expected = samples[i.parse::<usize>().unwrap()];
                    let name = &t.cards.get_by_alias(expected).expect(expected).name;
                    if cards.iter().any(|c| &c.name == name) != (n == 0) {
                        failures.push(format!("{query}: {expected}, include={}", n == 0));
                    }
                }
            }
        }
        assert!(failures.is_empty(), "{}", failures.join("; "));
    });
    t.cs.meta.format_type = Some("FT_STANDARD".into());
    t.cs.active_secrets.insert(99, Default::default());
    for source in
        "WON_040 WON_040e NX2_001 NX2_001e TIME_861 TIME_861e1 TIME_857".split_whitespace()
    {
        t.cs.secret_creators.insert(99, source.into());
        t.cs.secret_classes.insert(99, "MAGE".into());
        let vm = t.secrets_vm().unwrap();
        assert!(vm.candidates.iter().any(|c| c.card_id == "EX1_294"));
        eq!(vm.candidates.iter().all(|c| t.cards.get(&c.card_id).unwrap().card_class.as_deref() == Some("MAGE")) => true);
    }
    t.cs.meta.format_type = None;
    for source in ["DAL_141", "DAL_141ts"] {
        t.cs.secret_creators.insert(99, source.into());
        for known in [false, true] {
            t.cs.secret_classes.clear();
            if known {
                t.cs.secret_classes.insert(99, "PALADIN".into());
            }
            for hero in [Some("HERO_08"), None] {
                t.cs.heroes.clear();
                if let Some(hero) = hero {
                    t.cs.heroes.insert(2, hero.into());
                }
                let vm = t.secrets_vm().unwrap();
                eq!(vm.count => 1);
                assert!(!vm.candidates.is_empty());
                eq!(vm.candidates.iter().all(|c| t.cards.get(&c.card_id).unwrap().card_class.as_deref() == Some("PALADIN")) => true);
            }
        }
    }
    t.cs.secret_classes.clear();
    t.cs.secret_creators.insert(99, "WON_040".into());
    eq!(t.secrets_vm().unwrap().candidates.iter().any(|c| c.card_id == "EX1_554") => true);
    t.cs.active_secrets.clear();
    t.cs.meta.format_type = None;
    let mut u = started(vec![]).with_rules(rules());
    u.cs.active_secrets
        .extend([(1, Default::default()), (2, Default::default())]);
    u.cs.opp_known_secrets.insert(1, "EX1_287".into());
    u.cs.secret_creators.insert(2, "WON_040".into());
    let vm = u.secrets_vm().unwrap();
    eq!((vm.count,vm.known.unwrap().len(),vm.possible_count,vm.candidates.len()) => (2,1,None,0));
    t.cs.heroes.clear();
    assert!(t.dynamic_related("CFM_313").is_none());
}

/// The starting-deck provenance cases use the production database and raw log lines: one row per family. The full matrix
/// (coin, counters, rewind, reconnect, transforms) is `hm-core/tests/origin_history.rs`.
#[test]
fn origin_history() {
    let mut log = String::new();
    for (id, owner) in [(4, 1), (5, 1), (6, 1), (20, 2), (21, 2), (22, 2)] {
        log += &format!("+{id}\n:z=DECK\n:p={owner}\n");
    }
    log += ">TRIGGER 1 0\n~4 CS2_024\n:t=S\n:z=HAND\n~5 EX1_008\n:t=M\n:z=HAND\n~6 CS2_065\n:t=M\n:z=HAND\n@20 z=HAND\n+70\n:p=2\n:z=HAND\n.\n";
    log += "@1 STEP=BEGIN_MULLIGAN\n@1 STEP=MAIN_READY\n+80 CS2_172\n:t=M\n:p=1\n:z=PLAY\n>POWER 80 0\n";
    for (id, card, ty) in [
        (90, "CS2_029", "S"),
        (91, "CS2_172", "M"),
        (92, "CS2_065", "M"),
        (93, "TTN_481", "M"),
    ] {
        log += &format!("+{id} {card}\n:p=1\n:t={ty}\n:z=HAND\n:CREATOR=80\n");
    }
    log += ".\n";
    for id in [4, 90, 5, 91, 92, 93, 6] {
        let spent = if id == 4 || id == 90 {
            format!("@{id} z=GRAVEYARD\n")
        } else {
            String::new()
        };
        log += &format!(">PLAY {id} 0\n@{id} z=PLAY\n{spent}.\n");
    }
    let cases = table!(
        "RLK_803|CS2_029
TTN_481|CS2_065 CS2_172
GDB_128|CS2_065
^TTN_481|"
    );
    for chunk in [1, usize::MAX] {
        let mut t = prod();
        let mut p = P::new();
        send!(t; &header(&mut p));
        send!(t; &[E::LocalPlayer { player_id: 1, name: Some("Alice#111".into()) }]);
        run!(p, t, chunk; &log);
        check_table(cases, |row| {
            let (query, want) = row.split_once('|').unwrap();
            pool(&t, query, want);
        });
    }
}

fn one_effect(t: &Tracker, side: i64) -> hm_contract::types::EffectVM {
    let vm = t.effects_vm().unwrap();
    let mut rows = if side == 1 { vm.mine } else { vm.opp };
    eq!(rows.len() => 1);
    rows.remove(0)
}

#[test]
fn objective_effects() {
    let mut t = prod();
    let facts: json::Value = fixture_json("crates/hm-data/data/card-mechanics.json");
    let mut identities: Vec<_> = facts["builds"][PAST_SETS_BUILD.to_string()]["cards"]
        .as_object()
        .unwrap()
        .iter()
        .filter(|(_, c)| {
            c["mechanics"]
                .as_array()
                .unwrap()
                .contains(&"OBJECTIVE".into())
        })
        .map(|(id, c)| {
            let dbf = c["dbfId"].as_i64().unwrap();
            let card = t.cards.get(id).unwrap();
            eq!(card.dbf_id => dbf);
            assert!(card.has_mechanic("OBJECTIVE"), "{id}");
            format!("{id}|{dbf}")
        })
        .collect();
    identities.sort_by_key(|s| s[..s.find('|').unwrap()].to_owned());
    eq!(identities.len() => 76);
    // Inventory lock on this DB's own supplement, not independent; the IDs below are hand-written.
    eq!(hm_core::util::sha256_hex(format!("{}\n",identities.join("\n")).as_bytes()) => "d6462726794e02ac2faaa9489da619adfaec4a024e72537e2a3d2b579e0d6387");
    for id in "AV_147 AV_268 AV_290 AV_344 AV_360 AV_400 AV_657 AV_660 AV_661 AV_664 BE_005 BE_085 BE_090t1 BE_090t2 BE_090t3 BE_146 BE_726 CAP_405tb2 CAP_405tb3 CAP_405tb3b CATA_480 DINO_405 EDR_259e1 END_011 ETC_335 GDB_124t GDB_140 JAIL_327 LEG_TTN_908 SC_011 TIME_009t1 TIME_009t2 TIME_700 TLC_232 TLC_466 TOY_808 TTN_851 TTN_854 TTN_908 VAC_519t3 VAC_922 WW_341 ETC_387t".split_whitespace() {
        for owner in [1,2] {
            t = ready(t);
            let mut p = effect_parser();
            log(&mut p, &mut t, &put(100, id, owner, "S", "SECRET"));
            let vm = t.effects_vm().unwrap();
            let (list, other) = if owner == 1 {(vm.mine,vm.opp)} else {(vm.opp,vm.mine)};
            assert!(other.is_empty());
            eq!(list.len() => 1, "{id}");
            eq!((list[0].kind,list[0].entity_id,list[0].card_id.as_str()) => (EffectKind::Objective,Some(100),id));
            log(&mut p, &mut t, "@100 z=GRAVEYARD");
            assert!(t.effects_vm().is_none());
        }
    }
    for id in ["ETC_335", "TTN_908", "WW_341", "TTN_854", "TTN_851"] {
        assert!(t.cards.get(id).unwrap().has_mechanic("OBJECTIVE"));
        let enemy = id == "TTN_851";
        for owner in [1, 2] {
            t = ready(t);
            let mut p = effect_parser();
            let check = |t: &Tracker, source: Option<i64>, charge: bool| {
                let vm = t.effects_vm().unwrap_or_default();
                eq!((t.cs.active_secrets.contains_key(&100),t.cs.my_secret_cards.contains_key(&100)) => (false,false), "objective is not a secret: {id}");
                for (side, list) in [(1, &vm.mine), (2, &vm.opp)] {
                    let context =
                        format!("{id} owner={owner} side={side} source={source:?} charge={charge}");
                    let objective = source == Some(side);
                    let temporary = charge
                        && (if enemy { 3 - owner } else { owner }) == side
                        && (enemy || source != Some(owner));
                    eq!(list.len() => usize::from(objective)+usize::from(temporary), "{context}");
                    for e in list {
                        eq!(e.card_id.as_str() => id);
                        assert_ne!(e.done, Some(true), "{id}");
                        if e.kind == EffectKind::Objective {
                            assert!(objective, "{context}");
                            eq!((e.entity_id,e.progress,e.total,e.stacks) => (Some(100),Some(1),Some(1),None), "{context}");
                            eq!(json::to_value(e).unwrap()["kind"] => "objective");
                        } else {
                            assert!(temporary, "{context}");
                            eq!((e.kind,e.entity_id,e.stacks) => (EffectKind::Temporary,None,None));
                        }
                    }
                }
            };
            // HAND progress cannot activate an objective.
            for (input, source, charge) in rows![
                (format!("+100 {id}\n:p={owner}\n:t=S\n:z=HAND\n:QUEST_PROGRESS=1\n:QUEST_PROGRESS_TOTAL=1\n@1 TURN=3"),None,false);
                (format!("+101 {id}e\n:p={owner}\n:t=ENCHANTMENT\n:z=PLAY\n@1 TURN=3"),None,true);
                ("@100 z=SECRET".into(),Some(owner),true)
            ] {
                run!(p,t,1; &input);
                check(&t, source, charge);
            }
            send!(t; &[E::ActionCheckpoint { entity_id: 90, block_seq: 9, is_play: true }]);
            for (eid, source) in [(101, Some(owner)), (100, None)] {
                run!(p,t,1; = "@{eid} z=GRAVEYARD");
                check(&t, source, false);
            }
            send!(t; &[E::ActionRollback { block_seq: 9 }]);
            check(&t, Some(owner), true);
            run!(p,t,1; "@100 z=SECRET\n@101 z=PLAY");
            run!(p,t,1; "@100 z=GRAVEYARD");
            check(&t, None, true);
            // Fresh source, no stale SECRET tags.
            t = ready(t);
            p = effect_parser();
            run!(p,t,1; = "+100 {id}\n:p={owner}\n:t=S\n:z=SECRET\n:QUEST_PROGRESS=1\n:QUEST_PROGRESS_TOTAL=1\n+101 {id}e\n:p={owner}\n:t=ENCHANTMENT\n:z=PLAY\n@1 TURN=3");
            run!(p,t,1; = "@100 p={}",3-owner);
            check(&t, Some(3 - owner), true);
        }
    }
    // Late objective identity; unknown progress.
    for owner in [1, 2] {
        t = ready(t);
        let mut p = effect_parser();
        run!(p,t,1; = "+100\n:p={owner}\n:t=S\n:z=SECRET\n@1 TURN=3");
        assert!(t.effects_vm().is_none());
        run!(p,t,1; "~100 AV_147\n@1 TURN=3");
        let read = |t: &Tracker| {
            let e = one_effect(t, owner);
            eq!((e.kind,e.entity_id) => (EffectKind::Objective,Some(100)));
            e
        };
        for (input, progress, total) in rows![
            ("",None,None); ("@100 QUEST_PROGRESS=0\n@100 QUEST_PROGRESS_TOTAL=3",Some(0),Some(3))
        ] {
            run!(p,t,1; input);
            let e = read(&t);
            eq!((e.progress,e.total,e.done) => (progress,total,None));
        }
        t.cs.my_player_id = 0;
        assert!(t.effects_vm().is_none());
        t.cs.my_player_id = 1;
        run!(p,t,1; "!100 CS2_029\n@1 TURN=3");
        assert!(t.effects_vm().is_none());
    }
}

#[test]
fn player_effects() {
    let mut t = prod();
    let data: json::Value = fixture_json("data/rules/deckAffect.json");
    let rules = data["playerEffects"].as_object().unwrap();
    let field = |v: &json::Value, key, default| v[key].as_str().unwrap_or(default).to_owned();
    let rows = hm_golden::json_rows(
        rules,
        &[
            ("cardId", ""),
            ("mode", "permanent"),
            ("target", "self"),
            ("unique", ""),
        ],
    );
    eq!(rows.len() => 208);
    // 清单锁定（HDT `EffectSystem` 列表外加 37.2 标准光环与艾维娜 / 泰兰德 / 死亡轮盘 / 阿纳克洛斯 / 窃魂者阿扎莉娜计数器，按行排序 + LF）；生命周期直接读取表内模式与作用方，洛欧塞布（敌方）与潮汐之王（双方）固定对齐卡文，并覆盖奔踏、塔兰吉的恩泽、子弹上膛与严厉判决。
    eq!(hm_core::util::sha256_hex(format!("{}\n",rows.join("\n")).as_bytes()) => "32fd70e848a246b6f5e802cb44c9a34c7f07f897eac53cf3905bd77855154b6f");
    for (id, want) in rows![("AT_061e", "temporary self"); ("FP1_030e", "temporary enemy"); ("VAC_524e", "temporary both"); ("CAP_404e", "temporary enemy"); ("TIME_EVENT_998e1", "temporary self")]
    {
        eq!(format!("{} {}", field(&rules[id], "mode", ""), field(&rules[id], "target", "self")) => want, "{id}");
    }
    for (id, rule) in rules {
        let input = match id.as_str() {
            "CATA_001e" => "CORE_CATA_001e",
            "NEW1_029e" => "VAN_NEW1_029e",
            _ => id,
        };
        let mode = field(rule, "mode", "permanent");
        let target = field(rule, "target", "self");
        let kind = match mode.as_str() {
            "permanent" => EffectKind::Permanent,
            "temporary" => EffectKind::Temporary,
            _ => EffectKind::Conditional,
        };
        let display = rule["cardId"].as_str().unwrap();
        let unique = rule["unique"].as_bool().unwrap() || mode == "spellSchools";
        for owner in [1, 2] {
            t = ready(t);
            let mut p = effect_parser();
            let check = |t: &Tracker, counts: [usize; 2]| {
                let vm = t.effects_vm().unwrap_or_default();
                for (side, list) in [(1, &vm.mine), (2, &vm.opp)] {
                    let n = match target.as_str() {
                        "both" => counts.iter().sum(),
                        "enemy" => counts[2 - side],
                        _ => counts[side - 1],
                    };
                    eq!(list.len() => usize::from(n>0), "{id} owner={owner} side={side} {counts:?}");
                    if let Some(e) = list.first() {
                        eq!((e.card_id.as_str(),e.kind,e.stacks) => (display,kind,(!unique && n>1).then_some(n as i64)), "{id}");
                        if matches!(id.as_str(), "AT_061e" | "CAP_406e" | "UNG_916e") {
                            let anchor =
                                &t.cs.effects[&e.entity_id.expect("hoverable effect entity")];
                            eq!((anchor.controller,anchor.card_id.as_str()) => (side as i64,id.as_str()), "{id}");
                        } else {
                            eq!(e.entity_id => None, "{id}");
                        }
                    }
                }
            };
            let counts = |a, b| if owner == 1 { [a, b] } else { [b, a] };
            let other = 3 - owner;
            for (log, a, b) in rows![
                (format!("+100 {input}\n:p={owner}\n:t=ENCHANTMENT\n:z=HAND\n@1 TURN=3"),0,0);
                ("@100 z=PLAY".into(),1,0);
                (format!("+101\n:p={owner}\n:t=ENCHANTMENT\n:z=PLAY\n@1 TURN=3"),1,0);
                (format!("~101 {input}\n@1 TURN=3"),2,0);
                (format!("~101 {input}\n@1 TURN=3"),2,0);
                (format!("+102 {input}\n:p={other}\n:t=ENCHANTMENT\n:z=PLAY\n@1 TURN=3"),2,1);
                (format!("@101 p={other}\n@1 TURN=3"),1,2);
                (format!("@101 p={owner}\n@1 TURN=3"),2,1)
            ] {
                run!(p,t,1; &log);
                check(&t, counts(a, b));
            }
            send!(t; &[E::ActionCheckpoint { entity_id: 90, block_seq: 9, is_play: true }]);
            for (log, n) in [("!101 CS2_029\n@1 TURN=3", 1), ("@100 z=GRAVEYARD", 0)] {
                run!(p,t,1; log);
                check(&t, counts(n, 1));
            }
            run!(p,t,1; "@102 z=GRAVEYARD");
            assert!(t.effects_vm().is_none());
            send!(t; &[E::ActionRollback { block_seq: 9 }]);
            check(&t, counts(2, 1));
            t.cs.my_player_id = 0;
            assert!(t.effects_vm().is_none(), "unknown local player: {id}");
        }
    }
}

/// `card-support-questions.md` Q17: Aviana / Tyrande counters live in the effects panel. The row's keywords
/// carry 「进度 x/3」 (Aviana counts remaining turns down, Tyrande counts spells cast); two live copies of
/// the same enchantment on one side give only the stack count.
#[test]
fn countdown_effects_show_progress() {
    let mut t = prod();
    let progress = |t: &Tracker, side, display: &str| {
        let e = one_effect(t, side);
        eq!(e.card_id.as_str() => display);
        e.keywords.as_ref().and_then(|keywords| {
            keywords
                .iter()
                .find(|v| v.key.as_deref() == Some("overlay.questProgress"))
                .map(|v| {
                    let v = v.vars.as_ref().unwrap();
                    format!(
                        "{}/{}",
                        v["x"].raw.as_ref().unwrap(),
                        v["y"].raw.as_ref().unwrap()
                    )
                })
        })
    };
    for side in [1, 2] {
        t = ready(t);
        let mut p = effect_parser();
        run!(p,t,1; = "+101 EDR_895t\n:t=ENCHANTMENT\n:p={side}\n:TAG_SCRIPT_DATA_NUM_1=3\n:z=PLAY\n@1 TURN=3");
        eq!(progress(&t,side,"EDR_895").as_deref() => Some("0/3"));
        for (n, want) in [(2, "1/3"), (1, "2/3")] {
            run!(p,t,1; = "@101 TAG_SCRIPT_DATA_NUM_1={n}");
            eq!(progress(&t,side,"EDR_895").as_deref() => Some(want));
        }
        run!(p,t,1; "@101 z=GRAVEYARD");
        assert!(t.effects_vm().is_none());
        // Tyrande's enchantment enters without the tag: definitions do not print zero.
        run!(p,t,1; = "+102 EDR_464e2\n:t=ENCHANTMENT\n:p={side}\n:z=PLAY\n@1 TURN=3");
        eq!(progress(&t,side,"EDR_464").as_deref() => Some("0/3"));
        run!(p,t,1; "@102 TAG_SCRIPT_DATA_NUM_1=1");
        eq!(progress(&t,side,"EDR_464").as_deref() => Some("1/3"));
        run!(p,t,1; = "+103 EDR_464e2\n:t=ENCHANTMENT\n:p={side}\n:z=PLAY\n@1 TURN=3");
        eq!(progress(&t,side,"EDR_464") => None);
        eq!(one_effect(&t, side).stacks => Some(2));
    }
}

#[test]
fn school_effects() {
    let mut t = prod();
    let read = |t: &Tracker, side| {
        let e = one_effect(t, side);
        eq!((e.card_id.as_str(), e.kind, e.stacks) => ("BE_337", EffectKind::Conditional, None));
        e.keywords.as_ref().map(|keywords| {
            keywords
                .iter()
                .map(|v| {
                    eq!(v.key.as_deref() => Some("overlay.schoolCharges"));
                    let v = v.vars.as_ref().unwrap();
                    let (_, school) = v["school"].key.as_ref().unwrap().rsplit_once('.').unwrap();
                    format!("{school}:{}", v["n"].raw.as_ref().unwrap())
                })
                .collect::<Vec<_>>()
                .join(" ")
        })
    };
    let all = "ARCANE:1 FIRE:1 FROST:1 NATURE:1 HOLY:1 SHADOW:1 FEL:1";
    for side in [1, 2] {
        t = ready(t);
        let mut p = effect_parser();
        for n in 1..=7 {
            let id = 100 + n;
            run!(p,t,1; = "+{id} BE_337e2\n:t=ENCHANTMENT\n:p={side}\n:TAG_SCRIPT_DATA_NUM_1={n}\n:z=PLAY\n@1 TURN=3");
        }
        eq!(read(&t,side).as_deref() => Some(all));
        send!(t; &[E::ActionCheckpoint { entity_id: 90, block_seq: 9, is_play: true }]);
        for (n, want) in [
            (6, "ARCANE:1 FIRE:1 FROST:1 NATURE:1 HOLY:1 FEL:1"),
            (2, "ARCANE:1 FROST:1 NATURE:1 HOLY:1 FEL:1"),
        ] {
            let id = 100 + n;
            run!(p,t,1; = "@{id} z=GRAVEYARD");
            eq!(read(&t,side).as_deref() => Some(want));
        }
        send!(t; &[E::ActionRollback { block_seq: 9 }]);
        eq!(read(&t,side).as_deref() => Some(all));
        for (id, n) in [(11, 2), (12, 0), (13, -1), (14, 99)] {
            run!(p,t,1; = "+{id}\n:t=ENCHANTMENT\n:p={side}\n:z=PLAY\n:TAG_SCRIPT_DATA_NUM_1={n}\n~{id} BE_337e2");
        }
        run!(p,t,1; = "+15 BE_337e2\n:p={side}\n:z=PLAY\n@1 TURN=3");
        // One charge of unknown school leaves the split unknown, not a partial list.
        eq!(read(&t,side) => None);
        run!(p,t,1; "@15 TAG_SCRIPT_DATA_NUM_1=5");
        eq!(read(&t,side) => None);
        for id in 12..=14 {
            run!(p,t,1; = "@{id} z=GRAVEYARD");
        }
        eq!(read(&t,side).as_deref() => Some("ARCANE:1 FIRE:2 FROST:1 NATURE:1 HOLY:2 SHADOW:1 FEL:1"));
        let history = rec::capture_reconnect_history(&t.cs);
        for id in (101..=107).chain(11..=15) {
            run!(p,t,1; = "@{id} z=PLAY\n@{id} z=GRAVEYARD");
        }
        assert!(t.effects_vm().is_none());
        rec::restore_reconnect_history(&mut t.cs, &history);
        assert!(t.effects_vm().is_none(), "stale");
    }
}

#[test]
fn assembled_matrix() {
    let mut t = prod();
    let rules = rules();
    let parts = &rules.assemble().components;
    eq!(parts["EX1_131"].en[0] => "Combo:");
    eq!(parts["BAR_551"].en[1] => "Draw a 1, 2, and 3-Cost spell.");
    eq!(parts.len() => 315);
    assert!(
        parts.contains_key("CORE_RLK_121"),
        "CORE_RLK_121 已补录进拼装组件表"
    );
    for id in "RLK_121 CORE_SW_047 SW_047 MEND_801 TIME_720 TLC_220".split_whitespace() {
        assert!(!parts.contains_key(id), "{id}");
    }
    eq!(parts["BE_207"].en[1] => "Give all minions in your hand +1 Attack.");
    for row in "EX1_131:BAR_551:-d FIR_927:FIR_952:ga BE_749:TIME_037:ga TIME_037:DINO_434:dg DINO_434:FIR_927:g- TLC_226:BE_749:d- BE_270:JAIL_462:d- JAIL_462:JAIL_379:d- JAIL_379:FIR_952:ga FIR_952:DINO_434:gg".split_whitespace() {
    let fields: Vec<_> = row.split(':').collect();
    let (top, bottom, kinds) = (fields[0], fields[1], fields[2].as_bytes());
    let a = t.cards.get(top).unwrap().dbf_id;
    let b = t.cards.get(bottom).unwrap().dbf_id;
    for (first, second, want) in rows![
        (a, b, Some([parts[top].en[0].as_str(), parts[bottom].en[1].as_str()]));
        ( 0, b, Some(["Taunt Deathrattle:", parts[bottom].en[1].as_str()]));
        (1, b, None);
        (a, 1, None);
        (1, 1, None);
        (0, 0, None);
    ] {
        t = ready(t);
        for pid in [1, 2] { t.cs.heroes.insert(pid, "HERO_07".into()); }
        t.deck.add(315, 1);
        let mut p = effect_parser();
        for (eid, owner, id, ty, z) in rows![
            (90, 1, "AV_337", "MINION", "HAND");
            (91, 2, "AV_337", "MINION", "HAND");
            (92, 1, "AV_337", "MINION", "PLAY");
            (93, 2, "BE_004p", "HERO_POWER", "PLAY");
        ] {
            run!(p, t, 1; = "+{eid} {id}
:t={ty}
:p={owner}
:z={z}
:CRAFTABLE_FIRST_HALF_DBID={first}
:CRAFTABLE_SECOND_HALF_DBID={second}
@1 TURN=3");
        }
        for (eid, side, text) in rows![
            (91, Opp, t.opp_vm().hand[0].assemble.clone());
            (92, Me, t.board_vm().unwrap().mine[0].assemble.clone());
        ] {
            let q = ctx(side, Some(eid));
            let detail = t.card_related_context("AV_337", Some(&q));
            eq!(detail.assemble => text);
            let pools = detail.dynamic_parts.unwrap_or_default();
            eq!(pools.len() => usize::from(first == a && kinds[0] != b'-') + usize::from(second == b && kinds[1] != b'-'));
            for pool in pools {
                let half = usize::from(pool.half - 1);
                eq!(format!("{:?}", pool.dynamic.kind).as_bytes()[0].to_ascii_lowercase() => kinds[half], "{row}");
                eq!(pool.source.card_id.as_str() => [top, bottom][half]);
            }
            eq!(text.map(|c| c.en) => want.map(|v| v.map(str::to_owned)));
            for (side, at) in [(if side == Me { Opp } else { Me }, 36000000), (side, 2)] {
                let mut bad = ctx(side, Some(eid));
                bad.match_started_at = at;
                let r = t.card_related_context("AV_337", Some(&bad));
                eq!((r.effect_id.as_deref(), r.assemble, r.dynamic_parts) => (Some("AV_337"), None, None));
            }
        }
        eq!(t.effects_vm().unwrap().opp[0].assemble.is_some() => first == a && second == b);
        run!(p, t, 1; "!90 EX1_131\n@1 TURN=4");
        assert!(!t.cs.assembled.contains_key(&90));
    }
    }
}

#[test]
fn sideboard() {
    let mut t = started(vec![
        card("ETC_080", 90749, "MINION"),
        card("JAIL_831", 125998, "MINION"),
        card("CS2_029", 315, "SPELL"),
    ])
    .with_rules(rules());
    t.deck.add(315, 2);
    for owner in [90749, 125998] {
        t.sideboards.insert(owner, [(315, 1)].into_iter().collect());
    }
    let mut p = effect_parser();
    log(
        &mut p,
        &mut t,
        &format!("{}\n{}", put(40, "CS2_029", 1, "S", "HAND"), play(40)),
    );
    eq!(sideboard_remaining(&t) => [1, 1], "main copy");
    send!(t; &json::from_value::<Vec<E>>(json::json!([
        {"type":"discover","choiceId":10,"playerId":1,"sourceCardId":"ETC_080","sourceEntityId":30,"cards":[{"entityId":171,"cardId":"CS2_029"}]},
        {"type":"discoverEnd","choiceId":10}
    ])).unwrap());
    eq!(sideboard_remaining(&t) => [1, 1], "not taken");
    log(
        &mut p,
        &mut t,
        &format!("{}\n@171 z=HAND", put(171, "CS2_029", 1, "S", "SETASIDE")),
    );
    eq!(sideboard_remaining(&t) => [0, 1], "ETC only");
    assert!(t.dynamic_related("ETC_080").unwrap().cards.is_empty());
    eq!(t.dynamic_related("JAIL_831").unwrap().cards.len() => 1);
    log(
        &mut p,
        &mut t,
        &format!("{}\n@171 z=HAND\n{}", play(171), play(171)),
    );
    eq!(sideboard_remaining(&t) => [0, 1]);
    let history = rec::capture_reconnect_history(&t.cs);
    let mut back = Default::default();
    rec::restore_reconnect_history(&mut back, &history);
    eq!(back.history.sideboard_taken => t.cs.history.sideboard_taken);
}

#[test]
fn damage_once() {
    for chunk in [1, 8, usize::MAX] {
        let mut p = P::new();
        let mut t = empty(vec![
            card("HERO_01", 1, "HERO"),
            card("CS2_168", 2, "MINION"),
        ]);
        send!(t; &header(&mut p));
        let body = "@GameEntity STEP=MAIN_READY
@GameEntity TURN=4
@2 CURRENT_PLAYER=1
+70 HERO_01
:t=H
:p=1
:z=PLAY
:HEALTH=30
:DAMAGE=0
:ARMOR=8
@2 HERO_ENTITY=70
+80 CS2_168
:t=M
:p=2
:z=PLAY
>ATTACK 80 70 -1
META_DATA - Meta=DAMAGE Data=3 InfoCount=1
    Info[0] = 70
@70 ARMOR=5
META_DATA - Meta=DAMAGE Data=7 InfoCount=1
    Info[0] = 70
@70 ARMOR=0
@70 DAMAGE=2
.
@70 ARMOR=4
@70 ARMOR=0
>POWER 70 0 -1
META_DATA - Meta=DAMAGE Data=5 InfoCount=1
    Info[0] = 70
@70 DAMAGE=7
.
@70 DAMAGE=9
%70 HERO_01
:DAMAGE=9
@3 CURRENT_PLAYER=1
@GameEntity TURN=5
META_DATA - Meta=DAMAGE Data=2 InfoCount=1
    Info[0] = 70
@70 DAMAGE=11
+90 EX1_287
:t=S
:p=1
:z=SECRET
>TRIGGER 90 0 SECRET
.
@90 z=GRAVEYARD
>TRIGGER 90 0 SECRET
@90 p=2
!90 EX1_289
.
+91
:t=S
:p=1
:z=SECRET
>TRIGGER 91 0 SECRET
~91 EX1_611
!91 EX1_610
.
>POWER 91 0
@91 z=GRAVEYARD
.
+92
:t=S
:p=1
:z=SECRET
>TRIGGER 92 0 SECRET
!92 EX1_289
~92 EX1_287
.
>PLAY 80 0
>TRIGGER 91 0 SECRET
.
.
>GAME_RESET 80 0
>TRIGGER 91 0 SECRET
.
.
+93 EX1_287
:t=ENCHANTMENT
:p=1
:z=PLAY
>TRIGGER 93 0 SECRET
.";
        let events = run!(p, t, chunk; body);
        eq!(events.iter().filter_map(|e| match e { E::Damage {amount,..} => Some(*amount), _=>None }).collect::<Vec<_>>() => [3,7,5,2]);
        eq!(t.cs.history.damage_on_turn.mine => 15);
        eq!(events.iter().filter_map(|e| match e { E::SecretTriggered { card_id, controller, .. } => { eq!(*controller => 1); Some(card_id.as_str()) }, _=>None }).collect::<Vec<_>>().join(" ") => "EX1_287 EX1_287 EX1_611  EX1_610");
        send!(t; &events
        .iter()
        .filter(|e| matches!(e,E::SecretTriggered {card_id,..} if card_id=="EX1_287"))
        .cloned()
        .collect::<Vec<_>>());
        eq!(t.counters_vm().unwrap().my_secrets_triggered => Some(4));
        let h = rec::capture_reconnect_history(&t.cs);
        let mut back = Default::default();
        rec::restore_reconnect_history(&mut back, &h);
        eq!(back.history.secret_triggers => t.cs.history.secret_triggers);
    }
}
#[test]
fn rewind() {
    for (source, ty) in rows![
        ("TIME_003", "MINION");
        ("TIME_014", "SPELL");
        ("END_000p", "HERO_POWER");
    ] {
        for player in [1, 2] {
            rewind_case(source, ty, player);
        }
    }
}
fn rewind_case(source: &str, ty: &str, player: i64) {
    let mut p = P::new();
    let mut t = empty(vec![
        card(source, 11, ty),
        card("CS2_168", 12, "MINION"),
        card("CS2_029", 13, "SPELL"),
    ]);
    send!(t; &header(&mut p));
    macro_rules! log { ($($args:tt)*) => {
        run!(p, t, usize::MAX; = $($args)*)
    }; }
    let pid = player + 1;
    let src_zone = if ty == "HERO_POWER" { "PLAY" } else { "HAND" };
    for (id, cid, zone, kind) in rows![
        (49, if ty == "HERO_POWER" { source } else { "" }, src_zone, ty);
        (60, "CS2_168", "PLAY", "MINION");
        (61, "CS2_029", "DECK", "SPELL");
    ] {
        log!(
            "+{id} {cid}
:z={zone}
:p={player}
:t={kind}
:HEALTH=2"
        );
    }
    log!(
        "@GameEntity STEP=MAIN_READY
@GameEntity TURN=4
@{pid} CURRENT_PLAYER=1
@{pid} p={player}
@{pid} 4288=3"
    );
    let play = format!("BLOCK_START BlockType=PLAY Entity=[entityName=S id=49 zone=PLAY zonePos=0 cardId={source} player={player}] EffectCardId= EffectIndex=0 Target=0 SubOption=-1");
    log!(
        ">PLAY 49 0 -1
@{pid} 4288=4
@{pid} RESOURCES_USED=3
~49 {source}
:t={ty}
:z=PLAY
@60 DAMAGE=2
@60 z=GRAVEYARD
@61 z=HAND
+62 CS2_029
:p={player}
:t=S
:z=HAND
."
    );
    let mut reset = log!(
        ">GAME_RESET 49 0 -1
RESET_GAME
@{pid} RESOURCES_USED=0"
    );
    for (id, zone) in [(49, src_zone), (60, "PLAY"), (61, "DECK")] {
        reset.extend(log!("FULL_ENTITY - Updating [entityName=R id={id} zone=PLAY zonePos=0 cardId= player={player}] CardID=
:z={zone}
:DAMAGE=0"));
    }
    reset.extend(log!("."));
    eq!(t.cs.leyline_effect_increase.get(&player) => Some(&3));
    eq!(reset.iter().filter(|e| matches!(e, E::ActionRollback { .. })).count() => 1);
    log!(
        "{play}
@{pid} RESOURCES_USED=3
~49 {source}
:t={ty}
:z=PLAY
:USED_REWIND=1
@61 z=HAND
."
    );
    if ty != "HERO_POWER" {
        log!(
            "@49 z=HAND
{play}
@49 z=PLAY
."
        );
    }
    log!(
        "@61 z=DECK
@60 z=GRAVEYARD
@60 z=PLAY"
    );
    let (played, drawn, died, shuffled, ghost) = rows![
        (&t.cs.played.mine, t.cs.history.cards_drawn.mine, t.cs.history.minions_died.mine, t.cs.history.shuffled.mine, t.cs.my_hand.contains_key(&62));
        (&t.cs.played.opp, t.cs.history.cards_drawn.opp, t.cs.history.minions_died.opp, t.cs.history.shuffled.opp, t.cs.opp_hand.contains_key(&62));
    ][usize::from(player == 2)];
    eq!((drawn, died, shuffled, ghost) => (1, 1, 1, false), "{source}, player={player}");
    eq!(played.get(source).copied().unwrap_or(0) => if ty == "HERO_POWER" { 0 } else { 2 });
}

/// The bundled snapshot keeps HearthstoneJSON's own mechanics: the supplemented facts are not in it,
/// the supplement table has them for the card's exact identity, and loading layers them on.
#[test]
fn facts() {
    use hm_contract::types::{TrackedMechanic, TRACKED_MECHANICS};
    use hm_core::markers::mechanic_markers;
    let cases: Vec<_> = "TIME_003:REWIND
TLC_107:KINDRED
CATA_156:HERALD
ETC_075:FINALE
SW_028:QUESTLINE
TIME_009:FABLED
TIME_005:FABLED_PLUS
JAIL_321:PREPARE
CATA_134:SHATTER
VAC_336:TOURIST
WW_382:MEGA_WINDFURY
GVG_007:CASTS_WHEN_DRAWN
TSC_007:IMMUNE_WHILE_ATTACKING
TSC_657:DORMANT
EDR_449:IMBUE
EDR_800:IMBUE
LOOT_306:RECRUIT
LOOT_314:RECRUIT
DRG_021:INVOKE
UNG_075:ADAPT
BE_702:ASSEMBLE
BE_702:COMBO
EDR_860:!IMBUE
EDR_264:!TAUNT
BT_737:!DORMANT
CORE_AT_075:!RECRUIT
BE_740:!TAUNT
DMF_054t:CORRUPTED_CARD
DMF_188:!CORRUPTED_CARD
EDR_846t2:!CORRUPTED_CARD"
        .lines()
        .map(|row| {
            let (id, tag) = row.split_once(':').unwrap();
            (id, tag.trim_start_matches('!'), !tag.starts_with('!'))
        })
        .collect();
    let table = fixture_json("crates/hm-data/data/card-mechanics.json");
    for locale in ["enUS", "zhCN"] {
        let snap = hm_golden::cards_fixture::read_snapshot(
            &repo_root().join(format!("data/cards-snapshot-{locale}.json.gz")),
        )
        .unwrap();
        eq!(snap.build => PAST_SETS_BUILD);
        let cards: Vec<_> = snap
            .cards
            .into_iter()
            .filter(|c| cases.iter().any(|(id, _, _)| *id == c.id))
            .collect();
        for &(id, tag, has) in &cases {
            let c = cards.iter().find(|c| c.id == id).unwrap();
            eq!(c.mechanics.as_ref().is_some_and(|m| m.iter().any(|v| v == tag)) => false, "{locale} snapshot {id} {tag}");
            let fact = &table["builds"][PAST_SETS_BUILD.to_string()]["cards"][id];
            eq!(fact["dbfId"].as_i64() == Some(c.dbf_id) && fact["mechanics"].as_array().is_some_and(|m| m.contains(&tag.into())) => has, "{locale} table {id} {tag}");
        }
        let dir = tempfile::tempdir().unwrap();
        for build in [255_026, PAST_SETS_BUILD, 999_999] {
            let mut db =
                hm_golden::cards_fixture::prepare_cards_cache(dir.path(), locale, &cards, build)
                    .unwrap();
            assert!(db.load_cache_only(locale));
            eq!(hm_core::CardsDb::past_pool(&db, &Default::default(), Some("MAGE")).is_some() => build == PAST_SETS_BUILD);
            for &(id, tag, has) in &cases {
                let c = db.get(id).unwrap();
                eq!(mechanic_markers(c.mechanics.as_deref().unwrap_or_default()).iter().any(|m| m.as_str() == tag) => has && build != 999_999, "{locale} {build} {id} {tag}");
                eq!(hm_core::CardsDb::mechanic_facts(&db, id) == hm_core::cards_db::MechanicFacts::Reviewed => build != 999_999, "{locale} {build} {id}");
            }
        }
    }
    let mut all = card("MARKERS", 999, "MINION");
    all.mechanics = Some(
        TRACKED_MECHANICS
            .iter()
            .map(|m| m.as_str().into())
            .collect(),
    );
    let mut t = started(vec![all.clone()]);
    let mut p = effect_parser();
    log(
        &mut p,
        &mut t,
        &format!("@1 STEP=MAIN_ACTION\n{}", put(90, &all.id, 2, "M", "HAND")),
    );
    eq!(t.opp_vm().hand[0].markers.as_deref() => Some(TRACKED_MECHANICS.as_slice()));
    log(
        &mut p,
        &mut t,
        &format!("@1 STEP=MAIN_ACTION\n{}", put(91, &all.id, 2, "M", "PLAY")),
    );
    eq!(t.opp_vm().summoned[0].markers.as_deref() => Some(TRACKED_MECHANICS.as_slice()));
    assert!(json::from_str::<TrackedMechanic>(r#""TRIGGER_VISUAL""#).is_err());
}

#[rustfmt::skip]
fn keys(t: &Tracker, view: &str, want: &str) -> String {
    let labels = match view {
        "hand" => {
            let markers = t.opp_vm().hand[0].markers.clone();
            eq!(markers.is_none() => want.is_empty());
            return markers.unwrap_or_default().iter().map(|m| m.as_str()).collect::<Vec<_>>().join(" ");
        }
        "board" => t.board_vm().expect(view).opp[0].keywords.clone(),
        "effect" => t.effects_vm().expect(view).mine[0].keywords.clone(),
        "hero" => t.game_vm().my_hero_keywords,
        "cleared" => { assert!(!t.cs.entity_keywords.contains_key(&90)); None }
        _ => unreachable!(),
    };
    labels.unwrap_or_default().into_iter().map(|v| v.key.expect(view)).collect::<Vec<_>>().join(" ")
}

#[test]
fn keywords() {
    for chunk in [1, 9] {
        let mut a = card("A", 9001, "MINION");
        a.mechanics = Some(vec!["TAUNT".into(), "BATTLECRY".into()]);
        let mut t = started(vec![
            a,
            card("B", 9002, "MINION"),
            card("CS2_106", 9003, "WEAPON"),
        ]);
        let mut p = P::new();
        send!(t; &header(&mut p));
        send!(t; &[E::LocalPlayer { player_id: 1, name: None }]);
        for step in "+90 A
:TAUNT=1
:BATTLECRY=1
:RUSH=0
:t=M
:z=HAND
:p=2
@1 TURN=3
?hand=TAUNT BATTLECRY

@90 TAUNT=0
@90 RUSH=1
+10 HERO_08
:t=H
:z=PLAY
:p=1
:HEALTH=30
:ELUSIVE=1
:DIVINE_SHIELD=1
@2 HERO_ENTITY=10
?hero=marker.DIVINE_SHIELD marker.ELUSIVE

>PLAY 90 0
@90 RUSH=0
@90 LIFESTEAL=1
@10 DIVINE_SHIELD=0
.
>GAME_RESET 90 0
.
?hand=RUSH BATTLECRY;hero=marker.DIVINE_SHIELD marker.ELUSIVE

!90 B
:TAUNT=0
:RUSH=0
:BATTLECRY=0
:LIFESTEAL=0
@90 COST=2
?hand=

@90 z=PLAY
@90 MEGA_WINDFURY=1
@90 RUSH=1
@90 FROZEN=1
?board=marker.RUSH marker.MEGA_WINDFURY overlay.boardFrozen

@90 SILENCED=1
@90 ELUSIVE=1
?board=marker.ELUSIVE overlay.boardFrozen overlay.boardSilence

FULL_ENTITY - Updating Entity=90 CardID=B
:ELUSIVE=1
:MEGA_WINDFURY=0
:RUSH=0
:SILENCED=1
@1 TURN=4
?board=marker.ELUSIVE overlay.boardFrozen overlay.boardSilence

@90 z=GRAVEYARD
?cleared=

+91 A
:t=M
:z=HAND
:p=1
:TAUNT=0
:CHARGE=1
+11 HERO_01
:t=H
:z=HAND
:p=1
:IMMUNE=1
@1 TURN=5
?hero=marker.DIVINE_SHIELD marker.ELUSIVE

@10 z=GRAVEYARD
@2 HERO_ENTITY=11
@11 z=PLAY
@11 HEALTH=40
?hero=marker.IMMUNE

+92 CS2_106
:t=W
:p=1
:z=PLAY
:LIFESTEAL=1
:DEATHRATTLE=1
@1 TURN=6
?effect=marker.DEATHRATTLE marker.LIFESTEAL"
            .split("\n\n")
        {
            let (text, checks) = step.rsplit_once("\n?").unwrap();
            run!(p, t, chunk; text);
            for check in checks.split(';') {
                let (view, want) = check.split_once('=').unwrap();
                let got = keys(&t, view, want);
                eq!(got => want, "{view}, chunk={chunk}");
            }
        }
    }
}

#[test]
fn assembly_boundaries() {
    use hm_core::tracker::live_assemble::{LiveAssembleEntity, LiveAssembly};
    let detail = |t: &Tracker| t.card_related_context("FIR_952", Some(&ctx(Me, Some(90))));
    let memory = memory_assembly();
    let entity = |c: hm_memory::protocol::AssembleEntity| LiveAssembleEntity {
        entity_id: c.entity_id.into(),
        controller: c.controller.into(),
        card_id: c.card_id,
        halves: c.halves.map(i64::from),
        target_id: c.target_id.into(),
    };
    let mut t = prod();
    macro_rules! live {
        ($v:expr) => {
            t.set_live_assembly($v)
        };
    }
    let mut state = LiveAssembly {
        generation: t.assembly_generation(),
        match_started_at: 36000000,
        choice_id: 7,
        source_entity_id: 70,
        target: entity(memory.target),
        choices: memory.choices.into_iter().map(entity).collect(),
        selected_entity_id: Some(90),
        hovered: Some((90, 1)),
    };
    t.cs.heroes.insert(1, "HERO_07".into());
    let mut p = effect_parser();
    log(
        &mut p,
        &mut t,
        &format!("{}\n@70 z=HAND", put(70, "FIR_952", 1, "M", "DECK")),
    );
    for mode in 0..7 {
        let mut s = state.clone();
        match mode {
            1 => s.match_started_at += 1,
            2 => s.target.controller = 2,
            3 => s.choices[0].target_id = 9,
            4 => s.choices[1].entity_id = 91,
            5 => s.hovered = Some((91, 1)),
            6 => s.choices[0].halves = [1, 1],
            _ => {}
        }
        live!(Some(s));
        eq!(t.discover_vm().is_some() => mode == 0, "live identity {mode}");
        if mode == 0 {
            let d = t.discover_vm().unwrap();
            eq!((d.cards[0].assemble_half,d.cards[1].assemble_half,d.cards[1].assemble_selected,d.cards[1].assemble_hovered) => (Some(2),Some(1),Some(true),Some(true)));
            eq!(detail(&t).dynamic_parts.unwrap().iter().map(|p| p.half).collect::<Vec<_>>() => [1,2]);
        }
    }
    for gate in 0..3 {
        live!(Some(state.clone()));
        match gate {
            0 => {
                live!(None);
            }
            1 => t.catchup = true,
            _ => t.set_now(Box::new(|| 36002000)),
        }
        assert!(t.discover_vm().is_none());
        let r = detail(&t);
        eq!((r.effect_id.as_deref(), r.assemble, r.dynamic_parts) => (Some("FIR_952"), None, None));
        t.catchup = false;
        t.set_now(Box::new(|| 36000000));
    }
    assert!(t.cs.assembled.is_empty(), "ephemeral state");
    let discover = E::Discover {
        originating_card_id: None,
        originating_entity_id: None,
        choice_id: 7,
        player_id: Some(1),
        source_card_id: Some("FIR_952".into()),
        source_entity_id: Some(70),
        cards: state
            .choices
            .iter()
            .map(|c| hm_core::events::DiscoverChoice {
                entity_id: c.entity_id,
                card_id: c.card_id.clone(),
                ..Default::default()
            })
            .collect(),
    };
    for setaside in [false, true] {
        if setaside {
            log(&mut p, &mut t, "@70 z=SETASIDE");
        }
        send!(t; std::slice::from_ref(&discover));
        for mode in 0..5 {
            let mut s = state.clone();
            match mode {
                1 => s.source_entity_id = 9,
                2 => s.choice_id = 8,
                3 => s.choices.swap(0, 1),
                4 => s.choices[0].card_id = "CS2_029".into(),
                _ => {}
            }
            live!(Some(s));
            eq!(detail(&t).dynamic_parts.is_some() => mode == 0, "log anchor {setaside}/{mode}");
        }
    }
    live!(Some(state.clone()));
    live!(None);
    assert!(t.discover_vm().is_none(), "concealed choice");
    live!(Some(state.clone()));
    assert!(t.discover_vm().is_some(), "reopen choice");
    send!(t; &[E::ActionCheckpoint { entity_id: 70, block_seq: 9, is_play: true }, E::DiscoverEnd { choice_id: Some(7), hidden_discover: None }]);
    log(&mut p, &mut t, "@70 z=HAND");
    live!(Some(state.clone()));
    assert!(t.discover_vm().is_none(), "closed choice");
    send!(t; &[E::ActionRollback { block_seq: 9 }]);
    let stale = state.clone();
    state.generation = t.assembly_generation();
    assert!(live!(Some(state.clone())));
    assert!(!live!(Some(stale)));
    assert!(t.discover_vm().is_some());
    t = ready(t);
    state.generation = t.assembly_generation();
    t.cs.heroes.insert(1, "HERO_07".into());
    p = effect_parser();
    log(
        &mut p,
        &mut t,
        &format!("{}\n@70 z=HAND", put(70, "FIR_952", 1, "M", "DECK")),
    );
    let mut unknown = state.clone();
    unknown.choices[1].halves = [i64::from(i32::MAX), 1];
    live!(Some(unknown));
    let unknown = detail(&t);
    assert!(unknown.assemble.is_none(), "unknown half");
    eq!(unknown.dynamic_parts.unwrap().iter().map(|p|p.half).collect::<Vec<_>>() => [2]);
    t.set_now(Box::new(|| 36001000));
    send!(t; &[json::from_str::<E>(r#"{"type":"gameStart"}"#).unwrap(), E::LocalPlayer { player_id: 1, name: None }]);
    live!(Some(state));
    assert!(t.discover_vm().is_none(), "previous game");
    t = ready(t);

    let parts = t
        .card_related_context("DINO_434", Some(&ctx(Me, None)))
        .dynamic_parts
        .unwrap();
    eq!(parts.len() => 2);
    for (part, ty, known) in
        rows![(&parts[0], "MINION", "EX1_008"); (&parts[1], "SPELL", "CS2_005")]
    {
        eq!(part.dynamic.cards.iter().any(|c| hm_core::card_id::strip_set_prefix(&c.card_id) == known) => true);
        eq!(part.dynamic.cards.iter().all(|c| c.cost == 1 && c.card_type.as_deref() == Some(ty)) => true);
    }
    let original: json::Value = fixture_json("data/rules/assemble.json");
    for mode in 0..6 {
        let mut data = original.clone();
        match mode {
            1 => data["relationsGameBuild"] = "old".into(),
            2 => data["relationsSourceSha256"] = "different".into(),
            3 => data["relationOverrides"]["FIR_952"]["staticHalf"] = 3.into(),
            4 => data["relationOverrides"]["FIR_952"]["halves"][0][0]["kind"] = "unreviewed".into(),
            5 => data["relationOverrides"]["BAD_ID"] = data["relationOverrides"]["FIR_952"].clone(),
            _ => {}
        }
        let rules = RuleSet::from_texts(&[("assemble.json".into(), data.to_string())].into());
        eq!(rules.assemble().relations_reviewed("FIR_952") => mode == 0, "review {mode}");
        assert!(!rules.assemble().relations_reviewed("UNKNOWN"));
    }
}

fn memory_assembly() -> hm_memory::protocol::AssembleState {
    use hm_memory::{
        mono::fixture::{node, Changing, Heap, OFF},
        Mem, Reader,
    };
    let mut h = Heap::new();
    let id = h.mono_string("FIR_952");
    let mut entities = Vec::new();
    let mut tag_storage = Vec::new();
    for (eid, first, second) in [(70, 0, 0), (91, 1, 0), (90, 0, 1)] {
        let tags = [
            (53, eid),
            (50, 1),
            (4572, first),
            (4573, second),
            (4694, if eid == 70 { 0 } else { 70 }),
        ];
        let (dict, arr) = h.int_dictionary(&tags);
        let tags = node(&mut h, "TagMap m_values", &[dict]);
        entities.push(node(&mut h, "Entity m_cardIdInternal m_tags", &[id, tags]));
        tag_storage.push((arr, dict + 32));
    }
    let cards: Vec<_> = entities[1..]
        .iter()
        .map(|e| node(&mut h, "Card m_entity", &[*e]))
        .collect();
    let array_list = h.list(&cards);
    let array = h.mem.read_ptr(array_list + 16).unwrap();
    let list = node(&mut h, "List _items _size _version", &[array, 2, 0]);
    let state = node(
        &mut h,
        "ChoiceState m_isFriendly? m_hideChoiceUI? m_choiceID m_sourceEntityId m_cards",
        &[1, 0, 7, 70, list],
    );
    let top = node(&mut h, "UIBButton m_interactionState", &[2]);
    let bottom = node(&mut h, "UIBButton m_interactionState", &[0]);
    let prop = node(
        &mut h,
        "AssembleChoiceParams m_choiceFirstHalfButton m_choiceSecondHalfButton",
        &[top, bottom],
    );
    let props_list = h.list(&[prop]);
    let props = h.mem.read_ptr(props_list + 16).unwrap();
    let manager=node(&mut h,"AssembleUIManager m_instance* m_isShowingAssembleUI? m_choicesConcealed? m_isPerformingOutroSequence? m_cachedChoiceState m_assembleTarget m_currentAssembleChoice m_assembleCardProperties",&[0,65537,0,0,state,entities[0],entities[2],props]);
    let cs = h.classes(&[("AssembleUIManager", manager)]);
    let read = |h: &Heap| Reader::new(&h.mem, &cs, OFF).read_assemble();
    let got = read(&h).unwrap().unwrap();
    eq!((got.target.entity_id,got.selected_entity_id,got.hovered.map(|h|(h.entity_id,h.half))) => (70,Some(90),Some((90,1))));
    eq!(got.choices.iter().map(|c|(c.entity_id,c.card_id.as_str())).collect::<Vec<_>>() => [(91,"FIR_952"),(90,"FIR_952")]);
    for (at, value, hidden) in [
        (manager + 32, 1, true),
        (state + 16, 0, true),
        (list + 24, 33, false),
        (entities[1] + 16, 0, false),
    ] {
        let old = h.mem.read_ptr(at).unwrap();
        h.mem.put_u64(at, value);
        if hidden {
            eq!(read(&h) => Ok(None));
        } else {
            assert!(read(&h).is_err());
        }
        h.mem.put_u64(at, old);
    }
    for (at, offset, error) in [
        (tag_storage[1].0 + 32, 44, "assemble:choicesChanged"),
        (tag_storage[1].1, 0, "assemble:choiceEntity"),
    ] {
        let changing = Changing::new(&h.mem, at, offset, &999_i32.to_le_bytes());
        eq!(Reader::new(&changing,&cs,OFF).read_assemble() => Err(error));
    }
    got
}
