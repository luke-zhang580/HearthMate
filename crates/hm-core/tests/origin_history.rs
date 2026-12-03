//! 非起始套牌来源历史的端到端矩阵。
//!
//! 原始 Power.log 行经 [`PowerLogParser`] 进入 [`Tracker`]，同一脚本按「每行一批」与「整段一批」
//! 各喂一遍，两种分批的结论必须一致。规则取仓库 `data/rules` 的真表：`RLK_803`（成功施放、
//! 非起始的法术）、`TTN_481`（成功打出、非起始的随从，按卡号排除自身）、`GDB_128`（成功打出、
//! 非起始的恶魔，含 ALL，允许自身）。卡库是合成的最小库，只提供类型与种族。
//!
//! 脚本写法见 `hm_core::test_support::scenario::expand`。解析器只把 id 高于已见最大 id 的
//! `FULL_ENTITY - Creating` 当作新生成，所以各用例按创建顺序递增分配 id：起始牌 4–6 / 20–22，
//! 幸运币 70，场上生成者 80（我方）/ 81（对手），之后生成的牌从 90 起。

use std::path::PathBuf;

use hm_contract::types::MatchSide;
use hm_core::cards_db::CardData;
use hm_core::deckstring::{encode_deckstring, DeckDefinition};
use hm_core::events::PowerEvent;
use hm_core::log::power::PowerLogParser;
use hm_core::rules::RuleSet;
use hm_core::test_support::scenario;
use hm_core::tracker::Tracker;

fn rules() -> RuleSet {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("data")
        .join("rules");
    let rules = RuleSet::load(&dir);
    for id in ["RLK_803", "TTN_481", "GDB_128"] {
        assert!(rules.gen_pool_of(id).is_some(), "genPool.json 缺 {id}");
    }
    rules
}

fn card(id: &str, dbf_id: i64, card_type: &str, races: &[&str]) -> CardData {
    let mut card = scenario::card(id, dbf_id, card_type);
    if !races.is_empty() {
        card.races = Some(races.iter().map(|race| (*race).to_owned()).collect());
    }
    card
}

fn cards() -> Vec<CardData> {
    vec![
        card("RLK_803", 84003, "MINION", &[]),
        card("TTN_481", 98223, "MINION", &[]),
        card("GDB_128", 111_301, "MINION", &["DEMON"]),
        card("GDB_854", 110_940, "MINION", &["BEAST"]),
        card("GAME_005", 1746, "SPELL", &[]),
        card("TLC_COIN2", 9001, "SPELL", &[]),
        card("S_INIT", 9101, "SPELL", &[]),
        card("S_GEN", 9102, "SPELL", &[]),
        card("S_ALT", 9103, "SPELL", &[]),
        card("M_INIT", 9201, "MINION", &[]),
        card("M_GEN", 9202, "MINION", &[]),
        card("M_OPP", 9203, "MINION", &[]),
        card("D_INIT", 9301, "MINION", &["DEMON"]),
        card("D_GEN", 9302, "MINION", &["DEMON"]),
        card("A_GEN", 9303, "MINION", &["ALL"]),
        card("GEN_SRC", 9401, "MINION", &[]),
    ]
}

fn local() -> PowerEvent {
    PowerEvent::LocalPlayer {
        player_id: 1,
        name: Some("Alice#111".into()),
    }
}

fn start() -> (Tracker, PowerLogParser) {
    let mut t = scenario::ready(scenario::empty(cards()).with_rules(Box::new(rules())));
    let mut p = PowerLogParser::new();
    let head = scenario::header(&mut p);
    t.feed_power_events(&head, false, true);
    t.feed_power_events(&[local()], false, true);
    (t, p)
}

fn pool_ids(t: &Tracker, query: &str) -> Option<Vec<String>> {
    scenario::pool_cards(t, query).map(|cards| {
        let mut ids: Vec<String> = cards.into_iter().map(|c| c.card_id).collect();
        ids.sort();
        ids
    })
}

