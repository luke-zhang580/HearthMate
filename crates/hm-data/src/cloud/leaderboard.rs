//! 战棋官方榜 MMR（`src/main/bgLeaderboard.ts`）：公开 `leaderboardsData`，失败不下伪分。
//!
//! 【真实响应形状】（2026-09-09 实测 hearthstone.blizzard.com，US / CN 均可）：
//! `{ seasonId, leaderboard: { rows: [{ rank, accountid, rating }, …] }, regions, region }`。
//! `accountid` 是 BattleTag 的昵称部分，**不含** `#discriminator`；每页 25 行，无分页元数据。
//!
//! Power.log 里的玩家名是完整 BattleTag（`Foo#1234`），因此匹配按 `#` 前昵称归一（B-03）；
//! 代价（跨区重名）必须上屏：只按昵称匹配上的结果标为 `approx`（UI 显示「疑似」，B9）。

use crate::net::http_client::{HttpClient, HttpRequest};
use indexmap::{IndexMap, IndexSet};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::time::Duration;

/// 抓取的四个地区。
pub const BG_LEADERBOARD_REGIONS: [&str; 4] = ["US", "EU", "AP", "CN"];
/// 每页固定 25 行（实测）；少于 25 行即视为最后一页。
pub const BG_LEADERBOARD_PAGE_SIZE: usize = 25;
/// 每区最多抓取的页数（B-23）：100 行 / 区 × 4 区 = 16 次请求。
pub const BG_LEADERBOARD_MAX_PAGES: u32 = 4;
/// 单页响应上限。
const PAGE_MAX_BYTES: u64 = 512_000;
const PAGE_TIMEOUT_MS: u64 = 8_000;

/// 榜单一行。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BgLeaderboardRow {
    pub name: String,
    pub rating: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rank: Option<i64>,
}

/// 单页 URL（逐字符与 TS 一致；`page` 钳到 1..=4）。
#[must_use]
pub fn bg_leaderboard_url(region: &str, page: u32) -> String {
    let p = page.clamp(1, BG_LEADERBOARD_MAX_PAGES);
    format!(
        "https://hearthstone.blizzard.com/en-us/api/community/leaderboardsData?region={region}&leaderboardId=battlegrounds&page={p}"
    )
}

/// 解析一页榜单；最多 200 行。
#[must_use]
pub fn parse_bg_leaderboard_rows(json: &Value) -> Vec<BgLeaderboardRow> {
    let Some(rows) = json
        .get("leaderboard")
        .and_then(|b| b.get("rows"))
        .and_then(Value::as_array)
    else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for row in rows {
        if !row.is_object() {
            continue;
        }
        let name = row
            .get("accountid")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        let Some(rating) = row
            .get("rating")
            .and_then(Value::as_f64)
            .filter(|r| r.is_finite() && *r > 0.0)
        else {
            continue;
        };
        if name.is_empty() || name.len() > 64 {
            continue;
        }
        out.push(BgLeaderboardRow {
            name,
            rating: rating.round() as i64,
            rank: row
                .get("rank")
                .and_then(Value::as_f64)
                .filter(|r| r.is_finite() && *r > 0.0)
                .map(|r| r.floor() as i64),
        });
        if out.len() >= 200 {
            break;
        }
    }
    out
}

/// 匹配键：去掉 `#discriminator`、去首尾空白、小写。
#[must_use]
pub fn leaderboard_name_key(raw_name: Option<&str>) -> String {
    let Some(raw) = raw_name.filter(|s| !s.is_empty()) else {
        return String::new();
    };
    raw.split('#').next().unwrap_or("").trim().to_lowercase()
}

/// 榜单索引条目。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeaderboardIndexEntry {
    pub row: BgLeaderboardRow,
    /// 同一归一昵称命中的行数（B9）：> 1 说明跨区重名。
    pub dupes: usize,
}

/// 建榜单索引。
///
/// TS 用 `WeakMap` 按数组身份缓存；Rust 侧由调用方持有索引（建一次、广播复用），
/// 不需要弱引用缓存。
#[must_use]
pub fn leaderboard_index(rows: &[BgLeaderboardRow]) -> IndexMap<String, LeaderboardIndexEntry> {
    let mut index: IndexMap<String, LeaderboardIndexEntry> = IndexMap::new();
    for row in rows {
        let key = leaderboard_name_key(Some(&row.name));
        if key.is_empty() {
            continue;
        }
        match index.get_mut(&key) {
            // 同名取榜单顺序里的第一条，但把重名数记下来
            Some(prior) => prior.dupes += 1,
            None => {
                index.insert(
                    key,
                    LeaderboardIndexEntry {
                        row: row.clone(),
                        dupes: 1,
                    },
                );
            }
        }
    }
    index
}

