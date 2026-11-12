//! Resolve a detail request against the current game, controller and exact entity.

use hm_contract::types::{
    AssembleComponentVM, CardDynamicPartVM, CardQueryContext, DynamicRelatedVM, MatchSide,
};

use super::assemble::Half;
use super::Tracker;

#[derive(Debug, Default)]
pub struct CardRelatedContext {
    /// Internal host instruction for an exact hidden-card creator context; never serialized.
    pub suppress_creator_relations: bool,
    /// None means that even static relations would describe an unconfirmed effect.
    pub effect_id: Option<String>,
    /// Side of the query the tracker accepted (current game, matching entity);
    /// None when there was no query or it was rejected. Accepted queries keep
    /// it even when the card has no match-bound result.
    pub query_side: Option<MatchSide>,
    pub assemble: Option<AssembleComponentVM>,
    pub dynamic: Option<DynamicRelatedVM>,
    pub dynamic_parts: Option<Vec<CardDynamicPartVM>>,
    /// `card-support-questions.md` Q16 condition block, shown next to `dynamic`.
    pub condition: Option<DynamicRelatedVM>,
    pub highlight: Option<hm_contract::types::HighlightVM>,
}

impl Tracker {
    /// Local controller for binding a sampled hover to this match.
    pub fn local_player_id(&self) -> Option<i64> {
        (self.cs.my_player_id > 0).then_some(self.cs.my_player_id)
    }

    /// A rejected context only drops what depends on the match; the printed
    /// card keeps its static relations.
    #[must_use]
    pub fn card_related_context(
        &self,
        card_id: &str,
        query: Option<&CardQueryContext>,
    ) -> CardRelatedContext {
        let mut result = CardRelatedContext {
            effect_id: Some(card_id.to_owned()),
            ..CardRelatedContext::default()
        };
        let Some(query) = query else { return result };
        if !self.cs.game.in_game
            || self.bg.bg_mode
            || self.catchup
            || self.catchup_active
            || query.match_started_at <= 0
            || self.match_started_at() != Some(query.match_started_at)
        {
            return result;
        }
        if card_id == crate::card_id::ELEMENTAL_OF_MADNESS
            && query.side == MatchSide::Opp
            && query.entity_id.is_some_and(|entity| {
                self.cs.opp_hand.get(&entity).is_some_and(|card| {
                    card.card_id.as_deref().is_none_or(str::is_empty)
                        && card.elemental_pick.is_some()
                })
            })
        {
            // The anchor uses the creator artwork. The hand VM already carries
            // the exact slot's candidates; the creator's enchantment isn't one.
            result.query_side = Some(query.side);
            result.suppress_creator_relations = true;
            return result;
        }
        if self.hidden_creator_pool_context(card_id, query) {
            result.query_side = Some(query.side);
            result.suppress_creator_relations = true;
            return result;
        }
        if query.side == MatchSide::Opp && self.cs.my_player_id > 0 {
            if let Some((creator, filter)) = query.entity_id.and_then(|entity| {
                let card = self.cs.opp_hand.get(&entity)?;
                if card.card_id.as_deref().is_some_and(|id| !id.is_empty()) || card.opening_coin {
                    return None;
                }
                let creator = card
                    .creator_card_id
                    .as_deref()
                    .or_else(|| self.public_hand_creator(entity))?;
                if self.display_creator(Some(creator)).as_deref() != Some(card_id) {
                    return None;
                }
                Some((creator, self.shared_creator_filter(creator, entity)?))
            }) {
                result.query_side = Some(query.side);
                result.dynamic = self.related_filter(creator, filter, query.side, None);
                return result;
            }
        }
        if query
            .entity_id
            .is_some_and(|entity| !self.detail_entity_matches(entity, card_id, query.side))
        {
            return result;
        }
        result.query_side = Some(query.side);
        if let Some(entity) = query.entity_id {
            let choice = self.live_assemble_choice(entity).is_some()
                || self
                    .cs
                    .discover
                    .as_ref()
                    .is_some_and(|d| d.cards.iter().any(|c| c.entity_id == entity));
            result.assemble = self.assembled_text(entity, card_id).or_else(|| {
                choice
                    .then(|| self.assemble_choice_text(entity, card_id))
                    .flatten()
            });
            // Any half that is not the entity's own (a donor dbf, an open slot or an
            // invalid value) needs the assembled relations; the printed card's static
            // relations cannot answer for it. Invalid halves resolve to nothing there.
            if self
                .detail_assembled_halves(entity)
                .is_some_and(|halves| halves.map(Half::of) != [Half::Own, Half::Own])
            {
                self.resolve_assembled_relations(card_id, query, &mut result);
                self.attach_highlight(&mut result);
                return result;
            }
        }
        // Unreviewed overrides fall through to the printed card's own pools.
        if self
            .rules
            .assemble()
            .filter(|r| r.relations_reviewed(card_id))
            .and_then(|r| r.relation_override(card_id))
            .is_some_and(|r| r.halves.iter().any(|half| !half.is_empty()))
        {
            self.resolve_assembled_relations(card_id, query, &mut result);
            // An ordinary printed card still owns its normal static relationships.
            result.effect_id = Some(card_id.to_owned());
            self.attach_highlight(&mut result);
            return result;
        }
        result.dynamic = result.effect_id.as_deref().and_then(|id| {
            if id == crate::card_id::ELEMENTAL_OF_MADNESS && query.side == MatchSide::Opp {
                if let Some(source) = query.entity_id {
                    let mut attacks = self.cs.opp_hand.values().filter_map(|card| {
                        let pick = card.elemental_pick?;
                        (pick.source_entity == source
                            && card.card_id.as_deref().is_none_or(str::is_empty))
                        .then_some(pick.attack)
                    });
                    if let Some(attack) = attacks.next() {
                        // One source can trigger twice with different snapshots.
                        // Those are shown separately on the generated hand slots.
                        if attacks.all(|other| other == attack) {
                            return attack.and_then(|attack| self.elemental_spell_pool(attack));
                        }
                        return None;
                    }
                }
            }
            self.dynamic_related_for(id, query.side, query.entity_id)
        });
        result.condition = result
            .effect_id
            .as_deref()
            .and_then(|id| self.deck_condition_for(id, query.side));
        self.attach_highlight(&mut result);
        result
    }

