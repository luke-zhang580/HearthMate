//! 简单层（设置 → 外观）→ 完整皮肤，以及「基底与底色同档」（D2-01）的几处派生（TS `skin.ts`
//! 「简单层 → SkinJson」「基底与底色同档」两段）。

use super::color::{js_clamp, rgb_to_hex};
use super::presets::{def, no_image, preset_skin, PRESET_IDS};
use super::{
    is_color, parse_color, resolve_color, tone_of, SkinColor, SkinColorPair, SkinImage, SkinJson,
    SkinTone,
};
use crate::types::{
    AppSettings, SkinBase, SkinBgFit, SkinBgMode, SkinClassScheme, SkinSemanticScheme,
};

/// `auto` → 按系统偏好落档；其余原样返回（幂等，可重复调用；TS `resolveSkinBase`）。
#[must_use]
pub const fn resolve_skin_base(value: SkinBase, prefers_light: bool) -> SkinTone {
    match value {
        SkinBase::Dark => SkinTone::Dark,
        SkinBase::Light => SkinTone::Light,
        SkinBase::Auto => {
            if prefers_light {
                SkinTone::Light
            } else {
                SkinTone::Dark
            }
        }
    }
}

/// [`derive_simple`] 需要的设置切片：12 个 `skin*` 设置键（TS `SkinSettings`）。
///
/// `Default` = 出厂值（TS `SKIN_SETTING_DEFAULTS`，与 `AppSettings::default()` 的皮肤段同值）。
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SkinSettings {
    pub skin_preset: String,
    pub skin_base: SkinBase,
    pub skin_bg_mode: SkinBgMode,
    pub skin_bg_color: String,
    pub skin_bg_image: String,
    pub skin_bg_mask: f64,
    pub skin_bg_blur: f64,
    pub skin_bg_fit: SkinBgFit,
    pub skin_accent: String,
    pub skin_class_scheme: SkinClassScheme,
    pub skin_semantic_scheme: SkinSemanticScheme,
    pub skin_advanced_json: String,
}

impl Default for SkinSettings {
    fn default() -> Self {
        SkinSettings {
            skin_preset: "linked".to_string(),
            skin_base: SkinBase::Light,
            skin_bg_mode: SkinBgMode::Color,
            skin_bg_color: "#f4f3ef".to_string(),
            skin_bg_image: String::new(),
            skin_bg_mask: 0.55,
            skin_bg_blur: 6.0,
            skin_bg_fit: SkinBgFit::Cover,
            skin_accent: "#3568d4".to_string(),
            skin_class_scheme: SkinClassScheme::Wow,
            skin_semantic_scheme: SkinSemanticScheme::Default,
            skin_advanced_json: "{}".to_string(),
        }
    }
}

impl SkinSettings {
    /// 从整份设置里抄出 12 个 `skin*` 键（`hm-ui` 设置页预览用；宿主从设置分片 JSON 取，见
    /// `hm_app::skin_vm`）。
    #[must_use]
    pub fn from_settings(s: &AppSettings) -> SkinSettings {
        SkinSettings {
            skin_preset: s.skin_preset.clone(),
            skin_base: s.skin_base,
            skin_bg_mode: s.skin_bg_mode,
            skin_bg_color: s.skin_bg_color.clone(),
            skin_bg_image: s.skin_bg_image.clone(),
            skin_bg_mask: s.skin_bg_mask,
            skin_bg_blur: s.skin_bg_blur,
            skin_bg_fit: s.skin_bg_fit,
            skin_accent: s.skin_accent.clone(),
            skin_class_scheme: s.skin_class_scheme,
            skin_semantic_scheme: s.skin_semantic_scheme,
            skin_advanced_json: s.skin_advanced_json.clone(),
        }
    }

    /// 简单层用的预设 id：用户槽（`custom:<id>`）的简单层打底是「石板」。
    fn base_preset(&self) -> &str {
        if self.skin_preset.starts_with("custom:") {
            "slate"
        } else {
            &self.skin_preset
        }
    }
}

