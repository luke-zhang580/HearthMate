//! Power.log 事件的形状。
//!
//! `PowerEvent` 是 `#[serde(tag = "type")]` 的内部标签枚举：JSON 里判别键是 `type`，变体名是
//! `type` 字面量的大驼峰形式（经 `rename_all = "camelCase"` 回到原字面量）。
//!
//! 数字口径同 [`hm_contract::types`]：实体 id / 玩家 id / 回合 / 计数一律 `i64`。
//!
//! 事件流本身由 [`crate::log::power`] 产出；本模块只定义形状。

use std::num::{NonZeroI64, NonZeroU64};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError};

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};

/// 实时牌库揭示的进程内来源事实；重连快照和开局定义保持未知。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LiveDeckReveal {
    #[default]
    None,
    /// 本次更新公开了不同于解析器缓存的身份。
    Revealed,
    /// 本次更新再次公开同一身份，仅更新公开知识，不重复结算身份变化。
    Confirmed,
}

/// Effect directly enclosing a hidden transformation of this hand entity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum HandTransformCause {
    HandTrigger {
        source: i64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mirror: Option<HandMirrorRoll>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        imposter: Option<HandImposter>,
    },
    Alarashi {
        source: i64,
        play_seq: NonZeroI64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        attack: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        health: Option<i64>,
    },
    Rafaam {
        source: i64,
        play_seq: NonZeroI64,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        core_reprint: bool,
    },
    GoldenKobold {
        source: i64,
        play_seq: NonZeroI64,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        manager_token: bool,
    },
    ChalkArtist {
        source: i64,
        play_seq: NonZeroI64,
    },
    RelativeCost(HandCostTransform),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HandImposter {
    Durnholde,
    BlackMorass,
    MountHyjal,
}

impl HandImposter {
    pub(crate) fn from_card(id: &str) -> Option<Self> {
        match crate::card_id::strip_set_prefix(id) {
            "WON_026" => Some(Self::Durnholde),
            "WON_039" => Some(Self::BlackMorass),
            "WON_077" => Some(Self::MountHyjal),
            _ => None,
        }
    }

