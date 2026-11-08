//! 战绩分页、明细和逐回合复盘的完整 IPC 树读取器；存储版本、行序与旧记录的缺省字段保持不变。

use hm_contract::ipc::{MatchDetailReply, MatchPageReply, MatchPageRow, MatchReplayReply};
use hm_contract::types::{
    MatchMulliganCard, MatchMulliganViewVM, MatchPlayedCard, MatchReplayVM, MatchTimelinePlay,
    MulliganDecisionVM, ReplayBgVM, ReplayCardVM, ReplaySideVM, ReplayTurnVM,
};
use serde_json::{Error, Value};

use crate::value_de::{seq_with, struct_readers};

use super::enums;

struct_readers! {
    pub(crate) fn match_page -> MatchPageReply {
        req total,
        req records: |v| seq_with(v, page_row),
        req revision,
        req reset,
        req removed_keys,
        opt archived,
    }

    fn page_row -> MatchPageRow {
        req record_key,
        req ts,
        req result,
        req turns,
        req duration_sec,
        opt game_type,
        opt my_class,
        opt opp_class,
        opt opp_name,
        opt bg_place,
        opt bg_hero_name,
        opt bg_hero_base_id,
        opt archived,
        req has_note,
    }

    pub(crate) fn match_detail -> MatchDetailReply {
        req record_key,
        req revision,
        opt deck_name,
        opt format_type,
        opt coin_play: enums::coin_play,
        opt note,
        opt mulligan_view: mulligan_view,
        opt timeline: |v| seq_with(v, timeline_play),
        opt my_played: played_cards,
        opt opp_played: played_cards,
        req has_replay_source,
    }

    fn mulligan_view -> MatchMulliganViewVM {
        req decisions: |v| seq_with(v, mulligan_decision),
        req drawn: |v| seq_with(v, mulligan_card),
        req advice_agree,
        req advice_n,
    }

    fn mulligan_decision -> MulliganDecisionVM {
        req card_id,
        req name,
        req kept,
        opt advice: enums::mulligan_advice,
        opt agree,
    }

    fn mulligan_card -> MatchMulliganCard {
        req card_id,
        req name,
        opt advice: enums::mulligan_advice,
    }

    fn timeline_play -> MatchTimelinePlay {
        req turn,
        req side: enums::match_side,
        req card_id,
        req name,
    }
}

fn played_cards(v: &Value) -> Result<Vec<MatchPlayedCard>, Error> {
    seq_with(v, played_card)
}

struct_readers! {
    fn played_card -> MatchPlayedCard {
        req card_id,
        req name,
        req count,
    }

    pub(crate) fn match_replay -> MatchReplayReply {
        req ok,
        opt error,
        req replay: replay,
    }

    fn replay -> MatchReplayVM {
        req bg_mode,
        req turns: |v| seq_with(v, replay_turn),
        opt game_type,
        opt result,
        opt bg_place,
        opt truncated,
        opt turns_capped,
        req lines,
        req report,
    }

    fn replay_turn -> ReplayTurnVM {
        req turn,
        req round,
        req side: enums::match_side,
        req me: replay_side,
        req opp: replay_side,
        opt bg: replay_bg,
    }

    fn replay_side -> ReplaySideVM {
        opt hero_hp,
        opt hero_armor,
        req hand,
        req deck,
        opt mana_max,
        req board: replay_cards,
        req played: replay_cards,
    }

    fn replay_bg -> ReplayBgVM {
        opt health,
        opt armor,
        opt tech_level,
        opt place,
        req board: replay_cards,
        opt opponent,
    }
}

fn replay_cards(v: &Value) -> Result<Vec<ReplayCardVM>, Error> {
    seq_with(v, replay_card)
}

