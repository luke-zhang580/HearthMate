//! 皮肤帧、草稿与写入回包共用树上读取器；提示参数直接读取已有的数字/字符串，避免 untagged 中间树。

use hm_contract::ipc::{IpcApplied, SkinDraftReply, SkinImportReply};
use hm_contract::prev_settings::RestorePrevSettingsReply;
use hm_contract::skin::{SkinFrameVM, SkinHostsVM, SkinIssueParam, SkinIssueVM, SkinVM};
use serde::de::Error as _;
use serde_json::{Error, Value};

use crate::value_de::{invalid_type, seq_with, Fields};

fn skin_vm(v: &Value) -> Result<SkinVM, Error> {
    let f = Fields::of(v, "SkinVM")?;
    Ok(SkinVM {
        css_vars: f.req("cssVars")?,
        base: f.req("base")?,
        tile_tone: f.req("tileTone")?,
        class_scheme: f.req("classScheme")?,
        semantic_scheme: f.req("semanticScheme")?,
        panel_alpha: f.opt("panelAlpha")?,
    })
}

fn skin_hosts(v: &Value) -> Result<SkinHostsVM, Error> {
    let f = Fields::of(v, "SkinHostsVM")?;
    Ok(SkinHostsVM {
        main: f.req_with("main", skin_vm)?,
        overlay: f.req_with("overlay", skin_vm)?,
    })
}

pub(super) fn skin_frame(v: &Value) -> Result<SkinFrameVM, Error> {
    let f = Fields::of(v, "SkinFrameVM")?;
    Ok(SkinFrameVM {
        main: f.req_with("main", skin_vm)?,
        overlay: f.req_with("overlay", skin_vm)?,
        auto_light: f.opt_with("autoLight", skin_hosts)?,
    })
}

fn skin_param(v: &Value) -> Result<SkinIssueParam, Error> {
    match v {
        Value::Number(n) => n.as_f64().map(SkinIssueParam::Num),
        Value::String(s) => Some(SkinIssueParam::Text(s.clone())),
        _ => None,
    }
    .ok_or_else(|| Error::custom("data did not match any variant of untagged enum SkinIssueParam"))
}

fn skin_issue(v: &Value) -> Result<SkinIssueVM, Error> {
    let f = Fields::of(v, "SkinIssueVM")?;
    Ok(SkinIssueVM {
        code: f.req("code")?,
        params: f.opt_with("params", |v| match v {
            Value::Object(map) => map
                .iter()
                .map(|(key, value)| skin_param(value).map(|p| (key.clone(), p)))
                .collect(),
            other => Err(invalid_type(other, &"a map")),
        })?,
    })
}

fn skin_issues(v: &Value) -> Result<Vec<SkinIssueVM>, Error> {
    seq_with(v, skin_issue)
}

pub(crate) fn skin_draft(v: &Value) -> Result<SkinDraftReply, Error> {
    let f = Fields::of(v, "SkinDraftReply")?;
    Ok(SkinDraftReply {
        ok: f.req("ok")?,
        main: f.req_with("main", skin_vm)?,
        overlay: f.req_with("overlay", skin_vm)?,
        overlay_min_alpha: f.req("overlayMinAlpha")?,
        valid: f.req("valid")?,
        token_count: f.req("tokenCount")?,
        errors: f.req_with("errors", skin_issues)?,
        warnings: f.req_with("warnings", skin_issues)?,
        live_warnings: f.req_with("liveWarnings", skin_issues)?,
        json: f.req("json")?,
        simple_json: f.req("simpleJson")?,
        name: f.req("name")?,
        thumb: f.req("thumb")?,
        restore_thumb: f.req("restoreThumb")?,
        bg_color: f.req("bgColor")?,
        bg_yielded: f.req("bgYielded")?,
        reset_bg_color: f.req("resetBgColor")?,
        base_bg_colors: f.req("baseBgColors")?,
    })
}

pub(crate) fn skin_import(v: &Value) -> Result<SkinImportReply, Error> {
    let f = Fields::of(v, "SkinImportReply")?;
    Ok(SkinImportReply {
        ok: f.req("ok")?,
        error: f.opt("error")?,
        json: f.req("json")?,
        issues: f.opt_with("issues", skin_issues)?,
    })
}

pub(crate) fn ipc_applied(v: &Value) -> Result<IpcApplied, Error> {
    let f = Fields::of(v, "IpcApplied")?;
    Ok(IpcApplied {
        ok: f.req("ok")?,
        error: f.opt("error")?,
        apply_errors: f.opt("applyErrors")?,
        skin_issues: f.opt_with("skinIssues", skin_issues)?,
        reason: f.opt("reason")?,
    })
}

