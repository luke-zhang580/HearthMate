//! Tracker 与规则表的接口，具体实现位于 `tracker::rules_impl`。
//!
//! [`RulesProvider`] 查询奥秘、Oracle、声明式池与协同白名单，并提供基于这些查询的计数默认实现。
//! [`CounterTable`] 对应规则文件的表名；来源卡和附魔条件按各表明确登记的证据判断。
//! 抽牌池、生成池与联动规则直接使用规则层类型，不另造字段投影。
//!
//! 卡面纯匹配直接调用 `crate::rules` 的自由函数；卡库计数与会话迁移留在 tracker 各自模块。
//! [`NoRules`] 为缺少规则的调用方提供空实现，不构造候选或推断额外事实。

use indexmap::IndexMap;

use crate::cards_db::CardData;
use crate::rules::deck_affect::DeckAffectRule;
use crate::rules::deck_model::SideboardKind;
use crate::rules::gen_pool::GenPoolFilter;
use crate::rules::highlights::HighlightRule;
use crate::rules::pools::{DeckListRule, DrawPoolFilter, HandCondition};
use hm_contract::types::OracleKind;

use super::model::GraveEntry;

use crate::rules::pools::PoolKind;
use crate::rules::secrets::{SecretTrigger, SecretTriggerCtx, SecretTriggerInfo};
use crate::rules::special_counters::PlayerCounterTagKind;

/// 计数器规则表和衍生物表的名称。
///
/// 变体对应规则 JSON 的表名，规则层按同名键查
/// `data/rules/specialCounters.json`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CounterTable {
    DragonCounterCards,
    ExcavateCounterCards,
    CorpseCounterCards,
    SchoolCounterCards,
    CthunCounterCards,
    CthunShatteredCounterCards,
    JadeCounterCards,
    GalakrondCounterCards,
    PogoCounterCards,
    WatchPostCards,
    WatchPostCounterCards,
    LibramCards,
    LibramCounterCards,
    RelicCards,
    RelicCounterCards,
    AbyssalCounterCards,
    AbyssalCurseTokens,
    SpellsPlayedCounterCards,
    SecretsTriggeredCounterCards,
    ComboCounterCards,
    OtherClassCounterCards,
    ShuffledCounterCards,
    DiscoverCounterCards,
    HeroAttackCounterCards,
    ElementalStreakCounterCards,
    LocationsUsedCounterCards,
    DamageOnTurnCounterCards,
    DragonsSummonedCounterCards,
    PiratesSummonedCounterCards,
    TreantTokenIds,
    TreantCounterCards,
    TreantDeadCounterCards,
    EarthenGolemIds,
    EarthenGolemCounterCards,
    VolatileSkeletonIds,
    VolatileSkeletonCounterCards,
    ElwynnBoarIds,
    ChaoticTendrilIds,
    ChaoticTendrilCounterCards,
    CeaselessCounterCards,
    DragonsInHandCounterCards,
    NotInDeckCounterCards,
    OverloadGameCounterCards,
    SpellManaCounterCards,
    LibramReductionCounterCards,
    ImbueCounterCards,
    StarshipCounterCards,
    HeraldCounterCards,
    KindredCounterCards,
    RafaamTokenIds,
    RafaamCounterCards,
    CthunAbilityCounterCards,
    DiedAllCounterCards,
    BloodRunesCounterCards,
    VoidSoulIds,
    VoidSoulCounterCards,
    CapturedArchmageIds,
    YsondreIds,
    BigSpellsCounterCards,
    ProtossSpellIds,
    ColossusCounterCards,
    DeathwingDiscountEnchantments,
    DeathwingCounterCards,
    FriendlyAttacksCounterCards,
    BeastsSummonedCounterCards,
    GolakkaIds,
    KiljaedenPortalIds,
    KiljaedenIds,
    TargetSpellsCounterCards,
    AmountHealedCounterCards,
    AstralAutomatonEnchantments,
    AstralAutomatonCounterCards,
    JadeDisplayEnchantments,
    JadeDisplayCounterCards,
    RecruitAttackEnchantments,
    RecruitHealthEnchantments,
    RecruitBuffCounterCards,
    ProtossDiscountEnchantments,
    ProtossDoubleDiscountCreators,
    ProtossCounterCards,
    AshalonEnchantments,
    LeylineCostEnchantments,
    LeylineCounterCards,
    /// 英雄技能次数计数的激活牌。
    HeroPowerCounterCards,
    /// 友方随从阵亡计数的激活牌。
    DiedCounterCards,
    /// 本回合连击牌计数的激活牌：亚基巨怪。
    ComboThisTurnCounterCards,
    /// 敌方英雄本回合受击计数的激活牌：狡诈的郊狼。
    EnemyHeroHitsCounterCards,
    /// 亡语随从召唤计数的激活牌（`BE_017`）。
    DeathrattleSummonsCounterCards,
    /// 随从花费法力计数的激活牌（`BE_784`）。
    MinionManaCounterCards,
    /// 四古神（各 4 项技能，`titanMax` 取 4）。
    OldGodIds,
    /// 弃牌数计数的激活牌：地狱公爵 / 鲜血女王。
    DiscardedCounterCards,
    /// 邪能法术数计数的激活牌：贪婪的邪能钓鱼者。
    FelSpellsCounterCards,
    /// 雷弗拉尔，恶念巨蛛：值表兼协同表。
    RenferalIds,
    /// 塔雅·陆行本体：对手打出过她时对手侧动物伙伴计数自动显示（Q17）。
    TalyaIds,
    /// 锐目侦察兵：牌库顶单张候选的查询卡。
    LookoutIds,
    /// 「替换此后的动物伙伴」三张（驯服宠物 / 迁徙的雷象 / 自由漫步）：`SUB_SPELL_END` 的 `CATAFX_TamePet_Reveal_*` 来源卡。
    AnimalCompanionUpgradeIds,
    /// 动物伙伴计数的激活牌：会召唤动物伙伴的牌 + 升级三张 + 塔雅。
    AnimalCompanionCounterCards,
    /// 2 费打出计数的激活牌：青玉守卫 / 玉莲帮捣蛋鬼（HDT `CardsPlayedFor2ManaCounter.RelatedCards`）。
    TwoManaCounterCards,
    DarkGiftsCounterCards,
    DarkGiftTokenIds,
    DarkGiftEnchantmentIds,
    WindrunnerSistersIds,
    BashanaIds,
    BashanaTreantIds,
    StarshipsLaunchedCounterCards,
    ColossusOfTheColdIds,
    CthunCostCounterCards,
    TentacleLashIds,
    SpellweaversBrillianceIds,
    DamageTakenThisTurnCounterCards,
    TableFlipIds,
    QueensguardCounterCards,
    HeroPowerDamageCounterCards,
    TotemsSummonedCounterCards,
    OutcastCounterCards,
    ChainedGuardianIds,
    PlagueTokenIds,
    WeaponsEquippedCounterCards,
    FrostSpellsCounterCards,
    FleshGiantIds,
    GardensGraceIds,
    ShirvallahIds,
    LightrayIds,
    ThirstyDrifterIds,
    OverloadCardsPlayedCounterCards,
    OverdraftIds,
    SpellsOnFriendlyCounterCards,
    NonClassAddedCounterCards,
    DamageToOppThisTurnCounterCards,
    BolnerIds,
    BonelordFrostwhisperIds,
    HodirIds,
    HodirEnchantmentIds,
    FreebirdIds,
    KaelthasIds,
    CrashOfThunderIds,
    CthunBodyIds,
    JadeGolemTokenIds,
    RecruitTokenIds,
    AsteroidTokenIds,
    AnimalCompanionBaseTokens,
    AnachronosIds,
    AnachronosEnchantmentIds,
    RuniGuardianIds,
    RuniGuardianEnchantmentIds,
    ElizaGorebladeIds,
    ElizaGorebladeEnchantmentIds,
    AzalinaSoulseverIds,
    BonelordEnchantmentIds,
    ProtossTempDiscountEnchantments,
    MenagerieCounterCards,
    HolyCounterCards,
    AnimalCompanionSummonCards,
    DiscoverOppRelevantCards,
}

