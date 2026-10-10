//! 结果 → 作业摘要 Markdown + 工作流注解 + 失败数（逐项平移 `scripts/cascade-smoke/summarize.mjs`，含 r14-ratchet 的 SKIP 口径）。
//!
//! - `$GITHUB_STEP_SUMMARY`：每条断言一行 PASS / **FAIL** / SKIP，失败的附期望与实测；
//! - 每条 FAIL 发一条 `::error` 注解；`summary.json` 缺失（套件中途崩了 / 浏览器没起来）同样按失败报；
//! - 每条 SKIP（CI 没有宿主 settings schema 时设置页 10 条）发一条 `::warning` 注解，摘要顶部与「SKIP」一节单列；
//! - 退出码：有失败 → 1；全过 → 0。

use crate::json::{js_slice_utf16, J};

/// Markdown 表格单元格转义
fn cell(v: &J) -> String {
    let s = if v.is_nullish() {
        String::new()
    } else {
        v.js_string()
    };
    s.replace('|', "\\|")
        .replace("\r\n", " ")
        .replace('\n', " ")
}

fn cell_str(s: &str) -> String {
    cell(&J::from(s))
}

/// 工作流命令（`::error::`）的消息转义
fn annot(v: &J) -> String {
    let s = if v.is_nullish() {
        String::new()
    } else {
        v.js_string()
    };
    s.replace('%', "%25")
        .replace('\r', "%0D")
        .replace('\n', "%0A")
}

fn annot_str(s: &str) -> String {
    annot(&J::from(s))
}

pub struct Summary {
    pub md: String,
    pub annotations: Vec<String>,
    pub failed: usize,
}

/// 纯函数：`results` 为 None 时按「套件没跑完」报（`load_error` 是原因）。
pub fn summarize(
    results: Option<&[J]>,
    summary_label: &str,
    load_error: &str,
    run_outcome: &str,
) -> Summary {
    let mut lines: Vec<String> = vec![
        "## Cascade smoke（必过作业，进 release ci-gate）".to_owned(),
        String::new(),
    ];
    let mut annotations = Vec::new();
    let outcome = if run_outcome.is_empty() {
        "未知"
    } else {
        run_outcome
    };
    let Some(results) = results else {
        lines.push(format!(
            "**FAIL**：没读到 `{summary_label}`（{}）——套件没跑完，见「Run cascade smoke」步骤日志（该步结论：{outcome}）。",
            cell_str(load_error)
        ));
        annotations.push(format!(
            "::error title=cascade-smoke::套件没跑完，没读到 summary.json（{}）",
            annot_str(load_error)
        ));
        return Summary {
            md: format!("{}\n", lines.join("\n")),
            annotations,
            failed: 1,
        };
    };
    let bad: Vec<&J> = results
        .iter()
        .filter(|r| !r.get("pass").truthy() && !r.get("skip").truthy())
        .collect();
    let skipped: Vec<&J> = results.iter().filter(|r| r.get("skip").truthy()).collect();
    let ran = results.len() - skipped.len();
    let main = results.iter().map(|r| r.get("main")).find(|m| m.truthy());
    let skip_reason = |r: &J| {
        let reason = r.at(&["detail", "reason"]);
        if reason.truthy() {
            reason.js_string()
        } else {
            "未写原因".to_owned()
        }
    };
    lines.push(format!(
        "主窗：{}{}",
        main.map_or_else(|| "未知".to_owned(), cell),
        if skipped.is_empty() {
            String::new()
        } else {
            format!("；{} 条 SKIP（见表）", skipped.len())
        }
    ));
    lines.push(String::new());
    lines.push(if bad.is_empty() {
        format!("已跑的 {ran} 条全部 PASS")
    } else {
        format!(
            "**{} / {ran} 条 FAIL**（「Run cascade smoke」步骤结论：{outcome}）",
            bad.len()
        )
    });
    lines.push(String::new());
    if !skipped.is_empty() {
        lines.push(format!(
            "**{} 条 SKIP（没跑，不算失败；这几条本次没有真层叠覆盖）**：{}——原因见下方「SKIP」一节",
            skipped.len(),
            skipped.iter().map(|r| cell(r.get("id"))).collect::<Vec<_>>().join("、")
        ));
        lines.push(String::new());
    }
    lines.push("| 结果 | 条目 | 说明 |".to_owned());
    lines.push("| --- | --- | --- |".to_owned());
    for r in results {
        let mark = if r.get("pass").truthy() {
            "PASS"
        } else if r.get("skip").truthy() {
            "SKIP"
        } else {
            "**FAIL**"
        };
        let reason = r.at(&["detail", "reason"]);
        let why = if r.get("skip").truthy() && reason.truthy() {
            format!("（SKIP：{}）", reason.js_string())
        } else {
            String::new()
        };
        lines.push(format!(
            "| {mark} | {} | {}{} |",
            cell(r.get("id")),
            cell(r.get("title")),
            cell_str(&why)
        ));
    }
    if !skipped.is_empty() {
        lines.extend(
            [
                "",
                "### SKIP（本次没跑）",
                "",
                "| 条目 | 说明 | 原因 |",
                "| --- | --- | --- |",
            ]
            .map(str::to_owned),
        );
        for r in &skipped {
            lines.push(format!(
                "| {} | {} | {} |",
                cell(r.get("id")),
                cell(r.get("title")),
                cell_str(&skip_reason(r))
            ));
            annotations.push(format!(
                "::warning title=cascade-smoke SKIP {}::{}（SKIP：{}）",
                annot(r.get("id")),
                annot(r.get("title")),
                annot_str(&skip_reason(r))
            ));
        }
    }
    for r in &bad {
        let detail = r.get("detail");
        let detail = if detail.is_nullish() {
            &J::Null
        } else {
            detail
        };
        let json = detail
            .stringify_indent(1)
            .unwrap_or_else(|| "null".to_owned());
        lines.extend([
            String::new(),
            format!("### FAIL {}", cell(r.get("id"))),
            String::new(),
            format!("期望：{}", cell(r.get("expect"))),
            String::new(),
            "```json".to_owned(),
            js_slice_utf16(&json, 8000).to_owned(),
            "```".to_owned(),
        ]);
        annotations.push(format!(
            "::error title=cascade-smoke {}::{}（期望：{}）",
            annot(r.get("id")),
            annot(r.get("title")),
            annot(r.get("expect"))
        ));
    }
    Summary {
        md: format!("{}\n", lines.join("\n")),
        annotations,
        failed: bad.len(),
    }
}

