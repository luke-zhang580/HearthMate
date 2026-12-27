//! cardId 归一化。
//!
//! 系列前缀剥除与多键查找统一使用本模块重导出的函数，避免调用方自造归一化口径。
//!
//! [`crate::card_id::strip_set_prefix`] / [`crate::card_id::card_id_lookup_keys`]
//! 定义在 [`hm_contract::card_id`]（纯函数、可编到 wasm32），这里重导出。
//! 宿主经 `hm_core::card_id` 调用，`hm-ui` 直接调用 hm-contract 中的同一实现。
//! 逐值用例在 hm-contract `card_id::tests`，本模块的同名用例验证重导出仍遵循同一口径。

use std::sync::OnceLock;

use indexmap::{IndexMap, IndexSet};
use regex::Regex;

pub use hm_contract::card_id::{card_id_lookup_keys, mixed_case_core_alias, strip_set_prefix};

pub(crate) const SADDLE_UP: &str = "WW_812";
pub(crate) const SADDLE_UP_ENCHANTMENT: &str = "WW_812e";

/// 标识手牌持续变形来源的公开附魔映射。
pub(crate) fn hand_shift_enchantment(buff: &str) -> Option<&'static str> {
    token_families().hand_shifts.get(buff).map(String::as_str)
}

pub(crate) fn hand_shift_source(face: &str) -> Option<&'static str> {
    token_families()
        .hand_shifts
        .values()
        .find(|card| card.as_str() == face)
        .map(String::as_str)
}

/// 在场的星际英雄即使套牌内没有本派系牌，也会解锁对应星际派系。
pub(crate) fn starcraft_hero(id: &str) -> Option<&'static str> {
    match strip_set_prefix(id) {
        "SC_004" => Some("SC_004"),
        "SC_400" => Some("SC_400"),
        "SC_754" => Some("SC_754"),
        _ => None,
    }
}

pub const YOGG_ASCENT: &str = "BE_009t3";
pub(crate) const YOGG_IN_THE_BOX: &str = "TOY_372";
pub(crate) const APEXIS_BLAST: &str = "BT_291";
pub(crate) const DRAGONQUEEN_ALEXSTRASZA: &str = "DRG_089";

pub(crate) fn uses_deck_minion_status(card_id: &str) -> bool {
    matches!(strip_set_prefix(card_id), YOGG_IN_THE_BOX | APEXIS_BLAST)
}

pub(crate) const FALLEN_HORUSATH: &str = "BE_EVENT_105";
pub(crate) const ARCANE_SEAL: &str = "BE_EVENT_106";
pub(crate) const ARCANE_SEAL_DBF: i64 = 132_663;
pub(crate) const REMNANT_OF_THE_EMPIRE: &str = "BE_EVENT_107";
pub(crate) const REMNANT_OF_THE_EMPIRE_DBF: i64 = 132_533;
pub(crate) const TOME_TRANSLATOR: &str = "BE_327";

pub(crate) fn is_tome_translation(id: &str) -> bool {
    token_families().tome_translations.contains(id)
}
pub(crate) const IMP_FORMANT: &str = "CAP_400t2t";
pub(crate) const DARK_DEACON: &str = "BE_012";
pub(crate) const DARK_DEACON_DBF: i64 = 132_348;
pub(crate) const CTHUN_EYE_OF_THE_EMPIRE: &str = "BE_013";
pub(crate) const SPAWN_OF_CTHUN: &str = "BE_014";
pub(crate) const SPAWN_OF_CTHUN_DBF: i64 = 132_347;
pub(crate) const GARGANTUAN_SLITHERER: &str = "BE_204";
pub(crate) const GARGANTUAN_SLITHERER_DBF: i64 = 128_215;
pub(crate) const WATCH_OVER: &str = "BE_778";
pub(crate) const WATCH_OVER_DBF: i64 = 131_357;
pub(crate) const CTHUN_ABILITIES: [&str; 4] = ["BE_013t1", "BE_013t2", "BE_013t3", "BE_013t4"];
pub(crate) const RITUAL_OF_CTHUN: &str = "BE_726";
pub(crate) const TENTACLE_LASH: &str = "BE_771";
pub(crate) const WHISPERS_OF_THE_OLD_GODS: &str = "BE_EVENT_108";
pub const MOON_BLESSING: &str = "EDR_449p";
pub(crate) const TEMPORARY_TAG: &str = "TEMPORARY";

pub(crate) fn cthun_ability_index(tag: &str) -> Option<usize> {
    Some(match tag {
        "CTHUN_ABILITY1_USED" => 0,
        "CTHUN_ABILITY2_USED" => 1,
        "CTHUN_ABILITY3_USED" => 2,
        "CTHUN_ABILITY4_USED" => 3,
        _ => return None,
    })
}

