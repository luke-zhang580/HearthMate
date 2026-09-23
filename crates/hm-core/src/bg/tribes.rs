//! 战棋可用种族（生产唯一一份；`src/shared/bgTribes.ts` 只留渲染层部落条，TS 映射副本 2026-09-23 C2-15 删除）。
//!
//! 日志 `BACON_SUBSET_*` 与内存 `TAG_RACE` 整型的白名单映射。未命中白名单一律丢弃
//! （fail-close），不把未知枚举当部落展示。
//!
//! **未移植**：`racesToValidTribes`（模拟引擎的 `validTribes` 入参）、
//! `tribesForDisplay`（渲染层，`src/shared` 按规格 §0.2 保留 TS）。

use std::collections::BTreeSet;

/// 酒馆战棋当前会轮换的随从种族（HearthstoneJSON `races` 字符串），按 TS 声明序。
///
/// `ABERRATION`（畸变）：`TAG_RACE` 整型 126、子集标签 `BACON_SUBSET_ABERRATION`（HearthDb 实查；
/// `@firestone-hs/reference-data` 3.0.211 起 `Race.ABERRATION = 126`，B3-17 / B4-15）。
pub const BG_TRIBE_RACES: [&str; 11] = [
    "ABERRATION",
    "BEAST",
    "DEMON",
    "DRAGON",
    "ELEMENTAL",
    "MECH",
    "MURLOC",
    "NAGA",
    "PIRATE",
    "QUILBOAR",
    "UNDEAD",
];

/// 白名单里尚无 `TAG_RACE` 整型的部落（`src/test/bgTribes.test.ts` 读本表核对 reference-data 仍无其整型）。
/// 畸变补上 126 之后为空（B3-17）；保留这张表给下一个新部落用。
pub const BG_TRIBES_WITHOUT_RACE_INT: [&str; 0] = [];

/// 战棋部落 Race 整型上限（= 当前会轮换的部落数）；IPC / 内存侧车防撑大。
pub const MAX_VALID_TRIBES: usize = BG_TRIBE_RACES.len();

/// HearthSim `TAG_RACE` → 战棋部落。只收录会进酒馆的种族。
///
/// 手写值必须与 `@firestone-hs/reference-data` 的 `Race` 枚举逐值一致
/// （`src/test/bgTribes.test.ts` 直接读本表与 `Race` 枚举逐值对拍，B-17）。
pub const BG_TAG_RACE_INT: [(i64, &str); 11] = [
    (11, "UNDEAD"),
    (14, "MURLOC"),
    (15, "DEMON"),
    (17, "MECH"),
    (18, "ELEMENTAL"),
    (20, "BEAST"),
    (23, "PIRATE"),
    (24, "DRAGON"),
    (43, "QUILBOAR"),
    (92, "NAGA"),
    (126, "ABERRATION"),
];

/// `BACON_SUBSET_<KEY>` 的别名表（`MECHANICAL` → `MECH`、`PET` → `BEAST`）。
/// B3-07：HearthDb 的真实标签名是 `BACON_SUBSET_ELEMENTALS` / `BACON_SUBSET_QUILLBOAR`，一并收。
const SUBSET_ALIAS: [(&str, &str); 15] = [
    ("ABERRATION", "ABERRATION"),
    ("BEAST", "BEAST"),
    ("PET", "BEAST"),
    ("DEMON", "DEMON"),
    ("DRAGON", "DRAGON"),
    ("ELEMENTAL", "ELEMENTAL"),
    ("ELEMENTALS", "ELEMENTAL"),
    ("MECH", "MECH"),
    ("MECHANICAL", "MECH"),
    ("MURLOC", "MURLOC"),
    ("NAGA", "NAGA"),
    ("PIRATE", "PIRATE"),
    ("QUILBOAR", "QUILBOAR"),
    ("QUILLBOAR", "QUILBOAR"),
    ("UNDEAD", "UNDEAD"),
];

