//! 设置页草稿求值：与已保存皮肤共用纯引擎，不访问设置锁或文件。

use crate::macros::contract as ipc_contract;
use serde::{Deserialize, Serialize};

ipc_contract! {
    /// `skin-evaluate-draft` 的纯输入；不读取已保存设置、不写入任何状态。
    pub struct SkinDraftInput {
        pub settings: crate::skin::SkinSettings,
        pub overlay_opacity: f64,
        pub prefers_light: bool,
        pub restore_settings: Option<crate::skin::SkinSettings>,
    }
}

ipc_contract! {
    /// 草稿的求值结果。校验失败仍返回简单层 VM 与错误；调用方决定是否保存。
    pub struct SkinDraftReply {
        pub ok: bool,
        pub main: crate::skin::SkinVM,
        pub overlay: crate::skin::SkinVM,
        /// 宿主已求出的透明度下限；滑杆只在此范围内即时调整 CSS。
        pub overlay_min_alpha: f64,
        pub valid: bool,
        pub token_count: usize,
        pub errors: Vec<crate::skin::SkinIssueVM>,
        pub warnings: Vec<crate::skin::SkinIssueVM>,
        pub live_warnings: Vec<crate::skin::SkinIssueVM>,
        pub json: String,
        pub simple_json: String,
        pub name: String,
        pub thumb: [String; 8],
        pub restore_thumb: [String; 8],
        pub bg_color: String,
        pub bg_yielded: bool,
        pub reset_bg_color: String,
        /// 顺序为 dark / light / auto；None 表示切基底无需联动底色。
        pub base_bg_colors: [Option<String>; 3],
    }
}

ipc_contract! {
    /// 内置预设的静态展示与应用补丁，只随 `skin-preset-list` 加载。
    pub struct SkinBuiltinPreset {
        pub id: String,
        pub thumb: [String; 8],
        #[cfg_attr(feature = "ts-export", ts(type = "Record<string, unknown>"))]
        pub patch: serde_json::Map<String, serde_json::Value>,
    }
}
use crate::skin::{
    base_switch_patch, clamp_panel_alpha, class_color, default_skin, derive_simple,
    preset_bg_color, preset_skin, resolve_color, resolve_skin_base, skin_hosts_vm,
    skin_to_css_vars, validate_skin_str, SkinHost, SkinIssue, SkinJson, SkinSettings, PRESET_IDS,
};
use crate::skin::{SkinBase, SkinBgMode};
use serde_json::{Map, Value};

pub fn evaluate(input: SkinDraftInput) -> SkinDraftReply {
    let s = &input.settings;
    let simple = derive_simple(s, input.prefers_light);
    let text = if s.skin_advanced_json.is_empty() {
        "{}"
    } else {
        &s.skin_advanced_json
    };
    let validation = validate_skin_str(text, &simple);
    let effective = if validation.ok {
        &validation.skin
    } else {
        &simple
    };
    let hosts = skin_hosts_vm(s, input.overlay_opacity, input.prefers_light);
    let mut live_warnings = validation.warnings.clone();
    // 主窗原有原因行同时包含校验提示和令牌发射守卫提示。
    let _ = skin_to_css_vars(effective, SkinHost::Main, Some(&mut live_warnings));
    let bg_color = resolve_color(&simple.surface.base_color, simple.base, &s.skin_bg_color);
    let restore = input
        .restore_settings
        .as_ref()
        .map_or_else(default_skin, |s| derive_simple(s, input.prefers_light));
    SkinDraftReply {
        ok: true,
        overlay_min_alpha: clamp_panel_alpha(0.0, &s.skin_preset, hosts.overlay.tile_tone),
        main: hosts.main,
        overlay: hosts.overlay,
        valid: validation.ok,
        token_count: validation.tokens.len(),
        errors: validation.errors.iter().map(SkinIssue::to_vm).collect(),
        warnings: validation.warnings.iter().map(SkinIssue::to_vm).collect(),
        live_warnings: live_warnings.iter().map(SkinIssue::to_vm).collect(),
        json: serde_json::to_string(effective).expect("skin contains only finite validated values"),
        simple_json: serde_json::to_string(&simple).expect("simple skin is finite"),
        name: effective.name.clone(),
        thumb: thumb_vars(effective),
        restore_thumb: thumb_vars(&restore),
        bg_yielded: s.skin_bg_mode == SkinBgMode::Color
            && !bg_color.eq_ignore_ascii_case(&s.skin_bg_color),
        bg_color,
        reset_bg_color: preset_bg_color(
            &s.skin_preset,
            resolve_skin_base(s.skin_base, input.prefers_light),
        ),
        base_bg_colors: [SkinBase::Dark, SkinBase::Light, SkinBase::Auto]
            .map(|base| base_switch_patch(s, base, input.prefers_light).skin_bg_color),
    }
}

pub fn catalog() -> Vec<SkinBuiltinPreset> {
    PRESET_IDS
        .iter()
        .map(|id| SkinBuiltinPreset {
            id: (*id).into(),
            thumb: thumb_vars(&preset_skin(id)),
            patch: preset_patch(id),
        })
        .collect()
}

pub fn default_thumb() -> [String; 8] {
    thumb_vars(&default_skin())
}

