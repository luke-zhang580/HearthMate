//! cardId 归一化。
//!
//! 系列前缀剥除与多键查找统一使用本模块重导出的函数，避免调用方自造归一化口径。
//!
//! [`crate::card_id::strip_set_prefix`] / [`crate::card_id::card_id_lookup_keys`]
//! 定义在 [`hm_contract::card_id`]（纯函数、可编到 wasm32），这里重导出。
//! 宿主经 `hm_core::card_id` 调用，`hm-ui` 直接调用 hm-contract 中的同一实现。
//! 逐值用例在 hm-contract `card_id::tests`，本模块的同名用例验证重导出仍遵循同一口径。

use std::sync::OnceLock;

use regex::Regex;

pub use hm_contract::card_id::{card_id_lookup_keys, mixed_case_core_alias, strip_set_prefix};

/// Public enchantments that identify a recurring hand transformation.
/// The Imposters' separate keyword enchantments do not establish a new form.
pub(crate) const HAND_SHIFTS: [(&str, &str); 8] = [
    ("OG_123e", "OG_123"),
    ("LOOT_104e", "LOOT_104"),
    ("UNG_929e", "UNG_929"),
    ("WON_026e", "WON_026"),
    ("WON_039e", "WON_039"),
    ("WON_077e", "WON_077"),
    ("GIL_142e", "GIL_142"),
    ("TTN_741e", "TTN_741"),
];

pub(crate) fn hand_shift_enchantment(buff: &str) -> Option<&'static str> {
    HAND_SHIFTS
        .iter()
        .find(|(enchantment, _)| *enchantment == buff)
        .map(|(_, card)| *card)
}

/// A StarCraft hero currently in play unlocks its faction even in a deck without faction cards.
pub(crate) fn starcraft_hero(id: &str) -> Option<&'static str> {
    match strip_set_prefix(id) {
        "SC_004" => Some("SC_004"),
        "SC_400" => Some("SC_400"),
        "SC_754" => Some("SC_754"),
        _ => None,
    }
}

pub const YOGG_ASCENT: &str = "BE_009t3";
pub const MOON_BLESSING: &str = "EDR_449p";
pub(crate) const TEMPORARY_TAG: &str = "TEMPORARY";

/// One-turn enchantments that grant a fresh Discover when a specific hand card is played.
pub(crate) fn followup_discover(enchantment: &str) -> Option<(&'static str, &'static str)> {
    match enchantment {
        "GDB_136e" => Some(("GDB_136", "pop.followupSpellDiscount")),
        "TTN_317e" => Some(("TTN_317", "pop.followupNature")),
        "CAP_002e" => Some(("CAP_002", "pop.followupStealth")),
        "SCH_507e" => Some(("SCH_507", "pop.followupSpellOne")),
        "NX2_029e" => Some(("NX2_029", "pop.followupTaunt")),
        _ => None,
    }
}

/// Held cards whose conditional Battlecry can be read from POWERED_UP.
pub(crate) fn has_hand_power_flag(id: &str) -> bool {
    matches!(strip_set_prefix(id), "BT_115" | "WC_803")
}

/// These triggers can create a card in the other player's hand.
pub(crate) fn trigger_generates_for_opponent(id: &str) -> bool {
    matches!(strip_set_prefix(id), "BE_997" | "ETC_098t")
}

/// Every card received directly from these effects is temporary.
pub(crate) fn creates_temporary_hand_card(id: &str) -> bool {
    matches!(
        strip_set_prefix(id),
        "BT_006" | "GDB_723" | "MIS_104" | "TID_707" | "TLC_449"
    )
}
pub(crate) const SANDS_OF_TIME: &str = "TIME_EVENT_999";
pub(crate) const SANDS_OF_TIME_REWIND: &str = "TIME_EVENT_999t";
pub const GODFREY_ATLAS: &str = "JAIL_509e";
pub const SLIME_EM: &str = "CAP_805";
pub const ECTOPLASM: &str = "CAP_805t";
pub const CHATTY_MACAW: &str = "VAC_407";
pub const MYRMIDON: &str = "TID_098";
pub(crate) const CLASH_OF_THE_COLOSSALS: &str = "TID_715";

/// Reduction on cards generated for the source's controller, independent of turn and board state.
pub(crate) fn permanent_generation_discount(source: &str) -> Option<i64> {
    match strip_set_prefix(source) {
        "GDB_136" | "GIL_836" | "LOE_006" | "TIME_613" | "WON_056" => Some(1),
        "AV_710" | "EDR_270" | "END_015" | "GDB_844" | "JAIL_328" | "JAIL_407" | "JAIL_458t4"
        | "JAIL_706" | "MEND_045" | "RLK_215" | "TTN_716" | "UNG_941" => Some(2),
        "GDB_862" | "GVG_003" | "TIME_000" | "TTN_076t" => Some(3),
        _ => None,
    }
}