/// 依次喂入各段脚本，每段之后核对该段的期望。期望里空串是「确定没有候选」，
/// `?` 是「无法证明完整」（`None`），其余是候选卡号（与顺序无关）。
fn check(steps: &[(&str, &[(&str, &str)])]) {
    for chunk in [1, usize::MAX] {
        let (mut t, mut p) = start();
        for (n, (script, wants)) in steps.iter().enumerate() {
            scenario::power(&mut p, &mut t, script, chunk);
            for (query, want) in *wants {
                let got = pool_ids(&t, query);
                let want = (*want != "?").then(|| {
                    let mut ids: Vec<String> = want.split_whitespace().map(str::to_owned).collect();
                    ids.sort();
                    ids
                });
                assert_eq!(got, want, "step {n}, {query}, chunk {chunk}");
            }
        }
    }
}

/// 开局：双方起始牌建在牌库（我方 4 S_INIT、5 M_INIT、6 D_INIT；对手 20–22 隐藏），
/// GameEntity 的开局 TRIGGER 块发起手并把幸运币直接生成进后手方（`coin`）手牌；
/// 对手的币发牌时卡号与 CREATOR 都隐藏。`extra` 追加在同一开局块里。
fn opening(coin: i64, extra: &str) -> String {
    let mut s = String::new();
    for (id, owner) in [(4, 1), (5, 1), (6, 1), (20, 2), (21, 2), (22, 2)] {
        s += &format!("+{id}\n:z=DECK\n:p={owner}\n");
    }
    s += ">TRIGGER 1 0\n~4 S_INIT\n:t=S\n:z=HAND\n~5 M_INIT\n:t=M\n:z=HAND\n@20 z=HAND\n@21 z=HAND\n";
    s += if coin == 1 {
        "+70 GAME_005\n:p=1\n:t=S\n:z=HAND\n:CREATOR=1\n"
    } else {
        "+70\n:p=2\n:z=HAND\n"
    };
    s + extra + ".\n@1 STEP=BEGIN_MULLIGAN\n@1 STEP=MAIN_READY\n"
}

const SOURCES: &str = "+80 GEN_SRC\n:t=M\n:p=1\n:z=PLAY\n+81 GEN_SRC\n:t=M\n:p=2\n:z=PLAY\n";

/// `source` 的一个 POWER 块把 `made`（实体、卡号、类型）生成进 `owner` 的手牌；卡号为空即隐藏。
fn generate(source: i64, owner: i64, made: &[(i64, &str, &str)]) -> String {
    let mut s = format!(">POWER {source} 0\n");
    for (id, card_id, card_type) in made {
        s += &format!("+{id} {card_id}\n:p={owner}\n:z=HAND\n:CREATOR={source}\n");
        if !card_type.is_empty() {
            s += &format!(":t={card_type}\n");
        }
    }
    s + ".\n"
}

fn cast(id: i64) -> String {
    format!(">PLAY {id} 0\n@{id} z=PLAY\n@{id} z=GRAVEYARD\n.\n")
}

fn summon(id: i64) -> String {
    format!(">PLAY {id} 0\n@{id} z=PLAY\n.\n")
}

#[test]
fn uluu_keeps_its_origin_when_its_hand_trigger_refreshes_its_choices() {
    for (player, creator, query) in [(1, 80, "TTN_481"), (2, 81, "^TTN_481")] {
        let start = opening(1, "") + SOURCES + &generate(creator, player, &[(90, "GDB_854", "M")]);
        for (actor, definition, expected) in [
            (90, "!90 GDB_854\n:TAG_NOT_SET=0", "GDB_854"),
            (creator, "!90 GDB_854", "?"),
            (90, "TRANSFORMING_ENTITY - Id=90 CardID=GDB_854", "?"),
            (90, "!90 M_GEN\n:t=M", "?"),
        ] {
            let flow = format!(
                "{start}@1 STEP=MAIN_START_TRIGGERS\n>TRIGGER {actor} 0\n{definition}\n.\n{}",
                summon(90),
            );
            check(&[(&flow, &[(query, expected)])]);
        }
    }
}

/// 打出后在块内被反制（CANT_PLAY 别名），进坟场。
fn countered(id: i64) -> String {
    format!(">PLAY {id} 0\n@{id} z=PLAY\n@{id} CANT_PLAY=1\n@{id} z=GRAVEYARD\n.\n")
}

/// 对手打出隐藏手牌：PLAY 块内 SHOW_ENTITY 带 ZONE=PLAY 揭示身份，`tags` 是揭示时的附加标签。
fn opp_play(id: i64, card_id: &str, card_type: &str, tags: &str) -> String {
    let leave = if card_type == "S" {
        format!("@{id} z=GRAVEYARD\n")
    } else {
        String::new()
    };
    format!(">PLAY {id} 0\n~{id} {card_id}\n:p=2\n:t={card_type}\n:z=PLAY\n{tags}{leave}.\n")
}

