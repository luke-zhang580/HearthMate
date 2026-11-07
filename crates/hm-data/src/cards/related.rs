//! 衍生卡关系数据（`archive/electron-ts:src/main/relatedData.ts`）：官网卡牌库内部 API 的
//! `childIds`（母卡 → 衍生卡）与 `parentId`（衍生卡 → 母卡），均以 dbfId 表示。
//!
//! # 磁盘格式
//!
//! `data/related-cards.json` 与 `<userData>/cards/related-cards.json`：
//! `{ "children": { "<dbfId>": number[] }, "parents": { "<dbfId>": number },
//! "construction": { v: 1, source, revision, covered: number[], cards: { "<dbfId>": … } } }`。
//! 键是**字符串化的 dbfId**。`construction` 必填，缺失或不合法的文件不是合法快照（[`is_valid_related_data`]）。

use crate::net::http_client::{HttpClient, HttpError, HttpRequest};
use crate::net::policy::{DEFAULT_FETCH_TIMEOUT_MS, DEFAULT_RETRY_BASE_DELAY_MS};
use hm_contract::ipc::DeckConstructionCard;
use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::time::Duration;

/// 同一套官网全分页响应中的构筑事实；不混用 HSJSON build 号。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ConstructionData {
    pub v: u8,
    pub source: String,
    pub revision: String,
    pub covered: Vec<i64>,
    pub cards: IndexMap<String, DeckConstructionCard>,
}

impl ConstructionData {
    pub fn card(&self, dbf: i64) -> Option<DeckConstructionCard> {
        self.covered.binary_search(&dbf).ok()?;
        Some(
            self.cards
                .get(&dbf.to_string())
                .cloned()
                .unwrap_or_default(),
        )
    }

    fn valid(&self) -> bool {
        self.v == 1
            && !self.covered.is_empty()
            && self.covered.len() <= MAX_TOTAL_CARDS
            && self.covered.iter().all(|&id| id > 0)
            && self.covered.windows(2).all(|w| w[0] < w[1])
            && self.cards.iter().all(|(id, c)| {
                id.parse::<i64>()
                    .is_ok_and(|id| self.covered.binary_search(&id).is_ok())
                    && c.copy_of_card_ids.iter().all(|&id| id > 0)
            })
    }
}

/// 官网衍生关系快照。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct RelatedData {
    /// dbfId → 衍生卡 dbfId 列表。
    pub children: IndexMap<String, Vec<i64>>,
    /// dbfId → 母卡 dbfId。
    pub parents: IndexMap<String, i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub construction: Option<ConstructionData>,
}

/// 空快照（TS 的 `emptyRelatedData`）。
#[must_use]
pub fn empty_related_data() -> RelatedData {
    RelatedData::default()
}

const MAX_CHILDREN_PER_CARD: usize = 1_000;
const MAX_RELATED_ENTRIES: usize = 50_000;
const MAX_RELATED_EDGES: usize = 250_000;

fn is_dbf_id(v: &Value) -> bool {
    v.as_i64()
        .is_some_and(|n| n > 0 && n <= 9_007_199_254_740_991)
        && v.as_f64().is_some_and(|f| f.fract() == 0.0)
}

fn is_dbf_key(key: &str) -> bool {
    !key.is_empty()
        && !key.starts_with('0')
        && key.chars().all(|c| c.is_ascii_digit())
        && key.parse::<i64>().is_ok_and(|n| n <= 9_007_199_254_740_991)
}

