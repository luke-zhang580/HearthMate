//! 皮肤引擎（WASM 重写批 3，M-08；台账 `ir2/raw/C.md` §1.1 M-08 行 / §5.1 批 3 行）：**纯函数、无 IO**。
//!
//! 原在渲染层 `src/shared/skin.ts`（令牌取值见 UI-DESIGN-SPEC §2.1）：颜色解析 / 对比度 / 高级层 JSON 校验 /
//! 简单层 → 完整皮肤派生 / `--hm-*` 令牌表 / 内置预设 / 职业色 / 局内 alpha 钳制。下沉到这里之后：
//!
//! - **宿主**（`hm-app`，经 `hm_core::skin` 重导出）每次皮肤设置变化算一份 [`SkinFrameVM`]，随低频分片
//!   `skin` 下发（主窗 / 悬浮层各一套令牌表 + 宿主属性；基底「跟随系统」时另带系统浅色那一套）；
//!   `set-setting` 写 `skinAdvancedJson`、`skin-import` 读文件时用同一份 [`advanced_json_accepted`] 校验；
//! - **`hm-ui`**（wasm32，只依赖本 crate）的设置页皮肤编辑器直接调本模块做预览与回退原因行；
//! - TS 悬浮层改读 `SkinFrameVM`（下一包）之后，皮肤只剩这一份实现。
//!
//! 放在 `hm-contract` 的理由与 [`crate::deck_rules`] 相同：`hm-core` 带 ICU / regex 进不了 wasm。
//! 本模块只用 serde / serde_json / indexmap：TS 的三条颜色正则、`Number()` / `String(n)` / `Math.round`
//! 的口径在 `color` 子模块里手写等价实现（JS 语义垫片的取舍见那里的模块头）。
//!
//! # TS → Rust
//!
//! | TS（`src/shared/skin.ts`） | Rust |
//! | --- | --- |
//! | `SKIN_SCHEMA_VERSION` / `MAX_SKIN_JSON_BYTES` / `FILL_MIN_CONTRAST` | [`SKIN_SCHEMA_VERSION`] / [`MAX_SKIN_JSON_BYTES`] / [`FILL_MIN_CONTRAST`] |
//! | `SkinBase`（两档） / `SkinBaseSetting`（三档） | [`SkinTone`] / [`crate::types::SkinBase`] |
//! | `SkinColor` / `SkinImage` / `SkinJson` | [`SkinColor`] / [`SkinImage`] / [`SkinJson`]（分段结构体） |
//! | `SkinIssue` / `SKIN_ISSUE_CODES` | [`SkinIssue`] / [`SKIN_ISSUE_CODES`]（[`SkinIssueCode`]） |
//! | `SkinHost` | [`SkinHost`] |
//! | `resolveSkinBase` | [`resolve_skin_base`] |
//! | `parseColor` / `isColor` / `parseRgbTriple` | [`parse_color`] / [`is_color`] / [`parse_rgb_triple`] |
//! | `contrast` / `over` / `hueTooClose` | [`contrast`] / [`over`] / [`hue_too_close`] |
//! | `CLASS_COLORS` / `classColor` | [`class_colors`] / [`class_color`] |
//! | `SEMANTIC_SCHEMES` / `ACCENT_POINTS` / `WARN_AMBER_FALLBACK` | [`semantic_scheme_colors`] / [`ACCENT_POINTS`] / [`WARN_AMBER_FALLBACK`] |
//! | `DEFAULT_SKIN` / `PRESET_IDS` / `presetSkin` | [`default_skin`] / [`PRESET_IDS`] / [`preset_skin`] |
//! | `SkinSettings` / `SKIN_SETTING_DEFAULTS` | [`SkinSettings`]（`Default` 即出厂值） |
//! | `deriveSimple` | [`derive_simple`] |
//! | `isFactoryBgColor` / `presetBgColor` / `baseSwitchPatch` | [`is_factory_bg_color`] / [`preset_bg_color`] / [`base_switch_patch`] |
//! | `utf8Bytes` | `str::len`（Rust 字符串本身就是 UTF-8） |
//! | `resolveColor` | [`resolve_color`] |
//! | `validateSkin(string \| object, fallback)` | [`validate_skin_str`] / [`validate_skin_value`] |
//! | `resolvedSurfaceTone` / `tileSurfaceTone` | [`resolved_surface_tone`] / [`tile_surface_tone`] |
//! | `skinToCssVars` | [`skin_to_css_vars`] |
//! | `STAGE_STATUS_NAMES` | [`STAGE_STATUS_NAMES`] |
//! | `clampPanelAlpha` | [`clamp_panel_alpha`] |
//! | 渲染层注入器 `renderer/src/skin.ts` 的 `resolveSkin` + 宿主属性 | [`resolve_skin`] + [`skin_frame_vm`] |
//!
//! # 与 TS 有意不同的三处（都是 TS 的边角缺陷，产出只在畸形输入上不同）
//!
//! 1. `semantic.semanticScheme` 只认四个方案名。TS 用 `in SEMANTIC_SCHEMES` 判定，会把原型链上的
//!    `toString` / `constructor` 之类当成合法方案收下，随后令牌表整段错乱；
//! 2. `surface` / `semantic` 等分段写成非对象（字符串 / 数字）时按空对象处理。TS 在 `semantic` 是原始值时
//!    `'classColors' in "x"` 直接抛 `TypeError`；
//! 3. `jsonParse` 的 `why` 参数是 serde_json 的报错原文（行列号口径），不是 V8 的。

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// `AppSettings.skinBase`：基底明暗。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub enum SkinBase {
    #[default]
    #[serde(rename = "dark")]
    Dark,
    #[serde(rename = "light")]
    Light,
    /// 跟随系统深浅色，由渲染层在注入 token 前解析成 dark / light
    #[serde(rename = "auto")]
    Auto,
}

