//! 第十二轮 L5a：纯净圣母（`BE_036`）给对手手牌的费用修正（Firestone
//! `services/cards/mother.ts` `powerEnd`）。
//!
//! 对手手牌收不到 `COST`、附魔 `BE_036e2` 对手侧没有卡号，宿主按 POWER 块结束事件（`powerBlockEnd`）里的
//! `Target=` 与手牌站位推算每张的 −n：目标 −5，左右每隔 1 位少减 1，距离 ≥ 5 不减。场景行经解析器产生
//! 事件再喂 tracker；读点是 `Tracker::opp_hand_cost_delta`（D 接 `OppHandCardVM.cost_delta`）。

use hm_core::cards_db::CardData;
use hm_core::events::PowerEvent;
use hm_core::log::power::PowerLogParser;
use hm_core::test_support::scenario::{self, header, ranked_header};
use hm_core::test_support::MapCardsDb;
use hm_core::tracker::Tracker;

/// 纯净圣母（10 费随从，`dbfId` 128132）。
const MOTHER: &str = "BE_036";

fn card(id: &str, dbf_id: i64, card_type: &str, cost: i64) -> CardData {
    CardData {
        id: id.into(),
        dbf_id,
        name: format!("卡{id}"),
        cost,
        card_type: Some(card_type.into()),
        collectible: true,
        ..CardData::default()
    }
}

fn tracker() -> Tracker {
    let db = MapCardsDb::from_cards(vec![
        card(MOTHER, 128_132, "MINION", 10),
        card("CARD_A", 101, "MINION", 7),
        card("CARD_B", 102, "SPELL", 7),
    ]);
    Tracker::new(Box::new(db)).with_now(Box::new(|| 1_789_819_200_000))
}

fn feed(t: &mut Tracker, evs: &[PowerEvent]) {
    t.feed_power_events(evs, false, true);
}

/// 定义块最后一行是续行时补一条 STEP，让解析器封口（同 `constructed_fixes.rs`）。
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

/// 开局到第 4 回合（对手回合）的场景行：`setup` 在开局发牌期建好。
fn opening(setup: &str) -> String {
    format!("{setup}@1 STEP=MAIN_READY\n@1 TURN=4\n@3 CURRENT_PLAYER=1")
}

/// 解析器开一局（本地 = 1、对手 = 2；天梯形状的名字行让解析器自己发 `LocalPlayer`），`setup` 在开局发牌期建好。
fn begin(t: &mut Tracker, setup: &str) -> PowerLogParser {
    let mut p = PowerLogParser::new();
    feed(t, &ranked_header(&mut p));
    log(t, &mut p, &opening(setup));
    p
}

/// 对手（控制者 2）手牌：`eid@pos` 空白分隔，身份未知（对手手牌本来就看不到）。
fn opp_hand(cards: &str) -> String {
    cards
        .split_whitespace()
        .map(|spec| {
            let (eid, pos) = spec.split_once('@').expect("eid@pos");
            format!("+{eid}\n:p=2\n:z=HAND\n:ZONE_POSITION={pos}\n")
        })
        .collect()
}

/// 对手从手里打出圣母 `eid`（PLAY 块内亮明身份、入场），战吼 POWER 块的 `Target=` 为 `target`
/// （0 = 没有目标）；`inside` 是 POWER 块里的其它行（`;` 分隔）。
fn opp_plays_mother(eid: i64, target: i64, inside: &str) -> String {
    let inside = if inside.is_empty() {
        String::new()
    } else {
        inside.replace(';', "\n") + "\n"
    };
    format!(
        ">PLAY {eid} 0\n~{eid} {MOTHER}\n:t=M\n@{eid} z=PLAY\n>POWER {eid} {target}\n{inside}.\n."
    )
}

fn deltas(t: &Tracker, entities: &[i64]) -> Vec<Option<i64>> {
    entities
        .iter()
        .map(|eid| t.opp_hand_cost_delta(*eid))
        .collect()
}

