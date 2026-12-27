//! 越时因果（`TIME_061`，战吼：倒转你的牌库排序）打出后，打出方牌库的顶 / 底位置标记整体反转。
//!
//! 场景行经 [`PowerLogParser`] 产生事件喂 [`Tracker`]。位置情报的两种表示都覆盖：
//! `ZONE_POSITION` 序号（`Index(n)`，1 = 顶，等于张数 = 底）与效果显式置顶 / 置底（`Named`，
//! 小鬼马仔亡语的置底沿用 2026-10-30 真实日志的行序，陷害的置顶沿用同一天的选择行）。
//!
//! 反转次数：只在能确定战吼恰好结算一次时翻；施放方场上有布莱恩·铜须、本局打出过深岩矿工布莱恩、
//! 或沙德沃克重放越时因果时，次数拿不准，就清掉施放方的顶 / 底标记（身份保留）。

use hm_contract::types::{
    DeckPosition,
    DeckPositionNamed::{self, Bottom, Top},
};
use hm_core::events::PowerEvent;
use hm_core::log::power::PowerLogParser;
use hm_core::test_support::scenario::{self, card, game, started};
use hm_core::tracker::model::known_at_deck_edge;
use hm_core::tracker::Tracker;

const IMP_GRANNY: &str = "JAIL_399t1";
/// 布莱恩·铜须（光环：你的战吼会触发两次）。
const BRANN: &str = "LOE_077";
/// 深岩矿工布莱恩（战吼：套牌无重复则本局余下时间战吼触发两次）。
const DEEP_ROCK_BRANN: &str = "DEEP_020";
/// 沙德沃克（战吼：重复本局你使用过的所有其他卡牌的战吼）。
const SHUDDERWOCK: &str = "GIL_820";

fn tracker() -> Tracker {
    started(vec![
        card("X", 11, "MINION"),
        card("Y", 12, "MINION"),
        card("Z", 13, "MINION"),
        card("K", 14, "MINION"),
        card("TIME_061", 120_977, "MINION"),
        card("JAIL_399", 21, "MINION"),
        card(IMP_GRANNY, 22, "MINION"),
    ])
}

/// 开局：我方牌库 X / Y / Z，手里越时因果（30）与一张留手的 K（31）；对手手里一张暗牌（50）。
fn begun() -> (Tracker, PowerLogParser) {
    let mut t = tracker();
    let p = game(
        &mut t,
        "41:X:1:DECK 42:Y:1:DECK 43:Z:1:DECK 30:TIME_061:1:HAND 31:K:1:HAND 50::2:HAND",
    );
    (t, p)
}

fn log(t: &mut Tracker, p: &mut PowerLogParser, text: &str) {
    t.feed_power_events(&scenario::lines(p, text), false, true);
}

/// 从手牌打出 `eid`（PLAY 块内先落 ZONE=PLAY，再跑战吼 POWER 块）。
fn play(eid: i64) -> String {
    format!(">PLAY {eid} 0\n@{eid} z=PLAY\n>POWER {eid} 0\n.\n.")
}

/// 小鬼马仔（`owner`，玩家 `player`）的亡语把两张小鬼奶奶（`ids`）逐张置底：真实日志的先创建、
/// 后揭示、再隐藏顺序。
fn imp_gangster_bottom(owner: i64, player: i64, ids: [i64; 2]) -> String {
    let mut text =
        format!("+{owner} JAIL_399\n:p={player}\n:t=M\n:z=GRAVEYARD\n>TRIGGER {owner} 0\n");
    for id in ids {
        text += &format!(
            "+{id}\n:z=DECK\n:p={player}\n~{id} {IMP_GRANNY}\n:p={player}\n:t=M\n:z=DECK\n:CREATOR={owner}\n\
             HIDE_ENTITY - Entity={id} tag=ZONE value=DECK\n"
        );
    }
    text + "."
}

