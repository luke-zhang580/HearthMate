//! 块发起实体、PLAY 目标实体与 `SUB_SPELL_END` 的消费侧。
//! 解析器已转发 `block_source_entity` / `play_target_entity` / `subSpellEnd`；本文件只测
//! tracker 怎么用它们：黑角 `CATA_720` 的烧牌账、宝石囤积者 `CATA_897` 的弃牌身份、遗宝挖掘工 `TLC_109`
//! 的同稀有度发现池、恶念变异体 `CATA_697` 的复制身份。每族一条正例、一条「信息不足不猜」。
//!
//! 事件一律由场景行经解析器产生（`lanes/COMMON.md` 21:05 补充），不手写 zone 事件字面量。

use hm_contract::types::{DynamicRelatedKind, GraveKind, MatchSide};
use hm_core::cards_db::CardData;
use hm_core::events::PowerEvent;
use hm_core::log::power::PowerLogParser;
use hm_core::rules::RuleSet;
use hm_core::test_support::scenario::{effect_parser, lines};
use hm_core::test_support::MapCardsDb;
use hm_core::tracker::session::ActorCards;
use hm_core::tracker::Tracker;

/// 黑角烧牌特效的 `SUB_SPELL_START` 行（`power.rs` `SUB_SPELL_PREFABS` 里的 DeckBurn）。
fn deck_burn_start(source: i64, targets: usize) -> String {
    format!(
        "SUB_SPELL_START - SpellPrefabGUID=ReuseFX_Generic_DeckAE_DeckBurn_SourceSide_Super:0123abcd Source={source} TargetCount={targets}"
    )
}

fn card(id: &str, dbf_id: i64, card_type: &str, class: &str, rarity: &str, cost: i64) -> CardData {
    CardData {
        name: format!("卡{id}"),
        cost,
        card_class: Some(class.into()),
        rarity: Some(rarity.into()),
        ..hm_core::test_support::scenario::card(id, dbf_id, card_type)
    }
}

/// 四张查询卡（卡文 / 稀有度 / 职业按 `cards_zhCN` 核过）、双方牌库 / 手牌里的牌、同稀有度发现池的候选。
fn cards() -> Vec<CardData> {
    vec![
        card("CATA_720", 122_635, "MINION", "NEUTRAL", "LEGENDARY", 7),
        card("CATA_897", 123_660, "MINION", "NEUTRAL", "COMMON", 3),
        card("TLC_109", 117_889, "MINION", "NEUTRAL", "COMMON", 3),
        card("CATA_697", 123_604, "MINION", "DEMONHUNTER", "EPIC", 3),
        // 黑角会烧掉的 ≤2 费牌（双方牌库）与留下的 5 费牌
        card("CHEAP_A", 11, "MINION", "MAGE", "COMMON", 1),
        card("CHEAP_B", 12, "SPELL", "WARLOCK", "COMMON", 2),
        card("KEEP_5", 13, "MINION", "NEUTRAL", "COMMON", 5),
        // 囤积者弃掉 / 变异体复制的手牌
        card("HELD_A", 21, "SPELL", "WARLOCK", "COMMON", 4),
        card("HELD_B", 22, "MINION", "WARLOCK", "COMMON", 2),
        card("FEL_SPELL", 23, "SPELL", "DEMONHUNTER", "COMMON", 2),
        // 挖掘工消灭的牌库顶（稀有）与各稀有度的发现候选
        card("TOP_R", 31, "MINION", "NEUTRAL", "RARE", 4),
        card("TOP_E", 32, "SPELL", "NEUTRAL", "EPIC", 6),
        card("RARE_M", 33, "SPELL", "MAGE", "RARE", 2),
        card("RARE_N", 34, "MINION", "NEUTRAL", "RARE", 3),
        card("RARE_W", 35, "MINION", "WARLOCK", "RARE", 3),
        card("COMMON_N", 36, "MINION", "NEUTRAL", "COMMON", 1),
        card("HERO_08", 637, "HERO", "MAGE", "FREE", 0),
        card("HERO_07", 893, "HERO", "WARLOCK", "FREE", 0),
    ]
}

/// 开局到第 3 回合（本地 = 1、对手 = 2），我方法师；对手职业由各用例自己给（或不给）。
fn tracker() -> Tracker {
    let db = MapCardsDb {
        alias_lookup: true,
        class_lookup: true,
        gen_pool: true,
        ..MapCardsDb::from_cards(cards())
    };
    let mut t = Tracker::new(Box::new(db))
        .with_now(Box::new(|| 1_789_819_200_000))
        .with_rules(Box::new(RuleSet::default()));
    feed(
        &mut t,
        vec![
            PowerEvent::GameStart {
                synthesized: None,
                reconnect: None,
                log_time: None,
            },
            PowerEvent::LocalPlayer {
                player_id: 1,
                name: Some("Me#1".into()),
            },
            PowerEvent::PlayerName {
                player_id: 2,
                name: "Opp#2".into(),
            },
            PowerEvent::Turn {
                turn: 3,
                current_player_id: 1,
            },
            hero(1, "HERO_08", "MAGE"),
        ],
    );
    t
}

fn hero(player_id: i64, hero_card_id: &str, class: &str) -> PowerEvent {
    PowerEvent::Hero {
        player_id,
        hero_card_id: hero_card_id.into(),
        card_class: Some(class.into()),
    }
}

