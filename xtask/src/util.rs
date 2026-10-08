//! xtask 共用工具：仓库根定位、读文件、目录列举、子进程，以及「与 JS 版逐项一致」要用到的几个
//! JS 语义小件（空白字符集、`String.prototype.trim`、默认 `sort` 的 UTF-16 序、`Object.keys` 键序、
//! `Number.prototype.toFixed` / `String(number)`）。
//!
//! 移植约定：各任务的报错文本、输出顺序与退出码照抄对应的 `scripts/*.mjs`；凡是 JS 与 Rust 语义
//! 不同的地方（正则的 `\s` / `\d` / `.`、键序、数字格式）都经这里的函数取 JS 口径。

use std::cmp::Ordering;
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};

use regex::Regex;
use serde_json::{Map, Value};

/// 仓库根（JS 版的 `fileURLToPath(new URL('..', import.meta.url))`），**运行期**定位（r13-xtask ①）。
///
/// 此前用编译期的 `env!("CARGO_MANIFEST_DIR")`：二进制里写死了编译它的那份检出的路径——同一个
/// target 目录给多个 worktree 共用、或把构建出的二进制拿到另一份检出里对跑时，审计 / 扫描的是
/// 编译时那份仓库，而不是当前这份。现在依次从
///   1. 运行期环境变量 `CARGO_MANIFEST_DIR`（`cargo xtask` 即 `cargo run -p xtask`、`cargo test` 运行时由 cargo 设置）；
///   2. 当前工作目录（直接执行构建出的二进制时，如 `scripts/xtask-parity.sh`）
///
/// 出发向上找，第一个同时含 `Cargo.toml` 与 `xtask/Cargo.toml` 的目录即仓库根；都找不到报错。
pub fn repo_root() -> crate::Result<PathBuf> {
    let mut starts = Vec::new();
    if let Some(dir) = std::env::var_os("CARGO_MANIFEST_DIR").filter(|v| !v.is_empty()) {
        starts.push(PathBuf::from(dir));
    }
    starts.push(std::env::current_dir()?);
    find_repo_root(&starts).ok_or_else(|| {
        let tried: Vec<String> = starts.iter().map(|p| p.display().to_string()).collect();
        format!(
            "找不到仓库根：从 {} 向上都没有同时含 Cargo.toml 与 xtask/Cargo.toml 的目录（请在仓库里运行）",
            tried.join("、")
        )
        .into()
    })
}

/// 仓库根的判据：工作区 `Cargo.toml` 与 `xtask/Cargo.toml` 同在。
fn is_repo_root(dir: &Path) -> bool {
    dir.join("Cargo.toml").is_file() && dir.join("xtask").join("Cargo.toml").is_file()
}

/// 按 `starts` 的顺序，各自向上（含自身）找第一个满足 [`is_repo_root`] 的目录。
fn find_repo_root(starts: &[PathBuf]) -> Option<PathBuf> {
    starts.iter().find_map(|start| {
        start
            .ancestors()
            .find(|dir| is_repo_root(dir))
            .map(Path::to_path_buf)
    })
}

/// 读文本文件；非法 UTF-8 按 U+FFFD 替换（与 Node `readFileSync(…, 'utf8')` 同口径，BOM 原样保留）。
pub fn read_text(path: &Path) -> crate::Result<String> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(String::from_utf8_lossy(&bytes).into_owned()),
        Err(err) => Err(format!("{}：{err}", path.display()).into()),
    }
}

/// `path` 相对 `root` 的路径，分隔符统一成 `/`（JS 版 `path.relative(root, p).replaceAll('\\', '/')`）。
pub fn rel_slash(root: &Path, path: &Path) -> String {
    let rel = path.strip_prefix(root).unwrap_or(path);
    rel.to_string_lossy().replace('\\', "/")
}

/// 目录下的条目名，按字节序排序（Node 在 POSIX 上的 `readdirSync` 经 libuv `scandir` 按 `strcmp` 排序）。
pub fn sorted_dir_names(dir: &Path) -> crate::Result<Vec<String>> {
    let mut names = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        names.push(entry?.file_name().to_string_lossy().into_owned());
    }
    names.sort();
    Ok(names)
}

