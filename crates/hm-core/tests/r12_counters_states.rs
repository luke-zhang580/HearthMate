//! 第十二轮 L2b：三个「现成状态 + 新计数器 id」的接线——弃牌数（地狱公爵 `CATA_493`）读墓地里的弃牌条目、邪能法术数
//! （贪婪的邪能钓鱼者 `CATA_529`）读学派施放计数、雷弗拉尔（`EDR_526`）读本局打出记录。每族一条「本侧有该卡 → 计数随事件
//! 增长、徽章自动显示」，一条「没有 → 值照记但不显示」。区移动一律由解析器从场景行产生（`test_support::scenario`）。

use hm_contract::counters::CounterSide;
use hm_core::cards_db::CardData;
use hm_core::counters::badges::{counter_badges, BadgeInput, BadgeSettings};
use hm_core::log::power::PowerLogParser;
use hm_core::rules::RuleSet;
use hm_core::test_support::scenario;
use hm_core::test_support::MapCardsDb;
use hm_core::tracker::Tracker;
use hm_core::types::SpecialCounterId;
use std::path::PathBuf;

const DUKE: i64 = 493;
const FELFISHER: i64 = 529;
const RENFERAL: i64 = 526;

fn card(id: &str, dbf_id: i64, card_type: &str) -> CardData {
    CardData {
        id: id.into(),
        dbf_id,
        name: format!("卡{id}"),
        cost: 2,
        card_type: Some(card_type.into()),
        collectible: true,
        ..CardData::default()
    }
}

fn spell(id: &str, dbf_id: i64, school: &str) -> CardData {
    CardData {
        spell_school: Some(school.into()),
        ..card(id, dbf_id, "SPELL")
    }
}

fn rules() -> RuleSet {
    let rules = RuleSet::load(
        &PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("data")
            .join("rules"),
    );
    assert!(rules.rule_data_issues().is_empty());
    rules
}

/// 开到第 3 回合（我方回合，本地 = 1、对手 = 2）的追踪器与解析器；卡库里有三张激活牌和几张陪练牌。
fn game() -> (Tracker, PowerLogParser) {
    let db = MapCardsDb::from_cards([
        card("CATA_493", DUKE, "MINION"),
        card("CATA_529", FELFISHER, "MINION"),
        card("EDR_526", RENFERAL, "MINION"),
        card("JUNK_M", 601, "MINION"),
        spell("JUNK_S", 602, "SHADOW"),
        spell("FEL_S", 603, "FEL"),
        spell("FIRE_S", 604, "FIRE"),
    ]);
    let mut t = Tracker::new(Box::new(db))
        .with_now(Box::new(|| 1_789_819_200_000))
        .with_rules(Box::new(rules()));
    let p = scenario::game(&mut t, "");
    (t, p)
}

/// 场景行一批喂给追踪器（定义块末尾补一条 STEP 让解析器封口）。
fn log(t: &mut Tracker, p: &mut PowerLogParser, text: &str) {
    scenario::power(
        p,
        t,
        &format!("{}\n@1 STEP=MAIN_ACTION", text.trim_end()),
        usize::MAX,
    );
}

/// 一张牌进手（带类型 / 控制者）。
fn in_hand(eid: i64, card: &str, kind: &str, controller: i64) -> String {
    format!("+{eid} {card}\n:t={kind}\n:p={controller}\n:z=HAND\n")
}

/// 手里的随从打出（PLAY 块内进场）。
fn play(eid: i64) -> String {
    format!(">PLAY {eid} 0\n@{eid} z=PLAY\n.\n")
}

/// 手里的法术施放完毕（PLAY 块封口）。
fn cast(eid: i64) -> String {
    format!(">PLAY {eid} 0\n@{eid} z=PLAY\n@{eid} z=GRAVEYARD\n.\n")
}

/// 施放 `spell` 时它的效果弃掉手里的 `victim`（弃牌发生在施放者的 POWER 块里，被弃的牌不在自己的 PLAY 块内）。
fn cast_and_discard(spell: i64, victim: i64) -> String {
    format!(
        ">PLAY {spell} 0\n@{spell} z=PLAY\n>POWER {spell} 0\n@{victim} z=GRAVEYARD\n.\n@{spell} z=GRAVEYARD\n.\n"
    )
}

/// 该侧某枚徽章的数值文案；没出徽章时 `None`（天梯对局中、计数器模块开、全 auto）。
fn badge(t: &Tracker, id: SpecialCounterId, side: CounterSide) -> Option<String> {
    let counters = t.counters_vm().expect("对局中");
    let settings = BadgeSettings {
        show_counters: true,
        ..BadgeSettings::default()
    };
    let badges = counter_badges(&BadgeInput {
        counters: Some(&counters),
        settings: &settings,
        in_game: true,
        game_type: Some("GT_RANKED"),
        my_class: None,
        opp_class: None,
        my_deck_left: None,
        opp_deck_left: 30,
        my_spell_results_lost: t.spell_results_lost(true),
        opp_spell_results_lost: t.spell_results_lost(false),
        history_gap: None,
        turn: 3,
        unknown: &t.unknown_counters(),
        unreachable: &[],
    });
    badges
        .iter()
        .find(|b| b.id == id && b.side == side)
        .map(|b| b.text.raw.clone().unwrap_or_default())
}

