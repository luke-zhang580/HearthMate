//! 云统计领域状态与提交边界。网络及缓存 IO 在工作副本上执行，发布只共享不可变 Arc。
//! 配置代际保护统计提交；发现池和排行榜拥有独立生命周期，不随统计开关清空。
use super::orchestrate::{CloudRefreshOutcome, CloudRetryState, CloudRoundAction};
use super::parse::{
    ArenaCardCloudStat, ArenaClassCloudStat, BgHeroCloudStat, CloudFetchSizes,
    ConstructedArchetypeCloudStat, ConstructedSelection,
};
use super::service::{ArchetypeRefreshInputs, ArenaDiscoverSamples, CloudStatsService};
use super::slices::CloudSlice;
use crate::meta::{MetaStatsDb, MetaStatsSource};
use crate::net::http_client::HttpClient;
use crate::sync::{lock, recover};
use indexmap::IndexMap;
use std::sync::{Arc, Mutex, RwLock};

pub type ArenaClassTable = IndexMap<String, ArenaCardCloudStat>;
pub const ARENA_CLASS_FETCH_COOLDOWN_MS: i64 = 30 * 60 * 1000;
/// 云统计的内存态（各表、时间戳与退避状态收在一起）。
#[derive(Debug, Clone, Default)]
pub struct CloudState {
    pub bg_heroes: Option<Arc<IndexMap<String, BgHeroCloudStat>>>,
    /// 战棋饰品选取后平均名次 / 选取率（Firestone，云统计开关下）
    pub bg_trinkets: Option<Arc<IndexMap<String, super::bg_trinkets::BgTrinketCloudStat>>>,
    pub arena_cards: Option<Arc<ArenaClassTable>>,
    pub arena_ug_cards: Option<Arc<ArenaClassTable>>,
    pub arena_class_normal: Option<Arc<IndexMap<String, ArenaClassCloudStat>>>,
    pub arena_class_ug: Option<Arc<IndexMap<String, ArenaClassCloudStat>>>,
    /// Windows of the two class overview tables, which can refresh independently.
    pub arena_class_normal_time: String,
    pub arena_class_ug_time: String,
    /// 职业分表：`职业键 → 卡表`，按当前英雄职业按需拉。
    pub arena_by_class_normal: IndexMap<String, Arc<ArenaClassTable>>,
    pub arena_by_class_ug: IndexMap<String, Arc<ArenaClassTable>>,
    /// 在途的职业分表拉取键（`职业@时间切片`）；空 = 没有在跑的。
    pub arena_class_fetch_key: String,
    /// 同键补拉也有独立编号：整轮刷新失效旧请求后，晚到结果不能冒充下一次认领。
    arena_class_request_id: u64,
    pub arena_class_time_slice: String,
    /// 职业分表拉取失败的时刻：键 `arena|职业@时间切片` / `underground|…`，
    /// [`ARENA_CLASS_FETCH_COOLDOWN_MS`] 内不再出网。
    pub arena_class_failed_at: IndexMap<String, i64>,
    pub archetypes: Option<Arc<IndexMap<String, ConstructedArchetypeCloudStat>>>,
    pub constructed_loaded: bool,
    /// At least one refresh for the currently requested deck and slice has finished.
    pub constructed_fetch_complete: bool,
    pub constructed_format: String,
    pub constructed_selection: Option<ConstructedSelection>,
    pub constructed_mulligan:
        Arc<IndexMap<String, hm_core::overlay_stage::ConstructedMulliganStageStat>>,
    /// 构筑云统计的刷新键：牌表 + 切片 + 环境 + 职业的合成键。
    pub constructed_deck_key: String,
    /// 构筑云统计诊断：已记过「构筑云统计本轮无数据」的刷新键（同一键只记一次）。
    pub constructed_miss_logged: String,
    /// 下一轮构筑刷新要用的入参（由引擎侧的当前卡组 / 对局推出来）。
    pub constructed_input: ConstructedInput,
    /// 当前云端 meta 实际成功提交时的完整上下文；排下一请求不会改写它。
    pub constructed_meta_input: Option<ConstructedInput>,
    pub stats_updated_at: Option<f64>,
    pub stats_fetched_at: Option<f64>,
    pub stats_stale_at: Option<f64>,
    pub degraded: bool,
    pub upstream_constructed_patch: Option<String>,
    pub arena_patch_start_ms: Option<i64>,
    /// 最近一次拿到的竞技场发现样本及其补丁号。
    pub arena_discover_samples: Option<Arc<ArenaDiscoverSamples>>,
    /// 最近一次拿到的拼装观测原文件（Q3；关云统计不清，同发现池）。
    pub assemble_files: IndexMap<String, Arc<serde_json::Value>>,
    pub leaderboard_rows: Arc<Vec<super::leaderboard::BgLeaderboardRow>>,
    pub leaderboard_fetched_at: i64,
    pub leaderboard_failed_at: i64,
    /// 手上这份榜是不是 Duo 榜（Duo 局查 `battlegroundsduo`，切模式立即重拉）
    pub leaderboard_duo: bool,
    /// 连续全失败次数的退避状态。
    pub retry: CloudRetryState,
}

