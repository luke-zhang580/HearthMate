//! 恢复前校验备份包（审阅 A01）：损坏 / 不完整 / 与清单不配套的备份不得被当成功恢复接受。
//!
//! # 校验的是哪份字节
//!
//! [`verify_staged_backup`] 由 [`super::restore::prepare_restore`] 在**复制进预览目录之后、写恢复标记之前**调用，
//! 核的是暂存目录里的副本——下次启动换入的正是这里验过的字节（备份原件在复制之后再被改动不影响结论）。
//! 不通过时 `prepare_restore` 清掉预览目录、不写标记，返回 [`super::FsError::BackupInvalid`]；
//! 当前 userData、`.restore-previous/`、`backups/` 里的恢复前备份一概不动。
//!
//! # 两条路径
//!
//! - **有摘要**（`manifest.json` 带非空 `entries`，[`super::backup::publish_backup`] 写的标准备份包）：
//!   清单列出（`files` / `entries`）的可恢复文件（调用方给的白名单 + 整树 [`BACKUP_USER_DATA_TREES`] 里的文件）
//!   在暂存副本里缺失 → 拒绝；**每一个将被换入的文件**（暂存的白名单文件 + 暂存的整树文件）都必须在 `entries`
//!   里有条目：清单完全没列（混进来的、不配套，如往合法包里塞一个 `replays/x.log.gz`）或只在 `files` 里、漏了
//!   摘要 → 拒绝；字节数 / sha256 与暂存副本不符 → 拒绝。整树文件按 POSIX 相对路径（`replays/a.log.gz`）对清单，
//!   与 `publish_backup` 写清单、`stage_restore` 暂存整树同走 `backup_copy_user_data_tree`；原子写临时文件
//!   （`.*.tmp`）与复制中途被淘汰的文件既不进包也不进暂存，不参与核对。
//! - **无摘要**（没有 `manifest.json` 的旧版备份 / 用户手拷的目录，或 `manifest.json` 没有 / 空 `entries`——
//!   [`super::backup::backup_manifest_json`] 允许这种形态）：显式兼容路径，只做正文校验，结论标
//!   [`BackupVerdict::legacy`]，不因缺摘要拒绝。
//!
//! 有 `manifest.json` 时（不论有没有摘要）它本身必须读得懂：不是 JSON / `format` 缺失或不认识（不在
//! `1..=BACKUP_MANIFEST_FORMAT`）/ `files` 不是字符串数组 / `entries` 形状不对 → 拒绝。
//!
//! # 正文校验（两条路径都做）
//!
//! - [`BACKUP_JSON_FILES`]：与加载同口径先按有损 UTF-8 解码（非法字节加载时只记 issue）再解析，解析不了 → 拒绝；
//!   顶层类型必须是各自读取器期望的（见 [`expected_root`]：战绩 / 卡组库是数组，竞技场是带 `runs` 数组的
//!   对象，其余是对象）→ 否则拒绝。有几份文件的读取器对顶层不符是「当损坏、退回默认」，这里一律拒绝：
//!   恢复出一份会被读取器当场丢掉的正文，不算恢复成功。
//! - `pending-matches.json`：额外用启动读取器同一解析逻辑检查队列头与清除元数据；非法时间边界、
//!   不支持的身份版本 / 损坏身份均拒绝。条目本身保留既有逐条容错口径，不在此另造一套清洗规则。
//! - `store-versions.json`：任一 [`VERSIONED_STORES`] 记的版本高于本构建支持的版本 → 拒绝（来自更新版本）。
//! - WAL（`matches.json.wal` / `decks.json.wal`）与归档 `matches.archive.jsonl`：沿用读取器的逐行容错口径——
//!   `replay_wal` / `parse_match_archive_lines` 跳过**任何**坏行（不只是尾部半行），校验同样只数不拒，跳过的
//!   坏行数记进 [`BackupVerdict::skipped_lines`]（`stage_restore` 写 warn 日志）；判定用的是读取器自己的解析器
//!   （`matches::store::wal_line_is_valid` / `decklib::deck_wal_line_is_valid` /
//!   `matches::archive::parse_match_archive_line`），经 [`BodyCheckers`] 由调用方注入——那几个读取器所在的
//!   模块本身依赖 `fs`，这里直接引用就成了模块环（`cargo xtask mod-cycles`），生产组装在顶层模块
//!   `restore_checks`。例外：**有非空白字节却一行合法记录都没有** → 拒绝
//!   （整份坏掉的日志不能当「空数据」恢复成功）。
//! - `http-overlay.token` 与整树文件只靠摘要（无摘要路径下不核）。
//!
//! # 不是来源认证
//!
//! 清单与正文放在同一个目录里，sha256 只防**损坏 / 截断 / 不配套**（拷一半、介质坏块、混进别的备份的文件），
//! **不防篡改**：能改备份正文的人同样能改清单。

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;

