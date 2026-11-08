//! 国服官网卡牌浏览器（<https://hs.blizzard.cn/cards/>）数据接口的适配层（F1-08 / D-21，WP-4F）。
//!
//! # 端点与数据格式
//!
//! 页面脚本调的是 `POST {cnCardsApiBase}/web/cards/constructed`（缺省基址
//! `https://webapi.blizzard.cn/hs-cards-api-server/api`，见 [`crate::net::sources`]），
//! 请求体是检索条件 JSON，响应是 `{ code, message, data: { list: [...], total } }`。
//! 与 HearthstoneJSON 的差异（这就是本适配层存在的理由）：
//!
//! | 国服字段 | 含义 | HSJSON 对应 |
//! | --- | --- | --- |
//! | `id` | **dbfId** | `dbfId` |
//! | —— | 没有字符串卡牌 id | `id`（如 `CS2_029`） |
//! | `mana_cost` / `attack` / `health` | 数值；`attack` 可为 `null` | `cost` / `attack` / `health` |
//! | `class_id` / `card_type_id` / `rarity_id` / `card_set_id` | 数字编码 | 字符串枚举 |
//! | `collectible` | `0` / `1` | 布尔 |
//! | `image` / `image_gold` | 中文整卡图（`hs.res.netease.com`，国内 CDN）；无图时为空串 | ——（卡图另有 CDN） |
//!
//! 因为没有字符串卡牌 id，国服数据**进不了卡库**（对局日志里的牌全按字符串 id 查），
//! 这里只用它兜底**中文整卡图**：卡库里已有的卡按「卡名检索 + dbfId 精确匹配」找到国服卡面，
//! 再从国内 CDN 取图落进卡图缓存。它只收录可收藏卡，也没有列表行小图（tile）。
//!
//! # 隐私
//!
//! 请求体只有公开检索条件（[`CN_SEARCH_BODY_KEYS`]），唯一的变量是卡名；不带 Cookie、令牌，
//! 也不带账号、设备或对局信息。默认关闭，由设置 `cnCardsFallback` 显式打开。
//!
//! # 不可用时如实报告
//!
//! 传输失败、`code != 0`、结构不认识、图片不是图片，都记进 [`CnCardsFallback::last_error`]
//! （状态页显示「国服官网卡库暂不可用」），连续失败 [`CN_BREAKER_THRESHOLD`] 次熔断
//! [`CN_BREAKER_COOLDOWN_MS`]；检索成功但查无此卡不算故障（记 24 h 负缓存）。
//!
//! 锁：[`CnCardsFallback`] 内部一把 `std::sync::Mutex`，只在查缓存 / 记账时短持，
//! **不跨网络、持有时不取别的锁**（叶子锁）。

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use hm_core::err_kind::ErrKind;
use hm_core::types::HostErrorVM;
use indexmap::IndexMap;
use serde_json::{json, Value};
use url::Url;

use crate::art::cache::{looks_like_image, CARD_ART_MAX_BYTES};
use crate::art::url::{CardArtKind, CardArtPremium, NormalizedCardArt};
use crate::net::breaker::CircuitBreaker;
use crate::net::http_client::{HttpClient, HttpRequest};
use crate::net::HttpError;
use crate::sync::lock;

/// 检索响应体积上限（一页 50 张约 60 KB）。
pub const CN_CARDS_MAX_RESPONSE_BYTES: u64 = 4 * 1024 * 1024;
/// 按卡名检索的页大小：卡名同时匹配规则文本，一页要够装下同名 / 提及它的卡。
pub const CN_CARDS_PAGE_SIZE: u32 = 50;
/// 单次请求超时（检索与取图各一次）。
pub const CN_CARDS_TIMEOUT: Duration = Duration::from_millis(8_000);
/// 国服卡面图片只认这些主机（国内 CDN）。
pub const CN_CARD_IMAGE_HOSTS: [&str; 1] = ["hs.res.netease.com"];
/// 查无此卡的负缓存有效期。
pub const CN_NEGATIVE_TTL_MS: i64 = 24 * 60 * 60 * 1000;
/// 连续失败多少次熔断。
pub const CN_BREAKER_THRESHOLD: u32 = 3;
/// 熔断冷却（到期后的口径见 [`CircuitBreaker`]）。
pub const CN_BREAKER_COOLDOWN_MS: i64 = 5 * 60 * 1000;
/// 检索结果缓存条数上限（按 dbfId）。
pub const CN_CACHE_MAX: usize = 512;
/// 单页条数的防御上限（超了按结构异常处理）。
const CN_LIST_MAX: usize = 500;

