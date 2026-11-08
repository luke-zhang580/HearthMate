//! 皮肤：主窗 / 悬浮层的令牌表，以及系统切到浅色时的那一套。

use hm_contract::skin::{
    SkinClassScheme, SkinFrameVM, SkinHostsVM, SkinSemanticScheme, SkinTone, SkinVM,
};

use super::map;

pub(super) fn skin() -> SkinFrameVM {
    SkinFrameVM {
        main: skin_vm_main(),
        overlay: skin_vm_overlay(),
        auto_light: Some(SkinHostsVM {
            main: skin_vm_main(),
            overlay: skin_vm_overlay(),
        }),
    }
}

fn skin_vm_main() -> SkinVM {
    SkinVM {
        css_vars: map([
            ("--hm-base", "#151517".into()),
            ("--hm-accent", "#3b8de0".into()),
        ]),
        base: SkinTone::Dark,
        tile_tone: SkinTone::Dark,
        class_scheme: SkinClassScheme::Wow,
        semantic_scheme: SkinSemanticScheme::Default,
        panel_alpha: Some(0.9),
    }
}

fn skin_vm_overlay() -> SkinVM {
    SkinVM {
        css_vars: map([
            ("--hm-surface-rgb", "15 16 22".into()),
            ("--hm-panel-image", "none".into()),
        ]),
        base: SkinTone::Dark,
        tile_tone: SkinTone::Light,
        class_scheme: SkinClassScheme::Frame,
        semantic_scheme: SkinSemanticScheme::Deuteranopia,
        panel_alpha: Some(0.94),
    }
}