fn feed(t: &mut Tracker, evs: Vec<PowerEvent>) {
    t.feed_power_events(&evs, false, true);
}

/// 场景行经解析器喂给 tracker（一批）。
fn log(t: &mut Tracker, p: &mut PowerLogParser, text: &str) {
    feed(t, lines(p, text));
}

/// 解析器在对局中建好 `entities`（场景行，区移动喂给 tracker）。开局、本地玩家与回合已由 [`tracker`]
/// 直接喂入，解析器只补自己的实体表。
fn begun(t: &mut Tracker, entities: &str) -> PowerLogParser {
    let mut p = effect_parser();
    lines(&mut p, "@1 STEP=MAIN_READY");
    log(t, &mut p, &format!("{entities}\n@1 STEP=MAIN_ACTION"));
    p
}

/// 手里的 `eid` 打出，战吼在嵌套的 POWER 块里做 `body`（打出者自己的区移动推迟到 PLAY 块尾）。
fn battlecry(eid: i64, target: i64, body: &str) -> String {
    format!(">PLAY {eid} {target}\n@{eid} z=PLAY\n>POWER {eid} 0\n{body}\n.\n.")
}

/// 客户端内重连的快照头（同 `reconnect_replay.rs` 的 `RECONNECT_SCENARIO`）：`CREATE_GAME` + GameEntity 已在
/// `MAIN_ACTION` + 两个 Player，解析器据此标 `reconnect`，随后的实体定义按快照重放（`synthesized_snapshot`）。
const RECONNECT_HEAD: &str = "CREATE_GAME
GameEntity EntityID=1
:STEP=MAIN_ACTION
Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]
:t=PLAYER
Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]
:t=PLAYER
";

/// 用新解析器重放一份快照（客户端内重连：tracker 仍在局内，`cs` 不重置、打出记录标缺口），返回之后继续用的解析器。
fn reconnect(t: &mut Tracker, entities: &str) -> PowerLogParser {
    let mut p = PowerLogParser::new();
    log(
        t,
        &mut p,
        &format!("{RECONNECT_HEAD}{entities}\n@1 STEP=MAIN_ACTION"),
    );
    p
}

fn related(
    t: &Tracker,
    card_id: &str,
    side: MatchSide,
    entity_id: Option<i64>,
) -> Option<hm_contract::types::DynamicRelatedVM> {
    let vm = t.dynamic_related_for(card_id, side, entity_id)?;
    assert_eq!(vm.kind, DynamicRelatedKind::Genpool);
    Some(vm)
}

fn ids(t: &Tracker, card_id: &str, side: MatchSide, entity_id: Option<i64>) -> Option<Vec<String>> {
    related(t, card_id, side, entity_id).map(|vm| vm.cards.into_iter().map(|c| c.card_id).collect())
}

fn want(list: &[&str]) -> Option<Vec<String>> {
    Some(list.iter().map(|id| (*id).to_owned()).collect())
}

fn grave_has(t: &Tracker, mine: bool, card_id: &str, kind: GraveKind) -> bool {
    let grave = if mine {
        &t.cs.history.grave.mine
    } else {
        &t.cs.history.grave.opp
    };
    grave
        .values()
        .any(|g| g.card_id == card_id && g.kind == kind && g.count == 1)
}

fn opp_hand_identity(t: &Tracker, entity_id: i64) -> (Option<String>, Option<String>) {
    let rec =
        t.cs.opp_hand
            .get(&entity_id)
            .unwrap_or_else(|| panic!("实体 {entity_id} 应在对手手牌登记里"));
    (rec.card_id.clone(), rec.creator_card_id.clone())
}

/* ───────────────────────────── 黑角 CATA_720 ───────────────────────────── */

/// 我方黑角：DeckBurn 的 `SUB_SPELL_END` 把 `Targets[i]`（双方牌库各一张 ≤2 费）记到黑角实体名下，
/// 身份按离库时的来源反查；被烧的实体本身照常走牌库扣减与墓地（我方 / 对手各记一张「磨掉」）。
/// 悬停黑角（按实体或按方）列出烧掉的牌，标题用专用键；对手没有黑角，对手侧不出。
#[test]
fn blackhorn_burn_records_both_decks_and_lists_on_hover() {
    let mut t = tracker();
    let mut p = begun(
        &mut t,
        "+60 CATA_720\n:t=M\n:p=1\n:z=HAND\n+61 CHEAP_A\n:t=M\n:p=1\n:z=DECK\n+62\n:p=2\n:z=DECK\n\
         +63 KEEP_5\n:t=M\n:p=1\n:z=DECK",
    );
    assert!(
        ids(&t, "CATA_720", MatchSide::Me, Some(60)).is_none(),
        "还没打出：没有烧过牌，不出"
    );
    let burn = format!(
        "{}\nSource = [entityName=黑角 id=60 zone=PLAY zonePos=1 cardId=CATA_720 player=1]\n\
         Targets[0] = [entityName=A id=61 zone=DECK zonePos=0 cardId=CHEAP_A player=1]\n\
         Targets[1] = [entityName=B id=62 zone=DECK zonePos=0 cardId=CHEAP_B player=2]\n\
         @61 z=GRAVEYARD\n~62 CHEAP_B\n:z=GRAVEYARD\nSUB_SPELL_END",
        deck_burn_start(60, 2)
    );
    log(&mut t, &mut p, &battlecry(60, 0, &burn));

    assert_eq!(
        t.cs.history.deck_burned_by.get(&60),
        Some(&ActorCards {
            controller: 1,
            cards: vec!["CHEAP_A".into(), "CHEAP_B".into()],
        })
    );
    // 「已从牌库移除」账与墓地账：原路走流水线，这里只核它们确实落了
    assert!(
        t.cs.my_deck_debited.contains(&61),
        "我方被烧的牌已从牌库扣掉"
    );
    assert!(
        t.cs.history.opp_deck_debited.contains(&62),
        "对手被烧的牌（揭示了身份）已记离库"
    );
    assert!(grave_has(&t, true, "CHEAP_A", GraveKind::Milled));
    assert!(grave_has(&t, false, "CHEAP_B", GraveKind::Milled));
    assert!(!t.cs.my_deck_debited.contains(&63), "5 费那张没被烧");

    let vm = related(&t, "CATA_720", MatchSide::Me, Some(60)).expect("悬停黑角实体应列烧掉的牌");
    assert_eq!(vm.title_key.as_deref(), Some("pop.genPoolBurned"));
    assert_eq!(vm.unknown_count, None);
    let listed: Vec<&str> = vm.cards.iter().map(|c| c.card_id.as_str()).collect();
    assert_eq!(listed, ["CHEAP_A", "CHEAP_B"], "按费用排序，双方牌库的都列");
    assert_eq!(
        ids(&t, "CATA_720", MatchSide::Me, None),
        want(&["CHEAP_A", "CHEAP_B"]),
        "不带实体按方汇总"
    );
    assert!(
        ids(&t, "CATA_720", MatchSide::Opp, None).is_none(),
        "对手没有黑角"
    );
}

