//! 战棋饰品统计（WP-4C，F1-07 / PR-08）：Firestone `bgs/trinket-stats/<时间窗>/overview-from-hourly.gz.json`。
//!
//! 载荷形状（2026-09-23 实抓，夹具 `fixtures/cloud/bg-trinket-stats.json`）：
//!
//! ```text
//! { "trinketStats": [ { "trinketCardId", "dataPoints", "pickRate" (0–1), "averagePlacement",
//!                       "averagePlacementAtMmr": [{ "mmr", "dataPoints", "placement" }],
//!                       "pickRateAtMmr": [{ "mmr", "dataPoints", "pickRate" }] } ],
//!   "lastUpdateDate", "dataPoints", "timePeriod" }
//! ```
//!
//! MMR 分层在载荷里（`mmr` = 100 / 50 / 25 / 10 / 1 百分位），URL 只带时间窗；
//! `mmr-100` 取顶层字段，其余取对应分层。某层 `dataPoints` 为 0 时 Firestone 给 `placement: 0`、
//! `pickRate: null`，这类行一律丢弃，不把 0 当成名次。
//!
//! 数据来源 Firestone / Zero-to-Heroes，未获授权、仅供个人使用（D-11）；只在云统计开关打开时请求。

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// 一件饰品的环境统计。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BgTrinketCloudStat {
    /// 选取后的平均名次（1–8）
    pub avg_place: f64,
    /// 选取率 0–1（出现在候选里时被选中的比例）；缺或非法时不设
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pick_rate: Option<f64>,
    /// 样本量（Firestone `dataPoints`）
    pub n: f64,
}

/// `bgMmrSlice`（`mmr-100` …）→ 载荷里的 `mmr` 百分位；形状不对返回 `None`。
#[must_use]
pub fn bg_mmr_percent(slice: &str) -> Option<i64> {
    slice
        .strip_prefix("mmr-")?
        .parse::<i64>()
        .ok()
        .filter(|n| (1..=100).contains(n))
}

fn finite(v: Option<&Value>) -> Option<f64> {
    v?.as_f64().filter(|n| n.is_finite())
}

/// 分层数组里 `mmr` 等于目标的那一行。
fn at_mmr<'a>(row: &'a Value, key: &str, mmr: i64) -> Option<&'a Value> {
    row.get(key)?
        .as_array()?
        .iter()
        .find(|m| m.get("mmr").and_then(Value::as_f64) == Some(mmr as f64))
}

/// 一行 → (id, 统计)；样本为 0、名次越界、缺 id 的行丢弃。
fn parse_row(row: &Value, mmr: i64) -> Option<(String, BgTrinketCloudStat)> {
    let id = row.get("trinketCardId")?.as_str()?;
    if id.is_empty() {
        return None;
    }
    let (n, avg_place, pick_rate) = if mmr >= 100 {
        (
            finite(row.get("dataPoints")),
            finite(row.get("averagePlacement")),
            finite(row.get("pickRate")),
        )
    } else {
        let place = at_mmr(row, "averagePlacementAtMmr", mmr)?;
        (
            finite(place.get("dataPoints")),
            finite(place.get("placement")),
            at_mmr(row, "pickRateAtMmr", mmr).and_then(|p| finite(p.get("pickRate"))),
        )
    };
    let n = n.filter(|n| *n > 0.0)?;
    let avg_place = avg_place.filter(|p| (1.0..=8.0).contains(p))?;
    Some((
        id.to_string(),
        BgTrinketCloudStat {
            avg_place,
            pick_rate: pick_rate.filter(|r| (0.0..=1.0).contains(r)),
            n,
        },
    ))
}

/// 饰品统计 JSON → Map（`mmr` 取 [`bg_mmr_percent`] 的结果，100 = 全体）。
#[must_use]
pub fn parse_bg_trinket_stats(json: &Value, mmr: i64) -> IndexMap<String, BgTrinketCloudStat> {
    let Some(rows) = json.get("trinketStats").and_then(Value::as_array) else {
        return IndexMap::new();
    };
    rows.iter().filter_map(|row| parse_row(row, mmr)).collect()
}

