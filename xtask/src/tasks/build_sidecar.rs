//! `build-sidecar` 的 Rust 移植（批 0 ④，x0-xtask-b；JS 版已随 de-npm 删除）。
//!
//! 构建内存侧车（`crates/hm-memory` 的 `HmReader`）并发布不可变产物：
//! `<outDir>/HmReader.<binaryHash 前 16 位>.exe` + `current.json`（字段 file / sourceHash / buildHash /
//! binaryHash，格式不变）。Linux / macOS 交叉编译 x86_64-pc-windows-gnu；Windows 优先 msvc、缺工具链回落
//! gnu。参数与 JS 版相同：`--out-dir <dir>`（或 `--out`，给 .exe 路径时取其目录；缺省 build/sidecar-dist）、
//! `--target <triple>`；环境变量 `HEARTHMATE_CARGO_JOBS` 限制并行度。源码指纹与构建配方指纹的算法
//! （含 `sidecar-rs-v1` 前缀）与 JS 版逐字节相同，已发布产物不会因换实现而判成过期。

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

use sha2::{Digest, Sha256};

use crate::jscompat::json::{self, js_str, obj, JsValue};
use crate::jscompat::jsre::js_trim;
use crate::jscompat::node;

fn fail(message: &str) -> ExitCode {
    eprintln!("[build-sidecar] {message}");
    ExitCode::from(1)
}

struct Args {
    out_dir: PathBuf,
    target: String,
}

/// 解析参数；出错时返回已打印好报错的退出码。
fn parse_args(argv: &[String]) -> Result<Args, ExitCode> {
    let mut out = Args {
        out_dir: Path::new("build").join("sidecar-dist"),
        target: String::new(),
    };
    let mut i = 0;
    while i < argv.len() {
        let arg = argv[i].as_str();
        match arg {
            "--out-dir" | "--out" => {
                i += 1;
                match argv.get(i).filter(|v| !v.is_empty()) {
                    Some(value) => out.out_dir = PathBuf::from(value),
                    None => return Err(fail(&format!("{arg} 需要一个目录参数"))),
                }
            }
            "--target" => {
                i += 1;
                match argv.get(i).filter(|v| !v.is_empty()) {
                    Some(value) => out.target = value.clone(),
                    None => return Err(fail("--target 需要一个 triple 参数")),
                }
            }
            other => return Err(fail(&format!("未知参数：{other}"))),
        }
        i += 1;
    }
    Ok(out)
}

/// 输出参数若是 .exe 路径，只取其目录。
fn resolve_out_dir(root: &Path, raw: &Path) -> PathBuf {
    let abs = if raw.is_absolute() {
        raw.to_path_buf()
    } else {
        node::normalize(&root.join(raw))
    };
    let is_exe = abs
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"));
    match abs.parent() {
        Some(parent) if is_exe => parent.to_path_buf(),
        _ => abs,
    }
}

/// `/^HmReader\.[a-f0-9]{16}\.exe$/`
fn is_artifact_name(name: &str) -> bool {
    name.strip_prefix("HmReader.")
        .and_then(|rest| rest.strip_suffix(".exe"))
        .is_some_and(|hex| {
            hex.len() == 16
                && hex
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        })
}

fn walk(dir: &Path, files: &mut Vec<PathBuf>) -> crate::Result<()> {
    let mut entries: Vec<(String, fs::DirEntry)> = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        entries.push((entry.file_name().to_string_lossy().into_owned(), entry));
    }
    entries.sort_by(|a, b| node::js_cmp(&a.0, &b.0));
    for (name, entry) in entries {
        let kind = entry.file_type()?;
        if kind.is_dir() {
            if name == "target" {
                continue;
            }
            walk(&entry.path(), files)?;
        } else if kind.is_file() {
            files.push(entry.path());
        }
    }
    Ok(())
}

/// 源码指纹：crate 的全部输入（Cargo.toml/lock、src/**、offsets/**）按路径排序后串联。
fn source_hash(crate_dir: &Path) -> crate::Result<String> {
    let mut files: Vec<PathBuf> = Vec::new();
    for rel in ["Cargo.toml", "Cargo.lock"] {
        let full = crate_dir.join(rel);
        if full.exists() {
            files.push(full);
        }
    }
    for rel in ["src", "offsets"] {
        let full = crate_dir.join(rel);
        if full.exists() {
            walk(&full, &mut files)?;
        }
    }
    // files.sort()：按完整路径串的 UTF-16 序（平台分隔符参与比较，与 JS 版同口径）
    let mut keyed: Vec<(String, PathBuf)> = files
        .into_iter()
        .map(|f| (f.to_string_lossy().into_owned(), f))
        .collect();
    keyed.sort_by(|a, b| node::js_cmp(&a.0, &b.0));
    let mut hash = Sha256::new();
    for (_, file) in &keyed {
        let rel = file
            .strip_prefix(crate_dir)
            .unwrap_or(file)
            .to_string_lossy()
            .replace('\\', "/");
        hash.update(rel.as_bytes());
        hash.update(b"\0");
        hash.update(&fs::read(file)?);
        hash.update(b"\0");
    }
    Ok(format!("{:x}", hash.finalize()))
}