/// 检索请求体的全部键（隐私口径：只有公开检索条件，见模块头）。
pub const CN_SEARCH_BODY_KEYS: [&str; 15] = [
    "page",
    "page_size",
    "class",
    "mana_cost",
    "sort",
    "set",
    "text_filter",
    "attack",
    "health",
    "faction",
    "keyword",
    "minion_type",
    "rarity",
    "spell_school",
    "type",
];

/// 按卡名检索的请求体（与官网页面发的检索条件同形，`set: wild` 覆盖全部系列）。
#[must_use]
pub fn cn_cards_search_body(text_filter: &str, page_size: u32) -> Value {
    json!({
        "page": 1,
        "page_size": page_size,
        "class": "all",
        "mana_cost": [],
        "sort": "manaCost:asc",
        "set": "wild",
        "text_filter": text_filter,
        "attack": -1,
        "health": -1,
        "faction": "",
        "keyword": "",
        "minion_type": "",
        "rarity": "",
        "spell_school": "",
        "type": ""
    })
}

/// 国服卡牌（适配后的形态；数值编码原样保留）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CnCard {
    /// 国服 `id` 即 dbfId。
    pub dbf_id: i64,
    pub name: String,
    pub cost: Option<i64>,
    pub attack: Option<i64>,
    pub health: Option<i64>,
    pub collectible: bool,
    pub class_id: Option<i64>,
    pub card_type_id: Option<i64>,
    pub rarity_id: Option<i64>,
    pub card_set_id: Option<i64>,
    /// 中文整卡图（已过主机白名单）。
    pub image: Option<String>,
    /// 中文金卡整卡图（已过主机白名单）；多数新卡没有。
    pub image_gold: Option<String>,
    /// 裁切插画（已过主机白名单；形状与列表行小图不同，不拿来顶 tile）。
    pub crop_image: Option<String>,
}

impl CnCard {
    /// 按品质挑卡面：金卡优先金图，其余（含钻石 / 异画，国服无此图）退回普通卡面——
    /// 与 HearthstoneJSON 回源链「品质图缺失就用普图」同一口径。
    #[must_use]
    pub fn image_for(&self, premium: CardArtPremium) -> Option<&str> {
        let gold = match premium {
            CardArtPremium::Golden => self.image_gold.as_deref(),
            _ => None,
        };
        gold.or(self.image.as_deref())
    }
}

/// 一页检索结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CnCardsPage {
    pub cards: Vec<CnCard>,
    /// 命中总数（全部分页）。
    pub total: Option<i64>,
}

