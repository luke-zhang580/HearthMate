//! 颜色工具（TS `skin.ts`「颜色工具」段）与 JS 语义垫片。
//!
//! TS 版靠三条正则（`COLOR_BLOCKLIST` / `HEX_RE` / `RGB_RE`）与 `Number()` / `String(n)` / `Math.round`
//! 定口径；本 crate 不用 regex（要进 wasm），这里逐条手写等价的扫描器。凡是 JS 内建语义与 Rust 默认不同、
//! 又会改变产出的地方都单独垫一层：
//!
//! - **空白**：JS 的 `\s` / `String.prototype.trim` 认 WhiteSpace + LineTerminator（含 U+FEFF、不含
//!   U+0085），Rust 的 `char::is_whitespace` 恰好相反——见 [`is_js_space`]；
//! - **长度**：`s.length` 是 UTF-16 码元数（[`utf16_len`]）；
//! - **数字解析**：`Number(str)` 认十六进制 / 八进制 / 二进制前缀、指数、`Infinity`，空串是 0
//!   （[`js_number`]）；Rust 的 `parse::<f64>` 另认 `inf` / `nan`，口径不同；
//! - **数字格式化**：`String(n)` 在 `|n| < 1e-6` 或 `≥ 1e21` 时写指数、`-0` 写 `0`（[`js_num_str`]）；
//! - **取整**：`Math.round` 是「.5 往 +∞」（[`js_round`]），Rust 的 `f64::round` 是「.5 远离 0」。

/// 一个颜色：0–255 通道（合成 / HSL 往返的中间值可带小数），`a` 为 0–1。
///
/// TS `interface Rgb { r; g; b; a }`。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rgb {
    pub r: f64,
    pub g: f64,
    pub b: f64,
    pub a: f64,
}

impl Rgb {
    /// 不透明色。
    #[must_use]
    pub const fn opaque(r: f64, g: f64, b: f64) -> Self {
        Rgb { r, g, b, a: 1.0 }
    }

    /// 同色、换 alpha（TS 的 `{ ...c, a }`）。
    #[must_use]
    pub const fn with_alpha(self, a: f64) -> Self {
        Rgb {
            r: self.r,
            g: self.g,
            b: self.b,
            a,
        }
    }
}

/* ───────────────────────── JS 语义垫片 ───────────────────────── */

/// JS 正则 `\s` 与 `String.prototype.trim` 认的空白（WhiteSpace + LineTerminator，ES2023 §12.2 / §12.3）。
pub(crate) fn is_js_space(c: char) -> bool {
    matches!(
        c,
        '\t' | '\n' | '\u{b}' | '\u{c}' | '\r' | ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'
            ..='\u{200a}'
                | '\u{2028}'
                | '\u{2029}'
                | '\u{202f}'
                | '\u{205f}'
                | '\u{3000}'
                | '\u{feff}'
    )
}

/// `String.prototype.trim`。
pub(crate) fn js_trim(s: &str) -> &str {
    s.trim_matches(is_js_space)
}

/// `s.length`（UTF-16 码元数）。
pub(crate) fn utf16_len(s: &str) -> usize {
    s.encode_utf16().count()
}

/// `Math.round`：最近整数，恰在 .5 时往 +∞（`Math.round(-2.5) === -2`）。
pub(crate) fn js_round(x: f64) -> f64 {
    let f = x.floor();
    if x - f >= 0.5 {
        f + 1.0
    } else {
        f
    }
}

/// TS 私有 `clamp`：有限数夹进 `[min, max]`，NaN / ±Infinity 一律落到 `min`。
pub(crate) fn js_clamp(n: f64, min: f64, max: f64) -> f64 {
    if n.is_finite() {
        n.clamp(min, max)
    } else {
        min
    }
}

/// `Number.isInteger`。
pub(crate) fn is_js_integer(n: f64) -> bool {
    n.is_finite() && n.trunc() == n
}

