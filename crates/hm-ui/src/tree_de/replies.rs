//! 大型 IPC 对象直接读字段，避免为已有 Value 树再生成一套多字段 Visitor。

use crate::app::MainArenaRun;
use hm_contract::ipc::{ArenaRefCard, ArenaRunSideboardRow};
use hm_contract::types::SavedDeck;
use serde_json::{Error, Value};

use crate::value_de::{seq_with, struct_readers};

use super::enums;

pub(crate) fn saved_decks(v: &Value) -> Result<Vec<hm_contract::types::SavedDeck>, Error> {
    seq_with(v, saved_deck)
}

struct_readers! {
    pub(super) fn saved_deck -> SavedDeck {
        req id,
        req name,
        req code,
        opt klass,
        req tags,
        req notes,
        req created_at,
        req updated_at,
    }
}

pub(crate) fn arena_runs(v: &Value) -> Result<Vec<MainArenaRun>, Error> {
    seq_with(v, arena_run)
}

crate::slim_schema::slim_schema!(MainArenaRun, reader [pub(crate) fn arena_run -> MainArenaRun]);

struct_readers! {

    fn arena_ref_card -> ArenaRefCard {
        req card_id,
        req name,
        req cost,
        req klass,
        req wr,
        req wr_tone: enums::wr_tone,
        opt pick_rate,
        req wr_kind,
        req n,
        opt deck_n,
        opt drawn_n,
        req offered_n,
        req wr_lower_bound,
    }

    fn arena_sideboard -> ArenaRunSideboardRow {
        req owner_card_id,
        req owner_name,
        req card_id,
        req name,
        req cost,
        req count,
        opt merge_copies,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::value_de::parity::check_tree_with;
    use serde_json::json;

    #[test]
    fn arena_readers_preserve_reference_samples_and_sideboard_merge_metadata() {
        let reference = json!({"cardId":"A","name":"参考牌","cost":2.5,"klass":"MAGE",
            "wr":57.125,"wrTone":"wr-high","pickRate":0.125,"wrKind":"drawn",
            "n":1234.5,"deckN":1000.0,"drawnN":1234.5,"offeredN":2000.25,
            "wrLowerBound":56.0625});
        let sideboard = json!({"ownerCardId":"OWNER","ownerName":"Owner","cardId":"B",
            "name":"备牌","cost":3,"count":2,"mergeCopies":3});
        let wire = json!({"id":"run","startTs":42,"picks":[],"wins":3,"losses":1,
            "refCards":[reference],"sideboards":[sideboard],
            "curve":[0,0,0,0,0,0,0,0],"displayCount":0});
        let decoded = arena_run(&wire).expect("参考榜与备牌");
        assert_eq!(decoded.ref_cards.as_ref().unwrap()[0].n, 1234.5);
        assert_eq!(
            decoded.ref_cards.as_ref().unwrap()[0].wr_lower_bound,
            56.0625
        );
        assert_eq!(
            decoded.sideboards.as_ref().unwrap()[0].merge_copies,
            Some(3)
        );
        check_tree_with(wire.clone(), arena_run);
        check_tree_with(json!([wire]), arena_runs);
    }
}
