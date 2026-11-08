//! 组卡器回包（搜卡、解码卡组、编码卡组、英雄 dbfId）的树读取器；构筑事实、符文与备牌区原样保留。

use hm_contract::ipc::{
    DeckConstructionCard, DeckSideboardCard, DecodeDeckReply, DecodedDeckCard, EncodeDeckReply,
    HeroDbfReply, SearchCardRow, SearchCardsReply, SideboardRule,
};
use serde_json::{Error, Value};

use crate::value_de::{seq_with, Fields};

use super::deck_cache::deck_runes;

pub(crate) fn search_cards(v: &Value) -> Result<SearchCardsReply, Error> {
    let f = Fields::of(v, "SearchCardsReply")?;
    Ok(SearchCardsReply {
        cards: f.req_with("cards", |v| seq_with(v, search_row))?,
        truncated: f.req("truncated")?,
    })
}

fn search_row(v: &Value) -> Result<SearchCardRow, Error> {
    let f = Fields::of(v, "SearchCardRow")?;
    Ok(SearchCardRow {
        construction: f.opt_with("construction", construction)?,
        rune_cost: f.req_with("runeCost", deck_runes)?,
        deck_eligible: f.req("deckEligible")?,
        standard_legal: f.opt("standardLegal")?,
        card_id: f.req("cardId")?,
        name: f.req("name")?,
        cost: f.req("cost")?,
        dbf_id: f.opt("dbfId")?,
        rarity: f.opt("rarity")?,
        card_class: f.opt("cardClass")?,
        card_type: f.opt("type")?,
        classes: f.opt("classes")?,
    })
}

fn construction(v: &Value) -> Result<DeckConstructionCard, Error> {
    let f = Fields::of(v, "DeckConstructionCard")?;
    Ok(DeckConstructionCard {
        copy_of_card_ids: f.opt("copyOfCardIds")?,
        banned_from_sideboard: f.opt("bannedFromSideboard")?,
        primary_beast: f.opt("primaryBeast")?,
        sideboard: f.opt_with("sideboard", sideboard_rule)?,
    })
}

fn sideboard_rule(v: &Value) -> Result<SideboardRule, Error> {
    let f = Fields::of(v, "SideboardRule")?;
    Ok(SideboardRule {
        max_sideboard_cards: f.req("maxSideboardCards")?,
        sideboard_subset: f.opt("sideboardSubset")?,
        sideboard_ignores_class: f.req("sideboardIgnoresClass")?,
        sideboard_cards_count_as_max: f.req("sideboardCardsCountAsMax")?,
    })
}

pub(crate) fn decode_deck(v: &Value) -> Result<DecodeDeckReply, Error> {
    let f = Fields::of(v, "DecodeDeckReply")?;
    Ok(DecodeDeckReply {
        ok: f.req("ok")?,
        error: f.opt("error")?,
        format: f.opt("format")?,
        heroes: f.opt("heroes")?,
        cards: f.opt_with("cards", decoded_cards)?,
        sideboards: f.opt_with("sideboards", |v| seq_with(v, sideboard_card))?,
        sideboard_cards: f.opt_with("sideboardCards", decoded_cards)?,
        hero_class: f.opt("heroClass")?,
    })
}

fn decoded_cards(v: &Value) -> Result<Vec<DecodedDeckCard>, Error> {
    seq_with(v, decoded_card)
}

fn decoded_card(v: &Value) -> Result<DecodedDeckCard, Error> {
    let f = Fields::of(v, "DecodedDeckCard")?;
    Ok(DecodedDeckCard {
        construction: f.opt_with("construction", construction)?,
        card_type: f.opt("type")?,
        rune_cost: f.opt_with("runeCost", deck_runes)?,
        deck_eligible: f.opt("deckEligible")?,
        standard_legal: f.opt("standardLegal")?,
        dbf_id: f.req("dbfId")?,
        count: f.req("count")?,
        card_id: f.req("cardId")?,
        name: f.req("name")?,
        cost: f.req("cost")?,
        rarity: f.opt("rarity")?,
        card_class: f.opt("cardClass")?,
        classes: f.opt("classes")?,
    })
}

fn sideboard_card(v: &Value) -> Result<DeckSideboardCard, Error> {
    let f = Fields::of(v, "DeckSideboardCard")?;
    Ok(DeckSideboardCard {
        card: f.req("card")?,
        owner: f.req("owner")?,
        count: f.req("count")?,
    })
}

