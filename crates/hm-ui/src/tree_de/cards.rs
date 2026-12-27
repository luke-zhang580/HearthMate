//! 大卡牌子树共用字段读取器；保持契约声明顺序与缺字段规则。

use hm_contract::deck_panel::{CardMetaVM, DrawOddsVM, DrawWithinVM};
use hm_contract::opp_panel::OppHandTurnLabelVM;
use hm_contract::types::{
    ArenaLegendaryBucketCardVM, ArenaLegendaryBucketVM, ArenaOfferCard, ArenaOfferVM,
    ArenaPackageHintVM, ArenaPowerSample, AssembleComponentVM, AssembleOptionRateVM,
    AssemblePoolVM, CardBuffVM, CardDetailGroupVM, CardDetailVM, CardDynamicPartVM, CardLiteVM,
    CardVM, CreatedCardVM, DeckKnownCardVM, DeckPosition, DeckPositionNamed,
    DynamicRelatedBranchVM, DynamicRelatedVM, HighlightTargetVM, HighlightVM, OppCardVM,
    OppGuessCardVM, OppHandCardVM, OppSummonedVM, OwnHandCardVM, PossibleCardVM, SideboardGroupVM,
};
use serde_json::{Error, Value};

use crate::value_de::{expect_map, seq_with, struct_readers, Fields};

use super::enums;

struct_readers! {
    pub(super) fn assemble_component -> AssembleComponentVM {
        req en,
        req zh,
    }

    fn assemble_option_rate -> AssembleOptionRateVM {
        req card_id,
        req name,
        req en,
        req zh,
        opt count,
        opt appearance_bp,
        opt pick_rate_bp,
    }

    fn assemble_pool -> AssemblePoolVM {
        req game_build,
        req components: |v| {
            let map = expect_map(v)?;
            let mut out = AssemblePoolVM::default().components;
            out.reserve(map.len());
            for (key, value) in map {
                out.insert(key.clone(), assemble_component(value)?);
            }
            Ok(out)
        },
        opt base_total,
        opt donor_total,
        opt first_options: |v| seq_with(v, assemble_option_rate),
        opt body_options: card_lites,
        opt second_options: |v| seq_with(v, assemble_option_rate),
        opt extra_cards: card_lites,
    }
}

/// `cardId` / `name` / `cost`：悬浮层的卡牌结构都按这个顺序连着声明，读取器共用这一份，不在每个结构里各展开三次。
/// 主窗也解的结构（`CardLiteVM` / `CreatedCardVM` / `ArenaOfferCard`）照旧逐字段读：主窗里共用反而更大。
#[inline(never)]
pub(super) fn card_head(f: &Fields<'_>) -> Result<(String, String, i64), Error> {
    Ok((f.req("cardId")?, f.req("name")?, f.req("cost")?))
}

/// 悬浮层 `DeckKnownCardVM` / `OppGuessCardVM` 共用的 9 个基础字段（不含 `CardLiteVM` 独有的费用字段）。
struct CommonLiteFields {
    card_id: String,
    name: String,
    cost: i64,
    card_type: Option<String>,
    rarity: Option<String>,
    attack: Option<i64>,
    health: Option<i64>,
    mechanics: Option<Vec<String>>,
    pos: Option<i64>,
}

