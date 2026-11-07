//! 引擎的端到端：把真实竞技场对局整份喂进 [`hm_app::engine::Engine`]，
//! 断言 `state` 帧里出现真实对局态。
//!
//! 跑的是**与实时轮询完全相同的那条路**（`hm_app::watcher::replay_log_file`）：
//!
//! ```text
//! TailState::read_new（真实文件 IO + CatchupLineSplitter 切行）
//!   → hm_core::log::tail::merge_lines_by_time      （Power × LoadingScreen 按日志时间归并）
//!   → hm_core::log::tail::interleave_decks_into_batches （Decks 行按时间插进去）
//!   → Engine::feed_batches → PowerLogParser → Tracker::on_power
//!   → Engine::state_snapshot
//! ```
//!
//! 另有一条验落库链：引擎产出 → `Stores`（`matches.json` / `arena.json`）。
//!
//! **不起窗**：Tauri 壳、窗口、托盘全不碰，只验引擎与 watcher 的纯路径
//! （`--replay <Power.log>` 起壳后走的是同一个函数，人工核对状态页 / 卡组页）。
//!
//! # 为什么这个夹具值得单列
//!
//! `fixtures/golden/power/real-arena-underground-2026-09-10` 在 `hm-golden` 的
//! `tracker_vm.rs` 里被归进「输入未完整导出」桶——金标只导了 Power 侧事件流，
//! 没有 `Decks.log`，于是卡组绑不上，`deck` 与一切由「牌在不在卡组里」派生的字段都失真。
//! 本测试把 `decks.log` / `arena.log` 一并喂进去，**那个缺口在这里补上**：
//! `deck.source == auto`、`deck.code` 等于 Decks.log 里那句
//! `Starting Arena Game With Deck:` 的码，逐项与 `vm.json` 对得上。

use std::path::{Path, PathBuf};
use std::sync::Arc;

use hm_app::engine::Engine;
use hm_app::watcher::replay_log_file;
use hm_core::types::DeckSource;

/// 仓库根（`crates/hm-app/../..`）。
fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("解析仓库根")
}

fn fixture_dir() -> PathBuf {
    repo_root().join("fixtures/golden/power/real-arena-underground-2026-09-10")
}

/// 手动性能基准：空用户目录开存储和卡库，经生产追赶流、引擎、整帧及 WAL 完成闭环。
/// 以真实片段重复组成 ≥50 MiB 输入；不清空操作系统文件缓存，不代表磁盘冷读或 50 MiB 独立对局。
#[test]
#[ignore = "基准：cargo test -p hm-app --release --test replay_e2e catchup_50mib_benchmark -- --ignored --nocapture"]
fn catchup_50mib_benchmark() {
    use hm_app::watcher::{replay_power_stream, ReplayClock, ReplayOut, ReplayRange};
    use std::io::Write as _;
    use std::time::Instant;

    let tmp = tempfile::tempdir().expect("临时目录");
    let input = std::fs::read(fixture_dir().join("input.log")).expect("真实日志");
    let path = tmp.path().join("Power.log");
    let mut writer = std::io::BufWriter::new(std::fs::File::create(&path).expect("建输入"));
    let repeats = (50 * 1024 * 1024_usize).div_ceil(input.len());
    for _ in 0..repeats {
        writer.write_all(&input).expect("写片段");
        if !input.ends_with(b"\n") {
            writer.write_all(b"\n").expect("补换行");
        }
    }
    writer.flush().expect("完成输入");
    drop(writer);
    let size = std::fs::metadata(&path).expect("输入大小").len();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .expect("追赶运行时");
    let started = Instant::now();
    let user = tmp.path().join("user");
    std::fs::create_dir(&user).expect("空用户目录");
    let stores = hm_app::stores::Stores::open(
        hm_app::stores::StorePaths::new(&user, &repo_root().join("data")),
        &hm_app::stores::SettingsSnapshot::default(),
    );
    let cards = stores.load_cards_offline("zhCN");
    let mut engine = Engine::with_local_tz(
        cards,
        "zhCN",
        &rules_dir(),
        hm_data::clock::LocalTz::Fixed(0),
    );
    const ANCHOR: i64 = 1_789_419_600_000;
    engine.reset_session(
        "Hearthstone_2026_09_10_21_35_00",
        ANCHOR,
        hm_core::log::arena::SessionAnchor::default(),
    );
    let opened = started.elapsed();
    let mut reader = std::fs::File::open(&path).expect("打开输入");
    let mut decks = std::fs::read_to_string(fixture_dir().join("decks.log"))
        .expect("卡组日志")
        .lines()
        .map(str::to_owned)
        .collect();
    let tz = engine.local_offset().clone();
    let mut read_bytes = 0;
    runtime
        .block_on(replay_power_stream(
            &mut reader,
            ReplayRange {
                start: 0,
                end: size,
            },
            &mut decks,
            ReplayClock {
                tz: &tz,
                decks_anchor: ANCHOR,
                power_anchor: ANCHOR,
            },
            &mut |out| match out {
                ReplayOut::DayHint(hint) => engine.set_catchup_day_hint(hint),
                ReplayOut::Batches(batches) => engine.feed_catchup_batches(&batches),
                ReplayOut::RestDecks(rest) => engine.feed_decks(&rest),
            },
            &mut |bytes| read_bytes += bytes,
        ))
        .expect("追赶");
    engine.finish_power_catchup();
    let replayed = started.elapsed();
    std::hint::black_box(engine.state_snapshot());
    let drain = engine.drain();
    assert!(!drain.matches.is_empty(), "真实片段产出战绩");
    assert!(drain.matches.iter().all(|(_, catchup)| *catchup));
    let _ = hm_app::drain::deliver_drain(&stores, &drain);
    assert!(
        !stores
            .matches()
            .export_snapshot(false)
            .into_records()
            .0
            .is_empty(),
        "写入 WAL"
    );
    assert_eq!(read_bytes, size);
    println!("50MiB catchup: bytes={size}, repeats={repeats}, open={opened:?}, replay={:?}, persist+frame={:?}, total={:?}",
        replayed-opened, started.elapsed()-replayed, started.elapsed());
}

