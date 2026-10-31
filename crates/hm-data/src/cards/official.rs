//! 官网卡牌库 API 的单卡卡图查询（`archive/electron-ts:src/main/officialCards.ts`）。
//!
//! 没有公开的按 id 单查端点，用「按名称检索 + dbfId 精确匹配」实现，带内存 LRU 缓存、
//! 负缓存 TTL、指数退避重试与熔断。
//!
//! # TS → Rust
//!
//! | TS | Rust |
//! | --- | --- |
//! | 模块级 `cache` / `inflight` / `breaker` 三个单例 | [`OfficialImagesCache`] 的实例字段（可注入时钟，测试不再互相污染） |
//! | `officialImages(dbfId, name, lang)` | [`OfficialImagesCache::lookup`] → 锁外 [`OfficialFetch::run`] → [`OfficialImagesCache::commit`] |
//! | `resolveOfficialPremiumImage` | [`resolve_official_premium_image`] |
//! | `officialImagesBreakerStatus` | [`OfficialImagesCache::breaker_status`] |
//!
//! 出网在缓存锁外（外审 A15）：调用方持锁 [`OfficialImagesCache::lookup`]（命中 / 熔断直接给结果，
//! 未命中交回一份 [`OfficialFetch`]），**放锁**后 [`OfficialFetch::run`] 出网，再取锁
//! [`OfficialImagesCache::commit`] 写回。此前整个 `images` 持锁出网（至多 15 s × 重试），并发的品质卡
//! 详情——哪怕命中缓存——都排在它后面。TS 的单飞 `inflight` 没有照搬：同一张卡的并发未命中各自出网
//! （外联额度由宿主的限流器管），写回时核对同键是否已被并发写入，有效的命中以先到的为准。

use crate::net::http_client::{HttpClient, HttpRequest};
use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::time::Duration;

/// 官网卡图字段。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OfficialImages {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image_gold: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image_diamond: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image_signature: Option<String>,
}

impl OfficialImages {
    /// 四个字段全缺（TS 的展开式可能产出空对象 `{}`）。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.image.is_none()
            && self.image_gold.is_none()
            && self.image_diamond.is_none()
            && self.image_signature.is_none()
    }
}

/// 卡图 URL 缓存上限（按 `locale:dbfId`）。
pub const OFFICIAL_IMAGES_CACHE_MAX: usize = 512;
/// 单次响应体积上限。
pub const OFFICIAL_IMAGES_MAX_RESPONSE_BYTES: u64 = 5 * 1024 * 1024;
/// 负缓存（检索成功但查无此卡）有效期。
pub const OFFICIAL_IMAGES_NEGATIVE_TTL_MS: i64 = 24 * 60 * 60 * 1000;
/// 宿主下载官网图片的 URL 白名单；渲染层只接收 `card-art` 协议地址。
const OFFICIAL_IMAGE_HOSTS: [&str; 2] =
    ["d15f34w2p8l1cc.cloudfront.net", "art.hearthstonejson.com"];
/// 传输层重试次数。
pub const OFFICIAL_IMAGES_MAX_ATTEMPTS: u32 = 2;
const OFFICIAL_IMAGES_RETRY_BASE_MS: u64 = 400;
/// 连续失败多少次熔断（同卡重试只算一次）。
pub const OFFICIAL_IMAGES_BREAKER_THRESHOLD: u32 = 5;
/// 熔断冷却；到期后放一次请求试探，成功即复位。
pub const OFFICIAL_IMAGES_BREAKER_COOLDOWN_MS: i64 = 5 * 60 * 1000;

/// 熔断状态（状态页 / 测试）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct BreakerStatus {
    /// `true` 表示当前正降级，不发请求。
    pub open: bool,
    pub failures: u32,
    pub open_until: i64,
}

/// 按品质挑选官网插画；缺字段时返回 `None`，不能将普图存入品质缓存键。
#[must_use]
pub fn resolve_official_premium_image(
    images: Option<&OfficialImages>,
    premium: i64,
) -> Option<String> {
    let images = images?;
    match premium {
        1 => images.image_gold.clone(),
        2 => images.image_diamond.clone(),
        3 => images.image_signature.clone(),
        _ => None,
    }
}

