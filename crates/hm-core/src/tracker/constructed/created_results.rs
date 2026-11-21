//! 生成牌、复制手牌、攻击/揭示池与特殊效果产物记录。

use indexmap::IndexMap;

use crate::card_id::{is_the_coin, strip_set_prefix};
use hm_contract::types::{MatchSide, OppHandOrigin};

use crate::tracker::session::{AyaCoinTransform, CoinBirth, CreatorPoolActor, PlayedPoolEvidence};
use crate::tracker::Tracker;

use super::ZoneEv;

impl Tracker {
    /// 真机开局先发后手的四张库牌，再创建匿名幸运币；皮肤 ID 要到打出时才揭示。
    /// 仅认首回合先手已确定、调度前的第五张无创建者手牌，重连与正常生成不能据此猜牌。
    pub(super) fn is_opening_coin_deal(&self, ev: &ZoneEv<'_>) -> bool {
        !self.bg.bg_mode
            && self.cs.game.in_game
            && self.cs.game.turn == 1
            && self.cs.my_player_id > 0
            && self.cs.current_player_at_turn == self.cs.my_player_id
            && ev.controller > 0
            && ev.controller != self.cs.my_player_id
            && ev.from == "CREATED"
            && ev.setup_phase
            && !ev.during_mulligan
            && !ev.synthesized_snapshot
            && (ev.card_id.is_empty() || is_the_coin(ev.card_id))
            && ev.creator_card_id.is_none()
            && ev.creator_dbf_id.is_none()
            && matches!(ev.card_type, None | Some("INVALID" | "SPELL"))
            && self.cs.opp_hand.len() == 4
            && self
                .cs
                .opp_hand
                .values()
                .all(|c| c.origin == OppHandOrigin::Start)
    }

    pub(super) fn generated_coin_at_birth(
        &self,
        ev: &ZoneEv<'_>,
    ) -> Option<(CoinBirth, Option<AyaCoinTransform>)> {
        use crate::card_id::{strip_set_prefix, AYA, TIMELESS_CHEST};

        let block = ev.block_ctx;
        if block.in_game_reset {
            return None;
        }
        let id = strip_set_prefix(block.draw_source_card_id.as_deref()?);
        let source = block.block_source_entity?;
        let (observed, actor) = block.hidden_hand_pool_source?;
        if observed != source
            || ev
                .creator_card_id
                .is_some_and(|raw| strip_set_prefix(raw) != id)
        {
            return None;
        }
        // These effects create only Coins for the matching recipient. A draw
        // or transfer of an existing card never reaches this birth handler.
        let creates_coin = match id {
            "CATA_EVENT_402" | "SW_070" | "SW_434" | "TIME_054" | "TTN_002t20" => true,
            TIMELESS_CHEST | "DAL_771" | "LOOT_144" | "TRL_504" => actor != ev.controller,
            AYA | "AT_031" | "CFM_669" | "DAL_366t3" | "DRG_027" | "GIL_687" | "JAIL_720"
            | "JAIL_851" | "JAIL_851e" | "JAIL_851e1" | "JAM_000t3" | "LOE_012" | "LOOT_534"
            | "TOY_510" | "TTN_002t20e" | "TTN_921" | "TTN_921e" | "VAC_330" | "VAC_460"
            | "WON_340" | "WORK_019" | "WW_001t18" | "WW_006" | "WW_363" | "WW_901" | "YOD_030" => {
                actor == ev.controller
            }
            _ => false,
        };
        if !creates_coin {
            return None;
        }
        let replacement = if id == AYA {
            Some(self.cs.opp_aya_replacement.filter(|coin| {
                coin.source_entity == source && block.block_seq == Some(coin.batch)
            })?)
        } else {
            self.cs.opp_aya_replacement
        };
        let confirmed = match self.cs.displayed_hand_creators.get(&ev.entity_id) {
            Some(observed) if *observed == source => true,
            Some(_) => return None,
            None => false,
        };
        Some((
            CoinBirth {
                source_entity: source,
                source_card_id: id.to_owned(),
                confirmed,
            },
            replacement,
        ))
    }

    pub(super) fn hand_copy_pool_at_birth(
        &self,
        ev: &ZoneEv<'_>,
    ) -> Option<crate::tracker::session::HandCopyPool> {
        let block = ev.block_ctx;
        let (source_entity, controller) = block.hidden_hand_pool_source?;
        if block.in_game_reset
            || self.cs.my_player_id <= 0
            || controller != ev.controller
            || controller == self.cs.my_player_id
            || block.block_source_entity != Some(source_entity)
            || block
                .draw_source_card_id
                .as_deref()
                .map(crate::card_id::strip_set_prefix)
                != Some(crate::card_id::DEJA_VU)
        {
            return None;
        }
        let mut cards = IndexMap::new();
        let mut unknown_count = 0;
        for (&entity, id) in &self.cs.my_hand {
            if id.is_empty() {
                unknown_count += 1;
            } else {
                cards.insert(entity, id.clone());
            }
        }
        if self.cs.counts.hand_known.mine {
            unknown_count += (self.cs.counts.hand.mine - self.cs.my_hand.len() as i64).max(0);
        }
        (!cards.is_empty() || unknown_count > 0).then_some(crate::tracker::session::HandCopyPool {
            source_entity,
            play_seq: block.related_pool_play_seq,
            cards,
            unknown_count,
        })
    }

    pub(super) fn remember_played_hand_copy(&mut self, entity: i64) {
        let Some(pool) = self
            .cs
            .opp_hand
            .get(&entity)
            .and_then(|card| self.confirmed_hand_copy_pool(card))
            .filter(|pool| pool.play_seq.is_some())
            .cloned()
        else {
            return;
        };
        let Some(seq) = pool.play_seq else { return };
        let record = self
            .cs
            .history
            .opp_play_pools
            .entry((pool.source_entity, seq))
            .or_insert_with(|| PlayedPoolEvidence::HandCopy {
                pool: pool.clone(),
                revealed: IndexMap::new(),
            });
        if !matches!(record, PlayedPoolEvidence::HandCopy { pool: saved, .. } if saved == &pool) {
            *record = PlayedPoolEvidence::Ambiguous;
        }
    }

