//! Tracker ↔ 规则表（[`crate::rules`]）的唯一接缝。
//!
//! # 方法表：每一项都对应 `archive/electron-ts:src/main/hs/*` 的一个导出，逐处列出 TS 调用点
//!
//! | `RulesProvider` 方法 | TS 导出（文件:行） | tracker 侧调用点 |
//! | --- | --- | --- |
//! | [`RulesProvider::oracle_base_id`] | `hs/oracles.ts:59 oracleBaseId` | `trackerCs.ts:1997`、`trackerPools.ts:515,519`、`trackerRelated.ts:319` |
//! | [`RulesProvider::oracle_of`] | `hs/oracles.ts:63 oracleOf` | `trackerCs.ts:1968,2000`、`trackerPools.ts:223` |
//! | [`RulesProvider::held_oracle_cap`] | `hs/oracles.ts:68 heldOracleCap` | `trackerCs.ts:1992` |
//! | [`RulesProvider::secrets_eliminated_by`] | `hs/secrets.ts:315 secretsEliminatedBy` | `trackerCs.ts:1584` |
//! | [`RulesProvider::normalize_secret_id`] | `hs/secrets.ts:293 normalizeSecretId` | `trackerSecrets.ts:47,78` |
//! | [`RulesProvider::secret_ids_from_related_cards`] | `hs/secrets.ts:329 secretIdsFromRelatedCards` | `trackerSecrets.ts:66` |
//! | [`RulesProvider::secret_source_eliminations`] | `hs/secrets.ts:352 secretSourceEliminations` | `trackerSecrets.ts:67` |
//! | [`RulesProvider::secret_trigger_info`] | `hs/secrets.ts:278 secretTriggerInfo` | `trackerSecrets.ts:81` |
//! | [`RulesProvider::player_counter_tag`] | `hs/specialCounters.ts:328 PLAYER_COUNTER_TAGS` | `trackerCs.ts:578` |
//! | [`RulesProvider::counter_table_contains`] | 43 张 `counterTable(...)` 表 | 见下方 [`CounterTable`]；`trackerCs.ts:1780,1784` 直接 `.has()`，`trackerCounters.ts` 经下面三个默认方法 |
//! | [`RulesProvider::ids_touch_counter`]（默认实现） | `hs/specialCounters.ts:200 idsTouchCounter` | `trackerCounters.ts:462,533,593` |
//! | [`RulesProvider::count_played_against`]（默认实现） | `hs/specialCounters.ts:208 countPlayedAgainst` | `trackerCounters.ts:355,356,359–364,409,410` |
//! | [`RulesProvider::count_died_against`]（默认实现） | `hs/specialCounters.ts:561 countDiedAgainst` | `trackerCounters.ts:401,402,405–408` |
//! | [`RulesProvider::libram_reduction_on_play`] / [`RulesProvider::libram_reduction_on_death`] | `hs/specialCounters.ts` 的 `LIBRAM_REDUCTION_ON_PLAY/_ON_DEATH` | 经默认方法 [`RulesProvider::libram_reduction_total`]（`hs/specialCounters.ts:589`）→ `trackerCounters.ts:417,418` |
//! | [`RulesProvider::pool_kind_of`] | `hs/poolRules.ts:58 poolKindOf` | `trackerPools.ts:205` |
//! | [`RulesProvider::copies_deck_at_setup`] / [`RulesProvider::unreliable_creator`] / [`RulesProvider::passive_hero_power`] / [`RulesProvider::fizzle_source`] / [`RulesProvider::is_faceless_enigma`] / [`RulesProvider::past_secret_source`] | （TS 侧是 tracker 里写死的卡号；TD-E-109 迁进 `deckModel` / `deckAffect` / `oracles` / `secrets` 四份表） | `constructed.rs` 的 `is_azalina_copy` / `play_effect_kind` / `note_oracle_play`、`origin.rs` 的 `reliable_creator`、`pools.rs` 的 fizzle 预览、`secrets.rs` 的无面谜团与过去来源 |
//! | [`RulesProvider::creator_display_parent`] | （Rust 新增，TS 无对应；`deckModel` 的 `creatorDisplayParents`） | `opp.rs` 的 `display_creator`（对手手牌 / 召唤物与我方手牌的创建者显示） |
//!
//! ## 声明式过滤器三件
//!
//! `drawPoolOf` / `genPoolOf` / `deckAffectOf` 早期没进 trait，理由是它们的返回值
//! 形状（`GenPoolFilter` 34 个字段、含递归 `any` / `branches`；`DrawPoolFilter`；
//! `DeckAffectRule`）属规则层，在这里替规则层定死等于替它做设计。规则层落地后
//! 形状已定，直接用规则层自己的类型接进来，**不另造一份投影**：
//! [`RulesProvider::draw_pool_of`] / [`RulesProvider::gen_pool_of`] /
//! [`RulesProvider::deck_affect_of`]，三者都带「返回 `None`」的默认实现。
//!
//! 判定函数（`cardMatchesDrawPool` / `cardMatchesGenPool(Shape)` /
//! `cardMatchesDeckAffect` / `genPoolNeedsKlass`）是**纯函数**，不查表，
//! 因此不进 trait：[`super::related`] 与 [`super::pools`] 直接调
//! `crate::rules::{pools, gen_pool, deck_affect}` 的同名自由函数。
//!
//! `CardsDb::collectible_pool` 的签名也随之重整（`&GenPoolFilter` + 格式 + 职业），
//! 见 [`crate::cards_db::CardsDb::collectible_pool`]。
//!
//! ## 不属于 `RulesProvider` 的三类
//!
//! - **纯函数，不读规则 JSON**：`cthunPiecesCount` / `titanAbilitiesUsed` /
//!   `elementalStreakDisplay` / `ceaselessEvents` / `sumCounts` / `cardHasMechanic` /
//!   `cardIsElemental` —— 直接在 [`super::counters`] 里实现。
//! - **吃 `CardsDb` 闭包的计数**：`countPlayedWithMechanic` / `countPlayedSpellSchool` /
//!   `countPlayedWithType` / `countPlayedOtherClass` / `countHandWithRace` /
//!   `uniqueMinionRaces` —— 逻辑里没有规则表，只有卡库查询，实现在 [`super::counters`]。
//! - **改调用方状态的手牌附魔四件**：`applyHandAttach` / `adoptHandBuffs` /
//!   `detachEnchant` / `clearHandBuffs`（`hs/handPools.ts`）—— 它们是
//!   `ConstructedSession` 上的状态迁移，实现在 [`super::constructed`]。
//!   `handBuffVMs` 同理（只要一个 `nameOf`），实现在 [`super::opp`]。