/// `RelatedData` 结构校验（TS 的 `isValidRelatedData`），供读磁盘快照时防截断 / 损坏。
#[must_use]
pub fn is_valid_related_data(v: &Value) -> bool {
    let Some(o) = v.as_object() else {
        return false;
    };
    let (Some(children), Some(parents)) = (
        o.get("children").and_then(Value::as_object),
        o.get("parents").and_then(Value::as_object),
    ) else {
        return false;
    };
    if children.len() + parents.len() > MAX_RELATED_ENTRIES {
        return false;
    }
    let mut edges = 0usize;
    for (id, kids) in children {
        let Some(list) = kids.as_array() else {
            return false;
        };
        if !is_dbf_key(id) || list.len() > MAX_CHILDREN_PER_CARD {
            return false;
        }
        edges += list.len();
        if edges > MAX_RELATED_EDGES {
            return false;
        }
        if !list.iter().all(is_dbf_id) {
            return false;
        }
    }
    parents.iter().all(|(id, p)| is_dbf_key(id) && is_dbf_id(p))
        && o.get("construction").is_some_and(|v| {
            serde_json::from_value::<ConstructionData>(v.clone()).is_ok_and(|c| c.valid())
        })
}

/// 衍生关系快照的条目数口径（母卡条目 + 衍生卡条目）。劣化闸门用。
#[must_use]
pub fn related_data_entry_count(data: &RelatedData) -> usize {
    data.children.len() + data.parents.len()
}

/// 抓取失败：携带失败页码与已尝试次数（TS 的 `RelatedFetchError`）。
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct RelatedFetchError {
    pub message: String,
    pub page: i64,
    pub attempts: i64,
}

const PAGE_SIZE: usize = 500;
/// 每页最多尝试次数（1 次首发 + 2 次重试）。
pub const DEFAULT_PAGE_MAX_ATTEMPTS: u32 = 3;
const MAX_PAGE_COUNT: i64 = 100;
const MAX_CARDS_PER_PAGE: usize = PAGE_SIZE;
const MAX_TOTAL_CARDS: usize = 40_000;
const PAGE_MAX_BYTES: u64 = 16 * 1024 * 1024;

