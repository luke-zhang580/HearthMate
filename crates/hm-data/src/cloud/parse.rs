//! Firestone 云统计的**纯**解析、切片选择与展示辅助。不含网络 / 磁盘。
//!
//! 金标：`fixtures/golden/cloud/<endpoint>/{input.json,parsed.json}` 七组由
//! `crates/hm-golden/tests/cloud_parse.rs` 逐条对拍。
//!
//! # 数字口径
//!
//! 数值一律使用 `f64`（含样本量）：上游偶尔会给小数分母，
//! 强行 `i64` 会丢失这一信息。金标比对按 `hm_golden::json_eq_canonical`，
//! `150` 与 `150.0` 视为相等。

use crate::cards::{
    card_id_lookup_keys, core_printing_spellings, mixed_case_core_alias, strip_set_prefix,
};
use crate::meta::MetaCardStats;
use indexmap::IndexMap;
use regex::Regex;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;
use std::sync::LazyLock;

/// 云缓存 TTL：12 小时。
pub const CLOUD_CACHE_TTL_MS: i64 = 12 * 60 * 60 * 1000;
/// 全失败或部分切片缺失时的短退避基数。
pub const CLOUD_STATS_RETRY_MS: i64 = 60_000;
/// 连续失败指数退避上限。
pub const CLOUD_RETRY_MAX_MS: i64 = 30 * 60 * 1000;
/// 卡组变化立刻作废旧切片；仅合并新请求。
pub const CLOUD_DECK_REFRESH_MS: i64 = 500;
/// 竞技场「表 / 参考榜」最低分母（Firestone 图鉴页 `MIN_STATS_THRESHOLD`）。
pub const ARENA_MIN_WR_SAMPLE: f64 = 100.0;
/// Firestone overlay：`inStartingDeck` 少于 1000 标 low-data。
pub const ARENA_OVERLAY_LOW_DATA: f64 = 1000.0;
/// 构筑单卡指标可作为确定性建议展示的最低分母。
pub const CONSTRUCTED_MIN_CARD_SAMPLE: f64 = 30.0;
/// 构筑聚合至少覆盖 75% 的目标原型才允许替换旧聚合缓存。
pub const CONSTRUCTED_MIN_DETAIL_COVERAGE: f64 = 0.75;
/// 构筑云表只有标准 / 狂野两张。
pub const CONSTRUCTED_FORMAT: &str = "standard";
/// 竞技场云统计除 `global` 以外的职业 context：Firestone 职业分表的文件名（全小写），即端点路径里 `{context}`
/// 的合法取值（[`normalize_arena_stat_context`]），也是职业码换算出的键（`arena_pick_score::arena_class_context`）。
pub const ARENA_CLASS_CONTEXTS: [&str; 11] = [
    "deathknight",
    "demonhunter",
    "druid",
    "hunter",
    "mage",
    "paladin",
    "priest",
    "rogue",
    "shaman",
    "warlock",
    "warrior",
];
/// 跨原型聚合只看热门 12。
const CONSTRUCTED_HOT_ARCHETYPE_LIMIT: usize = 12;
/// 当前卡组职业再补若干原型。
const CONSTRUCTED_CLASS_ARCHETYPE_LIMIT: usize = 8;

/// 失败重试间隔：`base × 2^failCount`，封顶 30 分钟（[`crate::backoff::doubling_ms`]）。
///
/// `fail_count=0` 即首次重试，仍用基础间隔；成功刷新后调用方须归零。
#[must_use]
pub fn cloud_retry_backoff_ms(fail_count: i64, base_ms: i64, max_ms: i64) -> i64 {
    let base = if base_ms > 0 {
        base_ms
    } else {
        CLOUD_STATS_RETRY_MS
    };
    let cap = if max_ms > 0 {
        max_ms
    } else {
        CLOUD_RETRY_MAX_MS
    };
    // 这里的计数从 0 起（首次重试为 0），共用实现的失败次数从 1 起
    let failures = u32::try_from(fail_count.max(0))
        .unwrap_or(u32::MAX)
        .saturating_add(1);
    let delay = crate::backoff::doubling_ms(base.unsigned_abs(), failures, cap.unsigned_abs());
    i64::try_from(delay).unwrap_or(cap)
}

/// 启动首刷延迟：有磁盘缓存则等到 TTL 到期。
///
/// 无缓存 / 年龄非法 / 已过期 → 0（立即预热）。
#[must_use]
pub fn cloud_startup_delay_ms(cache_age_ms: Option<i64>, ttl_ms: i64) -> i64 {
    let ttl = if ttl_ms >= 0 {
        ttl_ms
    } else {
        CLOUD_CACHE_TTL_MS
    };
    match cache_age_ms {
        Some(age) if age >= 0 => (ttl - age).max(0),
        _ => 0,
    }
}

/* ═════════════════════════ 缓存信封 ═════════════════════════ */

/// 磁盘缓存信封。
///
/// **磁盘格式**：`{"fetchedAt":<number>,"data":<payload>}`——`fetchedAt` 固定写在最前，
/// 服务层据此只读文件头 64 字节就能拿到时间戳（见 [`super::service`]）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CacheEnvelope<T> {
    #[serde(
        rename = "fetchedAt",
        serialize_with = "crate::cards::serialize_f64_compact"
    )]
    pub fetched_at: f64,
    pub data: T,
}

/// 包裹磁盘缓存。
#[must_use]
pub fn wrap_cache<T>(data: T, fetched_at: f64) -> CacheEnvelope<T> {
    CacheEnvelope { fetched_at, data }
}

/// 缓存是否仍在 TTL 内。
#[must_use]
pub fn is_cache_fresh(fetched_at: f64, now: f64, ttl_ms: f64) -> bool {
    fetched_at.is_finite()
        && now.is_finite()
        && ttl_ms.is_finite()
        && ttl_ms >= 0.0
        && fetched_at <= now
        && now - fetched_at < ttl_ms
}

/* ═════════════════════════ 小工具 ═════════════════════════ */

/// 必须是有限数且 ≥ 0，否则 `None`。
fn finite_non_negative(v: Option<&Value>) -> Option<f64> {
    v?.as_f64().filter(|n| n.is_finite() && *n >= 0.0)
}

/// placement 百分比：必须是有限数且落在 0–100。
fn placement_pct(v: Option<&Value>) -> Option<f64> {
    v?.as_f64()
        .filter(|n| n.is_finite() && (0.0..=100.0).contains(n))
}

fn clamp_pct_sum(sum: f64) -> f64 {
    if sum.is_finite() {
        sum.clamp(0.0, 100.0)
    } else {
        0.0
    }
}

/* ═════════════════════════ 战棋英雄 ═════════════════════════ */

/// 战棋英雄环境统计。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BgHeroCloudStat {
    pub avg_place: f64,
    /// 缺 `placementDistribution` 或无有效 `rank ≤ 4` 项时不设，
    /// 避免 UI 把 0 当成「前四率 0%」。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub top4: Option<f64>,
    /// 缺 `placementDistribution` 或无有效 `rank === 1` 项时不设。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub top1: Option<f64>,
    pub n: f64,
}

/// 战棋英雄 JSON → Map。
#[must_use]
pub fn parse_bg_hero_stats(json: &Value) -> IndexMap<String, BgHeroCloudStat> {
    let mut out = IndexMap::new();
    let Some(heroes) = json.get("heroStats").and_then(Value::as_array) else {
        return out;
    };
    for h in heroes {
        if !h.is_object() {
            continue;
        }
        let id = h.get("heroCardId").and_then(Value::as_str).unwrap_or("");
        if id.is_empty() {
            continue;
        }
        // dataPoints 放行 NaN 会把「样本未知」渲染成 NaN 场
        let n = finite_non_negative(h.get("dataPoints")).unwrap_or(0.0);
        let Some(avg_place) = h.get("averagePosition").and_then(Value::as_f64) else {
            continue;
        };
        if !avg_place.is_finite() {
            continue;
        }
        let mut top1_sum = 0.0;
        let mut top4_sum = 0.0;
        let mut has_top1 = false;
        let mut has_top4 = false;
        if let Some(dist) = h.get("placementDistribution").and_then(Value::as_array) {
            for p in dist {
                if !p.is_object() {
                    continue;
                }
                let Some(rank) = p
                    .get("rank")
                    .and_then(Value::as_f64)
                    .filter(|r| r.is_finite())
                else {
                    continue;
                };
                let Some(pct) = placement_pct(p.get("percentage")) else {
                    continue;
                };
                if (rank - 1.0).abs() < f64::EPSILON {
                    top1_sum += pct;
                    has_top1 = true;
                }
                if rank <= 4.0 {
                    top4_sum += pct;
                    has_top4 = true;
                }
            }
        }
        out.insert(
            id.to_string(),
            BgHeroCloudStat {
                avg_place,
                top1: has_top1.then(|| clamp_pct_sum(top1_sum)),
                top4: has_top4.then(|| clamp_pct_sum(top4_sum)),
                n,
            },
        );
    }
    out
}

/// 端点校验器：浅层结构 + 「至少一条可用行」短路扫描。
#[must_use]
pub fn is_valid_bg_hero_payload(json: &Value) -> bool {
    let Some(heroes) = json.get("heroStats").and_then(Value::as_array) else {
        return false;
    };
    heroes.iter().any(|h| {
        let n = finite_non_negative(h.get("dataPoints"));
        h.get("heroCardId")
            .and_then(Value::as_str)
            .is_some_and(|s| !s.is_empty())
            && h.get("averagePosition")
                .and_then(Value::as_f64)
                .is_some_and(f64::is_finite)
            && n.is_some_and(|n| n > 0.0)
    })
}

/* ═════════════════════════ 竞技场卡牌 ═════════════════════════ */

/// 竞技场卡牌环境统计（比率已换算为 0–100）。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArenaCardCloudStat {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub drawn_wr: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub drawn_n: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deck_wr: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deck_n: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub played_wr: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub played_n: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub in_starting_deck: Option<f64>,
    /// Firestone：0 胜档 `picked/offered`。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pick_rate: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub offered_n: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub picked_n: Option<f64>,
    /// 选定高胜档的 `picked/offered`。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pick_rate_high_wins: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub offered_high_n: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub high_win_threshold: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mulligan: Option<ArenaMulliganRates>,
    #[serde(default, skip_serializing_if = "IndexMap::is_empty")]
    pub mulligan_matchups: IndexMap<String, ArenaMulliganRates>,
}

/// Opening-hand observations from the Arena performance endpoint.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ArenaMulliganRates {
    pub keep_pct: f64,
    pub offered_n: f64,
    pub opening_wr: Option<f64>,
    pub opening_n: Option<f64>,
}

fn arena_stat_ratio(s: &Value, n_key: &str, w_key: &str) -> (Option<f64>, Option<f64>) {
    let n = finite_non_negative(s.get(n_key)).filter(|n| *n > 0.0);
    let wins = finite_non_negative(s.get(w_key));
    match (n, wins) {
        (Some(n), Some(w)) if w <= n => (Some(n), Some(100.0 * w / n)),
        (Some(n), _) => (Some(n), None),
        _ => (None, None),
    }
}

fn arena_mulligan_rates(s: &Value) -> Option<ArenaMulliganRates> {
    let (offered_n, keep_pct) = arena_stat_ratio(s, "drawnBeforeMulligan", "keptInMulligan");
    let (opening_n, opening_wr) =
        arena_stat_ratio(s, "inHandAfterMulligan", "inHandAfterMulliganThenWin");
    Some(ArenaMulliganRates {
        keep_pct: keep_pct?,
        offered_n: offered_n?,
        opening_wr,
        opening_n: opening_wr.and(opening_n),
    })
}

#[derive(Debug, Default)]
struct DraftSample {
    offered_n: f64,
    picked_n: Option<f64>,
    pick_rate: Option<f64>,
    offered_high_n: Option<f64>,
    high_win_threshold: Option<i64>,
    pick_rate_high_wins: Option<f64>,
}

impl DraftSample {
    fn apply_to(&self, stat: &mut ArenaCardCloudStat) {
        stat.offered_n = Some(self.offered_n);
        stat.picked_n = self.picked_n;
        stat.pick_rate = self.pick_rate;
        stat.offered_high_n = self.offered_high_n;
        stat.high_win_threshold = self.high_win_threshold;
        stat.pick_rate_high_wins = self.pick_rate_high_wins;
    }
}

