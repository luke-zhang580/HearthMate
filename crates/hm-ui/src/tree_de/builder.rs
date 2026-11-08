//! 组卡器回包（搜卡、解码卡组、编码卡组、英雄 dbfId）的树读取器；构筑事实、符文与备牌区原样保留。

use hm_contract::ipc::{
    DeckConstructionCard, DeckSideboardCard, DecodeDeckReply, DecodedDeckCard, EncodeDeckReply,
    HeroDbfReply, SearchCardRow, SearchCardsReply, SideboardRule,
};
use serde_json::{Error, Value};

use crate::value_de::{seq_with, struct_readers};

use super::deck_cache::deck_runes;

struct_readers! {
    pub(crate) fn search_cards -> SearchCardsReply {
        req cards: |v| seq_with(v, search_row),
        req truncated,
    }

    fn search_row -> SearchCardRow {
        opt construction: construction,
        req rune_cost: deck_runes,
        req deck_eligible,
        opt standard_legal,
        req card_id,
        req name,
        req cost,
        opt dbf_id,
        opt rarity,
        opt card_class,
        opt card_type as "type",
        opt classes,
    }

    fn construction -> DeckConstructionCard {
        opt copy_of_card_ids,
        opt banned_from_sideboard,
        opt primary_beast,
        opt sideboard: sideboard_rule,
    }

    fn sideboard_rule -> SideboardRule {
        req max_sideboard_cards,
        opt sideboard_subset,
        req sideboard_ignores_class,
        req sideboard_cards_count_as_max,
    }

    pub(crate) fn decode_deck -> DecodeDeckReply {
        req ok,
        opt error,
        opt format,
        opt heroes,
        opt cards: decoded_cards,
        opt sideboards: |v| seq_with(v, sideboard_card),
        opt sideboard_cards: decoded_cards,
        opt hero_class,
    }
}

fn decoded_cards(v: &Value) -> Result<Vec<DecodedDeckCard>, Error> {
    seq_with(v, decoded_card)
}

struct_readers! {
    fn decoded_card -> DecodedDeckCard {
        opt construction: construction,
        opt card_type as "type",
        opt rune_cost: deck_runes,
        opt deck_eligible,
        opt standard_legal,
        req dbf_id,
        req count,
        req card_id,
        req name,
        req cost,
        opt rarity,
        opt card_class,
        opt classes,
    }

    fn sideboard_card -> DeckSideboardCard {
        req card,
        req owner,
        req count,
    }

    pub(crate) fn hero_dbf -> HeroDbfReply {
        req ok,
        opt error,
        opt dbf_id,
    }

    pub(crate) fn encode_deck -> EncodeDeckReply {
        req ok,
        opt error,
        opt code,
    }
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