pub(crate) fn hero_dbf(v: &Value) -> Result<HeroDbfReply, Error> {
    let f = Fields::of(v, "HeroDbfReply")?;
    Ok(HeroDbfReply {
        ok: f.req("ok")?,
        error: f.opt("error")?,
        dbf_id: f.opt("dbfId")?,
    })
}

pub(crate) fn encode_deck(v: &Value) -> Result<EncodeDeckReply, Error> {
    let f = Fields::of(v, "EncodeDeckReply")?;
    Ok(EncodeDeckReply {
        ok: f.req("ok")?,
        error: f.opt("error")?,
        code: f.opt("code")?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::value_de::parity::check_tree_with;
    use serde_json::json;

    fn construction_full() -> Value {
        json!({"copyOfCardIds":[i64::MIN, 0, i64::MAX],"bannedFromSideboard":true,"primaryBeast":true,
            "sideboard":{"maxSideboardCards":3,"sideboardSubset":"ZILLIAX_MODULES",
                "sideboardIgnoresClass":true,"sideboardCardsCountAsMax":false}})
    }

    #[test]
    fn search_reader_keeps_construction_runes_legality_and_truncation() {
        let full = json!({"construction":construction_full(),
            "runeCost":{"blood":2,"frost":0,"unholy":1},"deckEligible":true,"standardLegal":false,
            "cardId":"ETC_080","name":"组卡","cost":5,"dbfId":i64::MAX,"rarity":"LEGENDARY",
            "cardClass":"NEUTRAL","type":"MINION","classes":["MAGE","PRIEST"]});
        let bare = json!({"runeCost":{"blood":0,"frost":0,"unholy":0},"deckEligible":true,
            "cardId":"CS2_029","name":"火球术","cost":4});
        let verified_plain = json!({"runeCost":{"blood":0,"frost":0,"unholy":0},
            "deckEligible":true,"cardId":"A","name":"无限制","cost":0,"construction":{}});
        for truncated in [false, true] {
            let wire = json!({"cards":[full, bare, verified_plain],"truncated":truncated});
            let decoded = search_cards(&wire).expect("搜卡");
            assert_eq!(decoded.truncated, truncated);
            let first = &decoded.cards[0];
            let rule = first
                .construction
                .as_ref()
                .and_then(|c| c.sideboard.as_ref());
            assert_eq!(rule.map(|r| r.max_sideboard_cards), Some(3));
            assert_eq!(
                first
                    .construction
                    .as_ref()
                    .map(|c| c.copy_of_card_ids.len()),
                Some(3)
            );
            assert_eq!(first.rune_cost.blood, 2);
            assert_eq!(first.card_type.as_deref(), Some("MINION"));
            assert!(decoded.cards[1].construction.is_none());
            assert_eq!(
                decoded.cards[2].construction,
                Some(DeckConstructionCard::default())
            );
            check_tree_with(wire, search_cards);
        }
    }

    #[test]
    fn decode_reader_keeps_cards_sideboards_and_failure_envelopes() {
        let card = json!({"construction":construction_full(),"type":"MINION",
            "runeCost":{"blood":0,"frost":3,"unholy":0},"deckEligible":false,"standardLegal":true,
            "dbfId":90749,"count":2,"cardId":"ETC_080","name":"组卡","cost":5,"rarity":"LEGENDARY",
            "cardClass":"NEUTRAL","classes":["MAGE"]});
        let pending = json!({"dbfId":1,"count":1,"cardId":"","name":"","cost":0});
        let ok = json!({"ok":true,"error":null,"format":2,"heroes":[7],"cards":[card, pending],
            "sideboards":[{"card":102983,"owner":90749,"count":1}],
            "sideboardCards":[pending],"heroClass":"MAGE"});
        let decoded = decode_deck(&ok).expect("解码");
        assert_eq!(decoded.cards.as_ref().map(Vec::len), Some(2));
        assert_eq!(decoded.sideboards.as_ref().map(|s| s[0].owner), Some(90749));
        check_tree_with(ok, decode_deck);
        for failed in [
            json!({"ok":false,"error":"badData"}),
            json!({"ok":false,"error":"forbidden"}),
        ] {
            check_tree_with(failed, decode_deck);
        }
    }

    #[test]
    fn hero_and_encode_readers_keep_codes_and_error_codes() {
        check_tree_with(json!({"ok":true,"error":null,"dbfId":274}), hero_dbf);
        check_tree_with(json!({"ok":false,"error":"heroMissing"}), hero_dbf);
        check_tree_with(
            json!({"ok":true,"error":null,"code":"AAECAf0E"}),
            encode_deck,
        );
        check_tree_with(json!({"ok":false,"error":"badData"}), encode_deck);
    }
}
