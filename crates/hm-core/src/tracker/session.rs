//! 对局会话两块状态与其工厂。
//!
//! 重置口径是「整体换新实例」：两块会话都直接用 `Default` 换一份新的（漏赋值由类型系统兜住）。
//!
//! # 保序说明（遍历顺序有语义的字段）
//!
//! 下列字段的遍历顺序进入 VM 或影响判定，必须用 [`IndexMap`] / [`IndexSet`]：
//!
//! | 字段 | 依赖点 |
//! | --- | --- |
//! | `created` | `deckVM.createdCards` 先按插入序建表再排序；同 cost 同名不会并列，插入序不外泄，但 `dynamicRelated(REV_246)` 的 fuzzy 集合按插入序去重 |
//! | `played.mine` / `played.opp` | `oppVM.played`、`matchRecord.myPlayed`、Tess/Mixtape 生成池、协同签名 `oppDeckSig` 全部按插入序遍历 |
//! | `opp_hand` | `oppVM.hand` 按插入序建表，排序键 `(pos, turn)` 有并列（两张都无 `pos` 且同回合），**稳定排序下插入序即最终序** |
//! | `history.opp_summoned` | 同上，`oppVM.summoned` 排序键 `(cost, name)` 可并列 |
//! | `history.grave.mine` / `history.grave.opp` | `graveVM` 与机制池按插入序遍历；`mechanicPoolCards` 的 `seen` 去重取**首次出现**的那张 |
//! | `minions_in_play` | `boardVM` 按插入序建表后按 `play_index` 稳定排序；`secretCtx` 计数与之无关 |
//! | `effects` | `effectsVM` 按插入序建表后按 `(kind, cost, name)` 稳定排序 |
//! | `entity_pos` / `my_hand` | `deckVM.mulliganHand`、`countHandWithRace` 按插入序遍历 |
//! | `active_secrets` | `fireSecretTrigger` 把 `[...keys()]` 存进 `pending_secret_elims`；`secretVM` 按插入序建候选集合数组 |
//! | `my_deck_debited` / `history.opp_deck_debited` | `replayDeckHistory` 按集合序逐个 `dec`，顺序影响「先扣哪张同名牌」 |
//! | `recent_discovers` | 超出上限时删**最早**插入的那条 |
//! | `history.opp_deck` | `oppVM.deck` 与 `oppDeckSig` 按插入序遍历（[`DeckIndex`] 内部是有序表） |
//! | `heroes` / `fatigue` / `corpses` / … | `resolveOppPid` 无候选时按插入序吸收 |

use std::collections::VecDeque;
use std::num::NonZeroI64;

use indexmap::{IndexMap, IndexSet};

use crate::events::{
    AttackPoolPick, DiscoverChoice, PlayResolution, PlayTargetObservation, SecretAction,
};
use hm_contract::types::{DeckKnownSource, DeckPosition, GameVM, MatchSide, OppHandOrigin};

use super::model::{DeckIndex, EffectEntry, GraveEntry, PlayTimeline};