const RECONNECT: &str = "CREATE_GAME\nGameEntity EntityID=1\n:CARDTYPE=GAME\n:STEP=MAIN_ACTION\n\
Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]\n:CARDTYPE=PLAYER\n\
Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]\n:CARDTYPE=PLAYER\n";

#[test]
fn second_player_coin_joins_the_spell_history() {
    // 后手夹具：开局发的幸运币打出后，与生成法术一起是罗曼斯的确定候选，起始法术不在其中；
    // 幸运币是已知法术，两个随从族直接跳过。
    let script = opening(1, "")
        + SOURCES
        + &generate(80, 1, &[(90, "S_GEN", "S")])
        + &cast(70)
        + &cast(90)
        + &cast(4);
    check(&[(
        &script,
        &[
            ("RLK_803", "GAME_005 S_GEN"),
            ("TTN_481", ""),
            ("GDB_128", ""),
            ("^RLK_803", ""),
        ],
    )]);
}

#[test]
fn coin_kept_in_hand_or_countered_is_not_history() {
    let kept = opening(1, "") + SOURCES + &generate(80, 1, &[(90, "S_GEN", "S")]) + &cast(90);
    check(&[
        (&kept, &[("RLK_803", "S_GEN")]),
        (&countered(70), &[("RLK_803", "S_GEN")]),
    ]);
}

#[test]
fn first_player_sees_the_coin_only_in_opponent_history() {
    // 先手对照：对手的币发牌时隐藏，打出时才揭示为幸运币（CREATOR 为 GameEntity）。
    let script = opening(2, "") + &opp_play(70, "TLC_COIN2", "S", ":CREATOR=1\n") + &cast(4);
    check(&[(
        &script,
        &[("RLK_803", ""), ("^RLK_803", "TLC_COIN2"), ("^TTN_481", "")],
    )]);
}

#[test]
fn other_game_created_cards_stay_unknown() {
    // 开局发进手牌的非币、开局建在 SETASIDE 后入手、对局中由 GameEntity 生成：都没有来源证据。
    for (extra, later, id) in [
        ("+71 S_ALT\n:p=1\n:t=S\n:z=HAND\n:CREATOR=1\n", "", 71),
        (
            "+71 S_ALT\n:p=1\n:t=S\n:z=SETASIDE\n:CREATOR=1\n",
            "@71 z=HAND\n",
            71,
        ),
        (
            "",
            ">TRIGGER 1 0\n+90 S_ALT\n:p=1\n:t=S\n:z=HAND\n:CREATOR=1\n.\n",
            90,
        ),
    ] {
        let script = opening(1, extra) + later + &cast(id);
        check(&[(&script, &[("RLK_803", "?"), ("TTN_481", "")])]);
    }
}

#[test]
fn copies_and_returned_entities_are_judged_per_entity() {
    // 同名生成复制与起始实体各按实体判定；起始随从回手再打、起始恶魔洗回再抽仍是起始；
    // 生成随从回手再打仍是生成，候选身份只列一次。
    let script = opening(1, "")
        + SOURCES
        + &generate(80, 1, &[(90, "S_INIT", "S"), (91, "M_INIT", "M")])
        + &cast(4)
        + &cast(90)
        + &summon(5)
        + "@5 z=HAND\n"
        + &summon(5)
        + &summon(91)
        + "@91 z=HAND\n"
        + &summon(91)
        + "~6 D_INIT\n:t=M\n:z=HAND\n@6 z=DECK\n@6 z=HAND\n"
        + &summon(6);
    check(&[(
        &script,
        &[
            ("RLK_803", "S_INIT"),
            ("TTN_481", "M_INIT"),
            ("GDB_128", ""),
        ],
    )]);
}

#[test]
fn stolen_or_returned_starting_cards_stay_unknown() {
    // `card-support-questions.md` Q13.1 待核实：我方偷来对手的起始手牌并打出。
    let stolen = opening(1, "") + "@20 CONTROLLER=1\n~20 M_OPP\n:t=M\n" + &summon(20);
    check(&[(&stolen, &[("TTN_481", "?"), ("^TTN_481", "")])]);
    // 对手偷走我方起始手牌并打出，控制权回到我方后回手再打：两侧都未知。
    let returned = opening(1, "")
        + "@5 CONTROLLER=2\n"
        + &summon(5)
        + "@5 CONTROLLER=1\n@5 z=HAND\n"
        + &summon(5);
    check(&[(&returned, &[("TTN_481", "?"), ("^TTN_481", "?")])]);
}