/// 产物所在的目标目录：直接问 cargo（工作区根的 target/，或 CARGO_TARGET_DIR）。
fn target_dir(crate_dir: &Path) -> Option<String> {
    let out = Command::new("cargo")
        .args([
            "metadata",
            "--format-version",
            "1",
            "--no-deps",
            "--manifest-path",
        ])
        .arg(crate_dir.join("Cargo.toml"))
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    let meta = json::parse(if text.is_empty() { "{}" } else { text.as_str() }).ok()?;
    match meta.get("target_directory") {
        Some(JsValue::String(dir)) => Some(dir.clone()),
        _ => None,
    }
}

fn cargo_version() -> Option<String> {
    let out = Command::new("cargo")
        .arg("--version")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let version = js_trim(&String::from_utf8_lossy(&out.stdout)).to_string();
    // JS 版 `if (!cargo)`：空串也算没找到
    (!version.is_empty()).then_some(version)
}

/// 只构建侧车这一个成员；成功返回 None，失败返回原因（`cargo exit N` 或起不来的错误）。
fn build_failure(crate_dir: &Path, target: &str) -> Option<String> {
    let mut args: Vec<String> = Vec::from(
        [
            "build",
            "--release",
            "-p",
            "hm-memory",
            "--bin",
            "HmReader",
            "--target",
            target,
            "--manifest-path",
        ]
        .map(String::from),
    );
    args.push(crate_dir.join("Cargo.toml").to_string_lossy().into_owned());
    if let Ok(jobs) = std::env::var("HEARTHMATE_CARGO_JOBS") {
        if !jobs.is_empty() && jobs.bytes().all(|b| b.is_ascii_digit()) {
            args.push("-j".into());
            args.push(jobs);
        }
    }
    // 编辑器终端注入的 ELECTRON_RUN_AS_NODE 对 cargo 无害，但保持与其它脚本同口径剥离
    match Command::new("cargo")
        .args(args)
        .current_dir(crate_dir)
        .env_remove("ELECTRON_RUN_AS_NODE")
        .status()
    {
        Err(e) => Some(e.to_string()),
        Ok(status) if status.success() => None,
        Ok(status) => Some(match status.code() {
            Some(code) => format!("cargo exit {code}"),
            None => "cargo exit null".to_string(),
        }),
    }
}

/// 目标优先级：显式 --target > Windows 上 msvc→gnu > 其它平台交叉编译 gnu。
fn target_candidates(explicit: &str) -> Vec<String> {
    if !explicit.is_empty() {
        return vec![explicit.to_string()];
    }
    if cfg!(windows) {
        vec![
            "x86_64-pc-windows-msvc".to_string(),
            "x86_64-pc-windows-gnu".to_string(),
        ]
    } else {
        vec!["x86_64-pc-windows-gnu".to_string()]
    }
}

/// `Date.now().toString(16)`
fn now_hex() -> String {
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    format!("{millis:x}")
}

type Published = Result<(PathBuf, String), ExitCode>;

