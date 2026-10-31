//! 真实战棋日志的语义断言（B3-18）。
//!
//! `fixtures/golden/power/real-bg-*` 的 `vm.json` / `records.json` 只是 Rust 产出的回归快照；
//! 快照「对不对」要靠这里——每条断言的期望值都来自日志本身（行号见注释），与
//! `review/B3/gt.py` 那种只读 GameState 行的独立实体跟踪器逐张核对过，**不**取自被测代码。
//!
//! 样本（HearthSim/hsreplay-test-data，CC0）：
//!
//! | case | 形态 |
//! | --- | --- |
//! | `real-bg-139963` | 2022 单人，本地 PlayerID 5、酒馆座位 PlayerID 13，第 1 名 |
//! | `real-bg-36393` | 2019 单人，本地 PlayerID 3、酒馆座位 PlayerID 11，第 4 名 |
//! | `real-bg-duo-206605` | 2024 Duo（HSReplay XML 转写），本地 PlayerID 2、队友 3、座位 10 |
//!
//! 检查点用**原始行号**（1 起，按 `\n` 切，含空行）——与日志文本、`gt.py` 的输出同一口径。

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

use hm_core::bg::BgSession;
use hm_core::log::power::PowerLogParser;
use hm_core::log::tail::{CatchupLineSplitter, MAX_CATCHUP_LINE_CHARS};
use hm_core::rules::RuleSet;
use hm_core::tracker::deckstring_impl::HmDeckstring;
use hm_core::tracker::Tracker;
use hm_core::types::{BgOfferKind, BgPoolVM, BgVM, GameVM, MatchRecord, OppVM};
use hm_golden::cards_fixture::{FixtureCardsDb, SharedCardsDb};

/// 金标墙钟（`MANIFEST.nowMs`）。
const NOW_MS: i64 = 1_789_819_200_000;

fn rule_set() -> &'static Arc<RuleSet> {
    static CELL: OnceLock<Arc<RuleSet>> = OnceLock::new();
    CELL.get_or_init(|| Arc::new(RuleSet::load(&hm_golden::rules_dir())))
}

fn snapshot_db() -> Arc<FixtureCardsDb> {
    static CELL: OnceLock<Arc<FixtureCardsDb>> = OnceLock::new();
    CELL.get_or_init(|| {
        let path = hm_golden::repo_root()
            .join("data")
            .join("cards-snapshot-zhCN.json.gz");
        Arc::new(
            FixtureCardsDb::from_snapshot(&path)
                .expect("读 zhCN 快照")
                .with_rules(Arc::clone(rule_set())),
        )
    })
    .clone()
}

fn case_dir(case: &str) -> PathBuf {
    hm_golden::golden_root().join("power").join(case)
}

/// 生产 `PowerLogParser` + `Tracker` + `BgOps`，按原始行号分段喂。
struct Replay {
    parser: Arc<Mutex<PowerLogParser>>,
    tracker: Tracker,
    records: Arc<Mutex<Vec<MatchRecord>>>,
    lines: Vec<String>,
    /// 下一条要喂的行（0 起下标 = 行号 - 1）。
    cursor: usize,
}

impl Replay {
    fn open(case: &str) -> Self {
        let text = hm_golden::read_case_text(&case_dir(case), "input.log")
            .unwrap_or_else(|e| panic!("{case}: {e}"));
        let lines = text
            .split('\n')
            .map(|l| l.strip_suffix('\r').unwrap_or(l).to_string())
            .collect();
        Self::from_lines(lines)
    }

    /// 按给定的行建重放（行已由调用方切好，如追赶切行器的产出）。
    fn from_lines(lines: Vec<String>) -> Self {
        let parser = Arc::new(Mutex::new(PowerLogParser::new()));
        let on_reset = Arc::clone(&parser);
        let records: Arc<Mutex<Vec<MatchRecord>>> = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&records);
        let mut tracker = Tracker::new(Box::new(SharedCardsDb(snapshot_db())))
            .with_now(Box::new(|| NOW_MS))
            .with_rules(Box::new(rule_set().as_ref().clone()))
            .with_bg(Box::new(hm_core::bg::BgOps::new()))
            .with_deckstring(Box::new(HmDeckstring))
            .with_power_reset(Box::new(move || {
                if let Ok(mut p) = on_reset.lock() {
                    p.reset();
                }
            }));
        tracker.on_match = Box::new(move |rec, _| {
            if let Ok(mut out) = sink.lock() {
                out.push(rec);
            }
        });
        Self {
            parser,
            tracker,
            records,
            lines,
            cursor: 0,
        }
    }

    /// 喂到第 `line` 行（含）为止；`usize::MAX` = 整份。
    fn feed_through(&mut self, line: usize) -> &mut Self {
        let stop = line.min(self.lines.len());
        let mut events = Vec::new();
        {
            let mut p = self.parser.lock().expect("解析器锁");
            for raw in &self.lines[self.cursor..stop] {
                if !raw.is_empty() {
                    p.handle_line_into(raw, &mut events);
                }
            }
        }
        self.cursor = stop.max(self.cursor);
        self.tracker.feed_power_events(&events, false, true);
        self
    }

    /// 按冷启动追赶的口径喂完整份：每批 `end_batch_into`、`feed_power_events(.., true, false)`，
    /// 最后 `finish_power_catchup`（与宿主 `Engine::feed_power(chunk, true)` 同序，wp17 I-2）。
    fn catchup_all(&mut self, batch: usize) -> &mut Self {
        let lines = std::mem::take(&mut self.lines);
        for chunk in lines.chunks(batch) {
            let mut events = Vec::new();
            {
                let mut p = self.parser.lock().expect("解析器锁");
                for raw in chunk {
                    p.handle_line_into(raw, &mut events);
                }
                p.end_batch_into(&mut events);
            }
            self.tracker.feed_power_events(&events, true, false);
        }
        self.tracker.finish_power_catchup();
        self
    }

    fn game(&self) -> GameVM {
        self.tracker.game_vm()
    }

    fn bg(&mut self) -> BgVM {
        self.tracker.bg_vm().expect("战棋局必有 BgVM")
    }

    fn pool(&mut self) -> BgPoolVM {
        self.tracker.bg_pool_vm().expect("战棋局必有随从池")
    }

    fn records(&self) -> Vec<MatchRecord> {
        self.records.lock().expect("战绩锁").clone()
    }
}