#[derive(Deserialize)]
struct ArenaReprintsFile {
    pairs: Vec<[String; 2]>,
}

/// 经核实的竞技场重印版本对照表（见 `crates/hm-data/data/arena-reprints.json`）。
static ARENA_REPRINTS: LazyLock<IndexMap<String, String>> = LazyLock::new(|| {
    match serde_json::from_str::<ArenaReprintsFile>(include_str!("../../data/arena-reprints.json"))
    {
        Ok(file) => file.pairs.into_iter().map(|[a, b]| (a, b)).collect(),
        Err(err) => {
            tracing::error!(%err, "failed to parse bundled arena-reprints.json");
            IndexMap::new()
        }
    }
});

/// 竞技场统计优先用精确卡号，再按 `arena-reprints.json` 查经核实的重印对照与 `Core_` 混写别名。
#[must_use]
pub fn arena_stat_id_keys(card_id: &str) -> Vec<String> {
    let id = card_id.trim();
    if id.is_empty() {
        return Vec::new();
    }
    let counterpart = ARENA_REPRINTS.get(strip_set_prefix(id)).map(String::as_str);
    let mut keys = Vec::new();
    for version in std::iter::once(id).chain(counterpart) {
        let spellings = core_printing_spellings(version).into_iter().flatten();
        for key in std::iter::once(version.to_owned())
            .chain(spellings)
            .chain(card_id_lookup_keys(version))
            .chain(mixed_case_core_alias(version))
        {
            if !keys.contains(&key) {
                keys.push(key);
            }
        }
    }
    keys
}

fn bucket<'a>(buckets: Option<&'a Value>, key: &str) -> Option<&'a Value> {
    buckets?.get(key)
}

/// 竞技场卡牌 JSON → Map。
///
/// `drawnWr` / `deckWr` / `playedWr` 来自 match stats；`pickRate` 来自 draft。
/// 输出为 0–100 百分比，并保留每个比率的真实分母。
#[must_use]
pub fn parse_arena_card_stats(
    match_json: &Value,
    draft_json: Option<&Value>,
) -> IndexMap<String, ArenaCardCloudStat> {
    let mut out = IndexMap::new();
    let stats = match_json
        .get("stats")
        .and_then(Value::as_array)
        .into_iter()
        .flatten();

    let mut draft_samples: IndexMap<&str, DraftSample> = IndexMap::new();
    if let Some(dstats) = draft_json
        .and_then(|d| d.get("stats"))
        .and_then(Value::as_array)
    {
        for d in dstats {
            let Some(card_id) = d
                .get("cardId")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
            else {
                continue;
            };
            let buckets = d.get("statsByWins");
            let zero = bucket(buckets, "0");
            let Some(offered_n) =
                finite_non_negative(zero.and_then(|z| z.get("offered"))).filter(|n| *n > 0.0)
            else {
                continue;
            };
            let picked_n = finite_non_negative(zero.and_then(|z| z.get("picked")));
            let mut sample = DraftSample {
                offered_n,
                ..DraftSample::default()
            };
            if let Some(picked) = picked_n.filter(|p| *p <= offered_n) {
                sample.picked_n = Some(picked);
                sample.pick_rate = Some(100.0 * picked / offered_n);
            }
            // 优先采用 6 胜参考桶；普通竞技场另发布 4 胜桶（旧响应为 3 胜），地下竞技场可包含 8 胜桶。
            for (wins, key) in [(6, "6"), (4, "4"), (3, "3"), (8, "8")] {
                let Some(high) = bucket(buckets, key) else {
                    continue;
                };
                let (offered, rate) = arena_stat_ratio(high, "offered", "picked");
                if let Some(rate) = rate {
                    sample.offered_high_n = offered;
                    sample.pick_rate_high_wins = Some(rate);
                    sample.high_win_threshold = Some(wins);
                    break;
                }
            }
            draft_samples.entry(card_id).or_insert(sample);
        }
    }
    // Index exact rows first so an earlier reprint cannot claim a later
    // exact row's key and its sample counts.
    let mut draft_lookup: IndexMap<String, &DraftSample> = draft_samples
        .iter()
        .map(|(&id, sample)| (id.to_owned(), sample))
        .collect();
    for (&id, sample) in &draft_samples {
        for key in card_id_lookup_keys(id) {
            draft_lookup.entry(key).or_insert(sample);
        }
    }

    for row in stats {
        let Some(card_id) = row
            .get("cardId")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        let Some(s) = row.get("stats").filter(|v| v.is_object()) else {
            continue;
        };
        let mut entry = ArenaCardCloudStat::default();
        let ratio = |n_key, w_key| arena_stat_ratio(s, n_key, w_key);
        (entry.drawn_n, entry.drawn_wr) = ratio("drawn", "drawnThenWin");
        (entry.deck_n, entry.deck_wr) = ratio("decksWithCard", "decksWithCardThenWin");
        (entry.played_n, entry.played_wr) = ratio("played", "playedThenWin");
        entry.in_starting_deck = finite_non_negative(s.get("inStartingDeck")).filter(|n| *n > 0.0);
        entry.mulligan = arena_mulligan_rates(s);
        if let Some(matchups) = row.get("matchups").and_then(Value::as_array) {
            entry.mulligan_matchups = matchups
                .iter()
                .filter_map(|row| {
                    let class = row.get("opponentClass")?.as_str()?.to_ascii_lowercase();
                    let rates = arena_mulligan_rates(row.get("stats")?)?;
                    Some((class, rates))
                })
                .collect();
        }
        if let Some(draft) = arena_stat_id_keys(card_id)
            .iter()
            .find_map(|key| draft_lookup.get(key))
        {
            draft.apply_to(&mut entry);
        }
        if entry.drawn_n.is_none()
            && entry.deck_n.is_none()
            && entry.played_n.is_none()
            && entry.offered_n.is_none()
            && entry.mulligan.is_none()
            && entry.mulligan_matchups.is_empty()
        {
            continue;
        }
        out.insert(card_id.to_string(), entry);
    }
    // Keep draft rows even without a performance row. Preserve any performance
    // already available through the same verified card-version lookup.
    let draft_only: Vec<_> = draft_samples
        .iter()
        .filter(|(id, _)| !out.contains_key(**id))
        .filter_map(|(&id, draft)| {
            let counterpart = arena_stat_id_keys(id).iter().find_map(|key| out.get(key));
            let mut entry = counterpart.cloned().unwrap_or_default();
            draft.apply_to(&mut entry);
            (counterpart != Some(&entry)).then(|| (id.to_owned(), entry))
        })
        .collect();
    out.extend(draft_only);
    out
}

/// 竞技场 match 端点校验器。
#[must_use]
pub fn is_valid_arena_match_payload(json: &Value) -> bool {
    let Some(stats) = json.get("stats").and_then(Value::as_array) else {
        return false;
    };
    let ratio_ok = |s: &Value, n_key: &str, w_key: &str| -> bool {
        let n = finite_non_negative(s.get(n_key));
        let wins = finite_non_negative(s.get(w_key));
        matches!((n, wins), (Some(n), Some(w)) if n > 0.0 && w <= n)
    };
    stats.iter().any(|row| {
        let has_id = row
            .get("cardId")
            .and_then(Value::as_str)
            .is_some_and(|s| !s.is_empty());
        let Some(s) = row.get("stats").filter(|v| v.is_object()) else {
            return false;
        };
        has_id
            && (ratio_ok(s, "decksWithCard", "decksWithCardThenWin")
                || ratio_ok(s, "drawn", "drawnThenWin"))
    })
}

/// 竞技场 draft 端点校验器。
///
/// 与 [`parse_arena_card_stats`] 同口径：解析器只从 `statsByWins["0"]` 取
/// `offered / picked`，所以至少一行要在 `"0"` 档上 `offered > 0`。旧校验任一档有 `offered` 就放行——
/// bucket 键一漂移（改名 / 改数组），校验照过、好缓存被覆盖、端点记健康，解析出来的牌却全无
/// 选取率，参考榜整块消失。
#[must_use]
pub fn is_valid_arena_draft_payload(json: &Value) -> bool {
    let Some(stats) = json.get("stats").and_then(Value::as_array) else {
        return false;
    };
    stats.iter().any(|row| {
        let has_id = row
            .get("cardId")
            .and_then(Value::as_str)
            .is_some_and(|s| !s.is_empty());
        let zero = bucket(row.get("statsByWins"), "0");
        has_id && finite_non_negative(zero.and_then(|z| z.get("offered"))).is_some_and(|n| n > 0.0)
    })
}

/* ═════════════════════════ 竞技场职业总表 ═════════════════════════ */

/// 竞技场职业总表条目。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArenaClassCloudStat {
    pub player_class: String,
    pub games: f64,
    pub wins: f64,
    pub wr: f64,
    #[serde(default, skip_serializing_if = "IndexMap::is_empty")]
    pub matchups: IndexMap<String, ArenaClassMatchupStat>,
    /// Exact hero-power samples from the raw class response, keyed by card ID.
    #[serde(skip)]
    pub hero_powers: IndexMap<String, ArenaClassMatchupStat>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ArenaClassMatchupStat {
    pub games: f64,
    pub wins: f64,
}

fn arena_class_counts(raw: &Value) -> Option<(f64, f64)> {
    let games = finite_non_negative(raw.get("totalGames"))?;
    let wins = finite_non_negative(raw.get("totalsWins"))?;
    (games > 0.0 && wins <= games).then_some((games, wins))
}

/// Firestone 职业总表：同一 `playerClass` 可能有多条（不同英雄技能），按场次加权合并。
#[must_use]
pub fn parse_arena_class_stats(json: &Value) -> IndexMap<String, ArenaClassCloudStat> {
    let mut out: IndexMap<String, ArenaClassCloudStat> = IndexMap::new();
    let Some(list) = json.get("stats").and_then(Value::as_array) else {
        return out;
    };
    for raw in list {
        let Some(class) = raw
            .get("playerClass")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        let Some((games, wins)) = arena_class_counts(raw) else {
            continue;
        };
        let key = class.to_lowercase();
        let row = out
            .entry(key.clone())
            .or_insert_with(|| ArenaClassCloudStat {
                player_class: key,
                ..ArenaClassCloudStat::default()
            });
        row.games += games;
        row.wins += wins;
        row.wr = 100.0 * row.wins / row.games;
        if let Some(power) = raw
            .get("playerHeroPower")
            .and_then(Value::as_str)
            .filter(|power| !power.is_empty() && power.len() <= 81)
        {
            let sample = row
                .hero_powers
                .entry(power.to_ascii_uppercase())
                .or_default();
            sample.games += games;
            sample.wins += wins;
        }
        for matchup in raw
            .get("matchups")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let Some(opponent) = matchup
                .get("opponentClass")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
            else {
                continue;
            };
            let Some((games, wins)) = arena_class_counts(matchup) else {
                continue;
            };
            let stats = row
                .matchups
                .entry(opponent.to_ascii_lowercase())
                .or_default();
            stats.games += games;
            stats.wins += wins;
        }
    }
    out
}

/// 职业梯队：按胜率降序，场次作次序。空表返回空数组。
#[must_use]
pub fn arena_class_ladder_of(
    stats: Option<&IndexMap<String, ArenaClassCloudStat>>,
) -> Vec<ArenaClassCloudStat> {
    let Some(stats) = stats.filter(|s| !s.is_empty()) else {
        return Vec::new();
    };
    let mut rows: Vec<&ArenaClassCloudStat> = stats
        .values()
        .filter(|r| r.games > 0.0 && r.wr.is_finite())
        .collect();
    rows.sort_by(|a, b| {
        b.wr.partial_cmp(&a.wr)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(
                b.games
                    .partial_cmp(&a.games)
                    .unwrap_or(std::cmp::Ordering::Equal),
            )
    });
    rows.into_iter()
        .map(|r| ArenaClassCloudStat {
            player_class: r.player_class.clone(),
            games: r.games,
            wins: r.wins,
            wr: (r.wr * 10.0).round() / 10.0,
            matchups: IndexMap::new(),
            hero_powers: IndexMap::new(),
        })
        .collect()
}

/// 职业总表里某职业的一行（有场次且胜率有限时）：平均入组胜率取 `.wr`，选英雄三格另用场次（真机缺陷 #11）。
#[must_use]
pub fn arena_class_row<'a>(
    stats: Option<&'a IndexMap<String, ArenaClassCloudStat>>,
    card_class: Option<&str>,
) -> Option<&'a ArenaClassCloudStat> {
    let row = stats?.get(&card_class?.to_lowercase())?;
    (row.games > 0.0 && row.wr.is_finite()).then_some(row)
}