    pub(super) fn remember_played_attack_pool(&mut self, entity: i64) {
        let Some(card) = self.cs.opp_hand.get(&entity) else {
            return;
        };
        let Some(seq) = card.attack_pool_play_seq else {
            return;
        };
        let Some(pick) = self.confirmed_attack_pool_pick(card) else {
            return;
        };
        if let PlayedPoolEvidence::Attacks { source, values, .. } = self
            .cs
            .history
            .opp_play_pools
            .entry((pick.source_entity, seq))
            .or_insert_with(|| PlayedPoolEvidence::Attacks {
                source: pick.creator,
                values: Default::default(),
                revealed: IndexMap::new(),
            })
        {
            if *source == pick.creator {
                if let Some(attack) = pick.attack {
                    values.insert((attack, card.generation_hero.clone()));
                }
            }
        }
    }

    pub(super) fn note_astrobiologist_reveal(&mut self, entity: i64, face: &str) {
        let Some(hand) = self.cs.opp_hand.get(&entity) else {
            return;
        };
        let Some(actor) = hand
            .creator_pool_actor
            .as_ref()
            .filter(|actor| actor.astrobiologist_play.is_some())
        else {
            return;
        };
        let Some(key) = hand.generation_action else {
            return;
        };
        if actor.displayed_source != Some(key.0)
            || hand.forged_in_hand
            || self
                .cs
                .displayed_hand_creators
                .get(&entity)
                .is_some_and(|shown| *shown != key.0)
            || hand.visible_card_id().is_some_and(|id| id != face)
            || !self
                .cards
                .get_by_alias(face)
                .is_some_and(|card| card.card_type.as_deref() == Some("SPELL"))
        {
            return;
        }
        if let Some(PlayedPoolEvidence::Creator { revealed, .. }) =
            self.cs.history.opp_play_pools.get_mut(&key)
        {
            revealed.entry(entity).or_insert_with(|| face.to_owned());
        }
    }

    /// A named SHOW_ENTITY can reveal a created card before it leaves the hand.
    pub(super) fn note_created_hand_reveal(&mut self, entity: i64, face: &str, creator: &str) {
        let Some(hand) = self.cs.opp_hand.get(&entity) else {
            return;
        };
        let Some((source, seq)) = hand.generation_action else {
            return;
        };
        if hand.origin != OppHandOrigin::Created
            || hand.private_discover_draw(Some(creator))
            || hand.forged_in_hand
            || hand.visible_card_id().is_some_and(|known| known != face)
            || self
                .cs
                .displayed_hand_creators
                .get(&entity)
                .is_some_and(|shown| *shown != source)
        {
            return;
        }
        let Some(actor) = self.confirmed_creator_pool_actor(hand, creator) else {
            return;
        };
        if actor.side != MatchSide::Opp
            || actor.displayed_source != Some(source)
            || actor.displayed_source_card_id.as_deref() != Some(creator)
            || actor
                .action
                .as_ref()
                .is_none_or(|action| action.seq() != seq)
        {
            return;
        }
        if let Some(PlayedPoolEvidence::Creator { revealed, .. }) =
            self.cs.history.opp_play_pools.get_mut(&(source, seq))
        {
            revealed.entry(entity).or_insert_with(|| face.to_owned());
        }
    }

    pub(super) fn remember_played_creator_pool(&mut self, entity: i64) {
        use crate::card_id::{
            fixed_public_hand_card, PublicHandEffect, BREAKOUT_ARCHITECT, TINKER,
        };

        let Some(card) = self.cs.opp_hand.get(&entity) else {
            return;
        };
        let Some(creator) = card
            .creator_pool_actor
            .as_ref()
            .and_then(|actor| actor.displayed_source_card_id.as_deref())
        else {
            return;
        };
        if creator == crate::card_id::SCION_OF_INSIGHT {
            self.remember_scion_choice(entity, None);
            return;
        }
        let breakout = creator == BREAKOUT_ARCHITECT;
        let fixed = fixed_public_hand_card(creator).is_some();
        let mana_discover = crate::card_id::discovers_at_remaining_mana(creator);
        let required_effect = match creator {
            BREAKOUT_ARCHITECT => Some(PublicHandEffect::BreakoutSpell),
            _ if fixed => Some(PublicHandEffect::Fixed),
            _ => None,
        };
        let observed_filter = self.observed_creator_filter(creator, entity);
        let eligible = if creator == crate::card_id::MUROZOND {
            self.confirmed_public_hand_birth(card)
                .is_some_and(|(_, _, birth)| {
                    matches!(birth.effect, PublicHandEffect::FabledBundle(_))
                })
        } else if creator == TINKER {
            self.confirmed_public_hand_birth(card)
                .is_some_and(|(_, _, birth)| {
                    matches!(birth.effect, PublicHandEffect::Assembly { .. })
                })
        } else if let Some(required) = required_effect {
            self.confirmed_public_hand_birth(card)
                .is_some_and(|(actor, _, birth)| {
                    use crate::tracker::session::CreatorPoolAction;
                    birth.effect == required
                        && (!fixed
                            || match actor.action.as_ref() {
                                Some(CreatorPoolAction::Location(_)) => {
                                    crate::card_id::strip_set_prefix(creator)
                                        == crate::card_id::SPAWNING_POOL
                                }
                                Some(CreatorPoolAction::Trigger(_)) => {
                                    creator == crate::card_id::SUNDANCER
                                }
                                Some(CreatorPoolAction::Play(_)) => {
                                    crate::card_id::strip_set_prefix(creator)
                                        == crate::card_id::GORGONZORMU
                                        || crate::card_id::fixed_play_hand_card(creator).is_some()
                                }
                                _ => false,
                            })
                })
        } else if mana_discover {
            // Payment determines the candidates. A public result has its own
            // evidence in the source play, the hand entity and its later reveal.
            card.creator_pool_actor.as_ref().is_some_and(|actor| {
                matches!(
                    actor.action,
                    Some(crate::tracker::session::CreatorPoolAction::Play(_))
                )
            })
        } else if creator == crate::card_id::NIGHTMARE_FUEL {
            true
        } else {
            observed_filter.is_some()
        };
        if !eligible || card.private_discover_draw(Some(creator)) {
            return;
        }
        let actor = if fixed || creator == crate::card_id::MUROZOND {
            self.confirmed_public_hand_birth(card)
                .map(|(actor, _, _)| actor)
        } else {
            self.confirmed_creator_pool_actor(card, creator)
        };
        let Some(actor) = actor.filter(|actor| {
            actor.side == MatchSide::Opp
                && (actor.hero.class.is_some()
                    || fixed
                    || breakout
                    || mana_discover
                    || observed_filter.is_some()
                    || matches!(
                        creator,
                        crate::card_id::NIGHTMARE_FUEL | crate::card_id::MUROZOND
                    ))
        }) else {
            return;
        };
        if card
            .creator_card_id
            .as_deref()
            .is_some_and(|id| id != creator)
        {
            return;
        }
        let (Some(source), Some(action)) = (actor.displayed_source, actor.action.as_ref()) else {
            return;
        };
        let seq = action.seq();
        let actor = actor.clone();
        if let Some(PublicHandEffect::FabledBundle(Some(power))) =
            actor.public_hand_birth.map(|birth| birth.effect)
        {
            self.note_murozond_member(entity, source, power, None);
        }
        if let Some(proxy) = actor.dark_gift_proxy {
            self.cs
                .history
                .opp_dark_gift_births
                .entry(entity)
                .or_insert(crate::tracker::session::DarkGiftHandBirth { source, seq, proxy });
        }
        self.record_played_creator_pool(actor, breakout);
        if !breakout
            && matches!(
                self.cs.history.opp_play_pools.get(&(source, seq)),
                Some(PlayedPoolEvidence::Creator { .. })
            )
        {
            if let Some(card) = self.cs.opp_hand.get_mut(&entity) {
                card.generation_action.get_or_insert((source, seq));
            }
        }
    }

