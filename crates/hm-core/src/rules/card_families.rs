//! 固定卡牌家族表（`data/rules/cardFamilies.json`，见 TRK-07）：
//! 碎裂法术两半（`shatterFamilies`）与发掘宝藏 / 职业传说 / 随机发掘英雄技能。

use indexmap::{IndexMap, IndexSet};

use crate::card_id::{strip_set_prefix, TokenFamilies};

use super::data::RuleLoader;
#[cfg(any(test, feature = "test-support"))]
use super::data::TableSource;
#[cfg(any(test, feature = "test-support"))]
use super::meta::{rule_table, RuleMetaError, RuleTable};

pub(super) const FILE: &str = "cardFamilies.json";
/// 规则文件的 schema 标识。
pub const SCHEMA: &str = "hearthmate.rules.cardFamilies/1";

/// 竞技场选牌期共享的静态协同条件分类。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ArenaDraftEffect {
    Spell,
    TribalMinion,
    SchooledSpell,
    DeathrattleMinion,
    ShadowSpell,
    HolySpell,
    NatureSpell,
    FelSpell,
    FireSpell,
    DragonOrArcaneSpell,
    DragonMinion,
    MechMinion,
    UndeadMinion,
    RushMinion,
    Weapon,
    SecretSpell,
    Cost1,
    NagaMinion,
    Cost2,
    Excavate,
    Location,
    Cost3,
    ElementalMinion,
}

impl ArenaDraftEffect {
    fn parse(raw: &str) -> Option<Self> {
        Some(match raw {
            "spell" => Self::Spell,
            "tribalMinion" => Self::TribalMinion,
            "schooledSpell" => Self::SchooledSpell,
            "deathrattleMinion" => Self::DeathrattleMinion,
            "shadowSpell" => Self::ShadowSpell,
            "holySpell" => Self::HolySpell,
            "natureSpell" => Self::NatureSpell,
            "felSpell" => Self::FelSpell,
            "fireSpell" => Self::FireSpell,
            "dragonOrArcaneSpell" => Self::DragonOrArcaneSpell,
            "dragonMinion" => Self::DragonMinion,
            "mechMinion" => Self::MechMinion,
            "undeadMinion" => Self::UndeadMinion,
            "rushMinion" => Self::RushMinion,
            "weapon" => Self::Weapon,
            "secretSpell" => Self::SecretSpell,
            "cost1" => Self::Cost1,
            "nagaMinion" => Self::NagaMinion,
            "cost2" => Self::Cost2,
            "excavate" => Self::Excavate,
            "location" => Self::Location,
            "cost3" => Self::Cost3,
            "elementalMinion" => Self::ElementalMinion,
            _ => return None,
        })
    }
}

/// 微缩 / 巨大化打出时进入手牌的对应衍生物。
#[derive(Debug, Clone, Default)]
struct SizedPlayCopy {
    mini: Option<String>,
    gigantic: Option<String>,
}

/// 仅向指定目标生成幸运币的来源卡表。
#[derive(Debug, Clone, Default)]
struct CoinBirthCreators {
    both: IndexSet<String>,
    opponent: IndexSet<String>,
    self_only: IndexSet<String>,
}

/// 永久生成减费规则。
#[derive(Debug, Clone, Copy)]
struct GenerationDiscountRule {
    amount: i64,
    min_build: Option<i64>,
}

/// 后续发现附魔映射（附魔卡号 → 来源卡号、提示文案键与是否按 SCRIPT_DATA_NUM_1 绑定）。
#[derive(Debug, Clone)]
struct FollowupDiscoverRule {
    source: String,
    label_key: String,
    match_script_data_num1: bool,
}