/// 信息不足：特效不在任何块里且 `Source=0`（来源实体解析不出）→ 不知道是谁烧的，不记；
/// 块里有一张被烧的牌离库时没揭示身份 → 已知的照列、未知的只计数，不替它猜。
#[test]
fn blackhorn_burn_without_source_or_identity_does_not_guess() {
    let mut t = tracker();
    let mut p = begun(
        &mut t,
        "+60 CATA_720\n:t=M\n:p=1\n:z=PLAY\n+61 CHEAP_A\n:t=M\n:p=1\n:z=DECK\n+62\n:p=2\n:z=DECK",
    );
    // 不在块里：解析器仍发事件，但来源为 0
    log(
        &mut t,
        &mut p,
        &format!(
            "{}\nTargets[0] = [entityName=A id=61 zone=DECK zonePos=0 cardId=CHEAP_A player=1]\nSUB_SPELL_END",
            deck_burn_start(0, 1)
        ),
    );
    assert!(
        t.cs.history.deck_burned_by.is_empty(),
        "来源实体 0：不知道是谁烧的，不记"
    );
    assert!(ids(&t, "CATA_720", MatchSide::Me, Some(60)).is_none());

    // 黑角的块里：我方那张身份可见、对手那张离库时没揭示
    let burn = format!(
        "{}\nTargets[0] = [entityName=A id=61 zone=DECK zonePos=0 cardId=CHEAP_A player=1]\n\
         Targets[1] = [entityName=B id=62 zone=DECK zonePos=0 cardId= player=2]\n\
         @61 z=GRAVEYARD\n@62 z=GRAVEYARD\nSUB_SPELL_END",
        deck_burn_start(60, 2)
    );
    log(&mut t, &mut p, &format!(">POWER 60 0\n{burn}\n."));
    assert_eq!(
        t.cs.history.deck_burned_by.get(&60),
        Some(&ActorCards {
            controller: 1,
            cards: vec!["CHEAP_A".into(), String::new()],
        }),
        "未揭示的记空串"
    );
    let vm = related(&t, "CATA_720", MatchSide::Me, Some(60)).expect("已知的那张仍列出");
    let listed: Vec<&str> = vm.cards.iter().map(|c| c.card_id.as_str()).collect();
    assert_eq!(listed, ["CHEAP_A"]);
    assert_eq!(vm.unknown_count, Some(1), "身份未知的只计数");
}

/* ───────────────────────────── 宝石囤积者 CATA_897 ───────────────────────────── */

