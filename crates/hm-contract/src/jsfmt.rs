//! JS 数字串口径的纯函数（r13，NEW-r10-panels-03）：宿主与 `hm-ui` 下发 / 显示的数字要与 TS 渲染层逐字相同，而 Rust
//! 的 `format!` 与 JS `Number.prototype.toFixed` 在「恰好一半」时取舍不同。
//!
//! 此前同一口径在仓库里有七份手写实现（`hm-app` `status_page::js_fixed1`、`hm-core` `deck_panel::js_fixed1` /
//! `opp_panel::js_fixed1` / `overlay_stage::to_fixed1` / `bg::panel::js_to_fixed`、`hm-data`
//! `arena::draft_view::js_to_fixed`、`hm-ui` `pages::to_fixed`），两种算法各自正确但互不对拍；现收成本模块一份，
//! 宿主经 `hm_core::jsfmt` 重导出调用，`hm-ui` 直接调（它只依赖本 crate）。
//!
//! 纯函数、无 IO、可编到 wasm32（同 [`crate::deck_rules`] 的例外）。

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
}