pub(crate) fn discounts_only_casters_gift(source: &str) -> bool {
    matches!(
        strip_set_prefix(source),
        CLASH_OF_THE_COLOSSALS | "AT_007" | "WON_344"
    )
}
pub(crate) const ORION_MANSION_MANAGER: &str = "REV_515";
pub(crate) const VIOLET_TREASUREGILL: &str = "TLC_438";
pub(crate) const SHRED_OF_TIME: &str = "TIME_025t";
pub(crate) const MERCH_SELLER: &str = "ETC_111";
pub(crate) const COMMANDER_BEATRIX: &str = "JAIL_397";
pub(crate) const MUG_ZEE: &str = "JAIL_800";
pub(crate) const CAPTURED_ARCHMAGE: &str = "JAIL_974";
pub(crate) const CHAINBREAKER_HOGGER: &str = "JAIL_384";
pub(crate) const CHRONO_LORD_EPOCH: &str = "TIME_714";
pub(crate) const RAITH_VAN_GEIST: &str = "CAP_806";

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
pub(crate) const ACADEMIC_ESPIONAGE: &str = "BOT_087";
pub(crate) const AGENCY_ESPIONAGE: &str = "WORK_004";
pub(crate) const RUNIC_ADORNMENT: &str = "TTN_845";
pub(crate) const COSMIC_MANIFESTATIONS: &str = "JAIL_892";

pub(crate) fn tripwire_product(source: &str) -> Option<&'static str> {
    match source {
        "JAIL_879" => Some("JAIL_879t"),
        "JAIL_881" => Some("JAIL_881t"),
        _ => None,
    }
}

pub(crate) const KALDOREI_CULTIVATOR: &str = "TIME_730";

pub(crate) fn transforms_cards_in_own_deck(id: &str) -> bool {
    matches!(
        strip_set_prefix(id),
        "DRG_062" | "EDR_873" | "GIL_694" | "SW_078" | "DMF_108" | "VAC_941"
    )
}

pub(crate) fn is_deck_generation_source(card_id: &str) -> bool {
    matches!(
        card_id,
        ACADEMIC_ESPIONAGE | AGENCY_ESPIONAGE | COSMIC_MANIFESTATIONS
    )
}
pub const IRIDA_VOID: &str = "JAIL_719e2";
pub(crate) const NOXIOUS_BRIBE: &str = "JAIL_861";
pub(crate) const ARCANOMICON: &str = "MEND_505";
pub(crate) const ARCANOMICON_LEYLINES: [&str; 3] = ["MEND_500", "MEND_502", "MEND_504"];
pub(crate) const BREAKOUT_ARCHITECT: &str = "JAIL_123";
pub(crate) const BREAKOUT_DOUBLE_CAST: &str = "JAIL_123e";
pub(crate) const ASTROBIOLOGIST: &str = "GDB_874";
pub(crate) const ASTROBIOLOGIST_EFFECT: &str = "GDB_874e";
pub(crate) const DARK_GIFT_PROXY: &str = "EDR_102t";
pub(crate) const NIGHTMARE_FUEL: &str = "EDR_528";
pub(crate) const MERITHRA_OF_THE_DREAM: &str = "CATA_140";

pub(crate) fn discovers_at_remaining_mana(id: &str) -> bool {
    matches!(strip_set_prefix(id), "TLC_461" | "YOP_029")
}

/// These spells set their selected hand card to zero without a turn limit.
pub(crate) fn sets_discovered_card_free(id: &str) -> bool {
    matches!(id, "WW_001t3" | "WW_001t9" | "WW_001t14" | "REV_951t")
}

