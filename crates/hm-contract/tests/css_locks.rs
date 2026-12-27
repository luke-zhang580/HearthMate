//! CSS / 文案源码锁里要按皮肤令牌算对比度的那几条（用户 2026-10-08 拍板：读 CSS / locales
//! 文本的断言写成 cargo 原生用例）。
//!
//! 同族其余纯文本锁在 `xtask/src/locks/`（`cargo test -p xtask`，用 xtask 已有的 regex）。下面几条要调本 crate 的
//! 真实令牌派生（`skin_to_css_vars` / `derive_simple` / `contrast` / `over`），放在本 crate 的集成测试里，xtask 不必
//! 为它们新增依赖。本 crate 不依赖 regex（依赖白名单，见 Cargo.toml），这几条要认的文本都是字面量或
//! 固定形状，按子串 / 手写扫描比对，逐处注明。
//!
//! 悬浮层宿主按序加载的样式表取契约常量 `hm_contract::overlay::OVERLAY_STYLESHEETS`（hm-ui 引导用同一份）；
//! 选择器匹配用下面只认简单选择器的匹配器（认不出的写法一律按「命不中 body」处理）。

use std::collections::BTreeMap;

use hm_contract::repo_root;
use hm_contract::skin::{
    base_switch_patch, contrast, derive_simple, luminance, over, parse_color, preset_bg_color,
    preset_skin, resolve_color, rgb_to_hex, skin_hosts_vm, skin_to_css_vars, Rgb, SkinHost,
    SkinSettings, SkinTone, SkinVars, ACCENT_POINTS, PRESET_IDS, WARN_AMBER_FALLBACK,
};
use hm_contract::types::SkinBase;

const TOKENS: &str = "crates/hm-ui/static/styles/tokens.css";
const OVERLAY: &str = "crates/hm-ui/static/styles/overlay.css";

/* ───────────────────────── 公共工具 ───────────────────────── */

/// 读仓库文件（`\r\n` 归一），UTF-16 长度须 > 1000（零匹配守卫第一层）。
fn read(rel: &str) -> String {
    let text = std::fs::read_to_string(repo_root!().join(rel))
        .unwrap_or_else(|e| panic!("读不到 {rel}：{e}"))
        .replace("\r\n", "\n");
    let len = text.encode_utf16().count();
    assert!(len > 1000, "{rel} 内容异常（{len} 字节），扫描不作数");
    text
}

/// 读仓库文件，不设长度守卫。
fn read_raw(rel: &str) -> String {
    std::fs::read_to_string(repo_root!().join(rel)).unwrap_or_else(|e| panic!("读不到 {rel}：{e}"))
}

/// 取一条规则的声明体（选择器首次出现处之后的第一个 `{` 到其后第一个 `}`）；找不到直接失败。
fn rule_body<'a>(css: &'a str, selector: &str) -> &'a str {
    let start = css
        .find(selector)
        .unwrap_or_else(|| panic!("找不到规则 {selector}"));
    let open = css[start..].find('{').map(|i| start + i);
    let close = open.and_then(|o| css[o..].find('}').map(|i| o + i));
    match (open, close) {
        (Some(o), Some(c)) if o > 0 && c > o => &css[o + 1..c],
        _ => panic!("{selector} 规则体不完整"),
    }
}

/// 去掉 CSS 块注释（等价于把 `/\/\*[\s\S]*?\*\//g` 的命中换成空串；未闭合的 `/*` 原样留着）。
fn strip_comments(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find("/*") {
        let Some(j) = rest[i + 2..].find("*/") else {
            break;
        };
        out.push_str(&rest[..i]);
        rest = &rest[i + 2 + j + 2..];
    }
    out.push_str(rest);
    out
}

/// JS `\s`（与 `char::is_whitespace` 的差别：认 U+FEFF、不认 U+0085）。
fn is_js_space(c: char) -> bool {
    c == '\u{FEFF}' || (c.is_whitespace() && c != '\u{85}')
}

/// `s.replace(/\s+/g, ' ')`。
fn collapse_ws(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_ws = false;
    for c in s.chars() {
        if is_js_space(c) {
            if !in_ws {
                out.push(' ');
            }
            in_ws = true;
        } else {
            out.push(c);
            in_ws = false;
        }
    }
    out
}

/// 规则体 → { --name: 压平空白后的值 }（去注释；prettier 折行的长值压成一行）：
/// `flat.matchAll(/(--[a-z0-9-]+):\s*([^;]+);/g)` 的手写等价（名字后紧跟 `:`，值到下一个 `;`、至少一个字符）。
fn decl_table(body: &str) -> BTreeMap<String, String> {
    let flat = collapse_ws(&strip_comments(body))
        .replace("( ", "(")
        .replace(" )", ")");
    let b = flat.as_bytes();
    let is_name = |c: u8| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-';
    let mut map = BTreeMap::new();
    let mut i = 0;
    while i + 2 < b.len() {
        if !(b[i] == b'-' && b[i + 1] == b'-' && is_name(b[i + 2])) {
            i += 1;
            continue;
        }
        let name_end = (i + 2..b.len())
            .find(|&k| !is_name(b[k]))
            .unwrap_or(b.len());
        let semi = flat[name_end..].find(';').map(|k| name_end + k);
        match (b.get(name_end), semi) {
            (Some(b':'), Some(semi)) if semi > name_end + 1 => {
                map.insert(
                    flat[i..name_end].to_string(),
                    flat[name_end + 1..semi]
                        .trim_matches(is_js_space)
                        .to_string(),
                );
                i = semi + 1;
            }
            _ => i += 1,
        }
    }
    map
}

/// 皮肤设置：出厂值上换预设 / 基底 / 底色。
fn settings(preset: &str, base: SkinBase, bg: Option<String>) -> SkinSettings {
    let mut s = SkinSettings {
        skin_preset: preset.to_string(),
        skin_base: base,
        ..SkinSettings::default()
    };
    if let Some(bg) = bg {
        s.skin_bg_color = bg;
    }
    s
}

/// 简单层派生后取指定宿主的令牌表（不收集提示）。
fn vars_of(s: &SkinSettings, prefers_light: bool, host: SkinHost) -> SkinVars {
    skin_to_css_vars(&derive_simple(s, prefers_light), host, None)
}

/// 应用里该宿主实际注入的令牌表：宿主经 `skin_hosts_vm` 出表，双态联动的悬浮层换成暮云水墨 · 深色
/// （[`vars_of`] 不经这一步）。独立面板窗与悬浮层同表。
fn host_vars(s: &SkinSettings, prefers_light: bool, host: SkinHost) -> SkinVars {
    // 悬浮层不透明度只进 panelAlpha、不进令牌表，取出厂值
    let hosts = skin_hosts_vm(s, 0.94, prefers_light);
    if host == SkinHost::Main {
        hosts.main.css_vars
    } else {
        hosts.overlay.css_vars
    }
}

/// 出厂设置下悬浮层（含独立面板窗）实际注入的令牌表：暮云水墨 · 深色。
fn factory_overlay_vars() -> SkinVars {
    host_vars(&SkinSettings::default(), false, SkinHost::Overlay)
}

/// 令牌值；表里没有就失败。
fn var<'a>(vars: &'a SkinVars, name: &str) -> &'a str {
    vars.get(name)
        .map(String::as_str)
        .unwrap_or_else(|| panic!("令牌表缺 {name}"))
}

/// `"r g b"` 三元组 → 不透明色（`v.trim().split(/\s+/).map(Number)`）；解析不了就失败。
fn triple(v: &str) -> Rgb {
    let n: Vec<f64> = v
        .split(is_js_space)
        .filter(|p| !p.is_empty())
        .map(|p| p.parse().unwrap_or(f64::NAN))
        .collect();
    assert!(
        n.len() >= 3 && n[..3].iter().all(|x| x.is_finite()),
        "不是 \"r g b\" 三元组：{v}"
    );
    Rgb::opaque(n[0], n[1], n[2])
}

