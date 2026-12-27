//! 声明式生成池展开、职业/赛制裁剪、手牌与墓地生成池查询。

use crate::card_id::strip_set_prefix;
use indexmap::IndexMap;

use crate::cards_db::{CardData, CardPoolFormat, MechanicFacts};
use crate::rules::gen_pool::{
    card_matches_gen_pool_class, discover_source_class_on_empty_pool, gen_pool_card_of,
    gen_pool_needs_klass, GenPoolCostState, GenPoolFilter, GenPoolFormat, GenPoolSource,
};
use crate::rules::pools::is_supplement_mechanic;
use crate::rules::start_deck::StartDeck;
use hm_contract::types::{
    AssemblePoolVM, DynamicRelatedBranchVM, DynamicRelatedKind, DynamicRelatedVM, GraveKind,
    MatchSide, PoolSource,
};

use crate::tracker::assemble::Half;
use crate::tracker::related::{
    collect_grave_gen_pool_cards, exclude_gen_pool_self, other_side, refine_died_gen_pool,
    relative_source_side, sort_gen_pool, zone_matches_gen_pool, PoolUnknowns,
};
use crate::tracker::session::{CreatorPoolActor, GenerationHero, NightmareFuelPool};
use crate::tracker::Tracker;

use super::{
    gen_pool_has_set_keys, gen_pool_mechanic_keys, gen_pool_names_supplement, is_observed_leaf,
    played_ids, pool_source_of, stable_creator_source, without_supplement_conditions,
};
use super::{GenPoolContext, HandMechanics, UNCAST_SPELL_SCHOOLS};

impl Tracker {
    /// 对手中已确认的物理复制牌，使用同一次打出冻结的牌库快照。
    pub(in crate::tracker) fn deck_discover_hand_evidence(
        &self,
        entity: i64,
        source_card: &str,
    ) -> Option<(Option<&DynamicRelatedVM>, Option<PoolSource>)> {
        use crate::card_id::{INTERTWINED_FATE, MOONLIT_GUIDANCE};
        use crate::events::HandDiscoveryKind;
        use crate::tracker::session::PlayedPoolEvidence;

        if !matches!(source_card, INTERTWINED_FATE | MOONLIT_GUIDANCE) {
            return None;
        }
        let hand = self.cs.opp_hand.get(&entity)?;
        if self.projected_opp_hand_card_id(hand).is_some()
            || hand
                .creator_card_id
                .as_deref()
                .or_else(|| self.public_hand_creator(entity))
                != Some(source_card)
            || !self.supports_opponent_creator_pool()
        {
            return None;
        }
        let (action, record) =
            self.cs
                .history
                .hand_discoveries
                .iter()
                .rev()
                .find(|((source, _), record)| {
                    record.source == source_card
                        && self.is_opponent_controller(record.controller)
                        && record
                            .cards
                            .get(&entity)
                            .is_some_and(|card| card.kind == HandDiscoveryKind::Selected)
                        && self
                            .cs
                            .displayed_hand_creators
                            .get(&entity)
                            .is_none_or(|shown| shown == source)
                })?;
        let deck_source = if source_card == MOONLIT_GUIDANCE {
            Some(PoolSource::Deck)
        } else {
            record
                .cards
                .get(&entity)?
                .deck_controller
                .and_then(|owner| {
                    if owner == record.controller {
                        Some(PoolSource::Deck)
                    } else {
                        (owner == self.cs.my_player_id).then_some(PoolSource::OppDeck)
                    }
                })
        };
        let snapshot =
            self.cs
                .history
                .opp_play_pools
                .get(action)
                .and_then(|evidence| match evidence {
                    PlayedPoolEvidence::DeckDiscover(pool) => Some(pool.as_ref()),
                    _ => None,
                });
        Some((snapshot, deck_source))
    }

    /// 将过滤器展开成卡表与费用分桶；存在分支时逐支生成。
    pub(super) fn gen_pool_related(
        &self,
        card_id: &str,
        side: MatchSide,
        entity_id: Option<i64>,
    ) -> Option<DynamicRelatedVM> {
        if card_id == crate::card_id::NAIELLE_TRACKING_POWER {
            if entity_id
                .is_some_and(|entity| !self.active_hero_power_matches(entity, card_id, side))
            {
                return None;
            }
            let filter = self.rules.gen_pool_of(card_id)?;
            return self
                .related_filter(card_id, filter, side, entity_id)
                .or_else(|| entity_id.and_then(|_| self.known_deck_gen_pool(card_id, side)));
        }
        if card_id == crate::card_id::SCION_OF_INSIGHT {
            let hero = self.generation_hero(self.related_player_id(side));
            return self.scion_rune_pool(side, &hero, 0);
        }
        if card_id == crate::card_id::ALAKIR_LORD_OF_STORMS {
            // 场上已有实体直接读在场攻击力（避免把巨型附属已加成的攻击力二次叠加）；
            // 手牌 / 牌库 / 无实体查询（我方或对手）按当前攻击力 + 2 * 兆示单手加成计算。
            let attack =
                if let Some(entity) = entity_id.filter(|e| self.cs.minions_in_play.contains_key(e))
                {
                    self.cs.board.get(&entity).and_then(|b| b.atk)
                } else {
                    let base =
                        entity_id
                            .filter(|e| {
                                side == MatchSide::Me
                                    || self.cs.opp_hand.get(e).is_some_and(|h| {
                                        self.projected_opp_hand_card_id(h).is_some()
                                    })
                            })
                            .and_then(|e| self.cs.hand_attack.get(&e).copied())
                            .or_else(|| self.cards.get_by_alias(card_id)?.attack)?;
                    let player = self.related_player_id(side);
                    let count = if player > 0 {
                        self.cs.herald.get(&player).copied().unwrap_or(0)
                    } else {
                        0
                    };
                    let bonus_per_hand = if count >= 4 {
                        4
                    } else if count >= 2 {
                        2
                    } else {
                        1
                    };
                    base.checked_add(2 * bonus_per_hand)
                }?;
            let hero = self.generation_hero(self.related_player_id(side));
            return self.attack_generated_pool(card_id, attack, side, &hero);
        }
        if crate::card_id::uses_deck_minion_status(card_id) {
            return self.deck_minion_pool(card_id, side, self.current_deck_has_minion(side));
        }
        if strip_set_prefix(card_id) == "DEEP_037"
            && self
                .rules
                .deck_condition_of(card_id)
                .and_then(|rule| self.deck_condition_blockers(card_id, side, rule))
                .is_some_and(|blockers| !blockers.is_empty())
        {
            return None;
        }
        if strip_set_prefix(card_id) == crate::card_id::DRAGONQUEEN_ALEXSTRASZA
            && self.known_current_deck_duplicates(card_id, side)
        {
            return None;
        }
        if self.rules.counter_table_contains(
            crate::tracker::rules_api::CounterTable::AnimalCompanionSummonCards,
            card_id,
        ) {
            return self.animal_companion_summon_pool(card_id, side);
        }
        let filter = self.rules.gen_pool_of(card_id)?.clone();
        if card_id == "CATA_614" {
            let entity = entity_id?;
            let klass = if let Some(class) = self.informant_class(entity) {
                class
            } else {
                self.informant_offered_class(entity, side).or_else(|| {
                    let (controller, class) = self.cs.history.informant_outcomes.get(&entity)?;
                    (*controller == self.related_player_id(side)).then_some(class.as_str())
                })?
            };
            return self.informant_pool(&filter, klass, side);
        }
        let mut pool = self.related_filter(card_id, &filter, side, entity_id)?;
        if card_id == "BE_013" {
            pool.title_key = Some("counter.cthunAbilities".into());
        } else if card_id == crate::card_id::BWONSAMDI {
            pool.title_key = Some("pop.bwonsamdiCurrentPool".into());
        }
        Some(pool)
    }

    fn animal_companion_summon_pool(
        &self,
        card_id: &str,
        side: MatchSide,
    ) -> Option<DynamicRelatedVM> {
        use crate::tracker::rules_api::CounterTable as T;
        let player = self.related_player_id(side);
        let has_upgrade = player > 0
            && (self
                .cs
                .history
                .companion_upgrades
                .iter()
                .any(|u| u.controller == player)
                || self.latest_companion_hidden_dbfs(player).is_some());
        if !has_upgrade {
            let mut cards: Vec<_> = self
                .rules
                .counter_table_ids(T::AnimalCompanionBaseTokens)
                .iter()
                .filter_map(|cid| self.cards.get_by_alias(cid))
                .map(|c| c.to_lite())
                .collect();
            if cards.is_empty() {
                return None;
            }
            cards.sort_by(|a, b| a.cost.cmp(&b.cost).then_with(|| a.name.cmp(&b.name)));
            return Some(DynamicRelatedVM {
                kind: DynamicRelatedKind::Genpool,
                cards,
                ..Default::default()
            });
        }
        if side == MatchSide::Me {
            if let Some(dbfs) = self.latest_companion_hidden_dbfs(player) {
                let mut beasts: Vec<_> = dbfs
                    .iter()
                    .filter(|&&dbf| dbf > 0)
                    .filter_map(|&dbf| self.cards.get_by_dbf(dbf))
                    .map(|c| c.to_lite())
                    .collect();
                if !beasts.is_empty() {
                    beasts.sort_by(|a, b| a.cost.cmp(&b.cost).then_with(|| a.name.cmp(&b.name)));
                    return Some(DynamicRelatedVM {
                        kind: DynamicRelatedKind::Genpool,
                        cards: beasts,
                        ..Default::default()
                    });
                }
            }
        }
        let target_cost = self.animal_companion_target_cost(side, 0, false)?;
        let filter = crate::cards_db::pool_filter::GenPoolFilter {
            card_type: Some("MINION".into()),
            race: Some("BEAST".into()),
            min_cost: Some(target_cost),
            max_cost: Some(target_cost),
            any_class: Some(true),
            exclude_self: Some(false),
            exclude_mechanic: Some("COLOSSAL".into()),
            ..Default::default()
        };
        self.related_filter(card_id, &filter, side, None)
    }

    pub(in crate::tracker) fn deck_minion_pool(
        &self,
        card_id: &str,
        side: MatchSide,
        has_minion: Option<bool>,
    ) -> Option<DynamicRelatedVM> {
        let mut filter = self.rules.gen_pool_of(card_id)?.clone();
        match (strip_set_prefix(card_id), has_minion) {
            (crate::card_id::APEXIS_BLAST, Some(true)) => return None,
            (crate::card_id::YOGG_IN_THE_BOX, Some(false)) => filter.min_cost = Some(5),
            _ => (),
        }
        self.related_filter(card_id, &filter, side, None)
    }

    /// If the class tag was absent, two or more publicly identified offers can identify the class.
    pub(super) fn informant_offered_class(&self, source: i64, side: MatchSide) -> Option<&str> {
        let choice = self.cs.discover.as_ref()?;
        let player = self.related_player_id(side);
        if player <= 0
            || choice.player_id != Some(player)
            || choice.source_entity_id != Some(source)
            || choice.source_card_id.as_deref() != Some("CATA_614")
            || choice.cards.len() < 2
        {
            return None;
        }
        self.infer_informant_class(choice.cards.iter().map(|card| card.card_id.as_str()))
    }