impl CounterTable {
    /// 规则 JSON（`data/rules/specialCounters.json` 的 `tables` 键）里的表名。
    ///
    /// 与 `crate::rules::special_counters::COUNTER_TABLE_NAMES` 同集同序；
    /// 两边的一致性由 `crate::tracker::rules_impl` 的用例锁住。
    #[must_use]
    pub fn as_key(self) -> &'static str {
        use CounterTable as T;
        match self {
            T::DragonCounterCards => "DRAGON_COUNTER_CARDS",
            T::ExcavateCounterCards => "EXCAVATE_COUNTER_CARDS",
            T::CorpseCounterCards => "CORPSE_COUNTER_CARDS",
            T::SchoolCounterCards => "SCHOOL_COUNTER_CARDS",
            T::CthunCounterCards => "CTHUN_COUNTER_CARDS",
            T::CthunShatteredCounterCards => "CTHUN_SHATTERED_COUNTER_CARDS",
            T::JadeCounterCards => "JADE_COUNTER_CARDS",
            T::GalakrondCounterCards => "GALAKROND_COUNTER_CARDS",
            T::PogoCounterCards => "POGO_COUNTER_CARDS",
            T::WatchPostCards => "WATCH_POST_CARDS",
            T::WatchPostCounterCards => "WATCH_POST_COUNTER_CARDS",
            T::LibramCards => "LIBRAM_CARDS",
            T::LibramCounterCards => "LIBRAM_COUNTER_CARDS",
            T::RelicCards => "RELIC_CARDS",
            T::RelicCounterCards => "RELIC_COUNTER_CARDS",
            T::AbyssalCounterCards => "ABYSSAL_COUNTER_CARDS",
            T::AbyssalCurseTokens => "ABYSSAL_CURSE_TOKENS",
            T::SpellsPlayedCounterCards => "SPELLS_PLAYED_COUNTER_CARDS",
            T::SecretsTriggeredCounterCards => "SECRETS_TRIGGERED_COUNTER_CARDS",
            T::ComboCounterCards => "COMBO_COUNTER_CARDS",
            T::OtherClassCounterCards => "OTHER_CLASS_COUNTER_CARDS",
            T::ShuffledCounterCards => "SHUFFLED_COUNTER_CARDS",
            T::DiscoverCounterCards => "DISCOVER_COUNTER_CARDS",
            T::HeroAttackCounterCards => "HERO_ATTACK_COUNTER_CARDS",
            T::ElementalStreakCounterCards => "ELEMENTAL_STREAK_COUNTER_CARDS",
            T::LocationsUsedCounterCards => "LOCATIONS_USED_COUNTER_CARDS",
            T::DamageOnTurnCounterCards => "DAMAGE_ON_TURN_COUNTER_CARDS",
            T::DragonsSummonedCounterCards => "DRAGONS_SUMMONED_COUNTER_CARDS",
            T::PiratesSummonedCounterCards => "PIRATES_SUMMONED_COUNTER_CARDS",
            T::TreantTokenIds => "TREANT_TOKEN_IDS",
            T::TreantCounterCards => "TREANT_COUNTER_CARDS",
            T::TreantDeadCounterCards => "TREANT_DEAD_COUNTER_CARDS",
            T::EarthenGolemIds => "EARTHEN_GOLEM_IDS",
            T::EarthenGolemCounterCards => "EARTHEN_GOLEM_COUNTER_CARDS",
            T::VolatileSkeletonIds => "VOLATILE_SKELETON_IDS",
            T::VolatileSkeletonCounterCards => "VOLATILE_SKELETON_COUNTER_CARDS",
            T::ElwynnBoarIds => "ELWYNN_BOAR_IDS",
            T::ChaoticTendrilIds => "CHAOTIC_TENDRIL_IDS",
            T::ChaoticTendrilCounterCards => "CHAOTIC_TENDRIL_COUNTER_CARDS",
            T::CeaselessCounterCards => "CEASELESS_COUNTER_CARDS",
            T::DragonsInHandCounterCards => "DRAGONS_IN_HAND_COUNTER_CARDS",
            T::NotInDeckCounterCards => "NOT_IN_DECK_COUNTER_CARDS",
            T::OverloadGameCounterCards => "OVERLOAD_GAME_COUNTER_CARDS",
            T::SpellManaCounterCards => "SPELL_MANA_COUNTER_CARDS",
            T::LibramReductionCounterCards => "LIBRAM_REDUCTION_COUNTER_CARDS",
            T::ImbueCounterCards => "IMBUE_COUNTER_CARDS",
            T::StarshipCounterCards => "STARSHIP_COUNTER_CARDS",
            T::HeraldCounterCards => "HERALD_COUNTER_CARDS",
            T::KindredCounterCards => "KINDRED_COUNTER_CARDS",
            T::RafaamTokenIds => "RAFAAM_TOKEN_IDS",
            T::RafaamCounterCards => "RAFAAM_COUNTER_CARDS",
            T::CthunAbilityCounterCards => "CTHUN_ABILITY_COUNTER_CARDS",
            T::DiedAllCounterCards => "DIED_ALL_COUNTER_CARDS",
            T::BloodRunesCounterCards => "BLOOD_RUNES_COUNTER_CARDS",
            T::VoidSoulIds => "VOID_SOUL_IDS",
            T::VoidSoulCounterCards => "VOID_SOUL_COUNTER_CARDS",
            T::CapturedArchmageIds => "CAPTURED_ARCHMAGE_IDS",
            T::YsondreIds => "YSONDRE_IDS",
            T::BigSpellsCounterCards => "BIG_SPELLS_COUNTER_CARDS",
            T::ProtossSpellIds => "PROTOSS_SPELL_IDS",
            T::ColossusCounterCards => "COLOSSUS_COUNTER_CARDS",
            T::DeathwingDiscountEnchantments => "DEATHWING_DISCOUNT_ENCHANTMENTS",
            T::DeathwingCounterCards => "DEATHWING_COUNTER_CARDS",
            T::FriendlyAttacksCounterCards => "FRIENDLY_ATTACKS_COUNTER_CARDS",
            T::BeastsSummonedCounterCards => "BEASTS_SUMMONED_COUNTER_CARDS",
            T::GolakkaIds => "GOLAKKA_IDS",
            T::KiljaedenPortalIds => "KILJAEDEN_PORTAL_IDS",
            T::KiljaedenIds => "KILJAEDEN_IDS",
            T::TargetSpellsCounterCards => "TARGET_SPELLS_COUNTER_CARDS",
            T::AmountHealedCounterCards => "AMOUNT_HEALED_COUNTER_CARDS",
            T::AstralAutomatonEnchantments => "ASTRAL_AUTOMATON_ENCHANTMENTS",
            T::AstralAutomatonCounterCards => "ASTRAL_AUTOMATON_COUNTER_CARDS",
            T::JadeDisplayEnchantments => "JADE_DISPLAY_ENCHANTMENTS",
            T::JadeDisplayCounterCards => "JADE_DISPLAY_COUNTER_CARDS",
            T::RecruitAttackEnchantments => "RECRUIT_ATTACK_ENCHANTMENTS",
            T::RecruitHealthEnchantments => "RECRUIT_HEALTH_ENCHANTMENTS",
            T::RecruitBuffCounterCards => "RECRUIT_BUFF_COUNTER_CARDS",
            T::ProtossDiscountEnchantments => "PROTOSS_DISCOUNT_ENCHANTMENTS",
            T::ProtossDoubleDiscountCreators => "PROTOSS_DOUBLE_DISCOUNT_CREATORS",
            T::ProtossCounterCards => "PROTOSS_COUNTER_CARDS",
            T::AshalonEnchantments => "ASHALON_ENCHANTMENTS",
            T::LeylineCostEnchantments => "LEYLINE_COST_ENCHANTMENTS",
            T::LeylineCounterCards => "LEYLINE_COUNTER_CARDS",
            T::HeroPowerCounterCards => "HERO_POWER_COUNTER_CARDS",
            T::DiedCounterCards => "DIED_COUNTER_CARDS",
            T::ComboThisTurnCounterCards => "COMBO_THIS_TURN_COUNTER_CARDS",
            T::EnemyHeroHitsCounterCards => "ENEMY_HERO_HITS_COUNTER_CARDS",
            T::DeathrattleSummonsCounterCards => "DEATHRATTLE_SUMMONS_COUNTER_CARDS",
            T::MinionManaCounterCards => "MINION_MANA_COUNTER_CARDS",
            T::OldGodIds => "OLD_GOD_IDS",
            T::DiscardedCounterCards => "DISCARDED_COUNTER_CARDS",
            T::FelSpellsCounterCards => "FEL_SPELLS_COUNTER_CARDS",
            T::RenferalIds => "RENFERAL_IDS",
            T::TalyaIds => "TALYA_IDS",
            T::LookoutIds => "LOOKOUT_IDS",
            T::AnimalCompanionUpgradeIds => "ANIMAL_COMPANION_UPGRADE_IDS",
            T::AnimalCompanionCounterCards => "ANIMAL_COMPANION_COUNTER_CARDS",
            T::TwoManaCounterCards => "TWO_MANA_COUNTER_CARDS",
            T::DarkGiftsCounterCards => "DARK_GIFTS_COUNTER_CARDS",
            T::DarkGiftTokenIds => "DARK_GIFT_TOKEN_IDS",
            T::DarkGiftEnchantmentIds => "DARK_GIFT_ENCHANTMENT_IDS",
            T::WindrunnerSistersIds => "WINDRUNNER_SISTERS_IDS",
            T::BashanaIds => "BASHANA_IDS",
            T::BashanaTreantIds => "BASHANA_TREANT_IDS",
            T::StarshipsLaunchedCounterCards => "STARSHIPS_LAUNCHED_COUNTER_CARDS",
            T::ColossusOfTheColdIds => "COLOSSUS_OF_THE_COLD_IDS",
            T::CthunCostCounterCards => "CTHUN_COST_COUNTER_CARDS",
            T::TentacleLashIds => "TENTACLE_LASH_IDS",
            T::SpellweaversBrillianceIds => "SPELLWEAVERS_BRILLIANCE_IDS",
            T::DamageTakenThisTurnCounterCards => "DAMAGE_TAKEN_THIS_TURN_COUNTER_CARDS",
            T::TableFlipIds => "TABLE_FLIP_IDS",
            T::QueensguardCounterCards => "QUEENSGUARD_COUNTER_CARDS",
            T::HeroPowerDamageCounterCards => "HERO_POWER_DAMAGE_COUNTER_CARDS",
            T::TotemsSummonedCounterCards => "TOTEMS_SUMMONED_COUNTER_CARDS",
            T::OutcastCounterCards => "OUTCAST_COUNTER_CARDS",
            T::ChainedGuardianIds => "CHAINED_GUARDIAN_IDS",
            T::PlagueTokenIds => "PLAGUE_TOKEN_IDS",
            T::WeaponsEquippedCounterCards => "WEAPONS_EQUIPPED_COUNTER_CARDS",
            T::FrostSpellsCounterCards => "FROST_SPELLS_COUNTER_CARDS",
            T::FleshGiantIds => "FLESH_GIANT_IDS",
            T::GardensGraceIds => "GARDENS_GRACE_IDS",
            T::ShirvallahIds => "SHIRVALLAH_IDS",
            T::LightrayIds => "LIGHTRAY_IDS",
            T::ThirstyDrifterIds => "THIRSTY_DRIFTER_IDS",
            T::OverloadCardsPlayedCounterCards => "OVERLOAD_CARDS_PLAYED_COUNTER_CARDS",
            T::OverdraftIds => "OVERDRAFT_IDS",
            T::SpellsOnFriendlyCounterCards => "SPELLS_ON_FRIENDLY_COUNTER_CARDS",
            T::NonClassAddedCounterCards => "NON_CLASS_ADDED_COUNTER_CARDS",
            T::DamageToOppThisTurnCounterCards => "DAMAGE_TO_OPP_THIS_TURN_COUNTER_CARDS",
            T::BolnerIds => "BOLNER_IDS",
            T::BonelordFrostwhisperIds => "BONELORD_FROSTWHISPER_IDS",
            T::HodirIds => "HODIR_IDS",
            T::HodirEnchantmentIds => "HODIR_ENCHANTMENT_IDS",
            T::FreebirdIds => "FREEBIRD_IDS",
            T::KaelthasIds => "KAELTHAS_IDS",
            T::CrashOfThunderIds => "CRASH_OF_THUNDER_IDS",
            T::CthunBodyIds => "CTHUN_BODY_IDS",
            T::JadeGolemTokenIds => "JADE_GOLEM_TOKEN_IDS",
            T::RecruitTokenIds => "RECRUIT_TOKEN_IDS",
            T::AsteroidTokenIds => "ASTEROID_TOKEN_IDS",
            T::AnimalCompanionBaseTokens => "ANIMAL_COMPANION_BASE_TOKENS",
            T::AnachronosIds => "ANACHRONOS_IDS",
            T::AnachronosEnchantmentIds => "ANACHRONOS_ENCHANTMENT_IDS",
            T::RuniGuardianIds => "RUNI_GUARDIAN_IDS",
            T::RuniGuardianEnchantmentIds => "RUNI_GUARDIAN_ENCHANTMENT_IDS",
            T::ElizaGorebladeIds => "ELIZA_GOREBLADE_IDS",
            T::ElizaGorebladeEnchantmentIds => "ELIZA_GOREBLADE_ENCHANTMENT_IDS",
            T::AzalinaSoulseverIds => "AZALINA_SOULSEVER_IDS",
            T::BonelordEnchantmentIds => "BONELORD_ENCHANTMENT_IDS",
            T::ProtossTempDiscountEnchantments => "PROTOSS_TEMP_DISCOUNT_ENCHANTMENTS",
            T::MenagerieCounterCards => "MENAGERIE_COUNTER_CARDS",
            T::HolyCounterCards => "HOLY_COUNTER_CARDS",
            T::AnimalCompanionSummonCards => "ANIMAL_COMPANION_SUMMON_CARDS",
            T::DiscoverOppRelevantCards => "DISCOVER_OPP_RELEVANT_CARDS",
        }
    }
}

