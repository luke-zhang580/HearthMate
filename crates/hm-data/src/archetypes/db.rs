//! 对手原型库（`archive/electron-ts:src/main/archetypes.ts`）：从本地 JSON 加载，按已打牌与职业匹配最可能的套路。
//!
//! # 磁盘格式
//!
//! `data/archetypes.json` 与 `<userData>/archetypes.json`：
//! `{ version?, patch?: "36.2", archetypes: Archetype[] }`。
//! `coreCards` 兼容 v2（纯字符串）与 v3（`{ id, weight? }`）两种形态。与 TS 逐字节兼容。
//!
//! # 评分口径（v3）
//!
//! 逐原型（仅同职业）：
//! - `matchedCount` = 命中核心卡张数（归一化后交集），**不受负信号惩罚**；
//! - `rawScore` = 命中卡权重之和；
//! - `score` = `rawScore` 每命中一张 `excludeCards` 乘 [`EXCLUDE_SCORE_PENALTY`]；
//! - 硬门槛：`matchedCount ≥ minMatches`；单卡命中时该卡权重须 ≥ [`SINGLE_HIT_MIN_WEIGHT`]；
//!   `confidence ≥ ` [`ARCHETYPE_CONFIDENCE_GATE`]；
//! - `confidence = evidence × (0.6 + 0.4 × coverage) × (0.8 + 0.2 × sample)`。

use indexmap::{IndexMap, IndexSet};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::LazyLock;

const MAX_ARCHETYPES: usize = 1000;
const MAX_CORE_CARDS: usize = 100;

/// 权重语义：1 = 普通签名卡（默认）；2 = 明确招牌卡；3+ = 独占决定性信号（如任务卡）。
pub const DEFAULT_CARD_WEIGHT: f64 = 1.0;
/// 权重上限：防畸形数据把单卡分数推到失真区间。
pub const MAX_CARD_WEIGHT: f64 = 10.0;
/// 单卡命中特例：只命中 1 张核心卡时，该卡权重需达到此值才允许判定。
pub const SINGLE_HIT_MIN_WEIGHT: f64 = 3.0;
/// 每命中一张 `excludeCards`，总分乘以该系数。
pub const EXCLUDE_SCORE_PENALTY: f64 = 0.25;
/// 带权命中分达到此值即视为「证据充分」。
pub const EVIDENCE_FULL_SCORE: f64 = 4.0;
/// 对手打出（归一去重后）达到此张数即视为「观测充分」。
pub const SAMPLE_FULL_PLAYED: f64 = 4.0;
/// 置信门槛：低于该值返回 `None`（fail-close）。
pub const ARCHETYPE_CONFIDENCE_GATE: f64 = 0.3;
/// 歧义判定：榜首与次名带权分差小于该值时置 `ambiguous`。
pub const AMBIGUOUS_SCORE_MARGIN: f64 = 1.0;

/// 核心卡条目（v2 字符串 / v3 对象）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ArchetypeCardEntry {
    Id(String),
    Weighted {
        id: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        weight: Option<f64>,
    },
}

/// 读核心卡条目的卡 id。
#[must_use]
pub fn archetype_card_id(entry: &ArchetypeCardEntry) -> &str {
    match entry {
        ArchetypeCardEntry::Id(id) | ArchetypeCardEntry::Weighted { id, .. } => id,
    }
}

/// 读核心卡条目的权重；未标注取默认 1。
#[must_use]
pub fn archetype_card_weight(entry: &ArchetypeCardEntry) -> f64 {
    match entry {
        ArchetypeCardEntry::Id(_) | ArchetypeCardEntry::Weighted { weight: None, .. } => {
            DEFAULT_CARD_WEIGHT
        }
        ArchetypeCardEntry::Weighted {
            weight: Some(w), ..
        } => *w,
    }
}

/// 原型的中英文名。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArchetypeName {
    pub zh: String,
    pub en: String,
}

/// 对手原型定义（本地静态数据）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Archetype {
    pub id: String,
    pub klass: String,
    pub name: ArchetypeName,
    #[serde(rename = "coreCards")]
    pub core_cards: Vec<ArchetypeCardEntry>,
    #[serde(rename = "minMatches")]
    pub min_matches: i64,
    /// 负信号（可选）：对手打出其中任意一张，本原型总分即被强降权。
    #[serde(rename = "excludeCards", skip_serializing_if = "Option::is_none")]
    pub exclude_cards: Option<Vec<String>>,
    /// 云端（Firestone）原型 id（可选，WP-4A）：人工从刷新草稿合并进来，结算时随判定写进战绩。
    ///
    /// 宽松读：非整数 / 非数字一律当缺省，**不**因为这一项把整条原型丢掉。
    #[serde(
        rename = "cloudId",
        default,
        deserialize_with = "lenient_cloud_id",
        skip_serializing_if = "Option::is_none"
    )]
    pub cloud_id: Option<i64>,
    /// 云端（Firestone）原型名（可选，IR-G3-01）：slug，如 `attack-druid`，是云端胜率表
    /// （`cloud.archetypes`）的键。空串 = 显式标注「云端没有对应」；缺省时按英文名 slug 化
    /// （见 [`archetype_cloud_key`]）。
    ///
    /// 宽松读：非字符串一律当缺省，**不**因为这一项把整条原型丢掉。
    #[serde(
        rename = "cloudName",
        default,
        deserialize_with = "lenient_cloud_name",
        skip_serializing_if = "Option::is_none"
    )]
    pub cloud_name: Option<String>,
}

