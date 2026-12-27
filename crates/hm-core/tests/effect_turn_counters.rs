//! 死亡轮盘 `TOY_529` / 阿纳克洛斯 `RLK_919` 的回合计数走持续效果面板（`card-support-questions.md` Q17）。
//!
//! 两张都没有本机样本，做法照 HDT 2698623 的计数器类：`Counters/WheelOfDeathTurnsCounter.cs` 读附魔
//! `TOY_529e1` 的 `TAG_SCRIPT_DATA_NUM_1`，只显示数字；`Counters/AnachronosTurnCounter.cs` 读附魔 `RLK_919e`
//! 的 `TAG_SCRIPT_DATA_NUM_2`，显示「n / 2」，同侧在场数 ≥ 2 时不再更新。规则表（`deckAffect.json`
//! `playerEffects`）把两条都记成 `target: both`：附魔的控制者是谁未核实，两侧面板都出这一行；附魔在场时按游戏
//! 给的值**原样**显示，不替游戏解释「剩余还是已过」；附魔不在场不出。
//!
//! 实体与标签都经 [`PowerLogParser`] 产生（`ranked_header` 开局 → 场景行 → [`Tracker`]），不手写事件。

use hm_contract::presentation::UiText;
use hm_contract::types::{EffectKind, EffectVM, EffectsVM};
use hm_core::events::PowerEvent;
use hm_core::log::power::PowerLogParser;
use hm_core::rules::RuleSet;
use hm_core::test_support::scenario::named_card;
use hm_core::test_support::scenario::{self, ranked_header};
use hm_core::test_support::MapCardsDb;
use hm_core::tracker::Tracker;
use std::path::PathBuf;

/// 规则表点名的真卡：死亡轮盘与它的计数附魔、阿纳克洛斯与它的时间旅行附魔。
fn new_tracker() -> Tracker {
    let rules = RuleSet::load(
        &PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("data")
            .join("rules"),
    );
    assert!(
        rules.rule_data_issues().is_empty(),
        "{:?}",
        rules.rule_data_issues()
    );
    let db = MapCardsDb::from_cards([
        named_card(2, "TOY_529", 10, "SPELL"),
        named_card(2, "TOY_529e1", 11, "ENCHANTMENT"),
        named_card(2, "RLK_919", 20, "MINION"),
        named_card(2, "RLK_919e", 21, "ENCHANTMENT"),
    ]);
    Tracker::new(Box::new(db))
        .with_now(Box::new(|| 1_789_819_200_000))
        .with_rules(Box::new(rules))
}

fn feed(t: &mut Tracker, evs: &[PowerEvent]) {
    t.feed_power_events(evs, false, true);
}

/// 场景文本以实体定义收尾时补一条无关的标签变化，解析器才会把那个定义关掉。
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

/// 天梯样式开局（解析器自己从名字行认出本地玩家 1）到第 3 回合，我方回合。
fn begun() -> (Tracker, PowerLogParser) {
    let mut t = new_tracker();
    let mut p = PowerLogParser::new();
    feed(&mut t, &ranked_header(&mut p));
    log(
        &mut t,
        &mut p,
        "@1 STEP=MAIN_READY\n@1 TURN=3\n@2 CURRENT_PLAYER=1",
    );
    assert_eq!(t.cs.my_player_id, 1, "本地玩家由解析器认出");
    (t, p)
}

fn effects(t: &Tracker) -> EffectsVM {
    t.effects_vm().expect("附魔在场，面板有行")
}

/// 两侧各恰好一行，且是同一张来源卡。
fn both_sides(vm: &EffectsVM, card_id: &str) -> (EffectVM, EffectVM) {
    assert_eq!(vm.mine.len(), 1, "{:?}", vm.mine);
    assert_eq!(vm.opp.len(), 1, "{:?}", vm.opp);
    for row in [&vm.mine[0], &vm.opp[0]] {
        assert_eq!(row.card_id, card_id);
        assert_eq!(row.kind, EffectKind::Temporary);
        assert_eq!(row.entity_id, None, "玩家效果行不带实体");
    }
    (vm.mine[0].clone(), vm.opp[0].clone())
}

fn row<'a>(list: &'a [EffectVM], card_id: &str) -> &'a EffectVM {
    list.iter()
        .find(|row| row.card_id == card_id)
        .unwrap_or_else(|| panic!("{card_id} 应在 {list:?}"))
}

