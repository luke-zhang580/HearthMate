//! 默认皮肤、九个内置预设、语义层表与局内 alpha 钳制（TS `skin.ts`「语义层表 / 默认皮肤 / 职业色 /
//! 局内钳制」段）。

use std::sync::OnceLock;

use super::{
    SkinAccent, SkinColor, SkinImage, SkinJson, SkinMotion, SkinOverlay, SkinSemantic, SkinShape,
    SkinStatus, SkinSurface, SkinText, SkinTone, TileShadow, SKIN_SCHEMA_VERSION,
};
use crate::types::{SkinBgFit, SkinClassScheme, SkinSemanticScheme};

/* ═══════════════════════ 语义层表 ═══════════════════════ */

/// §3.1 职业色：WoW 表。
const CLASS_COLORS_WOW: [(&str, &str); 12] = [
    ("MAGE", "#69ccf0"),
    ("HUNTER", "#abd473"),
    ("PALADIN", "#f58cba"),
    ("WARRIOR", "#c79c6e"),
    ("DRUID", "#ff7d0a"),
    ("PRIEST", "#d8d8d8"),
    ("ROGUE", "#fff569"),
    ("SHAMAN", "#3f8fe6"),
    ("WARLOCK", "#9482c9"),
    ("DEMONHUNTER", "#a330c9"),
    ("DEATHKNIGHT", "#c41f3b"),
    ("NEUTRAL", "#7f8fa6"),
];

/// §3.1 职业色：卡框表。
const CLASS_COLORS_FRAME: [(&str, &str); 12] = [
    ("MAGE", "#4f8fd6"),
    ("HUNTER", "#3f8f45"),
    ("PALADIN", "#e2b53a"),
    ("WARRIOR", "#c23b34"),
    ("DRUID", "#9c6b3d"),
    ("PRIEST", "#cfd6dc"),
    ("ROGUE", "#7b7f8a"),
    ("SHAMAN", "#4d5fc2"),
    ("WARLOCK", "#8a5aa8"),
    ("DEMONHUNTER", "#4d9a3a"),
    ("DEATHKNIGHT", "#5a8fb3"),
    ("NEUTRAL", "#8e8e93"),
];

/// §3.1 浅色基底下 WoW 表的自动深化（只列有值的）。
const CLASS_COLORS_LIGHT: [(&str, &str); 5] = [
    ("MAGE", "#2f8fc4"),
    ("HUNTER", "#5e9a2f"),
    ("PALADIN", "#d66b9d"),
    ("PRIEST", "#8f99a6"),
    ("ROGUE", "#b8a52e"),
];

/// 某方案的职业色表（TS `CLASS_COLORS[scheme]`，键为大写职业名）。
#[must_use]
pub fn class_colors(scheme: SkinClassScheme) -> &'static [(&'static str, &'static str)] {
    match scheme {
        SkinClassScheme::Wow => &CLASS_COLORS_WOW,
        SkinClassScheme::Frame => &CLASS_COLORS_FRAME,
    }
}

fn lookup(table: &[(&'static str, &'static str)], key: &str) -> Option<&'static str> {
    table.iter().find(|(k, _)| *k == key).map(|(_, v)| *v)
}

/// 某职业在当前方案 / 基底下的颜色（§3.1；浅色基底只深化 WoW 表；未知职业回中立色）。
#[must_use]
pub fn class_color(klass: &str, scheme: SkinClassScheme, base: SkinTone) -> &'static str {
    let key = if klass.is_empty() {
        "NEUTRAL".to_string()
    } else {
        klass.to_uppercase()
    };
    if scheme == SkinClassScheme::Wow && base == SkinTone::Light {
        if let Some(c) = lookup(&CLASS_COLORS_LIGHT, &key) {
            return c;
        }
    }
    let table = class_colors(scheme);
    lookup(table, &key)
        .or_else(|| lookup(table, "NEUTRAL"))
        .unwrap_or("#7f8fa6")
}

/// 一套语义色方案（TS `SEMANTIC_SCHEMES[scheme]`）；`warn` 有值表示该方案下 warn 必须换色。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SemanticSchemeColors {
    pub ok: &'static str,
    pub err: &'static str,
    pub sample: &'static str,
    pub warn: Option<&'static str>,
}

