//! JS 内建语义口径的纯函数：宿主与 `hm-ui` 下发 / 显示的数字和文本要与 JS 内建语义的结果逐字相同，
//! 而 Rust 的默认语义在边界上与 JS 不同——`format!` 与 `Number.prototype.toFixed` 在「恰好一半」时取舍不同，`f64::round`
//! 与 `Math.round` 在负半轴的 .5 上不同，`Display` 没有 JS 的指数写法，`char::is_whitespace` 与 JS 空白差 U+FEFF / U+0085，
//! `u8::from_str_radix` 会收 `decodeURIComponent` 拒收的 `%+F`。
//!
//! `toFixed` 此前在仓库里有七份手写实现（`hm-app` `status_page::js_fixed1`、`hm-core` `deck_panel::js_fixed1` /
//! `opp_panel::js_fixed1` / `overlay_stage::to_fixed1` / `bg::panel::js_to_fixed`、`hm-data`
//! `arena::draft_view::js_to_fixed`、`hm-ui` `pages::to_fixed`），两种算法各自正确但互不对拍，现收成本模块一份；trim /
//! round / Number→String / 百分号解码等同样散有多份副本，口径以本模块为准。宿主直接调用。
//!
//! 纯函数、无 IO、可编到 wasm32（同 [`crate::deck_rules`] 的例外）。但 [`js_to_fixed`](crate::jsfmt::js_to_fixed)、[`js_number_to_string`](crate::jsfmt::js_number_to_string)、
//! [`compact_count`](crate::jsfmt::compact_count) 走 Rust 浮点格式化：hm-ui 的 wasm 目标不得调用，那边交给 JS，只在原生单测里拿它们作替身。

/// JS `Number.prototype.toFixed(digits)`。
///
/// 与 Rust `format!("{:.N}")` 只差在**恰好一半**：两者都按二进制值的精确十进制展开取最近，平局时 JS 取绝对值更大的
/// 那个（`(0.25).toFixed(1) === "0.3"`），Rust 取偶数（`"0.2"`）。平局只在 `|x|·10^d` 精确等于 `k + 0.5` 时出现——
/// 乘法用 `mul_add` 验证无舍入，避免把 `0.35`（实为 0.3499…）这类「乘出来恰好 .5」的值误判为平局（若实数积恰为
/// `k + 0.5`，它可精确表示，浮点积必然无舍入，故此判定不漏）。
///
/// - 负数先取绝对值再补 `-`：舍入后为 0 的负数也保留符号（`(-0.04).toFixed(1) === "-0.0"`），只有 `-0` 本身写 `0.0`；
/// - 非有限值照 JS `String(x)` 写 `NaN` / `Infinity` / `-Infinity`；
/// - 只用于 `|x| < 1e21`、`digits` ≤ 20 的量（场均 / 百分比 / MB 数 / 坐标）：JS 在 `|x| ≥ 1e21` 时改写指数形式，
///   本函数不复刻；`digits` 超过 100（JS 抛 `RangeError`）按 100 截。
#[must_use]
pub fn js_to_fixed(x: f64, digits: u32) -> String {
    if x.is_nan() {
        return "NaN".to_owned();
    }
    if x.is_infinite() {
        return if x > 0.0 { "Infinity" } else { "-Infinity" }.to_owned();
    }
    let digits = digits.min(100);
    let d = digits as usize;
    let abs = x.abs();
    let scale = 10_f64.powi(digits as i32);
    let scaled = abs * scale;
    let exact = abs.mul_add(scale, -scaled) == 0.0;
    let body = if exact && (scaled - scaled.floor()) == 0.5 {
        format!("{:.*}", d, (scaled.floor() + 1.0) / scale)
    } else {
        format!("{abs:.d$}")
    };
    if x < 0.0 {
        format!("-{body}")
    } else {
        body
    }
}