use indexmap::IndexMap;

use crate::cards_db::CardData;
use crate::rules::deck_affect::DeckAffectRule;
use crate::rules::deck_model::SideboardKind;
use crate::rules::gen_pool::GenPoolFilter;
use crate::rules::pools::{DeckListRule, DrawPoolFilter, HandCondition};
use crate::types::OracleKind;

use super::model::GraveEntry;

/// 我方动作类型（TS `hs/secrets.ts:16 SecretTrigger`）。变体顺序同 TS 联合。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SecretTrigger {
    /// 我方打出随从
    MinionPlayed,
    /// 我方使用法术
    SpellPlayed,
    /// 我方攻击对方英雄（任意单位）
    AttackHero,
    /// 我方随从攻击对方英雄
    AttackHeroByMinion,
    /// 我方攻击对方随从
    AttackMinion,
    /// 我方随从发起攻击（任意目标）
    AttackByMinion,
    /// 我方发起任意攻击
    AttackAny,
    /// 对方随从死亡
    OppMinionDied,
    /// 我方回合结束
    EndMyTurn,
    /// 我方从牌库抽牌
    CardDrawn,
    /// 我方打出任意牌
    CardPlayed,
    /// 我方随从单次造成伤害
    MinionDealtDamage,
    /// 奥秘方回合开始（正常交接与对手额外回合，我方额外回合不算）
    OwnerTurnStart,
    /// 我方使用英雄技能
    HeroPowerUsed,
    /// 我方法术以随从为目标（封口、未被反制后落账）
    SpellTargetsMinion,
}

