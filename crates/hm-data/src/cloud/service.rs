//! Firestone 公开静态统计服务。
//!
//! S3 gzip JSON，无需鉴权。磁盘缓存 `<cacheDir>/<key>.json`，TTL 12 h；
//! 网络失败回落缓存或 `None`，并记该端点降级。数据来源致谢：Firestone / Zero-to-Heroes。
//!
//! # 磁盘格式（保持既有缓存的字节布局）
//!
//! `<cacheDir>/<name>.json` = `{"fetchedAt":<number>,"data":<原始端点载荷>}`。
//! `fetchedAt` 固定写在最前，[`CloudStatsService::oldest_cache_age_ms`] 只读文件头 64 字节
//! 就能拿到时间戳，不必整份 parse 多 MB 的缓存。缓存键：
//!
//! | 键 | 端点 |
//! | --- | --- |
//! | `arena-meta-patch` | `patches.json`（两个补丁字段共用，沿用历史名） |
//! | `bg-hero-stats-<mmr>-<time>` | 战棋英雄概览 |
//! | `bg-trinket-stats-<time>` | 战棋饰品统计（mmr 分层在载荷里，键不带 mmr） |
//! | `arena-cards-<mode>-<time>-<context>` | 竞技场卡表 |
//! | `arena-draft-<mode>-<time>-<context>` | 竞技场选秀表 |
//! | `arena-classes-<mode>-<time>` | 竞技场职业总表 |
//! | `arena-discover-latest` | 竞技场发现样本 |
//! | `constructed-archetypes-<slice>` | 构筑原型概览 |
//! | `constructed-archetype-<slice>-<id>` | 构筑原型明细 |
//! | `constructed-cards-agg-<slice>` | 合并后的聚合件（`data` 是 `{ stats, sourceUpdatedAt }`，不是端点原始载荷） |
//! | `assemble-card-pools-<mode>` | 拼装观测统计（mode = constructed / arena / brawl / all） |
//!
//! # 同步调度
//!
//! 本实现阻塞并独占 `&mut self`，同一实例不允许两次调用交错（见 [`crate::net::http_client`]）。
//! 数据层不持有 UI 回调，构筑统计选择结果通过 [`ConstructedStatsOutcome`] 返回。

use super::bg_trinkets::{self, BgTrinketCloudStat};
use super::endpoints::{
    append_query_if_bare, fill_endpoint_template, CloudEndpointsConfig, EndpointField,
};
use super::parse::{
    self, is_cache_fresh, wrap_cache, ArenaCardCloudStat, ArenaClassCloudStat, BgHeroCloudStat,
    CacheEnvelope, ConstructedArchetypeCloudStat, ConstructedCardCloudStat, ConstructedCardDataRow,
    ConstructedMulliganSlice, ConstructedSelection, CLOUD_CACHE_TTL_MS,
    CONSTRUCTED_MIN_DETAIL_COVERAGE,
};
use super::slices::{self, CloudSlice, MetaPatchInfo, ARENA_TIME_SLICE, PATCHES_CONFIG_URL};
use crate::clock::Clock;
use crate::net::http_client::{parse_maybe_gz_json, HttpClient, HttpError, HttpRequest};
use crate::net::policy::DEFAULT_FETCH_TIMEOUT_MS;
use indexmap::{IndexMap, IndexSet};
use serde_json::Value;
use std::path::PathBuf;
use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArenaDiscoverSamples {
    pub card_ids: Vec<String>,
    pub patch: Option<i64>,
}

/// 时钟回拨 / 快照恢复后 `fetchedAt` 落在未来时的容忍上限；超过视为损坏。
const CLOCK_SKEW_MAX_MS: f64 = 7.0 * 24.0 * 60.0 * 60.0 * 1000.0;
/// 普通端点响应上限（实测最大明细 ≈ 3 MB；16 MB 留余量）。
const RESPONSE_MAX_BYTES: u64 = 16 * 1024 * 1024;
/// 构筑概览包含全部原型：2026-10-15 狂野正文 21,851,729 B、gzip 1,942,185 B。
/// reqwest 会先解 Content-Encoding，再交给受限读取；概览按解压预算收，其他端点仍为 16 MiB。
const GUNZIP_MAX_BYTES: u64 = 64 * 1024 * 1024;
/// `cloud-cache/` 清理阈值：mtime 超过 14×TTL（7 天）视为废弃。
pub const CLOUD_CACHE_PRUNE_AGE_MS: f64 = 14.0 * CLOUD_CACHE_TTL_MS as f64;
/// 只读信封头部即可拿到 `fetchedAt`（`wrapCache` 固定把它写在最前）。
const ENVELOPE_HEAD_BYTES: usize = 64;

/// 端点类别。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloudEndpointKind {
    BgHero,
    /// 战棋饰品统计
    BgTrinket,
    ArenaCards,
    ArenaDraft,
    /// `patches.json` 配置端点：既不是卡表也不是榜单，单列一类。
    ArenaMetaPatch,
    ConstructedOverview,
    ConstructedDetail,
    /// 拼装观测统计（与 `patches.json` 同一前缀，不走 `cloud-endpoints.json`）。
    AssemblePools,
}

/// 端点失败原因。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloudEndpointFailReason {
    Network,
    Http,
    InvalidPayload,
}

/// 单端点最近一次失败。
#[derive(Debug, Clone)]
pub struct CloudEndpointError {
    pub reason: CloudEndpointFailReason,
    pub detail: Option<String>,
}

/// 单端点健康状态。
#[derive(Debug, Clone)]
pub struct CloudEndpointStatus {
    /// 最近一次失败原因（原因与详情都没变就不再告警）；端点恢复后清空。
    pub last_error: Option<CloudEndpointError>,
    /// 最近一次加载未能获得 TTL 内有效数据（stale 回落或彻底失败）。
    pub degraded: bool,
}

/// 一次端点加载的结果。
#[derive(Debug, Clone, PartialEq)]
pub struct LoadedEndpoint {
    pub data: Value,
    /// `true` = 网络结果或 TTL 内缓存；`false` = 过期但仍可验证的回落缓存。
    pub fresh: bool,
    pub fetched_at: f64,
    /// 数据源声明的更新时间；缺失时不得用 `fetched_at` 冒充。
    pub source_updated_at: Option<f64>,
}

/// 完整卡组在原型库里命中的最小云端身份（供 `cloud` 查询明细而不反向依赖 `archetypes` 模块）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompleteDeckArchetype {
    pub cloud_id: i64,
    pub cloud_key: String,
    pub klass: String,
    pub matched_cards: usize,
}

/// [`CloudStatsService::get_constructed_card_stats_with_archetype`] 的完整产出。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ConstructedStatsOutcome {
    pub stats: Option<IndexMap<String, ConstructedCardCloudStat>>,
    pub mulligan_observations:
        IndexMap<String, hm_core::overlay_stage::ConstructedMulliganStageStat>,
    /// 本轮命中的单一原型原始 JSON，供留牌舞台即时切换先后手/对手切片而无需重新拉网。
    pub detail_raw: Option<std::sync::Arc<Value>>,
    /// 本轮命中的是单一原型还是跨原型聚合。
    pub selection: Option<ConstructedSelection>,
    /// 本轮构筑数据对应的本地抓取 / 缓存时间。
    pub constructed_updated_at: Option<f64>,
    /// 本轮构筑数据源自报更新时间。
    pub constructed_source_updated_at: Option<f64>,
}