/// 全部 [`CounterTable`]，顺序与 `COUNTER_TABLE_NAMES` 一致。
pub const COUNTER_TABLES_ALL: [CounterTable; 154] = {
    use CounterTable as T;
    [
        T::DragonCounterCards,
        T::ExcavateCounterCards,
        T::CorpseCounterCards,
        T::SchoolCounterCards,
        T::CthunCounterCards,
        T::CthunShatteredCounterCards,
        T::JadeCounterCards,
        T::GalakrondCounterCards,
        T::PogoCounterCards,
        T::WatchPostCards,
        T::WatchPostCounterCards,
        T::LibramCards,
        T::LibramCounterCards,
        T::RelicCards,
        T::RelicCounterCards,
        T::AbyssalCounterCards,
        T::AbyssalCurseTokens,
        T::SpellsPlayedCounterCards,
        T::SecretsTriggeredCounterCards,
        T::ComboCounterCards,
        T::OtherClassCounterCards,
        T::ShuffledCounterCards,
        T::DiscoverCounterCards,
        T::HeroAttackCounterCards,
        T::ElementalStreakCounterCards,
        T::LocationsUsedCounterCards,
        T::DamageOnTurnCounterCards,
        T::DragonsSummonedCounterCards,
        T::PiratesSummonedCounterCards,
        T::TreantTokenIds,
        T::TreantCounterCards,
        T::TreantDeadCounterCards,
        T::EarthenGolemIds,
        T::EarthenGolemCounterCards,
        T::VolatileSkeletonIds,
        T::VolatileSkeletonCounterCards,
        T::ElwynnBoarIds,
        T::ChaoticTendrilIds,
        T::ChaoticTendrilCounterCards,
        T::CeaselessCounterCards,
        T::DragonsInHandCounterCards,
        T::NotInDeckCounterCards,
        T::OverloadGameCounterCards,
        T::SpellManaCounterCards,
        T::LibramReductionCounterCards,
        T::ImbueCounterCards,
        T::StarshipCounterCards,
        T::HeraldCounterCards,
        T::KindredCounterCards,
        T::RafaamTokenIds,
        T::RafaamCounterCards,
        T::CthunAbilityCounterCards,
        T::DiedAllCounterCards,
        T::BloodRunesCounterCards,
        T::VoidSoulIds,
        T::VoidSoulCounterCards,
        T::CapturedArchmageIds,
        T::YsondreIds,
        T::BigSpellsCounterCards,
        T::ProtossSpellIds,
        T::ColossusCounterCards,
        T::DeathwingDiscountEnchantments,
        T::DeathwingCounterCards,
        T::FriendlyAttacksCounterCards,
        T::BeastsSummonedCounterCards,
        T::GolakkaIds,
        T::KiljaedenPortalIds,
        T::KiljaedenIds,
        T::TargetSpellsCounterCards,
        T::AmountHealedCounterCards,
        T::AstralAutomatonEnchantments,
        T::AstralAutomatonCounterCards,
        T::JadeDisplayEnchantments,
        T::JadeDisplayCounterCards,
        T::RecruitAttackEnchantments,
        T::RecruitHealthEnchantments,
        T::RecruitBuffCounterCards,
        T::ProtossDiscountEnchantments,
        T::ProtossDoubleDiscountCreators,
        T::ProtossCounterCards,
        T::AshalonEnchantments,
        T::LeylineCostEnchantments,
        T::LeylineCounterCards,
        T::HeroPowerCounterCards,
        T::DiedCounterCards,
        T::ComboThisTurnCounterCards,
        T::EnemyHeroHitsCounterCards,
        T::DeathrattleSummonsCounterCards,
        T::MinionManaCounterCards,
        T::OldGodIds,
        T::DiscardedCounterCards,
        T::FelSpellsCounterCards,
        T::RenferalIds,
        T::TalyaIds,
        T::LookoutIds,
        T::AnimalCompanionUpgradeIds,
        T::AnimalCompanionCounterCards,
        T::TwoManaCounterCards,
        T::DarkGiftsCounterCards,
        T::DarkGiftTokenIds,
        T::DarkGiftEnchantmentIds,
        T::WindrunnerSistersIds,
        T::BashanaIds,
        T::BashanaTreantIds,
        T::StarshipsLaunchedCounterCards,
        T::ColossusOfTheColdIds,
        T::CthunCostCounterCards,
        T::TentacleLashIds,
        T::SpellweaversBrillianceIds,
        T::DamageTakenThisTurnCounterCards,
        T::TableFlipIds,
        T::QueensguardCounterCards,
        T::HeroPowerDamageCounterCards,
        T::TotemsSummonedCounterCards,
        T::OutcastCounterCards,
        T::ChainedGuardianIds,
        T::PlagueTokenIds,
        T::WeaponsEquippedCounterCards,
        T::FrostSpellsCounterCards,
        T::FleshGiantIds,
        T::GardensGraceIds,
        T::ShirvallahIds,
        T::LightrayIds,
        T::ThirstyDrifterIds,
        T::OverloadCardsPlayedCounterCards,
        T::OverdraftIds,
        T::SpellsOnFriendlyCounterCards,
        T::NonClassAddedCounterCards,
        T::DamageToOppThisTurnCounterCards,
        T::BolnerIds,
        T::BonelordFrostwhisperIds,
        T::HodirIds,
        T::HodirEnchantmentIds,
        T::FreebirdIds,
        T::KaelthasIds,
        T::CrashOfThunderIds,
        T::CthunBodyIds,
        T::JadeGolemTokenIds,
        T::RecruitTokenIds,
        T::AsteroidTokenIds,
        T::AnimalCompanionBaseTokens,
        T::AnachronosIds,
        T::AnachronosEnchantmentIds,
        T::RuniGuardianIds,
        T::RuniGuardianEnchantmentIds,
        T::ElizaGorebladeIds,
        T::ElizaGorebladeEnchantmentIds,
        T::AzalinaSoulseverIds,
        T::BonelordEnchantmentIds,
        T::ProtossTempDiscountEnchantments,
        T::MenagerieCounterCards,
        T::HolyCounterCards,
        T::AnimalCompanionSummonCards,
        T::DiscoverOppRelevantCards,
    ]
};

