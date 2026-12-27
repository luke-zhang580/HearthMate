//! 专用计数徽章悬停视觉卡牌池组装（对标并拓展 Firestone 视觉计数器卡表）。

use indexmap::IndexMap;

use hm_contract::counters::SpecialCounterId;
use hm_contract::types::{
    CardDetailGroupVM, CardDetailVM, CardLiteVM, CardQueryContext, DynamicRelatedKind,
    DynamicRelatedVM, GraveKind, MatchSide,
};

use super::model::GraveEntry;
use super::rules_api::CounterTable as T;
use super::Tracker;

const SPELL_SCHOOL_ORDER: [&str; 7] =
    ["ARCANE", "FIRE", "FROST", "NATURE", "HOLY", "SHADOW", "FEL"];

type CastDeduct<'a> = (&'a IndexMap<String, i64>, &'a IndexMap<String, i64>);

pub(crate) fn is_treant_token_id(card_id: &str) -> bool {
    let base = crate::card_id::strip_set_prefix(card_id);
    if base.contains("_tk") {
        return true;
    }
    let Some((_, tail)) = base.rsplit_once('_') else {
        return false;
    };
    let mut chars = tail.chars();
    while let Some(c) = chars.next() {
        if c == 't' && chars.as_str().chars().all(|d| d.is_ascii_alphanumeric()) {
            return true;
        }
    }
    false
}

pub(crate) fn is_valid_treant_card(card: &crate::cards_db::CardData) -> bool {
    if matches!(
        card.set.as_deref(),
        Some(
            "LETTUCE"
                | "TB"
                | "BATTLEGROUNDS"
                | "MISSIONS"
                | "CREDITS"
                | "HERO_SKINS"
                | "TAVERNS_OF_TIME"
                | "DEMO"
                | "DEBUG_SP"
                | "NONE"
                | "INVALID"
        )
    ) {
        return false;
    }
    if !card
        .card_type
        .as_deref()
        .is_none_or(|t| t.eq_ignore_ascii_case("MINION"))
    {
        return false;
    }
    card.collectible || card.set.is_none() || is_treant_token_id(&card.id)
}

impl Tracker {
    /// 该侧是否存在可预览的星舰池（含已发射星舰、发射台已毁待发组件或场上组件）。
    #[must_use]
    pub fn has_starship_pool(&self, mine: bool) -> bool {
        !self.collect_starship_pool_counts(mine).is_empty()
    }

    fn collect_starship_pool_counts(&self, mine: bool) -> IndexMap<String, i64> {
        let cs = &self.cs;
        let opp_pid = self.resolve_opp_pid(None);
        let is_side = |ctrl: i64| {
            if mine {
                ctrl == cs.my_player_id
            } else {
                self.is_opp_controller(ctrl, opp_pid)
            }
        };
        let mut counts: IndexMap<String, i64> = IndexMap::new();
        for launch in cs
            .history
            .starships_launched
            .iter()
            .filter(|l| is_side(l.controller))
        {
            if !launch.starship_id.is_empty() {
                *counts.entry(launch.starship_id.clone()).or_insert(0) += 1;
            }
            for piece in &launch.pieces {
                if !piece.is_empty() {
                    *counts.entry(piece.clone()).or_insert(0) += 1;
                }
            }
        }
        let pad_owner = |pad_id: i64| {
            cs.launchpad_owner
                .get(&pad_id)
                .copied()
                .filter(|c| *c > 0)
                .or_else(|| cs.minions_in_play.get(&pad_id).map(|m| m.controller))
                .unwrap_or(0)
        };
        for (parent, piece_id) in cs.parent_card.values() {
            if piece_id.is_empty()
                || cs.launchpad.get(parent) != Some(&1)
                || !is_side(pad_owner(*parent))
            {
                continue;
            }
            if super::constructed::card_has_mechanic(
                self.cards.get_by_alias(piece_id),
                "STARSHIP_PIECE",
            ) {
                *counts.entry(piece_id.clone()).or_insert(0) += 1;
            }
        }
        for m in cs
            .minions_in_play
            .values()
            .filter(|m| is_side(m.controller))
        {
            if super::constructed::card_has_mechanic(
                self.cards.get_by_alias(&m.card_id),
                "STARSHIP_PIECE",
            ) {
                *counts.entry(m.card_id.clone()).or_insert(0) += 1;
            }
        }
        counts
    }

