//! 拼装牌的观测统计（`card-support-questions.md` Q3，照 Firestone 19.3.2 `related-cards/assemble-pools.ts`）。
//!
//! 每张拼装牌被看到生成过的主体（`bases`）与提供过的组件（`donors`），值为出现局数，另按玩家职业切片。
//! 构筑、竞技场、乱斗各一份，某一份没有这张牌时读合并的 `all`。随包快照是 `data/assemble-pools.json.gz`；
//! 云统计换上的每日文件是同一形状，`countedThrough` 比随包新才替换那一份。

use hm_contract::deck_rules::is_builder_class;
use hm_core::cards_db::{AssembleCardPool, AssembleMode};
use indexmap::IndexMap;
use serde_json::Value;

/// 随包快照的文件名（`bundled_dir` 下）。
pub const SNAPSHOT_FILE: &str = "assemble-pools.json.gz";
const ALL: &str = "all";

/// 卡面上带 `ASSEMBLE` 的 13 张拼装牌（`data/rules/assemble.json` 的 `rules` 键）。
pub const ASSEMBLE_CARD_IDS: &[&str] = &[
    "BE_004", "BE_044", "BE_045", "BE_087", "BE_114", "BE_229", "BE_257", "BE_262", "BE_553",
    "BE_571", "BE_702", "BE_740", "BE_851",
];

/// 四份 Firestone 观测文件：模式键 → 原文件地址（`?v=4` 是缓存破坏，不是 API 版本）。
pub const POOL_FILES: &[(&str, &str)] = &[
    (
        "constructed",
        "https://static.zerotoheroes.com/hearthstone/data/assemble-card-pools-constructed.json?v=4",
    ),
    (
        "arena",
        "https://static.zerotoheroes.com/hearthstone/data/assemble-card-pools-arena.json?v=4",
    ),
    (
        "brawl",
        "https://static.zerotoheroes.com/hearthstone/data/assemble-card-pools-brawl.json?v=4",
    ),
    (
        ALL,
        "https://static.zerotoheroes.com/hearthstone/data/assemble-card-pools.json?v=4",
    ),
];

/// 一张牌在一份统计里的合并池与职业切片。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct PoolEntry {
    pool: AssembleCardPool,
    by_class: IndexMap<String, AssembleCardPool>,
}

/// 各份统计（`constructed` / `arena` / `brawl` / `all`）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AssemblePools {
    files: IndexMap<String, IndexMap<String, PoolEntry>>,
    counted_through: IndexMap<String, String>,
}

impl AssemblePools {
    /// 随包快照：`{"version": 1, "modes": {"constructed": {…, "cards": …}, …}}`；形状不对的那份跳过。
    #[must_use]
    pub fn from_snapshot(raw: &Value) -> Self {
        let mut out = Self::default();
        if raw.get("version").and_then(Value::as_i64) != Some(1) {
            return out;
        }
        for (file, body) in raw
            .get("modes")
            .and_then(Value::as_object)
            .into_iter()
            .flatten()
        {
            if let Some(cards) = read_pools_file(body) {
                out.files.insert(file.clone(), cards);
                if let Some(through) = counted_through_of(body) {
                    out.counted_through
                        .insert(file.clone(), through.to_string());
                }
            }
        }
        out
    }

    /// Firestone `getAssembleCardPool`：有职业时依次取本模式、`all` 的职业切片，再取两边的合并池；
    /// 主体与组件都为空的不算有数据。
    #[must_use]
    pub fn pool(
        &self,
        card_id: &str,
        mode: AssembleMode,
        class: Option<&str>,
    ) -> Option<&AssembleCardPool> {
        let entry = |file: &str| self.files.get(file).and_then(|cards| cards.get(card_id));
        let merged = |file: &str| entry(file).map(|e| &e.pool).filter(|p| has_data(p));
        let slice = |file: &str, key: &str| {
            entry(file)
                .and_then(|e| e.by_class.get(key))
                .filter(|p| has_data(p))
        };
        let mode = mode.key();
        match class.and_then(class_key) {
            Some(key) => slice(mode, &key)
                .or_else(|| slice(ALL, &key))
                .or_else(|| merged(mode))
                .or_else(|| merged(ALL)),
            None => merged(mode).or_else(|| merged(ALL)),
        }
    }

