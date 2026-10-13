//! 存储层的 `AppHandle` 编排段（WP-2C W2 / P2-4，切法 B5；L3 服务）：常驻后台任务（flush 循环、卡库加载 /
//! 补丁日追更、开窗后的一次性修复、云统计循环、竞技场职业分表按需拉、战棋榜循环）与引擎卡库同步。
//!
//! 原样搬自 `src/stores.rs`（原「后台任务（Tauri 侧）」一节）；stores.rs 暂留 `pub use`，调用方不改。
//! 存储侧的阻塞体（[`refresh_cloud_stats_blocking`]、`refresh_leaderboard_blocking`、
//! [`current_arena_hero_class`]）与出网装配（`build_http_client`）仍在 stores.rs。
//! 搬迁不改锁、本模块不持新锁（方案 §5「锁序」）：取锁口径与原位置逐处相同，锁序见 stores.rs 模块头。

use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::Arc;

use tauri::{AppHandle, Manager as _};

use hm_core::log::arena::ArenaEvent as CoreArenaEvent;
use hm_data::cards::db::CardsDb;
use hm_data::clock::{Clock, LocalTz};
use hm_data::cloud::orchestrate::startup_delay_ms;

use crate::context::AppContext;
use crate::stores::{
    current_arena_hero_class, lock_or_recover, read_text_lossy, refresh_cloud_stats_blocking,
    refresh_leaderboard_blocking, spawn_archetype_backfill, FirestoneRefreshOutcome,
    SettingsSnapshot, Stores, CLOUD_REFRESH_INTERVAL_MS, LEADERBOARD_TICK_MS, STORE_FLUSH_TICK_MS,
};

/// 取当前设置快照（短暂进一次 `Ctx` 锁）。
fn settings_snapshot(app: &AppHandle) -> SettingsSnapshot {
    app.try_state::<AppContext>()
        .map(|ctx| ctx.with(|c| SettingsSnapshot::of(&c.settings)))
        .unwrap_or_default()
}

fn stores_of(app: &AppHandle) -> Option<Arc<Stores>> {
    app.try_state::<AppContext>().map(|ctx| ctx.stores())
}

/// 把 `Stores` 当前的只读卡库快照挂进对局引擎。
///
/// `Arc` 身份没变就什么也不做——`Tracker` 的 `refresh_names` 与 `BgOps` 的池缓存
/// 都按这个身份判失效，白推一次等于白丢一次缓存。
pub fn sync_engine_cards(app: &AppHandle, locale: &str) {
    let Some(ctx) = app.try_state::<AppContext>() else {
        return;
    };
    let snapshot = ctx.stores().cards_snapshot();
    let loc = locale.to_string();
    // 只取引擎锁（S5：引擎不在 `Ctx` 里）
    ctx.engine().with(|e| {
        if !Arc::ptr_eq(&e.cards(), &snapshot) {
            e.set_cards(snapshot, &loc);
        }
    });
}

/// 把最近一轮云刷新拿到的竞技场发现池挂进对局引擎（TS `refreshCloudStats` 里的
/// `tracker.setArenaDiscoverIds(arenaDiscover)`，CR-56）。还没拿到过就不动（与 TS 同：只在非空时设）。
pub fn sync_engine_arena_discover(stores: &Stores, engine: &mut crate::engine::Engine) {
    apply_arena_discover(engine, stores.arena_discover_ids().as_deref());
}

fn apply_arena_discover(engine: &mut crate::engine::Engine, ids: Option<&[String]>) {
    if let Some(ids) = ids.filter(|v| !v.is_empty()) {
        engine.tracker_mut().set_arena_discover_ids(Some(ids));
    }
}

/// 卡库改过之后：重建只读快照（读磁盘，**在 `Ctx` 锁之外**）再推给对局引擎。
pub fn push_cards_snapshot(app: &AppHandle, locale: &str) {
    let Some(ctx) = app.try_state::<AppContext>() else {
        return;
    };
    ctx.stores().refresh_cards_snapshot(locale);
    sync_engine_cards(app, locale);
}