/// 对手的陷害（`CAP_403`）把我方牌库里的 `original` 置顶：沿用真实日志的流程——选项是 SETASIDE 里以
/// `LINKED_ENTITY` 指向库牌的副本 `copy`，选择行（`EntityChoices` / `EntitiesChosen`）经解析器产生 `DeckEdge`。
fn frame_up_top(t: &mut Tracker, p: &mut PowerLogParser, copy: i64, original: i64, card: &str) {
    log(
        t,
        p,
        &format!("+{copy} {card}\n:p=2\n:z=SETASIDE\n@{copy} LINKED_ENTITY={original}"),
    );
    let option = format!(
        "Entities[0]=[entityName={card} id={copy} zone=SETASIDE zonePos=0 cardId={card} player=2]"
    );
    let mut ev = Vec::new();
    for (kind, text) in [
        (
            "EntityChoices",
            "id=3 Player=Bob#222 TaskList=1 ChoiceType=GENERAL CountMin=1 CountMax=1",
        ),
        (
            "EntityChoices",
            "Source=[entityName=陷害 id=72 zone=GRAVEYARD zonePos=0 cardId=CAP_403 player=2]",
        ),
        ("EntityChoices", option.as_str()),
        ("EntitiesChosen", "id=3 Player=Bob#222 EntitiesCount=1"),
        ("EntitiesChosen", option.as_str()),
    ] {
        scenario::parse(p, &mut ev, kind, text);
    }
    t.feed_power_events(&ev, false, true);
}

/// 我方牌库的全部位置情报都已作废，身份仍在。
fn assert_my_marks_cleared(t: &Tracker) {
    assert!(edge(t, true, Top).is_empty(), "顶标记清掉");
    assert!(edge(t, true, Bottom).is_empty(), "底标记清掉");
    assert!(
        t.cs.history
            .deck_positions
            .values()
            .all(|(pid, _)| *pid != 1),
        "序号清掉：{:?}",
        t.cs.history.deck_positions
    );
    assert!(
        t.cs.history
            .deck_known
            .mine
            .values()
            .all(|e| e.position.is_none()),
        "位置清掉：{:?}",
        t.cs.history.deck_known.mine
    );
    assert_eq!(
        t.cs.history
            .deck_known
            .mine
            .get(&41)
            .map(|e| e.card_id.as_str()),
        Some("X"),
        "身份保留"
    );
    let deck = t.deck_vm().expect("在局中且有手牌");
    assert!(deck.top_known.is_empty());
    assert!(deck.bottom_known.is_empty());
}

fn edge(t: &Tracker, mine: bool, edge: DeckPositionNamed) -> Vec<String> {
    use hm_contract::types::DeckKnownCardVM;
    let (known, count) = if mine {
        (&t.cs.history.deck_known.mine, t.cs.counts.deck.mine)
    } else {
        (&t.cs.history.deck_known.opp, t.cs.counts.deck.opp)
    };
    let vms: Vec<DeckKnownCardVM> = known
        .iter()
        .filter(|(_, entry)| !entry.card_id.is_empty())
        .map(|(&entity, entry)| DeckKnownCardVM {
            entity_id: Some(entity),
            card_id: entry.card_id.clone(),
            name: entry.card_id.clone(),
            cost: entry.observed_cost.unwrap_or(0),
            source: entry.source,
            position: match entry.position {
                Some(DeckPosition::Index(1)) => Some(DeckPosition::Named(DeckPositionNamed::Top)),
                Some(DeckPosition::Index(n)) if count > 0 && n == count => {
                    Some(DeckPosition::Named(DeckPositionNamed::Bottom))
                }
                other => other,
            },
            ..DeckKnownCardVM::default()
        })
        .collect();
    known_at_deck_edge(&vms, edge)
        .into_iter()
        .map(|c| c.card_id)
        .collect()
}

fn position(t: &Tracker, mine: bool, eid: i64) -> Option<DeckPosition> {
    let known = if mine {
        &t.cs.history.deck_known.mine
    } else {
        &t.cs.history.deck_known.opp
    };
    known.get(&eid).and_then(|e| e.position)
}

