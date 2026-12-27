//! 畸形的 `TAG_SCRIPT_DATA_NUM_1` 不当数值。
//!
//! 解析器把构筑里畸形的 `TAG_SCRIPT_DATA_NUM_1`（整数之外的写法，如 `5x`）记成 −1 作废观测（`log/power.rs` 的
//! `entity_tag_value`，LOG-04）；tracker 消费侧统一经 `constructed.rs` 的 `script_num` 把负值读成 `None`，并把该
//! 实体 / 控制者记成**作废标记**（账上值 `None`，区别于「没见过」的无键）：深渊诅咒、死亡之翼减费、葛拉卡、
//! 基尔加丹的计数器回「不知道」——既不是 −1，也不是旧值，也不是「没见过」的 0——徽章任何模式（含 Always）都不出，
//! 直到下一次正常观测恢复。死亡之翼按附魔实体记、取本侧之和：任一张作废整侧的和都不知道。
//! `TAG_SCRIPT_DATA_NUM_2` 解析器不做严格解析，负值只会以字面 `-1` 出现，消费侧同一口径。
//!
//! 阿沙隆的两格进化（`TLC_229t14e` 的 `NUM_1/2`）同口径：作废的那格记 −1，本侧名单整枚「不知道」；效果进度
//!（艾维娜 `EDR_464e2` 的 `NUM_1`）作废后面板不写「0/3」这种确定口气的错值，而是不写进度（H 01:24）。
//!
//! 实体与标签都经 [`PowerLogParser`] 产生（场景行 → 解析器 → [`Tracker`]），不手写事件。

use hm_contract::ipc::CounterSide;
use hm_core::counters::badges::{counter_badges, BadgeInput, BadgeSettings};
use hm_core::counters::{default_counter_modes, CounterSideModes, CounterVis, SpecialCounterId};
use hm_core::events::PowerEvent;
use hm_core::log::power::PowerLogParser;
use hm_core::rules::RuleSet;
use hm_core::test_support::scenario::named_card;
use hm_core::test_support::scenario::{self, header};
use hm_core::test_support::MapCardsDb;
use hm_core::tracker::Tracker;
use std::path::PathBuf;

use SpecialCounterId as C;

/// 规则表点名的真卡（`specialCounters.json`）：深渊诅咒衍生物、奥卓克希昂的减费附魔、潜入葛拉卡、基尔加丹的传送门。
fn new_tracker() -> Tracker {
    let rules = RuleSet::load(
        &PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("data")
            .join("rules"),
    );
    assert!(rules.rule_data_issues().is_empty());
    let db = MapCardsDb::from_cards([
        named_card(2, "TSC_955t", 10, "SPELL"),
        named_card(2, "CATA_497e", 11, "ENCHANTMENT"),
        named_card(2, "TLC_426", 12, "SPELL"),
        named_card(2, "GDB_145e", 13, "ENCHANTMENT"),
        // 阿沙隆的完美异变与两次进化的卡（dbfId 20 / 21）；艾维娜的进度附魔（`deckAffect.json` 进度规则 NUM_1 / 3）
        named_card(2, "TLC_229t14e", 14, "ENCHANTMENT"),
        named_card(2, "ADAPT_A", 20, "MINION"),
        named_card(2, "ADAPT_B", 21, "MINION"),
        named_card(2, "EDR_464", 30, "MINION"),
        named_card(2, "EDR_464e2", 31, "ENCHANTMENT"),
    ]);
    Tracker::new(Box::new(db))
        .with_now(Box::new(|| 1_789_819_200_000))
        .with_rules(Box::new(rules))
}

