//! 存储层的 `AppHandle` 编排段（服务层）：常驻后台任务（flush 循环、卡库加载 /
//! 补丁日追更、开窗后的 Firestone 本地包刷新、云统计循环、竞技场职业分表按需拉、战棋榜循环）与引擎卡库同步。
//!
//! 存储侧的阻塞体（[`refresh_cloud_stats_blocking`]、`refresh_leaderboard_blocking`、
//! [`current_arena_hero_class`]）与出网装配由 `stores` 提供；本模块调度任务并发布结果。
//! 锁顺序与跨线程等待边界见 `stores` 模块头，网络作业不放进存储内容锁。

use std::sync::Arc;

use tauri::{AppHandle, Manager as _};

use hm_data::cards::db::CardsDb;
use hm_data::clock::Clock;
use hm_data::cloud::orchestrate::startup_delay_ms;

use crate::context::AppContext;
use crate::engine_host::EngineFacts;
use crate::stores::{
    current_arena_hero_class, refresh_cloud_stats_blocking, refresh_leaderboard_blocking,
    spawn_archetype_backfill, FirestoneRefreshOutcome, SettingsSnapshot, Stores,
    LEADERBOARD_TICK_MS, STORE_FLUSH_TICK_MS,
};

/// 取当前设置快照（短暂进一次 `Ctx` 锁）。
fn settings_snapshot(app: &AppHandle) -> SettingsSnapshot {
    app.try_state::<AppContext>()
        .map(|ctx| ctx.read_settings(|c| SettingsSnapshot::of(&c.settings)))
        .unwrap_or_default()
}

fn stores_of(app: &AppHandle) -> Option<Arc<Stores>> {
    app.try_state::<AppContext>().map(|ctx| ctx.stores())
}

/// 把 `Stores` 当前的只读卡库快照挂进对局引擎。
///
/// `Arc` 身份没变就什么也不做——`Tracker` 的 `refresh_names` 与 `BgOps` 的池缓存
/// 都按这个身份判失效，白推一次等于白丢一次缓存。语言取快照自己的（工作库加载时已按当时的设置语言选定）。
pub fn sync_engine_cards(app: &AppHandle) {
    let Some(ctx) = app.try_state::<AppContext>() else {
        return;
    };
    let (revision, snapshot) = ctx.stores().cards_snapshot_with_revision();
    let locale = snapshot.locale.clone();
    ctx.engine().set_cards(revision, snapshot, locale);
}

/// 把最近一轮竞技场发现样本、补丁号及传说卡牌包参考表交给对局引擎。
pub fn sync_engine_arena_discover(stores: &Stores, engine: &mut crate::engine::Engine) {
    if let Some(samples) = stores.arena_discover_samples() {
        engine
            .tracker_mut()
            .set_arena_discover_samples(&samples.card_ids, samples.patch);
    }
    let (normal, underground) = stores.arena_legendary_buckets();
    if normal.is_some() || underground.is_some() {
        engine.tracker_mut().set_arena_bucket_references(
            normal.unwrap_or_default(),
            underground.unwrap_or_default(),
        );
    }
}

/// 将卡库服务已发布的快照同步给竞技场与对局引擎。
pub fn push_cards_snapshot(app: &AppHandle) {
    let Some(ctx) = app.try_state::<AppContext>() else {
        return;
    };
    ctx.stores().refresh_cards_snapshot();
    sync_engine_cards(app);
    let stores = ctx.stores();
    let handle = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        if stores.backfill_match_classes() > 0 {
            crate::bus::broadcast(&handle);
        }
    });
}

/// 起全部常驻后台任务（`app::boot_runtime` 调用）。
pub fn spawn_store_tasks(app: &AppHandle) {
    // 卡图缓存启动整理（按上限淘汰 + 清崩溃残留的临时图），阻塞线程里做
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
    // 历史战绩离线回填对手原型（只补缺，后台一次）
    if let Some(stores) = stores_of(app) {
        spawn_archetype_backfill(stores);
    }
}

