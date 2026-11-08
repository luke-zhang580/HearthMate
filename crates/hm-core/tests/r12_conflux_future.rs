//! 第十二轮 L4b：未来的时光流汇（`TIME_436t2`，「发现并召唤一条消耗 ≥5 的龙，并获取一张它的复制」）的 tracker 半——
//! 复制进手的身份 = **同一次使用**（同一个块）里**同一地标实体**刚召唤到场的随从（Firestone `cards/conflux-future.ts` 的
//! `guessCardId` 在当前场上取最新的一个；我们以块代替，G3-D1）。块里没召唤（满场）、不在任何块里（重连快照重放，G3-D2）
//! 都不绑。发现池（规则半）归 L1b，这里不测。对手侧做成单张候选（`OppHandCardVM.possibleCards`）；我方侧只留账
//! （`SessionHistory::conflux_hand_guess`，身份本就可见）。两边的地标各记各的。

use hm_core::cards_db::CardData;
use hm_core::events::PowerEvent;
use hm_core::log::power::PowerLogParser;
use hm_core::test_support::scenario::{card, header, lines};
use hm_core::test_support::MapCardsDb;
use hm_core::tracker::Tracker;
use hm_core::types::OppHandCardVM;

const CONFLUX: &str = "TIME_436t2";

/// 客户端内重连重打的 CREATE_GAME（第 3 回合我方回合），后接全量实体快照。
const RECREATE: &str = "CREATE_GAME
    GameEntity EntityID=1
        tag=CARDTYPE value=GAME
        tag=TURN value=3
        tag=STEP value=MAIN_ACTION
    Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]
        tag=CONTROLLER value=1
        tag=CARDTYPE value=PLAYER
        tag=CURRENT_PLAYER value=1
    Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]
        tag=CONTROLLER value=2
        tag=CARDTYPE value=PLAYER";

fn dragon(id: &str, dbf_id: i64, cost: i64) -> CardData {
    CardData {
        cost,
        races: Some(vec!["DRAGON".into()]),
        ..card(id, dbf_id, "MINION")
    }
}

fn tracker() -> Tracker {
    Tracker::new(Box::new(MapCardsDb::from_cards([
        CardData {
            cost: 7,
            ..card(CONFLUX, 122_263, "LOCATION")
        },
        dragon("DRAGON_X", 901, 5),
        dragon("DRAGON_Y", 902, 8),
        card("OTHER_SRC", 903, "MINION"),
    ])))
    .with_now(Box::new(|| 1_789_819_200_000))
}

/// 场景行经解析器喂给 tracker（一批）。
fn log(p: &mut PowerLogParser, t: &mut Tracker, text: &str) {
    t.feed_power_events(&lines(p, text), false, true);
}

/// 解析器开一局（本地玩家 1，第 3 个半回合、我方行动），双方各一座未来的时光流汇在场：对手的 50、我方的 51。
fn begin(t: &mut Tracker) -> PowerLogParser {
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
        &mut p,
        t,
        &format!(
            "@1 TURN=3\n@2 CURRENT_PLAYER=1\n@1 STEP=MAIN_READY\n\
             +50 {CONFLUX}\n:t=LOCATION\n:p=2\n:z=PLAY\n\
             +51 {CONFLUX}\n:t=LOCATION\n:p=1\n:z=PLAY\n@1 STEP=MAIN_ACTION"
        ),
    );
    p
}

/// 一次使用地标：召唤 `summoned`（实体 `minion`），再把它的复制（实体 `copy`）创建进手，两者的 `CREATOR` 都指向地标实体。
struct Use<'a> {
    location: i64,
    controller: i64,
    minion: i64,
    summoned: &'a str,
    copy: i64,
}