/// 固定卡牌家族规则表。
#[derive(Debug, Clone, Default)]
pub struct CardFamilyTables {
    /// `[主法术, 左半, 右半]`。
    shatter_families: Vec<[String; 3]>,
    /// 1～3 档（普通 / 稀有 / 史诗）宝藏卡号列表。
    excavate_treasures: Vec<Vec<String>>,
    /// 职业码（大写英文，如 `"MAGE"`）→ 4 档传说宝藏卡号。
    excavate_legendaries: IndexMap<String, String>,
    /// 4 档可挖掘任意职业传说的英雄技能卡号。
    excavate_random_hero_powers: IndexSet<String>,
    /// 竞技场选牌联动中可向己方手牌提供敌方指向法术的生成来源卡号。
    enemy_target_spell_suppliers: IndexSet<String>,
    /// 直接生成临时手牌的效果来源卡号。
    temporary_hand_card_creators: IndexSet<String>,
    arena_draft_effects: IndexMap<String, ArenaDraftEffect>,
    arena_draft_attack_trigger_weapons: IndexSet<String>,
    arena_draft_hero_attack_minions: IndexSet<String>,
    arena_draft_tide_pools_payoffs: IndexSet<String>,
    sized_play_copies: IndexMap<String, SizedPlayCopy>,
    forged_variants: IndexMap<String, String>,
    fabled_groups: Vec<Vec<String>>,
    murozond_excluded_fabled: IndexSet<String>,
    coin_birth_creators: CoinBirthCreators,
    carress_forms: Vec<[String; 3]>,
    spell_school_trackers: IndexSet<String>,
    permanent_generation_discounts: IndexMap<String, GenerationDiscountRule>,
    uses_recent_friendly_undead_death: IndexSet<String>,
    uses_discovery_hero_at_play: IndexSet<String>,
    sets_discovered_card_free: IndexSet<String>,
    generates_one_mana_cards: IndexSet<String>,
    followup_discovers: IndexMap<String, FollowupDiscoverRule>,
    discover_maps: IndexSet<String>,
    enchant_linked_cards: IndexMap<String, String>,
    linked_dbf_cards: IndexSet<String>,
    linked_entity_cards: IndexSet<String>,
    discard_linked_cards: IndexMap<String, String>,
    reload_creators: IndexSet<String>,
    turn_end_discount_creators: IndexSet<String>,
    rightmost_hand_copy_creators: IndexMap<String, String>,
    hogdriver_draw_sources: IndexSet<String>,
    copy_link_same_source_pair: IndexSet<String>,
    copy_link_tribe_hand: IndexSet<String>,
    copy_link_deathrattle_hand: IndexSet<String>,
    copy_link_preceding_hand: IndexSet<String>,
    copy_link_one_cost_preserve: IndexSet<String>,
    kingslayer_whiff_pairs: IndexMap<String, String>,
    #[cfg(any(test, feature = "test-support"))]
    manual_dredge: IndexSet<String>,
    #[cfg(any(test, feature = "test-support"))]
    token_families: TokenFamilies,
    #[cfg(any(test, feature = "test-support"))]
    source: Option<TableSource>,
}