#[test]
fn control_round_trips_without_a_zone_move_stay_unknown() {
    // 场上的起始恶魔被借走又还回，回手后原主再打出；手里的起始法术被偷走又还回，偷的一方没打出。
    let borrowed = opening(1, "~6 D_INIT\n:t=M\n:z=HAND\n")
        + &summon(6)
        + "@6 CONTROLLER=2\n@6 CONTROLLER=1\n@6 z=HAND\n"
        + &summon(6);
    check(&[(
        &borrowed,
        &[("TTN_481", "?"), ("GDB_128", "?"), ("RLK_803", "")],
    )]);
    let returned = opening(1, "") + "@4 CONTROLLER=2\n@4 CONTROLLER=1\n" + &cast(4);
    check(&[(
        &returned,
        &[("RLK_803", "?"), ("TTN_481", ""), ("GDB_128", "")],
    )]);
}

#[test]
fn unsealed_minion_play_keeps_the_pool_unknown_until_block_end() {
    let open = opening(1, "")
        + SOURCES
        + &generate(80, 1, &[(90, "M_GEN", "M")])
        + ">PLAY 90 0\n@90 z=PLAY\n";
    check(&[
        (&open, &[("TTN_481", "?"), ("RLK_803", "?")]),
        (".\n", &[("TTN_481", "M_GEN"), ("RLK_803", "")]),
    ]);
}

#[test]
fn a_minion_play_missing_its_block_end_stays_unknown() {
    let base =
        opening(1, "") + SOURCES + &generate(80, 1, &[(90, "M_GEN", "M"), (91, "S_GEN", "S")]);
    // 外层漏块尾：之后的动作都是内层
    let unclosed = base.clone() + ">PLAY 90 0\n@90 z=PLAY\n" + &cast(91);
    check(&[(&unclosed, &[("TTN_481", "?"), ("RLK_803", "?")])]);
    // 外层帧被 64 层挤掉：解析器趁帧还在时发出挂起的入场，句柄按未知封口。这次打出记在历史里、
    // 结果未知，随从族查不出；之后顶层施放的法术历史仍完整
    let evicted = base
        + ">PLAY 90 0\n@90 z=PLAY\n"
        + &">POWER 80 0\n".repeat(64)
        + &".\n".repeat(64)
        + &cast(91);
    check(&[(&evicted, &[("TTN_481", "?"), ("RLK_803", "S_GEN")])]);
}

#[test]
fn transformed_cards_stay_unknown() {
    let spell = opening(1, "") + "!4 S_GEN\n:t=S\n" + &cast(4);
    check(&[(&spell, &[("RLK_803", "?"), ("TTN_481", "")])]);
    let minion = opening(1, "")
        + SOURCES
        + &generate(80, 1, &[(90, "M_GEN", "M")])
        + "!90 D_GEN\n:t=M\n"
        + &summon(90);
    check(&[(
        &minion,
        &[("TTN_481", "?"), ("GDB_128", "?"), ("RLK_803", "")],
    )]);
}

#[test]
fn countered_plays_are_not_successful_history() {
    // 反制标签晚于打出的 Zone、早于块尾（逐行喂入时 Zone 先到）；嵌套 TRIGGER 内的反制同样以块尾封口为准。
    let script = opening(1, "")
        + SOURCES
        + &generate(80, 1, &[(90, "S_GEN", "S"), (91, "S_ALT", "S")])
        + &countered(90)
        + ">PLAY 91 0\n@91 z=PLAY\n>TRIGGER 81 0\n@91 231=1\n.\n@91 z=GRAVEYARD\n.\n"
        + &cast(70);
    check(&[(&script, &[("RLK_803", "GAME_005")])]);
}

#[test]
fn unsealed_play_keeps_the_pool_unknown_until_block_end() {
    let open = opening(1, "")
        + SOURCES
        + &generate(80, 1, &[(90, "S_GEN", "S")])
        + ">PLAY 90 0\n@90 z=PLAY\n@90 z=GRAVEYARD\n";
    check(&[
        (&open, &[("RLK_803", "?"), ("TTN_481", "")]),
        (".\n", &[("RLK_803", "S_GEN")]),
    ]);
}