/// `AppSettings.skinBgMode`：背景是纯色还是图片。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub enum SkinBgMode {
    #[default]
    #[serde(rename = "color")]
    Color,
    #[serde(rename = "image")]
    Image,
}

/// `AppSettings.skinBgFit`：底图铺法。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub enum SkinBgFit {
    #[default]
    #[serde(rename = "cover")]
    Cover,
    #[serde(rename = "contain")]
    Contain,
    #[serde(rename = "tile")]
    Tile,
}

/// `AppSettings.skinClassScheme`：职业色表。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub enum SkinClassScheme {
    /// WoW 职业色
    #[default]
    #[serde(rename = "wow")]
    Wow,
    /// 卡框色
    #[serde(rename = "frame")]
    Frame,
}

/// `AppSettings.skinSemanticScheme`：色盲方案。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub enum SkinSemanticScheme {
    #[default]
    #[serde(rename = "default")]
    Default,
    #[serde(rename = "deuteranopia")]
    Deuteranopia,
    #[serde(rename = "tritanopia")]
    Tritanopia,
    #[serde(rename = "high-contrast")]
    HighContrast,
}

impl SkinBase {
    /// 线上名（= serde 名，设置补丁里写出的字面量）。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            SkinBase::Dark => "dark",
            SkinBase::Light => "light",
            SkinBase::Auto => "auto",
        }
    }
}

impl SkinBgMode {
    /// 线上名（= serde 名）。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            SkinBgMode::Color => "color",
            SkinBgMode::Image => "image",
        }
    }
}

impl SkinBgFit {
    /// 线上名（= serde 名）。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            SkinBgFit::Cover => "cover",
            SkinBgFit::Contain => "contain",
            SkinBgFit::Tile => "tile",
        }
    }
}

impl SkinClassScheme {
    /// 线上名（= serde 名）。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            SkinClassScheme::Wow => "wow",
            SkinClassScheme::Frame => "frame",
        }
    }
}