/// 同一类状态按本地玩家与对手分别保存，侧别不改变其内部顺序。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PerSide<T> {
    pub mine: T,
    pub opp: T,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct TrustFallStats {
    pub source: i64,
    pub bonus: [i64; 2],
    pub printed: Option<[i64; 2]>,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct IvoryDiscoveryPick {
    pub source: i64,
    pub source_card: String,
    pub amount: i64,
    pub at_least: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct PublicHandChoice {
    pub source: i64,
    pub source_card: String,
    pub others: Vec<String>,
    pub cost_delta: Option<i64>,
    /// The paired hand entity, when both unselected options were actually received.
    pub paired_entity: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum IcebeltDraw {
    Partner(i64),
    NonMinion,
    PublicType(&'static str),
}

impl IcebeltDraw {
    pub(super) fn hint(self) -> Option<hm_contract::types::IcebeltDrawHint> {
        use hm_contract::types::IcebeltDrawHint::*;
        match self {
            Self::Partner(_) => Some(PairContainsNonMinion),
            Self::PublicType("MINION") => None,
            Self::NonMinion | Self::PublicType(_) => Some(NonMinion),
        }
    }
}

/// 对手手牌一条。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct OppHandRec {
    /// Exact battlecry and play that changed this particular hidden hand entity.
    pub(super) alarashi_transform: Option<(i64, NonZeroI64)>,
    pub(super) cost_transform: Option<crate::events::HandCostTransform>,
    /// Hero at the observed hand transformation, which may occur long after creation.
    pub(super) transform_hero: Option<Box<GenerationHero>>,
    pub(super) mirror_form: Option<Box<MirrorForm>>,
    /// Source identified by the trigger that rolled this hidden hand slot.
    pub(super) imposter_form: Option<crate::events::HandImposter>,
    /// Printed candidates fixed at the birth of this particular hidden treasure.
    pub(super) excavated_treasure: Option<(i64, Vec<String>)>,
    /// Source and twin entity from a single completed Thistle Tea Set POWER.
    pub(super) tea_set_twin: Option<(i64, i64)>,
    pub(super) icebelt_draw: Option<IcebeltDraw>,
    pub(super) ordered_draw: Option<Box<OrderedDrawSource>>,
    pub(super) played_draw_candidates: Option<Box<[String]>>,
    pub(super) tutor_draw_cost: Option<i64>,
    pub(super) tutor_draw_cost_delta: Option<i64>,
    pub entity_id: i64,
    pub turn: i64,
    pub origin: OppHandOrigin,
    /// 开局后手由系统额外发放；按发牌事件记录，与幸运币皮肤 ID 无关。
    pub opening_coin: bool,
    pub(super) aya_coin: Option<AyaCoinTransform>,
    pub(super) coin_birth: Option<CoinBirth>,
    pub(super) ascent: Option<AscentCost>,
    pub card_id: Option<String>,
    pub creator_card_id: Option<String>,
    /// Public generator and its observed attack when the generated card entered hand.
    pub attack_pool_pick: Option<AttackPoolPick>,
    pub(super) unchosen_options: Option<Box<PublicHandChoice>>,
    pub(super) footsteps_carrier: Option<(NonZeroI64, Option<NonZeroI64>)>,
    pub(super) ivory_discovery: Option<Box<IvoryDiscoveryPick>>,
    pub(super) trust_fall: Option<Box<TrustFallStats>>,
    pub(super) generation_hero: GenerationHero,
    pub(super) attack_pool_play_seq: Option<NonZeroI64>,
    pub scion_runes: u8,
    /// Cost change observed or proven at the moment the effect creates this card.
    pub creation_cost_delta: Option<i64>,
    /// A matching DISPLAYED_CREATOR must confirm a block-derived discount.
    pub pending_discount_source: Option<i64>,
    /// A public forge action observed while this entity was in the opponent's hand.
    pub(super) forged_in_hand: bool,
    pub(super) health_payment_override: Option<bool>,
    /// A revealed Godfrey mirror explicitly linked to this exact recovery token.
    pub(super) recovered_card_id: Option<String>,
    /// Identity and source proven by a public choice and its physical result.
    pub(super) confirmed_choice: Option<ChoiceIdentity>,
    pub(super) identified_by_bwonsamdi_boon: bool,
    /// Ordered slot in a confirmed Arcanomicon spawn, with its source entity.
    pub(super) arcanomicon_leyline: Option<(i64, &'static str)>,
    /// Public class of Shadowed Informant at the moment it produced this card.
    pub informant_class: Option<&'static str>,
    pub(super) creator_pool_actor: Option<CreatorPoolActor>,
    /// The confirmed birth action, even if an in-hand transformation later changes the creator.
    pub(super) generation_action: Option<(i64, NonZeroI64)>,
    pub(super) hand_copy_pool: Option<HandCopyPool>,
    pub(super) runic_discovery: Option<super::elise::RunicDiscovery>,
    pub(super) shatter: Option<crate::events::ShatterMove>,
}

impl OppHandRec {
    /// Reset all derived identity/origin facts on an in-place identity change.
    /// Exhaustive destructuring ensures any new field on `OppHandRec` must be classified.
    pub(super) fn reset_for_identity_change(&mut self) {
        let Self {
            entity_id,
            turn,
            origin,
            card_id,
            creator_card_id,
            generation_hero,
            alarashi_transform: _,
            cost_transform: _,
            transform_hero: _,
            mirror_form: _,
            imposter_form: _,
            excavated_treasure: _,
            tea_set_twin: _,
            icebelt_draw: _,
            ordered_draw: _,
            played_draw_candidates: _,
            tutor_draw_cost: _,
            tutor_draw_cost_delta: _,
            opening_coin: _,
            aya_coin: _,
            coin_birth: _,
            ascent: _,
            attack_pool_pick: _,
            unchosen_options: _,
            footsteps_carrier: _,
            ivory_discovery: _,
            trust_fall: _,
            attack_pool_play_seq: _,
            scion_runes: _,
            creation_cost_delta: _,
            pending_discount_source: _,
            forged_in_hand: _,
            health_payment_override: _,
            recovered_card_id: _,
            confirmed_choice: _,
            identified_by_bwonsamdi_boon: _,
            arcanomicon_leyline: _,
            informant_class: _,
            creator_pool_actor: _,
            generation_action: _,
            hand_copy_pool: _,
            runic_discovery: _,
            shatter: _,
        } = std::mem::take(self);
        *self = Self {
            entity_id,
            turn,
            origin,
            card_id,
            creator_card_id,
            generation_hero,
            ..Self::default()
        };
    }

    pub(super) fn stolen(entity_id: i64, turn: i64, card_id: &str) -> Self {
        Self {
            entity_id,
            turn,
            origin: OppHandOrigin::Created,
            card_id: (!card_id.is_empty()).then(|| card_id.to_owned()),
            ..Self::default()
        }
    }
}

/// The effect that created a Coin or changed an existing hand slot into one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct CoinBirth {
    pub source_entity: i64,
    pub source_card_id: String,
    pub confirmed: bool,
}

/// Costs of the previous identity at the moment Ascent transforms this slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct AscentCost {
    pub source: i64,
    pub printed: Option<i64>,
    pub observed: Option<i64>,
    pub preview_cost: Option<i64>,
}

/// The local hand observed when an opponent effect generated a copy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct HandCopyPool {
    pub source_entity: i64,
    pub play_seq: Option<NonZeroI64>,
    pub cards: IndexMap<i64, String>,
    pub unknown_count: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct MirrorForm {
    pub roll: crate::events::HandMirrorRoll,
    pub candidates: Option<MirrorCandidates>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct MirrorCandidates {
    pub cards: Vec<String>,
    pub unknown: i64,
}

#[derive(Debug, Clone)]
pub(super) struct AlarashiForm {
    pub cost: Option<i64>,
    pub attack: Option<i64>,
    pub health: Option<i64>,
    pub revealed: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct OrderedDrawSource {
    pub entity: i64,
    pub play: NonZeroI64,
    pub power: NonZeroI64,
}

#[derive(Debug, Clone)]
pub(super) struct OrderedDrawSlot {
    pub entity: i64,
    pub face: Option<String>,
    pub kind: Option<String>,
}

#[derive(Debug, Clone)]
pub(super) enum PlayedPoolEvidence {
    DeckDiscover(Box<hm_contract::types::DynamicRelatedVM>),
    OrderedDraws {
        effect: crate::events::OrderedDraw,
        batches: IndexMap<NonZeroI64, Vec<OrderedDrawSlot>>,
    },
    Alarashi {
        actor: Box<CreatorPoolActor>,
        forms: IndexMap<i64, AlarashiForm>,
    },
    HandTransforms {
        effect: crate::events::HandCostEffect,
        hero: GenerationHero,
        targets: IndexMap<i64, crate::events::HandCostTransform>,
        revealed: IndexMap<i64, String>,
    },
    RebornAtBattlecry(Vec<String>),
    OathstoneAtCast(Vec<String>),
    TomeDecoded(String),
    EnemyDeckEffect {
        source: String,
        prior_minions: Vec<String>,
        destroy_targets: IndexMap<i64, String>,
        top_cards: IndexMap<i64, String>,
    },
    Attacks {
        source: &'static str,
        values: std::collections::BTreeSet<(i64, GenerationHero)>,
        revealed: IndexMap<i64, String>,
    },
    Scion {
        picks: IndexMap<i64, (GenerationHero, u8)>,
        revealed: IndexMap<i64, String>,
    },
    HandCopy {
        pool: HandCopyPool,
        revealed: IndexMap<i64, String>,
    },
    BoardCopies(Vec<(BoardCopyZone, String)>),
    FinsCopies(IndexMap<i64, String>),
    CheeseCost(i64),
    Amalgam {
        play: AmalgamPlay,
        revealed: IndexMap<i64, String>,
    },
    Creator {
        actor: Box<CreatorPoolActor>,
        revealed: IndexMap<i64, String>,
    },
    Breakout {
        actor: Box<CreatorPoolActor>,
        revealed: IndexMap<i64, String>,
    },
    DeckCast {
        source: String,
        action: crate::events::DeckCastAction,
        revealed: IndexMap<i64, String>,
    },
    InformantClass(String),
    ZephrysTours(Box<[&'static str]>),
    Ectoplasm(Vec<String>),
    EnemySpell(String),
    Ambiguous,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum BoardCopyZone {
    Hand,
    Deck,
}

#[derive(Debug, Clone)]
pub(super) struct PendingBoardCopy {
    pub birth: crate::events::BoardCopyBirth,
    pub controller: i64,
    pub zone: BoardCopyZone,
    pub confirmed: bool,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct FinsCopy {
    pub source: i64,
    pub seq: NonZeroI64,
    pub controller: i64,
    pub cleanup: Option<i64>,
}

#[derive(Debug, Clone, Copy, Default)]
pub(super) struct CheeseUpgrades {
    pub last_turn: i64,
    pub count: i64,
}

#[derive(Debug, Clone)]
pub(super) struct AmalgamPlay {
    pub targets: Box<[String]>,
    pub hero: GenerationHero,
}

#[derive(Debug, Clone)]
pub(super) enum SecretCastSlots {
    Full,
    Open(Box<[String]>),
}

#[derive(Debug, Clone, Default)]
pub(super) struct OppPlay {
    pub entity_id: i64,
    pub seq: Option<NonZeroI64>,
    pub choose_one_index: Option<u8>,
    pub choose_one_face: Option<Box<str>>,
    pub cthun_abilities: Vec<String>,
    pub excavated_twice: Option<bool>,
    /// Occupied Secret slots on the acting side just before this Battlecry.
    pub secret_slots_at_play: Option<SecretCastSlots>,
    /// Acting hero for class-dependent Discover effects resolved by this play.
    pub discovery_hero_at_play: Option<Box<GenerationHero>>,
    pub excavation_legendaries: Option<Box<[String]>>,
    pub archimonde_prior_demons: Option<Box<[String]>>,
    pub lynessa_casts: Option<Box<[String]>>,
    pub deck_had_minion: Option<bool>,
    pub deck_had_duplicates: bool,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct DarkGiftHandBirth {
    pub source: i64,
    pub seq: NonZeroI64,
    pub proxy: i64,
}

/// Source and action evidence preserved while a hidden spell is in the secret zone.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct SecretHandOrigin {
    pub source: String,
    pub entity: i64,
    pub controller: i64,
    pub proxy: Option<i64>,
    pub action: Option<NonZeroI64>,
    pub candidates: Box<[String]>,
    /// Public creator evidence disagreed for this exact secret entity.
    pub creator_conflicted: bool,
    /// This action cast a card already in the deck. Its original creator is independent.
    pub deck_cast: bool,
    /// Directly cast secrets remain pending until the public creator matches the birth block.
    pub pending_direct_actor: Option<Box<CreatorPoolActor>>,
}

/// Fresh minions created by one public effect outside the source card's play.
#[derive(Debug, Clone)]
pub(super) struct LaterSummons {
    pub source: String,
    pub effect: crate::events::SummonEffect,
    pub cards: IndexMap<i64, SummonedMinion>,
}

#[derive(Debug, Clone)]
pub(super) struct CthunTriggerReceipt {
    pub source: String,
    pub controller: i64,
    pub abilities: Vec<String>,
}

/// A card visibly created in our hand by an opposing trigger.
#[derive(Debug, Clone)]
pub(super) struct TriggerGift {
    pub source_entity: i64,
    pub source_card: String,
    pub card_id: String,
}

/// Public outcomes of one opposing PLAY, keyed by the resulting entity.
#[derive(Debug, Clone, Default)]
pub(super) struct PlayProducts {
    pub source: String,
    pub minions: IndexMap<i64, SummonedMinion>,
    pub summoned_for_us: IndexMap<i64, SummonedMinion>,
    pub weapons: IndexMap<i64, String>,
    pub equipped_for_us: IndexMap<i64, String>,
    pub given_to_us: IndexMap<i64, String>,
}

#[derive(Debug, Clone)]
pub(super) struct HandDiscoveryHistory {
    pub source: String,
    pub controller: i64,
    pub cards: IndexMap<i64, crate::events::HandDiscoveryCard>,
}

#[derive(Debug, Clone)]
pub(super) struct ResolvedRelic {
    pub card_id: String,
    pub xymox: Option<crate::events::XymoxRelicSource>,
}

#[derive(Debug, Clone)]
pub(super) struct ImpFormantHistory {
    pub source: i64,
    pub source_card_id: String,
    pub source_controller: i64,
    pub play_seq: Option<NonZeroI64>,
    pub summoned: IndexMap<i64, SummonedMinion>,
}

#[derive(Debug, Clone)]
pub(super) struct SummonedMinion {
    pub card_id: String,
    pub attack: Option<i64>,
    pub health: Option<i64>,
}

impl SecretHandOrigin {
    pub(super) fn new(
        source: impl Into<String>,
        entity: i64,
        controller: i64,
        action: Option<NonZeroI64>,
    ) -> Self {
        Self {
            source: source.into(),
            entity,
            controller,
            proxy: None,
            action,
            candidates: Box::default(),
            creator_conflicted: false,
            deck_cast: false,
            pending_direct_actor: None,
        }
    }

    pub fn matches_creator(&self, entity: i64, card_id: &str) -> bool {
        (entity == self.entity && (card_id.is_empty() || card_id == self.source))
            || (self.proxy == Some(entity)
                && matches!(card_id, "" | crate::card_id::DARK_GIFT_PROXY))
    }

    pub fn matches_origin(&self, origin: &crate::events::EntityOriginObservation) -> bool {
        let mut references = origin
            .creator
            .iter()
            .chain(origin.displayed_creator.iter())
            .filter(|creator| creator.entity_id > 0)
            .peekable();
        !origin.identity_changed
            && origin.forged != Some(true)
            && !origin.transformed_from_card.is_some_and(|dbf| dbf > 0)
            && (self.deck_cast
                || (references.peek().is_some()
                    && references
                        .all(|creator| self.matches_creator(creator.entity_id, &creator.card_id))))
    }
}

impl DarkGiftHandBirth {
    pub(super) fn matches_proxy(&self, creator: &crate::events::OriginCreator) -> bool {
        creator.entity_id == self.proxy
            && matches!(
                creator.card_id.as_str(),
                "" | crate::card_id::DARK_GIFT_PROXY
            )
    }

    pub(super) fn matches_origin(&self, origin: &crate::events::EntityOriginObservation) -> bool {
        let references = || origin.creator.iter().chain(origin.displayed_creator.iter());
        let matches = |creator: &crate::events::OriginCreator| {
            creator.entity_id == self.source || self.matches_proxy(creator)
        };
        references().any(matches)
            && references()
                .filter(|creator| creator.entity_id > 0)
                .all(matches)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct AyaCoinTransform {
    pub batch: i64,
    pub source_entity: i64,
    pub variant: AyaCoinVariant,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct AyaSourceChoice {
    pub controller: i64,
    pub batch: Option<i64>,
    pub variant: AyaCoinVariant,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum AyaCoinVariant {
    Pending,
    Confirmed(&'static str),
    Conflicting,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct ChoiceIdentity {
    pub source_entity: i64,
    pub source_card: &'static str,
    pub card: String,
}

#[derive(Debug, Clone)]
pub(super) struct ShuffleOutcome {
    pub source: &'static str,
    pub selected: String,
    pub shuffled: Vec<String>,
}

impl OppHandRec {
    /// The unpicked options were shuffled in. A hidden draw is still just a draw.
    pub(super) fn private_discover_draw(&self, displayed: Option<&str>) -> bool {
        self.origin == OppHandOrigin::Drawn
            && self.visible_card_id().is_none()
            && self
                .creator_pool_actor
                .as_ref()
                .is_none_or(|actor| actor.dark_gift_proxy.is_none())
            && [self.creator_card_id.as_deref(), displayed]
                .into_iter()
                .flatten()
                .any(|id| matches!(crate::card_id::strip_set_prefix(id), "EDR_882" | "TLC_514"))
    }

    pub(super) fn confirmed_aya_coin(&self) -> Option<AyaCoinTransform> {
        self.aya_coin
            .filter(|_| self.coin_birth.as_ref().is_none_or(|birth| birth.confirmed))
    }

    pub(super) fn visible_card_id(&self) -> Option<&str> {
        self.card_id
            .as_deref()
            .filter(|id| !id.is_empty())
            .or_else(|| match self.aya_coin {
                Some(_) => match self.confirmed_aya_coin()?.variant {
                    AyaCoinVariant::Confirmed(id) => Some(id),
                    AyaCoinVariant::Pending | AyaCoinVariant::Conflicting => None,
                },
                None => self
                    .coin_birth
                    .as_ref()
                    .filter(|birth| birth.confirmed)
                    .map(|_| "GAME_005"),
            })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct FootstepsChoice {
    /// The observed played face when a newer play replaces this row's last play.
    pub earlier_source: Option<Box<str>>,
    pub hand: i64,
    pub hero: GenerationHero,
    pub unchosen: Vec<String>,
    pub selected: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct FabledHandMember {
    pub source: i64,
    pub power: NonZeroI64,
    pub original: Option<String>,
}

/// Generating player's class and active faction when a pool is evaluated.
#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct GenerationHero {
    pub class: Option<String>,
    pub faction_hero: Option<&'static str>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct PlayerEffectPlay {
    pub card_id: &'static str,
    pub entity: i64,
    pub seq: NonZeroI64,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct CreatorPoolActor {
    pub side: MatchSide,
    pub hero: GenerationHero,
    /// The class of the generator's opponent when the new hand entity entered.
    pub opponent_class: Option<String>,
    pub opponent_class_changed: bool,
    /// If present, DISPLAYED_CREATOR must match this exact entity.
    pub displayed_source: Option<i64>,
    pub displayed_source_card_id: Option<String>,
    pub player_effect_play: Option<PlayerEffectPlay>,
    /// The exact intermediate entity observed inside the source's PLAY.
    pub dark_gift_proxy: Option<i64>,
    /// Intermediate proxy entity recorded on deck-generation births (e.g. Prince Malchezaar).
    pub creator_proxy: Option<NonZeroI64>,
    /// Known eligible deck identities when Nightmare Fuel created this hand card.
    pub deck_candidates: Option<NightmareFuelPool>,
    pub opponent_deck_spells_at_birth: Option<Box<[String]>>,
    pub confirmed_by_creator: bool,
    pub action: Option<CreatorPoolAction>,
    pub discover_cost: Option<i64>,
    pub sands_of_time_rewound: Option<bool>,
    pub primus_ability: Option<&'static str>,
    pub moon_blessing: Option<MoonBlessingBirth>,
    pub public_hand_birth: Option<PublicHandBirth>,
    /// Race confirmed for this entity by an ordered pair from Fool's Gold.
    pub fools_gold_race: Option<&'static str>,
    /// Product category confirmed by three adjacent entries from Emergency Meeting.
    pub emergency_meeting_product: Option<EmergencyMeetingProduct>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum EmergencyMeetingProduct {
    Crewmate,
    Demon,
}

#[derive(Debug, Clone)]
pub(super) struct DeckGenerationBirth {
    pub controller: i64,
    pub actor: CreatorPoolActor,
    pub creator_proxy: Option<NonZeroI64>,
}

impl DeckGenerationBirth {
    pub(super) fn matches_creator(&self, entity: i64) -> bool {
        self.actor.displayed_source == Some(entity)
            || self.creator_proxy.map(NonZeroI64::get) == Some(entity)
    }
}

#[derive(Debug, Clone)]
pub(super) struct DrawnSpellCopy {
    pub cast_seq: Option<NonZeroI64>,
    pub controller: i64,
    pub source: i64,
    pub seq: NonZeroI64,
    pub card_id: String,
    pub source_card_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct NightmareFuelPool {
    pub cards: Box<[String]>,
    pub partial: bool,
}

impl CreatorPoolActor {
    pub(super) fn matches_dark_gift_proxy(&self, entity: i64, card_id: &str) -> bool {
        self.dark_gift_proxy == Some(entity)
            && matches!(card_id, "" | crate::card_id::DARK_GIFT_PROXY)
    }

    pub(super) fn matches_creator_proxy(&self, entity: i64, card_id: &str) -> bool {
        self.creator_proxy == NonZeroI64::new(entity)
            && (card_id.is_empty() || self.displayed_source_card_id.as_deref() == Some(card_id))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum CreatorPoolAction {
    Play(NonZeroI64),
    Trigger(NonZeroI64),
    SecretTrigger { seq: NonZeroI64, replaced: String },
    Location(crate::events::LocationActivation),
}

#[derive(Debug, Clone)]
pub(super) enum HandTemporary {
    Tag(bool),
    FromDeckDiscover,
    Generated {
        source: i64,
        action: CreatorPoolAction,
    },
}

impl HandTemporary {
    pub(super) fn active(&self) -> bool {
        match self {
            Self::Tag(value) => *value,
            Self::FromDeckDiscover => true,
            Self::Generated { action, .. } => action.confirmed(),
        }
    }
}

impl CreatorPoolAction {
    /// The deathrattle and location have different resolution windows from a played generator.
    pub(super) fn matches_temporary_source(&self, id: &str) -> bool {
        match crate::card_id::strip_set_prefix(id) {
            "TID_707" => matches!(self, Self::Trigger(_)),
            "TLC_449" => matches!(self, Self::Location(_)),
            _ => matches!(self, Self::Play(_)),
        }
    }

    pub(super) fn confirmed(&self) -> bool {
        match self {
            Self::Location(activation) => activation.is_confirmed(),
            _ => true,
        }
    }

    pub(super) fn seq(&self) -> NonZeroI64 {
        match self {
            Self::Play(seq) | Self::Trigger(seq) => *seq,
            Self::SecretTrigger { seq, .. } => *seq,
            Self::Location(activation) => activation.seq,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct PublicHandBirth {
    pub pending_assembly_option: Option<NonZeroI64>,
    pub effect: crate::card_id::PublicHandEffect,
    pub generation_cost: Option<i64>,
    pub script_value: Option<i64>,
    pub health_payment_turn: Option<i64>,
    pub target_dbf: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct MoonBlessingBirth {
    pub source_entity: i64,
    pub remaining_mana: Option<i64>,
    pub imbue: Option<i64>,
}

#[derive(Debug, Clone)]
pub(super) struct ShaladrassilDream {
    pub cast: crate::events::ShaladrassilCast,
    pub creator_observed: bool,
    pub played_face: Option<String>,
}

/// 一次发现会话。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct DiscoverSession {
    pub choice_id: i64,
    pub player_id: Option<i64>,
    pub source_card_id: Option<String>,
    pub source_entity_id: Option<i64>,
    pub originating_card_id: Option<String>,
    pub originating_entity_id: Option<i64>,
    pub cards: Vec<DiscoverChoice>,
}

/// 牌库里身份已知的一张牌。
#[derive(Debug, Clone, PartialEq)]
pub struct DeckKnownEntry {
    pub card_id: String,
    /// Cost reported while this physical copy was in its current deck.
    pub observed_cost: Option<i64>,
    pub position: Option<DeckPosition>,
    pub source: DeckKnownSource,
}

/// A public effect that puts a specific copy on top of a deck.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum DeckTopEffect {
    MerchSeller,
    DemonicDeal,
    Coilbearer,
    TimewayWanderer,
    SweetDreams,
}

impl DeckTopEffect {
    pub fn from_card(id: &str) -> Option<Self> {
        Some(match crate::card_id::strip_set_prefix(id) {
            crate::card_id::MERCH_SELLER => Self::MerchSeller,
            "WORK_014" => Self::DemonicDeal,
            "BE_150" => Self::Coilbearer,
            "TOT_116" => Self::TimewayWanderer,
            "EDR_100t8" => Self::SweetDreams,
            _ => return None,
        })
    }

    pub fn description(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::MerchSeller => (
                crate::card_id::MERCH_SELLER,
                "SPELL",
                "overlay.oppHandUnknownSpell",
            ),
            Self::DemonicDeal => ("WORK_014", "MINION", "overlay.deckUnknownExpensiveDemon"),
            Self::Coilbearer => ("BE_150", "SPELL", "overlay.oppHandUnknownSpell"),
            Self::TimewayWanderer => ("TOT_116", "SPELL", "overlay.oppHandUnknownSpell"),
            Self::SweetDreams => ("EDR_100t8", "MINION", "overlay.oppHandUnknownMinion"),
        }
    }
}

#[derive(Debug, Clone)]
pub(super) struct DeckTopOrigin {
    pub effect: DeckTopEffect,
    creator: Option<i64>,
    pub confirmed: bool,
}

/// For each copy, the greatest distance from either deck edge still supported
/// by observations (one means the edge card). Keep deeper bounds too: a
/// confirmed bottom draw can bring the fourth card into the bottom three.
#[derive(Debug, Clone, Default)]
pub(super) struct DeckEnds {
    top: IndexMap<i64, i64>,
    bottom: IndexMap<i64, i64>,
    last_insert: Option<i64>,
    pub origins: IndexMap<i64, DeckTopOrigin>,
    pub awaiting_count: bool,
}

impl DeckEnds {
    fn insert_at(edge: &mut IndexMap<i64, i64>, distance: i64) {
        for bound in edge.values_mut().filter(|n| **n >= distance) {
            *bound = bound.saturating_add(1);
        }
    }

    fn remove(edge: &mut IndexMap<i64, i64>, entity: i64) {
        if edge.shift_remove(&entity) == Some(1) {
            for bound in edge.values_mut() {
                *bound = (*bound - 1).max(1);
            }
        }
    }

    pub fn enter(&mut self, entity: i64) {
        self.origins.swap_remove(&entity);
        self.forget(entity);
        Self::insert_at(&mut self.top, 1);
        Self::insert_at(&mut self.bottom, 1);
        self.last_insert = Some(entity);
        self.awaiting_count = true;
    }

    pub fn leave(&mut self, entity: i64) {
        self.origins.swap_remove(&entity);
        Self::remove(&mut self.top, entity);
        Self::remove(&mut self.bottom, entity);
        self.last_insert = None;
        self.awaiting_count = true;
    }

    pub fn forget(&mut self, entity: i64) {
        self.top.shift_remove(&entity);
        self.bottom.shift_remove(&entity);
    }

    pub fn placed(&mut self, entity: i64, edge: hm_contract::types::DeckPositionNamed) {
        let (near, far) = match edge {
            hm_contract::types::DeckPositionNamed::Top => (&mut self.top, &mut self.bottom),
            hm_contract::types::DeckPositionNamed::Bottom => (&mut self.bottom, &mut self.top),
        };
        if self.last_insert != Some(entity) {
            Self::remove(near, entity);
            Self::insert_at(near, 1);
            Self::remove(far, entity);
        }
        near.insert(entity, 1);
        far.shift_remove(&entity);
        self.last_insert = None;
    }

    pub fn move_top_to_bottom(&mut self, entity: Option<i64>) {
        if let Some(entity) = entity {
            // The linked copy was at the top just before it moved. A different
            // claimed top is stale. The remaining bounds move one slot closer.
            self.top
                .retain(|id, distance| *id != entity && *distance > 1);
            for distance in self.top.values_mut() {
                *distance -= 1;
            }
            self.bottom.shift_remove(&entity);
            Self::insert_at(&mut self.bottom, 1);
            self.bottom.insert(entity, 1);
        } else {
            self.top.clear();
            self.bottom.clear();
        }
        self.last_insert = None;
    }

    pub fn positioned(&mut self, entity: i64, index: i64, count: Option<i64>) {
        if index <= 0 || (!self.awaiting_count && count.is_some_and(|n| index > n)) {
            self.forget(entity);
            return;
        }
        let bottom = count
            .filter(|&n| !self.awaiting_count && index <= n)
            .map(|n| n - index + 1);
        if bottom.is_some()
            && self.top.get(&entity) == Some(&index)
            && self.bottom.get(&entity).copied() == bottom
        {
            // Both bounds coincide at the observed slot; a repeated position
            // report did not insert a card or move its neighbours.
            self.last_insert = None;
            return;
        }
        if self.last_insert != Some(entity) {
            Self::remove(&mut self.top, entity);
            Self::remove(&mut self.bottom, entity);
            Self::insert_at(&mut self.top, index);
            Self::insert_at(&mut self.bottom, bottom.unwrap_or(1));
        }
        self.last_insert = None;
        self.top.insert(entity, index);
        if let Some(distance) = bottom {
            self.bottom.insert(entity, distance);
        } else {
            self.bottom.shift_remove(&entity);
        }
    }

    pub fn reverse(&mut self) {
        std::mem::swap(&mut self.top, &mut self.bottom);
        self.last_insert = None;
    }

    pub fn begin_top_creation(&mut self, entity: i64, creator: i64, effect: DeckTopEffect) {
        self.origins.insert(
            entity,
            DeckTopOrigin {
                effect,
                creator: Some(creator),
                confirmed: false,
            },
        );
    }

    pub fn check_top_creator(&mut self, entity: i64, creator: i64) {
        let Some(origin) = self.origins.get_mut(&entity) else {
            return;
        };
        let Some(expected) = origin.creator else {
            return;
        };
        if expected != creator {
            self.origins.swap_remove(&entity);
            self.forget(entity);
            return;
        }
        if !origin.confirmed {
            origin.confirmed = true;
            // Confirmation can arrive after shuffling, drawing or another insertion.
            if self.last_insert == Some(entity) {
                self.placed(entity, hm_contract::types::DeckPositionNamed::Top);
            }
        }
    }

    pub fn confirm_dream_target(&mut self, entity: i64) {
        if self.last_insert == Some(entity) {
            self.placed(entity, hm_contract::types::DeckPositionNamed::Top);
            self.origins.insert(
                entity,
                DeckTopOrigin {
                    effect: DeckTopEffect::SweetDreams,
                    creator: None,
                    confirmed: true,
                },
            );
        }
    }

    pub fn exact_edge(&self, entity: i64) -> Option<hm_contract::types::DeckPositionNamed> {
        use hm_contract::types::DeckPositionNamed;
        if self.top.get(&entity) == Some(&1) {
            Some(DeckPositionNamed::Top)
        } else if self.bottom.get(&entity) == Some(&1) {
            Some(DeckPositionNamed::Bottom)
        } else {
            None
        }
    }

    pub fn top_card(&self) -> Option<i64> {
        self.top
            .iter()
            .find_map(|(&entity, &distance)| (distance == 1).then_some(entity))
    }

    pub fn within_bottom_three(&self, entity: i64) -> bool {
        self.bottom
            .get(&entity)
            .is_some_and(|&distance| distance <= 3)
    }

    pub fn whole_bottom_three(&self, count: Option<i64>, identities: usize) -> bool {
        !self.awaiting_count
            && count.is_some_and(|n| {
                (1..=3).contains(&n) && i64::try_from(identities).is_ok_and(|seen| seen <= n)
            })
    }
}

/// 我方手牌「获得」标记。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct HandGained {
    pub card_id: String,
    pub foreign: bool,
}

/// 持有期施放的法术。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct HeldSpellCasts {
    pub card_id: String,
    pub spells: Vec<String>,
    pub(crate) pending: Vec<HeldSpellCast>,
    pub(crate) incomplete: bool,
}

pub(crate) const MAX_PENDING_CASTS: usize = 400;

/// A pending PLAY belongs to the hand occurrence that observed it. Keeping it
/// here prevents a returned/replaced oracle from inheriting an earlier cast.
#[derive(Debug, PartialEq)]
pub(crate) struct HeldSpellCast {
    pub card_id: String,
    pub observation: PlayTargetObservation,
}

impl Clone for HeldSpellCast {
    fn clone(&self) -> Self {
        Self {
            card_id: self.card_id.clone(),
            observation: self.observation.detached(),
        }
    }
}

impl HeldSpellCasts {
    pub(crate) fn settle(&mut self, cap: Option<usize>) {
        // Preserve cast order even when a nested PLAY finishes before its parent.
        while let Some(play) = self.pending.first() {
            match play.observation.resolution() {
                PlayResolution::Pending => break,
                // Whether it succeeded is never known, and later casts cannot be
                // ordered after an unknown one.
                PlayResolution::Abandoned => {
                    self.pending.clear();
                    self.incomplete = true;
                }
                PlayResolution::Sealed { countered, .. } => {
                    let play = self.pending.remove(0);
                    if !countered && !cap.is_some_and(|c| self.spells.len() >= c) {
                        self.spells.push(play.card_id);
                    }
                }
            }
        }
        if cap.is_some_and(|c| self.spells.len() >= c) {
            self.pending.clear();
            self.incomplete = false;
        }
    }

    pub(crate) fn history_known(&self) -> bool {
        !self.incomplete && self.pending.is_empty()
    }
}

/// Successful-spell effects wait for the owning PLAY to finish. Everything
/// needed for accounting is captured at the accepted hand exit, not re-read
/// from an entity that may have changed cost, owner or identity by BLOCK_END.
#[derive(Debug)]
pub(crate) struct PendingSpellCast {
    pub card_id: String,
    pub mine: bool,
    pub turn: i64,
    pub mana: Option<i64>,
    pub school: Option<String>,
    pub observation: PlayTargetObservation,
}

impl Clone for PendingSpellCast {
    fn clone(&self) -> Self {
        Self {
            card_id: self.card_id.clone(),
            mine: self.mine,
            turn: self.turn,
            mana: self.mana,
            school: self.school.clone(),
            observation: self.observation.detached(),
        }
    }
}

/// A rune-bearing play can still be countered after its hand exit is logged.
#[derive(Debug)]
pub(super) struct PendingUldirPlay {
    pub actor: i64,
    pub targets: Vec<i64>,
    pub runes: Option<crate::cards_db::RuneCost>,
    pub turn: i64,
    pub observation: PlayTargetObservation,
}

impl Clone for PendingUldirPlay {
    fn clone(&self) -> Self {
        Self {
            actor: self.actor,
            targets: self.targets.clone(),
            runes: self.runes,
            turn: self.turn,
            observation: self.observation.detached(),
        }
    }
}

/// 入手回合。
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct HandEnterTurn {
    pub turn: i64,
    pub from_mulligan: bool,
}

/// 隐藏离库挂账。
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct PendingDeckExit {
    pub mine: bool,
}

/// 对手衍生/召唤计数及已公开的原地变形。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct OppSummonedRec {
    pub count: i64,
    pub transformed_count: i64,
    pub creator_card_id: Option<String>,
}

/// 场上随从登记。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MinionInPlay {
    pub controller: i64,
    pub card_id: String,
    pub seq: i64,
    pub(crate) hand_play_turn: Option<i64>,
}

/// 重连快照重放期间「断线前」在场 / 在手的基线（Rust 新增）。
///
/// 重连快照把整局状态以 `CREATED→<当前区>`（`synthesized_snapshot`）重放一遍。断线期间离场的
/// 实体只会以 `CREATED→GRAVEYARD` 之类出现（或根本不出现），收不到任何 `from:'PLAY'` /
/// `from:'SECRET'` 的事件——在场集合若原样保留，它们就成了幽灵。所以：
///
/// * **客户端内重连**：重放开始前把在场随从 / 对手奥秘（连同自动排除集）/ 持续物 / 我方奥秘与
///   手牌整体移进这里（`Tracker::begin_reconnect_board_replay`），重放命中即还原（保留场序、排除集、
///   持续物状态），未命中的不再回到在场集合；原在场、重放成 `CREATED→GRAVEYARD` 的随从 / 武器按
///   「断线期间阵亡」补记墓地与阵亡数；
/// * **离场后重连 / 崩溃重连**：会话已清空，只有快照 history 组带回来的对手奥秘排除集
///   与我方手牌基线落在这里，命中口径同上。
///
/// 第一条非快照的区移动到达即收尾（未命中的整体丢弃），见 `Tracker::apply_reconnect_replay`。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ReconnectBoardReplay {
    /// 断线前在场的随从（实体 → 登记，含场序 `seq`）。
    pub minions: IndexMap<i64, MinionInPlay>,
    /// 断线前在场的对手奥秘 → 已累积的自动排除集（`active_secrets` 的值）。
    pub secrets: IndexMap<i64, IndexSet<String>>,
    /// 断线前对手从手牌打出的暗置奥秘（`hidden_secret_plays`）。
    pub(super) hidden_secret_plays: IndexMap<i64, NonZeroI64>,
    /// 对手奥秘的来源（`secret_creators`）。
    pub secret_creators: IndexMap<i64, String>,
    pub(super) secret_hand_origins: IndexMap<i64, SecretHandOrigin>,
    /// 身份已知的对手奥秘（`opp_known_secrets`）。
    pub opp_known_secrets: IndexMap<i64, String>,
    /// 奥秘职业（`secret_classes`；重放的奥秘入区标签会再报一次，这里只防标签缺席）。
    pub secret_classes: IndexMap<i64, String>,
    /// 锁定中的奥秘（`secret_locked`，同上）。
    pub secret_locked: IndexSet<i64>,
    /// 我方在场奥秘（`my_secret_cards`）。
    pub my_secret_cards: IndexMap<i64, String>,
    /// 断线前在场的持续物（武器 / 地标在 PLAY，任务在 SECRET）。
    pub effects: IndexMap<i64, EffectEntry>,
    pub(super) void_cards: IndexMap<i64, VoidCard>,
    /// 断线时我方手牌的实体与已知身份（隐藏快照不抹去已有身份）。重放里在手、却不在这里、没有创建者、也没扣过牌库账的，是断线期间
    /// 从牌库抽到的——补扣卡组条目。`None` = 没有可信基线（战棋、卡组组没恢复、没有快照），不补扣。
    pub hand_baseline: Option<IndexMap<i64, String>>,
}

impl ReconnectBoardReplay {
    /// 没有进行中的重放（常态）。
    #[must_use]
    pub fn is_idle(&self) -> bool {
        self.hand_baseline.is_none()
            && self.minions.is_empty()
            && self.secrets.is_empty()
            && self.hidden_secret_plays.is_empty()
            && self.secret_creators.is_empty()
            && self.secret_hand_origins.is_empty()
            && self.opp_known_secrets.is_empty()
            && self.secret_classes.is_empty()
            && self.secret_locked.is_empty()
            && self.my_secret_cards.is_empty()
            && self.effects.is_empty()
            && self.void_cards.is_empty()
    }
}

/// A deck entity moved to the Void by an observed Irida battlecry.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct VoidCard {
    pub controller: i64,
    pub card_id: String,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct GodfreyQueue {
    pub controller: i64,
    pub count: i64,
    pub known_cards: Vec<(i64, String)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum HandPayment {
    Health,
    Unknown,
}

/// 构筑英雄血甲。
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct HeroVitals {
    pub health: Option<i64>,
    pub damage: i64,
    pub armor: i64,
    /// HEALTH/DAMAGE alone must not imply an observed zero ARMOR for card pools.
    pub armor_known: bool,
}

/// 任务进度缓存。
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct QuestTagCache {
    pub progress: Option<i64>,
    pub total: Option<i64>,
}

/// 一次延迟落账的奥秘排除。
#[derive(Debug, PartialEq, Default)]
pub struct PendingSecretElim {
    pub ids: Vec<String>,
    pub targets: Vec<i64>,
    pub require_in_play_entity_id: Option<i64>,
    pub(crate) play: Option<PlayTargetObservation>,
    /// 打出这次移动所在的最内层块。块序号单调递增：奥秘触发的根块序号比它大，说明打出所在的
    /// 根动作已经结束；不大于它则仍在同一根动作里。`None` = 不知道，任何对手奥秘触发都作废。
    pub(crate) play_block_seq: Option<i64>,
    /// 只在这次打出封口时的目标是随从才落账（扰咒术）。
    pub(crate) require_minion_target: bool,
    pub(crate) card_play_ordinal: Option<i64>,
    pub(crate) avenge_survivor: Option<(i64, i64)>,
    pub(crate) pressure_plate_targets: Vec<(i64, i64)>,
    pub(crate) action: Option<SecretAction>,
    pub(crate) attack_resolution: Option<SecretAction>,
}

impl Clone for PendingSecretElim {
    fn clone(&self) -> Self {
        Self {
            ids: self.ids.clone(),
            targets: self.targets.clone(),
            require_in_play_entity_id: self.require_in_play_entity_id,
            play: self.play.as_ref().map(PlayTargetObservation::detached),
            play_block_seq: self.play_block_seq,
            require_minion_target: self.require_minion_target,
            card_play_ordinal: self.card_play_ordinal,
            avenge_survivor: self.avenge_survivor,
            pressure_plate_targets: self.pressure_plate_targets.clone(),
            action: self.action.as_ref().map(SecretAction::detached),
            attack_resolution: self.attack_resolution.as_ref().map(SecretAction::detached),
        }
    }
}

impl PendingSecretElim {
    pub(super) fn root_seq(&self) -> Option<i64> {
        self.action
            .as_ref()
            .map(|action| action.seq)
            .or(self.play_block_seq)
    }
}

/// Turn-local public count and the number of successful plays that precede the
/// most recently observed PLAY. The last outcome is resolved at the next count.
#[derive(Debug, Default, PartialEq)]
pub(super) struct CardPlayTurn {
    turn: i64,
    observed: i64,
    successful: i64,
    incomplete: bool,
    last: Option<PlayTargetObservation>,
}

impl Clone for CardPlayTurn {
    fn clone(&self) -> Self {
        Self {
            turn: self.turn,
            observed: self.observed,
            successful: self.successful,
            incomplete: self.incomplete,
            last: self.last.as_ref().map(PlayTargetObservation::detached),
        }
    }
}

impl CardPlayTurn {
    pub(super) fn observe(
        &mut self,
        turn: i64,
        count: i64,
        resolution: &PlayTargetObservation,
    ) -> Option<i64> {
        if self.turn != turn {
            *self = Self {
                turn,
                ..Self::default()
            };
        }
        if count != self.observed.saturating_add(1) {
            self.incomplete = true;
        }
        if self.incomplete {
            return None;
        }
        if let Some(last) = self.last.take() {
            match last.resolution() {
                PlayResolution::Sealed {
                    countered: false, ..
                } => self.successful += 1,
                PlayResolution::Sealed {
                    countered: true, ..
                } => {}
                PlayResolution::Pending | PlayResolution::Abandoned => {
                    self.incomplete = true;
                    return None;
                }
            }
        }
        self.observed = count;
        self.last = Some(resolution.clone());
        Some(self.successful + 1)
    }
}

/// 本回合进墓地的一条登记（回溯回滚时撤销墓地条目与阵亡计数）。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TurnGraved {
    /// 进的是我方墓地。
    pub mine: bool,
    /// 墓地表的键（`${cardId}\0${kind}`）。
    pub key: String,
    /// Exact record to undo, even if another copy died after this entity.
    pub death_seq: Option<i64>,
    /// 这次进墓地计过一次随从阵亡（PLAY→GRAVEYARD 的随从）。
    pub minion_died: bool,
}

/// 双方手牌 / 牌库计数。
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Counts {
    pub hand: PerSide<i64>,

    pub hand_known: PerSide<bool>,

    pub deck: PerSide<i64>,

    pub deck_known: PerSide<bool>,
}

/// 对局元信息。
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct GameMeta {
    pub build_number: Option<i64>,
    pub game_type: Option<String>,
    pub format_type: Option<String>,
    pub scenario_id: Option<i64>,
}

/// 场上随从的布尔战斗关键词。
///
/// 用定长结构体而不是集合：`board_vm_from` 按固定字段序逐个写 VM，**迭代序不外泄**，
/// 所以不必 `IndexSet`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct BoardFlags {
    pub taunt: bool,
    pub divine_shield: bool,
    pub poisonous: bool,
    pub reborn: bool,
    pub windfury: bool,
    pub stealth: bool,
    pub frozen: bool,
    pub dormant: bool,
    pub lifesteal: bool,
    pub silenced: bool,
    pub immune: bool,
    pub cant_attack: bool,
}

impl BoardFlags {
    /// 日志标签 → 布尔关键词（同义标签映到同一关键词）。
    /// 返回字段写入器；tag 不在表内返回 `None`。
    fn field_mut(&mut self, tag: &str) -> Option<&mut bool> {
        Some(match tag {
            "TAUNT" => &mut self.taunt,
            "DIVINE_SHIELD" => &mut self.divine_shield,
            "POISONOUS" | "VENOMOUS" => &mut self.poisonous,
            "REBORN" => &mut self.reborn,
            "WINDFURY" | "MEGA_WINDFURY" => &mut self.windfury,
            "STEALTH" => &mut self.stealth,
            "FROZEN" => &mut self.frozen,
            "DORMANT" => &mut self.dormant,
            "LIFESTEAL" => &mut self.lifesteal,
            "SILENCED" => &mut self.silenced,
            "IMMUNE" => &mut self.immune,
            "CANT_ATTACK" => &mut self.cant_attack,
            _ => return None,
        })
    }

    /// 该标签是否在 `field_mut` 的对照表内。
    #[must_use]
    pub fn known_tag(tag: &str) -> bool {
        Self::default().field_mut(tag).is_some()
    }

    /// 置位 / 清位；tag 不在表内时什么都不做并返回 `false`。
    pub fn set_tag(&mut self, tag: &str, on: bool) -> bool {
        match self.field_mut(tag) {
            Some(slot) => {
                *slot = on;
                true
            }
            None => false,
        }
    }
}

/// 单个场上随从的战斗状态。
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct BoardEntityState {
    /// ATK 标签的控制者（怒风等按边计数要它）。
    pub controller: Option<i64>,
    pub atk: Option<i64>,
    pub health: Option<i64>,
    pub damage: Option<i64>,
    /// Colossus of the Cold's spell mana still required, read from this face in play.
    pub colossus_thaw_mana: Option<i64>,
    pub flags: BoardFlags,
}

/// `card-support-questions.md` Q8：带 `IS_NIGHTMARE_BONUS` 的实体（瓦洛的黑暗之赐）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NightmareBonus {
    pub controller: i64,
    pub card_id: String,
    pub card_type: String,
    pub zone: String,
}

/// `card-support-questions.md` Q8：一艘本局发射过的星舰，以及发射当时挂着的部件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StarshipLaunch {
    pub controller: i64,
    pub starship_id: String,
    pub pieces: Vec<String>,
    /// 发射当时有部件的卡号未知（没进 `pieces`）：这条记录的清单不完整，候选池整块不出，不列只有一半的清单。
    pub has_unknown_piece: bool,
}

/// 某个发起实体名下的一批卡号——黑角 `CATA_720`
/// 烧掉的牌、宝石囤积者 `CATA_897` 弃掉的牌、遗宝挖掘工 `TLC_109` 从牌库顶消灭的牌。
/// `controller` 是发起实体当时的控制者（悬停按方取）；身份没揭示的记空串，候选时只计数不列出。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ActorCards {
    pub controller: i64,
    pub cards: Vec<String>,
}

/// 一次动物伙伴升级的生效（`card-support-questions.md` Q17 第 5b 批）：`SUB_SPELL_END` 的
/// `CATAFX_TamePet_Reveal_Super` / `CATAFX_TamePet_Reveal_Fadeout_Super`，来源卡是驯服宠物 / 迁徙的雷象 / 自由漫步。
/// `entity_id` 是来源卡实体（Firestone `animalCompanionBufferEntityId`：它的 `HIDDEN_SCRIPT_DATA_4/5/6` 是换出的
/// 三只野兽），`card_id` 是来源卡号（加价取它 `genPool` 规则的 `relativeCost.offset`：自由漫步 +2、其余 +1，
/// `Tracker::animal_companion_target_cost`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompanionUpgrade {
    pub controller: i64,
    pub entity_id: i64,
    pub card_id: String,
}

/// 取（必要时新建）某实体的场面状态。
pub fn board_entity_state(
    board: &mut IndexMap<i64, BoardEntityState>,
    entity_id: i64,
) -> &mut BoardEntityState {
    board.entry(entity_id).or_default()
}

#[derive(Debug, Clone)]
pub(super) enum OpeningCopyFace {
    Hidden,
    ChangedBeforeReveal,
    Known(String),
}

impl OpeningCopyFace {
    pub(super) fn known(&self) -> Option<&str> {
        match self {
            Self::Known(id) => Some(id),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(super) struct OldGodCostRead {
    pub controller: i64,
    pub cost: i64,
    pub reduction: i64,
}

/// 同一局重连时直接恢复的状态；活动实体集合和按牌组匹配的账另行保存。
#[derive(Debug, Clone, Default)]
pub struct SessionHistory {
    pub(super) kazakus_trials: IndexMap<i64, super::kazakus_trials::TrialObservation>,
    /// Weapon entity → controller and spell publicly resolved by that specific hammer.
    pub(super) archaedas_hammer_spells: IndexMap<i64, (i64, String)>,
    /// A later treasure cycle may start again at tier zero. The battlecry threshold stays met.
    pub(super) excavated_twice: IndexSet<i64>,
    pub(crate) origin_history: super::origin::OriginHistory,
    pub(super) beatrix_batches: IndexMap<i64, super::beatrix::BeatrixBatch>,
    pub(super) repackaged_boxes: IndexMap<i64, super::repackage::PackedBox>,
    pub(super) released_repackaged_minions: IndexMap<i64, String>,
    pub(super) mugzee_opening_powers: IndexMap<(i64, i64), IndexMap<i64, String>>,
    pub(super) opp_beatrix_selection: Option<i64>,
    /// (Controller, source entity) → deck entries and their confirmed public faces.
    pub(super) hogger_copies: IndexMap<(i64, i64), IndexMap<i64, OpeningCopyFace>>,
    /// `play_timeline` 已丢过最早的记录。
    pub play_timeline_truncated: bool,
    pub opp_premium: IndexMap<String, i64>,
    pub(super) opp_last_play: IndexMap<String, OppPlay>,
    /// Generation facts can arrive before the source's delayed PLAY event.
    pub(super) opp_play_pools: IndexMap<(i64, NonZeroI64), PlayedPoolEvidence>,
    pub(super) demonic_finale_targets: IndexSet<(i64, i64)>,
    pub(super) opp_footsteps_choices: IndexMap<(i64, NonZeroI64), Vec<FootstepsChoice>>,
    pub(super) my_amalgam_plays: IndexMap<i64, AmalgamPlay>,
    /// Only used after the product becomes public; a hidden draw can stay an ordinary draw.
    pub(super) opp_dark_gift_births: IndexMap<i64, DarkGiftHandBirth>,
    pub(super) opp_deck_generation_births: IndexMap<i64, DeckGenerationBirth>,
    pub(super) opp_drawn_spell_copies: IndexMap<i64, DrawnSpellCopy>,
    pub(super) opp_shuffled_spell_casts: IndexMap<(i64, NonZeroI64), IndexMap<i64, DrawnSpellCopy>>,
    pub(super) received_trigger_gifts: IndexMap<i64, TriggerGift>,
    pub(super) opp_play_products: IndexMap<(i64, NonZeroI64), PlayProducts>,
    pub(super) hand_discoveries: IndexMap<(i64, NonZeroI64), HandDiscoveryHistory>,
    /// Discovery resolutions per physical play and resulting hand entity.
    pub(super) pillar_hands: IndexMap<(i64, NonZeroI64), IndexMap<[i64; 2], [String; 2]>>,
    pub(super) shaladrassil_dreams: IndexMap<i64, ShaladrassilDream>,
    pub(super) opp_shuffle_choices: IndexMap<(i64, NonZeroI64), IndexMap<i64, ShuffleOutcome>>,
    pub(super) relic_casts: IndexMap<(i64, NonZeroI64), ResolvedRelic>,
    pub(super) relic_improvements: IndexMap<i64, i64>,
    pub(super) opp_later_summons: IndexMap<(i64, NonZeroI64), LaterSummons>,
    /// Controller and exact face → greatest count observed in any one Spore resolution.
    pub(super) replicating_spore_summons: IndexMap<i64, IndexMap<String, usize>>,
    /// Completed C'Thun effects keyed by their exact source entity and trigger.
    pub(super) cthun_triggers: IndexMap<(i64, NonZeroI64), CthunTriggerReceipt>,
    pub(super) imp_formants: IndexMap<i64, ImpFormantHistory>,
    pub(super) ectoplasm_births: IndexMap<i64, crate::events::EctoplasmBirth>,
    pub(super) informant_outcomes: IndexMap<i64, (i64, String)>,
    /// Public assembly components offered to each player, by source card.
    pub(super) observed_assemble_donors: IndexMap<(i64, String), IndexSet<String>>,
    pub opp_summoned: IndexMap<String, OppSummonedRec>,
    /// 牌库序号可先于身份到达，单独保存，避免混用手牌 / 场上站位。
    pub deck_positions: IndexMap<i64, (i64, i64)>,
    pub(super) deck_ends: PerSide<DeckEnds>,
    /// 对手导入的卡组：条目与 `cardId → dbf` 记忆化表同在
    /// [`DeckIndex`] 一处，条目变了缓存随之清空；是否已导入看 `opp_deck_imported`。
    pub opp_deck: DeckIndex,
    pub opp_deck_imported: bool,
    pub mulligan_count: i64,
    pub opening_coin_play: Option<hm_contract::types::CoinPlay>,
    /// 独立备牌区候选实体 → (主人 dbf, 候选 dbf)。只在实际离开 SETASIDE 时消费。
    pub sideboard_offers: IndexMap<i64, (i64, i64)>,
    /// 已取出的备牌实体与所属备牌区；普通同名牌、回手重打均不重复扣减。
    pub sideboard_taken: IndexMap<i64, (i64, i64)>,
    pub opp_deck_origin: IndexMap<i64, String>,
    /// 尚在手牌 / 奥秘区的公开抽牌来源，换牌、重新入库时失效。
    pub entity_drawers: IndexMap<i64, String>,
    pub(super) void_cards: IndexMap<i64, VoidCard>,
    pub opp_deck_debited: IndexSet<i64>,
    /// 从我方牌库抽到、卡库查不到、而卡组里还有未解析新卡的实体 → cardId。
    /// 这些牌暂不扣卡组也不标「获得」，卡库更新后由 `refresh_names` 重算。
    pub my_unresolved_draws: IndexMap<i64, String>,
    pub opp_deck_generated: IndexSet<i64>,
    /// 牌库中身份已知的牌，按实体 id 索引。
    pub deck_known: PerSide<IndexMap<i64, DeckKnownEntry>>,
    /// 已结算的上古之神的低语累计减费，断线前的结算仍有效。
    pub(super) old_god_cost_reduction: PerSide<i64>,
    /// 每次合法费用观测已折入的低语减费，按实体和控制方核对。
    pub(super) old_god_cost_reads: IndexMap<i64, OldGodCostRead>,
    pub secret_manual_excluded: IndexSet<String>,
    /// 我方手牌被对手偷走 —— 标的是**对手手里**那张（`OppHandCardVM.stolen`）。
    pub stolen_hand: IndexSet<i64>,
    pub opp_hand_buffs: IndexMap<i64, IndexMap<i64, String>>,
    pub my_hand_enter_turn: IndexMap<i64, HandEnterTurn>,

    pub dragons_played: PerSide<i64>,

    pub class_played: PerSide<i64>,
    /// 本局英雄攻击次数。
    pub hero_attacks: PerSide<i64>,
    /// 本局友方角色（英雄与随从）的攻击次数，每个攻击块一次（穆拉丁的奋战，`card-support-questions.md` Q17）。
    pub friendly_attacks: PerSide<i64>,
    /// 本局在己方回合内英雄受到的伤害合计。
    pub damage_on_turn: PerSide<i64>,
    /// 本局洗入牌库的次数（同一块洗进同一副牌库只算一次）。
    pub shuffled: PerSide<i64>,
    /// 本局地标使用次数。
    pub locations_used: PerSide<i64>,
    /// 本局我方发现次数。
    pub my_discovers: i64,
    /// 已完成回合中连续打出元素的回合数。
    pub elemental_streak: PerSide<i64>,
    /// 本局进场随从按种族/衍生物计数。
    pub dragons_summoned: PerSide<i64>,

    pub pirates_summoned: PerSide<i64>,
    /// 本局进场的野兽数，含召唤（`card-support-questions.md` Q17）。
    pub beasts_summoned: PerSide<i64>,

    pub treants: PerSide<i64>,

    pub earthen_golems: PerSide<i64>,
    /// 卡戈尔使用岗哨召唤总数，复活 / 效果召唤也算。
    pub watch_posts_summoned: PerSide<i64>,
    /// 本局打出法术实际花费法力合计。
    pub spell_mana: PerSide<i64>,
    /// 亡语随从召唤次数（恩佐斯）与实际随从耗蓝（亚煞极）。
    pub deathrattle_summons: PerSide<i64>,

    pub minion_mana: PerSide<i64>,
    /// 本局打出的非起始卡组牌。
    pub not_in_deck_played: PerSide<i64>,
    /// 本局以恰好 2 费打出的牌数（HDT `CardsPlayedFor2ManaCounter`，`card-support-questions.md` Q17）：打出者自己
    /// PLAY 块里的入场带的实付（`ZoneBlockCtx::play_payment`）恰为 2 就记一张，任何牌型、被反制的都算，
    /// 英雄技能块里没有它自己的区移动所以天然不算。
    pub two_mana: PerSide<i64>,
    /// 我方手牌实体的创建者卡牌 id。
    pub my_hand_creator: IndexMap<i64, String>,
    /// 未来的时光流汇（`TIME_436t2`）：地标实体 → `(召唤所在块的序号, 随从卡号)`，即这座
    /// 地标**本次使用**（同一个块）召唤到场的随从。两边都记；每次召唤覆盖，随从离场不清——复制进手时只有块序号
    /// 相同的记录才能绑（`Tracker::note_conflux_future_zone`），旧块的记录绑不到后面的复制。不在任何块里的召唤
    ///（重连快照重放）不记。
    pub conflux_latest_summon: IndexMap<i64, (i64, String)>,
    /// 未来的时光流汇复制进手时绑定的身份：手牌实体 → 同一次使用里同一地标实体刚召唤的那只的卡号。首次写入为准，
    /// 离手 / 变形清掉；重连快照重放的 `CREATED→HAND` 不在块里，不新建绑定，断线前的绑定随 history 组带回。
    /// 对手侧由 `opp_vm` 做成单张候选；我方那张身份本就可见，只留账。
    pub conflux_hand_guess: IndexMap<i64, String>,
    /// 本局已发射的星舰（吉姆·雷诺 / 雷神）。1 → 0 当时挂着的部件一并记下；重连快照要带走。
    pub starships_launched: Vec<StarshipLaunch>,
    /// 黑角 `CATA_720` 实体 → 它的 `SUB_SPELL_END`（DeckBurn）烧掉的双方牌库牌，只在来源卡
    /// 是黑角时记（通用特效别的牌复用不混进来），身份取 `grave_entity_cards` 里烧掉那一刻进墓地的卡号；
    /// 重连快照要带走（快照重放看不到这次特效）。不带实体的汇总在历史有缺口时不出（`block_source.rs`）。
    pub deck_burned_by: IndexMap<i64, ActorCards>,
    /// Public minions consumed at start of game, keyed by original entity.
    pub scythe_consumed: PerSide<IndexMap<i64, String>>,
    /// 宝石囤积者 `CATA_897` 实体 → 它的 POWER 块里从手牌弃掉的牌（亡语回手的
    /// 新牌按它定身份；两个同名囤积者靠实体分开）；重连快照要带走。
    pub discarded_by_entity: IndexMap<i64, ActorCards>,
    /// 遗宝挖掘工 `TLC_109` 实体 → 它的 POWER 块里从牌库消灭的牌（发现池 = 同稀有度）；
    /// 重连快照要带走。
    pub excavator_removed: IndexMap<i64, ActorCards>,
    /// 本局生效过的动物伙伴升级（见 `card-support-questions.md` Q17），同一来源实体只记一次；该侧此后的动物伙伴费用 = 3 + 各次加价
    ///（驯服宠物 / 迁徙的雷象 / 自由漫步的悬停池按它算）。快照重放看不到 `SUB_SPELL_END`，进重连快照的 history 组。
    pub companion_upgrades: Vec<CompanionUpgrade>,
    /// 每局一次账本：只在确定用掉时置位，按打出 / 施放的那一方与同名族记；新局清空，随动作检查点回滚，
    /// 重连时随快照恢复。
    pub(crate) once_per_game: super::once_per_game::OncePerGameLedger,
    /// 玩家 → 奥秘身份 → 实际触发次数。空身份仍计数，不猜候选。
    pub secret_triggers: IndexMap<i64, IndexMap<String, i64>>,

    pub grave: PerSide<IndexMap<String, GraveEntry>>,
    pub death_seq: i64,

    pub minions_died: PerSide<i64>,

    pub spell_schools: PerSide<IndexMap<String, i64>>,

    pub cards_drawn: PerSide<i64>,

    pub think_ms: PerSide<i64>,
    /// 无面谜团（TIME_860）的结算记录，按回合聚合。
    pub faceless_enigma: IndexMap<i64, FacelessEnigmaRec>,
    /// 被反制的已打出牌（cardId → 次数）：`played.mine` / `played.opp` 仍记这次打出（卡确实打出了），
    /// 由它们派生的「本局施放法术」类计数（法术总数 / 神圣 / 奥秘）扣掉这部分。
    pub countered_played: PerSide<IndexMap<String, i64>>,
    /// Accepted spells whose PLAY outcome is not known: still in flight, or abandoned
    /// because the outcome can never be observed (turn ended or parser restarted before
    /// the PLAY closed). They are still played cards, but neither successful casts nor
    /// confirmed countered casts.
    pub(crate) unconfirmed_spells: PerSide<IndexMap<String, i64>>,
    pub(crate) pending_spell_casts: Vec<PendingSpellCast>,
    /// 对手当前手牌各实体的预备减费，由公开 `PREPARE_REVEALED` 正值累加。
    pub opp_prepared: IndexMap<i64, i64>,
    /// 本回合 / 上一回合打出的种族与法术学派（Kindred 的激活条件）。
    pub kindred: PerSide<KindredLog>,
}

/// 构筑对局的当前状态；可直接恢复的整局历史与当前实体、回合状态分别保存。
#[derive(Debug, Clone, Default)]
pub struct ConstructedSession {
    pub history: SessionHistory,
    pub my_player_id: i64,
    /// localPlayer 未解析时暂存的对局事件：满 `MAX_PENDING` 后再进入就丢最旧项，
    /// 解析出 localPlayer 后按原序重放。
    pub pending: VecDeque<crate::events::PowerEvent>,
    pub created: IndexMap<String, i64>,

    pub played: PerSide<IndexMap<String, i64>>,
    /// 各方本局已观察到的身份。对手侧只收公开事实。模式门控不因移区、变形或动作回滚遗忘。
    pub counter_seen: PerSide<IndexSet<String>>,
    pub play_timeline: PlayTimeline,
    pub entity_pos: IndexMap<i64, i64>,

    /// 各侧牌库整体变形或被送进虚空后，逐张剩余不再可信，模型按侧降级。
    pub deck_model_tainted: PerSide<bool>,
    pub opp_hand: IndexMap<i64, OppHandRec>,
    pub my_hand_gained: IndexMap<i64, HandGained>,
    pub my_hand: IndexMap<i64, String>,
    /// Explicit game-client target checks, valid within one decision only.
    pub(super) spell_target_options: IndexMap<(i64, i64), bool>,
    /// Branch entity to its held parent and public face, scoped to the same packet.
    pub(super) spell_target_branches: IndexMap<i64, (i64, String)>,
    /// The local Uluu's last complete hand refresh, keyed by entity and full turn.
    pub(super) uluu_choices: IndexMap<i64, (i64, [String; 2])>,
    /// Cards already out of the visible hand whose PLAY zone is still resolving.
    pub(super) pending_hand_exits: IndexSet<i64>,
    /// Explicit HAND/PLAY keyword values, including removals; cleared when the entity leaves
    /// HAND/PLAY or changes identity. A reconnect snapshot that redefines a known entity
    /// replaces them with its tags and enters [`Self::partial_keywords`]. Only remove entries
    /// through `forget_keywords`.
    pub entity_keywords: IndexMap<i64, IndexMap<String, bool>>,
    /// 由重连快照重新定义的公开实体。快照不打印值为 0 的标签：`entity_keywords` 里预置的 `false`
    /// 只挡住牌面回落，不代表“没有”；能确定的只有之后补发的 `true` 和沉默。与 `entity_keywords`
    /// 的条目同生同灭。
    pub partial_keywords: IndexSet<i64>,
    pub held_spell_casts: IndexMap<i64, HeldSpellCasts>,
    pub reconnect_held_replay: IndexSet<i64>,
    /// 合成重连时对手手牌来源快照。
    pub reconnect_opp_hand_replay: IndexMap<i64, OppHandRec>,
    /// 合成重连时我方手牌「获得」快照。
    pub reconnect_my_hand_gained_replay: IndexMap<i64, HandGained>,
    /// 重连快照重放期间「断线前」在场 / 在手的基线。
    pub reconnect_board_replay: ReconnectBoardReplay,
    /// 本局 localPlayer 由 tracker 弱启发解析。
    pub local_heuristic: bool,
    /// 弱启发结论与解析器随后给出的 localPlayer 不一致。
    pub local_heuristic_conflict: bool,
    /// 最近几次发现会话（choiceId → 会话），供迟到的 EntitiesChosen 归因。
    pub recent_discovers: IndexMap<i64, DiscoverSession>,
    /// The local First Corrupted's closed offer, scoped to the source's current stay in play.
    pub(super) first_corrupted_offers: IndexMap<i64, DiscoverSession>,
    /// Local map offers from this turn, keyed by choice ID. The active player enchant
    /// identifies the selected hand entity after the original prompt has closed.
    pub(super) map_offers: IndexMap<i64, DiscoverSession>,
    pub fizzle_snapshot: Option<Vec<String>>,
    pub last_battlecry_card_id: Option<String>,
    pub pending_deck_exit: IndexMap<i64, PendingDeckExit>,
    pub my_deck_origin: IndexMap<i64, String>,
    pub my_deck_debited: IndexSet<i64>,
    pub my_deck_generated: IndexSet<i64>,
    pub heroes: IndexMap<i64, String>,
    /// 英雄实体自己的 `CLASS` 标签（playerId → 职业名）：`class_of_player` 在卡库查不到
    /// 英雄卡（补丁日 / 新皮肤上架）时退回它。
    pub hero_classes: IndexMap<i64, String>,
    /// Hero replacements used by live generation, separate from the starting class.
    pub(super) current_pool_heroes: IndexMap<i64, (String, Option<String>)>,
    pub(super) active_faction_heroes: IndexMap<i64, &'static str>,
    pub counts: Counts,
    /// 对局态。其中 `game_type` / `format_type` 恒为空：局类型与赛制只记在 `meta`，
    /// 要读就读 `meta` 或 `Tracker::game_vm()`（它把两项从 `meta` 填回）。
    pub game: GameVM,
    pub meta: GameMeta,

    pub name: PerSide<Option<String>>,
    pub match_source_key: Option<String>,
    pub active_secrets: IndexMap<i64, IndexSet<String>>,
    /// Entity to controller for all cards occupying the shared SECRET zone, including hidden cards and objectives.
    pub(super) secret_zone_owners: IndexMap<i64, i64>,
    /// Opponent Secrets actually played from hand, awaiting a public identity.
    pub(super) hidden_secret_plays: IndexMap<i64, NonZeroI64>,
    pub(super) pending_uldir_plays: Vec<PendingUldirPlay>,
    pub secret_creators: IndexMap<i64, String>,
    pub(super) secret_hand_origins: IndexMap<i64, SecretHandOrigin>,
    /// 我方奥秘被偷后身份仍已知：entityId → cardId。
    pub opp_known_secrets: IndexMap<i64, String>,
    pub pending_secret_elims: Vec<PendingSecretElim>,
    pub(super) last_opp_secret_response: Option<(i64, i64)>,
    pub(super) pending_end_mana_secret: Option<(i64, PendingSecretElim)>,

    pub cards_played_this_turn: PerSide<i64>,
    pub(super) my_counted_plays: CardPlayTurn,

    pub cards_drawn_this_turn: PerSide<i64>,

    pub spells_this_turn: PerSide<i64>,

    pub spells_last_turn: PerSide<i64>,

    pub elementals_this_turn: PerSide<i64>,

    pub elementals_last_turn: PerSide<i64>,
    pub overload_owed: IndexMap<i64, i64>,
    pub overload_locked: IndexMap<i64, i64>,
    pub discover: Option<DiscoverSession>,
    pub forged_entities: IndexSet<i64>,
    /// Coin evidence bound to the identity visible when the evidence arrived.
    pub coin_entities: IndexMap<i64, String>,
    pub(super) aya_choices: IndexMap<i64, AyaSourceChoice>,
    pub(super) opp_aya_replacement: Option<AyaCoinTransform>,
    /// Latest displayed creator of a hand entity, separate from CREATOR.
    pub displayed_hand_creators: IndexMap<i64, i64>,
    pub turns_in_hand: IndexMap<i64, i64>,
    /// Active follow-up enchantments in PLAY, with controller and confirmed target for shared player enchants.
    pub followup_discover_enchants: IndexMap<i64, (i64, Option<i64>)>,
    pub ench_parent: IndexMap<i64, i64>,
    pub ench_cards: IndexMap<i64, String>,
    /// Active Silk Stitching enchantment to (host minion, observed spell).
    pub stitched_spells: IndexMap<i64, (i64, String)>,
    /// Active Saddle Up! grants keyed by enchantment, including separate grants on the same minion.
    pub(super) saddle_up_hosts: IndexMap<i64, i64>,
    pub generated_hand_cost_enchants: IndexMap<i64, (i64, i64)>,
    /// 纯净圣母（`BE_036`）给**对手**手牌的费用修正：对手手牌实体 → 累计修正
    /// （负数减费）。对手手牌收不到 `COST` 标签、附魔 `BE_036e2` 对手侧没有卡号，只能按 POWER 块结束时的
    /// `Target=` 与手牌站位推算（目标 −5，左右每隔 1 位少减 1）；多次打出累加，牌离手 / 变身即清。
    /// 我方手牌不记——`entity_cost` 已是减过的真实费用。
    /// 不进重连快照、缺口后重建：带回的值没有读点能读到——重放到对手手里的牌全在
    /// `opp_hand_cost_unknown` 里、读点回 `None`，重放到别的区的条目随区移动清掉；缺口之后由新的圣母块重新累加。
    pub opp_hand_cost_delta: IndexMap<i64, i64>,
    /// Public grants keyed by recipient, then effect. A gift resolved in the deck follows its recipient on draw.
    pub(super) opp_dark_gifts: IndexMap<i64, IndexMap<i64, String>>,
    /// 费用修正**未知**的对手手牌实体：历史有缺口时（客户端内重连、崩溃 / 离场重连、中途接入）
    /// 全量快照以 `CREATED → HAND` 重放到对手手里的牌——缺口期间它可能又被圣母减过、接入前的减费也没看到，
    /// `opp_hand_cost_delta` 对它们读不出可靠值，读点回 `None`；离手 / 变身即清，之后新进手的牌照常累加。
    /// 不进重连快照：正是快照重放本身把它重建出来。
    pub opp_hand_cost_unknown: IndexSet<i64>,
    pub player_names: IndexMap<i64, String>,
    /// 已计过洗入的 `(块序号, 牌库主人)`，用于块内去重。
    pub shuffle_blocks: IndexSet<(i64, i64)>,
    /// 已计过 2 费打出的 `(块序号, 实体)`：同一块里重复观察到的同一张入场不重复计。
    pub two_mana_blocks: IndexSet<(i64, i64)>,
    /// Last counted payment per side, keyed by PlayerID and holding its real payer entity.
    /// Consumed once on cancellation; cleared on reconnect rather than restored.
    pub two_mana_payers: IndexMap<i64, i64>,
    /// Newest observed payment per side, including consumed cancellations.
    /// An older deferred Zone still counts but cannot become the last cancellable payment.
    pub two_mana_payment_order: IndexMap<i64, u64>,
    /// 玩家标签 OVERLOAD_THIS_GAME。
    pub overload_this_game: IndexMap<i64, i64>,
    /// 进过我方牌库的实体的创建者卡牌 id（Rust 新增）：`created` 只按 cardId
    /// 记张数、没有逐张来源，「从对手复制」的证据（CREATOR 是复制对手牌的卡）按实体记在这里。
    /// 首次写入为准、离库不删（实体级属性；还在不在牌库看 `my_deck_debited`）。
    pub my_deck_creator: IndexMap<i64, String>,
    pub corpses: IndexMap<i64, i64>,
    pub corpses_spent: IndexMap<i64, i64>,
    /// 炉石日志 `CURRENT_EXCAVATE_TIER` 原值（0..=3，满档入手后回绕到 0）。
    pub excavate_tier: IndexMap<i64, i64>,
    /// 炉石日志 `MAX_EXCAVATE_TIER` 原值（0 基：2 表示 3 档上限，3 表示 4 档上限；展示刻度见 `highest_reachable_excavate_tier`）。
    pub max_excavate_tier: IndexMap<i64, i64>,
    pub max_resources: IndexMap<i64, i64>,
    pub hero_power_used: IndexMap<i64, i64>,
    pub jade_golem: IndexMap<i64, i64>,
    pub invoke_count: IndexMap<i64, i64>,
    pub cthun_atk_buff: IndexMap<i64, i64>,
    pub cthun_hp_buff: IndexMap<i64, i64>,
    pub cthun_eye: IndexMap<i64, i64>,
    pub cthun_body: IndexMap<i64, i64>,
    pub cthun_maw: IndexMap<i64, i64>,
    pub cthun_heart: IndexMap<i64, i64>,
    pub script_data_num1: IndexMap<i64, i64>,
    /// Live bottle identity and contents. An identified bottle can have an unknown count.
    pub(super) lightbug_bottles: IndexMap<i64, Option<i64>>,
    /// Explicit remaining requirement of a public Y'Shaarj in hand or deck, including zero.
    pub yshaarj_remaining: IndexMap<i64, (i64, i64)>,
    pub script_data_num2: IndexMap<i64, i64>,
    /// 两张表里最近一次 `TAG_SCRIPT_DATA_NUM_1/2` 观测作废（畸形标签值，解析器记 −1）的（实体, 标签序号 1 / 2）：
    /// 作废时插入、同一标签的下一次正常观测或效果离场时移除（按标签分开记：正常的 NUM_2 不能清掉
    /// NUM_1 的作废标记）。效果进度（`effect_progress`）见到在集合里的实体回「不知道」，而不是把删键读成 0。
    /// 两张表本身仍是 `i64`（战棋 `bg/ops.rs` 共用），所以作废标记另记一处。
    pub script_data_invalid: IndexSet<(i64, u8)>,
    /// 深渊诅咒（`card-support-questions.md` Q20，HDT `AbyssalCurseCounter`）：控制者 → 他的诅咒最近一次的伤害值
    /// （`TAG_SCRIPT_DATA_NUM_1`），诅咒离手后不清。值为 `None` = 最近一次观测作废（畸形标签值），
    /// 与「没见过」（无键）不同——读的一侧回「不知道」，直到下一次正常观测。
    pub abyssal_curse_latest: IndexMap<i64, Option<i64>>,
    /// 奥卓克希昂的减费附魔（`CATA_497e`）：实体 → （控制者，`TAG_SCRIPT_DATA_NUM_1`）。每张记的就是那一次减的费，
    /// 死亡之翼减费 = 本侧之和（`card-support-questions.md` Q17）。值为 `None` = 那张的观测作废，
    /// 整侧的和随之「不知道」。
    pub deathwing_discounts: IndexMap<i64, (i64, Option<i64>)>,
    /// 潜入葛拉卡（`TLC_426`）的 `TAG_SCRIPT_DATA_NUM_1`，按控制者记最近一次的值（`card-support-questions.md` Q17）；
    /// `None` = 最近一次观测作废。
    pub golakka_buff: IndexMap<i64, Option<i64>>,
    /// 基尔加丹的传送门（`GDB_145e`）的 `TAG_SCRIPT_DATA_NUM_2`，按控制者记最近一次的值（`card-support-questions.md` Q17）；
    /// `None` = 最近一次观测作废。
    pub kiljaeden_buff: IndexMap<i64, Option<i64>>,
    /// 按附魔进场计的计数器（星界自动机、青玉展品、白银之手新兵增益、魔网减费，`card-support-questions.md` Q17）：
    /// 附魔实体 → （控制者，卡号），同一实体只记一次。
    pub counter_enchants: IndexMap<i64, (i64, String)>,
    /// `card-support-questions.md` Q8：本局出现过 `HAS_BEEN_REBORN=1` 的随从（开局后），实体 → （控制者，卡号）。
    /// 只发正值；变形或进 `SETASIDE` / `REMOVEDFROMGAME` 时清掉，墓地仍算。
    pub has_been_reborn: IndexMap<i64, (i64, String)>,
    /// 带 `IS_NIGHTMARE_BONUS` 的实体（瓦洛）：法术走我方清单，附魔走对手侧 `TAG_SCRIPT_DATA_NUM_6` 还原。
    pub nightmare_bonus: IndexMap<i64, NightmareBonus>,
    /// 实体上的 `TAG_SCRIPT_DATA_NUM_6`，如对手黑暗之赐的原卡与标本罐的内容 dbfId。
    pub script_data_num6: IndexMap<i64, i64>,
    /// 星舰部件 `PARENT_CARD`：子实体 → （父星舰实体，部件卡号）。0 表示脱离。
    pub parent_card: IndexMap<i64, (i64, String)>,
    /// 实体最近一次 `LAUNCHPAD` 值，用来认 1 → 0 的发射。
    pub launchpad: IndexMap<i64, i64>,
    /// `LAUNCHPAD` 变为 1 时的控制者：被偷走之后发射仍算原主人。
    pub launchpad_owner: IndexMap<i64, i64>,
    /// 灵能之力（`SC_755e`）：附魔实体 → （控制者，减几费）；阿塔尼斯给的减 2，其余减 1（`card-support-questions.md` Q17）。
    pub protoss_discounts: IndexMap<i64, (i64, i64)>,
    /// 阿沙隆的完美异变（`TLC_229t14e`）：附魔实体 → （控制者，[`TAG_SCRIPT_DATA_NUM_1`, `TAG_SCRIPT_DATA_NUM_2`]），
    /// 两格各是一次进化的卡牌 dbfId，0 是还没有（`card-support-questions.md` Q17）。
    pub ashalon_adapts: IndexMap<i64, (i64, [i64; 2])>,
    /// 实体上的 `DISPLAY_CARD_ON_MOUSEOVER`（1078），实体 → 关联牌 dbfId。阿扎达斯之锤 `BE_055t`
    /// 要施放的法术、恐怖之卵 `EDR_454t` 要孵化的随从、上层精灵学徒 `TIME_704t` 要施放的法术。不按卡号过滤，查询时
    /// 由卡号分派（`pools.rs`）。随实体走（洗回牌库也在），进 `SETASIDE` / `REMOVEDFROMGAME` 时清；
    /// 不进重连快照（全量实体快照会把标签重放一遍，同 Q8 五个标签）。
    pub linked_dbf: IndexMap<i64, i64>,
    /// 实体上的 `TAG_SCRIPT_DATA_ENT_1`（4），实体 → 另一实体 id：乌索尔的光环 `EDR_259e1` 要重放的那张牌。
    /// 查询时再按实体反查卡号（`Tracker::linked_entity_card_id`，查不到不猜）。记录 / 清除 / 快照口径同 `linked_dbf`。
    pub linked_entity: IndexMap<i64, i64>,
    /// `SETASIDE` 里公开过身份的实体 → 卡号。乌索尔的光环的 `TAG_SCRIPT_DATA_ENT_1` 指向的是一张在 SETASIDE 建好并
    /// 揭示的法术复制（真机日志 `local-logs/Hearthstone_2026_11_01_00_45_46`：`SHOW_ENTITY 196 CardID=BOT_429`
    /// 在 SETASIDE，光环 197 的 ENT_1=196），牌库 / 手牌的已知身份表查不到它。进 SETASIDE 时记（区移动或揭示带卡号）、
    /// 离开 SETASIDE 时清；不进重连快照（全量快照会把 SETASIDE 实体连身份一起重放）。
    pub setaside_identity: IndexMap<i64, String>,
    /// 带 `SHATTERED=1`（4240）的实体。4240 是「碎裂」机制通用的分半标签（真机日志里 `CATAFX_Shatter_*` 把一张牌
    /// 拆成两半时，隐藏的 `FULL_ENTITY` 带它与 `DISPLAYED_CREATOR`），不是时间之沙专属；这里只用来给时间之沙
    /// `TIME_EVENT_999t` 创建的牌做候选门槛——只有带它的才给候选（口径与理由的缺席见
    /// `Tracker::created_candidates_allowed`）。记录 / 清除 / 快照口径同 `linked_dbf`。
    pub shattered: IndexSet<i64>,
    /// 恶念变异体 `CATA_697` 实体 → 它的 POWER 块里进对手手牌、身份未知的复制。
    /// 变异体自己的打出区移动推迟到 PLAY 块尾才到，带着 `play_target_entity` 来定这些复制的身份后清掉；
    /// 只活在一个 PLAY 块里，不进快照。
    pub mutant_copies: IndexMap<i64, Vec<i64>>,
    pub(super) pending_board_copies: IndexMap<i64, PendingBoardCopy>,
    pub(super) fins_copies: IndexMap<i64, FinsCopy>,
    pub(super) cheese_upgrades: IndexMap<i64, CheeseUpgrades>,
    /// All confirmed births, including hidden members that later leave hand.
    pub(super) murozond_members: IndexMap<i64, FabledHandMember>,
    /// Hidden opponent hand products returned to the deck, keyed by child entity.
    /// Only a later public face can complete the original source action.
    pub(super) shuffled_hand_products: IndexMap<i64, (i64, NonZeroI64)>,
    /// 实体上的 `USE_ALTERNATE_CARD_TEXT`（955）：锐目侦察兵 `EDR_950` 在我方手里且为 1 时，
    /// 它的 `TAG_SCRIPT_DATA_NUM_6` 是牌库顶那张牌的 dbfId。0 / 负值删键（0 = 不再知道下一张）。
    /// 不进重连快照：全量实体快照会把实体标签（含定义块收尾补发的这一项）重放一遍，由它重建。
    pub alt_text: IndexMap<i64, i64>,
    pub imbue: IndexMap<i64, i64>,
    pub starship_discount: IndexMap<i64, i64>,
    pub titan_used1: IndexMap<i64, i64>,
    pub titan_used2: IndexMap<i64, i64>,
    pub titan_used3: IndexMap<i64, i64>,
    /// 古神第 4 项技能（`ACTIVATABLE_MINION_ABILITY_USED_4`；1–3 与泰坦共用 `titan_used1..3`）。
    pub titan_used4: IndexMap<i64, i64>,
    pub hero_vitals: IndexMap<i64, HeroVitals>,
    /// 当前写入 `hero_vitals` 的英雄实体；换英雄时整份重置。
    pub hero_entity_id: IndexMap<i64, i64>,
    /// 控制者 → 在场（PLAY 区）的英雄技能实体；换英雄技能 / 换英雄时随区移动更新（`track_hero_power_zone`）。
    /// 它的当前费用在 `entity_cost` 里，月亮的祝福 `EDR_449p` 的上限读它而不是印刷费 2。
    /// 不进重连快照：全量快照以 `CREATED → PLAY` 连 COST 一起重放。
    pub hero_power_entity: IndexMap<i64, i64>,
    /// Current hero power card ID by entity, even before the scenario metadata arrives.
    pub(super) hero_power_cards: IndexMap<i64, String>,
    pub extra_turn_candidate: bool,
    /// 非公平游戏：对手英雄在我方本回合是否受过伤。真正交到我方时从 `Some(false)` 记起；交给对手、
    /// 额外回合边界之后、重连与中途接入所在的回合都是 `None`（不判）。
    pub opp_hero_damaged_on_my_turn: Option<bool>,
    /// 重连 / 中途接入所在的回合号：这一回合有一段没看到，回合边界不得从 `Some(false)` 记起。
    /// `Some(0)` 表示回合号等下一条回合事件给出；下一个回合边界清掉。
    pub unobserved_turn: Option<i64>,
    pub current_player_at_turn: i64,
    pub minions_in_play: IndexMap<i64, MinionInPlay>,
    /// 场面槽位（实体 → 控制者/位置），独立于手牌顺序，包含地标。
    pub board_positions: IndexMap<i64, (i64, i64)>,
    pub unknown_type_in_play: IndexMap<i64, i64>,
    /// 场上随从的战斗状态，按实体聚合。
    pub board: IndexMap<i64, BoardEntityState>,
    pub mana: IndexMap<i64, i64>,
    pub mana_used: IndexMap<i64, i64>,
    pub hand_limits: IndexMap<i64, i64>,
    /// 玩家标签 `TEMP_RESOURCES`（硬币 / 激活后的临时水晶）。
    pub temp_mana: IndexMap<i64, i64>,
    pub hero_atk: IndexMap<i64, i64>,
    pub spell_power: IndexMap<i64, i64>,
    pub temporary_spell_power: IndexMap<i64, i64>,
    /// 玩家标签 `SPELLPOWER_DOUBLE`：法术伤害翻倍的层数。没收到过就是不知道（重连、回溯之后不补 0）。
    pub spell_power_double: IndexMap<i64, i64>,
    /// Positive values actually observed from tag 4288, keyed by CONTROLLER.
    /// Zero is ignored by the reference counter, so absence is not known zero.
    pub leyline_effect_increase: IndexMap<i64, i64>,
    pub weapon_atk: IndexMap<i64, i64>,
    /// 重连快照重新定义、没给 DAMAGE 的武器 / 地标：已消耗的耐久未知，收到 DAMAGE 或实时区移动为止。
    pub effect_damage_unlisted: IndexSet<i64>,
    pub entity_cost: IndexMap<i64, i64>,
    /// Exceptions to the ordinary mana cost of a card in our hand.
    pub(super) my_hand_payment: IndexMap<i64, HandPayment>,
    /// Spell DBF explicitly exposed by a Nagaling entity.
    pub(super) nagaling_spells: IndexMap<i64, i64>,
    /// Client POWERED_UP flags scoped to the entity's current stay in hand.
    pub(super) hand_powered_up: IndexMap<i64, bool>,
    /// Player enchantment → exact card play that created it.
    pub(super) player_generation_effects: IndexMap<i64, PlayerEffectPlay>,
    /// A game tag overrides the generating action for this stay in hand.
    pub(super) hand_temporary: IndexMap<i64, HandTemporary>,
    /// 手牌当前攻击，仅由实体 ATK 标签提供，离手或变形后清除。
    pub hand_attack: IndexMap<i64, i64>,
    /// First observed spell of each school during this entity's current stay in hand.
    pub(super) held_school_spells: IndexMap<i64, Vec<(String, String)>>,
    pub(super) school_holders_at_play: Option<(i64, Vec<i64>)>,
    pub my_secret_cards: IndexMap<i64, String>,
    pub play_seq: i64,
    /// 当前解析会话内的触发块去重；重连时不恢复块序号。
    pub secret_trigger_blocks: IndexSet<i64>,
    /// 事件缓冲丢过事件：本局视图可能不完整（`GameVM.pendingOverflow`）。
    pub pending_overflowed: bool,
    /// 进过墓地的实体 → 进墓地时的卡号（双方）。饥饿古树 `EDR_494e` / 霜之哀伤
    /// `ICC_314t1e` 附魔的 `TAG_SCRIPT_DATA_NUM_1` 指向被吃 / 被杀的随从实体，它们都在墓地，而
    /// `known_card_id_of_entity` 不查墓地，反查走这里。只记日志揭示过的卡号（对手侧不揭示就没有，不猜）。
    /// 新局清空；不进重连快照（重连的全量实体重放会连同卡号再建一遍，与 `ench_parent` 同组）。
    pub grave_entity_cards: IndexMap<i64, String>,
    pub fatigue: IndexMap<i64, i64>,

    pub minions_died_this_turn: PerSide<i64>,
    /// Absolute count reported on the player entity, including deaths before a reconnect.
    pub reported_turn_deaths: IndexMap<i64, i64>,
    pub turn_start_wall: i64,
    pub effects: IndexMap<i64, EffectEntry>,
    pub(super) godfrey_queues: IndexMap<i64, GodfreyQueue>,
    pub quest_tag_cache: IndexMap<i64, QuestTagCache>,
    // ---- 奥秘助手 / 新机制计数器（解析器新转发的实体标签）----
    /// 奥秘实体的职业（`CLASS`，入 SECRET 区时由解析器转发）：entityId → 职业名。
    /// 跨职业奥秘（无面谜团 / Sketchy Stranger / Perjury / Observer）按它取候选池。
    pub secret_classes: IndexMap<i64, String>,
    /// 带 `SECRET_LOCKED` 的奥秘实体（Tight-Lipped Witness 在场时奥秘不会揭示）：
    /// 这期间「没触发」不说明任何事，排除一律不落。
    pub secret_locked: IndexSet<i64>,
    /// 被反制的实体（`COUNTER` = 1）：这次打出不计法术类计数。
    pub countered: IndexSet<i64>,
    /// 兆示层数（`HERALD_COLOSSAL_AMOUNT`，按玩家；0 值不覆盖，同 HDT）。
    pub herald: IndexMap<i64, i64>,
    /// 本局恢复的生命值（`AMOUNT_HEALED_THIS_GAME`，按玩家，`card-support-questions.md` Q17）。
    pub amount_healed: IndexMap<i64, i64>,
    /// Last turn with a live healing counter increase or an explicitly active held Cleric.
    pub(super) last_healing_turn: IndexMap<i64, i64>,
    /// Last turn with observed spell damage, by caster.
    pub(super) last_spell_damage_turn: IndexMap<i64, i64>,
    pub(super) healing_deals_damage: IndexSet<i64>,
    /// 魔网额外触发次数（`LEYLINE_EXTRA_TRIGGER`，按玩家，`card-support-questions.md` Q17）。
    pub leyline_trigger: IndexMap<i64, i64>,
    /// 小行星的额外伤害（`ASTEROID_EXTRA_DAMAGE`，按玩家，`card-support-questions.md` Q17）。
    pub asteroid_damage: IndexMap<i64, i64>,
    /// 召唤动物伙伴的牌多召唤的个数（`EXTRA_ANIMAL_COMPANION`，4629，按玩家；游戏给的权威值，HDT
    /// `ExtraAnimalCompanionCounter` 同源；`card-support-questions.md` Q17）。
    pub extra_animal_companion: IndexMap<i64, i64>,
    /// 克苏恩技能已触发种类（按玩家，位 0–3 对应 `CTHUN_ABILITY1..4_USED`；0 值不清位）。
    pub cthun_abilities: IndexMap<i64, i64>,
    /// 拼装随从的两半 dbf（实体 → [`CRAFTABLE_FIRST_HALF_DBID`, `CRAFTABLE_SECOND_HALF_DBID`]）。
    pub assembled: IndexMap<i64, [i64; 2]>,
    pub(super) elise_location_parts: IndexMap<i64, [i64; 2]>,
    /// 双方本回合打出过的实体，用于回溯重放去重。
    pub turn_played: IndexSet<i64>,
    /// 本回合抽到过的实体（双方；回溯重放去重、回滚撤销）。
    pub turn_drawn: IndexSet<i64>,
    /// 本回合进墓地的实体（回溯回滚撤销）。
    pub turn_graved: IndexMap<i64, TurnGraved>,
    /// 我方调度记录的取数状态机：结算时写进 `MatchRecord.mulligan`。
    pub mulligan_capture: super::mulligan::MulliganCapture,
    /// 本回合各方打出的连击牌数（打出方 playerId → 张数；卡库 `COMBO`，含被反制的，回溯重放不重复计；
    /// 亚基巨怪 `BE_721`）。回合边界清零，不进重连快照。
    pub combo_this_turn: IndexMap<i64, i64>,
    /// 本回合打出过「是不是连击说不准」的牌的玩家（卡库查不到，或补充事实未知且卡面没写连击）：
    /// 这一侧的 `comboThisTurn` 不出数（口径同本局的 `count_played_combo`）。回合边界清零，不进重连快照。
    pub combo_unknown_this_turn: IndexSet<i64>,
    /// 本回合各英雄受到伤害的次数（英雄控制者 playerId → 次数；每条 `Meta=DAMAGE` 受击算一次，含被护甲
    /// 吸收的，0 伤害不算；狡诈的郊狼 `TIME_047` 读对手英雄那份）。回合边界清零，不进重连快照。
    pub hero_hits_this_turn: IndexMap<i64, i64>,
}

/// 无面谜团一次结算：「看 2 个随机奥秘，选一个为自己施放，另一个为对手施放」。
///
/// * 我方打出：`offer` 是我看到的两张（发现事件），`mine` 是我选中的那张 → 对手那个奥秘
///   只能是 `offer − mine`；
/// * 对手打出：没有 `offer`，`mine` 是分给我的那张 → 对手自己的奥秘不会是它（两张不同，HDT 同口径）。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FacelessEnigmaRec {
    pub offer: Vec<String>,
    pub mine: Option<String>,
    pub opp_secrets: Vec<i64>,
}

/// 一侧打出的种族 / 学派，按回合滚动（Kindred：上一回合打出过同种族 / 同学派即激活）。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct KindredLog {
    pub races_this_turn: IndexSet<String>,
    pub schools_this_turn: IndexSet<String>,
    pub races_last_turn: IndexSet<String>,
    pub schools_last_turn: IndexSet<String>,
}

impl KindredLog {
    /// 回合结束：本回合 → 上一回合。
    pub fn roll(&mut self) {
        self.races_last_turn = std::mem::take(&mut self.races_this_turn);
        self.schools_last_turn = std::mem::take(&mut self.schools_this_turn);
    }
}

// ───────────────────────── 战棋会话（已收口） ─────────────────────────
//
// 理由同 [`super::model`] 的战棋模型：战棋会话 `BgSession` 与
// `bgMyPlayMinions` / `bgPoolHeld` / `bgHeroPowerByPid` / `bgQuestRewardEids`
// 四个内联值类型，在迁移时被两个包各翻译了一遍，已统一到战棋包那份
// （[`crate::bg::session`]），本模块只保留再导出；[`super::Tracker`] 仍是
// **唯一**的持有者，每次调用经 [`super::bg_api::BgCtx`] 借给战棋实现。
//
// 两份定义的实质差异只有三处，全部按战棋包为准：
//
// | 字段 | tracker 包 | 战棋包（采用） | 说明 |
// | --- | --- | --- | --- |
// | `bg_seen_races` / `bg_available_races` | `IndexSet<String>` | `BTreeSet<String>` | 进 `BgVM.seenRaces` 时要按码点序排好，直接由容器给出 |
// | 阶段 | 无 | `bg_in_combat` 按 GameEntity `TURN` 奇偶切换 | 不再依赖「我方回合开始 / 结束」，tracker 的 `game.my_turn` 与战棋阶段互不牵连 |
// | `bg_sim_result` / `bg_sim_unsupported_reason` / `bg_sim_unknown_inputs` / `bg_sim_tiers` / `bg_duo_data_ready` / `bg_global_counts`、`BgHeroPower.exhausted` | 有 | 无 | 战斗模拟不移植，这些字段本就没有读点 |
pub use crate::bg::session::{BgHeroPower, BgPlayMinion, BgPoolHold, BgQuestReward, BgSession};

impl ConstructedSession {
    pub(super) fn forget_following_ghosts(&mut self, host: Option<i64>) {
        let cards = &self.ench_cards;
        let parents = &self.ench_parent;
        self.followup_discover_enchants.retain(|id, _| {
            cards.get(id).map(String::as_str) != Some(crate::card_id::FOLLOWING_THE_GHOSTS)
                || host.is_some_and(|host| parents.get(id) != Some(&host))
        });
    }

    pub(super) fn forget_board_grants(&mut self, entity: i64) {
        if !self.saddle_up_hosts.is_empty() {
            self.saddle_up_hosts
                .retain(|enchant, host| *enchant != entity && *host != entity);
        }
        if !self.stitched_spells.is_empty() {
            self.stitched_spells
                .retain(|enchantment, (host, _)| *enchantment != entity && *host != entity);
        }
    }

    /// 实体的关键词是否只有一部分已知（见 [`Self::partial_keywords`]）。
    #[must_use]
    pub fn keywords_unlisted(&self, entity: i64) -> bool {
        self.partial_keywords.contains(&entity)
    }

    pub(super) fn forget_keywords(&mut self, entity: i64) {
        self.entity_keywords.shift_remove(&entity);
        self.partial_keywords.shift_remove(&entity);
    }

    /// Printed abilities are not evidence of an active board/hero effect. A partly known
    /// set gives `None`: listing only the known keywords would read as the whole set.
    pub fn current_keywords(&self, entity: i64) -> Option<Vec<hm_contract::presentation::UiText>> {
        if self.keywords_unlisted(entity) {
            return None;
        }
        let values = self.entity_keywords.get(&entity)?;
        let mut marks = Vec::new();
        crate::markers::apply_keyword_overrides(&mut marks, Some(values));
        Some(crate::markers::keyword_labels(&marks, Some(values)))
    }
}

#[cfg(test)]
mod tests {
    use super::{board_entity_state, BoardFlags, ConstructedSession};
    use indexmap::IndexMap;

    #[test]
    fn empty_session_matches_ts_factory_defaults() {
        let cs = ConstructedSession::default();
        assert_eq!(cs.my_player_id, 0);
        assert!(!cs.game.in_game);
        assert_eq!(cs.game.turn, 0);
        assert!(!cs.game.my_turn);
        assert!((cs.game.my_think_sec - 0.0).abs() < f64::EPSILON);
        assert!(cs.created.is_empty());
        assert!(cs.discover.is_none());
        assert!(cs.fizzle_snapshot.is_none());
    }

    #[test]
    fn board_tag_flags_map_synonyms() {
        let mut f = BoardFlags::default();
        assert!(f.set_tag("VENOMOUS", true));
        assert!(f.poisonous);
        assert!(f.set_tag("MEGA_WINDFURY", true));
        assert!(f.windfury);
        assert!(!f.set_tag("NOT_A_FLAG", true));
        assert!(f.set_tag("VENOMOUS", false));
        assert!(!f.poisonous);
    }

    #[test]
    fn board_entity_state_creates_on_demand() {
        let mut board = IndexMap::new();
        board_entity_state(&mut board, 7).atk = Some(3);
        assert_eq!(board.get(&7).and_then(|s| s.atk), Some(3));
        assert_eq!(board.len(), 1);
        board_entity_state(&mut board, 7).health = Some(4);
        assert_eq!(board.len(), 1);
    }
}