#[inline(never)]
fn common_lite_fields(f: &Fields<'_>) -> Result<CommonLiteFields, Error> {
    let (card_id, name, cost) = card_head(f)?;
    Ok(CommonLiteFields {
        card_id,
        name,
        cost,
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
        opt generation_stat_bonus,
        opt finale_bonus,
        opt card_type as "type",
        opt rarity,
        opt attack,
        opt health,
        opt mechanics,
        opt pos,
        opt copies,
        opt odds_bp,
    }

    fn card_detail_group -> CardDetailGroupVM {
        req label_key,
        req cards: card_lites,
        opt stats: enums::card_detail_stats,
        opt checked,
    }
}

#[inline(never)]
pub(super) fn card_lites(v: &Value) -> Result<Vec<CardLiteVM>, Error> {
    seq_with(v, card_lite)
}

#[inline(never)]
fn card_detail_groups(v: &Value) -> Result<Vec<CardDetailGroupVM>, Error> {
    seq_with(v, card_detail_group)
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
        opt immolate_turns,
        opt stat_change,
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

    fn arena_legendary_bucket_card -> ArenaLegendaryBucketCardVM {
        req card_id,
        req name,
        req cost,
        opt rarity,
        default_or known_not_in_deck: bool::default,
    }

    fn arena_legendary_bucket -> ArenaLegendaryBucketVM {
        req id,
        req legendary_card_id,
        req legendary_name,
        req cards: arena_legendary_bucket_cards,
    }
}

fn arena_legendary_bucket_cards(v: &Value) -> Result<Vec<ArenaLegendaryBucketCardVM>, Error> {
    seq_with(v, arena_legendary_bucket_card)
}

pub(super) fn arena_legendary_buckets(v: &Value) -> Result<Vec<ArenaLegendaryBucketVM>, Error> {
    seq_with(v, arena_legendary_bucket)
}

pub(super) fn deck_known_cards(v: &Value) -> Result<Vec<DeckKnownCardVM>, Error> {
    seq_with(v, deck_known_card)
}

pub(super) fn deck_known_card(v: &Value) -> Result<DeckKnownCardVM, Error> {
    let f = Fields::of(v, "DeckKnownCardVM")?;
    let lite = common_lite_fields(&f)?;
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
        name_text: f.opt_with("nameText", super::overlay_frame::ui_text)?,
        source: f.req_with("source", enums::deck_known_source)?,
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
    out.outcome_groups = f.default_with("outcomeGroups", card_detail_groups)?;
    out.related_groups = f.default_with("relatedGroups", card_detail_groups)?;
    out.observed_choices = f.opt_with("observedChoices", dynamic_related)?;
    out.played_choice = f.opt_with("playedChoice", card_lite)?;
    out.followup_discovers =
        f.default_with("followupDiscovers", |v| seq_with(v, dynamic_related))?;
    out.next_hand_form = f.opt_with("nextHandForm", dynamic_related)?;
    out.card = f.opt_with("card", card_lite)?;
    out.parents = f.req_with("parents", card_lites)?;
    out.related = f.req_with("related", card_lites)?;
    out.dynamic = f.opt_with("dynamic", dynamic_related)?;
    out.condition = f.opt_with("condition", dynamic_related)?;
    out.condition_note = f.opt_with("conditionNote", super::overlay_frame::ui_text)?;
    out.highlight = f.opt_with("highlight", highlight)?;
    out.suppress_drawpool_synergy = f.opt("suppressDrawpoolSynergy")?;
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
        channel: f.opt("channel")?,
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
        opt uniform_odds_bp,
        opt discover_hit_bp,
    }

    fn dynamic_part -> CardDynamicPartVM {
        req source: card_lite,
        req half,
        req label,
        req dynamic: dynamic_related,
        opt suppress_drawpool_synergy,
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
        opt class_tier,
        opt wr_kind: enums::arena_wr_kind,
        opt wr_tone: enums::wr_tone,
        opt n,
        opt pick_rate,
        opt pick_rate_high_wins,
        opt high_win_threshold,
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
        opt power_baseline: super::overlay_frame::ui_text,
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
        opt dredged,
    }
}

pub(super) fn cards(v: &Value) -> Result<Vec<CardVM>, Error> {
    seq_with(v, card)
}

struct_readers! {
    fn card_buff -> CardBuffVM {
        req card_id,
        req name,
    }

    fn opp_hand_turn_label -> OppHandTurnLabelVM {
        req kind: enums::opp_hand_turn_kind,
        opt round,
    }
}

fn card_buffs(v: &Value) -> Result<Vec<CardBuffVM>, Error> {
    seq_with(v, card_buff)
}