pub(crate) fn delayed_cthun_source(card_id: &str) -> Option<(&'static str, i64)> {
    match card_id {
        RITUAL_OF_CTHUN => Some((RITUAL_OF_CTHUN, 130_281)),
        TENTACLE_LASH => Some((TENTACLE_LASH, 131_262)),
        _ => None,
    }
}

pub(crate) const FOLLOW_THE_FOOTSTEPS: &str = "CAP_002";
pub(crate) const FOLLOW_THE_FOOTSTEPS_DBF: i64 = 127041;
pub(crate) const FOLLOW_PLAYER_ENCHANT: &str = "CAP_101e2";
pub(crate) const FOLLOW_THE_GHOSTS: &str = "CAP_802";
pub(crate) const FOLLOWING_THE_GHOSTS: &str = "CAP_802e1";
pub(crate) const SPOOKY_GHOST: &str = "CAP_802t";
pub(crate) const SHALADRASSIL: &str = "EDR_846";

pub(crate) fn shaladrassil_dream_is_corrupted(id: &str) -> Option<bool> {
    match id {
        "DREAM_01" | "DREAM_02" | "DREAM_03" | "DREAM_04" | "DREAM_05" => Some(false),
        "EDR_846t1" | "EDR_846t2" | "EDR_846t3" | "EDR_846t4" | "EDR_846t5" => Some(true),
        _ => None,
    }
}

/// 具有可观测 `POWERED_UP` 激活条件的手牌卡号。
pub(crate) fn has_hand_power_flag(id: &str) -> bool {
    let face = strip_set_prefix(id);
    uses_entity_battlecry_flag(face)
        || matches!(
            face,
            "BT_115" | "WC_803" | SCORCHFIST_SCHOLAR | SHALADRASSIL
        )
        || powered_discover_cost_delta(face).is_some()
}

pub(crate) fn uses_entity_battlecry_flag(id: &str) -> bool {
    matches!(id, SPELLCOILER | FIRST_CORRUPTED | UNSTABLE_SPELLCASTER)
}

pub(crate) const SPELLCOILER: &str = "TSC_643";
pub(crate) const FIRST_CORRUPTED: &str = "BE_EVENT_104";
pub(crate) const SCORCHFIST_SCHOLAR: &str = "BE_303";
pub(crate) const UNSTABLE_SPELLCASTER: &str = "CATA_483";

/// These triggers can create a card in the other player's hand.
pub(crate) fn trigger_generates_for_opponent(id: &str) -> bool {
    opponent_trigger_gift_type(id).is_some()
}

pub(crate) fn opponent_trigger_gift_type(id: &str) -> Option<&'static str> {
    match strip_set_prefix(id) {
        "BE_997" => Some("SPELL"),
        "ETC_098t" => Some("WEAPON"),
        _ => None,
    }
}
pub(crate) const SANDS_OF_TIME: &str = "TIME_EVENT_999";
pub(crate) const SANDS_OF_TIME_REWIND: &str = "TIME_EVENT_999t";
pub const GODFREY_ATLAS: &str = "JAIL_509e";
pub const KILJAEDEN_PORTAL: &str = "GDB_145e";
pub const KILJAEDEN_PORTAL_DBF: i64 = 112_362;
pub const SLIME_EM: &str = "CAP_805";
pub const ECTOPLASM: &str = "CAP_805t";
pub const CHATTY_MACAW: &str = "VAC_407";
pub const MYRMIDON: &str = "TID_098";
pub(crate) const CLASH_OF_THE_COLOSSALS: &str = "TID_715";

/// 来源牌公开揭示 `POWERED_UP` 时，所选发现项获得的费用变化。
pub(crate) fn powered_discover_cost_delta(source: &str) -> Option<i64> {
    match strip_set_prefix(source) {
        "WW_404" => Some(-1),
        "RLK_834" => Some(-2),
        _ => None,
    }
}

pub(crate) const RITUAL_OF_EXCESS: &str = "BE_005";
pub(crate) const RITUAL_OF_SUBJUGATION: &str = "BE_090t2";
pub(crate) const PLANTED_EVIDENCE: &str = "REV_313";

/// 安插证据的减费在回合边界失效，即使衍生牌仍留在手中。
pub(crate) fn planted_evidence_discount_active(source: &str, received: i64, current: i64) -> bool {
    strip_set_prefix(source) == PLANTED_EVIDENCE && received > 0 && received == current
}

/// 27.2 补丁在时光之穴重印前已同步调整原版卡面。
const CAVERNS_OF_TIME_UPDATE: i64 = 183_876;

pub(crate) fn is_soot_spewer(card_id: &str) -> bool {
    matches!(card_id, "GVG_123" | "WON_033")
}