    pub(in crate::tracker) fn remember_scion_choice(
        &mut self,
        entity: i64,
        revealed_id: Option<&str>,
    ) {
        use crate::tracker::session::CreatorPoolAction;
        let Some(hand) = self.cs.opp_hand.get(&entity) else {
            return;
        };
        let id = crate::card_id::SCION_OF_INSIGHT;
        let Some(actor) = self.confirmed_creator_pool_actor(hand, id) else {
            return;
        };
        let (Some(source), Some(CreatorPoolAction::Play(seq))) =
            (actor.displayed_source, actor.action.as_ref())
        else {
            return;
        };
        if actor.displayed_source_card_id.as_deref() != Some(id)
            || actor.side != MatchSide::Opp
            || self
                .cs
                .displayed_hand_creators
                .get(&entity)
                .is_some_and(|creator| *creator != source)
            || hand.forged_in_hand
            || hand.private_discover_draw(Some(id))
            || revealed_id
                .zip(hand.visible_card_id())
                .is_some_and(|(new, old)| new != old)
        {
            return;
        }
        let key = (source, *seq);
        let choice = (actor.hero.clone(), hand.scion_runes);
        let evidence = self
            .cs
            .history
            .opp_play_pools
            .entry(key)
            .or_insert_with(|| PlayedPoolEvidence::Scion {
                picks: IndexMap::new(),
                revealed: IndexMap::new(),
            });
        if let PlayedPoolEvidence::Scion { picks, revealed } = evidence {
            picks.insert(entity, choice);
            if let Some(id) = revealed_id {
                revealed.entry(entity).or_insert_with(|| id.to_owned());
            }
            if let Some(hand) = self.cs.opp_hand.get_mut(&entity) {
                hand.generation_action = Some(key);
            }
        }
    }

    pub(super) fn note_murozond_member(
        &mut self,
        entity: i64,
        source: i64,
        power: std::num::NonZeroI64,
        id: Option<&str>,
    ) {
        let member = self.cs.murozond_members.entry(entity).or_insert(
            crate::tracker::session::FabledHandMember {
                source,
                power,
                original: None,
            },
        );
        if member.source == source && member.power == power && member.original.is_none() {
            member.original = id.filter(|id| !id.is_empty()).map(str::to_owned);
        }
    }

    pub(super) fn note_murozond_reveal(&mut self, entity: i64, id: &str, creator: Option<&str>) {
        let Some(hand) = self.cs.opp_hand.get(&entity) else {
            return;
        };
        if hand.forged_in_hand
            || hand.visible_card_id().is_some_and(|visible| visible != id)
            || creator.is_some_and(|id| id != crate::card_id::MUROZOND)
        {
            return;
        }
        let Some((actor, _, birth)) = self.confirmed_public_hand_birth(hand) else {
            return;
        };
        let (Some(source), crate::card_id::PublicHandEffect::FabledBundle(Some(power))) =
            (actor.displayed_source, birth.effect)
        else {
            return;
        };
        self.note_murozond_member(entity, source, power, Some(id));
    }

    pub(super) fn note_fixed_hand_result(
        &mut self,
        entity: i64,
        card_id: &str,
        creator: Option<&str>,
    ) {
        let Some(hand) = self.cs.opp_hand.get(&entity) else {
            return;
        };
        let Some((actor, source_id, birth)) = self.confirmed_public_hand_birth(hand) else {
            return;
        };
        if birth.effect != crate::card_id::PublicHandEffect::Fixed
            || crate::card_id::fixed_public_hand_card(source_id) != Some(card_id)
            || creator.is_some_and(|id| id != source_id)
        {
            return;
        }
        let Some((source, action)) = actor.displayed_source.zip(actor.action.as_ref()) else {
            return;
        };
        if let Some(PlayedPoolEvidence::Creator { revealed, .. }) = self
            .cs
            .history
            .opp_play_pools
            .get_mut(&(source, action.seq()))
        {
            revealed.entry(entity).or_insert_with(|| card_id.to_owned());
        }
    }

    pub(in crate::tracker) fn record_played_creator_pool(
        &mut self,
        actor: CreatorPoolActor,
        breakout: bool,
    ) {
        let (Some(source), Some(action)) = (actor.displayed_source, actor.action.as_ref()) else {
            return;
        };
        let seq = action.seq();
        let record = self
            .cs
            .history
            .opp_play_pools
            .entry((source, seq))
            .or_insert_with(|| {
                if breakout {
                    PlayedPoolEvidence::Breakout {
                        actor: Box::new(actor.clone()),
                        revealed: IndexMap::new(),
                    }
                } else {
                    PlayedPoolEvidence::Creator {
                        actor: Box::new(actor.clone()),
                        revealed: IndexMap::new(),
                    }
                }
            });
        let saved = match record {
            PlayedPoolEvidence::Creator { actor, .. } if !breakout => Some(actor.as_mut()),
            PlayedPoolEvidence::Breakout { actor, .. } if breakout => Some(actor.as_mut()),
            _ => None,
        };
        if let Some(saved) = saved.filter(|saved| {
            saved.hero == actor.hero
                && saved.opponent_class == actor.opponent_class
                && saved.opponent_class_changed == actor.opponent_class_changed
                && saved.discover_mana == actor.discover_mana
                && saved.sands_of_time_rewound == actor.sands_of_time_rewound
                && saved.astrobiologist_play == actor.astrobiologist_play
        }) {
            if saved.deck_candidates != actor.deck_candidates {
                saved.deck_candidates = None;
            }
        } else {
            *record = PlayedPoolEvidence::Ambiguous;
        }
    }

