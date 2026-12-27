//! 手牌条件卡的条件区块与已满足原因。
//!
//! 规则用仓库真表（`data/rules/poolRules.json` 的 `deckCondition` 段，`conditionKind`）；开局（`CREATE_GAME` +
//! 天梯形状的名字行 → `GameStart` / `LocalPlayer`）、区移动与牌库张数（解析器按 HAND / DECK 区里的实体数发的
//! `counts`）经 [`PowerLogParser`] 产生后喂 [`Tracker`]，「卡组模型不可靠」由打出 `deckModel.json` `taintOnPlay`
//! 名单里的普瑞斯托女士 `SW_078` 触发，重连缺口由场景行版的快照头（重打 `CREATE_GAME`、GameEntity 已在
//! `MAIN_ACTION`）经新解析器产生。每族至少一条满足、
//! 一条不满足、一条拿不准（`None`），以及 `condition_met_reason` 的原因键；打出 / 起始卡组里有卡库查不到的牌
//! 均为 None；带 Beatrix 的 merge 备牌区时，威拉诺兹条件不出。
//!
//! 卡文（`cards_zhCN.gz.json`，build 256589）：希尔瓦娜斯的胜利「如果你使用过本牌的其他复制」、怨毒焰魔
//! 「如果你在本回合中施放过火焰法术」、威拉诺兹「如果你的套牌中随从牌的法力值消耗之和为100」、年迈的荒语者 /
//! 根心之石「如果你在上回合没有使用随从牌」、顽强的防御者 / P1CK-P0K3T「如果你的牌库中有25张或以上的牌」。

use hm_contract::presentation::UiText;
use hm_contract::types::CardQueryContext;
use hm_contract::types::{DynamicRelatedKind, MatchSide};
use hm_core::cards_db::CardData;
use hm_core::deckstring::{encode_deckstring, DeckDefinition, SideboardCard};
use hm_core::events::PowerEvent;
use hm_core::log::power::PowerLogParser;
use hm_core::rules::RuleSet;
use hm_core::test_support::scenario::{dealt, lines, ranked_header};
use hm_core::test_support::MapCardsDb;
use hm_core::tracker::Tracker;
use std::path::PathBuf;

/* ───────────────────────────── 夹具 ───────────────────────────── */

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
        name: format!("卡{id}"),
        cost,
        card_class: Some("NEUTRAL".into()),
        ..hm_core::test_support::scenario::card(id, dbf, card_type)
    }
}

fn spell(id: &str, dbf: i64, cost: i64, school: Option<&str>) -> CardData {
    CardData {
        spell_school: school.map(str::to_owned),
        ..card(id, dbf, cost, "SPELL")
    }
}

fn cards() -> Vec<CardData> {
    vec![
        card("WW_432", 98001, 4, "MINION"),
        card("WW_349", 98002, 7, "MINION"),
        spell("TLC_434", 98003, 1, None),
        spell("BOT_299", 48515, 1, None),
        spell("WW_009", 98004, 2, Some("FROST")),
        card("WW_437", 98005, 7, "MINION"),
        // 七张条件卡（类型 / 费用 / 学派同 HSJSON 256589）
        spell("CATA_557", 122_932, 2, None),
        card("CATA_EVENT_002", 126_847, 3, "MINION"),
        card("CATA_213", 123_151, 6, "MINION"),
        card("MEND_041", 123_478, 5, "MINION"),
        spell("MEND_043", 123_481, 3, Some("NATURE")),
        card("JAIL_311", 126_104, 4, "MINION"),
        card("JAIL_456", 127_322, 2, "MINION"),
        // 陪练
        CardData {
            races: Some(vec!["MURLOC".into()]),
            ..card("UNG_937", 41478, 2, "MINION")
        },
        card("BOT_419", 49621, 2, "MINION"),
        CardData {
            races: Some(vec!["MECHANICAL".into()]),
            ..card("GVG_082", 2050, 1, "MINION")
        },
        card("LOE_039", 2911, 4, "MINION"),
        card("CORE_LOE_039", 86548, 4, "MINION"),
        card("GVG_123", 2249, 3, "MINION"),
        card("WON_033", 102558, 3, "MINION"),
        card("BT_115", 56472, 3, "MINION"),
        card("CORE_BT_115", 120464, 3, "MINION"),
        card("TSC_643", 72924, 2, "MINION"),
        card("BE_EVENT_104", 132666, 3, "MINION"),
        card("CATA_483", 123351, 4, "MINION"),
        card("CORE_RLK_116", 111328, 2, "MINION"),
        CardData {
            races: Some(vec!["UNDEAD".into()]),
            ..card("UNDEAD_TEST", 98006, 1, "MINION")
        },
        CardData {
            races: Some(vec!["TOTEM".into()]),
            ..card("SCH_612t", 59552, 1, "MINION")
        },
        CardData {
            races: Some(vec!["ALL".into()]),
            ..card("GIL_681", 49502, 3, "MINION")
        },
        spell("FIRE_1", 301, 2, Some("FIRE")),
        spell("FROST_1", 302, 2, Some("FROST")),
        spell("S_1", 201, 2, None),
        spell("GDB_227", 110899, 2, None),
        card("M_1", 101, 1, "MINION"),
        card("M_2", 102, 4, "MINION"),
        card("M_25", 925, 25, "MINION"),
        card("M_50", 950, 50, "MINION"),
        // 千变机甲 Deluxe 3000（`deckModel.json` 的 attached 备牌区主人）与两块模块
        card("TOY_330", 102_983, 0, "MINION"),
        card("TOY_330t1", 960, 4, "MINION"),
        card("TOY_330t2", 961, 5, "MINION"),
        // 指挥官碧阿崔克丝（`deckModel.json` 的 merge 备牌区主人：选的 2 费随从 ×10 组卡时并进牌库）
        card("JAIL_397", BEATRIX_DBF, 5, "MINION"),
        // 普瑞斯托女士（`deckModel.json` 的 `taintOnPlay`：打出后牌库里的随从全部变形，HSJSON 256589 6 费随从）
        card(PRESTOR.0, PRESTOR.1, 6, "MINION"),
        card("HERO_08", 637, 0, "HERO"),
    ]
}

const BEATRIX_DBF: i64 = 126_621;
const PRESTOR: (&str, i64) = ("SW_078", 64_726);

/// 卡库里没有的牌（新卡 / 卡库未更新）：解析器照样产生区移动，tracker 查不到类型与学派。
const NOT_IN_DB: &str = "NOT_IN_DB";

fn tracker() -> Tracker {
    let db = MapCardsDb {
        alias_lookup: true,
        class_lookup: true,
        ..MapCardsDb::from_cards(cards())
    };
    Tracker::new(Box::new(db))
        .with_rules(Box::new(repo_rules()))
        .with_now(Box::new(|| 1_789_819_200_000))
}

fn feed(t: &mut Tracker, evs: &[PowerEvent]) {
    t.feed_power_events(evs, false, true);
}

/// 开局 + 认领本地玩家：解析器读 `CREATE_GAME` 与天梯形状的名字行（只打印本地玩家的真名）自己发 `GameStart` /
/// `LocalPlayer`；没有回合 / 区移动。
fn start(t: &mut Tracker) {
    let mut p = PowerLogParser::new();
    feed(t, &ranked_header(&mut p));
}

/// 解析器开一局（本地 = 1、对手 = 2，开局同 [`start`]）：`deal` 的实体（`eid:card:controller:zone`）在开局发牌期
/// 建好，到第 3 回合（我方行动）。
fn begun(t: &mut Tracker, deal: &str) -> PowerLogParser {
    let mut p = PowerLogParser::new();
    feed(t, &ranked_header(&mut p));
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
    feed(t, &lines(p, &close_def(text)));
}

/// 手里的随从 `eid` 打出（PLAY 块内进场）。
fn play_minion(eid: i64) -> String {
    format!(">PLAY {eid} 0\n@{eid} z=PLAY\n.")
}

/// 手里的法术 `eid` 施放（PLAY 块内进场再入墓地）。
fn cast(eid: i64) -> String {
    format!(">PLAY {eid} 0\n@{eid} z=PLAY\n@{eid} z=GRAVEYARD\n.")
}