use serde_json::Value;

use super::atomic::{is_not_found_error, split_jsonl_lines};
use super::backup::{
    backup_join, BackupManifestEntry, BACKUP_MANIFEST_FORMAT, BACKUP_USER_DATA_TREES,
};
use super::store_versions::{recorded_version, STORE_VERSIONS_FILE, VERSIONED_STORES};
use super::FsError;

/// 备份包里的清单文件名。
pub const BACKUP_MANIFEST_FILE: &str = "manifest.json";

/// 正文必须能解析成 JSON、且顶层类型对得上读取器的白名单文件。
pub const BACKUP_JSON_FILES: [&str; 11] = [
    "matches.json",
    "decks.json",
    "settings.json",
    "arena.json",
    "arena-packages.json",
    "quality.json",
    "meta-stats.json",
    "archetypes.json",
    "cloud-endpoints.json",
    "pending-matches.json",
    STORE_VERSIONS_FILE,
];

/// 按行容错读取的日志 / 归档（逐行校验，见模块头）。
pub const BACKUP_LINE_FILES: [&str; 3] = [
    "matches.json.wal",
    "decks.json.wal",
    "matches.archive.jsonl",
];

/// JSON 元数据及日志 / 归档的正文判定器（与读取器同口径，见模块头）。
///
/// 读取器在战绩 / 卡组库存储里，那两个模块本身依赖 `fs`；`fs` 若反过来直接引用它们就成了模块环
/// （`cargo xtask mod-cycles`），所以由调用方注入。生产组装是 `hm_data::restore_checks::body_checkers()`。
#[derive(Debug, Clone, Copy)]
pub struct BodyCheckers {
    /// `matches.json.wal` 的一行是否合法（战绩 WAL 读取器 `replay_wal` 的逐行解析）。
    pub match_wal_line: fn(&str) -> bool,
    /// `decks.json.wal` 的一行是否合法；第二参是当前毫秒时间戳（同读取器传给卡组库 WAL 解析的 `now_ms`）。
    pub deck_wal_line: fn(&str, i64) -> bool,
    /// `matches.archive.jsonl` 的一行原始字节（已去 `\r`、非空白）能否解析出一条战绩
    /// （归档读取器 `parse_match_archive_lines` 的逐行解析）。
    pub archive_line: fn(&[u8]) -> bool,
    /// pending 队列头与清除元数据能否由当前读取器识别；消费 JSON，避免克隆全部身份历史。
    pub pending_metadata: fn(Value) -> bool,
}