/// 喂完整份日志后的状态。整局日志在 debug 构建下重放要十几秒，同一份只重放一次、各测试共用。
struct Finished {
    game: GameVM,
    bg: BgVM,
    pool: BgPoolVM,
    session: BgSession,
    records: Vec<MatchRecord>,
    /// 构筑口径的对手 VM（NEW-core-data-02：战棋局应为空）
    opp: OppVM,
}

impl Finished {
    fn game(&self) -> GameVM {
        self.game.clone()
    }
    fn bg(&self) -> BgVM {
        self.bg.clone()
    }
    fn pool(&self) -> BgPoolVM {
        self.pool.clone()
    }
    fn records(&self) -> Vec<MatchRecord> {
        self.records.clone()
    }
}

/// 按 case 缓存的整份重放（不同 case 可并行算，同一 case 只算一次）。
fn finished(case: &str) -> Arc<Finished> {
    type Slot = Arc<OnceLock<Arc<Finished>>>;
    static CACHE: OnceLock<Mutex<HashMap<String, Slot>>> = OnceLock::new();
    let slot: Slot = {
        let mut map = CACHE
            .get_or_init(|| Mutex::new(HashMap::new()))
            .lock()
            .expect("缓存锁");
        Arc::clone(map.entry(case.to_string()).or_default())
    };
    Arc::clone(slot.get_or_init(|| {
        let mut r = Replay::open(case);
        r.feed_through(usize::MAX);
        Arc::new(Finished {
            game: r.game(),
            bg: r.bg(),
            pool: r.pool(),
            session: r.tracker.bg.clone(),
            records: r.records(),
            opp: r.tracker.opp_vm(),
        })
    }))
}

/// R25-07：期望来自只读 GameState 行的独立标签统计，未从 VM 金标取值。
/// RESOURCES / RESOURCES_USED 末值依次为 10/10、4/4、7/7、10/9、10/9。
/// 旧卡死亡按显式 MINION 的 PLAY→GRAVEYARD 统计，并跟随 CHANGE_ENTITY 身份；
/// 例如 139963 第 149326 行将实体 12498 从 BGS_047 变为 TB_BaconUps_134，不能算回旧卡。
#[test]
fn real_logs_preserve_resource_type_and_all_tribe_facts() {
    for (case, gold, missing_mine, missing_opp, dragons, hand_dragons) in [
        (
            "real-bg-139963",
            0,
            vec![
                ("BG_TID_713", 3),
                ("BG_TID_713_G", 2),
                ("BG21_009", 1),
                ("BG21_009_G", 3),
                ("BG21_010", 2),
                ("BG21_010_G", 5),
                ("BG21_019", 2),
            ],
            vec![
                ("BG_TID_713", 2),
                ("BG21_009", 5),
                ("BG21_010_G", 2),
                ("BG21_016", 1),
                ("BG21_031", 1),
                ("BG23_001", 1),
                ("BGS_047", 4),
                ("BGS_060", 1),
                ("TB_BaconUps_134", 1),
            ],
            5,
            0,
        ),
        ("real-bg-139963-combat", 0, vec![], vec![], 0, 0),
        (
            "real-bg-139963-shop",
            0,
            vec![("BG_TID_713", 2)],
            vec![("BG_TID_713", 1)],
            0,
            0,
        ),
        (
            "real-bg-36393",
            1,
            vec![("BGS_025", 6), ("TB_BaconUps_019", 3)],
            vec![("BGS_023", 2)],
            1,
            1,
        ),
        (
            "real-bg-duo-206605",
            1,
            vec![("BG23_001", 1)],
            vec![("BG23_001", 2), ("BG23_001_G", 1)],
            0,
            0,
        ),
    ] {
        let mut replay = Replay::open(case);
        replay.feed_through(usize::MAX);
        assert_eq!(replay.bg().gold, Some(gold), "{case}: 剩余金币");
        let counters = replay.tracker.counters_vm().expect("样例有计数器");
        assert_eq!(counters.my_dragons_played, dragons, "{case}: ALL 也属于龙");
        assert_eq!(
            counters.my_dragons_in_hand, hand_dragons,
            "{case}: 手牌 ALL"
        );
        let grave = replay.tracker.grave_vm().expect("样例有墓地");
        for (rows, expected) in [(&grave.mine, missing_mine), (&grave.opp, missing_opp)] {
            for (id, count) in expected {
                let row = rows
                    .iter()
                    .find(|row| row.card_id == id)
                    .expect("日志明确的旧随从仍须入墓地");
                assert_eq!(row.count, count, "{case}: {id} 死亡次数");
            }
        }
        if case == "real-bg-duo-206605" {
            // 第 17897 / 46700 行：两张酒馆法术，日志 CARDTYPE=SPELL，卡库为 BATTLEGROUND_SPELL。
            assert_eq!(counters.my_spells_played, 12);
            assert_eq!(replay.tracker.cs.my_spell_schools.get("TAVERN"), Some(&2));
        }
    }
}