/// CSS 颜色字面量 → 颜色；解析不了就失败。
fn color_of(value: Option<&str>, what: &str) -> Rgb {
    let value = value
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| panic!("{what}：取不到颜色"));
    parse_color(value).unwrap_or_else(|| panic!("{what}：解析不了颜色 {value}"))
}

fn gray(v: f64) -> Rgb {
    Rgb::opaque(v, v, v)
}

/// 相对亮度的明暗档（<.5 记深）：L = 对黑的比值 × .05 − .05。
fn tone_of(c: Rgb) -> SkinTone {
    let lum = contrast(c.with_alpha(1.0), gray(0.0)) * 0.05 - 0.05;
    if lum < 0.5 {
        SkinTone::Dark
    } else {
        SkinTone::Light
    }
}

fn base_of(tone: SkinTone) -> SkinBase {
    match tone {
        SkinTone::Dark => SkinBase::Dark,
        SkinTone::Light => SkinBase::Light,
    }
}

/* ───────────────────────── 悬浮层文字 ───────────────────────── */

/// 战棋英雄名走 --hm-text，浅色皮肤下压在 .98 shade 上仍读得出。
#[test]
fn d2_06_bg_hero_name_reads_on_098_shade() {
    let css = read(OVERLAY);
    let name = rule_body(&css, ".bg-hero-row .name {");
    assert!(
        name.contains("color: var(--hm-text);"),
        ".bg-hero-row .name 应取 --hm-text"
    );
    assert!(
        !name.contains("--hm-text-on-tile"),
        "白字压浅色 shade：「象牙」下 1.22:1"
    );
    // 名牌区就是 shade 最不透明的那一段（.98）：按两种皮肤、黑 / 白两种卡图像素垫底核算
    assert!(rule_body(&css, ".bg-hero-row .shade {").contains("rgba(var(--hm-shade-rgb) / 0.98)"));
    let mut rows = Vec::new();
    for (preset, base, bg) in [
        ("ivory", SkinBase::Light, Some("#f2f2f5".to_string())),
        ("slate", SkinBase::Dark, None),
    ] {
        let v = vars_of(&settings(preset, base, bg), false, SkinHost::Overlay);
        let shade = triple(var(&v, "--hm-shade-rgb")).with_alpha(0.98);
        for art in [0.0, 255.0] {
            let under = over(shade, gray(art));
            let ratio = contrast(color_of(Some(var(&v, "--hm-text")), "--hm-text"), under);
            if ratio < 4.5 {
                rows.push(format!("{preset} 卡图 {art}：{ratio:.2}:1"));
            }
            if preset == "ivory" {
                // 反证：旧写法（--hm-text-on-tile 白字）在这里确实看不见
                let on_tile = color_of(Some(var(&v, "--hm-text-on-tile")), "--hm-text-on-tile");
                assert!(contrast(on_tile, under) < 1.5);
            }
        }
    }
    assert!(rows.is_empty(), "英雄名对比度不足：{rows:?}");
}

/* ───────────────────────── 悬浮层面板面色 ───────────────────────── */

/// 不进皮肤内联表、画在面板面上的令牌（tokens.css 悬浮层宿主两块逐一列出的那张表）。
const PANEL_TOKENS: [&str; 24] = [
    "--hm-surface-1",
    "--hm-surface-hover",
    "--hm-surface-active",
    "--hm-surface-3",
    "--hm-scroll-thumb",
    "--hm-skel",
    "--hm-syn-1",
    "--hm-syn-1-soft",
    "--hm-syn-2",
    "--hm-syn-2-soft",
    "--hm-syn-3",
    "--hm-syn-3-soft",
    "--hm-syn-4",
    "--hm-syn-4-soft",
    "--hm-syn-5",
    "--hm-syn-5-soft",
    "--hm-grid",
    "--hm-track",
    "--hm-on-tile-halo",
    "--hm-text-halo",
    "--hm-mark",
    "--hm-tone-resource",
    "--hm-tie",
    "--hm-tie-text",
];

/// tokens.css 的 A 段（深色默认）与 B 段（`html[data-base='light']`）。
fn token_blocks(tokens: &str) -> (BTreeMap<String, String>, BTreeMap<String, String>) {
    (
        decl_table(rule_body(tokens, ":root {")),
        decl_table(rule_body(tokens, "html[data-base='light'] {")),
    )
}

/// 画廊点预设写下的那组简单层键（appSettings.presetPatch 同口径），再按设置页切「基底」的补丁切到 `next`。
fn picked(preset: &str, next: SkinBase, system_light: bool) -> SkinSettings {
    let skin = preset_skin(preset);
    let defaults = SkinSettings::default();
    let accent = resolve_color(&skin.accent.color, skin.base, &defaults.skin_accent);
    let bg = resolve_color(&skin.surface.base_color, skin.base, &defaults.skin_bg_color);
    let mut base = SkinSettings {
        skin_preset: preset.to_string(),
        skin_base: base_of(skin.base),
        skin_accent: accent,
        skin_bg_color: bg,
        ..defaults
    };
    let patch = base_switch_patch(&base, next, system_light);
    base.skin_base = patch.skin_base;
    if let Some(bg) = patch.skin_bg_color {
        base.skin_bg_color = bg;
    }
    base
}

/// 悬浮层宿主两块面板令牌与 A / B 段逐字相同，且判据只认 data-tile-tone。
#[test]
fn ir2_f_01_overlay_panel_blocks_equal_a_b() {
    let tokens = read(TOKENS);
    let (a, b) = token_blocks(&tokens);
    let d = decl_table(rule_body(
        &tokens,
        "html[data-host='overlay']:not([data-tile-tone='light']) {",
    ));
    let l = decl_table(rule_body(
        &tokens,
        "html[data-host='overlay'][data-tile-tone='light'] {",
    ));
    for name in PANEL_TOKENS {
        assert_eq!(d.get(name), a.get(name), "深面板块的 {name} 与 A 段不一致");
        assert_eq!(l.get(name), b.get(name), "浅面板块的 {name} 与 B 段不一致");
    }
    // 两块只列不进内联表的令牌：内联表里的键写在这里也会被 <html> 行内值压过，写了就是误导
    for block in [&d, &l] {
        for key in block.keys() {
            assert!(
                PANEL_TOKENS.contains(&key.as_str()),
                "悬浮层面板块多了 {key}（它要么进内联表，要么该补进 PANEL_TOKENS）"
            );
        }
    }
    // B 段里不进内联表的令牌必须全部在表里：漏一个，石板 + 浅色下它就又按主窗底色落到深面板上。
    // 注入表的键集合与预设 / 基底无关，出厂设置即可
    let inline = factory_overlay_vars();
    let missing: Vec<&String> = b
        .keys()
        .filter(|k| !inline.contains_key(k.as_str()) && !PANEL_TOKENS.contains(&k.as_str()))
        .collect();
    assert!(
        missing.is_empty(),
        "B 段这些令牌既不进内联表、也不在悬浮层面板块里：{missing:?}"
    );
}

