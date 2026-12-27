//! 两个按回合清零的窗口量：亚基巨怪 BE_721（本回合连击牌数，Firestone aqirGoliath）与
//! 狡诈的郊狼 `TIME_047`（本回合敌方英雄受到伤害的次数，Firestone `heroDamageInstancesThisTurn`）。
//!
//! 区移动与 `Meta=DAMAGE` 都经解析器产生：同回合累加、回合切换清零；卡组 / 手牌 / 已打出里没有该卡时不出徽章
//!（Firestone `cards` 门控），结算画面不残留「本回合」。值 `None` 只表示不知道：这一侧
//! 本回合打出过是不是连击说不准的牌、或重连 / 中途接入所在的回合没看全时整格不出；看全了没打出 / 没受击写 0。

use hm_contract::counters::{CounterSide, SpecialCounterId};
use hm_contract::presentation::UiText;
use hm_core::cards_db::CardData;
use hm_core::counters::badges::{counter_badges, BadgeInput, BadgeSettings, CounterBadgeVM};
use hm_core::events::PowerEvent;
use hm_core::log::power::PowerLogParser;
use hm_core::rules::RuleSet;
use hm_core::test_support::scenario;
use hm_core::test_support::MapCardsDb;
use hm_core::tracker::Tracker;
use std::path::PathBuf;

/// 亚基巨怪 / 狡诈的郊狼（HSJSON 256589 的 dbfId）。
const AQIR: (&str, i64) = ("BE_721", 130_115);
const COYOTE: (&str, i64) = ("TIME_047", 120_859);

