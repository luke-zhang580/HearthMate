//! `archetypes.json` 半自动刷新（D6）的**纯逻辑层**（`archive/electron-ts:src/main/archetypesRefresh.ts`）。
//!
//! 原则：云端数据只产**草稿与对账报告**，绝不直接覆盖人工策展的 `data/archetypes.json`——
//! 权重、`excludeCards`、中文名、注释都是人工判断，自动生成会把它们冲掉。

use crate::cloud::parse::{winrate_scale_of, ConstructedCardDataRow};
use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// 概览里的一个云端原型。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudArchetypeRow {
    pub id: i64,
    pub name: String,
    pub total_games: f64,
    /// 0–100；缺失时 `None`。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub winrate: Option<f64>,
}

/// 概览里带数值 id 且有对局量的原型，按 `totalGames` 降序。
#[must_use]
pub fn parse_overview_archetypes(json: &Value) -> Vec<CloudArchetypeRow> {
    let Some(list) = json.get("archetypeStats").and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut rows: Vec<(i64, String, f64, Option<f64>)> = Vec::new();
    for a in list {
        let Some(id) = a
            .get("id")
            .and_then(Value::as_f64)
            .filter(|n| n.is_finite())
        else {
            continue;
        };
        let total_games = a
            .get("totalGames")
            .and_then(Value::as_f64)
            .filter(|n| n.is_finite())
            .unwrap_or(0.0);
        if total_games <= 0.0 {
            continue;
        }
        let id = id as i64;
        let name = a
            .get("name")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map_or_else(|| id.to_string(), str::to_owned);
        let wr_raw = a
            .get("winrate")
            .and_then(Value::as_f64)
            .filter(|n| n.is_finite());
        rows.push((id, name, total_games, wr_raw));
    }
    // 单位按整份 payload 判定（D-14），不再逐行 `<= 1` 启发式
    let scale = winrate_scale_of(&rows.iter().map(|r| r.3).collect::<Vec<_>>());
    let mut out: Vec<CloudArchetypeRow> = rows
        .into_iter()
        .map(|(id, name, total_games, wr_raw)| CloudArchetypeRow {
            id,
            name,
            total_games,
            winrate: wr_raw.map(|w| scale.apply(w)),
        })
        .collect();
    out.sort_by(|a, b| {
        b.total_games
            .partial_cmp(&a.total_games)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    out
}

/// 核心卡候选。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CoreCardCandidate {
    pub id: String,
    /// 平均每局携带份数（`inStartingDeck / totalGames`，双份卡上限约 2）。
    pub per_game: f64,
}

/// 从原型明细 `cardsData` 选核心卡候选。
///
/// 按平均携带份数降序，只留 `≥ min_per_game` 且通过 `card_exists` 校验的 id
/// （「宁缺毋滥，勿编造」——未知 id 一律丢弃）。
pub fn core_card_candidates(
    rows: &[ConstructedCardDataRow],
    total_games: f64,
    card_exists: impl Fn(&str) -> bool,
    limit: usize,
    min_per_game: f64,
) -> Vec<CoreCardCandidate> {
    if total_games <= 0.0 {
        return Vec::new();
    }
    let mut seen: IndexMap<String, f64> = IndexMap::new();
    for r in rows {
        let Some(card_id) = r.card_id.as_deref().filter(|s| !s.is_empty()) else {
            continue;
        };
        let n = r.in_starting_deck.filter(|n| n.is_finite()).unwrap_or(0.0);
        if n <= 0.0 {
            continue;
        }
        *seen.entry(card_id.to_string()).or_insert(0.0) += n;
    }
    let mut out: Vec<CoreCardCandidate> = seen
        .into_iter()
        .filter_map(|(id, n)| {
            let per_game = n / total_games;
            if per_game < min_per_game || !card_exists(&id) {
                return None;
            }
            Some(CoreCardCandidate {
                id,
                per_game: (per_game * 100.0).round() / 100.0,
            })
        })
        .collect();
    out.sort_by(|a, b| {
        b.per_game
            .partial_cmp(&a.per_game)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.id.cmp(&b.id))
    });
    out.truncate(limit);
    out
}