    /// 按阵营与当前对局上下文生成计数徽章的视觉卡牌池详情；不适用或无卡牌可展示时返回 `None`。
    #[must_use]
    pub fn counter_preview(
        &self,
        id: SpecialCounterId,
        query: &CardQueryContext,
    ) -> Option<CardDetailVM> {
        use SpecialCounterId as C;
        if id == C::Excavate {
            let detail = self.excavate_preview(query);
            return detail.query_side.map(|side| CardDetailVM {
                query_side: Some(side),
                condition: detail.condition,
                dynamic: detail.dynamic,
                ..Default::default()
            });
        }
        let owner = self.related_player_id(query.side);
        if self.bg.bg_mode
            || self.catchup
            || self.catchup_active
            || owner <= 0
            || query.entity_id.is_some()
            || query.match_started_at <= 0
            || self.retained_match_started_at() != Some(query.match_started_at)
        {
            return None;
        }
        let mine = query.side == MatchSide::Me;
        let cs = &self.cs;
        let played = if mine {
            &cs.played.mine
        } else {
            &cs.played.opp
        };
        let countered = if mine {
            &cs.history.countered_played.mine
        } else {
            &cs.history.countered_played.opp
        };
        let unconfirmed = if mine {
            &cs.history.unconfirmed_spells.mine
        } else {
            &cs.history.unconfirmed_spells.opp
        };
        let grave = if mine {
            &cs.history.grave.mine
        } else {
            &cs.history.grave.opp
        };
        let title_key = format!("counter.{}", id.as_str());

        match id {
            C::SpellsPlayed => self.pack_pool(
                query.side,
                &title_key,
                self.collect_played_cards(played, Some((countered, unconfirmed)), |card_id, _| {
                    self.is_spell_card(card_id)
                }),
            ),
            C::Schools => self.schools_preview(query.side, played, (countered, unconfirmed)),
            C::Holy => self.pack_pool(
                query.side,
                &title_key,
                self.collect_played_cards(played, Some((countered, unconfirmed)), |cid, c| {
                    self.is_spell_card(cid) && c.has_school("HOLY")
                }),
            ),
            C::FelSpells => self.pack_pool(
                query.side,
                &title_key,
                self.collect_played_cards(played, Some((countered, unconfirmed)), |cid, c| {
                    self.is_spell_card(cid) && c.has_school("FEL")
                }),
            ),
            C::BigSpells => {
                let map = if mine {
                    &cs.history.big_spell_cards.mine
                } else {
                    &cs.history.big_spell_cards.opp
                };
                self.map_counts_preview(query.side, &title_key, map)
            }
            C::Secrets => self.pack_pool(
                query.side,
                &title_key,
                self.collect_played_cards(played, Some((countered, unconfirmed)), |_, c| {
                    c.has_mechanic("SECRET")
                }),
            ),
            C::SecretsTriggered => self.secrets_triggered_preview(query.side, owner, &title_key),
            C::Libram => self.pack_pool(
                query.side,
                &title_key,
                self.collect_played_cards(played, None, |cid, _| {
                    self.rules.counter_table_contains(T::LibramCards, cid)
                }),
            ),
            C::LibramReduction => {
                self.libram_reduction_preview(query.side, &title_key, played, grave)
            }
            C::Relic => self.pack_pool(
                query.side,
                &title_key,
                self.collect_played_cards(played, None, |cid, _| {
                    self.rules.counter_table_contains(T::RelicCards, cid)
                }),
            ),
            C::Colossus => self.pack_pool(
                query.side,
                &title_key,
                self.collect_played_cards(played, Some((countered, unconfirmed)), |cid, _| {
                    self.rules.counter_table_contains(T::ProtossSpellIds, cid)
                }),
            ),
            C::Combo => self.pack_pool(
                query.side,
                &title_key,
                self.collect_played_cards(played, None, |_, c| c.has_mechanic("COMBO")),
            ),
            C::OtherClass => {
                let klass = self
                    .class_of_player(owner)
                    .unwrap_or_default()
                    .to_uppercase();
                if klass.is_empty() {
                    return None;
                }
                self.pack_pool(
                    query.side,
                    &title_key,
                    self.collect_played_cards(played, None, |_, c| c.is_other_class(&klass)),
                )
            }
            C::Dragons => self.pack_pool(
                query.side,
                &title_key,
                self.collect_played_cards(played, None, |_, c| c.has_race("DRAGON")),
            ),
            C::DragonsInHand if mine => {
                let mut counts: IndexMap<String, i64> = IndexMap::new();
                for cid in cs.my_hand.values() {
                    if !cid.is_empty()
                        && self
                            .cards
                            .get_by_alias(cid)
                            .is_some_and(|c| c.has_race("DRAGON"))
                    {
                        *counts.entry(cid.clone()).or_insert(0) += 1;
                    }
                }
                let mut cards: Vec<_> = counts
                    .into_iter()
                    .filter_map(|(cid, n)| self.lite_with_count(&cid, n))
                    .collect();
                sort_lites(&mut cards);
                self.pack_pool(query.side, &title_key, cards)
            }
            C::Menagerie => self.pack_pool(
                query.side,
                &title_key,
                self.collect_played_cards(played, Some((countered, &IndexMap::new())), |_, c| {
                    c.card_type
                        .as_deref()
                        .is_some_and(|t| t.eq_ignore_ascii_case("MINION"))
                        && c.races.as_ref().is_some_and(|r| !r.is_empty())
                }),
            ),
            C::Elementals => self.elementals_preview(query.side, mine),
            C::BloodRunes => self.pack_pool(
                query.side,
                &title_key,
                self.collect_played_cards(played, None, |_, c| {
                    c.rune_cost.is_some_and(|r| r.blood > 0)
                }),
            ),
            C::ChaoticTendril => self.chaotic_tendril_preview(query.side, &title_key, played),
            C::Renferal => self.pack_pool(
                query.side,
                &title_key,
                self.collect_played_cards(played, None, |cid, _| {
                    self.rules.counter_table_contains(T::RenferalIds, cid)
                }),
            ),
            C::VoidSoul => {
                self.void_soul_preview(query.side, &title_key, played, (countered, unconfirmed))
            }
            C::Rafaam => self.rafaam_preview(query.side, played),
            C::WindrunnerSisters => self.windrunner_sisters_preview(query.side, played),
            C::CthunAbilities => self.cthun_abilities_preview(query.side, owner, &title_key),
            C::CthunShattered => self.cthun_shattered_preview(query.side, owner, played),
            C::HeroAttacks => {
                let is_druid = self
                    .class_of_player(owner)
                    .is_some_and(|c| c.eq_ignore_ascii_case("DRUID"));
                let has_druid_payoff = self
                    .rules
                    .counter_table_ids(T::HeroAttackCounterCards)
                    .iter()
                    .any(|cid| {
                        let is_druid_card = self
                            .cards
                            .get_by_alias(cid)
                            .and_then(|c| c.card_class.as_deref())
                            .is_some_and(|cl| cl.eq_ignore_ascii_case("DRUID"));
                        if !is_druid_card {
                            return false;
                        }
                        let norm = crate::card_id::strip_set_prefix(cid);
                        if mine {
                            self.deck.values().any(|e| {
                                self.cards.get_by_dbf(e.dbf_id).is_some_and(|c| {
                                    crate::card_id::strip_set_prefix(&c.id) == norm
                                })
                            }) || cs
                                .my_hand
                                .values()
                                .chain(cs.played.mine.keys())
                                .chain(cs.counter_seen.mine.iter())
                                .any(|id| crate::card_id::strip_set_prefix(id) == norm)
                        } else {
                            cs.played
                                .opp
                                .keys()
                                .chain(cs.opp_hand.values().filter_map(|r| r.card_id.as_ref()))
                                .chain(cs.counter_seen.opp.iter())
                                .any(|id| crate::card_id::strip_set_prefix(id) == norm)
                        }
                    });
                if !is_druid && !has_druid_payoff {
                    return None;
                }
                let attacks = if mine {
                    cs.history.hero_attacks.mine
                } else {
                    cs.history.hero_attacks.opp
                };
                self.cost_pool_preview(
                    query.side,
                    &title_key,
                    "MINION",
                    None,
                    attacks.saturating_add(2).clamp(2, 10),
                )
            }
            C::AnimalCompanion | C::AnimalCompanionAura => {
                self.animal_companion_preview(query.side, owner, &title_key)
            }
            C::StarshipsLaunched => self.starships_launched_preview(query.side, mine, &title_key),
            C::Died => self.pack_pool(
                query.side,
                &title_key,
                self.collect_grave_cards(grave, GraveKind::Died, |_, c| {
                    c.card_type
                        .as_deref()
                        .is_none_or(|t| t.eq_ignore_ascii_case("MINION"))
                }),
            ),
            C::DiedAll => {
                let mut merged: IndexMap<String, i64> = IndexMap::new();
                for g in [&cs.history.grave.mine, &cs.history.grave.opp] {
                    for entry in g
                        .values()
                        .filter(|e| e.kind == GraveKind::Died && e.count > 0)
                    {
                        *merged.entry(entry.card_id.clone()).or_insert(0) += entry.count;
                    }
                }
                let mut cards: Vec<_> = merged
                    .into_iter()
                    .filter_map(|(cid, n)| self.lite_with_count(&cid, n))
                    .collect();
                sort_lites(&mut cards);
                self.pack_pool(query.side, &title_key, cards)
            }
            C::Discarded => self.pack_pool(
                query.side,
                &title_key,
                self.collect_grave_cards(grave, GraveKind::Discarded, |_, _| true),
            ),
            C::TreantsDead => self.pack_pool(
                query.side,
                &title_key,
                self.collect_grave_cards(grave, GraveKind::Died, |cid, c| {
                    self.rules.counter_table_contains(T::TreantTokenIds, cid)
                        && is_valid_treant_card(c)
                }),
            ),
            C::VolatileSkeleton => self.pack_pool(
                query.side,
                &title_key,
                self.collect_grave_cards(grave, GraveKind::Died, |cid, _| {
                    self.rules
                        .counter_table_contains(T::VolatileSkeletonIds, cid)
                }),
            ),
            C::ElwynnBoar => self.pack_pool(
                query.side,
                &title_key,
                self.collect_grave_cards(grave, GraveKind::Died, |cid, _| {
                    self.rules.counter_table_contains(T::ElwynnBoarIds, cid)
                }),
            ),
            C::Archmage => self.pack_pool(
                query.side,
                &title_key,
                self.collect_grave_cards(grave, GraveKind::Died, |cid, _| {
                    self.rules
                        .counter_table_contains(T::CapturedArchmageIds, cid)
                }),
            ),
            C::Ysondre => {
                let mut merged: IndexMap<String, i64> = IndexMap::new();
                for g in [&cs.history.grave.mine, &cs.history.grave.opp] {
                    for entry in g.values().filter(|e| {
                        e.kind == GraveKind::Died
                            && e.count > 0
                            && self.rules.counter_table_contains(T::YsondreIds, &e.card_id)
                    }) {
                        *merged.entry(entry.card_id.clone()).or_insert(0) += entry.count;
                    }
                }
                let mut cards: Vec<_> = merged
                    .into_iter()
                    .filter_map(|(cid, n)| self.lite_with_count(&cid, n))
                    .collect();
                sort_lites(&mut cards);
                self.pack_pool(query.side, &title_key, cards)
            }
            C::Starship | C::StarshipPieces => {
                let unknown_launches = cs
                    .history
                    .starships_launched
                    .iter()
                    .filter(|l| {
                        let ok = if mine {
                            l.controller == cs.my_player_id
                        } else {
                            self.is_opp_controller(l.controller, self.resolve_opp_pid(None))
                        };
                        ok && l.has_unknown_piece
                    })
                    .count() as i64;
                let counts = self.collect_starship_pool_counts(mine);
                let mut cards: Vec<_> = counts
                    .into_iter()
                    .filter_map(|(cid, n)| self.lite_with_count(&cid, n))
                    .collect();
                sort_lites(&mut cards);
                if cards.is_empty() && unknown_launches <= 0 {
                    None
                } else {
                    Some(CardDetailVM {
                        query_side: Some(query.side),
                        dynamic: Some(DynamicRelatedVM {
                            kind: DynamicRelatedKind::Genpool,
                            title_key: Some(title_key),
                            cards,
                            unknown_count: (unknown_launches > 0).then_some(unknown_launches),
                            ..Default::default()
                        }),
                        ..Default::default()
                    })
                }
            }
            C::Pogo => {
                let n = self.rules.count_played_against(played, T::PogoCounterCards);
                let bonus = (n > 0).then_some([2 * n, 2 * n]);
                self.pack_pool(
                    query.side,
                    &title_key,
                    self.table_lites(T::PogoCounterCards, bonus),
                )
            }
            C::AbyssalCurse => self.pack_pool(
                query.side,
                &title_key,
                self.table_lites(T::AbyssalCurseTokens, None),
            ),
            C::Automaton => {
                let n = self.counter_enchant_count(T::AstralAutomatonEnchantments, mine);
                let bonus = (n > 0).then_some([n, n]);
                self.pack_pool(
                    query.side,
                    &title_key,
                    self.table_lites(T::AstralAutomatonCounterCards, bonus),
                )
            }
            C::EarthenGolem => {
                let n = if mine {
                    cs.history.earthen_golems.mine
                } else {
                    cs.history.earthen_golems.opp
                };
                let bonus = (n > 0).then_some([n.saturating_mul(2), n.saturating_mul(2)]);
                self.pack_pool(
                    query.side,
                    &title_key,
                    self.table_lites(T::EarthenGolemIds, bonus),
                )
            }
            C::Treants => self.treants_preview(query.side, mine, &title_key),
            C::WatchPost => self.watch_post_preview(query.side, mine, &title_key, played),
            C::Galakrond => self.pack_pool(
                query.side,
                &title_key,
                self.collect_played_cards(played, None, |cid, _| {
                    self.rules
                        .counter_table_contains(T::GalakrondCounterCards, cid)
                }),
            ),
            C::Kiljaeden => self.kiljaeden_preview(query.side, mine, title_key),
            C::Golakka => self.pack_pool(
                query.side,
                &title_key,
                self.table_lites(T::GolakkaIds, None),
            ),
            C::Ashalon => self.ashalon_preview(query.side, mine, &title_key),
            C::Cthun => {
                let atk = cs.cthun_atk_buff.get(&owner).copied().unwrap_or(0).max(0);
                let hp = cs.cthun_hp_buff.get(&owner).copied().unwrap_or(0).max(0);
                let bonus = (atk > 0 || hp > 0).then_some([atk, hp]);
                self.pack_pool(
                    query.side,
                    &title_key,
                    self.table_lites(T::CthunBodyIds, bonus),
                )
            }
            C::Jade => {
                let next = cs
                    .jade_golem
                    .get(&owner)
                    .copied()
                    .unwrap_or(0)
                    .max(0)
                    .saturating_add(1);
                let mut cards = Vec::new();
                if let Some(cid) = self.rules.counter_table_ids(T::JadeGolemTokenIds).first() {
                    if let Some(card) = self.cards.get_by_alias(cid) {
                        let mut lite = card.to_lite();
                        lite.cost = next.min(10);
                        lite.attack = Some(next);
                        lite.health = Some(next);
                        cards.push(lite);
                    }
                }
                self.pack_pool(query.side, &title_key, cards)
            }
            C::JadeDisplay => {
                let n = self.counter_enchant_count(T::JadeDisplayEnchantments, mine);
                let bonus = (n > 0).then_some([n, n]);
                self.pack_pool(
                    query.side,
                    &title_key,
                    self.table_lites(T::JadeDisplayCounterCards, bonus),
                )
            }
            C::RecruitBuff => {
                let atk = cs
                    .recruit_atk_buff
                    .get(&owner)
                    .copied()
                    .unwrap_or(0)
                    .max(self.counter_enchant_count(T::RecruitAttackEnchantments, mine));
                let hp = cs
                    .recruit_hp_buff
                    .get(&owner)
                    .copied()
                    .unwrap_or(0)
                    .max(self.counter_enchant_count(T::RecruitHealthEnchantments, mine));
                let bonus = (atk > 0 || hp > 0).then_some([atk, hp]);
                self.pack_pool(
                    query.side,
                    &title_key,
                    self.table_lites(T::RecruitTokenIds, bonus),
                )
            }
            C::Ceaseless if mine => {
                let events = self.ceaseless_event_count();
                self.discounted_table_preview(
                    query.side,
                    &title_key,
                    T::CeaselessCounterCards,
                    events,
                )
            }
            C::Imbue => self.imbue_preview(query.side, owner, &title_key),
            C::Herald => self.herald_preview(query.side, owner, &title_key),
            C::SpellMana => {
                let spent = if mine {
                    cs.history.spell_mana.mine
                } else {
                    cs.history.spell_mana.opp
                };
                self.discounted_table_preview(
                    query.side,
                    &title_key,
                    T::SpellManaCounterCards,
                    spent,
                )
            }
            C::Protoss => {
                let disc = self.protoss_discount(mine);
                let mut cards: Vec<_> = self
                    .rules
                    .counter_table_ids(T::ProtossCounterCards)
                    .iter()
                    .filter_map(|cid| self.cards.get_by_alias(cid))
                    .filter(|c| c.collectible && c.card_type.as_deref() == Some("MINION"))
                    .map(|c| {
                        let mut lite = c.to_lite();
                        if disc > 0 {
                            lite.cost = (lite.cost - disc).max(0);
                            lite.generation_discount = Some(-disc);
                        }
                        lite
                    })
                    .collect();
                sort_lites(&mut cards);
                self.pack_pool(query.side, &title_key, cards)
            }
            C::Deathwing => {
                let disc = cs
                    .deathwing_discounts
                    .values()
                    .filter(|(c, _)| (*c == cs.my_player_id) == mine)
                    .filter_map(|(_, v)| *v)
                    .sum::<i64>();
                self.discounted_subset_table_preview(
                    query.side,
                    &title_key,
                    T::DeathwingCounterCards,
                    disc,
                    |card| card.card_type.as_deref() == Some("HERO"),
                )
            }
            C::Asteroid => {
                let extra = cs.asteroid_damage.get(&owner).copied().unwrap_or(0).max(0);
                let mut cards = self.table_lites(T::AsteroidTokenIds, None);
                if extra > 0 {
                    for c in &mut cards {
                        c.name = format!("{} (2+{extra})", c.name);
                    }
                }
                self.pack_pool(query.side, &title_key, cards)
            }
            C::DarkGifts => {
                let list = self.q8_nightmare_pool(query.side, None)?;
                let mut counts: IndexMap<String, i64> = IndexMap::new();
                for card in list {
                    *counts.entry(card.id).or_insert(0) += 1;
                }
                let mut cards: Vec<_> = counts
                    .into_iter()
                    .filter_map(|(cid, n)| self.lite_with_count(&cid, n))
                    .collect();
                sort_lites(&mut cards);
                self.pack_pool(query.side, &title_key, cards)
            }
            C::Bashana => {
                let has_batches = cs.history.bashana_batches.values().any(|b| b.mine == mine);
                let (rem, exact_last) = if has_batches {
                    let batch = cs.history.bashana_batches.values().rev().find(|b| {
                        b.mine == mine && !b.live_treants.is_empty() && b.mana_used < 12
                    })?;
                    (
                        12_i64.saturating_sub(batch.mana_used).max(0),
                        batch.live_treants.len() == 1,
                    )
                } else {
                    let plays = self.rules.count_played_against(played, T::BashanaIds);
                    let used = if mine {
                        cs.history.bashana_mana_used.mine
                    } else {
                        cs.history.bashana_mana_used.opp
                    };
                    let treants_played =
                        self.rules.count_played_against(played, T::BashanaTreantIds);
                    let treants_cast = if mine {
                        cs.history.bashana_treants_cast.mine
                    } else {
                        cs.history.bashana_treants_cast.opp
                    };
                    let treants_rem = if plays > 0 {
                        plays
                            .saturating_mul(3)
                            .saturating_sub(treants_played.max(treants_cast))
                            .max(0)
                    } else {
                        0
                    };
                    if plays > 0 && treants_rem == 0 {
                        return None;
                    }
                    let rem = (plays.max(1).saturating_mul(12))
                        .saturating_sub(used)
                        .max(0);
                    (rem, plays > 0 && treants_rem == 1)
                };
                if rem <= 0 {
                    return None;
                }
                // 仅剩最后 1 棵树人时，其法术费用必等于剩余总费（精确锁定）
                let filter = crate::cards_db::pool_filter::GenPoolFilter {
                    card_type: Some("SPELL".into()),
                    spell_school: Some("NATURE".into()),
                    min_cost: exact_last.then_some(rem),
                    max_cost: Some(rem),
                    any_class: Some(true),
                    exclude_self: Some(false),
                    ..Default::default()
                };
                let mut pool = self.related_filter("", &filter, query.side, None)?;
                pool.cards.truncate(24);
                pool.title_key = Some(title_key);
                Some(CardDetailVM {
                    query_side: Some(query.side),
                    dynamic: Some(pool),
                    ..Default::default()
                })
            }
            C::ColossusOfTheCold => self.pack_pool(
                query.side,
                &title_key,
                self.table_lites(T::ColossusOfTheColdIds, None),
            ),
            other => self.counter_preview_extended(
                other,
                query.side,
                &title_key,
                played,
                (countered, unconfirmed),
            ),
        }
    }