/// 重连快照头（同 `reconnect_replay.rs` 的 `RECONNECT_SCENARIO`）：`CREATE_GAME` + GameEntity 已在 `MAIN_ACTION`
/// + 两个 Player——解析器据此标 `reconnect`，随后的实体定义按快照重放（`synthesized_snapshot`）。
const RECONNECT_HEAD: &str = "CREATE_GAME
GameEntity EntityID=1
:STEP=MAIN_ACTION
Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]
:t=PLAYER
Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]
:t=PLAYER
";

/// 用一个新解析器重放一份快照（客户端内重连 / 中途接入都是这个形状），返回之后继续用的解析器。
fn reconnect(t: &mut Tracker, entities: &str) -> PowerLogParser {
    let mut p = PowerLogParser::new();
    log(
        t,
        &mut p,
        &format!("{RECONNECT_HEAD}{entities}@1 STEP=MAIN_ACTION"),
    );
    p
}

/// 对手打出圣母，`Target=` 手牌位 3、手牌 5 张 → 位 3 −5、位 2 / 4 −4、位 1 / 5 −3；圣母自己已入场，
/// 不在手牌站位表里；对手手牌视图列的正是这五张（D 接 `cost_delta` 后按实体取值）。
#[test]
fn opp_mother_discounts_hand_by_distance_from_target() {
    let mut t = tracker();
    let mut p = begin(&mut t, &opp_hand("30@1 31@2 32@3 33@4 34@5 12@6"));
    log(&mut t, &mut p, &opp_plays_mother(12, 32, ""));
    assert_eq!(
        deltas(&t, &[30, 31, 32, 33, 34]),
        [Some(-3), Some(-4), Some(-5), Some(-4), Some(-3)]
    );
    assert_eq!(t.opp_hand_cost_delta(12), None, "圣母自己已入场");
    let mut hand: Vec<i64> = t.opp_vm().hand.iter().filter_map(|c| c.entity_id).collect();
    hand.sort_unstable();
    assert_eq!(hand, [30, 31, 32, 33, 34]);
}

/// 圣母从手牌中间打出：PLAY 块里其余手牌的站位已左移，推算用的是块结束时的站位（事件里的快照），
/// 不是打出前的。打出前 32 在位 4、31 在位 2（相距 2 → −3）；块结束时 32 已在位 3（相距 1 → −4）。
#[test]
fn positions_are_taken_at_block_end_not_before_the_play() {
    let mut t = tracker();
    let mut p = begin(&mut t, &opp_hand("30@1 31@2 12@3 32@4 33@5 34@6"));
    log(
        &mut t,
        &mut p,
        &format!(
            ">PLAY 12 0\n~12 {MOTHER}\n:t=M\n@12 z=PLAY\n@12 ZONE_POSITION=1\n@32 ZONE_POSITION=3\n@33 ZONE_POSITION=4\n@34 ZONE_POSITION=5\n>POWER 12 32\n.\n."
        ),
    );
    assert_eq!(
        deltas(&t, &[30, 31, 32, 33, 34]),
        [Some(-3), Some(-4), Some(-5), Some(-4), Some(-3)]
    );
}

/// `Target=0`（没有目标 / 解析不出）：不猜，所有手牌都不改（U-7）。
#[test]
fn no_target_changes_nothing() {
    let mut t = tracker();
    let mut p = begin(&mut t, &opp_hand("30@1 31@2 32@3 33@4 34@5 12@6"));
    log(&mut t, &mut p, &opp_plays_mother(12, 0, ""));
    assert_eq!(deltas(&t, &[30, 31, 32, 33, 34]), [None; 5]);
    assert!(t.cs.opp_hand_cost_delta.is_empty());
}