/// 非法 context 回退 `global`，避免拼出不存在的 URL；支持 `global`、`{class}` 与 `{class}-{heroPower}`。
#[must_use]
pub fn normalize_arena_stat_context(value: Option<&str>) -> String {
    let Some(v) = value else {
        return "global".into();
    };
    let ctx = v.to_lowercase();
    if ctx == "global" || ARENA_CLASS_CONTEXTS.contains(&ctx.as_str()) {
        return ctx;
    }
    if let Some((cls, power)) = ctx.split_once('-') {
        let power_ok = !power.is_empty()
            && power.len() <= 40
            && power
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_');
        if ARENA_CLASS_CONTEXTS.contains(&cls) && power_ok {
            return ctx;
        }
    }
    "global".into()
}

/// 端点路径是否支持职业分表。
#[must_use]
pub fn arena_endpoint_supports_context(path: &str) -> bool {
    path.contains("{context}")
}

/* ═════════════════════════ 竞技场发现池 ═════════════════════════ */

/// Firestone 竞技场发现样本中出现过的卡号。
#[must_use]
pub fn parse_arena_discover_pool(json: &Value) -> Vec<String> {
    let Some(cards) = json.get("cards").and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut seen = indexmap::IndexSet::new();
    for row in cards {
        if !row.is_object() {
            continue;
        }
        let Some(id) = row.get("cardId").and_then(Value::as_str) else {
            continue;
        };
        if id.is_empty() || id.len() > 80 || seen.contains(id) {
            continue;
        }
        seen.insert(id.to_string());
        out.push(id.to_string());
    }
    out
}

/// 发现池端点校验器。
#[must_use]
pub fn is_valid_arena_discover_payload(json: &Value) -> bool {
    !parse_arena_discover_pool(json).is_empty()
}

/* ═════════════════════════ 竞技场传说卡牌包 ═════════════════════════ */

/// 用于排除单选来源时，缺一行也会把可单选的牌误判为礼包专属。
/// 因此这里比展示胜率用的解析器严格。只认 0 胜档且要求分项与总数完全相等。
pub(super) fn arena_standalone_offers(json: &Value) -> Option<Vec<String>> {
    let points = json.get("dataPoints")?.as_u64()?;
    if points < 100_000 {
        return None;
    }
    let mut total = 0u64;
    let mut ids = Vec::new();
    for row in json.get("stats")?.as_array()? {
        let id = row.get("cardId")?.as_str()?;
        if id.trim().is_empty() || id.len() > 80 {
            return None;
        }
        let offered = row.pointer("/statsByWins/0/offered")?.as_u64()?;
        total = total.checked_add(offered)?;
        if offered > 0 {
            ids.push(id.to_owned());
        }
    }
    (total == points).then_some(ids)
}

/// Firestone 竞技场传说卡牌包（`arena/stats/legendary-buckets/{mode}/last-patch.gz.json`）。
#[must_use]
pub(super) fn parse_arena_legendary_buckets(
    json: &Value,
) -> Vec<hm_core::tracker::ArenaLegendaryBucketSpec> {
    let Some(rows) = json.get("buckets").and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        let Some(obj) = row.as_object() else {
            continue;
        };
        let Some(legendary_card_id) = obj
            .get("legendaryCardId")
            .and_then(Value::as_str)
            .filter(|id| !id.is_empty() && id.len() <= 80)
        else {
            continue;
        };
        let Some(player_class) = obj
            .get("playerClass")
            .and_then(Value::as_str)
            .filter(|cls| !cls.is_empty() && cls.len() <= 40)
        else {
            continue;
        };
        let package_card_ids: Vec<String> = obj
            .get("packageCardIds")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(Value::as_str)
                    .filter(|id| !id.is_empty() && id.len() <= 80)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        let offered = obj.get("offered").and_then(Value::as_u64).unwrap_or(0);
        out.push(hm_core::tracker::ArenaLegendaryBucketSpec {
            legendary_card_id: legendary_card_id.to_owned(),
            package_card_ids,
            player_class: player_class.to_owned(),
            offered,
        });
    }
    out
}

#[must_use]
pub(super) fn is_valid_arena_legendary_buckets_payload(json: &Value) -> bool {
    !parse_arena_legendary_buckets(json).is_empty()
}

/* ═════════════════════════ Wilson 与参考榜 ═════════════════════════ */

/// 二项比例的 Wilson 95% 下界；百分比输入 / 输出均为 0–100。
#[must_use]
pub fn wilson_lower_bound(wr: f64, n: f64, z: f64) -> f64 {
    if !wr.is_finite() || !n.is_finite() || !z.is_finite() || n <= 0.0 || z <= 0.0 {
        return 0.0;
    }
    let p = (wr / 100.0).clamp(0.0, 1.0);
    let z2 = z * z;
    let denominator = 1.0 + z2 / n;
    let centre = p + z2 / (2.0 * n);
    let margin = z * ((p * (1.0 - p) + z2 / (4.0 * n)) / n).sqrt();
    100.0 * (centre - margin) / denominator
}

/// [`wilson_lower_bound`] 的 95% 默认 z 值。
pub const WILSON_Z95: f64 = 1.96;

/// 竞技场选牌参考条目（`wr` 已是 0–100）：`get-arena-runs` 轮次行的 `refCards` 元素，IPC 契约，
/// 定义在 `hm_contract::ipc`，这里保留旧路径。
pub use hm_contract::ipc::ArenaRefCard;

/// [`top_arena_cards_for_class`] 的卡面查询结果。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ArenaCardLookupInfo {
    /// 统计数据对同一印次使用不同拼写时对应的卡库标准卡号。
    pub canonical_card_id: Option<String>,
    pub name: Option<String>,
    pub cost: Option<f64>,
    pub card_class: Option<String>,
    pub classes: Vec<String>,
    pub card_type: Option<String>,
    /// 可编入套牌的卡牌（含可收藏英雄牌）返回真。
    pub is_deck_card: bool,
}

/// 从云端竞技场统计筛出某职业 + 中立的可选卡，按 Wilson 下界取前 `limit` 张。
///
/// `klass` 为 `None` 时不过滤职业（全量取前 `limit`）。
pub fn top_arena_cards_for_class<'a, F>(
    stats: impl IntoIterator<Item = (&'a String, &'a ArenaCardCloudStat)>,
    mut lookup: F,
    klass: Option<&str>,
    limit: usize,
) -> Vec<ArenaRefCard>
where
    F: FnMut(&str) -> Option<ArenaCardLookupInfo>,
{
    let want = klass
        .filter(|k| !k.is_empty())
        .map(|k| k.to_ascii_uppercase());
    let mut rows = IndexMap::new();
    for (card_id, st) in stats {
        // draft 端点没有 offered 样本的条目不是当前模式可选牌
        let Some(offered_n) = st.offered_n.filter(|n| n.is_finite() && *n > 0.0) else {
            continue;
        };
        let info = lookup(card_id).unwrap_or_default();
        let card_type = info.card_type.as_deref().unwrap_or("").to_ascii_uppercase();
        if card_id.to_ascii_uppercase().starts_with("HERO_")
            || card_type == "HERO_POWER"
            || (card_type == "HERO" && !info.is_deck_card)
        {
            continue;
        }
        let deck_eligible = matches!((st.deck_wr, st.deck_n), (Some(w), Some(n)) if w.is_finite() && n.is_finite() && n >= ARENA_MIN_WR_SAMPLE);
        let drawn_eligible = matches!((st.drawn_wr, st.drawn_n), (Some(w), Some(n)) if w.is_finite() && n.is_finite() && n >= ARENA_MIN_WR_SAMPLE);
        let (wr_kind, wr, n) = if deck_eligible {
            ("deck", st.deck_wr.unwrap_or(0.0), st.deck_n.unwrap_or(0.0))
        } else if drawn_eligible {
            (
                "drawn",
                st.drawn_wr.unwrap_or(0.0),
                st.drawn_n.unwrap_or(0.0),
            )
        } else {
            continue;
        };
        let classes: Vec<String> = info
            .classes
            .iter()
            .map(|k| k.to_ascii_uppercase())
            .filter(|k| !k.is_empty())
            .collect();
        let cc = info
            .card_class
            .clone()
            .or_else(|| classes.first().cloned())
            .unwrap_or_else(|| "NEUTRAL".into())
            .to_ascii_uppercase();
        let cc = if cc.is_empty() {
            "NEUTRAL".to_string()
        } else {
            cc
        };
        if let Some(want) = &want {
            let excluded = if classes.is_empty() {
                cc != *want && cc != "NEUTRAL"
            } else {
                !classes.contains(want)
            };
            if excluded {
                continue;
            }
        }
        let cost = info.cost.filter(|c| c.is_finite()).unwrap_or(0.0);
        let klass_out = match &want {
            Some(w) if classes.contains(w) => w.clone(),
            _ => cc,
        };
        let printing = info.canonical_card_id.unwrap_or_else(|| card_id.clone());
        let row = ArenaRefCard {
            card_id: printing.clone(),
            name: info
                .name
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| card_id.clone()),
            cost,
            klass: klass_out,
            wr,
            // 参考榜胜率胶囊的色阶随行下发。
            wr_tone: hm_core::match_stats::wr_tone(wr),
            pick_rate: st.pick_rate.filter(|p| p.is_finite()),
            wr_kind: wr_kind.to_string(),
            n,
            deck_n: st.deck_n.filter(|n| n.is_finite()),
            drawn_n: st.drawn_n.filter(|n| n.is_finite()),
            offered_n,
            wr_lower_bound: wilson_lower_bound(wr, n, WILSON_Z95),
        };
        // 精确卡库行样本充足时直接采用，否则回退到同名别名行。
        if card_id == &printing {
            rows.insert(printing, row);
        } else {
            rows.entry(printing).or_insert(row);
        }
    }
    let mut rows: Vec<_> = rows.into_values().collect();
    rows.sort_by(|a, b| {
        cmp_desc(b.wr_lower_bound, a.wr_lower_bound)
            .then(cmp_desc(b.n, a.n))
            .then(cmp_desc(b.wr, a.wr))
            .then_with(|| crate::cards::compare_key(&a.card_id, &b.card_id))
    });
    rows.truncate(limit);
    rows
}

fn cmp_desc(a: f64, b: f64) -> std::cmp::Ordering {
    a.partial_cmp(&b).unwrap_or(std::cmp::Ordering::Equal)
}

/* ═════════════════════════ 构筑原型概览 ═════════════════════════ */

/// 构筑原型胜率（`wr` 为 0–100；`n` 为场次）。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ConstructedArchetypeCloudStat {
    pub wr: f64,
    pub n: f64,
}

/// 上游胜率单位按**整份 payload** 判定。
///
/// 全部有限值 ≤ 1 视为 0–1 比例（换算时四舍五入到两位避免浮点毛刺），否则视为已是百分比。
/// 此前逐行 `wrRaw <= 1` 启发式：上游改成百分比后 ≤1% 的原型会被乘 100 变成 100%。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WinrateScale {
    /// 原样输出（上游已是百分比，或没有任何有效值）。
    Identity,
    /// 0–1 比例 → 0–100。
    Fraction,
}

impl WinrateScale {
    /// 应用换算。
    #[must_use]
    pub fn apply(self, raw: f64) -> f64 {
        match self {
            Self::Identity => raw,
            Self::Fraction => (raw * 10000.0).round() / 100.0,
        }
    }
}

/// 判定整份 payload 的胜率单位。
#[must_use]
pub fn winrate_scale_of(values: &[Option<f64>]) -> WinrateScale {
    let mut fraction = true;
    let mut any = false;
    for v in values.iter().flatten() {
        if !v.is_finite() {
            continue;
        }
        any = true;
        if *v > 1.0 {
            fraction = false;
            break;
        }
    }
    if !any || !fraction {
        WinrateScale::Identity
    } else {
        WinrateScale::Fraction
    }
}

