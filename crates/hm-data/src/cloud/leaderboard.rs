//! 战棋官方榜 MMR（`archive/electron-ts:src/main/bgLeaderboard.ts`）：公开 `leaderboardsData`，失败不下伪分。
//!
//! 【真实响应形状】（2026-09-09 实测 hearthstone.blizzard.com，US / CN 均可）：
//! `{ seasonId, leaderboard: { rows: [{ rank, accountid, rating }, …] }, regions, region }`。
//! `accountid` 是 BattleTag 的昵称部分，**不含** `#discriminator`；每页 25 行，无分页元数据。
//!
//! Power.log 里的玩家名是完整 BattleTag（`Foo#1234`），因此匹配按 `#` 前昵称归一（B-03）；
//! 代价（跨区重名）必须上屏：只按昵称匹配上的结果标为 `approx`（UI 显示「疑似」，B9）。

use crate::net::http_client::{HttpClient, HttpRequest};
// 纯逻辑（解析 / 归一 / 索引 / 批量查分）单源在 `hm_core::bg::leaderboard`；本模块只负责出网。
pub use hm_core::bg::leaderboard::{
    bg_leaderboard_url, bg_leaderboard_url_for, leaderboard_name_key, lookup_opp_mmr,
    merge_bg_leaderboard_rows, parse_bg_leaderboard_rows, BgLeaderboardMatch,
    BgLeaderboardMatchKind, BgLeaderboardRow, LeaderboardIndex,
};
use std::time::Duration;

/// 抓取的四个地区。
pub const BG_LEADERBOARD_REGIONS: [&str; 4] = hm_core::bg::leaderboard::BG_LEADERBOARD_REGIONS;
/// 每页固定 25 行（实测）；少于 25 行即视为最后一页。
pub const BG_LEADERBOARD_PAGE_SIZE: usize = hm_core::bg::leaderboard::BG_LEADERBOARD_PAGE_SIZE;
/// 每区最多抓取的页数（B-23）：100 行 / 区 × 4 区 = 16 次请求。
pub const BG_LEADERBOARD_MAX_PAGES: u32 = hm_core::bg::leaderboard::BG_LEADERBOARD_MAX_PAGES as u32;
/// 单页响应上限。
const PAGE_MAX_BYTES: u64 = 512_000;
const PAGE_TIMEOUT_MS: u64 = 8_000;

/// 顺序抓取一个区的多页：某页失败或不足一页即停（后续页无意义）。
///
/// 至少一页成功即返回已得行；全部失败返回 `None`。
#[must_use]
pub fn fetch_bg_leaderboard_region(
    http: &dyn HttpClient,
    region: &str,
    max_pages: u32,
) -> Option<Vec<BgLeaderboardRow>> {
    fetch_bg_leaderboard_region_for(http, region, max_pages, false)
}

/// 同 [`fetch_bg_leaderboard_region`]，按模式选榜（B3-11：Duo 局查 Duo 榜）。
#[must_use]
pub fn fetch_bg_leaderboard_region_for(
    http: &dyn HttpClient,
    region: &str,
    max_pages: u32,
    duo: bool,
) -> Option<Vec<BgLeaderboardRow>> {
    let mut pages: Vec<Vec<BgLeaderboardRow>> = Vec::new();
    let mut any_ok = false;
    for page in 1..=max_pages.max(1) {
        let req = HttpRequest::new(
            bg_leaderboard_url_for(region, i64::from(page), duo),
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
    use serde_json::{json, Value};

    fn page(names: &[(&str, i64)]) -> Value {
        json!({ "leaderboard": { "rows": names.iter().enumerate().map(|(i, (n, r))| {
            json!({ "accountid": n, "rating": r, "rank": i + 1 })
        }).collect::<Vec<_>>() } })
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

    /// B3-11：Duo 局查 Duo 榜（`leaderboardId=battlegroundsduo`），不碰单人榜。
    #[test]
    fn duo_fetch_uses_duo_leaderboard() {
        let stub = StubHttpClient::new();
        stub.route_json(
            bg_leaderboard_url_for("EU", 1, true),
            &page(&[("DuoTop", 23_721)]),
        );
        let rows = fetch_bg_leaderboard_region_for(&stub, "EU", 4, true).expect("rows");
        assert_eq!(rows[0].name, "DuoTop");
        assert_eq!(
            stub.call_count(&bg_leaderboard_url("EU", 1)),
            0,
            "不查单人榜"
        );
    }

    #[test]
    fn region_fetch_returns_none_when_first_page_fails() {
        let stub = StubHttpClient::new();
        stub.route_status(bg_leaderboard_url("CN", 1), 503);
        assert!(fetch_bg_leaderboard_region(&stub, "CN", 4).is_none());
    }
}