/// 云统计服务。
///
/// `Clone`：hm-app 按「持锁取一份工作副本 → 锁外出网 → 持锁 [`Self::absorb_round`] 提交」
/// 编排一轮刷新，出网期间不占服务锁。
#[derive(Debug, Clone)]
pub struct CloudStatsService {
    cache_dir: PathBuf,
    endpoints: CloudEndpointsConfig,
    patches_url: String,
    clock: Clock,
    endpoint_status_by_name: IndexMap<String, CloudEndpointStatus>,
    persist_failed_warned: IndexSet<String>,
    slice: CloudSlice,
    /// 设置开关；`false` 时公开方法一律返回 `None`。
    pub enabled: bool,
    /// 最近一次「新鲜」数据的时间戳，只累进。
    pub updated_at: Option<f64>,
    /// 最近一次 stale 回落所用缓存的落盘时间；与 [`Self::updated_at`] 严格分离。
    pub stale_updated_at: Option<f64>,
}

/// [`CloudStatsService::new`] 的可选参数。
#[derive(Debug, Clone)]
pub struct CloudStatsOptions {
    pub enabled: bool,
    /// 端点配置；缺省内置。
    pub endpoints: CloudEndpointsConfig,
    /// Firestone 解包里的 `patches.json`；缺省用内置 URL。
    pub patches_url: String,
    pub clock: Clock,
}

impl Default for CloudStatsOptions {
    fn default() -> Self {
        Self {
            enabled: false,
            endpoints: CloudEndpointsConfig::default(),
            patches_url: PATCHES_CONFIG_URL.to_string(),
            clock: Clock::System,
        }
    }
}

impl CloudStatsService {
    /// 建服务。
    #[must_use]
    pub fn new(cache_dir: impl Into<PathBuf>, opts: CloudStatsOptions) -> Self {
        Self {
            cache_dir: cache_dir.into(),
            endpoints: opts.endpoints,
            patches_url: opts.patches_url,
            clock: opts.clock,
            endpoint_status_by_name: IndexMap::new(),
            persist_failed_warned: IndexSet::new(),
            slice: slices::default_cloud_slice(),
            enabled: opts.enabled,
            updated_at: None,
            stale_updated_at: None,
        }
    }

    fn now(&self) -> f64 {
        self.clock.now_ms() as f64
    }

    /// 切换切片后缓存键与 URL 同步变化；调用方负责重新拉取。
    pub fn configure_slice(&mut self, next: &CloudSlice) -> CloudSlice {
        self.slice = CloudSlice {
            constructed_rank: next.constructed_rank.clone(),
            constructed_time: next.constructed_time.clone(),
            constructed_format: next
                .constructed_format
                .clone()
                .or_else(|| self.slice.constructed_format.clone())
                .or_else(|| Some(parse::CONSTRUCTED_FORMAT.to_string())),
            bg_mmr_slice: next.bg_mmr_slice.clone(),
            bg_time_slice: next.bg_time_slice.clone(),
            arena_time_slice: next
                .arena_time_slice
                .clone()
                .or_else(|| self.slice.arena_time_slice.clone())
                .or_else(|| Some(ARENA_TIME_SLICE.to_string())),
        };
        // 旧切片键下的端点状态不再描述当前配置，一并清空
        self.endpoint_status_by_name.clear();
        self.slice.clone()
    }

    /// 把锁外跑完的工作副本记回来。
    ///
    /// - `full_round = true`（整轮刷新）：端点状态整份换成副本的——与以前「每轮先
    ///   `configure_slice` 清空再逐个记」同口径；
    /// - `false`（按需补拉，如竞技场职业分表）：只按键覆盖副本碰过的端点。
    ///
    /// 两个时间戳只累进，告警去重集合取并集；只有整轮刷新更新切片与开关。
    pub fn absorb_round(&mut self, round: Self, full_round: bool) {
        if full_round {
            self.endpoint_status_by_name = round.endpoint_status_by_name;
            self.slice = round.slice;
            self.enabled = round.enabled;
        } else {
            for (name, status) in round.endpoint_status_by_name {
                self.endpoint_status_by_name.insert(name, status);
            }
        }
        self.persist_failed_warned
            .extend(round.persist_failed_warned);
        if let Some(at) = round.updated_at {
            self.note_fresh(at);
        }
        if let Some(at) = round.stale_updated_at {
            self.note_stale(at);
        }
    }

    fn arena_time(&self) -> String {
        self.slice
            .arena_time_slice
            .clone()
            .unwrap_or_else(|| ARENA_TIME_SLICE.to_string())
    }

    pub(super) fn constructed_format(&self) -> String {
        if self.slice.constructed_format.as_deref() == Some("wild") {
            "wild".into()
        } else {
            parse::CONSTRUCTED_FORMAT.into()
        }
    }

    fn constructed_cache_slice(&self) -> String {
        parse::constructed_cache_slice_key(
            &self.constructed_format(),
            &self.slice.constructed_rank,
            &self.slice.constructed_time,
        )
    }

    /// 当前切片的构筑段位与时间窗（设置里的拼写，供环境卡组等按需端点复用）。
    #[must_use]
    pub fn constructed_rank_time(&self) -> (String, String) {
        (
            self.slice.constructed_rank.clone(),
            self.slice.constructed_time.clone(),
        )
    }

    /// 端点根，已含用户 `cloud-endpoints.json` 的 `base` 覆盖。
    #[must_use]
    pub fn endpoints_base(&self) -> &str {
        &self.endpoints.base
    }

    fn endpoint_url(&self, field: EndpointField, vars: &[(&str, &str)]) -> String {
        let base = self.endpoints.base.trim_end_matches('/');
        format!(
            "{base}/{}",
            fill_endpoint_template(self.endpoints.get(field), vars)
        )
    }

    /* ---------------- 端点状态 ---------------- */

    /// 全部端点状态快照（键 = 含切片的端点缓存名）。
    #[cfg(test)]
    fn endpoint_statuses(&self) -> IndexMap<String, CloudEndpointStatus> {
        self.endpoint_status_by_name.clone()
    }

    /// 任一已访问端点处于降级即 `true`（UI 徽标的最小消费口径）。
    #[must_use]
    pub fn cloud_degraded(&self) -> bool {
        self.endpoint_status_by_name.values().any(|s| s.degraded)
    }

    fn note_endpoint_healthy(&mut self, name: &str) {
        if self
            .endpoint_status_by_name
            .get(name)
            .is_some_and(|s| s.degraded)
        {
            tracing::info!("[cloud] 端点 {name} 已恢复");
        }
        self.endpoint_status_by_name.insert(
            name.to_string(),
            CloudEndpointStatus {
                last_error: None,
                degraded: false,
            },
        );
    }

    fn note_endpoint_degraded(
        &mut self,
        name: &str,
        reason: CloudEndpointFailReason,
        detail: Option<String>,
        stale_fallback: bool,
    ) {
        if self
            .endpoint_status_by_name
            .get(name)
            .and_then(|s| s.last_error.as_ref())
            .is_none_or(|e| e.reason != reason || e.detail != detail)
        {
            tracing::warn!(
                "[cloud] 端点 {name} 失败：{reason:?}，{}；过期缓存回落={stale_fallback}",
                detail.as_deref().unwrap_or("无详细原因"),
            );
        }
        self.endpoint_status_by_name.insert(
            name.to_string(),
            CloudEndpointStatus {
                last_error: Some(CloudEndpointError { reason, detail }),
                degraded: true,
            },
        );
    }

    /* ---------------- 缓存年龄与清理 ---------------- */

