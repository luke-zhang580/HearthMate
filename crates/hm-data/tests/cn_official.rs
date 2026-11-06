//! 国服官网卡牌浏览器适配层的夹具测试（F1-08 / WP-4F）。
//!
//! 夹具 `fixtures/cn-official/constructed-search-fireball.json` 是 2026-09-23 对
//! `POST https://webapi.blizzard.cn/hs-cards-api-server/api/web/cards/constructed`
//! 以 `text_filter: "火球术"`、`set: "wild"` 实抓的原始响应（只经 prettier 排版），
//! 用来锁住「国服格式 → 适配形态」的映射：接口改版时这里先红。

use hm_data::art::url::{normalize_card_art, CardArtKind, CardArtPremium};
use hm_data::cards::cn_official::{
    cn_cards_search_body, parse_cn_cards_page, CnCardsFallback, CN_CARDS_PAGE_SIZE,
    CN_CARD_IMAGE_HOSTS,
};
use hm_data::net::http_client::{HttpClient, HttpError, HttpMethod, HttpRequest, HttpResponse};
use hm_data::net::sources::DataSourceBases;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Mutex;

/// 按 URL 应答的离线桩（未登记的地址 404），记下收到的每个请求。
#[derive(Debug, Default)]
struct Routes {
    bodies: HashMap<String, Vec<u8>>,
    seen: Mutex<Vec<HttpRequest>>,
}

impl Routes {
    fn requests(&self, url: &str) -> Vec<HttpRequest> {
        let seen = self.seen.lock().expect("请求记录");
        seen.iter().filter(|r| r.url == url).cloned().collect()
    }
}

impl HttpClient for Routes {
    fn fetch_response_limited_with_progress(
        &self,
        req: &HttpRequest,
        _progress: &mut dyn FnMut(u64, Option<u64>),
    ) -> Result<HttpResponse, HttpError> {
        self.seen.lock().expect("请求记录").push(req.clone());
        self.bodies
            .get(&req.url)
            .cloned()
            .map(HttpResponse::ok)
            .ok_or(HttpError::Status(404))
    }
}

const FIXTURE: &str = include_str!("fixtures/cn-official/constructed-search-fireball.json");

const PNG: [u8; 16] = [
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 13, b'I', b'H', b'D', b'R',
];

fn fixture() -> Value {
    serde_json::from_str(FIXTURE).expect("夹具是合法 JSON")
}

#[test]
fn real_response_maps_to_the_adapter_shape() {
    let page = parse_cn_cards_page(&fixture()).expect("实抓响应能解析");
    assert_eq!(page.total, Some(7));
    assert_eq!(page.cards.len(), 7);
    // 国服 `id` 即 dbfId：经典火球术 315、核心火球术 69501
    let legacy = page
        .cards
        .iter()
        .find(|c| c.dbf_id == 315)
        .expect("经典火球术");
    assert_eq!(legacy.name, "火球术");
    assert_eq!(legacy.cost, Some(4));
    assert_eq!(legacy.attack, None, "法术的 attack 是 null");
    assert_eq!(legacy.card_set_id, Some(1635));
    assert!(legacy.collectible);
    assert!(legacy.image.is_some() && legacy.image_gold.is_some());
    let core = page
        .cards
        .iter()
        .find(|c| c.dbf_id == 69501)
        .expect("核心火球术");
    assert_eq!(core.image_gold, None, "空串即无金图");
    assert_eq!(
        core.image_for(CardArtPremium::Golden),
        core.image.as_deref(),
        "无金图时金卡退回普通卡面"
    );
    // 所有卡面都在国内 CDN 白名单里
    for card in &page.cards {
        for link in [&card.image, &card.image_gold, &card.crop_image]
            .into_iter()
            .flatten()
        {
            let host = url::Url::parse(link)
                .expect("合法 URL")
                .host_str()
                .expect("有主机")
                .to_string();
            assert!(CN_CARD_IMAGE_HOSTS.contains(&host.as_str()), "{link}");
        }
    }
}

#[test]
fn fallback_fetches_the_chinese_face_through_the_configured_endpoint() {
    let page = parse_cn_cards_page(&fixture()).expect("解析");
    let legacy = page
        .cards
        .iter()
        .find(|c| c.dbf_id == 315)
        .expect("经典火球术");
    let plain = legacy.image.clone().expect("普通卡面");
    let gold = legacy.image_gold.clone().expect("金卡卡面");
    // 走覆盖文件里的镜像地址，缺省地址一次都不碰
    let bases = DataSourceBases {
        cn_cards_api: "https://cn.mirror.example/api".to_string(),
        ..DataSourceBases::default()
    };
    let search = bases.cn_cards_search_url();
    let stub = Routes {
        bodies: HashMap::from([
            (search.clone(), fixture().to_string().into_bytes()),
            (plain.clone(), PNG.to_vec()),
            (gold.clone(), PNG.to_vec()),
        ]),
        ..Routes::default()
    };
    let fb = CnCardsFallback::new();
    let golden = normalize_card_art(
        "CS2_029",
        CardArtKind::Render,
        Some(1),
        Some("zhCN"),
        Some(256),
    )
    .expect("合法请求");
    let bytes = fb
        .card_art(&stub, &search, &golden, 315, "火球术", 0)
        .expect("国服可用")
        .expect("有卡面");
    assert_eq!(bytes, PNG.to_vec());
    assert_eq!(stub.requests(&gold).len(), 1, "金卡取金图");
    assert!(stub.requests(&plain).is_empty());
    assert!(stub
        .requests(&DataSourceBases::default().cn_cards_search_url())
        .is_empty());
    // 请求形态：POST JSON，请求体只有公开检索条件（唯一变量是卡名），请求头只有 UA 与 Content-Type
    let sent = stub.requests(&search).pop().expect("发过检索");
    assert_eq!(sent.method, HttpMethod::Post);
    let body: Value =
        serde_json::from_slice(sent.body.as_deref().expect("请求体")).expect("请求体是 JSON");
    assert_eq!(body, cn_cards_search_body("火球术", CN_CARDS_PAGE_SIZE));
    let header_names: Vec<String> = sent
        .fetch_policy()
        .merged_headers()
        .into_iter()
        .map(|(name, _)| name.to_ascii_lowercase())
        .collect();
    assert_eq!(header_names, vec!["user-agent", "content-type"]);
    assert!(fb.last_error().is_none());
}
