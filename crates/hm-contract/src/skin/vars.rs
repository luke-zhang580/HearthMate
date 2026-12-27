//! 完整皮肤 → `--hm-*` 令牌表（[`skin_to_css_vars`] 及其护栏）。
//!
//! 本模块只产出 `--hm-*` 令牌的**字符串值**，不碰 DOM；消费方直接使用这些令牌。

use super::color::{
    adjust_lightness, hue_distance, hue_of, js_clamp, js_num_str, js_round, triple_rgb,
};
use super::presets::{
    def, semantic_scheme_colors, SemanticSchemeColors, ACCENT_POINTS, WARN_AMBER_FALLBACK,
    WARN_AMBER_FALLBACK_TEXT,
};
use super::{
    contrast, hue_too_close, luminance, over, parse_color, resolve_color, rgb_to_hex, tone_of, Rgb,
    SkinColor, SkinHost, SkinIssue, SkinIssueCode as Code, SkinJson, SkinTone, SkinVars,
    TileShadow,
};
use crate::skin::SkinSemanticScheme;

/// AA 正文门槛：primary 按钮 13px 字不是大字号，按 4.5:1 算。
pub const FILL_MIN_CONTRAST: f64 = 4.5;

/// 非文本（图标 / 细线 / 折线）的对比度门槛（WCAG 1.4.11）。
const NON_TEXT_MIN_CONTRAST: f64 = 3.0;

/// 舞台格上会用到的语义状态（info 走 accent，舞台上没有）。
pub const STAGE_STATUS_NAMES: [&str; 5] = ["ok", "warn", "err", "sample", "unknown"];

/// 实底填充上压的字色（tokens.css `--hm-text-on-accent`，两种基底都是白）。
const ON_ACCENT: Rgb = Rgb::opaque(255.0, 255.0, 255.0);

/// 舞台底按「叠在中灰上」判明暗。
const GAME_GRAY: Rgb = Rgb::opaque(128.0, 128.0, 128.0);

/// 解析失败时的中灰（状态色派生的兜底）。
const MID_GRAY: Rgb = Rgb::opaque(128.0, 128.0, 128.0);

// 护栏与最终令牌共用实底色，避免先算薄层、后输出另一套背景。
const DESIGN_CARD_FACE: (&str, &str) = ("#20242c", "#ffffff");
const DESIGN_INPUT_FACE: (&str, &str) = ("#2b303b", "#f0eee8");

/// 对比度模型使用的卡片与输入框薄叠加层色值。
/// alabaster / dusk / linked 的实际表面令牌另由 `design_surfaces` 派生。
const fn thin_layers(base: SkinTone) -> [Rgb; 2] {
    match base {
        SkinTone::Dark => [
            Rgb {
                r: 255.0,
                g: 255.0,
                b: 255.0,
                a: 0.045,
            },
            Rgb {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 0.28,
            },
        ],
        SkinTone::Light => [
            Rgb {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 0.035,
            },
            Rgb {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 0.05,
            },
        ],
    }
}

/// 主窗里 accent 当图标 / 细线用时压着的两种薄叠加层：侧栏当前项（`--hm-surface-active`）与卡片（`--hm-surface-1`）。
const fn accent_face_layers(base: SkinTone) -> (Rgb, Rgb) {
    match base {
        SkinTone::Dark => (
            Rgb {
                r: 255.0,
                g: 255.0,
                b: 255.0,
                a: 0.12,
            },
            Rgb {
                r: 255.0,
                g: 255.0,
                b: 255.0,
                a: 0.045,
            },
        ),
        SkinTone::Light => (
            Rgb {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 0.09,
            },
            Rgb {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 0.035,
            },
        ),
    }
}

/* ───────────────────────── 护栏 ───────────────────────── */

/// 按落盘后的十六进制值判定：取整可能把 4.50 抹成 4.49。
fn snap(c: Rgb) -> Rgb {
    parse_color(&rgb_to_hex(c)).unwrap_or(c)
}

/// 语义 token 的 `-text` 派生：朝对比度更高的方向提亮 / 压暗直到 ≥ 7:1 或到头（最多 6 档）。
fn text_variant(color: Rgb, bg: Rgb) -> String {
    let want_light = luminance(bg) < 0.5;
    let mut cur = color;
    for _ in 0..6 {
        if contrast(cur, bg) >= 7.0 {
            break;
        }
        cur = adjust_lightness(cur, want_light, 0.08);
    }
    rgb_to_hex(cur)
}

/// [`text_variant`] 的起点：琥珀回退的 warn 从它的设计字色起步（已达目标时原样保留，否则按底色调整），
/// 其余语义色从自身起步。
fn text_seed(name: &str, amber_warn: bool, rgb: Rgb) -> Rgb {
    if name == "warn" && amber_warn {
        parse_color(WARN_AMBER_FALLBACK_TEXT).unwrap_or(rgb)
    } else {
        rgb
    }
}

/// accent → 实底填充色：同色相往深推，直到白字 ≥ 4.5:1 或到头（最多 40 档）。
fn fill_variant(color: Rgb) -> Rgb {
    let mut cur = snap(color);
    for _ in 0..40 {
        if contrast(ON_ACCENT, cur) >= FILL_MIN_CONTRAST {
            break;
        }
        cur = snap(adjust_lightness(cur, false, 0.01));
    }
    cur
}

/// 一组承载面上最难的那一面的对比度。
fn worst_contrast(fg: Rgb, faces: &[Rgb]) -> f64 {
    faces
        .iter()
        .map(|bg| contrast(fg, *bg))
        .fold(f64::INFINITY, f64::min)
}

