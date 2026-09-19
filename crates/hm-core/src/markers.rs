//! 卡牌机制标记与「可能牌池」裁剪
//!（TS: `src/shared/cardMarkers.ts` + `src/main/cardMarkers.ts`）。
//!
//! | TS | Rust |
//! | --- | --- |
//! | `TRACKED_MECHANICS` / `TrackedMechanic` | [`TRACKED_MECHANICS`] / [`TrackedMechanic`]（在 [`crate::types`]） |
//! | `MARKER_I18N` | [`TrackedMechanic::i18n_key`] |
//! | `isTrackedMechanic` | [`is_tracked_mechanic`] |
//! | `showPossibleCount` | [`show_possible_count`] |
//! | `mechanicMarkers` | [`mechanic_markers`] |
//! | `mechanicMarkersFromPool` | [`mechanic_markers_from_pool`] |
//! | `clipPossibleCards` | [`clip_possible_cards`] |
//! | `possiblePoolWorthShowing` | [`possible_pool_worth_showing`] |
//! | `handBuffVMs`（`hs/handPools.ts:124`） | [`hand_buff_vms`]（合并 W1-tracker 时搬入） |
//!
//! `clipPossibleCards` / `handBuffVMs` 在 TS 里用 `compareCardName`（ICU `zh-Hans-CN`
//! 拼音定序）排序。本模块一律**由调用方传入卡名比较器**（`name_cmp`），
//! 卡名序在 hm-core 内部由 [`crate::collate::compare_card_name`] 提供，hm-app 侧同。
//! cardId 的次级定序一律码点序（TS `compareKey`），直接写在函数里。

use std::cmp::Ordering;

pub use crate::types::{TrackedMechanic, TRACKED_MECHANICS};

use crate::types::CardBuffVM;

use crate::card_id::strip_set_prefix;

/// 芯片上最多展示的标记数（TS 的默认参数 `max = 3`）。
pub const MECHANIC_MARKER_MAX: usize = 3;

/// 可能牌池展示上限（TS `firestonePack.POSSIBLE_POOL_MAX`）。
pub const POSSIBLE_POOL_MAX: usize = 16;

impl TrackedMechanic {
    /// 日志里的 mechanic 名（全大写下划线）。
    #[must_use]
    pub fn as_str(self) -> &'static str {
        use TrackedMechanic as M;
        match self {
            M::Taunt => "TAUNT",
            M::Deathrattle => "DEATHRATTLE",
            M::DivineShield => "DIVINE_SHIELD",
            M::Poisonous => "POISONOUS",
            M::Lifesteal => "LIFESTEAL",
            M::Rush => "RUSH",
            M::Charge => "CHARGE",
            M::Stealth => "STEALTH",
            M::Secret => "SECRET",
            M::Reborn => "REBORN",
            M::Windfury => "WINDFURY",
            M::Discover => "DISCOVER",
            M::Overload => "OVERLOAD",
            M::Combo => "COMBO",
            M::Outcast => "OUTCAST",
            M::Forge => "FORGE",
            M::Tradeable => "TRADEABLE",
            M::Titan => "TITAN",
        }
    }

    /// 反查；不在 [`TRACKED_MECHANICS`] 里返回 `None`（大小写敏感，与 TS `Set.has` 同）。
    #[must_use]
    pub fn from_tag(tag: &str) -> Option<Self> {
        TRACKED_MECHANICS
            .iter()
            .copied()
            .find(|m| m.as_str() == tag)
    }

    /// 标记 → i18n 键（TS `MARKER_I18N`）。渲染层应用它而不是手拼 `marker.${m}`。
    #[must_use]
    pub fn i18n_key(self) -> String {
        format!("marker.{}", self.as_str())
    }
}

/// 该 mechanic 是否在展示白名单内。
#[must_use]
pub fn is_tracked_mechanic(id: &str) -> bool {
    TrackedMechanic::from_tag(id).is_some()
}

/// 身份已知时行上不写「可能 N」，悬停仍可用 `possibleJson`。
#[must_use]
pub fn show_possible_count(known_card_id: Option<&str>, pool_len: usize) -> bool {
    known_card_id.is_none_or(str::is_empty) && pool_len > 0
}

/// 一张牌的机制标记，按 [`TRACKED_MECHANICS`] 的顺序取前 `max` 个。
///
/// 入参大小写不敏感（TS 先 `toUpperCase()`）。
pub fn mechanic_markers<S: AsRef<str>>(mechanics: &[S], max: usize) -> Vec<TrackedMechanic> {
    if mechanics.is_empty() {
        return Vec::new();
    }
    let have: Vec<String> = mechanics
        .iter()
        .map(|m| m.as_ref().to_uppercase())
        .collect();
    let mut out = Vec::new();
    for m in TRACKED_MECHANICS {
        if !have.iter().any(|h| h == m.as_str()) {
            continue;
        }
        out.push(m);
        if out.len() >= max {
            break;
        }
    }
    out
}

