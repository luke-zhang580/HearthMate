//! `scripts/verify-restore.mjs` 的 Rust 移植（批 0 ④，x0-xtask-b）。
//!
//! 校验战绩备份是否包含恢复所需的全套文件（N10）：活动快照、WAL、归档、pending 与清除日志；
//! 只报告，不改文件。参数与 JS 版相同：第一个参数是目录（缺省 `%APPDATA%\hearthmate`，没有 APPDATA
//! 时为仓库根）。口径与应用一致（IR-C-10）：快照与 WAL 至少其一即可；归档 JSONL 的坏行（崩溃留下的
//! 半行）计为 skipped 并报数、不算失败；目录里有 manifest.json（备份包）时逐文件核对 bytes / sha256。
//! 与 JS 版的差别只在报错括号里的原因文字（JSON 解析 / 读文件失败时 V8 与 Rust 的措辞不同）。

use std::path::{Path, PathBuf, MAIN_SEPARATOR_STR};
use std::process::ExitCode;

use super::build_genpool::json::{self, JsValue};
use super::build_genpool::jsre::{js_trim, split_crlf};
use super::build_genpool::{node, sha256};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    JsonArray,
    OptionalText,
    Jsonl,
    JsonObject,
    Journal,
}

/// 名字、类型、是否必需（JS 版 `EXPECTED`）
const EXPECTED: [(&str, Kind, bool); 5] = [
    ("matches.json", Kind::JsonArray, false),
    ("matches.json.wal", Kind::OptionalText, false),
    ("matches.archive.jsonl", Kind::Jsonl, false),
    ("pending-matches.json", Kind::JsonObject, false),
    ("matches.clear-journal.json", Kind::Journal, false),
];

pub fn run(args: &[String]) -> crate::Result<ExitCode> {
    let fallback = match std::env::var_os("APPDATA").filter(|v| !v.is_empty()) {
        Some(appdata) => node::normalize(&PathBuf::from(appdata).join("hearthmate")),
        None => node::repo_root()?,
    };
    let target = args
        .first()
        .filter(|a| !a.is_empty())
        .map_or(fallback, PathBuf::from);
    let dir = node::resolve(&target)?;
    println!("verify-restore: {}", dir.display());
    if !dir.is_dir() {
        eprintln!("VERIFY_FAIL directory missing");
        return Ok(ExitCode::from(1));
    }

    let mut failed: u64 = 0;
    for (name, kind, required) in EXPECTED {
        let file = dir.join(name);
        let backups = backups_for(&dir, name)?;
        if !file.exists() {
            if required {
                eprintln!("MISSING {name}");
                failed += 1;
            } else {
                println!("ABSENT  {name} (ok if never created)");
            }
            if !backups.is_empty() {
                println!("  backups: {}", backups.join(", "));
            }
            continue;
        }
        failed += check_item(&file, name, kind);
        if !backups.is_empty() {
            println!("  backups: {}", backups.join(", "));
        }
    }

    // 快照与 WAL 至少其一（写操作不足 100 次的新用户只有 WAL）
    if !dir.join("matches.json").exists() && !dir.join("matches.json.wal").exists() {
        eprintln!("MISSING matches.json and matches.json.wal");
        failed += 1;
    }
    failed += check_manifest(&dir)?;

    let pre_clear: Vec<String> = node::readdir(&dir)?
        .into_iter()
        .filter(|n| n.contains(".pre-clear-"))
        .collect();
    if !pre_clear.is_empty() {
        println!("pre-clear backups: {}", pre_clear.join(", "));
    }

    if failed > 0 {
        eprintln!("VERIFY_FAIL {failed}");
        return Ok(ExitCode::from(1));
    }
    println!("VERIFY_OK");
    Ok(ExitCode::SUCCESS)
}

/// 同名的清除前备份 / 回滚备份（`*.pre-clear-*`、`*.clear-restore-*`），按 JS 字符串序
fn backups_for(dir: &Path, name: &str) -> crate::Result<Vec<String>> {
    let stem = name
        .strip_suffix(".jsonl")
        .or_else(|| name.strip_suffix(".json"))
        .unwrap_or(name);
    let mut backups: Vec<String> = node::readdir(dir)?
        .into_iter()
        .filter(|n| {
            n.starts_with(stem) && (n.contains(".pre-clear-") || n.contains(".clear-restore-"))
        })
        .collect();
    backups.sort_by(|a, b| node::js_cmp(a, b));
    Ok(backups)
}

/// `JSON.parse(text || '{}')`
fn or_empty_object(text: &str) -> &str {
    if text.is_empty() {
        "{}"
    } else {
        text
    }
}