/// 半透明文字在最难的一层底上 < 4.5:1 时逐档（.02）加 alpha，最多加到不透明。
fn ensure_aa_alpha(value: &str, layers: &[Rgb]) -> String {
    let Some(c) = parse_color(value) else {
        return value.to_string();
    };
    if c.a >= 1.0 {
        return value.to_string();
    }
    let worst = |a: f64| worst_contrast(c.with_alpha(a), layers);
    if worst(c.a) >= FILL_MIN_CONTRAST {
        return value.to_string();
    }
    let mut a = c.a;
    while a < 1.0 && worst(a) < FILL_MIN_CONTRAST {
        a = (js_round((a + 0.02) * 100.0) / 100.0).min(1.0);
    }
    let a_str = js_num_str(a);
    let alpha = a_str
        .strip_prefix("0.")
        .map(|rest| format!(".{rest}"))
        .unwrap_or(a_str);
    format!(
        "rgba({},{},{},{alpha})",
        js_num_str(c.r),
        js_num_str(c.g),
        js_num_str(c.b)
    )
}

/// 卡名底片优先融入原承载面（先试行底、再试面板底）；仍不够时换黑/白实底，保留用户字色的 RGB。
/// 半透明字在最佳底上仍不足时只提高 alpha，不把自定义字色替换成正文色。
fn tile_text_pair(value: &str, primary: Rgb, secondary: Rgb) -> (String, String) {
    let c = parse_color(value).unwrap_or(ON_ACCENT);
    let primary = snap(primary);
    let secondary = snap(secondary);
    let black = Rgb::opaque(0.0, 0.0, 0.0);
    let white = ON_ACCENT;
    let bg = if contrast(c, primary) >= FILL_MIN_CONTRAST {
        primary
    } else if contrast(c, secondary) >= FILL_MIN_CONTRAST {
        secondary
    } else if contrast(c.with_alpha(1.0), black) >= contrast(c.with_alpha(1.0), white) {
        black
    } else {
        white
    };
    (ensure_aa_alpha(value, &[bg]), rgb_to_hex(bg))
}

/// 排除态的滤镜在 sRGB 中先转灰度，再把整行以 .8 合成到背底。
/// 不能用滤镜前的对比度选底：例如红字在黑底上通过，转灰度后却只剩暗灰。
fn excluded_contrast(fg: Rgb, bg: Rgb) -> f64 {
    let gray = |c: Rgb| {
        let value = c.r * 0.2126 + c.g * 0.7152 + c.b * 0.0722;
        Rgb::opaque(value, value, value)
    };
    let paint = gray(over(fg, bg));
    let face = gray(bg);
    [Rgb::opaque(0.0, 0.0, 0.0), ON_ACCENT]
        .into_iter()
        .map(|under| {
            contrast(
                over(paint.with_alpha(0.8), under),
                over(face.with_alpha(0.8), under),
            )
        })
        .fold(f64::INFINITY, f64::min)
}

fn excluded_text_pair(value: &str, primary: Rgb, secondary: Rgb) -> (String, String) {
    const MIN: f64 = 3.0;
    let c = parse_color(value).unwrap_or(ON_ACCENT);
    let primary = snap(primary);
    let secondary = snap(secondary);
    let black = Rgb::opaque(0.0, 0.0, 0.0);
    let bg = if excluded_contrast(c, primary) >= MIN {
        primary
    } else if excluded_contrast(c, secondary) >= MIN {
        secondary
    } else if excluded_contrast(c.with_alpha(1.0), black)
        >= excluded_contrast(c.with_alpha(1.0), ON_ACCENT)
    {
        black
    } else {
        ON_ACCENT
    };
    let mut alpha = c.a;
    while alpha < 1.0 && excluded_contrast(c.with_alpha(alpha), bg) < MIN {
        alpha = (js_round((alpha + 0.02) * 100.0) / 100.0).min(1.0);
    }
    let text = if alpha == c.a {
        value.to_owned()
    } else {
        format!(
            "rgba({},{},{},{})",
            js_num_str(c.r),
            js_num_str(c.g),
            js_num_str(c.b),
            js_num_str(alpha)
        )
    };
    (text, rgb_to_hex(bg))
}

/// 覆盖窗的普通、已知、未知、耗尽卡名各有自己的色阶，优先融入行底，不足再退面板底或黑白实底。
fn overlay_tile_texts(cx: &Ctx<'_>, out: &mut Out, guard: &mut Guard<'_>) {
    if cx.host == SkinHost::Main {
        return;
    }
    let row = triple_rgb(&cx.skin.overlay.row_rgb, (35.0, 36.0, 43.0));
    for (source, text, backing, secondary) in [
        (
            "--hm-text-on-tile",
            "--hm-text-on-tile",
            "--hm-tile-text-bg",
            row,
        ),
        (
            "--hm-accent-text",
            "--hm-tile-linked-text",
            "--hm-tile-linked-bg",
            cx.contrast_bg,
        ),
        (
            "--hm-text-2",
            "--hm-tile-unknown-text",
            "--hm-tile-unknown-bg",
            cx.contrast_bg,
        ),
        (
            "--hm-text-3",
            "--hm-tile-depleted-text",
            "--hm-tile-depleted-bg",
            cx.contrast_bg,
        ),
    ] {
        let original = out.get(source);
        let (fg, bg) = tile_text_pair(original, row, secondary);
        if fg != original {
            guard.fixed += 1;
        }
        out.set(text, fg);
        out.set(backing, bg);
    }
    let original = out.get("--hm-text-3");
    let (fg, bg) = excluded_text_pair(original, row, cx.contrast_bg);
    if fg != original {
        guard.fixed += 1;
    }
    out.set("--hm-tile-excluded-text", fg);
    out.set("--hm-tile-excluded-bg", bg);
}

/// 对比度兜底的计数与提示出口（舞台那套只计数、不出提示）。
struct Guard<'w> {
    warnings: Option<&'w mut Vec<SkinIssue>>,
    fixed: usize,
}

