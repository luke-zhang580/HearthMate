use indexmap::IndexMap;
use serde_json::{json, Value};

use crate::cards_db::{
    BgMinionPool, CardData, CardPoolFormat, CardsDb, MechanicFacts, RelatedGroups,
};
use crate::events::PowerEvent as E;
use crate::log::power::PowerLogParser as P;
use crate::rules::gen_pool::{card_matches_gen_pool, gen_pool_card_of, GenPoolFilter};
use crate::rules::RuleSet;
use crate::test_support::scenario::{cast_scenario, dealt, effect_parser, lines, power, ready};
use crate::test_support::MapCardsDb;
use crate::tracker::Tracker;
use hm_contract::types::{
    CardLiteVM,
    MatchSide::{self, Me},
};

fn card(id: &str, card_type: &str, class: &str) -> CardData {
    CardData {
        id: id.into(),
        name: id.into(),
        cost: 1,
        card_type: Some(card_type.into()),
        card_class: Some(class.into()),
        collectible: true,
        ..CardData::default()
    }
}

fn with(mut card: CardData, edit: impl FnOnce(&mut CardData)) -> CardData {
    edit(&mut card);
    card
}

fn mechanic(id: &str, card_type: &str, class: &str, mechanic: &str) -> CardData {
    with(card(id, card_type, class), |c| {
        c.mechanics = Some(vec![mechanic.into()]);
    })
}

fn school(id: &str, school: &str) -> CardData {
    with(card(id, "SPELL", "MAGE"), |c| {
        c.spell_school = Some(school.into());
    })
}

fn gen_pool(rules: Value) -> (&'static str, Value) {
    let doc = json!({ "schema": "hearthmate.rules.genPool/1", "manual": { "rules": rules } });
    ("genPool.json", doc)
}

/// 我方（1）战士、对手（2）法师，第 3 回合我方行动。
fn tracker(cards: Vec<CardData>, files: &[(&str, Value)]) -> Tracker {
    tracker_with_unknown(cards, files, &[])
}

/// 同 [`tracker`]，`unknown` 里的牌补充事实未知。
fn tracker_with_unknown(
    cards: Vec<CardData>,
    files: &[(&str, Value)],
    unknown: &[&str],
) -> Tracker {
    tracker_on(Box::new(map_db(cards, unknown)), files)
}

fn map_db(cards: Vec<CardData>, unknown: &[&str]) -> MapCardsDb {
    let mut db = MapCardsDb::from_cards(cards.into_iter().zip(1000..).map(|(mut c, dbf)| {
        c.dbf_id = dbf;
        c
    }));
    db.gen_pool = true;
    db.unknown_facts = unknown.iter().map(|id| (*id).to_owned()).collect();
    db
}

fn tracker_on(db: Box<dyn CardsDb>, files: &[(&str, Value)]) -> Tracker {
    let texts: IndexMap<String, String> = files
        .iter()
        .map(|(file, doc)| ((*file).to_owned(), doc.to_string()))
        .collect();
    let rules = Box::new(RuleSet::from_texts(&texts));
    let mut t = ready(Tracker::new(db).with_rules(rules));
    for (pid, klass) in [(1, "WARRIOR"), (2, "MAGE")] {
        t.cs.heroes.insert(pid, format!("HERO_{pid}"));
        t.cs.hero_classes.insert(pid, klass.into());
    }
    t
}

fn ids(cards: Vec<CardLiteVM>) -> Vec<String> {
    let mut ids: Vec<_> = cards.into_iter().map(|c| c.card_id).collect();
    ids.sort();
    ids
}

fn pool(t: &Tracker, card_id: &str, side: MatchSide) -> Option<Vec<String>> {
    Some(ids(t.dynamic_related_for(card_id, side, None)?.cards))
}

fn branch(t: &Tracker, card_id: &str, label: &str) -> Option<Vec<String>> {
    let branches = t.dynamic_related_for(card_id, Me, None)?.branches?;
    Some(ids(branches.into_iter().find(|b| b.label == label)?.cards))
}

fn want(list: &[&str]) -> Option<Vec<String>> {
    Some(list.iter().map(|id| (*id).to_owned()).collect())
}

#[test]
fn a_public_starting_card_unlocks_its_generation_group() {
    let cards = vec![
        card("QUERY", "SPELL", "NEUTRAL"),
        card("CREATOR", "SPELL", "NEUTRAL"),
        card("CS2_231", "MINION", "NEUTRAL"),
        card("OG_162", "MINION", "NEUTRAL"),
        card("OG_280", "MINION", "NEUTRAL"),
        card("DRG_099", "MINION", "NEUTRAL"),
    ];
    let rules = gen_pool(json!({"QUERY": {"type": "MINION", "anyClass": true}}));
    let start_deck =
        serde_json::from_str(include_str!("../../../../data/rules/startDeckGroups.json")).unwrap();
    let mut t = tracker(cards, &[rules, ("startDeckGroups.json", start_deck)]);
    let mut p = P::new();
    send(&mut t, &crate::test_support::scenario::header(&mut p));
    send(
        &mut t,
        &[E::LocalPlayer {
            player_id: 1,
            name: None,
        }],
    );
    log(
        &mut p,
        &mut t,
        "+4\n:p=2\n:z=DECK\n@1 STEP=MAIN_READY\n@4 z=HAND",
    );
    assert_eq!(pool(&t, "QUERY", MatchSide::Opp), want(&["CS2_231"]));

    log(
        &mut p,
        &mut t,
        "+80 CREATOR\n:t=S\n:p=2\n:z=PLAY\n>POWER 80 0\n\
         +81 OG_162\n:t=M\n:p=2\n:z=HAND\n:CREATOR=80\n.\n>PLAY 81 0\n@81 z=PLAY\n.",
    );
    assert_eq!(pool(&t, "QUERY", MatchSide::Opp), want(&["CS2_231"]));

    log(&mut p, &mut t, "~4 OG_162\n:t=M\n>PLAY 4 0\n@4 z=PLAY\n.");
    assert_eq!(
        pool(&t, "QUERY", MatchSide::Opp),
        want(&["CS2_231", "OG_162", "OG_280"]),
    );
    assert_eq!(pool(&t, "QUERY", Me), want(&["CS2_231"]));
}