    pub(in crate::tracker) fn direct_collectible_spell_source(&self, source: &str) -> bool {
        use crate::rules::gen_pool::GenPoolSource;
        self.rules.gen_pool_of(source).is_some_and(|filter| {
            (filter.card_type.as_deref() == Some("SPELL")
                || filter
                    .types
                    .as_ref()
                    .is_some_and(|types| types.iter().any(|kind| kind == "SPELL")))
                && matches!(filter.source, None | Some(GenPoolSource::Collectible))
        })
    }

    pub(in crate::tracker) fn direct_pool_actor(
        &self,
        controller: i64,
        source: i64,
        source_id: &str,
        action: Option<crate::tracker::session::CreatorPoolAction>,
    ) -> CreatorPoolActor {
        let opponent_class = self.current_pool_hero_class(self.cs.my_player_id);
        let opponent_class_changed = self
            .class_of_player(self.cs.my_player_id)
            .is_some_and(|initial| Some(&initial) != opponent_class.as_ref());
        CreatorPoolActor {
            side: MatchSide::Opp,
            hero: self.generation_hero(controller),
            opponent_class,
            opponent_class_changed,
            displayed_source: Some(source),
            displayed_source_card_id: Some(source_id.to_owned()),
            astrobiologist_play: None,
            dark_gift_proxy: None,
            deck_candidates: None,
            confirmed_by_creator: false,
            action,
            discover_mana: None,
            sands_of_time_rewound: None,
            moon_blessing: None,
            public_hand_birth: None,
        }
    }

    pub(super) fn note_received_play_result(&mut self, ev: &ZoneEv<'_>) {
        let Some(seq) = ev.block_ctx.received_from_opponent_play else {
            return;
        };
        let (Some(source), Some(face), Some(origin)) = (
            ev.block_ctx.creator_entity_id,
            ev.creator_card_id,
            ev.block_ctx.origin.as_deref(),
        ) else {
            return;
        };
        if !matches!(ev.from, "CREATED" | "SETASIDE")
            || ev.from_controller.is_some()
            || ev.synthesized_snapshot
            || ev.identity_changed
            || ev.card_id.is_empty()
            || face.is_empty()
            || origin.definition != crate::events::OriginDefinition::LiveCreationObserved
            || origin.initial_controller != Some(ev.controller)
            || origin.identity_changed
            || origin.transformed_from_card.is_some_and(|dbf| dbf > 0)
            || origin.forged == Some(true)
            || origin
                .displayed_creator
                .as_ref()
                .is_some_and(|creator| creator.entity_id > 0 && creator.entity_id != source.get())
        {
            return;
        }
        let equipped = ev.to == "PLAY" && self.zone_card_type(ev).as_deref() == Some("WEAPON");
        if ev.to != "HAND" && !equipped {
            return;
        }
        let record = self
            .cs
            .history
            .opp_play_products
            .entry((source.get(), seq))
            .or_insert_with(|| crate::tracker::session::PlayProducts {
                source: face.to_owned(),
                ..Default::default()
            });
        if record.source == face {
            let products = if equipped {
                &mut record.equipped_for_us
            } else {
                &mut record.given_to_us
            };
            products
                .entry(ev.entity_id)
                .or_insert_with(|| ev.card_id.to_owned());
        }
    }

