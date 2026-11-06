//! 战棋官方榜 MMR（`archive/electron-ts:src/main/bgLeaderboard.ts`）的**纯逻辑**部分。
//!
//! 【真实响应形状】（2026-09-09 实测 hearthstone.blizzard.com，US / CN 均可）：
//! `{ seasonId, leaderboard: { rows: [{ rank, accountid, rating }, …] }, regions, region }`。
//! `accountid` 是 BattleTag 的昵称部分，**不含** `#discriminator`；每页 25 行，无分页元数据。
//! Power.log 里的玩家名是完整 BattleTag（`Foo#1234`），因此匹配按 `#` 前昵称归一（B-03）。
//! 代价：昵称跨区 / 同区都可能重名；重名时认不出是谁，不给分数（[`lookup_opp_mmr`]）。
//!
//! **未移植**：`fetchBgLeaderboardRegion`（含 HTTP 取页，属 IO，归 hm-app）。
//! 它的循环口径（逐页抓、某页失败或不足一页即停、至少一页成功才算成功）在
//! [`BG_LEADERBOARD_PAGE_SIZE`] / [`BG_LEADERBOARD_MAX_PAGES`] / [`bg_leaderboard_url`]
//! 三项常量与函数上，调用方按同样规则循环即可。

use crate::types::BgOppMmrVM;

/// 官方榜分区，按 TS 声明序。
pub const BG_LEADERBOARD_REGIONS: [&str; 4] = ["US", "EU", "AP", "CN"];

/// 每页固定 25 行（实测）；少于 25 行即视为最后一页。
pub const BG_LEADERBOARD_PAGE_SIZE: usize = 25;

/// 每区最多抓取的页数（B-23）：对暴雪官网的请求预算，2026-09 收窄到 4 页 / 区。
pub const BG_LEADERBOARD_MAX_PAGES: i64 = 4;

/// 单次解析保留的最大行数（TS `out.length >= 200` 的上界）。
const BG_LEADERBOARD_MAX_ROWS: usize = 200;

/// 榜单一行。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct BgLeaderboardRow {
    pub name: String,
    pub rating: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rank: Option<i64>,
}

/// 匹配确定性（B9）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BgLeaderboardMatchKind {
    /// 榜单行名与 Power.log 的完整 BattleTag（含 `#discriminator`）逐字符相同
    Exact,
    /// 只按 `#` 前的昵称匹配上。实测公开榜的 `accountid` 本就不带 `#`，现实中几乎全是它
    Approx,
}

/// 一次命中。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BgLeaderboardMatch {
    pub row: BgLeaderboardRow,
    pub kind: BgLeaderboardMatchKind,
    /// 同一归一昵称在榜单里的行数；>1 说明重名（跨区或同区）
    pub dupes: usize,
}

/// 某区某页的单人榜 URL；`page` 夹在 `1..=BG_LEADERBOARD_MAX_PAGES`。
#[must_use]
pub fn bg_leaderboard_url(region: &str, page: i64) -> String {
    bg_leaderboard_url_for(region, page, false)
}

/// 某区某页的 URL，按模式选榜（B3-11）：Duo 是另一张榜 `leaderboardId=battlegroundsduo`
/// （2026-09 实查，与单人榜头名分数 23721 vs 18027，不是同一张）。
#[must_use]
pub fn bg_leaderboard_url_for(region: &str, page: i64, duo: bool) -> String {
    let p = page.clamp(1, BG_LEADERBOARD_MAX_PAGES);
    let board = if duo {
        "battlegroundsduo"
    } else {
        "battlegrounds"
    };
    format!(
        "https://hearthstone.blizzard.com/en-us/api/community/leaderboardsData?region={region}&leaderboardId={board}&page={p}"
    )
}

