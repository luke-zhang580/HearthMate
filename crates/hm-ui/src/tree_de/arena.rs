//! 主窗竞技场的赛季、重抽与职业榜树读取器；普通 / 地下统计和重抽轮次身份完整保留。

use hm_contract::types::{
    ArenaRedraftCardVM, ArenaRedraftVM, ArenaSeasonModeVM, ArenaSeasonVM, CloudArenaClassRow,
    CloudArenaClassesVM,
};
use serde_json::{Error, Value};

use crate::app::MainCloud;
use crate::value_de::{seq_with, Fields};

use super::enums;

pub(super) fn season(v: &Value) -> Result<ArenaSeasonVM, Error> {
    let f = Fields::of(v, "ArenaSeasonVM")?;
    Ok(ArenaSeasonVM {
        games: f.req("games")?,
        wins: f.req("wins")?,
        losses: f.req("losses")?,
        avg_wins: f.opt("avgWins")?,
        avg_score: f.opt("avgScore")?,
        high_wins: f.req("highWins")?,
        start_ts: f.req("startTs")?,
        normal: f.opt_with("normal", season_mode)?,
        underground: f.opt_with("underground", season_mode)?,
    })
}

fn season_mode(v: &Value) -> Result<ArenaSeasonModeVM, Error> {
    let f = Fields::of(v, "ArenaSeasonModeVM")?;
    Ok(ArenaSeasonModeVM {
        games: f.req("games")?,
        wins: f.req("wins")?,
        losses: f.req("losses")?,
        avg_wins: f.opt("avgWins")?,
        high_wins: f.req("highWins")?,
    })
}

pub(super) fn redraft(v: &Value) -> Result<ArenaRedraftVM, Error> {
    let f = Fields::of(v, "ArenaRedraftVM")?;
    Ok(ArenaRedraftVM {
        run_id: f.req("runId")?,
        cards: f.req_with("cards", |v| seq_with(v, redraft_card))?,
        replace_n: f.req("replaceN")?,
        stats_mode: f.opt_with("statsMode", enums::arena_stats_mode)?,
        stats_context: f.opt_with("statsContext", enums::arena_stat_context)?,
    })
}

fn redraft_card(v: &Value) -> Result<ArenaRedraftCardVM, Error> {
    let f = Fields::of(v, "ArenaRedraftCardVM")?;
    Ok(ArenaRedraftCardVM {
        card_id: f.req("cardId")?,
        name: f.req("name")?,
        cost: f.req("cost")?,
        count: f.req("count")?,
        score: f.opt("score")?,
        wr: f.opt("wr")?,
        wr_kind: f.opt_with("wrKind", enums::arena_wr_kind)?,
        n: f.opt("n")?,
        deck_impact: f.opt("deckImpact")?,
        low_data: f.opt("lowData")?,
        replace_count: f.opt("replaceCount")?,
    })
}

pub(super) fn cloud(v: &Value) -> Result<MainCloud, Error> {
    let f = Fields::of(v, "MainCloud")?;
    Ok(MainCloud {
        degraded: f.opt("degraded")?,
        arena_classes: f.opt_with("arenaClasses", class_ladders)?,
    })
}

fn class_ladders(v: &Value) -> Result<CloudArenaClassesVM, Error> {
    let f = Fields::of(v, "CloudArenaClassesVM")?;
    Ok(CloudArenaClassesVM {
        underground: f.opt_with("underground", class_rows)?,
        normal: f.opt_with("normal", class_rows)?,
    })
}

fn class_rows(v: &Value) -> Result<Vec<CloudArenaClassRow>, Error> {
    seq_with(v, class_row)
}