/// JS `String(x)`（`Number::toString`，基数 10）：最短往返的有效数字；小数点位置 `n` 落在 (−6, 21] 时写定点，其外写指数
/// （`1e-7`、`1.5e+21`，正指数带 `+`）；`-0` 写 `0`；非有限值写 `NaN` / `Infinity` / `-Infinity`。
#[must_use]
pub fn js_number_to_string(x: f64) -> String {
    if x.is_nan() {
        return "NaN".to_owned();
    }
    if x == 0.0 {
        return "0".to_owned();
    }
    if x.is_infinite() {
        return if x > 0.0 { "Infinity" } else { "-Infinity" }.to_owned();
    }
    // `{:e}` 的尾数就是最短往返的有效数字 s（k 位），指数 e 即 ECMAScript 的 n − 1：x = s × 10^(n − k)
    let sci = format!("{:e}", x.abs());
    let (mantissa, exp) = sci.split_once('e').unwrap_or((sci.as_str(), "0"));
    let n = exp.parse::<i32>().unwrap_or(0) + 1;
    let digits: String = mantissa.chars().filter(|c| *c != '.').collect();
    let k = i32::try_from(digits.len()).unwrap_or(i32::MAX);
    let body = if (k..=21).contains(&n) {
        format!("{digits}{}", "0".repeat(n.abs_diff(k) as usize))
    } else if (1..=21).contains(&n) {
        let (int, frac) = digits.split_at(n.unsigned_abs() as usize);
        format!("{int}.{frac}")
    } else if (-5..=0).contains(&n) {
        format!("0.{}{digits}", "0".repeat(n.unsigned_abs() as usize))
    } else {
        let e = n - 1;
        let sign = if e < 0 { '-' } else { '+' };
        match digits.split_at(1) {
            (first, "") => format!("{first}e{sign}{}", e.unsigned_abs()),
            (first, rest) => format!("{first}.{rest}e{sign}{}", e.unsigned_abs()),
        }
    };
    if x < 0.0 {
        format!("-{body}")
    } else {
        body
    }
}

/// JS `Math.round`：最近的整数，恰在 .5 时朝 +∞（`Math.round(-2.5) === -2`；Rust `f64::round` 远离 0）。NaN / ±∞ / ±0
/// 原样，[−0.5, 0) 得 `-0`。
///
/// 不能写成 `(x + 0.5).floor()`：加法会舍入，`0.49999999999999994` 得 1、`2^52 + 1` 得 `2^52 + 2`；`x - floor(x)` 恒精确。
#[must_use]
pub fn js_round(x: f64) -> f64 {
    if !x.is_finite() || x == 0.0 {
        return x;
    }
    let floor = x.floor();
    let rounded = if x - floor >= 0.5 { floor + 1.0 } else { floor };
    if rounded == 0.0 && x < 0.0 {
        -0.0
    } else {
        rounded
    }
}

