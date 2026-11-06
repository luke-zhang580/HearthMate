//! 卡文点名、官网 `childIds` 与 Firestone `related` 都缺的衍生卡（`data/related-supplement.json`，编译期内嵌）。
//!
//! 按 dbfId 生效：来源卡与衍生卡的 dbfId 都要和卡库一致，复刻版本要另登条目、另核卡文。条目里的卡牌 id
//! 只供阅读与自检。母卡方向由同一份表反推，与官网、Firestone 两个来源的口径一致（都是双向的）。

use std::collections::{BTreeMap, HashMap};
use std::sync::LazyLock;

use serde::Deserialize;

#[derive(Deserialize)]
struct Supplement {
    related: BTreeMap<String, Entry>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Entry {
    dbf_id: i64,
    tokens: BTreeMap<String, i64>,
}

struct Index {
    children: HashMap<i64, Vec<i64>>,
    parents: HashMap<i64, Vec<i64>>,
}

static INDEX: LazyLock<Index> = LazyLock::new(|| {
    let raw: Supplement = serde_json::from_str(include_str!("../../data/related-supplement.json"))
        .expect("bundled related supplement must be valid");
    let mut children: HashMap<i64, Vec<i64>> = HashMap::new();
    let mut parents: HashMap<i64, Vec<i64>> = HashMap::new();
    for entry in raw.related.values() {
        for token in entry.tokens.values() {
            children.entry(entry.dbf_id).or_default().push(*token);
            parents.entry(*token).or_default().push(entry.dbf_id);
        }
    }
    Index { children, parents }
});

/// 来源卡（dbfId）点名的衍生卡 dbfId。
#[must_use]
pub fn children_of(dbf: i64) -> &'static [i64] {
    INDEX.children.get(&dbf).map_or(&[], Vec::as_slice)
}

/// 点名了这张衍生卡（dbfId）的来源卡 dbfId。
#[must_use]
pub fn parents_of(dbf: i64) -> &'static [i64] {
    INDEX.parents.get(&dbf).map_or(&[], Vec::as_slice)
}

#[cfg(test)]
mod tests {
    use super::{children_of, parents_of};

    #[test]
    fn bundled_table_indexes_both_directions() {
        assert_eq!(children_of(129820), [129794], "喷火器 → 超负荷运转");
        assert_eq!(
            children_of(123074).len(),
            5,
            "能量窃取 → 5 张已拼合的裂变牌"
        );
        let mut cannoneer_sources = parents_of(127012).to_vec();
        cannoneer_sources.sort_unstable();
        assert_eq!(
            cannoneer_sources,
            [127014, 127015, 127019],
            "火炮手的三张来源卡"
        );
        assert!(children_of(1).is_empty() && parents_of(1).is_empty());
    }
}
