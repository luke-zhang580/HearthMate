//! 第十二轮第 11 / 12 族（L5c，复审 G2 后由 L17 改口径）：锐目侦察兵 `EDR_950` 的「牌库顶」单张候选
//!（`USE_ALTERNATE_CARD_TEXT` + `TAG_SCRIPT_DATA_NUM_6`，表 `LOOKOUT_IDS`）、塔雅·陆行的玩家标签
//! `EXTRA_ANIMAL_COMPANION`（4629）→ `animalCompanion` 计数器，以及动物伙伴升级特效（`SUB_SPELL_END` 的
//! `CATAFX_TamePet_Reveal_*`）抬高该侧伙伴费用后，驯服宠物 / 迁徙的雷象 / 自由漫步「当前伙伴费用 + 1 / + 2」的
//! 野兽池（Q17 第 5b 批）。
//!
//! 事件全部由解析器从场景行产生（`test_support::scenario`），不手写区事件 / 标签事件。

use hm_contract::badges::CounterBadgeVM;
use hm_contract::counters::CounterSide;
use hm_core::cards_db::CardData;
use hm_core::counters::badges::{counter_badges, BadgeInput, BadgeSettings};
use hm_core::counters::default_counter_modes;
use hm_core::events::PowerEvent;
use hm_core::log::power::PowerLogParser;
use hm_core::rules::RuleSet;
use hm_core::test_support::scenario::{self, dealt, ranked_header};
use hm_core::test_support::MapCardsDb;
use hm_core::tracker::Tracker;
use hm_core::types::{DynamicRelatedKind, MatchSide, SpecialCounterId, UiText};
use std::path::PathBuf;

fn card(id: &str, dbf_id: i64, card_type: &str) -> CardData {
    CardData {
        id: id.into(),
        dbf_id,
        name: format!("卡{id}"),
        cost: 3,
        card_type: Some(card_type.into()),
        collectible: true,
        ..CardData::default()
    }
}

/// 可收藏的随从：费用、种族、机制按需给（动物伙伴升级池的候选与干扰项）。
fn minion(id: &str, dbf_id: i64, cost: i64, race: &str, mechanics: &[&str]) -> CardData {
    CardData {
        cost,
        card_class: Some("NEUTRAL".into()),
        races: Some(vec![race.into()]),
        mechanics: (!mechanics.is_empty())
            .then(|| mechanics.iter().map(|m| (*m).to_owned()).collect()),
        ..card(id, dbf_id, "MINION")
    }
}

fn rules() -> RuleSet {
    let rules = RuleSet::load(
        &PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("data")
            .join("rules"),
    );
    assert!(
        rules.rule_data_issues().is_empty(),
        "{:?}",
        rules.rule_data_issues()
    );
    rules
}

/// 真规则表 + 内存卡库：侦察兵、两张可能在牌库顶的牌、塔雅、动物伙伴、三张升级卡，以及升级池的候选——
/// 4 / 5 / 6 / 7 / 10 费的可收藏野兽，外加两张不该进池的 4 费（龙、巨型野兽）。
fn tracker() -> Tracker {
    let mut db = MapCardsDb::from_cards([
        card("EDR_950", 950, "MINION"),
        card("TOP_A", 501, "SPELL"),
        card("TOP_B", 502, "MINION"),
        card("OTHER", 503, "MINION"),
        card("MEND_304", 304, "MINION"),
        card("NEW1_031", 31, "SPELL"),
        card("MEND_300", 300, "SPELL"),
        minion("MEND_303", 303, 2, "BEAST", &["BATTLECRY", "TAUNT"]),
        card("MEND_307", 307, "SPELL"),
        minion("BEAST3", 603, 3, "BEAST", &[]),
        minion("BEAST4A", 604, 4, "BEAST", &[]),
        minion("BEAST4B", 605, 4, "BEAST", &["TAUNT"]),
        minion("BEAST5", 606, 5, "BEAST", &[]),
        minion("BEAST6", 607, 6, "BEAST", &[]),
        minion("BEAST7", 608, 7, "BEAST", &[]),
        minion("BEAST10", 610, 10, "BEAST", &[]),
        minion("DRAGON4", 611, 4, "DRAGON", &[]),
        minion("COLOSSAL4", 612, 4, "BEAST", &["COLOSSAL"]),
    ]);
    db.gen_pool = true;
    Tracker::new(Box::new(db))
        .with_now(Box::new(|| 1_789_819_200_000))
        .with_rules(Box::new(rules()))
}