/// 已知牌表里 `eid` 的条目序（表序即「牌库顶 → 底」）。
fn index_of(t: &Tracker, mine: bool, eid: i64) -> usize {
    let known = if mine {
        &t.cs.history.deck_known.mine
    } else {
        &t.cs.history.deck_known.opp
    };
    known.get_index_of(&eid).unwrap_or_else(|| {
        panic!(
            "{eid} 应在已知牌表里：{:?}",
            known.keys().collect::<Vec<_>>()
        )
    })
}

/// 顶已知 X（序号 1）、底已知两张小鬼奶奶（置底）：打出后顶 / 底互换，同一端的多张保持「顶 → 底」顺序，
/// 中间的序号也按张数镜像；卡组列表的 `top_known` / `bottom_known` 随之互换。
#[test]
fn my_cast_swaps_top_and_bottom_marks() {
    let (mut t, mut p) = begun();
    log(&mut t, &mut p, &imp_gangster_bottom(60, 1, [110, 111]));
    log(&mut t, &mut p, "@41 ZONE_POSITION=1\n@42 ZONE_POSITION=2");
    assert_eq!(t.cs.counts.deck.mine, 5);
    assert_eq!(edge(&t, true, Top), ["X"]);
    assert_eq!(edge(&t, true, Bottom), [IMP_GRANNY, IMP_GRANNY]);
    assert!(index_of(&t, true, 110) < index_of(&t, true, 111));
    let deck = t.deck_vm().expect("在局中且有手牌");
    assert_eq!(deck.top_known.len(), 1);
    assert_eq!(deck.bottom_known.len(), 2);

    log(&mut t, &mut p, &play(30));

    assert_eq!(t.cs.played.mine.get("TIME_061"), Some(&1));
    assert_eq!(edge(&t, true, Top), [IMP_GRANNY, IMP_GRANNY]);
    assert_eq!(edge(&t, true, Bottom), ["X"]);
    assert!(
        index_of(&t, true, 111) < index_of(&t, true, 110),
        "原先最底的一张现在最顶：{:?}",
        t.cs.history.deck_known.mine.keys().collect::<Vec<_>>()
    );
    assert_eq!(position(&t, true, 110), Some(DeckPosition::Named(Top)));
    assert_eq!(position(&t, true, 111), Some(DeckPosition::Named(Top)));
    assert_eq!(position(&t, true, 41), Some(DeckPosition::Index(5)));
    assert_eq!(
        position(&t, true, 42),
        Some(DeckPosition::Index(4)),
        "距顶第 2 → 距底第 2"
    );
    assert_eq!(t.cs.history.deck_positions.get(&41), Some(&(1, 5)));
    assert_eq!(t.cs.history.deck_positions.get(&42), Some(&(1, 4)));
    let deck = t.deck_vm().expect("在局中且有手牌");
    assert_eq!(
        deck.top_known
            .iter()
            .map(|c| c.card_id.as_str())
            .collect::<Vec<_>>(),
        [IMP_GRANNY, IMP_GRANNY]
    );
    assert_eq!(
        deck.bottom_known
            .iter()
            .map(|c| c.card_id.as_str())
            .collect::<Vec<_>>(),
        ["X"]
    );
    assert!(
        t.cs.history.deck_known.opp.is_empty(),
        "对手牌库没有情报，也不凭空生成"
    );
}

