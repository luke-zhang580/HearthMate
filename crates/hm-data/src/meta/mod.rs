//! 本地 meta 卡牌表现（`archive/electron-ts:src/main/metaStats.ts`）。
//!
//! 用户目录优先、内置 `data/meta-stats.json` 兜底；可合入云端统计。
//!
//! # 磁盘格式
//!
//! `<userData>/meta-stats.json` 与随包 `data/meta-stats.json`：
//! `{ version?, _sample?: boolean, cards: { "<cardId>": MetaCardStats } }`。与 TS 逐字节兼容。
//!
//! # TS → Rust
//!
//! | TS | Rust |
//! | --- | --- |
//! | `MetaCardStats` | [`MetaCardStats`]（数值用 `f64`，见 [`crate::cloud::parse`] 模块头） |
//! | `MetaStatsDb` 类 | [`MetaStatsDb`] |
//! | `sanitizeStats` / `pruneMetricBundle` | [`sanitize_stats`] |
//! | `mergeMetricBundlesWeighted` / `replaceMetricBundles` / `applyMetricBundle` | [`MetaCardStats`] 的三个 `*_bundle` 方法 |
//! | `discoverWrFromStats` | [`discover_wr_from_stats`] |
//! | `loadFromFiles` 的 `signature` 记忆化（M-26） | [`MetaStatsDb::load_from_sources`] 的 `signature` 参数 |

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// 单文件 / 单次合入的条目护栏（D-36）。
pub const MAX_META_CARDS: usize = 10_000;

/// 单卡 meta 表现（胜率 / 调度留牌）。
///
/// 与 `hm_core::types::MetaStatEntry` 是同一份契约；这里用 `f64` 存样本量，
/// 跨 IPC 时用 [`MetaCardStats::to_vm`] 转成契约类型。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MetaCardStats {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wr: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mull_keep: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mull_wr: Option<f64>,
    #[serde(
        skip_serializing_if = "Option::is_none",
        serialize_with = "crate::cards::serialize_opt_f64_compact"
    )]
    pub wr_n: Option<f64>,
    #[serde(
        skip_serializing_if = "Option::is_none",
        serialize_with = "crate::cards::serialize_opt_f64_compact"
    )]
    pub mull_keep_n: Option<f64>,
    #[serde(
        skip_serializing_if = "Option::is_none",
        serialize_with = "crate::cards::serialize_opt_f64_compact"
    )]
    pub mull_wr_n: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wr_reliable: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mull_keep_reliable: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mull_wr_reliable: Option<bool>,
    /// `false`：该指标从非切片顶层补回，UI 不得当切片可信建议。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wr_sliced: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mull_keep_sliced: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mull_wr_sliced: Option<bool>,
}

/// 三个指标束之一。TS 里用四元组字符串键表达，这里用枚举。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MetricBundle {
    Wr,
    MullKeep,
    MullWr,
}

/// 全部指标束，顺序与 TS 的数组一致。
pub const METRIC_BUNDLES: [MetricBundle; 3] = [
    MetricBundle::Wr,
    MetricBundle::MullKeep,
    MetricBundle::MullWr,
];

impl MetaCardStats {
    fn value(&self, b: MetricBundle) -> Option<f64> {
        match b {
            MetricBundle::Wr => self.wr,
            MetricBundle::MullKeep => self.mull_keep,
            MetricBundle::MullWr => self.mull_wr,
        }
    }
    fn set_value(&mut self, b: MetricBundle, v: Option<f64>) {
        match b {
            MetricBundle::Wr => self.wr = v,
            MetricBundle::MullKeep => self.mull_keep = v,
            MetricBundle::MullWr => self.mull_wr = v,
        }
    }
    fn n(&self, b: MetricBundle) -> Option<f64> {
        match b {
            MetricBundle::Wr => self.wr_n,
            MetricBundle::MullKeep => self.mull_keep_n,
            MetricBundle::MullWr => self.mull_wr_n,
        }
    }
    fn set_n(&mut self, b: MetricBundle, v: Option<f64>) {
        match b {
            MetricBundle::Wr => self.wr_n = v,
            MetricBundle::MullKeep => self.mull_keep_n = v,
            MetricBundle::MullWr => self.mull_wr_n = v,
        }
    }
    fn reliable(&self, b: MetricBundle) -> Option<bool> {
        match b {
            MetricBundle::Wr => self.wr_reliable,
            MetricBundle::MullKeep => self.mull_keep_reliable,
            MetricBundle::MullWr => self.mull_wr_reliable,
        }
    }
    fn set_reliable(&mut self, b: MetricBundle, v: Option<bool>) {
        match b {
            MetricBundle::Wr => self.wr_reliable = v,
            MetricBundle::MullKeep => self.mull_keep_reliable = v,
            MetricBundle::MullWr => self.mull_wr_reliable = v,
        }
    }
    fn sliced(&self, b: MetricBundle) -> Option<bool> {
        match b {
            MetricBundle::Wr => self.wr_sliced,
            MetricBundle::MullKeep => self.mull_keep_sliced,
            MetricBundle::MullWr => self.mull_wr_sliced,
        }
    }
    fn set_sliced(&mut self, b: MetricBundle, v: Option<bool>) {
        match b {
            MetricBundle::Wr => self.wr_sliced = v,
            MetricBundle::MullKeep => self.mull_keep_sliced = v,
            MetricBundle::MullWr => self.mull_wr_sliced = v,
        }
    }