struct_readers! {
    fn replay_card -> ReplayCardVM {
        req card_id,
        req name,
        opt atk,
        opt health,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::value_de::parity::check_tree_with;
    use hm_contract::ipc::IpcReply;
    use serde_json::json;

    #[test]
    fn page_reader_preserves_revision_reset_removed_keys_and_row_identity() {
        let wire = json!({"total":12,"revision":u64::MAX,"reset":true,
            "removedKeys":["old/~","same"],"archived":i64::MAX,
            "records":[{"recordKey":"same","ts":i64::MIN,"result":"TIED","turns":15,
                "durationSec":i64::MAX,"gameType":"GT_BATTLEGROUNDS","myClass":"MAGE",
                "oppClass":"DRUID","oppName":"对手#1234","bgPlace":2,"bgHeroName":"英雄",
                "bgHeroBaseId":"HERO/~","archived":true,"hasNote":true},
                {"recordKey":"next","ts":17,"result":"WON","turns":3,"durationSec":50,"hasNote":false}]});
        let decoded = match_page(&wire).unwrap();
        assert_eq!(decoded.revision, u64::MAX);
        assert_eq!(decoded.records[0].ts, i64::MIN);
        assert_eq!(decoded.records[0].opp_name.as_deref(), Some("对手#1234"));
        assert_eq!(decoded.records[1].record_key, "next");
        assert_eq!(decoded.records[1].archived, None);
        assert_eq!(decoded.removed_keys, ["old/~", "same"]);
        assert_eq!(
            crate::bridge::ipc_reply_from_tree_with(&wire, match_page),
            Ok(IpcReply::Data(decoded))
        );
        check_tree_with(wire, match_page);
    }

    #[test]
    fn detail_reader_keeps_note_mulligan_choices_and_ordered_plays() {
        for coin in ["coin", "play"] {
            let wire = json!({"recordKey":"match/~","revision":u64::MAX,"deckName":"牌组",
                "formatType":"wild","coinPlay":coin,"note":"第一行\n第二行","hasReplaySource":true,
                "mulliganView":{"decisions":[
                    {"cardId":"A","name":"同名","kept":true,"advice":"keep","agree":true},
                    {"cardId":"A","name":"同名","kept":false,"advice":"swap","agree":true},
                    {"cardId":"B","name":"中性","kept":true,"advice":"mid"},
                    {"cardId":"C","name":"无建议","kept":false}],
                    "drawn":[{"cardId":"D","name":"换入","advice":"keep"},{"cardId":"E","name":"换入二"}],
                    "adviceAgree":2,"adviceN":3},
                "timeline":[{"turn":1,"side":"me","cardId":"A","name":"我方"},
                    {"turn":2,"side":"opp","cardId":"B","name":"对手"}],
                "myPlayed":[{"cardId":"A","name":"我方","count":i64::MAX}],
                "oppPlayed":[{"cardId":"B","name":"对手","count":2}]});
            let decoded = match_detail(&wire).unwrap();
            assert_eq!(decoded.revision, u64::MAX);
            assert_eq!(decoded.note.as_deref(), Some("第一行\n第二行"));
            let mulligan = decoded.mulligan_view.as_ref().unwrap();
            assert!(mulligan.decisions[0].kept);
            assert!(!mulligan.decisions[1].kept);
            assert_eq!(mulligan.drawn[1].card_id, "E");
            assert_eq!(decoded.timeline.as_ref().unwrap()[1].card_id, "B");
            assert_eq!(decoded.my_played.as_ref().unwrap()[0].count, i64::MAX);
            assert_eq!(
                crate::bridge::ipc_reply_from_tree_with(&wire, match_detail),
                Ok(IpcReply::Data(decoded))
            );
            check_tree_with(wire, match_detail);
        }
    }

    #[test]
    fn replay_reader_keeps_both_sides_bg_snapshots_and_truncation_flags() {
        for bg_mode in [false, true] {
            let cards = json!([{"cardId":"A","name":"随从","atk":i64::MAX,"health":i64::MIN},
                {"cardId":"B","name":"未知属性"}]);
            let me = json!({"heroHp":0,"heroArmor":8,"hand":2,"deck":10,"manaMax":7,
                "board":cards,"played":[{"cardId":"C","name":"打出"}]});
            let opp = json!({"heroHp":17,"heroArmor":0,"hand":4,"deck":11,"board":[],"played":[]});
            let bg = if bg_mode {
                json!({"health":27,"armor":5,"techLevel":6,"place":2,"board":cards,"opponent":"对手英雄"})
            } else {
                Value::Null
            };
            let wire = json!({"ok":true,"error":null,"replay":{"bgMode":bg_mode,
                "gameType":"test-mode","result":"WON","bgPlace":2,"truncated":true,"turnsCapped":true,
                "lines":i64::MAX,"report":["第一回合","第二回合"],"turns":[
                    {"turn":1,"round":1,"side":"me","me":me,"opp":opp,"bg":bg},
                    {"turn":2,"round":1,"side":"opp","me":me,"opp":opp}]}});
            let decoded = match_replay(&wire).unwrap();
            let vm = &decoded.replay;
            assert_eq!(vm.turns[0].me.board[0].health, Some(i64::MIN));
            assert_eq!(vm.turns[0].me.board[1].atk, None);
            assert_eq!(vm.turns[0].opp.hero_hp, Some(17));
            assert_eq!(vm.turns[0].bg.is_some(), bg_mode);
            assert!(vm.turns[1].bg.is_none());
            assert_eq!(vm.report, ["第一回合", "第二回合"]);
            assert_eq!((vm.truncated, vm.turns_capped), (Some(true), Some(true)));
            assert_eq!(
                crate::bridge::ipc_reply_from_tree_with(&wire, match_replay),
                Ok(IpcReply::Data(decoded))
            );
            check_tree_with(wire, match_replay);
        }
    }
}
