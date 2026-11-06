//! Firestone 公开静态统计服务（`archive/electron-ts:src/main/cloudStats.ts` 的 `CloudStatsService`）。
//!
//! S3 gzip JSON，无需鉴权。磁盘缓存 `<cacheDir>/<key>.json`，TTL 12 h；
//! 网络失败静默回落缓存或 `None`。数据来源致谢：Firestone / Zero-to-Heroes。
//!
//! # 磁盘格式（**必须与 TS 逐字节兼容**）
//!
//! `<cacheDir>/<name>.json` = `{"fetchedAt":<number>,"data":<原始端点载荷>}`。
//! `fetchedAt` 固定写在最前，[`CloudStatsService::oldest_cache_age_ms`] 只读文件头 64 字节
//! 就能拿到时间戳（D-16），不必整份 parse 多 MB 的缓存。缓存键：
//!
//! | 键 | 端点 |
//! | --- | --- |
//! | `arena-meta-patch` | `patches.json`（两个补丁字段共用，沿用历史名） |
//! | `bg-hero-stats-<mmr>-<time>` | 战棋英雄概览 |
//! | `bg-trinket-stats-<time>` | 战棋饰品统计（WP-4C；mmr 分层在载荷里，键不带 mmr） |
//! | `arena-cards-<mode>-<time>-<context>` | 竞技场卡表 |
//! | `arena-draft-<mode>-<time>-<context>` | 竞技场选秀表 |
//! | `arena-classes-<mode>-<time>` | 竞技场职业总表 |
//! | `arena-discover-latest` | 竞技场发现池 |
//! | `constructed-archetypes-<slice>` | 构筑原型概览 |
//! | `constructed-archetype-<slice>-<id>` | 构筑原型明细 |
//! | `constructed-cards-agg-<slice>` | 合并后的聚合件（`data` 是 `{ stats, sourceUpdatedAt }`，不是端点原始载荷） |
//!
//! # 与 TS 的结构性差异
//!
//! | TS | Rust | 理由 |
//! | --- | --- | --- |
//! | `endpointInflight` / `constructedInflight` 单飞 | 无 | 本实现阻塞、`&mut self`，同一实例上不可能有两次调用交错（见 [`crate::net::http_client`] 模块头） |
//! | `constructedGeneration` 代际提交 | 无 | 同上：没有「过期代际写实例字段」这回事 |
//! | `reportSelection` 回调 | 返回值里的 [`ConstructedStatsOutcome`] | 数据层不持有 UI 回调 |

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
use crate::net::http_client::{parse_maybe_gz_json, HttpClient, HttpError, HttpRequest};
use indexmap::{IndexMap, IndexSet};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::PathBuf;
use std::time::Duration;

const FETCH_TIMEOUT_MS: u64 = 15_000;
/// 时钟回拨 / 快照恢复后 `fetchedAt` 落在未来时的容忍上限；超过视为损坏。
const CLOCK_SKEW_MAX_MS: f64 = 7.0 * 24.0 * 60.0 * 60.0 * 1000.0;
/// 普通端点响应上限（实测最大明细 ≈ 3 MB；16 MB 留余量）。
const RESPONSE_MAX_BYTES: u64 = 16 * 1024 * 1024;
/// 构筑概览包含全部原型：2026-10-15 狂野正文 21,851,729 B、gzip 1,942,185 B。
/// reqwest 会先解 Content-Encoding，再交给受限读取；概览按解压预算收，其他端点仍为 16 MiB。
const GUNZIP_MAX_BYTES: u64 = 64 * 1024 * 1024;
/// `cloud-cache/` 清理阈值（D-07）：mtime 超过 14×TTL（7 天）视为废弃。
pub const CLOUD_CACHE_PRUNE_AGE_MS: f64 = 14.0 * CLOUD_CACHE_TTL_MS as f64;
/// 只读信封头部即可拿到 `fetchedAt`（`wrapCache` 固定把它写在最前）。
const ENVELOPE_HEAD_BYTES: usize = 64;

/// 可注入时钟（TS 的 `opts.now`）。
pub trait Clock: Send + Sync + std::fmt::Debug {
    /// 当前 epoch 毫秒。
    fn now_ms(&self) -> f64;
}

/// 墙钟。
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now_ms(&self) -> f64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0.0, |d| d.as_millis() as f64)
    }
}

/// 固定 / 可推进的测试时钟。
#[derive(Debug)]
pub struct FixedClock(std::sync::Mutex<f64>);

impl FixedClock {
    /// 从某个时刻开始。
    #[must_use]
    pub fn new(now_ms: f64) -> Self {
        Self(std::sync::Mutex::new(now_ms))
    }
    /// 推进时钟（只有本 crate 的单测用；R7-X3）。
    #[cfg(test)]
    pub fn advance(&self, delta_ms: f64) {
        if let Ok(mut t) = self.0.lock() {
            *t += delta_ms;
        }
    }
}

impl Clock for FixedClock {
    fn now_ms(&self) -> f64 {
        self.0.lock().map_or(0.0, |t| *t)
    }
}

/// 端点类别（P2-20c）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CloudEndpointKind {
    BgHero,
    /// 战棋饰品统计（WP-4C）
    BgTrinket,
    ArenaCards,
    ArenaDraft,
    /// `patches.json` 配置端点：既不是卡表也不是榜单，单列一类。
    ArenaMetaPatch,
    ConstructedOverview,
    ConstructedDetail,
    /// 未登记的缓存键：分类不得再悄悄冒充 `arenaCards`。
    Unknown,
}

/// 端点失败原因。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CloudEndpointFailReason {
    Network,
    Http,
    InvalidPayload,
}

/// 单端点最近一次失败。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudEndpointError {
    pub ts: f64,
    pub reason: CloudEndpointFailReason,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

/// 单端点健康状态。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudEndpointStatus {
    pub kind: Option<CloudEndpointKind>,
    /// 当前所用数据的抓取时间（新鲜网络、TTL 内缓存或 stale 回落的落盘时间）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_success_ts: Option<f64>,
    /// 最近一次失败原因；端点恢复后清空。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_error: Option<CloudEndpointError>,
    /// 最近一次加载未能获得 TTL 内有效数据（stale 回落或彻底失败）。
    pub degraded: bool,
    /// 最近一次磁盘落盘失败；内存数据仍可用。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub persist_failed: Option<bool>,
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

/// [`CloudStatsService::get_constructed_card_stats`] 的完整产出。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ConstructedStatsOutcome {
    pub stats: Option<IndexMap<String, ConstructedCardCloudStat>>,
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
/// 编排一轮刷新（AR-01 / FN-D-02），出网期间不占服务锁。
#[derive(Debug, Clone)]
pub struct CloudStatsService {
    cache_dir: PathBuf,
    endpoints: CloudEndpointsConfig,
    patches_url: String,
    clock: std::sync::Arc<dyn Clock>,
    endpoint_status_by_name: IndexMap<String, CloudEndpointStatus>,
    persist_failed_warned: IndexSet<String>,
    slice: CloudSlice,
    /// 设置开关；`false` 时公开方法一律返回 `None`。
    pub enabled: bool,
    /// 最近一次「新鲜」数据的时间戳，只累进（D-04）。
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
    pub clock: std::sync::Arc<dyn Clock>,
}

