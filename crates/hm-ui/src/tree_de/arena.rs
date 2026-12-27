//! 主窗竞技场的赛季、重抽与职业榜树读取器；普通 / 地下统计和重抽轮次身份完整保留。

use hm_contract::types::{
    ArenaRedraftCardVM, ArenaRedraftVM, ArenaSeasonModeVM, ArenaSeasonVM, CloudArenaClassRow,
    CloudArenaClassesVM,
};
use serde_json::{Error, Value};

use crate::app::MainCloud;
use crate::value_de::{seq_with, struct_readers};

use super::enums;

struct_readers! {
    pub(super) fn season -> ArenaSeasonVM {
        req start_ts,

        opt normal: season_mode,
        opt underground: season_mode,
    }

    fn season_mode -> ArenaSeasonModeVM {
        req games,
        req wins,
        req losses,
        opt avg_wins,
        req high_wins,
    }

    pub(super) fn redraft -> ArenaRedraftVM {
        req run_id,
        req cards: |v| seq_with(v, redraft_card),
        req replace_n,
        opt stats_mode: enums::arena_stats_mode,
        opt stats_context: enums::arena_stat_context,
    }

    fn redraft_card -> ArenaRedraftCardVM {
        req card_id,
        req name,
        req cost,
        req count,
        opt score,
        opt wr,
        opt wr_kind: enums::arena_wr_kind,
        opt n,
        opt deck_impact,
        opt low_data,
        opt replace_count,
        opt rarity,
        opt wr_tone: enums::wr_tone,
        opt unredraftable,
    }

}

crate::slim_schema::slim_schema!(MainCloud, reader [pub(super) fn cloud -> MainCloud]);

struct_readers! {

    fn class_ladders -> CloudArenaClassesVM {
        opt underground: class_rows,
        opt normal: class_rows,
    }
}

fn class_rows(v: &Value) -> Result<Vec<CloudArenaClassRow>, Error> {
    seq_with(v, class_row)
}

struct_readers! {
    fn class_row -> CloudArenaClassRow {
        req player_class,
        req games,
        req wins,
        req wr,
        req wr_tone: enums::wr_tone,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::value_de::parity::{check_tree_with, sample};
    use serde_json::json;

    #[test]
    fn season_and_ladder_readers_preserve_separate_modes_and_degradation() {
        let season_wire = json!({"startTs":i64::MAX,
            "normal":{"games":11,"wins":25,"losses":15,"avgWins":-0.0,"highWins":1},
            "underground":{"games":6,"wins":25,"losses":5,"avgWins":4.125,"highWins":1}});
        let cloud_wire = json!({"degraded":true,"arenaClasses":{
            "normal":[{"playerClass":"mage","games":i64::MAX,"wins":0,"wr":-0.0,"wrTone":"wr-low"}],
            "underground":[{"playerClass":"warrior","games":7,"wins":4,"wr":57.125,"wrTone":"wr-high"},
                {"playerClass":"mage","games":2,"wins":1,"wr":50.0,"wrTone":"wr-mid"}]}});
        let season_value = season(&season_wire).unwrap();
        let cloud_value = cloud(&cloud_wire).unwrap();
        let normal_season = season_value.normal.as_ref().unwrap();
        assert_eq!(normal_season.games, 11);
        assert_eq!(
            normal_season.avg_wins.unwrap().to_bits(),
            (-0.0_f64).to_bits()
        );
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