    /// 云端那份的 `countedThrough` 比手头新才换这一模式；拿不到或更旧就沿用随包。
    ///
    /// 两边都先核是定宽的 `YYYY-MM-DD HH:MM:SS`（Firestone 写的 UTC 文本，见 [`is_counted_through`]），
    /// 合格式时字典序即时间序；来的那份不合格式（服务端换了写法）就不换，不会换上形状未知的数据。
    pub fn apply_cloud_file(&mut self, mode: &str, raw: &Value) -> bool {
        if mode.is_empty() {
            return false;
        }
        let Some((through, cards)) = read_cloud_file(raw) else {
            return false;
        };
        if self
            .counted_through
            .get(mode)
            .is_some_and(|have| have.as_str() >= through)
        {
            return false;
        }
        self.files.insert(mode.to_string(), cards);
        self.counted_through
            .insert(mode.to_string(), through.to_string());
        true
    }
}

/// 快照生成器的原始输入有 `cards` 对象，且至少包含一个已知拼装牌键。
#[must_use]
pub fn is_valid_payload(json: &Value) -> bool {
    json.get("cards")
        .and_then(Value::as_object)
        .is_some_and(|cards| ASSEMBLE_CARD_IDS.iter().any(|id| cards.contains_key(*id)))
}

/// 云缓存与模式替换都要求可用的观测数据及有效的统计截止时间。
pub(crate) fn is_valid_cloud_payload(raw: &Value) -> bool {
    read_cloud_file(raw).is_some()
}

fn read_cloud_file(raw: &Value) -> Option<(&str, IndexMap<String, PoolEntry>)> {
    let through = counted_through_of(raw)?;
    let cards = read_pools_file(raw)?;
    let usable = ASSEMBLE_CARD_IDS
        .iter()
        .filter_map(|id| cards.get(*id))
        .any(|entry| {
            has_data(&entry.pool)
                || entry
                    .by_class
                    .iter()
                    .any(|(class, pool)| is_builder_class(class) && has_data(pool))
        });
    usable.then_some((through, cards))
}

/// 只认定宽 `YYYY-MM-DD HH:MM:SS` 的统计截止时间；别的写法当没有。
pub(crate) fn counted_through_of(raw: &Value) -> Option<&str> {
    raw.get("countedThrough")
        .and_then(Value::as_str)
        .filter(|s| is_counted_through(s))
}

/// 检查定宽 UTC 文本和实际日历值。闰秒不属于观测服务的截止时间格式。
#[must_use]
pub fn is_counted_through(s: &str) -> bool {
    if s.len() != 19
        || !s.bytes().enumerate().all(|(i, b)| match i {
            4 | 7 => b == b'-',
            10 => b == b' ',
            13 | 16 => b == b':',
            _ => b.is_ascii_digit(),
        })
    {
        return false;
    }
    let Ok(year) = s[0..4].parse::<u32>() else {
        return false;
    };
    let Ok(month) = s[5..7].parse::<u32>() else {
        return false;
    };
    let Ok(day) = s[8..10].parse::<u32>() else {
        return false;
    };
    let Ok(hour) = s[11..13].parse::<u32>() else {
        return false;
    };
    let Ok(minute) = s[14..16].parse::<u32>() else {
        return false;
    };
    let Ok(second) = s[17..19].parse::<u32>() else {
        return false;
    };
    if year == 0 || hour > 23 || minute > 59 || second > 59 {
        return false;
    }
    let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    let max_day = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return false,
    };
    (1..=max_day).contains(&day)
}

fn has_data(pool: &AssembleCardPool) -> bool {
    !pool.bases.is_empty()
        || !pool.donors.is_empty()
        || !pool.picked_first.is_empty()
        || !pool.picked_second.is_empty()
}