/// 规则表查询面。由 [`crate::rules::RuleSet`] 实现（`tracker::rules_impl`）；本模块只声明形状并提供 [`NoRules`] 空实现。
pub trait RulesProvider: Send + Sync {
    /* ───────────── hs/oracles ───────────── */

    /// 剥系列前缀后的 Oracle 基础 id。
    fn oracle_base_id(&self, card_id: &str) -> String;

    /// 查询该卡的 Oracle 类型。
    fn oracle_of(&self, card_id: &str) -> Option<OracleKind>;

    /// 持有期间法术记录上限。
    ///
    /// `None` 表示不封顶，
    /// 调用方按成功施放次数与上限比较，
    /// 「`cap` 存在且已满才跳过」。
    fn held_oracle_cap(&self, card_id: &str) -> Option<usize>;

    /* ───────────── hs/secrets ───────────── */

    /// 该动作与上下文下可排除的已归一奥秘 id。
    fn secrets_eliminated_by(&self, trigger: SecretTrigger, ctx: &SecretTriggerCtx) -> Vec<String>;

    /// 剥系列前缀并归一化奥秘别名。
    fn normalize_secret_id(&self, card_id: &str) -> String;

    fn fixed_creator_secrets(&self, _card_id: &str) -> Option<&[String]> {
        None
    }