/// 国服卡库兜底失败。
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CnCardsError {
    /// 接口回了 `code != 0`。
    #[error("cn cards api returned code {code}: {message}")]
    Api { code: i64, message: String },
    /// 载荷结构不认识（接口改版）。
    #[error("unexpected cn cards payload ({0})")]
    Payload(&'static str),
    /// 传输失败（连不上 / 超时 / HTTP 错误）；`kind` 是 HTTP 失败的类别。
    #[error("cn cards request failed: {message}")]
    Transport { kind: ErrKind, message: String },
    /// 熔断冷却中，本次没发请求。
    #[error("cn cards fallback paused after repeated failures")]
    CircuitOpen,
}

impl CnCardsError {
    fn transport(e: &HttpError) -> Self {
        Self::Transport {
            kind: e.err_kind(),
            message: e.to_string(),
        }
    }

    /// 状态页那一份：传输失败带 HTTP 失败的类别，接口 / 载荷 / 熔断是 `other`（界面按原文认）。
    fn host_error(&self) -> HostErrorVM {
        HostErrorVM {
            kind: match self {
                Self::Transport { kind, .. } => *kind,
                _ => ErrKind::Other,
            },
            detail: self.to_string(),
        }
    }
}

fn opt_int(v: Option<&Value>) -> Option<i64> {
    v.and_then(Value::as_i64)
}

/// 国服卡面图片地址：https、无账号口令、主机在 [`CN_CARD_IMAGE_HOSTS`] 里；空串 / 其余一律 `None`。
fn cn_image_url(v: Option<&Value>) -> Option<String> {
    let s = v?.as_str()?.trim();
    if s.is_empty() || s.len() > 2048 {
        return None;
    }
    let url = Url::parse(s).ok()?;
    if url.scheme() != "https" || !url.username().is_empty() || url.password().is_some() {
        return None;
    }
    let host = url.host_str()?.to_ascii_lowercase();
    if CN_CARD_IMAGE_HOSTS.contains(&host.as_str()) {
        Some(s.to_string())
    } else {
        None
    }
}

fn parse_cn_card(item: &Value) -> Result<CnCard, CnCardsError> {
    let o = item
        .as_object()
        .ok_or(CnCardsError::Payload("card is not an object"))?;
    let dbf_id = o
        .get("id")
        .and_then(Value::as_i64)
        .filter(|id| *id > 0)
        .ok_or(CnCardsError::Payload("invalid card id"))?;
    let name = o
        .get("name")
        .and_then(Value::as_str)
        .ok_or(CnCardsError::Payload("invalid card name"))?
        .to_string();
    let collectible = match o.get("collectible") {
        Some(Value::Bool(b)) => *b,
        Some(v) => v.as_i64().is_some_and(|n| n != 0),
        None => false,
    };
    Ok(CnCard {
        dbf_id,
        name,
        cost: opt_int(o.get("mana_cost")),
        attack: opt_int(o.get("attack")),
        health: opt_int(o.get("health")),
        collectible,
        class_id: opt_int(o.get("class_id")),
        card_type_id: opt_int(o.get("card_type_id")),
        rarity_id: opt_int(o.get("rarity_id")),
        card_set_id: opt_int(o.get("card_set_id")),
        image: cn_image_url(o.get("image")),
        image_gold: cn_image_url(o.get("image_gold")),
        crop_image: cn_image_url(o.get("crop_image")),
    })
}

/// 解析一页检索结果。
///
/// # Errors
/// `code != 0` → [`CnCardsError::Api`]；外层 / `data` / `list` / 某张卡结构不对 →
/// [`CnCardsError::Payload`]（整页作废：接口改版时宁可如实报不可用，也不拿半页数据凑）。
pub fn parse_cn_cards_page(raw: &Value) -> Result<CnCardsPage, CnCardsError> {
    let o = raw
        .as_object()
        .ok_or(CnCardsError::Payload("not an object"))?;
    let code = o
        .get("code")
        .and_then(Value::as_i64)
        .ok_or(CnCardsError::Payload("missing code"))?;
    if code != 0 {
        let message = o
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .chars()
            .take(200)
            .collect();
        return Err(CnCardsError::Api { code, message });
    }
    let data = o
        .get("data")
        .and_then(Value::as_object)
        .ok_or(CnCardsError::Payload("missing data"))?;
    let cards = match data.get("list") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(list)) => {
            if list.len() > CN_LIST_MAX {
                return Err(CnCardsError::Payload("list too long"));
            }
            list.iter()
                .map(parse_cn_card)
                .collect::<Result<Vec<CnCard>, CnCardsError>>()?
        }
        Some(_) => return Err(CnCardsError::Payload("list is not an array")),
    };
    Ok(CnCardsPage {
        cards,
        total: opt_int(data.get("total")),
    })
}

/// 国服兜底只管**中文整卡图**：国服只有中文卡面，也没有列表行小图。
#[must_use]
pub fn cn_fallback_applies(art: &NormalizedCardArt) -> bool {
    art.kind == CardArtKind::Render && art.locale == "zhCN"
}

