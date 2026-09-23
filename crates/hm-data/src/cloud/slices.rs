//! Firestone 公开统计切片白名单（`archive/electron-ts:src/main/cloudSlices.ts`）。
//!
//! 时间窗来自 Firestone 开发者文档：`last-patch` / `past-seven` / `past-three`（设置与缓存键沿用）。
//! **端点拼写不统一**（2026-09-23 实测）：战棋英雄端点认 `past-seven` / `past-three`；构筑的原型概览 /
//! 原型明细 / 卡组榜端点只认 `past-7` / `past-3`（旧拼写回 403），拼 URL 时经
//! [`constructed_time_url_slug`] 换；竞技场时间窗另有一套（`past-3` / `past-7` / `past-20`），见
//! [`ARENA_TIME_SLICES`]。

use serde::{Deserialize, Serialize};

/// 构筑段位白名单。**不得混用概览 / 明细的段位**。
pub const CONSTRUCTED_RANKS: [&str; 2] = ["legend-diamond", "legend"];
/// 构筑段位默认值。
pub const CONSTRUCTED_RANK: &str = "legend-diamond";

/// 构筑时间窗白名单。
pub const CONSTRUCTED_TIMES: [&str; 3] = ["last-patch", "past-seven", "past-three"];
/// 构筑时间窗默认值。
pub const CONSTRUCTED_TIME: &str = "last-patch";

/// 战棋 MMR 切片白名单（目前只核实 `mmr-100`）。
pub const BG_MMR_SLICES: [&str; 1] = ["mmr-100"];
/// 战棋 MMR 默认值。
pub const BG_MMR_SLICE: &str = "mmr-100";

/// 战棋时间窗白名单。
pub const BG_TIME_SLICES: [&str; 3] = ["last-patch", "past-seven", "past-three"];
/// 战棋时间窗默认值。
pub const BG_TIME_SLICE: &str = "last-patch";

/// 竞技场时间窗白名单（对照 Firestone 18.13.9 + 2026-08-18 实测：五个都 200；
/// 构筑拼写 `past-three` / `past-seven` 仍 403，不得照搬）。
pub const ARENA_TIME_SLICES: [&str; 5] = [
    "last-patch",
    "current-season",
    "past-3",
    "past-7",
    "past-20",
];
/// 竞技场时间窗默认值。
pub const ARENA_TIME_SLICE: &str = "last-patch";

/// Firestone `PatchesConfigService` 同源。
pub const PATCHES_CONFIG_URL: &str =
    "https://static.zerotoheroes.com/hearthstone/data/patches.json";

/// Firestone overlay：`currentArenaMetaPatch.date` 距今不足 3 天则改拉 `past-3`。
const ARENA_PATCH_TOO_RECENT_MS: i64 = 3 * 24 * 60 * 60 * 1000;

/// `patches.json` 里一条补丁的机读信息；`version` 形如 `36.6` / `36.4.2`。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MetaPatchInfo {
    pub number: i64,
    pub date: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
}

fn parse_meta_patch(json: &serde_json::Value, key: &str) -> Option<MetaPatchInfo> {
    let o = json.as_object()?;
    let current = o.get(key)?.as_i64()?;
    let patches = o.get("patches")?.as_array()?;
    let hit = patches
        .iter()
        .find(|row| row.get("number").and_then(serde_json::Value::as_i64) == Some(current))?;
    let date = hit.get("date")?.as_str().filter(|d| !d.trim().is_empty())?;
    let version = hit
        .get("version")
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_owned);
    Some(MetaPatchInfo {
        number: current,
        date: date.to_string(),
        version,
    })
}

/// 竞技场当前统计补丁（overlay 据其 `date` 决定是否改拉 `past-3`）。
#[must_use]
pub fn parse_arena_meta_patch(json: &serde_json::Value) -> Option<MetaPatchInfo> {
    parse_meta_patch(json, "currentArenaMetaPatch")
}