fn send(t: &mut Tracker, events: &[E]) {
    t.feed_power_events(events, false, true);
}

fn turn(t: &mut Tracker, turn: i64, current_player_id: i64) {
    send(
        t,
        &[E::Turn {
            turn,
            current_player_id,
        }],
    );
}

fn reconnect(t: &mut Tracker) {
    send(
        t,
        &[E::GameStart {
            synthesized: None,
            reconnect: Some(true),
            log_time: None,
        }],
    );
}

/// 解析器开到第 3 回合我方行动。开局、本地玩家与回合已由 [`ready`] 直接喂给 tracker（见
/// [`tracker_on`]），这里只建解析器自己的实体表：`setup`（场景行）在开局发牌期解析，事件不喂 tracker。
fn parser(setup: &str) -> P {
    let mut p = effect_parser();
    lines(
        &mut p,
        &format!("{setup}@1 STEP=MAIN_READY\n@1 TURN=3\n@2 CURRENT_PLAYER=1"),
    );
    p
}

/// 场景行经解析器喂给 tracker（一批）。
fn log(p: &mut P, t: &mut Tracker, text: &str) {
    power(p, t, text, usize::MAX);
}

/// `side` 方手里的牌（实体 `eid`、卡号 `card`）在自己的 PLAY 块里打出（HAND→PLAY，`being_played`），
/// 经解析器喂给 tracker。
fn play(p: &mut P, t: &mut Tracker, plays: &[(i64, &str, i64)]) {
    let text: Vec<String> = plays
        .iter()
        .map(|(eid, card, side)| {
            let card_type = t
                .cards
                .get(card)
                .and_then(|c| c.card_type.clone())
                .expect(card);
            format!(
                "+{eid} {card}\n:t={card_type}\n:p={side}\n:z=HAND\n>PLAY {eid} 0\n@{eid} z=PLAY\n."
            )
        })
        .collect();
    log(p, t, &text.join("\n"));
}

/// `card-support-questions.md` Q8：克罗米的“本局打出过”要看打出记录，记录有缺口时整块不出。
#[test]
fn played_this_game_draw_pool_hides_after_a_history_gap() {
    let mut t = tracker(Vec::new(), &[]);
    let filter = crate::rules::pools::DrawPoolFilter {
        played_this_game: Some(true),
        ..Default::default()
    };
    assert_eq!(t.query_draw_pool("TIME_103", &filter), Some(Vec::new()));
    t.cs.play_timeline.mark_history_gap();
    assert_eq!(t.query_draw_pool("TIME_103", &filter), None);
}

/// `card-support-questions.md` Q8：对手的牌库通常拿不全，对手的克罗米不当抽牌池算，列对手本局打出过的牌
/// （剥前缀去重，标题“本局已打出”，不管牌库里还有没有）；打出记录有缺口时整块不出。
#[test]
fn played_this_game_lists_the_opponent_plays() {
    let cards = vec![
        card("TIME_103", "MINION", "NEUTRAL"),
        card("X", "MINION", "MAGE"),
        card("CORE_X", "MINION", "MAGE"),
        card("Y", "SPELL", "MAGE"),
    ];
    let files = [(
        "poolRules.json",
        json!({ "schema": "hearthmate.rules.poolRules/1",
            "drawPool": { "rules": { "TIME_103": { "playedThisGame": true } } } }),
    )];
    let mut t = tracker(cards, &files);
    t.cs.played.opp.insert("X".into(), 1);
    t.cs.played.opp.insert("Y".into(), 2);
    t.cs.played.opp.insert("CORE_X".into(), 1);
    let vm = t
        .dynamic_related_for("TIME_103", MatchSide::Opp, None)
        .expect("应列出对手打出过的牌");
    assert_eq!(vm.kind, hm_contract::types::DynamicRelatedKind::Genpool);
    assert_eq!(vm.pool_source, Some(hm_contract::types::PoolSource::Played));
    assert_eq!(vm.title_key.as_deref(), Some("pop.genPoolPlayed"));
    let mut got: Vec<&str> = vm
        .cards
        .iter()
        .map(|c| crate::card_id::strip_set_prefix(&c.card_id))
        .collect();
    got.sort_unstable();
    assert_eq!(got, ["X", "Y"], "X 与 CORE_X 是同一张，只列一次");
    t.cs.play_timeline.mark_history_gap();
    assert_eq!(pool(&t, "TIME_103", MatchSide::Opp), None);
}

