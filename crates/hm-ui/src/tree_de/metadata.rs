//! 环境卡组与关于信息的完整树读取器；只替换回包解码，开关、来源说明和加载策略由既有页面控制。

use hm_contract::ipc::{AboutInfo, MetaDecksReply};
use hm_contract::types::{MetaDeckVM, MetaDecksVM};

use crate::value_de::{seq_with, struct_readers};

struct_readers! {
    pub(crate) fn meta_decks -> MetaDecksReply {
        req ok,
        opt error,
        req data: meta_data,
    }

    fn meta_data -> MetaDecksVM {
        req decks: |v| seq_with(v, meta_deck),
        req format,
        req rank,
        req time,
        opt updated_at,
        req fetched_at,
        req stale,
        req source,
    }

    fn meta_deck -> MetaDeckVM {
        req deck_code,
        req klass,
        req archetype_id,
        req archetype_name,
        req winrate,
        req games,
    }

    pub(crate) fn about_info -> AboutInfo {
        req version,
        req commit,
        req build_date,
        req data_dir,
        req logs_dir,
        req licenses_dir,
        req update_repo,
    }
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
