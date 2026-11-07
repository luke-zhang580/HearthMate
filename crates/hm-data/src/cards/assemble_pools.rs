//! 拼装牌的观测统计（`card-support-questions.md` Q3，照 Firestone 19.3.2 `related-cards/assemble-pools.ts`）。
//!
//! 每张拼装牌被看到生成过的主体（`bases`）与提供过的组件（`donors`），值为出现局数，另按玩家职业切片。
//! 构筑、竞技场、乱斗各一份，某一份没有这张牌时读合并的 `all`。随包快照是 `data/assemble-pools.json.gz`；
//! 云统计换上的每日文件是同一形状。

use hm_core::cards_db::{AssembleCardPool, AssembleMode};
use indexmap::IndexMap;
use serde_json::Value;

/// 随包快照的文件名（`bundled_dir` 下）。
pub const SNAPSHOT_FILE: &str = "assemble-pools.json.gz";
const ALL: &str = "all";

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
}

fn has_data(pool: &AssembleCardPool) -> bool {
    !pool.bases.is_empty() || !pool.donors.is_empty()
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
}
