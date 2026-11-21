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

#[test]
fn reverse_hand_highlight_tracks_distinct_partners_still_in_hand() {
    let rules = serde_json::json!({
        "schema": "hearthmate.rules.highlights/1",
        "rules": {"JAIL_321": {
            "zones": ["hand", "deck"], "reverseHand": true, "filter": {"type":"SPELL"}
        }}
    });
    let mut t = ready(
        empty(vec![
            card("JAIL_321", 1001, "MINION"),
            card("CS2_029", 315, "SPELL"),
        ])
        .with_rules(Box::new(RuleSet::from_texts(
            &[("highlights.json".to_owned(), rules.to_string())].into(),
        ))),
    );
    t.cs.my_hand.insert(10, "CS2_029".into());
    t.cs.my_hand.insert(11, "JAIL_321".into());
    t.cs.my_hand.insert(12, "JAIL_321".into());
    let targets = |t: &Tracker, query| {
        t.card_related_context("CS2_029", Some(&query))
            .highlight
            .into_iter()
            .flat_map(|h| h.targets)
            .filter_map(|target| target.entity_id)
            .collect::<Vec<_>>()
    };
    assert_eq!(targets(&t, ctx(Me, Some(10))), [11, 12]);
    t.cs.pending_hand_exits.insert(11);
    assert_eq!(targets(&t, ctx(Me, Some(10))), [12]);
    assert!(targets(&t, ctx(Opp, Some(10))).is_empty());
    assert!(targets(&t, ctx(Me, None)).is_empty());
    t.cs.pending_hand_exits.insert(10);
    assert!(targets(&t, ctx(Me, Some(10))).is_empty());
}

/// every rejected context still names the printed card, so the host
/// keeps its parents and tokens; only match-bound results are dropped.
#[test]
fn rejected_contexts_keep_the_static_effect() {
    let accepted = tracker(IndexMap::new()).card_related_context("TIME_037", Some(&ctx(Me, None)));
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
    let mut t = tracker(IndexMap::new());
    assert_eq!(
        t.opponent_row_details("CS2_029", Some(&ctx(Opp, None)))
            .query_side,
        None,
        "a row query must name an observed opponent play"
    );
    t.cs.played.opp.insert("CS2_029".into(), 1);
    let r = t.opponent_row_details("CS2_029", Some(&ctx(Opp, None)));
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
