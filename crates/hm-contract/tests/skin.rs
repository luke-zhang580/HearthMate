//! 皮肤引擎（`hm_contract::skin`）的回归锁：逐条平移 `src/test/skin.test.ts`（FINAL-SPEC v1.1 §7），
//! 同输入、同断言。
//!
//! 覆盖规范 §7.5「测试」一条点名的全部场景：`{}` 合法、缺键回默认、未知键忽略、颜色白名单拒绝 url()、
//! maskBg alpha 拒绝、schemaVersion 拒绝、对比度兜底、hue 守卫、浅色 alpha 钳 .55；以及之后各轮审阅
//! 追加的矩阵扫描（D2-01 / D2-05 / UI-08 / IR-E2-05-r1 / IR2-E-06 / D1-09）。
//!
//! 与 TS 版只有载体上的差别：
//! - TS 的 `isColor(null)` / `parseRgbTriple(21)` 这类「非字符串输入」在 Rust 里是类型错误，用
//!   `Value::as_str` 走一遍同样得「不合法」；
//! - 「独立实现、不复用被测模块」的对比度 / 合成工具（`contrast_ratio` / `layered_contrast`）照抄 TS 用例
//!   里的那几份，读 CSS 与 locale 的用例读同一批仓库文件。

use std::collections::BTreeSet;
use std::path::PathBuf;

use hm_contract::skin::*;
use hm_contract::types::{SkinBase, SkinBgMode, SkinClassScheme, SkinSemanticScheme};
use serde_json::{json, Value};

/* ───────────────────────── 公共工具 ───────────────────────── */

/// 出厂皮肤设置（TS 用例的 `simple()`）。
fn simple() -> SkinSettings {
    // Legacy preset regression cases retain their original inputs; new defaults are tested below.
    SkinSettings {
        skin_preset: "slate".to_owned(),
        skin_base: SkinBase::Dark,
        skin_bg_color: "#151517".to_owned(),
        skin_accent: "#3b8de0".to_owned(),
        ..SkinSettings::default()
    }
}

/// TS 用例的 `simple({ skinPreset, skinBase, skinBgColor })`。
fn simple_pbb(preset: &str, base: SkinBase, bg: &str) -> SkinSettings {
    SkinSettings {
        skin_preset: preset.to_string(),
        skin_base: base,
        skin_bg_color: bg.to_string(),
        ..simple()
    }
}

fn accent(color: &str) -> SkinSettings {
    SkinSettings {
        skin_accent: color.to_string(),
        ..simple()
    }
}

fn main_vars(skin: &SkinJson) -> SkinVars {
    skin_to_css_vars(skin, SkinHost::Main, None)
}

fn overlay_vars(skin: &SkinJson) -> SkinVars {
    skin_to_css_vars(skin, SkinHost::Overlay, None)
}

fn var<'a>(vars: &'a SkinVars, key: &str) -> &'a str {
    vars.get(key)
        .map(String::as_str)
        .unwrap_or_else(|| panic!("缺 {key}"))
}

fn has_code(issues: &[SkinIssue], code: SkinIssueCode) -> bool {
    issues.iter().any(|i| i.code == code)
}

fn validate(raw: Value) -> SkinValidation {
    validate_skin_value(&raw, &default_skin())
}

fn tone_name(t: SkinTone) -> &'static str {
    match t {
        SkinTone::Dark => "dark",
        SkinTone::Light => "light",
    }
}

fn base_name(b: SkinBase) -> &'static str {
    match b {
        SkinBase::Dark => "dark",
        SkinBase::Light => "light",
        SkinBase::Auto => "auto",
    }
}

/// 某预设自己的出厂底色（字符串，或成对的两侧）。
fn preset_owns(preset: &str) -> Vec<String> {
    match preset_skin(preset).surface.base_color {
        SkinColor::Single(s) => vec![s],
        SkinColor::Pair(p) => [p.dark, p.light]
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_str().map(str::to_string))
            .collect(),
    }
}

/// `new Set(['#151517', '#f2f2f5', ...owns])`（保序去重）。
fn bg_set(preset: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for c in ["#151517".to_string(), "#f2f2f5".to_string()]
        .into_iter()
        .chain(preset_owns(preset))
    {
        if !out.contains(&c) {
            out.push(c);
        }
    }
    out
}

/// 仓库根（`crates/hm-contract` 向上两级）。
fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
}

fn read_repo(rel: &str) -> String {
    std::fs::read_to_string(repo_root().join(rel)).unwrap_or_else(|e| panic!("读 {rel}：{e}"))
}

/// JS `Math.round`（只用在非负数上）。
fn round_half_up(x: f64) -> f64 {
    (x + 0.5).floor()
}

/// sRGB 相对亮度 / 对比度：独立实现，不复用被测模块里的那份（TS `contrastRatio`）。
fn contrast_ratio(fg: &str, bg: &str) -> Option<f64> {
    fn lin(c: f64) -> f64 {
        let x = c / 255.0;
        if x <= 0.03928 {
            x / 12.92
        } else {
            ((x + 0.055) / 1.055).powf(2.4)
        }
    }
    fn lum(rgb: [f64; 3]) -> f64 {
        0.2126 * lin(rgb[0]) + 0.7152 * lin(rgb[1]) + 0.0722 * lin(rgb[2])
    }
    fn parse(s: &str) -> Option<([f64; 3], f64)> {
        let v = s.trim();
        if let Some(h) = v.strip_prefix('#') {
            if h.len() != 6 {
                return None;
            }
            let ch = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok().map(f64::from);
            return Some(([ch(0)?, ch(2)?, ch(4)?], 1.0));
        }
        let open = v.find("rgb")?;
        let rest = &v[open..];
        let inner = rest
            .split_once('(')
            .and_then(|(head, body)| (head == "rgb" || head == "rgba").then_some(body))?
            .split_once(')')?
            .0;
        let p: Vec<f64> = inner
            .split(',')
            .map(|x| x.trim().parse::<f64>().unwrap_or(f64::NAN))
            .collect();
        Some((
            [*p.first()?, *p.get(1)?, *p.get(2)?],
            p.get(3).copied().unwrap_or(1.0),
        ))
    }
    let (f, fa) = parse(fg)?;
    let (b, _) = parse(bg)?;
    // 半透明文字先合成到底色上再比
    let flat = [0, 1, 2].map(|i| f[i] * fa + b[i] * (1.0 - fa));
    let l1 = lum(flat);
    let l2 = lum(b);
    Some((l1.max(l2) + 0.05) / (l1.min(l2) + 0.05))
}