    /// Generated cards may already have a public identity when they enter the opponent's hand.
    pub(super) fn note_public_generated_hand_result(&mut self, ev: &ZoneEv<'_>) {
        if ev.to != "HAND"
            || !matches!(ev.from, "CREATED" | "SETASIDE")
            || self.bg.bg_mode
            || self.cs.my_player_id <= 0
            || ev.controller <= 0
            || ev.controller == self.cs.my_player_id
            || ev.from_controller.is_some()
            || ev.setup_phase
            || ev.during_mulligan
            || ev.synthesized_snapshot
            || ev.identity_changed
            || ev.block_ctx.in_game_reset
        {
            return;
        }
        use crate::tracker::session::CreatorPoolAction;
        let Some(origin) = ev.block_ctx.origin.as_deref() else {
            return;
        };
        if origin.definition != crate::events::OriginDefinition::LiveCreationObserved
            || origin.initial_controller != Some(ev.controller)
            || origin.identity_changed
            || origin.forged == Some(true)
            || origin.transformed_from_card.is_some_and(|dbf| dbf > 0)
        {
            return;
        }
        let (source, source_id, action) = if let Some(proxy) = ev.block_ctx.dark_gift_hand_proxy {
            let (Some(parent), Some(seq)) = (
                &ev.block_ctx.dark_gift_creator,
                ev.block_ctx.related_pool_play_seq,
            ) else {
                return;
            };
            if ev.creator_card_id != Some(crate::card_id::DARK_GIFT_PROXY)
                || origin
                    .creator
                    .as_ref()
                    .is_none_or(|c| c.entity_id != proxy.get())
                || origin
                    .displayed_creator
                    .as_ref()
                    .is_none_or(|c| c.entity_id != parent.entity_id || c.card_id != parent.card_id)
            {
                return;
            }
            (
                parent.entity_id,
                parent.card_id.as_str(),
                CreatorPoolAction::Play(seq),
            )
        } else {
            let action = ev
                .block_ctx
                .direct_created_play_seq
                .map(CreatorPoolAction::Play)
                .or_else(|| {
                    ev.block_ctx
                        .related_pool_trigger_seq
                        .map(CreatorPoolAction::Trigger)
                });
            let (Some(source), Some(id), Some(action)) =
                (ev.block_ctx.creator_entity_id, ev.creator_card_id, action)
            else {
                return;
            };
            if origin
                .creator
                .as_ref()
                .is_none_or(|c| c.entity_id != source.get())
                || origin
                    .displayed_creator
                    .as_ref()
                    .is_some_and(|c| c.entity_id != source.get())
            {
                return;
            }
            (source.get(), id, action)
        };
        if source_id == crate::card_id::MUROZOND {
            let Some(crate::card_id::PublicHandEffect::FabledBundle(Some(power))) =
                ev.block_ctx.public_hand_effect
            else {
                return;
            };
            self.note_murozond_member(ev.entity_id, source, power, Some(ev.card_id));
            if ev.card_id.is_empty() {
                return;
            }
        } else if !self
            .cards
            .get_by_alias(ev.card_id)
            .is_some_and(|card| card.collectible)
            || if crate::card_id::discovers_at_remaining_mana(source_id) {
                ev.block_ctx.mana_discover.is_none()
                    || !matches!(action, CreatorPoolAction::Play(_))
            } else {
                self.observed_creator_filter(source_id, ev.entity_id)
                    .is_none()
            }
        {
            return;
        }
        if crate::card_id::strip_set_prefix(source_id) == crate::card_id::BLOODSCALP_STRATEGIST
            && (!matches!(action, CreatorPoolAction::Play(_))
                || self.weapon_slot(ev.controller).flatten().is_none()
                || self
                    .cards
                    .get_by_alias(ev.card_id)
                    .and_then(|card| card.card_type.as_deref())
                    != Some("SPELL"))
        {
            return;
        }
        let seq = action.seq();
        let mut actor = self.direct_pool_actor(ev.controller, source, source_id, Some(action));
        actor.discover_mana = ev
            .block_ctx
            .mana_discover
            .and_then(|pick| pick.mana_after_payment);
        if source_id == crate::card_id::ASTROBIOLOGIST_EFFECT {
            actor.astrobiologist_play = self
                .cs
                .opp_hand
                .get(&ev.entity_id)
                .and_then(|hand| self.confirmed_creator_pool_actor(hand, source_id))
                .filter(|birth| {
                    birth.displayed_source == Some(source) && birth.action == actor.action
                })
                .and_then(|birth| birth.astrobiologist_play);
        }
        actor.confirmed_by_creator = true;
        self.record_played_creator_pool(actor, false);
        if let Some(PlayedPoolEvidence::Creator { actor, revealed }) =
            self.cs.history.opp_play_pools.get_mut(&(source, seq))
        {
            if actor.displayed_source_card_id.as_deref() == Some(source_id) {
                revealed
                    .entry(ev.entity_id)
                    .or_insert_with(|| ev.card_id.to_owned());
                if let Some(hand) = self.cs.opp_hand.get_mut(&ev.entity_id) {
                    hand.generation_action = Some((source, seq));
                }
            }
        }
    }

    pub(super) fn reject_public_hand_result_creator(&mut self, entity: i64, creator: i64) {
        if self
            .cs
            .murozond_members
            .get(&entity)
            .is_some_and(|member| creator > 0 && member.source != creator)
        {
            self.cs.murozond_members.swap_remove(&entity);
        }
        let Some(hand) = self.cs.opp_hand.get_mut(&entity) else {
            return;
        };
        if hand
            .trust_fall
            .as_ref()
            .is_some_and(|pick| creator > 0 && pick.source != creator)
        {
            hand.trust_fall = None;
        }
        if hand
            .ivory_discovery
            .as_ref()
            .is_some_and(|pick| creator > 0 && pick.source != creator)
        {
            hand.ivory_discovery = None;
        }
        if hand
            .unchosen_options
            .as_ref()
            .is_some_and(|choice| creator > 0 && choice.source != creator)
        {
            hand.unchosen_options = None;
        }
        if let Some(actor) = hand.creator_pool_actor.as_mut() {
            if actor.displayed_source != Some(creator)
                && actor.public_hand_birth.is_some_and(|birth| {
                    matches!(
                        birth.effect,
                        crate::card_id::PublicHandEffect::Assembly { .. }
                    )
                })
            {
                actor.public_hand_birth = None;
            }
        }
        let Some(key) = hand
            .generation_action
            .filter(|(source, _)| creator > 0 && creator != *source)
        else {
            return;
        };
        if let Some(PlayedPoolEvidence::Scion { picks, revealed }) =
            self.cs.history.opp_play_pools.get_mut(&key)
        {
            picks.shift_remove(&entity);
            revealed.shift_remove(&entity);
            hand.scion_runes = 0;
            hand.generation_action = None;
            return;
        }
        if hand.visible_card_id().is_some() {
            if let Some(PlayedPoolEvidence::Creator { revealed, .. }) =
                self.cs.history.opp_play_pools.get_mut(&key)
            {
                if revealed.shift_remove(&entity).is_some() {
                    hand.generation_action = None;
                }
            }
        }
    }

    /// An actual cast enters PLAY. The unused candidates from the same effect stay in SETASIDE.
    pub(super) fn note_direct_spell_result(&mut self, ev: &ZoneEv<'_>) {
        if ev.to != "PLAY"
            || !matches!(ev.from, "CREATED" | "SETASIDE")
            || ev.controller <= 0
            || self.cs.my_player_id <= 0
            || ev.controller == self.cs.my_player_id
            || ev.from_controller.is_some()
            || ev.identity_changed
            || ev.setup_phase
            || ev.synthesized_snapshot
            || ev.block_ctx.in_game_reset
        {
            return;
        }
        let (Some(source), Some(source_id), Some(seq), Some(origin)) = (
            ev.block_ctx.creator_entity_id,
            ev.creator_card_id,
            ev.block_ctx.direct_created_play_seq,
            ev.block_ctx.origin.as_deref(),
        ) else {
            return;
        };
        if origin.definition != crate::events::OriginDefinition::LiveCreationObserved
            || origin.identity_changed
            || origin.forged == Some(true)
            || origin.transformed_from_card.is_some_and(|dbf| dbf > 0)
            || origin
                .creator
                .iter()
                .chain(origin.displayed_creator.iter())
                .any(|creator| {
                    creator.entity_id > 0
                        && (creator.entity_id != source.get()
                            || (!creator.card_id.is_empty() && creator.card_id != source_id))
                })
            || !self.direct_collectible_spell_source(source_id)
            || !self
                .cards
                .get_by_alias(ev.card_id)
                .is_some_and(|card| card.collectible && card.card_type.as_deref() == Some("SPELL"))
        {
            return;
        }
        let mut actor = self.direct_pool_actor(
            ev.controller,
            source.get(),
            source_id,
            Some(crate::tracker::session::CreatorPoolAction::Play(seq)),
        );
        actor.confirmed_by_creator = true;
        self.record_played_creator_pool(actor, false);
        if let Some(PlayedPoolEvidence::Creator { actor, revealed }) =
            self.cs.history.opp_play_pools.get_mut(&(source.get(), seq))
        {
            if actor.displayed_source_card_id.as_deref() == Some(source_id) {
                revealed
                    .entry(ev.entity_id)
                    .or_insert_with(|| ev.card_id.to_owned());
            }
        }
    }