/// 反证：只按 data-base 取值时，石板 + 浅色下深色标记与浅色浮起面确实读不出。
#[test]
fn ir2_f_01_counter_proof_base_only_unreadable() {
    let tokens = read(TOKENS);
    let (_, b) = token_blocks(&tokens);
    // ACCEPTANCE[0]：石板 + 浅色基底（系统深色）
    let settings = picked("slate", SkinBase::Light, false);
    let vars = vars_of(&settings, false, SkinHost::Overlay);
    let face = triple(var(&vars, "--hm-surface-rgb"));
    assert_eq!(
        tone_of(face),
        SkinTone::Dark,
        "反证前提：石板 + 浅色的面板面应是深色"
    );
    // B 段的深色标记压深面板（旧行为：data-base=light 时整块 B 段生效）
    let mark_b = color_of(b.get("--hm-mark").map(String::as_str), "B 段 --hm-mark");
    let r = contrast(mark_b, face);
    assert!(r < 3.0, "B 段 --hm-mark 压深面板 {r:.2}:1——反证不成立");
    // 主窗底色那一侧的浮起面（旧行为：按 surfBase 取 #fff）压按面板面取的浅色正文
    let main = vars_of(&settings, false, SkinHost::Main);
    let elevated_main = color_of(Some(var(&main, "--hm-base-elevated")), "主窗浮起面");
    let text = color_of(Some(var(&vars, "--hm-text")), "悬浮层正文");
    assert!(
        contrast(text, elevated_main) < 1.5,
        "主窗浮起面压悬浮层正文居然读得出——反证不成立"
    );
    // 修后：悬浮层的浮起面按面板面取，与主窗那一侧不同档
    let elevated = color_of(Some(var(&vars, "--hm-base-elevated")), "悬浮层浮起面");
    assert_eq!(tone_of(elevated), SkinTone::Dark);
    assert!(contrast(text, elevated) >= 4.5);
}

/* ───────────────────────── 独立面板窗面色 ───────────────────────── */

/// 选择器匹配的元素模型（只有 `<html>` 与 `<body>` 两层；没有父元素的就是根）。
struct El<'a> {
    tag: &'a str,
    classes: &'a [&'a str],
    attrs: &'a [(&'a str, &'a str)],
    parent: Option<&'a El<'a>>,
}

impl El<'_> {
    fn attr(&self, name: &str) -> Option<&str> {
        self.attrs.iter().find(|(k, _)| *k == name).map(|(_, v)| *v)
    }
}

/// 选择器按组合符切成（组合符, 复合选择器）：组合符是该复合选择器与前一个之间的（后代 `' '` / 子 `'>'`）。
/// 兄弟组合符（`+` / `~`）这里不认，返回 None（命不中 body）。
fn compounds(sel: &str) -> Option<Vec<(char, String)>> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut comb = ' ';
    let mut depth = 0i32;
    let mut quote: Option<char> = None;
    for c in sel.chars() {
        if let Some(q) = quote {
            cur.push(c);
            if c == q {
                quote = None;
            }
            continue;
        }
        match c {
            '\'' | '"' if depth > 0 => {
                quote = Some(c);
                cur.push(c);
            }
            '[' | '(' => {
                depth += 1;
                cur.push(c);
            }
            ']' | ')' => {
                depth -= 1;
                cur.push(c);
            }
            _ if depth > 0 => cur.push(c),
            '>' => {
                if !cur.is_empty() {
                    out.push((comb, std::mem::take(&mut cur)));
                }
                comb = '>';
            }
            '+' | '~' => return None,
            c if c.is_whitespace() => {
                if !cur.is_empty() {
                    out.push((comb, std::mem::take(&mut cur)));
                    comb = ' ';
                }
            }
            _ => cur.push(c),
        }
    }
    if !cur.is_empty() {
        out.push((comb, cur));
    }
    (!out.is_empty()).then_some(out)
}