/// 多层合成后的 WCAG 对比度：layers 自底向上，每层可半透明；独立实现（TS `layeredContrast`）。
fn layered_contrast(fg: &str, layers: &[String]) -> f64 {
    fn parse(s: &str) -> [f64; 4] {
        let v = s.trim();
        if let Some(h) = v.strip_prefix('#') {
            if h.len() == 6 && h.bytes().all(|b| b.is_ascii_hexdigit()) {
                let ch = |i: usize| f64::from(u8::from_str_radix(&h[i..i + 2], 16).expect("hex"));
                return [ch(0), ch(2), ch(4), 1.0];
            }
        }
        let lower = v.to_ascii_lowercase();
        let body = lower
            .strip_prefix("rgba(")
            .or_else(|| lower.strip_prefix("rgb("))
            .and_then(|b| b.strip_suffix(')'))
            .filter(|b| !b.contains(')'))
            .unwrap_or_else(|| panic!("解析不出颜色：{s}"));
        let p: Vec<f64> = body
            .split(|c: char| c.is_whitespace() || c == ',' || c == '/')
            .filter(|x| !x.is_empty())
            .map(|x| x.parse::<f64>().unwrap_or(f64::NAN))
            .collect();
        [p[0], p[1], p[2], p.get(3).copied().unwrap_or(1.0)]
    }
    fn over(top: [f64; 4], bottom: [f64; 4]) -> [f64; 4] {
        let a = top[3];
        [
            top[0] * a + bottom[0] * (1.0 - a),
            top[1] * a + bottom[1] * (1.0 - a),
            top[2] * a + bottom[2] * (1.0 - a),
            1.0,
        ]
    }
    fn lin(c: f64) -> f64 {
        let x = c / 255.0;
        if x <= 0.03928 {
            x / 12.92
        } else {
            ((x + 0.055) / 1.055).powf(2.4)
        }
    }
    fn lum(c: [f64; 4]) -> f64 {
        0.2126 * lin(c[0]) + 0.7152 * lin(c[1]) + 0.0722 * lin(c[2])
    }
    assert!(!layers.is_empty());
    let mut bg = parse(&layers[0]);
    assert_eq!(bg[3], 1.0, "最底层必须不透明：{}", layers[0]);
    for l in &layers[1..] {
        bg = over(parse(l), bg);
    }
    let f = over(parse(fg), bg);
    let (a, b) = (lum(f), lum(bg));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// `#rrggbb` / `rgba()` 的明暗档（相对亮度 < .5 记深），用来断言「data-base 与真实底色同档」。
fn tone_of_color(value: &str) -> SkinTone {
    let c = parse_color(value).unwrap_or_else(|| panic!("解析不出颜色：{value}"));
    let lin = |x: f64| {
        let v = x / 255.0;
        if v <= 0.03928 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    let l = 0.2126 * lin(c.r) + 0.7152 * lin(c.g) + 0.0722 * lin(c.b);
    if l < 0.5 {
        SkinTone::Dark
    } else {
        SkinTone::Light
    }
}

/// 薄叠加层不经 JS 注入，取 tokens.css A / B 段的静态值（与 tokens.test 同源的四个数）。
struct Thin {
    card: &'static str,
    active: &'static str,
    input: &'static str,
}

fn thin(tone: SkinTone) -> Thin {
    match tone {
        SkinTone::Dark => Thin {
            card: "rgba(255,255,255,.045)",
            active: "rgba(255,255,255,.12)",
            input: "rgba(0,0,0,.28)",
        },
        SkinTone::Light => Thin {
            card: "rgba(0,0,0,.035)",
            active: "rgba(0,0,0,.09)",
            input: "rgba(0,0,0,.05)",
        },
    }
}

fn layers(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_string()).collect()
}

/// 一套运行时 token 在主窗几种底上的前景对（TS `mainPairs`）：侧栏 / 侧栏当前项 / 页头 / 卡片 / 输入框 /
/// 嵌套卡片（IR2-E-03）；状态徽章 `-text` 字压在「底 + 该色 14%」上。
fn main_pairs(vars: &SkinVars, tone: SkinTone) -> Vec<(String, f64)> {
    let th = thin(tone);
    let base = var(vars, "--hm-base");
    let side = var(vars, "--hm-base-sidebar");
    let elev = parse_color(var(vars, "--hm-base-elevated")).expect("浮起面是颜色");
    let head = format!("rgba({},{},{},.86)", elev.r, elev.g, elev.b);
    let bgs: [(&str, Vec<String>); 6] = [
        ("侧栏", layers(&[side])),
        ("侧栏当前项", layers(&[side, th.active])),
        ("页头", layers(&[base, head.as_str()])),
        ("卡片", layers(&[base, th.card])),
        ("输入框", layers(&[base, th.input])),
        ("嵌套卡片", layers(&[base, th.card, th.card])),
    ];
    let mut out = Vec::new();
    for (name, ls) in &bgs {
        // 当前项只有一级字（`.nav-btn[aria-current]` 取 --hm-text，图标走 accent）
        let fgs: &[&str] = if *name == "侧栏当前项" {
            &["--hm-text"]
        } else {
            &["--hm-text", "--hm-text-2", "--hm-text-3"]
        };
        for fg in fgs {
            out.push((
                format!("{fg} on {name}"),
                layered_contrast(var(vars, fg), ls),
            ));
        }
    }
    for st in ["ok", "warn", "err", "sample", "unknown", "info"] {
        let c = parse_color(var(vars, &format!("--hm-{st}"))).expect("状态色是颜色");
        let soft = format!("rgba({},{},{},.14)", c.r, c.g, c.b);
        for (name, ls) in [&bgs[3], &bgs[2]] {
            let mut with_soft = ls.clone();
            with_soft.push(soft.clone());
            out.push((
                format!("--hm-{st}-text on {st}-soft（{name}）"),
                layered_contrast(var(vars, &format!("--hm-{st}-text")), &with_soft),
            ));
        }
    }
    out
}

/// 舞台底 `--hm-stage-bg`（半透明）叠在一种游戏像素上的实际底色（十六进制；TS `stageOver`）。
fn stage_over(stage_bg: &str, game: f64) -> String {
    let inner = stage_bg
        .split_once('(')
        .and_then(|(_, rest)| rest.split_once(')'))
        .map(|(body, _)| body)
        .unwrap_or_else(|| panic!("--hm-stage-bg 不是 rgba 字面：{stage_bg}"));
    let p: Vec<f64> = inner
        .split(',')
        .map(|x| x.trim().parse::<f64>().expect("数字"))
        .collect();
    let a = p.get(3).copied().unwrap_or(1.0);
    let mix = |c: f64| format!("{:02x}", round_half_up(c * a + game * (1.0 - a)) as u8);
    format!("#{}{}{}", mix(p[0]), mix(p[1]), mix(p[2]))
}

/* ───────────────────────── 颜色白名单（§7.2 B 规则） ───────────────────────── */

/// 颜色白名单：只接受 #rgb / #rrggbb / #rrggbbaa / rgb() / rgba()
#[test]
fn color_whitelist_accepts_only_hex_and_rgb_functions() {
    for good in [
        "#fff",
        "#ffffff",
        "#ffffffcc",
        "rgb(1,2,3)",
        "rgba(1,2,3,.5)",
        "rgb(1 2 3 / 50%)",
    ] {
        assert!(is_color(good), "{good}");
    }
    // 防 JSON 注入 CSS：url() / var() / calc() / 分号 / 注释一律拒绝
    for bad in [
        "url(http://x/a.png)",
        "var(--hm-accent)",
        "calc(1px)",
        "#fff; background: url(x)",
        "expression(alert(1))",
        "/*x*/#fff",
        "red",
        "#ff",
        "",
    ] {
        assert!(!is_color(bad), "{bad}");
    }
    // null / 42：非字符串在 Rust 里进不来，按 JSON 值走一遍同样不合法
    for bad in [json!(null), json!(42)] {
        assert!(!bad.as_str().is_some_and(is_color), "{bad}");
    }
}

/// 颜色解析：短写展开、alpha 归一、rgb 三元组只接受三个 0–255 整数
#[test]
fn color_parse_expands_short_hex_and_normalizes_alpha() {
    assert_eq!(parse_color("#abc"), Some(Rgb::opaque(170.0, 187.0, 204.0)));
    let a = parse_color("#ffffff80").expect("合法").a;
    assert_eq!(format!("{a:.2}"), "0.50");
    assert_eq!(parse_rgb_triple("21 21 23").as_deref(), Some("21 21 23"));
    assert_eq!(parse_rgb_triple(" 0   0  0 ").as_deref(), Some("0 0 0"));
    for bad in ["21 21", "21 21 256", "21 21 -1", "21.5 21 23", "a b c"] {
        assert_eq!(parse_rgb_triple(bad), None, "{bad}");
    }
    assert_eq!(json!(21).as_str().and_then(parse_rgb_triple), None);
}

/// utf8Bytes 与 Buffer.byteLength 同口径（shared 层不能用 Buffer）
#[test]
fn utf8_bytes_matches_byte_length() {
    for s in ["", "abc", "中文汉字", "🎴🃏", "mixed 混合 🎴"] {
        assert_eq!(utf8_bytes(s), s.len(), "{s:?}");
    }
    assert_eq!(utf8_bytes("中文汉字"), 12);
    assert_eq!(utf8_bytes("🎴🃏"), 8);
}

/* ───────────────────────── validateSkin 基本契约 ───────────────────────── */

/// validateSkin：`{}` 合法，且逐字回默认皮肤
#[test]
fn validate_empty_object_is_ok_and_equals_default() {
    let d = default_skin();
    let r = validate_skin_str("{}", &d);
    assert!(r.ok);
    assert!(r.errors.is_empty());
    assert_eq!(r.skin.base, d.base);
    assert_eq!(r.skin.surface.surface_rgb, d.surface.surface_rgb);
    assert_eq!(r.skin.semantic.semantic_scheme, SkinSemanticScheme::Default);
    // 空串与空白串等价于 {}
    assert!(validate_skin_str("", &d).ok);
    assert!(validate_skin_str("   ", &d).ok);
    assert!(validate(json!({})).ok);
}

/// validateSkin：缺键回默认，只覆盖写了的那几个
#[test]
fn validate_missing_keys_fall_back_to_defaults() {
    let d = default_skin();
    let r = validate(json!({ "surface": { "baseColor": "#101010" } }));
    assert!(r.ok);
    assert_eq!(r.skin.surface.base_color, SkinColor::single("#101010"));
    assert_eq!(r.skin.surface.sidebar_color, d.surface.sidebar_color);
    assert_eq!(r.skin.overlay.row_rgb, d.overlay.row_rgb);
}

/// validateSkin：未知键忽略并计数（不报错）
#[test]
fn validate_counts_unknown_keys_without_failing() {
    let r = validate(json!({
        "surface": { "baseColor": "#101010", "nope": 1 },
        "alien": { "a": 1, "b": 2 }
    }));
    assert!(r.ok);
    // 未知子树只计一次（不下钻），所以 `nope` + `alien` = 2
    assert_eq!(r.unknown_keys, 2);
    assert!(has_code(&r.warnings, SkinIssueCode::UnknownKeys));
}

/// validateSkin：非法颜色进 errors 且不落值
#[test]
fn validate_rejects_bad_colors_without_applying_them() {
    let r = validate(json!({ "surface": { "baseColor": "url(http://evil/x.png)" } }));
    assert!(!r.ok);
    assert!(r.errors.iter().any(|e| e.code == SkinIssueCode::BadColor
        && e.param("path") == Some(&SkinIssueParam::Text("surface.baseColor".to_string()))));
    assert_eq!(
        r.skin.surface.base_color,
        default_skin().surface.base_color,
        "非法值不得落到 skin 上"
    );
}

/// validateSkin：schemaVersion 高于当前 → 整份拒绝
#[test]
fn validate_rejects_newer_schema_version_whole() {
    let r = validate(json!({
        "schemaVersion": SKIN_SCHEMA_VERSION + 1,
        "surface": { "baseColor": "#101010" }
    }));
    assert!(!r.ok);
    assert!(has_code(&r.errors, SkinIssueCode::SchemaVersionTooNew));
    assert_eq!(
        r.skin.surface.base_color,
        default_skin().surface.base_color,
        "拒绝时沿用上次生效的皮肤"
    );
    // 非整数 / <1 同样拒绝
    assert!(!validate(json!({ "schemaVersion": 0 })).ok);
    assert!(!validate(json!({ "schemaVersion": 1.5 })).ok);
    assert!(!validate(json!({ "schemaVersion": "1" })).ok);
    // 等于当前版本正常
    assert!(validate(json!({ "schemaVersion": SKIN_SCHEMA_VERSION })).ok);
}

/// validateSkin：主播遮罩 maskBg 必须完全不透明（§3.9 硬拒绝）
#[test]
fn validate_requires_opaque_streamer_mask() {
    assert!(validate(json!({ "overlay": { "maskBg": "#1a1c22" } })).ok);
    let r = validate(json!({ "overlay": { "maskBg": "rgba(26,28,34,.5)" } }));
    assert!(!r.ok);
    assert!(has_code(&r.errors, SkinIssueCode::MaskOpaque));
    assert!(!validate(json!({ "overlay": { "maskBg": "#1a1c2280" } })).ok);
}

/// validateSkin：glassMinAlpha 不是可配置键，只给 warn
#[test]
fn validate_glass_min_alpha_only_warns() {
    let r = validate(json!({ "overlay": { "glassMinAlpha": 0 } }));
    assert!(r.ok, "未知键不该让整份失败");
    assert!(has_code(&r.warnings, SkinIssueCode::GlassMinAlpha));
}

/// validateSkin：图片来源三种形式之外一律拒绝
#[test]
fn validate_image_sources_are_whitelisted() {
    assert!(validate(json!({ "surface": { "image": { "src": "asset:texture-1.jpg" } } })).ok);
    assert!(
        validate(json!({
            "surface": { "image": { "src": "file:///home/u/.config/HearthMate/skins/current/bg.jpg" } }
        }))
        .ok
    );
    for bad in [
        "https://evil/x.png",
        "file:///etc/passwd",
        "file:///home/u/skins/../../etc/shadow",
        "asset:../../etc/passwd",
    ] {
        let r = validate(json!({ "surface": { "image": { "src": bad } } }));
        assert!(!r.ok, "{bad}");
    }
    // data: 允许但 ≤48KB
    let small = format!("data:image/png;base64,{}", "A".repeat(100));
    assert!(validate(json!({ "surface": { "image": { "src": small } } })).ok);
    let huge = format!("data:image/png;base64,{}", "A".repeat(49 * 1024));
    assert!(!validate(json!({ "surface": { "image": { "src": huge } } })).ok);
}

/// validateSkin：底图色罩钳进 .3–.9（三处同值）
#[test]
fn validate_clamps_image_mask_and_blur() {
    assert_eq!(
        validate(json!({ "surface": { "image": { "mask": 0.1 } } }))
            .skin
            .surface
            .image
            .mask,
        0.3
    );
    assert_eq!(
        validate(json!({ "surface": { "image": { "mask": 2 } } }))
            .skin
            .surface
            .image
            .mask,
        0.9
    );
    assert_eq!(
        validate(json!({ "surface": { "image": { "blur": 999 } } }))
            .skin
            .surface
            .image
            .blur,
        20.0
    );
}

/// validateSkin：v1 语义层只接受两个枚举，颜色键忽略并 warn
#[test]
fn validate_semantic_layer_accepts_only_two_enums() {
    let r = validate(json!({
        "semantic": {
            "classScheme": "frame",
            "semanticScheme": "tritanopia",
            "classColors": { "MAGE": "#fff" },
            "rarity": {}
        }
    }));
    assert!(r.ok);
    assert_eq!(r.skin.semantic.class_scheme, SkinClassScheme::Frame);
    assert_eq!(
        r.skin.semantic.semantic_scheme,
        SkinSemanticScheme::Tritanopia
    );
    assert!(has_code(&r.warnings, SkinIssueCode::V1SemanticOnly));
    // 非法枚举值忽略 + warn，不报错
    let bad =
        validate(json!({ "semantic": { "classScheme": "rainbow", "semanticScheme": "nope" } }));
    assert!(bad.ok);
    assert_eq!(bad.skin.semantic.class_scheme, SkinClassScheme::Wow);
    assert_eq!(
        bad.skin.semantic.semantic_scheme,
        SkinSemanticScheme::Default
    );
}

/// validateSkin：motion.reduce 只能加严
#[test]
fn validate_motion_reduce_can_only_tighten() {
    assert!(
        validate(json!({ "motion": { "reduce": true } }))
            .skin
            .motion
            .reduce
    );
    let mut strict = default_skin();
    strict.motion.reduce = true;
    let r = validate_skin_value(&json!({ "motion": { "reduce": false } }), &strict);
    assert!(r.skin.motion.reduce, "true → false 不生效");
    assert!(has_code(&r.warnings, SkinIssueCode::MotionReduce));
}

/// validateSkin：超 64KB 与坏 JSON 直接失败
#[test]
fn validate_rejects_oversized_and_malformed_json() {
    let d = default_skin();
    let huge = json!({ "description": "x".repeat(MAX_SKIN_JSON_BYTES) }).to_string();
    assert!(!validate_skin_str(&huge, &d).ok);
    assert!(!validate_skin_str("{ not json", &d).ok);
    assert!(!validate_skin_str("[]", &d).ok, "顶层数组不是皮肤对象");
    assert!(!validate_skin_str("\"str\"", &d).ok);
}

/* ───────────────────────── 对比度兜底与 hue 守卫 ───────────────────────── */

/// 对比度兜底：<3:1 先同色相提亮，仍不足回默认并 warn
#[test]
fn contrast_fallback_lifts_or_reverts_with_warning() {
    // 深底上写一个几乎同色的文字：必须被提亮到 ≥3:1
    let mut warnings = Vec::new();
    let skin = validate(json!({ "text": { "primary": "#1a1a1c" } })).skin;
    let vars = skin_to_css_vars(&skin, SkinHost::Main, Some(&mut warnings));
    let text = parse_color(var(&vars, "--hm-text")).expect("颜色");
    let bg = parse_color(var(&vars, "--hm-base")).expect("颜色");
    assert!(
        contrast(text, bg) >= 3.0,
        "提亮后应 ≥3:1，实际 {:.2}",
        contrast(text, bg)
    );
    assert!(
        has_code(&warnings, SkinIssueCode::ContrastFixed)
            || has_code(&warnings, SkinIssueCode::ContrastFallback)
    );
}

/// hue 守卫定义：<30° 算近，但「≥15° 且明度差 ≥.3」豁免
#[test]
fn hue_guard_definition() {
    let a = parse_color("#3b8de0").expect("颜色");
    let p = |s: &str| parse_color(s).expect("颜色");
    assert!(hue_too_close(a, p("#3b8de0")), "同色必然近");
    assert!(!hue_too_close(a, p("#6fb07a")), "蓝对绿 80° 不近");
    // 同色相但明度差足够 → 豁免不适用（色相差 0 <15°），仍算近
    assert!(hue_too_close(p("#0a2a4a"), p("#9ccbf5")));
}

/// hue 守卫：accent 落进琥珀区时改 warn，不动 accent（§2.1.3 处理分支一）
#[test]
fn hue_guard_amber_accent_moves_warn_not_accent() {
    let mut warnings = Vec::new();
    let skin = derive_simple(&accent("#e0a13a"), false);
    let vars = skin_to_css_vars(&skin, SkinHost::Main, Some(&mut warnings));
    assert_eq!(var(&vars, "--hm-accent"), "#e0a13a", "accent 不被吸附");
    assert_eq!(var(&vars, "--hm-warn"), WARN_AMBER_FALLBACK);
    assert!(has_code(&warnings, SkinIssueCode::WarnAmber));
}

/// hue 守卫：accent 与 ok / err / sample 过近时吸附到预校验色点（分支二）
#[test]
fn hue_guard_snaps_accent_to_a_prevalidated_point() {
    let mut warnings = Vec::new();
    // 紫灰 sample #9a8fb0 附近的紫
    let vars = skin_to_css_vars(
        &derive_simple(&accent("#9a7fd0"), false),
        SkinHost::Main,
        Some(&mut warnings),
    );
    let got = var(&vars, "--hm-accent");
    assert_ne!(got, "#9a7fd0");
    assert!(
        ACCENT_POINTS.contains(&got),
        "应吸附到预校验色点，实际 {got}"
    );
    assert!(has_code(&warnings, SkinIssueCode::HueGuard));
}

/* ───────────────────────── 注入表 ───────────────────────── */

/// skinToCssVars：只写 --hm-*，绝不写旧名（旧名由 tokens.css C 段派生）
#[test]
fn css_vars_only_write_hm_prefixed_names() {
    let vars = main_vars(&default_skin());
    for key in vars.keys() {
        assert!(key.starts_with("--hm-"), "{key}");
    }
    // 只列仍在声明的旧名：零引用的别名已于 2026-09-19 按用户裁决删除
    for legacy in [
        "--surface",
        "--surface-hover",
        "--accent",
        "--green",
        "--radius",
        "--radius-sm",
        "--border",
        "--text",
    ] {
        assert!(!vars.contains_key(legacy), "{legacy}");
    }
}

/// skinToCssVars：主窗与悬浮层取不同的 surfaceRgb（§7.5 映射）
#[test]
fn css_vars_surface_rgb_differs_by_host() {
    let d = default_skin();
    assert_eq!(var(&main_vars(&d), "--hm-surface-rgb"), "21 21 23");
    assert_eq!(var(&overlay_vars(&d), "--hm-surface-rgb"), "15 16 22");
    assert_eq!(
        var(
            &skin_to_css_vars(&d, SkinHost::Solo, None),
            "--hm-surface-rgb"
        ),
        "15 16 22"
    );
}

/// `color-mix(in srgb, <任意> <pct>%, transparent)`（TS 用例里的未锚定正则）。
fn is_mix(s: &str, pct: &str) -> bool {
    const HEAD: &str = "color-mix(in srgb, ";
    s.find(HEAD)
        .is_some_and(|i| s[i + HEAD.len()..].contains(&format!(" {pct}%, transparent)")))
}

/// skinToCssVars：六态齐全且各带 -soft / -line / -text 派生
#[test]
fn css_vars_six_states_with_derivatives() {
    let vars = main_vars(&default_skin());
    for name in ["ok", "warn", "err", "info", "sample", "unknown"] {
        assert!(
            !var(&vars, &format!("--hm-{name}")).is_empty(),
            "缺 --hm-{name}"
        );
        assert!(is_mix(var(&vars, &format!("--hm-{name}-soft")), "14"));
        assert!(is_mix(var(&vars, &format!("--hm-{name}-line")), "45"));
        assert!(
            is_color(var(&vars, &format!("--hm-{name}-text"))),
            "--hm-{name}-text 必须是合法颜色"
        );
    }
    assert_eq!(
        var(&vars, "--hm-info"),
        var(&vars, "--hm-accent"),
        "info 缺省与 accent 同值（但是独立 token）"
    );
}

/// skinToCssVars：色盲方案强制换 ok / err / sample，high-contrast 与 deuteranopia 另换 warn
#[test]
fn css_vars_colorblind_schemes_force_semantic_colors() {
    for scheme in [
        SkinSemanticScheme::Deuteranopia,
        SkinSemanticScheme::Tritanopia,
        SkinSemanticScheme::HighContrast,
    ] {
        let s = SkinSettings {
            skin_semantic_scheme: scheme,
            ..simple()
        };
        let vars = main_vars(&derive_simple(&s, false));
        let table = semantic_scheme_colors(scheme);
        assert_eq!(var(&vars, "--hm-ok"), table.ok, "{scheme:?}");
        assert_eq!(var(&vars, "--hm-err"), table.err, "{scheme:?}");
        assert_eq!(var(&vars, "--hm-sample"), table.sample, "{scheme:?}");
        if let Some(warn) = table.warn {
            assert_eq!(var(&vars, "--hm-warn"), warn, "{scheme:?} 的 warn 例外");
        }
    }
}

/// skinToCssVars：底图 url() 只吐我们自己产出的三种前缀，且不可越出 url()
#[test]
fn css_vars_panel_image_url_and_size() {
    let with_img = validate(
        json!({ "surface": { "image": { "src": "asset:texture-1.jpg", "fit": "tile" } } }),
    )
    .skin;
    let vars = main_vars(&with_img);
    assert_eq!(
        var(&vars, "--hm-panel-image"),
        "url(\"asset:texture-1.jpg\")"
    );
    assert_eq!(
        var(&vars, "--hm-panel-size"),
        "auto",
        "tile 不是合法的 background-size 关键字，落成 auto"
    );
    assert_eq!(var(&main_vars(&default_skin()), "--hm-panel-image"), "none");
}

/// skinToCssVars：motion.reduce 把动效时长清零
#[test]
fn css_vars_motion_reduce_zeroes_durations() {
    let vars = main_vars(&validate(json!({ "motion": { "reduce": true } })).skin);
    assert_eq!(var(&vars, "--hm-motion-fast"), "0ms");
    assert_eq!(var(&vars, "--hm-motion-base"), "0ms");
    assert_eq!(var(&vars, "--hm-motion-enter"), "0ms");
}

/* ───────────────────────── 简单层 / 预设 / 浅色 ───────────────────────── */

/// resolveSkinBase：auto 按系统偏好落档，其余原样且幂等（U10）
#[test]
fn resolve_skin_base_follows_system_only_for_auto() {
    assert_eq!(resolve_skin_base(SkinBase::Auto, true), SkinTone::Light);
    assert_eq!(resolve_skin_base(SkinBase::Auto, false), SkinTone::Dark);
    assert_eq!(
        resolve_skin_base(SkinBase::Dark, true),
        SkinTone::Dark,
        "显式档位不受系统偏好影响"
    );
    assert_eq!(resolve_skin_base(SkinBase::Light, false), SkinTone::Light);
    // 幂等：渲染层会在 skinInput 与注入点各解析一次（落档结果当设置值再解析一次不变）
    let once = match resolve_skin_base(SkinBase::Auto, true) {
        SkinTone::Light => SkinBase::Light,
        SkinTone::Dark => SkinBase::Dark,
    };
    assert_eq!(resolve_skin_base(once, false), SkinTone::Light);
}

/// deriveSimple：skinBase=auto 时基底由 prefersLight 决定，缺省按深色
#[test]
fn derive_simple_auto_base_follows_prefers_light() {
    let auto = SkinSettings {
        skin_base: SkinBase::Auto,
        ..simple()
    };
    assert_eq!(derive_simple(&auto, true).base, SkinTone::Light);
    assert_eq!(derive_simple(&auto, false).base, SkinTone::Dark);
    // 主进程与纯函数测试读不到系统偏好，缺省（false）必须是确定值
    let light = SkinSettings {
        skin_base: SkinBase::Light,
        ..simple()
    };
    let dark = SkinSettings {
        skin_base: SkinBase::Dark,
        ..simple()
    };
    // 显式档位不吃 prefersLight
    assert_eq!(derive_simple(&light, false).base, SkinTone::Light);
    assert_eq!(derive_simple(&dark, true).base, SkinTone::Dark);
}

/// deriveSimple：纯色模式清空底图，图片模式两个宿主同图
#[test]
fn derive_simple_background_modes() {
    assert_eq!(derive_simple(&simple(), false).surface.image.src, "");
    let img = derive_simple(
        &SkinSettings {
            skin_bg_mode: SkinBgMode::Image,
            skin_bg_image: "asset:texture-1.jpg".to_string(),
            skin_bg_mask: 0.7,
            skin_bg_blur: 9.0,
            ..simple()
        },
        false,
    );
    assert_eq!(img.surface.image.src, "asset:texture-1.jpg");
    assert_eq!(img.overlay.image.src, "asset:texture-1.jpg");
    assert_eq!(img.surface.image.mask, 0.7);
    assert_eq!(img.surface.image.blur, 9.0);
    // 越界钳进 .3–.9 / 0–20
    let low = derive_simple(
        &SkinSettings {
            skin_bg_mode: SkinBgMode::Image,
            skin_bg_image: "a".to_string(),
            skin_bg_mask: 0.1,
            ..simple()
        },
        false,
    );
    assert_eq!(low.surface.image.mask, 0.3);
}

/// 九个内置预设都能产出完整 token 表，且 name 与 id 一致
#[test]
fn presets_produce_full_token_tables() {
    assert_eq!(PRESET_IDS.len(), 12);
    for id in PRESET_IDS {
        let skin = preset_skin(id);
        assert_eq!(skin.name, id, "{id}");
        let vars = main_vars(&skin);
        for key in [
            "--hm-base",
            "--hm-text",
            "--hm-accent",
            "--hm-ok",
            "--hm-err",
            "--hm-surface-rgb",
        ] {
            assert!(
                vars.get(key).is_some_and(|v| !v.is_empty()),
                "{id} 缺 {key}"
            );
        }
    }
    // 未知 id 回默认
    assert_eq!(preset_skin("nope").name, default_skin().name);
}

/// 象牙（浅色）：base=light，成对颜色取 light 支，gem 走四向描边、tile 文字有底衬
#[test]
fn ivory_preset_is_light_with_gem_outline_and_tile_backing() {
    let skin = preset_skin("ivory");
    assert_eq!(skin.base, SkinTone::Light);
    let vars = overlay_vars(&skin);
    assert_eq!(var(&vars, "--hm-text-shadow"), "none");
    assert!(var(&vars, "--hm-gem-text-shadow").contains("#3a3a3c"));
    assert!(
        contrast(
            parse_color(var(&vars, "--hm-text-on-tile")).expect("卡名字色"),
            parse_color(var(&vars, "--hm-tile-text-bg")).expect("卡名底片")
        ) >= 4.5
    );
    assert_eq!(var(&vars, "--hm-surface-rgb"), "244 244 248");
    assert_eq!(
        resolve_color(&default_skin().text.primary, SkinTone::Light, ""),
        "#1c1c1e"
    );
}

/// 局内 alpha 钳制：浅色 ≥.55、高对比 ≥.7、主播干净固定 1，CSS 下限仍是字面 .4
#[test]
fn panel_alpha_clamp_and_literal_css_floor() {
    assert_eq!(clamp_panel_alpha(0.4, "ivory", SkinTone::Light), 0.55);
    assert_eq!(clamp_panel_alpha(0.9, "ivory", SkinTone::Light), 0.9);
    assert_eq!(clamp_panel_alpha(0.4, "high-contrast", SkinTone::Dark), 0.7);
    assert_eq!(clamp_panel_alpha(0.4, "streamer", SkinTone::Dark), 1.0);
    assert_eq!(clamp_panel_alpha(1.0, "streamer", SkinTone::Dark), 1.0);
    assert_eq!(
        clamp_panel_alpha(0.5, "slate", SkinTone::Dark),
        0.5,
        "深色默认只受 CSS 的 .4 下限约束"
    );
    assert_eq!(
        clamp_panel_alpha(f64::NAN, "slate", SkinTone::Dark),
        0.86,
        "非有限值回默认 .86，而不是掉到下限"
    );

    // CSS 侧自证：tokens.css 与 overlay.css 的 --hm-glass 必须留字面 .4（§3.9 / §5.2）
    for rel in [
        "src/renderer/styles/tokens.css",
        "src/renderer/styles/overlay.css",
    ] {
        let css = read_repo(rel);
        let line = css
            .lines()
            .find(|l| l.contains("--hm-glass:"))
            .unwrap_or_else(|| panic!("{rel} 缺 --hm-glass 声明"));
        assert!(
            glass_floor_is_literal(line),
            "{rel} 的 --hm-glass 下限必须是字面 .4"
        );
    }
}

/// `/max\(var\(--panel-alpha[^)]*\),\s*0?\.4\)/`。
fn glass_floor_is_literal(line: &str) -> bool {
    const HEAD: &str = "max(var(--panel-alpha";
    let mut from = 0;
    while let Some(i) = line[from..].find(HEAD) {
        let rest = &line[from + i + HEAD.len()..];
        if let Some(close) = rest.find(')') {
            let after = rest[close..].strip_prefix("),").map(str::trim_start);
            if let Some(tail) = after {
                let tail = tail.strip_prefix('0').unwrap_or(tail);
                if tail.starts_with(".4)") {
                    return true;
                }
            }
        }
        from += i + HEAD.len();
    }
    false
}

/* ───────────────────────── 职业色 ───────────────────────── */

/// 职业色两表齐全；浅色基底只深化 wow 表的五个职业
#[test]
fn class_color_tables_and_light_deepening() {
    let klasses = [
        "MAGE",
        "HUNTER",
        "PALADIN",
        "WARRIOR",
        "DRUID",
        "PRIEST",
        "ROGUE",
        "SHAMAN",
        "WARLOCK",
        "DEMONHUNTER",
        "DEATHKNIGHT",
        "NEUTRAL",
    ];
    for scheme in [SkinClassScheme::Wow, SkinClassScheme::Frame] {
        for k in klasses {
            assert!(
                class_colors(scheme).iter().any(|(name, _)| *name == k),
                "{scheme:?}/{k}"
            );
        }
    }
    let neutral = class_colors(SkinClassScheme::Wow)
        .iter()
        .find(|(k, _)| *k == "NEUTRAL")
        .map(|(_, v)| *v)
        .expect("NEUTRAL");
    assert_eq!(
        class_color("MAGE", SkinClassScheme::Wow, SkinTone::Dark),
        "#69ccf0"
    );
    assert_eq!(
        class_color("MAGE", SkinClassScheme::Wow, SkinTone::Light),
        "#2f8fc4"
    );
    assert_eq!(
        class_color("MAGE", SkinClassScheme::Frame, SkinTone::Light),
        "#4f8fd6",
        "frame 表不做浅色深化"
    );
    assert_eq!(
        class_color("WARRIOR", SkinClassScheme::Wow, SkinTone::Light),
        "#c79c6e",
        "未列入深化表的保持原值"
    );
    assert_eq!(
        class_color("", SkinClassScheme::Wow, SkinTone::Dark),
        neutral
    );
    assert_eq!(
        class_color("NOT_A_CLASS", SkinClassScheme::Wow, SkinTone::Dark),
        neutral
    );
}

/* ────────── 文字必须相对**真实底色**可读（真机：浅色模式下菜单全不见了） ────────── */

/// 三个文字令牌对真实底色都 ≥3:1 —— 基底与自定义背景可以不同向
#[test]
fn text_tokens_readable_on_real_base_color() {
    // 报障路径：skinBgColor 默认就是深色 #151517、skinBgMode 默认就是 'color'，
    // 于是「基底 = 浅色」这条常规路径会得到深底 + 浅色调色板文字。
    let mut cases: Vec<(String, SkinSettings)> = Vec::new();
    for preset in PRESET_IDS {
        if preset == "photo" {
            continue; // 图片预设的底色由底图决定，不在本条覆盖面内
        }
        for base in [SkinBase::Dark, SkinBase::Light] {
            for bg in ["#151517", "#f2f2f5"] {
                cases.push((
                    format!("{preset} / {} / {bg}", base_name(base)),
                    simple_pbb(preset, base, bg),
                ));
            }
        }
    }
    assert!(
        cases.len() >= 24,
        "只生成了 {} 个组合，扫描不作数",
        cases.len()
    );
    let mut bad: Vec<String> = Vec::new();
    for (label, s) in &cases {
        let vars = main_vars(&derive_simple(s, false));
        let bg = var(&vars, "--hm-base");
        for key in ["--hm-text", "--hm-text-2", "--hm-text-3"] {
            let r = contrast_ratio(var(&vars, key), bg)
                .unwrap_or_else(|| panic!("{label} 的 {key} 解析不出颜色（{}）", var(&vars, key)));
            if r < 3.0 {
                bad.push(format!(
                    "{label} {key}={} on {bg} → {r:.2}:1",
                    var(&vars, key)
                ));
            }
        }
    }
    assert!(
        bad.is_empty(),
        "这些组合的文字在真实底色上看不见：\n{}",
        bad.join("\n")
    );
}

/// primary 实底 --hm-accent-fill：任何预设 / 强调色 / 基底下白字都 ≥4.5:1，hover / active 不更浅（UI-08）
#[test]
fn accent_fill_keeps_white_text_aa() {
    let mut accents: Vec<&str> = ACCENT_POINTS.to_vec();
    accents.extend(["#3b8de0", "#4cc3ff", "#e0a13a", "#9ad0ff", "#2468c4"]);
    let mut cases: Vec<(String, SkinSettings)> = Vec::new();
    for preset in PRESET_IDS {
        for base in [SkinBase::Dark, SkinBase::Light] {
            for acc in &accents {
                cases.push((
                    format!("{preset} / {} / {acc}", base_name(base)),
                    SkinSettings {
                        skin_preset: preset.to_string(),
                        skin_base: base,
                        skin_accent: (*acc).to_string(),
                        ..simple()
                    },
                ));
            }
        }
    }
    assert!(
        cases.len() >= 100,
        "只生成了 {} 个组合，扫描不作数",
        cases.len()
    );
    let mut bad: Vec<String> = Vec::new();
    for (label, s) in &cases {
        let vars = main_vars(&derive_simple(s, false));
        let ratio = |k: &str| {
            contrast_ratio("#ffffff", var(&vars, k))
                .unwrap_or_else(|| panic!("{label} 的 fill 三档解析不出颜色"))
        };
        let fill = ratio("--hm-accent-fill");
        let hover = ratio("--hm-accent-fill-hover");
        let active = ratio("--hm-accent-fill-active");
        if fill < 4.5 {
            bad.push(format!(
                "{label} fill {} → {fill:.2}:1",
                var(&vars, "--hm-accent-fill")
            ));
        }
        if hover < fill || active < fill {
            bad.push(format!("{label} hover / active 比 fill 还浅"));
        }
    }
    assert!(
        bad.is_empty(),
        "这些组合的 primary 按钮白字不达 AA：\n{}",
        bad.join("\n")
    );
    // 默认强调色（#3b8de0）本身对白字只有 3.46:1——正是它需要另一档实底的原因
    assert!(contrast_ratio("#ffffff", "#3b8de0").expect("颜色") < 4.5);
}

/* ─────── IR-E2-05-r1：运行期令牌 × CSS 规则的非文本对比度（读 components-main.css / main.css / tokens.css） ─────── */

/// 读 CSS：统一换行、去块注释。
fn css(rel: &str) -> String {
    let raw = read_repo(rel).replace("\r\n", "\n");
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw.as_str();
    while let Some(start) = rest.find("/*") {
        out.push_str(&rest[..start]);
        rest = match rest[start + 2..].find("*/") {
            Some(end) => &rest[start + 2 + end + 2..],
            None => "",
        };
    }
    out.push_str(rest);
    out
}

/// `text.slice(at + head.length, text.indexOf('}', at))`。
fn block<'a>(text: &'a str, head: &str, label: &str) -> &'a str {
    let at = text.find(head).unwrap_or_else(|| panic!("找不到 {label}"));
    let end = text[at..]
        .find('}')
        .map(|i| at + i)
        .unwrap_or_else(|| panic!("{label} 没有收尾"));
    &text[at + head.len()..end]
}