/// 构筑云统计的入参（刷新开始时从 tracker 取的四项）。
#[derive(Debug, Clone, Default)]
pub struct ConstructedInput {
    /// 当前卡组里 `initial > 0` 的 cardId（已排序）。
    pub preferred_card_ids: Vec<String>,
    /// Local identity used to match a public catalog row. Never included in an HTTP request.
    pub deck_fingerprint: Option<String>,
    /// 先后手 / 对阵切片。
    pub mulligan: crate::cloud::parse::ConstructedMulliganSlice,
    /// `standard` / `wild`。
    pub format: String,
    /// 我方英雄职业（`MAGE` 等）。
    pub hero_class: String,
}

impl ConstructedInput {
    pub fn key(&self) -> String {
        let mut key = crate::cloud::parse::build_constructed_refresh_key(
            &self.preferred_card_ids,
            &self.mulligan,
            &self.format,
            &self.hero_class,
        );
        if let Some(deck) = &self.deck_fingerprint {
            key.push_str("\0#deck:");
            key.push_str(deck);
        }
        key
    }
}

// 发布前只比较共享表身份和少量职业键，不扫描卡表，也不让构筑元数据污染竞技场修订。
fn same_arena_inputs(a: &CloudState, b: &CloudState) -> bool {
    fn same<T>(a: &Option<Arc<T>>, b: &Option<Arc<T>>) -> bool {
        match (a, b) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        }
    }
    let classes = |a: &IndexMap<String, Arc<ArenaClassTable>>,
                   b: &IndexMap<String, Arc<ArenaClassTable>>| {
        a.len() == b.len()
            && a.iter()
                .all(|(key, table)| b.get(key).is_some_and(|other| Arc::ptr_eq(table, other)))
    };
    a.arena_patch_start_ms == b.arena_patch_start_ms
        && same(&a.arena_cards, &b.arena_cards)
        && same(&a.arena_ug_cards, &b.arena_ug_cards)
        && same(&a.arena_class_normal, &b.arena_class_normal)
        && same(&a.arena_class_ug, &b.arena_class_ug)
        && a.arena_class_normal_time == b.arena_class_normal_time
        && a.arena_class_ug_time == b.arena_class_ug_time
        && a.arena_class_time_slice == b.arena_class_time_slice
        && classes(&a.arena_by_class_normal, &b.arena_by_class_normal)
        && classes(&a.arena_by_class_ug, &b.arena_by_class_ug)
}

impl CloudState {
    /// 每次应用云统计设置（`configure`）时重置内存态：保留榜单及其取数状态、发现池 id 与装配文件，
    /// 职业分表请求编号递增以作废旧请求；其余表、时间戳与退避恢复缺省。
    fn reset(&mut self) {
        let leaderboard = std::mem::take(&mut self.leaderboard_rows);
        let fetched = self.leaderboard_fetched_at;
        let failed = self.leaderboard_failed_at;
        let duo = self.leaderboard_duo;
        let discover = self.arena_discover_samples.take();
        let assemble = std::mem::take(&mut self.assemble_files);
        let arena_request_id = self.arena_class_request_id.wrapping_add(1);
        *self = Self::default();
        // 榜单与云统计开关无关（战棋对局才拉），不随之清空
        self.leaderboard_rows = leaderboard;
        self.leaderboard_fetched_at = fetched;
        self.leaderboard_failed_at = failed;
        self.leaderboard_duo = duo;
        self.arena_discover_samples = discover;
        self.assemble_files = assemble;
        self.arena_class_request_id = arena_request_id;
    }
}

#[derive(Debug, Clone)]
pub struct CloudConfig {
    pub enabled: bool,
    pub slice: CloudSlice,
    pub demo_mode: bool,
}

/// 一次发布同时提供统计、meta 及各自修订；读者不借领域锁。
#[derive(Debug, Clone)]
pub struct CloudSnapshot {
    pub enabled: bool,
    pub revision: i64,
    pub meta_revision: i64,
    /// 竞技场表或补丁边界变化；构筑请求切片和榜单更新不作废竞技场大视图。
    pub arena_revision: i64,
    pub leaderboard_revision: i64,
    pub state: CloudState,
    pub meta: Arc<MetaStatsDb>,
    pub discover_wr: Arc<IndexMap<String, (f64, Option<f64>)>>,
}

impl CloudSnapshot {
    /// 云端留牌建议只属于实际提交的牌表、环境、职业、先后手及对阵。
    /// 段位 / 时间配置换代时会清掉这个提交章，本地建议不受此判定影响。
    pub fn constructed_context_matches(&self, input: &ConstructedInput) -> bool {
        self.state
            .constructed_meta_input
            .as_ref()
            .is_some_and(|loaded| loaded.key() == input.key())
    }
}

#[derive(Debug)]
struct Inner {
    config: CloudConfig,
    generation: u64,
    fetcher: CloudStatsService,
    state: CloudState,
    meta: Arc<MetaStatsDb>,
    revision: i64,
    meta_revision: i64,
    leaderboard_revision: i64,
    refreshing: bool,
    constructed_due: i64,
}