    /// 三个指标是否全空（TS 的「无值也无分母」判据）。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        METRIC_BUNDLES
            .iter()
            .all(|b| self.value(*b).is_none() && self.n(*b).is_none())
    }

    /// 合法束修剪（TS 的 `pruneMetricBundle`）。
    ///
    /// `reliable === true` 但无百分比 → 整束清掉；既无百分比也无分母 → 清掉孤立元数据。
    fn prune_bundle(&mut self, b: MetricBundle) {
        let has_value = self.value(b).is_some();
        let has_n = self.n(b).is_some();
        if self.reliable(b) == Some(true) && !has_value {
            self.set_value(b, None);
            self.set_n(b, None);
            self.set_reliable(b, None);
            self.set_sliced(b, None);
            return;
        }
        if !has_value && !has_n {
            self.set_n(b, None);
            self.set_reliable(b, None);
            self.set_sliced(b, None);
        }
    }

    /// 整指标束替换（TS 的 `applyMetricBundle`）。
    ///
    /// 有值即原子替换 value + N + reliable + sliced；没有值的孤立元数据只填空槽。
    fn apply_bundle(&mut self, incoming: &Self, b: MetricBundle) {
        let has_value = incoming.value(b).is_some();
        let has_n = incoming.n(b).is_some();
        let has_reliable = incoming.reliable(b).is_some();
        let has_sliced = incoming.sliced(b).is_some();
        if has_value {
            self.set_value(b, incoming.value(b));
            self.set_n(b, incoming.n(b));
            self.set_reliable(b, incoming.reliable(b));
            self.set_sliced(b, incoming.sliced(b));
            return;
        }
        if !has_n && !has_reliable && !has_sliced {
            return;
        }
        if self.value(b).is_some() {
            return;
        }
        if has_n {
            self.set_n(b, incoming.n(b));
        }
        if has_reliable {
            self.set_reliable(b, incoming.reliable(b));
        }
        if has_sliced {
            self.set_sliced(b, incoming.sliced(b));
        }
    }

    /// 规范化别名重复时按完整指标组替换（TS 的 `replaceMetricBundles`）。
    pub fn replace_bundles(&mut self, incoming: &Self) {
        for b in METRIC_BUNDLES {
            self.apply_bundle(incoming, b);
        }
    }

    /// 同一规范化 id 的两个别名条目按分母加权合并（D-05，TS 的 `mergeMetricBundlesWeighted`）。
    ///
    /// 两边都带分母 → `value = Σ value×N / ΣN`、`N` 相加、`reliable` 需两边同时可靠；
    /// 任一边缺分母 → 退回「完整指标组替换」。
    pub fn merge_bundles_weighted(&mut self, incoming: &Self) {
        for b in METRIC_BUNDLES {
            let (tv, tn, iv, in_n) = (self.value(b), self.n(b), incoming.value(b), incoming.n(b));
            if let (Some(tv), Some(tn), Some(iv), Some(in_n)) = (tv, tn, iv, in_n) {
                if tn + in_n > 0.0 {
                    self.set_value(b, Some((tv * tn + iv * in_n) / (tn + in_n)));
                    self.set_n(b, Some(tn + in_n));
                    self.set_reliable(
                        b,
                        Some(self.reliable(b) == Some(true) && incoming.reliable(b) == Some(true)),
                    );
                    if self.sliced(b) == Some(false) || incoming.sliced(b) == Some(false) {
                        self.set_sliced(b, Some(false));
                    } else if incoming.sliced(b).is_some() {
                        self.set_sliced(b, incoming.sliced(b));
                    }
                    continue;
                }
            }
            self.apply_bundle(incoming, b);
        }
    }

    /// 转成 IPC 契约类型（样本量取整）。
    #[must_use]
    pub fn to_vm(&self) -> hm_core::types::MetaStatEntry {
        hm_core::types::MetaStatEntry {
            wr: self.wr,
            mull_keep: self.mull_keep,
            mull_wr: self.mull_wr,
            wr_n: self.wr_n.map(|n| n as i64),
            mull_keep_n: self.mull_keep_n.map(|n| n as i64),
            mull_wr_n: self.mull_wr_n.map(|n| n as i64),
            wr_reliable: self.wr_reliable,
            mull_keep_reliable: self.mull_keep_reliable,
            mull_wr_reliable: self.mull_wr_reliable,
            wr_sliced: self.wr_sliced,
            mull_keep_sliced: self.mull_keep_sliced,
            mull_wr_sliced: self.mull_wr_sliced,
        }
    }
}