const MINE: CounterSide = CounterSide::Mine;
const OPP: CounterSide = CounterSide::Opp;

/* ─────────────────────── CATA_493 地狱公爵：本局弃牌数 ─────────────────────── */

/// 手里有地狱公爵：弃牌数随每次「从手牌进墓地且不是打出」+1（按实体，同名牌不去重），施放的法术进墓地不算；
/// 对手弃牌记在对手侧，但对手没亮出过协同牌就不显示。
#[test]
fn discarded_grows_with_each_discard_when_duke_is_held() {
    let (mut t, mut p) = game();
    log(
        &mut t,
        &mut p,
        &(in_hand(100, "CATA_493", "M", 1)
            + &in_hand(101, "JUNK_M", "M", 1)
            + &in_hand(102, "JUNK_S", "S", 1)
            + &in_hand(103, "JUNK_M", "M", 1)
            + &in_hand(104, "JUNK_S", "S", 1)
            + &in_hand(200, "JUNK_M", "M", 2)),
    );
    let vm = t.counters_vm().expect("对局中");
    assert_eq!(vm.my_discarded, None, "还没弃牌时缺省");
    assert_eq!(vm.my_discarded_synergy, Some(true), "手里有地狱公爵即协同");
    assert_eq!(
        badge(&t, SpecialCounterId::Discarded, MINE).as_deref(),
        Some("0")
    );

    log(&mut t, &mut p, &cast_and_discard(102, 101));
    let vm = t.counters_vm().expect("对局中");
    assert_eq!(
        vm.my_discarded,
        Some(1),
        "被弃的随从算一张，施放完的法术不算"
    );

    log(&mut t, &mut p, &cast_and_discard(104, 103));
    let vm = t.counters_vm().expect("对局中");
    assert_eq!(vm.my_discarded, Some(2), "同名牌再弃一张照加");
    assert_eq!(
        badge(&t, SpecialCounterId::Discarded, MINE).as_deref(),
        Some("2")
    );

    log(&mut t, &mut p, "@200 z=GRAVEYARD");
    let vm = t.counters_vm().expect("对局中");
    assert_eq!(vm.opp_discarded, Some(1), "对手弃牌记在对手侧");
    assert_eq!(vm.opp_discarded_synergy, None);
    assert_eq!(
        badge(&t, SpecialCounterId::Discarded, OPP),
        None,
        "对手没亮出过地狱公爵 / 鲜血女王：有数也不显示"
    );
}

/// 没有地狱公爵（也没有鲜血女王）：弃牌数照记，但两侧都不出徽章。
#[test]
fn discarded_stays_hidden_without_a_synergy_card() {
    let (mut t, mut p) = game();
    log(
        &mut t,
        &mut p,
        &(in_hand(101, "JUNK_M", "M", 1) + &in_hand(102, "JUNK_S", "S", 1)),
    );
    log(&mut t, &mut p, &cast_and_discard(102, 101));
    let vm = t.counters_vm().expect("对局中");
    assert_eq!(vm.my_discarded, Some(1));
    assert_eq!(vm.my_discarded_synergy, None);
    assert_eq!(badge(&t, SpecialCounterId::Discarded, MINE), None);
    assert_eq!(badge(&t, SpecialCounterId::Discarded, OPP), None);
    // 战棋里手牌进墓地是酒馆流程，不算弃牌：值也不给
    t.bg.bg_mode = true;
    assert_eq!(t.counters_vm().expect("对局中").my_discarded, None);
}

/* ─────────────────────── CATA_529 贪婪的邪能钓鱼者：本局邪能法术施放数 ─────────────────────── */

