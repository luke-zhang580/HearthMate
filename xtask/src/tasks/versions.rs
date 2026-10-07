//! `scripts/check-versions.mjs` 的移植：版本号三方一致（EN-11）——package.json == Cargo 工作区
//! （`[workspace.package] version`）== crates/hm-app/tauri.conf.json；发版时再加一条 tag == 三者。
//! 另锁 Cargo.lock 里工作区成员（`hm-*`、无 `source`）的版本，版本号本身还要是 MSI（WiX）收的形状
//! （x.y.z 或 x.y.z-N，E1-03）。理由见 JS 版头注释。
//!
//! 用法：
//!   cargo xtask versions              # 三方一致
//!   cargo xtask versions --tag v0.9.0 # 发版：tag 去掉前缀（refs/tags/、v）后也必须相等
//!
//! 退出码：0 = 一致；1 = 有不一致（逐条打印）。版本字段不是字符串时按 JS 的 `String(…)` / `!==` 口径处理。

use std::process::ExitCode;
use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value;

use crate::util;

static HEADER_RE: LazyLock<Regex> =
    LazyLock::new(|| util::js_re(r"^<ws>*\[([^\]]+)\]<ws>*(#<dot>*)?$"));
static VERSION_RE: LazyLock<Regex> =
    LazyLock::new(|| util::js_re(r#"^<ws>*version<ws>*=<ws>*"([^"]+)""#));
// `/^name = "…"/m` 一类：JS 多行模式的 `^` 在任一行终止符之后都成立
static LOCK_NAME_RE: LazyLock<Regex> =
    LazyLock::new(|| util::js_re(r#"(?:^|[\n\r\x{2028}\x{2029}])name = "([^"]+)""#));
static LOCK_VERSION_RE: LazyLock<Regex> =
    LazyLock::new(|| util::js_re(r#"(?:^|[\n\r\x{2028}\x{2029}])version = "([^"]+)""#));
static LOCK_SOURCE_RE: LazyLock<Regex> =
    LazyLock::new(|| util::js_re(r"(?:^|[\n\r\x{2028}\x{2029}])source = "));
static MSI_RE: LazyLock<Regex> = LazyLock::new(|| {
    util::js_re(r"^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(?:-(0|[1-9][0-9]*))?$")
});
static TAG_RE: LazyLock<Regex> =
    LazyLock::new(|| util::js_re(r"^[0-9]+\.[0-9]+\.[0-9]+([-+]<dot>+)?$"));

const MSI_SHAPE: &str = "MSI（WiX）只收 x.y.z 或 x.y.z-N（N 为不带前导零的纯数字），不收 rc / beta 等字母预发行与 +构建元数据";

/// Cargo.toml 的 `[workspace.package]` 段里的 `version = "x"`；读不到返回 None。
fn cargo_workspace_version(cargo_toml: &str) -> Option<String> {
    let mut in_section = false;
    for line in util::split_crlf_lines(cargo_toml) {
        if let Some(header) = HEADER_RE.captures(line).and_then(|c| c.get(1)) {
            in_section = util::js_trim(header.as_str()) == "workspace.package";
            continue;
        }
        if !in_section {
            continue;
        }
        if let Some(v) = VERSION_RE.captures(line).and_then(|c| c.get(1)) {
            return Some(v.as_str().to_string());
        }
    }
    None
}

fn first_group(re: &Regex, text: &str) -> Option<String> {
    re.captures(text)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().to_string())
}

/// Cargo.lock 里名字以 `hm-` 起头、没有 `source` 行的包（工作区成员）→ 版本，按出现顺序（同名后者覆盖值）。
fn cargo_lock_member_versions(cargo_lock: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    // Windows 检出可能是 CRLF（autocrlf），先归一再切块
    let normalized = cargo_lock.replace("\r\n", "\n");
    for block in normalized.split("\n[[package]]\n") {
        let (Some(name), Some(version)) = (
            first_group(&LOCK_NAME_RE, block),
            first_group(&LOCK_VERSION_RE, block),
        ) else {
            continue;
        };
        if !name.starts_with("hm-") || LOCK_SOURCE_RE.is_match(block) {
            continue;
        }
        match out.iter_mut().find(|(n, _)| *n == name) {
            Some(slot) => slot.1 = version,
            None => out.push((name, version)),
        }
    }
    out
}

/// MSI（WiX）收不收这个版本号（E1-03）：None = 可用；否则返回原因（含「MSI」字样）。
fn msi_version_problem(version: &str) -> Option<String> {
    let Some(c) = MSI_RE.captures(version) else {
        return Some(MSI_SHAPE.to_string());
    };
    let num = |i: usize| -> Option<f64> {
        c.get(i)
            .map(|m| m.as_str().parse::<f64>().unwrap_or(f64::NAN))
    };
    let (major, minor, patch) = (num(1)?, num(2)?, num(3)?);
    if major > 255.0 {
        return Some(format!(
            "MSI（WiX）要求主版本 ≤ 255，实为 {}",
            util::js_number_string(major)
        ));
    }
    if minor > 255.0 {
        return Some(format!(
            "MSI（WiX）要求次版本 ≤ 255，实为 {}",
            util::js_number_string(minor)
        ));
    }
    if patch > 65535.0 {
        return Some(format!(
            "MSI（WiX）要求修订号 ≤ 65535，实为 {}",
            util::js_number_string(patch)
        ));
    }
    match num(4) {
        Some(pre) if pre > 65535.0 => Some(format!(
            "MSI（WiX）要求预发行号 ≤ 65535，实为 {}",
            util::js_number_string(pre)
        )),
        _ => None,
    }
}

// ── JS 值语义（package.json / tauri.conf 的 version 字段可能不是字符串） ─────────────────

/// `JSON.parse(text).version`：None = undefined；根是 null 时 JS 抛 TypeError，这里同样报错。
fn json_version(text: &str, file: &str) -> crate::Result<Option<Value>> {
    let root: Value =
        serde_json::from_str(text).map_err(|err| format!("{file} 不是合法 JSON：{err}"))?;
    match root {
        Value::Null => {
            Err(format!("{file}：Cannot read properties of null (reading 'version')").into())
        }
        Value::Object(mut map) => Ok(map.remove("version")),
        _ => Ok(None),
    }
}

fn js_truthy(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().is_some_and(|x| !x.is_nan() && x.abs() > 0.0),
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Array(_) | Value::Object(_)) => true,
    }
}

/// `String(v)`。
fn js_string(v: &Value) -> String {
    match v {
        Value::Null => "null".to_string(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => util::js_number_string(n.as_f64().unwrap_or(f64::NAN)),
        Value::String(s) => s.clone(),
        Value::Array(items) => items
            .iter()
            .map(|item| match item {
                Value::Null => String::new(),
                other => js_string(other),
            })
            .collect::<Vec<_>>()
            .join(","),
        Value::Object(_) => "[object Object]".to_string(),
    }
}

/// `a !== b`（两份独立解析出来的值：对象 / 数组永远不全等）。
fn js_not_strict_eq(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Null, Value::Null) => false,
        (Value::Bool(x), Value::Bool(y)) => x != y,
        (Value::Number(x), Value::Number(y)) => match (x.as_f64(), y.as_f64()) {
            (Some(x), Some(y)) => x.partial_cmp(&y) != Some(std::cmp::Ordering::Equal),
            _ => true,
        },
        (Value::String(x), Value::String(y)) => x != y,
        _ => true,
    }
}

struct Sources {
    package_json: String,
    cargo_toml: String,
    cargo_lock: String,
    tauri_conf: String,
}

fn read_sources() -> crate::Result<Sources> {
    let root = util::repo_root();
    Ok(Sources {
        package_json: util::read_text(&root.join("package.json"))?,
        cargo_toml: util::read_text(&root.join("Cargo.toml"))?,
        cargo_lock: util::read_text(&root.join("Cargo.lock"))?,
        tauri_conf: util::read_text(&root.join("crates/hm-app/tauri.conf.json"))?,
    })
}

fn tag_problem(tag: &str, pkg: Option<&Value>) -> Option<String> {
    let tag_version = tag.strip_prefix("refs/tags/").unwrap_or(tag);
    let tag_version = tag_version.strip_prefix('v').unwrap_or(tag_version);
    if !TAG_RE.is_match(tag_version) {
        return Some(format!("tag {tag} 不是 v<semver>"));
    }
    if let Some(msi) = msi_version_problem(tag_version) {
        return Some(format!("tag {tag}：{msi}"));
    }
    match pkg {
        Some(p) if js_truthy(pkg) && js_not_strict_eq(&Value::String(tag_version.into()), p) => {
            Some(format!("tag {tag} ≠ package.json {}", js_string(p)))
        }
        _ => None,
    }
}

/// 给定各文件文本（与可选 tag），返回不一致清单（空 = 一致）。
fn version_mismatches(src: &Sources, tag: Option<&str>) -> crate::Result<Vec<String>> {
    let mut problems = Vec::new();
    let pkg = json_version(&src.package_json, "package.json")?;
    let cargo = cargo_workspace_version(&src.cargo_toml);
    let tauri = json_version(&src.tauri_conf, "crates/hm-app/tauri.conf.json")?;
    let pkg_ok = js_truthy(pkg.as_ref());
    let tauri_ok = js_truthy(tauri.as_ref());
    if !pkg_ok {
        problems.push("package.json 没有 version".to_string());
    }
    if cargo.is_none() {
        problems.push("Cargo.toml 的 [workspace.package] 没有 version".to_string());
    }
    if !tauri_ok {
        problems.push("crates/hm-app/tauri.conf.json 没有 version".to_string());
    }
    if let (Some(p), Some(c), true) = (&pkg, &cargo, pkg_ok) {
        if js_not_strict_eq(p, &Value::String(c.clone())) {
            problems.push(format!(
                "package.json {} ≠ Cargo.toml [workspace.package] {c}",
                js_string(p)
            ));
        }
    }
    if let (Some(p), Some(t), true) = (&pkg, &tauri, pkg_ok && tauri_ok) {
        if js_not_strict_eq(p, t) {
            problems.push(format!(
                "package.json {} ≠ crates/hm-app/tauri.conf.json {}",
                js_string(p),
                js_string(t)
            ));
        }
    }
    if let (Some(p), true) = (&pkg, pkg_ok) {
        if let Some(msi) = msi_version_problem(&js_string(p)) {
            problems.push(format!("package.json {}：{msi}", js_string(p)));
        }
    }
    let members = cargo_lock_member_versions(&src.cargo_lock);
    if members.is_empty() {
        problems.push("Cargo.lock 里找不到任何 hm-* 工作区成员".to_string());
    }
    if let Some(c) = &cargo {
        for (name, v) in &members {
            if v != c {
                problems.push(format!(
                    "Cargo.lock 的 {name} {v} ≠ 工作区 {c}（改版本后要重算 lock）"
                ));
            }
        }
    }
    if let Some(t) = tag {
        problems.extend(tag_problem(t, pkg.as_ref()));
    }
    Ok(problems)
}

pub fn run(args: &[String]) -> crate::Result<ExitCode> {
    let tag_at = args.iter().position(|a| a == "--tag");
    let tag = tag_at.and_then(|i| args.get(i + 1)).map(String::as_str);
    if tag_at.is_some() && tag.is_none_or(str::is_empty) {
        eprintln!("[check-versions] --tag 缺参数");
        return Ok(ExitCode::FAILURE);
    }
    let problems = version_mismatches(&read_sources()?, tag)?;
    if !problems.is_empty() {
        for p in &problems {
            eprintln!("[check-versions] {p}");
        }
        return Ok(ExitCode::FAILURE);
    }
    // JS 版重读一遍 package.json 取版本号来打印
    let version = json_version(&read_sources()?.package_json, "package.json")?
        .map(|v| js_string(&v))
        .unwrap_or_else(|| "undefined".to_string());
    let tag_part = tag.map(|t| format!(" / tag {t}")).unwrap_or_default();
    println!(
        "[check-versions] 一致：{version}（package.json / Cargo 工作区 / tauri.conf{tag_part}）"
    );
    Ok(ExitCode::SUCCESS)
}

#[cfg(test)]
mod tests {
    use super::*;

    const CARGO_TOML: &str = "[workspace]\nmembers = [\"crates/*\"]\n\n[workspace.package]\nversion = \"1.2.3\"\nedition = \"2021\"\n\n[workspace.dependencies]\nserde = { version = \"1\" }";
    const CARGO_LOCK: &str = "version = 4\n\n[[package]]\nname = \"hm-app\"\nversion = \"1.2.3\"\n\n[[package]]\nname = \"hm-core\"\nversion = \"1.2.3\"\n\n[[package]]\nname = \"hm-thirdparty-lookalike\"\nversion = \"9.9.9\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n";

    fn fixture(version: &str) -> Sources {
        Sources {
            package_json: format!("{{\"version\":\"{version}\"}}"),
            cargo_toml: CARGO_TOML.replace("1.2.3", version),
            cargo_lock: CARGO_LOCK.replace("\"1.2.3\"", &format!("\"{version}\"")),
            tauri_conf: format!("{{\"version\":\"{version}\"}}"),
        }
    }

    /// 平移 `src/test/releaseVersions.test.ts` 的纯函数断言。
    #[test]
    fn workspace_version_and_lock_members() {
        assert_eq!(
            cargo_workspace_version(CARGO_TOML).as_deref(),
            Some("1.2.3")
        );
        assert_eq!(
            cargo_workspace_version("[package]\nversion = \"0.1.0\"\n"),
            None
        );
        let names: Vec<String> = cargo_lock_member_versions(CARGO_LOCK)
            .into_iter()
            .map(|(n, _)| n)
            .collect();
        assert_eq!(names, ["hm-app", "hm-core"]);
    }

    #[test]
    fn mismatches_are_reported() {
        let ok = fixture("1.2.3");
        assert!(version_mismatches(&ok, None).unwrap().is_empty());
        assert!(version_mismatches(&ok, Some("v1.2.3")).unwrap().is_empty());
        assert!(version_mismatches(&ok, Some("refs/tags/v1.2.3"))
            .unwrap()
            .is_empty());
        let tauri = Sources {
            tauri_conf: "{\"version\":\"1.2.4\"}".into(),
            ..fixture("1.2.3")
        };
        let p = version_mismatches(&tauri, None).unwrap();
        assert_eq!(p.len(), 1);
        assert!(p[0].contains("tauri.conf.json 1.2.4"));
        let cargo = Sources {
            cargo_toml: CARGO_TOML.replace("1.2.3", "1.3.0"),
            ..fixture("1.2.3")
        };
        assert_eq!(version_mismatches(&cargo, None).unwrap().len(), 3);
        assert_eq!(version_mismatches(&ok, Some("v1.2.4")).unwrap().len(), 1);
        assert!(version_mismatches(&ok, Some("release-1")).unwrap()[0].contains("不是 v<semver>"));
        let no_tauri = Sources {
            tauri_conf: "{}".into(),
            ..fixture("1.2.3")
        };
        assert!(version_mismatches(&no_tauri, None)
            .unwrap()
            .join("\n")
            .contains("tauri.conf.json 没有 version"));
        let crlf = Sources {
            cargo_toml: CARGO_TOML.replace('\n', "\r\n"),
            cargo_lock: CARGO_LOCK.replace('\n', "\r\n"),
            ..fixture("1.2.3")
        };
        assert!(version_mismatches(&crlf, None).unwrap().is_empty());
    }

    #[test]
    fn msi_shape() {
        for ok in [
            "0.9.0",
            "1.2.3",
            "1.2.3-4",
            "0.0.0-0",
            "255.255.65535",
            "255.255.65535-65535",
        ] {
            assert_eq!(msi_version_problem(ok), None, "{ok}");
        }
        for bad in [
            "1.0.0-rc.1",
            "1.0.0-beta",
            "1.0.0-1.2",
            "1.2.3+4",
            "1.2.3-4+5",
            "01.2.3",
            "1.02.3",
            "1.2.03",
            "1.2.3-01",
            "256.0.0",
            "0.256.0",
            "0.0.65536",
            "1.2.3-65536",
            "1.2",
            "v1.2.3",
            "",
        ] {
            assert!(
                msi_version_problem(bad).is_some_and(|p| p.contains("MSI")),
                "{bad}"
            );
        }
        assert!(version_mismatches(&fixture("1.2.3-4"), Some("v1.2.3-4"))
            .unwrap()
            .is_empty());
        let rc = version_mismatches(&fixture("1.0.0-rc.1"), Some("v1.0.0-rc.1")).unwrap();
        assert!(rc
            .iter()
            .any(|p| p.starts_with("tag v1.0.0-rc.1") && p.contains("MSI")));
    }
}