/// 备份包为什么不能用于恢复。
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum BackupDefect {
    /// `manifest.json` 读不懂：不是 JSON / 缺 `format` 或 `files` / `format` 不认识 / `entries` 形状不对。
    #[error("manifest.json 不可用：{detail}")]
    Manifest {
        /// 具体原因（只进日志）。
        detail: String,
    },
    /// 清单列出、暂存副本里却没有。
    #[error("清单列出的 {file} 在备份里缺失")]
    Missing {
        /// 备份包内的相对名。
        file: String,
    },
    /// 与清单不配套：字节数 / sha256 不符，或暂存了（白名单 / 整树）文件却没有摘要条目
    /// （清单完全没列，或只在 `files` 里、`entries` 漏了它）。
    #[error("{file} 与清单不符（{detail}）")]
    Mismatch {
        /// 备份包内的相对名。
        file: String,
        /// 具体原因（只进日志）。
        detail: String,
    },
    /// 正文损坏：JSON 解析不了 / 顶层类型不对 / 日志有字节却没有一行合法记录。
    #[error("{file} 正文损坏（{detail}）")]
    Body {
        /// 备份包内的相对名。
        file: String,
        /// 具体原因（只进日志）。
        detail: String,
    },
    /// `store-versions.json` 记的存储版本高于本构建支持的版本（来自更新版本的 HearthMate）。
    #[error("{file} 记 {store} 为 v{recorded}，本构建只支持到 v{supported}（来自更新版本）")]
    Future {
        /// 备份包内的相对名（恒 `store-versions.json`）。
        file: String,
        /// 存储键（`matches` / `arena` / `decklib`）。
        store: String,
        /// 备份里记的版本。
        recorded: u32,
        /// 本构建支持的版本。
        supported: u32,
    },
}

/// 校验通过时的结论。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupVerdict {
    /// 无摘要兼容路径（没有 `manifest.json`，或它没有 / 空 `entries`）：只做了正文校验。
    pub legacy: bool,
    /// 核过字节数与 sha256 的文件数（`legacy` 时恒 0）。
    pub digests_checked: usize,
    /// 按读取器口径会被跳过的坏行：`(文件名, 行数)`，只列行数 > 0 的。
    pub skipped_lines: Vec<(String, usize)>,
    /// 清单自带的备份时间与应用版本；旧备份缺省，不猜测。
    pub created_at: Option<String>,
    pub app_version: Option<String>,
}

/// 读懂了的清单：列出的文件名与按名索引的摘要条目。
struct Manifest {
    listed: Vec<String>,
    entries: HashMap<String, BackupManifestEntry>,
    created_at: Option<String>,
    app_version: Option<String>,
}

/// 读取器期望的顶层类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JsonRoot {
    /// 裸数组（`matches.json` / `decks.json`，`read_json_array_safe`）。
    Array,
    /// 对象（`read_json_object_safe` 一类）。
    Object,
    /// 竞技场：`runs` 是数组的对象（`arena::store` 的读法）。
    RunsObject,
}

/// 各 JSON 白名单文件的读取器期望什么顶层（对照各自读取器：`matches::store` / `decklib` 读数组，
/// `arena::store` 读 `{runs}`，设置 / 品质 / 竞技场组卡表 / 待重投队列 / 版本文件读对象，
/// 环境数据 / 原型库 / 云端端点按对象取字段）。
#[must_use]
pub fn expected_root(name: &str) -> JsonRoot {
    match name {
        "matches.json" | "decks.json" => JsonRoot::Array,
        "arena.json" => JsonRoot::RunsObject,
        _ => JsonRoot::Object,
    }
}

fn root_matches(root: JsonRoot, value: &Value) -> bool {
    match root {
        JsonRoot::Array => value.is_array(),
        JsonRoot::Object => value.is_object(),
        JsonRoot::RunsObject => value
            .as_object()
            .and_then(|obj| obj.get("runs"))
            .is_some_and(Value::is_array),
    }
}

fn invalid(defect: BackupDefect) -> FsError {
    FsError::BackupInvalid(defect)
}

fn manifest_defect(detail: impl Into<String>) -> FsError {
    invalid(BackupDefect::Manifest {
        detail: detail.into(),
    })
}