impl Guard<'_> {
    fn warn(&mut self, issue: SkinIssue) {
        if let Some(w) = self.warnings.as_deref_mut() {
            w.push(issue);
        }
    }

    /// 对比度兜底：< 3:1 时同色相 L±20，仍不足回 `fallback` 并提示。
    fn ensure_contrast(&mut self, value: &str, bg: Rgb, fallback: &str, path: &str) -> String {
        let Some(c) = parse_color(value) else {
            return fallback.to_string();
        };
        if contrast(c, bg) >= 3.0 {
            return value.to_string();
        }
        let lifted = adjust_lightness(c, luminance(bg) < 0.5, 0.2);
        if contrast(lifted, bg) >= 3.0 {
            self.fixed += 1;
            return rgb_to_hex(lifted);
        }
        self.warn(SkinIssue::text(Code::ContrastFallback, "path", path));
        fallback.to_string()
    }
}

/// 图标 / 细线色在一组承载面上都 ≥ 3:1：不够时同色相逐档（L ±.02）朝远离这组面的方向走，
/// 按落盘后的十六进制判定；走到明度边界仍不够就停在边界。承载面第一项定方向。
fn ensure_non_text_on_faces(value: &str, faces: &[Rgb], soft_pct: f64) -> String {
    let (Some(c), Some(first)) = (parse_color(value), faces.first()) else {
        return value.to_string();
    };
    // soft 背景保留强调色自己的 alpha，再乘 color-mix 的占比。
    // 先检查原样输出；需要调色时，每档都按最终落盘 hex 重新合成。
    let worst = |candidate: Rgb| {
        let soft = candidate.with_alpha(candidate.a * soft_pct / 100.0);
        faces.iter().fold(f64::INFINITY, |ratio, face| {
            ratio
                .min(contrast(candidate, *face))
                .min(contrast(candidate, over(soft, *face)))
        })
    };
    if worst(c) >= NON_TEXT_MIN_CONTRAST {
        return value.to_string();
    }
    let mut cur = snap(c.with_alpha(1.0));
    let towards_light = luminance(*first) < 0.5;
    for _ in 0..48 {
        if worst(cur) >= NON_TEXT_MIN_CONTRAST {
            break;
        }
        cur = snap(adjust_lightness(cur, towards_light, 0.02));
    }
    rgb_to_hex(cur)
}

/// 吸附到最近的预校验强调色点，且该点不得与任何状态色过近。
fn nearest_accent_point(accent: Rgb, avoid: &[&str]) -> String {
    let avoid: Vec<Rgb> = avoid.iter().filter_map(|c| parse_color(c)).collect();
    let hue = hue_of(accent);
    let mut ranked: Vec<(&str, Rgb)> = ACCENT_POINTS
        .iter()
        .filter_map(|hex| parse_color(hex).map(|rgb| (*hex, rgb)))
        .collect();
    ranked
        .sort_by(|a, b| hue_distance(hue_of(a.1), hue).total_cmp(&hue_distance(hue_of(b.1), hue)));
    ranked
        .iter()
        .find(|(_, rgb)| !avoid.iter().any(|c| hue_too_close(*rgb, *c)))
        .map_or(ACCENT_POINTS[0], |(hex, _)| *hex)
        .to_string()
}

/// `url()` 里的字符串转义：只允许我们自己产出的 `asset:` / `file:` / `data:` 三种前缀。
fn css_url(src: &str) -> String {
    src.chars()
        .filter(|c| !matches!(c, '"' | '\\' | '\n' | '\r'))
        .collect()
}

/* ───────────────────────── 明暗判据 ───────────────────────── */

/// 真实底色的明暗档：`skin.base` 只是调色板挑的哪一套（名义），真正画在屏上的底色是
/// `--hm-base`（`surface.baseColor` 解出来那个）。宿主属性 `data-base` / `color-scheme` 按它定。
#[must_use]
pub fn resolved_surface_tone(skin: &SkinJson) -> SkinTone {
    let base = skin.base;
    let base_color = resolve_color(
        &skin.surface.base_color,
        base,
        &resolve_color(&def().surface.base_color, base, "#151517"),
    );
    SkinTone::of_rgb(parse_color(&base_color).unwrap_or(Rgb::opaque(21.0, 21.0, 23.0)))
}

/// 卡图行（tile）所在面板面的明暗档：主窗与 `data-base` 同口径；悬浮层 /
/// 独立面板窗看面板面 `overlay.surfaceRgb`。宿主注入器把它写成 `html[data-tile-tone]`。
#[must_use]
pub fn tile_surface_tone(skin: &SkinJson, host: SkinHost) -> SkinTone {
    if host == SkinHost::Main {
        return resolved_surface_tone(skin);
    }
    tone_of(&skin.overlay.surface_rgb).unwrap_or_else(|| resolved_surface_tone(skin))
}

/* ───────────────────────── 令牌表 ───────────────────────── */

/// 令牌表构建器（插入序即输出序；同名再写保持原位）。
struct Out(SkinVars);

impl Out {
    fn set(&mut self, key: &str, value: impl Into<String>) {
        self.0.insert(key.to_string(), value.into());
    }

    fn get(&self, key: &str) -> &str {
        self.0.get(key).map_or("", String::as_str)
    }
}

fn mix(value: &str, pct: &str) -> String {
    format!("color-mix(in srgb, {value} {pct}%, transparent)")
}

/// 一帧派生的公共输入。
struct Ctx<'a> {
    skin: &'a SkinJson,
    host: SkinHost,
    base: SkinTone,
    light: bool,
    base_color: String,
    bg_rgb: Rgb,
    /// 真实底色明暗
    surf_base: SkinTone,
    /// 对比底：主窗是底色，悬浮层 / solo 是面板面
    contrast_bg: Rgb,
    /// 文字按对比底的明暗取
    text_base: SkinTone,
}

/// 语义方案（先定 ok / err / sample / warn，accent 守卫要用）。
struct Semantic {
    scheme: SemanticSchemeColors,
    is_default: bool,
    ok: String,
    err: String,
    sample: String,
    warn: String,
}