fn card(id: &str, dbf_id: i64, card_type: &str, mechanics: &[&str]) -> CardData {
    CardData {
        mechanics: (!mechanics.is_empty())
            .then(|| mechanics.iter().map(|m| (*m).to_owned()).collect()),
        ..scenario::card(id, dbf_id, card_type)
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

/// 开局到第 3 回合（我方 = 1 行动）：我方手里两张连击牌（随从 10、法术 11）、一张非连击法术（12）与一张卡库里
/// 没有的牌（13），对手手里一张连击随从（20）；双方英雄 64 / 66 在场（英雄要带 CARDTYPE 才算「英雄受伤」，定义块
/// 接在开局之后）。`unknown_facts` 里的牌补充事实未知。
fn started() -> (Tracker, PowerLogParser) {
    started_with(&[])
}

fn started_with(unknown_facts: &[&str]) -> (Tracker, PowerLogParser) {
    let mut db = MapCardsDb::from_cards([
        card(AQIR.0, AQIR.1, "MINION", &["BATTLECRY"]),
        card(COYOTE.0, COYOTE.1, "MINION", &["STEALTH"]),
        card("EX1_131", 1001, "MINION", &["COMBO"]),
        card("CS2_073", 1002, "SPELL", &["COMBO"]),
        card("CS2_029", 1003, "SPELL", &[]),
        card("HERO_03", 1004, "HERO", &[]),
        card("HERO_01", 1005, "HERO", &[]),
    ]);
    db.unknown_facts = unknown_facts.iter().map(|id| (*id).to_owned()).collect();
    let mut t = Tracker::new(Box::new(db)).with_rules(Box::new(rules()));
    let mut p = scenario::game(
        &mut t,
        "10:EX1_131:1:HAND 11:CS2_073:1:HAND 12:CS2_029:1:HAND 13:ZZZ_NOT_IN_DB:1:HAND 20:EX1_131:2:HAND",
    );
    scenario::power(
        &mut p,
        &mut t,
        "+64 HERO_03\n:t=H\n:p=1\n:z=PLAY\n@2 HERO_ENTITY=64\n+66 HERO_01\n:t=H\n:p=2\n:z=PLAY\n@3 HERO_ENTITY=66",
        usize::MAX,
    );
    (t, p)
}

fn run(t: &mut Tracker, p: &mut PowerLogParser, text: &str) {
    scenario::power(p, t, text, usize::MAX);
}

/// 场景行版重连快照头（客户端内重连：同一局重打 `CREATE_GAME`，GameEntity 带当前回合、STEP 已是 `MAIN_ACTION`，
/// 行动方写在玩家实体的 `CURRENT_PLAYER` 上；写法同 `r12_history_gap_badges.rs` 的 `reconnect_in_client`）。
fn reconnect_head(turn: i64, current_player: i64) -> String {
    let cp = |pid: i64| i64::from(pid == current_player);
    format!(
        "CREATE_GAME\nGameEntity EntityID=1\n:TURN={turn}\n:STEP=MAIN_ACTION\n\
         Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]\n:t=PLAYER\n:CURRENT_PLAYER={}\n\
         Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]\n:t=PLAYER\n:CURRENT_PLAYER={}\n",
        cp(1),
        cp(2)
    )
}

/// 客户端内重连：一个新解析器重放 `CREATE_GAME` + 全量实体快照 `entities`（场景行），解析器按头部
/// `STEP=MAIN_ACTION` 发出 `GameStart { reconnect }`，回合号 / 行动方取自快照头；返回看过快照的解析器，
/// 之后的日志行接着它喂。
fn reconnect_in_client(
    t: &mut Tracker,
    turn: i64,
    current_player: i64,
    entities: &str,
) -> PowerLogParser {
    let mut p = PowerLogParser::new();
    let events = scenario::lines(
        &mut p,
        &format!(
            "{}{entities}@1 STEP=MAIN_ACTION",
            reconnect_head(turn, current_player)
        ),
    );
    assert!(
        matches!(
            events.first(),
            Some(PowerEvent::GameStart {
                reconnect: Some(true),
                ..
            })
        ),
        "头部 STEP=MAIN_ACTION：解析器按重连发出：{events:?}"
    );
    t.feed_power_events(&events, false, true);
    p
}

/// 手里的 `eid` 打出：随从留在场上，法术进墓地。
fn play(eid: i64, spell: bool) -> String {
    let after = if spell {
        format!("\n@{eid} z=GRAVEYARD")
    } else {
        String::new()
    };
    format!(">PLAY {eid} 0\n@{eid} z=PLAY{after}\n.")
}

/// 一包 `Meta=DAMAGE`：`amount` 点打到 `targets` 里的每个实体。
fn damage(amount: i64, targets: &[i64]) -> String {
    let mut text = format!(
        "META_DATA - Meta=DAMAGE Data={amount} InfoCount={}",
        targets.len()
    );
    for (i, id) in targets.iter().enumerate() {
        text += &format!("\nInfo[{i}] = {id}");
    }
    text
}

/// 交给对手：第 4 回合。
const OPP_TURN: &str = "@1 TURN=4\n@2 CURRENT_PLAYER=0\n@3 CURRENT_PLAYER=1";

/// 我方这一侧的徽章（天梯、计数器模块开、全 auto）。
fn my_badge(t: &Tracker, id: SpecialCounterId, in_game: bool) -> Option<CounterBadgeVM> {
    let counters = t.counters_vm().expect("对局中");
    let settings = BadgeSettings {
        show_counters: true,
        ..BadgeSettings::default()
    };
    let extra = t.extra_counters();
    let input = BadgeInput {
        counters: Some(&counters),
        settings: &settings,
        in_game,
        game_type: Some("GT_RANKED"),
        my_class: None,
        opp_class: None,
        my_deck_left: None,
        opp_deck_left: 30,
        my_spell_results_lost: false,
        opp_spell_results_lost: false,
        history_gap: None,
        turn: 3,
        unknown: &[],
        unreachable: &[],
        my_starship_pool: t.has_starship_pool(true),
        opp_starship_pool: t.has_starship_pool(false),
        extra: Some(&extra),
    };
    counter_badges(&input)
        .into_iter()
        .find(|b| b.id == id && b.side == CounterSide::Mine)
}

/// 亚基巨怪：同一回合打出两张连击牌（非连击的不算）→ 2，徽章写 2；交给对手后清零（徽章写 0，牌库里仍有亚基巨怪），
/// 对手回合里对手打出的连击牌记在对手那一侧。
#[test]
fn aqir_goliath_counts_combo_cards_played_this_turn_and_resets_next_turn() {
    let (mut t, mut p) = started();
    t.deck.add(AQIR.1, 1);
    run(
        &mut t,
        &mut p,
        &format!(
            "{}\n{}\n{}",
            play(10, false),
            play(11, true),
            play(12, true)
        ),
    );
    assert_eq!(
        t.cs.cards_played_this_turn.mine, 3,
        "用例前提：三张都算打出"
    );
    let vm = t.counters_vm().expect("对局中");
    assert_eq!(vm.my_combo_this_turn, Some(2));
    assert_eq!(
        vm.opp_combo_this_turn,
        Some(0),
        "对手这一回合没打出：确定的 0"
    );
    assert_eq!(vm.my_combo_this_turn_synergy, Some(true));
    let b = my_badge(&t, SpecialCounterId::ComboThisTurn, true).expect("卡组有亚基巨怪：出徽章");
    assert_eq!(b.text, UiText::raw("2"));

    run(&mut t, &mut p, OPP_TURN);
    let vm = t.counters_vm().expect("对局中");
    assert_eq!(vm.my_combo_this_turn, Some(0), "回合切换清零");
    let b = my_badge(&t, SpecialCounterId::ComboThisTurn, true).expect("卡组仍有亚基巨怪");
    assert_eq!(b.text, UiText::raw("0"));

    run(&mut t, &mut p, &play(20, false));
    let vm = t.counters_vm().expect("对局中");
    assert_eq!(
        (vm.my_combo_this_turn, vm.opp_combo_this_turn),
        (Some(0), Some(1)),
        "对手打出的记在对手侧"
    );
}

/// 本回合打出过「是不是连击说不准」的牌（卡库查不到，或补充事实未知且卡面没写连击）：这一侧整格不出，连 Always
/// 也不出；另一侧不受影响；下一回合从头看全了又出（与整局连击计数的未知状态一致）。
#[test]
fn combo_window_is_unknown_after_a_card_whose_combo_status_is_uncertain() {
    // 卡库里没有的牌
    let (mut t, mut p) = started();
    t.deck.add(AQIR.1, 1);
    run(
        &mut t,
        &mut p,
        &format!("{}\n{}", play(10, false), play(13, true)),
    );
    let vm = t.counters_vm().expect("对局中");
    assert_eq!(
        vm.my_combo_this_turn, None,
        "打出过卡库查不到的牌：我方不出数"
    );
    assert_eq!(vm.opp_combo_this_turn, Some(0), "对手侧不受影响");
    assert!(
        my_badge(&t, SpecialCounterId::ComboThisTurn, true).is_none(),
        "不知道就整格不出"
    );
    assert_eq!(
        vm.my_enemy_hero_hits_this_turn,
        Some(0),
        "另一枚窗口量不受连击的未知影响"
    );
    run(&mut t, &mut p, OPP_TURN);
    let vm = t.counters_vm().expect("对局中");
    assert_eq!(vm.my_combo_this_turn, Some(0), "下一回合重新看全");
    assert_eq!(vm.opp_combo_this_turn, Some(0));

    // 卡库里有、但补充事实未知且卡面没写连击的牌（它可能另带连击）
    let (mut t, mut p) = started_with(&["CS2_029"]);
    t.deck.add(AQIR.1, 1);
    run(
        &mut t,
        &mut p,
        &format!("{}\n{}", play(11, true), play(12, true)),
    );
    let vm = t.counters_vm().expect("对局中");
    assert_eq!(vm.my_combo_this_turn, None, "补充事实未知：不出数");
    assert!(my_badge(&t, SpecialCounterId::ComboThisTurn, true).is_none());

    // 补充事实未知但卡面写了连击：照数
    let (mut t, mut p) = started_with(&["EX1_131"]);
    t.deck.add(AQIR.1, 1);
    run(&mut t, &mut p, &play(10, false));
    assert_eq!(
        t.counters_vm().expect("对局中").my_combo_this_turn,
        Some(1),
        "卡面有连击：事实未知也不影响"
    );
}

/// 重连 / 中途接入所在的回合有一段没看到：两个窗口量两侧都不出，连 Always 也不出；下一个回合边界之后恢复
/// 与非公平游戏使用相同的完整观测边界。客户端内重连由新解析器重放 CREATE_GAME（GameEntity 已在
/// `MAIN_ACTION`）+ 全量实体快照产生：解析器标出 `GameStart { reconnect }`，回合号 / 行动方来自快照头里
/// GameEntity 的 `TURN` 与玩家的 `CURRENT_PLAYER`。
#[test]
fn windows_are_unknown_for_the_turn_a_reconnect_lands_in() {
    let (mut t, mut p) = started();
    t.deck.add(AQIR.1, 1);
    t.deck.add(COYOTE.1, 1);
    run(
        &mut t,
        &mut p,
        &format!("{}\n{}", play(10, false), damage(2, &[66])),
    );
    let vm = t.counters_vm().expect("对局中");
    assert_eq!(
        (vm.my_combo_this_turn, vm.my_enemy_hero_hits_this_turn),
        (Some(1), Some(1)),
        "用例前提：重连前有数"
    );
    // 快照：双方英雄、已打出的 10 在场，其余手牌原样（对手的仍隐藏）
    let mut p = reconnect_in_client(
        &mut t,
        3,
        1,
        "+64 HERO_03\n:t=H\n:p=1\n:z=PLAY\n+66 HERO_01\n:t=H\n:p=2\n:z=PLAY\n@2 HERO_ENTITY=64\n@3 HERO_ENTITY=66\n\
         +10 EX1_131\n:t=M\n:p=1\n:z=PLAY\n+11 CS2_073\n:t=S\n:p=1\n:z=HAND\n+12 CS2_029\n:t=S\n:p=1\n:z=HAND\n\
         +13 ZZZ_NOT_IN_DB\n:p=1\n:z=HAND\n+20\n:p=2\n:z=HAND\n",
    );
    let vm = t.counters_vm().expect("对局中");
    assert_eq!(vm.my_combo_this_turn, None, "重连所在的回合没看全");
    assert_eq!(vm.opp_combo_this_turn, None);
    assert_eq!(vm.my_enemy_hero_hits_this_turn, None);
    assert_eq!(vm.opp_enemy_hero_hits_this_turn, None);
    assert!(my_badge(&t, SpecialCounterId::ComboThisTurn, true).is_none());
    assert!(my_badge(&t, SpecialCounterId::EnemyHeroHitsThisTurn, true).is_none());

    run(&mut t, &mut p, OPP_TURN);
    let vm = t.counters_vm().expect("对局中");
    assert_eq!(
        (vm.my_combo_this_turn, vm.opp_combo_this_turn),
        (Some(0), Some(0)),
        "下一个回合从头看到：确定的 0"
    );
    assert_eq!(
        (
            vm.my_enemy_hero_hits_this_turn,
            vm.opp_enemy_hero_hits_this_turn
        ),
        (Some(0), Some(0))
    );
    let b = my_badge(&t, SpecialCounterId::ComboThisTurn, true).expect("卡组有亚基巨怪");
    assert_eq!(b.text, UiText::raw("0"));
}

/// 狡诈的郊狼：敌方英雄本回合受伤 3 次（其中一包同时打到双方英雄，各算各的；0 伤害的一包不算）→ 3；
/// 对手侧是我方英雄的受击次数；交给对手后清零。
#[test]
fn devious_coyote_counts_enemy_hero_hits_this_turn_and_resets_next_turn() {
    let (mut t, mut p) = started();
    t.deck.add(COYOTE.1, 1);
    run(
        &mut t,
        &mut p,
        &format!(
            "{}\n{}\n{}\n{}",
            damage(2, &[66]),
            damage(1, &[66, 64]),
            damage(0, &[66]),
            damage(3, &[66])
        ),
    );
    let vm = t.counters_vm().expect("对局中");
    assert_eq!(vm.my_enemy_hero_hits_this_turn, Some(3));
    assert_eq!(
        vm.opp_enemy_hero_hits_this_turn,
        Some(1),
        "对手那一侧数的是我方英雄受击"
    );
    assert_eq!(vm.my_enemy_hero_hits_this_turn_synergy, Some(true));
    let b = my_badge(&t, SpecialCounterId::EnemyHeroHitsThisTurn, true)
        .expect("卡组有狡诈的郊狼：出徽章");
    assert_eq!(b.text, UiText::raw("3"));

    run(&mut t, &mut p, OPP_TURN);
    let vm = t.counters_vm().expect("对局中");
    assert_eq!(vm.my_enemy_hero_hits_this_turn, Some(0), "回合切换清零");
    assert_eq!(vm.opp_enemy_hero_hits_this_turn, Some(0));
    let b =
        my_badge(&t, SpecialCounterId::EnemyHeroHitsThisTurn, true).expect("卡组仍有狡诈的郊狼");
    assert_eq!(b.text, UiText::raw("0"));
}

/// 卡组 / 手牌 / 已打出里没有这两张牌：数照记，徽章不出（Firestone `cards` 门控）；结算画面也不出。
#[test]
fn windows_stay_hidden_without_the_card_or_after_the_game() {
    let (mut t, mut p) = started();
    run(
        &mut t,
        &mut p,
        &format!("{}\n{}", play(10, false), damage(2, &[66])),
    );
    let vm = t.counters_vm().expect("对局中");
    assert_eq!(vm.my_combo_this_turn, Some(1));
    assert_eq!(vm.my_enemy_hero_hits_this_turn, Some(1));
    assert_eq!(vm.my_combo_this_turn_synergy, None);
    assert_eq!(vm.my_enemy_hero_hits_this_turn_synergy, None);
    assert!(my_badge(&t, SpecialCounterId::ComboThisTurn, true).is_none());
    assert!(my_badge(&t, SpecialCounterId::EnemyHeroHitsThisTurn, true).is_none());

    t.deck.add(AQIR.1, 1);
    t.deck.add(COYOTE.1, 1);
    assert!(my_badge(&t, SpecialCounterId::ComboThisTurn, true).is_some());
    assert!(
        my_badge(&t, SpecialCounterId::ComboThisTurn, false).is_none(),
        "非对局中不显示本回合窗口"
    );
    assert!(my_badge(&t, SpecialCounterId::EnemyHeroHitsThisTurn, false).is_none());
}