/// 解析 `leaderboardsData` 响应里的行。形状不对 / 字段不合法的行整条丢弃。
///
/// 对应 TS `parseBgLeaderboardRows`：名字非空且 ≤64 字符，`rating` 有限且 >0
/// （四舍五入取整），`rank` 有限且 >0 才保留（向下取整）。
#[must_use]
pub fn parse_bg_leaderboard_rows(json: &serde_json::Value) -> Vec<BgLeaderboardRow> {
    let Some(rows) = json
        .get("leaderboard")
        .and_then(|b| b.get("rows"))
        .and_then(serde_json::Value::as_array)
    else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for row in rows {
        let Some(name) = row.get("accountid").and_then(serde_json::Value::as_str) else {
            continue;
        };
        let name = name.trim();
        // TS 的 `name.length > 64` 数的是 UTF-16 码元；战网名是 3–12 个字符，
        // 这里用码点数，落差只会出现在远超上限的构造输入上。
        if name.is_empty() || name.chars().count() > 64 {
            continue;
        }
        let Some(rating) = row.get("rating").and_then(serde_json::Value::as_f64) else {
            continue;
        };
        if !rating.is_finite() || rating <= 0.0 {
            continue;
        }
        let rank = row
            .get("rank")
            .and_then(serde_json::Value::as_f64)
            .filter(|r| r.is_finite() && *r > 0.0)
            .map(|r| r.floor() as i64);
        out.push(BgLeaderboardRow {
            name: name.to_string(),
            rating: js_round(rating),
            rank,
        });
        if out.len() >= BG_LEADERBOARD_MAX_ROWS {
            break;
        }
    }
    out
}

/// 匹配键：去掉 `#discriminator`、去首尾空白、小写。
///
/// 榜单 `accountid` 本就无 `#`，Power.log 的 `Foo#1234` 归一后同为 `foo`。
#[must_use]
pub fn leaderboard_name_key(raw_name: &str) -> String {
    let head = match raw_name.find('#') {
        Some(at) => &raw_name[..at],
        None => raw_name,
    };
    head.trim().to_lowercase()
}

/// 榜单索引：归一昵称 → （首行, 重名行数）。
///
/// 对应 TS `leaderboardIndex`（TS 用 `WeakMap` 按数组身份缓存；Rust 侧由调用方持有本结构）。
#[derive(Debug, Clone, Default)]
pub struct LeaderboardIndex {
    entries: indexmap::IndexMap<String, (BgLeaderboardRow, usize)>,
}

impl LeaderboardIndex {
    /// 建索引：同名取榜单顺序里的第一条，但把重名数记下来（B9）。
    #[must_use]
    pub fn build(rows: &[BgLeaderboardRow]) -> Self {
        let mut entries: indexmap::IndexMap<String, (BgLeaderboardRow, usize)> =
            indexmap::IndexMap::new();
        for row in rows {
            let key = leaderboard_name_key(&row.name);
            if key.is_empty() {
                continue;
            }
            match entries.get_mut(&key) {
                Some(entry) => entry.1 += 1,
                None => {
                    entries.insert(key, (row.clone(), 1));
                }
            }
        }
        Self { entries }
    }

    /// 按 Power.log 的原始玩家名查一条（`rawName` 可带 `#discriminator`）。
    #[must_use]
    pub fn match_name(&self, raw_name: &str) -> Option<BgLeaderboardMatch> {
        let want = leaderboard_name_key(raw_name);
        if want.is_empty() {
            return None;
        }
        let (row, dupes) = self.entries.get(&want)?;
        let full = raw_name.trim().to_lowercase();
        let exact = *dupes == 1 && full.contains('#') && row.name.trim().to_lowercase() == full;
        Some(BgLeaderboardMatch {
            row: row.clone(),
            kind: if exact {
                BgLeaderboardMatchKind::Exact
            } else {
                BgLeaderboardMatchKind::Approx
            },
            dupes: *dupes,
        })
    }
}

/// 一组玩家名 → `BgVM.oppMmr`，按玩家首次出现的顺序。昵称只有在两头都唯一时才给分数：榜单里这个昵称只有一行，
/// 本局也只有一名玩家用这个昵称（同一个完整名重复出现算同一人）；否则认不出是谁，不给。
#[must_use]
pub fn lookup_opp_mmr(rows: &[BgLeaderboardRow], names: &[Option<String>]) -> Vec<BgOppMmrVM> {
    let index = LeaderboardIndex::build(rows);
    // 归一昵称 → (本局第一次出现的原始名, 本局有不止一名玩家用它)
    let mut lobby: indexmap::IndexMap<String, (&str, bool)> = indexmap::IndexMap::new();
    for name in names.iter().flatten() {
        let key = leaderboard_name_key(name);
        if key.is_empty() {
            continue;
        }
        match lobby.get_mut(&key) {
            Some((first, shared)) => {
                *shared |= first.trim().to_lowercase() != name.trim().to_lowercase();
            }
            None => {
                lobby.insert(key, (name.as_str(), false));
            }
        }
    }
    lobby
        .into_values()
        .filter(|(_, shared)| !shared)
        .filter_map(|(name, _)| index.match_name(name))
        .filter(|hit| hit.dupes == 1)
        .map(|hit| BgOppMmrVM {
            name: hit.row.name,
            rating: hit.row.rating,
            rank: hit.row.rank,
            approx: None,
        })
        .collect()
}