impl CardFamilyTables {
    pub(super) fn load(loader: &mut RuleLoader) -> Self {
        let file = loader.load_rule_file(FILE, SCHEMA);
        let raw = file.as_ref();
        let mut shatter_families = Vec::new();
        if let Some(list) = loader.array_section(
            FILE,
            "shatterFamilies",
            raw.and_then(|v| v.get("shatterFamilies")),
        ) {
            for (idx, item) in list.iter().enumerate() {
                let parsed = item.as_array().and_then(|arr| {
                    if arr.len() != 3 {
                        return None;
                    }
                    let mut out = Vec::with_capacity(3);
                    for elem in arr {
                        let s = elem.as_str().filter(|s| !s.is_empty())?;
                        out.push(s.to_owned());
                    }
                    <[String; 3]>::try_from(out).ok()
                });
                match parsed {
                    Some(triple) => shatter_families.push(triple),
                    None => loader.note(
                        FILE,
                        format!("段 shatterFamilies[{idx}] 应为 3 元非空字符串数组，已丢弃"),
                    ),
                }
            }
        }
        let mut excavate_treasures = Vec::new();
        if let Some(list) = loader.array_section(
            FILE,
            "excavateTreasures",
            raw.and_then(|v| v.get("excavateTreasures")),
        ) {
            for (idx, tier) in list.iter().enumerate() {
                let parsed = tier.as_array().and_then(|arr| {
                    let mut ids = Vec::with_capacity(arr.len());
                    for elem in arr {
                        let s = elem.as_str().filter(|s| !s.is_empty())?;
                        ids.push(s.to_owned());
                    }
                    (!ids.is_empty()).then_some(ids)
                });
                match parsed {
                    Some(ids) => excavate_treasures.push(ids),
                    None => loader.note(
                        FILE,
                        format!("段 excavateTreasures[{idx}] 应为非空字符串数组，已丢弃"),
                    ),
                }
            }
        }
        let excavate_legendaries = loader.string_record_noted(
            FILE,
            "excavateLegendaries",
            raw.and_then(|v| v.get("excavateLegendaries")),
        );
        let excavate_random_hero_powers = loader.string_set_noted(
            FILE,
            "excavateRandomHeroPowers",
            raw.and_then(|v| v.get("excavateRandomHeroPowers")),
        );
        let enemy_target_spell_suppliers = loader.string_set_noted(
            FILE,
            "enemyTargetSpellSuppliers",
            raw.and_then(|v| v.get("enemyTargetSpellSuppliers")),
        );
        let temporary_hand_card_creators = loader.string_set_noted(
            FILE,
            "temporaryHandCardCreators",
            raw.and_then(|v| v.get("temporaryHandCardCreators")),
        );
        let mut arena_draft_effects = IndexMap::new();
        for (id, tag) in loader.string_record_noted(
            FILE,
            "arenaDraftEffects",
            raw.and_then(|v| v.get("arenaDraftEffects")),
        ) {
            match ArenaDraftEffect::parse(&tag) {
                Some(effect) => {
                    arena_draft_effects.insert(id, effect);
                }
                None => loader.note(
                    FILE,
                    format!("段 arenaDraftEffects[{id}] 未知条件 {tag:?}，已丢弃"),
                ),
            }
        }
        let arena_draft_attack_trigger_weapons = loader.string_set_noted(
            FILE,
            "arenaDraftAttackTriggerWeapons",
            raw.and_then(|v| v.get("arenaDraftAttackTriggerWeapons")),
        );
        let arena_draft_hero_attack_minions = loader.string_set_noted(
            FILE,
            "arenaDraftHeroAttackMinions",
            raw.and_then(|v| v.get("arenaDraftHeroAttackMinions")),
        );
        let arena_draft_tide_pools_payoffs = loader.string_set_noted(
            FILE,
            "arenaDraftTidePoolsPayoffs",
            raw.and_then(|v| v.get("arenaDraftTidePoolsPayoffs")),
        );
        let mut sized_play_copies = IndexMap::new();
        if let Some(obj) = loader.object_section(
            FILE,
            "sizedPlayCopies",
            raw.and_then(|v| v.get("sizedPlayCopies")),
        ) {
            for (id, item) in obj {
                let Some(map) = item.as_object() else {
                    loader.note(FILE, format!("段 sizedPlayCopies[{id}] 应为对象，已丢弃"));
                    continue;
                };
                let mini = map
                    .get("mini")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned);
                let gigantic = map
                    .get("gigantic")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned);
                if mini.is_none() && gigantic.is_none() {
                    loader.note(
                        FILE,
                        format!("段 sizedPlayCopies[{id}] 须提供 mini 或 gigantic，已丢弃"),
                    );
                    continue;
                }
                sized_play_copies.insert(id.clone(), SizedPlayCopy { mini, gigantic });
            }
        }
        let forged_variants = loader.string_record_noted(
            FILE,
            "forgedVariants",
            raw.and_then(|v| v.get("forgedVariants")),
        );
        let mut fabled_groups = Vec::new();
        if let Some(list) = loader.array_section(
            FILE,
            "fabledGroups",
            raw.and_then(|v| v.get("fabledGroups")),
        ) {
            for (idx, group) in list.iter().enumerate() {
                let parsed = group.as_array().and_then(|arr| {
                    let mut ids = Vec::with_capacity(arr.len());
                    for elem in arr {
                        let s = elem.as_str().filter(|s| !s.is_empty())?;
                        ids.push(s.to_owned());
                    }
                    (!ids.is_empty()).then_some(ids)
                });
                match parsed {
                    Some(ids) => fabled_groups.push(ids),
                    None => loader.note(
                        FILE,
                        format!("段 fabledGroups[{idx}] 应为非空字符串数组，已丢弃"),
                    ),
                }
            }
        }
        let murozond_excluded_fabled = loader.string_set_noted(
            FILE,
            "murozondExcludedFabled",
            raw.and_then(|v| v.get("murozondExcludedFabled")),
        );
        let coin_obj = loader.object_section(
            FILE,
            "coinBirthCreators",
            raw.and_then(|v| v.get("coinBirthCreators")),
        );
        let coin_birth_creators = CoinBirthCreators {
            both: loader.string_set_noted(
                FILE,
                "coinBirthCreators.both",
                coin_obj.and_then(|m| m.get("both")),
            ),
            opponent: loader.string_set_noted(
                FILE,
                "coinBirthCreators.opponent",
                coin_obj.and_then(|m| m.get("opponent")),
            ),
            self_only: loader.string_set_noted(
                FILE,
                "coinBirthCreators.self",
                coin_obj.and_then(|m| m.get("self")),
            ),
        };
        let mut carress_forms = Vec::new();
        if let Some(list) = loader.array_section(
            FILE,
            "carressForms",
            raw.and_then(|v| v.get("carressForms")),
        ) {
            for (idx, item) in list.iter().enumerate() {
                let parsed = item.as_array().and_then(|arr| {
                    if arr.len() != 3 {
                        return None;
                    }
                    let mut out = Vec::with_capacity(3);
                    for elem in arr {
                        let s = elem.as_str().filter(|s| !s.is_empty())?;
                        out.push(s.to_owned());
                    }
                    <[String; 3]>::try_from(out).ok()
                });
                match parsed {
                    Some(triple) => carress_forms.push(triple),
                    None => loader.note(
                        FILE,
                        format!("段 carressForms[{idx}] 应为 3 元非空字符串数组，已丢弃"),
                    ),
                }
            }
        }
        let spell_school_trackers = loader.string_set_noted(
            FILE,
            "spellSchoolTrackers",
            raw.and_then(|v| v.get("spellSchoolTrackers")),
        );
        let mut permanent_generation_discounts = IndexMap::new();
        if let Some(obj) = loader.object_section(
            FILE,
            "permanentGenerationDiscounts",
            raw.and_then(|v| v.get("permanentGenerationDiscounts")),
        ) {
            for (id, item) in obj {
                let Some(map) = item.as_object() else {
                    loader.note(
                        FILE,
                        format!("段 permanentGenerationDiscounts[{id}] 应为对象，已丢弃"),
                    );
                    continue;
                };
                let Some(amount) = map
                    .get("amount")
                    .and_then(|v| v.as_i64())
                    .filter(|&n| n > 0)
                else {
                    loader.note(
                        FILE,
                        format!("段 permanentGenerationDiscounts[{id}].amount 应为正整数，已丢弃"),
                    );
                    continue;
                };
                let min_build = match map.get("minBuild") {
                    None => None,
                    Some(v) => match v.as_i64().filter(|&n| n > 0) {
                        Some(n) => Some(n),
                        None => {
                            loader.note(
                                FILE,
                                format!("段 permanentGenerationDiscounts[{id}].minBuild 应为正整数，已丢弃"),
                            );
                            continue;
                        }
                    },
                };
                permanent_generation_discounts
                    .insert(id.clone(), GenerationDiscountRule { amount, min_build });
            }
        }
        let uses_recent_friendly_undead_death = loader.string_set_noted(
            FILE,
            "usesRecentFriendlyUndeadDeath",
            raw.and_then(|v| v.get("usesRecentFriendlyUndeadDeath")),
        );
        let uses_discovery_hero_at_play = loader.string_set_noted(
            FILE,
            "usesDiscoveryHeroAtPlay",
            raw.and_then(|v| v.get("usesDiscoveryHeroAtPlay")),
        );
        let sets_discovered_card_free = loader.string_set_noted(
            FILE,
            "setsDiscoveredCardFree",
            raw.and_then(|v| v.get("setsDiscoveredCardFree")),
        );
        let generates_one_mana_cards = loader.string_set_noted(
            FILE,
            "generatesOneManaCards",
            raw.and_then(|v| v.get("generatesOneManaCards")),
        );
        let mut followup_discovers = IndexMap::new();
        if let Some(obj) = loader.object_section(
            FILE,
            "followupDiscovers",
            raw.and_then(|v| v.get("followupDiscovers")),
        ) {
            for (enchant, item) in obj {
                let Some(map) = item.as_object() else {
                    loader.note(
                        FILE,
                        format!("段 followupDiscovers[{enchant}] 应为对象，已丢弃"),
                    );
                    continue;
                };
                let Some(source) = map
                    .get("source")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty())
                else {
                    loader.note(
                        FILE,
                        format!("段 followupDiscovers[{enchant}].source 须为非空字符串，已丢弃"),
                    );
                    continue;
                };
                let Some(label_key) =
                    map.get("labelKey")
                        .and_then(|v| v.as_str())
                        .and_then(|key| match key {
                            "pop.followupStealth" => Some("pop.followupStealth"),
                            "pop.followupSpellDiscount" => Some("pop.followupSpellDiscount"),
                            "pop.followupTaunt" => Some("pop.followupTaunt"),
                            "pop.followupSpellOne" => Some("pop.followupSpellOne"),
                            "pop.followupNature" => Some("pop.followupNature"),
                            _ => None,
                        })
                else {
                    loader.note(
                        FILE,
                        format!(
                            "段 followupDiscovers[{enchant}].labelKey 须为已登记多语言键，已丢弃"
                        ),
                    );
                    continue;
                };
                let match_script_data_num1 = map
                    .get("matchScriptDataNum1")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                followup_discovers.insert(
                    enchant.clone(),
                    FollowupDiscoverRule {
                        source: source.to_owned(),
                        label_key: label_key.to_owned(),
                        match_script_data_num1,
                    },
                );
            }
        }
        let discover_maps = loader.string_set_noted(
            FILE,
            "discoverMaps",
            raw.and_then(|v| v.get("discoverMaps")),
        );
        let optional_record = |loader: &mut RuleLoader, key: &str| {
            raw.and_then(|v| v.get(key))
                .map(|sec| loader.string_record_noted(FILE, key, Some(sec)))
                .unwrap_or_default()
        };
        let optional_set = |loader: &mut RuleLoader, key: &str| {
            raw.and_then(|v| v.get(key))
                .map(|sec| loader.string_set_noted(FILE, key, Some(sec)))
                .unwrap_or_default()
        };
        let enchant_linked_cards = optional_record(loader, "enchantLinkedCards");
        let linked_dbf_cards = optional_set(loader, "linkedDbfCards");
        let linked_entity_cards = optional_set(loader, "linkedEntityCards");
        let discard_linked_cards = optional_record(loader, "discardLinkedCards");
        let reload_creators = optional_set(loader, "reloadCreators");
        let turn_end_discount_creators = optional_set(loader, "turnEndDiscountCreators");
        let rightmost_hand_copy_creators = optional_record(loader, "rightmostHandCopyCreators");
        let hogdriver_draw_sources = optional_set(loader, "hogdriverDrawSources");
        let copy_link_same_source_pair = optional_set(loader, "copyLinkSameSourcePair");
        let copy_link_tribe_hand = optional_set(loader, "copyLinkTribeHand");
        let copy_link_deathrattle_hand = optional_set(loader, "copyLinkDeathrattleHand");
        let copy_link_preceding_hand = optional_set(loader, "copyLinkPrecedingHand");
        let copy_link_one_cost_preserve = optional_set(loader, "copyLinkOneCostPreserve");
        let kingslayer_whiff_pairs = optional_record(loader, "kingslayerWhiffPairs");
        let _manual_dredge = optional_set(loader, "manualDredge");
        let _token_families = match raw.and_then(|v| v.get("tokenFamilies")) {
            Some(section) => serde_json::from_value::<TokenFamilies>(section.clone())
                .unwrap_or_else(|e| {
                    loader.note(FILE, format!("段 tokenFamilies 格式非法（{e}），已置空"));
                    TokenFamilies::default()
                }),
            None => TokenFamilies::default(),
        };
        if let Some(doc) = raw {
            loader.verified_noted(FILE, None, Some(doc));
        }
        Self {
            shatter_families,
            excavate_treasures,
            excavate_legendaries,
            excavate_random_hero_powers,
            enemy_target_spell_suppliers,
            temporary_hand_card_creators,
            arena_draft_effects,
            arena_draft_attack_trigger_weapons,
            arena_draft_hero_attack_minions,
            arena_draft_tide_pools_payoffs,
            sized_play_copies,
            forged_variants,
            fabled_groups,
            murozond_excluded_fabled,
            coin_birth_creators,
            carress_forms,
            spell_school_trackers,
            permanent_generation_discounts,
            uses_recent_friendly_undead_death,
            uses_discovery_hero_at_play,
            sets_discovered_card_free,
            generates_one_mana_cards,
            followup_discovers,
            discover_maps,
            enchant_linked_cards,
            linked_dbf_cards,
            linked_entity_cards,
            discard_linked_cards,
            reload_creators,
            turn_end_discount_creators,
            rightmost_hand_copy_creators,
            hogdriver_draw_sources,
            copy_link_same_source_pair,
            copy_link_tribe_hand,
            copy_link_deathrattle_hand,
            copy_link_preceding_hand,
            copy_link_one_cost_preserve,
            kingslayer_whiff_pairs,
            #[cfg(any(test, feature = "test-support"))]
            manual_dredge: _manual_dredge,
            #[cfg(any(test, feature = "test-support"))]
            token_families: _token_families,
            #[cfg(any(test, feature = "test-support"))]
            source: raw.map(|doc| TableSource::of(doc, Some(doc))),
        }
    }

    #[must_use]
    pub fn shatter_families(&self) -> &[[String; 3]] {
        &self.shatter_families
    }

    #[must_use]
    pub fn is_shatter_member(&self, card_id: &str) -> bool {
        let base = strip_set_prefix(card_id);
        self.shatter_families
            .iter()
            .any(|family| family.iter().any(|id| id == base))
    }

    #[must_use]
    pub fn excavate_tier_treasures(&self, tier: i64) -> &[String] {
        tier.checked_sub(1)
            .and_then(|idx| usize::try_from(idx).ok())
            .and_then(|idx| self.excavate_treasures.get(idx))
            .map_or(&[], Vec::as_slice)
    }

    #[must_use]
    pub fn excavate_legendaries(&self) -> &IndexMap<String, String> {
        &self.excavate_legendaries
    }

    #[must_use]
    pub fn is_excavate_random_hero_power(&self, card_id: &str) -> bool {
        self.excavate_random_hero_powers.contains(card_id)
    }

    #[must_use]
    pub fn is_enemy_target_spell_supplier(&self, card_id: &str) -> bool {
        self.enemy_target_spell_suppliers
            .contains(strip_set_prefix(card_id))
    }

    /// 每次直接给出的手牌均为临时牌的生成来源。
    #[must_use]
    pub fn is_temporary_hand_card_creator(&self, card_id: &str) -> bool {
        self.temporary_hand_card_creators
            .contains(strip_set_prefix(card_id))
    }

    pub(crate) fn arena_draft_effect(&self, card_id: &str) -> Option<ArenaDraftEffect> {
        self.arena_draft_effects
            .get(strip_set_prefix(card_id))
            .copied()
    }

    pub(crate) fn is_arena_attack_trigger_weapon(&self, card_id: &str) -> bool {
        self.arena_draft_attack_trigger_weapons
            .contains(strip_set_prefix(card_id))
    }

    pub(crate) fn is_arena_hero_attack_minion(&self, card_id: &str) -> bool {
        self.arena_draft_hero_attack_minions
            .contains(strip_set_prefix(card_id))
    }

    pub(crate) fn is_arena_tide_pools_payoff(&self, card_id: &str) -> bool {
        self.arena_draft_tide_pools_payoffs
            .contains(strip_set_prefix(card_id))
    }

    pub(crate) fn sized_play_copy(&self, source: &str, gigantic: bool) -> Option<&str> {
        let entry = self.sized_play_copies.get(source)?;
        if gigantic {
            entry.gigantic.as_deref()
        } else {
            entry.mini.as_deref()
        }
    }

    pub(crate) fn forged_variant(&self, card_id: &str) -> Option<&str> {
        self.forged_variants
            .get(strip_set_prefix(card_id))
            .map(String::as_str)
    }

    pub(crate) fn fabled_groups(&self) -> &[Vec<String>] {
        &self.fabled_groups
    }

    pub(crate) fn murozond_bundles(&self) -> impl Iterator<Item = &[String]> {
        self.fabled_groups
            .iter()
            .map(Vec::as_slice)
            .filter(|group| {
                group
                    .first()
                    .is_some_and(|lead| !self.murozond_excluded_fabled.contains(lead.as_str()))
            })
    }

    pub(crate) fn creates_coin_for(&self, id: &str, same_controller: bool) -> bool {
        let base = strip_set_prefix(id);
        self.coin_birth_creators.both.contains(base)
            || (!same_controller && self.coin_birth_creators.opponent.contains(base))
            || (same_controller && self.coin_birth_creators.self_only.contains(base))
    }

    pub(crate) fn carress_forms(&self) -> &[[String; 3]] {
        &self.carress_forms
    }

    pub(crate) fn tracks_spell_schools(&self, face: &str) -> bool {
        self.spell_school_trackers.contains(face)
    }

    pub(crate) fn enchant_linked_enchant(&self, card_id: &str) -> Option<&str> {
        self.enchant_linked_cards
            .get(strip_set_prefix(card_id))
            .map(String::as_str)
    }

    pub(crate) fn is_linked_dbf_card(&self, card_id: &str) -> bool {
        self.linked_dbf_cards.contains(strip_set_prefix(card_id))
    }

    pub(crate) fn is_linked_entity_card(&self, card_id: &str) -> bool {
        self.linked_entity_cards.contains(strip_set_prefix(card_id))
    }

    pub(crate) fn discard_linked_prison(&self, card_id: &str) -> Option<&str> {
        self.discard_linked_cards
            .get(strip_set_prefix(card_id))
            .map(String::as_str)
    }

    pub(crate) fn is_discard_linked_prison(&self, card_id: &str) -> bool {
        let base = strip_set_prefix(card_id);
        self.discard_linked_cards.values().any(|id| id == base)
    }

    pub(crate) fn is_reload_creator(&self, card_id: &str) -> bool {
        self.reload_creators.contains(strip_set_prefix(card_id))
    }

    pub(crate) fn is_turn_end_discount_creator(&self, card_id: &str) -> bool {
        self.turn_end_discount_creators
            .contains(strip_set_prefix(card_id))
    }

    pub(crate) fn rightmost_hand_copy_token(&self, card_id: &str) -> Option<&str> {
        self.rightmost_hand_copy_creators
            .get(strip_set_prefix(card_id))
            .map(String::as_str)
    }

    pub(crate) fn is_hogdriver_draw_source(&self, card_id: &str) -> bool {
        self.hogdriver_draw_sources
            .contains(strip_set_prefix(card_id))
    }

    pub(crate) fn is_same_source_copy_pair_creator(&self, card_id: &str) -> bool {
        self.copy_link_same_source_pair
            .contains(strip_set_prefix(card_id))
    }

    pub(crate) fn is_tribe_hand_copy_creator(&self, card_id: &str) -> bool {
        self.copy_link_tribe_hand
            .contains(strip_set_prefix(card_id))
    }

    pub(crate) fn is_deathrattle_hand_copy_creator(&self, card_id: &str) -> bool {
        self.copy_link_deathrattle_hand
            .contains(strip_set_prefix(card_id))
    }

    pub(crate) fn is_preceding_hand_copy_creator(&self, card_id: &str) -> bool {
        let base = strip_set_prefix(card_id);
        self.copy_link_preceding_hand.contains(card_id)
            || self.copy_link_preceding_hand.contains(base)
    }

    pub(crate) fn preserves_one_cost_copy(&self, card_id: &str) -> bool {
        self.copy_link_one_cost_preserve
            .contains(strip_set_prefix(card_id))
    }

    pub(crate) fn kingslayer_whiff_target(&self, source: &str) -> Option<&str> {
        self.kingslayer_whiff_pairs
            .get(strip_set_prefix(source))
            .map(String::as_str)
    }

    pub(crate) fn is_kingslayer_whiff_target(&self, card_id: &str) -> bool {
        let base = strip_set_prefix(card_id);
        self.kingslayer_whiff_pairs
            .values()
            .any(|v| strip_set_prefix(v) == base)
    }

    pub(crate) fn permanent_generation_discount(
        &self,
        source: &str,
        build: Option<i64>,
    ) -> Option<i64> {
        let rule = self
            .permanent_generation_discounts
            .get(strip_set_prefix(source))?;
        if let Some(min_build) = rule.min_build {
            if build? < min_build {
                return None;
            }
        }
        Some(rule.amount)
    }

    pub(crate) fn uses_recent_friendly_undead_death(&self, id: &str) -> bool {
        self.uses_recent_friendly_undead_death
            .contains(strip_set_prefix(id))
    }

    pub(crate) fn uses_discovery_hero_at_play(&self, id: &str) -> bool {
        self.uses_discovery_hero_at_play
            .contains(strip_set_prefix(id))
    }

    pub(crate) fn sets_discovered_card_free(&self, id: &str) -> bool {
        self.sets_discovered_card_free.contains(id)
    }

    pub(crate) fn generates_one_mana_cards(&self, id: &str) -> bool {
        self.generates_one_mana_cards.contains(strip_set_prefix(id))
    }

    pub(crate) fn followup_discover(&self, enchant: &str) -> Option<(&str, &str, bool)> {
        let rule = self.followup_discovers.get(enchant)?;
        Some((
            rule.source.as_str(),
            rule.label_key.as_str(),
            rule.match_script_data_num1,
        ))
    }

    pub(crate) fn is_discover_map(&self, id: &str) -> bool {
        self.discover_maps.contains(id)
    }

    pub(crate) fn is_followup_enchant(&self, id: &str) -> bool {
        id == crate::card_id::FOLLOWING_THE_GHOSTS
            || self.followup_discovers.contains_key(id)
            || id
                .strip_suffix('e')
                .is_some_and(|base| self.is_discover_map(base))
    }

    /// 返回全部发掘宝藏与传说奖励卡号（供前端静态衍生物去重）。
    #[must_use]
    pub fn all_excavate_reward_ids(&self) -> Vec<String> {
        self.excavate_treasures
            .iter()
            .flatten()
            .chain(self.excavate_legendaries.values())
            .cloned()
            .collect()
    }

    /// 规则表登记。
    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn rule_tables(&self) -> Vec<Result<RuleTable, RuleMetaError>> {
        let Some(source) = &self.source else {
            return Vec::new();
        };
        let shatter_ids: IndexSet<String> =
            self.shatter_families.iter().flatten().cloned().collect();
        let excavate_ids: IndexSet<String> = self
            .excavate_treasures
            .iter()
            .flatten()
            .chain(self.excavate_legendaries.values())
            .cloned()
            .collect();
        let mut tables = Vec::new();
        if !shatter_ids.is_empty() {
            tables.push(rule_table(
                "SHATTER_FAMILIES",
                &source.src,
                &source.verified,
                shatter_ids,
                None,
                &source.game_build,
            ));
        }
        if !excavate_ids.is_empty() {
            tables.push(rule_table(
                "EXCAVATE_REWARDS",
                &source.src,
                &source.verified,
                excavate_ids,
                None,
                &source.game_build,
            ));
        }
        if !self.excavate_random_hero_powers.is_empty() {
            tables.push(rule_table(
                "EXCAVATE_RANDOM_HERO_POWERS",
                &source.src,
                &source.verified,
                self.excavate_random_hero_powers.iter().cloned(),
                None,
                &source.game_build,
            ));
        }
        if !self.enemy_target_spell_suppliers.is_empty() {
            tables.push(rule_table(
                "ENEMY_TARGET_SPELL_SUPPLIERS",
                &source.src,
                &source.verified,
                self.enemy_target_spell_suppliers.iter().cloned(),
                None,
                &source.game_build,
            ));
        }
        if !self.temporary_hand_card_creators.is_empty() {
            tables.push(rule_table(
                "TEMPORARY_HAND_CARD_CREATORS",
                &source.src,
                &source.verified,
                self.temporary_hand_card_creators.iter().cloned(),
                None,
                &source.game_build,
            ));
        }
        let arena_draft_ids: IndexSet<String> = self
            .arena_draft_effects
            .keys()
            .chain(&self.arena_draft_attack_trigger_weapons)
            .chain(&self.arena_draft_hero_attack_minions)
            .chain(&self.arena_draft_tide_pools_payoffs)
            .cloned()
            .collect();
        if !arena_draft_ids.is_empty() {
            tables.push(rule_table(
                "ARENA_DRAFT_EFFECTS",
                &source.src,
                &source.verified,
                arena_draft_ids,
                None,
                &source.game_build,
            ));
        }
        let sized_ids: IndexSet<String> = self
            .sized_play_copies
            .iter()
            .flat_map(|(k, v)| {
                std::iter::once(k.clone())
                    .chain(v.mini.iter().cloned())
                    .chain(v.gigantic.iter().cloned())
            })
            .collect();
        if !sized_ids.is_empty() {
            tables.push(rule_table(
                "SIZED_PLAY_COPIES",
                &source.src,
                &source.verified,
                sized_ids,
                None,
                &source.game_build,
            ));
        }
        let forged_ids: IndexSet<String> = self
            .forged_variants
            .iter()
            .flat_map(|(k, v)| [k.clone(), v.clone()])
            .collect();
        if !forged_ids.is_empty() {
            tables.push(rule_table(
                "FORGED_VARIANTS",
                &source.src,
                &source.verified,
                forged_ids,
                None,
                &source.game_build,
            ));
        }
        let fabled_ids: IndexSet<String> = self
            .fabled_groups
            .iter()
            .flatten()
            .chain(&self.murozond_excluded_fabled)
            .cloned()
            .collect();
        if !fabled_ids.is_empty() {
            tables.push(rule_table(
                "FABLED_GROUPS",
                &source.src,
                &source.verified,
                fabled_ids,
                None,
                &source.game_build,
            ));
        }
        let coin_ids: IndexSet<String> = self
            .coin_birth_creators
            .both
            .iter()
            .chain(&self.coin_birth_creators.opponent)
            .chain(&self.coin_birth_creators.self_only)
            .cloned()
            .collect();
        if !coin_ids.is_empty() {
            tables.push(rule_table(
                "COIN_BIRTH_CREATORS",
                &source.src,
                &source.verified,
                coin_ids,
                None,
                &source.game_build,
            ));
        }
        let carress_ids: IndexSet<String> = self
            .carress_forms
            .iter()
            .map(|[id, _, _]| id.clone())
            .chain(self.spell_school_trackers.iter().cloned())
            .collect();
        if !carress_ids.is_empty() {
            tables.push(rule_table(
                "CARRESS_AND_SCHOOL_TRACKERS",
                &source.src,
                &source.verified,
                carress_ids,
                None,
                &source.game_build,
            ));
        }
        if !self.permanent_generation_discounts.is_empty() {
            tables.push(rule_table(
                "PERMANENT_GENERATION_DISCOUNTS",
                &source.src,
                &source.verified,
                self.permanent_generation_discounts.keys().cloned(),
                None,
                &source.game_build,
            ));
        }
        if !self.uses_recent_friendly_undead_death.is_empty() {
            tables.push(rule_table(
                "RECENT_UNDEAD_DEATH_PAYOFFS",
                &source.src,
                &source.verified,
                self.uses_recent_friendly_undead_death.iter().cloned(),
                None,
                &source.game_build,
            ));
        }
        if !self.uses_discovery_hero_at_play.is_empty() {
            tables.push(rule_table(
                "DISCOVERY_HERO_AT_PLAY",
                &source.src,
                &source.verified,
                self.uses_discovery_hero_at_play.iter().cloned(),
                None,
                &source.game_build,
            ));
        }
        let fixed_cost_gen_ids: IndexSet<String> = self
            .sets_discovered_card_free
            .iter()
            .chain(&self.generates_one_mana_cards)
            .cloned()
            .collect();
        if !fixed_cost_gen_ids.is_empty() {
            tables.push(rule_table(
                "GENERATION_FIXED_COSTS",
                &source.src,
                &source.verified,
                fixed_cost_gen_ids,
                None,
                &source.game_build,
            ));
        }
        let followup_ids: IndexSet<String> = self
            .followup_discovers
            .iter()
            .flat_map(|(enchant, rule)| [enchant.clone(), rule.source.clone()])
            .chain(self.discover_maps.iter().cloned())
            .chain(
                self.enchant_linked_cards
                    .iter()
                    .flat_map(|(k, v)| [k.clone(), v.clone()]),
            )
            .chain(self.linked_dbf_cards.iter().cloned())
            .chain(self.linked_entity_cards.iter().cloned())
            .chain(
                self.discard_linked_cards
                    .iter()
                    .flat_map(|(k, v)| [k.clone(), v.clone()]),
            )
            .chain(self.reload_creators.iter().cloned())
            .chain(self.turn_end_discount_creators.iter().cloned())
            .chain(
                self.rightmost_hand_copy_creators
                    .iter()
                    .flat_map(|(k, v)| [k.clone(), v.clone()]),
            )
            .chain(self.hogdriver_draw_sources.iter().cloned())
            .chain(self.copy_link_same_source_pair.iter().cloned())
            .chain(self.copy_link_tribe_hand.iter().cloned())
            .chain(self.copy_link_deathrattle_hand.iter().cloned())
            .chain(self.copy_link_preceding_hand.iter().cloned())
            .chain(self.copy_link_one_cost_preserve.iter().cloned())
            .chain(
                self.kingslayer_whiff_pairs
                    .iter()
                    .flat_map(|(k, v)| [k.clone(), v.clone()]),
            )
            .chain(self.manual_dredge.iter().cloned())
            .collect();
        if !followup_ids.is_empty() {
            tables.push(rule_table(
                "FOLLOWUP_DISCOVERS_AND_MAPS",
                &source.src,
                &source.verified,
                followup_ids,
                None,
                &source.game_build,
            ));
        }
        let token_family_ids: IndexSet<String> = self
            .token_families
            .kazakus_trial_components
            .iter()
            .chain(&self.token_families.griftah_amulets)
            .chain(&self.token_families.griftah_counterfeits)
            .chain(&self.token_families.basic_concoctions)
            .chain(&self.token_families.mixed_concoctions)
            .chain(&self.token_families.rafaam_family)
            .chain(self.token_families.hand_shifts.keys())
            .chain(self.token_families.hand_shifts.values())
            .chain(&self.token_families.tome_translations)
            .chain(&self.token_families.aya_coin_options)
            .chain(&self.token_families.suspicious_discoverers)
            .chain(&self.token_families.creates_on_own_deck_top)
            .chain(&self.token_families.deck_generation_sources)
            .chain(self.token_families.fixed_play_hand_cards.keys())
            .chain(self.token_families.fixed_play_hand_cards.values())
            .chain(self.token_families.fixed_trigger_hand_cards.keys())
            .chain(self.token_families.fixed_trigger_hand_cards.values())
            .chain(self.token_families.fixed_location_hand_cards.keys())
            .chain(self.token_families.fixed_location_hand_cards.values())
            .cloned()
            .collect();
        if !token_family_ids.is_empty() {
            tables.push(rule_table(
                "TOKEN_FAMILIES",
                &source.src,
                &source.verified,
                token_family_ids,
                None,
                &source.game_build,
            ));
        }
        tables
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn excavate_tier_treasures_handles_extreme_and_out_of_range_tiers() {
        let families = CardFamilyTables {
            excavate_treasures: vec![vec!["T1_A".to_owned()], vec!["T2_A".to_owned()]],
            ..CardFamilyTables::default()
        };
        assert_eq!(families.excavate_tier_treasures(i64::MIN), &[] as &[String]);
        assert_eq!(families.excavate_tier_treasures(0), &[] as &[String]);
        assert_eq!(families.excavate_tier_treasures(1), &["T1_A".to_string()]);
        assert_eq!(families.excavate_tier_treasures(2), &["T2_A".to_string()]);
        assert_eq!(families.excavate_tier_treasures(3), &[] as &[String]);
    }
}