/// `cloudName` 的宽松反序列化：字符串（去首尾空白、≤ 200 个 UTF-16 码元）取值，其余一律 `None`。
fn lenient_cloud_name<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let raw = Option::<Value>::deserialize(deserializer)?;
    Ok(raw
        .as_ref()
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| s.encode_utf16().count() <= 200)
        .map(str::to_owned))
}

/// 原型在云端胜率表里的键（IR-G3-01）。
///
/// 标了 `cloudName` 就用它（空串 = 云端没有对应 → `None`）；没标（旧版 / 用户手写的库）时按英文名
/// slug 化——全小写、空白改连字符，与渲染层旧的名字回退同口径。悬浮层按这个键查表，不再拿本地化
/// 显示名去碰 Firestone 的 slug（中文界面以前 0/28 命中）。
#[must_use]
pub fn archetype_cloud_key(arch: &Archetype) -> Option<String> {
    match arch.cloud_name.as_deref() {
        Some(name) => (!name.is_empty()).then(|| name.to_string()),
        None => {
            let slug = arch
                .name
                .en
                .to_lowercase()
                .split_whitespace()
                .collect::<Vec<_>>()
                .join("-");
            (!slug.is_empty()).then_some(slug)
        }
    }
}

/// `cloudId` 的宽松反序列化：整数（含 `42204.0` 这种整值浮点）取值，其余一律 `None`。
fn lenient_cloud_id<'de, D>(deserializer: D) -> Result<Option<i64>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let raw = Option::<Value>::deserialize(deserializer)?;
    Ok(raw.as_ref().and_then(cloud_id_of))
}

/// JSON 值 → 云端原型 id（有限的整值数字才算）。
#[must_use]
pub fn cloud_id_of(v: &Value) -> Option<i64> {
    if let Some(n) = v.as_i64() {
        return Some(n);
    }
    v.as_f64()
        .filter(|n| n.is_finite() && n.fract() == 0.0 && n.abs() < 9_007_199_254_740_992.0)
        .map(|n| n as i64)
}

/// `match` 的返回值。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchetypeMatch {
    /// 原型库条目 id（WP-4A：战绩与逐张推测按它索引）。
    pub id: String,
    /// 云端原型 id（条目标了才有）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cloud_id: Option<i64>,
    /// 云端胜率表的键（IR-G3-01，见 [`archetype_cloud_key`]）；云端没有对应时缺省。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cloud_key: Option<String>,
    pub name: String,
    pub matched_count: i64,
    /// 带权命中分（负信号惩罚后），保留 3 位小数。
    pub score: f64,
    /// 0–1 归一置信度，保留 3 位小数。
    pub confidence: f64,
    /// 榜首与次名分差过小、判定存疑。
    pub ambiguous: bool,
    /// 核心签名卡：已打出 / 未见。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub core: Option<Vec<ArchetypeCoreCard>>,
}

/// [`ArchetypeMatch::core`] 的元素。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchetypeCoreCard {
    pub card_id: String,
    pub seen: bool,
}

/// 补丁号解析：`36.2` → 3602。
///
/// 接受 `36` / `36.2` / `36.4.2`（第三段是热修，不参与比较）；
/// 构建号（`251952` 之类）解析不出来，返回 `None`。
#[must_use]
pub fn archetype_patch_number(patch: Option<&str>) -> Option<i64> {
    static RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^(\d{1,3})(?:\.(\d{1,2}))?(?:\.\d{1,3})?$").expect("常量正则必然可编译")
    });
    let caps = RE.captures(patch.unwrap_or("").trim())?;
    let major: i64 = caps.get(1)?.as_str().parse().ok()?;
    let minor: i64 = caps
        .get(2)
        .map_or(Ok(0), |m| m.as_str().parse())
        .unwrap_or(0);
    Some(major * 100 + minor)
}

/// 原型库是否已过期（D12）：上游当前构筑补丁的**主版本号**大于原型库标注的主版本号。
///
/// 两侧都是 `36.6` 这种版本串——**不是**客户端构建号（251952）。
/// 缺任一侧信息或解析不出时不下结论（返回 `false`）。
#[must_use]
pub fn archetypes_stale(library_patch: Option<&str>, upstream_patch: Option<&str>) -> bool {
    let (Some(lib), Some(up)) = (
        archetype_patch_number(library_patch),
        archetype_patch_number(upstream_patch),
    ) else {
        return false;
    };
    up / 100 > lib / 100
}

/// 非空且长度 ≤ `max`；长度按 **UTF-16 码元**计（CR-41：与 TS `s.length` 同口径——
/// 以前按 UTF-8 字节计，67 个汉字 = 201 字节就超了 200 的上限，整条原型被丢）。
fn str_len_in(s: &str, max: usize) -> bool {
    !s.is_empty() && s.encode_utf16().count() <= max
}

fn is_valid_card_id(v: &Value) -> bool {
    v.as_str().is_some_and(|s| str_len_in(s, 128))
}