/// 核心卡多数职业（忽略 `NEUTRAL` / 未知）；并列或全中立返回 `None`，交人工判定。
pub fn majority_class(
    card_ids: &[String],
    class_of: impl Fn(&str) -> Option<String>,
) -> Option<String> {
    let mut votes: IndexMap<String, i64> = IndexMap::new();
    for id in card_ids {
        let Some(k) = class_of(id).filter(|k| !k.is_empty() && k != "NEUTRAL") else {
            continue;
        };
        *votes.entry(k).or_insert(0) += 1;
    }
    let mut best: Option<String> = None;
    let mut best_n = 0i64;
    let mut tie = false;
    for (k, n) in votes {
        if n > best_n {
            best = Some(k);
            best_n = n;
            tie = false;
        } else if n == best_n {
            tie = true;
        }
    }
    if tie {
        None
    } else {
        best
    }
}

/// 原型名归一化（比对本地 en 名与云端名用）：小写、去非字母数字。
#[must_use]
pub fn normalize_archetype_name(name: &str) -> String {
    name.to_lowercase()
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect()
}

/// 比对用规范名：在归一化之上做常见缩写展开与噪声词剔除
/// （`dh`→`demonhunter`、`dk`→`deathknight`、词尾 `lock`→`warlock`、`xl` 前缀去掉）。
///
/// 展开表宁少勿滥——错误合并比漏配更糟。
#[must_use]
pub fn canonical_archetype_name(name: &str) -> String {
    let raw: Vec<String> = name
        .to_lowercase()
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|t| !t.is_empty() && *t != "xl")
        .map(str::to_owned)
        .collect();
    // 相邻词合并成职业单 token
    let mut tokens: Vec<String> = Vec::new();
    for t in raw {
        let merged = match tokens.last().map(String::as_str) {
            Some("death") if t == "knight" => Some("deathknight".to_string()),
            Some("demon") if t == "hunter" => Some("demonhunter".to_string()),
            _ => None,
        };
        if let Some(m) = merged {
            let last = tokens.len() - 1;
            tokens[last] = m;
        } else {
            tokens.push(t);
        }
    }
    let mut out: Vec<String> = Vec::new();
    for t in tokens {
        if t == "dh" {
            out.push("demonhunter".into());
        } else if t == "dk" {
            out.push("deathknight".into());
        } else if t != "warlock" && t.len() > 4 && t.ends_with("lock") {
            out.push(t[..t.len() - 4].to_string());
            out.push("warlock".into());
        } else {
            out.push(t);
        }
    }
    out.sort();
    out.join("")
}

/// 从 `data/archetypes.json` 的 JSON 值提取对账所需字段（结构错误的条目跳过）。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LocalArchetypeLite {
    pub id: String,
    pub klass: Option<String>,
    pub name_en: Option<String>,
    pub core_cards: Vec<String>,
    /// 云端原型 id（人工从草稿的 `cloud.archetypeId` 合并入正式文件后可稳定对账）。
    pub cloud_id: Option<i64>,
}

/// 提取本地原型的对账字段。
#[must_use]
pub fn local_archetypes_lite(json: &Value) -> Vec<LocalArchetypeLite> {
    let Some(list) = json.get("archetypes").and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for a in list {
        let Some(id) = a
            .get("id")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        let mut cores = Vec::new();
        if let Some(core) = a.get("coreCards").and_then(Value::as_array) {
            for c in core {
                if let Some(s) = c.as_str() {
                    cores.push(s.to_string());
                } else if let Some(s) = c.get("id").and_then(Value::as_str) {
                    cores.push(s.to_string());
                }
            }
        }
        out.push(LocalArchetypeLite {
            id: id.to_string(),
            klass: a.get("klass").and_then(Value::as_str).map(str::to_owned),
            name_en: a
                .get("name")
                .and_then(|n| n.get("en"))
                .and_then(Value::as_str)
                .map(str::to_owned),
            core_cards: cores,
            cloud_id: a
                .get("cloudId")
                .and_then(Value::as_f64)
                .filter(|n| n.is_finite())
                .map(|n| n as i64),
        });
    }
    out
}

