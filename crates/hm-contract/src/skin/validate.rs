//! 高级层 JSON 校验（§7.2 / §7.8；TS `skin.ts`「校验」段的 `validateSkin`）。
//!
//! 三层回退：字段非法 → 回该字段默认（进 `errors`，整份 `ok = false`）；对比不足 → 同色相 L±20 → 回默认
//! （令牌表派生时处理，进 `warnings`）；`schemaVersion` 高于当前 → 整份拒绝。

use serde_json::{Map, Value};

use super::color::{is_js_integer, js_clamp, js_trim, utf16_len};
use super::presets::{def, default_skin};
use super::vars::skin_to_css_vars;
use super::{
    is_color, parse_color, parse_rgb_triple, pick_color_raw, SkinColor, SkinHost, SkinImage,
    SkinIssue, SkinIssueCode as Code, SkinJson, SkinTone, SkinVars, TileShadow,
    MAX_SKIN_JSON_BYTES, SKIN_SCHEMA_VERSION,
};
use crate::types::{SkinBgFit, SkinClassScheme, SkinSemanticScheme};

/// 校验结论（TS `SkinValidation`）。
#[derive(Debug, Clone, PartialEq)]
pub struct SkinValidation {
    pub ok: bool,
    /// 校验后的皮肤：非法字段已回落到 `fallback` 的值；整份拒绝时就是 `fallback`
    pub skin: SkinJson,
    /// 直接可注入的 `--hm-*` 表（主窗口径）
    pub tokens: SkinVars,
    pub warnings: Vec<SkinIssue>,
    pub errors: Vec<SkinIssue>,
    /// 被忽略的未知键数量（§7.2：未知键忽略并列出计数；未知子树只计一次、不下钻）
    pub unknown_keys: usize,
}

/// UTF-8 字节数（TS `utf8Bytes`：渲染层没有 `Buffer`，逐码点累计；Rust 字符串本身就是 UTF-8）。
#[must_use]
pub fn utf8_bytes(s: &str) -> usize {
    s.len()
}

/// 底图来源：`asset:` 随包只读图（TS `IMAGE_SRC_ASSET = /^asset:[A-Za-z0-9._-]{1,64}\.(?:png|jpg|jpeg|webp)$/`）。
fn is_asset_src(src: &str) -> bool {
    let Some(name) = src.strip_prefix("asset:") else {
        return false;
    };
    [".png", ".jpg", ".jpeg", ".webp"].iter().any(|ext| {
        name.strip_suffix(ext).is_some_and(|stem| {
            (1..=64).contains(&stem.len())
                && stem
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
        })
    })
}

/// `data:` 底图的体积上限（UTF-8 字节）。
const MAX_DATA_URI_BYTES: usize = 48 * 1024;

/// v1 明确不接受的语义层键（出现即忽略 + warn）。
const SEMANTIC_REJECTED: [&str; 6] = [
    "classColors",
    "rarity",
    "quality",
    "cost",
    "result",
    "runes",
];

/// 分段（`surface` / `text` …）：缺省 / `null` / 非对象一律当空对象（TS `o.x ?? {}` 后按属性读；
/// 非对象分段的差异见模块头「与 TS 有意不同」）。
fn section<'a>(o: &'a Map<String, Value>, key: &str) -> &'a Map<String, Value> {
    static EMPTY: std::sync::OnceLock<Map<String, Value>> = std::sync::OnceLock::new();
    match o.get(key) {
        Some(Value::Object(m)) => m,
        _ => EMPTY.get_or_init(Map::new),
    }
}

/// 未知键计数：`raw` 里 `reference` 没有的键各计一次；两边都有的键下钻（TS 私有 `countUnknown`）。
fn count_unknown(raw: &Value, reference: &Value) -> usize {
    let (Value::Object(raw), Value::Object(reference)) = (raw, reference) else {
        return 0;
    };
    raw.iter()
        .map(|(k, v)| match reference.get(k) {
            None => 1,
            Some(r) => count_unknown(v, r),
        })
        .sum()
}