#[test]
fn discover_class_fallback_uses_the_whole_any_pool_or_smoke_bombs_combo_pool() {
    let cards = vec![
        card("BAR_030", "MINION", "HUNTER"),
        with(card("N_BEAST", "MINION", "NEUTRAL"), |c| {
            c.races = Some(vec!["BEAST".into()]);
        }),
        mechanic("H_SECRET", "SPELL", "HUNTER", "SECRET"),
        card("W_WEAPON", "WEAPON", "WARRIOR"),
        card("H_KODO", "MINION", "HUNTER"),
        card("FIR_920", "SPELL", "ROGUE"),
        card("R_MULTI", "SPELL", "ROGUE"),
        mechanic("R_COMBO", "MINION", "ROGUE", "COMBO"),
        mechanic("R_STEALTH", "MINION", "ROGUE", "STEALTH"),
        mechanic("S_COMBO", "MINION", "SHAMAN", "COMBO"),
        mechanic("N_BATTLECRY", "MINION", "NEUTRAL", "BATTLECRY"),
        card("H_DISCOVER", "SPELL", "HUNTER"),
    ];
    let rules = gen_pool(json!({
        "BAR_030": { "any": [
            { "race": "BEAST", "type": "MINION" },
            { "mechanic": "SECRET", "type": "SPELL" },
            { "types": ["WEAPON"] }
        ] },
        "H_KODO": { "any": [{ "mechanic": "SECRET", "type": "SPELL" }, { "types": ["WEAPON"] }] },
        "FIR_920": { "type": "MINION", "any": [
            { "mechanic": "COMBO" }, { "mechanic": "BATTLECRY" }, { "mechanic": "STEALTH" }
        ] },
        "R_MULTI": { "type": "MINION", "any": [
            { "mechanic": "COMBO" }, { "mechanic": "BATTLECRY" }, { "mechanic": "STEALTH" }
        ] },
        "H_DISCOVER": { "mechanic": "SECRET", "type": "SPELL" }
    }));
    let mut t = tracker(cards, &[rules]);
    assert_eq!(pool(&t, "BAR_030", Me), want(&["N_BEAST", "W_WEAPON"]));
    let q = hm_contract::types::CardQueryContext {
        side: Me,
        entity_id: None,
        match_started_at: t.match_started_at().unwrap(),
    };
    let detail = t.card_related_context("BAR_030", Some(&q)).dynamic.unwrap();
    let branches: Vec<_> = detail
        .branches
        .unwrap()
        .into_iter()
        .map(|b| (b.label, ids(b.cards)))
        .collect();
    assert_eq!(
        branches,
        [
            ("beast".to_owned(), vec!["N_BEAST".to_owned()]),
            ("weapon".to_owned(), vec!["W_WEAPON".to_owned()])
        ]
    );
    assert_eq!(pool(&t, "H_KODO", Me), want(&["W_WEAPON"]));
    assert_eq!(
        pool(&t, "H_DISCOVER", Me),
        want(&["H_SECRET"]),
        "单池为空仍回退"
    );
    t.cs.hero_classes.insert(1, "MAGE".into());
    assert_eq!(pool(&t, "FIR_920", Me), want(&["N_BATTLECRY", "R_COMBO"]));
    assert_eq!(
        pool(&t, "R_MULTI", Me),
        want(&["N_BATTLECRY"]),
        "普通 any 池在中立分支非空时不按来源职业回退"
    );
    assert_eq!(
        pool(&t, "H_KODO", Me),
        want(&["H_SECRET"]),
        "子池全空时整个 any 按来源职业重算"
    );
    t.cs.hero_classes.insert(1, "SHAMAN".into());
    assert_eq!(pool(&t, "FIR_920", Me), want(&["N_BATTLECRY", "S_COMBO"]));
}

#[test]
fn runes_of_darkness_keeps_an_empty_weapon_pool_in_the_playing_class() {
    let mut cards = vec![
        card("YOG_511", "SPELL", "DEATHKNIGHT"),
        card("DK_WEAPON", "WEAPON", "DEATHKNIGHT"),
        card("GIL_116", "MINION", "MAGE"),
        mechanic("M_SECRET", "SPELL", "MAGE", "SECRET"),
    ];
    let rules = gen_pool(json!({
        "YOG_511": { "types": ["WEAPON"], "noClassFallback": true },
        "GIL_116": { "mechanic": "SECRET", "type": "SPELL" }
    }));
    let mut empty = tracker(cards.clone(), std::slice::from_ref(&rules));
    assert_eq!(pool(&empty, "YOG_511", Me), want(&[]));
    assert_eq!(pool(&empty, "YOG_511", MatchSide::Opp), want(&[]));
    assert_eq!(pool(&empty, "GIL_116", Me), want(&["M_SECRET"]));
    empty.cs.hero_classes.insert(1, "DEATHKNIGHT".into());
    assert_eq!(pool(&empty, "YOG_511", Me), want(&["DK_WEAPON"]));

    cards.push(card("N_WEAPON", "WEAPON", "NEUTRAL"));
    let with_neutral = tracker(cards, &[rules]);
    assert_eq!(pool(&with_neutral, "YOG_511", Me), want(&["N_WEAPON"]));
}

fn timeline_cards() -> Vec<CardData> {
    vec![
        school("F1", "FIRE"),
        school("F2", "FIRE"),
        school("N1", "NATURE"),
        card("M1", "MINION", "NEUTRAL"),
        card("M2", "MINION", "NEUTRAL"),
        card("MAGE_M", "MINION", "MAGE"),
        mechanic("SECRET_A", "SPELL", "HUNTER", "SECRET"),
    ]
}

