//! `verify-restore`：战绩备份的恢复前自检。
//!
//! 校验战绩备份是否包含恢复所需的全套文件：活动快照、WAL、归档、pending 与清除日志；
//! 只报告，不改文件。参数：第一个参数是目录（缺省 `%APPDATA%\hearthmate`，没有 APPDATA
//! 时为仓库根）。口径与应用一致：快照与 WAL 至少其一即可；归档 JSONL 的坏行（崩溃留下的
//! 半行）计为 skipped 并报数、不算失败；目录里有 manifest.json（备份包）时逐文件核对 bytes / sha256。

use std::path::{Path, PathBuf, MAIN_SEPARATOR_STR};
use std::process::ExitCode;

use crate::jscompat::json::{self, JsValue};
use crate::jscompat::jsre::{js_trim, split_crlf};
use crate::jscompat::node;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    JsonArray,
    OptionalText,
    Jsonl,
    JsonObject,
    Journal,
}

/// 名字、类型、是否必需。真源是 hm-data 的用户目录文件名（`USER_DATA_FILES` 的 `matches.json` + `.wal`、
/// `match_archive_path`、`PENDING_MATCHES_FILE`、`match_clear_journal_path`；全景见 `crates/hm-data/src/lib.rs` 头注释），
/// 前四个也在备份白名单 `BACKUP_USER_DATA_FILES` 里；单测 `expected_matches_hm_data_sources` 逐项对源码锁住。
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

/// 逐项核对：打印 OK / INVALID，返回失败条数。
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
        // 目标是目录时读文件报错，以错误返回
        let bytes = std::fs::read(target)?;
        let sha = node::sha256_hex(&bytes);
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
    use crate::util;

    /// EXPECTED 的用例锁：清单内容逐项锁死。
    #[test]
    fn expected_list_is_locked() {
        assert_eq!(
            EXPECTED,
            [
                ("matches.json", Kind::JsonArray, false),
                ("matches.json.wal", Kind::OptionalText, false),
                ("matches.archive.jsonl", Kind::Jsonl, false),
                ("pending-matches.json", Kind::JsonObject, false),
                ("matches.clear-journal.json", Kind::Journal, false),
            ]
        );
    }

    /// EXPECTED 的真源是 hm-data（xtask 不依赖 hm-data，按源码文本核对）：每个文件名都要在 hm-data 里有对应定义，
    /// 且出现在 `lib.rs` 的「存储的文件全景」里；除清空事务日志外都在备份白名单 `BACKUP_USER_DATA_FILES` 里（日志
    /// 只在用户目录、不进备份包）。hm-data 改了文件名而这里没跟，这条先红。
    #[test]
    fn expected_matches_hm_data_sources() {
        let root = util::repo_root().unwrap();
        let src = |rel: &str| util::read_text(&root.join(rel)).unwrap();
        let has = |rel: &str, needle: &str| {
            assert!(src(rel).contains(needle), "{rel} 里找不到 {needle}");
        };
        has(
            "crates/hm-data/src/fs/backup.rs",
            "pub(super) const MATCH_STORE_SNAPSHOT: &str = \"matches.json\";",
        );
        has(
            "crates/hm-data/src/fs/backup.rs",
            "pub const BACKUP_USER_DATA_FILES: [&str; USER_DATA_FILES.len()] = file_names(Pick::All);",
        );
        has(
            "crates/hm-data/src/matches/clear.rs",
            "const MATCHES_WAL_SUFFIX: &str = \".wal\";",
        );
        has(
            "crates/hm-data/src/matches/archive.rs",
            "format!(\"{}.archive.jsonl\", strip_ext_ci(&text, \".json\"))",
        );
        has(
            "crates/hm-data/src/matches/pending.rs",
            "pub const PENDING_MATCHES_FILE: &str = \"pending-matches.json\";",
        );
        has(
            "crates/hm-data/src/matches/store/clear_txn.rs",
            "parent_dir(file).join(\"matches.clear-journal.json\")",
        );
        has(
            "crates/hm-data/src/fs/restore.rs",
            "const MATCH_CLEAR_JOURNAL_FILE: &str = \"matches.clear-journal.json\";",
        );

        let layout = src("crates/hm-data/src/lib.rs");
        let backup = src("crates/hm-data/src/fs/backup.rs");
        let start = backup
            .find("pub const USER_DATA_FILES:")
            .expect("backup.rs 里找不到 USER_DATA_FILES");
        let whitelist = &backup[start..start + backup[start..].find("];").unwrap()];
        for (name, _, _) in EXPECTED {
            assert!(
                layout.contains(&format!("//!   {name} ")),
                "hm-data lib.rs 文件全景里没有 {name}"
            );
            let quoted = format!("\"{name}\"");
            let entry = if name == "matches.json" {
                "UserDataFile::json(MATCH_STORE_SNAPSHOT, JsonRoot::Array)"
            } else {
                quoted.as_str()
            };
            assert_eq!(
                whitelist.contains(entry),
                name != "matches.clear-journal.json",
                "{name} 与备份白名单的关系不对"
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
