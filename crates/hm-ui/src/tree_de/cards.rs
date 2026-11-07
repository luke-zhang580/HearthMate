//! 大卡牌子树共用字段读取器；保持契约声明顺序与缺字段规则。

use hm_contract::types::{
    ArenaOfferCard, ArenaOfferVM, ArenaPackageHintVM, AssembleComponentVM, AssemblePoolVM,
    CardDetailVM, CardDynamicPartVM, CardLiteVM, CardVM, CreatedCardVM, DeckKnownCardVM,
    DeckPosition, DeckPositionNamed, DynamicRelatedBranchVM, DynamicRelatedVM, OppCardVM,
    OppGuessCardVM, OppHandCardVM, OppSummonedVM, OwnHandCardVM, PossibleCardVM, SideboardGroupVM,
};
use serde_json::{Error, Value};

use crate::value_de::{invalid_type, seq_with, Fields};

use super::enums;

pub(super) fn assemble_component(v: &Value) -> Result<AssembleComponentVM, Error> {
    let f = Fields::of(v, "AssembleComponentVM")?;
    Ok(AssembleComponentVM {
        en: f.req("en")?,
        zh: f.req("zh")?,
    })
}

fn assemble_pool(v: &Value) -> Result<AssemblePoolVM, Error> {
    let f = Fields::of(v, "AssemblePoolVM")?;
    Ok(AssemblePoolVM {
        game_build: f.req("gameBuild")?,
        notice: f.req("notice")?,
        components: f.req_with("components", |v| match v {
            Value::Object(map) => map
                .iter()
                .map(|(key, value)| assemble_component(value).map(|c| (key.clone(), c)))
                .collect(),
            other => Err(invalid_type(other, &"a map")),
        })?,
    })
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
        card_type: f.opt("type")?,
        rarity: f.opt("rarity")?,
        attack: f.opt("attack")?,
        health: f.opt("health")?,
        mechanics: f.opt("mechanics")?,
        pos: f.opt("pos")?,
    })
}

pub(crate) fn card_lite(v: &Value) -> Result<CardLiteVM, Error> {
    let f = Fields::of(v, "CardLiteVM")?;
    Ok(CardLiteVM {
        card_id: f.req("cardId")?,
        name: f.req("name")?,
        cost: f.req("cost")?,
        card_type: f.opt("type")?,
        rarity: f.opt("rarity")?,
        attack: f.opt("attack")?,
        health: f.opt("health")?,
        mechanics: f.opt("mechanics")?,
        pos: f.opt("pos")?,
    })
}

pub(super) fn card_lites(v: &Value) -> Result<Vec<CardLiteVM>, Error> {
    seq_with(v, card_lite)
}

pub(super) fn arena_packages(v: &Value) -> Result<Vec<ArenaPackageHintVM>, Error> {
    seq_with(v, arena_package)
}

fn arena_package(v: &Value) -> Result<ArenaPackageHintVM, Error> {
    let f = Fields::of(v, "ArenaPackageHintVM")?;
    Ok(ArenaPackageHintVM {
        face: f.req_with("face", card_lite)?,
        played: f.req_with("played", card_lites)?,
        rest: f.req_with("rest", card_lites)?,
    })
}

pub(super) fn deck_known_cards(v: &Value) -> Result<Vec<DeckKnownCardVM>, Error> {
    seq_with(v, deck_known_card)
}

pub(super) fn deck_known_card(v: &Value) -> Result<DeckKnownCardVM, Error> {
    let f = Fields::of(v, "DeckKnownCardVM")?;
    let lite = lite_fields(&f)?;
    Ok(DeckKnownCardVM {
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
        card: f.opt_with("card", card_lite)?,
        parents: f.req_with("parents", card_lites)?,
        related: f.req_with("related", card_lites)?,
        gold_image: f.opt("goldImage")?,
        premium_image: f.opt("premiumImage")?,
        dynamic: f.opt_with("dynamic", dynamic_related)?,
        condition: f.opt_with("condition", dynamic_related)?,
    }))
}

pub(super) fn dynamic_related(v: &Value) -> Result<DynamicRelatedVM, Error> {
    let f = Fields::of(v, "DynamicRelatedVM")?;
    Ok(DynamicRelatedVM {
        kind: f.req_with("kind", enums::dynamic_related_kind)?,
        oracle_kind: f.opt_with("oracleKind", enums::oracle_kind)?,
        affect_kind: f.opt_with("affectKind", enums::affect_kind)?,
        title_key: f.opt("titleKey")?,
        cards: f.req_with("cards", card_lites)?,
        unknown_count: f.opt("unknownCount")?,
        pool_source: f.opt_with("poolSource", enums::pool_source)?,
        branches: f.opt_with("branches", related_branches)?,
        assemble: f.opt_with("assemble", assemble_pool)?,
    })
}