/// 目标的站位缺失（事件里记 0）整次跳过；站位为 0 的手牌实体（没给 `ZONE_POSITION`）不参与推算，
/// 其余手牌照算。
#[test]
fn zero_positions_do_not_take_part() {
    let mut t = tracker();
    let mut p = begin(
        &mut t,
        &format!(
            "{}+35\n:p=2\n:z=HAND\n",
            opp_hand("30@1 31@2 32@3 12@4 13@5")
        ),
    );
    log(&mut t, &mut p, &opp_plays_mother(12, 35, ""));
    assert!(
        t.cs.opp_hand_cost_delta.is_empty(),
        "目标没有站位：整次不动"
    );
    log(&mut t, &mut p, &opp_plays_mother(13, 31, ""));
    assert_eq!(
        deltas(&t, &[30, 31, 32, 35]),
        [Some(-4), Some(-5), Some(-4), None]
    );
}

/// 减费跟着那张牌：目标打出后它的修正清掉，其余照旧；弃掉、洗回牌库同样清。
#[test]
fn discount_leaves_with_the_card() {
    let mut t = tracker();
    let mut p = begin(&mut t, &opp_hand("30@1 31@2 32@3 33@4 34@5 12@6"));
    log(&mut t, &mut p, &opp_plays_mother(12, 32, ""));
    log(
        &mut t,
        &mut p,
        ">PLAY 32 0\n~32 CARD_A\n:t=M\n@32 z=PLAY\n.",
    );
    assert_eq!(
        deltas(&t, &[30, 31, 32, 33, 34]),
        [Some(-3), Some(-4), None, Some(-4), Some(-3)],
        "目标打出后清掉"
    );
    log(&mut t, &mut p, "@30 z=GRAVEYARD\n@34 z=DECK");
    assert_eq!(
        deltas(&t, &[30, 31, 33, 34]),
        [None, Some(-4), Some(-4), None],
        "弃掉 / 洗回牌库清掉"
    );
}

/// 变身清掉（D-57 预审 L5a-2）：对手手里带修正的牌在手里原地变身——`CHANGE_ENTITY` 换卡号，解析器只发带
/// `identity_changed` 的揭示、没有区移动——附魔随之脱落，修正作废，读点回 `None`；隐藏的牌与身份已亮出的牌都清；
/// 同一手里没变身的照旧。变身后再被另一张圣母减费从头累计，不叠在作废的旧值上。
#[test]
fn transformed_hand_card_loses_its_discount() {
    let mut t = tracker();
    let mut p = begin(&mut t, &opp_hand("30@1 31@2 32@3 33@4 34@5 12@6 13@7"));
    // 33 的身份先亮出来（仍在手里）
    log(&mut t, &mut p, "~33 CARD_A\n:t=M");
    log(&mut t, &mut p, &opp_plays_mother(12, 32, ""));
    assert_eq!(
        deltas(&t, &[30, 31, 32, 33, 34]),
        [Some(-3), Some(-4), Some(-5), Some(-4), Some(-3)],
        "前置：五张都带修正"
    );
    // 隐藏的 32 与已知的 33 在对手的效果块里原地变身（CHANGE_ENTITY 换卡号，区不变）
    log(
        &mut t,
        &mut p,
        ">TRIGGER 3 0\n!32 CARD_B\n:t=S\n!33 CARD_B\n:t=S\n.",
    );
    assert_eq!(deltas(&t, &[32, 33]), [None, None], "变身的两张修正作废");
    assert!(
        !t.cs.opp_hand_cost_delta.contains_key(&32) && !t.cs.opp_hand_cost_delta.contains_key(&33),
        "账也清掉，不只是读点上不给"
    );
    assert_eq!(
        deltas(&t, &[30, 31, 34]),
        [Some(-3), Some(-4), Some(-3)],
        "没变身的照旧"
    );
    // 第二张圣母（13）目标 32（位 3）：32 −5（从头算，不是 −10）、33（位 4）−4、31（位 2）−4 叠到 −8
    log(&mut t, &mut p, &opp_plays_mother(13, 32, ""));
    assert_eq!(deltas(&t, &[32, 33, 31]), [Some(-5), Some(-4), Some(-8)]);
}