/// §3.8 默认 + 三套色盲方案。
#[must_use]
pub const fn semantic_scheme_colors(scheme: SkinSemanticScheme) -> SemanticSchemeColors {
    match scheme {
        SkinSemanticScheme::Default => SemanticSchemeColors {
            ok: "#6fb07a",
            err: "#d05a4e",
            sample: "#9a8fb0",
            warn: None,
        },
        SkinSemanticScheme::Deuteranopia => SemanticSchemeColors {
            ok: "#3a8dde",
            err: "#e07b1d",
            sample: "#a394c9",
            warn: Some("#f0d24a"),
        },
        SkinSemanticScheme::Tritanopia => SemanticSchemeColors {
            ok: "#2fa88f",
            err: "#e0457a",
            sample: "#a394c9",
            warn: None,
        },
        SkinSemanticScheme::HighContrast => SemanticSchemeColors {
            ok: "#5cf08a",
            err: "#ff6b6b",
            sample: "#ffd166",
            warn: Some("#ffa62b"),
        },
    }
}

/// §7.1-4 六个预校验强调色点（accent 被 hue 守卫吸附时只能落在这些点上）。
pub const ACCENT_POINTS: [&str; 6] = [
    "#3b8de0", "#30b0c7", "#2fa3a0", "#e0a13a", "#d94f9a", "#6a7fe0",
];

/// §2.1.3：accent 落进金 / 琥珀区时，warn 自动改橙。
pub const WARN_AMBER_FALLBACK: &str = "#e08a3c";

/// 琥珀回退时 warn 的 `-text` 派生（不走 textVariant）。
pub(crate) const WARN_AMBER_FALLBACK_TEXT: &str = "#f0a866";

/* ═══════════════════════ 默认皮肤 ═══════════════════════ */

/// 不带底图（`src` 空串；三处同值的色罩 / 模糊出厂值）。
pub(crate) fn no_image() -> SkinImage {
    SkinImage {
        src: String::new(),
        mask: 0.55,
        blur: 6.0,
        fit: SkinBgFit::Cover,
        position: "center".to_string(),
    }
}

/// 出厂皮肤「石板」（TS `DEFAULT_SKIN`）。
#[must_use]
pub fn default_skin() -> SkinJson {
    SkinJson {
        schema_version: SKIN_SCHEMA_VERSION,
        name: "slate".to_string(),
        description: String::new(),
        base: SkinTone::Dark,
        surface: SkinSurface {
            base_color: SkinColor::pair("#151517", "#f2f2f5"),
            sidebar_color: SkinColor::pair("#111113", "#e9e9ee"),
            elevated_color: SkinColor::pair("#1c1c1f", "#ffffff"),
            surface_rgb: "21 21 23".to_string(),
            line: SkinColor::pair("rgba(255,255,255,.08)", "rgba(0,0,0,.09)"),
            line_strong: SkinColor::pair("rgba(255,255,255,.14)", "rgba(0,0,0,.16)"),
            image: no_image(),
        },
        text: SkinText {
            primary: SkinColor::pair("#f2f2f4", "#1c1c1e"),
            // 浅色二 / 三级：.62 的三级字叠到卡片 / 侧栏 / 输入框上只有 4.41–4.47:1（D1-08），提到 .66；
            // 二级同步提到 .74。深色三级 .5 → .55：卡片里再叠一层卡片只有 4.39:1（IR2-E-03）
            secondary: SkinColor::pair("rgba(242,242,244,.64)", "rgba(28,28,30,.74)"),
            tertiary: SkinColor::pair("rgba(242,242,244,.55)", "rgba(28,28,30,.66)"),
            on_tile: SkinColor::single("#ffffff"),
            tile_shadow: TileShadow::Auto,
        },
        accent: SkinAccent {
            color: SkinColor::pair("#3b8de0", "#2468c4"),
            hover: SkinColor::pair("#5aa0e8", "#1f5cb0"),
            soft_pct: 14.0,
            line_pct: 45.0,
            text: SkinColor::pair("#8fbfef", "#1f5cb0"),
        },
        status: SkinStatus {
            ok: SkinColor::pair("#6fb07a", "#2e7a40"),
            warn: SkinColor::pair("#d9a441", "#93601a"),
            err: SkinColor::pair("#d05a4e", "#b5453a"),
            info: SkinColor::single(""),
            sample: SkinColor::pair("#9a8fb0", "#6f6390"),
            unknown: SkinColor::pair("#8a93a8", "#616875"),
        },
        overlay: SkinOverlay {
            surface_rgb: "15 16 22".to_string(),
            row_rgb: "35 36 43".to_string(),
            shade_rgb: "15 16 22".to_string(),
            blur: 14.0,
            saturate: 1.25,
            chip_alpha: 0.8,
            pop_alpha: 0.96,
            image: no_image(),
            stage_bg: "rgba(12,12,16,.82)".to_string(),
            mask_bg: "#1a1c22".to_string(),
        },
        shape: SkinShape {
            radius_xs: 4.0,
            radius_sm: 6.0,
            radius_md: 8.0,
            radius_lg: 12.0,
            radius_panel: 14.0,
        },
        motion: SkinMotion {
            fast: 120.0,
            base: 160.0,
            reduce: false,
        },
        semantic: SkinSemantic {
            class_scheme: SkinClassScheme::Wow,
            semantic_scheme: SkinSemanticScheme::Default,
        },
    }
}