    fn counter_preview_extended(
        &self,
        id: SpecialCounterId,
        side: MatchSide,
        title_key: &str,
        played: &IndexMap<String, i64>,
        deduct: CastDeduct<'_>,
    ) -> Option<CardDetailVM> {
        use SpecialCounterId as C;
        let cs = &self.cs;
        let mine = side == MatchSide::Me;
        let owner = self.related_player_id(side);
        let query_side = side;
        let (countered, unconfirmed) = deduct;
        match id {
            C::CthunCost => {
                let base_lash = cs
                    .history
                    .cthun_triggers
                    .values()
                    .filter(|rec| {
                        ((rec.controller == cs.my_player_id) == mine)
                            && self
                                .rules
                                .counter_table_contains(T::TentacleLashIds, &rec.source)
                    })
                    .count() as i64;
                let whisper = if mine {
                    cs.history.old_god_cost_reduction.mine
                } else {
                    cs.history.old_god_cost_reduction.opp
                };
                let disc = base_lash.saturating_add(whisper.max(0)).max(0);
                let mut cards = Vec::new();
                if let Some(cid) = self.rules.counter_icon(id.as_str()) {
                    if let Some(card) = self.cards.get_by_alias(cid) {
                        let mut lite = card.to_lite();
                        if disc > 0 {
                            lite.cost = (lite.cost - disc).max(0);
                            lite.generation_discount = Some(-disc);
                        }
                        cards.push(lite);
                    }
                }
                self.pack_pool(query_side, title_key, cards)
            }
            C::SpellweaversBrilliance => {
                let dmg = if mine {
                    cs.spell_damage_this_turn.mine
                } else {
                    cs.spell_damage_this_turn.opp
                };
                self.discounted_table_preview(
                    query_side,
                    title_key,
                    T::SpellweaversBrillianceIds,
                    dmg,
                )
            }
            C::TableFlip => {
                let other = if mine {
                    let in_hand = cs
                        .my_hand
                        .values()
                        .any(|cid| self.rules.counter_table_contains(T::TableFlipIds, cid));
                    (cs.counts.hand.mine - i64::from(in_hand)).max(0)
                } else {
                    // 对手侧按手牌中持有掀桌子本身估算「其他手牌数」
                    (cs.counts.hand.opp - 1).max(0)
                };
                self.discounted_table_preview(query_side, title_key, T::TableFlipIds, other)
            }
            C::TotemsSummoned => {
                let map = if mine {
                    &cs.history.totem_cards.mine
                } else {
                    &cs.history.totem_cards.opp
                };
                self.map_counts_preview(query_side, title_key, map)
            }
            C::Outcast => self.pack_pool(
                query_side,
                title_key,
                self.collect_played_cards(played, None, |_, c| c.has_mechanic("OUTCAST")),
            ),
            C::ChainedGuardian => {
                let map = if mine {
                    &cs.history.plague_cards.mine
                } else {
                    &cs.history.plague_cards.opp
                };
                if let Some(vm) = self.map_counts_preview(query_side, title_key, map) {
                    Some(vm)
                } else {
                    self.pack_pool(
                        query_side,
                        title_key,
                        self.table_lites(T::PlagueTokenIds, None),
                    )
                }
            }
            C::WeaponsEquipped => {
                let map = if mine {
                    &cs.history.weapon_cards.mine
                } else {
                    &cs.history.weapon_cards.opp
                };
                self.map_counts_preview(query_side, title_key, map)
            }
            C::FrostSpells => self.pack_pool(
                query_side,
                title_key,
                self.collect_played_cards(played, Some((countered, unconfirmed)), |cid, c| {
                    self.is_spell_card(cid) && c.has_school("FROST")
                }),
            ),
            C::FleshGiant => {
                let n = if mine {
                    cs.history.hero_life_changes_on_turn.mine
                } else {
                    cs.history.hero_life_changes_on_turn.opp
                };
                self.discounted_table_preview(query_side, title_key, T::FleshGiantIds, n)
            }
            C::GardensGrace => {
                let n = if mine {
                    cs.history.holy_spell_mana.mine
                } else {
                    cs.history.holy_spell_mana.opp
                };
                self.discounted_table_preview(query_side, title_key, T::GardensGraceIds, n)
            }
            C::Shirvallah => {
                let n = if mine {
                    cs.history.spell_mana.mine
                } else {
                    cs.history.spell_mana.opp
                };
                self.discounted_table_preview(query_side, title_key, T::ShirvallahIds, n)
            }
            C::Lightray => self.pack_pool(
                query_side,
                title_key,
                self.collect_played_cards(played, None, |_, c| {
                    c.card_class.as_deref() == Some("PALADIN")
                        || c.classes
                            .as_ref()
                            .is_some_and(|ks| ks.iter().any(|k| k == "PALADIN"))
                }),
            ),
            C::ThirstyDrifter => {
                let map = if mine {
                    &cs.history.one_mana_cards.mine
                } else {
                    &cs.history.one_mana_cards.opp
                };
                self.map_counts_preview(query_side, title_key, map)
            }
            C::OverloadCardsPlayed => self.pack_pool(
                query_side,
                title_key,
                self.collect_played_cards(played, None, |_, c| c.has_mechanic("OVERLOAD")),
            ),
            C::Bolner => {
                let cid = if mine {
                    cs.first_battlecry_this_turn.mine.as_deref()
                } else {
                    cs.first_battlecry_this_turn.opp.as_deref()
                }?;
                let card = self.cards.get_by_alias(cid)?;
                self.pack_pool(query_side, title_key, vec![card.to_lite()])
            }
            C::Hodir => self.pack_pool(query_side, title_key, self.table_lites(T::HodirIds, None)),
            C::Freebird => {
                let n = self.rules.count_played_against(played, T::FreebirdIds);
                let bonus = (n > 0).then_some([n, n]);
                self.pack_pool(
                    query_side,
                    title_key,
                    self.table_lites(T::FreebirdIds, bonus),
                )
            }
            C::DeathrattleSummons => {
                let map = if mine {
                    &cs.history.deathrattle_summon_cards.mine
                } else {
                    &cs.history.deathrattle_summon_cards.opp
                };
                self.map_counts_preview(query_side, title_key, map)
                    .or_else(|| {
                        self.pack_pool(
                            query_side,
                            title_key,
                            self.table_lites(T::DeathrattleSummonsCounterCards, None),
                        )
                    })
            }
            C::MinionMana => {
                let minions = self.collect_played_cards(played, None, |_, c| {
                    c.card_type.as_deref() == Some("MINION")
                });
                if !minions.is_empty() {
                    self.pack_pool(query_side, title_key, minions)
                } else {
                    self.pack_pool(
                        query_side,
                        title_key,
                        self.table_lites(T::MinionManaCounterCards, None),
                    )
                }
            }
            C::TwoMana => {
                let map = if mine {
                    &cs.history.two_mana_cards.mine
                } else {
                    &cs.history.two_mana_cards.opp
                };
                self.map_counts_preview(query_side, title_key, map)
                    .or_else(|| {
                        self.pack_pool(
                            query_side,
                            title_key,
                            self.table_lites(T::TwoManaCounterCards, None),
                        )
                    })
            }
            C::Leyline => {
                let cost_disc = self.counter_enchant_count(T::LeylineCostEnchantments, mine);
                self.discounted_subset_table_preview(
                    query_side,
                    title_key,
                    T::LeylineCounterCards,
                    cost_disc,
                    |card| {
                        crate::card_id::ARCANOMICON_LEYLINES
                            .contains(&crate::card_id::strip_set_prefix(&card.id))
                    },
                )
            }
            C::ComboThisTurn => {
                let n = cs.combo_this_turn.get(&owner).copied().unwrap_or(0).max(0);
                self.discounted_table_preview(
                    query_side,
                    title_key,
                    T::ComboThisTurnCounterCards,
                    n.saturating_mul(2),
                )
            }
            C::EnemyHeroHitsThisTurn => {
                let opp_owner = if mine {
                    self.resolve_opp_pid(None)
                } else {
                    cs.my_player_id
                };
                let n = cs
                    .hero_hits_this_turn
                    .get(&opp_owner)
                    .copied()
                    .unwrap_or(0)
                    .max(0);
                self.discounted_table_preview(
                    query_side,
                    title_key,
                    T::EnemyHeroHitsCounterCards,
                    n,
                )
            }
            C::FriendlyAttacks => {
                let n = if mine {
                    cs.history.friendly_attacks.mine
                } else {
                    cs.history.friendly_attacks.opp
                };
                self.discounted_table_preview(
                    query_side,
                    title_key,
                    T::FriendlyAttacksCounterCards,
                    n,
                )
            }
            C::OverloadGame => {
                let n = cs
                    .overload_this_game
                    .get(&owner)
                    .copied()
                    .unwrap_or(0)
                    .max(0);
                self.discounted_table_preview(query_side, title_key, T::OverloadGameCounterCards, n)
            }
            C::NotInDeck => {
                let map = if mine {
                    &cs.history.not_in_deck_cards.mine
                } else {
                    &cs.history.not_in_deck_cards.opp
                };
                let n = if mine {
                    cs.history.not_in_deck_played.mine
                } else {
                    cs.history.not_in_deck_played.opp
                };
                self.map_counts_with_discounted_table_preview(
                    query_side,
                    title_key,
                    map,
                    T::NotInDeckCounterCards,
                    n,
                )
            }
            C::Queensguard => {
                let turn_spells = cs.play_timeline.turn_cast_cards(query_side, cs.game.turn);
                self.map_counts_preview(query_side, title_key, &turn_spells)
                    .or_else(|| {
                        self.pack_pool(
                            query_side,
                            title_key,
                            self.table_lites(T::QueensguardCounterCards, None),
                        )
                    })
            }
            C::Shuffled => {
                let map = if mine {
                    &cs.history.shuffled_cards.mine
                } else {
                    &cs.history.shuffled_cards.opp
                };
                self.map_counts_preview(query_side, title_key, map)
                    .or_else(|| {
                        self.pack_pool(
                            query_side,
                            title_key,
                            self.table_lites(T::ShuffledCounterCards, None),
                        )
                    })
            }
            C::Kindred => {
                let log = if mine {
                    &cs.history.kindred.mine
                } else {
                    &cs.history.kindred.opp
                };
                let map = if !log.cards_last_turn.is_empty() {
                    &log.cards_last_turn
                } else {
                    &log.cards_this_turn
                };
                self.map_counts_preview(query_side, title_key, map)
                    .or_else(|| {
                        self.pack_pool(
                            query_side,
                            title_key,
                            self.table_lites(T::KindredCounterCards, None),
                        )
                    })
            }
            C::DragonsSummoned => {
                let map = if mine {
                    &cs.history.dragons_summoned_cards.mine
                } else {
                    &cs.history.dragons_summoned_cards.opp
                };
                self.map_counts_preview(query_side, title_key, map)
                    .or_else(|| {
                        self.pack_pool(
                            query_side,
                            title_key,
                            self.table_lites(T::DragonsSummonedCounterCards, None),
                        )
                    })
            }
            C::PiratesSummoned => {
                let map = if mine {
                    &cs.history.pirates_summoned_cards.mine
                } else {
                    &cs.history.pirates_summoned_cards.opp
                };
                self.map_counts_preview(query_side, title_key, map)
                    .or_else(|| {
                        self.pack_pool(
                            query_side,
                            title_key,
                            self.table_lites(T::PiratesSummonedCounterCards, None),
                        )
                    })
            }
            C::BeastsSummoned => {
                let map = if mine {
                    &cs.history.beasts_summoned_cards.mine
                } else {
                    &cs.history.beasts_summoned_cards.opp
                };
                self.map_counts_preview(query_side, title_key, map)
                    .or_else(|| {
                        self.pack_pool(
                            query_side,
                            title_key,
                            self.table_lites(T::BeastsSummonedCounterCards, None),
                        )
                    })
            }
            C::TargetSpells => {
                let map = cs.play_timeline.character_cast_cards(query_side);
                self.map_counts_preview(query_side, title_key, &map)
                    .or_else(|| {
                        self.pack_pool(
                            query_side,
                            title_key,
                            self.table_lites(T::TargetSpellsCounterCards, None),
                        )
                    })
            }
            C::CrashOfThunder => {
                let n = if mine {
                    cs.nature_spells_this_turn.mine
                } else {
                    cs.nature_spells_this_turn.opp
                };
                self.discounted_table_preview(query_side, title_key, T::CrashOfThunderIds, n)
            }
            C::KaelthasSpellCycle => {
                let turn_spells = cs.play_timeline.turn_cast_cards(query_side, cs.game.turn);
                self.map_counts_preview(query_side, title_key, &turn_spells)
                    .or_else(|| {
                        self.pack_pool(
                            query_side,
                            title_key,
                            self.table_lites(T::KaelthasIds, None),
                        )
                    })
            }
            C::Discovers => {
                let n = if mine {
                    cs.history.my_discovers
                } else {
                    cs.history.opp_discovers
                };
                self.discounted_table_preview(query_side, title_key, T::DiscoverCounterCards, n)
            }
            C::CorpsesSpent => {
                let n = cs.corpses_spent.get(&owner).copied().unwrap_or(0).max(0);
                self.discounted_subset_table_preview(
                    query_side,
                    title_key,
                    T::CorpseCounterCards,
                    n,
                    |card| card.card_type.as_deref() == Some("MINION"),
                )
            }
            C::BonelordFrostwhisper => self.pack_pool(
                query_side,
                title_key,
                self.table_lites(T::BonelordFrostwhisperIds, None),
            ),
            C::LocationsUsed => {
                let map = if mine {
                    &cs.history.locations_used_cards.mine
                } else {
                    &cs.history.locations_used_cards.opp
                };
                let n = if mine {
                    cs.history.locations_used.mine
                } else {
                    cs.history.locations_used.opp
                };
                self.map_counts_with_discounted_table_preview(
                    query_side,
                    title_key,
                    map,
                    T::LocationsUsedCounterCards,
                    n.saturating_mul(2),
                )
            }
            _ => None,
        }
    }

