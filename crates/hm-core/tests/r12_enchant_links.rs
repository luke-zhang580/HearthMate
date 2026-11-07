//! 第十二轮第 9 / 13 族（`card-support-questions.md` Q27）：饥饿古树 `EDR_494` 吃过的随从、
//! 霜之哀伤 `RLK_086` / `CORE_RLK_086` 杀过的随从——按宿主收集附魔（`EDR_494e` / `ICC_314t1e`），
//! 经 `TAG_SCRIPT_DATA_NUM_1` 反查被吃 / 被杀实体的卡号。解析器已转发 `ATTACHED` 与 `NUM_1`，
//! 本文件只测消费侧；全部事件由场景行经解析器产生。

use hm_core::cards_db::CardData;
use hm_core::events::PowerEvent;
use hm_core::log::power::PowerLogParser;
use hm_core::rules::RuleSet;
use hm_core::test_support::scenario::{dealt, header, lines};
use hm_core::test_support::MapCardsDb;
use hm_core::tracker::Tracker;
use hm_core::types::{DynamicRelatedKind, MatchSide};
use std::path::PathBuf;

fn card(id: &str, dbf_id: i64, card_type: &str) -> CardData {
    CardData {
        id: id.into(),
        dbf_id,
        name: format!("卡{id}"),
        cost: 4,
        card_type: Some(card_type.into()),
        collectible: true,
        ..CardData::default()
    }
}

fn tracker() -> Tracker {
    let rules = RuleSet::load(
        &PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("data")
            .join("rules"),
    );
    assert!(rules.rule_data_issues().is_empty());
    let db = MapCardsDb::from_cards([
        card("EDR_494", 494, "MINION"),
        card("EDR_494e", 4940, "ENCHANTMENT"),
        card("RLK_086", 86, "WEAPON"),
        card("CORE_RLK_086", 860, "WEAPON"),
        card("ICC_314t1e", 3141, "ENCHANTMENT"),
        card("MINION_A", 10, "MINION"),
        card("MINION_B", 11, "MINION"),
        card("MINION_C", 12, "MINION"),
    ]);
    Tracker::new(Box::new(db))
        .with_now(Box::new(|| 1_789_819_200_000))
        .with_rules(Box::new(rules))
}

/// 解析器开一局（本地 = 1、对手 = 2）：`deal` 的实体（`eid:card:controller:zone`）在开局发牌期建好，
/// 再接到第 3 回合（我方行动）。
fn begun(t: &mut Tracker, deal: &str) -> PowerLogParser {
    let mut p = PowerLogParser::new();
    t.feed_power_events(&header(&mut p), false, true);
    t.feed_power_events(
        &[PowerEvent::LocalPlayer {
            player_id: 1,
            name: Some("Me#1".into()),
        }],
        false,
        true,
    );
    log(
        t,
        &mut p,
        &(dealt(deal) + "@1 STEP=MAIN_READY\n@1 TURN=3\n@2 CURRENT_PLAYER=1"),
    );
    p
}

/// 定义块最后一行是续行时补一条 STEP，让解析器封口（与金标 `lines` 同口径）。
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
    t.feed_power_events(&lines(p, &close_def(text)), false, true);
}

/// 宿主 `host` 的一次触发块：被吃 / 被杀的 `victim` 进墓地（`reveal` 给出卡号时先 SHOW_ENTITY 揭示），
/// 随后附魔 `ench`（卡号 `ench_card`，控制者 `controller`）挂到宿主上，`TAG_SCRIPT_DATA_NUM_1` 指向 `victim`。
fn feed_block(
    host: i64,
    victim: i64,
    reveal: Option<&str>,
    ench: i64,
    ench_card: &str,
    controller: i64,
) -> String {
    let death = match reveal {
        Some(card) => format!("~{victim} {card}\n:t=M\n:z=GRAVEYARD\n"),
        None => format!("@{victim} z=GRAVEYARD\n"),
    };
    format!(
        ">TRIGGER {host} 0\n{death}+{ench} {ench_card}\n:t=ENCHANTMENT\n:p={controller}\n:z=PLAY\n\
         :ATTACHED={host}\n:TAG_SCRIPT_DATA_NUM_1={victim}\n."
    )
}

fn ids(t: &Tracker, card_id: &str, side: MatchSide, entity_id: Option<i64>) -> Option<Vec<String>> {
    let vm = t.dynamic_related_for(card_id, side, entity_id)?;
    assert_eq!(vm.kind, DynamicRelatedKind::Genpool);
    Some(vm.cards.into_iter().map(|c| c.card_id).collect())
}

fn want(list: &[&str]) -> Option<Vec<String>> {
    Some(list.iter().map(|id| (*id).to_owned()).collect())
}