/// 数值字段：是 JSON 数才夹进范围（TS `typeof x === 'number'` + `clamp`）。
fn num_field(m: &Map<String, Value>, key: &str, min: f64, max: f64) -> Option<f64> {
    m.get(key)
        .and_then(Value::as_f64)
        .map(|n| js_clamp(n, min, max))
}

/// 校验中的一份皮肤与收集到的提示。
struct Checked {
    skin: SkinJson,
    warnings: Vec<SkinIssue>,
    errors: Vec<SkinIssue>,
    unknown_keys: usize,
}

impl Checked {
    /// 颜色字段：写了就必须按当前基底取得出合法颜色，否则进 `errors` 且不落值（TS `colorField`）。
    fn color(&mut self, raw: Option<&Value>, path: &str) -> Option<SkinColor> {
        let raw = raw?;
        if pick_color_raw(raw, self.skin.base).is_none() {
            self.errors
                .push(SkinIssue::text(Code::BadColor, "path", path));
            return None;
        }
        SkinColor::from_raw(raw)
    }

    /// 允许写空串的颜色字段（契约：`accent.hover` / `accent.text` 空串 = 交给派生，`status.info` 空串 = 跟随强调色）。
    /// 空串原样保留、不进 `errors`；其余同 [`Self::color`]。普通模式「外观」改强调色时会把 hover / text 置空
    /// （`simple.rs`），旧口径把这份皮肤自己判成非法：专家模式「另存为预设」、导出再导入都被拦下
    /// （wp17 真机 U-3，冒烟 W-U3 实测；TS 版同样如此）。
    fn derivable_color(&mut self, raw: Option<&Value>, path: &str) -> Option<SkinColor> {
        if raw.and_then(Value::as_str) == Some("") {
            return Some(SkinColor::single(""));
        }
        self.color(raw, path)
    }

    /// `"r g b"` 三元组字段（写了就必须合法，否则进 `errors`）。
    fn triple(&mut self, raw: Option<&Value>, path: &str) -> Option<String> {
        let raw = raw?;
        let t = raw.as_str().and_then(parse_rgb_triple);
        if t.is_none() {
            self.errors
                .push(SkinIssue::text(Code::BadRgbTriple, "path", path));
        }
        t
    }

