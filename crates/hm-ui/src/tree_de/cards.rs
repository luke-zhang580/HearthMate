//! 大卡牌子树共用字段读取器；保持契约声明顺序与缺字段规则。

use hm_contract::deck_panel::{CardMetaVM, DrawOddsVM, DrawWithinVM};
use hm_contract::types::{
    ArenaOfferCard, ArenaOfferVM, ArenaPackageHintVM, ArenaPowerSample, AssembleComponentVM,
    AssemblePoolVM, CardDetailVM, CardDynamicPartVM, CardLiteVM, CardVM, CreatedCardVM,
    DeckKnownCardVM, DeckPosition, DeckPositionNamed, DynamicRelatedBranchVM, DynamicRelatedVM,
    HighlightTargetVM, HighlightVM, OppCardVM, OppGuessCardVM, OppHandCardVM, OppSummonedVM,
    OwnHandCardVM, PossibleCardVM, SideboardGroupVM,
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

#[inline(never)]
pub(super) fn card_lites(v: &Value) -> Result<Vec<CardLiteVM>, Error> {
    seq_with(v, card_lite)
}

#[inline(never)]
fn opt_card_lites(f: &Fields<'_>, key: &'static str) -> Result<Vec<CardLiteVM>, Error> {
    Ok(f.opt_with(key, card_lites)?.unwrap_or_default())
}

#[inline(never)]
pub(super) fn own_hand_cards(v: &Value) -> Result<Vec<OwnHandCardVM>, Error> {
    seq_with(v, own_hand_card)
}

struct_readers! {
    fn own_hand_card -> OwnHandCardVM {
        opt condition_met: super::overlay_frame::ui_text,
        req entity_id,
        req card_id,
        req name,
        opt cost,
        opt base_cost,
        opt rarity,
        opt pos,
        opt creator_name,
        opt acquired,
        opt forged,
        opt temporary,
    }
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
        source_text: f.opt_with("sourceText", super::overlay_frame::ui_text)?,
        position_text: f.opt_with("positionText", super::overlay_frame::ui_text)?,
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

fn fill_card_detail(f: &Fields<'_>, out: &mut CardDetailVM) -> Result<(), Error> {
    out.query_side = f.opt_with("querySide", enums::match_side)?;
    out.assemble = f.opt_with("assemble", assemble_component)?;
    out.dynamic_parts = f.opt_with("dynamicParts", |v| seq_with(v, dynamic_part))?;
    let mut slots: [(&'static str, &mut Vec<CardLiteVM>); 20] = [
        ("discoverSelected", &mut out.discover_selected),
        ("discoverShuffled", &mut out.discover_shuffled),
        (
            "earlierDiscoverSelected",
            &mut out.earlier_discover_selected,
        ),
        (
            "earlierDiscoverShuffled",
            &mut out.earlier_discover_shuffled,
        ),
        ("playedSummons", &mut out.played_summons),
        ("earlierPlaySummons", &mut out.earlier_play_summons),
        ("playedEquips", &mut out.played_equips),
        ("earlierPlayEquips", &mut out.earlier_play_equips),
        ("equippedForUs", &mut out.equipped_for_us),
        ("earlierEquippedForUs", &mut out.earlier_equipped_for_us),
        ("givenToUs", &mut out.given_to_us),
        ("earlierGivenToUs", &mut out.earlier_given_to_us),
        ("laterSummons", &mut out.later_summons),
        ("deckCasts", &mut out.deck_casts),
        ("earlierDeckCasts", &mut out.earlier_deck_casts),
        ("triggeredDeckCasts", &mut out.triggered_deck_casts),
        ("playedReveals", &mut out.played_reveals),
        ("earlierPlayReveals", &mut out.earlier_play_reveals),
        ("locationReveals", &mut out.location_reveals),
        ("triggerReveals", &mut out.trigger_reveals),
    ];
    for (key, dst) in &mut slots {
        **dst = opt_card_lites(f, key)?;
    }
    out.observed_choices = f.opt_with("observedChoices", dynamic_related)?;
    out.played_choice = f.opt_with("playedChoice", card_lite)?;
    out.followup_discovers = f
        .opt_with("followupDiscovers", |v| seq_with(v, dynamic_related))?
        .unwrap_or_default();
    out.next_hand_form = f.opt_with("nextHandForm", dynamic_related)?;
    out.card = f.opt_with("card", card_lite)?;
    out.parents = f.req_with("parents", card_lites)?;
    out.related = f.req_with("related", card_lites)?;
    out.gold_image = f.opt("goldImage")?;
    out.premium_image = f.opt("premiumImage")?;
    out.dynamic = f.opt_with("dynamic", dynamic_related)?;
    out.condition = f.opt_with("condition", dynamic_related)?;
    out.condition_note = f.opt_with("conditionNote", super::overlay_frame::ui_text)?;
    out.highlight = f.opt_with("highlight", highlight)?;
    Ok(())
}

#[inline(never)]
pub(crate) fn card_detail(v: &Value) -> Result<Option<CardDetailVM>, Error> {
    if v.is_null() {
        return Ok(None);
    }
    let f = Fields::of(v, "CardDetailVM")?;
    // 顺序写进同一个 Default 实例，避免 36 个 `?` 展开成 O(N^2) 份 Vec 析构梯子
    let mut out = CardDetailVM::default();
    fill_card_detail(&f, &mut out)?;
    Ok(Some(out))
}

#[inline(never)]
fn highlight_targets(v: &Value) -> Result<Vec<HighlightTargetVM>, Error> {
    seq_with(v, highlight_target)
}

#[inline(never)]
fn highlight_target(v: &Value) -> Result<HighlightTargetVM, Error> {
    let f = Fields::of(v, "HighlightTargetVM")?;
    Ok(HighlightTargetVM {
        card_id: f.req("cardId")?,
        spell_school: f.opt("spellSchool")?,
        zone: f.req_with("zone", enums::highlight_target_zone)?,
        side: f.default_with("side", enums::match_side)?,
        hand_position: f.opt("handPosition")?,
        entity_id: f.opt("entityId")?,
        known_deck_only: f.opt("knownDeckOnly")?,
        secondary: f.opt("secondary")?,
    })
}

#[inline(never)]
fn highlight(v: &Value) -> Result<HighlightVM, Error> {
    let f = Fields::of(v, "HighlightVM")?;
    Ok(HighlightVM {
        excludes_source: f.opt("excludesSource")?,
        scoped_only: f.opt("scopedOnly")?,
        cards: f.req_with("cards", card_lites)?,
        targets: f.default_with("targets", highlight_targets)?,
    })
}

struct_readers! {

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

    fn draw_within -> DrawWithinVM {
        req draws,
        req pct,
    }

    fn draw_odds -> DrawOddsVM {
        req pct,
        req within: |v| seq_with(v, draw_within),
    }

    fn card_meta -> CardMetaVM {
        req line: super::overlay_frame::ui_text,
        opt note: enums::meta_note_kind,
        opt sample_n,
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
        opt draw_odds: draw_odds,
        opt meta: card_meta,
        opt linked,
        opt hidden,
        opt depleted,
        opt condition_met: super::overlay_frame::ui_text,
    }
}

pub(super) fn cards(v: &Value) -> Result<Vec<CardVM>, Error> {
    seq_with(v, card)
}

fn fill_opp_hand(f: &Fields<'_>, out: &mut OppHandCardVM) -> Result<(), Error> {
    out.assemble = f.opt_with("assemble", assemble_component)?;
    out.entity_id = f.req("entityId")?;
    out.turn = f.req("turn")?;
    out.origin = f.req("origin")?;
    out.opening_coin = f.opt("openingCoin")?;
    out.live_creator_pool = f.opt("liveCreatorPool")?;
    out.shifting_source_card_id = f.opt("shiftingSourceCardId")?;
    out.transform_class = f.opt("transformClass")?;
    out.transform_faction_hero = f.opt("transformFactionHero")?;
    out.mirror_roll = f.opt("mirrorRoll")?;
    out.coin = f.opt("coin")?;
    out.known_card_type = f.opt("knownCardType")?;
    out.known_rarity = f.opt("knownRarity")?;
    out.icebelt_draw = f.opt("icebeltDraw")?;
    out.health_payment = f.opt("healthPayment")?;
    out.temporary = f.opt("temporary")?;
    out.pos = f.opt("pos")?;
    out.card_id = f.opt("cardId")?;
    out.name = f.opt("name")?;
    out.cost = f.opt("cost")?;
    out.generation_cost = f.opt("generationCost")?;
    out.discovered_printed_cost = f.opt("discoveredPrintedCost")?;
    out.minimum_discovered_cost = f.opt("minimumDiscoveredCost")?;
    out.previous_printed_cost = f.opt("previousPrintedCost")?;
    out.generation_stats = f.opt("generationStats")?;
    out.generation_stat_bonus = f.opt("generationStatBonus")?;
    out.creator_card_id = f.opt("creatorCardId")?;
    out.creator_name = f.opt("creatorName")?;
    out.drawer_card_id = f.opt("drawerCardId")?;
    out.drawer_name = f.opt("drawerName")?;
    out.turns_in_hand = f.opt("turnsInHand")?;
    out.forged = f.opt("forged")?;
    out.stolen = f.opt("stolen")?;
    out.possible_cards = f.opt_with("possibleCards", possible_cards)?;
    out.gift = f.opt("gift")?;
    out.markers = f.opt("markers")?;
    out.buffs = f.opt("buffs")?;
    out.selected_dark_gifts = f.opt_with("selectedDarkGifts", card_lites)?;
    out.unchosen_options = f.opt_with("unchosenOptions", card_lites)?;
    out.choice_source_name = f.opt("choiceSourceName")?;
    out.pool_key = f.opt("poolKey")?;
    out.prepared = f.opt("prepared")?;
    out.prepare_discount = f.opt("prepareDiscount")?;
    out.cost_delta = f.opt("costDelta")?;
    out.source_kind = f.req("sourceKind")?;
    out.known = f.opt("known")?;
    out.aged = f.opt("aged")?;
    out.turn_label = f.opt("turnLabel")?;
    Ok(())
}

/// 顺序写进 `Default` 实例，消除 48 字段 `?` 展开的 O(N^2) 析构代码。
#[inline(never)]
pub(super) fn opp_hand(v: &Value) -> Result<OppHandCardVM, Error> {
    let f = Fields::of(v, "OppHandCardVM")?;
    let mut out = OppHandCardVM::default();
    fill_opp_hand(&f, &mut out)?;
    Ok(out)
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