/// 有总数的进度：「x/y」。
fn progress(x: &str, y: &str) -> Option<Vec<UiText>> {
    Some(vec![UiText::with_vars(
        "overlay.questProgress",
        [("x", UiText::raw(x)), ("y", UiText::raw(y))],
    )])
}

/// 死亡轮盘：我方控制的 `TOY_529e1` 进场 → 两侧面板都有「死亡轮盘」一行，文案写 `x/5`；
/// 剩余 ≤ 2 回合时点亮致命倒计时标记 `danger: Some(true)`；值变跟着变；离场行消失。
#[test]
fn wheel_of_death_shows_fraction_and_danger_on_both_sides() {
    let (mut t, mut p) = begun();
    log(
        &mut t,
        &mut p,
        "+600 TOY_529e1\n:t=ENCHANTMENT\n:p=1\n:z=PLAY\n@600 TAG_SCRIPT_DATA_NUM_1=3",
    );
    let (mine, opp) = both_sides(&effects(&t), "TOY_529");
    assert_eq!(
        mine.keywords,
        Some(vec![UiText::raw("3")]),
        "展示剩余回合数"
    );
    assert_eq!(opp.keywords, Some(vec![UiText::raw("3")]), "两侧都显示");
    assert_eq!((mine.danger, opp.danger), (None, None), "剩余 3 回合不标红");
    assert_eq!((mine.stacks, opp.stacks), (None, None));

    log(&mut t, &mut p, "@600 TAG_SCRIPT_DATA_NUM_1=2");
    let (mine, opp) = both_sides(&effects(&t), "TOY_529");
    assert_eq!(
        mine.keywords,
        Some(vec![UiText::raw("2")]),
        "跟着游戏给的值变"
    );
    assert_eq!(opp.keywords, Some(vec![UiText::raw("2")]));
    assert_eq!(
        (mine.danger, opp.danger),
        (Some(true), Some(true)),
        "剩余 ≤ 2 回合标红警示"
    );

    log(&mut t, &mut p, "@600 ZONE=GRAVEYARD");
    assert!(t.effects_vm().is_none(), "附魔离场，行消失");
}

/// 死亡轮盘：对手控制的附魔同样两侧都出；进场时没有 `TAG_SCRIPT_DATA_NUM_1` 读 0/5（与「附魔在场但没标签读 0」
/// 一致），标签到了再显示它的值。
#[test]
fn wheel_of_death_without_the_tag_reads_zero_whoever_controls_it() {
    let (mut t, mut p) = begun();
    log(
        &mut t,
        &mut p,
        "+610 TOY_529e1\n:t=ENCHANTMENT\n:p=2\n:z=PLAY",
    );
    let (mine, opp) = both_sides(&effects(&t), "TOY_529");
    assert_eq!(mine.keywords, Some(vec![UiText::raw("0")]), "没有标签读 0");
    assert_eq!(opp.keywords, Some(vec![UiText::raw("0")]));
    assert_eq!((mine.danger, opp.danger), (None, None));

    log(&mut t, &mut p, "@610 TAG_SCRIPT_DATA_NUM_1=5");
    let (mine, opp) = both_sides(&effects(&t), "TOY_529");
    assert_eq!(mine.keywords, Some(vec![UiText::raw("5")]));
    assert_eq!(opp.keywords, Some(vec![UiText::raw("5")]));
    assert_eq!((mine.danger, opp.danger), (None, None));
}

