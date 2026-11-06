//! Node 的路径 / 文件 / 进程 / 哈希小工具（语义照 `node:path` / `node:fs` / `node:crypto`）。

use sha2::{Digest, Sha256};
use std::cmp::Ordering;
use std::io;
use std::path::{Component, Path, PathBuf, MAIN_SEPARATOR_STR};
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

/// 仓库根：运行期从 `CARGO_MANIFEST_DIR` 或当前目录向上找（同 [`crate::util::repo_root`]，r13-xtask ①）。
pub(crate) fn repo_root() -> crate::Result<PathBuf> {
    crate::util::repo_root()
}

/// JS 版 `arg(name)`：`process.argv[process.argv.indexOf(name) + 1]`
pub(crate) fn arg(args: &[String], name: &str) -> Option<String> {
    let i = args.iter().position(|a| a == name)?;
    args.get(i + 1).cloned()
}

/// `fs.readFileSync(path, 'utf8')`（坏字节换成 U+FFFD，与 Node 一致）
pub(crate) fn read_text(path: &Path) -> io::Result<String> {
    Ok(String::from_utf8_lossy(&std::fs::read(path)?).into_owned())
}

/// `path.normalize`（纯词法，不碰文件系统）
pub(crate) fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                let popped =
                    matches!(out.components().next_back(), Some(Component::Normal(_))) && out.pop();
                if !popped && !out.has_root() {
                    out.push("..");
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    if out.as_os_str().is_empty() {
        out.push(".");
    }
    out
}

/// `path.resolve(path)`
pub(crate) fn resolve(path: &Path) -> io::Result<PathBuf> {
    if path.is_absolute() {
        Ok(normalize(path))
    } else {
        Ok(normalize(&std::env::current_dir()?.join(path)))
    }
}

/// `path.relative(from, to)`
pub(crate) fn relative(from: &Path, to: &Path) -> io::Result<String> {
    let from = resolve(from)?;
    let to = resolve(to)?;
    let a: Vec<Component> = from.components().collect();
    let b: Vec<Component> = to.components().collect();
    let common = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    if common == 0 {
        return Ok(to.display().to_string());
    }
    let mut parts = vec!["..".to_string(); a.len() - common];
    for comp in &b[common..] {
        parts.push(comp.as_os_str().to_string_lossy().into_owned());
    }
    Ok(parts.join(MAIN_SEPARATOR_STR))
}

const SEPARATORS: &[char] = if cfg!(windows) { &['/', '\\'] } else { &['/'] };

/// `path.basename(path)`
pub(crate) fn basename(path: &str) -> String {
    let trimmed = path.trim_end_matches(SEPARATORS);
    match trimmed.rfind(SEPARATORS) {
        Some(i) => trimmed[i + 1..].to_string(),
        None => trimmed.to_string(),
    }
}

/// `fs.readdirSync(dir)`：libuv 在 Unix 上按 strcmp 排序，Windows 上保持文件系统顺序
pub(crate) fn readdir(dir: &Path) -> io::Result<Vec<String>> {
    let mut names = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        names.push(entry?.file_name().to_string_lossy().into_owned());
    }
    if cfg!(unix) {
        names.sort();
    }
    Ok(names)
}

/// JS 字符串比较（`<` / 默认 `sort()`）：按 UTF-16 码元
pub(crate) fn js_cmp(a: &str, b: &str) -> Ordering {
    a.encode_utf16().cmp(b.encode_utf16())
}

/// `new Date().toISOString().slice(0, 10)`（UTC 日期）
pub(crate) fn today_iso() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let days = i64::try_from(secs / 86_400).unwrap_or(0);
    let (y, m, d) = civil_from_days(days);
    format!("{y:04}-{m:02}-{d:02}")
}

/// 1970-01-01 起的天数 → 公历年月日（Howard Hinnant 的 civil_from_days）
// 不复用 hm-core 的同名换算：xtask 要保持轻依赖，不为二十行日期换算直接依赖 hm-core。
fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, d)
}

/// 联网取文本（JS 版用 fetch；这里调 curl，Windows 10 起系统自带）
pub(crate) fn fetch_text(url: &str) -> crate::Result<String> {
    let out = Command::new("curl")
        .args(["-sSfL", url])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("调用 curl 取 {url} 失败：{e}"))?;
    if !out.status.success() {
        return Err(format!(
            "curl 取 {url} 失败（{}）：{}",
            out.status,
            String::from_utf8_lossy(&out.stderr).trim()
        )
        .into());
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// `createHash('sha256').update(data).digest('hex')`（小写十六进制）
pub(crate) fn sha256_hex(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))
}

#[cfg(test)]
mod tests {
    use super::sha256_hex;

    #[test]
    fn sha256_hex_known_vectors() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