    pub(crate) fn card_id(self) -> &'static str {
        match self {
            Self::Durnholde => "WON_026",
            Self::BlackMorass => "WON_039",
            Self::MountHyjal => "WON_077",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HandMirror {
    Chameleos,
    DisguisedKthir,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct HandMirrorRoll {
    pub effect: HandMirror,
    pub seq: i64,
}

impl HandMirror {
    pub fn from_card(id: &str) -> Option<Self> {
        match crate::card_id::strip_set_prefix(id) {
            "GIL_142" => Some(Self::Chameleos),
            "TTN_741" => Some(Self::DisguisedKthir),
            _ => None,
        }
    }

    pub(crate) fn card_id(self) -> &'static str {
        match self {
            Self::Chameleos => "GIL_142",
            Self::DisguisedKthir => "TTN_741",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HandCostTransform {
    pub source: i64,
    pub play_seq: NonZeroI64,
    pub effect: HandCostEffect,
    pub previous_cost: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HandCostEffect {
    EnergyShaper,
    TheStarsAlign,
}

impl HandCostEffect {
    pub(crate) fn card_id(self) -> &'static str {
        match self {
            Self::EnergyShaper => "RLK_545",
            Self::TheStarsAlign => "TTN_485",
        }
    }
}

/// Power.log 解析出的一条事件。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum PowerEvent {
    /// A hand spell's published target check for a friendly minion that reacts to spells cast on itself.
    SpellTargetOption {
        spell: i64,
        target: i64,
        allowed: bool,
    },
    /// Public Choose One face in the current packet. Its target rows use the child entity.
    SpellTargetBranch {
        spell: i64,
        child: i64,
        card_id: String,
    },
    /// The next options packet or game-state change invalidated the previous target checks.
    SpellTargetOptionsExpired,
    /// Both choice entities observed in a completed Uluu hand refresh.
    UluuChoices {
        entity_id: i64,
        controller: i64,
        cards: [String; 2],
    },
    /// CREATE_GAME。
    GameStart {
        /// 由重连/追赶合成，而非日志里真有一行 CREATE_GAME
        #[serde(default, skip_serializing_if = "Option::is_none")]
        synthesized: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reconnect: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        log_time: Option<String>,
    },

    /// GameEntity 的对局元信息。
    GameMeta {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        build_number: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        game_type: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        format_type: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        scenario_id: Option<i64>,
    },

    /// 本地玩家解析结果。
    LocalPlayer {
        player_id: i64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
    },

    /// 回合切换。
    Turn { turn: i64, current_player_id: i64 },

    /// Deck entries at the end of Hogger's opening trigger. Hidden entries have no face.
    HoggerDeckCopies {
        source: i64,
        controller: i64,
        copies: Vec<(i64, Option<String>)>,
    },

    /// A face shown with an explicit physical Hogger as CREATOR.
    HoggerCopyRevealed {
        source: i64,
        controller: i64,
        entity: i64,
        card_id: String,
    },

    /// Physical sideboard entries witnessed in the Commander's own setup trigger.
    BeatrixDeckCopies {
        source: i64,
        controller: i64,
        copies: Vec<(i64, Option<String>)>,
    },
    BeatrixCopyRevealed {
        source: i64,
        controller: i64,
        entity: i64,
        card_id: String,
    },
    /// The physical box and its contents at the end of a confirmed Repackage resolution.
    RepackagedBox {
        source: i64,
        source_controller: i64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        play_seq: Option<NonZeroI64>,
        entity: i64,
        controller: i64,
        contents: Vec<(i64, String)>,
    },
    /// The named hand minion matched to a new jar in the same Toru resolution.
    SpecimenJarContents {
        entity_id: i64,
        contents_card_id: String,
    },
    /// A hero power publicly created in this physical Mug'Zee's own opening trigger.
    MugZeeOpeningPower {
        source: i64,
        controller: i64,
        entity: i64,
        card_id: String,
    },

    /// The Soloist offered at least one choice during this particular hand play.
    SoloistSecretOffered {
        source: i64,
        controller: i64,
        play_seq: NonZeroI64,
    },
    /// Raith's own battlecry is about to resolve; subsequent attacks can add more Reborn minions.
    RaithBattlecry {
        source: i64,
        controller: i64,
        play_seq: NonZeroI64,
    },
    /// The Oathstone is about to resolve its own spell effect.
    AzureOathstoneCast {
        source: i64,
        controller: i64,
        play_seq: NonZeroI64,
    },
    /// The hammer's own trigger resolved a public spell without a native hover link.
    ArchaedasHammerSpell {
        weapon: i64,
        controller: i64,
        card_id: String,
    },
    /// A public change to the Translator's own face during its direct play.
    TomeTranslatorDecoded {
        source: i64,
        controller: i64,
        play_seq: NonZeroI64,
        card_id: String,
    },
    /// A visible Imp-formant entered the other player's deck from an identified effect.
    ImpFormantInserted {
        deck_entity: i64,
        source: i64,
        source_card_id: String,
        source_controller: i64,
        play_seq: Option<NonZeroI64>,
    },
    /// The draw of an Imp-formant created a distinct entity on the other side.
    ImpFormantDrawSummon {
        deck_entity: i64,
        summoned_entity: i64,
        controller: i64,
        stats: (Option<i64>, Option<i64>),
    },
    /// This completed Arcane Seal cast actually triggered the named C'Thun ability.
    ArcaneSealAbility {
        source: i64,
        controller: i64,
        block_seq: NonZeroI64,
        ability_card_id: String,
    },
    /// A named component completed its POWER within the matching trial's resolution.
    KazakusTrialComponentResolved {
        trial: i64,
        trial_card_id: String,
        controller: i64,
        component: i64,
        component_card_id: String,
    },
    /// Abilities observed resolving during this exact play.
    #[serde(rename = "cthunBattlecryAbilities")]
    CthunAbilitiesResolved {
        source_card_id: String,
        source: i64,
        controller: i64,
        block_seq: NonZeroI64,
        ability_card_ids: Vec<String>,
    },
    /// A delayed or after-attack trigger and its actual executed C'Thun skills.
    CthunAbilitiesTriggered {
        source_card_id: String,
        source: i64,
        controller: i64,
        block_seq: NonZeroI64,
        ability_card_ids: Vec<String>,
    },
    /// A public Finale enchantment names its physical spell and generated recipient.
    DemonicDynamicsFinale {
        source: i64,
        target: i64,
        controller: i64,
    },
    /// A completed Dark Gift effect and its parent both identified this hand or deck entity.
    DarkGiftGranted {
        target: i64,
        effect: i64,
        card_id: String,
        controller: i64,
    },
    /// Public face of one of the two Trust Fall discoveries. When both hand stats
    /// were exposed together, the partner's printed stats can also be inferred.
    TrustFallPartner {
        hand: i64,
        source: i64,
        controller: i64,
        revealed: String,
        combined: Option<[i64; 2]>,
    },
    /// A correct guess identifies a hand card and can award us a copy from a specific opposing play.
    SuspiciousGuessCopy {
        /// When the original opposing slot is no longer identifiable, this is our visible reward.
        hand: i64,
        /// The original opposing PLAY and the distinct entity awarded to our hand.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        received: Option<(NonZeroI64, NonZeroI64)>,
        source: i64,
        source_card: String,
        controller: i64,
        card_id: String,
    },
    /// The same Titan ability created this public minion and a copy in hand.
    TitanSpawnCopy {
        hand: i64,
        source: i64,
        controller: i64,
        card_id: String,
    },
    /// Mana cost inferred from one Ivory Knight or Ivory Rook battlecry and its hand entity.
    IvoryDiscoveryCost {
        hand: i64,
        source: i64,
        source_card: String,
        controller: i64,
        amount: i64,
        at_least: bool,
    },
    /// A Follow the Footsteps player enchant identified the new hand card and its physical carrier.
    FootstepsHandSource {
        hand: i64,
        carrier: i64,
        marker: i64,
        controller: i64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        play_seq: Option<NonZeroI64>,
    },
    /// Public faces of other options from the choice that put this entity in hand.
    UnchosenHandOptions {
        target: i64,
        source: i64,
        source_card: String,
        cards: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cost_delta: Option<i64>,
    },
    /// An option chosen for this hidden assembled hand card later disclosed its half.
    AssemblyOptionRevealed {
        target: i64,
        source: i64,
        controller: i64,
        option: i64,
        donor: AssemblyDonor,
    },
    /// Two physical hand entries from one completed Thistle Tea Set resolution.
    TeaSetHandPair {
        source: i64,
        controller: i64,
        cards: [i64; 2],
    },
    /// The Pirate and Elemental, in that order, from a single completed Fool's Gold POWER.
    FoolsGoldHandPair {
        source: i64,
        controller: i64,
        play_seq: NonZeroI64,
        cards: [i64; 2],
    },
    /// The Crewmate, Demon, and Crewmate in adjacent hand slots from one cast.
    EmergencyMeetingHandGroup {
        source: i64,
        controller: i64,
        play_seq: NonZeroI64,
        cards: [i64; 3],
    },
    /// A printed Icebelt drew these two hand entities and directly summoned a Water Elemental.
    IcebeltDrawPair {
        source: i64,
        controller: i64,
        cards: [i64; 2],
        card_types: [Option<String>; 2],
        /// Each draw was followed by a distinct direct summon before the next draw or block end.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        both_non_minions: bool,
    },
    /// An observed transformation replaced a hand identity before the new face is public.
    HiddenHandTransform {
        entity_id: i64,
        controller: i64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cause: Option<HandTransformCause>,
    },
    TransmogrifierResult {
        entity_id: i64,
        controller: i64,
        source: i64,
        block_seq: NonZeroI64,
        displayed_in_trigger: bool,
    },

    /// Public minions created by one completed Replicating Spore resolution.
    ReplicatingSporeSummons { controller: i64, cards: Vec<String> },

    /// The Atlas's explicit queue size and identities linked to exact pending tokens.
    GodfreyQueue {
        atlas_entity_id: i64,
        controller: i64,
        count: i64,
        known_cards: Vec<(i64, String)>,
    },

    /// 明确 TRIGGER / TriggerKeyword=SECRET。与奥秘离区、施放事件独立。
    SecretTriggered {
        entity_id: i64,
        card_id: String,
        controller: i64,
        block_seq: i64,
        /// 触发所在根块（栈底帧）的序号，与 `ActionCheckpoint.block_seq` 同一编号；
        /// 触发块本身在根级时等于 `block_seq`。漏 `BLOCK_END` 的损坏日志挤掉过栈底时，
        /// 这里是仍在栈里的最老一帧。
        root_block_seq: i64,
    },

    /// 调度窗口开/关（STEP=BEGIN_MULLIGAN）。
    Mulligan { active: bool },

    /// 实体跨区移动。只由解析器产生：块上下文不进 JSON，所以这一支不能从 JSON 读回
    /// （读到 `"type":"zone"` 直接报未知变体，不再静默得到「块信息未知」）。
    #[serde(skip_deserializing)]
    Zone {
        entity_id: i64,
        card_id: String,
        controller: i64,
        from: String,
        to: String,
        during_mulligan: bool,
        being_played: bool,
        setup_phase: bool,
        /// 品质：0 普通 / 1 金色 / 2 钻石 / 3 异画
        premium: i64,
        /// 创建者卡牌 id（由 CREATOR 实体标签解析；拿不到则缺省）
        #[serde(default, skip_serializing_if = "Option::is_none")]
        creator_card_id: Option<String>,
        /// 创建者卡牌 dbfId（CREATOR_DBID 标签，如裂魂者的敌方复制会携带）
        #[serde(default, skip_serializing_if = "Option::is_none")]
        creator_dbf_id: Option<i64>,
        /// 移动前的控制者（换控+换区同块发生时与 controller 不同，如「洗进对手牌库」）
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from_controller: Option<i64>,
        /// 本次离开 SECRET 区发生在该奥秘自己的 TRIGGER 块内（=触发揭示，非被摧毁）。恒序列化。
        secret_triggered: bool,
        /// 实体带 DORMANT 标签（休眠入场不触发打出类奥秘）。恒序列化。
        dormant: bool,
        /// 实体带 DEATHRATTLE 标签（含动态赋予的亡语；救赎/轮回条件用）。恒序列化。
        deathrattle: bool,
        /// 实体带 REBORN 标签（复生占回腾出的格，与亡语同样阻断救赎/轮回排除）。恒序列化。
        reborn: bool,
        /// 日志 CARDTYPE（未揭示时可能为 INVALID / 缺省）
        #[serde(default, skip_serializing_if = "Option::is_none")]
        card_type: Option<String>,
        /// CHANGE_ENTITY/TRANSFORMING_ENTITY 与本次区移动发生在同一定义块。
        /// 为假时省略字段，为真时序列化为 `true`。
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        identity_changed: bool,
        /// 该区状态来自重连或合成快照的实体定义，而非实时移区。
        /// 为假时省略字段，为真时序列化为 `true`。
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        synthesized_snapshot: bool,
        /// 这次打出的 PLAY 块内嵌套了奥秘的 TRIGGER（法术反制等先于延迟发出的 ZONE=PLAY 到达）：
        /// 打出已被奥秘响应，不按「已施放 / 已打出」排除其它奥秘。为假不序列化。
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        secret_triggered_in_play: bool,
        /// 解析器附带的块上下文（块序号 / 发起方 / CREATOR 控制者 / 抽牌来源 / 打出目标 / 来源事实 /
        /// 打出目标实体 / 块发起实体）。
        /// **只在进程内流转**：不序列化、不进 `events.jsonl` 金标。
        #[serde(skip_serializing)]
        block_ctx: Box<ZoneBlockCtx>,
    },

    /// 控制权变更（精神控制/偷手牌/换手牌等），zone 不变。
    ControlChange {
        entity_id: i64,
        card_id: String,
        from_controller: i64,
        to_controller: i64,
        zone: String,
    },

    /// 创建者信息后补（实体入区后才收到 CREATOR/CREATOR_DBID 标签）。
    CreatorUpdate {
        entity_id: i64,
        controller: i64,
        zone: String,
        #[serde(skip)]
        creator_entity_id: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        creator_card_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        creator_dbf_id: Option<i64>,
    },

    /// 实体身份揭示。
    Reveal {
        /// 解析器确认的实时牌库揭示，不含开局和快照；只在进程内流转。
        #[serde(skip)]
        deck_observation: LiveDeckReveal,
        entity_id: i64,
        card_id: String,
        controller: i64,
        zone: String,
        premium: i64,
        /// CHANGE_ENTITY / TRANSFORMING_ENTITY 改写身份，而非普通 SHOW 揭示。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        identity_changed: Option<bool>,
        /// 创建者卡牌 dbfId（CREATOR_DBID 标签）
        #[serde(default, skip_serializing_if = "Option::is_none")]
        creator_dbf_id: Option<i64>,
        /// 创建者卡牌 id（由 CREATOR 实体标签解析）
        #[serde(default, skip_serializing_if = "Option::is_none")]
        creator_card_id: Option<String>,
    },

    /// 斗蛐蛐（META_DATA Meta=JOUST）：双方各从牌库亮一张，随后放回。
    ///
    /// 身份因此已知、位置未知——对手牌库知识模型的一条来源。
    Joust {
        entity_id: i64,
        card_id: String,
        controller: i64,
        zone: String,
    },

    /// 日志明确洗牌：只作废顺序，保留已经公开的牌库成员身份。
    DeckShuffled { player_id: i64 },
    /// A deck-transforming effect explicitly marked this existing deck slot.
    DeckTransformTarget {
        entity_id: i64,
        controller: i64,
        source: i64,
        source_card_id: String,
        play_seq: NonZeroI64,
        #[serde(default)]
        face_revealed: bool,
    },

    /// Both hand cards are public as a multiset. Their positions are not paired with their faces.
    WorldPillarHand {
        controller: i64,
        source: i64,
        play_seq: NonZeroI64,
        hand: [i64; 2],
        cards: [String; 2],
    },

    /// The revealed choice proxies and their destinations agree for one discovery.
    DiscoverShuffleResult {
        controller: i64,
        source_entity_id: i64,
        source_card_id: String,
        play_seq: NonZeroI64,
        hand_entity_id: i64,
        selected: String,
        shuffled: Vec<String>,
    },

    /// The movement actually cast by this play, with its separately observed shuffle.
    SymphonyResolved {
        controller: i64,
        source_entity_id: i64,
        play_seq: NonZeroI64,
        movement_entity_id: i64,
        selected: String,
        shuffled: Vec<String>,
    },

    /// One completed Relic cast, including automatic casts and observable repeats.
    RelicCast {
        controller: i64,
        entity_id: i64,
        card_id: String,
        cast_seq: NonZeroI64,
        total_observed: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        xymox: Option<XymoxRelicSource>,
    },

    /// Physical hand entries resulting from one observed Discover play.
    HandDiscoveryResult {
        source: i64,
        source_card_id: String,
        play_seq: NonZeroI64,
        controller: i64,
        cards: Vec<HandDiscoveryCard>,
    },

    /// The source offered a choice from a deck, before any card leaves it.
    DeckDiscoverOffered {
        source: i64,
        source_card_id: String,
        controller: i64,
        play_seq: NonZeroI64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        enemy_deck_controller: Option<i64>,
    },

    /// A public target of this specific enemy-deck effect, recorded at resolution.
    EnemyDeckEffectResult {
        source_card_id: String,
        controller: i64,
        source_entity_id: i64,
        play_seq: NonZeroI64,
        entity_id: i64,
        card_id: String,
        moved_to_top: bool,
    },

    /// 卡牌效果公开的置顶 / 置底；不把普通 SHOW_ENTITY 推断成牌库顶。
    DeckEdge {
        entity_id: i64,
        controller: i64,
        card_id: String,
        edge: hm_contract::types::DeckPositionNamed,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        observed_cost: Option<i64>,
    },

    /// The selected draw alternative moved the current top card to the bottom.
    /// Its identity and entity link can remain private.
    DeckTopToBottom {
        controller: i64,
        entity_id: Option<i64>,
        card_id: String,
    },

    /// Cast-when-drawn copies tied to a specific shuffle resolution.
    #[serde(alias = "runicAdornmentCopies")]
    DrawnSpellCopies {
        controller: i64,
        source_entity_id: i64,
        source_card_id: String,
        play_seq: NonZeroI64,
        card_id: String,
        entities: Vec<i64>,
    },

    /// A public spell finished its own CASTS_WHEN_DRAWN trigger.
    DrawnSpellCast {
        entity_id: i64,
        controller: i64,
        card_id: String,
        creator_entity_id: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cast_seq: Option<NonZeroI64>,
    },

    /// A Noxious Bribe hand identity confirmed by its visible counterpart.
    NoxiousBribeCopy {
        entity_id: i64,
        controller: i64,
        source_entity_id: i64,
        card_id: String,
    },

    /// 手牌 / 牌库计数。
    ///
    /// 玩家 id → 张数；JSON 里键是字符串（`{"1":3}`）。这里**有意**用 `IndexMap<String, i64>`
    /// 而不是 `IndexMap<i64, i64>`：
    /// `#[serde(tag = "type")]` 的内部标签枚举要先把整条记录缓冲成 `serde::__private::Content`
    /// 才能读出判别键，而缓冲后的 map 键是 `Content::String`，无法再按 `i64` 解读
    /// （报 `invalid type: string "1", expected i64`）。键的整数语义由调用方
    /// `key.parse::<i64>()` 恢复。
    Counts {
        hand: IndexMap<String, i64>,
        deck: IndexMap<String, i64>,
    },

    /// 英雄实体。
    Hero {
        player_id: i64,
        hero_card_id: String,
        /// 英雄实体自己的 `CLASS` 标签（卡库 `cardClass` 口径的职业名）：卡库还没收录的
        /// 新英雄皮肤靠它定职业。标签缺席或为 `NEUTRAL`（战棋英雄）时缺省
        #[serde(default, skip_serializing_if = "Option::is_none")]
        card_class: Option<String>,
    },

    /// The active hero changed after the starting hero was published.
    CurrentHero {
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        keep_prior_class: bool,
        player_id: i64,
        hero_card_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        card_class: Option<String>,
    },

    /// 攻击。
    Attack {
        attacker_controller: i64,
        attacker_is_hero: bool,
        target_controller: i64,
        target_is_hero: bool,
        /// 目标当前带圣盾（自动防御矩阵不触发）；目标信息不足时缺省
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target_has_divine_shield: Option<bool>,
        /// A third character was publicly eligible for a redirected attack.
        #[serde(skip)]
        has_redirect_target: Option<bool>,
        #[serde(skip)]
        attack_resolution: Option<SecretAction>,
        #[serde(skip)]
        secret_action: Option<SecretAction>,
    },

    /// 实体受到伤害：`Meta=DAMAGE` 元数据包列出的受击者。
    ///
    /// 仅构筑发出：英雄只认当前在场英雄，随从只认 ATTACK 块的被攻击者。生命 `DAMAGE` 标签的增量
    /// 不算受伤（护甲换血、设定生命值也会推高它）。
    Damage {
        entity_id: i64,
        controller: i64,
        card_id: String,
        is_hero: bool,
        /// 本次伤害量（`Meta=DAMAGE` 的量，含被护甲吸收的部分，恒 >0）
        amount: i64,
        /// `amount` 里被护甲吸收的部分：
        /// - 随从，或护甲已知为 0 的英雄：`Some(0)`；
        /// - 护甲为正的英雄：客户端紧接着这条元数据写该英雄的 ARMOR 新值，降量落在 `1..=amount`
        ///   时给 `Some(降量)`（部分吸收小于 `amount`，全吸收等于 `amount`）；
        /// - 护甲未知（重连快照、中途接入等不补 0 的情形）、一个元数据包列了多个目标、紧接着的
        ///   不是该英雄的 ARMOR 降值：缺省，不猜。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        armor_absorbed: Option<i64>,
        /// 攻击归因：栈顶是 ATTACK 块本身、受击者是该块当前目标时才给出。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        attacker_entity_id: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        attacker_controller: Option<i64>,
        /// 攻击者 CARDTYPE 已确认为 MINION 才为 true；CARDTYPE 未知时缺省（不下结论）
        #[serde(default, skip_serializing_if = "Option::is_none")]
        attacker_is_minion: Option<bool>,
        #[serde(skip)]
        secret_action: Option<SecretAction>,
    },

    /// 疲劳。
    Fatigue { player_id: i64, value: i64 },

    /// 发现/三选：EntityChoices 候选（ChoiceType=GENERAL）。
    Discover {
        choice_id: i64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        player_id: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        source_card_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        source_entity_id: Option<i64>,
        /// The card that created the visible choice effect, when its controller and entity agree.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        originating_card_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        originating_entity_id: Option<i64>,
        cards: Vec<DiscoverChoice>,
    },

    /// 发现结束。
    DiscoverEnd {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        choice_id: Option<i64>,
    },

    /// A local choice of one of Aya's three upgrade options, tied to its source.
    AyaCoinChoice {
        source_entity_id: i64,
        controller: i64,
        card_id: String,
    },
    /// The public start of an Aya battlecry, including a choice with no visible transform targets.
    AyaCoinResolution {
        source_entity_id: i64,
        controller: i64,
        block_seq: i64,
    },
    /// A public effect replaced the contents of an existing hidden hand slot.
    HandSpellReplaced {
        entity_id: i64,
        controller: i64,
        effect_card_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        source_entity_id: Option<i64>,
    },

    /// 玩家实体计数器标签（尸体/挖掘/最大法力/过载/英雄技能/克苏恩/青玉/祈求/碎片）。
    PlayerTag {
        player_id: i64,
        tag: String,
        value: i64,
    },

    /// 实体标签变更。
    EntityTag {
        /// Matching payer cancellation already belongs to an unpublished payment.
        /// Internal ordering fact; other tag consumers and event JSON are unchanged.
        #[serde(skip)]
        pending_two_mana_cancelled: bool,
        /// This COST republishes a previously consumed log observation.
        #[serde(skip)]
        cached_cost: bool,
        entity_id: i64,
        controller: i64,
        card_id: String,
        tag: String,
        value: i64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        card_type: Option<String>,
        /// 实体当前 ZONE；构筑英雄血甲只认 PLAY
        #[serde(default, skip_serializing_if = "Option::is_none")]
        zone: Option<String>,
    },

    /// 战棋 Duo：玩家实体的 TEAM_ID（同队同值），tracker 用于队友识别。
    PlayerTeam { player_id: i64, team_id: i64 },

    /// DebugPrintGame 玩家战网名（UNKNOWN HUMAN PLAYER 不下发）。
    PlayerName { player_id: i64, name: String },

    /// 对局结束。
    GameOver {
        result: String,
        turns: i64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        my_name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        opp_name: Option<String>,
        /// localPlayer 是否可信（战绩是否可记）。以下情形为 false：
        /// localPlayerId 未解析（=0）、仅靠 turn≤1 揭示的弱启发解析、
        /// 观战局（==== Begin Spectating 标记）、重连合成局（无 CREATE_GAME）。
        local_resolved: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        log_time: Option<String>,
        /// 观战模式内结束的对局
        #[serde(default, skip_serializing_if = "Option::is_none")]
        spectated: Option<bool>,
    },

    /// 回溯（Rewind）日志标记。USED_REWIND 也出现在重新结算后的定义中，
    /// 单独的标记不能代表整回合都在重放；真正撤销由 ActionRollback 指定。
    /// `source` 是识别依据：`GAME_RESET`（块）/ `RESET_GAME`（行）/ `USED_REWIND`（标签）。
    Rewind { source: String },

    /// 顶层 PLAY 开始前的状态边界，包括尚未揭示的对手卡牌和英雄技能。
    /// 只保留最近一个动作，内层自动 PLAY 不得覆盖它。
    ActionCheckpoint { entity_id: i64, block_seq: i64 },

    /// GAME_RESET 来源与最近动作、回合都匹配，恢复该动作开始前的状态。
    ActionRollback { block_seq: i64 },

    /// A real payment exhausted the active player's mana during this PLAY.
    ManaExhausted {
        player_id: i64,
        block_seq: i64,
        #[serde(skip)]
        resolution: Option<PlayTargetObservation>,
        #[serde(skip)]
        secret_action: Option<SecretAction>,
    },

    /// Remaining mana was exactly zero at the live MAIN_END step.
    TurnEndedWithoutMana { player_id: i64, turn: i64 },

    /// The active player's public play counter advanced inside a hand play.
    CardPlayCount {
        player_id: i64,
        turn: i64,
        count: i64,
        block_seq: i64,
        #[serde(skip)]
        resolution: Option<PlayTargetObservation>,
        #[serde(skip)]
        secret_action: Option<SecretAction>,
    },

    /// The active player reached the second draw of the turn.
    SecondCardDrawn {
        player_id: i64,
        turn: i64,
        #[serde(skip)]
        secret_action: Option<SecretAction>,
    },

    /// A public hero power resolution and its player's usage counter agree.
    HeroPowerUsed {
        player_id: i64,
        #[serde(skip)]
        secret_action: Option<SecretAction>,
    },

    /// 白名单卡牌（`power.rs` 的 `POWER_BLOCK_END_CARD_IDS`）的 POWER 块结束
    /// （只发关、不发开——消费侧只要关时的 `Target=` 与手牌站位）。
    ///
    /// `controller` 是块开始时发起者的控制者；`target_entity_id` 是 `BLOCK_START` 的 `Target=`
    /// 实体（`Target=0` / 缺省 → 缺省）；`hand_positions` 是块结束时该控制者手牌各实体的
    /// `(实体 id, ZONE_POSITION)` 快照（取解析器实体表而非 tracker，按站位、实体 id 排序；
    /// 站位缺失或畸形记 0）。战棋不发。
    PowerBlockEnd {
        entity_id: i64,
        card_id: String,
        controller: i64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target_entity_id: Option<i64>,
        hand_positions: Vec<(i64, i64)>,
        /// 实际在低语结算内读到费用的实体。避免再给这些观测重复减费。
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        refreshed_costs: Vec<i64>,
    },

    /// 已登记的特效或可确认邦桑迪恩泽目标的 `SUB_SPELL_END`
    /// （只发关、不发开）。
    ///
    /// `prefab` 是 `SpellPrefabGUID=` 冒号前的名字；`source_entity_id` 是 `SUB_SPELL_START` 的
    /// `Source=` 实体，`Source=0` 时取所在块的发起实体（不在块内则为 0，卡号空、控制者 0）；
    /// `source_card_id` / `controller` 按 `SUB_SPELL_END` 那一刻的实体表取；`targets` 是随后
    /// `Targets[i] = …` 行的实体 id，按行序。战棋不发。Rust 新增。
    SubSpellEnd {
        prefab: String,
        source_entity_id: i64,
        source_card_id: String,
        controller: i64,
        targets: Vec<i64>,
        /// Entity identified by this resolution, in hand or on the board.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        result_entity_id: Option<i64>,
        /// Exact POWER / TRIGGER block of an observed Aya transformation.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        aya_coin_batch: Option<i64>,
    },
}

/// A public cast directly performed by this Xy'mox action.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct XymoxRelicSource {
    pub entity_id: i64,
    pub play_seq: NonZeroI64,
    pub card_id: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HandDiscoveryKind {
    Selected,
    DrawnOriginal,
    Counterfeit,
    MixedConcoction,
}

impl HandDiscoveryKind {
    pub(crate) fn matches_face(self, source: &str, face: &str) -> bool {
        use crate::card_id::*;
        match (self, strip_set_prefix(source)) {
            (Self::Selected, GRIFTAH_TRUSTED_VENDOR) => is_griftah_amulet(face, false),
            (Self::Counterfeit, GRIFTAH_TRUSTED_VENDOR) => is_griftah_amulet(face, true),
            (Self::Selected, POTION_BELT) => is_basic_concoction(face),
            (Self::MixedConcoction, POTION_BELT) => is_mixed_concoction(face),
            (Self::Selected, EXPLORER_RAFAAM) => is_rafaam_family(face),
            (Self::DrawnOriginal, MOONLIT_GUIDANCE) => !face.is_empty(),
            (Self::Selected, _)
                if discovers_into_hand_from_deck(source)
                    || deck_discover_copy_limit(source).is_some() =>
            {
                !face.is_empty()
            }
            _ => false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HandDiscoveryCard {
    pub entity_id: i64,
    pub recipient: i64,
    pub kind: HandDiscoveryKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub card_id: Option<String>,
    /// Controller of the original deck when a copy's source is known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deck_controller: Option<i64>,
}

/// The Shatter animation observed at this entity's entry into hand.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShatterMove {
    Split {
        parent_card_id: Option<String>,
        parent_creator_card_id: Option<String>,
    },
    Recombined {
        pieces: Option<[i64; 2]>,
    },
}

/// A directly attributed Discover with a cost that can be known only at resolution.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CostBoundDiscover {
    pub cost: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OrderedDraw {
    GuitarSoloist,
    PrismaticLens,
}

impl OrderedDraw {
    pub fn from_card(card_id: &str) -> Option<Self> {
        match card_id {
            crate::card_id::GUITAR_SOLOIST => Some(Self::GuitarSoloist),
            crate::card_id::PRISMATIC_LENS => Some(Self::PrismaticLens),
            _ => None,
        }
    }

    pub fn card_types(self) -> &'static [&'static str] {
        match self {
            Self::GuitarSoloist => &["SPELL", "MINION", "WEAPON"],
            Self::PrismaticLens => &["MINION", "SPELL"],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct OrderedDrawCause {
    pub effect: OrderedDraw,
    pub source: NonZeroI64,
    pub play: NonZeroI64,
    pub power: NonZeroI64,
    pub casts_when_drawn: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ShaladrassilCast {
    pub source: i64,
    pub controller: i64,
    pub power: NonZeroI64,
}

/// 解析器给 [`PowerEvent::Zone`] 附带的块上下文（`block_ctx`）。
/// 同一次洗入效果按块计，回溯由 [`PowerEvent::ActionRollback`] 确认。
///
/// 战棋局只填块序号、发起方、CREATOR 控制者、抽牌来源与块发起实体：`play_target` 恒为已封口的
/// 未知目标，`play_target_entity`、`play_payment` 与 `origin` 恒为 `None`（tracker 在战棋里不消费这几项）。
///
/// 只由解析器构造：没有缺省值，以免「块信息未知」被冒充成「不在任何块里」；`non_exhaustive`
/// 让别的 crate（含集成测试）造不出块上下文，只能经解析器拿到。
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ZoneBlockCtx {
    /// Generating effect, player, and tier observed inside this treasure-to-hand animation.
    pub(crate) excavate_hand_birth: Option<(i64, i64, i64)>,
    /// Host and original eaten entity when its physical Feed Me enchantment returns a card.
    pub(crate) ancient_feed_return: Option<(i64, i64)>,
    /// Exact action that took this entity from the deck as one of its typed draws.
    pub(crate) ordered_draw: Option<OrderedDrawCause>,
    /// Cost requested by the card that directly drew this entity.
    pub(crate) tutor_draw_cost: Option<i64>,
    /// Cost modifier applied by the effect that drew this entity.
    pub(crate) tutor_draw_cost_delta: Option<i64>,
    /// Public play-zone position at the time the zone event was observed in Battlegrounds.
    pub bg_play_position: Option<NonZeroI64>,
    /// Exact public generator and ATK read when the generated entity changes zone.
    pub attack_pool_pick: Option<AttackPoolPick>,
    /// Hero-power source and available mana after its payment, frozen at hand entry.
    pub moon_blessing: Option<MoonBlessingPick>,
    /// Cost-bound Discover that created this hand entity.
    pub(crate) cost_bound_discover: Option<CostBoundDiscover>,
    /// Public evidence of a delayed return from SETASIDE into hand.
    pub hand_recovery: Option<Box<HandRecovery>>,
    /// The current POWER block sent this card to Irida's Void.
    pub irida_void_entry: bool,
    /// PLAY sequence of the source of an observed dynamic pool, when the
    /// generating effect belongs to that same play.
    pub related_pool_play_seq: Option<NonZeroI64>,
    /// Own PLAY of the public shuffle effect that created this deck entity.
    pub(crate) deck_generation_play_seq: Option<NonZeroI64>,
    /// Opening trigger and the optional animation entity that stands in for its creator.
    pub(crate) prince_deck_generation: Option<(NonZeroI64, Option<NonZeroI64>)>,
    /// Public copy link for a box or a minion released by a box.
    pub(crate) repackaged_copy_source: Option<NonZeroI64>,
    /// Physical box and its optional PLAY while its own POWER moves a minion to hand.
    pub(crate) repackaged_open: Option<(NonZeroI64, Option<NonZeroI64>)>,
    /// Public target of the same play that created a copy in hand or deck.
    pub(crate) board_copy: Option<Box<BoardCopyBirth>>,
    /// PLAY that created this temporary starting-hand copy.
    pub(crate) fins_copy_seq: Option<NonZeroI64>,
    /// Original minion behind the same owner's end-of-turn hand swap.
    pub(crate) fins_cleanup_creator: Option<NonZeroI64>,
    /// Explicit script value published during this cheese's own PLAY.
    pub(crate) cheese_play_cost: Option<i64>,
    /// Public target identity at the start of this Amalgam POWER.
    pub(crate) amalgam_target: Option<Box<str>>,
    /// Component identity publicly revealed in the choice for this assembled hand entity.
    pub(crate) assembly_donor: Option<Box<AssemblyDonor>>,
    pub(crate) assembly_option: Option<NonZeroI64>,
    /// Targets of the Amalgam effects that resolved during this source PLAY.
    pub(crate) amalgam_play_targets: Option<Box<[String]>>,
    /// Public option effects belonging to this Dreamplanner Zephrys play.
    pub(crate) zephrys_play_tours: Option<Box<[&'static str]>>,
    /// Result for this recipient of a Gallywix trigger on a public spell cast.
    pub(crate) gallywix_result: Option<Box<GallywixBirth>>,
    /// Face of the defender killed by the attack that led to this hand birth.
    pub(crate) defeated_minion_copy: Option<Box<str>>,
    /// The visible source's own TRIGGER created this hand card or a Merch Seller deck card.
    pub related_pool_trigger_seq: Option<NonZeroI64>,
    /// Orion's trigger sequence and the revealed Secret replaced during that trigger.
    pub(crate) orion_secret_trigger: Option<(NonZeroI64, String)>,
    /// A hand birth bound to the source location's POWER block. The
    /// parser confirms the activation at block close if it saw its cooldown.
    pub location_activation: Option<LocationActivation>,
    /// Own PLAY block of the public creator of a card that entered PLAY or HAND directly.
    pub(crate) direct_created_play_seq: Option<NonZeroI64>,
    /// Opposing play whose own POWER created this entity and put it into our hand or onto our board.
    pub(crate) received_from_opponent_play: Option<NonZeroI64>,
    /// Parent PLAY of a minion entering the board in the source's own POWER.
    /// Recruitment also requires a deck exit. A created copy needs a matching parent from this play.
    pub(crate) direct_minion_effect_play_seq: Option<NonZeroI64>,
    /// Attack and health observed when a directly created minion entered the board.
    pub(crate) summon_stats: (Option<i64>, Option<i64>),
    /// Spell visibly selected for this Silk Stitching enchantment and its exact host.
    pub(crate) stitched_spell: Option<Box<(i64, String)>>,
    /// Public attachment of a supported generation effect to an exact hand entity.
    pub(crate) generated_hand_cost_enchant: Option<(i64, i64)>,
    /// A spell cast from its own deck during the source's play or trigger.
    pub(crate) deck_cast_action: Option<DeckCastAction>,
    /// A direct summon by a public effect outside the creator's own play.
    pub(crate) later_summon: Option<SummonEffect>,
    /// The active Reinforcement Aura and its own end-of-turn trigger.
    pub(crate) aura_recruit: Option<(i64, NonZeroI64)>,
    /// The exact Slime 'em! resolution that gave this hand entity Ectoplasm.
    pub(crate) ectoplasm_birth: Option<Box<EctoplasmBirth>>,
    /// The generating POWER behind a Shaladrassil hand entry and whether its creator was already observed.
    pub(crate) shaladrassil_cast: Option<(ShaladrassilCast, bool)>,
    /// Public options from the effect that moved the selected spell into hand.
    pub(crate) informant_outcome: Option<Box<InformantOutcome>>,
    /// The entity publicly had SECRET=1 when it entered the shared secret zone.
    pub(crate) entering_secret: bool,
    /// The entity is explicitly attributed to Soul Eater's Scythe.
    pub scythe_consumed: bool,
    /// A public Shatter animation tied to this exact hand-entry entity.
    pub shatter: Option<ShatterMove>,
    /// 最内层块的序号：解析器进程内单调递增，跨局不归零（客户端内重连时 tracker 的去重表不清）。
    /// `None` = 这次移动不在任何块里（开局发牌、调度等顶层行）。
    pub block_seq: Option<i64>,
    pub(crate) secret_action: Option<SecretAction>,
    /// The graveyard move occurred in a public DEATHS resolution.
    pub(crate) in_death_resolution: bool,
    /// The dying minion's public NUM_TURNS_IN_PLAY tag was exactly 1.
    pub(crate) died_in_first_turn_in_play: bool,
    /// 最内层块发起者在块开始时的控制者；发起者是 GameEntity / 无法解析时为 0。
    pub block_controller: i64,
    /// CREATOR 实体的控制者；没有 CREATOR 或查不到时为 0。
    pub creator_controller: i64,
    pub(crate) creator_entity_id: Option<NonZeroI64>,
    /// Public source entity and controller sampled when a hidden hand card enters.
    /// Without DISPLAYED_CREATOR this is only a block candidate; the tracker must
    /// match it to the displayed source before using it.
    pub hidden_hand_pool_source: Option<(i64, i64)>,
    /// Public identity of that source at birth, before it can change zones or transform.
    pub hidden_hand_pool_source_card_id: Option<String>,
    /// Physical creator of the generating enchantment attached to its player.
    pub(crate) player_effect_parent: Option<i64>,
    /// Whether this exact Sands of Time hand entry follows its Rewind.
    pub(crate) sands_of_time_rewound: Option<bool>,
    /// Ability used by the Primus whose own trigger generated this hand card.
    pub(crate) primus_ability: Option<&'static str>,
    pub(crate) public_hand_effect: Option<crate::card_id::PublicHandEffect>,
    /// Public card behind the Dark Gift token that created this entity.
    pub dark_gift_creator: Option<OriginCreator>,
    /// The active Dark Gift proxy, bound to the parent PLAY and this hand birth.
    pub dark_gift_hand_proxy: Option<NonZeroI64>,
    /// 这次移动发生在 GAME_RESET 块内（回溯的整局重置）。
    pub in_game_reset: bool,
    /// 公开效果的卡牌；用于 DECK→HAND 的抽牌来源，含通过黑暗之赐代理确认的来源，区别于 CREATOR。
    pub draw_source_card_id: Option<String>,
    /// 最内层 POWER / TRIGGER 块的发起实体 id：弃牌 / 牌库移除
    /// 「发生在哪个实体的块里」，两个同名实体靠它分开（[`Self::draw_source_card_id`] 只有卡号；
    /// 这里不排除移动实体自身、不按卡牌类型过滤）。不在这类块内或发起者解析不到 → `None`。
    pub block_source_entity: Option<i64>,
    /// 此实体的 PLAY 目标，在观察时冻结（B001）。只认 PLAY 首次正目标，之后的 `CARD_TARGET`
    /// 改写 / 清零不覆盖，这一点与 Firestone 19.3.2 一致。块头 `Target=0` 或缺省时允许第一次
    /// 正 `CARD_TARGET` 补全，是本仓库保留的口径（Firestone 只读 `parentAction.Target`）。
    /// 块头 `Target=0` 且尚未补到正目标时，畸形 `CARD_TARGET` 使目标保持未知并停止补全；
    /// 块头缺省时，畸形值不阻止后续正目标补全。
    pub play_target: PlayTargetObservation,
    /// 此实体 PLAY 块 `BLOCK_START` 的 `Target=` 实体 id（块内 `CARD_TARGET` 补上的也算）；
    /// `Target=0` / 缺省 / 这次移动不是它自己的打出 → `None`。
    /// 战棋恒 `None`。
    pub play_target_entity: Option<i64>,
    /// 本次移动是该实体自己 PLAY 块里的移动时，该块到此刻为止打出者实际支付的法力
    /// （`NUM_RESOURCES_SPENT_THIS_GAME` 的累计增量，与 `HM_PLAY_MANA_SPENT` 同一份）；
    /// 不是自己打出的移动、没付费、或战棋 → `None`。英雄技能的 PLAY 块里没有它自己的区移动，
    /// 所以天然不带。
    ///
    /// 「此刻」是解析器观察到这次移动的那一刻（独立的 `ZONE` 行，或携带它的 `SHOW_ENTITY` /
    /// `FULL_ENTITY` 定义块收尾）：打出的入场推迟到块尾（同一实体在块内再次移区时提前）才发出，
    /// 但块上下文随其它字段一起在观察时冻结，块内之后再付的费不回写。真实日志里付费行总在这张牌
    /// 的区移动之前，所以它就是该块的实付；该实体在同一块内随后的移动（法术 PLAY→GRAVEYARD）
    /// 也带同一数值。
    pub play_payment: Option<i64>,
    /// This entity's own PLAY sequence, present only on its first observed Zone.
    /// The first observation consumes this identity even when payment is absent or not two.
    pub first_play_zone_seq: Option<NonZeroI64>,
    /// Cards whose current hand occurrence began during this deferred play.
    pub(crate) hand_entries_during_play: Option<Box<[i64]>>,
    /// A nonnegative SubOption from this entity's own PLAY block.
    pub(crate) play_choose_one_index: Option<u8>,
    /// The selected child identified by this entity's published options packet.
    pub(crate) play_choose_one_face: Option<Box<str>>,
    /// The positive player entity observed on the payment tag, never inferred from PlayerID.
    /// Zero remains unknown; compact nonzero facts keep the event allocation-free.
    pub play_payer_entity: Option<NonZeroI64>,
    /// Observation order of this two-mana payment, independent of Zone publication.
    pub play_payment_order: Option<NonZeroU64>,
    /// That payer cancelled this payment before its delayed zone event was published.
    pub play_payer_cancelled: bool,
    /// 本次移动时的来源事实；只在原始日志路径流转，不写入事件 JSON。
    /// 装箱：内联会让每个 `PowerEvent` 都按它的尺寸复制（clippy `large_enum_variant`）。
    pub origin: Option<Box<EntityOriginObservation>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DeckCastAction {
    Play(NonZeroI64),
    Trigger(NonZeroI64),
}

impl DeckCastAction {
    pub(crate) fn seq(self) -> NonZeroI64 {
        match self {
            Self::Play(seq) | Self::Trigger(seq) => seq,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AssemblyDonor {
    pub half: u8,
    pub card_id: String,
    pub override_dbf: Option<NonZeroI64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BoardCopyBirth {
    pub source: i64,
    pub play_seq: NonZeroI64,
    pub card_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct GallywixBirth {
    pub(crate) card_id: String,
    pub(crate) copied_from: Option<NonZeroI64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SummonEffect {
    /// The particular Saddle Up! cast identified by the triggering enchantment.
    pub saddle_up_spell: Option<NonZeroI64>,
    pub seq: NonZeroI64,
    pub location: Option<LocationActivation>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct EctoplasmBirth {
    pub source_entity: i64,
    pub cards: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct InformantOutcome {
    pub source_entity: i64,
    pub play_seq: Option<NonZeroI64>,
    pub offered: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct LocationActivation {
    pub seq: NonZeroI64,
    confirmed: Arc<AtomicBool>,
}

/// The root block shared by the observations in one secret response window.
#[derive(Debug, Clone)]
pub struct SecretAction {
    pub(crate) seq: i64,
    state: Arc<AtomicU8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum SecretActionState {
    Open,
    Closed,
    Abandoned,
}

impl SecretAction {
    pub(crate) fn open(seq: i64) -> Self {
        Self {
            seq,
            state: Arc::new(AtomicU8::new(SecretActionState::Open as u8)),
        }
    }

    pub(crate) fn state(&self) -> SecretActionState {
        match self.state.load(Ordering::Acquire) {
            0 => SecretActionState::Open,
            1 => SecretActionState::Closed,
            _ => SecretActionState::Abandoned,
        }
    }

    pub(crate) fn finish(&self, state: SecretActionState) {
        let _ = self.state.compare_exchange(
            SecretActionState::Open as u8,
            state as u8,
            Ordering::AcqRel,
            Ordering::Acquire,
        );
    }

    pub(crate) fn detached(&self) -> Self {
        let copy = Self::open(self.seq);
        copy.finish(match self.state() {
            SecretActionState::Open => SecretActionState::Abandoned,
            state => state,
        });
        copy
    }
}

impl PartialEq for SecretAction {
    fn eq(&self, other: &Self) -> bool {
        self.seq == other.seq && Arc::ptr_eq(&self.state, &other.state)
    }
}

impl Eq for SecretAction {}

impl LocationActivation {
    pub(crate) fn pending(seq: NonZeroI64) -> Self {
        Self {
            seq,
            confirmed: Arc::new(AtomicBool::new(false)),
        }
    }

    pub(crate) fn confirm(&self) {
        self.confirmed.store(true, Ordering::Release);
    }

    pub fn is_confirmed(&self) -> bool {
        self.confirmed.load(Ordering::Acquire)
    }
}

impl PartialEq for LocationActivation {
    fn eq(&self, other: &Self) -> bool {
        self.seq == other.seq
            && (Arc::ptr_eq(&self.confirmed, &other.confirmed)
                || self.is_confirmed() == other.is_confirmed())
    }
}

impl Eq for LocationActivation {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AttackPoolPick {
    pub creator: &'static str,
    pub source_entity: i64,
    pub attack: Option<i64>,
    /// A public animation identified the effect. The hand entity must still
    /// name this exact source in DISPLAYED_CREATOR.
    pub needs_displayed_creator: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MoonBlessingPick {
    pub source_entity: i64,
    pub remaining_mana: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HandRecovery {
    Godfrey { mirrored_id: Option<String> },
    Irida,
}

impl HandRecovery {
    pub const fn source_card_id(&self) -> &'static str {
        match self {
            Self::Godfrey { .. } => crate::card_id::GODFREY_ATLAS,
            Self::Irida => crate::card_id::IRIDA_VOID,
        }
    }
}

/// Birth observations are evidence, not a verdict about starting-deck eligibility.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OriginDefinition {
    #[default]
    Unknown,
    InitialDeckObserved,
    LiveCreationObserved,
}

/// A creator reference frozen at the observation time. An unresolved reference
/// keeps its entity ID; an explicit zero is distinct from an absent tag.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct OriginCreator {
    pub entity_id: i64,
    pub card_id: String,
    pub card_type: Option<String>,
    pub zone: String,
    pub controller: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct EntityOriginObservation {
    pub definition: OriginDefinition,
    pub initial_controller: Option<i64>,
    /// Captured once at creation, while the original card is still on the other side.
    pub copied_from_opponent_at_birth: bool,
    pub creator: Option<OriginCreator>,
    pub displayed_creator: Option<OriginCreator>,
    /// Sticky since the entity's first observed definition; revealing a hidden
    /// identity alone does not set this flag.
    pub identity_changed: bool,
    pub transformed_from_card: Option<i64>,
    pub transform_count: Option<i64>,
    pub shifting: Option<bool>,
    pub forged: Option<bool>,
}

/// 一次打出动作的目标观测，只随进程内块上下文流转。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PlayTarget {
    #[default]
    Unknown,
    NoTarget,
    NonCharacter {
        controller: i64,
    },
    Character {
        controller: i64,
        /// `CARDTYPE` 是 `MINION`；`false` 是英雄
        minion: bool,
    },
}

/// A PLAY may publish its first Zone before CARD_TARGET arrives. The parser owns
/// writes until BLOCK_END; readers see Unknown until the observation is sealed.
/// A PLAY that can no longer reach BLOCK_END (game reset, block-stack eviction)
/// is abandoned instead of sealed, so readers can tell "result unknown" apart
/// from "still in progress" (see [`PlayResolution`]).
/// This handle is never serialized. Session snapshots detach it at capture time.
#[derive(Debug, Clone)]
pub struct PlayTargetObservation(Arc<Mutex<PlayState>>);

#[derive(Debug, Clone, Copy)]
enum PlayState {
    Open(PlayTarget),
    Sealed { target: PlayTarget, countered: bool },
    Abandoned,
}

/// What readers may know about a PLAY. The target of an open PLAY stays hidden.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayResolution {
    /// The parser may still record a target or seal the PLAY.
    Pending,
    Sealed {
        target: PlayTarget,
        countered: bool,
    },
    /// The PLAY never reached BLOCK_END: target and countered state stay unknown
    /// for good, and nothing will seal it later.
    Abandoned,
}

/// Moves outside any PLAY share this observation; it is sealed, so every write is a no-op.
static COMPLETED_UNKNOWN: LazyLock<PlayTargetObservation> = LazyLock::new(|| {
    PlayTargetObservation::with(PlayState::Sealed {
        target: PlayTarget::Unknown,
        countered: false,
    })
});

impl Default for PlayTargetObservation {
    fn default() -> Self {
        COMPLETED_UNKNOWN.clone()
    }
}

impl PlayTargetObservation {
    fn with(state: PlayState) -> Self {
        Self(Arc::new(Mutex::new(state)))
    }

    /// 持锁期间只有 `Copy` 值的匹配与赋值，不会半途 panic：锁即使中毒，里面也是完整的状态。
    fn state(&self) -> MutexGuard<'_, PlayState> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn completed(countered: bool) -> Self {
        Self::with(PlayState::Sealed {
            target: PlayTarget::Unknown,
            countered,
        })
    }

    pub(crate) fn pending(target: PlayTarget) -> Self {
        Self::with(PlayState::Open(target))
    }

    pub(crate) fn set(&self, target: PlayTarget) {
        if let PlayState::Open(open) = &mut *self.state() {
            *open = target;
        }
    }

    pub(crate) fn seal(&self, countered: bool) {
        let mut state = self.state();
        if let PlayState::Open(target) = *state {
            *state = PlayState::Sealed { target, countered };
        }
    }

    pub(crate) fn abandon(&self) {
        let mut state = self.state();
        if matches!(*state, PlayState::Open(_)) {
            *state = PlayState::Abandoned;
        }
    }

    pub(crate) fn resolution(&self) -> PlayResolution {
        match *self.state() {
            PlayState::Open(_) => PlayResolution::Pending,
            PlayState::Sealed { target, countered } => PlayResolution::Sealed { target, countered },
            PlayState::Abandoned => PlayResolution::Abandoned,
        }
    }

    #[cfg(test)]
    pub(crate) fn get(&self) -> Option<PlayTarget> {
        match self.resolution() {
            PlayResolution::Sealed { target, .. } => Some(target),
            PlayResolution::Pending | PlayResolution::Abandoned => None,
        }
    }

    pub(crate) fn countered(&self) -> bool {
        matches!(
            self.resolution(),
            PlayResolution::Sealed {
                countered: true,
                ..
            }
        )
    }

    /// The copy is no longer reachable by the parser: an open PLAY can never be
    /// sealed through it, so it is abandoned.
    pub(crate) fn detached(&self) -> Self {
        Self::with(match self.resolution() {
            PlayResolution::Sealed { target, countered } => PlayState::Sealed { target, countered },
            PlayResolution::Pending | PlayResolution::Abandoned => PlayState::Abandoned,
        })
    }
}

/// 同一个句柄才相等：句柄里的状态会被解析器改写，按值比较的结论会随时间变。
impl PartialEq for PlayTargetObservation {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for PlayTargetObservation {}

/// 解析器在随从 PLAY 块内由累计资源标签算出的实际耗蓝增量；不是客户端 GameTag。
pub const MINION_MANA_SPENT_TAG: &str = "HM_MINION_MANA_SPENT";

/// 解析器合成的一次打出的实际耗蓝；不是客户端 GameTag。
///
/// - 发出条件：PLAY 块结束时，块内打出者的 `NUM_RESOURCES_SPENT_THIS_GAME` 累计增加过（值为本块
///   增量之和，恒 >0），且被打出实体的 CARDTYPE 已知、不是 `HERO_POWER`。CARDTYPE 未知不发；
///   被奥秘反制的打出照样发（资源已经付掉）。
/// - 先后：在该 PLAY 块推迟发出的区移动（`Zone`）之后、随从的 [`MINION_MANA_SPENT_TAG`] 之后，
///   与 `BLOCK_END` 同一行发出，逐行与整批喂入一致。
/// - `player_id` 是付费的玩家。战棋不发：那里被打出的是操作实体（买随从 `TB_BaconShop_DragBuy`、
///   升级酒馆按钮），不是牌。
pub const PLAY_MANA_SPENT_TAG: &str = "HM_PLAY_MANA_SPENT";

/// A card left HAND for PLAY, whose full zone event is held until play resolution.
/// This observation only changes the visible hand while the resolution is pending.
pub(crate) const DEFERRED_HAND_EXIT_TAG: &str = "HM_DEFERRED_HAND_EXIT";

/// A live increase between two known player healing totals, excluding entity definitions.
pub(crate) const HEALING_INCREASE_TAG: &str = "HM_HEALING_INCREASE";

/// Current turn with positive, publicly attributable spell damage.
pub(crate) const SPELL_DAMAGE_TURN_TAG: &str = "HM_SPELL_DAMAGE_TURN";

/// The player's absolute Relic improvement count observed on numeric tag 2363.
pub(crate) const RELIC_IMPROVEMENTS_TAG: &str = "HM_RELIC_IMPROVEMENTS";

/// `PowerEvent::Discover` 的一个候选（实体 id + 卡号）。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscoverChoice {
    pub entity_id: i64,
    pub card_id: String,
    /// The revealed minion explicitly linked to this local Dark Gift option.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dark_gift_minion: Option<DiscoverMinion>,
    /// Newer options list the minion itself and link it to the offered gift.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dark_gift: Option<DiscoverLinkedCard>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscoverLinkedCard {
    pub entity_id: i64,
    pub card_id: String,
}

/// The companion in logs that list the gift as the option.
pub type DiscoverMinion = DiscoverLinkedCard;

impl DiscoverChoice {
    /// The minion shown with a Dark Gift, or the original option when no pair was revealed.
    pub(crate) fn displayed_card(&self) -> (i64, &str) {
        self.dark_gift_minion
            .as_ref()
            .map_or((self.entity_id, self.card_id.as_str()), |minion| {
                (minion.entity_id, minion.card_id.as_str())
            })
    }

    pub(crate) fn offered_gift(&self) -> Option<(i64, &str)> {
        if self.dark_gift_minion.is_some() {
            Some((self.entity_id, &self.card_id))
        } else {
            self.dark_gift
                .as_ref()
                .map(|gift| (gift.entity_id, gift.card_id.as_str()))
        }
    }
}

// 防止 PowerEvent 再次膨胀：Zone 的块上下文走堆装箱（AR-03）。
const _: () = assert!(std::mem::size_of::<PowerEvent>() <= 256);

impl PowerEvent {
    /// 从 [`PowerEvent::Counts`] 的一侧取某玩家的计数（把字符串键读回整数）。
    #[must_use]
    #[cfg(test)]
    fn count_of(map: &IndexMap<String, i64>, player_id: i64) -> Option<i64> {
        map.get(&player_id.to_string()).copied()
    }

    /// 判别值（JSON 里的 `type` 字面量）。
    #[must_use]
    #[cfg(test)]
    fn kind(&self) -> &'static str {
        match self {
            PowerEvent::GameStart { .. } => "gameStart",
            PowerEvent::SpellTargetOption { .. } => "spellTargetOption",
            PowerEvent::SpellTargetBranch { .. } => "spellTargetBranch",
            PowerEvent::SpellTargetOptionsExpired => "spellTargetOptionsExpired",
            PowerEvent::UluuChoices { .. } => "uluuChoices",
            PowerEvent::GameMeta { .. } => "gameMeta",
            PowerEvent::LocalPlayer { .. } => "localPlayer",
            PowerEvent::Turn { .. } => "turn",
            PowerEvent::Mulligan { .. } => "mulligan",
            PowerEvent::Zone { .. } => "zone",
            PowerEvent::ControlChange { .. } => "controlChange",
            PowerEvent::CreatorUpdate { .. } => "creatorUpdate",
            PowerEvent::Reveal { .. } => "reveal",
            PowerEvent::Joust { .. } => "joust",
            PowerEvent::DeckShuffled { .. } => "deckShuffled",
            PowerEvent::DeckTransformTarget { .. } => "deckTransformTarget",
            PowerEvent::DeckEdge { .. } => "deckEdge",
            PowerEvent::DeckTopToBottom { .. } => "deckTopToBottom",
            PowerEvent::WorldPillarHand { .. } => "worldPillarHand",
            PowerEvent::DiscoverShuffleResult { .. } => "discoverShuffleResult",
            PowerEvent::SymphonyResolved { .. } => "symphonyResolved",
            PowerEvent::RelicCast { .. } => "relicCast",
            PowerEvent::HandDiscoveryResult { .. } => "handDiscoveryResult",
            PowerEvent::DeckDiscoverOffered { .. } => "deckDiscoverOffered",
            PowerEvent::EnemyDeckEffectResult { .. } => "enemyDeckEffectResult",
            PowerEvent::DrawnSpellCopies { .. } => "drawnSpellCopies",
            PowerEvent::NoxiousBribeCopy { .. } => "noxiousBribeCopy",
            PowerEvent::DrawnSpellCast { .. } => "drawnSpellCast",
            PowerEvent::Counts { .. } => "counts",
            PowerEvent::Hero { .. } => "hero",
            PowerEvent::CurrentHero { .. } => "currentHero",
            PowerEvent::Attack { .. } => "attack",
            PowerEvent::Damage { .. } => "damage",
            PowerEvent::Fatigue { .. } => "fatigue",
            PowerEvent::Discover { .. } => "discover",
            PowerEvent::DiscoverEnd { .. } => "discoverEnd",
            PowerEvent::AyaCoinChoice { .. } => "ayaCoinChoice",
            PowerEvent::AyaCoinResolution { .. } => "ayaCoinResolution",
            PowerEvent::HandSpellReplaced { .. } => "handSpellReplaced",
            PowerEvent::PlayerTag { .. } => "playerTag",
            PowerEvent::EntityTag { .. } => "entityTag",
            PowerEvent::PlayerTeam { .. } => "playerTeam",
            PowerEvent::PlayerName { .. } => "playerName",
            PowerEvent::GameOver { .. } => "gameOver",
            PowerEvent::Rewind { .. } => "rewind",
            PowerEvent::ActionCheckpoint { .. } => "actionCheckpoint",
            PowerEvent::ActionRollback { .. } => "actionRollback",
            PowerEvent::ManaExhausted { .. } => "manaExhausted",
            PowerEvent::TurnEndedWithoutMana { .. } => "turnEndedWithoutMana",
            PowerEvent::CardPlayCount { .. } => "cardPlayCount",
            PowerEvent::SecondCardDrawn { .. } => "secondCardDrawn",
            PowerEvent::HeroPowerUsed { .. } => "heroPowerUsed",
            PowerEvent::SecretTriggered { .. } => "secretTriggered",
            PowerEvent::PowerBlockEnd { .. } => "powerBlockEnd",
            PowerEvent::SubSpellEnd { .. } => "subSpellEnd",
            PowerEvent::BeatrixDeckCopies { .. } => "beatrixDeckCopies",
            PowerEvent::RepackagedBox { .. } => "repackagedBox",
            PowerEvent::SpecimenJarContents { .. } => "specimenJarContents",
            PowerEvent::SoloistSecretOffered { .. } => "soloistSecretOffered",
            PowerEvent::RaithBattlecry { .. } => "raithBattlecry",
            PowerEvent::AzureOathstoneCast { .. } => "azureOathstoneCast",
            PowerEvent::ArchaedasHammerSpell { .. } => "archaedasHammerSpell",
            PowerEvent::TomeTranslatorDecoded { .. } => "tomeTranslatorDecoded",
            PowerEvent::ImpFormantInserted { .. } => "impFormantInserted",
            PowerEvent::ImpFormantDrawSummon { .. } => "impFormantDrawSummon",
            PowerEvent::ArcaneSealAbility { .. } => "arcaneSealAbility",
            PowerEvent::KazakusTrialComponentResolved { .. } => "kazakusTrialComponentResolved",
            PowerEvent::CthunAbilitiesResolved { .. } => "cthunBattlecryAbilities",
            PowerEvent::CthunAbilitiesTriggered { .. } => "cthunAbilitiesTriggered",
            PowerEvent::DemonicDynamicsFinale { .. } => "demonicDynamicsFinale",
            PowerEvent::DarkGiftGranted { .. } => "darkGiftGranted",
            PowerEvent::TrustFallPartner { .. } => "trustFallPartner",
            PowerEvent::SuspiciousGuessCopy { .. } => "suspiciousGuessCopy",
            PowerEvent::TitanSpawnCopy { .. } => "titanSpawnCopy",
            PowerEvent::IvoryDiscoveryCost { .. } => "ivoryDiscoveryCost",
            PowerEvent::FootstepsHandSource { .. } => "footstepsHandSource",
            PowerEvent::UnchosenHandOptions { .. } => "unchosenHandOptions",
            PowerEvent::AssemblyOptionRevealed { .. } => "assemblyOptionRevealed",
            PowerEvent::TeaSetHandPair { .. } => "teaSetHandPair",
            PowerEvent::FoolsGoldHandPair { .. } => "foolsGoldHandPair",
            PowerEvent::EmergencyMeetingHandGroup { .. } => "emergencyMeetingHandGroup",
            PowerEvent::IcebeltDrawPair { .. } => "icebeltDrawPair",
            PowerEvent::HiddenHandTransform { .. } => "hiddenHandTransform",
            PowerEvent::TransmogrifierResult { .. } => "transmogrifierResult",
            PowerEvent::ReplicatingSporeSummons { .. } => "replicatingSporeSummons",
            PowerEvent::BeatrixCopyRevealed { .. } => "beatrixCopyRevealed",
            PowerEvent::MugZeeOpeningPower { .. } => "mugZeeOpeningPower",
            PowerEvent::HoggerCopyRevealed { .. } => "hoggerCopyRevealed",
            PowerEvent::HoggerDeckCopies { .. } => "hoggerDeckCopies",
            PowerEvent::GodfreyQueue { .. } => "godfreyQueue",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{DiscoverChoice, PlayResolution, PlayTarget, PlayTargetObservation, PowerEvent};
    use indexmap::IndexMap;

    /// 全部事件 `type` 字面量，与 `kinds_table_matches_variants` 的样例逐条对应。
    const POWER_EVENT_KINDS: &[&str] = &[
        "gameStart",
        "gameMeta",
        "localPlayer",
        "turn",
        "mulligan",
        "zone",
        "controlChange",
        "creatorUpdate",
        "reveal",
        "joust",
        "deckShuffled",
        "relicCast",
        "handDiscoveryResult",
        "deckDiscoverOffered",
        "deckTransformTarget",
        "deckEdge",
        "deckTopToBottom",
        "drawnSpellCopies",
        "drawnSpellCast",
        "counts",
        "hero",
        "currentHero",
        "attack",
        "damage",
        "fatigue",
        "discover",
        "discoverEnd",
        "ayaCoinChoice",
        "ayaCoinResolution",
        "handSpellReplaced",
        "uluuChoices",
        "playerTag",
        "entityTag",
        "playerTeam",
        "playerName",
        "gameOver",
        "rewind",
        "actionCheckpoint",
        "actionRollback",
        "secretTriggered",
        "powerBlockEnd",
        "subSpellEnd",
        "foolsGoldHandPair",
        "emergencyMeetingHandGroup",
        "archaedasHammerSpell",
    ];

    /// 放弃的 PLAY 是终态（之后的写入与封口都无效），读者看到的是「结果未知」而不是「进行中」；
    /// 脱离解析器的副本永远封不了口，同样算放弃；共享的缺省观测不受任何写入影响。
    #[test]
    fn play_observation_resolutions() {
        let target = PlayTarget::Character {
            controller: 2,
            minion: true,
        };
        let open = PlayTargetObservation::pending(target);
        assert_eq!(open.resolution(), PlayResolution::Pending);
        assert_eq!(open.detached().resolution(), PlayResolution::Abandoned);
        open.abandon();
        open.set(PlayTarget::NoTarget);
        open.seal(true);
        assert_eq!(open.resolution(), PlayResolution::Abandoned);
        assert_eq!((open.get(), open.countered()), (None, false));

        let sealed = PlayTargetObservation::pending(target);
        sealed.seal(true);
        sealed.abandon();
        let want = PlayResolution::Sealed {
            target,
            countered: true,
        };
        assert_eq!(sealed.resolution(), want);
        assert_eq!(sealed.detached().resolution(), want);
        assert_eq!((sealed.get(), sealed.countered()), (Some(target), true));

        let shared = PlayTargetObservation::default();
        shared.set(target);
        shared.seal(true);
        shared.abandon();
        assert_eq!(
            PlayTargetObservation::default().resolution(),
            PlayResolution::Sealed {
                target: PlayTarget::Unknown,
                countered: false
            }
        );
    }

    /// 相等看句柄：同一句柄的克隆相等；状态相同的两个句柄不相等，共享的缺省观测彼此相等。
    #[test]
    fn observation_equality_is_handle_identity() {
        let sealed = PlayTargetObservation::completed(false);
        assert_eq!(sealed, sealed.clone());
        assert_ne!(sealed, PlayTargetObservation::completed(false));
        assert_eq!(
            PlayTargetObservation::default(),
            PlayTargetObservation::default()
        );
    }

    fn roundtrip(json: &str) -> serde_json::Value {
        let ev: PowerEvent = serde_json::from_str(json).expect("反序列化失败");
        serde_json::to_value(&ev).expect("序列化失败")
    }

    /// 内部标签枚举必须写出 `"type"` 判别键，且缺省字段不出现在输出里。
    #[test]
    fn tagged_union_roundtrips() {
        let v = roundtrip(r#"{"type":"turn","turn":3,"currentPlayerId":1}"#);
        assert_eq!(
            v,
            serde_json::json!({"type":"turn","turn":3,"currentPlayerId":1})
        );

        // 可选字段缺省 → 输出里也不能出现（金标比对按「缺省 = 不存在」）
        let v = roundtrip(r#"{"type":"gameStart"}"#);
        assert_eq!(v, serde_json::json!({"type":"gameStart"}));

        let v = roundtrip(r#"{"type":"gameStart","synthesized":true,"logTime":"12:00:00.000"}"#);
        assert_eq!(
            v,
            serde_json::json!({"type":"gameStart","synthesized":true,"logTime":"12:00:00.000"})
        );
    }

    /// 解析器给 `+42 CS2_029` 进己方手牌发出的 zone 事件。
    fn parsed_zone() -> PowerEvent {
        use crate::test_support::scenario::{header, lines};
        let mut p = crate::log::power::PowerLogParser::new();
        header(&mut p);
        lines(&mut p, "+42 CS2_029\n:p=1\n:z=HAND\n@1 STEP=BEGIN_MULLIGAN")
            .into_iter()
            .find(|e| matches!(e, PowerEvent::Zone { .. }))
            .expect("zone 事件")
    }

    /// zone 是字段最多的一支，逐字段验一遍 camelCase 名；块上下文不出进程。
    #[test]
    fn zone_event_field_names_match_ts() {
        let mut ev = parsed_zone();
        let PowerEvent::Zone {
            from,
            to,
            being_played,
            setup_phase,
            premium,
            creator_card_id,
            creator_dbf_id,
            from_controller,
            secret_triggered,
            dormant,
            deathrattle,
            reborn,
            card_type,
            identity_changed,
            synthesized_snapshot,
            ..
        } = &mut ev
        else {
            panic!("判别错");
        };
        *from = "FRIENDLY HAND".into();
        *to = "FRIENDLY PLAY".into();
        *being_played = true;
        *setup_phase = false;
        *premium = 1;
        *creator_card_id = Some("CS2_032".into());
        *creator_dbf_id = Some(1004);
        *from_controller = Some(2);
        *secret_triggered = true;
        *dormant = false;
        *deathrattle = true;
        *reborn = false;
        *card_type = Some("MINION".into());
        *identity_changed = true;
        *synthesized_snapshot = true;
        let back = serde_json::to_value(&ev).expect("序列化失败");
        let expected = serde_json::json!({
            "type":"zone","entityId":42,"cardId":"CS2_029","controller":1,
            "from":"FRIENDLY HAND","to":"FRIENDLY PLAY","duringMulligan":false,
            "beingPlayed":true,"setupPhase":false,"premium":1,
            "creatorCardId":"CS2_032","creatorDbfId":1004,"fromController":2,
            "secretTriggered":true,"dormant":false,"deathrattle":true,"reborn":false,
            "cardType":"MINION","identityChanged":true,"synthesizedSnapshot":true
        });
        assert_eq!(back, expected, "zone 事件必须逐字段对上 TS 名");
    }

    /// 区移动只由解析器产生：序列化出的 JSON 不带块上下文，读回必须报未知变体，
    /// 而不是静默造出一条「块信息未知」的区移动。
    #[test]
    fn zone_events_cannot_be_read_back_from_json() {
        let json = serde_json::to_string(&parsed_zone()).expect("序列化失败");
        assert!(json.starts_with(r#"{"type":"zone","#), "{json}");
        let err = serde_json::from_str::<PowerEvent>(&json).expect_err("zone 不能从 JSON 读回");
        assert!(
            err.to_string().starts_with("unknown variant `zone`"),
            "{err}"
        );
    }

    /// `Record<number, number>` 的整数键在 JSON 里是字符串，两边都要吃得下。
    #[test]
    fn counts_uses_numeric_keys() {
        let ev: PowerEvent =
            serde_json::from_str(r#"{"type":"counts","hand":{"1":3,"2":4},"deck":{"1":26}}"#)
                .expect("反序列化失败");
        match &ev {
            PowerEvent::Counts { hand, deck } => {
                assert_eq!(PowerEvent::count_of(hand, 1), Some(3));
                assert_eq!(PowerEvent::count_of(hand, 2), Some(4));
                assert_eq!(PowerEvent::count_of(deck, 1), Some(26));
                assert_eq!(PowerEvent::count_of(deck, 9), None);
            }
            _ => panic!("判别错"),
        }
        let back = serde_json::to_string(&ev).expect("序列化失败");
        assert_eq!(
            back,
            r#"{"type":"counts","hand":{"1":3,"2":4},"deck":{"1":26}}"#
        );
    }

    #[test]
    fn discover_choices_roundtrip() {
        let ev = PowerEvent::Discover {
            choice_id: 7,
            player_id: Some(1),
            source_card_id: Some("EX1_050".into()),
            source_entity_id: None,
            originating_card_id: None,
            originating_entity_id: None,
            cards: vec![DiscoverChoice {
                entity_id: 90,
                card_id: "CS2_029".into(),
                ..Default::default()
            }],
        };
        let s = serde_json::to_string(&ev).expect("序列化失败");
        assert_eq!(
            s,
            r#"{"type":"discover","choiceId":7,"playerId":1,"sourceCardId":"EX1_050","cards":[{"entityId":90,"cardId":"CS2_029"}]}"#
        );
        assert_eq!(serde_json::from_str::<PowerEvent>(&s).expect("回读"), ev);
    }

    /// `PowerBlockEnd` / `SubSpellEnd` 两个变体：字段名 camelCase、站位快照是 `[实体 id, 站位]` 对的数组、
    /// 缺省的目标不出现在输出里；两边都能读回。
    #[test]
    fn round12_block_events_roundtrip() {
        let power_end = PowerEvent::PowerBlockEnd {
            entity_id: 12,
            card_id: "BE_036".into(),
            controller: 1,
            target_entity_id: Some(31),
            hand_positions: vec![(30, 1), (31, 2)],
            refreshed_costs: Vec::new(),
        };
        let s = serde_json::to_string(&power_end).expect("序列化失败");
        assert_eq!(
            s,
            r#"{"type":"powerBlockEnd","entityId":12,"cardId":"BE_036","controller":1,"targetEntityId":31,"handPositions":[[30,1],[31,2]]}"#
        );
        assert_eq!(
            serde_json::from_str::<PowerEvent>(&s).expect("回读"),
            power_end
        );

        let v = roundtrip(
            r#"{"type":"powerBlockEnd","entityId":12,"cardId":"MEND_304","controller":2,"handPositions":[]}"#,
        );
        assert_eq!(
            v,
            serde_json::json!({"type":"powerBlockEnd","entityId":12,"cardId":"MEND_304","controller":2,"handPositions":[]})
        );

        let sub_spell = PowerEvent::SubSpellEnd {
            prefab: "CATAFX_TamePet_Reveal_Super".into(),
            source_entity_id: 40,
            source_card_id: "MEND_304".into(),
            controller: 1,
            targets: vec![41, 42],
            result_entity_id: None,
            aya_coin_batch: None,
        };
        let s = serde_json::to_string(&sub_spell).expect("序列化失败");
        assert_eq!(
            s,
            r#"{"type":"subSpellEnd","prefab":"CATAFX_TamePet_Reveal_Super","sourceEntityId":40,"sourceCardId":"MEND_304","controller":1,"targets":[41,42]}"#
        );
        assert_eq!(
            serde_json::from_str::<PowerEvent>(&s).expect("回读"),
            sub_spell
        );
    }

    /// `kind()` 与 `POWER_EVENT_KINDS` 必须覆盖全部变体且同序。
    #[test]
    fn kinds_table_matches_variants() {
        let samples: Vec<PowerEvent> = vec![
            PowerEvent::GameStart {
                synthesized: None,
                reconnect: None,
                log_time: None,
            },
            PowerEvent::GameMeta {
                build_number: None,
                game_type: None,
                format_type: None,
                scenario_id: None,
            },
            PowerEvent::LocalPlayer {
                player_id: 1,
                name: None,
            },
            PowerEvent::Turn {
                turn: 1,
                current_player_id: 1,
            },
            PowerEvent::Mulligan { active: true },
            parsed_zone(),
            PowerEvent::ControlChange {
                entity_id: 1,
                card_id: String::new(),
                from_controller: 1,
                to_controller: 2,
                zone: String::new(),
            },
            PowerEvent::CreatorUpdate {
                entity_id: 1,
                controller: 1,
                zone: String::new(),
                creator_entity_id: None,
                creator_card_id: None,
                creator_dbf_id: None,
            },
            PowerEvent::Reveal {
                deck_observation: Default::default(),
                entity_id: 1,
                card_id: String::new(),
                controller: 1,
                zone: String::new(),
                premium: 0,
                identity_changed: None,
                creator_dbf_id: None,
                creator_card_id: None,
            },
            PowerEvent::Joust {
                entity_id: 1,
                card_id: String::new(),
                controller: 1,
                zone: String::new(),
            },
            PowerEvent::DeckShuffled { player_id: 1 },
            PowerEvent::RelicCast {
                controller: 1,
                entity_id: 30,
                card_id: "REV_834".into(),
                cast_seq: std::num::NonZeroI64::new(2).unwrap(),
                total_observed: false,
                xymox: Some(super::XymoxRelicSource {
                    entity_id: 21,
                    play_seq: std::num::NonZeroI64::new(1).unwrap(),
                    card_id: "REV_937t".into(),
                }),
            },
            PowerEvent::HandDiscoveryResult {
                source: 42,
                source_card_id: "RLK_569".into(),
                play_seq: std::num::NonZeroI64::new(4).unwrap(),
                controller: 1,
                cards: vec![super::HandDiscoveryCard {
                    entity_id: 44,
                    recipient: 1,
                    kind: super::HandDiscoveryKind::Selected,
                    card_id: Some("RLK_570t1".into()),
                    deck_controller: None,
                }],
            },
            PowerEvent::DeckDiscoverOffered {
                source: 40,
                source_card_id: "TIME_005t3".into(),
                controller: 1,
                play_seq: std::num::NonZeroI64::new(1).unwrap(),
                enemy_deck_controller: None,
            },
            PowerEvent::DeckTransformTarget {
                entity_id: 24,
                controller: 1,
                source: 15,
                source_card_id: "DRG_062".into(),
                play_seq: std::num::NonZeroI64::new(1).unwrap(),
                face_revealed: false,
            },
            PowerEvent::DeckEdge {
                entity_id: 1,
                controller: 1,
                card_id: String::new(),
                edge: hm_contract::types::DeckPositionNamed::Bottom,
                observed_cost: None,
            },
            PowerEvent::DeckTopToBottom {
                controller: 1,
                entity_id: Some(24),
                card_id: String::new(),
            },
            PowerEvent::DrawnSpellCopies {
                controller: 1,
                source_entity_id: 10,
                source_card_id: "TTN_845".into(),
                play_seq: std::num::NonZeroI64::new(1).unwrap(),
                card_id: "CS2_024".into(),
                entities: vec![11, 12],
            },
            PowerEvent::DrawnSpellCast {
                entity_id: 11,
                controller: 1,
                card_id: "CS2_024".into(),
                creator_entity_id: Some(10),
                cast_seq: None,
            },
            PowerEvent::Counts {
                hand: IndexMap::new(),
                deck: IndexMap::new(),
            },
            PowerEvent::Hero {
                player_id: 1,
                hero_card_id: String::new(),
                card_class: None,
            },
            PowerEvent::CurrentHero {
                keep_prior_class: false,
                player_id: 1,
                hero_card_id: String::new(),
                card_class: None,
            },
            PowerEvent::Attack {
                attacker_controller: 1,
                attacker_is_hero: false,
                target_controller: 2,
                target_is_hero: true,
                target_has_divine_shield: None,
                has_redirect_target: None,
                attack_resolution: None,
                secret_action: None,
            },
            PowerEvent::Damage {
                entity_id: 1,
                controller: 1,
                card_id: String::new(),
                is_hero: true,
                amount: 3,
                armor_absorbed: None,
                attacker_entity_id: None,
                attacker_controller: None,
                attacker_is_minion: None,
                secret_action: None,
            },
            PowerEvent::Fatigue {
                player_id: 1,
                value: 1,
            },
            PowerEvent::Discover {
                choice_id: 1,
                player_id: None,
                source_card_id: None,
                source_entity_id: None,
                originating_card_id: None,
                originating_entity_id: None,
                cards: Vec::new(),
            },
            PowerEvent::DiscoverEnd { choice_id: None },
            PowerEvent::AyaCoinChoice {
                source_entity_id: 10,
                controller: 1,
                card_id: "JAIL_504t".into(),
            },
            PowerEvent::AyaCoinResolution {
                source_entity_id: 10,
                controller: 2,
                block_seq: 1,
            },
            PowerEvent::HandSpellReplaced {
                entity_id: 11,
                controller: 2,
                effect_card_id: "BE_009t3".into(),
                source_entity_id: None,
            },
            PowerEvent::UluuChoices {
                entity_id: 12,
                controller: 1,
                cards: ["SW_422b".into(), "OG_047a".into()],
            },
            PowerEvent::PlayerTag {
                player_id: 1,
                tag: String::new(),
                value: 0,
            },
            PowerEvent::EntityTag {
                pending_two_mana_cancelled: false,
                cached_cost: false,
                entity_id: 1,
                controller: 1,
                card_id: String::new(),
                tag: String::new(),
                value: 0,
                card_type: None,
                zone: None,
            },
            PowerEvent::PlayerTeam {
                player_id: 1,
                team_id: 1,
            },
            PowerEvent::PlayerName {
                player_id: 1,
                name: String::new(),
            },
            PowerEvent::GameOver {
                result: String::new(),
                turns: 0,
                my_name: None,
                opp_name: None,
                local_resolved: true,
                log_time: None,
                spectated: None,
            },
            PowerEvent::Rewind {
                source: String::new(),
            },
            PowerEvent::ActionCheckpoint {
                entity_id: 1,
                block_seq: 1,
            },
            PowerEvent::ActionRollback { block_seq: 1 },
            PowerEvent::SecretTriggered {
                entity_id: 1,
                card_id: "EX1_287".into(),
                controller: 1,
                block_seq: 1,
                root_block_seq: 1,
            },
            PowerEvent::PowerBlockEnd {
                entity_id: 1,
                card_id: "BE_036".into(),
                controller: 1,
                target_entity_id: None,
                hand_positions: Vec::new(),
                refreshed_costs: Vec::new(),
            },
            PowerEvent::SubSpellEnd {
                prefab: String::new(),
                source_entity_id: 1,
                source_card_id: String::new(),
                controller: 1,
                targets: Vec::new(),
                result_entity_id: None,
                aya_coin_batch: None,
            },
            PowerEvent::FoolsGoldHandPair {
                source: 20,
                controller: 2,
                play_seq: std::num::NonZeroI64::new(7).unwrap(),
                cards: [90, 91],
            },
            PowerEvent::EmergencyMeetingHandGroup {
                source: 21,
                controller: 2,
                play_seq: std::num::NonZeroI64::new(8).unwrap(),
                cards: [92, 94, 93],
            },
            PowerEvent::ArchaedasHammerSpell {
                weapon: 40,
                controller: 2,
                card_id: "CORE_WON_350".into(),
            },
        ];
        assert_eq!(
            samples.len(),
            POWER_EVENT_KINDS.len(),
            "变体数与字面量表不一致"
        );
        for (ev, &kind) in samples.iter().zip(POWER_EVENT_KINDS) {
            assert_eq!(ev.kind(), kind);
            // 序列化出来的 type 必须就是那个字面量
            let v = serde_json::to_value(ev).expect("序列化失败");
            assert_eq!(v["type"], serde_json::Value::String(kind.to_string()));
        }
    }
}