/// 三份整局日志都只投出一条战绩，模式、本地玩家名与日志一致。
#[test]
fn real_logs_record_exactly_one_match() {
    // 缺金标目录一律失败，不当作通过（C3-01）
    let _ = hm_golden::require_golden();
    for (case, game_type, my_name) in [
        ("real-bg-139963", "GT_BATTLEGROUNDS", "MuNGGG#2882"),
        ("real-bg-36393", "GT_BATTLEGROUNDS", "BehEh#1355"),
        ("real-bg-duo-206605", "GT_BATTLEGROUNDS_DUO", "BehEh#1355"),
    ] {
        let r = finished(case);
        let recs = r.records();
        assert_eq!(recs.len(), 1, "{case}: 整局只该投出一条战绩");
        assert_eq!(recs[0].game_type.as_deref(), Some(game_type), "{case}");
        assert_eq!(recs[0].my_name.as_deref(), Some(my_name), "{case}");
        // 大厅 8 人 / Duo 4 队都没有「对手」这个概念（L-21）
        assert_eq!(recs[0].opp_name, None, "{case}");
    }
}

/// 按追赶切行器（1 MiB 一块）切整段文本，返回交出的行与续读点。
fn catchup_split(text: &str) -> (Vec<String>, u64) {
    const CHUNK: usize = 1 << 20;
    let mut sp = CatchupLineSplitter::new(0, MAX_CATCHUP_LINE_CHARS);
    let mut lines = Vec::new();
    for (i, chunk) in text.as_bytes().chunks(CHUNK).enumerate() {
        lines.extend(sp.push((i * CHUNK) as u64, chunk));
    }
    (lines, sp.line_boundary())
}

/// wp17 I-2（测法问题，非追赶缺陷）：139963 的 `input.log` 末行 `STATE=COMPLETE` 没有换行
/// （103 字节，真实客户端每行以 CRLF 结尾）。追赶 / 实时 tail 都按「不完整行」留住它、不交给
/// 解析器，续读点停在末行行首（= 验收记下的收口偏移 32889030）——所以原样追赶这份文件不落库。
/// ① 锁住这条切行口径；② 补上 CRLF 后按追赶口径喂，照常落一条（第 1 名、所选英雄、带来源键）。
#[test]
fn catchup_holds_unterminated_last_line_until_crlf_arrives() {
    // 缺金标目录一律失败，不当作通过（C3-01）
    let _ = hm_golden::require_golden();
    let text = hm_golden::read_case_text(&case_dir("real-bg-139963"), "input.log")
        .unwrap_or_else(|e| panic!("real-bg-139963: {e}"));
    let tail = &text[text.rfind('\n').expect("多行日志") + 1..];
    assert_eq!(tail.len(), 103, "末行未终结：{tail:?}");
    assert!(
        tail.contains("TAG_CHANGE Entity=GameEntity tag=STATE value=COMPLETE"),
        "{tail:?}"
    );
    // ① 原文：末行不交出，续读点 = 文件长 − 103
    let (lines, boundary) = catchup_split(&text);
    assert_eq!(boundary, text.len() as u64 - 103, "续读点停在末行行首");
    assert!(
        !lines.iter().any(|l| l.contains("tag=STATE value=COMPLETE")),
        "未终结的末行不得交给解析器"
    );
    // ② 补 CRLF：末行交出，追赶落一条
    let (lines, boundary) = catchup_split(&format!("{text}\r\n"));
    assert_eq!(boundary, text.len() as u64 + 2);
    assert!(lines
        .last()
        .is_some_and(|l| l.ends_with("tag=STATE value=COMPLETE ")));
    let mut r = Replay::from_lines(lines);
    r.tracker
        .reset_session("Logs/Hearthstone_2022_06_01_13_00_00");
    r.catchup_all(2000);
    let recs = r.records();
    assert_eq!(recs.len(), 1, "补上换行后追赶照常落一条");
    assert_eq!(recs[0].bg_place, Some(1));
    assert_eq!(
        recs[0].bg_hero_card_id.as_deref(),
        Some("TB_BaconShop_HERO_49_SKIN_A")
    );
    assert!(
        recs[0].source_key.as_deref().is_some_and(|k| !k.is_empty()),
        "追赶落库必有来源键"
    );
}

/// 回合号就是 GameEntity 的 TURN：139963 第 12983 行才进入 TURN 10。
#[test]
fn game_turn_follows_game_entity_turn() {
    // 缺金标目录一律失败，不当作通过（C3-01）
    let _ = hm_golden::require_golden();
    let r = finished("real-bg-139963-shop");
    assert_eq!(r.game().turn, 9);
    assert!(r.game().in_game);
    assert!(!r.pool().tiers.is_empty(), "战棋局随从池 VM 非空");
    assert!(r.bg().heroes.iter().all(|h| !h.hero_card_id.is_empty()));
}

fn sorted(mut v: Vec<String>) -> Vec<String> {
    v.sort();
    v
}

fn my_hero_ids(bg: &BgVM) -> Vec<String> {
    bg.heroes
        .iter()
        .filter(|h| h.is_mine == Some(true))
        .map(|h| h.hero_card_id.clone())
        .collect()
}

/// B3-02：本地玩家开局拿到的 `TB_BaconShop_HERO_PH` 是占位，不是 Bob 也不是「我的英雄」。
/// 139963 第 159–202 行 4 名候选进我方手牌（273–278 行的三选一 Choices 同样列出这 4 名）。
#[test]
fn hero_picks_are_offered_while_placeholder_is_in_play() {
    // 缺金标目录一律失败，不当作通过（C3-01）
    let _ = hm_golden::require_golden();
    let r = finished("real-bg-139963-pick");
    let picks: Vec<String> = r
        .bg()
        .hero_picks
        .unwrap_or_default()
        .into_iter()
        .map(|p| p.hero_card_id)
        .collect();
    assert_eq!(
        sorted(picks),
        sorted(vec![
            "TB_BaconShop_HERO_23".into(),
            "TB_BaconShop_HERO_67".into(),
            "TB_BaconShop_HERO_49_SKIN_A".into(),
            "BG22_HERO_003".into(),
        ]),
        "英雄候选"
    );
    assert!(
        r.bg()
            .heroes
            .iter()
            .all(|h| h.hero_card_id != "TB_BaconShop_HERO_PH"),
        "占位英雄不上屏"
    );
}