/// 随包规则表（开发档 = 仓库根的 `data/rules`）。
fn rules_dir() -> PathBuf {
    repo_root().join("data/rules")
}

/// 把夹具复制成一个真实的会话目录（文件名按炉石的来），并**钉死 mtime**。
///
/// mtime 是跨文件归并的日期锚（`anchored_ticks`）：日志行只有日内时刻，
/// 锚点决定它折到哪一天。留着「复制时的当前时间」会让测试在
/// 21:35–21:37 这两分钟里翻车（Decks 折到今天、Power 折到昨天，顺序就反了）。
fn stage_session(tmp: &Path) -> PathBuf {
    let fx = fixture_dir();
    let session = tmp.join("Logs/Hearthstone_2026_09_10_21_35_00");
    std::fs::create_dir_all(&session).expect("建会话目录");
    for (src, dst) in [
        ("input.log", "Power.log"),
        ("decks.log", "Decks.log"),
        ("arena.log", "Arena.log"),
    ] {
        let from = fx.join(src);
        let to = session.join(dst);
        std::fs::copy(&from, &to).unwrap_or_else(|e| panic!("复制 {} 失败：{e}", from.display()));
        // 2026-09-10T23:00:00Z：晚于日志里最后一行（21:5x），同一天
        let stamp = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_789_419_600);
        let f = std::fs::File::options()
            .write(true)
            .open(&to)
            .expect("打开以改 mtime");
        f.set_times(std::fs::FileTimes::new().set_modified(stamp))
            .expect("钉死 mtime");
    }
    session
}

/// 随包 zhCN 快照（`data/cards-snapshot-zhCN.json.gz`）；绝不出网。
fn snapshot_cards(cache_dir: &Path) -> Arc<hm_data::cards::CardsDb> {
    let mut db = hm_data::cards::CardsDb::new(
        cache_dir.to_path_buf(),
        hm_data::cards::db::CardsDbOptions {
            bundled_dir: Some(repo_root().join("data")),
            ..hm_data::cards::db::CardsDbOptions::default()
        },
    );
    db.load(&hm_data::net::http_client::OfflineHttpClient, "zhCN", false);
    assert!(db.count() > 0, "随包快照该读得出卡（{} 张）", db.count());
    Arc::new(db)
}

