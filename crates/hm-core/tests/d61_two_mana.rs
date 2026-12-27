//! `card-support-questions.md` Q17：`twoMana`——本局以恰好 2 费打出的牌数（HDT `CardsPlayedFor2ManaCounter`，
//! 青玉守卫 `JAIL_474` / 玉莲帮捣蛋鬼 `JAIL_470`）。
//!
//! 计数读解析器给区移动附带的 `ZoneBlockCtx::play_payment`：打出者自己 PLAY 块里第一条区移动带的实付
//! （`NUM_RESOURCES_SPENT_THIS_GAME` 在该块里的增量，与牌面费用无关）恰为 2 就按打出方记一张；任何牌型都算，
//! 被反制的也算（法力已付；`CANT_PLAY` 撤回只匹配付费的玩家实体），英雄技能块里没有它自己的
//! 区移动所以天然不算；同一实体同一块里的后续移动不重复计。自动显示按既定产品口径：我方本侧牌表 / 手牌 /
//! 已打出有相关卡才显示（0 也显示），对手侧亮出过相关卡或值已超过 2 才显示。历史有缺口（重连 / 中途接入）后
//! 按整局累计类不出，连 Always 也不出。
//!
//! 全部事件由 [`PowerLogParser`] 从场景行产生（`test_support::scenario`），真实日志形状：付费的 `TAG_CHANGE`
//! 在该牌的区移动之前，都在这张牌自己的 PLAY 块里。

use hm_contract::counters::{CounterSide, SpecialCounterId};
use hm_contract::presentation::UiText;
use hm_core::cards_db::CardData;
use hm_core::counters::badges::{counter_badges, BadgeInput, BadgeSettings, HistoryGap};
use hm_core::counters::{default_counter_modes, CounterSideModes, CounterVis};
use hm_core::deckstring::{encode_deckstring, DeckDefinition};
use hm_core::events::PowerEvent;
use hm_core::log::power::PowerLogParser;
use hm_core::rules::RuleSet;
use hm_core::test_support::scenario::{self, dealt};
use hm_core::test_support::MapCardsDb;
use hm_core::tracker::Tracker;
use std::path::PathBuf;

const MINE: CounterSide = CounterSide::Mine;
const OPP: CounterSide = CounterSide::Opp;

/// 青玉守卫 / 玉莲帮捣蛋鬼 / 与任何计数器表都无关的填充牌。
const JADE_GUARDIANS: (&str, i64) = ("JAIL_474", 130_021);
const LOTUS_TROUBLEMAKER: (&str, i64) = ("JAIL_470", 129_983);
const FILLER: (&str, i64) = ("FILLER_1", 1003);

fn card(id: &str, dbf_id: i64, card_type: &str, cost: i64) -> CardData {
    CardData {
        name: format!("卡{id}"),
        cost,
        ..hm_core::test_support::scenario::card(id, dbf_id, card_type)
    }
}