/// 端点校验器：`trinketStats` 是数组，且至少一行有 id、有限的平均名次、正样本量。
#[must_use]
pub fn is_valid_bg_trinket_payload(json: &Value) -> bool {
    json.get("trinketStats")
        .and_then(Value::as_array)
        .is_some_and(|rows| rows.iter().any(|row| parse_row(row, 100).is_some()))
}

#[cfg(test)]
mod tests {
    use super::{
        bg_mmr_percent, is_valid_bg_trinket_payload, parse_bg_trinket_stats, BgTrinketCloudStat,
    };
    use serde_json::{json, Value};

    /// 真实载荷摘录（Firestone 2026-09-23，5 条原样）。
    fn fixture() -> Value {
        serde_json::from_str(include_str!(
            "../../../../fixtures/cloud/bg-trinket-stats.json"
        ))
        .expect("夹具是合法 JSON")
    }

    #[test]
    fn real_payload_parses_top_level_for_mmr_100() {
        let json = fixture();
        assert!(is_valid_bg_trinket_payload(&json));
        let map = parse_bg_trinket_stats(&json, 100);
        assert_eq!(map.len(), 5);
        let compass = &map["BG30_MagicItem_426"];
        assert_eq!(compass.n, 37860.0);
        assert!((compass.avg_place - 3.769628670857589).abs() < 1e-12);
        assert!((compass.pick_rate.expect("有选取率") - 0.3361240089846143).abs() < 1e-12);
        // 带 `t` 后缀的饰品 id 原样作键（候选里就是这个 id，不归一）
        assert!(map.contains_key("BG30_MagicItem_422t"));
        // 样本只有 1 的也收下：「样本不足」由界面如实标出，而不是在这里藏掉
        assert_eq!(map["BGDUO_MagicItem_005"].n, 1.0);
    }

    #[test]
    fn mmr_layers_come_from_the_at_mmr_arrays() {
        let json = fixture();
        let map = parse_bg_trinket_stats(&json, 50);
        let compass = &map["BG30_MagicItem_426"];
        assert_eq!(compass.n, 16894.0);
        assert!((compass.avg_place - 3.93590493565404).abs() < 1e-12);
        assert!((compass.pick_rate.expect("有选取率") - 0.3010066815144766).abs() < 1e-12);
        // 该层 dataPoints 为 0（placement 0、pickRate null）：整行丢弃，不把 0 当名次
        assert!(!map.contains_key("BGDUO_MagicItem_005"));
    }

    #[test]
    fn junk_rows_are_dropped_and_validator_needs_one_usable_row() {
        let json = json!({ "trinketStats": [
            { "trinketCardId": "", "dataPoints": 9, "averagePlacement": 4.0 },
            { "trinketCardId": "A", "dataPoints": 0, "averagePlacement": 4.0 },
            { "trinketCardId": "B", "dataPoints": 5, "averagePlacement": 0.0 },
            { "trinketCardId": "C", "dataPoints": 5, "averagePlacement": "x" },
            { "trinketCardId": "D", "dataPoints": 5, "averagePlacement": 4.5, "pickRate": 1.7 },
            "junk"
        ] });
        let map = parse_bg_trinket_stats(&json, 100);
        assert_eq!(map.keys().collect::<Vec<_>>(), vec!["D"]);
        assert_eq!(
            map["D"],
            BgTrinketCloudStat {
                avg_place: 4.5,
                pick_rate: None,
                n: 5.0
            },
            "越界选取率不透出"
        );
        assert!(is_valid_bg_trinket_payload(&json));
        assert!(!is_valid_bg_trinket_payload(&json!({ "trinketStats": [] })));
        assert!(!is_valid_bg_trinket_payload(&json!({ "heroStats": [] })));
        assert!(!is_valid_bg_trinket_payload(&json!({ "trinketStats": [
            { "trinketCardId": "A", "dataPoints": 0, "averagePlacement": 4.0 }
        ] })));
    }

    #[test]
    fn mmr_slice_maps_to_percentile() {
        assert_eq!(bg_mmr_percent("mmr-100"), Some(100));
        assert_eq!(bg_mmr_percent("mmr-25"), Some(25));
        assert_eq!(bg_mmr_percent("mmr-0"), None);
        assert_eq!(bg_mmr_percent("top-1"), None);
    }
}
