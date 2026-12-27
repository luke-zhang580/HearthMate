//! 亡语召唤数 `deathrattleSummons`、随从法力 `minionMana`、英雄技能次数 `heroPower`、龙 `dragons`、法术学派 `schools`
//! 五枚通用对局量的自动显示改成「这一方有相关卡才显示」（用户 2026-11-08 09:15 裁定（线程 C 转达））：
//!
//! - 我方看牌表 / 手牌 / 已打出（`tracker/counters.rs` 的 `apply_synergies` 按 `my_deck_cards()` 算）；
//! - 对手只看已公开的牌——已打出、日志里亮出身份的手牌（`opp_revealed_cards`）；导入的对手牌表不算公开；
//! - 数值照算（有相关卡时 0 也出）；「总是 / 从不」不受影响；友方随从阵亡 `died` 维持「有值或有相关卡」。
//!
//! 相关卡表在 `data/rules/specialCounters.json`：`DEATHRATTLE_SUMMONS_COUNTER_CARDS`（恩佐斯 `BE_017`）、
//! `MINION_MANA_COUNTER_CARDS`（亚煞极 `BE_784`）、`HERO_POWER_COUNTER_CARDS`（明根捕食花 `EDR_477` / 冰霜巨人 `AT_120`）、
//! `DRAGON_COUNTER_CARDS`（卡扎库杉 `ONY_005` / 扎里米 `TOY_385`）、`SCHOOL_COUNTER_CARDS`（魔导师晨拥 `AV_200` 等 10 张）。
//!
//! 事件全部由 [`PowerLogParser`] 从场景行产生（`test_support::scenario`，`ranked_header` 开局：本地玩家由解析器从
//! 名字行认出），不手写事件、不直接写会话状态。

use hm_contract::badges::CounterBadgeVM;
use hm_contract::counters::{CounterSide, SpecialCounterId};
use hm_contract::presentation::UiText;
use hm_contract::types::CountersVM;
use hm_core::cards_db::CardData;
use hm_core::counters::badges::{counter_badges, BadgeInput, BadgeSettings};
use hm_core::counters::{default_counter_modes, CounterSideModes, CounterVis};
use hm_core::deckstring::DeckDefinition;
use hm_core::events::PowerEvent;
use hm_core::log::power::PowerLogParser;
use hm_core::rules::RuleSet;
use hm_core::test_support::scenario::named_card;
use hm_core::test_support::scenario::{self, ranked_header};
use hm_core::test_support::MapCardsDb;
use hm_core::tracker::Tracker;
use std::path::PathBuf;

use SpecialCounterId as C;

const MINE: CounterSide = CounterSide::Mine;
const OPP: CounterSide = CounterSide::Opp;

/* ─────────────── 卡库替身 ─────────────── */

/// 五张相关卡（`specialCounters.json` 各表的成员；卡面在替身里只是普通随从，表成员身份才是重点）。
const NZOTH: (&str, i64) = ("BE_017", 1017);
const YSHAARJ: (&str, i64) = ("BE_784", 1784);
const GLOWROOT_LURE: (&str, i64) = ("EDR_477", 1477);
const KAZAKUSAN: (&str, i64) = ("ONY_005", 1005);
const MAGISTER_DAWNGRASP: (&str, i64) = ("AV_200", 1200);
/// 友方随从阵亡的相关卡（对照组）。
const STARSURGE: (&str, i64) = ("EDR_941", 1941);
/// 把值做出来的陪练牌：亡语随从、龙、两个学派的法术、白板随从。
const DEATHRATTLE_MINION: (&str, i64) = ("DR_M", 2001);
const DRAGON_MINION: (&str, i64) = ("DRAGON_M", 2002);
const FIRE_SPELL: (&str, i64) = ("FIRE_S", 2003);
const FROST_SPELL: (&str, i64) = ("FROST_S", 2004);
const PLAIN_MINION: (&str, i64) = ("PLAIN_M", 2005);

