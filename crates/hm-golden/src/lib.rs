//! # hm-golden
//!
//! 金标对拍（**dev-only**，`publish = false`）：读 `fixtures/golden/**`，跑 hm-core / hm-data，
//! 与快照逐字段比对。初版快照由已归档的 TS 导出器产出；TS 主进程归档后它们是 **Rust 自己的
//! 回归快照**，重写走 `HM_GOLDEN_BLESS=1` + `scripts/golden-diff-check.mjs`（ROADMAP R7，
//! 见 `fixtures/golden/README.md`）。
//!
//! 规格见 `docs/rust/00-架构与阶段.md` §2.3。本 crate 只提供比对工具，
//! 断言在 `tests/*.rs` 里。

#![deny(unsafe_code)]
#![deny(missing_debug_implementations)]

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

/// 取金标根目录；**不存在就直接失败**（C3-01）。
///
/// 阶段 0（金标导出与工作区并行落地）时这里是 `golden_available() -> bool`，
/// 缺目录时各用例 `return` 成「通过」。金标入库之后那条分支只剩一个作用：目录被改名、
/// 稀疏检出或 CI 没带夹具时，十来个对拍用例在 0.01 s 内全绿、一条金标都没比。
/// 所以现在缺目录一律 panic，并把实际查找的路径打出来。
#[must_use]
#[track_caller]
pub fn require_golden() -> PathBuf {
    require_golden_at(&golden_root())
}

/// [`require_golden`] 的可注入版本（单测用它验证「缺目录必红」）。
#[must_use]
#[track_caller]
pub fn require_golden_at(root: &Path) -> PathBuf {
    assert!(
        root.is_dir(),
        "金标目录不存在：{}。fixtures/golden 随仓库入库，缺失说明检出不完整（稀疏检出 / \
         目录被改名 / CI 没带夹具）；金标缺失不能当作通过。重写金标见 fixtures/golden/README.md",
        root.display()
    );
    root.to_path_buf()
}

/// 对拍依赖的单个随包文件（如 `data/cards-snapshot-zhCN.json.gz`）；不存在就失败，口径同
/// [`require_golden_at`]。
#[track_caller]
pub fn require_file(path: &Path) {
    assert!(
        path.is_file(),
        "对拍依赖的文件不存在：{}（随仓库入库，缺失不能当作通过）",
        path.display()
    );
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

/// canonical JSON 文本，与 `archive/electron-ts:src/main/tools/canonicalJson.ts` **逐字节**同口径。
///
/// 金标文件当初由 TS 导出器写出，重写（bless）时必须还原同一份序列化规则，
/// 否则整棵树都会因为排版差异而"变动"，diff 核对也就失去意义：
///
/// 1. 对象键按 **UTF-16 码元序**升序（JS `Array.prototype.sort` 的默认序），
///    与 `serde_json` 的插入序 / Rust 的 `str` 序都不是一回事；
/// 2. `-0` 写作 `0`；非有限数写 `null`；
/// 3. 整数值不写小数尾（JS `String(50.0) === "50"`）；
/// 4. 无任何多余空白。
#[must_use]
pub fn canonical_json(value: &serde_json::Value) -> String {
    let mut out = String::new();
    write_canonical(value, &mut out);
    out
}

/// 落盘用：canonical JSON + 末尾换行（POSIX 文本文件口径，同 `canonicalJsonFile`）。
#[must_use]
pub fn canonical_json_file(value: &serde_json::Value) -> String {
    let mut text = canonical_json(value);
    text.push('\n');
    text
}

/// JS `String(n)`：整数不带小数尾，`-0` 归一为 `0`，非有限数写 `null`。
fn write_number(n: &serde_json::Number, out: &mut String) {
    if let Some(i) = n.as_i64() {
        out.push_str(&i.to_string());
        return;
    }
    if let Some(u) = n.as_u64() {
        out.push_str(&u.to_string());
        return;
    }
    let Some(f) = n.as_f64() else {
        out.push_str("null");
        return;
    };
    if !f.is_finite() {
        out.push_str("null");
        return;
    }
    // 2^53：超过这个量级 JS 的 String(n) 也开始用指数写法，VM 里不会出现
    if f.fract() == 0.0 && f.abs() < 9_007_199_254_740_992.0 {
        #[allow(clippy::cast_possible_truncation)]
        let i = f as i64;
        out.push_str(&i.to_string());
        return;
    }
    out.push_str(&f.to_string());
}

fn write_canonical(value: &serde_json::Value, out: &mut String) {
    use serde_json::Value;
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Number(n) => write_number(n, out),
        // 字符串转义口径与 JSON.stringify 一致，交给 serde_json
        Value::String(s) => out.push_str(&Value::String(s.clone()).to_string()),
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_canonical(item, out);
            }
            out.push(']');
        }
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort_by_key(|k| k.encode_utf16().collect::<Vec<u16>>());
            out.push('{');
            for (i, k) in keys.into_iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&Value::String(k.clone()).to_string());
                out.push(':');
                write_canonical(&map[k.as_str()], out);
            }
            out.push('}');
        }
    }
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

    #[test]
    fn canonical_json_sorts_keys_and_drops_whitespace() {
        // 插入序是 b → a → A，输出必须按 UTF-16 码元序（大写在小写前）
        let v = json!({ "b": 1, "a": [1, 2], "A": null });
        assert_eq!(super::canonical_json(&v), r#"{"A":null,"a":[1,2],"b":1}"#);
    }

    #[test]
    fn canonical_json_writes_numbers_like_js() {
        assert_eq!(super::canonical_json(&json!(-0.0)), "0");
        assert_eq!(super::canonical_json(&json!(50.0)), "50");
        assert_eq!(super::canonical_json(&json!(0.7)), "0.7");
        assert_eq!(
            super::canonical_json(&json!(1_789_812_000_000_i64)),
            "1789812000000"
        );
    }

    #[test]
    fn canonical_json_file_ends_with_one_newline() {
        assert_eq!(super::canonical_json_file(&json!({})), "{}\n");
    }

    /// C3-01：金标目录缺失必须红，不能像阶段 0 那样 `return` 成通过。
    #[test]
    #[should_panic(expected = "金标目录不存在")]
    fn missing_golden_dir_fails_instead_of_skipping() {
        let missing = std::env::temp_dir().join("hm-golden-c3-01-definitely-missing");
        let _ = std::fs::remove_dir_all(&missing);
        let _ = super::require_golden_at(&missing);
    }

    #[test]
    #[should_panic(expected = "对拍依赖的文件不存在")]
    fn missing_bundled_file_fails_instead_of_skipping() {
        super::require_file(&std::env::temp_dir().join("hm-golden-c3-01-missing.json.gz"));
    }

    #[test]
    fn repo_golden_dir_is_present() {
        assert!(super::require_golden().join("power").is_dir());
    }
}