#[derive(Debug, Clone)]
struct CnEntry {
    card: Option<CnCard>,
    /// 仅负缓存设置。
    expires_at: Option<i64>,
}

#[derive(Debug)]
struct CnState {
    cache: IndexMap<i64, CnEntry>,
    breaker: CircuitBreaker,
    last_error: Option<HostErrorVM>,
}

impl Default for CnState {
    fn default() -> Self {
        Self {
            cache: IndexMap::new(),
            breaker: CircuitBreaker::new(CN_BREAKER_THRESHOLD, CN_BREAKER_COOLDOWN_MS),
            last_error: None,
        }
    }
}

/// 国服官网卡库兜底：检索缓存 + 熔断 + 故障记账（线程安全，进程内一份）。
#[derive(Debug, Default)]
pub struct CnCardsFallback {
    state: Mutex<CnState>,
    /// 「可用 / 不可用」翻转过、还没广播。
    changed: AtomicBool,
}

impl CnCardsFallback {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    fn with<R>(&self, f: impl FnOnce(&mut CnState) -> R) -> R {
        let mut guard = lock(&self.state);
        f(&mut guard)
    }

    /// 最近一次失败的原因；最近一次成功之后为 `None`。
    #[must_use]
    pub fn last_error(&self) -> Option<HostErrorVM> {
        self.with(|st| st.last_error.clone())
    }

    /// 熔断是否打开。
    #[cfg(test)]
    fn circuit_open(&self, now_ms: i64) -> bool {
        self.with(|st| st.breaker.is_open(now_ms))
    }

    /// 取走「可用性翻转过」标记（hm-app 据此广播一帧）。
    pub fn take_changed(&self) -> bool {
        self.changed.swap(false, Ordering::AcqRel)
    }

    fn note_failure(&self, err: &CnCardsError, now_ms: i64) {
        let flipped = self.with(|st| {
            st.breaker.note_failure(now_ms);
            st.last_error.replace(err.host_error()).is_none()
        });
        if flipped {
            self.changed.store(true, Ordering::Release);
        }
    }

    fn note_success(&self) {
        let flipped = self.with(|st| {
            st.breaker.note_success();
            st.last_error.take().is_some()
        });
        if flipped {
            self.changed.store(true, Ordering::Release);
        }
    }

    /// 按卡名检索、按 dbfId 精确匹配一张卡。命中缓存不出网；熔断中直接报 [`CnCardsError::CircuitOpen`]。
    ///
    /// # Errors
    /// 见 [`CnCardsError`]；`Ok(None)` 表示检索成功但查无此卡。
    pub fn lookup(
        &self,
        http: &dyn HttpClient,
        search_url: &str,
        dbf_id: i64,
        name: &str,
        now_ms: i64,
    ) -> Result<Option<CnCard>, CnCardsError> {
        let cached = self.with(|st| {
            if let Some(hit) = st.cache.get(&dbf_id).cloned() {
                if hit.expires_at.is_some_and(|exp| now_ms >= exp) {
                    st.cache.shift_remove(&dbf_id); // 负缓存到期：允许重查
                } else {
                    return Some(Ok(hit.card));
                }
            }
            if st.breaker.is_open(now_ms) {
                return Some(Err(CnCardsError::CircuitOpen));
            }
            None
        });
        if let Some(out) = cached {
            return out;
        }
        let req = HttpRequest::post_json(
            search_url,
            CN_CARDS_MAX_RESPONSE_BYTES,
            CN_CARDS_TIMEOUT,
            &cn_cards_search_body(name.trim(), CN_CARDS_PAGE_SIZE),
        );
        let page = http
            .fetch_json_limited(&req)
            .map_err(|e| CnCardsError::transport(&e))
            .and_then(|raw| parse_cn_cards_page(&raw));
        let page = match page {
            Ok(page) => page,
            Err(err) => {
                self.note_failure(&err, now_ms);
                return Err(err);
            }
        };
        let card = page.cards.into_iter().find(|c| c.dbf_id == dbf_id);
        let entry = CnEntry {
            expires_at: if card.is_none() {
                Some(now_ms.saturating_add(CN_NEGATIVE_TTL_MS))
            } else {
                None
            },
            card: card.clone(),
        };
        self.with(|st| {
            st.cache.shift_remove(&dbf_id);
            st.cache.insert(dbf_id, entry);
            while st.cache.len() > CN_CACHE_MAX {
                st.cache.shift_remove_index(0);
            }
        });
        self.note_success();
        Ok(card)
    }