/// `vm.json` 里这一局的卡组码（Decks.log 的 `Starting Arena Game With Deck:`）。
const EXPECTED_DECK_CODE: &str = "AAEBAd7wBBWe+Qan/Aaq/Abl/galhQe0jwfBjweFlQfSlweLmAf8rwePsQfQsgfTsgftsgeEvQem4Aeo4Aer4Afg9gfm9gcDw/wGp+AH++AHAangBwMA";

#[test]
fn real_arena_game_replays_into_app_state() {
    let tmp = tempfile::tempdir().expect("临时目录");
    let session = stage_session(tmp.path());
    let cards = snapshot_cards(&tmp.path().join("cache"));
    let mut engine = Engine::new(cards, "zhCN", &rules_dir());

    replay_log_file(&mut engine, &session.join("Power.log")).expect("重放");

    let state = engine.state_snapshot();

    // ── 对局 ──
    assert_eq!(
        state.game.result.as_deref(),
        Some("WON"),
        "vm.json 的 game.result"
    );
    assert!(!state.game.in_game, "最后一局已结算");
    assert_eq!(state.game.turn, 12);
    assert_eq!(
        state.game.game_type.as_deref(),
        Some("GT_UNDERGROUND_ARENA")
    );
    assert_eq!(state.game.my_class.as_deref(), Some("WARRIOR"));

    // ── 卡组（金标「输入未完整导出」桶在这里补上）──
    let deck = state.deck.as_ref().expect("绑上了卡组");
    assert!(
        !deck.cards.is_empty(),
        "deck.cards 应非空，实得 {}",
        deck.cards.len()
    );
    assert_eq!(deck.cards.len(), 25, "vm.json 的 deck.cards 条数");
    assert_eq!(deck.source, DeckSource::Auto, "由 Decks.log 自动绑定");
    assert_eq!(deck.code.as_deref(), Some(EXPECTED_DECK_CODE));
    assert_eq!(deck.hero_dbf, Some(79_966));
    assert_eq!(deck.total_remaining, 20);
    assert_eq!(deck.hand_size, 4);

    // 卡库真的接上了：卡名不是回落的 cardId
    let named = deck
        .cards
        .iter()
        .filter(|c| !c.name.is_empty() && c.name != c.card_id)
        .count();
    assert!(named > 20, "卡名应来自 zhCN 快照，实得 {named}/25");

    // ── 对手 / 其余 VM ──
    assert_eq!(state.opp.deck_count, 20, "vm.json 的 opp.deckCount");
    assert!(state.counters.is_some(), "计数器 VM 该有");

    // ── 交给数据面的接口：竞技场事件确实产出了（与生产投递同样分块取走）──
    let mut arena = Vec::new();
    loop {
        let chunk = engine.take_arena_chunk();
        if chunk.is_empty() {
            break;
        }
        assert!(chunk.len() <= hm_app::engine::ARENA_DRAIN_CHUNK);
        arena.extend(chunk);
    }
    assert!(
        !arena.is_empty(),
        "arena.log 该解析出事件交给数据面的 ArenaStore"
    );
    assert_eq!(engine.arena_backlog(), 0, "分块取完之后队列清空");
    assert!(engine.take_arena_chunk().is_empty());

    // ── 交给数据面的接口：战绩投递 ──
    let matches = engine.take_matches();
    assert!(
        !matches.is_empty(),
        "对局结算后该有 MatchRecord 投给数据面的 MatchStore"
    );
    let last = matches.last().expect("有记录");
    assert_eq!(last.0.result, "WON");

    // ── WP-4B（F1-02）：调度记录。真实日志的形态是开局发牌在 BEGIN_MULLIGAN 之前、调度期
    //    先换入后洗回；真值逐张对照 input.log 的 SHOW_ENTITY / ZONE 变化 ──
    let m = last.0.mulligan.as_ref().expect("竞技场局该带调度记录");
    let ids = |list: &[hm_core::types::MatchMulliganCard]| -> Vec<String> {
        list.iter().map(|c| c.card_id.clone()).collect()
    };
    assert_eq!(
        ids(&m.initial),
        ["CAP_105", "TLC_606", "CAP_103", "TIME_715"]
    );
    assert_eq!(ids(&m.replaced), ["TLC_606", "TIME_715"]);
    assert_eq!(
        ids(&m.final_hand),
        ["CAP_105", "CAP_103", "CATA_111", "TLC_600"],
        "第 2 回合抽到的 EDR_454 不算"
    );
    assert!(m.coin, "后手：开局发了 REV_COIN2");
    assert_eq!(m.initial[0].name, "钩手拖曳", "卡名来自 zhCN 快照");
}