/// 未知生成牌的机制：只保留池里**每张**牌都有的关键词。
///
/// 并集会把发现 / 礼品大池误标成嘲讽 + 亡语。
pub fn mechanic_markers_from_pool<S: AsRef<str>>(
    mechanics_list: &[Option<Vec<S>>],
    max: usize,
) -> Vec<TrackedMechanic> {
    if mechanics_list.is_empty() {
        return Vec::new();
    }
    let sets: Vec<Vec<String>> = mechanics_list
        .iter()
        .map(|entry| {
            entry.as_ref().map_or_else(Vec::new, |ms| {
                ms.iter().map(|m| m.as_ref().to_uppercase()).collect()
            })
        })
        .collect();
    let mut out = Vec::new();
    for m in TRACKED_MECHANICS {
        if !sets.iter().all(|s| s.iter().any(|x| x == m.as_str())) {
            continue;
        }
        out.push(m);
        if out.len() >= max {
            break;
        }
    }
    out
}

/// [`clip_possible_cards`] 的输出行（TS `PossibleCardLite`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PossibleCardLite {
    pub card_id: String,
    pub name: String,
    pub cost: i64,
}

/// [`clip_possible_cards`] 的输入行（TS 的 `{ id, name, cost, type? }`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PossibleCardInput {
    pub id: String,
    pub name: String,
    pub cost: i64,
    pub card_type: Option<String>,
}

/// 这些类型不进「可能牌池」。
const SKIP_TYPES: [&str; 5] = ["ENCHANTMENT", "HERO", "HERO_POWER", "GAME", "PLAYER"];

/// 同名卡优先保留 `CORE_` 复刻，其次原 id，最后 `VAN_`。
fn card_id_rank(id: &str) -> u8 {
    let b = id.as_bytes();
    if b.len() >= 5 && b[..5].eq_ignore_ascii_case(b"CORE_") {
        return 0;
    }
    if b.len() >= 4 && b[..4].eq_ignore_ascii_case(b"VAN_") {
        return 2;
    }
    1
}

/// 按卡名去重、按「费用 → 卡名 → cardId」排序，截到 `max` 张。
///
/// `name_cmp` 是卡名定序器（TS 的 `compareCardName`，ICU `zh-Hans-CN`）；
/// cardId 一律按码点序（TS 的 `compareKey`）。
pub fn clip_possible_cards(
    cards: &[PossibleCardInput],
    max: usize,
    name_cmp: impl Fn(&str, &str) -> Ordering,
) -> Vec<PossibleCardLite> {
    let mut by_name: indexmap::IndexMap<String, PossibleCardLite> = indexmap::IndexMap::new();
    for c in cards {
        if c.id.is_empty() || c.name.is_empty() {
            continue;
        }
        if c.card_type
            .as_deref()
            .is_some_and(|t| SKIP_TYPES.contains(&t))
        {
            continue;
        }
        let replace = by_name
            .get(&c.name)
            .is_none_or(|prev| card_id_rank(&c.id) < card_id_rank(&prev.card_id));
        if replace {
            by_name.insert(
                c.name.clone(),
                PossibleCardLite {
                    card_id: c.id.clone(),
                    name: c.name.clone(),
                    cost: c.cost,
                },
            );
        }
    }
    let mut out: Vec<PossibleCardLite> = by_name.into_values().collect();
    out.sort_by(|a, b| {
        a.cost
            .cmp(&b.cost)
            .then_with(|| name_cmp(&a.name, &b.name))
            .then_with(|| a.card_id.cmp(&b.card_id))
    });
    out.truncate(max);
    out
}

/// 只有一张且就是已知身份（含 `CORE_` / `VAN_` 复刻）时不算「可能牌池」。
#[must_use]
pub fn possible_pool_worth_showing(pool: &[PossibleCardLite], known_card_id: Option<&str>) -> bool {
    if pool.is_empty() {
        return false;
    }
    if pool.len() == 1 {
        if let Some(known) = known_card_id.filter(|k| !k.is_empty()) {
            return strip_set_prefix(&pool[0].card_id) != strip_set_prefix(known);
        }
    }
    true
}

/// 一张牌上最多展示的增益来源数（TS `handBuffVMs` 的 `slice(0, 8)`）。
pub const HAND_BUFF_MAX: usize = 8;

