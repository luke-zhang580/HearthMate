//! 第十二轮 L21（RE: G1-L1b-2 / H 01:21 (b)）：米米尔隆 `BE_588`「战吼：如果你控制着机械，发现一张完美的针对牌」
//! 的候选名单按发现的通用口径「本方职业 + 中立」裁剪。
//!
//! `data/rules/genPool.json` 手写段 `BE_588.ids` 是 Firestone `discover-offerings` **全体玩家合并**的观测名单，
//! 各职业的牌混在一起；Firestone 19.3.2 `mimiron.ts` 展示前再过 `canBeDiscoveredByClass(当前职业)`。规则表上
//! 对应的开关是 `playerClassOrNeutral: true`：精确 id 集也逐张按职业筛，本方职业拿不准时整块不出（U-7）。
//!
//! 规则表用仓库真表，卡库用最小替身：从名单里挑几张真卡号（职业按 HSJSON 256589），再放一张名单外的中立科技牌；
//! 断言的是「这条规则在这些职业的牌上选中哪些」，不是生产卡库的实际张数。

use hm_core::cards_db::CardData;
use hm_core::rules::RuleSet;
use hm_core::test_support::scenario::{self, pool_cards};
use hm_core::test_support::MapCardsDb;
use hm_core::tracker::Tracker;
use std::path::PathBuf;

fn repo_rules() -> RuleSet {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("data")
        .join("rules");
    let rules = RuleSet::load(&dir);
    assert!(
        rules.rule_data_issues().is_empty(),
        "仓库规则表应当干净：{:?}",
        rules.rule_data_issues()
    );
    rules
}

fn card(id: &str, dbf: i64, cost: i64, card_type: &str, klass: &str) -> CardData {
    CardData {
        id: id.into(),
        dbf_id: dbf,
        name: id.into(),
        cost,
        card_type: Some(card_type.into()),
        card_class: Some(klass.into()),
        collectible: true,
        ..CardData::default()
    }
}

/// 名单里的中立牌：精神控制技师 / 蒸汽清洁器 / 铁喙猫头鹰。
const NEUTRAL_IN_LIST: [&str; 3] = ["EX1_085", "REV_946", "CS2_203"];
/// 名单里的法师牌：线圈携载机、紫罗兰魔翼鸦（核心系列卡号，精确 id 命中）。
const MAGE_IN_LIST: [&str; 2] = ["BE_150", "CORE_DRG_107"];
/// 名单里的牧师牌：卡洛夫、暗影升腾者、焚火飞升。
const PRIEST_IN_LIST: [&str; 3] = ["JAIL_448", "CORE_ICC_210", "FIR_916"];
/// 名单里的战士牌：机甲爆王、屠灭。
const WARRIOR_IN_LIST: [&str; 2] = ["CORE_WW_329", "CATA_581"];
/// 名单里的猎人牌（米米尔隆自己的职业）：照明弹、坦克战团。
const HUNTER_IN_LIST: [&str; 2] = ["EX1_544", "BE_550"];
/// 名单里的双职业牌：永时火焰箭（法师 / 牧师）。
const DUAL_IN_LIST: &str = "END_025";
/// 名单外的中立科技牌：警报机器人。
const NEUTRAL_OUTSIDE: &str = "EX1_006";

fn cards() -> Vec<CardData> {
    let mut dual = card(DUAL_IN_LIST, 1300, 3, "SPELL", "MAGE");
    dual.classes = Some(vec!["MAGE".into(), "PRIEST".into()]);
    vec![
        card("HERO_08", 637, 0, "HERO", "MAGE"),
        card("HERO_09", 813, 0, "HERO", "PRIEST"),
        card("HERO_01", 7, 0, "HERO", "WARRIOR"),
        // 查询卡本尊：猎人随从，不在自己的名单里
        card("BE_588", 1004, 5, "MINION", "HUNTER"),
        card(NEUTRAL_IN_LIST[0], 1101, 3, "MINION", "NEUTRAL"),
        card(NEUTRAL_IN_LIST[1], 1102, 5, "MINION", "NEUTRAL"),
        card(NEUTRAL_IN_LIST[2], 1103, 3, "MINION", "NEUTRAL"),
        card(MAGE_IN_LIST[0], 1201, 3, "MINION", "MAGE"),
        card(MAGE_IN_LIST[1], 1202, 2, "MINION", "MAGE"),
        card(PRIEST_IN_LIST[0], 1007, 5, "MINION", "PRIEST"),
        card(PRIEST_IN_LIST[1], 1211, 2, "MINION", "PRIEST"),
        card(PRIEST_IN_LIST[2], 1212, 1, "SPELL", "PRIEST"),
        card(WARRIOR_IN_LIST[0], 1221, 4, "MINION", "WARRIOR"),
        card(WARRIOR_IN_LIST[1], 1222, 2, "SPELL", "WARRIOR"),
        card(HUNTER_IN_LIST[0], 1231, 1, "SPELL", "HUNTER"),
        card(HUNTER_IN_LIST[1], 1232, 4, "MINION", "HUNTER"),
        dual,
        card(NEUTRAL_OUTSIDE, 1401, 3, "MINION", "NEUTRAL"),
        // 对照用的另一条精确 id 规则（探员摩洛克·福尔摩斯 → 幸运币）：没写职业开关，不看职业
        card("JAIL_851", 1008, 3, "MINION", "NEUTRAL"),
        CardData {
            collectible: false,
            ..card("GAME_005", 1501, 0, "SPELL", "NEUTRAL")
        },
    ]
}