/// 变身也清掉「修正未知」标记（同一入口 `forget_transformed_entity`）：客户端内重连后重放到对手手里的 30 / 31
/// 修正未知；30 随后在手里原地变身（新身份、附魔脱落）→ 不再未知、旧修正作废，之后被圣母减的费照常显示；
/// 没变身的 31 仍未知。
#[test]
fn transform_clears_the_unknown_mark_left_by_a_reconnect() {
    let mut t = tracker();
    let mut p = begin(&mut t, &opp_hand("30@1 31@2 12@3 13@4"));
    log(&mut t, &mut p, &opp_plays_mother(12, 30, ""));
    assert_eq!(
        deltas(&t, &[30, 31]),
        [Some(-5), Some(-4)],
        "前置：断线前的修正"
    );
    let mut p = reconnect(
        &mut t,
        &format!(
            "+12 {MOTHER}\n:t=M\n:p=2\n:z=PLAY\n{}",
            opp_hand("30@1 31@2 13@3")
        ),
    );
    assert!(
        [30, 31]
            .iter()
            .all(|eid| t.cs.opp_hand_cost_unknown.contains(eid)),
        "前置：重放到手的都未知"
    );
    log(&mut t, &mut p, ">TRIGGER 3 0\n!30 CARD_B\n:t=S\n.");
    assert!(
        !t.cs.opp_hand_cost_unknown.contains(&30),
        "变身后不再是「未知」"
    );
    assert_eq!(t.opp_hand_cost_delta(30), None, "旧修正作废");
    assert!(!t.cs.opp_hand_cost_delta.contains_key(&30));
    // 第二张圣母（13，位 3）目标 30（位 1）：30 −5、31（位 2）−4
    log(&mut t, &mut p, &opp_plays_mother(13, 30, ""));
    assert_eq!(
        deltas(&t, &[30, 31]),
        [Some(-5), None],
        "变身过的从头算、照常显示；没变身的仍未知"
    );
    assert_eq!(
        t.cs.opp_hand_cost_delta.get(&31),
        Some(&-8),
        "账照记（−4 − 4），只是读点不给"
    );
}

/// 两张圣母叠加：按实体累加（第二张目标位 2：位 1 / 3 −4、位 4 −3、位 5 −2）。
#[test]
fn two_mothers_stack() {
    let mut t = tracker();
    let mut p = begin(&mut t, &opp_hand("30@1 31@2 32@3 33@4 34@5 12@6 13@7"));
    log(&mut t, &mut p, &opp_plays_mother(12, 32, ""));
    log(&mut t, &mut p, &opp_plays_mother(13, 31, ""));
    assert_eq!(
        deltas(&t, &[30, 31, 32, 33, 34]),
        [Some(-7), Some(-9), Some(-9), Some(-7), Some(-5)]
    );
}

/// 我方打出圣母：我方手牌会收到 `COST` 标签（`entity_cost` 已是减过的费用），不另推算、不重复计；
/// `opp_hand_cost_delta` 不动。
#[test]
fn my_mother_relies_on_cost_tags() {
    let mut t = tracker();
    let my_hand: String = [
        (20, "CARD_A", "M"),
        (21, "CARD_B", "S"),
        (22, "CARD_A", "M"),
    ]
    .iter()
    .enumerate()
    .map(|(i, (eid, card, kind))| {
        format!(
            "+{eid} {card}\n:t={kind}\n:p=1\n:z=HAND\n:COST=7\n:ZONE_POSITION={}\n",
            i + 1
        )
    })
    .collect();
    let mut p = begin(
        &mut t,
        &format!("{my_hand}+10 {MOTHER}\n:t=M\n:p=1\n:z=HAND\n:ZONE_POSITION=4\n"),
    );
    log(
        &mut t,
        &mut p,
        ">PLAY 10 0\n@10 z=PLAY\n>POWER 10 21\n@21 COST=2\n@20 COST=3\n@22 COST=3\n.\n.",
    );
    assert!(t.cs.opp_hand_cost_delta.is_empty());
    assert_eq!(deltas(&t, &[20, 21, 22]), [None; 3]);
    assert_eq!(
        [20, 21, 22].map(|eid| t.cs.entity_cost.get(&eid).copied()),
        [Some(3), Some(2), Some(3)],
        "我方费用直接来自 COST 标签"
    );
}