/// 匹配结果的确定性（B9）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BgLeaderboardMatchKind {
    /// 榜单行名与完整 BattleTag（含 `#discriminator`）逐字符相同。
    Exact,
    /// 只按 `#` 前的昵称匹配上。实测公开榜几乎全是这一档。
    Approx,
}

/// 一次昵称匹配。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BgLeaderboardMatch {
    pub row: BgLeaderboardRow,
    pub kind: BgLeaderboardMatchKind,
    pub dupes: usize,
}

/// 用已建好的索引匹配一个玩家名。
#[must_use]
pub fn match_leaderboard_name(
    index: &IndexMap<String, LeaderboardIndexEntry>,
    raw_name: Option<&str>,
) -> Option<BgLeaderboardMatch> {
    let want = leaderboard_name_key(raw_name);
    if want.is_empty() {
        return None;
    }
    let entry = index.get(&want)?;
    let full = raw_name.unwrap_or("").trim().to_lowercase();
    let exact =
        entry.dupes == 1 && full.contains('#') && entry.row.name.trim().to_lowercase() == full;
    Some(BgLeaderboardMatch {
        row: entry.row.clone(),
        kind: if exact {
            BgLeaderboardMatchKind::Exact
        } else {
            BgLeaderboardMatchKind::Approx
        },
        dupes: entry.dupes,
    })
}

/// 对手 MMR 查询结果。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OppMmr {
    pub name: String,
    pub rating: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rank: Option<i64>,
    /// 只按昵称匹配上（UI 必须标「疑似」）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub approx: Option<bool>,
}

/// 批量查对手 MMR（按归一昵称去重）。
#[must_use]
pub fn lookup_opp_mmr(rows: &[BgLeaderboardRow], names: &[Option<String>]) -> Vec<OppMmr> {
    let index = leaderboard_index(rows);
    let mut out = Vec::new();
    let mut seen: IndexSet<String> = IndexSet::new();
    for name in names {
        let Some(hit) = match_leaderboard_name(&index, name.as_deref()) else {
            continue;
        };
        let key = leaderboard_name_key(Some(&hit.row.name));
        if seen.contains(&key) {
            continue;
        }
        seen.insert(key);
        out.push(OppMmr {
            name: hit.row.name.clone(),
            rating: hit.row.rating,
            rank: hit.row.rank,
            approx: (hit.kind == BgLeaderboardMatchKind::Approx).then_some(true),
        });
    }
    out
}

/// 合并多区多页：按归一键去重（先到先得）。
#[must_use]
pub fn merge_bg_leaderboard_rows(pages: &[Vec<BgLeaderboardRow>]) -> Vec<BgLeaderboardRow> {
    let mut merged = Vec::new();
    let mut seen: IndexSet<String> = IndexSet::new();
    for page in pages {
        for row in page {
            let key = leaderboard_name_key(Some(&row.name));
            if key.is_empty() || seen.contains(&key) {
                continue;
            }
            seen.insert(key);
            merged.push(row.clone());
        }
    }
    merged
}

