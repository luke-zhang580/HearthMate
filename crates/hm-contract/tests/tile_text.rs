//! 覆盖窗卡名配对：独立行色、面板色和自定义文字不能产生不可读组合。

use hm_contract::skin::{
    contrast, over, parse_color, preset_skin, resolve_color, skin_to_css_vars, Rgb, SkinColor,
    SkinHost, SkinTone, PRESET_IDS,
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
fn excluded_names_remain_readable_after_grayscale_and_row_opacity() {
    let gray = |c: Rgb| {
        let value = c.r * 0.2126 + c.g * 0.7152 + c.b * 0.0722;
        Rgb::opaque(value, value, value)
    };
    for red in [0, 64, 128, 192, 255] {
        for green in [0, 64, 128, 192, 255] {
            for blue in [0, 64, 128, 192, 255] {
                for alpha in [0.1, 0.5, 1.0] {
                    for surface in ["0 0 0", "255 255 255", "118.6 118.6 118.6"] {
                        let mut skin = preset_skin("ivory");
                        skin.overlay.surface_rgb = surface.to_owned();
                        skin.text.tertiary =
                            SkinColor::single(&format!("rgba({red},{green},{blue},{alpha})"));
                        let vars = skin_to_css_vars(&skin, SkinHost::Overlay, None);
                        let source = parse_color(&vars["--hm-text-3"]).expect("三级字");
                        let fg = parse_color(&vars["--hm-tile-excluded-text"]).expect("排除字");
                        let bg = parse_color(&vars["--hm-tile-excluded-bg"]).expect("排除底片");
                        assert_eq!((source.r, source.g, source.b), (fg.r, fg.g, fg.b));
                        assert!(fg.a >= source.a);
                        assert_eq!(bg.a, 1.0);
                        for under in [Rgb::opaque(0.0, 0.0, 0.0), Rgb::opaque(255.0, 255.0, 255.0)]
                        {
                            let text = over(gray(over(fg, bg)).with_alpha(0.8), under);
                            let backing = over(gray(bg).with_alpha(0.8), under);
                            assert!(
                                contrast(text, backing) >= 3.0,
                                "{red}/{green}/{blue}/{alpha}/{surface}: {fg:?} / {bg:?}"
                            );
                        }
                    }
                }
            }
        }
    }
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