    pub(in crate::tracker) fn is_spell_card(&self, id: &str) -> bool {
        self.cards
            .get_by_alias(id)
            .is_some_and(|card| card.card_type.as_deref() == Some("SPELL"))
    }

    pub(super) fn note_deck_cast_result(&mut self, ev: &ZoneEv<'_>) {
        let (Some(action), Some(source), Some(card_id)) = (
            ev.block_ctx.deck_cast_action,
            ev.block_ctx.block_source_entity,
            ev.block_ctx.draw_source_card_id.as_deref(),
        ) else {
            return;
        };
        if self.cs.my_player_id <= 0
            || ev.controller <= 0
            || ev.controller == self.cs.my_player_id
            || ev.setup_phase
            || ev.synthesized_snapshot
            || ev.identity_changed
            || ev.from_controller.is_some()
            || ev.block_ctx.in_game_reset
        {
            return;
        }
        let hidden = ev.card_id.is_empty();
        let secret_only = crate::card_id::casts_secret_from_deck(card_id);
        if (hidden && (ev.to != "SECRET" || (!secret_only && !ev.block_ctx.entering_secret)))
            || (!hidden
                && (!self.is_spell_card(ev.card_id)
                    || (secret_only && !self.is_secret_card(Some(ev.card_id)))))
        {
            return;
        }
        let seq = action.seq();
        let evidence = self
            .cs
            .history
            .opp_play_pools
            .entry((source, seq))
            .or_insert_with(|| PlayedPoolEvidence::DeckCast {
                source: card_id.to_owned(),
                action,
                revealed: IndexMap::new(),
            });
        let PlayedPoolEvidence::DeckCast {
            source: recorded,
            action: recorded_action,
            revealed,
        } = evidence
        else {
            return;
        };
        if recorded != card_id || *recorded_action != action {
            return;
        }
        if !hidden {
            revealed
                .entry(ev.entity_id)
                .or_insert_with(|| ev.card_id.to_owned());
        } else {
            let mut saved = crate::tracker::session::SecretHandOrigin::new(
                card_id,
                source,
                ev.controller,
                Some(seq),
            );
            saved.deck_cast = true;
            self.cs.secret_hand_origins.insert(ev.entity_id, saved);
        }
    }

    /// A publicly named discard identifies the generated card without counting it as played.
    pub(super) fn note_discarded_pool_result(&mut self, ev: &ZoneEv<'_>) {
        use crate::tracker::session::CreatorPoolAction;
        if ev.synthesized_snapshot
            || ev.block_ctx.in_game_reset
            || ev.identity_changed
            || ev.card_id.is_empty()
        {
            return;
        }
        let Some(hand) = self.cs.opp_hand.get(&ev.entity_id) else {
            return;
        };
        let Some((source, seq)) = hand.generation_action else {
            return;
        };
        let Some(origin) = ev.block_ctx.origin.as_deref() else {
            return;
        };
        let Some(creator) = hand
            .creator_pool_actor
            .as_ref()
            .and_then(|a| a.displayed_source_card_id.as_deref())
        else {
            return;
        };
        let Some(actor) = self.confirmed_creator_pool_actor(hand, creator) else {
            return;
        };
        if actor.side != MatchSide::Opp
            || actor.displayed_source != Some(source)
            || !matches!(actor.action.as_ref(), Some(action) if action.seq() == seq && match action {
                CreatorPoolAction::Location(activation) => activation.is_confirmed(),
                CreatorPoolAction::Play(_) | CreatorPoolAction::Trigger(_) | CreatorPoolAction::SecretTrigger { .. } => true,
            })
            || hand.origin != OppHandOrigin::Created
            || hand.private_discover_draw(Some(creator))
            || hand.forged_in_hand
            || hand.visible_card_id().is_some_and(|id| id != ev.card_id)
            || ev.creator_card_id.is_some_and(|id| id != creator)
            || self
                .cs
                .displayed_hand_creators
                .get(&ev.entity_id)
                .is_some_and(|id| *id != source)
            || origin.identity_changed
            || origin.forged == Some(true)
            || origin.transformed_from_card.is_some_and(|id| id > 0)
            || origin.transform_count.unwrap_or(0) > 0
            || (!crate::card_id::discovers_at_remaining_mana(creator)
                && self
                    .observed_creator_filter(creator, ev.entity_id)
                    .is_none())
        {
            return;
        }
        let mut reported = origin
            .creator
            .iter()
            .chain(&origin.displayed_creator)
            .filter(|r| r.entity_id > 0);
        if !reported
            .clone()
            .any(|r| r.entity_id == source && r.card_id == creator)
            || reported
                .any(|r| r.entity_id != source || (!r.card_id.is_empty() && r.card_id != creator))
        {
            return;
        }
        if let Some(PlayedPoolEvidence::Creator { revealed, .. }) =
            self.cs.history.opp_play_pools.get_mut(&(source, seq))
        {
            revealed
                .entry(ev.entity_id)
                .or_insert_with(|| ev.card_id.to_owned());
        }
    }

    pub(super) fn note_pillar_hand_face(&mut self, entity: i64, face: &str, creator: Option<&str>) {
        if face.is_empty() || creator.is_some_and(|id| id != "DEEP_999t3") {
            return;
        }
        let Some(choice) = self
            .cs
            .opp_hand
            .get(&entity)
            .and_then(|hand| hand.unchosen_options.as_deref())
        else {
            return;
        };
        let Some(peer) = choice.paired_entity else {
            return;
        };
        let source = choice.source;
        if self
            .cs
            .displayed_hand_creators
            .get(&entity)
            .is_some_and(|id| *id != source)
        {
            return;
        }
        let Some(other) = self
            .cs
            .opp_hand
            .get_mut(&peer)
            .and_then(|slot| slot.unchosen_options.as_deref_mut())
        else {
            return;
        };
        if other.paired_entity == Some(entity) && other.source == source && other.others.len() == 2
        {
            if let Some(index) = other.others.iter().position(|id| id == face) {
                other.others.remove(index);
            }
        }
    }

