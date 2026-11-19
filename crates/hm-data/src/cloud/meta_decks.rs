//! 环境卡组：Firestone 公开统计里的构筑卡组榜，浏览后经卡组库一键导入。
//!
//! # 数据来源与口径
//!
//! 端点 `<base>/constructed/stats/decks/{format}/{rank}/{time}/overview-from-hourly.gz.json`
//! （2026-09-23 实测可用，`deckStats[]` 每条带 `decklist` 卡组码、`archetypeId` / `archetypeName`、
//! `playerClass`、`totalGames` / `winrate`）。数据归 Firestone / Zero-to-Heroes，**未获授权、仅供个人
//! 使用**：只在云统计开关打开时请求（[`CloudStatsService::enabled`] 为假时不出网），界面如实标注来源。
//! `base` 走用户的 `cloud-endpoints.json` 覆盖（数据源镜像同样生效）；路径不进覆盖表——
//! 那张表的字段集是存档格式，不为一个按需端点扩字段。
//!
//! # 时间窗拼写
//!
//! 构筑统计端点的时间窗是 `last-patch` / `past-7` / `past-3`；设置里沿用 Firestone 文档的
//! `past-seven` / `past-three`（战棋英雄端点认这个拼写，构筑端点对它回 403，实测）。
//! URL 统一经 [`constructed_time_url_slug`] 换成构筑拼写（与原型概览 / 明细同一处映射），
//! 缓存键与回报给界面的仍是设置里的拼写。
//!
//! # 解析（[`parse_meta_decks`]）
//!
//! 逐条校验：卡组码能解出英雄与卡牌、场次达到下限、胜率是有限数、职业非空；胜率单位按整份载荷
//! 判定（0–1 比例换成百分比）；按场次降序（同场次按胜率、再按卡组码），同一牌表只留场次最多
//! 的一条（牌表指纹去重），截到上限。

use indexmap::IndexSet;
use serde_json::Value;

use super::endpoints::fill_endpoint_template;
use super::parse::{constructed_cache_slice_key, winrate_scale_of, ConstructedArchetypePick};
use super::service::{CloudEndpointKind, CloudStatsService};
use super::slices::constructed_time_url_slug;
use crate::net::http_client::HttpClient;
use hm_contract::types::MetaDeckVM;

/// 构筑卡组榜端点路径模板（相对 `base`）。
pub const CONSTRUCTED_DECKS_PATH: &str =
    "constructed/stats/decks/{format}/{rank}/{time}/overview-from-hourly.gz.json";
/// 场次下限：低于它的卡组样本太小，不进榜。
pub const META_DECKS_MIN_GAMES: f64 = 100.0;
/// 榜单条数上限。
pub const META_DECKS_LIMIT: usize = 80;
/// 卡组码长度上限（与 IPC 卡组文本上限同量级，防异常载荷）。
const DECK_CODE_MAX_CHARS: usize = 512;
/// 原型名长度上限。
const ARCHETYPE_NAME_MAX_CHARS: usize = 80;

/// `standard` / `wild`；其它一律按 `standard`。
#[must_use]
pub fn normalize_meta_format(raw: Option<&str>) -> &'static str {
    match raw.map(str::trim) {
        Some("wild") => "wild",
        _ => "standard",
    }
}

/// 上游职业串（`deathknight`）→ 大写职业码（`DEATHKNIGHT`，与战绩 `myClass` 同口径）。
fn normalize_class(raw: &str) -> String {
    raw.trim()
        .chars()
        .filter(char::is_ascii_alphabetic)
        .map(|c| c.to_ascii_uppercase())
        .take(24)
        .collect()
}

/// 卡组码可用：非空、不超长、能解出英雄与卡牌。
fn usable_deck_code(code: &str) -> bool {
    if code.is_empty() || code.len() > DECK_CODE_MAX_CHARS {
        return false;
    }
    hm_core::deckstring::decode_deckstring(code)
        .is_ok_and(|d| !d.heroes.is_empty() && !d.cards.is_empty())
}