    fn schools_preview(
        &self,
        side: MatchSide,
        played: &IndexMap<String, i64>,
        deduct: CastDeduct<'_>,
    ) -> Option<CardDetailVM> {
        let mut by_school: IndexMap<String, Vec<CardLiteVM>> = IndexMap::new();
        let spells =
            self.collect_played_cards(played, Some(deduct), |cid, _| self.is_spell_card(cid));
        for lite in spells {
            let Some(school) = self
                .cards
                .get_by_alias(&lite.card_id)
                .and_then(|c| c.spell_school.as_deref())
                .map(str::to_uppercase)
            else {
                continue;
            };
            by_school.entry(school).or_default().push(lite);
        }
        let mut groups = Vec::new();
        for school in SPELL_SCHOOL_ORDER {
            if let Some(cards) = by_school.swap_remove(school) {
                groups.push(CardDetailGroupVM {
                    label_key: format!("school.{school}"),
                    cards,
                    stats: None,
                    checked: None,
                });
            }
        }
        for (school, cards) in by_school {
            groups.push(CardDetailGroupVM {
                label_key: format!("school.{school}"),
                cards,
                stats: None,
                checked: None,
            });
        }
        (!groups.is_empty()).then_some(CardDetailVM {
            query_side: Some(side),
            outcome_groups: groups,
            ..Default::default()
        })
    }

