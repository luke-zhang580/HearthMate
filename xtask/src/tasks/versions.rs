//! 版本号一致（EN-11）。`scripts/check-versions.mjs` 的移植，r15-xtask-finish 起改成去 npm 的口径：
//!
//! - **真源只有 Cargo 工作区**（根 `Cargo.toml` 的 `[workspace.package] version`），不再读 `package.json`；
//! - `crates/hm-app/tauri.conf.json` 的 `version`（安装包文件名 / 安装器显示的版本）必须与真源相等；
//! - Cargo.lock 里工作区成员（`hm-*`、无 `source`）的版本必须与真源相等（lock 没重算时提前给出可读原因）；
//! - 真源本身要是 MSI（WiX）收的形状（x.y.z 或 x.y.z-N，E1-03）；
//! - 发版时 tag（去掉 `refs/tags/`、`v` 前缀）也必须等于真源。
//!
//! 去 npm 之前（`package.json` 还在）保留对拍：它的 `version` 也必须等于真源，成功时的输出行与 JS 版
//! 同形（`package.json / Cargo 工作区 / tauri.conf`），`scripts/xtask-parity.sh` 的三条用例照常可比。
//! `package.json` 删掉之后这一项自动跳过，输出行里也不再列它。
//!
//! 用法：
//!   cargo xtask versions              # 一致性
//!   cargo xtask versions --tag v0.9.0 # 发版：tag 也必须相等
//!
//! 退出码：0 = 一致；1 = 有不一致（逐条打印）。JSON 里的 version 不是字符串时按 JS 的 `String(…)` /
//! `!==` 口径处理（与 JS 版同）。

use std::path::Path;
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

const TAURI_CONF: &str = "crates/hm-app/tauri.conf.json";
const CARGO_SRC: &str = "Cargo.toml [workspace.package]";

/// 版本源的文本；verify-production-build 也用。`package_json` 为 `None` = 仓库里已经没有 package.json
/// （去 npm 之后），对拍项跳过。
pub(crate) struct Sources {
    package_json: Option<String>,
    cargo_toml: String,
    cargo_lock: String,
    tauri_conf: String,
}

fn read_sources() -> crate::Result<Sources> {
    read_sources_in(&util::repo_root()?)
}

/// 从 `root` 读版本源（verify-production-build 传它的仓库根）。`package.json` 不在不算错。
pub(crate) fn read_sources_in(root: &Path) -> crate::Result<Sources> {
    let pkg = root.join("package.json");
    Ok(Sources {
        package_json: if pkg.is_file() {
            Some(util::read_text(&pkg)?)
        } else {
            None
        },
        cargo_toml: util::read_text(&root.join("Cargo.toml"))?,
        cargo_lock: util::read_text(&root.join("Cargo.lock"))?,
        tauri_conf: util::read_text(&root.join(TAURI_CONF))?,
    })
}

fn tag_problem(tag: &str, cargo: Option<&str>) -> Option<String> {
    let tag_version = tag.strip_prefix("refs/tags/").unwrap_or(tag);
    let tag_version = tag_version.strip_prefix('v').unwrap_or(tag_version);
    if !TAG_RE.is_match(tag_version) {
        return Some(format!("tag {tag} 不是 v<semver>"));
    }
    if let Some(msi) = msi_version_problem(tag_version) {
        return Some(format!("tag {tag}：{msi}"));
    }
    match cargo {
        Some(c) if c != tag_version => Some(format!("tag {tag} ≠ {CARGO_SRC} {c}")),
        _ => None,
    }
}

/// 去 npm 之前的对拍：package.json 的 version 必须等于真源。
fn package_json_problem(text: &str, cargo: Option<&str>) -> crate::Result<Option<String>> {
    let pkg = json_version(text, "package.json")?;
    let Some(p) = pkg.as_ref().filter(|p| js_truthy(Some(*p))) else {
        return Ok(Some(
            "package.json 没有 version（去 npm 之前它仍须与 Cargo 工作区同步）".to_string(),
        ));
    };
    Ok(cargo
        .filter(|c| js_not_strict_eq(p, &Value::String((*c).to_string())))
        .map(|c| {
            format!(
                "package.json {} ≠ {CARGO_SRC} {c}",
                util::js_value_string(p)
            )
        }))
}

/// 给定各文件文本（与可选 tag），返回不一致清单（空 = 一致）。
pub(crate) fn version_mismatches(src: &Sources, tag: Option<&str>) -> crate::Result<Vec<String>> {
    let mut problems = Vec::new();
    let cargo = cargo_workspace_version(&src.cargo_toml);
    let tauri = json_version(&src.tauri_conf, TAURI_CONF)?;
    let tauri_ok = js_truthy(tauri.as_ref());
    if cargo.is_none() {
        problems.push("Cargo.toml 的 [workspace.package] 没有 version".to_string());
    }
    if !tauri_ok {
        problems.push(format!("{TAURI_CONF} 没有 version"));
    }
    if let (Some(c), Some(t), true) = (&cargo, &tauri, tauri_ok) {
        if js_not_strict_eq(t, &Value::String(c.clone())) {
            problems.push(format!(
                "{TAURI_CONF} {} ≠ {CARGO_SRC} {c}",
                util::js_value_string(t)
            ));
        }
    }
    if let Some(c) = &cargo {
        if let Some(msi) = msi_version_problem(c) {
            problems.push(format!("{CARGO_SRC} {c}：{msi}"));
        }
    }
    if let Some(text) = &src.package_json {
        problems.extend(package_json_problem(text, cargo.as_deref())?);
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
        problems.extend(tag_problem(t, cargo.as_deref()));
    }
    Ok(problems)
}