/// 对手的复制身份隐藏，我方的带卡号（日志对我方手牌公开）。
fn use_location(p: &mut PowerLogParser, t: &mut Tracker, u: &Use<'_>) {
    let Use {
        location,
        controller,
        minion,
        summoned,
        copy,
    } = *u;
    let copy_head = if controller == 1 {
        format!("+{copy} {summoned}\n:t=M")
    } else {
        format!("+{copy}")
    };
    log(
        p,
        t,
        &format!(
            ">PLAY {location} 0\n>POWER {location} 0\n\
             +{minion} {summoned}\n:t=M\n:p={controller}\n:z=PLAY\n:CREATOR={location}\n\
             {copy_head}\n:p={controller}\n:z=HAND\n:CREATOR={location}\n.\n."
        ),
    );
}

/// 对手用地标 50。
fn opp_use(p: &mut PowerLogParser, t: &mut Tracker, minion: i64, summoned: &str, copy: i64) {
    use_location(
        p,
        t,
        &Use {
            location: 50,
            controller: 2,
            minion,
            summoned,
            copy,
        },
    );
}

/// 我方用地标 51。
fn my_use(p: &mut PowerLogParser, t: &mut Tracker, minion: i64, summoned: &str, copy: i64) {
    use_location(
        p,
        t,
        &Use {
            location: 51,
            controller: 1,
            minion,
            summoned,
            copy,
        },
    );
}

fn find(hand: &[OppHandCardVM], entity_id: i64) -> &OppHandCardVM {
    hand.iter()
        .find(|c| c.entity_id == entity_id)
        .unwrap_or_else(|| panic!("对手手牌里应有实体 {entity_id}：{hand:?}"))
}

/// 对手手牌一张的候选卡号。
fn candidates(t: &Tracker, entity_id: i64) -> Option<Vec<String>> {
    let hand = t.opp_vm().hand;
    find(&hand, entity_id)
        .possible_cards
        .as_ref()
        .map(|pool| pool.iter().map(|c| c.card_id.clone()).collect())
}

fn want(ids: &[&str]) -> Option<Vec<String>> {
    Some(ids.iter().map(|id| (*id).to_owned()).collect())
}

/// 地标 `location` 最近一次（某个块里）召唤的随从卡号。
fn latest(t: &Tracker, location: i64) -> Option<&str> {
    t.cs.history
        .conflux_latest_summon
        .get(&location)
        .map(|(_, card_id)| card_id.as_str())
}

/// 一次「满场」的使用：发现了，但召唤不出来，只有复制（实体 `copy`）进手。
fn opp_use_without_summon(p: &mut PowerLogParser, t: &mut Tracker, copy: i64) {
    log(
        p,
        t,
        &format!(">PLAY 50 0\n>POWER 50 0\n+{copy}\n:p=2\n:z=HAND\n:CREATOR=50\n.\n."),
    );
}

fn guess(t: &Tracker, entity_id: i64) -> Option<&str> {
    t.cs.history
        .conflux_hand_guess
        .get(&entity_id)
        .map(String::as_str)
}

/// 对手的地标召唤龙 X、复制进手 → 候选只有 X；再召唤 Y 后新进手的 → Y，先前那张仍是 X；随从离场不改账。
#[test]
fn opponent_copy_is_the_minion_the_same_location_just_summoned() {
    let mut t = tracker();
    let mut p = begin(&mut t);
    opp_use(&mut p, &mut t, 60, "DRAGON_X", 61);
    let hand = t.opp_vm().hand;
    let copy = find(&hand, 61);
    assert_eq!(copy.card_id, None, "复制的身份仍隐藏");
    assert_eq!(copy.creator_card_id.as_deref(), Some(CONFLUX));
    assert_eq!(
        copy.possible_cards.as_ref().map(|pool| pool
            .iter()
            .map(|c| (c.card_id.as_str(), c.cost))
            .collect::<Vec<_>>()),
        Some(vec![("DRAGON_X", 5)]),
        "单张候选，带卡库费用"
    );
    assert_eq!(latest(&t, 50), Some("DRAGON_X"));

    opp_use(&mut p, &mut t, 62, "DRAGON_Y", 63);
    assert_eq!(candidates(&t, 63), want(&["DRAGON_Y"]));
    assert_eq!(
        candidates(&t, 61),
        want(&["DRAGON_X"]),
        "已进手的复制不随后来的召唤改"
    );

    log(&mut p, &mut t, "@60 z=GRAVEYARD\n@62 z=GRAVEYARD");
    assert_eq!(candidates(&t, 61), want(&["DRAGON_X"]));
    assert_eq!(candidates(&t, 63), want(&["DRAGON_Y"]));
    assert_eq!(
        latest(&t, 50),
        Some("DRAGON_Y"),
        "随从离场不清记录（绑不绑看块，见下面的满场用例）"
    );
}