fn feed(t: &mut Tracker, evs: &[PowerEvent]) {
    t.feed_power_events(evs, false, true);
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

fn log(t: &mut Tracker, p: &mut PowerLogParser, text: &str) {
    feed(t, &scenario::lines(p, &close_def(text)));
}

/// 开一局到第 3 回合（我方回合），本地 = 1、对手 = 2。
fn begun() -> (Tracker, PowerLogParser) {
    let mut t = new_tracker();
    let mut p = PowerLogParser::new();
    feed(&mut t, &header(&mut p));
    feed(
        &mut t,
        &[PowerEvent::LocalPlayer {
            player_id: 1,
            name: Some("Me#1".into()),
        }],
    );
    // Both players are identified in this fixture before asserting which counters are unknown.
    feed(
        &mut t,
        &[PowerEvent::Hero {
            player_id: 2,
            hero_card_id: "HERO_07".into(),
            card_class: None,
        }],
    );
    log(
        &mut t,
        &mut p,
        "@1 STEP=MAIN_READY\n@1 TURN=3\n@2 CURRENT_PLAYER=1",
    );
    (t, p)
}

/// 某枚徽章两侧的数值文案（该计数器两侧的模式 = `vis`；没有徽章为 `None`）。输入与宿主 `attach_counter_badges`
/// 同口径：历史缺口与 tracker 说「不知道」的计数都叠上。
fn badge(t: &Tracker, id: SpecialCounterId, vis: CounterVis) -> (Option<String>, Option<String>) {
    let counters = t.counters_vm();
    let game = t.game_vm();
    let mut counter_modes = default_counter_modes();
    counter_modes.insert(
        id,
        CounterSideModes {
            mine: vis,
            opp: vis,
        },
    );
    let settings = BadgeSettings {
        show_counters: true,
        click_through_locked: true,
        counter_modes,
    };
    let unknown = t.unknown_counters();
    let extra = t.extra_counters();
    let badges = counter_badges(&BadgeInput {
        counters: counters.as_ref(),
        settings: &settings,
        in_game: game.in_game,
        game_type: Some("GT_RANKED"),
        my_class: Some("WARLOCK"),
        opp_class: Some("WARLOCK"),
        my_deck_left: Some(20),
        opp_deck_left: 20,
        my_spell_results_lost: false,
        opp_spell_results_lost: false,
        history_gap: t.history_gap(),
        turn: game.turn,
        unknown: &unknown,
        unreachable: &[],
        my_starship_pool: t.has_starship_pool(true),
        opp_starship_pool: t.has_starship_pool(false),
        extra: Some(&extra),
    });
    let text = |side: CounterSide| {
        badges
            .iter()
            .find(|b| b.id == id && b.side == side)
            .map(|b| b.text.raw.clone().unwrap_or_default())
    };
    (text(CounterSide::Mine), text(CounterSide::Opp))
}

/// Auto 与 Always 下该计数器的这一侧都没有徽章。
fn hidden_in_every_mode(t: &Tracker, id: SpecialCounterId, side: CounterSide) -> bool {
    [CounterVis::Auto, CounterVis::Always]
        .into_iter()
        .all(|vis| {
            let (mine, opp) = badge(t, id, vis);
            match side {
                CounterSide::Mine => mine.is_none(),
                CounterSide::Opp => opp.is_none(),
            }
        })
}

fn some(s: &str) -> Option<String> {
    Some(s.to_owned())
}

/// 深渊诅咒：对手手里的诅咒伤害 3 → 我方「给出的诅咒」为 3；之后一条畸形的 `TAG_SCRIPT_DATA_NUM_1` 让观测作废，
/// 值回「不知道」（`None`，不是「没见过」的 `Some(0)`），Auto / Always 徽章都不出——不是 −1，也不是旧值 3；
/// 账上留作废标记，再来一条正常观测即恢复。
#[test]
fn abyssal_curse_forgets_the_value_after_a_malformed_observation() {
    let (mut t, mut p) = begun();
    log(
        &mut t,
        &mut p,
        "+100 TSC_955t\n:t=S\n:p=2\n:z=HAND\n@100 TAG_SCRIPT_DATA_NUM_1=3",
    );
    let vm = t.counters_vm().expect("对局中");
    assert_eq!(vm.my_abyssal_curse, Some(3), "前置：对手手里的诅咒伤害 3");
    assert_eq!(
        badge(&t, C::AbyssalCurse, CounterVis::Auto),
        (some("3 | 3"), None)
    );
    assert!(t.unknown_counters().is_empty(), "前置：都知道");

    log(&mut t, &mut p, "@100 TAG_SCRIPT_DATA_NUM_1=5x");
    let vm = t.counters_vm().expect("对局中");
    assert_ne!(vm.my_abyssal_curse, Some(-1), "畸形值不当数值");
    assert_ne!(vm.my_abyssal_curse, Some(3), "也不保留旧值");
    assert_eq!(
        vm.my_abyssal_curse, None,
        "回「不知道」：不是「没见过」的 Some(0)"
    );
    assert!(
        hidden_in_every_mode(&t, C::AbyssalCurse, CounterSide::Mine),
        "不知道就不出，Always 也不出"
    );
    assert_eq!(
        badge(&t, C::AbyssalCurse, CounterVis::Always),
        (None, some("0 | 0")),
        "对手侧（对手给我方的）没见过：Always 照出缺省 0 | 0"
    );
    assert_eq!(
        t.unknown_counters(),
        vec![(C::AbyssalCurse, CounterSide::Mine)],
        "只有我方「给出的诅咒」不知道；对手侧（对手给我方的）没见过，照旧"
    );
    assert_eq!(
        t.cs.abyssal_curse_latest.get(&2),
        Some(&None),
        "该控制者记成作废标记，不是删掉"
    );

    log(&mut t, &mut p, "@100 TAG_SCRIPT_DATA_NUM_1=4");
    assert_eq!(
        t.counters_vm().expect("对局中").my_abyssal_curse,
        Some(4),
        "下一条正常观测重新确定"
    );
    assert_eq!(
        badge(&t, C::AbyssalCurse, CounterVis::Auto),
        (some("4 | 4"), None)
    );
    assert!(t.unknown_counters().is_empty());
}

/// 死亡之翼减费按附魔实体记、取本侧之和：一张附魔的观测作废，整侧的和就「不知道」（不是 −1，不是旧和 5，也不是
/// 只剩另一张的 2），徽章任何模式都不出；葛拉卡与基尔加丹按控制者记最近一次的值，作废即「不知道」——手里有葛拉卡
/// （协同）也不出 0，Always 也不出。`NUM_2` 的负值以字面 `-1` 造。
#[test]
fn deathwing_golakka_and_kiljaeden_drop_the_value_on_a_malformed_observation() {
    let (mut t, mut p) = begun();
    log(
        &mut t,
        &mut p,
        "+200 CATA_497e\n:t=ENCHANTMENT\n:p=1\n:z=PLAY\n\
         +201 CATA_497e\n:t=ENCHANTMENT\n:p=1\n:z=PLAY\n\
         +300 TLC_426\n:t=S\n:p=1\n:z=HAND\n\
         +301 GDB_145e\n:t=ENCHANTMENT\n:p=2\n:z=PLAY\n\
         @200 TAG_SCRIPT_DATA_NUM_1=3\n@201 TAG_SCRIPT_DATA_NUM_1=2\n\
         @300 TAG_SCRIPT_DATA_NUM_1=2\n@301 TAG_SCRIPT_DATA_NUM_2=4",
    );
    let vm = t.counters_vm().expect("对局中");
    assert_eq!(vm.my_deathwing, Some(5), "前置：两张减费附魔 3 + 2");
    assert_eq!(vm.my_golakka, Some(2), "前置：葛拉卡 +2/+2");
    assert_eq!(vm.opp_kiljaeden, Some(4), "前置：对手传送门 +4/+4");
    assert_eq!(
        badge(&t, C::Deathwing, CounterVis::Auto),
        (some("-5"), None)
    );
    assert_eq!(
        badge(&t, C::Golakka, CounterVis::Auto),
        (some("+2/+2"), None)
    );
    assert_eq!(
        badge(&t, C::Kiljaeden, CounterVis::Auto),
        (None, some("+4/+4"))
    );
    assert!(t.unknown_counters().is_empty(), "前置：都知道");

    log(
        &mut t,
        &mut p,
        "@200 TAG_SCRIPT_DATA_NUM_1=4y\n@300 TAG_SCRIPT_DATA_NUM_1=x\n@301 TAG_SCRIPT_DATA_NUM_2=-1",
    );
    let vm = t.counters_vm().expect("对局中");
    assert_eq!(
        vm.my_deathwing, None,
        "一张附魔作废，整侧的和不知道：VM 缺省（不是 −1、不是旧和 5、也不是另一张的 2）"
    );
    assert!(
        hidden_in_every_mode(&t, C::Deathwing, CounterSide::Mine),
        "死亡之翼 Auto / Always 都不出，不出「-2」"
    );
    assert_eq!(vm.my_golakka, None, "葛拉卡不知道：VM 缺省");
    assert_eq!(vm.opp_kiljaeden, None, "基尔加丹不知道：VM 缺省");
    assert!(
        hidden_in_every_mode(&t, C::Golakka, CounterSide::Mine),
        "手里有葛拉卡（协同）也不按缺省出「+0/+0」，Always 也不出"
    );
    assert!(
        hidden_in_every_mode(&t, C::Kiljaeden, CounterSide::Opp),
        "对手传送门 Always 也不出「+0/+0」"
    );
    assert_eq!(
        t.unknown_counters(),
        vec![
            (C::Deathwing, CounterSide::Mine),
            (C::Golakka, CounterSide::Mine),
            (C::Kiljaeden, CounterSide::Opp),
        ],
        "tracker 点名不知道的恰是这三（计数器，侧）；没作废的那一侧照旧"
    );
    assert_eq!(
        badge(&t, C::Deathwing, CounterVis::Always),
        (None, some("-0")),
        "对手侧没见过：Always 照出缺省 0"
    );

    // 账上是作废标记，不是删掉
    assert_eq!(t.cs.golakka_buff.get(&1), Some(&None));
    assert_eq!(t.cs.kiljaeden_buff.get(&2), Some(&None));
    assert_eq!(
        t.cs.deathwing_discounts.get(&200),
        Some(&(1, None)),
        "作废那张附魔记成作废标记"
    );
    assert_eq!(
        t.cs.deathwing_discounts.get(&201),
        Some(&(1, Some(2))),
        "另一张照旧"
    );

    // 两张表（效果进度 / 学派充能 / 生成池费用读的 `script_data_num1`）不留 −1：读点本就把无键当不知道 / 0
    assert!(
        !t.cs.script_data_num1.contains_key(&200) && !t.cs.script_data_num1.contains_key(&300),
        "{:?}",
        t.cs.script_data_num1
    );
    assert!(
        !t.cs.script_data_num2.contains_key(&301),
        "{:?}",
        t.cs.script_data_num2
    );
    assert!(
        t.cs.script_data_num1
            .values()
            .chain(t.cs.script_data_num2.values())
            .all(|n| *n > 0),
        "表里只有正值"
    );
}

/// 作废之后再来一次正常观测即恢复：死亡之翼那张附魔重新观测到 4 → 整侧的和 4 + 2 = 6 重新可知；葛拉卡 / 基尔加丹 /
/// 深渊诅咒各自的下一条正常值重新确定；`unknown_counters` 清空，徽章照常。另一张附魔作废时整侧仍不知道——
/// 要每张都正常才恢复。
#[test]
fn values_recover_after_the_next_normal_observation() {
    let (mut t, mut p) = begun();
    log(
        &mut t,
        &mut p,
        "+100 TSC_955t\n:t=S\n:p=2\n:z=HAND\n\
         +200 CATA_497e\n:t=ENCHANTMENT\n:p=1\n:z=PLAY\n\
         +201 CATA_497e\n:t=ENCHANTMENT\n:p=1\n:z=PLAY\n\
         +300 TLC_426\n:t=S\n:p=1\n:z=HAND\n\
         +301 GDB_145e\n:t=ENCHANTMENT\n:p=2\n:z=PLAY\n\
         @100 TAG_SCRIPT_DATA_NUM_1=3\n\
         @200 TAG_SCRIPT_DATA_NUM_1=3\n@201 TAG_SCRIPT_DATA_NUM_1=2\n\
         @300 TAG_SCRIPT_DATA_NUM_1=2\n@301 TAG_SCRIPT_DATA_NUM_2=4\n\
         @100 TAG_SCRIPT_DATA_NUM_1=5x\n@200 TAG_SCRIPT_DATA_NUM_1=4y\n\
         @300 TAG_SCRIPT_DATA_NUM_1=x\n@301 TAG_SCRIPT_DATA_NUM_2=-1",
    );
    let unknown = vec![
        (C::AbyssalCurse, CounterSide::Mine),
        (C::Deathwing, CounterSide::Mine),
        (C::Golakka, CounterSide::Mine),
        (C::Kiljaeden, CounterSide::Opp),
    ];
    assert_eq!(t.unknown_counters(), unknown, "前置：四项都作废");
    for (id, side) in &unknown {
        assert!(
            hidden_in_every_mode(&t, *id, *side),
            "前置：{id:?} {side:?} 不出"
        );
    }

    // 死亡之翼：作废那张重新观测到 4 → 和 = 4 + 2
    log(&mut t, &mut p, "@200 TAG_SCRIPT_DATA_NUM_1=4");
    let vm = t.counters_vm().expect("对局中");
    assert_eq!(vm.my_deathwing, Some(6), "两张都正常才知道：4 + 2");
    assert_eq!(
        badge(&t, C::Deathwing, CounterVis::Auto),
        (some("-6"), None)
    );
    assert!(
        !t.unknown_counters()
            .contains(&(C::Deathwing, CounterSide::Mine)),
        "死亡之翼恢复，其余三项仍不知道：{:?}",
        t.unknown_counters()
    );

    // 另一张再作废：整侧又不知道
    log(&mut t, &mut p, "@201 TAG_SCRIPT_DATA_NUM_1=z");
    assert_eq!(t.counters_vm().expect("对局中").my_deathwing, None);
    assert!(
        hidden_in_every_mode(&t, C::Deathwing, CounterSide::Mine),
        "任一张作废整侧不出"
    );
    log(&mut t, &mut p, "@201 TAG_SCRIPT_DATA_NUM_1=2");
    assert_eq!(t.counters_vm().expect("对局中").my_deathwing, Some(6));

    // 葛拉卡 / 基尔加丹 / 深渊诅咒：下一条正常值重新确定
    log(
        &mut t,
        &mut p,
        "@300 TAG_SCRIPT_DATA_NUM_1=3\n@301 TAG_SCRIPT_DATA_NUM_2=5\n@100 TAG_SCRIPT_DATA_NUM_1=4",
    );
    let vm = t.counters_vm().expect("对局中");
    assert_eq!(vm.my_golakka, Some(3));
    assert_eq!(vm.opp_kiljaeden, Some(5));
    assert_eq!(vm.my_abyssal_curse, Some(4));
    assert_eq!(
        badge(&t, C::Golakka, CounterVis::Auto),
        (some("+3/+3"), None)
    );
    assert_eq!(
        badge(&t, C::Kiljaeden, CounterVis::Always),
        (some("+0/+0"), some("+5/+5")),
        "恢复后 Always 两侧照常：我方没见过出缺省 0"
    );
    assert_eq!(
        badge(&t, C::AbyssalCurse, CounterVis::Auto),
        (some("4 | 4"), None)
    );
    assert!(t.unknown_counters().is_empty(), "都恢复了");
}

/// 阿沙隆的完美异变按附魔实体记两格进化：一格的观测作废（畸形 `NUM_1`）→ 本侧名单「不知道」（`None`，不是只剩另一格），
/// Auto / Always 都不出，`unknown_counters` 点名 `(Ashalon, Mine)`；下一次正常观测即恢复。对手侧没见过照旧（Always 出「0」）。
#[test]
fn ashalon_hides_the_whole_side_after_a_malformed_slot() {
    let (mut t, mut p) = begun();
    log(
        &mut t,
        &mut p,
        "+400 TLC_229t14e\n:t=ENCHANTMENT\n:p=1\n:z=PLAY\n\
         @400 TAG_SCRIPT_DATA_NUM_1=20\n@400 TAG_SCRIPT_DATA_NUM_2=21",
    );
    let vm = t.counters_vm().expect("对局中");
    assert_eq!(
        vm.my_ashalon,
        Some(vec!["卡ADAPT_A".to_owned(), "卡ADAPT_B".to_owned()]),
        "前置：两格都知道"
    );
    assert_eq!(
        badge(&t, C::Ashalon, CounterVis::Auto),
        (some("卡ADAPT_A · 卡ADAPT_B"), None)
    );
    assert!(t.unknown_counters().is_empty(), "前置：都知道");

    log(&mut t, &mut p, "@400 TAG_SCRIPT_DATA_NUM_1=7q");
    let vm = t.counters_vm().expect("对局中");
    assert_eq!(
        vm.my_ashalon, None,
        "一格作废，整侧名单不知道：不是只剩「卡ADAPT_B」，也不是旧名单"
    );
    assert!(
        hidden_in_every_mode(&t, C::Ashalon, CounterSide::Mine),
        "Auto / Always 都不出"
    );
    assert_eq!(
        badge(&t, C::Ashalon, CounterVis::Always),
        (None, some("0")),
        "对手侧没见过：Always 照出缺省 0"
    );
    assert_eq!(
        t.unknown_counters(),
        vec![(C::Ashalon, CounterSide::Mine)],
        "tracker 点名不知道的只有我方阿沙隆"
    );
    assert_eq!(
        t.cs.ashalon_adapts.get(&400),
        Some(&(1, [-1, 21])),
        "作废那格记 −1，另一格照旧"
    );

    log(&mut t, &mut p, "@400 TAG_SCRIPT_DATA_NUM_1=20");
    assert_eq!(
        t.counters_vm().expect("对局中").my_ashalon,
        Some(vec!["卡ADAPT_A".to_owned(), "卡ADAPT_B".to_owned()]),
        "下一次正常观测恢复"
    );
    assert!(t.unknown_counters().is_empty());
}

/// 效果进度读 `script_data_num1`：艾维娜的进度附魔 `EDR_464e2`（`deckAffect.json`：`TAG_SCRIPT_DATA_NUM_1` / 3）观测 1 →
/// 面板写「1/3」；畸形观测作废后表里删键，面板**不写进度**（不是把无键读成「0/3」）；再来一条正常观测恢复「2/3」。
#[test]
fn effect_progress_is_unknown_after_a_malformed_observation() {
    use hm_contract::presentation::UiText;
    let progress = |x: &str| {
        Some(vec![UiText::with_vars(
            "overlay.questProgress",
            [("x", UiText::raw(x)), ("y", UiText::raw("3"))],
        )])
    };
    let (mut t, mut p) = begun();
    log(
        &mut t,
        &mut p,
        "+500 EDR_464e2\n:t=ENCHANTMENT\n:p=1\n:z=PLAY\n@500 TAG_SCRIPT_DATA_NUM_1=1",
    );
    let vm = t.effects_vm().expect("艾维娜的进度附魔在场");
    assert_eq!(vm.mine.len(), 1, "{:?}", vm.mine);
    assert_eq!(vm.mine[0].card_id, "EDR_464");
    assert_eq!(vm.mine[0].keywords, progress("1"), "前置：进度 1/3");

    log(&mut t, &mut p, "@500 TAG_SCRIPT_DATA_NUM_1=2z");
    let vm = t.effects_vm().expect("附魔还在场，效果仍列出");
    assert_eq!(vm.mine.len(), 1);
    assert_eq!(
        vm.mine[0].keywords, None,
        "观测作废：不写进度（不是「0/3」，也不是旧的「1/3」）"
    );
    assert!(
        !t.cs.script_data_num1.contains_key(&500),
        "表里不留 −1 / 旧值"
    );
    assert!(
        t.cs.script_data_invalid.contains(&(500, 1)),
        "记成（实体, NUM_1）的作废标记"
    );
    // 同实体正常的 NUM_2 不清 NUM_1 的作废标记
    log(&mut t, &mut p, "@500 TAG_SCRIPT_DATA_NUM_2=1");
    assert!(t.cs.script_data_invalid.contains(&(500, 1)));
    assert_eq!(
        t.effects_vm().expect("对局中").mine[0].keywords,
        None,
        "NUM_1 仍作废：进度仍不写"
    );

    log(&mut t, &mut p, "@500 TAG_SCRIPT_DATA_NUM_1=2");
    let vm = t.effects_vm().expect("对局中");
    assert_eq!(vm.mine[0].keywords, progress("2"), "下一次正常观测恢复 2/3");
    assert!(!t.cs.script_data_invalid.contains(&(500, 1)));
}
