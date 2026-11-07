//! TD-E-109：tracker 里此前写死的卡号改从 `data/rules/*.json` 读。
//!
//! 每条迁移一条用例：带仓库规则表时行为与迁移前逐字相同；空表（`NoRules`）时一律「不知道」
//! （不认阿扎莉娜 / 不记永久效果 / 不拍快照 / 不给古神 4 项 / 不点亮协同），与其它规则表的
//! 降级口径一致。区移动一律经 [`PowerLogParser`] 产生。

use hm_core::cards_db::CardData;
use hm_core::events::PowerEvent;
use hm_core::log::power::PowerLogParser;
use hm_core::rules::RuleSet;
use hm_core::test_support::scenario::{self, dealt, header};
use hm_core::test_support::MapCardsDb;
use hm_core::tracker::rules_api::NoRules;
use hm_core::tracker::Tracker;
use hm_core::types::EffectKind;

fn card(id: &str, dbf_id: i64, card_type: &str) -> CardData {
    CardData {
        id: id.into(),
        dbf_id,
        name: format!("卡{id}"),
        cost: 2,
        card_type: Some(card_type.into()),
        collectible: true,
        ..CardData::default()
    }
}

fn repo_rules() -> RuleSet {
    let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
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
    rules
}

/// `with_tables = false`：空规则表（`NoRules`），迁移前这些判定不查表、空表下照样命中。
fn tracker(cards: Vec<CardData>, with_tables: bool) -> Tracker {
    let t = Tracker::new(Box::new(MapCardsDb::from_cards(cards)))
        .with_now(Box::new(|| 1_789_819_200_000));
    if with_tables {
        t.with_rules(Box::new(repo_rules()))
    } else {
        t.with_rules(Box::new(NoRules))
    }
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

fn log(t: &mut Tracker, p: &mut PowerLogParser, text: &str) {
    feed(t, &scenario::lines(p, &close_def(text)));
}

/// 开一局（本地 = 1、对手 = 2）：`deal` 在开局发牌期建好，再接 `text`。
fn begin(t: &mut Tracker, deal: &str, text: &str) -> PowerLogParser {
    let mut p = PowerLogParser::new();
    feed(t, &header(&mut p));
    feed(
        t,
        &[PowerEvent::LocalPlayer {
            player_id: 1,
            name: Some("Me#1".into()),
        }],
    );
    log(t, &mut p, &(dealt(deal) + text));
    p
}

/// [`begin`] 到第 3 回合（我方回合）。
fn begun(mut t: Tracker, deal: &str) -> (Tracker, PowerLogParser) {
    let p = begin(
        &mut t,
        deal,
        "@1 STEP=MAIN_READY\n@1 TURN=3\n@2 CURRENT_PLAYER=1",
    );
    (t, p)
}

/// 手里的 `eid` 打出（PLAY 块内进场）。
fn play(eid: i64) -> String {
    format!(">PLAY {eid} 0\n@{eid} z=PLAY\n.")
}

/* ─────────── 裂魂者阿扎莉娜：`deckModel.json` `setupDeckCopyCreators`（原写死 JAIL_430） ─────────── */

fn azalina_cards() -> Vec<CardData> {
    vec![
        card("JAIL_430", 126_055, "MINION"),
        card("CS2_029", 315, "SPELL"),
    ]
}

/// 发牌期 CREATOR 指向阿扎莉娜的 `CREATED → DECK` 算进我方牌库的生成桶；空表下按普通开局发牌跳过。
#[test]
fn azalina_setup_copies_are_recognised_from_the_table() {
    for with_tables in [true, false] {
        let mut t = tracker(azalina_cards(), with_tables);
        begin(
            &mut t,
            "40:JAIL_430:1:DECK",
            "+50 CS2_029\n:p=1\n:z=DECK\n:CREATOR=40\n@1 STEP=MAIN_READY\n@1 TURN=3\n@2 CURRENT_PLAYER=1",
        );
        assert_eq!(
            t.cs.my_deck_generated.contains(&50),
            with_tables,
            "with_tables={with_tables}"
        );
        assert_eq!(t.is_azalina_copy(Some("JAIL_430"), None), with_tables);
        assert_eq!(t.is_azalina_copy(Some("CORE_JAIL_430"), None), with_tables);
        assert_eq!(
            t.is_azalina_copy(None, Some(126_055)),
            with_tables,
            "CREATOR_DBID 经卡库回查卡牌 id"
        );
        assert!(!t.is_azalina_copy(Some("CS2_029"), None));
    }
}

/* ─────────── 拉吉的被动英雄技能：`deckAffect.json` `passiveHeroPowers`（原写死 BE_004p） ─────────── */

/// 阳炎耀光进 PLAY 即作为永久效果显示（实体 id 保留、不走 `playerEffects` 的来源卡替换）。
#[test]
fn passive_hero_power_enters_as_a_permanent_effect_from_the_table() {
    for with_tables in [true, false] {
        let (mut t, mut p) = begun(
            tracker(vec![card("BE_004p", 132_368, "HERO_POWER")], with_tables),
            "",
        );
        log(&mut t, &mut p, "+93 BE_004p\n:t=P\n:p=1\n:z=PLAY");
        let mine: Vec<(String, EffectKind, Option<i64>)> = t
            .effects_vm()
            .map(|vm| {
                vm.mine
                    .into_iter()
                    .map(|e| (e.card_id, e.kind, e.entity_id))
                    .collect()
            })
            .unwrap_or_default();
        if with_tables {
            assert_eq!(
                mine,
                vec![("BE_004p".to_owned(), EffectKind::Permanent, Some(93))]
            );
        } else {
            assert!(mine.is_empty(), "空表下不认任何英雄技能：{mine:?}");
        }
    }
}

/* ─────────── 摄影师菲兹尔：`oracles.json` `fizzleSources`（原两处写死 ETC_113） ─────────── */

fn fizzle_cards() -> Vec<CardData> {
    vec![
        card("ETC_113", 92_332, "MINION"),
        card("ETC_113t", 92_333, "SPELL"),
        card("S_1", 11, "SPELL"),
    ]
}

/// 只有菲兹尔本体打出才拍快照；快照 `ETC_113t` 虽然也是 fizzle 查询卡，打出不拍；空表下一律不拍。
#[test]
fn fizzle_snapshot_is_taken_only_by_the_source_card() {
    for with_tables in [true, false] {
        let (mut t, mut p) = begun(
            tracker(fizzle_cards(), with_tables),
            "10:S_1:1:HAND 11:ETC_113t:1:HAND 12:ETC_113:1:HAND",
        );
        log(&mut t, &mut p, &play(11));
        assert!(
            t.cs.fizzle_snapshot.is_none(),
            "快照本身不拍快照（with_tables={with_tables}）"
        );
        log(&mut t, &mut p, &play(12));
        let snapshot = t.cs.fizzle_snapshot.clone();
        if with_tables {
            let snapshot = snapshot.expect("菲兹尔本体打出要拍快照");
            assert!(snapshot.contains(&"S_1".to_owned()), "{snapshot:?}");
            assert!(!snapshot.contains(&"ETC_113".to_owned()), "{snapshot:?}");
        } else {
            assert_eq!(snapshot, None, "空表下不拍快照");
        }
    }
}

/// 打出前的预览从手牌里去掉一张菲兹尔本体（不去掉快照）；空表下 fizzle oracle 本来就不出。
#[test]
fn fizzle_preview_skips_the_source_card_from_the_table() {
    let (mut t, mut p) = begun(
        tracker(fizzle_cards(), true),
        "10:S_1:1:HAND 11:ETC_113t:1:HAND 12:ETC_113:1:HAND",
    );
    log(&mut t, &mut p, "@1 STEP=MAIN_ACTION");
    let vm = t.dynamic_related("ETC_113").expect("打出前的快照预览");
    let ids: Vec<String> = vm.cards.into_iter().map(|c| c.card_id).collect();
    assert_eq!(ids, ["S_1", "ETC_113t"]);
}

/* ─────────── 四古神与两位古神的协同：`specialCounters.json`（原写死在 views.rs / counters.rs） ─────────── */

fn old_god_cards() -> Vec<CardData> {
    vec![
        card("BE_017", 128_389, "MINION"),
        card("BE_784", 131_851, "MINION"),
        card("M_1", 21, "MINION"),
    ]
}

/// 场上的古神 `titanMax` = 4，普通随从不给；空表下古神也不给（`titanUsed` 照记）。
#[test]
fn old_gods_take_titan_max_from_the_table() {
    for with_tables in [true, false] {
        let (mut t, mut p) = begun(tracker(old_god_cards(), with_tables), "");
        log(
            &mut t,
            &mut p,
            "+60 BE_784\n:t=M\n:p=1\n:z=PLAY\n+61 M_1\n:t=M\n:p=1\n:z=PLAY\n@60 TITAN_ABILITY_USED_1=1\n@61 TITAN_ABILITY_USED_1=1",
        );
        let board = t.board_vm().expect("场面");
        let got: Vec<(String, Option<i64>, Option<i64>)> = board
            .mine
            .iter()
            .map(|m| (m.card_id.clone(), m.titan_used, m.titan_max))
            .collect();
        let want_max = with_tables.then_some(4);
        assert_eq!(
            got,
            vec![
                ("BE_784".to_owned(), Some(1), want_max),
                ("M_1".to_owned(), Some(1), None),
            ],
            "with_tables={with_tables}"
        );
    }
}

/// 卡组里有恩佐斯 / 亚煞极才点亮亡语召唤 / 随从法力协同；空表下两位都不点亮。
#[test]
fn old_god_synergy_flags_come_from_the_table() {
    for with_tables in [true, false] {
        let (mut t, _) = begun(tracker(old_god_cards(), with_tables), "");
        t.deck.add(128_389, 1);
        t.deck.add(131_851, 1);
        let vm = t.counters_vm().expect("计数器 VM");
        let want = with_tables.then_some(true);
        assert_eq!(
            vm.my_deathrattle_summons_synergy, want,
            "with_tables={with_tables}"
        );
        assert_eq!(vm.my_minion_mana_synergy, want, "with_tables={with_tables}");
        let (mut t, _) = begun(tracker(old_god_cards(), with_tables), "");
        t.deck.add(21, 2);
        let vm = t.counters_vm().expect("计数器 VM");
        assert_eq!(vm.my_deathrattle_summons_synergy, None);
        assert_eq!(vm.my_minion_mana_synergy, None);
    }
}