/// 创建者不是这座地标（别的随从召唤了龙又生成了牌）→ 不给；地标还没召唤过就进手的 → 不给；地标召唤过、
/// 复制却不在任何块里进手（顶层行）→ 也不给（拿不准不猜）。
#[test]
fn other_creators_and_locations_without_a_summon_get_no_candidate() {
    let mut t = tracker();
    let mut p = begin(&mut t);
    log(
        &mut p,
        &mut t,
        "+70 OTHER_SRC\n:t=M\n:p=2\n:z=PLAY\n>POWER 70 0\n\
         +71 DRAGON_X\n:t=M\n:p=2\n:z=PLAY\n:CREATOR=70\n+72\n:p=2\n:z=HAND\n:CREATOR=70\n.",
    );
    assert_eq!(candidates(&t, 72), None, "创建者不是地标");
    assert!(t.cs.history.conflux_latest_summon.is_empty());

    log(
        &mut p,
        &mut t,
        "+73\n:p=2\n:z=HAND\n:CREATOR=50\n@1 STEP=MAIN_ACTION",
    );
    assert_eq!(candidates(&t, 73), None, "地标还没召唤过");
    assert_eq!(guess(&t, 73), None);

    opp_use(&mut p, &mut t, 60, "DRAGON_X", 61);
    assert_eq!(candidates(&t, 61), want(&["DRAGON_X"]));
    log(
        &mut p,
        &mut t,
        "+74\n:p=2\n:z=HAND\n:CREATOR=50\n@1 STEP=MAIN_ACTION",
    );
    assert_eq!(
        candidates(&t, 74),
        None,
        "不在任何块里进手：不是这次使用的复制"
    );
    assert_eq!(guess(&t, 74), None);
}

/// G3-D1：满场使用——发现的龙召唤不出来、复制照样进手。块里没有召唤，就不绑到这座地标上次召唤（已阵亡）的那条；
/// 下一次正常使用照常绑，先前那张仍然不给。
#[test]
fn full_board_use_without_a_summon_binds_nothing() {
    let mut t = tracker();
    let mut p = begin(&mut t);
    opp_use(&mut p, &mut t, 60, "DRAGON_X", 61);
    assert_eq!(candidates(&t, 61), want(&["DRAGON_X"]));
    log(&mut p, &mut t, "@60 z=GRAVEYARD");

    opp_use_without_summon(&mut p, &mut t, 63);
    let hand = t.opp_vm().hand;
    let copy = find(&hand, 63);
    assert_eq!(copy.creator_card_id.as_deref(), Some(CONFLUX), "来源照标");
    assert_eq!(copy.possible_cards, None, "这次没召唤：不绑上次的 X");
    assert_eq!(guess(&t, 63), None);
    assert_eq!(
        latest(&t, 50),
        Some("DRAGON_X"),
        "上次的记录还在，只是块对不上"
    );

    opp_use(&mut p, &mut t, 64, "DRAGON_Y", 65);
    assert_eq!(candidates(&t, 65), want(&["DRAGON_Y"]));
    assert_eq!(candidates(&t, 63), None, "满场那次的复制仍然不给");
    assert_eq!(candidates(&t, 61), want(&["DRAGON_X"]));
}

