//! 大卡牌子树共用字段读取器；保持契约声明顺序与缺字段规则。

use hm_contract::types::{
    ArenaOfferCard, ArenaOfferVM, ArenaPackageHintVM, ArenaPowerSample, AssembleComponentVM, AssemblePoolVM,
    CardDetailVM, CardDynamicPartVM, CardLiteVM, CardVM, CreatedCardVM, DeckKnownCardVM,
    DeckPosition, DeckPositionNamed, DynamicRelatedBranchVM, DynamicRelatedVM, HighlightVM,
    OppCardVM, OppGuessCardVM, OppHandCardVM, OppSummonedVM, PossibleCardVM, SideboardGroupVM,
};
use serde_json::{Error, Value};

use crate::value_de::{invalid_type, seq_with, struct_readers, Fields};

use super::enums;

struct_readers! {
    pub(super) fn assemble_component -> AssembleComponentVM {
        req en,
        req zh,
    }

    fn assemble_pool -> AssemblePoolVM {
        req game_build,
        req components: |v| match v {
            Value::Object(map) => map
                .iter()
                .map(|(key, value)| assemble_component(value).map(|c| (key.clone(), c)))
                .collect(),
            other => Err(invalid_type(other, &"a map")),
        },
    }
}

/// `cardId` / `name` / `cost`：悬浮层的卡牌结构都按这个顺序连着声明，读取器共用这一份，不在每个结构里各展开三次。
/// 主窗也解的结构（`CardLiteVM` / `CreatedCardVM` / `ArenaOfferCard`）照旧逐字段读：主窗里共用反而更大。
#[inline(never)]
pub(super) fn card_head(f: &Fields<'_>) -> Result<(String, String, i64), Error> {
    Ok((f.req("cardId")?, f.req("name")?, f.req("cost")?))
}

/// 悬浮层 `DeckKnownCardVM` / `OppGuessCardVM` 开头的九个字段（同 `CardLiteVM`）。
#[inline(never)]
fn lite_fields(f: &Fields<'_>) -> Result<CardLiteVM, Error> {
    let (card_id, name, cost) = card_head(f)?;
    Ok(CardLiteVM {
        card_id,
        name,
        cost,
        retained_cost: f.opt("retainedCost")?,
        generation_cost: f.opt("generationCost")?,
        generation_discount: f.opt("generationDiscount")?,
        card_type: f.opt("type")?,
        rarity: f.opt("rarity")?,
        attack: f.opt("attack")?,
        health: f.opt("health")?,
        mechanics: f.opt("mechanics")?,
        pos: f.opt("pos")?,
    })
}

struct_readers! {
    pub(crate) fn card_lite -> CardLiteVM {
        req card_id,
        req name,
        req cost,
        opt retained_cost,
        opt generation_cost,
        opt generation_discount,
        opt card_type as "type",
        opt rarity,
        opt attack,
        opt health,
        opt mechanics,
        opt pos,
    }
}

pub(super) fn card_lites(v: &Value) -> Result<Vec<CardLiteVM>, Error> {
    seq_with(v, card_lite)
}

pub(super) fn arena_packages(v: &Value) -> Result<Vec<ArenaPackageHintVM>, Error> {
    seq_with(v, arena_package)
}

struct_readers! {
    fn arena_package -> ArenaPackageHintVM {
        req face: card_lite,
        req played: card_lites,
        req rest: card_lites,
    }
}

pub(super) fn deck_known_cards(v: &Value) -> Result<Vec<DeckKnownCardVM>, Error> {
    seq_with(v, deck_known_card)
}

pub(super) fn deck_known_card(v: &Value) -> Result<DeckKnownCardVM, Error> {
    let f = Fields::of(v, "DeckKnownCardVM")?;
    let lite = lite_fields(&f)?;
    Ok(DeckKnownCardVM {
        entity_id: f.opt("entityId")?,
        card_id: lite.card_id,
        name: lite.name,
        cost: lite.cost,
        card_type: lite.card_type,
        rarity: lite.rarity,
        attack: lite.attack,
        health: lite.health,
        mechanics: lite.mechanics,
        pos: lite.pos,
        source: f.req("source")?,
        position: f.opt_with("position", deck_position)?,
        source_text: f.opt("sourceText")?,
        position_text: f.opt("positionText")?,
    })
}