/// Firestone `readAssembleCardPoolsFile`：`cards` 下每张牌的 `bases` / `donors` / `byClass`。
fn read_pools_file(raw: &Value) -> Option<IndexMap<String, PoolEntry>> {
    let cards = raw.get("cards")?.as_object()?;
    let mut out = IndexMap::new();
    for (id, entry) in cards {
        if id.is_empty() || !entry.is_object() {
            continue;
        }
        let by_class = entry
            .get("byClass")
            .and_then(Value::as_object)
            .into_iter()
            .flatten()
            .filter(|(class, slice)| !class.is_empty() && slice.is_object())
            .map(|(class, slice)| (class.clone(), pool_of(slice)))
            .collect();
        out.insert(
            id.clone(),
            PoolEntry {
                pool: pool_of(entry),
                by_class,
            },
        );
    }
    Some(out)
}

fn pool_of(entry: &Value) -> AssembleCardPool {
    AssembleCardPool {
        bases: counts_of(entry.get("bases")),
        donors: counts_of(entry.get("donors")),
        picked_first: counts_of(entry.get("pickedFirst")),
        picked_second: counts_of(entry.get("pickedSecond")),
    }
}

/// 卡 id → 出现局数。局数不是正整数的照样列入、记 0：Firestone 列成员时不看局数。
fn counts_of(raw: Option<&Value>) -> IndexMap<String, i64> {
    raw.and_then(Value::as_object)
        .into_iter()
        .flatten()
        .filter(|(id, _)| !id.is_empty())
        .map(|(id, n)| (id.clone(), n.as_i64().filter(|n| *n > 0).unwrap_or(0)))
        .collect()
}

/// Firestone `playerClassKey`：大写、只留字母；`ALL` 与中立不是职业切片。
fn class_key(class: &str) -> Option<String> {
    let key: String = class
        .chars()
        .filter(char::is_ascii_alphabetic)
        .map(|c| c.to_ascii_uppercase())
        .collect();
    (!key.is_empty() && key != "ALL" && key != "NEUTRAL").then_some(key)
}

#[cfg(test)]
mod tests {
    use hm_core::cards_db::AssembleMode;
    use serde_json::json;

    use super::AssemblePools;

    fn pools() -> AssemblePools {
        AssemblePools::from_snapshot(&json!({
            "version": 1,
            "modes": {
                "constructed": {"cards": {
                    "BE_004": {"bases": {"A": 9}, "donors": {"B": 4},
                               "byClass": {"MAGE": {"bases": {"M": 2}, "donors": {}}, "ROGUE": {"bases": {}, "donors": {}}}},
                    "BE_044": {"bases": {}, "donors": {}}
                }},
                "all": {"cards": {
                    "BE_044": {"bases": {"X": 1}, "donors": {"Y": 0}},
                    "BE_004": {"bases": {"Z": 1}, "donors": {}, "byClass": {"ROGUE": {"bases": {"R": 3}, "donors": {}}}}
                }},
                "arena": {"nope": true}
            }
        }))
    }

    #[test]
    fn lookup_follows_firestone_order() {
        let p = pools();
        let ids = |pool: Option<&hm_core::cards_db::AssembleCardPool>| {
            pool.map(|p| p.bases.keys().cloned().collect::<Vec<_>>())
        };
        let c = AssembleMode::Constructed;
        assert_eq!(
            ids(p.pool("BE_004", c, Some("Mage"))),
            Some(vec!["M".into()]),
            "本模式职业切片"
        );
        assert_eq!(
            ids(p.pool("BE_004", c, Some("ROGUE"))),
            Some(vec!["R".into()]),
            "本模式切片为空读 all 的切片"
        );
        assert_eq!(
            ids(p.pool("BE_004", c, Some("PRIEST"))),
            Some(vec!["A".into()]),
            "没有切片用本模式合并池"
        );
        assert_eq!(
            ids(p.pool("BE_004", c, Some("neutral"))),
            Some(vec!["A".into()]),
            "中立不是职业切片"
        );
        assert_eq!(
            ids(p.pool("BE_044", c, None)),
            Some(vec!["X".into()]),
            "本模式空池读 all"
        );
        assert_eq!(
            ids(p.pool("BE_004", AssembleMode::Arena, None)),
            Some(vec!["Z".into()]),
            "形状不对的那份不收"
        );
        assert!(p.pool("BE_571", c, None).is_none());
    }