/// 起全部常驻后台任务（`app::boot_runtime` 调用）。
pub fn spawn_store_tasks(app: &AppHandle) {
    // B4-16：卡图缓存启动整理（按上限淘汰 + 清崩溃残留的临时图），阻塞线程里做
    if let Some(stores) = stores_of(app) {
        tauri::async_runtime::spawn_blocking(move || {
            let (evicted, temps) = stores.with_art(|art| art.startup_sweep());
            if evicted + temps > 0 {
                tracing::info!("[card-art] 启动整理：淘汰 {evicted} 张、清临时文件 {temps} 个");
            }
        });
    }
    spawn_flush_loop(app);
    load_cards_on_ready(app);
    run_deferred_store_boot(app);
    sync_cloud_stats(app);
    spawn_leaderboard_loop(app);
    // WP-4A（F1-03）：历史战绩离线回填对手原型（只补缺，后台一次）
    if let Some(stores) = stores_of(app) {
        spawn_archetype_backfill(stores);
    }
}

/// 写盘防抖 + 竞技场静默窗 + 重试队列的统一节拍。
///
/// 每拍经 supervisor 隔离 panic（A2-08，`LoopId::StoreFlush`）：旧实现里 `finish_contains`
/// 之类一旦 panic，循环永久退出，此后竞技场 / 品质的脏数据只剩退出时的 shutdown 落盘。
pub fn spawn_flush_loop(app: &AppHandle) {
    use crate::supervise::{LoopId, Tick};
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        let mut ticker =
            tokio::time::interval(std::time::Duration::from_millis(STORE_FLUSH_TICK_MS));
        // 退避 / 休眠后不补拍（C6）。用 Delay：每拍至少隔满一个节拍，
        // `since_retry` 按拍数折算的重试间隔不被补拍压短
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut since_retry = 0u32;
        loop {
            ticker.tick().await;
            let Some(ctx) = handle.try_state::<AppContext>() else {
                continue;
            };
            if ctx.with(|c| c.is_quitting) {
                return;
            }
            let stores = ctx.stores();
            let host = LiveFlushHost {
                handle: &handle,
                ctx: &ctx,
            };
            let tick = ctx
                .supervisor()
                .tick_async(
                    LoopId::StoreFlush,
                    crate::logging::now_ms,
                    store_flush_tick(&host, &stores, &mut since_retry),
                )
                .await;
            if let Tick::Panicked { backoff_ms } = tick {
                // 私有状态重建：重投计数从头数
                since_retry = 0;
                tokio::time::sleep(std::time::Duration::from_millis(backoff_ms)).await;
            }
        }
    });
}

/// flush 一拍对宿主的依赖（A2-08）。构筑云刷新只能经同步的
/// [`FlushHost::spawn_constructed_cloud_refresh`]「另起」：一拍里没有可 await 的云刷新 future，
/// 也拿不到 `AppHandle` 去直接跑 [`refresh_cloud_stats`]。生产实现是 [`LiveFlushHost`]，单测用记录桩。
pub(crate) trait FlushHost {
    /// 设置里开着云统计吗（`cloudStatsEnabled`）。
    fn cloud_stats_enabled(&self) -> bool;
    /// 另起任务跑一轮构筑云刷新，**同步返回**、不等它（A2-08）。
    fn spawn_constructed_cloud_refresh(&self);
    /// 推一帧。
    fn broadcast(&self);
}

/// [`FlushHost`] 的生产实现：`AppHandle` + `AppContext`。
struct LiveFlushHost<'a> {
    handle: &'a AppHandle,
    ctx: &'a AppContext,
}

impl FlushHost for LiveFlushHost<'_> {
    fn cloud_stats_enabled(&self) -> bool {
        self.ctx.with(|c| c.settings.flag("cloudStatsEnabled"))
    }

    fn spawn_constructed_cloud_refresh(&self) {
        spawn_constructed_cloud_refresh(self.handle);
    }

    fn broadcast(&self) {
        crate::bus::broadcast(self.handle);
    }
}