pub(crate) fn soot_spewer_had_no_battlecry(card_id: &str, build: Option<i64>) -> bool {
    card_id == "GVG_123" && build.is_some_and(|n| (1..CAVERNS_OF_TIME_UPDATE).contains(&n))
}

/// 该发现效果赋予所选随从的印刷攻血加成。
pub(crate) fn discover_stat_bonus(source: &str, build: Option<i64>) -> Option<[i64; 2]> {
    match strip_set_prefix(source) {
        "OG_311" => {
            let build = build.filter(|&n| n > 0)?;
            Some(if build < CAVERNS_OF_TIME_UPDATE {
                [1, 1]
            } else {
                [2, 2]
            })
        }
        "CFM_940" if build? >= CAVERNS_OF_TIME_UPDATE => Some([1, 2]),
        "WON_350" => Some([1, 2]),
        "WON_333" => Some([2, 2]),
        _ => None,
    }
}

pub(crate) fn discounts_only_casters_gift(source: &str, build: Option<i64>) -> bool {
    match strip_set_prefix(source) {
        CLASH_OF_THE_COLOSSALS | "WON_344" => true,
        "AT_007" => build.is_some_and(|n| n >= CAVERNS_OF_TIME_UPDATE),
        _ => false,
    }
}
pub(crate) const ORION_MANSION_MANAGER: &str = "REV_515";
pub(crate) const VIOLET_TREASUREGILL: &str = "TLC_438";
pub(crate) const AZURE_OATHSTONE: &str = "TIME_852t3";
pub(crate) const ERUPTING_VOLCANO: &str = "CATA_584";
pub(crate) const GODFATHER_KAZAKUS: &str = "CAP_405";
pub(crate) const POTION_OF_PERJURY: &str = "CAP_405t7";

/// 法术卡面直接决定其持续回合数与对应的抉择子牌。
pub(crate) fn kazakus_trial(id: &str) -> Option<(i64, &'static str, u8)> {
    Some(match id {
        "CAP_405tb1" => (132_829, "CAP_405tb1b", 0),
        "CAP_405tb2" => (132_830, "CAP_405tb2b", 1),
        "CAP_405tb3" => (132_831, "CAP_405tb3b", 4),
        _ => return None,
    })
}

/// 衍生令牌家族表（卡扎库斯试炼组件、格里夫塔真假护符、药剂调配与拉法姆家族）。
#[derive(Debug, Clone, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct TokenFamilies {
    #[serde(default)]
    pub(crate) kazakus_trial_components: IndexSet<String>,
    #[serde(default)]
    pub(crate) griftah_amulets: IndexSet<String>,
    #[serde(default)]
    pub(crate) griftah_counterfeits: IndexSet<String>,
    #[serde(default)]
    pub(crate) basic_concoctions: IndexSet<String>,
    #[serde(default)]
    pub(crate) mixed_concoctions: IndexSet<String>,
    #[serde(default)]
    pub(crate) rafaam_family: IndexSet<String>,
    #[serde(default)]
    pub(crate) hand_shifts: IndexMap<String, String>,
    #[serde(default)]
    pub(crate) tome_translations: IndexSet<String>,
    #[serde(default)]
    pub(crate) aya_coin_options: Vec<String>,
    #[serde(default)]
    pub(crate) suspicious_discoverers: IndexSet<String>,
    #[serde(default)]
    pub(crate) creates_on_own_deck_top: IndexSet<String>,
    #[serde(default)]
    pub(crate) deck_generation_sources: IndexSet<String>,
    #[serde(default)]
    pub(crate) fixed_play_hand_cards: IndexMap<String, String>,
    #[serde(default)]
    pub(crate) fixed_trigger_hand_cards: IndexMap<String, String>,
    #[serde(default)]
    pub(crate) fixed_location_hand_cards: IndexMap<String, String>,
}

fn token_families() -> &'static TokenFamilies {
    static TOKENS: OnceLock<TokenFamilies> = OnceLock::new();
    TOKENS.get_or_init(|| {
        #[derive(serde::Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Doc {
            token_families: TokenFamilies,
        }
        serde_json::from_str::<Doc>(include_str!("../../../data/rules/cardFamilies.json"))
            .expect("内置 cardFamilies.json tokenFamilies 解析失败")
            .token_families
    })
}

pub(crate) fn is_kazakus_trial_component(id: &str) -> bool {
    token_families().kazakus_trial_components.contains(id)
}

pub(crate) fn is_kingslayer_whiff_source(id: &str) -> bool {
    static PAIRS: OnceLock<IndexMap<String, String>> = OnceLock::new();
    let pairs = PAIRS.get_or_init(|| {
        #[derive(serde::Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Doc {
            #[serde(default)]
            kingslayer_whiff_pairs: IndexMap<String, String>,
        }
        serde_json::from_str::<Doc>(include_str!("../../../data/rules/cardFamilies.json"))
            .expect("内置 cardFamilies.json kingslayerWhiffPairs 解析失败")
            .kingslayer_whiff_pairs
    });
    pairs.contains_key(strip_set_prefix(id))
}