impl SecretTrigger {
    /// TS 侧的字面量（规则 JSON 里的键）。
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::MinionPlayed => "MINION_PLAYED",
            Self::SpellPlayed => "SPELL_PLAYED",
            Self::AttackHero => "ATTACK_HERO",
            Self::AttackHeroByMinion => "ATTACK_HERO_BY_MINION",
            Self::AttackMinion => "ATTACK_MINION",
            Self::AttackByMinion => "ATTACK_BY_MINION",
            Self::AttackAny => "ATTACK_ANY",
            Self::OppMinionDied => "OPP_MINION_DIED",
            Self::EndMyTurn => "END_MY_TURN",
            Self::CardDrawn => "CARD_DRAWN",
            Self::CardPlayed => "CARD_PLAYED",
            Self::MinionDealtDamage => "MINION_DEALT_DAMAGE",
            Self::OwnerTurnStart => "OWNER_TURN_START",
            Self::HeroPowerUsed => "HERO_POWER_USED",
            Self::SpellTargetsMinion => "SPELL_TARGETS_MINION",
        }
    }
}

/// 奥秘条件上下文（TS `hs/secrets.ts:89 SecretTriggerCtx`）。
///
/// **全字段 `Option` 是语义而非风格**：缺字段 = 「无法确认」⇒ 不排除。
/// `CsOps.secretCtx()` 只填其中 9 个，另外 5 个由事件路径按需覆盖（TS 的
/// `Partial<SecretTriggerCtx>` 叠加）。
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SecretTriggerCtx {
    /// 奥秘所有者（对手）场上随从数
    pub owner_minions_in_play: Option<i64>,
    /// 奥秘所有者场上占格数（随从 + 地标 + 未知类型实体）
    pub owner_board_occupancy: Option<i64>,
    /// 触发动作方（我方）场上随从数
    pub actor_minions_in_play: Option<i64>,
    /// 奥秘所有者手牌数
    pub owner_hand_size: Option<i64>,
    /// 动作方本回合已打出的牌数
    pub actor_cards_played_this_turn: Option<i64>,
    /// 动作方本回合已从牌库抽牌数（含本张）
    pub actor_cards_drawn_this_turn: Option<i64>,
    /// 刚打出的牌是否本回合才入手
    pub played_entered_hand_this_turn: Option<bool>,
    /// 攻击事件：目标当前带圣盾
    pub target_has_divine_shield: Option<bool>,
    /// 攻击事件：攻击者是英雄
    pub attacker_is_hero: Option<bool>,
    /// `OPP_MINION_DIED`：死亡随从带亡语
    pub died_has_deathrattle: Option<bool>,
    /// 当前是动作方回合
    pub is_actor_turn: Option<bool>,
    /// 奥秘所有者场上有卡库未确认类型的实体
    pub owner_has_unknown_in_play: Option<bool>,
    /// `MINION_DEALT_DAMAGE`：我方随从本次单笔打掉的生命值（英雄扣掉护甲吸收的量）
    pub minion_damage_dealt: Option<i64>,
    /// 奥秘方英雄在我方本回合是否受过伤（非公平游戏用）
    pub owner_hero_damaged_this_turn: Option<bool>,
}