/// 对手打出只反转对手牌库：对手的置底变置顶，我方的顶牌不动。
#[test]
fn opp_cast_only_reverses_opp_deck() {
    let (mut t, mut p) = begun();
    log(&mut t, &mut p, "@41 ZONE_POSITION=1");
    log(&mut t, &mut p, &imp_gangster_bottom(70, 2, [120, 121]));
    assert_eq!(edge(&t, false, Bottom), [IMP_GRANNY, IMP_GRANNY]);

    log(
        &mut t,
        &mut p,
        &format!("~50 TIME_061\n:p=2\n:t=M\n:z=HAND\n{}", play(50)),
    );

    assert_eq!(t.cs.played.opp.get("TIME_061"), Some(&1));
    assert_eq!(edge(&t, false, Top), [IMP_GRANNY, IMP_GRANNY]);
    assert!(edge(&t, false, Bottom).is_empty());
    assert!(index_of(&t, false, 121) < index_of(&t, false, 120));
    assert_eq!(edge(&t, true, Top), ["X"], "我方牌库不受对手施放影响");
    assert!(edge(&t, true, Bottom).is_empty());
    assert_eq!(t.cs.history.deck_positions.get(&41), Some(&(1, 1)));
}

/// 没有任何位置情报时打出：不报错、不凭空生成标记，打出照记。
#[test]
fn no_position_knowledge_is_a_no_op() {
    let (mut t, mut p) = begun();
    log(&mut t, &mut p, &play(30));
    assert_eq!(t.cs.played.mine.get("TIME_061"), Some(&1));
    assert!(t.cs.history.deck_positions.is_empty());
    assert!(t.cs.history.deck_known.mine.is_empty());
    assert!(t.cs.history.deck_known.opp.is_empty());
    let deck = t.deck_vm().expect("在局中且有手牌");
    assert!(deck.top_known.is_empty());
    assert!(deck.bottom_known.is_empty());
}

/// 打出两次（第二张）：再反转一次等于复原。
#[test]
fn second_cast_restores_the_original_order() {
    let (mut t, mut p) = begun();
    log(
        &mut t,
        &mut p,
        "@41 ZONE_POSITION=1\n+32 TIME_061\n:p=1\n:t=M\n:z=HAND\n@1 STEP=MAIN_ACTION",
    );
    log(&mut t, &mut p, &play(30));
    assert_eq!(edge(&t, true, Bottom), ["X"]);
    log(&mut t, &mut p, &play(32));
    assert_eq!(edge(&t, true, Top), ["X"]);
    assert_eq!(t.cs.history.deck_positions.get(&41), Some(&(1, 1)));
}

/// 被「反对！」类奥秘反制：战吼不结算，不反转（COUNTER 在 PLAY 块封口前到达）。
#[test]
fn countered_battlecry_does_not_reverse() {
    let (mut t, mut p) = begun();
    log(
        &mut t,
        &mut p,
        "@41 ZONE_POSITION=1\n+80\n:p=2\n:z=SECRET\n:t=S\n@1 STEP=MAIN_ACTION",
    );
    log(
        &mut t,
        &mut p,
        ">PLAY 30 0\n@30 z=PLAY\n>TRIGGER 80 0\n@30 COUNTER=1\n.\n.",
    );
    assert_eq!(t.cs.played.mine.get("TIME_061"), Some(&1), "打出照记");
    assert_eq!(t.cs.history.countered_played.mine.get("TIME_061"), Some(&1));
    assert_eq!(edge(&t, true, Top), ["X"]);
    assert!(edge(&t, true, Bottom).is_empty());
    assert_eq!(t.cs.history.deck_positions.get(&41), Some(&(1, 1)));
}

/// 被效果从手牌拉上场（没有 PLAY 块）不是打出，战吼不触发，不反转。
#[test]
fn pulled_into_play_does_not_reverse() {
    let (mut t, mut p) = begun();
    log(&mut t, &mut p, "@41 ZONE_POSITION=1");
    log(&mut t, &mut p, "@30 z=PLAY");
    assert!(!t.cs.my_hand.contains_key(&30), "已离手");
    assert_eq!(t.cs.played.mine.get("TIME_061"), None, "不是打出");
    assert_eq!(edge(&t, true, Top), ["X"]);
    assert_eq!(t.cs.history.deck_positions.get(&41), Some(&(1, 1)));
}