fn dynamic_part(v: &Value) -> Result<CardDynamicPartVM, Error> {
    let f = Fields::of(v, "CardDynamicPartVM")?;
    Ok(CardDynamicPartVM {
        source: f.req_with("source", card_lite)?,
        half: f.req("half")?,
        label: f.req("label")?,
        dynamic: f.req_with("dynamic", dynamic_related)?,
    })
}

fn related_branches(v: &Value) -> Result<Vec<DynamicRelatedBranchVM>, Error> {
    seq_with(v, related_branch)
}

pub(super) fn related_branch(v: &Value) -> Result<DynamicRelatedBranchVM, Error> {
    let f = Fields::of(v, "DynamicRelatedBranchVM")?;
    Ok(DynamicRelatedBranchVM {
        label: f.req("label")?,
        cards: f.req_with("cards", card_lites)?,
        pool_source: f.opt_with("poolSource", enums::pool_source)?,
    })
}

pub(super) fn arena_offer_card(v: &Value) -> Result<ArenaOfferCard, Error> {
    let f = Fields::of(v, "ArenaOfferCard")?;
    Ok(ArenaOfferCard {
        card_id: f.req("cardId")?,
        name: f.req("name")?,
        cost: f.req("cost")?,
        wr: f.opt("wr")?,
        wr_kind: f.opt_with("wrKind", enums::arena_wr_kind)?,
        wr_tone: f.opt_with("wrTone", enums::wr_tone)?,
        n: f.opt("n")?,
        pick_rate: f.opt("pickRate")?,
        pick_rate_high_wins: f.opt("pickRateHighWins")?,
        pick_rate_impact: f.opt("pickRateImpact")?,
        offered_n: f.opt("offeredN")?,
        wr_lower_bound: f.opt("wrLowerBound")?,
        played_wr: f.opt("playedWr")?,
        played_n: f.opt("playedN")?,
        deck_impact: f.opt("deckImpact")?,
        drawn_impact: f.opt("drawnImpact")?,
        projected_deck_score: f.opt("projectedDeckScore")?,
        deck_adj: f.opt("deckAdj")?,
        rank_score: f.opt("rankScore")?,
        recommended: f.opt("recommended")?,
        synergies: f.opt("synergies")?,
        low_data: f.opt("lowData")?,
        is_package_card: f.opt("isPackageCard")?,
        package_of: f.opt("packageOf")?,
        package_avg: f.opt("packageAvg")?,
        package_min: f.opt("packageMin")?,
        package_size: f.opt("packageSize")?,
        package_scored: f.opt("packageScored")?,
        rarity: f.opt("rarity")?,
    })
}

pub(super) fn arena_offer_cards(v: &Value) -> Result<Vec<ArenaOfferCard>, Error> {
    seq_with(v, arena_offer_card)
}

pub(super) fn arena_offer(v: &Value) -> Result<ArenaOfferVM, Error> {
    let f = Fields::of(v, "ArenaOfferVM")?;
    Ok(ArenaOfferVM {
        cards: f.req_with("cards", arena_offer_cards)?,
        source: f.req_with("source", enums::arena_offer_source)?,
        stats_mode: f.opt_with("statsMode", enums::arena_stats_mode)?,
        stats_context: f.opt_with("statsContext", enums::arena_stat_context)?,
        class_wr: f.opt("classWr")?,
    })
}

pub(super) fn card(v: &Value) -> Result<CardVM, Error> {
    let f = Fields::of(v, "CardVM")?;
    Ok(CardVM {
        card_id: f.req("cardId")?,
        dbf_id: f.opt("dbfId")?,
        name: f.req("name")?,
        cost: f.req("cost")?,
        rarity: f.opt("rarity")?,
        initial: f.req("initial")?,
        remaining: f.req("remaining")?,
        premium: f.opt("premium")?,
        draw_odds: f.opt("drawOdds")?,
        meta: f.opt("meta")?,
        linked: f.opt("linked")?,
        hidden: f.opt("hidden")?,
        depleted: f.opt("depleted")?,
    })
}

pub(super) fn cards(v: &Value) -> Result<Vec<CardVM>, Error> {
    seq_with(v, card)
}

