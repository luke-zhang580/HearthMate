//! U-7：手牌机制池对拼装半段与赋予机制附魔的未知处理。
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

use hm_contract::types::MatchSide;
use hm_core::cards_db::CardData;
use hm_core::rules::gen_pool::GenPoolSource;
use hm_core::rules::RuleSet;
use hm_core::test_support::scenario::{self, ctx, pool_cards, prepare_pool};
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

/// 负的半段值（解析器把 `-1` 原样传来；实时路径对负半段整条拒收）在日志路径原样存进 `cs.assembled`，
/// 由 `Half::of` 标成非法，每个消费方都按「拿不准就不给」处理：手牌池整块不出、拼装文字不取、
/// 半段关系不借印刷卡；另一半合法的 dbf 照常解析；数值写法的标签（`4572`）同样；
/// 之后合法的更新覆盖掉负值即恢复正常。
#[test]
fn negative_half_values_are_invalid_everywhere() {
    let first = |value: i64| {
        format!(
            "{};:CRAFTABLE_FIRST_HALF_DBID={value}",
            held(101, "AV_337", 1, 3)
        )
    };
    /// 名字、实体 101 的卡、场景行、`cs.assembled[101]`、亡语手牌池、半段关系里出现的（半段, 来源卡）。
    type Case = (
        &'static str,
        &'static str,
        String,
        Option<[i64; 2]>,
        &'static str,
        &'static [(u8, &'static str)],
    );
    let cases: [Case; 6] = [
        (
            "negative first half only",
            "AV_337",
            first(-1),
            Some([-1, 0]),
            "?",
            &[],
        ),
        (
            "negative first half by numeric tag",
            "AV_337",
            format!("{};:4572=-1", held(101, "AV_337", 1, 3)),
            Some([-1, 0]),
            "?",
            &[],
        ),
        (
            "negative first half next to a valid effect half",
            "AV_337",
            assembled(101, "AV_337", 1, 3, -1, DOVE),
            Some([-1, DOVE]),
            "?",
            &[(2, "TIME_037")],
        ),
        (
            "negative effect half next to a valid trigger half",
            "AV_337",
            assembled(101, "AV_337", 1, 3, DOVE, -1),
            Some([DOVE, -1]),
            "?",
            &[],
        ),
        (
            "negative halves overwritten by valid ones",
            "AV_337",
            format!(
                "{};@101 CRAFTABLE_FIRST_HALF_DBID={DOVE};@101 CRAFTABLE_SECOND_HALF_DBID=0",
                assembled(101, "AV_337", 1, 3, -1, -7)
            ),
            Some([DOVE, 0]),
            "EX1_096",
            &[],
        ),
        (
            "valid halves overwritten by a negative one",
            "TIME_037",
            format!(
                "{};@101 CRAFTABLE_SECOND_HALF_DBID=-1",
                assembled(101, "TIME_037", 1, 3, BEAR, 0)
            ),
            Some([BEAR, -1]),
            "?",
            &[],
        ),
    ];
    for (name, card_id, log, halves, expected, parts) in cases {
        let mut t = tracker();
        prepare_pool(&mut t, "H1", "EX1_096:2:2", Some(&log));
        assert_eq!(t.cs.assembled.get(&101).copied(), halves, "{name}");
        assert_eq!(pool(&t, "BAR_325"), want(expected), "{name}");
        let detail = t.card_related_context(card_id, Some(&ctx(MatchSide::Me, Some(101))));
        let all_valid = halves.is_some_and(|h| h.iter().all(|n| *n >= 0));
        assert_eq!(
            detail.assemble.is_some(),
            all_valid,
            "{name}：拼装文字只在两半都合法时才有"
        );
        let got: Vec<(u8, String)> = detail
            .dynamic_parts
            .as_deref()
            .expect("拼装实体的详情走拼装关系")
            .iter()
            .map(|p| (p.half, p.source.card_id.clone()))
            .collect();
        let want_parts: Vec<(u8, String)> = parts
            .iter()
            .map(|(half, id)| (*half, (*id).to_owned()))
            .collect();
        assert_eq!(got, want_parts, "{name}");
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

/// 悬停对手「已打出」列表中的拼装随从行（`query.entity_id == None`）时，应通过最近打出实体 `effect_entity`
/// 还原双半段文本与 `dynamic_parts`，而不是回退成未拼装印刷卡。
#[test]
fn opp_played_assembled_row_resolves_text_and_parts_without_query_entity() {
    let mut t = tracker();
    let log = format!(
        "{};>PLAY 101 0;@101 z=PLAY;.",
        assembled(101, "AV_337", 2, 3, 0, DOVE)
    );
    prepare_pool(&mut t, "H2", "EX1_096:2:2", Some(&log));
    let detail = t.card_related_context("AV_337", Some(&ctx(MatchSide::Opp, None)));
    assert!(
        detail.assemble.is_some(),
        "对手已打出拼装行无 query.entity_id 也应解析双半段文本"
    );
    let parts: Vec<(u8, &str)> = detail
        .dynamic_parts
        .as_deref()
        .expect("对手已打出拼装行应解析 dynamic_parts")
        .iter()
        .map(|p| (p.half, p.source.card_id.as_str()))
        .collect();
    assert_eq!(parts, vec![(2, "TIME_037")]);
}