/// B3-02：选定的英雄（139963 第 445 行 93 号进 PLAY）才是我方英雄，战绩也记它。
#[test]
fn chosen_hero_replaces_placeholder_everywhere() {
    // 缺金标目录一律失败，不当作通过（C3-01）
    let _ = hm_golden::require_golden();
    for (case, hero) in [
        ("real-bg-139963", "TB_BaconShop_HERO_49_SKIN_A"),
        ("real-bg-36393", "TB_BaconShop_HERO_38"),
        ("real-bg-duo-206605", "TB_BaconShop_HERO_15"),
    ] {
        let r = finished(case);
        assert_eq!(
            my_hero_ids(&r.bg()),
            vec![hero.to_string()],
            "{case}: 我方英雄行"
        );
        let rec = &r.records()[0];
        assert_eq!(
            rec.bg_hero_card_id.as_deref(),
            Some(hero),
            "{case}: 战绩英雄"
        );
    }
}

/// B3-02：真英雄被当重复拒收时生命不跟踪——36393 的本地英雄 78 号 DAMAGE 一路涨到 52
/// （40 血，第 4 名出局）。以前血线恒为占位的 40。
#[test]
fn chosen_hero_health_is_tracked_to_elimination() {
    // 缺金标目录一律失败，不当作通过（C3-01）
    let _ = hm_golden::require_golden();
    let r = finished("real-bg-36393");
    let bg = r.bg();
    let mine = bg
        .heroes
        .iter()
        .find(|h| h.is_mine == Some(true))
        .expect("我方英雄行");
    assert_eq!(mine.health, 0, "DAMAGE 52 ≥ HEALTH 40：出局");
    let curve = bg.hp_curve.unwrap_or_default();
    assert!(
        curve.iter().any(|p| p.mine > 0 && p.mine < 40),
        "中途掉过血：{curve:?}"
    );
}

/// B3-02：随从池占用只记我方 PLAY + HAND 的随从。139963 第 12982 行（第 9 回合商店末尾）
/// 我方场上 BGS_055×2、BG21_029、BGS_001、BG_TID_713×2、BGS_127，手牌空（gt.py 核对）。
#[test]
fn pool_holding_matches_board_in_shop_phase() {
    // 缺金标目录一律失败，不当作通过（C3-01）
    let _ = hm_golden::require_golden();
    let r = finished("real-bg-139963-shop");
    // 2022 年的随从多数已不在随包卡库（2026）的池里，直接核对占用记账本身
    let mut seen: Vec<(String, i64)> = r
        .session
        .bg_pool_seen
        .iter()
        .map(|(k, v)| (k.clone(), *v))
        .collect();
    seen.sort();
    assert_eq!(
        seen,
        vec![
            ("BG21_029".to_string(), 1),
            ("BGS_001".to_string(), 1),
            ("BGS_055".to_string(), 2),
            ("BGS_127".to_string(), 1),
            ("BG_TID_713".to_string(), 2),
        ]
    );
}

/// 手动排查用：`DBG_CASE=<case> DBG_LINES=12982,20506 cargo test -p hm-golden --test real_bg
/// dump_bg_session -- --ignored --nocapture`，在给定行号打印战棋会话的关键内部字段。
#[test]
#[ignore = "手动排查用，见文档注释"]
fn dump_bg_session() {
    let case = std::env::var("DBG_CASE").unwrap_or("real-bg-139963-shop".into());
    let stops: Vec<usize> = std::env::var("DBG_LINES")
        .unwrap_or("12982".into())
        .split(',')
        .filter_map(|s| s.parse().ok())
        .collect();
    let mut r = Replay::open(&case);
    for s in stops {
        r.feed_through(s);
        let b = &r.tracker.bg;
        println!(
            "== {s} inCombat={} collecting={} frozen={} myHero={} nextOpp={} playerHero={:?}",
            b.bg_in_combat,
            b.bg_board_collecting,
            b.bg_board_frozen,
            b.bg_my_hero_eid,
            b.bg_next_opp_pid,
            b.bg_player_hero
        );
        println!("   held={:?}", b.bg_pool_held);
        println!(
            "   myPlay={:?}",
            b.bg_my_play_minions
                .iter()
                .map(|(k, v)| (*k, v.card_id.clone()))
                .collect::<Vec<_>>()
        );
        println!(
            "   shop={:?}",
            b.bg_shop
                .iter()
                .map(|(k, v)| (*k, v.card_id.clone()))
                .collect::<Vec<_>>()
        );
        println!(
            "   heroes={:?}",
            b.heroes_bg
                .values()
                .map(|h| (
                    h.entity_id,
                    h.player_id,
                    h.hero_card_id.clone(),
                    h.health,
                    h.damage,
                    h.place
                ))
                .collect::<Vec<_>>()
        );
        println!("   game myTurn={} turn={}", r.game().my_turn, r.game().turn);
    }
}

fn pool_seen(r: &Replay) -> Vec<(String, i64)> {
    let mut seen: Vec<(String, i64)> = r
        .tracker
        .bg
        .bg_pool_seen
        .iter()
        .map(|(k, v)| (k.clone(), *v))
        .collect();
    seen.sort();
    seen
}

fn owned(list: &[(&str, i64)]) -> Vec<(String, i64)> {
    let mut v: Vec<(String, i64)> = list.iter().map(|(k, n)| ((*k).to_string(), *n)).collect();
    v.sort();
    v
}