/// Use the complete cached public deck list, including rows below the UI limit.
/// A conflicting ID for the same list is insufficient to choose an archetype.
pub(super) fn public_deck_archetype(
    payload: &Value,
    fingerprint: &str,
    format: &str,
    hero_class: Option<&str>,
) -> Option<ConstructedArchetypePick> {
    let class = hero_class
        .map(normalize_class)
        .filter(|class| !class.is_empty());
    let mut selected: Option<ConstructedArchetypePick> = None;
    for row in payload.get("deckStats")?.as_array()? {
        if row
            .get("format")
            .and_then(Value::as_str)
            .is_some_and(|value| value != format)
        {
            continue;
        }
        let Some(code) = row
            .get("decklist")
            .and_then(Value::as_str)
            .filter(|code| code.len() <= DECK_CODE_MAX_CHARS)
        else {
            continue;
        };
        let player_class = row
            .get("playerClass")
            .and_then(Value::as_str)
            .map(normalize_class);
        if class
            .as_ref()
            .is_some_and(|class| Some(class) != player_class.as_ref())
        {
            continue;
        }
        let Some(id) = row
            .get("archetypeId")
            .and_then(Value::as_i64)
            .filter(|id| *id > 0)
        else {
            continue;
        };
        if hm_core::deckstring::deck_list_fingerprint(Some(code)).as_deref() != Some(fingerprint) {
            continue;
        }
        if selected.as_ref().is_some_and(|pick| pick.id != id) {
            return None;
        }
        let games = row
            .get("totalGames")
            .and_then(Value::as_f64)
            .filter(|n| n.is_finite() && *n > 0.0);
        if selected
            .as_ref()
            .is_none_or(|pick| games > pick.total_games)
        {
            selected = Some(ConstructedArchetypePick {
                id,
                name: row
                    .get("archetypeName")
                    .and_then(Value::as_str)
                    .filter(|name| !name.is_empty() && name.len() <= ARCHETYPE_NAME_MAX_CHARS)
                    .map(str::to_owned),
                total_games: games,
                hero_card_class: player_class,
            });
        }
    }
    selected
}

/// 端点校验器：至少有一条带卡组码与正场次的卡组（结构漂移 / 空数据不写缓存）。
#[must_use]
pub fn is_valid_meta_decks_payload(json: &Value) -> bool {
    json.get("deckStats")
        .and_then(Value::as_array)
        .is_some_and(|list| {
            list.iter().any(|d| {
                d.get("decklist")
                    .and_then(Value::as_str)
                    .is_some_and(|s| !s.trim().is_empty())
                    && d.get("totalGames")
                        .and_then(Value::as_f64)
                        .is_some_and(|g| g.is_finite() && g > 0.0)
            })
        })
}

