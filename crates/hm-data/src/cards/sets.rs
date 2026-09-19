//! 标准 / 竞技场卡池的运行期派生（`src/main/cardSets.ts`）。
//!
//! 派生 + 回落：标准取官网卡牌库 `?set=standard` 的 dbfId 回查本地卡表 set 码；
//! 竞技场复用已抓的 Firestone 发现池卡 id 反推。派生失败一律回落 `cards.rs` 的常量。
//!
//! # 磁盘格式
//!
//! `<cacheDir>/card-sets-v1.json`：`{ v: 1, build?: number, standard?: string[], arena?: string[] }`，
//! 两个列表写盘前都排序（TS `[...set].sort()`）。与 TS 逐字节兼容。

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// 缓存格式版本。
pub const CARD_SETS_CACHE_VERSION: i64 = 1;

/// 标准派生的最低命中数（实测可收藏 1200+）。
pub const STANDARD_SETS_MIN_MATCHED: usize = 400;
/// 竞技场派生的最低命中数（实测发现池数千张）。
pub const ARENA_SETS_MIN_MATCHED: usize = 150;
/// 派生结果的系列数下限。
pub const CARD_SETS_MIN_DISTINCT: usize = 3;
const CARD_SETS_MAX_DISTINCT: usize = 20;

/// 当前生效卡池的来源。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CardSetsSource {
    Derived,
    Cache,
    #[default]
    Builtin,
}

/// [`derive_sets_from`] 的结果（TS 的 `CardSetsDeriveResult` 判别联合）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CardSetsDeriveResult {
    Ok {
        /// 已排序的系列码。
        sets: Vec<String>,
        /// 回查到 set 码的卡数（诊断用）。
        matched: usize,
    },
    Rejected {
        reason: String,
        matched: usize,
    },
}

impl CardSetsDeriveResult {
    /// 命中数（两个分支都有）。
    #[must_use]
    pub fn matched(&self) -> usize {
        match self {
            Self::Ok { matched, .. } | Self::Rejected { matched, .. } => *matched,
        }
    }
}

/// 由「一组卡」反推系列集合（TS 的 `deriveSetsFrom`）。
///
/// `set_of` 回查不到的卡直接跳过——本地卡表比上游旧一个补丁时，新卡查不到很正常，
/// 闸门看的是命中数而不是缺口数。
pub fn derive_sets_from<T, I, F>(
    items: I,
    mut set_of: F,
    min_matched: usize,
) -> CardSetsDeriveResult
where
    I: IntoIterator<Item = T>,
    F: FnMut(&T) -> Option<String>,
{
    let mut sets: indexmap::IndexSet<String> = indexmap::IndexSet::new();
    let mut matched = 0usize;
    for item in items {
        let Some(set) = set_of(&item).filter(|s| !s.is_empty()) else {
            continue;
        };
        matched += 1;
        sets.insert(set);
    }
    if matched < min_matched {
        return CardSetsDeriveResult::Rejected {
            reason: format!("matched {matched} < {min_matched}"),
            matched,
        };
    }
    if sets.len() < CARD_SETS_MIN_DISTINCT || sets.len() > CARD_SETS_MAX_DISTINCT {
        return CardSetsDeriveResult::Rejected {
            reason: format!("distinct sets {} out of range", sets.len()),
            matched,
        };
    }
    let mut out: Vec<String> = sets.into_iter().collect();
    out.sort();
    CardSetsDeriveResult::Ok { sets: out, matched }
}

/* ---------------- 官网卡牌库：当前标准合法卡 ---------------- */

/// 与 `officialCards` 同一个公开端点；`set=standard` 由暴雪按轮换维护。
const OFFICIAL_CARDS_API: &str = "https://hearthstone.blizzard.com/en-us/api/cards";
const OFFICIAL_STANDARD_PAGE_SIZE: u32 = 500;
const OFFICIAL_STANDARD_MAX_PAGES: i64 = 8;
/// 单页体积上限。
pub const OFFICIAL_STANDARD_MAX_BYTES: u64 = 8 * 1024 * 1024;

/// 官网 `?set=standard` 第 `page` 页的 URL（逐字符与 TS 一致）。
#[must_use]
pub fn official_standard_page_url(page: u32) -> String {
    format!(
        "{OFFICIAL_CARDS_API}?set=standard&collectible=1&locale=en_US\
&pageSize={OFFICIAL_STANDARD_PAGE_SIZE}&page={page}"
    )
}

/// 一页官网卡表的解析结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OfficialCardsPage {
    pub dbf_ids: Vec<i64>,
    pub page_count: i64,
}

/// 解析一页官网卡表；结构不符返回 `None`（调用方视为派生失败，回落常量）。
#[must_use]
pub fn parse_official_cards_page(json: &Value) -> Option<OfficialCardsPage> {
    let o = json.as_object()?;
    let cards = o.get("cards")?.as_array()?;
    let page_count = o
        .get("pageCount")
        .and_then(Value::as_i64)
        .filter(|n| *n > 0)
        .unwrap_or(1);
    let mut dbf_ids = Vec::with_capacity(cards.len());
    for item in cards {
        let obj = item.as_object()?;
        let id = obj.get("id").and_then(Value::as_i64).filter(|n| *n > 0)?;
        dbf_ids.push(id);
    }
    Some(OfficialCardsPage {
        dbf_ids,
        page_count: page_count.min(OFFICIAL_STANDARD_MAX_PAGES),
    })
}

/* ---------------- 磁盘缓存 ---------------- */

/// `<cacheDir>/card-sets-v1.json` 的正文。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct CardSetsCache {
    pub v: i64,
    /// 派生时的 HearthstoneJSON build；build 未变就不必重新派生。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub build: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub standard: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub arena: Option<Vec<String>>,
}