/// B3-01：英雄按大厅 `PLAYER_ID` 建档——整局只有 8 行，一人一行、英雄与日志一致
/// （139963 的排行榜实体：1→BG20_HERO_301、2→BG22_HERO_305、3→TB_BaconShop_HERO_02、
/// 4→BG22_HERO_201、5→我、6→TB_BaconShop_HERO_75、7→TB_BaconShop_HERO_16、8→TB_BaconShop_HERO_76），
/// 名次取排行榜实体的最终 `PLAYER_LEADERBOARD_PLACE`。以前每场战斗的英雄副本各占一行、混进 Bob 皮肤
/// 与克尔苏加德，共 17 行。
#[test]
fn lobby_heroes_one_row_per_player_id() {
    // 缺金标目录一律失败，不当作通过（C3-01）
    let _ = hm_golden::require_golden();
    let r = finished("real-bg-139963");
    let mut rows: Vec<(String, Option<i64>)> = r
        .bg()
        .heroes
        .iter()
        .map(|h| (h.hero_card_id.clone(), h.place))
        .collect();
    rows.sort();
    let mut want: Vec<(String, Option<i64>)> = [
        ("BG20_HERO_301", 2),
        ("BG22_HERO_305", 6),
        ("TB_BaconShop_HERO_02", 3),
        ("BG22_HERO_201", 4),
        ("TB_BaconShop_HERO_49_SKIN_A", 1),
        ("TB_BaconShop_HERO_75", 5),
        ("TB_BaconShop_HERO_16", 7),
        ("TB_BaconShop_HERO_76", 8),
    ]
    .iter()
    .map(|(id, p)| ((*id).to_string(), Some(*p)))
    .collect();
    want.sort();
    assert_eq!(rows, want);
}

/// B3-01：酒馆座位每场战斗被改名成交手对手的 BattleTag。139963 第一场打 4 号
/// （BG22_HERO_201），座位在第 2079 行起叫「LadyGagaFTW」；第二场打 8 号（TB_BaconShop_HERO_76），
/// 第 4595 行叫「Gvr」。以前所有行的名字都是「The Innkeeper」，对手 MMR 永远查不到。
#[test]
fn opponent_names_come_from_seat_renames() {
    // 缺金标目录一律失败，不当作通过（C3-01）
    let _ = hm_golden::require_golden();
    let r = finished("real-bg-139963-shop");
    let bg = r.bg();
    let name_of = |hero: &str| {
        bg.heroes
            .iter()
            .find(|h| h.hero_card_id == hero)
            .and_then(|h| h.player_name.clone())
    };
    assert_eq!(name_of("BG22_HERO_201").as_deref(), Some("LadyGagaFTW"));
    assert_eq!(name_of("TB_BaconShop_HERO_76").as_deref(), Some("Gvr"));
    assert_eq!(
        name_of("TB_BaconShop_HERO_49_SKIN_A").as_deref(),
        Some("MuNGGG#2882")
    );
    assert!(
        bg.heroes
            .iter()
            .all(|h| h.player_name.as_deref() != Some("The Innkeeper")),
        "没有人叫 The Innkeeper"
    );
}

/// B3-01：`NEXT_OPPONENT_PLAYER_ID` 是大厅 id。139963 第 11083 行起下个对手是 6 号
/// （TB_BaconShop_HERO_75），以前它永远对不上 controller，下个对手从不高亮。
#[test]
fn next_opponent_is_highlighted_by_lobby_id() {
    // 缺金标目录一律失败，不当作通过（C3-01）
    let _ = hm_golden::require_golden();
    let r = finished("real-bg-139963-shop");
    let flagged: Vec<String> = r
        .bg()
        .heroes
        .iter()
        .filter(|h| h.is_next_opponent == Some(true))
        .map(|h| h.hero_card_id.clone())
        .collect();
    assert_eq!(flagged, vec!["TB_BaconShop_HERO_75".to_string()]);
}

/// B3-03：阶段按 GameEntity TURN 奇偶判。139963 第 4100 行在 TURN 4（战斗）里、首攻（3973 行）之后：
/// - 酒馆座位的 `CURRENT_PLAYER=1`（3623 行，座位此时叫「Ragnaros, Tikilord」）要能解析，`myTurn` 为假；
/// - 我方开战阵容是开战时场上的 BG21_029、BG_TID_713×2（gt.py：第 3624 行）；
/// - 交手对手 8 号的阵容是座位上开战时新建的 BG23_000（3751 行），首攻即冻结。
#[test]
fn combat_phase_follows_game_entity_turn_parity() {
    // 缺金标目录一律失败，不当作通过（C3-01）
    let _ = hm_golden::require_golden();
    let r = finished("real-bg-139963-combat");
    assert_eq!(r.game().turn, 4);
    assert!(!r.game().my_turn, "战斗回合不是我方回合");
    let bg = r.bg();
    let mine: Vec<String> = bg
        .my_combat_board
        .as_ref()
        .expect("开战阵容")
        .cards
        .iter()
        .map(|c| c.card_id.clone())
        .collect();
    assert_eq!(mine, vec!["BG21_029", "BG_TID_713", "BG_TID_713"]);
    let opp = bg
        .heroes
        .iter()
        .find(|h| h.hero_card_id == "TB_BaconShop_HERO_76")
        .expect("8 号");
    assert_eq!(opp.is_last_combat_opponent, Some(true));
    let board: Vec<String> = opp
        .last_board
        .as_ref()
        .expect("交手阵容")
        .iter()
        .map(|c| c.card_id.clone())
        .collect();
    assert_eq!(board, vec!["BG23_000"]);
}

/// B3-03：商店阶段 `myTurn` 为真（第 11200 行，TURN 9 商店中途）；商店是酒馆座位上商店阶段新进
/// PLAY 的随从，第 12982 行座位上是 BG_TID_713、BGS_106、BG23_009（gt.py）。12981–12982 行
/// 双方 `CURRENT_PLAYER` 已交接（座位此时叫「LadyGagaFTW」之后的新名字），`myTurn` 转为假。
#[test]
fn shop_phase_tracks_seat_minions() {
    // 缺金标目录一律失败，不当作通过（C3-01）
    let _ = hm_golden::require_golden();
    let mut r = Replay::open("real-bg-139963-shop");
    r.feed_through(11200);
    assert!(r.game().my_turn, "商店阶段是我方回合");
    r.feed_through(usize::MAX);
    assert!(!r.game().my_turn, "回合已交给酒馆座位");
    let shop: Vec<String> = r
        .bg()
        .shop
        .unwrap_or_default()
        .into_iter()
        .map(|c| c.card_id)
        .collect();
    assert_eq!(
        sorted(shop),
        sorted(vec![
            "BG_TID_713".into(),
            "BGS_106".into(),
            "BG23_009".into()
        ])
    );
}

