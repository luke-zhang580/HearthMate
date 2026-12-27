//! 牌库可靠度、抽牌池、牌库条件与拼装关联查询。

use crate::card_id::strip_set_prefix;
use indexmap::{IndexMap, IndexSet};

use crate::cards_db::{AssembleMode, CardData};
use crate::rules::deck_affect::{DeckAffectSource, HandAffectEntity};
use crate::rules::deck_model::SideboardKind;
use crate::rules::gen_pool::{GenPoolFilter, GenPoolSource};
use crate::rules::pools::{
    card_matches_draw_pool, draw_pool_card_of, draw_pool_depends_on_facts, neutral_of,
    select_deck_list, select_deck_list_branches, select_draw_pool, DeckListRule, DrawPoolFilter,
};
use hm_contract::types::{
    AssembleComponentVM, AssembleOptionRateVM, AssemblePoolVM, CardLiteVM, DeckSource,
    DynamicRelatedBranchVM, DynamicRelatedKind, DynamicRelatedVM, MatchSide,
};

use crate::tracker::related::{
    card_is_other_class, exclude_gen_pool_self, hand_affect_cards, relative_source_side,
    remaining_draw_pool_cards, resolve_deck_affect_related, sort_gen_pool, zone_matches_gen_pool,
    DeckAffectRelated,
};
use crate::tracker::Tracker;

use super::{played_ids, pool_source_of, ranked_by_games, start_deck_condition_title};

impl Tracker {
    pub(in crate::tracker) fn related_player_id(&self, side: MatchSide) -> i64 {
        match side {
            MatchSide::Me => self.cs.my_player_id,
            MatchSide::Opp => {
                let resolved = self.resolve_opp_pid(None);
                if resolved > 0 || self.cs.my_player_id <= 0 || self.bg.bg_mode {
                    return resolved;
                }
                // 英雄尚未就绪时，公开日志也可确定查询控制方；只在关联查询内兜底。
                let mut candidate = 0;
                for &pid in self
                    .cs
                    .player_names
                    .keys()
                    .chain(self.cs.history.secret_triggers.keys())
                    .chain(self.cs.history.origin_history.starting_cthun_owners.iter())
                    .chain(self.cs.history.hogger_copies.keys().map(|(actor, _)| actor))
                    .chain(
                        self.cs
                            .history
                            .beatrix_batches
                            .values()
                            .map(|batch| &batch.owner),
                    )
                    .chain(
                        self.cs
                            .history
                            .mugzee_opening_powers
                            .keys()
                            .map(|(owner, _)| owner),
                    )
                    .chain(self.cs.hero_power_entity.keys())
                    .chain(self.cs.minions_in_play.values().map(|m| &m.controller))
                    .chain(self.cs.effects.values().map(|effect| &effect.controller))
                {
                    if pid <= 0 || pid == self.cs.my_player_id {
                        continue;
                    }
                    if candidate > 0 && candidate != pid {
                        return 0;
                    }
                    candidate = pid;
                }
                candidate
            }
        }
    }

    pub(in crate::tracker) fn related_played(&self, side: MatchSide) -> &IndexMap<String, i64> {
        match side {
            MatchSide::Me => &self.cs.played.mine,
            MatchSide::Opp => &self.cs.played.opp,
        }
    }

    /// 抽牌池 `playedThisGame`：这一方本局打出过的牌（剥前缀）。打出记录有缺口时不知道，为 `None`。
    pub(in crate::tracker) fn played_this_game(&self, side: MatchSide) -> Option<Vec<&str>> {
        if self.cs.play_timeline.has_gap() {
            return None;
        }
        Some(
            played_ids(self.related_played(side))
                .map(strip_set_prefix)
                .collect(),
        )
    }

    pub(in crate::tracker) fn opponent_played_draw_candidates(&self) -> Option<Box<[String]>> {
        let side = MatchSide::Opp;
        let played = self.played_this_game(side)?;
        let cards = if self.deck_count_observed(side) && self.related_deck_unknown(side) == 0 {
            let mut deck = self.related_deck_cards(side)?;
            deck.retain(|card| played.contains(&strip_set_prefix(&card.id)));
            deck
        } else {
            // 未完全观测的牌库仍可能包含任意已公开打出牌的同名副本。
            let mut seen = IndexSet::new();
            played_ids(self.related_played(side))
                .filter_map(|id| self.cards.get_by_alias(id))
                .filter(|card| seen.insert(strip_set_prefix(&card.id)))
                .cloned()
                .collect()
        };
        let cards = sort_gen_pool(cards);
        (!cards.is_empty()).then(|| cards.into_iter().map(|card| card.id).collect())
    }

    pub(in crate::tracker) fn related_grave(
        &self,
        side: MatchSide,
    ) -> &IndexMap<String, crate::tracker::model::GraveEntry> {
        match side {
            MatchSide::Me => &self.cs.history.grave.mine,
            MatchSide::Opp => &self.cs.history.grave.opp,
        }
    }

    /// 活动卡组绑定后是否具备可供查询的卡组模型。
    /// （`!(activeSource === 'none' && entries.size === 0)`）。
    pub(in crate::tracker) fn has_imported_deck(&self) -> bool {
        !(self.active_source == DeckSource::None && self.deck.is_empty())
    }

    /// 对手卡组模型可信（`OppVM.deckModelReliable`，也是对手侧关联池的判据）。与我方的
    /// [`Self::my_deck_model_tainted`] 不是同一口径：对手的条目只来自导入的卡组码，剩余还得与日志里的
    /// 牌库张数对得上才可信；对手侧也没有卡库解析不出的未扣账抽牌。
    pub(in crate::tracker) fn opp_deck_model_reliable(&self) -> bool {
        self.cs.history.opp_deck_imported
            && !self.cs.deck_model_tainted.opp
            && !self.cs.pending_deck_exit.values().any(|p| p.opp)
            && self
                .cs
                .history
                .opp_deck
                .values()
                .map(|e| e.remaining)
                .sum::<i64>()
                == self.cs.counts.deck.opp
            && {
                let mut seen = IndexMap::<i64, i64>::new();
                self.cs.history.deck_known.opp.values().all(|known| {
                    let Some(entry) = self
                        .cards
                        .get_by_alias(&known.card_id)
                        .and_then(|card| self.cs.history.opp_deck.get(card.dbf_id))
                    else {
                        return false;
                    };
                    let copies = seen.entry(entry.dbf_id).or_default();
                    *copies += 1;
                    *copies <= entry.remaining
                })
            }
    }

    /// 整副变形、挂账的匿名离库或卡库查不到的抽牌：我方卡组模型的 `remaining`
    /// 只是上界（`DeckVM.modelTainted` 与我方关联池同一口径）。
    pub(in crate::tracker) fn my_deck_model_tainted(&self) -> bool {
        self.cs.deck_model_tainted.mine
            || self.cs.pending_deck_exit.values().any(|p| p.mine)
            || !self.cs.history.my_unresolved_draws.is_empty()
    }

    pub(in crate::tracker) fn my_related_deck_reliable(&self) -> bool {
        self.has_imported_deck() && !self.my_deck_model_tainted()
    }

    /// 整副牌库替换中某张牌是否公开豁免不变形（如 `DMF_108` 愚人套牌豁免非随从外？不对，豁免非法术；
    /// `DRG_062`/`EDR_873` 豁免非中立；`VAC_941` 豁免术士职业牌）。与 `DeckTransformTarget` 共享唯一口径。
    pub(in crate::tracker) fn deck_replacement_exempt(source: &str, card: &CardData) -> bool {
        match strip_set_prefix(source) {
            "DRG_062" | "EDR_873" => neutral_of(&draw_pool_card_of(card)) == Some(false),
            "VAC_941" => card
                .classes
                .as_deref()
                .filter(|classes| !classes.is_empty())
                .map_or_else(
                    || card.card_class.as_deref() == Some("WARLOCK"),
                    |classes| classes.iter().any(|class| class == "WARLOCK"),
                ),
            "DMF_108" => card
                .card_type
                .as_deref()
                .is_some_and(|kind| !matches!(kind, "" | "INVALID" | "SPELL")),
            _ => false,
        }
    }

