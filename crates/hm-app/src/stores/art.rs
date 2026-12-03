//! 卡图：卡图缓存与回源池的借用、官网品质图与国服兜底（`card_art::ArtSink` 的实现）。

use super::*;

impl crate::card_art::ArtSink for Stores {
    fn art_fetch(&self) -> &crate::card_art::ArtFetchPool {
        Stores::art_fetch(self)
    }

    fn card_art_root(&self) -> &Path {
        Stores::card_art_root(self)
    }

    fn art_printing_id(&self, card_id: &str) -> Option<String> {
        let prefix = card_id.get(.."CORE_".len())?;
        if !prefix.eq_ignore_ascii_case("CORE_") {
            return None;
        }
        self.cards_snapshot()
            .get_by_printing(card_id)
            .filter(|card| card.id != card_id)
            .map(|card| card.id.clone())
    }

    fn http(&self) -> Arc<dyn HttpClient> {
        Stores::http(self)
    }

    fn art_fetch_config(&self) -> (std::time::Duration, DataSourceBases) {
        self.with_art(|cache| (cache.fetch_timeout(), cache.bases().clone()))
    }

    fn store_fetched_art(&self, file: &Path, bytes: &[u8]) -> bool {
        self.with_art(|cache| cache.store_fetched(file, bytes))
    }

    fn official_premium_art(
        &self,
        http: &dyn HttpClient,
        art: &hm_data::art::url::NormalizedCardArt,
        timeout: std::time::Duration,
    ) -> Option<Vec<u8>> {
        use hm_data::art::url::{CardArtKind, CardArtPremium};
        let premium = match (art.kind, art.premium) {
            (CardArtKind::Render, CardArtPremium::Golden) => 1,
            (CardArtKind::Render, CardArtPremium::Diamond) => 2,
            (CardArtKind::Render, CardArtPremium::Signature) => 3,
            _ => return None,
        };
        let db = self.cards_snapshot();
        // 官网按本地卡名检索，再以 dbfId 精确匹配；不让请求自己提供 URL 或检索身份。
        if db.locale != art.locale {
            return None;
        }
        let card = db.get(&art.card_id).filter(|card| card.dbf_id > 0)?;
        let images = self.official_images(http, card.dbf_id, &card.name, art.locale)?;
        let url = hm_data::cards::official::resolve_official_premium_image(Some(&images), premium)?;
        let request =
            hm_data::net::HttpRequest::new(url, hm_data::art::cache::CARD_ART_MAX_BYTES, timeout);
        match http.fetch_bytes_limited(&request) {
            Ok(bytes) => hm_data::art::cache::looks_like_image(&bytes).then_some(bytes),
            Err(err) => {
                tracing::debug!("[card-art] 官网品质图下载失败：{err}");
                None
            }
        }
    }

    /// 国服官网卡库兜底：设置开启、中文整卡图、卡库里查得到 dbfId 与
    /// 中文卡名时才试。检索用卡库只读快照里的中文卡名（国服接口只有中文），按 dbfId 精确匹配；失败如实记进
    /// [`Stores::cn_fallback`]（状态页「网络」行），这里只返回有没有拿到图。
    fn cn_fallback_art(
        &self,
        http: &dyn HttpClient,
        art: &hm_data::art::url::NormalizedCardArt,
    ) -> Option<Vec<u8>> {
        // 品质键不走国服兜底：国服接口缺金卡图时回的是普图，同样不能落进品质键
        if !self.cn_fallback_enabled()
            || !hm_data::cards::cn_official::cn_fallback_applies(art)
            || art.premium != hm_data::art::url::CardArtPremium::Plain
        {
            return None;
        }
        let db = self.cards_snapshot();
        // 卡库不是中文时按卡名检索必然落空，不白打一次
        if db.locale != "zhCN" {
            return None;
        }
        let (dbf_id, name) = db.get(&art.card_id).map(|c| (c.dbf_id, c.name.clone()))?;
        let search_url = self.data_sources().cn_cards_search_url();
        let now = hm_data::clock::system_now_ms();
        match self
            .cn_fallback()
            .card_art(http, &search_url, art, dbf_id, &name, now)
        {
            Ok(bytes) => bytes,
            Err(err) => {
                tracing::debug!("[card-art] 国服官网卡库兜底失败（{}）：{err}", art.card_id);
                None
            }
        }
    }

    fn art_wait_budget(&self, base: std::time::Duration) -> std::time::Duration {
        Stores::art_wait_budget(self, base)
    }
}

impl Stores {
    pub fn with_art<R>(&self, f: impl FnOnce(&mut CardArtCache) -> R) -> R {
        f(&mut self.art.lock())
    }

    /// 卡图缓存根目录（不可变，无锁）。
    #[must_use]
    pub fn card_art_root(&self) -> &Path {
        &self.art_root
    }

    /// 卡图回源池。
    #[must_use]
    pub fn art_fetch(&self) -> &crate::card_art::ArtFetchPool {
        &self.art_fetch
    }

    /// 官网卡图缓存。**闭包里不得出网**：只做 `lookup` / `commit`，检索本身在锁外
    /// `OfficialFetch::run`（见 `Stores::official_images`）。
    pub fn with_official<R>(&self, f: impl FnOnce(&mut OfficialImagesCache) -> R) -> R {
        f(&mut self.official.lock())
    }

    /// 品质回源所需的官网地址：短持缓存锁查 / 写，检索出网在锁外。
    pub(crate) fn official_images(
        &self,
        http: &dyn HttpClient,
        dbf_id: i64,
        name: &str,
        lang: &str,
    ) -> Option<hm_data::cards::official::OfficialImages> {
        use hm_data::cards::official::OfficialLookup;
        let now = hm_data::clock::system_now_ms();
        match self.with_official(|cache| cache.lookup(dbf_id, name, lang, now)) {
            OfficialLookup::Ready(images) => images,
            OfficialLookup::Fetch(fetch) => {
                if !self.art_fetch.allow_official_fetch(now) {
                    return None;
                }
                let fetched = fetch.run(http);
                self.with_official(|cache| cache.commit(fetched, hm_data::clock::system_now_ms()))
            }
        }
    }

    /// 卡图协议请求等一次回源的预算：离线快照模式下收紧到快超时。
    #[must_use]
    pub fn art_wait_budget(&self, base: std::time::Duration) -> std::time::Duration {
        self.net_health.wait_budget(base)
    }
}