    fn secrets_triggered_preview(
        &self,
        side: MatchSide,
        owner: i64,
        title_key: &str,
    ) -> Option<CardDetailVM> {
        let map = self.cs.history.secret_triggers.get(&owner)?;
        let mut cards = Vec::new();
        for (cid, &n) in map {
            if n <= 0 || cid.is_empty() {
                continue;
            }
            if let Some(lite) = self.lite_with_count(cid, n) {
                cards.push(lite);
            }
        }
        sort_lites(&mut cards);
        self.pack_pool(side, title_key, cards)
    }

    fn libram_reduction_preview(
        &self,
        side: MatchSide,
        title_key: &str,
        played: &IndexMap<String, i64>,
        grave: &IndexMap<String, GraveEntry>,
    ) -> Option<CardDetailVM> {
        if self.rules.libram_reduction_total(played, grave) <= 0 {
            return None;
        }
        let mut reducer_counts: IndexMap<String, i64> = IndexMap::new();
        for (cid, &n) in played {
            if n > 0 && self.rules.libram_reduction_on_play(cid).is_some() {
                let base = crate::card_id::strip_set_prefix(cid).to_owned();
                let slot = reducer_counts.entry(base).or_insert(0);
                *slot = (*slot).max(n);
            }
        }
        for g in grave
            .values()
            .filter(|g| g.kind == GraveKind::Died && g.count > 0)
        {
            if self.rules.libram_reduction_on_death(&g.card_id).is_some() {
                let base = crate::card_id::strip_set_prefix(&g.card_id).to_owned();
                let slot = reducer_counts.entry(base).or_insert(0);
                *slot = (*slot).max(g.count);
            }
        }
        let mut reducers: Vec<_> = reducer_counts
            .into_iter()
            .filter_map(|(cid, n)| self.lite_with_count(&cid, n))
            .collect();
        sort_lites(&mut reducers);
        let played_librams = self.collect_played_cards(played, None, |cid, _| {
            self.rules.counter_table_contains(T::LibramCards, cid)
        });
        if !reducers.is_empty() && !played_librams.is_empty() {
            Some(CardDetailVM {
                query_side: Some(side),
                outcome_groups: vec![
                    CardDetailGroupVM {
                        label_key: title_key.to_owned(),
                        cards: reducers,
                        stats: None,
                        checked: None,
                    },
                    CardDetailGroupVM {
                        label_key: "counter.libram".to_owned(),
                        cards: played_librams,
                        stats: None,
                        checked: None,
                    },
                ],
                ..Default::default()
            })
        } else if !reducers.is_empty() {
            self.pack_pool(side, title_key, reducers)
        } else {
            self.pack_pool(side, title_key, played_librams)
        }
    }

    fn elementals_preview(&self, side: MatchSide, mine: bool) -> Option<CardDetailVM> {
        let cs = &self.cs;
        let now_map = if mine {
            &cs.elemental_cards_this_turn.mine
        } else {
            &cs.elemental_cards_this_turn.opp
        };
        let last_map = if mine {
            &cs.elemental_cards_last_turn.mine
        } else {
            &cs.elemental_cards_last_turn.opp
        };
        let mut now_cards: Vec<_> = now_map
            .iter()
            .filter(|(_, &n)| n > 0)
            .filter_map(|(cid, &n)| self.lite_with_count(cid, n))
            .collect();
        let mut last_cards: Vec<_> = last_map
            .iter()
            .filter(|(_, &n)| n > 0)
            .filter_map(|(cid, &n)| self.lite_with_count(cid, n))
            .collect();
        sort_lites(&mut now_cards);
        sort_lites(&mut last_cards);
        let mut groups = Vec::new();
        if !now_cards.is_empty() {
            groups.push(CardDetailGroupVM {
                label_key: "pop.elementalsThisTurn".to_owned(),
                cards: now_cards,
                stats: None,
                checked: None,
            });
        }
        if !last_cards.is_empty() {
            groups.push(CardDetailGroupVM {
                label_key: "pop.elementalsLastTurn".to_owned(),
                cards: last_cards,
                stats: None,
                checked: None,
            });
        }
        (!groups.is_empty()).then_some(CardDetailVM {
            query_side: Some(side),
            outcome_groups: groups,
            ..Default::default()
        })
    }

    fn void_soul_preview(
        &self,
        side: MatchSide,
        title_key: &str,
        played: &IndexMap<String, i64>,
        (countered, unconfirmed): CastDeduct<'_>,
    ) -> Option<CardDetailVM> {
        let mut casts = 0_i64;
        for (cid, &raw) in played {
            if !self.rules.counter_table_contains(T::VoidSoulIds, cid) {
                continue;
            }
            let deducted = countered
                .get(cid)
                .copied()
                .unwrap_or(0)
                .saturating_add(unconfirmed.get(cid).copied().unwrap_or(0));
            casts = casts.saturating_add(raw.saturating_sub(deducted));
        }
        let triggered = if side == MatchSide::Me {
            self.cs.history.void_soul_triggers.mine
        } else {
            self.cs.history.void_soul_triggers.opp
        };
        let next_cost = casts.max(triggered).saturating_add(1).min(10);
        let played_copies =
            self.collect_played_cards(played, Some((countered, unconfirmed)), |cid, _| {
                self.rules.counter_table_contains(T::VoidSoulIds, cid)
            });
        if let Some(soul_id) = self.rules.counter_table_ids(T::VoidSoulIds).first() {
            if let Some(base_filter) = self.rules.gen_pool_of(soul_id) {
                let mut filter = base_filter.clone();
                filter.cost_state = None;
                filter.cost = Some(next_cost);
                if let Some(mut pool) = self.related_filter(soul_id, &filter, side, None) {
                    pool.title_key = Some("pop.nextOutcome".to_owned());
                    let mut outcome_groups = Vec::new();
                    if !played_copies.is_empty() {
                        outcome_groups.push(CardDetailGroupVM {
                            label_key: "pop.genPoolCast".to_owned(),
                            cards: played_copies,
                            stats: None,
                            checked: None,
                        });
                    }
                    return Some(CardDetailVM {
                        query_side: Some(side),
                        outcome_groups,
                        dynamic: Some(pool),
                        ..Default::default()
                    });
                }
            }
        }
        self.pack_pool(side, title_key, played_copies)
    }

    fn rafaam_preview(
        &self,
        side: MatchSide,
        played: &IndexMap<String, i64>,
    ) -> Option<CardDetailVM> {
        let mut played_cards = Vec::new();
        let mut remaining_cards = Vec::new();
        for token_id in self.rules.counter_table_ids(T::RafaamTokenIds) {
            let Some(card) = self.cards.get_by_alias(token_id) else {
                continue;
            };
            let count: i64 = played
                .iter()
                .filter(|(pid, _)| crate::card_id::strip_set_prefix(pid) == token_id)
                .map(|(_, &n)| n)
                .sum();
            if count > 0 {
                let mut lite = card.to_lite();
                if count > 1 {
                    lite.name = format!("{} ×{count}", lite.name);
                }
                played_cards.push(lite);
            } else {
                remaining_cards.push(card.to_lite());
            }
        }
        sort_lites(&mut played_cards);
        sort_lites(&mut remaining_cards);
        let mut groups = Vec::new();
        if !played_cards.is_empty() {
            groups.push(CardDetailGroupVM {
                label_key: "pop.genPoolPlayed".to_owned(),
                cards: played_cards,
                stats: None,
                checked: Some(true),
            });
        }
        if !remaining_cards.is_empty() {
            groups.push(CardDetailGroupVM {
                label_key: "pop.remainingUnplayed".to_owned(),
                cards: remaining_cards,
                stats: None,
                checked: Some(false),
            });
        }
        (!groups.is_empty()).then_some(CardDetailVM {
            query_side: Some(side),
            outcome_groups: groups,
            ..Default::default()
        })
    }

    fn windrunner_sisters_preview(
        &self,
        side: MatchSide,
        played: &IndexMap<String, i64>,
    ) -> Option<CardDetailVM> {
        let mut played_cards = Vec::new();
        let mut remaining_cards = Vec::new();
        for sister_id in self.rules.counter_table_ids(T::WindrunnerSistersIds) {
            let Some(card) = self.cards.get_by_alias(sister_id) else {
                continue;
            };
            let count: i64 = played
                .iter()
                .filter(|(pid, _)| crate::card_id::strip_set_prefix(pid) == sister_id)
                .map(|(_, &n)| n)
                .sum();
            if count > 0 {
                let mut lite = card.to_lite();
                if count > 1 {
                    lite.name = format!("{} ×{count}", lite.name);
                }
                played_cards.push(lite);
            } else {
                remaining_cards.push(card.to_lite());
            }
        }
        sort_lites(&mut played_cards);
        sort_lites(&mut remaining_cards);
        let mut groups = Vec::new();
        if !played_cards.is_empty() {
            groups.push(CardDetailGroupVM {
                label_key: "pop.genPoolPlayed".to_owned(),
                cards: played_cards,
                stats: None,
                checked: Some(true),
            });
        }
        if !remaining_cards.is_empty() {
            groups.push(CardDetailGroupVM {
                label_key: "pop.remainingUnplayed".to_owned(),
                cards: remaining_cards,
                stats: None,
                checked: Some(false),
            });
        }
        (!groups.is_empty()).then_some(CardDetailVM {
            query_side: Some(side),
            outcome_groups: groups,
            ..Default::default()
        })
    }