/// 构筑原型概览 → Map。
#[must_use]
pub fn parse_constructed_archetypes(
    json: &Value,
) -> IndexMap<String, ConstructedArchetypeCloudStat> {
    let mut out = IndexMap::new();
    let Some(list) = json.get("archetypeStats").and_then(Value::as_array) else {
        return out;
    };
    let mut rows: Vec<(String, f64, f64)> = Vec::new();
    for a in list {
        let Some(name) = a
            .get("name")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        let Some(wr_raw) = a
            .get("winrate")
            .and_then(Value::as_f64)
            .filter(|w| w.is_finite())
        else {
            continue;
        };
        rows.push((
            name.to_string(),
            wr_raw,
            finite_non_negative(a.get("totalGames")).unwrap_or(0.0),
        ));
    }
    let scale = winrate_scale_of(&rows.iter().map(|r| Some(r.1)).collect::<Vec<_>>());
    for (name, wr_raw, n) in rows {
        out.insert(
            name,
            ConstructedArchetypeCloudStat {
                wr: scale.apply(wr_raw),
                n,
            },
        );
    }
    out
}

/// 构筑概览端点校验器。
///
/// 与两个消费方同口径：原型胜率表（[`parse_constructed_archetypes`]）要 `name` /
/// `winrate` / `totalGames`，挑明细（[`select_constructed_archetypes_to_load`]）还要有限的 `id`。
/// 旧校验不查 `id`——`id` 一漂移，概览照常写盘、端点记健康，单卡明细却永远选不出原型。
#[must_use]
pub fn is_valid_constructed_overview_payload(json: &Value) -> bool {
    let Some(list) = json.get("archetypeStats").and_then(Value::as_array) else {
        return false;
    };
    list.iter().any(|a| {
        let n = finite_non_negative(a.get("totalGames"));
        a.get("name")
            .and_then(Value::as_str)
            .is_some_and(|s| !s.is_empty())
            && a.get("winrate")
                .and_then(Value::as_f64)
                .is_some_and(f64::is_finite)
            && n.is_some_and(|n| n > 0.0)
            && a.get("id")
                .and_then(Value::as_f64)
                .is_some_and(f64::is_finite)
    })
}

/* ═════════════════════════ 构筑单卡明细 ═════════════════════════ */

/// 宽松数字：非数字（字符串 / null / 缺省）一律 `None`。
fn lenient_number<'de, D: Deserializer<'de>>(d: D) -> Result<Option<f64>, D::Error> {
    let v = Option::<Value>::deserialize(d)?;
    Ok(v.as_ref().and_then(Value::as_f64))
}

fn lenient_string<'de, D: Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    let v = Option::<Value>::deserialize(d)?;
    Ok(v.as_ref().and_then(Value::as_str).map(str::to_owned))
}

/// 构筑 archetype 明细中的单卡统计原始行。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConstructedCardDataRow {
    #[serde(
        default,
        deserialize_with = "lenient_string",
        skip_serializing_if = "Option::is_none"
    )]
    pub card_id: Option<String>,
    #[serde(
        default,
        deserialize_with = "lenient_number",
        skip_serializing_if = "Option::is_none"
    )]
    pub in_starting_deck: Option<f64>,
    #[serde(
        default,
        deserialize_with = "lenient_number",
        skip_serializing_if = "Option::is_none"
    )]
    pub drawn: Option<f64>,
    #[serde(
        default,
        deserialize_with = "lenient_number",
        skip_serializing_if = "Option::is_none"
    )]
    pub drawn_then_win: Option<f64>,
    #[serde(
        default,
        deserialize_with = "lenient_number",
        skip_serializing_if = "Option::is_none"
    )]
    pub drawn_before_mulligan: Option<f64>,
    #[serde(
        default,
        deserialize_with = "lenient_number",
        skip_serializing_if = "Option::is_none"
    )]
    pub kept_in_mulligan: Option<f64>,
    #[serde(
        default,
        deserialize_with = "lenient_number",
        skip_serializing_if = "Option::is_none"
    )]
    pub in_hand_after_mulligan: Option<f64>,
    #[serde(
        default,
        deserialize_with = "lenient_number",
        skip_serializing_if = "Option::is_none"
    )]
    pub in_hand_after_mulligan_then_win: Option<f64>,
}

/// 构筑单卡云统计。比例字段沿用 [`MetaCardStats`]；`N` 字段是各自真实分母。
///
/// `*Reliable=false` 时比例不会写入，避免旧消费端把极小样本渲染为确定建议。
pub type ConstructedCardCloudStat = MetaCardStats;

fn non_negative(v: Option<f64>) -> Option<f64> {
    v.filter(|n| n.is_finite() && *n >= 0.0)
}

#[derive(Debug, Clone)]
struct ConstructedAcc {
    drawn: f64,
    drawn_then_win: f64,
    drawn_complete: bool,
    drawn_before_mulligan: f64,
    kept_in_mulligan: f64,
    mull_keep_complete: bool,
    in_hand_after_mulligan: f64,
    in_hand_after_mulligan_then_win: f64,
    mull_win_complete: bool,
}

impl Default for ConstructedAcc {
    /// 三个 `*_complete` 起手是 `true`：
    /// 只有出现「分子缺失或大于分母」才翻成 `false`。
    fn default() -> Self {
        Self {
            drawn: 0.0,
            drawn_then_win: 0.0,
            drawn_complete: true,
            drawn_before_mulligan: 0.0,
            kept_in_mulligan: 0.0,
            mull_keep_complete: true,
            in_hand_after_mulligan: 0.0,
            in_hand_after_mulligan_then_win: 0.0,
            mull_win_complete: true,
        }
    }
}

/// 将多份 `cardsData`（可来自多个原型明细）加权合并为 metaStats 形状。
///
/// `wr` = 抽到胜率、`mullKeep` = 留牌率、`mullWr` = 留牌后胜率；均为 0–100。
/// 跨原型聚合按剥 `CORE_`/`VAN_` 后的 id 累加。
#[must_use]
pub fn parse_constructed_card_stats(
    cards_data_lists: &[Vec<ConstructedCardDataRow>],
) -> IndexMap<String, ConstructedCardCloudStat> {
    parse_constructed_card_rows(cards_data_lists, false)
}

pub(super) fn parse_constructed_observations(
    rows: &[ConstructedCardDataRow],
) -> IndexMap<String, ConstructedCardCloudStat> {
    parse_constructed_card_rows(&[rows], true)
}

fn parse_constructed_card_rows(
    cards_data_lists: &[impl AsRef<[ConstructedCardDataRow]>],
    show_mulligan_observations: bool,
) -> IndexMap<String, ConstructedCardCloudStat> {
    let mut acc: IndexMap<String, ConstructedAcc> = IndexMap::new();
    for list in cards_data_lists {
        for c in list.as_ref() {
            let Some(card_id) = c.card_id.as_deref().filter(|s| !s.is_empty()) else {
                continue;
            };
            let id = strip_set_prefix(card_id).to_string();
            let cur = acc.entry(id).or_default();
            if let Some(drawn) = non_negative(c.drawn) {
                cur.drawn += drawn;
                match non_negative(c.drawn_then_win) {
                    Some(w) if w <= drawn => cur.drawn_then_win += w,
                    _ if drawn > 0.0 => cur.drawn_complete = false,
                    _ => {}
                }
            }
            if let Some(mull_n) = non_negative(c.drawn_before_mulligan) {
                cur.drawn_before_mulligan += mull_n;
                match non_negative(c.kept_in_mulligan) {
                    Some(k) if k <= mull_n => cur.kept_in_mulligan += k,
                    _ if mull_n > 0.0 => cur.mull_keep_complete = false,
                    _ => {}
                }
            }
            if let Some(mull_win_n) = non_negative(c.in_hand_after_mulligan) {
                cur.in_hand_after_mulligan += mull_win_n;
                match non_negative(c.in_hand_after_mulligan_then_win) {
                    Some(w) if w <= mull_win_n => cur.in_hand_after_mulligan_then_win += w,
                    _ if mull_win_n > 0.0 => cur.mull_win_complete = false,
                    _ => {}
                }
            }
        }
    }
    let mut out = IndexMap::new();
    for (id, a) in acc {
        let mut entry = ConstructedCardCloudStat::default();
        if a.drawn > 0.0 {
            entry.wr_n = Some(a.drawn);
            let reliable = a.drawn_complete && a.drawn >= CONSTRUCTED_MIN_CARD_SAMPLE;
            entry.wr_reliable = Some(reliable);
            if reliable {
                entry.wr = Some(100.0 * a.drawn_then_win / a.drawn);
            }
        }
        if a.drawn_before_mulligan > 0.0 {
            entry.mull_keep_n = Some(a.drawn_before_mulligan);
            let reliable =
                a.mull_keep_complete && a.drawn_before_mulligan >= CONSTRUCTED_MIN_CARD_SAMPLE;
            entry.mull_keep_reliable = Some(reliable);
            if reliable || (show_mulligan_observations && a.mull_keep_complete) {
                entry.mull_keep = Some(100.0 * a.kept_in_mulligan / a.drawn_before_mulligan);
            }
        }
        if a.in_hand_after_mulligan > 0.0 {
            entry.mull_wr_n = Some(a.in_hand_after_mulligan);
            let reliable =
                a.mull_win_complete && a.in_hand_after_mulligan >= CONSTRUCTED_MIN_CARD_SAMPLE;
            entry.mull_wr_reliable = Some(reliable);
            if reliable || (show_mulligan_observations && a.mull_win_complete) {
                entry.mull_wr =
                    Some(100.0 * a.in_hand_after_mulligan_then_win / a.in_hand_after_mulligan);
            }
        }
        if entry.wr_n.is_none() && entry.mull_keep_n.is_none() && entry.mull_wr_n.is_none() {
            continue;
        }
        out.insert(id, entry);
    }
    out
}

/// 构筑明细端点校验器。
#[must_use]
pub fn is_valid_constructed_detail_payload(json: &Value) -> bool {
    let Some(rows) = json.get("cardsData").and_then(Value::as_array) else {
        return false;
    };
    rows.iter().any(|row| {
        let has_id = row
            .get("cardId")
            .and_then(Value::as_str)
            .is_some_and(|s| !s.is_empty());
        if !has_id {
            return false;
        }
        [
            ("drawn", "drawnThenWin"),
            ("drawnBeforeMulligan", "keptInMulligan"),
            ("inHandAfterMulligan", "inHandAfterMulliganThenWin"),
        ]
        .iter()
        .any(|(d, w)| {
            let n = finite_non_negative(row.get(*d));
            let wins = finite_non_negative(row.get(*w));
            matches!((n, wins), (Some(n), Some(w)) if n > 0.0 && w <= n)
        })
    })
}

/// 聚合缓存正文校验。
#[must_use]
pub fn is_valid_constructed_card_map(value: &Value) -> bool {
    let Some(entries) = value.as_object().filter(|o| !o.is_empty()) else {
        return false;
    };
    entries.iter().all(|(id, raw)| {
        if id.is_empty() {
            return false;
        }
        let Some(row) = raw.as_object() else {
            return false;
        };
        let metrics = [
            ("wr", "wrN", "wrReliable"),
            ("mullKeep", "mullKeepN", "mullKeepReliable"),
            ("mullWr", "mullWrN", "mullWrReliable"),
        ];
        let mut has_sample = false;
        for (value_key, n_key, reliable_key) in metrics {
            let metric = row.get(value_key);
            let n = row.get(n_key);
            let reliable = row.get(reliable_key);
            let Some(n) = n else {
                if metric.is_some() || reliable.is_some() {
                    return false;
                }
                continue;
            };
            if !n.as_f64().is_some_and(|x| x.is_finite() && x > 0.0) {
                return false;
            }
            let Some(reliable) = reliable.and_then(Value::as_bool) else {
                return false;
            };
            if reliable {
                let n_value = n.as_f64().unwrap_or(0.0);
                if n_value < CONSTRUCTED_MIN_CARD_SAMPLE
                    || !metric.and_then(Value::as_f64).is_some_and(f64::is_finite)
                {
                    return false;
                }
            } else if metric.is_some() {
                return false;
            }
            has_sample = true;
        }
        has_sample
    })
}

/* ═════════════════════════ 构筑切片与选择 ═════════════════════════ */

/// Firestone 明细里 `coin` = 后手（有幸运币），`play` = 先手。
pub type ConstructedCoinPlay = String;

/// 调度切片：先后手 / 对手职业。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConstructedMulliganSlice {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub coin_play: Option<ConstructedCoinPlay>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub opponent_class: Option<String>,
}

impl ConstructedMulliganSlice {
    /// 两项都缺省。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.coin_play.is_none() && self.opponent_class.is_none()
    }
}