/// 回溯：动作检查点回滚到打出前，GAME_RESET 内重放这次打出 → 只反转一次，不叠加。
#[test]
fn rewind_replay_reverses_exactly_once() {
    let (mut t, mut p) = begun();
    log(&mut t, &mut p, "@41 ZONE_POSITION=1\n@43 ZONE_POSITION=3");
    assert_eq!(edge(&t, true, Top), ["X"]);
    assert_eq!(edge(&t, true, Bottom), ["Z"]);
    let first = scenario::lines(&mut p, &play(30));
    assert!(first
        .iter()
        .any(|e| matches!(e, PowerEvent::ActionCheckpoint { entity_id: 30, .. })));
    t.feed_power_events(&first, false, true);
    assert_eq!(edge(&t, true, Top), ["Z"]);
    assert_eq!(edge(&t, true, Bottom), ["X"]);

    let reset = scenario::lines(&mut p, &format!(">GAME_RESET 30 0\n{}\n.", play(30)));
    assert!(reset
        .iter()
        .any(|e| matches!(e, PowerEvent::ActionRollback { .. })));
    t.feed_power_events(&reset, false, true);
    assert_eq!(
        t.cs.played.mine.get("TIME_061"),
        Some(&1),
        "同一张只算一次打出"
    );
    assert_eq!(edge(&t, true, Top), ["Z"], "回滚后重放：仍是反转一次的结果");
    assert_eq!(edge(&t, true, Bottom), ["X"]);
    assert_eq!(t.cs.history.deck_positions.get(&41), Some(&(1, 3)));
    assert_eq!(t.cs.history.deck_positions.get(&43), Some(&(1, 1)));
}

/// 序号与张数对不上：镜像不出可靠的位置就清掉，身份保留；显式的顶 / 底（对手的陷害置顶）照翻。
#[test]
fn inconsistent_index_is_dropped_instead_of_guessed() {
    let (mut t, mut p) = begun();
    // 牌库 3 张，却收到「第 7 张」的序号：拿不准
    log(&mut t, &mut p, "@42 ZONE_POSITION=7");
    frame_up_top(&mut t, &mut p, 135, 41, "X");
    assert_eq!(position(&t, true, 42), Some(DeckPosition::Index(7)));
    assert_eq!(position(&t, true, 41), Some(DeckPosition::Named(Top)));
    assert_eq!(edge(&t, true, Top), ["X"]);
    assert!(
        !t.cs.history.deck_known.mine.contains_key(&135),
        "SETASIDE 副本不进已知牌表"
    );

    log(&mut t, &mut p, &play(30));

    assert_eq!(position(&t, true, 42), None, "拿不准的位置清掉");
    assert_eq!(
        t.cs.history
            .deck_known
            .mine
            .get(&42)
            .map(|e| e.card_id.as_str()),
        Some("Y"),
        "身份保留"
    );
    assert!(!t.cs.history.deck_positions.contains_key(&42));
    assert_eq!(position(&t, true, 41), Some(DeckPosition::Named(Bottom)));
    assert_eq!(edge(&t, true, Bottom), ["X"]);
    assert!(edge(&t, true, Top).is_empty());
}

/// 施放方场上有布莱恩·铜须（含 CORE 版）：战吼可能结算两次，次数数不出来 → 不翻也不猜「复原」，清掉顶 / 底标记，
/// 身份保留；打出照记。
#[test]
fn brann_on_the_casters_board_clears_the_marks_instead_of_flipping() {
    for brann in [BRANN, "CORE_LOE_077"] {
        let (mut t, mut p) = begun();
        log(&mut t, &mut p, "@41 ZONE_POSITION=1\n@43 ZONE_POSITION=3");
        log(&mut t, &mut p, &format!("+60 {brann}\n:t=M\n:p=1\n:z=PLAY"));
        assert_eq!(edge(&t, true, Top), ["X"]);
        assert_eq!(edge(&t, true, Bottom), ["Z"]);

        log(&mut t, &mut p, &play(30));

        assert_eq!(
            t.cs.played.mine.get("TIME_061"),
            Some(&1),
            "{brann}：打出照记"
        );
        assert_my_marks_cleared(&t);
    }
}