fn feed(t: &mut Tracker, evs: &[PowerEvent]) {
    t.feed_power_events(evs, false, true);
}

/// 双方英雄实体 4 / 5 的定义块（对手 playerId 由英雄解析）。
const HEROES: &str = "+4 HERO_01\n:t=H\n:p=1\n:z=PLAY\n+5 HERO_02\n:t=H\n:p=2\n:z=PLAY\n@2 HERO_ENTITY=4\n@3 HERO_ENTITY=5\n";

/// 解析器开一局（`CREATE_GAME` + 天梯形状的名字行 → `GameStart` / `LocalPlayer`，本地 = 1、对手 = 2，双方英雄
/// 实体 4 / 5 就位）：`deal` 在开局发牌期建好，接到第 3 回合（我方回合）。
fn begun(mut t: Tracker, deal: &str) -> (Tracker, PowerLogParser) {
    let mut p = PowerLogParser::new();
    feed(&mut t, &ranked_header(&mut p));
    log(
        &mut t,
        &mut p,
        &(dealt(deal) + HEROES + "@1 STEP=MAIN_READY\n@1 TURN=3\n@2 CURRENT_PLAYER=1"),
    );
    (t, p)
}

/// 断线回主界面再重连：客户端重打 `CREATE_GAME`（GameEntity 已在 `MAIN_ACTION`、第 `turn` 回合我方行动）、
/// 再打印名字行、再给全量实体快照 `entities`（场景行，英雄 4 / 5 一并重放）。全部由一个新解析器产生：
/// `GameStart { reconnect }` 来自快照头，`LocalPlayer` 来自天梯形状的名字行（离场时 tracker 已清场，要重新认领），
/// 实体按快照重放。返回看过快照的解析器，之后的日志行接着它喂。
fn reconnect_after_leave(t: &mut Tracker, turn: i64, entities: &str) -> PowerLogParser {
    let mut p = PowerLogParser::new();
    let mut events = scenario::lines(
        &mut p,
        &format!(
            "CREATE_GAME\nGameEntity EntityID=1\n:TURN={turn}\n:STEP=MAIN_ACTION\n\
             Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]\n:t=PLAYER\n:CURRENT_PLAYER=1\n\
             Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]\n:t=PLAYER\n:CURRENT_PLAYER=0\n"
        ),
    );
    for line in [
        "PlayerID=1, PlayerName=Me#1",
        "PlayerID=2, PlayerName=UNKNOWN HUMAN PLAYER",
    ] {
        scenario::parse(&mut p, &mut events, "Game", line);
    }
    events.extend(scenario::lines(
        &mut p,
        &format!("{HEROES}{entities}@1 STEP=MAIN_ACTION"),
    ));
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
    assert!(
        events
            .iter()
            .any(|e| matches!(e, PowerEvent::LocalPlayer { player_id: 1, .. })),
        "只打印了本地 BattleTag：解析器自己认出本地玩家：{events:?}"
    );
    feed(t, &events);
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
    feed(t, &scenario::lines(p, &close_def(text)));
}

/// 手里的 `eid` 打出，战吼是它自己的 POWER 块（解析器在块结束时发 `PowerBlockEnd`）。
fn play_with_battlecry(eid: i64) -> String {
    format!(">PLAY {eid} 0\n@{eid} z=PLAY\n>POWER {eid} 0\n.\n.")
}