impl SkinSemanticScheme {
    /// 线上名（= serde 名）。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            SkinSemanticScheme::Default => "default",
            SkinSemanticScheme::Deuteranopia => "deuteranopia",
            SkinSemanticScheme::Tritanopia => "tritanopia",
            SkinSemanticScheme::HighContrast => "high-contrast",
        }
    }
}

mod color;
mod presets;
mod simple;
mod validate;
mod vars;
mod vm;

pub use color::{
    contrast, hue_too_close, is_color, luminance, over, parse_color, parse_rgb_triple, rgb_to_hex,
    Rgb,
};
pub use presets::{
    clamp_panel_alpha, class_color, class_colors, default_skin, preset_skin,
    semantic_scheme_colors, SemanticSchemeColors, ACCENT_POINTS, PRESET_IDS, WARN_AMBER_FALLBACK,
};
pub use simple::{
    base_switch_patch, derive_simple, is_factory_bg_color, preset_bg_color, resolve_skin_base,
    BaseSwitchPatch, SkinSettings,
};
pub use validate::{
    advanced_json_accepted, advanced_json_issues, validate_skin_str, validate_skin_value,
    SkinValidation,
};
pub use vars::{
    resolved_surface_tone, skin_to_css_vars, tile_surface_tone, FILL_MIN_CONTRAST,
    STAGE_STATUS_NAMES,
};
pub use vm::{resolve_skin, skin_frame_vm, skin_hosts_vm, SkinFrameVM, SkinHostsVM, SkinVM};

/// 高级层 JSON 的 schema 版本（高于它整份拒绝）。
pub const SKIN_SCHEMA_VERSION: i64 = 1;

/// 高级层 JSON 的体积上限（UTF-8 字节；宿主 `skinAdvancedJson` 设置键与 `skin-import` 同值）。
pub const MAX_SKIN_JSON_BYTES: usize = 64 * 1024;

/// `--hm-*` 令牌表：键 → 值，插入序 = TS `skinToCssVars` 的写入序。
pub type SkinVars = IndexMap<String, String>;

/* ═══════════════════════ 基底与宿主 ═══════════════════════ */

/// 确定的明暗两档（TS `SkinBase`；设置里带 `auto` 的三档是 [`crate::types::SkinBase`]）。
///
/// `SkinVM.base` / `SkinVM.tileTone` 的线上字面量即 `html[data-base]` / `html[data-tile-tone]` 的值。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub enum SkinTone {
    #[default]
    #[serde(rename = "dark")]
    Dark,
    #[serde(rename = "light")]
    Light,
}

impl SkinTone {
    /// 相对亮度 < .5 记深（TS 全文件同一口径）。
    #[must_use]
    pub fn of_rgb(c: Rgb) -> SkinTone {
        if luminance(c) < 0.5 {
            SkinTone::Dark
        } else {
            SkinTone::Light
        }
    }
}

/// [`skin_to_css_vars`] 的宿主：主窗 / 全屏悬浮层 / 独立面板窗。`Solo` 与 `Overlay` 同表，
/// 区别只在调用方是否额外钳 `--panel-alpha`（§7.7）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkinHost {
    Main,
    Overlay,
    Solo,
}

/* ═══════════════════════ SkinJson ═══════════════════════ */

/// 颜色值：字符串，或 `{ dark, light }` 成对对象（按基底取值；TS `SkinColor`）。
///
/// 成对对象的两侧原样留 JSON 值：TS 取值是 `pair.light ?? pair.dark`，一侧写成非字符串（如 `42`）
/// 时**不会**回落到另一侧、而是整体判非法——用 `Option<String>` 表达不了这一点。`None` 表示缺省或
/// `null`（`??` 的两种空值）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum SkinColor {
    Single(String),
    Pair(SkinColorPair),
}

/// [`SkinColor::Pair`] 的两侧。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct SkinColorPair {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dark: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub light: Option<Value>,
}