/// 标识符长度（`[A-Za-z0-9_-]*`）。
fn ident_len(s: &str) -> usize {
    s.find(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_'))
        .unwrap_or(s.len())
}

/// `[name]` / `[name=value]`（值可带引号）；`~=` / `^=` 之类不认（None）。
fn attr_matches(inner: &str, el: &El<'_>) -> Option<bool> {
    match inner.split_once('=') {
        None => Some(el.attr(inner.trim()).is_some()),
        Some((name, value)) => {
            if name.ends_with(['~', '|', '^', '$', '*']) {
                return None;
            }
            let v = value.trim().trim_matches(|c| c == '\'' || c == '"');
            Some(el.attr(name.trim()) == Some(v))
        }
    }
}

/// 一个复合选择器是否命中 `el`：类型 / `*` / `.类` / `#id` / `[属性]` / `:root` / `:not(复合)`；其余写法 None。
fn compound_matches(s: &str, el: &El<'_>) -> Option<bool> {
    let mut ok = true;
    let mut rest = s;
    if let Some(r) = rest.strip_prefix('*') {
        rest = r;
    } else {
        let n = ident_len(rest);
        if n > 0 {
            ok &= rest[..n].eq_ignore_ascii_case(el.tag);
            rest = &rest[n..];
        }
    }
    while !rest.is_empty() {
        if let Some(r) = rest.strip_prefix('.') {
            let n = ident_len(r);
            if n == 0 {
                return None;
            }
            ok &= el.classes.contains(&&r[..n]);
            rest = &r[n..];
        } else if let Some(r) = rest.strip_prefix('#') {
            let n = ident_len(r);
            ok &= el.attr("id") == Some(&r[..n]);
            rest = &r[n..];
        } else if let Some(r) = rest.strip_prefix('[') {
            let end = r.find(']')?;
            ok &= attr_matches(&r[..end], el)?;
            rest = &r[end + 1..];
        } else if let Some(r) = rest.strip_prefix(":root") {
            ok &= el.parent.is_none();
            rest = r;
        } else {
            let r = rest.strip_prefix(":not(")?;
            let end = r.find(')')?;
            ok &= !compound_matches(&r[..end], el)?;
            rest = &r[end + 1..];
        }
    }
    Some(ok)
}

/// 自右向左：末项命中 `el`，其前按组合符在祖先链上找。
fn match_from(parts: &[(char, String)], el: &El<'_>) -> bool {
    let Some(((comb, last), rest)) = parts.split_last() else {
        return true;
    };
    if compound_matches(last, el) != Some(true) {
        return false;
    }
    if rest.is_empty() {
        return true;
    }
    if *comb == '>' {
        return el.parent.is_some_and(|p| match_from(rest, p));
    }
    let mut cur = el.parent;
    while let Some(p) = cur {
        if match_from(rest, p) {
            return true;
        }
        cur = p.parent;
    }
    false
}

/// `el.matches(selector)` 的极小子集（认不出的写法一律判不中）。
fn matches(selector: &str, el: &El<'_>) -> bool {
    compounds(selector).is_some_and(|parts| match_from(&parts, el))
}

/// 悬浮层宿主按序加载的样式表：hm-ui 引导与本文件共用契约常量
/// [`hm_contract::overlay::OVERLAY_STYLESHEETS`]（不读 hm-ui `boot.rs` 源码取表）。
fn overlay_sheets() -> Vec<String> {
    hm_contract::overlay::OVERLAY_STYLESHEETS
        .iter()
        .map(|n| format!("crates/hm-ui/static/styles/{n}"))
        .collect()
}

/// 剔除 `@media` / `@supports` 整块（按花括号配对）。
fn without_at_blocks(css: &str) -> String {
    let mut src = css.to_string();
    loop {
        let at = [src.find("@media"), src.find("@supports")]
            .into_iter()
            .flatten()
            .min();
        let Some(at) = at else { break };
        let Some(open) = src[at..].find('{').map(|i| at + i) else {
            break;
        };
        let bytes = src.as_bytes();
        let mut depth = 0i32;
        let mut i = open;
        while i < bytes.len() {
            match bytes[i] {
                b'{' => depth += 1,
                b'}' => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                _ => {}
            }
            i += 1;
        }
        let end = (i + 1).min(src.len());
        src = format!("{}{}", &src[..at], &src[end..]);
    }
    src
}

/// `css.matchAll(/([^{}]+)\{([^{}]*)\}/g)` 的（选择器列表, 规则体）：相邻两个花括号是 `{` `}` 时，前一段（自上一个
/// 花括号起，非空）是选择器、中间是规则体。
fn flat_rules(css: &str) -> Vec<(&str, &str)> {
    let braces: Vec<(usize, u8)> = css
        .bytes()
        .enumerate()
        .filter(|(_, b)| *b == b'{' || *b == b'}')
        .collect();
    let mut out = Vec::new();
    for (k, &(pos, b)) in braces.iter().enumerate() {
        if b != b'{' {
            continue;
        }
        let Some(&(close, b'}')) = braces.get(k + 1) else {
            continue;
        };
        let start = if k == 0 { 0 } else { braces[k - 1].0 + 1 };
        if start < pos {
            out.push((&css[start..pos], &css[pos + 1..close]));
        }
    }
    out
}

/// `/(?:^|;)\s*--hm-surface-rgb\s*:\s*([^;]+)/.exec(body)` 的值（trim 后）。
fn surface_decl(body: &str) -> Option<String> {
    // 匹配起点：规则体开头，或每个 `;` 之后；值是 `:` 之后到下一个 `;`（至少一个字符）
    std::iter::once(0)
        .chain(body.match_indices(';').map(|(i, _)| i + 1))
        .find_map(|s| {
            let rest = body[s..].trim_start_matches(is_js_space);
            let after = rest
                .strip_prefix("--hm-surface-rgb")?
                .trim_start_matches(is_js_space);
            let raw = after.strip_prefix(':')?.split(';').next().unwrap_or("");
            (!raw.is_empty()).then(|| raw.trim_matches(is_js_space).to_string())
        })
}

/// 常规规则里声明 `--hm-surface-rgb` 的（选择器, 值）；去注释，`@media` / `@supports` 整块剔除。
fn surface_rules() -> Vec<(String, String)> {
    let mut out = Vec::new();
    for rel in overlay_sheets() {
        let src = without_at_blocks(&strip_comments(&read(&rel)));
        for (selectors, body) in flat_rules(&src) {
            let Some(value) = surface_decl(body) else {
                continue;
            };
            for sel in selectors
                .split(',')
                .map(|s| collapse_ws(s.trim_matches(is_js_space)))
            {
                if !sel.is_empty() {
                    out.push((sel, value.clone()));
                }
            }
        }
    }
    // 缺省值（主窗 / 悬浮层宿主 / 浅色 B 段）一定在：扫不到就是解析坏了
    assert!(
        out.len() >= 3,
        "只找到 {} 条 --hm-surface-rgb 声明，扫描不作数",
        out.len()
    );
    out
}

/// 独立面板窗的面色继承皮肤注入值：样式表不得在 body.solo-panel 上重设 --hm-surface-rgb。
#[test]
fn ir_h2_02_r1_solo_body_keeps_injected_surface() {
    let rules = surface_rules();
    let body_classes = ["solo-panel"];
    let body_attrs = [("class", "solo-panel")];
    let dark_attrs = [("data-host", "overlay")];
    let light_attrs = [("data-host", "overlay"), ("data-base", "light")];
    let mut overrides: Vec<(SkinTone, Vec<(String, String)>)> = Vec::new();
    for (tone, attrs) in [
        (SkinTone::Dark, &dark_attrs[..]),
        (SkinTone::Light, &light_attrs[..]),
    ] {
        let html = El {
            tag: "html",
            classes: &[],
            attrs,
            parent: None,
        };
        // 反证：选择器匹配本身在工作（全屏悬浮层的缺省值就挂在 html[data-host='overlay'] 上）
        assert!(
            matches("html[data-host='overlay']", &html),
            "选择器匹配没生效，扫描不作数"
        );
        let body = El {
            tag: "body",
            classes: &body_classes,
            attrs: &body_attrs,
            parent: Some(&html),
        };
        let hit: Vec<(String, String)> = rules
            .iter()
            .filter(|(sel, _)| matches(sel, &body))
            .cloned()
            .collect();
        let selectors: Vec<&str> = hit.iter().map(|(s, _)| s.as_str()).collect();
        assert!(
            selectors.is_empty(),
            "基底 {tone:?}：这些规则在独立面板窗的 <body> 上重设了 --hm-surface-rgb，盖掉皮肤注入值：{selectors:?}"
        );
        overrides.push((tone, hit));
    }
    // 实际面色 = 命中 body 的最后一条规则（若有），否则继承 <html> 行内的注入值
    let mut bad = Vec::new();
    let mut checked = 0;
    for (tone, hit) in &overrides {
        for preset in PRESET_IDS {
            let s = settings(preset, base_of(*tone), Some(preset_bg_color(preset, *tone)));
            let vars = vars_of(&s, false, SkinHost::Solo);
            let surface = triple(
                hit.last()
                    .map_or_else(|| var(&vars, "--hm-surface-rgb"), |(_, v)| v.as_str()),
            );
            for key in ["--hm-text", "--hm-text-2"] {
                let fg = parse_color(var(&vars, key)).unwrap_or_else(|| {
                    panic!("{preset}/{tone:?}：{key} 解析不了（{}）", var(&vars, key))
                });
                checked += 1;
                let ratio = contrast(fg, surface);
                if ratio < 4.5 {
                    bad.push(format!(
                        "{tone:?}/{preset} {key} {} 压面色 {} {} {}：{ratio:.2}:1",
                        var(&vars, key),
                        surface.r,
                        surface.g,
                        surface.b
                    ));
                }
            }
        }
    }
    assert!(checked >= 20, "只核算了 {checked} 组，扫描不作数");
    assert!(
        bad.is_empty(),
        "独立面板窗里这些组合是浅面配浅字 / 深面配深字：{bad:?}"
    );
}

#[test]
fn selector_subset_matches_like_the_dom() {
    let html = El {
        tag: "html",
        classes: &[],
        attrs: &[("data-host", "overlay"), ("data-base", "light")],
        parent: None,
    };
    let body = El {
        tag: "body",
        classes: &["solo-panel"],
        attrs: &[("class", "solo-panel")],
        parent: Some(&html),
    };
    for (sel, want) in [
        (":root", false),
        ("html[data-base='light']", false),
        ("html[data-base='light'] body.solo-panel", true),
        ("html[data-base='light'] > body", true),
        ("html:not([data-tile-tone='light']) .solo-panel", true),
        ("body.solo-panel .panel", false),
        ("body.solo-panel::before", false),
        ("html + body", false),
    ] {
        assert_eq!(matches(sel, &body), want, "{sel}");
    }
    assert!(matches(":root", &html));
    assert!(!matches("html[data-host='solo']", &html));
}

/* ───────────────────────── 悬浮层图标对比度 ───────────────────────── */

/// 静止态图标（二级字）与开锁角标（warn 字）压面板面 ≥3:1，深浅两套皮肤。
/// 深色档取应用里真实的出厂悬浮层（双态联动换成的暮云水墨）与显式的石板 · 深色，浅色档取象牙。
#[test]
fn ir2_f_10_f_23_idle_icons_reach_3_to_1() {
    let rows = [
        (
            "出厂悬浮层 · 暮云水墨",
            SkinTone::Dark,
            factory_overlay_vars(),
        ),
        (
            "石板 · 深色",
            SkinTone::Dark,
            host_vars(
                &settings("slate", SkinBase::Dark, None),
                false,
                SkinHost::Overlay,
            ),
        ),
        (
            "象牙 · 浅色",
            SkinTone::Light,
            host_vars(
                &settings("ivory", SkinBase::Light, Some("#f2f2f5".to_string())),
                false,
                SkinHost::Overlay,
            ),
        ),
    ];
    let mut faces = Vec::new();
    for (label, tone, vars) in &rows {
        let bg = triple(var(vars, "--hm-surface-rgb"));
        faces.push((*label, *tone, luminance(bg)));
        for key in ["--hm-text-2", "--hm-warn-text", "--hm-text"] {
            let fg = parse_color(var(vars, key))
                .unwrap_or_else(|| panic!("{label} 取不到 {key}：{}", var(vars, key)));
            let ratio = contrast(fg, bg);
            assert!(ratio >= 3.0, "{label} {key} 压面板面只有 {ratio:.2}:1");
        }
    }
    // 深色行的面板面必须比浅色行暗：两档塌成同一档时，深色那档就没人查了
    let light = faces
        .iter()
        .filter(|(_, tone, _)| *tone == SkinTone::Light)
        .map(|(_, _, lum)| *lum)
        .fold(f64::INFINITY, f64::min);
    assert!(light.is_finite(), "没有浅色行，明暗守卫不作数");
    for (label, tone, lum) in &faces {
        assert!(
            *tone == SkinTone::Light || *lum < light,
            "{label} 的面板面亮度 {lum:.3} 不低于浅色行的 {light:.3}，深色档没查到"
        );
    }
}

/// `tokens.css` 里 `--hm-chip-bg: rgba(var(--hm-surface-rgb) / <α>)` 的 α（`/--hm-chip-bg: rgba\(var\(--hm-surface-rgb\) \/ ([\d.]+)\)/`）。
fn chip_alpha_literal(tokens: &str) -> Option<String> {
    let head = "--hm-chip-bg: rgba(var(--hm-surface-rgb) / ";
    tokens.match_indices(head).find_map(|(i, _)| {
        let rest = &tokens[i + head.len()..];
        let n = rest
            .find(|c: char| !(c.is_ascii_digit() || c == '.'))
            .unwrap_or(rest.len());
        (n > 0 && rest[n..].starts_with(')')).then(|| rest[..n].to_string())
    })
}

/// HUD 胶囊里继承正文色的单色图标压胶囊底 ≥3:1（WCAG 1.4.11），胶囊底垫纯白 / 纯黑取最坏、不计面板玻璃，
/// 任何面板不透明度都成立；全部预设 × 深 / 浅 / 跟随系统。
#[test]
fn r9_x1_hud_icons_on_chip_bg_reach_3_to_1() {
    // chipAlpha：tokens.css 的 .panel 段写死一份，皮肤注入表按 overlay.chipAlpha 另写一份，按较小（更透 = 更差）的算
    let literal = chip_alpha_literal(&read_raw(TOKENS))
        .expect("tokens.css 里找不到 --hm-chip-bg 的面板面公式");
    let token_alpha: f64 = literal.parse().unwrap_or(f64::NAN);
    assert!(
        token_alpha > 0.0 && token_alpha <= 1.0,
        "--hm-chip-bg 不透明度异常：{literal}"
    );
    // 跟随系统 = skinBase 'auto' + 系统深 / 浅（`derive_simple` 第二参）
    let bases = [
        ("深色", SkinBase::Dark, false),
        ("浅色", SkinBase::Light, false),
        ("跟随系统 · 系统浅色", SkinBase::Auto, true),
        ("跟随系统 · 系统深色", SkinBase::Auto, false),
    ];
    let mut low = Vec::new();
    for preset in PRESET_IDS {
        for (base_label, base, prefers_light) in bases {
            let label = format!("{preset} · {base_label}");
            let vars = vars_of(
                &settings(preset, base, None),
                prefers_light,
                SkinHost::Overlay,
            );
            let surface = triple(var(&vars, "--hm-surface-rgb"));
            // `/\/ ([\d.]+)\)$/.exec(vars['--hm-chip-bg'])`
            let injected = vars
                .get("--hm-chip-bg")
                .and_then(|v| v.strip_suffix(')'))
                .and_then(|v| v.rsplit_once("/ "))
                .map(|(_, n)| n)
                .filter(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit() || c == '.'))
                .map(|n| n.parse::<f64>().unwrap_or(f64::NAN));
            let chip_alpha = token_alpha.min(injected.unwrap_or(token_alpha));
            let fg = parse_color(var(&vars, "--hm-text"))
                .unwrap_or_else(|| panic!("{label} 取不到 --hm-text：{}", var(&vars, "--hm-text")));
            for (under_label, under) in [("纯白", gray(255.0)), ("纯黑", gray(0.0))] {
                let ratio = contrast(fg, over(surface.with_alpha(chip_alpha), under));
                if ratio < 3.0 {
                    low.push(format!("{label} 垫{under_label}：{ratio:.2}:1"));
                }
            }
        }
    }
    assert!(low.is_empty(), "HUD 图标压胶囊底不足 3:1：{low:?}");
}