/// 两边都记：我方地标召唤的也按地标实体入账，复制进手的那张可查；两座地标各记各的。
#[test]
fn both_sides_are_tracked_per_location_entity() {
    let mut t = tracker();
    let mut p = begin(&mut t);
    my_use(&mut p, &mut t, 80, "DRAGON_Y", 81);
    assert_eq!(latest(&t, 51), Some("DRAGON_Y"));
    assert_eq!(guess(&t, 81), Some("DRAGON_Y"), "我方那张进手后同样可查");
    assert_eq!(latest(&t, 50), None, "对手的地标还没用过");

    opp_use(&mut p, &mut t, 60, "DRAGON_X", 61);
    assert_eq!(
        (latest(&t, 50), latest(&t, 51)),
        (Some("DRAGON_X"), Some("DRAGON_Y"))
    );
    assert_eq!(candidates(&t, 61), want(&["DRAGON_X"]));
    assert_eq!(
        guess(&t, 81),
        Some("DRAGON_Y"),
        "对手那座的召唤不碰我方的账"
    );
}

/// 复制离手（打出 / 洗回牌库）后绑定作废；洗回去再抽回来的那次不再猜——那时「最近召唤的」已不是它。
#[test]
fn leaving_the_hand_drops_the_binding() {
    let mut t = tracker();
    let mut p = begin(&mut t);
    opp_use(&mut p, &mut t, 60, "DRAGON_X", 61);
    opp_use(&mut p, &mut t, 62, "DRAGON_Y", 63);
    // 对手打出 63：揭示身份并入场
    log(&mut p, &mut t, ">PLAY 63 0\n~63 DRAGON_Y\n:t=M\n:z=PLAY\n.");
    assert_eq!(guess(&t, 63), None, "打出后不再留账");
    assert!(t.opp_vm().hand.iter().all(|c| c.entity_id != 63), "已离手");
    // 61 洗回牌库再抽回来：中间地标又召唤了 Z
    log(&mut p, &mut t, "@61 z=DECK");
    assert_eq!(guess(&t, 61), None);
    opp_use(&mut p, &mut t, 64, "DRAGON_Y", 65);
    log(&mut p, &mut t, "@61 z=HAND");
    assert_eq!(
        candidates(&t, 61),
        None,
        "再抽回来的不按现在的「最近召唤」猜"
    );
    assert_eq!(candidates(&t, 65), want(&["DRAGON_Y"]));
}

/// 回溯：GAME_RESET 撤销最近一次使用地标的动作，两本账随动作检查点一起回到使用前。
#[test]
fn rollback_restores_the_bindings_with_the_action_checkpoint() {
    let mut t = tracker();
    let mut p = begin(&mut t);
    opp_use(&mut p, &mut t, 60, "DRAGON_X", 61);
    opp_use(&mut p, &mut t, 62, "DRAGON_Y", 63);
    assert_eq!(candidates(&t, 63), want(&["DRAGON_Y"]));
    assert_eq!(latest(&t, 50), Some("DRAGON_Y"));

    log(&mut p, &mut t, ">GAME_RESET 50 0\n.");
    assert_eq!(guess(&t, 63), None, "撤销的那次使用不留账");
    assert_eq!(latest(&t, 50), Some("DRAGON_X"));
    assert_eq!(candidates(&t, 61), want(&["DRAGON_X"]));
}