/// 无 `DREDGE=1` 实体标签但实际执行探底的法术集合（`cardFamilies.json::manualDredge`，对齐 Firestone `MANUAL_DREDGE`）。
pub(crate) fn is_manual_dredge(id: &str) -> bool {
    static SET: OnceLock<indexmap::IndexSet<String>> = OnceLock::new();
    let set = SET.get_or_init(|| {
        #[derive(serde::Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Doc {
            #[serde(default)]
            manual_dredge: indexmap::IndexSet<String>,
        }
        serde_json::from_str::<Doc>(include_str!("../../../data/rules/cardFamilies.json"))
            .expect("内置 cardFamilies.json manualDredge 解析失败")
            .manual_dredge
    });
    set.contains(strip_set_prefix(id))
}

pub(crate) const SHRED_OF_TIME: &str = "TIME_025t";
pub(crate) const MERCH_SELLER: &str = "ETC_111";
pub(crate) const COMMANDER_BEATRIX: &str = "JAIL_397";
pub(crate) const MUG_ZEE: &str = "JAIL_800";
pub(crate) const CAPTURED_ARCHMAGE: &str = "JAIL_974";
pub(crate) const CHAINBREAKER_HOGGER: &str = "JAIL_384";
pub(crate) const CHRONO_LORD_EPOCH: &str = "TIME_714";
pub(crate) const ARCHIMONDE: &str = "GDB_128";
pub(crate) const LYNESSA_SUNSORROW: &str = "LOOT_216";
pub(crate) const XYMOX: &str = "REV_937";
pub(crate) const XYMOX_INFUSED: &str = "REV_937t";
pub(crate) const GRIFTAH_TRUSTED_VENDOR: &str = "VAC_959";
pub(crate) const POTION_BELT: &str = "RLK_569";
pub(crate) const RAITH_VAN_GEIST: &str = "CAP_806";

pub(crate) fn is_relic(id: &str) -> bool {
    matches!(strip_set_prefix(id), "REV_508" | "REV_834" | "REV_943")
}

pub(crate) fn is_griftah_amulet(id: &str, counterfeit: bool) -> bool {
    let families = token_families();
    if counterfeit {
        families.griftah_counterfeits.contains(id)
    } else {
        families.griftah_amulets.contains(id)
    }
}

pub(crate) fn is_basic_concoction(id: &str) -> bool {
    token_families().basic_concoctions.contains(id)
}

pub(crate) fn is_mixed_concoction(id: &str) -> bool {
    token_families().mixed_concoctions.contains(id)
}

pub(crate) fn is_rafaam_family(card: &str) -> bool {
    token_families()
        .rafaam_family
        .contains(strip_set_prefix(card))
}

pub(crate) fn casts_secret_from_deck(id: &str) -> bool {
    matches!(
        strip_set_prefix(id),
        "AV_224" | "REV_826" | "DMF_079" | "BAR_875" | "DRG_252"
    )
}

pub(crate) fn casts_from_deck_on_trigger(id: &str) -> bool {
    matches!(
        strip_set_prefix(id),
        "BAR_875" | "DRG_252" | "AV_290" | "LOOT_414" | "SCH_141"
    )
}

pub(crate) fn casts_shred_of_time_from_deck(id: &str) -> bool {
    matches!(strip_set_prefix(id), "TIME_028" | "TIME_029")
}

pub(crate) const NIGHTMARE_LORD_XAVIUS: &str = "EDR_856";
pub(crate) const BEFUDDLED_SUMMONER: &str = "BE_196";
pub(crate) const COLOSSUS_OF_THE_COLD: &str = "BE_254";
pub(crate) const RUNIC_ADORNMENT: &str = "TTN_845";
pub(crate) const AMBASSADOR_FAELIN: &str = "TSC_067";
pub(crate) const PRINCE_MALCHEZAAR: &str = "KAR_096";
pub(crate) const HIPSTER: &str = "ETC_103";
pub(crate) const REPACKAGE: &str = "TOY_879";
pub(crate) const REPACKAGED_BOX: &str = "TOY_879t";
pub(crate) const ENTOMOLOGIST_TORU: &str = "TLC_841";
pub(crate) const SPECIMEN_JAR: &str = "TLC_841t";
pub(crate) const GEMSTONE_HOARDER: &str = "CATA_897";

pub(crate) fn fixed_drawn_spell_product(source: &str) -> Option<(&'static str, usize)> {
    match source {
        "JAIL_386" => Some(("JAIL_386t", 5)),
        "JAIL_879" => Some(("JAIL_879t", 2)),
        "JAIL_881" => Some(("JAIL_881t", 2)),
        _ => None,
    }
}

