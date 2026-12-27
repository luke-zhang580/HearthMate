use super::{entity_is_hero, js_parse_int, PowerLogParser, PARSE_ERROR_ALERT_THRESHOLD};
use crate::events::PowerEvent;
use indexmap::IndexMap;

/// power 生产模块的复杂度豁免计数；独立测试文件与 tests 子树不在读取范围。
/// 直属生产文件清单必须与目录一致，防止新增模块后漏计；测试常量不截断生产文本。
#[test]
fn cognitive_complexity_expect_sites_do_not_grow_silently() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/log/power");
    let children = [
        "blocks.rs",
        "blocks_effects.rs",
        "blocks_subspell.rs",
        "blocks_zone.rs",
        "choices.rs",
        "cthun_abilities.rs",
        "entities.rs",
        "game_over.rs",
        "hand_discovery.rs",
        "highfather.rs",
        "kazakus_trials.rs",
        "lavagorger.rs",
        "lightbugs.rs",
        "players.rs",
        "repackage.rs",
        "replicating_spore.rs",
        "rewind.rs",
        "specimen_jar.rs",
        "tags.rs",
        "trust_fall.rs",
    ];
    let mut actual: Vec<_> = std::fs::read_dir(&dir)
        .expect("power 生产模块目录应存在")
        .map(|entry| entry.expect("生产模块目录项").path())
        .filter(|path| path.is_file() && path.extension().is_some_and(|ext| ext == "rs"))
        .map(|path| {
            path.file_name()
                .expect("文件名")
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    actual.sort();
    assert_eq!(
        actual, children,
        "power 直属生产模块变化时须更新复杂度守卫读取清单"
    );
    // 生产模块按文件平铺，测试模块在同级 power_tests.rs。
    // 拒绝内联模块和测试函数，避免未来把内联 cfg(test) 内容混入生产计数。
    let inline_tests = regex::Regex::new(
        r"(?m)^\s*(?:pub(?:\([^)]*\))?\s+)?mod\s+[A-Za-z_]\w*\s*\{|^\s*#\[(?:\w+::)*test\]",
    )
    .expect("固定布局表达式");
    let paths =
        std::iter::once(dir.with_extension("rs")).chain(children.iter().map(|name| dir.join(name)));
    let count: usize = paths
        .map(|path| {
            let src = std::fs::read_to_string(&path)
                .unwrap_or_else(|error| panic!("读 {} 失败：{error}", path.display()));
            assert!(
                !inline_tests.is_match(&src),
                "{} 含内联模块或测试函数，须先明确生产/测试文件边界",
                path.display()
            );
            src.matches("::cognitive_complexity").count()
        })
        .sum();
    assert!(count == 0,
        "power 生产模块里 clippy::cognitive_complexity 豁免从0涨到了{count}；必须与Cargo.toml及全仓守卫共同审定，不能静默放宽");
}

fn feed(parser: &mut PowerLogParser, lines: &[&str]) -> Vec<PowerEvent> {
    let mut out = Vec::new();
    for l in lines {
        parser.handle_line_into(l, &mut out);
    }
    out
}

/// `power_payload` 与参考结构正则在本测试列出的空白形态上结果相同（前缀后空白的有无 / 多少、`-` 后空白的种类）。
#[test]
fn power_payload_matches_the_regex_oracle() {
    let heads = [
        "GameState.DebugPrintPower()",
        "GameState.DebugPrintPower(",
        "GameState.DebugPrintPowerX()",
    ];
    let gaps = ["", " ", "   ", "\t", "\u{3000}", " \u{a0}"];
    let dashes = ["-", "", "--", "–"];
    let after = [
        "",
        " ",
        "  ",
        "\t",
        "\u{3000}",
        " CREATE_GAME",
        "     tag=ZONE value=PLAY",
        "CREATE_GAME",
        " \u{85}x",
        "中文",
    ];
    for h in heads {
        for g in gaps {
            for d in dashes {
                for a in after {
                    let rest = format!("{h}{g}{d}{a}");
                    let oracle = super::RE_POWER
                        .captures(&rest)
                        .map(|c| c.get(1).map_or("", |m| m.as_str()));
                    assert_eq!(super::power_payload(&rest), oracle, "{rest:?}");
                }
            }
        }
    }
}

/// PowerTaskList 快速路径不改语义：这些行仍要给待定的 `CREATE_GAME` 收口（「换了通道」），
/// 快速返回时漏掉这一步，gameStart 就会推迟到后面的行甚至丢失。
#[test]
fn power_task_list_line_still_settles_a_pending_create_game() {
    let mut p = PowerLogParser::new();
    let head = feed(
        &mut p,
        &["D 10:00:00.0000000 GameState.DebugPrintPower() - CREATE_GAME"],
    );
    assert!(head.is_empty(), "CREATE_GAME 先缓存、等头部定夺");
    let settled = feed(
        &mut p,
        &["D 10:00:00.0000000 PowerTaskList.DebugPrintPower() - CREATE_GAME"],
    );
    assert!(
        matches!(settled.first(), Some(PowerEvent::GameStart { .. })),
        "换到 PowerTaskList 通道即定夺：{settled:?}"
    );
    // PowerTaskList 行本身不产生任何事件
    let echo = feed(
        &mut p,
        &["D 10:00:00.0000000 PowerTaskList.DebugPrintPower() -     GameEntity EntityID=1"],
    );
    assert!(echo.is_empty());
}

#[test]
fn js_parse_int_matches_semantics() {
    assert_eq!(js_parse_int("12abc"), Some(12));
    assert_eq!(js_parse_int("  -7 "), Some(-7));
    assert_eq!(js_parse_int("abc"), None);
    assert_eq!(js_parse_int(""), None);
}

#[test]
fn hero_heuristics_match_ts() {
    let tags = IndexMap::new();
    assert!(entity_is_hero("HERO_01", &tags));
    assert!(entity_is_hero("TB_BaconShop_HERO_12", &tags));
    assert!(!entity_is_hero("TB_BaconShop_HERO_12_Buddy", &tags));
    assert!(!entity_is_hero("", &tags));
    let mut with_type = IndexMap::new();
    with_type.insert("CARDTYPE".to_owned(), "MINION".to_owned());
    assert!(!entity_is_hero("HERO_01", &with_type));
}

#[test]
fn minimal_game_emits_start_and_counts() {
    let mut p = PowerLogParser::new();
    let events = feed(
        &mut p,
        &[
            "D 10:00:00.0000000 GameState.DebugPrintPower() - CREATE_GAME",
            "D 10:00:00.0000000 GameState.DebugPrintPower() -     GameEntity EntityID=1",
            "D 10:00:00.0000000 GameState.DebugPrintPower() -         tag=CARDTYPE value=GAME",
            "D 10:00:00.0000000 GameState.DebugPrintPower() -     Player EntityID=2 PlayerID=1",
            "D 10:00:00.0000000 GameState.DebugPrintPower() -         tag=CONTROLLER value=1",
            "D 10:00:00.0000000 GameState.DebugPrintPower() -         tag=PLAYER_ID value=1",
        ],
    );
    assert!(matches!(events.first(), Some(PowerEvent::GameStart { .. })));
    assert_eq!(p.players.len(), 1);
}

/// 真实战棋日志的开局形态（HearthSim 139963 的缩写）：本地 PlayerID 5、酒馆座位 PlayerID 13；
/// 对手的排行榜英雄在座位 SETASIDE 里带 `PLAYER_ID`。
fn bg_real_shape_head() -> Vec<String> {
    [
        "CREATE_GAME",
        "    GameEntity EntityID=13",
        "        tag=CARDTYPE value=GAME",
        "    Player EntityID=14 PlayerID=5 GameAccountId=[hi=1 lo=2]",
        "        tag=CONTROLLER value=5",
        "        tag=CARDTYPE value=PLAYER",
        "        tag=PLAYER_ID value=5",
        "        tag=NEXT_OPPONENT_PLAYER_ID value=4",
        "    Player EntityID=15 PlayerID=13 GameAccountId=[hi=0 lo=0]",
        "        tag=CONTROLLER value=13",
        "        tag=CARDTYPE value=PLAYER",
        "        tag=PLAYER_ID value=13",
        "        tag=BACON_DUMMY_PLAYER value=1",
    ]
    .iter()
    .map(|l| format!("D 13:17:54.2795495 GameState.DebugPrintPower() - {l}"))
    .chain(
        [
            "BuildNumber=139963",
            "GameType=GT_BATTLEGROUNDS",
            "PlayerID=5, PlayerName=MuNGGG#2882",
            "PlayerID=13, PlayerName=The Innkeeper",
        ]
        .iter()
        .map(|l| format!("D 13:17:54.2795495 GameState.DebugPrintGame() - {l}")),
    )
    .chain(
        [
            "FULL_ENTITY - Creating ID=201 CardID=BG22_HERO_201",
            "    tag=CONTROLLER value=13",
            "    tag=CARDTYPE value=HERO",
            "    tag=PLAYER_ID value=4",
            "    tag=HEALTH value=40",
            "    tag=ZONE value=SETASIDE",
            "FULL_ENTITY - Creating ID=93 CardID=TB_BaconShop_HERO_49",
            "    tag=CONTROLLER value=5",
            "    tag=CARDTYPE value=HERO",
            "    tag=ZONE value=HAND",
        ]
        .iter()
        .map(|l| format!("D 13:17:54.2795495 GameState.DebugPrintPower() - {l}")),
    )
    .collect()
}

fn power_lines(body: &[&str]) -> Vec<String> {
    body.iter()
        .map(|l| format!("D 13:19:31.3811120 GameState.DebugPrintPower() - {l}"))
        .collect()
}

/// 英雄实体上的 `PLAYER_ID` 不改写玩家槽（以前本地槽被指到英雄、对手各生一个假槽），
/// 而是作为 entityTag 交给战棋包；酒馆座位改名后的名字解析到座位，`CURRENT_PLAYER`
/// 不再丢弃；战斗回合里第一次出现的新名字认作交手对手（下个对手 4 号）的 BattleTag；
/// 攻击块 `Target=0` 在战棋局也发攻击事件。
#[test]
fn bg_real_shape_identity_seat_alias_and_attack() {
    let mut p = PowerLogParser::new();
    let head = bg_real_shape_head();
    let head: Vec<&str> = head.iter().map(String::as_str).collect();
    let events = feed(&mut p, &head);
    assert_eq!(p.players.len(), 2, "只有本地与酒馆座位两个玩家槽");
    assert!(events.iter().any(|e| matches!(
        e,
        PowerEvent::EntityTag { entity_id: 201, tag, value: 4, .. } if tag == "PLAYER_ID"
    )));
    let body = power_lines(&[
        "TAG_CHANGE Entity=93 tag=ZONE value=PLAY",
        "TAG_CHANGE Entity=[entityName=Pyrospike id=93 zone=PLAY zonePos=0 cardId=TB_BaconShop_HERO_49 player=5] tag=PLAYER_ID value=5",
        "TAG_CHANGE Entity=GameEntity tag=TURN value=1",
        "TAG_CHANGE Entity=MuNGGG#2882 tag=CURRENT_PLAYER value=0",
        "TAG_CHANGE Entity=Ragnaros, Tikilord tag=CURRENT_PLAYER value=1",
        "TAG_CHANGE Entity=GameEntity tag=TURN value=2",
        "BLOCK_START BlockType=TRIGGER Entity=LadyGagaFTW EffectCardId=x EffectIndex=-1 Target=0 SubOption=-1",
        "BLOCK_END",
        "BLOCK_START BlockType=ATTACK Entity=[entityName=Pyrospike id=93 zone=PLAY zonePos=0 cardId=TB_BaconShop_HERO_49 player=5] EffectCardId=x EffectIndex=0 Target=0 SubOption=-1",
        "BLOCK_END",
    ]);
    let body: Vec<&str> = body.iter().map(String::as_str).collect();
    let events = feed(&mut p, &body);
    assert_eq!(p.players.len(), 2, "英雄的 PLAYER_ID 不新建玩家槽");
    assert!(
        events.iter().any(|e| matches!(
            e,
            PowerEvent::Turn {
                turn: 1,
                current_player_id: 13
            }
        )),
        "改名后的座位 CURRENT_PLAYER 能解析：{events:?}"
    );
    let names: Vec<(i64, &str)> = events
        .iter()
        .filter_map(|e| match e {
            PowerEvent::PlayerName { player_id, name } => Some((*player_id, name.as_str())),
            _ => None,
        })
        .collect();
    assert_eq!(
        names,
        vec![(4, "LadyGagaFTW")],
        "商店阶段的 Bob 皮肤名不算，战斗回合的新名字归下个对手"
    );
    assert!(events.iter().any(|e| matches!(
        e,
        PowerEvent::Attack {
            attacker_controller: 5,
            target_controller: 0,
            ..
        }
    )));
}

/// 没认出本地玩家（`local_pid == 0`）时不能拿「第一个玩家的结果取反」当我方结果——
/// 那等于随机猜边，本地输了会显示「胜」。
#[test]
fn game_over_without_local_player_is_unknown() {
    let mut p = PowerLogParser::new();
    let events = feed(
        &mut p,
        &[
            "D 10:00:00.0000000 GameState.DebugPrintPower() - CREATE_GAME",
            "D 10:00:00.0000000 GameState.DebugPrintPower() -     GameEntity EntityID=1",
            "D 10:00:00.0000000 GameState.DebugPrintPower() -         tag=CARDTYPE value=GAME",
            "D 10:00:00.0000000 GameState.DebugPrintPower() -     Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]",
            "D 10:00:00.0000000 GameState.DebugPrintPower() -         tag=CARDTYPE value=PLAYER",
            "D 10:00:00.0000000 GameState.DebugPrintPower() -     Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]",
            "D 10:00:00.0000000 GameState.DebugPrintPower() -         tag=CARDTYPE value=PLAYER",
            "D 10:00:00.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY",
            "D 10:00:00.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=TURN value=2",
            "D 10:00:00.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=2 tag=PLAYSTATE value=WON",
            "D 10:00:00.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=3 tag=PLAYSTATE value=LOST",
            "D 10:00:00.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STATE value=COMPLETE",
        ],
    );
    let over = events
        .iter()
        .find_map(|e| match e {
            PowerEvent::GameOver {
                result,
                local_resolved,
                ..
            } => Some((result.clone(), *local_resolved)),
            _ => None,
        })
        .expect("应发 GameOver");
    assert_eq!(over, ("UNKNOWN".to_string(), false));
}

/// 追赶守卫收口（`set_catchup_guard(false)`）不得冲掉回放中读到的「正在观战」。
#[test]
fn catchup_guard_release_keeps_replayed_spectating() {
    let mut p = PowerLogParser::new();
    p.set_catchup_guard(true);
    feed(
        &mut p,
        &["D 09:59:59.0000000 ==== Begin Spectating 1st player ===="],
    );
    p.set_catchup_guard(false);
    let events = feed(
        &mut p,
        &[
            "D 10:00:00.0000000 GameState.DebugPrintPower() - CREATE_GAME",
            "D 10:00:00.0000000 GameState.DebugPrintPower() -     GameEntity EntityID=1",
            "D 10:00:00.0000000 GameState.DebugPrintPower() -         tag=CARDTYPE value=GAME",
            "D 10:00:00.0000000 GameState.DebugPrintPower() -     Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]",
            "D 10:00:00.0000000 GameState.DebugPrintPower() -         tag=CARDTYPE value=PLAYER",
            "D 10:00:00.0000000 GameState.DebugPrintPower() -     Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]",
            "D 10:00:00.0000000 GameState.DebugPrintPower() -         tag=CARDTYPE value=PLAYER",
            "D 10:00:00.0000000 GameState.DebugPrintGame() - GameType=GT_RANKED",
            "D 10:00:00.0000000 GameState.DebugPrintGame() - PlayerID=1, PlayerName=Me#123",
            "D 10:00:00.0000000 GameState.DebugPrintGame() - PlayerID=2, PlayerName=UNKNOWN HUMAN PLAYER",
            "D 10:00:00.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY",
            "D 10:00:00.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=TURN value=2",
            "D 10:00:00.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=Me#123 tag=PLAYSTATE value=WON",
            "D 10:00:00.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STATE value=COMPLETE",
        ],
    );
    let over = events
        .iter()
        .find_map(|e| match e {
            PowerEvent::GameOver {
                local_resolved,
                spectated,
                ..
            } => Some((*local_resolved, *spectated)),
            _ => None,
        })
        .expect("应发 GameOver");
    assert_eq!(over, (false, Some(true)), "观战局不得记战绩");
}

/// 一局「本地玩家由玩家名解析」的对局（战绩门槛只剩观战标志）。
fn named_local_game(t: &str) -> Vec<String> {
    [
        "GameState.DebugPrintPower() - CREATE_GAME",
        "GameState.DebugPrintPower() -     GameEntity EntityID=1",
        "GameState.DebugPrintPower() -         tag=CARDTYPE value=GAME",
        "GameState.DebugPrintPower() -     Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]",
        "GameState.DebugPrintPower() -         tag=CARDTYPE value=PLAYER",
        "GameState.DebugPrintPower() -     Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]",
        "GameState.DebugPrintPower() -         tag=CARDTYPE value=PLAYER",
        "GameState.DebugPrintGame() - GameType=GT_VS_FRIEND",
        "GameState.DebugPrintGame() - PlayerID=1, PlayerName=Friend#123",
        "GameState.DebugPrintGame() - PlayerID=2, PlayerName=UNKNOWN HUMAN PLAYER",
        "GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY",
        "GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=TURN value=2",
        "GameState.DebugPrintPower() - TAG_CHANGE Entity=Friend#123 tag=PLAYSTATE value=WON",
        "GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STATE value=COMPLETE",
    ]
    .iter()
    .map(|l| format!("D {t} {l}"))
    .collect()
}

fn game_over_gate(events: &[PowerEvent]) -> Option<(bool, Option<bool>)> {
    events.iter().find_map(|e| match e {
        PowerEvent::GameOver {
            local_resolved,
            spectated,
            ..
        } => Some((*local_resolved, *spectated)),
        _ => None,
    })
}

fn feed_owned(p: &mut PowerLogParser, lines: &[String]) -> Vec<PowerEvent> {
    let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
    feed(p, &refs)
}

/// 不记战绩的局留一条诊断（原因 + 模式 / 回合 / 时刻），不含玩家名；记战绩的局
/// 不留；每局至多一条、取走即清；没人取时只留最近 `UNRECORDED_NOTES_MAX` 条。
#[test]
fn unrecorded_game_leaves_one_diagnostic_note_without_names() {
    let mut p = PowerLogParser::new();
    let first = feed_owned(&mut p, &named_local_game("10:00:00.0000000"));
    assert_eq!(game_over_gate(&first), Some((true, None)));
    assert!(p.take_unrecorded_notes().is_empty(), "记战绩的局不留诊断");
    p.reset();
    feed(
        &mut p,
        &["D 10:09:59.0000000 ================== Begin Spectating 1st player =================="],
    );
    feed_owned(&mut p, &named_local_game("10:10:00.0000000"));
    let notes = p.take_unrecorded_notes();
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert!(notes[0].starts_with("观战；"), "{notes:?}");
    assert!(notes[0].contains("模式=GT_VS_FRIEND"), "{notes:?}");
    assert!(notes[0].contains("终局时刻=10:10:00"), "{notes:?}");
    assert!(!notes[0].contains("Friend"), "诊断不得含玩家名：{notes:?}");
    assert!(p.take_unrecorded_notes().is_empty(), "取走即清");
    // 追赶守卫与观战分开写（门禁同为「观战」，来源不同）
    let mut q = PowerLogParser::new();
    q.set_catchup_guard(true);
    feed_owned(&mut q, &named_local_game("11:00:00.0000000"));
    let guarded = q.take_unrecorded_notes();
    assert_eq!(guarded.len(), 1, "{guarded:?}");
    assert!(guarded[0].starts_with("追赶观战守卫未撤；"), "{guarded:?}");
    // 有界：不取也只留最近几条
    for i in 0..(super::UNRECORDED_NOTES_MAX + 3) {
        q.reset();
        feed_owned(&mut q, &named_local_game(&format!("12:{i:02}:00.0000000")));
    }
    assert_eq!(q.take_unrecorded_notes().len(), super::UNRECORDED_NOTES_MAX);
}

/// 连看同一好友两局。首局前 `Begin Spectating 1st player`，局间
/// `End Spectator Game` → `Start Spectator Game`：第 2 局仍是观战，不得记成自己的战绩。
/// 旧实现按子串把 `End Spectator Game` 当退出、又不认 `Start Spectator Game`，
/// 第 2 局 `local_resolved = true`（玩家名解析出了「本地」= 被观战者）。
#[test]
fn consecutive_spectated_games_stay_spectated() {
    let mut p = PowerLogParser::new();
    feed(
        &mut p,
        &["D 09:59:59.0000000 ================== Begin Spectating 1st player =================="],
    );
    let first = feed_owned(&mut p, &named_local_game("10:00:00.0000000"));
    assert_eq!(game_over_gate(&first), Some((false, Some(true))));
    p.reset();
    feed(
        &mut p,
        &[
            "D 10:10:00.0000000 ================== End Spectator Game ==================",
            "D 10:10:05.0000000 ================== Start Spectator Game ==================",
        ],
    );
    let second = feed_owned(&mut p, &named_local_game("10:11:00.0000000"));
    assert_eq!(
        game_over_gate(&second),
        Some((false, Some(true))),
        "连看第 2 局不得记成自己的战绩"
    );
    // 只有单局结束、没有 Start 的形态也一样：会话级观战标志不因单局结束而清
    let mut q = PowerLogParser::new();
    feed(
        &mut q,
        &[
            "D 09:59:59.0000000 ================== Begin Spectating 2nd player ==================",
            "D 10:10:00.0000000 ================== End Spectator Game ==================",
        ],
    );
    let third = feed_owned(&mut q, &named_local_game("10:11:00.0000000"));
    assert_eq!(game_over_gate(&third), Some((false, Some(true))));
}

/// `End Spectator Mode` 才是退出观战，此后自己的对局照常记。
#[test]
fn end_spectator_mode_leaves_spectating() {
    let mut p = PowerLogParser::new();
    feed(
        &mut p,
        &[
            "D 09:00:00.0000000 ================== Start Spectator Game ==================",
            "D 09:30:00.0000000 ================== End Spectator Mode ==================",
        ],
    );
    let own = feed_owned(&mut p, &named_local_game("10:00:00.0000000"));
    assert_eq!(game_over_gate(&own), Some((true, None)));
}

/// 观战后只打了 `End Spectator Game`，从自己排队的界面进入 GAMEPLAY 时清掉陈旧的观战标志，
/// 此后自己的对局照常记；刚在这些界面点开的观战（标记先于场景切换到达）与从主界面被拉进的连看不受影响。
#[test]
fn self_queued_gameplay_clears_stale_spectating() {
    let mut p = PowerLogParser::new();
    p.on_scene_change(None, "HUB");
    feed(
        &mut p,
        &["D 09:59:59.0000000 ================== Begin Spectating 1st player =================="],
    );
    assert!(
        !p.on_scene_change(Some("HUB"), "GAMEPLAY"),
        "进入被观战的对局"
    );
    feed(
        &mut p,
        &["D 10:10:00.0000000 ================== End Spectator Game =================="],
    );
    assert!(!p.on_scene_change(Some("GAMEPLAY"), "HUB"));
    assert!(!p.on_scene_change(Some("HUB"), "TOURNAMENT"));
    assert!(
        p.on_scene_change(Some("TOURNAMENT"), "GAMEPLAY"),
        "陈旧标志被清"
    );
    let own = feed_owned(&mut p, &named_local_game("10:20:00.0000000"));
    assert_eq!(game_over_gate(&own), Some((true, None)), "自己的对局照常记");

    // 在竞技场界面点开好友观战：标记是新的，不清
    let mut q = PowerLogParser::new();
    q.on_scene_change(Some("HUB"), "DRAFT");
    feed(
        &mut q,
        &["D 09:59:59.0000000 ================== Begin Spectating 2nd player =================="],
    );
    assert!(!q.on_scene_change(Some("DRAFT"), "GAMEPLAY"));
    let watched = feed_owned(&mut q, &named_local_game("10:00:00.0000000"));
    assert_eq!(game_over_gate(&watched), Some((false, Some(true))));

    // 连看：局间回主界面，Start Spectator Game 从 HUB 拉进下一局——不在兜底范围
    q.reset();
    assert!(!q.on_scene_change(Some("GAMEPLAY"), "HUB"));
    feed(
        &mut q,
        &["D 10:10:05.0000000 ================== Start Spectator Game =================="],
    );
    assert!(!q.on_scene_change(Some("HUB"), "GAMEPLAY"));
    let second = feed_owned(&mut q, &named_local_game("10:11:00.0000000"));
    assert_eq!(game_over_gate(&second), Some((false, Some(true))));

    // 追赶收口：回放出的观战标记算旧的，此后自己排队照常兜底
    let mut r = PowerLogParser::new();
    r.on_scene_change(Some("HUB"), "DRAFT");
    feed(
        &mut r,
        &["D 09:59:59.0000000 ================== Begin Spectating 1st player =================="],
    );
    r.settle_spectate_marks();
    assert!(r.on_scene_change(Some("DRAFT"), "GAMEPLAY"));
}

/// 前缀命中、结构正则失配的行计数；本局超阈值给出摘要，`reset` 清零。
/// 旧实现全文件无自增，这条诊断整条失效（客户端改版后记牌器不动、状态页全绿）。
#[test]
fn malformed_structural_lines_are_counted() {
    let mut p = PowerLogParser::new();
    feed(
        &mut p,
        &[
            "D 10:00:00.0000000 GameState.DebugPrintPower() - CREATE_GAME",
            "D 10:00:00.0000000 GameState.DebugPrintPower() -     GameEntity EntityID=1",
        ],
    );
    // 改版后 TAG_CHANGE 换了分隔写法：前缀还在，正则认不出
    let drifted: Vec<String> = (0..PARSE_ERROR_ALERT_THRESHOLD)
        .map(|i| {
            format!(
                "D 10:00:0{}.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity:GameEntity tag:TURN value:{i}",
                i % 10
            )
        })
        .collect();
    for (i, l) in drifted.iter().enumerate() {
        feed(&mut p, &[l.as_str()]);
        if i + 1 < PARSE_ERROR_ALERT_THRESHOLD as usize {
            assert!(p.parse_error_report().is_none(), "阈值以下不打扰");
        }
    }
    let report = p.parse_error_report().expect("超阈值给出摘要");
    assert_eq!(report.count, PARSE_ERROR_ALERT_THRESHOLD);
    assert!(
        report.last.contains("TAG_CHANGE Entity:GameEntity"),
        "{}",
        report.last
    );
    // DebugPrintPower 本身的分隔改了也算
    feed(
        &mut p,
        &["D 10:00:10.0000000 GameState.DebugPrintPower() : CREATE_GAME"],
    );
    assert_eq!(
        p.malformed_lines_total(),
        u64::from(PARSE_ERROR_ALERT_THRESHOLD) + 1
    );
    p.reset();
    assert!(p.parse_error_report().is_none(), "按局清零");
}

#[test]
fn malformed_lines_are_skipped_without_panic() {
    let mut p = PowerLogParser::new();
    let events = feed(
        &mut p,
        &[
            "",
            "乱码",
            "D  ",
            "D 10:00:00.0 GameState.DebugPrintPower() - ",
        ],
    );
    assert!(events.is_empty());
    assert!(p.parse_error_report().is_none());
}

/// 健壮性：确定性伪随机（xorshift64，固定种子、不加依赖）拼出的日志行喂给解析器，
/// 不得 panic。行取自真实形态的片段，随机地截断 / 拼接 / 插入杂字节，覆盖畸形输入路径。
#[test]
fn pseudo_random_lines_never_panic() {
    struct Rng(u64);
    impl Rng {
        fn next_u64(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
        fn below(&mut self, n: usize) -> usize {
            (self.next_u64() % n as u64) as usize
        }
    }
    const FRAGMENTS: &[&str] = &[
        "D 10:00:00.0000000 GameState.DebugPrintPower() - ",
        "CREATE_GAME",
        "    GameEntity EntityID=",
        "    Player EntityID=2 PlayerID=",
        "        tag=",
        "CARDTYPE",
        "value=",
        "FULL_ENTITY - Creating ID=",
        " CardID=",
        "SHOW_ENTITY - Updating Entity=[entityName=x id=",
        "TAG_CHANGE Entity=",
        "BLOCK_START BlockType=PLAY Entity=",
        "BLOCK_END",
        " zone=HAND zonePos=",
        " cardId=",
        " player=",
        "[hi=1 lo=2]",
        "]",
        "[",
        "=",
        "-",
        "99999999999999999999",
        "-1",
        "0",
        "\u{e9}\u{4e2d}\u{6587}\u{1f600}",
        "\t",
        " ",
        "\r",
    ];
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    let mut parser = PowerLogParser::new();
    let mut sink = Vec::new();
    for _ in 0..3_000 {
        let mut line = String::new();
        for _ in 0..1 + rng.below(8) {
            line.push_str(FRAGMENTS[rng.below(FRAGMENTS.len())]);
            if rng.below(3) == 0 {
                line.push_str(&(rng.next_u64() % 1_000).to_string());
            }
        }
        // 随机在字符边界上截断，模拟被截的半行
        if rng.below(4) == 0 {
            let cut = rng.below(line.len() + 1);
            let cut = (0..=cut)
                .rev()
                .find(|&i| line.is_char_boundary(i))
                .unwrap_or(0);
            line.truncate(cut);
        }
        parser.handle_line_into(&line, &mut sink);
        if sink.len() > 4_096 {
            sink.clear();
        }
    }
    // 解析器收了这些畸形行之后仍能正常开局
    sink.clear();
    feed(
        &mut parser,
        &[
            "D 10:00:00.0000000 GameState.DebugPrintPower() - CREATE_GAME",
            "D 10:00:00.0000000 GameState.DebugPrintPower() -     GameEntity EntityID=1",
        ],
    );
    let _ = parser.parse_error_report();
    let _ = parser.malformed_lines_total();
}

/// 场景 DSL（`test_support::scenario::expand`）写的 Power 行，整段作一批喂入。
fn run_lines(p: &mut PowerLogParser, text: &str) -> Vec<PowerEvent> {
    use crate::test_support::scenario;
    let mut events = Vec::new();
    for line in text.lines() {
        scenario::parse(p, &mut events, "Power", &scenario::expand(line));
    }
    events
}

#[test]
fn chosen_hand_entity_keeps_only_its_public_sibling_options() {
    use crate::test_support::scenario;
    for (offered, chosen, discarded_creator, start_zone, expected) in [
        (3, 81, 50, "SETASIDE", Some("B")),
        (2, 81, 50, "SETASIDE", Some("B")),
        (1, 81, 50, "SETASIDE", None),
        (3, 85, 50, "SETASIDE", None),
        (3, 81, 99, "SETASIDE", None),
        (3, 81, 50, "HAND", None),
        (2, 85, 50, "SETASIDE", None),
        (2, 81, 99, "SETASIDE", None),
        (2, 81, 50, "HAND", None),
    ] {
        let mut parser = scenario::effect_parser();
        let mut events = run_lines(
            &mut parser,
            &format!(
                "@1 STEP=MAIN_READY\n+50 SOURCE\n:p=2\n:z=PLAY\n\
            +81\n:p=2\n:z={start_zone}\n:CREATOR=50\n+82\n:p=2\n:z=SETASIDE\n\
            +83\n:p=2\n:z=SETASIDE\n:CREATOR=50\n>TRIGGER 50 0"
            ),
        );
        for body in [
            "id=8 Player=Bob#222 ChoiceType=GENERAL CountMin=1 CountMax=1",
            "Source=50",
        ] {
            scenario::parse(&mut parser, &mut events, "EntityChoices", body);
        }
        for (index, entity) in [81, 82, 83].into_iter().take(offered).enumerate() {
            let body = format!("Entities[{index}]={entity}");
            scenario::parse(&mut parser, &mut events, "EntityChoices", &body);
        }
        scenario::parse(
            &mut parser,
            &mut events,
            "EntitiesChosen",
            "id=8 Player=Bob#222 EntitiesCount=1",
        );
        scenario::parse(
            &mut parser,
            &mut events,
            "EntitiesChosen",
            &format!("Entities[0]={chosen}"),
        );
        events.extend(run_lines(
            &mut parser,
            &format!("~82 B\n:p=2\n:z=SETASIDE\n:CREATOR={discarded_creator}\n@81 z=HAND\n."),
        ));
        let groups: Vec<_> = events
            .into_iter()
            .filter_map(|event| match event {
                PowerEvent::UnchosenHandOptions {
                    target: 81,
                    source: 50,
                    source_card,
                    cards,
                    ..
                } if source_card == "SOURCE" => Some(cards),
                _ => None,
            })
            .collect();
        assert_eq!(
            groups,
            expected
                .map(|id| vec![vec![id.to_owned()]])
                .unwrap_or_default()
        );
    }
}

#[test]
fn guessing_a_suspicious_discovery_identifies_only_its_original_hand_slot() {
    use crate::test_support::scenario;
    for (offered, selected, marker_target, extra_hand, expected) in [
        (vec![97, 98, 99], 98, 31, false, true),
        (vec![97, 98], 98, 31, false, true),
        (vec![98], 98, 31, false, true),
        (vec![97, 98], 97, 31, false, false),
        (vec![97], 98, 31, false, false),
        (vec![98, 98], 98, 31, false, false),
        (vec![97, 98, 99], 98, 32, false, false),
        (vec![97, 98, 99], 98, 31, true, false),
    ] {
        let mut parser = PowerLogParser::new();
        scenario::ranked_header(&mut parser);
        let extra = if extra_hand {
            "+105\n:p=2\n:z=SETASIDE\n@105 z=HAND\n@105 DISPLAYED_CREATOR=31\n"
        } else {
            ""
        };
        let mut events = run_lines(&mut parser, &format!(
            "@1 STEP=MAIN_READY\n+31 REV_000\n:t=M\n:p=2\n:z=HAND\n>PLAY 31 0\n@31 z=PLAY\n>POWER 31 0\n\
             +95\n:p=2\n:z=SETASIDE\n@95 z=HAND\n@95 DISPLAYED_CREATOR=31\n{extra}\
             +96 REV_000e\n:p=2\n:z=PLAY\n:CREATOR=31\n:ATTACHED={marker_target}\n.\n.\n>TRIGGER 96 0\n\
             +97 TSC_948\n:p=1\n:z=SETASIDE\n:CREATOR=96\n+98 ONY_029\n:p=1\n:z=SETASIDE\n:CREATOR=96\n\
             +99 CORE_EX1_287\n:p=1\n:z=SETASIDE\n:CREATOR=96"
        ));
        for line in [
            "id=4 Player=Alice#111 ChoiceType=GENERAL CountMin=1 CountMax=1",
            "Source=96",
        ] {
            scenario::parse(&mut parser, &mut events, "EntityChoices", line);
        }
        for (index, id) in offered.iter().enumerate() {
            scenario::parse(
                &mut parser,
                &mut events,
                "EntityChoices",
                &format!("Entities[{index}]={id}"),
            );
        }
        scenario::parse(
            &mut parser,
            &mut events,
            "EntitiesChosen",
            "id=4 Player=Alice#111 EntitiesCount=1",
        );
        scenario::parse(
            &mut parser,
            &mut events,
            "EntitiesChosen",
            &format!("Entities[0]={selected}"),
        );
        assert!(!events
            .iter()
            .any(|e| matches!(e, PowerEvent::SuspiciousGuessCopy { .. })));
        let events = run_lines(&mut parser, "@98 z=HAND\n@98 DISPLAYED_CREATOR=31\n.");
        let found: Vec<_> = events
            .iter()
            .filter_map(|e| match e {
                PowerEvent::SuspiciousGuessCopy {
                    hand,
                    source,
                    controller,
                    card_id,
                    ..
                } if *controller == 2 => Some((*hand, *source, *controller, card_id.as_str())),
                _ => None,
            })
            .collect();
        if expected {
            assert_eq!(found, [(95, 31, 2, "ONY_029")]);
        } else {
            assert!(found.is_empty());
        }
    }
}

#[test]
fn powered_discover_discount_uses_the_revealed_play_and_selected_entity() {
    use crate::test_support::scenario;
    for (source, kind, activation, creator, enchant, expected) in [
        ("RLK_834", "M", ":POWERED_UP=1", 50, None, Some(-2)),
        ("RLK_834", "M", ":POWERED_UP=0", 50, None, None),
        ("RLK_834", "M", ":POWERED_UP=1", 98, None, None),
        ("WW_404", "S", ":POWERED_UP=1", 50, None, Some(-1)),
        ("WW_404", "S", ":POWERED_UP=0", 50, None, None),
        ("WW_404", "S", "", 50, None, None),
        ("WW_404", "S", ":POWERED_UP=1", 98, None, None),
        ("ETC_394", "S", ":POWERED_UP=1", 50, None, None),
        ("WW_404", "S", "", 50, Some((81, 50)), Some(-1)),
        ("WW_404", "S", "", 50, Some((82, 50)), None),
        ("WW_404", "S", "", 50, Some((81, 98)), None),
    ] {
        let anonymous = source == "WW_404";
        let mut parser = PowerLogParser::new();
        let player = if anonymous {
            scenario::ranked_header(&mut parser);
            "UNKNOWN HUMAN PLAYER"
        } else {
            scenario::header(&mut parser);
            "Bob#222"
        };
        let mut events = run_lines(&mut parser, &format!(
            "@1 STEP=MAIN_READY\n+50\n:p=2\n:z=HAND\n>PLAY 50 0\n~50 {source}\n:p=2\n:t={kind}\n:z=PLAY\n{activation}\n\
             @50 POWERED_UP=0\n>POWER 50 0\n+81\n:p=2\n:z=SETASIDE\n+82\n:p=2\n:z=SETASIDE\n+83\n:p=2\n:z=SETASIDE"
        ));
        scenario::parse(
            &mut parser,
            &mut events,
            "EntityChoices",
            &format!("id=8 Player={player} ChoiceType=GENERAL CountMin=1 CountMax=1"),
        );
        for body in [
            "Source=50",
            "Entities[0]=81",
            "Entities[1]=82",
            "Entities[2]=83",
        ] {
            scenario::parse(&mut parser, &mut events, "EntityChoices", body);
        }
        scenario::parse(
            &mut parser,
            &mut events,
            "EntitiesChosen",
            &format!("id=8 Player={player} EntitiesCount=1"),
        );
        scenario::parse(&mut parser, &mut events, "EntitiesChosen", "Entities[0]=81");
        let attached = enchant.map_or_else(String::new, |(target, maker)| {
            format!("+115\n:p=2\n:z=SETASIDE\n~115 GBL_003e\n:p=2\n:ATTACHED={target}\n:CREATOR={maker}\n@115 z=PLAY\n")
        });
        events.extend(run_lines(
            &mut parser,
            &format!("@81 z=HAND\n@81 DISPLAYED_CREATOR={creator}\n{attached}.\n."),
        ));
        let discount = events.iter().find_map(|event| match event {
            PowerEvent::UnchosenHandOptions {
                target: 81,
                source: 50,
                cost_delta,
                ..
            } => *cost_delta,
            _ => None,
        });
        assert_eq!(discount, expected);
    }
}

#[test]
fn dark_gift_requires_a_resolved_spell_and_matching_proxy_link() {
    for (zone, block, creator, link_tag, linked, expected) in [
        ("HAND", "POWER", 152, "LINKED_ENTITY", 155, 1),
        ("DECK", "POWER", 152, "LINKED_ENTITY", 155, 1),
        ("HAND", "POWER", 152, "262", 155, 1),
        ("PLAY", "POWER", 152, "LINKED_ENTITY", 155, 0),
        ("HAND", "TRIGGER", 152, "LINKED_ENTITY", 155, 0),
        ("HAND", "POWER", 153, "LINKED_ENTITY", 155, 0),
        ("HAND", "POWER", 152, "262", 156, 0),
    ] {
        let mut parser = crate::test_support::scenario::effect_parser();
        let stream = format!(
            "@1 STEP=MAIN_READY\n+155\n:p=2\n:z={zone}\n\
            +152 EDR_102t\n:t=S\n:p=2\n:z=PLAY\n\
            +158 EDR_100t2\n:t=S\n:p=2\n:z=PLAY\n:CREATOR={creator}\n\
            :IS_NIGHTMARE_BONUS=1\n:TAG_SCRIPT_DATA_NUM_1=155\n\
            >POWER 152 0\n>{block} 158 0\n.\n@152 {link_tag}={linked}\n@152 {link_tag}={linked}\n."
        );
        let grants = run_lines(&mut parser, &stream)
            .into_iter()
            .filter_map(|event| {
                if let PowerEvent::DarkGiftGranted {
                    target,
                    effect,
                    controller,
                    card_id,
                } = event
                {
                    Some((target, effect, controller, card_id))
                } else {
                    None
                }
            })
            .collect::<Vec<_>>();
        assert_eq!(
            grants,
            vec![(155, 158, 2, "EDR_100t2".to_owned()); expected],
            "{stream}"
        );
    }
}

fn zone_at(events: &[PowerEvent], id: i64, from_zone: &str, to_zone: &str) -> Option<usize> {
    events.iter().position(|e| {
        matches!(e, PowerEvent::Zone { entity_id, from, to, .. }
            if *entity_id == id && from == from_zone && to == to_zone)
    })
}

fn reveal_at(events: &[PowerEvent], id: i64, card: &str) -> Option<usize> {
    events.iter().position(|e| {
        matches!(e, PowerEvent::Reveal { entity_id, card_id, .. }
            if *entity_id == id && card_id == card)
    })
}

fn minion(id: &str, dbf_id: i64, races: &[&str], mechanics: &[&str]) -> crate::cards_db::CardData {
    let list = |v: &[&str]| (!v.is_empty()).then(|| v.iter().map(|s| (*s).to_owned()).collect());
    crate::cards_db::CardData {
        races: list(races),
        mechanics: list(mechanics),
        ..crate::test_support::scenario::card(id, dbf_id, "MINION")
    }
}

/// LOG-01：对手隐藏手牌经 PLAY 块 + SHOW_ENTITY(ZONE=PLAY) 打出，移区推迟到块尾；揭示必须跟在
/// 这条 Zone 之后，tracker 才按首次入场计入龙与亡语召唤（揭示先到会把随从先登记进场，Zone 被当成重复进场）。
#[test]
fn opponent_play_reveal_follows_its_deferred_zone() {
    use crate::test_support::scenario::{self, run};
    let mut p = scenario::effect_parser();
    let mut t = scenario::started(vec![
        minion("DRAKE", 9001, &["DRAGON"], &[]),
        minion("GHOUL", 9002, &[], &["DEATHRATTLE"]),
    ]);
    let mut events = run!(p, t, 1; "@1 STEP=MAIN_READY
+40
:p=2
:z=HAND
+41
:p=2
:z=HAND
>PLAY 40 0
~40 DRAKE
:t=M
:p=2
:z=PLAY
>POWER 40 0");
    let visible = t.opp_vm().hand;
    assert!(!visible.iter().any(|card| card.entity_id == 40));
    assert!(visible.iter().any(|card| card.entity_id == 41));
    assert!(zone_at(&events, 40, "HAND", "PLAY").is_none());
    events.extend(run!(p, t, 1; ".
.
>PLAY 41 0
~41 GHOUL
:t=M
:p=2
:z=PLAY
."));
    for (id, card) in [(40, "DRAKE"), (41, "GHOUL")] {
        let zone = zone_at(&events, id, "HAND", "PLAY");
        assert!(
            zone.is_some() && zone < reveal_at(&events, id, card),
            "{id}: {events:?}"
        );
    }
    assert_eq!(t.cs.history.dragons_summoned.opp, 1);
    assert_eq!(t.cs.history.deathrattle_summons.opp, 1);
}

/// LOG-01：PLAY 块内嵌套的揭示照常即时发出；内层打出在内层块尾、外层在外层块尾，各自 Zone 在前、揭示在后。
#[test]
fn nested_reveals_inside_a_play_keep_their_own_order() {
    use crate::test_support::scenario;
    let mut p = scenario::effect_parser();
    let events = run_lines(
        &mut p,
        "@1 STEP=MAIN_READY
+40
:p=2
:z=HAND
+42
:p=2
:z=HAND
+43
:p=2
:z=HAND
>PLAY 40 0
~40 DRAKE
:t=M
:p=2
:z=PLAY
>POWER 40 0
~42 GHOUL
:t=M
:p=2
:z=HAND
>PLAY 43 0
~43 BOLT
:t=S
:p=2
:z=PLAY
.
@43 z=GRAVEYARD
.
.",
    );
    let order = [
        reveal_at(&events, 42, "GHOUL"),
        zone_at(&events, 43, "HAND", "PLAY"),
        reveal_at(&events, 43, "BOLT"),
        zone_at(&events, 43, "PLAY", "GRAVEYARD"),
        zone_at(&events, 40, "HAND", "PLAY"),
        reveal_at(&events, 40, "DRAKE"),
    ];
    assert!(order.iter().all(Option::is_some), "{events:?}");
    assert!(
        order.windows(2).all(|w| w[0] < w[1]),
        "{order:?}: {events:?}"
    );
}

/// LOG-01：我方奥秘在对手的 PLAY 块内反制了对手的隐藏法术：Zone 带「已被奥秘响应」、揭示紧随其后，
/// 块尾封口时按被反制结算。
#[test]
fn countered_opponent_spell_reveals_after_its_zone() {
    use crate::test_support::scenario::{self, run};
    let mut p = scenario::effect_parser();
    let mut t = scenario::started(vec![
        scenario::card("BOLT", 9003, "SPELL"),
        scenario::card("EX1_287", 113, "SPELL"),
    ]);
    let events = run!(p, t, 1; "@1 STEP=MAIN_READY
+50 EX1_287
:t=S
:p=1
:z=SECRET
+44
:p=2
:z=HAND
>PLAY 44 0
~44 BOLT
:t=S
:p=2
:z=PLAY
>TRIGGER 50 0 SECRET
@44 CANT_PLAY=1
@50 z=GRAVEYARD
.
@44 z=GRAVEYARD
.");
    let zone = zone_at(&events, 44, "HAND", "PLAY");
    assert!(matches!(
        zone.map(|i| &events[i]),
        Some(PowerEvent::Zone {
            secret_triggered_in_play: true,
            ..
        })
    ));
    let reveal = reveal_at(&events, 44, "BOLT");
    assert!(
        zone < reveal && reveal < zone_at(&events, 44, "PLAY", "GRAVEYARD"),
        "{events:?}"
    );
    assert!(events
        .iter()
        .any(|e| matches!(e, PowerEvent::SecretTriggered { entity_id: 50, .. })));
    assert_eq!(t.cs.history.countered_played.opp.get("BOLT"), Some(&1));
    assert!(t.cs.history.unconfirmed_spells.opp.is_empty());
}

/// LOG-01：对手打出隐藏武器：Zone 先登记持续物，揭示不重建它，随后补发的攻击与耐久落在这条持续物上。
#[test]
fn opponent_weapon_takes_its_cached_stats_after_the_reveal() {
    use crate::test_support::scenario::{self, run};
    let mut p = scenario::effect_parser();
    let mut t = scenario::started(vec![scenario::card("AXE", 9004, "WEAPON")]);
    let events = run!(p, t, 1; "@1 STEP=MAIN_READY
+45
:p=2
:z=HAND
>PLAY 45 0
~45 AXE
:t=W
:p=2
:ATK=3
:DURABILITY=2
:z=PLAY
.");
    let reveal = reveal_at(&events, 45, "AXE");
    let durability = events.iter().rposition(|e| {
        matches!(e, PowerEvent::EntityTag { entity_id: 45, tag, value: 2, .. } if tag == "DURABILITY")
    });
    assert!(zone_at(&events, 45, "HAND", "PLAY") < reveal, "{events:?}");
    assert!(reveal.is_some() && reveal < durability, "{events:?}");
    let effect = t.cs.effects.get(&45).expect("武器登记为持续物");
    assert_eq!((effect.atk, effect.durability), (Some(3), Some(2)));
}

/// 入场补发的数值标签表不含关键词——关键词一律由 `emit_cached_keywords` 其后补发，
/// 表里混进关键词只会被白白跳过。随从表就是攻 / 血 / 伤害三项，顺序固定。
#[test]
fn constructed_play_tags_hold_no_keywords() {
    for card_type in [
        None,
        Some("MINION"),
        Some("HERO"),
        Some("WEAPON"),
        Some("LOCATION"),
    ] {
        let tags = super::constructed_play_tags(card_type);
        assert!(!tags.is_empty(), "{card_type:?}");
        for tag in tags {
            assert!(
                !crate::markers::is_entity_keyword(tag),
                "{card_type:?} 表里有关键词 {tag}"
            );
        }
    }
    assert_eq!(
        super::constructed_play_tags(Some("MINION")),
        ["ATK", "HEALTH", "DAMAGE"]
    );
}

/// 构筑随从独立移区入场后，补发顺序是费用、攻 / 血（缓存里有的）在前、关键词在后，
/// 各发一次；没缓存的伤害不补。
#[test]
fn minion_entering_play_republishes_stats_then_keywords_once() {
    use crate::test_support::scenario;
    let mut p = scenario::effect_parser();
    let events = run_lines(
        &mut p,
        "@1 STEP=MAIN_READY
+50 M_TAUNT
:t=M
:p=1
:z=HAND
:COST=2
:ATK=3
:HEALTH=4
:RUSH=1
:TAUNT=1
@50 z=PLAY",
    );
    let entered = zone_at(&events, 50, "HAND", "PLAY").expect("入场 Zone");
    let republished: Vec<&str> = events[entered..]
        .iter()
        .filter_map(|e| match e {
            PowerEvent::EntityTag {
                entity_id: 50, tag, ..
            } => Some(tag.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(
        republished,
        ["COST", "ATK", "HEALTH", "TAUNT", "RUSH"],
        "{events:?}"
    );
}

/// LOG-01：打出中途改写身份（抉择随从等 CHANGE_ENTITY）：挂起的 Zone 与原身份的揭示先发，再发新身份。
#[test]
fn transformed_play_publishes_the_original_entry_first() {
    use crate::test_support::scenario;
    let mut p = scenario::effect_parser();
    let events = run_lines(
        &mut p,
        "@1 STEP=MAIN_READY
+40
:p=2
:z=HAND
>PLAY 40 0 1
~40 DRUID
:t=M
:p=2
:z=PLAY
!40 DRUID_BEAR
:t=M
.",
    );
    let zone = zone_at(&events, 40, "HAND", "PLAY");
    assert!(
        matches!(zone.map(|i| &events[i]), Some(PowerEvent::Zone { card_id, .. }) if card_id == "DRUID")
    );
    let changed = events.iter().position(|e| {
        matches!(e, PowerEvent::Reveal { entity_id: 40, card_id, identity_changed: Some(true), .. }
            if card_id == "DRUID_BEAR")
    });
    assert!(
        zone.is_some() && zone < reveal_at(&events, 40, "DRUID"),
        "{events:?}"
    );
    assert!(reveal_at(&events, 40, "DRUID") < changed, "{events:?}");
}

/// 来源事实：显式 0 与缺失不同；`initial_controller` 只在定义收尾时写入，之后的换控不补写。
#[test]
fn origin_keeps_explicit_zero_and_freezes_the_initial_controller() {
    use crate::events::OriginCreator;
    use crate::test_support::scenario;
    let mut p = scenario::effect_parser();
    let events = run_lines(
        &mut p,
        "@1 STEP=MAIN_READY
+60 CS2_029
:t=S
:z=SETASIDE
:CREATOR=0
:DISPLAYED_CREATOR=0
:FORGED=0
@60 p=2",
    );
    let zero = Some(OriginCreator {
        entity_id: 0,
        ..Default::default()
    });
    let origin = &p.entities[&60].origin;
    assert_eq!(origin.creator, zero);
    assert_eq!(origin.displayed_creator, zero);
    assert_eq!(origin.forged, Some(false));
    assert_eq!(
        origin.initial_controller, None,
        "定义收尾时没有控制者，之后的换控不是初始控制者"
    );
    let observed = events.iter().find_map(|e| match e {
        PowerEvent::Zone {
            entity_id: 60,
            block_ctx,
            ..
        } => block_ctx.origin.clone(),
        _ => None,
    });
    assert_eq!(observed.and_then(|o| o.creator), zero);
    run_lines(&mut p, "@60 FORGED=1\n@60 CREATOR=7");
    let origin = &p.entities[&60].origin;
    assert_eq!(origin.forged, Some(true));
    assert_eq!(origin.creator.as_ref().map(|c| c.entity_id), Some(7));
}

/// LOG-11：护甲为正的英雄受伤，只认紧接着元数据的那条 ARMOR 降值；配不上就不猜。
#[test]
fn armor_absorption_pairs_only_the_armor_line_right_after_the_damage() {
    use crate::test_support::scenario;
    const HERO: &str = "@1 STEP=MAIN_READY
+64 HERO_01
:t=H
:p=1
:z=PLAY
:ARMOR=5
@2 HERO_ENTITY=64";
    let hit =
        |amount: i64| format!("META_DATA - Meta=DAMAGE Data={amount} InfoCount=1\nInfo[0] = 64");
    let absorbed = |script: &str| -> Vec<Option<i64>> {
        let mut p = scenario::effect_parser();
        run_lines(&mut p, &format!("{HERO}\n{script}\n@1 TURN=4"))
            .iter()
            .filter_map(|e| match e {
                PowerEvent::Damage { armor_absorbed, .. } => Some(*armor_absorbed),
                _ => None,
            })
            .collect()
    };
    assert_eq!(
        absorbed(&format!("{}\n@64 ARMOR=2", hit(3))),
        [Some(3)],
        "全吸收"
    );
    assert_eq!(
        absorbed(&format!("{}\n@64 ARMOR=0", hit(7))),
        [Some(5)],
        "部分吸收"
    );
    assert_eq!(
        absorbed(&format!("{}\n@64 ARMOR=4\n{}\n@64 ARMOR=0", hit(1), hit(6))),
        [Some(1), Some(4)],
        "同一目标连挨两下，各自紧跟一条护甲"
    );
    assert_eq!(
        absorbed(&format!("@64 ARMOR=0\n{}\n@64 DAMAGE=2", hit(2))),
        [Some(0)],
        "护甲已知为 0"
    );
    assert_eq!(
        absorbed(&format!("{}\n@64 DAMAGE=1\n@64 ARMOR=2", hit(3))),
        [None],
        "护甲新值没有紧跟"
    );
    assert_eq!(
        absorbed(&format!("{}\n@64 ARMOR=0", hit(2))),
        [None],
        "降量超过伤害"
    );
    assert_eq!(
        absorbed(&format!("{}\n@64 ARMOR=6", hit(2))),
        [None],
        "护甲反增"
    );
    assert_eq!(
        absorbed(&format!("{}\n@65 ARMOR=2", hit(3))),
        [None],
        "别的实体"
    );
    assert_eq!(
        absorbed(
            "META_DATA - Meta=DAMAGE Data=3 InfoCount=2\nInfo[0] = 64\nInfo[1] = 3\n@64 ARMOR=2"
        ),
        [None],
        "一包多个目标"
    );

    let mut p = scenario::effect_parser();
    let held = run_lines(&mut p, &format!("{HERO}\n{}", hit(3)));
    assert!(
        !held.iter().any(|e| matches!(e, PowerEvent::Damage { .. })),
        "批次结束不是配对边界"
    );
    let settled = run_lines(&mut p, "@64 ARMOR=2");
    assert!(
        matches!(
            settled.first(),
            Some(PowerEvent::Damage {
                armor_absorbed: Some(3),
                ..
            })
        ),
        "{settled:?}"
    );
}

/// LOG-11：护甲新值为负或差值溢出时吸收量不明，不 panic 也不凑数。
#[test]
fn armor_absorption_rejects_negative_and_extreme_armor() {
    use crate::test_support::scenario;
    let absorbed = |before: &str, after: &str, amount: i64| -> Vec<Option<i64>> {
        let mut p = scenario::effect_parser();
        run_lines(
            &mut p,
            &format!(
                "@1 STEP=MAIN_READY\n+64 HERO_01\n:t=H\n:p=1\n:z=PLAY\n:ARMOR={before}\n\
                     @2 HERO_ENTITY=64\n\
                     META_DATA - Meta=DAMAGE Data={amount} InfoCount=1\nInfo[0] = 64\n\
                     @64 ARMOR={after}\n@1 TURN=4"
            ),
        )
        .iter()
        .filter_map(|e| match e {
            PowerEvent::Damage { armor_absorbed, .. } => Some(*armor_absorbed),
            _ => None,
        })
        .collect()
    };
    assert_eq!(absorbed("3", "-2", 5), [None], "负护甲伪造吸收量");
    let max = i64::MAX.to_string();
    assert_eq!(absorbed(&max, "-1", 5), [None], "差值溢出");
    assert_eq!(absorbed(&max, &max, 5), [None], "护甲没降");
    assert_eq!(
        absorbed(&max, &(i64::MAX - 5).to_string(), 5),
        [Some(5)],
        "极大护甲的正常降量"
    );
    assert_eq!(absorbed("5", &i64::MIN.to_string(), 5), [None], "负极值");
}

/// D6：推迟到块尾发出的打出带的是移区那一刻的创建者字段、块上下文与来源观测，块内后来改的
/// CREATOR / CREATOR_DBID 不回写；目标句柄照旧在块尾封口。
#[test]
fn deferred_play_keeps_the_context_seen_when_it_entered_play() {
    use crate::events::{PlayResolution, PlayTarget};
    use crate::test_support::scenario;
    const SCRIPT: &str = "@1 STEP=MAIN_READY
+41 CARD_A
:t=M
:p=1
:z=PLAY
+43 CARD_B
:t=M
:p=2
:z=PLAY
+30 CS2_029
:t=S
:p=1
:z=HAND
:CREATOR=41
:CREATOR_DBID=100
>PLAY 30 43
@30 CARD_TARGET=43
@30 z=PLAY
@30 CREATOR=43
@30 CREATOR_DBID=200
.";
    for chunk in [1, usize::MAX] {
        let mut p = scenario::effect_parser();
        let lines: Vec<String> = SCRIPT.lines().map(scenario::expand).collect();
        let mut events = Vec::new();
        for batch in lines.chunks(chunk) {
            for line in batch {
                scenario::parse(&mut p, &mut events, "Power", line);
            }
        }
        let (creator_card_id, creator_dbf_id, ctx) = events
            .iter()
            .find_map(|e| match e {
                PowerEvent::Zone {
                    entity_id: 30,
                    to,
                    creator_card_id,
                    creator_dbf_id,
                    block_ctx: ctx,
                    ..
                } if to == "PLAY" => Some((creator_card_id, creator_dbf_id, ctx)),
                _ => None,
            })
            .expect("打出的 Zone");
        assert_eq!(
            (creator_card_id.as_deref(), *creator_dbf_id),
            (Some("CARD_A"), Some(100)),
            "chunk {chunk}"
        );
        let creator = ctx
            .origin
            .as_ref()
            .and_then(|o| o.creator.as_ref())
            .map(|c| (c.entity_id, c.controller));
        assert_eq!(
            (creator, ctx.creator_controller),
            (Some((41, 1)), 1),
            "chunk {chunk}"
        );
        assert_eq!(
            ctx.play_target.resolution(),
            PlayResolution::Sealed {
                target: PlayTarget::Character {
                    controller: 2,
                    minion: true
                },
                countered: false
            },
            "chunk {chunk}"
        );
    }
}

/// R21c：打出目标是角色时区分随从与英雄（真实日志片段，见 `tests/armor_absorbed.rs` 的模块文档）。
#[test]
fn play_target_tells_minions_from_heroes() {
    use crate::events::PlayTarget;
    let target_of = |text: &str, chunk: usize, played: i64| {
        let lines: Vec<&str> = text.lines().collect();
        let mut p = PowerLogParser::new();
        let mut events = Vec::new();
        for batch in lines.chunks(chunk) {
            for line in batch {
                p.handle_line_into(line, &mut events);
            }
        }
        events.iter().find_map(|e| match e {
            PowerEvent::Zone {
                entity_id,
                to,
                block_ctx,
                ..
            } if *entity_id == played && to == "PLAY" => block_ctx.play_target.get(),
            _ => None,
        })
    };
    let absorb = include_str!("../../tests/fixtures/power-log/armor-absorb-2026-11-01.log");
    let reconnect = include_str!("../../tests/fixtures/power-log/armor-reconnect-2026-11-01.log");
    for chunk in [1, usize::MAX] {
        assert_eq!(
            target_of(absorb, chunk, 15),
            Some(PlayTarget::Character {
                controller: 1,
                minion: true
            }),
            "致聋术指向本方随从（实体 137），chunk {chunk}"
        );
        assert_eq!(
            target_of(reconnect, chunk, 375),
            Some(PlayTarget::Character {
                controller: 1,
                minion: false
            }),
            "闪电箭指向对手英雄（实体 76），chunk {chunk}"
        );
    }
}

/// B001 keep_fill：已有正目标则忽略 CARD_TARGET 改写 / 清零；Target=0 允许第一次正目标补全；同值 no-op。
#[test]
fn play_target_keep_fill_ignores_rewrite_and_zero() {
    use crate::events::{PlayResolution, PlayTarget};
    let want = PlayResolution::Sealed {
        target: PlayTarget::Character {
            controller: 1,
            minion: true,
        },
        countered: false,
    };
    let sealed = |script: &str| {
        run_both_ways(script).map(|events| zone_ctx(&events, 100, "PLAY").play_target.resolution())
    };
    const SETUP: &str = "+90 CS2_200
:t=M
:p=1
:z=PLAY
+91 CS2_172
:t=M
:p=2
:z=PLAY
+100 CS2_061
:t=S
:p=1
:z=HAND
";
    assert_eq!(
        sealed(&format!(
            "{SETUP}>PLAY 100 90\n@100 CARD_TARGET=91\n@100 z=PLAY\n."
        )),
        [want, want],
        "改写被忽略"
    );
    assert_eq!(
        sealed(&format!(
            "{SETUP}>PLAY 100 90\n@100 CARD_TARGET=0\n@100 z=PLAY\n."
        )),
        [want, want],
        "清零被忽略"
    );
    assert_eq!(
        sealed(&format!(
            "{SETUP}>PLAY 100 0\n@100 CARD_TARGET=90\n@100 z=PLAY\n."
        )),
        [want, want],
        "0 后补全"
    );
    assert_eq!(
        sealed(&format!(
            "{SETUP}>PLAY 100 90\n@100 CARD_TARGET=90\n@100 z=PLAY\n."
        )),
        [want, want],
        "同值 no-op"
    );
}

/// B001 keep_fill：块头 `Target=0` 后补上的正目标同样冻结。扰咒术真实形状：块头带己方随从、
/// 揭示时同值 CARD_TARGET，随后嵌套的奥秘 TRIGGER 召唤对方随从并把法术的 CARD_TARGET 改过去，
/// 封口后仍按块头的己方随从计入。
#[test]
fn play_target_keep_fill_ignores_rewrites_after_a_fill_and_from_a_secret() {
    use crate::events::{PlayResolution, PlayTarget};
    let want = PlayResolution::Sealed {
        target: PlayTarget::Character {
            controller: 1,
            minion: true,
        },
        countered: false,
    };
    let sealed = |script: &str| {
        run_both_ways(script).map(|events| zone_ctx(&events, 100, "PLAY").play_target.resolution())
    };
    const SETUP: &str = "+90 CS2_200
:t=M
:p=1
:z=PLAY
+91 CS2_172
:t=M
:p=2
:z=PLAY
+100 CS2_061
:t=S
:p=1
:z=HAND
";
    assert_eq!(
        sealed(&format!(
            "{SETUP}>PLAY 100 0\n@100 CARD_TARGET=90\n@100 CARD_TARGET=91\n@100 z=PLAY\n."
        )),
        [want, want],
        "补全后再改写"
    );
    const REDIRECT: &str = "+186 tt_010
:t=S
:p=2
:z=SECRET
>PLAY 100 90
~100 CS2_061
:p=1
:t=S
:z=PLAY
:CARD_TARGET=90
>TRIGGER 186 0 SECRET
+194 tt_010a
:t=M
:p=2
:z=PLAY
@100 CARD_TARGET=194
.
>POWER 100 194
.
.";
    assert_eq!(
        sealed(&format!("{SETUP}{REDIRECT}")),
        [want, want],
        "嵌套奥秘 TRIGGER 改写"
    );
}

/// B001：块头 Target=0 且尚未补到正目标时，畸形 CARD_TARGET 把本次目标定为未知，之后的正目标也
/// 不再补全；已有正目标时畸形值与改写一样忽略。
#[test]
fn play_target_malformed_card_target_is_unknown_without_a_positive_target() {
    use crate::events::{PlayResolution, PlayTarget};
    let sealed = |target| PlayResolution::Sealed {
        target,
        countered: false,
    };
    let unknown = sealed(PlayTarget::Unknown);
    let friendly = sealed(PlayTarget::Character {
        controller: 1,
        minion: true,
    });
    let resolve = |script: &str| {
        run_both_ways(script).map(|events| zone_ctx(&events, 100, "PLAY").play_target.resolution())
    };
    const SETUP: &str = "+90 CS2_200
:t=M
:p=1
:z=PLAY
+100 CS2_061
:t=S
:p=1
:z=HAND
";
    for bad in ["abc", "-1"] {
        assert_eq!(
            resolve(&format!(
                "{SETUP}>PLAY 100 0\n@100 CARD_TARGET={bad}\n@100 z=PLAY\n."
            )),
            [unknown, unknown],
            "Target=0 后畸形值 {bad}"
        );
    }
    assert_eq!(
        resolve(&format!(
            "{SETUP}>PLAY 100 0\n@100 CARD_TARGET=abc\n@100 CARD_TARGET=90\n@100 z=PLAY\n."
        )),
        [unknown, unknown],
        "畸形值之后不再补全"
    );
    assert_eq!(
        resolve(&format!(
            "{SETUP}>PLAY 100 90\n@100 CARD_TARGET=abc\n@100 z=PLAY\n."
        )),
        [friendly, friendly],
        "已有正目标时忽略畸形值"
    );
}

/// LOG-04：严格数值解析不吃前缀、空白与 `+`；冻结费用、补发的站位、DAMAGE 元数据遇到畸形值都不当 0。
#[test]
fn malformed_numbers_never_become_observed_values() {
    use super::strict_int;
    use crate::test_support::scenario;
    assert_eq!(strict_int("12"), Some(12));
    assert_eq!(strict_int("-3"), Some(-3));
    for bad in [
        "",
        "-",
        "+1",
        "1a",
        " 1",
        "1 ",
        "--1",
        "99999999999999999999",
    ] {
        assert_eq!(strict_int(bad), None, "{bad:?}");
    }
    let mut p = scenario::effect_parser();
    let events = run_lines(
        &mut p,
        "@1 STEP=MAIN_READY
+30 CS2_029
:t=M
:p=1
:z=HAND
:COST=2a
:ZONE_POSITION=3x
>PLAY 30 0
@30 z=PLAY
.
+64 HERO_01
:t=H
:p=1
:z=PLAY
@2 HERO_ENTITY=64
META_DATA - Meta=DAMAGE Data=abc InfoCount=1
Info[0] = 64
@64 DAMAGE=2",
    );
    let values = |name: &str| -> Vec<i64> {
        events
            .iter()
            .filter_map(|e| match e {
                PowerEvent::EntityTag {
                    entity_id: 30,
                    tag,
                    value,
                    ..
                } if tag == name => Some(*value),
                _ => None,
            })
            .collect()
    };
    assert!(
        !values("COST").is_empty() && values("COST").iter().all(|v| *v == -1),
        "{events:?}"
    );
    assert!(
        !values("ZONE_POSITION").is_empty() && values("ZONE_POSITION").iter().all(|v| *v == -1),
        "{events:?}"
    );
    let damage: Vec<i64> = events
        .iter()
        .filter_map(|e| match e {
            PowerEvent::Damage {
                entity_id: 64,
                amount,
                ..
            } => Some(*amount),
            _ => None,
        })
        .collect();
    assert!(
        damage.is_empty(),
        "畸形元数据不计伤害，生命 DAMAGE 也不补算：{damage:?}"
    );
}

/// 战棋事件流保持原样——构筑新增的关键词、CANT_PLAY 归一、COST 严格解析、DAMAGE
/// 元数据引用都不进战棋；嵌套 PLAY 的挂起移区按栈弹出；Zone 不带来源事实与打出目标观测。
#[test]
fn battlegrounds_event_stream_keeps_its_original_shape() {
    use crate::events::{PlayResolution, PlayTarget};
    use crate::test_support::scenario;
    let mut p = PowerLogParser::new();
    let mut events = scenario::header(&mut p);
    scenario::parse(&mut p, &mut events, "Game", "GameType=GT_BATTLEGROUNDS");
    events.extend(run_lines(
        &mut p,
        "@1 STEP=MAIN_READY
+70 BG_MINION
:t=M
:p=1
:z=PLAY
:RUSH=1
@70 CHARGE=1
@70 CANT_PLAY=1
+71 BG_SPELL
:t=S
:p=1
:z=HAND
@71 COST=3x
META_DATA - Meta=DAMAGE Data=3 InfoCount=1
Info[0] = [entityName=X id=77 zone=HAND zonePos=1 cardId=BG_X player=1]
+72 BG_PLAYED
:t=M
:p=1
:z=HAND
+73 BG_INNER
:t=S
:p=1
:z=HAND
>PLAY 72 0
@72 z=PLAY
>PLAY 73 0
.",
    ));
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, PowerEvent::EntityTag { tag, .. }
            if matches!(tag.as_str(), "RUSH" | "CHARGE" | "COUNTER"))),
        "{events:?}"
    );
    assert!(events.iter().any(|e| matches!(e,
        PowerEvent::EntityTag { entity_id: 71, tag, value: 3, .. } if tag == "COST")));
    assert!(
        !p.entities.contains_key(&77),
        "战棋不解析 DAMAGE 元数据的实体引用"
    );
    let played = zone_at(&events, 72, "HAND", "PLAY").expect("内层 BLOCK_END 按栈弹出外层的挂起");
    let PowerEvent::Zone { block_ctx: ctx, .. } = &events[played] else {
        panic!("应是 Zone");
    };
    assert!(ctx.origin.is_none());
    assert_eq!(
        ctx.play_target.resolution(),
        PlayResolution::Sealed {
            target: PlayTarget::Unknown,
            countered: false
        }
    );
}

#[test]
fn dark_gift_choices_keep_the_proxy_and_identify_only_a_consistent_parent() {
    use crate::test_support::scenario;
    for (displayed, owner, expected) in [(50, 1, Some("EDR_105")), (51, 1, None), (50, 2, None)] {
        let mut p = scenario::effect_parser();
        scenario::lines(
            &mut p,
            &format!(
                "+50 EDR_105\n:p={owner}\n:z=PLAY\n+51 EDR_105\n:p=1\n:z=PLAY\n\
            +52 EDR_102t\n:p=1\n:z=SETASIDE\n:CREATOR=50\n@52 DISPLAYED_CREATOR={displayed}"
            ),
        );
        let mut events = Vec::new();
        for body in [
            "id=4 Player=Alice#111 TaskList=12 ChoiceType=GENERAL CountMin=1 CountMax=1",
            "Source=[entityName=Dark Gift id=52 zone=SETASIDE zonePos=0 cardId=EDR_102t player=1]",
            "Entities[0]=[entityName=Acolyte id=53 zone=SETASIDE zonePos=0 cardId=CORE_EX1_007 player=1]",
        ] {
            scenario::parse(&mut p, &mut events, "EntityChoices", body);
        }
        let source = events.iter().find_map(|ev| match ev {
            PowerEvent::Discover {
                source_entity_id: Some(52),
                source_card_id,
                originating_card_id,
                ..
            } if source_card_id.as_deref() == Some("EDR_102t") => {
                Some(originating_card_id.as_deref())
            }
            _ => None,
        });
        assert_eq!(source, Some(expected));
    }
}

/// LOG-08：`TaskList=` 这类空值键不能被吞进玩家名。
#[test]
fn choices_head_allows_empty_key_values() {
    use crate::test_support::scenario;
    let mut p = scenario::effect_parser();
    for (id, head) in [
        (
            7,
            "id=7 Player=Alice#111 TaskList= ChoiceType=GENERAL CountMin=1 CountMax=1",
        ),
        (
            8,
            "id=8 Player=Alice#111 TaskList=12 ChoiceType=GENERAL CountMin=1 CountMax=1",
        ),
    ] {
        let mut events = Vec::new();
        scenario::parse(&mut p, &mut events, "EntityChoices", head);
        scenario::parse(
            &mut p,
            &mut events,
            "EntityChoices",
            "Entities[0]=[entityName=Fireball id=41 zone=SETASIDE zonePos=0 cardId=CS2_029 player=1]",
        );
        assert!(
            events.iter().any(|e| matches!(e,
                PowerEvent::Discover { choice_id, player_id: Some(1), .. } if *choice_id == id)),
            "{head}: {events:?}"
        );
    }
}

/// `Player=` 是裸数字时按 EntityID 解（与 PLAYSTATE 同口径）：实体 2 是 1 号玩家、
/// 实体 3 是 2 号玩家，GameEntity 与未知实体没有归属；不按 PlayerID 猜。
#[test]
fn numeric_choices_player_ref_is_an_entity_id() {
    use crate::test_support::scenario;
    for (reference, expected) in [("2", Some(1)), ("3", Some(2)), ("1", None), ("77", None)] {
        let mut p = scenario::effect_parser();
        let mut events = Vec::new();
        scenario::parse(
            &mut p,
            &mut events,
            "EntityChoices",
            &format!("id=5 Player={reference} TaskList=1 ChoiceType=GENERAL CountMin=1 CountMax=1"),
        );
        scenario::parse(
            &mut p,
            &mut events,
            "EntityChoices",
            "Entities[0]=[entityName=Fireball id=41 zone=SETASIDE zonePos=0 cardId=CS2_029 player=1]",
        );
        let player = events.iter().find_map(|e| match e {
            PowerEvent::Discover {
                choice_id: 5,
                player_id,
                ..
            } => Some(*player_id),
            _ => None,
        });
        assert_eq!(player, Some(expected), "Player={reference}: {events:?}");
    }
}

/// 没等到 BLOCK_END 的 PLAY（重置对局、块栈溢出驱逐）以「未知」封口，与「仍在进行」可区分。
#[test]
fn unsealed_plays_are_abandoned_on_reset_and_eviction() {
    use crate::events::{PlayResolution, PlayTargetObservation};
    use crate::test_support::scenario;
    fn open_play(p: &mut PowerLogParser) -> PlayTargetObservation {
        let events = run_lines(
            p,
            "@1 STEP=MAIN_READY
+30 CS2_029
:t=S
:p=1
:z=HAND
>PLAY 30 0
@30 z=PLAY
@30 z=GRAVEYARD",
        );
        let at = zone_at(&events, 30, "HAND", "PLAY").expect("打出的 Zone");
        let PowerEvent::Zone { block_ctx: ctx, .. } = &events[at] else {
            panic!("应是 Zone");
        };
        assert_eq!(ctx.play_target.resolution(), PlayResolution::Pending);
        ctx.play_target.clone()
    }
    let mut p = scenario::effect_parser();
    let observation = open_play(&mut p);
    p.reset();
    assert_eq!(observation.resolution(), PlayResolution::Abandoned);
    assert_eq!((observation.get(), observation.countered()), (None, false));

    let mut p = scenario::effect_parser();
    let observation = open_play(&mut p);
    run_lines(&mut p, &">POWER 1 0\n".repeat(super::MAX_PLAY_STACK - 1));
    assert_eq!(
        observation.resolution(),
        PlayResolution::Pending,
        "栈未满不驱逐"
    );
    run_lines(&mut p, ">POWER 1 0");
    assert_eq!(observation.resolution(), PlayResolution::Abandoned);
}

/// 检查点与解析器共享实体；之后的写入（标签、身份、来源、新实体）不得漏进快照。
#[test]
fn rewind_restores_entities_written_after_the_checkpoint() {
    use crate::test_support::scenario;
    let mut p = scenario::effect_parser();
    run_lines(
        &mut p,
        "+40 CARD_A
:t=M
:p=1
:z=HAND
+41
:p=2
:z=HAND",
    );
    let high_water = p.origin_entity_high_water;
    run_lines(
        &mut p,
        ">PLAY 40 0
@40 ZONE=PLAY
@40 ATK=7
@40 CREATOR=41
~41 CARD_B
:t=S
:p=2
:z=HAND
+42 TOKEN
:t=M
:p=1
:z=PLAY
.
>GAME_RESET 40 0
.",
    );
    let card = &p.entities[&40];
    assert_eq!(card.tags.get("ZONE").map(String::as_str), Some("HAND"));
    assert!(!card.tags.contains_key("ATK"));
    assert!(card.origin.creator.is_none());
    assert_eq!(p.card_id_of(41), "");
    assert!(!p.entities.contains_key(&42));
    assert_eq!(p.origin_entity_high_water, high_water);

    // 恢复后的表照常可写，且不再与已消费的检查点共享
    run_lines(&mut p, "@40 ZONE=PLAY");
    assert_eq!(p.tag_of(40, "ZONE"), Some("PLAY"));
}

fn zero_player_tags(events: &[PowerEvent]) -> Vec<(i64, &str)> {
    events
        .iter()
        .filter_map(|e| match e {
            PowerEvent::PlayerTag {
                player_id,
                tag,
                value: 0,
            } => Some((*player_id, tag.as_str())),
            _ => None,
        })
        .collect()
}

fn armor_tags(events: &[PowerEvent]) -> Vec<(i64, i64)> {
    events
        .iter()
        .filter_map(|e| match e {
            PowerEvent::EntityTag {
                entity_id,
                tag,
                value,
                ..
            } if tag == "ARMOR" => Some((*entity_id, *value)),
            _ => None,
        })
        .collect()
}

fn game_type(p: &mut PowerLogParser, game_type: &str) -> Vec<PowerEvent> {
    let mut events = Vec::new();
    crate::test_support::scenario::parse(p, &mut events, "Game", &format!("GameType={game_type}"));
    events
}

const HEROES: &str = "+66 HERO_A
:t=H
:p=1
:z=PLAY
:HEALTH=30
+67 HERO_B
:t=H
:p=2
:z=PLAY
:HEALTH=30
:ARMOR=5
.";

/// FULL_ENTITY / 玩家定义不打印 0 值标签。缺省的英雄护甲与玩家法力 / 法伤标签在
/// 排除战棋后补发 0；定义里带值或之后已写入的不补。
#[test]
fn live_definitions_publish_their_omitted_zero_tags() {
    use crate::test_support::scenario;
    let mut p = PowerLogParser::new();
    let mut events = scenario::header(&mut p);
    events.extend(run_lines(&mut p, HEROES));
    events.extend(run_lines(&mut p, "@3 TEMP_RESOURCES=1"));
    assert!(zero_player_tags(&events).is_empty(), "GameType 前不补");
    assert_eq!(armor_tags(&events), vec![(67, 5)]);

    let events = game_type(&mut p, "GT_RANKED");
    assert_eq!(
        zero_player_tags(&events),
        vec![
            (1, "RESOURCES"),
            (1, "TEMP_RESOURCES"),
            (1, "RESOURCES_USED"),
            (1, "OVERLOAD_LOCKED"),
            (1, "CURRENT_SPELLPOWER"),
            (1, "SPELLPOWER_DOUBLE"),
            (2, "RESOURCES"),
            (2, "RESOURCES_USED"),
            (2, "OVERLOAD_LOCKED"),
            (2, "CURRENT_SPELLPOWER"),
            (2, "SPELLPOWER_DOUBLE"),
        ]
    );
    assert_eq!(armor_tags(&events), vec![(66, 0)]);

    // GameType 已知后的实时定义当场补
    let events = run_lines(&mut p, "+70 HERO_C\n:t=H\n:p=1\n:z=PLAY\n.");
    assert_eq!(armor_tags(&events), vec![(70, 0)]);
}

/// 玩家的法伤翻倍层数原样转发：真实夹具里装备圣杖埃提耶什 `TIME_890t` 时置 1、之后回 0，
/// 现场开局补的 0 在最前；牌自身定义里的同名标签不算。
#[test]
fn spell_power_doubling_follows_the_player_tag() {
    const DOUBLE: &str =
        include_str!("../../tests/fixtures/power-log/spellpower-double-2026-11-05.log");
    let lines: Vec<&str> = DOUBLE.lines().collect();
    for chunk in [1, usize::MAX] {
        let mut p = PowerLogParser::new();
        let mut events = Vec::new();
        for batch in lines.chunks(chunk) {
            for line in batch {
                p.handle_line_into(line, &mut events);
            }
        }
        let layers = |pid: i64| -> Vec<i64> {
            events
                .iter()
                .filter_map(|e| match e {
                    PowerEvent::PlayerTag {
                        player_id,
                        tag,
                        value,
                    } if *player_id == pid && tag == "SPELLPOWER_DOUBLE" => Some(*value),
                    _ => None,
                })
                .collect()
        };
        assert_eq!(
            (layers(1), layers(2)),
            (vec![0], vec![0, 1, 0]),
            "chunk {chunk}"
        );
    }
}

/// 合成行脚本按逐行与整批两种喂法各跑一遍（各自新开解析器），返回两份事件流。
fn run_both_ways(script: &str) -> [Vec<PowerEvent>; 2] {
    run_both_ways_in(None, script)
}

/// 同 [`run_both_ways`]；给出 `game_type` 时先喂一行 `GameType`。
fn run_both_ways_in(game_type: Option<&str>, script: &str) -> [Vec<PowerEvent>; 2] {
    use crate::test_support::scenario;
    let lines: Vec<String> = script.lines().map(scenario::expand).collect();
    [1, usize::MAX].map(|chunk| {
        let mut p = scenario::effect_parser();
        let mut events = Vec::new();
        if let Some(game_type) = game_type {
            let line = format!("GameType={game_type}");
            scenario::parse(&mut p, &mut events, "Game", &line);
        }
        for batch in lines.chunks(chunk) {
            for line in batch {
                scenario::parse(&mut p, &mut events, "Power", line);
            }
        }
        events
    })
}

fn player_tags<'a>(events: &'a [PowerEvent], tags: &[&str]) -> Vec<(i64, &'a str, i64)> {
    events
        .iter()
        .filter_map(|e| match e {
            PowerEvent::PlayerTag {
                player_id,
                tag,
                value,
            } if tags.contains(&tag.as_str()) => Some((*player_id, tag.as_str(), *value)),
            _ => None,
        })
        .collect()
}

/// Q17：4283 / 4629 按挂载实体的 CONTROLLER 记到玩家名下，只发正值；定义块里的值收尾才发，
/// 同一定义里后写的覆盖先写的。
#[test]
fn controller_counters_forward_positive_values_to_the_controller() {
    const SCRIPT: &str = "+100 CARD_A
:t=M
:4283=2
:4629=1
:4283=3
:p=2
:z=PLAY
@100 4283=0
@100 4629=-1
@100 4283=x
@100 EXTRA_ANIMAL_COMPANION=4
@100 LEYLINE_EXTRA_TRIGGER=5";
    for (mode, events) in run_both_ways(SCRIPT).iter().enumerate() {
        assert_eq!(
            player_tags(events, &["LEYLINE_EXTRA_TRIGGER", "EXTRA_ANIMAL_COMPANION"]),
            [
                (2, "EXTRA_ANIMAL_COMPANION", 1),
                (2, "LEYLINE_EXTRA_TRIGGER", 3),
                (2, "EXTRA_ANIMAL_COMPANION", 4),
                (2, "LEYLINE_EXTRA_TRIGGER", 5),
            ],
            "mode {mode}"
        );
    }
}

/// Q17：3559 玩家实体优先、CONTROLLER 兜底；0 照发，负值与畸形值不发。
#[test]
fn asteroid_extra_damage_forwards_non_negative_values() {
    const SCRIPT: &str = "@2 3559=0
@2 3559=2
@2 3559=-1
@2 3559=x
+100 CARD_A
:t=M
:p=2
:z=PLAY
@100 ASTEROID_EXTRA_DAMAGE=1";
    for (mode, events) in run_both_ways(SCRIPT).iter().enumerate() {
        assert_eq!(
            player_tags(events, &["ASTEROID_EXTRA_DAMAGE"]),
            [
                (1, "ASTEROID_EXTRA_DAMAGE", 0),
                (1, "ASTEROID_EXTRA_DAMAGE", 2),
                (2, "ASTEROID_EXTRA_DAMAGE", 1),
            ],
            "mode {mode}"
        );
    }
}

/// Q17：4830–4832 归一成 `HIDDEN_SCRIPT_DATA_4..6` 原样转发（定义块内也发）；畸形值不发。
#[test]
fn hidden_script_data_forwards_as_entity_tags() {
    const SCRIPT: &str = "+100 CARD_A
:t=M
:p=1
:z=PLAY
:4830=3
@100 4831=7
@100 HIDDEN_SCRIPT_DATA_6=-2
@100 4830=bad";
    for (mode, events) in run_both_ways(SCRIPT).iter().enumerate() {
        let hidden: Vec<(i64, &str, i64)> = events
            .iter()
            .filter_map(|e| match e {
                PowerEvent::EntityTag {
                    entity_id,
                    tag,
                    value,
                    ..
                } if tag.starts_with("HIDDEN_SCRIPT_DATA_") => {
                    Some((*entity_id, tag.as_str(), *value))
                }
                _ => None,
            })
            .collect();
        assert_eq!(
            hidden,
            [
                (100, "HIDDEN_SCRIPT_DATA_4", 3),
                (100, "HIDDEN_SCRIPT_DATA_5", 7),
                (100, "HIDDEN_SCRIPT_DATA_6", -2),
            ],
            "mode {mode}"
        );
    }
}

/// Q17：真实夹具里英雄技能（变形）付了费不发实付；随后对手打出英雄牌（AV_205，5 费）发 5。
#[test]
fn play_mana_spent_skips_hero_powers_in_a_real_log() {
    const LOG: &str = include_str!("../../tests/fixtures/power-log/armor-absorb-2026-11-01.log");
    let lines: Vec<&str> = LOG.lines().collect();
    for chunk in [1, usize::MAX] {
        let mut p = PowerLogParser::new();
        let mut events = Vec::new();
        for batch in lines.chunks(chunk) {
            for line in batch {
                p.handle_line_into(line, &mut events);
            }
        }
        assert_eq!(
            player_tags(
                &events,
                &[
                    crate::events::PLAY_MANA_SPENT_TAG,
                    crate::events::MINION_MANA_SPENT_TAG
                ]
            ),
            [(2, crate::events::PLAY_MANA_SPENT_TAG, 5)],
            "chunk {chunk}"
        );
    }
}

/// Q17：被奥秘反制的打出照样发实付，排在推迟发出的入场之后。
#[test]
fn play_mana_spent_is_published_for_countered_plays() {
    use crate::events::{PlayResolution, PlayTarget, PLAY_MANA_SPENT_TAG};
    const SCRIPT: &str = "@1 STEP=MAIN_READY
+40 CS2_029
:t=S
:p=1
:z=HAND
+66 EX1_287
:t=S
:p=2
:z=SECRET
@2 NUM_RESOURCES_SPENT_THIS_GAME=3
>PLAY 40 0
@2 NUM_RESOURCES_SPENT_THIS_GAME=7
@40 z=PLAY
>TRIGGER 66 0
@40 CANT_PLAY=1
.
.";
    for (mode, events) in run_both_ways(SCRIPT).iter().enumerate() {
        let zone = events
            .iter()
            .position(|e| matches!(e, PowerEvent::Zone { entity_id: 40, to, .. } if to == "PLAY"))
            .expect("入场");
        let PowerEvent::Zone { block_ctx: ctx, .. } = &events[zone] else {
            panic!("应是入场 Zone");
        };
        assert_eq!(
            ctx.play_target.resolution(),
            PlayResolution::Sealed {
                target: PlayTarget::NoTarget,
                countered: true
            },
            "mode {mode}"
        );
        let spent = events
            .iter()
            .position(
                |e| matches!(e, PowerEvent::PlayerTag { tag, .. } if tag == PLAY_MANA_SPENT_TAG),
            )
            .expect("实付");
        assert!(zone < spent, "mode {mode}");
        assert_eq!(
            player_tags(events, &[PLAY_MANA_SPENT_TAG]),
            [(1, PLAY_MANA_SPENT_TAG, 4)],
            "mode {mode}"
        );
    }
}

/// Q17：战棋不发实付——买随从、升级酒馆被打出的是操作实体，不是牌；同一段脚本在构筑里照发。
#[test]
fn play_mana_spent_is_not_published_in_battlegrounds() {
    use crate::events::PLAY_MANA_SPENT_TAG;
    use crate::test_support::scenario;
    const SCRIPT: &str = "@1 STEP=MAIN_READY
+40 TB_BaconShop_DragBuy
:t=MOVE_MINION_HOVER_TARGET
:p=1
:z=HAND
@2 NUM_RESOURCES_SPENT_THIS_GAME=3
>PLAY 40 0
@2 NUM_RESOURCES_SPENT_THIS_GAME=5
.";
    let spent_in = |game_type: &str| {
        let mut p = PowerLogParser::new();
        let mut events = scenario::header(&mut p);
        scenario::parse(
            &mut p,
            &mut events,
            "Game",
            &format!("GameType={game_type}"),
        );
        events.extend(run_lines(&mut p, SCRIPT));
        player_tags(&events, &[PLAY_MANA_SPENT_TAG])
            .into_iter()
            .map(|(player_id, _, value)| (player_id, value))
            .collect::<Vec<_>>()
    };
    assert_eq!(spent_in("GT_RANKED"), [(1, 2)], "构筑照发");
    assert_eq!(
        spent_in("GT_BATTLEGROUNDS"),
        Vec::<(i64, i64)>::new(),
        "战棋不发"
    );
}

/// 每条 Zone 事件的（实体、卡号、从、到、块上下文里的打出实付），按发出顺序。
fn zone_payments(events: &[PowerEvent]) -> Vec<(i64, &str, &str, &str, Option<i64>)> {
    events
        .iter()
        .filter_map(|e| match e {
            PowerEvent::Zone {
                entity_id,
                card_id,
                from,
                to,
                block_ctx,
                ..
            } => Some((
                *entity_id,
                card_id.as_str(),
                from.as_str(),
                to.as_str(),
                block_ctx.play_payment,
            )),
            _ => None,
        })
        .collect()
}

/// 实付随打出的牌自己的区移动走：真实夹具里英雄技能（变形）付了费但自己的 PLAY 块里没有它的
/// 区移动，块里生成的附魔的移动不带实付；对手随后打出英雄牌 AV_205（5 费）的入场带 `Some(5)`，
/// 整局只有这一条带值（夹具从局中截起，这张牌最后已知的区是 DECK，入场记作 DECK→PLAY），
/// 同块里被换下的旧英雄技能的移动带 `None`；己方零费打出的致聋术（JAM_022，块里没有资源增量）
/// 入场带 `None`。
#[test]
fn play_payment_rides_only_the_played_cards_own_zone_move_in_a_real_log() {
    const LOG: &str = include_str!("../../tests/fixtures/power-log/armor-absorb-2026-11-01.log");
    let lines: Vec<&str> = LOG.lines().collect();
    for chunk in [1, usize::MAX] {
        let mut p = PowerLogParser::new();
        let mut events = Vec::new();
        for batch in lines.chunks(chunk) {
            for line in batch {
                p.handle_line_into(line, &mut events);
            }
        }
        let zones = zone_payments(&events);
        let paid: Vec<_> = zones
            .iter()
            .filter(|(.., payment)| payment.is_some())
            .copied()
            .collect();
        assert_eq!(
            paid,
            [(77, "AV_205", "DECK", "PLAY", Some(5))],
            "chunk {chunk}"
        );
        let hero_power: Vec<_> = zones
            .iter()
            .filter(|(id, ..)| *id == 94)
            .map(|(_, card_id, from, to, payment)| (*card_id, *from, *to, *payment))
            .collect();
        assert_eq!(
            hero_power,
            [
                ("CS2_017_HS2", "CREATED", "PLAY", None),
                ("CS2_017_HS2", "PLAY", "SETASIDE", None),
            ],
            "英雄技能只有开局快照的入场与被英雄牌换下（发生在 AV_205 的 PLAY 块里）两次移动，\
                 自己的 PLAY 块里没有区移动 chunk {chunk}"
        );
        let hero_power_enchant: Vec<_> = zones
            .iter()
            .filter(|(id, ..)| *id == 125)
            .map(|(_, card_id, from, to, payment)| (*card_id, *from, *to, *payment))
            .collect();
        assert_eq!(
            hero_power_enchant,
            [
                ("", "CREATED", "SETASIDE", None),
                ("CS2_017o", "SETASIDE", "PLAY", None),
            ],
            "chunk {chunk}"
        );
        assert_eq!(
            zone_ctx(&events, 15, "PLAY").play_payment,
            None,
            "chunk {chunk}"
        );
    }
}

/// 实付只挂在打出的实体自己的移动上：2 费法术的入场与同块里随后的 PLAY→GRAVEYARD 都带 `Some(2)`
/// （入场因再次移区而提前发出，值是观察到入场那一刻的累计）；它 POWER 子块里生成的衍生物带
/// `None`；块里没有资源增量的零费打出带 `None`，也不发实付标签。
#[test]
fn play_payment_follows_only_the_played_entity_inside_its_own_block() {
    use crate::events::PLAY_MANA_SPENT_TAG;
    const SCRIPT: &str = "@1 STEP=MAIN_READY
+40 CS2_029
:t=S
:p=1
:z=HAND
+50 CS2_029
:t=S
:p=1
:z=HAND
@2 NUM_RESOURCES_SPENT_THIS_GAME=3
>PLAY 40 0
@2 NUM_RESOURCES_SPENT_THIS_GAME=5
@40 z=PLAY
>POWER 40 0
+41 CS2_029t
:t=M
:p=1
:z=PLAY
.
@40 z=GRAVEYARD
.
>PLAY 50 0
@50 z=PLAY
@50 z=GRAVEYARD
.";
    for (mode, events) in run_both_ways(SCRIPT).iter().enumerate() {
        assert_eq!(
            zone_payments(events),
            [
                (40, "CS2_029", "CREATED", "HAND", None),
                (50, "CS2_029", "CREATED", "HAND", None),
                (41, "CS2_029t", "CREATED", "PLAY", None),
                (40, "CS2_029", "HAND", "PLAY", Some(2)),
                (40, "CS2_029", "PLAY", "GRAVEYARD", Some(2)),
                (50, "CS2_029", "HAND", "PLAY", None),
                (50, "CS2_029", "PLAY", "GRAVEYARD", None),
            ],
            "mode {mode}"
        );
        assert_eq!(
            player_tags(events, &[PLAY_MANA_SPENT_TAG]),
            [(1, PLAY_MANA_SPENT_TAG, 2)],
            "mode {mode}"
        );
    }
}

/// 被奥秘反制的打出照样带实付：法术反制先于推迟发出的入场触发，入场仍带 `Some(4)`，
/// 且目标观测已封口为被反制。
#[test]
fn play_payment_is_kept_for_countered_plays() {
    use crate::events::{PlayResolution, PlayTarget};
    const SCRIPT: &str = "@1 STEP=MAIN_READY
+40 CS2_029
:t=S
:p=1
:z=HAND
+66 EX1_287
:t=S
:p=2
:z=SECRET
@2 NUM_RESOURCES_SPENT_THIS_GAME=3
>PLAY 40 0
@2 NUM_RESOURCES_SPENT_THIS_GAME=7
@40 z=PLAY
>TRIGGER 66 0
@40 CANT_PLAY=1
.
.";
    for (mode, events) in run_both_ways(SCRIPT).iter().enumerate() {
        let ctx = zone_ctx(events, 40, "PLAY");
        assert_eq!(ctx.play_payment, Some(4), "mode {mode}");
        assert_eq!(
            ctx.play_target.resolution(),
            PlayResolution::Sealed {
                target: PlayTarget::NoTarget,
                countered: true
            },
            "mode {mode}"
        );
    }
}

/// 战棋不带实付：同一段脚本在构筑里入场带 `Some(3)`，在战棋里恒 `None`。
#[test]
fn play_payment_is_not_carried_in_battlegrounds() {
    const SCRIPT: &str = "@1 STEP=MAIN_READY
+40 BGS_001
:t=M
:p=1
:z=HAND
@2 NUM_RESOURCES_SPENT_THIS_GAME=3
>PLAY 40 0
@2 NUM_RESOURCES_SPENT_THIS_GAME=6
@40 z=PLAY
.";
    for (game_type, expected) in [("GT_RANKED", Some(3)), ("GT_BATTLEGROUNDS", None)] {
        for (mode, events) in run_both_ways_in(Some(game_type), SCRIPT).iter().enumerate() {
            assert_eq!(
                zone_ctx(events, 40, "PLAY").play_payment,
                expected,
                "{game_type} mode {mode}"
            );
        }
    }
}

/// `card-support-questions.md` Q8 五个实体标签的 entityTag 事件，按发出顺序。
fn constructed_entity_tags(events: &[PowerEvent]) -> Vec<PowerEvent> {
    events
        .iter()
        .filter(|e| {
            matches!(e, PowerEvent::EntityTag { tag, .. } if matches!(
                tag.as_str(),
                "HAS_BEEN_REBORN"
                    | "IS_NIGHTMARE_BONUS"
                    | "TAG_SCRIPT_DATA_NUM_6"
                    | "LAUNCHPAD"
                    | "PARENT_CARD"
            ))
        })
        .cloned()
        .collect()
}

/// entityTag 的期望值：`card_type` / `zone` 是发出那一刻实体的类型与区。
fn entity_tag(
    entity_id: i64,
    controller: i64,
    card_id: &str,
    tag: &str,
    value: i64,
    card_type: &str,
    zone: &str,
) -> PowerEvent {
    PowerEvent::EntityTag {
        pending_one_mana_cancelled: false,
        pending_two_mana_cancelled: false,
        cached_cost: false,
        whispers_cost_blocks: Vec::new(),
        entity_id,
        controller,
        card_id: card_id.to_owned(),
        tag: tag.to_owned(),
        value,
        card_type: Some(card_type.to_owned()),
        zone: Some(zone.to_owned()),
    }
}

/// `card-support-questions.md` Q8：五个实体标签名字与数值写法都认、统一成名字转发；
/// `HAS_BEEN_REBORN` / `IS_NIGHTMARE_BONUS` 只发正值，其余三个 0 与负值照发，读不成整数的都不发。
#[test]
fn constructed_entity_tags_forward_by_name_with_their_value_rules() {
    for (name, number, positive_only) in [
        ("HAS_BEEN_REBORN", "1336", true),
        ("IS_NIGHTMARE_BONUS", "3567", true),
        ("TAG_SCRIPT_DATA_NUM_6", "2921", false),
        ("LAUNCHPAD", "3563", false),
        ("PARENT_CARD", "316", false),
    ] {
        let script = format!(
            "+100 CARD_A\n:t=M\n:p=2\n:z=PLAY\n@100 {name}=1\n@100 {number}=2\n@100 {number}=0\n\
                 @100 {name}=-1\n@100 {number}=x\n@100 {name}=3x"
        );
        let values: &[i64] = if positive_only {
            &[1, 2]
        } else {
            &[1, 2, 0, -1]
        };
        let expected: Vec<PowerEvent> = values
            .iter()
            .map(|v| entity_tag(100, 2, "CARD_A", name, *v, "MINION", "PLAY"))
            .collect();
        for (mode, events) in run_both_ways(&script).iter().enumerate() {
            assert_eq!(
                constructed_entity_tags(events),
                expected,
                "{name} mode {mode}"
            );
        }
    }
}

/// `card-support-questions.md` Q8：`FULL_ENTITY` / `SHOW_ENTITY` / `CHANGE_ENTITY` 里的值等定义收尾再发，
/// 带收尾时的控制者、卡牌、类型与区；同一定义里后写的覆盖先写的，只发正值的 0 照样不发。
#[test]
fn constructed_entity_tags_in_definitions_wait_for_the_close() {
    const SCRIPT: &str = "+100 CARD_A
:1336=1
:316=90
:PARENT_CARD=91
:t=M
:p=2
:z=PLAY
+101
:p=1
:z=DECK
~101 STARSHIP
:3563=1
:t=M
:z=HAND
+102 SPELL_A
:t=S
:p=1
:z=HAND
!102 SPELL_B
:IS_NIGHTMARE_BONUS=1
:2921=0
:HAS_BEEN_REBORN=0
:z=SETASIDE
@1 TURN=2";
    let card = |tag, value| entity_tag(100, 2, "CARD_A", tag, value, "MINION", "PLAY");
    let starship = |tag, value| entity_tag(101, 1, "STARSHIP", tag, value, "MINION", "HAND");
    let spell = |tag, value| entity_tag(102, 1, "SPELL_B", tag, value, "SPELL", "SETASIDE");
    let expected = [
        card("HAS_BEEN_REBORN", 1),
        card("PARENT_CARD", 91),
        starship("LAUNCHPAD", 1),
        spell("IS_NIGHTMARE_BONUS", 1),
        spell("TAG_SCRIPT_DATA_NUM_6", 0),
    ];
    for (mode, events) in run_both_ways(SCRIPT).iter().enumerate() {
        assert_eq!(constructed_entity_tags(events), expected, "mode {mode}");
    }
}

/// `card-support-questions.md` Q8：重连快照里的定义照样发。
#[test]
fn constructed_entity_tags_publish_from_a_reconnect_snapshot() {
    const SCRIPT: &str = "CREATE_GAME
GameEntity EntityID=1
:CARDTYPE=GAME
:STEP=MAIN_ACTION
Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]
:CARDTYPE=PLAYER
Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]
:CARDTYPE=PLAYER
+100 CARD_A
:t=M
:p=2
:z=PLAY
:HAS_BEEN_REBORN=1
:LAUNCHPAD=1
@1 TURN=5";
    let expected = [
        entity_tag(100, 2, "CARD_A", "HAS_BEEN_REBORN", 1, "MINION", "PLAY"),
        entity_tag(100, 2, "CARD_A", "LAUNCHPAD", 1, "MINION", "PLAY"),
    ];
    for (mode, events) in run_both_ways(SCRIPT).iter().enumerate() {
        assert!(
            events.iter().any(|e| matches!(
                e,
                PowerEvent::GameStart {
                    reconnect: Some(true),
                    ..
                }
            )),
            "mode {mode}"
        );
        assert_eq!(constructed_entity_tags(events), expected, "mode {mode}");
    }
}

/// `card-support-questions.md` Q8：战棋不发；同一段脚本（定义块里的值与独立 TAG_CHANGE）在构筑里照发。
#[test]
fn constructed_entity_tags_are_not_published_in_battlegrounds() {
    const SCRIPT: &str = "+100 CARD_A
:t=M
:p=1
:z=PLAY
:HAS_BEEN_REBORN=1
:3563=1
@100 IS_NIGHTMARE_BONUS=1
@100 2921=7
@100 PARENT_CARD=90";
    let published = |game_type: &str| {
        run_both_ways_in(Some(game_type), SCRIPT).map(|events| constructed_entity_tags(&events))
    };
    let ranked: Vec<PowerEvent> = [
        ("HAS_BEEN_REBORN", 1),
        ("LAUNCHPAD", 1),
        ("IS_NIGHTMARE_BONUS", 1),
        ("TAG_SCRIPT_DATA_NUM_6", 7),
        ("PARENT_CARD", 90),
    ]
    .into_iter()
    .map(|(tag, value)| entity_tag(100, 1, "CARD_A", tag, value, "MINION", "PLAY"))
    .collect();
    assert_eq!(published("GT_RANKED"), [ranked.clone(), ranked], "构筑照发");
    assert_eq!(
        published("GT_BATTLEGROUNDS"),
        [Vec::<PowerEvent>::new(), Vec::new()],
        "战棋不发"
    );
}

/// 任一回溯来源之后的定义不再按“缺席 ⇒ 0”补零。
#[test]
fn definitions_after_a_rewind_keep_omitted_tags_unknown() {
    use crate::test_support::scenario;
    for rewind in ["RESET_GAME", ">GAME_RESET 1 0\n.", "@1 USED_REWIND=1"] {
        let mut p = PowerLogParser::new();
        scenario::header(&mut p);
        run_lines(&mut p, HEROES);
        game_type(&mut p, "GT_RANKED");
        let events = run_lines(
            &mut p,
            &format!("{rewind}\n+70 HERO_C\n:t=H\n:p=1\n:z=PLAY\n."),
        );
        assert!(
            events
                .iter()
                .any(|e| matches!(e, PowerEvent::Rewind { .. })),
            "{rewind}"
        );
        assert!(armor_tags(&events).is_empty(), "{rewind}");
    }
}

#[test]
fn omitted_zero_tags_reach_the_tracker_as_known_values() {
    use crate::test_support::scenario::{self, run, send};
    let mut p = scenario::effect_parser();
    let mut t = scenario::started(vec![]);
    send!(t; &run_lines(&mut p, HEROES));
    send!(t; &game_type(&mut p, "GT_RANKED"));
    let hero = &t.cs.hero_vitals[&1];
    assert_eq!((hero.armor, hero.armor_known), (0, true));
    assert_eq!(t.cs.hero_vitals[&2].armor, 5);
    // OVERLOAD_LOCKED 走规则表的玩家计数登记，空规则的测试 tracker 不收；金标 VM 覆盖
    for pid in [1, 2] {
        assert_eq!(t.cs.mana.get(&pid), Some(&0));
        assert_eq!(t.cs.temp_mana.get(&pid), Some(&0));
        assert_eq!(t.cs.mana_used.get(&pid), Some(&0));
    }
    run!(p, t, 1; "@66 ARMOR=3");
    assert_eq!(t.cs.hero_vitals[&1].armor, 3);
}

#[test]
fn battlegrounds_definitions_keep_zero_tags_unknown() {
    use crate::test_support::scenario;
    let mut p = PowerLogParser::new();
    let mut events = scenario::header(&mut p);
    events.extend(run_lines(&mut p, HEROES));
    events.extend(game_type(&mut p, "GT_BATTLEGROUNDS"));
    events.extend(run_lines(&mut p, "+70 HERO_C\n:t=H\n:p=1\n:z=PLAY\n."));
    assert!(zero_player_tags(&events).is_empty());
    assert!(!armor_tags(&events).iter().any(|&(_, armor)| armor == 0));
}

/// 重连 / 中途接入的局不补 0：快照只是当前状态的转储，未验证其省略口径；
/// 没看到现场开局，快照结束后的定义也保持未知。
#[test]
fn snapshot_definitions_keep_zero_tags_unknown() {
    let reconnect = "CREATE_GAME
GameEntity EntityID=1
    tag=CARDTYPE value=GAME
    tag=STEP value=MAIN_ACTION
Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]
    tag=CARDTYPE value=PLAYER
Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]
    tag=CARDTYPE value=PLAYER";
    let synthesized = "GameEntity EntityID=1
    tag=CARDTYPE value=GAME
    tag=STEP value=MAIN_ACTION";
    for head in [reconnect, synthesized] {
        let mut p = PowerLogParser::new();
        let mut events = run_lines(&mut p, head);
        assert!(p.synthesized_snapshot_active);
        events.extend(run_lines(&mut p, HEROES));
        events.extend(game_type(&mut p, "GT_RANKED"));
        assert!(zero_player_tags(&events).is_empty());
        assert_eq!(armor_tags(&events), vec![(67, 5)]);

        let events = run_lines(
            &mut p,
            ">TRIGGER 1 0\n.\n+70 HERO_C\n:t=H\n:p=1\n:z=PLAY\n.",
        );
        assert!(armor_tags(&events).is_empty());
    }
}

/// R20 / D4：漏块尾的 TRIGGER 里嵌套的 PLAY 被栈上限挤掉时，挂起的入场仍要发出，
/// 且带着 being_played 与按未知封口的目标句柄；否则 tracker 完全察觉不到这次打出。
#[test]
fn evicted_nested_play_still_publishes_its_entry() {
    use crate::events::PlayResolution;
    use crate::test_support::scenario;
    let mut p = scenario::effect_parser();
    run_lines(&mut p, "+90 MINION_X\n:t=M\n:p=1\n:z=HAND");
    let text = format!(
        ">TRIGGER 1 0\n>PLAY 90 0\n@90 z=PLAY\n{}",
        ">POWER 1 0\n".repeat(64)
    );
    let events = run_lines(&mut p, &text);
    let at = zone_at(&events, 90, "HAND", "PLAY").expect("被挤掉的 PLAY 仍发出入场");
    let PowerEvent::Zone {
        being_played,
        block_ctx: ctx,
        ..
    } = &events[at]
    else {
        panic!("应是入场 Zone");
    };
    assert!(*being_played);
    assert_eq!(ctx.play_target.resolution(), PlayResolution::Abandoned);
    assert!(p.pending_play_zones.is_empty());
}

#[test]
fn pending_play_queue_overflow_publishes_the_oldest_entry() {
    use super::{PendingPlayZone, MAX_PLAY_STACK};
    use crate::test_support::scenario;
    let mut p = scenario::effect_parser();
    run_lines(
        &mut p,
        "+90 MINION_X\n:t=M\n:p=1\n:z=HAND\n+91 MINION_Y\n:t=M\n:p=1\n:z=HAND",
    );
    let oldest = PendingPlayZone {
        entity_id: 90,
        block_seq: -1,
        from: "HAND".to_owned(),
        to: "PLAY".to_owned(),
        from_controller: Some(1),
        cost: None,
        secret_triggered_in_play: false,
        reveal: false,
        observed: p.zone_observation(90),
    };
    p.pending_play_zones = (0..MAX_PLAY_STACK)
        .map(|i| PendingPlayZone {
            entity_id: if i == 0 { 90 } else { -1 },
            ..oldest.clone()
        })
        .collect();
    let events = run_lines(&mut p, ">PLAY 91 0\n@91 z=PLAY");
    assert!(zone_at(&events, 90, "HAND", "PLAY").is_some(), "{events:?}");
    assert_eq!(p.pending_play_zones.len(), MAX_PLAY_STACK);
    assert_eq!(p.pending_play_zones.last().map(|z| z.entity_id), Some(91));
}

fn secret_roots(events: &[PowerEvent]) -> Vec<(i64, i64)> {
    events
        .iter()
        .filter_map(|e| match e {
            PowerEvent::SecretTriggered {
                block_seq,
                root_block_seq,
                ..
            } => Some((*block_seq, *root_block_seq)),
            _ => None,
        })
        .collect()
}

/// 奥秘触发带根块序号，与 ActionCheckpoint 同一编号。
#[test]
fn secret_trigger_reports_its_root_block() {
    use crate::test_support::scenario;
    let mut p = scenario::effect_parser();
    run_lines(
        &mut p,
        "+50 EX1_287\n:t=S\n:p=1\n:z=SECRET\n+51 EX1_610\n:t=S\n:p=1\n:z=SECRET\n\
             +52 EX1_611\n:t=S\n:p=1\n:z=SECRET\n+44\n:p=2\n:z=HAND\n+60 ATTACKER\n:t=M\n:p=2\n:z=PLAY",
    );
    // 法术自己的 PLAY 块里
    let events = run_lines(
        &mut p,
        ">PLAY 44 0\n~44 BOLT\n:t=S\n:p=2\n:z=PLAY\n>TRIGGER 50 0 SECRET\n.\n.",
    );
    let checkpoint = events
        .iter()
        .find_map(|e| match e {
            PowerEvent::ActionCheckpoint {
                entity_id: 44,
                block_seq,
                ..
            } => Some(*block_seq),
            _ => None,
        })
        .expect("顶层 PLAY 打检查点");
    assert_eq!(secret_roots(&events), vec![(checkpoint + 1, checkpoint)]);
    // 根级 TRIGGER：根就是触发块自己
    let events = run_lines(&mut p, ">TRIGGER 51 0 SECRET\n.");
    let [(seq, root)] = secret_roots(&events)[..] else {
        panic!("{events:?}");
    };
    assert_eq!(root, seq);
    // 攻击块里：根是 ATTACK
    let events = run_lines(&mut p, ">ATTACK 60 2\n>TRIGGER 52 0 SECRET\n.\n.");
    assert_eq!(secret_roots(&events), vec![(seq + 2, seq + 1)]);
}

/// 实体引用剥 `Entity=` 前缀与参考正则 `^Entity=` 替换结果相同（只剥开头一次、大小写敏感）。
#[test]
fn entity_prefix_strip_matches_the_regex_oracle() {
    for s in [
        "",
        "Entity",
        "Entity=",
        "Entity==1",
        "Entity=42",
        "Entity=Entity=42",
        " Entity=42",
        "\u{feff}Entity=42",
        "entity=42",
        "ENTITY=42",
        "xEntity=42",
        "Entity=\t42",
        "Entity=中文",
        "Entity=[entityName=X id=4 zone=HAND zonePos=1 cardId=CS2_029 player=1]",
        "[entityName=X id=4 zone=HAND zonePos=1 cardId=CS2_029 player=1]",
    ] {
        assert_eq!(
            super::strip_entity_prefix(s),
            super::RE_ENTITY_PREFIX.replace(s, ""),
            "{s:?}"
        );
    }
}

/// 动作检查点与解析器共享实体：重复写同值（含不记来源事实的标签）不复制共享的实体，写入新值才复制。
#[test]
fn repeated_values_keep_entities_shared_with_the_checkpoint() {
    use crate::test_support::scenario;
    let shared = |p: &PowerLogParser, id: i64| std::sync::Arc::strong_count(&p.entities[&id]) > 1;
    let mut p = scenario::effect_parser();
    run_lines(
        &mut p,
        "+40 CARD_A\n:t=M\n:p=1\n:z=HAND\n:ATK=2\n+41\n:p=2\n:z=HAND\n@1 TURN=2\n>PLAY 40 0",
    );
    assert!(shared(&p, 40) && shared(&p, 41), "打出前打了检查点");
    run_lines(&mut p, "@41 ZONE=HAND\n@41 CONTROLLER=2\n@40 ATK=2");
    assert!(shared(&p, 40) && shared(&p, 41));
    run_lines(&mut p, "@41 COST=3");
    assert!(!shared(&p, 41), "写入新值时复制");
}

/// 来源事实标签（CREATOR / FORGED）写同值不复制共享的实体，写入新值才复制。
#[test]
fn repeated_origin_tags_keep_entities_shared_with_the_checkpoint() {
    use crate::test_support::scenario;
    let shared = |p: &PowerLogParser, id: i64| std::sync::Arc::strong_count(&p.entities[&id]) > 1;
    let mut p = scenario::effect_parser();
    run_lines(
        &mut p,
        "+50 CARD_A\n:t=M\n:p=1\n:z=PLAY\n+40 CARD_B\n:t=M\n:p=1\n:z=HAND\n:CREATOR=50\n:FORGED=1\n\
             @1 TURN=2\n>PLAY 40 0",
    );
    assert!(shared(&p, 40), "打出前打了检查点");
    run_lines(&mut p, "@40 CREATOR=50\n@40 FORGED=1");
    assert!(shared(&p, 40));
    run_lines(&mut p, "@40 FORGED=0");
    assert!(!shared(&p, 40), "写入新值时复制");
    assert_eq!(p.entities[&40].origin.forged, Some(false));
}

/// counts：玩家键在前（没有牌记 0），非玩家控制者按出现顺序追加；值没变不重发。
#[test]
fn counts_list_players_first_and_skip_unchanged_values() {
    use crate::test_support::scenario;
    let counts = |events: &[PowerEvent]| -> Vec<String> {
        events
            .iter()
            .filter(|e| matches!(e, PowerEvent::Counts { .. }))
            .map(|e| serde_json::to_string(e).expect("序列化"))
            .collect()
    };
    let mut p = scenario::effect_parser();
    let events = run_lines(
        &mut p,
        "+40\n:p=2\n:z=HAND\n+41\n:p=7\n:z=DECK\n+42\n:p=7\n:z=HAND\n@1 TURN=2",
    );
    assert_eq!(
        counts(&events),
        [
            r#"{"type":"counts","hand":{"1":0,"2":1},"deck":{"1":0,"2":0}}"#,
            r#"{"type":"counts","hand":{"1":0,"2":1},"deck":{"1":0,"2":0,"7":1}}"#,
            r#"{"type":"counts","hand":{"1":0,"2":1,"7":1},"deck":{"1":0,"2":0,"7":1}}"#,
        ]
    );
    let events = run_lines(&mut p, "@40 ZONE=HAND\n+43\n:p=1\n:z=PLAY\n@43 z=GRAVEYARD");
    assert!(counts(&events).is_empty(), "{events:?}");
}

/// 写入前的旧值：重复写同值不发区移动、换控、创建者与回溯事件；值变了才发。
#[test]
fn repeated_tag_values_publish_nothing() {
    use crate::test_support::scenario;
    let mut p = scenario::effect_parser();
    run_lines(
        &mut p,
        "+40 CARD_A\n:t=M\n:p=1\n:z=HAND\n:CREATOR_DBID=5\n@2 USED_REWIND=1",
    );
    let repeated = run_lines(
        &mut p,
        "@40 ZONE=HAND\n@40 CONTROLLER=1\n@40 CREATOR_DBID=5\n@2 USED_REWIND=1",
    );
    assert!(repeated.is_empty(), "{repeated:?}");
    let changed = run_lines(
        &mut p,
        "@40 ZONE=PLAY\n@40 CONTROLLER=2\n@40 CREATOR_DBID=6\n@2 USED_REWIND=2",
    );
    assert!(
        zone_at(&changed, 40, "HAND", "PLAY").is_some(),
        "{changed:?}"
    );
    assert!(changed.iter().any(|e| matches!(
        e,
        PowerEvent::ControlChange {
            entity_id: 40,
            from_controller: 1,
            to_controller: 2,
            ..
        }
    )));
    assert!(changed.iter().any(|e| matches!(
        e,
        PowerEvent::CreatorUpdate {
            entity_id: 40,
            creator_dbf_id: Some(6),
            ..
        }
    )));
    assert!(changed
        .iter()
        .any(|e| matches!(e, PowerEvent::Rewind { source } if source == "USED_REWIND")));
}

/// 入口归一的数值写法与名字写法同样处理：`4572` / `4573` 存成规范名，换身份时一并清掉、
/// 不随新身份重发；`340` 同 `CANT_PLAY` 转发成 COUNTER，定义块内的初值不转发。
#[test]
fn numeric_tags_normalized_at_entry_behave_like_their_names() {
    use crate::test_support::scenario;
    let halves = |events: &[PowerEvent]| -> Vec<(String, i64)> {
        events
            .iter()
            .filter_map(|e| match e {
                PowerEvent::EntityTag {
                    entity_id: 70,
                    tag,
                    value,
                    ..
                } if tag.starts_with("CRAFTABLE_") => Some((tag.clone(), *value)),
                _ => None,
            })
            .collect()
    };
    let mut p = scenario::effect_parser();
    let events = run_lines(
        &mut p,
        "+70 BE_013\n:t=M\n:p=1\n:z=HAND\n:4572=132339\n:4573=128215\n@1 TURN=2",
    );
    assert_eq!(
        halves(&events),
        [
            ("CRAFTABLE_FIRST_HALF_DBID".to_owned(), 132339),
            ("CRAFTABLE_SECOND_HALF_DBID".to_owned(), 128215),
        ]
    );
    let events = run_lines(&mut p, "!70 BE_013t\n:t=M\n@1 TURN=3");
    assert!(halves(&events).is_empty(), "{events:?}");
    assert!(!p.entities[&70]
        .tags
        .keys()
        .any(|k| k.starts_with("CRAFTABLE_") || k == "4572" || k == "4573"));

    let events = run_lines(&mut p, "@70 340=1\n+71\n:p=1\n:z=HAND\n:340=1\n@1 TURN=4");
    let counters: Vec<(i64, i64)> = events
        .iter()
        .filter_map(|e| match e {
            PowerEvent::EntityTag {
                entity_id,
                tag,
                value,
                ..
            } if tag == "COUNTER" => Some((*entity_id, *value)),
            _ => None,
        })
        .collect();
    assert_eq!(counters, [(70, 1)], "{events:?}");
}

/* ------------------------------------------------ 卡牌支持：标签转发 / 块关事件 / 块上下文 */

/// `USE_ALTERNATE_CARD_TEXT` 的 entityTag 事件，按发出顺序。
fn alt_text_tags(events: &[PowerEvent]) -> Vec<PowerEvent> {
    events
        .iter()
        .filter(
            |e| matches!(e, PowerEvent::EntityTag { tag, .. } if tag == "USE_ALTERNATE_CARD_TEXT"),
        )
        .cloned()
        .collect()
}

/// POWER 块关事件与特效关事件，按发出顺序。
fn block_end_events(events: &[PowerEvent]) -> Vec<PowerEvent> {
    events
        .iter()
        .filter(|e| {
            matches!(
                e,
                PowerEvent::PowerBlockEnd { .. } | PowerEvent::SubSpellEnd { .. }
            )
        })
        .cloned()
        .collect()
}

/// 实体 `id` 进入 `to_zone` 的那条 Zone 事件所带的块上下文。
fn zone_ctx(events: &[PowerEvent], id: i64, to_zone: &str) -> crate::events::ZoneBlockCtx {
    events
        .iter()
        .find_map(|e| match e {
            PowerEvent::Zone {
                entity_id,
                to,
                block_ctx,
                ..
            } if *entity_id == id && to == to_zone => Some((**block_ctx).clone()),
            _ => None,
        })
        .unwrap_or_else(|| panic!("实体 {id} 进 {to_zone} 的 Zone：{events:?}"))
}

/// `USE_ALTERNATE_CARD_TEXT` 名字与数值（955）写法都认、统一成名字转发；任何整数都发、
/// 含 0（0 = 侦察兵不再知道下一张），读不成整数的不发；数值写法在入口归一，实体表里只有名字。
#[test]
fn use_alternate_card_text_forwards_every_integer_by_name() {
    const SCRIPT: &str = "+100 EDR_950
:t=M
:p=1
:z=HAND
@100 USE_ALTERNATE_CARD_TEXT=1
@100 955=0
@100 955=1
@100 USE_ALTERNATE_CARD_TEXT=x
@100 955=3x
@100 USE_ALTERNATE_CARD_TEXT=0";
    let expected: Vec<PowerEvent> = [1, 0, 1, 0]
        .into_iter()
        .map(|v| {
            entity_tag(
                100,
                1,
                "EDR_950",
                "USE_ALTERNATE_CARD_TEXT",
                v,
                "MINION",
                "HAND",
            )
        })
        .collect();
    for (mode, events) in run_both_ways(SCRIPT).iter().enumerate() {
        assert_eq!(alt_text_tags(events), expected, "mode {mode}");
    }
    let mut p = crate::test_support::scenario::effect_parser();
    run_lines(&mut p, SCRIPT);
    let tags = &p.entities[&100].tags;
    assert_eq!(
        tags.get("USE_ALTERNATE_CARD_TEXT").map(String::as_str),
        Some("0")
    );
    assert!(!tags.contains_key("955"), "数值写法在入口归一成名字");
}

/// `USE_ALTERNATE_CARD_TEXT`：定义块里的值等收尾（控制者就位）再发，遵循按实体转发的构筑标签收尾顺序；与配对的
/// `TAG_SCRIPT_DATA_NUM_6` 按日志顺序发；`SHOW_ENTITY` 里的 0 照发。
#[test]
fn use_alternate_card_text_in_definitions_waits_for_the_close() {
    const SCRIPT: &str = "+100 EDR_950
:955=1
:2921=98765
:t=M
:p=1
:z=HAND
~100 EDR_950
:USE_ALTERNATE_CARD_TEXT=0
@1 TURN=2";
    let lookout_tags = |events: &[PowerEvent]| -> Vec<(String, i64)> {
        events
            .iter()
            .filter_map(|e| match e {
                PowerEvent::EntityTag {
                    entity_id: 100,
                    tag,
                    value,
                    ..
                } if matches!(
                    tag.as_str(),
                    "USE_ALTERNATE_CARD_TEXT" | "TAG_SCRIPT_DATA_NUM_6"
                ) =>
                {
                    Some((tag.clone(), *value))
                }
                _ => None,
            })
            .collect()
    };
    let lookout = |value| {
        entity_tag(
            100,
            1,
            "EDR_950",
            "USE_ALTERNATE_CARD_TEXT",
            value,
            "MINION",
            "HAND",
        )
    };
    for (mode, events) in run_both_ways(SCRIPT).iter().enumerate() {
        assert_eq!(
            lookout_tags(events),
            [
                ("USE_ALTERNATE_CARD_TEXT".to_owned(), 1),
                ("TAG_SCRIPT_DATA_NUM_6".to_owned(), 98765),
                ("USE_ALTERNATE_CARD_TEXT".to_owned(), 0),
            ],
            "mode {mode}"
        );
        assert_eq!(
            alt_text_tags(events),
            [lookout(1), lookout(0)],
            "mode {mode}"
        );
    }
}

/// 战棋不发（战棋里英雄技能 / 饰品也带这个标签）；同一段脚本在构筑里照发。
#[test]
fn use_alternate_card_text_is_not_published_in_battlegrounds() {
    const SCRIPT: &str = "+100 EDR_950
:t=M
:p=1
:z=HAND
:955=1
@100 USE_ALTERNATE_CARD_TEXT=0";
    let published = |game_type: &str| {
        run_both_ways_in(Some(game_type), SCRIPT).map(|events| alt_text_tags(&events))
    };
    let ranked: Vec<PowerEvent> = [1, 0]
        .into_iter()
        .map(|v| {
            entity_tag(
                100,
                1,
                "EDR_950",
                "USE_ALTERNATE_CARD_TEXT",
                v,
                "MINION",
                "HAND",
            )
        })
        .collect();
    assert_eq!(published("GT_RANKED"), [ranked.clone(), ranked], "构筑照发");
    assert_eq!(
        published("GT_BATTLEGROUNDS"),
        [Vec::<PowerEvent>::new(), Vec::new()],
        "战棋不发"
    );
}

/// 三个实体标签的 entityTag 事件，按发出顺序。
fn item6_tags(events: &[PowerEvent]) -> Vec<PowerEvent> {
    events
        .iter()
        .filter(|e| {
            matches!(e, PowerEvent::EntityTag { tag, .. } if matches!(
                tag.as_str(),
                "DISPLAY_CARD_ON_MOUSEOVER" | "TAG_SCRIPT_DATA_ENT_1" | "SHATTERED"
            ))
        })
        .cloned()
        .collect()
}

/// `DISPLAY_CARD_ON_MOUSEOVER`（1078）/ `TAG_SCRIPT_DATA_ENT_1`（4）/ `SHATTERED`（4240）
/// 名字与数值写法都认、统一成名字转发；前两个只发正值（0 = 没有关联牌 / 实体），`SHATTERED` 只发 1；
/// 0、负值、读不成整数的都不发；数值写法在入口归一。
#[test]
fn round12_item6_tags_forward_by_name_with_their_value_rules() {
    for (name, number, accepted) in [
        ("DISPLAY_CARD_ON_MOUSEOVER", "1078", &[1, 2][..]),
        ("TAG_SCRIPT_DATA_ENT_1", "4", &[1, 2][..]),
        ("SHATTERED", "4240", &[1][..]),
    ] {
        let script = format!(
            "+100 CARD_A\n:t=M\n:p=2\n:z=PLAY\n@100 {name}=1\n@100 {number}=2\n@100 {number}=0\n\
                 @100 {name}=-1\n@100 {number}=x\n@100 {name}=1x"
        );
        let expected: Vec<PowerEvent> = accepted
            .iter()
            .map(|v| entity_tag(100, 2, "CARD_A", name, *v, "MINION", "PLAY"))
            .collect();
        for (mode, events) in run_both_ways(&script).iter().enumerate() {
            assert_eq!(item6_tags(events), expected, "{name} mode {mode}");
        }
        let mut p = crate::test_support::scenario::effect_parser();
        run_lines(&mut p, &script);
        assert!(
            !p.entities[&100].tags.contains_key(number),
            "{name}：数值写法 {number} 在入口归一成名字"
        );
    }
}

/// 定义块里的值等收尾（控制者就位）再发；同一定义里不发的 0 不占位、后写覆盖先写；
/// `SHOW_ENTITY` 里的 `SHATTERED=0` 不发。
#[test]
fn round12_item6_tags_in_definitions_wait_for_the_close() {
    const SCRIPT: &str = "+100 EDR_454t
:1078=564
:t=M
:p=1
:z=SETASIDE
+101 EDR_259e1
:TAG_SCRIPT_DATA_ENT_1=0
:4=77
:t=ENCHANTMENT
:p=2
:z=PLAY
+102 TIME_EVENT_999t
:4240=0
:SHATTERED=1
:t=S
:p=1
:z=HAND
~102 TIME_EVENT_999t
:SHATTERED=0
@1 TURN=2";
    let expected = [
        entity_tag(
            100,
            1,
            "EDR_454t",
            "DISPLAY_CARD_ON_MOUSEOVER",
            564,
            "MINION",
            "SETASIDE",
        ),
        entity_tag(
            101,
            2,
            "EDR_259e1",
            "TAG_SCRIPT_DATA_ENT_1",
            77,
            "ENCHANTMENT",
            "PLAY",
        ),
        entity_tag(102, 1, "TIME_EVENT_999t", "SHATTERED", 1, "SPELL", "HAND"),
    ];
    for (mode, events) in run_both_ways(SCRIPT).iter().enumerate() {
        assert_eq!(item6_tags(events), expected, "mode {mode}");
    }
}

/// 战棋不发（定义块里的值与独立 TAG_CHANGE 都不发）；同一段脚本在构筑里照发。
#[test]
fn round12_item6_tags_are_not_published_in_battlegrounds() {
    const SCRIPT: &str = "+100 CARD_A
:t=M
:p=1
:z=HAND
:DISPLAY_CARD_ON_MOUSEOVER=564
:4240=1
@100 4=77
@100 1078=122500
@100 SHATTERED=1";
    let published = |game_type: &str| {
        run_both_ways_in(Some(game_type), SCRIPT).map(|events| item6_tags(&events))
    };
    let ranked: Vec<PowerEvent> = [
        ("DISPLAY_CARD_ON_MOUSEOVER", 564),
        ("SHATTERED", 1),
        ("TAG_SCRIPT_DATA_ENT_1", 77),
        ("DISPLAY_CARD_ON_MOUSEOVER", 122500),
        ("SHATTERED", 1),
    ]
    .into_iter()
    .map(|(tag, value)| entity_tag(100, 1, "CARD_A", tag, value, "MINION", "HAND"))
    .collect();
    assert_eq!(published("GT_RANKED"), [ranked.clone(), ranked], "构筑照发");
    assert_eq!(
        published("GT_BATTLEGROUNDS"),
        [Vec::<PowerEvent>::new(), Vec::new()],
        "战棋不发"
    );
}

/// 白名单卡牌的 POWER 块只在 `BLOCK_END` 发一条——带块开始时发起者的控制者、
/// `BLOCK_START` 的 `Target=` 实体（真实行形，`Target=0` 为 `None`）与该控制者手牌在块结束时的站位
/// 快照（块内进手的算、离手的与刚打出的不算、对手手牌不算）；不在白名单的卡不发；打出者自己的
/// HAND→PLAY 推迟到 PLAY 块尾，所以关事件先于它到达。
#[test]
fn power_block_end_publishes_target_and_hand_positions_for_whitelisted_cards() {
    const SCRIPT: &str = "+30 CARD_X
:t=S
:p=1
:z=HAND
:ZONE_POSITION=1
+31 CARD_Y
:t=M
:p=1
:z=HAND
:ZONE_POSITION=2
+32 CARD_Z
:t=M
:p=1
:z=HAND
:ZONE_POSITION=3
+33 OPP_CARD
:t=M
:p=2
:z=HAND
:ZONE_POSITION=1
+12 BE_036
:t=M
:p=1
:z=HAND
:ZONE_POSITION=4
+13 MEND_304
:t=M
:p=2
:z=PLAY
>PLAY 12 0
@12 z=PLAY
BLOCK_START BlockType=POWER Entity=[entityName=纯净圣母 id=12 zone=PLAY zonePos=1 cardId=BE_036 player=1] EffectCardId=System.Collections.Generic.List`1[System.String] EffectIndex=0 Target=[entityName=Y id=31 zone=HAND zonePos=2 cardId=CARD_Y player=1] SubOption=-1
@31 COST=1
@32 z=GRAVEYARD
+34 DRAWN
:t=M
:p=1
:z=HAND
:ZONE_POSITION=3
.
.
>POWER 13 0
.
>POWER 31 30
.";
    let expected = [
        PowerEvent::PowerBlockEnd {
            entity_id: 12,
            card_id: "BE_036".into(),
            controller: 1,
            target_entity_id: Some(31),
            hand_positions: vec![(30, 1), (31, 2), (34, 3)],
            refreshed_costs: Vec::new(),
        },
        PowerEvent::PowerBlockEnd {
            entity_id: 13,
            card_id: "MEND_304".into(),
            controller: 2,
            target_entity_id: None,
            hand_positions: vec![(33, 1)],
            refreshed_costs: Vec::new(),
        },
    ];
    for (mode, events) in run_both_ways(SCRIPT).iter().enumerate() {
        assert_eq!(block_end_events(events), expected, "mode {mode}");
        let mother_end = events
            .iter()
            .position(|e| matches!(e, PowerEvent::PowerBlockEnd { entity_id: 12, .. }))
            .expect("圣母的关事件");
        let discarded = zone_at(events, 32, "HAND", "GRAVEYARD").expect("块内离手");
        let played = zone_at(events, 12, "HAND", "PLAY").expect("圣母入场");
        assert!(
            discarded < mother_end && mother_end < played,
            "关事件在块内离手之后、推迟到 PLAY 块尾的入场之前：{discarded} / {mother_end} / {played}，mode {mode}"
        );
    }
}

/// 战棋不发；同一段脚本在构筑里照发。站位缺失记 0。
#[test]
fn power_block_end_is_not_published_in_battlegrounds() {
    const SCRIPT: &str = "+12 BE_036
:t=M
:p=1
:z=PLAY
+30 CARD_X
:t=M
:p=1
:z=HAND
>POWER 12 30
.";
    let published = |game_type: &str| {
        run_both_ways_in(Some(game_type), SCRIPT).map(|events| block_end_events(&events))
    };
    let ranked = vec![PowerEvent::PowerBlockEnd {
        entity_id: 12,
        card_id: "BE_036".into(),
        controller: 1,
        target_entity_id: Some(30),
        hand_positions: vec![(30, 0)],
        refreshed_costs: Vec::new(),
    }];
    assert_eq!(published("GT_RANKED"), [ranked.clone(), ranked], "构筑照发");
    assert_eq!(
        published("GT_BATTLEGROUNDS"),
        [Vec::<PowerEvent>::new(), Vec::new()],
        "战棋不发"
    );
}

/// 打出者 Zone 的块上下文带 PLAY 块 `Target=` 的实体 id；`Target=0` 为 `None`；
/// 块内别的实体（获得的复制）不带；战棋恒 `None`。
#[test]
fn play_target_entity_reaches_the_zone_block_ctx() {
    const SCRIPT: &str = "+40 FEL_SPELL
:t=S
:p=1
:z=HAND
+41 CATA_697
:t=M
:p=1
:z=HAND
+42 CARD_B
:t=M
:p=1
:z=HAND
>PLAY 41 40
@41 z=PLAY
+43 COPY
:t=S
:p=1
:z=HAND
.
>PLAY 42 0
@42 z=PLAY
.";
    for game_type in ["GT_RANKED", "GT_BATTLEGROUNDS"] {
        let want = (game_type == "GT_RANKED").then_some(40);
        for (mode, events) in run_both_ways_in(Some(game_type), SCRIPT).iter().enumerate() {
            assert_eq!(
                zone_ctx(events, 41, "PLAY").play_target_entity,
                want,
                "{game_type} mode {mode}"
            );
            assert_eq!(
                zone_ctx(events, 43, "HAND").play_target_entity,
                None,
                "{game_type} mode {mode}：块内别的实体不带"
            );
            assert_eq!(
                zone_ctx(events, 42, "PLAY").play_target_entity,
                None,
                "{game_type} mode {mode}：Target=0"
            );
        }
    }
}

/// 块上下文带最内层 POWER / TRIGGER 块的发起实体 id——两个同名囤积者分得开
/// （`draw_source_card_id` 只有卡号）；嵌套取最内层；只在 PLAY 块里或不在块里为 `None`；
/// 战棋同样填（同 `draw_source_card_id`）。
#[test]
fn block_source_entity_names_the_innermost_effect_actor() {
    const SCRIPT: &str = "+50 CATA_897
:t=M
:p=1
:z=PLAY
+51 CATA_897
:t=M
:p=1
:z=PLAY
+52 CARD_A
:t=S
:p=1
:z=HAND
+53 CARD_B
:t=S
:p=1
:z=HAND
+54 CARD_C
:t=S
:p=1
:z=HAND
+55 CARD_D
:t=S
:p=1
:z=DECK
>POWER 51 0
@52 z=GRAVEYARD
.
>TRIGGER 50 0
>POWER 51 0
@53 z=GRAVEYARD
.
@55 z=HAND
.
>PLAY 54 0
@54 z=PLAY
.
@50 z=GRAVEYARD";
    for game_type in ["GT_RANKED", "GT_BATTLEGROUNDS"] {
        for (mode, events) in run_both_ways_in(Some(game_type), SCRIPT).iter().enumerate() {
            let discarded = zone_ctx(events, 52, "GRAVEYARD");
            assert_eq!(
                (
                    discarded.block_source_entity,
                    discarded.draw_source_card_id.as_deref()
                ),
                (Some(51), Some("CATA_897")),
                "{game_type} mode {mode}"
            );
            assert_eq!(
                zone_ctx(events, 53, "GRAVEYARD").block_source_entity,
                Some(51),
                "{game_type} mode {mode}：嵌套取最内层"
            );
            assert_eq!(
                zone_ctx(events, 55, "HAND").block_source_entity,
                Some(50),
                "{game_type} mode {mode}：内层结束后回到 TRIGGER 的发起者"
            );
            assert_eq!(
                zone_ctx(events, 54, "PLAY").block_source_entity,
                None,
                "{game_type} mode {mode}：只在 PLAY 块里"
            );
            assert_eq!(
                zone_ctx(events, 50, "GRAVEYARD").block_source_entity,
                None,
                "{game_type} mode {mode}：不在块里"
            );
        }
    }
}

/// 白名单 prefab 只在 `SUB_SPELL_END` 发一条（块内区移动之后），带冒号前的 prefab、
/// `Source=` 实体及其卡号 / 控制者、`Targets[i]` 的实体（按行序）；`Source = …` 行不碍事；
/// 不在白名单的 prefab 不发。
#[test]
fn sub_spell_end_publishes_whitelisted_prefabs_with_source_and_targets() {
    const SCRIPT: &str = "+60 CATA_720
:t=M
:p=1
:z=PLAY
+61 CARD_A
:t=M
:p=1
:z=DECK
+62 CARD_B
:t=M
:p=2
:z=DECK
>POWER 60 0
SUB_SPELL_START - SpellPrefabGUID=ReuseFX_Generic_DeckAE_DeckBurn_SourceSide_Super:0123abcd Source=60 TargetCount=2
Source = [entityName=黑角 id=60 zone=PLAY zonePos=1 cardId=CATA_720 player=1]
Targets[0] = [entityName=A id=61 zone=DECK zonePos=0 cardId=CARD_A player=1]
Targets[1] = [entityName=B id=62 zone=DECK zonePos=0 cardId=CARD_B player=2]
@61 z=GRAVEYARD
@62 z=GRAVEYARD
SUB_SPELL_END
SUB_SPELL_START - SpellPrefabGUID=ReuseFX_Holy_BuffImpact_ManaGain_Hero_Super:9abe Source=60 TargetCount=1
Targets[0] = [entityName=黑角 id=60 zone=PLAY zonePos=1 cardId=CATA_720 player=1]
SUB_SPELL_END
.";
    let expected = [PowerEvent::SubSpellEnd {
        prefab: "ReuseFX_Generic_DeckAE_DeckBurn_SourceSide_Super".into(),
        source_entity_id: 60,
        source_card_id: "CATA_720".into(),
        controller: 1,
        targets: vec![61, 62],
        result_entity_id: None,
        aya_coin_batch: None,
        deck_draw_or_burn: true,
    }];
    for (mode, events) in run_both_ways(SCRIPT).iter().enumerate() {
        assert_eq!(block_end_events(events), expected, "mode {mode}");
        let end_at = events
            .iter()
            .position(|e| matches!(e, PowerEvent::SubSpellEnd { .. }));
        assert!(
            end_at > zone_at(events, 62, "DECK", "GRAVEYARD"),
            "只在 SUB_SPELL_END 发，mode {mode}"
        );
    }
}

#[test]
fn bwonsamdi_boon_only_identifies_an_unambiguous_friendly_target() {
    for source in ["TIME_619", "TIME_619t2"] {
        let script = format!(
            "+90 {source}
:p=2
:z=PLAY
+110
:p=2
:z=HAND
+111
:p=1
:t=M
:z=PLAY
>POWER 90 0
SUB_SPELL_START - SpellPrefabGUID=Fixture:0 Source=90 TargetCount=1
Targets[0] = 111
SUB_SPELL_END
SUB_SPELL_START - SpellPrefabGUID=Fixture:0 Source=90 TargetCount=2
Targets[0] = 110
SUB_SPELL_END
SUB_SPELL_START - SpellPrefabGUID=Fixture:0 Source=90 TargetCount=1
Source = 111
Targets[0] = 110
SUB_SPELL_END
SUB_SPELL_START - SpellPrefabGUID=Fixture:0 Source=90 TargetCount=1
Targets[0] = 110
SUB_SPELL_END
."
        );
        for events in run_both_ways(&script) {
            let recipients: Vec<_> = events
                .iter()
                .filter_map(|event| match event {
                    PowerEvent::SubSpellEnd {
                        result_entity_id, ..
                    } => *result_entity_id,
                    _ => None,
                })
                .collect();
            assert_eq!(recipients, [110], "{source}");
        }
    }
}

/// `Source=0` 用所在块的发起实体（这里是塔雅，她的 POWER 块关事件也照发）；
/// 不在块内时来源为 0、卡号空、控制者 0，仍然发出。
#[test]
fn sub_spell_source_zero_falls_back_to_the_enclosing_block_actor() {
    const SCRIPT: &str = "+70 MEND_304
:t=M
:p=2
:z=PLAY
>POWER 70 0
SUB_SPELL_START - SpellPrefabGUID=CATAFX_TamePet_Reveal_Super:abc Source=0 TargetCount=0
SUB_SPELL_END
.
SUB_SPELL_START - SpellPrefabGUID=CATAFX_TamePet_Reveal_Fadeout_Super:abc Source=0 TargetCount=0
SUB_SPELL_END";
    let expected = [
        PowerEvent::SubSpellEnd {
            prefab: "CATAFX_TamePet_Reveal_Super".into(),
            source_entity_id: 70,
            source_card_id: "MEND_304".into(),
            controller: 2,
            targets: Vec::new(),
            result_entity_id: None,
            aya_coin_batch: None,
            deck_draw_or_burn: false,
        },
        PowerEvent::PowerBlockEnd {
            entity_id: 70,
            card_id: "MEND_304".into(),
            controller: 2,
            target_entity_id: None,
            hand_positions: Vec::new(),
            refreshed_costs: Vec::new(),
        },
        PowerEvent::SubSpellEnd {
            prefab: "CATAFX_TamePet_Reveal_Fadeout_Super".into(),
            source_entity_id: 0,
            source_card_id: String::new(),
            controller: 0,
            targets: Vec::new(),
            result_entity_id: None,
            aya_coin_batch: None,
            deck_draw_or_burn: false,
        },
    ];
    for (mode, events) in run_both_ways(SCRIPT).iter().enumerate() {
        assert_eq!(block_end_events(events), expected, "mode {mode}");
    }
}

/// 战棋不发；同一段脚本在构筑里照发。
#[test]
fn sub_spell_end_is_not_published_in_battlegrounds() {
    const SCRIPT: &str = "+60 CATA_720
:t=M
:p=1
:z=PLAY
>POWER 60 0
SUB_SPELL_START - SpellPrefabGUID=ReuseFX_Generic_DeckAE_DeckBurn_SourceSide_Super:0123abcd Source=60 TargetCount=0
SUB_SPELL_END
.";
    let published = |game_type: &str| {
        run_both_ways_in(Some(game_type), SCRIPT).map(|events| block_end_events(&events))
    };
    let ranked = vec![PowerEvent::SubSpellEnd {
        prefab: "ReuseFX_Generic_DeckAE_DeckBurn_SourceSide_Super".into(),
        source_entity_id: 60,
        source_card_id: "CATA_720".into(),
        controller: 1,
        targets: Vec::new(),
        result_entity_id: None,
        aya_coin_batch: None,
        deck_draw_or_burn: false,
    }];
    assert_eq!(published("GT_RANKED"), [ranked.clone(), ranked], "构筑照发");
    assert_eq!(
        published("GT_BATTLEGROUNDS"),
        [Vec::<PowerEvent>::new(), Vec::new()],
        "战棋不发"
    );
}

/// 损坏日志：所在块先于 `SUB_SPELL_END` 结束，特效随块丢弃，后到的 `SUB_SPELL_END` 不发；
/// 没开过特效时的 `Targets[i]` / `SUB_SPELL_END` 行也不发、不出错。
#[test]
fn sub_spell_dropped_with_its_block_does_not_publish() {
    const SCRIPT: &str = "+60 CATA_720
:t=M
:p=1
:z=PLAY
Targets[0] = [entityName=黑角 id=60 zone=PLAY zonePos=1 cardId=CATA_720 player=1]
SUB_SPELL_END
>POWER 60 0
SUB_SPELL_START - SpellPrefabGUID=CATAFX_TamePet_Reveal_Super:abc Source=60 TargetCount=0
.
SUB_SPELL_END";
    for (mode, events) in run_both_ways(SCRIPT).iter().enumerate() {
        assert_eq!(
            block_end_events(events),
            Vec::<PowerEvent>::new(),
            "mode {mode}"
        );
    }
}

/// `SUB_SPELL_START` / `Targets[i]` / `SUB_SPELL_END` 行照旧关闭当前实体定义块（解析器一直这么做，
/// 记录特效栈不改变此行为）。
#[test]
fn sub_spell_lines_still_close_entity_definitions() {
    use crate::test_support::scenario;
    let mut p = scenario::effect_parser();
    let closers = [
        "SUB_SPELL_START - SpellPrefabGUID=Foo_Super:1 Source=0 TargetCount=0",
        "Targets[0] = [entityName=X id=99 zone=PLAY zonePos=1 cardId=CARD_X player=1]",
        "SUB_SPELL_END",
    ];
    for (id, closer) in [80_i64, 81, 82].into_iter().zip(closers) {
        let opened = scenario::lines(&mut p, &format!("+{id} CARD_{id}\n:t=M\n:p=1\n:z=HAND"));
        assert!(
            zone_at(&opened, id, "CREATED", "HAND").is_none(),
            "{closer}：定义块还开着"
        );
        let closed = scenario::lines(&mut p, closer);
        assert!(
            zone_at(&closed, id, "CREATED", "HAND").is_some(),
            "{closer}：这一行关闭定义块，{closed:?}"
        );
    }
}

#[test]
fn delayed_assembly_requires_the_selected_options_consistent_creator() {
    use crate::test_support::scenario;
    for displayed_creator in [0, 153, 152] {
        let mut parser = scenario::effect_parser();
        scenario::lines(&mut parser, "+156\n:p=2\n:z=HAND\n:DISPLAYED_CREATOR=153\n+159 CS3_025\n:p=2\n:z=SETASIDE\n:CRAFTABLE_SECOND_HALF_DBID=1\nSUB_SPELL_END");
        parser.entity_mut(159).unwrap().pending_assembly = Some(Box::new(super::PendingAssembly {
            target: 156,
            source: 153,
            controller: 2,
        }));
        let set = |parser: &mut PowerLogParser, tag, value| {
            scenario::lines(
                parser,
                &format!("TAG_CHANGE Entity=159 tag={tag} value={value}"),
            )
        };
        set(&mut parser, "385", displayed_creator);
        let mut events = set(&mut parser, "313", 153);
        events.extend(set(&mut parser, "385", 153));
        events.extend(set(&mut parser, "313", 153));
        let selected: Vec<_> = events
            .iter()
            .filter_map(|event| match event {
                PowerEvent::AssemblyOptionRevealed {
                    target: 156,
                    source: 153,
                    controller: 2,
                    option: 159,
                    donor,
                } => Some((donor.half, donor.card_id.as_str())),
                _ => None,
            })
            .collect();
        if displayed_creator == 152 {
            assert!(selected.is_empty());
        } else {
            assert_eq!(selected, [(1, "CS3_025")]);
        }
    }
}

#[test]
fn delayed_assembly_uses_the_final_state_of_a_revealing_reference() {
    use crate::test_support::scenario;
    for (tag, value, expected) in [
        ("ATK", "3", true),
        ("313", "152", false),
        ("ZONE", "HAND", false),
    ] {
        let mut parser = scenario::effect_parser();
        scenario::lines(&mut parser, "+156\n:p=2\n:z=HAND\n:DISPLAYED_CREATOR=153\n+159\n:p=2\n:z=SETASIDE\n:CREATOR=153\n:CRAFTABLE_SECOND_HALF_DBID=1\nSUB_SPELL_END");
        parser.entity_mut(159).unwrap().pending_assembly = Some(Box::new(super::PendingAssembly {
            target: 156,
            source: 153,
            controller: 2,
        }));
        let line = format!("TAG_CHANGE Entity=[entityName=Runthak id=159 zone=SETASIDE zonePos=0 cardId=CS3_025 player=2] tag={tag} value={value}");
        let mut events = scenario::lines(&mut parser, &line);
        if tag == "ZONE" {
            events.extend(scenario::lines(
                &mut parser,
                "TAG_CHANGE Entity=159 tag=ZONE value=SETASIDE",
            ));
        }
        assert_eq!(
            events.iter().any(|event| matches!(event,
            PowerEvent::AssemblyOptionRevealed { target: 156, option: 159, donor, .. }
                if donor.card_id == "CS3_025" && donor.half == 1)),
            expected,
            "{tag}"
        );
    }
}

#[test]
fn numeric_tag_313_normalizes_to_creator_and_preserves_latest_write_wins() {
    use crate::test_support::scenario;
    let mut parser = scenario::effect_parser();
    scenario::lines(
        &mut parser,
        "+100 CS2_029\n:p=2\n:z=PLAY\n+101 CS2_032\n:p=2\n:z=PLAY\n+200\n:p=2\n:z=HAND\nSUB_SPELL_END",
    );
    let ev1 = scenario::lines(&mut parser, "TAG_CHANGE Entity=200 tag=313 value=100");
    assert_eq!(parser.tag_int(200, "CREATOR"), 100);
    assert!(
        ev1.iter().any(|e| matches!(
            e,
            PowerEvent::CreatorUpdate {
                entity_id: 200,
                creator_entity_id: Some(100),
                creator_card_id,
                ..
            } if creator_card_id.as_deref() == Some("CS2_029")
        )),
        "数值标签 313 必须触发 CreatorUpdate：{ev1:?}"
    );
    let ev2 = scenario::lines(&mut parser, "TAG_CHANGE Entity=200 tag=CREATOR value=101");
    assert_eq!(parser.tag_int(200, "CREATOR"), 101);
    assert!(ev2.iter().any(|e| matches!(
        e,
        PowerEvent::CreatorUpdate {
            entity_id: 200,
            creator_entity_id: Some(101),
            creator_card_id,
            ..
        } if creator_card_id.as_deref() == Some("CS2_032")
    )));
    // 再按 313 覆盖回 100，验证最后写入胜出且不残留双份键
    let ev3 = scenario::lines(&mut parser, "TAG_CHANGE Entity=200 tag=313 value=100");
    assert_eq!(parser.tag_int(200, "CREATOR"), 100);
    assert_eq!(parser.tag_of(200, "313"), None);
    assert!(ev3.iter().any(|e| matches!(
        e,
        PowerEvent::CreatorUpdate {
            entity_id: 200,
            creator_entity_id: Some(100),
            ..
        }
    )));
}