    pub(in crate::tracker) fn infer_informant_class<'a>(
        &self,
        ids: impl IntoIterator<Item = &'a str>,
    ) -> Option<&str> {
        fn classes(card: &CardData) -> &[String] {
            card.classes
                .as_deref()
                .filter(|classes| !classes.is_empty())
                .unwrap_or(card.card_class.as_slice())
        }
        let mut spells = ids
            .into_iter()
            .map(|id| {
                self.cards
                    .get_by_alias(id)
                    .filter(|card| card.card_type.as_deref() == Some("SPELL"))
            })
            .peekable();
        let first = spells.next()??;
        spells.peek()?;
        let mut common: Vec<&str> = classes(first)
            .iter()
            .map(String::as_str)
            .filter(|class| !class.is_empty() && *class != "NEUTRAL")
            .collect();
        for card in spells {
            let offered_classes = classes(card?);
            common.retain(|class| offered_classes.iter().any(|candidate| candidate == class));
        }
        let [class] = common.as_slice() else {
            return None;
        };
        Some(*class)
    }

    pub(in crate::tracker) fn informant_pool(
        &self,
        filter: &GenPoolFilter,
        klass: &str,
        side: MatchSide,
    ) -> Option<DynamicRelatedVM> {
        let mut filter = filter.clone();
        filter.pool_classes = Some(vec![klass.to_owned()]);
        filter.class_only = None;
        self.related_filter("CATA_614", &filter, side, None)
    }

    pub(in crate::tracker) fn scion_rune_pool(
        &self,
        side: MatchSide,
        hero: &GenerationHero,
        gained: u8,
    ) -> Option<DynamicRelatedVM> {
        let id = crate::card_id::SCION_OF_INSIGHT;
        let class = hero.class.as_deref()?;
        let filter = GenPoolFilter {
            any_class: Some(true),
            any: Some(
                ["BLOOD", "FROST", "UNHOLY"]
                    .into_iter()
                    .map(|rune| GenPoolFilter {
                        rune: Some(rune.to_owned()),
                        ..GenPoolFilter::default()
                    })
                    .collect(),
            ),
            ..GenPoolFilter::default()
        };
        let mut pool = self.related_filter_for_hero(id, &filter, side, hero, None)?;
        // Firestone retries an empty themed Discover using the source's class.
        // The public keyword effects subsequently narrow that original offering pool.
        let eligible = |card: &CardData, class: &str| {
            card.classes
                .as_deref()
                .is_some_and(|classes| classes.iter().any(|c| c == "NEUTRAL"))
                || crate::tracker::related::card_is_other_class(card, class) != Some(true)
        };
        let has_class_card = pool.cards.iter().any(|c| {
            self.cards
                .get_by_alias(&c.card_id)
                .is_some_and(|card| eligible(card, class))
        });
        let source_class = (!has_class_card).then(|| self.cards.class_of(id)).flatten();
        let offering_class = source_class.as_deref().unwrap_or(class);
        pool.cards.retain(|c| {
            self.cards.get_by_alias(&c.card_id).is_some_and(|card| {
                eligible(card, offering_class)
                    && (gained == 0
                        || card.rune_cost.as_ref().is_some_and(|runes| {
                            let mask = u8::from(runes.blood > 0)
                                | (u8::from(runes.frost > 0) << 1)
                                | (u8::from(runes.unholy > 0) << 2);
                            mask == gained
                        }))
            })
        });
        self.restamp_uniform_pool_odds(id, &mut pool);
        Some(pool)
    }

    /// Expand the pool using the attack observed on the exact generator.
    pub(in crate::tracker) fn attack_generated_pool(
        &self,
        id: &str,
        attack: i64,
        side: MatchSide,
        hero: &GenerationHero,
    ) -> Option<DynamicRelatedVM> {
        if id == crate::card_id::ALAKIR_LORD_OF_STORMS {
            let filter = GenPoolFilter {
                card_type: Some("MINION".into()),
                any_class: Some(true),
                ..GenPoolFilter::default()
            };
            let mut pool = self.related_filter_for_hero(id, &filter, side, hero, None)?;
            let max_cost = pool.cards.iter().map(|card| card.cost).max()?;
            let cost = attack.min(max_cost).min(10);
            pool.cards.retain(|card| card.cost == cost);
            self.restamp_uniform_pool_odds(id, &mut pool);
            return Some(pool);
        }
        let mut filter = self.rules.gen_pool_of(id)?.clone();
        if filter.cost_state.take() != Some(GenPoolCostState::SourceAttack) {
            return None;
        }
        filter.cost = Some(attack);
        self.related_filter_for_hero(id, &filter, side, hero, None)
    }

    pub(in crate::tracker) fn ascent_spell_pool(
        &self,
        ascent: crate::tracker::session::AscentCost,
    ) -> Option<DynamicRelatedVM> {
        let id = crate::card_id::YOGG_ASCENT;
        let mut filter = self.rules.gen_pool_of(id)?.clone();
        let relative = filter.relative_cost.take()?;
        filter.cost = Some(ascent.preview_cost?.checked_add(relative.offset)?);
        let mut pool = self.related_filter(id, &filter, MatchSide::Opp, None)?;
        pool.title_key = Some(
            if ascent.observed.is_some() {
                "pop.ascentObservedPool"
            } else {
                "pop.ascentPrintedPool"
            }
            .to_owned(),
        );
        Some(pool)
    }

    pub(in crate::tracker) fn related_filter(
        &self,
        card_id: &str,
        filter: &GenPoolFilter,
        side: MatchSide,
        entity_id: Option<i64>,
    ) -> Option<DynamicRelatedVM> {
        let hero = self.generation_hero(self.related_player_id(side));
        self.related_filter_for_hero(card_id, filter, side, &hero, entity_id)
    }

    pub(in crate::tracker) fn related_filter_for_hero(
        &self,
        card_id: &str,
        filter: &GenPoolFilter,
        side: MatchSide,
        hero: &GenerationHero,
        entity_id: Option<i64>,
    ) -> Option<DynamicRelatedVM> {
        let starting_class = (card_id == crate::card_id::PRINCE_MALCHEZAAR)
            .then(|| self.class_of_player(self.related_player_id(side)))
            .flatten();
        let hero_class = starting_class.as_deref().or(hero.class.as_deref());
        self.related_filter_with_context(
            card_id,
            filter,
            GenPoolContext {
                faction_hero: hero.faction_hero,
                side,
                hero_class,
                pool_class: hero_class,
                opponent_class_at_birth: None,
                entity_id,
            },
        )
    }

    /// 每张复制都来自该次特定仪式公开召唤出的三个随从之一。
    pub(in crate::tracker) fn ritual_copy_pool(
        &self,
        actor: &CreatorPoolActor,
        hidden_hand: Option<i64>,
    ) -> Option<DynamicRelatedVM> {
        use crate::tracker::session::{CreatorPoolAction, PlayedPoolEvidence};
        let Some(CreatorPoolAction::Trigger(seq)) = actor.action.as_ref() else {
            return None;
        };
        let key = (actor.displayed_source?, *seq);
        let record = self.cs.history.opp_later_summons.get(&key)?;
        if actor.side != MatchSide::Opp
            || actor.displayed_source_card_id.as_deref()
                != Some(crate::card_id::RITUAL_OF_SUBJUGATION)
            || record.source != crate::card_id::RITUAL_OF_SUBJUGATION
            || record.cards.is_empty()
            || record.cards.len() > 3
        {
            return None;
        }
        let mut copies = record
            .cards
            .values()
            .map(|minion| self.cards.get_by_alias(&minion.card_id))
            .collect::<Option<Vec<_>>>()?;
        if let (Some(hand), Some(PlayedPoolEvidence::Creator { revealed, .. })) =
            (hidden_hand, self.cs.history.opp_play_pools.get(&key))
        {
            for (child, id) in revealed {
                if *child != hand {
                    let used = copies
                        .iter()
                        .position(|card| strip_set_prefix(&card.id) == strip_set_prefix(id))?;
                    copies.remove(used);
                }
            }
        }
        let mut cards = Vec::new();
        for copy in copies {
            if !cards.iter().any(|c: &hm_contract::types::CardLiteVM| {
                strip_set_prefix(&c.card_id) == strip_set_prefix(&copy.id)
            }) {
                let mut card = copy.to_lite();
                card.generation_cost = Some(1);
                cards.push(card);
            }
        }
        (!cards.is_empty()).then(|| DynamicRelatedVM {
            kind: DynamicRelatedKind::Genpool,
            title_key: Some("pop.ritualSummonedCopies".into()),
            cards,
            ..Default::default()
        })
    }

    pub(in crate::tracker) fn related_filter_for_birth(
        &self,
        card_id: &str,
        filter: &GenPoolFilter,
        actor: Option<&CreatorPoolActor>,
    ) -> Option<DynamicRelatedVM> {
        if strip_set_prefix(card_id) == crate::card_id::MERCH_SELLER
            && !matches!(
                actor?.action,
                Some(crate::tracker::session::CreatorPoolAction::Trigger(_))
            )
        {
            return None;
        }
        if strip_set_prefix(card_id) == crate::card_id::BLOODSCALP_STRATEGIST {
            let actor = actor?;
            if !matches!(
                actor.action,
                Some(crate::tracker::session::CreatorPoolAction::Play(_))
            ) || actor.hero.class.is_none()
            {
                return None;
            }
        }
        if matches!(
            filter.source,
            Some(GenPoolSource::OppDeck | GenPoolSource::Died)
        ) {
            let pool_source = if filter.source == Some(GenPoolSource::Died) {
                PoolSource::Died
            } else {
                PoolSource::OppDeck
            };
            return actor?
                .deck_candidates
                .as_ref()
                .map(|pool| self.birth_snapshot_related(pool, pool_source));
        }
        let filter = if card_id == crate::card_id::SANDS_OF_TIME && actor?.sands_of_time_rewound? {
            self.rules
                .gen_pool_of(crate::card_id::SANDS_OF_TIME_REWIND)?
        } else {
            filter
        };
        let cost_filter;
        let filter = if crate::card_id::discovers_at_resolved_cost(card_id)
            && matches!(
                filter.cost_state,
                Some(
                    GenPoolCostState::RemainingMana
                        | GenPoolCostState::ObservedOverheal
                        | GenPoolCostState::AffordableAfterSpell
                )
            ) {
            let mut bound = filter.clone();
            let value = actor?.discover_cost?;
            if bound.cost_state.take()?.is_upper_bound() {
                bound.max_cost = Some(value);
            } else {
                bound.cost = Some(value);
            }
            cost_filter = bound;
            &cost_filter
        } else {
            filter
        };
        let known_prince_cards = if card_id == crate::card_id::PRINCE_MALCHEZAAR {
            actor
                .and_then(|actor| Some((actor.displayed_source?, actor.action.as_ref()?.seq())))
                .and_then(|key| self.cs.history.opp_play_pools.get(&key))
                .and_then(|evidence| match evidence {
                    crate::tracker::session::PlayedPoolEvidence::Creator { revealed, .. } => {
                        Some(revealed)
                    }
                    _ => None,
                })
        } else {
            None
        };
        let distinct_filter = known_prince_cards.map(|revealed| {
            let mut distinct = filter.clone();
            distinct
                .exclude_ids
                .get_or_insert_with(Vec::new)
                .extend(revealed.values().cloned());
            distinct
        });
        let filter = distinct_filter.as_ref().unwrap_or(filter);
        let frozen_deck_filter = (filter.exclude_opponent_deck == Some(true)).then(|| {
            let mut frozen = filter.clone();
            frozen.exclude_opponent_deck = None;
            if let Some(spells) =
                actor.and_then(|actor| actor.opponent_deck_spells_at_birth.as_deref())
            {
                frozen
                    .exclude_ids
                    .get_or_insert_with(Vec::new)
                    .extend(spells.iter().cloned());
            }
            frozen
        });
        let filter = frozen_deck_filter.as_ref().unwrap_or(filter);
        let hero_class = actor.and_then(|actor| actor.hero.class.as_deref());
        let opponent_class_at_birth = if filter.source == Some(GenPoolSource::OppClass) {
            let actor = actor?;
            // These Firestone selectors prefer the initial class. A match with a hero
            // class change still needs direct game evidence to distinguish the two pools.
            if actor.opponent_class_changed
                && matches!(
                    strip_set_prefix(card_id),
                    "BRM_030" | "GIL_827" | "OG_330" | "WON_317"
                )
            {
                return None;
            }
            Some(actor.opponent_class.as_deref()?)
        } else {
            if hero_class.is_none() && gen_pool_needs_klass(filter) {
                return None;
            }
            None
        };
        self.related_filter_with_context(
            card_id,
            filter,
            GenPoolContext {
                faction_hero: actor.and_then(|actor| actor.hero.faction_hero),
                side: actor.map_or(MatchSide::Opp, |actor| actor.side),
                hero_class,
                pool_class: hero_class,
                opponent_class_at_birth,
                entity_id: None,
            },
        )
    }

    pub(in crate::tracker) fn zephrys_tours_related(
        &self,
        tours: &[&str],
    ) -> Option<DynamicRelatedVM> {
        let branches: Vec<_> = crate::card_id::ZEPHRYS_TOURS
            .into_iter()
            .filter(|(id, _)| tours.contains(id))
            .filter_map(|(id, label)| {
                let filter = self.rules.gen_pool_of(id)?;
                let cards = self.related_filter(id, filter, MatchSide::Me, None)?.cards;
                Some(DynamicRelatedBranchVM {
                    label: label.into(),
                    cards,
                    pool_source: None,
                    unknown_count: None,
                })
            })
            .collect();
        Some(DynamicRelatedVM {
            kind: DynamicRelatedKind::Genpool,
            cards: branches.first()?.cards.clone(),
            branches: Some(branches),
            ..DynamicRelatedVM::default()
        })
    }

    pub(in crate::tracker) fn is_opp_deck_gen_pool(&self, card_id: &str) -> bool {
        self.rules
            .gen_pool_of(card_id)
            .is_some_and(|filter| filter.source == Some(GenPoolSource::OppDeck))
    }

    pub(in crate::tracker) fn is_died_gen_pool(&self, card_id: &str) -> bool {
        self.rules
            .gen_pool_of(card_id)
            .is_some_and(|filter| filter.source == Some(GenPoolSource::Died))
    }

    pub(in crate::tracker) fn birth_pool_snapshot(
        &self,
        card_id: &str,
        side: MatchSide,
    ) -> Option<NightmareFuelPool> {
        let filter = self.rules.gen_pool_of(card_id)?;
        match filter.source {
            Some(GenPoolSource::OppDeck) => self.opp_deck_birth_candidates(card_id, side),
            Some(GenPoolSource::Died) => self.died_birth_candidates(card_id, side),
            _ => None,
        }
    }

    /// Snapshot eligible cards from the opposing deck at birth time (e.g. Nightmare Fuel,
    /// Psychic Conjurer, and all other `source: oppDeck` creators).
    pub(in crate::tracker) fn opp_deck_birth_candidates(
        &self,
        card_id: &str,
        side: MatchSide,
    ) -> Option<NightmareFuelPool> {
        let filter = self.rules.gen_pool_of(card_id)?;
        if filter.source != Some(GenPoolSource::OppDeck) {
            return None;
        }
        let deck_side = other_side(side);
        let partial = !self.deck_count_observed(deck_side)
            || self.unmodeled_own_deck_observed(deck_side)
            || self.related_deck_unknown(deck_side) > 0;
        let raw: Vec<CardData> = self
            .opposing_deck_candidates(deck_side)?
            .into_iter()
            .filter(|card| zone_matches_gen_pool(card, filter, None))
            .collect();
        let cards = exclude_gen_pool_self(card_id, filter, raw)
            .into_iter()
            .map(|card| card.id)
            .collect::<Box<[_]>>();
        (!cards.is_empty() || !partial).then_some(NightmareFuelPool { cards, partial })
    }

    /// Snapshot eligible friendly minions that died prior to birth (e.g. Raza the Resealed).
    pub(in crate::tracker) fn died_birth_candidates(
        &self,
        card_id: &str,
        side: MatchSide,
    ) -> Option<NightmareFuelPool> {
        if self.cs.play_timeline.has_gap() {
            return None;
        }
        let filter = self.rules.gen_pool_of(card_id)?;
        if filter.source != Some(GenPoolSource::Died) {
            return None;
        }
        let raw = self.grave_gen_pool(
            self.related_grave(side),
            filter,
            None,
            GraveKind::Died,
            side,
        );
        let cards = exclude_gen_pool_self(card_id, filter, raw)
            .into_iter()
            .map(|card| card.id)
            .collect::<Box<[_]>>();
        (!cards.is_empty()).then_some(NightmareFuelPool {
            cards,
            partial: false,
        })
    }

    pub(super) fn birth_snapshot_related(
        &self,
        pool: &NightmareFuelPool,
        pool_source: PoolSource,
    ) -> DynamicRelatedVM {
        DynamicRelatedVM {
            kind: DynamicRelatedKind::Genpool,
            pool_source: Some(pool_source),
            title_key: (pool_source == PoolSource::OppDeck && pool.partial)
                .then(|| "overlay.oppDeckKnown".into()),
            cards: pool
                .cards
                .iter()
                .filter_map(|id| self.cards.get_by_alias(id))
                .map(CardData::to_lite)
                .collect(),
            ..DynamicRelatedVM::default()
        }
    }

    /// A historical collection pool can be rebuilt from the generating player
    /// and the match catalog. Leave live zones and changing thresholds to their
    /// effect-specific recorders.
    pub(in crate::tracker) fn stable_play_creator_filter(
        &self,
        id: &str,
        entity: i64,
    ) -> Option<&GenPoolFilter> {
        self.shared_creator_filter(id, entity)
            .filter(|filter| stable_creator_source(id, filter))
    }

    /// Public identities remain attributable when a mode has no verified generation catalog.
    pub(in crate::tracker) fn observed_creator_filter(
        &self,
        id: &str,
        entity: i64,
    ) -> Option<&GenPoolFilter> {
        let mode = self.cs.meta.game_type.as_deref();
        if hm_contract::game_type::is_arena_type(mode)
            || hm_contract::game_type::GameType::TavernBrawl.is(mode)
            || hm_contract::game_type::GameType::Ranked.is(mode)
        {
            self.shared_creator_rule(id, entity)
                .filter(|filter| stable_creator_source(id, filter))
        } else {
            self.stable_play_creator_filter(id, entity)
        }
    }

    pub(in crate::tracker) fn moon_blessing_related(
        &self,
        actor: &CreatorPoolActor,
        birth: crate::tracker::session::MoonBlessingBirth,
    ) -> Option<DynamicRelatedVM> {
        if !self.supports_opponent_creator_pool() {
            return None;
        }
        let id = crate::card_id::MOON_BLESSING;
        let mut filter = self.rules.gen_pool_of(id)?.clone();
        filter.cost_state = None;
        filter.max_cost = Some(birth.remaining_mana?.checked_add(birth.imbue?)?);
        self.related_filter_for_birth(id, &filter, Some(actor))
    }

    pub(in crate::tracker) fn remaining_fabled_members(
        &self,
        source: i64,
        power: std::num::NonZeroI64,
    ) -> Option<Vec<&str>> {
        let families = self.rules.card_families()?;
        let mut seen = indexmap::IndexSet::new();
        let mut members = 0;
        for member in self
            .cs
            .murozond_members
            .values()
            .filter(|member| member.source == source && member.power == power)
        {
            members += 1;
            if member
                .original
                .as_deref()
                .is_some_and(|id| !seen.insert(id))
            {
                return None;
            }
        }
        let first = *seen.first()?;
        let group = families
            .murozond_bundles()
            .find(|group| group.iter().any(|id| id == first))?;
        if !seen
            .iter()
            .all(|&id| group.iter().any(|member| member == id))
            || seen.len() == group.len()
        {
            return None;
        }
        (members <= group.len()).then(|| {
            group
                .iter()
                .map(String::as_str)
                .filter(|id| !seen.contains(id))
                .collect()
        })
    }

    pub(in crate::tracker) fn murozond_related(
        &self,
        remaining: Option<Vec<&str>>,
    ) -> Option<DynamicRelatedVM> {
        let ids: Vec<&str> = match remaining {
            Some(ids) => ids,
            None => self
                .rules
                .card_families()?
                .murozond_bundles()
                .flatten()
                .map(String::as_str)
                .collect(),
        };
        let cards: Vec<_> = ids
            .into_iter()
            .filter_map(|id| self.cards.get_by_alias(id))
            .map(|card| card.to_lite())
            .collect();
        (!cards.is_empty()).then_some(DynamicRelatedVM {
            kind: DynamicRelatedKind::Genpool,
            cards,
            ..DynamicRelatedVM::default()
        })
    }

    pub(in crate::tracker) fn public_hand_birth_related(
        &self,
        actor: &CreatorPoolActor,
        source: &str,
        birth: crate::tracker::session::PublicHandBirth,
    ) -> Option<DynamicRelatedVM> {
        use crate::card_id::PublicHandEffect;

        if let PublicHandEffect::FabledBundle(power) = birth.effect {
            let remaining = power
                .zip(actor.displayed_source)
                .and_then(|(power, source)| self.remaining_fabled_members(source, power));
            return self.murozond_related(remaining);
        }
        if birth.effect == PublicHandEffect::RepeatableSpell {
            return None;
        }
        if let PublicHandEffect::Assembly { selected_half } = birth.effect {
            let range = self
                .supports_opponent_creator_pool()
                .then(|| {
                    self.assemble_related(source, actor.side, actor.hero.class.as_deref())
                        .flatten()
                })
                .flatten();
            let Some(half) = selected_half else {
                return range;
            };
            let donor = self.cards.get_by_dbf(birth.target_dbf?)?;
            let table = self.rules.assemble()?;
            let component = table.components.get(&donor.id)?;
            let mut pool = range.unwrap_or_else(|| DynamicRelatedVM {
                kind: DynamicRelatedKind::Genpool,
                assemble: Some(AssemblePoolVM {
                    game_build: table.game_build.clone(),
                    ..Default::default()
                }),
                ..Default::default()
            });
            pool.assemble
                .as_mut()?
                .components
                .insert(donor.id.clone(), component.clone());
            let branches = pool.branches.get_or_insert_with(Vec::new);
            branches.retain(|branch| branch.label != "assembleSecondary");
            branches.push(DynamicRelatedBranchVM {
                label: if half == 1 {
                    "assembleSelectedFirst"
                } else {
                    "assembleSelectedSecond"
                }
                .into(),
                cards: vec![donor.to_lite()],
                ..Default::default()
            });
            return Some(pool);
        }
        if birth.effect == PublicHandEffect::AmalgamTribe {
            let target = self.cards.get_by_dbf(birth.target_dbf?)?;
            return self.amalgam_related(source, actor.side, &actor.hero, [target.id.as_str()]);
        }
        if !self.supports_opponent_creator_pool() {
            return None;
        }
        let mut filter = self.rules.gen_pool_of(source)?.clone();
        match birth.effect {
            PublicHandEffect::OnyxiaMinion => {
                filter.cost_state = None;
                filter.cost = birth
                    .script_value
                    .filter(|value| matches!(value, 2 | 4 | 8));
                filter.cost?;
            }
            PublicHandEffect::FranticForgerSpell { remaining_mana } => {
                filter.cost_state = None;
                filter.max_cost = Some(remaining_mana);
            }
            _ => {}
        }
        self.related_filter_for_birth(source, &filter, Some(actor))
    }

    pub(in crate::tracker) fn ectoplasm_related(&self, ids: &[String]) -> Option<DynamicRelatedVM> {
        if ids.is_empty() {
            return None;
        }
        let cards: Vec<_> = ids
            .iter()
            .filter_map(|id| self.cards.get_by_alias(id))
            .map(|card| card.to_lite())
            .collect();
        let missing = (ids.len() - cards.len()) as i64;
        Some(DynamicRelatedVM {
            kind: DynamicRelatedKind::Genpool,
            title_key: Some("pop.ectoplasmSummons".into()),
            cards,
            unknown_count: (missing > 0).then_some(missing),
            ..DynamicRelatedVM::default()
        })
    }

    pub(super) fn related_filter_with_context(
        &self,
        card_id: &str,
        filter: &GenPoolFilter,
        context: GenPoolContext<'_>,
    ) -> Option<DynamicRelatedVM> {
        if crate::card_id::soot_spewer_had_no_battlecry(card_id, self.cs.meta.build_number) {
            return None;
        }
        if strip_set_prefix(card_id) == "OG_311"
            && crate::card_id::discover_stat_bonus(card_id, self.cs.meta.build_number)
                != Some([2, 2])
        {
            // The bundled Paladin-only pool cannot reconstruct the old Discover pool.
            // Public choices and subsequently revealed cards are tracked separately.
            return None;
        }
        if let Some(branches) = filter.branches.as_deref().filter(|b| !b.is_empty()) {
            let mut out: Vec<DynamicRelatedBranchVM> = Vec::new();
            for b in branches {
                // 单支展不开就整支不出（不是整块隐藏）：另一支还能看
                let Some(raw) = self.resolve_gen_pool_at(card_id, &b.filter, context, true) else {
                    continue;
                };
                // 隐藏身份的牌拿不准是否属于这一支：整支不出
                let branch_unknown = self.gen_pool_unknowns(&b.filter, context);
                if !branch_unknown.certainly_in(&b.filter) {
                    continue;
                }
                let cards = exclude_gen_pool_self(card_id, &b.filter, raw);
                let label = if context.side == MatchSide::Opp {
                    match b.label.as_str() {
                        "mine" => "opp".to_owned(),
                        "opp" => "mine".to_owned(),
                        _ => b.label.clone(),
                    }
                } else {
                    b.label.clone()
                };
                out.push(DynamicRelatedBranchVM {
                    label,
                    cards: cards.iter().map(CardData::to_lite).collect(),
                    // 分支各有来源（`TIME_432` 我方 / 对手牌库），不能丢
                    pool_source: b.filter.source.map(pool_source_of),
                    // 确定在这一支里的隐藏牌按支计：纠缠宿命的我方 / 对手牌库各自的背面牌归到各自的页签
                    unknown_count: branch_unknown.count(),
                });
            }
            let first = out.first()?.clone();
            // 只剩一支时整块的合计就是这一支的；多于一支时合计分不到某一支，不给（界面按支画背面牌）
            let unknown_count = match out.as_slice() {
                [single] => single.unknown_count,
                _ => None,
            };
            return Some(DynamicRelatedVM {
                kind: DynamicRelatedKind::Genpool,
                cards: first.cards,
                pool_source: first.pool_source,
                branches: Some(out),
                unknown_count,
                ..DynamicRelatedVM::default()
            });
        }
        let raw = self.resolve_gen_pool_at(card_id, filter, context, true)?;
        let unknown = self.gen_pool_unknowns(filter, context);
        if !unknown.certainly_in(filter) {
            return None;
        }
        let cards = exclude_gen_pool_self(card_id, filter, raw);
        let cards = if filter.source == Some(GenPoolSource::Died)
            && matches!(
                strip_set_prefix(card_id),
                "BE_017t5"
                    | "CFM_621t37"
                    | "CFM_621t38"
                    | "CFM_621t39"
                    | "EDR_892"
                    | "ETC_208"
                    | "TLC_106"
                    | "TLC_818"
                    | "TOY_607"
                    | crate::card_id::AZURE_OATHSTONE
            ) {
            self.death_entity_cards(context.side, &cards)
        } else {
            cards.iter().map(CardData::to_lite).collect()
        };
        Some(self.stamp_uniform_pool_odds(
            card_id,
            DynamicRelatedVM {
                kind: DynamicRelatedKind::Genpool,
                cards,
                pool_source: filter.source.map(pool_source_of),
                unknown_count: unknown.count(),
                ..DynamicRelatedVM::default()
            },
        ))
    }

    /// `root` 表示可以判空并回退到来源职业。常规 `any` 按并集判空，烟雾弹的连击选项单独判空。
    pub(super) fn resolve_gen_pool_at(
        &self,
        card_id: &str,
        filter: &GenPoolFilter,
        context: GenPoolContext<'_>,
        root: bool,
    ) -> Option<Vec<CardData>> {
        let GenPoolContext {
            side: query_side,
            pool_class: klass,
            entity_id,
            ..
        } = context;
        if self.battlecry_source_left_hand(card_id, filter, query_side, entity_id) {
            return None;
        }
        if let Some(relative) = &filter.relative_cost {
            let transformed = entity_id
                .filter(|id| {
                    query_side == MatchSide::Opp && !self.is_retained_opp_deck_query(*id, card_id)
                })
                .and_then(|id| self.cs.opp_hand.get(&id)?.cost_transform)
                .filter(|change| change.effect.card_id() == card_id);
            let mut costs = if let Some(change) = transformed {
                if !self.known_hand_transform_cost(change) {
                    return None;
                }
                vec![(change.previous_cost?, relative.offset)]
            } else if let Some(costs) = self.relative_pool_costs(relative, query_side, entity_id) {
                costs
            } else if query_side == MatchSide::Opp {
                let min_cost = relative.opp_fallback_min_cost?;
                let mut base = filter.clone();
                base.relative_cost = None;
                base.min_cost = Some(base.min_cost.map_or(min_cost, |prev| prev.max(min_cost)));
                return self.resolve_gen_pool_at(card_id, &base, context, root);
            } else {
                return None;
            };
            let build = self.cs.meta.build_number.filter(|&n| n > 0);
            if card_id == "RLK_545" {
                build?;
                for (_, offset) in &mut costs {
                    *offset = self.transform_offset(card_id, *offset);
                }
            }
            if card_id == "TTN_485"
                && build.is_none_or(|n| n < 219_846)
                && costs
                    .iter()
                    .any(|(input, offset)| input.saturating_add(*offset) > 10)
            {
                return None;
            }
            let mut base = filter.clone();
            base.relative_cost = None;
            let cards = self.resolve_gen_pool_at(card_id, &base, context, root)?;
            return crate::tracker::relative_pools::restrict_costs(cards, costs, relative);
        }
        if let Some(state) = filter.cost_state {
            let mut resolved = filter.clone();
            let value = self.gen_pool_state_cost(card_id, state, query_side, entity_id)?;
            // 「可用的」类状态是上限（消耗 ≤ 值），其余是精确费用
            if state.is_upper_bound() {
                resolved.max_cost = Some(value);
            } else {
                resolved.cost = Some(value);
            }
            resolved.cost_state = None;
            return self.resolve_gen_pool_at(card_id, &resolved, context, root);
        }
        // 分支过滤器只能由 `gen_pool_related` 展开，递归到这里说明规则表写错了
        if filter.branches.as_deref().is_some_and(|b| !b.is_empty()) {
            return None;
        }
        if filter.uncast_spell_school == Some(true) {
            let schools = self.uncast_spell_schools(query_side)?;
            let mut base = filter.clone();
            base.uncast_spell_school = None;
            let mut cards = self.resolve_gen_pool_at(card_id, &base, context, root)?;
            // 在合法池上做上下文过滤，不把耗尽的派系展开成 any=[]（空 OR 会放宽）。
            cards.retain(|c| {
                c.card_type.as_deref() == Some("SPELL")
                    && c.spell_school
                        .as_deref()
                        .is_some_and(|school| schools.contains(&school))
            });
            return Some(cards);
        }
        if filter.unplayed_minion_type == Some(true) {
            let open = self.unplayed_minion_types(query_side)?;
            let mut base = filter.clone();
            base.unplayed_minion_type = None;
            let mut cards = self.resolve_gen_pool_at(card_id, &base, context, root)?;
            // ALL 类型恒入池；单 / 双类型随从有一种类型还能让计数增加就入池（HDT `MountainMap`）
            cards.retain(|c| {
                c.card_type.as_deref() == Some("MINION")
                    && c.races.as_deref().unwrap_or(&[]).iter().any(|race| {
                        let race = race.to_uppercase();
                        race == "ALL" || open.contains(&race.as_str())
                    })
            });
            return Some(cards);
        }
        if filter.any.as_deref().is_some_and(|a| !a.is_empty()) {
            let cards = self.any_gen_pool(card_id, filter, context, root)?;
            if root {
                if let Some(klass) = discover_source_class_on_empty_pool(
                    &*self.cards,
                    card_id,
                    filter,
                    klass,
                    &cards,
                ) {
                    return self.any_gen_pool(
                        card_id,
                        filter,
                        GenPoolContext {
                            pool_class: Some(klass),
                            ..context
                        },
                        false,
                    );
                }
            }
            return Some(cards);
        }
        let cards = self.resolve_gen_pool_leaf(card_id, filter, context, root)?;
        if self.observed_leaf_uncertain(card_id, filter, context, &cards) {
            return None;
        }
        Some(cards)
    }

    /// 叶子池：`any` 与各类包装都已展开，按 `source` 取材。
    pub(super) fn resolve_gen_pool_leaf(
        &self,
        card_id: &str,
        filter: &GenPoolFilter,
        context: GenPoolContext<'_>,
        root: bool,
    ) -> Option<Vec<CardData>> {
        let GenPoolContext {
            side: query_side,
            pool_class: klass,
            ..
        } = context;
        let source = filter.source.unwrap_or(GenPoolSource::Collectible);
        let source_side = relative_source_side(source, query_side);
        // 逐叶处理职业条件：历史/牌库中的「其他职业」也需要我方职业，
        // 未知时不能把无法判断伪装成空池。OppClass 在下方独立解析对手职业。
        if source != GenPoolSource::OppClass && klass.is_none() && gen_pool_needs_klass(filter) {
            return None;
        }
        if let Some(non_initial) = filter.not_in_initial_deck {
            return non_initial
                .then(|| self.origin_history_cards(source_side, card_id, filter))
                .flatten();
        }
        // 精确 id 集（含不可收藏 token）：走 `get`，不走卡池与格式裁剪
        if let Some(ids) = filter.ids.as_deref().filter(|i| !i.is_empty()) {
            if source == GenPoolSource::Collectible {
                // 写了职业条件（幼虫“另一职业”、米米尔隆“本方职业 + 中立”）才逐张按职业筛，否则整集照列；
                // 职业未知时上方 `gen_pool_needs_klass` 已整块不出，不会把整集当确定候选列出来
                let class_bound = filter.exclude_player_class == Some(true)
                    || filter.class_only == Some(true)
                    || filter.player_class_or_neutral == Some(true)
                    || filter
                        .pool_classes
                        .as_deref()
                        .is_some_and(|c| !c.is_empty());
                let cards = ids
                    .iter()
                    .filter_map(|id| self.cards.get(id).cloned())
                    .filter(|c| {
                        !class_bound
                            || card_matches_gen_pool_class(&gen_pool_card_of(c), filter, klass)
                    })
                    .collect();
                return Some(sort_gen_pool(cards));
            }
        }
        match source {
            GenPoolSource::Deck | GenPoolSource::OppDeck => {
                let candidates = if source == GenPoolSource::OppDeck {
                    self.opposing_deck_candidates(source_side)?
                } else {
                    self.related_deck_cards(source_side)?
                };
                let cards = candidates
                    .into_iter()
                    .filter(|c| zone_matches_gen_pool(c, filter, klass))
                    .collect();
                Some(sort_gen_pool(refine_died_gen_pool(cards, filter)))
            }
            GenPoolSource::Hand => {
                self.hand_gen_pool(filter, klass, source_side, context.entity_id)
            }
            // 缺口期间的触发 / 打出 / 施放没有记录，聚合集合不完整；时间线按缺口下限单独判定。
            GenPoolSource::SecretsTriggered => (!self.cs.play_timeline.has_gap()).then(|| {
                self.zone_pool_by_id(
                    self.cs
                        .history
                        .secret_triggers
                        .get(&self.related_player_id(source_side))
                        .into_iter()
                        .flat_map(|cards| cards.keys().map(String::as_str)),
                    filter,
                    klass,
                )
            }),
            GenPoolSource::Played | GenPoolSource::OppPlayed => {
                if filter.needs_play_timeline() {
                    return self.timeline_cards(source_side, card_id, filter, klass);
                }
                (!self.cs.play_timeline.has_gap()).then(|| {
                    self.zone_pool_by_id(
                        played_ids(self.related_played(source_side)),
                        filter,
                        klass,
                    )
                })
            }
            GenPoolSource::Cast | GenPoolSource::OppCast => {
                if filter.needs_play_timeline() {
                    return self.timeline_cards(source_side, card_id, filter, klass);
                }
                self.cast_gen_pool(card_id, filter, klass, source_side)
            }
            // 缺口期间的阵亡与弃牌没有完整记录；快照仅能补部分在场实体，不能当完整墓地。
            GenPoolSource::Died | GenPoolSource::OppDied => (!self.cs.play_timeline.has_gap())
                .then(|| {
                    self.grave_gen_pool(
                        self.related_grave(source_side),
                        filter,
                        klass,
                        GraveKind::Died,
                        query_side,
                    )
                }),
            GenPoolSource::Discarded => (!self.cs.play_timeline.has_gap()).then(|| {
                self.grave_gen_pool(
                    self.related_grave(source_side),
                    filter,
                    klass,
                    GraveKind::Discarded,
                    query_side,
                )
            }),
            GenPoolSource::StartingHand => self.starting_hand_gen_pool(filter, klass, source_side),
            GenPoolSource::OppClass | GenPoolSource::Collectible | GenPoolSource::Past => {
                self.class_gen_pool(card_id, filter, context, root)
            }
        }
    }

    /// 起手池（R22 N2）：调度结束后的手牌，不含幸运币，含这张牌自己（`card-support-questions.md` “本轮已自行确定”）。
    /// 只看己方；调度还没结束、或起手里有身份始终未知的牌时不出。
    pub(super) fn starting_hand_gen_pool(
        &self,
        filter: &GenPoolFilter,
        klass: Option<&str>,
        side: MatchSide,
    ) -> Option<Vec<CardData>> {
        let capture = &self.cs.mulligan_capture;
        if side == MatchSide::Opp || !capture.is_frozen() || capture.has_unknown_identity() {
            return None;
        }
        let hands = capture.hands()?;
        Some(self.zone_pool_by_id(hands.final_hand.iter().map(String::as_str), filter, klass))
    }

    /// `any` 子池的并集，相对过滤器施加在并集上。子池全部展不开（无卡组 /
    /// 职业未知）→ 隐藏，不显示空池。
    pub(super) fn any_gen_pool(
        &self,
        card_id: &str,
        filter: &GenPoolFilter,
        context: GenPoolContext<'_>,
        root: bool,
    ) -> Option<Vec<CardData>> {
        let mut seen: IndexMap<String, CardData> = IndexMap::new();
        let mut resolved = false;
        for sub in filter.any.iter().flatten() {
            let merged = filter.merged_for_any_branch(sub);
            // 烟雾弹在实盘中会向德鲁伊同时提供潜行者/萨满连击随从与本职业选项。
            let retry_combo = root
                && strip_set_prefix(card_id) == "FIR_920"
                && merged.mechanic.as_deref() == Some("COMBO");
            let Some(part) = self.resolve_gen_pool_at(card_id, &merged, context, retry_combo)
            else {
                // 展不开的子池照常跳过；在补充事实上拿不准的子池让整个并集拿不准
                if retry_combo || self.gen_pool_uncertain(card_id, &merged, context) {
                    return None;
                }
                continue;
            };
            resolved = true;
            for c in part {
                seen.insert(c.id.clone(), c);
            }
        }
        resolved.then(|| sort_gen_pool(refine_died_gen_pool(seen.into_values().collect(), filter)))
    }

    /// Use the Arena season only when the card DB can vouch for its rotation.
    pub(in crate::tracker) fn has_arena_generation_sets(&self) -> bool {
        hm_contract::game_type::is_arena_type(self.cs.meta.game_type.as_deref())
            && self
                .cards
                .arena_set_legality_at_build("CORE", self.cs.meta.build_number)
                == Some(true)
    }

    pub(in crate::tracker) fn collectible_gen_format(
        &self,
        filter: &GenPoolFilter,
    ) -> Option<CardPoolFormat> {
        match filter.format {
            Some(GenPoolFormat::Standard) => Some(CardPoolFormat::Standard),
            Some(GenPoolFormat::Wild) => Some(CardPoolFormat::Wild),
            None if hm_contract::game_type::is_arena_type(self.cs.meta.game_type.as_deref()) => {
                self.has_arena_generation_sets()
                    .then_some(CardPoolFormat::Arena)
            }
            None => Some(self.constructed_format()),
        }
    }

    /// 收藏 / 过去系列 / 对手职业池。
    pub(super) fn class_gen_pool(
        &self,
        card_id: &str,
        filter: &GenPoolFilter,
        context: GenPoolContext<'_>,
        root: bool,
    ) -> Option<Vec<CardData>> {
        let bound_filter = (filter.exclude_starting_deck == Some(true)).then(|| {
            let mut bound = filter.clone();
            bound.exclude_starting_deck = None;
            let excluded = bound.exclude_ids.get_or_insert_with(Vec::new);
            if let Some(deck) = self.start_deck(context.side) {
                excluded.extend(deck.ids);
            }
            excluded.extend(
                self.observed_start_deck_cards(context.side)
                    .map(str::to_owned),
            );
            bound
        });
        let filter = bound_filter.as_ref().unwrap_or(filter);
        let deck_filter = (filter.exclude_opponent_deck == Some(true)).then(|| {
            let mut bound = filter.clone();
            bound.exclude_opponent_deck = None;
            bound
                .exclude_ids
                .get_or_insert_with(Vec::new)
                .extend(self.confirmed_opponent_deck_spells(context.side));
            bound
        });
        let filter = deck_filter.as_ref().unwrap_or(filter);
        let source = filter.source.unwrap_or(GenPoolSource::Collectible);
        let opp_klass;
        let pool_klass = if source == GenPoolSource::OppClass {
            opp_klass = self.opponent_pool_class(context);
            // 对手职业未知：不猜 → 隐藏
            opp_klass.as_deref()?
        } else {
            context.pool_class.unwrap_or_default()
        };
        let pool_klass = (!pool_klass.is_empty()).then_some(pool_klass);
        let get_pool = |klass| {
            let cards = if source == GenPoolSource::Past {
                self.cards.past_pool(&filter.without_source(), klass)
            } else {
                let filter = filter.collectible_filter_at_build(self.cs.meta.build_number)?;
                let format = self.collectible_gen_format(&filter)?;
                // 成员在补充事实上拿不准：整块不出，也不当空池去回退
                (self.cards.collectible_pool_unknown(&filter, format, klass) == 0)
                    .then(|| self.cards.collectible_pool(&filter, format, klass))
            };
            cards.map(|cards| self.start_deck_admitted(cards, context))
        };
        let cards = get_pool(pool_klass)?;
        if root {
            if let Some(fallback) = discover_source_class_on_empty_pool(
                &*self.cards,
                card_id,
                filter,
                pool_klass,
                &cards,
            ) {
                return get_pool(Some(fallback));
            }
        }
        Some(cards)
    }

    pub(super) fn opponent_pool_class(&self, context: GenPoolContext<'_>) -> Option<String> {
        context
            .opponent_class_at_birth
            .map(str::to_owned)
            .or_else(|| {
                self.current_pool_hero_class(self.related_player_id(other_side(context.side)))
            })
    }

    /// 起始牌库同组（`card-support-questions.md` Q24，按 Firestone）：生成方起始牌库里没有同组的牌时，
    /// 克苏恩、迦拉克隆、灌注、兆示、星际派系的牌不进普通随机生成池。
    /// 开局复制牌的公开身份补充牌表；无牌表时也使用打出的起始牌及生成方职业。
    pub(super) fn start_deck_admitted(
        &self,
        mut cards: Vec<CardData>,
        context: GenPoolContext<'_>,
    ) -> Vec<CardData> {
        let Some(tables) = self.rules.start_deck() else {
            return cards;
        };
        let side = context.side;
        let open = tables.open_with_observed(
            self.start_deck(side).as_ref(),
            context.hero_class,
            context.faction_hero,
            self.observed_start_deck_cards(side),
            self.observed_setup_deck_copies(side),
        );
        cards.retain(|c| tables.admits(&open, &c.id));
        cards
    }

    /// 生成方的起始牌库：我方取绑定卡组码的初始牌表（含并进主牌的备牌区）；对手只在用户导入了卡组码时知道。
    pub(in crate::tracker) fn start_deck(&self, side: MatchSide) -> Option<StartDeck> {
        let entries: Vec<&crate::tracker::model::DeckEntry> = match side {
            MatchSide::Me => self.deck.values().collect(),
            MatchSide::Opp if self.cs.history.opp_deck_imported => {
                self.cs.history.opp_deck.values().collect()
            }
            MatchSide::Opp => Vec::new(),
        };
        if entries.is_empty() {
            return None;
        }
        let mut deck = StartDeck::default();
        for entry in entries.into_iter().filter(|e| e.initial > 0) {
            match self.cards.get_by_dbf(entry.dbf_id) {
                Some(card) => {
                    deck.ids.insert(card.id.clone());
                }
                None => deck.unlisted = true,
            }
        }
        Some(deck)
    }

    /// 这张牌的补充事实未知：卡面上没有补充标签不代表它没有。
    pub(super) fn facts_unknown(&self, card: &CardData) -> bool {
        self.cards.mechanic_facts(&card.id) == MechanicFacts::Unknown
    }

    /// 对局内集合（打出 / 施放 / 手牌 / 牌库 / 墓地 / 奥秘触发 / 不在起始套牌）的叶子池在补充事实上拿不准：
    /// 过滤器点名补充标签时，去掉这些条件与集合相对条件再取一次；多出来的未知牌、或带排除 / 相对条件时出现的任何未知牌，
    /// 在不在池里都说不准。收藏 / 过去系列 / 对手职业池由卡库按同一口径判。
    pub(super) fn observed_leaf_uncertain(
        &self,
        card_id: &str,
        filter: &GenPoolFilter,
        context: GenPoolContext<'_>,
        strict: &[CardData],
    ) -> bool {
        if !is_observed_leaf(filter) || !gen_pool_names_supplement(filter) {
            return false;
        }
        let relaxed = without_supplement_conditions(filter);
        let Some(loose) = self.resolve_gen_pool_leaf(card_id, &relaxed, context, false) else {
            return true;
        };
        let any_unknown = filter
            .exclude_mechanic
            .as_deref()
            .is_some_and(is_supplement_mechanic)
            || gen_pool_has_set_keys(filter);
        loose
            .iter()
            .any(|c| self.facts_unknown(c) && (any_unknown || !strict.iter().any(|s| s.id == c.id)))
    }

    /// `any` 的一支展不开时，分清是展不开（照常跳过）还是在补充事实上拿不准。外层包装（相对费用、
    /// 费用状态、未施放派系、未打出类型）只会再收窄结果，去掉后判更保守。
    /// 收藏 / 对手职业叶子不看过滤器是否点名补充标签：普通生成的隐含排除也取决于补充事实。
    pub(super) fn gen_pool_uncertain(
        &self,
        card_id: &str,
        filter: &GenPoolFilter,
        context: GenPoolContext<'_>,
    ) -> bool {
        if let Some(any) = filter.any.as_deref().filter(|a| !a.is_empty()) {
            return any.iter().any(|sub| {
                self.gen_pool_uncertain(card_id, &filter.merged_for_any_branch(sub), context)
            });
        }
        let leaf = GenPoolFilter {
            relative_cost: None,
            cost_state: None,
            uncast_spell_school: None,
            unplayed_minion_type: None,
            exclude_starting_deck: None,
            exclude_opponent_deck: None,
            ..filter.clone()
        };
        if is_observed_leaf(&leaf) {
            return self
                .resolve_gen_pool_leaf(card_id, &leaf, context, false)
                .is_some_and(|strict| {
                    self.observed_leaf_uncertain(card_id, &leaf, context, &strict)
                });
        }
        let source = leaf.source.unwrap_or(GenPoolSource::Collectible);
        let klass = context.pool_class;
        if source != GenPoolSource::OppClass && klass.is_none() && gen_pool_needs_klass(&leaf) {
            return false;
        }
        if source == GenPoolSource::Past {
            // 过去池只在系列范围未知或有牌补充事实未知时展不开；狂野收藏池按卡名扣掉已确定的同名牌，判不出这里的未知
            return self
                .cards
                .past_pool(&leaf.without_source(), klass.filter(|k| !k.is_empty()))
                .is_none();
        }
        if leaf.ids.as_deref().is_some_and(|ids| !ids.is_empty()) {
            return false;
        }
        let opp_klass =
            (source == GenPoolSource::OppClass).then(|| self.opponent_pool_class(context));
        let pool_klass = match &opp_klass {
            Some(None) => return false,
            Some(Some(k)) => Some(k.as_str()),
            None => klass,
        };
        let Some(format) = self.collectible_gen_format(&leaf) else {
            return true;
        };
        let Some(filter) = leaf.collectible_filter_at_build(self.cs.meta.build_number) else {
            return true;
        };
        self.cards
            .collectible_pool_unknown(&filter, format, pool_klass.filter(|k| !k.is_empty()))
            > 0
    }

    /// 本局成功施放的法术集合（不含被反制的打出）。
    pub(super) fn cast_gen_pool(
        &self,
        card_id: &str,
        filter: &GenPoolFilter,
        klass: Option<&str>,
        source_side: MatchSide,
    ) -> Option<Vec<CardData>> {
        if self.cs.play_timeline.has_gap() {
            return None;
        }
        let (played, countered, unconfirmed) = if source_side == MatchSide::Me {
            (
                &self.cs.played.mine,
                &self.cs.history.countered_played.mine,
                &self.cs.history.unconfirmed_spells.mine,
            )
        } else {
            (
                &self.cs.played.opp,
                &self.cs.history.countered_played.opp,
                &self.cs.history.unconfirmed_spells.opp,
            )
        };
        let successful = |id: &str| {
            played
                .get(id)
                .copied()
                .unwrap_or(0)
                .saturating_sub(countered.get(id).copied().unwrap_or(0))
                .saturating_sub(unconfirmed.get(id).copied().unwrap_or(0))
        };
        // An unfinished cast can add a new identity to this set. Do not
        // present the known subset as a complete pool; a duplicate of
        // an already confirmed identity cannot change the candidate set.
        if unconfirmed.iter().any(|(id, count)| {
            *count > 0
                && successful(id) <= 0
                && self.cards.get_by_alias(id).is_none_or(|card| {
                    zone_matches_gen_pool(card, filter, klass)
                        && (filter.exclude_self == Some(false)
                            || strip_set_prefix(&card.id) != strip_set_prefix(card_id))
                })
        }) {
            return None;
        }
        let ids = played.iter().filter_map(|(id, _)| {
            (successful(id) > 0
                && self
                    .cards
                    .get_by_alias(id)
                    .is_some_and(|c| c.card_type.as_deref() == Some("SPELL")))
            .then_some(id.as_str())
        });
        Some(self.zone_pool_by_id(ids, filter, klass))
    }

    /// 本局尚未成功施放的七种派系。历史有缺口，或待结算的施法可能消耗一个
    /// 仍未施放的派系（卡库查不到的牌派系未知）时无从判定。
    pub(in crate::tracker) fn uncast_spell_schools(
        &self,
        side: MatchSide,
    ) -> Option<Vec<&'static str>> {
        if self.cs.play_timeline.has_gap() {
            return None;
        }
        let (schools, unconfirmed) = match side {
            MatchSide::Me => (
                &self.cs.history.spell_schools.mine,
                &self.cs.history.unconfirmed_spells.mine,
            ),
            MatchSide::Opp => (
                &self.cs.history.spell_schools.opp,
                &self.cs.history.unconfirmed_spells.opp,
            ),
        };
        let uncast: Vec<&'static str> = UNCAST_SPELL_SCHOOLS
            .into_iter()
            .filter(|school| schools.get(*school).copied().unwrap_or(0) <= 0)
            .collect();
        let pending = unconfirmed.iter().any(|(id, count)| {
            *count > 0
                && self.cards.get_by_alias(id).is_none_or(|card| {
                    card.spell_school
                        .as_deref()
                        .is_some_and(|school| uncast.contains(&school))
                })
        });
        (!pending).then_some(uncast)
    }

    /// 本局还能让“不同随从类型”数增加的类型（`card-support-questions.md` Q19，与万灵节计数同一套最大匹配）。
    /// 打出历史有缺口、或有打出的牌卡库查不到时无从判定。
    pub(super) fn unplayed_minion_types(&self, side: MatchSide) -> Option<Vec<&'static str>> {
        if self.cs.play_timeline.has_gap() {
            return None;
        }
        let (played, countered) = match side {
            MatchSide::Me => (&self.cs.played.mine, &self.cs.history.countered_played.mine),
            MatchSide::Opp => (&self.cs.played.opp, &self.cs.history.countered_played.opp),
        };
        crate::tracker::counters::open_minion_types(played, countered, self.cards.as_ref())
    }

    /// 战吼专属的状态费用 / 相对费用池（`battlecryOnly: true`）只对还在手里的来源实体成立：来源离手后战吼
    /// 已经结算（在场 / 阵亡 / 成了英雄），当前的手牌数 / 攻击 / 武器 / 同伴费用都不再是当时的输入，照
    /// `RemainingMana` 分支的口径不出。不带实体的查询（卡组列表 / 发现候选）按“若现在打出”
    /// 预览，不受影响；亡语 / 持续效果会再读状态的牌（`battlecryOnly: false` 或不写）也不受影响。
    pub(super) fn battlecry_source_left_hand(
        &self,
        card_id: &str,
        filter: &GenPoolFilter,
        side: MatchSide,
        entity_id: Option<i64>,
    ) -> bool {
        if filter.battlecry_only != Some(true)
            || (filter.cost_state.is_none() && filter.relative_cost.is_none())
        {
            return false;
        }
        let Some(entity) = entity_id else {
            return false;
        };
        let in_hand = match side {
            MatchSide::Me => self.cs.my_hand.contains_key(&entity),
            MatchSide::Opp => self.cs.opp_hand.get(&entity).is_some_and(|h| {
                self.projected_opp_hand_card_id(h).is_some()
                    || (h
                        .cost_transform
                        .is_some_and(|c| c.effect.card_id() == card_id)
                        && !self.is_retained_opp_deck_query(entity, card_id))
            }),
        };
        !in_hand
    }

    /// 某方当前剩余法力 = `RESOURCES` + `TEMP_RESOURCES` − `RESOURCES_USED`；三项任一没观测到就是未知（`None`），
    /// 不拿 0 补（重连 / 中途接入后的玩家标签由全量快照重发，等它）。
    pub(super) fn remaining_mana_of(&self, player: i64) -> Option<i64> {
        self.cs
            .mana
            .get(&player)?
            .checked_add(*self.cs.temp_mana.get(&player)?)?
            .checked_sub(*self.cs.mana_used.get(&player)?)
    }

    pub(super) fn gen_pool_state_cost(
        &self,
        card_id: &str,
        state: GenPoolCostState,
        side: MatchSide,
        entity_id: Option<i64>,
    ) -> Option<i64> {
        let player = self.related_player_id(side);
        if player <= 0 {
            return None;
        }
        match state {
            GenPoolCostState::ObservedOverheal => None,
            GenPoolCostState::UnexpectedResultsCost | GenPoolCostState::SpellDamagePlusOne => {
                if let Some(entity) = entity_id {
                    let in_hand = match side {
                        MatchSide::Me => self.cs.my_hand.contains_key(&entity),
                        MatchSide::Opp => self
                            .cs
                            .opp_hand
                            .get(&entity)
                            .is_some_and(|h| self.projected_opp_hand_card_id(h).is_some()),
                    };
                    if !in_hand {
                        return None;
                    }
                }
                let base = *self.cs.spell_power.get(&player)?;
                let temporary = self
                    .cs
                    .temporary_spell_power
                    .get(&player)
                    .copied()
                    .or_else(|| (!self.cs.play_timeline.has_gap()).then_some(0))?;
                // 22.6 起明确计入临时法伤。更早或构建未知时保留实际召唤。
                if temporary != 0
                    && self
                        .cs
                        .meta
                        .build_number
                        .is_none_or(|build| build < 133_923)
                {
                    return None;
                }
                let base_cost = if state == GenPoolCostState::SpellDamagePlusOne {
                    1_i64
                } else {
                    2_i64
                };
                base_cost
                    .checked_add(base)?
                    .checked_add(temporary)
                    .filter(|cost| *cost >= 0)
            }
            GenPoolCostState::BwonsamdiBoons => {
                if self.cs.play_timeline.has_gap() {
                    return None;
                }
                let boons = self
                    .cs
                    .effects
                    .values()
                    .filter(|effect| {
                        effect.controller == player
                            && crate::card_id::is_bwonsamdi_player_boon(&effect.card_id)
                    })
                    .count();
                Some(4 + 2 * i64::try_from(boons).ok()?)
            }
            GenPoolCostState::Leyline => {
                self.cs.leyline_effect_increase.get(&player)?.checked_add(6)
            }
            // 「可用的」上限（`card-support-questions.md` Q9；Firestone 19.3.2 frantic-forger.ts）：
            // 剩余法力 − 造假者自身费用，最低 0（`Math.max(0, manaLeft - forgerCost)`）；剩余法力未知时不猜。
            GenPoolCostState::RemainingManaAfterSource => {
                let remaining = self.remaining_mana_of(player)?;
                // 来源费用：指定实体的当前费用，否则查询卡的印刷费用（Firestone 同样回退到卡库费用）
                let source_cost = entity_id
                    .and_then(|entity| self.cs.entity_cost.get(&entity).copied())
                    .or_else(|| self.cards.get_by_alias(card_id).map(|c| c.cost))?;
                // 造假者只在手里时才有「打出后剩多少」可算
                let entity = entity_id?;
                let in_hand = match side {
                    MatchSide::Me => self.cs.my_hand.contains_key(&entity),
                    MatchSide::Opp => self
                        .cs
                        .opp_hand
                        .get(&entity)
                        .is_some_and(|hand| self.projected_opp_hand_card_id(hand).is_some()),
                };
                if !in_hand {
                    return None;
                }
                Some(remaining.saturating_sub(source_cost).max(0))
            }
            // 月亮的祝福（Firestone 19.3.2 blessing-of-the-moon.ts）：`manaLeft − heroPowerCost + imbueLevel`，
            // **不钳零**——技能付不起时上限为负、池为空，整块不出，不列 0 费牧师牌。
            // 技能费用读在场英雄技能实体的当前 `COST`（`hero_power_entity` → `entity_cost`），不退回印刷费 2：
            // 技能被改费时印刷费推出的上限是猜的；没有在场技能 / 它的费用未知 → 不出。
            // 灌注层数缺省 0：`IMBUES_THIS_GAME` 是玩家标签，开局 / 重连全量快照都会给出，没给就是 0 层。
            GenPoolCostState::HeroPowerManaWithImbue => {
                let hero_power = *self.cs.hero_power_entity.get(&player)?;
                // 指名了别的实体（不是在场的那只技能）不出；指名在场技能本身照常
                if entity_id.is_some_and(|entity| entity != hero_power) {
                    return None;
                }
                let hero_power_cost = *self.cs.entity_cost.get(&hero_power)?;
                let imbue = self.cs.imbue.get(&player).copied().unwrap_or(0);
                let bound = self
                    .remaining_mana_of(player)?
                    .checked_sub(hero_power_cost)?
                    .checked_add(imbue)?;
                (bound >= 0).then_some(bound)
            }
            GenPoolCostState::CorpsesUpTo8 => {
                // Firestone records a positive-corpse play requirement. Triggered casts
                // at zero need separate evidence; do not advertise a guessed zero-cost summon.
                self.cs
                    .corpses
                    .get(&player)
                    .filter(|n| **n > 0)
                    .map(|n| (*n).min(8))
            }
            GenPoolCostState::ArmorUpTo10 => self
                .cs
                .hero_vitals
                .get(&player)
                .filter(|v| v.armor_known)
                .map(|v| v.armor.clamp(0, 10)),
            GenPoolCostState::WeaponAttack => {
                let weapon = self.related_weapon(player)?;
                self.cs
                    .weapon_atk
                    .get(&weapon.entity_id)
                    .copied()
                    .or(weapon.atk)
            }
            GenPoolCostState::RemainingMana | GenPoolCostState::AffordableAfterSpell => {
                let entity = entity_id?;
                let remaining = self.remaining_mana_of(player)?;
                let affordable = state == GenPoolCostState::AffordableAfterSpell;
                let discovers = affordable || crate::card_id::discovers_at_remaining_mana(card_id);
                let spends_to_summon =
                    matches!(strip_set_prefix(card_id), "CATA_EVENT_400" | "OG_101");
                let in_hand = match side {
                    MatchSide::Me => self.cs.my_hand.contains_key(&entity),
                    MatchSide::Opp => self
                        .cs
                        .opp_hand
                        .get(&entity)
                        .is_some_and(|hand| self.projected_opp_hand_card_id(hand).is_some()),
                };
                if (side == MatchSide::Me || affordable)
                    && in_hand
                    && (discovers || spends_to_summon)
                {
                    use crate::tracker::session::HandPayment;
                    let cost = *self.cs.entity_cost.get(&entity)?;
                    let after = match self.cs.my_hand_payment.get(&entity) {
                        None => remaining.checked_sub(cost)?,
                        Some(HandPayment::Health) => {
                            let hp = crate::tracker::views::constructed_hero_vitals(
                                self.cs.hero_vitals.get(&player),
                            )?
                            .hp;
                            if hp <= cost {
                                return None;
                            }
                            remaining
                        }
                        Some(HandPayment::Unknown) => return None,
                    };
                    // 精确费用发现在 0 费时可给出 0 费选项；消耗全部法力召唤类的牌在 0 法力下仍需明确证据。
                    return (after >= 0 && (discovers || after > 0)).then_some(after);
                }
                if affordable {
                    return None;
                }
                let in_play = self.cs.effects.get(&entity).is_some_and(|e| {
                    e.controller == player && e.kind == hm_contract::types::EffectKind::Location
                });
                // An in-play location does not pay its placement cost again. An old
                // Battlecry's remaining-mana snapshot cannot be replaced by today's mana.
                // For a held source, explicit zero avoids guessing alternate payment.
                if !in_play && !(in_hand && self.cs.entity_cost.get(&entity) == Some(&0)) {
                    return None;
                }
                // Zero-mana cast/activation requirements need separate source evidence.
                (remaining > 0).then_some(remaining)
            }
            GenPoolCostState::SourceScript1 if card_id == crate::card_id::AMIRDRASSIL => {
                let Some(entity) = entity_id else {
                    return Some(1);
                };
                if self.cs.script_data_invalid.contains(&(entity, 1)) {
                    return None;
                }
                if self.cs.effects.get(&entity).is_some_and(|effect| {
                    effect.card_id == card_id
                        && effect.controller == player
                        && effect.kind == hm_contract::types::EffectKind::Location
                }) {
                    return self.cs.script_data_num1.get(&entity).copied();
                }
                self.identified_hand_cards(side)
                    .into_iter()
                    .any(|(held, face)| held == entity && face == card_id)
                    .then_some(1)
            }
            GenPoolCostState::SourceScript1 if card_id == crate::card_id::INFEST_THE_SCULLERY => {
                let reported = if let Some(entity) = entity_id {
                    let held = match side {
                        MatchSide::Me => self.cs.my_hand.get(&entity).map(String::as_str),
                        MatchSide::Opp => self.cs.opp_hand.get(&entity)?.visible_card_id(),
                    };
                    if held != Some(card_id) || self.cs.script_data_invalid.contains(&(entity, 1)) {
                        return None;
                    }
                    self.cs.script_data_num1.get(&entity).copied()
                } else {
                    None
                };
                // 36.6.3 将基础费用改为 2；只有完整的英雄攻击历史才能补齐该玩家手中缺失或滞后的脚本数值。
                let counted = (self.cs.meta.build_number.is_some_and(|n| n >= 253_932)
                    && !self.cs.play_timeline.has_gap()
                    && !self.cs.pending_overflowed)
                    .then(|| {
                        let attacks = match side {
                            MatchSide::Me => self.cs.history.hero_attacks.mine,
                            MatchSide::Opp => self.cs.history.hero_attacks.opp,
                        };
                        2 + attacks.min(8)
                    });
                reported.max(counted)
            }
            GenPoolCostState::SourceAttack
            | GenPoolCostState::HandSizeAfterPlaying
            | GenPoolCostState::SourceScript1 => {
                // 不以同名首张手牌或印刷身材冒充指定实体的实际状态。
                let entity = entity_id?;
                let in_hand = match side {
                    MatchSide::Me => self.cs.my_hand.contains_key(&entity),
                    MatchSide::Opp => self
                        .cs
                        .opp_hand
                        .get(&entity)
                        .is_some_and(|hand| self.projected_opp_hand_card_id(hand).is_some()),
                };
                let in_play = self
                    .cs
                    .minions_in_play
                    .get(&entity)
                    .is_some_and(|m| m.controller == player);
                if !in_hand && !in_play {
                    // 传送门预览跟牌库中的公开实体走，早于其抽到时施放触发。
                    let deck = match side {
                        MatchSide::Me => &self.cs.history.deck_known.mine,
                        MatchSide::Opp => &self.cs.history.deck_known.opp,
                    };
                    if state != GenPoolCostState::SourceScript1
                        || card_id != crate::card_id::EMERALD_PORTAL
                        || !deck
                            .get(&entity)
                            .is_some_and(|card| card.card_id == card_id)
                    {
                        return None;
                    }
                }
                if state == GenPoolCostState::SourceScript1 {
                    if strip_set_prefix(card_id) == crate::card_id::DELICIOUS_CHEESE {
                        return self.cheese_held_cost(entity);
                    }
                    self.cs
                        .script_data_num1
                        .get(&entity)
                        .copied()
                        .filter(|n| *n > 0)
                } else if state == GenPoolCostState::SourceAttack {
                    if in_hand {
                        self.cs.hand_attack.get(&entity).copied()
                    } else {
                        self.cs.board.get(&entity)?.atk
                    }
                } else {
                    let count = match side {
                        MatchSide::Me if self.cs.counts.hand_known.mine => self.cs.counts.hand.mine,
                        MatchSide::Opp if self.cs.counts.hand_known.opp => self.cs.counts.hand.opp,
                        _ => return None,
                    };
                    count.checked_sub(i64::from(in_hand)).filter(|n| *n >= 0)
                }
            }
        }
        .filter(|n| *n >= 0)
    }

    pub(in crate::tracker) fn related_weapon(
        &self,
        player: i64,
    ) -> Option<&crate::tracker::model::EffectEntry> {
        // Stat-based pools require an unambiguous weapon identity.
        if self.has_untyped_play_entity(player) {
            return None;
        }
        self.weapon_slot(player).flatten()
    }

    pub(super) fn has_untyped_play_entity(&self, player: i64) -> bool {
        self.cs
            .unknown_type_in_play
            .values()
            .any(|owner| *owner <= 0 || *owner == player)
    }

    /// Distinguish a verified empty slot from incomplete controller or zone evidence.
    pub(in crate::tracker) fn weapon_slot(
        &self,
        player: i64,
    ) -> Option<Option<&crate::tracker::model::EffectEntry>> {
        use hm_contract::types::EffectKind;
        if player <= 0
            || self
                .cs
                .effects
                .values()
                .any(|e| e.kind == EffectKind::Weapon && e.controller <= 0)
        {
            return None;
        }
        let mut weapons = self
            .cs
            .effects
            .values()
            .filter(|e| e.controller == player && e.kind == EffectKind::Weapon);
        let weapon = weapons.next();
        if weapon.is_none()
            && (self.cs.play_timeline.has_gap() || self.has_untyped_play_entity(player))
        {
            return None;
        }
        weapons.next().is_none().then_some(weapon)
    }

    /// 先按手牌实体的当前费用/攻击筛选，再按身份去重；同名两张的附魔可能不同。
    /// 卡图候选仍是印刷卡资料，不将一张实体的附魔冒充所有同名牌的卡面。
    ///
    /// 机制条件（`mechanic` / `excludeMechanic`）按印刷机制判，两处例外：拼装实体按
    /// 有效半段合成（[`Self::assembled_hand_mechanics`]）；机制**读不出**的实体——拼装半段判不出，
    /// 或挂着已知会赋予该机制的附魔（[`Self::granted_mechanic_hosts`]）——只要机制之外的条件
    /// 没把它排除，就 `None` 整块不出：残缺的清单会被读成完整的。其它条件已排除的
    /// （剃刀野猪的 ≤3 费池里一张 7 费的拼装随从）机制怎样都进不了池，不影响。
    pub(super) fn hand_gen_pool(
        &self,
        filter: &GenPoolFilter,
        klass: Option<&str>,
        side: MatchSide,
        source_entity: Option<i64>,
    ) -> Option<Vec<CardData>> {
        let reads_mechanics = gen_pool_mechanic_keys(filter).next().is_some();
        let granted_hosts = if reads_mechanics {
            self.granted_mechanic_hosts(filter, side)
        } else {
            Vec::new()
        };
        let excluded = source_entity.filter(|eid| {
            side == MatchSide::Me
                || self
                    .cs
                    .opp_hand
                    .get(eid)
                    .is_some_and(|h| self.projected_opp_hand_card_id(h).is_some())
        });
        let mut current = Vec::new();
        for (eid, card) in self.related_hand_entries(filter, side) {
            // Hand previews describe the resolution after this card has left
            // hand. Another copy can still be an eligible hand entity.
            // R17.3-01：对手隐藏手牌槽禁止按私有 `source_entity` 自排除（零泄漏）。
            if excluded == Some(eid) {
                continue;
            }
            let Some(mut card) = card else { continue };
            if reads_mechanics {
                let mechanics = if granted_hosts.contains(&eid) {
                    HandMechanics::Unknown
                } else {
                    self.assembled_hand_mechanics(eid, &card)
                };
                match mechanics {
                    HandMechanics::Printed => {}
                    HandMechanics::Assembled(mechanics) => card.mechanics = mechanics,
                    HandMechanics::Unknown => {
                        let rest = GenPoolFilter {
                            mechanic: None,
                            mechanics: None,
                            exclude_mechanic: None,
                            ..filter.clone()
                        };
                        if zone_matches_gen_pool(&card, &rest, klass) {
                            return None;
                        }
                        continue;
                    }
                }
            }
            if zone_matches_gen_pool(&card, filter, klass) {
                current.push(card);
            }
        }
        let mut seen = IndexMap::new();
        for c in refine_died_gen_pool(current, filter) {
            if let Some(base) = self.cards.get_by_alias(&c.id) {
                seen.insert(base.id.clone(), base.clone());
            }
        }
        Some(sort_gen_pool(seen.into_values().collect()))
    }

    /// 拼装实体在手牌池中的机制，依据 Firestone getProcessedCard 的拼装分支。
    ///
    /// 拼装随从的关键词全在前半（触发半段）：Firestone 参考数据里 314 张拼装组件的 `assembleHalves`
    /// 逐张核过，`DEATHRATTLE` 等关键词机制在且只在 `first.mechanics`，后半只有效果描述标签
    /// （`DEAL_DAMAGE` / `DISCOVER`…）与效果文本顺带提到的关键词。所以有效前半来自哪张卡，实体就按
    /// 那张卡的印刷机制判；后半来源卡自己是亡语随从不算（实体只拿了它的效果）。
    ///
    /// 两个半段任一判不出（捐献半段的 dbf 在卡库里查不到，或半段值不是 0 / dbf）→ `Unknown`：
    /// 不把这张实体按印刷机制混进池里，调用方让整块不出。这里不读实体标签：没有样本证明拼装随从在手时会同步关键词标签。
    pub(super) fn assembled_hand_mechanics(
        &self,
        entity_id: i64,
        card: &CardData,
    ) -> HandMechanics {
        let Some(halves) = self.assembled_halves(entity_id) else {
            return HandMechanics::Printed;
        };
        let mut sources = halves.into_iter().map(|dbf| match Half::of(dbf) {
            Half::Own => Some(card),
            Half::Dbf(dbf) => self.cards.get_by_dbf(dbf),
            Half::Open | Half::Invalid => None,
        });
        let trigger = sources.next().flatten();
        let effect = sources.next().flatten();
        match (trigger, effect) {
            (Some(trigger), Some(_)) => HandMechanics::Assembled(trigger.mechanics.clone()),
            _ => HandMechanics::Unknown,
        }
    }

    /// 本侧手中挂有已知赋予该机制的附魔实体，如龙骑士塔瑞萨 DRG_235e，
    /// 给手牌里的龙挂上亡语、瓦兰奈尔 `LOOT_500e` 给手牌里的随从挂上亡语——那张牌印刷上没有
    /// 亡语，按印刷筛的手牌池会漏列。HDT / Firestone 都漏，也没有样本证明手牌实体会同步
    /// `DEATHRATTLE` 标签，所以不读标签、不猜：这些实体的机制按读不出处理（[`Self::hand_gen_pool`]）。
    /// 附魔表取 `deckAffect.json` 的 `grantedMechanics`；宿主已离手（打出后附魔跟到场上）不算。
    pub(super) fn granted_mechanic_hosts(
        &self,
        filter: &GenPoolFilter,
        side: MatchSide,
    ) -> Vec<i64> {
        let in_hand = |eid: &i64| match side {
            MatchSide::Me => self.cs.my_hand.contains_key(eid),
            MatchSide::Opp => self.cs.opp_hand.contains_key(eid),
        };
        self.cs
            .ench_parent
            .iter()
            .filter(|(ench, parent)| {
                in_hand(parent)
                    && self.cs.ench_cards.get(*ench).is_some_and(|id| {
                        gen_pool_mechanic_keys(filter)
                            .any(|mechanic| self.rules.enchantment_grants_mechanic(id, mechanic))
                    })
            })
            .map(|(_, parent)| *parent)
            .collect()
    }

    pub(super) fn related_hand_entries(
        &self,
        filter: &GenPoolFilter,
        side: MatchSide,
    ) -> Vec<(i64, Option<CardData>)> {
        let entity_card = |eid: &i64, id: &str| {
            let mut card = self.cards.get_by_alias(id)?.clone();
            if side == MatchSide::Opp
                && ((crate::tracker::related::hand_pool_needs_cost(filter)
                    && !self.cs.entity_cost.contains_key(eid))
                    || (crate::tracker::related::hand_pool_needs_attack(filter)
                        && !self.cs.hand_attack.contains_key(eid))
                    || crate::tracker::related::hand_pool_needs_health(filter))
            {
                // 对手隐藏属性没有实体证据，不能以印刷值断言匹配。
                return None;
            }
            if let Some(cost) = self.cs.entity_cost.get(eid) {
                card.cost = *cost;
            }
            if let Some(attack) = self.cs.hand_attack.get(eid) {
                card.attack = Some(*attack);
            }
            Some(card)
        };
        match side {
            MatchSide::Me => self
                .cs
                .my_hand
                .iter()
                .map(|(eid, id)| (*eid, entity_card(eid, id)))
                .collect(),
            MatchSide::Opp => self
                .cs
                .opp_hand
                .iter()
                .map(|(eid, rec)| {
                    (
                        *eid,
                        rec.card_id.as_deref().and_then(|id| entity_card(eid, id)),
                    )
                })
                .collect(),
        }
    }

    pub(super) fn related_hand_unknowns(
        &self,
        filter: &GenPoolFilter,
        side: MatchSide,
        source_entity: Option<i64>,
    ) -> PoolUnknowns {
        let total = match side {
            MatchSide::Me => self.cs.counts.hand.mine.max(self.cs.my_hand.len() as i64),
            MatchSide::Opp => self.cs.counts.hand.opp.max(self.cs.opp_hand.len() as i64),
        };
        let entries = self.related_hand_entries(filter, side);
        let mut unknown = PoolUnknowns::default();
        unknown.add(
            GenPoolSource::Hand,
            side,
            total.saturating_sub(entries.len() as i64).max(0),
        );
        let excluded = source_entity.filter(|eid| {
            side == MatchSide::Me
                || self
                    .cs
                    .opp_hand
                    .get(eid)
                    .is_some_and(|h| self.projected_opp_hand_card_id(h).is_some())
        });
        for (eid, card) in entries {
            if card.is_none() && excluded != Some(eid) {
                unknown.add_hand_entity(side, eid);
            }
        }
        unknown
    }

    pub(super) fn gen_pool_unknowns(
        &self,
        filter: &GenPoolFilter,
        context: GenPoolContext<'_>,
    ) -> PoolUnknowns {
        let mut unknown = PoolUnknowns::default();
        if let Some(any) = filter.any.as_deref().filter(|a| !a.is_empty()) {
            for sub in any {
                unknown.merge(self.gen_pool_unknowns(&filter.merged_for_any_branch(sub), context));
            }
            return unknown;
        }
        let source = filter.source.unwrap_or(GenPoolSource::Collectible);
        let side = relative_source_side(source, context.side);
        let count = match source {
            GenPoolSource::Hand => {
                return self.related_hand_unknowns(filter, side, context.entity_id)
            }
            GenPoolSource::OppDeck if self.unmodeled_own_deck_observed(side) => self
                .cs
                .counts
                .deck
                .mine
                .saturating_sub(self.public_deck_copies(side).count() as i64)
                .max(0),
            GenPoolSource::Deck | GenPoolSource::OppDeck => self.related_deck_unknown(side),
            GenPoolSource::SecretsTriggered => self
                .cs
                .history
                .secret_triggers
                .get(&self.related_player_id(side))
                .into_iter()
                .flat_map(|m| m.iter())
                .filter(|(id, _)| self.cards.get_by_alias(id).is_none())
                .fold(0_i64, |n, (_, count)| n.saturating_add((*count).max(0))),
            _ => 0,
        };
        unknown.add(source, side, count);
        unknown
    }

    /// 「一堆 cardId → 去重后的匹配集合」：已打出 / 施放历史共用。
    pub(super) fn zone_pool_by_id<'a>(
        &self,
        ids: impl Iterator<Item = &'a str>,
        filter: &GenPoolFilter,
        klass: Option<&str>,
    ) -> Vec<CardData> {
        let mut seen: IndexMap<String, CardData> = IndexMap::new();
        for id in ids {
            let Some(c) = self.cards.get_by_alias(id) else {
                continue;
            };
            if zone_matches_gen_pool(c, filter, klass) {
                seen.insert(c.id.clone(), c.clone());
            }
        }
        sort_gen_pool(refine_died_gen_pool(seen.into_values().collect(), filter))
    }

    /// 从阵亡或墓地历史集合收集生成池候选。
    pub(super) fn grave_gen_pool(
        &self,
        grave: &IndexMap<String, crate::tracker::model::GraveEntry>,
        filter: &GenPoolFilter,
        klass: Option<&str>,
        kind: GraveKind,
        query_side: MatchSide,
    ) -> Vec<CardData> {
        let filtered;
        let mut effective_filter;
        let completed = if query_side == MatchSide::Me {
            self.turn_history.my_completed
        } else {
            self.turn_history.opp_completed
        };
        let (grave, filter) = if let Some(last_turn) = completed
            .filter(|_| kind == GraveKind::Died && filter.died_after_my_last_turn == Some(true))
        {
            filtered = grave
                .iter()
                .filter_map(|(key, entry)| {
                    let mut entry = entry.clone();
                    entry.deaths.retain(|death| death.turn > last_turn);
                    (!entry.deaths.is_empty()).then(|| (key.clone(), entry))
                })
                .collect();
            effective_filter = filter.clone();
            effective_filter.died_after_my_last_turn = None;
            (&filtered, &effective_filter)
        } else {
            (grave, filter)
        };
        collect_grave_gen_pool_cards(
            grave,
            filter,
            klass,
            kind,
            &*self.cards,
            self.cs.game.turn,
            self.cs.game.my_turn == (query_side == MatchSide::Me),
        )
    }
}