fn class_row(v: &Value) -> Result<CloudArenaClassRow, Error> {
    let f = Fields::of(v, "CloudArenaClassRow")?;
    Ok(CloudArenaClassRow {
        player_class: f.req("playerClass")?,
        games: f.req("games")?,
        wins: f.req("wins")?,
        wr: f.req("wr")?,
        wr_tone: f.opt_with("wrTone", enums::wr_tone)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::value_de::parity::{check_tree_with, sample};
    use serde_json::json;

    #[test]
    fn season_and_ladder_readers_preserve_separate_modes_and_degradation() {
        let season_wire = json!({"games":17,"wins":50,"losses":20,"avgWins":3.125,
            "avgScore":-0.0,"highWins":2,"startTs":i64::MAX,
            "normal":{"games":11,"wins":25,"losses":15,"avgWins":2.25,"highWins":1},
            "underground":{"games":6,"wins":25,"losses":5,"avgWins":4.125,"highWins":1}});
        let cloud_wire = json!({"degraded":true,"arenaClasses":{
            "normal":[{"playerClass":"mage","games":i64::MAX,"wins":0,"wr":-0.0,"wrTone":"wr-low"}],
            "underground":[{"playerClass":"warrior","games":7,"wins":4,"wr":57.125,"wrTone":"wr-high"},
                {"playerClass":"mage","games":2,"wins":1,"wr":50.0,"wrTone":"wr-mid"}]}});
        let season_value = season(&season_wire).unwrap();
        let cloud_value = cloud(&cloud_wire).unwrap();
        assert_eq!(
            season_value.avg_score.unwrap().to_bits(),
            (-0.0_f64).to_bits()
        );
        assert_eq!(season_value.normal.as_ref().unwrap().games, 11);
        assert_eq!(season_value.underground.as_ref().unwrap().games, 6);
        let ladders = cloud_value.arena_classes.as_ref().unwrap();
        let normal = ladders.normal.as_ref().unwrap();
        assert_eq!(normal[0].games, i64::MAX);
        assert_eq!(normal[0].wr.to_bits(), (-0.0_f64).to_bits());
        assert_eq!(
            ladders.underground.as_ref().unwrap()[0].player_class,
            "warrior"
        );
        let mut frame = sample();
        frame["hs"]["arenaSeason"] = season_wire.clone();
        frame["cloud"] = cloud_wire.clone();
        let decoded = super::super::main_state(&frame).unwrap();
        assert_eq!(decoded.hs.arena_season, Some(season_value));
        assert_eq!(decoded.cloud, Some(cloud_value));
        check_tree_with(season_wire, season);
        check_tree_with(cloud_wire, cloud);
    }

    #[test]
    fn redraft_reader_preserves_identity_order_samples_and_replacement_advice() {
        for mode in ["normal", "underground"] {
            for context in [
                "global",
                "deathknight",
                "demonhunter",
                "druid",
                "hunter",
                "mage",
                "paladin",
                "priest",
                "rogue",
                "shaman",
                "warlock",
                "warrior",
            ] {
                let wire = json!({"runId":"轮次/~","replaceN":5,"statsMode":mode,"statsContext":context,
                    "cards":[{"cardId":"A","name":"替换建议","cost":2,"count":2,"score":43.125,
                        "wr":44.5,"wrKind":"deck","n":i64::MAX,"deckImpact":-2.75,
                        "lowData":false,"replaceCount":1},
                        {"cardId":"B","name":"低样本","cost":0,"count":1,"wr":60.25,"wrKind":"drawn",
                            "n":1,"lowData":true},
                        {"cardId":"C","name":"无数据","cost":i64::MAX,"count":1}]});
                let value = redraft(&wire).unwrap();
                assert_eq!(value.run_id, "轮次/~");
                assert_eq!(value.cards[0].replace_count, Some(1));
                assert_eq!(value.cards[0].n, Some(i64::MAX));
                assert_eq!(value.cards[1].replace_count, None);
                assert_eq!(value.cards[2].score, None);
                let mut frame = sample();
                frame["hs"]["arenaRedraft"] = wire.clone();
                assert_eq!(
                    super::super::main_state(&frame).unwrap().hs.arena_redraft,
                    Some(value)
                );
                check_tree_with(wire, redraft);
            }
        }
    }
}