    fn attach_highlight(&self, result: &mut CardRelatedContext) {
        if result.query_side == Some(MatchSide::Me) && !result.suppress_creator_relations {
            result.highlight = result
                .effect_id
                .as_deref()
                .and_then(|id| self.highlight_related(id, MatchSide::Me));
        }
    }

    /// Only the current hidden hand record can bind a displayed creator to this request.
    fn hidden_creator_pool_context(&self, id: &str, query: &CardQueryContext) -> bool {
        if query.side != MatchSide::Opp || self.cs.my_player_id <= 0 {
            return false;
        }
        let Some(entity) = query.entity_id.filter(|entity| *entity > 0) else {
            return false;
        };
        let Some(card) = self.cs.opp_hand.get(&entity) else {
            return false;
        };
        if card.card_id.as_deref().is_some_and(|id| !id.is_empty()) {
            return false;
        }
        let Some(creator) = card.creator_card_id.as_deref().filter(|id| !id.is_empty()) else {
            return false;
        };
        self.display_creator(Some(creator)).as_deref() == Some(id)
            && self.creator_pool_suppressed(creator)
    }

    fn detail_entity_matches(&self, entity: i64, id: &str, side: MatchSide) -> bool {
        if self.assembly_choice_hidden()
            && self
                .cs
                .discover
                .as_ref()
                .is_some_and(|d| d.cards.iter().any(|c| c.entity_id == entity))
        {
            return false;
        }
        self.detail_zone_entity_matches(entity, id, side)
            || (side == MatchSide::Me
                && self
                    .live_assemble_choice(entity)
                    .is_some_and(|c| c.card_id == id))
    }

    pub(super) fn detail_zone_entity_matches(
        &self,
        entity: i64,
        id: &str,
        side: MatchSide,
    ) -> bool {
        if entity <= 0 {
            return false;
        }
        if self.cs.my_player_id <= 0 {
            return false;
        }
        let owns = |controller| {
            controller > 0 && ((controller == self.cs.my_player_id) == (side == MatchSide::Me))
        };
        if side == MatchSide::Me && self.cs.my_hand.get(&entity).is_some_and(|c| c == id) {
            return true;
        }
        if side == MatchSide::Opp
            && self
                .cs
                .opp_hand
                .get(&entity)
                .and_then(|c| c.card_id.as_deref())
                == Some(id)
        {
            return true;
        }
        if self
            .cs
            .minions_in_play
            .get(&entity)
            .is_some_and(|c| c.card_id == id && owns(c.controller))
        {
            return true;
        }
        if self
            .cs
            .effects
            .get(&entity)
            .is_some_and(|c| c.card_id == id && owns(c.controller))
        {
            return true;
        }
        self.cs.discover.as_ref().is_some_and(|d| {
            owns(d.player_id.unwrap_or(self.cs.my_player_id))
                && d.cards
                    .iter()
                    .any(|c| c.entity_id == entity && c.card_id == id)
        })
    }
}

#[cfg(test)]
mod tests {
    use indexmap::IndexMap;

    use crate::rules::RuleSet;
    use crate::test_support::scenario::{card, ctx, empty, ready};
    use crate::tracker::Tracker;
    use hm_contract::types::MatchSide::{Me, Opp};
    use hm_contract::types::{CardQueryContext, DynamicRelatedKind};

    /// TIME_037 owns a registered sideboard of CS2_029, so its printed pool is
    /// never empty for our side.
    fn tracker(mut texts: IndexMap<String, String>) -> Tracker {
        let deck_model = serde_json::json!({
            "schema": "hearthmate.rules.deckModel/1",
            "sideboards": {"TIME_037": {"kind": "separate", "dbfId": 1001}}
        });
        texts.insert("deckModel.json".to_owned(), deck_model.to_string());
        let mut t = ready(
            empty(vec![
                card("TIME_037", 1001, "MINION"),
                card("CS2_029", 315, "SPELL"),
            ])
            .with_rules(Box::new(RuleSet::from_texts(&texts))),
        );
        t.sideboards.insert(1001, [(315, 1)].into_iter().collect());
        t
    }