/// `String(n)` / 模板串里的数字（Number::toString，基数 10）。
pub(crate) fn js_num_str(n: f64) -> String {
    if n.is_nan() {
        return "NaN".to_string();
    }
    if n.is_infinite() {
        return if n > 0.0 { "Infinity" } else { "-Infinity" }.to_string();
    }
    if n == 0.0 {
        // `-0` 也写 `0`
        return "0".to_string();
    }
    let abs = n.abs();
    if !(1e-6..1e21).contains(&abs) {
        // JS 的指数形态：`1e-7`、`1.5e+21`（正指数带 `+`）
        let s = format!("{n:e}");
        return match s.split_once('e') {
            Some((mantissa, exp)) if !exp.starts_with('-') => format!("{mantissa}e+{exp}"),
            _ => s,
        };
    }
    format!("{n}")
}

/// `Number(str)`（ES StringToNumber）：前后空白剥掉；空串是 0；`0x` / `0o` / `0b` 前缀（不带符号）；
/// 十进制可带符号、小数点、指数；`Infinity` 可带符号；其余一律 NaN。
pub(crate) fn js_number(s: &str) -> f64 {
    let t = js_trim(s);
    if t.is_empty() {
        return 0.0;
    }
    let bytes = t.as_bytes();
    if bytes.len() > 2 && bytes[0] == b'0' {
        let radix = match bytes[1] {
            b'x' | b'X' => Some(16),
            b'o' | b'O' => Some(8),
            b'b' | b'B' => Some(2),
            _ => None,
        };
        if let Some(radix) = radix {
            let mut acc = 0.0_f64;
            for ch in t[2..].chars() {
                match ch.to_digit(radix) {
                    Some(d) => acc = acc * f64::from(radix) + f64::from(d),
                    None => return f64::NAN,
                }
            }
            return acc;
        }
    }
    let (sign, body) = match t.strip_prefix('-') {
        Some(rest) => (-1.0, rest),
        None => (1.0, t.strip_prefix('+').unwrap_or(t)),
    };
    if body == "Infinity" {
        return sign * f64::INFINITY;
    }
    if !is_str_decimal_literal(body) {
        return f64::NAN;
    }
    body.parse::<f64>().map_or(f64::NAN, |v| sign * v)
}

/// 无符号十进制字面量：`Digit+ ('.' Digit*)? Exp?` 或 `'.' Digit+ Exp?`，`Exp = [eE] [+-]? Digit+`。
fn is_str_decimal_literal(s: &str) -> bool {
    let b = s.as_bytes();
    let mut i = 0;
    let int_start = i;
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
    }
    let int_digits = i - int_start;
    let mut frac_digits = 0;
    if i < b.len() && b[i] == b'.' {
        i += 1;
        let frac_start = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        frac_digits = i - frac_start;
    }
    if int_digits == 0 && frac_digits == 0 {
        return false;
    }
    if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
        i += 1;
        if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
            i += 1;
        }
        let exp_start = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        if i == exp_start {
            return false;
        }
    }
    i == b.len()
}

/* ───────────────────────── 解析 ───────────────────────── */

/// §7.2 颜色白名单的黑名单片段（TS `COLOR_BLOCKLIST = /url\(|var\(|expression|calc\(|;|@|\/\*/i`）。
const COLOR_BLOCKLIST: [&str; 7] = ["url(", "var(", "expression", "calc(", ";", "@", "/*"];

fn blocked(s: &str) -> bool {
    let lower = s.to_ascii_lowercase();
    COLOR_BLOCKLIST.iter().any(|p| lower.contains(p))
}

