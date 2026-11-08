//! 卡库 / 卡图数据源的**基址**与用户镜像覆盖。
//!
//! 大陆网络下 HearthstoneJSON 与 Firestone 的 CDN 常常连不上或很慢。云统计的端点早就能在
//! `<userData>/cloud-endpoints.json` 里覆盖（[`crate::cloud::endpoints`]），卡库与卡图却是写死的。
//! 这里把五个根地址收成 [`DataSourceBases`]，从**同一个覆盖文件**读五个新增键：
//!
//! | 键 | 缺省 | 派生地址 |
//! | --- | --- | --- |
//! | `cardsApiBase` | `https://api.hearthstonejson.com/v1` | `{base}/{build}/{locale}/cards.json`（回落 `{base}/latest/{locale}/cards.json`）、`{base}/latest/` |
//! | `cardArtBase` | `https://art.hearthstonejson.com/v1` | `{base}/tiles/{id}.png`、`{base}/render/latest/{locale}/{size}x/{id}.png`、战棋卡另有 `{base}/bgs/latest/{locale}/{size}x/{id}.png` |
//! | `premiumArtBase` | `https://static.firestoneapp.com/cards` | `{base}/{locale}/{size}/{id}{品质后缀}.png` |
//! | `cnCardsApiBase` | `https://webapi.blizzard.cn/hs-cards-api-server/api` | `{base}/web/cards/constructed`（国服官网卡库兜底） |
//! | `officialCardsApiBase` | `https://hearthstone.blizzard.com/en-us/api/cards` | 标准系列、关联卡与品质图检索（查询参数保持上游结构） |
//!
//! # 磁盘格式与兼容（R2）
//!
//! 覆盖文件仍是 `cloud-endpoints.json`，无版本、逐字段校验：
//!
//! - 文件缺失 / 不是 JSON 对象 → 五项全用缺省；
//! - 某项不是合法基址（非 https、带账号口令 / 查询串 / 片段、含空白或 `..`、超长）→ 只这一项回落缺省，
//!   键名记进 [`DataSourcesLoadResult::rejected`]；
//! - 云统计的加载器（新旧两版都）只认自己的键，文件里多出这五个键对它们没有影响，
//!   老文件（只有云统计键）读进来五项全是缺省。
//!
//! 镜像须保持与上游**相同的路径结构**：只换根地址，文件名与目录层级照旧。重定向仍只跟同主机
//! （[`crate::net::policy::redirect_target`]），镜像要直接给最终主机。

use serde_json::Value;
use url::Url;

/// HearthstoneJSON API 根（卡表与 build 目录）。
pub const DEFAULT_CARDS_API_BASE: &str = "https://api.hearthstonejson.com/v1";
/// HearthstoneJSON 卡图根（小图 tile 与整卡 render）。
pub const DEFAULT_CARD_ART_BASE: &str = "https://art.hearthstonejson.com/v1";
/// Firestone 品质整卡图根（金色 / 钻石 / 异画）。
pub const DEFAULT_PREMIUM_ART_BASE: &str = "https://static.firestoneapp.com/cards";
/// 国服官网卡牌浏览器的数据接口根（见 [`crate::cards::cn_official`]）。
pub const DEFAULT_CN_CARDS_API_BASE: &str = "https://webapi.blizzard.cn/hs-cards-api-server/api";
/// 暴雪官网卡牌接口（标准系列、关联卡与品质图检索共用）。
pub const DEFAULT_OFFICIAL_CARDS_API_BASE: &str =
    "https://hearthstone.blizzard.com/en-us/api/cards";

/// 基址长度上限（与云统计 `base` 同口径）。
const MAX_BASE_LEN: usize = 2048;

/// 五个可覆盖的数据源根地址。末尾不带 `/`。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataSourceBases {
    /// HearthstoneJSON API 根（`cardsApiBase`）。
    pub cards_api: String,
    /// HearthstoneJSON 卡图根（`cardArtBase`）。
    pub card_art: String,
    /// Firestone 品质整卡图根（`premiumArtBase`）。
    pub premium_art: String,
    /// 国服官网卡库接口根（`cnCardsApiBase`）。
    pub cn_cards_api: String,
    /// 暴雪官网卡牌接口（`officialCardsApiBase`）。
    pub official_cards_api: String,
}

impl Default for DataSourceBases {
    fn default() -> Self {
        Self {
            cards_api: DEFAULT_CARDS_API_BASE.to_string(),
            card_art: DEFAULT_CARD_ART_BASE.to_string(),
            premium_art: DEFAULT_PREMIUM_ART_BASE.to_string(),
            cn_cards_api: DEFAULT_CN_CARDS_API_BASE.to_string(),
            official_cards_api: DEFAULT_OFFICIAL_CARDS_API_BASE.to_string(),
        }
    }
}