/// B3-04：每场战斗我方随从都被复制，原实体战后移出对局、副本进 PLAY 成为真身（139963 小鬼
/// 268 → 455 → 705，2042 / 2203 / 2435 / 3853 / 4685 行）。修好阶段识别之后，占用仍要与场上 +
/// 手牌一致：第 32172 行（TURN 13 商店末尾）场上 BG21_010×2、BGS_059、BG22_401、金色 BG_TID_713、
/// LOE_077、BGS_020，手牌 BGS_049、EX1_093 与两枚铸币（gt.py）。2019 的 36393 没有
/// `COPIED_FROM_ENTITY_ID`，第 11467 行（TURN 7 商店末尾）场上 GVG_085、ICC_038、BGS_025、CFM_315、CFM_315t。
#[test]
fn pool_holding_survives_combat_copies() {
    // 缺金标目录一律失败，不当作通过（C3-01）
    let _ = hm_golden::require_golden();
    let mut r = Replay::open("real-bg-139963");
    r.feed_through(32172);
    assert_eq!(
        pool_seen(&r),
        owned(&[
            ("BG21_010", 2),
            ("BGS_059", 1),
            ("BG22_401", 1),
            ("BG_TID_713", 3),
            ("LOE_077", 1),
            ("BGS_020", 1),
            ("BGS_049", 1),
            ("EX1_093", 1),
        ])
    );
    let mut old = Replay::open("real-bg-36393");
    old.feed_through(11467);
    assert_eq!(
        pool_seen(&old),
        owned(&[
            ("GVG_085", 1),
            ("ICC_038", 1),
            ("BGS_025", 1),
            ("CFM_315", 1),
            ("CFM_315t", 1),
        ])
    );
}

/// B3-05：真实 Duo 只有两个 Player 实体；队友来自本地 Player 的 `BACON_DUO_TEAMMATE_PLAYER_ID`（3 号），
/// 四支队伍来自英雄实体的 `BACON_DUO_TEAM_ID`。整局 8 行，一人一行。
#[test]
fn duo_teams_come_from_bacon_duo_tags() {
    // 缺金标目录一律失败，不当作通过（C3-01）
    let _ = hm_golden::require_golden();
    let r = finished("real-bg-duo-206605");
    let bg = &r.session;
    assert_eq!(bg.bg_teammate_of(2), 3, "我的队友");
    assert_eq!(bg.bg_teammate_of(3), 2);
    assert_eq!(bg.bg_teammate_of(1), 4, "BACON_DUO_TEAM_ID 4");
    assert_eq!(bg.bg_teammate_of(7), 8, "BACON_DUO_TEAM_ID 2");
    assert_eq!(bg.bg_teammate_of(5), 6, "BACON_DUO_TEAM_ID 3");
    let mut rows: Vec<String> = r
        .bg()
        .heroes
        .iter()
        .map(|h| h.hero_card_id.clone())
        .collect();
    rows.sort();
    assert_eq!(
        rows,
        sorted(vec![
            "TB_BaconShop_HERO_11".into(),
            "TB_BaconShop_HERO_15".into(),
            "TB_BaconShop_HERO_45".into(),
            "BG26_HERO_104".into(),
            "TB_BaconShop_HERO_94".into(),
            "TB_BaconShop_HERO_64".into(),
            "BG30_HERO_304".into(),
            "BG20_HERO_202".into(),
        ])
    );
}

/// B3-08：「我的饰品」只认 PLAY 区的真饰品。真实 Duo 回放里两个槽位 `BG30_Trinket_1st/2nd` 开局就在
/// PLAY，候选以 SETASIDE 出现后移出对局，选定后槽位经 CHANGE_ENTITY 变成选中的那件（244 →
/// BG30_MagicItem_426、245 → BG30_MagicItem_422t）；我方座位 SETASIDE 里还有别人饰品的预建副本。
/// 以前槽位、候选、副本全算作已拥有（本局累计出几十条）。
#[test]
fn my_trinkets_are_the_chosen_ones_in_play() {
    // 缺金标目录一律失败，不当作通过（C3-01）
    let _ = hm_golden::require_golden();
    let r = finished("real-bg-duo-206605");
    let mine: Vec<String> = r
        .bg()
        .my_trinkets
        .unwrap_or_default()
        .into_iter()
        .map(|t| t.card_id)
        .collect();
    assert_eq!(
        sorted(mine),
        sorted(vec![
            "BG30_MagicItem_426".into(),
            "BG30_MagicItem_422t".into()
        ])
    );
}

/// B3-06：单人局的随从池不列 Duo 专属随从（随包快照 build 251952 里 28 张 `BGDUO*`）；Duo 局照列。
#[test]
fn solo_pool_has_no_duo_exclusive_minions() {
    // 缺金标目录一律失败，不当作通过（C3-01）
    let _ = hm_golden::require_golden();
    let duo_ids = |case: &str| -> usize {
        finished(case)
            .pool()
            .tiers
            .iter()
            .flat_map(|t| t.minions.iter())
            .filter(|m| m.card_id.to_ascii_uppercase().starts_with("BGDUO"))
            .count()
    };
    assert_eq!(duo_ids("real-bg-139963-shop"), 0);
    assert!(duo_ids("real-bg-duo-206605") > 0);
}

