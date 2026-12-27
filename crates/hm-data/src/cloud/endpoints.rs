//! Firestone 公开统计端点配置：内置默认 + 用户覆盖 + 本机解包热修。
//!
//! # 磁盘格式
//!
//! `<userData>/cloud-endpoints.json`：`CloudEndpointsConfig` 的**部分**字段（逐字段校验，
//! 非法字段回退内置）。与旧版数据兼容：老用户已有的覆盖文件继续生效。

use crate::cards::firestone::FirestonePack;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::LazyLock;

/// Firestone 公开端点统一配置。路径为模板，占位符
/// `{mmr}` / `{time}` / `{mode}` / `{format}` / `{rank}` / `{id}` / `{context}`
/// 由白名单切片值填充。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudEndpointsConfig {
    pub base: String,
    pub bg_hero_overview_path: String,
    pub arena_cards_path: String,
    pub arena_draft_path: String,
    pub arena_classes_path: String,
    pub constructed_overview_path: String,
    pub constructed_archetype_path: String,
    pub arena_discover_path: String,
    /// 战棋饰品统计。覆盖文件里没有这个键（老用户）→ 用内置。
    pub bg_trinket_stats_path: String,
    /// 竞技场传说组统计（区分 `arena` / `arena-underground`）。
    pub arena_legendary_buckets_path: String,
}

/// 用户覆盖文件名（`userData` 下）。
pub const CLOUD_ENDPOINTS_FILE: &str = "cloud-endpoints.json";

impl Default for CloudEndpointsConfig {
    fn default() -> Self {
        default_cloud_endpoints()
    }
}

/// 内置默认端点。
#[must_use]
pub fn default_cloud_endpoints() -> CloudEndpointsConfig {
    CloudEndpointsConfig {
        base: "https://static.zerotoheroes.com/api".into(),
        bg_hero_overview_path: "bgs/hero-stats/{mmr}/{time}/overview-from-hourly.gz.json".into(),
        arena_cards_path: "arena/stats/cards/{mode}/{time}/{context}.gz.json".into(),
        arena_draft_path: "arena/stats/draft/{mode}/{time}/{context}.gz.json".into(),
        arena_classes_path: "arena/stats/classes/{mode}/{time}/overview.gz.json".into(),
        constructed_overview_path:
            "constructed/stats/archetypes/{format}/{rank}/{time}/overview-from-hourly.gz.json"
                .into(),
        constructed_archetype_path:
            "constructed/stats/archetypes/{format}/{rank}/{time}/archetype/{id}.gz.json".into(),
        arena_discover_path: "arena/stats/discover/latest.gz.json".into(),
        // Firestone 客户端 `BGS_TRINKETS_URL` 同一路径（mmr 分层在载荷里，URL 只带时间窗）
        bg_trinket_stats_path: "bgs/trinket-stats/{time}/overview-from-hourly.gz.json".into(),
        // Firestone `ArenaRefService` `LEGENDARY_BUCKETS_URL`
        arena_legendary_buckets_path: "arena/stats/legendary-buckets/{mode}/last-patch.gz.json?v=1"
            .into(),
    }
}

/// 端点配置的字段名（`base` 以外的路径字段）；`key()` 给出覆盖文件里的 JSON 键。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EndpointField {
    Base,
    BgHeroOverviewPath,
    ArenaCardsPath,
    ArenaDraftPath,
    ArenaClassesPath,
    ConstructedOverviewPath,
    ConstructedArchetypePath,
    ArenaDiscoverPath,
    /// 战棋饰品统计（后加的键，老覆盖文件里可以没有）。
    BgTrinketStatsPath,
    /// 竞技场传说组统计（后加的键，老覆盖文件里可以没有）。
    ArenaLegendaryBucketsPath,
}

impl EndpointField {
    /// JSON 键名（camelCase）。
    #[must_use]
    pub fn key(self) -> &'static str {
        match self {
            Self::Base => "base",
            Self::BgHeroOverviewPath => "bgHeroOverviewPath",
            Self::ArenaCardsPath => "arenaCardsPath",
            Self::ArenaDraftPath => "arenaDraftPath",
            Self::ArenaClassesPath => "arenaClassesPath",
            Self::ConstructedOverviewPath => "constructedOverviewPath",
            Self::ConstructedArchetypePath => "constructedArchetypePath",
            Self::ArenaDiscoverPath => "arenaDiscoverPath",
            Self::BgTrinketStatsPath => "bgTrinketStatsPath",
            Self::ArenaLegendaryBucketsPath => "arenaLegendaryBucketsPath",
        }
    }

    /// 该字段必须保留的占位符；缺占位符会让切片系统失效，按非法覆盖处理。
    #[must_use]
    pub fn placeholders(self) -> &'static [&'static str] {
        match self {
            Self::Base | Self::ArenaDiscoverPath => &[],
            Self::BgHeroOverviewPath => &["{mmr}", "{time}"],
            Self::ArenaCardsPath | Self::ArenaDraftPath | Self::ArenaClassesPath => {
                &["{mode}", "{time}"]
            }
            Self::ConstructedOverviewPath => &["{format}", "{rank}", "{time}"],
            Self::ConstructedArchetypePath => &["{format}", "{rank}", "{time}", "{id}"],
            Self::BgTrinketStatsPath => &["{time}"],
            Self::ArenaLegendaryBucketsPath => &["{mode}"],
        }
    }
}