/// 简单层 → 完整皮肤（TS `deriveSimple`）。
///
/// 顺序：内置预设打底 → 简单层控件覆盖（§7.1 / §7.8 三层回退的前两层；高级层 JSON 由调用方再经
/// [`super::validate_skin_str`] 覆盖）。`prefers_light` 只在 `skin_base == Auto` 时用得上；宿主与纯函数
/// 测试读不到系统偏好时传 `false`（按深色算）。
///
/// 底色与基底必须同档（D2-01）。纯色背景与基底明暗相反时分两种：出厂底色（设置默认 `#151517`、
/// 任一预设在任一侧的默认）= 用户没动过，让位给基底；用户自己挑的底色 = 明确意图，底色说了算，
/// 整套调色板跟着它的明暗走。
#[must_use]
pub fn derive_simple(s: &SkinSettings, prefers_light: bool) -> SkinJson {
    let mut skin = preset_skin(s.base_preset());
    let mut base = resolve_skin_base(s.skin_base, prefers_light);
    let bg_color = if s.skin_bg_mode == SkinBgMode::Color && is_color(&s.skin_bg_color) {
        s.skin_bg_color.as_str()
    } else {
        ""
    };
    let mut use_bg = !bg_color.is_empty();
    let bg_tone = if bg_color.is_empty() {
        None
    } else {
        tone_of(bg_color)
    };
    if let Some(tone) = bg_tone.filter(|t| *t != base) {
        if is_factory_bg_color(bg_color) {
            use_bg = false;
        } else {
            base = tone;
        }
    }
    skin.base = base;
    // 新主题的面板、舞台也随基底切换，避免浅色正文配深色舞台。
    if matches!(s.base_preset(), "alabaster" | "dusk" | "linked") {
        skin = super::presets::design_skin(s.base_preset(), base == SkinTone::Light);
    } else {
        fit_palette_to_base(&mut skin);
    }
    skin.semantic.class_scheme = s.skin_class_scheme;
    skin.semantic.semantic_scheme = s.skin_semantic_scheme;
    if is_color(&s.skin_accent) {
        skin.accent.color = SkinColor::Single(s.skin_accent.clone());
        // 简单层改强调色时，hover / text 交给派生逻辑重算
        skin.accent.hover = SkinColor::single("");
        skin.accent.text = SkinColor::single("");
    }
    if s.skin_bg_mode == SkinBgMode::Color {
        if use_bg {
            skin.surface.base_color = SkinColor::single(bg_color);
        }
        skin.surface.image = no_image();
        skin.overlay.image = no_image();
    } else if !s.skin_bg_image.is_empty() {
        let img = SkinImage {
            src: s.skin_bg_image.clone(),
            mask: js_clamp(s.skin_bg_mask, 0.3, 0.9),
            blur: js_clamp(s.skin_bg_blur, 0.0, 20.0),
            fit: s.skin_bg_fit,
            position: "center".to_string(),
        };
        skin.surface.image = img.clone();
        skin.overlay.image = img;
    }
    skin
}

/// 浅色基底下主窗面积色的 RGB 源（= tokens.css B 段 / 象牙预设）。
const LIGHT_SURFACE_RGB: &str = "246 246 249";

/// 单值的线色 / 字色只适合另一侧：主窗这一侧让位给默认，另一侧保留原值（O-06：舞台格恒深，按深色支取色）。
fn fit_other_side(cur: &SkinColor, dflt: &SkinColor, base: SkinTone) -> SkinColor {
    match cur {
        SkinColor::Single(v) if !v.is_empty() => {
            let own = Some(serde_json::Value::from(resolve_color(dflt, base, "")));
            let other = Some(serde_json::Value::from(v.as_str()));
            let (dark, light) = match base {
                SkinTone::Dark => (own, other),
                SkinTone::Light => (other, own),
            };
            SkinColor::Pair(SkinColorPair { dark, light })
        }
        _ => dflt.clone(),
    }
}