    /// 该替换效果是否只变形牌库子集（存在公开豁免牌类别）。
    pub(in crate::tracker) fn deck_replacement_is_partial(source: &str) -> bool {
        matches!(
            strip_set_prefix(source),
            "DRG_062" | "EDR_873" | "VAC_941" | "DMF_108"
        )
    }

    /// 整副牌库替换会使导入牌表失效，除非剩余每张牌都已核明且不受该替换影响。
    pub(in crate::tracker) fn note_deck_replacement(&mut self, side: MatchSide, source: &str) {
        let (size, deck, reliable) = match side {
            MatchSide::Me => (
                self.cs.counts.deck.mine,
                &self.deck,
                self.my_related_deck_reliable(),
            ),
            MatchSide::Opp => (
                self.cs.counts.deck.opp,
                &self.cs.history.opp_deck,
                self.opp_deck_model_reliable(),
            ),
        };
        let exempt = |card: &CardData| Self::deck_replacement_exempt(source, card);
        if self.deck_count_observed(side) {
            let mut known_count = 0;
            if self.publicly_guaranteed_deck_copies(side).all(|card| {
                known_count += 1;
                exempt(card)
            }) && known_count <= size
            {
                if reliable {
                    if deck.values().map(|entry| entry.remaining).sum::<i64>() == size
                        && deck
                            .values()
                            .filter(|entry| entry.remaining > 0)
                            .all(|entry| self.cards.get_by_dbf(entry.dbf_id).is_some_and(exempt))
                    {
                        return;
                    }
                } else if known_count == size {
                    return;
                }
            }
        }
        match side {
            MatchSide::Me => self.cs.deck_model_tainted.mine = true,
            MatchSide::Opp => self.cs.deck_model_tainted.opp = true,
        }
    }

    pub(super) fn deck_count_observed(&self, side: MatchSide) -> bool {
        !(self.cs.game.in_game || self.cs.game.result.is_some())
            || match side {
                MatchSide::Me => self.cs.counts.deck_known.mine,
                MatchSide::Opp => self.cs.counts.deck_known.opp,
            }
    }

    /// 只用导入且仍可靠的模型或日志明确揭示的在库实体，不把套牌猜测当成已知牌。
    pub(in crate::tracker) fn related_deck_cards(&self, side: MatchSide) -> Option<Vec<CardData>> {
        if side == MatchSide::Me {
            return self
                .my_related_deck_reliable()
                .then(|| self.remaining_draw_pool(&DrawPoolFilter::default()));
        }
        // 对手的未知张数只能由牌库张数推出；未观测时不能把已知部分当成完整池。
        if !self.deck_count_observed(side) {
            return None;
        }
        if self.opp_deck_model_reliable() {
            return Some(remaining_draw_pool_cards(
                self.cs.history.opp_deck.values(),
                &*self.cards,
                &DrawPoolFilter::default(),
            ));
        }
        if !self.cs.game.in_game
            && self.cs.history.deck_known.opp.is_empty()
            && self.cs.counts.deck.opp == 0
        {
            return None;
        }
        Some(self.public_deck_candidates(MatchSide::Opp))
    }

    /// Card faces are distinct, but each publicly identified copy occupies one slot.
    pub(super) fn public_deck_copies(&self, side: MatchSide) -> impl Iterator<Item = &CardData> {
        let known = match side {
            MatchSide::Me => &self.cs.history.deck_known.mine,
            MatchSide::Opp => &self.cs.history.deck_known.opp,
        };
        known
            .values()
            .filter_map(|entry| self.cards.get_by_alias(&entry.card_id))
            .chain(self.beatrix_deck_faces(side).map(|(_, face)| face))
    }

    /// 仅返回「纯凭公开事件即可保证仍在牌库中」的已知副本（R17.1-04 / R17.5-03 双侧零泄漏证明口径）：
    /// 双侧统一保留 `seen_at_hidden_exits == hidden_non_top_exits(side)` 的条目
    /// （与实际被暗抽/暗偷的是已知牌还是未知牌完全无关，严禁读 `hidden_left_deck`）。
    pub(super) fn publicly_guaranteed_deck_copies(
        &self,
        side: MatchSide,
    ) -> impl Iterator<Item = &CardData> {
        let hidden_exits = self.hidden_non_top_exits(side);
        let known = match side {
            MatchSide::Me => &self.cs.history.deck_known.mine,
            MatchSide::Opp => &self.cs.history.deck_known.opp,
        };
        known
            .values()
            .filter(move |entry| entry.seen_at_hidden_exits == hidden_exits)
            .filter_map(|entry| self.cards.get_by_alias(&entry.card_id))
            .chain(
                self.beatrix_guaranteed_deck_faces(side)
                    .map(|(_, face)| face),
            )
    }

    pub(in crate::tracker) fn current_deck_has_minion(&self, side: MatchSide) -> Option<bool> {
        fn minion_presence<'a>(cards: impl Iterator<Item = Option<&'a CardData>>) -> Option<bool> {
            let mut known = Some(false);
            for card in cards {
                match card.and_then(|card| card.card_type.as_deref()) {
                    Some("MINION") => return Some(true),
                    Some("SPELL" | "WEAPON" | "HERO" | "LOCATION") => (),
                    _ => known = None,
                }
            }
            known
        }