#[test]
fn rewind_restores_origin_history_with_the_action() {
    // 回溯撤销最后一个动作；GAME_RESET 内重放的 PLAY 不追加记录，之后的新分支照常记录。
    let script = opening(1, "")
        + SOURCES
        + &generate(80, 1, &[(90, "S_GEN", "S"), (91, "S_ALT", "S")])
        + &cast(90)
        + &cast(91);
    let reset = ">GAME_RESET 91 0\n>PLAY 91 0\n@91 z=PLAY\n.\n.\n";
    check(&[
        (&script, &[("RLK_803", "S_ALT S_GEN")]),
        (reset, &[("RLK_803", "S_GEN")]),
        (&cast(70), &[("RLK_803", "GAME_005 S_GEN")]),
    ]);
}

#[test]
fn reconnect_marks_the_history_incomplete() {
    let script = opening(1, "") + &cast(70);
    check(&[
        (&script, &[("RLK_803", "GAME_005"), ("^RLK_803", "")]),
        (RECONNECT, &[("RLK_803", "?"), ("^RLK_803", "?")]),
    ]);
}

#[test]
fn cold_snapshot_start_is_never_complete() {
    // 中途开始读日志：没有 CREATE_GAME，解析器以合成局接管快照。
    let head = RECONNECT.trim_start_matches("CREATE_GAME\n");
    let script = SOURCES.to_owned() + &generate(80, 1, &[(90, "S_GEN", "S")]) + &cast(90);
    for chunk in [1, usize::MAX] {
        let mut t = scenario::ready(scenario::empty(cards()).with_rules(Box::new(rules())));
        let mut p = PowerLogParser::new();
        scenario::power(&mut p, &mut t, head, chunk);
        t.feed_power_events(&[local()], false, true);
        scenario::power(&mut p, &mut t, &script, chunk);
        assert_eq!(t.game_vm().match_started_at, Some(36_000_000));
        assert!(
            scenario::pool_cards(&t, "RLK_803").is_none(),
            "chunk {chunk}"
        );
    }
}

#[test]
fn entity_ledger_overflow_marks_the_history_incomplete() {
    // 开局后台账有 7 个实体，加上生成者与法术约 9 个；补到 3000 以内仍完整，越过上限即不完整。
    let filler = |from: i64, count: i64| {
        (from..from + count)
            .map(|id| format!("+{id}\n:z=DECK\n:p=1\n"))
            .collect::<String>()
    };
    let below = opening(1, "")
        + "+80 GEN_SRC\n:t=M\n:p=1\n:z=PLAY\n"
        + &generate(80, 1, &[(90, "S_GEN", "S")])
        + &cast(90)
        + &filler(100, 2900)
        + "@1 TURN=4\n";
    let beyond = filler(3100, 200) + "@1 TURN=5\n";
    check(&[
        (&below, &[("RLK_803", "S_GEN")]),
        (&beyond, &[("RLK_803", "?")]),
    ]);
}

#[test]
fn play_history_overflow_marks_the_history_incomplete() {
    let bounce = |count: usize| {
        (0..count)
            .map(|_| summon(90) + "@90 z=HAND\n")
            .collect::<String>()
    };
    let full = opening(1, "") + SOURCES + &generate(80, 1, &[(90, "M_GEN", "M")]) + &bounce(400);
    check(&[
        (&full, &[("TTN_481", "M_GEN")]),
        (&bounce(1), &[("TTN_481", "?")]),
    ]);
}

#[test]
fn opponent_history_uses_the_opponent_actor() {
    // 对手生成的隐藏手牌在打出时揭示为恶魔；对手的起始随从被排除；我方历史不受影响。
    let script = opening(1, "")
        + SOURCES
        + &generate(81, 2, &[(90, "", "")])
        + &opp_play(90, "D_GEN", "M", ":CREATOR=81\n")
        + &opp_play(20, "M_OPP", "M", "")
        + &summon(5);
    check(&[(
        &script,
        &[
            ("^TTN_481", "D_GEN"),
            ("^GDB_128", "D_GEN"),
            ("^RLK_803", ""),
            ("TTN_481", ""),
        ],
    )]);
}