/// localPlayer 未知时 `powerBlockEnd` 与其它对局事件一样进缓冲，localPlayer 到达后按原顺序重放再分边。
#[test]
fn block_end_waits_for_local_player_like_other_game_events() {
    let mut t = tracker();
    let mut p = PowerLogParser::new();
    feed(&mut t, &header(&mut p));
    log(
        &mut t,
        &mut p,
        &format!(
            "{}\n{}",
            opening(&opp_hand("30@1 31@2 32@3 12@4")),
            opp_plays_mother(12, 31, "")
        ),
    );
    feed(
        &mut t,
        &[PowerEvent::LocalPlayer {
            player_id: 1,
            name: Some("Me#1".into()),
        }],
    );
    assert_eq!(deltas(&t, &[30, 31, 32]), [Some(-4), Some(-5), Some(-4)]);
}

/// 客户端内重连（D-57 预审 L5a-1）：断线期间带 −5 的目标 32 被打出，快照重放给的是 `CREATED → PLAY`
/// （不是 `from == HAND`）——条目照样清掉，之后 32 弹回手（同一实体）不会把旧的 −5 读出来；重放到对手手里的
/// 30 / 31 / 33 / 34 跨过了缺口（期间可能又被减过），修正未知 → `None`，哪怕之后再记到新的减费也不显示；
/// 缺口之后新进手的 40 与弹回手的 32 被第二张圣母减的费是看全的，照常给；「未知」的牌离过手再回来就不再未知。
#[test]
fn reconnect_marks_replayed_hand_cards_unknown_and_clears_cards_replayed_elsewhere() {
    let mut t = tracker();
    let mut p = begin(&mut t, &opp_hand("30@1 31@2 32@3 33@4 34@5 12@6 13@7 14@8"));
    log(&mut t, &mut p, &opp_plays_mother(12, 32, ""));
    assert_eq!(
        deltas(&t, &[30, 31, 32, 33, 34]),
        [Some(-3), Some(-4), Some(-5), Some(-4), Some(-3)],
        "前置：断线前的修正"
    );
    // 断线期间 32 被打出；快照：12 / 32 在场，其余仍在手（站位重新给）
    let mut p = reconnect(
        &mut t,
        &format!(
            "+12 {MOTHER}\n:t=M\n:p=2\n:z=PLAY\n+32 CARD_A\n:t=M\n:p=2\n:z=PLAY\n{}",
            opp_hand("30@1 31@2 33@3 34@4 13@5 14@6")
        ),
    );
    assert!(
        [30, 31, 33, 34]
            .iter()
            .all(|eid| t.cs.opp_hand_cost_unknown.contains(eid)),
        "重放到手里的牌记成修正未知"
    );
    assert_eq!(
        deltas(&t, &[30, 31, 33, 34]),
        [None; 4],
        "重放到手里的牌修正未知"
    );
    assert_eq!(
        t.opp_hand_cost_delta(32),
        None,
        "重放到场上的目标清掉（不是 from == HAND 也得清）"
    );
    assert!(!t.cs.opp_hand_cost_delta.contains_key(&32));
    // 32 弹回手（同一实体）、新牌 40 在对手的抽牌块里进手：都是缺口之后看全的（快照之后的第一个块结束快照重放）
    log(
        &mut t,
        &mut p,
        "@32 z=HAND\n@32 ZONE_POSITION=7\n>TRIGGER 3 0\n+40\n:p=2\n:z=HAND\n:ZONE_POSITION=8\n.",
    );
    assert_eq!(t.opp_hand_cost_delta(32), None, "弹回手的 32 不带旧的 −5");
    // 第二张圣母（13）目标 40（位 8）：40 −5、32（位 7）−4、14（位 6）−3、34（位 4）−1；33（位 3）距离 5 不减
    log(&mut t, &mut p, &opp_plays_mother(13, 40, ""));
    assert_eq!(
        deltas(&t, &[40, 32]),
        [Some(-5), Some(-4)],
        "缺口之后进手 / 弹回手的牌照常累加"
    );
    assert_eq!(
        deltas(&t, &[30, 31, 33, 34]),
        [None; 4],
        "跨过缺口的牌即使又被减费也不显示"
    );
    assert_eq!(
        t.cs.opp_hand_cost_delta.get(&34),
        Some(&-4),
        "账照记（−3 − 1），只是读点不给"
    );
    let mut hand: Vec<i64> = t.opp_vm().hand.iter().filter_map(|c| c.entity_id).collect();
    hand.sort_unstable();
    assert_eq!(hand, [14, 30, 31, 32, 33, 34, 40], "对手手牌视图里是这七张");
    // 40 打出后清掉；33 打出再弹回手（同一实体）也从「未知」里出来，之后的减费照常给
    log(
        &mut t,
        &mut p,
        ">PLAY 40 0\n~40 CARD_A\n:t=M\n@40 z=PLAY\n.\n>PLAY 33 0\n~33 CARD_A\n:t=M\n@33 z=PLAY\n.\n@33 z=HAND\n@33 ZONE_POSITION=3\n",
    );
    assert_eq!(deltas(&t, &[40, 33]), [None, None]);
    assert!(
        !t.cs.opp_hand_cost_unknown.contains(&33),
        "离过手的牌不再是「未知」"
    );
    log(&mut t, &mut p, &opp_plays_mother(14, 33, ""));
    assert_eq!(t.opp_hand_cost_delta(33), Some(-5));
}