/// 一致时的输出行。package.json 还在时与 JS 版同形（对拍用例逐字比较）。
fn ok_line(src: &Sources, tag: Option<&str>) -> String {
    let version = cargo_workspace_version(&src.cargo_toml).unwrap_or_default();
    let listed = if src.package_json.is_some() {
        "package.json / Cargo 工作区 / tauri.conf"
    } else {
        "Cargo 工作区 / tauri.conf"
    };
    let tag_part = tag.map(|t| format!(" / tag {t}")).unwrap_or_default();
    format!("[check-versions] 一致：{version}（{listed}{tag_part}）")
}

pub fn run(args: &[String]) -> crate::Result<ExitCode> {
    let tag_at = args.iter().position(|a| a == "--tag");
    let tag = tag_at.and_then(|i| args.get(i + 1)).map(String::as_str);
    if tag_at.is_some() && tag.is_none_or(str::is_empty) {
        eprintln!("[check-versions] --tag 缺参数");
        return Ok(ExitCode::FAILURE);
    }
    let sources = read_sources()?;
    let problems = version_mismatches(&sources, tag)?;
    if !problems.is_empty() {
        for p in &problems {
            eprintln!("[check-versions] {p}");
        }
        return Ok(ExitCode::FAILURE);
    }
    println!("{}", ok_line(&sources, tag));
    Ok(ExitCode::SUCCESS)
}

#[cfg(test)]
mod tests {
    use super::*;

    const CARGO_TOML: &str = "[workspace]\nmembers = [\"crates/*\"]\n\n[workspace.package]\nversion = \"1.2.3\"\nedition = \"2021\"\n\n[workspace.dependencies]\nserde = { version = \"1\" }";
    const CARGO_LOCK: &str = "version = 4\n\n[[package]]\nname = \"hm-app\"\nversion = \"1.2.3\"\n\n[[package]]\nname = \"hm-core\"\nversion = \"1.2.3\"\n\n[[package]]\nname = \"hm-thirdparty-lookalike\"\nversion = \"9.9.9\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n";

    fn fixture(version: &str) -> Sources {
        Sources {
            package_json: Some(format!("{{\"version\":\"{version}\"}}")),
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
        // 真源改了、其余没跟：tauri.conf、package.json、lock 两个成员各一条
        let cargo = Sources {
            cargo_toml: CARGO_TOML.replace("1.2.3", "1.3.0"),
            ..fixture("1.2.3")
        };
        assert_eq!(version_mismatches(&cargo, None).unwrap().len(), 4);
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

    /// r15-xtask-finish：去 npm 之后（没有 package.json）只比 Cargo 真源、tauri.conf、lock 与 tag；
    /// package.json 还在时它也必须等于真源，成功行与 JS 版同形。
    #[test]
    fn cargo_is_the_only_source_once_package_json_is_gone() {
        let no_pkg = Sources {
            package_json: None,
            ..fixture("1.2.3")
        };
        assert!(version_mismatches(&no_pkg, None).unwrap().is_empty());
        assert!(version_mismatches(&no_pkg, Some("v1.2.3"))
            .unwrap()
            .is_empty());
        assert_eq!(
            version_mismatches(&no_pkg, Some("v1.2.4")).unwrap(),
            ["tag v1.2.4 ≠ Cargo.toml [workspace.package] 1.2.3"]
        );
        assert_eq!(
            ok_line(&no_pkg, Some("v1.2.3")),
            "[check-versions] 一致：1.2.3（Cargo 工作区 / tauri.conf / tag v1.2.3）"
        );
        assert_eq!(
            ok_line(&fixture("1.2.3"), None),
            "[check-versions] 一致：1.2.3（package.json / Cargo 工作区 / tauri.conf）"
        );
        let tauri = Sources {
            tauri_conf: "{\"version\":\"1.2.4\"}".into(),
            ..no_pkg
        };
        assert_eq!(
            version_mismatches(&tauri, None).unwrap(),
            ["crates/hm-app/tauri.conf.json 1.2.4 ≠ Cargo.toml [workspace.package] 1.2.3"]
        );
        // 真源本身的 MSI 形状照查（不再借 package.json 查）
        let rc = Sources {
            package_json: None,
            ..fixture("1.0.0-rc.1")
        };
        assert!(version_mismatches(&rc, None).unwrap().iter().any(|p| p
            .starts_with("Cargo.toml [workspace.package] 1.0.0-rc.1")
            && p.contains("MSI")));
        // package.json 还在：落后或缺 version 都报
        let stale = Sources {
            package_json: Some("{\"version\":\"1.2.2\"}".into()),
            ..fixture("1.2.3")
        };
        assert_eq!(
            version_mismatches(&stale, None).unwrap(),
            ["package.json 1.2.2 ≠ Cargo.toml [workspace.package] 1.2.3"]
        );
        let missing = Sources {
            package_json: Some("{}".into()),
            ..fixture("1.2.3")
        };
        assert!(
            version_mismatches(&missing, None).unwrap()[0].starts_with("package.json 没有 version")
        );
    }

    /// 仓库实物：版本源一致（发版时 release.yml 的 `versions --tag` 再查一遍 tag）。
    #[test]
    fn repo_versions_are_consistent() {
        let src = read_sources().unwrap();
        assert_eq!(
            version_mismatches(&src, None).unwrap(),
            Vec::<String>::new()
        );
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