/// 卡组里有邪能钓鱼者：每施放完一个邪能法术 +1，别的学派不算；对手的邪能法术记在对手侧、不显示。
#[test]
fn fel_spells_count_fel_casts_when_felfisher_is_in_deck() {
    let (mut t, mut p) = game();
    t.deck.add(FELFISHER, 1);
    log(
        &mut t,
        &mut p,
        &(in_hand(110, "FEL_S", "S", 1)
            + &in_hand(111, "FEL_S", "S", 1)
            + &in_hand(112, "FIRE_S", "S", 1)
            + &in_hand(210, "FEL_S", "S", 2)),
    );
    let vm = t.counters_vm().expect("对局中");
    assert_eq!(vm.my_fel_spells, None);
    assert_eq!(
        vm.my_fel_spells_synergy,
        Some(true),
        "卡组里有邪能钓鱼者即协同"
    );
    assert_eq!(
        badge(&t, SpecialCounterId::FelSpells, MINE).as_deref(),
        Some("0")
    );

    log(&mut t, &mut p, &cast(110));
    assert_eq!(t.counters_vm().expect("对局中").my_fel_spells, Some(1));
    log(&mut t, &mut p, &cast(112));
    assert_eq!(
        t.counters_vm().expect("对局中").my_fel_spells,
        Some(1),
        "火焰法术不算"
    );
    log(&mut t, &mut p, &cast(111));
    let vm = t.counters_vm().expect("对局中");
    assert_eq!(vm.my_fel_spells, Some(2));
    assert_eq!(
        badge(&t, SpecialCounterId::FelSpells, MINE).as_deref(),
        Some("2")
    );

    log(&mut t, &mut p, &cast(210));
    let vm = t.counters_vm().expect("对局中");
    assert_eq!(vm.opp_fel_spells, Some(1), "对手的邪能法术记在对手侧");
    assert_eq!(vm.opp_fel_spells_synergy, None);
    assert_eq!(badge(&t, SpecialCounterId::FelSpells, OPP), None);
}

/// 没有邪能钓鱼者：施放数照记，不出徽章。
#[test]
fn fel_spells_stay_hidden_without_felfisher() {
    let (mut t, mut p) = game();
    log(&mut t, &mut p, &in_hand(110, "FEL_S", "S", 1));
    log(&mut t, &mut p, &cast(110));
    let vm = t.counters_vm().expect("对局中");
    assert_eq!(vm.my_fel_spells, Some(1));
    assert_eq!(vm.my_fel_spells_synergy, None);
    assert_eq!(badge(&t, SpecialCounterId::FelSpells, MINE), None);
    assert_eq!(badge(&t, SpecialCounterId::FelSpells, OPP), None);
}

/* ─────────────────────── EDR_526 雷弗拉尔：本局打出次数 ─────────────────────── */

/// 手里有雷弗拉尔：还没打出时显示 0；每打出一次 +1，回手再打、另一张复制都算；对手打出后对手侧也出。
#[test]
fn renferal_counts_every_play_when_held_or_played() {
    let (mut t, mut p) = game();
    log(
        &mut t,
        &mut p,
        &(in_hand(120, "EDR_526", "M", 1)
            + &in_hand(121, "EDR_526", "M", 1)
            + "+220\n:t=M\n:p=2\n:z=HAND\n"),
    );
    let vm = t.counters_vm().expect("对局中");
    assert_eq!(vm.my_renferal, None);
    assert_eq!(vm.my_renferal_synergy, Some(true), "手里有雷弗拉尔即协同");
    assert_eq!(
        badge(&t, SpecialCounterId::Renferal, MINE).as_deref(),
        Some("0")
    );
    assert_eq!(badge(&t, SpecialCounterId::Renferal, OPP), None);

    log(&mut t, &mut p, &play(120));
    assert_eq!(t.counters_vm().expect("对局中").my_renferal, Some(1));
    // 回手再打
    log(&mut t, &mut p, &format!("@120 z=HAND\n{}", play(120)));
    assert_eq!(
        t.counters_vm().expect("对局中").my_renferal,
        Some(2),
        "回手再打算第二次"
    );
    log(&mut t, &mut p, &play(121));
    let vm = t.counters_vm().expect("对局中");
    assert_eq!(vm.my_renferal, Some(3), "另一张复制也算");
    assert_eq!(
        badge(&t, SpecialCounterId::Renferal, MINE).as_deref(),
        Some("3")
    );

    // 对手亮出并打出雷弗拉尔：对手侧从不显示变成 1
    log(
        &mut t,
        &mut p,
        &format!("~220 EDR_526\n:z=HAND\n{}", play(220)),
    );
    let vm = t.counters_vm().expect("对局中");
    assert_eq!(vm.opp_renferal, Some(1));
    assert_eq!(
        badge(&t, SpecialCounterId::Renferal, OPP).as_deref(),
        Some("1")
    );
}

/// 两侧都没有雷弗拉尔：打出别的随从不计，两侧都不出徽章（对手侧 0 不显示，照 Firestone）。
#[test]
fn renferal_stays_hidden_when_nobody_has_it() {
    let (mut t, mut p) = game();
    log(
        &mut t,
        &mut p,
        &(in_hand(101, "JUNK_M", "M", 1) + "+201 JUNK_M\n:t=M\n:p=2\n:z=HAND\n"),
    );
    log(&mut t, &mut p, &(play(101) + &play(201)));
    let vm = t.counters_vm().expect("对局中");
    assert_eq!(vm.my_renferal, None);
    assert_eq!(vm.opp_renferal, None);
    assert_eq!(vm.my_renferal_synergy, None);
    assert_eq!(badge(&t, SpecialCounterId::Renferal, MINE), None);
    assert_eq!(badge(&t, SpecialCounterId::Renferal, OPP), None);
}