/// 主窗实际实底与通用薄层取最坏；只派生颜色，不提前写令牌，保持输出键序。
fn main_text_faces(cx: &Ctx<'_>, out: &Out) -> [Rgb; 8] {
    let thin = thin_layers(cx.surf_base);
    let card = over(thin[0], cx.bg_rgb);
    let actual = if matches!(cx.skin.name.as_str(), "alabaster" | "dusk" | "linked") {
        let light = cx.text_base == SkinTone::Light;
        let pick = |pair: (&str, &str), fallback| {
            parse_color(if light { pair.1 } else { pair.0 }).unwrap_or(fallback)
        };
        [
            pick(DESIGN_CARD_FACE, thin[0]),
            pick(DESIGN_INPUT_FACE, thin[1]),
        ]
    } else {
        thin
    };
    let actual_card = over(actual[0], cx.bg_rgb);
    [
        cx.bg_rgb,
        parse_color(out.get("--hm-base-sidebar")).unwrap_or(cx.bg_rgb),
        card,
        over(thin[1], cx.bg_rgb),
        over(thin[0], card),
        actual_card,
        over(actual[1], cx.bg_rgb),
        over(actual[0], actual_card),
    ]
}

/// 面 / 线：侧栏 / 浮起面 / 线按真实底色或面板面的明暗取；面与底色不同档、
/// 线与底色同档时回落到默认调色板在该侧的值。
fn surfaces(cx: &Ctx<'_>, out: &mut Out) {
    let skin = cx.skin;
    let d = def();
    let paint_base = if cx.host == SkinHost::Main {
        cx.surf_base
    } else {
        tile_surface_tone(skin, cx.host)
    };
    let surface_of = |c: &SkinColor, fallback: &SkinColor, line_like: bool, on: SkinTone| {
        let v = resolve_color(c, on, "");
        let tone = if v.is_empty() { None } else { tone_of(&v) };
        let fits = tone.is_some_and(|t| if line_like { t != on } else { t == on });
        if fits {
            v
        } else {
            resolve_color(fallback, on, &cx.base_color)
        }
    };
    let sidebar_src = if skin.surface.sidebar_color.is_blank() {
        SkinColor::Single(cx.base_color.clone())
    } else {
        skin.surface.sidebar_color.clone()
    };
    out.set(
        "--hm-base-sidebar",
        surface_of(&sidebar_src, &d.surface.sidebar_color, false, cx.surf_base),
    );
    out.set(
        "--hm-base-elevated",
        surface_of(
            &skin.surface.elevated_color,
            &d.surface.elevated_color,
            false,
            paint_base,
        ),
    );
    out.set(
        "--hm-line",
        surface_of(&skin.surface.line, &d.surface.line, true, paint_base),
    );
    out.set(
        "--hm-line-strong",
        surface_of(
            &skin.surface.line_strong,
            &d.surface.line_strong,
            true,
            paint_base,
        ),
    );
    let surface_rgb = if cx.host == SkinHost::Main {
        &skin.surface.surface_rgb
    } else {
        &skin.overlay.surface_rgb
    };
    out.set("--hm-surface-rgb", surface_rgb.as_str());
    out.set("--hm-row-rgb", skin.overlay.row_rgb.as_str());
    out.set("--hm-shade-rgb", skin.overlay.shade_rgb.as_str());
}

/// 文字三档 + 卡图行文字（按**真实底色**的明暗取，不按名义 base：深底 + 浅色调色板文字曾 1.05:1）。
fn texts(cx: &Ctx<'_>, out: &mut Out, guard: &mut Guard<'_>) {
    let skin = cx.skin;
    let d = def();
    let tb = cx.text_base;
    let primary_dflt = resolve_color(&d.text.primary, tb, "#f2f2f4");
    let primary = resolve_color(&skin.text.primary, tb, &primary_dflt);
    out.set(
        "--hm-text",
        guard.ensure_contrast(&primary, cx.contrast_bg, &primary_dflt, "text.primary"),
    );
    // 次要 / 三级文字同样过一遍对比度兜底
    let secondary_dflt = resolve_color(&d.text.secondary, tb, "");
    let secondary = resolve_color(&skin.text.secondary, tb, &secondary_dflt);
    out.set(
        "--hm-text-2",
        guard.ensure_contrast(
            &secondary,
            cx.contrast_bg,
            &secondary_dflt,
            "text.secondary",
        ),
    );
    let tertiary_dflt = resolve_color(&d.text.tertiary, tb, "");
    let tertiary = resolve_color(&skin.text.tertiary, tb, &tertiary_dflt);
    out.set(
        "--hm-text-3",
        guard.ensure_contrast(&tertiary, cx.contrast_bg, &tertiary_dflt, "text.tertiary"),
    );
    // 主窗二 / 三级字的 AA 护栏：叠在侧栏 / 卡片 / 输入框 / 嵌套卡片上也要 ≥ 4.5:1
    if cx.host == SkinHost::Main {
        let layers = main_text_faces(cx, out);
        for key in ["--hm-text-2", "--hm-text-3"] {
            let v = ensure_aa_alpha(out.get(key), &layers);
            out.set(key, v);
        }
    }
    out.set(
        "--hm-text-on-tile",
        resolve_color(&skin.text.on_tile, cx.base, "#ffffff"),
    );
    let no_shadow = skin.text.tile_shadow == TileShadow::Off || cx.light;
    let shadow = if no_shadow {
        "none"
    } else {
        "0 1px 1px rgba(0,0,0,.85), 0 0 2px rgba(0,0,0,.6)"
    };
    out.set("--hm-text-shadow", shadow);
    out.set(
        "--hm-gem-text-shadow",
        if cx.light {
            "0 1px 0 #3a3a3c, 0 -1px 0 #3a3a3c, 1px 0 0 #3a3a3c, -1px 0 0 #3a3a3c"
        } else {
            shadow
        },
    );
    // 底片的值覆盖浅面配方可能生效的全部情形；挂不挂由 tokens.css 按 data-base / data-tile-tone 决定
    let tile_bg = cx.light
        || cx.surf_base == SkinTone::Light
        || tile_surface_tone(skin, cx.host) == SkinTone::Light;
    out.set(
        "--hm-tile-text-bg",
        if tile_bg {
            "rgba(0,0,0,.55)"
        } else {
            "transparent"
        },
    );
}