pub(crate) const KALDOREI_CULTIVATOR: &str = "TIME_730";
pub(crate) const FIRES_OF_ZIN_AZSHARI: &str = "TSC_944";
pub(crate) const ARCH_VILLAIN_RAFAAM: &str = "DAL_422";
pub(crate) const ARCH_VILLAIN_RAFAAM_CORE: &str = "CORE_DAL_422";
pub(crate) const GOLDEN_KOBOLD: &str = "LOOT_998k";
pub(crate) const GOLDEN_KOBOLD_MANAGER: &str = "VAC_702t4";
pub(crate) const EXPLORER_RAFAAM: &str = "TIME_005t3";
pub(crate) const CURSED_CATACOMBS: &str = "TLC_451";
pub(crate) const BENEVOLENT_BANKER: &str = "WW_384";
pub(crate) const NAIELLE_TRACKING_POWER: &str = "GDB_846hp";
pub(crate) const INTERTWINED_FATE: &str = "TIME_432";
pub(crate) const MOONLIT_GUIDANCE: &str = "DED_002";

pub(crate) fn is_legendary_hand_replacement(id: &str) -> bool {
    matches!(
        strip_set_prefix(id),
        ARCH_VILLAIN_RAFAAM | GOLDEN_KOBOLD | GOLDEN_KOBOLD_MANAGER
    )
}

pub(crate) fn discovers_into_hand_from_deck(card: &str) -> bool {
    // 经典版追踪术从牌库顶三张中抽一张并弃掉其余牌。
    matches!(card, "DS1_184" | "CORE_DS1_184" | NAIELLE_TRACKING_POWER)
        || matches!(
            strip_set_prefix(card),
            EXPLORER_RAFAAM
                | CURSED_CATACOMBS
                | BENEVOLENT_BANKER
                | "CS3_028"
                | "LEG_CS3_028"
                | "DEEP_026"
                | "TTN_487"
        )
}

pub(crate) fn deck_discover_copy_limit(card: &str) -> Option<usize> {
    match card {
        "TTN_430t" | INTERTWINED_FATE => Some(2),
        "TTN_430" | "CS3_015" | "LEG_CS3_015" | "UNG_029" | MOONLIT_GUIDANCE => Some(1),
        _ => None,
    }
}

pub(crate) fn transforms_cards_in_own_deck(id: &str) -> bool {
    matches!(
        strip_set_prefix(id),
        "DRG_062"
            | "EDR_873"
            | "GIL_694"
            | "SW_078"
            | "DMF_108"
            | "VAC_941"
            | FIRES_OF_ZIN_AZSHARI
            | ARCH_VILLAIN_RAFAAM
    )
}

/// 将新建或发现的牌置入己方牌库的效果。
pub(crate) fn creates_on_own_deck_top(card_id: &str) -> bool {
    token_families().creates_on_own_deck_top.contains(card_id)
}

pub(crate) fn is_deck_generation_source(card_id: &str) -> bool {
    token_families()
        .deck_generation_sources
        .contains(strip_set_prefix(card_id))
}
pub const IRIDA_VOID: &str = "JAIL_719e2";
pub(crate) const THISTLE_TEA_SET: &str = "TOY_514";
pub(crate) const NOXIOUS_BRIBE: &str = "JAIL_861";
pub(crate) const FOOLS_GOLD: &str = "DEEP_022";
pub(crate) const VISIONS_OF_DARKNESS: &str = "RLK_816t3";
pub(crate) const EMERGENCY_MEETING: &str = "GDB_119";
pub(crate) const ARCANOMICON: &str = "MEND_505";
pub(crate) const NELLIES_PIRATE_SHIP: &str = "TSC_660t";
pub(crate) const ARCANOMICON_LEYLINES: [&str; 3] = ["MEND_500", "MEND_502", "MEND_504"];
pub(crate) const BREAKOUT_ARCHITECT: &str = "JAIL_123";
pub(crate) const BREAKOUT_DOUBLE_CAST: &str = "JAIL_123e";
pub(crate) const ASTROBIOLOGIST: &str = "GDB_874";
pub(crate) const ASTROBIOLOGIST_EFFECT: &str = "GDB_874e";
pub(crate) const GUITAR_SOLOIST: &str = "ETC_026";
pub(crate) const METROGNOME: &str = "ETC_422";
pub(crate) const PRISMATIC_LENS: &str = "BOT_436";
pub(crate) const SAXOPHONE_SOLOIST: &str = "ETC_358";
pub(crate) const HARMONICA_SOLOIST: &str = "ETC_028";
pub(crate) const PERJURY: &str = "MAW_018";
pub(crate) const LOCK_AND_LOAD_EFFECT: &str = "AT_061e";