/// 对账报告。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchetypeDiffReport {
    /// 本地条目在云端 top 中找不到同名者——环境版本可能已翻篇。
    pub likely_stale: Vec<StaleLocal>,
    /// 云端 top 中本地没有的原型——候选新增。
    pub missing_locally: Vec<MissingLocal>,
    /// 本地 `coreCards` 里 HSJSON 查不到的 id——多半是笔误或已轮换。
    pub unknown_core_cards: Vec<UnknownCoreCard>,
}

/// [`ArchetypeDiffReport::likely_stale`] 的元素。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StaleLocal {
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name_en: Option<String>,
}

/// [`ArchetypeDiffReport::missing_locally`] 的元素。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MissingLocal {
    pub cloud_id: i64,
    pub name: String,
    pub total_games: f64,
}

/// [`ArchetypeDiffReport::unknown_core_cards`] 的元素。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UnknownCoreCard {
    pub archetype_id: String,
    pub card_id: String,
}

/// 三级匹配：`cloudId` 精确 → 规范名（含缩写展开）→ 核心卡重叠（≥3 张且领先次优 ≥2）。
///
/// 名字启发式有已知局限（云端 slug 与人写 en 名口径不同），报告只作人工核对线索。
pub fn diff_archetypes(
    local: &[LocalArchetypeLite],
    cloud_top: &[CloudArchetypeRow],
    card_exists: impl Fn(&str) -> bool,
    cloud_core_ids: Option<&IndexMap<i64, Vec<String>>>,
) -> ArchetypeDiffReport {
    let cloud_by_id: IndexMap<i64, &CloudArchetypeRow> =
        cloud_top.iter().map(|c| (c.id, c)).collect();
    // 规范名碰撞时保留样本量更大的一个（cloud_top 已按 totalGames 降序）
    let mut cloud_by_name: IndexMap<String, &CloudArchetypeRow> = IndexMap::new();
    for c in cloud_top {
        cloud_by_name
            .entry(canonical_archetype_name(&c.name))
            .or_insert(c);
    }
    let overlap_match = |l: &LocalArchetypeLite| -> Option<&CloudArchetypeRow> {
        let cloud_core_ids = cloud_core_ids?;
        if l.core_cards.is_empty() {
            return None;
        }
        let mut best: Option<&CloudArchetypeRow> = None;
        let mut best_n = 0usize;
        let mut second_n = 0usize;
        for c in cloud_top {
            let Some(ids) = cloud_core_ids.get(&c.id).filter(|v| !v.is_empty()) else {
                continue;
            };
            let set: indexmap::IndexSet<&str> = ids.iter().map(String::as_str).collect();
            let n = l
                .core_cards
                .iter()
                .filter(|card_id| set.contains(card_id.as_str()))
                .count();
            if n > best_n {
                second_n = best_n;
                best_n = n;
                best = Some(c);
            } else if n > second_n {
                second_n = n;
            }
        }
        (best_n >= 3 && best_n - second_n >= 2)
            .then_some(best)
            .flatten()
    };
    let mut matched_cloud_ids: indexmap::IndexSet<i64> = indexmap::IndexSet::new();
    let mut likely_stale = Vec::new();
    for l in local {
        let hit = l
            .cloud_id
            .and_then(|id| cloud_by_id.get(&id).copied())
            .or_else(|| {
                l.name_en
                    .as_deref()
                    .and_then(|n| cloud_by_name.get(&canonical_archetype_name(n)).copied())
            })
            .or_else(|| overlap_match(l));
        if let Some(hit) = hit {
            matched_cloud_ids.insert(hit.id);
        } else {
            likely_stale.push(StaleLocal {
                id: l.id.clone(),
                name_en: l.name_en.clone(),
            });
        }
    }
    let missing_locally = cloud_top
        .iter()
        .filter(|c| !matched_cloud_ids.contains(&c.id))
        .map(|c| MissingLocal {
            cloud_id: c.id,
            name: c.name.clone(),
            total_games: c.total_games,
        })
        .collect();
    let mut unknown_core_cards = Vec::new();
    for l in local {
        for card_id in &l.core_cards {
            if !card_exists(card_id) {
                unknown_core_cards.push(UnknownCoreCard {
                    archetype_id: l.id.clone(),
                    card_id: card_id.clone(),
                });
            }
        }
    }
    ArchetypeDiffReport {
        likely_stale,
        missing_locally,
        unknown_core_cards,
    }
}