/// 路径字段（不含 `base`）；后加字段排在末尾。
pub const ENDPOINT_PATH_FIELDS: [EndpointField; 9] = [
    EndpointField::BgHeroOverviewPath,
    EndpointField::ArenaCardsPath,
    EndpointField::ArenaDraftPath,
    EndpointField::ArenaClassesPath,
    EndpointField::ConstructedOverviewPath,
    EndpointField::ConstructedArchetypePath,
    EndpointField::ArenaDiscoverPath,
    EndpointField::BgTrinketStatsPath,
    EndpointField::ArenaLegendaryBucketsPath,
];

impl CloudEndpointsConfig {
    /// 按字段名取路径。
    #[must_use]
    pub fn get(&self, field: EndpointField) -> &str {
        match field {
            EndpointField::Base => &self.base,
            EndpointField::BgHeroOverviewPath => &self.bg_hero_overview_path,
            EndpointField::ArenaCardsPath => &self.arena_cards_path,
            EndpointField::ArenaDraftPath => &self.arena_draft_path,
            EndpointField::ArenaClassesPath => &self.arena_classes_path,
            EndpointField::ConstructedOverviewPath => &self.constructed_overview_path,
            EndpointField::ConstructedArchetypePath => &self.constructed_archetype_path,
            EndpointField::ArenaDiscoverPath => &self.arena_discover_path,
            EndpointField::BgTrinketStatsPath => &self.bg_trinket_stats_path,
            EndpointField::ArenaLegendaryBucketsPath => &self.arena_legendary_buckets_path,
        }
    }

    fn set(&mut self, field: EndpointField, value: String) {
        match field {
            EndpointField::Base => self.base = value,
            EndpointField::BgHeroOverviewPath => self.bg_hero_overview_path = value,
            EndpointField::ArenaCardsPath => self.arena_cards_path = value,
            EndpointField::ArenaDraftPath => self.arena_draft_path = value,
            EndpointField::ArenaClassesPath => self.arena_classes_path = value,
            EndpointField::ConstructedOverviewPath => self.constructed_overview_path = value,
            EndpointField::ConstructedArchetypePath => self.constructed_archetype_path = value,
            EndpointField::ArenaDiscoverPath => self.arena_discover_path = value,
            EndpointField::BgTrinketStatsPath => self.bg_trinket_stats_path = value,
            EndpointField::ArenaLegendaryBucketsPath => self.arena_legendary_buckets_path = value,
        }
    }
}

/// `base` 必须 https 且无 query / hash。
#[must_use]
pub fn is_valid_endpoint_base(v: &str) -> bool {
    if v.is_empty() || v.len() > 2048 {
        return false;
    }
    if v.contains('?') || v.contains('#') {
        return false;
    }
    let Some(rest) = v.strip_prefix("https://") else {
        return false;
    };
    // `new URL` 要求有主机
    !rest.is_empty() && !rest.starts_with('/')
}

/// 路径必须相对、无空白 / 控制符 / `..`，且保留该字段全部占位符。
#[must_use]
pub fn is_valid_endpoint_path(v: &str, placeholders: &[&str]) -> bool {
    if v.is_empty() || v.len() > 2048 {
        return false;
    }
    if v.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return false;
    }
    if v.contains("://") || v.starts_with('/') || v.contains("..") {
        return false;
    }
    placeholders.iter().all(|p| v.contains(p))
}

/// [`load_cloud_endpoints_config`] 的结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CloudEndpointsLoadResult {
    pub config: CloudEndpointsConfig,
    /// 用户文件里被采纳的字段键名。
    pub overridden: Vec<&'static str>,
    /// 用户文件里存在但校验失败、已回退内置的字段键名。
    pub rejected: Vec<&'static str>,
}