/// 驯服宠物类的升级特效：`SUB_SPELL_END`，来源是 `eid`。
fn tame_pet_fx(prefab: &str, eid: i64) -> String {
    format!(
        "SUB_SPELL_START - SpellPrefabGUID={prefab}:0123abcd Source={eid} TargetCount=0\nSUB_SPELL_END"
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

/// 本帧的动物伙伴徽章（默认全 auto 的设置、构筑局）。
fn companion_badges(t: &Tracker) -> Vec<CounterBadgeVM> {
    let counters = t.counters_vm().expect("对局中");
    let settings = BadgeSettings {
        show_counters: true,
        click_through_locked: false,
        counter_modes: default_counter_modes(),
    };
    counter_badges(&BadgeInput {
        counters: Some(&counters),
        settings: &settings,
        in_game: true,
        game_type: Some("GT_RANKED"),
        my_class: None,
        opp_class: None,
        my_deck_left: Some(20),
        opp_deck_left: 20,
        my_spell_results_lost: false,
        opp_spell_results_lost: false,
        history_gap: None,
        turn: 3,
        unknown: &[],
        unreachable: &[],
    })
    .into_iter()
    .filter(|b| b.id == SpecialCounterId::AnimalCompanion)
    .collect()
}

fn badge_text(badges: &[CounterBadgeVM], side: CounterSide) -> Option<UiText> {
    badges
        .iter()
        .find(|b| b.side == side)
        .map(|b| b.text.clone())
}

/* ─────────────── 第 11 族：锐目侦察兵 ─────────────── */

/// 侦察兵在我方手里、`USE_ALTERNATE_CARD_TEXT = 1`：`TAG_SCRIPT_DATA_NUM_6` 指向的牌就是牌库顶（单张、标题「牌库顶」）；
/// 磨牌换了 `NUM_6` 就替换；955 回 0 不再知道，再回 1 又出；卡组行（不带实体）同样能查。
#[test]
fn lookout_lists_the_deck_top_while_alt_text_is_one() {
    let (mut t, mut p) = begun(
        tracker(),
        "40:EDR_950:1:HAND 50:TOP_A:1:DECK 51:TOP_B:1:DECK 52:OTHER:1:DECK",
    );
    assert!(
        t.dynamic_related_for("EDR_950", MatchSide::Me, Some(40))
            .is_none(),
        "没有 955 / NUM_6 时不出"
    );
    log(
        &mut t,
        &mut p,
        "@40 USE_ALTERNATE_CARD_TEXT=1\n@40 TAG_SCRIPT_DATA_NUM_6=501",
    );
    let vm = t
        .dynamic_related_for("EDR_950", MatchSide::Me, Some(40))
        .expect("侦察兵知道牌库顶");
    assert_eq!(vm.kind, DynamicRelatedKind::Genpool);
    assert_eq!(vm.title_key.as_deref(), Some("pop.genPoolDeckTop"));
    let listed: Vec<String> = vm.cards.into_iter().map(|c| c.card_id).collect();
    assert_eq!(listed, ["TOP_A"]);
    assert_eq!(
        ids(&t, "EDR_950", MatchSide::Me, None),
        want(&["TOP_A"]),
        "卡组行不带实体也能查"
    );
    log(&mut t, &mut p, "@40 TAG_SCRIPT_DATA_NUM_6=502");
    assert_eq!(
        ids(&t, "EDR_950", MatchSide::Me, Some(40)),
        want(&["TOP_B"]),
        "NUM_6 变化即替换"
    );
    log(&mut t, &mut p, "@40 USE_ALTERNATE_CARD_TEXT=0");
    assert!(
        ids(&t, "EDR_950", MatchSide::Me, Some(40)).is_none(),
        "955 回 0：不再知道"
    );
    log(&mut t, &mut p, "@40 USE_ALTERNATE_CARD_TEXT=1");
    assert_eq!(
        ids(&t, "EDR_950", MatchSide::Me, Some(40)),
        want(&["TOP_B"])
    );
}

/// 对手侧实体隐藏、`NUM_6` 不公开：不出。侦察兵离手（打出）后不再有意义：不出；`NUM_6` 指向卡库没有的 dbfId 也不出。
#[test]
fn lookout_hides_for_opponent_after_leaving_hand_and_for_unknown_cards() {
    let (mut t, mut p) = begun(tracker(), "40:EDR_950:1:HAND 50:TOP_A:1:DECK 60::2:HAND");
    // 对手手里的侦察兵（这里假设被揭示了身份）即使带着同样的标签也不认
    log(
        &mut t,
        &mut p,
        "~60 EDR_950\n:t=M\n@40 USE_ALTERNATE_CARD_TEXT=1\n@40 TAG_SCRIPT_DATA_NUM_6=501\n\
         @60 USE_ALTERNATE_CARD_TEXT=1\n@60 TAG_SCRIPT_DATA_NUM_6=501",
    );
    assert_eq!(
        ids(&t, "EDR_950", MatchSide::Me, Some(40)),
        want(&["TOP_A"])
    );
    assert!(
        t.dynamic_related_for("EDR_950", MatchSide::Opp, None)
            .is_none(),
        "对手侧不出（真实日志里对手的 NUM_6 不公开，这里即使伪造了也不认）"
    );
    assert!(t
        .dynamic_related_for("EDR_950", MatchSide::Opp, Some(60))
        .is_none());
    log(&mut t, &mut p, "@40 TAG_SCRIPT_DATA_NUM_6=9999");
    assert!(
        ids(&t, "EDR_950", MatchSide::Me, Some(40)).is_none(),
        "dbfId 查不到卡：不猜"
    );
    log(&mut t, &mut p, "@40 TAG_SCRIPT_DATA_NUM_6=501");
    assert_eq!(
        ids(&t, "EDR_950", MatchSide::Me, Some(40)),
        want(&["TOP_A"])
    );
    log(&mut t, &mut p, &play_with_battlecry(40));
    assert!(
        ids(&t, "EDR_950", MatchSide::Me, Some(40)).is_none()
            && ids(&t, "EDR_950", MatchSide::Me, None).is_none(),
        "打出后不在手里：不出"
    );
}

/// 手里两张侦察兵：各自按实体查；不带实体时两张说法一致才出，说法不一就不猜。只有一张知道时按它出。
#[test]
fn two_lookouts_must_agree_when_queried_without_an_entity() {
    let (mut t, mut p) = begun(
        tracker(),
        "40:EDR_950:1:HAND 41:EDR_950:1:HAND 50:TOP_A:1:DECK 51:TOP_B:1:DECK",
    );
    log(
        &mut t,
        &mut p,
        "@40 USE_ALTERNATE_CARD_TEXT=1\n@40 TAG_SCRIPT_DATA_NUM_6=501\n@41 USE_ALTERNATE_CARD_TEXT=1",
    );
    assert_eq!(
        ids(&t, "EDR_950", MatchSide::Me, None),
        want(&["TOP_A"]),
        "另一张还没有 NUM_6：不算说法不一"
    );
    log(&mut t, &mut p, "@41 TAG_SCRIPT_DATA_NUM_6=502");
    assert!(
        ids(&t, "EDR_950", MatchSide::Me, None).is_none(),
        "两张指向不同的牌：不猜"
    );
    assert_eq!(
        ids(&t, "EDR_950", MatchSide::Me, Some(40)),
        want(&["TOP_A"])
    );
    assert_eq!(
        ids(&t, "EDR_950", MatchSide::Me, Some(41)),
        want(&["TOP_B"])
    );
    log(&mut t, &mut p, "@41 TAG_SCRIPT_DATA_NUM_6=501");
    assert_eq!(
        ids(&t, "EDR_950", MatchSide::Me, None),
        want(&["TOP_A"]),
        "两张一致"
    );
}

/* ─────────────── 第 12 族：塔雅·陆行 → animalCompanion ─────────────── */

/// 我方卡组有动物伙伴：计数器按协同显示「1」。计数读游戏给的玩家标签 `EXTRA_ANIMAL_COMPANION`（4629，按挂载实体的
/// 控制者记）：塔雅的 POWER 块本身不再计次，标签到了才有值；两次 → 2、徽章「3」。对手打出塔雅之前不出对手侧；
/// 对手亮出并打出塔雅后对手侧协同为真、标签给几就显示几 + 1。
#[test]
fn talya_extra_companion_tag_drives_the_animal_companion_count() {
    let (mut t, mut p) = begun(
        tracker(),
        "60:MEND_304:1:HAND 61:MEND_304:1:HAND 70::2:HAND 80::2:HAND",
    );
    t.deck.add(31, 1);
    let vm = t.counters_vm().expect("对局中");
    assert_eq!(
        (vm.my_animal_companion, vm.opp_animal_companion),
        (None, None)
    );
    assert_eq!(
        vm.my_animal_companion_synergy,
        Some(true),
        "卡组里有动物伙伴"
    );
    assert_eq!(vm.opp_animal_companion_synergy, None, "对手还没亮出过塔雅");
    let badges = companion_badges(&t);
    assert_eq!(
        badge_text(&badges, CounterSide::Mine),
        Some(UiText::raw("1")),
        "没打出塔雅：每张召唤 1 个"
    );
    assert!(badge_text(&badges, CounterSide::Opp).is_none());

    // 只有 POWER 块、没有标签：不计次（块数不是依据，复审 G2-L5c-2）
    log(&mut t, &mut p, &play_with_battlecry(60));
    assert_eq!(
        t.counters_vm().expect("对局中").my_animal_companion,
        None,
        "POWER 块本身不计次"
    );
    log(&mut t, &mut p, "@4 EXTRA_ANIMAL_COMPANION=1");
    assert_eq!(
        t.counters_vm().expect("对局中").my_animal_companion,
        Some(1)
    );
    log(
        &mut t,
        &mut p,
        ">PLAY 61 0\n@61 z=PLAY\n>POWER 61 0\n@4 EXTRA_ANIMAL_COMPANION=2\n.\n.",
    );
    let vm = t.counters_vm().expect("对局中");
    assert_eq!(
        (vm.my_animal_companion, vm.opp_animal_companion),
        (Some(2), None)
    );
    assert_eq!(
        badge_text(&companion_badges(&t), CounterSide::Mine),
        Some(UiText::raw("3")),
        "标签 2：每张召唤 3 个"
    );

    // 对手打出动物伙伴（PLAY 块，不是塔雅）不算；对手亮出并打出塔雅后才出对手侧
    log(
        &mut t,
        &mut p,
        "@1 TURN=4\n@2 CURRENT_PLAYER=0\n@3 CURRENT_PLAYER=1",
    );
    log(
        &mut t,
        &mut p,
        "~80 NEW1_031\n:t=S\n>PLAY 80 0\n@80 z=PLAY\n@80 z=GRAVEYARD\n.",
    );
    let badges = companion_badges(&t);
    assert!(
        badge_text(&badges, CounterSide::Opp).is_none(),
        "对手没亮出过塔雅：不出"
    );
    log(
        &mut t,
        &mut p,
        "~70 MEND_304\n:t=M\n>PLAY 70 0\n@70 z=PLAY\n>POWER 70 0\n@5 EXTRA_ANIMAL_COMPANION=1\n.\n.",
    );
    let vm = t.counters_vm().expect("对局中");
    assert_eq!(
        (vm.my_animal_companion, vm.opp_animal_companion),
        (Some(2), Some(1))
    );
    assert_eq!(
        vm.opp_animal_companion_synergy,
        Some(true),
        "对手打出过塔雅（复审 G2-L5c-3：对手侧协同位不再恒空）"
    );
    assert_eq!(
        badge_text(&companion_badges(&t), CounterSide::Opp),
        Some(UiText::raw("2"))
    );
}

/// 卡组 / 手牌 / 已打出都没有动物伙伴牌、也没收到塔雅的标签：我方不出；塔雅本身在手就算协同牌。
#[test]
fn animal_companion_counter_stays_hidden_without_related_cards() {
    let (mut t, mut p) = begun(tracker(), "90:OTHER:1:HAND 60:MEND_304:1:DECK");
    assert!(
        companion_badges(&t).is_empty(),
        "卡组表为空、手里没有相关牌、没有标签：不出"
    );
    log(&mut t, &mut p, "@60 z=HAND");
    assert_eq!(
        badge_text(&companion_badges(&t), CounterSide::Mine),
        Some(UiText::raw("1")),
        "塔雅进手：协同牌在手"
    );
}

/// 断线回主界面再重连：升级记录进重连快照、随快照回来；塔雅的计数是玩家标签，重连后等全量快照重发再有值，
/// 之前不猜；重连之后历史有缺口，断线期间的升级看不到，升级池整块不出（复审 G2-L5c-1 / G2-L5c-2）。重连的
/// `GameStart { reconnect }` / `LocalPlayer` / 快照区移动都由新解析器从场景行产生（`reconnect_after_leave`）。
#[test]
fn upgrades_survive_a_reconnect_while_the_tag_waits_for_the_snapshot() {
    let mut t = tracker();
    t.on_scene(Some("GAMEPLAY".into()));
    let (mut t, mut p) = begun(
        t,
        "60:MEND_304:1:HAND 61:MEND_300:1:HAND 62:MEND_300:1:DECK",
    );
    log(
        &mut t,
        &mut p,
        &format!("{}\n@4 EXTRA_ANIMAL_COMPANION=1", play_with_battlecry(60)),
    );
    log(
        &mut t,
        &mut p,
        &format!(
            ">PLAY 61 0\n@61 z=PLAY\n{}\n@61 z=GRAVEYARD\n.",
            tame_pet_fx("CATAFX_TamePet_Reveal_Super", 61)
        ),
    );
    assert_eq!(t.cs.extra_animal_companion.get(&1), Some(&1));
    assert_eq!(t.cs.history.companion_upgrades.len(), 1);
    assert_eq!(
        ids(&t, "MEND_300", MatchSide::Me, None),
        want(&["BEAST5"]),
        "升级一次后驯服宠物的池是 5 费野兽"
    );

    t.on_scene(Some("HUB".into()));
    assert!(!t.cs.game.in_game, "前置：离场即清场");
    t.on_scene(Some("GAMEPLAY".into()));
    // 快照：塔雅 60 在场、打过的驯服宠物 61 在墓地、另一张 62 仍在牌库（我方牌库里的牌快照不给身份）
    let mut p = reconnect_after_leave(
        &mut t,
        3,
        "+60 MEND_304\n:t=M\n:p=1\n:z=PLAY\n+61 MEND_300\n:t=S\n:p=1\n:z=GRAVEYARD\n+62\n:p=1\n:z=DECK\n",
    );
    assert!(t.cs.game.in_game);
    assert_eq!(
        t.cs.history.companion_upgrades.len(),
        1,
        "升级记录随快照回来"
    );
    assert_eq!(
        t.counters_vm().expect("对局中").my_animal_companion,
        None,
        "标签还没重发：不猜"
    );
    log(&mut t, &mut p, "@4 EXTRA_ANIMAL_COMPANION=1");
    assert_eq!(
        t.counters_vm().expect("对局中").my_animal_companion,
        Some(1),
        "全量快照重发标签后恢复"
    );
    assert!(
        ids(&t, "MEND_300", MatchSide::Me, None).is_none(),
        "重连后历史有缺口：累计档位说不准，升级池不出"
    );
}

/* ─────────────── Q17 5b：动物伙伴升级特效与「当前伙伴费用 + 偏移」的野兽池 ─────────────── */

/// 升级前伙伴费用 3：驯服宠物 / 迁徙的雷象的池是 4 费野兽（龙与巨型野兽不进），自由漫步是 5 费。
/// 每次升级特效（`CATAFX_TamePet_Reveal_*` 的 `SUB_SPELL_END`）把该侧的伙伴费用抬高，池随之上移；非白名单特效不算；
/// 对手的升级只影响对手侧、对手侧不加查询卡的偏移（Firestone 19.3.2 `services/cards/animal-companion.ts`「对手：当前费用的野兽」：对手的升级牌打出后才可见、那次已计入）；两个 prefab 同一来源只记一次。迁徙的雷象是战吼牌：在手时按实体能查，上场后不再按当前状态展开。
#[test]
fn tame_pet_pools_follow_the_companion_cost_of_that_side() {
    let (mut t, mut p) = begun(
        tracker(),
        "61:MEND_300:1:HAND 62:MEND_303:1:HAND 63:TOP_A:1:HAND 64:MEND_307:1:DECK 71::2:HAND 72::2:HAND",
    );
    assert_eq!(
        ids(&t, "MEND_300", MatchSide::Me, None),
        want(&["BEAST4A", "BEAST4B"]),
        "升级前：3 + 1 = 4 费野兽，龙与巨型不进"
    );
    assert_eq!(
        ids(&t, "MEND_303", MatchSide::Me, Some(62)),
        want(&["BEAST4A", "BEAST4B"]),
        "手里的雷象按实体查"
    );
    assert_eq!(
        ids(&t, "MEND_307", MatchSide::Me, None),
        want(&["BEAST5"]),
        "自由漫步 +2"
    );
    assert_eq!(
        ids(&t, "MEND_300", MatchSide::Opp, None),
        want(&["BEAST3"]),
        "对手侧按对手的账、不加查询卡的偏移（对手的升级牌打出后才看得见，已记进账）：当前 3 费"
    );
    // 我方施放别的法术，块里的特效不在白名单：不算；对手打出驯服宠物（揭示身份）并生效：算对手的
    log(
        &mut t,
        &mut p,
        &format!(
            ">PLAY 63 0\n@63 z=PLAY\n{}\n@63 z=GRAVEYARD\n.",
            tame_pet_fx("ReuseFX_Holy_BuffImpact_ManaGain_Hero_Super", 63)
        ),
    );
    log(
        &mut t,
        &mut p,
        "@1 TURN=4\n@2 CURRENT_PLAYER=0\n@3 CURRENT_PLAYER=1",
    );
    log(
        &mut t,
        &mut p,
        &format!(
            "~71 MEND_300\n:t=S\n>PLAY 71 0\n@71 z=PLAY\n{}\n@71 z=GRAVEYARD\n.",
            tame_pet_fx("CATAFX_TamePet_Reveal_Super", 71)
        ),
    );
    assert_eq!(
        t.cs.history
            .companion_upgrades
            .iter()
            .map(|u| (u.controller, u.entity_id, u.card_id.as_str()))
            .collect::<Vec<_>>(),
        [(2, 71, "MEND_300")],
        "只记对手那一次"
    );
    assert_eq!(
        ids(&t, "MEND_300", MatchSide::Me, None),
        want(&["BEAST4A", "BEAST4B"]),
        "我方还没升级过"
    );
    assert_eq!(
        ids(&t, "MEND_300", MatchSide::Opp, None),
        want(&["BEAST4A", "BEAST4B"]),
        "对手升级过一次：对手的当前伙伴费用 4，不加偏移"
    );
    assert_eq!(
        ids(&t, "MEND_307", MatchSide::Opp, None),
        want(&["BEAST4A", "BEAST4B"]),
        "对手的自由漫步同样只看当前 4 费"
    );
    // 对手手里身份已知、还没打出的驯服宠物（72）：它打出后会按当前 + 1 换伙伴，按实体查加偏移（复审 H-164 ①）
    log(&mut t, &mut p, "~72 MEND_300\n:t=S");
    assert_eq!(
        ids(&t, "MEND_300", MatchSide::Opp, Some(72)),
        want(&["BEAST5"]),
        "对手手里还没打出的那张：当前 4 + 1"
    );
    assert_eq!(
        ids(&t, "MEND_300", MatchSide::Opp, None),
        want(&["BEAST4A", "BEAST4B"]),
        "列表查询仍是当前费用"
    );
    log(
        &mut t,
        &mut p,
        "@1 TURN=5\n@3 CURRENT_PLAYER=0\n@2 CURRENT_PLAYER=1",
    );
    log(
        &mut t,
        &mut p,
        &format!(
            ">PLAY 61 0\n@61 z=PLAY\n{}\n{}\n@61 z=GRAVEYARD\n.",
            tame_pet_fx("CATAFX_TamePet_Reveal_Super", 61),
            tame_pet_fx("CATAFX_TamePet_Reveal_Fadeout_Super", 61)
        ),
    );
    let mine: Vec<_> =
        t.cs.history
            .companion_upgrades
            .iter()
            .filter(|u| u.controller == 1)
            .collect();
    assert_eq!(mine.len(), 1, "两个 prefab 同一来源只记一次");
    assert_eq!(
        (mine[0].entity_id, mine[0].card_id.as_str()),
        (61, "MEND_300")
    );
    assert_eq!(
        ids(&t, "MEND_300", MatchSide::Me, None),
        want(&["BEAST5"]),
        "我方升级过一次：4 + 1"
    );
    assert_eq!(
        ids(&t, "MEND_303", MatchSide::Me, Some(62)),
        want(&["BEAST5"]),
        "手里的雷象同样 4 + 1"
    );
    assert_eq!(
        ids(&t, "MEND_307", MatchSide::Me, None),
        want(&["BEAST6"]),
        "我方自由漫步 4 + 2"
    );
    // 雷象上场（战吼生效）：账再 +1；它自己离手后战吼已结算，按实体不再展开（H-118），卡组行按「若现在打出」
    log(
        &mut t,
        &mut p,
        &format!(
            ">PLAY 62 0\n@62 z=PLAY\n>POWER 62 0\n{}\n.\n.",
            tame_pet_fx("CATAFX_TamePet_Reveal_Super", 62)
        ),
    );
    assert!(
        ids(&t, "MEND_303", MatchSide::Me, Some(62)).is_none(),
        "在场的雷象：战吼已结算，不按当前状态展开"
    );
    assert_eq!(
        ids(&t, "MEND_303", MatchSide::Me, None),
        want(&["BEAST6"]),
        "卡组行：5 + 1"
    );
    assert_eq!(
        ids(&t, "MEND_307", MatchSide::Me, None),
        want(&["BEAST7"]),
        "5 + 2"
    );
}

/// 伙伴费用封顶 10（Firestone 19.3.2 `animal-companion-buffs.ts` 的 `min(10, 3 + buff)`）：自由漫步四次后 3 + 8 → 10，
/// 之后的升级池仍是 10 费野兽；没有该费用的野兽时整块不出（`missingCostUnknown`）。
#[test]
fn companion_cost_is_capped_at_ten() {
    let (mut t, mut p) = begun(
        tracker(),
        "64:MEND_307:1:HAND 65:MEND_307:1:HAND 66:MEND_307:1:HAND 67:MEND_307:1:HAND",
    );
    for eid in [64, 65, 66] {
        log(
            &mut t,
            &mut p,
            &format!(
                ">PLAY {eid} 0\n@{eid} z=PLAY\n{}\n@{eid} z=GRAVEYARD\n.",
                tame_pet_fx("CATAFX_TamePet_Reveal_Super", eid)
            ),
        );
    }
    assert_eq!(
        t.cs.history.companion_upgrades.len(),
        3,
        "用例前提：三次自由漫步，伙伴费用 3 + 6 = 9"
    );
    assert_eq!(
        ids(&t, "MEND_300", MatchSide::Me, None),
        want(&["BEAST10"]),
        "9 + 1 = 10"
    );
    assert_eq!(
        ids(&t, "MEND_307", MatchSide::Me, None),
        want(&["BEAST10"]),
        "9 + 2 = 11 封顶 10"
    );
    log(
        &mut t,
        &mut p,
        &format!(
            ">PLAY 67 0\n@67 z=PLAY\n{}\n@67 z=GRAVEYARD\n.",
            tame_pet_fx("CATAFX_TamePet_Reveal_Super", 67)
        ),
    );
    assert_eq!(
        ids(&t, "MEND_300", MatchSide::Me, None),
        want(&["BEAST10"]),
        "3 + 8 = 11 封顶 10，再 +1 仍封顶 10"
    );
    assert_eq!(
        ids(&t, "MEND_307", MatchSide::Me, None),
        want(&["BEAST10"]),
        "10 + 2 封顶 10"
    );
}