    /// 打出随从在其战吼块内阵亡后不再触发该奥秘（如镜像实体 `EX1_294`）。
    fn secret_requires_played_minion_alive(&self, _card_id: &str) -> bool {
        false
    }

    /// 创建者衍生组能够生成的奥秘白名单。
    ///
    /// 三态：`None` = 衍生组混杂/为空、不下结论；`Some(vec)` = 明确白名单。
    fn secret_ids_from_related_cards(&self, related: &[CardData]) -> Option<Vec<String>>;

    /// 排除白名单外的候选；若会全排除则保守返回空。
    fn secret_source_eliminations(
        &self,
        pool_ids: &[String],
        allowed: Option<&[String]>,
    ) -> Vec<String>;

    /// 查询奥秘触发信息。
    fn secret_trigger_info(&self, normalized_card_id: &str) -> SecretTriggerInfo;

    /* ───────────── hs/specialCounters ───────────── */

    /// 查询玩家标签对应的计数器种类。
    fn player_counter_tag(&self, tag: &str) -> Option<PlayerCounterTagKind>;

    /// 某张表是否含该 id。**调用方传的是原始 cardId**，归一（`stripSetPrefix`）
    /// 由实现方负责按规则所需的前缀归一化再查表。
    fn counter_table_contains(&self, table: CounterTable, card_id: &str) -> bool;

    /// 某张表登记的全部 id（规则表里的写法：已剥 `CORE_` / `VAN_` 前缀）。计数器自动档按本局模式的卡池门控要
    /// 逐张查卡库定这张表可不可达，所以要整表而不只是「含不含」。默认实现「没有这张表」= 空表。
    fn counter_table_ids(&self, table: CounterTable) -> Vec<&str> {
        let _ = table;
        Vec::new()
    }