impl Default for CloudStatsOptions {
    fn default() -> Self {
        Self {
            enabled: false,
            endpoints: CloudEndpointsConfig::default(),
            patches_url: PATCHES_CONFIG_URL.to_string(),
            clock: std::sync::Arc::new(SystemClock),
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
        self.clock.now_ms()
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

    /// 把锁外跑完的工作副本记回来（AR-01 / FN-D-02）。
    ///
    /// - `full_round = true`（整轮刷新）：端点状态整份换成副本的——与以前「每轮先
    ///   `configure_slice` 清空再逐个记」同口径；
    /// - `false`（按需补拉，如竞技场职业分表）：只按键覆盖副本碰过的端点。
    ///
    /// 两个时间戳只累进（D-04），告警去重集合取并集；只有整轮刷新更新切片与开关。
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

    fn constructed_format(&self) -> String {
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

    /// 当前切片的构筑段位与时间窗（设置里的拼写；按需端点复用，WP-4E 环境卡组）。
    #[must_use]
    pub fn constructed_rank_time(&self) -> (String, String) {
        (
            self.slice.constructed_rank.clone(),
            self.slice.constructed_time.clone(),
        )
    }

    /// 端点根（已含用户 `cloud-endpoints.json` 的 `base` 覆盖；WP-4E 环境卡组）。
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
    #[must_use]
    pub fn endpoint_statuses(&self) -> IndexMap<String, CloudEndpointStatus> {
        self.endpoint_status_by_name.clone()
    }

    /// 任一已访问端点处于降级即 `true`（UI 徽标的最小消费口径）。
    #[must_use]
    pub fn cloud_degraded(&self) -> bool {
        self.endpoint_status_by_name.values().any(|s| s.degraded)
    }

    fn note_endpoint_healthy(&mut self, name: &str, kind: CloudEndpointKind, fetched_at: f64) {
        if self
            .endpoint_status_by_name
            .get(name)
            .is_some_and(|s| s.degraded)
        {
            tracing::info!("[cloud] 端点 {name} 已恢复");
        }
        let persist_failed = self
            .endpoint_status_by_name
            .get(name)
            .and_then(|s| s.persist_failed);
        self.endpoint_status_by_name.insert(
            name.to_string(),
            CloudEndpointStatus {
                kind: Some(kind),
                last_success_ts: Some(fetched_at),
                last_error: None,
                degraded: false,
                persist_failed,
            },
        );
    }

    fn note_endpoint_degraded(
        &mut self,
        name: &str,
        kind: CloudEndpointKind,
        reason: CloudEndpointFailReason,
        detail: Option<String>,
        stale_fetched_at: Option<f64>,
    ) {
        let prev = self.endpoint_status_by_name.get(name).cloned();
        if prev
            .as_ref()
            .and_then(|p| p.last_error.as_ref())
            .is_none_or(|e| e.reason != reason || e.detail != detail)
        {
            tracing::warn!(
                "[cloud] 端点 {name} 失败：{reason:?}，{}；过期缓存回落={}",
                detail.as_deref().unwrap_or("无详细原因"),
                stale_fetched_at.is_some()
            );
        }
        let last_success_ts =
            stale_fetched_at.or_else(|| prev.as_ref().and_then(|p| p.last_success_ts));
        let now = self.now();
        self.endpoint_status_by_name.insert(
            name.to_string(),
            CloudEndpointStatus {
                kind: Some(kind),
                last_success_ts,
                last_error: Some(CloudEndpointError {
                    ts: now,
                    reason,
                    detail,
                }),
                degraded: true,
                persist_failed: prev.and_then(|p| p.persist_failed),
            },
        );
    }

    /// 由缓存键反推端点类别（只在「还没有显式类别就先写盘失败」的路径上用到）。
    #[must_use]
    pub fn infer_endpoint_kind(name: &str) -> CloudEndpointKind {
        if name.starts_with("bg-hero") {
            return CloudEndpointKind::BgHero;
        }
        if name.starts_with("bg-trinket") {
            return CloudEndpointKind::BgTrinket;
        }
        if name == "arena-meta-patch" {
            return CloudEndpointKind::ArenaMetaPatch;
        }
        if name.starts_with("arena-draft") {
            return CloudEndpointKind::ArenaDraft;
        }
        if name.starts_with("arena-") {
            return CloudEndpointKind::ArenaCards;
        }
        if name.starts_with("constructed-archetypes-") || name.starts_with("constructed-cards-agg-")
        {
            return CloudEndpointKind::ConstructedOverview;
        }
        if name.starts_with("constructed-archetype-") || name.starts_with("constructed-cards-") {
            return CloudEndpointKind::ConstructedDetail;
        }
        if name.starts_with("constructed-") {
            return CloudEndpointKind::ConstructedOverview;
        }
        CloudEndpointKind::Unknown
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
            // WP-4C：追加在末尾（调用方按下标取前几项）
            format!("bg-trinket-stats-{}", self.slice.bg_time_slice),
        ]
    }

    /// 当前切片磁盘缓存里最老的 `fetchedAt` 距今多久。
    ///
    /// 启动调度用最老年龄：任一端点快到期就该刷。只读文件头（D-16）。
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
    /// CR-33：以前把未来值夹成 now，时钟回拨后云缓存最长约 7.5 天不刷新且显示「刚更新」。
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

    /// 清理废弃缓存文件（D-07）。返回删除的文件名；失败静默。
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
            if std::fs::remove_file(entry.path()).is_ok() {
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
        let req = HttpRequest::new(url, response_max, Duration::from_millis(FETCH_TIMEOUT_MS))
            .with_header("Accept-Encoding", "gzip, identity");
        let buf = http.fetch_bytes_limited(&req).map_err(|e| match &e {
            HttpError::Status(s) => (CloudEndpointFailReason::Http, Some(format!("HTTP {s}"))),
            HttpError::TooLarge { .. } => {
                (CloudEndpointFailReason::InvalidPayload, Some(e.to_string()))
            }
            _ => (CloudEndpointFailReason::Network, Some(e.to_string())),
        })?;
        parse_maybe_gz_json(&buf, GUNZIP_MAX_BYTES)
            .map_err(|e| (CloudEndpointFailReason::InvalidPayload, Some(e)))
    }

    /// 兼容入口：结构化失败折叠为 `None`。
    pub fn fetch_json_gz(&self, http: &dyn HttpClient, url: &str) -> Option<Value> {
        self.fetch_json_detailed(http, url, CloudEndpointKind::Unknown)
            .ok()
    }

    /// 新鲜数据时间只累进（D-04）。
    fn note_fresh(&mut self, fetched_at: f64) {
        self.updated_at = Some(self.updated_at.map_or(fetched_at, |u| u.max(fetched_at)));
    }

    fn note_stale(&mut self, fetched_at: f64) {
        self.stale_updated_at = Some(
            self.stale_updated_at
                .map_or(fetched_at, |u| u.max(fetched_at)),
        );
    }

    /// 读新鲜缓存；过期或不存在返回 `None`。命中时累进 `updated_at`。
    pub fn read_cache(&mut self, name: &str) -> Option<Value> {
        let env = self.read_envelope(name)?;
        if !is_cache_fresh(env.fetched_at, self.now(), CLOUD_CACHE_TTL_MS as f64) {
            return None;
        }
        self.note_fresh(env.fetched_at);
        Some(env.data)
    }

    /// 读任意缓存（含过期），供网络失败回落；记入 `stale_updated_at` 而不倒退 `updated_at`。
    pub fn read_cache_stale(&mut self, name: &str) -> Option<Value> {
        let env = self.read_envelope(name)?;
        if is_cache_fresh(env.fetched_at, self.now(), CLOUD_CACHE_TTL_MS as f64) {
            self.note_fresh(env.fetched_at);
        } else {
            self.note_stale(env.fetched_at);
        }
        Some(env.data)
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

    /// 写缓存（带 `fetchedAt`，原子写）。成功 `true`；失败记 `persistFailed`。
    pub fn write_cache(&mut self, name: &str, data: &Value, fetched_at: f64) -> bool {
        let envelope = wrap_cache(data, fetched_at);
        match crate::cards::write_json_atomic(&self.cache_file(name), &envelope) {
            Ok(()) => {
                if let Some(prev) = self.endpoint_status_by_name.get_mut(name) {
                    prev.persist_failed = None;
                }
                true
            }
            Err(err) => {
                if !self.persist_failed_warned.contains(name) {
                    self.persist_failed_warned.insert(name.to_string());
                    tracing::warn!("[cloud] cache persist failed {name}: {err}");
                }
                let entry = self
                    .endpoint_status_by_name
                    .entry(name.to_string())
                    .or_insert_with(|| CloudEndpointStatus {
                        kind: Some(Self::infer_endpoint_kind(name)),
                        ..CloudEndpointStatus::default()
                    });
                entry.persist_failed = Some(true);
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
                self.note_endpoint_healthy(name, kind, cached.fetched_at);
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
                let fetched_at = self.now();
                self.write_cache(name, json, fetched_at);
                self.note_fresh(fetched_at);
                self.note_endpoint_healthy(name, kind, fetched_at);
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
                self.note_endpoint_healthy(name, kind, stale.fetched_at);
            } else {
                // stale 回落：不倒退 updatedAt（D-04）
                self.note_stale(stale.fetched_at);
                self.note_endpoint_degraded(
                    name,
                    kind,
                    failure.0,
                    failure.1,
                    Some(stale.fetched_at),
                );
            }
            return Some(LoadedEndpoint {
                source_updated_at: parse::payload_source_updated_at(&stale.data),
                data: stale.data,
                fresh: false,
                fetched_at: stale.fetched_at,
            });
        }
        self.note_endpoint_degraded(name, kind, failure.0, failure.1, None);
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
        self.load_meta_patch(http, slices::parse_arena_meta_patch)
    }

    /// `patches.json` 里的 `currentConstructedMetaPatch`（含 `version`），供原型库过期判定（D12）。
    pub fn load_constructed_meta_patch(&mut self, http: &dyn HttpClient) -> Option<MetaPatchInfo> {
        self.load_meta_patch(http, slices::parse_constructed_meta_patch)
    }

    /// 两个补丁字段读同一份 `patches.json`，缓存键沿用历史名 `arena-meta-patch`。
    fn load_meta_patch(
        &mut self,
        http: &dyn HttpClient,
        parse_fn: fn(&Value) -> Option<MetaPatchInfo>,
    ) -> Option<MetaPatchInfo> {
        if !self.enabled {
            return None;
        }
        if let Some(hit) = self
            .read_cache("arena-meta-patch")
            .as_ref()
            .and_then(parse_fn)
        {
            return Some(hit);
        }
        let url = self.patches_url.clone();
        if let Some(json) = self.fetch_json_gz(http, &url) {
            if let Some(parsed) = parse_fn(&json) {
                let now = self.now();
                self.write_cache("arena-meta-patch", &json, now);
                return Some(parsed);
            }
        }
        self.read_cache_stale("arena-meta-patch")
            .as_ref()
            .and_then(parse_fn)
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

    /// 战棋饰品：选取后平均名次 / 选取率（WP-4C，F1-07；云统计开关关闭时不出网）。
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
        let match_json = match_json?;
        let map = parse::parse_arena_card_stats(&match_json, draft_json.as_ref());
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

    /// Firestone 竞技场发现合法池。
    pub fn arena_discover_pool(&mut self, http: &dyn HttpClient) -> Option<Vec<String>> {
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
        (!ids.is_empty()).then_some(ids)
    }

    /// 构筑原型胜率（与 [`Self::get_constructed_card_stats`] 同切片、同缓存键）。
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

    /// 原型库刷新（WP-4A / PR-01）的输入：当前切片的原型概览 + 场次最多的 `top_n` 个原型明细。
    ///
    /// 与云统计同一套端点、缓存与校验。**`enabled = false` 时直接返回 `None`、不发任何请求**
    /// （D-11：挂在云统计开关下，关掉即不出网）。概览拿不到或为空也是 `None`；个别明细失败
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

    /// 构筑卡牌 meta：拉取原型概览 + 场次最多的若干原型明细，加权合并 `cardsData`。
    ///
    /// 概览与明细均取当前 format/rank/time 同一切片；概览复用同一缓存键避免重复拉取。
    /// 结构不可用时 `stats` 为 `None`。
    pub fn get_constructed_card_stats(
        &mut self,
        http: &dyn HttpClient,
        preferred_card_ids: &[String],
        slice: Option<&ConstructedMulliganSlice>,
        hero_class: Option<&str>,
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
        let aggregate_envelope = self.read_envelope(&agg_key);
        let (stale_aggregate, aggregate_source_updated_at) = aggregate_envelope
            .as_ref()
            .map_or((None, None), |env| decode_constructed_aggregate(&env.data));

        // 统一回落：有旧聚合就沿用其时间戳并按聚合口径上报
        let fallback = |svc: &mut Self| -> ConstructedStatsOutcome {
            let Some(stats) = stale_aggregate.clone() else {
                return ConstructedStatsOutcome::default();
            };
            let Some(env) = aggregate_envelope.as_ref() else {
                return ConstructedStatsOutcome {
                    stats: Some(stats),
                    selection: Some(ConstructedSelection::Aggregate),
                    ..ConstructedStatsOutcome::default()
                };
            };
            let fresh = is_cache_fresh(env.fetched_at, svc.now(), CLOUD_CACHE_TTL_MS as f64);
            if fresh {
                svc.note_fresh(env.fetched_at);
            } else {
                svc.note_stale(env.fetched_at);
            }
            ConstructedStatsOutcome {
                stats: Some(stats),
                selection: Some(ConstructedSelection::Aggregate),
                constructed_updated_at: Some(env.fetched_at),
                constructed_source_updated_at: aggregate_source_updated_at,
            }
        };

        if let (Some(env), Some(stats)) = (aggregate_envelope.as_ref(), stale_aggregate.as_ref()) {
            if is_cache_fresh(env.fetched_at, self.now(), CLOUD_CACHE_TTL_MS as f64)
                && preferred.is_empty()
            {
                self.note_fresh(env.fetched_at);
                return ConstructedStatsOutcome {
                    stats: Some(stats.clone()),
                    selection: Some(ConstructedSelection::Aggregate),
                    constructed_updated_at: Some(env.fetched_at),
                    constructed_source_updated_at: aggregate_source_updated_at,
                };
            }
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
        let (top, plan_all) = parse::select_constructed_archetypes_default(list, hero_class);
        if top.is_empty() {
            return fallback(self);
        }
        let hot_ids: IndexSet<i64> = top.iter().map(|a| a.id).collect();
        let details = self.load_constructed_archetype_details(http, &plan_all);
        let hot_details: Vec<&ConstructedArchetypeDetail> =
            details.iter().filter(|d| hot_ids.contains(&d.id)).collect();
        let coverage = hot_details.len() as f64 / top.len() as f64;
        // 早退判断先做：覆盖率不足时下面两个时间戳的归并是白算的（D-34）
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
            if let Some((selected, matched_cards)) =
                pick_preferred_constructed_archetype(&details, &preferred)
            {
                let picked = parse::pick_constructed_slice_rows(&selected.raw, slice);
                let mut selected_map =
                    parse::parse_constructed_card_stats(std::slice::from_ref(&picked.rows));
                let mut applied = picked.applied;
                let sliced = !applied.is_empty();
                if !valid_card_map(&selected_map) && sliced {
                    selected_map =
                        parse::parse_constructed_card_stats(std::slice::from_ref(&selected.rows));
                    applied = ConstructedMulliganSlice::default();
                } else if valid_card_map(&selected_map) && sliced {
                    let unsliced =
                        parse::parse_constructed_card_stats(std::slice::from_ref(&selected.rows));
                    if valid_card_map(&unsliced) {
                        selected_map =
                            parse::merge_constructed_slice_fallback(&selected_map, &unsliced);
                    }
                }
                if selected.fresh && valid_card_map(&selected_map) {
                    let local_source = parse::earliest_source_updated_at(&[
                        selected.source_updated_at,
                        overview.source_updated_at,
                    ]);
                    return ConstructedStatsOutcome {
                        stats: Some(selected_map),
                        selection: Some(ConstructedSelection::Archetype {
                            archetype_id: selected.id,
                            archetype_name: selected.name.clone(),
                            matched_cards,
                            coin_play: applied.coin_play,
                            opponent_class: applied.opponent_class,
                        }),
                        constructed_updated_at: Some(selected.fetched_at),
                        constructed_source_updated_at: local_source,
                    };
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
            if stale_aggregate.is_some() {
                return fallback(self);
            }
            return ConstructedStatsOutcome {
                stats: Some(map),
                selection: Some(ConstructedSelection::Aggregate),
                constructed_updated_at: Some(fetched_at),
                constructed_source_updated_at: source_updated_at,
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
        }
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
            // 逐行过滤成 object 再解析（D-34）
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

/// [`CloudStatsService::archetype_refresh_inputs`] 的产出（WP-4A / PR-01）。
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

fn valid_card_map(map: &IndexMap<String, ConstructedCardCloudStat>) -> bool {
    serde_json::to_value(map)
        .as_ref()
        .is_ok_and(parse::is_valid_constructed_card_map)
}

fn aggregate_payload(
    stats: &IndexMap<String, ConstructedCardCloudStat>,
    source_updated_at: Option<f64>,
) -> Value {
    let mut obj = serde_json::Map::new();
    obj.insert(
        "stats".into(),
        serde_json::to_value(stats).unwrap_or(Value::Null),
    );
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
        .map(|detail| {
            let mut seen: IndexSet<&str> = IndexSet::new();
            let mut matched = 0i64;
            for row in &detail.rows {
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
            (detail, matched)
        })
        .collect();
    ranked.sort_by_key(|r| std::cmp::Reverse(r.1));
    let selected = ranked.first()?;
    let runner_up = ranked.get(1).map_or(0, |r| r.1);
    let min_match = 5i64.max((preferred.len() as f64 * 0.5).ceil() as i64);
    (selected.1 >= min_match && selected.1 >= runner_up + 2).then_some(*selected)
}

/// 只读信封头部取 `fetchedAt`（TS 的 `ENVELOPE_HEAD_RE`）。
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
mod tests {
    use super::*;
    use crate::net::http_client::StubHttpClient;
    use serde_json::json;
    use std::sync::Arc;

    const NOW: f64 = 1_789_819_200_000.0;

    fn tmp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "hm-cloud-{tag}-{}-{}",
            std::process::id(),
            NOW as i64 + rand_suffix()
        ));
        std::fs::create_dir_all(&dir).expect("mkdir");
        dir
    }

    fn rand_suffix() -> i64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.subsec_nanos() as i64)
    }

    fn service(dir: &std::path::Path, clock: Arc<FixedClock>) -> CloudStatsService {
        CloudStatsService::new(
            dir,
            CloudStatsOptions {
                enabled: true,
                clock,
                ..CloudStatsOptions::default()
            },
        )
    }

    fn bg_payload() -> Value {
        json!({ "lastUpdated": 1_700_000_000, "heroStats": [
            { "heroCardId": "BG_HERO_A", "averagePosition": 3.42, "dataPoints": 1000 }
        ] })
    }

    fn padded_json(payload: &Value, size: usize) -> Vec<u8> {
        let mut bytes = serde_json::to_vec(payload).expect("JSON");
        bytes.resize(size, b' ');
        bytes
    }

    fn gzip_json(bytes: &[u8]) -> Vec<u8> {
        use std::io::Write as _;
        let mut enc = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        enc.write_all(bytes).expect("gzip write");
        enc.finish().expect("gzip finish")
    }

    fn overview_payload() -> Value {
        json!({ "archetypeStats": [
            { "id": 7, "name": "priest", "winrate": 0.55, "totalGames": 1200 }
        ] })
    }

    /// 2026-10-15 狂野概览实测 21,851,729 B：reqwest 自动解 gzip 后超过旧 16 MiB 闸门。
    #[test]
    fn large_constructed_overview_loads_plain_and_gzip() {
        let plain = padded_json(&overview_payload(), 22 * 1024 * 1024);
        for compressed in [false, true] {
            let dir = tempfile::tempdir().expect("tempdir");
            let mut svc = service(dir.path(), Arc::new(FixedClock::new(NOW)));
            svc.configure_slice(&CloudSlice {
                constructed_format: Some("wild".into()),
                ..CloudSlice::default()
            });
            let url = svc.constructed_overview_url();
            let stub = StubHttpClient::new();
            stub.route_bytes(
                &url,
                if compressed {
                    gzip_json(&plain)
                } else {
                    plain.clone()
                },
            );
            let rows = svc
                .constructed_archetypes(&stub)
                .expect("large valid overview");
            assert_eq!(rows["priest"].n, 1200.0);
            assert!(!svc.cloud_degraded());
            assert!(dir
                .path()
                .join("constructed-archetypes-wild-legend-diamond-last-patch.json")
                .is_file());
            let req = stub.last_request(&url).expect("request");
            assert_eq!(
                req.headers,
                vec![("Accept-Encoding".into(), "gzip, identity".into())]
            );
            assert!(svc.constructed_archetypes(&stub).is_some());
            assert_eq!(
                stub.call_count(&url),
                1,
                "valid cached overview avoids another request"
            );
        }
    }

    #[test]
    fn oversized_constructed_overview_keeps_good_cache() {
        let dir = tempfile::tempdir().expect("tempdir");
        let clock = Arc::new(FixedClock::new(NOW));
        let mut svc = service(dir.path(), clock.clone());
        let url = svc.constructed_overview_url();
        let stub = StubHttpClient::new();
        stub.route_json(&url, &overview_payload());
        svc.constructed_archetypes(&stub).expect("initial overview");
        let cache = dir
            .path()
            .join("constructed-archetypes-legend-diamond-last-patch.json");
        let before = std::fs::read(&cache).expect("cache");
        clock.advance(CLOUD_CACHE_TTL_MS as f64 + 1.0);
        let oversized = padded_json(&overview_payload(), 64 * 1024 * 1024 + 1);
        for compressed in [false, true] {
            stub.route_bytes(
                &url,
                if compressed {
                    gzip_json(&oversized)
                } else {
                    oversized.clone()
                },
            );
            let rows = svc.constructed_archetypes(&stub).expect("stale fallback");
            assert_eq!(rows["priest"].n, 1200.0);
            assert!(svc.cloud_degraded());
            assert_eq!(svc.updated_at, Some(NOW));
            assert_eq!(svc.stale_updated_at, Some(NOW));
            assert_eq!(std::fs::read(&cache).expect("cache unchanged"), before);
            let statuses = svc.endpoint_statuses();
            let error = statuses["constructed-archetypes-legend-diamond-last-patch"]
                .last_error
                .as_ref()
                .expect("size error");
            assert_eq!(error.reason, CloudEndpointFailReason::InvalidPayload);
            assert!(error
                .detail
                .as_deref()
                .expect("size detail")
                .contains("67108864"));
        }
    }

    #[test]
    fn other_cloud_endpoints_keep_16_mib_limit() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut svc = service(dir.path(), Arc::new(FixedClock::new(NOW)));
        let url = svc.endpoint_url(
            EndpointField::BgHeroOverviewPath,
            &[("mmr", "mmr-100"), ("time", "last-patch")],
        );
        let stub = StubHttpClient::new();
        stub.route_bytes(&url, padded_json(&bg_payload(), 16 * 1024 * 1024 + 1));
        assert!(svc.bg_hero_stats(&stub).is_none());
        assert!(!dir
            .path()
            .join("bg-hero-stats-mmr-100-last-patch.json")
            .exists());
        let statuses = svc.endpoint_statuses();
        let error = statuses["bg-hero-stats-mmr-100-last-patch"]
            .last_error
            .as_ref()
            .expect("size error");
        assert_eq!(error.reason, CloudEndpointFailReason::InvalidPayload);
        assert!(error
            .detail
            .as_deref()
            .expect("size detail")
            .contains("16777216"));
    }

    #[test]
    fn envelope_head_parses_leading_fetched_at() {
        assert_eq!(
            parse_envelope_head(r#"{"fetchedAt":123,"data":{}}"#),
            Some(123.0)
        );
        assert_eq!(parse_envelope_head(r#" { "fetchedAt" : 1.5 , "#), Some(1.5));
        assert!(parse_envelope_head(r#"{"data":{},"fetchedAt":1}"#).is_none());
    }

    /// 工作副本回来提交：时间戳只累进，晚到分表不得回滚整轮刷新的切片与开关。
    #[test]
    fn absorb_round_keeps_timestamps_monotonic() {
        let dir = tmp_dir("absorb");
        let clock = Arc::new(FixedClock::new(1_000.0));
        let mut live = service(&dir, clock);
        live.updated_at = Some(500.0);
        let mut partial = live.clone();
        let mut round = live.clone();
        round.updated_at = Some(400.0);
        round.stale_updated_at = Some(300.0);
        round.enabled = false;
        round.configure_slice(&CloudSlice {
            constructed_format: Some("wild".into()),
            arena_time_slice: Some("past-3".into()),
            ..slices::default_cloud_slice()
        });
        live.absorb_round(round, true);
        assert_eq!(live.updated_at, Some(500.0), "旧副本不得让 updated_at 倒退");
        assert_eq!(live.stale_updated_at, Some(300.0));
        assert!(!live.enabled);
        assert_eq!(live.constructed_format(), "wild");
        assert_eq!(live.arena_time(), "past-3");
        partial.updated_at = Some(900.0);
        partial.stale_updated_at = Some(200.0);
        live.absorb_round(partial, false);
        assert_eq!(live.updated_at, Some(900.0));
        assert_eq!(live.stale_updated_at, Some(300.0));
        assert!(!live.enabled, "晚到分表不得重新打开云统计");
        assert_eq!(
            live.constructed_format(),
            "wild",
            "晚到分表不得回滚构筑环境"
        );
        assert_eq!(live.arena_time(), "past-3", "晚到分表不得回滚竞技场时间窗");
    }

    #[test]
    fn disabled_service_returns_none_everywhere() {
        let dir = tmp_dir("disabled");
        let mut svc = CloudStatsService::new(&dir, CloudStatsOptions::default());
        let stub = StubHttpClient::new();
        assert!(svc.bg_hero_stats(&stub).is_none());
        assert!(svc.arena_discover_pool(&stub).is_none());
        assert!(svc.arena_class_stats(&stub, "arena").is_none());
        assert!(svc.constructed_archetypes(&stub).is_none());
        assert!(svc.load_arena_meta_patch(&stub).is_none());
        assert!(svc
            .get_constructed_card_stats(&stub, &[], None, None)
            .stats
            .is_none());
        assert_eq!(stub.call_count(""), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn fetch_writes_envelope_in_ts_shape() {
        let dir = tmp_dir("envelope");
        let clock = Arc::new(FixedClock::new(NOW));
        let mut svc = service(&dir, clock);
        let stub = StubHttpClient::new();
        let url = svc.endpoint_url(
            EndpointField::BgHeroOverviewPath,
            &[("mmr", "mmr-100"), ("time", "last-patch")],
        );
        stub.route_json(&url, &bg_payload());
        let stats = svc.bg_hero_stats(&stub).expect("stats");
        assert_eq!(stats.len(), 1);
        let text = std::fs::read_to_string(dir.join("bg-hero-stats-mmr-100-last-patch.json"))
            .expect("cache file");
        assert!(text.starts_with(r#"{"fetchedAt":"#), "{text}");
        let env: Value = serde_json::from_str(&text).expect("json");
        assert_eq!(
            env["data"]["heroStats"][0]["heroCardId"],
            json!("BG_HERO_A")
        );
        assert_eq!(svc.updated_at, Some(NOW));
        assert!(!svc.cloud_degraded());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn fresh_cache_short_circuits_network() {
        let dir = tmp_dir("fresh");
        let clock = Arc::new(FixedClock::new(NOW));
        let mut svc = service(&dir, clock.clone());
        let stub = StubHttpClient::new();
        let url = svc.endpoint_url(
            EndpointField::BgHeroOverviewPath,
            &[("mmr", "mmr-100"), ("time", "last-patch")],
        );
        stub.route_json(&url, &bg_payload());
        svc.bg_hero_stats(&stub).expect("first");
        clock.advance(60_000.0);
        svc.bg_hero_stats(&stub).expect("second");
        assert_eq!(stub.call_count(&url), 1, "TTL 内必须命中缓存");
    }

    #[test]
    fn expired_cache_falls_back_when_network_fails() {
        let dir = tmp_dir("stale");
        let clock = Arc::new(FixedClock::new(NOW));
        let mut svc = service(&dir, clock.clone());
        let stub = StubHttpClient::new();
        let url = svc.endpoint_url(
            EndpointField::BgHeroOverviewPath,
            &[("mmr", "mmr-100"), ("time", "last-patch")],
        );
        stub.route_json(&url, &bg_payload());
        svc.bg_hero_stats(&stub).expect("first");
        // TTL 过期 + 端点 503
        clock.advance(CLOUD_CACHE_TTL_MS as f64 + 1.0);
        stub.route_status(&url, 503);
        let stats = svc.bg_hero_stats(&stub).expect("stale fallback");
        assert_eq!(stats.len(), 1);
        assert_eq!(svc.updated_at, Some(NOW), "stale 回落不得倒退 updatedAt");
        assert_eq!(svc.stale_updated_at, Some(NOW));
        assert!(svc.cloud_degraded());
        let status = svc
            .endpoint_statuses()
            .get("bg-hero-stats-mmr-100-last-patch")
            .cloned()
            .expect("status");
        assert_eq!(status.kind, Some(CloudEndpointKind::BgHero));
        assert_eq!(
            status.last_error.as_ref().map(|e| e.reason),
            Some(CloudEndpointFailReason::Http)
        );
        assert_eq!(
            status.last_error.and_then(|e| e.detail).as_deref(),
            Some("HTTP 503")
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn invalid_payload_is_not_written_to_disk() {
        let dir = tmp_dir("invalid");
        let clock = Arc::new(FixedClock::new(NOW));
        let mut svc = service(&dir, clock);
        let stub = StubHttpClient::new();
        let url = svc.endpoint_url(
            EndpointField::BgHeroOverviewPath,
            &[("mmr", "mmr-100"), ("time", "last-patch")],
        );
        stub.route_json(&url, &json!({ "heroStats": [] }));
        assert!(svc.bg_hero_stats(&stub).is_none());
        assert!(
            !dir.join("bg-hero-stats-mmr-100-last-patch.json").exists(),
            "校验不过不得写盘"
        );
        let status = svc
            .endpoint_statuses()
            .get("bg-hero-stats-mmr-100-last-patch")
            .cloned()
            .expect("status");
        assert_eq!(
            status.last_error.map(|e| e.reason),
            Some(CloudEndpointFailReason::InvalidPayload)
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// IR-G3-03：draft 的 `statsByWins` 漂移（没有解析器读的 "0" 档）时——旧校验放行：好缓存被覆盖、
    /// 端点记健康、选取率整列消失。现在拒收：旧缓存原样保留并回落、端点记降级（状态页报数据源异常）。
    #[test]
    fn drifted_arena_draft_payload_keeps_the_good_cache() {
        let dir = tmp_dir("arena-draft-drift");
        let clock = Arc::new(FixedClock::new(NOW));
        let mut svc = service(&dir, clock.clone());
        let stub = StubHttpClient::new();
        let time = svc.arena_time();
        let vars = [
            ("mode", "arena"),
            ("time", time.as_str()),
            ("context", "global"),
        ];
        let match_url = append_query_if_bare(
            &svc.endpoint_url(EndpointField::ArenaCardsPath, &vars),
            "v=6",
        );
        let draft_url = append_query_if_bare(
            &svc.endpoint_url(EndpointField::ArenaDraftPath, &vars),
            "v=6",
        );
        stub.route_json(
            &match_url,
            &json!({ "stats": [
                { "cardId": "X", "stats": { "drawn": 10, "drawnThenWin": 5 } }
            ] }),
        );
        stub.route_json(
            &draft_url,
            &json!({ "stats": [
                { "cardId": "X", "statsByWins": { "0": { "offered": 10, "picked": 2 } } }
            ] }),
        );
        let first = svc
            .arena_card_stats(&stub, "arena", "global")
            .expect("first");
        assert_eq!(first["X"].offered_n, Some(10.0));
        let draft_name = format!("arena-draft-arena-{time}-global");
        let cache_file = dir.join(format!("{draft_name}.json"));
        let good = std::fs::read_to_string(&cache_file).expect("首轮写好缓存");

        clock.advance(CLOUD_CACHE_TTL_MS as f64 + 1.0);
        stub.route_json(
            &draft_url,
            &json!({ "stats": [
                { "cardId": "X", "statsByWins": { "1": { "offered": 10, "picked": 2 } } }
            ] }),
        );
        let second = svc
            .arena_card_stats(&stub, "arena", "global")
            .expect("second");
        assert_eq!(
            second["X"].offered_n,
            Some(10.0),
            "回落旧缓存，选取率不消失"
        );
        assert_eq!(
            std::fs::read_to_string(&cache_file).expect("缓存"),
            good,
            "好缓存不被漂移载荷覆盖"
        );
        assert!(svc.cloud_degraded(), "端点记降级");
        let status = svc
            .endpoint_statuses()
            .get(&draft_name)
            .cloned()
            .expect("status");
        assert_eq!(
            status.last_error.map(|e| e.reason),
            Some(CloudEndpointFailReason::InvalidPayload)
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn future_fetched_at_within_week_counts_as_expired() {
        // CR-33：时钟回拨后未来 ≤7 天的 fetchedAt 不能被夹成 now 当新鲜数据
        let dir = tmp_dir("skew-near");
        let clock = Arc::new(FixedClock::new(NOW));
        let mut svc = service(&dir, clock);
        let future = NOW + 3.0 * 24.0 * 60.0 * 60.0 * 1000.0;
        std::fs::write(
            dir.join("arena-discover-latest.json"),
            json!({ "fetchedAt": future, "data": { "cards": [{ "cardId": "A" }] } }).to_string(),
        )
        .expect("write");
        assert!(
            svc.read_cache("arena-discover-latest").is_none(),
            "未来时间戳必须判过期、触发重拉"
        );
        assert!(
            svc.read_cache_stale("arena-discover-latest").is_some(),
            "网络失败时仍可作陈旧数据回落"
        );
        assert_eq!(svc.updated_at, None, "不得显示「刚更新」");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn clock_skew_beyond_a_week_invalidates_cache() {
        let dir = tmp_dir("skew");
        let clock = Arc::new(FixedClock::new(NOW));
        let mut svc = service(&dir, clock.clone());
        std::fs::write(
            dir.join("arena-discover-latest.json"),
            json!({ "fetchedAt": NOW + CLOCK_SKEW_MAX_MS + 1.0, "data": { "cards": [{ "cardId": "A" }] } })
                .to_string(),
        )
        .expect("write");
        let stub = StubHttpClient::new();
        assert!(
            svc.arena_discover_pool(&stub).is_none(),
            "远未来时间戳视为损坏"
        );
        // 未来但 ≤7 天：保留原值、判过期（CR-33）；离线时仍作陈旧数据回落
        std::fs::write(
            dir.join("arena-discover-latest.json"),
            json!({ "fetchedAt": NOW + 1000.0, "data": { "cards": [{ "cardId": "A" }] } })
                .to_string(),
        )
        .expect("write");
        assert_eq!(
            svc.arena_discover_pool(&stub).as_deref(),
            Some(["A".to_string()].as_slice())
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn oldest_cache_age_reads_head_only() {
        let dir = tmp_dir("age");
        let clock = Arc::new(FixedClock::new(NOW));
        let svc = service(&dir, clock);
        assert!(svc.oldest_cache_age_ms().is_none());
        std::fs::write(
            dir.join("arena-discover-latest.json"),
            format!(r#"{{"fetchedAt":{},"data":{{}}}}"#, NOW - 3600.0),
        )
        .expect("write");
        std::fs::write(
            dir.join("arena-meta-patch.json"),
            format!(r#"{{"fetchedAt":{},"data":{{}}}}"#, NOW - 100.0),
        )
        .expect("write");
        assert_eq!(svc.oldest_cache_age_ms(), Some(3600.0), "取最老的那份");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn prune_removes_only_old_json_files() {
        let dir = tmp_dir("prune");
        let clock = Arc::new(FixedClock::new(NOW));
        let svc = service(&dir, clock);
        std::fs::write(dir.join("old.json"), "{}").expect("write");
        std::fs::write(dir.join("keep.txt"), "{}").expect("write");
        // mtime 用真实墙钟；给一个「未来」的 now 让所有文件都过期
        let far_future = SystemClock.now_ms() + CLOUD_CACHE_PRUNE_AGE_MS + 10_000.0;
        let removed = svc.prune_cache(CLOUD_CACHE_PRUNE_AGE_MS, far_future);
        assert_eq!(removed, vec!["old.json".to_string()]);
        assert!(dir.join("keep.txt").exists());
        // 年龄未到不删
        std::fs::write(dir.join("new.json"), "{}").expect("write");
        assert!(svc
            .prune_cache(CLOUD_CACHE_PRUNE_AGE_MS, SystemClock.now_ms())
            .is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn trinket_payload() -> Value {
        json!({ "trinketStats": [
            { "trinketCardId": "BG30_MagicItem_426", "dataPoints": 900, "pickRate": 0.4,
              "averagePlacement": 3.7,
              "averagePlacementAtMmr": [{ "mmr": 50, "dataPoints": 400, "placement": 3.9 }],
              "pickRateAtMmr": [{ "mmr": 50, "dataPoints": 400, "pickRate": 0.3 }] }
        ] })
    }

    /// WP-4C：饰品统计走时间窗 URL + 12 h 缓存；关掉云统计不出网（D-11）。
    #[test]
    fn trinket_stats_fetch_cache_and_disable() {
        let dir = tmp_dir("trinket");
        let clock = Arc::new(FixedClock::new(NOW));
        let mut svc = service(&dir, clock.clone());
        let stub = StubHttpClient::new();
        let url = svc.endpoint_url(EndpointField::BgTrinketStatsPath, &[("time", "last-patch")]);
        assert_eq!(
            url,
            "https://static.zerotoheroes.com/api/bgs/trinket-stats/last-patch/overview-from-hourly.gz.json"
        );
        stub.route_json(&url, &trinket_payload());
        let stats = svc.bg_trinket_stats(&stub).expect("stats");
        assert_eq!(stats["BG30_MagicItem_426"].avg_place, 3.7);
        assert_eq!(stats["BG30_MagicItem_426"].pick_rate, Some(0.4));
        assert!(
            dir.join("bg-trinket-stats-last-patch.json").exists(),
            "落缓存"
        );
        let status = svc
            .endpoint_statuses()
            .get("bg-trinket-stats-last-patch")
            .cloned()
            .expect("status");
        assert_eq!(status.kind, Some(CloudEndpointKind::BgTrinket));
        clock.advance(60_000.0);
        svc.bg_trinket_stats(&stub).expect("second");
        assert_eq!(stub.call_count(&url), 1, "TTL 内命中缓存");
        assert!(svc
            .current_slice_cache_keys()
            .contains(&"bg-trinket-stats-last-patch".to_string()));

        let mut off = service(&tmp_dir("trinket-off"), clock);
        off.enabled = false;
        let before = stub.call_count(&url);
        assert!(off.bg_trinket_stats(&stub).is_none());
        assert_eq!(stub.call_count(&url), before, "云统计关闭时不请求");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn endpoint_kind_inference_matches_ts_fixes() {
        use CloudEndpointKind as K;
        assert_eq!(
            CloudStatsService::infer_endpoint_kind("bg-hero-stats-x"),
            K::BgHero
        );
        assert_eq!(
            CloudStatsService::infer_endpoint_kind("bg-trinket-stats-last-patch"),
            K::BgTrinket
        );
        assert_eq!(
            CloudStatsService::infer_endpoint_kind("arena-meta-patch"),
            K::ArenaMetaPatch
        );
        assert_eq!(
            CloudStatsService::infer_endpoint_kind("arena-draft-arena-x"),
            K::ArenaDraft
        );
        assert_eq!(
            CloudStatsService::infer_endpoint_kind("arena-cards-arena-x"),
            K::ArenaCards
        );
        assert_eq!(
            CloudStatsService::infer_endpoint_kind("constructed-archetypes-all-last-patch"),
            K::ConstructedOverview
        );
        assert_eq!(
            CloudStatsService::infer_endpoint_kind("constructed-cards-agg-all-last-patch"),
            K::ConstructedOverview
        );
        assert_eq!(
            CloudStatsService::infer_endpoint_kind("constructed-archetype-all-last-patch-1"),
            K::ConstructedDetail
        );
        assert_eq!(
            CloudStatsService::infer_endpoint_kind("whatever"),
            K::Unknown
        );
    }

    #[test]
    fn slice_change_clears_endpoint_status_and_keys() {
        let dir = tmp_dir("slice");
        let clock = Arc::new(FixedClock::new(NOW));
        let mut svc = service(&dir, clock);
        let stub = StubHttpClient::new();
        svc.bg_hero_stats(&stub);
        assert!(!svc.endpoint_statuses().is_empty());
        let mut next = slices::default_cloud_slice();
        next.arena_time_slice = Some("past-3".into());
        next.constructed_format = Some("wild".into());
        let applied = svc.configure_slice(&next);
        assert_eq!(applied.arena_time_slice.as_deref(), Some("past-3"));
        assert!(svc.endpoint_statuses().is_empty(), "切片变了旧状态必须清空");
        let keys = svc.current_slice_cache_keys();
        assert!(
            keys.contains(&"arena-cards-arena-past-3-global".to_string()),
            "{keys:?}"
        );
        assert!(
            keys.contains(&"constructed-archetypes-wild-legend-diamond-last-patch".to_string()),
            "{keys:?}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn non_global_context_needs_placeholder() {
        let dir = tmp_dir("ctx");
        let clock = Arc::new(FixedClock::new(NOW));
        let mut opts = CloudStatsOptions {
            enabled: true,
            clock,
            ..CloudStatsOptions::default()
        };
        opts.endpoints.arena_cards_path = "arena/{mode}/{time}/global.gz.json".into();
        let mut svc = CloudStatsService::new(&dir, opts);
        let stub = StubHttpClient::new();
        assert!(
            svc.arena_card_stats(&stub, "arena", "mage").is_none(),
            "路径无 {{context}} 时不得把全职业表冒充职业表"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn meta_patch_uses_shared_cache_key() {
        let dir = tmp_dir("patch");
        let clock = Arc::new(FixedClock::new(NOW));
        let mut svc = service(&dir, clock);
        let stub = StubHttpClient::new();
        stub.route_json(
            PATCHES_CONFIG_URL,
            &json!({
                "currentArenaMetaPatch": 1,
                "currentConstructedMetaPatch": 2,
                "patches": [
                    { "number": 1, "date": "2026-09-01" },
                    { "number": 2, "date": "2026-08-01", "version": "36.6" }
                ]
            }),
        );
        let arena = svc.load_arena_meta_patch(&stub).expect("arena");
        assert_eq!(arena.number, 1);
        let constructed = svc.load_constructed_meta_patch(&stub).expect("constructed");
        assert_eq!(constructed.version.as_deref(), Some("36.6"));
        assert_eq!(
            stub.call_count(PATCHES_CONFIG_URL),
            1,
            "两个字段共用一份缓存"
        );
        assert!(dir.join("arena-meta-patch.json").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn constructed_aggregate_decodes_only_the_stats_envelope() {
        let current = json!({
            "stats": { "A": { "wr": 55.0, "wrN": 100, "wrReliable": true } },
            "sourceUpdatedAt": 1234.0
        });
        let (stats, ts) = decode_constructed_aggregate(&current);
        assert_eq!(stats.expect("stats").len(), 1);
        assert_eq!(ts, Some(1234.0));
        let (none, _) = decode_constructed_aggregate(&json!({ "stats": {} }));
        assert!(none.is_none());
        // 正文直接是卡牌表（没有 stats 外壳）：不认，当作没有旧聚合
        let bare = json!({ "A": { "wr": 55.0, "wrN": 100, "wrReliable": true } });
        assert_eq!(decode_constructed_aggregate(&bare), (None, None));
    }

    /// 聚合缓存的正文直接是卡牌表时按「无旧聚合」处理：缓存再新也不拿它直接返回，照常出网取概览；
    /// 网络也取不到时没有数据可回落，不把这份正文当成合法聚合用。
    #[test]
    fn bare_card_map_aggregate_is_ignored_and_refetched() {
        let dir = tmp_dir("constructed-bare-agg");
        let clock = Arc::new(FixedClock::new(NOW));
        let mut svc = service(&dir, clock);
        let stub = StubHttpClient::new();
        std::fs::write(
            dir.join("constructed-cards-agg-legend-diamond-last-patch.json"),
            json!({
                "fetchedAt": NOW,
                "data": { "A": { "wr": 55.0, "wrN": 100, "wrReliable": true } }
            })
            .to_string(),
        )
        .expect("write");
        let out = svc.get_constructed_card_stats(&stub, &[], None, None);
        assert!(out.stats.is_none(), "这份正文不得被当成聚合返回");
        assert!(out.selection.is_none());
        assert!(
            stub.call_count(&svc.constructed_overview_url()) > 0,
            "没有可用的旧聚合要出网"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn preferred_archetype_needs_clear_lead() {
        let detail = |id: i64, cards: &[&str]| ConstructedArchetypeDetail {
            id,
            name: format!("a{id}"),
            rows: cards
                .iter()
                .map(|c| ConstructedCardDataRow {
                    card_id: Some((*c).to_string()),
                    ..ConstructedCardDataRow::default()
                })
                .collect(),
            raw: Value::Null,
            fresh: true,
            fetched_at: NOW,
            source_updated_at: None,
        };
        let preferred: IndexSet<String> = ["A", "B", "C", "D", "E", "F"]
            .iter()
            .map(|s| (*s).to_string())
            .collect();
        let clear = [
            detail(1, &["A", "B", "C", "D", "E"]),
            detail(2, &["A", "X", "Y"]),
        ];
        let hit = pick_preferred_constructed_archetype(&clear, &preferred).expect("hit");
        assert_eq!(hit.0.id, 1);
        assert_eq!(hit.1, 5);
        // 领先不足 2 → 回落聚合
        let tie = [
            detail(1, &["A", "B", "C", "D", "E"]),
            detail(2, &["A", "B", "C", "D"]),
        ];
        assert!(pick_preferred_constructed_archetype(&tie, &preferred).is_none());
        // 命中不足 max(5, 半数)
        let thin = [detail(1, &["A", "B"])];
        assert!(pick_preferred_constructed_archetype(&thin, &preferred).is_none());
    }

    #[test]
    fn constructed_flow_writes_aggregate_and_picks_archetype() {
        let dir = tmp_dir("constructed");
        let clock = Arc::new(FixedClock::new(NOW));
        let mut svc = service(&dir, clock);
        let stub = StubHttpClient::new();
        let overview_url = svc.constructed_overview_url();
        // 单一原型，概览一个就够（hot=1，覆盖率 1.0）
        stub.route_json(
            &overview_url,
            &json!({ "archetypeStats": [
                { "id": 7, "name": "pure-paladin", "winrate": 0.55, "totalGames": 1200 }
            ] }),
        );
        let detail_url = svc.endpoint_url(
            EndpointField::ConstructedArchetypePath,
            &[
                ("format", "standard"),
                ("rank", "legend-diamond"),
                ("time", "last-patch"),
                ("id", "7"),
            ],
        );
        let rows: Vec<Value> = ["A", "B", "C", "D", "E", "F"]
            .iter()
            .map(|c| {
                json!({ "cardId": c, "drawn": 300, "drawnThenWin": 150,
                        "drawnBeforeMulligan": 120, "keptInMulligan": 60,
                        "inHandAfterMulligan": 90, "inHandAfterMulliganThenWin": 45 })
            })
            .collect();
        stub.route_json(
            &detail_url,
            &json!({ "lastUpdated": 1_700_000_000, "cardsData": rows }),
        );
        let deck: Vec<String> = ["A", "B", "C", "D", "E", "F"]
            .iter()
            .map(|s| (*s).to_string())
            .collect();
        let out = svc.get_constructed_card_stats(&stub, &deck, None, None);
        let stats = out.stats.expect("stats");
        assert_eq!(stats.len(), 6);
        assert_eq!(stats["A"].wr, Some(50.0));
        assert_eq!(stats["A"].mull_keep, Some(50.0));
        match out.selection.expect("selection") {
            ConstructedSelection::Archetype {
                archetype_id,
                matched_cards,
                ..
            } => {
                assert_eq!(archetype_id, 7);
                assert_eq!(matched_cards, 6);
            }
            other => panic!("应命中单一原型：{other:?}"),
        }
        assert_eq!(out.constructed_source_updated_at, Some(1_700_000_000_000.0));

        // 无卡组偏好 → 聚合并落盘
        let agg = svc.get_constructed_card_stats(&stub, &[], None, None);
        assert!(agg.selection.expect("selection").is_aggregate());
        assert!(dir
            .join("constructed-cards-agg-legend-diamond-last-patch.json")
            .exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn constructed_falls_back_to_stale_aggregate_when_overview_dies() {
        let dir = tmp_dir("constructed-fallback");
        let clock = Arc::new(FixedClock::new(NOW));
        let mut svc = service(&dir, clock);
        let stub = StubHttpClient::new();
        std::fs::write(
            dir.join("constructed-cards-agg-legend-diamond-last-patch.json"),
            json!({
                "fetchedAt": NOW - CLOUD_CACHE_TTL_MS as f64 - 1.0,
                "data": { "stats": { "A": { "wr": 55.0, "wrN": 100, "wrReliable": true } },
                          "sourceUpdatedAt": 999.0 }
            })
            .to_string(),
        )
        .expect("write");
        let out = svc.get_constructed_card_stats(&stub, &["A".into()], None, None);
        assert_eq!(out.stats.expect("stats").len(), 1);
        assert!(out.selection.expect("selection").is_aggregate());
        assert_eq!(out.constructed_source_updated_at, Some(999.0));
        assert_eq!(
            svc.stale_updated_at,
            Some(NOW - CLOUD_CACHE_TTL_MS as f64 - 1.0)
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// WP-4A（PR-01 / D-11）：云统计关着，原型库刷新一个请求都不发。
    #[test]
    fn archetype_refresh_inputs_respect_the_cloud_switch() {
        let dir = tmp_dir("refresh-off");
        let mut svc = CloudStatsService::new(&dir, CloudStatsOptions::default());
        let stub = StubHttpClient::new();
        let overview = svc.constructed_overview_url();
        stub.route_json(&overview, &json!({ "archetypeStats": [] }));
        assert!(svc.archetype_refresh_inputs(&stub, 24).is_none());
        assert_eq!(stub.call_count(&overview), 0, "关着就不出网");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// WP-4A（PR-01）：概览取前 N、逐个拉明细；个别明细失败记进 failed，不拖垮整份。
    #[test]
    fn archetype_refresh_inputs_collect_top_and_details() {
        let dir = tmp_dir("refresh-on");
        let clock = Arc::new(FixedClock::new(NOW));
        let mut svc = service(&dir, clock);
        let stub = StubHttpClient::new();
        stub.route_json(
            svc.constructed_overview_url(),
            &json!({ "archetypeStats": [
                { "id": 1, "name": "attack-druid", "totalGames": 1000, "winrate": 0.58 },
                { "id": 2, "name": "face-hunter", "totalGames": 800, "winrate": 0.51 },
                { "id": 3, "name": "tail", "totalGames": 10, "winrate": 0.4 }
            ] }),
        );
        let detail_url = |id: &str| {
            svc.endpoint_url(
                EndpointField::ConstructedArchetypePath,
                &[
                    ("format", &svc.constructed_format()),
                    ("rank", &svc.slice.constructed_rank),
                    ("time", &svc.slice.constructed_time),
                    ("id", id),
                ],
            )
        };
        let (url1, url3) = (detail_url("1"), detail_url("3"));
        stub.route_json(
            url1,
            &json!({ "cardsData": [
                { "cardId": "CATA_131", "inStartingDeck": 1800, "drawn": 900, "drawnThenWin": 500 }
            ] }),
        );
        let got = svc.archetype_refresh_inputs(&stub, 2).expect("有概览");
        assert_eq!(
            got.top.iter().map(|a| a.id).collect::<Vec<_>>(),
            vec![1, 2],
            "只取前 N"
        );
        assert_eq!(got.details.len(), 1);
        assert_eq!(got.details[0].0, 1);
        assert_eq!(got.details[0].1[0].card_id.as_deref(), Some("CATA_131"));
        assert_eq!(got.failed, vec![2], "明细 404 记失败");
        assert_eq!(got.format, "standard");
        assert_eq!(stub.call_count(&url3), 0, "top 之外的不拉");
    }

    /// 计划外修复：设置里选「近 7 天」时，构筑原型概览 / 明细按构筑端点的拼写 `past-7` 请求
    /// （旧拼写 `past-seven` 对构筑端点回 403，整块构筑云统计拿不到，2026-09-23 实测）；
    /// 缓存键仍沿用设置拼写（不动已有缓存文件名）。
    #[test]
    fn constructed_urls_use_endpoint_time_spelling() {
        let dir = tmp_dir("constructed-time");
        let clock = Arc::new(FixedClock::new(NOW));
        let mut svc = service(&dir, clock);
        svc.configure_slice(&CloudSlice {
            constructed_time: "past-seven".to_string(),
            ..CloudSlice::default()
        });
        let url = svc.constructed_overview_url();
        assert!(url.contains("/legend-diamond/past-7/"), "{url}");
        assert!(!url.contains("past-seven"), "{url}");
        let stub = StubHttpClient::new();
        stub.route_json(
            &url,
            &json!({ "archetypeStats": [
                { "id": 7, "name": "pure-paladin", "winrate": 0.55, "totalGames": 1200 }
            ] }),
        );
        assert!(svc.constructed_archetypes(&stub).is_some());
        assert_eq!(stub.call_count(&url), 1);
        assert!(
            dir.join("constructed-archetypes-legend-diamond-past-seven.json")
                .is_file(),
            "缓存键沿用设置拼写"
        );
        // 原型明细同样换拼写
        let pick = parse::ConstructedArchetypePick {
            id: 7,
            name: None,
            total_games: None,
            hero_card_class: None,
        };
        let _ = svc.load_constructed_archetype_details(&stub, &[pick]);
        let detail_url = svc.endpoint_url(
            EndpointField::ConstructedArchetypePath,
            &[
                ("format", "standard"),
                ("rank", "legend-diamond"),
                ("time", "past-7"),
                ("id", "7"),
            ],
        );
        assert!(stub.call_count(&detail_url) >= 1, "明细按 past-7 请求");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