/// JS `\s`（这里只会遇到 ASCII 空白）。
fn is_ws(c: char) -> bool {
    c.is_whitespace()
}

/// `(?:^|[\s;{])<prop>:\s*([^;]+);` 的首个匹配（已 trim）。
fn find_decl<'a>(body: &'a str, prop: &str, value_prefix: &str) -> Option<&'a str> {
    let needle = format!("{prop}:");
    let mut from = 0;
    while let Some(i) = body[from..].find(&needle) {
        let at = from + i;
        let boundary = at == 0
            || body[..at]
                .chars()
                .next_back()
                .is_some_and(|c| is_ws(c) || c == ';' || c == '{');
        let rest = &body[at + needle.len()..];
        if boundary {
            if let Some(semi) = rest.find(';') {
                let raw = &rest[..semi];
                let trimmed = raw.trim_start_matches(is_ws);
                if let Some(v) = trimmed.strip_prefix(value_prefix) {
                    if !v.is_empty() || (!raw.is_empty() && value_prefix.is_empty()) {
                        return Some(v.trim());
                    }
                }
            }
        }
        from = at + needle.len();
    }
    None
}

fn decl<'a>(body: &'a str, prop: &str, label: &str) -> &'a str {
    find_decl(body, prop, "").unwrap_or_else(|| panic!("{label} 缺 {prop}"))
}