/// 客户端内重连：全量快照把整手牌重放成 CREATED→HAND，已有的绑定首次写入为准——召唤过第一张复制的 X 已阵亡，
/// 重放时「最近召唤的」是 Y，也不能把第一张改成 Y。
#[test]
fn reconnect_replay_keeps_the_earlier_bindings() {
    let mut t = tracker();
    let mut p = begin(&mut t);
    opp_use(&mut p, &mut t, 60, "DRAGON_X", 61);
    opp_use(&mut p, &mut t, 62, "DRAGON_Y", 63);
    log(&mut p, &mut t, "@60 z=GRAVEYARD");

    log(
        &mut p,
        &mut t,
        &format!(
            "{RECREATE}\n+50 {CONFLUX}\n:t=LOCATION\n:p=2\n:z=PLAY\n\
             +60 DRAGON_X\n:t=M\n:p=2\n:z=GRAVEYARD\n:CREATOR=50\n\
             +61\n:p=2\n:z=HAND\n:CREATOR=50\n\
             +62 DRAGON_Y\n:t=M\n:p=2\n:z=PLAY\n:CREATOR=50\n\
             +63\n:p=2\n:z=HAND\n:CREATOR=50\n@1 STEP=MAIN_ACTION"
        ),
    );
    assert!(t.cs.game.in_game, "用例前提：客户端内重连仍在局内");
    assert_eq!(
        candidates(&t, 61),
        want(&["DRAGON_X"]),
        "重放不改写断线前的结论"
    );
    assert_eq!(candidates(&t, 63), want(&["DRAGON_Y"]));
    assert_eq!(latest(&t, 50), Some("DRAGON_Y"));
}

/// G3-D2：断线期间地标又用过——新召唤的龙（64，仍在场）与新进手的复制（65）只在快照里以顶层的 `CREATED→PLAY` /
/// `CREATED→HAND` 出现，不在任何块里：既不新建绑定（65 不按快照推出的「最近召唤」猜），也不改写召唤记录；
/// 断线前的两张绑定原样带回。
#[test]
fn snapshot_replay_neither_binds_new_copies_nor_records_summons() {
    let mut t = tracker();
    let mut p = begin(&mut t);
    opp_use(&mut p, &mut t, 60, "DRAGON_X", 61);
    opp_use(&mut p, &mut t, 62, "DRAGON_Y", 63);
    log(&mut p, &mut t, "@60 z=GRAVEYARD");
    assert_eq!(latest(&t, 50), Some("DRAGON_Y"));

    log(
        &mut p,
        &mut t,
        &format!(
            "{RECREATE}\n+50 {CONFLUX}\n:t=LOCATION\n:p=2\n:z=PLAY\n\
             +60 DRAGON_X\n:t=M\n:p=2\n:z=GRAVEYARD\n:CREATOR=50\n\
             +61\n:p=2\n:z=HAND\n:CREATOR=50\n\
             +62 DRAGON_Y\n:t=M\n:p=2\n:z=GRAVEYARD\n:CREATOR=50\n\
             +63\n:p=2\n:z=HAND\n:CREATOR=50\n\
             +64 DRAGON_X\n:t=M\n:p=2\n:z=PLAY\n:CREATOR=50\n\
             +65\n:p=2\n:z=HAND\n:CREATOR=50\n@1 STEP=MAIN_ACTION"
        ),
    );
    assert!(t.cs.game.in_game, "用例前提：客户端内重连仍在局内");
    let hand = t.opp_vm().hand;
    assert_eq!(
        find(&hand, 65).creator_card_id.as_deref(),
        Some(CONFLUX),
        "来源照标"
    );
    assert_eq!(
        find(&hand, 65).possible_cards,
        None,
        "缺口里进手的复制不按快照推出的「最近召唤」绑"
    );
    assert_eq!(guess(&t, 65), None);
    assert_eq!(candidates(&t, 61), want(&["DRAGON_X"]), "断线前的绑定带回");
    assert_eq!(candidates(&t, 63), want(&["DRAGON_Y"]));
    assert_eq!(
        latest(&t, 50),
        Some("DRAGON_Y"),
        "快照里在场的 64（X）不记成「本块召唤」"
    );

    // 重连后地标再正常用一次：照常绑这一次召唤的
    opp_use(&mut p, &mut t, 66, "DRAGON_Y", 67);
    assert_eq!(candidates(&t, 67), want(&["DRAGON_Y"]));
    assert_eq!(candidates(&t, 65), None, "缺口里那张仍然不给");
}