/// 存储 flush 循环的一拍。
pub(crate) async fn store_flush_tick(
    host: &impl FlushHost,
    stores: &Arc<Stores>,
    since_retry: &mut u32,
) {
    // 构筑卡组刷新的 500 ms 合并窗：到期另起任务跑，不在本循环里 await（A2-08）
    if stores.constructed_refresh_due(Clock::System.now_ms()) && host.cloud_stats_enabled() {
        host.spawn_constructed_cloud_refresh();
    }
    let flushed = stores.flush_arena_contains();
    // 卡库下载进度变了：推一帧（C2-06；本循环 250 ms 一拍，下载期间最多 4 帧/s）
    let cards_progress = stores.take_cards_progress_dirty();
    // 离线快照模式 / 国服兜底可用性翻转：推一帧，状态页「网络」行跟上（WP-4F）
    let net_changed = stores.take_net_health_dirty();
    let stores_bg = Arc::clone(stores);
    let _ = tauri::async_runtime::spawn_blocking(move || stores_bg.flush_dirty()).await;
    *since_retry += 1;
    // 每 ~30 s 试一次重投（磁盘恢复后队列要能自己走完）
    if *since_retry >= 120 {
        *since_retry = 0;
        let stores_bg = Arc::clone(stores);
        let _ =
            tauri::async_runtime::spawn_blocking(move || stores_bg.retry_pending_matches()).await;
    }
    if flushed || cards_progress || net_changed {
        host.broadcast();
    }
}

/// 构筑卡组刷新到期：另起任务跑一轮云统计（A2-08）。
///
/// 一轮是 7 个以上端点顺序出网（单端点超时 15 s）；旧实现在 flush 循环里 await 它，这期间
/// 竞技场 contains 静默窗不提交、竞技场 / 品质脏数据不落盘、重试队列不重投。并发的另一轮
/// 由 `cloud_refreshing` 去重（[`refresh_cloud_stats`] 开头直接返回）。
fn spawn_constructed_cloud_refresh(handle: &AppHandle) {
    let handle = handle.clone();
    tauri::async_runtime::spawn(async move {
        refresh_cloud_stats(&handle).await;
    });
}

/// 启动后异步加载卡库（TS `loadCardsOnReady`）。
pub fn load_cards_on_ready(app: &AppHandle) {
    let Some(stores) = stores_of(app) else { return };
    let smoke = app.try_state::<AppContext>().is_some_and(|c| c.smoke());
    let settings = settings_snapshot(app);
    let locale = CardsDb::locale_of(&settings.lang).to_string();
    let has_cache = stores.with_cards(|db| db.has_cache(&locale));
    if !hm_data::cards::db::cards_load_on_ready(smoke, has_cache) {
        // 有新鲜缓存：只从缓存里读一次，不打网
        let stores_bg = Arc::clone(&stores);
        let loc = locale.clone();
        let handle = app.clone();
        tauri::async_runtime::spawn_blocking(move || {
            stores_bg.load_cards_cache_only(&loc);
            // 冷启动那一份快照已经由 `app::install_engine` 装上，这里不必再推；
            // 竞技场挂起的开局码 / 稀有度折叠照样要补一轮（C2-03 / C2-10）
            if stores_bg.retry_pending_arena_decks() {
                crate::bus::broadcast(&handle);
            }
        });
        return;
    }
    if stores.cards_loading.swap(true, Ordering::AcqRel) {
        return;
    }
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        let stores_bg = Arc::clone(&stores);
        let loc = locale.clone();
        let _ = tauri::async_runtime::spawn_blocking(move || {
            let http = stores_bg.http();
            stores_bg.load_cards(http.as_ref(), &loc, false);
            // L5：标准系列从官网卡牌库派生；失败保留内置常量
            stores_bg.refresh_standard_sets(http.as_ref(), false);
        })
        .await;
        stores.cards_loading.store(false, Ordering::Release);
        // 卡库整份换新 → 只读快照换新 → 推给 Tracker（卡名 / 池子随之刷新）
        push_cards_snapshot(&handle, &locale);
        // 竞技场：挂起的开局码重投 + 稀有度折叠补做（C2-03 / C2-10）
        stores.retry_pending_arena_decks();
        crate::bus::broadcast(&handle);
    });
}