/// `(?:^|[\s;{])border:\s*1px solid ([^;]+);`
fn solid_border<'a>(body: &'a str, label: &str) -> &'a str {
    find_decl(body, "border", "1px solid ").unwrap_or_else(|| panic!("{label} 缺 1px 实线描边"))
}

/// `stroke='%23([0-9a-f]{6}|[0-9a-f]{3})'` → `#rrggbb`。
fn stroke_of(body: &str, label: &str) -> String {
    const HEAD: &str = "stroke='%23";
    let mut from = 0;
    while let Some(i) = body[from..].find(HEAD) {
        let rest = &body[from + i + HEAD.len()..];
        for n in [6, 3] {
            let hex = rest
                .get(..n)
                .filter(|h| h.bytes().all(|b| b.is_ascii_hexdigit()));
            if let Some(hex) = hex.filter(|_| rest[n..].starts_with('\'')) {
                let full: String = if n == 3 {
                    hex.chars().flat_map(|c| [c, c]).collect()
                } else {
                    hex.to_string()
                };
                return format!("#{full}");
            }
        }
        from += i + HEAD.len();
    }
    panic!("{label} 里没有箭头 stroke")
}

/// tokens.css 里的 `<name>:\s*([^;]+);`，空白折叠。
fn token_decl(text: &str, name: &str) -> Option<String> {
    let needle = format!("{name}:");
    let mut from = 0;
    while let Some(i) = text[from..].find(&needle) {
        let rest = &text[from + i + needle.len()..];
        if let Some(semi) = rest.find(';') {
            let raw = &rest[..semi];
            if !raw.is_empty() {
                return Some(raw.split_whitespace().collect::<Vec<_>>().join(" "));
            }
        }
        from += i + needle.len();
    }
    None
}