#[test]
fn nameless_accepted_plays_keep_a_gap_unless_excluded() {
    // 对手把隐藏手牌当奥秘打出、身份始终未揭示：起始牌照常排除；生成牌缺身份则可能属于的族未知，
    // 已知是法术的缺身份记录不阻塞随从查询。
    let initial = opening(1, "") + ">PLAY 21 0\n@21 z=SECRET\n.\n";
    check(&[(&initial, &[("^RLK_803", ""), ("^TTN_481", "")])]);
    for (tags, minions) in [("", "?"), ("@90 CARDTYPE=SPELL\n", "")] {
        let script = opening(1, "")
            + SOURCES
            + &generate(81, 2, &[(90, "", "")])
            + ">PLAY 90 0\n"
            + tags
            + "@90 z=SECRET\n.\n";
        check(&[(&script, &[("^RLK_803", "?"), ("^TTN_481", minions)])]);
    }
}

#[test]
fn each_family_applies_its_own_type_race_and_self_rule() {
    // 莱登按卡号排除自身；阿克蒙德允许自身并包含 ALL；罗曼斯只取法术。
    let script = opening(1, "")
        + SOURCES
        + &generate(
            80,
            1,
            &[
                (90, "TTN_481", "M"),
                (91, "GDB_128", "M"),
                (92, "A_GEN", "M"),
                (93, "M_GEN", "M"),
                (94, "S_GEN", "S"),
            ],
        )
        + &summon(90)
        + &summon(91)
        + &summon(92)
        + &summon(93)
        + &cast(94);
    check(&[(
        &script,
        &[
            ("TTN_481", "A_GEN GDB_128 M_GEN"),
            ("GDB_128", "A_GEN GDB_128"),
            ("RLK_803", "S_GEN"),
        ],
    )]);
}

#[test]
fn archimonde_played_row_keeps_the_demons_played_before_each_battlecry() {
    for chunk in [1, usize::MAX] {
        let (mut t, mut p) = start();
        let setup = opening(1, "")
            + SOURCES
            + &generate(
                81,
                2,
                &[
                    (90, "D_GEN", "M"),
                    (91, "A_GEN", "M"),
                    (92, "GDB_128", "M"),
                    (93, "GDB_128", "M"),
                ],
            )
            + &summon(90);
        scenario::power(&mut p, &mut t, &setup, chunk);
        let query = scenario::ctx(MatchSide::Opp, None);
        let played = |t: &Tracker| {
            let row = t.opponent_row_details("GDB_128", Some(&query));
            let mut pool: Vec<_> = row
                .dynamic
                .expect("known history before the battlecry")
                .cards
                .into_iter()
                .map(|card| card.card_id)
                .collect();
            pool.sort();
            let summons: Vec<_> = row
                .played_summons
                .into_iter()
                .map(|card| card.card_id)
                .collect();
            (pool, summons)
        };
        scenario::power(
            &mut p,
            &mut t,
            ">PLAY 92 0\n@92 z=PLAY\n>POWER 92 0\n+94 D_GEN\n:t=M\n:p=2\n:z=PLAY\n:CREATOR=92\n.\n.\n",
            chunk,
        );
        let first_battlecry = (vec!["D_GEN".to_owned()], vec!["D_GEN".to_owned()]);
        assert_eq!(played(&t), first_battlecry);

        scenario::power(&mut p, &mut t, &summon(91), chunk);
        assert_eq!(played(&t), first_battlecry);
        let hand =
            t.card_related_context("GDB_128", Some(&scenario::ctx(MatchSide::Opp, Some(93))));
        let mut hand_pool: Vec<_> = hand
            .dynamic
            .expect("current hand copy has its own preview")
            .cards
            .into_iter()
            .map(|card| card.card_id)
            .collect();
        hand_pool.sort();
        assert_eq!(hand_pool, ["A_GEN", "D_GEN", "GDB_128"]);

        scenario::power(&mut p, &mut t, &summon(93), chunk);
        let (pool, summons) = played(&t);
        assert_eq!(pool, ["A_GEN", "D_GEN", "GDB_128"]);
        assert!(summons.is_empty());
    }
}

#[test]
fn a_countered_replay_keeps_the_earlier_success() {
    // 设计 7-9：同一实体先成功打出、回手后再次打出被反制，第一次仍是成功历史。
    let script = opening(1, "")
        + SOURCES
        + &generate(80, 1, &[(90, "M_GEN", "M"), (91, "S_GEN", "S")])
        + &summon(90)
        + "@90 z=HAND\n"
        + &countered(90)
        + &cast(91)
        + "@91 z=HAND\n"
        + &countered(91);
    check(&[(&script, &[("TTN_481", "M_GEN"), ("RLK_803", "S_GEN")])]);
}