/// Node `path.resolve(p)`：相对当前工作目录拼成绝对路径，再按字面消去 `.` / `..` 与尾部分隔符
/// （不解析符号链接）。
pub fn resolve_path(p: &str) -> crate::Result<PathBuf> {
    let joined = std::env::current_dir()?.join(p);
    let mut out = PathBuf::new();
    for comp in joined.components() {
        match comp {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    Ok(out)
}

/// 子进程失败：`message` 与 Node `execFileSync` 抛出的 `err.message` 同形（`Command failed: <命令行>`
/// 加换行与 stderr；启动失败是 `spawnSync <程序> ENOENT`），`stderr` 是子进程的标准错误全文。
#[derive(Debug)]
pub struct CmdError {
    pub message: String,
    pub stderr: String,
}

impl std::fmt::Display for CmdError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for CmdError {}

impl CmdError {
    fn plain(message: String) -> Self {
        CmdError {
            message,
            stderr: String::new(),
        }
    }

    /// JS 版 `(err.stderr || err.message).toString().trim()`：有 stderr 取 stderr，否则取消息。
    pub fn stderr_or_message(&self) -> &str {
        let text = if self.stderr.is_empty() {
            &self.message
        } else {
            &self.stderr
        };
        js_trim(text)
    }
}

/// 子进程起不来时的 Node 口径文本（`spawnSync <程序> ENOENT` / `EACCES`；其余照操作系统描述）。
pub fn spawn_message(program: &str, err: &std::io::Error) -> String {
    let code = match err.kind() {
        std::io::ErrorKind::NotFound => "ENOENT".to_string(),
        std::io::ErrorKind::PermissionDenied => "EACCES".to_string(),
        _ => err.to_string(),
    };
    format!("spawnSync {program} {code}")
}

/// 在 `cwd` 里跑 `program args…`，收集标准输出（非法 UTF-8 按 U+FFFD 替换）。
///
/// `input` 为 `None` 时标准输入接空设备，否则把它写进标准输入；`env_remove` 里的环境变量不传给子进程。
/// 退出码非 0 返回 [`CmdError`]（stderr 不打到终端，与 JS 版 `stdio: [.., 'pipe', 'pipe']` 一致）。
pub fn run_capture(
    program: &str,
    args: &[&str],
    cwd: &Path,
    input: Option<&str>,
    env_remove: &[&str],
) -> Result<String, CmdError> {
    let mut cmd = Command::new(program);
    cmd.args(args)
        .current_dir(cwd)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    cmd.stdin(if input.is_some() {
        Stdio::piped()
    } else {
        Stdio::null()
    });
    for key in env_remove {
        cmd.env_remove(key);
    }
    let mut child = cmd
        .spawn()
        .map_err(|err| CmdError::plain(spawn_message(program, &err)))?;
    if let (Some(text), Some(mut pipe)) = (input, child.stdin.take()) {
        pipe.write_all(text.as_bytes())
            .map_err(|err| CmdError::plain(err.to_string()))?;
    }
    let out = child
        .wait_with_output()
        .map_err(|err| CmdError::plain(err.to_string()))?;
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    if !out.status.success() {
        let line = std::iter::once(program)
            .chain(args.iter().copied())
            .collect::<Vec<_>>()
            .join(" ");
        let mut message = format!("Command failed: {line}");
        if !stderr.is_empty() {
            message.push('\n');
            message.push_str(&stderr);
        }
        return Err(CmdError { message, stderr });
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

// ── JS 语义小件 ──────────────────────────────────────────────────────────────────

/// JS 正则 `\s` 与 `String.prototype.trim` 认的空白（WhiteSpace + LineTerminator）。
/// 与 Rust `char::is_whitespace` 的差别：JS 认 U+FEFF、不认 U+0085。
pub fn is_js_space(c: char) -> bool {
    ('\u{2000}'..='\u{200A}').contains(&c)
        || matches!(
            c,
            '\t' | '\n'
                | '\u{0B}'
                | '\u{0C}'
                | '\r'
                | ' '
                | '\u{A0}'
                | '\u{1680}'
                | '\u{2028}'
                | '\u{2029}'
                | '\u{202F}'
                | '\u{205F}'
                | '\u{3000}'
                | '\u{FEFF}'
        )
}

/// JS 的行终止符（正则 `.` 不匹配的字符）。
pub fn is_js_line_terminator(c: char) -> bool {
    matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}')
}

/// `String.prototype.trim`。
pub fn js_trim(s: &str) -> &str {
    s.trim_matches(is_js_space)
}

/// 正则片段：JS 的 `\s`。
const JS_WS: &str = r"[\t\n\x{0B}\x{0C}\r \x{A0}\x{1680}\x{2000}-\x{200A}\x{2028}\x{2029}\x{202F}\x{205F}\x{3000}\x{FEFF}]";
/// 正则片段：JS 的 `\S`。
const JS_NOT_WS: &str = r"[^\t\n\x{0B}\x{0C}\r \x{A0}\x{1680}\x{2000}-\x{200A}\x{2028}\x{2029}\x{202F}\x{205F}\x{3000}\x{FEFF}]";
/// 正则片段：JS（不带 `s` 标志）的 `.`。
pub const JS_DOT: &str = r"[^\n\r\x{2028}\x{2029}]";

/// 按 JS 口径编译固定正则：模式里的 `<ws>` / `<nws>` / `<dot>` 分别换成 JS 的 `\s` / `\S` / `.`；
/// `\d`、`\w`、`\b` 在调用处直接写 `[0-9]`、`[A-Za-z0-9_]`、`(?-u:\b)`（Rust 默认是 Unicode 口径）。
/// 只用于源码里写死的模式（模式写错在首次使用时 panic，消息带模式原文）。
pub fn js_re(pattern: &str) -> Regex {
    let expanded = pattern
        .replace("<nws>", JS_NOT_WS)
        .replace("<ws>", JS_WS)
        .replace("<dot>", JS_DOT);
    Regex::new(&expanded).unwrap_or_else(|err| panic!("xtask 内置正则无效 {pattern}：{err}"))
}

/// `text.split(/\r?\n/)`。
pub fn split_crlf_lines(text: &str) -> Vec<&str> {
    text.split('\n')
        .map(|line| line.strip_suffix('\r').unwrap_or(line))
        .collect()
}

/// JS 默认 `Array.prototype.sort` 的比较：按 UTF-16 码元逐个比。
pub fn cmp_utf16(a: &str, b: &str) -> Ordering {
    a.encode_utf16().cmp(b.encode_utf16())
}

/// 规范数组下标形式的键（`0`、`[1-9][0-9]*` 且 ≤ 2^32 − 2）→ 数值。
fn array_index(key: &str) -> Option<u32> {
    if key == "0" {
        return Some(0);
    }
    let bytes = key.as_bytes();
    let first = *bytes.first()?;
    if !(b'1'..=b'9').contains(&first) || !bytes.iter().all(u8::is_ascii_digit) {
        return None;
    }
    let n: u64 = key.parse().ok()?;
    if n <= 4_294_967_294 {
        u32::try_from(n).ok()
    } else {
        None
    }
}

/// `Object.keys(JSON.parse(…))` 的键序：数组下标形式的键按数值升序在前，其余按出现顺序。
pub fn js_object_keys(map: &Map<String, Value>) -> Vec<&str> {
    let mut indexed: Vec<(u32, &str)> = Vec::new();
    let mut named: Vec<&str> = Vec::new();
    for key in map.keys() {
        match array_index(key) {
            Some(n) => indexed.push((n, key.as_str())),
            None => named.push(key.as_str()),
        }
    }
    indexed.sort_by_key(|(n, _)| *n);
    indexed.into_iter().map(|(_, k)| k).chain(named).collect()
}

fn is_zero(x: f64) -> bool {
    matches!(x.classify(), std::num::FpCategory::Zero)
}

/// `String(x)`（Number → 字符串）：1e-6 ≤ |x| < 1e21 用定点、其余用指数（`1e+21`、`1.5e-7`）。
pub fn js_number_string(x: f64) -> String {
    if x.is_nan() {
        return "NaN".to_string();
    }
    if x.is_infinite() {
        return if x > 0.0 { "Infinity" } else { "-Infinity" }.to_string();
    }
    if is_zero(x) {
        return "0".to_string();
    }
    if (1e-6..1e21).contains(&x.abs()) {
        return format!("{x}");
    }
    let s = format!("{x:e}");
    match s.split_once('e') {
        Some((mantissa, exp)) if !exp.starts_with('-') => format!("{mantissa}e+{exp}"),
        _ => s,
    }
}

/// `String(v)`（JSON 值 → 字符串）：数组按 `,` 连接（null 元素为空串），对象为 `[object Object]`。
pub fn js_value_string(v: &Value) -> String {
    match v {
        Value::Null => "null".to_string(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => js_number_string(n.as_f64().unwrap_or(f64::NAN)),
        Value::String(s) => s.clone(),
        Value::Array(items) => items
            .iter()
            .map(|item| match item {
                Value::Null => String::new(),
                other => js_value_string(other),
            })
            .collect::<Vec<_>>()
            .join(","),
        Value::Object(_) => "[object Object]".to_string(),
    }
}

/// `Number.prototype.toFixed(digits)`：按精确十进制展开四舍五入（正好一半时进位，与 Rust
/// 格式化的「一半取偶」不同）；|x| ≥ 1e21 退回 `String(x)`。
pub fn js_to_fixed(x: f64, digits: usize) -> String {
    if !x.is_finite() || x.abs() >= 1e21 {
        return js_number_string(x);
    }
    let sign = if x < 0.0 { "-" } else { "" };
    // f64 的十进制展开最多 1074 位小数：取 1100 位即为精确值（其后全是 0）
    let exact = format!("{:.1100}", x.abs());
    let (int_part, frac) = exact.split_once('.').unwrap_or((exact.as_str(), ""));
    let keep = &frac[..digits.min(frac.len())];
    let round_up = frac.as_bytes().get(digits).is_some_and(|&b| b >= b'5');
    let mut all: Vec<u8> = int_part
        .bytes()
        .chain(keep.bytes())
        .map(|b| b - b'0')
        .collect();
    if round_up {
        let mut k = all.len();
        loop {
            if k == 0 {
                all.insert(0, 1);
                break;
            }
            k -= 1;
            if all[k] == 9 {
                all[k] = 0;
            } else {
                all[k] += 1;
                break;
            }
        }
    }
    let int_len = all.len() - keep.len();
    let text: String = all.iter().map(|d| char::from(b'0' + d)).collect();
    if keep.is_empty() {
        format!("{sign}{text}")
    } else {
        format!("{sign}{}.{}", &text[..int_len], &text[int_len..])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn to_fixed_rounds_half_up_like_js() {
        assert_eq!(js_to_fixed(1.25, 1), "1.3");
        assert_eq!(js_to_fixed(0.05, 1), "0.1");
        assert_eq!(js_to_fixed(2.0, 1), "2.0");
        assert_eq!(js_to_fixed(9.96, 1), "10.0");
        assert_eq!(js_to_fixed(-0.04, 1), "-0.0");
        assert_eq!(js_to_fixed(-0.0, 1), "0.0");
        assert_eq!(js_to_fixed(40.0, 1), "40.0");
        assert_eq!(js_to_fixed(12.345, 0), "12");
    }

    #[test]
    fn number_string_matches_js() {
        assert_eq!(js_number_string(256.0), "256");
        assert_eq!(js_number_string(1e21), "1e+21");
        assert_eq!(js_number_string(0.5), "0.5");
        assert_eq!(js_number_string(1e-7), "1e-7");
    }

    #[test]
    fn object_keys_hoist_array_indices() {
        let v: Value = serde_json::from_str(r#"{"b":1,"2":2,"a":3,"1":4,"01":5}"#).unwrap();
        let keys = js_object_keys(v.as_object().unwrap());
        assert_eq!(keys, ["1", "2", "b", "a", "01"]);
    }

    /// r13-xtask ①：仓库根按运行期起点向上找，不依赖编译期路径。
    #[test]
    fn repo_root_is_found_upward_at_runtime() {
        // 编译期路径只在测试里拿来造起点，被测的 find_repo_root 不碰它
        let compiled = Path::new(env!("CARGO_MANIFEST_DIR"));
        let repo = compiled.parent().unwrap().to_path_buf();
        assert!(is_repo_root(&repo), "{}", repo.display());
        assert!(!is_repo_root(compiled), "xtask/ 自己不是仓库根");
        let deep = repo.join("crates").join("hm-core").join("src");
        assert_eq!(
            find_repo_root(std::slice::from_ref(&deep)),
            Some(repo.clone())
        );
        assert_eq!(
            find_repo_root(&[compiled.to_path_buf()]),
            Some(repo.clone())
        );
        // 第一个起点找不到时退到下一个；都找不到给 None
        let nowhere = PathBuf::from("/");
        assert_eq!(find_repo_root(&[nowhere.clone(), deep]), Some(repo));
        assert_eq!(find_repo_root(&[nowhere]), None);
        // 运行期入口：cargo test 时 CARGO_MANIFEST_DIR / 当前目录都在本仓库里
        let found = repo_root().unwrap();
        assert!(found
            .join("scripts")
            .join("golden-diff-check.mjs")
            .is_file());
    }

    #[test]
    fn js_space_and_trim() {
        assert_eq!(js_trim("\u{FEFF} a \u{3000}"), "a");
        assert!(!is_js_space('\u{85}'));
        assert!(js_re(r"^a<ws>+b$").is_match("a\u{FEFF}b"));
        assert!(!js_re(r"^a<dot>b$").is_match("a\rb"));
    }
}