fn semantic(cx: &Ctx<'_>) -> Semantic {
    let skin = cx.skin;
    let d = def();
    let base = cx.base;
    let scheme = semantic_scheme_colors(skin.semantic.semantic_scheme);
    let is_default = skin.semantic.semantic_scheme == SkinSemanticScheme::Default;
    // 非 default 方案下，方案值优先于 skin.status（色盲方案的意义就是强制换色）
    let status_of = |own: &SkinColor, dflt: &SkinColor, scheme_value: &str| {
        if is_default {
            resolve_color(own, base, &resolve_color(dflt, base, scheme_value))
        } else {
            scheme_value.to_string()
        }
    };
    Semantic {
        scheme,
        is_default,
        ok: status_of(&skin.status.ok, &d.status.ok, scheme.ok),
        err: status_of(&skin.status.err, &d.status.err, scheme.err),
        sample: status_of(&skin.status.sample, &d.status.sample, scheme.sample),
        warn: scheme.warn.map_or_else(
            || {
                resolve_color(
                    &skin.status.warn,
                    base,
                    &resolve_color(&d.status.warn, base, "#d9a441"),
                )
            },
            str::to_string,
        ),
    }
}

/// 强调色 + hue 守卫 + 对比度兜底 + 主窗图标护栏。改写 `sem.warn`（琥珀回退）。
fn accent_color(cx: &Ctx<'_>, out: &Out, sem: &mut Semantic, guard: &mut Guard<'_>) -> String {
    let skin = cx.skin;
    let d = def();
    let base = cx.base;
    let accent_dflt = resolve_color(&d.accent.color, base, "#3b8de0");
    let mut accent = resolve_color(&skin.accent.color, base, &accent_dflt);
    if let Some(accent_rgb) = parse_color(&accent) {
        if parse_color(&sem.warn).is_some_and(|w| hue_too_close(accent_rgb, w)) {
            // 金 / 琥珀区：不动 accent，改 warn 为橙
            sem.warn = WARN_AMBER_FALLBACK.to_string();
            guard.warn(SkinIssue::text(Code::WarnAmber, "c", WARN_AMBER_FALLBACK));
        }
        for (name, value) in [("ok", &sem.ok), ("err", &sem.err), ("sample", &sem.sample)] {
            if !parse_color(value).is_some_and(|other| hue_too_close(accent_rgb, other)) {
                continue;
            }
            let snapped = nearest_accent_point(
                accent_rgb,
                &[
                    sem.ok.as_str(),
                    sem.err.as_str(),
                    sem.sample.as_str(),
                    sem.warn.as_str(),
                ],
            );
            let mut issue = SkinIssue::text(Code::HueGuard, "name", name);
            issue
                .params
                .push(("c", super::SkinIssueParam::Text(snapped.clone())));
            guard.warn(issue);
            accent = snapped;
            break;
        }
    }
    accent = guard.ensure_contrast(&accent, cx.contrast_bg, &accent_dflt, "accent.color");
    if cx.host == SkinHost::Main {
        let sidebar = parse_color(out.get("--hm-base-sidebar")).unwrap_or(cx.bg_rgb);
        let (active, _) = accent_face_layers(cx.surf_base);
        let faces = main_text_faces(cx, out);
        accent = ensure_non_text_on_faces(
            &accent,
            &[
                faces[0],
                faces[1],
                faces[2],
                faces[3],
                faces[4],
                faces[5],
                faces[6],
                faces[7],
                over(active, sidebar),
            ],
            skin.accent.soft_pct,
        );
    }
    accent
}

/// 强调色派生档（hover / active / soft / line / text / 实底三档）。
fn accent_vars(cx: &Ctx<'_>, out: &mut Out, accent: &str) {
    let skin = cx.skin;
    let rgb = parse_color(accent).unwrap_or(Rgb::opaque(59.0, 141.0, 224.0));
    out.set("--hm-accent", accent);
    let hover = resolve_color(&skin.accent.hover, cx.base, "");
    out.set(
        "--hm-accent-hover",
        if hover.is_empty() {
            rgb_to_hex(adjust_lightness(rgb, !cx.light, 0.08))
        } else {
            hover
        },
    );
    out.set(
        "--hm-accent-active",
        rgb_to_hex(adjust_lightness(rgb, cx.light, 0.06)),
    );
    out.set(
        "--hm-accent-soft",
        mix(accent, &js_num_str(skin.accent.soft_pct)),
    );
    out.set(
        "--hm-accent-line",
        mix(accent, &js_num_str(skin.accent.line_pct)),
    );
    let text = resolve_color(&skin.accent.text, cx.base, "");
    out.set(
        "--hm-accent-text",
        if text.is_empty() {
            text_variant(rgb, cx.contrast_bg)
        } else {
            text
        },
    );
    // primary 按钮底：accent 对白字常常不到 4.5:1（默认 #3b8de0 只有 3.46:1），另派生一档实底；
    // hover / active 只往深走
    let fill = fill_variant(rgb);
    out.set("--hm-accent-fill", rgb_to_hex(fill));
    out.set(
        "--hm-accent-fill-hover",
        rgb_to_hex(adjust_lightness(fill, false, 0.04)),
    );
    out.set(
        "--hm-accent-fill-active",
        rgb_to_hex(adjust_lightness(fill, false, 0.08)),
    );
}