    /// 计数器代表插画卡号（`specialCounters.json` 的 `icons`）。
    fn counter_icon(&self, counter_key: &str) -> Option<&str> {
        let _ = counter_key;
        None
    }

    /// 按职业区分的动态插画 / 衍生卡号（`specialCounters.json` 的 `classIcons`）。
    fn counter_class_icon(&self, group: &str, klass: &str) -> Option<&str> {
        let _ = (group, klass);
        None
    }

    /// 某 `classIcons` 分组的全部衍生卡号（如灌注 8 个英雄技能）。
    fn counter_class_icons(&self, group: &str) -> Vec<&str> {
        let _ = group;
        Vec::new()
    }

    /// 该牌打出时提供的圣契减费。
    fn libram_reduction_on_play(&self, card_id: &str) -> Option<i64>;

    /// 该牌阵亡时提供的圣契减费。
    fn libram_reduction_on_death(&self, card_id: &str) -> Option<i64>;

    /* ───────────── hs/poolRules ───────────── */

    /// 查询墓地池种类，只认白名单，不按卡名猜。
    fn pool_kind_of(&self, card_id: &str) -> Option<PoolKind>;

    /* ─────── 声明式过滤器三件（`dynamicRelated` 的三支用） ─────── */

    /// 查询抽牌池过滤器。
    ///
    /// 早期没进 trait，理由是 `DrawPoolFilter` 的形状属规则层；接线时
    /// 直接用规则层自己的类型（`hm_core::rules::pools::DrawPoolFilter`），
    /// 不在这里另造一份。默认实现返回 `None` = 「没有这张表」。
    fn draw_pool_of(&self, card_id: &str) -> Option<&DrawPoolFilter> {
        let _ = card_id;
        None
    }

    /// 牌库清单（标题不是“抽牌池”，或分几支依次取牌）。
    fn deck_list_of(&self, card_id: &str) -> Option<&DeckListRule> {
        let _ = card_id;
        None
    }

    /// “如果你的牌库里没有 X”的 X。
    fn deck_condition_of(&self, card_id: &str) -> Option<&DrawPoolFilter> {
        let _ = card_id;
        None
    }

    /// 手牌条件（本局 / 本回合 / 上回合 / 牌库张数 / 起始随从总消耗）。
    fn hand_condition_of(&self, card_id: &str) -> Option<&HandCondition> {
        let _ = card_id;
        None
    }

    /// 查询生成池过滤器。
    fn gen_pool_of(&self, card_id: &str) -> Option<&GenPoolFilter> {
        let _ = card_id;
        None
    }

    fn assemble(&self) -> Option<&crate::rules::assemble::AssembleTables> {
        None
    }

    /// 起始牌库同组（Q24）。默认实现返回 `None` = 「没有这张表」，生成池不按起始牌库裁剪。
    fn start_deck(&self) -> Option<&crate::rules::start_deck::StartDeckTables> {
        None
    }

    /// 每局一次：查询卡的规则。默认实现返回 `None` = 「没有这张表」。
    fn once_per_game_of(
        &self,
        card_id: &str,
    ) -> Option<crate::rules::once_per_game::OncePerGameRule> {
        let _ = card_id;
        None
    }

    /// 查询手牌或牌库联动规则。
    fn deck_affect_of(&self, card_id: &str) -> Option<&DeckAffectRule> {
        let _ = card_id;
        None
    }

    /// 协同高亮规则（`highlights.json`，`card-support-questions.md` Q28）：悬停查询卡时我方手牌 /
    /// 牌库 / 场上该点亮哪些牌。按 `card_id_lookup_keys` 剥前缀查；默认 `None` = 「没有这张表」，什么都不亮。
    fn highlight_of(&self, card_id: &str) -> Option<&HighlightRule> {
        let _ = card_id;
        None
    }

    /// `highlights.json::mechanicSets[mechanic]` 是否包含该卡号（剥离 `CORE_`/`VAN_` 前缀）。
    fn highlight_mechanic_set_contains(&self, mechanic: &str, card_id: &str) -> bool {
        let _ = (mechanic, card_id);
        false
    }

    /// 带外置 `highlights.json` 虚拟机制集合（`mechanicSets`）的高亮过滤器三值匹配。
    fn highlight_filter_matches(
        &self,
        db: &dyn crate::cards_db::CardsDb,
        card: &CardData,
        filter: &GenPoolFilter,
    ) -> Option<bool> {
        crate::rules::highlights::highlight_filter_matches(db, card, filter)
    }

    /// 卡牌是否为经核实可指向敌方目标的法术（`highlights.json` 的 `enemyTargetSpells`）。
    fn is_enemy_target_spell(&self, card: &CardData) -> bool {
        let _ = card;
        false
    }

    /// 精确或剥前缀后的创建者卡号是否在对手手牌创建者候选池白名单内（`opponentCreatorPools.json`）。
    fn is_opponent_creator_pool(&self, card_id: &str) -> bool {
        let _ = card_id;
        false
    }

    /// 对手手牌创建者候选池表（含固定费用生成白名单，`opponentCreatorPools.json`）。
    fn opponent_creator_pools(
        &self,
    ) -> Option<&crate::rules::opponent_creator_pools::OpponentCreatorPoolTables> {
        None
    }

    /// 固定卡牌家族表（碎裂家族 / 发掘宝藏与传说，`cardFamilies.json`）。
    fn card_families(&self) -> Option<&crate::rules::card_families::CardFamilyTables> {
        None
    }

    fn player_effect_of(
        &self,
        card_id: &str,
    ) -> Option<&crate::rules::deck_affect::PlayerEffectRule> {
        let _ = card_id;
        None
    }

    fn played_global_effect_of(
        &self,
        card_id: &str,
    ) -> Option<&crate::rules::deck_affect::GlobalCardEffectRule> {
        let _ = card_id;
        None
    }

    /// CREATOR 是这张卡的实体算不算来源确定的敌方复制（`deckAffect.json` 的
    /// `copiedFromOpponentCreators`）。
    /// 默认 `false` = 不认任何 creator（裂魂者阿扎莉娜另由 tracker 的既有口径认）。
    fn copies_from_opponent(&self, creator_card_id: &str) -> bool {
        let _ = creator_card_id;
        false
    }