/// 读取用户端点覆盖。文件缺失 / 损坏 → 全内置。
///
/// `raw` 是已读出的 JSON（读盘与解析由调用方完成，便于离线测试）。
#[must_use]
pub fn load_cloud_endpoints_config(
    raw: Option<&Value>,
    defaults: &CloudEndpointsConfig,
) -> CloudEndpointsLoadResult {
    let mut config = defaults.clone();
    let mut overridden = Vec::new();
    let mut rejected = Vec::new();
    let Some(o) = raw.and_then(Value::as_object) else {
        return CloudEndpointsLoadResult {
            config,
            overridden,
            rejected,
        };
    };
    if let Some(base) = o.get("base") {
        match base.as_str() {
            Some(s) if is_valid_endpoint_base(s) => {
                config.base = s.to_string();
                overridden.push(EndpointField::Base.key());
            }
            _ => rejected.push(EndpointField::Base.key()),
        }
    }
    for field in ENDPOINT_PATH_FIELDS {
        let Some(value) = o.get(field.key()) else {
            continue;
        };
        match value.as_str() {
            Some(s) if is_valid_endpoint_path(s, field.placeholders()) => {
                config.set(field, s.to_string());
                overridden.push(field.key());
            }
            _ => rejected.push(field.key()),
        }
    }
    CloudEndpointsLoadResult {
        config,
        overridden,
        rejected,
    }
}

/// 模板占位符填充；未知占位符原样保留（便于测试与排错时暴露配置问题）。
#[must_use]
pub fn fill_endpoint_template(template: &str, vars: &[(&str, &str)]) -> String {
    static RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\{(\w+)\}").expect("常量正则必然可编译"));
    RE.replace_all(template, |caps: &regex::Captures<'_>| {
        let key = &caps[1];
        vars.iter()
            .find(|(k, _)| *k == key)
            .map_or_else(|| caps[0].to_string(), |(_, v)| (*v).to_string())
    })
    .into_owned()
}

/// 解包路径已带 `?v=6` 时不再追加，避免 `?v=4?v=4`。
#[must_use]
pub fn append_query_if_bare(url: &str, query: &str) -> String {
    if url.is_empty() || url.contains('?') {
        return url.to_string();
    }
    let q = query.strip_prefix('?').unwrap_or(query);
    if q.is_empty() {
        url.to_string()
    } else {
        format!("{url}?{q}")
    }
}

const FIRESTONE_API_PREFIX: &str = "https://static.zerotoheroes.com/api/";

const FIRESTONE_PLACEHOLDERS: [(&str, &str); 9] = [
    ("%modeFilter%", "{mode}"),
    ("%mode%", "{mode}"),
    ("%timePeriod%", "{time}"),
    ("%timeSuffix%", "{time}"),
    ("%context%", "{context}"),
    ("%mmr-folder%", "{mmr}"),
    ("%anomaly%", ""),
    ("%format%", "{format}"),
    ("%rank%", "{rank}"),
];

/// 把本机 Firestone 解包里的绝对 URL（含 `%modeFilter%` / `?v=6`）转成相对路径模板。
///
/// 不认 GitHub，只认解包；占位符对不上或非 zerotoheroes CDN 则丢弃。
#[must_use]
pub fn firestone_url_to_cloud_path(raw: &str) -> Option<(String, String)> {
    let url: String = raw
        .trim()
        .chars()
        .filter(|c| !matches!(c, '`' | '\'' | '"'))
        .collect();
    let rest = url.strip_prefix(FIRESTONE_API_PREFIX)?;
    // 协议与主机由前缀本身保证
    let mut path = rest.to_string();
    for (from, to) in FIRESTONE_PLACEHOLDERS {
        path = path.replace(from, to);
    }
    static COLLAPSE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"/{2,}").expect("常量正则必然可编译"));
    path = COLLAPSE.replace_all(&path, "/").into_owned();
    if path.is_empty() || path.contains('%') || path.starts_with('/') || path.contains("..") {
        return None;
    }
    Some(("https://static.zerotoheroes.com/api".to_string(), path))
}