    /// 当前切片实际会用到的端点缓存键。
    ///
    /// 不含动态原型明细 id：那些键只有拉过 overview 才知道，启动年龄只看切片级键。
    #[must_use]
    pub fn current_slice_cache_keys(&self) -> Vec<String> {
        let time = self.arena_time();
        let constructed_slice = self.constructed_cache_slice();
        vec![
            "arena-meta-patch".to_string(),
            format!(
                "bg-hero-stats-{}-{}",
                self.slice.bg_mmr_slice, self.slice.bg_time_slice
            ),
            format!("arena-cards-arena-{time}-global"),
            format!("arena-cards-arena-underground-{time}-global"),
            format!("arena-draft-arena-{time}-global"),
            format!("arena-draft-arena-underground-{time}-global"),
            format!("arena-classes-arena-{time}"),
            format!("arena-classes-arena-underground-{time}"),
            "arena-discover-latest".to_string(),
            format!("constructed-archetypes-{constructed_slice}"),
            format!("constructed-cards-agg-{constructed_slice}"),
            // 追加在末尾（调用方按下标取前几项）
            format!("bg-trinket-stats-{}", self.slice.bg_time_slice),
            // 再追加，不改 [0..11]
            "assemble-card-pools-constructed".into(),
            "assemble-card-pools-arena".into(),
            "assemble-card-pools-brawl".into(),
            "assemble-card-pools-all".into(),
            "arena-legendary-buckets-arena-last-patch".into(),
            "arena-legendary-buckets-arena-underground-last-patch".into(),
        ]
    }

    /// 当前切片磁盘缓存里最老的 `fetchedAt` 距今多久。
    ///
    /// 启动调度用最老年龄：任一端点快到期就该刷。只读文件头。
    #[must_use]
    pub fn oldest_cache_age_ms(&self) -> Option<f64> {
        let mut oldest: Option<f64> = None;
        for name in self.current_slice_cache_keys() {
            let Some(fetched_at) = self.read_envelope_fetched_at(&name) else {
                continue;
            };
            if oldest.is_none_or(|o| fetched_at < o) {
                oldest = Some(fetched_at);
            }
        }
        oldest.map(|o| self.now() - o)
    }

    /// 时钟回拨容忍：未来 ≤7 天**保留原值**（新鲜度判定会把它判过期 → 重拉），更远视为损坏。
    ///
    /// 以前把未来值夹成 now，时钟回拨后云缓存最长约 7.5 天不刷新且显示「刚更新」。
    /// 现在 [`is_cache_fresh`] 对 `fetched_at > now` 恒判不新鲜，网络失败时仍可作陈旧数据回落；
    /// 启动调度拿到负年龄时按「立即刷新」处理（`cloud_startup_delay_ms`）。
    fn clamp_fetched_at(&self, fetched_at: f64) -> Option<f64> {
        if !fetched_at.is_finite() || fetched_at < 0.0 {
            return None;
        }
        if fetched_at - self.now() > CLOCK_SKEW_MAX_MS {
            return None;
        }
        Some(fetched_at)
    }

    fn cache_file(&self, name: &str) -> PathBuf {
        self.cache_dir.join(format!("{name}.json"))
    }

    fn read_envelope_fetched_at(&self, name: &str) -> Option<f64> {
        use std::io::Read as _;
        let file = self.cache_file(name);
        let mut head = vec![0u8; ENVELOPE_HEAD_BYTES];
        let read = std::fs::File::open(&file)
            .ok()
            .and_then(|mut f| f.read(&mut head).ok());
        if let Some(n) = read {
            let text = String::from_utf8_lossy(&head[..n]);
            if let Some(value) = parse_envelope_head(&text) {
                return self.clamp_fetched_at(value);
            }
        }
        // 头部读不出就退回整份解析
        self.read_envelope(name).map(|env| env.fetched_at)
    }