/// `#rrggbb`（大小写不限）的长度 7 前缀。
fn hex_at(s: &str) -> Option<&str> {
    let h = s.get(..7)?;
    (h.starts_with('#') && h[1..].chars().all(|c| c.is_ascii_hexdigit())).then_some(h)
}

/// `/--hm-gem-unknown: linear-gradient\(180deg, (#[0-9a-f]{6}), (#[0-9a-f]{6})\)/i.exec(tokens)` 的两个色标。
fn gem_unknown_stops(tokens: &str) -> Option<[String; 2]> {
    let head = "--hm-gem-unknown: linear-gradient(180deg, ";
    let lower = tokens.to_ascii_lowercase();
    lower.match_indices(head).find_map(|(i, _)| {
        let rest = &tokens[i + head.len()..];
        let a = hex_at(rest)?;
        let rest = rest[7..].strip_prefix(", ")?;
        let b = hex_at(rest)?;
        rest[7..]
            .starts_with(')')
            .then(|| [a.to_string(), b.to_string()])
    })
}

/// 悬浮层未知牌的「?」宝石用正文色，这里只锁算术一半：出厂悬浮层（[`factory_overlay_vars`]）的正文色压 `--hm-gem-unknown` 两端色标 ≥4.5。
/// 「`#gem-unknown` 的 color 层叠胜出值是 var(--hm-text)」那一半不在本文件。
#[test]
fn ir2_f_12_unknown_gem_mark_reaches_4_5() {
    let vars = factory_overlay_vars();
    let fg = parse_color(var(&vars, "--hm-text")).expect("取不到 --hm-text");
    let stops = vars
        .get("--hm-gem-unknown")
        .map(|solid| [solid.clone(), solid.clone()])
        .unwrap_or_else(|| {
            gem_unknown_stops(&read_raw(TOKENS)).expect("tokens.css 缺 --hm-gem-unknown 两色标渐变")
        });
    for stop in &stops {
        let bg = parse_color(stop).unwrap_or_else(|| panic!("色标解析不了：{stop}"));
        let ratio = contrast(fg, bg);
        assert!(ratio >= 4.5, "「?」压 {stop} 只有 {ratio:.2}:1");
    }
}

/* ───────────────────────── 浅色卡图行行态 ───────────────────────── */

const LIGHT: &str = "html[data-base='light']";

/// 主窗宿主页（`crates/hm-ui/index.html`，首帧骨架静态挂主窗三张表）按 `<link rel="stylesheet">` 顺序加载的样式表
/// （`/<link rel="stylesheet" href="\.\/(styles\/[\w-]+\.css)"/g`）。
fn index_sheets() -> Vec<String> {
    let html = read("crates/hm-ui/index.html");
    let head = "<link rel=\"stylesheet\" href=\"./styles/";
    let hrefs: Vec<String> = html
        .match_indices(head)
        .filter_map(|(i, _)| {
            let rest = &html[i + head.len()..];
            let n = ident_len(rest);
            (n > 0 && rest[n..].starts_with(".css\""))
                .then(|| format!("crates/hm-ui/static/styles/{}.css", &rest[..n]))
        })
        .collect();
    assert!(
        hrefs.len() >= 3,
        "index.html 只找到 {} 张样式表，扫描不作数",
        hrefs.len()
    );
    hrefs
}

/// 平铺出常规规则（去注释；`@media` / `@supports` 整块剔除）：（逗号拆开、压平空白的选择器, 规则体）。
fn plain_rules(files: &[String]) -> Vec<(Vec<String>, String)> {
    let mut out = Vec::new();
    for rel in files {
        let src = without_at_blocks(&strip_comments(&read(rel)));
        for (selectors, body) in flat_rules(&src) {
            let sels: Vec<String> = selectors
                .split(',')
                .map(|s| collapse_ws(s.trim_matches(is_js_space)))
                .filter(|s| !s.is_empty())
                .collect();
            out.push((sels, body.to_string()));
        }
    }
    assert!(out.len() > 100, "只平铺出 {} 条规则，扫描不作数", out.len());
    out
}

