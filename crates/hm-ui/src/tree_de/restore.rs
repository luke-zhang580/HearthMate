//! 恢复预览与确认共用树读取器，保留完整文件清单和换代提示。

use hm_contract::ipc::{
    RestoreDataReply, RestorePreview, RestorePreviewEntry, RestoreSkippedLines,
};

use crate::value_de::{seq_with, struct_readers};

use super::enums;

struct_readers! {
    pub(crate) fn restore_data -> RestoreDataReply {
        req ok,
        opt preview: |v| preview(v).map(Box::new),
        opt restored,
        opt legacy_pending_set_aside,
        opt restarting,
        opt error,
        opt reason,
    }

    fn preview -> RestorePreview {
        req source_name,
        req entries: |v| seq_with(v, entry),
        req displaced,
        req retained_trees,
        req skipped_lines: |v| seq_with(v, skipped_lines),
        opt legacy_pending_set_aside,
        req replaces_scheduled_restore,
        opt created_at,
        opt app_version,
    }

    fn entry -> RestorePreviewEntry {
        req name,
        req kind: enums::restore_entry_kind,
        req bytes,
        req replaces_current,
    }

    fn skipped_lines -> RestoreSkippedLines {
        req file,
        req lines,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::value_de::{parity::check_tree_with, ObjDe};
    use hm_contract::ipc::RestoreEntryKind;
    use serde::Deserialize;
    use serde_json::json;

    #[test]
    fn restore_reader_preserves_preview_order_generations_and_large_counts() {
        for scheduled in [false, true] {
            let wire = json!({"ok":true,"preview":{
                "sourceName":"备份/~原始包",
                "entries":[
                    {"name":"matches.json","kind":"file","bytes":u64::MAX,"replacesCurrent":true},
                    {"name":"replays","kind":"tree","bytes":0,"replacesCurrent":false}
                ],
                "displaced":["pending-matches.json","matches.clear-journal.json"],
                "retainedTrees":["skins","replays"],
                "skippedLines":[{"file":"matches.json.wal","lines":u64::MAX},
                    {"file":"matches.archive.jsonl","lines":1}],
                "legacyPendingSetAside":true,
                "replacesScheduledRestore":scheduled,
                "createdAt":"2026-10-27T01:02:03Z","appVersion":"0.9.0"
            }});
            let decoded = restore_data(&wire).unwrap();
            let p = decoded.preview.as_ref().unwrap();
            assert_eq!(p.source_name, "备份/~原始包");
            assert_eq!(p.entries[0].bytes, u64::MAX);
            assert_eq!(p.entries[1].kind, RestoreEntryKind::Tree);
            assert_eq!(p.entries[1].bytes, 0);
            assert_eq!(p.displaced[0], "pending-matches.json");
            assert_eq!(p.retained_trees, ["skins", "replays"]);
            assert_eq!(p.skipped_lines[0].lines, u64::MAX);
            assert_eq!(p.skipped_lines[1].file, "matches.archive.jsonl");
            assert_eq!(p.replaces_scheduled_restore, scheduled);
            assert_eq!(p.legacy_pending_set_aside, Some(true));
            check_tree_with(wire.clone(), restore_data);
            for kind in [
                json!({"file":null}),
                json!({"tree":null}),
                json!("future"),
                json!({"file":1}),
            ] {
                let mut changed = wire.clone();
                changed["preview"]["entries"][0]["kind"] = kind;
                assert_eq!(
                    restore_data(&changed).map_err(|e| e.to_string()),
                    RestoreDataReply::deserialize(ObjDe(&changed)).map_err(|e| e.to_string())
                );
            }
        }
    }

    #[test]
    fn restore_reader_keeps_cancel_confirm_and_nested_failure_reasons() {
        for wire in [
            json!({"ok":true}),
            json!({"ok":true,"preview":null,"restored":[],"restarting":false}),
            json!({"ok":true,"restored":[],"legacyPendingSetAside":true,"restarting":true}),
            json!({"ok":true,"restored":["pending-matches.json","matches.json"],"restarting":true}),
            json!({"ok":false,"error":"invalid","reason":{"key":"restore.defect.body",
                "vars":{"file":{"raw":"pending-matches.json"}},
                "fallback":{"parts":[{"raw":"无法恢复"},{"format":"bytes","num":1024.5}],"sep":" / "}}}),
            json!({"ok":false,"error":"cancel"}),
            json!({"ok":false,"error":"notPrepared"}),
            json!({"ok":false,"error":"busy"}),
        ] {
            check_tree_with(wire, restore_data);
        }
        for wire in [
            json!(null),
            json!([]),
            json!({}),
            json!(true),
            json!({"ok":1}),
            json!({"ok":true,"preview":[]}),
        ] {
            assert!(restore_data(&wire).is_err());
            assert!(RestoreDataReply::deserialize(ObjDe(&wire)).is_err());
        }
    }
}