/// 单条 meta 指标的来源 / 逐指标来源（`AppState.metaStatsSources` 的值形状）：直接用契约类型
/// （IR-G-12）。旧实现在这里另写了一份同形副本（`MetaMetricSource` / `MetaCardSources`）：
/// `ts_contract` 护着的是 `hm_core::types` 里那份，生产下发的却是副本，改副本时所有契约门禁都绿。
pub use hm_core::types::{MetaStatSource, MetaStatSourceEntry};

/// 空库时不下 sample 标（TS 的 `metaStatsSampleFlag`）。
#[must_use]
pub fn meta_stats_sample_flag(empty: bool, sample: bool) -> bool {
    !empty && sample
}

/// 发现助手抽到胜率：样本库或 `wrReliable===false` 不下伪分。
#[must_use]
pub fn discover_wr_from_stats(
    st: Option<&MetaCardStats>,
    sample: bool,
) -> Option<(f64, Option<f64>)> {
    if sample {
        return None;
    }
    let st = st?;
    let wr = st.wr.filter(|w| w.is_finite())?;
    if st.wr_reliable == Some(false) {
        return None;
    }
    Some((wr, st.wr_n))
}

/// 单条 JSON → [`MetaCardStats`]（TS 的 `sanitizeStats`）。
///
/// 百分比须在 0–100；样本量取整且 ≤ 1e12；三个 boolean 各自透传；随后修剪不合法束。
/// 全空返回 `None`。
#[must_use]
pub fn sanitize_stats(v: &Value) -> Option<MetaCardStats> {
    let o = v.as_object()?;
    let pct = |key: &str| -> Option<f64> {
        o.get(key)
            .and_then(Value::as_f64)
            .filter(|n| n.is_finite() && (0.0..=100.0).contains(n))
    };
    let count = |key: &str| -> Option<f64> {
        o.get(key)
            .and_then(Value::as_f64)
            .filter(|n| n.is_finite() && (0.0..=1_000_000_000_000.0).contains(n))
            .map(f64::floor)
    };
    let flag = |key: &str| -> Option<bool> { o.get(key).and_then(Value::as_bool) };
    let mut entry = MetaCardStats {
        wr: pct("wr"),
        mull_keep: pct("mullKeep"),
        mull_wr: pct("mullWr"),
        wr_n: count("wrN"),
        mull_keep_n: count("mullKeepN"),
        mull_wr_n: count("mullWrN"),
        wr_reliable: flag("wrReliable"),
        mull_keep_reliable: flag("mullKeepReliable"),
        mull_wr_reliable: flag("mullWrReliable"),
        wr_sliced: flag("wrSliced"),
        mull_keep_sliced: flag("mullKeepSliced"),
        mull_wr_sliced: flag("mullWrSliced"),
    };
    for b in METRIC_BUNDLES {
        entry.prune_bundle(b);
    }
    (!entry.is_empty()).then_some(entry)
}

/// 一次成功加载的解析结果（M-26 记忆化用）。
#[derive(Debug, Clone, Default)]
struct LoadedMeta {
    signature: String,
    cards: IndexMap<String, MetaCardStats>,
    provenance: IndexMap<String, MetaStatSource>,
    metric_sources: IndexMap<String, MetaStatSourceEntry>,
}

/// 本地 meta 表现库。
#[derive(Debug, Clone, Default)]
pub struct MetaStatsDb {
    cards: IndexMap<String, MetaCardStats>,
    /// 归一化 id → 数据来源；防止部分真实数据把残留样本伪装成真实。
    provenance: IndexMap<String, MetaStatSource>,
    metric_sources: IndexMap<String, MetaStatSourceEntry>,
    last_loaded: Option<LoadedMeta>,
    /// 已合入的云端条目（归一化 id → 已清洗的统计，逐次 [`MetaStatsDb::merge_external`] 累积）。
    ///
    /// CR-34：切演示模式 / 刷新卡库都会从 `last_loaded` 重建可见视图；以前重建即丢掉云 meta，
    /// 而协调层的 `constructed_loaded` 仍为 true、不会重拉。现在重建后把这份重新套上；
    /// 真要退回纯本地（换卡组作废云数据）时调 [`MetaStatsDb::clear_external`]。
    cloud_overlay: IndexMap<String, MetaCardStats>,
    /// 演示模式（D5）：关闭（默认）时内置 `_sample` 合成数不进可见视图。
    demo_mode: bool,
    cap_warned: bool,
}

/// [`MetaStatsDb::load_from_sources`] 的一个候选文件。
#[derive(Debug, Clone)]
pub struct MetaStatsSource {
    /// 用于日志的来源标识（TS 用文件路径）。
    pub label: String,
    /// 已读出的 JSON；读盘由调用方完成，便于离线测试。
    pub json: Value,
}