/// 写盘防抖 + 竞技场静默窗 + 重试队列的统一节拍。
///
/// 每拍经 supervisor 隔离 panic（`LoopId::StoreFlush`）：旧实现里 `finish_contains`
/// 之类一旦 panic，循环永久退出，此后竞技场 / 品质的脏数据只剩退出时的 shutdown 落盘。
pub fn spawn_flush_loop(app: &AppHandle) {
    use crate::supervise::{LoopId, Tick};
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        let mut ticker =
            tokio::time::interval(std::time::Duration::from_millis(STORE_FLUSH_TICK_MS));
        // 退避 / 休眠后不补拍。用 Delay：每拍至少隔满一个节拍，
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
                    hm_data::clock::system_now_ms,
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

/// flush 一拍对宿主的依赖。构筑云刷新只能经同步的
/// [`FlushHost::spawn_constructed_cloud_refresh`]「另起」：一拍里没有可 await 的云刷新 future，
/// 也拿不到 `AppHandle` 去直接跑 [`refresh_cloud_stats`]。生产实现是 [`LiveFlushHost`]，单测用记录桩。
pub(crate) trait FlushHost {
    /// 设置里开着云统计吗（`cloudStatsEnabled`）。
    fn cloud_stats_enabled(&self) -> bool;
    /// 另起任务跑一轮构筑云刷新，**同步返回**、不等它。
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
        self.ctx
            .read_settings(|c| c.settings.flag("cloudStatsEnabled"))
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
    // 构筑卡组刷新的 500 ms 合并窗：到期另起任务跑，不在本循环里 await
    if stores.constructed_refresh_due(Clock::System.now_ms()) && host.cloud_stats_enabled() {
        host.spawn_constructed_cloud_refresh();
    }
    let flushed = stores.flush_arena_contains();
    // 卡库下载进度变了：推一帧（本循环 250 ms 一拍，下载期间最多 4 帧/s）
    let cards_progress = stores.take_cards_progress_dirty();
    // 离线快照模式 / 国服兜底可用性翻转：推一帧，状态页「网络」行跟上
    let net_changed = stores.take_net_health_dirty();
    let stores_bg = Arc::clone(stores);
    crate::supervise::blocking("[stores] 脏数据落盘", move || stores_bg.flush_dirty()).await;
    *since_retry += 1;
    // 每 ~30 s 试一次重投（磁盘恢复后队列要能自己走完）
    if *since_retry >= 120 {
        *since_retry = 0;
        let stores_bg = Arc::clone(stores);
        crate::supervise::blocking("[matches] 待写战绩重投", move || {
            stores_bg.retry_pending_matches()
        })
        .await;
    }
    if flushed || cards_progress || net_changed {
        host.broadcast();
    }
}

/// 构筑卡组刷新到期：另起任务跑一轮云统计。
///
/// 一轮是 7 个以上端点顺序出网（单端点超时 15 s）；旧实现在 flush 循环里 await 它，这期间
/// 竞技场 contains 静默窗不提交、竞技场 / 品质脏数据不落盘、重试队列不重投。并发的另一轮
/// 由 CloudService 的整轮单飞与补刷窗口去重。
fn spawn_constructed_cloud_refresh(handle: &AppHandle) {
    let handle = handle.clone();
    tauri::async_runtime::spawn(async move {
        refresh_cloud_stats(&handle).await;
    });
}

/// 启动后异步加载卡库。
pub fn load_cards_on_ready(app: &AppHandle) {
    let Some(stores) = stores_of(app) else { return };
    let smoke = app.try_state::<AppContext>().is_some_and(|c| c.smoke());
    let settings = settings_snapshot(app);
    let locale = CardsDb::locale_of(&settings.lang).to_string();
    let has_cache = stores.cards_have_cache(&locale);
    if !hm_data::cards::db::cards_load_on_ready(smoke, has_cache) {
        // 有新鲜缓存：只从缓存里读一次，不打网
        let stores_bg = Arc::clone(&stores);
        let loc = locale.clone();
        let handle = app.clone();
        tauri::async_runtime::spawn_blocking(move || {
            stores_bg.load_cards_cache_only(&loc);
            // 冷启动那一份快照已经由 `app::install_engine` 装上，这里不必再推；
            // 竞技场挂起的开局码 / 稀有度折叠照样要补一轮
            if stores_bg.retry_pending_arena_decks() {
                crate::bus::broadcast(&handle);
            }
        });
        return;
    }
    let Some(claim) = stores.claim_cards_load() else {
        return;
    };
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        let stores_bg = Arc::clone(&stores);
        let replaced = crate::supervise::blocking_logged("[cards] 启动加载卡库", move || {
            let http = stores_bg.http();
            let cards_changed = stores_bg.load_cards(http.as_ref(), &locale, false);
            // 标准系列从官网卡牌库派生；失败保留内置常量
            let sets_changed = stores_bg.refresh_standard_sets(http.as_ref(), false);
            cards_changed || sets_changed
        })
        .await
        .unwrap_or(false);
        drop(claim);
        // 卡库整份换新 → 只读快照换新 → 推给 Tracker（卡名 / 池子随之刷新）
        if replaced {
            push_cards_snapshot(&handle);
        }
        // 竞技场：挂起的开局码重投 + 稀有度折叠补做
        stores.retry_pending_arena_decks();
        crate::bus::broadcast(&handle);
    });
}