    #[test]
    fn counts_keep_members_with_zero_games() {
        let p = pools();
        let pool = p
            .pool("BE_044", AssembleMode::Constructed, None)
            .expect("BE_044");
        assert_eq!(pool.donors.get("Y"), Some(&0));
    }

    #[test]
    fn invalid_cloud_pools_preserve_modes_and_allow_a_correction_at_the_same_time() {
        let mut p = pools();
        let mode = AssembleMode::Constructed;
        let through = "2026-11-09 03:00:00";
        for (file, bad_entry) in [
            (
                "constructed",
                json!({"byClass": {"NOTACLASS": {"bases": {"NOISE": 1}}}}),
            ),
            ("constructed", json!(null)),
            ("all", json!({"bases": [], "donors": []})),
            ("constructed", json!({})),
            ("all", json!({"bases": {"": 1}})),
            (
                "constructed",
                json!({"byClass": {"ALL": {"bases": {"UNREACHABLE": 1}}}}),
            ),
        ] {
            let bad = json!({
                "countedThrough": through,
                "cards": {"BE_004": bad_entry, "UNKNOWN": {"bases": {"NOISE": 1}}}
            });
            assert!(!super::is_valid_cloud_payload(&bad), "{bad}");
            assert!(!p.apply_cloud_file(file, &bad), "{bad}");
        }
        assert!(p
            .pool("BE_004", mode, None)
            .is_some_and(|p| p.bases.contains_key("A")));
        assert!(p
            .pool("BE_044", mode, None)
            .is_some_and(|p| p.bases.contains_key("X")));
        let corrected = json!({
            "countedThrough": through,
            "cards": {
                "BE_004": {"byClass": {"MAGE": {"donors": {"ZERO": 0}}}},
                "UNKNOWN": {"bases": {"NOISE": 1}}
            }
        });
        assert!(super::is_valid_cloud_payload(&corrected));
        assert!(p.apply_cloud_file("constructed", &corrected));
        assert_eq!(
            p.pool("BE_004", mode, Some("Mage"))
                .expect("职业切片")
                .donors
                .get("ZERO"),
            Some(&0)
        );
        assert!(p
            .pool("BE_004", mode, None)
            .is_some_and(|p| p.bases.contains_key("Z")));
        assert!(p
            .pool("BE_044", mode, None)
            .is_some_and(|p| p.bases.contains_key("X")));
    }

