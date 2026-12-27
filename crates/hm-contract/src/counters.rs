//! 专用计数器的标识、双方可见性和默认设置；徽章与设置命令共用。

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};

use crate::macros::contract;

/// 计数器的一侧（设置 `counterModes[id].mine / .opp`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CounterSide {
    #[default]
    Mine,
    Opp,
}

/// 计数器三态可见性。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum CounterVis {
    #[default]
    #[serde(rename = "auto")]
    Auto,
    #[serde(rename = "always")]
    Always,
    #[serde(rename = "never")]
    Never,
}

contract! {
    /// 单个计数器的双方可见性。
    pub struct CounterSideModes {
        pub mine: CounterVis,
        pub opp: CounterVis,
    }
}

/// 专用计数器 id（全集见 [`SPECIAL_COUNTER_IDS`]，条目数以该数组为准，不在注释里另记）。
///
/// [`SPECIAL_COUNTER_IDS`] 列出全部变体并定下顺序。
///
/// serde 不用派生，按 `names.rs` 的名字表手写：派生会在两个 wasm 包里各生成逐变体的分派 / 比较链与变体名表，
/// 每加一个计数器两包都跟着涨。线上名 = `as_str` = 原派生的 camelCase 名（设置 `counterModes` 的键），不可改。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SpecialCounterId {
    Fatigue,
    Died,
    Drawn,
    Played,
    Atk,
    Schools,
    Corpses,
    CorpsesSpent,
    Excavate,
    Dragons,
    MaxResources,
    Overload,
    Spells,
    Elementals,
    HeroPower,
    Menagerie,
    ClassPlayed,
    Cthun,
    Jade,
    Galakrond,
    CthunShattered,
    Pogo,
    WatchPost,
    Libram,
    Relic,
    AbyssalCurse,
    Imbue,
    Starship,
    Secrets,
    Holy,
    StarshipPieces,
    SpellsPlayed,
    Combo,
    OtherClass,
    Shuffled,
    Discovers,
    HeroAttacks,
    ElementalStreak,
    LocationsUsed,
    DamageOnTurn,
    DragonsSummoned,
    PiratesSummoned,
    Treants,
    TreantsDead,
    EarthenGolem,
    VolatileSkeleton,
    ElwynnBoar,
    ChaoticTendril,
    Ceaseless,
    DragonsInHand,
    NotInDeck,
    OverloadGame,
    SpellMana,
    LibramReduction,
    /// 兆示层数（CATACLYSM）
    Herald,
    /// 上一回合打出的种族 / 学派（Kindred 的激活条件）
    Kindred,
    /// 时空大盗拉法姆：已打出的不同拉法姆
    Rafaam,
    /// 克苏恩技能已触发种数（黑暗帝国的统治）
    CthunAbilities,
    /// 恩佐斯：本局召唤的亡语随从数
    DeathrattleSummons,
    /// 亚煞极：本局施放随从实际消耗的法力
    MinionMana,
    SecretsTriggered,
    /// 全场随从阵亡：本局与本回合（HDT `MinionsDiedThisGame` / `MinionsDiedThisTurn`，`card-support-questions.md` Q17）
    DiedAll,
    /// 本局用过的鲜血符文（HDT `BloodRunesPlayedCounter`，`card-support-questions.md` Q17）
    BloodRunes,
    /// 虚空灵魂：下一只召唤的恶魔的费用（HDT `VoidSoulCounter`，`card-support-questions.md` Q17）
    VoidSoul,
    /// 被绑的大法师本局阵亡数（HDT `CapturedArchmageCounter`，`card-support-questions.md` Q17）
    Archmage,
    /// 伊森德雷：下次亡语召唤的龙数（HDT `YsondreCounter`，`card-support-questions.md` Q17）
    Ysondre,
    /// 本局施放的法力值消耗不低于 5 的法术数（HDT `ExpensiveSpellsPlayedCounter`，`card-support-questions.md` Q17）
    BigSpells,
    /// 本局施放的星灵法术数（HDT `ColossusCounter`，`card-support-questions.md` Q17）
    Colossus,
    /// 死亡之翼减费：本侧奥卓克希昂附魔记的减费之和（HDT `DeathwingDiscount`，`card-support-questions.md` Q17）
    Deathwing,
    /// 本局友方角色攻击次数（HDT `FriendlyAttacksThisGameCounter`，`card-support-questions.md` Q17）
    FriendlyAttacks,
    /// 本局召唤的野兽数（HDT `BeastsSummonedThisGameCounter`，`card-support-questions.md` Q17）
    BeastsSummoned,
    /// 潜入葛拉卡的奖励增益（HDT `DiveTheGolakkaDepthsBuffCounter`，`card-support-questions.md` Q17）
    Golakka,
    /// 基尔加丹的传送门里恶魔累计获得的增益（HDT `KiljaedenCounter`，`card-support-questions.md` Q17）
    Kiljaeden,
    /// 本局对角色施放的法术数（HDT `SpellsPlayedInCharactersCounter`，`card-support-questions.md` Q17）
    TargetSpells,
    /// 本局恢复的生命值（HDT `AmountHealedThisGameCounter`，`card-support-questions.md` Q17）
    Healed,
    /// 本局召唤过的星界自动机数（HDT `AstralAutomatonCounter`，`card-support-questions.md` Q17）
    Automaton,
    /// 青玉展品本局获得的增益（HDT `JadeDisplayCounter`，`card-support-questions.md` Q17）
    JadeDisplay,
    /// 白银之手新兵本局获得的攻击力 / 生命值（HDT `SilverHandRecruitBuffCounter`，`card-support-questions.md` Q17）
    RecruitBuff,
    /// 星灵随从累计减费（HDT `ProtossMinionCostReductionCounter`，`card-support-questions.md` Q17）
    Protoss,
    /// 阿沙隆的完美异变记下的进化（HDT `AshalonRidgeGuardianCounter`，`card-support-questions.md` Q17）
    Ashalon,
    /// 魔网：减费、效果加成、额外触发（HDT 三个魔网计数器合一，`card-support-questions.md` Q17）
    Leyline,
    /// 小行星的额外伤害（HDT `AsteroidExtraDamageCounter`，`card-support-questions.md` Q17）
    Asteroid,
    /// 本回合打出的连击牌数（Firestone `aqirGoliath`：亚基巨怪 `BE_721` 每张减 (2)）
    ComboThisTurn,
    /// 本回合敌方英雄受到伤害的次数（Firestone `heroDamageInstancesThisTurn`：狡诈的郊狼 `TIME_047` 每次减 (1)）
    EnemyHeroHitsThisTurn,
    /// 本局弃掉的牌数（Firestone `cardsDiscarded`：地狱公爵 / 鲜血女王兰娜瑟尔）
    Discarded,
    /// 本局施放的邪能法术数（Firestone `felSpells`：贪婪的邪能钓鱼者）
    FelSpells,
    /// 本局打出雷弗拉尔的次数（Firestone `renferalTheMalignant`）
    Renferal,
    /// 每张召唤动物伙伴的牌会召唤几个 = 1 + 本局塔雅·陆行多召唤的个数（游戏给的玩家标签 `EXTRA_ANIMAL_COMPANION`，
    /// HDT `ExtraAnimalCompanionCounter` 同源；`card-support-questions.md` Q17）
    AnimalCompanion,
    /// 本局以恰好 2 费打出的牌数（HDT `CardsPlayedFor2ManaCounter`：青玉守卫 / 玉莲帮捣蛋鬼，`card-support-questions.md` Q17）
    TwoMana,
    /// 黑暗之赐去重种数（Firestone `darkGifts`：瓦洛 `EDR_487`）
    DarkGifts,
    /// 风行者三姐妹进度（Firestone `windrunnerSisters`：`TIME_609` 传说组）
    WindrunnerSisters,
    /// 动物伙伴光环升级费（Firestone `animalCompanionAura`：`MEND_300` / `MEND_303` / `MEND_307`）
    AnimalCompanionAura,
    /// 巴莎娜自然法术剩余法力（Firestone `bashana`：`MEND_046`）
    Bashana,
    /// 已发射星舰数量（Firestone `starshipsLaunched`：`SC_400` 吉姆·雷诺 / `SC_414` 雷神）
    StarshipsLaunched,
    /// 寒冷巨像剩余法术法力需求（Firestone `colossusOfTheCold`：`BE_254`）
    ColossusOfTheCold,
    /// 克苏恩帝国之眼费用减免（Firestone `cthunCost`：`BE_013` / `BE_771`）
    CthunCost,
    /// 本回合法术造成的伤害（Firestone `spellweaversBrilliance`：`CATA_452`）
    SpellweaversBrilliance,
    /// 本回合受到的伤害（Firestone `damageTakenThisTurn`：`BOT_226` / `GDB_125` / `VAC_942`）
    DamageTakenThisTurn,
    /// 掀桌子实时费用（Firestone `tableFlip`：`TOY_883`）
    TableFlip,
    /// 本回合施放法术数（Firestone `queensguard`：`TSC_213` / `TSC_828` / `DAL_603` / `JAIL_735` 紫罗兰代号）
    Queensguard,
    /// 本局英雄技能造成的伤害（Firestone `heroPowerDamage`：`BAR_547` / `TRL_316`）
    HeroPowerDamage,
    /// 本局召唤的图腾数（Firestone `totemsSummoned`：`OG_028` / `REV_838`）
    TotemsSummoned,
    /// 本局打出的流放牌数（Firestone `outcast`：`RLK_213`）
    Outcast,
    /// 洗入敌方牌库的疫病数（Firestone `chainedGuardian`：`TTN_459`）
    ChainedGuardian,
    /// 本局装备武器次数（Firestone `weaponsEquipped`：`JAM_016`）
    WeaponsEquipped,
    /// 本局施放冰霜法术数（Firestone `frostSpells`：`AV_257`）
    FrostSpells,
    /// 己方回合英雄生命变动次数（Firestone `fleshGiant`：`SCH_140`）
    FleshGiant,
    /// 本局神圣法术消耗法力（Firestone `gardensGrace`：`TSC_061`）
    GardensGrace,
    /// 西瓦尔拉法术消耗法力（Firestone `shirvallah`：`TRL_300`）
    Shirvallah,
    /// 本局打出的圣骑士职业牌数（Firestone `lightray`：`TID_077`）
    Lightray,
    /// 本局以 1 费打出的牌数（Firestone `thirstyDrifter`：`WW_387`）
    ThirstyDrifter,
    /// 本局打出的过载牌数（Firestone `overloadCardsPlayed`：`SW_035`）
    OverloadCardsPlayed,
    /// 透支可解锁过载法力水晶（Firestone `overdraft`：`SW_114`）
    Overdraft,
    /// 本局对友方角色施放法术数（Firestone `spellsOnFriendly`：`SCH_139`）
    SpellsOnFriendly,
    /// 本局置入手牌的非潜行者职业牌数（Firestone `nonClassCardsAddedToHand`：`UNG_061` / `AV_298`）
    NonClassCardsAddedToHand,
    /// 本回合对敌方英雄造成的伤害（Firestone `damageToOpponentThisTurn`：`YOD_032`）
    DamageToOpponentThisTurn,
    /// 本回合打出的首张战吼牌（Firestone `bolner`：`SW_115`）
    Bolner,
    /// 白骨领主霜语剩余回合（Firestone `bonelordFrostwhisper`：`RLK_591`）
    BonelordFrostwhisper,
    /// 霍迪尔剩余 8/8 次数（Firestone `hodir`：`TTN_752`）
    Hodir,
    /// 本局打出自由飞鸟次数（Firestone `freebird`：`ETC_336`）
    Freebird,
    /// 凯尔萨斯本回合法术循环（Firestone `kaelthasSpellCycle`：`BT_255`）
    KaelthasSpellCycle,
    /// 本回合施放自然法术数（Firestone `crashOfThunder`：`TTN_831`）
    CrashOfThunder,
}