fn timeline_tracker() -> Tracker {
    let rules = gen_pool(json!({
        "DAL_558": { "source": "cast", "anyClass": true, "playedThisTurn": true, "type": "SPELL" },
        "JAIL_500": { "source": "played", "anyClass": true, "playedThisTurn": true },
        "WW_053": { "source": "oppPlayed", "anyClass": true, "playedLastTurn": true, "excludeSelf": false },
        "VAC_333": { "source": "played", "excludePlayerClass": true, "lastPlayed": true },
        "CS3_005": { "source": "oppPlayed", "anyClass": true, "lastPlayed": true, "excludeSelf": false },
        "TTN_476": { "anyClass": true, "type": "SPELL", "uncastSpellSchool": true },
        "TRL_065": { "source": "cast", "anyClass": true, "type": "SPELL" },
        "OPP_PLAYED": { "source": "oppPlayed", "anyClass": true },
        "MIS_914": { "source": "secretsTriggered", "anyClass": true, "excludeSelf": false }
    }));
    tracker(timeline_cards(), &[rules])
}

#[test]
fn turn_windows_reopen_after_the_gap_turn() {
    let mut t = timeline_tracker();
    let mut p = parser("");
    play(&mut p, &mut t, &[(10, "F1", 1)]);
    assert_eq!(pool(&t, "DAL_558", Me), want(&["F1"]));
    reconnect(&mut t);
    assert_eq!(pool(&t, "DAL_558", Me), None, "缺口回合尚未观测");
    turn(&mut t, 10, 1);
    // 回合处理把重连快照重放的回合号交给时间线（`PlayTimeline::observe_turn`）。
    t.cs.play_timeline.observe_turn(10);
    assert_eq!(
        pool(&t, "DAL_558", Me),
        None,
        "第 10 回合断线前的部分可能有施法"
    );
    turn(&mut t, 11, 2);
    play(&mut p, &mut t, &[(20, "M1", 2)]);
    turn(&mut t, 12, 1);
    assert_eq!(pool(&t, "WW_053", Me), want(&["M1"]));
    assert_eq!(pool(&t, "DAL_558", Me), want(&[]));
    play(&mut p, &mut t, &[(11, "F2", 1)]);
    assert_eq!(pool(&t, "DAL_558", Me), want(&["F2"]));
}

#[test]
fn first_record_after_the_gap_bounds_the_gap_turn() {
    let mut t = timeline_tracker();
    let mut p = parser("");
    reconnect(&mut t);
    play(&mut p, &mut t, &[(10, "F1", 1)]);
    assert_eq!(pool(&t, "DAL_558", Me), None);
    turn(&mut t, 4, 2);
    turn(&mut t, 5, 1);
    assert_eq!(pool(&t, "DAL_558", Me), want(&[]));
    play(&mut p, &mut t, &[(11, "F2", 1)]);
    assert_eq!(pool(&t, "DAL_558", Me), want(&["F2"]));
}

#[test]
fn overflow_only_hides_the_dropped_turns() {
    let mut t = timeline_tracker();
    let mut p = parser("");
    let limit = crate::tracker::constructed::MAX_PLAY_TIMELINE as i64;
    let plays: Vec<_> = (0..=limit).map(|n| (100 + n, "M1", 1)).collect();
    play(&mut p, &mut t, &plays);
    assert_eq!(pool(&t, "JAIL_500", Me), None);
    turn(&mut t, 4, 2);
    turn(&mut t, 5, 1);
    play(&mut p, &mut t, &[(600, "M2", 1)]);
    assert_eq!(pool(&t, "JAIL_500", Me), want(&["M2"]));
}

#[test]
fn last_played_needs_a_hit_after_the_gap() {
    let mut t = timeline_tracker();
    let mut p = parser("");
    play(&mut p, &mut t, &[(10, "MAGE_M", 1), (20, "M1", 2)]);
    assert_eq!(pool(&t, "VAC_333", Me), want(&["MAGE_M"]));
    assert_eq!(pool(&t, "CS3_005", Me), want(&["M1"]));
    reconnect(&mut t);
    assert_eq!(pool(&t, "VAC_333", Me), None);
    assert_eq!(pool(&t, "CS3_005", Me), None);
    play(&mut p, &mut t, &[(21, "M2", 2)]);
    assert_eq!(pool(&t, "CS3_005", Me), want(&["M2"]));
}

#[test]
fn history_gap_hides_aggregate_sets() {
    let mut t = timeline_tracker();
    let mut p = parser("");
    play(&mut p, &mut t, &[(10, "F1", 1), (20, "M1", 2)]);
    send(
        &mut t,
        &[E::SecretTriggered {
            entity_id: 30,
            card_id: "SECRET_A".into(),
            controller: 1,
            block_seq: 30,
            root_block_seq: 30,
        }],
    );
    let queries = [
        ("TTN_476", want(&["N1"])),
        ("TRL_065", want(&["F1"])),
        ("OPP_PLAYED", want(&["M1"])),
        ("MIS_914", want(&["SECRET_A"])),
    ];
    for (query, cards) in &queries {
        assert_eq!(&pool(&t, query, Me), cards, "{query}");
    }
    reconnect(&mut t);
    for (query, _) in &queries {
        assert_eq!(pool(&t, query, Me), None, "{query}");
    }
}