#[test]
fn a_late_creator_does_not_rewrite_an_unknown_play() {
    // 设计 7-9：生成时没有 CREATOR 的牌打出记为来源未知；之后补上 CREATOR 只影响以后的打出，
    // 旧记录仍未知。
    let made = opening(1, "") + SOURCES + ">POWER 80 0\n+90 M_GEN\n:p=1\n:t=M\n:z=HAND\n.\n";
    check(&[
        (&(made.clone() + &summon(90)), &[("TTN_481", "?")]),
        ("@90 CREATOR=80\n@90 z=HAND\n", &[("TTN_481", "?")]),
        (&summon(90), &[("TTN_481", "?"), ("RLK_803", "")]),
    ]);
    // 对照：CREATOR 先于第一次打出到达，这次打出就是生成牌。
    check(&[(
        &(made + "@90 CREATOR=80\n" + &summon(90)),
        &[("TTN_481", "M_GEN")],
    )]);
}

#[test]
fn rewind_restores_origin_facts_and_skips_reverse_moves() {
    // 被撤销动作内手牌 90 变形并洗回牌库；回溯后来源事实随动作一起还原，
    // GAME_RESET 内的反向区移动不留记录，再打出 90 仍是生成牌。
    let script = opening(1, "")
        + SOURCES
        + &generate(80, 1, &[(90, "M_GEN", "M"), (91, "S_GEN", "S")])
        + ">PLAY 91 0\n@91 z=PLAY\n>POWER 91 0\n!90 D_GEN\n:t=M\n@90 z=DECK\n.\n@91 z=GRAVEYARD\n.\n";
    let reset = ">GAME_RESET 91 0\n@90 z=HAND\n@91 z=HAND\n.\n";
    check(&[
        (&script, &[("RLK_803", "S_GEN"), ("TTN_481", "")]),
        (reset, &[("RLK_803", ""), ("TTN_481", "")]),
        (&summon(90), &[("TTN_481", "M_GEN"), ("GDB_128", "")]),
    ]);
    // 对照：不回溯时变形过的 90 再抽回打出，来源未知。
    let kept = script + "~90 D_GEN\n:t=M\n:z=HAND\n" + &summon(90);
    check(&[(&kept, &[("TTN_481", "?"), ("GDB_128", "?")])]);
}

#[test]
fn effect_moves_out_of_hand_are_not_plays() {
    // 设计 7-10：效果把手牌拉上场、把手牌挂成奥秘，都不是成功打出。
    let script = opening(1, "")
        + SOURCES
        + &generate(80, 1, &[(90, "M_GEN", "M"), (91, "S_GEN", "S")])
        + ">POWER 80 0\n@90 z=PLAY\n@91 z=SECRET\n.\n";
    check(&[(&script, &[("TTN_481", ""), ("RLK_803", "")])]);
}

#[test]
fn initial_controller_and_landing_side() {
    // 设计 7-3：起始牌的控制者只认定义收尾时的值；定义时为 0、之后才变正值的牌来源未知。
    for (tags, want) in [(":p=0\n:p=1\n", ""), (":p=0\n@23 CONTROLLER=1\n", "?")] {
        let deck = format!("+23\n:z=DECK\n{tags}>TRIGGER");
        let script = opening(1, "").replacen(">TRIGGER", &deck, 1)
            + "~23 M_INIT\n:t=M\n:z=HAND\n"
            + &summon(23);
        check(&[(&script, &[("TTN_481", want)])]);
    }
    // 打到对方场上的随从仍记在打出方名下。
    let across = opening(1, "")
        + SOURCES
        + &generate(80, 1, &[(90, "M_GEN", "M")])
        + ">PLAY 90 0\n@90 CONTROLLER=2\n@90 z=PLAY\n.\n"
        + ">PLAY 5 0\n@5 CONTROLLER=2\n@5 z=PLAY\n.\n";
    check(&[(&across, &[("TTN_481", "M_GEN"), ("^TTN_481", "")])]);
}