pub(crate) fn player_generator_sources(effect: &str) -> &'static [&'static str] {
    match effect {
        ASTROBIOLOGIST_EFFECT => &[ASTROBIOLOGIST],
        "UNG_916e" => &["UNG_916"],
        LOCK_AND_LOAD_EFFECT => &["AT_061", "CORE_AT_061", "WON_023"],
        _ => &[],
    }
}

pub(crate) const DARK_GIFT_PROXY: &str = "EDR_102t";
pub(crate) const NIGHTMARE_FUEL: &str = "EDR_528";
pub(crate) const MERITHRA_OF_THE_DREAM: &str = "CATA_140";

pub(crate) fn discovers_at_remaining_mana(id: &str) -> bool {
    matches!(strip_set_prefix(id), "TLC_461" | "YOP_029")
}

pub(crate) const GRACE_OF_THE_HIGHFATHER: &str = "TTN_745";
pub(crate) const MOMENT_OF_DISCOVERY: &str = "TOY_700t";
pub(crate) const INFEST_THE_SCULLERY: &str = "JAIL_200";
pub(crate) const EMERALD_PORTAL: &str = "EDR_445pt3";

pub(crate) fn discovers_at_resolved_cost(id: &str) -> bool {
    discovers_at_remaining_mana(id) || matches!(id, GRACE_OF_THE_HIGHFATHER | MOMENT_OF_DISCOVERY)
}

pub(crate) const FLAMESPITTER: &str = "BE_552";
pub(crate) const BWONSAMDI: &str = "TIME_619t";

pub(crate) fn grants_bwonsamdi_boon(id: &str) -> bool {
    matches!(id, "TIME_619" | "TIME_619t2")
}

pub(crate) fn is_bwonsamdi_player_boon(id: &str) -> bool {
    matches!(id, "TIME_619e" | "TIME_619e2" | "TIME_619e3")
}
pub(crate) const YSHAARJ_TITAN_BANE: &str = "BE_784";
/// 追踪入场后已打出符文种类的死亡骑士地标。
pub(crate) const ULDIR_QUARANTINE: &str = "BE_780";
pub(crate) const BROODQUEEN_SHAKAR: &str = "BE_565";
pub(crate) const BROODQUEEN_SHAKAR_EFFECT: &str = "BE_565e";
pub(crate) const SUNDANCER: &str = "BE_152";
pub(crate) const RECKLESS_DETECTIVE: &str = "JAIL_447";
pub(crate) const RECKLESS_DETECTIVE_DBF: i64 = 126_479;
pub(crate) const FERAL_GIBBERER: &str = "LOOT_218";
pub(crate) const PRIMAL_SABRETOOTH: &str = "TLC_247";
pub(crate) const TINKER: &str = "BE_553";
pub(crate) const OVERDRIVE: &str = "BE_553t";
pub(crate) const AMIRDRASSIL: &str = "FIR_907";
pub(crate) const GORGONZORMU: &str = "VAC_955";
pub(crate) const DELICIOUS_CHEESE: &str = "VAC_955t";
pub(crate) const SWARM_OF_LIGHTBUGS: &str = "WW_052";
pub(crate) const LIGHTBUG: &str = "WW_052t";
pub(crate) const BOTTLED_LIGHTBUGS: &str = "WW_052t2";
pub(crate) const LIGHTBUG_BOTTLE_TAG: &str = "HM_LIGHTBUG_BOTTLE";
pub(crate) const REPLICATING_SPORE: &str = "GDB_234t";
pub(crate) const ARCHAEDAS: &str = "BE_055";
pub(crate) const BLOODSCALP_STRATEGIST: &str = "TRL_349";
pub(crate) const THE_PRIMUS: &str = "TTN_737";
pub(crate) const ULUU: &str = "GDB_854";
pub(crate) const ARCHAEDAS_HAMMER: &str = "BE_055t";
pub(crate) const FINS_BEYOND_TIME: &str = "TIME_706";
pub(crate) const FINS_HAND_SWAP: &str = "TIME_706e3";
pub(crate) const AMALGAM_OF_THE_DEEP: &str = "TSC_069";
pub(crate) const NAGALING: &str = "TSC_052t";
pub(crate) const SWAMPQUEEN_HAGATHA: &str = "DAL_431";
pub(crate) const DREAMPLANNER_ZEPHRYS: &str = "WORK_027";
pub(crate) const JADE_GUARDIANS: &str = "JAIL_474";
pub(crate) const FRANTIC_FORGER: &str = "JAIL_986";
pub(crate) const ZEPHRYS_TOURS: [(&str, &str); 3] = [
    ("WORK_027t1", "zephrysModestTour"),
    ("WORK_027t2", "zephrysExtravagantTour"),
    ("WORK_027t3", "zephrysHecticTour"),
];

