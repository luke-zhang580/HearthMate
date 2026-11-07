//! 第十二轮 L3b：七张手牌条件卡的条件区块与「条件已满足」原因。
//!
//! 规则用仓库真表（`data/rules/poolRules.json` 的 `deckCondition` 段，`conditionKind`）；开局（`CREATE_GAME` +
//! 天梯形状的名字行 → `GameStart` / `LocalPlayer`）、区移动与牌库张数（解析器按 HAND / DECK 区里的实体数发的
//! `counts`）经 [`PowerLogParser`] 产生后喂 [`Tracker`]，「卡组模型不可靠」由打出 `deckModel.json` `taintOnPlay`
//! 名单里的普瑞斯托女士 `SW_078` 触发，重连缺口由场景行版的快照头（重打 `CREATE_GAME`、GameEntity 已在
//! `MAIN_ACTION`）经新解析器产生。每族至少一条满足、
//! 一条不满足、一条拿不准（`None`），以及 `condition_met_reason` 的原因键；打出 / 起始卡组里有卡库查不到的牌
//! 一律 `None`（R12 预审 G3-B2 / G3-B6），卡组带 Beatrix 的 merge 备牌区时威拉诺兹不出（G3-B1）。
//!
//! 卡文（`cards_zhCN.gz.json`，build 256589）：希尔瓦娜斯的胜利「如果你使用过本牌的其他复制」、怨毒焰魔
//! 「如果你在本回合中施放过火焰法术」、威拉诺兹「如果你的套牌中随从牌的法力值消耗之和为100」、年迈的荒语者 /
//! 根心之石「如果你在上回合没有使用随从牌」、顽强的防御者 / P1CK-P0K3T「如果你的牌库中有25张或以上的牌」。

use hm_core::cards_db::CardData;
use hm_core::deckstring::{encode_deckstring, DeckDefinition, SideboardCard};
use hm_core::events::PowerEvent;
use hm_core::log::power::PowerLogParser;
use hm_core::rules::RuleSet;
use hm_core::test_support::scenario::{dealt, lines, ranked_header};
use hm_core::test_support::MapCardsDb;
use hm_core::tracker::deckstring_impl::HmDeckstring;
use hm_core::tracker::Tracker;
use hm_core::types::{DynamicRelatedKind, MatchSide, UiText};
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
        id: id.into(),
        dbf_id: dbf,
        name: format!("卡{id}"),
        cost,
        card_type: Some(card_type.into()),
        card_class: Some("NEUTRAL".into()),
        collectible: true,
        ..CardData::default()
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
        // 七张条件卡（类型 / 费用 / 学派同 HSJSON 256589）
        spell("CATA_557", 122_932, 2, None),
        card("CATA_EVENT_002", 126_847, 3, "MINION"),
        card("CATA_213", 123_151, 6, "MINION"),
        card("MEND_041", 123_478, 5, "MINION"),
        spell("MEND_043", 123_481, 3, Some("NATURE")),
        card("JAIL_311", 126_104, 4, "MINION"),
        card("JAIL_456", 127_322, 2, "MINION"),
        // 陪练
        spell("FIRE_1", 301, 2, Some("FIRE")),
        spell("FROST_1", 302, 2, Some("FROST")),
        spell("S_1", 201, 2, None),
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
        .with_deckstring(Box::new(HmDeckstring))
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

/// 把若干 dbfId 组成卡组码并手动导入（= TS 的 `importDeck`）。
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

/// U-7（G3-B2 / G3-B6）：本回合打出的牌卡库查不到时不知道它是不是火焰法术，整块不出、原因为空；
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

/// U-7（G3-B6）：上回合打出的牌卡库查不到时不知道它是不是随从，年迈的荒语者 / 根心之石整块不出、原因为空；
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
    assert!(!t.cs.counts.my_deck_known, "用例前提：没有实体进过牌库");
    assert_eq!(hint(&t, "JAIL_311"), None, "牌库张数还没观测到");
    assert_eq!(reason(&t, "JAIL_456"), None);

    let mut t = tracker();
    let mut p = begun(&mut t, &my_deck_of(30, 25));
    assert_eq!(
        (t.cs.counts.my_deck_known, t.cs.counts.my_deck),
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
    assert_eq!(t.cs.counts.my_deck, 24, "用例前提：抽走一张");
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
        t.cs.my_deck_model_tainted,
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

/// U-7（G3-B1 / G3-B6）：起始卡组里有卡库查不到的条目时不知道随从总消耗，整块不出；卡组带指挥官碧阿崔克丝的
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