/// TS `HEX_RE`：`#` + 3 / 4 / 6 / 8 位十六进制（大小写不敏感）。
fn parse_hex(s: &str) -> Option<Rgb> {
    let hex = s.strip_prefix('#')?;
    if !matches!(hex.len(), 3 | 4 | 6 | 8) || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let bytes = hex.as_bytes();
    let wide = hex.len() <= 4;
    let part = |i: usize| -> f64 {
        let (hi, lo) = if wide {
            (bytes[i], bytes[i])
        } else {
            (bytes[i * 2], bytes[i * 2 + 1])
        };
        let d = |c: u8| f64::from((c as char).to_digit(16).unwrap_or(0));
        d(hi) * 16.0 + d(lo)
    };
    let has_alpha = matches!(hex.len(), 4 | 8);
    Some(Rgb {
        r: part(0),
        g: part(1),
        b: part(2),
        a: if has_alpha { part(3) / 255.0 } else { 1.0 },
    })
}

/// 字符游标（`RGB_RE` 的手写扫描用）。
struct Cursor {
    chars: Vec<char>,
    pos: usize,
}

impl Cursor {
    fn new(s: &str) -> Cursor {
        Cursor {
            chars: s.chars().collect(),
            pos: 0,
        }
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    /// 连续吃掉满足 `pred` 的字符，返回吃掉的那段。
    fn take_while(&mut self, pred: impl Fn(char) -> bool) -> String {
        let start = self.pos;
        while self.peek().is_some_and(&pred) {
            self.pos += 1;
        }
        self.chars[start..self.pos].iter().collect()
    }

    fn eat(&mut self, want: char) -> bool {
        if self.peek() == Some(want) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    fn eat_ignore_case(&mut self, want: char) -> bool {
        if self.peek().is_some_and(|c| c.eq_ignore_ascii_case(&want)) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    fn at_end(&self) -> bool {
        self.pos >= self.chars.len()
    }
}

fn is_num_char(c: char) -> bool {
    c.is_ascii_digit() || c == '.'
}

/// `RGB_RE = /^rgba?\(\s*([\d.]+)[\s,]+([\d.]+)[\s,]+([\d.]+)(?:[\s,/]+([\d.]+%?))?\s*\)$/i` 的四个捕获组。
///
/// 各段字符类两两不相交（`[\d.]` 与 `[\s,]`），贪婪匹配即确定解；唯一的回溯点是可选的 alpha 组——
/// 它的分隔符 `[\s,/]+` 与收尾的 `\s*` 重叠：分隔符后面不是数字时整组让出，交给 `\s*\)`。
fn rgb_func_parts(s: &str) -> Option<[Option<String>; 4]> {
    let mut c = Cursor::new(s);
    if !(c.eat_ignore_case('r') && c.eat_ignore_case('g') && c.eat_ignore_case('b')) {
        return None;
    }
    c.eat_ignore_case('a');
    if !c.eat('(') {
        return None;
    }
    c.take_while(is_js_space);
    let mut nums: [Option<String>; 4] = [None, None, None, None];
    for (i, slot) in nums.iter_mut().take(3).enumerate() {
        if i > 0 && c.take_while(|ch| is_js_space(ch) || ch == ',').is_empty() {
            return None;
        }
        let n = c.take_while(is_num_char);
        if n.is_empty() {
            return None;
        }
        *slot = Some(n);
    }
    // 可选 alpha：分隔符后紧跟数字才算这一组
    let mark = c.pos;
    let sep = c.take_while(|ch| is_js_space(ch) || ch == ',' || ch == '/');
    if !sep.is_empty() && c.peek().is_some_and(is_num_char) {
        let mut alpha = c.take_while(is_num_char);
        if c.eat('%') {
            alpha.push('%');
        }
        nums[3] = Some(alpha);
    } else {
        c.pos = mark;
    }
    c.take_while(is_js_space);
    (c.eat(')') && c.at_end()).then_some(nums)
}

/// 解析颜色；非法（含黑名单片段）返回 `None`（TS `parseColor`）。
///
/// 只接受 `#rgb` / `#rgba` / `#rrggbb` / `#rrggbbaa` 与 `rgb()` / `rgba()`；首尾空白先剥掉，
/// 剥完超过 64 个 UTF-16 码元也拒绝。`rgb()` 的三个通道取整（`Math.round`），alpha 夹进 0–1
/// （百分号写法按 /100）。
#[must_use]
pub fn parse_color(value: &str) -> Option<Rgb> {
    let s = js_trim(value);
    if s.is_empty() || utf16_len(s) > 64 || blocked(s) {
        return None;
    }
    if let Some(hex) = parse_hex(s) {
        return Some(hex);
    }
    let [r, g, b, a] = rgb_func_parts(s)?;
    let num = |t: Option<&str>, fallback: f64| -> f64 {
        let Some(t) = t else { return fallback };
        let n = match t.strip_suffix('%') {
            Some(body) => js_number(body) / 100.0,
            None => js_number(t),
        };
        if n.is_finite() {
            n
        } else {
            fallback
        }
    };
    let r = num(r.as_deref(), f64::NAN);
    let g = num(g.as_deref(), f64::NAN);
    let b = num(b.as_deref(), f64::NAN);
    if ![r, g, b]
        .iter()
        .all(|n| n.is_finite() && (0.0..=255.0).contains(n))
    {
        return None;
    }
    let a = num(a.as_deref(), 1.0).clamp(0.0, 1.0);
    Some(Rgb {
        r: js_round(r),
        g: js_round(g),
        b: js_round(b),
        a,
    })
}

/// 合法性检查（不关心值，只关心「能不能写进 CSS」；TS `isColor`）。
#[must_use]
pub fn is_color(value: &str) -> bool {
    parse_color(value).is_some()
}

/// `#rrggbb`（通道先取整、夹进 0–255；alpha 丢弃；TS 私有 `rgbToHex`）。
#[must_use]
pub fn rgb_to_hex(c: Rgb) -> String {
    let h = |n: f64| js_round(n).clamp(0.0, 255.0) as u8;
    format!("#{:02x}{:02x}{:02x}", h(c.r), h(c.g), h(c.b))
}

/// `"r g b"` 三整数（§7.2：surfaceRgb / rowRgb / shadeRgb 只接受这种形式；TS `parseRgbTriple`）。
///
/// 按空白切成恰好三段，每段按 `Number()` 读成 0–255 的整数（所以 `1e2`、`0x10` 也算），
/// 回写成以单个空格分隔的十进制。
#[must_use]
pub fn parse_rgb_triple(value: &str) -> Option<String> {
    let parts: Vec<&str> = js_trim(value)
        .split(is_js_space)
        .filter(|p| !p.is_empty())
        .collect();
    if parts.len() != 3 {
        return None;
    }
    let nums: Vec<f64> = parts.iter().map(|p| js_number(p)).collect();
    nums.iter()
        .all(|n| is_js_integer(*n) && (0.0..=255.0).contains(n))
        .then(|| {
            nums.iter()
                .map(|n| js_num_str(*n))
                .collect::<Vec<_>>()
                .join(" ")
        })
}

/// 已校验过的 `"r g b"` 串 → 不透明色；缺段时按 `fallback` 补（TS `split(' ').map(Number)` + `?? 默认`）。
pub(crate) fn triple_rgb(value: &str, fallback: (f64, f64, f64)) -> Rgb {
    let mut it = value.split(' ').map(js_number);
    Rgb::opaque(
        it.next().unwrap_or(fallback.0),
        it.next().unwrap_or(fallback.1),
        it.next().unwrap_or(fallback.2),
    )
}

/* ───────────────────────── 对比度 ───────────────────────── */

fn srgb(c: f64) -> f64 {
    let v = c / 255.0;
    if v <= 0.03928 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

/// WCAG 相对亮度（alpha 不参与）。
#[must_use]
pub fn luminance(c: Rgb) -> f64 {
    0.2126 * srgb(c.r) + 0.7152 * srgb(c.g) + 0.0722 * srgb(c.b)
}

/// WCAG 对比度；`fg` 的 alpha < 1 时先按 [`over`] 合成到 `bg` 上（`bg` 的 alpha 不看）。
#[must_use]
pub fn contrast(fg: Rgb, bg: Rgb) -> f64 {
    let f = if fg.a >= 1.0 { fg } else { over(fg, bg) };
    let a = luminance(f);
    let b = luminance(bg);
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// alpha 合成到不透明底（结果 `a = 1`，通道可带小数）。
#[must_use]
pub fn over(fg: Rgb, bg: Rgb) -> Rgb {
    let a = fg.a;
    Rgb {
        r: fg.r * a + bg.r * (1.0 - a),
        g: fg.g * a + bg.g * (1.0 - a),
        b: fg.b * a + bg.b * (1.0 - a),
        a: 1.0,
    }
}

/* ───────────────────────── HSL ───────────────────────── */

#[derive(Debug, Clone, Copy)]
struct Hsl {
    h: f64,
    s: f64,
    l: f64,
}

fn to_hsl(c: Rgb) -> Hsl {
    let rr = c.r / 255.0;
    let gg = c.g / 255.0;
    let bb = c.b / 255.0;
    let max = rr.max(gg).max(bb);
    let min = rr.min(gg).min(bb);
    let l = (max + min) / 2.0;
    let d = max - min;
    if d == 0.0 {
        return Hsl { h: 0.0, s: 0.0, l };
    }
    let s = if l > 0.5 {
        d / (2.0 - max - min)
    } else {
        d / (max + min)
    };
    let h = if max == rr {
        ((gg - bb) / d + if gg < bb { 6.0 } else { 0.0 }) * 60.0
    } else if max == gg {
        ((bb - rr) / d + 2.0) * 60.0
    } else {
        ((rr - gg) / d + 4.0) * 60.0
    };
    Hsl { h, s, l }
}

fn from_hsl(hsl: Hsl) -> Rgb {
    let hue = ((hsl.h % 360.0) + 360.0) % 360.0;
    let c = (1.0 - (2.0 * hsl.l - 1.0).abs()) * hsl.s;
    let x = c * (1.0 - (((hue / 60.0) % 2.0) - 1.0).abs());
    let m = hsl.l - c / 2.0;
    let seg = ((hue / 60.0).floor() as i64).rem_euclid(6);
    let (r, g, b) = match seg {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    Rgb::opaque((r + m) * 255.0, (g + m) * 255.0, (b + m) * 255.0)
}

/// 色相（度，0–360）。
pub(crate) fn hue_of(c: Rgb) -> f64 {
    to_hsl(c).h
}

/// 最小角距（0–180）。
pub(crate) fn hue_distance(a: f64, b: f64) -> f64 {
    let d = (a - b).abs() % 360.0;
    if d > 180.0 {
        360.0 - d
    } else {
        d
    }
}

/// §2.1.3 hue 守卫：两色「过近」= 色相差 < 30°，且不满足「色相差 ≥ 15° 且 HLS 明度差 ≥ .3」的明度豁免。
#[must_use]
pub fn hue_too_close(a: Rgb, b: Rgb) -> bool {
    let ha = to_hsl(a);
    let hb = to_hsl(b);
    let dh = hue_distance(ha.h, hb.h);
    if dh >= 30.0 {
        return false;
    }
    let exempt = dh >= 15.0 && (ha.l - hb.l).abs() >= 0.3;
    !exempt
}

/// 同色相调明度（§7.2 对比度兜底的 L±20 与各派生档）：明度夹进 .03–.97，结果不透明。
pub(crate) fn adjust_lightness(c: Rgb, towards_light: bool, step: f64) -> Rgb {
    let hsl = to_hsl(c);
    let delta = if towards_light { step } else { -step };
    from_hsl(Hsl {
        l: (hsl.l + delta).clamp(0.03, 0.97),
        ..hsl
    })
}