impl MetaStatsDb {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 切换演示模式；实际变化时重建可见视图并返回 `true`。
    pub fn set_demo_mode(&mut self, on: bool) -> bool {
        if self.demo_mode == on {
            return false;
        }
        self.demo_mode = on;
        if let Some(loaded) = self.last_loaded.clone() {
            self.restore(&loaded);
        }
        true
    }

    /// 丢掉已合入的云端条目，并从已加载的本地数据恢复可见视图，不需要重新读盘。
    pub fn clear_external(&mut self) {
        self.cloud_overlay.clear();
        if let Some(loaded) = self.last_loaded.clone() {
            self.restore_local(&loaded);
        } else {
            self.cards.clear();
            self.provenance.clear();
            self.metric_sources.clear();
        }
    }

    /// 调度上下文改变时撤掉旧切片，保留通用胜率；本地指标从已加载内存恢复。
    /// 留牌率无论是否标过切片，都不能冒充新先后手 / 对阵的建议。
    pub(crate) fn invalidate_external_mulligan_slice(&mut self) -> bool {
        let mut overlay = std::mem::take(&mut self.cloud_overlay);
        let mut changed = false;
        for stats in overlay.values_mut() {
            for bundle in METRIC_BUNDLES {
                if bundle == MetricBundle::MullKeep || stats.sliced(bundle) == Some(true) {
                    changed |= stats.value(bundle).is_some() || stats.n(bundle).is_some();
                    stats.set_value(bundle, None);
                    stats.set_n(bundle, None);
                    stats.set_reliable(bundle, None);
                    stats.set_sliced(bundle, None);
                }
            }
        }
        if !changed {
            self.cloud_overlay = overlay;
            return false;
        }
        overlay.retain(|_, stats| !stats.is_empty());
        self.clear_external();
        if !overlay.is_empty() {
            self.apply_external(&overlay);
        }
        self.cloud_overlay = overlay;
        true
    }

    /// 换一整轮云端条目（TS `refreshCloudStats` 的 `reloadLocalMetaStats(); mergeExternal(..)`）：
    /// 先退回纯本地视图（内存里的上次加载结果，不读盘），再合并这一轮。
    ///
    /// 与逐次 [`MetaStatsDb::merge_external`] 的区别：上一轮有、这一轮没有的卡不会残留。
    pub fn replace_external(&mut self, map: &IndexMap<String, MetaCardStats>) {
        self.clear_external();
        self.merge_external(map);
    }

    /// 是否挂着云端条目。
    #[must_use]
    pub fn has_external(&self) -> bool {
        !self.cloud_overlay.is_empty()
    }

    /// 按优先级加载（先用户目录后内置）。
    ///
    /// `signature` 对应 TS 的「路径 + mtime + size」文件集签名：与上次成功加载一致时
    /// 直接从记忆恢复，不重新解析。
    pub fn load_from_sources(
        &mut self,
        sources: &[MetaStatsSource],
        signature: &str,
        demo_mode: Option<bool>,
    ) {
        if let Some(demo) = demo_mode {
            self.demo_mode = demo;
        }
        if let Some(loaded) = self.last_loaded.clone() {
            if loaded.signature == signature {
                self.restore(&loaded);
                return;
            }
        }
        self.cards.clear();
        self.provenance.clear();
        self.metric_sources.clear();
        for source in sources {
            let Some(raw) = source.json.as_object() else {
                continue;
            };
            let Some(cards) = raw.get("cards").and_then(Value::as_object) else {
                continue;
            };
            let is_sample = raw.get("_sample").and_then(Value::as_bool) == Some(true);
            let mut next: IndexMap<String, MetaCardStats> = IndexMap::new();
            let mut provenance: IndexMap<String, MetaStatSource> = IndexMap::new();
            let mut metric_sources: IndexMap<String, MetaStatSourceEntry> = IndexMap::new();
            let entries: Vec<(&String, &Value)> =
                self.cap_entries(cards.iter().collect::<Vec<_>>(), &source.label);
            for (id, st) in entries {
                if id.is_empty() || id.len() > 128 {
                    continue;
                }
                let normalized = crate::archetypes::normalize_card_id(id).to_string();
                if normalized.is_empty() {
                    continue;
                }
                let Some(entry) = sanitize_stats(st) else {
                    continue;
                };
                let mut merged = next.get(&normalized).cloned().unwrap_or_default();
                merged.merge_bundles_weighted(&entry);
                next.insert(normalized.clone(), merged);
                provenance.insert(
                    normalized.clone(),
                    if is_sample {
                        MetaStatSource::Sample
                    } else {
                        MetaStatSource::Local
                    },
                );
                let source_kind = if is_sample {
                    MetaStatSource::Sample
                } else {
                    MetaStatSource::Local
                };
                let sources_entry = metric_sources.entry(normalized).or_default();
                if entry.wr.is_some() {
                    sources_entry.wr = Some(source_kind);
                }
                if entry.mull_keep.is_some() {
                    sources_entry.mull_keep = Some(source_kind);
                }
                if entry.mull_wr.is_some() {
                    sources_entry.mull_wr = Some(source_kind);
                }
            }
            if next.is_empty() {
                // 合法但空：视为未命中，继续尝试下一路径（内置样本兜底）
                continue;
            }
            let loaded = LoadedMeta {
                signature: signature.to_string(),
                cards: next,
                provenance,
                metric_sources,
            };
            self.restore(&loaded);
            self.last_loaded = Some(loaded);
            return;
        }
        // 全部未命中：也记住「空」结果，避免每次卡组变化都重复读盘
        self.last_loaded = Some(LoadedMeta {
            signature: signature.to_string(),
            ..LoadedMeta::default()
        });
    }