/// 规则体里某属性的声明值（同体内后写的胜出；值里的空白压平）。
fn decl_of(body: &str, prop: &str) -> Option<String> {
    let mut found = None;
    for d in body.split(';') {
        let Some(i) = d.find(':') else {
            continue;
        };
        if d[..i].trim_matches(is_js_space) == prop {
            found = Some(collapse_ws(d[i + 1..].trim_matches(is_js_space)));
        }
    }
    found
}

/// 按候选选择器从高到低取某属性：第一个有声明的档位胜出，档内按加载顺序后写的胜出（不重算特异性）。
fn cascade_text(rules: &[(Vec<String>, String)], tiers: &[String], prop: &str) -> Option<String> {
    tiers.iter().find_map(|selector| {
        rules
            .iter()
            .filter(|(sels, _)| sels.contains(selector))
            .filter_map(|(_, body)| decl_of(body, prop))
            .next_back()
    })
}

/// CSS 颜色值 → 颜色：`var(--x)`、`rgba(var(--x) / a)`（x 为 "r g b" 三元组）与字面色。
fn resolve_css_color(value: &str, vars: &SkinVars) -> Rgb {
    let v = value.trim_matches(is_js_space);
    if let Some(name) = v.strip_prefix("var(").and_then(|r| r.strip_suffix(')')) {
        if name.starts_with("--") && ident_len(name) == name.len() {
            return resolve_css_color(var(vars, name), vars);
        }
    }
    if let Some(inner) = v.strip_prefix("rgba(").and_then(|r| r.strip_suffix(')')) {
        let inner = inner.trim_matches(is_js_space);
        let parsed = inner.strip_prefix("var(").and_then(|r| {
            let close = r.find(')')?;
            let name = &r[..close];
            let alpha = r[close + 1..]
                .trim_matches(is_js_space)
                .strip_prefix('/')?
                .trim_matches(is_js_space);
            let ok = name.starts_with("--")
                && ident_len(name) == name.len()
                && !alpha.is_empty()
                && alpha.chars().all(|c| c.is_ascii_digit() || c == '.');
            ok.then_some((name, alpha))
        });
        if let Some((name, alpha)) = parsed {
            let a: f64 = alpha.parse().unwrap_or(f64::NAN);
            return triple(var(vars, name)).with_alpha(a);
        }
    }
    parse_color(v).unwrap_or_else(|| panic!("解析不了颜色：{v}"))
}

/// 卡名底片下面的合成底：名牌区（shade .96）与卡图区（无 shade），卡图像素取黑白两端。
fn underlays(vars: &SkinVars) -> Vec<(String, Rgb)> {
    let shade = triple(var(vars, "--hm-shade-rgb")).with_alpha(0.96);
    let mut out = Vec::new();
    for px in [0.0, 255.0] {
        out.push((format!("名牌区/卡图{px}"), over(shade, gray(px))));
        out.push((format!("卡图区/卡图{px}"), gray(px)));
    }
    out
}

/// 主窗浅色卡名下面的合成底（不垫底片）：名牌区 = 面板面色 shade .96，卡图区 = 面板色光晕 .95（不计 shade），
/// 卡图像素取黑白两端。
fn main_underlays(vars: &SkinVars) -> Vec<(String, Rgb)> {
    let surface = triple(var(vars, "--hm-surface-rgb"));
    let mut out = Vec::new();
    for px in [0.0, 255.0] {
        out.push((
            format!("名牌区/卡图{px}"),
            over(surface.with_alpha(0.96), gray(px)),
        ));
        out.push((
            format!("卡图区/卡图{px}"),
            over(surface.with_alpha(0.95), gray(px)),
        ));
    }
    out
}

/// 每个预设在浅色基底下的皮肤令牌（底色取该预设的浅色底，避免 `derive_simple` 按底色翻回深色）。
fn light_vars(host: SkinHost) -> Vec<(&'static str, SkinVars)> {
    PRESET_IDS
        .into_iter()
        .map(|preset| {
            let s = settings(
                preset,
                SkinBase::Light,
                Some(preset_bg_color(preset, SkinTone::Light)),
            );
            (preset, vars_of(&s, false, host))
        })
        .collect()
}

/// 行态 →（宿主, 行态类, 基类）。主窗普通行浅色下也不垫底片，一并核算。
const ROW_STATES: [(&str, &str, &str); 9] = [
    ("overlay", ".row.linked", ".row"),
    ("overlay", ".row.known", ".row"),
    ("overlay", ".row.unknown", ".row"),
    ("overlay", ".row.depleted", ".row"),
    ("main", ".deck-row", ".hm-cardrow"),
    ("main", ".hm-cardrow", ".hm-cardrow"),
    ("main", ".deck-row.unknown", ".hm-cardrow"),
    ("main", ".deck-row.depleted", ".hm-cardrow"),
    ("main", ".hm-cardrow.depleted", ".hm-cardrow"),
];

/// 未知宝石「?」的字色候选（特异性从高到低；`.gem.r-unknown` 两个宿主都挂）。
fn gem_tiers(row: &str) -> Vec<String> {
    vec![
        format!("{LIGHT} {row}.unknown .gem"),
        format!("{LIGHT} .gem.r-unknown"),
        format!("{row}.unknown .gem"),
        ".gem.r-unknown".to_string(),
    ]
}

/// 一个宿主下全部预设的卡名 / 宝石核算：低于 4.5 的写进 `bad`，返回核算组数。悬浮层卡名压在底片上；主窗浅色不垫
/// 底片，底取 [`main_underlays`]。
fn light_tile_failures(
    host: &str,
    rules: &[(Vec<String>, String)],
    gem_stops: &[Rgb],
    bad: &mut Vec<String>,
) -> usize {
    let (skin_host, row) = if host == "overlay" {
        (SkinHost::Overlay, ".row")
    } else {
        (SkinHost::Main, ".deck-row")
    };
    let mut checked = 0;
    for (preset, vars) in light_vars(skin_host) {
        let unders = if host == "overlay" {
            underlays(&vars)
        } else {
            main_underlays(&vars)
        };
        for (_, cls, base) in ROW_STATES.iter().filter(|(h, _, _)| *h == host) {
            // 主窗实际根节点同时挂 deck-row 与 hm-cardrow；变体规则之后回落到共享状态规则。
            let shared_cls = cls.replace(".deck-row", ".hm-cardrow");
            let color_tiers = [
                format!("{LIGHT} {cls} .name > span"),
                format!("{cls} .name > span"),
                format!("{LIGHT} {cls} .name"),
                format!("{cls} .name"),
                format!("{LIGHT} {shared_cls} .name > span"),
                format!("{shared_cls} .name > span"),
                format!("{LIGHT} {shared_cls} .name"),
                format!("{shared_cls} .name"),
            ];
            let color = cascade_text(rules, &color_tiers, "color")
                .unwrap_or_else(|| panic!("{host}：取不到 {cls} 的卡名字色，扫描不作数"));
            let (fg, bg, pair) = if host == "overlay" {
                let backing_tiers = [
                    format!("{LIGHT} {cls} .name > span"),
                    format!("{LIGHT} {shared_cls} .name > span"),
                    format!("{LIGHT} {base} .name > span"),
                ];
                let backing = cascade_text(rules, &backing_tiers, "background")
                    .unwrap_or_else(|| panic!("{host}：取不到 {cls} 卡名的浅色底片，扫描不作数"));
                let bg = resolve_css_color(&backing, &vars);
                let pair = format!("字 {color} · 底 {backing}");
                (resolve_css_color(&color, &vars), Some(bg), pair)
            } else {
                // 行上重定义的自定义属性盖过 <html> 注入值，卡名继承它（行态字色规则照旧胜出）
                let row_tiers = [
                    format!("{LIGHT} {cls}"),
                    format!("{LIGHT} {shared_cls}"),
                    format!("{LIGHT} {base}"),
                ];
                let on_tile = cascade_text(rules, &row_tiers, "--hm-text-on-tile");
                let mut row_vars = vars.clone();
                if let Some(v) = &on_tile {
                    row_vars.insert("--hm-text-on-tile".to_string(), v.clone());
                }
                let on_tile = on_tile.as_deref().unwrap_or("未重定义");
                let pair = format!("字 {color}（行上 --hm-text-on-tile: {on_tile}）· 无底片");
                (resolve_css_color(&color, &row_vars), None, pair)
            };
            for (label, under) in &unders {
                checked += 1;
                let ratio = contrast(fg, bg.map_or(*under, |bg| over(bg, *under)));
                if ratio < 4.5 {
                    bad.push(format!(
                        "{host}/{preset} {cls}（{pair}）{label}：{ratio:.2}:1"
                    ));
                }
            }
        }
        let gem = cascade_text(rules, &gem_tiers(row), "color")
            .unwrap_or_else(|| panic!("{host}：取不到未知宝石的字色，扫描不作数"));
        let gem_fg = resolve_css_color(&gem, &vars);
        for stop in gem_stops {
            checked += 1;
            let ratio = contrast(gem_fg, *stop);
            if ratio < 4.5 {
                bad.push(format!(
                    "{host}/{preset} 未知宝石「?」（{gem}）：{ratio:.2}:1"
                ));
            }
        }
    }
    checked
}