/// 布莱恩在对手场上不翻倍我方的战吼：照常翻一次。我方的布莱恩已离场（阵亡）再打出第二张：也照常翻。
#[test]
fn brann_elsewhere_or_gone_does_not_block_the_flip() {
    let (mut t, mut p) = begun();
    log(
        &mut t,
        &mut p,
        &format!("@41 ZONE_POSITION=1\n@43 ZONE_POSITION=3\n+60 {BRANN}\n:t=M\n:p=2\n:z=PLAY"),
    );
    log(&mut t, &mut p, &play(30));
    assert_eq!(edge(&t, true, Top), ["Z"], "对手的布莱恩不翻倍我方战吼");
    assert_eq!(edge(&t, true, Bottom), ["X"]);

    // 我方的布莱恩进场又阵亡：场上没有我方的布莱恩了，第二张照翻一次
    log(
        &mut t,
        &mut p,
        &format!(
            "+61 {BRANN}\n:t=M\n:p=1\n:z=PLAY\n@61 z=GRAVEYARD\n\
             +32 TIME_061\n:p=1\n:t=M\n:z=HAND\n@1 STEP=MAIN_ACTION"
        ),
    );
    assert!(!t.cs.minions_in_play.contains_key(&61));
    log(&mut t, &mut p, &play(32));
    assert_eq!(edge(&t, true, Top), ["X"]);
    assert_eq!(edge(&t, true, Bottom), ["Z"]);
}

/// 施放方本局打出过深岩矿工布莱恩：「套牌里没有相同的牌」成没成立从事件里看不出来，可能已永久翻倍 → 清掉。
/// 对手打出过的不影响我方。
#[test]
fn deep_rock_brann_played_this_game_clears_the_marks() {
    let (mut t, mut p) = begun();
    log(&mut t, &mut p, "@41 ZONE_POSITION=1\n@43 ZONE_POSITION=3");
    // 对手先打出一张深岩矿工布莱恩：只影响对手自己的战吼
    log(
        &mut t,
        &mut p,
        &format!("~50 {DEEP_ROCK_BRANN}\n:p=2\n:t=M\n:z=HAND\n{}", play(50)),
    );
    assert_eq!(t.cs.played.opp.get(DEEP_ROCK_BRANN), Some(&1));
    // 我方打出自己的深岩矿工布莱恩（上一回合阵亡与否无关：附魔挂在玩家身上）
    log(
        &mut t,
        &mut p,
        &format!(
            "+61 {DEEP_ROCK_BRANN}\n:p=1\n:t=M\n:z=HAND\n@1 STEP=MAIN_ACTION\n{}\n@61 z=GRAVEYARD",
            play(61)
        ),
    );
    assert_eq!(edge(&t, true, Top), ["X"], "布莱恩本身不动标记");

    log(&mut t, &mut p, &play(30));

    assert_eq!(t.cs.played.mine.get("TIME_061"), Some(&1));
    assert_my_marks_cleared(&t);
}

