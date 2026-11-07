//! 皮肤全矩阵的输入表：一组组设置补丁，覆盖预设 × 基底 × 底色 / 不透明度 / 配色方案 / 底图 / 高级层的组合，
//! 外加对比度检查实际喂给注入器的那几份设置。表本身由下面的用例守住：组数、名字唯一、补丁形状。

use std::collections::BTreeSet;

use hm_contract::skin::{
    base_switch_patch, preset_bg_color, preset_skin, resolve_color, SkinSettings, SkinTone,
    PRESET_IDS,
};
use hm_contract::types::SkinBase;
use serde_json::{json, Value};

/// 一组输入：名字 + 压在皮肤相关设置出厂值上的补丁（12 个 `skin*` 键与 `overlayOpacity`，线上键名）。
type SkinMatrixCase = (String, Value);

/// 组合矩阵：每个预设 × 3 基底 × {出厂底色 / 预设底色}；× {深, 浅} × 不透明度 .3 / .4 / .7 / 1；职业 / 语义方案三组；
/// 自定义强调色；反档底色；photo 底图（内置纹理 / `file://` / `data:` × cover / contain / tile）；
/// 非 photo 的底图模式；高级层 5 种（方案 / 底色 / 坏颜色 / 坏 JSON / 越界 alpha）+ 跟随系统三组；
/// `custom:` 与未知预设。
fn skin_matrix_harness_cases() -> Vec<SkinMatrixCase> {
    let mut out: Vec<SkinMatrixCase> = Vec::new();
    for p in PRESET_IDS {
        for b in ["dark", "light", "auto"] {
            // 跟随系统的预设底色按深色那一侧取
            let tone = if b == "light" {
                SkinTone::Light
            } else {
                SkinTone::Dark
            };
            out.push((
                format!("{p}/{b}/factoryBg"),
                json!({ "skinPreset": p, "skinBase": b }),
            ));
            out.push((
                format!("{p}/{b}/presetBg"),
                json!({ "skinPreset": p, "skinBase": b, "skinBgColor": preset_bg_color(p, tone) }),
            ));
        }
    }
    for p in PRESET_IDS {
        for b in ["dark", "light"] {
            for (tag, opacity) in [("0.3", 0.3), ("0.4", 0.4), ("0.7", 0.7), ("1", 1.0)] {
                out.push((
                    format!("{p}/{b}/opacity{tag}"),
                    json!({ "skinPreset": p, "skinBase": b, "overlayOpacity": opacity }),
                ));
            }
        }
    }
    for p in PRESET_IDS {
        for (class, semantic) in [
            ("frame", "deuteranopia"),
            ("frame", "tritanopia"),
            ("wow", "tritanopia"),
        ] {
            out.push((
                format!("{p}/dark/{class}-{semantic}"),
                json!({ "skinPreset": p, "skinClassScheme": class, "skinSemanticScheme": semantic }),
            ));
        }
    }
    for p in PRESET_IDS {
        for b in ["dark", "light"] {
            out.push((
                format!("{p}/{b}/customAccent"),
                json!({ "skinPreset": p, "skinBase": b, "skinAccent": "#e0a020" }),
            ));
        }
    }
    // 反档底色：浅基底 + 深底色 / 深基底 + 浅底色（用户自选，非出厂）
    for p in PRESET_IDS {
        out.push((
            format!("{p}/light/darkUserBg"),
            json!({ "skinPreset": p, "skinBase": "light", "skinBgColor": "#10141c" }),
        ));
        out.push((
            format!("{p}/dark/lightUserBg"),
            json!({ "skinPreset": p, "skinBase": "dark", "skinBgColor": "#f4f1ea" }),
        ));
    }
    // 底图：内置纹理 / 用户 file:// / data:，三种 fit，罩与模糊随 fit 变
    for b in ["dark", "light"] {
        for (image, tag) in [
            ("", "builtin"),
            ("file:///home/u/pic.png", "file"),
            ("data:image/png;base64,AAAA", "data"),
        ] {
            for fit in ["cover", "contain", "tile"] {
                let mask = if fit == "tile" { 0.2 } else { 0.55 };
                let blur = if fit == "contain" { 0.0 } else { 6.0 };
                out.push((
                    format!("photo/{b}/{tag}/{fit}"),
                    json!({
                        "skinPreset": "photo",
                        "skinBase": b,
                        "skinBgMode": "image",
                        "skinBgImage": image,
                        "skinBgFit": fit,
                        "skinBgMask": mask,
                        "skinBgBlur": blur,
                    }),
                ));
            }
        }
    }
    out.push((
        "slate/dark/imageModeNoPhoto".to_string(),
        json!({ "skinBgMode": "image", "skinBgImage": "file:///x.jpg" }),
    ));
    let surface = r##"{"surface":{"baseColor":"#0e1a2b"}}"##;
    let advanced = [
        (
            "semantic",
            r#"{"semantic":{"classScheme":"frame","semanticScheme":"tritanopia"}}"#,
        ),
        ("surface", surface),
        ("badColor", r#"{"surface":{"baseColor":"not-a-color"}}"#),
        ("badJson", "{not json"),
        ("hugeAlpha", r#"{"overlay":{"alpha":9}}"#),
    ];
    for p in PRESET_IDS {
        for (tag, text) in advanced {
            out.push((
                format!("{p}/dark/adv-{tag}"),
                json!({ "skinPreset": p, "skinAdvancedJson": text }),
            ));
        }
    }
    for p in ["slate", "ivory", "high-contrast"] {
        out.push((
            format!("{p}/auto/adv-surface"),
            json!({ "skinPreset": p, "skinBase": "auto", "skinAdvancedJson": surface }),
        ));
    }
    out.push((
        "custom:foo/dark".to_string(),
        json!({ "skinPreset": "custom:foo" }),
    ));
    out.push((
        "unknown-preset/dark".to_string(),
        json!({ "skinPreset": "no-such-preset" }),
    ));
    out
}

/// 设置页三档基底名 → 设置值。
fn skin_base_named(name: &str) -> SkinBase {
    match name {
        "light" => SkinBase::Light,
        "auto" => SkinBase::Auto,
        _ => SkinBase::Dark,
    }
}

/// 画廊点预设写下的那组简单层键，再按设置页切「基底」的补丁切到 `next`。
fn skin_matrix_picked(preset: &str, next: &str, system_light: bool) -> Value {
    let skin = preset_skin(preset);
    let factory = SkinSettings::default();
    let accent = resolve_color(&skin.accent.color, skin.base, &factory.skin_accent);
    let bg = resolve_color(&skin.surface.base_color, skin.base, &factory.skin_bg_color);
    let chosen = SkinSettings {
        skin_preset: preset.to_string(),
        skin_base: if skin.base == SkinTone::Light {
            SkinBase::Light
        } else {
            SkinBase::Dark
        },
        skin_accent: accent.clone(),
        skin_bg_color: bg.clone(),
        ..factory
    };
    let switch = base_switch_patch(&chosen, skin_base_named(next), system_light);
    json!({
        "skinPreset": preset,
        "skinBase": switch.skin_base,
        "skinAccent": accent,
        "skinBgColor": switch.skin_bg_color.unwrap_or(bg),
    })
}

/// 某预设在某基底（深 / 浅）下的出厂底色。
fn skin_matrix_preset_base(preset: &str, base: &str) -> Value {
    let tone = if base == "light" {
        SkinTone::Light
    } else {
        SkinTone::Dark
    };
    json!({
        "skinPreset": preset,
        "skinBase": base,
        "skinBgColor": preset_bg_color(preset, tone),
    })
}

/// 补丁再压一个 `overlayOpacity`（只影响悬浮层那套的 `panelAlpha`）。
fn skin_matrix_opacity(mut patch: Value, opacity: f64) -> Value {
    patch["overlayOpacity"] = json!(opacity);
    patch
}

/// 对比度检查实际喂进注入器的设置（`contrast/*`）：组合矩阵用的是出厂强调色 / 出厂底色，覆盖不到
/// 「画廊点预设再切基底」与 .4 / .85 / .6 这几档不透明度，这里单独列出。
fn skin_matrix_contrast_cases() -> Vec<SkinMatrixCase> {
    let mut out: Vec<SkinMatrixCase> = Vec::new();
    // 画廊点预设再切基底：全屏层 / 独立窗，注入不透明度 .94
    for (preset, next, system_light) in [
        ("slate", "light", false),
        ("slate", "auto", true),
        ("ivory", "dark", false),
        ("ivory", "auto", false),
        ("slate", "dark", false),
        ("ivory", "light", false),
    ] {
        let scheme = if system_light { "sysLight" } else { "sysDark" };
        out.push((
            format!("contrast/panelTone/{preset}-to-{next}/{scheme}"),
            skin_matrix_opacity(skin_matrix_picked(preset, next, system_light), 0.94),
        ));
    }
    // 独立窗：象牙 → 深色 / 跟随系统（系统深色），与不回退的「石板浅色 + 出厂底色」，注入 .85
    for next in ["dark", "auto"] {
        out.push((
            format!("contrast/soloTile/ivory-to-{next}/sysDark"),
            skin_matrix_opacity(skin_matrix_picked("ivory", next, false), 0.85),
        ));
    }
    out.push((
        "contrast/soloTile/slate/light/presetBg".to_string(),
        skin_matrix_opacity(skin_matrix_preset_base("slate", "light"), 0.85),
    ));
    // 暗行对比度：全部预设 × 深 / 浅（出厂底色）× 滑杆下限 .4（出厂 .94 那一档即组合矩阵的 `<预设>/<基底>/presetBg`）
    for p in PRESET_IDS {
        for b in ["dark", "light"] {
            out.push((
                format!("contrast/dimRows/{p}/{b}/opacity0.4"),
                skin_matrix_opacity(skin_matrix_preset_base(p, b), 0.4),
            ));
        }
    }
    // 注入器：出厂 .85、强调色 #1e9e5a × .85 / .6、高级层「名义浅基底 + 深底色」/「名义深基底 + 浅底色」
    out.push((
        "contrast/inject/factory".to_string(),
        json!({ "overlayOpacity": 0.85 }),
    ));
    out.push((
        "contrast/inject/accent".to_string(),
        json!({ "skinAccent": "#1e9e5a", "overlayOpacity": 0.85 }),
    ));
    out.push((
        "contrast/inject/accent/opacity0.6".to_string(),
        json!({ "skinAccent": "#1e9e5a", "overlayOpacity": 0.6 }),
    ));
    for (tag, base, color) in [
        ("lightBase-darkBg", "light", "#161820"),
        ("darkBase-lightBg", "dark", "#f5f5f8"),
    ] {
        out.push((
            format!("contrast/inject/adv-{tag}"),
            json!({
                "skinAdvancedJson": json!({ "base": base, "surface": { "baseColor": color } }).to_string(),
                "overlayOpacity": 0.85,
            }),
        ));
    }
    out
}

/// 组数随预设列表扩展，其余组合固定；名字两两不同（按名字报错，重名会让失败定位到错的那一组），补丁都是对象；
/// 对比度用例一律以 `contrast/` 起头，与组合矩阵的名字区分开。
#[test]
fn skin_matrix_cases_match_acceptance_harness() {
    let harness = skin_matrix_harness_cases();
    let contrast = skin_matrix_contrast_cases();
    assert_eq!(harness.len(), 26 * PRESET_IDS.len() + 24);
    assert_eq!(contrast.len(), 2 * PRESET_IDS.len() + 14);
    let mut seen = BTreeSet::new();
    for (name, patch) in harness.iter().chain(&contrast) {
        assert!(seen.insert(name.as_str()), "皮肤矩阵用例重名：{name}");
        assert!(patch.is_object(), "{name}：补丁不是对象");
    }
    assert!(
        contrast
            .iter()
            .all(|(name, _)| name.starts_with("contrast/")),
        "对比度补的输入一律以 contrast/ 起头（与 harness 的名字区分开）"
    );
}