fn cards() -> MapCardsDb {
    MapCardsDb::from_cards([
        named_card(3, NZOTH.0, NZOTH.1, "MINION"),
        named_card(3, YSHAARJ.0, YSHAARJ.1, "MINION"),
        named_card(3, GLOWROOT_LURE.0, GLOWROOT_LURE.1, "MINION"),
        named_card(3, KAZAKUSAN.0, KAZAKUSAN.1, "MINION"),
        named_card(3, MAGISTER_DAWNGRASP.0, MAGISTER_DAWNGRASP.1, "MINION"),
        named_card(3, STARSURGE.0, STARSURGE.1, "SPELL"),
        CardData {
            mechanics: Some(vec!["DEATHRATTLE".into()]),
            ..named_card(3, DEATHRATTLE_MINION.0, DEATHRATTLE_MINION.1, "MINION")
        },
        CardData {
            races: Some(vec!["DRAGON".into()]),
            ..named_card(3, DRAGON_MINION.0, DRAGON_MINION.1, "MINION")
        },
        CardData {
            spell_school: Some("FIRE".into()),
            ..named_card(3, FIRE_SPELL.0, FIRE_SPELL.1, "SPELL")
        },
        CardData {
            spell_school: Some("FROST".into()),
            ..named_card(3, FROST_SPELL.0, FROST_SPELL.1, "SPELL")
        },
        named_card(3, PLAIN_MINION.0, PLAIN_MINION.1, "MINION"),
    ])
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

/* ─────────────── 开局与场景行 ─────────────── */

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

/// 我方手里的陪练牌（实体 100–130）与对手手里身份未知的牌（实体 200–240）。
fn hands() -> String {
    let mut s = String::new();
    for (eid, card, kind) in [
        (100, DEATHRATTLE_MINION.0, "M"),
        (101, DEATHRATTLE_MINION.0, "M"),
        (102, DEATHRATTLE_MINION.0, "M"),
        (110, DRAGON_MINION.0, "M"),
        (120, FIRE_SPELL.0, "S"),
        (121, FROST_SPELL.0, "S"),
        (130, PLAIN_MINION.0, "M"),
    ] {
        s += &in_hand(eid, card, kind, 1);
    }
    for eid in [200, 210, 220, 230, 240] {
        s += &format!("+{eid}\n:p=2\n:z=HAND\n");
    }
    s
}

/// 双方英雄实体 4 / 5 的定义块：对手的 playerId 由英雄解析出来（按玩家记的计数——英雄技能次数——才取得到对手那份）。
const HEROES: &str = "+4 HERO_01\n:t=H\n:p=1\n:z=PLAY\n+5 HERO_02\n:t=H\n:p=2\n:z=PLAY\n@2 HERO_ENTITY=4\n@3 HERO_ENTITY=5\n";

/// 天梯形状开局（`CREATE_GAME` + 只打印本地 BattleTag 的名字行 → 解析器自己发出 `LocalPlayer`，本地 = 1、对手 = 2），
/// 双方英雄与两侧手牌在发牌期建好，接到第 3 回合我方行动。
fn begun() -> (Tracker, PowerLogParser) {
    let mut t = Tracker::new(Box::new(cards()))
        .with_now(Box::new(|| 1_789_819_200_000))
        .with_rules(Box::new(repo_rules()));
    let mut p = PowerLogParser::new();
    let head = ranked_header(&mut p);
    assert!(
        head.iter()
            .any(|e| matches!(e, PowerEvent::LocalPlayer { player_id: 1, .. })),
        "只打印了本地 BattleTag：解析器自己认出本地玩家：{head:?}"
    );
    feed(&mut t, &head);
    log(
        &mut t,
        &mut p,
        &(HEROES.to_owned() + &hands() + "@1 STEP=MAIN_READY\n@1 TURN=3\n@2 CURRENT_PLAYER=1"),
    );
    assert!(t.cs.game.in_game, "前置：开局进入对局");
    (t, p)
}

/// 一张牌进手（带类型 / 控制者）。
fn in_hand(eid: i64, card: &str, kind: &str, controller: i64) -> String {
    format!("+{eid} {card}\n:t={kind}\n:p={controller}\n:z=HAND\n")
}

/// 手里的随从打出（PLAY 块内进场）。
fn play(eid: i64) -> String {
    format!(">PLAY {eid} 0\n@{eid} z=PLAY\n.\n")
}

/// 手里的随从打出并付费：玩家实体 `player` 的 `NUM_RESOURCES_SPENT_THIS_GAME` 在块内涨到 `spent_total`
/// （解析器按增量发实付标签，随从的实付进随从法力）。
fn play_paying(eid: i64, player: i64, spent_total: i64) -> String {
    format!(
        ">PLAY {eid} 0\n@{player} NUM_RESOURCES_SPENT_THIS_GAME={spent_total}\n@{eid} z=PLAY\n.\n"
    )
}

/// 手里的法术施放完毕（PLAY 块封口）。
fn cast(eid: i64) -> String {
    format!(">PLAY {eid} 0\n@{eid} z=PLAY\n@{eid} z=GRAVEYARD\n.\n")
}

/// 对手手里身份未知的 `eid` 亮出是 `card`（`SHOW_ENTITY`，还留在手里）。
fn reveal(eid: i64, card: &str, kind: &str) -> String {
    format!("~{eid} {card}\n:t={kind}\n:z=HAND\n")
}

/// 交给对手：第 4 回合。
const OPP_TURN: &str = "@1 TURN=4\n@2 CURRENT_PLAYER=0\n@3 CURRENT_PLAYER=1\n";

/// 把若干 `(dbfId, 张数)` 组成真实卡组码，交给生产解码器导入为我方卡组。
fn import_my_deck(t: &mut Tracker, cards: &[(i64, i64)]) {
    t.set_active_deck(&deckstring(cards))
        .expect("导入我方卡组码");
}

/// 同上，导入为对手卡组（对手面板的牌库清单，不是对手亮出来的）。
fn import_opp_deck(t: &mut Tracker, cards: &[(i64, i64)]) {
    t.import_opponent_deck(&deckstring(cards))
        .expect("导入对手卡组码");
}

fn deckstring(cards: &[(i64, i64)]) -> String {
    let def = DeckDefinition {
        format: 2,
        heroes: vec![637],
        cards: cards.to_vec(),
        sideboards: Vec::new(),
    };
    scenario::deck_code(&def)
}

/* ─────────────── 断言工具 ─────────────── */

/// 两侧某枚徽章的数值文案（该计数器两侧的模式 = `vis`，其余全 auto；没有徽章为 `None`）。计数器模块开、天梯构筑局、
/// 「施放结果丢失」「不知道的计数」从 tracker 取，与宿主 `attach_counter_badges` 同口径。
fn badge(t: &Tracker, id: SpecialCounterId, vis: CounterVis) -> (Option<String>, Option<String>) {
    let counters = t.counters_vm().expect("对局中");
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
    let badges = counter_badges(&BadgeInput {
        counters: Some(&counters),
        settings: &settings,
        in_game: game.in_game,
        game_type: Some("GT_RANKED"),
        my_class: None,
        opp_class: None,
        my_deck_left: None,
        opp_deck_left: 30,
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
            .find(|b: &&CounterBadgeVM| b.id == id && b.side == side)
            .map(|b| flat(&b.text))
    };
    (text(MINE), text(OPP))
}

/// 文案摊平成一行：各段以分隔符连接，字典键按缺键处理（回落到 raw / 键名）。学派徽章写成「学派×次数」。
fn flat(text: &UiText) -> String {
    if let Some(parts) = &text.parts {
        let sep = text.sep.clone().unwrap_or_default();
        return parts.iter().map(flat).collect::<Vec<_>>().join(&sep);
    }
    if let Some(key) = &text.key {
        return text.fallback.as_deref().map_or_else(|| key.clone(), flat);
    }
    text.raw.clone().unwrap_or_default()
}

fn some(s: &str) -> Option<String> {
    Some(s.to_owned())
}

/// 一枚计数器的用例参数。
struct Case {
    id: SpecialCounterId,
    /// 相关卡（卡号，dbfId）
    related: (&'static str, i64),
    /// 把我方的值做出来的场景行（第 3 回合我方行动）
    mine: String,
    /// 把对手的值做出来的场景行（第 4 回合对手行动；对手手里的牌先 `SHOW_ENTITY` 亮出身份再打出）
    opp: String,
    /// 两侧的数值文案
    want_mine: &'static str,
    want_opp: &'static str,
    /// 还没有值时的写法
    zero: &'static str,
    /// 从 VM 读两侧原始值（断言场景行真把值做出来了）
    value: fn(&CountersVM) -> (i64, i64),
    /// 从 VM 读两侧的协同位（`Some(false)` 与缺省都算没有相关卡）
    flags: fn(&CountersVM) -> (Option<bool>, Option<bool>),
}

/// 协同位是不是「有相关卡」。
fn lit(flag: Option<bool>) -> bool {
    flag == Some(true)
}

/// 两侧协同位（有 / 无相关卡）。
fn related(t: &Tracker, case: &Case) -> (bool, bool) {
    let vm = t.counters_vm().expect("对局中");
    let (mine, opp) = (case.flags)(&vm);
    (lit(mine), lit(opp))
}

/// 全套检查：没相关卡时值 > 0 也不自动显示（「总是」照出）→ 对手亮出并打出相关卡后只有对手侧出 → 我方牌表有相关卡
/// 后我方也出 → 「从不」两侧都不出；新开一局：相关卡进我方手牌即出 0、打出后仍出；再开一局：对手只是导入牌表含相关卡
/// 时不出，亮出身份（还没打出）即出。
fn check(case: &Case) {
    let (mut t, mut p) = begun();
    log(&mut t, &mut p, &case.mine);
    log(&mut t, &mut p, &format!("{OPP_TURN}{}", case.opp));
    let vm = t.counters_vm().expect("对局中");
    assert_eq!(
        (case.value)(&vm),
        (parse_value(case.want_mine), parse_value(case.want_opp)),
        "{:?} 前置：场景行把两侧的值做出来了",
        case.id
    );
    assert_eq!(
        related(&t, case),
        (false, false),
        "{:?} 前置：两侧都没有相关卡",
        case.id
    );
    let opp_without_rel =
        (case.id == SpecialCounterId::DeathrattleSummons).then(|| case.want_opp.to_owned());
    assert_eq!(
        badge(&t, case.id, CounterVis::Auto),
        (None, opp_without_rel.clone()),
        "{:?} 两侧都没有相关卡（DeathrattleSummons 对手侧 >= 1 自动显现）",
        case.id
    );
    assert_eq!(
        badge(&t, case.id, CounterVis::Always),
        (some(case.want_mine), some(case.want_opp)),
        "{:?} 「总是」不看相关卡",
        case.id
    );

    // 对手亮出相关卡并打出：对手侧按已打出拉起，我方不受影响
    log(
        &mut t,
        &mut p,
        &format!("{}{}", reveal(240, case.related.0, "M"), play(240)),
    );
    assert_eq!(
        t.cs.played.opp.get(case.related.0),
        Some(&1),
        "{:?} 前置：对手的打出走到了 opp_played",
        case.id
    );
    assert_eq!(related(&t, case), (false, true), "{:?}", case.id);
    assert_eq!(
        badge(&t, case.id, CounterVis::Auto),
        (None, some(case.want_opp)),
        "{:?} 对手打出相关卡：只有对手侧出",
        case.id
    );

    // 我方导入的牌表里有相关卡：我方也出
    import_my_deck(&mut t, &[(case.related.1, 1), (PLAIN_MINION.1, 29)]);
    assert_eq!(related(&t, case), (true, true), "{:?}", case.id);
    assert_eq!(
        badge(&t, case.id, CounterVis::Auto),
        (some(case.want_mine), some(case.want_opp)),
        "{:?} 我方牌表有相关卡：我方出",
        case.id
    );
    assert_eq!(
        badge(&t, case.id, CounterVis::Never),
        (None, None),
        "{:?} 「从不」压过相关卡",
        case.id
    );

    // 新开一局：相关卡进我方手牌（还没有值）→ 出 0；打出后仍出
    let (mut t, mut p) = begun();
    log(&mut t, &mut p, &in_hand(150, case.related.0, "M", 1));
    assert_eq!(
        badge(&t, case.id, CounterVis::Auto),
        (some(case.zero), None),
        "{:?} 相关卡在手：0 也出",
        case.id
    );
    log(&mut t, &mut p, &play(150));
    assert_eq!(
        badge(&t, case.id, CounterVis::Auto),
        (some(case.zero), None),
        "{:?} 相关卡已打出：仍出",
        case.id
    );

    // 再开一局：对手有值、导入的对手牌表含相关卡但对手没亮出过 → 不出；亮出身份（还在手里）→ 出
    let (mut t, mut p) = begun();
    log(&mut t, &mut p, &format!("{OPP_TURN}{}", case.opp));
    import_opp_deck(&mut t, &[(case.related.1, 1), (PLAIN_MINION.1, 29)]);
    assert!(t.cs.history.opp_deck_imported, "前置：对手牌表已导入");
    assert_eq!(
        related(&t, case),
        (false, false),
        "{:?} 导入的对手牌表不算公开",
        case.id
    );
    assert_eq!(
        badge(&t, case.id, CounterVis::Auto),
        (None, opp_without_rel.clone()),
        "{:?} 导入的对手牌表不算公开：对手侧按自身自动阈值判断",
        case.id
    );
    log(
        &mut t,
        &mut p,
        &format!(
            "+290 {}\n:t=M\n:p=1\n:z=PLAY\n@240 CREATOR=290",
            case.related.0
        ),
    );
    assert_eq!(
        related(&t, case),
        (false, false),
        "隐藏牌的创建者不等于牌身份"
    );
    let values_before_reveal = (case.value)(&t.counters_vm().expect("对局中"));
    log(&mut t, &mut p, &reveal(240, case.related.0, "M"));
    assert_eq!(related(&t, case), (false, true), "{:?}", case.id);
    assert_eq!(
        badge(&t, case.id, CounterVis::Auto),
        (None, some(case.want_opp)),
        "{:?} 对手手里的相关卡亮出身份：对手侧出",
        case.id
    );
    log(&mut t, &mut p, "@240 z=DECK");
    assert_eq!(
        related(&t, case),
        (false, false),
        "没有打出，离开公开手牌后五枚协同可收起"
    );
    assert_eq!(
        badge(&t, case.id, CounterVis::Auto),
        (None, opp_without_rel)
    );
    assert_eq!(
        (case.value)(&t.counters_vm().expect("对局中")),
        values_before_reveal,
        "显示门控不改数值"
    );
}

/// 「n」「n/30」「FIRE×1 FROST×1」里的数：前两种取首个整数，学派取项数。
fn parse_value(text: &str) -> i64 {
    if text.contains('×') {
        return text.split_whitespace().count() as i64;
    }
    text.split('/')
        .next()
        .and_then(|n| n.parse().ok())
        .expect("数值文案")
}

/* ─────────────── 五枚各一组 ─────────────── */

/// 亡语召唤数：三个亡语随从进场记 3，对手一个记 1；恩佐斯 `BE_017` 才拉起。
#[test]
fn deathrattle_summons_show_only_with_nzoth() {
    check(&Case {
        id: C::DeathrattleSummons,
        related: NZOTH,
        mine: play(100) + &play(101) + &play(102),
        opp: reveal(200, DEATHRATTLE_MINION.0, "M") + &play(200),
        want_mine: "3",
        want_opp: "1",
        zero: "0",
        value: |vm| {
            (
                vm.my_deathrattle_summons.unwrap_or(0),
                vm.opp_deathrattle_summons.unwrap_or(0),
            )
        },
        flags: |vm| {
            (
                vm.my_deathrattle_summons_synergy,
                vm.opp_deathrattle_summons_synergy,
            )
        },
    });
}

/// 随从法力：按 PLAY 块内资源增量记（我方 5 + 2，对手 4）；亚煞极 `BE_784` 才拉起。
#[test]
fn minion_mana_shows_only_with_yshaarj() {
    check(&Case {
        id: C::MinionMana,
        related: YSHAARJ,
        mine: play_paying(130, 2, 5) + &play_paying(100, 2, 7),
        opp: reveal(230, PLAIN_MINION.0, "M") + &play_paying(230, 3, 4),
        want_mine: "7/30",
        want_opp: "4/30",
        zero: "0/30",
        value: |vm| {
            (
                vm.my_minion_mana.unwrap_or(0),
                vm.opp_minion_mana.unwrap_or(0),
            )
        },
        flags: |vm| (vm.my_minion_mana_synergy, vm.opp_minion_mana_synergy),
    });
}

/// 英雄技能次数：玩家标签 `NUM_TIMES_HERO_POWER_USED_THIS_GAME`（我方 2、对手 1）；明根捕食花 `EDR_477` 才拉起。
#[test]
fn hero_power_shows_only_with_glowroot_lure() {
    check(&Case {
        id: C::HeroPower,
        related: GLOWROOT_LURE,
        mine: "@2 NUM_TIMES_HERO_POWER_USED_THIS_GAME=2\n".to_owned(),
        opp: "@3 NUM_TIMES_HERO_POWER_USED_THIS_GAME=1\n".to_owned(),
        want_mine: "2",
        want_opp: "1",
        zero: "0",
        value: |vm| (vm.my_hero_power, vm.opp_hero_power),
        flags: |vm| (vm.my_hero_power_synergy, vm.opp_hero_power_synergy),
    });
}

/// 龙：从手牌打出龙随从记 1；卡扎库杉 `ONY_005` 才拉起。
#[test]
fn dragons_show_only_with_kazakusan() {
    check(&Case {
        id: C::Dragons,
        related: KAZAKUSAN,
        mine: play(110),
        opp: reveal(210, DRAGON_MINION.0, "M") + &play(210),
        want_mine: "1",
        want_opp: "1",
        zero: "0",
        value: |vm| (vm.my_dragons_played, vm.opp_dragons_played),
        flags: |vm| (vm.my_dragons_synergy, vm.opp_dragons_synergy),
    });
}

/// 法术学派：成功施放两个学派各一次（对手一个学派）；魔导师晨拥 `AV_200` 才拉起。
#[test]
fn schools_show_only_with_magister_dawngrasp() {
    check(&Case {
        id: C::Schools,
        related: MAGISTER_DAWNGRASP,
        mine: cast(120) + &cast(121),
        opp: reveal(220, FIRE_SPELL.0, "S") + &cast(220),
        want_mine: "FIRE×1 FROST×1",
        want_opp: "FIRE×1",
        zero: "0",
        value: |vm| {
            (
                vm.my_spell_schools.len() as i64,
                vm.opp_spell_schools.len() as i64,
            )
        },
        flags: |vm| (vm.my_schools_synergy, vm.opp_schools_synergy),
    });
}

/* ─────────────── 对照：友方随从阵亡照旧 ─────────────── */

/// 友方随从阵亡 `died` 不在这次门控里：没有相关卡时有阵亡就自动显示、0 不显示；星涌术 `EDR_941` 在牌表时 0 也显示。
#[test]
fn died_keeps_showing_on_value_alone() {
    let (mut t, mut p) = begun();
    assert_eq!(
        badge(&t, C::Died, CounterVis::Auto),
        (None, None),
        "没有阵亡、没有相关卡：不显示"
    );
    log(&mut t, &mut p, &format!("{}@100 z=GRAVEYARD\n", play(100)));
    let vm = t.counters_vm().expect("对局中");
    assert_eq!((vm.my_minions_died, vm.my_died_synergy), (1, None));
    assert_eq!(
        badge(&t, C::Died, CounterVis::Auto),
        (some("1 (1)"), None),
        "有阵亡就显示，不看相关卡"
    );

    let (mut t, _) = begun();
    import_my_deck(&mut t, &[(STARSURGE.1, 2), (PLAIN_MINION.1, 28)]);
    assert_eq!(
        badge(&t, C::Died, CounterVis::Auto),
        (some("0"), None),
        "牌表有星涌术：0 也显示"
    );
}