/// 构筑当前统计补丁。
///
/// 原型库过期判定（D12）比的是它的 **`version`**（`36.6`），而不是 `number`
/// ——那是客户端构建号（如 251952），与 `archetypes.json` 的 `36.2` 不在一个数轴上。
#[must_use]
pub fn parse_constructed_meta_patch(json: &serde_json::Value) -> Option<MetaPatchInfo> {
    parse_meta_patch(json, "currentConstructedMetaPatch")
}

/// Firestone `ArenaOverlayDraftStatsService` 时间窗：
/// 用户显式选了非 `last-patch` 则尊重；默认 `last-patch` 且补丁不足 3 天 → `past-3`。
///
/// `patch_date_ms` 为 `None` 表示没有补丁信息（TS 里 `patchDate == null || ''` 或解析失败）。
#[must_use]
pub fn arena_overlay_time_slice(
    user_slice: Option<&str>,
    patch_date_ms: Option<i64>,
    now_ms: i64,
) -> String {
    let user = user_slice.unwrap_or(ARENA_TIME_SLICE);
    if user != "last-patch" {
        return user.to_string();
    }
    let Some(t) = patch_date_ms else {
        return user.to_string();
    };
    if now_ms - t < ARENA_PATCH_TOO_RECENT_MS {
        "past-3".to_string()
    } else {
        "last-patch".to_string()
    }
}

fn pick(allowed: &[&str], value: Option<&str>) -> Option<String> {
    let v = value?;
    allowed.contains(&v).then(|| v.to_string())
}

/// 校验构筑段位。
#[must_use]
pub fn parse_constructed_rank(value: Option<&str>) -> Option<String> {
    pick(&CONSTRUCTED_RANKS, value)
}
/// 校验构筑时间窗。
#[must_use]
pub fn parse_constructed_time(value: Option<&str>) -> Option<String> {
    pick(&CONSTRUCTED_TIMES, value)
}

/// 构筑时间窗 → 构筑统计端点里的拼写（计划外修复，2026-09-23 实测）。
///
/// 设置与缓存键沿用 `past-seven` / `past-three`（R2：不动存档里的值），但构筑的原型概览 / 原型明细 /
/// 卡组榜三个端点只认 `past-7` / `past-3`，旧拼写一律 403——用户选「近 7 天 / 近 3 天」时构筑云统计
/// 整块拿不到数据。`last-patch` 与其它值原样返回。战棋英雄端点认旧拼写，不走这里。
#[must_use]
pub fn constructed_time_url_slug(time: &str) -> &str {
    match time {
        "past-seven" => "past-7",
        "past-three" => "past-3",
        other => other,
    }
}
/// 校验战棋 MMR 切片。
#[must_use]
pub fn parse_bg_mmr_slice(value: Option<&str>) -> Option<String> {
    pick(&BG_MMR_SLICES, value)
}
/// 校验战棋时间窗。
#[must_use]
pub fn parse_bg_time_slice(value: Option<&str>) -> Option<String> {
    pick(&BG_TIME_SLICES, value)
}
/// 校验竞技场时间窗。
#[must_use]
pub fn parse_arena_time_slice(value: Option<&str>) -> Option<String> {
    pick(&ARENA_TIME_SLICES, value)
}

/// 全部云统计切片（TS 的 `CloudSlice`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudSlice {
    pub constructed_rank: String,
    pub constructed_time: String,
    /// 构筑环境。设置页没有这项：由对局 `formatType` 注入，缺省 `standard`。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub constructed_format: Option<String>,
    pub bg_mmr_slice: String,
    pub bg_time_slice: String,
    /// 竞技场时间窗；`last-patch`（默认）会再按补丁龄看是否改 `past-3`。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub arena_time_slice: Option<String>,
}

impl Default for CloudSlice {
    fn default() -> Self {
        default_cloud_slice()
    }
}