/// 用例卡库：2 费法术 / 随从 / 武器 / 奥秘、3 费随从、0 费的幸运币、英雄技能、两张相关卡与填充牌。
fn cards() -> Vec<CardData> {
    vec![
        card("S_2", 101, "SPELL", 2),
        card("M_2", 102, "MINION", 2),
        card("W_2", 103, "WEAPON", 2),
        card("M_3", 104, "MINION", 3),
        card("COIN", 105, "SPELL", 0),
        card("HP_1", 106, "HERO_POWER", 2),
        CardData {
            mechanics: Some(vec!["SECRET".into()]),
            ..card("SEC_2", 107, "SPELL", 2)
        },
        card(JADE_GUARDIANS.0, JADE_GUARDIANS.1, "SPELL", 5),
        card(LOTUS_TROUBLEMAKER.0, LOTUS_TROUBLEMAKER.1, "MINION", 3),
        card(FILLER.0, FILLER.1, "MINION", 3),
    ]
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

fn tracker() -> Tracker {
    let db = MapCardsDb {
        alias_lookup: true,
        ..MapCardsDb::from_cards(cards())
    };
    Tracker::new(Box::new(db))
        .with_now(Box::new(|| 1_789_819_200_000))
        .with_rules(Box::new(repo_rules()))
}

fn feed(t: &mut Tracker, evs: &[PowerEvent]) {
    t.feed_power_events(evs, false, true);
}

/// 定义块最后一行是续行时补一条 STEP，让解析器封口。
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

/// 场景行经解析器喂给 tracker（一批）。
fn log(t: &mut Tracker, p: &mut PowerLogParser, text: &str) {
    feed(t, &scenario::lines(p, &close_def(text)));
}

/// 开一局到第 3 回合（我方回合），本地 = 1（玩家实体 2）、对手 = 2（玩家实体 3）；`deal` 的实体
/// （`eid:card:controller:zone`，card 可空）在开局发牌期建好。本地玩家由解析器从名字行认出（只印一个战网名）。
fn begun(t: &mut Tracker, deal: &str) -> PowerLogParser {
    let mut p = PowerLogParser::new();
    feed(t, &scenario::ranked_header(&mut p));
    log(
        t,
        &mut p,
        &(dealt(deal) + "@1 STEP=MAIN_READY\n@1 TURN=3\n@2 CURRENT_PLAYER=1"),
    );
    assert_eq!(t.cs.my_player_id, 1, "用例前提：解析器从名字行认出本地玩家");
    p
}

/// 交给对手：第 4 回合。
const OPP_TURN: &str = "@1 TURN=4\n@2 CURRENT_PLAYER=0\n@3 CURRENT_PLAYER=1";

/// 玩家 `pid`（玩家实体 `pid + 1`）在手里的 `eid` 自己的 PLAY 块里付费：本局累计从 `from` 涨到 `to`，然后牌入场。
fn play_paying(pid: i64, eid: i64, from: i64, to: i64) -> String {
    format!(
        "@{p} NUM_RESOURCES_SPENT_THIS_GAME={from}\n>PLAY {eid} 0\n@{p} NUM_RESOURCES_SPENT_THIS_GAME={to}\n@{eid} z=PLAY\n.",
        p = pid + 1
    )
}

/// 同上，法术：入场后在同一块里进墓地。
fn cast_paying(pid: i64, eid: i64, from: i64, to: i64) -> String {
    format!(
        "@{p} NUM_RESOURCES_SPENT_THIS_GAME={from}\n>PLAY {eid} 0\n@{p} NUM_RESOURCES_SPENT_THIS_GAME={to}\n@{eid} z=PLAY\n@{eid} z=GRAVEYARD\n.",
        p = pid + 1
    )
}

#[test]
fn jade_guardians_freezes_each_generated_minions_cost_at_birth() {
    for (prior, payment) in [(0, 5), (1, 2), (9, 2)] {
        let mut t = tracker();
        let deal = (0..prior)
            .map(|i| format!("{}:M_2:2:HAND ", 10 + i))
            .collect::<String>()
            + "40:JAIL_474:2:HAND 41:M_2:2:HAND 42:M_2:1:HAND";
        let mut p = begun(&mut t, &deal);
        log(&mut t, &mut p, &play_paying(1, 42, 0, 2));
        log(&mut t, &mut p, OPP_TURN);
        for i in 0..prior {
            log(&mut t, &mut p, &play_paying(2, 10 + i, 2 * i, 2 * i + 2));
        }
        let spent = 2 * prior + payment;
        log(
            &mut t,
            &mut p,
            &format!(
                ">PLAY 40 0\n@3 NUM_RESOURCES_SPENT_THIS_GAME={spent}\n@40 z=PLAY\n>POWER 40 0"
            ),
        );
        log(
            &mut t,
            &mut p,
            "+61\n:p=2\n:z=HAND\n:CREATOR=40\n+62\n:p=2\n:z=HAND\n:DISPLAYED_CREATOR=40\n.\n.",
        );
        log(&mut t, &mut p, &play_paying(2, 41, spent, spent + 2));
        let discount = (prior + i64::from(payment == 2)).min(8);
        for id in [61, 62] {
            let rec = t
                .opp_vm()
                .hand
                .into_iter()
                .find(|r| r.entity_id == id)
                .unwrap();
            assert_eq!(
                (rec.generation_cost, rec.cost, rec.cost_delta),
                (
                    Some(8 - discount),
                    Some(8 - discount),
                    (discount > 0).then_some(-discount)
                ),
                "prior={prior} payment={payment} entity={id} {:?} {:?}",
                t.history_gap(),
                t.cs.opp_hand[&id]
            );
        }
        log(&mut t, &mut p, "@61 COST=1\n@62 DISPLAYED_CREATOR=41");
        let hand = t.opp_vm().hand;
        assert_eq!(
            hand.iter().find(|r| r.entity_id == 61).unwrap().cost,
            Some(1)
        );
        assert_eq!(
            hand.iter()
                .find(|r| r.entity_id == 62)
                .unwrap()
                .generation_cost,
            None
        );
    }
}

/// 把若干 `(dbfId, 张数)` 组成卡组码手动导入。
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

/// 两侧 `twoMana` 徽章的数值文案（该计数器两侧的模式 = `vis`，其余全 auto；没有徽章为 `None`）。缺口、回合号与
/// 「不知道」都从 tracker 取，与宿主的帧装配同口径。
fn badge(t: &Tracker, vis: CounterVis) -> (Option<UiText>, Option<UiText>) {
    let counters = t.counters_vm();
    let game = t.game_vm();
    let mut counter_modes = default_counter_modes();
    counter_modes.insert(
        SpecialCounterId::TwoMana,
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
    let badges = counter_badges(&BadgeInput {
        counters: counters.as_ref(),
        settings: &settings,
        in_game: game.in_game,
        game_type: Some("GT_RANKED"),
        my_class: Some("ROGUE"),
        opp_class: Some("ROGUE"),
        my_deck_left: Some(20),
        opp_deck_left: 20,
        my_spell_results_lost: t.spell_results_lost(true),
        opp_spell_results_lost: t.spell_results_lost(false),
        history_gap: t.history_gap(),
        turn: game.turn,
        unknown: &unknown,
        unreachable: &[],
        my_starship_pool: t.has_starship_pool(true),
        opp_starship_pool: t.has_starship_pool(false),
        extra: None,
    });
    let text = |side: CounterSide| {
        badges
            .iter()
            .find(|b| b.id == SpecialCounterId::TwoMana && b.side == side)
            .map(|b| b.text.clone())
    };
    (text(MINE), text(OPP))
}

fn raw(s: &str) -> Option<UiText> {
    Some(UiText::raw(s))
}

/// 两侧的计数值（`CountersVM` 的 `myTwoMana` / `oppTwoMana`，没有时缺省）。
fn counts(t: &Tracker) -> (Option<i64>, Option<i64>) {
    let vm = t.counters_vm().expect("对局中");
    (vm.my_two_mana, vm.opp_two_mana)
}

/// 规则表：两张相关卡与 HDT `RelatedCards` 同集，顺序照 HDT（青玉守卫在前）。
#[test]
fn two_mana_counter_cards_table_lists_the_hdt_related_cards() {
    let rules = repo_rules();
    let ids: Vec<String> = rules
        .special_counters()
        .two_mana_counter_cards()
        .iter()
        .cloned()
        .collect();
    assert_eq!(ids, [JADE_GUARDIANS.0, LOTUS_TROUBLEMAKER.0]);
}

/// 恰好付 2 费的打出各记一张：法术（入场再进墓地只算一次）、随从、武器、奥秘（从手牌进奥秘区）各一 → 4；
/// 付 3 费的随从与没付费的幸运币都不算。
#[test]
fn exactly_two_mana_plays_count_once_per_card_for_any_type() {
    let mut t = tracker();
    let mut p = begun(
        &mut t,
        "40:S_2:1:HAND 41:M_2:1:HAND 42:W_2:1:HAND 43:M_3:1:HAND 44:COIN:1:HAND 48:SEC_2:1:HAND",
    );
    assert_eq!(counts(&t), (None, None), "没打出过：缺省");
    log(&mut t, &mut p, &cast_paying(1, 40, 0, 2));
    assert_eq!(counts(&t), (Some(1), None), "法术入场与进墓地只算一次");
    log(&mut t, &mut p, &play_paying(1, 41, 2, 4));
    log(&mut t, &mut p, &play_paying(1, 42, 4, 6));
    assert_eq!(counts(&t), (Some(3), None), "随从、武器各一");
    log(&mut t, &mut p, &play_paying(1, 43, 6, 9));
    assert_eq!(counts(&t), (Some(3), None), "付 3 费不算");
    // 幸运币：0 费，块里没有资源增量
    log(
        &mut t,
        &mut p,
        ">PLAY 44 0\n@44 z=PLAY\n@2 TEMP_RESOURCES=1\n@44 z=GRAVEYARD\n.",
    );
    assert_eq!(counts(&t), (Some(3), None), "没付费不算");
    // 奥秘：从手牌进奥秘区
    log(
        &mut t,
        &mut p,
        "@2 NUM_RESOURCES_SPENT_THIS_GAME=9\n>PLAY 48 0\n@2 NUM_RESOURCES_SPENT_THIS_GAME=11\n@48 z=SECRET\n.",
    );
    assert_eq!(counts(&t), (Some(4), None), "奥秘入场也是 2 费打出");
}

/// 按付费增量算、不按牌面费用：牌面 3 费减到实付 2 算一张；牌面 2 费被加到实付 3 不算；幸运币给的临时水晶照样
/// 是付出的法力（游戏的 `NUM_RESOURCES_SPENT_THIS_GAME` 一样涨），用它付的 2 费算。
#[test]
fn payment_is_the_resource_delta_not_the_printed_cost() {
    let mut t = tracker();
    let mut p = begun(&mut t, "44:COIN:1:HAND");
    // 牌面 3 费、实付 2（减费）
    log(
        &mut t,
        &mut p,
        &format!(
            "+45 M_3\n:t=M\n:p=1\n:COST=3\n:z=HAND\n{}",
            play_paying(1, 45, 0, 2)
        ),
    );
    assert_eq!(counts(&t), (Some(1), None), "实付 2 就算，哪怕牌面 3 费");
    // 牌面 2 费、实付 3（被加费）
    log(
        &mut t,
        &mut p,
        &format!(
            "+46 M_2\n:t=M\n:p=1\n:COST=2\n:z=HAND\n{}",
            play_paying(1, 46, 2, 5)
        ),
    );
    assert_eq!(counts(&t), (Some(1), None), "实付 3 不算，哪怕牌面 2 费");
    // 幸运币（不付费）之后用临时水晶付 2
    log(
        &mut t,
        &mut p,
        ">PLAY 44 0\n@44 z=PLAY\n@2 TEMP_RESOURCES=1\n@44 z=GRAVEYARD\n.",
    );
    log(
        &mut t,
        &mut p,
        &format!("+47 S_2\n:t=S\n:p=1\n:z=HAND\n{}", cast_paying(1, 47, 5, 7)),
    );
    assert_eq!(
        counts(&t),
        (Some(2), None),
        "幸运币本身不算，用它付的 2 费算"
    );
}

/// 被奥秘反制的 2 费法术照算：法力已经付了（HDT 实际口径同此——它的撤回比的是付费的玩家实体，不是被反制的牌）。
/// 反制触发块里那张牌从场上进墓地带同一实付、块序号却是触发块的，不算第二张。
#[test]
fn countered_two_mana_play_still_counts() {
    let mut t = tracker();
    let mut p = begun(&mut t, "40:S_2:1:HAND 66::2:SECRET");
    log(
        &mut t,
        &mut p,
        "@2 NUM_RESOURCES_SPENT_THIS_GAME=3\n>PLAY 40 0\n@2 NUM_RESOURCES_SPENT_THIS_GAME=5\n@40 z=PLAY\n>TRIGGER 66 0\n@40 CANT_PLAY=1\n@40 z=GRAVEYARD\n.\n.",
    );
    assert!(
        t.cs.countered.contains(&40),
        "用例前提：tracker 看到了这次反制"
    );
    assert_eq!(counts(&t), (Some(1), None));
}

/// 英雄技能付了 2 费也不算：它的 PLAY 块里没有它自己的区移动，块里生成的衍生物不是它的打出。
#[test]
fn hero_power_payment_does_not_count() {
    let mut t = tracker();
    let mut p = begun(&mut t, "60:HP_1:1:PLAY");
    log(
        &mut t,
        &mut p,
        "@2 NUM_RESOURCES_SPENT_THIS_GAME=4\n>PLAY 60 0\n@2 NUM_RESOURCES_SPENT_THIS_GAME=6\n>POWER 60 0\n+61 M_2\n:t=M\n:p=1\n:z=PLAY\n.\n.",
    );
    assert_eq!(counts(&t), (None, None));
}

/// 对手侧同理：对手回合里手牌亮出身份并打出，按对手的付费增量记在对手一侧；我方的数不受影响。
#[test]
fn opponent_plays_are_counted_on_their_side() {
    let mut t = tracker();
    let mut p = begun(&mut t, "40:S_2:1:HAND 20::2:HAND 21::2:HAND");
    log(&mut t, &mut p, &cast_paying(1, 40, 0, 2));
    log(&mut t, &mut p, OPP_TURN);
    log(
        &mut t,
        &mut p,
        &format!("~20 M_2\n:t=M\n{}", play_paying(2, 20, 0, 2)),
    );
    assert_eq!(counts(&t), (Some(1), Some(1)));
    log(
        &mut t,
        &mut p,
        &format!("~21 M_3\n:t=M\n{}", play_paying(2, 21, 2, 5)),
    );
    assert_eq!(counts(&t), (Some(1), Some(1)), "对手付 3 费不算");
}

/// 自动显示：我方牌表里有青玉守卫才亮（0 也亮），没有时打出再多也不亮；对手侧不受我方牌表影响。
#[test]
fn my_badge_needs_a_related_card_in_my_deck() {
    let mut without = tracker();
    let mut p = begun(&mut without, "40:S_2:1:HAND 41:M_2:1:HAND 42:W_2:1:HAND");
    import_deck(&mut without, &[(FILLER.1, 30)]);
    for (eid, from) in [(40, 0), (41, 2), (42, 4)] {
        log(&mut without, &mut p, &play_paying(1, eid, from, from + 2));
    }
    assert_eq!(counts(&without), (Some(3), None));
    assert_eq!(
        badge(&without, CounterVis::Auto),
        (None, None),
        "没有相关卡：3 张也不自动显示"
    );
    assert_eq!(
        badge(&without, CounterVis::Always),
        (raw("3"), raw("0")),
        "Always 照出，对手侧没有数据写 0"
    );

    let mut with = tracker();
    let _p = begun(&mut with, "");
    import_deck(&mut with, &[(JADE_GUARDIANS.1, 1), (FILLER.1, 29)]);
    let vm = with.counters_vm().expect("对局中");
    assert_eq!(
        (vm.my_two_mana_synergy, vm.opp_two_mana_synergy),
        (Some(true), None)
    );
    assert_eq!(
        badge(&with, CounterVis::Auto),
        (raw("0"), None),
        "牌表有青玉守卫：0 也显示；对手侧不跟着亮"
    );
    assert_eq!(badge(&with, CounterVis::Never), (None, None));
}

/// 对手侧：没亮出相关卡时值 ≤ 2 不显示、> 2 显示（HDT 的「Counter > 2」）；亮出玉莲帮捣蛋鬼后 0 也显示。
#[test]
fn opponent_badge_shows_above_two_or_after_a_related_card_is_revealed() {
    let mut t = tracker();
    let mut p = begun(&mut t, "20::2:HAND 21::2:HAND 22::2:HAND 23::2:HAND");
    log(&mut t, &mut p, OPP_TURN);
    log(
        &mut t,
        &mut p,
        &format!("~20 M_2\n:t=M\n{}", play_paying(2, 20, 0, 2)),
    );
    log(
        &mut t,
        &mut p,
        &format!("~21 S_2\n:t=S\n{}", cast_paying(2, 21, 2, 4)),
    );
    assert_eq!(counts(&t), (None, Some(2)));
    assert_eq!(
        badge(&t, CounterVis::Auto),
        (None, None),
        "对手 2 张：不显示"
    );
    log(
        &mut t,
        &mut p,
        &format!("~22 W_2\n:t=W\n{}", play_paying(2, 22, 4, 6)),
    );
    assert_eq!(counts(&t), (None, Some(3)));
    assert_eq!(
        badge(&t, CounterVis::Auto),
        (None, raw("3")),
        "对手 3 张：值 > 2 自动显示"
    );

    // 另一局：对手先亮出玉莲帮捣蛋鬼（付 3 费，不计数）→ 对手侧 0 也显示
    let mut t = tracker();
    let mut p = begun(&mut t, "30::2:HAND");
    log(&mut t, &mut p, OPP_TURN);
    log(
        &mut t,
        &mut p,
        &format!(
            "~30 {}\n:t=M\n{}",
            LOTUS_TROUBLEMAKER.0,
            play_paying(2, 30, 0, 3)
        ),
    );
    let vm = t.counters_vm().expect("对局中");
    assert_eq!(
        (vm.opp_two_mana, vm.opp_two_mana_synergy),
        (None, Some(true))
    );
    assert_eq!(badge(&t, CounterVis::Auto), (None, raw("0")));
}

/// 客户端内重连：断线期间的打出看不到，缺口前的计数只是证据——两侧连 Always 也不出；tracker 报缺口。
#[test]
fn in_client_reconnect_hides_the_badge() {
    let mut t = tracker();
    let mut p = begun(&mut t, "40:S_2:1:HAND");
    import_deck(&mut t, &[(JADE_GUARDIANS.1, 1), (FILLER.1, 29)]);
    log(&mut t, &mut p, &cast_paying(1, 40, 0, 2));
    assert_eq!(
        badge(&t, CounterVis::Auto),
        (raw("1"), None),
        "前置：缺口前 1 张"
    );

    // 同一局重打 CREATE_GAME + 全量快照（STEP 已是 MAIN_ACTION），解析器按重连发出
    let mut p = PowerLogParser::new();
    let events = scenario::lines(
        &mut p,
        "CREATE_GAME\nGameEntity EntityID=1\n:TURN=3\n:STEP=MAIN_ACTION\n\
         Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]\n:t=PLAYER\n\
         Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]\n:t=PLAYER\n\
         +40 S_2\n:p=1\n:t=S\n:z=GRAVEYARD\n@1 STEP=MAIN_ACTION",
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
    feed(&mut t, &events);
    assert!(t.cs.game.in_game, "前置：同一局继续");
    assert_eq!(t.history_gap(), Some(HistoryGap { turn: Some(3) }));
    assert_eq!(t.cs.history.two_mana.mine, 1, "缺口前的记录保留为证据");
    assert!(t.cs.two_mana_payers.is_empty());
    assert!(t.cs.two_mana_payment_order.is_empty());
    log(&mut t, &mut p, "@2 CANT_PLAY=1");
    assert_eq!(t.cs.history.two_mana.mine, 1, "重连后不拿旧付款绑定撤销");
    assert_eq!(
        badge(&t, CounterVis::Auto),
        (None, None),
        "缺口后整局累计不出"
    );
    assert_eq!(
        badge(&t, CounterVis::Always),
        (None, None),
        "连 Always 也不出"
    );
}

/// 离场后重连（`reconnect.rs` 的快照恢复路径）：计数随 history 组原样还原，但只是断线前的证据——徽章仍不出。
#[test]
fn reconnect_after_leave_restores_the_count_but_hides_the_badge() {
    let mut t = tracker();
    t.on_scene(Some("GAMEPLAY".into()));
    let mut p = begun(&mut t, "40:S_2:1:HAND 41:M_2:1:HAND");
    log(&mut t, &mut p, &cast_paying(1, 40, 0, 2));
    log(&mut t, &mut p, &play_paying(1, 41, 2, 4));
    assert_eq!(counts(&t), (Some(2), None));

    // 断线 → 客户端退回主界面（存快照并清场）→ 自动重连
    t.on_scene(Some("HUB".into()));
    assert!(!t.cs.game.in_game, "前置：离场即清场");
    assert_eq!(t.cs.history.two_mana.mine, 0, "前置：清场后计数只在快照里");
    t.on_scene(Some("GAMEPLAY".into()));
    let mut p = PowerLogParser::new();
    let mut events = scenario::lines(
        &mut p,
        "CREATE_GAME\nGameEntity EntityID=1\n:TURN=3\n:STEP=MAIN_ACTION\n\
         Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]\n:t=PLAYER\n:CURRENT_PLAYER=1\n\
         Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]\n:t=PLAYER\n\
         +41 M_2\n:p=1\n:t=M\n:z=PLAY\n@1 STEP=MAIN_ACTION",
    );
    scenario::parse(
        &mut p,
        &mut events,
        "Game",
        "PlayerID=1, PlayerName=Alice#111",
    );
    scenario::parse(
        &mut p,
        &mut events,
        "Game",
        "PlayerID=2, PlayerName=UNKNOWN HUMAN PLAYER",
    );
    assert!(
        events
            .iter()
            .any(|e| matches!(e, PowerEvent::LocalPlayer { player_id: 1, .. })),
        "用例前提：解析器从名字行认出本地玩家：{events:?}"
    );
    feed(&mut t, &events);
    assert!(t.cs.game.in_game);
    assert_eq!(t.history_gap(), Some(HistoryGap { turn: Some(3) }));
    assert_eq!(t.cs.history.two_mana.mine, 2, "快照恢复路径把计数原样还原");
    assert!(t.cs.two_mana_payers.is_empty());
    assert!(t.cs.two_mana_payment_order.is_empty());
    log(&mut t, &mut p, "@2 CANT_PLAY=1");
    assert_eq!(t.cs.history.two_mana.mine, 2, "快照不恢复可撤销付款绑定");
    assert_eq!(counts(&t), (Some(2), None));
    assert_eq!(
        badge(&t, CounterVis::Always),
        (None, None),
        "还原的只是证据，徽章不出"
    );
    assert_eq!(badge(&t, CounterVis::Auto), (None, None));
}

/// Only the real payer consumes the most recent counted payment, once.
#[test]
fn payer_cancel_matches_once_and_card_cancel_does_not_match() {
    let mut t = tracker();
    let mut p = begun(&mut t, "40:S_2:1:HAND 41:M_2:1:HAND");
    log(&mut t, &mut p, &cast_paying(1, 40, 0, 2));
    log(&mut t, &mut p, &play_paying(1, 41, 2, 4));
    assert_eq!(counts(&t), (Some(2), None));
    log(&mut t, &mut p, "@40 CANT_PLAY=1\n@3 CANT_PLAY=1");
    assert_eq!(
        counts(&t),
        (Some(2), None),
        "card and other payer do not match"
    );
    log(&mut t, &mut p, "@2 CANT_PLAY=1");
    assert_eq!(counts(&t), (Some(1), None));
    log(
        &mut t,
        &mut p,
        "@2 CANT_PLAY=1\n@2 CANT_PLAY=0\n@2 CANT_PLAY=1",
    );
    assert_eq!(
        counts(&t),
        (Some(1), None),
        "the same payment cannot be revoked twice"
    );
}

/// A subsequent three-mana PLAY does not replace the last counted payer.
#[test]
fn last_counted_payer_survives_an_uncounted_play() {
    let mut t = tracker();
    let mut p = begun(&mut t, "40:M_2:1:HAND 41:M_3:1:HAND 42:M_2:1:HAND");
    log(&mut t, &mut p, &play_paying(1, 40, 0, 2));
    log(&mut t, &mut p, &play_paying(1, 41, 2, 5));
    log(&mut t, &mut p, ">PLAY 42 0\n@42 z=PLAY\n.");
    assert_eq!(
        counts(&t),
        (Some(1), None),
        "three mana and no payment add nothing"
    );
    log(&mut t, &mut p, "@2 CANT_PLAY=1");
    assert_eq!(
        counts(&t),
        (None, None),
        "last counted payment crosses PLAY boundaries"
    );
}

/// The second payment is cancelled before its delayed zone is published.
/// It must not also decrement the first payment by matching the same payer.
#[test]
fn pending_payer_cancel_does_not_decrement_the_previous_payment() {
    for before_zone in [true, false] {
        let mut t = tracker();
        let mut p = begun(&mut t, "40:M_2:1:HAND 41:M_2:1:HAND");
        log(&mut t, &mut p, &play_paying(1, 40, 0, 2));
        let movement = if before_zone {
            "@2 CANT_PLAY=1\n@41 z=PLAY"
        } else {
            "@41 z=PLAY\n@2 CANT_PLAY=1"
        };
        let text = format!("@2 NUM_RESOURCES_SPENT_THIS_GAME=2\n>PLAY 41 0\n@2 NUM_RESOURCES_SPENT_THIS_GAME=4\n{movement}\n.");
        let events = scenario::lines(&mut p, &text);
        let cancel_at = events
            .iter()
            .position(|event| {
                matches!(
                    event,
                    PowerEvent::EntityTag {
                        entity_id: 2,
                        pending_two_mana_cancelled: true,
                        ..
                    }
                )
            })
            .expect("payer cancellation carries its pending-payment attribution");
        let zone_at = events
            .iter()
            .position(|event| {
                matches!(event,
                    PowerEvent::Zone { entity_id: 41, to, .. } if to == "PLAY"
                )
            })
            .expect("delayed played-card zone");
        assert!(
            cancel_at < zone_at,
            "the original event publication order is preserved"
        );
        let PowerEvent::Zone { block_ctx, .. } = &events[zone_at] else {
            unreachable!()
        };
        assert_eq!(
            block_ctx.play_payer_entity.map(std::num::NonZeroI64::get),
            Some(2)
        );
        assert!(block_ctx.play_payer_cancelled);
        for event in &events {
            let wire = serde_json::to_value(event).expect("event JSON");
            assert!(wire.get("pendingTwoManaCancelled").is_none());
            assert!(wire.get("blockCtx").is_none());
            assert!(wire.get("playPayerEntity").is_none());
            assert!(wire.get("playPayerCancelled").is_none());
        }
        feed(&mut t, &events);
        assert_eq!(
            counts(&t),
            (Some(1), None),
            "only the first payment remains"
        );
        log(&mut t, &mut p, "@2 CANT_PLAY=1");
        assert_eq!(
            counts(&t),
            (Some(1), None),
            "pending cancellation consumed the old binding"
        );
    }
}

/// Player entity IDs are log facts, not PlayerID + 1.
#[test]
fn payer_identity_uses_the_observed_entity_id() {
    let mut t = tracker();
    let mut p = PowerLogParser::new();
    let mut events = scenario::lines(&mut p,
        "CREATE_GAME\nGameEntity EntityID=1\n:STEP=BEGIN_MULLIGAN\n\
         Player EntityID=102 PlayerID=1 GameAccountId=[hi=1 lo=2]\n:t=PLAYER\n\
         Player EntityID=203 PlayerID=2 GameAccountId=[hi=1 lo=3]\n:t=PLAYER\n@1 STEP=BEGIN_MULLIGAN");
    scenario::parse(
        &mut p,
        &mut events,
        "Game",
        "PlayerID=1, PlayerName=Alice#111",
    );
    scenario::parse(
        &mut p,
        &mut events,
        "Game",
        "PlayerID=2, PlayerName=UNKNOWN HUMAN PLAYER",
    );
    feed(&mut t, &events);
    log(
        &mut t,
        &mut p,
        &(dealt("40:M_2:1:HAND") + "@1 STEP=MAIN_READY\n@1 TURN=3\n@102 CURRENT_PLAYER=1"),
    );
    log(&mut t, &mut p, "@102 NUM_RESOURCES_SPENT_THIS_GAME=0\n>PLAY 40 0\n@102 NUM_RESOURCES_SPENT_THIS_GAME=2\n@40 z=PLAY\n.");
    assert_eq!(counts(&t), (Some(1), None));
    assert_eq!(t.cs.two_mana_payers.get(&1).map(|(p, _)| *p), Some(102));
    log(&mut t, &mut p, "@2 CANT_PLAY=1");
    assert_eq!(counts(&t), (Some(1), None));
    log(&mut t, &mut p, "@102 CANT_PLAY=1");
    assert_eq!(counts(&t), (None, None));
}

#[test]
fn a_new_game_does_not_keep_a_payer_binding() {
    let mut t = tracker();
    let mut p = begun(&mut t, "40:M_2:1:HAND");
    log(&mut t, &mut p, &play_paying(1, 40, 0, 2));
    assert_eq!(t.cs.two_mana_payers.get(&1).map(|(p, _)| *p), Some(2));
    t.on_scene(Some("HUB".into()));
    let mut p = begun(&mut t, "41:M_2:1:HAND");
    assert!(t.cs.two_mana_payers.is_empty());
    assert!(t.cs.two_mana_payment_order.is_empty());
    log(&mut t, &mut p, "@2 CANT_PLAY=1");
    assert_eq!(counts(&t), (None, None));
    log(&mut t, &mut p, &play_paying(1, 41, 0, 2));
    assert_eq!(
        counts(&t),
        (Some(1), None),
        "new observed payment creates a new binding"
    );
}

/// Two unpaid publications share a payer; one cancellation belongs only to the newer payment.
#[test]
fn nested_pending_payments_cancel_only_the_latest_observation() {
    let mut t = tracker();
    let mut p = begun(&mut t, "40:M_2:1:HAND 41:M_2:1:HAND");
    let events = scenario::lines(
        &mut p,
        "@2 NUM_RESOURCES_SPENT_THIS_GAME=0\n\
         >PLAY 40 0\n@2 NUM_RESOURCES_SPENT_THIS_GAME=2\n@40 z=PLAY\n\
         >PLAY 41 0\n@2 NUM_RESOURCES_SPENT_THIS_GAME=4\n@41 z=PLAY\n\
         @2 CANT_PLAY=1\n@2 CANT_PLAY=1\n.\n.",
    );
    let played: Vec<_> = events
        .iter()
        .filter_map(|event| match event {
            PowerEvent::Zone {
                entity_id,
                to,
                block_ctx,
                ..
            } if to == "PLAY" && [40, 41].contains(entity_id) => Some((
                *entity_id,
                block_ctx.play_payer_cancelled,
                block_ctx.play_payment_order,
            )),
            _ => None,
        })
        .collect();
    assert_eq!(played.len(), 2);
    assert_eq!((played[0].0, played[0].1), (41, true));
    assert_eq!((played[1].0, played[1].1), (40, false));
    assert!(
        played[0].2 > played[1].2,
        "payment observation and Zone publication have opposite order"
    );
    let cancel_at = events
        .iter()
        .position(|event| {
            matches!(
                event,
                PowerEvent::EntityTag {
                    entity_id: 2,
                    pending_two_mana_cancelled: true,
                    ..
                }
            )
        })
        .unwrap();
    let first_zone = events
        .iter()
        .position(|event| {
            matches!(event,
        PowerEvent::Zone { entity_id: 41, to, .. } if to == "PLAY")
        })
        .unwrap();
    assert!(cancel_at < first_zone, "no early Zone emission");
    feed(&mut t, &events);
    assert_eq!(
        counts(&t),
        (Some(1), None),
        "the older outer payment still counts"
    );
    assert!(
        t.cs.two_mana_payers.is_empty(),
        "late older Zone cannot restore a consumed binding"
    );
    log(&mut t, &mut p, "@2 CANT_PLAY=1");
    assert_eq!(counts(&t), (Some(1), None));
}

/// A later published inner payment owns the cancellation even while an older outer Zone waits.
#[test]
fn published_inner_payment_wins_over_an_older_pending_outer_payment() {
    for close_inner in [false, true] {
        let mut t = tracker();
        let mut p = begun(&mut t, "40:M_2:1:HAND 41:M_2:1:HAND");
        log(
            &mut t,
            &mut p,
            "@2 NUM_RESOURCES_SPENT_THIS_GAME=0\n\
             >PLAY 40 0\n@2 NUM_RESOURCES_SPENT_THIS_GAME=2\n@40 z=PLAY\n\
             >PLAY 41 0\n@2 NUM_RESOURCES_SPENT_THIS_GAME=4\n@41 z=PLAY",
        );
        // Natural existing publication boundaries: the inner block closes, or its card moves again.
        log(
            &mut t,
            &mut p,
            if close_inner { "." } else { "@41 z=GRAVEYARD" },
        );
        assert_eq!(counts(&t), (Some(1), None));
        let cancel = scenario::lines(&mut p, "@2 CANT_PLAY=1");
        assert!(cancel.iter().any(|event| matches!(
            event,
            PowerEvent::EntityTag {
                entity_id: 2,
                pending_two_mana_cancelled: false,
                cached_cost: false,
                ..
            }
        )));
        feed(&mut t, &cancel);
        assert_eq!(
            counts(&t),
            (None, None),
            "the published inner payment is revoked immediately"
        );
        let ending = scenario::lines(&mut p, if close_inner { "." } else { ".\n." });
        assert!(ending.iter().any(|event| matches!(event,
            PowerEvent::Zone { entity_id: 40, to, block_ctx, .. }
                if to == "PLAY" && !block_ctx.play_payer_cancelled)));
        feed(&mut t, &ending);
        assert_eq!(
            counts(&t),
            (Some(1), None),
            "the older outer payment remains valid"
        );
        assert!(t.cs.two_mana_payers.is_empty());
        log(&mut t, &mut p, "@2 CANT_PLAY=1");
        assert_eq!(
            counts(&t),
            (Some(1), None),
            "repetition cannot revoke the late outer publication"
        );
    }
}

/// Before the first Zone, a split total of three never counts as a two-mana play.
#[test]
fn split_three_mana_before_zone_keeps_the_previous_counted_payment_cancellable() {
    for cancel_before_zone in [false, true] {
        let mut t = tracker();
        let mut p = begun(&mut t, "40:M_2:1:HAND 41:M_3:1:HAND");
        log(&mut t, &mut p, &play_paying(1, 40, 0, 2));
        log(
            &mut t,
            &mut p,
            ">PLAY 41 0\n@2 NUM_RESOURCES_SPENT_THIS_GAME=4\n@2 NUM_RESOURCES_SPENT_THIS_GAME=5",
        );
        let tail = if cancel_before_zone {
            "@2 CANT_PLAY=1\n@41 z=PLAY\n."
        } else {
            "@41 z=PLAY\n@2 CANT_PLAY=1\n."
        };
        let events = scenario::lines(&mut p, tail);
        assert!(events.iter().any(|event| matches!(
            event,
            PowerEvent::EntityTag {
                entity_id: 2,
                pending_two_mana_cancelled: false,
                cached_cost: false,
                ..
            }
        )));
        assert!(events.iter().any(|event| matches!(event,
            PowerEvent::Zone { entity_id: 41, to, block_ctx, .. }
                if to == "PLAY" && block_ctx.play_payment == Some(3))));
        feed(&mut t, &events);
        assert_eq!(
            counts(&t),
            (None, None),
            "only the previous valid payment was revoked"
        );
    }
}

/// A provisional two that becomes three must not steal cancellation from an older pending two.
#[test]
fn split_three_mana_before_zone_does_not_hide_an_older_pending_payment() {
    let mut t = tracker();
    let mut p = begun(&mut t, "40:M_2:1:HAND 41:M_3:1:HAND");
    let events = scenario::lines(
        &mut p,
        "@2 NUM_RESOURCES_SPENT_THIS_GAME=0\n\
         >PLAY 40 0\n@2 NUM_RESOURCES_SPENT_THIS_GAME=2\n@40 z=PLAY\n\
         >PLAY 41 0\n@2 NUM_RESOURCES_SPENT_THIS_GAME=4\n@2 NUM_RESOURCES_SPENT_THIS_GAME=5\n\
         @41 z=PLAY\n@2 CANT_PLAY=1\n.\n.",
    );
    assert!(events.iter().any(|event| matches!(event,
        PowerEvent::Zone { entity_id: 40, to, block_ctx, .. }
            if to == "PLAY" && block_ctx.play_payment == Some(2) && block_ctx.play_payer_cancelled)));
    assert!(events.iter().any(|event| matches!(event,
        PowerEvent::Zone { entity_id: 41, to, block_ctx, .. }
            if to == "PLAY" && block_ctx.play_payment == Some(3) && !block_ctx.play_payer_cancelled)));
    feed(&mut t, &events);
    assert_eq!(counts(&t), (None, None));
}

/// Later payment increments cannot revise the first Zone's already observed two-mana fact.
#[test]
fn first_zone_two_mana_stays_authoritative_after_a_later_payment_increment() {
    for cancel in [false, true] {
        let mut t = tracker();
        let mut p = begun(&mut t, "40:M_2:1:HAND 41:M_2:1:HAND");
        log(&mut t, &mut p, &play_paying(1, 40, 0, 2));
        let text = format!(
            ">PLAY 41 0\n@2 NUM_RESOURCES_SPENT_THIS_GAME=4\n@41 z=PLAY\n\
            @2 NUM_RESOURCES_SPENT_THIS_GAME=5\n{}\n.",
            if cancel { "@2 CANT_PLAY=1" } else { "" }
        );
        let events = scenario::lines(&mut p, &text);
        assert!(events.iter().any(|event| matches!(event,
            PowerEvent::Zone { entity_id: 41, to, block_ctx, .. }
                if to == "PLAY" && block_ctx.play_payment == Some(2) && block_ctx.play_payer_cancelled == cancel)));
        if cancel {
            assert!(events.iter().any(|event| matches!(
                event,
                PowerEvent::EntityTag {
                    entity_id: 2,
                    pending_two_mana_cancelled: true,
                    ..
                }
            )));
        }
        feed(&mut t, &events);
        assert_eq!(counts(&t), (Some(if cancel { 1 } else { 2 }), None));
    }
}

/// A nested effect changes the generic block identity, not the identity of the paid PLAY.
#[test]
fn nested_effect_zone_moves_do_not_count_the_same_payment_twice() {
    for block in ["TRIGGER", "POWER"] {
        let mut t = tracker();
        let mut p = begun(&mut t, "40:S_2:1:HAND 66:M_2:2:PLAY");
        let events = scenario::lines(
            &mut p,
            &format!(
                "@2 NUM_RESOURCES_SPENT_THIS_GAME=0\n>PLAY 40 0\n\
                 @2 NUM_RESOURCES_SPENT_THIS_GAME=2\n@40 z=PLAY\n\
                 >{block} 66 0\n@40 z=GRAVEYARD\n@40 z=SETASIDE\n.\n."
            ),
        );
        let zones: Vec<_> = events
            .iter()
            .filter_map(|event| match event {
                PowerEvent::Zone {
                    entity_id: 40,
                    block_ctx,
                    ..
                } => Some(block_ctx),
                _ => None,
            })
            .collect();
        assert_eq!(zones.len(), 3);
        assert_ne!(zones[0].block_seq, zones[2].block_seq);
        assert!(zones.iter().all(|ctx| ctx.play_payment == Some(2)));
        feed(&mut t, &events);
        assert_eq!(counts(&t), (Some(1), None), "nested {block}");
    }
}

/// The first Zone also fixes an absent or non-two payment; later increments cannot repair it.
#[test]
fn first_zone_without_two_mana_cannot_count_a_later_nested_move() {
    for first_payment in [None, Some(1)] {
        let mut t = tracker();
        let mut p = begun(&mut t, "40:S_2:1:HAND 66:M_2:2:PLAY");
        let first_tag = first_payment.map_or(String::new(), |n| {
            format!("@2 NUM_RESOURCES_SPENT_THIS_GAME={n}\n")
        });
        let events = scenario::lines(
            &mut p,
            &format!(
                "@2 NUM_RESOURCES_SPENT_THIS_GAME=0\n>PLAY 40 0\n{first_tag}\
                 @40 z=PLAY\n@2 NUM_RESOURCES_SPENT_THIS_GAME=2\n\
                 >TRIGGER 66 0\n@40 z=GRAVEYARD\n@40 z=SETASIDE\n.\n."
            ),
        );
        assert!(events.iter().any(|event| matches!(event,
            PowerEvent::Zone { entity_id: 40, to, block_ctx, .. }
                if to == "PLAY" && block_ctx.play_payment == first_payment)));
        feed(&mut t, &events);
        assert_eq!(counts(&t), (None, None), "first payment {first_payment:?}");
    }
}

/// A later move cannot count a cancelled payment again or restore its consumed payer binding.
#[test]
fn cancelled_payment_stays_consumed_across_later_nested_zone_moves() {
    let mut t = tracker();
    let mut p = begun(&mut t, "40:S_2:1:HAND 41:M_2:1:HAND 66:M_2:2:PLAY");
    log(&mut t, &mut p, &play_paying(1, 41, 0, 2));
    log(
        &mut t,
        &mut p,
        ">PLAY 40 0\n@2 NUM_RESOURCES_SPENT_THIS_GAME=4\n@40 z=PLAY\n\
         >TRIGGER 66 0\n@40 z=GRAVEYARD\n@2 CANT_PLAY=1",
    );
    assert_eq!(counts(&t), (Some(1), None));
    assert!(t.cs.two_mana_payers.is_empty());
    log(&mut t, &mut p, "@40 z=SETASIDE\n.\n.");
    assert_eq!(counts(&t), (Some(1), None));
    assert!(t.cs.two_mana_payers.is_empty());
    log(&mut t, &mut p, "@2 CANT_PLAY=1");
    assert_eq!(
        counts(&t),
        (Some(1), None),
        "a repeated cancellation stays inert"
    );
}

/// A first non-two Zone must not later steal cancellation from an older valid payment.
#[test]
fn later_two_after_non_two_first_zone_keeps_the_older_payment_cancellable() {
    for older_pending in [false, true] {
        for first_payment in [None, Some(1)] {
            let mut t = tracker();
            let mut p = begun(&mut t, "40:S_2:1:HAND 41:M_2:1:HAND");
            let older = if older_pending {
                "@2 NUM_RESOURCES_SPENT_THIS_GAME=0\n>PLAY 41 0\n\
                 @2 NUM_RESOURCES_SPENT_THIS_GAME=2\n@41 z=PLAY"
                    .to_string()
            } else {
                play_paying(1, 41, 0, 2)
            };
            log(&mut t, &mut p, &older);
            let first_tag = first_payment.map_or(String::new(), |n| {
                format!("@2 NUM_RESOURCES_SPENT_THIS_GAME={}\n", 2 + n)
            });
            let events = scenario::lines(
                &mut p,
                &format!(
                    ">PLAY 40 0\n{first_tag}@40 z=PLAY\n\
                     @2 NUM_RESOURCES_SPENT_THIS_GAME=4\n@40 z=GRAVEYARD\n\
                     @2 CANT_PLAY=1\n.\n{}",
                    if older_pending { "." } else { "" }
                ),
            );
            assert!(events.iter().any(|event| matches!(event,
                PowerEvent::Zone { entity_id: 40, to, block_ctx, .. }
                    if to == "PLAY" && block_ctx.play_payment == first_payment)));
            feed(&mut t, &events);
            if first_payment == Some(1) {
                // `first_payment == Some(1)` is a genuine 1-mana payment (Thirsty Drifter):
                // `@40 z=GRAVEYARD` publishes `40`'s 1-mana play before `@2 CANT_PLAY=1`, so the
                // cancellation rolls back `40`'s 1-mana count without touching older 2-mana `41`,
                // and `40`'s later +1 increment never steals 2-mana pending cancellation.
                assert!(!events.iter().any(|event| matches!(
                    event,
                    PowerEvent::EntityTag {
                        entity_id: 2,
                        pending_two_mana_cancelled: true,
                        ..
                    }
                )));
                assert_eq!(
                    counts(&t),
                    (Some(1), None),
                    "older pending={older_pending}, first payment={first_payment:?}"
                );
                assert_eq!(t.cs.history.one_mana.mine, 0);
            } else {
                assert_eq!(
                    counts(&t),
                    (None, None),
                    "older pending={older_pending}, first payment={first_payment:?}"
                );
            }
        }
    }
}
/// Compact internal identities preserve unknown zero without changing generic payment facts.
#[test]
fn compact_payment_facts_start_at_one_and_zero_payer_stays_unknown() {
    assert!(std::num::NonZeroI64::new(0).is_none());
    assert!(std::num::NonZeroU64::new(0).is_none());
    for payer in [0, 2] {
        let mut t = tracker();
        let mut p = begun(&mut t, "40:M_2:1:HAND");
        if payer == 0 {
            log(
                &mut t,
                &mut p,
                "Player EntityID=0 PlayerID=1\n:t=PLAYER\n@1 STEP=MAIN_ACTION",
            );
        }
        let events = scenario::lines(&mut p, &format!(
            "@{payer} NUM_RESOURCES_SPENT_THIS_GAME=0\n>PLAY 40 0\n@{payer} NUM_RESOURCES_SPENT_THIS_GAME=2\n@40 z=PLAY\n."
        ));
        let ctx = events
            .iter()
            .find_map(|event| match event {
                PowerEvent::Zone {
                    entity_id: 40,
                    to,
                    block_ctx,
                    ..
                } if to == "PLAY" => Some(block_ctx),
                _ => None,
            })
            .expect("first played-card Zone");
        assert_eq!(ctx.block_seq, Some(1));
        assert_eq!(
            ctx.first_play_zone_seq.map(std::num::NonZeroI64::get),
            Some(1)
        );
        assert_eq!(
            ctx.play_payment_order.map(std::num::NonZeroU64::get),
            Some(1)
        );
        assert_eq!(
            ctx.play_payment,
            Some(2),
            "generic payment fact is unchanged"
        );
        assert_eq!(
            ctx.play_payer_entity.map(std::num::NonZeroI64::get),
            (payer > 0).then_some(payer)
        );
        feed(&mut t, &events);
        assert_eq!(counts(&t), ((payer > 0).then_some(1), None));
        log(&mut t, &mut p, &format!("@{payer} CANT_PLAY=1"));
        assert_eq!(counts(&t), (None, None));
    }
}
