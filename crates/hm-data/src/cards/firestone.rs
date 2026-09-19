//! Firestone 解包快照（`src/main/firestonePack.ts` + `firestoneExtract.ts` 的纯逻辑部分）。
//!
//! `RELATED_CARDS` / `DARK_GIFTS` / 具名分组 / 公开端点的结构校验、择优加载与查询。
//!
//! # 磁盘格式
//!
//! `<userData>/firestone-pack.json` 与随包 `data/firestone-pack.json`：
//! `{ version, extractedAt, related: {cardId: cardId[]}, groups: {NAME: cardId[]}, endpoints?: {...} }`。
//! 与 TS 逐字节兼容。
//!
//! # 未移植
//!
//! `firestoneExtract.ts` 里**读本机 Overwolf 安装目录并正则解包 JS chunk** 的部分
//! （`findLocalFirestone` / `parseCardIds` / `parseListBody`）是 Windows 专属、且依赖
//! 一个小型 JS 词法扫描器。本文件移植了其中与平台无关的三件：版本比较、括号配对扫描、
//! `CardIds["X"] = "Y"` 表解析；目录发现与 chunk 定位留给 hm-app（`#[cfg(windows)]`）。

use super::{card_id_lookup_keys, strip_set_prefix};
use indexmap::{IndexMap, IndexSet};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Firestone 扩展 id（Overwolf）。
pub const FIRESTONE_EXT_ID: &str = "lnknbakkpommmjjdnelmfbjjdbocfpnpbkijjnob";

const MAX_RELATED_SOURCES: usize = 20_000;
const MAX_RELATED_PER_SOURCE: usize = 200;
const MAX_GROUPS: usize = 400;
const MAX_GROUP_CARDS: usize = 400;
/// 可能牌池展示上限。
pub const POSSIBLE_POOL_MAX: usize = 16;

/// 解包快照里记录的公开端点绝对 URL（含 `%modeFilter%` 之类的占位符）。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FirestonePackEndpoints {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub discovery_pool: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub arena_cards: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub arena_draft: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub arena_classes: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bg_hero: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub patches: Option<String>,
}

/// 解包快照。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FirestonePack {
    pub version: String,
    pub extracted_at: f64,
    /// 源卡 → 可能牌 / 衍生物。
    pub related: IndexMap<String, Vec<String>>,
    /// 具名分组（`DARK_GIFTS` / `CONCOCTIONS` …）。
    pub groups: IndexMap<String, Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub endpoints: Option<FirestonePackEndpoints>,
}

impl Default for FirestonePack {
    fn default() -> Self {
        empty_firestone_pack()
    }
}

/// 空包（TS 的 `emptyFirestonePack`）。版本 `"0"` 是「没有解包」的哨兵。
#[must_use]
pub fn empty_firestone_pack() -> FirestonePack {
    FirestonePack {
        version: "0".into(),
        extracted_at: 0.0,
        related: IndexMap::new(),
        groups: IndexMap::new(),
        endpoints: None,
    }
}

