//! H-119（RE: B1-3）：手牌来源池（`source: hand` + `mechanic: DEATHRATTLE`，剃刀野猪 `BAR_325` 一族）的两处 U-7 改法。
//!
//! (a) 拼装实体按有效半段合成机制：拼装随从的关键词全在前半（触发半段），前半来自哪张卡就按那张卡的
//!     印刷机制判，后半来源卡自己是亡语随从不算；半段判不出（捐献半段的 dbf 卡库里没有）→ 整块不出。
//! (b) 手牌实体挂着「已知会赋予亡语」的附魔（`deckAffect.json` `grantedMechanics`：骑士塔瑞萨 `DRG_235e`、
//!     装备瓦兰奈尔 `LOOT_500e`）→ 整块不出；表外附魔、挂在场上实体上的附魔、宿主离手都不影响。
//! 两处的「读不出」只在机制之外的条件没把实体排除时才让整块不出：7 费的实体进不了 ≤3 费的池，机制无关。
//!
//! 事件全部由场景行经解析器产生（`scenario::prepare_pool` / `pool_cards`，同 `hm-golden` 的 `pools` 表）；
//! 规则取仓库 `data/rules` 真表，卡库是合成的最小库（只给类型 / 费用 / 机制 / 种族 / dbf）。

use std::path::PathBuf;

use hm_core::cards_db::CardData;
use hm_core::rules::gen_pool::GenPoolSource;
use hm_core::rules::RuleSet;
use hm_core::test_support::scenario::{self, pool_cards, prepare_pool};
use hm_core::tracker::Tracker;

/// 山岭野熊 `AV_337`（嘲讽。亡语：…）与白鸽学徒 `TIME_037`（战吼：…）的 dbf，拼装半段标签按 dbf 指向捐献卡。
const BEAR: i64 = 70245;
const DOVE: i64 = 120547;
/// 卡库里没有的 dbf：半段判不出。
const MISSING: i64 = 424_242;

fn rules() -> RuleSet {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("data")
        .join("rules");
    let rules = RuleSet::load(&dir);
    assert!(
        rules.rule_data_issues().is_empty(),
        "{:?}",
        rules.rule_data_issues()
    );
    let razorboar = rules
        .gen_pool_of("BAR_325")
        .expect("genPool.json 缺 BAR_325");
    assert_eq!(razorboar.source, Some(GenPoolSource::Hand));
    assert_eq!(razorboar.mechanic.as_deref(), Some("DEATHRATTLE"));
    assert_eq!(razorboar.max_cost, Some(3));
    assert!(rules
        .deck_affect()
        .grants_mechanic("DRG_235e", "DEATHRATTLE"));
    assert!(rules
        .deck_affect()
        .grants_mechanic("LOOT_500e", "DEATHRATTLE"));
    rules
}

fn card(
    id: &str,
    dbf: i64,
    card_type: &str,
    cost: i64,
    mechanics: &[&str],
    races: &[&str],
) -> CardData {
    let mut card = scenario::card(id, dbf, card_type);
    card.cost = cost;
    card.attack = Some(2);
    card.health = Some(2);
    if !mechanics.is_empty() {
        card.mechanics = Some(mechanics.iter().map(|m| (*m).to_owned()).collect());
    }
    if !races.is_empty() {
        card.races = Some(races.iter().map(|r| (*r).to_owned()).collect());
    }
    card
}

fn cards() -> Vec<CardData> {
    vec![
        // 查询卡：剃刀野猪（≤3 费亡语随从）、暗语龙（手牌里的龙，不看机制）、肯瑞托法师（对手手牌奥秘减费，联动表）
        card("BAR_325", 63163, "MINION", 2, &["DEATHRATTLE"], &["BEAST"]),
        card("TRL_328", 51771, "MINION", 2, &["BATTLECRY"], &[]),
        card("EX1_612", 749, "MINION", 3, &["BATTLECRY"], &[]),
        // 手里的牌
        card("EX1_096", 559, "MINION", 2, &["DEATHRATTLE"], &[]),
        card("TIME_037", DOVE, "MINION", 3, &["BATTLECRY"], &[]),
        card(
            "AV_337",
            BEAR,
            "MINION",
            7,
            &["TAUNT", "DEATHRATTLE"],
            &["BEAST"],
        ),
        card("BRM_004", 2288, "MINION", 1, &["BATTLECRY"], &["DRAGON"]),
        card("EX1_287", 113, "SPELL", 3, &["SECRET"], &[]),
        // 附魔：两张在 grantedMechanics 表里，神圣之灵 `CS2_236e` 不在
        card("DRG_235e", 55073, "ENCHANTMENT", 0, &[], &[]),
        card("LOOT_500e", 46262, "ENCHANTMENT", 0, &[], &[]),
        card("CS2_236e", 1363, "ENCHANTMENT", 0, &[], &[]),
    ]
}

