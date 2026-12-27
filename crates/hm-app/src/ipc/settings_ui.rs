//! 设置页宿主元数据：`get-settings-ui-schema`。
//!
//! 回包是契约类型 `IpcReply<SettingsUiSchema>`（`hm_contract::settings_ui`）：成功即整张设置页的行 / 控件 /
//! 依赖规则 / 普通模式排布（[`hm_domain::settings_ui_schema::settings_ui_schema`]），未登记窗口 `forbidden`。
//!
//! 为什么是一条命令而不是随 settings 分片下发：元数据是**静态**的（只随构建变），设置页打开时取一次即可；
//! 塞进 settings 分片会让每次设置写回都多带约 25 KB 的不变内容，塞进帧更不值。只有主窗有设置页，
//! 故 `MAIN_ONLY`。值的读写照旧走 settings 分片 + `set-setting` / `set-lang` / `set-ui-mode`。
//!
//! 唯一的现场值是 `replaysBytes`：回放片段目录的体积，命令回包时 stat 一遍（≤ 150 个文件、
//! 不读内容）填进去，给「数据与备份」行的「备份包含回放片段」复选框显示约数；渲染层每次进设置页只取这个字段刷新。

#![expect(
    clippy::result_unit_err,
    reason = "IPC 约定：命令体失败已在函数内记日志并回错误帧，Result<_, ()> 只作短路信号"
)]
use hm_contract::ipc::IpcReply;
use hm_contract::settings_ui::SettingsUiSchema;
use tauri::{State, Window};

use crate::context::AppContext;

/// 通道 `get-settings-ui-schema`：设置页的宿主元数据（只读、不碰锁，不进阻塞线程池）。回放目录体积只 stat
/// （[`hm_data::fs::backup::replays_dir_bytes`]），量级与列一次目录相当。
#[tauri::command]
pub async fn get_settings_ui_schema(
    window: Window,
    ctx: State<'_, AppContext>,
) -> Result<IpcReply<SettingsUiSchema>, ()> {
    let mut reply = settings_ui_schema_reply(window.label());
    if let IpcReply::Data(schema) = &mut reply {
        schema.replays_bytes = Some(hm_data::fs::backup::replays_dir_bytes(
            &ctx.paths().user_data,
        ));
        schema.counter_keywords = cached_counter_keywords(&ctx).clone();
    }
    Ok(reply)
}

fn cached_counter_keywords(ctx: &AppContext) -> &'static std::collections::HashMap<String, String> {
    static KEYWORDS: std::sync::OnceLock<std::collections::HashMap<String, String>> =
        std::sync::OnceLock::new();
    KEYWORDS.get_or_init(|| build_counter_keywords(ctx))
}

fn build_counter_keywords(ctx: &AppContext) -> std::collections::HashMap<String, String> {
    let bundled = ctx.stores().paths().bundled_data.clone();
    let snap = ctx.engine().snapshot();
    counter_keywords_from_bundled(&bundled, snap.rules.as_deref(), snap.cards.as_deref())
}

/// 从内置规则表与双语卡库快照（及可选实时卡库）聚合各计数器的关联卡名检索词表。
#[must_use]
pub fn counter_keywords_from_bundled(
    bundled: &std::path::Path,
    rules: Option<&hm_core::rules::RuleSet>,
    live_cards: Option<&hm_data::cards::CardsDb>,
) -> std::collections::HashMap<String, String> {
    use hm_contract::counters::SPECIAL_COUNTER_IDS;

    let owned_rules;
    let rules = if let Some(r) = rules {
        r
    } else {
        owned_rules = hm_core::rules::RuleSet::load(&bundled.join("rules"));
        &owned_rules
    };

    let mut names_by_id: indexmap::IndexMap<String, Vec<String>> = indexmap::IndexMap::new();
    for locale in ["zhCN", "enUS"] {
        let gz_path = bundled.join(hm_data::cards::snapshot::cards_snapshot_file_name(locale));
        let Ok(raw) = std::fs::read(gz_path) else {
            continue;
        };
        let Ok(bytes) = hm_data::net::http_client::gunzip_limited(&raw, 64 * 1024 * 1024) else {
            continue;
        };
        let Ok(text) = String::from_utf8(bytes) else {
            continue;
        };
        let Some(decoded) = hm_data::cards::snapshot::decode_cards_snapshot(&text) else {
            continue;
        };
        for c in decoded.cards {
            if !c.name.is_empty() {
                let low = c.name.to_lowercase();
                let entry = names_by_id.entry(c.id).or_default();
                if !entry.contains(&low) {
                    entry.push(low);
                }
            }
        }
    }

    let mut out = std::collections::HashMap::new();
    for id in SPECIAL_COUNTER_IDS {
        let mut terms: indexmap::IndexSet<String> = indexmap::IndexSet::new();
        for cid in hm_core::tracker::counters::counter_related_card_ids(rules, id) {
            let base = hm_core::card_id::strip_set_prefix(&cid);
            for key in [cid.as_str(), base] {
                if let Some(list) = names_by_id.get(key) {
                    for n in list {
                        terms.insert(n.clone());
                    }
                }
                if let Some(live) = live_cards.and_then(|db| db.get_by_alias(key)) {
                    if !live.name.is_empty() {
                        terms.insert(live.name.to_lowercase());
                    }
                }
            }
        }
        if !terms.is_empty() {
            let joined: Vec<&str> = terms.iter().map(String::as_str).collect();
            out.insert(id.as_str().to_owned(), joined.join(" "));
        }
    }
    out
}

/// 命令体：ACL 自查 + 构建回包（纯函数，单测直接调）。
#[must_use]
pub fn settings_ui_schema_reply(label: &str) -> IpcReply<SettingsUiSchema> {
    if let Some(denied) = crate::ipc::deny_reply(label, "get-settings-ui-schema") {
        return IpcReply::Failed(denied);
    }
    IpcReply::Data(hm_domain::settings_ui_schema::settings_ui_schema())
}

#[cfg(test)]
mod tests {
    use super::settings_ui_schema_reply;
    use hm_contract::ipc::IpcReply;
    use serde_json::json;

    /// 只有主窗拿得到；悬浮层 / 独立面板 / 未登记窗口回 `forbidden` 信封。
    #[test]
    fn only_the_main_window_gets_the_schema() {
        assert!(matches!(
            settings_ui_schema_reply("main"),
            IpcReply::Data(_)
        ));
        for label in ["overlay", "panel-deck", "devtools"] {
            let reply = serde_json::to_value(settings_ui_schema_reply(label)).expect("序列化");
            assert_eq!(
                reply,
                json!({ "ok": false, "error": "forbidden" }),
                "{label}"
            );
        }
    }

    /// 成功回包是数据形状本身（untagged，不套信封），hm-ui 直接按 `SettingsUiSchema` 读回。
    #[test]
    fn data_reply_is_the_bare_schema() {
        let wire = serde_json::to_value(settings_ui_schema_reply("main")).expect("序列化");
        assert!(wire.get("ok").is_none(), "成功回包不该带 ok 信封");
        for key in ["groups", "rows", "depRules", "normalOrder"] {
            assert!(wire.get(key).is_some(), "缺 {key}");
        }
        let back: IpcReply<hm_contract::settings_ui::SettingsUiSchema> =
            serde_json::from_value(wire).expect("读回");
        assert_eq!(
            back,
            IpcReply::Data(hm_domain::settings_ui_schema::settings_ui_schema())
        );
    }
}