    /// Preserve the generated identity when the played form identifies it.
    pub(super) fn note_generated_card_play(&mut self, ev: &ZoneEv<'_>) {
        if ev.synthesized_snapshot || ev.block_ctx.in_game_reset {
            return;
        }
        let Some(origin) = ev.block_ctx.origin.as_deref() else {
            return;
        };
        if self.note_attack_pool_result(ev, origin) {
            return;
        }
        if origin.identity_changed
            || origin.forged == Some(true)
            || origin.transformed_from_card.is_some_and(|dbf| dbf > 0)
        {
            self.note_transformed_generation_result(ev, origin);
            return;
        }
        if ev.from == "HAND"
            && ev.from_controller.is_none()
            && !ev.identity_changed
            && ev.controller > 0
            && ev.controller != self.cs.my_player_id
        {
            self.note_pillar_hand_face(ev.entity_id, ev.card_id, ev.creator_card_id);
        }
        let hand = self.cs.opp_hand.get(&ev.entity_id);
        if hand.is_some_and(|hand| {
            hand.forged_in_hand
                || hand
                    .visible_card_id()
                    .is_some_and(|known| known != ev.card_id)
        }) {
            return;
        }
        if let Some(birth) = self
            .cs
            .history
            .opp_dark_gift_births
            .swap_remove(&ev.entity_id)
        {
            if !birth.matches_origin(origin) {
                return;
            }
            if let Some(PlayedPoolEvidence::Creator { actor, revealed }) = self
                .cs
                .history
                .opp_play_pools
                .get_mut(&(birth.source, birth.seq))
            {
                if ev.creator_card_id.is_none_or(|id| {
                    actor.displayed_source_card_id.as_deref() == Some(id)
                        || (id == crate::card_id::DARK_GIFT_PROXY
                            && origin
                                .creator
                                .as_ref()
                                .is_some_and(|creator| birth.matches_proxy(creator)))
                }) {
                    revealed
                        .entry(ev.entity_id)
                        .or_insert_with(|| ev.card_id.to_owned());
                }
            }
            return;
        }
        let Some(hand) = hand else { return };
        if let Some(pool) = self.confirmed_hand_copy_origin(hand) {
            if let Some(seq) = pool.play_seq.filter(|_| {
                ev.from_controller.is_none()
                    && ev
                        .creator_card_id
                        .is_none_or(|id| strip_set_prefix(id) == crate::card_id::DEJA_VU)
                    && origin
                        .creator
                        .iter()
                        .chain(origin.displayed_creator.iter())
                        .all(|creator| {
                            creator.entity_id <= 0 || creator.entity_id == pool.source_entity
                        })
            }) {
                self.note_hand_copy_result(pool.source_entity, seq, ev.entity_id, ev.card_id);
            }
            return;
        }
        let Some(creator) = hand
            .creator_pool_actor
            .as_ref()
            .and_then(|actor| actor.displayed_source_card_id.as_deref())
        else {
            return;
        };
        let Some(actor) = self.confirmed_creator_pool_actor(hand, creator) else {
            return;
        };
        let (Some(source), Some(action)) = (actor.displayed_source, actor.action.as_ref()) else {
            return;
        };
        let seq = action.seq();
        if hand.private_discover_draw(Some(creator))
            || ev.creator_card_id.is_some_and(|id| id != creator)
            || origin
                .creator
                .iter()
                .chain(origin.displayed_creator.iter())
                .any(|reported| reported.entity_id > 0 && reported.entity_id != source)
        {
            return;
        }
        if creator == crate::card_id::SCION_OF_INSIGHT && ev.from_controller.is_none() {
            self.remember_scion_choice(ev.entity_id, Some(ev.card_id));
            return;
        }
        let effect = actor.public_hand_birth.map(|birth| birth.effect);
        if creator == crate::card_id::MUROZOND && ev.from_controller.is_none() {
            self.note_murozond_reveal(ev.entity_id, ev.card_id, ev.creator_card_id);
        }
        let revealed = match self.cs.history.opp_play_pools.get_mut(&(source, seq)) {
            Some(PlayedPoolEvidence::Creator { revealed, .. }) => Some(revealed),
            Some(PlayedPoolEvidence::Amalgam { revealed, .. })
                if effect == Some(crate::card_id::PublicHandEffect::AmalgamTribe) =>
            {
                Some(revealed)
            }
            _ => None,
        };
        if let Some(revealed) = revealed {
            revealed
                .entry(ev.entity_id)
                .or_insert_with(|| ev.card_id.to_owned());
        }
    }

    pub(in crate::tracker) fn note_hand_copy_result(
        &mut self,
        source: i64,
        seq: std::num::NonZeroI64,
        entity: i64,
        id: &str,
    ) {
        if let Some(PlayedPoolEvidence::HandCopy { pool, revealed }) =
            self.cs.history.opp_play_pools.get_mut(&(source, seq))
        {
            if pool.unknown_count > 0
                || pool
                    .cards
                    .values()
                    .any(|candidate| strip_set_prefix(candidate) == strip_set_prefix(id))
            {
                revealed.entry(entity).or_insert_with(|| id.to_owned());
            }
        }
    }