    /// 清理废弃缓存文件，返回删掉的文件名；删不掉的记一条 warn，不算进返回值。
    ///
    /// `now_ms` 是**文件系统墙钟**（mtime 同源），与注入的逻辑时钟不同源。
    pub fn prune_cache(&self, max_age_ms: f64, now_ms: f64) -> Vec<String> {
        let mut removed = Vec::new();
        let Ok(entries) = std::fs::read_dir(&self.cache_dir) else {
            return removed;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !name.ends_with(".json") {
                continue;
            }
            let Ok(meta) = entry.metadata() else { continue };
            if !meta.is_file() {
                continue;
            }
            let Some(mtime) = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_millis() as f64)
            else {
                continue;
            };
            if now_ms - mtime <= max_age_ms {
                continue;
            }
            if crate::fs::remove_file_logged(&entry.path(), "[cloud] 删除过期的统计缓存") {
                removed.push(name);
            }
        }
        removed
    }

    /* ---------------- 取数 ---------------- */

    /// 拉取并解析 JSON：先按明文解析；失败再 gunzip 兜底（`parseMaybeGzJson`）。
    ///
    /// 端点级不重试——上层已有整轮退避，12 个原型明细并发下端点级重试会放大对公开 CDN 的请求量。
    fn fetch_json_detailed(
        &self,
        http: &dyn HttpClient,
        url: &str,
        kind: CloudEndpointKind,
    ) -> Result<Value, (CloudEndpointFailReason, Option<String>)> {
        let response_max = if kind == CloudEndpointKind::ConstructedOverview {
            GUNZIP_MAX_BYTES
        } else {
            RESPONSE_MAX_BYTES
        };
        let req = HttpRequest::new(
            url,
            response_max,
            Duration::from_millis(DEFAULT_FETCH_TIMEOUT_MS),
        )
        .with_header("Accept-Encoding", "gzip, identity");
        let buf = http.fetch_bytes_limited(&req).map_err(|e| match &e {
            HttpError::Status(s) => (CloudEndpointFailReason::Http, Some(format!("HTTP {s}"))),
            HttpError::TooLarge { .. } => {
                (CloudEndpointFailReason::InvalidPayload, Some(e.to_string()))
            }
            _ => (CloudEndpointFailReason::Network, Some(e.to_string())),
        })?;
        parse_maybe_gz_json(&buf, GUNZIP_MAX_BYTES)
            .map_err(|e| (CloudEndpointFailReason::InvalidPayload, Some(e.to_string())))
    }

    /// 新鲜数据时间只累进。
    fn note_fresh(&mut self, fetched_at: f64) {
        self.updated_at = Some(self.updated_at.map_or(fetched_at, |u| u.max(fetched_at)));
    }

    fn note_stale(&mut self, fetched_at: f64) {
        self.stale_updated_at = Some(
            self.stale_updated_at
                .map_or(fetched_at, |u| u.max(fetched_at)),
        );
    }

    fn read_envelope(&self, name: &str) -> Option<CacheEnvelope<Value>> {
        let text = std::fs::read_to_string(self.cache_file(name)).ok()?;
        let raw: Value = serde_json::from_str(&text).ok()?;
        let fetched_at_raw = raw.get("fetchedAt")?.as_f64()?;
        let fetched_at = self.clamp_fetched_at(fetched_at_raw)?;
        Some(CacheEnvelope {
            fetched_at,
            data: raw.get("data").cloned().unwrap_or(Value::Null),
        })
    }

    /// 写缓存（带 `fetchedAt`，原子写）。成功 `true`；失败每个键只告警一次，内存数据照用。
    pub fn write_cache(&mut self, name: &str, data: &Value, fetched_at: f64) -> bool {
        let envelope = wrap_cache(data, fetched_at);
        match crate::cards::write_json_atomic(&self.cache_file(name), &envelope) {
            Ok(()) => true,
            Err(err) => {
                if self.persist_failed_warned.insert(name.to_string()) {
                    tracing::warn!("[cloud] cache persist failed {name}: {err}");
                }
                false
            }
        }
    }

    /// 缓存命中或网络拉取原始 JSON。
    ///
    /// 网络结果**必须先通过对应端点解析器验证**才可写盘；失败只回落有效 stale，不破坏旧文件。
    pub fn load_raw_result(
        &mut self,
        http: &dyn HttpClient,
        name: &str,
        url: &str,
        is_valid: fn(&Value) -> bool,
        kind: CloudEndpointKind,
    ) -> Option<LoadedEndpoint> {
        let cached = self.read_envelope(name);
        if let Some(cached) = cached.as_ref() {
            if is_cache_fresh(cached.fetched_at, self.now(), CLOUD_CACHE_TTL_MS as f64)
                && is_valid(&cached.data)
            {
                self.note_fresh(cached.fetched_at);
                self.note_endpoint_healthy(name);
                return Some(LoadedEndpoint {
                    source_updated_at: parse::payload_source_updated_at(&cached.data),
                    data: cached.data.clone(),
                    fresh: true,
                    fetched_at: cached.fetched_at,
                });
            }
        }
        let fetched = self.fetch_json_detailed(http, url, kind);
        let failure = match &fetched {
            Ok(json) if is_valid(json) => {
                // 同目录的工作副本可以并发刷新。持锁重读磁盘再决定，避免旧响应晚到覆盖新统计。
                static ASSEMBLE_CACHE_WRITE: std::sync::Mutex<()> = std::sync::Mutex::new(());
                let assemble_write = (kind == CloudEndpointKind::AssemblePools).then(|| {
                    ASSEMBLE_CACHE_WRITE
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                });
                if assemble_write.is_some() {
                    use crate::cards::assemble_pools::counted_through_of;
                    if let Some(cached) = self.read_envelope(name).filter(|cached| {
                        // 同截止同正文的响应可以确认缓存，刷新 fetchedAt。
                        is_valid(&cached.data)
                            && cached.data != *json
                            && counted_through_of(&cached.data) >= counted_through_of(json)
                    }) {
                        let fresh = is_cache_fresh(
                            cached.fetched_at,
                            self.now(),
                            CLOUD_CACHE_TTL_MS as f64,
                        );
                        if fresh {
                            self.note_fresh(cached.fetched_at);
                        } else {
                            self.note_stale(cached.fetched_at);
                        }
                        self.note_endpoint_healthy(name);
                        return Some(LoadedEndpoint {
                            source_updated_at: parse::payload_source_updated_at(&cached.data),
                            data: cached.data,
                            fresh,
                            fetched_at: cached.fetched_at,
                        });
                    }
                }
                let fetched_at = self.now();
                self.write_cache(name, json, fetched_at);
                self.note_fresh(fetched_at);
                self.note_endpoint_healthy(name);
                return Some(LoadedEndpoint {
                    source_updated_at: parse::payload_source_updated_at(json),
                    data: json.clone(),
                    fresh: true,
                    fetched_at,
                });
            }
            // 传输成功但端点校验拒绝（结构漂移 / 空数据）与传输失败分别记因
            Ok(_) => (
                CloudEndpointFailReason::InvalidPayload,
                Some("endpoint payload rejected by validator".to_string()),
            ),
            Err((reason, detail)) => (*reason, detail.clone()),
        };
        // 重新读取可接住并发请求刚写入的有效缓存；无论新旧都再次做端点校验。
        let stale = self.read_envelope(name);
        if let Some(stale) = stale.filter(|s| is_valid(&s.data)) {
            if is_cache_fresh(stale.fetched_at, self.now(), CLOUD_CACHE_TTL_MS as f64) {
                self.note_fresh(stale.fetched_at);
                self.note_endpoint_healthy(name);
            } else {
                // stale 回落：不倒退 updatedAt
                self.note_stale(stale.fetched_at);
                self.note_endpoint_degraded(name, failure.0, failure.1, true);
            }
            return Some(LoadedEndpoint {
                source_updated_at: parse::payload_source_updated_at(&stale.data),
                data: stale.data,
                fresh: false,
                fetched_at: stale.fetched_at,
            });
        }
        self.note_endpoint_degraded(name, failure.0, failure.1, false);
        None
    }

    fn load_raw(
        &mut self,
        http: &dyn HttpClient,
        name: &str,
        url: &str,
        is_valid: fn(&Value) -> bool,
        kind: CloudEndpointKind,
    ) -> Option<Value> {
        self.load_raw_result(http, name, url, is_valid, kind)
            .map(|r| r.data)
    }

    /* ---------------- 公开端点 ---------------- */

    /// `patches.json` 里的 `currentArenaMetaPatch`。
    pub fn load_arena_meta_patch(&mut self, http: &dyn HttpClient) -> Option<MetaPatchInfo> {
        let json = self.load_meta_patch(http, |v| slices::parse_arena_meta_patch(v).is_some())?;
        slices::parse_arena_meta_patch(&json)
    }

    /// `patches.json` 里的 `currentConstructedMetaPatch`（含 `version`），供原型库过期判定。
    pub fn load_constructed_meta_patch(&mut self, http: &dyn HttpClient) -> Option<MetaPatchInfo> {
        let json =
            self.load_meta_patch(http, |v| slices::parse_constructed_meta_patch(v).is_some())?;
        slices::parse_constructed_meta_patch(&json)
    }

    /// 两个补丁字段读同一份 `patches.json`，缓存键与端点状态键沿用历史名 `arena-meta-patch`；
    /// 各按自己要读的字段校验，读不出就不写盘。
    fn load_meta_patch(
        &mut self,
        http: &dyn HttpClient,
        is_valid: fn(&Value) -> bool,
    ) -> Option<Value> {
        if !self.enabled {
            return None;
        }
        let url = self.patches_url.clone();
        self.load_raw(
            http,
            "arena-meta-patch",
            &url,
            is_valid,
            CloudEndpointKind::ArenaMetaPatch,
        )
    }

    /// 战棋英雄场均 / 前四 / 冠军率。
    pub fn bg_hero_stats(
        &mut self,
        http: &dyn HttpClient,
    ) -> Option<IndexMap<String, BgHeroCloudStat>> {
        if !self.enabled {
            return None;
        }
        let url = self.endpoint_url(
            EndpointField::BgHeroOverviewPath,
            &[
                ("mmr", &self.slice.bg_mmr_slice.clone()),
                ("time", &self.slice.bg_time_slice.clone()),
            ],
        );
        let name = format!(
            "bg-hero-stats-{}-{}",
            self.slice.bg_mmr_slice, self.slice.bg_time_slice
        );
        let json = self.load_raw(
            http,
            &name,
            &url,
            parse::is_valid_bg_hero_payload,
            CloudEndpointKind::BgHero,
        )?;
        let map = parse::parse_bg_hero_stats(&json);
        (!map.is_empty()).then_some(map)
    }

    /// 战棋饰品：选取后平均名次 / 选取率（云统计开关关闭时不出网）。
    ///
    /// 端点只带时间窗；MMR 分层在载荷里，按当前 `bgMmrSlice` 取（缺省全体 100）。
    pub fn bg_trinket_stats(
        &mut self,
        http: &dyn HttpClient,
    ) -> Option<IndexMap<String, BgTrinketCloudStat>> {
        if !self.enabled {
            return None;
        }
        let time = self.slice.bg_time_slice.clone();
        let url = self.endpoint_url(
            EndpointField::BgTrinketStatsPath,
            &[("time", time.as_str())],
        );
        let name = format!("bg-trinket-stats-{time}");
        let json = self.load_raw(
            http,
            &name,
            &url,
            bg_trinkets::is_valid_bg_trinket_payload,
            CloudEndpointKind::BgTrinket,
        )?;
        let mmr = bg_trinkets::bg_mmr_percent(&self.slice.bg_mmr_slice).unwrap_or(100);
        let map = bg_trinkets::parse_bg_trinket_stats(&json, mmr);
        (!map.is_empty()).then_some(map)
    }

    /// 竞技场卡牌统计。
    ///
    /// `context = "global"` 为全职业表；`mage` 等为 Firestone 职业分表。
    /// 用户覆盖路径若不含 `{context}`，非 global 请求返回 `None`，避免把全职业表误标成职业表。
    pub fn arena_card_stats(
        &mut self,
        http: &dyn HttpClient,
        mode: &str,
        context: &str,
    ) -> Option<IndexMap<String, ArenaCardCloudStat>> {
        if !self.enabled {
            return None;
        }
        let ctx = parse::normalize_arena_stat_context(Some(context));
        if ctx != "global"
            && !parse::arena_endpoint_supports_context(&self.endpoints.arena_cards_path)
        {
            return None;
        }
        let mode_filter = if mode == "underground" {
            "arena-underground"
        } else {
            "arena"
        };
        let time = self.arena_time();
        let vars = [
            ("mode", mode_filter),
            ("time", time.as_str()),
            ("context", ctx.as_str()),
        ];
        let match_url = append_query_if_bare(
            &self.endpoint_url(EndpointField::ArenaCardsPath, &vars),
            "v=6",
        );
        let draft_url = append_query_if_bare(
            &self.endpoint_url(EndpointField::ArenaDraftPath, &vars),
            "v=6",
        );
        let match_name = format!("arena-cards-{mode_filter}-{time}-{ctx}");
        let draft_name = format!("arena-draft-{mode_filter}-{time}-{ctx}");
        let match_json = self.load_raw(
            http,
            &match_name,
            &match_url,
            parse::is_valid_arena_match_payload,
            CloudEndpointKind::ArenaCards,
        );
        let draft_json = self.load_raw(
            http,
            &draft_name,
            &draft_url,
            parse::is_valid_arena_draft_payload,
            CloudEndpointKind::ArenaDraft,
        );
        let map = parse::parse_arena_card_stats(
            match_json.as_ref().unwrap_or(&Value::Null),
            draft_json.as_ref(),
        );
        (!map.is_empty()).then_some(map)
    }

    /// 竞技场职业总表。
    pub fn arena_class_stats(
        &mut self,
        http: &dyn HttpClient,
        mode: &str,
    ) -> Option<IndexMap<String, ArenaClassCloudStat>> {
        if !self.enabled {
            return None;
        }
        let mode_filter = if mode == "underground" {
            "arena-underground"
        } else {
            "arena"
        };
        let time = self.arena_time();
        let url = append_query_if_bare(
            &self.endpoint_url(
                EndpointField::ArenaClassesPath,
                &[("mode", mode_filter), ("time", time.as_str())],
            ),
            "v=4",
        );
        let name = format!("arena-classes-{mode_filter}-{time}");
        let json = self.load_raw(
            http,
            &name,
            &url,
            |payload| !parse::parse_arena_class_stats(payload).is_empty(),
            CloudEndpointKind::ArenaCards,
        )?;
        let map = parse::parse_arena_class_stats(&json);
        (!map.is_empty()).then_some(map)
    }

    /// Firestone 竞技场发现样本及其统计补丁号。
    pub fn arena_discover_pool(&mut self, http: &dyn HttpClient) -> Option<ArenaDiscoverSamples> {
        if !self.enabled {
            return None;
        }
        let url = self.endpoint_url(EndpointField::ArenaDiscoverPath, &[]);
        let json = self.load_raw(
            http,
            "arena-discover-latest",
            &url,
            parse::is_valid_arena_discover_payload,
            CloudEndpointKind::ArenaCards,
        )?;
        let ids = parse::parse_arena_discover_pool(&json);
        (!ids.is_empty()).then_some(ArenaDiscoverSamples {
            card_ids: ids,
            patch: json
                .get("patch")
                .and_then(Value::as_i64)
                .filter(|patch| *patch > 0),
        })
    }

    /// Firestone 竞技场 / 地下竞技场传说卡牌包统计（固定拉取 `last-patch`，区分 `arena` / `arena-underground`）。
    pub(super) fn arena_legendary_buckets(
        &mut self,
        http: &dyn HttpClient,
        mode: &str,
    ) -> Option<hm_core::tracker::ArenaBucketReference> {
        if !self.enabled {
            return None;
        }
        let mode_filter = if mode == "underground" || mode == "arena-underground" {
            "arena-underground"
        } else {
            "arena"
        };
        let url = self.endpoint_url(
            EndpointField::ArenaLegendaryBucketsPath,
            // 部分 20.x 解包缓存来自统计页，路径里还带有 {time}。
            &[("mode", mode_filter), ("time", "last-patch")],
        );
        let name = format!("arena-legendary-buckets-{mode_filter}-last-patch");
        let result = self.load_raw_result(
            http,
            &name,
            &url,
            parse::is_valid_arena_legendary_buckets_payload,
            CloudEndpointKind::ArenaCards,
        )?;
        let buckets = parse::parse_arena_legendary_buckets(&result.data);
        // 与全局选牌统计共享缓存。只用同模式、同 last-patch 切片的新鲜样本作排除证据。
        let standalone = if result.fresh {
            let vars = [
                ("mode", mode_filter),
                ("time", "last-patch"),
                ("context", "global"),
            ];
            let draft_url = append_query_if_bare(
                &self.endpoint_url(EndpointField::ArenaDraftPath, &vars),
                "v=6",
            );
            self.load_raw_result(
                http,
                &format!("arena-draft-{mode_filter}-last-patch-global"),
                &draft_url,
                parse::is_valid_arena_draft_payload,
                CloudEndpointKind::ArenaDraft,
            )
            .filter(|draft| draft.fresh)
            .and_then(|draft| parse::arena_standalone_offers(&draft.data))
        } else {
            None
        };
        Some(hm_core::tracker::ArenaBucketReference::new(
            buckets,
            standalone.as_deref().unwrap_or_default(),
        ))
    }

    /// Firestone 拼装观测统计原文件。`mode` 为 `constructed` / `arena` / `brawl` / `all`。
    pub fn assemble_card_pools(&mut self, http: &dyn HttpClient, mode: &str) -> Option<Value> {
        if !self.enabled {
            return None;
        }
        let (file, url) = crate::cards::assemble_pools::POOL_FILES
            .iter()
            .copied()
            .find(|(name, _)| *name == mode)?;
        self.load_raw(
            http,
            &format!("assemble-card-pools-{file}"),
            url,
            crate::cards::assemble_pools::is_valid_cloud_payload,
            CloudEndpointKind::AssemblePools,
        )
    }

    /// 构筑原型胜率（与 [`Self::get_constructed_card_stats_with_archetype`] 同切片、同缓存键）。
    pub fn constructed_archetypes(
        &mut self,
        http: &dyn HttpClient,
    ) -> Option<IndexMap<String, ConstructedArchetypeCloudStat>> {
        if !self.enabled {
            return None;
        }
        let url = self.constructed_overview_url();
        let name = format!("constructed-archetypes-{}", self.constructed_cache_slice());
        let json = self.load_raw(
            http,
            &name,
            &url,
            parse::is_valid_constructed_overview_payload,
            CloudEndpointKind::ConstructedOverview,
        )?;
        let map = parse::parse_constructed_archetypes(&json);
        (!map.is_empty()).then_some(map)
    }

    /// 原型库刷新的输入：当前切片的原型概览 + 场次最多的 `top_n` 个原型明细。
    ///
    /// 与云统计同一套端点、缓存与校验。**`enabled = false` 时直接返回 `None`、不发任何请求**
    /// （挂在云统计开关下，关掉即不出网）。概览拿不到或为空也是 `None`；个别明细失败
    /// 记进 [`ArchetypeRefreshInputs::failed`]，不拖垮整份。
    pub fn archetype_refresh_inputs(
        &mut self,
        http: &dyn HttpClient,
        top_n: usize,
    ) -> Option<ArchetypeRefreshInputs> {
        if !self.enabled {
            return None;
        }
        let url = self.constructed_overview_url();
        let name = format!("constructed-archetypes-{}", self.constructed_cache_slice());
        let overview = self.load_raw(
            http,
            &name,
            &url,
            parse::is_valid_constructed_overview_payload,
            CloudEndpointKind::ConstructedOverview,
        )?;
        let mut top = parse::parse_overview_archetypes(&overview);
        top.truncate(top_n);
        if top.is_empty() {
            return None;
        }
        let picks: Vec<parse::ConstructedArchetypePick> = top
            .iter()
            .map(|a| parse::ConstructedArchetypePick {
                id: a.id,
                name: Some(a.name.clone()),
                total_games: Some(a.total_games),
                hero_card_class: None,
            })
            .collect();
        let details = self.load_constructed_archetype_details(http, &picks);
        let got: IndexSet<i64> = details.iter().map(|d| d.id).collect();
        let failed = top
            .iter()
            .map(|a| a.id)
            .filter(|id| !got.contains(id))
            .collect();
        Some(ArchetypeRefreshInputs {
            top,
            details: details.into_iter().map(|d| (d.id, d.rows)).collect(),
            failed,
            format: self.constructed_format(),
            rank: self.slice.constructed_rank.clone(),
            time: self.slice.constructed_time.clone(),
        })
    }

    fn constructed_overview_url(&self) -> String {
        self.endpoint_url(
            EndpointField::ConstructedOverviewPath,
            &[
                ("format", &self.constructed_format()),
                ("rank", &self.slice.constructed_rank),
                // 构筑端点只认 past-7 / past-3（计划外修复，见 slices::constructed_time_url_slug）
                (
                    "time",
                    slices::constructed_time_url_slug(&self.slice.constructed_time),
                ),
            ],
        )
    }

    /* ---------------- 构筑单卡统计 ---------------- */

    /// 只读同赛制、段位与时间窗的聚合缓存，可以先于整轮网络刷新发布。
    pub(super) fn cached_constructed_card_stats(&self) -> Option<ConstructedStatsOutcome> {
        if !self.enabled {
            return None;
        }
        let key = format!("constructed-cards-agg-{}", self.constructed_cache_slice());
        let cached = self.read_envelope(&key)?;
        let (stats, source_updated_at) = decode_constructed_aggregate(&cached.data);
        Some(ConstructedStatsOutcome {
            stats: Some(stats?),
            selection: Some(ConstructedSelection::Aggregate),
            constructed_updated_at: Some(cached.fetched_at),
            constructed_source_updated_at: source_updated_at,
            ..Default::default()
        })
    }

    /// 构筑卡牌 meta：拉取原型概览 + 场次最多的若干原型明细，加权合并 `cardsData`。
    ///
    /// 概览与明细均取当前 format/rank/time 同一切片；概览复用同一缓存键避免重复拉取。
    /// 结构不可用时 `stats` 为 `None`。
    pub(super) fn get_constructed_card_stats_with_archetype(
        &mut self,
        http: &dyn HttpClient,
        preferred_card_ids: &[String],
        slice: Option<&ConstructedMulliganSlice>,
        hero_class: Option<&str>,
        deck_fingerprint: Option<&str>,
        complete_deck_match: Option<&CompleteDeckArchetype>,
    ) -> ConstructedStatsOutcome {
        if !self.enabled {
            return ConstructedStatsOutcome::default();
        }
        let preferred: IndexSet<String> = preferred_card_ids
            .iter()
            .map(|id| crate::cards::strip_set_prefix(id).to_string())
            .filter(|id| !id.is_empty())
            .collect();
        let agg_key = format!("constructed-cards-agg-{}", self.constructed_cache_slice());
        let cached = self.cached_constructed_card_stats();
        let cached_at = cached.as_ref().and_then(|data| data.constructed_updated_at);

        let fallback = |svc: &mut Self| -> ConstructedStatsOutcome {
            if let Some(at) = cached_at {
                if is_cache_fresh(at, svc.now(), CLOUD_CACHE_TTL_MS as f64) {
                    svc.note_fresh(at);
                } else {
                    svc.note_stale(at);
                }
            }
            cached.clone().unwrap_or_default()
        };
        if preferred.is_empty()
            && cached_at.is_some_and(|at| is_cache_fresh(at, self.now(), CLOUD_CACHE_TTL_MS as f64))
        {
            return fallback(self);
        }

        // Only the public archetype ID goes to the established detail endpoint.
        // The current deck identity is used solely for a local catalog lookup.
        let format = self.constructed_format();
        let catalog_match = deck_fingerprint
            .filter(|_| !preferred.is_empty())
            .and_then(|deck| {
                let key = format!("constructed-decks-{}", self.constructed_cache_slice());
                let cache = self.read_envelope(&key)?;
                super::meta_decks::public_deck_archetype(&cache.data, deck, &format, hero_class)
            });
        let mut catalog_detail = catalog_match.as_ref().and_then(|pick| {
            let detail = self
                .load_constructed_archetype_details(http, std::slice::from_ref(pick))
                .pop()?;
            (detail.raw.get("id").and_then(Value::as_i64) == Some(pick.id)
                && detail.raw.get("format").and_then(Value::as_str) == Some(format.as_str()))
            .then_some(detail)
        });
        if let Some(outcome) = catalog_detail.as_ref().and_then(|detail| {
            let matched = count_detail_overlap(&detail.rows, &preferred);
            let matched = if matched > 0 {
                matched
            } else {
                preferred.len() as i64
            };
            constructed_archetype_outcome(detail, matched, slice, None)
        }) {
            return outcome;
        }

        let overview_url = self.constructed_overview_url();
        let overview_name = format!("constructed-archetypes-{}", self.constructed_cache_slice());
        let Some(overview) = self.load_raw_result(
            http,
            &overview_name,
            &overview_url,
            parse::is_valid_constructed_overview_payload,
            CloudEndpointKind::ConstructedOverview,
        ) else {
            return fallback(self);
        };
        let Some(list) = overview
            .data
            .get("archetypeStats")
            .and_then(Value::as_array)
            .filter(|l| !l.is_empty())
        else {
            return fallback(self);
        };
        if let Some(outcome) = complete_deck_match
            .filter(|_| catalog_match.is_none())
            .and_then(|archetype| {
                let detail = self.load_complete_deck_archetype(http, list, &format, archetype)?;
                let overlap = count_detail_overlap(&detail.rows, &preferred);
                let matched = if overlap > 0 {
                    overlap
                } else {
                    archetype.matched_cards as i64
                };
                constructed_archetype_outcome(&detail, matched, slice, overview.source_updated_at)
            })
        {
            return outcome;
        }
        let (top, mut plan_all) = parse::select_constructed_archetypes_default(list, hero_class);
        if top.is_empty() {
            return fallback(self);
        }
        let hot_ids: IndexSet<i64> = top.iter().map(|a| a.id).collect();
        if let Some(pick) = catalog_match.as_ref() {
            plan_all.retain(|plan| plan.id != pick.id);
        }
        let mut details = self.load_constructed_archetype_details(http, &plan_all);
        details.extend(catalog_detail.take());
        let hot_details: Vec<&ConstructedArchetypeDetail> =
            details.iter().filter(|d| hot_ids.contains(&d.id)).collect();
        let coverage = hot_details.len() as f64 / top.len() as f64;
        // 早退判断先做：覆盖率不足时下面两个时间戳的归并是白算的
        if coverage < CONSTRUCTED_MIN_DETAIL_COVERAGE {
            return fallback(self);
        }
        let fresh_coverage =
            hot_details.iter().filter(|d| d.fresh).count() as f64 / top.len() as f64;
        let fetched_at = hot_details
            .iter()
            .map(|d| d.fetched_at)
            .fold(overview.fetched_at, f64::min);
        let mut times: Vec<Option<f64>> = vec![overview.source_updated_at];
        times.extend(hot_details.iter().map(|d| d.source_updated_at));
        let source_updated_at = parse::earliest_source_updated_at(&times);

        if !preferred.is_empty() {
            if catalog_match.is_none() {
                if let Some(outcome) = pick_preferred_constructed_archetype(&details, &preferred)
                    .and_then(|(selected, matched_cards)| {
                        constructed_archetype_outcome(
                            selected,
                            matched_cards,
                            slice,
                            overview.source_updated_at,
                        )
                    })
                {
                    return outcome;
                }
            }
            // 未命中单一原型：用热门 + 本职业明细合并供留牌查询
            let combined = parse::parse_constructed_card_stats(
                &details.iter().map(|d| d.rows.clone()).collect::<Vec<_>>(),
            );
            if valid_card_map(&combined) {
                let hot_map = parse::parse_constructed_card_stats(
                    &hot_details
                        .iter()
                        .map(|d| d.rows.clone())
                        .collect::<Vec<_>>(),
                );
                if overview.fresh
                    && fresh_coverage >= CONSTRUCTED_MIN_DETAIL_COVERAGE
                    && valid_card_map(&hot_map)
                {
                    let payload = aggregate_payload(&hot_map, source_updated_at);
                    self.write_cache(&agg_key, &payload, fetched_at);
                }
                return ConstructedStatsOutcome {
                    stats: Some(combined),
                    selection: Some(ConstructedSelection::Aggregate),
                    constructed_updated_at: Some(fetched_at),
                    constructed_source_updated_at: source_updated_at,
                    ..Default::default()
                };
            }
        }
        let map = parse::parse_constructed_card_stats(
            &hot_details
                .iter()
                .map(|d| d.rows.clone())
                .collect::<Vec<_>>(),
        );
        if !valid_card_map(&map) {
            return fallback(self);
        }
        // stale 明细可用于只读回落，但不得把旧数据重新盖章成「刚更新」的聚合缓存
        if !overview.fresh || fresh_coverage < CONSTRUCTED_MIN_DETAIL_COVERAGE {
            if cached.is_some() {
                return fallback(self);
            }
            return ConstructedStatsOutcome {
                stats: Some(map),
                selection: Some(ConstructedSelection::Aggregate),
                constructed_updated_at: Some(fetched_at),
                constructed_source_updated_at: source_updated_at,
                ..Default::default()
            };
        }
        let payload = aggregate_payload(&map, source_updated_at);
        self.write_cache(&agg_key, &payload, fetched_at);
        self.note_fresh(fetched_at);
        ConstructedStatsOutcome {
            stats: Some(map),
            selection: Some(ConstructedSelection::Aggregate),
            constructed_updated_at: Some(fetched_at),
            constructed_source_updated_at: source_updated_at,
            ..Default::default()
        }
    }

    fn load_complete_deck_archetype(
        &mut self,
        http: &dyn HttpClient,
        overview: &[Value],
        format: &str,
        archetype: &CompleteDeckArchetype,
    ) -> Option<ConstructedArchetypeDetail> {
        let id = archetype.cloud_id;
        if id <= 0 || archetype.cloud_key.is_empty() {
            return None;
        }
        let name = &archetype.cloud_key;
        let class = parse::normalize_constructed_class_key(&archetype.klass);
        let agrees = |row: &Value| {
            row.get("id").and_then(Value::as_i64) == Some(id)
                && row.get("format").and_then(Value::as_str) == Some(format)
                && row.get("name").and_then(Value::as_str) == Some(name.as_str())
                && row
                    .get("heroCardClass")
                    .and_then(Value::as_str)
                    .is_some_and(|key| parse::normalize_constructed_class_key(key) == class)
        };
        if !overview.iter().any(agrees) {
            return None;
        }
        let pick = parse::ConstructedArchetypePick {
            id,
            name: Some(name.clone()),
            ..Default::default()
        };
        self.load_constructed_archetype_details(http, &[pick])
            .pop()
            .filter(|detail| agrees(&detail.raw))
    }

    /// 抓取前 N 个原型的卡牌明细；抓不到或形状不对的原型丢弃。
    fn load_constructed_archetype_details(
        &mut self,
        http: &dyn HttpClient,
        top: &[parse::ConstructedArchetypePick],
    ) -> Vec<ConstructedArchetypeDetail> {
        let mut out = Vec::new();
        for a in top {
            let url = self.endpoint_url(
                EndpointField::ConstructedArchetypePath,
                &[
                    ("format", &self.constructed_format()),
                    ("rank", &self.slice.constructed_rank),
                    (
                        "time",
                        slices::constructed_time_url_slug(&self.slice.constructed_time),
                    ),
                    ("id", &a.id.to_string()),
                ],
            );
            let name = format!(
                "constructed-archetype-{}-{}",
                self.constructed_cache_slice(),
                a.id
            );
            let Some(loaded) = self.load_raw_result(
                http,
                &name,
                &url,
                parse::is_valid_constructed_detail_payload,
                CloudEndpointKind::ConstructedDetail,
            ) else {
                continue;
            };
            let Some(cards_data) = loaded.data.get("cardsData").and_then(Value::as_array) else {
                continue;
            };
            // 逐行过滤成 object 再解析
            let rows: Vec<ConstructedCardDataRow> = cards_data
                .iter()
                .filter(|row| row.is_object())
                .map(|row| serde_json::from_value(row.clone()).unwrap_or_default())
                .collect();
            out.push(ConstructedArchetypeDetail {
                id: a.id,
                name: a.name.clone().unwrap_or_else(|| a.id.to_string()),
                rows,
                raw: loaded.data,
                fresh: loaded.fresh,
                fetched_at: loaded.fetched_at,
                source_updated_at: loaded.source_updated_at,
            });
        }
        out
    }
}