/// 覆盖文件里的五个键。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SourceField {
    CardsApi,
    CardArt,
    PremiumArt,
    CnCardsApi,
    OfficialCardsApi,
}

impl SourceField {
    /// 全部字段（覆盖文件的读取顺序）。
    pub const ALL: [Self; 5] = [
        Self::CardsApi,
        Self::CardArt,
        Self::PremiumArt,
        Self::CnCardsApi,
        Self::OfficialCardsApi,
    ];

    /// 覆盖文件里的 JSON 键名（camelCase）。
    #[must_use]
    pub fn key(self) -> &'static str {
        match self {
            Self::CardsApi => "cardsApiBase",
            Self::CardArt => "cardArtBase",
            Self::PremiumArt => "premiumArtBase",
            Self::CnCardsApi => "cnCardsApiBase",
            Self::OfficialCardsApi => "officialCardsApiBase",
        }
    }
}

impl DataSourceBases {
    /// 按字段取基址。
    #[must_use]
    pub fn get(&self, field: SourceField) -> &str {
        match field {
            SourceField::CardsApi => &self.cards_api,
            SourceField::CardArt => &self.card_art,
            SourceField::PremiumArt => &self.premium_art,
            SourceField::CnCardsApi => &self.cn_cards_api,
            SourceField::OfficialCardsApi => &self.official_cards_api,
        }
    }

    fn set(&mut self, field: SourceField, value: String) {
        match field {
            SourceField::CardsApi => self.cards_api = value,
            SourceField::CardArt => self.card_art = value,
            SourceField::PremiumArt => self.premium_art = value,
            SourceField::CnCardsApi => self.cn_cards_api = value,
            SourceField::OfficialCardsApi => self.official_cards_api = value,
        }
    }

    /// HearthstoneJSON 卡表（缺省即 [`crate::cards::snapshot::hsjson_cards_url`]）。
    #[must_use]
    pub fn hsjson_cards_url(&self, locale: &str) -> String {
        format!("{}/latest/{locale}/cards.json", self.cards_api)
    }

    /// 指定 build 的 HearthstoneJSON 卡表（缺省即 [`crate::cards::snapshot::hsjson_build_cards_url`]）。
    ///
    /// 卡表按 build 目录取，内容与 build 号由路径绑定；`latest/` 别名在 CDN 上与目录索引
    /// 各自缓存（`stale-while-revalidate=1800`），两者可以不同步。镜像没有逐 build 目录时调用方回落到
    /// [`Self::hsjson_cards_url`]。
    #[must_use]
    pub fn hsjson_build_cards_url(&self, build: i64, locale: &str) -> String {
        format!("{}/{build}/{locale}/cards.json", self.cards_api)
    }

    /// HearthstoneJSON 当前 build 目录索引（缺省即 [`crate::cards::snapshot::HSJSON_LATEST_INDEX_URL`]）。
    #[must_use]
    pub fn hsjson_latest_index_url(&self) -> String {
        format!("{}/latest/", self.cards_api)
    }

    /// 列表行小图。`card_id` 须已过白名单（`[A-Za-z0-9_]`）。
    #[must_use]
    pub fn art_tile_url(&self, card_id: &str) -> String {
        format!("{}/tiles/{card_id}.png", self.card_art)
    }

    /// HearthstoneJSON 普通整卡图。
    #[must_use]
    pub fn art_render_url(&self, locale: &str, size: i64, card_id: &str) -> String {
        format!(
            "{}/render/latest/{locale}/{size}x/{card_id}.png",
            self.card_art
        )
    }

    /// HearthstoneJSON 战棋整卡图（`bgs` 渲染路径，真机缺陷 #15）：战棋英雄技能 / 衍生随从在 `render`
    /// 路径下常常没有图。只给战棋卡号用（[`crate::art::url::is_battlegrounds_art_id`]）。
    #[must_use]
    pub fn art_bgs_render_url(&self, locale: &str, size: i64, card_id: &str) -> String {
        format!(
            "{}/bgs/latest/{locale}/{size}x/{card_id}.png",
            self.card_art
        )
    }

    /// HearthstoneJSON 原画（512 方图 JPEG，不是整卡图）：新战棋英雄本体 `render` / `bgs` 两档都没有整卡图时
    /// 的最后一档（真机缺陷 #15），只给 [`crate::art::url::card_art_original_fallback_url`] 用。
    #[must_use]
    pub fn art_original_url(&self, card_id: &str) -> String {
        format!("{}/512x/{card_id}.jpg", self.card_art)
    }

    /// Firestone 品质整卡图；`file` 是 `<cardId><品质后缀>.png`。
    #[must_use]
    pub fn premium_render_url(&self, locale: &str, size: i64, file: &str) -> String {
        format!("{}/{locale}/{size}/{file}", self.premium_art)
    }

