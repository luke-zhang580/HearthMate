//! 对手手牌的创建者显示、公共创建者候选池与共享生成规则推导。

use crate::cards_db::CardData;
use crate::collate::compare_card_name;
use crate::markers::{dedup_possible_cards, possible_pool_worth_showing, PossibleCardInput};
use crate::rules::gen_pool::GenPoolFilter;
use hm_contract::types::{MatchSide, PossibleCardVM};

use crate::tracker::Tracker;

impl Tracker {
    /// Bind the displayed creator to the spell that produced this replacement.
    pub(in crate::tracker) fn confirmed_savory_deviate_replacement(
        &self,
        card: &crate::tracker::session::OppHandRec,
    ) -> bool {
        let Some(&shown) = self.cs.displayed_hand_creators.get(&card.entity_id) else {
            return false;
        };
        card.creator_pool_actor.as_ref().is_some_and(|actor| {
            actor.displayed_source == Some(shown)
                && actor.displayed_source_card_id.as_deref()
                    == Some(crate::card_id::SAVORY_DEVIATE_DELIGHT)
                && (actor.action.is_some() || actor.confirmed_by_creator)
        })
    }

    /// 界面上显示的创建者：日志里的 CREATOR 是附魔 / 衍生（`deckModel.json` 的 `creatorDisplayParents`，
    /// 如永燃火凤的附魔「永燃」、布洛克斯加的奔逃的恐惧卫士）时换成父卡，其余照原 id；只跳一层，不递归。
    /// 对手手牌 / 召唤物的卡名、卡图锚点按它取（候选见 [`Self::creator_candidates`]）；
    /// 来源账本（`origin.rs`）按原始 CREATOR 判可信与否，不走这里。
    pub(in crate::tracker) fn display_creator(&self, creator: Option<&str>) -> Option<String> {
        creator.map(|id| {
            self.rules
                .creator_display_parent(id)
                .unwrap_or(id)
                .to_owned()
        })
    }

    pub(in crate::tracker) fn public_hand_creator(&self, entity: i64) -> Option<&str> {
        let source = self.cs.displayed_hand_creators.get(&entity)?;
        let hand = self.cs.opp_hand.get(&entity);
        if let Some(actor) = hand.and_then(|card| card.creator_pool_actor.as_ref()) {
            if actor.displayed_source.is_some() && !self.conflicting_displayed_source(entity, actor)
            {
                if let Some(card_id) = actor.displayed_source_card_id.as_deref() {
                    if card_id == crate::card_id::SAVORY_DEVIATE_DELIGHT
                        && hand.is_none_or(|card| !self.confirmed_savory_deviate_replacement(card))
                    {
                        return None;
                    }
                    if card_id == crate::card_id::TRANSMOGRIFIER
                        && hand
                            .and_then(|card| card.visible_card_id())
                            .and_then(|id| self.cards.get_by_alias(id))
                            .is_some_and(|card| {
                                card.card_type
                                    .as_deref()
                                    .is_some_and(|kind| kind != "MINION")
                                    || card
                                        .rarity
                                        .as_deref()
                                        .is_some_and(|rarity| rarity != "LEGENDARY")
                            })
                    {
                        return None;
                    }
                    return Some(card_id);
                }
            } else if actor.action.is_some() {
                // An exact birth action and the later displayed creator disagree.
                // The explicit CREATOR path can still establish an independent source.
                return None;
            }
        }
        self.cs
            .minions_in_play
            .get(source)
            .map(|c| c.card_id.as_str())
            .or_else(|| self.cs.effects.get(source).map(|c| c.card_id.as_str()))
            .or_else(|| self.cs.grave_entity_cards.get(source).map(String::as_str))
            .filter(|id| !id.is_empty())
            // Transforms require the displayed creator to match the hand's recorded action.
            .filter(|&id| {
                !matches!(
                    id,
                    crate::card_id::TRANSMOGRIFIER
                        | crate::card_id::SAVORY_DEVIATE_DELIGHT
                        | crate::card_id::CHALK_ARTIST
                )
            })
    }