impl SecretTriggerCtx {
    /// TS 的 `{ ...secretCtx(), ...extra }`：`extra` 里**存在**的字段覆盖基底。
    ///
    /// TS 侧 `extra` 的构造点一律用 `...(x !== undefined ? { x } : {})`，
    /// 所以「`extra` 里是 `undefined`」与「`extra` 里没这个键」同义 —— Rust 用
    /// `Option::or` 表达即可（`extra` 为 `Some` 则覆盖）。
    #[must_use]
    pub fn overlay(self, extra: &SecretTriggerCtx) -> Self {
        Self {
            owner_minions_in_play: extra.owner_minions_in_play.or(self.owner_minions_in_play),
            owner_board_occupancy: extra.owner_board_occupancy.or(self.owner_board_occupancy),
            actor_minions_in_play: extra.actor_minions_in_play.or(self.actor_minions_in_play),
            owner_hand_size: extra.owner_hand_size.or(self.owner_hand_size),
            actor_cards_played_this_turn: extra
                .actor_cards_played_this_turn
                .or(self.actor_cards_played_this_turn),
            actor_cards_drawn_this_turn: extra
                .actor_cards_drawn_this_turn
                .or(self.actor_cards_drawn_this_turn),
            played_entered_hand_this_turn: extra
                .played_entered_hand_this_turn
                .or(self.played_entered_hand_this_turn),
            target_has_divine_shield: extra
                .target_has_divine_shield
                .or(self.target_has_divine_shield),
            attacker_is_hero: extra.attacker_is_hero.or(self.attacker_is_hero),
            died_has_deathrattle: extra.died_has_deathrattle.or(self.died_has_deathrattle),
            is_actor_turn: extra.is_actor_turn.or(self.is_actor_turn),
            owner_has_unknown_in_play: extra
                .owner_has_unknown_in_play
                .or(self.owner_has_unknown_in_play),
            minion_damage_dealt: extra.minion_damage_dealt.or(self.minion_damage_dealt),
            owner_hero_damaged_this_turn: extra
                .owner_hero_damaged_this_turn
                .or(self.owner_hero_damaged_this_turn),
        }
    }
}

/// 奥秘候选的触发信息（TS `hs/secrets.ts:268 SecretTriggerInfo`）。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SecretTriggerInfo {
    /// 会被哪些我方动作检验（空 = 不在表内）
    pub triggers: Vec<SecretTrigger>,
    /// 不在触发表 / 明确永不自动排除：只能手动排除
    pub manual_only: bool,
    /// 动作发生也未必触发，排除更保守
    pub conditional: bool,
}

/// 墓地机制池种类（TS `hs/poolRules.ts:19 PoolKind`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PoolKind {
    Resurrect,
    Deathrattle,
    Murloc,
    Mech,
    Taunt,
}

/// 玩家实体上的计数器标签种类（TS `hs/specialCounters.ts:286 PlayerCounterTagKind`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayerCounterTagKind {
    Corpses,
    CorpsesSpent,
    Excavate,
    MaxResources,
    OverloadOwed,
    OverloadLocked,
    OverloadGame,
    HeroPower,
    Jade,
    Invoke,
    CthunAtk,
    CthunHp,
    CthunEye,
    CthunBody,
    CthunMaw,
    CthunHeart,
    Imbue,
    Starship,
    /// 兆示层数（`HERALD_COLOSSAL_AMOUNT`，B2-21）。
    Herald,
    /// 克苏恩技能已触发种类（`CTHUN_ABILITY1..4_USED`，F1-01）。
    CthunAbilities,
    /// 本局恢复的生命值（`AMOUNT_HEALED_THIS_GAME`，`card-support-questions.md` Q17）。
    Healed,
    /// 魔网额外触发次数（`LEYLINE_EXTRA_TRIGGER`，`card-support-questions.md` Q17）。
    LeylineTrigger,
    /// 小行星的额外伤害（`ASTEROID_EXTRA_DAMAGE`，`card-support-questions.md` Q17）。
    Asteroid,
    /// 召唤动物伙伴的牌多召唤的个数（`EXTRA_ANIMAL_COMPANION`，4629，`card-support-questions.md` Q17 第 5b 批）。
    AnimalCompanion,
}