/// 进程内共用的一份出厂皮肤（派生时反复取默认调色板，免得每次重建字符串）。
pub(crate) fn def() -> &'static SkinJson {
    static DEF: OnceLock<SkinJson> = OnceLock::new();
    DEF.get_or_init(default_skin)
}

/* ═══════════════════════ 内置预设 ═══════════════════════ */

/// §7.3 内置预设 id（顺序即预设画廊顺序）。
pub const PRESET_IDS: [&str; 12] = [
    "alabaster",
    "dusk",
    "linked",
    "slate",
    "ink",
    "charcoal-gold",
    "deep-sea",
    "ivory",
    "high-contrast",
    "colorblind",
    "streamer",
    "photo",
];

fn s(v: &str) -> String {
    v.to_string()
}

fn one(v: &str) -> SkinColor {
    SkinColor::single(v)
}

/// 内置预设 → 完整皮肤（TS `presetSkin`：只写与默认不同的部分，在默认皮肤上逐键覆盖）。
/// 未知 id 回默认皮肤。
#[must_use]
pub fn preset_skin(id: &str) -> SkinJson {
    let mut k = default_skin();
    match id {
        "alabaster" | "dusk" | "linked" => return design_skin(id, id != "dusk"),
        "slate" => k.name = s("slate"),
        "ink" => {
            k.name = s("ink");
            k.surface.base_color = one("#0f0f10");
            k.surface.sidebar_color = one("#0a0a0b");
            k.surface.surface_rgb = s("15 15 16");
            k.text.primary = one("#f7f7f5");
            k.accent.color = one("#e0a13a");
            k.overlay.surface_rgb = s("8 8 10");
        }
        "charcoal-gold" => {
            k.name = s("charcoal-gold");
            k.surface.base_color = one("#1a1614");
            k.surface.sidebar_color = one("#141110");
            k.surface.elevated_color = one("#221d1a");
            k.surface.surface_rgb = s("26 22 20");
            k.surface.line = one("rgba(255,238,220,.09)");
            k.text.primary = one("#f4ede4");
            k.accent.color = one("#e0a13a");
            k.overlay.surface_rgb = s("24 20 18");
            k.overlay.row_rgb = s("42 36 31");
            k.overlay.shade_rgb = s("24 20 18");
            k.semantic.class_scheme = SkinClassScheme::Frame;
        }
        "deep-sea" => {
            k.name = s("deep-sea");
            k.surface.base_color = one("#121722");
            k.surface.sidebar_color = one("#0e121a");
            k.surface.surface_rgb = s("18 23 34");
            k.accent.color = one("#3f9be8");
            k.overlay.surface_rgb = s("14 20 32");
            k.overlay.row_rgb = s("30 40 58");
            k.overlay.shade_rgb = s("14 20 32");
        }
        "ivory" => {
            k.name = s("ivory");
            k.base = SkinTone::Light;
            k.surface.base_color = one("#f2f2f5");
            k.surface.sidebar_color = one("#e9e9ee");
            k.surface.surface_rgb = s("246 246 249");
            k.text.tile_shadow = TileShadow::Off;
            k.accent.color = one("#2468c4");
            k.overlay.surface_rgb = s("244 244 248");
            k.overlay.row_rgb = s("232 232 238");
            k.overlay.shade_rgb = s("244 244 248");
        }
        "high-contrast" => {
            k.name = s("high-contrast");
            k.surface.base_color = one("#000000");
            k.surface.sidebar_color = one("#000000");
            k.surface.elevated_color = one("#1a1a1a");
            k.surface.surface_rgb = s("0 0 0");
            k.surface.line = one("rgba(255,255,255,.3)");
            k.surface.line_strong = one("rgba(255,255,255,.45)");
            k.text.primary = one("#ffffff");
            k.text.secondary = one("rgba(255,255,255,.8)");
            k.text.tertiary = one("rgba(255,255,255,.7)");
            k.accent.color = one("#4cc3ff");
            k.overlay.surface_rgb = s("0 0 0");
            k.overlay.row_rgb = s("26 26 26");
            k.overlay.shade_rgb = s("0 0 0");
            k.semantic.class_scheme = SkinClassScheme::Frame;
            k.semantic.semantic_scheme = SkinSemanticScheme::HighContrast;
        }
        "colorblind" => {
            k.name = s("colorblind");
            k.semantic.semantic_scheme = SkinSemanticScheme::Deuteranopia;
        }
        "streamer" => {
            k.name = s("streamer");
            k.overlay.blur = 0.0;
            k.overlay.saturate = 1.0;
            k.overlay.chip_alpha = 1.0;
            k.overlay.pop_alpha = 1.0;
        }
        "photo" => {
            k.name = s("photo");
            let img = SkinImage {
                src: s("asset:texture-1.jpg"),
                mask: 0.6,
                blur: 8.0,
                fit: SkinBgFit::Cover,
                position: s("center"),
            };
            k.surface.image = img.clone();
            k.overlay.image = img;
        }
        _ => {}
    }
    k
}