impl SkinColor {
    /// 单值颜色。
    #[must_use]
    pub fn single(s: &str) -> SkinColor {
        SkinColor::Single(s.to_string())
    }

    /// 两侧都写了的成对颜色。
    #[must_use]
    pub fn pair(dark: &str, light: &str) -> SkinColor {
        SkinColor::Pair(SkinColorPair {
            dark: Some(Value::from(dark)),
            light: Some(Value::from(light)),
        })
    }

    /// 是不是空串（TS 里 `''` 是唯一的假值颜色：`sidebarColor || baseColor`）。
    #[must_use]
    pub fn is_blank(&self) -> bool {
        matches!(self, SkinColor::Single(s) if s.is_empty())
    }

    /// 已通过 `pick_color` 的原始 JSON → 颜色（字符串原样、对象只留两侧）。
    pub(crate) fn from_raw(raw: &Value) -> Option<SkinColor> {
        match raw {
            Value::String(s) => Some(SkinColor::Single(s.clone())),
            Value::Object(m) => {
                let side = |k: &str| m.get(k).filter(|v| !v.is_null()).cloned();
                Some(SkinColor::Pair(SkinColorPair {
                    dark: side("dark"),
                    light: side("light"),
                }))
            }
            _ => None,
        }
    }
}

/// 底图层（§7.6）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkinImage {
    pub src: String,
    pub mask: f64,
    pub blur: f64,
    pub fit: SkinBgFit,
    pub position: String,
}

/// 主窗面。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkinSurface {
    pub base_color: SkinColor,
    pub sidebar_color: SkinColor,
    pub elevated_color: SkinColor,
    pub surface_rgb: String,
    pub line: SkinColor,
    pub line_strong: SkinColor,
    pub image: SkinImage,
}

/// 卡图行文字阴影：`auto` 跟随基底（深色双层阴影 / 浅色 none），`none` 关掉。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TileShadow {
    #[serde(rename = "auto")]
    Auto,
    #[serde(rename = "none")]
    Off,
}

/// 文字。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkinText {
    pub primary: SkinColor,
    pub secondary: SkinColor,
    pub tertiary: SkinColor,
    pub on_tile: SkinColor,
    pub tile_shadow: TileShadow,
}

/// 强调色。`hover` / `text` 写空串 = 交给派生逻辑。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkinAccent {
    pub color: SkinColor,
    pub hover: SkinColor,
    pub soft_pct: f64,
    pub line_pct: f64,
    pub text: SkinColor,
}

/// 状态六色。`info` 写空串 = 跟随强调色。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkinStatus {
    pub ok: SkinColor,
    pub warn: SkinColor,
    pub err: SkinColor,
    pub info: SkinColor,
    pub sample: SkinColor,
    pub unknown: SkinColor,
}

/// 悬浮层面。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkinOverlay {
    pub surface_rgb: String,
    pub row_rgb: String,
    pub shade_rgb: String,
    pub blur: f64,
    pub saturate: f64,
    pub chip_alpha: f64,
    pub pop_alpha: f64,
    pub image: SkinImage,
    pub stage_bg: String,
    pub mask_bg: String,
}

/// 圆角（px）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkinShape {
    pub radius_xs: f64,
    pub radius_sm: f64,
    pub radius_md: f64,
    pub radius_lg: f64,
    pub radius_panel: f64,
}

/// 动效（ms）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkinMotion {
    pub fast: f64,
    pub base: f64,
    pub reduce: bool,
}

/// 语义层（v1 只接受两个枚举，不接受任何 hex；§3.9 / §7.2）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkinSemantic {
    pub class_scheme: SkinClassScheme,
    pub semantic_scheme: SkinSemanticScheme,
}

/// 一份完整皮肤（TS `SkinJson`）。JSON 形状与 TS 相同（导出 / 另存的就是它）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkinJson {
    pub schema_version: i64,
    pub name: String,
    pub description: String,
    pub base: SkinTone,
    pub surface: SkinSurface,
    pub text: SkinText,
    pub accent: SkinAccent,
    pub status: SkinStatus,
    pub overlay: SkinOverlay,
    pub shape: SkinShape,
    pub motion: SkinMotion,
    pub semantic: SkinSemantic,
}

