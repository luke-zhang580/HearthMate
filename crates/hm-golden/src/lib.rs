//! # hm-golden
//!
//! 金标对拍（**dev-only**，`publish = false`）：读 `fixtures/golden/**`（由 TS 侧
//! `npm run dump-golden` 产出，P0-B 交付），跑 hm-core / hm-data，与 TS 产物逐字段比对。
//!
//! 规格见 `docs/rust/00-架构与阶段.md` §2.3。本 crate 只提供比对工具，
//! 断言在 `tests/golden.rs` 里。

#![deny(unsafe_code)]
#![deny(missing_debug_implementations)]

pub mod arena_log;

use std::path::{Path, PathBuf};

/// 金标重放用的内存卡库（`FixtureCardsDb` / `SharedCardsDb`，两份对拍共用）。
pub mod cards_fixture;
/// 驱动 `BgOps` 所需的最小构筑上下文（战棋对拍用）。
pub mod power;

/// 金标根目录：仓库根的 `fixtures/golden`。
///
/// `CARGO_MANIFEST_DIR` 指向 `crates/hm-golden`，向上两级即仓库根。
#[must_use]
pub fn golden_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("fixtures")
        .join("golden")
}

/// 金标是否已导出。P0-B 落地前恒为 `false`，测试据此 skip 而不是红。
#[must_use]
pub fn golden_available() -> bool {
    golden_root().is_dir()
}

/// canonical JSON 比较：`1` 与 `1.0` 视为相等，浮点允许 `abs < 1e-9` 的末位差。
///
/// 规格 §2.3：「允许的差异只有浮点末位」。
#[must_use]
pub fn json_eq_canonical(a: &serde_json::Value, b: &serde_json::Value) -> bool {
    use serde_json::Value;
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => match (x.as_f64(), y.as_f64()) {
            (Some(x), Some(y)) => (x - y).abs() < 1e-9,
            _ => x == y,
        },
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(x, y)| json_eq_canonical(x, y))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len()
                && x.iter()
                    .all(|(k, v)| y.get(k).is_some_and(|w| json_eq_canonical(v, w)))
        }
        _ => a == b,
    }
}

/// 仓库根目录（`CARGO_MANIFEST_DIR` 指向 `crates/hm-golden`，向上两级）。
#[must_use]
pub fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
}

/// 外置规则表目录：仓库根的 `data/rules`（`RuleSet::load` 的入参）。
#[must_use]
pub fn rules_dir() -> PathBuf {
    repo_root().join("data").join("rules")
}

/// 读一份金标 JSON；读不到 / 解析失败直接 panic（测试期望文件在仓库里）。
///
/// # Panics
/// 文件不存在或不是合法 JSON 时 panic —— 金标缺失属于夹具问题，不该静默跳过。
#[must_use]
pub fn read_golden(rel: &str) -> serde_json::Value {
    let path = golden_root().join(rel);
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|err| panic!("读金标 {} 失败：{err}", path.display()));
    serde_json::from_str(&text)
        .unwrap_or_else(|err| panic!("金标 {} 不是合法 JSON：{err}", path.display()))
}

/// 断言两份 canonical JSON 相等；不等时打印首个差异路径与两侧取值。
///
/// # Panics
/// 不相等时 panic（测试语义）。
pub fn assert_json_eq(label: &str, got: &serde_json::Value, want: &serde_json::Value) {
    if json_eq_canonical(got, want) {
        return;
    }
    let mut path = String::new();
    let (a, b) = first_diff_pair(got, want, &mut path);
    panic!("{label} 与金标不符\n  差异路径: {path}\n  Rust : {a}\n  金标 : {b}");
}

/// 逐层下钻找到第一处不等的子树，`path` 累积 JSON 指针式路径（`assert_json_eq` 内部用；对外的路径报告见 [`first_diff`]）。
fn first_diff_pair(
    a: &serde_json::Value,
    b: &serde_json::Value,
    path: &mut String,
) -> (String, String) {
    use serde_json::Value;
    match (a, b) {
        (Value::Array(x), Value::Array(y)) if x.len() == y.len() => {
            for (i, (xa, yb)) in x.iter().zip(y).enumerate() {
                if !json_eq_canonical(xa, yb) {
                    path.push_str(&format!("[{i}]"));
                    return first_diff_pair(xa, yb, path);
                }
            }
        }
        (Value::Object(x), Value::Object(y)) => {
            for (k, v) in x {
                match y.get(k) {
                    Some(w) if json_eq_canonical(v, w) => {}
                    Some(w) => {
                        path.push_str(&format!(".{k}"));
                        return first_diff_pair(v, w, path);
                    }
                    None => {
                        path.push_str(&format!(".{k}"));
                        return (v.to_string(), "<缺失>".to_owned());
                    }
                }
            }
            for k in y.keys() {
                if !x.contains_key(k) {
                    path.push_str(&format!(".{k}"));
                    return ("<缺失>".to_owned(), y[k].to_string());
                }
            }
        }
        _ => {}
    }
    (truncate(&a.to_string()), truncate(&b.to_string()))
}

fn truncate(s: &str) -> String {
    if s.chars().count() <= 400 {
        return s.to_owned();
    }
    s.chars().take(400).collect::<String>() + "…"
}

/// 第一处不相等的位置（JSON Pointer 风格路径 + 两侧取值），用于金标失败时的可读报告。
///
/// 判等口径与 [`json_eq_canonical`] 完全相同，因此「`json_eq_canonical` 为假」
/// 必定能在这里找到一条路径。
#[must_use]
pub fn first_diff(actual: &serde_json::Value, expected: &serde_json::Value) -> Option<String> {
    fn walk(path: &str, a: &serde_json::Value, b: &serde_json::Value) -> Option<String> {
        use serde_json::Value;
        match (a, b) {
            (Value::Array(x), Value::Array(y)) => {
                if x.len() != y.len() {
                    return Some(format!("{path}: 数组长度 {} != {}", x.len(), y.len()));
                }
                for (i, (xi, yi)) in x.iter().zip(y).enumerate() {
                    if let Some(found) = walk(&format!("{path}/{i}"), xi, yi) {
                        return Some(found);
                    }
                }
                None
            }
            (Value::Object(x), Value::Object(y)) => {
                for (k, v) in x {
                    match y.get(k) {
                        None => return Some(format!("{path}/{k}: 多出字段（期望里没有）")),
                        Some(w) => {
                            if let Some(found) = walk(&format!("{path}/{k}"), v, w) {
                                return Some(found);
                            }
                        }
                    }
                }
                for k in y.keys() {
                    if !x.contains_key(k) {
                        return Some(format!("{path}/{k}: 缺字段"));
                    }
                }
                None
            }
            _ if json_eq_canonical(a, b) => None,
            _ => Some(format!("{path}: 实际 {a} != 期望 {b}")),
        }
    }
    walk("", actual, expected)
}

#[cfg(test)]
mod tests {
    use super::json_eq_canonical;
    use serde_json::json;

    #[test]
    fn integer_and_float_forms_compare_equal() {
        assert!(json_eq_canonical(&json!(1), &json!(1.0)));
        assert!(json_eq_canonical(
            &json!({ "a": [1, 2.0] }),
            &json!({ "a": [1.0, 2] })
        ));
        assert!(!json_eq_canonical(&json!(1), &json!(2)));
        assert!(!json_eq_canonical(
            &json!({ "a": 1 }),
            &json!({ "a": 1, "b": 2 })
        ));
    }

    #[test]
    fn negative_zero_matches_zero() {
        assert!(json_eq_canonical(&json!(-0.0), &json!(0)));
    }
}