pub(crate) fn zephrys_tour_id(id: &str) -> Option<&'static str> {
    ZEPHRYS_TOURS
        .into_iter()
        .find_map(|(tour, _)| (tour == id).then_some(tour))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PublicHandEffect {
    Fixed,
    SizedCopy {
        gigantic: bool,
    },
    DefeatedMinionCopy,
    OnyxiaMinion,
    SinestraSpell,
    Assembly {
        selected_half: Option<u8>,
    },
    FabledBundle(Option<std::num::NonZeroI64>),
    Overdrive,
    BreakoutSpell,
    MerithraDiscount,
    FranticForgerSpell {
        remaining_mana: i64,
    },
    /// Two-mana plays already paid for but still awaiting their first Zone publication.
    JadeGuardians {
        unpublished_payments: u8,
    },
    FixedDiscount(i64),
    RepeatableSpell,
    AmalgamTribe,
    Gallywix {
        copied_from: Option<std::num::NonZeroI64>,
    },
}

pub(crate) fn public_hand_effect(id: &str) -> Option<PublicHandEffect> {
    let base = strip_set_prefix(id);
    if fixed_location_hand_card(base).is_some() {
        return Some(PublicHandEffect::Fixed);
    }
    match base {
        "UNG_809" | "END_025e" | "CATA_561" | "CATA_585" | GORGONZORMU => {
            Some(PublicHandEffect::Fixed)
        }
        MUROZOND => Some(PublicHandEffect::FabledBundle(None)),
        "CATA_780t" | "CATA_155t" | "CATA_155t1" => Some(PublicHandEffect::OnyxiaMinion),
        "CATA_154t" | "CATA_154t1" | "CATA_158t" => Some(PublicHandEffect::SinestraSpell),
        _ => None,
    }
}

pub(crate) fn fixed_public_hand_card(source: &str) -> Option<&'static str> {
    let id = strip_set_prefix(source);
    if id == GORGONZORMU {
        return Some(DELICIOUS_CHEESE);
    }
    fixed_location_hand_card(id)
        .or_else(|| fixed_trigger_hand_card(id))
        .or_else(|| fixed_play_hand_card(id))
}

pub(crate) fn fixed_location_hand_card(source: &str) -> Option<&'static str> {
    token_families()
        .fixed_location_hand_cards
        .get(strip_set_prefix(source))
        .map(String::as_str)
}

pub(crate) fn fixed_trigger_hand_card(source: &str) -> Option<&'static str> {
    token_families()
        .fixed_trigger_hand_cards
        .get(strip_set_prefix(source))
        .map(String::as_str)
}

/// Fixed hand products whose creation is bound to a POWER inside the source's PLAY.
pub(crate) fn fixed_play_hand_card(source: &str) -> Option<&'static str> {
    token_families()
        .fixed_play_hand_cards
        .get(strip_set_prefix(source))
        .map(String::as_str)
}

/// 开局幸运币（后手判定）。
///
/// 经典 id 是 `GAME_005`；各资料片有皮肤变体（`REV_COIN2` / `TLC_COIN1` /
/// `JAIL_EVENT_COIN` …）。不认附魔 `GAME_005e`、剧情多枚币。
#[must_use]
pub fn is_the_coin(card_id: &str) -> bool {
    if card_id.is_empty() {
        return false;
    }
    let id = strip_set_prefix(card_id);
    // The Alexstrasza skin has a second segment before COIN.
    if matches!(id, "GAME_005" | "DFT_ALEX_COIN1") {
        return true;
    }
    coin_re().is_match(id)
}

/// 幸运币皮肤的卡号形状：`<系列>_COIN[n]` / `<系列>_EVENT_COIN[n]`（数字可省，系列段以字母开头；大小写不敏感）。
fn coin_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)^(?:[A-Z][A-Z0-9]*_)(?:EVENT_)?COIN\d*$").expect("内置正则必然可编译")
    })
}

/// 把一组 id 展成多键集合（每个 id 的 [`crate::card_id::card_id_lookup_keys`] 求并，保序去重）。
///
/// 手牌具名池（`hm_core::rules::hand_pools`）与卡库的 Firestone 分组判定共用。
#[must_use]
pub fn group_id_set<S: AsRef<str>>(ids: &[S]) -> indexmap::IndexSet<String> {
    let mut out = indexmap::IndexSet::new();
    for id in ids {
        for key in card_id_lookup_keys(id.as_ref()) {
            out.insert(key);
        }
    }
    out
}