    /// 随包快照四份统计都在、都含 13 张拼装牌（补丁日按 SOP 刷新时这里会红）。
    #[test]
    fn bundled_snapshot_covers_every_assemble_card_in_every_mode() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../data")
            .join(super::SNAPSHOT_FILE);
        let file = std::fs::File::open(path).expect("随包快照");
        let raw: serde_json::Value = serde_json::from_reader(flate2::read::GzDecoder::new(file))
            .expect("快照是 gzip 的 JSON");
        let pools = AssemblePools::from_snapshot(&raw);
        for file in ["constructed", "arena", "brawl", "all"] {
            assert!(super::is_valid_cloud_payload(&raw["modes"][file]), "{file}");
            assert_eq!(
                pools.files.get(file).map(|cards| cards.len()),
                Some(13),
                "{file}"
            );
        }
        assert!(pools
            .pool("BE_004", AssembleMode::Constructed, Some("MAGE"))
            .is_some_and(|p| p.bases.contains_key("TIME_100")));
    }

    fn cloud_file(through: &str, base: &str) -> serde_json::Value {
        json!({
            "countedThrough": through,
            "cards": { "BE_004": {"bases": { (base): 1 }, "donors": {}} }
        })
    }

    #[test]
    fn cloud_file_replaces_only_when_counted_through_is_newer() {
        let mut p = AssemblePools::from_snapshot(&json!({
            "version": 1,
            "modes": {"constructed": {
                "countedThrough": "2026-11-06 23:35:30",
                "cards": {"BE_004": {"bases": {"OLD": 1}, "donors": {}}}
            }}
        }));
        let base = |p: &AssemblePools| {
            p.pool("BE_004", AssembleMode::Constructed, None)
                .and_then(|pool| pool.bases.keys().next().cloned())
        };
        assert!(
            !p.apply_cloud_file("constructed", &cloud_file("2026-11-06 23:35:30", "SAME")),
            "相同截止时间不换"
        );
        assert_eq!(base(&p).as_deref(), Some("OLD"));
        assert!(
            !p.apply_cloud_file("constructed", &cloud_file("2026-11-06 12:00:00", "OLD2")),
            "更旧不换"
        );
        assert!(p.apply_cloud_file("constructed", &cloud_file("2026-11-07 00:50:30", "NEW")));
        assert_eq!(base(&p).as_deref(), Some("NEW"));
        assert!(
            !p.apply_cloud_file(
                "constructed",
                &json!({"cards": {"BE_004": {"bases": {"X": 1}}}})
            ),
            "没有 countedThrough 不换"
        );
        assert!(
            !p.apply_cloud_file(
                "constructed",
                &json!({"countedThrough": "2026-11-08 00:00:00", "cards": {"AV_COIN1": {}}})
            ),
            "13 张一张都没有不算有数据"
        );
        assert_eq!(base(&p).as_deref(), Some("NEW"));
    }

    /// 服务端换了时间写法：字典序不再是时间序，一律不换（`Nov 6, 2026` 的 `N` 比 `2` 大，ISO 的 `T` 也会被判成更新）。
    #[test]
    fn cloud_file_with_unexpected_counted_through_format_is_ignored() {
        let mut p = AssemblePools::from_snapshot(&json!({
            "version": 1,
            "modes": {"constructed": {
                "countedThrough": "2026-11-06 23:35:30",
                "cards": {"BE_004": {"bases": {"OLD": 1}, "donors": {}}}
            }}
        }));
        for odd in [
            "Nov 6, 2026",
            "2026-11-07T00:50:30Z",
            "2026-11-07 00:50:30.000",
            "2026/11/07 00:50:30",
            "",
        ] {
            assert!(
                !p.apply_cloud_file("constructed", &cloud_file(odd, "ODD")),
                "{odd:?}"
            );
        }
        assert!(super::is_counted_through("2026-11-07 00:50:30"));
        assert!(!super::is_counted_through("2026-11-07 00:50:3x"));
        assert_eq!(
            p.pool("BE_004", AssembleMode::Constructed, None)
                .and_then(|pool| pool.bases.keys().next().cloned())
                .as_deref(),
            Some("OLD")
        );
    }

    #[test]
    fn payload_accepts_any_of_the_thirteen_assemble_cards() {
        assert!(super::is_valid_payload(&json!({"cards": {"BE_851": {}}})));
        assert!(!super::is_valid_payload(
            &json!({"cards": {"AV_COIN1": {}}})
        ));
        assert!(!super::is_valid_payload(&json!({"nope": true})));
    }

    #[test]
    fn counted_through_enforces_gregorian_calendar_bounds() {
        for ok in [
            "2000-02-29 23:59:59",
            "2024-02-29 00:00:00",
            "2026-04-30 12:34:56",
            "0001-01-01 00:00:00",
            "9999-12-31 23:59:59",
        ] {
            assert!(super::is_counted_through(ok), "应接受 {ok}");
        }
        for bad in [
            "0000-01-01 00:00:00",
            "1900-02-29 00:00:00",
            "2026-02-29 00:00:00",
            "2026-04-31 00:00:00",
            "2026-00-10 00:00:00",
            "2026-13-01 00:00:00",
            "2026-01-00 00:00:00",
            "2026-01-32 00:00:00",
            "2026-01-01 24:00:00",
            "2026-01-01 00:60:00",
            "2026-01-01 00:00:60",
        ] {
            assert!(!super::is_counted_through(bad), "应拒绝 {bad}");
        }
    }
}