    /// 国服官网卡牌浏览器的检索接口（POST JSON）。
    #[must_use]
    pub fn cn_cards_search_url(&self) -> String {
        format!("{}/web/cards/constructed", self.cn_cards_api)
    }
}

/// 基址校验与归一：只收 https、带主机、无账号口令 / 查询串 / 片段、无空白与 `..`；
/// 去掉末尾的 `/`。不合法返回 `None`。
#[must_use]
pub fn sanitize_source_base(raw: &str) -> Option<String> {
    let value = raw.trim();
    if value.is_empty() || value.len() > MAX_BASE_LEN {
        return None;
    }
    if value
        .chars()
        .any(|c| c.is_whitespace() || c.is_control() || matches!(c, '?' | '#' | '\\'))
    {
        return None;
    }
    let rest = value.strip_prefix("https://")?;
    // `https:///v1` 在 WHATWG 解析下会把 `v1` 当主机，这里按字面拒掉（与云统计 `base` 同口径）
    if rest.is_empty() || rest.starts_with('/') || value.contains("..") {
        return None;
    }
    let url = Url::parse(value).ok()?;
    if url.scheme() != "https" || !url.username().is_empty() || url.password().is_some() {
        return None;
    }
    if url.host_str().is_none_or(str::is_empty) {
        return None;
    }
    Some(value.trim_end_matches('/').to_string())
}

/// [`load_data_source_bases`] 的结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataSourcesLoadResult {
    pub bases: DataSourceBases,
    /// 覆盖文件里被采纳的键。
    pub overridden: Vec<&'static str>,
    /// 覆盖文件里存在但校验失败、已回落缺省的键。
    pub rejected: Vec<&'static str>,
}

