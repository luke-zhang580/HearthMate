//! `card-support-20261106` R12（L2a）：英雄技能次数（`heroPower`）与友方随从阵亡（`died`）两枚**现成**计数器
//! 只差自动显示表——本侧卡组（导入的牌表）、手牌或已打出里有明根捕食花 `EDR_477` / 星涌术 `EDR_941` 等激活牌时，
//! 计数为 0 也自动显示；没有时维持原口径（有值才显）。表在 `data/rules/specialCounters.json` 的
//! `HERO_POWER_COUNTER_CARDS` / `DIED_COUNTER_CARDS`（Firestone 19.3.2 `hero-power-used.ts` /
//! `friendly-minions-dead-this-game.ts` 的 `cards`），协同旗经 `apply_synergies` 写进 `CountersVM`，
//! 徽章在 `counters/badges.rs` 的 Auto 口径里读它。
//!
//! 开局、英雄技能次数（玩家标签 `NUM_TIMES_HERO_POWER_USED_THIS_GAME`）与对手的打出都由 [`PowerLogParser`] 从
//! 场景行产生（`test_support::scenario`），不手写事件、不直接写会话状态（复审 G2-L2a-2）。

use hm_contract::counters::CounterSide;
use hm_core::cards_db::CardData;
use hm_core::counters::badges::{counter_badges, BadgeInput, BadgeSettings};
use hm_core::deckstring::{encode_deckstring, DeckDefinition};
use hm_core::events::PowerEvent;
use hm_core::log::power::PowerLogParser;
use hm_core::rules::RuleSet;
use hm_core::test_support::scenario::{dealt, header, lines};
use hm_core::test_support::MapCardsDb;
use hm_core::tracker::deckstring_impl::HmDeckstring;
use hm_core::tracker::Tracker;
use hm_core::types::{SpecialCounterId, UiText};
use std::path::PathBuf;

/// 明根捕食花 / 星涌术 / 与任何计数器表都无关的填充牌。
const GLOWROOT_LURE: (&str, i64) = ("EDR_477", 1001);
const STARSURGE: (&str, i64) = ("EDR_941", 1002);
const FILLER: (&str, i64) = ("FILLER_1", 1003);

fn card(id: &str, dbf_id: i64, card_type: &str) -> CardData {
    CardData {
        id: id.into(),
        dbf_id,
        name: format!("卡{id}"),
        cost: 3,
        card_type: Some(card_type.into()),
        collectible: true,
        ..CardData::default()
    }
}

fn repo_rules() -> RuleSet {
    let rules = RuleSet::load(
        &PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("data")
            .join("rules"),
    );
    assert!(
        rules.rule_data_issues().is_empty(),
        "仓库规则表应当干净：{:?}",
        rules.rule_data_issues()
    );
    rules
}

/// 解析器开一局（本地 = 1、对手 = 2，开场与 `r12_history_gap_badges.rs` 的 `begun` 同一套）：`deal` 的实体
/// （`eid:card:controller:zone`，card 可空）在开局发牌期建好，到第 3 回合（我方行动）。
fn begun(deal: &str) -> (Tracker, PowerLogParser) {
    let db = MapCardsDb::from_cards([
        card(GLOWROOT_LURE.0, GLOWROOT_LURE.1, "MINION"),
        card(STARSURGE.0, STARSURGE.1, "SPELL"),
        card(FILLER.0, FILLER.1, "MINION"),
    ]);
    let mut t = Tracker::new(Box::new(db))
        .with_now(Box::new(|| 1_789_819_200_000))
        .with_rules(Box::new(repo_rules()))
        .with_deckstring(Box::new(HmDeckstring));
    let mut p = PowerLogParser::new();
    feed(&mut t, &header(&mut p));
    feed(
        &mut t,
        &[PowerEvent::LocalPlayer {
            player_id: 1,
            name: Some("Me#1".into()),
        }],
    );
    log(
        &mut t,
        &mut p,
        &(dealt(deal) + "@1 STEP=MAIN_READY\n@1 TURN=3\n@2 CURRENT_PLAYER=1"),
    );
    (t, p)
}

fn feed(t: &mut Tracker, evs: &[PowerEvent]) {
    t.feed_power_events(evs, false, true);
}

/// 场景行经解析器喂给 tracker（一批）。
fn log(t: &mut Tracker, p: &mut PowerLogParser, text: &str) {
    feed(t, &lines(p, text));
}

/// 交给对手：第 4 回合。
const OPP_TURN: &str = "@1 TURN=4\n@2 CURRENT_PLAYER=0\n@3 CURRENT_PLAYER=1";

/// 把若干 `(dbfId, 张数)` 组成卡组码手动导入（= TS `importDeck`，同 `dynamic_related.rs`）。
fn import_deck(t: &mut Tracker, cards: &[(i64, i64)]) {
    let def = DeckDefinition {
        format: 2,
        heroes: vec![637],
        cards: cards.to_vec(),
        sideboards: Vec::new(),
    };
    let code = encode_deckstring(&def).expect("编码卡组码");
    t.set_active_deck(&code).expect("导入卡组码");
}

/// 该计数器该侧按 Auto 口径出不出徽章，出的话数值文案是什么（计数器模块开、三态全 auto、构筑对局中）。
fn badge(t: &Tracker, id: SpecialCounterId, side: CounterSide) -> Option<UiText> {
    let vm = t.counters_vm().expect("对局中");
    let settings = BadgeSettings {
        show_counters: true,
        ..BadgeSettings::default()
    };
    counter_badges(&BadgeInput {
        counters: Some(&vm),
        settings: &settings,
        in_game: true,
        game_type: Some("GT_RANKED"),
        my_class: None,
        opp_class: None,
        my_deck_left: None,
        opp_deck_left: 30,
        my_spell_results_lost: false,
        opp_spell_results_lost: false,
        history_gap: None,
        turn: t.game_vm().turn,
        unknown: &[],
    })
    .into_iter()
    .find(|b| b.id == id && b.side == side)
    .map(|b| b.text)
}

