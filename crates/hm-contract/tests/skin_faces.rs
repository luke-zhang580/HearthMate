//! 主窗护栏必须评价实际输出承载面；覆盖窗使用独立的派生口径。

use hm_contract::skin::{
    contrast, derive_simple, over, parse_color, preset_bg_color, resolved_surface_tone,
    skin_to_css_vars, Rgb, SkinColor, SkinHost, SkinJson, SkinSettings, SkinTone, SkinVars,
};
use hm_contract::types::SkinBase;

fn color(value: &str) -> Rgb {
    parse_color(value).unwrap_or_else(|| panic!("不是颜色：{value}"))
}

fn skin(preset: &str, light: bool, soft_pct: f64, custom_bg: bool) -> SkinJson {
    let tone = if light {
        SkinTone::Light
    } else {
        SkinTone::Dark
    };
    let mut s = derive_simple(
        &SkinSettings {
            skin_preset: preset.to_owned(),
            skin_base: if light {
                SkinBase::Light
            } else {
                SkinBase::Dark
            },
            skin_bg_color: if custom_bg {
                if light { "#efe7d5" } else { "#202632" }.to_owned()
            } else {
                preset_bg_color(preset, tone).to_owned()
            },
            skin_accent: String::new(),
            ..SkinSettings::default()
        },
        light,
    );
    s.accent.soft_pct = soft_pct;
    s
}

fn main_faces(skin: &SkinJson, vars: &SkinVars) -> Vec<Rgb> {
    let base = color(&vars["--hm-base"]);
    let sidebar = color(&vars["--hm-base-sidebar"]);
    let light = resolved_surface_tone(skin) == SkinTone::Light;
    // 非 design 主题从当前 tokens.css 的 data-base 规则取得薄层。
    // design 主题必须优先使用真实输出的实底，而不能沿用这个回退模型。
    let card = color(vars.get("--hm-surface-1").map_or(
        if light {
            "rgba(0,0,0,.035)"
        } else {
            "rgba(255,255,255,.045)"
        },
        String::as_str,
    ));
    let input = color(vars.get("--hm-surface-3").map_or(
        if light {
            "rgba(0,0,0,.05)"
        } else {
            "rgba(0,0,0,.28)"
        },
        String::as_str,
    ));
    let card_face = over(card, base);
    vec![
        base,
        sidebar,
        card_face,
        over(input, base),
        over(card, card_face),
    ]
}

fn assert_main_text_faces(skin: &SkinJson, label: &str) {
    let vars = skin_to_css_vars(skin, SkinHost::Main, None);
    for key in ["--hm-text-2", "--hm-text-3"] {
        for (i, face) in main_faces(skin, &vars).into_iter().enumerate() {
            let ratio = contrast(color(&vars[key]), face);
            assert!(ratio >= 4.5, "{label} {key} face {i}: {ratio:.8}:1");
        }
    }
}

fn assert_main_accent_faces(skin: &SkinJson, label: &str) {
    let vars = skin_to_css_vars(skin, SkinHost::Main, None);
    let accent = color(&vars["--hm-accent"]);
    let faces = main_faces(skin, &vars);
    for (i, face) in faces.into_iter().enumerate() {
        let direct = contrast(accent, face);
        assert!(direct >= 3.0, "{label} accent face {i}: {direct:.8}:1");
        // 输出 soft token 的颜色必须就是最终 accent；改色后重算这个背景。
        let expected = format!(
            "color-mix(in srgb, {} {}%, transparent)",
            vars["--hm-accent"], skin.accent.soft_pct
        );
        assert_eq!(vars["--hm-accent-soft"], expected);
        let soft_face = over(
            accent.with_alpha(accent.a * skin.accent.soft_pct / 100.0),
            face,
        );
        let ratio = contrast(accent, soft_face);
        assert!(ratio >= 3.0, "{label} accent-soft face {i}: {ratio:.8}:1");
    }
}

#[test]
fn translucent_text_checks_the_emitted_design_input_face() {
    let mut s = skin("dusk", false, 15.0, false);
    s.text.secondary = SkinColor::single("rgba(236,234,228,.55)");
    s.text.tertiary = s.text.secondary.clone();
    let vars = skin_to_css_vars(&s, SkinHost::Main, None);
    assert_eq!(vars["--hm-surface-3"], "#2b303b");
    assert_main_text_faces(&s, "dusk translucent custom text");
}

#[test]
fn accent_checks_its_emitted_soft_background_at_the_allowed_upper_bound() {
    let mut s = skin("alabaster", true, 40.0, false);
    s.accent.color = SkinColor::single("#3568d4");
    assert_main_accent_faces(&s, "alabaster softPct=40");
}