    /// Handle a played product of an attack-based pool, with the original identity if proven.
    pub(super) fn note_attack_pool_result(
        &mut self,
        ev: &ZoneEv<'_>,
        origin: &crate::events::EntityOriginObservation,
    ) -> bool {
        let Some(hand) = self.cs.opp_hand.get(&ev.entity_id) else {
            return false;
        };
        let Some((seq, pick)) = hand
            .attack_pool_play_seq
            .zip(self.confirmed_attack_pool_pick(hand))
        else {
            return false;
        };
        if ev.from_controller.is_some()
            || hand.forged_in_hand
            || origin.forged == Some(true)
            || hand
                .visible_card_id()
                .is_some_and(|known| known != ev.card_id)
            || ev
                .creator_card_id
                .is_some_and(|id| strip_set_prefix(id) != pick.creator)
            || origin
                .creator
                .iter()
                .chain(origin.displayed_creator.iter())
                .any(|creator| {
                    creator.entity_id > 0
                        && (creator.entity_id != pick.source_entity
                            || (!creator.card_id.is_empty()
                                && strip_set_prefix(&creator.card_id) != pick.creator))
                })
        {
            return true;
        }
        let result =
            if origin.identity_changed || origin.transformed_from_card.is_some_and(|dbf| dbf > 0) {
                // Titanographer Osk changes into its Titan-specific form in hand.
                // The public original dbfId and the revealed form must both identify Osk.
                if !ev.card_id.starts_with("TLC_452t")
                    || origin
                        .transformed_from_card
                        .and_then(|dbf| self.card_id_of_dbf(dbf))
                        .as_deref()
                        != Some("TLC_452")
                {
                    return true;
                }
                "TLC_452"
            } else {
                ev.card_id
            };
        if let Some(PlayedPoolEvidence::Attacks {
            source, revealed, ..
        }) = self
            .cs
            .history
            .opp_play_pools
            .get_mut(&(pick.source_entity, seq))
        {
            if *source == pick.creator {
                revealed
                    .entry(ev.entity_id)
                    .or_insert_with(|| result.to_owned());
            }
        }
        true
    }

    pub(super) fn note_transformed_generation_result(
        &mut self,
        ev: &ZoneEv<'_>,
        origin: &crate::events::EntityOriginObservation,
    ) {
        if ev.from_controller.is_some() {
            return;
        }
        let Some(key) = self
            .cs
            .opp_hand
            .get(&ev.entity_id)
            .and_then(|hand| hand.generation_action)
        else {
            return;
        };
        let Some(original) = origin
            .transformed_from_card
            .filter(|dbf| *dbf > 0)
            .and_then(|dbf| self.card_id_of_dbf(dbf))
        else {
            return;
        };
        let Some(record @ PlayedPoolEvidence::Creator { actor, .. }) =
            self.cs.history.opp_play_pools.get(&key)
        else {
            return;
        };
        let Some(source_id) = actor.displayed_source_card_id.as_deref() else {
            return;
        };

        // A single confirmed Forge has a known original-to-result pair. Miraleth's
        // own shifting effect keeps its original dbfId across in-hand copies.
        let proven = if origin.forged == Some(true) {
            origin.transform_count == Some(1)
                && crate::card_id::forged_variant(&original) == Some(ev.card_id)
                && origin
                    .creator
                    .iter()
                    .chain(origin.displayed_creator.iter())
                    .all(|creator| {
                        creator.entity_id == 0
                            || creator.entity_id == key.0
                            || actor.matches_dark_gift_proxy(creator.entity_id, &creator.card_id)
                    })
        } else {
            original == "DINO_407"
                && origin.shifting == Some(true)
                && origin.transform_count.is_some_and(|count| count > 0)
                && self
                    .cards
                    .get_by_alias(ev.card_id)
                    .is_some_and(|card| card.card_type.as_deref() == Some("MINION"))
        };
        if !proven
            || self
                .played_pool_related(source_id, record)
                .is_some_and(|pool| {
                    !pool
                        .cards
                        .iter()
                        .chain(pool.branches.iter().flatten().flat_map(|b| &b.cards))
                        .any(|card| {
                            crate::card_id::strip_set_prefix(&card.card_id)
                                == crate::card_id::strip_set_prefix(&original)
                        })
                })
        {
            return;
        }
        if let Some(PlayedPoolEvidence::Creator { revealed, .. }) =
            self.cs.history.opp_play_pools.get_mut(&key)
        {
            revealed.entry(ev.entity_id).or_insert(original);
        }
    }

    pub(super) fn note_breakout_spell_reveal(
        &mut self,
        entity: i64,
        id: &str,
        creator_entity: Option<i64>,
    ) {
        let Some(hand) = self.cs.opp_hand.get(&entity) else {
            return;
        };
        let Some((actor, _, birth)) = self.confirmed_public_hand_birth(hand) else {
            return;
        };
        if birth.effect != crate::card_id::PublicHandEffect::BreakoutSpell
            || !self
                .cards
                .get_by_alias(id)
                .is_some_and(|card| card.card_type.as_deref() == Some("SPELL") && card.cost >= 5)
        {
            return;
        }
        let (Some(source), Some(crate::tracker::session::CreatorPoolAction::Play(seq))) =
            (actor.displayed_source, actor.action.as_ref())
        else {
            return;
        };
        if creator_entity.is_some_and(|creator| creator != source) {
            return;
        }
        if let Some(PlayedPoolEvidence::Breakout { revealed, .. }) =
            self.cs.history.opp_play_pools.get_mut(&(source, *seq))
        {
            revealed.entry(entity).or_insert_with(|| id.to_owned());
        }
    }

    /// Reuse the original generation context when the same unchanged card is drawn back.
    pub(super) fn dark_gift_redraw(
        &self,
        ev: &ZoneEv<'_>,
        from_mine: bool,
    ) -> Option<CreatorPoolActor> {
        if ev.from != "DECK"
            || from_mine
            || !ev.card_id.is_empty()
            || ev.synthesized_snapshot
            || ev.identity_changed
            || ev.block_ctx.in_game_reset
        {
            return None;
        }
        let origin = ev.block_ctx.origin.as_deref()?;
        let birth = self.cs.history.opp_dark_gift_births.get(&ev.entity_id)?;
        if origin.identity_changed
            || origin.forged == Some(true)
            || origin.transformed_from_card.is_some_and(|dbf| dbf > 0)
            || !birth.matches_origin(origin)
        {
            return None;
        }
        let PlayedPoolEvidence::Creator { actor, .. } = self
            .cs
            .history
            .opp_play_pools
            .get(&(birth.source, birth.seq))?
        else {
            return None;
        };
        let mut actor = actor.as_ref().clone();
        actor.confirmed_by_creator = origin.creator.as_ref().is_some_and(|creator| {
            creator.entity_id == birth.source || birth.matches_proxy(creator)
        });
        (actor.confirmed_by_creator
            || self.cs.displayed_hand_creators.get(&ev.entity_id) == Some(&birth.source))
        .then_some(actor)
    }
}
