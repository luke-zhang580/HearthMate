//! 对手手牌特殊池与附魔（TS: `src/main/hs/handPools.ts`）。
//!
//! Firestone 具名组 + `ATTACHED` 附魔。只认解包 `groups` 白名单，不猜卡名。
//! 组表由 `hm-data`（`data/firestone-pack.json` 的 `groups`）提供，本模块只做匹配。
//!
//! | TS | Rust |
//! | --- | --- |
//! | `SPECIAL_HAND_POOLS` / `SpecialHandPool` | [`SPECIAL_HAND_POOLS`] / [`SpecialHandPool`] |
//! | `poolMatchesGroup` | [`pool_matches_group`] |
//! | `specialPoolKeyOf` | [`special_pool_key_of`] |
//! | `applyHandAttach` | [`HandEnchantState::apply_hand_attach`] |
//! | `adoptHandBuffs` | [`HandEnchantState::adopt_hand_buffs`] |
//! | `detachEnchant` | [`HandEnchantState::detach_enchant`] |
//! | `clearHandBuffs` | [`HandEnchantState::clear_hand_buffs`] |
//! | `handBuffVMs` | [`HandEnchantState::hand_buff_vms`] |
//!
//! `handBuffVMs` 在 TS 里用 `compareCardName`（ICU 拼音）排序；同 [`crate::markers`]，
//! Rust 侧由调用方传入比较器。

use std::cmp::Ordering;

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

/// 把一组 id 展成多键集合（`CORE_` / `VAN_` 互查键）。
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
            .map(|ids| group_id_set(ids))
            .unwrap_or_default();
        pool_matches_group(ids, &set)
    })
}

/// 对手手牌上的 `ATTACHED` 附魔记账。
///
/// * `ench_parent`：附魔实体 → 宿主实体；
/// * `ench_cards`：附魔实体 → 附魔 cardId；
/// * `buffs`：宿主实体 → （附魔实体 → cardId），只在宿主确实在对手手里时才收。
#[derive(Debug, Clone, Default)]
pub struct HandEnchantState {
    pub ench_parent: IndexMap<i64, i64>,
    pub ench_cards: IndexMap<i64, String>,
    pub buffs: IndexMap<i64, IndexMap<i64, String>>,
}

/// [`HandEnchantState::apply_hand_attach`] 的入参。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HandAttach<'a> {
    pub ench_id: i64,
    pub parent_id: i64,
    pub card_id: Option<&'a str>,
    pub parent_in_opp_hand: bool,
}

impl HandEnchantState {
    fn put_buff(&mut self, parent_id: i64, ench_id: i64, card_id: &str) {
        self.buffs
            .entry(parent_id)
            .or_default()
            .insert(ench_id, card_id.to_owned());
    }

    /// 处理一次 `ATTACHED` 变更。
    ///
    /// 父卡尚未进手时只记附魔关系，进手后再 [`Self::adopt_hand_buffs`]；
    /// 避免把场面附魔塞进手牌表。
    pub fn apply_hand_attach(&mut self, opts: &HandAttach<'_>) {
        let prev = self.ench_parent.get(&opts.ench_id).copied();
        if let Some(prev) = prev.filter(|p| *p != opts.parent_id) {
            if let Some(m) = self.buffs.get_mut(&prev) {
                m.shift_remove(&opts.ench_id);
            }
        }
        if opts.parent_id <= 0 {
            self.ench_parent.shift_remove(&opts.ench_id);
            self.ench_cards.shift_remove(&opts.ench_id);
            if let Some(prev) = prev {
                if let Some(m) = self.buffs.get_mut(&prev) {
                    m.shift_remove(&opts.ench_id);
                }
            }
            return;
        }
        self.ench_parent.insert(opts.ench_id, opts.parent_id);
        match opts.card_id.filter(|c| !c.is_empty()) {
            Some(card_id) => {
                self.ench_cards.insert(opts.ench_id, card_id.to_owned());
                if opts.parent_in_opp_hand {
                    self.put_buff(opts.parent_id, opts.ench_id, card_id);
                }
            }
            None => {
                self.ench_cards.shift_remove(&opts.ench_id);
            }
        }
    }