/// 两张表的成员与 Firestone 19.3.2 `cards` 同集：明根捕食花 + 冰霜巨人；星涌术 + 艾森娜 + 乌祖尔巨人。
#[test]
fn auto_display_tables_list_the_firestone_cards() {
    let rules = repo_rules();
    let ids = |name: &str| -> Vec<String> {
        rules
            .special_counters()
            .table(name)
            .iter()
            .cloned()
            .collect()
    };
    assert_eq!(ids("HERO_POWER_COUNTER_CARDS"), ["EDR_477", "AT_120"]);
    assert_eq!(ids("DIED_COUNTER_CARDS"), ["EDR_941", "EDR_430", "AV_265"]);
}

/// 卡组里没有明根捕食花：英雄技能次数维持「用过才显」；有它：0 次也出徽章，用过后照常计数。对手侧不受我方卡组影响。
/// 次数读游戏在玩家实体上维护的 `NUM_TIMES_HERO_POWER_USED_THIS_GAME`（解析器转发成玩家标签 → `on_player_tag`）。
#[test]
fn glowroot_lure_in_deck_shows_the_hero_power_counter_at_zero() {
    let (mut without, _) = begun("");
    import_deck(&mut without, &[(FILLER.1, 30)]);
    let vm = without.counters_vm().expect("对局中");
    assert_eq!((vm.my_hero_power, vm.my_hero_power_synergy), (0, None));
    assert_eq!(
        badge(&without, SpecialCounterId::HeroPower, CounterSide::Mine),
        None,
        "没有激活牌、没用过英雄技能：不显示"
    );

    let (mut with, mut p) = begun("");
    import_deck(&mut with, &[(GLOWROOT_LURE.1, 1), (FILLER.1, 29)]);
    let vm = with.counters_vm().expect("对局中");
    assert_eq!(
        (vm.my_hero_power_synergy, vm.opp_hero_power_synergy),
        (Some(true), None)
    );
    assert_eq!(
        badge(&with, SpecialCounterId::HeroPower, CounterSide::Mine),
        Some(UiText::raw("0")),
        "卡组有明根捕食花：0 次也显示"
    );
    assert_eq!(
        badge(&with, SpecialCounterId::HeroPower, CounterSide::Opp),
        None,
        "我方卡组不拉起对手侧"
    );
    // 用过两次英雄技能：本地玩家实体（EntityID=2）的标签
    log(
        &mut with,
        &mut p,
        "@2 NUM_TIMES_HERO_POWER_USED_THIS_GAME=2",
    );
    let vm = with.counters_vm().expect("对局中");
    assert_eq!(vm.my_hero_power, 2);
    assert_eq!(
        badge(&with, SpecialCounterId::HeroPower, CounterSide::Mine),
        Some(UiText::raw("2"))
    );
}

/// 卡组里没有星涌术：友方随从阵亡维持「有阵亡才显」；有它：0 个也出徽章。对手打出过星涌术时对手侧同样拉起
/// （对手回合里对手手里的牌亮出身份并经 PLAY 块打出 → `note_opp_play` 记进 `opp_played`）。
#[test]
fn starsurge_in_deck_shows_the_friendly_deaths_counter_at_zero() {
    let (mut without, _) = begun("");
    import_deck(&mut without, &[(FILLER.1, 30)]);
    let vm = without.counters_vm().expect("对局中");
    assert_eq!((vm.my_minions_died, vm.my_died_synergy), (0, None));
    assert_eq!(
        badge(&without, SpecialCounterId::Died, CounterSide::Mine),
        None,
        "没有激活牌、没有阵亡：不显示"
    );

    // 对手手里一张身份未知的牌（20）
    let (mut with, mut p) = begun("20::2:HAND");
    import_deck(&mut with, &[(STARSURGE.1, 2), (FILLER.1, 28)]);
    let vm = with.counters_vm().expect("对局中");
    assert_eq!(
        (vm.my_died_synergy, vm.opp_died_synergy),
        (Some(true), None)
    );
    assert_eq!(
        badge(&with, SpecialCounterId::Died, CounterSide::Mine),
        Some(UiText::raw("0")),
        "卡组有星涌术：0 个也显示"
    );
    assert_eq!(
        badge(&with, SpecialCounterId::Died, CounterSide::Opp),
        None,
        "对手还没亮出激活牌：对手侧不显示"
    );
    // 对手回合：那张牌亮出是星涌术并施放（PLAY 块内进场、再入墓地）→ 对手侧也按表拉起
    log(&mut with, &mut p, OPP_TURN);
    log(
        &mut with,
        &mut p,
        "~20 EDR_941\n:t=S\n>PLAY 20 0\n@20 z=PLAY\n@20 z=GRAVEYARD\n.",
    );
    assert_eq!(
        with.cs.opp_played.get(STARSURGE.0),
        Some(&1),
        "用例前提：对手的打出走到了 opp_played"
    );
    let vm = with.counters_vm().expect("对局中");
    assert_eq!(vm.opp_died_synergy, Some(true));
    assert_eq!(
        badge(&with, SpecialCounterId::Died, CounterSide::Opp),
        Some(UiText::raw("0"))
    );
}