/// `^[A-Za-z][A-Za-z0-9_]{1,80}$`
fn is_card_id(value: &str) -> bool {
    let len = value.chars().count();
    if !(2..=81).contains(&len) {
        return false;
    }
    let mut chars = value.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// `^[A-Z][A-Z0-9_]{0,80}$`
fn is_group_name(value: &str) -> bool {
    let len = value.chars().count();
    if !(1..=81).contains(&len) {
        return false;
    }
    let mut chars = value.chars();
    chars.next().is_some_and(|c| c.is_ascii_uppercase())
        && chars.all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
}

fn is_string_list(v: &Value, max: usize) -> bool {
    v.as_array()
        .is_some_and(|a| a.len() <= max && a.iter().all(|x| x.as_str().is_some_and(is_card_id)))
}

/// 解包快照结构校验（TS 的 `isValidFirestonePack`）。
#[must_use]
pub fn is_valid_firestone_pack(v: &Value) -> bool {
    let Some(o) = v.as_object() else {
        return false;
    };
    let version_ok = o
        .get("version")
        .and_then(Value::as_str)
        .is_some_and(|s| !s.is_empty() && s.len() <= 32);
    let extracted_ok = o
        .get("extractedAt")
        .and_then(Value::as_f64)
        .is_some_and(|n| n.is_finite() && n >= 0.0);
    if !(version_ok && extracted_ok) {
        return false;
    }
    let Some(related) = o.get("related").and_then(Value::as_object) else {
        return false;
    };
    if related.len() > MAX_RELATED_SOURCES {
        return false;
    }
    for (key, value) in related {
        if !is_card_id(key) || !is_string_list(value, MAX_RELATED_PER_SOURCE) {
            return false;
        }
    }
    let Some(groups) = o.get("groups").and_then(Value::as_object) else {
        return false;
    };
    if groups.len() > MAX_GROUPS {
        return false;
    }
    for (key, value) in groups {
        if !is_group_name(key) || !is_string_list(value, MAX_GROUP_CARDS) {
            return false;
        }
    }
    match o.get("endpoints") {
        None | Some(Value::Null) => true,
        Some(ep) => ep.as_object().is_some_and(|ep| {
            ep.values().all(|val| {
                val.is_null()
                    || val.as_str().is_some_and(|s| {
                        !s.is_empty() && s.len() <= 2048 && s.starts_with("https://")
                    })
            })
        }),
    }
}

/// 版本串比较（TS 的 `compareFirestoneVersion`）：逐段数值比较，缺段当 0。
#[must_use]
pub fn compare_firestone_version(a: &str, b: &str) -> std::cmp::Ordering {
    let parse = |s: &str| -> Vec<i64> {
        s.split('.')
            .map(|seg| leading_int(seg).unwrap_or(0))
            .collect()
    };
    let (av, bv) = (parse(a), parse(b));
    let n = av.len().max(bv.len());
    for i in 0..n {
        let d = av.get(i).copied().unwrap_or(0) - bv.get(i).copied().unwrap_or(0);
        if d != 0 {
            return d.cmp(&0);
        }
    }
    std::cmp::Ordering::Equal
}

/// `Number.parseInt(s, 10)` 的等价：吃掉前导数字，其余忽略；无数字返回 `None`。
fn leading_int(s: &str) -> Option<i64> {
    let trimmed = s.trim_start();
    let digits: String = trimmed
        .strip_prefix('-')
        .map_or_else(|| trimmed.to_string(), |rest| format!("-{rest}"))
        .chars()
        .enumerate()
        .take_while(|(i, c)| c.is_ascii_digit() || (*i == 0 && *c == '-'))
        .map(|(_, c)| c)
        .collect();
    digits.parse().ok()
}

/// 从一组候选文件里挑最优解包快照（TS 的 `loadFirestonePack`）。
///
/// 择优口径：版本高者胜；同版本取 `extractedAt` 更晚者。全部不可用时返回空包。
#[must_use]
pub fn pick_best_firestone_pack(candidates: &[Value]) -> FirestonePack {
    let mut best: Option<FirestonePack> = None;
    for parsed in candidates {
        if !is_valid_firestone_pack(parsed) {
            continue;
        }
        let Ok(pack) = serde_json::from_value::<FirestonePack>(parsed.clone()) else {
            continue;
        };
        if pack.related.is_empty() && pack.groups.is_empty() {
            continue;
        }
        let better = match &best {
            None => true,
            Some(cur) => {
                compare_firestone_version(&pack.version, &cur.version).is_gt()
                    || (pack.version == cur.version && pack.extracted_at > cur.extracted_at)
            }
        };
        if better {
            best = Some(pack);
        }
    }
    best.unwrap_or_else(empty_firestone_pack)
}

/// 取一个具名分组（TS 的 `firestoneGroup`）。
#[must_use]
pub fn firestone_group<'a>(pack: &'a FirestonePack, name: &str) -> &'a [String] {
    pack.groups.get(name).map_or(&[], Vec::as_slice)
}

/// 牌池是否「看起来是黑暗馈赠」：命中数 ≥ min(3, 池大小)，1–2 张的小池要全中。
#[must_use]
pub fn dark_gift_pool_hit(ids: &[String], is_gift: impl Fn(&str) -> bool) -> bool {
    if ids.is_empty() {
        return false;
    }
    let hits = ids.iter().filter(|id| is_gift(id)).count();
    hits >= 3.min(ids.len())
}

/// 候选牌与已选牌之间有没有 Firestone related 协同（双向查）。
#[must_use]
pub fn related_synergy_hit<'a, F>(card_id: &str, picked_card_ids: &[String], related_of: F) -> bool
where
    F: Fn(&str) -> Option<&'a [String]>,
{
    if picked_card_ids.is_empty() {
        return false;
    }
    let want = strip_set_prefix(card_id);
    let card_rel: IndexSet<&str> = related_of(card_id)
        .unwrap_or(&[])
        .iter()
        .map(|id| strip_set_prefix(id))
        .collect();
    for picked in picked_card_ids {
        let p = strip_set_prefix(picked);
        if card_rel.contains(p) {
            return true;
        }
        if related_of(picked)
            .unwrap_or(&[])
            .iter()
            .any(|id| strip_set_prefix(id) == want)
        {
            return true;
        }
    }
    false
}

/* ───────── hs/handPools.ts 的具名池判定（CardsDb::special_pool_key 依赖） ───────── */