/// 从覆盖文件（已解析的 JSON）读数据源基址。`None` / 非对象 → 全缺省。
///
/// 读盘与解析由调用方做（与 [`crate::cloud::endpoints::load_cloud_endpoints_config`] 同口径，
/// 两者读的是同一份 `cloud-endpoints.json`）。
#[must_use]
pub fn load_data_source_bases(raw: Option<&Value>) -> DataSourcesLoadResult {
    let mut bases = DataSourceBases::default();
    let mut overridden = Vec::new();
    let mut rejected = Vec::new();
    if let Some(o) = raw.and_then(Value::as_object) {
        for field in SourceField::ALL {
            let Some(value) = o.get(field.key()) else {
                continue;
            };
            match value.as_str().and_then(sanitize_source_base) {
                Some(base) => {
                    bases.set(field, base);
                    overridden.push(field.key());
                }
                None => rejected.push(field.key()),
            }
        }
    }
    DataSourcesLoadResult {
        bases,
        overridden,
        rejected,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cards::snapshot::{
        hsjson_build_cards_url, hsjson_cards_url, HSJSON_LATEST_INDEX_URL,
    };
    use serde_json::json;

    /// 缺省基址派生出的地址必须与改造前写死的地址完全相同（HSJSON 地址对照 `cards::snapshot` 的常量，卡图地址对照本用例里保留的字面量）——镜像覆盖是纯增量。
    #[test]
    fn defaults_reproduce_the_hardcoded_urls() {
        let b = DataSourceBases::default();
        assert_eq!(b.hsjson_cards_url("zhCN"), hsjson_cards_url("zhCN"));
        assert_eq!(
            b.hsjson_build_cards_url(251_952, "zhCN"),
            hsjson_build_cards_url(251_952, "zhCN")
        );
        assert_eq!(
            hsjson_build_cards_url(251_952, "zhCN"),
            "https://api.hearthstonejson.com/v1/251952/zhCN/cards.json"
        );
        assert_eq!(b.hsjson_latest_index_url(), HSJSON_LATEST_INDEX_URL);
        assert_eq!(
            b.art_tile_url("CS2_029"),
            "https://art.hearthstonejson.com/v1/tiles/CS2_029.png"
        );
        assert_eq!(
            b.art_render_url("zhCN", 256, "CS2_029"),
            "https://art.hearthstonejson.com/v1/render/latest/zhCN/256x/CS2_029.png"
        );
        assert_eq!(
            b.art_bgs_render_url("zhCN", 512, "BG31_HERO_802pt4"),
            "https://art.hearthstonejson.com/v1/bgs/latest/zhCN/512x/BG31_HERO_802pt4.png"
        );
        assert_eq!(
            b.art_original_url("BG31_HERO_802"),
            "https://art.hearthstonejson.com/v1/512x/BG31_HERO_802.jpg"
        );
        assert_eq!(
            b.premium_render_url("enUS", 512, "CS2_029_golden.png"),
            "https://static.firestoneapp.com/cards/enUS/512/CS2_029_golden.png"
        );
        assert_eq!(
            b.cn_cards_search_url(),
            "https://webapi.blizzard.cn/hs-cards-api-server/api/web/cards/constructed"
        );
    }

    #[test]
    fn base_validation_is_https_only_and_strips_trailing_slashes() {
        assert_eq!(
            sanitize_source_base(" https://mirror.example.cn/hsjson/v1/ ").as_deref(),
            Some("https://mirror.example.cn/hsjson/v1")
        );
        assert_eq!(
            sanitize_source_base("https://m.example.cn:8443/a").as_deref(),
            Some("https://m.example.cn:8443/a")
        );
        for bad in [
            "",
            "   ",
            "http://mirror.example.cn/v1",
            "ftp://mirror.example.cn",
            "mirror.example.cn/v1",
            "https://",
            "https:///v1",
            "https://user:pass@mirror.example.cn/v1",
            "https://user@mirror.example.cn/v1",
            "https://mirror.example.cn/v1?token=1",
            "https://mirror.example.cn/v1#frag",
            "https://mirror.example.cn/a b",
            "https://mirror.example.cn/../etc",
            "https://mirror.example.cn\\v1",
            "javascript:alert(1)",
        ] {
            assert!(sanitize_source_base(bad).is_none(), "应拒收：{bad:?}");
        }
        assert!(sanitize_source_base(&format!("https://m.cn/{}", "a".repeat(2100))).is_none());
    }

    /// R2：文件缺失 / 损坏（不是对象）一律全缺省。
    #[test]
    fn missing_or_broken_override_falls_back_to_defaults() {
        for raw in [None, Some(json!([])), Some(json!("x")), Some(json!(null))] {
            let out = load_data_source_bases(raw.as_ref());
            assert_eq!(out.bases, DataSourceBases::default());
            assert!(out.overridden.is_empty() && out.rejected.is_empty());
        }
    }

    /// R2：老文件只有云统计键 → 五项全缺省，且不算拒收。
    #[test]
    fn legacy_cloud_only_file_leaves_sources_untouched() {
        let raw = json!({
            "base": "https://mirror.example.com/api",
            "arenaCardsPath": "arena/{mode}/{time}/{context}.json"
        });
        let out = load_data_source_bases(Some(&raw));
        assert_eq!(out.bases, DataSourceBases::default());
        assert!(out.overridden.is_empty() && out.rejected.is_empty());
    }

    #[test]
    fn valid_fields_override_and_invalid_fields_fall_back_one_by_one() {
        let raw = json!({
            "cardsApiBase": "https://hsjson.mirror.cn/v1/",
            "cardArtBase": "http://insecure.mirror.cn/v1",
            "premiumArtBase": 42,
            "cnCardsApiBase": "https://cn.mirror.cn/api",
            "officialCardsApiBase": "https://official.mirror.cn/cards/"
        });
        let out = load_data_source_bases(Some(&raw));
        assert_eq!(out.bases.cards_api, "https://hsjson.mirror.cn/v1");
        assert_eq!(
            out.bases.card_art, DEFAULT_CARD_ART_BASE,
            "非 https 回落缺省"
        );
        assert_eq!(
            out.bases.premium_art, DEFAULT_PREMIUM_ART_BASE,
            "非字符串回落缺省"
        );
        assert_eq!(out.bases.cn_cards_api, "https://cn.mirror.cn/api");
        assert_eq!(
            out.bases.official_cards_api,
            "https://official.mirror.cn/cards"
        );
        assert_eq!(
            out.overridden,
            vec!["cardsApiBase", "cnCardsApiBase", "officialCardsApiBase"]
        );
        assert_eq!(out.rejected, vec!["cardArtBase", "premiumArtBase"]);
        assert_eq!(
            out.bases.hsjson_cards_url("enUS"),
            "https://hsjson.mirror.cn/v1/latest/enUS/cards.json"
        );
        assert_eq!(
            out.bases.get(SourceField::CnCardsApi),
            "https://cn.mirror.cn/api"
        );
    }

    /// 同一份覆盖文件里多出这五个键，云统计的加载器照旧只认自己的键、不拒收。
    #[test]
    fn cloud_endpoint_loader_ignores_the_new_keys() {
        let raw = json!({
            "base": "https://mirror.example.com/api",
            "cardsApiBase": "https://hsjson.mirror.cn/v1",
            "cardArtBase": "https://art.mirror.cn/v1"
        });
        let defaults = crate::cloud::endpoints::default_cloud_endpoints();
        let cloud = crate::cloud::endpoints::load_cloud_endpoints_config(Some(&raw), &defaults);
        assert_eq!(cloud.config.base, "https://mirror.example.com/api");
        assert_eq!(cloud.overridden, vec!["base"]);
        assert!(cloud.rejected.is_empty(), "{:?}", cloud.rejected);
    }
}