// 线上只允许两个字面量或 i64；直接读已有树，不为 untagged 的逐分支尝试再建 Content。
fn deck_position(v: &Value) -> Result<DeckPosition, Error> {
    match v {
        Value::String(s) if s == "top" => Ok(DeckPosition::Named(DeckPositionNamed::Top)),
        Value::String(s) if s == "bottom" => Ok(DeckPosition::Named(DeckPositionNamed::Bottom)),
        Value::Number(n) if n.as_i64().is_some() => {
            Ok(DeckPosition::Index(n.as_i64().unwrap_or_default()))
        }
        _ => Err(serde::de::Error::custom(
            "data did not match any variant of untagged enum DeckPosition",
        )),
    }
}

pub(crate) fn card_detail(v: &Value) -> Result<Option<CardDetailVM>, Error> {
    if v.is_null() {
        return Ok(None);
    }
    let f = Fields::of(v, "CardDetailVM")?;
    Ok(Some(CardDetailVM {
        query_side: f.opt_with("querySide", enums::match_side)?,
        assemble: f.opt_with("assemble", assemble_component)?,
        dynamic_parts: f.opt_with("dynamicParts", |v| seq_with(v, dynamic_part))?,
        discover_selected: f.opt_with("discoverSelected", card_lites)?.unwrap_or_default(),
        discover_shuffled: f.opt_with("discoverShuffled", card_lites)?.unwrap_or_default(),
        earlier_discover_selected: f.opt_with("earlierDiscoverSelected", card_lites)?.unwrap_or_default(),
        earlier_discover_shuffled: f.opt_with("earlierDiscoverShuffled", card_lites)?.unwrap_or_default(),
        played_summons: f.opt_with("playedSummons", card_lites)?.unwrap_or_default(),
        earlier_play_summons: f.opt_with("earlierPlaySummons", card_lites)?.unwrap_or_default(),
        played_equips: f.opt_with("playedEquips", card_lites)?.unwrap_or_default(),
        earlier_play_equips: f.opt_with("earlierPlayEquips", card_lites)?.unwrap_or_default(),
        equipped_for_us: f.opt_with("equippedForUs", card_lites)?.unwrap_or_default(),
        earlier_equipped_for_us: f.opt_with("earlierEquippedForUs", card_lites)?.unwrap_or_default(),
        given_to_us: f.opt_with("givenToUs", card_lites)?.unwrap_or_default(),
        earlier_given_to_us: f.opt_with("earlierGivenToUs", card_lites)?.unwrap_or_default(),
        later_summons: f.opt_with("laterSummons", card_lites)?.unwrap_or_default(),
        deck_casts: f.opt_with("deckCasts", card_lites)?.unwrap_or_default(),
        earlier_deck_casts: f.opt_with("earlierDeckCasts", card_lites)?.unwrap_or_default(),
        triggered_deck_casts: f.opt_with("triggeredDeckCasts", card_lites)?.unwrap_or_default(),
        played_reveals: f.opt_with("playedReveals", card_lites)?.unwrap_or_default(),
        earlier_play_reveals: f.opt_with("earlierPlayReveals", card_lites)?.unwrap_or_default(),
        location_reveals: f.opt_with("locationReveals", card_lites)?.unwrap_or_default(),
        trigger_reveals: f.opt_with("triggerReveals", card_lites)?.unwrap_or_default(),
        observed_choices: f.opt_with("observedChoices", dynamic_related)?,
        played_choice: f.opt_with("playedChoice", card_lite)?,
        followup_discovers: f.opt_with("followupDiscovers", |v| seq_with(v, dynamic_related))?.unwrap_or_default(),
        next_hand_form: f.opt_with("nextHandForm", dynamic_related)?,
        card: f.opt_with("card", card_lite)?,
        parents: f.req_with("parents", card_lites)?,
        related: f.req_with("related", card_lites)?,
        gold_image: f.opt("goldImage")?,
        premium_image: f.opt("premiumImage")?,
        dynamic: f.opt_with("dynamic", dynamic_related)?,
        condition: f.opt_with("condition", dynamic_related)?,
        condition_note: f.opt("conditionNote")?,
        highlight: f.opt_with("highlight", highlight)?,
    }))
}