/// 本地玩家（1 号）用 `local_hero` 的英雄；`None` = 英雄还没解析出来（职业未知）。对手（2 号）固定牧师。
fn tracker(local_hero: Option<&str>) -> Tracker {
    let db = MapCardsDb {
        alias_lookup: true,
        class_lookup: true,
        gen_pool: true,
        ..MapCardsDb::from_cards(cards())
    };
    let mut t = Tracker::new(Box::new(db)).with_rules(Box::new(repo_rules()));
    scenario::reset(&mut t);
    if let Some(hero) = local_hero {
        t.cs.heroes.insert(1, hero.into());
    }
    t.cs.heroes.insert(2, "HERO_09".into());
    t
}

fn ids(t: &Tracker, query: &str) -> Option<Vec<String>> {
    pool_cards(t, query).map(|cards| {
        let mut ids: Vec<String> = cards.into_iter().map(|c| c.card_id).collect();
        ids.sort();
        ids
    })
}

fn want<'a>(groups: &[&'a [&'a str]]) -> Option<Vec<String>> {
    let mut v: Vec<String> = groups
        .iter()
        .flat_map(|g| g.iter().map(|s| (*s).to_owned()))
        .collect();
    v.sort();
    Some(v)
}

/// 法师局：中立照出、本职业（法师）照出、双职业牌按 `classes` 含法师也出；牧师 / 战士牌不出，
/// 米米尔隆自己职业（猎人）的牌也不出（本职业池非空，不走来源卡职业回退），名单外的科技牌不出。
/// 同一条规则在对手（牧师）那一侧按对手职业裁：牧师 + 中立。
#[test]
fn mage_game_lists_only_mage_and_neutral_candidates() {
    let t = tracker(Some("HERO_08"));
    assert_eq!(
        ids(&t, "BE_588"),
        want(&[&NEUTRAL_IN_LIST, &MAGE_IN_LIST, &[DUAL_IN_LIST]])
    );
    let listed = ids(&t, "BE_588").expect("法师局应出候选");
    for excluded in PRIEST_IN_LIST
        .iter()
        .chain(&WARRIOR_IN_LIST)
        .chain(&HUNTER_IN_LIST)
        .chain(&[NEUTRAL_OUTSIDE])
    {
        assert!(
            !listed.iter().any(|id| id == excluded),
            "法师局不该列 {excluded}：{listed:?}"
        );
    }
    assert_eq!(
        ids(&t, "^BE_588"),
        want(&[&NEUTRAL_IN_LIST, &PRIEST_IN_LIST, &[DUAL_IN_LIST]])
    );
}

/// 战士局：裁剪跟着本方英雄走——战士牌进、法师牌与法师 / 牧师双职业牌出，中立照旧。
#[test]
fn warrior_game_follows_the_local_hero_class() {
    let t = tracker(Some("HERO_01"));
    assert_eq!(
        ids(&t, "BE_588"),
        want(&[&NEUTRAL_IN_LIST, &WARRIOR_IN_LIST])
    );
}

/// 本方职业还没解析出来：整块不出（U-7，不把全名单当候选）；没写职业开关的精确 id 规则（摩洛克 → 幸运币）
/// 不看职业照常出；英雄一解析出来米米尔隆就出。
#[test]
fn unknown_local_class_hides_the_whole_block() {
    let mut t = tracker(None);
    assert_eq!(ids(&t, "BE_588"), None, "职业未知不猜");
    assert_eq!(ids(&t, "JAIL_851"), want(&[&["GAME_005"]]));
    t.cs.heroes.insert(1, "HERO_08".into());
    assert_eq!(
        ids(&t, "BE_588"),
        want(&[&NEUTRAL_IN_LIST, &MAGE_IN_LIST, &[DUAL_IN_LIST]])
    );
}