pub(crate) fn generates_one_mana_cards(id: &str) -> bool {
    matches!(
        strip_set_prefix(id),
        "BE_090t2"
            | "CATA_153"
            | "CATA_527t2"
            | "GDB_301"
            | "TLC_334"
            | "TOY_037"
            | "WW_415"
            | ACADEMIC_ESPIONAGE
            | AGENCY_ESPIONAGE
    )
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
pub(crate) const BROODQUEEN_SHAKAR: &str = "BE_565";
pub(crate) const BROODQUEEN_SHAKAR_EFFECT: &str = "BE_565e";
pub(crate) const SUNDANCER: &str = "BE_152";
pub(crate) const SUNS_BLESSING: &str = "BE_152t";
pub(crate) const TINKER: &str = "BE_553";
pub(crate) const OVERDRIVE: &str = "BE_553t";
pub(crate) const SPAWNING_POOL: &str = "SC_000";
pub(crate) const GORGONZORMU: &str = "VAC_955";
pub(crate) const DELICIOUS_CHEESE: &str = "VAC_955t";
pub(crate) const ARCHAEDAS: &str = "BE_055";
pub(crate) const BLOODSCALP_STRATEGIST: &str = "TRL_349";
pub(crate) const ARCHAEDAS_HAMMER: &str = "BE_055t";
pub(crate) const FINS_BEYOND_TIME: &str = "TIME_706";
pub(crate) const FINS_HAND_SWAP: &str = "TIME_706e3";
pub(crate) const AMALGAM_OF_THE_DEEP: &str = "TSC_069";
pub(crate) const SCHOOL_TEACHER: &str = "TSC_052";
pub(crate) const NAGALING: &str = "TSC_052t";
pub(crate) const DREAMPLANNER_ZEPHRYS: &str = "WORK_027";
pub(crate) const JADE_GUARDIANS: &str = "JAIL_474";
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
    OnyxiaMinion,
    SinestraSpell,
    Assembly {
        selected_half: Option<u8>,
    },
    FabledBundle(Option<std::num::NonZeroI64>),
    Overdrive,
    BreakoutSpell,
    MerithraDiscount,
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
    match strip_set_prefix(id) {
        "UNG_809" | "END_025e" | "CATA_561" | "CATA_585" | SPAWNING_POOL | GORGONZORMU => {
            Some(PublicHandEffect::Fixed)
        }
        MUROZOND => Some(PublicHandEffect::FabledBundle(None)),
        "CATA_780t" | "CATA_155t" | "CATA_155t1" => Some(PublicHandEffect::OnyxiaMinion),
        "CATA_154t" | "CATA_154t1" | "CATA_158t" => Some(PublicHandEffect::SinestraSpell),
        _ => None,
    }
}

pub(crate) fn fixed_public_hand_card(source: &str) -> Option<&'static str> {
    match strip_set_prefix(source) {
        SUNDANCER => Some(SUNS_BLESSING),
        SPAWNING_POOL => Some("SC_010"),
        GORGONZORMU => Some(DELICIOUS_CHEESE),
        id => fixed_play_hand_card(id),
    }
}

/// Fixed hand products whose creation is bound to a POWER inside the source's PLAY.
pub(crate) fn fixed_play_hand_card(source: &str) -> Option<&'static str> {
    match strip_set_prefix(source) {
        ARCHAEDAS => Some(ARCHAEDAS_HAMMER),
        SCHOOL_TEACHER => Some(NAGALING),
        "CAP_107" => Some("CAP_107t"),
        _ => None,
    }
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
pub(crate) const ALARASHI: &str = "EDR_493";
pub(crate) const AYA_COIN_OPTIONS: [&str; 3] = ["JAIL_504t", "JAIL_504t2", "JAIL_504t3"];

pub(crate) fn aya_coin_variant(card_id: &str) -> Option<&'static str> {
    AYA_COIN_OPTIONS
        .into_iter()
        .find(|id| *id == strip_set_prefix(card_id))
}

/// CardDefs FORGES_INTO. Eulogizer links its forged form with COLLECTION_RELATED_CARD_DATABASE_ID.
pub(crate) fn forged_variant(card_id: &str) -> Option<&'static str> {
    Some(match strip_set_prefix(card_id) {
        "DEEP_024" => "DEEP_024t",
        "DEEP_027" => "DEEP_027t",
        "TTN_039" => "TTN_039t",
        "TTN_042" => "TTN_042t",
        "TTN_076" => "TTN_076t",
        "TTN_302" => "TTN_302t",
        "TTN_430" => "TTN_430t",
        "TTN_457" => "TTN_457t",
        "TTN_458" => "TTN_458t",
        "TTN_477" => "TTN_477t1",
        "TTN_490" => "TTN_490t",
        "TTN_724" | "TTN_724t" => "TTN_724t",
        "TTN_730" => "TTN_730t",
        "TTN_753" => "TTN_753t",
        "TTN_801" => "TTN_801t",
        "TTN_855t" => "TTN_855",
        "TTN_865" => "TTN_865t",
        "TTN_951" => "TTN_951t",
        "YOG_502" => "YOG_502t",
        "YOG_525" => "YOG_525t",
        _ => return None,
    })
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