struct_readers! {
    fn highlight -> HighlightVM {
        opt excludes_source,
        opt scoped_only,
        req cards: card_lites,
        opt targets,
    }

    pub(super) fn dynamic_related -> DynamicRelatedVM {
        req kind: enums::dynamic_related_kind,
        opt oracle_kind: enums::oracle_kind,
        opt affect_kind: enums::affect_kind,
        opt title_key,
        req cards: card_lites,
        opt unknown_count,
        opt pool_source: enums::pool_source,
        opt branches: related_branches,
        opt assemble: assemble_pool,
    }

    fn dynamic_part -> CardDynamicPartVM {
        req source: card_lite,
        req half,
        req label,
        req dynamic: dynamic_related,
    }
}

fn related_branches(v: &Value) -> Result<Vec<DynamicRelatedBranchVM>, Error> {
    seq_with(v, related_branch)
}

struct_readers! {
    pub(super) fn related_branch -> DynamicRelatedBranchVM {
        req label,
        req cards: card_lites,
        opt pool_source: enums::pool_source,
        opt unknown_count,
    }

    pub(super) fn arena_power_sample -> ArenaPowerSample {
        req wr,
        req n,
    }

    pub(super) fn arena_offer_card -> ArenaOfferCard {
        req card_id,
        req name,
        req cost,
        opt wr,
        opt hero_power_global: arena_power_sample,
        opt wr_kind: enums::arena_wr_kind,
        opt wr_tone: enums::wr_tone,
        opt n,
        opt pick_rate,
        opt pick_rate_high_wins,
        opt pick_rate_impact,
        opt offered_n,
        opt wr_lower_bound,
        opt played_wr,
        opt played_n,
        opt deck_impact,
        opt drawn_impact,
        opt projected_deck_score,
        opt deck_adj,
        opt rank_score,
        opt recommended,
        opt synergies,
        opt low_data,
        opt is_package_card,
        opt package_of,
        opt package_avg,
        opt package_min,
        opt package_size,
        opt package_scored,
        opt rarity,
    }
}

pub(super) fn arena_offer_cards(v: &Value) -> Result<Vec<ArenaOfferCard>, Error> {
    seq_with(v, arena_offer_card)
}

struct_readers! {
    pub(super) fn arena_offer -> ArenaOfferVM {
        req cards: arena_offer_cards,
        req source: enums::arena_offer_source,
        opt hero_power_choice,
        opt stats_mode: enums::arena_stats_mode,
        opt stats_context: enums::arena_stat_context,
        opt class_wr,
    }

    pub(super) fn card -> CardVM {
        req card_id,
        req dbf_id,
        req name,
        req cost,
        opt rarity,
        req initial,
        req remaining,
        opt premium,
        opt draw_odds,
        opt meta,
        opt linked,
        opt hidden,
        opt depleted,
        opt condition_met,
    }
}

pub(super) fn cards(v: &Value) -> Result<Vec<CardVM>, Error> {
    seq_with(v, card)
}