/// 读 `summary.json` 并汇总：打印注解，Markdown 追加到 `$GITHUB_STEP_SUMMARY`（没有时打印到 stdout）；返回退出码。
pub fn cli(summary_file: &std::path::Path) -> i32 {
    let loaded = std::fs::read_to_string(summary_file)
        .map_err(|e| e.to_string())
        .and_then(|text| J::parse(&text).map_err(|e| e.to_string()))
        .and_then(|v| match v {
            J::Arr(items) if !items.is_empty() => Ok(items),
            _ => Err("summary.json 为空或不是数组".to_owned()),
        });
    let run_outcome = std::env::var("SMOKE_OUTCOME").unwrap_or_default();
    let (results, load_error) = match &loaded {
        Ok(items) => (Some(items.as_slice()), String::new()),
        Err(e) => (None, e.clone()),
    };
    let s = summarize(
        results,
        &summary_file.display().to_string(),
        &load_error,
        &run_outcome,
    );
    for line in &s.annotations {
        println!("{line}");
    }
    match std::env::var_os("GITHUB_STEP_SUMMARY") {
        Some(path) if !path.is_empty() => {
            use std::io::Write as _;
            let appended = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&path)
                .and_then(|mut f| f.write_all(s.md.as_bytes()));
            if let Err(e) = appended {
                eprintln!("[cascade-smoke] 写 GITHUB_STEP_SUMMARY 失败：{e}");
                return 1;
            }
        }
        _ => print!("{}", s.md),
    }
    i32::from(s.failed > 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jobj;

    #[test]
    fn missing_summary_is_one_failure() {
        let s = summarize(None, "out/summary.json", "ENOENT", "failure");
        assert_eq!(s.failed, 1);
        assert!(s
            .md
            .contains("**FAIL**：没读到 `out/summary.json`（ENOENT）"));
        assert_eq!(
            s.annotations,
            vec!["::error title=cascade-smoke::套件没跑完，没读到 summary.json（ENOENT）"]
        );
    }

    #[test]
    fn skips_warn_and_list_separately_fail_errors() {
        let results = vec![
            jobj! { "id" => "A", "title" => "a|b", "main" => "wasm", "pass" => true, "detail" => J::Arr(vec![]), "expect" => "x" },
            jobj! {
                "id" => "B", "title" => "b", "main" => "wasm", "pass" => false, "skip" => true,
                "detail" => jobj! { "reason" => "no schema" }, "expect" => "（未跑）",
            },
            jobj! { "id" => "C", "title" => "c\nd", "main" => "wasm", "pass" => false, "detail" => jobj! { "n" => 1 }, "expect" => "50%" },
        ];
        let s = summarize(Some(&results), "summary.json", "", "success");
        assert_eq!(s.failed, 1);
        assert!(s.md.contains("主窗：wasm；1 条 SKIP（见表）"));
        assert!(s
            .md
            .contains("**1 / 2 条 FAIL**（「Run cascade smoke」步骤结论：success）"));
        assert!(s.md.contains("| PASS | A | a\\|b |"));
        assert!(s.md.contains("| SKIP | B | b（SKIP：no schema） |"));
        assert!(s.md.contains("| **FAIL** | C | c d |"));
        assert!(s.md.contains("```json\n{\n \"n\": 1\n}\n```"));
        assert_eq!(
            s.annotations,
            vec![
                "::warning title=cascade-smoke SKIP B::b（SKIP：no schema）".to_owned(),
                "::error title=cascade-smoke C::c%0Ad（期望：50%25）".to_owned(),
            ]
        );
    }
}