struct TokenBlocks {
    dark: String,
    light: String,
}

/// 颜色写法 → `rgba()`：`var()` 先查运行期令牌，再查 tokens.css（浅色先 B 段再 A 段）。
fn resolve_css_color(
    raw: &str,
    vars: &SkinVars,
    tone: SkinTone,
    blocks: &TokenBlocks,
    label: &str,
    depth: usize,
) -> String {
    assert!(depth < 6, "{label}：var() 链过深");
    let t = raw.trim();
    let name = t
        .strip_prefix("var(")
        .and_then(|r| r.strip_suffix(')'))
        .filter(|n| {
            n.strip_prefix("--").is_some_and(|rest| {
                !rest.is_empty()
                    && rest
                        .bytes()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            })
        });
    if let Some(name) = name {
        if let Some(v) = vars.get(name).filter(|v| !v.is_empty()) {
            return resolve_css_color(v, vars, tone, blocks, label, depth + 1);
        }
        let light = if tone == SkinTone::Light {
            blocks.light.as_str()
        } else {
            ""
        };
        let hit = token_decl(light, name)
            .or_else(|| token_decl(&blocks.dark, name))
            .unwrap_or_else(|| {
                panic!("{label}：{name} 既不是皮肤注入的令牌，tokens.css 也没有声明")
            });
        return resolve_css_color(hit.trim(), vars, tone, blocks, label, depth + 1);
    }
    let c = parse_color(t).unwrap_or_else(|| panic!("{label}：解析不出颜色 {raw}"));
    format!("rgba({},{},{},{})", c.r, c.g, c.b, c.a)
}

/// 自底向上合成成一个不透明色（最底层必须不透明）。
fn flat(layers: &[String]) -> String {
    let cs: Vec<Rgb> = layers
        .iter()
        .map(|l| parse_color(l).unwrap_or_else(|| panic!("解析不出颜色：{}", layers.join(" / "))))
        .collect();
    let first = cs[0];
    assert_eq!(first.a, 1.0, "最底层必须不透明：{}", layers[0]);
    let (mut r, mut g, mut b) = (first.r, first.g, first.b);
    for c in &cs[1..] {
        r = c.r * c.a + r * (1.0 - c.a);
        g = c.g * c.a + g * (1.0 - c.a);
        b = c.b * c.a + b * (1.0 - c.a);
    }
    format!("rgba({r},{g},{b},1)")
}

/// IR-E2-05-r1：任何预设 / 基底 / 强调色 / 色盲方案下，引导圆点白字 ≥4.5，开关 / 滑杆 / 下拉箭头 ≥3
/// （运行期令牌，卡片层算全）
#[test]
fn non_text_contrast_of_controls_under_every_skin() {
    let comp = css("src/renderer/styles/components-main.css");
    let main = css("src/renderer/styles/main.css");
    let tokens = css("src/renderer/styles/tokens.css");
    let blocks = TokenBlocks {
        dark: block(&tokens, ":root {", "tokens.css A 段").to_string(),
        light: block(&tokens, "html[data-base='light'] {", "tokens.css B 段").to_string(),
    };
    let arrow_dark = stroke_of(
        block(&comp, "\nselect {\n  appearance: none;", "select 箭头"),
        "select",
    );
    let arrow_light = stroke_of(
        block(
            &comp,
            "html[data-base='light'] select {",
            "浅色 select 箭头",
        ),
        "浅色 select",
    );
    let done = block(&comp, "#onboard-card .step.done .num {", "引导已完成圆点");
    let err = block(&comp, "#onboard-card .step.err .num {", "引导出错圆点");
    let off_track_rule = block(&main, ".switch-knob {", ".switch-knob");
    let off_knob_rule = block(&main, ".switch-knob::after {", ".switch-knob::after");
    let on_track_rule = block(&main, ".switch input:checked + .switch-knob {", "开态轨道");
    let on_knob_rule = block(
        &main,
        ".switch input:checked + .switch-knob::after {",
        "开态 knob",
    );
    let thumb_rule = block(
        &comp,
        "input[type='range']::-webkit-slider-thumb {",
        "滑杆 thumb",
    );
    let range_rule = block(&comp, ".range-wrap input[type='range'] {", "滑杆轨道");

    let mut cases: Vec<(String, SkinSettings)> = Vec::new();
    for preset in PRESET_IDS {
        if preset == "photo" {
            continue; // 底色由底图决定（同 D2-01）
        }
        for base in [SkinBase::Dark, SkinBase::Light] {
            for bg in bg_set(preset) {
                for acc in std::iter::once("#3b8de0").chain(ACCENT_POINTS) {
                    for scheme in [
                        SkinSemanticScheme::Default,
                        SkinSemanticScheme::Deuteranopia,
                        SkinSemanticScheme::Tritanopia,
                        SkinSemanticScheme::HighContrast,
                    ] {
                        cases.push((
                            format!("{preset} / {} / {bg} / {acc} / {scheme:?}", base_name(base)),
                            SkinSettings {
                                skin_preset: preset.to_string(),
                                skin_base: base,
                                skin_bg_color: bg.clone(),
                                skin_accent: acc.to_string(),
                                skin_semantic_scheme: scheme,
                                ..simple()
                            },
                        ));
                    }
                }
            }
        }
    }
    assert!(
        cases.len() >= 400,
        "只生成了 {} 个组合，扫描不作数",
        cases.len()
    );
    let mut bad: Vec<String> = Vec::new();
    for (label, s) in &cases {
        let skin = derive_simple(s, false);
        let vars = main_vars(&skin);
        // data-base 按真实底色明暗定（IR-E2-06），D2-01 另锁「skin.base 与真实底色同档」
        let tone = skin.base;
        let col = |raw: &str, what: &str| {
            resolve_css_color(raw, &vars, tone, &blocks, &format!("{label} {what}"), 0)
        };
        let base = col("var(--hm-base)", "base");
        let card = vec![base.clone(), col("var(--hm-surface-1)", "卡片层")];
        let input = col("var(--hm-surface-3)", "输入框凹底");
        let e = parse_color(&col("var(--hm-base-elevated)", "页头")).expect("颜色");
        let head = format!("rgba({},{},{},.86)", e.r, e.g, e.b);
        let mut need = |what: String, r: f64, min: f64| {
            if r < min {
                bad.push(format!("{label} {what} → {r:.2}:1"));
            }
        };
        // ① 首启引导圆点：白色图标 / 数字按文字算，圆点本身对卡片按非文本算
        for (name, body) in [("已完成", done), ("出错", err)] {
            let bg = col(decl(body, "background", name), name);
            need(
                format!("引导{name}圆点 字 on {bg}"),
                layered_contrast(
                    &col(decl(body, "color", name), name),
                    std::slice::from_ref(&bg),
                ),
                4.5,
            );
            need(
                format!("引导{name}圆点 {bg} on 卡片"),
                layered_contrast(&bg, &card),
                3.0,
            );
        }
        // ② 下拉箭头：输入框凹底叠在 base / 卡片 / 页头上
        let arrow = if tone == SkinTone::Light {
            &arrow_light
        } else {
            &arrow_dark
        };
        let faces: [(&str, Vec<String>); 3] = [
            ("base", vec![base.clone(), input.clone()]),
            (
                "卡片",
                vec![card[0].clone(), card[1].clone(), input.clone()],
            ),
            ("页头", vec![base.clone(), head.clone(), input.clone()]),
        ];
        for (where_, ls) in &faces {
            need(
                format!("下拉箭头 {arrow} on 输入框（{where_}）"),
                layered_contrast(arrow, ls),
                3.0,
            );
        }
        // ③ 开关（设置页卡片里）：半透明描边叠在轨道底上
        let mut off_track = card.clone();
        off_track.push(col(
            decl(off_track_rule, "background", "关态轨道"),
            "关态轨道",
        ));
        let mut ring_layers = off_track.clone();
        ring_layers.push(col(solid_border(off_track_rule, ".switch-knob"), "描边"));
        let off_ring = flat(&ring_layers);
        need(
            "开关关态描边 on 卡片".to_string(),
            layered_contrast(&off_ring, &card),
            3.0,
        );
        let off_knob = col(decl(off_knob_rule, "background", "关态 knob"), "关态 knob");
        need(
            "开关关态 knob on 关态轨道".to_string(),
            layered_contrast(&off_knob, &off_track),
            3.0,
        );
        let on_track = col(decl(on_track_rule, "background", "开态轨道"), "开态轨道");
        let on_edge = flat(&[
            flat(&card),
            on_track.clone(),
            col(decl(on_track_rule, "border-color", "开态描边"), "开态描边"),
        ]);
        need(
            "开关开态轨道边界 on 卡片".to_string(),
            layered_contrast(&on_edge, &card),
            3.0,
        );
        let on_knob = col(decl(on_knob_rule, "background", "开态 knob"), "开态 knob");
        let mut on_layers = card.clone();
        on_layers.push(on_track.clone());
        need(
            format!("开关开态 knob on {on_track}"),
            layered_contrast(&on_knob, &on_layers),
            3.0,
        );
        // ④ 滑杆 thumb：描边叠在 thumb 自己的底上（background-clip 缺省 border-box）
        let thumb_fill = col(decl(thumb_rule, "background", "thumb"), "thumb");
        let ring = flat(&[
            thumb_fill,
            col(solid_border(thumb_rule, "thumb"), "thumb 描边"),
        ]);
        need(
            "滑杆 thumb 描边 on 卡片".to_string(),
            layered_contrast(&ring, &card),
            3.0,
        );
        let mut unfilled = card.clone();
        unfilled.push(col("var(--hm-track)", "空轨道"));
        // 两段轨道共用可辨边界；填色允许随用户强调色变化。
        let edge = decl(range_rule, "outline", "轨道描边")
            .rsplit_once(' ')
            .expect("outline 的最后一项为颜色")
            .1;
        let edge = col(edge, "轨道描边");
        need(
            "滑杆两段轨道边界 on 卡片".to_string(),
            layered_contrast(&edge, &card),
            3.0,
        );
        need(
            "滑杆 thumb 描边 on 未填轨道".to_string(),
            layered_contrast(&ring, &unfilled),
            3.0,
        );
    }
    assert!(
        bad.is_empty(),
        "这些组合的非文本对比度不达标：\n{}",
        bad.join("\n")
    );
}