/// 出厂切片（TS 的 `defaultCloudSlice`）。
#[must_use]
pub fn default_cloud_slice() -> CloudSlice {
    CloudSlice {
        constructed_rank: CONSTRUCTED_RANK.to_string(),
        constructed_time: CONSTRUCTED_TIME.to_string(),
        constructed_format: None,
        bg_mmr_slice: BG_MMR_SLICE.to_string(),
        bg_time_slice: BG_TIME_SLICE.to_string(),
        arena_time_slice: Some(ARENA_TIME_SLICE.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn patches() -> serde_json::Value {
        json!({
            "currentArenaMetaPatch": 251_952,
            "currentConstructedMetaPatch": 251_900,
            "patches": [
                { "number": 251_952, "date": "2026-09-01T00:00:00Z", "version": " 36.6 " },
                { "number": 251_900, "date": "2026-08-01T00:00:00Z" }
            ]
        })
    }

    #[test]
    fn meta_patch_reads_version_and_trims() {
        let arena = parse_arena_meta_patch(&patches()).expect("arena");
        assert_eq!(arena.number, 251_952);
        assert_eq!(arena.version.as_deref(), Some("36.6"));
        let constructed = parse_constructed_meta_patch(&patches()).expect("constructed");
        assert_eq!(constructed.date, "2026-08-01T00:00:00Z");
        assert!(constructed.version.is_none(), "缺 version 不得伪造");
    }

    #[test]
    fn meta_patch_rejects_missing_or_unmatched() {
        assert!(parse_arena_meta_patch(&json!({})).is_none());
        assert!(parse_arena_meta_patch(&json!({
            "currentArenaMetaPatch": 1, "patches": [{ "number": 2, "date": "x" }]
        }))
        .is_none());
        assert!(parse_arena_meta_patch(&json!({
            "currentArenaMetaPatch": 1, "patches": [{ "number": 1, "date": "  " }]
        }))
        .is_none());
    }

    #[test]
    fn arena_overlay_switches_to_past3_for_fresh_patch() {
        let now = 1_000_000_000_000i64;
        let fresh = now - 24 * 60 * 60 * 1000; // 1 天前
        let old = now - 10 * 24 * 60 * 60 * 1000;
        assert_eq!(arena_overlay_time_slice(None, Some(fresh), now), "past-3");
        assert_eq!(arena_overlay_time_slice(None, Some(old), now), "last-patch");
        assert_eq!(arena_overlay_time_slice(None, None, now), "last-patch");
        assert_eq!(
            arena_overlay_time_slice(Some("past-20"), Some(fresh), now),
            "past-20",
            "用户显式选择不被覆盖"
        );
    }

    #[test]
    fn slice_validators_reject_unlisted_values() {
        assert_eq!(
            parse_constructed_rank(Some("legend")).as_deref(),
            Some("legend")
        );
        assert!(parse_constructed_rank(Some("bronze")).is_none());
        assert!(
            parse_constructed_time(Some("past-3")).is_none(),
            "构筑不认竞技场拼写"
        );
        assert_eq!(
            parse_arena_time_slice(Some("past-3")).as_deref(),
            Some("past-3")
        );
        assert!(parse_arena_time_slice(Some("past-three")).is_none());
        assert_eq!(
            parse_bg_mmr_slice(Some("mmr-100")).as_deref(),
            Some("mmr-100")
        );
        assert!(parse_bg_time_slice(None).is_none());
    }

    /// 计划外修复：构筑端点的时间窗拼写（设置里的旧拼写对构筑端点回 403）。
    #[test]
    fn constructed_time_url_slug_maps_to_endpoint_spelling() {
        assert_eq!(constructed_time_url_slug("past-seven"), "past-7");
        assert_eq!(constructed_time_url_slug("past-three"), "past-3");
        assert_eq!(constructed_time_url_slug("last-patch"), "last-patch");
        // 设置白名单里的每个值都映射到构筑端点认的拼写（不再出现 past-seven / past-three）
        for t in CONSTRUCTED_TIMES {
            let slug = constructed_time_url_slug(t);
            assert!(
                ["last-patch", "past-7", "past-3"].contains(&slug),
                "{t} → {slug}"
            );
        }
    }

    #[test]
    fn default_slice_matches_ts() {
        let s = default_cloud_slice();
        assert_eq!(s.constructed_rank, "legend-diamond");
        assert_eq!(s.constructed_time, "last-patch");
        assert_eq!(s.bg_mmr_slice, "mmr-100");
        assert_eq!(s.arena_time_slice.as_deref(), Some("last-patch"));
        assert!(s.constructed_format.is_none());
    }
}