/// 浅色皮肤下卡图行三种行态的卡名、未知宝石「?」对比度 ≥4.5（全部预设 × 两个宿主）。
/// 按写明的选择器档位取值做文本层叠；悬浮层样式表顺序取 `OVERLAY_STYLESHEETS`，主窗读
/// `crates/hm-ui/index.html`（同 `index_sheets`）。主窗浅色卡牌行走正文深字 + 面板色光晕、不垫底片，
/// 主窗一半按 main.css 的这套配方核算（普通行一并算）。
#[test]
fn ir_h2_02_light_tile_row_states_reach_4_5() {
    let tokens = read(TOKENS);
    // 合成模型的前提：名牌区 shade 恒 .96（改了这里要同步改 underlays）
    assert!(
        tokens.contains("rgba(var(--hm-row-rgb) / 0.96) 100%"),
        "名牌区 shade 不再是 .96"
    );
    // 未知宝石底：两端色标（皮肤不改它，浅色 B 段也不覆盖）
    let gem_stops: Vec<Rgb> = gem_unknown_stops(&tokens)
        .expect("取不到 --hm-gem-unknown 的两端色标")
        .iter()
        .map(|c| parse_color(c).expect("色标"))
        .collect();
    let overlay_rules = plain_rules(&overlay_sheets());
    let main_rules = plain_rules(&index_sheets());
    // 主窗浅色的合成前提（main.css 的主窗浅色卡牌行规则；改了这里要同步改 main_underlays）：
    // 名牌区 shade 是面板面色 .96，卡名光晕是面板面色 .95
    let main_light = |part: &str, prop: &str| {
        let tiers = [
            format!("{LIGHT} .hm-cardrow {part}"),
            format!(".hm-cardrow {part}"),
        ];
        cascade_text(&main_rules, &tiers, prop).unwrap_or_else(|| "无".to_string())
    };
    let shade = main_light(".shade", "background");
    assert!(
        shade.contains("rgba(var(--hm-surface-rgb) / 0.96) 100%"),
        "主窗浅色名牌区 shade 不再是面板面色 .96，模型前提变了（{shade}）"
    );
    let halo = main_light(".name", "text-shadow");
    assert!(
        halo.contains("rgba(var(--hm-surface-rgb) / 0.95)"),
        "主窗浅色卡名光晕不再是面板面色 .95，模型前提变了（text-shadow: {halo}）"
    );
    let mut bad = Vec::new();
    let mut checked = 0;
    checked += light_tile_failures("overlay", &overlay_rules, &gem_stops, &mut bad);
    checked += light_tile_failures("main", &main_rules, &gem_stops, &mut bad);
    assert!(checked > 100, "只核算了 {checked} 组，扫描不作数");
    assert!(bad.is_empty(), "浅色皮肤下这些行态文字读不出：{bad:?}");
}

/// 反证：行态色压回 55% 黑底片时「象牙」下确实读不出（算术锁不是空转）。
#[test]
fn ir_h2_02_counter_proof_black_backing_unreadable() {
    let (_, vars) = light_vars(SkinHost::Overlay)
        .into_iter()
        .find(|(preset, _)| *preset == "ivory")
        .expect("预设表里没有 ivory");
    // 旧配方的反证固定保留旧 55% 黑底；当前覆盖窗已经按每类字色派生底片。
    let black = resolve_css_color("rgba(0,0,0,.55)", &vars);
    assert!(
        black.a > 0.5 && black.r.abs() < f64::EPSILON,
        "浅色底片不再是黑底片，反证前提变了"
    );
    let (_, name_area) = underlays(&vars).into_iter().next().expect("名牌区");
    for key in ["--hm-accent-text", "--hm-text-2", "--hm-text-3"] {
        let ratio = contrast(
            resolve_css_color(var(&vars, key), &vars),
            over(black, name_area),
        );
        assert!(ratio < 3.0, "{key} 压黑底片 {ratio:.2}:1——反证不成立");
    }
}

/// 反证：主窗浅色卡名去掉面板色光晕、正文深字直接压卡图黑端时读不出（算术锁不是空转）。
#[test]
fn ir_h2_02_counter_proof_main_dark_text_needs_halo() {
    let rules = plain_rules(&index_sheets());
    let on_tile = cascade_text(
        &rules,
        &[format!("{LIGHT} .hm-cardrow")],
        "--hm-text-on-tile",
    );
    assert_eq!(
        on_tile.as_deref(),
        Some("var(--hm-text)"),
        "主窗浅色卡牌行的卡名不再是正文深字，反证前提变了"
    );
    for (preset, vars) in light_vars(SkinHost::Main) {
        let ratio = contrast(resolve_css_color("var(--hm-text)", &vars), gray(0.0));
        assert!(
            ratio < 3.0,
            "{preset}：--hm-text 直接压卡图黑端 {ratio:.2}:1——反证不成立"
        );
    }
}

/* ───────────────────────── 警示字 × 强调色点 ───────────────────────── */

/// 一组设置在应用里实际注入的警示字压各自底色（[`host_vars`]）：主窗压 `--hm-base`，悬浮层（含独立面板窗）压面板面，
/// 舞台格的 `--hm-stage-warn-text` 压舞台底叠黑 / 中灰 / 白三种游戏像素里最差的那个。不足 4.5:1 的写进 `low`；
/// 返回（琥珀回退是否触发, 主窗 / 悬浮层 / 舞台三处的最差底是不是浅底）。
fn warn_text_faces(
    label: &str,
    s: &SkinSettings,
    prefers_light: bool,
    low: &mut Vec<String>,
) -> (bool, [bool; 3]) {
    let main = host_vars(s, prefers_light, SkinHost::Main);
    let overlay = host_vars(s, prefers_light, SkinHost::Overlay);
    let mut check = |host: &str, vars: &SkinVars, key: &str, unders: Vec<(String, Rgb)>| {
        let fg = color_of(Some(var(vars, key)), key);
        let (ratio, under, bg) = unders
            .into_iter()
            .map(|(under, bg)| (contrast(fg, bg), under, bg))
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .expect("每处至少一种底");
        if ratio < 4.5 {
            low.push(format!(
                "{label} · {host} {key} {} 压{under} {}：{ratio:.2}:1",
                var(vars, key),
                rgb_to_hex(bg)
            ));
        }
        tone_of(bg) == SkinTone::Light
    };
    let base = color_of(Some(var(&main, "--hm-base")), "--hm-base");
    let panel = triple(var(&overlay, "--hm-surface-rgb"));
    let stage = color_of(Some(var(&overlay, "--hm-stage-bg")), "--hm-stage-bg");
    let light = [
        check(
            "主窗",
            &main,
            "--hm-warn-text",
            vec![("--hm-base".into(), base)],
        ),
        check(
            "悬浮层",
            &overlay,
            "--hm-warn-text",
            vec![("面板面".into(), panel)],
        ),
        check(
            "悬浮层",
            &overlay,
            "--hm-stage-warn-text",
            [0.0, 128.0, 255.0]
                .map(|px| (format!("舞台底/像素{px}"), over(stage, gray(px))))
                .into(),
        ),
    ];
    let amber = [&main, &overlay]
        .iter()
        .any(|vars| var(vars, "--hm-warn") == WARN_AMBER_FALLBACK);
    (amber, light)
}