    /// 这张附魔是否已知会赋予印刷上没有的机制（`deckAffect.json` 的 `grantedMechanics`）。
    /// 手牌池按印刷机制筛选；某侧有实体挂着此类附魔时，
    /// 判该机制的手牌池整块不出。默认 `false` = 不认任何附魔。
    fn enchantment_grants_mechanic(&self, enchantment_id: &str, mechanic: &str) -> bool {
        let _ = (enchantment_id, mechanic);
        false
    }

    /* ─────── 卡组模型（`data/rules/deckModel.json`，都带「不知道」的默认实现） ─────── */

    /// 竞技场预置的固定备牌，按主人卡号查询。
    fn arena_sideboard(&self, _owner: &str) -> Option<&[String]> {
        None
    }

    /// 备牌区主人的类型。先按卡牌 id，查不到再按 dbf；未登记返回 `None`。
    fn sideboard_kind(&self, owner_card_id: Option<&str>, owner_dbf: i64) -> Option<SideboardKind> {
        let _ = (owner_card_id, owner_dbf);
        None
    }

    /// 我方打出这张后牌库整体变形 / 送进虚空，卡组模型不再可信。
    fn deck_taint_on_play(&self, card_id: &str) -> bool {
        let _ = card_id;
        false
    }

    /// 这张卡过了调度就不在牌库里（开局拆分）。
    fn deck_consumed_at_start(&self, card_id: &str) -> bool {
        let _ = card_id;
        false
    }

    /* ─────── 此前写死在 tracker 里的卡号（都带「不知道」的默认实现） ─────── */

    /// CREATOR 是这张卡的发牌期 `CREATED → DECK` 实体算进牌库（`deckModel.json` 的
    /// `setupDeckCopyCreators`：裂魂者阿扎莉娜把 20 张对手牌库的复制洗进自己牌库）。
    fn copies_deck_at_setup(&self, creator_card_id: &str) -> bool {
        let _ = creator_card_id;
        false
    }

    /// CREATOR 指向这张卡不能证明「本局生成」（`deckModel.json` 的 `unreliableCreators`：
    /// 视界术、威兹班、规划狂人、进化融合怪……来源账本不把它当可信创建者）。缺省实现没有表，按「不知道就不信」
    /// 回 `true`（表没装上时六张例外失效、「非起始卡组」池会列错，降级方向要与其它表一致）。
    fn unreliable_creator(&self, card_id: &str) -> bool {
        let _ = card_id;
        true
    }

    /// A separate display policy; does not change the creator origin ledger.
    fn creator_pool_excluded(&self, card_id: &str) -> bool {
        let _ = card_id;
        true
    }

    /// 日志里当 CREATOR 出现的附魔 / 衍生在界面上显示成哪张父卡（`deckModel.json` 的 `creatorDisplayParents`：
    /// 永燃火凤的附魔「永燃」显示成永燃火凤……）。只查一层；没登记返回 `None`，调用方照原 id 显示。
    /// 来源账本（`origin.rs`）不走这一项，按原始 CREATOR 判可信与否。
    fn creator_display_parent(&self, card_id: &str) -> Option<&str> {
        let _ = card_id;
        None
    }

    /// 仅作用于单一卡牌类型的手牌 Buff 附魔/来源（`deckModel.json::handBuffTargetTypes`，如 `CFM_026e` -> `MINION`）。
    fn hand_buff_target_type(&self, card_id: &str) -> Option<&str> {
        let _ = card_id;
        None
    }

    /// 静默从牌库移除卡牌而不计入爆牌墓地的来源卡（`deckModel.json::silentDeckRemovals`）。
    fn is_silent_deck_removal(&self, card_id: &str) -> bool {
        let _ = card_id;
        false
    }

    /// `deckAffect.json::playerEffects` 登记的玩家效果附魔 → 来源卡号。
    fn player_effect_parent(&self, enchant_id: &str) -> Option<&str> {
        let _ = enchant_id;
        None
    }

    /// 这个英雄技能进 PLAY 就是永久效果（`deckAffect.json` 的 `passiveHeroPowers`：拉吉的阳炎耀光）。
    fn passive_hero_power(&self, card_id: &str) -> bool {
        let _ = card_id;
        false
    }

    /// 打出这张牌会拍下当前手牌的快照（`oracles.json` 的 `fizzleSources`：摄影师菲兹尔本体，
    /// 不含它洗进牌库的快照 `ETC_113t`）。
    fn fizzle_source(&self, card_id: &str) -> bool {
        let _ = card_id;
        false
    }

    /// 这张来源卡是不是无面谜团一类（`secrets.json` 的 `facelessEnigma`）：先按卡牌 id，
    /// 日志只给 `CREATOR_DBID` 时按 dbfId。
    fn is_faceless_enigma(&self, card_id: Option<&str>, dbf_id: Option<i64>) -> bool {
        let _ = (card_id, dbf_id);
        false
    }

    /// 过去来源奥秘身上的附魔（CREATOR 指向它）→ 真正的来源卡（`secrets.json` 的
    /// `pastSecretEnchantments`）；不是登记过的附魔返回 `None`。
    fn past_secret_source(&self, creator_card_id: &str) -> Option<&str> {
        let _ = creator_card_id;
        None
    }

    /* ───────────── 基于表查询的默认实现 ───────────── */

    /// 任意一个 id 是否命中指定计数器白名单。
    fn ids_touch_counter(&self, ids: &[&str], table: CounterTable) -> bool {
        ids.iter().any(|id| self.counter_table_contains(table, id))
    }

    /// 累加已打出卡牌中命中指定白名单的次数。
    fn count_played_against(&self, played: &IndexMap<String, i64>, table: CounterTable) -> i64 {
        played
            .iter()
            .filter(|(id, _)| self.counter_table_contains(table, id))
            .map(|(_, n)| *n)
            .sum()
    }

    /// 累加墓地中真实阵亡且命中白名单的次数。
    fn count_died_against(&self, grave: &IndexMap<String, GraveEntry>, table: CounterTable) -> i64 {
        grave
            .values()
            .filter(|g| g.kind == hm_contract::types::GraveKind::Died)
            .filter(|g| self.counter_table_contains(table, &g.card_id))
            .map(|g| g.count)
            .sum()
    }

