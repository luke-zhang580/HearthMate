//! 状态页整页的宿主 VM（`StatusVM.page`）：本体已下沉到 [`hm_domain::status_page`]（WP-2C W3 / P3-1，外审 A1 / A2），
//! 这里是垫片——`crate::status_page::…` 与 `ts_contract.rs` 的 `hm_app::status_page` 路径不变。
//! `StatusPageSettings::from_settings` 改为泛型 `S: SettingsView`，由 [`crate::settings`] 为 `SettingsStore` 实现。
//!
//! 留在这里的只有深链锚点用例：它要递归读 hm-ui 源码目录（A10 K2 登记在 `xtask/source-locks.d/R8.allow`），hm-domain
//! 不许读文件；设置页元数据（`settings::ui_schema`）W4 / P4-1 已下沉，经垫片取。

pub use hm_domain::status_page::*;

#[cfg(test)]
mod tests {
    use super::*;
    use regex::Regex;

    /// A10 白名单：K2 crate 级 lint：宿主两文件与 hm-ui 全目录的 `"set-…"` 深链锚点字面量都必须是设置 schema 的行 id（schema 只在 hm-app 里能取到，挪不进 xtask）。
    /// NEW-w2-status-04：状态页 / 首启 / 结论条深链用到的设置行锚点，宿主这边（hm-domain 的 `status_page.rs` 与
    /// `onboarding.rs` 里的 `"set-…"` 字面量，W3 下沉后经相对路径读）与 hm-ui 那边（`go_settings` / `go_settings_action` / `deep_link(…, Tab::Settings, …)` 的实参、
    /// 测试夹具里的 `anchor`）都得是设置页元数据（`settings::ui_schema`）里的行 id——设置行改 id 时这里红，不再静默
    /// 跳到设置页顶；七个热键键各有一行（热键行深链取它）。
    #[test]
    fn settings_anchors_are_rows_of_the_settings_schema() {
        use std::collections::{BTreeSet, HashSet};
        let schema = crate::settings::ui_schema::settings_ui_schema();
        let ids: HashSet<&str> = schema.rows.iter().map(|r| r.id.as_str()).collect();
        let host = Regex::new(r#""(set-[a-z0-9-]+)""#).unwrap();
        let mut anchors = BTreeSet::new();
        for src in [
            include_str!("../../hm-domain/src/status_page.rs"),
            include_str!("../../hm-domain/src/onboarding.rs"),
        ] {
            anchors.extend(host.captures_iter(src).map(|c| c[1].to_string()));
        }
        assert!(anchors.len() >= 10, "宿主锚点没扫到：{anchors:?}");
        let ui = Regex::new(
            r#"(?:go_settings(?:_action)?\(\s*\w+\s*,\s*|Tab::Settings\s*,\s*Some\(|anchor: Some\()"(set-[a-z0-9-]+)""#,
        )
        .unwrap();
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../hm-ui/src");
        let mut stack = vec![root];
        let mut ui_anchors = BTreeSet::new();
        while let Some(dir) = stack.pop() {
            for entry in std::fs::read_dir(&dir).expect("hm-ui 源码目录") {
                let path = entry.expect("目录项").path();
                if path.is_dir() {
                    stack.push(path);
                } else if path.extension().is_some_and(|e| e == "rs") {
                    let src = std::fs::read_to_string(&path).expect("读源码");
                    ui_anchors.extend(ui.captures_iter(&src).map(|c| c[1].to_string()));
                }
            }
        }
        assert!(
            ui_anchors.contains("set-memory-reader") && ui_anchors.contains("set-updates"),
            "hm-ui 锚点没扫到：{ui_anchors:?}"
        );
        anchors.extend(ui_anchors);
        let missing: Vec<&String> = anchors
            .iter()
            .filter(|a| !ids.contains(a.as_str()))
            .collect();
        assert!(missing.is_empty(), "设置页没有这些行：{missing:?}");
        // 热键行深链（hm-domain `hotkey_row_id`，W4 / P4-1 起直接查设置页行表、过渡表已删）：七个热键键各落到自己那一行
        let hotkey_rows: BTreeSet<&str> = crate::settings::SETTINGS_HOTKEY_KEYS
            .into_iter()
            .map(hotkey_row_id)
            .collect();
        assert_eq!(
            hotkey_rows.len(),
            crate::settings::SETTINGS_HOTKEY_KEYS.len(),
            "热键键没有各自的设置行：{hotkey_rows:?}"
        );
        assert!(
            hotkey_rows.iter().all(|id| ids.contains(id)),
            "热键行深链不在设置页：{hotkey_rows:?}"
        );
        assert_eq!(hotkey_row_id("hotkeyPanelArena"), "set-hotkey-panel-arena");
        assert_eq!(hotkey_row_id("noSuchKey"), "set-hotkey", "登记面外回落");
    }
}