/// 卡库 `races` 原样字符串 → 战棋部落口径（CR-16）。
///
/// HearthstoneJSON 给机械是 `MECHANICAL`，`BACON_SUBSET_*` / 白名单用 `MECH`；比较、
/// 记「已见种族」前都要先过这里。其余名字原样返回。
#[must_use]
pub fn normalize_bg_race(raw: &str) -> &str {
    match raw {
        "MECHANICAL" => "MECH",
        other => other,
    }
}

/// `BACON_SUBSET_MURLOC` / `BACON_SUBSET_MECHANICAL` → `MURLOC` / `MECH`；其它 `None`。
///
/// TS 的正则是 `/^BACON_SUBSET_([A-Z][A-Z0-9]*)$/i`：标签先 trim，再大小写不敏感匹配，
/// 捕获段大写后查别名表。
#[must_use]
pub fn race_from_bacon_subset_tag(tag: &str) -> Option<&'static str> {
    let trimmed = tag.trim();
    let rest = strip_prefix_ascii_case(trimmed, "BACON_SUBSET_")?;
    // `[A-Z][A-Z0-9]*`（i 标志）：首字符必须是字母，其余字母或数字，且不得为空
    let mut chars = rest.chars();
    let first = chars.next()?;
    if !first.is_ascii_alphabetic() {
        return None;
    }
    if !chars.all(|c| c.is_ascii_alphanumeric()) {
        return None;
    }
    let key = rest.to_ascii_uppercase();
    SUBSET_ALIAS
        .iter()
        .find(|(alias, _)| *alias == key)
        .map(|(_, race)| *race)
}

/// 部落名列表 → 白名单部落集合（内存侧车 `bgRaces` 用，B3-07）：归一 `MECHANICAL` → `MECH`，
/// 非白名单名字丢弃。
#[must_use]
pub fn bg_tribe_set(races: &[String]) -> BTreeSet<String> {
    races
        .iter()
        .map(|r| normalize_bg_race(r.trim()))
        .filter(|r| BG_TRIBE_RACES.contains(r))
        .map(str::to_string)
        .collect()
}

/// `TAG_RACE` 整型 → 战棋部落；表外返回 `None`。
#[must_use]
pub fn race_from_tag_race_int(n: i64) -> Option<&'static str> {
    BG_TAG_RACE_INT
        .iter()
        .find(|(k, _)| *k == n)
        .map(|(_, race)| *race)
}

/// 按 `BACON_SUBSET_*` 标签增删可用部落；返回该标签是否被识别。
///
/// 对应 TS `applyBaconSubsetTag`：`value > 0` 加入，否则移除。
pub fn apply_bacon_subset_tag(set: &mut BTreeSet<String>, tag: &str, value: i64) -> bool {
    let Some(race) = race_from_bacon_subset_tag(tag) else {
        return false;
    };
    if value > 0 {
        set.insert(race.to_string());
    } else {
        set.remove(race);
    }
    true
}

/// 内存侧车上报的 `AvailableRaces` 整型数组 → 部落名，去重、按名字排序、上限
/// [`MAX_VALID_TRIBES`]（对应 TS `parseMemRaceInts`）。
#[must_use]
pub fn parse_mem_race_ints(raw: &[i64]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for &n in raw {
        let Some(race) = race_from_tag_race_int(n) else {
            continue;
        };
        if out.iter().any(|x| x == race) {
            continue;
        }
        out.push(race.to_string());
        if out.len() >= MAX_VALID_TRIBES {
            break;
        }
    }
    // TS 用 `a.localeCompare(b)`，参与比较的只有 ASCII 部落名，等价于码点序
    out.sort();
    out
}