/// 全部专用计数器的有序全集（设置页计数器表的节内行序取它）。
pub const SPECIAL_COUNTER_IDS: [SpecialCounterId; 122] = {
    use SpecialCounterId as C;
    [
        C::Fatigue,
        C::Died,
        C::Drawn,
        C::Played,
        C::Atk,
        C::Schools,
        C::Corpses,
        C::CorpsesSpent,
        C::Excavate,
        C::Dragons,
        C::MaxResources,
        C::Overload,
        C::Spells,
        C::Elementals,
        C::HeroPower,
        C::Menagerie,
        C::ClassPlayed,
        C::Cthun,
        C::Jade,
        C::Galakrond,
        C::CthunShattered,
        C::Pogo,
        C::WatchPost,
        C::Libram,
        C::Relic,
        C::AbyssalCurse,
        C::Imbue,
        C::Starship,
        C::Secrets,
        C::Holy,
        C::StarshipPieces,
        C::SpellsPlayed,
        C::Combo,
        C::OtherClass,
        C::Shuffled,
        C::Discovers,
        C::HeroAttacks,
        C::ElementalStreak,
        C::LocationsUsed,
        C::DamageOnTurn,
        C::DragonsSummoned,
        C::PiratesSummoned,
        C::Treants,
        C::TreantsDead,
        C::EarthenGolem,
        C::VolatileSkeleton,
        C::ElwynnBoar,
        C::ChaoticTendril,
        C::Ceaseless,
        C::DragonsInHand,
        C::NotInDeck,
        C::OverloadGame,
        C::SpellMana,
        C::LibramReduction,
        C::Herald,
        C::Kindred,
        C::Rafaam,
        C::CthunAbilities,
        C::DeathrattleSummons,
        C::MinionMana,
        C::SecretsTriggered,
        C::DiedAll,
        C::BloodRunes,
        C::VoidSoul,
        C::Archmage,
        C::Ysondre,
        C::BigSpells,
        C::Colossus,
        C::Deathwing,
        C::FriendlyAttacks,
        C::BeastsSummoned,
        C::Golakka,
        C::Kiljaeden,
        C::TargetSpells,
        C::Healed,
        C::Automaton,
        C::JadeDisplay,
        C::RecruitBuff,
        C::Protoss,
        C::Ashalon,
        C::Leyline,
        C::Asteroid,
        C::ComboThisTurn,
        C::EnemyHeroHitsThisTurn,
        C::Discarded,
        C::FelSpells,
        C::Renferal,
        C::AnimalCompanion,
        C::TwoMana,
        C::DarkGifts,
        C::WindrunnerSisters,
        C::AnimalCompanionAura,
        C::Bashana,
        C::StarshipsLaunched,
        C::ColossusOfTheCold,
        C::CthunCost,
        C::SpellweaversBrilliance,
        C::DamageTakenThisTurn,
        C::TableFlip,
        C::Queensguard,
        C::HeroPowerDamage,
        C::TotemsSummoned,
        C::Outcast,
        C::ChainedGuardian,
        C::WeaponsEquipped,
        C::FrostSpells,
        C::FleshGiant,
        C::GardensGrace,
        C::Shirvallah,
        C::Lightray,
        C::ThirstyDrifter,
        C::OverloadCardsPlayed,
        C::Overdraft,
        C::SpellsOnFriendly,
        C::NonClassCardsAddedToHand,
        C::DamageToOpponentThisTurn,
        C::Bolner,
        C::BonelordFrostwhisper,
        C::Hodir,
        C::Freebird,
        C::KaelthasSpellCycle,
        C::CrashOfThunder,
    ]
};

/// 每个专用计数器双方的显示模式。键是闭合枚举，仍用 [`IndexMap`] 保序，顺序与 [`SPECIAL_COUNTER_IDS`] 一致。
pub type CounterModes = IndexMap<SpecialCounterId, CounterSideModes>;

/// 出厂计数器模式：[`SPECIAL_COUNTER_IDS`] 全部条目双方都是 `auto`。
#[must_use]
pub fn default_counter_modes() -> CounterModes {
    SPECIAL_COUNTER_IDS
        .iter()
        .map(|id| (*id, CounterSideModes::default()))
        .collect()
}