/// `hs/specialCounters.ts` 里 43 张 `counterTable(...)` 表 + 两张 token 表的名字。
///
/// 变体名即 TS 的常量名（`counterTable('X')` 的 `X`），规则层按同名键查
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
    /// 英雄技能次数计数的激活牌（`card-support-20261106` R12）。
    HeroPowerCounterCards,
    /// 友方随从阵亡计数的激活牌（`card-support-20261106` R12）。
    DiedCounterCards,
    /// 本回合连击牌计数的激活牌：亚基巨怪（R12）。
    ComboThisTurnCounterCards,
    /// 敌方英雄本回合受击计数的激活牌：狡诈的郊狼（R12）。
    EnemyHeroHitsCounterCards,
    /// 亡语随从召唤计数的激活牌（`BE_017`，TD-E-109）。
    DeathrattleSummonsCounterCards,
    /// 随从花费法力计数的激活牌（`BE_784`，TD-E-109）。
    MinionManaCounterCards,
    /// 四古神（各 4 项技能，`titanMax` 取 4，TD-E-109）。
    OldGodIds,
    /// 弃牌数计数的激活牌：地狱公爵 / 鲜血女王（第十二轮 L2b）。
    DiscardedCounterCards,
    /// 邪能法术数计数的激活牌：贪婪的邪能钓鱼者（第十二轮 L2b）。
    FelSpellsCounterCards,
    /// 雷弗拉尔，恶念巨蛛：值表兼协同表（第十二轮 L2b）。
    RenferalIds,
    /// 塔雅·陆行本体：对手打出过她时对手侧动物伙伴计数自动显示（第十二轮第 12 族 / Q17 5b）。
    TalyaIds,
    /// 锐目侦察兵：牌库顶单张候选的查询卡（第十二轮第 11 族）。
    LookoutIds,
    /// 「替换此后的动物伙伴」三张（驯服宠物 / 迁徙的雷象 / 自由漫步）：`SUB_SPELL_END` 的 `CATAFX_TamePet_Reveal_*` 来源卡。
    AnimalCompanionUpgradeIds,
    /// 动物伙伴计数的激活牌：会召唤动物伙伴的牌 + 升级三张 + 塔雅。
    AnimalCompanionCounterCards,
    /// 2 费打出计数的激活牌：青玉守卫 / 玉莲帮捣蛋鬼（HDT `CardsPlayedFor2ManaCounter.RelatedCards`）。
    TwoManaCounterCards,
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
        }
    }
}

/// 全部 [`CounterTable`]，顺序与 `COUNTER_TABLE_NAMES` 一致。
pub const COUNTER_TABLES_ALL: [CounterTable; 98] = {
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
    ]
};

/// 规则表查询面。由 [`crate::rules::RuleSet`] 实现（`tracker::rules_impl`）；本模块只声明形状并提供 [`NoRules`] 空实现。
pub trait RulesProvider: Send + Sync {
    /* ───────────── hs/oracles ───────────── */

    /// TS `oracleBaseId`：剥集合前缀后的 oracle 基础 id。
    fn oracle_base_id(&self, card_id: &str) -> String;

    /// TS `oracleOf`：该卡属于哪种 oracle。
    fn oracle_of(&self, card_id: &str) -> Option<OracleKind>;

    /// TS `heldOracleCap`：持有期法术记录上限。
    ///
    /// TS 返回 `Number.POSITIVE_INFINITY` 表示不封顶 —— Rust 用 `None` 表达，
    /// 调用点（`trackerCs.ts:1992` 的 `spells.length >= cap`）据此改写成
    /// 「`cap` 存在且已满才跳过」。
    fn held_oracle_cap(&self, card_id: &str) -> Option<usize>;

    /* ───────────── hs/secrets ───────────── */

    /// TS `secretsEliminatedBy`：该动作在此上下文下可排除的奥秘 id（已归一）。
    fn secrets_eliminated_by(&self, trigger: SecretTrigger, ctx: &SecretTriggerCtx) -> Vec<String>;

    /// TS `normalizeSecretId`：剥前缀 + 别名归一。
    fn normalize_secret_id(&self, card_id: &str) -> String;

    /// TS `secretIdsFromRelatedCards`：创建者衍生组能生成的奥秘白名单。
    ///
    /// 三态：`None` = 衍生组混杂/为空、不下结论；`Some(vec)` = 明确白名单。
    fn secret_ids_from_related_cards(&self, related: &[CardData]) -> Option<Vec<String>>;

    /// TS `secretSourceEliminations`：白名单之外的候选一律排除（全排除时 fail-close 返回空）。
    fn secret_source_eliminations(
        &self,
        pool_ids: &[String],
        allowed: Option<&[String]>,
    ) -> Vec<String>;

    /// TS `secretTriggerInfo`。
    fn secret_trigger_info(&self, normalized_card_id: &str) -> SecretTriggerInfo;

    /* ───────────── hs/specialCounters ───────────── */