/// 检索 URL（逐字符与 TS 一致，`textFilter` 走 `encodeURIComponent`）。
#[must_use]
pub fn official_images_url(api_base: &str, locale: &str, name: &str) -> String {
    format!(
        "{api_base}?locale={locale}&collectible=0,1&textFilter={}&pageSize=100",
        encode_uri_component(name)
    )
}

/// `encodeURIComponent` 的等价实现：非保留字符集是
/// `A-Z a-z 0-9 - _ . ! ~ * ' ( )`，其余按 UTF-8 逐字节 `%XX`（大写十六进制）。
fn encode_uri_component(value: &str) -> String {
    const KEEP: &[u8] = b"-_.!~*'()";
    let mut out = String::with_capacity(value.len());
    for byte in value.as_bytes() {
        if byte.is_ascii_alphanumeric() || KEEP.contains(byte) {
            out.push(*byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct CacheEntry {
    images: Option<OfficialImages>,
    /// 仅负缓存设置：到期后按未命中处理并允许重查。
    expires_at: Option<i64>,
}

/// [`OfficialImagesCache::lookup`] 的结果。
#[derive(Debug)]
pub enum OfficialLookup {
    /// 命中缓存（含未到期的负缓存）或熔断打开：直接用，不出网
    Ready(Option<OfficialImages>),
    /// 未命中：调用方**放掉缓存锁**后 [`OfficialFetch::run`]，再取锁交给 [`OfficialImagesCache::commit`]
    Fetch(OfficialFetch),
}

/// 一次待发的官网检索（在缓存锁外执行）。
#[derive(Debug)]
pub struct OfficialFetch {
    key: String,
    dbf_id: i64,
    req: HttpRequest,
}

impl OfficialFetch {
    /// 出网并解析（不碰缓存；调用方不得持缓存锁）。
    #[must_use]
    pub fn run(self, http: &dyn HttpClient) -> OfficialFetched {
        let parsed = http
            .fetch_json_limited(&self.req)
            .ok()
            .and_then(|raw| parse_official_images(&raw, self.dbf_id));
        OfficialFetched {
            key: self.key,
            parsed,
        }
    }
}

/// 锁外检索的结果，交回 [`OfficialImagesCache::commit`] 写回。
#[derive(Debug)]
pub struct OfficialFetched {
    key: String,
    /// `None`：传输失败或载荷结构非法（计入熔断、不写负缓存）；其余同 [`parse_official_images`]
    parsed: Option<Option<OfficialImages>>,
}

/// 官网卡图缓存（模块级单例在 Rust 侧变成可注入实例）。
#[derive(Debug)]
pub struct OfficialImagesCache {
    api_base: String,
    cache: IndexMap<String, CacheEntry>,
    breaker_failures: u32,
    breaker_open_until: i64,
    timeout: Duration,
}

impl Default for OfficialImagesCache {
    fn default() -> Self {
        Self::new()
    }
}

impl OfficialImagesCache {
    #[must_use]
    pub fn new() -> Self {
        Self {
            api_base: crate::net::sources::DEFAULT_OFFICIAL_CARDS_API_BASE.to_owned(),
            cache: IndexMap::new(),
            breaker_failures: 0,
            breaker_open_until: 0,
            timeout: Duration::from_millis(15_000),
        }
    }

    /// 由已校验的数据源覆盖配置指定官网接口。
    #[must_use]
    pub fn with_api_base(mut self, api_base: &str) -> Self {
        self.api_base = api_base.to_owned();
        self
    }

    /// 覆盖单次请求超时（测试用；TS 的 `opts.timeoutMs`）。
    #[must_use]
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// 当前缓存条数（测试用）。
    #[must_use]
    pub fn len(&self) -> usize {
        self.cache.len()
    }

    /// 缓存是否为空。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.cache.is_empty()
    }

    /// 清空缓存与熔断计数（测试用）。
    pub fn clear(&mut self) {
        self.cache.clear();
        self.breaker_failures = 0;
        self.breaker_open_until = 0;
    }

    /// 熔断状态。
    #[must_use]
    pub fn breaker_status(&self, now_ms: i64) -> BreakerStatus {
        BreakerStatus {
            open: self.breaker_open_until > now_ms,
            failures: self.breaker_failures,
            open_until: self.breaker_open_until,
        }
    }

    fn note_failure(&mut self, now_ms: i64) {
        self.breaker_failures += 1;
        if self.breaker_failures >= OFFICIAL_IMAGES_BREAKER_THRESHOLD {
            self.breaker_open_until = now_ms + OFFICIAL_IMAGES_BREAKER_COOLDOWN_MS;
            self.breaker_failures = 0;
        }
    }

    fn note_success(&mut self) {
        self.breaker_failures = 0;
        self.breaker_open_until = 0;
    }

    fn cache_set(&mut self, key: String, entry: CacheEntry) {
        self.cache.shift_remove(&key);
        self.cache.insert(key, entry);
        while self.cache.len() > OFFICIAL_IMAGES_CACHE_MAX {
            self.cache.shift_remove_index(0);
        }
    }

    /// 未过期的缓存条目（负缓存到期视同未命中）。
    fn fresh(&self, key: &str, now_ms: i64) -> Option<&CacheEntry> {
        self.cache
            .get(key)
            .filter(|e| e.expires_at.is_none_or(|exp| now_ms < exp))
    }

    /// 查一张卡的官网卡图（持缓存锁调，**不出网**）：命中缓存直接给结果并刷新 LRU；熔断打开降级给
    /// `None`；否则交回一份待发的检索，调用方放锁后 [`OfficialFetch::run`]、再 [`Self::commit`]。
    pub fn lookup(&mut self, dbf_id: i64, name: &str, lang: &str, now_ms: i64) -> OfficialLookup {
        let locale = if lang.to_ascii_lowercase().starts_with("zh") {
            "zh_CN"
        } else {
            "en_US"
        };
        let key = format!("{locale}:{dbf_id}");
        if let Some(hit) = self.fresh(&key, now_ms).cloned() {
            let images = hit.images.clone();
            self.cache_set(key, hit); // 刷新 LRU
            return OfficialLookup::Ready(images);
        }
        // 负缓存 TTL 到期：允许重查
        self.cache.shift_remove(&key);
        if self.breaker_open_until > now_ms {
            return OfficialLookup::Ready(None);
        }
        let req = HttpRequest::new(
            official_images_url(&self.api_base, locale, name),
            OFFICIAL_IMAGES_MAX_RESPONSE_BYTES,
            self.timeout,
        )
        .with_attempts(
            OFFICIAL_IMAGES_MAX_ATTEMPTS,
            Duration::from_millis(OFFICIAL_IMAGES_RETRY_BASE_MS),
        );
        OfficialLookup::Fetch(OfficialFetch { key, dbf_id, req })
    }

    /// 写回锁外检索的结果（持缓存锁调）。
    ///
    /// 写回前核对并发：出网期间同键已被别的请求写进**有效命中**，就以先到的为准、不覆盖；
    /// 已有的只是负缓存而这次查到了，以这次为准。传输失败 / 结构非法计入熔断、不写负缓存，
    /// 有并发写进的有效条目时照样把它交回去。
    pub fn commit(&mut self, fetched: OfficialFetched, now_ms: i64) -> Option<OfficialImages> {
        let OfficialFetched { key, parsed } = fetched;
        let existing = self.fresh(&key, now_ms).map(|e| e.images.clone());
        let Some(out) = parsed else {
            self.note_failure(now_ms);
            return existing.flatten();
        };
        self.note_success();
        if let Some(Some(images)) = existing {
            return Some(images);
        }
        let entry = match &out {
            Some(images) => CacheEntry {
                images: Some(images.clone()),
                expires_at: None,
            },
            None => CacheEntry {
                images: None,
                expires_at: Some(now_ms + OFFICIAL_IMAGES_NEGATIVE_TTL_MS),
            },
        };
        self.cache_set(key, entry);
        out
    }

    /// 查 → 出网 → 写回一步到位（测试用；生产调用方持锁，必须拆成三段在锁外出网）。
    #[cfg(test)]
    fn images(
        &mut self,
        http: &dyn HttpClient,
        dbf_id: i64,
        name: &str,
        lang: &str,
        now_ms: i64,
    ) -> Option<OfficialImages> {
        match self.lookup(dbf_id, name, lang, now_ms) {
            OfficialLookup::Ready(images) => images,
            OfficialLookup::Fetch(fetch) => {
                let fetched = fetch.run(http);
                self.commit(fetched, now_ms)
            }
        }
    }
}

/// 从检索结果里挑出 `dbfId` 那一条的卡图。
///
/// 返回值三态与 TS 一致：
/// - `None`：载荷结构非法（TS 抛错 → 不写缓存）；
/// - `Some(None)`：检索成功但查无此卡（TS 写负缓存）；
/// - `Some(Some(images))`：命中。
#[must_use]
pub fn parse_official_images(raw: &Value, dbf_id: i64) -> Option<Option<OfficialImages>> {
    let o = raw.as_object()?;
    let cards = o.get("cards")?.as_array()?;
    if cards.len() > 100 {
        return None;
    }
    for item in cards {
        let obj = item.as_object()?;
        if !obj.get("id").is_some_and(Value::is_number) {
            return None;
        }
    }
    for item in cards {
        let card = item.as_object()?;
        if card.get("id").and_then(Value::as_i64) != Some(dbf_id) {
            continue;
        }
        let image = pick_image(card.get("image"));
        let image_gold = pick_image(card.get("imageGold"));
        let mut image_diamond = pick_image(
            card.get("imageDiamond")
                .or_else(|| card.get("diamondImage")),
        );
        let mut image_signature = pick_image(
            card.get("imageSignature")
                .or_else(|| card.get("signatureImage"))
                .or_else(|| card.get("imagePremium")),
        );
        // 上游若改用未见过的键名，尽力从属性名里捞钻石 / 异画 HTTPS 图
        for (k, v) in card {
            let lower = k.to_ascii_lowercase();
            if image_diamond.is_none() && lower.contains("diamond") {
                image_diamond = pick_image(Some(v));
            }
            if image_signature.is_none()
                && (lower.contains("signature") || lower.contains("portraitart"))
            {
                image_signature = pick_image(Some(v));
            }
        }
        let out = OfficialImages {
            image,
            image_gold,
            image_diamond,
            image_signature,
        };
        // TS 展开式产物可能是空对象 `{}`；语义上仍是「命中但无图」
        return Some(Some(out));
    }
    Some(None)
}

fn safe_url(candidate: Option<&Value>) -> Option<String> {
    let s = candidate?.as_str()?;
    if s.is_empty() || s.len() > 4096 {
        return None;
    }
    let url = url::Url::parse(s).ok()?;
    (url.scheme() == "https"
        && url.username().is_empty()
        && url.password().is_none()
        && OFFICIAL_IMAGE_HOSTS.contains(&url.host_str()?))
    .then(|| url.to_string())
}

/// TS 的 `pick`：值本身是合法 URL 就用；是对象则扫前 20 个属性。
fn pick_image(v: Option<&Value>) -> Option<String> {
    if let Some(direct) = safe_url(v) {
        return Some(direct);
    }
    let obj = v?.as_object()?;
    obj.values().take(20).find_map(|x| safe_url(Some(x)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::http_client::StubHttpClient;
    use serde_json::json;

    const GOLD: &str = "https://d15f34w2p8l1cc.cloudfront.net/hearthstone/gold.png";
    const PLAIN: &str = "https://art.hearthstonejson.com/v1/render/latest/zhCN/256x/X.png";

    fn payload() -> Value {
        json!({ "cards": [
            { "id": 1, "image": PLAIN, "imageGold": GOLD, "customDiamondArt": "https://evil.example.com/x.png" },
            { "id": 2, "image": PLAIN }
        ] })
    }

    #[test]
    fn premium_image_picks_by_quality() {
        let images = OfficialImages {
            image_gold: Some(GOLD.into()),
            ..OfficialImages::default()
        };
        assert_eq!(
            resolve_official_premium_image(Some(&images), 1).as_deref(),
            Some(GOLD)
        );
        assert!(resolve_official_premium_image(Some(&images), 2).is_none());
        assert!(resolve_official_premium_image(None, 1).is_none());
    }

    #[test]
    fn url_encoding_matches_encode_uri_component() {
        assert_eq!(encode_uri_component("Fire Ball"), "Fire%20Ball");
        assert_eq!(
            encode_uri_component("火球术"),
            "%E7%81%AB%E7%90%83%E6%9C%AF"
        );
        assert_eq!(encode_uri_component("a-_.!~*'()"), "a-_.!~*'()");
    }

    #[test]
    fn parse_rejects_non_whitelisted_hosts() {
        let out = parse_official_images(&payload(), 1)
            .expect("valid payload")
            .expect("hit");
        assert_eq!(out.image_gold.as_deref(), Some(GOLD));
        assert!(out.image_diamond.is_none(), "非白名单主机不得进来");
        for url in [
            "https://evil.invalid\\@art.hearthstonejson.com/x",
            "https://user@art.hearthstonejson.com/x",
        ] {
            assert!(safe_url(Some(&json!(url))).is_none(), "{url}");
        }
    }

    #[test]
    fn parse_distinguishes_miss_from_invalid() {
        assert!(parse_official_images(&payload(), 999)
            .expect("valid")
            .is_none());
        assert!(parse_official_images(&json!({ "cards": [{ "id": "x" }] }), 1).is_none());
        assert!(parse_official_images(&json!([]), 1).is_none());
    }

    #[test]
    fn cache_hit_avoids_second_request() {
        let stub = StubHttpClient::new();
        let api = "https://mirror.example/cards";
        let url = official_images_url(api, "zh_CN", "火球术");
        stub.route_json(&url, &payload());
        let mut cache = OfficialImagesCache::new().with_api_base(api);
        let first = cache.images(&stub, 1, "火球术", "zh-CN", 1_000);
        assert_eq!(first.and_then(|i| i.image_gold).as_deref(), Some(GOLD));
        let _ = cache.images(&stub, 1, "火球术", "zh-CN", 2_000);
        assert_eq!(stub.call_count(&url), 1, "第二次必须命中缓存");
    }

    #[test]
    fn negative_cache_expires_after_ttl() {
        let stub = StubHttpClient::new();
        stub.route_json(
            official_images_url(
                crate::net::sources::DEFAULT_OFFICIAL_CARDS_API_BASE,
                "en_US",
                "Nope",
            ),
            &payload(),
        );
        let mut cache = OfficialImagesCache::new();
        assert!(cache.images(&stub, 999, "Nope", "en", 0).is_none());
        assert_eq!(cache.len(), 1);
        // TTL 内仍走负缓存
        assert!(cache.images(&stub, 999, "Nope", "en", 10).is_none());
        assert_eq!(
            stub.call_count(&official_images_url(
                crate::net::sources::DEFAULT_OFFICIAL_CARDS_API_BASE,
                "en_US",
                "Nope"
            )),
            1
        );
        // TTL 到期后重查
        assert!(cache
            .images(&stub, 999, "Nope", "en", OFFICIAL_IMAGES_NEGATIVE_TTL_MS)
            .is_none());
        assert_eq!(
            stub.call_count(&official_images_url(
                crate::net::sources::DEFAULT_OFFICIAL_CARDS_API_BASE,
                "en_US",
                "Nope"
            )),
            2
        );
    }

    #[test]
    fn breaker_opens_after_threshold_and_stops_requests() {
        let stub = StubHttpClient::new();
        let url = official_images_url(
            crate::net::sources::DEFAULT_OFFICIAL_CARDS_API_BASE,
            "en_US",
            "X",
        );
        stub.route_status(&url, 500);
        let mut cache = OfficialImagesCache::new();
        for _ in 0..OFFICIAL_IMAGES_BREAKER_THRESHOLD {
            assert!(cache.images(&stub, 1, "X", "en", 0).is_none());
        }
        let status = cache.breaker_status(0);
        assert!(status.open, "达到阈值应熔断");
        assert_eq!(status.failures, 0, "熔断后计数归零");
        let before = stub.call_count(&url);
        assert!(cache.images(&stub, 1, "X", "en", 0).is_none());
        assert_eq!(stub.call_count(&url), before, "熔断期内不再发请求");
        // 冷却到期后放行一次
        assert!(cache
            .images(&stub, 1, "X", "en", OFFICIAL_IMAGES_BREAKER_COOLDOWN_MS + 1)
            .is_none());
        assert_eq!(stub.call_count(&url), before + 1);
    }

    #[test]
    fn success_resets_breaker() {
        let stub = StubHttpClient::new();
        stub.route_status(
            official_images_url(
                crate::net::sources::DEFAULT_OFFICIAL_CARDS_API_BASE,
                "en_US",
                "bad",
            ),
            500,
        );
        stub.route_json(
            official_images_url(
                crate::net::sources::DEFAULT_OFFICIAL_CARDS_API_BASE,
                "en_US",
                "good",
            ),
            &payload(),
        );
        let mut cache = OfficialImagesCache::new();
        assert!(cache.images(&stub, 1, "bad", "en", 0).is_none());
        assert_eq!(cache.breaker_status(0).failures, 1);
        assert!(cache.images(&stub, 1, "good", "en", 0).is_some());
        assert_eq!(cache.breaker_status(0).failures, 0);
    }

    /// 外审 A15：出网挪到缓存锁外后，同一张卡的两次未命中可能各自出网。写回时核对并发：先到的
    /// 有效命中不被后到的覆盖；后到的失败计入熔断，但仍交回已写进的命中、不写负缓存。
    #[test]
    fn commit_checks_for_a_concurrent_write() {
        let stub = StubHttpClient::new();
        let url = official_images_url(
            crate::net::sources::DEFAULT_OFFICIAL_CARDS_API_BASE,
            "en_US",
            "X",
        );
        stub.route_json(&url, &payload());
        let mut cache = OfficialImagesCache::new();
        let fetches: Vec<OfficialFetch> = (0..3)
            .filter_map(|_| match cache.lookup(1, "X", "en", 0) {
                OfficialLookup::Fetch(f) => Some(f),
                OfficialLookup::Ready(_) => None,
            })
            .collect();
        assert_eq!(
            fetches.len(),
            3,
            "写回之前三次查询都未命中，各自交回待发检索"
        );
        let mut fetches = fetches.into_iter();
        let mut next = || fetches.next().expect("还有待发检索");
        let first = cache.commit(next().run(&stub), 0).expect("命中");
        assert_eq!(first.image_gold.as_deref(), Some(GOLD));
        // 后到的那份载荷不同（服务端换了图）：以先到的为准
        stub.route_json(&url, &json!({ "cards": [{ "id": 1, "image": PLAIN }] }));
        assert_eq!(cache.commit(next().run(&stub), 0).as_ref(), Some(&first));
        // 后到的失败：计熔断，交回已写进的命中
        stub.route_status(&url, 500);
        assert_eq!(cache.commit(next().run(&stub), 0).as_ref(), Some(&first));
        assert_eq!(cache.breaker_status(0).failures, 1);
        assert_eq!(cache.len(), 1);
        match cache.lookup(1, "X", "en", 0) {
            OfficialLookup::Ready(hit) => assert_eq!(hit.as_ref(), Some(&first)),
            OfficialLookup::Fetch(_) => panic!("写回后应命中缓存，不再出网"),
        }
        assert_eq!(stub.call_count(&url), 3);
    }

    #[test]
    fn empty_images_entry_is_still_a_hit() {
        let out = parse_official_images(&json!({ "cards": [{ "id": 3 }] }), 3)
            .expect("valid")
            .expect("hit");
        assert!(out.is_empty());
    }
}
