//! 计数器自动档按本局模式的可用卡池门控（用户 2026-11-07 裁定，线程 C 转达）：某枚计数器的相关卡在本局模式
//! （标准 / 经典 / 竞技场）的卡池里没有一张合法、且该侧本局没出现过任何一张相关卡时，该侧 `auto` 不出徽章；
//! Always / Never 照旧；相关卡一旦在该侧出现（打出、抽到、被生成，含「来自过去」的旧卡）就从那一帧起显示、本局
//! 不再收；对手未揭示的牌不让计数器露出；模式确定不了的（狂野、`FT_UNKNOWN`、乱斗、练习、没有对局元信息）
//! 照现行全显示；相关卡表里有卡库查不到的卡一律按可达、不门控。
//!
//! 事件全部由 [`PowerLogParser`] 从场景行产生（`test_support::scenario`）：对局类型 / 赛制走
//! `GameState.DebugPrintGame()` 的 `GameType=` / `FormatType=` 行，开局、奥秘触发、出牌、生成都是日志行形状。
//! 卡库用 [`MapCardsDb`]，相关卡各给 `set`，标准系列名单与竞技场名单由用例指定；规则表读仓库 `data/rules`，
//! 所以相关卡表就是线上那几张（奥秘触发：`DMF_109` / `MIS_914` / `TTN_088`；元素连击：`VAC_442` / `WW_025` /
//! `WW_026` / `WW_424`）。卡库里只放这两张表的全部成员与几张填充牌：别的计数器的相关卡都查不到，按可达不门控，
//! 用例只观察这两枚。

use hm_contract::counters::{CounterSide, CounterSideModes, CounterVis, SpecialCounterId};
use hm_contract::presentation::UiText;
use hm_core::cards_db::CardData;
use hm_core::counters::badges::{counter_badges, BadgeInput, BadgeSettings, UnreachableCounter};
use hm_core::events::{LiveDeckReveal, PowerEvent};
use hm_core::log::power::PowerLogParser;
use hm_core::rules::RuleSet;
use hm_core::test_support::scenario::{lines, parse, ranked_header};
use hm_core::test_support::MapCardsDb;
use hm_core::tracker::Tracker;
use std::path::PathBuf;

const MINE: CounterSide = CounterSide::Mine;
const OPP: CounterSide = CounterSide::Opp;

/// 用例卡库的「标准系列」名单（只是用例自己的名单，不代表真实轮换）。
const STANDARD: &[&str] = &["CORE", "TIME_TRAVEL", "BE"];

/// 一张卡面：可收藏、带系列。
fn card(id: &str, dbf_id: i64, card_type: &str, set: &str) -> CardData {
    CardData {
        set: Some(set.into()),
        ..hm_core::test_support::scenario::named_card(3, id, dbf_id, card_type)
    }
}

/// 用例卡库：奥秘触发表与元素连击表的全部成员（系列都不在 [`STANDARD`]、也不是 `VANILLA`），一张奥秘，
/// 一张元素随从，几张通用计数器的激活牌（系列同样不在 [`STANDARD`]），一张填充牌。
fn cards() -> Vec<CardData> {
    let mut secret = card("EX1_610", 1001, "SPELL", "EXPERT1");
    secret.mechanics = Some(vec!["SECRET".into()]);
    let mut elemental = card("ELEM_1", 1002, "MINION", "CORE");
    elemental.races = Some(vec!["ELEMENTAL".into()]);
    vec![
        card("DMF_109", 1101, "MINION", "DARKMOON_FAIRE"),
        card("MIS_914", 1102, "MINION", "WHIZBANGS_WORKSHOP"),
        card("TTN_088", 1103, "MINION", "TITANS"),
        card("VAC_442", 1201, "MINION", "ISLAND_VACATION"),
        card("WW_025", 1202, "MINION", "WILD_WEST"),
        card("WW_026", 1203, "MINION", "WILD_WEST"),
        card("WW_424", 1204, "MINION", "WILD_WEST"),
        card("EDR_477", 1301, "MINION", "EMERALD_DREAM"),
        card("AT_120", 1302, "MINION", "TGT"),
        card("EDR_941", 1303, "SPELL", "EMERALD_DREAM"),
        card("EDR_430", 1304, "MINION", "EMERALD_DREAM"),
        card("AV_265", 1305, "MINION", "ALTERAC_VALLEY"),
        secret,
        elemental,
        card("FILLER_1", 1401, "MINION", "CORE"),
    ]
}

/// 把卡库里某张卡的系列改掉（比如把一张相关卡挪进标准 / `VANILLA`）。
fn with_set(mut cards: Vec<CardData>, id: &str, set: &str) -> Vec<CardData> {
    let card = cards.iter_mut().find(|c| c.id == id).expect(id);
    card.set = Some(set.into());
    cards
}