        let observed_size = self.observed_current_deck_size(side);
        if let Some(size) = observed_size {
            let public: Vec<_> = self.publicly_guaranteed_deck_copies(side).collect();
            let known = public.len() as i64;
            if known > size {
                return None;
            }
            let presence = minion_presence(public.into_iter().map(Some));
            if presence == Some(true) || known == size {
                return presence;
            }
        }
        match side {
            MatchSide::Me => {
                let deck = self.my_deck_copies_matching_size(observed_size)?;
                minion_presence(deck.iter().map(|(card, _)| Some(card)))
            }
            MatchSide::Opp if observed_size.is_some() && self.opp_deck_model_reliable() => {
                minion_presence(
                    self.cs
                        .history
                        .opp_deck
                        .values()
                        .filter(|entry| entry.remaining > 0)
                        .map(|entry| self.cards.get_by_dbf(entry.dbf_id)),
                )
            }
            MatchSide::Opp => None,
        }
    }

    fn my_deck_copies_matching_size(
        &self,
        observed_size: Option<i64>,
    ) -> Option<Vec<(CardData, i64)>> {
        self.my_deck_copies().filter(|deck| {
            observed_size
                .is_none_or(|size| size == deck.iter().map(|(_, count)| count).sum::<i64>())
        })
    }

    fn observed_current_deck_size(&self, side: MatchSide) -> Option<i64> {
        ((self.cs.game.in_game || self.cs.game.result.is_some()) && self.deck_count_observed(side))
            .then_some(match side {
                MatchSide::Me => self.cs.counts.deck.mine,
                MatchSide::Opp => self.cs.counts.deck.opp,
            })
    }

    /// 即使其余牌库未知，只要确认存在一对同名牌即可判定宇宙战吼不成立。
    pub(in crate::tracker) fn known_current_deck_duplicates(
        &self,
        card_id: &str,
        side: MatchSide,
    ) -> bool {
        let Some(rule) = self
            .rules
            .deck_condition_of(card_id)
            .filter(|rule| rule.duplicates == Some(true) && rule.start_deck != Some(true))
        else {
            return false;
        };
        let observed_size = self.observed_current_deck_size(side);
        let modeled = match side {
            MatchSide::Me => self.my_deck_copies_matching_size(observed_size),
            MatchSide::Opp if observed_size.is_some() && self.opp_deck_model_reliable() => self
                .cs
                .history
                .opp_deck
                .values()
                .filter(|entry| entry.remaining > 0)
                .map(|entry| {
                    self.cards
                        .get_by_dbf(entry.dbf_id)
                        .map(|card| (card.clone(), entry.remaining))
                })
                .collect(),
            MatchSide::Opp => None,
        };
        if modeled
            .and_then(|deck| select_deck_list(card_id, rule, &deck))
            .is_some_and(|cards| !cards.is_empty())
        {
            return true;
        }
        let Some(size) = observed_size else {
            return false;
        };
        let public: Vec<_> = self
            .publicly_guaranteed_deck_copies(side)
            .map(|face| (face.clone(), 1))
            .collect();
        public.len() as i64 <= size
            && select_deck_list(card_id, rule, &public).is_some_and(|cards| !cards.is_empty())
    }

    pub(super) fn public_deck_candidates(&self, side: MatchSide) -> Vec<CardData> {
        let mut seen = IndexSet::new();
        sort_gen_pool(
            self.public_deck_copies(side)
                .filter(|c| seen.insert(&c.id))
                .cloned()
                .collect(),
        )
    }

    pub(super) fn publicly_guaranteed_deck_candidates(&self, side: MatchSide) -> Vec<CardData> {
        let mut seen = IndexSet::new();
        sort_gen_pool(
            self.publicly_guaranteed_deck_copies(side)
                .filter(|c| seen.insert(&c.id))
                .cloned()
                .collect(),
        )
    }

    /// 仅排除当前仍占据牌库槽位的法术；单凭导入的起始牌表不足以构成现存证据。
    pub(in crate::tracker) fn confirmed_opponent_deck_spells(
        &self,
        caster: MatchSide,
    ) -> Vec<String> {
        let side = crate::tracker::related::other_side(caster);
        let counted = self.deck_count_observed(side);
        let size = match side {
            MatchSide::Me => self.cs.counts.deck.mine,
            MatchSide::Opp => self.cs.counts.deck.opp,
        };
        let public: Vec<_> = self.publicly_guaranteed_deck_copies(side).collect();
        if counted && public.len() as i64 > size {
            return Vec::new();
        }
        let trusted_model = counted
            && match side {
                MatchSide::Opp => self.opp_deck_model_reliable(),
                MatchSide::Me => {
                    self.my_related_deck_reliable()
                        && self
                            .deck
                            .values()
                            .map(|entry| entry.remaining.max(0))
                            .sum::<i64>()
                            + self
                                .cs
                                .created
                                .values()
                                .map(|count| (*count).max(0))
                                .sum::<i64>()
                            == size
                }
            };
        let mut spells: IndexSet<_> = public
            .into_iter()
            .filter(|card| card.card_type.as_deref() == Some("SPELL"))
            .map(|card| card.id.clone())
            .collect();
        if let Some(deck) = trusted_model
            .then(|| self.related_deck_cards(side))
            .flatten()
        {
            spells.extend(
                deck.into_iter()
                    .filter(|card| card.card_type.as_deref() == Some("SPELL"))
                    .map(|card| card.id),
            );
        }
        spells.into_iter().collect()
    }

    pub(super) fn unmodeled_own_deck_observed(&self, deck_side: MatchSide) -> bool {
        deck_side == MatchSide::Me
            && (self.cs.game.in_game || self.cs.game.result.is_some())
            && self.deck_count_observed(MatchSide::Me)
            && !self.has_imported_deck()
            && !self.my_deck_model_tainted()
    }

    /// Keep the entity attached to each visible copy when no complete deck list is available.
    pub(in crate::tracker) fn unbound_highlight_deck(
        &self,
        side: MatchSide,
    ) -> Option<std::borrow::Cow<'_, IndexMap<i64, crate::tracker::session::DeckKnownEntry>>> {
        let size = match side {
            MatchSide::Me if self.unmodeled_own_deck_observed(side) => self.cs.counts.deck.mine,
            MatchSide::Opp if self.deck_count_observed(side) && !self.opp_deck_model_reliable() => {
                self.cs.counts.deck.opp
            }
            _ => return None,
        };
        let known = self.deck_known_with_beatrix(side);
        (known.len() as i64 <= size).then_some(known)
    }

    // Render independently eligible, publicly identified copies when a full deck pool cannot be resolved.
    // The partial list is never passed to the inference path that can assign a face to a hidden card.
    pub(super) fn known_hand_deck_pool(
        &self,
        id: &str,
        side: MatchSide,
        entity: i64,
    ) -> Option<DynamicRelatedVM> {
        if !self
            .identified_hand_cards(side)
            .into_iter()
            .any(|(held, face)| held == entity && face == id)
        {
            return None;
        }
        self.known_deck_gen_pool(id, side)
    }

    pub(in crate::tracker) fn known_deck_gen_pool(
        &self,
        id: &str,
        side: MatchSide,
    ) -> Option<DynamicRelatedVM> {
        self.known_deck_gen_pool_for_filter(id, side, self.rules.gen_pool_of(id)?)
    }

    pub(in crate::tracker) fn banker_deck_related(
        &self,
        side: MatchSide,
        quickdraw: bool,
    ) -> Option<DynamicRelatedVM> {
        let id = crate::card_id::BENEVOLENT_BANKER;
        let mut filter = self.rules.gen_pool_of(id)?.clone();
        if quickdraw {
            filter.source = Some(GenPoolSource::OppDeck);
        }
        self.related_filter(id, &filter, side, None)
            .or_else(|| self.known_deck_gen_pool_for_filter(id, side, &filter))
    }

    fn known_deck_gen_pool_for_filter(
        &self,
        id: &str,
        side: MatchSide,
        filter: &GenPoolFilter,
    ) -> Option<DynamicRelatedVM> {
        let source @ (GenPoolSource::Deck | GenPoolSource::OppDeck) = filter.source? else {
            return None;
        };
        let simple = GenPoolFilter {
            source: Some(source),
            card_type: filter.card_type.clone(),
            race: filter.race.clone(),
            ids: filter.ids.clone(),
            any_class: filter.any_class,
            exclude_self: filter.exclude_self,
            ..Default::default()
        };
        if *filter != simple {
            return None;
        }
        let deck_side = relative_source_side(source, side);
        let (size, uncertain) = match deck_side {
            MatchSide::Me => (self.cs.counts.deck.mine, self.my_deck_model_tainted()),
            MatchSide::Opp => (
                self.cs.counts.deck.opp,
                self.cs.deck_model_tainted.opp || self.cs.pending_deck_exit.values().any(|p| p.opp),
            ),
        };
        if uncertain
            || !self.deck_count_observed(deck_side)
            || self.publicly_guaranteed_deck_copies(deck_side).count() as i64 > size
        {
            return None;
        }
        let candidates = self
            .publicly_guaranteed_deck_candidates(deck_side)
            .into_iter()
            .filter(|face| zone_matches_gen_pool(face, filter, None))
            .collect();
        let cards = exclude_gen_pool_self(id, filter, candidates);
        (!cards.is_empty()).then(|| DynamicRelatedVM {
            kind: DynamicRelatedKind::Genpool,
            title_key: Some("pop.confirmedDeckCandidates".into()),
            pool_source: Some(pool_source_of(source)),
            cards: cards.iter().map(CardData::to_lite).collect(),
            ..Default::default()
        })
    }

    pub(in crate::tracker) fn opposing_deck_candidates(
        &self,
        deck_side: MatchSide,
    ) -> Option<Vec<CardData>> {
        let (identified, total) = match deck_side {
            MatchSide::Me => (
                self.cs.history.deck_known.mine.len(),
                self.cs.counts.deck.mine,
            ),
            MatchSide::Opp => (
                self.cs.history.deck_known.opp.len(),
                self.cs.counts.deck.opp,
            ),
        };
        let identified = identified + self.beatrix_deck_faces(deck_side).count();
        if self.deck_count_observed(deck_side) && (identified as i64) > total {
            return None;
        }
        if self.unmodeled_own_deck_observed(deck_side) {
            return Some(self.public_deck_candidates(deck_side));
        }
        self.related_deck_cards(deck_side)
    }

    pub(in crate::tracker) fn related_deck_unknown(&self, side: MatchSide) -> i64 {
        if side == MatchSide::Me {
            // 模型被污染时整副牌库都按未知计（`any` 并集会跳过展不开的牌库子池）。
            if self.my_deck_model_tainted() {
                return self.cs.counts.deck.mine.max(0);
            }
            // 张数未观测时，可靠模型里身份未知的只有记账的隐藏洗入。
            if !self.deck_count_observed(side) {
                return self.cs.created.get("?").copied().unwrap_or(0).max(0);
            }
            return self.unknown_in_deck_count();
        }
        let known = if self.opp_deck_model_reliable() {
            self.cs
                .history
                .opp_deck
                .values()
                .filter(|e| self.cards.get_by_dbf(e.dbf_id).is_some())
                .map(|e| e.remaining.max(0))
                .sum()
        } else {
            self.publicly_guaranteed_deck_copies(MatchSide::Opp).count() as i64
        };
        self.cs.counts.deck.opp.saturating_sub(known).max(0)
    }

    /// 对手没有对称的获得/复制账；这些规则保留未知，不能套用我方来源证据。
    pub(super) fn opp_deck_affect_related(
        &self,
        card_id: &str,
    ) -> Option<Option<DeckAffectRelated>> {
        let rule = self.rules.deck_affect_of(card_id);
        let draw = self.rules.draw_pool_of(card_id);
        if rule.is_none() && draw.is_none() {
            return None;
        }
        if let Some(hand) = rule.filter(|r| r.source == DeckAffectSource::Hand) {
            if hand.gained.is_some()
                || hand.copied_from_opponent.is_some()
                || hand.include_deck == Some(true)
            {
                return Some(None);
            }
            let klass = self.class_of_player(self.related_player_id(MatchSide::Opp));
            if hand.other_class.is_some() && klass.is_none() {
                return Some(None);
            }
            // 过滤器带对手侧没有等价物的键：整块不出，不把条件静默放宽
            let Some(filter) = crate::tracker::related::hand_pool_filter(&hand.filter) else {
                return Some(None);
            };
            // 拼装半段判不出 / 挂着赋予机制的附魔：整块不出
            let Some(mut cards) =
                self.hand_gen_pool(&filter, klass.as_deref(), MatchSide::Opp, None)
            else {
                return Some(None);
            };
            cards.retain(|c| {
                hand.other_class.is_none_or(|want| {
                    klass.as_deref().and_then(|k| card_is_other_class(c, k)) == Some(want)
                })
            });
            let mut unknown = self.related_hand_unknowns(&filter, MatchSide::Opp, None);
            if hand.other_class.is_some() {
                for (eid, rec) in &self.cs.opp_hand {
                    if rec
                        .card_id
                        .as_deref()
                        .and_then(|id| self.cards.get_by_alias(id))
                        .is_some_and(|card| {
                            klass
                                .as_deref()
                                .and_then(|k| card_is_other_class(card, k))
                                .is_none()
                        })
                    {
                        unknown.add_hand_entity(MatchSide::Opp, *eid);
                    }
                }
            }
            // 对手手里身份隐藏的牌拿不准是否受影响：有就整块不出
            if unknown.count().is_some() {
                return Some(None);
            }
            if !cards.is_empty() {
                return Some(Some(DeckAffectRelated {
                    kind: DynamicRelatedKind::Affected,
                    affect_kind: hand.affect,
                    cards,
                    unknown_count: None,
                    pool_source: hand
                        .affect
                        .and_then(crate::tracker::related::hand_affect_pool_source),
                }));
            }
            if draw.is_none() {
                return Some(None);
            }
        }
        let Some(filter) = draw.or_else(|| rule.map(|r| &r.filter)) else {
            return Some(None);
        };
        let Some(cards) = self.related_deck_cards(MatchSide::Opp) else {
            return Some(None);
        };
        // 补充事实未知的牌在不在池里说不准：整块不出
        if draw_pool_depends_on_facts(card_id, filter, &cards, &|c| self.facts_unknown(c)) {
            return Some(None);
        }
        // 对手没有逐张的洗入来源账：要求「不在起始套牌」的分支保持未知。
        let Some(cards) = select_draw_pool(card_id, filter, &cards, None) else {
            return Some(None);
        };
        // 对手牌库里身份隐藏的牌拿不准是否符合过滤条件：有就整块不出
        if self.related_deck_unknown(MatchSide::Opp) > 0 {
            return Some(None);
        }
        if draw.is_none() && cards.is_empty() {
            return Some(None);
        }
        Some(Some(DeckAffectRelated {
            kind: if draw.is_some() {
                DynamicRelatedKind::Drawpool
            } else {
                DynamicRelatedKind::Affected
            },
            affect_kind: rule
                .filter(|r| r.source == DeckAffectSource::Deck)
                .and_then(|r| r.affect),
            cards,
            unknown_count: None,
            pool_source: None,
        }))
    }

    /// 剩余抽牌池：卡组剩余牌，加上身份已知的洗入牌。
    ///
    /// 洗入牌（`cs.created`，非「?」桶）同样在牌库里：抽牌池与
    /// 与 deckAffect 的 deck 来源和生成池 Deck 来源使用同一集合。
    pub(super) fn remaining_draw_pool(
        &self,
        filter: &DrawPoolFilter,
    ) -> Vec<crate::cards_db::CardData> {
        let mut cards =
            remaining_draw_pool_cards(self.deck.entries().values(), &*self.cards, filter);
        let before = cards.len();
        for (card_id, n) in &self.cs.created {
            if *n <= 0 || card_id == "?" {
                continue;
            }
            let Some(c) = self.cards.get_by_alias(card_id) else {
                continue;
            };
            if card_matches_draw_pool(&draw_pool_card_of(c), filter)
                && !cards.iter().any(|x| x.id == c.id)
            {
                cards.push(c.clone());
            }
        }
        if cards.len() == before {
            return cards;
        }
        sort_gen_pool(cards)
    }

    /// 计算手牌或牌库联动规则的关联区块。
    pub(super) fn deck_affect_related(
        &self,
        card_id: &str,
        side: MatchSide,
    ) -> Option<Option<crate::tracker::related::DeckAffectRelated>> {
        if strip_set_prefix(card_id) == "JAIL_434" {
            let actor = self.related_player_id(side);
            let mut copies = IndexMap::new();
            for (entity, id) in self.identified_hand_cards(side) {
                if self.confirmed_opponent_copy(entity, actor, id) {
                    if let Some(card) = self.cards.get_by_alias(id) {
                        copies.entry(id).or_insert(card);
                    }
                }
            }
            return Some((!copies.is_empty()).then(|| DeckAffectRelated {
                kind: DynamicRelatedKind::Affected,
                affect_kind: Some(hm_contract::types::AffectKind::CostReduce),
                cards: sort_gen_pool(copies.into_values().cloned().collect()),
                unknown_count: None,
                pool_source: None,
            }));
        }
        if side == MatchSide::Opp {
            return self.opp_deck_affect_related(card_id);
        }
        let rule = self.rules.deck_affect_of(card_id);
        // 实体上下文只在真有手牌规则时才建（每次弹层查询都要遍历手牌 + 获得账）
        let entities = rule
            .filter(|r| r.source == DeckAffectSource::Hand)
            .map(|_| self.hand_affect_entities())
            .unwrap_or_default();
        let draw = self.rules.draw_pool_of(card_id);
        // 卡组模型不可靠时牌库侧（抽牌池 / 牌库加成）不展开，手牌侧照常。
        let hit = resolve_deck_affect_related(
            rule,
            draw,
            self.my_related_deck_reliable(),
            &|f| self.query_draw_pool(card_id, f),
            &|rule| hand_affect_cards(entities.iter(), &*self.cards, rule),
            &|rule| {
                (rule.include_deck == Some(true)).then(|| self.related_deck_unknown(MatchSide::Me))
            },
        );
        // 牌库侧的块（抽牌池、牌库加成）遇到身份隐藏的牌：只有“只取洗入牌、别无条件”且未知的
        // 全是隐藏洗入时，它们才确定在池里，按背面朝上计数；其余拿不准，整块不出。
        let unknown = self.related_deck_unknown(MatchSide::Me);
        if unknown == 0 {
            // 牌库里没有受影响的牌：整块不出（抽牌池照常给空表）
            return hit.map(|r| {
                r.filter(|r| r.kind != DynamicRelatedKind::Affected || !r.cards.is_empty())
            });
        }
        let hidden = self.cs.created.get("?").copied().unwrap_or(0);
        let deck_rule = rule.filter(|r| r.source == DeckAffectSource::Deck);
        let created_only = draw
            .or_else(|| deck_rule.map(|r| &r.filter))
            .is_some_and(|f| {
                f.not_in_initial_deck == Some(true)
                    && DrawPoolFilter {
                        not_in_initial_deck: None,
                        ..f.clone()
                    } == DrawPoolFilter::default()
            });
        hit.map(|r| {
            r.and_then(|mut r| {
                if r.kind != DynamicRelatedKind::Drawpool && deck_rule.is_none() {
                    return Some(r);
                }
                (created_only && unknown == hidden).then(|| {
                    r.unknown_count = Some(hidden);
                    r
                })
            })
        })
    }

    /// 抽牌池 / 牌库联动的候选：卡组剩余与已知洗入牌分开交给 [`select_draw_pool`]，
    /// 「不在起始套牌」「排除自身」「费用最高 / 最低」这类条件只能对集合判定。
    /// 补充事实未知的牌让成员拿不准时为 `None`。
    pub(super) fn query_draw_pool(
        &self,
        card_id: &str,
        filter: &DrawPoolFilter,
    ) -> Option<Vec<CardData>> {
        let all = DrawPoolFilter::default();
        let mut initial =
            remaining_draw_pool_cards(self.deck.entries().values(), &*self.cards, &all);
        let mut created: Vec<CardData> = self
            .cs
            .created
            .iter()
            .filter(|(id, n)| **n > 0 && id.as_str() != "?")
            .filter_map(|(id, _)| self.cards.get_by_alias(id).cloned())
            .collect();
        if filter.played_this_game == Some(true) {
            let played = self.played_this_game(MatchSide::Me)?;
            initial.retain(|c| played.contains(&strip_set_prefix(&c.id)));
            created.retain(|c| played.contains(&strip_set_prefix(&c.id)));
        }
        if draw_pool_depends_on_facts(card_id, filter, initial.iter().chain(&created), &|c| {
            self.facts_unknown(c)
        }) {
            return None;
        }
        let cards = select_draw_pool(card_id, filter, &initial, Some(&created)).unwrap_or_default();
        Some(sort_gen_pool(cards))
    }

    /// 己方牌库里的每种牌和张数：卡组剩余与已知洗入牌按卡牌 id 合并。牌库模型不可靠、牌库里有
    /// 身份隐藏的牌、或有卡库查不到的牌时，牌库内容拿不准，返回 `None`。
    pub(super) fn my_deck_copies(&self) -> Option<Vec<(CardData, i64)>> {
        if !self.my_related_deck_reliable() || self.related_deck_unknown(MatchSide::Me) > 0 {
            return None;
        }
        let mut out: IndexMap<String, (CardData, i64)> = IndexMap::new();
        for e in self.deck.entries().values().filter(|e| e.remaining > 0) {
            let card = self.cards.get_by_dbf(e.dbf_id)?;
            out.entry(card.id.clone())
                .or_insert_with(|| (card.clone(), 0))
                .1 += e.remaining;
        }
        for (id, n) in &self.cs.created {
            if *n <= 0 || id == "?" {
                continue;
            }
            let card = self.cards.get_by_alias(id)?;
            out.entry(card.id.clone())
                .or_insert_with(|| (card.clone(), 0))
                .1 += *n;
        }
        Some(out.into_values().collect())
    }

    pub(super) fn deck_copy_counts(&self, side: MatchSide) -> Option<IndexMap<String, i64>> {
        match side {
            MatchSide::Me => Some(
                self.my_deck_copies()?
                    .into_iter()
                    .map(|(c, n)| (c.id, n))
                    .collect(),
            ),
            MatchSide::Opp => {
                if !self.cs.history.opp_deck_imported
                    || !self.opp_deck_model_reliable()
                    || self.related_deck_unknown(MatchSide::Opp) > 0
                {
                    return None;
                }
                let mut out: IndexMap<String, i64> = IndexMap::new();
                for e in self
                    .cs
                    .history
                    .opp_deck
                    .entries()
                    .values()
                    .filter(|e| e.remaining > 0)
                {
                    let card = self.cards.get_by_dbf(e.dbf_id)?;
                    *out.entry(card.id.clone()).or_insert(0) += e.remaining;
                }
                Some(out)
            }
        }
    }

    /// 牌库清单（玛加萨“抽到后会留在手里的牌”、克洛诺戈尔“你抽到的 / 对手抽走的”）。
    /// 只看己方牌库。
    pub(super) fn deck_list_related(
        &self,
        card_id: &str,
        side: MatchSide,
        rule: &DeckListRule,
    ) -> Option<DynamicRelatedVM> {
        if side == MatchSide::Opp {
            return None;
        }
        let deck = self.my_deck_copies()?;
        let lite = |cards: Vec<CardData>| -> Vec<CardLiteVM> {
            sort_gen_pool(cards).iter().map(CardData::to_lite).collect()
        };
        let title_key = rule.title.map(|t| t.key().to_owned());
        if let Some(filter) = &rule.filter {
            return Some(DynamicRelatedVM {
                kind: DynamicRelatedKind::Drawpool,
                title_key,
                cards: lite(select_deck_list(card_id, filter, &deck)?),
                ..DynamicRelatedVM::default()
            });
        }
        let branches = rule.branches.as_deref()?;
        let filters: Vec<&DrawPoolFilter> = branches.iter().map(|b| &b.filter).collect();
        let picked = select_deck_list_branches(card_id, &filters, &deck)?;
        let out: Vec<DynamicRelatedBranchVM> = branches
            .iter()
            .zip(picked)
            .map(|(b, cards)| DynamicRelatedBranchVM {
                label: b.label.clone(),
                cards: lite(cards),
                pool_source: None,
                unknown_count: None,
            })
            .collect();
        Some(DynamicRelatedVM {
            kind: DynamicRelatedKind::Drawpool,
            title_key,
            cards: out.first().map(|b| b.cards.clone()).unwrap_or_default(),
            branches: Some(out),
            ..DynamicRelatedVM::default()
        })
    }

    pub(super) fn mugzee_details(
        &self,
        side: MatchSide,
        source: Option<i64>,
    ) -> Option<DynamicRelatedVM> {
        let owner = self.related_player_id(side);
        let mut records =
            self.cs
                .history
                .mugzee_opening_powers
                .iter()
                .filter(|((player, entity), _)| {
                    *player == owner && source.is_none_or(|id| id == *entity)
                });
        let observed = records.next().map(|(_, powers)| powers);
        let mut branches = Vec::new();
        let mut push = |label: &str, cards: Vec<CardLiteVM>| {
            if !cards.is_empty() {
                branches.push(DynamicRelatedBranchVM {
                    label: label.into(),
                    cards,
                    ..Default::default()
                });
            }
        };
        if records.next().is_none() {
            if let Some(powers) = observed {
                push(
                    "mugzeeGranted",
                    powers
                        .values()
                        .filter_map(|id| self.cards.get_by_alias(id))
                        .map(CardData::to_lite)
                        .collect(),
                );
            }
        }
        if observed.is_some()
            || source.is_none_or(|id| self.public_original_deck_entity(id, side == MatchSide::Me))
        {
            if let Some(deck) = self.start_deck_copies(side).filter(|deck| {
                deck.iter()
                    .any(|(card, _)| card.id == crate::card_id::MUG_ZEE)
                    && deck.iter().all(|(card, _)| {
                        matches!(
                            card.card_type.as_deref(),
                            Some("MINION" | "SPELL" | "WEAPON" | "HERO" | "LOCATION")
                        )
                    })
            }) {
                let mut minions = Vec::new();
                let mut spells = Vec::new();
                for (card, copies) in deck {
                    match card.card_type.as_deref() {
                        Some("MINION") if card.id != crate::card_id::MUG_ZEE || copies > 1 => {
                            minions.push(card)
                        }
                        Some("SPELL") => spells.push(card),
                        _ => {}
                    }
                }
                let mut eligible = Vec::new();
                let conditions = [
                    (minions, "JAIL_800hp1", "mugzeeOtherMinions"),
                    (spells, "JAIL_800hp2", "mugzeeSpells"),
                ];
                // A manually selected list may belong to a different game.
                // A public grant takes precedence over a contradictory list.
                if !conditions.iter().any(|(blockers, power, _)| {
                    !blockers.is_empty()
                        && observed.is_some_and(|powers| powers.values().any(|id| id == power))
                }) {
                    for (blockers, power, label) in conditions {
                        if blockers.is_empty() {
                            eligible.extend(self.cards.get_by_alias(power).map(CardData::to_lite));
                        } else {
                            push(
                                label,
                                sort_gen_pool(blockers)
                                    .iter()
                                    .map(CardData::to_lite)
                                    .collect(),
                            );
                        }
                    }
                    if observed.is_none() {
                        push("mugzeeEligible", eligible);
                    }
                }
            }
        }
        Some(DynamicRelatedVM {
            kind: DynamicRelatedKind::Affected,
            cards: branches.first()?.cards.clone(),
            branches: Some(branches),
            ..Default::default()
        })
    }

    /// 己方起始卡组里的每种牌和张数：导入卡组的起始张数（`DeckEntry::initial`），不随抽牌、洗入变化。
    /// 「如果你的套牌里没有相同的牌 / 没有法术牌」（[`Tracker::deck_condition_for`] 的 `startDeck`）与
    /// 「起始随从的总消耗」（威拉诺兹，`condition_hints`）共用这一份清单，两处口径不会再分叉。
    ///
    /// 卡组没导入、模型不可靠（导入的可能不是这副）或有卡库查不到的牌时，起始卡组拿不准，返回 `None`。
    /// 卡组带组卡时并入牌库的备牌区（Commander Beatrix `JAIL_397` 的 10 张复制，`deckModel.json` 的 merge）时也返回
    /// `None`：`deckModel.json` 按 wiki 记「不算初始卡组」，而 zhCN 卡文写的是「十张复制会加入你的套牌」，
    /// 条件卡文又用“套牌”指起始卡组，两种读法都成立；尚无带 Beatrix 的真机证据，
    /// 拿到证据前不猜。
    pub(in crate::tracker) fn my_start_deck_copies(&self) -> Option<Vec<(CardData, i64)>> {
        self.start_deck_copies(MatchSide::Me)
    }

    pub(super) fn start_deck_copies(&self, side: MatchSide) -> Option<Vec<(CardData, i64)>> {
        let deck = match side {
            MatchSide::Me if self.my_related_deck_reliable() && !self.has_merged_sideboard() => {
                &self.deck
            }
            MatchSide::Opp
                if self.opp_deck_model_reliable()
                    && !self.cs.history.opp_deck.values().any(|entry| {
                        entry.initial > 0
                            && matches!(
                                self.sideboard_kind_of(entry.dbf_id),
                                Some(SideboardKind::Merge { .. })
                            )
                    }) =>
            {
                &self.cs.history.opp_deck
            }
            _ => return None,
        };
        let mut out: IndexMap<String, (CardData, i64)> = IndexMap::new();
        for e in deck.entries().values().filter(|e| e.initial > 0) {
            let card = self.cards.get_by_dbf(e.dbf_id)?;
            out.entry(card.id.clone())
                .or_insert_with(|| (card.clone(), 0))
                .1 += e.initial;
        }
        Some(out.into_values().collect())
    }

    /// 卡组码里有「组卡时并入牌库」的备牌区（`deckModel.json` 的 merge，Commander Beatrix），且真选了牌。
    pub(super) fn has_merged_sideboard(&self) -> bool {
        self.sideboards.iter().any(|(owner, parts)| {
            parts.values().any(|n| *n > 0)
                && matches!(
                    self.sideboard_kind_of(*owner),
                    Some(SideboardKind::Merge { .. })
                )
        })
    }

    /// “如果你的牌库里没有 X”：牌库里让条件不成立的牌，空列表表示条件已满足。只看己方牌库；
    /// 牌库内容拿不准，或“没有中立牌”遇到卡库没有职业信息的牌时不出；多职业牌按职业牌算（`card-support-questions.md` Q23 甲）。
    ///
    /// 过滤器带 `startDeck` 的（孤胆游侠雷诺 `WW_0700` 等 9 张「如果你的套牌里没有相同的牌」、妖术长官 `JAIL_806`
    /// 「如果你的套牌中没有法术牌」——enUS "If your deck started with no duplicates / spells"）看的是
    /// **起始卡组**（`Self::my_start_deck_copies`，卡组带 Beatrix 的 merge 备牌区时不出）而不是当前牌库，
    /// 列表随之改用“起始卡组里的重复牌 / 法术”标题；条件已满足仍用 `pop.conditionMet`。
    /// 同段登记的手牌条件（本局 / 本回合 / 上回合 / 牌库张数 / 起始随从总消耗）走 `Tracker::condition_hint_for`。
    #[must_use]
    pub fn deck_condition_for(&self, card_id: &str, side: MatchSide) -> Option<DynamicRelatedVM> {
        self.deck_condition_at(card_id, side, None)
    }

    pub(in crate::tracker) fn deck_condition_at(
        &self,
        card_id: &str,
        side: MatchSide,
        entity_id: Option<i64>,
    ) -> Option<DynamicRelatedVM> {
        if let Some(rule) = self.rules.hand_condition_of(card_id) {
            return self.condition_hint_for(card_id, rule, side, entity_id);
        }
        let rule = self.rules.deck_condition_of(card_id)?;
        if side == MatchSide::Opp {
            return None;
        }
        let cards = self.deck_condition_blockers(card_id, side, rule)?;
        let title_key = if cards.is_empty() {
            "pop.conditionMet"
        } else if rule.start_deck == Some(true) {
            start_deck_condition_title(rule)
        } else {
            "pop.conditionBlockers"
        };
        Some(DynamicRelatedVM {
            kind: DynamicRelatedKind::Drawpool,
            title_key: Some(title_key.to_owned()),
            cards: sort_gen_pool(cards).iter().map(CardData::to_lite).collect(),
            ..DynamicRelatedVM::default()
        })
    }

    pub(super) fn deck_condition_blockers(
        &self,
        card_id: &str,
        side: MatchSide,
        rule: &DrawPoolFilter,
    ) -> Option<Vec<CardData>> {
        let filter = DrawPoolFilter {
            start_deck: None,
            ..rule.clone()
        };
        let deck = match (rule.start_deck == Some(true), side) {
            (true, _) => self.start_deck_copies(side)?,
            (false, MatchSide::Me) => self.my_deck_copies()?,
            (false, MatchSide::Opp) => return None,
        };
        if filter.neutral.is_some()
            && deck
                .iter()
                .any(|(card, _)| neutral_of(&draw_pool_card_of(card)).is_none())
        {
            return None;
        }
        select_deck_list(card_id, &filter, &deck)
    }

    /// 手牌 + 「获得账」的实体级上下文（来源谓词 `gained` / `copiedFromOpponent` / `otherClass` 的输入）。
    ///
    /// 三段来源，与它取代的 `REV_246` 硬编码分支逐条对应：
    ///
    /// | 这里的一段 | 旧分支里的 |
    /// | --- | --- |
    /// | `my_hand` 里的实体（`in_hand`） | `myHandGained` 与手牌的交集 |
    /// | 只在 `my_hand_gained` 上、已不在手牌的实体 | `myHandGained` 的其余部分 |
    /// | `created`（已知洗入牌库的获得牌） | `fuzzy` 里来自 `created` 的那批 |
    ///
    /// 「从对手复制」与「另一职业」分开判（原先合成一个 `foreign` 并集）：
    ///
    /// * `copied_from_opponent`：来源确定的敌方复制（内战同职业也算）——`HandGained.foreign`，
    ///   或手牌实体的 CREATOR 是「复制对手牌」的卡（[`Tracker::creator_copies_from_opponent`]，
    ///   包含身份窃贼、思维窃取这类直接进手的复制；created 中已知洗入牌按
    ///   逐张保存的牌库创建者判断（[`Tracker::deck_copies_from_opponent`]，例如大主教
    ///   本尼迪塔斯 / 裂魂者这类洗进牌库的复制），同一张卡里有证据的与没证据的分开各出一条；
    /// * `other_class`：[`card_is_other_class`]（与 tess 同一个判定；我方职业或卡牌职业未知时不算）。
    pub(super) fn hand_affect_entities(&self) -> Vec<HandAffectEntity> {
        let my_klass = self.class_of_player(self.cs.my_player_id);
        let other_class = |card_id: &str| {
            let Some(my_klass) = my_klass.as_deref().filter(|k| !k.is_empty()) else {
                return false;
            };
            self.cards
                .get_by_alias(card_id)
                .and_then(|c| card_is_other_class(c, my_klass))
                .unwrap_or(false)
        };
        // 手牌实体的 CREATOR 是「复制对手牌」的卡
        let copied_by_creator = |eid: &i64| {
            self.creator_copies_from_opponent(
                self.cs.history.my_hand_creator.get(eid).map(String::as_str),
            )
        };
        let mut out: Vec<HandAffectEntity> = Vec::new();
        for (eid, card_id) in &self.cs.my_hand {
            if card_id.is_empty() {
                continue;
            }
            let gained = self.cs.my_hand_gained.get(eid);
            out.push(HandAffectEntity {
                card_id: card_id.clone(),
                gained: gained.is_some(),
                copied_from_opponent: gained.is_some_and(|g| g.foreign) || copied_by_creator(eid),
                other_class: other_class(card_id),
                in_hand: true,
            });
        }
        for (eid, g) in &self.cs.my_hand_gained {
            if g.card_id.is_empty() || self.cs.my_hand.contains_key(eid) {
                continue;
            }
            out.push(HandAffectEntity {
                card_id: g.card_id.clone(),
                gained: true,
                copied_from_opponent: g.foreign || copied_by_creator(eid),
                other_class: other_class(&g.card_id),
                in_hand: false,
            });
        }
        // '?' 是隐藏洗入（身份未知），并入 unknownCount 而不是逐张列
        let deck_copies = self.deck_copies_from_opponent();
        for (card_id, n) in &self.cs.created {
            if card_id == "?" || *n <= 0 {
                continue;
            }
            // 有「从对手复制」证据的张数；其余张数没有来源证据，不算（宁可少列，不猜）
            let copied = deck_copies.get(card_id).copied().unwrap_or(0).min(*n);
            let entity = |copied_from_opponent: bool| HandAffectEntity {
                card_id: card_id.clone(),
                gained: true,
                copied_from_opponent,
                other_class: other_class(card_id),
                in_hand: false,
            };
            if copied > 0 {
                out.push(entity(true));
            }
            if *n > copied {
                out.push(entity(false));
            }
        }
        out
    }

    /// 牌库里仍在的已知洗入牌中，有「从对手复制」证据的张数（cardId → 张数）。
    ///
    /// 与 `created` 同一本账的口径：身份记在 `my_deck_origin`，未扣账（不在 `my_deck_debited`）
    /// 即仍算在库；证据是入库时 / 入库后记下的创建者（`my_deck_creator`）。
    pub(super) fn deck_copies_from_opponent(&self) -> IndexMap<String, i64> {
        let mut out: IndexMap<String, i64> = IndexMap::new();
        for (eid, creator) in &self.cs.my_deck_creator {
            if self.cs.my_deck_debited.contains(eid)
                || !self.creator_copies_from_opponent(Some(creator.as_str()))
            {
                continue;
            }
            let Some(card_id) = self.cs.my_deck_origin.get(eid).filter(|c| !c.is_empty()) else {
                continue;
            };
            *out.entry(card_id.clone()).or_insert(0) += 1;
        }
        out
    }

    /// 创建者是否为来源确定的对手复制卡；查询规则表的
    /// `copiedFromOpponentCreators`，外加裂魂者阿扎莉娜（[`Tracker::is_azalina_copy`] 的
    /// 既有口径，空规则表下也认）。
    pub(super) fn creator_copies_from_opponent(&self, creator: Option<&str>) -> bool {
        creator.is_some_and(|c| {
            !c.is_empty()
                && (self.is_azalina_copy(Some(c), None) || self.rules.copies_from_opponent(c))
        })
    }

    /* ═══════════════ 生成与发现池 ═══════════════ */

    /// 拼装（`card-support-questions.md` Q3，照 Firestone 19.3.2 `assemble-tooltip.ts`）：可拼装随从来自独立 CardDefs
    /// 事实表，格式合法与同名 Core 去重沿用收藏池。有观测统计时，主体是统计里见过的可拼装随从、组件是见过的组件
    /// （再过卡面上的组件条件），都按出现局数排；没有统计时主体按卡面条件、组件取全部可拼装随从。
    ///
    /// 三态同 [`resolve_deck_affect_related`]：职业还没识别、或没有统计又没有可靠卡面条件（拉基）时命中但隐藏；
    /// 组件成员在补充事实上拿不准时同样隐藏。
    pub(super) fn assemble_related(
        &self,
        card_id: &str,
        side: MatchSide,
        klass: Option<&str>,
    ) -> Option<Option<DynamicRelatedVM>> {
        let table = self.rules.assemble()?;
        let rule = table.rule(card_id)?;
        let mut metadata = AssemblePoolVM {
            game_build: table.game_build.clone(),
            ..AssemblePoolVM::default()
        };
        if klass.is_none() {
            return Some(None);
        }
        let stats = self
            .cards
            .assemble_card_pool(card_id, self.assemble_mode(), klass);
        let observed = self
            .cs
            .history
            .observed_assemble_donors
            .get(&(self.related_player_id(side), card_id.to_owned()));
        if stats.is_none() && rule.unknown && observed.is_none() {
            return Some(None);
        }
        let Some(format) = self.collectible_gen_format(&GenPoolFilter::default()) else {
            return Some(None);
        };
        let pool = |base: &GenPoolFilter| {
            let mut filter = base.clone();
            filter.ids = Some(table.components.keys().cloned().collect());
            if self.cards.collectible_pool_unknown(&filter, format, klass) > 0 {
                return None;
            }
            Some(
                self.cards
                    .collectible_pool(&filter, format, klass)
                    .into_iter()
                    .filter(|c| table.components.contains_key(&c.id))
                    .collect::<Vec<_>>(),
            )
        };
        let any_class = |base: &GenPoolFilter| GenPoolFilter {
            any_class: Some(true),
            ..base.clone()
        };
        let offered = |id: &str| observed.is_some_and(|ids| ids.contains(strip_set_prefix(id)));
        let empty_counts = IndexMap::new();
        let ((primary, base_total), (secondary, donor_total), first_options, second_options) =
            match &stats {
                Some(stats) => {
                    let (Some(bodies), Some(parts)) = (
                        pool(&any_class(&GenPoolFilter::default())),
                        pool(&any_class(&rule.secondary)),
                    ) else {
                        return Some(None);
                    };
                    // 保留 bases / donors 出现率原貌，不让 picked_first / picked_second 覆盖本体出现率
                    let body_counts = if !stats.bases.is_empty() {
                        &stats.bases
                    } else {
                        &stats.picked_first
                    };
                    let donor_counts = if !stats.donors.is_empty() {
                        &stats.donors
                    } else {
                        &stats.picked_second
                    };
                    let first_opts = aggregate_assemble_half_options(
                        &parts,
                        &stats.donors,
                        &stats.picked_first,
                        &table.components,
                        0,
                        offered,
                    );
                    let second_opts = aggregate_assemble_half_options(
                        &parts,
                        &stats.donors,
                        &stats.picked_second,
                        &table.components,
                        1,
                        offered,
                    );
                    (
                        ranked_by_games(bodies, body_counts, |_| false),
                        ranked_by_games(parts, donor_counts, offered),
                        first_opts,
                        second_opts,
                    )
                }
                None if rule.unknown => {
                    let Some(parts) = pool(&any_class(&rule.secondary)) else {
                        return Some(None);
                    };
                    let parts_cards: Vec<_> =
                        parts.into_iter().filter(|card| offered(&card.id)).collect();
                    if parts_cards.is_empty() {
                        return Some(None);
                    }
                    let first_opts = aggregate_assemble_half_options(
                        &parts_cards,
                        &empty_counts,
                        &empty_counts,
                        &table.components,
                        0,
                        offered,
                    );
                    let second_opts = aggregate_assemble_half_options(
                        &parts_cards,
                        &empty_counts,
                        &empty_counts,
                        &table.components,
                        1,
                        offered,
                    );
                    let parts = parts_cards.into_iter().map(|c| (c, 0)).collect();
                    ((Vec::new(), 0), (parts, 0), first_opts, second_opts)
                }
                None => {
                    let (Some(bodies), Some(parts)) = (pool(&rule.primary), pool(&rule.secondary))
                    else {
                        return Some(None);
                    };
                    let bodies_cards: Vec<_> = bodies
                        .into_iter()
                        .filter(|c| {
                            !rule.end_of_turn
                                || table.components[&c.id].en[0].contains("At the end of")
                        })
                        .collect();
                    let first_opts = aggregate_assemble_half_options(
                        &parts,
                        &empty_counts,
                        &empty_counts,
                        &table.components,
                        0,
                        |_| false,
                    );
                    let second_opts = aggregate_assemble_half_options(
                        &parts,
                        &empty_counts,
                        &empty_counts,
                        &table.components,
                        1,
                        |_| false,
                    );
                    let bodies = bodies_cards.into_iter().map(|c| (c, 0)).collect();
                    let parts = parts.into_iter().map(|c| (c, 0)).collect();
                    ((bodies, 0), (parts, 0), first_opts, second_opts)
                }
            };
        metadata.base_total = (base_total > 0).then_some(base_total);
        metadata.donor_total = (donor_total > 0).then_some(donor_total);
        for (c, _) in primary.iter().chain(&secondary) {
            metadata
                .components
                .insert(c.id.clone(), table.components[&c.id].clone());
        }
        let body_lites: Vec<CardLiteVM> = primary
            .iter()
            .map(|(c, n)| {
                let mut lite = c.to_lite();
                lite.odds_bp = super::ratio_bp(*n, base_total);
                lite
            })
            .collect();
        let secondary_lites: Vec<CardLiteVM> = secondary
            .iter()
            .map(|(c, n)| {
                let mut lite = c.to_lite();
                lite.odds_bp = super::ratio_bp(*n, donor_total);
                lite
            })
            .collect();
        if !first_options.is_empty() {
            metadata.first_options = Some(first_options);
        }
        if !body_lites.is_empty() {
            metadata.body_options = Some(body_lites.clone());
        }
        if !second_options.is_empty() {
            metadata.second_options = Some(second_options);
        }
        let branches = [
            ("assemblePrimary", body_lites),
            ("assembleSecondary", secondary_lites),
        ]
        .into_iter()
        .map(|(label, cards)| DynamicRelatedBranchVM {
            label: label.into(),
            cards,
            pool_source: None,
            unknown_count: None,
        })
        .collect();
        Some(Some(DynamicRelatedVM {
            kind: DynamicRelatedKind::Genpool,
            branches: Some(branches),
            assemble: Some(metadata),
            ..DynamicRelatedVM::default()
        }))
    }

    pub(in crate::tracker) fn tinker_related(
        &self,
        side: MatchSide,
        klass: Option<&str>,
        include_overdrive: bool,
    ) -> Option<DynamicRelatedVM> {
        let assembled = self
            .assemble_related(crate::card_id::TINKER, side, klass)
            .flatten();
        if !include_overdrive {
            return assembled;
        }
        let Some(token) = self.cards.get_by_alias(crate::card_id::OVERDRIVE) else {
            return assembled;
        };
        let Some(mut pool) = assembled else {
            return Some(DynamicRelatedVM {
                kind: DynamicRelatedKind::Genpool,
                cards: vec![token.to_lite()],
                ..DynamicRelatedVM::default()
            });
        };
        // 超频作为独立额外衍生底栏挂载在 assemble.extra_cards，不破坏主三列结构
        if let Some(meta) = pool.assemble.as_mut() {
            meta.extra_cards
                .get_or_insert_with(Vec::new)
                .push(token.to_lite());
        } else {
            pool.branches
                .get_or_insert_with(Vec::new)
                .push(DynamicRelatedBranchVM {
                    label: "overdrive".into(),
                    cards: vec![token.to_lite()],
                    pool_source: None,
                    unknown_count: None,
                });
        }
        Some(pool)
    }

    /// 两种竞技场共用竞技场观测统计，实际候选再过本场轮换。
    pub(super) fn assemble_mode(&self) -> AssembleMode {
        match self.cs.meta.game_type.as_deref() {
            mode if hm_contract::game_type::is_arena_type(mode) => AssembleMode::Arena,
            Some("GT_TAVERNBRAWL") => AssembleMode::Brawl,
            _ => AssembleMode::Constructed,
        }
    }
}