pub(super) fn own_hand(v: &Value) -> Result<OwnHandCardVM, Error> {
    let f = Fields::of(v, "OwnHandCardVM")?;
    let entity_id = f.opt("entityId")?;
    let assemble = f.opt_with("assemble", assemble_component)?;
    let (card_id, name, cost) = card_head(&f)?;
    Ok(OwnHandCardVM {
        entity_id,
        assemble,
        card_id,
        name,
        cost,
        pos: f.opt("pos")?,
        turn: f.opt("turn")?,
        base_cost: f.opt("baseCost")?,
        gained: f.opt("gained")?,
        creator_card_id: f.opt("creatorCardId")?,
        creator_name: f.opt("creatorName")?,
        turns_in_hand: f.opt("turnsInHand")?,
        forged: f.opt("forged")?,
        stolen: f.opt("stolen")?,
        source_kind: f.req("sourceKind")?,
        cost_delta: f.opt("costDelta")?,
        turn_label: f.opt("turnLabel")?,
        keywords: f.opt("keywords")?,
    })
}

pub(super) fn own_hands(v: &Value) -> Result<Vec<OwnHandCardVM>, Error> {
    seq_with(v, own_hand)
}

pub(super) fn opp_hand(v: &Value) -> Result<OppHandCardVM, Error> {
    let f = Fields::of(v, "OppHandCardVM")?;
    Ok(OppHandCardVM {
        assemble: f.opt_with("assemble", assemble_component)?,
        entity_id: f.opt("entityId")?,
        turn: f.req("turn")?,
        origin: f.req("origin")?,
        opening_coin: f.opt("openingCoin")?,
        pos: f.opt("pos")?,
        card_id: f.opt("cardId")?,
        name: f.opt("name")?,
        cost: f.opt("cost")?,
        creator_card_id: f.opt("creatorCardId")?,
        creator_name: f.opt("creatorName")?,
        drawer_card_id: f.opt("drawerCardId")?,
        drawer_name: f.opt("drawerName")?,
        turns_in_hand: f.opt("turnsInHand")?,
        forged: f.opt("forged")?,
        stolen: f.opt("stolen")?,
        possible_cards: f.opt_with("possibleCards", possible_cards)?,
        gift: f.opt("gift")?,
        markers: f.opt("markers")?,
        buffs: f.opt("buffs")?,
        pool_key: f.opt("poolKey")?,
        prepared: f.opt("prepared")?,
        source_kind: f.req("sourceKind")?,
        known: f.opt("known")?,
        aged: f.opt("aged")?,
        turn_label: f.opt("turnLabel")?,
    })
}

pub(super) fn opp_hands(v: &Value) -> Result<Vec<OppHandCardVM>, Error> {
    seq_with(v, opp_hand)
}

pub(super) fn summoned(v: &Value) -> Result<OppSummonedVM, Error> {
    let f = Fields::of(v, "OppSummonedVM")?;
    let (card_id, name, cost) = card_head(&f)?;
    Ok(OppSummonedVM {
        card_id,
        name,
        cost,
        count: f.req("count")?,
        creator_card_id: f.opt("creatorCardId")?,
        creator_name: f.opt("creatorName")?,
        possible_cards: f.opt_with("possibleCards", possible_cards)?,
        gift: f.opt("gift")?,
        markers: f.opt("markers")?,
    })
}

pub(super) fn summoned_cards(v: &Value) -> Result<Vec<OppSummonedVM>, Error> {
    seq_with(v, summoned)
}

pub(super) fn played(v: &Value) -> Result<OppCardVM, Error> {
    let f = Fields::of(v, "OppCardVM")?;
    let (card_id, name, cost) = card_head(&f)?;
    Ok(OppCardVM {
        card_id,
        name,
        cost,
        count: f.req("count")?,
        premium: f.opt("premium")?,
    })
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

pub(super) fn created(v: &Value) -> Result<CreatedCardVM, Error> {
    let f = Fields::of(v, "CreatedCardVM")?;
    Ok(CreatedCardVM {
        card_id: f.req("cardId")?,
        name: f.req("name")?,
        cost: f.req("cost")?,
        count: f.req("count")?,
    })
}

pub(super) fn created_cards(v: &Value) -> Result<Vec<CreatedCardVM>, Error> {
    seq_with(v, created)
}

pub(super) fn sideboard(v: &Value) -> Result<SideboardGroupVM, Error> {
    let f = Fields::of(v, "SideboardGroupVM")?;
    Ok(SideboardGroupVM {
        owner_card_id: f.req("ownerCardId")?,
        owner_name: f.req("ownerName")?,
        cards: f.req_with("cards", cards)?,
    })
}

pub(super) fn sideboards(v: &Value) -> Result<Vec<SideboardGroupVM>, Error> {
    seq_with(v, sideboard)
}

#[cfg(test)]
mod tests {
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
}