/// 对手手牌特殊池白名单（`src/main/hs/handPools.ts` 的 `SPECIAL_HAND_POOLS`，保序）。
pub const SPECIAL_HAND_POOLS: [&str; 13] = [
    "CONCOCTIONS",
    "DARK_GIFTS",
    "ANIMAL_COMPANION_TOKENS",
    "LACKEY_TOKENS",
    "DREAM_CARDS",
    "SPARE_PARTS",
    "SILVER_HAND_RECRUIT_TOKEN_IDS_ALL",
    "ADVENTURER_TOKENS",
    "TOTEMS",
    "WILDSEEDS",
    "DREADSEEDS",
    "PLAGUES",
    "CREWMATES",
];

fn group_id_set(ids: &[String]) -> IndexSet<String> {
    let mut out = IndexSet::new();
    for id in ids {
        for key in card_id_lookup_keys(id) {
            out.insert(key);
        }
    }
    out
}

/// 池内每一张都在组里才算；缺一张就不标，避免大发现池误撞。
#[must_use]
pub fn pool_matches_group(ids: &[String], group: &IndexSet<String>) -> bool {
    if ids.is_empty() || group.is_empty() {
        return false;
    }
    ids.iter().all(|id| {
        card_id_lookup_keys(id)
            .iter()
            .any(|key| group.contains(key) || group.contains(strip_set_prefix(key)))
    })
}

/// 这组牌属于哪个具名池（TS 的 `specialPoolKeyOf`）；按白名单顺序取第一个全中的。
#[must_use]
pub fn special_pool_key_of(
    ids: &[String],
    groups: &IndexMap<String, Vec<String>>,
) -> Option<String> {
    if ids.is_empty() || groups.is_empty() {
        return None;
    }
    for name in SPECIAL_HAND_POOLS {
        let Some(list) = groups.get(name) else {
            continue;
        };
        if pool_matches_group(ids, &group_id_set(list)) {
            return Some(name.to_string());
        }
    }
    None
}

/* ───────── firestoneExtract.ts 的平台无关部分 ───────── */