    fn cthun_abilities_preview(
        &self,
        side: MatchSide,
        owner: i64,
        _title_key: &str,
    ) -> Option<CardDetailVM> {
        let mask = self.cs.cthun_abilities.get(&owner).copied().unwrap_or(0);
        let mut used = Vec::new();
        let mut rest = Vec::new();
        for (idx, cid) in crate::card_id::CTHUN_ABILITIES.iter().enumerate() {
            let Some(card) = self.cards.get_by_alias(cid) else {
                continue;
            };
            if (mask & (1_i64 << idx)) != 0 {
                used.push(card.to_lite());
            } else {
                rest.push(card.to_lite());
            }
        }
        let mut groups = Vec::new();
        if !used.is_empty() {
            groups.push(CardDetailGroupVM {
                label_key: "pop.genPoolCast".to_owned(),
                cards: used,
                stats: None,
                checked: Some(true),
            });
        }
        if !rest.is_empty() {
            groups.push(CardDetailGroupVM {
                label_key: "pop.remainingUnplayed".to_owned(),
                cards: rest,
                stats: None,
                checked: Some(false),
            });
        }
        (!groups.is_empty()).then_some(CardDetailVM {
            query_side: Some(side),
            outcome_groups: groups,
            ..Default::default()
        })
    }

    fn cthun_shattered_preview(
        &self,
        side: MatchSide,
        owner: i64,
        played: &IndexMap<String, i64>,
    ) -> Option<CardDetailVM> {
        let cs = &self.cs;
        let tag_maps = [
            &cs.cthun_eye,
            &cs.cthun_heart,
            &cs.cthun_body,
            &cs.cthun_maw,
        ];
        let mut played_cards = Vec::new();
        let mut remaining_cards = Vec::new();
        for (piece_id, tag_map) in self
            .rules
            .counter_table_ids(T::CthunShatteredCounterCards)
            .iter()
            .filter(|id| id.contains('t'))
            .zip(tag_maps)
        {
            let Some(card) = self.cards.get_by_alias(piece_id) else {
                continue;
            };
            let is_played = tag_map.get(&owner).copied().unwrap_or(0) > 0
                || played
                    .iter()
                    .any(|(pid, &n)| n > 0 && crate::card_id::strip_set_prefix(pid) == *piece_id);
            if is_played {
                played_cards.push(card.to_lite());
            } else {
                remaining_cards.push(card.to_lite());
            }
        }
        sort_lites(&mut played_cards);
        sort_lites(&mut remaining_cards);
        let mut groups = Vec::new();
        if !played_cards.is_empty() {
            groups.push(CardDetailGroupVM {
                label_key: "pop.cthunPiecesPlayed".to_owned(),
                cards: played_cards,
                stats: None,
                checked: Some(true),
            });
        }
        if !remaining_cards.is_empty() {
            groups.push(CardDetailGroupVM {
                label_key: "pop.cthunPiecesRemaining".to_owned(),
                cards: remaining_cards,
                stats: None,
                checked: Some(false),
            });
        }
        (!groups.is_empty()).then_some(CardDetailVM {
            query_side: Some(side),
            outcome_groups: groups,
            ..Default::default()
        })
    }

    fn chaotic_tendril_preview(
        &self,
        side: MatchSide,
        title_key: &str,
        played: &IndexMap<String, i64>,
    ) -> Option<CardDetailVM> {
        let count = self
            .rules
            .count_played_against(played, T::ChaoticTendrilIds);
        let next_cost = count.saturating_add(1).min(10);
        let played_copies = self.collect_played_cards(played, None, |cid, _| {
            self.rules.counter_table_contains(T::ChaoticTendrilIds, cid)
        });
        let filter = crate::cards_db::pool_filter::GenPoolFilter {
            card_type: Some("SPELL".into()),
            cost: Some(next_cost),
            any_class: Some(true),
            exclude_self: Some(false),
            ..Default::default()
        };
        let mut next_spells = self
            .related_filter("", &filter, side, None)
            .map_or_else(Vec::new, |p| p.cards);
        sort_lites(&mut next_spells);
        next_spells.truncate(24);
        let mut outcome_groups = Vec::new();
        if !played_copies.is_empty() {
            outcome_groups.push(CardDetailGroupVM {
                label_key: "pop.genPoolPlayed".to_owned(),
                cards: played_copies,
                stats: None,
                checked: None,
            });
        }
        if !next_spells.is_empty() {
            Some(CardDetailVM {
                query_side: Some(side),
                outcome_groups,
                dynamic: Some(DynamicRelatedVM {
                    kind: DynamicRelatedKind::Genpool,
                    title_key: Some("pop.nextOutcome".to_owned()),
                    cards: next_spells,
                    ..Default::default()
                }),
                ..Default::default()
            })
        } else if !outcome_groups.is_empty() {
            Some(CardDetailVM {
                query_side: Some(side),
                outcome_groups,
                ..Default::default()
            })
        } else {
            self.pack_pool(
                side,
                title_key,
                self.table_lites(T::ChaoticTendrilIds, None),
            )
        }
    }

    fn animal_companion_preview(
        &self,
        side: MatchSide,
        owner: i64,
        title_key: &str,
    ) -> Option<CardDetailVM> {
        if let Some(dbfs) = self.latest_companion_hidden_dbfs(owner) {
            let mut beasts: Vec<_> = dbfs
                .iter()
                .filter(|&&dbf| dbf > 0)
                .filter_map(|&dbf| self.cards.get_by_dbf(dbf))
                .map(|c| c.to_lite())
                .collect();
            sort_lites(&mut beasts);
            if !beasts.is_empty() {
                return self.pack_pool(side, title_key, beasts);
            }
        }
        let target_cost = self
            .animal_companion_target_cost(side, 0, false)
            .unwrap_or(3);
        if target_cost > 3 {
            return self.cost_pool_preview(side, title_key, "MINION", Some("BEAST"), target_cost);
        }
        let extra = self
            .cs
            .extra_animal_companion
            .get(&owner)
            .copied()
            .unwrap_or(0);
        let mut base = self.table_lites(T::AnimalCompanionBaseTokens, None);
        if extra > 0 {
            let copies = extra.saturating_add(1);
            for c in &mut base {
                c.name = format!("{} (×{copies})", c.name);
            }
        }
        self.pack_pool(side, title_key, base)
    }

    fn starships_launched_preview(
        &self,
        side: MatchSide,
        mine: bool,
        title_key: &str,
    ) -> Option<CardDetailVM> {
        let opp_pid = self.resolve_opp_pid(None);
        let mut counts: IndexMap<String, i64> = IndexMap::new();
        let mut unknown_launches = 0_i64;
        for launch in &self.cs.history.starships_launched {
            let ok = if mine {
                launch.controller == self.cs.my_player_id
            } else {
                self.is_opp_controller(launch.controller, opp_pid)
            };
            if !ok {
                continue;
            }
            if launch.has_unknown_piece {
                unknown_launches += 1;
            }
            if !launch.starship_id.is_empty() {
                *counts.entry(launch.starship_id.clone()).or_insert(0) += 1;
            }
            for p in &launch.pieces {
                if !p.is_empty() {
                    *counts.entry(p.clone()).or_insert(0) += 1;
                }
            }
        }
        let mut cards: Vec<_> = counts
            .into_iter()
            .filter_map(|(cid, n)| self.lite_with_count(&cid, n))
            .collect();
        sort_lites(&mut cards);
        if cards.is_empty() && unknown_launches <= 0 {
            return None;
        }
        Some(CardDetailVM {
            query_side: Some(side),
            dynamic: Some(DynamicRelatedVM {
                kind: DynamicRelatedKind::Genpool,
                title_key: Some(title_key.to_owned()),
                cards,
                unknown_count: (unknown_launches > 0).then_some(unknown_launches),
                ..Default::default()
            }),
            ..Default::default()
        })
    }

    fn ashalon_preview(
        &self,
        side: MatchSide,
        mine: bool,
        title_key: &str,
    ) -> Option<CardDetailVM> {
        let me = self.cs.my_player_id;
        let mut counts: IndexMap<String, i64> = IndexMap::new();
        for (_, slots) in self
            .cs
            .ashalon_adapts
            .values()
            .filter(|(c, _)| (*c == me) == mine)
        {
            for &dbf in slots {
                if dbf > 0 {
                    if let Some(card) = self.cards.get_by_dbf(dbf) {
                        *counts.entry(card.id.clone()).or_insert(0) += 1;
                    }
                }
            }
        }
        let mut cards: Vec<_> = counts
            .into_iter()
            .filter_map(|(cid, n)| self.lite_with_count(&cid, n))
            .collect();
        sort_lites(&mut cards);
        self.pack_pool(side, title_key, cards)
    }

    fn imbue_preview(&self, side: MatchSide, owner: i64, title_key: &str) -> Option<CardDetailVM> {
        let cls = self
            .class_of_player(owner)
            .unwrap_or_default()
            .to_uppercase();
        let active_hp = (self.cs.imbue.get(&owner).copied().unwrap_or(0) > 0)
            .then(|| self.cs.hero_power_entity.get(&owner))
            .flatten()
            .and_then(|eid| self.cs.hero_power_cards.get(eid))
            .filter(|s| !s.is_empty())
            .map(String::as_str)
            .or_else(|| self.rules.counter_class_icon("imbue", &cls));
        let card = active_hp.and_then(|cid| self.cards.get_by_alias(cid))?;
        self.pack_pool(side, title_key, vec![card.to_lite()])
    }

    fn herald_preview(&self, side: MatchSide, owner: i64, title_key: &str) -> Option<CardDetailVM> {
        let cls = self
            .class_of_player(owner)
            .unwrap_or_default()
            .to_uppercase();
        let mut cards = Vec::new();
        for kind in ["herald", "heraldSoldier"] {
            if let Some(cid) = self.rules.counter_class_icon(kind, &cls) {
                if let Some(card) = self.cards.get_by_alias(cid) {
                    cards.push(card.to_lite());
                }
            }
        }
        sort_lites(&mut cards);
        self.pack_pool(side, title_key, cards)
    }

    fn discounted_table_preview(
        &self,
        side: MatchSide,
        title_key: &str,
        table: T,
        discount: i64,
    ) -> Option<CardDetailVM> {
        self.discounted_subset_table_preview(side, title_key, table, discount, |_| true)
    }