    /// 底图层（TS 私有 `validImage`）：来源三种形式之外进 `errors`，数值夹进范围，其余非法即忽略。
    fn image(&mut self, raw: Option<&Value>, fallback: &SkinImage, path: &str) -> SkinImage {
        let mut out = fallback.clone();
        let Some(Value::Object(o)) = raw else {
            return out;
        };
        if let Some(src) = o
            .get("src")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
        {
            let src = js_trim(src);
            let ok = is_asset_src(src)
                || (src.starts_with("file://") && src.contains("/skins/") && !src.contains(".."))
                || (src.starts_with("data:image/") && utf8_bytes(src) <= MAX_DATA_URI_BYTES);
            if ok {
                out.src = src.to_string();
            } else {
                self.errors.push(SkinIssue::text(
                    Code::ImageSrc,
                    "path",
                    &format!("{path}.src"),
                ));
            }
        }
        if let Some(mask) = num_field(o, "mask", 0.3, 0.9) {
            out.mask = mask;
        }
        if let Some(blur) = num_field(o, "blur", 0.0, 20.0) {
            out.blur = blur;
        }
        match o.get("fit").and_then(Value::as_str) {
            Some("cover") => out.fit = SkinBgFit::Cover,
            Some("contain") => out.fit = SkinBgFit::Contain,
            Some("tile") => out.fit = SkinBgFit::Tile,
            _ => {}
        }
        if let Some(pos) = o.get("position").and_then(Value::as_str) {
            let ok = (1..=32).contains(&pos.len())
                && pos
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b' ' | b'%' | b'.' | b'-'));
            if ok {
                out.position = pos.to_string();
            }
        }
        out
    }

    fn surface(&mut self, o: &Map<String, Value>) {
        let surface = section(o, "surface");
        if let Some(c) = self.color(surface.get("baseColor"), "surface.baseColor") {
            self.skin.surface.base_color = c;
        }
        if let Some(c) = self.color(surface.get("sidebarColor"), "surface.sidebarColor") {
            self.skin.surface.sidebar_color = c;
        }
        if let Some(c) = self.color(surface.get("elevatedColor"), "surface.elevatedColor") {
            self.skin.surface.elevated_color = c;
        }
        if let Some(c) = self.color(surface.get("line"), "surface.line") {
            self.skin.surface.line = c;
        }
        if let Some(c) = self.color(surface.get("lineStrong"), "surface.lineStrong") {
            self.skin.surface.line_strong = c;
        }
        if let Some(t) = self.triple(surface.get("surfaceRgb"), "surface.surfaceRgb") {
            self.skin.surface.surface_rgb = t;
        }
        let fallback = self.skin.surface.image.clone();
        self.skin.surface.image = self.image(surface.get("image"), &fallback, "surface.image");
    }

    fn text(&mut self, o: &Map<String, Value>) {
        let text = section(o, "text");
        if let Some(c) = self.color(text.get("primary"), "text.primary") {
            self.skin.text.primary = c;
        }
        if let Some(c) = self.color(text.get("secondary"), "text.secondary") {
            self.skin.text.secondary = c;
        }
        if let Some(c) = self.color(text.get("tertiary"), "text.tertiary") {
            self.skin.text.tertiary = c;
        }
        if let Some(c) = self.color(text.get("onTile"), "text.onTile") {
            self.skin.text.on_tile = c;
        }
        match text.get("tileShadow").and_then(Value::as_str) {
            Some("auto") => self.skin.text.tile_shadow = TileShadow::Auto,
            Some("none") => self.skin.text.tile_shadow = TileShadow::Off,
            _ => {}
        }
    }

    fn accent(&mut self, o: &Map<String, Value>) {
        let accent = section(o, "accent");
        if let Some(c) = self.color(accent.get("color"), "accent.color") {
            self.skin.accent.color = c;
        }
        if let Some(c) = self.derivable_color(accent.get("hover"), "accent.hover") {
            self.skin.accent.hover = c;
        }
        if let Some(c) = self.derivable_color(accent.get("text"), "accent.text") {
            self.skin.accent.text = c;
        }
        if let Some(n) = num_field(accent, "softPct", 4.0, 40.0) {
            self.skin.accent.soft_pct = n;
        }
        if let Some(n) = num_field(accent, "linePct", 10.0, 80.0) {
            self.skin.accent.line_pct = n;
        }
    }

    fn status(&mut self, o: &Map<String, Value>) {
        let status = section(o, "status");
        if let Some(c) = self.color(status.get("ok"), "status.ok") {
            self.skin.status.ok = c;
        }
        if let Some(c) = self.color(status.get("warn"), "status.warn") {
            self.skin.status.warn = c;
        }
        if let Some(c) = self.color(status.get("err"), "status.err") {
            self.skin.status.err = c;
        }
        if let Some(c) = self.derivable_color(status.get("info"), "status.info") {
            self.skin.status.info = c;
        }
        if let Some(c) = self.color(status.get("sample"), "status.sample") {
            self.skin.status.sample = c;
        }
        if let Some(c) = self.color(status.get("unknown"), "status.unknown") {
            self.skin.status.unknown = c;
        }
    }

    fn overlay(&mut self, o: &Map<String, Value>) {
        let overlay = section(o, "overlay");
        if let Some(t) = self.triple(overlay.get("surfaceRgb"), "overlay.surfaceRgb") {
            self.skin.overlay.surface_rgb = t;
        }
        if let Some(t) = self.triple(overlay.get("rowRgb"), "overlay.rowRgb") {
            self.skin.overlay.row_rgb = t;
        }
        if let Some(t) = self.triple(overlay.get("shadeRgb"), "overlay.shadeRgb") {
            self.skin.overlay.shade_rgb = t;
        }
        if let Some(n) = num_field(overlay, "blur", 0.0, 40.0) {
            self.skin.overlay.blur = n;
        }
        if let Some(n) = num_field(overlay, "saturate", 0.5, 2.0) {
            self.skin.overlay.saturate = n;
        }
        if let Some(n) = num_field(overlay, "chipAlpha", 0.3, 1.0) {
            self.skin.overlay.chip_alpha = n;
        }
        if let Some(n) = num_field(overlay, "popAlpha", 0.6, 1.0) {
            self.skin.overlay.pop_alpha = n;
        }
        if let Some(v) = overlay.get("stageBg") {
            match v.as_str().filter(|s| is_color(s)) {
                Some(s) => self.skin.overlay.stage_bg = s.to_string(),
                None => {
                    self.errors
                        .push(SkinIssue::text(Code::BadColor, "path", "overlay.stageBg"))
                }
            }
        }
        if let Some(v) = overlay.get("maskBg") {
            // §3.9 硬拒绝：主播遮罩 alpha 恒 1，任何层不可覆盖
            match v.as_str().and_then(|s| parse_color(s).map(|c| (s, c))) {
                None => self
                    .errors
                    .push(SkinIssue::text(Code::BadColor, "path", "overlay.maskBg")),
                Some((_, c)) if c.a < 1.0 => self.errors.push(SkinIssue::bare(Code::MaskOpaque)),
                Some((s, _)) => self.skin.overlay.mask_bg = s.to_string(),
            }
        }
        if overlay.contains_key("glassMinAlpha") {
            self.warnings.push(SkinIssue::bare(Code::GlassMinAlpha));
        }
        let fallback = self.skin.overlay.image.clone();
        self.skin.overlay.image = self.image(overlay.get("image"), &fallback, "overlay.image");
    }

    fn shape_motion(&mut self, o: &Map<String, Value>, fallback_reduce: bool) {
        let shape = section(o, "shape");
        let radii: [(&str, &mut f64); 5] = [
            ("radiusXs", &mut self.skin.shape.radius_xs),
            ("radiusSm", &mut self.skin.shape.radius_sm),
            ("radiusMd", &mut self.skin.shape.radius_md),
            ("radiusLg", &mut self.skin.shape.radius_lg),
            ("radiusPanel", &mut self.skin.shape.radius_panel),
        ];
        for (key, slot) in radii {
            if let Some(n) = num_field(shape, key, 0.0, 24.0) {
                *slot = n;
            }
        }
        let motion = section(o, "motion");
        if let Some(n) = num_field(motion, "fast", 0.0, 400.0) {
            self.skin.motion.fast = n;
        }
        if let Some(n) = num_field(motion, "base", 0.0, 400.0) {
            self.skin.motion.base = n;
        }
        // motion.reduce 只能加严：false → true 可以，true → false 不行
        match motion.get("reduce") {
            Some(Value::Bool(true)) => self.skin.motion.reduce = true,
            Some(Value::Bool(false)) if fallback_reduce => {
                self.warnings.push(SkinIssue::bare(Code::MotionReduce));
            }
            _ => {}
        }
    }

    fn semantic(&mut self, o: &Map<String, Value>) {
        let semantic = section(o, "semantic");
        match semantic.get("classScheme") {
            Some(Value::String(s)) if s == "wow" => {
                self.skin.semantic.class_scheme = SkinClassScheme::Wow;
            }
            Some(Value::String(s)) if s == "frame" => {
                self.skin.semantic.class_scheme = SkinClassScheme::Frame;
            }
            Some(_) => self.warnings.push(SkinIssue::bare(Code::ClassScheme)),
            None => {}
        }
        if let Some(v) = semantic.get("semanticScheme") {
            let scheme = match v.as_str() {
                Some("default") => Some(SkinSemanticScheme::Default),
                Some("deuteranopia") => Some(SkinSemanticScheme::Deuteranopia),
                Some("tritanopia") => Some(SkinSemanticScheme::Tritanopia),
                Some("high-contrast") => Some(SkinSemanticScheme::HighContrast),
                _ => None,
            };
            match scheme {
                Some(s) => self.skin.semantic.semantic_scheme = s,
                None => self.warnings.push(SkinIssue::bare(Code::SemanticScheme)),
            }
        }
        if SEMANTIC_REJECTED.iter().any(|k| semantic.contains_key(*k)) {
            self.warnings.push(SkinIssue::bare(Code::V1SemanticOnly));
        }
    }
}