    /// 手牌入手后，把已记录的 `ATTACHED` 收成可见 buff。
    pub fn adopt_hand_buffs(&mut self, parent_id: i64) {
        let pending: Vec<(i64, String)> = self
            .ench_parent
            .iter()
            .filter(|(_, parent)| **parent == parent_id)
            .filter_map(|(ench_id, _)| {
                self.ench_cards
                    .get(ench_id)
                    .filter(|c| !c.is_empty())
                    .map(|card_id| (*ench_id, card_id.clone()))
            })
            .collect();
        for (ench_id, card_id) in pending {
            self.put_buff(parent_id, ench_id, &card_id);
        }
    }

    /// 附魔本身离场。
    pub fn detach_enchant(&mut self, ench_id: i64) {
        let parent = self.ench_parent.shift_remove(&ench_id);
        self.ench_cards.shift_remove(&ench_id);
        if let Some(parent) = parent {
            if let Some(m) = self.buffs.get_mut(&parent) {
                m.shift_remove(&ench_id);
            }
        }
    }

    /// 宿主离手：整条 buff 记录作废。
    pub fn clear_hand_buffs(&mut self, parent_id: i64) {
        self.buffs.shift_remove(&parent_id);
    }

    /// 某宿主的 buff 列表（最多 8 条），按「卡名 → cardId」排序。
    pub fn hand_buff_vms(
        &self,
        parent_id: i64,
        name_of: impl Fn(&str) -> String,
        name_cmp: impl Fn(&str, &str) -> Ordering,
    ) -> Vec<HandBuffVM> {
        let Some(buffs) = self.buffs.get(&parent_id).filter(|m| !m.is_empty()) else {
            return Vec::new();
        };
        let mut out: Vec<HandBuffVM> = buffs
            .values()
            .filter(|card_id| !card_id.is_empty())
            .map(|card_id| HandBuffVM {
                name: name_of(card_id),
                card_id: card_id.clone(),
            })
            .collect();
        out.sort_by(|a, b| name_cmp(&a.name, &b.name).then_with(|| a.card_id.cmp(&b.card_id)));
        out.truncate(8);
        out
    }
}

/// 手牌上的一条 buff。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HandBuffVM {
    pub card_id: String,
    pub name: String,
}

#[cfg(test)]
mod tests {
    use super::{
        pool_matches_group, special_pool_key_of, HandAttach, HandEnchantState, SpecialHandPool,
        SPECIAL_HAND_POOLS,
    };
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
        assert!(!pool_matches_group(&[], &group));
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

    #[test]
    fn attach_defers_buff_until_card_enters_hand() {
        let mut s = HandEnchantState::default();
        s.apply_hand_attach(&HandAttach {
            ench_id: 100,
            parent_id: 5,
            card_id: Some("BUFF_1"),
            parent_in_opp_hand: false,
        });
        assert!(s.hand_buff_vms(5, str::to_owned, str::cmp).is_empty());
        s.adopt_hand_buffs(5);
        let vms = s.hand_buff_vms(5, str::to_owned, str::cmp);
        assert_eq!(vms.len(), 1);
        assert_eq!(vms[0].card_id, "BUFF_1");

        s.detach_enchant(100);
        assert!(s.hand_buff_vms(5, str::to_owned, str::cmp).is_empty());
    }

    #[test]
    fn reparenting_moves_the_buff() {
        let mut s = HandEnchantState::default();
        s.apply_hand_attach(&HandAttach {
            ench_id: 100,
            parent_id: 5,
            card_id: Some("BUFF_1"),
            parent_in_opp_hand: true,
        });
        s.apply_hand_attach(&HandAttach {
            ench_id: 100,
            parent_id: 6,
            card_id: Some("BUFF_1"),
            parent_in_opp_hand: true,
        });
        assert!(s.hand_buff_vms(5, str::to_owned, str::cmp).is_empty());
        assert_eq!(s.hand_buff_vms(6, str::to_owned, str::cmp).len(), 1);
        s.clear_hand_buffs(6);
        assert!(s.hand_buff_vms(6, str::to_owned, str::cmp).is_empty());
    }
}