/// 对手囤积者：战吼在它的 POWER 块里把一张手牌弃进墓地（弃牌时揭示），记到这个囤积者实体名下；
/// 悬停囤积者列那张牌（标题「它弃掉的牌」）。亡语在它的 TRIGGER 块里给对手一张身份未知的新牌
/// （CREATOR = 囤积者）→ 身份就是弃掉的那张。两个同名囤积者靠实体 id 各记各的。
#[test]
fn hoarder_discard_names_the_deathrattle_return_per_entity() {
    let mut t = tracker();
    feed(&mut t, vec![hero(2, "HERO_07", "WARLOCK")]);
    let mut p = begun(
        &mut t,
        "+50 CATA_897\n:t=M\n:p=2\n:z=HAND\n+51 CATA_897\n:t=M\n:p=2\n:z=HAND\n\
         +52\n:p=2\n:z=HAND\n+53\n:p=2\n:z=HAND",
    );
    log(
        &mut t,
        &mut p,
        &battlecry(50, 0, "~52 HELD_A\n:z=GRAVEYARD"),
    );
    log(
        &mut t,
        &mut p,
        &battlecry(51, 0, "~53 HELD_B\n:z=GRAVEYARD"),
    );

    assert_eq!(
        t.cs.history.discarded_by_entity.get(&50),
        Some(&ActorCards {
            controller: 2,
            cards: vec!["HELD_A".into()],
        })
    );
    assert!(
        grave_has(&t, false, "HELD_A", GraveKind::Discarded),
        "弃牌账照常"
    );
    let vm = related(&t, "CATA_897", MatchSide::Opp, Some(50)).expect("悬停囤积者实体");
    assert_eq!(
        vm.title_key.as_deref(),
        Some("pop.genPoolDiscardedBy"),
        "专用标题「它弃掉的牌」，不借通用弃牌池的「本局弃牌」（L5b-4）"
    );
    assert_eq!(
        ids(&t, "CATA_897", MatchSide::Opp, Some(50)),
        want(&["HELD_A"])
    );
    assert_eq!(
        ids(&t, "CATA_897", MatchSide::Opp, Some(51)),
        want(&["HELD_B"])
    );
    assert_eq!(
        ids(&t, "CATA_897", MatchSide::Opp, None),
        want(&["HELD_B", "HELD_A"]),
        "不带实体按方汇总（按费用排序）"
    );
    assert!(
        ids(&t, "CATA_897", MatchSide::Me, None).is_none(),
        "我方没有囤积者"
    );

    // 51 号先死：亡语给回的新牌（身份未知、CREATOR = 51）= HELD_B
    log(
        &mut t,
        &mut p,
        ">DEATHS 1 0\n@51 z=GRAVEYARD\n.\n>TRIGGER 51 0 DEATHRATTLE\n+80\n:p=2\n:z=HAND\n:CREATOR=51\n.",
    );
    assert_eq!(
        opp_hand_identity(&t, 80),
        (Some("HELD_B".into()), Some("CATA_897".into()))
    );
    log(
        &mut t,
        &mut p,
        ">DEATHS 1 0\n@50 z=GRAVEYARD\n.\n>TRIGGER 50 0 DEATHRATTLE\n+81\n:p=2\n:z=HAND\n:CREATOR=50\n.",
    );
    assert_eq!(
        opp_hand_identity(&t, 81),
        (Some("HELD_A".into()), Some("CATA_897".into()))
    );
    let hand = t.opp_vm().hand;
    let shown: Vec<Option<&str>> = hand
        .iter()
        .filter(|c| matches!(c.entity_id, 80 | 81))
        .map(|c| c.card_id.as_deref())
        .collect();
    assert_eq!(
        shown,
        [Some("HELD_B"), Some("HELD_A")],
        "对手手牌面板直接显示身份"
    );
}

#[test]
fn hoarder_uses_the_public_enchantment_to_identify_its_returned_card() {
    let mut t = tracker();
    let mut p = begun(
        &mut t,
        "+50 CATA_897\n:t=M\n:p=2\n:z=HAND\n+52\n:p=2\n:z=HAND\n+53\n:p=2\n:z=HAND",
    );
    log(
        &mut t,
        &mut p,
        &battlecry(
            50,
            52,
            "~52 HELD_A\n:z=GRAVEYARD\n~53 HELD_B\n:z=GRAVEYARD\n\
             +61 CATA_897e3\n:t=E\n:p=2\n:z=SETASIDE\n:ATTACHED=50\n:CREATOR=50\n\
             @61 z=PLAY\n@61 TAG_SCRIPT_DATA_NUM_1=52",
        ),
    );
    log(
        &mut t,
        &mut p,
        ">DEATHS 1 0\n@50 z=GRAVEYARD\n@61 z=REMOVEDFROMGAME\n.\n\
         >TRIGGER 50 0 DEATHRATTLE\n+80\n:p=2\n:z=HAND\n:CREATOR=50\n.",
    );
    assert_eq!(
        opp_hand_identity(&t, 80),
        (Some("HELD_A".into()), Some("CATA_897".into()))
    );
}

#[test]
fn hoarder_discount_enchantment_prices_only_the_returned_hand_entity() {
    let mut t = tracker();
    let mut p = begun(
        &mut t,
        "+50 CATA_897\n:t=M\n:p=2\n:z=HAND\n+52\n:p=2\n:z=HAND\n\
         +53 HELD_A\n:t=S\n:p=2\n:z=HAND",
    );
    log(
        &mut t,
        &mut p,
        &battlecry(50, 52, "~52 HELD_A\n:z=GRAVEYARD"),
    );
    log(
        &mut t,
        &mut p,
        ">DEATHS 1 0\n@50 z=GRAVEYARD\n.\n\
         >TRIGGER 50 0 DEATHRATTLE\n+80\n:p=2\n:z=HAND\n:CREATOR=50\n\
         +90 GBL_003e\n:t=E\n:p=2\n:z=SETASIDE\n:ATTACHED=80\n:CREATOR=50\n@90 z=PLAY\n\
         +91 GBL_003e\n:t=E\n:p=2\n:z=SETASIDE\n:ATTACHED=53\n:CREATOR=50\n@91 z=PLAY\n.",
    );
    let costs = |t: &Tracker| {
        let hand = t.opp_vm().hand;
        [80, 53].map(|entity| hand.iter().find(|c| c.entity_id == entity).unwrap().cost)
    };
    assert_eq!(costs(&t), [Some(3), Some(4)]);
    log(&mut t, &mut p, "@80 COST=1");
    assert_eq!(costs(&t), [Some(1), Some(4)]);
}