/// 解析卡组榜（见模块头）。`min_games` 以下的丢弃，最多 `limit` 条。
#[must_use]
pub fn parse_meta_decks(json: &Value, min_games: f64, limit: usize) -> Vec<MetaDeckVM> {
    let Some(list) = json.get("deckStats").and_then(Value::as_array) else {
        return Vec::new();
    };
    let floor = min_games.max(1.0);
    let mut rows: Vec<(MetaDeckVM, f64, f64)> = Vec::new();
    for d in list {
        let Some(code) = d
            .get("decklist")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|c| usable_deck_code(c))
        else {
            continue;
        };
        let Some(games) = d
            .get("totalGames")
            .and_then(Value::as_f64)
            .filter(|g| g.is_finite() && *g >= floor)
        else {
            continue;
        };
        let Some(wr) = d
            .get("winrate")
            .and_then(Value::as_f64)
            .filter(|w| w.is_finite() && *w >= 0.0)
        else {
            continue;
        };
        let klass = d
            .get("playerClass")
            .and_then(Value::as_str)
            .map(normalize_class)
            .unwrap_or_default();
        if klass.is_empty() {
            continue;
        }
        let archetype_id = d
            .get("archetypeId")
            .and_then(Value::as_f64)
            .filter(|n| n.is_finite() && *n >= 0.0)
            .map_or(0, |n| n as i64);
        let archetype_name = d
            .get("archetypeName")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| s.chars().count() <= ARCHETYPE_NAME_MAX_CHARS)
            .unwrap_or("")
            .to_string();
        rows.push((
            MetaDeckVM {
                deck_code: code.to_string(),
                klass,
                archetype_id,
                archetype_name,
                winrate: 0.0,
                games: games.round() as i64,
            },
            wr,
            games,
        ));
    }
    let scale = winrate_scale_of(&rows.iter().map(|r| Some(r.1)).collect::<Vec<_>>());
    rows.sort_by(|a, b| {
        b.2.partial_cmp(&a.2)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal))
            .then_with(|| a.0.deck_code.cmp(&b.0.deck_code))
    });
    let mut seen: IndexSet<String> = IndexSet::new();
    let mut out = Vec::new();
    for (mut deck, wr, _) in rows {
        if out.len() >= limit {
            break;
        }
        let key = hm_core::deckstring::deck_list_fingerprint(Some(&deck.deck_code))
            .unwrap_or_else(|| deck.deck_code.clone());
        if !seen.insert(key) {
            continue;
        }
        deck.winrate = scale.apply(wr);
        if deck.winrate > 100.0 {
            continue;
        }
        out.push(deck);
    }
    out
}

/// [`CloudStatsService::constructed_meta_decks`] 的产出。
#[derive(Debug, Clone, PartialEq)]
pub struct MetaDecksLoad {
    pub decks: Vec<MetaDeckVM>,
    /// `standard` / `wild`
    pub format: String,
    /// 段位切片
    pub rank: String,
    /// 时间窗（设置里的拼写）
    pub time: String,
    /// 本地抓取 / 缓存落盘时间（epoch ms）
    pub fetched_at: f64,
    /// `false` = 网络失败，用的是过期缓存
    pub fresh: bool,
    /// 数据源自报的更新时间（epoch ms）
    pub source_updated_at: Option<f64>,
}