/// 状态六色 + `-soft` / `-line` / `-text`（ok / err 另有 `-fill`）+ 胜率三档别名。
fn status_vars(cx: &Ctx<'_>, out: &mut Out, sem: &Semantic, accent: &str, guard: &mut Guard<'_>) {
    let skin = cx.skin;
    let d = def();
    let info = resolve_color(&skin.status.info, cx.base, "");
    let unknown = resolve_color(
        &skin.status.unknown,
        cx.base,
        &resolve_color(&d.status.unknown, cx.base, "#8a93a8"),
    );
    let rows: [(&str, &str); 6] = [
        ("ok", sem.ok.as_str()),
        ("warn", sem.warn.as_str()),
        ("err", sem.err.as_str()),
        (
            "info",
            if info.is_empty() {
                accent
            } else {
                info.as_str()
            },
        ),
        ("sample", sem.sample.as_str()),
        ("unknown", unknown.as_str()),
    ];
    for (name, raw) in rows {
        let value = guard.ensure_contrast(raw, cx.contrast_bg, raw, &["status.", name].concat());
        let rgb = parse_color(&value).unwrap_or(MID_GRAY);
        out.set(&format!("--hm-{name}"), value.as_str());
        out.set(&format!("--hm-{name}-soft"), mix(&value, "14"));
        out.set(&format!("--hm-{name}-line"), mix(&value, "45"));
        let seed = text_seed(name, sem.warn == WARN_AMBER_FALLBACK, rgb);
        out.set(
            &format!("--hm-{name}-text"),
            text_variant(seed, cx.contrast_bg),
        );
        // 实底圆点（首启引导「已完成 / 出错」步骤的 .num）上压白色图标 / 数字
        if name == "ok" || name == "err" {
            out.set(
                &format!("--hm-{name}-fill"),
                rgb_to_hex(fill_variant(rgb.with_alpha(1.0))),
            );
        }
    }
    out.set("--hm-wr-high", "var(--hm-ok)");
    out.set("--hm-wr-mid", "var(--hm-text-2)");
    out.set("--hm-wr-low", "var(--hm-err)");
}

/// `--hm-stage-*`：舞台格（固定 `--hm-stage-bg`）上的文字 / 语义色 / 细线。
///
/// 舞台底是半透明的，背后是游戏画面：明暗按「叠在中灰上」判。皮肤与舞台同向时直接抄已算好的那套
/// （深色皮肤零变化）；反向时按同向皮肤的口径重算一套（浅色皮肤下的舞台与深色皮肤下同色）。
fn stage_vars(cx: &Ctx<'_>, out: &mut Out, sem: &Semantic) {
    let skin = cx.skin;
    let d = def();
    let stage = parse_color(&skin.overlay.stage_bg).unwrap_or(Rgb {
        r: 12.0,
        g: 12.0,
        b: 16.0,
        a: 0.82,
    });
    let stage_contrast_bg = over(stage, GAME_GRAY);
    let stage_base = SkinTone::of_rgb(stage_contrast_bg);
    let stage_tiers: [(&str, &str); 6] = if stage_base == SkinTone::Light {
        [
            ("--hm-stage-tier-s", "#b7791f"),
            ("--hm-stage-tier-a", "#256535"),
            ("--hm-stage-tier-b", "#1a4f99"),
            ("--hm-stage-tier-c", "#5e5380"),
            ("--hm-stage-tier-d", "#a65216"),
            ("--hm-stage-tier-e", "#9c3a30"),
        ]
    } else {
        [
            ("--hm-stage-tier-s", "#f5b83d"),
            ("--hm-stage-tier-a", "#6fb07a"),
            ("--hm-stage-tier-b", "#5aa0e8"),
            ("--hm-stage-tier-c", "#b9b0d0"),
            ("--hm-stage-tier-d", "#d98241"),
            ("--hm-stage-tier-e", "#d05a4e"),
        ]
    };
    for (k, v) in stage_tiers {
        out.set(k, v);
    }
    let amber_warn = sem.warn == WARN_AMBER_FALLBACK;
    let mut accent_guard = Guard {
        warnings: None,
        fixed: 0,
    };
    let stage_ok = stage_status_raw(cx, sem, "ok", stage_base, false);
    let stage_err = stage_status_raw(cx, sem, "err", stage_base, false);
    let stage_sample = stage_status_raw(cx, sem, "sample", stage_base, false);
    let mut stage_warn = stage_status_raw(cx, sem, "warn", stage_base, false);
    let accent_dflt = resolve_color(&d.accent.color, stage_base, "#3b8de0");
    let mut stage_accent = resolve_color(&skin.accent.color, stage_base, &accent_dflt);
    if let Some(accent_rgb) = parse_color(&stage_accent) {
        if parse_color(&stage_warn).is_some_and(|w| hue_too_close(accent_rgb, w)) {
            stage_warn = WARN_AMBER_FALLBACK.to_string();
        }
        for other in [&stage_ok, &stage_err, &stage_sample] {
            if parse_color(other).is_some_and(|o| hue_too_close(accent_rgb, o)) {
                stage_accent = nearest_accent_point(
                    accent_rgb,
                    &[
                        stage_ok.as_str(),
                        stage_err.as_str(),
                        stage_sample.as_str(),
                        stage_warn.as_str(),
                    ],
                );
                break;
            }
        }
    }
    let stage_accent = accent_guard.ensure_contrast(
        &stage_accent,
        stage_contrast_bg,
        &accent_dflt,
        "stage.accent.color",
    );
    let stage_accent_rgb = parse_color(&stage_accent).unwrap_or(Rgb::opaque(59.0, 141.0, 224.0));
    let stage_accent_text = resolve_color(&skin.accent.text, stage_base, "");
    out.set("--hm-stage-accent", stage_accent.as_str());
    out.set(
        "--hm-stage-accent-text",
        if stage_accent_text.is_empty() {
            text_variant(stage_accent_rgb, stage_contrast_bg)
        } else {
            stage_accent_text
        },
    );
    out.set(
        "--hm-stage-accent-line",
        mix(&stage_accent, &js_num_str(skin.accent.line_pct)),
    );
    // 调色板与文字都已是舞台这一侧（深色皮肤）才整套照抄；「基底浅 + 背景深」混搭下照抄会带上 1.1:1
    if skin.base == stage_base && cx.text_base == stage_base {
        let mut copied: Vec<(String, String)> = Vec::new();
        for key in ["text", "text-2", "text-3", "line"] {
            copied.push((
                format!("--hm-stage-{key}"),
                out.get(&format!("--hm-{key}")).to_string(),
            ));
        }
        for name in STAGE_STATUS_NAMES {
            for suffix in ["", "-text", "-line"] {
                copied.push((
                    format!("--hm-stage-{name}{suffix}"),
                    out.get(&format!("--hm-{name}{suffix}")).to_string(),
                ));
            }
        }
        for (k, v) in copied {
            out.set(&k, v);
        }
        return;
    }
    let bg = triple_rgb(
        if stage_base == SkinTone::Dark {
            d.overlay.surface_rgb.as_str()
        } else {
            "244 244 248"
        },
        (15.0, 16.0, 22.0),
    );
    // 舞台这套只是局部重映射：兜底提亮不进「已自动提亮 n 个颜色」的提示，也不进回退原因
    let mut scratch = Guard {
        warnings: None,
        fixed: 0,
    };
    let texts: [(&str, &SkinColor, &SkinColor, &str); 3] = [
        ("primary", &skin.text.primary, &d.text.primary, "#f2f2f4"),
        (
            "secondary",
            &skin.text.secondary,
            &d.text.secondary,
            "rgba(242,242,244,.64)",
        ),
        (
            "tertiary",
            &skin.text.tertiary,
            &d.text.tertiary,
            "rgba(242,242,244,.5)",
        ),
    ];
    for ((key, own, dflt, fallback), slot) in texts.into_iter().zip(["text", "text-2", "text-3"]) {
        let dflt = resolve_color(dflt, stage_base, fallback);
        let v = scratch.ensure_contrast(
            &resolve_color(own, stage_base, &dflt),
            bg,
            &dflt,
            &["stage.", key].concat(),
        );
        out.set(&format!("--hm-stage-{slot}"), v);
    }
    out.set(
        "--hm-stage-line",
        resolve_color(
            &skin.surface.line,
            stage_base,
            &resolve_color(&d.surface.line, stage_base, "rgba(255,255,255,.08)"),
        ),
    );
    for name in STAGE_STATUS_NAMES {
        let raw = stage_status_raw(cx, sem, name, stage_base, amber_warn);
        let value = scratch.ensure_contrast(&raw, bg, &raw, &["stage.", name].concat());
        let rgb = parse_color(&value).unwrap_or(MID_GRAY);
        out.set(&format!("--hm-stage-{name}"), value.as_str());
        let seed = text_seed(name, amber_warn, rgb);
        out.set(&format!("--hm-stage-{name}-text"), text_variant(seed, bg));
        out.set(&format!("--hm-stage-{name}-line"), mix(&value, "45"));
    }
}