/// 信息不足：弃掉的那张离手时没揭示身份 → 不记身份、回手的新牌不标；同一个囤积者弃过两张不同的牌
/// （战吼被复读）→ 分不清回的是哪张，不标；悬停时两张都列、未揭示的只计数。
#[test]
fn hoarder_return_stays_unknown_without_a_single_revealed_discard() {
    let mut t = tracker();
    let mut p = begun(
        &mut t,
        "+50 CATA_897\n:t=M\n:p=2\n:z=HAND\n+51 CATA_897\n:t=M\n:p=2\n:z=HAND\n\
         +52\n:p=2\n:z=HAND\n+53\n:p=2\n:z=HAND\n+54\n:p=2\n:z=HAND",
    );
    // 50 号弃的那张没揭示
    log(&mut t, &mut p, &battlecry(50, 0, "@52 z=GRAVEYARD"));
    // 51 号战吼触发两次，弃了两张不同的牌
    log(
        &mut t,
        &mut p,
        &battlecry(
            51,
            0,
            "~53 HELD_A\n:z=GRAVEYARD\n.\n>POWER 51 0\n~54 HELD_B\n:z=GRAVEYARD",
        ),
    );
    assert_eq!(
        t.cs.history
            .discarded_by_entity
            .get(&50)
            .map(|d| d.cards.clone()),
        Some(vec![String::new()])
    );
    let vm = related(&t, "CATA_897", MatchSide::Opp, Some(50)).expect("弃过一张但身份未知：只计数");
    assert!(vm.cards.is_empty());
    assert_eq!(vm.unknown_count, Some(1));
    assert_eq!(
        ids(&t, "CATA_897", MatchSide::Opp, Some(51)),
        want(&["HELD_B", "HELD_A"])
    );

    log(
        &mut t,
        &mut p,
        ">DEATHS 1 0\n@50 z=GRAVEYARD\n.\n>TRIGGER 50 0 DEATHRATTLE\n+80\n:p=2\n:z=HAND\n:CREATOR=50\n.",
    );
    assert_eq!(
        opp_hand_identity(&t, 80),
        (None, Some("CATA_897".into())),
        "弃的那张身份未知：回手的不标"
    );
    log(
        &mut t,
        &mut p,
        ">DEATHS 1 0\n@51 z=GRAVEYARD\n.\n>TRIGGER 51 0 DEATHRATTLE\n+81\n:p=2\n:z=HAND\n:CREATOR=51\n\
         +82\n:p=2\n:z=HAND\n:CREATOR=51\n.",
    );
    assert_eq!(
        opp_hand_identity(&t, 81).0,
        None,
        "弃过两张不同的牌：分不清，不标"
    );
    assert_eq!(opp_hand_identity(&t, 82).0, None);
}

/* ───────────────────────────── 遗宝挖掘工 TLC_109 ───────────────────────────── */

/// 我方挖掘工：它的 POWER 块里牌库顶那张进墓地（记到挖掘工名下，墓地按「磨掉」记），悬停挖掘工列
/// 「同稀有度 × 本职业 + 中立」的发现池；池子不含挖掘工自己（发现不出来源卡），含被消灭那张本身。
#[test]
fn relic_miner_discover_pool_follows_the_destroyed_cards_rarity() {
    let mut t = tracker();
    let mut p = begun(
        &mut t,
        "+70 TLC_109\n:t=M\n:p=1\n:z=HAND\n+71 TOP_R\n:t=M\n:p=1\n:z=DECK",
    );
    assert!(
        ids(&t, "TLC_109", MatchSide::Me, Some(70)).is_none(),
        "还没消灭牌：不知道稀有度，不出"
    );
    log(&mut t, &mut p, &battlecry(70, 0, "@71 z=GRAVEYARD"));
    assert_eq!(
        t.cs.history.excavator_removed.get(&70),
        Some(&ActorCards {
            controller: 1,
            cards: vec!["TOP_R".into()],
        })
    );
    assert!(grave_has(&t, true, "TOP_R", GraveKind::Milled));
    assert_eq!(
        ids(&t, "TLC_109", MatchSide::Me, Some(70)),
        want(&["RARE_M", "RARE_N", "TOP_R"]),
        "稀有 × 法师 + 中立；术士的稀有牌与普通牌不进"
    );
    assert_eq!(
        ids(&t, "TLC_109", MatchSide::Me, None),
        want(&["RARE_M", "RARE_N", "TOP_R"]),
        "不带实体按方取"
    );
    assert!(
        ids(&t, "TLC_109", MatchSide::Opp, None).is_none(),
        "对手没有挖掘工"
    );
}