/// 按半段文案去重聚合 37.2 拼装候选，同时保留出现率（`appear_map`）与选取率（`pick_map`）万分比。
fn aggregate_assemble_half_options(
    cards: &[CardData],
    appear_map: &IndexMap<String, i64>,
    pick_map: &IndexMap<String, i64>,
    components: &IndexMap<String, AssembleComponentVM>,
    half: usize,
    offered: impl Fn(&str) -> bool,
) -> Vec<AssembleOptionRateVM> {
    struct Acc {
        card_id: String,
        name: String,
        en: String,
        zh: String,
        best_weight: i64,
        count: u16,
        appear: i64,
        pick: i64,
        any_offered: bool,
    }
    let count_of = |map: &IndexMap<String, i64>, cid: &str| -> i64 {
        map.get(cid)
            .or_else(|| map.get(crate::card_id::strip_set_prefix(cid)))
            .copied()
            .unwrap_or(0)
            .max(0)
    };
    let has_pick_stats = !pick_map.is_empty();
    let has_any_stats = !appear_map.is_empty() || has_pick_stats;
    let appear_total: i64 = cards.iter().map(|c| count_of(appear_map, &c.id)).sum();
    let mut grouped: IndexMap<String, Acc> = IndexMap::new();
    for c in cards {
        let appear = count_of(appear_map, &c.id);
        let pick = count_of(pick_map, &c.id);
        let is_offered = offered(&c.id);
        if has_any_stats && appear == 0 && pick == 0 && !is_offered {
            continue;
        }
        let (en, zh) = components
            .get(&c.id)
            .or_else(|| components.get(crate::card_id::strip_set_prefix(&c.id)))
            .map_or_else(
                || (c.name.clone(), c.name.clone()),
                |comp| {
                    (
                        comp.en[half].trim().to_owned(),
                        comp.zh[half].trim().to_owned(),
                    )
                },
            );
        let key = if !en.is_empty() || !zh.is_empty() {
            format!("{en}\x1f{zh}")
        } else {
            c.id.clone()
        };
        let weight = appear.max(pick);
        match grouped.get_mut(&key) {
            Some(acc) => {
                acc.count = acc.count.saturating_add(1);
                acc.appear = acc.appear.saturating_add(appear);
                acc.pick = acc.pick.saturating_add(pick);
                acc.any_offered |= is_offered;
                if weight > acc.best_weight {
                    acc.best_weight = weight;
                    acc.card_id = c.id.clone();
                    acc.name = c.name.clone();
                }
            }
            None => {
                grouped.insert(
                    key,
                    Acc {
                        card_id: c.id.clone(),
                        name: c.name.clone(),
                        en,
                        zh,
                        best_weight: weight,
                        count: 1,
                        appear,
                        pick,
                        any_offered: is_offered,
                    },
                );
            }
        }
    }
    let mut out: Vec<AssembleOptionRateVM> = grouped
        .into_values()
        .filter(|acc| {
            if !has_any_stats || acc.any_offered {
                return true;
            }
            if appear_total > 0 {
                acc.appear * 2000 >= appear_total
            } else {
                has_pick_stats && acc.pick > 0
            }
        })
        .map(|acc| AssembleOptionRateVM {
            card_id: acc.card_id,
            name: acc.name,
            en: acc.en,
            zh: acc.zh,
            count: (acc.count > 1).then_some(acc.count),
            appearance_bp: (appear_total > 0 && acc.appear > 0)
                .then(|| super::ratio_bp(acc.appear, appear_total))
                .flatten(),
            pick_rate_bp: (has_pick_stats && acc.appear > 0).then(|| {
                if acc.pick <= 0 {
                    0
                } else {
                    super::ratio_bp(acc.pick, acc.appear).unwrap_or(1)
                }
            }),
        })
        .collect();
    out.sort_by(|a, b| {
        b.appearance_bp
            .unwrap_or(0)
            .cmp(&a.appearance_bp.unwrap_or(0))
            .then_with(|| {
                b.pick_rate_bp
                    .unwrap_or(0)
                    .cmp(&a.pick_rate_bp.unwrap_or(0))
            })
            .then_with(|| a.name.cmp(&b.name))
    });
    out
}
