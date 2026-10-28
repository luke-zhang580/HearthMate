//! 覆盖窗卡名配对：独立行色、面板色和自定义文字不能产生不可读组合。

use hm_contract::skin::{
    contrast, parse_color, preset_skin, resolve_color, skin_to_css_vars, SkinColor, SkinHost,
    SkinTone, PRESET_IDS,
};

#[test]
fn overlay_names_keep_custom_rgb_and_pair_readable_opaque_backings() {
    let mut checked = 0;
    for preset in PRESET_IDS {
        for base in [SkinTone::Dark, SkinTone::Light] {
            // 118.6 与白字接近 4.5 边界，写成十六进制会取整为 119，必须按最终底色判。
            for row in ["0 0 0", "255 255 255", "119 119 119", "118.6 118.6 118.6"] {
                for surface in ["0 0 0", "255 255 255", "55 45 35", "240 240 245"] {
                    for custom in [None, Some("#1976d2"), Some("rgba(119,119,119,.1)")] {
                        let mut skin = preset_skin(preset);
                        skin.base = base;
                        skin.overlay.row_rgb = row.to_owned();
                        skin.overlay.surface_rgb = surface.to_owned();
                        if let Some(value) = custom {
                            skin.text.on_tile = SkinColor::single(value);
                        }
                        let original =
                            parse_color(&resolve_color(&skin.text.on_tile, base, "#fff"))
                                .expect("合法输入");
                        let overlay = skin_to_css_vars(&skin, SkinHost::Overlay, None);
                        assert_eq!(overlay, skin_to_css_vars(&skin, SkinHost::Solo, None));
                        let normal = parse_color(&overlay["--hm-text-on-tile"]).expect("卡名");
                        assert_eq!(
                            (normal.r, normal.g, normal.b),
                            (original.r, original.g, original.b)
                        );
                        assert!(normal.a >= original.a, "只在必要时提升 alpha");
                        for (text, bg) in [
                            ("--hm-text-on-tile", "--hm-tile-text-bg"),
                            ("--hm-tile-linked-text", "--hm-tile-linked-bg"),
                            ("--hm-tile-unknown-text", "--hm-tile-unknown-bg"),
                            ("--hm-tile-depleted-text", "--hm-tile-depleted-bg"),
                        ] {
                            let foreground = parse_color(&overlay[text]).expect("字色");
                            let background = parse_color(&overlay[bg]).expect("底片");
                            assert_eq!(background.a, 1.0);
                            assert!(
                                contrast(foreground, background) >= 4.5,
                                "{preset}/{base:?}/{row}/{surface}/{custom:?}/{text}: {} / {}",
                                overlay[text],
                                overlay[bg]
                            );
                            checked += 1;
                        }
                    }
                }
            }
        }
    }
    assert_eq!(checked, PRESET_IDS.len() * 2 * 4 * 4 * 3 * 4);
}

#[test]
fn readable_custom_text_keeps_alpha_and_row_background() {
    let mut skin = preset_skin("dusk");
    skin.overlay.row_rgb = "0 0 0".to_owned();
    skin.text.on_tile = SkinColor::single("rgba(255,200,100,.9)");
    let vars = skin_to_css_vars(&skin, SkinHost::Overlay, None);
    assert_eq!(vars["--hm-text-on-tile"], "rgba(255,200,100,.9)");
    assert_eq!(vars["--hm-tile-text-bg"], "#000000");
    let main = skin_to_css_vars(&skin, SkinHost::Main, None);
    assert!(!main.contains_key("--hm-tile-linked-text"));
}