/// 阿纳克洛斯：一张 `RLK_919e` 在场时两侧都写「n/2」；同侧第二张进场只剩份数 ×2、不写进度（恰好一张在场才给，
/// 与 HDT 在场数 ≥ 2 不更新同效）；一张离场后恢复；都离场行消失。
#[test]
fn anachronos_shows_n_of_two_only_while_exactly_one_enchantment_is_live() {
    let (mut t, mut p) = begun();
    log(
        &mut t,
        &mut p,
        "+700 RLK_919e\n:t=ENCHANTMENT\n:p=1\n:z=PLAY\n@700 TAG_SCRIPT_DATA_NUM_2=1",
    );
    let (mine, opp) = both_sides(&effects(&t), "RLK_919");
    assert_eq!(mine.keywords, progress("1", "2"));
    assert_eq!(opp.keywords, progress("1", "2"), "两侧都显示");
    assert_eq!(
        (mine.danger, opp.danger),
        (Some(true), Some(true)),
        "剩余 1 回合标红警示"
    );
    assert_eq!((mine.stacks, opp.stacks), (None, None));

    log(&mut t, &mut p, "@700 TAG_SCRIPT_DATA_NUM_2=2");
    let (mine, _) = both_sides(&effects(&t), "RLK_919");
    assert_eq!(mine.keywords, progress("2", "2"));

    log(
        &mut t,
        &mut p,
        "+701 RLK_919e\n:t=ENCHANTMENT\n:p=1\n:z=PLAY\n@701 TAG_SCRIPT_DATA_NUM_2=1",
    );
    let (mine, opp) = both_sides(&effects(&t), "RLK_919");
    assert_eq!(
        (mine.stacks, opp.stacks),
        (Some(2), Some(2)),
        "两张合成一行"
    );
    assert_eq!(mine.keywords, None, "同侧两张在场：不写进度");
    assert_eq!(opp.keywords, None);

    log(&mut t, &mut p, "@701 ZONE=GRAVEYARD");
    let (mine, opp) = both_sides(&effects(&t), "RLK_919");
    assert_eq!((mine.stacks, opp.stacks), (None, None));
    assert_eq!(mine.keywords, progress("2", "2"), "只剩一张，进度恢复");
    assert_eq!(opp.keywords, progress("2", "2"));

    log(&mut t, &mut p, "@700 ZONE=GRAVEYARD");
    assert!(t.effects_vm().is_none(), "附魔都离场，行消失");
}

/// 作废观测：畸形的 `TAG_SCRIPT_DATA_NUM_1`（`5x`）与字面 `-1` 的 `TAG_SCRIPT_DATA_NUM_2` 都让那一格作废，
/// 两行都不写进度（不是「0」/「0/2」，也不是旧值）；下一次正常观测恢复。
#[test]
fn progress_is_not_written_after_a_malformed_observation() {
    let (mut t, mut p) = begun();
    log(
        &mut t,
        &mut p,
        "+600 TOY_529e1\n:t=ENCHANTMENT\n:p=1\n:z=PLAY\n@600 TAG_SCRIPT_DATA_NUM_1=4\n\
         +700 RLK_919e\n:t=ENCHANTMENT\n:p=1\n:z=PLAY\n@700 TAG_SCRIPT_DATA_NUM_2=1",
    );
    let vm = effects(&t);
    assert_eq!((vm.mine.len(), vm.opp.len()), (2, 2), "{vm:?}");
    assert_eq!(
        row(&vm.mine, "TOY_529").keywords,
        Some(vec![UiText::raw("4")]),
        "前置"
    );
    assert_eq!(row(&vm.opp, "RLK_919").keywords, progress("1", "2"), "前置");

    log(
        &mut t,
        &mut p,
        "@600 TAG_SCRIPT_DATA_NUM_1=5x\n@700 TAG_SCRIPT_DATA_NUM_2=-1",
    );
    let vm = effects(&t);
    for list in [&vm.mine, &vm.opp] {
        assert_eq!(list.len(), 2, "附魔还在场，行照出");
        assert_eq!(
            row(list, "TOY_529").keywords,
            None,
            "死亡轮盘的观测作废：不写数字"
        );
        assert_eq!(
            row(list, "RLK_919").keywords,
            None,
            "阿纳克洛斯的观测作废：不写进度"
        );
    }
    assert!(t.cs.script_data_invalid.contains(&(600, 1)));
    assert!(t.cs.script_data_invalid.contains(&(700, 2)));

    log(
        &mut t,
        &mut p,
        "@600 TAG_SCRIPT_DATA_NUM_1=3\n@700 TAG_SCRIPT_DATA_NUM_2=2",
    );
    let vm = effects(&t);
    assert_eq!(
        row(&vm.mine, "TOY_529").keywords,
        Some(vec![UiText::raw("3")]),
        "下一次正常观测恢复"
    );
    assert_eq!(row(&vm.mine, "RLK_919").keywords, progress("2", "2"));
    assert!(t.cs.script_data_invalid.is_empty());
}