#[test]
fn unconfirmed_casts_keep_uncast_schools_unknown() {
    let target = ["M", "1", "90"];
    let (mut t, mut p) = cast_scenario(timeline_tracker(), 1, "F1", &target, "", 1, false);
    assert_eq!(pool(&t, "TTN_476", Me), None);
    power(&mut p, &mut t, ".", 1);
    assert_eq!(pool(&t, "TTN_476", Me), want(&["N1"]));
    let open = |id: i64, card: &str| {
        format!("+{id} {card}\n:t=S\n:p=1\n:z=HAND\n>PLAY {id} 0\n@{id} z=PLAY\n@{id} z=GRAVEYARD")
    };
    power(&mut p, &mut t, &open(101, "F2"), 1);
    assert_eq!(
        pool(&t, "TTN_476", Me),
        want(&["N1"]),
        "火焰已施放，未结算的同派系法术改变不了结果"
    );
    power(&mut p, &mut t, &format!(".\n{}", open(102, "NEW_SPELL")), 1);
    assert_eq!(pool(&t, "TTN_476", Me), None, "卡库查不到的法术派系未知");
}

#[test]
fn deck_pools_need_a_counted_reliable_deck_model() {
    let cards = vec![
        card("CATA_820", "SPELL", "HUNTER"),
        card("D_MIN", "MINION", "NEUTRAL"),
        card("D_SPELL", "SPELL", "NEUTRAL"),
        card("EDR_873", "MINION", "NEUTRAL"),
    ];
    let files = [
        gen_pool(json!({
            "CATA_820": { "branches": [
                { "label": "deck", "filter": { "source": "deck", "type": "MINION", "excludeSelf": false } },
                { "label": "hand", "filter": { "source": "hand", "type": "MINION", "excludeSelf": false } }
            ] },
            "MY_DECK": { "source": "deck", "anyClass": true, "excludeSelf": false },
            "OPP_DECK": { "source": "oppDeck", "anyClass": true }
        })),
        (
            "poolRules.json",
            json!({ "schema": "hearthmate.rules.poolRules/1",
                "drawPool": { "rules": { "DRAW_X": { "type": "MINION" } } } }),
        ),
        (
            "deckModel.json",
            json!({ "schema": "hearthmate.rules.deckModel/1",
                "taintOnPlay": { "EDR_873": "整副牌库变形" } }),
        ),
    ];
    let mut t = tracker(cards, &files);
    // 解析器的牌库张数与下面喂给 tracker 的最终张数一致（我方 3、对手 30），打出时它发出的张数才对得上。
    let decks: Vec<String> = (200..203)
        .map(|eid| format!("{eid}::1:DECK"))
        .chain((300..330).map(|eid| format!("{eid}::2:DECK")))
        .collect();
    let mut p = parser(&dealt(&decks.join(" ")));
    for (id, count) in [("D_MIN", 2), ("D_SPELL", 1)] {
        let dbf = t.cards.get(id).map(|c| c.dbf_id).expect(id);
        t.deck.add(dbf, count);
    }
    t.cs.created.insert("?".into(), 1);
    let unknown = |t: &Tracker, id: &str| {
        let vm = t.dynamic_related_for(id, Me, None)?;
        Some((ids(vm.cards), vm.unknown_count))
    };
    let deck = (vec!["D_MIN".to_owned(), "D_SPELL".to_owned()], Some(1));
    // 我方张数未观测时，可靠模型的未知牌就是隐藏洗入；对手的未知数只能由张数推出。
    assert_eq!(unknown(&t, "MY_DECK"), Some(deck.clone()));
    assert_eq!(pool(&t, "OPP_DECK", Me), None);
    let counts = |me: i64, opp: i64| -> IndexMap<String, i64> {
        [("1".to_owned(), me), ("2".to_owned(), opp)]
            .into_iter()
            .collect()
    };
    send(
        &mut t,
        &[E::Counts {
            hand: counts(0, 0),
            deck: counts(4, 30),
        }],
    );
    assert_eq!(unknown(&t, "MY_DECK"), Some(deck));
    // 隐藏洗入的那张拿不准是不是随从：带条件的分支和抽牌池整块不出
    assert_eq!(branch(&t, "CATA_820", "deck"), None);
    assert_eq!(pool(&t, "DRAW_X", Me), None);
    assert_eq!(unknown(&t, "OPP_DECK"), Some((Vec::new(), Some(30))));
    t.cs.created.insert("?".into(), 0);
    send(
        &mut t,
        &[E::Counts {
            hand: counts(0, 0),
            deck: counts(3, 30),
        }],
    );
    assert_eq!(branch(&t, "CATA_820", "deck"), want(&["D_MIN"]));
    assert_eq!(pool(&t, "DRAW_X", Me), want(&["D_MIN"]));
    play(&mut p, &mut t, &[(30, "EDR_873", 1)]);
    assert_eq!(
        branch(&t, "CATA_820", "deck"),
        None,
        "整副变形后模型只是上界"
    );
    assert_eq!(branch(&t, "CATA_820", "hand"), want(&[]));
    assert_eq!(pool(&t, "DRAW_X", Me), None);
    assert_eq!(t.related_deck_unknown(Me), 3, "整副牌库都按未知计");
}