/// 信息不足：消灭的那张没揭示身份 → 不知道稀有度，不出；揭示了但对手职业未知 → 发现池展不开，
/// 不出，职业到了才出；同一方两个挖掘工消灭的牌稀有度不同、又不指明实体 → 不猜，不出（按实体各自出）。
#[test]
fn relic_miner_hides_without_identity_class_or_a_single_rarity() {
    let mut t = tracker();
    let mut p = begun(
        &mut t,
        "+70 TLC_109\n:t=M\n:p=1\n:z=HAND\n+71\n:p=1\n:z=DECK\n+72 TLC_109\n:t=M\n:p=2\n:z=HAND\n\
         +73\n:p=2\n:z=DECK\n+74 TLC_109\n:t=M\n:p=2\n:z=HAND\n+75\n:p=2\n:z=DECK",
    );
    // 我方挖掘工：牌库顶那张离库时没揭示
    log(&mut t, &mut p, &battlecry(70, 0, "@71 z=GRAVEYARD"));
    assert_eq!(
        t.cs.history
            .excavator_removed
            .get(&70)
            .map(|a| a.cards.clone()),
        Some(vec![String::new()])
    );
    assert!(
        ids(&t, "TLC_109", MatchSide::Me, Some(70)).is_none(),
        "消灭的那张身份未揭示：不知道稀有度"
    );
    assert!(ids(&t, "TLC_109", MatchSide::Me, None).is_none());

    // 对手挖掘工：消灭了一张稀有，但对手职业还不知道
    log(&mut t, &mut p, &battlecry(72, 0, "~73 TOP_R\n:z=GRAVEYARD"));
    assert!(
        ids(&t, "TLC_109", MatchSide::Opp, Some(72)).is_none(),
        "对手职业未知：发现池展不开"
    );
    feed(&mut t, vec![hero(2, "HERO_07", "WARLOCK")]);
    assert_eq!(
        ids(&t, "TLC_109", MatchSide::Opp, Some(72)),
        want(&["RARE_N", "RARE_W", "TOP_R"]),
        "术士 + 中立的稀有牌"
    );
    assert_eq!(
        ids(&t, "TLC_109", MatchSide::Opp, None),
        want(&["RARE_N", "RARE_W", "TOP_R"]),
        "该方只有一个挖掘工消灭过牌：按方取也出"
    );

    // 对手第二个挖掘工消灭了一张史诗：按实体各自出，按方汇总稀有度不一致 → 不出
    log(&mut t, &mut p, &battlecry(74, 0, "~75 TOP_E\n:z=GRAVEYARD"));
    assert_eq!(
        ids(&t, "TLC_109", MatchSide::Opp, Some(74)),
        want(&["TOP_E"])
    );
    assert!(ids(&t, "TLC_109", MatchSide::Opp, None).is_none());
}

/* ───────────────────────────── 恶念变异体 CATA_697 ───────────────────────────── */

/// 对手变异体：PLAY 块的 `Target=` 是对手手里一张身份已知的邪能法术，战吼在 POWER 块里给对手一张
/// 身份未知的复制（先到），变异体自己的打出区移动推迟到 PLAY 块尾才到并带着 `play_target_entity`
/// → 复制的身份 = 目标那张。
#[test]
fn mutant_copy_takes_the_known_identity_of_its_hand_target() {
    let mut t = tracker();
    let mut p = begun(
        &mut t,
        "+40 FEL_SPELL\n:t=S\n:p=2\n:z=HAND\n+41 CATA_697\n:t=M\n:p=2\n:z=HAND",
    );
    assert_eq!(
        opp_hand_identity(&t, 40).0,
        Some("FEL_SPELL".into()),
        "用例前提：目标身份已知"
    );
    log(
        &mut t,
        &mut p,
        &battlecry(41, 40, "+43\n:p=2\n:z=HAND\n:CREATOR=41"),
    );
    assert_eq!(
        opp_hand_identity(&t, 43),
        (Some("FEL_SPELL".into()), Some("CATA_697".into()))
    );
    assert!(t.cs.mutant_copies.is_empty(), "块尾消费完即清");
    let hand = t.opp_vm().hand;
    let copy = hand
        .iter()
        .find(|c| c.entity_id == 43)
        .expect("复制在对手手牌面板里");
    assert_eq!(copy.card_id.as_deref(), Some("FEL_SPELL"));
}

/// 信息不足：目标是对手手里身份未知的牌 → 复制不标身份（只保留「变异体生成」）；`Target=0` 同样不标。
/// 我方变异体的复制本来就带卡号进手，不经这条路。
#[test]
fn mutant_copy_stays_unknown_when_the_target_is_hidden() {
    let mut t = tracker();
    let mut p = begun(
        &mut t,
        "+40\n:p=2\n:z=HAND\n+41 CATA_697\n:t=M\n:p=2\n:z=HAND\n+42 CATA_697\n:t=M\n:p=2\n:z=HAND\n\
         +44 FEL_SPELL\n:t=S\n:p=1\n:z=HAND\n+45 CATA_697\n:t=M\n:p=1\n:z=HAND",
    );
    log(
        &mut t,
        &mut p,
        &battlecry(41, 40, "+43\n:p=2\n:z=HAND\n:CREATOR=41"),
    );
    assert_eq!(
        opp_hand_identity(&t, 43),
        (None, Some("CATA_697".into())),
        "目标身份未知：不猜"
    );
    log(
        &mut t,
        &mut p,
        &battlecry(42, 0, "+46\n:p=2\n:z=HAND\n:CREATOR=42"),
    );
    assert_eq!(
        opp_hand_identity(&t, 46).0,
        None,
        "Target=0：不知道复制的是哪张"
    );
    assert!(t.cs.mutant_copies.is_empty());

    // 我方变异体：复制带着卡号进手，日志本来就可见
    log(
        &mut t,
        &mut p,
        &battlecry(45, 44, "+47 FEL_SPELL\n:t=S\n:p=1\n:z=HAND\n:CREATOR=45"),
    );
    assert_eq!(t.cs.my_hand.get(&47).map(String::as_str), Some("FEL_SPELL"));
    assert!(t.cs.mutant_copies.is_empty(), "我方的不走待定表");
}