const TO_OPP: &str = "@1 TURN=4\n@3 CURRENT_PLAYER=1";

fn resource_note(t: &Tracker, face: &str, entity: i64, side: MatchSide) -> Option<UiText> {
    t.card_related_context(
        face,
        Some(&CardQueryContext {
            side,
            entity_id: Some(entity),
            match_started_at: t.match_started_at().expect("active match timestamp"),
        }),
    )
    .condition_note
}

#[test]
fn excavate_counter_tracks_each_player_and_rejects_stale_or_incomplete_queries() {
    let db = MapCardsDb {
        alias_lookup: true,
        ..MapCardsDb::from_cards(vec![
            card("WW_001t4", 801, 1, "MINION"),
            card("WW_001t9", 802, 2, "SPELL"),
            card("WW_001t12", 803, 3, "SPELL"),
        ])
    };
    let mut t = Tracker::new(Box::new(db))
        .with_rules(Box::new(repo_rules()))
        .with_now(Box::new(|| 1_789_819_200_000));
    let mut p = begun(&mut t, "10:WW_432:1:HAND");
    let me = CardQueryContext {
        side: MatchSide::Me,
        entity_id: None,
        match_started_at: t.match_started_at().unwrap(),
    };
    let opp = CardQueryContext {
        side: MatchSide::Opp,
        ..me.clone()
    };
    let next = |tracker: &Tracker, q: &CardQueryContext| {
        tracker
            .excavate_preview(q)
            .condition
            .map(|pool| pool.cards[0].card_id.clone())
    };
    log(
        &mut t,
        &mut p,
        "@2 MAX_EXCAVATE_TIER=2\n@3 MAX_EXCAVATE_TIER=3\n@3 CURRENT_EXCAVATE_TIER=1",
    );
    assert_eq!(next(&t, &me).as_deref(), Some("WW_001t4"));
    assert_eq!(next(&t, &opp).as_deref(), Some("WW_001t9"));
    log(&mut t, &mut p, "@2 CURRENT_EXCAVATE_TIER=2");
    assert_eq!(next(&t, &me).as_deref(), Some("WW_001t12"));
    log(&mut t, &mut p, "@2 CURRENT_EXCAVATE_TIER=0");
    assert_eq!(next(&t, &me).as_deref(), Some("WW_001t4"));
    assert!(next(
        &t,
        &CardQueryContext {
            match_started_at: 1,
            ..me.clone()
        }
    )
    .is_none());
    assert!(next(
        &t,
        &CardQueryContext {
            entity_id: Some(10),
            ..me.clone()
        }
    )
    .is_none());
    log(&mut t, &mut p, "@2 CURRENT_EXCAVATE_TIER=3");
    assert_eq!(next(&t, &me).as_deref(), Some("WW_001t4"));
    let mut p = reconnect_gap(&mut t, 5, 1, "10:WW_432:1:HAND");
    let query = CardQueryContext {
        match_started_at: t.match_started_at().unwrap(),
        ..me
    };
    assert!(next(&t, &query).is_none());
    log(&mut t, &mut p, "@2 CURRENT_EXCAVATE_TIER=1");
    assert_eq!(next(&t, &query).as_deref(), Some("WW_001t9"));
}

#[test]
fn excavation_threshold_survives_treasure_cycles_and_reconnects_for_its_owner() {
    let mut t = tracker();
    let cards = "10:WW_432:1:HAND 11:WW_349:2:HAND";
    let mut p = begun(&mut t, cards);
    let left = |n: &str| {
        Some(UiText::with_vars(
            "pop.excavationsLeft",
            [("n", UiText::raw(n))],
        ))
    };
    let ready = Some(UiText::key("pop.excavatedTwice"));
    assert_eq!(resource_note(&t, "WW_432", 10, MatchSide::Me), left("2"));
    log(
        &mut t,
        &mut p,
        "@2 CURRENT_EXCAVATE_TIER=1\n@2 CURRENT_EXCAVATE_TIER=1",
    );
    assert_eq!(resource_note(&t, "WW_432", 10, MatchSide::Me), left("1"));
    log(
        &mut t,
        &mut p,
        "@2 CURRENT_EXCAVATE_TIER=2\n@2 CURRENT_EXCAVATE_TIER=3\n@2 CURRENT_EXCAVATE_TIER=0",
    );
    assert_eq!(resource_note(&t, "WW_432", 10, MatchSide::Me), ready);
    for id in ["WW_432", "WW_349", "WW_356", "WW_413", "WW_437", "DEEP_007"] {
        assert_eq!(t.condition_met_reason(id), ready, "{id}");
    }
    let mut p = reconnect_gap(&mut t, 5, 1, cards);
    log(
        &mut t,
        &mut p,
        "@2 CURRENT_EXCAVATE_TIER=1\n@3 CURRENT_EXCAVATE_TIER=1",
    );
    assert_eq!(resource_note(&t, "WW_432", 10, MatchSide::Me), ready);
    assert_eq!(resource_note(&t, "WW_349", 11, MatchSide::Opp), None);
    log(&mut t, &mut p, "@3 CURRENT_EXCAVATE_TIER=2");
    assert_eq!(resource_note(&t, "WW_349", 11, MatchSide::Opp), ready);
    log(&mut t, &mut p, &play_minion(10));
    assert_eq!(resource_note(&t, "WW_432", 10, MatchSide::Me), None);
    let _ = begun(&mut t, cards);
    assert_eq!(resource_note(&t, "WW_432", 10, MatchSide::Me), left("2"));
}

#[test]
fn excavate_history_lists_spells_played_without_counting_them_as_treasures() {
    let mut t = tracker();
    let mut p = begun(
        &mut t,
        "10:WW_432:1:HAND 11:WW_009:1:HAND 12:WW_437:1:HAND 13:WW_009:1:HAND",
    );
    let query = |t: &Tracker| {
        t.card_related_context(
            "WW_432",
            Some(&CardQueryContext {
                side: MatchSide::Me,
                entity_id: Some(10),
                match_started_at: t.match_started_at().unwrap(),
            }),
        )
    };
    let targets = query(&t).highlight.unwrap().targets;
    assert!(targets.iter().any(|target| target.entity_id == Some(11)));
    assert!(!targets.iter().any(|target| target.entity_id == Some(12)));
    log(
        &mut t,
        &mut p,
        ">PLAY 11 0\n@11 z=PLAY\n@11 COUNTER=1\n@11 z=GRAVEYARD\n.",
    );
    log(&mut t, &mut p, &cast(13));
    let detail = query(&t);
    let history = detail.condition.unwrap();
    assert_eq!(
        history.title_key.as_deref(),
        Some("pop.playedExcavationCards")
    );
    assert_eq!(
        history
            .cards
            .iter()
            .map(|c| c.card_id.as_str())
            .collect::<Vec<_>>(),
        ["WW_009"]
    );
    assert_eq!(
        detail.condition_note,
        Some(UiText::with_vars(
            "pop.excavationsLeft",
            [("n", UiText::raw("2"))]
        ))
    );
}

#[test]
fn last_researcher_play_keeps_its_own_excavation_threshold() {
    let mut t = tracker();
    let mut p = begun(&mut t, "10:WW_432:2:HAND 11:WW_432:2:HAND");
    let played = |t: &Tracker| {
        t.card_related_context(
            "WW_432",
            Some(&CardQueryContext {
                side: MatchSide::Opp,
                entity_id: None,
                match_started_at: t.match_started_at().unwrap(),
            }),
        )
    };
    log(&mut t, &mut p, "@3 CURRENT_EXCAVATE_TIER=1");
    log(&mut t, &mut p, &play_minion(10));
    log(&mut t, &mut p, "@3 CURRENT_EXCAVATE_TIER=2");
    assert_eq!(
        played(&t).condition_note,
        Some(UiText::key("pop.excavationShortAtPlay"))
    );
    assert!(played(&t).dynamic.is_none());
    log(&mut t, &mut p, &play_minion(11));
    assert_eq!(
        played(&t).condition_note,
        Some(UiText::key("pop.excavatedTwiceAtPlay"))
    );
}