/// 规则表接线验收：**规则表驱动**的字段不再是空的。
///
/// 按 `NoRules` 装配时，下面两组的取数路径各自断在规则表上：
///
/// | 字段 | 断在哪 | `NoRules` 下的值 |
/// | --- | --- | --- |
/// | `counters.myCorpses` / `oppCorpses` / `myMaxResources` | `specialCounters.json` 的 `playerCounterTags`（`RulesProvider::player_counter_tag`）把 `TAG_CHANGE` 的玩家标签映到字段上 | 标签全被丢掉，恒 0 |
/// | `grave.pools` | `poolRules.json` 的 `poolKindOf`（`RulesProvider::pool_kind_of`）判一张死牌进不进复活 / 亡语 / 鱼人池 | 三个池全空，`count` 恒 0 |
///
/// 数值逐项取自 `fixtures/golden/power/real-arena-underground-2026-09-10/vm.json`。
#[test]
fn rules_backed_counters_and_pools_fill_in() {
    let tmp = tempfile::tempdir().expect("临时目录");
    let session = stage_session(tmp.path());
    let cards = snapshot_cards(&tmp.path().join("cache"));
    let mut engine = Engine::new(cards, "zhCN", &rules_dir());
    replay_log_file(&mut engine, &session.join("Power.log")).expect("重放");
    let state = engine.state_snapshot();

    // ── 玩家标签表：尸体 / 法力上限 ──
    let counters = state.counters.as_ref().expect("计数器 VM");
    assert_eq!(counters.my_corpses, 7, "vm.json 的 counters.myCorpses");
    assert_eq!(counters.opp_corpses, 2, "vm.json 的 counters.oppCorpses");
    assert_eq!(
        counters.my_max_resources, 10,
        "vm.json 的 counters.myMaxResources"
    );

    // ── 机制池表：复活池 ──
    let pools = state
        .grave
        .as_ref()
        .expect("墓地 VM")
        .pools
        .as_ref()
        .expect("grave.pools 该有（NoRules 时整块是 0）");
    assert_eq!(pools.resurrect.count, 7, "vm.json 的 grave.pools.resurrect");
    assert_eq!(
        pools.resurrect.names,
        vec!["火炮手", "火炮长", "晦鳞巢母"],
        "复活池按 vm.json 的顺序"
    );
    // 另两个池在这一局确实是空的（同样取自 vm.json），一并钉住，免得「非空」断言
    // 被将来某个把所有死牌都算进池的回归蒙混过去
    assert_eq!(pools.deathrattle.count, 0);
    assert_eq!(pools.murloc.count, 0);
}

/// 战棋接线验收：战棋夹具经 `--replay` 跑通，`bg` 面板不再恒空。
///
/// 按 `NoBg` 装配时 `Tracker::bg_vm` 恒 `None`——战棋局整块面板是空的。
/// 这里挑金标里的真实 Duo 局（`real-bg-duo-206605`，HearthSim CC0；B3-18 起取代退役的
/// 合成 Duo 局 `battlegrounds-d309b204a999`），把夹具的 `input.log` 当 `Power.log` 喂。
/// 期望值取自同目录 `vm.json`。
///
/// IR2-B-05：金标超 1 MiB 的文件改存 `.gz`，这份 10 MB 的日志现在是 `input.log.gz`——先解压到
/// 临时会话目录（夹具目录里没有 Decks / Arena 兄弟日志，单独一份 Power.log 与原先等价）。
#[test]
fn battlegrounds_fixture_replays_into_bg_vm() {
    let fx = repo_root().join("fixtures/golden/power/real-bg-duo-206605");
    let tmp = tempfile::tempdir().expect("临时目录");
    let cards = snapshot_cards(&tmp.path().join("cache"));
    let mut engine = Engine::new(cards, "zhCN", &rules_dir());

    let session = tmp.path().join("duo-session");
    std::fs::create_dir_all(&session).expect("建会话目录");
    let power_log = session.join("Power.log");
    let gz = std::fs::read(fx.join("input.log.gz")).expect("读 input.log.gz");
    let plain =
        hm_data::net::http_client::gunzip_limited(&gz, 64 * 1024 * 1024).expect("解压战棋夹具");
    std::fs::write(&power_log, plain).expect("写 Power.log");
    replay_log_file(&mut engine, &power_log).expect("重放战棋夹具");

    let state = engine.state_snapshot();
    let bg = state.bg.as_ref().expect("bg 面板该有（NoBg 时恒 None）");
    assert_eq!(bg.heroes.len(), 8, "vm.json 的 bg.heroes：八名英雄");
    let mine = bg
        .heroes
        .iter()
        .find(|h| h.is_mine == Some(true))
        .expect("八人里有我");
    assert_eq!(mine.hero_card_id, "TB_BaconShop_HERO_15");
    assert_eq!(mine.place, Some(4), "vm.json：Duo 第 4 名");
    // Duo：两名队友的冻结盘面也该在（`complete_frozen_duo_team_boards`）
    let duo = bg.duo_boards.as_ref().expect("vm.json 的 bg.duoBoards");
    assert!(duo.my_teammate.is_some(), "我方队友盘面");
    assert!(duo.opp_teammate.is_some(), "对方队友盘面");
}