/* ───────────────────── 历史缺口 / 来源过滤 / 身份时刻 / 重放与回溯 ───────────────────── */

/// 三本账都是按事件累计的历史：客户端内重连之后，不带实体的汇总整块不出（缺口期间打出的那只整条缺失，汇总
/// 清单不能当完整的给，与通用弃牌池「缺口后机制池不出」同口径）；带实体的悬停只看那一只，它的战吼在缺口前记完整了，照常给。
#[test]
fn summaries_hide_after_a_history_gap_while_per_entity_hovers_stay() {
    let mut t = tracker();
    feed(&mut t, vec![hero(2, "HERO_07", "WARLOCK")]);
    let mut p = begun(
        &mut t,
        "+60 CATA_720\n:t=M\n:p=1\n:z=HAND\n+61 CHEAP_A\n:t=M\n:p=1\n:z=DECK\n+62\n:p=2\n:z=DECK\n\
         +50 CATA_897\n:t=M\n:p=2\n:z=HAND\n+52\n:p=2\n:z=HAND\n\
         +70 TLC_109\n:t=M\n:p=1\n:z=HAND\n+71 TOP_R\n:t=M\n:p=1\n:z=DECK",
    );
    let burn = format!(
        "{}\nTargets[0] = [entityName=A id=61 zone=DECK zonePos=0 cardId=CHEAP_A player=1]\n\
         Targets[1] = [entityName=B id=62 zone=DECK zonePos=0 cardId=CHEAP_B player=2]\n\
         @61 z=GRAVEYARD\n~62 CHEAP_B\n:z=GRAVEYARD\nSUB_SPELL_END",
        deck_burn_start(60, 2)
    );
    log(&mut t, &mut p, &battlecry(60, 0, &burn));
    log(
        &mut t,
        &mut p,
        &battlecry(50, 0, "~52 HELD_A\n:z=GRAVEYARD"),
    );
    log(&mut t, &mut p, &battlecry(70, 0, "@71 z=GRAVEYARD"));
    assert_eq!(
        ids(&t, "CATA_720", MatchSide::Me, None),
        want(&["CHEAP_A", "CHEAP_B"]),
        "前置：没有缺口时汇总照出"
    );
    assert_eq!(ids(&t, "CATA_897", MatchSide::Opp, None), want(&["HELD_A"]));
    assert_eq!(
        ids(&t, "TLC_109", MatchSide::Me, None),
        want(&["RARE_M", "RARE_N", "TOP_R"])
    );

    // 客户端内重连：三只都还在场、账不重置，但断线期间可能还打出过别的同名牌，汇总不再完整
    reconnect(
        &mut t,
        "+60 CATA_720\n:t=M\n:p=1\n:z=PLAY\n+50 CATA_897\n:t=M\n:p=2\n:z=PLAY\n+70 TLC_109\n:t=M\n:p=1\n:z=PLAY",
    );
    assert!(
        ids(&t, "CATA_720", MatchSide::Me, None).is_none(),
        "黑角汇总有缺口不出"
    );
    assert!(
        ids(&t, "CATA_897", MatchSide::Opp, None).is_none(),
        "囤积者汇总有缺口不出"
    );
    assert!(
        ids(&t, "TLC_109", MatchSide::Me, None).is_none(),
        "挖掘工汇总有缺口不出（漏掉的那只可能稀有度不同）"
    );
    assert_eq!(
        ids(&t, "CATA_720", MatchSide::Me, Some(60)),
        want(&["CHEAP_A", "CHEAP_B"]),
        "按实体照常"
    );
    assert_eq!(
        ids(&t, "CATA_897", MatchSide::Opp, Some(50)),
        want(&["HELD_A"])
    );
    assert_eq!(
        ids(&t, "TLC_109", MatchSide::Me, Some(70)),
        want(&["RARE_M", "RARE_N", "TOP_R"])
    );
}

/// DeckBurn 是通用复用特效：来源卡不是黑角时不记账——别的牌将来用同一特效烧牌，不能混进
/// 黑角的汇总清单。被烧的牌本身照常走墓地。
#[test]
fn deck_burn_from_another_source_card_is_not_blackhorns() {
    let mut t = tracker();
    let mut p = begun(
        &mut t,
        "+60 CATA_720\n:t=M\n:p=1\n:z=PLAY\n+65 KEEP_5\n:t=M\n:p=1\n:z=HAND\n+61 CHEAP_A\n:t=M\n:p=1\n:z=DECK",
    );
    let burn = format!(
        "{}\nTargets[0] = [entityName=A id=61 zone=DECK zonePos=0 cardId=CHEAP_A player=1]\n@61 z=GRAVEYARD\nSUB_SPELL_END",
        deck_burn_start(65, 1)
    );
    log(&mut t, &mut p, &battlecry(65, 0, &burn));
    assert!(
        t.cs.history.deck_burned_by.is_empty(),
        "来源卡不是黑角：不记"
    );
    assert!(
        grave_has(&t, true, "CHEAP_A", GraveKind::Milled),
        "被烧的牌照常进墓地"
    );
    assert!(
        ids(&t, "CATA_720", MatchSide::Me, Some(60)).is_none(),
        "场上的黑角没烧过牌"
    );
    assert!(ids(&t, "CATA_720", MatchSide::Me, None).is_none());
}