fn body_defect(file: &str, detail: impl Into<String>) -> FsError {
    invalid(BackupDefect::Body {
        file: file.to_string(),
        detail: detail.into(),
    })
}

/// 读 `backup_dir/manifest.json`；不存在返回 `Ok(None)`（旧版备份）。
fn read_manifest(backup_dir: &Path) -> Result<Option<Manifest>, FsError> {
    let path = backup_dir.join(BACKUP_MANIFEST_FILE);
    let bytes = match fs::read(&path) {
        Ok(bytes) => bytes,
        Err(e) if is_not_found_error(&e) => return Ok(None),
        Err(e) => return Err(FsError::io("read", &path, e)),
    };
    let value: Value = serde_json::from_slice(&bytes)
        .map_err(|e| manifest_defect(format!("不是合法 JSON：{e}")))?;
    let Some(obj) = value.as_object() else {
        return Err(manifest_defect("根不是对象"));
    };
    let format = obj
        .get("format")
        .and_then(Value::as_u64)
        .ok_or_else(|| manifest_defect("缺 format"))?;
    if format == 0 || format > u64::from(BACKUP_MANIFEST_FORMAT) {
        return Err(manifest_defect(format!(
            "format {format} 不认识（本构建认 1..={BACKUP_MANIFEST_FORMAT}）"
        )));
    }
    let listed = obj
        .get("files")
        .and_then(Value::as_array)
        .and_then(|files| {
            files
                .iter()
                .map(|f| f.as_str().map(str::to_string))
                .collect::<Option<Vec<String>>>()
        })
        .ok_or_else(|| manifest_defect("files 缺失或不是字符串数组"))?;
    let entries = match obj.get("entries") {
        None | Some(Value::Null) => Vec::new(),
        Some(raw) => serde_json::from_value::<Vec<BackupManifestEntry>>(raw.clone())
            .map_err(|e| manifest_defect(format!("entries 形状不对：{e}")))?,
    };
    let mut by_name = HashMap::with_capacity(entries.len());
    for entry in entries {
        by_name.insert(entry.name.clone(), entry);
    }
    Ok(Some(Manifest {
        listed,
        entries: by_name,
        created_at: obj
            .get("createdAt")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_owned),
        app_version: obj
            .get("version")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_owned),
    }))
}

/// 是不是整树（`skins/…`）里的文件。
fn in_tree(name: &str) -> bool {
    BACKUP_USER_DATA_TREES.iter().any(|tree| {
        name.strip_prefix(*tree)
            .is_some_and(|rest| rest.starts_with('/'))
    })
}

/// 有摘要时的配套检查：清单列出的可恢复文件都在；每一个将被换入的文件（暂存的白名单文件 + 整树文件）
/// 都在 `entries` 里有条目（审阅 A01 复核：整树文件同样核，漏摘要不放行）。
fn check_listing(
    manifest: &Manifest,
    names: &[&str],
    staged_files: &[String],
    staged_tree_files: &[String],
) -> Result<(), FsError> {
    let staged: HashSet<&str> = staged_files
        .iter()
        .chain(staged_tree_files)
        .map(String::as_str)
        .collect();
    // files 在前（有序），entries 在后：多个缺失时先报 files 里靠前的那个
    for name in manifest
        .listed
        .iter()
        .chain(manifest.entries.keys())
        .map(String::as_str)
    {
        let restorable = names.contains(&name) || in_tree(name);
        if restorable && !staged.contains(name) {
            return Err(invalid(BackupDefect::Missing {
                file: name.to_string(),
            }));
        }
    }
    for name in staged_files.iter().chain(staged_tree_files) {
        if manifest.entries.contains_key(name) {
            continue;
        }
        let detail = if manifest.listed.contains(name) {
            "清单 entries 里没有这个文件的摘要条目"
        } else {
            "清单里没有这个文件"
        };
        return Err(invalid(BackupDefect::Mismatch {
            file: name.clone(),
            detail: detail.to_string(),
        }));
    }
    Ok(())
}

