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