/* ───────────── D2-01：浅色主题进测试矩阵（侧栏 / 页头 / 卡片 / 输入框 × 两种基底） ───────────── */

/// 基底 × 系统偏好的四种组合（TS `[['dark', false], ['light', false], ['auto', true], ['auto', false]]`）。
const BASE_MODES: [(SkinBase, bool); 4] = [
    (SkinBase::Dark, false),
    (SkinBase::Light, false),
    (SkinBase::Auto, true),
    (SkinBase::Auto, false),
];

fn base_label(base: SkinBase, light: bool) -> String {
    let sys = match (base, light) {
        (SkinBase::Auto, true) => "(系统浅)",
        (SkinBase::Auto, false) => "(系统深)",
        _ => "",
    };
    format!("{}{sys}", base_name(base))
}

/// D2-01：基底切浅色 / 跟随系统 + 系统浅色而背景色仍是出厂深色时，主题整套变浅，侧栏 / 页头 / 卡片 / 输入框文字都 ≥4.5:1
#[test]
fn light_base_with_factory_dark_background_turns_whole_theme_light() {
    let mut cases: Vec<(String, SkinSettings, bool)> = Vec::new();
    for preset in PRESET_IDS {
        if preset == "photo" {
            continue; // 底色由底图决定
        }
        for (base, light) in BASE_MODES {
            for bg in bg_set(preset) {
                cases.push((
                    format!("{preset} / {} / {bg}", base_label(base, light)),
                    simple_pbb(preset, base, &bg),
                    light,
                ));
            }
        }
    }
    assert!(
        cases.len() >= 64,
        "只生成了 {} 个组合，扫描不作数",
        cases.len()
    );
    let mut bad: Vec<String> = Vec::new();
    for (label, s, light) in &cases {
        let skin = derive_simple(s, *light);
        let vars = main_vars(&skin);
        let want = resolve_skin_base(s.skin_base, *light);
        // 用户没动过的出厂底色（本侧 / 对侧 / 别的预设的默认）不该把基底选择架空
        if skin.base != want {
            bad.push(format!(
                "{label}：基底应为 {}，实际 {}",
                tone_name(want),
                tone_name(skin.base)
            ));
        }
        let tone = tone_of_color(var(&vars, "--hm-base"));
        if tone != skin.base {
            bad.push(format!(
                "{label}：data-base={} 但真实底色是{}",
                tone_name(skin.base),
                tone_name(tone)
            ));
        }
        for (pair, r) in main_pairs(&vars, skin.base) {
            if r < 4.5 {
                bad.push(format!("{label} {pair} → {r:.2}:1"));
            }
        }
    }
    assert!(
        bad.is_empty(),
        "这些组合在主窗上看不清：\n{}",
        bad.join("\n")
    );
}