/// 补丁日自检：游戏客户端 build 高于卡库 build 时后台刷新卡库。
///
/// 旧实现卡库只在启动与手动「刷新卡库」时探 build：常驻托盘 / 开机自启时整天不会再探，
/// 新卡以 `#dbf`、0 费出现，状态页仍是绿的。这里每帧（[`crate::bus::flush_now`]）问一次，
/// 真正出网由 [`Stores::claim_cards_catchup`] 节流；HearthstoneJSON 还没跟上时这一轮只探 build、
/// 不下载，30 min 后再探（为同一个游戏 build 等过 12 h 后改 3 h）。数据源一有更新的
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
    // 引擎发布的事实（不排引擎线程队列；短持 FrameHub 发布槽读锁）
    let game_build = ctx.engine().facts().build_number;
    stores.note_game_build(game_build);
    if !stores.claim_cards_catchup(Clock::System.now_ms()) {
        return;
    }
    let Some(claim) = stores.claim_cards_load() else {
        return;
    };
    let locale = CardsDb::locale_of(&settings_snapshot(app).lang).to_string();
    tracing::info!(
        "[cards] 游戏 build {:?} 高于卡库 build，后台刷新卡库",
        game_build
    );
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        let stores_bg = Arc::clone(&stores);
        let replaced =
            crate::supervise::blocking_logged("[cards] 补丁日刷新卡库", move || {
                let http = stores_bg.http();
                stores_bg.load_cards(http.as_ref(), &locale, false)
            })
            .await
            // 任务 panic / 被取消：按「换过」处理（照旧换快照），不因为少推一次而让引擎停在旧库
            .unwrap_or(true);
        drop(claim);
        // 线上 build 没变 / 暂时连不上 / 新卡表被拒收时卡表原样——不换只读快照、不重推引擎
        // （旧实现每 30 min 换一次快照，引擎池缓存全作废）；状态帧照常广播（latestBuild / 下次重试时刻）
        if replaced {
            push_cards_snapshot(&handle);
            // 竞技场：挂起的开局码重投 + 稀有度折叠补做（卡库刷新入口之一）
            stores.retry_pending_arena_decks();
        }
        crate::bus::broadcast(&handle);
    });
}

/// 切语言后按新语言重载卡库：出网的那一半放后台，拉完推一份新快照给引擎
/// （卡名随语言变），再试一轮待绑定的竞技场开局码。
///
/// 加载闸里按 [`Stores::set_cards_locale`] 记下的语言加载，已在排队的旧请求轮到时同样按新语言加载。
/// 已有一轮加载在跑时不领取标记、照样排队：那一轮开始时选定的可能还是旧语言。
pub fn reload_cards_for_language(app: &AppHandle, lang: &str) {
    let Some(stores) = stores_of(app) else { return };
    let locale = CardsDb::locale_of(lang).to_string();
    stores.set_cards_locale(&locale);
    let claim = stores.claim_cards_load();
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        let stores_bg = Arc::clone(&stores);
        crate::supervise::blocking_logged("[cards] 切换语言后重载卡库", move || {
            let http = stores_bg.http();
            stores_bg.load_cards(http.as_ref(), &locale, false);
        })
        .await;
        drop(claim);
        push_cards_snapshot(&handle);
        // 竞技场：挂起的开局码重投 + 稀有度折叠补做
        stores.retry_pending_arena_decks();
        crate::bus::broadcast(&handle);
    });
}