/// 序列化出的 `state` 帧就是渲染层拿到的那一份：键名必须是 camelCase 且字段都在。
#[test]
fn replayed_state_serializes_for_the_renderer() {
    let tmp = tempfile::tempdir().expect("临时目录");
    let session = stage_session(tmp.path());
    let cards = snapshot_cards(&tmp.path().join("cache"));
    let mut engine = Engine::new(cards, "zhCN", &rules_dir());
    replay_log_file(&mut engine, &session.join("Power.log")).expect("重放");

    let json = serde_json::to_value(engine.state_snapshot()).expect("序列化");
    assert_eq!(json["game"]["result"], serde_json::json!("WON"));
    assert_eq!(json["deck"]["source"], serde_json::json!("auto"));
    assert_eq!(json["deck"]["code"], serde_json::json!(EXPECTED_DECK_CODE));
    assert!(json["deck"]["cards"]
        .as_array()
        .is_some_and(|a| a.len() == 25));
    // 卡库状态也随帧下发（数据面那份另补 source / build / firestone）
    assert_eq!(json["cardsDb"]["locale"], serde_json::json!("zhCN"));
    assert!(json["cardsDb"]["count"].as_i64().unwrap_or(0) > 0);
    assert_eq!(json["cardsDb"]["status"], serde_json::json!("ready"));
}

