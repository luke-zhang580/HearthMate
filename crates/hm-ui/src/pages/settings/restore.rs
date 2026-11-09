//! 恢复前审核：展示已验证副本的覆盖范围，复用全局确认框的焦点与取消行为。

use hm_contract::ipc::{RestoreEntryKind, RestorePreview};
use web_sys::Element;

use crate::feedback::{self, ConfirmSpec, InfoBody};
use crate::i18n::{I18n, Tr};

fn preview_content(dict: &I18n, preview: &RestorePreview) -> Option<Element> {
    let doc = web_sys::window()?.document()?;
    let root = doc.create_element("div").ok()?;
    root.set_class_name("restore-preview");
    let body = InfoBody::from_root(root.clone())?;
    body.paragraph(&preview.source_name, "restore-source");
    if let Some(created) = &preview.created_at {
        body.paragraph(
            &dict.format("restore.preview.created", &[("date", created)]),
            "",
        );
    }
    if let Some(version) = &preview.app_version {
        body.paragraph(
            &dict.format("restore.preview.version", &[("version", version)]),
            "",
        );
    }
    let table = body.el("table", "restore-entries", None)?;
    let head = body.el("thead", "", None)?;
    let row = body.el("tr", "", None)?;
    for key in [
        "restore.preview.item",
        "restore.preview.size",
        "restore.preview.action",
    ] {
        let cell = body.el("th", "", Some(&dict.text(key)))?;
        cell.set_attribute("scope", "col").ok()?;
        row.append_child(&cell).ok()?;
    }
    head.append_child(&row).ok()?;
    table.append_child(&head).ok()?;
    let rows = body.el("tbody", "", None)?;
    for entry in &preview.entries {
        let row = body.el("tr", "", None)?;
        let name = if entry.kind == RestoreEntryKind::Tree {
            format!("{}/", entry.name)
        } else {
            entry.name.clone()
        };
        let bytes = crate::ui_text::format_byte_count(entry.bytes as f64);
        let action = dict.text(
            if preview.legacy_pending_set_aside == Some(true)
                && entry.name == "pending-matches.json"
            {
                "restore.preview.legacyPending"
            } else if entry.replaces_current {
                "restore.preview.replace"
            } else {
                "restore.preview.add"
            },
        );
        for text in [&name, &bytes, &action] {
            let cell = body.el("td", "", Some(text))?;
            row.append_child(&cell).ok()?;
        }
        rows.append_child(&row).ok()?;
    }
    table.append_child(&rows).ok()?;
    body.push(Some(table));
    if !preview.displaced.is_empty() {
        body.heading(&dict.text("restore.preview.displaced"), "");
        body.list("", &preview.displaced);
    }
    if !preview.retained_trees.is_empty() {
        body.heading(&dict.text("restore.preview.retained"), "");
        body.list("", &preview.retained_trees);
    }
    if !preview.skipped_lines.is_empty() {
        body.heading(&dict.text("restore.preview.skipped"), "");
        let lines: Vec<String> = preview
            .skipped_lines
            .iter()
            .map(|item| {
                dict.format_plural(
                    "restore.preview.skippedFile",
                    item.lines as i64,
                    &[("file", &item.file)],
                )
            })
            .collect();
        body.list("note warn", &lines);
    }
    if preview.legacy_pending_set_aside == Some(true) {
        body.paragraph(
            &dict.text("restore.preview.legacyPendingDetail"),
            "note warn",
        );
    }
    if preview.replaces_scheduled_restore {
        body.paragraph(&dict.text("restore.preview.pending"), "note warn");
    }
    Some(root)
}

pub(super) async fn confirm(tr: Tr, preview: &RestorePreview) -> bool {
    let dict = tr.now();
    let Some(content) = preview_content(&dict, preview) else {
        feedback::toast(feedback::ToastKind::Err, dict.text("status.restoreFailed"));
        return false;
    };
    feedback::confirm_content(
        ConfirmSpec {
            title: dict.text("dialog.restore.title"),
            body: dict.text("restore.preview.explain"),
            confirm_label: dict.text("dialog.restore.confirm"),
            danger: true,
        },
        Some(content),
    )
    .await
}