/// 开窗后的一次性后台任务：从炉石安装目录刷新 Firestone 参考包。
pub fn run_deferred_store_boot(app: &AppHandle) {
    let Some(stores) = stores_of(app) else { return };
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        let firestone = tauri::async_runtime::spawn_blocking(move || {
            stores.refresh_firestone_pack_from_install()
        })
        .await
        .unwrap_or_else(|error| {
            FirestoneRefreshOutcome::Failed(format!("Firestone refresh task failed: {error}"))
        });
        match &firestone {
            FirestoneRefreshOutcome::Updated {
                version,
                related_sources,
                groups,
            } => {
                tracing::info!(
                    "[firestone] local pack {version} applied: related={related_sources}, groups={groups}"
                );
                sync_engine_cards(&handle);
            }
            FirestoneRefreshOutcome::Skipped(diagnostic) => {
                tracing::debug!("[firestone] refresh skipped: {diagnostic}");
            }
            FirestoneRefreshOutcome::Failed(diagnostic) => {
                tracing::warn!("[firestone] pack refresh failed: {diagnostic}");
            }
        }
        if firestone.updated() {
            crate::bus::broadcast(&handle);
        }
    });
}

/* ───────────────────────── 云统计编排 ───────────────────────── */

/// 设置开关驱动：未装载数据时立即恢复缓存；已有数据时按缓存年龄安排后续刷新。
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
    if let Some(ctx) = app.try_state::<AppContext>() {
        let engine = ctx.engine().snapshot();
        let input = crate::state::ConstructedCloudKeys::from_snapshot(&engine.snapshot)
            .into_cloud_input(engine.cards.as_deref());
        stores.schedule_constructed_refresh(input, Clock::System.now_ms());
    }
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        let Some(stores) = stores_of(&handle) else {
            return;
        };
        let stores_bg = Arc::clone(&stores);
        let age = crate::supervise::blocking_logged("[cloud] 预读统计缓存", move || {
            stores_bg.cloud().prepare_cache(Clock::System.now_ms())
        })
        .await
        .flatten();
        let delay = startup_delay_ms(age).max(0) as u64;
        tracing::info!(delay_ms = delay, "[cloud] 启动统计加载调度");
        tokio::time::sleep(std::time::Duration::from_millis(delay)).await;
        loop {
            if !stores.revisions.cloud_loop_current(epoch) {
                return;
            }
            refresh_cloud_stats(&handle).await;
            let wait = stores.cloud().retry_delay_ms();
            tokio::time::sleep(std::time::Duration::from_millis(wait.max(1000) as u64)).await;
        }
    });
}

/* ───────────────────── 竞技场职业分表（按需拉） ───────────────────── */

/// 局内使用对局日志确认的赛制和职业，局外为当前选秀英雄预取职业分表。
pub(crate) fn claim_arena_class_stats(
    stores: &Stores,
    facts: &EngineFacts,
    now: i64,
) -> Option<hm_data::cloud::runtime::ArenaClassFetch> {
    use hm_data::arena_pick_score::arena_class_context;

    let cloud = stores.cloud();
    if facts.in_game {
        let (mode, hero) = facts.arena_meta_keys.as_ref()?;
        let class = arena_class_context(hero.as_deref())?;
        let power_id = facts.arena_hero_power.clone().or_else(|| {
            let run = stores.arena().current()?;
            let run_cls = current_arena_hero_class(stores)?;
            (arena_class_context(Some(&run_cls)).as_deref() == Some(class.as_str()))
                .then_some(run.hero_power_card_id)?
        });
        if let Some(power_ctx) = power_id.as_deref().and_then(|power| {
            stores.with_cards(|db| {
                hm_data::arena::view::normalized_arena_hero_power_context(
                    db,
                    hero.as_deref(),
                    Some(power),
                )
            })
        }) {
            if let Some(fetch) =
                cloud.claim_arena_class_fetch_for_mode(&power_ctx, Some(*mode), now)
            {
                return Some(fetch);
            }
        }
        cloud.claim_arena_class_fetch_for_mode(&class, Some(*mode), now)
    } else {
        if let Some(power_ctx) = crate::stores::current_arena_hero_power_context(stores) {
            if let Some(fetch) = cloud.claim_arena_class_fetch(&power_ctx, now) {
                return Some(fetch);
            }
        }
        let class = arena_class_context(current_arena_hero_class(stores).as_deref())?;
        cloud.claim_arena_class_fetch(&class, now)
    }
}