/// [`CloudStatsService::archetype_refresh_inputs`] 的产出。
#[derive(Debug, Clone, PartialEq)]
pub struct ArchetypeRefreshInputs {
    /// 云端 top（按场次降序，已截到 `top_n`）。
    pub top: Vec<parse::CloudArchetypeRow>,
    /// 拉到的明细：云端原型 id → `cardsData` 行。
    pub details: Vec<(i64, Vec<ConstructedCardDataRow>)>,
    /// 明细没拉到的云端原型 id。
    pub failed: Vec<i64>,
    /// 切片（写进草稿，界面如实标注）。
    pub format: String,
    pub rank: String,
    pub time: String,
}

/// 单个原型的卡牌明细抓取结果。
#[derive(Debug, Clone, PartialEq)]
struct ConstructedArchetypeDetail {
    id: i64,
    name: String,
    rows: Vec<ConstructedCardDataRow>,
    /// 原始明细载荷（切片取行时要读 `coinPlayInfo` / `matchupInfo`）。
    raw: Value,
    fresh: bool,
    fetched_at: f64,
    source_updated_at: Option<f64>,
}

fn constructed_archetype_outcome(
    selected: &ConstructedArchetypeDetail,
    matched_cards: i64,
    slice: Option<&ConstructedMulliganSlice>,
    overview_updated_at: Option<f64>,
) -> Option<ConstructedStatsOutcome> {
    if !selected.fresh {
        return None;
    }
    let picked = parse::pick_constructed_slice_rows(&selected.raw, slice);
    let mut stats = parse::parse_constructed_card_stats(std::slice::from_ref(&picked.rows));
    let mut applied = picked.applied.clone();
    if !applied.is_empty() {
        let unsliced = parse::parse_constructed_card_stats(std::slice::from_ref(&selected.rows));
        if !valid_card_map(&stats) {
            stats = unsliced;
            applied = ConstructedMulliganSlice::default();
        } else if valid_card_map(&unsliced) {
            stats = parse::merge_constructed_slice_fallback(&stats, &unsliced);
        }
    }
    valid_card_map(&stats).then(|| ConstructedStatsOutcome {
        stats: Some(stats),
        mulligan_observations: constructed_mulligan_observations(
            selected,
            &picked,
            !applied.is_empty(),
        ),
        detail_raw: Some(std::sync::Arc::new(selected.raw.clone())),
        selection: Some(ConstructedSelection::Archetype {
            archetype_id: selected.id,
            archetype_name: selected.name.clone(),
            matched_cards,
            coin_play: applied.coin_play,
            opponent_class: applied.opponent_class,
        }),
        constructed_updated_at: Some(selected.fetched_at),
        constructed_source_updated_at: parse::earliest_source_updated_at(&[
            selected.source_updated_at,
            overview_updated_at,
        ]),
    })
}