fn fill_opp_hand(f: &Fields<'_>, out: &mut OppHandCardVM) -> Result<(), Error> {
    out.assemble = f.opt_with("assemble", assemble_component)?;
    out.entity_id = f.req("entityId")?;
    out.turn = f.req("turn")?;
    out.origin = f.req_with("origin", enums::opp_hand_origin)?;
    out.opening_coin = f.opt("openingCoin")?;
    out.live_creator_pool = f.opt("liveCreatorPool")?;
    out.shifting_source_card_id = f.opt("shiftingSourceCardId")?;
    out.transform_class = f.opt("transformClass")?;
    out.transform_faction_hero = f.opt("transformFactionHero")?;
    out.mirror_roll = f.opt("mirrorRoll")?;
    out.coin = f.opt("coin")?;
    out.known_card_type = f.opt("knownCardType")?;
    out.known_rarity = f.opt("knownRarity")?;
    out.icebelt_draw = f.opt_with("icebeltDraw", enums::icebelt_draw_hint)?;
    out.scion_runes = f.opt("scionRunes")?;
    out.cheese_summon_cost = f.opt("cheeseSummonCost")?;
    out.health_payment = f.opt("healthPayment")?;
    out.temporary = f.opt("temporary")?;
    out.immolate_turns = f.opt("immolateTurns")?;
    out.stat_change = f.opt("statChange")?;
    out.pos = f.opt("pos")?;
    out.card_id = f.opt("cardId")?;
    out.name = f.opt("name")?;
    out.cost = f.opt("cost")?;
    out.generation_cost = f.opt("generationCost")?;
    out.discovered_printed_cost = f.opt("discoveredPrintedCost")?;
    out.generated_printed_cost = f.opt("generatedPrintedCost")?;
    out.minimum_discovered_cost = f.opt("minimumDiscoveredCost")?;
    out.previous_printed_cost = f.opt("previousPrintedCost")?;
    out.transformed_printed_cost = f.opt("transformedPrintedCost")?;
    out.generation_stats = f.opt("generationStats")?;
    out.generation_stat_bonus = f.opt("generationStatBonus")?;
    out.creator_card_id = f.opt("creatorCardId")?;
    out.creator_name = f.opt("creatorName")?;
    out.creator_transformed = f.opt("creatorTransformed")?;
    out.hidden_name_key = f.opt("hiddenNameKey")?;
    out.cost_kind = f.opt_with("costKind", enums::opp_hand_cost_kind)?;
    out.dredged = f.opt("dredged")?;
    out.sequence_info = f.opt("sequenceInfo")?;
    out.drawer_card_id = f.opt("drawerCardId")?;
    out.drawer_name = f.opt("drawerName")?;
    out.turns_in_hand = f.opt("turnsInHand")?;
    out.forged = f.opt("forged")?;
    out.stolen = f.opt("stolen")?;
    out.possible_cards = f.opt_with("possibleCards", possible_cards)?;
    out.gift = f.opt("gift")?;
    out.markers = f.opt_with("markers", enums::tracked_mechanics)?;
    out.buffs = f.opt_with("buffs", card_buffs)?;
    out.selected_dark_gifts = f.opt_with("selectedDarkGifts", card_lites)?;
    out.unchosen_options = f.opt_with("unchosenOptions", card_lites)?;
    out.choice_source_name = f.opt("choiceSourceName")?;
    out.pool_key = f.opt("poolKey")?;
    out.prepared = f.opt("prepared")?;
    out.prepare_discount = f.opt("prepareDiscount")?;
    out.cost_delta = f.opt("costDelta")?;
    out.source_kind = f.req_with("sourceKind", enums::opp_hand_source)?;
    out.known = f.opt("known")?;
    out.aged = f.opt("aged")?;
    out.turn_label = f.opt_with("turnLabel", opp_hand_turn_label)?;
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
        opt markers: enums::tracked_mechanics,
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
        opt tag: enums::my_other_tag,
        opt into_name,
        opt into_card_id,
    }
}

pub(super) fn played_cards(v: &Value) -> Result<Vec<OppCardVM>, Error> {
    seq_with(v, played)
}