/// 合并多区多页：按出现顺序保留每一行（丢掉昵称为空的）。重名行不去重，[`LeaderboardIndex`] 靠它们数出重名。
#[must_use]
pub fn merge_bg_leaderboard_rows(pages: &[Vec<BgLeaderboardRow>]) -> Vec<BgLeaderboardRow> {
    pages
        .iter()
        .flatten()
        .filter(|row| !leaderboard_name_key(&row.name).is_empty())
        .cloned()
        .collect()
}

/// JS `Math.round`：`.5` 一律向 +∞（与 Rust 的 `round()` 在负半轴不同）。
/// 评分恒为正，这里仍按 JS 口径写死，免得日后被别处复用时踩到。
fn js_round(x: f64) -> i64 {
    (x + 0.5).floor() as i64
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn rows() -> Vec<BgLeaderboardRow> {
        parse_bg_leaderboard_rows(&json!({
            "leaderboard": { "rows": [
                { "rank": 1, "accountid": "Alpha", "rating": 16000.4 },
                { "rank": 2, "accountid": " Beta ", "rating": 15500 },
                { "rank": 3, "accountid": "alpha", "rating": 15000 },
                { "rank": 0, "accountid": "NoRank", "rating": 14000 },
                { "accountid": "", "rating": 13000 },
                { "accountid": "Zero", "rating": 0 }
            ] }
        }))
    }

    #[test]
    fn parses_and_sanitizes_rows() {
        let parsed = rows();
        assert_eq!(parsed.len(), 4);
        assert_eq!(parsed[0].rating, 16000, "rating 四舍五入");
        assert_eq!(parsed[1].name, "Beta", "accountid 去首尾空白");
        assert_eq!(parsed[3].rank, None, "rank<=0 不保留");
        assert!(parse_bg_leaderboard_rows(&json!({ "leaderboard": {} })).is_empty());
        assert!(parse_bg_leaderboard_rows(&json!(7)).is_empty());
    }

    #[test]
    fn name_key_strips_discriminator() {
        assert_eq!(leaderboard_name_key("Foo#1234"), "foo");
        assert_eq!(leaderboard_name_key("  Bar  "), "bar");
        assert_eq!(leaderboard_name_key(""), "");
    }

    /// B9：完整 BattleTag 逐字符相同且不重名才算 exact，其余都是只按昵称命中。
    #[test]
    fn exact_requires_full_battletag_and_no_dupes() {
        let index = LeaderboardIndex::build(&rows());
        let hit = index.match_name("Alpha#1234").expect("命中");
        assert_eq!(hit.dupes, 2, "alpha / Alpha 归一后重名");
        assert_eq!(hit.kind, BgLeaderboardMatchKind::Approx);

        let single = vec![BgLeaderboardRow {
            name: "Gamma#9".into(),
            rating: 9000,
            rank: Some(4),
        }];
        let index = LeaderboardIndex::build(&single);
        assert_eq!(
            index.match_name("Gamma#9").expect("命中").kind,
            BgLeaderboardMatchKind::Exact
        );
        // 不带 # 的查询即便逐字符相同也只算按昵称命中
        assert_eq!(
            index.match_name("Gamma").expect("命中").kind,
            BgLeaderboardMatchKind::Approx
        );
    }

    /// 自 hm-data 侧重复实现并入（TD-01）：单次响应最多留 200 行；同名取榜单顺序第一条。
    #[test]
    fn parse_caps_each_response_at_two_hundred_rows() {
        let source = (0..205)
            .map(|i| json!({ "accountid": format!("Player{i}"), "rating": 10_000 + i }))
            .collect::<Vec<_>>();
        let rows = parse_bg_leaderboard_rows(&json!({ "leaderboard": { "rows": source } }));
        assert_eq!(rows.len(), 200);
        assert_eq!(rows.first().expect("first").name, "Player0");
        assert_eq!(rows.last().expect("last").name, "Player199");
    }

    #[test]
    fn duplicate_names_keep_first_row() {
        let index = LeaderboardIndex::build(&rows());
        let hit = index.match_name("alpha").expect("命中");
        assert_eq!(hit.row.rating, 16000, "同名取榜单顺序第一条");
        assert!(index.match_name("Nobody").is_none());
        assert!(index.match_name("").is_none());
    }

    fn row(name: &str, rating: i64) -> BgLeaderboardRow {
        BgLeaderboardRow {
            name: name.into(),
            rating,
            rank: None,
        }
    }

    fn names(list: &[&str]) -> Vec<Option<String>> {
        list.iter().map(|n| Some((*n).to_string())).collect()
    }

    /// 昵称两头都唯一才给分数，也不标 `approx`：榜单重名（alpha / Alpha）不给；本局两名玩家同昵称不给；
    /// 同一个完整名重复出现算同一人。
    #[test]
    fn lookup_gives_scores_only_for_unique_nicknames() {
        let list = vec![
            Some("Alpha#1".to_string()),
            None,
            Some("Beta".to_string()),
            Some("Nobody".to_string()),
        ];
        let out = lookup_opp_mmr(&rows(), &list);
        assert_eq!(out.len(), 1, "alpha 在榜单里有两行，认不出是谁");
        assert_eq!(out[0].name, "Beta");
        assert_eq!(out[0].rating, 15500);
        assert_eq!(out[0].approx, None);

        let board = vec![row("Gamma", 9000), row("Delta", 8000)];
        let out = lookup_opp_mmr(&board, &names(&["Gamma#1", "gamma#2", "Delta#7"]));
        let got: Vec<&str> = out.iter().map(|m| m.name.as_str()).collect();
        assert_eq!(got, ["Delta"], "本局两名 gamma：榜单那一行对不上人");

        let out = lookup_opp_mmr(&board, &names(&["Gamma#1", " gamma#1 ", "Delta#7"]));
        let got: Vec<(&str, i64)> = out.iter().map(|m| (m.name.as_str(), m.rating)).collect();
        assert_eq!(
            got,
            [("Gamma", 9000), ("Delta", 8000)],
            "同一人重复出现只给一次"
        );
    }

    /// 合并不去重：跨页 / 跨区的重名行都留着，索引据此数出重名，查分时不给。
    #[test]
    fn merge_keeps_every_row_so_cross_region_dupes_are_counted() {
        let us = vec![row("Dup", 100)];
        let eu = vec![row("dup", 200), row("Other", 300), row("  ", 50)];
        let merged = merge_bg_leaderboard_rows(&[us, eu]);
        let got: Vec<(&str, i64)> = merged.iter().map(|r| (r.name.as_str(), r.rating)).collect();
        assert_eq!(
            got,
            [("Dup", 100), ("dup", 200), ("Other", 300)],
            "空昵称丢掉"
        );
        let index = LeaderboardIndex::build(&merged);
        assert_eq!(index.match_name("Dup#1").expect("命中").dupes, 2);
        let out = lookup_opp_mmr(&merged, &names(&["Dup#1", "Other#2"]));
        let got: Vec<&str> = out.iter().map(|m| m.name.as_str()).collect();
        assert_eq!(got, ["Other"]);
    }

    #[test]
    fn url_clamps_page() {
        assert!(bg_leaderboard_url("US", 0).ends_with("page=1"));
        assert!(bg_leaderboard_url("CN", 99).ends_with("page=4"));
        assert!(bg_leaderboard_url("EU", 2).contains("region=EU"));
        // B3-11：Duo 局查 Duo 榜
        assert!(bg_leaderboard_url("EU", 1).contains("leaderboardId=battlegrounds&"));
        assert!(bg_leaderboard_url_for("EU", 1, true).contains("leaderboardId=battlegroundsduo&"));
        assert_eq!(BG_LEADERBOARD_REGIONS.len(), 4);
        assert_eq!(BG_LEADERBOARD_PAGE_SIZE, 25);
    }
}
