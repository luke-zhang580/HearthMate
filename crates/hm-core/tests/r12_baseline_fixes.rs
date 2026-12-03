//! 基线审阅修正的场景用例：
//!
//! * 战吼专属的状态费用 / 相对费用池（`battlecryOnly: true`）只认还在手里的来源实体；
//!   来源在场 / 阵亡后战吼已结算，不再按当前状态重算。亡语 / 持续效果会再读状态的牌不受影响。
//! * 过去来源奥秘的「创建者附魔 → 源卡」表从 `tracker/secrets.rs` 进 `secrets.json`
//!   的 `creatorEnchantments`，经规则表登记与夹具校验；这里核对解析器产生的 CREATOR 仍走到过去来源的池。
//!
//! 对手侧过滤器转换穷尽解构的映射锁在 `tracker/related.rs` 的单测里；手牌来源池（`source: hand`）的场景用例在
//! `r12_hand_pool_assembled.rs`。
//!
//! 事件一律由场景行 → 解析器产生（`prepare_pool` / `run!`），规则表用仓库真表，卡库用最小替身。

use hm_core::cards_db::CardData;
use hm_core::log::power::PowerLogParser;
use hm_core::rules::RuleSet;
use hm_core::test_support::scenario::{header, pool_cards, prepare_pool, reset, run, send};
use hm_core::test_support::{MapCardsDb, SecretPoolRule};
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

fn card(id: &str, dbf: i64, cost: i64, card_type: &str) -> CardData {
    CardData {
        name: id.into(),
        cost,
        card_class: Some("NEUTRAL".into()),
        ..hm_core::test_support::scenario::card(id, dbf, card_type)
    }
}

fn beast(id: &str, dbf: i64, cost: i64) -> CardData {
    CardData {
        races: Some(vec!["BEAST".into()]),
        ..card(id, dbf, cost, "MINION")
    }
}

/// 查询卡 + 0～6 费的候选随从（6 费另有两只野兽给刺牙）+ 一张 4 费法术。
fn pool_tracker() -> Tracker {
    let mut cards = vec![
        card("BOT_256", 901, 3, "MINION"),
        card("GVG_108", 902, 4, "MINION"),
        beast("WW_814", 903, 4),
        card("JAIL_122", 904, 5, "MINION"),
        card("LOOT_519", 905, 5, "MINION"),
        card("CS2_029", 906, 4, "SPELL"),
        card("CS2_200", 907, 6, "MINION"),
        card("HERO_01", 908, 0, "HERO"),
        beast("B2", 802, 2),
        beast("B6A", 806, 6),
        beast("B6B", 807, 6),
    ];
    cards.extend((0..=6).map(|cost| card(&format!("M{cost}"), 700 + cost, cost, "MINION")));
    let db = MapCardsDb {
        alias_lookup: true,
        class_lookup: true,
        gen_pool: true,
        ..MapCardsDb::from_cards(cards)
    };
    Tracker::new(Box::new(db)).with_rules(Box::new(repo_rules()))
}

/// 候选池的费用集合（去重、升序）；`None` = 不出。
fn costs(t: &Tracker, query: &str) -> Option<Vec<i64>> {
    let mut costs: Vec<i64> = pool_cards(t, query)?.into_iter().map(|c| c.cost).collect();
    costs.sort_unstable();
    costs.dedup();
    Some(costs)
}

/// 星术师 `BOT_256`（战吼：召唤费用 = 手牌数的随从）：在手按“打出后”的手牌数预览；进场后战吼已结算，不再按当前手牌数重算。
#[test]
fn battlecry_hand_size_pool_hides_once_the_source_left_the_hand() {
    let mut t = pool_tracker();
    prepare_pool(&mut t, "H1", "BOT_256 CS2_029 CS2_029", None);
    assert_eq!(
        costs(&t, "BOT_256#100"),
        Some(vec![2]),
        "手里三张，打出后剩两张"
    );
    for (mode, query) in [("H1", "BOT_256#100"), ("H2", "^BOT_256#100")] {
        prepare_pool(&mut t, mode, "BOT_256 CS2_029 CS2_029 CS2_029", None);
        let pool = pool_cards(&t, query).expect("打出后剩三张时的召唤候选");
        assert_eq!(
            pool.iter()
                .map(|card| card.card_id.as_str())
                .collect::<Vec<_>>(),
            ["M3"],
            "保留同费用候选并排除随机召唤的来源牌"
        );
    }
    prepare_pool(&mut t, "H1", "BOT_256 CS2_029 CS2_029", Some("@100 z=PLAY"));
    assert_eq!(costs(&t, "BOT_256#100"), None, "进场后不按当前手牌数重算");
    prepare_pool(&mut t, "B1", "BOT_256 CS2_029", None);
    assert_eq!(costs(&t, "BOT_256#100"), None, "直接在场的来源同样不出");
}

/// 侏儒变形师 `GVG_108`（战吼：友方随从变形成同费随从）：在手按场上友方随从预览；在场 / 阵亡后不出。
#[test]
fn battlecry_relative_cost_pool_only_previews_for_a_held_source() {
    let mut t = pool_tracker();
    prepare_pool(&mut t, "H1", "GVG_108:4 CS2_200:2", Some("@101 z=PLAY"));
    assert_eq!(costs(&t, "GVG_108#100"), Some(vec![2]), "在手：同伴 2 费");
    prepare_pool(&mut t, "B1", "GVG_108:4 CS2_200:2", None);
    assert_eq!(costs(&t, "GVG_108#100"), None, "在场：战吼已结算");
    prepare_pool(
        &mut t,
        "B1",
        "GVG_108:4 CS2_200:2",
        Some("@100 z=GRAVEYARD"),
    );
    assert_eq!(costs(&t, "GVG_108#100"), None, "阵亡：同样不出");
}