/// `CardIds["名字"] = "卡 id"` 表（解包 JS chunk 用）。
#[must_use]
pub fn parse_card_ids(src: &str) -> IndexMap<String, String> {
    let mut out = IndexMap::new();
    // TS：/CardIds\["([^"]+)"\]\s*=\s*"([^"]+)"/g
    let re =
        regex::Regex::new(r#"CardIds\["([^"]+)"\]\s*=\s*"([^"]+)""#).expect("常量正则必然可编译");
    for caps in re.captures_iter(src) {
        let (Some(name), Some(id)) = (caps.get(1), caps.get(2)) else {
            continue;
        };
        if !is_card_id(id.as_str()) {
            continue;
        }
        out.insert(name.as_str().to_string(), id.as_str().to_string());
    }
    out
}

/// 从 `open_idx` 起找配对的闭括号（跳过字符串字面量）；找不到返回 `None`。
///
/// 对应 TS 的 `matchingBracket`（返回 -1 → 这里返回 `None`）。
#[must_use]
pub fn matching_bracket(
    src: &str,
    open_idx: usize,
    open_ch: char,
    close_ch: char,
) -> Option<usize> {
    let bytes: Vec<char> = src.chars().collect();
    let mut depth = 0i32;
    let mut i = open_idx;
    while i < bytes.len() {
        let ch = bytes[i];
        if ch == open_ch {
            depth += 1;
        } else if ch == close_ch {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        } else if ch == '"' || ch == '\'' || ch == '`' {
            let quote = ch;
            i += 1;
            while i < bytes.len() && bytes[i] != quote {
                if bytes[i] == '\\' {
                    i += 1;
                }
                i += 1;
            }
        }
        i += 1;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn pack_json(version: &str, extracted_at: f64) -> Value {
        json!({
            "version": version,
            "extractedAt": extracted_at,
            "related": { "EDR_100": ["EDR_100t8"] },
            "groups": { "DARK_GIFTS": ["DG_1", "DG_2"] }
        })
    }

    #[test]
    fn validation_enforces_id_and_group_shapes() {
        assert!(is_valid_firestone_pack(&pack_json("18.13.9", 1.0)));
        assert!(!is_valid_firestone_pack(
            &json!({ "version": "", "extractedAt": 0, "related": {}, "groups": {} })
        ));
        assert!(!is_valid_firestone_pack(&json!({
            "version": "1", "extractedAt": 0, "related": { "1BAD": [] }, "groups": {}
        })));
        assert!(!is_valid_firestone_pack(&json!({
            "version": "1", "extractedAt": 0, "related": {}, "groups": { "lower": [] }
        })));
        assert!(!is_valid_firestone_pack(&json!({
            "version": "1", "extractedAt": 0, "related": {}, "groups": {},
            "endpoints": { "bgHero": "http://insecure" }
        })));
        assert!(is_valid_firestone_pack(&json!({
            "version": "1", "extractedAt": 0, "related": {}, "groups": {},
            "endpoints": { "bgHero": "https://ok/x" }
        })));
    }

    #[test]
    fn version_compare_is_numeric_per_segment() {
        assert!(compare_firestone_version("18.13.9", "18.9.0").is_gt());
        assert!(compare_firestone_version("18.13", "18.13.0").is_eq());
        assert!(compare_firestone_version("2", "10").is_lt());
        assert!(compare_firestone_version("x", "0").is_eq());
    }

    #[test]
    fn best_pack_prefers_version_then_extracted_at() {
        let best = pick_best_firestone_pack(&[
            pack_json("18.1.0", 100.0),
            pack_json("18.13.9", 1.0),
            pack_json("18.13.9", 50.0),
        ]);
        assert_eq!(best.version, "18.13.9");
        assert_eq!(best.extracted_at, 50.0);
    }

    #[test]
    fn best_pack_falls_back_to_empty() {
        let empty = pick_best_firestone_pack(&[json!({ "nope": 1 })]);
        assert_eq!(empty.version, "0");
        assert!(empty.related.is_empty());
        // 空 related+groups 的合法包也不采纳
        let skipped = pick_best_firestone_pack(&[json!({
            "version": "1", "extractedAt": 0, "related": {}, "groups": {}
        })]);
        assert_eq!(skipped.version, "0");
    }

    #[test]
    fn dark_gift_hit_needs_min_three_or_all() {
        let is_gift = |id: &str| id.starts_with("DG_");
        assert!(dark_gift_pool_hit(&["DG_1".into(), "DG_2".into()], is_gift));
        assert!(!dark_gift_pool_hit(&["DG_1".into(), "X".into()], is_gift));
        assert!(dark_gift_pool_hit(
            &["DG_1".into(), "DG_2".into(), "DG_3".into(), "X".into()],
            is_gift
        ));
        assert!(!dark_gift_pool_hit(&[], is_gift));
    }

    #[test]
    fn special_pool_key_respects_whitelist_order() {
        let mut groups = IndexMap::new();
        groups.insert(
            "DARK_GIFTS".to_string(),
            vec!["DG_1".to_string(), "DG_2".to_string()],
        );
        groups.insert(
            "CONCOCTIONS".to_string(),
            vec!["DG_1".to_string(), "DG_2".to_string()],
        );
        // CONCOCTIONS 在白名单里更靠前，两组都全中时取它
        assert_eq!(
            special_pool_key_of(&["DG_1".into(), "DG_2".into()], &groups).as_deref(),
            Some("CONCOCTIONS")
        );
        assert!(special_pool_key_of(&["OTHER".into()], &groups).is_none());
        assert!(special_pool_key_of(&[], &groups).is_none());
    }

    #[test]
    fn special_pool_matching_is_core_prefix_insensitive() {
        let mut groups = IndexMap::new();
        groups.insert("TOTEMS".to_string(), vec!["CS2_050".to_string()]);
        assert_eq!(
            special_pool_key_of(&["CORE_CS2_050".into()], &groups).as_deref(),
            Some("TOTEMS")
        );
    }

    #[test]
    fn related_synergy_is_bidirectional() {
        let a: Vec<String> = vec!["B_1".into()];
        let empty: Vec<String> = Vec::new();
        let related_of = |id: &str| -> Option<&[String]> {
            match id {
                "A_1" => Some(a.as_slice()),
                _ => Some(empty.as_slice()),
            }
        };
        assert!(related_synergy_hit("A_1", &["B_1".into()], related_of));
        assert!(related_synergy_hit("B_1", &["A_1".into()], related_of));
        assert!(!related_synergy_hit("C_1", &["D_1".into()], related_of));
        assert!(!related_synergy_hit("A_1", &[], related_of));
    }

    #[test]
    fn card_ids_table_parsing_skips_bad_ids() {
        let src = r#"CardIds["Fireball"] = "CS2_029"; CardIds["Bad"] = "1nope";"#;
        let table = parse_card_ids(src);
        assert_eq!(table.get("Fireball").map(String::as_str), Some("CS2_029"));
        assert!(table.get("Bad").is_none());
    }

    #[test]
    fn bracket_matching_skips_string_literals() {
        let src = r#"[1, "]", 2]"#;
        assert_eq!(matching_bracket(src, 0, '[', ']'), Some(src.len() - 1));
        assert!(matching_bracket("[1, 2", 0, '[', ']').is_none());
    }

    #[test]
    fn disk_shape_round_trips() {
        let text = r#"{"version":"18.13.9","extractedAt":1.0,"related":{"EDR_100":["EDR_100t8"]},"groups":{"DARK_GIFTS":["DG_1","DG_2"]}}"#;
        let pack: FirestonePack = serde_json::from_str(text).expect("parse");
        assert_eq!(serde_json::to_string(&pack).expect("serialize"), text);
    }
}