impl CloudStatsService {
    /// 环境卡组（按需端点，不参与整轮刷新）。云统计关闭时返回 `None`，**不出网**。
    ///
    /// 段位 / 时间窗取当前云统计切片；缓存键 `constructed-decks-<格式>-<段位>-<时间窗>`，
    /// 与其它云缓存同一套信封、TTL 与过期回落。
    pub fn constructed_meta_decks(
        &mut self,
        http: &dyn HttpClient,
        format: &str,
    ) -> Option<MetaDecksLoad> {
        if !self.enabled {
            return None;
        }
        let format = normalize_meta_format(Some(format));
        let (rank, time) = self.constructed_rank_time();
        let url_time = constructed_time_url_slug(&time);
        let base = self.endpoints_base().trim_end_matches('/').to_string();
        let url = format!(
            "{base}/{}",
            fill_endpoint_template(
                CONSTRUCTED_DECKS_PATH,
                &[("format", format), ("rank", &rank), ("time", url_time)],
            )
        );
        let name = format!(
            "constructed-decks-{}",
            constructed_cache_slice_key(format, &rank, &time)
        );
        let loaded = self.load_raw_result(
            http,
            &name,
            &url,
            is_valid_meta_decks_payload,
            CloudEndpointKind::ConstructedOverview,
        )?;
        Some(MetaDecksLoad {
            decks: parse_meta_decks(&loaded.data, META_DECKS_MIN_GAMES, META_DECKS_LIMIT),
            format: format.to_string(),
            rank,
            time,
            fetched_at: loaded.fetched_at,
            fresh: loaded.fresh,
            source_updated_at: loaded.source_updated_at,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{
        is_valid_meta_decks_payload, normalize_meta_format, parse_meta_decks,
        CONSTRUCTED_DECKS_PATH, META_DECKS_LIMIT, META_DECKS_MIN_GAMES,
    };
    use crate::clock::Clock;
    use crate::cloud::service::{CloudStatsOptions, CloudStatsService};
    use crate::cloud::CloudSlice;
    use crate::net::http_client::StubHttpClient;
    use serde_json::{json, Value};

    const NOW: f64 = 1_789_819_200_000.0;

    /// `fixtures/cloud/constructed-decks-sample.json`：2026-09-23 实抓载荷的节选（前 8 + 2 条低样本）。
    fn sample() -> Value {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/cloud/constructed-decks-sample.json");
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("读 {} 失败：{e}", path.display()));
        serde_json::from_str(&text).expect("夹具是 JSON")
    }

    /// 真实载荷：低样本丢弃、按场次降序、职业大写、0–1 胜率换成百分比、卡组码原样保留。
    #[test]
    fn parses_real_payload() {
        let json = sample();
        assert!(is_valid_meta_decks_payload(&json));
        let decks = parse_meta_decks(&json, META_DECKS_MIN_GAMES, META_DECKS_LIMIT);
        assert_eq!(decks.len(), 8, "两条 99 场的低样本丢弃");
        let first = &decks[0];
        assert_eq!(first.klass, "WARRIOR");
        assert_eq!(first.archetype_id, 984);
        assert_eq!(first.archetype_name, "dragon-warrior");
        assert_eq!(first.games, 17_123);
        assert!((first.winrate - 59.56).abs() < 1e-9, "{}", first.winrate);
        assert_eq!(
            first.deck_code,
            json["deckStats"][0]["decklist"]
                .as_str()
                .expect("夹具首条卡组码")
        );
        assert!(decks.windows(2).all(|w| w[0].games >= w[1].games));
        assert!(decks
            .iter()
            .all(|d| hm_core::deckstring::decode_deckstring(&d.deck_code).is_ok()));
        let classes: Vec<&str> = decks.iter().map(|d| d.klass.as_str()).collect();
        assert!(classes.contains(&"DRUID") && classes.contains(&"PRIEST"));
        // 上限截断
        assert_eq!(parse_meta_decks(&json, META_DECKS_MIN_GAMES, 3).len(), 3);
    }

    /// 坏条目逐条丢弃（缺码 / 坏码 / 非有限场次 / 缺职业 / 负胜率），同一牌表只留一条；
    /// 已是百分比的载荷不再乘 100。
    #[test]
    fn skips_bad_rows_and_dedupes_same_list() {
        let code = sample()["deckStats"][0]["decklist"]
            .as_str()
            .expect("卡组码")
            .to_string();
        let json = json!({ "deckStats": [
            { "decklist": code, "playerClass": "mage", "totalGames": 500, "winrate": 55.5, "archetypeId": 7, "archetypeName": "x" },
            // 同一牌表（同码）第二条：场次少，丢
            { "decklist": code, "playerClass": "mage", "totalGames": 300, "winrate": 60.0 },
            { "playerClass": "mage", "totalGames": 500, "winrate": 50.0 },
            { "decklist": "not-a-deck", "playerClass": "mage", "totalGames": 500, "winrate": 50.0 },
            { "decklist": code, "playerClass": "", "totalGames": 900, "winrate": 50.0 },
            { "decklist": code, "playerClass": "mage", "totalGames": "900", "winrate": 50.0 },
            { "decklist": code, "playerClass": "mage", "totalGames": 900, "winrate": -1.0 },
            "garbage",
        ] });
        let decks = parse_meta_decks(&json, 100.0, 10);
        assert_eq!(decks.len(), 1, "{decks:?}");
        assert_eq!(decks[0].games, 500);
        assert_eq!(decks[0].klass, "MAGE");
        assert!((decks[0].winrate - 55.5).abs() < 1e-9, "百分比载荷原样");
        assert_eq!(decks[0].archetype_id, 7);
        // 缺原型字段：id 0、名字空串
        let json = json!({ "deckStats": [
            { "decklist": code, "playerClass": "Death Knight", "totalGames": 200, "winrate": 0.5 },
        ] });
        let decks = parse_meta_decks(&json, 100.0, 10);
        assert_eq!(decks[0].archetype_id, 0);
        assert_eq!(decks[0].archetype_name, "");
        assert_eq!(decks[0].klass, "DEATHKNIGHT");
        assert!((decks[0].winrate - 50.0).abs() < 1e-9);
    }

    #[test]
    fn validator_rejects_empty_or_drifted_payloads() {
        assert!(!is_valid_meta_decks_payload(&json!({})));
        assert!(!is_valid_meta_decks_payload(&json!({ "deckStats": [] })));
        assert!(!is_valid_meta_decks_payload(
            &json!({ "deckStats": [{ "decklist": "", "totalGames": 5 }] })
        ));
        assert!(!is_valid_meta_decks_payload(
            &json!({ "deckStats": [{ "decklist": "AAE", "totalGames": 0 }] })
        ));
        assert!(!is_valid_meta_decks_payload(&json!([1, 2])));
        assert!(parse_meta_decks(&json!(null), 1.0, 10).is_empty());
    }

    #[test]
    fn format_normalization() {
        assert_eq!(normalize_meta_format(Some("wild")), "wild");
        assert_eq!(normalize_meta_format(Some("standard")), "standard");
        assert_eq!(normalize_meta_format(Some("twist")), "standard");
        assert_eq!(normalize_meta_format(None), "standard");
    }

    fn service(dir: &std::path::Path, enabled: bool) -> CloudStatsService {
        CloudStatsService::new(
            dir,
            CloudStatsOptions {
                enabled,
                clock: Clock::Fixed(NOW as i64),
                ..CloudStatsOptions::default()
            },
        )
    }

    /// 云统计关着就不出网；开着按当前切片拼 URL（构筑时间窗拼写）并写同一套信封缓存，
    /// 断网时回落缓存。
    #[test]
    fn service_respects_switch_slice_and_cache() {
        let tmp = tempfile::tempdir().expect("临时目录");
        let stub = StubHttpClient::new();
        let mut off = service(tmp.path(), false);
        assert!(off.constructed_meta_decks(&stub, "standard").is_none());
        assert_eq!(stub.call_count(""), 0);

        let mut svc = service(tmp.path(), true);
        svc.configure_slice(&CloudSlice {
            constructed_time: "past-seven".to_string(),
            ..CloudSlice::default()
        });
        let url = format!(
            "https://static.zerotoheroes.com/api/{}",
            CONSTRUCTED_DECKS_PATH
                .replace("{format}", "wild")
                .replace("{rank}", "legend-diamond")
                .replace("{time}", "past-7")
        );
        stub.route_json(&url, &sample());
        let got = svc
            .constructed_meta_decks(&stub, "wild")
            .expect("开着云统计就拉得到");
        assert_eq!(stub.call_count(&url), 1, "按构筑拼写 past-7 请求");
        assert_eq!(got.format, "wild");
        assert_eq!(got.rank, "legend-diamond");
        assert_eq!(got.time, "past-seven", "回报设置里的拼写");
        assert!(got.fresh);
        assert_eq!(got.decks.len(), 8);
        assert!(got.source_updated_at.is_some(), "载荷自报的 lastUpdated");
        let cache = tmp
            .path()
            .join("constructed-decks-wild-legend-diamond-past-seven.json");
        assert!(
            cache.is_file(),
            "写进云缓存目录（缓存键用设置拼写）：{}",
            cache.display()
        );

        // 再拉一次：TTL 内命中缓存，不出网
        let again = svc.constructed_meta_decks(&stub, "wild").expect("缓存");
        assert_eq!(again.decks, got.decks);
        assert_eq!(stub.call_count(&url), 1);
    }
}
