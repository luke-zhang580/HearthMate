//! 对手奥秘候选（第十二轮 L9：H-109 / H-110，审阅 B2-1 / B2-2）。
//!
//! * H-109：创建者的生成池按当时状态定费（`costState` / `relativeCost`）时，光看卡面判不了哪张在池里，
//!   不能把「判不了」当「排除」——否则该职业的奥秘整列被划掉、「剩余 0/N」。能判定的普通池照旧排除。
//! * H-110：英雄职业与实体 `CLASS` 都未知、或固定职业来源与实体 `CLASS` 不相交时，该格「未解析」而不是空池；
//!   有未解析格子时 `possible_count` 为 `None`，对手面板不出「可能 x/y」。
//!
//! 区移动经 [`PowerLogParser`] 产生后喂 [`Tracker`]（场景行写法同 `secrets_counters.rs`）；
//! 规则表用仓库 `data/rules`，卡库用 `MapCardsDb`（按职业 + 赛制取奥秘池）。

use hm_core::cards_db::CardData;
use hm_core::deck_panel::IngestAlertFlags;
use hm_core::events::PowerEvent;
use hm_core::log::power::PowerLogParser;
use hm_core::opp_panel::{opp_panel_vm, OppPanelFlags, OppPanelInput};
use hm_core::rules::RuleSet;
use hm_core::test_support::scenario::{self, dealt, header};
use hm_core::test_support::{MapCardsDb, SecretPoolRule};
use hm_core::tracker::Tracker;
use hm_core::types::{GameVM, HsVM, OppVM, SecretVM, UiText};
use serde_json::json;
use std::path::PathBuf;

/* ─────────────────────────── 夹具 ─────────────────────────── */

fn card(id: &str, dbf_id: i64, card_type: &str) -> CardData {
    CardData {
        id: id.into(),
        dbf_id,
        name: format!("卡{id}"),
        cost: 3,
        card_type: Some(card_type.into()),
        collectible: true,
        set: Some("CORE".into()),
        ..CardData::default()
    }
}

fn secret(id: &str, dbf_id: i64, class: &str, school: Option<&str>) -> CardData {
    CardData {
        mechanics: Some(vec!["SECRET".into()]),
        card_class: Some(class.into()),
        spell_school: school.map(str::to_owned),
        ..card(id, dbf_id, "SPELL")
    }
}

fn hero(id: &str, dbf_id: i64, class: &str) -> CardData {
    CardData {
        card_class: Some(class.into()),
        ..card(id, dbf_id, "HERO")
    }
}

/// 法师三张（反制 / 冰箱 / 镜像）+ 猎人一张 + 圣骑士一张 + 两个英雄 + 创建者牌 + 一只随从。
fn cards() -> Vec<CardData> {
    vec![
        secret("EX1_287", 101, "MAGE", Some("ARCANE")),
        secret("EX1_289", 102, "MAGE", Some("FROST")),
        secret("EX1_294", 103, "MAGE", Some("ARCANE")),
        secret("EX1_610", 104, "HUNTER", None),
        secret("EX1_130", 105, "PALADIN", Some("HOLY")),
        hero("HERO_08", 901, "MAGE"),
        hero("HERO_01", 902, "WARRIOR"),
        card("MIS_303", 201, "MINION"),
        card("YOP_029", 202, "SPELL"),
        card("EDR_520", 203, "SPELL"),
        card("RLK_545", 204, "MINION"),
        card("JAIL_125", 205, "MINION"),
        card("DAL_141", 206, "MINION"),
        card("TIME_860", 119_740, "MINION"),
        card("M1", 301, "MINION"),
    ]
}

fn repo_rules() -> RuleSet {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("data")
        .join("rules");
    let rules = RuleSet::load(&dir);
    assert!(rules.rule_data_issues().is_empty());
    rules
}

fn tracker() -> Tracker {
    let db = MapCardsDb {
        class_lookup: true,
        secrets_by_mechanic: SecretPoolRule::ByClassAndFormat {
            standard_sets: vec!["CORE".into()],
            arena_sets: vec!["CORE".into()],
        },
        ..MapCardsDb::from_cards(cards())
    };
    Tracker::new(Box::new(db))
        .with_now(Box::new(|| 1_789_819_200_000))
        .with_rules(Box::new(repo_rules()))
}

fn feed_parsed(t: &mut Tracker, evs: &[PowerEvent]) {
    t.feed_power_events(evs, false, true);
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
    feed_parsed(t, &scenario::lines(p, &close_def(text)));
}

/// 手里的 `eid` 打出（PLAY 块内进场）。
fn play(eid: i64) -> String {
    format!(">PLAY {eid} 0\n@{eid} z=PLAY\n.")
}