/// 从解包快照提取可用的端点覆盖。
#[must_use]
pub fn cloud_endpoints_from_firestone_pack(
    pack: Option<&FirestonePack>,
) -> (Vec<(EndpointField, String)>, Option<String>) {
    let mut applied: Vec<(EndpointField, String)> = Vec::new();
    let Some(endpoints) = pack.and_then(|p| p.endpoints.as_ref()) else {
        return (applied, None);
    };
    let fields: [(Option<&String>, EndpointField); 6] = [
        (
            endpoints.arena_cards.as_ref(),
            EndpointField::ArenaCardsPath,
        ),
        (
            endpoints.arena_draft.as_ref(),
            EndpointField::ArenaDraftPath,
        ),
        (
            endpoints.arena_classes.as_ref(),
            EndpointField::ArenaClassesPath,
        ),
        (
            endpoints.arena_legendary_buckets.as_ref(),
            EndpointField::ArenaLegendaryBucketsPath,
        ),
        (
            endpoints.discovery_pool.as_ref(),
            EndpointField::ArenaDiscoverPath,
        ),
        (
            endpoints.bg_hero.as_ref(),
            EndpointField::BgHeroOverviewPath,
        ),
    ];
    for (raw, field) in fields {
        let Some(raw) = raw else { continue };
        let Some((_, path)) = firestone_url_to_cloud_path(raw) else {
            continue;
        };
        if !is_valid_endpoint_path(&path, field.placeholders()) {
            continue;
        }
        applied.push((field, path));
    }
    let base = (!applied.is_empty()).then(|| "https://static.zerotoheroes.com/api".to_string());
    (applied, base)
}