/// 按当前英雄职业补拉竞技场职业分表。
///
/// 每次推帧后的钩子里调（`app::after_flush_now`），不阻塞广播——
/// 缺表判定在锁内做完（廉价），真正要出网才起 `spawn_blocking`。
///
/// 普通 / 地下**各判各的**。上游常见「一个 200 一个 404」，用「有一份就不再拉」
/// 会让另一份在整个 TTL 周期里永远补不上。
pub fn ensure_arena_class_stats(app: &AppHandle, facts: &EngineFacts) {
    let Some(stores) = stores_of(app) else { return };
    let Some(fetch) = claim_arena_class_stats(&stores, facts, Clock::System.now_ms()) else {
        return;
    };
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        let stores_bg = Arc::clone(&stores);
        let changed =
            crate::supervise::blocking_logged("[cloud] 竞技场职业分表", move || {
                stores_bg.cloud().refresh_arena_class(
                    fetch,
                    stores_bg.http().as_ref(),
                    Clock::System.now_ms(),
                )
            })
            .await
            .unwrap_or(false);
        if changed {
            stores.bump_arena_revision();
            crate::bus::broadcast(&handle);
        }
    });
}

/// 拉一轮云统计。
pub async fn refresh_cloud_stats(app: &AppHandle) {
    let Some(stores) = stores_of(app) else { return };
    let stores_bg = Arc::clone(&stores);
    let cached = crate::supervise::blocking_logged("[cloud] 装载构筑聚合缓存", move || {
        stores_bg
            .cloud()
            .prime_constructed_cache(Clock::System.now_ms())
    })
    .await
    .unwrap_or(false);
    if cached {
        crate::bus::broadcast(app);
    }
    let stores_bg = Arc::clone(&stores);
    crate::supervise::blocking_logged("[cloud] 云统计刷新", move || {
        refresh_cloud_stats_blocking(&stores_bg);
    })
    .await;
    // 全局发现池不受云统计切片代际约束：统计结果过期时，已发布卡池仍需同步给引擎。
    sync_engine_cards(app);
    let discover = stores.arena_discover_samples();
    let (buckets_normal, buckets_ug) = stores.arena_legendary_buckets();
    if let Some(ctx) = app.try_state::<AppContext>() {
        ctx.engine().set_discover(discover);
        ctx.engine()
            .set_arena_legendary_buckets(buckets_normal, buckets_ug);
    }
    crate::bus::broadcast(app);
}

/* ───────────────────────── 战棋榜 ───────────────────────── */

/// 战棋榜：只在战棋对局里刷，每区最多 4 页，成功后 60 min 内不再刷。
pub fn spawn_leaderboard_loop(app: &AppHandle) {
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        let mut ticker =
            tokio::time::interval(std::time::Duration::from_millis(LEADERBOARD_TICK_MS));
        // 退避 / 休眠后不补拍：休眠唤醒后只补一拍，不连发一串刷榜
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
            // 读引擎发布的事实，不取 `Ctx`、不排引擎线程的队
            let (bg_present, game_type) = ctx.engine().facts().bg_leaderboard_probe();
            if !hm_data::cloud::orchestrate::bg_leaderboard_wanted(bg_present, game_type.as_deref())
            {
                continue;
            }
            let stores = ctx.stores();
            let now = Clock::System.now_ms();
            // Duo 局查 Duo 榜；手上的榜模式不符时不等退避，立即重拉
            let duo = hm_contract::game_type::is_battlegrounds_duo(game_type.as_deref());
            if !stores.cloud().leaderboard_due(now, duo) {
                continue;
            }
            let stores_bg = Arc::clone(&stores);
            let ok = crate::supervise::blocking_logged("[cloud] 战棋榜刷新", move || {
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