    fn cap_entries<'a>(
        &mut self,
        entries: Vec<(&'a String, &'a Value)>,
        source: &str,
    ) -> Vec<(&'a String, &'a Value)> {
        if entries.len() <= MAX_META_CARDS {
            return entries;
        }
        if !self.cap_warned {
            self.cap_warned = true;
            tracing::warn!(
                "[metaStats] {source}: {} entries exceed cap {MAX_META_CARDS}",
                entries.len()
            );
        }
        entries.into_iter().take(MAX_META_CARDS).collect()
    }

    /// 从一次加载结果重建可见视图，再把已合入的云端条目重新套上（CR-34）。
    fn restore(&mut self, loaded: &LoadedMeta) {
        self.restore_local(loaded);
        if !self.cloud_overlay.is_empty() {
            let overlay = std::mem::take(&mut self.cloud_overlay);
            self.apply_external(&overlay);
            self.cloud_overlay = overlay;
        }
    }

    fn restore_local(&mut self, loaded: &LoadedMeta) {
        // D5：演示模式关闭时 `_sample` 条目一律不进可见视图
        let hidden = |id: &str, loaded: &LoadedMeta| {
            !self.demo_mode && loaded.provenance.get(id) == Some(&MetaStatSource::Sample)
        };
        self.cards = loaded
            .cards
            .iter()
            .filter(|(id, _)| !hidden(id, loaded))
            .map(|(id, st)| (id.clone(), st.clone()))
            .collect();
        self.provenance = loaded
            .provenance
            .iter()
            .filter(|(id, _)| !hidden(id, loaded))
            .map(|(id, s)| (id.clone(), *s))
            .collect();
        self.metric_sources = loaded
            .metric_sources
            .iter()
            .filter(|(id, _)| !hidden(id, loaded))
            .map(|(id, s)| (id.clone(), s.clone()))
            .collect();
    }

    /// 按 cardId 查询（含 `CORE_` 前缀归一化）。
    #[must_use]
    pub fn get(&self, card_id: &str) -> Option<&MetaCardStats> {
        if card_id.is_empty() {
            return None;
        }
        self.cards
            .get(crate::archetypes::normalize_card_id(card_id))
            .or_else(|| self.cards.get(card_id))
    }

    /// 按 cardId 查逐指标来源（归一化口径同 [`MetaStatsDb::get`]；WP-4B 调度建议快照用：
    /// 跨原型聚合只对云端来源的留牌率降级）。
    #[must_use]
    pub fn sources_of(&self, card_id: &str) -> Option<MetaStatSourceEntry> {
        if card_id.is_empty() {
            return None;
        }
        self.metric_sources
            .get(crate::archetypes::normalize_card_id(card_id))
            .or_else(|| self.metric_sources.get(card_id))
            .cloned()
    }

    /// 无有效条目时为 `true`（功能应隐藏）。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.cards.is_empty()
    }

    /// 当前数据是否为内置演示样本（UI 据此标注「示例数据」）。
    #[must_use]
    pub fn is_sample(&self) -> bool {
        self.provenance
            .values()
            .any(|s| *s == MetaStatSource::Sample)
    }

    /// 合入外部统计（如 Firestone 公开 API）。
    ///
    /// 真实本地条目按规范化 cardId 合并；若当前是演示样本，则只保留云端明确覆盖的真实字段，
    /// 并清掉未覆盖样本，避免全局 sample 标志翻转后把样本伪装成真实。
    pub fn merge_external(&mut self, map: &IndexMap<String, MetaCardStats>) {
        let mut external: IndexMap<String, MetaCardStats> = IndexMap::new();
        let entries: Vec<(&String, &MetaCardStats)> = if map.len() > MAX_META_CARDS {
            if !self.cap_warned {
                self.cap_warned = true;
                tracing::warn!(
                    "[metaStats] mergeExternal: {} entries exceed cap {MAX_META_CARDS}",
                    map.len()
                );
            }
            map.iter().take(MAX_META_CARDS).collect()
        } else {
            map.iter().collect()
        };
        for (id, st) in entries {
            if id.is_empty() || id.len() > 128 {
                continue;
            }
            let normalized = crate::archetypes::normalize_card_id(id).to_string();
            if normalized.is_empty() {
                continue;
            }
            // 外部条目也走一遍 sanitize（TS 同此）
            let Some(entry) = serde_json::to_value(st)
                .ok()
                .as_ref()
                .and_then(sanitize_stats)
            else {
                continue;
            };
            let mut merged = external.get(&normalized).cloned().unwrap_or_default();
            merged.merge_bundles_weighted(&entry);
            external.insert(normalized, merged);
        }
        if external.is_empty() {
            return;
        }
        self.apply_external(&external);
        for (id, entry) in external {
            let mut kept = self.cloud_overlay.shift_remove(&id).unwrap_or_default();
            kept.replace_bundles(&entry);
            self.cloud_overlay.insert(id, kept);
        }
    }

    /// 把一批已清洗、已归一化的外部条目套到当前可见视图上。
    fn apply_external(&mut self, external: &IndexMap<String, MetaCardStats>) {
        for (id, entry) in external {
            let was_sample = self.provenance.get(id) == Some(&MetaStatSource::Sample);
            // 样本字段不能混进真实条目：样本命中时从空对象开始
            let mut cur = if was_sample {
                MetaCardStats::default()
            } else {
                self.cards.get(id).cloned().unwrap_or_default()
            };
            let mut sources = if was_sample {
                MetaStatSourceEntry::default()
            } else {
                self.metric_sources.get(id).cloned().unwrap_or_default()
            };
            cur.replace_bundles(entry);
            if entry.wr.is_some() {
                sources.wr = Some(MetaStatSource::Cloud);
            }
            if entry.mull_keep.is_some() {
                sources.mull_keep = Some(MetaStatSource::Cloud);
            }
            if entry.mull_wr.is_some() {
                sources.mull_wr = Some(MetaStatSource::Cloud);
            }
            self.cards.insert(id.clone(), cur);
            self.provenance.insert(id.clone(), MetaStatSource::Local);
            self.metric_sources.insert(id.clone(), sources);
        }
        // 合入部分真实数据后清掉所有未覆盖样本
        let doomed: Vec<String> = self
            .provenance
            .iter()
            .filter(|(_, s)| **s == MetaStatSource::Sample)
            .map(|(id, _)| id.clone())
            .collect();
        for id in doomed {
            self.cards.shift_remove(&id);
            self.provenance.shift_remove(&id);
            self.metric_sources.shift_remove(&id);
        }
    }

    /// 供 AppState 广播的原始 map。
    #[must_use]
    pub fn to_map(&self) -> IndexMap<String, MetaCardStats> {
        self.cards.clone()
    }

    /// 逐条借用遍历（不拷贝整表）；锁外预取「发现助手抽到胜率」用。
    pub fn entries(&self) -> impl Iterator<Item = (&String, &MetaCardStats)> {
        self.cards.iter()
    }

    /// 逐卡逐指标来源。
    #[must_use]
    pub fn to_source_map(&self) -> IndexMap<String, MetaStatSourceEntry> {
        self.metric_sources.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn source(label: &str, json: Value) -> MetaStatsSource {
        MetaStatsSource {
            label: label.into(),
            json,
        }
    }

    #[test]
    fn sanitize_rejects_out_of_range_and_orphan_metadata() {
        assert!(sanitize_stats(&json!({ "wr": 101 })).is_none());
        assert!(sanitize_stats(&json!({ "wr": -1 })).is_none());
        assert!(sanitize_stats(&json!({})).is_none());
        assert!(sanitize_stats(&json!([])).is_none());
        // reliable=true 但无值 → 整束清掉 → 全空
        assert!(sanitize_stats(&json!({ "wrReliable": true })).is_none());
        // N-only 低样本束合法
        let low = sanitize_stats(&json!({ "wrN": 10, "wrReliable": false })).expect("low sample");
        assert_eq!(low.wr_n, Some(10.0));
        assert_eq!(low.wr_reliable, Some(false));
        assert!(low.wr.is_none());
        // 分母取整
        let floored = sanitize_stats(&json!({ "wr": 50, "wrN": 10.9 })).expect("floor");
        assert_eq!(floored.wr_n, Some(10.0));
    }

    #[test]
    fn weighted_merge_of_aliases() {
        let mut a = MetaCardStats {
            wr: Some(50.0),
            wr_n: Some(100.0),
            wr_reliable: Some(true),
            ..MetaCardStats::default()
        };
        let b = MetaCardStats {
            wr: Some(60.0),
            wr_n: Some(100.0),
            wr_reliable: Some(true),
            ..MetaCardStats::default()
        };
        a.merge_bundles_weighted(&b);
        assert_eq!(a.wr, Some(55.0));
        assert_eq!(a.wr_n, Some(200.0));
        assert_eq!(a.wr_reliable, Some(true));
        // 任一边不可靠 → 结果不可靠
        let c = MetaCardStats {
            wr: Some(70.0),
            wr_n: Some(200.0),
            wr_reliable: Some(false),
            ..MetaCardStats::default()
        };
        a.merge_bundles_weighted(&c);
        assert_eq!(a.wr_reliable, Some(false));
    }

    #[test]
    fn merge_falls_back_to_replacement_without_denominator() {
        let mut a = MetaCardStats {
            wr: Some(50.0),
            wr_n: Some(100.0),
            wr_reliable: Some(true),
            ..MetaCardStats::default()
        };
        let b = MetaCardStats {
            wr: Some(60.0),
            ..MetaCardStats::default()
        };
        a.merge_bundles_weighted(&b);
        assert_eq!(a.wr, Some(60.0));
        assert!(a.wr_n.is_none(), "新值不得继承旧 alias 的 N");
        assert!(a.wr_reliable.is_none());
    }

    #[test]
    fn load_prefers_first_non_empty_source() {
        let mut db = MetaStatsDb::new();
        db.load_from_sources(
            &[
                source("user", json!({ "cards": {} })),
                source("bundled", json!({ "cards": { "CS2_029": { "wr": 55 } } })),
            ],
            "sig-1",
            Some(false),
        );
        assert!(!db.is_empty());
        assert_eq!(db.get("CS2_029").and_then(|s| s.wr), Some(55.0));
        assert_eq!(
            db.get("CORE_CS2_029").and_then(|s| s.wr),
            Some(55.0),
            "CORE_ 归一"
        );
    }

    #[test]
    fn sample_entries_hidden_unless_demo_mode() {
        let mut db = MetaStatsDb::new();
        db.load_from_sources(
            &[source(
                "bundled",
                json!({ "_sample": true, "cards": { "A": { "wr": 55 } } }),
            )],
            "sig-sample",
            Some(false),
        );
        assert!(db.is_empty(), "演示模式关闭时样本不进可见视图");
        assert!(db.set_demo_mode(true));
        assert!(!db.is_empty());
        assert!(db.is_sample());
        assert!(!db.set_demo_mode(true), "未变化返回 false");
        assert!(db.set_demo_mode(false));
        assert!(db.is_empty());
    }

    #[test]
    fn signature_memoization_skips_reparse() {
        let mut db = MetaStatsDb::new();
        let src = [source("user", json!({ "cards": { "A": { "wr": 55 } } }))];
        db.load_from_sources(&src, "sig", Some(false));
        // 同签名但换了内容：必须走记忆，不读新内容
        let other = [source("user", json!({ "cards": { "B": { "wr": 10 } } }))];
        db.load_from_sources(&other, "sig", Some(false));
        assert!(db.get("A").is_some());
        assert!(db.get("B").is_none());
        // 换签名才重新解析
        db.load_from_sources(&other, "sig-2", Some(false));
        assert!(db.get("B").is_some());
    }

    /// TS 在整轮拿到新构筑数据时先 `reloadLocalMetaStats` 再合并：上一轮的云端卡不能残留。
    #[test]
    fn replace_external_drops_previous_round() {
        let mut db = MetaStatsDb::new();
        db.load_from_sources(
            &[source(
                "user",
                json!({ "cards": { "L": { "wr": 50, "mullKeep": 25, "mullWr": 45 } } }),
            )],
            "sig",
            Some(false),
        );
        let stat = |wr: f64| MetaCardStats {
            wr: Some(wr),
            wr_n: Some(500.0),
            ..MetaCardStats::default()
        };
        let mut first = IndexMap::new();
        first.insert("X".to_string(), stat(61.0));
        first.insert(
            "L".to_string(),
            MetaCardStats {
                wr: Some(65.0),
                wr_n: Some(500.0),
                mull_keep: Some(80.0),
                mull_keep_n: Some(500.0),
                mull_keep_sliced: Some(true),
                mull_wr: Some(70.0),
                mull_wr_n: Some(500.0),
                mull_wr_sliced: Some(true),
                ..MetaCardStats::default()
            },
        );
        db.replace_external(&first);
        assert!(db.invalidate_external_mulligan_slice());
        let local = db.get("L").expect("本地条目");
        assert_eq!(local.wr, Some(65.0), "通用云胜率仍有效");
        assert_eq!(local.mull_keep, Some(25.0), "撤掉旧云留牌率后恢复本地指标");
        assert_eq!(local.mull_wr, Some(45.0), "旧切片胜率也恢复本地指标");
        assert_eq!(
            db.sources_of("L").and_then(|s| s.mull_keep),
            Some(MetaStatSource::Local)
        );
        assert_eq!(db.get("X").and_then(|s| s.wr), Some(61.0));
        assert!(
            !db.invalidate_external_mulligan_slice(),
            "不反复重建相同投影"
        );
        let mut second = IndexMap::new();
        second.insert("Y".to_string(), stat(62.0));
        db.replace_external(&second);
        assert!(db.get("X").is_none(), "上一轮的云端条目残留");
        assert_eq!(db.get("Y").and_then(|s| s.wr), Some(62.0));
        assert_eq!(db.get("L").and_then(|s| s.wr), Some(50.0), "本地条目要在");
        assert!(db.has_external());
        db.clear_external();
        assert!(!db.has_external());
        assert!(db.get("Y").is_none(), "清空后立即恢复本地视图");
        assert_eq!(db.get("L").and_then(|s| s.wr), Some(50.0));
    }

    #[test]
    fn merge_external_marks_cloud_and_purges_samples() {
        let mut db = MetaStatsDb::new();
        db.load_from_sources(
            &[source(
                "bundled",
                json!({ "_sample": true, "cards": { "A": { "wr": 55 }, "B": { "wr": 44 } } }),
            )],
            "sig",
            Some(true),
        );
        assert!(db.is_sample());
        let mut cloud = IndexMap::new();
        cloud.insert(
            "CORE_A".to_string(),
            MetaCardStats {
                wr: Some(60.0),
                wr_n: Some(500.0),
                wr_reliable: Some(true),
                ..MetaCardStats::default()
            },
        );
        db.merge_external(&cloud);
        assert_eq!(db.get("A").and_then(|s| s.wr), Some(60.0));
        assert_eq!(
            db.to_source_map().get("A").and_then(|s| s.wr),
            Some(MetaStatSource::Cloud)
        );
        assert!(db.get("B").is_none(), "未覆盖的样本必须清掉");
        assert!(!db.is_sample());
    }

    #[test]
    fn cloud_overlay_survives_demo_toggle_and_reload() {
        // CR-34：切演示模式 / 刷新卡库（同签名重载）不能丢掉已合并的云 meta
        let mut db = MetaStatsDb::new();
        let src = [source("user", json!({ "cards": { "A": { "wr": 50 } } }))];
        db.load_from_sources(&src, "sig", Some(false));
        let mut cloud = IndexMap::new();
        cloud.insert(
            "A".to_string(),
            MetaCardStats {
                wr: Some(61.0),
                wr_n: Some(500.0),
                wr_reliable: Some(true),
                ..MetaCardStats::default()
            },
        );
        db.merge_external(&cloud);
        assert_eq!(db.get("A").and_then(|s| s.wr), Some(61.0));
        assert!(db.set_demo_mode(true));
        assert_eq!(db.get("A").and_then(|s| s.wr), Some(61.0), "切演示模式");
        db.load_from_sources(&src, "sig", Some(true));
        assert_eq!(db.get("A").and_then(|s| s.wr), Some(61.0), "同签名重载");
        db.load_from_sources(&src, "sig-2", Some(true));
        assert_eq!(db.get("A").and_then(|s| s.wr), Some(61.0), "换签名重载");
        assert_eq!(
            db.to_source_map().get("A").and_then(|s| s.wr),
            Some(MetaStatSource::Cloud)
        );
    }

    #[test]
    fn discover_wr_guards() {
        let reliable = MetaCardStats {
            wr: Some(55.0),
            wr_n: Some(100.0),
            wr_reliable: Some(true),
            ..MetaCardStats::default()
        };
        assert_eq!(
            discover_wr_from_stats(Some(&reliable), false),
            Some((55.0, Some(100.0)))
        );
        assert!(
            discover_wr_from_stats(Some(&reliable), true).is_none(),
            "样本库不下分"
        );
        let unreliable = MetaCardStats {
            wr: Some(55.0),
            wr_reliable: Some(false),
            ..MetaCardStats::default()
        };
        assert!(discover_wr_from_stats(Some(&unreliable), false).is_none());
        assert!(discover_wr_from_stats(None, false).is_none());
    }

    #[test]
    fn disk_shape_round_trips() {
        // 分母按整数写出（与 TS 的 Math.floor 结果同形），比例保持 f64
        let text = r#"{"wr":55.0,"wrN":100,"wrReliable":true}"#;
        let st: MetaCardStats = serde_json::from_str(text).expect("parse");
        assert_eq!(serde_json::to_string(&st).expect("serialize"), text);
        // 读 TS 写的 `"wrN":100`（整数）同样能回来
        let from_ts: MetaCardStats =
            serde_json::from_str(r#"{"wr":55,"wrN":100,"wrReliable":true}"#).expect("parse ts");
        assert_eq!(from_ts.wr_n, Some(100.0));
        let vm = st.to_vm();
        assert_eq!(vm.wr_n, Some(100));
    }
}
