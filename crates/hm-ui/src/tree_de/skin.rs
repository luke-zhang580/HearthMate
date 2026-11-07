//! 皮肤帧、草稿与写入回包共用树上读取器；提示参数直接读取已有的数字/字符串，避免 untagged 中间树。

use hm_contract::ipc::{
    IpcApplied, SkinBuiltinPreset, SkinDraftReply, SkinImportReply, SkinPresetListReply,
    SkinPresetRenameReply, SkinPresetSelectionReply, UserSkinPreset,
};
use hm_contract::prev_settings::RestorePrevSettingsReply;
use hm_contract::skin::{SkinFrameVM, SkinHostsVM, SkinIssueParam, SkinIssueVM, SkinVM};
use serde::de::Error as _;
use serde_json::{Error, Value};

use crate::value_de::{invalid_type, seq_with, Fields};

use super::enums;

pub(crate) fn skin_presets(v: &Value) -> Result<SkinPresetListReply, Error> {
    let f = Fields::of(v, "SkinPresetListReply")?;
    Ok(SkinPresetListReply {
        schema_version: f.req("schemaVersion")?,
        presets: f.req_with("presets", |v| seq_with(v, user_preset))?,
        ok: f.req("ok")?,
        builtins: f.req_with("builtins", |v| seq_with(v, builtin_preset))?,
        default_thumb: f.req("defaultThumb")?,
    })
}

pub(crate) fn skin_selection(v: &Value) -> Result<SkinPresetSelectionReply, Error> {
    let f = Fields::of(v, "SkinPresetSelectionReply")?;
    Ok(SkinPresetSelectionReply {
        preset: f.req_with("preset", user_preset)?,
        json: f.req("json")?,
        image: f.req("image")?,
        ok: f.req("ok")?,
    })
}

pub(crate) fn skin_rename(v: &Value) -> Result<SkinPresetRenameReply, Error> {
    let f = Fields::of(v, "SkinPresetRenameReply")?;
    Ok(SkinPresetRenameReply {
        ok: f.req("ok")?,
        preset: f.req_with("preset", user_preset)?,
    })
}

fn user_preset(v: &Value) -> Result<UserSkinPreset, Error> {
    let f = Fields::of(v, "UserSkinPreset")?;
    Ok(UserSkinPreset {
        id: f.req("id")?,
        name: f.req("name")?,
        created_at: f.req("createdAt")?,
        updated_at: f.req("updatedAt")?,
    })
}

fn builtin_preset(v: &Value) -> Result<SkinBuiltinPreset, Error> {
    let f = Fields::of(v, "SkinBuiltinPreset")?;
    Ok(SkinBuiltinPreset {
        id: f.req("id")?,
        thumb: f.req("thumb")?,
        patch: f.req("patch")?,
    })
}

fn skin_vm(v: &Value) -> Result<SkinVM, Error> {
    let f = Fields::of(v, "SkinVM")?;
    Ok(SkinVM {
        css_vars: f.req("cssVars")?,
        base: f.req_with("base", enums::skin_tone)?,
        tile_tone: f.req_with("tileTone", enums::skin_tone)?,
        class_scheme: f.req_with("classScheme", enums::skin_class_scheme)?,
        semantic_scheme: f.req_with("semanticScheme", enums::skin_semantic_scheme)?,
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
        code: f.req_with("code", enums::skin_issue_code)?,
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
    use hm_contract::ipc::IpcReply;
    use hm_contract::skin::SKIN_ISSUE_CODES;
    use serde::{de::DeserializeOwned, Deserialize};
    use serde_json::json;

    #[test]
    fn preset_readers_preserve_slot_identity_raw_patch_and_fixed_thumbnails() {
        let preset =
            json!({"id":"custom/~","name":"用户皮肤","createdAt":i64::MIN,"updatedAt":i64::MAX});
        let thumb = json!(["#0", "#1", "#2", "#3", "#4", "#5", "#6", "#7"]);
        let patch =
            json!({"skinBgMode":"image","extra/~":{"n":u64::MAX,"v":[null,true,-0.0]},"empty":""});
        let list = json!({"schemaVersion":3,"ok":true,"presets":[preset],
            "builtins":[{"id":"builtin","thumb":thumb,"patch":patch}],"defaultThumb":thumb});
        let decoded = skin_presets(&list).unwrap();
        assert_eq!(decoded.presets[0].created_at, i64::MIN);
        assert_eq!(decoded.presets[0].updated_at, i64::MAX);
        assert_eq!(&decoded.builtins[0].patch, patch.as_object().unwrap());
        assert_eq!(decoded.default_thumb[7], "#7");
        assert_eq!(
            crate::bridge::ipc_reply_from_tree_with(&list, skin_presets),
            Ok(IpcReply::Data(decoded))
        );
        check_tree_with(list.clone(), skin_presets);
        for path in ["/defaultThumb", "/builtins/0/thumb"] {
            for count in [7, 9] {
                let mut bad = list.clone();
                *bad.pointer_mut(path).unwrap() = Value::Array(vec![json!("color"); count]);
                assert!(skin_presets(&bad).is_err());
                assert!(SkinPresetListReply::deserialize(ObjDe(&bad)).is_err());
            }
        }
        let selection = json!({"ok":true,"preset":preset,"json":"{\n  \"raw\": \"皮肤\"\n}","image":"asset://skin/图片.png"});
        let selected = skin_selection(&selection).unwrap();
        assert_eq!(selected.json, "{\n  \"raw\": \"皮肤\"\n}");
        assert_eq!(selected.image, "asset://skin/图片.png");
        assert_eq!(
            crate::bridge::ipc_reply_from_tree_with(&selection, skin_selection),
            Ok(IpcReply::Data(selected))
        );
        check_tree_with(selection, skin_selection);
        let rename = json!({"ok":true,"preset":preset});
        assert_eq!(skin_rename(&rename).unwrap().preset.id, "custom/~");
        check_tree_with(rename, skin_rename);
    }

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