/// 解析器开一局到第 3 回合（我方回合），本地 = 1、对手 = 2；`opp_hero` 给对手英雄
///（不在卡库里的 id = 职业未知）。
fn begun(opp_hero: &str) -> (Tracker, PowerLogParser) {
    let mut t = tracker();
    let mut p = PowerLogParser::new();
    feed_parsed(&mut t, &header(&mut p));
    feed_parsed(
        &mut t,
        &[
            PowerEvent::LocalPlayer {
                player_id: 1,
                name: Some("Me#1".into()),
            },
            PowerEvent::Hero {
                player_id: 2,
                hero_card_id: opp_hero.into(),
                card_class: None,
            },
        ],
    );
    log(
        &mut t,
        &mut p,
        &(dealt("") + "@1 STEP=MAIN_READY\n@1 TURN=3\n@2 CURRENT_PLAYER=1"),
    );
    (t, p)
}

fn candidates(t: &Tracker) -> Vec<(String, bool)> {
    t.secrets_vm()
        .expect("有在场奥秘")
        .candidates
        .into_iter()
        .map(|c| (c.card_id, c.possible))
        .collect()
}

fn possible_ids(t: &Tracker) -> Vec<String> {
    candidates(t)
        .into_iter()
        .filter(|(_, p)| *p)
        .map(|(id, _)| id)
        .collect()
}

/// 对手（p=2）由 `creator`（实体 40）产出一个盖着的奥秘（实体 50）；`class` 给实体 `CLASS`。
fn created_secret(creator: &str, class: Option<&str>) -> String {
    let class = class.map(|c| format!(":CLASS={c}\n")).unwrap_or_default();
    format!(
        "+40 {creator}\n:p=2\n:t=M\n:z=SETASIDE\n+50\n:p=2\n:t=S\n:CREATOR=40\n{class}:z=SECRET"
    )
}

/// 「可能 x/y」的文案。
fn pill(x: i64, y: i64) -> UiText {
    UiText::with_vars(
        "overlay.secretsPossible",
        [
            ("x", UiText::raw(x.to_string())),
            ("y", UiText::raw(y.to_string())),
        ],
    )
}

/// 天梯局对手面板的奥秘区块（设置取缺省；只看「可能 x/y」）。
fn panel_possible(secrets: &SecretVM) -> Option<UiText> {
    let game = GameVM {
        in_game: true,
        game_type: Some("GT_RANKED".into()),
        ..GameVM::default()
    };
    let opp = OppVM::default();
    let panel = opp_panel_vm(&OppPanelInput {
        opp: &opp,
        secrets: Some(secrets),
        game: &game,
        slice: None,
        flags: OppPanelFlags::default(),
        ingest: IngestAlertFlags::of(&game, &HsVM::default()),
    });
    panel.secrets.expect("有真实奥秘").possible
}

/* ─────────────────────────── H-109 ─────────────────────────── */

/// 暗月魔术师 / 缩小口袋 / 禁忌神龛 / 能量塑形师产出的对手奥秘：池按当时状态定费，判不了就不排除——
/// 法师三张全部仍「可能」，「剩余 3/3」。
#[test]
fn h109_state_cost_creators_keep_every_secrets_candidate_possible() {
    for creator in ["MIS_303", "YOP_029", "EDR_520", "RLK_545"] {
        let (mut t, mut p) = begun("HERO_08");
        log(&mut t, &mut p, &created_secret(creator, Some("MAGE")));
        let vm = t.secrets_vm().expect("有在场奥秘");
        assert_eq!(
            possible_ids(&t),
            ["EX1_287", "EX1_289", "EX1_294"],
            "{creator}：按状态定费的池不能把整列划掉"
        );
        assert_eq!(vm.possible_count, Some(3), "{creator}：池算得出，x 照给");
        assert_eq!(panel_possible(&vm), Some(pill(3, 3)), "{creator}");
    }
    // 镜像实体是任意职业的来源：实体没带 CLASS 时退回英雄职业就是猜 → 该格未解析（候选空、x 不给）
    let (mut t, mut p) = begun("HERO_08");
    log(&mut t, &mut p, &created_secret("MIS_303", None));
    let vm = t.secrets_vm().expect("有在场奥秘");
    assert!(
        vm.candidates.is_empty(),
        "anyClass 来源 + 无 CLASS：不按英雄职业猜候选"
    );
    assert_eq!(vm.possible_count, None, "未解析：x 不给");
    assert_eq!(panel_possible(&vm), None);
}

/// 判不了的创建者池只是不排除，我方动作触发的常规排除照旧：打出随从 → 镜像实体被排除。
#[test]
fn h109_undecidable_creator_pool_does_not_block_trigger_based_secrets_elimination() {
    let (mut t, mut p) = begun("HERO_08");
    log(&mut t, &mut p, &created_secret("MIS_303", Some("MAGE")));
    log(
        &mut t,
        &mut p,
        &format!("+10 M1\n:p=1\n:t=M\n:z=HAND\n{}", play(10)),
    );
    assert_eq!(possible_ids(&t), ["EX1_287", "EX1_289"]);
    assert_eq!(t.secrets_vm().unwrap().possible_count, Some(2));
}