pub(super) fn guess(v: &Value) -> Result<OppGuessCardVM, Error> {
    let f = Fields::of(v, "OppGuessCardVM")?;
    let lite = common_lite_fields(&f)?;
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
    let f = Fields::of(v, "PossibleCardVM")?;
    let (card_id, name, cost) = card_head(&f)?;
    Ok(PossibleCardVM {
        card_id,
        name,
        cost,
        card_type: f.opt("type")?,
        rarity: f.opt("rarity")?,
        attack: f.opt("attack")?,
        health: f.opt("health")?,
        mechanics: f.opt("mechanics")?,
        generation_cost: f.opt("generationCost")?,
        generation_discount: f.opt("generationDiscount")?,
        generation_stat_bonus: f.opt("generationStatBonus")?,
        finale_bonus: f.opt("finaleBonus")?,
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
        opt casts_when_drawn,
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
                    HighlightTargetZone::AddedDeck,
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
                    channel: None,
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
            dynamic_parts: Some(vec![
                CardDynamicPartVM::default(),
                CardDynamicPartVM {
                    suppress_drawpool_synergy: true,
                    ..CardDynamicPartVM::default()
                },
            ]),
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

    /// RV-13：编译期穷举守卫——`CardDetailVM` / `OppHandCardVM` 新增字段时必须同步更新
    /// `fill_card_detail` / `fill_opp_hand` 与此解构列表，不能静默落空。
    #[test]
    fn handwritten_fillers_cover_every_contract_field() {
        let CardDetailVM {
            query_side: _,
            assemble: _,
            dynamic_parts: _,
            outcome_groups: _,
            related_groups: _,
            observed_choices: _,
            played_choice: _,
            followup_discovers: _,
            next_hand_form: _,
            card: _,
            parents: _,
            related: _,
            dynamic: _,
            condition: _,
            condition_note: _,
            highlight: _,
            suppress_drawpool_synergy: _,
        } = CardDetailVM::default();

        let OppHandCardVM {
            assemble: _,
            entity_id: _,
            turn: _,
            origin: _,
            opening_coin: _,
            live_creator_pool: _,
            shifting_source_card_id: _,
            transform_class: _,
            transform_faction_hero: _,
            mirror_roll: _,
            coin: _,
            known_card_type: _,
            known_rarity: _,
            icebelt_draw: _,
            scion_runes: _,
            cheese_summon_cost: _,
            health_payment: _,
            temporary: _,
            immolate_turns: _,
            stat_change: _,
            pos: _,
            card_id: _,
            name: _,
            cost: _,
            generation_cost: _,
            discovered_printed_cost: _,
            generated_printed_cost: _,
            minimum_discovered_cost: _,
            previous_printed_cost: _,
            transformed_printed_cost: _,
            generation_stats: _,
            generation_stat_bonus: _,
            creator_card_id: _,
            creator_name: _,
            creator_transformed: _,
            hidden_name_key: _,
            cost_kind: _,
            dredged: _,
            sequence_info: _,
            drawer_card_id: _,
            drawer_name: _,
            turns_in_hand: _,
            forged: _,
            stolen: _,
            possible_cards: _,
            gift: _,
            markers: _,
            buffs: _,
            selected_dark_gifts: _,
            unchosen_options: _,
            choice_source_name: _,
            pool_key: _,
            prepared: _,
            prepare_discount: _,
            cost_delta: _,
            source_kind: _,
            known: _,
            aged: _,
            turn_label: _,
        } = OppHandCardVM::default();
    }

    /// RV-13：`card_detail` 的 Vec 字段对 null 与 serde 一样拒收，且 `deck_known_card` / `guess` 不误检无关费用键。
    #[test]
    fn card_detail_and_sub_readers_match_serde_parity() {
        let lite = json!({"cardId":"CS2_029","name":"火球术","cost":4});
        let detail_json = json!({
            "querySide": "me",
            "outcomeGroups": [{"labelKey": "pop.playedSummons", "cards": [lite], "stats": "onSummon"}],
            "relatedGroups": [{"labelKey": "pop.oldGodAbilities", "cards": [lite]}],
            "followupDiscovers": [{"kind": "genpool", "cards": [lite]}],
            "parents": [lite],
            "related": [],
        });
        check_tree_with::<Option<CardDetailVM>>(detail_json.clone(), card_detail);
        for key in ["outcomeGroups", "relatedGroups", "followupDiscovers"] {
            let mut bad = detail_json.clone();
            bad[key] = Value::Null;
            assert!(
                card_detail(&bad).is_err(),
                "CardDetailVM.{key}=null 应与 serde 一样报错"
            );
            assert!(serde_json::from_value::<CardDetailVM>(bad).is_err());
        }

        // DeckKnownCardVM / OppGuessCardVM 契约无 retainedCost 等键，含非数值垃圾键时应与 serde 一样忽略
        let deck_known = json!({
            "entityId": 12,
            "cardId": "CS2_029",
            "name": "火球术",
            "cost": 4,
            "source": "reveal",
            "position": "top",
            "retainedCost": "ignored-unknown",
        });
        check_tree_with::<DeckKnownCardVM>(deck_known, deck_known_card);

        let opp_guess = json!({
            "cardId": "CS2_029",
            "name": "火球术",
            "cost": 4,
            "seen": true,
            "generationDiscount": "ignored-unknown",
        });
        check_tree_with::<OppGuessCardVM>(opp_guess, guess);

        let hand = serde_json::to_value(OppHandCardVM::default()).unwrap();
        check_tree_with::<OppHandCardVM>(hand, opp_hand);
        for hand in [
            OppHandCardVM {
                scion_runes: Some(6),
                ..Default::default()
            },
            OppHandCardVM {
                cheese_summon_cost: Some(7),
                ..Default::default()
            },
        ] {
            check_tree_with::<OppHandCardVM>(serde_json::to_value(hand).unwrap(), opp_hand);
        }

        let own = json!({
            "entityId": 9,
            "cardId": "CS2_029",
            "name": "火球术",
            "cost": 4,
            "baseCost": 4,
            "pos": 1,
            "forged": false,
            "temporary": true,
        });
        check_tree_with::<OwnHandCardVM>(own, own_hand_card);
    }
}