/// 补丁日自检（B2-09 / F2-15）：游戏客户端 build 高于卡库 build 时后台刷新卡库。
///
/// 旧实现卡库只在启动与手动「刷新卡库」时探 build：常驻托盘 / 开机自启时整天不会再探，
/// 新卡以 `#dbf`、0 费出现，状态页仍是绿的。这里每帧（[`crate::bus::flush_now`]）问一次，
/// 真正出网由 [`Stores::claim_cards_catchup`] 节流；HearthstoneJSON 还没跟上时这一轮只探 build、
/// 不下载，30 min 后再探（为同一个游戏 build 等过 12 h 后改 3 h，IR-C-09-r1）。数据源一有更新的
/// build 就按它的 build 目录下载（[`hm_data::cards::db::load_cards_phased`]）。界面经
/// `cardsDb.gameBuild` 提示「卡库落后」。
pub fn ensure_cards_current(app: &AppHandle) {
    let Some(ctx) = app.try_state::<AppContext>() else {
        return;
    };
    if ctx.smoke() {
        return;
    }
    let stores = ctx.stores();
    // 引擎发布的事实（S5：不取锁）
    let game_build = ctx.engine().facts().build_number;
    stores.note_game_build(game_build);
    if !stores.claim_cards_catchup(Clock::System.now_ms()) {
        return;
    }
    if stores.cards_loading.swap(true, Ordering::AcqRel) {
        return;
    }
    let locale = CardsDb::locale_of(&settings_snapshot(app).lang).to_string();
    tracing::info!(
        "[cards] 游戏 build {:?} 高于卡库 build，后台刷新卡库",
        game_build
    );
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        let stores_bg = Arc::clone(&stores);
        let loc = locale.clone();
        let replaced = tauri::async_runtime::spawn_blocking(move || {
            let http = stores_bg.http();
            stores_bg.load_cards(http.as_ref(), &loc, false)
        })
        .await
        // 任务 panic：按「换过」处理（照旧换快照），不因为少推一次而让引擎停在旧库
        .unwrap_or(true);
        stores.cards_loading.store(false, Ordering::Release);
        // IR-C-09：线上 build 没变 / 暂时连不上 / 新卡表被拒收时卡表原样——不换只读快照、不重推引擎
        // （旧实现每 30 min 换一次快照，引擎池缓存全作废）；状态帧照常广播（latestBuild / 下次重试时刻）
        if replaced {
            push_cards_snapshot(&handle, &locale);
            // 竞技场：挂起的开局码重投 + 稀有度折叠补做（C2-03 / C2-10，卡库刷新入口之一）
            stores.retry_pending_arena_decks();
        }
        crate::bus::broadcast(&handle);
    });
}

/// 开窗后的一次性后台任务：`arena-repaired-v3`（TS `runDeferredStoreBoot`）。
pub fn run_deferred_store_boot(app: &AppHandle) {
    let Some(stores) = stores_of(app) else { return };
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        let stores_bg = Arc::clone(&stores);
        let firestone = tauri::async_runtime::spawn_blocking(move || {
            stores_bg.refresh_firestone_pack_from_install()
        })
        .await
        .unwrap_or_else(|error| {
            FirestoneRefreshOutcome::Failed(format!("Firestone refresh task failed: {error}"))
        });
        let firestone_updated = firestone.updated();
        match &firestone {
            FirestoneRefreshOutcome::Updated {
                version,
                related_sources,
                groups,
            } => {
                tracing::info!(
                    "[firestone] local pack {version} applied: related={related_sources}, groups={groups}"
                );
                let locale = CardsDb::locale_of(&settings_snapshot(&handle).lang);
                sync_engine_cards(&handle, locale);
            }
            FirestoneRefreshOutcome::Skipped(diagnostic) => {
                tracing::debug!("[firestone] refresh skipped: {diagnostic}");
            }
            FirestoneRefreshOutcome::Failed(diagnostic) => {
                tracing::warn!("[firestone] pack refresh failed: {diagnostic}");
            }
        }
        // 修复下面可能要等 Logs 根出现，Firestone 的结果先推出去
        if firestone_updated {
            crate::bus::broadcast(&handle);
        }
        if stores.paths().arena_repair_flag.exists() {
            return;
        }
        // 缺陷 #2（A1-07）：修复扫的是 Logs **根**。旧实现取 `watcher_logs_dir`——那是 watcher 已绑定的
        // **会话目录**，在它下面列不出 `Hearthstone_*`，空跑一遍就写了标记；watcher 还没绑定时回落安装目录，
        // 而开窗这一刻安装目录探测（进程探测循环）常常还没跑完，于是空串直接返回、不写标记，本次运行也不再试。
        // 现在根拿不到就隔一会再取，直到取到或应用退出
        let logs_root = loop {
            let Some((install, quitting)) = handle
                .try_state::<AppContext>()
                .map(|ctx| ctx.with(|c| (c.hs_install_dir.clone(), c.is_quitting)))
            else {
                return;
            };
            if quitting {
                return;
            }
            let dev = std::env::var("HEARTHMATE_LOGS_DIR").ok();
            if let Some(root) =
                crate::hs_path::hs_logs_root_dir(dev.as_deref(), &install, std::path::Path::is_dir)
            {
                break root;
            }
            tokio::time::sleep(std::time::Duration::from_millis(ARENA_REPAIR_ROOT_RETRY_MS)).await;
        };
        let stores_bg = Arc::clone(&stores);
        let repaired = tauri::async_runtime::spawn_blocking(move || {
            repair_arena_once(&stores_bg, &logs_root.to_string_lossy())
        })
        .await
        .unwrap_or(false);
        if repaired {
            stores.bump_arena_revision();
            crate::bus::broadcast(&handle);
        }
    });
}