/// 逐字段校验（不派生令牌表）。整份拒绝时返回 `Err(原因)`。
fn check_value(raw: &Value, fallback: &SkinJson) -> Result<Checked, SkinIssue> {
    let Value::Object(o) = raw else {
        return Err(SkinIssue::bare(Code::NotObject));
    };
    if let Some(v) = o.get("schemaVersion") {
        let n = v.as_f64().filter(|n| is_js_integer(*n) && *n >= 1.0);
        let Some(n) = n else {
            return Err(SkinIssue::bare(Code::SchemaVersionInvalid));
        };
        if n > SKIN_SCHEMA_VERSION as f64 {
            let mut issue = SkinIssue::num(Code::SchemaVersionTooNew, "v", n);
            issue.params.push((
                "max",
                super::SkinIssueParam::Num(SKIN_SCHEMA_VERSION as f64),
            ));
            return Err(issue);
        }
    }
    let mut skin = fallback.clone();
    skin.schema_version = SKIN_SCHEMA_VERSION;
    if let Some(name) = o.get("name").and_then(Value::as_str) {
        if utf16_len(name) <= 64 {
            skin.name = name.to_string();
        }
    }
    if let Some(desc) = o.get("description").and_then(Value::as_str) {
        if utf16_len(desc) <= 200 {
            skin.description = desc.to_string();
        }
    }
    match o.get("base").and_then(Value::as_str) {
        Some("dark") => skin.base = SkinTone::Dark,
        Some("light") => skin.base = SkinTone::Light,
        _ => {}
    }
    let mut c = Checked {
        skin,
        warnings: Vec::new(),
        errors: Vec::new(),
        unknown_keys: 0,
    };
    c.surface(o);
    c.text(o);
    c.accent(o);
    c.status(o);
    c.overlay(o);
    c.shape_motion(o, fallback.motion.reduce);
    c.semantic(o);
    c.unknown_keys = count_unknown(raw, default_skin_tree());
    if c.unknown_keys > 0 {
        c.warnings.push(SkinIssue::num(
            Code::UnknownKeys,
            "n",
            c.unknown_keys as f64,
        ));
    }
    Ok(c)
}