/// B3-11：真实 Duo 回放里名次只有 1–4，我们这队第 4 名（最后）；Duo 以前二为胜，以前 `place <= 4`
/// 恒记 WON。单人第 4 名（36393）仍是前四算胜。
#[test]
fn duo_result_uses_top_two_cutoff() {
    // 缺金标目录一律失败，不当作通过（C3-01）
    let _ = hm_golden::require_golden();
    let duo = &finished("real-bg-duo-206605").records()[0];
    assert_eq!(duo.bg_place, Some(4));
    assert_eq!(duo.result, "LOST");
    let solo = &finished("real-bg-36393").records()[0];
    assert_eq!(solo.bg_place, Some(4));
    assert_eq!(solo.result, "WON");
}

/// WP-4C（F1-07）：饰品四选一的选择窗口与结算（真实 Duo 回放）。
///
/// 第 24391–24396 行 `EntityChoices id=2`：Source 是小型饰品槽位 244，四件候选（按 Entities 序）；
/// 第 24460 行 `EntitiesChosen` 关窗（日志不带选中项）；第 24539 行槽位 244 经 CHANGE_ENTITY 变成
/// `BG30_MagicItem_426`——这才认出选中项。第二次（大型，第 56277 行起）同理，选中 `…422t`（第 56459 行）。
#[test]
fn duo_trinket_offer_window_then_pick() {
    // 缺金标目录一律失败，不当作通过（C3-01）
    let _ = hm_golden::require_golden();
    let mut r = Replay::open("real-bg-duo-206605");
    r.feed_through(24396);
    let offer = r.bg().offer.expect("选择窗口打开时出候选表");
    assert_eq!(offer.kind, BgOfferKind::Trinket);
    let ids: Vec<String> = offer.candidates.iter().map(|c| c.card_id.clone()).collect();
    assert_eq!(
        ids,
        vec![
            "BG30_MagicItem_803".to_string(),
            "BG30_MagicItem_416".into(),
            "BG30_MagicItem_426".into(),
            "BG30_MagicItem_998".into(),
        ]
    );
    assert!(
        offer
            .candidates
            .iter()
            .all(|c| c.stat_id.as_deref() == Some(c.card_id.as_str())),
        "饰品的统计口径 id 就是 cardId"
    );
    assert!(
        offer.candidates.iter().all(|c| !c.name.is_empty()),
        "候选带卡名"
    );

    r.feed_through(24461);
    assert!(r.bg().offer.is_none(), "EntitiesChosen 之后候选表下屏");
    assert!(
        r.tracker.bg.bg_offer_picks.is_empty(),
        "槽位还没换身份：选中项未知，不猜"
    );

    // CHANGE_ENTITY 头在第 24539 行，其后 24540–24578 行是它的标签块；解析器等块结束
    // （下一条顶层行，第 24579 行的 BLOCK_START）才发出这次揭示——喂到 24539 只读到块头
    r.feed_through(24578);
    assert!(
        r.tracker.bg.bg_offer_picks.is_empty(),
        "CHANGE_ENTITY 的标签块还没收尾：揭示尚未发出"
    );
    r.feed_through(24579);
    let picks = r.tracker.bg.bg_offer_picks.clone();
    assert_eq!(picks.len(), 1, "槽位换成候选之一 = 选中");
    assert_eq!(picks[0].chosen, "BG30_MagicItem_426");
    assert_eq!(picks[0].offered.len(), 4);
    assert!(
        r.tracker.bg.bg_offer.is_none(),
        "结算后不再挂着待结算的选择"
    );

    // 局末落库：两次选择都进了战绩（本机统计的来源）
    let rec = &finished("real-bg-duo-206605").records()[0];
    let picks = rec.bg_offer_picks.as_ref().expect("战绩带选择记录");
    let chosen: Vec<&str> = picks.iter().map(|p| p.chosen.as_str()).collect();
    assert_eq!(chosen, ["BG30_MagicItem_426", "BG30_MagicItem_422t"]);
    assert!(picks.iter().all(|p| p.kind == BgOfferKind::Trinket));
    assert_eq!(
        picks[1].offered,
        vec![
            "BG30_MagicItem_420t".to_string(),
            "BG30_MagicItem_422t".into(),
            "BG30_MagicItem_543".into(),
            "BG30_MagicItem_916".into(),
        ]
    );
}

/// WP-4C：普通发现（随从三选一）不是选择统计的对象；没有饰品的老日志战绩里不出现这个键。
#[test]
fn plain_discovers_leave_no_offer_records() {
    // 缺金标目录一律失败，不当作通过（C3-01）
    let _ = hm_golden::require_golden();
    // 第 46107 行 `EntityChoices id=3`：来源未知实体、三张随从
    let mut r = Replay::open("real-bg-duo-206605");
    r.feed_through(46111);
    assert!(r.bg().offer.is_none(), "随从发现不出候选表");
    for case in ["real-bg-139963", "real-bg-36393"] {
        assert!(
            finished(case).records()[0].bg_offer_picks.is_none(),
            "{case}: 没有饰品选择的对局不写 bgOfferPicks"
        );
    }
}

/// IR-B-01：Duo 我方升本不随每场战斗重复。真实 Duo 日志每场战斗都有本地 Player 实体
/// `PLAYER_TECH_LEVEL` 先清 0 再恢复（TagTransferPlayerEnchant 换座位，如第 3257 / 3341 行），
/// Duo 预建副本移出对局时也清 0（第 70189 行起）。只看 GameState 行、本地 Player 的非 0 升高，
/// 真值是 2 本@3、3 本@9、4 本@13；修前固化了 12 条，局末等级还被副本的 0 盖成 0。
#[test]
fn duo_my_tier_ups_ignore_tag_transfer_resets() {
    // 缺金标目录一律失败，不当作通过（C3-01）
    let _ = hm_golden::require_golden();
    let bg = finished("real-bg-duo-206605").bg();
    let me = bg
        .heroes
        .iter()
        .find(|h| h.is_mine == Some(true))
        .expect("我方英雄行");
    let ups: Vec<(i64, i64)> = me
        .tier_ups
        .iter()
        .flatten()
        .map(|u| (u.tier, u.turn))
        .collect();
    assert_eq!(ups, vec![(2, 3), (3, 9), (4, 13)]);
    assert_eq!(me.tech_level, Some(4), "0 不覆盖当前等级");
    // 单人局本来就对：139963 我方 5 条与日志一致（回归护栏）
    let solo = finished("real-bg-139963").bg();
    let solo_me = solo
        .heroes
        .iter()
        .find(|h| h.is_mine == Some(true))
        .expect("我方英雄行");
    let solo_ups: Vec<(i64, i64)> = solo_me
        .tier_ups
        .iter()
        .flatten()
        .map(|u| (u.tier, u.turn))
        .collect();
    assert_eq!(solo_ups, vec![(2, 5), (3, 9), (4, 11), (5, 15), (6, 17)]);
}