/// `store-versions.json`：任一存储记的版本高于本构建支持的版本即拒绝（顶层已核过是对象）。
fn check_store_versions(file: &str, value: &Value) -> Result<(), FsError> {
    let Some(map) = value.as_object() else {
        return Ok(());
    };
    for spec in VERSIONED_STORES {
        let recorded = recorded_version(map, spec.key);
        if recorded > spec.current {
            return Err(invalid(BackupDefect::Future {
                file: file.to_string(),
                store: spec.key.to_string(),
                recorded,
                supported: spec.current,
            }));
        }
    }
    Ok(())
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

/// 按读取器口径数一份日志 / 归档：`(合法行, 坏行)`。空白行两边都不算（读取器同样略过）。
fn count_lines(name: &str, bytes: &[u8], checkers: &BodyCheckers) -> (usize, usize) {
    let (mut good, mut bad) = (0usize, 0usize);
    if name == "matches.archive.jsonl" {
        // 与 `parse_match_archive_lines` 同一切法：按 '\n' 切、去 '\r'、空白行略过、逐行有损解码
        for raw in bytes.split(|b| *b == b'\n') {
            let raw = raw.strip_suffix(b"\r").unwrap_or(raw);
            if raw.iter().all(u8::is_ascii_whitespace) {
                continue;
            }
            if (checkers.archive_line)(raw) {
                good += 1;
            } else {
                bad += 1;
            }
        }
        return (good, bad);
    }
    // 两份 WAL：与 `replay_wal` 同一切法（`split_jsonl_lines`，非法 UTF-8 的行算坏行）
    let now = now_ms();
    for line in split_jsonl_lines(bytes) {
        let Some(line) = line else {
            bad += 1;
            continue;
        };
        if line.trim().is_empty() {
            continue;
        }
        let ok = if name == "decks.json.wal" {
            (checkers.deck_wal_line)(line, now)
        } else {
            (checkers.match_wal_line)(line)
        };
        if ok {
            good += 1;
        } else {
            bad += 1;
        }
    }
    (good, bad)
}

/// 校验已复制进暂存目录 `staging` 的备份副本（见模块头）。
///
/// - `backup_dir`：备份包原目录（只从这里读 `manifest.json`，它不进暂存）；
/// - `names`：调用方要恢复的白名单文件名（清单里白名单外的文件——如 pre-restore 包带的归档索引——不核）；
/// - `staged_files`：实际暂存了的白名单文件；`staged_tree_files`：实际暂存了的整树文件（POSIX 相对路径）；
/// - `checkers`：pending 元数据及日志 / 归档的判定器（见 [`BodyCheckers`]）。
///
/// # Errors
/// 不通过返回 [`FsError::BackupInvalid`]；读清单 / 暂存副本的 I/O 失败返回 [`FsError::Io`]。
pub fn verify_staged_backup(
    backup_dir: &Path,
    staging: &Path,
    names: &[&str],
    staged_files: &[String],
    staged_tree_files: &[String],
    checkers: &BodyCheckers,
) -> Result<BackupVerdict, FsError> {
    // 清单本身读不懂一律拒绝；读懂了但没有摘要（无 / 空 entries）走无摘要兼容路径
    let manifest = read_manifest(backup_dir)?;
    let with_digests = manifest.as_ref().filter(|m| !m.entries.is_empty());
    if let Some(manifest) = with_digests {
        check_listing(manifest, names, staged_files, staged_tree_files)?;
    }
    let mut digests_checked = 0usize;
    let mut skipped_lines = Vec::new();
    for name in staged_files.iter().chain(staged_tree_files) {
        // 有摘要时 `check_listing` 已保证每个暂存文件都有条目；`None` 只出现在无摘要兼容路径
        let entry = with_digests.and_then(|m| m.entries.get(name));
        let json_body = BACKUP_JSON_FILES.contains(&name.as_str());
        let line_body = BACKUP_LINE_FILES.contains(&name.as_str());
        if entry.is_none() && !json_body && !line_body {
            continue; // 无摘要：token / 整树文件无可核（见模块头）
        }
        let path = backup_join(staging, name)?;
        let bytes = fs::read(&path).map_err(|e| FsError::io("read", &path, e))?;
        if let Some(entry) = entry {
            if entry.bytes != bytes.len() as u64 {
                return Err(invalid(BackupDefect::Mismatch {
                    file: name.clone(),
                    detail: format!("字节数 {} ≠ 清单 {}", bytes.len(), entry.bytes),
                }));
            }
            if !entry
                .sha256
                .eq_ignore_ascii_case(&hm_core::util::sha256_hex(&bytes))
            {
                return Err(invalid(BackupDefect::Mismatch {
                    file: name.clone(),
                    detail: "sha256 不符".to_string(),
                }));
            }
            digests_checked += 1;
        }
        if json_body {
            // 与加载同口径：有损解码后解析（非法 UTF-8 加载时只记 issue，不拒绝）
            let text = String::from_utf8_lossy(&bytes);
            let value: Value = serde_json::from_str(&text)
                .map_err(|e| body_defect(name, format!("JSON 解析失败：{e}")))?;
            let root = expected_root(name);
            if !root_matches(root, &value) {
                return Err(body_defect(name, format!("顶层应是 {root:?}")));
            }
            if name == STORE_VERSIONS_FILE {
                check_store_versions(name, &value)?;
            }
            if name == "pending-matches.json" && !(checkers.pending_metadata)(value) {
                return Err(body_defect(
                    name,
                    "待重试队列头或清除元数据无法由当前版本读取",
                ));
            }
        }
        if line_body {
            let (good, bad) = count_lines(name, &bytes, checkers);
            if good == 0 && bad > 0 {
                return Err(body_defect(
                    name,
                    format!("{bad} 行全部无法解析，没有一条合法记录"),
                ));
            }
            if bad > 0 {
                skipped_lines.push((name.clone(), bad));
            }
        }
    }
    Ok(BackupVerdict {
        legacy: with_digests.is_none(),
        digests_checked,
        skipped_lines,
        created_at: manifest.as_ref().and_then(|m| m.created_at.clone()),
        app_version: manifest.as_ref().and_then(|m| m.app_version.clone()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn checkers() -> BodyCheckers {
        BodyCheckers {
            match_wal_line: |_| true,
            deck_wal_line: |_, _| true,
            archive_line: |_| true,
            pending_metadata: |_| true,
        }
    }

    /// 备份里的 `arena.json` 必须是 `runs` 为数组的对象：裸数组等别的根形状读取器会按损坏改名，
    /// 恢复出来也用不上，校验直接拒绝。
    #[test]
    fn arena_json_must_be_a_runs_object() {
        let dir = tempfile::tempdir().expect("临时目录");
        let backup = dir.path().join("backup");
        let staging = dir.path().join("staging");
        fs::create_dir_all(&backup).expect("建备份目录");
        fs::create_dir_all(&staging).expect("建暂存目录");
        let staged = vec!["arena.json".to_string()];
        let verify = |body: &str| {
            fs::write(staging.join("arena.json"), body).expect("写暂存");
            verify_staged_backup(
                &backup,
                &staging,
                &["arena.json"],
                &staged,
                &[],
                &checkers(),
            )
        };
        assert!(verify(r#"{"runs":[]}"#).is_ok());
        for body in [
            r#"[{"id":"a","startTs":1,"picks":[]}]"#,
            r#"{"runs":{}}"#,
            "{}",
        ] {
            assert!(
                matches!(
                    verify(body),
                    Err(FsError::BackupInvalid(BackupDefect::Body { file, .. })) if file == "arena.json"
                ),
                "{body}"
            );
        }
    }
}