/// 出厂皮肤的 JSON 树（未知键计数的参照；键集与 TS `DEFAULT_SKIN` 相同）。
fn default_skin_tree() -> &'static Value {
    static TREE: std::sync::OnceLock<Value> = std::sync::OnceLock::new();
    TREE.get_or_init(|| serde_json::to_value(def()).unwrap_or(Value::Null))
}

/// 文本入口的前两道闸：体积（UTF-8 字节）→ JSON 解析（首尾空白剥掉，空串当 `{}`）。
fn parse_text(input: &str) -> Result<Value, SkinIssue> {
    if utf8_bytes(input) > MAX_SKIN_JSON_BYTES {
        return Err(SkinIssue::num(
            Code::TooLarge,
            "kb",
            (MAX_SKIN_JSON_BYTES / 1024) as f64,
        ));
    }
    let text = match js_trim(input) {
        "" => "{}",
        t => t,
    };
    // 解析错误原文（行列）作参数带出，由模板决定怎么拼
    serde_json::from_str(text).map_err(|e| SkinIssue::text(Code::JsonParse, "why", &e.to_string()))
}

/// 收尾：派生主窗令牌表（守卫 / 兜底的提示并进 `warnings`）；整份拒绝时回 `fallback`。
fn finish(checked: Result<Checked, SkinIssue>, fallback: &SkinJson) -> SkinValidation {
    match checked {
        Ok(mut c) => {
            let tokens = skin_to_css_vars(&c.skin, SkinHost::Main, Some(&mut c.warnings));
            SkinValidation {
                ok: c.errors.is_empty(),
                skin: c.skin,
                tokens,
                warnings: c.warnings,
                errors: c.errors,
                unknown_keys: c.unknown_keys,
            }
        }
        Err(err) => SkinValidation {
            ok: false,
            skin: fallback.clone(),
            tokens: skin_to_css_vars(fallback, SkinHost::Main, None),
            warnings: Vec::new(),
            errors: vec![err],
            unknown_keys: 0,
        },
    }
}