    /// 累加出牌与阵亡记录对应的圣契减费。
    fn libram_reduction_total(
        &self,
        played: &IndexMap<String, i64>,
        grave: &IndexMap<String, GraveEntry>,
    ) -> i64 {
        let mut total = 0;
        for (id, count) in played {
            if let Some(per) = self.libram_reduction_on_play(id) {
                total += per * count;
            }
        }
        for g in grave.values() {
            if g.kind != hm_contract::types::GraveKind::Died {
                continue;
            }
            if let Some(per) = self.libram_reduction_on_death(&g.card_id) {
                total += per * g.count;
            }
        }
        total
    }
}

/// 空规则表：一切都「不知道」。
///
/// 不排除奥秘、不点亮规则协同、不识别 Oracle；不改变正式金标的严格比较范围。
#[derive(Debug, Default, Clone, Copy)]
pub struct NoRules;

impl RulesProvider for NoRules {
    fn oracle_base_id(&self, card_id: &str) -> String {
        // 即使没有规则表，基础 id 仍剥系列前缀；空表不会因别名写法不同而乱判。
        // 也只是「判不中」而非乱判（拍快照的判定已改走 `fizzle_source`，空表下一律不拍）。
        crate::card_id::strip_set_prefix(card_id).to_string()
    }
    fn oracle_of(&self, _card_id: &str) -> Option<OracleKind> {
        None
    }
    fn held_oracle_cap(&self, _card_id: &str) -> Option<usize> {
        None
    }
    fn secrets_eliminated_by(
        &self,
        _trigger: SecretTrigger,
        _ctx: &SecretTriggerCtx,
    ) -> Vec<String> {
        Vec::new()
    }
    fn normalize_secret_id(&self, card_id: &str) -> String {
        crate::card_id::strip_set_prefix(card_id).to_string()
    }
    fn secret_ids_from_related_cards(&self, _related: &[CardData]) -> Option<Vec<String>> {
        None
    }
    fn secret_source_eliminations(
        &self,
        _pool_ids: &[String],
        _allowed: Option<&[String]>,
    ) -> Vec<String> {
        Vec::new()
    }
    fn secret_trigger_info(&self, _normalized_card_id: &str) -> SecretTriggerInfo {
        SecretTriggerInfo::default()
    }
    fn player_counter_tag(&self, _tag: &str) -> Option<PlayerCounterTagKind> {
        None
    }
    fn counter_table_contains(&self, _table: CounterTable, _card_id: &str) -> bool {
        false
    }
    fn libram_reduction_on_play(&self, _card_id: &str) -> Option<i64> {
        None
    }
    fn libram_reduction_on_death(&self, _card_id: &str) -> Option<i64> {
        None
    }
    fn pool_kind_of(&self, _card_id: &str) -> Option<PoolKind> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::{CounterTable, NoRules, RulesProvider, SecretTrigger, SecretTriggerCtx};
    use hm_contract::types::GraveKind;
    use indexmap::IndexMap;

    #[test]
    fn no_rules_knows_nothing() {
        let r = NoRules;
        assert_eq!(r.oracle_of("ETC_113"), None);
        assert_eq!(r.held_oracle_cap("X"), None);
        assert!(r
            .secrets_eliminated_by(SecretTrigger::EndMyTurn, &SecretTriggerCtx::default())
            .is_empty());
        assert!(!r.counter_table_contains(CounterTable::LibramCards, "GDB_726"));
        assert_eq!(r.oracle_base_id("CORE_ETC_113"), "ETC_113");
    }

    #[test]
    fn default_table_helpers_fold_over_the_primitive() {
        /// 只认一张牌的桩：验证默认方法确实走 `counter_table_contains`。
        #[derive(Debug)]
        struct OneCard;
        impl RulesProvider for OneCard {
            fn counter_table_contains(&self, _t: CounterTable, card_id: &str) -> bool {
                crate::card_id::strip_set_prefix(card_id) == "HIT"
            }
            fn oracle_base_id(&self, c: &str) -> String {
                c.into()
            }
            fn oracle_of(&self, _c: &str) -> Option<hm_contract::types::OracleKind> {
                None
            }
            fn held_oracle_cap(&self, _c: &str) -> Option<usize> {
                None
            }
            fn secrets_eliminated_by(
                &self,
                _t: SecretTrigger,
                _c: &SecretTriggerCtx,
            ) -> Vec<String> {
                Vec::new()
            }
            fn normalize_secret_id(&self, c: &str) -> String {
                c.into()
            }
            fn secret_ids_from_related_cards(
                &self,
                _r: &[crate::cards_db::CardData],
            ) -> Option<Vec<String>> {
                None
            }
            fn secret_source_eliminations(
                &self,
                _p: &[String],
                _a: Option<&[String]>,
            ) -> Vec<String> {
                Vec::new()
            }
            fn secret_trigger_info(&self, _c: &str) -> super::SecretTriggerInfo {
                super::SecretTriggerInfo::default()
            }
            fn player_counter_tag(&self, _t: &str) -> Option<super::PlayerCounterTagKind> {
                None
            }
            fn libram_reduction_on_play(&self, c: &str) -> Option<i64> {
                (c == "HIT").then_some(2)
            }
            fn libram_reduction_on_death(&self, _c: &str) -> Option<i64> {
                None
            }
            fn pool_kind_of(&self, _c: &str) -> Option<super::PoolKind> {
                None
            }
        }

        let r = OneCard;
        let mut played = IndexMap::new();
        played.insert("HIT".to_string(), 3);
        played.insert("MISS".to_string(), 5);
        assert_eq!(
            r.count_played_against(&played, CounterTable::LibramCards),
            3
        );
        assert!(r.ids_touch_counter(&["MISS", "CORE_HIT"], CounterTable::LibramCards));
        assert!(!r.ids_touch_counter(&["MISS"], CounterTable::LibramCards));

        let mut grave = IndexMap::new();
        grave.insert(
            "HIT\0died".to_string(),
            super::GraveEntry {
                card_id: "HIT".into(),
                count: 2,
                kind: GraveKind::Died,
                ..super::GraveEntry::default()
            },
        );
        grave.insert(
            "HIT\0milled".to_string(),
            super::GraveEntry {
                card_id: "HIT".into(),
                count: 9,
                kind: GraveKind::Milled,
                ..super::GraveEntry::default()
            },
        );
        assert_eq!(
            r.count_died_against(&grave, CounterTable::TreantTokenIds),
            2,
            "只数 kind=died"
        );
        assert_eq!(r.libram_reduction_total(&played, &grave), 6);
    }
}