/// 会再读状态的牌不受影响：刺牙 `WW_814`（战吼 + 亡语，`battlecryOnly: false`）在场仍按当前攻击；
/// 米尔牢斯 `JAIL_122`（战吼开启本局持续效果）在场仍按手牌法术费用；地塑师伊普 `LOOT_519`（回合结束触发，非战吼）仍按护甲。
#[test]
fn sources_that_reread_state_in_play_keep_their_pools() {
    let mut t = pool_tracker();
    prepare_pool(&mut t, "B1", "WW_814:4:6", None);
    assert_eq!(
        costs(&t, "WW_814#100"),
        Some(vec![6]),
        "亡语按当前攻击 6 召唤野兽"
    );
    prepare_pool(&mut t, "H1", "JAIL_122 CS2_029", Some("@100 z=PLAY"));
    assert_eq!(
        costs(&t, "JAIL_122#100"),
        Some(vec![4]),
        "手里的 4 费法术 → 4 费随从"
    );
    prepare_pool(
        &mut t,
        "B1",
        "LOOT_519 HERO_01",
        Some("@2 HERO_ENTITY=101;@101 ARMOR=3"),
    );
    assert_eq!(costs(&t, "LOOT_519#100"), Some(vec![3]), "回合结束按护甲 3");
}

/// `creatorEnchantments`：附魔 id → 源卡；先精确再剥前缀；不在表里的原样返回。
#[test]
fn creator_enchantment_table_maps_to_the_past_pool_sources() {
    // 表在 `secrets.json` 的 `pastSecretEnchantments`，查询剥系列前缀；表外 id 查不到（调用方原样用创建者）
    let rules = repo_rules();
    let s = rules.secrets();
    for (enchantment, source) in [
        ("NX2_001e", "NX2_001"),
        ("WON_040e", "WON_040"),
        ("TIME_861e1", "TIME_861"),
        ("CORE_WON_040e", "WON_040"),
    ] {
        assert_eq!(s.past_secret_source(enchantment), Some(source));
    }
    assert_eq!(s.past_secret_source("WON_040"), None);
    assert_eq!(s.past_secret_source("XX_000e"), None);
}

fn secret(id: &str, dbf_id: i64, class: &str) -> CardData {
    CardData {
        mechanics: Some(vec!["SECRET".into()]),
        card_class: Some(class.into()),
        set: Some("CORE".into()),
        ..card(id, dbf_id, 1, "SPELL")
    }
}

/// 对手两个法师奥秘：实体 50 的 CREATOR 是附魔 `creator`，实体 51 没有创建者。
fn opp_secrets_created_by(creator: &str) -> Tracker {
    let db = MapCardsDb {
        secrets_by_mechanic: SecretPoolRule::ByClassAndFormat {
            standard_sets: vec!["CORE".into()],
            arena_sets: vec!["CORE".into()],
        },
        alias_lookup: true,
        ..MapCardsDb::from_cards([
            secret("EX1_287", 1, "MAGE"),
            secret("EX1_289", 2, "MAGE"),
            secret("EX1_610", 3, "HUNTER"),
        ])
    };
    let mut t = Tracker::new(Box::new(db)).with_rules(Box::new(repo_rules()));
    reset(&mut t);
    let mut p = PowerLogParser::new();
    send!(t; &header(&mut p));
    run!(p, t, 1; = "@1 STEP=MAIN_READY
+40 {creator}
:t=ENCHANTMENT
:p=2
:z=SETASIDE
+50
:t=S
:p=2
:z=SECRET
:CLASS=4
:CREATOR=40
+51
:t=S
:p=2
:z=SECRET
:CLASS=4
@1 TURN=3");
    t
}

/// 解析器把 CREATOR 解成附魔 id；查表换成 `WON_040` 后走过去来源的池——替身卡库给不出过去系列，该格子按
/// 「未解析」处理（`possible_count` 为 `None`），另一格的职业池照常。不在表里的附魔仍按职业池解析。
#[test]
fn past_source_creator_enchantment_still_reaches_the_past_pool_from_the_table() {
    let t = opp_secrets_created_by("WON_040e");
    assert_eq!(
        t.cs.secret_creators.get(&50).map(String::as_str),
        Some("WON_040e"),
        "CREATOR 由解析器解成附魔 id"
    );
    let vm = t.secrets_vm().expect("有在场奥秘");
    let candidates: Vec<_> = vm
        .candidates
        .iter()
        .map(|c| (c.card_id.as_str(), c.possible))
        .collect();
    assert_eq!(candidates, [("EX1_287", true), ("EX1_289", true)]);
    assert_eq!(vm.possible_count, None, "过去来源的格子在替身卡库上未解析");

    let t = opp_secrets_created_by("XX_000e");
    let vm = t.secrets_vm().expect("有在场奥秘");
    assert_eq!(
        vm.possible_count,
        Some(2),
        "表外附魔不走过去来源，两格都按职业池解析"
    );
}