/// 高级层 JSON 文本校验（TS `validateSkin(string, fallback)`）。`fallback` 通常是简单层派生的皮肤
/// （[`super::derive_simple`]），非法字段回落到它的值；整份拒绝时原样返回它。
#[must_use]
pub fn validate_skin_str(input: &str, fallback: &SkinJson) -> SkinValidation {
    finish(
        parse_text(input).and_then(|raw| check_value(&raw, fallback)),
        fallback,
    )
}

/// 已解析的高级层对象校验（TS `validateSkin(object, fallback)`）。
#[must_use]
pub fn validate_skin_value(raw: &Value, fallback: &SkinJson) -> SkinValidation {
    finish(check_value(raw, fallback), fallback)
}

/// 宿主写入闸：`skinAdvancedJson` 设置写入与 `skin-import` 读入共用的同一份校验（= [`advanced_json_issues`] 为空）。
///
/// 渲染层按「当前设置的简单层」做 fallback 校验，结论只在一处依赖 fallback：成对颜色按基底取一侧，
/// 而 `auto` 基底落哪一档只有渲染层知道（系统深浅色）。所以宿主在两档基底下各校一次，**任一档**
/// `ok` 即接受——渲染层放行的写入宿主一定放行，不会出现「界面说已保存、宿主静默丢弃」。不派生令牌表。
#[must_use]
pub fn advanced_json_accepted(text: &str) -> bool {
    advanced_json_issues(text).is_empty()
}

/// 宿主写入闸的原因（r10-accept-fix4 / R10-X1：随 `skin-import` / `set-setting` / `restore-prev-settings` 的回包下发）。
///
/// 放行（两档基底任一 `ok`，口径见 [`advanced_json_accepted`]）回空表；不放行时回**深色基底（出厂基底）那一档**的
/// `errors`——与 TS `validateSkin(text, fallback).errors` 同码同参（`fallback` 是深色基底时逐条相同；整份拒绝时是那一条
/// 原因：体积 / 解析 / 非对象 / schemaVersion）。只收 `errors`：`warnings` 不挡写入，渲染层本地校验时自会列出。
#[must_use]
pub fn advanced_json_issues(text: &str) -> Vec<SkinIssue> {
    let raw = match parse_text(text) {
        Ok(raw) => raw,
        Err(issue) => return vec![issue],
    };
    let errors_on = |base: SkinTone| {
        let mut fallback = default_skin();
        fallback.base = base;
        match check_value(&raw, &fallback) {
            Ok(c) => c.errors,
            Err(issue) => vec![issue],
        }
    };
    let dark = errors_on(SkinTone::Dark);
    if dark.is_empty() || errors_on(SkinTone::Light).is_empty() {
        return Vec::new();
    }
    dark
}