/// D2-01：自定义背景色与基底明暗相反时，底色说了算 —— 调色板整套跟着换，侧栏不会浅底浅字
#[test]
fn custom_background_overrides_base_tone() {
    let mut bad: Vec<String> = Vec::new();
    for (base, bg, want) in [
        (SkinBase::Light, "#2a2a40", SkinTone::Dark),
        (SkinBase::Dark, "#e8e0d0", SkinTone::Light),
        (SkinBase::Auto, "#1e2a1e", SkinTone::Dark),
    ] {
        for preset in ["slate", "ink", "ivory", "high-contrast"] {
            let skin = derive_simple(&simple_pbb(preset, base, bg), true);
            let vars = main_vars(&skin);
            let label = format!("{preset} / {} / {bg}", base_name(base));
            if var(&vars, "--hm-base") != bg {
                bad.push(format!(
                    "{label}：自定义底色没生效（{}）",
                    var(&vars, "--hm-base")
                ));
            }
            if skin.base != want {
                bad.push(format!(
                    "{label}：基底应跟底色走 {}，实际 {}",
                    tone_name(want),
                    tone_name(skin.base)
                ));
            }
            for (pair, r) in main_pairs(&vars, skin.base) {
                if r < 4.5 {
                    bad.push(format!("{label} {pair} → {r:.2}:1"));
                }
            }
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// IR2-E-06：主窗强调色当图标 / 细线用时，侧栏 / 侧栏当前项 / 卡片 / 嵌套卡片都 ≥3:1，段位标注字（--hm-accent-text）在卡片上 ≥4.5
#[test]
fn accent_as_icon_meets_non_text_contrast_on_main_faces() {
    let mut accents: Vec<&str> = vec!["#3b8de0", "#2468c4"];
    for p in ACCENT_POINTS {
        if !accents.contains(&p) {
            accents.push(p);
        }
    }
    let mut cases: Vec<(String, SkinSettings, bool)> = Vec::new();
    for preset in PRESET_IDS {
        if preset == "photo" {
            continue; // 底色由底图决定（同 D2-01）
        }
        for (base, light) in BASE_MODES {
            for acc in &accents {
                cases.push((
                    format!("{preset} / {} / {acc}", base_label(base, light)),
                    SkinSettings {
                        skin_preset: preset.to_string(),
                        skin_base: base,
                        skin_accent: (*acc).to_string(),
                        ..simple()
                    },
                    light,
                ));
            }
        }
    }
    assert!(
        cases.len() >= 200,
        "只生成了 {} 个组合，扫描不作数",
        cases.len()
    );
    let mut bad: Vec<String> = Vec::new();
    for (label, s, light) in &cases {
        let skin = derive_simple(s, *light);
        let vars = main_vars(&skin);
        let th = thin(skin.base);
        let base = var(&vars, "--hm-base");
        let side = var(&vars, "--hm-base-sidebar");
        let faces: [(&str, Vec<String>); 5] = [
            ("base", layers(&[base])),
            ("侧栏", layers(&[side])),
            ("侧栏当前项", layers(&[side, th.active])),
            ("卡片", layers(&[base, th.card])),
            ("嵌套卡片", layers(&[base, th.card, th.card])),
        ];
        let acc = var(&vars, "--hm-accent");
        for (where_, ls) in &faces {
            let r = layered_contrast(acc, ls);
            if r < 3.0 {
                bad.push(format!("{label} --hm-accent {acc} on {where_} → {r:.2}"));
            }
        }
        let acc_text = var(&vars, "--hm-accent-text");
        for (where_, ls) in &faces[3..] {
            let r = layered_contrast(acc_text, ls);
            if r < 4.5 {
                bad.push(format!(
                    "{label} --hm-accent-text {acc_text} on {where_} → {r:.2}"
                ));
            }
        }
    }
    assert!(
        bad.is_empty(),
        "这些组合的强调色图标 / 标注看不清：\n{}",
        bad.join("\n")
    );

    // 深色出厂值不受护栏影响（六个预校验色点在深色各层本就 ≥3.6）
    assert_eq!(
        var(&main_vars(&derive_simple(&simple(), false)), "--hm-accent"),
        "#3b8de0"
    );
    // 反证：修前石板 + 浅色基底原样沿用 #3b8de0，压在侧栏当前项上确实 <3
    let slate_light = main_vars(&derive_simple(
        &SkinSettings {
            skin_base: SkinBase::Light,
            ..simple()
        },
        false,
    ));
    assert!(
        layered_contrast(
            "#3b8de0",
            &layers(&[
                var(&slate_light, "--hm-base-sidebar"),
                thin(SkinTone::Light).active
            ])
        ) < 3.0,
        "#3b8de0 在浅色侧栏当前项上本应 <3（IR2-E-06 实测 2.34）"
    );
    assert_ne!(
        var(&slate_light, "--hm-accent"),
        "#3b8de0",
        "石板 + 浅色基底的强调色应已压暗"
    );
}

/// IR2-E-06：段位 / MMR 折线的末点标注是 11px 文字，走 --hm-accent-text 而不是继承 --hm-accent
#[test]
fn rank_spark_label_uses_accent_text_token() {
    let css = read_repo("src/renderer/styles/main.css");
    let at = css
        .find(".rank-spark-label {")
        .expect("main.css 缺 .rank-spark-label");
    assert!(at > 0);
    let end = css[at..].find('}').map_or(css.len(), |i| at + i);
    let body = &css[at..end];
    // /color:\s*var\(--hm-accent-text\)/
    let ok = body.match_indices("color:").any(|(i, m)| {
        body[i + m.len()..]
            .trim_start()
            .starts_with("var(--hm-accent-text)")
    });
    assert!(
        ok,
        ".rank-spark-label 的 color 应是 var(--hm-accent-text)：{body}"
    );
}

/// D2-01：高级层 JSON 写出「浅基底 + 深底色」时，侧栏 / 页头 / 线跟真实底色走
#[test]
fn advanced_json_light_base_with_dark_color_follows_real_base() {
    let text = json!({ "base": "light", "surface": { "baseColor": "#161820" } }).to_string();
    let res = validate_skin_str(&text, &derive_simple(&simple(), false));
    assert!(res.ok, "{:?}", res.errors);
    let vars = main_vars(&res.skin);
    assert_eq!(var(&vars, "--hm-base"), "#161820");
    assert_eq!(
        tone_of_color(var(&vars, "--hm-base-sidebar")),
        SkinTone::Dark
    );
    assert_eq!(
        tone_of_color(var(&vars, "--hm-base-elevated")),
        SkinTone::Dark
    );
    // 线画在底上：深底配浅线
    assert_eq!(tone_of_color(var(&vars, "--hm-line")), SkinTone::Light);
    let bad: Vec<String> = main_pairs(&vars, SkinTone::Dark)
        .into_iter()
        .filter(|(_, r)| *r < 4.5)
        .map(|(pair, r)| format!("{pair} → {r:.2}"))
        .collect();
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// D2-01：设置页切基底时，与新基底明暗相反的背景色一并换成该预设在新基底下的底色
#[test]
fn base_switch_patch_rewrites_opposite_background() {
    let patch = |s: SkinSettings, next: SkinBase, pl: bool| base_switch_patch(&s, next, pl);
    let want = |base: SkinBase, bg: Option<&str>| BaseSwitchPatch {
        skin_base: base,
        skin_bg_color: bg.map(str::to_string),
    };
    // 出厂深色底 + 点「浅色」→ 连同背景色一起写（像 presetPatch 一样），取色器回显与实际一致
    assert_eq!(
        patch(simple(), SkinBase::Light, false),
        want(SkinBase::Light, Some("#f2f2f5"))
    );
    // 同向不动背景色
    assert_eq!(
        patch(
            simple_pbb("slate", SkinBase::Light, "#f2f2f5"),
            SkinBase::Dark,
            false
        ),
        want(SkinBase::Dark, Some("#151517"))
    );
    assert_eq!(
        patch(
            simple_pbb("slate", SkinBase::Dark, "#202030"),
            SkinBase::Dark,
            false
        ),
        want(SkinBase::Dark, None)
    );
    // 预设只写了深色底（炭墨）：浅色一侧回落到默认调色板的浅底
    assert_eq!(
        patch(
            simple_pbb("ink", SkinBase::Dark, "#0f0f10"),
            SkinBase::Light,
            false
        ),
        want(SkinBase::Light, Some("#f2f2f5"))
    );
    // 跟随系统：按点下时的系统偏好落档
    assert_eq!(
        patch(simple(), SkinBase::Auto, true),
        want(SkinBase::Auto, Some("#f2f2f5"))
    );
    assert_eq!(
        patch(simple(), SkinBase::Auto, false),
        want(SkinBase::Auto, None)
    );
    // 自定义深色底 + 点浅色：同样换掉（否则底色说了算，点了等于没点）
    assert_eq!(
        patch(
            simple_pbb("slate", SkinBase::Dark, "#202030"),
            SkinBase::Light,
            false
        ),
        want(SkinBase::Light, Some("#f2f2f5"))
    );
}

/* ───────────── D1-09：shared 层只产出码与参数，人话交给 locale ───────────── */

/// D1-09：校验 / 守卫 / 兜底只产出 {code, params}（无中文），每个码两份 locale 都有 skin.issue.<code> 且占位符对得上
#[test]
fn issues_are_codes_with_params_and_every_code_has_locale_templates() {
    let zh: serde_json::Map<String, Value> =
        serde_json::from_str(&read_repo("locales/zh-CN.json")).expect("zh-CN.json");
    let en: serde_json::Map<String, Value> =
        serde_json::from_str(&read_repo("locales/en-US.json")).expect("en-US.json");
    let d = default_skin();
    let mut issues: Vec<SkinIssue> = Vec::new();
    let mut collect = |r: SkinValidation| {
        issues.extend(r.warnings);
        issues.extend(r.errors);
    };
    collect(validate_skin_str("{bad", &d));
    collect(validate_skin_str(&"x".repeat(MAX_SKIN_JSON_BYTES + 1), &d));
    collect(validate_skin_str("[]", &d));
    collect(validate_skin_str(
        &json!({ "schemaVersion": 0 }).to_string(),
        &d,
    ));
    collect(validate_skin_str(
        &json!({ "schemaVersion": SKIN_SCHEMA_VERSION + 1 }).to_string(),
        &d,
    ));
    let mut strict = default_skin();
    strict.motion.reduce = true;
    collect(validate_skin_str(
        &json!({
            "surface": { "baseColor": "url(x)", "surfaceRgb": "nope", "image": { "src": "http://evil" } },
            "overlay": { "rowRgb": "1 2", "stageBg": "x", "maskBg": "rgba(0,0,0,.5)", "glassMinAlpha": 0.2 },
            "motion": { "reduce": false },
            "semantic": { "classScheme": "x", "semanticScheme": "x", "classColors": {} },
            "extra": 1
        }).to_string(),
        &strict,
    ));
    let mut guard: Vec<SkinIssue> = Vec::new();
    let _ = skin_to_css_vars(
        &derive_simple(&accent("#e0a13a"), false),
        SkinHost::Main,
        Some(&mut guard),
    );
    let _ = skin_to_css_vars(
        &derive_simple(&accent("#9a7fd0"), false),
        SkinHost::Main,
        Some(&mut guard),
    );
    let mut low = derive_simple(&simple(), false);
    low.text.primary = SkinColor::single("#1a1a1a");
    low.status.ok = SkinColor::single("#161616");
    let _ = skin_to_css_vars(&low, SkinHost::Main, Some(&mut guard));
    issues.extend(guard);

    assert!(
        issues.len() >= 15,
        "只收集到 {} 条，覆盖面不作数",
        issues.len()
    );
    let mut bad: Vec<String> = Vec::new();
    let mut codes: BTreeSet<&str> = BTreeSet::new();
    for issue in &issues {
        codes.insert(issue.code.as_str());
        let dump = format!("{issue:?}");
        if dump.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c)) {
            bad.push(format!("带中文：{dump}"));
        }
        for (lang, table) in [("zh-CN", &zh), ("en-US", &en)] {
            let key = format!("skin.issue.{}", issue.code.as_str());
            let Some(tpl) = table.get(&key).and_then(Value::as_str) else {
                bad.push(format!("{lang} 缺 {key}"));
                continue;
            };
            for name in placeholders(tpl) {
                if issue.param(&name).is_none() {
                    bad.push(format!(
                        "{lang} {key} 要 {{{name}}}，{:?} 没给",
                        issue.params
                    ));
                }
            }
        }
    }
    assert!(
        codes.len() >= 12,
        "只覆盖到 {} 种码：{}",
        codes.len(),
        codes.iter().copied().collect::<Vec<_>>().join(", ")
    );
    assert!(bad.is_empty(), "{}", bad.join("\n"));
    // 码表与 locale 一一对应（SKIN_ISSUE_CODES 是全集）
    for code in SKIN_ISSUE_CODES {
        let key = format!("skin.issue.{}", code.as_str());
        assert!(zh.contains_key(&key) && en.contains_key(&key), "{key}");
    }
}

/// 模板里的 `{name}` 占位符（`/\{(\w+)\}/g`）。
fn placeholders(tpl: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = tpl;
    while let Some(open) = rest.find('{') {
        let after = &rest[open + 1..];
        let name: String = after
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
            .collect();
        if !name.is_empty() && after[name.len()..].starts_with('}') {
            out.push(name.clone());
            rest = &after[name.len() + 1..];
        } else {
            rest = after;
        }
    }
    out
}

/* ───────────────────────── 舞台格（D2-05） ───────────────────────── */

/// 舞台格文字与语义色：任何预设 / 基底 / 背景色下都按深底派生，黑 / 灰 / 白游戏画面上都读得出（D2-05）
#[test]
fn stage_text_readable_over_any_game_pixels() {
    let mut cases: Vec<(String, SkinSettings)> = Vec::new();
    for preset in PRESET_IDS {
        for base in [SkinBase::Dark, SkinBase::Light] {
            for bg in ["#151517", "#f2f2f5"] {
                cases.push((
                    format!("{preset} / {} / {bg}", base_name(base)),
                    simple_pbb(preset, base, bg),
                ));
            }
        }
    }
    assert!(
        cases.len() >= 30,
        "只生成了 {} 个组合，扫描不作数",
        cases.len()
    );
    // 舞台上真的会被当作文字色用的那几个（overlay.css 舞台段 + 低样本 / 影响值）
    let body = [
        "--hm-stage-text",
        "--hm-stage-text-2",
        "--hm-stage-ok-text",
        "--hm-stage-err-text",
        "--hm-stage-warn-text",
        "--hm-stage-sample-text",
        "--hm-stage-unknown",
    ];
    let mut bad: Vec<String> = Vec::new();
    for (label, s) in &cases {
        let vars = overlay_vars(&derive_simple(s, false));
        let stage_bg = var(&vars, "--hm-stage-bg");
        // 舞台底 .82 不透明：正下方恰是纯白像素时最亮。舞台字按大字 3:1
        for (game, min) in [(0.0, 4.5), (128.0, 4.5), (255.0, 3.0)] {
            let bg = stage_over(stage_bg, game);
            for key in body.iter().copied().chain(["--hm-stage-text-3"]) {
                let floor = if key == "--hm-stage-text-3" { 3.0 } else { min };
                let r = contrast_ratio(var(&vars, key), &bg).unwrap_or_else(|| {
                    panic!("{label} 的 {key} 解析不出颜色（{}）", var(&vars, key))
                });
                if r < floor {
                    bad.push(format!(
                        "{label} {key}={} on {bg}（游戏像素 {game}）→ {r:.2}:1",
                        var(&vars, key)
                    ));
                }
            }
        }
    }
    assert!(
        bad.is_empty(),
        "这些组合的舞台文字看不清：\n{}",
        bad.join("\n")
    );
}

/// 舞台格与基底无关：同一预设深 / 浅两档（含「基底浅 + 背景深」混搭）舞台色一致（O-06）
#[test]
fn stage_tokens_do_not_depend_on_base() {
    let mut compared = 0;
    for preset in PRESET_IDS {
        let stage_of = |base: SkinBase, bg: &str| -> SkinVars {
            overlay_vars(&derive_simple(&simple_pbb(preset, base, bg), false))
                .into_iter()
                .filter(|(k, _)| k.starts_with("--hm-stage-"))
                .collect()
        };
        let dark = stage_of(SkinBase::Dark, "#151517");
        assert!(dark.len() >= 20, "{preset}：舞台令牌只有 {} 个", dark.len());
        for bg in ["#f2f2f5", "#151517"] {
            if matches!(preset, "alabaster" | "dusk" | "linked") {
                // v2 themes intentionally follow the selected tone on the stage.
                assert_eq!(
                    stage_of(SkinBase::Light, bg)["--hm-stage-bg"],
                    "rgba(250,249,245,.94)"
                );
                compared += 1;
                continue;
            }
            assert_eq!(
                stage_of(SkinBase::Light, bg),
                dark,
                "{preset} / light / {bg}"
            );
            compared += 1;
        }
    }
    assert!(compared >= 16);
    // 色盲方案的意义是换色：舞台上也得是换过的那套，不能被锁回默认的红绿
    let cb = overlay_vars(&derive_simple(
        &SkinSettings {
            skin_base: SkinBase::Light,
            skin_semantic_scheme: SkinSemanticScheme::Deuteranopia,
            ..simple()
        },
        false,
    ));
    let slate = overlay_vars(&derive_simple(
        &SkinSettings {
            skin_base: SkinBase::Light,
            ..simple()
        },
        false,
    ));
    assert_ne!(var(&cb, "--hm-stage-ok"), var(&slate, "--hm-stage-ok"));
    assert_eq!(
        var(&cb, "--hm-stage-ok"),
        semantic_scheme_colors(SkinSemanticScheme::Deuteranopia).ok
    );
}

/* ───────────────────────── 宿主 VM（本包新增，TS 无对应） ───────────────────────── */

/// `skin_frame_vm`：主窗 / 悬浮层两套与 TS 注入器同口径（data-base 按真实底色、data-tile-tone 按面板面、
/// 悬浮层钳 `--panel-alpha`），`auto` 基底另带系统浅色两套。
#[test]
fn skin_frame_vm_matches_the_injector() {
    let s = simple();
    let vm = skin_frame_vm(&s, 0.3);
    let skin = resolve_skin(&s, false);
    assert_eq!(vm.main.css_vars, main_vars(&skin));
    assert_eq!(vm.overlay.css_vars, overlay_vars(&skin));
    assert_eq!(vm.main.base, SkinTone::Dark);
    assert_eq!(vm.overlay.tile_tone, SkinTone::Dark);
    assert_eq!(vm.main.panel_alpha, None);
    assert_eq!(vm.overlay.panel_alpha, Some(0.4), "深色面板只受 .4 下限");
    assert!(vm.auto_light.is_none());
    // 象牙 + 深色基底：主窗翻回深底，面板面仍是浅面 → tile 浅、alpha 钳 .55（IR2-F-01）
    let ivory_dark = SkinSettings {
        skin_preset: "ivory".to_string(),
        skin_bg_color: "#f2f2f5".to_string(),
        ..simple()
    };
    let vm = skin_frame_vm(&ivory_dark, 0.3);
    assert_eq!(vm.main.base, SkinTone::Dark);
    assert_eq!(vm.overlay.tile_tone, SkinTone::Light);
    assert_eq!(vm.overlay.panel_alpha, Some(0.55));
    // 高级层坏 JSON 不采纳：令牌表与简单层一致
    let broken = SkinSettings {
        skin_advanced_json: r#"{"surface":{"baseColor":"url(x)"}}"#.to_string(),
        ..simple()
    };
    assert_eq!(
        skin_frame_vm(&broken, 0.9).main.css_vars,
        main_vars(&derive_simple(&broken, false))
    );
    // auto：系统浅色那一套
    let auto = SkinSettings {
        skin_base: SkinBase::Auto,
        ..simple()
    };
    let vm = skin_frame_vm(&auto, 0.9);
    let light = vm.auto_light.expect("auto 基底带系统浅色两套");
    assert_eq!(light.main.base, SkinTone::Light);
    assert_eq!(light.main.css_vars, main_vars(&resolve_skin(&auto, true)));
    assert_eq!(vm.main.css_vars, main_vars(&resolve_skin(&auto, false)));
}

/// 宿主写入闸：两档基底任一 `ok` 即接受；体积 / 解析 / schema / 白名单照拒。
#[test]
fn advanced_json_gate_accepts_whatever_the_renderer_could_accept() {
    assert!(advanced_json_accepted("{}"));
    assert!(advanced_json_accepted(""));
    // 成对颜色只有浅色一侧合法：深色基底下非法、浅色基底下合法 → 放行
    let one_side = json!({
        "surface": { "baseColor": { "light": "#ffffff", "dark": "url(x)" } }
    })
    .to_string();
    assert!(!validate_skin_str(&one_side, &default_skin()).ok);
    assert!(advanced_json_accepted(&one_side));
    for bad in [
        "{ not json".to_string(),
        "[]".to_string(),
        r#"{"schemaVersion":2}"#.to_string(),
        r#"{"overlay":{"maskBg":"rgba(0,0,0,.5)"}}"#.to_string(),
        "x".repeat(MAX_SKIN_JSON_BYTES + 1),
    ] {
        assert!(
            !advanced_json_accepted(&bad),
            "{}",
            &bad[..bad.len().min(40)]
        );
    }
}

/// r10-accept-fix4（R10-X1）：宿主闸的原因与 TS `validateSkin(text, 深色基底 fallback).errors` 同码同参；放行回空表；
/// 提示码的线上字面量 = `as_str`（= locale 键 `skin.issue.<code>`），`SkinIssueVM` 往返不丢参数、无参数的码不写 `params`。
#[test]
fn gate_issues_are_the_dark_base_errors_on_the_wire() {
    for code in SKIN_ISSUE_CODES {
        assert_eq!(
            serde_json::to_value(code).expect("序列化"),
            Value::from(code.as_str())
        );
        let back: SkinIssueCode = serde_json::from_value(Value::from(code.as_str())).expect("读回");
        assert_eq!(back, code);
    }
    // 放行：空表（与 advanced_json_accepted 逐条一致）
    let one_side = json!({
        "surface": { "baseColor": { "light": "#ffffff", "dark": "url(x)" } }
    })
    .to_string();
    for ok in ["{}", "", one_side.as_str()] {
        assert!(advanced_json_issues(ok).is_empty(), "{ok}");
        assert!(advanced_json_accepted(ok), "{ok}");
    }
    // 不放行：深色基底那一档的 errors，逐条同 validateSkin
    let two = json!({
        "surface": { "line": "url(x)" },
        "overlay": { "maskBg": "rgba(0,0,0,.5)" }
    })
    .to_string();
    let issues = advanced_json_issues(&two);
    assert_eq!(issues, validate_skin_str(&two, &default_skin()).errors);
    assert_eq!(
        serde_json::to_value(issues.iter().map(SkinIssue::to_vm).collect::<Vec<_>>())
            .expect("序列化"),
        json!([
            { "code": "badColor", "params": { "path": "surface.line" } },
            { "code": "maskOpaque" }
        ])
    );
    // 整份拒绝：那一条原因（数参按 f64 写出）
    let future = advanced_json_issues(r#"{"schemaVersion":2}"#);
    assert_eq!(future.len(), 1);
    let vm = future[0].to_vm();
    assert_eq!(
        serde_json::to_string(&vm).expect("序列化"),
        r#"{"code":"schemaVersionTooNew","params":{"v":2.0,"max":1.0}}"#
    );
    let back: SkinIssueVM =
        serde_json::from_str(r#"{"code":"schemaVersionTooNew","params":{"v":2,"max":1}}"#)
            .expect("JS 写出的整数读回");
    assert_eq!(back, vm);
    assert!(!advanced_json_issues("{ not json").is_empty());
    assert_eq!(
        advanced_json_issues(&"x".repeat(MAX_SKIN_JSON_BYTES + 1))[0].code,
        SkinIssueCode::TooLarge
    );
}

/// wp17 真机 U-3（冒烟 W-U3）：普通模式「外观」改过强调色，`derive_simple` 把 `accent.hover` / `accent.text`
/// 置空交给派生；这份皮肤序列化后要能原样通过高级层校验——旧口径把空串判成非法颜色，专家模式「另存为预设」
/// 弹「accent.hover 不是合法颜色」、预设存不进去，导出再导入同样被拦。`status.info` 空串（跟随强调色）同理。
/// 非空的非法颜色照旧报错。
#[test]
fn derived_empty_colors_survive_advanced_validation() {
    let skin = derive_simple(&accent("#e0a13a"), false);
    assert!(
        skin.accent.hover.is_blank() && skin.accent.text.is_blank(),
        "简单层改强调色后 hover / text 交给派生"
    );
    let text = serde_json::to_string(&skin).expect("序列化");
    let v = validate_skin_str(&text, &default_skin());
    assert!(v.ok, "派生空串不是非法颜色：{:?}", v.errors);
    assert!(
        v.skin.accent.hover.is_blank() && v.skin.accent.text.is_blank(),
        "空串原样保留"
    );

    let mut raw: Value = serde_json::from_str(&text).expect("解析");
    raw["status"]["info"] = json!("");
    let v = validate(raw.clone());
    assert!(v.ok, "status.info 空串 = 跟随强调色：{:?}", v.errors);
    raw["accent"]["hover"] = json!("not-a-color");
    let v = validate(raw);
    assert!(
        has_code(&v.errors, SkinIssueCode::BadColor),
        "非空的非法颜色照旧报错"
    );
}

/// v2: the factory theme presents a light workspace and dark game overlay from one setting.
#[test]
fn design_linked_theme_resolves_each_host_and_keeps_user_controls() {
    let s = SkinSettings::default();
    assert_eq!(
        s,
        SkinSettings::from_settings(&hm_contract::types::AppSettings::default())
    );
    let vm = skin_frame_vm(&s, 0.1);
    assert_eq!(vm.main.base, SkinTone::Light);
    assert_eq!(vm.overlay.base, SkinTone::Dark);
    assert_eq!(var(&vm.main.css_vars, "--hm-base"), "#f4f3ef");
    assert_eq!(var(&vm.main.css_vars, "--hm-surface-1"), "#ffffff");
    assert_eq!(var(&vm.overlay.css_vars, "--hm-row-rgb"), "34 38 48");
    assert_eq!(var(&vm.overlay.css_vars, "--hm-shade-rgb"), "34 38 48");
    assert_eq!(vm.overlay.panel_alpha, Some(0.4));
    let custom = SkinSettings {
        skin_class_scheme: SkinClassScheme::Frame,
        skin_semantic_scheme: SkinSemanticScheme::Deuteranopia,
        skin_advanced_json: r#"{"shape":{"radiusPanel":16}}"#.to_owned(),
        ..s
    };
    let custom = skin_frame_vm(&custom, 0.82);
    for host in [&custom.main, &custom.overlay] {
        assert_eq!(host.class_scheme, SkinClassScheme::Frame);
        assert_eq!(host.semantic_scheme, SkinSemanticScheme::Deuteranopia);
        assert_eq!(var(&host.css_vars, "--hm-radius-panel"), "16px");
    }
    assert_eq!(custom.overlay.panel_alpha, Some(0.82));
}

#[test]
fn design_single_themes_keep_main_and_overlay_in_the_same_palette() {
    for (id, base, bg, expected, row) in [
        (
            "alabaster",
            SkinBase::Light,
            "#f4f3ef",
            SkinTone::Light,
            "255 255 255",
        ),
        (
            "dusk",
            SkinBase::Dark,
            "#181a20",
            SkinTone::Dark,
            "34 38 48",
        ),
    ] {
        let vm = skin_frame_vm(
            &SkinSettings {
                skin_preset: id.to_owned(),
                skin_base: base,
                skin_bg_color: bg.to_owned(),
                ..SkinSettings::default()
            },
            0.2,
        );
        assert_eq!(vm.main.base, expected);
        assert_eq!(vm.overlay.tile_tone, expected);
        assert_eq!(var(&vm.overlay.css_vars, "--hm-row-rgb"), row);
        assert_eq!(var(&vm.overlay.css_vars, "--hm-shade-rgb"), row);
        assert_eq!(
            vm.overlay.panel_alpha,
            Some(if expected == SkinTone::Light {
                0.55
            } else {
                0.4
            })
        );
    }
}