#[test]
fn calia_can_resurrect_a_dead_copy_of_herself() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../data/rules/genPool.json");
    let text = std::fs::read_to_string(path).expect("genPool.json");
    let rules: Value = serde_json::from_str(&text).expect("genPool.json");
    let cards = vec![
        with(card("CATA_002", "MINION", "PRIEST"), |c| c.cost = 6),
        with(card("LOW", "MINION", "NEUTRAL"), |c| c.cost = 2),
    ];
    let mut t = tracker(cards, &[("genPool.json", rules)]);
    let mut p = parser("");
    for (eid, id) in [(40, "CATA_002"), (41, "LOW")] {
        play(&mut p, &mut t, &[(eid, id, 1)]);
        log(&mut p, &mut t, &format!("@{eid} z=GRAVEYARD"));
    }
    assert_eq!(pool(&t, "CATA_002", Me), want(&["CATA_002"]));
}

/// 补充事实未知的牌让收藏池、发现回退与 `any` 并集拿不准——整块不出，而不是空池或残缺的并集；
/// 其余条件已排除的未知牌不算。
#[test]
fn unknown_facts_hide_collectible_pools_instead_of_emptying_them() {
    let cards = vec![
        card("CATA_621", "SPELL", "PALADIN"),
        mechanic("P_AURA", "SPELL", "PALADIN", "PALADIN_AURA"),
        card("P_NEW", "SPELL", "PALADIN"),
        card("P_NEW_MINION", "MINION", "PALADIN"),
        card("X_DISC", "SPELL", "ROGUE"),
        mechanic("R_COMBO", "MINION", "ROGUE", "COMBO"),
        card("R_NEW", "MINION", "ROGUE"),
        card("W_NEW", "MINION", "WARRIOR"),
        card("FIR_920", "SPELL", "ROGUE"),
        card("R_MULTI", "SPELL", "ROGUE"),
        mechanic("N_BATTLECRY", "MINION", "NEUTRAL", "BATTLECRY"),
    ];
    let rules = || {
        gen_pool(json!({
            "CATA_621": { "type": "SPELL", "mechanic": "PALADIN_AURA", "poolClasses": ["PALADIN"], "excludeSelf": false },
            "X_DISC": { "mechanic": "COMBO", "type": "MINION" },
            "FIR_920": { "type": "MINION", "any": [
                { "mechanic": "COMBO" }, { "mechanic": "BATTLECRY" }, { "mechanic": "STEALTH" }
            ] },
            "R_MULTI": { "type": "MINION", "any": [
                { "mechanic": "COMBO" }, { "mechanic": "BATTLECRY" }, { "mechanic": "STEALTH" }
            ] }
        }))
    };
    let t = tracker(cards.clone(), &[rules()]);
    assert_eq!(pool(&t, "CATA_621", Me), want(&["P_AURA"]));
    assert_eq!(
        pool(&t, "X_DISC", Me),
        want(&["R_COMBO"]),
        "本职业池为空，按来源职业回退"
    );
    assert_eq!(pool(&t, "FIR_920", Me), want(&["N_BATTLECRY", "R_COMBO"]));
    assert_eq!(pool(&t, "R_MULTI", Me), want(&["N_BATTLECRY"]));
    let t = tracker_with_unknown(cards.clone(), &[rules()], &["R_NEW"]);
    assert_eq!(pool(&t, "FIR_920", Me), None, "回退池拿不准时隐藏整块候选");
    assert_eq!(
        pool(&t, "R_MULTI", Me),
        want(&["N_BATTLECRY"]),
        "普通 any 池不回退到来源职业，不受无关潜行者未知牌影响"
    );
    let t = tracker_with_unknown(cards.clone(), &[rules()], &["P_NEW"]);
    assert_eq!(pool(&t, "CATA_621", Me), None, "未知的圣骑士法术可能是光环");
    let t = tracker_with_unknown(cards.clone(), &[rules()], &["P_NEW_MINION"]);
    assert_eq!(
        pool(&t, "CATA_621", Me),
        want(&["P_AURA"]),
        "类型不符的未知牌不算"
    );
    let t = tracker_with_unknown(cards, &[rules()], &["W_NEW"]);
    assert_eq!(pool(&t, "X_DISC", Me), None, "本职业池拿不准时不当空池回退");
    assert_eq!(
        pool(&t, "FIR_920", Me),
        None,
        "连击一支拿不准，整个并集都拿不准"
    );
}

/// 普通随机生成排除带泰坦 / 奇闻等补充标签的牌（hm-data 口径）：补充事实未知的牌即使过滤器不点名补充标签，
/// 在不在池里也说不准。[`MapCardsDb`] 不做这层排除，其余查询照转。过去池取系列为 [`PAST_SET`] 的收藏牌，
/// 其中有拿不准的牌时整池展不开（同 hm-data）。
struct RestrictedGenerationDb(MapCardsDb);

const PAST_SET: &str = "PAST";

impl RestrictedGenerationDb {
    fn hinges_on_facts(
        &self,
        card: &CardData,
        filter: &GenPoolFilter,
        klass: Option<&str>,
    ) -> bool {
        self.0.unknown_facts.contains(&card.id)
            && card_matches_gen_pool(&gen_pool_card_of(card), filter, klass)
    }
}