/// 草稿原型（人工定稿前的中间产物）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DraftArchetype {
    pub id: String,
    pub klass: Option<String>,
    pub name: super::db::ArchetypeName,
    pub core_cards: Vec<DraftCoreCard>,
    pub min_matches: i64,
    pub cloud: DraftCloudRef,
}

/// [`DraftArchetype::core_cards`] 的元素。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DraftCoreCard {
    pub id: String,
    pub per_game: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name_en: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name_zh: Option<String>,
}

/// [`DraftArchetype::cloud`]。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DraftCloudRef {
    pub archetype_id: i64,
    pub total_games: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub winrate: Option<f64>,
}

/// 云端原型 → 草稿条目。`klass` 推断失败置 `None`，`minMatches` 固定 2，交人工定稿。
pub fn draft_archetype(
    cloud: &CloudArchetypeRow,
    candidates: &[CoreCardCandidate],
    class_of: impl Fn(&str) -> Option<String>,
    name_en: impl Fn(&str) -> Option<String>,
    name_zh: impl Fn(&str) -> Option<String>,
) -> DraftArchetype {
    let slug = {
        let s = normalize_archetype_name(&cloud.name);
        if s.is_empty() {
            format!("cloud-{}", cloud.id)
        } else {
            s
        }
    };
    let ids: Vec<String> = candidates.iter().map(|c| c.id.clone()).collect();
    DraftArchetype {
        id: format!("draft-{slug}"),
        klass: majority_class(&ids, class_of),
        // zh 先复制 en，人工翻译后再入正式文件
        name: super::db::ArchetypeName {
            zh: cloud.name.clone(),
            en: cloud.name.clone(),
        },
        core_cards: candidates
            .iter()
            .map(|c| DraftCoreCard {
                id: c.id.clone(),
                per_game: c.per_game,
                name_en: name_en(&c.id),
                name_zh: name_zh(&c.id),
            })
            .collect(),
        min_matches: 2,
        cloud: DraftCloudRef {
            archetype_id: cloud.id,
            total_games: cloud.total_games,
            winrate: cloud.winrate,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn row(card_id: &str, in_starting_deck: f64) -> ConstructedCardDataRow {
        ConstructedCardDataRow {
            card_id: Some(card_id.into()),
            in_starting_deck: Some(in_starting_deck),
            ..ConstructedCardDataRow::default()
        }
    }

    #[test]
    fn overview_sorts_by_games_and_scales_fraction() {
        let rows = parse_overview_archetypes(&json!({ "archetypeStats": [
            { "id": 1, "name": "a", "totalGames": 100, "winrate": 0.55 },
            { "id": 2, "name": "b", "totalGames": 900, "winrate": 0.48 },
            { "id": 3, "name": "skip", "totalGames": 0, "winrate": 0.5 },
            { "name": "no-id", "totalGames": 10 }
        ] }));
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].id, 2, "按 totalGames 降序");
        assert_eq!(rows[0].winrate, Some(48.0));
        assert_eq!(rows[1].winrate, Some(55.0));
    }

    #[test]
    fn overview_keeps_percentages_unscaled() {
        let rows = parse_overview_archetypes(&json!({ "archetypeStats": [
            { "id": 1, "name": "a", "totalGames": 100, "winrate": 52.5 },
            { "id": 2, "name": "b", "totalGames": 90, "winrate": 0.6 }
        ] }));
        assert_eq!(rows[0].winrate, Some(52.5));
        assert_eq!(
            rows[1].winrate,
            Some(0.6),
            "整份判定为百分比，不得逐行乘 100"
        );
    }

    #[test]
    fn overview_falls_back_to_id_as_name() {
        let rows = parse_overview_archetypes(&json!({ "archetypeStats": [
            { "id": 42, "totalGames": 10 }
        ] }));
        assert_eq!(rows[0].name, "42");
        assert!(rows[0].winrate.is_none());
    }

    #[test]
    fn core_candidates_filter_and_round() {
        let rows = vec![
            row("A", 180.0),
            row("B", 40.0),
            row("UNKNOWN", 200.0),
            row("", 100.0),
        ];
        let out = core_card_candidates(&rows, 100.0, |id| id != "UNKNOWN", 8, 0.5);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].id, "A");
        assert_eq!(out[0].per_game, 1.8);
        assert!(core_card_candidates(&rows, 0.0, |_| true, 8, 0.5).is_empty());
    }

    #[test]
    fn core_candidates_sort_is_deterministic() {
        let rows = vec![row("B", 100.0), row("A", 100.0)];
        let out = core_card_candidates(&rows, 100.0, |_| true, 8, 0.5);
        assert_eq!(
            out.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(),
            vec!["A", "B"],
            "并列按 id 升序"
        );
    }

    #[test]
    fn majority_class_ignores_neutral_and_ties() {
        let classes: IndexMap<&str, &str> = IndexMap::from([
            ("A", "MAGE"),
            ("B", "MAGE"),
            ("C", "NEUTRAL"),
            ("D", "PRIEST"),
        ]);
        let class_of = |id: &str| classes.get(id).map(|s| (*s).to_string());
        assert_eq!(
            majority_class(&["A".into(), "B".into(), "C".into(), "D".into()], class_of),
            Some("MAGE".to_string())
        );
        assert_eq!(
            majority_class(&["A".into(), "D".into()], class_of),
            None,
            "并列返回 None"
        );
        assert_eq!(majority_class(&["C".into()], class_of), None);
    }

    #[test]
    fn canonical_name_expands_abbreviations() {
        assert_eq!(
            canonical_archetype_name("DH Aggro"),
            canonical_archetype_name("Aggro Demon Hunter")
        );
        assert_eq!(
            canonical_archetype_name("DK Rainbow"),
            canonical_archetype_name("Rainbow Death Knight")
        );
        assert_eq!(
            canonical_archetype_name("Sludgelock"),
            canonical_archetype_name("Sludge Warlock")
        );
        assert_eq!(
            canonical_archetype_name("XL Priest"),
            canonical_archetype_name("Priest")
        );
        assert_eq!(canonical_archetype_name("Warlock"), "warlock");
        assert_eq!(normalize_archetype_name("Pure Paladin!"), "purepaladin");
    }

    #[test]
    fn diff_matches_by_cloud_id_then_name_then_overlap() {
        let cloud = vec![
            CloudArchetypeRow {
                id: 1,
                name: "Pure Paladin".into(),
                total_games: 100.0,
                winrate: None,
            },
            CloudArchetypeRow {
                id: 2,
                name: "Aggro DH".into(),
                total_games: 90.0,
                winrate: None,
            },
            CloudArchetypeRow {
                id: 3,
                name: "Mystery".into(),
                total_games: 80.0,
                winrate: None,
            },
            CloudArchetypeRow {
                id: 4,
                name: "Unmatched".into(),
                total_games: 10.0,
                winrate: None,
            },
        ];
        let local = vec![
            LocalArchetypeLite {
                id: "l1".into(),
                cloud_id: Some(1),
                ..LocalArchetypeLite::default()
            },
            LocalArchetypeLite {
                id: "l2".into(),
                name_en: Some("Aggro Demon Hunter".into()),
                ..LocalArchetypeLite::default()
            },
            LocalArchetypeLite {
                id: "l3".into(),
                core_cards: vec!["X".into(), "Y".into(), "Z".into()],
                ..LocalArchetypeLite::default()
            },
            LocalArchetypeLite {
                id: "l4".into(),
                name_en: Some("Nothing Like This".into()),
                ..LocalArchetypeLite::default()
            },
        ];
        let cores = IndexMap::from([(3i64, vec!["X".to_string(), "Y".into(), "Z".into()])]);
        let report = diff_archetypes(&local, &cloud, |id| id != "Z", Some(&cores));
        assert_eq!(report.likely_stale.len(), 1);
        assert_eq!(report.likely_stale[0].id, "l4");
        assert_eq!(report.missing_locally.len(), 1);
        assert_eq!(report.missing_locally[0].cloud_id, 4);
        assert_eq!(report.unknown_core_cards.len(), 1);
        assert_eq!(report.unknown_core_cards[0].card_id, "Z");
    }

    #[test]
    fn overlap_match_requires_clear_lead() {
        let cloud = vec![
            CloudArchetypeRow {
                id: 1,
                name: "A".into(),
                total_games: 100.0,
                winrate: None,
            },
            CloudArchetypeRow {
                id: 2,
                name: "B".into(),
                total_games: 90.0,
                winrate: None,
            },
        ];
        let local = vec![LocalArchetypeLite {
            id: "l".into(),
            core_cards: vec!["X".into(), "Y".into(), "Z".into()],
            ..LocalArchetypeLite::default()
        }];
        // 两边都命中 3 张 → 领先不足 2，宁可漏配
        let cores = IndexMap::from([
            (1i64, vec!["X".to_string(), "Y".into(), "Z".into()]),
            (2i64, vec!["X".to_string(), "Y".into(), "Z".into()]),
        ]);
        let report = diff_archetypes(&local, &cloud, |_| true, Some(&cores));
        assert_eq!(report.likely_stale.len(), 1);
    }

    #[test]
    fn local_lite_reads_v2_and_v3_core_cards() {
        let out = local_archetypes_lite(&json!({ "archetypes": [
            { "id": "a", "klass": "MAGE", "name": { "en": "A" },
              "coreCards": ["X", { "id": "Y" }, { "nope": 1 }], "cloudId": 7 },
            { "klass": "PRIEST" }
        ] }));
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].core_cards, vec!["X".to_string(), "Y".to_string()]);
        assert_eq!(out[0].cloud_id, Some(7));
    }

    #[test]
    fn draft_shape_is_human_reviewable() {
        let cloud = CloudArchetypeRow {
            id: 9,
            name: "Pure Paladin".into(),
            total_games: 1200.0,
            winrate: Some(55.0),
        };
        let candidates = vec![CoreCardCandidate {
            id: "A".into(),
            per_game: 2.0,
        }];
        let draft = draft_archetype(
            &cloud,
            &candidates,
            |_| Some("PALADIN".into()),
            |_| Some("Card A".into()),
            |_| None,
        );
        assert_eq!(draft.id, "draft-purepaladin");
        assert_eq!(draft.klass.as_deref(), Some("PALADIN"));
        assert_eq!(draft.min_matches, 2);
        assert_eq!(draft.name.zh, draft.name.en, "zh 先复制 en，交人工翻译");
        assert_eq!(draft.core_cards[0].name_en.as_deref(), Some("Card A"));
        assert!(draft.core_cards[0].name_zh.is_none());
        // 空名回落 cloud-<id>
        let unnamed = CloudArchetypeRow {
            name: "!!!".into(),
            ..cloud
        };
        assert_eq!(
            draft_archetype(&unnamed, &[], |_| None, |_| None, |_| None).id,
            "draft-cloud-9"
        );
    }
}