/// v2 纯字符串或 v3 `{ id, weight? }` 均合法；`weight` 若存在须为 `[1, 10]` 的有限数。
fn is_valid_core_card_entry(e: &Value) -> bool {
    if e.is_string() {
        return is_valid_card_id(e);
    }
    let Some(c) = e.as_object() else {
        return false;
    };
    if !c.get("id").is_some_and(is_valid_card_id) {
        return false;
    }
    match c.get("weight") {
        None | Some(Value::Null) => true,
        Some(w) => w
            .as_f64()
            .is_some_and(|w| w.is_finite() && (1.0..=MAX_CARD_WEIGHT).contains(&w)),
    }
}

/// 单条原型的结构校验（fail-close：半合法条目整条丢弃）。
#[must_use]
pub fn is_valid_archetype(v: &Value) -> bool {
    let Some(a) = v.as_object() else {
        return false;
    };
    let Some(names) = a.get("name").and_then(Value::as_object) else {
        return false;
    };
    let str_in = |v: Option<&Value>, max: usize| {
        v.and_then(Value::as_str)
            .is_some_and(|s| str_len_in(s, max))
    };
    if !str_in(a.get("id"), 128)
        || !str_in(a.get("klass"), 64)
        || !str_in(names.get("zh"), 200)
        || !str_in(names.get("en"), 200)
    {
        return false;
    }
    let Some(core) = a.get("coreCards").and_then(Value::as_array) else {
        return false;
    };
    if core.is_empty() || core.len() > MAX_CORE_CARDS || !core.iter().all(is_valid_core_card_entry)
    {
        return false;
    }
    let Some(min_matches) = a
        .get("minMatches")
        .and_then(Value::as_i64)
        .filter(|n| *n >= 1 && *n <= core.len() as i64)
    else {
        return false;
    };
    let _ = min_matches;
    match a.get("excludeCards") {
        None | Some(Value::Null) => true,
        Some(ex) => ex
            .as_array()
            .is_some_and(|l| l.len() <= MAX_CORE_CARDS && l.iter().all(is_valid_card_id)),
    }
}

/// 加载期预归一的原型（D-19）：`match()` 不再对每张核心卡逐次归一。
#[derive(Debug, Clone)]
struct CompiledArchetype {
    arch: Archetype,
    core_norm: Vec<String>,
    weights: Vec<f64>,
    total_weight: f64,
    exclude_norm: Vec<String>,
}

fn compile_archetype(arch: Archetype) -> CompiledArchetype {
    let mut core_norm = Vec::with_capacity(arch.core_cards.len());
    let mut weights = Vec::with_capacity(arch.core_cards.len());
    let mut total_weight = 0.0;
    for entry in &arch.core_cards {
        let w = archetype_card_weight(entry);
        core_norm.push(super::normalize_card_id(archetype_card_id(entry)).to_string());
        weights.push(w);
        total_weight += w;
    }
    let exclude_norm = arch
        .exclude_cards
        .as_deref()
        .unwrap_or(&[])
        .iter()
        .map(|id| super::normalize_card_id(id).to_string())
        .collect();
    CompiledArchetype {
        arch,
        core_norm,
        weights,
        total_weight,
        exclude_norm,
    }
}

/// 输出用：分数 / 置信度保留 3 位小数，保证 VM 序列化指纹稳定。
fn round3(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0
}

/// 当前生效的原型库文件来自哪里（WP-4A：界面如实写明来源，刷新后可撤销）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ArchetypeOrigin {
    /// 没有任何可用文件（库为空）。
    #[default]
    None,
    /// 随包 `data/archetypes.json`（人工策展）。
    Bundled,
    /// 用户目录里手工放的 `archetypes.json`。
    User,
    /// 用户目录里由应用内「刷新原型库」确认写入的文件（带 `_source` 标记）。
    Refreshed,
}

/// 原型的显示信息（WP-4A：战绩里只存 id，读取时按当前库解析名字）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchetypeLabel {
    pub name: String,
    pub klass: String,
}

/// 判定候选（WP-4A：[`ArchetypeDb::ranked_picks`] 的元素；分数 / 置信保留 3 位小数）。
#[derive(Debug, Clone, PartialEq)]
pub struct ArchetypePick {
    pub id: String,
    pub cloud_id: Option<i64>,
    pub matched_count: i64,
    pub score: f64,
    pub confidence: f64,
}

/// 过了全部门槛的一个候选（内部排序用，未取整）。
#[derive(Debug, Clone, Copy)]
struct RankedCandidate {
    idx: usize,
    matched_count: i64,
    score: f64,
    confidence: f64,
}

/// 对手原型库。
///
/// `Clone`（WP-4A）：离线回填要在 `matches` 锁里逐条判定，取一份副本进去，免得两把存储锁嵌套。
#[derive(Debug, Default, Clone)]
pub struct ArchetypeDb {
    list: Vec<Archetype>,
    compiled: Vec<CompiledArchetype>,
    /// 当前生效文件标注的补丁号（D12）。
    patch: Option<String>,
    /// 当前生效文件的来源（WP-4A）。
    origin: ArchetypeOrigin,
    /// 本机历史：原型 id → 该原型对手出过的牌（WP-4A / F1-09；换库时保留）。
    history: IndexMap<String, super::predict::ArchetypeHistory>,
    /// 历史索引对应的战绩版本号（`None` = 还没建过）。
    history_revision: Option<i64>,
}