struct_readers! {
    pub(super) fn opp_hand -> OppHandCardVM {
        opt assemble: assemble_component,
        req entity_id,
        req turn,
        req origin,
        opt opening_coin,
        opt live_creator_pool,
        opt shifting_source_card_id,
        opt transform_class,
        opt transform_faction_hero,
        opt mirror_roll,
        opt coin,
        opt known_card_type,
        opt known_rarity,
        opt icebelt_draw,
        opt health_payment,
        opt temporary,
        opt pos,
        opt card_id,
        opt name,
        opt cost,
        opt generation_cost,
        opt discovered_printed_cost,
        opt minimum_discovered_cost,
        opt previous_printed_cost,
        opt generation_stats,
        opt generation_stat_bonus,
        opt creator_card_id,
        opt creator_name,
        opt drawer_card_id,
        opt drawer_name,
        opt turns_in_hand,
        opt forged,
        opt stolen,
        opt possible_cards: possible_cards,
        opt gift,
        opt markers,
        opt buffs,
        opt selected_dark_gifts: card_lites,
        opt unchosen_options: card_lites,
        opt choice_source_name,
        opt pool_key,
        opt prepared,
        opt prepare_discount,
        opt cost_delta,
        req source_kind,
        opt known,
        opt aged,
        opt turn_label,
    }
}

pub(super) fn opp_hands(v: &Value) -> Result<Vec<OppHandCardVM>, Error> {
    seq_with(v, opp_hand)
}

struct_readers! {
    pub(super) fn summoned -> OppSummonedVM {
        (card_id, name, cost) = card_head,
        req count,
        opt transformed_count,
        opt rarity,
        opt creator_card_id,
        opt creator_name,
        opt possible_cards: possible_cards,
        opt gift,
        opt markers,
    }
}

pub(super) fn summoned_cards(v: &Value) -> Result<Vec<OppSummonedVM>, Error> {
    seq_with(v, summoned)
}

struct_readers! {
    pub(super) fn played -> OppCardVM {
        (card_id, name, cost) = card_head,
        req count,
        opt rarity,
        opt premium,
    }
}

pub(super) fn played_cards(v: &Value) -> Result<Vec<OppCardVM>, Error> {
    seq_with(v, played)
}

pub(super) fn guess(v: &Value) -> Result<OppGuessCardVM, Error> {
    let f = Fields::of(v, "OppGuessCardVM")?;
    let lite = lite_fields(&f)?;
    Ok(OppGuessCardVM {
        card_id: lite.card_id,
        name: lite.name,
        cost: lite.cost,
        card_type: lite.card_type,
        rarity: lite.rarity,
        attack: lite.attack,
        health: lite.health,
        mechanics: lite.mechanics,
        pos: lite.pos,
        seen: f.req("seen")?,
        fabled: f.opt("fabled")?,
        prob: f.opt("prob")?,
        core: f.opt("core")?,
        prob_pct: f.opt("probPct")?,
    })
}

pub(super) fn guess_cards(v: &Value) -> Result<Vec<OppGuessCardVM>, Error> {
    seq_with(v, guess)
}

pub(super) fn possible(v: &Value) -> Result<PossibleCardVM, Error> {
    let (card_id, name, cost) = card_head(&Fields::of(v, "PossibleCardVM")?)?;
    Ok(PossibleCardVM {
        card_id,
        name,
        cost,
    })
}

fn possible_cards(v: &Value) -> Result<Vec<PossibleCardVM>, Error> {
    seq_with(v, possible)
}

struct_readers! {
    pub(super) fn created -> CreatedCardVM {
        req card_id,
        req name,
        req cost,
        req count,
    }
}

pub(super) fn created_cards(v: &Value) -> Result<Vec<CreatedCardVM>, Error> {
    seq_with(v, created)
}

struct_readers! {
    pub(super) fn sideboard -> SideboardGroupVM {
        req owner_card_id,
        req owner_name,
        req cards: cards,
    }
}

pub(super) fn sideboards(v: &Value) -> Result<Vec<SideboardGroupVM>, Error> {
    seq_with(v, sideboard)
}