/// 顺序抓取一个区的多页：某页失败或不足一页即停（后续页无意义）。
///
/// 至少一页成功即返回已得行；全部失败返回 `None`。
#[must_use]
pub fn fetch_bg_leaderboard_region(
    http: &dyn HttpClient,
    region: &str,
    max_pages: u32,
) -> Option<Vec<BgLeaderboardRow>> {
    let mut pages: Vec<Vec<BgLeaderboardRow>> = Vec::new();
    let mut any_ok = false;
    for page in 1..=max_pages.max(1) {
        let req = HttpRequest::new(
            bg_leaderboard_url(region, page),
            PAGE_MAX_BYTES,
            Duration::from_millis(PAGE_TIMEOUT_MS),
        );
        let Ok(json) = http.fetch_json_limited(&req) else {
            break;
        };
        let rows = parse_bg_leaderboard_rows(&json);
        any_ok = true;
        let last_page = rows.len() < BG_LEADERBOARD_PAGE_SIZE;
        pages.push(rows);
        if last_page {
            break;
        }
    }
    any_ok.then(|| merge_bg_leaderboard_rows(&pages))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::http_client::StubHttpClient;
    use serde_json::json;

    fn page(names: &[(&str, i64)]) -> Value {
        json!({ "leaderboard": { "rows": names.iter().enumerate().map(|(i, (n, r))| {
            json!({ "accountid": n, "rating": r, "rank": i + 1 })
        }).collect::<Vec<_>>() } })
    }

    #[test]
    fn url_clamps_page_range() {
        assert!(bg_leaderboard_url("US", 1).ends_with("page=1"));
        assert!(bg_leaderboard_url("CN", 99).ends_with("page=4"));
        assert!(bg_leaderboard_url("EU", 0).ends_with("page=1"));
    }

    #[test]
    fn parse_skips_bad_rows_and_rounds_rating() {
        let rows = parse_bg_leaderboard_rows(&json!({ "leaderboard": { "rows": [
            { "accountid": "  Foo  ", "rating": 15_000.6, "rank": 1.9 },
            { "accountid": "", "rating": 100 },
            { "accountid": "Bad", "rating": 0 },
            { "accountid": "NoRating" },
            "nope"
        ] } }));
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].name, "Foo");
        assert_eq!(rows[0].rating, 15_001);
        assert_eq!(rows[0].rank, Some(1));
        assert!(parse_bg_leaderboard_rows(&json!({})).is_empty());
    }

    #[test]
    fn name_key_strips_discriminator() {
        assert_eq!(leaderboard_name_key(Some("Foo#1234")), "foo");
        assert_eq!(leaderboard_name_key(Some("  Bar  ")), "bar");
        assert_eq!(leaderboard_name_key(None), "");
        assert_eq!(leaderboard_name_key(Some("")), "");
    }

    #[test]
    fn match_is_approx_unless_full_battletag_matches() {
        let rows = parse_bg_leaderboard_rows(&page(&[("Foo", 15_000)]));
        let index = leaderboard_index(&rows);
        let hit = match_leaderboard_name(&index, Some("Foo#1234")).expect("hit");
        assert_eq!(
            hit.kind,
            BgLeaderboardMatchKind::Approx,
            "榜单不带 # 时只能是疑似"
        );
        assert_eq!(hit.dupes, 1);
        // 完整 BattleTag 逐字符相同才算 exact
        let full_rows = parse_bg_leaderboard_rows(&page(&[("Foo#1234", 15_000)]));
        let full_index = leaderboard_index(&full_rows);
        let exact = match_leaderboard_name(&full_index, Some("Foo#1234")).expect("hit");
        assert_eq!(exact.kind, BgLeaderboardMatchKind::Exact);
        assert!(match_leaderboard_name(&index, Some("Nobody")).is_none());
    }

    #[test]
    fn duplicate_names_are_counted_and_never_exact() {
        let rows = parse_bg_leaderboard_rows(&page(&[("Foo#1234", 15_000), ("Foo#5678", 14_000)]));
        let index = leaderboard_index(&rows);
        let hit = match_leaderboard_name(&index, Some("Foo#1234")).expect("hit");
        assert_eq!(hit.dupes, 2);
        assert_eq!(
            hit.kind,
            BgLeaderboardMatchKind::Approx,
            "跨区重名只能算疑似"
        );
        assert_eq!(hit.row.rating, 15_000, "同名取榜单顺序第一条");
    }

    #[test]
    fn lookup_dedupes_by_normalized_name() {
        let rows = parse_bg_leaderboard_rows(&page(&[("Foo", 15_000), ("Bar", 14_000)]));
        let out = lookup_opp_mmr(
            &rows,
            &[
                Some("Foo#1".into()),
                Some("foo#2".into()),
                Some("Bar".into()),
                None,
            ],
        );
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].name, "Foo");
        assert_eq!(out[0].approx, Some(true));
    }

    #[test]
    fn merge_keeps_first_occurrence_across_pages() {
        let a = parse_bg_leaderboard_rows(&page(&[("Foo", 15_000)]));
        let b = parse_bg_leaderboard_rows(&page(&[("foo", 9_000), ("Baz", 8_000)]));
        let merged = merge_bg_leaderboard_rows(&[a, b]);
        assert_eq!(merged.len(), 2);
        assert_eq!(merged[0].rating, 15_000);
    }

    #[test]
    fn region_fetch_stops_on_short_page() {
        let stub = StubHttpClient::new();
        let full: Vec<(&str, i64)> = (0..BG_LEADERBOARD_PAGE_SIZE)
            .map(|i| (["A", "B", "C", "D", "E"][i % 5], 15_000 - i as i64))
            .collect();
        stub.route_json(bg_leaderboard_url("US", 1), &page(&full));
        stub.route_json(bg_leaderboard_url("US", 2), &page(&[("Late", 100)]));
        let rows = fetch_bg_leaderboard_region(&stub, "US", 4).expect("rows");
        assert!(rows.iter().any(|r| r.name == "Late"));
        assert_eq!(
            stub.call_count(&bg_leaderboard_url("US", 3)),
            0,
            "第 2 页不满即停"
        );
    }

    #[test]
    fn region_fetch_returns_none_when_first_page_fails() {
        let stub = StubHttpClient::new();
        stub.route_status(bg_leaderboard_url("CN", 1), 503);
        assert!(fetch_bg_leaderboard_region(&stub, "CN", 4).is_none());
    }
}