/* ═══════════════════════ 提示（D1-09） ═══════════════════════ */

/// 校验 / 守卫 / 兜底产生的提示码：渲染层按 `skin.issue.<code>` 取当前语言的模板格式化。
///
/// 线上字面量 = [`SkinIssueCode::as_str`]（r10-accept-fix4 起随 [`SkinIssueVM`] 进回包；TS 同名联合
/// `shared/skin.ts` 的 `SkinIssueCode` 与生成物逐值相同，由 skin.test 的 locale 对拍与本模块测试锁）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub enum SkinIssueCode {
    #[serde(rename = "imageSrc")]
    ImageSrc,
    #[serde(rename = "tooLarge")]
    TooLarge,
    #[serde(rename = "jsonParse")]
    JsonParse,
    #[serde(rename = "notObject")]
    NotObject,
    #[serde(rename = "schemaVersionInvalid")]
    SchemaVersionInvalid,
    #[serde(rename = "schemaVersionTooNew")]
    SchemaVersionTooNew,
    #[serde(rename = "badColor")]
    BadColor,
    #[serde(rename = "badRgbTriple")]
    BadRgbTriple,
    #[serde(rename = "maskOpaque")]
    MaskOpaque,
    #[serde(rename = "glassMinAlpha")]
    GlassMinAlpha,
    #[serde(rename = "motionReduce")]
    MotionReduce,
    #[serde(rename = "classScheme")]
    ClassScheme,
    #[serde(rename = "semanticScheme")]
    SemanticScheme,
    #[serde(rename = "v1SemanticOnly")]
    V1SemanticOnly,
    #[serde(rename = "unknownKeys")]
    UnknownKeys,
    #[serde(rename = "contrastFallback")]
    ContrastFallback,
    #[serde(rename = "warnAmber")]
    WarnAmber,
    #[serde(rename = "hueGuard")]
    HueGuard,
    #[serde(rename = "contrastFixed")]
    ContrastFixed,
}

/// 全部提示码（locale 覆盖面由测试对拍）。
pub const SKIN_ISSUE_CODES: [SkinIssueCode; 19] = [
    SkinIssueCode::ImageSrc,
    SkinIssueCode::TooLarge,
    SkinIssueCode::JsonParse,
    SkinIssueCode::NotObject,
    SkinIssueCode::SchemaVersionInvalid,
    SkinIssueCode::SchemaVersionTooNew,
    SkinIssueCode::BadColor,
    SkinIssueCode::BadRgbTriple,
    SkinIssueCode::MaskOpaque,
    SkinIssueCode::GlassMinAlpha,
    SkinIssueCode::MotionReduce,
    SkinIssueCode::ClassScheme,
    SkinIssueCode::SemanticScheme,
    SkinIssueCode::V1SemanticOnly,
    SkinIssueCode::UnknownKeys,
    SkinIssueCode::ContrastFallback,
    SkinIssueCode::WarnAmber,
    SkinIssueCode::HueGuard,
    SkinIssueCode::ContrastFixed,
];