/// 卡库：标准按 [`STANDARD`] 判，竞技场名单由用例给（`None` = 名单拿不准）。
fn db(cards: Vec<CardData>, arena: Option<&[&str]>) -> MapCardsDb {
    MapCardsDb {
        alias_lookup: true,
        standard_set_names: Some(STANDARD.iter().map(|s| (*s).to_owned()).collect()),
        arena_set_names: arena.map(|sets| sets.iter().map(|s| (*s).to_owned()).collect()),
        ..MapCardsDb::from_cards(cards)
    }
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

fn feed(t: &mut Tracker, evs: &[PowerEvent]) {
    t.feed_power_events(evs, false, true);
}

/// 定义块最后一行是续行时补一条 STEP，让解析器封口（与 `r12_condition_hints.rs` 的同名帮手一样）。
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

/// 解析器开一局：`CREATE_GAME`、两名玩家、天梯形状的名字行（本地 = 1，解析器自己发 `LocalPlayer`），再按
/// `game_type` / `format_type` 打 `GameState.DebugPrintGame()` 的 `GameType=` / `FormatType=` 行（`None` = 日志里
/// 没有这一行），然后到第 3 回合（我方行动）。
fn begun(
    db: MapCardsDb,
    game_type: Option<&str>,
    format_type: Option<&str>,
) -> (Tracker, PowerLogParser) {
    let mut t = Tracker::new(Box::new(db))
        .with_now(Box::new(|| 1_789_819_200_000))
        .with_rules(Box::new(repo_rules()));
    let mut p = PowerLogParser::new();
    feed(&mut t, &ranked_header(&mut p));
    let mut meta = Vec::new();
    if let Some(game_type) = game_type {
        parse(&mut p, &mut meta, "Game", &format!("GameType={game_type}"));
    }
    if let Some(format_type) = format_type {
        parse(
            &mut p,
            &mut meta,
            "Game",
            &format!("FormatType={format_type}"),
        );
    }
    feed(&mut t, &meta);
    log(
        &mut t,
        &mut p,
        "@1 STEP=MAIN_READY\n@1 TURN=3\n@2 CURRENT_PLAYER=1",
    );
    (t, p)
}

/// 一局标准天梯。
fn standard(db: MapCardsDb) -> (Tracker, PowerLogParser) {
    begun(db, Some("GT_RANKED"), Some("FT_STANDARD"))
}

/// 我方一张奥秘（实体 70）进奥秘区并触发：我方的「奥秘触发次数」变成 1。
const MY_SECRET_TRIGGERS: &str =
    "+70 EX1_610\n:t=S\n:p=1\n:z=SECRET\n>TRIGGER 70 0 SECRET\n@70 z=GRAVEYARD\n.";

/// 对手连两个回合各打出一张元素随从（手里身份未知的实体 20 / 21，打出时亮出身份）：对手的元素连击到 2，
/// 再回到我方第 7 回合。
const OPP_TWO_ELEMENTAL_TURNS: &str = "+20\n:p=2\n:z=HAND\n+21\n:p=2\n:z=HAND
@1 TURN=4\n@2 CURRENT_PLAYER=0\n@3 CURRENT_PLAYER=1
~20 ELEM_1\n:t=M\n>PLAY 20 0\n@20 z=PLAY\n.
@1 TURN=5\n@3 CURRENT_PLAYER=0\n@2 CURRENT_PLAYER=1
@1 TURN=6\n@2 CURRENT_PLAYER=0\n@3 CURRENT_PLAYER=1
~21 ELEM_1\n:t=M\n>PLAY 21 0\n@21 z=PLAY\n.
@1 TURN=7\n@3 CURRENT_PLAYER=0\n@2 CURRENT_PLAYER=1";

/// 计数器模块开、三态全 auto。
fn auto_settings() -> BadgeSettings {
    BadgeSettings {
        show_counters: true,
        ..BadgeSettings::default()
    }
}

/// 该计数器该侧出不出徽章，出的话数值文案是什么（构筑对局中，tracker 的「按模式收起」清单照宿主同口径叠上）。
fn badge_with(
    t: &Tracker,
    settings: &BadgeSettings,
    id: SpecialCounterId,
    side: CounterSide,
) -> Option<UiText> {
    let vm = t.counters_vm().expect("对局中");
    let unreachable = t.unreachable_counters();
    let extra = t.extra_counters();
    counter_badges(&BadgeInput {
        counters: Some(&vm),
        settings,
        in_game: true,
        game_type: t.cs.meta.game_type.as_deref().or(Some("GT_RANKED")),
        my_class: None,
        opp_class: None,
        my_deck_left: None,
        opp_deck_left: 30,
        my_spell_results_lost: false,
        opp_spell_results_lost: false,
        history_gap: None,
        turn: t.game_vm().turn,
        unknown: &[],
        unreachable: &unreachable,
        my_starship_pool: t.has_starship_pool(true),
        opp_starship_pool: t.has_starship_pool(false),
        extra: Some(&extra),
    })
    .into_iter()
    .find(|b| b.id == id && b.side == side)
    .map(|b| b.text)
}

/// [`badge_with`] 的全 auto 版。
fn badge(t: &Tracker, id: SpecialCounterId, side: CounterSide) -> Option<UiText> {
    badge_with(t, &auto_settings(), id, side)
}

fn gated(id: SpecialCounterId, side: CounterSide) -> UnreachableCounter {
    UnreachableCounter { id, side }
}

/* ───────────── 标准局：相关卡全在标准之外 ───────────── */

/// 标准局里我方奥秘触发过一次：三张激活牌（黑暗月光节 / 威兹班的工坊 / 泰坦诸神）都不在标准，两侧都不出；
/// 同一局若其中一张的系列在标准名单里，照旧显示。
#[test]
fn standard_game_hides_secrets_triggered_when_no_related_card_is_legal() {
    let (mut t, mut p) = standard(db(cards(), None));
    log(&mut t, &mut p, MY_SECRET_TRIGGERS);
    let vm = t.counters_vm().expect("对局中");
    assert_eq!(
        (vm.my_secrets_triggered, vm.opp_secrets_triggered),
        (Some(1), Some(0)),
        "用例前提：我方奥秘触发了一次"
    );
    let unreachable = t.unreachable_counters();
    assert!(unreachable.contains(&gated(SpecialCounterId::SecretsTriggered, MINE)));
    assert!(unreachable.contains(&gated(SpecialCounterId::SecretsTriggered, OPP)));
    assert_eq!(
        badge(&t, SpecialCounterId::SecretsTriggered, MINE),
        None,
        "有值也不出：相关卡在标准局都用不了"
    );
    assert_eq!(badge(&t, SpecialCounterId::SecretsTriggered, OPP), None);

    let (mut t, mut p) = standard(db(with_set(cards(), "MIS_914", "BE"), None));
    log(&mut t, &mut p, MY_SECRET_TRIGGERS);
    assert!(
        !t.unreachable_counters()
            .iter()
            .any(|u| u.id == SpecialCounterId::SecretsTriggered),
        "一张相关卡的系列在标准名单里：可达"
    );
    assert_eq!(
        badge(&t, SpecialCounterId::SecretsTriggered, MINE),
        Some(UiText::raw("1"))
    );
}

/// 标准局里对手连两回合打出元素：对手侧的元素连击本来按「连 2 回合」自动亮，四张激活牌都不在标准 → 不出。
#[test]
fn standard_game_hides_the_opponent_elemental_streak() {
    let (mut t, mut p) = standard(db(cards(), None));
    log(&mut t, &mut p, OPP_TWO_ELEMENTAL_TURNS);
    let vm = t.counters_vm().expect("对局中");
    assert_eq!(vm.opp_elemental_streak, 2, "用例前提：对手连击到 2");
    assert!(t
        .unreachable_counters()
        .contains(&gated(SpecialCounterId::ElementalStreak, OPP)));
    assert_eq!(badge(&t, SpecialCounterId::ElementalStreak, OPP), None);

    // 对照：狂野局同一段日志照旧亮
    let (mut t, mut p) = begun(db(cards(), None), Some("GT_RANKED"), Some("FT_WILD"));
    log(&mut t, &mut p, OPP_TWO_ELEMENTAL_TURNS);
    assert!(t.unreachable_counters().is_empty());
    assert_eq!(
        badge(&t, SpecialCounterId::ElementalStreak, OPP),
        Some(UiText::raw("2"))
    );
}

/* ───────────── 出现过：从那一帧起显示、本局不再收 ───────────── */

/// 「来自过去」：标准局里一张相关卡（`DMF_109`）被生成进我方手牌 → 我方侧从那一帧起出；之后把它弃掉也不收；
/// 对手侧仍不出（对手没出现过）。
#[test]
fn a_related_card_generated_into_my_hand_lifts_my_side_and_stays_lifted_after_discard() {
    let (mut t, mut p) = standard(db(cards(), None));
    log(&mut t, &mut p, MY_SECRET_TRIGGERS);
    assert_eq!(badge(&t, SpecialCounterId::SecretsTriggered, MINE), None);

    // 某个效果（实体 90）把一张旧卡生成进我方手牌
    log(
        &mut t,
        &mut p,
        "+90 FILLER_1\n:t=M\n:p=1\n:z=PLAY\n>POWER 90 0\n+40 DMF_109\n:t=M\n:p=1\n:z=HAND\n:CREATOR=90\n.",
    );
    assert_eq!(
        t.cs.my_hand.get(&40).map(String::as_str),
        Some("DMF_109"),
        "用例前提：生成的牌在我方手里"
    );
    let unreachable = t.unreachable_counters();
    assert!(
        !unreachable.contains(&gated(SpecialCounterId::SecretsTriggered, MINE)),
        "我方出现过相关卡：不再收"
    );
    assert!(
        unreachable.contains(&gated(SpecialCounterId::SecretsTriggered, OPP)),
        "对手没出现过：对手侧照收"
    );
    assert_eq!(
        badge(&t, SpecialCounterId::SecretsTriggered, MINE),
        Some(UiText::raw("1"))
    );
    assert_eq!(badge(&t, SpecialCounterId::SecretsTriggered, OPP), None);

    // 弃掉它（手牌 → 墓地，不是打出）：本局不再收
    log(&mut t, &mut p, "@40 z=GRAVEYARD");
    assert!(t.cs.my_hand.get(&40).is_none(), "用例前提：已离手");
    assert!(!t
        .unreachable_counters()
        .contains(&gated(SpecialCounterId::SecretsTriggered, MINE)));
    assert_eq!(
        badge(&t, SpecialCounterId::SecretsTriggered, MINE),
        Some(UiText::raw("1"))
    );
}

/// 同上，之后把生成的相关卡打出：打出记录是粘性的，本局不再收。生成进我方牌库（还没抽到）同样算出现过。
#[test]
fn a_related_card_generated_then_played_or_shuffled_into_my_deck_counts_as_appeared() {
    let (mut t, mut p) = standard(db(cards(), None));
    log(&mut t, &mut p, MY_SECRET_TRIGGERS);
    log(
        &mut t,
        &mut p,
        "+90 FILLER_1\n:t=M\n:p=1\n:z=PLAY\n>POWER 90 0\n+40 DMF_109\n:t=M\n:p=1\n:z=HAND\n:CREATOR=90\n.",
    );
    log(&mut t, &mut p, ">PLAY 40 0\n@40 z=PLAY\n.");
    assert_eq!(
        t.cs.played.mine.get("DMF_109"),
        Some(&1),
        "用例前提：打出记录在账"
    );
    assert!(!t
        .unreachable_counters()
        .contains(&gated(SpecialCounterId::SecretsTriggered, MINE)));
    assert_eq!(
        badge(&t, SpecialCounterId::SecretsTriggered, MINE),
        Some(UiText::raw("1"))
    );

    // 另一局：相关卡被洗进我方牌库、还没抽到
    let (mut t, mut p) = standard(db(cards(), None));
    log(&mut t, &mut p, MY_SECRET_TRIGGERS);
    log(
        &mut t,
        &mut p,
        "+90 FILLER_1\n:t=M\n:p=1\n:z=PLAY\n>POWER 90 0\n+41 TTN_088\n:t=M\n:p=1\n:z=DECK\n:CREATOR=90\n.",
    );
    assert_eq!(
        t.cs.my_deck_origin.get(&41).map(String::as_str),
        Some("TTN_088"),
        "用例前提：入库的已知身份在账"
    );
    assert!(!t
        .unreachable_counters()
        .contains(&gated(SpecialCounterId::SecretsTriggered, MINE)));
    assert_eq!(
        badge(&t, SpecialCounterId::SecretsTriggered, MINE),
        Some(UiText::raw("1"))
    );
}

/// 对手手里一张身份未知的牌不让对手侧露出；对手打出一张相关卡（`WW_025`）之后对手侧出，本局不再收。
#[test]
fn an_unrevealed_opponent_card_keeps_the_gate_and_a_played_related_card_lifts_it() {
    let (mut t, mut p) = standard(db(cards(), None));
    log(&mut t, &mut p, OPP_TWO_ELEMENTAL_TURNS);
    // 对手摸到一张我方看不见身份的牌（实体 30）
    log(&mut t, &mut p, "+30\n:p=2\n:z=HAND");
    assert!(
        t.cs.opp_hand.get(&30).is_some_and(|r| r.card_id.is_none()),
        "用例前提：对手手里有一张身份未知的牌"
    );
    assert!(t
        .unreachable_counters()
        .contains(&gated(SpecialCounterId::ElementalStreak, OPP)));
    assert_eq!(badge(&t, SpecialCounterId::ElementalStreak, OPP), None);

    // 对手回合：那张牌亮出是相关卡并打出
    log(
        &mut t,
        &mut p,
        "@1 TURN=8\n@2 CURRENT_PLAYER=0\n@3 CURRENT_PLAYER=1",
    );
    log(
        &mut t,
        &mut p,
        "~30 WW_025\n:t=M\n>PLAY 30 0\n@30 z=PLAY\n.",
    );
    assert_eq!(
        t.cs.played.opp.get("WW_025"),
        Some(&1),
        "用例前提：对手的打出走到了 opp_played"
    );
    assert!(!t
        .unreachable_counters()
        .contains(&gated(SpecialCounterId::ElementalStreak, OPP)));
    assert!(
        badge(&t, SpecialCounterId::ElementalStreak, OPP).is_some(),
        "对手出现过相关卡：对手侧显示"
    );
    assert!(
        t.unreachable_counters()
            .contains(&gated(SpecialCounterId::ElementalStreak, MINE)),
        "出现过只算那一方：对手打出的相关卡不让我方侧松开"
    );
}

/* ───────────── 模式确定不了：照旧 ───────────── */

/// 狂野、`FT_UNKNOWN`、乱斗、练习（带 `FT_STANDARD` 也不算）、没有任何对局元信息：清单为空，奥秘触发次数照现行
/// 有值即显示。
#[test]
fn modes_without_a_known_card_pool_keep_the_current_behaviour() {
    let cases: [(Option<&str>, Option<&str>); 6] = [
        (Some("GT_RANKED"), Some("FT_WILD")),
        (Some("GT_RANKED"), Some("FT_UNKNOWN")),
        (Some("GT_RANKED"), None),
        (Some("GT_TAVERNBRAWL"), Some("FT_WILD")),
        (Some("GT_VS_AI"), Some("FT_STANDARD")),
        (None, None),
    ];
    for (game_type, format_type) in cases {
        let (mut t, mut p) = begun(db(cards(), None), game_type, format_type);
        log(&mut t, &mut p, MY_SECRET_TRIGGERS);
        assert!(
            t.unreachable_counters().is_empty(),
            "{game_type:?} / {format_type:?}：不门控"
        );
        assert_eq!(
            badge(&t, SpecialCounterId::SecretsTriggered, MINE),
            Some(UiText::raw("1")),
            "{game_type:?} / {format_type:?}：照旧显示"
        );
    }
}

/* ───────────── 经典 / 竞技场 ───────────── */

/// 经典局只有 `VANILLA` 系列可达：相关卡没有一张是 `VANILLA` → 不出；把一张改成 `VANILLA` → 出。
#[test]
fn classic_game_reaches_only_the_vanilla_set() {
    let (mut t, mut p) = begun(db(cards(), None), Some("GT_RANKED"), Some("FT_CLASSIC"));
    log(&mut t, &mut p, MY_SECRET_TRIGGERS);
    assert!(t
        .unreachable_counters()
        .contains(&gated(SpecialCounterId::SecretsTriggered, MINE)));
    assert_eq!(badge(&t, SpecialCounterId::SecretsTriggered, MINE), None);

    let (mut t, mut p) = begun(
        db(with_set(cards(), "DMF_109", "VANILLA"), None),
        Some("GT_RANKED"),
        Some("FT_CLASSIC"),
    );
    log(&mut t, &mut p, MY_SECRET_TRIGGERS);
    assert!(!t
        .unreachable_counters()
        .contains(&gated(SpecialCounterId::SecretsTriggered, MINE)));
    assert_eq!(
        badge(&t, SpecialCounterId::SecretsTriggered, MINE),
        Some(UiText::raw("1"))
    );
}

/// 竞技场按卡库的赛季名单判：名单里没有任何相关卡的系列 → 不出；名单含其中一张的系列 → 出；
/// 卡库说名单拿不准（`None`）→ 不门控、照旧出。地下竞技场同一口径。
#[test]
fn arena_game_follows_the_season_list_only_when_the_list_is_trusted() {
    for game_type in ["GT_ARENA", "GT_UNDERGROUND_ARENA"] {
        let (mut t, mut p) = begun(db(cards(), Some(&["CORE", "BE"])), Some(game_type), None);
        log(&mut t, &mut p, MY_SECRET_TRIGGERS);
        assert!(
            t.unreachable_counters()
                .contains(&gated(SpecialCounterId::SecretsTriggered, MINE)),
            "{game_type}：名单里没有相关卡的系列"
        );
        assert_eq!(badge(&t, SpecialCounterId::SecretsTriggered, MINE), None);
    }

    let (mut t, mut p) = begun(
        db(cards(), Some(&["CORE", "TITANS"])),
        Some("GT_ARENA"),
        None,
    );
    log(&mut t, &mut p, MY_SECRET_TRIGGERS);
    assert!(
        !t.unreachable_counters()
            .iter()
            .any(|u| u.id == SpecialCounterId::SecretsTriggered),
        "泰坦诸神在名单里：可达（元素连击的四张仍不在名单里，那枚照收）"
    );
    assert_eq!(
        badge(&t, SpecialCounterId::SecretsTriggered, MINE),
        Some(UiText::raw("1"))
    );

    let (mut t, mut p) = begun(db(cards(), None), Some("GT_ARENA"), None);
    log(&mut t, &mut p, MY_SECRET_TRIGGERS);
    assert!(
        t.unreachable_counters().is_empty(),
        "赛季名单拿不准：不门控"
    );
    assert_eq!(
        badge(&t, SpecialCounterId::SecretsTriggered, MINE),
        Some(UiText::raw("1"))
    );
}

/* ───────────── 三态与豁免 ───────────── */

/// 设成 Always 的计数器不受门控、Never 照旧不出；与具体卡无关的通用计数器（英雄技能次数、友方随从阵亡）即使
/// 激活牌全在标准之外也照旧按值显示、不进清单。
#[test]
fn always_and_never_ignore_the_gate_and_generic_counters_are_exempt() {
    let (mut t, mut p) = standard(db(cards(), None));
    log(&mut t, &mut p, MY_SECRET_TRIGGERS);
    let mut settings = auto_settings();
    settings.counter_modes.insert(
        SpecialCounterId::SecretsTriggered,
        CounterSideModes {
            mine: CounterVis::Always,
            opp: CounterVis::Never,
        },
    );
    assert_eq!(
        badge_with(&t, &settings, SpecialCounterId::SecretsTriggered, MINE),
        Some(UiText::raw("1")),
        "Always 不受门控影响"
    );
    assert_eq!(
        badge_with(&t, &settings, SpecialCounterId::SecretsTriggered, OPP),
        None,
        "Never 照旧不出"
    );

    // 通用计数器：用过两次英雄技能（本地玩家实体 2 的标签）、我方一个随从阵亡
    log(&mut t, &mut p, "@2 NUM_TIMES_HERO_POWER_USED_THIS_GAME=2");
    log(
        &mut t,
        &mut p,
        "+50 FILLER_1\n:t=M\n:p=1\n:z=PLAY\n@50 z=GRAVEYARD",
    );
    let vm = t.counters_vm().expect("对局中");
    assert_eq!(
        (vm.my_hero_power, vm.my_minions_died),
        (2, 1),
        "用例前提：两枚通用计数器都有值"
    );
    let unreachable = t.unreachable_counters();
    assert!(!unreachable
        .iter()
        .any(|u| matches!(u.id, SpecialCounterId::HeroPower | SpecialCounterId::Died)));
    assert_eq!(
        badge(&t, SpecialCounterId::HeroPower, MINE),
        None,
        "不受赛制门控，但 Auto 仍需该侧的英雄技能协同牌"
    );
    settings.counter_modes.insert(
        SpecialCounterId::HeroPower,
        CounterSideModes {
            mine: CounterVis::Always,
            opp: CounterVis::Never,
        },
    );
    assert_eq!(
        badge_with(&t, &settings, SpecialCounterId::HeroPower, MINE),
        Some(UiText::raw("2")),
        "Always 保留真实数值"
    );
    assert!(badge(&t, SpecialCounterId::Died, MINE).is_some());
}

/* ───────────── 拿不准：不门控 ───────────── */

/// 相关卡表里有一张卡库查不到（`TTN_088` 不在卡库）：这枚计数器按可达，不门控。
#[test]
fn an_unknown_related_card_keeps_the_counter_reachable() {
    let cards: Vec<CardData> = cards().into_iter().filter(|c| c.id != "TTN_088").collect();
    let (mut t, mut p) = standard(db(cards, None));
    log(&mut t, &mut p, MY_SECRET_TRIGGERS);
    assert!(
        !t.unreachable_counters()
            .iter()
            .any(|u| u.id == SpecialCounterId::SecretsTriggered),
        "有一张查不到：拿不准不门控"
    );
    assert_eq!(
        badge(&t, SpecialCounterId::SecretsTriggered, MINE),
        Some(UiText::raw("1"))
    );
}

/// 只在已观察手牌/出牌里出现过的对手身份才能解开模式门控。
#[test]
fn public_opponent_identity_stays_seen_after_discard_shuffle_and_transform() {
    for end in [
        "@30 z=GRAVEYARD",
        "@30 z=DECK",
        "!30 FILLER_1\n:t=M\n:p=2\n:z=HAND",
    ] {
        let (mut t, mut p) = standard(db(cards(), None));
        log(&mut t, &mut p, "+90 WW_025\n:t=M\n:p=1\n:z=PLAY\n+30\n:p=2\n:z=HAND\n:CREATOR=90\n+31 WW_025\n:t=M\n:p=2\n:z=DECK");
        assert!(
            t.unreachable_counters()
                .contains(&gated(SpecialCounterId::ElementalStreak, OPP)),
            "创建者与对手库中身份都不是公开手牌"
        );
        assert!(t
            .cs
            .opp_hand
            .get(&30)
            .is_some_and(|card| card.card_id.is_none()));
        log(&mut t, &mut p, "~30 WW_025\n:t=M\n:p=2\n:z=HAND");
        assert!(!t
            .unreachable_counters()
            .contains(&gated(SpecialCounterId::ElementalStreak, OPP)));
        log(&mut t, &mut p, end);
        assert!(
            !t.cs.played.opp.contains_key("WW_025"),
            "此反例没有打出相关卡"
        );
        assert!(
            !t.unreachable_counters()
                .contains(&gated(SpecialCounterId::ElementalStreak, OPP)),
            "{end} 不撤销本局公开事实"
        );
        assert!(
            t.unreachable_counters()
                .contains(&gated(SpecialCounterId::ElementalStreak, MINE)),
            "我方场上创建者不算我方手牌或打出"
        );
    }
}

#[test]
fn observed_hand_identity_tracks_real_owner_and_survives_control_change() {
    let (mut t, mut p) = standard(db(cards(), None));
    log(&mut t, &mut p, "+30 WW_025\n:t=M\n:p=2\n:z=HAND");
    assert!(!t
        .unreachable_counters()
        .contains(&gated(SpecialCounterId::ElementalStreak, OPP)));
    assert!(t
        .unreachable_counters()
        .contains(&gated(SpecialCounterId::ElementalStreak, MINE)));
    log(&mut t, &mut p, "@30 p=1");
    assert_eq!(t.cs.my_hand.get(&30).map(String::as_str), Some("WW_025"));
    for side in [MINE, OPP] {
        assert!(!t
            .unreachable_counters()
            .contains(&gated(SpecialCounterId::ElementalStreak, side)));
    }
    log(
        &mut t,
        &mut p,
        "!30 FILLER_1\n:t=M\n:p=1\n:z=HAND\n@30 z=REMOVEDFROMGAME",
    );
    for side in [MINE, OPP] {
        assert!(
            !t.unreachable_counters()
                .contains(&gated(SpecialCounterId::ElementalStreak, side)),
            "转控与变形不删除两方实际见过的身份"
        );
    }
}

fn restore_mode(t: &mut Tracker, p: &mut PowerLogParser) {
    let mut events = Vec::new();
    parse(p, &mut events, "Game", "GameType=GT_RANKED");
    parse(p, &mut events, "Game", "FormatType=FT_STANDARD");
    feed(t, &events);
}

fn reconnect_events(p: &mut PowerLogParser) -> Vec<PowerEvent> {
    let mut events = lines(p, "CREATE_GAME\nGameEntity EntityID=1\n:TURN=3\n:STEP=MAIN_ACTION\nPlayer EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]\n:t=PLAYER\n:CURRENT_PLAYER=1\nPlayer EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]\n:t=PLAYER\n+30\n:p=2\n:z=DECK\n@1 STEP=MAIN_ACTION");
    parse(p, &mut events, "Game", "PlayerID=1, PlayerName=Alice#111");
    parse(
        p,
        &mut events,
        "Game",
        "PlayerID=2, PlayerName=UNKNOWN HUMAN PLAYER",
    );
    assert!(events.iter().any(|event| matches!(
        event,
        PowerEvent::GameStart {
            reconnect: Some(true),
            ..
        }
    )));
    events
}

#[test]
fn seen_identity_survives_both_same_game_reconnect_paths() {
    for leave in [false, true] {
        let (mut t, mut p) = standard(db(cards(), None));
        t.on_scene(Some("GAMEPLAY".into()));
        log(
            &mut t,
            &mut p,
            "+30 WW_025\n:t=M\n:p=2\n:z=HAND\n@30 z=DECK",
        );
        assert!(!t
            .unreachable_counters()
            .contains(&gated(SpecialCounterId::ElementalStreak, OPP)));
        if leave {
            t.on_scene(Some("HUB".into()));
            assert!(t.cs.counter_seen.opp.is_empty());
            t.on_scene(Some("GAMEPLAY".into()));
        }
        let mut p = PowerLogParser::new();
        feed(&mut t, &reconnect_events(&mut p));
        restore_mode(&mut t, &mut p);
        assert!(t.history_gap().is_some());
        assert!(
            !t.unreachable_counters()
                .contains(&gated(SpecialCounterId::ElementalStreak, OPP)),
            "leave={leave}: 历史缺口不撤销此前公开的身份"
        );
        assert!(t
            .unreachable_counters()
            .contains(&gated(SpecialCounterId::ElementalStreak, MINE)));
    }
}

#[test]
fn a_new_game_does_not_keep_observed_counter_identities() {
    let (mut t, mut p) = standard(db(cards(), None));
    log(
        &mut t,
        &mut p,
        "+30 WW_025\n:t=M\n:p=2\n:z=HAND\n@30 z=DECK",
    );
    assert!(!t.cs.counter_seen.opp.is_empty());
    let mut p = PowerLogParser::new();
    let events = ranked_header(&mut p);
    assert!(events.iter().any(|event| matches!(
        event,
        PowerEvent::GameStart {
            reconnect: None,
            ..
        }
    )));
    feed(&mut t, &events);
    restore_mode(&mut t, &mut p);
    assert!(t.cs.counter_seen.mine.is_empty());
    assert!(t.cs.counter_seen.opp.is_empty());
    assert!(t
        .unreachable_counters()
        .contains(&gated(SpecialCounterId::ElementalStreak, OPP)));
}

#[test]
fn action_rollback_keeps_an_identity_that_was_publicly_observed() {
    let (mut t, mut p) = standard(db(cards(), None));
    log(
        &mut t,
        &mut p,
        "+20 FILLER_1\n:t=M\n:p=1\n:z=HAND\n+30\n:p=2\n:z=HAND",
    );
    let events = lines(
        &mut p,
        ">PLAY 20 0\n@20 z=PLAY\n~30 WW_025\n:t=M\n:p=2\n:z=HAND\n@30 z=DECK\n.",
    );
    assert!(events
        .iter()
        .any(|event| matches!(event, PowerEvent::ActionCheckpoint { .. })));
    feed(&mut t, &events);
    assert!(!t
        .unreachable_counters()
        .contains(&gated(SpecialCounterId::ElementalStreak, OPP)));
    let events = lines(&mut p, ">GAME_RESET 20 0\n>PLAY 20 0\n@20 z=PLAY\n.\n.");
    assert!(events
        .iter()
        .any(|event| matches!(event, PowerEvent::ActionRollback { .. })));
    feed(&mut t, &events);
    assert!(!t
        .unreachable_counters()
        .contains(&gated(SpecialCounterId::ElementalStreak, OPP)));
    assert!(!t.cs.played.opp.contains_key("WW_025"));
}

#[test]
fn schools_dragons_and_two_mana_use_their_related_tables() {
    use hm_core::tracker::rules_api::{CounterTable, RulesProvider};
    for (id, table) in [
        (SpecialCounterId::Schools, CounterTable::SchoolCounterCards),
        (SpecialCounterId::Dragons, CounterTable::DragonCounterCards),
        (SpecialCounterId::TwoMana, CounterTable::TwoManaCounterCards),
    ] {
        let rules = repo_rules();
        let ids = rules.counter_table_ids(table);
        assert!(!ids.is_empty());
        let all_old: Vec<_> = ids
            .iter()
            .enumerate()
            .map(|(index, id)| card(id, 5000 + index as i64, "MINION", "OLD_SET"))
            .collect();
        let (t, _) = standard(db(all_old.clone(), None));
        for side in [MINE, OPP] {
            assert!(
                t.unreachable_counters().contains(&gated(id, side)),
                "{id:?} 必须受模式门控"
            );
        }
        let (mut t, mut p) = standard(db(all_old, None));
        log(
            &mut t,
            &mut p,
            &format!("+30 {}\n:t=M\n:p=2\n:z=HAND", ids[0]),
        );
        assert!(!t.unreachable_counters().contains(&gated(id, OPP)));
        assert!(t.unreachable_counters().contains(&gated(id, MINE)));
    }
}

#[test]
fn imported_decks_and_setup_deck_ids_are_not_an_observed_appearance() {
    use hm_core::deckstring::DeckDefinition;
    use hm_core::test_support::scenario::deck_code;
    let mut t = Tracker::new(Box::new(db(cards(), None))).with_rules(Box::new(repo_rules()));
    let mut p = PowerLogParser::new();
    feed(&mut t, &ranked_header(&mut p));
    log(&mut t, &mut p, "+30 WW_025\n:t=M\n:p=1\n:z=DECK");
    restore_mode(&mut t, &mut p);
    let code = deck_code(&DeckDefinition {
        heroes: vec![637],
        format: 2,
        cards: vec![(1202, 1), (1401, 29)],
        ..DeckDefinition::default()
    });
    t.set_active_deck(&code).expect("真实卡组码解码");
    t.import_opponent_deck(&code).expect("真实对手卡组码解码");
    assert!(t.cs.history.opp_deck_imported);
    restore_mode(&mut t, &mut p);
    assert_eq!(t.cs.meta.game_type.as_deref(), Some("GT_RANKED"));
    assert_eq!(t.cs.meta.format_type.as_deref(), Some("FT_STANDARD"));
    for side in [MINE, OPP] {
        assert!(
            t.unreachable_counters()
                .contains(&gated(SpecialCounterId::ElementalStreak, side)),
            "初始牌库与导入不是本局观察: side={side:?}"
        );
    }
    log(
        &mut t,
        &mut p,
        "@1 STEP=MAIN_READY\n@1 TURN=3\n@2 CURRENT_PLAYER=1\n@30 z=HAND",
    );
    assert!(!t
        .unreachable_counters()
        .contains(&gated(SpecialCounterId::ElementalStreak, MINE)));
    assert!(t
        .unreachable_counters()
        .contains(&gated(SpecialCounterId::ElementalStreak, OPP)));
}

#[test]
fn a_live_show_of_the_same_initial_deck_identity_is_an_observation() {
    let mut t = Tracker::new(Box::new(db(cards(), None))).with_rules(Box::new(repo_rules()));
    let mut p = PowerLogParser::new();
    feed(&mut t, &ranked_header(&mut p));
    log(&mut t, &mut p, "+30 WW_025\n:t=M\n:p=1\n:z=DECK");
    restore_mode(&mut t, &mut p);
    assert_eq!(t.cs.meta.format_type.as_deref(), Some("FT_STANDARD"));
    assert!(t
        .unreachable_counters()
        .contains(&gated(SpecialCounterId::ElementalStreak, MINE)));
    log(&mut t, &mut p, "+91 FILLER_1\n:t=M\n:p=1\n:z=HAND");
    assert!(
        t.unreachable_counters()
            .contains(&gated(SpecialCounterId::ElementalStreak, MINE)),
        "无关手牌不能把初始牌库账本带入观察史"
    );
    let events = lines(&mut p, ">POWER 91 0\n~30 WW_025\n:t=M\n:p=1\n:z=DECK\n.");
    assert!(
        events.iter().any(|event| matches!(
            event,
            PowerEvent::Reveal {
                entity_id: 30,
                deck_observation: LiveDeckReveal::Confirmed,
                ..
            }
        )),
        "同身份的实时 SHOW 仍是一次公开观察"
    );
    let created = t.cs.created.clone();
    let debited = t.cs.my_deck_debited.clone();
    let positions = t.cs.history.deck_positions.clone();
    assert!(!events
        .iter()
        .any(|event| matches!(event, PowerEvent::DeckEdge { .. })));
    feed(&mut t, &events);
    log(
        &mut t,
        &mut p,
        ">POWER 91 0\n~30 WW_025\n:t=M\n:p=1\n:z=DECK\n.",
    );
    assert_eq!(t.cs.created, created, "重复确认不再次记生成牌");
    assert_eq!(t.cs.my_deck_debited, debited);
    assert_eq!(
        t.cs.history.deck_positions, positions,
        "确认身份不制造位置事实"
    );
    assert!(!t
        .unreachable_counters()
        .contains(&gated(SpecialCounterId::ElementalStreak, MINE)));
    assert!(t
        .unreachable_counters()
        .contains(&gated(SpecialCounterId::ElementalStreak, OPP)));
}

#[test]
fn midgame_snapshot_deck_definitions_do_not_become_observations() {
    let (mut t, _) = standard(db(cards(), None));
    t.on_scene(Some("GAMEPLAY".into()));
    let mut p = PowerLogParser::new();
    feed(&mut t, &reconnect_events(&mut p));
    restore_mode(&mut t, &mut p);
    let events = lines(&mut p, "+30 WW_025\n:t=M\n:p=1\n:z=DECK\n+31\n:t=M\n:p=1\n:z=SETASIDE\n~31 WW_026\n:t=M\n:p=1\n:z=DECK\n@1 STEP=MAIN_ACTION");
    assert!(events.iter().any(|event| matches!(
        event,
        PowerEvent::Reveal {
            entity_id: 30 | 31,
            deck_observation: LiveDeckReveal::None,
            ..
        }
    )));
    assert!(!events.iter().any(|event| matches!(
        event,
        PowerEvent::Reveal {
            deck_observation: LiveDeckReveal::Revealed | LiveDeckReveal::Confirmed,
            ..
        }
    )));
    feed(&mut t, &events);
    assert!(t.cs.game.turn > 0, "真实中途重连前提");
    assert_eq!(t.cs.meta.format_type.as_deref(), Some("FT_STANDARD"));
    log(&mut t, &mut p, "+91 FILLER_1\n:t=M\n:p=1\n:z=HAND");
    assert!(t
        .cs
        .counter_seen
        .mine
        .iter()
        .all(|id| id != "WW_025" && id != "WW_026"));
    assert!(t
        .unreachable_counters()
        .contains(&gated(SpecialCounterId::ElementalStreak, MINE)));
    let events = lines(&mut p, ">POWER 91 0\n~31 WW_026\n:t=M\n:p=1\n:z=DECK\n.");
    assert!(events.iter().any(|event| matches!(
        event,
        PowerEvent::Reveal {
            entity_id: 31,
            deck_observation: LiveDeckReveal::Revealed | LiveDeckReveal::Confirmed,
            ..
        }
    )));
    feed(&mut t, &events);
    assert!(!t
        .unreachable_counters()
        .contains(&gated(SpecialCounterId::ElementalStreak, MINE)));
}

#[test]
fn public_joust_on_either_side_lifts_only_that_side() {
    for (controller, side) in [(1, MINE), (2, OPP)] {
        let (mut t, mut p) = standard(db(cards(), None));
        let gate = gated(SpecialCounterId::ElementalStreak, side);
        assert!(t.unreachable_counters().contains(&gate));
        log(
            &mut t,
            &mut p,
            &format!("+30\n:t=M\n:p={controller}\n:z=DECK"),
        );
        assert!(t.unreachable_counters().contains(&gate));
        let mut events = Vec::new();
        parse(
            &mut p,
            &mut events,
            "Power",
            "META_DATA - Meta=JOUST Data=0 InfoCount=1",
        );
        parse(&mut p, &mut events, "Power", &format!("Info[0] = [entityName=Minion id=30 zone=DECK zonePos=1 cardId=WW_025 player={controller}]"));
        assert!(events.iter().any(|ev| matches!(ev, PowerEvent::Joust { entity_id: 30, card_id, controller: owner, zone } if card_id == "WW_025" && *owner == controller && zone == "DECK")), "{events:?}");
        feed(&mut t, &events);
        let known = if controller == 1 {
            &t.cs.history.deck_known.mine
        } else {
            &t.cs.history.deck_known.opp
        };
        assert_eq!(known[&30].card_id, "WW_025");
        let other = if side == MINE { OPP } else { MINE };
        let other_gate = gated(SpecialCounterId::ElementalStreak, other);
        assert!(!t.unreachable_counters().contains(&gate));
        assert!(t.unreachable_counters().contains(&other_gate));
        log(&mut t, &mut p, "@30 z=REMOVEDFROMGAME");
        assert!(!t.unreachable_counters().contains(&gate));
        assert!(t.unreachable_counters().contains(&other_gate));
    }
}

#[test]
fn opponent_deck_live_show_lifts_gate_but_snapshot_and_unknown_owner_do_not() {
    let (mut t, _) = standard(db(cards(), None));
    t.on_scene(Some("GAMEPLAY".into()));
    let mut p = PowerLogParser::new();
    feed(&mut t, &reconnect_events(&mut p));
    restore_mode(&mut t, &mut p);
    let opp = gated(SpecialCounterId::ElementalStreak, OPP);
    let mine = gated(SpecialCounterId::ElementalStreak, MINE);
    let snapshot = lines(
        &mut p,
        "+30 WW_025\n:t=M\n:p=2\n:z=DECK\n@1 STEP=MAIN_ACTION",
    );
    assert!(snapshot.iter().any(|ev| matches!(
        ev,
        PowerEvent::Reveal {
            entity_id: 30,
            deck_observation: LiveDeckReveal::None,
            ..
        }
    )));
    feed(&mut t, &snapshot);
    feed(
        &mut t,
        &[PowerEvent::Joust {
            entity_id: 30,
            card_id: "WW_025".into(),
            controller: 0,
            zone: "DECK".into(),
        }],
    );
    assert!(t.unreachable_counters().contains(&opp));
    let show = lines(&mut p, ">POWER 91 0\n~30 WW_025\n:t=M\n:p=2\n:z=DECK\n.");
    assert!(show.iter().any(|ev| matches!(
        ev,
        PowerEvent::Reveal {
            entity_id: 30,
            controller: 2,
            deck_observation: LiveDeckReveal::Confirmed,
            ..
        }
    )));
    feed(&mut t, &show);
    assert!(!t.unreachable_counters().contains(&opp));
    assert!(t.unreachable_counters().contains(&mine));
}

#[test]
fn opponent_deck_edge_uses_the_reported_controller() {
    use hm_contract::types::DeckPositionNamed;
    let (mut t, mut p) = standard(db(cards(), None));
    log(&mut t, &mut p, "+30\n:t=M\n:p=2\n:z=DECK");
    let opp = gated(SpecialCounterId::ElementalStreak, OPP);
    assert!(t.unreachable_counters().contains(&opp));
    feed(
        &mut t,
        &[PowerEvent::DeckEdge {
            entity_id: 30,
            card_id: "WW_025".into(),
            controller: 2,
            edge: DeckPositionNamed::Top,
            observed_cost: None,
            dredged: false,
        }],
    );
    assert!(!t.unreachable_counters().contains(&opp));
    assert!(t
        .unreachable_counters()
        .contains(&gated(SpecialCounterId::ElementalStreak, MINE)));
}

#[test]
fn our_shuffle_into_opponent_deck_lifts_gate_only_for_known_identity() {
    use hm_contract::types::DeckKnownSource;

    for (card, known) in [("", false), (" WW_025", true)] {
        let (mut t, mut p) = standard(db(cards(), None));
        let opp = gated(SpecialCounterId::ElementalStreak, OPP);
        let mine = gated(SpecialCounterId::ElementalStreak, MINE);
        assert!(t.unreachable_counters().contains(&opp));
        log(
            &mut t,
            &mut p,
            &format!("+90 FILLER_1\n:t=M\n:p=1\n:z=PLAY\n>POWER 90 0\n+41{card}\n:t=M\n:p=2\n:z=DECK\n:CREATOR=90\n."),
        );
        let deck_entry = t.cs.history.deck_known.opp.get(&41);
        assert_eq!(
            deck_entry.map(|entry| (entry.card_id.as_str(), entry.source)),
            known.then_some(("WW_025", DeckKnownSource::ShuffledByMe))
        );
        assert_eq!(t.unreachable_counters().contains(&opp), !known);
        assert!(t.unreachable_counters().contains(&mine));
        log(&mut t, &mut p, "@41 z=REMOVEDFROMGAME");
        assert!(!t.cs.history.deck_known.opp.contains_key(&41));
        assert_eq!(t.unreachable_counters().contains(&opp), !known);
        assert!(t.unreachable_counters().contains(&mine));
    }
}