fn sanitize_set_list(v: Option<&Value>) -> Option<Vec<String>> {
    let arr = v?.as_array()?;
    if arr.len() < CARD_SETS_MIN_DISTINCT || arr.len() > CARD_SETS_MAX_DISTINCT {
        return None;
    }
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        let s = item.as_str()?;
        if s.is_empty() || s.len() > 64 {
            return None;
        }
        out.push(s.to_string());
    }
    Some(out)
}

/// 解析 `card-sets-v1.json`；版本不符、两个列表都非法时返回 `None`。
#[must_use]
pub fn decode_card_sets_cache(text: &str) -> Option<CardSetsCache> {
    let parsed: Value = serde_json::from_str(text).ok()?;
    let o = parsed.as_object()?;
    if o.get("v").and_then(Value::as_i64) != Some(CARD_SETS_CACHE_VERSION) {
        return None;
    }
    let build = o.get("build").and_then(Value::as_i64).filter(|n| *n > 0);
    let standard = sanitize_set_list(o.get("standard"));
    let arena = sanitize_set_list(o.get("arena"));
    if standard.is_none() && arena.is_none() {
        return None;
    }
    Some(CardSetsCache {
        v: CARD_SETS_CACHE_VERSION,
        build,
        standard,
        arena,
    })
}

/* ---------------- 诊断 ---------------- */

/// 单个卡池的来源与派生诊断（状态页 / 测试）。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CardSetsPoolStatus {
    pub source: CardSetsSource,
    /// 当前生效的系列码（已排序）。
    pub sets: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub matched: Option<i64>,
    /// 最近一次派生失败的原因。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
    /// 累计派生失败次数。
    pub failures: i64,
}

/// 两套卡池的诊断（TS 的 `CardSetsStatus`）。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct CardSetsStatus {
    pub standard: CardSetsPoolStatus,
    pub arena: CardSetsPoolStatus,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn derive_needs_enough_matches_and_sane_distinct_count() {
        let ids: Vec<i64> = (0..500).collect();
        let ok = derive_sets_from(
            ids.clone(),
            |i| Some(format!("SET_{}", i % 5)),
            STANDARD_SETS_MIN_MATCHED,
        );
        match &ok {
            CardSetsDeriveResult::Ok { sets, matched } => {
                assert_eq!(matched, &500);
                assert_eq!(sets.len(), 5);
                assert!(sets.windows(2).all(|w| w[0] <= w[1]), "必须排序");
            }
            other => panic!("应派生成功：{other:?}"),
        }
        // 命中太少
        assert!(matches!(
            derive_sets_from(vec![1i64, 2], |_| Some("A".into()), 10),
            CardSetsDeriveResult::Rejected { .. }
        ));
        // 系列数越界
        assert!(matches!(
            derive_sets_from(ids.clone(), |i| Some(format!("SET_{i}")), 100),
            CardSetsDeriveResult::Rejected { .. }
        ));
        assert!(matches!(
            derive_sets_from(ids, |_| Some("ONE".into()), 100),
            CardSetsDeriveResult::Rejected { .. }
        ));
    }

    #[test]
    fn derive_skips_unresolvable_cards() {
        let r = derive_sets_from(
            vec![1i64, 2, 3, 4],
            |i| match i {
                1 => Some("A".into()),
                2 => Some("B".into()),
                3 => Some("C".into()),
                _ => None,
            },
            3,
        );
        assert_eq!(r.matched(), 3);
        assert!(matches!(r, CardSetsDeriveResult::Ok { .. }));
    }

    #[test]
    fn official_page_url_matches_ts() {
        assert_eq!(
            official_standard_page_url(2),
            "https://hearthstone.blizzard.com/en-us/api/cards?set=standard&collectible=1&locale=en_US&pageSize=500&page=2"
        );
    }

    #[test]
    fn official_page_parse_and_clamp() {
        let page = parse_official_cards_page(&json!({
            "pageCount": 99,
            "cards": [{ "id": 1 }, { "id": 2 }]
        }))
        .expect("parse");
        assert_eq!(page.dbf_ids, vec![1, 2]);
        assert_eq!(page.page_count, 8, "pageCount 钳到 8");
        assert!(parse_official_cards_page(&json!({ "cards": [{ "id": 0 }] })).is_none());
        assert!(parse_official_cards_page(&json!({})).is_none());
        assert_eq!(
            parse_official_cards_page(&json!({ "cards": [] }))
                .expect("empty ok")
                .page_count,
            1
        );
    }

    #[test]
    fn cache_decode_rejects_bad_versions_and_lists() {
        let text = r#"{"v":1,"build":251952,"standard":["A","B","C"],"arena":["D","E","F"]}"#;
        let cache = decode_card_sets_cache(text).expect("decode");
        assert_eq!(cache.build, Some(251_952));
        assert_eq!(cache.standard.as_deref().map(<[String]>::len), Some(3));
        assert!(decode_card_sets_cache(r#"{"v":2,"standard":["A","B","C"]}"#).is_none());
        assert!(
            decode_card_sets_cache(r#"{"v":1,"standard":["A"]}"#).is_none(),
            "少于 3 个拒"
        );
        assert!(decode_card_sets_cache(r#"{"v":1}"#).is_none());
    }

    #[test]
    fn cache_serializes_without_absent_fields() {
        let cache = CardSetsCache {
            v: CARD_SETS_CACHE_VERSION,
            build: None,
            standard: Some(vec!["A".into(), "B".into(), "C".into()]),
            arena: None,
        };
        assert_eq!(
            serde_json::to_string(&cache).expect("serialize"),
            r#"{"v":1,"standard":["A","B","C"]}"#
        );
    }
}