    pub(in crate::tracker) fn confirmed_hand_copy_pool<'a>(
        &self,
        card: &'a crate::tracker::session::OppHandRec,
    ) -> Option<&'a crate::tracker::session::HandCopyPool> {
        if card.visible_card_id().is_some() {
            return None;
        }
        self.confirmed_hand_copy_origin(card)
    }

    pub(in crate::tracker) fn confirmed_hand_copy_origin<'a>(
        &self,
        card: &'a crate::tracker::session::OppHandRec,
    ) -> Option<&'a crate::tracker::session::HandCopyPool> {
        let pool = card.hand_copy_pool.as_ref()?;
        (self.cs.displayed_hand_creators.get(&card.entity_id) == Some(&pool.source_entity)
            && card
                .creator_card_id
                .as_deref()
                .is_none_or(|id| crate::card_id::strip_set_prefix(id) == crate::card_id::DEJA_VU))
        .then_some(pool)
    }

    pub(in crate::tracker) fn confirmed_moon_blessing<'a>(
        &self,
        card: &'a crate::tracker::session::OppHandRec,
    ) -> Option<(
        &'a crate::tracker::session::CreatorPoolActor,
        crate::tracker::session::MoonBlessingBirth,
    )> {
        let actor = card.creator_pool_actor.as_ref()?;
        let birth = actor.moon_blessing?;
        (card.visible_card_id().is_none()
            && self.cs.displayed_hand_creators.get(&card.entity_id) == Some(&birth.source_entity)
            && card
                .creator_card_id
                .as_deref()
                .is_none_or(|id| id == crate::card_id::MOON_BLESSING))
        .then_some((actor, birth))
    }

    pub(in crate::tracker) fn confirmed_public_hand_birth<'a>(
        &self,
        card: &'a crate::tracker::session::OppHandRec,
    ) -> Option<(
        &'a crate::tracker::session::CreatorPoolActor,
        &'a str,
        crate::tracker::session::PublicHandBirth,
    )> {
        let actor = card.creator_pool_actor.as_ref()?;
        let birth = actor.public_hand_birth?;
        let source = actor.displayed_source?;
        let id = actor.displayed_source_card_id.as_deref()?;
        let sized_copy = matches!(
            birth.effect,
            crate::card_id::PublicHandEffect::SizedCopy { .. }
        );
        if (crate::card_id::fixed_play_hand_card(id).is_some()
            || crate::card_id::fixed_trigger_hand_card(id).is_some()
            || crate::card_id::strip_set_prefix(id) == crate::card_id::MUROZOND
            || sized_copy
            || matches!(
                birth.effect,
                crate::card_id::PublicHandEffect::Gallywix { .. }
                    | crate::card_id::PublicHandEffect::DefeatedMinionCopy
                    | crate::card_id::PublicHandEffect::FixedDiscount(_)
                    | crate::card_id::PublicHandEffect::JadeGuardians { .. }
                    | crate::card_id::PublicHandEffect::RepeatableSpell
                    | crate::card_id::PublicHandEffect::FranticForgerSpell { .. }
                    | crate::card_id::PublicHandEffect::Assembly { .. }
            ))
            && self
                .cs
                .displayed_hand_creators
                .get(&card.entity_id)
                .is_some_and(|observed| *observed != source)
        {
            return None;
        }
        ((sized_copy
            || actor.confirmed_by_creator
            || self.cs.displayed_hand_creators.get(&card.entity_id) == Some(&source))
            && card.creator_card_id.as_deref().is_none_or(|raw| raw == id))
        .then_some((actor, id, birth))
    }

    pub(in crate::tracker) fn projected_opp_hand_card_id<'a>(
        &'a self,
        card: &'a crate::tracker::session::OppHandRec,
    ) -> Option<&'a str> {
        // A previously recovered or chosen face only identifies the card before
        // it shifted. A face explicitly revealed for this entity still wins.
        if card.card_id.as_deref().is_none_or(str::is_empty)
            && self.hand_shifting_effect(card.entity_id).is_some()
        {
            return None;
        }
        card.visible_card_id().or_else(|| {
            if card.identified_by_bwonsamdi_boon {
                return Some(crate::card_id::BWONSAMDI);
            }
            // A public COIN_CARD tag can carry the skin before the delayed PLAY reveal.
            if let Some(id) = self
                .cs
                .coin_entities
                .get(&card.entity_id)
                .filter(|id| crate::card_id::is_the_coin(id))
            {
                return Some(id.as_str());
            }
            if let Some(id) = self.beatrix_hand_face(card.entity_id) {
                return Some(id);
            }
            if let Some(id) = self.repackaged_hand_face(card.entity_id) {
                return Some(id);
            }
            if self
                .cs
                .history
                .ectoplasm_births
                .contains_key(&card.entity_id)
            {
                return Some(crate::card_id::ECTOPLASM);
            }
            if let Some(id) = self.confirmed_arcanomicon_leyline(card) {
                return Some(id);
            }
            if self.cs.lightbug_bottles.contains_key(&card.entity_id) {
                return Some(crate::card_id::BOTTLED_LIGHTBUGS);
            }
            if let Some(id) = card.recovered_card_id.as_deref() {
                return Some(id);
            }
            if let Some(choice) = &card.confirmed_choice {
                return Some(&choice.card);
            }
            let (actor, id, birth) = self.confirmed_public_hand_birth(card)?;
            if matches!(
                birth.effect,
                crate::card_id::PublicHandEffect::Assembly { .. }
            ) {
                return None;
            }
            if let crate::card_id::PublicHandEffect::FabledBundle(Some(power)) = birth.effect {
                let remaining = self.remaining_fabled_members(actor.displayed_source?, power)?;
                return (remaining.len() == 1).then(|| remaining[0]);
            }
            if birth.effect == crate::card_id::PublicHandEffect::Overdrive {
                return Some(crate::card_id::OVERDRIVE);
            }
            if let crate::card_id::PublicHandEffect::SizedCopy { gigantic } = birth.effect {
                return self.rules.card_families()?.sized_play_copy(id, gigantic);
            }
            if matches!(
                birth.effect,
                crate::card_id::PublicHandEffect::Gallywix { .. }
                    | crate::card_id::PublicHandEffect::DefeatedMinionCopy
            ) {
                return self
                    .cards
                    .get_by_dbf(birth.target_dbf?)
                    .map(|card| card.id.as_str());
            }
            if birth.effect != crate::card_id::PublicHandEffect::Fixed {
                return None;
            }
            if let Some(fixed) = crate::card_id::fixed_public_hand_card(id) {
                use crate::tracker::session::CreatorPoolAction;
                return match actor.action.as_ref() {
                    Some(CreatorPoolAction::Trigger(_)) => {
                        crate::card_id::fixed_trigger_hand_card(id)
                    }
                    Some(CreatorPoolAction::Location(activation))
                        if activation.is_confirmed()
                            && crate::card_id::strip_set_prefix(id)
                                == crate::card_id::SPAWNING_POOL =>
                    {
                        Some(fixed)
                    }
                    Some(CreatorPoolAction::Play(_))
                        if crate::card_id::strip_set_prefix(id) == crate::card_id::GORGONZORMU
                            || crate::card_id::fixed_play_hand_card(id).is_some() =>
                    {
                        Some(fixed)
                    }
                    _ => None,
                };
            }
            let [result] = self.rules.gen_pool_of(id)?.ids.as_deref()? else {
                return None;
            };
            Some(result.as_str())
        })
    }

    pub(super) fn confirmed_arcanomicon_leyline(
        &self,
        card: &crate::tracker::session::OppHandRec,
    ) -> Option<&'static str> {
        let (source, id) = card.arcanomicon_leyline?;
        (self.cs.displayed_hand_creators.get(&card.entity_id) == Some(&source)
            && card
                .creator_card_id
                .as_deref()
                .is_none_or(|raw| raw == crate::card_id::ARCANOMICON))
        .then_some(id)
    }

    pub(super) fn conflicting_displayed_source(
        &self,
        entity: i64,
        actor: &crate::tracker::session::CreatorPoolActor,
    ) -> bool {
        actor
            .displayed_source
            .zip(self.cs.displayed_hand_creators.get(&entity))
            .is_some_and(|(expected, &shown)| {
                expected != shown
                    && self
                        .cs
                        .history
                        .opp_deck_generation_births
                        .get(&entity)
                        .is_none_or(|birth| {
                            birth.actor.displayed_source != Some(expected)
                                || birth.actor.action != actor.action
                                || !birth.matches_creator(shown)
                        })
            })
    }

    pub(in crate::tracker) fn confirmed_one_mana_product(
        &self,
        card: &crate::tracker::session::OppHandRec,
        creator: &str,
    ) -> bool {
        if !self
            .rules
            .card_families()
            .is_some_and(|f| f.generates_one_mana_cards(creator))
        {
            return false;
        }
        if let Some(actor) = self.confirmed_creator_pool_actor(card, creator) {
            return actor.side == MatchSide::Opp;
        }
        // A public card can enter the hand already named. The result of its source
        // action then holds its identity even without a hidden-card prediction.
        card.generation_action.and_then(|key| self.cs.history.opp_play_pools.get(&key))
            .is_some_and(|evidence| matches!(evidence, crate::tracker::session::PlayedPoolEvidence::Creator { actor, revealed }
                if actor.side == MatchSide::Opp && actor.displayed_source_card_id.as_deref() == Some(creator)
                    && !self.conflicting_displayed_source(card.entity_id, actor)
                    && revealed.get(&card.entity_id).is_some_and(|id| Some(id.as_str()) == card.visible_card_id())))
    }

    pub(in crate::tracker) fn confirmed_creator_pool_actor<'a>(
        &self,
        card: &'a crate::tracker::session::OppHandRec,
        creator: &str,
    ) -> Option<&'a crate::tracker::session::CreatorPoolActor> {
        card.creator_pool_actor.as_ref().filter(|actor| {
            if self.conflicting_displayed_source(card.entity_id, actor) {
                return false;
            }
            if actor.confirmed_by_creator {
                return card.creator_card_id.as_deref() == Some(creator);
            }
            if let Some(source) = actor.displayed_source {
                self.cs.displayed_hand_creators.get(&card.entity_id) == Some(&source)
                    && self.public_hand_creator(card.entity_id) == Some(creator)
            } else {
                card.creator_card_id.as_deref() == Some(creator)
            }
        })
    }

    pub(in crate::tracker) fn confirmed_sideboard_creator(
        &self,
        card: &crate::tracker::session::OppHandRec,
        creator: &str,
    ) -> bool {
        card.origin == hm_contract::types::OppHandOrigin::Created
            && self.rules.sideboard_kind(Some(creator), 0)
                == Some(crate::rules::deck_model::SideboardKind::Separate)
            && self
                .confirmed_creator_pool_actor(card, creator)
                .is_some_and(|actor| actor.side == MatchSide::Opp)
    }

    pub(super) fn confirmed_free_discover(
        &self,
        card: &crate::tracker::session::OppHandRec,
        creator: &str,
    ) -> bool {
        self.rules
            .card_families()
            .is_some_and(|f| f.sets_discovered_card_free(creator))
            && self
                .confirmed_creator_pool_actor(card, creator)
                .is_some_and(|actor| {
                    actor.side == MatchSide::Opp
                        && matches!(
                            actor.action,
                            Some(crate::tracker::session::CreatorPoolAction::Play(_))
                        )
                        && actor.displayed_source.is_some_and(|source| {
                            self.cs
                                .displayed_hand_creators
                                .get(&card.entity_id)
                                .is_none_or(|shown| *shown == source)
                        })
                })
    }

    pub(in crate::tracker) fn generated_stats_source<'a>(
        &self,
        card: &crate::tracker::session::OppHandRec,
        creator: &'a str,
    ) -> Option<&'a str> {
        use crate::tracker::session::CreatorPoolAction;
        let id = crate::card_id::strip_set_prefix(creator);
        let required_enchantment = match id {
            "JAIL_448" | "TOY_046" | "CFM_940" | "WON_350" | "OG_311" | "WON_333" => None,
            "ETC_083" => Some("ETC_083e"),
            "YOG_511" => Some("YOG_511e"),
            "TLC_516" => Some("TLC_516e"),
            _ => return None,
        };
        let actor = self.confirmed_creator_pool_actor(card, creator)?;
        let source = actor.displayed_source?;
        if actor.side != MatchSide::Opp
            || self
                .cs
                .displayed_hand_creators
                .get(&card.entity_id)
                .is_some_and(|observed| *observed != source)
        {
            return None;
        }
        let action_matches = match actor.action.as_ref()? {
            CreatorPoolAction::Trigger(_) => id == "JAIL_448",
            CreatorPoolAction::Play(_) => id != "JAIL_448",
            CreatorPoolAction::Location(_) | CreatorPoolAction::SecretTrigger { .. } => false,
        };
        let buff_confirmed = required_enchantment.is_none_or(|enchantment| {
            self.cs
                .history
                .opp_hand_buffs
                .get(&card.entity_id)
                .is_some_and(|buffs| buffs.values().any(|id| id == enchantment))
        });
        (action_matches && buff_confirmed).then_some(id)
    }

    /// Only effects whose actual hand product is the exact-cost card in the rule.
    /// Summons, shuffled triggers and intermediate tokens can use a different pool.
    pub(super) fn fixed_cost_hand_product(
        &self,
        card: &crate::tracker::session::OppHandRec,
        creator: &str,
    ) -> Option<&GenPoolFilter> {
        use crate::tracker::session::CreatorPoolAction;
        use hm_contract::types::OppHandOrigin;
        if card.origin != OppHandOrigin::Created {
            return None;
        }
        let actor = self.confirmed_creator_pool_actor(card, creator)?;
        let table = self.rules.opponent_creator_pools()?;
        let id = crate::card_id::strip_set_prefix(creator);
        let expected = match (actor.side, actor.action.as_ref()?) {
            (_, CreatorPoolAction::Play(_)) if table.is_fixed_cost_any_play(id) => true,
            (MatchSide::Me, CreatorPoolAction::Play(_)) => table.is_fixed_cost_my_play(id),
            (MatchSide::Opp, CreatorPoolAction::Trigger(_)) => table.is_fixed_cost_opp_trigger(id),
            (MatchSide::Opp, CreatorPoolAction::Location(act)) => {
                table.is_fixed_cost_opp_location(id) && act.is_confirmed()
            }
            (MatchSide::Opp, CreatorPoolAction::Play(_)) => table.is_fixed_cost_opp_play(id),
            _ => false,
        };
        expected.then(|| self.rules.gen_pool_of(creator)).flatten()
    }

    pub(super) fn confirmed_hand_creation_filter(
        &self,
        card: &crate::tracker::session::OppHandRec,
        creator: &str,
        live_pool: bool,
    ) -> Option<&GenPoolFilter> {
        let actor = self.confirmed_creator_pool_actor(card, creator)?;
        actor.action.as_ref()?;
        if creator == crate::card_id::CHALK_ARTIST {
            return self.shared_creator_rule(creator, card.entity_id);
        }
        if (crate::card_id::is_legendary_hand_replacement(creator)
            && matches!(
                actor.action,
                Some(crate::tracker::session::CreatorPoolAction::Play(_))
            ))
            || (creator == crate::card_id::TRANSMOGRIFIER
                && card.origin == hm_contract::types::OppHandOrigin::Drawn
                && matches!(
                    actor.action,
                    Some(crate::tracker::session::CreatorPoolAction::Trigger(_))
                ))
        {
            // The printed replacement is always a legendary minion, even before a rotation is known.
            return self.rules.gen_pool_of(creator);
        }
        let filter = if live_pool {
            self.stable_play_creator_filter(creator, card.entity_id)?
        } else if hm_contract::game_type::is_arena_type(self.cs.meta.game_type.as_deref())
            && !self.has_arena_generation_sets()
        {
            // A recorded hand product keeps its printed properties even without a season list.
            // A fixed token (e.g. Nagaling) is distinct from the source's discover pool.
            let rule = self.shared_creator_rule(creator, card.entity_id)?;
            if rule.rarity.is_none()
                && (card.generation_action.is_none()
                    || card.origin != hm_contract::types::OppHandOrigin::Created
                    || crate::card_id::fixed_public_hand_card(creator).is_some())
            {
                return None;
            }
            rule
        } else {
            return None;
        };
        if filter.any.is_some()
            || filter.all.is_some()
            || filter.branches.is_some()
            || filter.ids.is_some()
        {
            return None;
        }
        Some(filter)
    }

    pub(super) fn single_creation_type(filter: &GenPoolFilter) -> Option<&str> {
        let types = filter.types.as_deref().unwrap_or_default();
        let kind = match (filter.card_type.as_deref(), types) {
            (Some(kind), []) => kind,
            (Some(kind), types) if types.iter().any(|allowed| allowed == kind) => kind,
            (None, [kind]) => kind.as_str(),
            _ => return None,
        };
        matches!(kind, "MINION" | "SPELL" | "WEAPON" | "LOCATION" | "HERO").then_some(kind)
    }

    pub(in crate::tracker) fn forged_card(&self, original: &str) -> Option<&CardData> {
        self.cards.get(self.forged_variant(original)?)
    }

    pub(in crate::tracker) fn forged_variant(&self, original: &str) -> Option<&str> {
        self.rules.card_families()?.forged_variant(original)
    }

    pub(in crate::tracker) fn informant_class(&self, source: i64) -> Option<&'static str> {
        // TAG_SCRIPT_DATA_NUM_1 holds a CardClass, not a hero card number.
        match self.cs.script_data_num1.get(&source)? {
            1 => Some("DEATHKNIGHT"),
            2 => Some("DRUID"),
            3 => Some("HUNTER"),
            4 => Some("MAGE"),
            5 => Some("PALADIN"),
            6 => Some("PRIEST"),
            7 => Some("ROGUE"),
            8 => Some("SHAMAN"),
            9 => Some("WARLOCK"),
            10 => Some("WARRIOR"),
            14 => Some("DEMONHUNTER"),
            _ => None,
        }
    }

    pub(in crate::tracker) fn displayed_informant_class(
        &self,
        result: i64,
        source: i64,
    ) -> Option<&'static str> {
        (self.public_hand_creator(result) == Some("CATA_614"))
            .then(|| self.informant_class(source))
            .flatten()
    }

    /// Collection filters shared by Firestone's dynamicPool and guessInfo.
    pub(in crate::tracker) fn shared_creator_filter(
        &self,
        creator: &str,
        entity: i64,
    ) -> Option<&GenPoolFilter> {
        let filter = self.shared_creator_rule(creator, entity)?;
        // Past pools use ranked-wild rules even in Arena. Zephrys supplies explicit lists.
        (crate::card_id::zephrys_tour_id(creator).is_some()
            || self.supports_opponent_creator_pool()
            || ((filter.source == Some(crate::rules::gen_pool::GenPoolSource::Past)
                || creator == crate::card_id::NIGHTMARE_FUEL)
                && hm_contract::game_type::is_arena_type(self.cs.meta.game_type.as_deref())))
        .then_some(filter)
    }

    /// A source's board pool cannot describe a different product in the opponent's hand.
    pub(in crate::tracker) fn excludes_hand_product_pool(
        &self,
        creator: &str,
        entity: i64,
    ) -> bool {
        if !matches!(creator, "DMF_081" | "JAIL_879" | crate::card_id::THE_PRIMUS) {
            return false;
        }
        let Some(card) = self.cs.opp_hand.get(&entity) else {
            return false;
        };
        if card.visible_card_id().is_some()
            || card
                .creator_card_id
                .as_deref()
                .or_else(|| self.public_hand_creator(entity))
                != Some(creator)
        {
            return false;
        }
        match creator {
            "DMF_081" => self
                .confirmed_creator_pool_actor(card, creator)
                .is_none_or(|actor| actor.side != MatchSide::Me),
            "JAIL_879" => true,
            crate::card_id::THE_PRIMUS => self
                .confirmed_creator_pool_actor(card, creator)
                .is_none_or(|actor| actor.primus_ability.is_none()),
            _ => false,
        }
    }

    pub(in crate::tracker) fn shared_creator_rule(
        &self,
        creator: &str,
        entity: i64,
    ) -> Option<&GenPoolFilter> {
        if self.creator_pool_suppressed(creator)
            || self.excludes_hand_product_pool(creator, entity)
            || !self.created_candidates_allowed(entity, Some(creator))
            || (crate::card_id::is_legendary_hand_replacement(creator)
                && self
                    .cs
                    .opp_hand
                    .get(&entity)
                    .is_some_and(|card| self.confirmed_creator_pool_actor(card, creator).is_none()))
            || (creator == crate::card_id::SAVORY_DEVIATE_DELIGHT
                && self
                    .cs
                    .opp_hand
                    .get(&entity)
                    .is_some_and(|card| !self.confirmed_savory_deviate_replacement(card)))
            || self
                .cs
                .opp_hand
                .get(&entity)
                .and_then(|card| card.creator_pool_actor.as_ref())
                .is_some_and(|actor| {
                    actor.displayed_source_card_id.as_deref() == Some(creator)
                        && self.conflicting_displayed_source(entity, actor)
                })
            || (self
                .rules
                .card_families()
                .is_some_and(|f| f.sets_discovered_card_free(creator))
                && self
                    .cs
                    .opp_hand
                    .get(&entity)
                    .is_some_and(|card| !self.confirmed_free_discover(card, creator)))
            || self
                .cs
                .opp_hand
                .get(&entity)
                .and_then(|card| self.confirmed_public_hand_birth(card))
                .is_some_and(|(_, _, birth)| {
                    birth.effect == crate::card_id::PublicHandEffect::RepeatableSpell
                })
        {
            return None;
        }
        if creator == crate::card_id::ASTROBIOLOGIST_EFFECT {
            let held = self.cs.opp_hand.get(&entity)?;
            let actor = self.confirmed_creator_pool_actor(held, creator)?;
            let source = actor.displayed_source?;
            if !matches!(
                actor.action,
                Some(crate::tracker::session::CreatorPoolAction::Trigger(_))
            ) || self
                .cs
                .displayed_hand_creators
                .get(&entity)
                .is_some_and(|id| *id != source)
            {
                return None;
            }
            return self.rules.gen_pool_of(crate::card_id::ASTROBIOLOGIST);
        }
        if crate::card_id::zephrys_tour_id(creator).is_some() {
            // The publicly chosen tour has an explicit list independent of the format.
            return self.rules.gen_pool_of(creator);
        }
        if creator == crate::card_id::THE_PRIMUS {
            let held = self.cs.opp_hand.get(&entity)?;
            let actor = self.confirmed_creator_pool_actor(held, creator)?;
            return self.rules.gen_pool_of(actor.primus_ability?);
        }
        if self.rules.is_opponent_creator_pool(creator) || creator == crate::tracker::elise::ELISE {
            let rule = self.rules.gen_pool_of(creator)?;
            if creator == crate::card_id::CHALK_ARTIST {
                if self.cs.opp_hand.get(&entity).is_some_and(|card| {
                    card.visible_card_id().is_none()
                        && self.confirmed_creator_pool_actor(card, creator).is_none()
                }) {
                    return None;
                }
                // Only the transformed hand card comes from the Legendary pool.
                return rule
                    .branches
                    .as_deref()?
                    .iter()
                    .find(|branch| branch.label == "minion")
                    .map(|branch| &branch.filter);
            }
            return Some(rule);
        }
        // Some fixed-cost hand effects have no Firestone guessInfo registration.
        // Resolve their own pool only for the hidden product of the observed action.
        let card = self.cs.opp_hand.get(&entity)?;
        if card.visible_card_id().is_some()
            || card.forged_in_hand
            || card.cost_transform.is_some()
            || self.hand_shifting_effect(entity).is_some()
        {
            return None;
        }
        self.fixed_cost_hand_product(card, creator)
    }

    pub(in crate::tracker) fn supports_opponent_creator_pool(&self) -> bool {
        use hm_contract::game_type::{is_arena_type, FormatType, GameType};
        let game_type = self.cs.meta.game_type.as_deref();
        if is_arena_type(game_type) {
            return self.has_arena_generation_sets();
        }
        !GameType::TavernBrawl.is(game_type)
            && matches!(
                FormatType::of(self.cs.meta.format_type.as_deref()),
                Some(FormatType::Standard | FormatType::Wild)
            )
    }

    pub(in crate::tracker) fn attack_pool_pick(
        &self,
        source_entity: i64,
        controller: i64,
    ) -> Option<crate::events::AttackPoolPick> {
        let source = self.cs.minions_in_play.get(&source_entity)?;
        if source.controller <= 0 || source.controller != controller {
            return None;
        }
        let creator = crate::card_id::attack_pool_creator(&source.card_id)?;
        Some(crate::events::AttackPoolPick {
            creator,
            source_entity,
            needs_displayed_creator: false,
            attack: self
                .cs
                .board
                .get(&source_entity)
                .and_then(|board| board.atk)
                .filter(|atk| *atk >= 0),
        })
    }

    pub(in crate::tracker) fn confirmed_attack_pool_pick(
        &self,
        card: &crate::tracker::session::OppHandRec,
    ) -> Option<crate::events::AttackPoolPick> {
        let pick = card.attack_pool_pick?;
        match self.cs.displayed_hand_creators.get(&card.entity_id) {
            Some(source) if *source == pick.source_entity => Some(pick),
            None if !pick.needs_displayed_creator => Some(pick),
            _ => None,
        }
    }

    /// 创建者在 `genPool.json` 里登记的是「卡面点名的确定牌」（只有 `ids`，不看职业、不看对局状态；时空艇长 →
    /// 幸运币、满月辉光 → 新月辉光、永燃火凤 → 另一张永燃火凤……）时，这几张就是它造出来的牌的全部候选。
    /// 其它规则形态（收藏池、牌库 / 手牌来源、分支、按状态定费）在这里展不开，仍由卡图弹层按创建者查。
    pub(super) fn fixed_identity_pool(&self, creator_card_id: &str) -> Vec<CardData> {
        let Some(filter) = self.rules.gen_pool_of(creator_card_id) else {
            return Vec::new();
        };
        let Some(ids) = filter.ids.as_deref().filter(|ids| !ids.is_empty()) else {
            return Vec::new();
        };
        let mut rest = filter.clone();
        rest.ids = None;
        rest.any_class = None;
        rest.exclude_self = None;
        if rest != GenPoolFilter::default() {
            return Vec::new();
        }
        ids.iter()
            .filter_map(|id| self.cards.get_by_alias(id))
            .cloned()
            .collect()
    }

    /// Display-only suppression checks the raw creator and its one-hop display parent.
    pub(in crate::tracker) fn creator_pool_suppressed(&self, creator: &str) -> bool {
        let denied =
            |id: &str| self.rules.unreliable_creator(id) || self.rules.creator_pool_excluded(id);
        denied(creator)
            || self
                .rules
                .creator_display_parent(creator)
                .is_some_and(denied)
    }

    /// 创建者造出来的牌的候选：卡面点名的确定牌最准，先看日志里原始创建者（附魔 / 衍生自己）登记的 `ids` 池，
    /// 再看显示父卡的；都没有才退到卡库给显示父卡的衍生物关系（布洛克斯加的关联衍生物是五道传送门，
    /// 而奔逃的恐惧卫士还回来的只会是布洛克斯加本人）。
    pub(super) fn creator_candidates(&self, creator_card_id: &str) -> Vec<CardData> {
        let mut out = self.fixed_identity_pool(creator_card_id);
        let shown = self.rules.creator_display_parent(creator_card_id);
        if out.is_empty() {
            out = shown
                .map(|parent| self.fixed_identity_pool(parent))
                .unwrap_or_default();
        }
        if out.is_empty() {
            out = self
                .cards
                .related_groups_of(shown.unwrap_or(creator_card_id))
                .tokens;
        }
        out
    }

    /// 从创建者查询候选；`creator_card_id` 是日志原始创建者，见 [`Self::creator_candidates`]。
    pub(super) fn possible_from_creator(
        &self,
        creator_card_id: Option<&str>,
        known_card_id: Option<&str>,
    ) -> Option<Vec<PossibleCardVM>> {
        if creator_card_id.is_some_and(|id| self.creator_pool_suppressed(id)) {
            return None;
        }
        let mut tokens: Vec<CardData> = Vec::new();
        if let Some(creator) = creator_card_id {
            tokens.extend(self.creator_candidates(creator));
        }
        if tokens.is_empty() {
            if let Some(known) = known_card_id {
                let groups = self.cards.related_groups_of(known);
                tokens.extend(groups.tokens);
                if tokens.is_empty() {
                    for parent in &groups.parents {
                        tokens.extend(self.cards.related_groups_of(&parent.id).tokens);
                    }
                }
            }
        }
        if tokens.is_empty() {
            return None;
        }
        // `markers::dedup_possible_cards` 取 `PossibleCardInput` 并由调用方传定序器
        // （合并裁决：markers 以规则包那份为准）。
        let inputs: Vec<PossibleCardInput> = tokens
            .iter()
            .map(|c| PossibleCardInput {
                id: c.id.clone(),
                name: c.name.clone(),
                cost: c.cost,
                card_type: c.card_type.clone(),
            })
            .collect();
        let pool = dedup_possible_cards(&inputs, compare_card_name);
        if !possible_pool_worth_showing(&pool, known_card_id) {
            return None;
        }
        Some(
            pool.into_iter()
                .map(|c| PossibleCardVM {
                    card_id: c.card_id,
                    name: c.name,
                    cost: c.cost,
                })
                .collect(),
        )
    }
}