fn thumb_vars(skin: &SkinJson) -> [String; 8] {
    let base = skin.base;
    let defaults = SkinSettings::default();
    let bg = resolve_color(&skin.surface.base_color, base, &defaults.skin_bg_color);
    let side = resolve_color(&skin.surface.sidebar_color, base, &bg);
    let elevated = resolve_color(&skin.surface.elevated_color, base, &bg);
    let line = resolve_color(&skin.surface.line, base, "rgba(255,255,255,.08)");
    let accent = resolve_color(&skin.accent.color, base, &defaults.skin_accent);
    let overlay = format!(
        "rgb({} / .92)",
        if skin.name == "linked" {
            "24 27 34"
        } else {
            &skin.overlay.surface_rgb
        }
    );
    let klass = class_color("MAGE", skin.semantic.class_scheme, base).to_owned();
    [bg.clone(), bg, side, elevated, accent, line, overlay, klass]
}

fn preset_patch(id: &str) -> Map<String, Value> {
    let skin = preset_skin(id);
    let base = skin.base;
    let img = &skin.surface.image;
    let defaults = SkinSettings::default();
    let mut m = Map::new();
    m.insert("skinPreset".into(), Value::from(id));
    m.insert(
        "skinBase".into(),
        serde_json::to_value(base).expect("skin base"),
    );
    m.insert(
        "skinAccent".into(),
        Value::from(resolve_color(
            &skin.accent.color,
            base,
            &defaults.skin_accent,
        )),
    );
    m.insert(
        "skinBgColor".into(),
        Value::from(resolve_color(
            &skin.surface.base_color,
            base,
            &defaults.skin_bg_color,
        )),
    );
    m.insert(
        "skinClassScheme".into(),
        serde_json::to_value(skin.semantic.class_scheme).expect("class scheme"),
    );
    m.insert(
        "skinSemanticScheme".into(),
        serde_json::to_value(skin.semantic.semantic_scheme).expect("semantic scheme"),
    );
    m.insert(
        "skinBgMode".into(),
        Value::from(if img.src.is_empty() { "color" } else { "image" }),
    );
    m.insert("skinBgImage".into(), Value::from(img.src.as_str()));
    m.insert("skinBgMask".into(), Value::from(img.mask));
    m.insert("skinBgBlur".into(), Value::from(img.blur));
    m.insert(
        "skinBgFit".into(),
        serde_json::to_value(img.fit).expect("image fit"),
    );
    m
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::skin::skin_frame_vm;
    use serde_json::json;

    /// 编辑器与已保存帧共用求值，包含自动基底、联动悬浮层与无效高级层回退。
    #[test]
    fn live_vm_matches_host_frame_vm() {
        for preset in PRESET_IDS {
            for light in [false, true] {
                for advanced in ["{}", r##"{"accent":{"color":"#9966cc"}}"##, "{not json"] {
                    let settings = SkinSettings {
                        skin_preset: (*preset).into(),
                        skin_base: SkinBase::Auto,
                        skin_advanced_json: advanced.into(),
                        ..SkinSettings::default()
                    };
                    let frame = skin_frame_vm(&settings, 0.4);
                    let draft = evaluate(SkinDraftInput {
                        settings,
                        overlay_opacity: 0.4,
                        prefers_light: light,
                        restore_settings: None,
                    });
                    let (main, overlay) = if light {
                        let host = frame.auto_light.as_ref().expect("auto light");
                        (&host.main, &host.overlay)
                    } else {
                        (&frame.main, &frame.overlay)
                    };
                    assert_eq!(&draft.main, main);
                    assert_eq!(&draft.overlay, overlay);
                    assert_eq!(draft.valid, advanced != "{not json");
                    assert_eq!(draft.valid, draft.errors.is_empty());
                    assert!(
                        draft.overlay_min_alpha
                            <= draft.overlay.panel_alpha.expect("overlay alpha")
                    );
                }
            }
        }
    }

    #[test]
    fn preset_patch_writes_simple_layer_keys() {
        let patch = preset_patch("ivory");
        assert_eq!(
            patch.keys().map(String::as_str).collect::<Vec<_>>(),
            [
                "skinPreset",
                "skinBase",
                "skinAccent",
                "skinBgColor",
                "skinClassScheme",
                "skinSemanticScheme",
                "skinBgMode",
                "skinBgImage",
                "skinBgMask",
                "skinBgBlur",
                "skinBgFit",
            ]
        );
        assert_eq!(patch["skinPreset"], json!("ivory"));
        assert_eq!(patch["skinBase"], json!("light"));
        assert!(!patch.contains_key("skinAdvancedJson"), "预设不动高级层");
        assert_eq!(catalog().len(), PRESET_IDS.len());
    }

    #[test]
    fn thumb_vars_follow_paint_thumb() {
        let skin = default_skin();
        let vars = thumb_vars(&skin);
        assert_eq!(vars[0], vars[1]);
        assert!(vars[6].starts_with("rgb(") && vars[6].ends_with(" / .92)"));
        assert_eq!(
            vars[7],
            class_color("MAGE", skin.semantic.class_scheme, skin.base)
        );
    }
}