/// IR-B-07：Duo 的队伍口径进实时 VM——队友那一行带 `isTeammate`，整块带 `isDuo`（渲染层据此
/// 标出队友、按前二着色）；单人局两者都缺省。
#[test]
fn duo_vm_marks_the_teammate_row() {
    // 缺金标目录一律失败，不当作通过（C3-01）
    let _ = hm_golden::require_golden();
    let r = finished("real-bg-duo-206605");
    let mate_hero = r
        .session
        .hero_card_for_player(3)
        .expect("队友 3 号的英雄")
        .to_owned();
    let bg = r.bg();
    assert_eq!(bg.is_duo, Some(true));
    let mates: Vec<&str> = bg
        .heroes
        .iter()
        .filter(|h| h.is_teammate == Some(true))
        .map(|h| h.hero_card_id.as_str())
        .collect();
    assert_eq!(mates, vec![mate_hero.as_str()], "只有 3 号那一行标队友");
    let me = bg
        .heroes
        .iter()
        .find(|h| h.is_mine == Some(true))
        .expect("我方英雄行");
    assert_eq!(me.is_teammate, None, "自己不标队友");

    let solo = finished("real-bg-139963").bg();
    assert_eq!(solo.is_duo, None);
    assert!(solo.heroes.iter().all(|h| h.is_teammate.is_none()));
}

/// IR-B-09：血线曲线每轮一点（同一轮的商店 / 战斗两次采样合并），整局都在曲线上。
/// 修前上限 16 点、每个 `TURN` 都采样，139963 只剩 TURN 22–32、36393 只剩 TURN 14–24，
/// 前中期掉血完全看不到，同一轮还重复两三根柱。
#[test]
fn hp_curve_covers_the_whole_game_one_point_per_round() {
    // 缺金标目录一律失败，不当作通过（C3-01）
    let _ = hm_golden::require_golden();
    for case in ["real-bg-139963", "real-bg-36393"] {
        let bg = finished(case).bg();
        let curve = bg.hp_curve.unwrap_or_default();
        assert!(curve.len() > 6, "{case}：血线只有 {} 点", curve.len());
        let first = curve.first().map(|p| p.turn);
        assert!(
            first.is_some_and(|t| t <= 2),
            "{case}：血线首点 TURN {first:?}，开局几轮被挤掉了"
        );
        let rounds: Vec<i64> = curve.iter().map(|p| (p.turn + 1) / 2).collect();
        let mut distinct = rounds.clone();
        distinct.dedup();
        assert_eq!(rounds, distinct, "{case}：同一轮只留一点");
    }
}

/// IR2-I2-05：血线只在 `TURN` 采样，最后一场战斗之后没有下一个 `TURN`——结算时补采一点。出局的两局
/// （36393 第 4 名、Duo 206605 第 4 名）曲线末点与英雄表一致是 0 血，不再停在上一轮开战前的血量；
/// 吃鸡的 139963 末点仍是我方 40 血。
#[test]
fn hp_curve_ends_with_the_final_combat() {
    // 缺金标目录一律失败，不当作通过（C3-01）
    let _ = hm_golden::require_golden();
    for (case, want) in [
        ("real-bg-36393", 0),
        ("real-bg-duo-206605", 0),
        ("real-bg-139963", 40),
    ] {
        let bg = finished(case).bg();
        let mine = bg
            .heroes
            .iter()
            .find(|h| h.is_mine == Some(true))
            .expect("我方英雄行");
        assert_eq!(mine.health, want, "{case}：英雄表");
        let last = bg
            .hp_curve
            .as_deref()
            .and_then(|curve| curve.last())
            .map(|p| p.mine);
        assert_eq!(last, Some(want), "{case}：血线末点与英雄表一致");
    }
}

/// NEW-core-data-02：战棋局的构筑 `opp.*` 一律为空（战棋没有构筑意义上的「对手」，L-21）。Duo 日志只有本地 2
/// 与酒馆座位 10 两个 Player 实体，修前 `on_counts` 的 `resolve_opp_pid` 在候选只剩座位 10 时取它：
/// `opp.handSize = 9`、`opp.hand` 是座位 10 HAND 区里「战棋商店8玩家强化」生成的 9 张 0 费酒馆牌。
/// 单人两份一并锁住（修前恰好为空，改法不得让它们多出东西）。
#[test]
fn battlegrounds_opp_vm_is_empty_not_the_tavern_seat() {
    // 缺金标目录一律失败，不当作通过（C3-01）
    let _ = hm_golden::require_golden();
    for case in ["real-bg-duo-206605", "real-bg-139963", "real-bg-36393"] {
        let opp = &finished(case).opp;
        assert_eq!(
            opp.hand_size, 0,
            "{case}：战棋局 opp.handSize 取到了酒馆座位"
        );
        assert!(
            opp.hand.is_empty(),
            "{case}：战棋局 opp.hand 不是任何人的手牌"
        );
        assert_eq!(*opp, OppVM::default(), "{case}：战棋局 opp.* 应整份为空");
    }
}