/// 基于已缓存的原型原始 JSON 即时按任意先后手 / 对手切片生成留牌观测表（零网络开销）。
#[must_use]
pub fn constructed_mulligan_observations_for_raw(
    raw: &Value,
    slice: &ConstructedMulliganSlice,
) -> IndexMap<String, hm_core::overlay_stage::ConstructedMulliganStageStat> {
    let base_rows = parse::as_constructed_card_rows(raw.get("cardsData")).unwrap_or_default();
    let picked = parse::pick_constructed_slice_rows(raw, Some(slice));
    let sliced = !picked.applied.is_empty();
    build_constructed_mulligan_observations(raw, &base_rows, &picked, sliced)
}

fn constructed_mulligan_observations(
    detail: &ConstructedArchetypeDetail,
    picked: &parse::PickedSliceRows,
    sliced: bool,
) -> IndexMap<String, hm_core::overlay_stage::ConstructedMulliganStageStat> {
    build_constructed_mulligan_observations(&detail.raw, &detail.rows, picked, sliced)
}

fn build_constructed_mulligan_observations(
    raw: &Value,
    base_rows: &[ConstructedCardDataRow],
    picked: &parse::PickedSliceRows,
    sliced: bool,
) -> IndexMap<String, hm_core::overlay_stage::ConstructedMulliganStageStat> {
    use hm_core::overlay_stage::ConstructedMulliganStageStat;

    let build_rows = |rows: &[ConstructedCardDataRow], baseline, sliced| {
        parse::parse_constructed_observations(rows)
            .into_iter()
            .filter_map(move |(id, mut stat)| {
                if stat.mull_keep.is_none() && stat.mull_wr.is_none() {
                    return None;
                }
                stat.mull_keep_n = stat.mull_keep.and(stat.mull_keep_n);
                stat.mull_wr_n = stat.mull_wr.and(stat.mull_wr_n);
                stat.mull_keep_sliced = stat.mull_keep.map(|_| sliced);
                stat.mull_wr_sliced = stat.mull_wr.map(|_| sliced);
                Some((
                    id,
                    ConstructedMulliganStageStat {
                        entry: stat.to_vm(),
                        baseline,
                    },
                ))
            })
    };
    if !sliced {
        return build_rows(base_rows, parse::constructed_mulligan_baseline(raw), false).collect();
    }
    let mut observations: IndexMap<_, _> =
        build_rows(base_rows, parse::constructed_mulligan_baseline(raw), false).collect();
    for (id, scoped) in build_rows(&picked.rows, picked.baseline, true) {
        let base = observations.entry(id).or_insert_with(|| scoped.clone());
        let scoped_entry = &scoped.entry;
        let base_entry = &base.entry;
        let prefer_scope = if scoped_entry.mull_keep.is_none() && base_entry.mull_keep.is_none() {
            scoped_entry.mull_wr_reliable == Some(true)
                || scoped_entry.mull_wr_n > base_entry.mull_wr_n
        } else {
            scoped_entry.mull_keep_reliable == Some(true)
                || scoped_entry.mull_keep_n > base_entry.mull_keep_n
        };
        if prefer_scope {
            *base = scoped;
        }
    }
    observations
}