#[test]
fn jettison_checks_the_holders_armor_only_while_awaiting_play() {
    let mut t = tracker();
    let mut p = begun(&mut t, "10:GDB_227:1:HAND 11:GDB_227:2:HAND");
    log(&mut t, &mut p, "+12 HERO_08\n:t=H\n:p=1\n:z=PLAY\n@2 HERO_ENTITY=12\n+13 HERO_08\n:t=H\n:p=2\n:z=PLAY\n@3 HERO_ENTITY=13");
    let mine = |t: &Tracker| resource_note(t, "GDB_227", 10, MatchSide::Me);
    let theirs = |t: &Tracker| resource_note(t, "GDB_227", 11, MatchSide::Opp);
    assert_eq!(mine(&t), None);
    log(&mut t, &mut p, "@12 ARMOR=1\n@13 ARMOR=2");
    assert_eq!(mine(&t), Some(UiText::key("pop.jettisonOneDiscover")));
    assert_eq!(theirs(&t), Some(UiText::key("pop.jettisonSecondDiscover")));
    log(&mut t, &mut p, "@12 ARMOR=2\n@13 ARMOR=0");
    assert_eq!(mine(&t), Some(UiText::key("pop.jettisonSecondDiscover")));
    assert_eq!(theirs(&t), Some(UiText::key("pop.jettisonOneDiscover")));
    log(&mut t, &mut p, &cast(10));
    assert_eq!(mine(&t), None);
}

#[test]
fn omega_assembly_checks_the_holders_permanent_crystals() {
    let mut t = tracker();
    let mut p = begun(&mut t, "10:BOT_299:1:HAND 11:BOT_299:2:HAND");
    log(
        &mut t,
        &mut p,
        "+12 HERO_08\n:t=H\n:p=2\n:z=PLAY\n@3 HERO_ENTITY=12",
    );
    let mine = |t: &Tracker| resource_note(t, "BOT_299", 10, MatchSide::Me);
    assert_eq!(mine(&t), None);
    log(
        &mut t,
        &mut p,
        "@2 RESOURCES=9\n@2 TEMP_RESOURCES=1\n@3 RESOURCES=10\n@3 RESOURCES_USED=10",
    );
    assert_eq!(
        mine(&t),
        Some(UiText::plural("pop.manaCrystalsLeft", 1, []))
    );
    assert_eq!(
        resource_note(&t, "BOT_299", 11, MatchSide::Opp),
        Some(UiText::key("pop.omegaAssemblyReady"))
    );
    log(&mut t, &mut p, "@2 RESOURCES=10\n@2 RESOURCES_USED=9");
    assert_eq!(mine(&t), Some(UiText::key("pop.omegaAssemblyReady")));
    for face in [
        "BOT_216", "BOT_296", "BOT_299", "BOT_536", "BOT_543", "DAL_770", "MIS_712", "VAC_950",
    ] {
        assert_eq!(
            t.condition_met_reason(face),
            Some(UiText::key("pop.hasTenManaCrystals")),
            "{face}"
        );
    }
    log(&mut t, &mut p, "@2 RESOURCES=11");
    assert_eq!(mine(&t), Some(UiText::key("pop.omegaAssemblyReady")));
    log(&mut t, &mut p, "@2 RESOURCES=8");
    assert_eq!(
        mine(&t),
        Some(UiText::plural("pop.manaCrystalsLeft", 2, []))
    );
    log(&mut t, &mut p, "@2 RESOURCES=-1");
    assert_eq!(mine(&t), None);
}

#[test]
fn paleomancy_uses_the_current_corpse_balance_of_the_holder() {
    let mut t = tracker();
    let mut p = begun(&mut t, "10:TLC_434:1:HAND 11:TLC_434:2:HAND");
    log(
        &mut t,
        &mut p,
        "+12 HERO_08\n:t=H\n:p=2\n:z=PLAY\n@3 HERO_ENTITY=12",
    );
    let mine = |t: &Tracker| resource_note(t, "TLC_434", 10, MatchSide::Me);
    assert_eq!(mine(&t), None);
    log(&mut t, &mut p, "@2 CORPSES=4\n@3 CORPSES=7");
    assert_eq!(mine(&t), Some(UiText::plural("pop.corpsesLeft", 1, [])));
    assert_eq!(
        resource_note(&t, "TLC_434", 11, MatchSide::Opp),
        Some(UiText::key("pop.keepThreeUndead"))
    );
    log(&mut t, &mut p, "@2 CORPSES=5");
    assert_eq!(
        t.condition_met_reason("TLC_434"),
        Some(UiText::key("pop.keepThreeUndead"))
    );
    log(
        &mut t,
        &mut p,
        "@2 CORPSES_SPENT_THIS_GAME=12\n@2 CORPSES=0",
    );
    assert_eq!(mine(&t), Some(UiText::plural("pop.corpsesLeft", 5, [])));
    log(&mut t, &mut p, "@2 CORPSES=-1");
    assert_eq!(mine(&t), None);
}
const TO_ME: &str = "@1 TURN=5\n@2 CURRENT_PLAYER=1";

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