/// 一次性修复取不到 Logs 根时的重取间隔（缺陷 #2：首次安装、炉石还没建过 `Logs`，或开窗时安装目录尚未探测到）。
const ARENA_REPAIR_ROOT_RETRY_MS: u64 = 10_000;

/// 一次性历史修复（`arena-repaired-v3` 标记幂等，TS `repairArenaFromLogsAsync`）。
///
/// 每个会话：Arena.log 按与实时 catchup **同一份会话锚**（`hs_path::arena_session_anchor`：目录名 +
/// mtime + 跨日预扫，P2-13）重放，再读同会话的 Decks.log 把竞技场开局码重绑到轮次上（D3，A1-07）。
///
/// `logs_root` 是 Logs **根**（下面是 `Hearthstone_*` 会话目录），不是会话目录。根在、但没有可修的会话
/// （没有会话 / 都没有 Arena.log）也照样写标记（`files=0`），之后不再每次启动扫描（缺陷 #2）。
pub(crate) fn repair_arena_once(stores: &Stores, logs_root: &str) -> bool {
    let flag = stores.paths().arena_repair_flag.clone();
    let root = (!logs_root.is_empty()).then(|| PathBuf::from(logs_root));
    if !hm_data::arena::repair::should_repair_arena_from_logs(flag.exists(), root.as_deref()) {
        return false;
    }
    let Some(root) = root else { return false };
    let (dirs, _truncated) = hm_data::arena::repair::list_arena_session_dirs(
        &root,
        hm_data::arena::repair::DEFAULT_SESSION_LIMIT,
    );
    let mut files = 0usize;
    let mut codes = 0usize;
    for dir in dirs {
        let arena_log = dir.join("Arena.log");
        // B4-13：炉石日志尾行可能被截在多字节字符中间，按有损解码读，别整份跳过
        let Some(text) = read_text_lossy(&arena_log) else {
            // 缺陷 #2：没有 Arena.log 的会话照样读 Decks.log。开局码按 Deck ID 只落到 `draft:<id>` 那一轮
            // （对不上的只挂起、不猜），能可靠对上的存量轮次也补上 deckCodes
            if let Some(decks) = read_text_lossy(&dir.join("Decks.log")) {
                codes += stores.with_arena(|store| {
                    hm_data::arena::repair::replay_decks_log_text(store, &decks)
                });
            }
            continue;
        };
        let mut parser = hm_core::log::arena::ArenaLogParser::new()
            .with_local_offset(LocalTz::System.local_offset());
        // 与实时 catchup 同一份会话锚（含跨日预扫 `scan_catchup_day_rollbacks`，A1-07）：
        // 多日会话的历史轮次时间不再偏早，同一条选牌两边算出同一个时刻（B3-15 按事件去重靠它）
        parser.reset_with_anchor(Some(crate::hs_path::arena_session_anchor(&dir)));
        let now = Clock::System.now_ms();
        let events: Vec<CoreArenaEvent> = text
            .lines()
            .flat_map(|line| parser.handle_line(line, true, now))
            .collect();
        // Arena.log 之后再喂 Decks.log：轮次已建好，开局码直接落到对应轮（D3，A1-07）。
        // 与 Arena.log 同口径有损读 + 重试（IR-B-03）：炉石正在写的最新会话尾部常截在多字节字符中间，
        // 严格 UTF-8 会整份丢掉、该会话轮次拿不到开局码
        let decks_text = read_text_lossy(&dir.join("Decks.log"));
        codes += stores.with_arena(|store| {
            hm_data::arena::repair::replay_arena_events(store, &events, true);
            store.end_replay_session();
            decks_text.as_deref().map_or(0, |text| {
                hm_data::arena::repair::replay_decks_log_text(store, text)
            })
        });
        files += 1;
    }
    {
        // 经落盘闸（IR2-H-03）：flush 循环可能有一份锁外作业在途，旧快照不能晚于这次落地
        let _io = lock_or_recover(&stores.arena_io);
        stores.with_arena(|a| {
            a.normalize_all_picks();
            a.flush();
        });
    }
    // C3-12：标记写不进去只会让下次启动再修一遍（幂等），但要留痕
    if let Err(e) = std::fs::write(
        &flag,
        format!("{}\nfiles={files}\ncodes={codes}\n", Clock::System.now_ms()),
    ) {
        tracing::warn!("[arena] 一次性修复标记写入失败（下次启动会再修一遍）：{e}");
    }
    files > 0 || codes > 0
}