    fn discounted_subset_table_preview(
        &self,
        side: MatchSide,
        title_key: &str,
        table: T,
        discount: i64,
        is_discounted: impl Fn(&crate::cards_db::CardData) -> bool,
    ) -> Option<CardDetailVM> {
        let disc = discount.max(0);
        let mut cards = Vec::new();
        for cid in self.rules.counter_table_ids(table) {
            let Some(card) = self.cards.get_by_alias(cid) else {
                continue;
            };
            let mut lite = card.to_lite();
            if disc > 0 && is_discounted(card) {
                lite.cost = (lite.cost - disc).max(0);
                lite.generation_discount = Some(-disc);
            }
            cards.push(lite);
        }
        sort_lites(&mut cards);
        self.pack_pool(side, title_key, cards)
    }

    fn map_counts_preview(
        &self,
        side: MatchSide,
        title_key: &str,
        map: &IndexMap<String, i64>,
    ) -> Option<CardDetailVM> {
        let mut cards: Vec<_> = map
            .iter()
            .filter(|(_, &n)| n > 0)
            .filter_map(|(cid, &n)| self.lite_with_count(cid, n))
            .collect();
        sort_lites(&mut cards);
        self.pack_pool(side, title_key, cards)
    }

    /// 当已有本局已打/已用记录且 `n > 0` 时，同时展示已减费的回报卡组与计次记录（避免 `.or_else()` 短路吞掉减费回报）。
    fn map_counts_with_discounted_table_preview(
        &self,
        side: MatchSide,
        title_key: &str,
        map: &IndexMap<String, i64>,
        table: T,
        discount: i64,
    ) -> Option<CardDetailVM> {
        let mut counted: Vec<_> = map
            .iter()
            .filter(|(_, &n)| n > 0)
            .filter_map(|(cid, &n)| self.lite_with_count(cid, n))
            .collect();
        sort_lites(&mut counted);
        let disc = discount.max(0);
        let mut payoffs = Vec::new();
        for cid in self.rules.counter_table_ids(table) {
            let Some(card) = self.cards.get_by_alias(cid) else {
                continue;
            };
            let mut lite = card.to_lite();
            if disc > 0 {
                lite.cost = (lite.cost - disc).max(0);
                lite.generation_discount = Some(-disc);
            }
            payoffs.push(lite);
        }
        sort_lites(&mut payoffs);
        if !payoffs.is_empty() && !counted.is_empty() {
            Some(CardDetailVM {
                query_side: Some(side),
                outcome_groups: vec![CardDetailGroupVM {
                    label_key: "pop.synergy".to_owned(),
                    cards: payoffs,
                    stats: None,
                    checked: None,
                }],
                dynamic: Some(DynamicRelatedVM {
                    kind: DynamicRelatedKind::Genpool,
                    title_key: Some(title_key.to_owned()),
                    cards: counted,
                    ..Default::default()
                }),
                ..Default::default()
            })
        } else if !counted.is_empty() {
            self.pack_pool(side, title_key, counted)
        } else {
            self.pack_pool(side, title_key, payoffs)
        }
    }

    fn cost_pool_preview(
        &self,
        side: MatchSide,
        title_key: &str,
        card_type: &str,
        race: Option<&str>,
        target_cost: i64,
    ) -> Option<CardDetailVM> {
        let filter = crate::cards_db::pool_filter::GenPoolFilter {
            card_type: Some(card_type.to_owned()),
            race: race.map(str::to_owned),
            cost: Some(target_cost),
            any_class: Some(true),
            random_to_board: Some(true),
            exclude_self: Some(false),
            ..Default::default()
        };
        let mut pool = self.related_filter("", &filter, side, None)?;
        pool.cards.truncate(24);
        pool.title_key = Some(title_key.to_owned());
        Some(CardDetailVM {
            query_side: Some(side),
            dynamic: Some(pool),
            ..Default::default()
        })
    }

    fn treants_preview(
        &self,
        side: MatchSide,
        mine: bool,
        title_key: &str,
    ) -> Option<CardDetailVM> {
        let cs = &self.cs;
        let map = if mine {
            &cs.history.treant_cards.mine
        } else {
            &cs.history.treant_cards.opp
        };
        let mut cards: Vec<_> = map
            .iter()
            .filter(|(_, &n)| n > 0)
            .filter_map(|(cid, &n)| self.lite_with_count(cid, n))
            .collect();
        if cards.is_empty() {
            let count = if mine {
                cs.history.treants.mine
            } else {
                cs.history.treants.opp
            };
            if count > 0 {
                for cid in self.rules.counter_table_ids(T::TreantTokenIds) {
                    if let Some(card) = self
                        .cards
                        .get_by_alias(cid)
                        .filter(|c| is_valid_treant_card(c))
                    {
                        cards.push(card.to_lite());
                    }
                }
            }
        }
        sort_lites(&mut cards);
        self.pack_pool(side, title_key, cards)
    }

    fn watch_post_preview(
        &self,
        side: MatchSide,
        mine: bool,
        title_key: &str,
        played: &IndexMap<String, i64>,
    ) -> Option<CardDetailVM> {
        let cs = &self.cs;
        let map = if mine {
            &cs.history.watch_post_cards.mine
        } else {
            &cs.history.watch_post_cards.opp
        };
        let mut cards: Vec<_> = map
            .iter()
            .filter(|(_, &n)| n > 0)
            .filter_map(|(cid, &n)| self.lite_with_count(cid, n))
            .collect();
        if cards.is_empty() {
            cards = self.collect_played_cards(played, None, |cid, _| {
                self.rules.counter_table_contains(T::WatchPostCards, cid)
            });
        }
        if cards.is_empty() {
            let summoned = if mine {
                cs.history.watch_posts_summoned.mine
            } else {
                cs.history.watch_posts_summoned.opp
            };
            if summoned > 0 {
                cards = self.table_lites(T::WatchPostCards, None);
            }
        }
        sort_lites(&mut cards);
        self.pack_pool(side, title_key, cards)
    }

    fn kiljaeden_preview(
        &self,
        side: MatchSide,
        mine: bool,
        title_key: String,
    ) -> Option<CardDetailVM> {
        let buff = self
            .latest_of_side(&self.cs.kiljaeden_buff, mine)
            .unwrap_or(0);
        let bonus = (buff > 0).then_some([buff, buff]);
        if let Some(portal_id) = self.rules.counter_table_ids(T::KiljaedenPortalIds).first() {
            if let Some(mut pool) = self.dynamic_related_for(portal_id, side, None) {
                if !pool.cards.is_empty() {
                    for face in &mut pool.cards {
                        if !self
                            .rules
                            .counter_table_contains(T::KiljaedenIds, &face.card_id)
                        {
                            face.generation_stat_bonus = bonus;
                        }
                    }
                    pool.title_key = Some(title_key);
                    return Some(CardDetailVM {
                        query_side: Some(side),
                        dynamic: Some(pool),
                        ..Default::default()
                    });
                }
            }
        }
        self.pack_pool(side, &title_key, self.table_lites(T::KiljaedenIds, None))
    }

    fn lite_with_count(&self, card_id: &str, count: i64) -> Option<CardLiteVM> {
        let mut lite = self.cards.get_by_alias(card_id)?.to_lite();
        if count > 1 {
            lite.name = format!("{} ×{count}", lite.name);
        }
        Some(lite)
    }

    fn collect_played_cards(
        &self,
        played: &IndexMap<String, i64>,
        cast_deduct: Option<CastDeduct<'_>>,
        pred: impl Fn(&str, &crate::cards_db::CardData) -> bool,
    ) -> Vec<CardLiteVM> {
        let mut out = Vec::new();
        for (cid, &raw) in played {
            let deducted = cast_deduct.map_or(0, |(c, u)| {
                c.get(cid)
                    .copied()
                    .unwrap_or(0)
                    .saturating_add(u.get(cid).copied().unwrap_or(0))
            });
            let net = raw.saturating_sub(deducted);
            if net <= 0 {
                continue;
            }
            let Some(card) = self.cards.get_by_alias(cid) else {
                continue;
            };
            if !pred(cid, card) {
                continue;
            }
            let mut lite = card.to_lite();
            if net > 1 {
                lite.name = format!("{} ×{net}", lite.name);
            }
            out.push(lite);
        }
        sort_lites(&mut out);
        out
    }

    fn collect_grave_cards(
        &self,
        grave: &IndexMap<String, GraveEntry>,
        kind: GraveKind,
        pred: impl Fn(&str, &crate::cards_db::CardData) -> bool,
    ) -> Vec<CardLiteVM> {
        let mut out = Vec::new();
        for entry in grave.values().filter(|e| e.kind == kind && e.count > 0) {
            let Some(card) = self.cards.get_by_alias(&entry.card_id) else {
                continue;
            };
            if !pred(&entry.card_id, card) {
                continue;
            }
            let mut lite = card.to_lite();
            if entry.count > 1 {
                lite.name = format!("{} ×{}", lite.name, entry.count);
            }
            out.push(lite);
        }
        sort_lites(&mut out);
        out
    }

    fn table_lites(&self, table: T, bonus: Option<[i64; 2]>) -> Vec<CardLiteVM> {
        let mut out = Vec::new();
        for cid in self.rules.counter_table_ids(table) {
            let Some(card) = self.cards.get_by_alias(cid) else {
                continue;
            };
            let mut lite = card.to_lite();
            lite.generation_stat_bonus = bonus;
            out.push(lite);
        }
        sort_lites(&mut out);
        out
    }

    fn pack_pool(
        &self,
        side: MatchSide,
        title_key: &str,
        cards: Vec<CardLiteVM>,
    ) -> Option<CardDetailVM> {
        if cards.is_empty() {
            return None;
        }
        Some(CardDetailVM {
            query_side: Some(side),
            dynamic: Some(DynamicRelatedVM {
                kind: DynamicRelatedKind::Genpool,
                title_key: Some(title_key.to_owned()),
                cards,
                ..Default::default()
            }),
            ..Default::default()
        })
    }
}

trait CardPredExt {
    fn has_school(&self, school: &str) -> bool;
    fn is_other_class(&self, klass_upper: &str) -> bool;
}

impl CardPredExt for crate::cards_db::CardData {
    fn has_school(&self, school: &str) -> bool {
        self.spell_school
            .as_deref()
            .is_some_and(|s| s.eq_ignore_ascii_case(school))
    }

