//! 卡组统计与分析只解码页面消费的投影，缓存不再复制宿主原始聚合数据。

use crate::app::{MainDeckAnalysis, MainDeckStats, MainDeckStatsBatchReply};
use crate::value_de::{seq_with, Fields};
use hm_contract::types::{DeckAnalysisRarity, DeckAnalysisTypes, DeckRunes};
use serde_json::{Error, Value};

use super::enums;

pub(crate) fn deck_stats_batch(v: &Value) -> Result<MainDeckStatsBatchReply, Error> {
    let f = Fields::of(v, "MainDeckStatsBatchReply")?;
    Ok(MainDeckStatsBatchReply {
        ok: f.req("ok")?,
        stats: f.req_with("stats", |v| seq_with(v, deck_stats))?,
    })
}

fn deck_stats(v: &Value) -> Result<MainDeckStats, Error> {
    let f = Fields::of(v, "MainDeckStats")?;
    Ok(MainDeckStats {
        active_limit: f.req("activeLimit")?,
        w: f.req("w")?,
        l: f.req("l")?,
        total: f.req("total")?,
        rate: f.req("rate")?,
        by_name_count: f.req("byNameCount")?,
        by_opp_rows: f.opt_with("byOppRows", super::match_summary::wl_rows)?,
        rate_tone: f.opt_with("rateTone", enums::wr_tone)?,
        low_sample: f.opt("lowSample")?,
    })
}

pub(crate) fn deck_analysis(v: &Value) -> Result<Option<MainDeckAnalysis>, Error> {
    if v.is_null() {
        return Ok(None);
    }
    let f = Fields::of(v, "MainDeckAnalysis")?;
    Ok(Some(MainDeckAnalysis {
        curve: f.req("curve")?,
        types: f.req_with("types", analysis_types)?,
        rarity: f.req_with("rarity", analysis_rarity)?,
        dust: f.req("dust")?,
        runes: f.req_with("runes", deck_runes)?,
        unknown_cards: f.opt("unknownCards")?,
    }))
}

fn analysis_types(v: &Value) -> Result<DeckAnalysisTypes, Error> {
    let f = Fields::of(v, "DeckAnalysisTypes")?;
    Ok(DeckAnalysisTypes {
        minion: f.req("minion")?,
        spell: f.req("spell")?,
        weapon: f.req("weapon")?,
        location: f.req("location")?,
    })
}

fn analysis_rarity(v: &Value) -> Result<DeckAnalysisRarity, Error> {
    let f = Fields::of(v, "DeckAnalysisRarity")?;
    Ok(DeckAnalysisRarity {
        common: f.req("common")?,
        rare: f.req("rare")?,
        epic: f.req("epic")?,
        legendary: f.req("legendary")?,
    })
}

pub(super) fn deck_runes(v: &Value) -> Result<DeckRunes, Error> {
    let f = Fields::of(v, "DeckRunes")?;
    Ok(DeckRunes {
        blood: f.req("blood")?,
        frost: f.req("frost")?,
        unholy: f.req("unholy")?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::value_de::{parity::check_tree_with, ObjDe};
    use serde::{de::DeserializeOwned, Serialize};
    use serde_json::json;

    // 保留字段与宿主契约同名同型；缺失/错误类型同样拒收。只允许已列出的原始字段不进入投影。
    fn check_projection<Raw, Slim>(
        wire: Value,
        decode: fn(&Value) -> Result<Slim, Error>,
        project: fn(Raw) -> Slim,
        dropped: &[&str],
    ) where
        Raw: DeserializeOwned,
        Slim: DeserializeOwned + Serialize + PartialEq + std::fmt::Debug,
    {
        let expected = project(Raw::deserialize(ObjDe(&wire)).expect("契约样例"));
        assert_eq!(decode(&wire).expect("投影"), expected);
        let kept = serde_json::to_value(&expected).expect("投影字段");
        let mut omitted: Vec<&str> = wire
            .as_object()
            .expect("对象")
            .keys()
            .map(String::as_str)
            .filter(|k| kept.get(k).is_none())
            .collect();
        omitted.sort_unstable();
        assert_eq!(omitted, dropped);
        check_tree_with(wire.clone(), decode);
        for key in kept.as_object().expect("投影对象").keys() {
            let mut missing = wire.clone();
            missing.as_object_mut().expect("对象").remove(key);
            assert_eq!(
                decode(&missing).map_err(|_| ()),
                Raw::deserialize(ObjDe(&missing))
                    .map(project)
                    .map_err(|_| ()),
                "删 {key}"
            );
            for wrong in [json!(null), json!(true), json!("bad"), json!([]), json!({})] {
                let mut changed = wire.clone();
                changed[key] = wrong;
                assert_eq!(
                    decode(&changed).map_err(|_| ()),
                    Raw::deserialize(ObjDe(&changed))
                        .map(project)
                        .map_err(|_| ()),
                    "改 {key}"
                );
            }
        }
        for key in dropped {
            let mut ignored = wire.clone();
            ignored[*key] = json!({"future":[null,true]});
            assert_eq!(decode(&ignored).expect("未读字段忽略"), expected);
        }
    }

    #[test]
    fn stats_projection_keeps_scope_limit_samples_and_all_display_rows() {
        let wire = json!({"scope":"active","activeLimit":2000,"listKey":"fingerprint",
            "w":7,"l":2,"tied":1,"total":10,"rate":78,"byNameCount":3,
            "byOpp":{"MAGE":{"w":7,"l":2,"tied":1,"total":10}},
            "byOppRows":[{"key":"MAGE","w":7,"l":2,"tied":1,"total":10,
                "rate":78,"rateTone":"wr-high","lowSample":true}],
            "rateTone":"wr-high","lowSample":true});
        check_projection::<hm_contract::ipc::DeckStats, MainDeckStats>(
            wire.clone(),
            deck_stats,
            MainDeckStats::from,
            &["byOpp", "listKey", "scope", "tied"],
        );
        check_tree_with(
            json!({"ok":true,"stats":[wire.clone(),wire]}),
            deck_stats_batch,
        );
    }

    #[test]
    fn analysis_projection_keeps_combined_curve_types_rarity_runes_and_unknowns() {
        let wire = json!({"curve":[1,2,3,4,5,6,7,8],
            "types":{"minion":20,"spell":10,"weapon":1,"location":2},
            "rarity":{"common":12,"rare":10,"epic":7,"legendary":4},
            "dust":1234,"runes":{"blood":1,"frost":2,"unholy":0},"unknownCards":2,
            "sideboard":{"cards":3,"curve":[1,1,1],"dust":300}});
        check_projection(
            wire,
            deck_analysis,
            |a: Option<hm_contract::types::DeckAnalysis>| a.map(MainDeckAnalysis::from),
            &["sideboard"],
        );
        assert_eq!(deck_analysis(&Value::Null).expect("无分析"), None);
    }
}