impl ArchetypeDb {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    fn set_list(&mut self, list: Vec<Archetype>, patch: Option<String>) {
        self.compiled = list.iter().cloned().map(compile_archetype).collect();
        self.list = list;
        self.patch = patch;
    }

    /// 原型库标注的补丁号；未标注时 `None`。
    #[must_use]
    pub fn patch_tag(&self) -> Option<&str> {
        self.patch.as_deref()
    }

    /// 相对上游当前构筑补丁版本（如 `36.6`）是否已过期（D12）。
    #[must_use]
    pub fn is_stale(&self, upstream_patch: Option<&str>) -> bool {
        archetypes_stale(self.patch.as_deref(), upstream_patch)
    }

    /// 当前原型数。
    #[must_use]
    pub fn len(&self) -> usize {
        self.list.len()
    }

    /// 库是否为空。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    /// 全部原型（只读）。
    #[must_use]
    pub fn all(&self) -> &[Archetype] {
        &self.list
    }

    /// 按优先级加载：先用户目录后内置；空文件或只有半合法条目的高优先级文件不得遮蔽后续内置数据。
    ///
    /// `candidates` 是已读出的 JSON（读盘与大小闸门由调用方完成，便于离线测试）。
    pub fn load_from_values(&mut self, candidates: &[Value]) {
        let _ = self.load_from_values_indexed(candidates);
    }

    /// 同 [`Self::load_from_values`]，返回生效的是第几个候选（WP-4A：装配方据此标注来源）。
    ///
    /// 换库**不动**本机历史索引（id 不变的原型历史照用）。
    pub fn load_from_values_indexed(&mut self, candidates: &[Value]) -> Option<usize> {
        self.set_list(Vec::new(), None);
        for (i, raw) in candidates.iter().enumerate() {
            let Some(list) = raw.get("archetypes").and_then(Value::as_array) else {
                continue;
            };
            let valid: Vec<Archetype> = list
                .iter()
                .take(MAX_ARCHETYPES)
                .filter(|v| is_valid_archetype(v))
                .filter_map(|v| serde_json::from_value(v.clone()).ok())
                .collect();
            if valid.is_empty() {
                continue;
            }
            let patch = raw.get("patch").and_then(Value::as_str).map(str::to_owned);
            self.set_list(valid, patch);
            return Some(i);
        }
        None
    }

    /// 测试注入：不经文件直接设置原型列表（同样过校验）。
    pub fn load_from_array(&mut self, archetypes: Vec<Archetype>) {
        let valid: Vec<Archetype> = archetypes
            .into_iter()
            .take(MAX_ARCHETYPES)
            .filter(|a| {
                serde_json::to_value(a)
                    .as_ref()
                    .is_ok_and(is_valid_archetype)
            })
            .collect();
        self.set_list(valid, None);
    }

    /// 在已打牌中匹配原型（v3 带权评分 + 置信门槛）。见模块头的评分口径。
    #[must_use]
    pub fn match_archetype(
        &self,
        klass: Option<&str>,
        played_card_ids: &[String],
        lang: &str,
    ) -> Option<ArchetypeMatch> {
        let (played, candidates) = self.rank(klass, played_card_ids)?;
        let best_c = candidates[0];
        let ambiguous = candidates
            .get(1)
            .is_some_and(|runner| best_c.score - runner.score < AMBIGUOUS_SCORE_MARGIN);
        let best = &self.compiled[best_c.idx];
        let core = best
            .arch
            .core_cards
            .iter()
            .enumerate()
            .map(|(i, entry)| ArchetypeCoreCard {
                card_id: archetype_card_id(entry).to_string(),
                seen: played.contains(best.core_norm[i].as_str()),
            })
            .collect();
        Some(ArchetypeMatch {
            id: best.arch.id.clone(),
            cloud_id: best.arch.cloud_id,
            cloud_key: archetype_cloud_key(&best.arch),
            name: if lang == "zh" {
                best.arch.name.zh.clone()
            } else {
                best.arch.name.en.clone()
            },
            matched_count: best_c.matched_count,
            score: round3(best_c.score),
            confidence: round3(best_c.confidence),
            ambiguous,
            core: Some(core),
        })
    }

    /// 同职业里过了全部门槛的候选，按（分数，置信）降序（WP-4A：判定纯函数用它看并列）。
    ///
    /// 分数 / 置信保留 3 位小数；排序稳定（同分同置信保持数据文件顺序）。没有候选时为空。
    #[must_use]
    pub fn ranked_picks(
        &self,
        klass: Option<&str>,
        played_card_ids: &[String],
    ) -> Vec<ArchetypePick> {
        let Some((_, candidates)) = self.rank(klass, played_card_ids) else {
            return Vec::new();
        };
        candidates
            .into_iter()
            .map(|c| {
                let arch = &self.compiled[c.idx].arch;
                ArchetypePick {
                    id: arch.id.clone(),
                    cloud_id: arch.cloud_id,
                    matched_count: c.matched_count,
                    score: round3(c.score),
                    confidence: round3(c.confidence),
                }
            })
            .collect()
    }

