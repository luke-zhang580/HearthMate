use crate::cards_db::CardData;
use crate::events::PowerEvent as E;
use crate::log::power::PowerLogParser as P;
use crate::test_support::scenario::{card, header, lines, power, ready};
use crate::test_support::MapCardsDb;
use crate::tracker::Tracker;
use indexmap::IndexSet;

const BOTH: [usize; 2] = [1, usize::MAX];

/// 第 3 回合我方回合：对手英雄 11 与两个未知奥秘 50 / 51，我方场上随从 60、手里法术 100。
const OPEN: &str = "@1 STEP=MAIN_READY
@1 TURN=3
@2 CURRENT_PLAYER=1
+11 HERO_08
:t=H
:p=2
:z=PLAY
+50
:t=S
:p=2
:z=SECRET
+51
:t=S
:p=2
:z=SECRET
+60 M1
:t=M
:p=1
:z=PLAY
+100 FB
:t=S
:p=1
:z=HAND";

/// 客户端内重连重打的 CREATE_GAME（第 3 回合我方回合），后接全量实体快照。
const RECREATE: &str = "CREATE_GAME
    GameEntity EntityID=1
        tag=CARDTYPE value=GAME
        tag=TURN value=3
        tag=STEP value=MAIN_ACTION
    Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]
        tag=CONTROLLER value=1
        tag=CARDTYPE value=PLAYER
        tag=CURRENT_PLAYER value=1
    Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]
        tag=CONTROLLER value=2
        tag=CARDTYPE value=PLAYER";

/// 施放 100 至公开法术区移动（尚无 BLOCK_END）。
const CAST_OPEN: &str = ">PLAY 100 0\n@100 z=PLAY\n@100 z=GRAVEYARD";

fn secret(id: &str, dbf_id: i64) -> CardData {
    CardData {
        mechanics: Some(vec!["SECRET".into()]),
        ..card(id, dbf_id, "SPELL")
    }
}

fn table(log: &str, chunk: usize) -> Tracker {
    let rules = crate::rules::RuleSet::load(
        &std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data/rules"),
    );
    let cards = MapCardsDb::from_cards([
        card("FB", 1, "SPELL"),
        card("M1", 2, "MINION"),
        secret("EX1_610", 3),
        secret("EX1_611", 4),
        secret("KAR_004", 5),
    ]);
    let mut t = ready(Tracker::new(Box::new(cards)).with_rules(Box::new(rules)));
    let mut p = P::new();
    t.feed_power_events(&header(&mut p), false, true);
    t.feed_power_events(
        &[E::LocalPlayer {
            player_id: 1,
            name: Some("Alice#111".into()),
        }],
        false,
        true,
    );
    power(&mut p, &mut t, &format!("{OPEN}\n{log}"), chunk);
    t
}

fn elims(t: &Tracker, entity_id: i64) -> IndexSet<String> {
    t.cs.active_secrets
        .get(&entity_id)
        .cloned()
        .unwrap_or_default()
}

#[test]
fn finished_spell_inference_survives_a_later_attack_trigger() {
    let log = format!(
        "{CAST_OPEN}\n.\n>ATTACK 60 11\n>TRIGGER 50 0 SECRET\n~50 EX1_611\n:z=GRAVEYARD\n.\n."
    );
    let [line, batch] = BOTH.map(|chunk| elims(&table(&log, chunk), 51));
    assert_eq!(line, batch);
    assert!(batch.contains("EX1_287"), "施法无响应：{batch:?}");
    assert!(!batch.contains("EX1_610"), "奥秘响应了这次攻击：{batch:?}");
}

/// 扰咒术：法术以随从为目标、封口未被反制才排除；以英雄为目标不排除。
#[test]
fn spellbender_needs_a_spell_on_a_minion() {
    for (target, on_minion) in [(60, true), (11, false)] {
        let log = format!(
            ">PLAY 100 {target}\n@100 CARD_TARGET={target}\n@100 z=PLAY\n@100 z=GRAVEYARD\n.\n@1 TURN=4\n@3 CURRENT_PLAYER=1"
        );
        let [line, batch] = BOTH.map(|chunk| elims(&table(&log, chunk), 51));
        assert_eq!(line, batch);
        assert!(batch.contains("EX1_287"), "target={target}: {batch:?}");
        assert_eq!(
            batch.contains("tt_010"),
            on_minion,
            "target={target}: {batch:?}"
        );
    }
}

#[test]
fn own_secret_trigger_keeps_inferences_about_opponent_secrets() {
    let log = format!(
        "+70 EX1_610\n:t=S\n:p=1\n:z=SECRET\n{CAST_OPEN}\n.\n@1 TURN=4\n@3 CURRENT_PLAYER=1\n>TRIGGER 70 0 SECRET\n@70 z=GRAVEYARD\n."
    );
    let [line, batch] = BOTH.map(|chunk| {
        let t = table(&log, chunk);
        (elims(&t, 51), t.cs.pending_secret_elims.len())
    });
    assert_eq!(line, batch);
    assert!(batch.0.contains("EX1_287"), "{:?}", batch.0);
}

#[test]
fn secret_answering_the_spell_voids_its_inference() {
    let log = format!("{CAST_OPEN}\n>TRIGGER 50 0 SECRET\n~50 KAR_004\n:z=GRAVEYARD\n.\n.");
    let [line, batch] = BOTH.map(|chunk| elims(&table(&log, chunk), 51));
    assert_eq!(line, batch);
    assert!(!batch.contains("EX1_287"), "{batch:?}");
}

/// 对手奥秘触发：直接成块，或嵌在我方随从的触发块里。
const SECRET_TRIGGERS: [&str; 2] = [
    "BLOCK_START BlockType=TRIGGER Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=50 zone=SECRET zonePos=1 cardId= player=2] EffectCardId=System.Collections.Generic.List`1[System.String] EffectIndex=0 Target=0 SubOption=-1 TriggerKeyword=SECRET
    SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=50 zone=SECRET zonePos=1 cardId= player=2] CardID=EX1_295
        tag=CONTROLLER value=2
        tag=CARDTYPE value=SPELL
        tag=ZONE value=SECRET
    TAG_CHANGE Entity=[entityName=Ice Block id=50 zone=SECRET zonePos=1 cardId=EX1_295 player=2] tag=ZONE value=GRAVEYARD