/// 落库链：引擎产出 → `Stores`（战绩进 `matches.json`、竞技场事件进 `arena.json`）。
///
/// 走的是 `--replay` / 实时轮询同一条投递函数 [`hm_app::drain::deliver_drain`]，
/// 只是省掉 `AppHandle`（起壳的那一路由 `xvfb-run --smoke --replay` 人工核对）。
#[test]
fn replayed_game_lands_in_the_stores() {
    let tmp = tempfile::tempdir().expect("临时目录");
    let session = stage_session(tmp.path());
    let user_data = tmp.path().join("userData");
    std::fs::create_dir_all(&user_data).expect("建 userData");
    let stores = hm_app::stores::Stores::open(
        hm_app::stores::StorePaths::new(&user_data, &repo_root().join("data")),
        &hm_app::stores::SettingsSnapshot::default(),
    );

    let mut engine = Engine::new(stores.cards_snapshot(), "zhCN", &rules_dir());
    // 卡库快照从随包 gz 装一次（开局码绑定要按 dbfId 反查 cardId）
    let cards = snapshot_cards(&tmp.path().join("cache"));
    engine.set_cards(cards, "zhCN");

    replay_log_file(&mut engine, &session.join("Power.log")).expect("重放");

    assert_eq!(stores.matches_revision(), 0, "投递之前一条都没有");
    let drain = engine.drain();
    assert!(!drain.matches.is_empty(), "该有战绩待投");
    assert!(!drain.arena_events.is_empty(), "该有竞技场事件待投");
    assert!(
        hm_app::drain::deliver_drain(&stores, &drain),
        "投递该报「有变化」"
    );

    // ── 战绩 ──
    assert!(stores.matches_revision() >= 1, "matchesRevision 该被抬起来");
    let rows = stores.matches().export_snapshot(false).into_records().0;
    let last = rows.last().expect("落了一局");
    assert_eq!(last.result, "WON");
    assert_eq!(last.game_type.as_deref(), Some("GT_UNDERGROUND_ARENA"));
    // 真的落了盘：`append_unique` 先写 WAL（`matches.json` 的快照按 WAL v2
    // 的口径在压缩 / 下次开档时才成形，与 TS 同）
    let wal = std::fs::read_to_string(user_data.join("matches.json.wal")).expect("读 WAL");
    assert!(wal.contains("GT_UNDERGROUND_ARENA"), "战绩该进 WAL");

    // ── 竞技场 ──
    assert!(stores.arena_revision() >= 1, "arenaRevision 该被抬起来");
    assert!(
        stores.arena().current().is_some(),
        "Arena.log 该建出进行中的轮次"
    );

    // ── 幂等：同一批再投一次不重复落库（sourceKey 去重）──
    let before = rows.len();
    let _ = hm_app::drain::deliver_drain(&stores, &drain);
    assert_eq!(
        stores
            .matches()
            .export_snapshot(false)
            .into_records()
            .0
            .len(),
        before,
        "同一局不得重复落库"
    );

    // ── 重开一次：WAL 重放，一条不丢（快照 `matches.json` 按 TS 的口径
    //    满 100 条 WAL 才压缩成形，这里只验重放）──
    stores.shutdown();
    let again = hm_app::stores::Stores::open(
        hm_app::stores::StorePaths::new(&user_data, &repo_root().join("data")),
        &hm_app::stores::SettingsSnapshot::default(),
    );
    let reloaded = again.matches().export_snapshot(false).into_records().0;
    assert_eq!(reloaded.len(), before, "重开后战绩条数不变");
    // WP-4B（F1-02）：调度记录经 WAL 重放读回（清洗漏掉这个键，重启后起手就没了）
    let replayed = reloaded
        .last()
        .and_then(|m| m.mulligan.as_ref())
        .expect("调度记录跟着战绩落盘并读回");
    assert_eq!(replayed.initial.len(), 4);
    assert_eq!(replayed.replaced.len(), 2);
    assert!(replayed.coin);
    assert_eq!(
        reloaded.last().map(|m| m.result.clone()).as_deref(),
        Some("WON"),
        "WAL 重放出的还是那一局"
    );
    // 竞技场轮次是整份快照，退出即落盘
    assert!(
        again.arena().current().is_some(),
        "arena.json 该落盘并读得回来"
    );

    // ── 今日战绩切片回喂引擎后，session VM 拿得到这一局 ──
    engine.set_session_rows(Arc::clone(&stores.match_snapshot().session));
    let _ = engine.state_snapshot();
}

/// 没有 `Decks.log` 时也不能崩，只是绑不上卡组（= 金标那一桶的口径）。
#[test]
fn replay_without_decks_log_still_replays_the_game() {
    let tmp = tempfile::tempdir().expect("临时目录");
    let session = stage_session(tmp.path());
    std::fs::remove_file(session.join("Decks.log")).expect("删 Decks.log");
    let cards = snapshot_cards(&tmp.path().join("cache"));
    let mut engine = Engine::new(cards, "zhCN", &rules_dir());
    replay_log_file(&mut engine, &session.join("Power.log")).expect("重放");

    let state = engine.state_snapshot();
    assert_eq!(state.game.result.as_deref(), Some("WON"), "对局照常重放");
    let bound = state.deck.as_ref().is_some_and(|d| d.code.is_some());
    assert!(!bound, "没有 Decks.log 就绑不上卡组码");
}

/// `Power.log` 不存在时给出错误而不是 panic。
#[test]
fn replay_reports_missing_power_log() {
    let tmp = tempfile::tempdir().expect("临时目录");
    let cards = snapshot_cards(&tmp.path().join("cache"));
    let mut engine = Engine::new(cards, "zhCN", &rules_dir());
    let err = replay_log_file(&mut engine, &tmp.path().join("nope/Power.log")).expect_err("该报错");
    assert!(err.to_string().contains("Power.log"), "{err}");
}