    /// TS `PLAYER_COUNTER_TAGS[tag]`。
    fn player_counter_tag(&self, tag: &str) -> Option<PlayerCounterTagKind>;

    /// 某张表是否含该 id。**调用方传的是原始 cardId**，归一（`stripSetPrefix`）
    /// 由实现方负责 —— TS 的 `table.has(stripSetPrefix(id))` 就在各 helper 里。
    fn counter_table_contains(&self, table: CounterTable, card_id: &str) -> bool;

    /// TS `LIBRAM_REDUCTION_ON_PLAY[stripSetPrefix(id)]`。
    fn libram_reduction_on_play(&self, card_id: &str) -> Option<i64>;

    /// TS `LIBRAM_REDUCTION_ON_DEATH[stripSetPrefix(id)]`。
    fn libram_reduction_on_death(&self, card_id: &str) -> Option<i64>;

    /* ───────────── hs/poolRules ───────────── */

    /// TS `poolKindOf(cardId)`：只认白名单，不按卡名猜。
    fn pool_kind_of(&self, card_id: &str) -> Option<PoolKind>;

    /* ─────── 声明式过滤器三件（`dynamicRelated` 的三支用） ─────── */

    /// TS `poolRules.drawPoolOf`。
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

    /// 手牌条件（本局 / 本回合 / 上回合 / 牌库张数 / 起始随从总消耗；第十二轮 L3b）。
    fn hand_condition_of(&self, card_id: &str) -> Option<&HandCondition> {
        let _ = card_id;
        None
    }

    /// TS `outFinder.genPoolOf`。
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

    /// 每局一次（U-8）：查询卡的规则。默认实现返回 `None` = 「没有这张表」。
    fn once_per_game_of(
        &self,
        card_id: &str,
    ) -> Option<crate::rules::once_per_game::OncePerGameRule> {
        let _ = card_id;
        None
    }

    /// TS `deckAffect.deckAffectOf`。
    fn deck_affect_of(&self, card_id: &str) -> Option<&DeckAffectRule> {
        let _ = card_id;
        None
    }

    fn player_effect_of(
        &self,
        card_id: &str,
    ) -> Option<&crate::rules::deck_affect::PlayerEffectRule> {
        let _ = card_id;
        None
    }

    /// CREATOR 是这张卡的实体算不算来源确定的敌方复制（`deckAffect.json` 的
    /// `copiedFromOpponentCreators`，IR-A2-06-r1 / r2；Rust 新增，TS 无对应）。
    /// 默认 `false` = 不认任何 creator（裂魂者阿扎莉娜另由 tracker 的既有口径认）。
    fn copies_from_opponent(&self, creator_card_id: &str) -> bool {
        let _ = creator_card_id;
        false
    }

    /// 这张附魔是否已知会给宿主**赋予**印刷上没有的机制（`deckAffect.json` 的 `grantedMechanics`，
    /// H-119；Rust 新增，TS 无对应）。手牌池按印刷机制筛手牌，某侧手里有实体挂着这样的附魔时，
    /// 判该机制的手牌池整块不出。默认 `false` = 不认任何附魔。
    fn enchantment_grants_mechanic(&self, enchantment_id: &str, mechanic: &str) -> bool {
        let _ = (enchantment_id, mechanic);
        false
    }

    /* ─────── 卡组模型（`data/rules/deckModel.json`，WP-1B；都带「不知道」的默认实现） ─────── */

    /// 备牌区主人的类型（B2-02 / B2-18）。先按卡牌 id，查不到再按 dbf；未登记返回 `None`，
    /// 未登记的主人不输出备牌区分组（剩余张数拿不准，按 U-7 不显示）。
    fn sideboard_kind(&self, owner_card_id: Option<&str>, owner_dbf: i64) -> Option<SideboardKind> {
        let _ = (owner_card_id, owner_dbf);
        None
    }

    /// 我方打出这张后牌库整体变形 / 送进虚空，卡组模型不再可信（B2-16）。
    fn deck_taint_on_play(&self, card_id: &str) -> bool {
        let _ = card_id;
        false
    }