/* ───────────────────────── 云统计编排 ───────────────────────── */

/// 设置开关驱动（TS `syncCloudStats`）：按磁盘缓存年龄决定首刷延迟，之后固定 12 h。
pub fn sync_cloud_stats(app: &AppHandle) {
    let Some(stores) = stores_of(app) else { return };
    let settings = settings_snapshot(app);
    stores.apply_cloud_settings(&settings);
    // 关云统计也要让旧循环退出，故在判开关之前起新代际
    let epoch = stores.revisions.begin_cloud_loop();
    if !settings.cloud_stats_enabled {
        crate::bus::broadcast(app);
        return;
    }
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        let Some(stores) = stores_of(&handle) else {
            return;
        };
        let stores_bg = Arc::clone(&stores);
        let age = tauri::async_runtime::spawn_blocking(move || {
            // 读盘在工作副本上做，不占服务锁
            let c = stores_bg.cloud_working_copy().service;
            c.prune_cache(
                hm_data::cloud::service::CLOUD_CACHE_PRUNE_AGE_MS,
                Clock::System.now_ms() as f64,
            );
            c.oldest_cache_age_ms()
        })
        .await
        .ok()
        .flatten();
        let delay = startup_delay_ms(age).max(0) as u64;
        tokio::time::sleep(std::time::Duration::from_millis(delay)).await;
        loop {
            if !stores.revisions.cloud_loop_current(epoch) {
                return;
            }
            refresh_cloud_stats(&handle).await;
            // 同一把 `cloud_state` 读锁、同一持锁范围（[`Stores::with_cloud_state`]）
            let wait = stores.with_cloud_state(|state| {
                if state.retry.fail_count() > 0 {
                    // 退避由 refresh 里推进；这里只取当前该等多久
                    hm_data::cloud::parse::cloud_retry_backoff_ms(
                        state.retry.fail_count() - 1,
                        hm_data::cloud::parse::CLOUD_STATS_RETRY_MS,
                        hm_data::cloud::parse::CLOUD_RETRY_MAX_MS,
                    )
                } else {
                    CLOUD_REFRESH_INTERVAL_MS
                }
            });
            tokio::time::sleep(std::time::Duration::from_millis(wait.max(1000) as u64)).await;
        }
    });
}

/* ───────────────────── 竞技场职业分表（按需拉） ───────────────────── */

/// 按当前英雄职业补拉竞技场职业分表（TS `ensureArenaClassStats`）。
///
/// TS 在 `flushState` 里 fire-and-forget 地调它；这里同样不阻塞广播——
/// 缺表判定在锁内做完（廉价），真正要出网才起 `spawn_blocking`。
///
/// P2-9：普通 / 地下**各判各的**。上游常见「一个 200 一个 404」，用「有一份就不再拉」
/// 会让另一份在整个 TTL 周期里永远补不上。
pub fn ensure_arena_class_stats(app: &AppHandle) {
    let Some(stores) = stores_of(app) else { return };
    let settings = settings_snapshot(app);
    if !settings.cloud_stats_enabled {
        return;
    }
    let Some(class_ctx) = current_arena_hero_class(&stores)
        .and_then(|k| hm_data::arena_pick_score::arena_class_context(Some(&k)))
    else {
        return;
    };
    let slice = settings.cloud_slice();
    let time = slice
        .arena_time_slice
        .clone()
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| "last-patch".to_string());
    let key = format!("{class_ctx}@{time}");
    let Some((need_normal, need_ug)) = stores.claim_arena_class_fetch(&class_ctx, &key) else {
        return;
    };
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        let stores_bg = Arc::clone(&stores);
        let ctx_key = class_ctx.clone();
        let fetched = tauri::async_runtime::spawn_blocking(move || {
            let http = stores_bg.http();
            // 锁外在工作副本上出网，回来再提交（AR-01 / FN-D-02）
            let mut round = stores_bg.cloud_working_copy();
            let normal = need_normal
                .then(|| {
                    round
                        .service
                        .arena_card_stats(http.as_ref(), "arena", &ctx_key)
                })
                .flatten();
            let ug = need_ug
                .then(|| {
                    round
                        .service
                        .arena_card_stats(http.as_ref(), "underground", &ctx_key)
                })
                .flatten();
            Some((round, normal, ug))
        })
        .await
        .ok()
        .flatten();
        let Some((round, normal, ug)) = fetched else {
            return;
        };
        let fetched = (normal, ug);
        let committed = stores.commit_cloud_round(round, false, || {
            stores.finish_arena_class_fetch(
                &class_ctx,
                &key,
                (need_normal, need_ug),
                fetched,
                Clock::System.now_ms(),
            )
        });
        if committed == Some(true) {
            stores.bump_arena_revision();
            crate::bus::broadcast(&handle);
        }
    });
}