#[derive(Debug)]
pub struct CloudService {
    inner: Mutex<Inner>,
    published: RwLock<Arc<CloudSnapshot>>,
}

#[derive(Debug)]
struct CloudRound {
    service: CloudStatsService,
    slice: CloudSlice,
    generation: u64,
    input: ConstructedInput,
    arena_patch_start_ms: Option<i64>,
}

/// 认领身份由领域生成，宿主只能把作业交回服务执行。
#[derive(Debug)]
pub struct ArenaClassFetch {
    round: CloudRound,
    requested: (bool, bool),
    class_ctx: String,
    key: String,
    request_id: u64,
}

#[derive(Debug, Default)]
pub struct CloudRefreshEffects {
    pub committed: bool,
    pub arena_changed: bool,
    pub recheck_proxy: bool,
}

/// 构筑草稿查询关联的上游补丁和结果来自同一配置快照。
#[derive(Debug)]
pub struct ArchetypeQuery {
    pub inputs: ArchetypeRefreshInputs,
    pub upstream_patch: Option<String>,
}

struct RefreshClaim<'a>(&'a CloudService);
impl Drop for RefreshClaim<'_> {
    fn drop(&mut self) {
        lock(&self.0.inner).refreshing = false;
    }
}

impl CloudService {
    pub fn new(config: CloudConfig, mut fetcher: CloudStatsService, meta: MetaStatsDb) -> Self {
        fetcher.enabled = config.enabled;
        fetcher.configure_slice(&config.slice);
        let meta = Arc::new(meta);
        let snapshot = Arc::new(CloudSnapshot {
            enabled: config.enabled,
            revision: 0,
            meta_revision: 0,
            arena_revision: 0,
            leaderboard_revision: 0,
            state: CloudState::default(),
            discover_wr: Self::discover_wr(&meta),
            meta: Arc::clone(&meta),
        });
        Self {
            inner: Mutex::new(Inner {
                config,
                generation: 0,
                fetcher,
                state: CloudState::default(),
                meta,
                revision: 0,
                meta_revision: 0,
                leaderboard_revision: 0,
                refreshing: false,
                constructed_due: 0,
            }),
            published: RwLock::new(snapshot),
        }
    }

    pub fn snapshot(&self) -> Arc<CloudSnapshot> {
        let published = recover(self.published.read());
        Arc::clone(&published)
    }

    fn discover_wr(meta: &MetaStatsDb) -> Arc<IndexMap<String, (f64, Option<f64>)>> {
        Arc::new(
            meta.entries()
                .filter_map(|(id, st)| {
                    crate::meta::discover_wr_from_stats(Some(st), meta.is_sample())
                        .map(|v| (id.clone(), v))
                })
                .collect(),
        )
    }

    fn publish(&self, inner: &Inner) {
        let previous = self.snapshot();
        let discover_wr = if previous.meta_revision == inner.meta_revision {
            Arc::clone(&previous.discover_wr)
        } else {
            Self::discover_wr(&inner.meta)
        };
        let snapshot = Arc::new(CloudSnapshot {
            enabled: inner.config.enabled,
            revision: inner.revision,
            meta_revision: inner.meta_revision,
            arena_revision: previous.arena_revision
                + i64::from(!same_arena_inputs(&previous.state, &inner.state)),
            leaderboard_revision: inner.leaderboard_revision,
            state: inner.state.clone(),
            meta: Arc::clone(&inner.meta),
            discover_wr,
        });
        *recover(self.published.write()) = snapshot;
    }

    fn round(inner: &Inner, now: i64) -> CloudRound {
        let mut slice = super::orchestrate::resolve_arena_cloud_slice(
            &inner.config.slice,
            inner.state.arena_patch_start_ms,
            now,
        );
        if !inner.state.constructed_input.format.is_empty() {
            slice.constructed_format = Some(inner.state.constructed_input.format.clone());
        }
        let mut service = inner.fetcher.clone();
        service.enabled = inner.config.enabled;
        service.configure_slice(&slice);
        CloudRound {
            service,
            slice: inner.config.slice.clone(),
            generation: inner.generation,
            input: inner.state.constructed_input.clone(),
            arena_patch_start_ms: inner.state.arena_patch_start_ms,
        }
    }

    pub fn configure(&self, config: CloudConfig) -> u64 {
        let mut inner = lock(&self.inner);
        inner.config = config;
        inner.generation += 1;
        inner.state.reset();
        inner.constructed_due = 0;
        let demo = inner.config.demo_mode;
        let meta = Arc::make_mut(&mut inner.meta);
        let had_external = meta.has_external();
        let demo_changed = meta.set_demo_mode(demo);
        if had_external {
            meta.clear_external();
        }
        if had_external || demo_changed {
            inner.meta_revision += 1;
        }
        inner.revision += 1;
        self.publish(&inner);
        inner.generation
    }