/// 预设里只写了一侧的颜色在对侧基底下不适用：回落到默认调色板在该侧的值（TS 私有 `fitPaletteToBase`）。
///
/// 面（底 / 侧栏 / 浮起面 / 面积 RGB）要与基底同档，画在面上的线与文字要与基底反档。成对颜色本来就按
/// 基底取，不受影响。
fn fit_palette_to_base(skin: &mut SkinJson) {
    let base = skin.base;
    let d = def();
    let surfaces: [(&mut SkinColor, &SkinColor); 3] = [
        (&mut skin.surface.base_color, &d.surface.base_color),
        (&mut skin.surface.sidebar_color, &d.surface.sidebar_color),
        (&mut skin.surface.elevated_color, &d.surface.elevated_color),
    ];
    for (cur, dflt) in surfaces {
        let tone = tone_of(&resolve_color(cur, base, ""));
        if tone.is_some_and(|t| t != base) {
            *cur = dflt.clone();
        }
    }
    let inked: [(&mut SkinColor, &SkinColor); 5] = [
        (&mut skin.surface.line, &d.surface.line),
        (&mut skin.surface.line_strong, &d.surface.line_strong),
        (&mut skin.text.primary, &d.text.primary),
        (&mut skin.text.secondary, &d.text.secondary),
        (&mut skin.text.tertiary, &d.text.tertiary),
    ];
    for (cur, dflt) in inked {
        if tone_of(&resolve_color(cur, base, "")) == Some(base) {
            *cur = fit_other_side(cur, dflt, base);
        }
    }
    let rgb_tone = tone_of(&skin.surface.surface_rgb);
    if rgb_tone.is_some_and(|t| t != base) {
        skin.surface.surface_rgb = match base {
            SkinTone::Light => LIGHT_SURFACE_RGB.to_string(),
            SkinTone::Dark => d.surface.surface_rgb.clone(),
        };
    }
}

/// 出厂底色集合（小写 `#rrggbb`）：设置默认值 + 每个内置预设在两侧的默认底色。
fn factory_bg_colors() -> Vec<String> {
    let mut set: Vec<String> = Vec::new();
    let mut add = |v: &str| {
        if let Some(c) = parse_color(v) {
            let hex = rgb_to_hex(c);
            if !set.contains(&hex) {
                set.push(hex);
            }
        }
    };
    add(&SkinSettings::default().skin_bg_color);
    for id in PRESET_IDS {
        match preset_skin(id).surface.base_color {
            SkinColor::Single(v) => add(&v),
            SkinColor::Pair(p) => {
                for side in [p.dark, p.light].into_iter().flatten() {
                    if let Some(v) = side.as_str() {
                        add(v);
                    }
                }
            }
        }
    }
    set
}

/// 这个背景色是不是「出厂的」——设置默认 `#151517`，或任一内置预设在任一侧的默认底色
/// （TS `isFactoryBgColor`）。用户没动过背景色时它只是某一侧的默认，基底换了就该让位（D2-01）。
#[must_use]
pub fn is_factory_bg_color(color: &str) -> bool {
    parse_color(color)
        .filter(|c| c.a >= 1.0)
        .is_some_and(|c| factory_bg_colors().contains(&rgb_to_hex(c)))
}

/// 某预设在某基底下的出厂底色（预设只写了对侧的底色时回落到默认调色板的该侧；TS `presetBgColor`）。
#[must_use]
pub fn preset_bg_color(preset: &str, base: SkinTone) -> String {
    let id = if preset.starts_with("custom:") {
        "slate"
    } else {
        preset
    };
    let mut skin = preset_skin(id);
    skin.base = base;
    fit_palette_to_base(&mut skin);
    resolve_color(
        &skin.surface.base_color,
        base,
        &SkinSettings::default().skin_bg_color,
    )
}

/// [`base_switch_patch`] 的结论：一定写 `skinBase`，必要时连同 `skinBgColor`。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BaseSwitchPatch {
    pub skin_base: SkinBase,
    pub skin_bg_color: Option<String>,
}

/// 设置页切「基底」时一并要写的键（D2-01；TS `baseSwitchPatch`）：当前背景色与新基底明暗相反时，
/// 连同背景色一起写成该预设在新基底下的底色。`auto` 按点下时的系统偏好落档。
#[must_use]
pub fn base_switch_patch(s: &SkinSettings, next: SkinBase, prefers_light: bool) -> BaseSwitchPatch {
    let base = resolve_skin_base(next, prefers_light);
    let tone = if is_color(&s.skin_bg_color) {
        tone_of(&s.skin_bg_color)
    } else {
        None
    };
    BaseSwitchPatch {
        skin_base: next,
        skin_bg_color: tone
            .is_some_and(|t| t != base)
            .then(|| preset_bg_color(&s.skin_preset, base)),
    }
}