impl CardsDb for RestrictedGenerationDb {
    fn get(&self, card_id: &str) -> Option<&CardData> {
        self.0.get(card_id)
    }
    fn get_by_alias(&self, card_id: &str) -> Option<&CardData> {
        self.0.get_by_alias(card_id)
    }
    fn get_by_dbf(&self, dbf_id: i64) -> Option<&CardData> {
        self.0.get_by_dbf(dbf_id)
    }
    fn related_groups_of(&self, card_id: &str) -> RelatedGroups {
        self.0.related_groups_of(card_id)
    }
    fn related_groups_in(
        &self,
        card_id: &str,
        scope: Option<crate::cards_db::RelatedParentScope>,
    ) -> RelatedGroups {
        self.0.related_groups_in(card_id, scope)
    }
    fn secrets_of_class(&self, class: &str, format: CardPoolFormat) -> Vec<CardData> {
        self.0.secrets_of_class(class, format)
    }
    fn collectible_pool(
        &self,
        filter: &GenPoolFilter,
        format: CardPoolFormat,
        klass: Option<&str>,
    ) -> Vec<CardData> {
        let mut cards = self.0.collectible_pool(filter, format, klass);
        cards.retain(|c| !self.hinges_on_facts(c, filter, klass));
        cards
    }
    fn collectible_pool_unknown(
        &self,
        filter: &GenPoolFilter,
        format: CardPoolFormat,
        klass: Option<&str>,
    ) -> usize {
        self.0.collectible_pool_unknown(filter, format, klass)
            + self
                .0
                .collectible_pool(filter, format, klass)
                .iter()
                .filter(|c| self.hinges_on_facts(c, filter, klass))
                .count()
    }
    fn past_pool(&self, filter: &GenPoolFilter, klass: Option<&str>) -> Option<Vec<CardData>> {
        let cards: Vec<_> = self
            .0
            .collectible_pool(filter, CardPoolFormat::Wild, klass)
            .into_iter()
            .filter(|c| c.set.as_deref() == Some(PAST_SET))
            .collect();
        (!cards.iter().any(|c| self.hinges_on_facts(c, filter, klass))).then_some(cards)
    }
    fn mechanic_facts(&self, card_id: &str) -> MechanicFacts {
        self.0.mechanic_facts(card_id)
    }
    fn class_of(&self, card_id: &str) -> Option<String> {
        self.0.class_of(card_id)
    }
    fn is_dark_gift(&self, card_id: &str) -> bool {
        self.0.is_dark_gift(card_id)
    }
    fn pool_looks_like_dark_gifts(&self, ids: &[&str]) -> bool {
        self.0.pool_looks_like_dark_gifts(ids)
    }
    fn special_pool_key(&self, ids: &[&str]) -> Option<String> {
        self.0.special_pool_key(ids)
    }
    fn is_standard_set(&self, set: &str) -> bool {
        self.0.is_standard_set(set)
    }
    fn bg_minions_by_tier(&self) -> BgMinionPool {
        self.0.bg_minions_by_tier()
    }
}

/// 普通派系 `any` 不点名补充标签，但隐含排除取决于补充事实；任何一支拿不准，整个并集都不出，
/// 而不是把其余几支当成完整的池。补充事实未知、却被其余条件排除的牌不算。
#[test]
fn unknown_facts_hide_plain_any_pools_through_implicit_exclusions() {
    let cards = vec![
        card("TSC_772", "SPELL", "MAGE"),
        school("M_FIRE", "FIRE"),
        school("M_FROST", "FROST"),
        school("M_NATURE", "NATURE"),
        school("M_ARCANE", "ARCANE"),
        card("M_MINION", "MINION", "MAGE"),
    ];
    let rules = gen_pool(json!({
        "TSC_772": { "any": [
            { "spellSchool": "FIRE", "type": "SPELL" },
            { "spellSchool": "FROST", "type": "SPELL" },
            { "spellSchool": "NATURE", "type": "SPELL" }
        ] }
    }));
    let schools = |unknown: &[&str]| {
        let db = RestrictedGenerationDb(map_db(cards.clone(), unknown));
        let mut t = tracker_on(Box::new(db), std::slice::from_ref(&rules));
        t.cs.hero_classes.insert(1, "MAGE".into());
        pool(&t, "TSC_772", Me)
    };
    let all = want(&["M_FIRE", "M_FROST", "M_NATURE"]);
    assert_eq!(schools(&[]), all);
    assert_eq!(schools(&["M_ARCANE", "M_MINION"]), all, "其余条件已排除");
    assert_eq!(
        schools(&["M_NATURE"]),
        None,
        "自然一支拿不准，不能只列火焰与冰霜"
    );
}

/// `any` 里的过去池一支有补充事实未知的牌时展不开，整个并集不出，不把其余几支当成完整的池；
/// 过去系列之外的未知牌不影响。
#[test]
fn unknown_facts_in_a_past_branch_hide_the_whole_any_pool() {
    let past = |id: &str| {
        with(card(id, "MINION", "NEUTRAL"), |c| {
            c.set = Some(PAST_SET.into());
        })
    };
    let cards = vec![
        card("PAST_ANY", "SPELL", "MAGE"),
        past("P_OLD"),
        past("P_NEW"),
        school("M_FIRE", "FIRE"),
        with(card("C_NEW", "MINION", "NEUTRAL"), |c| {
            c.set = Some("CORE".into());
        }),
    ];
    let rules = gen_pool(json!({
        "PAST_ANY": { "any": [
            { "source": "past", "type": "MINION", "anyClass": true },
            { "spellSchool": "FIRE", "type": "SPELL" }
        ] }
    }));
    let union = |unknown: &[&str]| {
        let db = RestrictedGenerationDb(map_db(cards.clone(), unknown));
        let mut t = tracker_on(Box::new(db), std::slice::from_ref(&rules));
        t.cs.hero_classes.insert(1, "MAGE".into());
        pool(&t, "PAST_ANY", Me)
    };
    let all = want(&["M_FIRE", "P_NEW", "P_OLD"]);
    assert_eq!(union(&[]), all);
    assert_eq!(union(&["C_NEW"]), all, "不在过去系列里");
    assert_eq!(
        union(&["P_NEW"]),
        None,
        "过去池一支拿不准，不能只列火焰法术"
    );
}