#[test]
fn design_presets_cover_both_tones_soft_bounds_and_user_overrides() {
    for preset in ["alabaster", "dusk", "linked"] {
        for light in [false, true] {
            for custom_bg in [false, true] {
                for soft in [4.0, 15.0, 40.0] {
                    let mut s = skin(preset, light, soft, custom_bg);
                    let text = if light {
                        "rgba(26,25,23,.55)"
                    } else {
                        "rgba(236,234,228,.55)"
                    };
                    s.text.secondary = SkinColor::single(text);
                    s.text.tertiary = SkinColor::single(text);
                    s.accent.color = SkinColor::single(if light { "#3568d4" } else { "#73a2cc" });
                    let label = format!("{preset}/{light}/{custom_bg}/{soft}");
                    assert_main_text_faces(&s, &label);
                    assert_main_accent_faces(&s, &label);
                }
            }
        }
    }
}

#[test]
fn ordinary_themes_keep_the_thin_layer_fallback() {
    for (preset, light) in [("slate", false), ("ivory", true)] {
        let s = skin(preset, light, 4.0, false);
        let vars = skin_to_css_vars(&s, SkinHost::Main, None);
        assert!(!vars.contains_key("--hm-surface-1"));
        assert!(!vars.contains_key("--hm-surface-3"));
        assert_main_text_faces(&s, preset);
        assert_main_accent_faces(&s, preset);
    }
}

#[test]
fn translucent_accent_is_checked_as_the_emitted_color() {
    for light in [false, true] {
        for alpha in [0.7, 0.8, 0.9] {
            for soft in [4.0, 15.0, 40.0] {
                let mut s = skin("linked", light, soft, false);
                s.accent.color = SkinColor::single(&format!(
                    "rgba({},{},{},{alpha})",
                    if light { 53 } else { 115 },
                    if light { 104 } else { 162 },
                    if light { 212 } else { 204 },
                ));
                assert_main_accent_faces(&s, &format!("alpha/{light}/{alpha}/{soft}"));
            }
        }
    }
}

#[test]
fn actual_background_tone_controls_faces_when_nominal_base_is_opposite() {
    for preset in ["alabaster", "dusk", "linked", "slate", "ivory"] {
        for actual_light in [false, true] {
            let mut s = skin(preset, actual_light, 40.0, true);
            s.base = if actual_light {
                SkinTone::Dark
            } else {
                SkinTone::Light
            };
            assert_eq!(resolved_surface_tone(&s) == SkinTone::Light, actual_light);
            let text = if actual_light {
                "rgba(26,25,23,.55)"
            } else {
                "rgba(236,234,228,.55)"
            };
            s.text.secondary = SkinColor::single(text);
            s.text.tertiary = SkinColor::single(text);
            assert_main_text_faces(&s, &format!("opposite/{preset}/{actual_light}"));
            assert_main_accent_faces(&s, &format!("opposite/{preset}/{actual_light}"));
        }
    }
}

/// 仅当本轮 runner 指定独占路径时导出对拍输入；不写仓库夹具或金标。
#[test]
fn export_skin_host_matrix_for_independent_before_after_comparison() {
    let Ok(path) = std::env::var("HM_F41_EXPORT") else {
        return;
    };
    let mut rows = Vec::new();
    for preset in ["alabaster", "dusk", "linked", "slate", "ivory"] {
        for light in [false, true] {
            for custom_bg in [false, true] {
                for soft in [4.0, 15.0, 40.0] {
                    for variant in ["default", "translucent", "opposite"] {
                        let mut s = skin(preset, light, soft, custom_bg);
                        if variant == "translucent" {
                            let text = if light {
                                "rgba(26,25,23,.55)"
                            } else {
                                "rgba(236,234,228,.55)"
                            };
                            s.text.secondary = SkinColor::single(text);
                            s.text.tertiary = SkinColor::single(text);
                            s.accent.color = SkinColor::single(if light {
                                "rgba(53,104,212,.8)"
                            } else {
                                "rgba(115,162,204,.8)"
                            });
                        }
                        if variant == "opposite" {
                            s.base = if light {
                                SkinTone::Dark
                            } else {
                                SkinTone::Light
                            };
                        }
                        rows.push(serde_json::json!({
                            "case": format!("{preset}/{light}/{custom_bg}/{soft}/{variant}"),
                            "main": skin_to_css_vars(&s, SkinHost::Main, None),
                            "overlay": skin_to_css_vars(&s, SkinHost::Overlay, None),
                            "solo": skin_to_css_vars(&s, SkinHost::Solo, None),
                        }));
                    }
                }
            }
        }
    }
    std::fs::write(
        path,
        serde_json::to_vec_pretty(&rows).expect("serialize matrix"),
    )
    .expect("write explicit independent output");
}
