//! 战绩分页、明细和逐回合复盘的完整 IPC 树读取器；存储版本、行序与旧记录的缺省字段保持不变。

use hm_contract::ipc::{MatchDetailReply, MatchPageReply, MatchPageRow, MatchReplayReply};
use hm_contract::types::{
    MatchMulliganCard, MatchMulliganViewVM, MatchPlayedCard, MatchReplayVM, MatchTimelinePlay,
    MulliganDecisionVM, ReplayBgVM, ReplayCardVM, ReplaySideVM, ReplayTurnVM,
};
use serde_json::{Error, Value};

use crate::value_de::{seq_with, Fields};

use super::enums;

pub(crate) fn match_page(v: &Value) -> Result<MatchPageReply, Error> {
    let f = Fields::of(v, "MatchPageReply")?;
    Ok(MatchPageReply {
        total: f.req("total")?,
        records: f.req_with("records", |v| seq_with(v, page_row))?,
        revision: f.req("revision")?,
        reset: f.req("reset")?,
        removed_keys: f.req("removedKeys")?,
        archived: f.opt("archived")?,
    })
}

fn page_row(v: &Value) -> Result<MatchPageRow, Error> {
    let f = Fields::of(v, "MatchPageRow")?;
    Ok(MatchPageRow {
        record_key: f.req("recordKey")?,
        ts: f.req("ts")?,
        result: f.req("result")?,
        turns: f.req("turns")?,
        duration_sec: f.req("durationSec")?,
        game_type: f.opt("gameType")?,
        my_class: f.opt("myClass")?,
        opp_class: f.opt("oppClass")?,
        opp_name: f.opt("oppName")?,
        bg_place: f.opt("bgPlace")?,
        bg_hero_name: f.opt("bgHeroName")?,
        bg_hero_base_id: f.opt("bgHeroBaseId")?,
        archived: f.opt("archived")?,
        has_note: f.req("hasNote")?,
    })
}

pub(crate) fn match_detail(v: &Value) -> Result<MatchDetailReply, Error> {
    let f = Fields::of(v, "MatchDetailReply")?;
    Ok(MatchDetailReply {
        record_key: f.req("recordKey")?,
        revision: f.req("revision")?,
        deck_name: f.opt("deckName")?,
        format_type: f.opt("formatType")?,
        coin_play: f.opt_with("coinPlay", enums::coin_play)?,
        note: f.opt("note")?,
        mulligan_view: f.opt_with("mulliganView", mulligan_view)?,
        timeline: f.opt_with("timeline", |v| seq_with(v, timeline_play))?,
        my_played: f.opt_with("myPlayed", played_cards)?,
        opp_played: f.opt_with("oppPlayed", played_cards)?,
        has_replay_source: f.req("hasReplaySource")?,
    })
}

fn mulligan_view(v: &Value) -> Result<MatchMulliganViewVM, Error> {
    let f = Fields::of(v, "MatchMulliganViewVM")?;
    Ok(MatchMulliganViewVM {
        decisions: f.req_with("decisions", |v| seq_with(v, mulligan_decision))?,
        drawn: f.req_with("drawn", |v| seq_with(v, mulligan_card))?,
        advice_agree: f.req("adviceAgree")?,
        advice_n: f.req("adviceN")?,
    })
}

fn mulligan_decision(v: &Value) -> Result<MulliganDecisionVM, Error> {
    let f = Fields::of(v, "MulliganDecisionVM")?;
    Ok(MulliganDecisionVM {
        card_id: f.req("cardId")?,
        name: f.req("name")?,
        kept: f.req("kept")?,
        advice: f.opt_with("advice", enums::mulligan_advice)?,
        agree: f.opt("agree")?,
    })
}

fn mulligan_card(v: &Value) -> Result<MatchMulliganCard, Error> {
    let f = Fields::of(v, "MatchMulliganCard")?;
    Ok(MatchMulliganCard {
        card_id: f.req("cardId")?,
        name: f.req("name")?,
        advice: f.opt_with("advice", enums::mulligan_advice)?,
    })
}

fn timeline_play(v: &Value) -> Result<MatchTimelinePlay, Error> {
    let f = Fields::of(v, "MatchTimelinePlay")?;
    Ok(MatchTimelinePlay {
        turn: f.req("turn")?,
        side: f.req_with("side", enums::match_side)?,
        card_id: f.req("cardId")?,
        name: f.req("name")?,
    })
}

fn played_cards(v: &Value) -> Result<Vec<MatchPlayedCard>, Error> {
    seq_with(v, played_card)
}

fn played_card(v: &Value) -> Result<MatchPlayedCard, Error> {
    let f = Fields::of(v, "MatchPlayedCard")?;
    Ok(MatchPlayedCard {
        card_id: f.req("cardId")?,
        name: f.req("name")?,
        count: f.req("count")?,
    })
}

pub(crate) fn match_replay(v: &Value) -> Result<MatchReplayReply, Error> {
    let f = Fields::of(v, "MatchReplayReply")?;
    Ok(MatchReplayReply {
        ok: f.req("ok")?,
        error: f.opt("error")?,
        replay: f.req_with("replay", replay)?,
    })
}

fn replay(v: &Value) -> Result<MatchReplayVM, Error> {
    let f = Fields::of(v, "MatchReplayVM")?;
    Ok(MatchReplayVM {
        bg_mode: f.req("bgMode")?,
        turns: f.req_with("turns", |v| seq_with(v, replay_turn))?,
        game_type: f.opt("gameType")?,
        result: f.opt("result")?,
        bg_place: f.opt("bgPlace")?,
        truncated: f.opt("truncated")?,
        turns_capped: f.opt("turnsCapped")?,
        lines: f.req("lines")?,
        report: f.req("report")?,
    })
}

fn replay_turn(v: &Value) -> Result<ReplayTurnVM, Error> {
    let f = Fields::of(v, "ReplayTurnVM")?;
    Ok(ReplayTurnVM {
        turn: f.req("turn")?,
        round: f.req("round")?,
        side: f.req_with("side", enums::match_side)?,
        me: f.req_with("me", replay_side)?,
        opp: f.req_with("opp", replay_side)?,
        bg: f.opt_with("bg", replay_bg)?,
    })
}

fn replay_side(v: &Value) -> Result<ReplaySideVM, Error> {
    let f = Fields::of(v, "ReplaySideVM")?;
    Ok(ReplaySideVM {
        hero_hp: f.opt("heroHp")?,
        hero_armor: f.opt("heroArmor")?,
        hand: f.req("hand")?,
        deck: f.req("deck")?,
        mana_max: f.opt("manaMax")?,
        board: f.req_with("board", replay_cards)?,
        played: f.req_with("played", replay_cards)?,
    })
}

fn replay_bg(v: &Value) -> Result<ReplayBgVM, Error> {
    let f = Fields::of(v, "ReplayBgVM")?;
    Ok(ReplayBgVM {
        health: f.opt("health")?,
        armor: f.opt("armor")?,
        tech_level: f.opt("techLevel")?,
        place: f.opt("place")?,
        board: f.req_with("board", replay_cards)?,
        opponent: f.opt("opponent")?,
    })
}

fn replay_cards(v: &Value) -> Result<Vec<ReplayCardVM>, Error> {
    seq_with(v, replay_card)
}

fn replay_card(v: &Value) -> Result<ReplayCardVM, Error> {
    let f = Fields::of(v, "ReplayCardVM")?;
    Ok(ReplayCardVM {
        card_id: f.req("cardId")?,
        name: f.req("name")?,
        atk: f.opt("atk")?,
        health: f.opt("health")?,
    })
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