/// TS 正则的 `i` 标志：前缀按 ASCII 大小写不敏感剥离。
fn strip_prefix_ascii_case<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    if s.len() >= prefix.len() && s[..prefix.len()].eq_ignore_ascii_case(prefix) {
        Some(&s[prefix.len()..])
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subset_tag_aliases() {
        // B3-07：HearthDb 的真实标签名
        assert_eq!(
            race_from_bacon_subset_tag("BACON_SUBSET_ELEMENTALS"),
            Some("ELEMENTAL")
        );
        assert_eq!(
            race_from_bacon_subset_tag("BACON_SUBSET_QUILLBOAR"),
            Some("QUILBOAR")
        );
        assert_eq!(
            race_from_bacon_subset_tag("BACON_SUBSET_MURLOC"),
            Some("MURLOC")
        );
        assert_eq!(
            race_from_bacon_subset_tag("BACON_SUBSET_MECHANICAL"),
            Some("MECH")
        );
        assert_eq!(
            race_from_bacon_subset_tag("  bacon_subset_pet  "),
            Some("BEAST")
        );
        assert_eq!(race_from_bacon_subset_tag("BACON_SUBSET_"), None);
        assert_eq!(race_from_bacon_subset_tag("BACON_SUBSET_1MECH"), None);
        assert_eq!(race_from_bacon_subset_tag("BACON_SUBSET_UNKNOWN"), None);
        assert_eq!(race_from_bacon_subset_tag("NEXT_OPPONENT_PLAYER_ID"), None);
    }

    #[test]
    fn apply_tag_adds_and_removes() {
        let mut set = BTreeSet::new();
        assert!(apply_bacon_subset_tag(&mut set, "BACON_SUBSET_NAGA", 1));
        assert!(apply_bacon_subset_tag(
            &mut set,
            "BACON_SUBSET_MECHANICAL",
            1
        ));
        assert_eq!(
            set.iter().cloned().collect::<Vec<_>>(),
            vec!["MECH", "NAGA"]
        );
        assert!(apply_bacon_subset_tag(&mut set, "BACON_SUBSET_NAGA", 0));
        assert_eq!(set.iter().cloned().collect::<Vec<_>>(), vec!["MECH"]);
        assert!(!apply_bacon_subset_tag(&mut set, "HEALTH", 1));
    }

    /// CR-16：ABERRATION（畸变）在白名单内。`@firestone-hs/reference-data` 3.0.204 的 `Race`
    /// 枚举与 `GameTag` 都查不到它，`TAG_RACE` 整型与 `BACON_SUBSET_` 标签名只能按名字层
    /// B3-17：畸变的整型是 126（HearthDb / reference-data 3.0.211），侧车报上来的不再被丢掉。
    #[test]
    fn aberration_is_whitelisted_by_name() {
        assert!(BG_TRIBE_RACES.contains(&"ABERRATION"));
        assert_eq!(race_from_tag_race_int(126), Some("ABERRATION"));
        assert_eq!(parse_mem_race_ints(&[126]), vec!["ABERRATION".to_string()]);
        assert_eq!(
            BG_TAG_RACE_INT.len() + BG_TRIBES_WITHOUT_RACE_INT.len(),
            BG_TRIBE_RACES.len(),
            "每个白名单部落要么有整型，要么登记在无整型表里"
        );
        assert_eq!(
            race_from_bacon_subset_tag("BACON_SUBSET_ABERRATION"),
            Some("ABERRATION")
        );
        let mut set = BTreeSet::new();
        assert!(apply_bacon_subset_tag(
            &mut set,
            "BACON_SUBSET_ABERRATION",
            1
        ));
        assert!(set.contains("ABERRATION"));
    }

    #[test]
    fn race_ints_round_trip() {
        assert_eq!(race_from_tag_race_int(92), Some("NAGA"));
        assert_eq!(race_from_tag_race_int(1), None);
        assert!(race_from_tag_race_int(20).is_some());
        assert!(race_from_tag_race_int(0).is_none());
        assert_eq!(
            parse_mem_race_ints(&[24, 14, 24, 999]),
            vec!["DRAGON".to_string(), "MURLOC".to_string()]
        );
        // 表里每个整型都必须映射到白名单部落
        for (n, race) in BG_TAG_RACE_INT {
            assert!(BG_TRIBE_RACES.contains(&race), "{race} 不在 BG_TRIBE_RACES");
            assert_eq!(race_from_tag_race_int(n), Some(race));
        }
    }
}