/// 局内（客户端内）重连：一个新解析器重放快照头 + 全量实体快照 `entities`（`eid:card:controller:zone`），解析器
/// 按头部 `STEP=MAIN_ACTION` 发出 `GameStart { reconnect }`，打出 / 施放历史留下缺口；返回看过快照的解析器，
/// 之后的日志行接着它喂。
fn reconnect_gap(
    t: &mut Tracker,
    turn: i64,
    current_player: i64,
    entities: &str,
) -> PowerLogParser {
    let mut p = PowerLogParser::new();
    let events = lines(
        &mut p,
        &format!(
            "{}{}@1 STEP=MAIN_ACTION",
            reconnect_head(turn, current_player),
            dealt(entities)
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
    feed(t, &events);
    p
}

/// `n` 张身份未知的牌进我方牌库的开局发牌行（`eid:card:controller:zone`，实体号从 `first` 起），解析器据此发
/// `counts`（HAND / DECK 区里 CONTROLLER > 0 的实体数）。
fn my_deck_of(first: i64, n: i64) -> String {
    (first..first + n)
        .map(|eid| format!("{eid}::1:DECK"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// 将 dbfId 组装为卡组码并手动导入。
fn import_deck(t: &mut Tracker, cards: &[(i64, i64)], sideboards: Vec<SideboardCard>) {
    let def = DeckDefinition {
        format: 2,
        heroes: vec![637],
        cards: cards.to_vec(),
        sideboards,
    };
    let code = encode_deckstring(&def).expect("编码卡组码");
    t.set_active_deck(&code).expect("导入卡组码");
}

/// 条件区块：标题键 + 列出的牌（按 id 排序）；`None` = 不出。
fn hint(t: &Tracker, id: &str) -> Option<(String, Vec<String>)> {
    t.deck_condition_for(id, MatchSide::Me).map(|vm| {
        assert_eq!(vm.kind, DynamicRelatedKind::Drawpool, "{id}");
        let mut ids: Vec<String> = vm.cards.into_iter().map(|c| c.card_id).collect();
        ids.sort();
        (vm.title_key.expect("条件区块必带标题键"), ids)
    })
}

fn met() -> Option<(String, Vec<String>)> {
    Some(("pop.conditionMet".to_owned(), Vec::new()))
}

fn unmet(title: &str, cards: &[&str]) -> Option<(String, Vec<String>)> {
    Some((
        title.to_owned(),
        cards.iter().map(|c| (*c).to_owned()).collect(),
    ))
}

/// 原因文案：键 + 变量（变量按 `(名, 键或原文)` 展开）。
fn reason(t: &Tracker, id: &str) -> Option<(String, Vec<(String, String)>)> {
    t.condition_met_reason(id).map(|text| {
        let UiText { key, vars, .. } = text;
        let vars: Vec<(String, String)> = vars
            .into_iter()
            .flatten()
            .map(|(name, v)| {
                let value = v.key.or(v.raw).expect("变量要么是键要么是原文");
                (name, value)
            })
            .collect();
        (key.expect("原因是文案键"), vars)
    })
}

fn plain(key: &str) -> Option<(String, Vec<(String, String)>)> {
    Some((key.to_owned(), Vec::new()))
}

fn with_var(key: &str, name: &str, value: &str) -> Option<(String, Vec<(String, String)>)> {
    Some((key.to_owned(), vec![(name.to_owned(), value.to_owned())]))
}

/* ───────────────────────────── 断言 ───────────────────────────── */

/// 希尔瓦娜斯的胜利：本局打出过另一张同名才满足；被反制的那张也算打出过；对手侧不出；重连缺口拿不准。
#[test]
fn sylvanas_triumph_needs_another_copy_played_this_game() {
    let mut t = tracker();
    let mut p = begun(
        &mut t,
        "10:CATA_557:1:HAND 11:CATA_557:1:HAND 12:S_1:1:HAND",
    );
    assert_eq!(
        hint(&t, "CATA_557"),
        unmet("pop.conditionPlayedThisGame", &[])
    );
    assert_eq!(reason(&t, "CATA_557"), None);
    log(&mut t, &mut p, &cast(12));
    assert_eq!(
        hint(&t, "CATA_557"),
        unmet("pop.conditionPlayedThisGame", &[]),
        "别的法术不算"
    );
    log(&mut t, &mut p, &cast(10));
    assert_eq!(hint(&t, "CATA_557"), met());
    assert_eq!(hint(&t, "CORE_CATA_557"), met(), "剥前缀后同一身份");
    assert_eq!(reason(&t, "CATA_557"), plain("cond.playedThisGame"));
    assert!(t.deck_condition_for("CATA_557", MatchSide::Opp).is_none());
    log(&mut t, &mut p, TO_OPP);
    assert_eq!(hint(&t, "CATA_557"), met(), "本局记录，不随回合清零");
    // 对手回合（第 4 回合）里客户端内重连：快照里 10 / 12 已在墓地、11 仍在手
    reconnect_gap(
        &mut t,
        4,
        2,
        "10:CATA_557:1:GRAVEYARD 11:CATA_557:1:HAND 12:S_1:1:GRAVEYARD",
    );
    assert_eq!(hint(&t, "CATA_557"), None, "打出记录有缺口");
    assert_eq!(reason(&t, "CATA_557"), None);

    // 被反制的那张照样算打出过（Firestone `cardsPlayedThisMatch` 不剔除反制）
    let mut t = tracker();
    let mut p = begun(&mut t, "10:CATA_557:1:HAND 11:CATA_557:1:HAND");
    log(
        &mut t,
        &mut p,
        ">PLAY 10 0\n@10 z=PLAY\n@10 COUNTER=1\n@10 z=GRAVEYARD\n.",
    );
    assert_eq!(hint(&t, "CATA_557"), met());
}

/// 怨毒焰魔：本回合从手牌施放过火焰法术才满足；别的学派不算；我方回合结束即清；对手回合里按没施放算；
/// 重连后本回合的记录不完整，拿不准。
#[test]
fn baleful_blazer_needs_a_fire_spell_this_turn() {
    let mut t = tracker();
    let mut p = begun(
        &mut t,
        "10:FIRE_1:1:HAND 11:FROST_1:1:HAND 12:CATA_EVENT_002:1:HAND",
    );
    assert_eq!(
        hint(&t, "CATA_EVENT_002"),
        unmet("pop.conditionSchoolThisTurn", &[])
    );
    log(&mut t, &mut p, &cast(11));
    assert_eq!(
        hint(&t, "CATA_EVENT_002"),
        unmet("pop.conditionSchoolThisTurn", &[]),
        "冰霜法术不算"
    );
    assert_eq!(reason(&t, "CATA_EVENT_002"), None);
    log(&mut t, &mut p, &cast(10));
    assert_eq!(hint(&t, "CATA_EVENT_002"), met());
    assert_eq!(
        reason(&t, "CATA_EVENT_002"),
        with_var("cond.schoolThisTurn", "school", "school.FIRE")
    );
    assert!(t
        .deck_condition_for("CATA_EVENT_002", MatchSide::Opp)
        .is_none());
    log(&mut t, &mut p, TO_OPP);
    assert_eq!(
        hint(&t, "CATA_EVENT_002"),
        unmet("pop.conditionSchoolThisTurn", &[]),
        "我方回合结束即清"
    );
    log(&mut t, &mut p, TO_ME);
    assert_eq!(
        hint(&t, "CATA_EVENT_002"),
        unmet("pop.conditionSchoolThisTurn", &[])
    );

    let mut t = tracker();
    begun(&mut t, "10:FIRE_1:1:HAND 12:CATA_EVENT_002:1:HAND");
    // 我方第 3 回合里客户端内重连：快照里两张都还在手，之后的回合行接着新解析器喂
    let mut p = reconnect_gap(&mut t, 3, 1, "10:FIRE_1:1:HAND 12:CATA_EVENT_002:1:HAND");
    assert_eq!(
        hint(&t, "CATA_EVENT_002"),
        None,
        "重连前本回合施放了什么不知道"
    );
    log(&mut t, &mut p, TO_OPP);
    log(&mut t, &mut p, TO_ME);
    assert_eq!(
        hint(&t, "CATA_EVENT_002"),
        unmet("pop.conditionSchoolThisTurn", &[]),
        "缺口之后的新回合记录完整"
    );
}

/// 本回合打出的牌卡库查不到时不知道它是不是火焰法术，整块不出、原因为空；
/// 见到一张火焰法术就确定满足，之后再打出查不到的牌也不改；回合换了，上回合的未知牌不再碍事。
#[test]
fn baleful_blazer_hides_when_a_card_played_this_turn_is_unknown() {
    let mut t = tracker();
    let mut p = begun(
        &mut t,
        &format!(
            "10:FIRE_1:1:HAND 11:FROST_1:1:HAND 12:CATA_EVENT_002:1:HAND 15:{NOT_IN_DB}:1:HAND"
        ),
    );
    log(&mut t, &mut p, &cast(11));
    assert_eq!(
        hint(&t, "CATA_EVENT_002"),
        unmet("pop.conditionSchoolThisTurn", &[]),
        "都查得到：冰霜不算"
    );
    log(&mut t, &mut p, &cast(15));
    assert_eq!(
        hint(&t, "CATA_EVENT_002"),
        None,
        "查不到的那张可能就是火焰法术"
    );
    assert_eq!(reason(&t, "CATA_EVENT_002"), None);
    log(&mut t, &mut p, &cast(10));
    assert_eq!(hint(&t, "CATA_EVENT_002"), met(), "见到火焰法术就确定满足");
    assert_eq!(
        reason(&t, "CATA_EVENT_002"),
        with_var("cond.schoolThisTurn", "school", "school.FIRE")
    );
    log(&mut t, &mut p, TO_OPP);
    assert_eq!(
        hint(&t, "CATA_EVENT_002"),
        unmet("pop.conditionSchoolThisTurn", &[]),
        "新回合：上回合的未知牌不在窗口里"
    );

    // 先见到火焰法术再打出查不到的牌：满足不被推翻
    let mut t = tracker();
    let mut p = begun(
        &mut t,
        &format!("10:FIRE_1:1:HAND 12:CATA_EVENT_002:1:HAND 15:{NOT_IN_DB}:1:HAND"),
    );
    log(&mut t, &mut p, &format!("{}\n{}", cast(10), cast(15)));
    assert_eq!(hint(&t, "CATA_EVENT_002"), met());
}

/// 年迈的荒语者 / 根心之石：上回合（我方上一个完整回合）没打出随从才满足；不满足时列出那回合打出的随从；
/// 本回合打出的不算；本方还没有上一个回合时按没打出算；重连缺口拿不准。
#[test]
fn wizened_wildspeaker_wants_no_minion_last_turn() {
    let mut t = tracker();
    let mut p = begun(
        &mut t,
        "10:M_1:1:HAND 11:S_1:1:HAND 12:MEND_041:1:HAND 13:MEND_043:1:HAND 14:M_2:1:HAND 20:M_2:2:HAND",
    );
    for id in ["MEND_041", "MEND_043"] {
        assert_eq!(hint(&t, id), met(), "{id}：第一个回合，没有上回合");
        assert_eq!(reason(&t, id), plain("cond.lastTurnNoMinion"), "{id}");
    }
    log(
        &mut t,
        &mut p,
        &format!("{}\n{}", play_minion(10), play_minion(14)),
    );
    assert_eq!(hint(&t, "MEND_041"), met(), "本回合打出的随从不算");
    log(&mut t, &mut p, &format!("{TO_OPP}\n{}", play_minion(20)));
    for id in ["MEND_041", "MEND_043"] {
        assert_eq!(
            hint(&t, id),
            unmet("pop.conditionLastTurnMinions", &["M_1", "M_2"]),
            "{id}：对手回合里看我方刚结束的回合"
        );
        assert_eq!(reason(&t, id), None, "{id}");
    }
    log(&mut t, &mut p, TO_ME);
    assert_eq!(
        hint(&t, "MEND_041"),
        unmet("pop.conditionLastTurnMinions", &["M_1", "M_2"]),
        "对手打出的随从不算"
    );
    assert!(t.deck_condition_for("MEND_041", MatchSide::Opp).is_none());
    log(&mut t, &mut p, &cast(11));
    log(&mut t, &mut p, "@1 TURN=6\n@3 CURRENT_PLAYER=1");
    assert_eq!(hint(&t, "MEND_041"), met(), "上回合只施放了法术");
    assert_eq!(reason(&t, "MEND_043"), plain("cond.lastTurnNoMinion"));
    // 对手第 6 回合里客户端内重连：快照里打出的随从在场、施放的法术在墓地、两张条件卡仍在手
    reconnect_gap(
        &mut t,
        6,
        2,
        "10:M_1:1:PLAY 14:M_2:1:PLAY 20:M_2:2:PLAY 11:S_1:1:GRAVEYARD 12:MEND_041:1:HAND 13:MEND_043:1:HAND",
    );
    assert_eq!(hint(&t, "MEND_041"), None, "缺口之后上回合的记录不完整");
    assert_eq!(reason(&t, "MEND_041"), None);
}

/// 上回合打出的牌卡库查不到时不知道它是不是随从，年迈的荒语者 / 根心之石整块不出、原因为空；
/// 那张牌滑出“上回合”窗口后恢复判定。
#[test]
fn wizened_wildspeaker_hides_when_a_card_played_last_turn_is_unknown() {
    let mut t = tracker();
    let mut p = begun(
        &mut t,
        &format!("11:S_1:1:HAND 12:MEND_041:1:HAND 15:{NOT_IN_DB}:1:HAND"),
    );
    log(&mut t, &mut p, &play_minion(15));
    assert_eq!(hint(&t, "MEND_041"), met(), "本回合打出的不算");
    log(&mut t, &mut p, TO_OPP);
    for id in ["MEND_041", "MEND_043"] {
        assert_eq!(hint(&t, id), None, "{id}：上回合那张牌的类型未知");
        assert_eq!(reason(&t, id), None, "{id}");
    }
    log(&mut t, &mut p, TO_ME);
    assert_eq!(hint(&t, "MEND_041"), None, "我方回合里看的还是上一个回合");
    log(&mut t, &mut p, &cast(11));
    log(&mut t, &mut p, "@1 TURN=6\n@3 CURRENT_PLAYER=1");
    assert_eq!(
        hint(&t, "MEND_041"),
        met(),
        "上回合只施放了法术，未知牌已不在窗口里"
    );
    assert_eq!(reason(&t, "MEND_043"), plain("cond.lastTurnNoMinion"));
}

/// 顽强的防御者 / P1CK-P0K3T：牌库 25 张或以上满足；张数未观测时拿不准；对手侧不出。张数是解析器按牌库区里的
/// 实体数发的 `counts`：没有实体进过牌库就没观测到；开局发 25 张进我方牌库是 25，抽走一张（抽到时亮出身份）是 24。
#[test]
fn scrappy_defender_counts_the_cards_in_deck() {
    let mut t = tracker();
    begun(&mut t, "");
    assert!(!t.cs.counts.deck_known.mine, "用例前提：没有实体进过牌库");
    assert_eq!(hint(&t, "JAIL_311"), None, "牌库张数还没观测到");
    assert_eq!(reason(&t, "JAIL_456"), None);

    let mut t = tracker();
    let mut p = begun(&mut t, &my_deck_of(30, 25));
    assert_eq!(
        (t.cs.counts.deck_known.mine, t.cs.counts.deck.mine),
        (true, 25),
        "用例前提：解析器数出牌库 25 张"
    );
    for id in ["JAIL_311", "JAIL_456"] {
        assert_eq!(hint(&t, id), met(), "{id}");
        assert_eq!(
            reason(&t, id),
            with_var("cond.deckAtLeast", "n", "25"),
            "{id}"
        );
        assert!(t.deck_condition_for(id, MatchSide::Opp).is_none(), "{id}");
    }
    log(&mut t, &mut p, "~30 M_1\n:z=HAND");
    assert_eq!(t.cs.counts.deck.mine, 24, "用例前提：抽走一张");
    for id in ["JAIL_311", "JAIL_456"] {
        assert_eq!(hint(&t, id), unmet("pop.conditionDeckSize", &[]), "{id}");
        assert_eq!(reason(&t, id), None, "{id}");
    }
}

/// 威拉诺兹：起始卡组（卡组码清单）里随从费用之和恰为 100 才满足，抽牌不改变它；不满足时列出起始随从；
/// 千变机甲按模块费用之和计；卡组未导入 / 模型不可靠时拿不准。抽牌与「模型不可靠」都走真实路径：牌库里的两张
/// M_25 抽到手（`remaining` 归零），再打出手里的普瑞斯托女士 `SW_078`（`taintOnPlay` → `note_my_play` 置不可靠标记）；
/// 发到手的她来自牌库，所以也在导入牌表里（与 `r12_start_deck.rs` 同口径），起始随从 50 + 40 + 4 + 6 = 100。
#[test]
fn vyranoth_sums_the_starting_minions() {
    let mut t = tracker();
    let mut p = begun(
        &mut t,
        "20:M_25:1:DECK 21:M_25:1:DECK 22:M_50:1:DECK 50:SW_078:1:HAND",
    );
    assert_eq!(hint(&t, "CATA_213"), None, "没导入卡组");
    // 2 × 25 + 10 × 4 + 4 × 1 + 普瑞斯托女士 6 = 100；法术不计
    import_deck(
        &mut t,
        &[(925, 2), (102, 10), (101, 4), (PRESTOR.1, 1), (201, 2)],
        Vec::new(),
    );
    assert_eq!(hint(&t, "CATA_213"), met());
    assert_eq!(
        reason(&t, "CATA_213"),
        with_var("cond.startMinionCost", "n", "100")
    );
    assert!(t.deck_condition_for("CATA_213", MatchSide::Opp).is_none());
    log(&mut t, &mut p, "@20 z=HAND\n@21 z=HAND");
    assert_eq!(
        t.deck.get(925).map(|e| (e.initial, e.remaining)),
        Some((2, 0)),
        "用例前提：抽牌扣的是 remaining，initial 不动"
    );
    assert_eq!(hint(&t, "CATA_213"), met(), "看起始清单，不随抽牌变化");
    log(&mut t, &mut p, &play_minion(50));
    assert!(
        t.cs.deck_model_tainted.mine,
        "用例前提：taintOnPlay 经 note_my_play 置了不可靠标记"
    );
    assert_eq!(hint(&t, "CATA_213"), None, "卡组模型不可靠");

    let mut t = tracker();
    start(&mut t);
    import_deck(
        &mut t,
        &[(925, 2), (950, 1), (101, 1), (201, 2)],
        Vec::new(),
    );
    assert_eq!(
        hint(&t, "CATA_213"),
        unmet("pop.conditionStartMinionCost", &["M_1", "M_25", "M_50"])
    );
    assert_eq!(reason(&t, "CATA_213"), None);

    // 千变机甲 0 费，模块 4 + 5 = 9：91 + 9 = 100
    let mut t = tracker();
    start(&mut t);
    import_deck(
        &mut t,
        &[(925, 2), (102, 10), (101, 1), (102_983, 1)],
        vec![
            SideboardCard {
                card: 960,
                owner: 102_983,
                count: 1,
            },
            SideboardCard {
                card: 961,
                owner: 102_983,
                count: 1,
            },
        ],
    );
    assert_eq!(hint(&t, "CATA_213"), met());
}

#[test]
fn elise_counts_distinct_printed_costs_in_the_starting_deck() {
    let mut database = cards();
    database.extend((0..10).map(|cost| card(&format!("COST_{cost}"), 8000 + cost, cost, "SPELL")));
    let mut t =
        Tracker::new(Box::new(MapCardsDb::from_cards(database))).with_rules(Box::new(repo_rules()));
    start(&mut t);
    assert_eq!(hint(&t, "TLC_100"), None);

    let mut deck = (0..9).map(|cost| (8000 + cost, 2)).collect::<Vec<_>>();
    import_deck(&mut t, &deck, Vec::new());
    let (title, costs) = hint(&t, "TLC_100").expect("九种费用的提示");
    assert_eq!(title, "pop.conditionStartDistinctCosts");
    assert_eq!(costs.len(), 9);
    assert_eq!(reason(&t, "TLC_100"), None);

    deck.push((8009, 1));
    import_deck(&mut t, &deck, Vec::new());
    assert_eq!(hint(&t, "TLC_100"), met());
    assert_eq!(
        reason(&t, "TLC_100"),
        with_var("cond.startDistinctCosts", "n", "10")
    );
    assert!(t.deck_condition_for("TLC_100", MatchSide::Opp).is_none());
}

/// 起始卡组里有卡库查不到的条目时不知道随从总消耗，整块不出；卡组带指挥官碧阿崔克丝的
/// merge 备牌区（并入的 10 张算不算起始卡组还没有真机证据）时也不出，与“套牌里没有相同的牌”同一份起始卡组清单；
/// 主卡组里只是带这张牌、备牌区没选牌时照常计（她本身是 5 费随从）。
#[test]
fn vyranoth_hides_on_unknown_entries_and_merged_sideboards() {
    let mut t = tracker();
    start(&mut t);
    import_deck(&mut t, &[(925, 2), (950, 1), (999, 1)], Vec::new());
    assert_eq!(hint(&t, "CATA_213"), None, "dbf 999 卡库查不到");
    assert_eq!(reason(&t, "CATA_213"), None);

    // 50 + 25 + 4 × 5 + 5 = 100
    let main = [(950, 1), (925, 1), (102, 5), (BEATRIX_DBF, 1)];
    import_deck(&mut t, &main, Vec::new());
    assert_eq!(
        hint(&t, "CATA_213"),
        met(),
        "备牌区没选牌：Beatrix 本身照常计入"
    );
    import_deck(
        &mut t,
        &main,
        vec![SideboardCard {
            card: 101,
            owner: BEATRIX_DBF,
            count: 1,
        }],
    );
    assert_eq!(
        t.deck_vm()
            .expect("卡组面板")
            .cards
            .iter()
            .find(|c| c.card_id == "M_1")
            .map(|c| c.initial),
        Some(10),
        "复制已并进牌库"
    );
    assert_eq!(
        hint(&t, "CATA_213"),
        None,
        "并入的 10 张算不算起始卡组没有真机证据，不猜"
    );
    assert_eq!(reason(&t, "CATA_213"), None);
}

/// 不在对局中（没开局 / 对局已结束）这些条件没有意义，整块不出、原因为空；不是手牌条件卡的也没有原因。
/// 对局结束由解析器从 `PLAYSTATE` / `STATE=COMPLETE` 发 `gameOver`；结束前牌库 30 张、起始随从总消耗 100，
/// 两个条件都判得出满足，结束后一律不出。
#[test]
fn hand_conditions_stay_silent_outside_a_game() {
    const CONDITION_CARDS: [&str; 7] = [
        "CATA_557",
        "CATA_EVENT_002",
        "CATA_213",
        "MEND_041",
        "MEND_043",
        "JAIL_311",
        "JAIL_456",
    ];
    let mut t = tracker();
    import_deck(&mut t, &[(925, 2), (950, 1)], Vec::new());
    for id in CONDITION_CARDS {
        assert_eq!(hint(&t, id), None, "{id}：没开局");
        assert_eq!(reason(&t, id), None, "{id}：没开局");
    }

    let mut p = begun(&mut t, &my_deck_of(30, 30));
    assert_eq!(
        hint(&t, "JAIL_311"),
        met(),
        "用例前提：对局中牌库 30 张，判得出"
    );
    assert_eq!(
        hint(&t, "CATA_213"),
        met(),
        "用例前提：对局中起始随从 100 费，判得出"
    );
    assert_eq!(reason(&t, "TIME_449"), None, "“牌库里没有随从”那类不走原因");
    assert_eq!(reason(&t, "M_1"), None);

    log(
        &mut t,
        &mut p,
        "@2 PLAYSTATE=WON\n@3 PLAYSTATE=LOST\n@1 STATE=COMPLETE",
    );
    assert!(
        !t.cs.game.in_game && t.cs.game.result.is_some(),
        "用例前提：解析器发了 gameOver，对局已结束"
    );
    for id in CONDITION_CARDS {
        assert_eq!(hint(&t, id), None, "{id}：对局已结束");
        assert_eq!(reason(&t, id), None, "{id}：对局已结束");
    }
}

#[test]
fn previous_turn_spell_conditions_use_our_cast_resolution() {
    let sources = [
        "BT_110",
        "BT_114",
        "BT_115",
        "CORE_BT_115",
        "DEEP_010",
        "NX2_003",
    ];
    let mut t = tracker();
    for id in sources {
        assert_eq!(hint(&t, id), None, "{id} before game start");
    }
    let mut p = begun(&mut t, "10:S_1:1:HAND 20:FIRE_1:2:HAND 21:S_1:1:HAND");
    log(&mut t, &mut p, &cast(10));
    for id in sources {
        assert_eq!(hint(&t, id), unmet("pop.conditionLastTurnSpell", &[]));
    }
    log(&mut t, &mut p, &format!("{TO_OPP}\n{}\n{TO_ME}", cast(20)));
    for id in sources {
        assert_eq!(reason(&t, id), plain("cond.lastTurnSpell"));
        assert_eq!(
            hint(&t, id),
            Some(("pop.spellsCastLastTurn".into(), vec!["S_1".into()]))
        );
    }
    log(
        &mut t,
        &mut p,
        ">PLAY 21 0\n@21 z=PLAY\n@21 COUNTER=1\n@21 z=GRAVEYARD\n.\n@1 TURN=6\n@3 CURRENT_PLAYER=1",
    );
    for id in sources {
        assert_eq!(hint(&t, id), unmet("pop.conditionLastTurnSpell", &[]));
    }
    reconnect_gap(&mut t, 6, 2, "10:S_1:1:GRAVEYARD");
    for id in sources {
        assert_eq!(hint(&t, id), None);
    }
}

#[test]
fn marshspawn_uses_the_client_hand_tag_until_that_entity_leaves() {
    let mut t = tracker();
    let mut p = begun(&mut t, "12:CORE_BT_115:1:HAND 13:BT_115:2:HAND");
    log(&mut t, &mut p, "@13 POWERED_UP=1");
    assert_eq!(reason(&t, "BT_115"), None);
    log(&mut t, &mut p, "@12 386=1");
    let hand_reason = |t: &Tracker| {
        t.deck_vm()
            .and_then(|deck| deck.hand)
            .and_then(|hand| hand.into_iter().find(|c| c.entity_id == 12))
            .and_then(|c| c.condition_met)
    };
    assert_eq!(
        hand_reason(&t),
        Some(hm_contract::presentation::UiText::key("cond.lastTurnSpell"))
    );
    log(&mut t, &mut p, "@12 POWERED_UP=0");
    assert_eq!(hand_reason(&t), None);
    log(&mut t, &mut p, "@12 POWERED_UP=1\n@12 z=DECK\n@12 z=HAND");
    assert_eq!(hand_reason(&t), None);
}

#[test]
fn marshspawn_hand_rows_and_details_use_their_own_power_flag() {
    let mut t = tracker();
    let mut p = begun(&mut t, "12:CORE_BT_115:1:HAND 13:BT_115:1:HAND");
    log(&mut t, &mut p, "@12 386=1");
    assert_eq!(reason(&t, "BT_114"), None);
    log(&mut t, &mut p, "@13 POWERED_UP=0");
    let hand = t.deck_vm().and_then(|deck| deck.hand).unwrap();
    let flag = |entity| {
        hand.iter()
            .find(|row| row.entity_id == entity)
            .unwrap()
            .condition_met
            .clone()
    };
    assert_eq!(flag(12), Some(UiText::key("cond.lastTurnSpell")));
    assert_eq!(flag(13), None);

    let title = |card, entity| {
        let query = CardQueryContext {
            side: MatchSide::Me,
            entity_id: Some(entity),
            match_started_at: t.match_started_at().unwrap(),
        };
        t.card_related_context(card, Some(&query))
            .condition
            .and_then(|condition| condition.title_key)
    };
    assert_eq!(
        title("CORE_BT_115", 12).as_deref(),
        Some("pop.conditionMet")
    );
    assert_eq!(
        title("BT_115", 13).as_deref(),
        Some("pop.conditionLastTurnSpell"),
    );
}

#[test]
fn spellcoiler_uses_the_power_flag_for_each_current_hand_entity() {
    let id = "TSC_643";
    let mut t = tracker();
    let mut p = begun(
        &mut t,
        "12:TSC_643:1:HAND 13:TSC_643:1:HAND 14:TSC_643:2:HAND",
    );
    let check = |tracker: &Tracker, active: bool| {
        let key = active.then(|| UiText::key("pop.conditionMet"));
        let hand = tracker.deck_vm().and_then(|deck| deck.hand).unwrap();
        let match_started_at = tracker.match_started_at().unwrap();
        assert_eq!(tracker.condition_met_reason(id), None);

        for (entity_id, expected) in [(12, key), (13, None)] {
            let row = hand.iter().find(|row| row.entity_id == entity_id).unwrap();
            assert_eq!(row.condition_met, expected);
            let query = CardQueryContext {
                side: MatchSide::Me,
                entity_id: Some(entity_id),
                match_started_at,
            };
            assert_eq!(
                tracker
                    .card_related_context(id, Some(&query))
                    .condition_note,
                expected
            );
        }
        let query = CardQueryContext {
            side: MatchSide::Opp,
            entity_id: Some(14),
            match_started_at,
        };
        assert_eq!(
            tracker
                .card_related_context(id, Some(&query))
                .condition_note,
            None
        );
    };
    log(&mut t, &mut p, "@14 POWERED_UP=1\n@13 POWERED_UP=0");
    check(&t, false);
    log(&mut t, &mut p, "@12 386=1");
    check(&t, true);
    log(&mut t, &mut p, "@12 POWERED_UP=0");
    check(&t, false);
    log(&mut t, &mut p, "@12 POWERED_UP=1\n@12 z=DECK\n@12 z=HAND");
    check(&t, false);

    log(
        &mut t,
        &mut p,
        "+15 TSC_643\n:p=1\n:t=M\n:z=HAND\n:POWERED_UP=1",
    );
    let row = t
        .deck_vm()
        .and_then(|deck| deck.hand)
        .and_then(|hand| hand.into_iter().find(|row| row.entity_id == 15))
        .unwrap();
    assert_eq!(row.condition_met, Some(UiText::key("pop.conditionMet")));
}

#[test]
fn unstable_spellcaster_requires_public_spell_damage_in_the_current_turn() {
    const SOURCE: &str = "CATA_483";
    let mut t = tracker();
    let mut p = begun(&mut t, "12:CATA_483:1:HAND 13:CATA_483:1:DECK");
    log(
        &mut t,
        &mut p,
        "+30 M_1\n:p=2\n:t=M\n:z=PLAY\n\
         +20 S_1\n:p=1\n:t=S\n:z=HAND\n\
         +21 S_1\n:p=2\n:t=S\n:z=HAND\n\
         +22 M_2\n:p=1\n:t=M\n:z=PLAY\n\
         +23 S_1\n:p=1\n:t=S\n:z=HAND\n\
         +31 HERO_08\n:p=1\n:t=H\n:z=PLAY\n@2 HERO_ENTITY=31\n@1 STEP=MAIN_ACTION",
    );
    let check = |tracker: &Tracker, entity_id: i64, active: bool| {
        let expected = active.then(|| UiText::key("pop.conditionMet"));
        let hand = tracker.deck_vm().and_then(|deck| deck.hand).unwrap();
        assert_eq!(
            hand.iter()
                .find(|row| row.entity_id == entity_id)
                .unwrap()
                .condition_met,
            expected
        );
        let query = CardQueryContext {
            side: MatchSide::Me,
            entity_id: Some(entity_id),
            match_started_at: tracker.match_started_at().unwrap(),
        };
        assert_eq!(
            tracker
                .card_related_context(SOURCE, Some(&query))
                .condition_note,
            expected
        );
    };
    log(
        &mut t,
        &mut p,
        ">POWER 20 30\nMETA_DATA - Meta=DAMAGE Data=0 InfoCount=1\nInfo[0] = 30\n.",
    );
    log(
        &mut t,
        &mut p,
        ">POWER 22 30\nMETA_DATA - Meta=DAMAGE Data=1 InfoCount=1\nInfo[0] = 30\n.",
    );
    log(
        &mut t,
        &mut p,
        ">POWER 21 30\nMETA_DATA - Meta=DAMAGE Data=1 InfoCount=1\nInfo[0] = 30\n.",
    );
    log(
        &mut t,
        &mut p,
        ">PLAY 23 0\nMETA_DATA - Meta=DAMAGE Data=2 InfoCount=1\nInfo[0] = 31\n.\n\
         @23 COUNTERED=1\n>POWER 23 30\nMETA_DATA - Meta=DAMAGE Data=2 InfoCount=1\nInfo[0] = 30\n.",
    );
    check(&t, 12, false);
    log(
        &mut t,
        &mut p,
        ">PLAY 20 30\n@20 z=PLAY\n>POWER 20 30\n\
         META_DATA - Meta=DAMAGE Data=2 InfoCount=1\nInfo[0] = 30\n@30 DAMAGE=2\n.\n.\n\
         @13 z=HAND",
    );
    check(&t, 12, true);
    check(&t, 13, true);
    let reset = lines(&mut p, ">GAME_RESET 20 0\n.\n@1 STEP=MAIN_ACTION");
    assert!(reset
        .iter()
        .any(|event| matches!(event, PowerEvent::ActionRollback { .. })));
    feed(&mut t, &reset);
    check(&t, 12, false);

    log(
        &mut t,
        &mut p,
        "@12 z=DECK\n@13 z=DECK\n\
         +24 S_1\n:p=1\n:t=S\n:z=DECK\n>POWER 24 30\n\
         META_DATA - Meta=DAMAGE Data=2 InfoCount=1\nInfo[0] = 30\n.\n@13 z=HAND",
    );
    check(&t, 13, true);
    log(&mut t, &mut p, "@1 TURN=4\n@3 CURRENT_PLAYER=1");
    check(&t, 13, false);
    log(&mut t, &mut p, "@13 386=1");
    check(&t, 13, true);
}

#[test]
fn first_corrupted_uses_an_explicit_flag_for_its_current_local_hand_stay() {
    const SOURCE: &str = "BE_EVENT_104";
    let mut t = tracker();
    let mut p = begun(&mut t, "12:BE_EVENT_104:1:HAND");
    let hint = |t: &Tracker, entity| {
        t.deck_vm()
            .and_then(|deck| deck.hand)
            .and_then(|hand| hand.into_iter().find(|row| row.entity_id == entity))
            .map(|row| row.condition_met)
    };
    log(
        &mut t,
        &mut p,
        "+13\n:p=1\n:z=HAND\n+14\n:p=2\n:z=HAND\n@13 386=1\n@14 386=1",
    );
    assert_eq!(hint(&t, 13), None);
    log(&mut t, &mut p, "~13 BE_EVENT_104\n:t=M\n:COST=2");
    assert_eq!(hint(&t, 13), Some(Some(UiText::key("pop.conditionMet"))));
    assert_eq!(hint(&t, 12), Some(None));
    assert_eq!(t.condition_met_reason(SOURCE), None);
    assert_eq!(
        resource_note(&t, SOURCE, 13, MatchSide::Me),
        Some(UiText::key("pop.conditionMet"))
    );

    log(&mut t, &mut p, "~14 BE_EVENT_104\n:t=M\n:POWERED_UP=1");
    assert_eq!(resource_note(&t, SOURCE, 14, MatchSide::Opp), None);
    log(&mut t, &mut p, "@13 POWERED_UP=0");
    assert_eq!(hint(&t, 13), Some(None));
    log(&mut t, &mut p, "@13 POWERED_UP=1\n@13 z=DECK\n@13 z=HAND");
    assert_eq!(hint(&t, 13), Some(None));
}

#[test]
fn undead_death_conditions_use_only_friendly_deaths_after_the_last_turn() {
    let cards = [
        "RLK_116",
        "CORE_RLK_116",
        "RLK_123",
        "RLK_529",
        "RLK_552",
        "RLK_815",
        "RLK_829",
        "RLK_834",
        "RLK_956",
    ];
    let mut t = tracker();
    let mut p = begun(
        &mut t,
        "12:CORE_RLK_116:1:HAND 20:UNDEAD_TEST:1:PLAY 21:UNDEAD_TEST:2:PLAY 23:M_1:1:PLAY",
    );
    let expected = |tracker: &Tracker, active: bool| {
        for card in cards {
            assert_eq!(
                tracker.condition_met_reason(card),
                active.then(|| UiText::key("pop.conditionMet")),
                "{card}"
            );
        }
        let query = CardQueryContext {
            side: MatchSide::Me,
            entity_id: Some(12),
            match_started_at: tracker.match_started_at().unwrap(),
        };
        assert_eq!(
            tracker
                .card_related_context("CORE_RLK_116", Some(&query))
                .condition_note,
            active.then(|| UiText::key("pop.conditionMet")),
        );
    };
    log(
        &mut t,
        &mut p,
        &format!("{TO_OPP}\n@21 z=GRAVEYARD\n@23 z=GRAVEYARD"),
    );
    expected(&t, false);
    log(&mut t, &mut p, "@20 z=GRAVEYARD");
    expected(&t, true);
    log(&mut t, &mut p, TO_ME);
    expected(&t, true);
    log(&mut t, &mut p, "@1 TURN=6\n@3 CURRENT_PLAYER=1");
    expected(&t, false);
}

#[test]
fn discover_battlecries_highlight_only_the_friendly_minions_that_enable_them() {
    use hm_contract::types::{CardQueryContext, HighlightTargetZone};
    let mut t = tracker();
    let mut p = begun(
        &mut t,
        "12:UNG_937:1:HAND 13:BOT_419:1:HAND 14:GIL_681:2:PLAY",
    );
    let detail = |t: &Tracker, card: &str, entity| {
        t.card_related_context(
            card,
            Some(&CardQueryContext {
                side: MatchSide::Me,
                entity_id: Some(entity),
                match_started_at: t.match_started_at().unwrap(),
            }),
        )
    };
    let title =
        |t: &Tracker, card, entity| detail(t, card, entity).condition.and_then(|c| c.title_key);
    assert_eq!(
        title(&t, "UNG_937", 12).as_deref(),
        Some("pop.conditionNeedsMurloc")
    );
    assert_eq!(
        title(&t, "BOT_419", 13).as_deref(),
        Some("pop.conditionNeedsTreant")
    );

    log(
        &mut t,
        &mut p,
        &dealt("21:GIL_681:1:PLAY 22:GIL_681:1:PLAY 23:SCH_612t:1:PLAY"),
    );
    log(&mut t, &mut p, "@22 DORMANT=1");
    for (card, entity, ally) in [("UNG_937", 12, 21), ("BOT_419", 13, 23)] {
        let d = detail(&t, card, entity);
        let condition = d.condition.unwrap();
        assert_eq!(condition.title_key.as_deref(), Some("pop.conditionMet"));
        assert_eq!(condition.cards.len(), 1);
        let targets = d
            .highlight
            .unwrap()
            .targets
            .into_iter()
            .filter(|target| target.zone == HighlightTargetZone::Board)
            .map(|target| (target.side, target.entity_id))
            .collect::<Vec<_>>();
        assert_eq!(targets, [(MatchSide::Me, Some(ally))]);
    }
    log(&mut t, &mut p, "@21 z=GRAVEYARD\n@23 z=GRAVEYARD");
    assert_eq!(reason(&t, "UNG_937"), None);
    assert_eq!(reason(&t, "BOT_419"), None);
    log(&mut t, &mut p, &dealt("24:NOT_IN_DB:1:PLAY"));
    assert!(detail(&t, "UNG_937", 12).condition.is_none());
    log(&mut t, &mut p, "@12 z=PLAY");
    assert!(detail(&t, "UNG_937", 12).condition.is_none());
}

#[test]
fn mech_battlecries_highlight_the_same_public_enabler_for_all_four_printings() {
    use hm_contract::types::{CardQueryContext, HighlightTargetZone};
    let mut t = tracker();
    let mut p = begun(&mut t, "12:LOE_039:1:HAND 13:CORE_LOE_039:1:HAND 14:GVG_123:1:HAND 15:WON_033:1:HAND 16:GVG_082:2:PLAY");
    for active in [false, true] {
        if active {
            log(
                &mut t,
                &mut p,
                &dealt("21:GVG_082:1:PLAY 22:GIL_681:1:PLAY"),
            );
            log(&mut t, &mut p, "@22 DORMANT=1");
        }
        for (id, entity) in [
            ("LOE_039", 12),
            ("CORE_LOE_039", 13),
            ("GVG_123", 14),
            ("WON_033", 15),
        ] {
            let d = t.card_related_context(
                id,
                Some(&CardQueryContext {
                    side: MatchSide::Me,
                    entity_id: Some(entity),
                    match_started_at: t.match_started_at().unwrap(),
                }),
            );
            let title = d.condition.unwrap().title_key;
            if active {
                assert_eq!(title.as_deref(), Some("pop.conditionMet"));
                let ids: Vec<_> = d
                    .highlight
                    .unwrap()
                    .targets
                    .into_iter()
                    .filter(|t| t.zone == HighlightTargetZone::Board)
                    .map(|t| t.entity_id)
                    .collect();
                assert_eq!(ids, [Some(21)], "{id}");
            } else {
                assert_eq!(title.as_deref(), Some("pop.conditionNeedsMech"));
            }
        }
    }
}

#[test]
fn original_soot_spewer_only_has_fire_generation_from_27_2() {
    for (build, has_battlecry) in [
        (Some(183_433), false),
        (Some(183_876), true),
        (Some(258_741), true),
        (None, true),
    ] {
        let db = MapCardsDb {
            alias_lookup: true,
            class_lookup: true,
            gen_pool: true,
            ..MapCardsDb::from_cards(cards())
        };
        let mut t = Tracker::new(Box::new(db))
            .with_rules(Box::new(repo_rules()))
            .with_now(Box::new(|| 1_789_819_200_000));
        begun(
            &mut t,
            "12:GVG_123:1:HAND 21:GVG_082:1:PLAY 22:GVG_082:1:HAND",
        );
        t.on_power(&PowerEvent::GameMeta {
            build_number: build,
            game_type: Some("GT_RANKED".into()),
            format_type: Some("FT_WILD".into()),
            scenario_id: None,
        });
        let context = |entity_id| CardQueryContext {
            side: MatchSide::Me,
            entity_id: Some(entity_id),
            match_started_at: t.match_started_at().unwrap(),
        };
        let detail = t.card_related_context("GVG_123", Some(&context(12)));
        assert_eq!(detail.dynamic.is_some(), has_battlecry, "pool at {build:?}");
        assert_eq!(
            detail.condition.is_some(),
            has_battlecry,
            "condition at {build:?}"
        );
        assert_eq!(t.condition_met_reason("GVG_123").is_some(), has_battlecry);
        let target_is_highlighted = |highlight: Option<hm_contract::types::HighlightVM>, entity| {
            highlight.is_some_and(|highlight| {
                highlight
                    .targets
                    .iter()
                    .any(|target| target.entity_id == Some(entity))
            })
        };
        assert_eq!(target_is_highlighted(detail.highlight, 21), has_battlecry);
        let reverse = t.card_related_context("GVG_082", Some(&context(22)));
        assert_eq!(target_is_highlighted(reverse.highlight, 12), has_battlecry);
    }
}