pub(crate) fn restore_settings(v: &Value) -> Result<RestorePrevSettingsReply, Error> {
    let f = Fields::of(v, "RestorePrevSettingsReply")?;
    Ok(RestorePrevSettingsReply {
        ok: f.req("ok")?,
        restored: f.req("restored")?,
        apply_errors: f.opt("applyErrors")?,
        skin_issues: f.opt_with("skinIssues", skin_issues)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::value_de::{parity::check_tree_with, ObjDe};
    use hm_contract::skin::SKIN_ISSUE_CODES;
    use serde::{de::DeserializeOwned, Deserialize};
    use serde_json::json;

    fn vm(light: bool) -> Value {
        let mut v = serde_json::to_value(SkinVM::default()).expect("皮肤");
        v["base"] = json!(if light { "light" } else { "dark" });
        v["tileTone"] = json!(if light { "dark" } else { "light" });
        v["panelAlpha"] = json!(0.37);
        // 映射键顺序、任意 CSS 值和转义字符也须完整保留。
        v["cssVars"] = json!({"--z":"#fff", "--a/~":"url(asset://skin/bg.png)", "--empty":""});
        v
    }

    fn issues() -> Value {
        Value::Array(SKIN_ISSUE_CODES.into_iter().map(|code| {
            json!({"code": code, "params": {"n": 2.0, "path": "palette/~x", "v": "123"}})
        }).collect())
    }

    #[test]
    fn skin_frame_keeps_both_hosts_and_system_light_palette() {
        check_tree_with(
            json!({"main":vm(false), "overlay":vm(true),
            "autoLight":{"main":vm(true), "overlay":vm(false)}}),
            skin_frame,
        );
    }

    #[test]
    fn skin_draft_keeps_preview_restore_and_all_issue_codes() {
        let mut draft = serde_json::to_value(SkinDraftReply::default()).expect("草稿");
        draft["main"] = vm(false);
        draft["overlay"] = vm(true);
        draft["errors"] = issues();
        draft["warnings"] = json!([{"code":"motionReduce"}]);
        draft["liveWarnings"] = json!([{"code":"badColor", "params":null}]);
        draft["thumb"] = json!(["a", "b", "c", "d", "e", "f", "g", "h"]);
        draft["restoreThumb"] = json!(["1", "2", "3", "4", "5", "6", "7", "8"]);
        draft["baseBgColors"] = json!(["#123", null, "#456"]);
        check_tree_with(draft.clone(), skin_draft);
        check_envelope(draft, skin_draft);
    }

    #[test]
    fn skin_params_match_untagged_numbers_strings_and_errors() {
        for v in [
            json!(i64::MIN),
            json!(u64::MAX),
            json!(0),
            json!(-0.0),
            json!(1.5),
            json!(f64::MAX),
            json!(f64::MIN_POSITIVE),
            json!("123"),
            json!(""),
            json!(null),
            json!(true),
            json!([]),
            json!({"nested":[{"n":1}]}),
        ] {
            let ours = skin_param(&v).map_err(|e| e.to_string());
            let theirs = SkinIssueParam::deserialize(ObjDe(&v)).map_err(|e| e.to_string());
            assert_eq!(ours, theirs, "{v}");
            if let (Ok(SkinIssueParam::Num(a)), Ok(SkinIssueParam::Num(b))) = (ours, theirs) {
                assert_eq!(a.to_bits(), b.to_bits(), "数值符号和精度：{v}");
            }
        }
        for params in [json!(true), json!(1), json!("x"), json!([])] {
            let v = json!({"code":"badColor", "params":params});
            assert_eq!(
                skin_issue(&v).map_err(|e| e.to_string()),
                SkinIssueVM::deserialize(ObjDe(&v)).map_err(|e| e.to_string())
            );
        }
    }

    fn check_envelope<T: DeserializeOwned + PartialEq + std::fmt::Debug>(
        data: Value,
        decode: fn(&Value) -> Result<T, Error>,
    ) {
        let mut failed_data = data.clone();
        failed_data["ok"] = json!(false);
        failed_data["error"] = json!("invalid");
        for v in [
            data,
            failed_data,
            json!({"ok":false,"error":"cancel"}),
            json!({"ok":false,"error":"write","reason":{"key":"err.kind.other"}}),
            json!({"ok":true,"error":null,"skinIssues":[{"code":"badColor","params":{"n":true}}]}),
            json!({"ok":true}),
            json!({"ok":"bad"}),
            json!(null),
            json!([]),
        ] {
            assert_eq!(
                crate::bridge::ipc_reply_from_tree_with(&v, decode),
                crate::bridge::ipc_reply_from_tree::<T>(&v),
                "{v}"
            );
        }
    }

    #[test]
    fn skin_write_import_and_restore_keep_rejection_details() {
        let applied = json!({"ok":false,"error":"write", "applyErrors":["overlay"],
            "skinIssues":issues(), "reason":{"key":"err.kind.readOnly"}});
        check_tree_with(applied.clone(), ipc_applied);
        check_envelope(applied, ipc_applied);
        let imported = json!({"ok":true,"error":null,"json":"{bad}","issues":issues()});
        check_tree_with(imported.clone(), skin_import);
        check_envelope(imported, skin_import);
        let restored = json!({"ok":true,"restored":false,"applyErrors":["overlay"],
            "skinIssues":issues()});
        check_tree_with(restored.clone(), restore_settings);
        check_envelope(restored, restore_settings);
    }
}