/// 我方古树吃掉三张（牌库里的牌揭示后进墓地）：悬停该古树按附魔顺序列三张、同名不去重；
/// 另一棵没吃过的古树与不带实体的查询都不出。
#[test]
fn hungering_ancient_lists_eaten_minions_in_enchant_order() {
    let mut t = tracker();
    let mut p = begun(
        &mut t,
        "200:EDR_494:1:PLAY 201:EDR_494:1:PLAY 300::1:DECK 301::1:DECK 302::1:DECK",
    );
    log(
        &mut t,
        &mut p,
        &feed_block(200, 300, Some("MINION_B"), 900, "EDR_494e", 1),
    );
    assert_eq!(
        ids(&t, "EDR_494", MatchSide::Me, Some(200)),
        want(&["MINION_B"])
    );
    log(
        &mut t,
        &mut p,
        &feed_block(200, 301, Some("MINION_A"), 901, "EDR_494e", 1),
    );
    log(
        &mut t,
        &mut p,
        &feed_block(200, 302, Some("MINION_B"), 902, "EDR_494e", 1),
    );
    assert_eq!(
        ids(&t, "EDR_494", MatchSide::Me, Some(200)),
        want(&["MINION_B", "MINION_A", "MINION_B"]),
        "按附魔顺序、同名不去重"
    );
    assert!(
        ids(&t, "EDR_494", MatchSide::Me, Some(201)).is_none(),
        "另一棵古树没吃过东西，整块不出"
    );
    assert!(
        ids(&t, "EDR_494", MatchSide::Me, None).is_none(),
        "不带实体分不清哪一棵，不猜"
    );
}

/// 一件 `EDR_494e` 的 `NUM_1` 指向的实体反查不到卡号（没进过墓地 / 缺 `NUM_1`）时整块不出，
/// 不把其余几张当完整列表；那件附魔进墓地（如被沉默）后其余几张重新列出。
#[test]
fn hungering_ancient_hides_when_any_enchant_cannot_resolve() {
    let mut t = tracker();
    let mut p = begun(&mut t, "200:EDR_494:1:PLAY 300::1:DECK 301::1:DECK");
    log(
        &mut t,
        &mut p,
        &feed_block(200, 300, Some("MINION_A"), 900, "EDR_494e", 1),
    );
    assert_eq!(
        ids(&t, "EDR_494", MatchSide::Me, Some(200)),
        want(&["MINION_A"])
    );
    // 第二件附魔指向从未进过墓地的实体 777
    log(
        &mut t,
        &mut p,
        ">TRIGGER 200 0\n+901 EDR_494e\n:t=ENCHANTMENT\n:p=1\n:z=PLAY\n:ATTACHED=200\n\
         :TAG_SCRIPT_DATA_NUM_1=777\n.",
    );
    assert!(
        ids(&t, "EDR_494", MatchSide::Me, Some(200)).is_none(),
        "一件反查不到就不能把另一件当完整列表"
    );
    log(&mut t, &mut p, "@901 z=GRAVEYARD");
    assert_eq!(
        ids(&t, "EDR_494", MatchSide::Me, Some(200)),
        want(&["MINION_A"]),
        "反查不到的那件离场后恢复"
    );
    // 第三件附魔挂上了但没有 NUM_1
    log(
        &mut t,
        &mut p,
        ">TRIGGER 200 0\n+902 EDR_494e\n:t=ENCHANTMENT\n:p=1\n:z=PLAY\n:ATTACHED=200\n.",
    );
    assert!(
        ids(&t, "EDR_494", MatchSide::Me, Some(200)).is_none(),
        "缺 NUM_1 的附魔同样让整块不出"
    );
}

/// 我方霜之哀伤杀两只：悬停武器按附魔顺序列两只（`CORE_RLK_086` 同一张）；一件 `ICC_314t1e` 进墓地即不算，
/// 全部离场后整块不出。
#[test]
fn frostmourne_lists_kills_and_drops_detached_souls() {
    let mut t = tracker();
    let mut p = begun(
        &mut t,
        "400:RLK_086:1:PLAY 500:MINION_A:2:PLAY 501:MINION_B:2:PLAY",
    );
    log(
        &mut t,
        &mut p,
        &feed_block(400, 500, None, 910, "ICC_314t1e", 1),
    );
    log(
        &mut t,
        &mut p,
        &feed_block(400, 501, None, 911, "ICC_314t1e", 1),
    );
    assert_eq!(
        ids(&t, "RLK_086", MatchSide::Me, Some(400)),
        want(&["MINION_A", "MINION_B"])
    );
    assert_eq!(
        ids(&t, "CORE_RLK_086", MatchSide::Me, Some(400)),
        want(&["MINION_A", "MINION_B"]),
        "核心版同一把武器、同一件旧版附魔"
    );
    log(&mut t, &mut p, "@910 z=GRAVEYARD");
    assert_eq!(
        ids(&t, "RLK_086", MatchSide::Me, Some(400)),
        want(&["MINION_B"]),
        "附魔离场即不算"
    );
    log(&mut t, &mut p, "@911 z=GRAVEYARD");
    assert!(
        ids(&t, "RLK_086", MatchSide::Me, Some(400)).is_none(),
        "没有附魔在场就不出"
    );
}