#[cfg(test)]
mod tests {
    #[test]
    fn highlight_targets_decode_exactly_and_missing_qualification_fails_closed() {
        use hm_contract::types::{HighlightTargetVM, HighlightTargetZone, HighlightVM};
        let detail = CardDetailVM {
            highlight: Some(HighlightVM {
                excludes_source: false,
                scoped_only: true,
                cards: Vec::new(),
                targets: [
                    HighlightTargetZone::Hand,
                    HighlightTargetZone::Deck,
                    HighlightTargetZone::Board,
                ]
                .into_iter()
                .map(|zone| HighlightTargetVM {
                    spell_school: None,
                    known_deck_only: false,
                    side: hm_contract::types::MatchSide::Me,
                    hand_position: None,
                    entity_id: Some(123),
                    card_id: "VAN_EX1_259".into(),
                    zone,
                    secondary: false,
                })
                .collect(),
            }),
            ..CardDetailVM::default()
        };
        let mut value = serde_json::to_value(&detail).unwrap();
        assert_eq!(super::card_detail(&value).unwrap(), Some(detail));
        value["highlight"]
            .as_object_mut()
            .unwrap()
            .remove("targets");
        let decoded = super::card_detail(&value).unwrap().unwrap();
        assert!(decoded.highlight.unwrap().targets.is_empty());
        for invalid in [serde_json::Value::Null, serde_json::json!(3)] {
            value["highlight"]["targets"] = invalid;
            assert!(super::card_detail(&value).is_err());
            assert!(serde_json::from_value::<CardDetailVM>(value.clone()).is_err());
        }
        for target in [
            serde_json::json!({"cardId":"EX1_259", "zone":"other"}),
            serde_json::json!({"cardId":"EX1_259"}),
            serde_json::json!({"zone":"deck"}),
        ] {
            value["highlight"]["targets"] = serde_json::json!([target]);
            assert!(super::card_detail(&value).is_err());
            assert!(serde_json::from_value::<CardDetailVM>(value.clone()).is_err());
        }
    }

    #[test]
    fn independent_highlight_round_trips_with_all_related_blocks() {
        use hm_contract::types::{CardDetailVM, CardDynamicPartVM, DynamicRelatedVM};
        let detail = CardDetailVM {
            dynamic: Some(DynamicRelatedVM::default()),
            dynamic_parts: Some(vec![CardDynamicPartVM::default()]),
            condition: Some(DynamicRelatedVM::default()),
            condition_note: Some(hm_contract::types::UiText::key("pop.yshaarjReady")),
            highlight: Some(HighlightVM::default()),
            ..CardDetailVM::default()
        };
        let value = serde_json::to_value(&detail).unwrap();
        assert_eq!(super::card_detail(&value).unwrap(), Some(detail));
        let value = serde_json::to_value(CardDetailVM::default()).unwrap();
        assert!(value.get("highlight").is_none());
        assert!(super::card_detail(&value)
            .unwrap()
            .unwrap()
            .highlight
            .is_none());
    }

    use super::*;
    use crate::value_de::parity::check_tree_with;
    use serde_json::json;

    #[test]
    fn arena_package_keeps_face_played_and_remaining_card_details() {
        let card = json!({"cardId":"A", "name":"组卡", "cost":3, "type":"MINION",
            "rarity":"LEGENDARY", "attack":4, "health":5, "mechanics":["TAUNT"], "pos":2});
        check_tree_with(
            json!([{"face":card,"played":[card],"rest":[card]},
                {"face":{"cardId":"B","name":"空组","cost":0},"played":[],"rest":[]}]),
            arena_packages,
        );
        let mut guess_card = card;
        guess_card["seen"] = json!(true);
        guess_card["fabled"] = json!(true);
        guess_card["prob"] = json!(0.6);
        guess_card["probPct"] = json!("60.0%");
        guess_card["core"] = json!(false);
        check_tree_with(guess_card, guess);
    }
    #[test]
    fn entity_identity_missing_and_null_fail_but_zero_is_preserved() {
        {
            let value = serde_json::to_value(OppHandCardVM::default()).unwrap();
            assert_eq!(opp_hand(&value).unwrap().entity_id, 0);
            let mut missing = value.clone();
            missing.as_object_mut().unwrap().remove("entityId");
            assert!(opp_hand(&missing).is_err());
            let mut null = value;
            null["entityId"] = serde_json::Value::Null;
            assert!(opp_hand(&null).is_err());
        }
    }
}