fn tracker() -> Tracker {
    scenario::empty(cards()).with_rules(Box::new(rules()))
}

/// 一张手牌实体的场景行（`prepare_pool` 的 `log` 用 `;` 分行）。
fn held(eid: i64, id: &str, side: i64, cost: i64) -> String {
    format!("+{eid} {id};:t=M;:p={side};:z=HAND;:COST={cost}")
}

/// 带拼装半段标签的手牌实体：`first` / `second` 是 0（保留自己那半）、1（候选项的另一半）或捐献卡 dbf。
fn assembled(eid: i64, id: &str, side: i64, cost: i64, first: i64, second: i64) -> String {
    format!(
        "{};:CRAFTABLE_FIRST_HALF_DBID={first};:CRAFTABLE_SECOND_HALF_DBID={second}",
        held(eid, id, side, cost)
    )
}

/// 一个场上随从。
fn in_play(eid: i64, id: &str, side: i64) -> String {
    format!("+{eid} {id};:t=M;:p={side};:z=PLAY")
}

/// 挂到 `host` 上的附魔实体。
fn attached(eid: i64, id: &str, side: i64, host: i64) -> String {
    format!("+{eid} {id};:t=ENCHANTMENT;:p={side};:z=PLAY;:ATTACHED={host}")
}

/// 池里的卡号（排序）；`None` = 整块不出。
fn pool(t: &Tracker, query: &str) -> Option<Vec<String>> {
    pool_cards(t, query).map(|cards| {
        let mut ids: Vec<String> = cards.into_iter().map(|c| c.card_id).collect();
        ids.sort();
        ids
    })
}

fn want(ids: &str) -> Option<Vec<String>> {
    (ids != "?").then(|| {
        let mut ids: Vec<String> = ids.split_whitespace().map(str::to_owned).collect();
        ids.sort();
        ids
    })
}

/// (a) 用例 ①②③：机制来自前半的拼装随从进池；后半来源卡的亡语不算；印刷亡语随从被战吼前半顶掉也不算；
/// 半段判不出整块不出（但费用已把它排除时不影响）；候选项（另一半是哨兵 1）与普通随从照印刷。
/// 手里始终另有一张印刷亡语的战利品贮藏者。
#[test]
fn assembled_hand_minions_follow_their_trigger_half() {
    let cases: [(&str, String, &str); 8] = [
        (
            "trigger half from the bear",
            assembled(101, "TIME_037", 1, 3, BEAR, 0),
            "EX1_096 TIME_037",
        ),
        (
            "only the effect half from the bear",
            assembled(101, "TIME_037", 1, 3, 0, BEAR),
            "EX1_096",
        ),
        (
            "printed deathrattle replaced by a battlecry trigger",
            assembled(101, "AV_337", 1, 3, DOVE, 0),
            "EX1_096",
        ),
        (
            "trigger half unknown to the card db",
            assembled(101, "TIME_037", 1, 3, MISSING, 0),
            "?",
        ),
        (
            "effect half unknown to the card db",
            assembled(101, "TIME_037", 1, 3, BEAR, MISSING),
            "?",
        ),
        (
            "unknown half on a minion the cost cap already excludes",
            assembled(101, "TIME_037", 1, 7, MISSING, 0),
            "EX1_096",
        ),
        (
            "an offered choice is not an assembled minion",
            assembled(101, "TIME_037", 1, 3, 1, BEAR),
            "EX1_096",
        ),
        (
            "plain minion stays printed",
            held(101, "TIME_037", 1, 3),
            "EX1_096",
        ),
    ];
    for (name, log, expected) in cases {
        let mut t = tracker();
        prepare_pool(&mut t, "H1", "EX1_096:2:2", Some(&log));
        assert_eq!(pool(&t, "BAR_325"), want(expected), "{name}");
    }
}

/// (a) 不判机制的手牌池不受半段影响：暗语龙只看种族，半段判不出的拼装实体照旧按自己的印刷卡参与。
#[test]
fn pools_without_a_mechanic_condition_ignore_the_halves() {
    let mut t = tracker();
    let log = format!(
        "{};{}",
        held(101, "BRM_004", 1, 1),
        assembled(102, "TIME_037", 1, 3, MISSING, 0)
    );
    prepare_pool(&mut t, "H1", "EX1_096:2:2", Some(&log));
    assert_eq!(pool(&t, "TRL_328"), want("BRM_004"));
    assert_eq!(pool(&t, "BAR_325"), None, "同一手牌对亡语池仍是整块不出");
}