/// 逐卡统计表按字符串键、数值字段序列化，不会失败；失败时当「非法」或写 `null` 都会把好数据静默丢掉。
fn card_map_value(map: &IndexMap<String, ConstructedCardCloudStat>) -> Value {
    serde_json::to_value(map).expect("逐卡统计表按字符串键、数值字段序列化")
}

fn valid_card_map(map: &IndexMap<String, ConstructedCardCloudStat>) -> bool {
    parse::is_valid_constructed_card_map(&card_map_value(map))
}

fn aggregate_payload(
    stats: &IndexMap<String, ConstructedCardCloudStat>,
    source_updated_at: Option<f64>,
) -> Value {
    let mut obj = serde_json::Map::new();
    obj.insert("stats".into(), card_map_value(stats));
    if let Some(t) = source_updated_at {
        obj.insert("sourceUpdatedAt".into(), Value::from(t));
    }
    Value::Object(obj)
}

/// 聚合缓存正文解码（`{ stats, sourceUpdatedAt }`）；`stats` 缺失或不合法即「无旧聚合」。
fn decode_constructed_aggregate(
    data: &Value,
) -> (
    Option<IndexMap<String, ConstructedCardCloudStat>>,
    Option<f64>,
) {
    let stats = data
        .get("stats")
        .filter(|s| parse::is_valid_constructed_card_map(s))
        .and_then(|v| serde_json::from_value(v.clone()).ok());
    let source_updated_at = data
        .get("sourceUpdatedAt")
        .and_then(Value::as_f64)
        .filter(|n| n.is_finite());
    (stats, source_updated_at)
}

