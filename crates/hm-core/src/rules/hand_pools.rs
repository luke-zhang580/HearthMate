//! 对手手牌特殊池与附魔（TS: `archive/electron-ts:src/main/hs/handPools.ts`）。
//!
//! Firestone 具名组 + `ATTACHED` 附魔。只认解包 `groups` 白名单，不猜卡名。
//! 组表由 `hm-data`（`data/firestone-pack.json` 的 `groups`）提供，本模块只做匹配。
//!
//! | TS | Rust |
//! | --- | --- |
//! | `SPECIAL_HAND_POOLS` / `SpecialHandPool` | [`SPECIAL_HAND_POOLS`] / [`SpecialHandPool`] |
//! | `poolMatchesGroup` | [`pool_matches_group`] |
//! | `specialPoolKeyOf` | [`special_pool_key_of`] |
//! | `applyHandAttach` / `adoptHandBuffs` / `detachEnchant` / `clearHandBuffs` | `tracker::constructed` 的同名私有方法（`ConstructedSession` 上的状态迁移） |
//! | `handBuffVMs` | `tracker::opp` |
//!
//! IR2-B-02（C2-12 ②）：本模块原先另有一份 `HandEnchantState`（附魔四件 + `hand_buff_vms`），
//! 生产零调用、只被本文件单测调用——「生产走 A、单测护副本 B」。已删除；生产那份由
//! `hm-golden` 的 `tracker_vm` 金标（`power/oppHand-*` 带 `buffs` 的 case）对拍。

use indexmap::{IndexMap, IndexSet};
use serde::{Deserialize, Serialize};

use crate::card_id::{card_id_lookup_keys, strip_set_prefix};

/// Firestone 具名手牌池（白名单，顺序即匹配优先级）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SpecialHandPool {
    #[serde(rename = "CONCOCTIONS")]
    Concoctions,
    #[serde(rename = "DARK_GIFTS")]
    DarkGifts,
    #[serde(rename = "ANIMAL_COMPANION_TOKENS")]
    AnimalCompanionTokens,
    #[serde(rename = "LACKEY_TOKENS")]
    LackeyTokens,
    #[serde(rename = "DREAM_CARDS")]
    DreamCards,
    #[serde(rename = "SPARE_PARTS")]
    SpareParts,
    #[serde(rename = "SILVER_HAND_RECRUIT_TOKEN_IDS_ALL")]
    SilverHandRecruitTokenIdsAll,
    #[serde(rename = "ADVENTURER_TOKENS")]
    AdventurerTokens,
    #[serde(rename = "TOTEMS")]
    Totems,
    #[serde(rename = "WILDSEEDS")]
    Wildseeds,
    #[serde(rename = "DREADSEEDS")]
    Dreadseeds,
    #[serde(rename = "PLAGUES")]
    Plagues,
    #[serde(rename = "CREWMATES")]
    Crewmates,
}

/// 与 TS `SPECIAL_HAND_POOLS` 同序同集。
pub const SPECIAL_HAND_POOLS: [SpecialHandPool; 13] = {
    use SpecialHandPool as P;
    [
        P::Concoctions,
        P::DarkGifts,
        P::AnimalCompanionTokens,
        P::LackeyTokens,
        P::DreamCards,
        P::SpareParts,
        P::SilverHandRecruitTokenIdsAll,
        P::AdventurerTokens,
        P::Totems,
        P::Wildseeds,
        P::Dreadseeds,
        P::Plagues,
        P::Crewmates,
    ]
};

impl SpecialHandPool {
    /// 解包 `groups` 里的组名。
    #[must_use]
    pub fn as_str(self) -> &'static str {
        use SpecialHandPool as P;
        match self {
            P::Concoctions => "CONCOCTIONS",
            P::DarkGifts => "DARK_GIFTS",
            P::AnimalCompanionTokens => "ANIMAL_COMPANION_TOKENS",
            P::LackeyTokens => "LACKEY_TOKENS",
            P::DreamCards => "DREAM_CARDS",
            P::SpareParts => "SPARE_PARTS",
            P::SilverHandRecruitTokenIdsAll => "SILVER_HAND_RECRUIT_TOKEN_IDS_ALL",
            P::AdventurerTokens => "ADVENTURER_TOKENS",
            P::Totems => "TOTEMS",
            P::Wildseeds => "WILDSEEDS",
            P::Dreadseeds => "DREADSEEDS",
            P::Plagues => "PLAGUES",
            P::Crewmates => "CREWMATES",
        }
    }

    /// 反查。
    #[must_use]
    pub fn from_key(key: &str) -> Option<Self> {
        SPECIAL_HAND_POOLS.into_iter().find(|p| p.as_str() == key)
    }
}

/// 池内每一张都在组里才算；缺一张就不标，避免大发现池误撞。
#[must_use]
pub fn pool_matches_group<S: AsRef<str>>(ids: &[S], group: &IndexSet<String>) -> bool {
    if ids.is_empty() || group.is_empty() {
        return false;
    }
    ids.iter().all(|id| {
        card_id_lookup_keys(id.as_ref())
            .iter()
            .any(|key| group.contains(key) || group.contains(strip_set_prefix(key)))
    })
}

/// 池 → Firestone 具名组；不属于任何具名池时 `None`。
#[must_use]
pub fn special_pool_key_of(
    ids: &[String],
    groups: Option<&IndexMap<String, Vec<String>>>,
) -> Option<SpecialHandPool> {
    if ids.is_empty() {
        return None;
    }
    let groups = groups?;
    SPECIAL_HAND_POOLS.into_iter().find(|name| {
        let set = groups
            .get(name.as_str())
            .map(|ids| crate::card_id::group_id_set(ids))
            .unwrap_or_default();
        pool_matches_group(ids, &set)
    })
}

#[cfg(test)]
mod tests {
    use super::{pool_matches_group, special_pool_key_of, SpecialHandPool, SPECIAL_HAND_POOLS};
    use indexmap::{IndexMap, IndexSet};

    fn ids(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn pool_names_round_trip() {
        for p in SPECIAL_HAND_POOLS {
            assert_eq!(SpecialHandPool::from_key(p.as_str()), Some(p));
        }
    }

    #[test]
    fn group_match_needs_every_card() {
        let group: IndexSet<String> = ids(&["A", "B"]).into_iter().collect();
        assert!(pool_matches_group(&ids(&["A", "B"]), &group));
        assert!(!pool_matches_group(&ids(&["A", "C"]), &group));
        assert!(!pool_matches_group::<String>(&[], &group));
        assert!(!pool_matches_group(&ids(&["A"]), &IndexSet::new()));
        // CORE_ 复刻也应命中基础 id 的组。
        assert!(pool_matches_group(&ids(&["CORE_A", "B"]), &group));
    }

    #[test]
    fn special_pool_key_follows_whitelist_order() {
        let mut groups: IndexMap<String, Vec<String>> = IndexMap::new();
        groups.insert("CONCOCTIONS".to_owned(), ids(&["A", "B"]));
        groups.insert("TOTEMS".to_owned(), ids(&["A", "B", "C"]));
        assert_eq!(
            special_pool_key_of(&ids(&["A", "B"]), Some(&groups)),
            Some(SpecialHandPool::Concoctions)
        );
        assert_eq!(special_pool_key_of(&ids(&["Z"]), Some(&groups)), None);
        assert_eq!(special_pool_key_of(&ids(&["A"]), None), None);
    }
}