/// (b) 手牌里的龙挂着 `DRG_235e`（或随从挂着 `LOOT_500e`）→ 剃刀野猪的手牌池整块不出；表外附魔不影响；
/// 挂在场上实体上的附魔不影响；费用已排除的宿主不影响；暗语龙那类不判机制的手牌池不影响。
#[test]
fn a_deathrattle_granting_enchantment_hides_the_hand_pool() {
    let baseline = format!(
        "{};{}",
        held(101, "BRM_004", 1, 1),
        in_play(300, "AV_337", 1)
    );
    let cases: [(&str, String, &str); 6] = [
        ("no enchantment", baseline.clone(), "EX1_096"),
        (
            "Rider Talritha on a dragon the cost cap already excludes",
            format!(
                "{};{}",
                held(101, "BRM_004", 1, 7),
                attached(200, "DRG_235e", 1, 101)
            ),
            "EX1_096",
        ),
        (
            "Rider Talritha on the dragon",
            format!("{baseline};{}", attached(200, "DRG_235e", 1, 101)),
            "?",
        ),
        (
            "Wielding Val'anyr on the dragon",
            format!("{baseline};{}", attached(200, "LOOT_500e", 1, 101)),
            "?",
        ),
        (
            "an unregistered enchantment on the dragon",
            format!("{baseline};{}", attached(200, "CS2_236e", 1, 101)),
            "EX1_096",
        ),
        (
            "Rider Talritha on a minion in play",
            format!("{baseline};{}", attached(200, "DRG_235e", 1, 300)),
            "EX1_096",
        ),
    ];
    for (name, log, expected) in cases {
        let mut t = tracker();
        prepare_pool(&mut t, "H1", "EX1_096:2:2", Some(&log));
        assert_eq!(pool(&t, "BAR_325"), want(expected), "{name}");
        assert_eq!(
            pool(&t, "TRL_328"),
            want("BRM_004"),
            "{name}：不判机制的池照常"
        );
    }
}

/// (b) 宿主离手（打出）后附魔跟到场上，手牌池恢复；附魔进墓地（被移除）同样恢复。
#[test]
fn the_pool_returns_once_the_enchanted_card_leaves_the_hand() {
    let log = format!(
        "{};{}",
        held(101, "BRM_004", 1, 1),
        attached(200, "DRG_235e", 1, 101)
    );
    for (name, exit) in [
        ("played", "@101 z=PLAY"),
        ("enchantment removed", "@200 z=GRAVEYARD"),
    ] {
        let mut t = tracker();
        prepare_pool(&mut t, "H1", "EX1_096:2:2", Some(&format!("{log};{exit}")));
        assert_eq!(pool(&t, "BAR_325"), want("EX1_096"), "{name}");
    }
}

/// (b) 对手侧同样：对手手里已知身份的龙挂着 `DRG_235e` 时，对手视角的剃刀野猪池整块不出。
#[test]
fn the_opponent_side_hides_too() {
    for (name, extra, expected) in [
        ("no enchantment", String::new(), "EX1_096"),
        (
            "Rider Talritha on the opponent's dragon",
            format!(";{}", attached(200, "DRG_235e", 2, 101)),
            "?",
        ),
    ] {
        let mut t = tracker();
        let log = format!("{}{extra}", held(101, "BRM_004", 2, 1));
        prepare_pool(&mut t, "H2", "EX1_096:2:2", Some(&log));
        assert_eq!(pool(&t, "^BAR_325"), want(expected), "{name}");
    }
}

/// 对手手牌联动（肯瑞托法师 `EX1_612`：手牌里的奥秘减费）走同一个手牌池：对手手里有半段判不出的拼装实体时整块不出。
#[test]
fn the_opponent_hand_affect_list_hides_on_an_unreadable_half() {
    for (name, extra, expected) in [
        ("readable hand", String::new(), "EX1_287"),
        (
            "unreadable assembled half",
            format!(";{}", assembled(102, "TIME_037", 2, 3, MISSING, 0)),
            "?",
        ),
    ] {
        let mut t = tracker();
        let log = format!("+101 EX1_287;:t=S;:p=2;:z=HAND{extra}");
        prepare_pool(&mut t, "H2", "", Some(&log));
        assert_eq!(pool(&t, "^EX1_612"), want(expected), "{name}");
    }
}