/// 手牌增益来源行（TS `hs/handPools.ts:124 handBuffVMs`）。
///
/// 入参是「附魔实体 id → 来源 cardId」的保序表（`cs.oppHandBuffs` 的一项）；
/// 空表 / 全空 id 时返回空表。排序口径：卡名（`name_cmp`）→ cardId（码点序），截 8 条。
pub fn hand_buff_vms(
    buffs: Option<&indexmap::IndexMap<i64, String>>,
    name_of: &dyn Fn(&str) -> String,
    name_cmp: impl Fn(&str, &str) -> Ordering,
) -> Vec<CardBuffVM> {
    let Some(buffs) = buffs.filter(|b| !b.is_empty()) else {
        return Vec::new();
    };
    let mut out: Vec<CardBuffVM> = buffs
        .values()
        .filter(|c| !c.is_empty())
        .map(|card_id| CardBuffVM {
            card_id: card_id.clone(),
            name: name_of(card_id),
        })
        .collect();
    out.sort_by(|a, b| name_cmp(&a.name, &b.name).then_with(|| a.card_id.cmp(&b.card_id)));
    out.truncate(HAND_BUFF_MAX);
    out
}

#[cfg(test)]
mod tests {
    use super::{
        clip_possible_cards, hand_buff_vms, is_tracked_mechanic, mechanic_markers,
        mechanic_markers_from_pool, possible_pool_worth_showing, show_possible_count,
        PossibleCardInput, PossibleCardLite, TrackedMechanic, MECHANIC_MARKER_MAX,
    };

    #[test]
    fn markers_follow_table_order_and_cap() {
        let got = mechanic_markers(
            &["RUSH", "taunt", "DEATHRATTLE", "TITAN"],
            MECHANIC_MARKER_MAX,
        );
        assert_eq!(
            got,
            vec![
                TrackedMechanic::Taunt,
                TrackedMechanic::Deathrattle,
                TrackedMechanic::Rush
            ]
        );
        assert!(mechanic_markers::<&str>(&[], 3).is_empty());
        assert!(is_tracked_mechanic("TAUNT"));
        assert!(!is_tracked_mechanic("taunt"));
        assert_eq!(TrackedMechanic::Taunt.i18n_key(), "marker.TAUNT");
    }

    #[test]
    fn pool_markers_are_intersection() {
        let pool = vec![
            Some(vec!["TAUNT", "DEATHRATTLE"]),
            Some(vec!["TAUNT", "RUSH"]),
        ];
        assert_eq!(
            mechanic_markers_from_pool(&pool, 3),
            vec![TrackedMechanic::Taunt]
        );
        assert!(mechanic_markers_from_pool(&[None::<Vec<&str>>], 3).is_empty());
        assert!(mechanic_markers_from_pool::<&str>(&[], 3).is_empty());
    }

    #[test]
    fn clip_prefers_core_reprint_and_sorts_by_cost() {
        let cards = vec![
            PossibleCardInput {
                id: "VAN_EX1_001".into(),
                name: "甲".into(),
                cost: 3,
                card_type: None,
            },
            PossibleCardInput {
                id: "CORE_EX1_001".into(),
                name: "甲".into(),
                cost: 3,
                card_type: None,
            },
            PossibleCardInput {
                id: "EX1_002".into(),
                name: "乙".into(),
                cost: 1,
                card_type: None,
            },
            PossibleCardInput {
                id: "EX1_003".into(),
                name: "丙".into(),
                cost: 1,
                card_type: Some("ENCHANTMENT".into()),
            },
        ];
        let got = clip_possible_cards(&cards, 16, str::cmp);
        assert_eq!(
            got.iter().map(|c| c.card_id.as_str()).collect::<Vec<_>>(),
            vec!["EX1_002", "CORE_EX1_001"]
        );
    }

    #[test]
    fn single_known_card_is_not_worth_showing() {
        let pool = vec![PossibleCardLite {
            card_id: "CORE_EX1_001".into(),
            name: "甲".into(),
            cost: 3,
        }];
        assert!(!possible_pool_worth_showing(&pool, Some("EX1_001")));
        assert!(possible_pool_worth_showing(&pool, Some("EX1_002")));
        assert!(possible_pool_worth_showing(&pool, None));
        assert!(!possible_pool_worth_showing(&[], None));
        assert!(show_possible_count(None, 2));
        assert!(!show_possible_count(Some("EX1_001"), 2));
    }

    #[test]
    fn hand_buffs_sort_by_name_and_cap_at_eight() {
        let mut buffs = indexmap::IndexMap::new();
        buffs.insert(2_i64, "B".to_owned());
        buffs.insert(1_i64, "A".to_owned());
        buffs.insert(3_i64, String::new());
        let got = hand_buff_vms(Some(&buffs), &|id| format!("名{id}"), str::cmp);
        assert_eq!(
            got.iter().map(|b| b.card_id.as_str()).collect::<Vec<_>>(),
            vec!["A", "B"],
            "按卡名排序且跳过空 id"
        );
        assert!(hand_buff_vms(None, &|id| id.to_owned(), str::cmp).is_empty());
        assert!(hand_buff_vms(
            Some(&indexmap::IndexMap::new()),
            &|id| id.to_owned(),
            str::cmp
        )
        .is_empty());
    }
}