/// 逐项核对（JS 版 try 块）：打印 OK / INVALID，返回失败条数。
fn check_item(file: &Path, name: &str, kind: Kind) -> u64 {
    let text = match node::read_text(file) {
        Ok(text) => text,
        Err(e) => {
            eprintln!("INVALID {name}: {e}");
            return 1;
        }
    };
    let extra = match kind {
        Kind::JsonArray => match json::parse(&text) {
            Ok(JsValue::Array(items)) => format!(" records={}", items.len()),
            Ok(_) => {
                eprintln!("INVALID {name}: root is not an array");
                return 1;
            }
            Err(e) => {
                eprintln!("INVALID {name}: {e}");
                return 1;
            }
        },
        Kind::Jsonl => {
            let (n, skipped) = check_jsonl(&text);
            if skipped > 0 {
                format!(" records={n} skipped={skipped}")
            } else {
                format!(" records={n}")
            }
        }
        Kind::JsonObject | Kind::Journal => {
            if let Err(e) = json::parse(or_empty_object(&text)) {
                eprintln!("INVALID {name}: {e}");
                return 1;
            }
            String::new()
        }
        Kind::OptionalText => String::new(),
    };
    println!("OK      {name}{extra}");
    if kind == Kind::Journal {
        match json::parse(or_empty_object(&text)) {
            Ok(JsValue::Null) => {
                eprintln!("INVALID {name}: Cannot read properties of null (reading 'phase')");
                return 1;
            }
            Ok(journal) if json::is_str(journal.get("phase"), "mutating") => {
                eprintln!(
                    "  journal still mutating — reopen the app to roll back, or copy *-clear-restore-* files back"
                );
                return 1;
            }
            _ => {}
        }
    }
    0
}

/// JSONL：坏行（崩溃留下的半行）计为 skipped，与应用的读取口径一致
fn check_jsonl(text: &str) -> (usize, usize) {
    let mut n = 0;
    let mut skipped = 0;
    for line in split_crlf(text) {
        if js_trim(line).is_empty() {
            continue;
        }
        if json::parse(line).is_ok() {
            n += 1;
        } else {
            skipped += 1;
        }
    }
    (n, skipped)
}

/// `path.join(base, rel)`：rel 即使以分隔符开头也接在 base 后面，再词法规范化
fn join_like_node(base: &Path, rel: &str) -> PathBuf {
    let mut joined = base.as_os_str().to_os_string();
    joined.push(MAIN_SEPARATOR_STR);
    joined.push(rel);
    node::normalize(Path::new(&joined))
}

/// 备份包的 manifest：逐文件核对 bytes / sha256；返回问题条数
fn check_manifest(root: &Path) -> crate::Result<u64> {
    let file = root.join("manifest.json");
    if !file.exists() {
        return Ok(0);
    }
    let parsed: crate::Result<JsValue> = match node::read_text(&file) {
        Ok(text) => json::parse(&text),
        Err(e) => Err(e.into()),
    };
    let manifest = match parsed {
        Ok(manifest) => manifest,
        Err(e) => {
            eprintln!("INVALID manifest.json: {e}");
            return Ok(1);
        }
    };
    let entries = manifest
        .get("entries")
        .and_then(JsValue::as_array)
        .unwrap_or(&[]);
    let mut bad = 0;
    for entry in entries {
        let name = entry.get("name");
        let rel = match name {
            None | Some(JsValue::Null) => String::new(),
            Some(v) => json::to_js_string(Some(v)),
        };
        let target = join_like_node(root, &rel);
        if !target.exists() {
            eprintln!("MANIFEST_MISSING {}", json::to_js_string(name));
            bad += 1;
            continue;
        }
        // 目标是目录时 JS 版 readFileSync 抛错退出，这里同样以错误返回
        let bytes = std::fs::read(target)?;
        let sha = sha256::hex(&bytes);
        let size_ok =
            matches!(entry.get("bytes"), Some(JsValue::Number(n)) if *n == bytes.len() as f64);
        if !size_ok || !json::is_str(entry.get("sha256"), &sha) {
            eprintln!(
                "MANIFEST_MISMATCH {} (bytes {}/{})",
                json::to_js_string(name),
                bytes.len(),
                json::to_js_string(entry.get("bytes"))
            );
            bad += 1;
        }
    }
    println!("manifest: {} entries checked", entries.len());
    Ok(bad)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{check_jsonl, join_like_node, Kind, EXPECTED};

    /// r13-xtask ③：恢复核对的文件清单（名字 / 类型 / 是否必需）与 JS 版 `EXPECTED` 逐条相同。
    #[test]
    fn expected_files_match_js() {
        use crate::js_consts;
        let js = js_consts::script("verify-restore.mjs");
        let objects = js_consts::object_list(&js, "EXPECTED");
        assert_eq!(objects.len(), EXPECTED.len());
        for (object, (name, kind, required)) in objects.iter().zip(EXPECTED) {
            let js_kind = match kind {
                Kind::JsonArray => "json-array",
                Kind::OptionalText => "optional-text",
                Kind::Jsonl => "jsonl",
                Kind::JsonObject => "json-object",
                Kind::Journal => "journal",
            };
            assert_eq!(
                js_consts::field_string(object, "name").as_deref(),
                Some(name)
            );
            assert_eq!(
                js_consts::field_string(object, "kind").as_deref(),
                Some(js_kind),
                "{name}"
            );
            assert!(
                object.contains(&format!("required: {required}")),
                "{name}：{object}"
            );
        }
    }

    #[test]
    fn jsonl_counts_half_lines_as_skipped() {
        assert_eq!(check_jsonl("{\"a\":1}\r\n\n  \n{\"b\":\n[1]\n"), (2, 1));
    }

    #[test]
    fn manifest_names_join_like_node() {
        let base = Path::new("/backup");
        assert_eq!(
            join_like_node(base, "a/../b.json"),
            Path::new("/backup/b.json")
        );
        assert_eq!(join_like_node(base, "/etc/x"), Path::new("/backup/etc/x"));
        assert_eq!(join_like_node(base, ""), Path::new("/backup"));
    }
}