/// UI-MULL-1：真机缺陷 #9 那局的 LoadingScreen 时序（`CREATE_GAME` 20:25:01.742 → 进入 GAMEPLAY +2.350 s →
/// `OnFadeInComplete()` +8.390 s）平移到本夹具的 `CREATE_GAME`（21:37:31.548），BEGIN_MULLIGAN 紧随开局。
/// 按实时口径逐批喂：淡入之前的每一帧都不贴留牌舞台（哪怕没有门就会贴），淡入之后调度期贴，调度结束收起。
const DEFECT9_LOADING_SCREEN: &str = "\
D 21:36:50.0000000 LoadingScreen.OnSceneLoaded() - prevMode=HUB currMode=DRAFT
D 21:37:31.0276103 LoadingScreen.OnScenePreUnload() - prevMode=DRAFT nextMode=GAMEPLAY m_phase=INVALID
D 21:37:33.8979062 LoadingScreen.OnSceneLoaded() - prevMode=DRAFT currMode=GAMEPLAY
D 21:37:37.8853283 LoadingScreen.HackWaitThenStartTransitionEffects() - START
D 21:37:37.8853283 LoadingScreen.FadeOut()
D 21:37:38.9191154 LoadingScreen.OnFadeOutComplete()
D 21:37:38.9191154 LoadingScreen.FadeIn()
D 21:37:39.9374669 LoadingScreen.OnFadeInComplete()
";

#[test]
fn mulligan_stage_waits_for_the_client_table_fade_in() {
    use hm_app::watcher::{merge_poll_batches, PollLines};
    use hm_core::overlay_vm::{overlay_vm, ClientTable, OverlayFlags, OverlayInput};

    const ANCHOR: i64 = 1_789_419_600_000;
    let tmp = tempfile::tempdir().expect("临时目录");
    let session = stage_session(tmp.path());
    let read = |name: &str| -> Vec<String> {
        let bytes = std::fs::read(session.join(name)).expect("读会话日志");
        String::from_utf8_lossy(&bytes)
            .lines()
            .map(str::to_owned)
            .collect()
    };
    let loading: Vec<String> = DEFECT9_LOADING_SCREEN.lines().map(str::to_owned).collect();
    let (power, decks) = (read("Power.log"), read("Decks.log"));
    let cards = snapshot_cards(&tmp.path().join("cache"));
    let mut engine = Engine::with_local_tz(
        cards,
        "zhCN",
        &rules_dir(),
        hm_data::clock::LocalTz::Fixed(0),
    );
    engine.reset_session(
        "Hearthstone_2026_09_10_21_35_00",
        ANCHOR,
        hm_core::log::arena::SessionAnchor::default(),
    );
    let batches = merge_poll_batches(
        &engine.local_offset().clone(),
        PollLines {
            power: &power,
            loading: &loading,
            decks: &decks,
        },
        [ANCHOR; 3],
    );

    let stage = |engine: &mut Engine, table: ClientTable| {
        let s = engine.state_snapshot();
        overlay_vm(&OverlayInput {
            game: &s.game,
            hs: &s.hs,
            deck: s.deck.as_ref(),
            opp: &s.opp,
            has_bg: s.bg.is_some(),
            arena_draft_ui: false,
            client_table: table,
            flags: OverlayFlags::default(),
        })
        .panels
        .mulligan_stage
    };
    let (mut faded_in, mut held_back, mut shown_after) = (false, 0, 0);
    for batch in &batches {
        engine.feed_batches(std::slice::from_ref(batch), false);
        faded_in |= batch
            .lines
            .iter()
            .any(|l| l.contains("LoadingScreen.OnFadeInComplete()"));
        let table = engine.client_table();
        let shown = stage(&mut engine, table);
        if faded_in {
            assert_eq!(table, ClientTable::Ready);
            shown_after += usize::from(shown);
        } else {
            assert!(!shown, "牌桌淡入之前不贴留牌舞台（{table:?}）");
            held_back += usize::from(stage(&mut engine, ClientTable::Unknown));
        }
    }
    assert!(faded_in, "夹具的淡入行进了归并");
    assert!(
        held_back > 0,
        "淡入之前已有 BEGIN_MULLIGAN 的帧（没有门就会贴）"
    );
    assert!(shown_after > 0, "淡入之后、调度结束之前贴");
    let table = engine.client_table();
    assert!(!stage(&mut engine, table), "调度结束（对局已结算）收起");
}