/// 只接受已核实的先后手与非空对手职业；其它值不进切片。
#[must_use]
pub fn constructed_mulligan_slice_from(
    coin_play: Option<&str>,
    opponent_class: Option<&str>,
) -> ConstructedMulliganSlice {
    ConstructedMulliganSlice {
        coin_play: coin_play
            .filter(|c| *c == "coin" || *c == "play")
            .map(str::to_owned),
        opponent_class: opponent_class.filter(|c| !c.is_empty()).map(str::to_owned),
    }
}

/// `DEATHKNIGHT` / `death-knight` / `deathknight` → `deathknight`。
#[must_use]
pub fn normalize_constructed_class_key(value: &str) -> String {
    value
        .chars()
        .filter(char::is_ascii_alphabetic)
        .collect::<String>()
        .to_lowercase()
}

/// 构筑云表 `format`：只在标准 / 狂野对局跟对局走；竞技场 / 战棋 / 酒馆保持 `standard`。
#[must_use]
pub fn constructed_cloud_format(
    in_game: bool,
    game_type: Option<&str>,
    format_type: Option<&str>,
) -> String {
    if !in_game {
        return CONSTRUCTED_FORMAT.into();
    }
    use hm_contract::game_type::{is_arena_type, is_battlegrounds_type, GameType};
    if is_arena_type(game_type)
        || is_battlegrounds_type(game_type)
        || GameType::TavernBrawl.is(game_type)
    {
        return CONSTRUCTED_FORMAT.into();
    }
    if format_type == Some("FT_WILD") {
        "wild".into()
    } else {
        CONSTRUCTED_FORMAT.into()
    }
}

/// 标准沿用旧缓存键；狂野加 `wild-` 前缀，避免两套表互相覆盖。
#[must_use]
pub fn constructed_cache_slice_key(format: &str, rank: &str, time: &str) -> String {
    if format == "wild" {
        format!("wild-{rank}-{time}")
    } else {
        format!("{rank}-{time}")
    }
}

/// 卡组码里 `initial > 0` 的 cardId，排序后作云统计重合度键。
#[must_use]
pub fn constructed_deck_card_ids(cards: &[(String, i64)]) -> Vec<String> {
    let mut out: Vec<String> = cards
        .iter()
        .filter(|(_, initial)| *initial > 0)
        .map(|(id, _)| id.clone())
        .collect();
    out.sort();
    out
}

/// 卡组 + 环境 + 职业 + 先后手 / 对阵切片变化时重解析明细。
#[must_use]
pub fn build_constructed_refresh_key(
    card_ids: &[String],
    slice: &ConstructedMulliganSlice,
    format: &str,
    hero_class: &str,
) -> String {
    format!(
        "{format}\0{}\0#slice:{}:{}\0#class:{}",
        card_ids.join("\0"),
        slice.coin_play.as_deref().unwrap_or(""),
        slice.opponent_class.as_deref().unwrap_or(""),
        normalize_constructed_class_key(hero_class)
    )
}

/// 刷新键去掉切片段，只留牌表 / 环境 / 职业。切片变化不得作废旧云数据。
#[must_use]
pub fn constructed_refresh_identity_key(key: &str) -> String {
    static RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new("\0#slice:[^\0]*").expect("常量正则必然可编译"));
    RE.replace(key, "").into_owned()
}

/// 概览里的一个云端原型。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudArchetypeRow {
    pub id: i64,
    pub name: String,
    pub total_games: f64,
    /// 0–100；缺失时 `None`。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub winrate: Option<f64>,
}

/// 概览里带数值 id 且有对局量的原型，按 `totalGames` 降序。
#[must_use]
pub fn parse_overview_archetypes(json: &Value) -> Vec<CloudArchetypeRow> {
    let Some(list) = json.get("archetypeStats").and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut rows: Vec<(i64, String, f64, Option<f64>)> = Vec::new();
    for a in list {
        let Some(id) = a
            .get("id")
            .and_then(Value::as_f64)
            .filter(|n| n.is_finite())
        else {
            continue;
        };
        let total_games = a
            .get("totalGames")
            .and_then(Value::as_f64)
            .filter(|n| n.is_finite())
            .unwrap_or(0.0);
        if total_games <= 0.0 {
            continue;
        }
        let id = id as i64;
        let name = a
            .get("name")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map_or_else(|| id.to_string(), str::to_owned);
        let wr_raw = a
            .get("winrate")
            .and_then(Value::as_f64)
            .filter(|n| n.is_finite());
        rows.push((id, name, total_games, wr_raw));
    }
    // 单位按整份 payload 判定，不再逐行 `<= 1` 启发式
    let scale = winrate_scale_of(&rows.iter().map(|r| r.3).collect::<Vec<_>>());
    let mut out: Vec<CloudArchetypeRow> = rows
        .into_iter()
        .map(|(id, name, total_games, wr_raw)| CloudArchetypeRow {
            id,
            name,
            total_games,
            winrate: wr_raw.map(|w| scale.apply(w)),
        })
        .collect();
    out.sort_by(|a, b| {
        b.total_games
            .partial_cmp(&a.total_games)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    out
}

/// 从概览里挑要加载明细的原型。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ConstructedArchetypePick {
    pub id: i64,
    pub name: Option<String>,
    pub total_games: Option<f64>,
    pub hero_card_class: Option<String>,
}

/// 热门 12 + 本职业未进热门的若干原型。
///
/// 覆盖率仍按热门 12 算，职业补拉失败不得拖垮整表。
#[must_use]
pub fn select_constructed_archetypes_to_load(
    list: &[Value],
    hero_class: Option<&str>,
    hot_limit: usize,
    class_limit: usize,
) -> (Vec<ConstructedArchetypePick>, Vec<ConstructedArchetypePick>) {
    let mut valid: Vec<ConstructedArchetypePick> = Vec::new();
    for raw in list {
        if !raw.is_object() {
            continue;
        }
        let Some(id) = raw
            .get("id")
            .and_then(Value::as_f64)
            .filter(|n| n.is_finite())
        else {
            continue;
        };
        let klass = raw
            .get("heroCardClass")
            .and_then(Value::as_str)
            .or_else(|| raw.get("heroClass").and_then(Value::as_str))
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        valid.push(ConstructedArchetypePick {
            id: id as i64,
            name: raw.get("name").and_then(Value::as_str).map(str::to_owned),
            total_games: raw.get("totalGames").and_then(Value::as_f64),
            hero_card_class: klass,
        });
    }
    // 稳定排序，同场次保持概览顺序。
    valid.sort_by(|a, b| cmp_desc(b.total_games.unwrap_or(0.0), a.total_games.unwrap_or(0.0)));
    let hot: Vec<ConstructedArchetypePick> = valid.iter().take(hot_limit).cloned().collect();
    let mut seen: indexmap::IndexSet<i64> = hot.iter().map(|a| a.id).collect();
    let mut all = hot.clone();
    let want = hero_class
        .filter(|c| !c.is_empty())
        .map(normalize_constructed_class_key)
        .filter(|c| !c.is_empty());
    if let Some(want) = want {
        if class_limit > 0 {
            for a in &valid {
                if all.len() - hot.len() >= class_limit {
                    break;
                }
                if seen.contains(&a.id) {
                    continue;
                }
                if normalize_constructed_class_key(a.hero_card_class.as_deref().unwrap_or(""))
                    != want
                {
                    continue;
                }
                all.push(a.clone());
                seen.insert(a.id);
            }
        }
    }
    (hot, all)
}

/// 用默认上限调用 [`select_constructed_archetypes_to_load`]。
#[must_use]
pub fn select_constructed_archetypes_default(
    list: &[Value],
    hero_class: Option<&str>,
) -> (Vec<ConstructedArchetypePick>, Vec<ConstructedArchetypePick>) {
    select_constructed_archetypes_to_load(
        list,
        hero_class,
        CONSTRUCTED_HOT_ARCHETYPE_LIMIT,
        CONSTRUCTED_CLASS_ARCHETYPE_LIMIT,
    )
}

/// 先后手 / 对阵切片把单卡样本切瘦后，缺的留牌率 / 胜率从原型顶层补回。
#[must_use]
pub fn merge_constructed_slice_fallback(
    sliced: &IndexMap<String, ConstructedCardCloudStat>,
    unsliced: &IndexMap<String, ConstructedCardCloudStat>,
) -> IndexMap<String, ConstructedCardCloudStat> {
    let mut out = sliced.clone();
    for (id, base) in unsliced {
        let Some(cur) = out.get(id).cloned() else {
            let mut entry = base.clone();
            entry.wr_sliced = base.wr.is_some().then_some(false);
            entry.mull_keep_sliced = base.mull_keep.is_some().then_some(false);
            entry.mull_wr_sliced = base.mull_wr.is_some().then_some(false);
            out.insert(id.clone(), entry);
            continue;
        };
        let mut next = cur;
        if next.wr.is_none() && base.wr.is_some() {
            next.wr = base.wr;
            if base.wr_n.is_some() {
                next.wr_n = base.wr_n;
            }
            if base.wr_reliable.is_some() {
                next.wr_reliable = base.wr_reliable;
            }
            next.wr_sliced = Some(false);
        }
        if next.mull_keep.is_none() && base.mull_keep.is_some() {
            next.mull_keep = base.mull_keep;
            if base.mull_keep_n.is_some() {
                next.mull_keep_n = base.mull_keep_n;
            }
            if base.mull_keep_reliable.is_some() {
                next.mull_keep_reliable = base.mull_keep_reliable;
            }
            next.mull_keep_sliced = Some(false);
        }
        if next.mull_wr.is_none() && base.mull_wr.is_some() {
            next.mull_wr = base.mull_wr;
            if base.mull_wr_n.is_some() {
                next.mull_wr_n = base.mull_wr_n;
            }
            if base.mull_wr_reliable.is_some() {
                next.mull_wr_reliable = base.mull_wr_reliable;
            }
            next.mull_wr_sliced = Some(false);
        }
        out.insert(id.clone(), next);
    }
    out
}

pub(super) fn as_constructed_card_rows(
    value: Option<&Value>,
) -> Option<Vec<ConstructedCardDataRow>> {
    let arr = value?.as_array().filter(|a| !a.is_empty())?;
    Some(
        arr.iter()
            .map(|row| serde_json::from_value(row.clone()).unwrap_or_default())
            .collect(),
    )
}

fn coin_play_scope<'a>(info: Option<&'a Value>, coin_play: Option<&str>) -> Option<&'a Value> {
    let coin_play = coin_play?;
    let arr = info?.as_array()?;
    arr.iter().find(|item| {
        item.get("coinPlay").and_then(Value::as_str) == Some(coin_play) && scope_has_cards(item)
    })
}

fn scope_has_cards(scope: &Value) -> bool {
    scope
        .get("cardsData")
        .and_then(Value::as_array)
        .is_some_and(|rows| !rows.is_empty())
}

/// [`pick_constructed_slice_rows`] 的结果。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PickedSliceRows {
    pub rows: Vec<ConstructedCardDataRow>,
    pub applied: ConstructedMulliganSlice,
    /// Win rate (0–100) and games from the very same sample as `rows`.
    pub baseline: Option<(f64, i64)>,
}

pub(super) fn constructed_mulligan_baseline(scope: &Value) -> Option<(f64, i64)> {
    let games = scope.get("totalGames")?.as_i64()?;
    if games <= 0 {
        return None;
    }
    let wins = scope
        .get("wins")
        .or_else(|| scope.get("totalWins"))
        .and_then(Value::as_i64)?;
    (0..=games)
        .contains(&wins)
        .then_some((100.0 * wins as f64 / games as f64, games))
}

fn picked_scope(scope: &Value, applied: ConstructedMulliganSlice) -> PickedSliceRows {
    PickedSliceRows {
        rows: as_constructed_card_rows(scope.get("cardsData")).unwrap_or_default(),
        applied,
        baseline: constructed_mulligan_baseline(scope),
    }
}