    fn is_other_class(&self, klass_upper: &str) -> bool {
        let mut classes = Vec::new();
        if let Some(c) = &self.card_class {
            classes.push(c.to_uppercase());
        }
        if let Some(cs) = &self.classes {
            classes.extend(cs.iter().map(|c| c.to_uppercase()));
        }
        classes.retain(|c| !c.is_empty() && c != "NEUTRAL");
        !classes.is_empty() && !classes.contains(&klass_upper.to_owned())
    }
}

fn sort_lites(cards: &mut [CardLiteVM]) {
    cards.sort_by(|a, b| {
        a.cost
            .cmp(&b.cost)
            .then_with(|| a.name.cmp(&b.name))
            .then_with(|| a.card_id.cmp(&b.card_id))
    });
}

#[cfg(test)]
mod tests {
    use hm_contract::counters::SpecialCounterId as C;
    use hm_contract::types::{CardQueryContext, GraveKind, MatchSide};

    use crate::cards_db::{CardData, CardsDb};
    use crate::test_support::MapCardsDb;
    use crate::tracker::model::GraveEntry;
    use crate::tracker::Tracker;

    #[test]
    fn counter_preview_respects_fatigue_exclusion_and_builds_cast_and_grave_pools() {
        assert!(!C::Fatigue.has_card_preview(false));
        assert!(!C::Fatigue.has_card_preview(true));
        assert!(C::Excavate.has_card_preview(true));
        assert!(!C::SpellsPlayed.has_card_preview(true));
        assert!(C::SpellsPlayed.has_card_preview(false));

        let db = MapCardsDb::from_cards([
            CardData {
                id: "FIRE_BOLT".into(),
                dbf_id: 11,
                name: "火焰箭".into(),
                cost: 2,
                card_type: Some("SPELL".into()),
                spell_school: Some("FIRE".into()),
                ..Default::default()
            },
            CardData {
                id: "FROST_NOVA".into(),
                dbf_id: 12,
                name: "冰霜新星".into(),
                cost: 3,
                card_type: Some("SPELL".into()),
                spell_school: Some("FROST".into()),
                ..Default::default()
            },
            CardData {
                id: "DEAD_GHOUL".into(),
                dbf_id: 13,
                name: "食尸鬼".into(),
                cost: 1,
                card_type: Some("MINION".into()),
                ..Default::default()
            },
        ]);
        let rules_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/rules");
        let rules = crate::rules::RuleSet::load(&rules_dir);
        let mut t = Tracker::new(Box::new(db)).with_rules(Box::new(rules));
        t.cs.game.in_game = true;
        t.game_start_wall = 1_700_000_000_000;
        t.cs.my_player_id = 1;
        t.cs.played.mine.insert("FIRE_BOLT".into(), 3);
        t.cs.history
            .countered_played
            .mine
            .insert("FIRE_BOLT".into(), 1);
        t.cs.played.mine.insert("FROST_NOVA".into(), 1);
        t.cs.history.grave.mine.insert(
            "DEAD_GHOUL".into(),
            GraveEntry {
                card_id: "DEAD_GHOUL".into(),
                count: 2,
                kind: GraveKind::Died,
                deaths: Vec::new(),
            },
        );

        let query = CardQueryContext {
            side: MatchSide::Me,
            entity_id: None,
            match_started_at: 1_700_000_000_000,
        };
        let spells = t
            .counter_preview(C::SpellsPlayed, &query)
            .expect("spellsPlayed preview");
        let cards = &spells.dynamic.expect("dynamic").cards;
        assert_eq!(cards.len(), 2);
        assert_eq!(cards[0].name, "火焰箭 ×2");
        assert_eq!(cards[1].name, "冰霜新星");

        let schools = t
            .counter_preview(C::Schools, &query)
            .expect("schools preview");
        assert_eq!(schools.outcome_groups.len(), 2);
        assert_eq!(schools.outcome_groups[0].label_key, "school.FIRE");
        assert_eq!(schools.outcome_groups[1].label_key, "school.FROST");

        let died = t.counter_preview(C::Died, &query).expect("died preview");
        assert_eq!(died.dynamic.expect("died pool").cards[0].name, "食尸鬼 ×2");
    }

    #[test]
    fn round1_counter_previews_cover_golem_cthun_starship_elementals_and_treants() {
        let db = MapCardsDb::from_cards([
            CardData {
                id: "TTN_900t".into(),
                dbf_id: 201,
                name: "土灵魔像".into(),
                cost: 1,
                attack: Some(2),
                health: Some(2),
                card_type: Some("MINION".into()),
                ..Default::default()
            },
            CardData {
                id: "DMF_254".into(),
                dbf_id: 202,
                name: "克苏恩，破碎之劫".into(),
                cost: 10,
                card_type: Some("MINION".into()),
                ..Default::default()
            },
            CardData {
                id: "DMF_254t3".into(),
                dbf_id: 203,
                name: "克苏恩之眼".into(),
                cost: 5,
                card_type: Some("SPELL".into()),
                ..Default::default()
            },
            CardData {
                id: "DMF_254t4".into(),
                dbf_id: 204,
                name: "克苏恩之心".into(),
                cost: 5,
                card_type: Some("SPELL".into()),
                ..Default::default()
            },
            CardData {
                id: "DMF_254t5".into(),
                dbf_id: 205,
                name: "克苏恩之躯".into(),
                cost: 5,
                card_type: Some("SPELL".into()),
                ..Default::default()
            },
            CardData {
                id: "DMF_254t7".into(),
                dbf_id: 206,
                name: "克苏恩之口".into(),
                cost: 5,
                card_type: Some("SPELL".into()),
                ..Default::default()
            },
            CardData {
                id: "GDB_100".into(),
                dbf_id: 207,
                name: "阿肯尼特防护水晶".into(),
                cost: 4,
                card_type: Some("MINION".into()),
                mechanics: Some(vec!["STARSHIP_PIECE".into(), "TAUNT".into()]),
                ..Default::default()
            },
            CardData {
                id: "ELEM_OLD".into(),
                dbf_id: 208,
                name: "远古元素".into(),
                cost: 1,
                card_type: Some("MINION".into()),
                races: Some(vec!["ELEMENTAL".into()]),
                ..Default::default()
            },
            CardData {
                id: "ELEM_NOW".into(),
                dbf_id: 209,
                name: "烈焰元素".into(),
                cost: 1,
                card_type: Some("MINION".into()),
                races: Some(vec!["ELEMENTAL".into()]),
                ..Default::default()
            },
            CardData {
                id: "EX1_158t".into(),
                dbf_id: 210,
                name: "树人".into(),
                cost: 2,
                card_type: Some("MINION".into()),
                set: Some("EXPERT1".into()),
                ..Default::default()
            },
            CardData {
                id: "LETLT_030_01".into(),
                dbf_id: 211,
                name: "佣兵树人".into(),
                cost: 4,
                card_type: Some("MINION".into()),
                set: Some("LETTUCE".into()),
                ..Default::default()
            },
            CardData {
                id: "EDR_500".into(),
                dbf_id: 212,
                name: "奔逃树人".into(),
                cost: 2,
                card_type: Some("MINION".into()),
                set: Some("EMERALD_DREAM".into()),
                collectible: false,
                ..Default::default()
            },
        ]);
        assert!(super::is_valid_treant_card(
            db.get("EX1_158t").expect("valid token")
        ));
        assert!(!super::is_valid_treant_card(
            db.get("LETLT_030_01").expect("lettuce rejected")
        ));
        assert!(!super::is_valid_treant_card(
            db.get("EDR_500").expect("uncollectible non-token rejected")
        ));

        let rules_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/rules");
        let rules = crate::rules::RuleSet::load(&rules_dir);
        let mut t = Tracker::new(Box::new(db)).with_rules(Box::new(rules));
        t.cs.game.in_game = true;
        t.game_start_wall = 1_700_000_000_000;
        t.cs.my_player_id = 1;
        let query = CardQueryContext {
            side: MatchSide::Me,
            entity_id: None,
            match_started_at: 1_700_000_000_000,
        };

        // 1. 克苏恩碎片：0 进度只展示 4 张剩余碎片，绝不混入 10 费本体；打出 1 张后分「已打出 / 剩余」两组
        let cthun0 = t
            .counter_preview(C::CthunShattered, &query)
            .expect("cthun 0/4");
        assert_eq!(cthun0.outcome_groups.len(), 1);
        assert_eq!(
            cthun0.outcome_groups[0].label_key,
            "pop.cthunPiecesRemaining"
        );
        assert_eq!(cthun0.outcome_groups[0].cards.len(), 4);
        assert!(cthun0.outcome_groups[0]
            .cards
            .iter()
            .all(|c| c.card_id != "DMF_254"));
        t.cs.cthun_eye.insert(1, 1);
        let cthun1 = t
            .counter_preview(C::CthunShattered, &query)
            .expect("cthun 1/4");
        assert_eq!(cthun1.outcome_groups.len(), 2);
        assert_eq!(cthun1.outcome_groups[0].label_key, "pop.cthunPiecesPlayed");
        assert_eq!(cthun1.outcome_groups[0].cards.len(), 1);
        assert_eq!(
            cthun1.outcome_groups[1].label_key,
            "pop.cthunPiecesRemaining"
        );
        assert_eq!(cthun1.outcome_groups[1].cards.len(), 3);

        // 2. 星舰：已阵亡但尚未发射的发射台组件仍计入可预览星舰池
        t.cs.launchpad.insert(500, 1);
        t.cs.launchpad_owner.insert(500, 1);
        t.cs.parent_card.insert(501, (500, "GDB_100".into()));
        assert!(t.has_starship_pool(true));
        let starship = t
            .counter_preview(C::Starship, &query)
            .expect("starship launchpad preview");
        assert_eq!(starship.dynamic.expect("pool").cards[0].card_id, "GDB_100");

        // 3. 元素：严格按「本回合 / 上回合」分组，绝不混入更早回合打出的元素
        t.cs.played.mine.insert("ELEM_OLD".into(), 2);
        t.cs.elemental_cards_this_turn
            .mine
            .insert("ELEM_NOW".into(), 1);
        let elems = t
            .counter_preview(C::Elementals, &query)
            .expect("elementals turn preview");
        assert_eq!(elems.outcome_groups.len(), 1);
        assert_eq!(elems.outcome_groups[0].label_key, "pop.elementalsThisTurn");
        assert_eq!(elems.outcome_groups[0].cards[0].card_id, "ELEM_NOW");
    }
}