/// 对照：能判定的普通池（`JAIL_125`：随机冰霜法术）照旧按形态排除——只有冰箱（FROST）还可能。
#[test]
fn h109_decidable_creator_pool_still_eliminates_secrets_by_shape() {
    let (mut t, mut p) = begun("HERO_08");
    log(&mut t, &mut p, &created_secret("JAIL_125", Some("MAGE")));
    assert_eq!(
        candidates(&t),
        [
            ("EX1_289".to_owned(), true),
            ("EX1_287".to_owned(), false),
            ("EX1_294".to_owned(), false),
        ]
    );
    assert_eq!(t.secrets_vm().unwrap().possible_count, Some(1));
}

/* ─────────────────────────── H-110 ─────────────────────────── */

/// 对手英雄不在卡库、奥秘也没带 CLASS：池无从取，该格未解析——不是「已解析、没有候选」的空池。
/// 再来一个带 CLASS 的法师奥秘：候选取自它的池、全部可能，但 x 不给、面板不出「可能 x/y」。
#[test]
fn h110_unknown_class_secrets_slot_is_unresolved_and_hides_the_pill() {
    let (mut t, mut p) = begun("HERO_XX");
    log(&mut t, &mut p, "+50\n:p=2\n:t=S\n:z=SECRET");
    let vm = t.secrets_vm().expect("有在场奥秘");
    assert_eq!(vm.count, 1);
    assert!(vm.candidates.is_empty(), "职业未知不猜候选");
    assert_eq!(vm.possible_count, None, "未解析：x 不给");
    assert_eq!(panel_possible(&vm), None, "面板不出「可能 0/0」");

    log(&mut t, &mut p, "+51\n:p=2\n:t=S\n:CLASS=MAGE\n:z=SECRET");
    let vm = t.secrets_vm().expect("有在场奥秘");
    assert_eq!(vm.count, 2);
    assert_eq!(possible_ids(&t), ["EX1_287", "EX1_289", "EX1_294"]);
    assert_eq!(vm.possible_count, None, "有未解析格子：候选表不完整");
    assert_eq!(
        panel_possible(&vm),
        None,
        "已解析 + 未解析并存：不出「可能 3/3」"
    );
    // 对照：英雄职业已知时同一段日志的 x 照给
    let (mut t, mut p) = begun("HERO_08");
    log(
        &mut t,
        &mut p,
        "+50\n:p=2\n:t=S\n:z=SECRET\n+51\n:p=2\n:t=S\n:CLASS=MAGE\n:z=SECRET",
    );
    assert_eq!(t.secrets_vm().unwrap().possible_count, Some(3));
}

/// 固定职业来源（`DAL_141`：圣骑士奥秘）与实体 CLASS 不相交：规则表与实体对不上，判不了——未解析；
/// 相交时照旧取交集的池。
#[test]
fn h110_fixed_class_creator_disjoint_from_entity_class_leaves_secrets_unresolved() {
    let (mut t, mut p) = begun("HERO_01");
    log(&mut t, &mut p, &created_secret("DAL_141", Some("MAGE")));
    let vm = t.secrets_vm().expect("有在场奥秘");
    assert!(
        vm.candidates.is_empty(),
        "交集为空不猜候选：{:?}",
        vm.candidates
    );
    assert_eq!(vm.possible_count, None);

    let (mut t, mut p) = begun("HERO_01");
    log(&mut t, &mut p, &created_secret("DAL_141", Some("PALADIN")));
    assert_eq!(possible_ids(&t), ["EX1_130"]);
    assert_eq!(t.secrets_vm().unwrap().possible_count, Some(1));
}

/// 我方无面谜团钉住了对手那张（没选的猎人卡）：即使英雄职业与实体 CLASS 都未知，候选就是它、x 照给。
#[test]
fn h110_faceless_pin_resolves_secrets_without_a_class_pool() {
    let (mut t, mut p) = begun("HERO_XX");
    let discover: Vec<PowerEvent> = [
        json!({
            "type": "discover", "choiceId": 7, "playerId": 1, "sourceCardId": "TIME_860",
            "cards": [{ "entityId": 60, "cardId": "EX1_610" }, { "entityId": 61, "cardId": "EX1_287" }]
        }),
        json!({ "type": "discoverEnd", "choiceId": 7 }),
    ]
    .into_iter()
    .map(|v| serde_json::from_value(v).expect("测试事件应可反序列化"))
    .collect();
    feed_parsed(&mut t, &discover);
    log(
        &mut t,
        &mut p,
        "+40 TIME_860\n:p=1\n:t=M\n:z=SETASIDE\n+61 EX1_287\n:p=1\n:t=S\n:CREATOR=40\n:z=SECRET\n+62\n:p=2\n:t=S\n:CREATOR=40\n:z=SECRET",
    );
    assert_eq!(possible_ids(&t), ["EX1_610"]);
    assert_eq!(t.secrets_vm().unwrap().possible_count, Some(1));
}