/// 行首 `HH:MM:SS` 平移 `delta_s` 秒（按 24 h 取模；小数秒不动）。
fn shift_log_text(text: &str, delta_s: i64) -> String {
    let mut out = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        let b = line.as_bytes();
        let parsed = (b.len() >= 10 && b[1] == b' ' && b[4] == b':' && b[7] == b':')
            .then(|| {
                let num = |r: std::ops::Range<usize>| line[r].parse::<i64>().ok();
                Some((num(2..4)?, num(5..7)?, num(8..10)?))
            })
            .flatten();
        match parsed {
            Some((h, m, s)) => {
                let t = ((h * 60 + m) * 60 + s + delta_s).rem_euclid(24 * 3600);
                out.push_str(&format!(
                    "{}{:02}:{:02}:{:02}{}",
                    &line[..2],
                    t / 3600,
                    (t / 60) % 60,
                    t % 60,
                    &line[10..]
                ));
            }
            None => out.push_str(line),
        }
    }
    out
}

/// A1-06 ③ / B1-14：生产注入点（`Engine::with_local_tz` → Tracker / 竞技场解析器 /
/// `replay_log_file` 的 tail 归并）在 `LocalTz::Fixed(480)` 下端到端跑一遍。
///
/// 对局平移到本地 19:52 → 19:56，LoadingScreen 19:50 进场、21:00 离场，四个文件的 mtime
/// 都钉在本地 22:31（= 14:31Z）。归并锚点若不换进墙钟帧（CR-03 回退），21:00 的离场会被
/// 折到前一天、排到对局之前——对局打完后没有离场清场，`game.result` 留在 WON。
#[test]
fn utc8_replay_merges_on_wall_clock_and_stamps_local_epoch() {
    let fx = fixture_dir();
    let tmp = tempfile::tempdir().expect("临时目录");
    let session = tmp.path().join("Logs/Hearthstone_2026_09_10_19_50_00");
    std::fs::create_dir_all(&session).expect("建会话目录");
    let shift = -(3600 + 45 * 60);
    for (src, dst) in [
        ("input.log", "Power.log"),
        ("decks.log", "Decks.log"),
        ("arena.log", "Arena.log"),
    ] {
        let text = std::fs::read_to_string(fx.join(src)).expect("读夹具");
        std::fs::write(session.join(dst), shift_log_text(&text, shift)).expect("写夹具");
    }
    std::fs::write(
        session.join("LoadingScreen.log"),
        "D 19:50:00.0000000 LoadingScreen.OnSceneLoaded() - prevMode=HUB currMode=GAMEPLAY\n\
         D 21:00:00.0000000 LoadingScreen.OnSceneLoaded() - prevMode=GAMEPLAY currMode=HUB\n",
    )
    .expect("写 LoadingScreen.log");
    // 本地 2026-09-10 22:31（UTC+8）= 14:31Z
    let stamp =
        std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_788_998_400 + 14 * 3600 + 31 * 60);
    for name in ["Power.log", "Decks.log", "Arena.log", "LoadingScreen.log"] {
        std::fs::File::options()
            .write(true)
            .open(session.join(name))
            .expect("打开以改 mtime")
            .set_times(std::fs::FileTimes::new().set_modified(stamp))
            .expect("钉死 mtime");
    }
    let cards = snapshot_cards(&tmp.path().join("cache"));
    let mut engine = Engine::with_local_tz(
        cards,
        "zhCN",
        &rules_dir(),
        hm_data::clock::LocalTz::Fixed(480),
    );
    replay_log_file(&mut engine, &session.join("Power.log")).expect("重放");

    let state = engine.state_snapshot();
    assert!(
        state.game.result.is_none(),
        "21:00 的离场在对局之后：结算已被清场（实得 {:?}）",
        state.game.result
    );
    let matches = engine.take_matches();
    assert_eq!(matches.len(), 1, "对局照常结算：{matches:?}");
    let rec = &matches[0].0;
    assert_eq!(rec.result, "WON");
    assert_eq!(
        rec.deck_code.as_deref(),
        Some(EXPECTED_DECK_CODE),
        "卡组照常绑上"
    );
    // 实时口径锚「现在」，日期随跑测时刻而变；日内时刻必须是**本地** 19:56:38.948
    let day = 24 * 3_600_000;
    let local_tod = (rec.ts + 8 * 3_600_000).rem_euclid(day);
    assert_eq!(
        local_tod,
        ((19 * 60 + 56) * 60 + 38) * 1000 + 948,
        "战绩 ts 必须按注入的 UTC+8 折日（ts = {}）",
        rec.ts
    );
}