/// 拉一轮云统计（TS `refreshCloudStats`）。
pub async fn refresh_cloud_stats(app: &AppHandle) {
    let Some(stores) = stores_of(app) else { return };
    if stores.cloud_refreshing.swap(true, Ordering::AcqRel) {
        return;
    }
    let stores_bg = Arc::clone(&stores);
    let settings = settings_snapshot(app);
    let done = tauri::async_runtime::spawn_blocking(move || {
        refresh_cloud_stats_blocking(&stores_bg, &settings)
    })
    .await
    .unwrap_or(false);
    stores.cloud_refreshing.store(false, Ordering::Release);
    if done {
        // 竞技场派生系列可能换过快照（`apply_arena_discover_pool`）
        sync_engine_cards(app, CardsDb::locale_of(&settings_snapshot(app).lang));
        // 先取出发现池再进引擎锁（持着存储锁不得取引擎）
        let discover = stores.arena_discover_ids();
        if let Some(ctx) = app.try_state::<AppContext>() {
            ctx.engine()
                .with(|e| apply_arena_discover(e, discover.as_deref()));
        }
        crate::bus::broadcast(app);
    }
}

/* ───────────────────────── 战棋榜 ───────────────────────── */

/// 战棋榜：只在战棋对局里刷，每区最多 4 页，成功后 60 min 内不再刷。
pub fn spawn_leaderboard_loop(app: &AppHandle) {
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        let mut ticker =
            tokio::time::interval(std::time::Duration::from_millis(LEADERBOARD_TICK_MS));
        // 退避 / 休眠后不补拍（C6）：休眠唤醒后只补一拍，不连发一串刷榜
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            ticker.tick().await;
            let Some(ctx) = handle.try_state::<AppContext>() else {
                continue;
            };
            if ctx.with(|c| c.is_quitting) {
                return;
            }
            // 模式判定在退避判定之前：非战棋时连时间戳都不该被碰
            // C1-05 / S5：读引擎发布的事实，不取 `Ctx`、不等引擎锁
            let (bg_present, game_type) = ctx.engine().facts().bg_leaderboard_probe();
            if !hm_data::cloud::orchestrate::bg_leaderboard_wanted(bg_present, game_type.as_deref())
            {
                continue;
            }
            let stores = ctx.stores();
            let now = Clock::System.now_ms();
            // B3-11：Duo 局查 Duo 榜；手上的榜模式不符时不等退避，立即重拉
            let duo = hm_core::game_type::is_battlegrounds_duo(game_type.as_deref());
            let blocked = stores.with_cloud_state(|s| {
                s.leaderboard_duo == duo
                    && hm_data::cloud::orchestrate::bg_leaderboard_refresh_blocked(
                        now,
                        s.leaderboard_fetched_at,
                        s.leaderboard_failed_at,
                    )
            });
            if blocked {
                continue;
            }
            let stores_bg = Arc::clone(&stores);
            let ok = tauri::async_runtime::spawn_blocking(move || {
                refresh_leaderboard_blocking(&stores_bg, now, duo)
            })
            .await
            .unwrap_or(false);
            if ok {
                crate::bus::broadcast(&handle);
            }
        }
    });
}