    /// Reviewed against the component source unless `relations_build` differs.
    fn assemble_rules(relations_build: &str) -> IndexMap<String, String> {
        let text = serde_json::json!({
            "schema": "hearthmate.rules.assemble/1",
            "gameBuild": "256589",
            "sourceSha256": "abc",
            "relationsGameBuild": relations_build,
            "relationsSourceSha256": "abc",
            "components": {
                "TIME_037": {
                    "en": ["Battlecry: Draw a minion.", "Give minions in your hand +2 Health."],
                    "zh": ["战吼：抽一张随从牌。", "使你手牌中的随从牌获得+2生命值。"]
                }
            },
            "relationOverrides": {"TIME_037": {"halves": [[{"kind": "printed"}], []]}}
        });
        [("assemble.json".to_owned(), text.to_string())].into()
    }

    /// every rejected context still names the printed card, so the host
    /// keeps its parents and tokens; only match-bound results are dropped.
    #[test]
    fn rejected_contexts_keep_the_static_effect() {
        let accepted =
            tracker(IndexMap::new()).card_related_context("TIME_037", Some(&ctx(Me, None)));
        assert_eq!(
            accepted.dynamic.map(|d| d.kind),
            Some(DynamicRelatedKind::Sideboard),
            "fixture: the accepted context has a match-bound pool"
        );
        assert_eq!(accepted.query_side, Some(Me));
        let stale = CardQueryContext {
            match_started_at: 1,
            ..ctx(Me, None)
        };
        type Rejection = (&'static str, fn(&mut Tracker), CardQueryContext);
        let rejected: [Rejection; 6] = [
            ("stale match", |_| {}, stale),
            ("unknown entity", |_| {}, ctx(Me, Some(999))),
            ("not in game", |t| t.cs.game.in_game = false, ctx(Me, None)),
            ("battlegrounds", |t| t.bg.bg_mode = true, ctx(Me, None)),
            ("catch-up", |t| t.catchup = true, ctx(Me, None)),
            (
                "catch-up active",
                |t| t.catchup_active = true,
                ctx(Me, None),
            ),
        ];
        for (why, edit, query) in rejected {
            let mut t = tracker(IndexMap::new());
            edit(&mut t);
            let r = t.card_related_context("TIME_037", Some(&query));
            assert_eq!(r.effect_id.as_deref(), Some("TIME_037"), "{why}");
            assert!(
                r.assemble.is_none() && r.dynamic.is_none() && r.dynamic_parts.is_none(),
                "{why}"
            );
            assert_eq!(r.query_side, None, "{why}");
        }
        let no_query = tracker(IndexMap::new()).card_related_context("TIME_037", None);
        assert_eq!(no_query.query_side, None);
    }

    /// acceptance is reported on its own, so an accepted query for a card
    /// without any match-bound result is still told apart from a rejected one.
    #[test]
    fn accepted_queries_report_their_side_without_a_result() {
        let t = tracker(IndexMap::new());
        let r = t.card_related_context("CS2_029", Some(&ctx(Opp, None)));
        assert!(
            r.assemble.is_none() && r.dynamic.is_none() && r.dynamic_parts.is_none(),
            "fixture: the spell has nothing match-bound"
        );
        assert_eq!(r.query_side, Some(Opp));
    }

    /// a stale review stamp turns the per-half override off for the
    /// printed card, which falls back to its ordinary pool instead of an
    /// explicitly empty part list; an assembled entity still gets `Some([])`.
    #[test]
    fn unreviewed_overrides_fall_back_to_the_printed_pool() {
        let reviewed = tracker(assemble_rules("256589"));
        let r = reviewed.card_related_context("TIME_037", Some(&ctx(Me, None)));
        assert_eq!(r.dynamic_parts.as_ref().map(Vec::len), Some(1));
        assert!(r.dynamic.is_none());

        let mut stale = tracker(assemble_rules("old"));
        let r = stale.card_related_context("TIME_037", Some(&ctx(Me, None)));
        assert!(r.dynamic_parts.is_none());
        assert_eq!(
            r.dynamic.map(|d| d.kind),
            Some(DynamicRelatedKind::Sideboard)
        );
        assert_eq!(r.effect_id.as_deref(), Some("TIME_037"));

        stale.cs.my_hand.insert(90, "TIME_037".into());
        stale.cs.assembled.insert(90, [315, 1001]);
        let r = stale.card_related_context("TIME_037", Some(&ctx(Me, Some(90))));
        assert_eq!(
            r.dynamic_parts.map(|p| p.len()),
            Some(0),
            "assembled entity"
        );
        assert!(r.dynamic.is_none());
    }
}
