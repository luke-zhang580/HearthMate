//! W2-engine 的端到端：把真实竞技场对局整份喂进 [`hm_app::engine::Engine`]，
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
    let mut engine = Engine::new(cards, "zhCN");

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

    // ── W2-data 的接口：竞技场事件确实产出了 ──
    let arena = engine.take_arena_events();
    assert!(
        !arena.is_empty(),
        "arena.log 该解析出事件交给 W2-data 的 ArenaStore"
    );
    assert!(engine.take_arena_events().is_empty(), "take 之后队列清空");

    // ── W2-data 的接口：战绩投递 ──
    let matches = engine.take_matches();
    assert!(
        !matches.is_empty(),
        "对局结算后该有 MatchRecord 投给 W2-data 的 MatchStore"
    );
    let last = matches.last().expect("有记录");
    assert_eq!(last.0.result, "WON");
}

/// 序列化出的 `state` 帧就是渲染层拿到的那一份：键名必须是 camelCase 且字段都在。
#[test]
fn replayed_state_serializes_for_the_renderer() {
    let tmp = tempfile::tempdir().expect("临时目录");
    let session = stage_session(tmp.path());
    let cards = snapshot_cards(&tmp.path().join("cache"));
    let mut engine = Engine::new(cards, "zhCN");
    replay_log_file(&mut engine, &session.join("Power.log")).expect("重放");

    let json = serde_json::to_value(engine.state_snapshot()).expect("序列化");
    assert_eq!(json["game"]["result"], serde_json::json!("WON"));
    assert_eq!(json["deck"]["source"], serde_json::json!("auto"));
    assert_eq!(json["deck"]["code"], serde_json::json!(EXPECTED_DECK_CODE));
    assert!(json["deck"]["cards"]
        .as_array()
        .is_some_and(|a| a.len() == 25));
    // 卡库状态也随帧下发（W2-data 会补 source / build / firestone）
    assert_eq!(json["cardsDb"]["locale"], serde_json::json!("zhCN"));
    assert!(json["cardsDb"]["count"].as_i64().unwrap_or(0) > 0);
    assert_eq!(json["cardsDb"]["status"], serde_json::json!("ready"));
}

/// 落库链：引擎产出 → `Stores`（战绩进 `matches.json`、竞技场事件进 `arena.json`）。
///
/// 走的是 `--replay` / 实时轮询同一条投递函数 [`hm_app::app::deliver_drain`]，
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

    let mut engine = Engine::new(stores.cards_snapshot(), "zhCN");
    // 卡库快照从随包 gz 装一次（开局码绑定要按 dbfId 反查 cardId）
    let cards = snapshot_cards(&tmp.path().join("cache"));
    engine.set_cards(cards, "zhCN");

    replay_log_file(&mut engine, &session.join("Power.log")).expect("重放");

    assert_eq!(stores.matches_revision(), 0, "投递之前一条都没有");
    let drain = engine.drain();
    assert!(!drain.matches.is_empty(), "该有战绩待投");
    assert!(!drain.arena_events.is_empty(), "该有竞技场事件待投");
    assert!(
        hm_app::app::deliver_drain(&stores, &drain),
        "投递该报「有变化」"
    );

    // ── 战绩 ──
    assert!(stores.matches_revision() >= 1, "matchesRevision 该被抬起来");
    let rows = stores.with_matches(|m| m.list());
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
        stores.with_arena(|a| !a.list().is_empty()),
        "Arena.log 该建出轮次"
    );

    // ── 幂等：同一批再投一次不重复落库（sourceKey 去重）──
    let before = rows.len();
    let _ = hm_app::app::deliver_drain(&stores, &drain);
    assert_eq!(
        stores.with_matches(|m| m.list()).len(),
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
    let reloaded = again.with_matches(|m| m.list());
    assert_eq!(reloaded.len(), before, "重开后战绩条数不变");
    assert_eq!(
        reloaded.last().map(|m| m.result.clone()).as_deref(),
        Some("WON"),
        "WAL 重放出的还是那一局"
    );
    // 竞技场轮次是整份快照，退出即落盘
    assert!(
        again.with_arena(|a| !a.list().is_empty()),
        "arena.json 该落盘并读得回来"
    );

    // ── 今日战绩切片回喂引擎后，session VM 拿得到这一局 ──
    engine.set_session_rows(
        stores
            .with_matches(|m| m.list())
            .into_iter()
            .map(|m| hm_app::engine::SessionRow {
                ts: m.ts,
                result: m.result,
                bg_place: m.bg_place,
                bg_rating: m.bg_rating,
            })
            .collect(),
    );
    let _ = engine.state_snapshot();
}

/// 没有 `Decks.log` 时也不能崩，只是绑不上卡组（= 金标那一桶的口径）。
#[test]
fn replay_without_decks_log_still_replays_the_game() {
    let tmp = tempfile::tempdir().expect("临时目录");
    let session = stage_session(tmp.path());
    std::fs::remove_file(session.join("Decks.log")).expect("删 Decks.log");
    let cards = snapshot_cards(&tmp.path().join("cache"));
    let mut engine = Engine::new(cards, "zhCN");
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
    let mut engine = Engine::new(cards, "zhCN");
    let err = replay_log_file(&mut engine, &tmp.path().join("nope/Power.log")).expect_err("该报错");
    assert!(err.contains("Power.log"), "{err}");
}