/// 舞台上某语义状态的原色（按舞台这一侧取）。
fn stage_status_raw(
    cx: &Ctx<'_>,
    sem: &Semantic,
    name: &str,
    stage_base: SkinTone,
    amber_warn: bool,
) -> String {
    let skin = cx.skin;
    let d = def();
    let side = |own: &SkinColor, dflt: &SkinColor, last: &str| {
        resolve_color(own, stage_base, &resolve_color(dflt, stage_base, last))
    };
    match name {
        "warn" if amber_warn => WARN_AMBER_FALLBACK.to_string(),
        "warn" => sem.scheme.warn.map_or_else(
            || side(&skin.status.warn, &d.status.warn, ""),
            str::to_string,
        ),
        "unknown" => side(&skin.status.unknown, &d.status.unknown, "#8a93a8"),
        "ok" if !sem.is_default => sem.scheme.ok.to_string(),
        "err" if !sem.is_default => sem.scheme.err.to_string(),
        "sample" if !sem.is_default => sem.scheme.sample.to_string(),
        "ok" => side(&skin.status.ok, &d.status.ok, sem.scheme.ok),
        "err" => side(&skin.status.err, &d.status.err, sem.scheme.err),
        _ => side(&skin.status.sample, &d.status.sample, sem.scheme.sample),
    }
}

/// 悬浮层面、底图层、圆角与动效。
fn tail_vars(cx: &Ctx<'_>, out: &mut Out) {
    let skin = cx.skin;
    let ov = &skin.overlay;
    out.set("--hm-glass-blur", format!("{}px", js_num_str(ov.blur)));
    out.set("--hm-glass-saturate", js_num_str(ov.saturate));
    out.set(
        "--hm-chip-bg",
        format!(
            "rgba(var(--hm-surface-rgb) / {})",
            js_num_str(ov.chip_alpha)
        ),
    );
    out.set(
        "--hm-pop-bg",
        format!("rgba(var(--hm-surface-rgb) / {})", js_num_str(ov.pop_alpha)),
    );
    out.set("--hm-stage-bg", ov.stage_bg.as_str());
    out.set("--hm-mask-bg", ov.mask_bg.as_str());
    let image = if cx.host == SkinHost::Main {
        &skin.surface.image
    } else {
        &ov.image
    };
    out.set(
        "--hm-panel-image",
        if image.src.is_empty() {
            "none".to_string()
        } else {
            format!("url(\"{}\")", css_url(&image.src))
        },
    );
    out.set(
        "--hm-panel-size",
        match image.fit {
            crate::skin::SkinBgFit::Tile => "auto",
            crate::skin::SkinBgFit::Cover => "cover",
            crate::skin::SkinBgFit::Contain => "contain",
        },
    );
    out.set("--hm-panel-position", image.position.as_str());
    out.set(
        "--hm-panel-mask",
        js_num_str(js_clamp(image.mask, 0.3, 0.9)),
    );
    out.set(
        "--hm-panel-blur",
        format!("{}px", js_num_str(js_clamp(image.blur, 0.0, 20.0))),
    );
    let sh = &skin.shape;
    for (key, v) in [
        ("--hm-radius-xs", sh.radius_xs),
        ("--hm-radius-sm", sh.radius_sm),
        ("--hm-radius-md", sh.radius_md),
        ("--hm-radius-lg", sh.radius_lg),
        ("--hm-radius-panel", sh.radius_panel),
    ] {
        out.set(key, format!("{}px", js_num_str(v)));
    }
    let m = &skin.motion;
    let ms = |v: f64| {
        if m.reduce {
            "0ms".to_string()
        } else {
            format!("{}ms", js_num_str(v))
        }
    };
    out.set("--hm-motion-fast", ms(m.fast));
    out.set("--hm-motion-base", ms(m.base));
    out.set("--hm-motion-enter", ms(js_round(m.base * 0.94)));
}