/// 把解包提取到的覆盖合并进配置。
#[must_use]
pub fn merge_cloud_endpoints(
    defaults: &CloudEndpointsConfig,
    patch: &[(EndpointField, String)],
    base: Option<&str>,
) -> CloudEndpointsConfig {
    let mut out = defaults.clone();
    for (field, value) in patch {
        out.set(*field, value.clone());
    }
    if let Some(base) = base {
        out.base = base.to_string();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cards::firestone::{empty_firestone_pack, FirestonePackEndpoints};
    use serde_json::json;

    #[test]
    fn defaults_match_ts_literals() {
        let d = default_cloud_endpoints();
        assert_eq!(d.base, "https://static.zerotoheroes.com/api");
        assert_eq!(
            d.arena_cards_path,
            "arena/stats/cards/{mode}/{time}/{context}.gz.json"
        );
        assert_eq!(d.arena_discover_path, "arena/stats/discover/latest.gz.json");
    }

    #[test]
    fn base_validation() {
        assert!(is_valid_endpoint_base("https://x.example.com/api"));
        assert!(!is_valid_endpoint_base("http://x.example.com"));
        assert!(!is_valid_endpoint_base("https://x/api?a=1"));
        assert!(!is_valid_endpoint_base("https://x/api#f"));
        assert!(!is_valid_endpoint_base(""));
    }

    #[test]
    fn path_validation_requires_placeholders() {
        assert!(is_valid_endpoint_path(
            "a/{mode}/{time}/x.json",
            &["{mode}", "{time}"]
        ));
        assert!(!is_valid_endpoint_path(
            "a/{mode}/x.json",
            &["{mode}", "{time}"]
        ));
        assert!(!is_valid_endpoint_path("/abs/path", &[]));
        assert!(!is_valid_endpoint_path("../escape", &[]));
        assert!(!is_valid_endpoint_path("https://x/y", &[]));
        assert!(!is_valid_endpoint_path("has space", &[]));
    }

    #[test]
    fn user_override_accepts_valid_and_rejects_invalid() {
        let defaults = default_cloud_endpoints();
        let raw = json!({
            "base": "https://mirror.example.com/api",
            "arenaCardsPath": "new/{mode}/{time}/{context}.json",
            "bgHeroOverviewPath": "broken-no-placeholders.json"
        });
        let out = load_cloud_endpoints_config(Some(&raw), &defaults);
        assert_eq!(out.config.base, "https://mirror.example.com/api");
        assert_eq!(
            out.config.arena_cards_path,
            "new/{mode}/{time}/{context}.json"
        );
        assert_eq!(
            out.config.bg_hero_overview_path, defaults.bg_hero_overview_path,
            "非法字段回退内置"
        );
        assert!(out.overridden.contains(&"base"));
        assert!(out.overridden.contains(&"arenaCardsPath"));
        assert_eq!(out.rejected, vec!["bgHeroOverviewPath"]);
    }

    /// 老用户的覆盖文件没有 `bgTrinketStatsPath` → 该字段用内置；
    /// 新键可覆盖，但必须保留 `{time}` 占位符。
    #[test]
    fn trinket_stats_path_is_optional_in_override_file() {
        let defaults = default_cloud_endpoints();
        assert_eq!(
            defaults.bg_trinket_stats_path,
            "bgs/trinket-stats/{time}/overview-from-hourly.gz.json"
        );
        let old_file = json!({ "base": "https://mirror.example.com/api" });
        let out = load_cloud_endpoints_config(Some(&old_file), &defaults);
        assert_eq!(
            out.config.bg_trinket_stats_path,
            defaults.bg_trinket_stats_path
        );
        assert!(out.rejected.is_empty());

        let with_new = json!({ "bgTrinketStatsPath": "bgs/v2/trinkets/{time}.json" });
        let out = load_cloud_endpoints_config(Some(&with_new), &defaults);
        assert_eq!(
            out.config.bg_trinket_stats_path,
            "bgs/v2/trinkets/{time}.json"
        );
        assert_eq!(out.overridden, vec!["bgTrinketStatsPath"]);

        let broken = json!({ "bgTrinketStatsPath": "bgs/no-placeholder.json" });
        let out = load_cloud_endpoints_config(Some(&broken), &defaults);
        assert_eq!(
            out.config.bg_trinket_stats_path,
            defaults.bg_trinket_stats_path
        );
        assert_eq!(out.rejected, vec!["bgTrinketStatsPath"]);
    }

    #[test]
    fn missing_or_broken_file_falls_back_to_defaults() {
        let defaults = default_cloud_endpoints();
        assert_eq!(
            load_cloud_endpoints_config(None, &defaults).config,
            defaults
        );
        assert_eq!(
            load_cloud_endpoints_config(Some(&json!([])), &defaults).config,
            defaults
        );
    }

    #[test]
    fn template_fill_keeps_unknown_placeholders() {
        assert_eq!(
            fill_endpoint_template(
                "a/{mode}/{time}/{nope}.json",
                &[("mode", "arena"), ("time", "last-patch")]
            ),
            "a/arena/last-patch/{nope}.json"
        );
    }

    #[test]
    fn query_append_is_idempotent() {
        assert_eq!(
            append_query_if_bare("https://x/a", "v=6"),
            "https://x/a?v=6"
        );
        assert_eq!(
            append_query_if_bare("https://x/a?v=4", "v=6"),
            "https://x/a?v=4"
        );
        assert_eq!(
            append_query_if_bare("https://x/a", "?v=6"),
            "https://x/a?v=6"
        );
        assert_eq!(append_query_if_bare("", "v=6"), "");
    }

    #[test]
    fn firestone_url_becomes_relative_template() {
        let (base, path) = firestone_url_to_cloud_path(
            "`https://static.zerotoheroes.com/api/arena/stats/cards/%modeFilter%/%timePeriod%/%context%.gz.json?v=6`",
        )
        .expect("convert");
        assert_eq!(base, "https://static.zerotoheroes.com/api");
        assert_eq!(
            path,
            "arena/stats/cards/{mode}/{time}/{context}.gz.json?v=6"
        );
        assert!(firestone_url_to_cloud_path("https://evil.example.com/api/x").is_none());
        assert!(
            firestone_url_to_cloud_path("https://static.zerotoheroes.com/api/x/%unknown%/y")
                .is_none(),
            "剩余 % 占位符必须丢弃"
        );
    }

    #[test]
    fn pack_endpoints_apply_and_merge() {
        let mut pack = empty_firestone_pack();
        pack.endpoints = Some(FirestonePackEndpoints {
            arena_cards: Some(
                "https://static.zerotoheroes.com/api/arena/v2/cards/%modeFilter%/%timePeriod%/%context%.gz.json".into(),
            ),
            arena_legendary_buckets: Some(
                "https://static.zerotoheroes.com/api/arena/stats/legendary-buckets/%mode%/last-patch.gz.json?v=1".into(),
            ),
            bg_hero: Some("https://github.com/not-a-cdn".into()),
            ..FirestonePackEndpoints::default()
        });
        let (applied, base) = cloud_endpoints_from_firestone_pack(Some(&pack));
        assert_eq!(applied.len(), 2);
        assert_eq!(applied[0].0, EndpointField::ArenaCardsPath);
        assert_eq!(applied[1].0, EndpointField::ArenaLegendaryBucketsPath);
        assert_eq!(base.as_deref(), Some("https://static.zerotoheroes.com/api"));
        let merged = merge_cloud_endpoints(&default_cloud_endpoints(), &applied, base.as_deref());
        assert_eq!(
            merged.arena_cards_path,
            "arena/v2/cards/{mode}/{time}/{context}.gz.json"
        );
        assert_eq!(
            merged.arena_legendary_buckets_path,
            "arena/stats/legendary-buckets/{mode}/last-patch.gz.json?v=1"
        );
        // 无解包 → 无覆盖
        let (none, no_base) = cloud_endpoints_from_firestone_pack(None);
        assert!(none.is_empty() && no_base.is_none());
    }
}