/// 烧掉的牌身份取烧掉那一刻：一张牌抽到手（第一次离库时是 CHEAP_A）、在手里变形成 CHEAP_B、洗回牌库、
/// 再被黑角烧掉，账里记的是烧掉那条区移动带的卡号 `CHEAP_B`（`grave_entity_cards`），不看「第一次离库时的身份」。
#[test]
fn burned_card_identity_is_taken_at_burn_time_not_first_deck_exit() {
    let mut t = tracker();
    let mut p = begun(
        &mut t,
        "+60 CATA_720\n:t=M\n:p=1\n:z=HAND\n+61 CHEAP_A\n:t=M\n:p=1\n:z=DECK\n+63 KEEP_5\n:t=M\n:p=1\n:z=DECK",
    );
    // 抽到手（第一次离库，记下 CHEAP_A）→ 在手里变形成 CHEAP_B → 洗回牌库
    log(&mut t, &mut p, "@61 z=HAND");
    assert_eq!(
        t.cs.my_deck_origin.get(&61).map(String::as_str),
        Some("CHEAP_A"),
        "前置：第一次离库时的身份"
    );
    log(
        &mut t,
        &mut p,
        "!61 CHEAP_B\n:t=M\n@1 STEP=MAIN_ACTION\n@61 z=DECK",
    );
    assert!(
        !t.cs.grave_entity_cards.contains_key(&61),
        "前置：还没进过墓地"
    );
    let burn = format!(
        "{}\nTargets[0] = [entityName=B id=61 zone=DECK zonePos=0 cardId=CHEAP_B player=1]\n@61 z=GRAVEYARD\nSUB_SPELL_END",
        deck_burn_start(60, 1)
    );
    log(&mut t, &mut p, &battlecry(60, 0, &burn));
    assert_eq!(
        t.cs.grave_entity_cards.get(&61).map(String::as_str),
        Some("CHEAP_B"),
        "进墓地那一刻的卡号"
    );
    assert_eq!(
        t.cs.history
            .deck_burned_by
            .get(&60)
            .map(|a| a.cards.clone()),
        Some(vec!["CHEAP_B".into()]),
        "记烧掉那一刻的身份"
    );
    assert_eq!(
        ids(&t, "CATA_720", MatchSide::Me, Some(60)),
        want(&["CHEAP_B"])
    );
}

/// 快照重放不是效果：客户端内重连把对手手里一张 `CREATOR` = 囤积者、身份未知的牌以 `CREATED → HAND`
/// 重放，它不在囤积者的亡语块里，不按弃掉的那张标身份；账本身不重置。
#[test]
fn snapshot_replay_does_not_name_hoarder_returns() {
    let mut t = tracker();
    let mut p = begun(
        &mut t,
        "+50 CATA_897\n:t=M\n:p=2\n:z=HAND\n+52\n:p=2\n:z=HAND",
    );
    log(
        &mut t,
        &mut p,
        &battlecry(50, 0, "~52 HELD_A\n:z=GRAVEYARD"),
    );
    assert_eq!(
        t.cs.history
            .discarded_by_entity
            .get(&50)
            .map(|d| d.cards.clone()),
        Some(vec!["HELD_A".into()])
    );
    // 断线期间囤积者死了、亡语已把牌拿回：快照里 50 在墓地、80 在对手手里（CREATOR=50）
    reconnect(
        &mut t,
        "+50 CATA_897\n:t=M\n:p=2\n:z=GRAVEYARD\n+52 HELD_A\n:t=S\n:p=2\n:z=GRAVEYARD\n+80\n:p=2\n:z=HAND\n:CREATOR=50",
    );
    assert_eq!(
        opp_hand_identity(&t, 80),
        (None, Some("CATA_897".into())),
        "快照重放的进手不标身份，只保留创建者"
    );
    assert_eq!(
        t.cs.history
            .discarded_by_entity
            .get(&50)
            .map(|d| d.cards.clone()),
        Some(vec!["HELD_A".into()]),
        "账随客户端内重连保留"
    );
}

/// 回溯块里的区移动不是效果：GAME_RESET 块（哪怕嵌在囤积者 / 挖掘工自己的块里）里的区移动不进账。
#[test]
fn game_reset_moves_do_not_enter_the_ledgers() {
    let mut t = tracker();
    let mut p = begun(
        &mut t,
        "+50 CATA_897\n:t=M\n:p=2\n:z=HAND\n+52\n:p=2\n:z=HAND\n\
         +70 TLC_109\n:t=M\n:p=1\n:z=HAND\n+71 TOP_R\n:t=M\n:p=1\n:z=DECK",
    );
    log(
        &mut t,
        &mut p,
        &battlecry(50, 0, ">GAME_RESET 1 0\n~52 HELD_A\n:z=GRAVEYARD\n."),
    );
    log(
        &mut t,
        &mut p,
        &battlecry(70, 0, ">GAME_RESET 1 0\n@71 z=GRAVEYARD\n."),
    );
    assert!(
        t.cs.history.discarded_by_entity.is_empty(),
        "GAME_RESET 块里的弃牌不记到囤积者名下"
    );
    assert!(
        t.cs.history.excavator_removed.is_empty(),
        "GAME_RESET 块里的消灭不记到挖掘工名下"
    );
    assert!(ids(&t, "CATA_897", MatchSide::Opp, Some(50)).is_none());
    assert!(ids(&t, "TLC_109", MatchSide::Me, Some(70)).is_none());
}