/// 警示字（`--hm-warn-text`：「炉石未运行」、回合 ≥55s、可考虑替换等正文字）压各自底色 ≥4.5:1：全部预设 × 深 / 浅 /
/// 跟随系统 × 六个强调色点（琥珀点让 hue 守卫把 warn 换成橙），按应用里实际注入的两套宿主令牌算（[`warn_text_faces`]）。
#[test]
fn warn_text_reaches_4_5_for_every_accent_point() {
    let bases = [
        ("深色", SkinBase::Dark, false),
        ("浅色", SkinBase::Light, false),
        ("跟随系统 · 系统浅色", SkinBase::Auto, true),
        ("跟随系统 · 系统深色", SkinBase::Auto, false),
    ];
    let mut low = Vec::new();
    let mut combos = 0;
    let mut amber = 0;
    let mut light = [0; 3];
    for preset in PRESET_IDS {
        for (base_label, base, prefers_light) in bases {
            for accent in ACCENT_POINTS {
                let s = SkinSettings {
                    skin_accent: accent.to_string(),
                    ..settings(preset, base, None)
                };
                let label = format!("{preset} · {base_label} · 强调色 {accent}");
                let (amber_hit, faces) = warn_text_faces(&label, &s, prefers_light, &mut low);
                combos += 1;
                amber += usize::from(amber_hit);
                for (n, is_light) in light.iter_mut().zip(faces) {
                    *n += usize::from(is_light);
                }
            }
        }
    }
    assert!(combos >= 200, "只核算了 {combos} 组设置，扫描不作数");
    assert!(amber > 0, "琥珀回退一组都没触发，扫描不作数");
    assert!(
        light.iter().all(|n| *n > 0),
        "主窗 / 悬浮层 / 舞台各算到 {light:?} 组浅底：有一处没算到浅底，扫描不作数"
    );
    assert!(
        low.is_empty(),
        "{} 处警示字压底色不足 4.5:1：\n{}",
        low.len(),
        low.join("\n")
    );
}

/* ───────────────────────── 全屏层工具条静止态 ───────────────────────── */

const COMPONENTS_OVERLAY: &str = "crates/hm-ui/static/styles/components-overlay.css";

/// 面板头的底：设计皮肤注入 `--hm-panel-head`；其余落到 `--hm-chip-bg`，`tokens.css` 的 `.panel` 段与注入表各写一份，
/// 按较小（更透 = 更差）的 α 算。
fn panel_head_of(vars: &SkinVars, surface: Rgb, token_chip_alpha: f64) -> Rgb {
    if let Some(head) = vars.get("--hm-panel-head") {
        return color_of(Some(head), "--hm-panel-head");
    }
    let injected = vars
        .get("--hm-chip-bg")
        .and_then(|v| v.strip_suffix(')'))
        .and_then(|v| v.rsplit_once("/ "))
        .and_then(|(_, n)| n.parse::<f64>().ok());
    surface.with_alpha(token_chip_alpha.min(injected.unwrap_or(token_chip_alpha)))
}

/// 全屏层工具条静止态（未悬停、无 `.show`）的图标：`.panel-tools .btn` 的字色乘 `.panel-tools` 的静止不透明度（从样式表读），
/// 压面板头、面板头叠面板玻璃 `--hm-glass`、玻璃叠游戏像素黑 / 中灰 / 白，取最差 ≥3:1（WCAG 1.4.11 非文本）。全部预设 ×
/// 深 / 浅 / 跟随系统 × 出厂与最低悬浮层不透明度，按应用里实际注入的悬浮层令牌与 `--panel-alpha` 算。
#[test]
fn idle_overlay_toolbar_icons_reach_3_to_1() {
    let css = strip_comments(&read(COMPONENTS_OVERLAY));
    let idle =
        decl_of(rule_body(&css, ".panel-tools {"), "opacity").expect(".panel-tools 没写不透明度");
    let opacity: f64 = idle.parse().unwrap_or(f64::NAN);
    assert!(
        opacity > 0.0 && opacity <= 1.0,
        ".panel-tools 不透明度异常：{idle}"
    );
    let icon =
        decl_of(rule_body(&css, ".panel-tools .btn {"), "color").expect("工具条按钮没写字色");
    assert!(
        decl_of(rule_body(&css, ".panel-tools .btn .ic {"), "color").is_none(),
        "图标不再继承按钮字色，算法前提变了"
    );
    assert_eq!(
        decl_of(rule_body(&css, ".panel-header {"), "background").as_deref(),
        Some("var(--hm-panel-head, var(--hm-chip-bg))"),
        "面板头的底变了，算法前提变了"
    );
    assert_eq!(
        decl_of(rule_body(&css, ".panel {"), "background").as_deref(),
        Some("var(--hm-glass)"),
        "面板的底不再是 --hm-glass，算法前提变了"
    );
    let tokens = read_raw(TOKENS);
    assert!(
        tokens.contains(
            "--hm-glass: rgba(var(--hm-surface-rgb) / max(var(--panel-alpha, 0.86), 0.4));"
        ),
        "tokens.css 的 --hm-glass 公式变了，算法前提变了"
    );
    let token_chip_alpha: f64 = chip_alpha_literal(&tokens)
        .and_then(|a| a.parse().ok())
        .expect("tokens.css 里找不到 --hm-chip-bg 的面板面公式");
    let bases = [
        ("深色", SkinBase::Dark, false),
        ("浅色", SkinBase::Light, false),
        ("跟随系统 · 系统浅色", SkinBase::Auto, true),
        ("跟随系统 · 系统深色", SkinBase::Auto, false),
    ];
    let mut low = Vec::new();
    let mut combos = 0;
    for preset in PRESET_IDS {
        for (base_label, base, prefers_light) in bases {
            // 悬浮层不透明度：出厂 .94 与设置下限 .4（各预设再按自己的下限钳）
            for overlay_opacity in [0.94, 0.4] {
                let overlay = skin_hosts_vm(
                    &settings(preset, base, None),
                    overlay_opacity,
                    prefers_light,
                )
                .overlay;
                let vars = &overlay.css_vars;
                let glass_alpha = overlay.panel_alpha.unwrap_or(overlay_opacity).max(0.4);
                let surface = triple(var(vars, "--hm-surface-rgb"));
                let head = panel_head_of(vars, surface, token_chip_alpha);
                let fg = resolve_css_color(&icon, vars);
                let fg = fg.with_alpha(fg.a * opacity);
                let ratio = [0.0, 128.0, 255.0]
                    .map(|px| {
                        contrast(
                            fg,
                            over(head, over(surface.with_alpha(glass_alpha), gray(px))),
                        )
                    })
                    .into_iter()
                    .fold(f64::INFINITY, f64::min);
                combos += 1;
                if ratio < 3.0 {
                    low.push(format!(
                        "{preset} · {base_label} · 面板不透明度 {glass_alpha}：{ratio:.2}:1"
                    ));
                }
            }
        }
    }
    assert!(combos >= 90, "只核算了 {combos} 组，扫描不作数");
    assert!(
        low.is_empty(),
        "全屏层工具条静止态（不透明度 {idle}）图标压面板头不足 3:1，{} 组：\n{}",
        low.len(),
        low.join("\n")
    );
}