/// 发布不可变产物与清单；失败（名字不合规 / 哈希前缀撞车）时返回已打印好报错的退出码。
fn publish(
    out_dir: &Path,
    exe_path: &Path,
    source_hash: &str,
    build_hash: &str,
) -> crate::Result<Published> {
    fs::create_dir_all(out_dir)?;
    let bytes = fs::read(exe_path)?;
    let binary_hash = node::sha256_hex(&bytes);
    let name = format!("HmReader.{}.exe", &binary_hash[..16]);
    // 产物名必须同时被打包 glob（HmReader.*.exe）与主进程 manifest 校验接受
    if !is_artifact_name(&name) {
        return Ok(Err(fail(&format!(
            "unexpected sidecar artifact name: {name}"
        ))));
    }
    let artifact = node::normalize(&out_dir.join(&name));
    if artifact.exists() {
        if node::sha256_hex(&fs::read(&artifact)?) != binary_hash {
            return Ok(Err(fail(&format!(
                "sidecar artifact hash-prefix collision: {}",
                artifact.display()
            ))));
        }
    } else {
        let tmp = out_dir.join(format!(
            ".HmReader.{}.{}.tmp.exe",
            std::process::id(),
            now_hex()
        ));
        fs::write(&tmp, bytes)?;
        fs::rename(tmp, &artifact)?;
    }

    let manifest = obj(vec![
        ("file", Some(js_str(&name))),
        ("sourceHash", Some(js_str(source_hash))),
        ("buildHash", Some(js_str(build_hash))),
        ("binaryHash", Some(js_str(&binary_hash))),
    ]);
    let manifest_tmp = out_dir.join(format!(".current.{}.{}.tmp", std::process::id(), now_hex()));
    fs::write(&manifest_tmp, json::stringify(&manifest, ""))?;
    fs::rename(manifest_tmp, out_dir.join("current.json"))?;

    // 旧不可变产物可在未被进程占用时清理；被占用（侧车正在运行）不影响新版本发布
    for entry in fs::read_dir(out_dir)?.flatten() {
        let entry_name = entry.file_name().to_string_lossy().into_owned();
        if entry_name == name || !is_artifact_name(&entry_name) {
            continue;
        }
        // 被占用就留着，下次再清
        let _ = fs::remove_file(entry.path());
    }
    Ok(Ok((artifact, binary_hash)))
}

pub fn run(argv: &[String]) -> crate::Result<ExitCode> {
    let root = node::repo_root()?;
    let crate_dir = root.join("crates").join("hm-memory");
    let args = match parse_args(argv) {
        Ok(args) => args,
        Err(code) => return Ok(code),
    };
    let out_dir = resolve_out_dir(&root, &args.out_dir);
    let Some(cargo) = cargo_version() else {
        return Ok(fail(
            "未找到 cargo，无法构建 Rust 侧车（安装 rustup 后重试：https://rustup.rs）",
        ));
    };

    let src = source_hash(&crate_dir)?;
    let mut built: Option<String> = None;
    let mut failures: Vec<String> = Vec::new();
    for target in target_candidates(&args.target) {
        match build_failure(&crate_dir, &target) {
            None => {
                built = Some(target);
                break;
            }
            Some(reason) => {
                failures.push(format!("{target}: {reason}"));
                eprintln!("[build-sidecar] {target} 构建失败（{reason}），尝试下一个目标");
            }
        }
    }
    let Some(built) = built else {
        return Ok(fail(&format!("cargo 构建失败：{}", failures.join("；"))));
    };

    let Some(target_dir) = target_dir(&crate_dir) else {
        return Ok(fail("cargo metadata 读不出 target_directory，无法定位产物"));
    };
    let exe_path = node::normalize(
        &Path::new(&target_dir)
            .join(&built)
            .join("release")
            .join("HmReader.exe"),
    );
    if !exe_path.exists() {
        return Ok(fail(&format!(
            "cargo 未产出预期文件：{}",
            exe_path.display()
        )));
    }

    // 构建配方指纹：源码 + 工具链 + 目标 + profile，任一变化都应重新发布（前缀保持 sidecar-rs-v1）
    let build_hash =
        node::sha256_hex(format!("sidecar-rs-v1|{src}|{cargo}|{built}|release").as_bytes());
    let (artifact, binary_hash) = match publish(&out_dir, &exe_path, &src, &build_hash)? {
        Ok(done) => done,
        Err(code) => return Ok(code),
    };
    println!("[build-sidecar] {built} → {}", artifact.display());
    println!("[build-sidecar] sha256 {binary_hash}");
    Ok(ExitCode::SUCCESS)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{is_artifact_name, resolve_out_dir};

    #[test]
    fn artifact_names_match_the_js_regex() {
        assert!(is_artifact_name("HmReader.0123456789abcdef.exe"));
        assert!(!is_artifact_name("HmReader.0123456789ABCDEF.exe"));
        assert!(!is_artifact_name("HmReader.0123456789abcde.exe"));
        assert!(!is_artifact_name("xHmReader.0123456789abcdef.exe"));
    }

    #[test]
    fn exe_out_paths_resolve_to_their_directory() {
        let root = Path::new("/repo");
        assert_eq!(
            resolve_out_dir(root, Path::new("build/./sidecar-dist")),
            Path::new("/repo/build/sidecar-dist")
        );
        assert_eq!(
            resolve_out_dir(root, Path::new("out/HmReader.EXE")),
            Path::new("/repo/out")
        );
    }
}