/// 霜之哀伤只认 `ICC_314t1e`：别的附魔挂在武器上不算；别的宿主上的 `ICC_314t1e` 也不算。
#[test]
fn frostmourne_ignores_other_enchants_and_other_hosts() {
    let mut t = tracker();
    let mut p = begun(
        &mut t,
        "400:RLK_086:1:PLAY 401:RLK_086:1:PLAY 500:MINION_A:2:PLAY 501:MINION_B:2:PLAY \
         502:MINION_C:2:PLAY",
    );
    log(
        &mut t,
        &mut p,
        &feed_block(400, 500, None, 910, "ICC_314t1e", 1),
    );
    // 同一把武器上另一种附魔（即便带 NUM_1）不算
    log(
        &mut t,
        &mut p,
        &feed_block(400, 501, None, 920, "EDR_494e", 1),
    );
    // 另一把武器杀的不算到这把上
    log(
        &mut t,
        &mut p,
        &feed_block(401, 502, None, 930, "ICC_314t1e", 1),
    );
    assert_eq!(
        ids(&t, "RLK_086", MatchSide::Me, Some(400)),
        want(&["MINION_A"])
    );
    assert_eq!(
        ids(&t, "RLK_086", MatchSide::Me, Some(401)),
        want(&["MINION_C"])
    );
}

/// 对手侧同样可查：被吃的牌日志揭示了（SHOW_ENTITY 进墓地）就列；有一张没揭示（只有区移动、无卡号）
/// 反查不到，整块不出，不猜。
#[test]
fn opponent_side_lists_revealed_and_hides_unrevealed() {
    let mut t = tracker();
    let mut p = begun(&mut t, "200:EDR_494:2:PLAY 300::2:DECK 301::2:DECK");
    log(
        &mut t,
        &mut p,
        &feed_block(200, 300, Some("MINION_A"), 900, "EDR_494e", 2),
    );
    assert_eq!(
        ids(&t, "EDR_494", MatchSide::Opp, Some(200)),
        want(&["MINION_A"]),
        "对手被吃的牌揭示了就列"
    );
    log(
        &mut t,
        &mut p,
        &feed_block(200, 301, None, 901, "EDR_494e", 2),
    );
    assert!(
        ids(&t, "EDR_494", MatchSide::Opp, Some(200)).is_none(),
        "一张没揭示就整块不出"
    );
}

/// 对手霜之哀伤：被杀的是我方随从，区移动公开，两只都列。
#[test]
fn opponent_frostmourne_lists_my_dead_minions() {
    let mut t = tracker();
    let mut p = begun(
        &mut t,
        "400:RLK_086:2:PLAY 500:MINION_A:1:PLAY 501:MINION_C:1:PLAY",
    );
    log(
        &mut t,
        &mut p,
        &feed_block(400, 500, None, 910, "ICC_314t1e", 2),
    );
    log(
        &mut t,
        &mut p,
        &feed_block(400, 501, None, 911, "ICC_314t1e", 2),
    );
    assert_eq!(
        ids(&t, "RLK_086", MatchSide::Opp, Some(400)),
        want(&["MINION_A", "MINION_C"])
    );
}

/// 卡库里查不到的卡号同样算反查失败（D-57 预审 L4c-2）：被吃的那张揭示成替身卡库没有的 `MINION_X`，
/// 整块不出、不把另一张当完整列表；那件附魔进墓地后其余几张恢复。
#[test]
fn hungering_ancient_hides_when_a_linked_card_is_not_in_the_card_db() {
    let mut t = tracker();
    let mut p = begun(&mut t, "200:EDR_494:1:PLAY 300::1:DECK 301::1:DECK");
    log(
        &mut t,
        &mut p,
        &feed_block(200, 300, Some("MINION_A"), 900, "EDR_494e", 1),
    );
    log(
        &mut t,
        &mut p,
        &feed_block(200, 301, Some("MINION_X"), 901, "EDR_494e", 1),
    );
    assert_eq!(
        t.cs.grave_entity_cards.get(&301).map(String::as_str),
        Some("MINION_X"),
        "前置：实体 → 卡号反查得到，只是卡库没有这张"
    );
    assert!(
        ids(&t, "EDR_494", MatchSide::Me, Some(200)).is_none(),
        "卡库查不到的卡号：整块不出"
    );
    log(&mut t, &mut p, "@901 z=GRAVEYARD");
    assert_eq!(
        ids(&t, "EDR_494", MatchSide::Me, Some(200)),
        want(&["MINION_A"]),
        "那件附魔离场后其余恢复"
    );
}