    /// 这张卡过了调度就不在牌库里（开局拆分，B2-16）。
    fn deck_consumed_at_start(&self, card_id: &str) -> bool {
        let _ = card_id;
        false
    }

    /* ─────── TD-E-109：此前写死在 tracker 里的卡号（都带「不知道」的默认实现） ─────── */

    /// CREATOR 是这张卡的发牌期 `CREATED → DECK` 实体算进牌库（`deckModel.json` 的
    /// `setupDeckCopyCreators`：裂魂者阿扎莉娜把 20 张对手牌库的复制洗进自己牌库）。
    fn copies_deck_at_setup(&self, creator_card_id: &str) -> bool {
        let _ = creator_card_id;
        false
    }

    /// CREATOR 指向这张卡不能证明「本局生成」（`deckModel.json` 的 `unreliableCreators`：
    /// 视界术、威兹班、规划狂人、进化融合怪……来源账本不把它当可信创建者）。缺省实现没有表，按「不知道就不信」
    /// 回 `true`（复审 H-166：表没装上时六张例外失效、「非起始卡组」池会列错，降级方向要与其它表一致）。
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

    /* ───────────── 由上面几项推出的默认实现（与 TS 逐行等价） ───────────── */

    /// TS `idsTouchCounter(ids, table)`。
    fn ids_touch_counter(&self, ids: &[&str], table: CounterTable) -> bool {
        ids.iter().any(|id| self.counter_table_contains(table, id))
    }

    /// TS `countPlayedAgainst(playedMap, table)`（调用点一律传 `Map<string, number>`）。
    fn count_played_against(&self, played: &IndexMap<String, i64>, table: CounterTable) -> i64 {
        played
            .iter()
            .filter(|(id, _)| self.counter_table_contains(table, id))
            .map(|(_, n)| *n)
            .sum()
    }

    /// TS `countDiedAgainst(grave, table)`。
    fn count_died_against(&self, grave: &IndexMap<String, GraveEntry>, table: CounterTable) -> i64 {
        grave
            .values()
            .filter(|g| g.kind == crate::types::GraveKind::Died)
            .filter(|g| self.counter_table_contains(table, &g.card_id))
            .map(|g| g.count)
            .sum()
    }

    /// TS `libramReductionTotal(played, grave)`。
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
            if g.kind != crate::types::GraveKind::Died {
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
/// 语义与 TS 侧「规则 JSON 缺失 → 空表降级」一致（`hs/ruleData.ts:7-8`
/// 的「半张表比没有表更糟」口径）：不排除任何奥秘、不点亮任何协同、不识别任何 oracle。
/// 金标对拍据此把受影响字段放进掩码，见 `crates/hm-golden/tests/tracker_vm.rs` 文件头。
#[derive(Debug, Default, Clone, Copy)]
pub struct NoRules;

impl RulesProvider for NoRules {
    fn oracle_base_id(&self, card_id: &str) -> String {
        // TS 的 oracleBaseId 在无规则表时仍会剥集合前缀；保持这一层，held3 的同卡归一在空表下
        // 也只是「判不中」而非乱判（拍快照的判定已改走 `fizzle_source`，空表下一律不拍，TD-E-109）。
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
    use crate::types::GraveKind;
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
            fn oracle_of(&self, _c: &str) -> Option<crate::types::OracleKind> {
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

    #[test]
    fn ctx_overlay_keeps_base_when_extra_absent() {
        let base = SecretTriggerCtx {
            owner_minions_in_play: Some(2),
            is_actor_turn: Some(true),
            ..SecretTriggerCtx::default()
        };
        let merged = base.overlay(&SecretTriggerCtx {
            attacker_is_hero: Some(true),
            ..SecretTriggerCtx::default()
        });
        assert_eq!(merged.owner_minions_in_play, Some(2));
        assert_eq!(merged.is_actor_turn, Some(true));
        assert_eq!(merged.attacker_is_hero, Some(true));
        let overridden = base.overlay(&SecretTriggerCtx {
            owner_minions_in_play: Some(9),
            ..SecretTriggerCtx::default()
        });
        assert_eq!(overridden.owner_minions_in_play, Some(9));
    }
}