/// 从已缓存的原型明细里取切片行。
///
/// 优先级：对阵 + 先后手 → 仅对阵 → 仅先后手 → 顶层。
/// 嵌套缺失或空数组则回退，不把空切片当「该切面无数据」。
#[must_use]
pub fn pick_constructed_slice_rows(
    detail: &Value,
    slice: Option<&ConstructedMulliganSlice>,
) -> PickedSliceRows {
    let applied = ConstructedMulliganSlice::default();
    let Some(slice) = slice.filter(|s| !s.is_empty()) else {
        return picked_scope(detail, applied);
    };
    if let Some(opponent_class) = slice.opponent_class.as_deref() {
        let want = normalize_constructed_class_key(opponent_class);
        let matchups = detail
            .get("matchupInfo")
            .and_then(Value::as_array)
            .map_or(&[][..], Vec::as_slice);
        let hit = matchups.iter().find(|item| {
            item.is_object()
                && normalize_constructed_class_key(
                    item.get("opponentClass")
                        .and_then(Value::as_str)
                        .unwrap_or(""),
                ) == want
        });
        if let Some(hit) = hit {
            if let Some(nested) =
                coin_play_scope(hit.get("coinPlayInfo"), slice.coin_play.as_deref())
            {
                return picked_scope(
                    nested,
                    ConstructedMulliganSlice {
                        coin_play: slice.coin_play.clone(),
                        opponent_class: Some(want),
                    },
                );
            }
            if scope_has_cards(hit) {
                return picked_scope(
                    hit,
                    ConstructedMulliganSlice {
                        coin_play: None,
                        opponent_class: Some(want),
                    },
                );
            }
        }
    }
    if slice.coin_play.is_some() {
        if let Some(nested) =
            coin_play_scope(detail.get("coinPlayInfo"), slice.coin_play.as_deref())
        {
            return picked_scope(
                nested,
                ConstructedMulliganSlice {
                    coin_play: slice.coin_play.clone(),
                    opponent_class: None,
                },
            );
        }
    }
    picked_scope(detail, applied)
}

/// 本轮构筑单卡统计对应的是单一原型还是跨原型聚合。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConstructedSelection {
    Aggregate,
    Archetype {
        archetype_id: i64,
        archetype_name: String,
        matched_cards: i64,
        coin_play: Option<ConstructedCoinPlay>,
        opponent_class: Option<String>,
    },
}

/* ═════════════════════════ 时间戳与整轮判定 ═════════════════════════ */

/// 已有源自报时间取最早；缺报端点不否决（构筑明细通常无 `lastUpdated`）。
#[must_use]
pub fn earliest_source_updated_at(times: &[Option<f64>]) -> Option<f64> {
    times
        .iter()
        .flatten()
        .filter(|t| t.is_finite() && **t > 0.0)
        .copied()
        .fold(None, |min: Option<f64>, t| {
            Some(min.map_or(t, |m| if t < m { t } else { m }))
        })
}

/// 从载荷里取数据源自报的更新时间（秒 / 毫秒 / ISO 串都认）。
#[must_use]
pub fn payload_source_updated_at(json: &Value) -> Option<f64> {
    if !json.is_object() {
        return None;
    }
    let raw = json.get("lastUpdated")?;
    let value = if let Some(n) = raw.as_f64().filter(|n| n.is_finite()) {
        if n > 0.0 && n < 10_000_000_000.0 {
            n * 1000.0
        } else {
            n
        }
    } else {
        let s = raw.as_str().filter(|s| !s.trim().is_empty())?;
        match s.trim().parse::<f64>() {
            Ok(numeric) if numeric.is_finite() && numeric > 0.0 => {
                if numeric < 10_000_000_000.0 {
                    numeric * 1000.0
                } else {
                    numeric
                }
            }
            // 只认 RFC3339 时间戳；上游载荷使用 ISO-8601 格式。
            // 解析器与竞技场补丁日共用 crate 内唯一一份
            _ => crate::clock::parse_iso8601_ms(s)? as f64,
        }
    };
    (value.is_finite() && value > 0.0).then_some(value)
}

/// 一轮云刷新各切片的产出量。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CloudFetchSizes {
    pub bg: usize,
    pub arena: usize,
    pub arena_ug: usize,
    pub archetypes: usize,
    pub constructed: bool,
}

/// 本轮有没有拿到任何数据。
#[must_use]
pub fn cloud_fetch_has_any(sizes: CloudFetchSizes) -> bool {
    sizes.bg > 0
        || sizes.arena > 0
        || sizes.arena_ug > 0
        || sizes.archetypes > 0
        || sizes.constructed
}

/// 任一切片缺失则短退避重试，而不是等下一个 12h 周期。
#[must_use]
pub fn cloud_fetch_incomplete(sizes: CloudFetchSizes) -> bool {
    sizes.bg == 0
        || sizes.arena == 0
        || sizes.arena_ug == 0
        || sizes.archetypes == 0
        || !sizes.constructed
}