/// 沙德沃克重放越时因果的战吼：牌库再翻一次（叠上布莱恩还可能更多），次数拿不准 → 清掉施放方的标记。
/// 没打出过越时因果的一方打沙德沃克不动；被反制的沙德沃克不重放，也不动。
#[test]
fn shudderwock_replaying_the_battlecry_clears_the_marks() {
    let (mut t, mut p) = begun();
    log(&mut t, &mut p, "@41 ZONE_POSITION=1\n@43 ZONE_POSITION=3");
    log(&mut t, &mut p, &play(30));
    assert_eq!(edge(&t, true, Top), ["Z"]);
    assert_eq!(edge(&t, true, Bottom), ["X"]);

    // 对手打沙德沃克：对手没打出过越时因果，我方牌库也不是它的
    log(
        &mut t,
        &mut p,
        &format!("~50 {SHUDDERWOCK}\n:p=2\n:t=M\n:z=HAND\n{}", play(50)),
    );
    assert_eq!(t.cs.played.opp.get(SHUDDERWOCK), Some(&1));
    assert_eq!(edge(&t, true, Top), ["Z"], "对手的沙德沃克不碰我方标记");
    assert_eq!(edge(&t, true, Bottom), ["X"]);

    // 我方的沙德沃克被「反对！」类奥秘反制：战吼不结算
    log(
        &mut t,
        &mut p,
        &format!(
            "+80\n:p=2\n:z=SECRET\n:t=S\n+62 {SHUDDERWOCK}\n:p=1\n:t=M\n:z=HAND\n+63 {SHUDDERWOCK}\n:p=1\n:t=M\n:z=HAND\n@1 STEP=MAIN_ACTION"
        ),
    );
    log(
        &mut t,
        &mut p,
        ">PLAY 62 0\n@62 z=PLAY\n>TRIGGER 80 0\n@62 COUNTER=1\n.\n.",
    );
    assert_eq!(
        t.cs.history.countered_played.mine.get(SHUDDERWOCK),
        Some(&1)
    );
    assert_eq!(edge(&t, true, Top), ["Z"], "被反制的沙德沃克不重放");
    assert_eq!(edge(&t, true, Bottom), ["X"]);

    // 第二张结算：重放越时因果
    log(&mut t, &mut p, &play(63));
    assert_eq!(t.cs.played.mine.get(SHUDDERWOCK), Some(&2));
    assert_my_marks_cleared(&t);
}

/// 历史有缺口（客户端内重连）后打出越时因果——缺口期间打出的深岩矿工布莱恩 / 越时因果都不在打出记录里，
/// 翻几次拿不准：缺口后才知道的顶牌不翻一次，而是作废全部位置情报（身份保留），打出照记。
#[test]
fn a_history_gap_voids_the_marks_instead_of_flipping() {
    let (mut t, mut p0) = begun();
    // 断线前：顶 X、底 Z 已知（库牌要有位置 / 揭示事件才进已知牌表）
    log(&mut t, &mut p0, "@41 ZONE_POSITION=1\n@43 ZONE_POSITION=3");
    assert_eq!(edge(&t, true, Top), ["X"]);
    // 客户端内重连：同一局重打 CREATE_GAME（STEP 已是 MAIN_ACTION）+ 全量快照（库牌是暗牌、手里越时因果可见），
    // 解析器按重连起局；重连钩子作废断线前的位置情报、身份保留
    let mut p = PowerLogParser::new();
    let events = scenario::lines(
        &mut p,
        "CREATE_GAME\nGameEntity EntityID=1\n:TURN=3\n:STEP=MAIN_ACTION\n\
         Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]\n:t=PLAYER\n\
         Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]\n:t=PLAYER\n\
         +41\n:p=1\n:z=DECK\n+42\n:p=1\n:z=DECK\n+43\n:p=1\n:z=DECK\n\
         +30 TIME_061\n:t=MINION\n:p=1\n:z=HAND\n+31 K\n:t=MINION\n:p=1\n:z=HAND\n@1 STEP=MAIN_ACTION",
    );
    assert!(
        matches!(
            events.first(),
            Some(PowerEvent::GameStart {
                reconnect: Some(true),
                ..
            })
        ),
        "{events:?}"
    );
    t.feed_power_events(&events, false, true);
    assert!(t.history_gap().is_some(), "重连标了历史缺口");
    assert!(
        t.cs.history.deck_positions.is_empty() && edge(&t, true, Top).is_empty(),
        "H-157：断线前的位置情报已作废"
    );
    // 缺口之后公开揭示并给出序号的顶牌（R17.14-03：缺口后匿名序号不得反查缺口前私有实体）
    log(&mut t, &mut p, "~41 X\n:p=1\n:z=DECK\n@41 ZONE_POSITION=1");
    assert_eq!(edge(&t, true, Top), ["X"]);
    log(&mut t, &mut p, &play(30));
    assert_my_marks_cleared(&t);
    assert_eq!(t.cs.played.mine.get("TIME_061"), Some(&1), "打出照记");
}