    /// 兜底一张卡图：检索到国服卡面后从国内 CDN 取图，魔数校验通过才返回字节。
    ///
    /// 不适用（非中文整卡图、缺 dbfId 或卡名）与「查无此卡 / 该卡没有卡面」都返回 `Ok(None)`。
    ///
    /// # Errors
    /// 检索失败或取图失败（含取回来的不是图片）；这些都计入熔断并记进 [`Self::last_error`]。
    pub fn card_art(
        &self,
        http: &dyn HttpClient,
        search_url: &str,
        art: &NormalizedCardArt,
        dbf_id: i64,
        name: &str,
        now_ms: i64,
    ) -> Result<Option<Vec<u8>>, CnCardsError> {
        if !cn_fallback_applies(art) || dbf_id <= 0 || name.trim().is_empty() {
            return Ok(None);
        }
        let Some(card) = self.lookup(http, search_url, dbf_id, name, now_ms)? else {
            return Ok(None);
        };
        let Some(url) = card.image_for(art.premium) else {
            return Ok(None);
        };
        let req = HttpRequest::new(url, CARD_ART_MAX_BYTES, CN_CARDS_TIMEOUT);
        let err = match http.fetch_bytes_limited(&req) {
            Ok(bytes) if looks_like_image(&bytes) => {
                self.note_success();
                return Ok(Some(bytes));
            }
            Ok(_) => CnCardsError::Payload("card image is not a picture"),
            Err(e) => CnCardsError::transport(&e),
        };
        self.note_failure(&err, now_ms);
        Err(err)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::art::url::normalize_card_art;
    use crate::net::http_client::StubHttpClient;

    const SEARCH: &str = "https://webapi.blizzard.cn/hs-cards-api-server/api/web/cards/constructed";
    const IMG: &str = "https://hs.res.netease.com/pc/zt/x/static/img/fireball.png";
    const GOLD: &str = "https://hs.res.netease.com/pc/zt/x/static/img/fireball-gold.png";
    const PNG: [u8; 16] = [
        0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 13, b'I', b'H', b'D', b'R',
    ];

    fn render(premium: i64, locale: &str) -> NormalizedCardArt {
        normalize_card_art(
            "CS2_029",
            CardArtKind::Render,
            Some(premium),
            Some(locale),
            Some(256),
        )
        .expect("合法卡图请求")
    }

    fn page(list: &Value) -> Value {
        json!({ "code": 0, "message": "成功", "data": { "list": list, "total": 1 } })
    }

    #[test]
    fn search_body_carries_only_public_filters() {
        let body = cn_cards_search_body("火球术", 50);
        let keys: Vec<&str> = body
            .as_object()
            .expect("对象")
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(keys, CN_SEARCH_BODY_KEYS.to_vec());
        assert_eq!(body["text_filter"], json!("火球术"));
        assert_eq!(body["set"], json!("wild"));
        assert_eq!(body["page_size"], json!(50));
    }

    #[test]
    fn page_parsing_maps_fields_and_filters_image_hosts() {
        let raw = page(&json!([{
            "id": 315, "collectible": 1, "name": "火球术", "mana_cost": 4, "attack": null,
            "health": 0, "class_id": 4, "card_type_id": 5, "rarity_id": 2, "card_set_id": 3,
            "image": IMG, "image_gold": "", "crop_image": "https://evil.example.com/x.png"
        }]));
        let out = parse_cn_cards_page(&raw).expect("合法页");
        assert_eq!(out.total, Some(1));
        let card = &out.cards[0];
        assert_eq!(card.dbf_id, 315);
        assert_eq!(card.cost, Some(4));
        assert_eq!(card.attack, None, "null 攻击力");
        assert!(card.collectible);
        assert_eq!(card.image.as_deref(), Some(IMG));
        assert_eq!(card.image_gold, None, "空串即无图");
        assert_eq!(card.crop_image, None, "白名单外主机丢弃");
        assert_eq!(
            card.image_for(CardArtPremium::Golden),
            Some(IMG),
            "无金图退普图"
        );
    }

    #[test]
    fn page_parsing_reports_api_errors_and_shape_changes() {
        assert_eq!(
            parse_cn_cards_page(&json!({ "code": 40001, "message": "参数错误", "data": null })),
            Err(CnCardsError::Api {
                code: 40001,
                message: "参数错误".to_string()
            })
        );
        for bad in [
            json!([]),
            json!({ "message": "成功" }),
            json!({ "code": 0, "data": [] }),
            json!({ "code": 0, "data": { "list": {} } }),
            json!({ "code": 0, "data": { "list": [{ "id": "315", "name": "x" }] } }),
            json!({ "code": 0, "data": { "list": [{ "id": 315 }] } }),
        ] {
            assert!(
                matches!(parse_cn_cards_page(&bad), Err(CnCardsError::Payload(_))),
                "{bad}"
            );
        }
        let empty =
            parse_cn_cards_page(&json!({ "code": 0, "data": { "list": null } })).expect("空页合法");
        assert!(empty.cards.is_empty());
    }

    #[test]
    fn only_chinese_render_art_is_eligible() {
        assert!(cn_fallback_applies(&render(0, "zhCN")));
        assert!(!cn_fallback_applies(&render(0, "enUS")));
        let tile =
            normalize_card_art("CS2_029", CardArtKind::Tile, None, None, None).expect("tile");
        assert!(!cn_fallback_applies(&tile));
        // 不适用时一个请求都不发
        let stub = StubHttpClient::new();
        let fb = CnCardsFallback::new();
        assert_eq!(
            fb.card_art(&stub, SEARCH, &tile, 315, "火球术", 0),
            Ok(None)
        );
        assert_eq!(
            fb.card_art(&stub, SEARCH, &render(0, "enUS"), 315, "Fireball", 0),
            Ok(None)
        );
        assert_eq!(
            fb.card_art(&stub, SEARCH, &render(0, "zhCN"), 315, "  ", 0),
            Ok(None)
        );
        assert_eq!(stub.call_count(SEARCH), 0);
    }

    #[test]
    fn golden_art_prefers_the_gold_face_and_search_is_cached() {
        let stub = StubHttpClient::new();
        stub.route_json(
            SEARCH,
            &page(&json!([{ "id": 315, "name": "火球术", "image": IMG, "image_gold": GOLD }])),
        );
        stub.route_bytes(GOLD, PNG.to_vec());
        stub.route_bytes(IMG, PNG.to_vec());
        let fb = CnCardsFallback::new();
        let bytes = fb
            .card_art(&stub, SEARCH, &render(1, "zhCN"), 315, "火球术", 0)
            .expect("可用")
            .expect("有图");
        assert_eq!(bytes, PNG.to_vec());
        assert_eq!(stub.call_count(IMG), 0, "金卡取金图");
        let sent = stub.last_request(SEARCH).expect("发过检索");
        assert_eq!(sent.method, crate::net::http_client::HttpMethod::Post);
        let body: Value =
            serde_json::from_slice(sent.body.as_deref().expect("请求体")).expect("JSON");
        assert_eq!(body, cn_cards_search_body("火球术", CN_CARDS_PAGE_SIZE));
        assert!(fb
            .card_art(&stub, SEARCH, &render(0, "zhCN"), 315, "火球术", 10)
            .expect("可用")
            .is_some());
        assert_eq!(stub.call_count(IMG), 1, "普通卡面取普图");
        assert_eq!(stub.call_count(SEARCH), 1, "同一张卡的检索走缓存");
        assert!(fb.last_error().is_none());
    }

    #[test]
    fn a_miss_is_not_a_failure_and_is_negatively_cached() {
        let stub = StubHttpClient::new();
        stub.route_json(SEARCH, &page(&json!([{ "id": 1, "name": "别的卡" }])));
        let fb = CnCardsFallback::new();
        assert_eq!(fb.lookup(&stub, SEARCH, 315, "火球术", 0), Ok(None));
        assert_eq!(fb.lookup(&stub, SEARCH, 315, "火球术", 10), Ok(None));
        assert_eq!(stub.call_count(SEARCH), 1, "负缓存期内不重查");
        assert!(fb.last_error().is_none(), "查无此卡不算不可用");
        assert_eq!(
            fb.lookup(&stub, SEARCH, 315, "火球术", CN_NEGATIVE_TTL_MS),
            Ok(None)
        );
        assert_eq!(stub.call_count(SEARCH), 2, "负缓存到期重查");
    }

    #[test]
    fn failures_are_reported_and_trip_the_breaker() {
        let stub = StubHttpClient::new();
        stub.route_status(SEARCH, 503);
        let fb = CnCardsFallback::new();
        let err = fb
            .lookup(&stub, SEARCH, 315, "火球术", 0)
            .expect_err("503 即不可用");
        assert!(matches!(err, CnCardsError::Transport { .. }), "{err:?}");
        let last = fb.last_error().expect("记下失败");
        assert_eq!(last.kind, ErrKind::Other, "HTTP 状态码不是网络类别");
        assert!(last.detail.contains("HTTP 503"), "{last:?}");
        assert!(fb.take_changed(), "首次失败要广播");
        for _ in 1..CN_BREAKER_THRESHOLD {
            let _ = fb.lookup(&stub, SEARCH, 315, "火球术", 0);
        }
        assert!(fb.circuit_open(0));
        let calls = stub.call_count(SEARCH);
        assert_eq!(
            fb.lookup(&stub, SEARCH, 315, "火球术", 1),
            Err(CnCardsError::CircuitOpen)
        );
        assert_eq!(stub.call_count(SEARCH), calls, "熔断期内不发请求");
        // 冷却到期放行；接口恢复即复位并广播
        stub.route_json(SEARCH, &page(&json!([{ "id": 315, "name": "火球术" }])));
        assert!(fb
            .lookup(&stub, SEARCH, 315, "火球术", CN_BREAKER_COOLDOWN_MS + 1)
            .expect("恢复")
            .is_some());
        assert!(fb.last_error().is_none());
        assert!(fb.take_changed());
    }

    /// 状态页的类别在这里判：传输失败按 HTTP 失败的类别，其余（接口 / 载荷）是 `other`，原文照旧。
    #[test]
    fn host_error_carries_the_transport_kind() {
        let timeout = CnCardsError::transport(&HttpError::Timeout).host_error();
        assert_eq!(timeout.kind, ErrKind::Timeout);
        assert_eq!(timeout.detail, "cn cards request failed: request timed out");
        let offline = CnCardsError::transport(&HttpError::Network("dns".into())).host_error();
        assert_eq!(offline.kind, ErrKind::Net);
        let payload = CnCardsError::Payload("missing data").host_error();
        assert_eq!(payload.kind, ErrKind::Other);
        assert_eq!(payload.detail, "unexpected cn cards payload (missing data)");
    }

    #[test]
    fn non_image_bodies_count_as_unavailable() {
        let stub = StubHttpClient::new();
        stub.route_json(
            SEARCH,
            &page(&json!([{ "id": 315, "name": "火球术", "image": IMG }])),
        );
        stub.route_bytes(IMG, b"<!DOCTYPE html><html></html>".to_vec());
        let fb = CnCardsFallback::new();
        assert_eq!(
            fb.card_art(&stub, SEARCH, &render(0, "zhCN"), 315, "火球术", 0),
            Err(CnCardsError::Payload("card image is not a picture"))
        );
        assert!(fb.last_error().is_some());
    }
}