/// 中途接入（离场后重连 / 崩溃重连同一条路）：接入时就在对手手里的牌，接入前有没有被圣母减过不知道
/// → `None`；接入后进手的牌被减的费看全了，照常给。
#[test]
fn cards_already_in_hand_at_a_mid_game_join_stay_unknown() {
    let mut t = tracker();
    let mut p = reconnect(&mut t, &opp_hand("30@1 31@2 12@3"));
    feed(
        &mut t,
        &[PowerEvent::LocalPlayer {
            player_id: 1,
            name: Some("Me#1".into()),
        }],
    );
    assert!(
        [30, 31, 12]
            .iter()
            .all(|eid| t.cs.opp_hand_cost_unknown.contains(eid)),
        "接入时在手的三张都记成未知"
    );
    // 接入后对手在抽牌块里抽到 40（第一个块结束快照重放）
    log(
        &mut t,
        &mut p,
        ">TRIGGER 3 0\n+40\n:p=2\n:z=HAND\n:ZONE_POSITION=4\n.",
    );
    // 圣母（12）目标 40（位 4）：40 −5、31（位 2）−3、30（位 1）−2
    log(&mut t, &mut p, &opp_plays_mother(12, 40, ""));
    assert_eq!(t.opp_hand_cost_delta(40), Some(-5), "接入后进手的牌看全了");
    assert_eq!(
        deltas(&t, &[30, 31]),
        [None, None],
        "接入前就在手的牌：之前有没有被减过不知道，不给"
    );
    assert_eq!(
        [30, 31].map(|eid| t.cs.opp_hand_cost_delta.get(&eid).copied()),
        [Some(-2), Some(-3)],
        "账照记，只是读点不给"
    );
    assert!(
        !t.cs.opp_hand_cost_unknown.contains(&12),
        "打出的圣母自己离手，不再在未知集里"
    );
}