/// This Deathrattle fills the other player’s hand exclusively with Coins.
pub(crate) const TIMELESS_CHEST: &str = "TIME_713t";
pub(crate) const MUROZOND: &str = "TOT_332";
pub(crate) const DEJA_VU: &str = "TIME_039";
pub(crate) const SHATTERED_REFLECTIONS: &str = "DEEP_025";
pub(crate) const ALTER_TIME: &str = "TIME_857";
pub(crate) const ELEMENTAL_OF_MADNESS: &str = "BE_870";
pub(crate) const AYA: &str = "JAIL_504";
pub(crate) const GALLYWIX: &str = "GVG_028";
pub(crate) const GALLYWIX_COIN: &str = "GVG_028t";
pub(crate) const MAGIC_WISDOMBALL: &str = "TOY_373t";
pub(crate) const AGENT_OF_THE_OLD_ONES: &str = "CATA_200";
pub(crate) const TRANSMOGRIFIER: &str = "DRG_092";
pub(crate) const CHALK_ARTIST: &str = "TOY_388";
pub(crate) const HUNGERING_ANCIENT: &str = "EDR_494";
pub(crate) const HUNGERING_ANCIENT_FEED: &str = "EDR_494e";
pub(crate) const SAVORY_DEVIATE_DELIGHT: &str = "WC_017";
pub(crate) const ALARASHI: &str = "EDR_493";
pub(crate) fn aya_coin_options() -> &'static [String] {
    token_families().aya_coin_options.as_slice()
}

pub(crate) fn aya_coin_variant(card_id: &str) -> Option<&'static str> {
    let base = strip_set_prefix(card_id);
    aya_coin_options()
        .iter()
        .find(|id| id.as_str() == base)
        .map(String::as_str)
}

/// Al’Akir, Lord of Storms.
pub const ALAKIR_LORD_OF_STORMS: &str = "CATA_153";
/// Scion of Insight.
pub const SCION_OF_INSIGHT: &str = "BE_298";

pub(crate) fn attack_pool_creator(id: &str) -> Option<&'static str> {
    match strip_set_prefix(id) {
        ELEMENTAL_OF_MADNESS => Some(ELEMENTAL_OF_MADNESS),
        ALAKIR_LORD_OF_STORMS => Some(ALAKIR_LORD_OF_STORMS),
        _ => None,
    }
}

pub(crate) fn is_ivory_knight(id: &str) -> bool {
    matches!(id, "KAR_057" | "CORE_KAR_057" | "WON_045")
}

/// 为控制者发现并在对手猜中时给予复制的悬疑系随从。
pub(crate) fn suspicious_discoverer(id: &str) -> Option<&'static str> {
    token_families()
        .suspicious_discoverers
        .get(id)
        .map(String::as_str)
}

#[cfg(test)]
mod tests {
    // `strip_set_prefix` / `card_id_lookup_keys` 经 `super` 取的是重导出（定义在 hm-contract）：这两条锁的是
    // 宿主路径 `hm_core::card_id::…` 仍指向同一口径；逐值向量在 hm-contract `card_id::tests`。
    use super::{card_id_lookup_keys, is_the_coin, strip_set_prefix};

    #[test]
    fn strips_core_and_van_case_insensitively() {
        assert_eq!(strip_set_prefix("CORE_EX1_609"), "EX1_609");
        assert_eq!(strip_set_prefix("core_EX1_609"), "EX1_609");
        assert_eq!(strip_set_prefix("VAN_EX1_609"), "EX1_609");
        assert_eq!(strip_set_prefix("EX1_609"), "EX1_609");
        assert_eq!(strip_set_prefix("CORE"), "CORE");
        assert_eq!(strip_set_prefix(""), "");
        // 只剥一次，不循环剥
        assert_eq!(strip_set_prefix("CORE_VAN_X"), "VAN_X");
    }

    #[test]
    fn recognizes_coin_skins_only() {
        assert!(is_the_coin("GAME_005"));
        assert!(is_the_coin("CORE_GAME_005"));
        assert!(is_the_coin("REV_COIN2"));
        assert!(is_the_coin("TLC_COIN1"));
        assert!(is_the_coin("JAIL_EVENT_COIN"));
        assert!(is_the_coin("DFT_ALEX_COIN1"));
        assert!(!is_the_coin("GAME_005e"));
        assert!(!is_the_coin(""));
        assert!(!is_the_coin("COIN"));
        assert!(!is_the_coin("_COIN"));
    }

    #[test]
    fn lookup_keys_dedupe_and_keep_order() {
        assert_eq!(
            card_id_lookup_keys("EX1_609"),
            vec!["EX1_609", "CORE_EX1_609", "VAN_EX1_609"]
        );
        assert_eq!(
            card_id_lookup_keys("CORE_EX1_609"),
            vec!["CORE_EX1_609", "EX1_609", "VAN_EX1_609"]
        );
        assert!(card_id_lookup_keys("").is_empty());
    }
}