/// 有原型或已加载构筑切片才往 `AppState.cloud` 挂数据。
#[must_use]
pub fn cloud_state_should_attach(
    enabled: bool,
    archetype_count: usize,
    constructed_loaded: bool,
) -> bool {
    enabled && (archetype_count > 0 || constructed_loaded)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn arena_draft_samples_prefer_exact_then_use_reviewed_reprints() {
        let matches = json!({"stats": [
            {"cardId": "CORE_EDR_004_2026", "stats": {}},
            {"cardId": "CORE_CS2_029", "stats": {}}
        ]});
        let mut draft = json!({"stats": [
            {"cardId": "CORE_EDR_004", "statsByWins": {"0": {"offered": 300, "picked": 100}}},
            {"cardId": "CS2_029", "statsByWins": {"0": {"offered": 500, "picked": 200}}},
            {"cardId": "CORE_CS2_029", "statsByWins": {"0": {"offered": 60, "picked": 20}}}
        ]});
        let merged = parse_arena_card_stats(&matches, Some(&draft));
        assert_eq!(merged["CORE_EDR_004_2026"].offered_n, Some(300.0));
        assert_eq!(merged["CORE_CS2_029"].offered_n, Some(60.0));

        draft["stats"].as_array_mut().unwrap().push(json!({
            "cardId": "CORE_EDR_004_2026", "statsByWins": {"0": {"offered": 90, "picked": 30}}
        }));
        let merged = parse_arena_card_stats(&matches, Some(&draft));
        assert_eq!(merged["CORE_EDR_004_2026"].offered_n, Some(90.0));
    }

    #[test]
    fn arena_stat_keys_handle_mixed_case_core_and_independent_core_card() {
        let matches = json!({"stats": [
            {"cardId": "CORE_CS2_029", "stats": {"decksWithCard": 400, "decksWithCardThenWin": 220}}
        ]});
        let draft = json!({"stats": [
            {"cardId": "Core_CS2_029", "statsByWins": {"0": {"offered": 150, "picked": 75}}}
        ]});
        let merged = parse_arena_card_stats(&matches, Some(&draft));
        assert_eq!(merged["CORE_CS2_029"].offered_n, Some(150.0));
        assert_eq!(merged["CORE_CS2_029"].pick_rate, Some(50.0));
        assert_eq!(arena_stat_id_keys("CORE_EDR_001"), vec!["CORE_EDR_001"]);
    }

    #[test]
    fn arena_draft_rows_survive_without_performance() {
        let matches = json!({"stats": [
            {"cardId": "CS2_029", "stats": {"decksWithCard": 800, "decksWithCardThenWin": 440}}
        ]});
        let draft = json!({"stats": [
            {"cardId": "CS2_029", "statsByWins": {"0": {"offered": 50, "picked": 10}}},
            {"cardId": "CORE_CS2_029", "statsByWins": {"0": {"offered": 100, "picked": 25}}},
            {"cardId": "EX1_507", "statsByWins": {"0": {"offered": 82, "picked": 0}}},
            {"cardId": "INVALID", "statsByWins": {"0": {"offered": 0, "picked": 0}}}
        ]});
        let merged = parse_arena_card_stats(&matches, Some(&draft));
        assert_eq!(merged["CORE_CS2_029"].deck_wr, Some(55.0));
        assert_eq!(merged["CORE_CS2_029"].offered_n, Some(100.0));
        assert_eq!(merged["EX1_507"].pick_rate, Some(0.0));
        assert_eq!(merged["EX1_507"].offered_n, Some(82.0));
        assert_eq!(merged["EX1_507"].deck_wr, None);
        assert!(!merged.contains_key("INVALID"));

        let draft_only = parse_arena_card_stats(&Value::Null, Some(&draft));
        assert_eq!(draft_only.len(), 3);
        assert_eq!(draft_only["EX1_507"], merged["EX1_507"]);
        assert_eq!(draft_only["CORE_CS2_029"].deck_wr, None);
        assert_eq!(draft_only["CORE_CS2_029"].pick_rate, Some(25.0));
    }

    #[test]
    fn overview_sorts_by_games_and_scales_fraction() {
        let rows = parse_overview_archetypes(&json!({ "archetypeStats": [
            { "id": 1, "name": "a", "totalGames": 100, "winrate": 0.55 },
            { "id": 2, "name": "b", "totalGames": 900, "winrate": 0.48 },
            { "id": 3, "name": "skip", "totalGames": 0, "winrate": 0.5 },
            { "name": "no-id", "totalGames": 10 }
        ] }));
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].id, 2, "按 totalGames 降序");
        assert_eq!(rows[0].winrate, Some(48.0));
        assert_eq!(rows[1].winrate, Some(55.0));
    }

    #[test]
    fn overview_keeps_percentages_unscaled() {
        let rows = parse_overview_archetypes(&json!({ "archetypeStats": [
            { "id": 1, "name": "a", "totalGames": 100, "winrate": 52.5 },
            { "id": 2, "name": "b", "totalGames": 90, "winrate": 0.6 }
        ] }));
        assert_eq!(rows[0].winrate, Some(52.5));
        assert_eq!(
            rows[1].winrate,
            Some(0.6),
            "整份判定为百分比，不得逐行乘 100"
        );
    }

    #[test]
    fn overview_falls_back_to_id_as_name() {
        let rows = parse_overview_archetypes(&json!({ "archetypeStats": [
            { "id": 42, "totalGames": 10 }
        ] }));
        assert_eq!(rows[0].name, "42");
        assert!(rows[0].winrate.is_none());
    }

    #[test]
    fn retry_backoff_doubles_and_caps() {
        assert_eq!(
            cloud_retry_backoff_ms(0, CLOUD_STATS_RETRY_MS, CLOUD_RETRY_MAX_MS),
            60_000
        );
        assert_eq!(
            cloud_retry_backoff_ms(1, CLOUD_STATS_RETRY_MS, CLOUD_RETRY_MAX_MS),
            120_000
        );
        assert_eq!(
            cloud_retry_backoff_ms(4, CLOUD_STATS_RETRY_MS, CLOUD_RETRY_MAX_MS),
            960_000
        );
        assert_eq!(
            cloud_retry_backoff_ms(99, CLOUD_STATS_RETRY_MS, CLOUD_RETRY_MAX_MS),
            CLOUD_RETRY_MAX_MS,
            "封顶 30 分钟"
        );
        assert_eq!(
            cloud_retry_backoff_ms(-5, 0, 0),
            60_000,
            "非法参数回落默认值"
        );
    }

    /// 收拢到 `crate::backoff` 之前的公式（照原样抄在这里）逐次对拍，含参数非正时的回落；`next_delay_ms` 传计数本身、
    /// `retry_delay_ms` 传计数减一，都落在这个范围里。唯一不同在 `fail_count == 63`：旧式 `1i64 << 63` 溢到符号位，
    /// 算出负的等待（云统计循环把它夹成 1 s，等于立即重试），现在照常封顶。
    #[test]
    fn retry_backoff_agrees_with_the_former_formula() {
        let former = |fail_count: i64, base_ms: i64, max_ms: i64| {
            let n = fail_count.max(0);
            let base = if base_ms > 0 {
                base_ms
            } else {
                CLOUD_STATS_RETRY_MS
            };
            let cap = if max_ms > 0 {
                max_ms
            } else {
                CLOUD_RETRY_MAX_MS
            };
            let delay = base.saturating_mul(
                1i64.checked_shl(u32::try_from(n).unwrap_or(u32::MAX))
                    .unwrap_or(i64::MAX),
            );
            cap.min(delay)
        };
        for (base, max) in [(CLOUD_STATS_RETRY_MS, CLOUD_RETRY_MAX_MS), (0, 0), (-5, -1)] {
            for fail_count in (-3..=200).chain([i64::MAX, i64::MIN]) {
                let now = cloud_retry_backoff_ms(fail_count, base, max);
                if fail_count == 63 {
                    assert!(former(fail_count, base, max) < 0);
                    assert_eq!(now, CLOUD_RETRY_MAX_MS, "base={base} max={max}");
                } else {
                    assert_eq!(
                        now,
                        former(fail_count, base, max),
                        "fail_count={fail_count} base={base} max={max}"
                    );
                }
            }
        }
    }

    #[test]
    fn startup_delay_waits_out_remaining_ttl() {
        assert_eq!(cloud_startup_delay_ms(None, CLOUD_CACHE_TTL_MS), 0);
        assert_eq!(cloud_startup_delay_ms(Some(-1), CLOUD_CACHE_TTL_MS), 0);
        assert_eq!(
            cloud_startup_delay_ms(Some(CLOUD_CACHE_TTL_MS + 1), CLOUD_CACHE_TTL_MS),
            0
        );
        assert_eq!(
            cloud_startup_delay_ms(Some(60_000), CLOUD_CACHE_TTL_MS),
            CLOUD_CACHE_TTL_MS - 60_000
        );
    }

    #[test]
    fn cache_freshness_rejects_future_and_expired() {
        let now = 1_789_819_200_000.0;
        assert!(is_cache_fresh(now, now, CLOUD_CACHE_TTL_MS as f64));
        assert!(!is_cache_fresh(0.0, now, CLOUD_CACHE_TTL_MS as f64));
        assert!(
            !is_cache_fresh(now + 1.0, now, CLOUD_CACHE_TTL_MS as f64),
            "未来时间戳不新鲜"
        );
        assert!(is_cache_fresh(
            now - 11.0 * 3_600_000.0,
            now,
            CLOUD_CACHE_TTL_MS as f64
        ));
    }

    #[test]
    fn envelope_writes_fetched_at_first() {
        let env = wrap_cache(json!({ "a": 1 }), 1_789_819_200_000.0);
        let text = serde_json::to_string(&env).expect("serialize");
        assert!(text.starts_with(r#"{"fetchedAt":"#), "{text}");
    }

    #[test]
    fn winrate_scale_decided_per_payload() {
        assert_eq!(winrate_scale_of(&[]).apply(0.5), 0.5);
        assert_eq!(winrate_scale_of(&[Some(0.5), Some(0.6)]).apply(0.5), 50.0);
        assert_eq!(winrate_scale_of(&[Some(0.5), Some(60.0)]).apply(0.5), 0.5);
        assert_eq!(winrate_scale_of(&[None, Some(f64::NAN)]).apply(0.5), 0.5);
    }

    #[test]
    fn wilson_bound_edges() {
        assert_eq!(wilson_lower_bound(50.0, 0.0, WILSON_Z95), 0.0);
        assert_eq!(wilson_lower_bound(f64::NAN, 10.0, WILSON_Z95), 0.0);
        let b = wilson_lower_bound(60.0, 100.0, WILSON_Z95);
        assert!(b > 49.0 && b < 60.0, "{b}");
        // 样本越大下界越靠近点估计
        assert!(wilson_lower_bound(60.0, 10_000.0, WILSON_Z95) > b);
    }

    #[test]
    fn arena_class_ladder_sorts_and_rounds() {
        let stats = parse_arena_class_stats(&json!({ "stats": [
            { "playerClass": "mage", "totalGames": 150, "totalsWins": 86 },
            { "playerClass": "warrior", "totalGames": 10, "totalsWins": 3 }
        ] }));
        let ladder = arena_class_ladder_of(Some(&stats));
        assert_eq!(ladder.len(), 2);
        assert_eq!(ladder[0].player_class, "mage");
        assert!((ladder[0].wr - 57.3).abs() < 1e-9, "{}", ladder[0].wr);
        assert!(arena_class_ladder_of(None).is_empty());
        assert!(arena_class_row(Some(&stats), Some("MAGE")).is_some());
        assert!(arena_class_row(Some(&stats), Some("priest")).is_none());
    }

    #[test]
    fn arena_context_normalization() {
        assert_eq!(normalize_arena_stat_context(Some("MAGE")), "mage");
        assert_eq!(normalize_arena_stat_context(Some("nope")), "global");
        assert_eq!(normalize_arena_stat_context(None), "global");
        assert!(arena_endpoint_supports_context("a/{context}.json"));
        assert!(!arena_endpoint_supports_context("a/global.json"));
    }

    #[test]
    fn discover_pool_dedupes_and_bounds() {
        let ids = parse_arena_discover_pool(&json!({ "cards": [
            { "cardId": "A" }, { "cardId": "A" }, { "cardId": "" },
            { "cardId": "x".repeat(81) }, { "nope": 1 }, { "cardId": "B" }
        ] }));
        assert_eq!(ids, vec!["A".to_string(), "B".to_string()]);
        assert!(!is_valid_arena_discover_payload(
            &json!({ "cardIds": ["A"] })
        ));
    }

    #[test]
    fn constructed_format_follows_game_type() {
        assert_eq!(
            constructed_cloud_format(false, Some("GT_RANKED"), Some("FT_WILD")),
            "standard"
        );
        assert_eq!(
            constructed_cloud_format(true, Some("GT_RANKED"), Some("FT_WILD")),
            "wild"
        );
        assert_eq!(
            constructed_cloud_format(true, Some("GT_ARENA"), Some("FT_WILD")),
            "standard"
        );
        assert_eq!(
            constructed_cloud_format(true, Some("GT_BATTLEGROUNDS_DUO"), Some("FT_WILD")),
            "standard"
        );
        assert_eq!(
            constructed_cloud_format(true, Some("GT_TAVERNBRAWL"), Some("FT_WILD")),
            "standard"
        );
    }

    #[test]
    fn cache_slice_key_prefixes_wild_only() {
        assert_eq!(
            constructed_cache_slice_key("standard", "all", "last-patch"),
            "all-last-patch"
        );
        assert_eq!(
            constructed_cache_slice_key("wild", "legend", "past-7"),
            "wild-legend-past-7"
        );
    }

    #[test]
    fn refresh_key_strips_only_slice_segment() {
        let ids = vec!["A".to_string(), "B".to_string()];
        let with_slice = build_constructed_refresh_key(
            &ids,
            &constructed_mulligan_slice_from(Some("coin"), Some("MAGE")),
            "standard",
            "DEATHKNIGHT",
        );
        let without = build_constructed_refresh_key(
            &ids,
            &ConstructedMulliganSlice::default(),
            "standard",
            "DEATHKNIGHT",
        );
        assert_ne!(with_slice, without);
        assert_eq!(
            constructed_refresh_identity_key(&with_slice),
            constructed_refresh_identity_key(&without),
            "切片变化不得作废旧云数据"
        );
        assert!(with_slice.contains("#class:deathknight"));
    }

    #[test]
    fn deck_card_ids_filter_and_sort() {
        let ids = constructed_deck_card_ids(&[("B".into(), 2), ("A".into(), 1), ("C".into(), 0)]);
        assert_eq!(ids, vec!["A".to_string(), "B".to_string()]);
    }

    #[test]
    fn mulligan_slice_rejects_unknown_values() {
        let s = constructed_mulligan_slice_from(Some("nope"), Some(""));
        assert!(s.is_empty());
        let s2 = constructed_mulligan_slice_from(Some("play"), Some("MAGE"));
        assert_eq!(s2.coin_play.as_deref(), Some("play"));
        assert_eq!(s2.opponent_class.as_deref(), Some("MAGE"));
    }

    #[test]
    fn select_archetypes_hot_then_class_topup() {
        let list: Vec<Value> = (0..20)
            .map(|i| json!({ "id": i, "name": format!("a{i}"), "totalGames": 1000 - i, "heroCardClass": if i > 15 { "mage" } else { "druid" } }))
            .collect();
        let (hot, all) = select_constructed_archetypes_to_load(&list, Some("MAGE"), 12, 8);
        assert_eq!(hot.len(), 12);
        assert_eq!(hot[0].id, 0, "按 totalGames 降序");
        assert_eq!(all.len(), 12 + 4, "补上 4 个未进热门的法师原型");
        let (hot_only, all_only) = select_constructed_archetypes_to_load(&list, None, 12, 8);
        assert_eq!(hot_only.len(), all_only.len());
        // 非对象 / 无 id 的行丢弃
        let (_, empty) = select_constructed_archetypes_to_load(&[json!(1), json!({})], None, 12, 8);
        assert!(empty.is_empty());
    }

    #[test]
    fn slice_rows_priority_and_fallback() {
        let detail = json!({
            "cardsData": [{ "cardId": "TOP" }],
            "coinPlayInfo": [{ "coinPlay": "coin", "cardsData": [{ "cardId": "COIN" }] }],
            "matchupInfo": [{
                "opponentClass": "death-knight",
                "cardsData": [{ "cardId": "VS" }],
                "coinPlayInfo": [{ "coinPlay": "coin", "cardsData": [{ "cardId": "VS_COIN" }] }]
            }]
        });
        let both = pick_constructed_slice_rows(
            &detail,
            Some(&constructed_mulligan_slice_from(
                Some("coin"),
                Some("DEATHKNIGHT"),
            )),
        );
        assert_eq!(both.rows[0].card_id.as_deref(), Some("VS_COIN"));
        assert_eq!(both.applied.opponent_class.as_deref(), Some("deathknight"));
        let vs_only = pick_constructed_slice_rows(
            &detail,
            Some(&constructed_mulligan_slice_from(
                Some("play"),
                Some("DEATHKNIGHT"),
            )),
        );
        assert_eq!(vs_only.rows[0].card_id.as_deref(), Some("VS"));
        assert!(vs_only.applied.coin_play.is_none());
        let coin_only = pick_constructed_slice_rows(
            &detail,
            Some(&constructed_mulligan_slice_from(Some("coin"), None)),
        );
        assert_eq!(coin_only.rows[0].card_id.as_deref(), Some("COIN"));
        let none = pick_constructed_slice_rows(&detail, None);
        assert_eq!(none.rows[0].card_id.as_deref(), Some("TOP"));
        assert!(none.applied.is_empty());
        // 未知对手职业 → 回退顶层
        let unknown = pick_constructed_slice_rows(
            &detail,
            Some(&constructed_mulligan_slice_from(None, Some("PRIEST"))),
        );
        assert_eq!(unknown.rows[0].card_id.as_deref(), Some("TOP"));
    }

    #[test]
    fn slice_fallback_marks_unsliced_metrics() {
        let mut sliced = IndexMap::new();
        sliced.insert(
            "A".to_string(),
            MetaCardStats {
                wr: Some(55.0),
                wr_n: Some(100.0),
                wr_reliable: Some(true),
                ..MetaCardStats::default()
            },
        );
        let mut unsliced = IndexMap::new();
        unsliced.insert(
            "A".to_string(),
            MetaCardStats {
                wr: Some(50.0),
                mull_keep: Some(40.0),
                mull_keep_n: Some(200.0),
                mull_keep_reliable: Some(true),
                ..MetaCardStats::default()
            },
        );
        unsliced.insert(
            "B".to_string(),
            MetaCardStats {
                wr: Some(48.0),
                ..MetaCardStats::default()
            },
        );
        let out = merge_constructed_slice_fallback(&sliced, &unsliced);
        let a = &out["A"];
        assert_eq!(a.wr, Some(55.0), "切片值不得被顶层覆盖");
        assert!(a.wr_sliced.is_none());
        assert_eq!(a.mull_keep, Some(40.0));
        assert_eq!(
            a.mull_keep_sliced,
            Some(false),
            "顶层补回必须标 sliced=false"
        );
        assert_eq!(out["B"].wr_sliced, Some(false));
    }

    #[test]
    fn source_updated_at_accepts_seconds_millis_and_iso() {
        assert_eq!(
            payload_source_updated_at(&json!({ "lastUpdated": 1_700_000_000 })),
            Some(1_700_000_000_000.0)
        );
        assert_eq!(
            payload_source_updated_at(&json!({ "lastUpdated": 1_700_000_000_000i64 })),
            Some(1_700_000_000_000.0)
        );
        assert_eq!(
            payload_source_updated_at(&json!({ "lastUpdated": "2026-09-19T12:00:00Z" })),
            Some(1_789_819_200_000.0)
        );
        assert!(payload_source_updated_at(&json!({})).is_none());
        assert!(payload_source_updated_at(&json!({ "lastUpdated": "nope" })).is_none());
        assert!(payload_source_updated_at(&json!([])).is_none());
    }

    #[test]
    fn earliest_source_updated_at_ignores_missing() {
        assert_eq!(
            earliest_source_updated_at(&[None, Some(300.0), Some(100.0), Some(0.0)]),
            Some(100.0)
        );
        assert!(earliest_source_updated_at(&[None, None]).is_none());
    }

    #[test]
    fn fetch_completeness_flags() {
        let full = CloudFetchSizes {
            bg: 1,
            arena: 1,
            arena_ug: 1,
            archetypes: 1,
            constructed: true,
        };
        assert!(cloud_fetch_has_any(full));
        assert!(!cloud_fetch_incomplete(full));
        let partial = CloudFetchSizes {
            bg: 1,
            ..CloudFetchSizes::default()
        };
        assert!(cloud_fetch_has_any(partial));
        assert!(cloud_fetch_incomplete(partial));
        assert!(!cloud_fetch_has_any(CloudFetchSizes::default()));
    }

    #[test]
    fn state_attach_needs_enabled_plus_data() {
        assert!(!cloud_state_should_attach(false, 5, true));
        assert!(cloud_state_should_attach(true, 1, false));
        assert!(cloud_state_should_attach(true, 0, true));
        assert!(!cloud_state_should_attach(true, 0, false));
    }

    #[test]
    fn top_arena_cards_filters_and_ranks() {
        let mut stats = IndexMap::new();
        stats.insert(
            "MAGE_1".to_string(),
            ArenaCardCloudStat {
                deck_wr: Some(60.0),
                deck_n: Some(5000.0),
                offered_n: Some(100.0),
                ..ArenaCardCloudStat::default()
            },
        );
        stats.insert(
            "NEUTRAL_1".to_string(),
            ArenaCardCloudStat {
                drawn_wr: Some(58.0),
                drawn_n: Some(5000.0),
                offered_n: Some(100.0),
                ..ArenaCardCloudStat::default()
            },
        );
        stats.insert(
            "HERO_08".to_string(),
            ArenaCardCloudStat {
                deck_wr: Some(90.0),
                deck_n: Some(5000.0),
                offered_n: Some(100.0),
                ..ArenaCardCloudStat::default()
            },
        );
        stats.insert(
            "THIN".to_string(),
            ArenaCardCloudStat {
                deck_wr: Some(99.0),
                deck_n: Some(5.0),
                offered_n: Some(100.0),
                ..ArenaCardCloudStat::default()
            },
        );
        stats.insert(
            "NO_OFFER".to_string(),
            ArenaCardCloudStat {
                deck_wr: Some(70.0),
                deck_n: Some(5000.0),
                ..ArenaCardCloudStat::default()
            },
        );
        let lookup = |id: &str| {
            Some(ArenaCardLookupInfo {
                name: Some(format!("n-{id}")),
                cost: Some(3.0),
                card_class: Some(if id.starts_with("MAGE") {
                    "MAGE".into()
                } else {
                    "NEUTRAL".into()
                }),
                ..ArenaCardLookupInfo::default()
            })
        };
        let rows = top_arena_cards_for_class(&stats, lookup, Some("mage"), 30);
        let ids: Vec<&str> = rows.iter().map(|r| r.card_id.as_str()).collect();
        assert_eq!(ids, vec!["MAGE_1", "NEUTRAL_1"], "{ids:?}");
        assert_eq!(rows[0].wr_kind, "deck");
        assert_eq!(rows[1].wr_kind, "drawn");
        // 不给职业 → 不过滤
        let all = top_arena_cards_for_class(&stats, lookup, None, 30);
        assert_eq!(all.len(), 2);
        assert_eq!(top_arena_cards_for_class(&stats, lookup, None, 1).len(), 1);
    }

    #[test]
    fn constructed_card_map_validation() {
        assert!(is_valid_constructed_card_map(&json!({
            "A": { "wr": 55.0, "wrN": 100, "wrReliable": true }
        })));
        assert!(is_valid_constructed_card_map(&json!({
            "A": { "wrN": 10, "wrReliable": false }
        })));
        assert!(!is_valid_constructed_card_map(&json!({})));
        assert!(
            !is_valid_constructed_card_map(&json!({ "A": { "wr": 55.0 } })),
            "有值无分母不合法"
        );
        assert!(
            !is_valid_constructed_card_map(&json!({ "A": { "wrN": 10, "wrReliable": true } })),
            "reliable=true 但样本不足"
        );
        assert!(
            !is_valid_constructed_card_map(
                &json!({ "A": { "wr": 1.0, "wrN": 10, "wrReliable": false } })
            ),
            "reliable=false 不得带值"
        );
        assert!(!is_valid_constructed_card_map(&json!([])));
    }

    #[test]
    fn endpoint_validators_reject_empty_payloads() {
        assert!(!is_valid_bg_hero_payload(&json!({ "heroStats": [] })));
        assert!(is_valid_bg_hero_payload(&json!({ "heroStats": [
            { "heroCardId": "A", "averagePosition": 4.0, "dataPoints": 1 }
        ] })));
        assert!(!is_valid_arena_match_payload(&json!({ "stats": "nope" })));
        assert!(is_valid_arena_match_payload(&json!({ "stats": [
            { "cardId": "A", "stats": { "drawn": 10, "drawnThenWin": 5 } }
        ] })));
        assert!(is_valid_arena_draft_payload(&json!({ "stats": [
            { "cardId": "A", "statsByWins": { "0": { "offered": 5 } } }
        ] })));
        assert!(!is_valid_arena_draft_payload(&json!({ "stats": [
            { "cardId": "A", "statsByWins": { "0": { "offered": 0 } } }
        ] })));
        assert!(is_valid_constructed_overview_payload(
            &json!({ "archetypeStats": [
            { "id": 1, "name": "a", "winrate": 0.5, "totalGames": 10 }
        ] })
        ));
        assert!(is_valid_constructed_detail_payload(&json!({ "cardsData": [
            { "cardId": "A", "drawn": 10, "drawnThenWin": 5 }
        ] })));
        assert!(!is_valid_constructed_detail_payload(
            &json!({ "cardsData": [
            { "cardId": "A", "drawn": 10 }
        ] })
        ));
    }

    /// 校验器与解析器同口径——draft 只有非 "0" 档、概览行缺 `id` 时校验拒收。
    /// 旧校验放行这两种载荷，而解析出来的东西不可用（牌无 `offeredN` / 选不出原型）。
    #[test]
    fn validators_reject_payloads_the_parsers_cannot_use() {
        let drifted_draft = json!({ "stats": [
            { "cardId": "X", "statsByWins": { "1": { "offered": 10, "picked": 2 } } }
        ] });
        let matches = json!({ "stats": [
            { "cardId": "X", "stats": { "drawn": 10, "drawnThenWin": 5 } }
        ] });
        let parsed = parse_arena_card_stats(&matches, Some(&drifted_draft));
        assert_eq!(parsed["X"].offered_n, None, "解析器只读 \"0\" 档");
        assert!(
            !is_valid_arena_draft_payload(&drifted_draft),
            "解析不出选取率的 draft 不能放行"
        );
        assert!(
            !is_valid_arena_draft_payload(&json!({ "stats": [
                { "cardId": "X", "statsByWins": [{ "offered": 10, "picked": 2 }] }
            ] })),
            "bucket 改成数组同样拒收"
        );

        let no_id = json!({ "archetypeStats": [
            { "name": "a", "winrate": 0.5, "totalGames": 10 }
        ] });
        let list = no_id["archetypeStats"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        let (hot, _) = select_constructed_archetypes_to_load(&list, None, 12, 3);
        assert!(hot.is_empty(), "没有 id 选不出原型");
        assert!(!is_valid_constructed_overview_payload(&no_id));
        assert!(
            !is_valid_constructed_overview_payload(&json!({ "archetypeStats": [
            { "id": "7", "name": "a", "winrate": 0.5, "totalGames": 10 }
        ] })),
            "id 改成字符串同样拒收"
        );
    }

    #[test]
    fn r10_constructed_raw_reslice_and_arena_hero_power_context() {
        use crate::arena_pick_score::arena_hero_power_context;
        use crate::cloud::service::constructed_mulligan_observations_for_raw;

        let raw = json!({
            "cardsData": [
                { "cardId": "A", "inHandAfterMulligan": 100, "inHandAfterMulliganThenWin": 55, "keptInMulligan": 70, "drawnBeforeMulligan": 100, "drawn": 200, "drawnThenWin": 110 }
            ],
            "coinPlayInfo": [
                {
                    "coinPlay": "play",
                    "cardsData": [
                        { "cardId": "A", "inHandAfterMulligan": 50, "inHandAfterMulliganThenWin": 32, "keptInMulligan": 40, "drawnBeforeMulligan": 50, "drawn": 100, "drawnThenWin": 60 }
                    ]
                },
                {
                    "coinPlay": "coin",
                    "cardsData": [
                        { "cardId": "A", "inHandAfterMulligan": 50, "inHandAfterMulliganThenWin": 23, "keptInMulligan": 30, "drawnBeforeMulligan": 50, "drawn": 100, "drawnThenWin": 50 }
                    ]
                }
            ]
        });
        let play_obs = constructed_mulligan_observations_for_raw(
            &raw,
            &ConstructedMulliganSlice {
                coin_play: Some("play".into()),
                opponent_class: None,
            },
        );
        let coin_obs = constructed_mulligan_observations_for_raw(
            &raw,
            &ConstructedMulliganSlice {
                coin_play: Some("coin".into()),
                opponent_class: None,
            },
        );
        let all_obs =
            constructed_mulligan_observations_for_raw(&raw, &ConstructedMulliganSlice::default());
        assert!(
            play_obs["A"].entry.mull_keep.expect("play kept")
                > coin_obs["A"].entry.mull_keep.expect("coin kept")
        );
        assert_eq!(all_obs["A"].entry.wr_n, Some(200));

        assert_eq!(
            normalize_arena_stat_context(Some("MAGE-HERO_08bp")),
            "mage-hero_08bp"
        );
        assert_eq!(
            arena_hero_power_context(Some("MAGE"), Some("HERO_08bp")).as_deref(),
            Some("mage-hero_08bp")
        );
        assert_eq!(arena_hero_power_context(Some("MAGE"), None), None);
    }

    #[test]
    fn standalone_offers_require_complete_global_counts() {
        let mut sample = json!({"dataPoints":100000, "stats":[
            {"cardId":"CORE_A", "statsByWins":{"0":{"offered":100000}}},
            {"cardId":"B", "statsByWins":{"0":{"offered":0},"1":{"offered":1}}}
        ]});
        assert_eq!(
            arena_standalone_offers(&sample),
            Some(vec!["CORE_A".into()])
        );
        sample["dataPoints"] = json!(100001);
        assert!(arena_standalone_offers(&sample).is_none());
        sample["dataPoints"] = json!(99999);
        sample["stats"][0]["statsByWins"]["0"]["offered"] = json!(99999);
        assert!(arena_standalone_offers(&sample).is_none());
        sample["dataPoints"] = json!(100000);
        sample["stats"][0]["statsByWins"]["0"]["offered"] = json!(100000);
        for invalid in [
            json!(-1),
            json!(null),
            json!("0"),
            json!(0.1),
            json!(u64::MAX),
        ] {
            sample["stats"][1]["statsByWins"]["0"]["offered"] = invalid;
            assert!(arena_standalone_offers(&sample).is_none());
        }
        sample["stats"][1] = json!({"cardId":"", "statsByWins":{"0":{"offered":0}}});
        assert!(arena_standalone_offers(&sample).is_none());
    }

    #[test]
    fn arena_legendary_buckets_payload_parses_and_skips_malformed_rows() {
        let raw = json!({
            "lastUpdateDate": "2026-12-09T09:36:21Z",
            "buckets": [
                {
                    "legendaryCardId": "BE_784",
                    "packageCardIds": ["BE_044", "BE_327", "BE_861"],
                    "playerClass": "MAGE",
                    "offered": 420
                },
                {
                    "legendaryCardId": "",
                    "packageCardIds": ["X"],
                    "playerClass": "MAGE",
                    "offered": 10
                },
                {
                    "legendaryCardId": "BE_013",
                    "packageCardIds": ["BE_014", "BE_014"],
                    "playerClass": "ALL",
                    "offered": 5292
                }
            ]
        });
        assert!(is_valid_arena_legendary_buckets_payload(&raw));
        let parsed = parse_arena_legendary_buckets(&raw);
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].legendary_card_id, "BE_784");
        assert_eq!(
            parsed[0].package_card_ids,
            vec!["BE_044", "BE_327", "BE_861"]
        );
        assert_eq!(parsed[0].player_class, "MAGE");
        assert_eq!(parsed[0].offered, 420);
        assert_eq!(parsed[1].player_class, "ALL");
        assert!(!is_valid_arena_legendary_buckets_payload(
            &json!({ "buckets": [] })
        ));
    }
}