    pub fn schedule_constructed(&self, input: ConstructedInput, now: i64) -> bool {
        let key = input.key();
        if self.snapshot().state.constructed_deck_key == key {
            return false;
        }
        let mut inner = lock(&self.inner);
        if inner.state.constructed_deck_key == key {
            return false;
        }
        let state = &mut inner.state;
        state.constructed_mulligan = Arc::default();
        let invalidated =
            super::orchestrate::deck_refresh_invalidates_cloud(&state.constructed_deck_key, &key);
        let slice_changed = !invalidated && !state.constructed_deck_key.is_empty();
        // An aggregate has no deck identity or mulligan slice to invalidate.
        let keep_aggregate = state.constructed_format == input.format
            && matches!(
                state.constructed_selection,
                Some(ConstructedSelection::Aggregate)
            );
        if keep_aggregate {
            state.constructed_meta_input = None;
        } else if invalidated {
            state.constructed_loaded = false;
            state.constructed_selection = None;
            state.constructed_meta_input = None;
            state.stats_updated_at = None;
            state.stats_fetched_at = None;
            state.stats_stale_at = None;
            if state.constructed_input.format != input.format {
                state.archetypes = None;
            }
        }
        state.constructed_deck_key = key;
        state.constructed_input = input;
        state.constructed_fetch_complete = false;
        if invalidated && !keep_aggregate {
            let demo_mode = inner.config.demo_mode;
            let meta = Arc::make_mut(&mut inner.meta);
            meta.set_demo_mode(demo_mode);
            meta.clear_external();
            inner.meta_revision += 1;
        } else if slice_changed
            && !keep_aggregate
            && Arc::make_mut(&mut inner.meta).invalidate_external_mulligan_slice()
        {
            inner.meta_revision += 1;
        }
        inner.constructed_due = now + super::parse::CLOUD_DECK_REFRESH_MS;
        inner.revision += 1;
        self.publish(&inner);
        true
    }

    pub fn take_constructed_due(&self, now: i64) -> bool {
        let mut inner = lock(&self.inner);
        if inner.refreshing || inner.constructed_due == 0 || now < inner.constructed_due {
            return false;
        }
        inner.constructed_due = 0;
        true
    }

    pub fn replace_local_meta(&self, sources: &[MetaStatsSource], signature: &str) {
        let mut inner = lock(&self.inner);
        let demo = inner.config.demo_mode;
        Arc::make_mut(&mut inner.meta).load_from_sources(sources, signature, Some(demo));
        inner.meta_revision += 1;
        self.publish(&inner);
    }

    pub fn set_meta_demo_mode(&self, on: bool) -> bool {
        let mut inner = lock(&self.inner);
        inner.config.demo_mode = on;
        let changed = Arc::make_mut(&mut inner.meta).set_demo_mode(on);
        if changed {
            inner.meta_revision += 1;
            self.publish(&inner);
        }
        changed
    }

    /// Publish same-slice cached stats before the full refresh visits other endpoints.
    pub fn prime_constructed_cache(&self, now: i64) -> bool {
        let round = {
            let inner = lock(&self.inner);
            if !inner.config.enabled || inner.state.constructed_loaded {
                return false;
            }
            Self::round(&inner, now)
        };
        let format = round.service.constructed_format();
        let Some(cached) = round.service.cached_constructed_card_stats() else {
            return false;
        };
        let Some(stats) = cached.stats.as_ref() else {
            return false;
        };
        let mut inner = lock(&self.inner);
        let current_format = match inner.state.constructed_input.format.as_str() {
            "" => inner.config.slice.constructed_format.as_deref(),
            format => Some(format),
        };
        let current_format = if current_format == Some("wild") {
            "wild"
        } else {
            super::parse::CONSTRUCTED_FORMAT
        };
        if inner.generation != round.generation
            || inner.state.constructed_loaded
            || current_format != format
        {
            return false;
        }
        tracing::info!(%format, cards = stats.len(), "[cloud] 已装载构筑聚合缓存");
        let state = &mut inner.state;
        state.constructed_loaded = true;
        state.constructed_format = format;
        state.constructed_selection = cached.selection;
        state.stats_updated_at = cached.constructed_source_updated_at;
        state.stats_fetched_at = cached.constructed_updated_at;
        state.stats_stale_at = cached
            .constructed_updated_at
            .filter(|at| {
                !super::parse::is_cache_fresh(
                    *at,
                    now as f64,
                    super::parse::CLOUD_CACHE_TTL_MS as f64,
                )
            })
            .map(|at| at.min(now as f64));
        Arc::make_mut(&mut inner.meta).replace_external(stats);
        inner.meta_revision += 1;
        inner.revision += 1;
        self.publish(&inner);
        true
    }

    pub fn retry_delay_ms(&self) -> i64 {
        let state = &self.snapshot().state;
        if state.retry.fail_count() > 0 {
            super::parse::cloud_retry_backoff_ms(
                state.retry.fail_count() - 1,
                super::parse::CLOUD_STATS_RETRY_MS,
                super::parse::CLOUD_RETRY_MAX_MS,
            )
        } else {
            super::parse::CLOUD_CACHE_TTL_MS
        }
    }