    /// 评分（见模块头口径）：返回归一后的已打牌集合与排好序的候选；无职业 / 空库 / 无候选为 `None`。
    fn rank<'a>(
        &self,
        klass: Option<&str>,
        played_card_ids: &'a [String],
    ) -> Option<(IndexSet<&'a str>, Vec<RankedCandidate>)> {
        let klass = klass.filter(|k| !k.is_empty())?;
        if self.list.is_empty() {
            return None;
        }
        let played: IndexSet<&str> = played_card_ids
            .iter()
            .map(|id| super::normalize_card_id(id))
            .collect();
        let mut candidates: Vec<RankedCandidate> = Vec::new();
        for (idx, c) in self.compiled.iter().enumerate() {
            if c.arch.klass != klass {
                continue;
            }
            let mut matched_count = 0i64;
            let mut raw_score = 0.0;
            let mut max_hit_weight = 0.0f64;
            for (i, norm) in c.core_norm.iter().enumerate() {
                if !played.contains(norm.as_str()) {
                    continue;
                }
                let w = c.weights[i];
                matched_count += 1;
                raw_score += w;
                if w > max_hit_weight {
                    max_hit_weight = w;
                }
            }
            if matched_count < c.arch.min_matches {
                continue;
            }
            if matched_count == 1 && max_hit_weight < SINGLE_HIT_MIN_WEIGHT {
                continue;
            }
            // 负信号：只降 score，coverage 用原始命中
            let mut score = raw_score;
            for id in &c.exclude_norm {
                if played.contains(id.as_str()) {
                    score *= EXCLUDE_SCORE_PENALTY;
                }
            }
            let evidence = (score / EVIDENCE_FULL_SCORE).min(1.0);
            let coverage = if c.total_weight > 0.0 {
                raw_score / c.total_weight
            } else {
                0.0
            };
            let sample = (played.len() as f64 / SAMPLE_FULL_PLAYED).min(1.0);
            let confidence = evidence * (0.6 + 0.4 * coverage) * (0.8 + 0.2 * sample);
            if confidence < ARCHETYPE_CONFIDENCE_GATE {
                continue;
            }
            candidates.push(RankedCandidate {
                idx,
                matched_count,
                score,
                confidence,
            });
        }
        if candidates.is_empty() {
            return None;
        }
        // 稳定排序：同分同置信时保持数据文件顺序
        candidates.sort_by(|a, b| {
            b.score
                .partial_cmp(&a.score)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(
                    b.confidence
                        .partial_cmp(&a.confidence)
                        .unwrap_or(std::cmp::Ordering::Equal),
                )
        });
        Some((played, candidates))
    }

    /* ─────────────── WP-4A：来源、显示信息、本机历史与逐张推测 ─────────────── */

    /// 当前生效文件的来源。
    #[must_use]
    pub fn origin(&self) -> ArchetypeOrigin {
        self.origin
    }

    /// 由装配方（知道每个候选文件是哪来的）标注来源。
    pub fn set_origin(&mut self, origin: ArchetypeOrigin) {
        self.origin = origin;
    }

    /// 按 id 取原型定义。
    #[must_use]
    pub fn by_id(&self, id: &str) -> Option<&Archetype> {
        self.list.iter().find(|a| a.id == id)
    }

    /// 按 id 取显示信息（`lang == "zh"` 取中文名，其余取英文名）。
    #[must_use]
    pub fn label_of(&self, id: &str, lang: &str) -> Option<ArchetypeLabel> {
        let a = self.by_id(id)?;
        Some(ArchetypeLabel {
            name: if lang == "zh" {
                a.name.zh.clone()
            } else {
                a.name.en.clone()
            },
            klass: a.klass.clone(),
        })
    }

    /// 换本机历史索引（见 [`super::predict::build_archetype_history`]）。
    pub fn set_history(
        &mut self,
        history: IndexMap<String, super::predict::ArchetypeHistory>,
        revision: i64,
    ) {
        self.history = history;
        self.history_revision = Some(revision);
    }

    /// 历史索引建于哪个战绩版本号（`None` = 还没建过）。
    #[must_use]
    pub fn history_revision(&self) -> Option<i64> {
        self.history_revision
    }

    /// 某原型的本机历史。
    #[must_use]
    pub fn history_of(&self, id: &str) -> Option<&super::predict::ArchetypeHistory> {
        self.history.get(id)
    }

    /// 逐张推测（F1-09）：该原型核心牌 ∪ 本机历史里该原型对手出过的牌，按出现频率给概率。
    ///
    /// 口径见 [`super::predict::predict_archetype_cards`]；`id` 不在库里返回 `None`。
    #[must_use]
    pub fn predict_cards(
        &self,
        id: &str,
        played_card_ids: &[String],
    ) -> Option<super::predict::ArchetypePrediction> {
        let c = self.compiled.iter().find(|c| c.arch.id == id)?;
        let core: Vec<super::predict::CoreCardRef> = c
            .arch
            .core_cards
            .iter()
            .enumerate()
            .map(|(i, entry)| super::predict::CoreCardRef {
                card_id: archetype_card_id(entry).to_string(),
                norm: c.core_norm[i].clone(),
                weight: c.weights[i],
            })
            .collect();
        let played: IndexSet<String> = played_card_ids
            .iter()
            .map(|id| super::normalize_card_id(id).to_string())
            .collect();
        Some(super::predict::predict_archetype_cards(
            &core,
            self.history.get(id),
            &played,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn arch(id: &str, klass: &str, cards: Value, min_matches: i64) -> Value {
        json!({
            "id": id,
            "klass": klass,
            "name": { "zh": format!("中-{id}"), "en": format!("en-{id}") },
            "coreCards": cards,
            "minMatches": min_matches
        })
    }

    fn db_with(list: Vec<Value>) -> ArchetypeDb {
        let mut db = ArchetypeDb::new();
        db.load_from_values(&[json!({ "patch": "36.2", "archetypes": list })]);
        db
    }

    /// IR-G3-01：命中结果带云端胜率表的键，与界面语言无关——标了 `cloudName` 用它、空串 = 云端没有对应、
    /// 没标按英文名 slug 化；`cloudName` 不是字符串时宽松当缺省，不丢整条。
    #[test]
    fn match_carries_cloud_key_independent_of_language() {
        let mut a = arch("a", "MAGE", json!(["A1", "A2"]), 2);
        a["cloudName"] = json!("xl-rafaamlock");
        let mut b = arch("b", "HUNTER", json!(["B1", "B2"]), 2);
        b["cloudName"] = json!("");
        let c = arch("c", "ROGUE", json!(["C1", "C2"]), 2);
        let mut d = arch("d", "PRIEST", json!(["D1", "D2"]), 2);
        d["cloudName"] = json!(42);
        let db = db_with(vec![a, b, c, d]);
        assert_eq!(db.len(), 4, "cloudName 不是字符串也不丢整条");
        let hit = |klass: &str, cards: [&str; 2]| {
            db.match_archetype(Some(klass), &cards.map(String::from), "zh")
                .expect("命中")
        };
        let mage = hit("MAGE", ["A1", "A2"]);
        assert_eq!(mage.name, "中-a", "显示名跟界面语言");
        assert_eq!(
            mage.cloud_key.as_deref(),
            Some("xl-rafaamlock"),
            "查表键不跟"
        );
        assert_eq!(hit("HUNTER", ["B1", "B2"]).cloud_key, None);
        assert_eq!(
            hit("ROGUE", ["C1", "C2"]).cloud_key.as_deref(),
            Some("en-c")
        );
        assert_eq!(
            hit("PRIEST", ["D1", "D2"]).cloud_key.as_deref(),
            Some("en-d")
        );

        let named = |en: &str, cloud: Option<&str>| Archetype {
            id: "x".into(),
            klass: "MAGE".into(),
            name: ArchetypeName {
                zh: "某".into(),
                en: en.into(),
            },
            core_cards: vec![ArchetypeCardEntry::Id("X1".into())],
            min_matches: 1,
            exclude_cards: None,
            cloud_id: None,
            cloud_name: cloud.map(str::to_owned),
        };
        assert_eq!(
            archetype_cloud_key(&named("Quest  Hunter", None)).as_deref(),
            Some("quest-hunter"),
            "空白折叠成一个连字符"
        );
        assert_eq!(archetype_cloud_key(&named("Quest Hunter", Some(""))), None);
    }

    #[test]
    fn patch_number_parses_versions_not_build_ids() {
        assert_eq!(archetype_patch_number(Some("36")), Some(3600));
        assert_eq!(archetype_patch_number(Some("36.2")), Some(3602));
        assert_eq!(archetype_patch_number(Some("36.4.2")), Some(3604));
        assert_eq!(archetype_patch_number(Some(" 36.6 ")), Some(3606));
        assert_eq!(
            archetype_patch_number(Some("251952")),
            None,
            "构建号不是版本号"
        );
        assert_eq!(archetype_patch_number(None), None);
    }

    #[test]
    fn stale_only_on_major_bump() {
        assert!(!archetypes_stale(Some("36.2"), Some("36.6")));
        assert!(archetypes_stale(Some("36.2"), Some("37.0")));
        assert!(
            !archetypes_stale(Some("36.2"), Some("251952")),
            "构建号不下结论"
        );
        assert!(!archetypes_stale(None, Some("37.0")));
    }

    #[test]
    fn loader_skips_empty_and_invalid_files() {
        let mut db = ArchetypeDb::new();
        db.load_from_values(&[
            json!({ "archetypes": [] }),
            json!({ "archetypes": [{ "id": "bad" }] }),
            json!({ "patch": "36.2", "archetypes": [
                arch("ok", "MAGE", json!(["A", "B"]), 2)
            ] }),
        ]);
        assert_eq!(db.len(), 1);
        assert_eq!(db.patch_tag(), Some("36.2"));
    }

    #[test]
    fn loader_accepts_v2_and_v3_core_cards() {
        let db = db_with(vec![arch(
            "mix",
            "MAGE",
            json!(["A", { "id": "B", "weight": 3 }, { "id": "C" }]),
            2,
        )]);
        assert_eq!(db.len(), 1);
        let entries = &db.all()[0].core_cards;
        assert_eq!(archetype_card_weight(&entries[0]), 1.0);
        assert_eq!(archetype_card_weight(&entries[1]), 3.0);
        assert_eq!(archetype_card_weight(&entries[2]), 1.0);
    }

    #[test]
    fn validation_rejects_out_of_range_weight_and_min_matches() {
        assert!(!is_valid_archetype(&arch(
            "w",
            "MAGE",
            json!([{ "id": "A", "weight": 0 }]),
            1
        )));
        assert!(!is_valid_archetype(&arch(
            "w",
            "MAGE",
            json!([{ "id": "A", "weight": 11 }]),
            1
        )));
        assert!(
            !is_valid_archetype(&arch("m", "MAGE", json!(["A"]), 2)),
            "minMatches > 核心数"
        );
        assert!(!is_valid_archetype(&arch("m", "MAGE", json!([]), 1)));
        assert!(!is_valid_archetype(&json!({ "id": "x" })));
    }

    #[test]
    fn name_length_counts_utf16_units_like_ts() {
        // CR-41：TS 按 UTF-16 码元计长；67 个汉字 = 67 码元（UTF-8 却是 201 字节）
        let mut long = arch("zh", "MAGE", json!(["A"]), 1);
        long["name"]["zh"] = json!("术".repeat(67));
        assert!(is_valid_archetype(&long), "67 个汉字没超 200 上限");
        long["name"]["zh"] = json!("术".repeat(201));
        assert!(!is_valid_archetype(&long), "201 码元超限");
        // 增补平面字符在 UTF-16 里占 2 码元
        long["name"]["zh"] = json!("😀".repeat(100));
        assert!(is_valid_archetype(&long), "100 个 emoji = 200 码元");
        long["name"]["zh"] = json!("😀".repeat(101));
        assert!(!is_valid_archetype(&long));
    }

    #[test]
    fn single_regular_card_does_not_conclude() {
        let db = db_with(vec![arch("face", "HUNTER", json!(["A", "B", "C"]), 1)]);
        assert!(
            db.match_archetype(Some("HUNTER"), &["A".into()], "zh")
                .is_none(),
            "P1-10：单张普通核心卡不得下结论"
        );
        let two = db
            .match_archetype(Some("HUNTER"), &["A".into(), "B".into()], "zh")
            .expect("两张应命中");
        assert_eq!(two.matched_count, 2);
        assert!(two.confidence >= ARCHETYPE_CONFIDENCE_GATE);
    }

    #[test]
    fn quest_card_weight3_concludes_alone() {
        let db = db_with(vec![arch(
            "quest",
            "HUNTER",
            json!([{ "id": "QUEST", "weight": 3 }]),
            1,
        )]);
        let hit = db
            .match_archetype(Some("HUNTER"), &["QUEST".into()], "zh")
            .expect("任务卡单卡应立即判定");
        assert_eq!(hit.matched_count, 1);
        assert!(hit.confidence >= ARCHETYPE_CONFIDENCE_GATE);
    }

    #[test]
    fn exclude_cards_suppress_sibling_archetype() {
        let mut face = arch("face", "HUNTER", json!(["A", "B", "C"]), 2);
        face["excludeCards"] = json!(["QUEST"]);
        let quest = arch(
            "quest",
            "HUNTER",
            json!([{ "id": "QUEST", "weight": 3 }]),
            1,
        );
        let db = db_with(vec![face, quest]);
        let played = vec!["A".to_string(), "B".into(), "C".into(), "QUEST".into()];
        let hit = db
            .match_archetype(Some("HUNTER"), &played, "zh")
            .expect("应命中");
        assert_eq!(hit.name, "中-quest", "负信号把兄弟原型压到门槛之下");
        assert!(!hit.ambiguous);
    }

    #[test]
    fn core_prefix_normalization_applies_both_ways() {
        let db = db_with(vec![arch("core", "HUNTER", json!(["CORE_A", "B"]), 2)]);
        let hit = db
            .match_archetype(Some("HUNTER"), &["A".into(), "CORE_B".into()], "en")
            .expect("CORE_ 归一后应命中");
        assert_eq!(hit.name, "en-core");
        assert_eq!(hit.matched_count, 2);
        assert!(hit.core.as_ref().expect("core").iter().all(|c| c.seen));
    }

    #[test]
    fn ambiguity_flag_when_scores_are_close() {
        let db = db_with(vec![
            arch("a", "MAGE", json!(["X", "Y"]), 2),
            arch("b", "MAGE", json!(["X", "Y", "Z"]), 2),
        ]);
        let hit = db
            .match_archetype(Some("MAGE"), &["X".into(), "Y".into()], "zh")
            .expect("应命中");
        assert!(hit.ambiguous, "同分必须标歧义");
        assert_eq!(hit.name, "中-a", "同分保持数据文件顺序");
    }

    #[test]
    fn no_class_or_empty_db_returns_none() {
        let db = db_with(vec![arch("a", "MAGE", json!(["X", "Y"]), 2)]);
        assert!(db
            .match_archetype(None, &["X".into(), "Y".into()], "zh")
            .is_none());
        assert!(db.match_archetype(Some(""), &["X".into()], "zh").is_none());
        assert!(db
            .match_archetype(Some("PRIEST"), &["X".into(), "Y".into()], "zh")
            .is_none());
        assert!(ArchetypeDb::new()
            .match_archetype(Some("MAGE"), &["X".into()], "zh")
            .is_none());
    }

    #[test]
    fn scores_are_rounded_to_three_decimals() {
        let db = db_with(vec![arch(
            "r",
            "MAGE",
            json!(["A", "B", "C", "D", "E", "F", "G"]),
            2,
        )]);
        let hit = db
            .match_archetype(Some("MAGE"), &["A".into(), "B".into(), "C".into()], "zh")
            .expect("应命中");
        assert_eq!(hit.score, round3(hit.score));
        assert_eq!(hit.confidence, round3(hit.confidence));
    }

    #[test]
    fn disk_shape_round_trips() {
        let text = r#"{"id":"a","klass":"MAGE","name":{"zh":"中","en":"en"},"coreCards":["A",{"id":"B","weight":3.0}],"minMatches":2,"excludeCards":["X"]}"#;
        let a: Archetype = serde_json::from_str(text).expect("parse");
        assert_eq!(serde_json::to_string(&a).expect("serialize"), text);
    }

    /// WP-4A：`cloudId` 随条目读进来、原样写回；畸形值只丢这一项，不丢整条原型。
    #[test]
    fn cloud_id_is_read_leniently() {
        let text = r#"{"id":"a","klass":"MAGE","name":{"zh":"中","en":"en"},"coreCards":["A","B"],"minMatches":2,"cloudId":42204}"#;
        let a: Archetype = serde_json::from_str(text).expect("parse");
        assert_eq!(a.cloud_id, Some(42204));
        assert_eq!(serde_json::to_string(&a).expect("serialize"), text);
        let mut v: Value = serde_json::from_str(text).expect("json");
        v["cloudId"] = json!(42204.0);
        let a: Archetype = serde_json::from_value(v.clone()).expect("整值浮点");
        assert_eq!(a.cloud_id, Some(42204));
        v["cloudId"] = json!("x");
        let a: Archetype = serde_json::from_value(v.clone()).expect("字符串不算");
        assert_eq!(a.cloud_id, None);
        v["cloudId"] = json!(1.5);
        let a: Archetype = serde_json::from_value(v).expect("非整值不算");
        assert_eq!(a.cloud_id, None);
        let db = db_with(vec![{
            let mut x = arch("a", "MAGE", json!(["A", "B"]), 2);
            x["cloudId"] = json!("bad");
            x
        }]);
        assert_eq!(db.len(), 1, "cloudId 畸形不得丢掉整条原型");
    }

    /// WP-4A：命中结果带条目 id 与 cloudId（战绩按 id 存）。
    #[test]
    fn match_carries_id_and_cloud_id() {
        let mut a = arch("mage-x", "MAGE", json!(["A", "B"]), 2);
        a["cloudId"] = json!(7);
        let db = db_with(vec![a]);
        let hit = db
            .match_archetype(Some("MAGE"), &["A".into(), "B".into()], "zh")
            .expect("应命中");
        assert_eq!(hit.id, "mage-x");
        assert_eq!(hit.cloud_id, Some(7));
        let label = db.label_of("mage-x", "en").expect("label");
        assert_eq!(label.name, "en-mage-x");
        assert_eq!(label.klass, "MAGE");
        assert!(db.label_of("nope", "zh").is_none());
    }

    /// WP-4A：候选排名与 `match_archetype` 同口径（榜首一致、同分保持文件顺序）。
    #[test]
    fn ranked_picks_agree_with_match() {
        let db = db_with(vec![
            arch("a", "MAGE", json!(["X", "Y"]), 2),
            arch("b", "MAGE", json!(["X", "Y", "Z"]), 2),
            arch("c", "PRIEST", json!(["X", "Y"]), 2),
        ]);
        let played = vec!["X".to_string(), "Y".into()];
        let picks = db.ranked_picks(Some("MAGE"), &played);
        assert_eq!(
            picks.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(),
            vec!["a", "b"],
            "只收同职业；同分按文件顺序"
        );
        let hit = db
            .match_archetype(Some("MAGE"), &played, "zh")
            .expect("hit");
        assert_eq!(hit.id, picks[0].id);
        assert_eq!(hit.score, picks[0].score);
        assert!(db.ranked_picks(None, &played).is_empty());
        assert!(db.ranked_picks(Some("MAGE"), &[]).is_empty());
    }

    /// WP-4A：换库不丢本机历史；返回生效候选的下标。
    #[test]
    fn reload_keeps_history_and_reports_index() {
        let mut db = ArchetypeDb::new();
        let mut hist = IndexMap::new();
        hist.insert(
            "ok".to_string(),
            super::super::predict::ArchetypeHistory {
                games: 3,
                ..Default::default()
            },
        );
        db.set_history(hist, 9);
        let idx = db.load_from_values_indexed(&[
            json!({ "archetypes": [] }),
            json!({ "archetypes": [arch("ok", "MAGE", json!(["A", "B"]), 2)] }),
        ]);
        assert_eq!(idx, Some(1));
        assert_eq!(db.history_revision(), Some(9));
        assert_eq!(db.history_of("ok").map(|h| h.games), Some(3));
        assert_eq!(db.load_from_values_indexed(&[json!({})]), None);
        assert!(db.is_empty());
        assert_eq!(db.history_revision(), Some(9), "空库也不清历史");
    }
}
