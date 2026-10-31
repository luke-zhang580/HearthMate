//! 环境卡组与关于信息的完整树读取器；只替换回包解码，开关、来源说明和加载策略由既有页面控制。

use hm_contract::ipc::{AboutInfo, MetaDecksReply};
use hm_contract::types::{MetaDeckVM, MetaDecksVM};
use serde_json::{Error, Value};

use crate::value_de::{seq_with, Fields};

pub(crate) fn meta_decks(v: &Value) -> Result<MetaDecksReply, Error> {
    let f = Fields::of(v, "MetaDecksReply")?;
    Ok(MetaDecksReply {
        ok: f.req("ok")?,
        error: f.opt("error")?,
        data: f.req_with("data", meta_data)?,
    })
}

fn meta_data(v: &Value) -> Result<MetaDecksVM, Error> {
    let f = Fields::of(v, "MetaDecksVM")?;
    Ok(MetaDecksVM {
        decks: f.req_with("decks", |v| seq_with(v, meta_deck))?,
        format: f.req("format")?,
        rank: f.req("rank")?,
        time: f.req("time")?,
        updated_at: f.opt("updatedAt")?,
        fetched_at: f.req("fetchedAt")?,
        stale: f.req("stale")?,
        source: f.req("source")?,
    })
}

fn meta_deck(v: &Value) -> Result<MetaDeckVM, Error> {
    let f = Fields::of(v, "MetaDeckVM")?;
    Ok(MetaDeckVM {
        deck_code: f.req("deckCode")?,
        klass: f.req("klass")?,
        archetype_id: f.req("archetypeId")?,
        archetype_name: f.req("archetypeName")?,
        winrate: f.req("winrate")?,
        games: f.req("games")?,
    })
}

pub(crate) fn about_info(v: &Value) -> Result<AboutInfo, Error> {
    let f = Fields::of(v, "AboutInfo")?;
    Ok(AboutInfo {
        version: f.req("version")?,
        commit: f.req("commit")?,
        build_date: f.req("buildDate")?,
        data_dir: f.req("dataDir")?,
        logs_dir: f.req("logsDir")?,
        licenses_dir: f.req("licensesDir")?,
        update_repo: f.req("updateRepo")?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::value_de::parity::check_tree_with;
    use hm_contract::ipc::IpcReply;
    use serde_json::json;

    #[test]
    fn meta_reader_keeps_source_slice_staleness_and_numeric_precision() {
        for format in ["standard", "wild"] {
            let wire = json!({"ok":true,"error":null,"data":{"format":format,
                "rank":"legend","time":"current","updatedAt":i64::MIN,"fetchedAt":i64::MAX,
                "stale":true,"source":"firestone","decks":[
                    {"deckCode":"AAE=","klass":"MAGE","archetypeId":i64::MAX,
                        "archetypeName":"原型","winrate":53.125,"games":i64::MAX},
                    {"deckCode":"AAI=","klass":"WARRIOR","archetypeId":0,
                        "archetypeName":"","winrate":-0.0,"games":0}]}});
            let decoded = meta_decks(&wire).unwrap();
            assert_eq!(decoded.data.source, "firestone");
            assert_eq!(decoded.data.updated_at, Some(i64::MIN));
            assert_eq!(decoded.data.decks[0].archetype_id, i64::MAX);
            assert_eq!(
                decoded.data.decks[1].winrate.to_bits(),
                (-0.0_f64).to_bits()
            );
            assert_eq!(
                crate::bridge::ipc_reply_from_tree_with(&wire, meta_decks),
                Ok(IpcReply::Data(decoded))
            );
            check_tree_with(wire, meta_decks);
        }
    }

    #[test]
    fn about_reader_preserves_build_identity_paths_and_empty_update_source() {
        let wire = json!({"version":"1.2.3","commit":"deadbeef","buildDate":"2026-10-26",
            "dataDir":"D:\\数据\\用户","logsDir":"C:\\Logs\\今天",
            "licensesDir":"","updateRepo":""});
        let decoded = about_info(&wire).unwrap();
        assert_eq!(decoded.data_dir, "D:\\数据\\用户");
        assert!(decoded.update_repo.is_empty());
        assert_eq!(
            crate::bridge::ipc_reply_from_tree_with(&wire, about_info),
            Ok(IpcReply::Data(decoded))
        );
        check_tree_with(wire, about_info);
    }
}