/// 完整皮肤 → `--hm-*` 表。
///
/// `host` 决定表面 RGB、对比底与底图层取主窗还是悬浮层的那一份；`Solo` 与 `Overlay` 同表。
/// `warnings` 给了就收集回退 / 守卫产生的提示（回退原因行）。
#[must_use]
pub fn skin_to_css_vars(
    skin: &SkinJson,
    host: SkinHost,
    warnings: Option<&mut Vec<SkinIssue>>,
) -> SkinVars {
    let base = skin.base;
    let d = def();
    let base_color = resolve_color(
        &skin.surface.base_color,
        base,
        &resolve_color(&d.surface.base_color, base, "#151517"),
    );
    let bg_rgb = parse_color(&base_color).unwrap_or(Rgb::opaque(21.0, 21.0, 23.0));
    let overlay_bg = triple_rgb(&skin.overlay.surface_rgb, (15.0, 16.0, 22.0));
    let contrast_bg = if host == SkinHost::Main {
        bg_rgb
    } else {
        overlay_bg
    };
    let cx = Ctx {
        skin,
        host,
        base,
        light: base == SkinTone::Light,
        surf_base: SkinTone::of_rgb(bg_rgb),
        bg_rgb,
        contrast_bg,
        text_base: SkinTone::of_rgb(contrast_bg),
        base_color,
    };
    let mut out = Out(SkinVars::new());
    let mut guard = Guard { warnings, fixed: 0 };
    out.set("--hm-base", cx.base_color.as_str());
    surfaces(&cx, &mut out);
    texts(&cx, &mut out, &mut guard);
    let mut sem = semantic(&cx);
    let accent = accent_color(&cx, &out, &mut sem, &mut guard);
    accent_vars(&cx, &mut out, &accent);
    status_vars(&cx, &mut out, &sem, &accent, &mut guard);
    stage_vars(&cx, &mut out, &sem);
    tail_vars(&cx, &mut out);
    if matches!(skin.name.as_str(), "alabaster" | "dusk" | "linked") {
        design_surfaces(&cx, &mut out);
    }
    overlay_tile_texts(&cx, &mut out, &mut guard);
    if guard.fixed > 0 {
        let n = guard.fixed as f64;
        guard.warn(SkinIssue::num(Code::ContrastFixed, "n", n));
    }
    out.0
}

/// 新版实心卡片与半透明面板分别取色；不让旧的薄叠加层冲淡宣纸白。
fn design_surfaces(cx: &Ctx<'_>, out: &mut Out) {
    let light = cx.text_base == SkinTone::Light;
    let pick = |dark: &str, pale: &str| {
        if light {
            pale.to_owned()
        } else {
            dark.to_owned()
        }
    };
    for (key, dark, pale) in [
        ("--hm-surface-1", DESIGN_CARD_FACE.0, DESIGN_CARD_FACE.1),
        ("--hm-surface-3", DESIGN_INPUT_FACE.0, DESIGN_INPUT_FACE.1),
        (
            "--hm-surface-hover",
            "rgba(236,234,228,.06)",
            "rgba(26,25,23,.045)",
        ),
        (
            "--hm-surface-active",
            "rgba(115,162,204,.16)",
            "rgba(53,104,212,.10)",
        ),
        (
            "--hm-panel-head",
            "rgba(30,34,42,.92)",
            "rgba(240,238,230,.95)",
        ),
        ("--hm-pop-bg", "rgba(28,32,40,.98)", "rgba(252,251,248,.98)"),
        ("--hm-gold", "#d4a459", "#b67d1e"),
        (
            "--hm-gold-soft",
            "rgba(212,164,89,.16)",
            "rgba(182,125,30,.12)",
        ),
        (
            "--hm-gold-line",
            "rgba(212,164,89,.42)",
            "rgba(182,125,30,.38)",
        ),
        ("--hm-gem-unknown", "#303640", "#6c6a63"),
        ("--hm-gem-common", "#4a5568", "#5a6578"),
        ("--hm-gem-rare", "#2f66a8", "#2b62a8"),
        ("--hm-gem-epic", "#6e479e", "#6b449c"),
        (
            "--hm-gem-legendary",
            "linear-gradient(145deg, #d09438, #9e6316)",
            "linear-gradient(145deg, #d09438, #9e6316)",
        ),
        ("--hm-design-row-bg", "rgb(34 38 48)", "rgb(255 255 255)"),
        (
            "--hm-shadow-1",
            "0 4px 16px rgba(0,0,0,.28)",
            "0 2px 10px rgba(26,25,23,.05), 0 1px 2px rgba(26,25,23,.04)",
        ),
        (
            "--hm-shadow-pop",
            "0 16px 40px rgba(0,0,0,.52), 0 2px 8px rgba(0,0,0,.32)",
            "0 14px 34px rgba(26,25,23,.14), 0 2px 6px rgba(26,25,23,.08)",
        ),
    ] {
        out.set(key, pick(dark, pale));
    }
    // 卡名已经使用明暗适配的正文色，无需旧版浅色主题的黑色底片。
    out.set("--hm-tile-text-bg", "transparent");
    out.set(
        "--hm-text-shadow",
        pick("0 1px 2px rgba(0,0,0,.35)", "0 0 4px rgba(255,255,255,.9)"),
    );
}