#[test]
fn opponent_copies_are_judged_apart_from_the_starting_card() {
    // 设计 7-1 对手侧：对手起始牌 20 与对手生成的同名复制 90 各按实体判定。
    let starting = opening(1, "") + SOURCES + &opp_play(20, "M_OPP", "M", "");
    let copy = generate(81, 2, &[(90, "", "")]) + &opp_play(90, "M_OPP", "M", ":CREATOR=81\n");
    check(&[
        (&starting, &[("^TTN_481", "")]),
        (&copy, &[("^TTN_481", "M_OPP"), ("TTN_481", "")]),
    ]);
}

#[test]
fn setaside_round_trips_keep_the_birth() {
    // 设计 7-5：起始手牌、生成手牌、起始牌库牌经 SETASIDE 往返后仍按原出身判定。
    let script = opening(1, "")
        + SOURCES
        + &generate(80, 1, &[(90, "M_GEN", "M")])
        + "@5 z=SETASIDE\n@5 z=HAND\n"
        + &summon(5)
        + "@90 z=SETASIDE\n@90 z=HAND\n"
        + &summon(90)
        + "@6 z=SETASIDE\n@6 z=DECK\n~6 D_INIT\n:t=M\n:z=HAND\n"
        + &summon(6);
    check(&[(&script, &[("TTN_481", "M_GEN"), ("GDB_128", "")])]);
}

#[test]
fn switching_the_selected_deck_leaves_history_alone() {
    // 设计 7-12：来源历史只看本局日志；局中选中、清除一副列有生成牌的卡组都不改变候选。
    let deck = DeckDefinition {
        format: 2,
        heroes: vec![637],
        cards: vec![(9102, 1), (9202, 1)],
        sideboards: Vec::new(),
    };
    let code = encode_deckstring(&deck).expect("编码卡组码");
    let script = opening(1, "")
        + SOURCES
        + &generate(80, 1, &[(90, "S_GEN", "S"), (91, "M_GEN", "M")])
        + &cast(90)
        + &summon(91);
    let want = |id: &str| Some(vec![id.to_owned()]);
    for chunk in [1, usize::MAX] {
        let (mut t, mut p) = start();
        scenario::power(&mut p, &mut t, &script, chunk);
        let pools = |t: &Tracker| [pool_ids(t, "RLK_803"), pool_ids(t, "TTN_481")];
        assert_eq!(pools(&t), [want("S_GEN"), want("M_GEN")], "chunk {chunk}");
        t.set_active_deck(&code).expect("导入卡组码");
        assert_eq!(pools(&t), [want("S_GEN"), want("M_GEN")], "chunk {chunk}");
        t.clear_manual_deck();
        assert_eq!(pools(&t), [want("S_GEN"), want("M_GEN")], "chunk {chunk}");
    }
}

#[test]
fn enchantments_do_not_fill_the_entity_ledger() {
    // 实体台账只收可能留在手牌里的实体：附魔与英雄技能再多也不让历史变得不完整。
    let made = |from: i64, count: i64, card_type: &str| {
        (from..from + count)
            .map(|id| format!("+{id}\n:t={card_type}\n:p=1\n:z=PLAY\n"))
            .collect::<String>()
    };
    let script = opening(1, "")
        + SOURCES
        + &generate(80, 1, &[(90, "S_GEN", "S")])
        + &cast(90)
        + &made(100, 3100, "ENCHANTMENT")
        + &made(3200, 20, "P")
        + "@1 TURN=4\n";
    check(&[(&script, &[("RLK_803", "S_GEN")])]);
}

#[test]
fn a_play_missing_its_block_end_stays_unknown() {
    // 外层 PLAY 缺 BLOCK_END，后续动作嵌在其中；再叠 64 层未关闭块，
    // 解析器丢掉最老的帧并放弃它的结论。这次打出始终未知，不会被当成成功或被静默丢掉。
    let open = opening(1, "")
        + SOURCES
        + &generate(80, 1, &[(90, "S_GEN", "S"), (91, "S_ALT", "S")])
        + ">PLAY 90 0\n@90 z=PLAY\n@90 z=GRAVEYARD\n"
        + &cast(91);
    let flood = ">POWER 80 0\n".repeat(64) + &".\n".repeat(64);
    check(&[
        (&open, &[("RLK_803", "?"), ("TTN_481", "")]),
        (&flood, &[("RLK_803", "?")]),
        (&cast(70), &[("RLK_803", "?"), ("TTN_481", "")]),
    ]);
}