impl SkinIssueCode {
    /// 线上 / locale 键里的写法（`skin.issue.<code>`）。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            SkinIssueCode::ImageSrc => "imageSrc",
            SkinIssueCode::TooLarge => "tooLarge",
            SkinIssueCode::JsonParse => "jsonParse",
            SkinIssueCode::NotObject => "notObject",
            SkinIssueCode::SchemaVersionInvalid => "schemaVersionInvalid",
            SkinIssueCode::SchemaVersionTooNew => "schemaVersionTooNew",
            SkinIssueCode::BadColor => "badColor",
            SkinIssueCode::BadRgbTriple => "badRgbTriple",
            SkinIssueCode::MaskOpaque => "maskOpaque",
            SkinIssueCode::GlassMinAlpha => "glassMinAlpha",
            SkinIssueCode::MotionReduce => "motionReduce",
            SkinIssueCode::ClassScheme => "classScheme",
            SkinIssueCode::SemanticScheme => "semanticScheme",
            SkinIssueCode::V1SemanticOnly => "v1SemanticOnly",
            SkinIssueCode::UnknownKeys => "unknownKeys",
            SkinIssueCode::ContrastFallback => "contrastFallback",
            SkinIssueCode::WarnAmber => "warnAmber",
            SkinIssueCode::HueGuard => "hueGuard",
            SkinIssueCode::ContrastFixed => "contrastFixed",
        }
    }
}

/// 提示参数值（TS `Record<string, string | number>` 的值；`n` 为数时渲染层走复数）。
///
/// 线上是裸数 / 裸串（`untagged`，TS `number | string`）。数按 serde_json 的 f64 口径写出（`64.0`），JS 读进来
/// 就是 `64`；Rust 渲染方（hm-ui）插值时须按 JS `String(n)` 口径格式化（`64`，不是 `64.0`）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[serde(untagged)]
pub enum SkinIssueParam {
    Num(f64),
    Text(String),
}

/// 一条提示：只有码与参数，人话由渲染层按 locale 拼（D1-09）。
#[derive(Debug, Clone, PartialEq)]
pub struct SkinIssue {
    pub code: SkinIssueCode,
    pub params: Vec<(&'static str, SkinIssueParam)>,
}

impl SkinIssue {
    pub(crate) fn bare(code: SkinIssueCode) -> SkinIssue {
        SkinIssue {
            code,
            params: Vec::new(),
        }
    }

    pub(crate) fn text(code: SkinIssueCode, key: &'static str, value: &str) -> SkinIssue {
        SkinIssue {
            code,
            params: vec![(key, SkinIssueParam::Text(value.to_string()))],
        }
    }

    pub(crate) fn num(code: SkinIssueCode, key: &'static str, value: f64) -> SkinIssue {
        SkinIssue {
            code,
            params: vec![(key, SkinIssueParam::Num(value))],
        }
    }

    /// 取一个参数。
    #[must_use]
    pub fn param(&self, key: &str) -> Option<&SkinIssueParam> {
        self.params.iter().find(|(k, _)| *k == key).map(|(_, v)| v)
    }

    /// 线上形状（[`SkinIssueVM`]）：参数按产出序；没有参数时 `params` 缺省（同 TS `issue(code)` 不带 `params`）。
    #[must_use]
    pub fn to_vm(&self) -> SkinIssueVM {
        SkinIssueVM {
            code: self.code,
            params: (!self.params.is_empty()).then(|| {
                self.params
                    .iter()
                    .map(|(k, v)| ((*k).to_string(), v.clone()))
                    .collect()
            }),
        }
    }
}

/// 一条皮肤提示的线上形状（TS `shared/skin.ts` 的 `SkinIssue`：`{ code, params? }`，结构上可直接喂给设置页的
/// `skinIssueText` / `renderSkinNotes`）。
///
/// 宿主皮肤闸的原因随回包下发（r10-accept-fix4 / R10-X1）：`skin-import` 的 `SkinImportReply.issues`、
/// `set-setting` 的 `IpcApplied.skinIssues`、`restore-prev-settings` 的 `RestorePrevSettingsReply.skinIssues`。
/// 渲染：模板键 `skin.issue.<code>`，变量即 `params`；`params.n` 为数时走复数（`fmtPlural`，英文 n = 1 取 `.one`）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(optional_fields))]
pub struct SkinIssueVM {
    /// 提示码：模板键 `skin.issue.<code>`
    pub code: SkinIssueCode,
    /// 模板变量（`{path}` / `{n}` / `{v}` …）；没有变量的码缺省
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub params: Option<IndexMap<String, SkinIssueParam>>,
}

/* ═══════════════════════ 取色 ═══════════════════════ */

/// 按基底取颜色字符串，非法（含成对对象那一侧非法）返回 `None`（TS 私有 `pickColor`）。
pub(crate) fn pick_color(c: &SkinColor, base: SkinTone) -> Option<&str> {
    match c {
        SkinColor::Single(s) => is_color(s).then_some(s.as_str()),
        SkinColor::Pair(p) => pick_pair(p.dark.as_ref(), p.light.as_ref(), base),
    }
}

/// 成对颜色取值：`light ? (light ?? dark) : (dark ?? light)`，结果须是合法颜色字符串。
fn pick_pair<'a>(
    dark: Option<&'a Value>,
    light: Option<&'a Value>,
    base: SkinTone,
) -> Option<&'a str> {
    let present = |v: Option<&'a Value>| v.filter(|v| !v.is_null());
    let v = match base {
        SkinTone::Light => present(light).or(present(dark)),
        SkinTone::Dark => present(dark).or(present(light)),
    };
    match v {
        Some(Value::String(s)) if is_color(s) => Some(s.as_str()),
        _ => None,
    }
}