/// JS 正则 `\s` 与 `String.prototype.trim` 认的空白：WhiteSpace + LineTerminator（ES2023 §12.2 / §12.3）。与
/// `char::is_whitespace` 差两处：U+FEFF 算（Rust 不算），U+0085 不算（Rust 算）。
#[must_use]
pub fn is_js_space(c: char) -> bool {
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

/// `String.prototype.trim`（空白口径见 [`is_js_space`]）。
#[must_use]
pub fn js_trim(s: &str) -> &str {
    s.trim_matches(is_js_space)
}

/// `String.prototype.trimStart`。
#[must_use]
pub fn js_trim_start(s: &str) -> &str {
    s.trim_start_matches(is_js_space)
}

/// `String.prototype.trimEnd`。
#[must_use]
pub fn js_trim_end(s: &str) -> &str {
    s.trim_end_matches(is_js_space)
}

/// `s.length`：UTF-16 码元数（BMP 外的字符算 2）。
#[must_use]
pub fn utf16_len(s: &str) -> usize {
    s.encode_utf16().count()
}

/// `decodeURIComponent`：`%XX` 逐字节还原，结果须是合法 UTF-8。`%` 后不足两位、不是两位十六进制数字（`%+F`、`%-1`、
/// `% 1` 都不算）或解出的字节不成合法 UTF-8 时为 `None`（JS 抛 `URIError`）。
#[must_use]
pub fn percent_decode(s: &str) -> Option<String> {
    if !s.contains('%') {
        return Some(s.to_owned());
    }
    let hex = |b: Option<&u8>| b.and_then(|&b| char::from(b).to_digit(16));
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hi = hex(bytes.get(i + 1))?;
            let lo = hex(bytes.get(i + 2))?;
            out.push(u8::try_from(hi * 16 + lo).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// 大样本压成 `1.2k` / `3.4M`。`|n| ≥ 1e6` 写一位小数的 M、`≥ 1000` 写一位小数的 k（末尾 `.0` 去掉），
/// 其余写 `String(Math.round(n))`；非有限值写空串。
#[must_use]
pub fn compact_count(n: f64) -> String {
    if !n.is_finite() {
        return String::new();
    }
    let short = |v: f64, unit: &str| {
        let text = js_to_fixed(v, 1);
        format!("{}{unit}", text.strip_suffix(".0").unwrap_or(&text))
    };
    let abs = n.abs();
    if abs >= 1_000_000.0 {
        short(n / 1_000_000.0, "M")
    } else if abs >= 1000.0 {
        short(n / 1000.0, "k")
    } else {
        js_number_to_string(js_round(n))
    }
}

/// `m:ss`（分钟不补零），满一小时写 `h:mm:ss`；秒数向下取整，负数按 0。只用于计时秒数：非有限值也按 0
/// （不写出 `NaN:NaN` / `Infinity:NaN:NaN`）。
#[must_use]
pub fn format_mm_ss(total_sec: f64) -> String {
    let sec = if total_sec.is_finite() && total_sec > 0.0 {
        total_sec.floor() as i64
    } else {
        0
    };
    let (h, m, s) = (sec / 3600, (sec % 3600) / 60, sec % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 七份旧实现各自的用例并集（期望值即 JS `x.toFixed(d)` 的结果），出处写在每组前。
    #[test]
    fn js_to_fixed_matches_js_to_fixed() {
        let cases: &[(f64, u32, &str)] = &[
            // hm-app status_page::js_fixed1（MB 数 / 场均）
            (3.25, 1, "3.3"),
            (3.7, 1, "3.7"),
            (0.35, 1, "0.3"),
            (1.45, 1, "1.4"),
            (2.75, 1, "2.8"),
            (10.0, 1, "10.0"),
            (0.0, 1, "0.0"),
            (-0.04, 1, "-0.0"),
            // hm-core opp_panel::js_fixed1（云端胜率）
            (55.0, 1, "55.0"),
            (52.25, 1, "52.3"),
            (0.15, 1, "0.1"),
            (49.96, 1, "50.0"),
            // hm-core bg::panel::js_to_fixed（场均 / 选取率）
            (3.7696, 2, "3.77"),
            (33.61, 0, "34"),
            (3.456, 2, "3.46"),
            (4.0, 2, "4.00"),
            (51.25, 1, "51.3"),
            (0.125, 2, "0.13"),
            (1.005, 2, "1.00"),
            (2.3333, 2, "2.33"),
            (200.0 / 3.0, 0, "67"),
            (12.4, 0, "12"),
            (-0.004, 2, "-0.00"),
            // hm-data arena::draft_view::js_to_fixed / hm-core overlay_stage::to_fixed1
            (0.25, 1, "0.3"),
            (-1.25, 1, "-1.3"),
            (-0.0, 2, "0.00"),
            (71.0, 1, "71.0"),
            // hm-ui pages::to_fixed
            (55.25, 1, "55.3"),
            (-0.25, 1, "-0.3"),
            (56.4, 1, "56.4"),
            (1.25, 2, "1.25"),
            (48.0, 1, "48.0"),
            (57.0, 1, "57.0"),
            (-0.0, 1, "0.0"),
            (3.0, 0, "3"),
        ];
        for &(x, digits, want) in cases {
            assert_eq!(js_to_fixed(x, digits), want, "({x}).toFixed({digits})");
        }
    }

    #[test]
    fn js_to_fixed_non_finite_like_js_string() {
        assert_eq!(js_to_fixed(f64::NAN, 1), "NaN");
        assert_eq!(js_to_fixed(f64::INFINITY, 2), "Infinity");
        assert_eq!(js_to_fixed(f64::NEG_INFINITY, 0), "-Infinity");
    }

    /// 旧实现里另一种算法（按 60 位精确十进制展开逐位取舍，`status_page` / `deck_panel` / `opp_panel` / `bg::panel`
    /// 用过）在本仓库用到的量级上与本函数逐值相同：扫一遍 0–20 的千分位、0–100 的 0.05 步长（百分比）与几组边界值
    /// 对拍，锁住合并没有改变任何读数。
    #[test]
    fn js_to_fixed_agrees_with_exact_expansion_algorithm() {
        fn by_expansion(x: f64, digits: usize) -> String {
            let exact = format!("{:.60}", x.abs());
            let (int_part, frac) = exact.split_once('.').unwrap_or((exact.as_str(), ""));
            let digit = |k: usize| {
                frac.as_bytes()
                    .get(k)
                    .map_or(0, |b| u128::from(b.saturating_sub(b'0')))
            };
            let mut scaled = int_part.parse::<u128>().unwrap_or(0);
            for k in 0..digits {
                scaled = scaled * 10 + digit(k);
            }
            if digit(digits) >= 5 {
                scaled += 1;
            }
            let text = if digits == 0 {
                scaled.to_string()
            } else {
                let pow = 10_u128.pow(u32::try_from(digits).unwrap_or(0));
                format!("{}.{:0digits$}", scaled / pow, scaled % pow)
            };
            if x < 0.0 {
                format!("-{text}")
            } else {
                text
            }
        }
        let grid = (0..=20_000_i32)
            .map(|i| f64::from(i) / 1000.0)
            .chain((0..=2_000_i32).map(|i| f64::from(i) / 20.0));
        for x in grid {
            for digits in 0..=2_u32 {
                assert_eq!(
                    js_to_fixed(x, digits),
                    by_expansion(x, digits as usize),
                    "({x}).toFixed({digits})"
                );
                assert_eq!(
                    js_to_fixed(-x, digits),
                    by_expansion(-x, digits as usize),
                    "({}).toFixed({digits})",
                    -x
                );
            }
        }
        for x in [
            0.05, 0.15, 0.45, 1.005, 2.675, 8.345, 1234.5678, 99.995, 1e-7, 0.000_5,
        ] {
            for digits in 0..=3_u32 {
                assert_eq!(js_to_fixed(x, digits), by_expansion(x, digits as usize));
            }
        }
    }

    /// 期望值即 JS `String(x)`。xtask `json::number_to_string` 与 hm-contract `skin::color::js_num_str` 的用例并入。
    #[test]
    fn js_number_to_string_matches_js_string() {
        let cases: &[(f64, &str)] = &[
            (0.0, "0"),
            (-0.0, "0"),
            (7.0, "7"),
            (-25.0, "-25"),
            (256.0, "256"),
            (0.5, "0.5"),
            (0.62, "0.62"),
            (0.05, "0.05"),
            (0.1 + 0.2, "0.30000000000000004"),
            (-1.5, "-1.5"),
            (100.0, "100"),
            (1234.5, "1234.5"),
            (1_758_268_800_200.0, "1758268800200"),
            (123_456_789_012_345_680_000.0, "123456789012345680000"),
            (1e20, "100000000000000000000"),
            (1e21, "1e+21"),
            (1.5e21, "1.5e+21"),
            (-1e21, "-1e+21"),
            (1.7976931348623157e308, "1.7976931348623157e+308"),
            (1e-6, "0.000001"),
            (1.234e-6, "0.000001234"),
            (-1e-6, "-0.000001"),
            (1e-7, "1e-7"),
            (1.5e-7, "1.5e-7"),
            (-1.5e-7, "-1.5e-7"),
            (5e-324, "5e-324"),
            (2f64.powi(53), "9007199254740992"),
            (f64::NAN, "NaN"),
            (f64::INFINITY, "Infinity"),
            (f64::NEG_INFINITY, "-Infinity"),
        ];
        for &(x, want) in cases {
            assert_eq!(js_number_to_string(x), want, "String({x:e})");
        }
    }

    /// 定点区间内与 Rust `Display` 逐字相同（同为最短往返，只差 `-0`）：扫一段宽量级网格对拍。
    #[test]
    fn js_number_to_string_agrees_with_display_in_the_fixed_range() {
        let mut x = 1e-6_f64;
        while x < 1e21 {
            for v in [x, x * 1.234_567_891, x * 3.0 + 0.1, -x * 7.77] {
                if (1e-6..1e21).contains(&v.abs()) {
                    assert_eq!(js_number_to_string(v), format!("{v}"), "{v:e}");
                }
            }
            x *= 1.7;
        }
    }

    /// 期望值即 JS `Math.round(x)`；边界值是 `(x + 0.5).floor()` 写法会算错的那几个。
    #[test]
    fn js_round_matches_math_round() {
        let cases: &[(f64, f64)] = &[
            (2.5, 3.0),
            (-2.5, -2.0),
            (-1.5, -1.0),
            (1.5, 2.0),
            (2.4, 2.0),
            (-2.6, -3.0),
            (2.0, 2.0),
            (0.49999999999999994, 0.0),
            (-0.49999999999999994, -0.0),
            (4_503_599_627_370_497.0, 4_503_599_627_370_497.0),
            (-4_503_599_627_370_497.0, -4_503_599_627_370_497.0),
            (1e300, 1e300),
            (16_000.4, 16_000.0),
            (15_500.5, 15_501.0),
        ];
        for &(x, want) in cases {
            assert_eq!(js_round(x), want, "Math.round({x})");
        }
        assert!(js_round(f64::NAN).is_nan());
        assert_eq!(js_round(f64::INFINITY), f64::INFINITY);
        assert_eq!(js_round(f64::NEG_INFINITY), f64::NEG_INFINITY);
        // Math.round(-0.5) / (-0.2) / (-0) 都是 -0，(0.2) 是 +0
        for x in [-0.5, -0.2, -0.0] {
            let r = js_round(x);
            assert!(
                r == 0.0 && r.is_sign_negative(),
                "Math.round({x}) 应为 -0，得 {r}"
            );
        }
        assert!(js_round(0.2).is_sign_positive());
        assert!(js_round(0.0).is_sign_positive());
    }

    #[test]
    fn js_space_is_whitespace_plus_bom_minus_nel() {
        for c in [
            '\t', '\n', '\u{b}', '\u{c}', '\r', ' ', '\u{a0}', '\u{1680}', '\u{2000}', '\u{2005}',
            '\u{200a}', '\u{2028}', '\u{2029}', '\u{202f}', '\u{205f}', '\u{3000}', '\u{feff}',
        ] {
            assert!(is_js_space(c), "{:?}", c as u32);
        }
        for c in [
            '\u{85}', '\u{180e}', '\u{200b}', '\u{1c}', '\u{1f}', '\0', 'a', '\u{2060}',
        ] {
            assert!(!is_js_space(c), "{:?}", c as u32);
        }
        // 与 Rust 口径恰差 U+FEFF / U+0085 两个字符
        for cp in 0..=0x3000_u32 {
            let Some(c) = char::from_u32(cp) else {
                continue;
            };
            if c != '\u{85}' {
                assert_eq!(is_js_space(c), c.is_whitespace(), "U+{cp:04X}");
            }
        }
        assert!(!is_js_space('\u{85}') && '\u{85}'.is_whitespace());
        assert!(is_js_space('\u{feff}') && !'\u{feff}'.is_whitespace());
    }

    #[test]
    fn js_trim_family_follows_js() {
        assert_eq!(js_trim("\u{feff} a b \u{3000}\n"), "a b");
        assert_eq!(
            js_trim("\u{85}a\u{85}"),
            "\u{85}a\u{85}",
            "U+0085 不是 JS 空白"
        );
        assert_eq!(js_trim("\u{feff}[Power]\r\n"), "[Power]");
        assert_eq!(js_trim(" \t\u{a0}\u{2028} "), "");
        assert_eq!(js_trim(""), "");
        assert_eq!(js_trim_start("\u{feff}  a  "), "a  ");
        assert_eq!(js_trim_end("  a \u{2029}"), "  a");
        assert_eq!(js_trim_start("\u{85} a"), "\u{85} a");
        assert_eq!(js_trim_end("a \u{85}"), "a \u{85}");
    }

    #[test]
    fn utf16_len_counts_code_units() {
        assert_eq!(utf16_len(""), 0);
        assert_eq!(utf16_len("abc"), 3);
        assert_eq!(utf16_len("中文"), 2);
        assert_eq!(utf16_len("é"), 1);
        assert_eq!(utf16_len("😀"), 2, "BMP 外算两个码元");
        assert_eq!(utf16_len("a😀b"), 4);
    }

    /// 期望值即 JS `decodeURIComponent`（`None` 对应抛 `URIError`）。
    #[test]
    fn percent_decode_matches_decode_uri_component() {
        let ok: &[(&str, &str)] = &[
            ("", ""),
            ("plain", "plain"),
            ("a%20b", "a b"),
            ("%2F%2f", "//"),
            ("%E4%B8%AD", "中"),
            ("%e4%b8%ad文", "中文"),
            ("%25", "%"),
            ("%2e%2E%2F", "../"),
            ("C%3A%5Cskins", "C:\\skins"),
            ("%00", "\0"),
            ("%F0%9F%98%80", "😀"),
            ("中%41", "中A"),
            ("+", "+"),
        ];
        for &(input, want) in ok {
            assert_eq!(percent_decode(input).as_deref(), Some(want), "{input:?}");
        }
        for bad in [
            "%",
            "%4",
            "a%",
            "%%41",
            "%G1",
            "%1G",
            "%+F",
            "%-1",
            "% 1",
            "%\u{e9}1",
            "%E4%B8",
            "%E4",
            "%80",
            "%C0%AF",
            "%ED%A0%80",
            "%F4%90%80%80",
            "%E4%B8中",
            "中%80",
        ] {
            assert_eq!(percent_decode(bad), None, "{bad:?}");
        }
    }

    /// `compact_count` 的期望值逐条写死。
    #[test]
    fn compact_count_matches_ts() {
        let cases: &[(f64, &str)] = &[
            (0.0, "0"),
            (999.0, "999"),
            (999.4, "999"),
            (999.5, "1000"),
            (-0.4, "0"),
            (-2.5, "-2"),
            (1000.0, "1k"),
            (1234.0, "1.2k"),
            (1250.0, "1.3k"),
            (2250.0, "2.3k"),
            (-1500.0, "-1.5k"),
            (999_949.0, "999.9k"),
            (999_999.0, "1000k"),
            (1_000_000.0, "1M"),
            (3_456_789.0, "3.5M"),
            (-1_000_000.0, "-1M"),
            (1.5e9, "1500M"),
        ];
        for &(n, want) in cases {
            assert_eq!(compact_count(n), want, "compactCount({n})");
        }
        for n in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert_eq!(compact_count(n), "", "{n}");
        }
    }

    #[test]
    fn format_mm_ss_matches_ts() {
        let cases: &[(f64, &str)] = &[
            (0.0, "0:00"),
            (5.0, "0:05"),
            (59.9, "0:59"),
            (75.0, "1:15"),
            (600.0, "10:00"),
            (3599.0, "59:59"),
            (3600.0, "1:00:00"),
            (3725.0, "1:02:05"),
            (36_000.0, "10:00:00"),
            (-5.0, "0:00"),
            (-0.0, "0:00"),
        ];
        for &(sec, want) in cases {
            assert_eq!(format_mm_ss(sec), want, "formatMmSs({sec})");
        }
        for sec in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert_eq!(format_mm_ss(sec), "0:00", "{sec}");
        }
    }
}