BLOCK_END",
    "BLOCK_START BlockType=TRIGGER Entity=[entityName=M1 id=60 zone=PLAY zonePos=1 cardId=M1 player=1] EffectCardId=System.Collections.Generic.List`1[System.String] EffectIndex=0 Target=0 SubOption=-1 TriggerKeyword=TRIGGER_VISUAL
    BLOCK_START BlockType=TRIGGER Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=50 zone=SECRET zonePos=1 cardId= player=2] EffectCardId=System.Collections.Generic.List`1[System.String] EffectIndex=0 Target=0 SubOption=-1 TriggerKeyword=SECRET
        SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=50 zone=SECRET zonePos=1 cardId= player=2] CardID=EX1_295
            tag=CONTROLLER value=2
            tag=CARDTYPE value=SPELL
            tag=ZONE value=SECRET
        TAG_CHANGE Entity=[entityName=Ice Block id=50 zone=SECRET zonePos=1 cardId=EX1_295 player=2] tag=ZONE value=GRAVEYARD
    BLOCK_END
BLOCK_END",
];

/// 同一段触发放在法术自己的 PLAY 块里是回应，放在 PLAY 封口之后的根块里不是。
#[test]
fn secret_trigger_root_decides_the_spell_inference() {
    for trigger in SECRET_TRIGGERS {
        for (log, answered) in [
            (format!("{CAST_OPEN}\n{trigger}\n."), true),
            (format!("{CAST_OPEN}\n.\n{trigger}"), false),
        ] {
            let [line, batch] = BOTH.map(|chunk| {
                let t = table(&log, chunk);
                (
                    elims(&t, 51),
                    t.cs.history.secret_triggers.get(&2).map(|s| s.len()),
                )
            });
            assert_eq!(line, batch, "{log}");
            let (elims, triggers) = batch;
            assert_eq!(triggers, Some(1), "{log}");
            assert_eq!(elims.contains("EX1_287"), !answered, "{log}\n{elims:?}");
        }
    }
}

/// 根动作里嵌套的施放，已封口而根动作未结束：同一根动作里的奥秘触发仍可能是在回应它；
/// 根动作结束后没有触发，就在下一个动作边界落定。
#[test]
fn nested_cast_waits_for_its_root_action() {
    let nested = ">POWER 60 0\n>PLAY 100 0\n@100 z=PLAY\n@100 z=GRAVEYARD\n.";
    let answered = format!("{nested}\n>TRIGGER 50 0 SECRET\n~50 KAR_004\n:z=GRAVEYARD\n.\n.");
    let unanswered = format!("{nested}\n.\n>ATTACK 60 11\n.");
    for (log, inferred) in [(answered, false), (unanswered, true)] {
        let [line, batch] = BOTH.map(|chunk| elims(&table(&log, chunk), 51));
        assert_eq!(line, batch, "{log}");
        assert_eq!(batch.contains("EX1_287"), inferred, "{log}\n{batch:?}");
    }
}

#[test]
fn unsealed_play_is_unknown_after_reconnect() {
    let reconnect = E::GameStart {
        synthesized: None,
        reconnect: Some(true),
        log_time: None,
    };
    let [line, batch] = BOTH.map(|chunk| {
        let mut t = table(CAST_OPEN, chunk);
        assert_eq!(t.cs.history.pending_spell_casts.len(), 1, "PLAY 尚未封口");
        assert!(!t.cs.pending_secret_elims.is_empty());
        t.feed_power_events(std::slice::from_ref(&reconnect), false, true);
        let after_reconnect = (
            t.cs.history.pending_spell_casts.len(),
            t.cs.pending_secret_elims.len(),
        );
        let turns = [(4, 2), (5, 1)].map(|(turn, current_player_id)| E::Turn {
            turn,
            current_player_id,
        });
        t.feed_power_events(&turns, false, true);
        (
            after_reconnect,
            t.cs.history.pending_spell_casts.len(),
            t.cs.history.unconfirmed_spells.mine.clone(),
            t.counters_vm().map(|c| c.my_spells_played),
        )
    });
    assert_eq!(line, batch);
    let (after_reconnect, pending, unconfirmed, spells_played) = batch;
    assert_eq!(after_reconnect, (0, 0));
    assert_eq!(pending, 0);
    assert_eq!(unconfirmed.get("FB"), Some(&1), "结果未知");
    assert_eq!(spells_played, Some(0));
}

#[test]
fn unsealed_play_is_unknown_after_leaving_and_reconnecting() {
    let [line, batch] = BOTH.map(|chunk| {
        let mut t = table(CAST_OPEN, chunk);
        t.on_scene(Some("GAMEPLAY".into()));
        t.on_scene(Some("HUB".into()));
        t.feed_power_events(
            &[
                E::GameStart {
                    synthesized: None,
                    reconnect: Some(true),
                    log_time: None,
                },
                E::LocalPlayer {
                    player_id: 1,
                    name: Some("Alice#111".into()),
                },
                E::Turn {
                    turn: 3,
                    current_player_id: 1,
                },
            ],
            false,
            true,
        );
        (
            t.cs.history.pending_spell_casts.len(),
            t.cs.history.unconfirmed_spells.mine.clone(),
            t.spell_results_lost(true),
        )
    });
    assert_eq!(line, batch);
    let (pending, unconfirmed, lost) = batch;
    assert_eq!(pending, 0);
    assert_eq!(unconfirmed.get("FB"), Some(&1), "结果未知");
    assert!(lost);
}

/// 手里有持有期 oracle 101 时施放 100，再嵌套到解析器块栈上限（64 层）：PLAY 被驱逐，再也封不了口。
fn abandoned_cast(chunk: usize) -> Tracker {
    let log = format!(
        "+101 TSC_087\n:t=M\n:p=1\n:z=HAND\n{CAST_OPEN}\n{}",
        ">POWER 1 0\n".repeat(64)
    );
    table(&log, chunk)
}

#[test]
fn abandoned_cast_moves_to_the_unknown_bucket() {
    let [line, batch] = BOTH.map(|chunk| {
        let t = abandoned_cast(chunk);
        (
            t.cs.history.pending_spell_casts.len(),
            t.cs.history.unconfirmed_spells.mine.clone(),
            t.spell_results_lost(true),
            t.cs.play_timeline.has_gap(),
        )
    });
    assert_eq!(line, batch);
    let (pending, unconfirmed, lost, gap) = batch;
    assert_eq!(pending, 0, "不等回合结束");
    assert_eq!(unconfirmed.get("FB"), Some(&1));
    assert!(lost && gap);
}

#[test]
fn abandoned_cast_voids_its_secret_inference() {
    let [line, batch] = BOTH.map(|chunk| {
        let t = abandoned_cast(chunk);
        (
            t.cs.pending_secret_elims.iter().any(|p| p.play.is_some()),
            elims(&t, 51),
        )
    });
    assert_eq!(line, batch);
    assert!(!batch.0, "推断不滞留");
    assert!(!batch.1.contains("EX1_287"), "{:?}", batch.1);
}

#[test]
fn abandoned_cast_leaves_held_history_incomplete() {
    let [line, batch] = BOTH.map(|chunk| {
        let t = abandoned_cast(chunk);
        t.cs.held_spell_casts
            .get(&101)
            .map(|r| (r.spells.clone(), r.pending.len(), r.incomplete))
    });
    assert_eq!(line, batch);
    assert_eq!(batch, Some((Vec::new(), 0, true)));
}

/// 法术的持有期记录只由 `record_spell_cast` 按真实封口观测记一次——施放 FB 封口后，
/// 手里的持有期 oracle 101 恰好记到一条 FB，没有别处再补一条「已成功」的重复记录。
#[test]
fn a_sealed_cast_is_held_exactly_once() {
    let log = format!("+101 TSC_087\n:t=M\n:p=1\n:z=HAND\n{CAST_OPEN}\n.");
    let [line, batch] = BOTH.map(|chunk| {
        let t = table(&log, chunk);
        t.cs.held_spell_casts
            .get(&101)
            .map(|r| (r.spells.clone(), r.pending.len(), r.incomplete))
    });
    assert_eq!(line, batch);
    assert_eq!(batch, Some((vec!["FB".to_owned()], 0, false)));
}

#[test]
fn held_spell_excludes_hand_entries_from_the_same_cast() {
    let log = "+101 TSC_087
:t=M
:p=1
:z=HAND
+102 M1
:t=M
:p=1
:z=HAND
+103 TSC_087
:t=M
:p=1
:z=HAND
+105 TSC_087
:t=M
:p=2
:z=HAND
+110 FB
:202=5
:p=1
:z=HAND
>PLAY 110 0
@110 z=PLAY
>POWER 110 0
+104 TSC_087
:t=4
:p=1
:z=HAND
~101 TSC_087
!102 TSC_087
@103 z=SETASIDE
@103 z=HAND
@105 p=1
.
@110 z=GRAVEYARD
.
+111 SECOND
:t=5
:p=1
:z=HAND
>PLAY 111 0
@111 z=PLAY
@111 z=GRAVEYARD
.";
    for chunk in BOTH {
        let t = table(log, chunk);
        assert_eq!(t.cs.held_spell_casts[&101].spells, ["FB", "SECOND"]);
        for id in [102, 103, 104, 105] {
            assert_eq!(t.cs.held_spell_casts[&id].spells, ["SECOND"], "{id}");
        }
    }
}

#[test]
fn unsealed_play_is_unknown_once_its_turn_ends() {
    let log = format!("{CAST_OPEN}\n@1 TURN=4\n@3 CURRENT_PLAYER=1");
    let [line, batch] = BOTH.map(|chunk| {
        let t = table(&log, chunk);
        (
            t.cs.history.pending_spell_casts.len(),
            t.cs.pending_secret_elims.iter().any(|p| p.play.is_some()),
            t.cs.history.unconfirmed_spells.mine.clone(),
            (
                t.cs.play_timeline.complete(true),
                t.cs.play_timeline.has_gap(),
            ),
        )
    });
    assert_eq!(line, batch);
    assert_eq!(batch.0, 0);
    assert!(!batch.1, "施法的推断不滞留");
    assert_eq!(batch.2.get("FB"), Some(&1), "结果未知");
    assert_eq!(batch.3, (false, true), "施放历史有缺口");
}

#[test]
fn reconnect_snapshot_drops_state_lost_while_disconnected() {
    let mut t = ready(Tracker::new(Box::new(MapCardsDb::from_cards([
        card("HERO_01", 1, "HERO"),
        card("M1", 2, "MINION"),
    ]))));
    let mut p = P::new();
    t.feed_power_events(&header(&mut p), false, true);
    t.feed_power_events(
        &[E::LocalPlayer {
            player_id: 1,
            name: Some("Alice#111".into()),
        }],
        false,
        true,
    );
    power(
        &mut p,
        &mut t,
        "@1 STEP=MAIN_READY
@1 TURN=3
@2 CURRENT_PLAYER=1
+10 HERO_01
:t=H
:p=1
:z=PLAY
:HEALTH=30
:DAMAGE=4
:ARMOR=5
+60 M1
:t=M
:p=1
:z=PLAY
:TAUNT=1
:DIVINE_SHIELD=1
+80 M1
:t=M
:p=1
:z=HAND
:ATK=5
@1 STEP=MAIN_ACTION",
        1,
    );
    assert_eq!(t.cs.entity_keywords[&60].get("DIVINE_SHIELD"), Some(&true));
    assert_eq!(t.cs.hand_attack.get(&80), Some(&5));
    assert!(t.cs.hero_vitals[&1].armor_known);
    power(
        &mut p,
        &mut t,
        &format!(
            "{RECREATE}
+10 HERO_01
:t=H
:p=1
:z=PLAY
:HEALTH=30
+60 M1
:t=M
:p=1
:z=PLAY
:TAUNT=1
+80 M1
:t=M
:p=1
:z=HAND
@1 STEP=MAIN_ACTION"
        ),
        usize::MAX,
    );
    let keywords = t.cs.entity_keywords.get(&60).cloned().unwrap_or_default();
    assert_ne!(keywords.get("DIVINE_SHIELD"), Some(&true), "{keywords:?}");
    assert_eq!(keywords.get("TAUNT"), Some(&true));
    let board = t.board_vm().expect("场上有随从");
    let minion = board
        .mine
        .iter()
        .find(|m| m.entity_id == 60)
        .expect("随从 60 仍在场");
    assert_eq!((minion.divine_shield, minion.taunt), (None, Some(true)));
    assert_eq!(t.cs.hand_attack.get(&80), None);
    let hero = t.cs.hero_vitals[&1];
    assert_eq!(
        (hero.health, hero.damage, hero.armor_known),
        (Some(30), 0, false)
    );
}

/// 开局发进牌库的已知牌 70（卡面 X）之后带上费用 3；再由 `CHANGE_ENTITY` 以新身份 Y 移到手里：
/// 换身份的区移动作废旧费用，解析器随后按新身份重新发布费用 5。两步分开喂，先验「作废」
/// 再验「重发」——合在一批里看不出旧费用有没有被清掉，只会被 5 盖住。
#[test]
fn identity_change_on_a_zone_move_clears_the_cached_cost() {
    let mut t = ready(Tracker::new(Box::new(MapCardsDb::default())));
    let mut p = P::new();
    t.feed_power_events(&header(&mut p), false, true);
    t.feed_power_events(
        &[E::LocalPlayer {
            player_id: 1,
            name: Some("Alice#111".into()),
        }],
        false,
        true,
    );
    power(
        &mut p,
        &mut t,
        "+70 X\n:p=1\n:z=DECK\n@1 STEP=MAIN_READY\n@70 COST=3",
        usize::MAX,
    );
    assert_eq!(t.cs.entity_cost.get(&70), Some(&3));
    let moved = lines(&mut p, "!70 Y\n:COST=5\n:z=HAND\n@1 STEP=MAIN_ACTION");
    let zone_at = moved
        .iter()
        .position(|e| {
            matches!(
                e,
                E::Zone {
                    entity_id: 70,
                    identity_changed: true,
                    ..
                }
            )
        })
        .expect("换身份的区移动");
    t.feed_power_events(&moved[..=zone_at], false, true);
    assert_eq!(
        t.cs.entity_cost.get(&70),
        None,
        "换身份的区移动作废旧身份的费用"
    );
    assert!(t.cs.deck_model_tainted.mine, "牌库里的牌变形了");
    t.feed_power_events(&moved[zone_at + 1..], false, true);
    assert_eq!(
        t.cs.entity_cost.get(&70),
        Some(&5),
        "解析器随后按新身份重新发布费用"
    );
}

#[test]
fn turn_end_lands_a_finished_spell_inference() {
    let log = format!(
        "{CAST_OPEN}\n.\n@1 TURN=4\n@3 CURRENT_PLAYER=1\n>TRIGGER 50 0 SECRET\n~50 EX1_611\n:z=GRAVEYARD\n."
    );
    let [line, batch] = BOTH.map(|chunk| elims(&table(&log, chunk), 51));
    assert_eq!(line, batch);
    assert!(batch.contains("EX1_287"), "施法无响应：{batch:?}");
}

/// 圣盾随从 60 → 客户端内重连 → 快照只列 TAUNT：圣盾是未知，不是“没有”，也不回落到牌面。
#[test]
fn reconnect_snapshot_leaves_unlisted_keywords_unknown() {
    let before = "@1 STEP=MAIN_READY
@1 TURN=3
@2 CURRENT_PLAYER=1
+60 K1
:t=M
:p=1
:z=PLAY
:TAUNT=1
:DIVINE_SHIELD=1
+80 K1
:t=M
:p=1
:z=HAND
:TAUNT=1
:DIVINE_SHIELD=1
+90
:t=M
:p=2
:z=HAND
@1 STEP=MAIN_ACTION";
    let after = format!(
        "{RECREATE}
+60 K1
:t=M
:p=1
:z=PLAY
:TAUNT=1
+80 K1
:t=M
:p=1
:z=HAND
+90
:t=M
:p=2
:z=HAND
@1 STEP=MAIN_ACTION"
    );
    let read = |t: &Tracker| {
        let hand = t.cs.keywords_unlisted(80);
        let board = t
            .board_vm()
            .and_then(|b| b.mine.into_iter().find(|m| m.entity_id == 60))
            .map(|m| (m.keywords, m.divine_shield, m.taunt));
        (
            t.cs.keywords_unlisted(60),
            hand,
            board,
            t.secret_ctx().actor_minions_in_play,
            t.cs.entity_keywords.get(&90).cloned(),
        )
    };
    let [line, batch] = BOTH.map(|chunk| {
        let mut t = ready(Tracker::new(Box::new(MapCardsDb::from_cards([CardData {
            mechanics: Some(vec!["TAUNT".into(), "DIVINE_SHIELD".into()]),
            ..card("K1", 2, "MINION")
        }]))));
        let mut p = P::new();
        t.feed_power_events(&header(&mut p), false, true);
        t.feed_power_events(
            &[E::LocalPlayer {
                player_id: 1,
                name: Some("Alice#111".into()),
            }],
            false,
            true,
        );
        power(&mut p, &mut t, before, chunk);
        let live = read(&t);
        power(&mut p, &mut t, &after, chunk);
        let redefined = read(&t);
        power(&mut p, &mut t, "@80 TAUNT=1", chunk);
        (live, redefined, read(&t).1)
    });
    assert_eq!(line, batch);
    let (live, redefined, retagged) = batch;
    let both = vec![
        hm_contract::presentation::UiText::key("marker.TAUNT"),
        hm_contract::presentation::UiText::key("marker.DIVINE_SHIELD"),
    ];
    assert_eq!(
        live,
        (
            false,
            false,
            Some((Some(both), Some(true), Some(true))),
            Some(1),
            None
        ),
        "现场看到的完整定义照常"
    );
    let (unlisted, hand, board, actor, hidden) = redefined;
    assert!(unlisted);
    assert!(hand, "快照重新定义的公开手牌关键词未知");
    assert!(retagged, "补发的 TAUNT 只是其中一部分");
    assert_eq!(
        board,
        Some((None, None, Some(true))),
        "关键词列表只知道一部分就不给；圣盾不显示"
    );
    assert_eq!(actor, None, "休眠与否未知，我方可作目标的随从数不出");
    assert_eq!(hidden, None, "未公开的手牌不是完整定义");
}

/// 客户端内重连快照重放 `entities`（场景行）：另起一个解析器从 [`RECREATE`] 重放，只把带
/// `synthesized_snapshot` 的区移动喂给 `t`（与 `tracker::tests::opp_secret_and_minion` 同口径，
/// 重连开局本身不喂，隔离快照重定义），返回重放后的解析器供快照之后的日志行使用。
fn replay_snapshot(t: &mut Tracker, entities: &str) -> P {
    let mut p = P::new();
    let redefined: Vec<E> = lines(
        &mut p,
        &format!("{RECREATE}\n{entities}\n@1 STEP=MAIN_ACTION"),
    )
    .into_iter()
    .filter(|e| {
        matches!(
            e,
            E::Zone {
                synthesized_snapshot: true,
                ..
            }
        )
    })
    .collect();
    t.feed_power_events(&redefined, false, true);
    p
}

/// 场上随从 60（嘲讽 + 圣盾）与手牌 80（嘲讽），之后取一个动作检查点（块序 7），
/// 再由快照重放把两者重新定义一次；返回重放后的解析器。
fn snapshot_redefined_after_checkpoint(chunk: usize) -> (Tracker, P) {
    let mut t = ready(Tracker::new(Box::new(MapCardsDb::from_cards([card(
        "K1", 2, "MINION",
    )]))));
    let mut p = P::new();
    t.feed_power_events(&header(&mut p), false, true);
    t.feed_power_events(
        &[E::LocalPlayer {
            player_id: 1,
            name: Some("Alice#111".into()),
        }],
        false,
        true,
    );
    power(
        &mut p,
        &mut t,
        "@1 STEP=MAIN_READY
@1 TURN=3
@2 CURRENT_PLAYER=1
+60 K1
:t=M
:p=1
:z=PLAY
:TAUNT=1
:DIVINE_SHIELD=1
+80 K1
:t=M
:p=1
:z=HAND
:TAUNT=1
@1 STEP=MAIN_ACTION",
        chunk,
    );
    let checkpoint = E::ActionCheckpoint {
        entity_id: 80,
        block_seq: 7,
        is_play: true,
    };
    t.feed_power_events(&[checkpoint], false, true);
    let p = replay_snapshot(
        &mut t,
        "+60 K1\n:t=M\n:p=1\n:z=PLAY\n+80 K1\n:t=M\n:p=1\n:z=HAND",
    );
    (t, p)
}

#[test]
fn rollback_restores_partial_keywords_with_the_keyword_table() {
    let [line, batch] = BOTH.map(|chunk| {
        let (mut t, _) = snapshot_redefined_after_checkpoint(chunk);
        let redefined = (t.cs.keywords_unlisted(60), t.cs.keywords_unlisted(80));
        t.feed_power_events(&[E::ActionRollback { block_seq: 7 }], false, true);
        (
            redefined,
            t.cs.keywords_unlisted(60),
            t.cs.entity_keywords.get(&60).cloned(),
        )
    });
    assert_eq!(line, batch);
    let (redefined, unlisted, keywords) = batch;
    assert_eq!(redefined, (true, true));
    assert!(!unlisted, "回到快照之前");
    let keywords = keywords.unwrap_or_default();
    assert_eq!(
        (keywords.get("TAUNT"), keywords.get("DIVINE_SHIELD")),
        (Some(&true), Some(&true))
    );
}

/// 快照之后 60 阵亡、80 在手里变形（`CHANGE_ENTITY`，解析器发出换身份的揭示）。
#[test]
fn leaving_or_transforming_forgets_partial_keywords_with_the_keyword_table() {
    let [line, batch] = BOTH.map(|chunk| {
        let (mut t, mut p) = snapshot_redefined_after_checkpoint(chunk);
        assert!(t.cs.keywords_unlisted(60) && t.cs.keywords_unlisted(80));
        power(
            &mut p,
            &mut t,
            "@60 z=GRAVEYARD\n!80 K2\n:z=HAND\n@1 STEP=MAIN_ACTION",
            chunk,
        );
        [60, 80].map(|id| {
            (
                t.cs.keywords_unlisted(id),
                t.cs.entity_keywords.contains_key(&id),
            )
        })
    });
    assert_eq!(line, batch);
    assert_eq!(batch, [(false, false); 2]);
}

/// 断线前：我方随从 60 受伤 2、62 攻击 4；对手随从 61 受伤 1；双方武器 70 / 71 各受伤 1。
/// 重连快照不打印值为 0 的标签：60 被治满、62 攻击被降到 0 都不会以 0 出现。
#[test]
fn reconnect_snapshot_does_not_keep_combat_values_it_left_out() {
    let before = "@1 STEP=MAIN_READY
@1 TURN=3
@2 CURRENT_PLAYER=1
+60 M1
:t=M
:p=1
:z=PLAY
:ATK=3
:HEALTH=5
+61 M1
:t=M
:p=2
:z=PLAY
:ATK=2
:HEALTH=4
+62 M1
:t=M
:p=1
:z=PLAY
:ATK=4
:HEALTH=2
+70 W1
:t=W
:p=1
:z=PLAY
:ATK=3
:DURABILITY=2
+71 W1
:t=W
:p=2
:z=PLAY
:ATK=2
:DURABILITY=3
@60 DAMAGE=2
@61 DAMAGE=1
@70 DAMAGE=1
@71 DAMAGE=1
@1 STEP=MAIN_ACTION";
    let after = format!(
        "{RECREATE}
+60 M1
:t=M
:p=1
:z=PLAY
:ATK=3
:HEALTH=5
+61 M1
:t=M
:p=2
:z=PLAY
:ATK=2
:HEALTH=4
:DAMAGE=3
+62 M1
:t=M
:p=1
:z=PLAY
:HEALTH=2
+70 W1
:t=W
:p=1
:z=PLAY
:ATK=3
:DURABILITY=2
+71 W1
:t=W
:p=2
:z=PLAY
:ATK=2
:DURABILITY=3
:DAMAGE=2
@1 STEP=MAIN_ACTION"
    );
    let read = |t: &Tracker| {
        let board = t.board_vm().unwrap_or_default();
        let minion = |id: i64| {
            board
                .mine
                .iter()
                .chain(&board.opp)
                .find(|m| m.entity_id == id)
                .map(|m| (m.atk, m.health))
        };
        let effects = t.effects_vm().unwrap_or_default();
        let weapon = |mine: bool| {
            let side = if mine { &effects.mine } else { &effects.opp };
            side.iter()
                .find(|e| e.kind == hm_contract::types::EffectKind::Weapon)
                .map(|e| (e.durability, e.damage, e.atk_durability.clone()))
        };
        (
            [minion(60), minion(61), minion(62), minion(63)],
            [weapon(true), weapon(false)],
        )
    };
    let text = |s: &str| Some(hm_contract::presentation::UiText::raw(s));
    let [line, batch] = BOTH.map(|chunk| {
        let mut t = ready(Tracker::new(Box::new(MapCardsDb::from_cards([
            card("M1", 2, "MINION"),
            card("W1", 3, "WEAPON"),
        ]))));
        let mut p = P::new();
        t.feed_power_events(&header(&mut p), false, true);
        t.feed_power_events(
            &[E::LocalPlayer {
                player_id: 1,
                name: Some("Alice#111".into()),
            }],
            false,
            true,
        );
        power(&mut p, &mut t, before, chunk);
        let live = read(&t);
        power(&mut p, &mut t, &after, chunk);
        let redefined = read(&t);
        power(
            &mut p,
            &mut t,
            ">TRIGGER 60 0\n@60 DAMAGE=0\n@70 DAMAGE=0\n+63 M1\n:t=M\n:p=1\n:z=PLAY\n:ATK=1\n:HEALTH=1\n.",
            chunk,
        );
        (live, redefined, read(&t))
    });
    assert_eq!(line, batch);
    let (live, redefined, retagged) = batch;
    assert_eq!(
        live,
        (
            [
                Some((Some(3), Some(3))),
                Some((Some(2), Some(3))),
                Some((Some(4), Some(2))),
                None
            ],
            [
                Some((Some(2), Some(1), text("3/1"))),
                Some((Some(3), Some(1), text("2/2")))
            ],
        )
    );
    assert_eq!(
        redefined,
        (
            [
                Some((Some(3), None)),
                Some((Some(2), Some(1))),
                Some((None, None)),
                None
            ],
            [
                Some((None, None, text("3"))),
                Some((Some(3), Some(2), text("2/1")))
            ],
        ),
        "快照没给的伤害 / 攻击是未知，给了的照用"
    );
    assert_eq!(
        retagged.0[0],
        Some((Some(3), Some(5))),
        "之后的 DAMAGE=0 让它重新可知"
    );
    assert_eq!(
        retagged.0[3],
        Some((Some(1), Some(1))),
        "快照之后实时入场的随从没给 DAMAGE 就是没受伤"
    );
    assert_eq!(retagged.1[0], Some((Some(2), Some(0), text("3/2"))));
}

/// TRK-01：对手手牌推理事件统一走 `is_opponent_controller`，拒绝 `controller == 0` 并在对手玩家 ID 尚未登记前接受对手控制者。
#[test]
fn opponent_hand_insight_events_use_consistent_opponent_controller_check() {
    let mut dark_gift = card("EDR_100t", 9001, "ENCHANTMENT");
    dark_gift.mechanics = Some(vec!["DARK_GIFT".into()]);
    let mut partner = card("M_PARTNER", 9002, "MINION");
    partner.attack = Some(2);
    partner.health = Some(3);
    let mut cards = MapCardsDb::from_cards([dark_gift, partner]);
    cards.dark_gifts.push("EDR_100t".into());
    let mut t = ready(Tracker::new(Box::new(cards)));
    t.feed_power_events(
        &[
            E::GameStart {
                synthesized: None,
                reconnect: None,
                log_time: None,
            },
            E::LocalPlayer {
                player_id: 1,
                name: Some("Alice#111".into()),
            },
        ],
        false,
        true,
    );
    // 手动塞入一张对手手牌，但尚未收到对方的 Player / Hero 事件（opp player_id 仍未登记）
    t.cs.opp_hand.insert(77, Default::default());

    // controller == 0 全部被拒
    t.feed_power_events(
        &[
            E::DarkGiftGranted {
                target: 77,
                effect: 80,
                card_id: "EDR_100t".into(),
                controller: 0,
            },
            E::TrustFallPartner {
                hand: 77,
                source: 81,
                controller: 0,
                revealed: "M_PARTNER".into(),
                combined: Some([5, 7]),
            },
            E::TitanSpawnCopy {
                hand: 77,
                source: 82,
                controller: 0,
                card_id: "M_PARTNER".into(),
            },
            E::IvoryDiscoveryCost {
                hand: 77,
                source: 83,
                source_card: "SRC".into(),
                controller: 0,
                amount: 4,
                at_least: false,
            },
        ],
        false,
        true,
    );
    assert!(!t.cs.opp_dark_gifts.contains_key(&77));
    let slot = &t.cs.opp_hand[&77];
    assert!(slot.trust_fall.is_none());
    assert!(slot.confirmed_choice.is_none());
    assert!(slot.ivory_discovery.is_none());

    // controller == 2（对手）全部生效，不因 opp_player_id 未登记而漏记
    t.feed_power_events(
        &[
            E::DarkGiftGranted {
                target: 77,
                effect: 80,
                card_id: "EDR_100t".into(),
                controller: 2,
            },
            E::TrustFallPartner {
                hand: 77,
                source: 81,
                controller: 2,
                revealed: "M_PARTNER".into(),
                combined: Some([5, 7]),
            },
            E::TitanSpawnCopy {
                hand: 77,
                source: 82,
                controller: 2,
                card_id: "M_PARTNER".into(),
            },
            E::IvoryDiscoveryCost {
                hand: 77,
                source: 83,
                source_card: "SRC".into(),
                controller: 2,
                amount: 4,
                at_least: false,
            },
        ],
        false,
        true,
    );
    assert!(t
        .cs
        .opp_dark_gifts
        .get(&77)
        .is_some_and(|m| m.contains_key(&80)));
    let slot = &t.cs.opp_hand[&77];
    assert_eq!(
        slot.trust_fall.as_ref().and_then(|tf| tf.printed),
        Some([3, 4])
    );
    assert!(slot.confirmed_choice.is_some());
    assert!(slot.ivory_discovery.is_some());
}

#[test]
fn deck_transform_and_noxious_bribe_reject_unknown_controller() {
    let mut t = ready(Tracker::new(Box::new(MapCardsDb::default())));
    t.feed_power_events(
        &[E::GameStart {
            synthesized: None,
            reconnect: None,
            log_time: None,
        }],
        false,
        true,
    );
    t.cs.opp_hand.insert(77, Default::default());
    // my_player_id 尚未确定时 NoxiousBribeCopy 不得立刻写入
    t.feed_power_events(
        &[E::NoxiousBribeCopy {
            entity_id: 77,
            controller: 2,
            source_entity_id: 80,
            card_id: "CS2_029".into(),
        }],
        false,
        true,
    );
    assert!(t.cs.opp_hand[&77].confirmed_choice.is_none());

    t.feed_power_events(
        &[E::LocalPlayer {
            player_id: 1,
            name: Some("Alice#111".into()),
        }],
        false,
        true,
    );
    let seq1 = std::num::NonZeroI64::new(1).expect("nz");
    t.cs.opp_hand.insert(78, Default::default());
    t.cs.history.deck_known.opp.insert(
        99,
        crate::tracker::session::DeckKnownEntry {
            card_id: "CS2_029".into(),
            observed_cost: None,
            observed_old_god_reduction: 0,
            position: None,
            source: hm_contract::types::DeckKnownSource::default(),
            hidden_left_deck: false,
            seen_at_hidden_exits: 0,
            post_transform: false,
        },
    );
    // controller == 0 既不得清除对手已知牌，也不得污染 opp_deck_generation_births 或 opp_hand
    t.feed_power_events(
        &[
            E::DeckTransformTarget {
                entity_id: 99,
                controller: 0,
                source: 50,
                source_card_id: "SRC".into(),
                play_seq: seq1,
                face_revealed: false,
            },
            E::NoxiousBribeCopy {
                entity_id: 78,
                controller: 0,
                source_entity_id: 80,
                card_id: "CS2_029".into(),
            },
        ],
        false,
        true,
    );
    assert!(t.cs.history.deck_known.opp.contains_key(&99));
    assert!(!t.cs.history.opp_deck_generation_births.contains_key(&99));
    assert!(t.cs.opp_hand[&78].confirmed_choice.is_none());

    // 确认对手控制者时照常生效
    t.feed_power_events(
        &[
            E::DeckTransformTarget {
                entity_id: 99,
                controller: 2,
                source: 50,
                source_card_id: "SRC".into(),
                play_seq: seq1,
                face_revealed: false,
            },
            E::NoxiousBribeCopy {
                entity_id: 78,
                controller: 2,
                source_entity_id: 80,
                card_id: "CS2_029".into(),
            },
        ],
        false,
        true,
    );
    assert!(!t.cs.history.deck_known.opp.contains_key(&99));
    assert!(t.cs.history.opp_deck_generation_births.contains_key(&99));
    assert!(t.cs.opp_hand[&78].confirmed_choice.is_some());
}

/// R17.1-04 & R17.1-06(b) 直接内部不变量校验：
/// 1) 2 张对手牌库 `[81: 已知法术, 82: 未知随从]`（及 3 张重复法术场景）暗抽 81 vs 暗抽 82，
///    六处牌库证明入口返回 100% 字节级一致且无假结论；
/// 2) `known_card_id_of_entity` 在 `hidden_left_deck` 或隐藏 `opp_hand` 时绝不回退 `opp_deck_origin`。
#[test]
fn r17_1_04_and_06_internal_deck_proofs_and_known_card_id_zero_leak() {
    use crate::cards_db::CardData;
    use crate::events::PowerEvent as E;
    use hm_contract::types::{DeckKnownSource, MatchSide};

    let make_cards = || {
        let mut fb = CardData {
            id: "CS2_029".into(),
            dbf_id: 315,
            name: "Fireball".into(),
            cost: 4,
            card_type: Some("SPELL".into()),
            card_class: Some("MAGE".into()),
            collectible: true,
            ..Default::default()
        };
        fb.spell_school = Some("FIRE".into());
        let yeti = CardData {
            id: "CS2_182".into(),
            dbf_id: 90,
            name: "Chillwind Yeti".into(),
            cost: 4,
            card_type: Some("MINION".into()),
            card_class: Some("NEUTRAL".into()),
            collectible: true,
            ..Default::default()
        };
        let flamestrike = CardData {
            id: "CS2_032".into(),
            dbf_id: 1004,
            name: "Flamestrike".into(),
            cost: 7,
            card_type: Some("SPELL".into()),
            card_class: Some("MAGE".into()),
            collectible: true,
            ..Default::default()
        };
        vec![fb, yeti, flamestrike]
    };

    let hidden_draw_event = |draw_eid: i64| {
        let mut p = crate::log::power::PowerLogParser::new();
        let _ = crate::test_support::scenario::ranked_header(&mut p);
        let mut ev = crate::test_support::scenario::lines(
            &mut p,
            &format!("+{draw_eid}\n:p=2\n:z=DECK\n@{draw_eid} z=HAND\n@1 STEP=MAIN_ACTION"),
        )
        .into_iter()
        .find(|e| {
            matches!(
                e,
                E::Zone {
                    entity_id,
                    from,
                    to,
                    ..
                } if *entity_id == draw_eid && from == "DECK" && to == "HAND"
            )
        })
        .expect("DECK->HAND Zone event");
        if let E::Zone { card_id, .. } = &mut ev {
            card_id.clear();
        }
        ev
    };

    let build_2card = |draw_eid: i64| {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/rules");
        let rules = crate::rules::RuleSet::load(&dir);
        let mut t = Tracker::new(Box::new(crate::test_support::MapCardsDb {
            alias_lookup: true,
            class_lookup: true,
            gen_pool: true,
            ..crate::test_support::MapCardsDb::from_cards(make_cards())
        }))
        .with_rules(Box::new(rules));
        t.cs.game.in_game = true;
        t.cs.my_player_id = 1;
        t.cs.counts.deck_known.opp = true;
        t.cs.counts.deck.opp = 2;
        t.note_deck_known(81, 2, "CS2_029", DeckKnownSource::Reveal, None);
        t.cs.entity_cost.insert(81, 4);
        t.cs.history.opp_deck_origin.insert(81, "CS2_029".into());
        // Simulate hidden non-top draw of draw_eid (81 or 82)
        t.feed_power_events(&[hidden_draw_event(draw_eid)], false, true);
        t.cs.counts.deck.opp = 1;
        t
    };

    let mut t81 = build_2card(81);
    let mut t82 = build_2card(82);

    // 1. current_deck_has_minion: both None (never falsely Some(false)!)
    assert_eq!(t81.current_deck_has_minion(MatchSide::Opp), None);
    assert_eq!(
        t81.current_deck_has_minion(MatchSide::Opp),
        t82.current_deck_has_minion(MatchSide::Opp)
    );
    // 2. related_deck_unknown: both 1 (never falsely 0!)
    assert_eq!(t81.related_deck_unknown(MatchSide::Opp), 1);
    assert_eq!(
        t81.related_deck_unknown(MatchSide::Opp),
        t82.related_deck_unknown(MatchSide::Opp)
    );
    // 3. confirmed_opponent_deck_spells: both empty!
    assert!(t81.confirmed_opponent_deck_spells(MatchSide::Me).is_empty());
    assert_eq!(
        t81.confirmed_opponent_deck_spells(MatchSide::Me),
        t82.confirmed_opponent_deck_spells(MatchSide::Me)
    );
    // 4. DeckSpells (DMF_108): both None!
    assert_eq!(
        t81.dynamic_related_for("DMF_108", MatchSide::Opp, None),
        None
    );
    assert_eq!(
        t81.dynamic_related_for("DMF_108", MatchSide::Opp, None),
        t82.dynamic_related_for("DMF_108", MatchSide::Opp, None)
    );
    // 5. note_deck_replacement(Opp, DMF_108): both taint opp deck model!
    t81.note_deck_replacement(MatchSide::Opp, "DMF_108");
    t82.note_deck_replacement(MatchSide::Opp, "DMF_108");
    assert!(t81.cs.deck_model_tainted.opp);
    assert_eq!(t81.cs.deck_model_tainted.opp, t82.cs.deck_model_tainted.opp);

    // 6. known_current_deck_duplicates on 3-card deck `[81: CS2_029, 83: CS2_029, 82: unknown]`
    let build_dup = |draw_eid: i64| {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/rules");
        let rules = crate::rules::RuleSet::load(&dir);
        let mut t = Tracker::new(Box::new(crate::test_support::MapCardsDb {
            alias_lookup: true,
            class_lookup: true,
            gen_pool: true,
            ..crate::test_support::MapCardsDb::from_cards(make_cards())
        }))
        .with_rules(Box::new(rules));
        t.cs.game.in_game = true;
        t.cs.my_player_id = 1;
        t.cs.counts.deck_known.opp = true;
        t.cs.counts.deck.opp = 3;
        t.note_deck_known(81, 2, "CS2_029", DeckKnownSource::Reveal, None);
        t.note_deck_known(83, 2, "CS2_029", DeckKnownSource::Reveal, None);
        t.feed_power_events(&[hidden_draw_event(draw_eid)], false, true);
        t.cs.counts.deck.opp = 2;
        t
    };
    let td81 = build_dup(81);
    let td82 = build_dup(82);
    assert!(!td81.known_current_deck_duplicates("DRG_213", MatchSide::Opp));
    assert_eq!(
        td81.known_current_deck_duplicates("DRG_213", MatchSide::Opp),
        td82.known_current_deck_duplicates("DRG_213", MatchSide::Opp)
    );

    // R17.1-06(b): known_card_id_of_entity must return "" when hidden_left_deck == true
    // or entity is hidden in opp_hand, even if opp_deck_origin still holds CS2_029!
    assert_eq!(
        t81.known_card_id_of_entity(81),
        "",
        "known_card_id_of_entity must NOT fall back to opp_deck_origin for hidden_left_deck / hidden opp hand"
    );
    // Also check hidden opp hand even without deck_known entry:
    t82.cs.history.opp_deck_origin.insert(82, "CS2_182".into());
    assert_eq!(
        t82.known_card_id_of_entity(82),
        "",
        "known_card_id_of_entity must NOT fall back to opp_deck_origin for hidden opp hand entity 82"
    );
    // R17.2-09: hidden opp secret in `active_secrets` (not in `opp_known_secrets`) must NOT fall back to `opp_deck_origin`!
    t82.cs.active_secrets.insert(84, Default::default());
    t82.cs.history.opp_deck_origin.insert(84, "EX1_287".into());
    assert_eq!(
        t82.known_card_id_of_entity(84),
        "",
        "known_card_id_of_entity must NOT fall back to opp_deck_origin for hidden opp secret 84"
    );
}

/// R17.5-06 [P2]: After my deck empties (clearing `deck_known.mine`), a hidden-stolen my card
/// still tracked in `pending_deck_exit` must NOT leak `my_deck_origin` via `known_card_id_of_entity`,
/// while visible cards in `my_hand` continue to resolve normally.
#[test]
fn r17_5_06_known_card_id_of_entity_blocks_pending_deck_exit_after_empty_deck() {
    use crate::events::PowerEvent;
    use hm_contract::types::DeckKnownSource;
    use indexmap::IndexMap;

    let mut t = Tracker::new(Box::new(crate::test_support::MapCardsDb::default()));
    t.cs.game.in_game = true;
    t.cs.my_player_id = 1;
    t.cs.counts.deck_known.mine = true;
    t.cs.counts.deck.mine = 1;
    t.cs.my_deck_origin.insert(20, "CS2_029".into());
    t.note_deck_known(20, 1, "CS2_029", DeckKnownSource::Reveal, None);
    t.cs.my_hand.insert(30, "CS2_024".into());

    // Pre-steal positive controls: both 20 (in my deck) and 30 (in my hand) resolve cleanly.
    assert_eq!(t.known_card_id_of_entity(20), "CS2_029");
    assert_eq!(t.known_card_id_of_entity(30), "CS2_024");

    // Hidden me -> opp DECK steal of 20, then my deck empties (counts.deck.mine == 0 clears deck_known.mine).
    let mut deck_counts = IndexMap::new();
    deck_counts.insert("1".to_string(), 0);
    deck_counts.insert("2".to_string(), 1);
    let mut hand_counts = IndexMap::new();
    hand_counts.insert("1".to_string(), 1);
    hand_counts.insert("2".to_string(), 0);
    t.feed_power_events(
        &[
            PowerEvent::ControlChange {
                entity_id: 20,
                card_id: String::new(),
                from_controller: 1,
                to_controller: 2,
                zone: "DECK".into(),
            },
            PowerEvent::Counts {
                hand: hand_counts,
                deck: deck_counts,
            },
        ],
        false,
        true,
    );

    assert!(
        t.cs.history.deck_known.mine.is_empty(),
        "precondition: emptying my deck clears deck_known.mine"
    );
    assert!(
        t.cs.pending_deck_exit.get(&20).is_some_and(|p| p.mine),
        "precondition: stolen 20 remains in pending_deck_exit"
    );
    assert_eq!(
        t.known_card_id_of_entity(20),
        "",
        "R17.5-06: known_card_id_of_entity MUST block my_deck_origin fallback while entity is in pending_deck_exit"
    );
    assert_eq!(
        t.known_card_id_of_entity(30),
        "CS2_024",
        "R17.5-06: visible my_hand entity 30 must remain unaffected"
    );
}