/// 单页抓取 URL（逐字符与 TS 一致）。
#[must_use]
pub fn related_page_url(api_base: &str, page: i64) -> String {
    format!("{api_base}?locale=en_US&collectible=0,1&pageSize={PAGE_SIZE}&page={page}")
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct CardsPage {
    page_count: i64,
    cards: Vec<CardsPageRow>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct CardsPageRow {
    id: i64,
    child_ids: Option<Vec<i64>>,
    parent_id: Option<i64>,
    construction: DeckConstructionCard,
}

/// 页面结构校验（确定性失败，不在重试范围内）。
fn parse_cards_page(raw: &Value, page: i64) -> Result<CardsPage, String> {
    let o = raw
        .as_object()
        .ok_or_else(|| format!("invalid cards payload at page {page}: root"))?;
    let page_count = o
        .get("pageCount")
        .and_then(Value::as_i64)
        .filter(|n| (1..=MAX_PAGE_COUNT).contains(n))
        .ok_or_else(|| format!("invalid cards payload at page {page}: pageCount"))?;
    let cards = o
        .get("cards")
        .and_then(Value::as_array)
        .filter(|a| a.len() <= MAX_CARDS_PER_PAGE)
        .ok_or_else(|| format!("invalid cards payload at page {page}: cards"))?;
    let mut out = Vec::with_capacity(cards.len());
    for value in cards {
        let card = value
            .as_object()
            .ok_or_else(|| format!("invalid cards payload at page {page}: card"))?;
        let id = card
            .get("id")
            .filter(|v| is_dbf_id(v))
            .and_then(Value::as_i64)
            .ok_or_else(|| format!("invalid cards payload at page {page}: card id"))?;
        let child_ids = match card.get("childIds") {
            None | Some(Value::Null) => None,
            Some(v) => {
                let list = v
                    .as_array()
                    .filter(|a| a.len() <= MAX_CHILDREN_PER_CARD && a.iter().all(is_dbf_id))
                    .ok_or_else(|| format!("invalid cards payload at page {page}: childIds"))?;
                Some(list.iter().filter_map(Value::as_i64).collect::<Vec<_>>())
            }
        };
        let parent_id = match card.get("parentId") {
            None | Some(Value::Null) => None,
            Some(v) if is_dbf_id(v) => v.as_i64(),
            Some(_) => {
                return Err(format!("invalid cards payload at page {page}: parentId"));
            }
        };
        out.push(CardsPageRow {
            id,
            child_ids,
            parent_id,
            construction: parse_construction(card)
                .map_err(|reason| format!("invalid cards payload at page {page}: {reason}"))?,
        });
    }
    Ok(CardsPage {
        page_count,
        cards: out,
    })
}

fn parse_construction(
    card: &serde_json::Map<String, Value>,
) -> Result<DeckConstructionCard, String> {
    let mut facts = DeckConstructionCard::default();
    if let Some(value) = card.get("copyOfCardId").filter(|v| !v.is_null()) {
        facts.copy_of_card_ids = if let Some(id) = value.as_i64().filter(|_| is_dbf_id(value)) {
            vec![id]
        } else {
            value
                .as_array()
                .filter(|v| v.iter().all(is_dbf_id))
                .ok_or("copyOfCardId")?
                .iter()
                .filter_map(Value::as_i64)
                .collect()
        };
        facts.copy_of_card_ids.sort_unstable();
        facts.copy_of_card_ids.dedup();
    }
    if let Some(value) = card.get("bannedFromSideboard") {
        facts.banned_from_sideboard = match value {
            Value::Bool(v) => *v,
            Value::Number(v) if v.as_i64() == Some(1) => true,
            Value::Number(v) if v.as_i64() == Some(0) => false,
            _ => return Err("bannedFromSideboard".into()),
        };
    }
    facts.primary_beast = card.get("minionTypeId").and_then(Value::as_i64) == Some(20);
    if let Some(value) = card.get("sideboard").filter(|v| !v.is_null()) {
        facts.sideboard = Some(serde_json::from_value(value.clone()).map_err(|_| "sideboard")?);
    }
    Ok(facts)
}

/// 分页全量抓取官网衍生关系（TS 的 `fetchRelatedFromBlizzard`）。
///
/// 传输层重试由 [`HttpClient`] 按 `max_attempts` 完成；结构校验与 `pageCount` 一致性
/// 是确定性失败，在重试之外判定。
///
/// # Errors
/// 任一页传输或结构校验失败、总量越界，返回 [`RelatedFetchError`]。
pub fn fetch_related_from_blizzard(
    http: &dyn HttpClient,
    api_base: &str,
    mut on_progress: impl FnMut(i64, i64),
) -> Result<RelatedData, RelatedFetchError> {
    let mut data = empty_related_data();
    let mut construction = ConstructionData {
        v: 1,
        source: api_base.to_owned(),
        ..ConstructionData::default()
    };
    let mut total_cards = 0usize;
    let mut total_edges = 0usize;
    let mut page_count: Option<i64> = None;
    let mut page = 1i64;
    loop {
        if let Some(limit) = page_count {
            if page > limit {
                break;
            }
        }
        let req = HttpRequest::new(
            related_page_url(api_base, page),
            PAGE_MAX_BYTES,
            Duration::from_millis(DEFAULT_FETCH_TIMEOUT_MS),
        )
        .with_attempts(
            DEFAULT_PAGE_MAX_ATTEMPTS,
            Duration::from_millis(DEFAULT_RETRY_BASE_DELAY_MS),
        );
        let raw = http.fetch_json_limited(&req).map_err(|e| RelatedFetchError {
            message: format!(
                "fetch related cards failed at page {page} after {DEFAULT_PAGE_MAX_ATTEMPTS} attempts: {}",
                fetch_reason(&e)
            ),
            page,
            attempts: i64::from(DEFAULT_PAGE_MAX_ATTEMPTS),
        })?;
        let json = parse_cards_page(&raw, page).and_then(|parsed| {
            if let Some(expected) = page_count {
                if parsed.page_count != expected {
                    return Err(format!(
                        "inconsistent pageCount at page {page}: expected {expected}, got {}",
                        parsed.page_count
                    ));
                }
            }
            Ok(parsed)
        });
        let json = json.map_err(|reason| RelatedFetchError {
            message: format!("fetch related cards failed at page {page}: {reason}"),
            page,
            attempts: 1,
        })?;
        if page_count.is_none() {
            page_count = Some(json.page_count);
        }
        total_cards += json.cards.len();
        if total_cards > MAX_TOTAL_CARDS {
            return Err(RelatedFetchError {
                message: format!(
                    "related cards payload exceeds {MAX_TOTAL_CARDS} cards at page {page}"
                ),
                page,
                attempts: 1,
            });
        }
        for c in &json.cards {
            construction.covered.push(c.id);
            if c.construction != DeckConstructionCard::default() {
                construction
                    .cards
                    .insert(c.id.to_string(), c.construction.clone());
            }
            if let Some(kids) = c.child_ids.as_ref().filter(|k| !k.is_empty()) {
                total_edges += kids.len();
                if total_edges > MAX_RELATED_EDGES {
                    return Err(RelatedFetchError {
                        message: format!(
                            "related cards payload exceeds {MAX_RELATED_EDGES} relationships at page {page}"
                        ),
                        page,
                        attempts: 1,
                    });
                }
                data.children.insert(c.id.to_string(), kids.clone());
            }
            if let Some(parent) = c.parent_id {
                data.parents.insert(c.id.to_string(), parent);
            }
        }
        on_progress(page, json.page_count);
        page += 1;
    }
    construction.covered.sort_unstable();
    if construction.covered.windows(2).any(|w| w[0] == w[1]) {
        return Err(RelatedFetchError {
            message: "duplicate official card id across pages".into(),
            page,
            attempts: 1,
        });
    }
    construction.cards.sort_keys();
    let bytes = serde_json::to_vec(&(&construction.covered, &construction.cards))
        .expect("构筑元数据可序列化");
    construction.revision = hm_core::util::sha256_hex(&bytes);
    data.construction = Some(construction);
    Ok(data)
}

fn fetch_reason(e: &HttpError) -> String {
    e.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::http_client::StubHttpClient;
    use serde_json::json;

    #[test]
    fn validation_rejects_bad_keys_and_values() {
        let construction = json!({
            "v": 1, "source": "official", "revision": "r", "covered": [1, 2, 3], "cards": {}
        });
        let snapshot = |children: Value, parents: Value| {
            json!({
                "children": children, "parents": parents, "construction": construction
            })
        };
        assert!(is_valid_related_data(&snapshot(
            json!({ "1": [2, 3] }),
            json!({ "2": 1 })
        )));
        assert!(
            !is_valid_related_data(&json!({ "children": { "1": [2, 3] }, "parents": { "2": 1 } })),
            "缺构筑事实不合法"
        );
        let mut bad_facts = snapshot(json!({ "1": [2] }), json!({}));
        bad_facts["construction"]["v"] = json!(2);
        assert!(!is_valid_related_data(&bad_facts), "构筑事实不合法");
        assert!(!is_valid_related_data(
            &json!({ "children": {}, "construction": construction })
        ));
        assert!(
            !is_valid_related_data(&snapshot(json!({ "01": [2] }), json!({}))),
            "前导零键不合法"
        );
        assert!(!is_valid_related_data(&snapshot(
            json!({ "1": [0] }),
            json!({})
        )));
        assert!(!is_valid_related_data(&snapshot(
            json!({ "1": [2] }),
            json!({ "2": -1 })
        )));
        assert!(!is_valid_related_data(&json!([])));
    }

    #[test]
    fn entry_count_counts_both_sides() {
        let data = RelatedData {
            construction: None,
            children: IndexMap::from([("1".to_string(), vec![2, 3])]),
            parents: IndexMap::from([("2".to_string(), 1), ("3".to_string(), 1)]),
        };
        assert_eq!(related_data_entry_count(&data), 3);
    }

    #[test]
    fn fetch_walks_all_pages_and_builds_both_indexes() {
        let stub = StubHttpClient::new();
        stub.route_json(
            related_page_url(crate::net::sources::DEFAULT_OFFICIAL_CARDS_API_BASE, 1),
            &json!({ "pageCount": 2, "cards": [{ "id": 1, "childIds": [10, 11], "copyOfCardId": [2, 3], "bannedFromSideboard": 1,
                "sideboard": {"maxSideboardCards": 3,"sideboardIgnoresClass": false,"sideboardCardsCountAsMax": false} }] }),
        );
        stub.route_json(
            related_page_url(crate::net::sources::DEFAULT_OFFICIAL_CARDS_API_BASE, 2),
            &json!({ "pageCount": 2, "cards": [{ "id": 10, "parentId": 1 }] }),
        );
        let mut pages = Vec::new();
        let data = fetch_related_from_blizzard(
            &stub,
            crate::net::sources::DEFAULT_OFFICIAL_CARDS_API_BASE,
            |p, total| pages.push((p, total)),
        )
        .expect("fetch");
        assert_eq!(pages, vec![(1, 2), (2, 2)]);
        assert_eq!(data.children.get("1"), Some(&vec![10, 11]));
        assert_eq!(data.parents.get("10"), Some(&1));
        let facts = data.construction.as_ref().expect("同页提取构筑事实");
        assert_eq!(facts.covered, [1, 10]);
        assert_eq!(facts.card(1).unwrap().copy_of_card_ids, [2, 3]);
        assert!(facts.card(1).unwrap().banned_from_sideboard);
        assert!(!facts.card(10).unwrap().banned_from_sideboard);
        assert!(
            facts.card(11).is_none(),
            "childIds 不意味着该卡的构筑元数据已覆盖"
        );
        assert!(is_valid_related_data(&serde_json::to_value(&data).unwrap()));
    }

    #[test]
    fn fetch_reports_page_and_attempts_on_transport_failure() {
        let stub = StubHttpClient::new();
        stub.route_status(
            related_page_url(crate::net::sources::DEFAULT_OFFICIAL_CARDS_API_BASE, 1),
            503,
        );
        let err = fetch_related_from_blizzard(
            &stub,
            crate::net::sources::DEFAULT_OFFICIAL_CARDS_API_BASE,
            |_, _| {},
        )
        .expect_err("should fail");
        assert_eq!(err.page, 1);
        assert_eq!(err.attempts, i64::from(DEFAULT_PAGE_MAX_ATTEMPTS));
        assert!(err.message.contains("HTTP 503"), "{}", err.message);
    }

    #[test]
    fn fetch_rejects_inconsistent_page_count() {
        let stub = StubHttpClient::new();
        stub.route_json(
            related_page_url(crate::net::sources::DEFAULT_OFFICIAL_CARDS_API_BASE, 1),
            &json!({ "pageCount": 2, "cards": [] }),
        );
        stub.route_json(
            related_page_url(crate::net::sources::DEFAULT_OFFICIAL_CARDS_API_BASE, 2),
            &json!({ "pageCount": 3, "cards": [] }),
        );
        let err = fetch_related_from_blizzard(
            &stub,
            crate::net::sources::DEFAULT_OFFICIAL_CARDS_API_BASE,
            |_, _| {},
        )
        .expect_err("should fail");
        assert!(
            err.message.contains("inconsistent pageCount"),
            "{}",
            err.message
        );
        assert_eq!(err.attempts, 1);
    }

    #[test]
    fn disk_shape_round_trips() {
        let text = r#"{"children":{"1":[10,11]},"parents":{"10":1},"construction":{"v":1,"source":"official","revision":"r","covered":[1,10],"cards":{"1":{}}}}"#;
        let value: Value = serde_json::from_str(text).expect("json");
        assert!(is_valid_related_data(&value));
        let data: RelatedData = serde_json::from_value(value).expect("parse");
        assert_eq!(serde_json::to_string(&data).expect("serialize"), text);
    }
}