/// SCREENS v2 / prototype v2.2：C、E 共用结构，色板与卡图遮罩来自同一份定义。
/// 旧预设仍可恢复；linked 的主窗用 C，悬浮层在 vm::hosts 中选 E。
pub(super) fn design_skin(id: &str, light: bool) -> SkinJson {
    let mut k = default_skin();
    k.name = s(id);
    k.base = if light {
        SkinTone::Light
    } else {
        SkinTone::Dark
    };
    k.surface.base_color = SkinColor::pair("#181a20", "#f4f3ef");
    k.surface.sidebar_color = SkinColor::pair("#14161b", "#eceae3");
    k.surface.elevated_color = SkinColor::pair("#262a33", "#e5e2d9");
    k.surface.surface_rgb = s(if light { "250 249 245" } else { "24 26 32" });
    k.surface.line = SkinColor::pair("rgba(236,234,228,.075)", "rgba(26,25,23,.085)");
    k.surface.line_strong = SkinColor::pair("rgba(236,234,228,.15)", "rgba(26,25,23,.16)");
    k.text.primary = SkinColor::pair("#eceae4", "#1a1917");
    k.text.secondary = SkinColor::pair("#a8a59d", "#57544e");
    k.text.tertiary = SkinColor::pair("#9b9891", "#68645c");
    k.text.on_tile = k.text.primary.clone();
    k.accent.color = SkinColor::pair("#73a2cc", "#3568d4");
    k.accent.hover = SkinColor::pair("#8ab2d6", "#2d5cbe");
    k.accent.text = k.accent.color.clone();
    k.accent.soft_pct = if light { 11.0 } else { 15.0 };
    k.accent.line_pct = if light { 34.0 } else { 38.0 };
    k.status.ok = SkinColor::pair("#56b886", "#237b52");
    k.status.warn = SkinColor::pair("#d99b43", "#b87314");
    k.status.err = SkinColor::pair("#df6c6c", "#c43b3b");
    k.status.sample = SkinColor::pair("#a38ce0", "#7055b8");
    k.status.unknown = SkinColor::pair("#8a93a8", "#616875");
    k.overlay.surface_rgb = s(if light { "248 247 242" } else { "24 27 34" });
    k.overlay.row_rgb = s(if light { "255 255 255" } else { "34 38 48" });
    k.overlay.shade_rgb = k.overlay.row_rgb.clone();
    k.overlay.stage_bg = s(if light {
        "rgba(250,249,245,.94)"
    } else {
        "rgba(24,27,34,.93)"
    });
    k.overlay.pop_alpha = 0.98;
    k.shape.radius_panel = 12.0;
    k
}

/* ═══════════════════════ 局内钳制 ═══════════════════════ */

/// 悬浮层 `--panel-alpha` 的实际取值（§7.7 / §7.3）。
///
/// CSS 里的下限永远是字面 .4（§3.9 硬约束），浅色（≥ .55）/ 高对比（≥ .7）/ 主播干净（固定 1）的
/// 更高下限由这里钳；非有限值回默认 .86。`base` 传面板面明暗（[`super::tile_surface_tone`]）。
#[must_use]
pub fn clamp_panel_alpha(opacity: f64, preset: &str, base: SkinTone) -> f64 {
    let floor = match preset {
        "streamer" => return 1.0,
        "high-contrast" => 0.7,
        _ if base == SkinTone::Light => 0.55,
        _ => 0.4,
    };
    let v = if opacity.is_finite() { opacity } else { 0.86 };
    v.clamp(floor, 1.0)
}