/// 统计原型明细 `rows` 与 `preferred` 去重卡号集合的实际命中张数。
fn count_detail_overlap(
    rows: &[parse::ConstructedCardDataRow],
    preferred: &IndexSet<String>,
) -> i64 {
    let mut seen: IndexSet<&str> = IndexSet::new();
    let mut matched = 0i64;
    for row in rows {
        let Some(id) = row
            .card_id
            .as_deref()
            .map(crate::cards::strip_set_prefix)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        if seen.contains(id) {
            continue;
        }
        seen.insert(id);
        if preferred.contains(id) {
            matched += 1;
        }
    }
    matched
}

/// 当前卡组最像哪个原型。
///
/// 按命中卡数排序，命中 ≥ `max(5, 卡组卡数一半)` 且领先第二名 ≥ 2 才算可信；
/// 否则返回 `None`（调用方回落全原型聚合）。
fn pick_preferred_constructed_archetype<'a>(
    details: &'a [ConstructedArchetypeDetail],
    preferred: &IndexSet<String>,
) -> Option<(&'a ConstructedArchetypeDetail, i64)> {
    let mut ranked: Vec<(&ConstructedArchetypeDetail, i64)> = details
        .iter()
        .map(|detail| (detail, count_detail_overlap(&detail.rows, preferred)))
        .collect();
    ranked.sort_by_key(|r| std::cmp::Reverse(r.1));
    let selected = ranked.first()?;
    let runner_up = ranked.get(1).map_or(0, |r| r.1);
    let min_match = 5i64.max((preferred.len() as f64 * 0.5).ceil() as i64);
    (selected.1 >= min_match && selected.1 >= runner_up + 2).then_some(*selected)
}

/// 只读信封头部取 `fetchedAt`。
fn parse_envelope_head(text: &str) -> Option<f64> {
    let rest = text.trim_start().strip_prefix('{')?.trim_start();
    let rest = rest.strip_prefix("\"fetchedAt\"")?.trim_start();
    let rest = rest.strip_prefix(':')?.trim_start();
    let digits: String = rest
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '-' || *c == '.')
        .collect();
    digits.parse().ok()
}

#[cfg(test)]
#[path = "service_tests.rs"]
mod tests;