/// 对局内集合（打出过的牌）里补充事实未知的牌，过滤器点名补充标签时整块不出；
/// 卡面上已有这个标签的未知牌照常算，不点名补充标签的池不受影响。
#[test]
fn unknown_facts_hide_observed_pools_that_name_a_supplement_tag() {
    let cards = vec![
        card("DMF_188", "SPELL", "NEUTRAL"),
        card("TAUNT_Q", "SPELL", "NEUTRAL"),
        mechanic("K_CORR", "MINION", "NEUTRAL", "CORRUPTED_CARD"),
        mechanic("K_TAUNT", "MINION", "NEUTRAL", "TAUNT"),
        mechanic("U_NATIVE", "MINION", "NEUTRAL", "CORRUPTED_CARD"),
        card("U_NEW", "MINION", "NEUTRAL"),
    ];
    let rules = || {
        gen_pool(json!({
            "DMF_188": { "source": "played", "anyClass": true, "mechanic": "CORRUPTED_CARD", "excludeSelf": false },
            "TAUNT_Q": { "source": "played", "anyClass": true, "mechanic": "TAUNT", "excludeSelf": false }
        }))
    };
    let played = |unknown: &[&str]| {
        let mut t = tracker_with_unknown(cards.clone(), &[rules()], unknown);
        for id in ["K_CORR", "K_TAUNT", "U_NATIVE", "U_NEW"] {
            t.cs.played.mine.insert(id.into(), 1);
        }
        t
    };
    assert_eq!(
        pool(&played(&[]), "DMF_188", Me),
        want(&["K_CORR", "U_NATIVE"])
    );
    let t = played(&["U_NEW"]);
    assert_eq!(pool(&t, "DMF_188", Me), None, "未知的牌可能是腐化过的牌");
    assert_eq!(
        pool(&t, "TAUNT_Q", Me),
        want(&["K_TAUNT"]),
        "TAUNT 是原生标签"
    );
    assert_eq!(
        pool(&played(&["U_NATIVE"]), "DMF_188", Me),
        want(&["K_CORR", "U_NATIVE"]),
        "卡面上已有这个标签"
    );
}

/// 场上随从没观测到休眠标签、卡面也没有，而它的补充事实未知时，“是否休眠”说不准，
/// 依赖它的相对费用池整块不出。
#[test]
fn unknown_facts_hide_relative_pools_that_check_dormant() {
    let cards = vec![
        card("CATA_567", "SPELL", "SHAMAN"),
        with(card("M_NEW", "MINION", "NEUTRAL"), |c| c.cost = 3),
        with(card("FOUR", "MINION", "NEUTRAL"), |c| c.cost = 4),
    ];
    let rules = || {
        gen_pool(json!({
            "CATA_567": { "type": "MINION", "anyClass": true, "excludeSelf": false,
                "relativeCost": { "source": "friendlyMinions", "offset": 1, "evolve": true } }
        }))
    };
    let board = |unknown: &[&str]| {
        let mut t = tracker_with_unknown(cards.clone(), &[rules()], unknown);
        let mut p = parser("");
        log(
            &mut p,
            &mut t,
            "+60 M_NEW\n:t=MINION\n:p=1\n:COST=3\n:z=HAND\n>PLAY 60 0\n@60 z=PLAY\n.",
        );
        t
    };
    assert_eq!(pool(&board(&[]), "CATA_567", Me), want(&["FOUR"]));
    assert_eq!(
        pool(&board(&["M_NEW"]), "CATA_567", Me),
        None,
        "未知的随从可能在休眠"
    );
}

/// 抽牌池点名补充标签（连击）时，牌库里补充事实未知的牌让池整块不出；不点名的抽牌池照常。
#[test]
fn unknown_facts_hide_draw_pools_that_name_a_supplement_tag() {
    let cards = vec![
        card("GIL_557", "SPELL", "ROGUE"),
        card("DRAW_ANY", "SPELL", "NEUTRAL"),
        mechanic("R_COMBO", "MINION", "ROGUE", "COMBO"),
        card("D_NEW", "MINION", "NEUTRAL"),
    ];
    let files = || {
        [(
            "poolRules.json",
            json!({ "schema": "hearthmate.rules.poolRules/1",
                "drawPool": { "rules": {
                    "GIL_557": { "mechanic": "COMBO" },
                    "DRAW_ANY": { "type": "MINION" }
                } } }),
        )]
    };
    let with_deck = |unknown: &[&str]| {
        let mut t = tracker_with_unknown(cards.clone(), &files(), unknown);
        for id in ["R_COMBO", "D_NEW"] {
            let dbf = t.cards.get(id).map(|c| c.dbf_id).expect(id);
            t.deck.add(dbf, 1);
        }
        t
    };
    assert_eq!(pool(&with_deck(&[]), "GIL_557", Me), want(&["R_COMBO"]));
    let t = with_deck(&["D_NEW"]);
    assert_eq!(pool(&t, "GIL_557", Me), None, "未知的随从可能是连击牌");
    assert_eq!(pool(&t, "DRAW_ANY", Me), want(&["D_NEW", "R_COMBO"]));
}