/// 原始 JSON 值按 [`pick_color`] 的口径取色（高级层校验用：字符串或非数组对象）。
pub(crate) fn pick_color_raw(raw: &Value, base: SkinTone) -> Option<&str> {
    match raw {
        Value::String(s) => is_color(s).then_some(s.as_str()),
        Value::Object(m) => pick_pair(m.get("dark"), m.get("light"), base),
        _ => None,
    }
}

/// 取最终生效的颜色字符串（[`SkinColor`] → 字符串），非法时用 `fallback`（TS `resolveColor`）。
#[must_use]
pub fn resolve_color(c: &SkinColor, base: SkinTone, fallback: &str) -> String {
    pick_color(c, base).unwrap_or(fallback).to_string()
}

/// 颜色（或 `"r g b"` 三元组）的明暗档；解析不了返回 `None`（TS 私有 `toneOf`）。
pub(crate) fn tone_of(value: &str) -> Option<SkinTone> {
    let c = match parse_rgb_triple(value) {
        Some(triple) => color::triple_rgb(&triple, (0.0, 0.0, 0.0)),
        None => parse_color(value)?,
    };
    Some(SkinTone::of_rgb(c))
}

/// 宿主只读草稿求值与预设展示数据。渲染端仅消费 IPC DTO。
pub mod draft;

#[cfg(test)]
mod tests {
    use super::{SkinBase, SkinBgFit, SkinBgMode, SkinClassScheme, SkinSemanticScheme};

    fn assert_serde_name<T: serde::Serialize>(value: T, name: &str) {
        assert_eq!(
            serde_json::to_value(value).expect("序列化"),
            serde_json::json!(name),
            "{name}：as_str 与 serde 名不一致"
        );
    }

    /// 设置页写回补丁用的 `as_str` 逐变体等于 serde 序列化结果。
    #[test]
    fn setting_enums_as_str_is_the_serde_name() {
        for v in [SkinBase::Dark, SkinBase::Light, SkinBase::Auto] {
            assert_serde_name(v, v.as_str());
        }
        for v in [SkinBgMode::Color, SkinBgMode::Image] {
            assert_serde_name(v, v.as_str());
        }
        for v in [SkinBgFit::Cover, SkinBgFit::Contain, SkinBgFit::Tile] {
            assert_serde_name(v, v.as_str());
        }
        for v in [SkinClassScheme::Wow, SkinClassScheme::Frame] {
            assert_serde_name(v, v.as_str());
        }
        for v in [
            SkinSemanticScheme::Default,
            SkinSemanticScheme::Deuteranopia,
            SkinSemanticScheme::Tritanopia,
            SkinSemanticScheme::HighContrast,
        ] {
            assert_serde_name(v, v.as_str());
        }
    }
}