    /// 清理废缓存，并返回允许等待下一次刷新的缓存年龄。
    /// 磁盘缓存新鲜不代表内存已装载：首次启动 / 切换配置后必须立即跑一轮，
    /// 由各端点的 TTL 命中磁盘缓存并发布数据，不能空着内存等到缓存过期。
    pub fn prepare_cache(&self, now: i64) -> Option<f64> {
        let (round, loaded) = {
            let inner = lock(&self.inner);
            (
                Self::round(&inner, now),
                inner.state.stats_fetched_at.is_some() || inner.state.stats_stale_at.is_some(),
            )
        };
        round
            .service
            .prune_cache(super::service::CLOUD_CACHE_PRUNE_AGE_MS, now as f64);
        if loaded {
            round.service.oldest_cache_age_ms()
        } else {
            None
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn current_slice_cache_keys(&self, now: i64) -> Vec<String> {
        Self::round(&lock(&self.inner), now)
            .service
            .current_slice_cache_keys()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn test_mutate_state<R>(&self, f: impl FnOnce(&mut CloudState) -> R) -> R {
        let mut inner = lock(&self.inner);
        let out = f(&mut inner.state);
        inner.revision += 1;
        inner.leaderboard_revision += 1;
        self.publish(&inner);
        out
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn test_merge_meta(&self, map: &IndexMap<String, crate::meta::MetaCardStats>) {
        let mut inner = lock(&self.inner);
        Arc::make_mut(&mut inner.meta).merge_external(map);
        inner.meta_revision += 1;
        self.publish(&inner);
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn test_set_refreshing(&self, value: bool) {
        lock(&self.inner).refreshing = value;
    }
}

/// 宿主提供的完整卡组原型匹配回调：`(upstream_patch, hero_class, card_ids) -> Option<CompleteDeckArchetype>`。
/// 让 `cloud` 领域不反向依赖 `archetypes` 模块（R25-10）。
pub type CompleteDeckMatcher<'a> = &'a (dyn Fn(Option<&str>, &str, &[String]) -> Option<super::service::CompleteDeckArchetype>
         + Sync);

impl CloudService {
    pub fn refresh(&self, http: &dyn HttpClient, now: i64) -> CloudRefreshEffects {
        self.refresh_with_archetypes(http, now, None)
    }

    pub fn refresh_with_archetypes(
        &self,
        http: &dyn HttpClient,
        now: i64,
        match_archetype: Option<CompleteDeckMatcher<'_>>,
    ) -> CloudRefreshEffects {
        let mut round = {
            let mut inner = lock(&self.inner);
            if !inner.config.enabled {
                return CloudRefreshEffects::default();
            }
            if inner.refreshing {
                inner.constructed_due = inner
                    .constructed_due
                    .max(now + super::parse::CLOUD_DECK_REFRESH_MS);
                return CloudRefreshEffects::default();
            }
            inner.refreshing = true;
            Self::round(&inner, now)
        };
        let _claim = RefreshClaim(self);
        let input = round.input.clone();
        let input_key = input.key();
        let c = &mut round.service;
        // 补丁信息：竞技场时间窗与原型库过期判定都靠它
        let arena_patch = c.load_arena_meta_patch(http);
        let constructed_patch = c.load_constructed_meta_patch(http);
        let patch_date_ms =
            crate::clock::parse_past_iso8601_ms(arena_patch.as_ref().map(|p| p.date.as_str()), now)
                .or(round.arena_patch_start_ms);
        // 构筑明细的四项入参来自对局引擎（当前卡组 / 先后手与对阵 / 环境与职业），
        // 由宿主从引擎事实提取后传入 schedule_constructed。
        let mut resolved =
            crate::cloud::orchestrate::resolve_arena_cloud_slice(&round.slice, patch_date_ms, now);
        // 构筑环境（standard / wild）设置页没有，由对局 formatType 注入
        if !input.format.is_empty() {
            resolved.constructed_format = Some(input.format.clone());
        }
        c.configure_slice(&resolved);
        let bg = c.bg_hero_stats(http);
        // 饰品统计（`enabled` 为假时服务直接返回 None，不出网）
        let bg_trinkets = c.bg_trinket_stats(http);
        let arena = c.arena_card_stats(http, "arena", "global");
        let arena_ug = c.arena_card_stats(http, "underground", "global");
        let archetypes = c.constructed_archetypes(http);
        let arena_class = c.arena_class_stats(http, "arena");
        let arena_class_ug = c.arena_class_stats(http, "underground");
        let arena_discover = c.arena_discover_pool(http);
        let assemble = crate::cards::assemble_pools::POOL_FILES
            .iter()
            .filter_map(|(mode, _)| {
                c.assemble_card_pools(http, mode)
                    .map(|json| ((*mode).to_string(), Arc::new(json)))
            })
            .collect::<IndexMap<_, _>>();
        let global_times = (c.updated_at, c.stale_updated_at);
        let upstream = constructed_patch
            .as_ref()
            .and_then(|patch| patch.version.as_deref());
        let complete_deck_match = match_archetype.and_then(|matcher| {
            input
                .deck_fingerprint
                .is_some()
                .then(|| matcher(upstream, &input.hero_class, &input.preferred_card_ids))
                .flatten()
        });
        let mut constructed = c.get_constructed_card_stats_with_archetype(
            http,
            &input.preferred_card_ids,
            (!input.mulligan.is_empty()).then_some(&input.mulligan),
            Some(input.hero_class.as_str()).filter(|k| !k.is_empty()),
            input.deck_fingerprint.as_deref(),
            complete_deck_match.as_ref(),
        );
        let (service_updated, service_stale, degraded) =
            (c.updated_at, c.stale_updated_at, c.cloud_degraded());

        let mut inner = lock(&self.inner);
        if let Some(samples) = arena_discover {
            inner.state.arena_discover_samples = Some(Arc::new(samples));
        }
        for (mode, json) in assemble {
            inner.state.assemble_files.insert(mode, json);
        }
        if inner.generation != round.generation {
            // 发现池与统计切片无关；即使统计结果作废，也发布已得到的全局池。
            self.publish(&inner);
            return CloudRefreshEffects::default();
        }
        inner.fetcher.absorb_round(round.service, true);
        let mut effects = CloudRefreshEffects {
            committed: true,
            ..Default::default()
        };
        let state = &mut inner.state;
        let current_input = state.constructed_input.key() == input_key;
        let current_format = state.constructed_input.format == input.format;
        if current_input {
            state.constructed_fetch_complete = true;
        }
        let has_constructed =
            current_input && constructed.stats.as_ref().is_some_and(|m| !m.is_empty());
        let sizes = CloudFetchSizes {
            bg: bg.as_ref().map_or(0, IndexMap::len),
            arena: arena.as_ref().map_or(0, IndexMap::len),
            arena_ug: arena_ug.as_ref().map_or(0, IndexMap::len),
            archetypes: if current_format {
                archetypes.as_ref().map_or(0, IndexMap::len)
            } else {
                0
            },
            constructed: has_constructed,
        };
        let times = if current_input {
            (service_updated, service_stale)
        } else {
            global_times
        };
        let outcome = CloudRefreshOutcome::from_round(
            sizes,
            current_input
                .then_some(constructed.constructed_source_updated_at)
                .flatten(),
            current_input
                .then_some(constructed.constructed_updated_at)
                .flatten(),
            times.0,
            times.1,
        );
        state.degraded = degraded;
        if let Some(p) = constructed_patch.as_ref().and_then(|p| p.version.clone()) {
            state.upstream_constructed_patch = Some(p);
        }
        if let Some(ms) = patch_date_ms {
            if state.arena_patch_start_ms != Some(ms) {
                state.arena_patch_start_ms = Some(ms);
                effects.arena_changed = true;
            }
        }
        if outcome.action == CloudRoundAction::RetryAll {
            state.retry.next_delay_ms();
            tracing::warn!("[cloud] 本轮全失败，进入退避重试");
            // 可能是系统代理刚变（开机自启早于代理软件）——下一轮出网前立即重新比对
            effects.recheck_proxy = true;
            // 退避、降级及补丁事实一起发布；大表仍共享上一份。
            inner.revision += 1;
            self.publish(&inner);
            return effects;
        }
        if bg.is_some() {
            state.bg_heroes = bg.map(Arc::new);
        }
        if bg_trinkets.is_some() {
            state.bg_trinkets = bg_trinkets.map(Arc::new);
        }
        let fresh_arena_tables = arena.is_some() || arena_ug.is_some();
        let arena_time = resolved.arena_time_slice.as_deref().unwrap_or("last-patch");
        if arena.is_some() {
            state.arena_cards = arena.map(Arc::new);
        }
        if arena_ug.is_some() {
            state.arena_ug_cards = arena_ug.map(Arc::new);
        }
        if arena_class.as_ref().is_some_and(|m| !m.is_empty()) {
            state.arena_class_normal = arena_class.map(Arc::new);
            state.arena_class_normal_time = arena_time.to_owned();
        }
        if arena_class_ug.as_ref().is_some_and(|m| !m.is_empty()) {
            state.arena_class_ug = arena_class_ug.map(Arc::new);
            state.arena_class_ug_time = arena_time.to_owned();
        }
        // 新一轮全职业表到手时职业分表一并作废，
        // 随后由 `ensure_arena_class_stats` 按当前英雄职业重拉。整轮都没拿到新数据
        // 就别清——清了只是把上一轮的好数据丢掉，下一轮照样拉不到。
        if fresh_arena_tables {
            state.arena_by_class_normal.clear();
            state.arena_by_class_ug.clear();
            state.arena_class_fetch_key.clear();
            state.arena_class_request_id = state.arena_class_request_id.wrapping_add(1);
            state.arena_class_time_slice = arena_time.to_owned();
            // 新一轮全局表到手：上游可能已补上职业表，冷却一并作废（至多 12 h 一次）
            state.arena_class_failed_at.clear();
        }
        if current_format && archetypes.is_some() {
            state.archetypes = archetypes.map(Arc::new);
        }
        if current_input {
            state.constructed_format.clone_from(&input.format);
            state.constructed_deck_key = input_key;
        }
        // 构筑云统计诊断：本轮没拿到构筑明细（留牌舞台会出「未取得云端构筑数据」）——每个刷新键只记一次
        if current_input
            && !has_constructed
            && state.constructed_miss_logged != state.constructed_deck_key
        {
            let key = state.constructed_deck_key.clone();
            state.constructed_miss_logged = key;
            tracing::warn!(
                "[cloud] 构筑云统计本轮无数据：环境 {}，职业 {}，卡组 {} 张，降级 {degraded}",
                input.format,
                input.hero_class,
                input.preferred_card_ids.len()
            );
        }
        let mut merge_meta = None;
        if has_constructed {
            state.constructed_loaded = true;
            state.constructed_selection = constructed.selection.clone();
            state.constructed_mulligan =
                Arc::new(std::mem::take(&mut constructed.mulligan_observations));
            state.constructed_meta_input = Some(input.clone());
            merge_meta = constructed.stats.as_ref();
        }
        state.stats_updated_at = outcome.updated_at;
        state.stats_fetched_at = outcome.fetched_at;
        // 陈旧缓存的落盘时间可能在未来（时钟回拨后保留原值，见 `clamp_fetched_at`），
        // 界面拿它显示「缓存于 …」，夹到不晚于 now，免得出现「未来时刻」。
        state.stats_stale_at = outcome.stale_at.map(|v| v.min(now as f64));
        match outcome.action {
            CloudRoundAction::Done => state.retry.reset(),
            CloudRoundAction::RetryPartial => {
                state.retry.next_delay_ms();
            }
            CloudRoundAction::RetryAll => {}
        }

        // 同一领域事务内合并 meta，与本轮状态一起发布。
        // 整轮换：上一轮的云端卡不残留
        if let Some(map) = merge_meta {
            Arc::make_mut(&mut inner.meta).replace_external(map);
            inner.meta_revision += 1;
        }
        inner.revision += 1;
        self.publish(&inner);
        effects
    }
}

impl CloudService {
    pub fn claim_arena_class_fetch(&self, class_ctx: &str, now: i64) -> Option<ArenaClassFetch> {
        let mut inner = lock(&self.inner);
        let Inner {
            config: cfg,
            generation,
            fetcher,
            state,
            ..
        } = &mut *inner;
        if !cfg.enabled {
            return None;
        }

        let slice = crate::cloud::orchestrate::resolve_arena_cloud_slice(
            &cfg.slice,
            state.arena_patch_start_ms,
            now,
        );
        let time = slice.arena_time_slice.as_deref().unwrap_or("last-patch");
        let key = format!("{class_ctx}@{time}");
        let unclaimed = |state: &CloudState| {
            let same_time = state.arena_class_time_slice == time;
            let cooling = |mode: &str| {
                same_time
                    && state
                        .arena_class_failed_at
                        .get(&format!("{mode}|{key}"))
                        .is_some_and(|at| now - *at < ARENA_CLASS_FETCH_COOLDOWN_MS)
            };
            let need_normal = (!same_time || !state.arena_by_class_normal.contains_key(class_ctx))
                && !cooling("arena");
            let need_ug = (!same_time || !state.arena_by_class_ug.contains_key(class_ctx))
                && !cooling("underground");
            ((need_normal || need_ug) && state.arena_class_fetch_key != key)
                .then_some((need_normal, need_ug))
        };
        let requested = unclaimed(state)?;
        let changed_window = state.arena_class_time_slice != time;
        if changed_window {
            state.arena_by_class_normal.clear();
            state.arena_by_class_ug.clear();
            state.arena_class_failed_at.clear();
            state.arena_class_time_slice = time.to_string();
        }
        state.arena_class_request_id = state.arena_class_request_id.wrapping_add(1);
        let request_id = state.arena_class_request_id;
        state.arena_class_fetch_key.clone_from(&key);

        let mut service = fetcher.clone();
        service.enabled = cfg.enabled;
        service.configure_slice(&slice);
        let job = ArenaClassFetch {
            round: CloudRound {
                service,
                slice: cfg.slice.clone(),
                generation: *generation,
                input: state.constructed_input.clone(),
                arena_patch_start_ms: state.arena_patch_start_ms,
            },
            requested,
            class_ctx: class_ctx.to_string(),
            key,
            request_id,
        };
        if changed_window {
            inner.revision += 1;
        }
        self.publish(&inner);
        Some(job)
    }

    /// 成功装表、失败记冷却；先验证认领仍有效，旧补表不改变当前数据或端点状态。
    pub fn finish_arena_class_fetch(
        &self,
        fetch: ArenaClassFetch,
        fetched: (Option<ArenaClassTable>, Option<ArenaClassTable>),
        now: i64,
    ) -> bool {
        let mut inner = lock(&self.inner);
        let Inner {
            config: cfg,
            generation,
            fetcher: cloud,
            state,
            ..
        } = &mut *inner;
        if *generation != fetch.round.generation {
            return false;
        }
        if state.arena_class_request_id != fetch.request_id
            || state.arena_class_fetch_key != fetch.key
        {
            return false;
        }
        let slice = crate::cloud::orchestrate::resolve_arena_cloud_slice(
            &cfg.slice,
            state.arena_patch_start_ms,
            now,
        );
        if fetch.key
            != format!(
                "{}@{}",
                fetch.class_ctx,
                slice.arena_time_slice.as_deref().unwrap_or("last-patch")
            )
        {
            state.arena_class_fetch_key.clear();
            return false;
        }
        cloud.absorb_round(fetch.round.service, false);
        let mut changed = false;
        for (mode, wanted, table) in [
            ("arena", fetch.requested.0, fetched.0),
            ("underground", fetch.requested.1, fetched.1),
        ] {
            if !wanted {
                continue;
            }
            let failed_key = format!("{mode}|{}", fetch.key);
            match table.filter(|m| !m.is_empty()) {
                Some(m) => {
                    let slot = if mode == "arena" {
                        &mut state.arena_by_class_normal
                    } else {
                        &mut state.arena_by_class_ug
                    };
                    slot.insert(fetch.class_ctx.clone(), Arc::new(m));
                    state.arena_class_failed_at.shift_remove(&failed_key);
                    changed = true;
                }
                None => {
                    state.arena_class_failed_at.insert(failed_key, now);
                }
            }
        }
        state.arena_class_fetch_key.clear();
        if changed {
            inner.revision += 1;
        }
        self.publish(&inner);
        changed
    }

    pub fn refresh_arena_class(
        &self,
        mut fetch: ArenaClassFetch,
        http: &dyn HttpClient,
        now: i64,
    ) -> bool {
        let normal = fetch
            .requested
            .0
            .then(|| {
                fetch
                    .round
                    .service
                    .arena_card_stats(http, "arena", &fetch.class_ctx)
            })
            .flatten();
        let ug = fetch
            .requested
            .1
            .then(|| {
                fetch
                    .round
                    .service
                    .arena_card_stats(http, "underground", &fetch.class_ctx)
            })
            .flatten();
        self.finish_arena_class_fetch(fetch, (normal, ug), now)
    }
    pub fn leaderboard_due(&self, now: i64, duo: bool) -> bool {
        let snapshot = self.snapshot();
        let state = &snapshot.state;
        state.leaderboard_duo != duo
            || !super::orchestrate::bg_leaderboard_refresh_blocked(
                now,
                state.leaderboard_fetched_at,
                state.leaderboard_failed_at,
            )
    }
    pub fn refresh_leaderboard(&self, http: &dyn HttpClient, now: i64, duo: bool) -> bool {
        use super::leaderboard as lb;
        let pages: Vec<_> = lb::BG_LEADERBOARD_REGIONS
            .iter()
            .filter_map(|region| {
                lb::fetch_bg_leaderboard_region_for(http, region, lb::BG_LEADERBOARD_MAX_PAGES, duo)
            })
            .collect();
        let merged = lb::merge_bg_leaderboard_rows(&pages);
        let mut inner = lock(&self.inner);
        let state = &mut inner.state;
        if state.leaderboard_duo != duo {
            state.leaderboard_rows = Arc::default();
            state.leaderboard_fetched_at = 0;
            state.leaderboard_duo = duo;
        }
        let ok = !merged.is_empty();
        if ok {
            state.leaderboard_rows = Arc::new(merged);
            state.leaderboard_fetched_at = now;
            state.leaderboard_failed_at = 0;
        } else {
            state.leaderboard_failed_at = now;
        }
        inner.leaderboard_revision += 1;
        self.publish(&inner);
        ok
    }
    pub fn query_meta_decks(
        &self,
        format: &str,
        http: &dyn HttpClient,
        now: i64,
    ) -> Result<Option<super::meta_decks::MetaDecksLoad>, CloudQueryDisabled> {
        let mut round = Self::round(&lock(&self.inner), now);
        if !round.service.enabled {
            return Err(CloudQueryDisabled);
        }
        Ok(round.service.constructed_meta_decks(http, format))
    }
    pub fn query_archetype_inputs(
        &self,
        top_n: usize,
        http: &dyn HttpClient,
        now: i64,
    ) -> Result<Option<ArchetypeQuery>, CloudQueryDisabled> {
        let (mut round, upstream_patch) = {
            let inner = lock(&self.inner);
            (
                Self::round(&inner, now),
                inner.state.upstream_constructed_patch.clone(),
            )
        };
        if !round.service.enabled {
            return Err(CloudQueryDisabled);
        }
        Ok(round
            .service
            .archetype_refresh_inputs(http, top_n)
            .map(|inputs| ArchetypeQuery {
                inputs,
                upstream_patch,
            }))
    }
}
#[derive(Debug, Clone, Copy)]
pub struct CloudQueryDisabled;

#[cfg(any(test, feature = "test-support"))]
impl ArenaClassFetch {
    pub fn requested(&self) -> (bool, bool) {
        self.requested
    }
    pub fn key(&self) -> &str {
        &self.key
    }
    pub fn cache_keys(&self) -> Vec<String> {
        self.round.service.current_slice_cache_keys()
    }
}
