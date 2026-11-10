//! 恢复前校验备份包（审阅 A01）：损坏 / 不完整 / 与清单不配套的备份不得被当成功恢复接受。
//!
//! # 校验的是哪份字节
//!
//! [`verify_staged_backup`] 由 [`super::restore::prepare_restore`] 在**复制进预览目录之后、写恢复标记之前**调用，
//! 核的是暂存目录里的副本——下次启动换入的正是这里验过的字节（备份原件在复制之后再被改动不影响结论）。
//! 不通过时 `prepare_restore` 清掉预览目录、不写标记，返回 [`super::FsError::BackupInvalid`]；
//! 当前 userData、`.restore-previous/`、`backups/` 里的恢复前备份一概不动。
//!
//! # 清单
//!
//! 备份包必须带 [`super::backup::publish_backup`] 写的 `manifest.json`：缺失 / 不是 JSON / `format` 不是
//! [`BACKUP_MANIFEST_FORMAT`] / `files` 不是字符串数组 / `entries` 缺失或形状不对 → 拒绝。清单里别的键
//! （如发布时跳过链接记下的 `skippedLinks`）不影响结论。
//!
//! - 清单列出（`files` / `entries`）的可恢复文件（调用方给的白名单 + 整树 [`BACKUP_USER_DATA_TREES`] 里的文件）
//!   在暂存副本里缺失 → 拒绝；**每一个将被换入的文件**（暂存的白名单文件 + 暂存的整树文件）都必须在 `entries`
//!   里有条目：清单完全没列（混进来的、不配套，如往合法包里塞一个 `replays/x.log.gz`）或只在 `files` 里、漏了
//!   摘要 → 拒绝；字节数 / sha256 与暂存副本不符 → 拒绝。整树文件按 POSIX 相对路径（`replays/a.log.gz`）对清单，
//!   与 `publish_backup` 写清单、`stage_restore` 暂存整树同走 `backup_copy_user_data_tree`；原子写临时文件
//!   （`.*.tmp`）与复制中途被淘汰的文件既不进包也不进暂存，不参与核对。
//! - `entries` 为空只出现在空 userData 的备份里：这时 `files` 与暂存也必须为空，否则拒绝。
//!
//! # 正文校验
//!
//! 按用户数据文件表（[`super::backup::USER_DATA_FILES`]）登记的正文口径：
//!
//! - JSON：与加载同口径先按有损 UTF-8 解码（非法字节加载时只记 issue）再解析，解析不了 → 拒绝；顶层类型必须是
//!   表里登记的（战绩 / 卡组库是数组，竞技场是带 `runs` 数组的对象，其余是对象）→ 否则拒绝。有几份文件的读取器
//!   对顶层不符是「当损坏、退回默认」，这里一律拒绝：恢复出一份会被读取器当场丢掉的正文，不算恢复成功。
//! - `pending-matches.json`：额外用启动读取器同一解析逻辑检查队列头与清除元数据：不支持的身份版本 /
//!   损坏身份拒绝。旧构建写的清除元数据（只有时间边界，或身份集合带 `legacyThrough`）是上面那条的例外、放行：
//!   启动读取器会整份留底后按空队列重建，为待重试队列的旧元数据拒掉整包，战绩 / 卡组 / 设置就都恢复不了。
//!   条目本身保留既有逐条容错口径，不在此另造一套清洗规则。
//! - WAL（`matches.json.wal` / `decks.json.wal`）与归档 `matches.archive.jsonl`：沿用读取器的逐行容错口径——
//!   `replay_wal` / `parse_match_archive_lines` 跳过**任何**坏行（不只是尾部半行），校验同样只数不拒，跳过的
//!   坏行数记进 [`BackupVerdict::skipped_lines`]（`stage_restore` 写 warn 日志）；判定用的是读取器自己的解析器
//!   （`matches::store::classify_wal_line` / `decklib::deck_wal_line_is_valid` /
//!   `matches::archive::parse_match_archive_line`），经 [`BodyCheckers`] 由调用方注入——那几个读取器所在的
//!   模块本身依赖 `fs`，这里直接引用就成了模块环（`cargo xtask mod-cycles`），生产组装在顶层模块
//!   `restore_checks`。例外两条，都拒绝：**有非空白字节却一行合法记录都没有**（整份坏掉的日志不能当「空数据」
//!   恢复成功）；战绩 WAL 里有**认不出的检查点**（[`WalLineClass::UnknownCheckpoint`]）——开档时它让整份 WAL
//!   不重放、战绩库拒写，恢复出来也用不了。
//! - 整树文件只靠摘要。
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
    backup_join, user_data_body, BackupManifestEntry, JsonRoot, UserDataBody,
    BACKUP_MANIFEST_FORMAT, BACKUP_USER_DATA_TREES,
};
use super::FsError;

/// 备份包里的清单文件名。
pub const BACKUP_MANIFEST_FILE: &str = "manifest.json";

/// JSON 元数据及日志 / 归档的正文判定器（与读取器同口径，见模块头）。
///
/// 读取器在战绩 / 卡组库存储里，那两个模块本身依赖 `fs`；`fs` 若反过来直接引用它们就成了模块环
/// （`cargo xtask mod-cycles`），所以由调用方注入。生产组装是 `hm_data::restore_checks::body_checkers()`。
#[derive(Debug, Clone, Copy)]
pub struct BodyCheckers {
    /// `matches.json.wal` 的一行归哪类（战绩 WAL 读取器开档时的同一个判定）。
    pub match_wal_line: fn(&str) -> WalLineClass,
    /// `decks.json.wal` 的一行是否合法；第二参是当前毫秒时间戳（同读取器传给卡组库 WAL 解析的 `now_ms`）。
    pub deck_wal_line: fn(&str, i64) -> bool,
    /// `matches.archive.jsonl` 的一行原始字节（已去 `\r`、非空白）能否解析出一条战绩
    /// （归档读取器 `parse_match_archive_lines` 的逐行解析）。
    pub archive_line: fn(&[u8]) -> bool,
    /// pending 队列头与清除元数据在当前启动读取器中的处理方式。
    pub pending_metadata: fn(Value) -> PendingMetadata,
}

/// 恢复预览对待重投文件的分类，与启动读取器共用元数据解析。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PendingMetadata {
    /// 队列交给当前读取器加载。
    Load,
    /// 启动读取器识别为旧格式，成功留底后按空队列重建。
    SetAside,
    /// 元数据无法识别，当前读取器拒写。
    Reject,
}

/// 战绩 WAL 一行的分类：开档读 WAL（`matches::store`）与恢复前校验共用同一个判定。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WalLineClass {
    /// 合法记录：开档时重放。
    Valid,
    /// 坏行（半行、认不出的 op、字段不合法）：开档时跳过；校验只计数。
    Bad,
    /// `checkpoint` 行带不出合法的 `snapshotHash`：开档时整份 WAL 不重放、战绩库拒写；校验拒绝整个备份包。
    UnknownCheckpoint,
}

/// 备份包为什么不能用于恢复。
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum BackupDefect {
    /// `manifest.json` 缺失或读不懂：不是 JSON / 缺 `format`、`files` 或 `entries` / `format` 不认识 /
    /// `entries` 形状不对 / `entries` 为空却列了文件或带着要换入的文件。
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
    /// 正文损坏：JSON 解析不了 / 顶层类型不对 / 日志有字节却没有一行合法记录 / 战绩 WAL 有认不出的检查点。
    #[error("{file} 正文损坏（{detail}）")]
    Body {
        /// 备份包内的相对名。
        file: String,
        /// 具体原因（只进日志）。
        detail: String,
    },
}

/// 校验通过时的结论。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupVerdict {
    /// 核过字节数与 sha256 的文件数（即暂存的全部文件）。
    pub digests_checked: usize,
    /// 按读取器口径会被跳过的坏行：`(文件名, 行数)`，只列行数 > 0 的。
    pub skipped_lines: Vec<(String, usize)>,
    /// 待重投文件仅换入供启动读取器留底。
    pub legacy_pending_set_aside: bool,
    /// 清单自带的备份时间与应用版本；缺省或为空时不猜测。
    pub created_at: Option<String>,
    pub app_version: Option<String>,
}

/// 读懂了的清单：列出的文件名与按名索引的摘要条目。
struct Manifest {
    listed: Vec<String>,
    entries: HashMap<String, BackupManifestEntry>,
    created_at: Option<String>,
    app_version: Option<String>,
    complete_store_generations: bool,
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

/// 读 `backup_dir/manifest.json`（只从备份原目录读，它不进暂存）。
fn read_manifest(backup_dir: &Path) -> Result<Manifest, FsError> {
    let path = backup_dir.join(BACKUP_MANIFEST_FILE);
    let bytes = match fs::read(&path) {
        Ok(bytes) => bytes,
        Err(e) if is_not_found_error(&e) => return Err(manifest_defect("缺 manifest.json")),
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
    if format != u64::from(BACKUP_MANIFEST_FORMAT) {
        return Err(manifest_defect(format!(
            "format {format} 不认识（本构建只认 {BACKUP_MANIFEST_FORMAT}）"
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
    let raw_entries = obj
        .get("entries")
        .ok_or_else(|| manifest_defect("缺 entries"))?;
    let entries = serde_json::from_value::<Vec<BackupManifestEntry>>(raw_entries.clone())
        .map_err(|e| manifest_defect(format!("entries 形状不对：{e}")))?;
    let mut by_name = HashMap::with_capacity(entries.len());
    for entry in entries {
        by_name.insert(entry.name.clone(), entry);
    }
    Ok(Manifest {
        listed,
        entries: by_name,
        complete_store_generations: obj.get("completeStoreGenerations").and_then(Value::as_bool)
            == Some(true),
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
    })
}

/// 是不是整树（`skins/…`）里的文件。
fn in_tree(name: &str) -> bool {
    BACKUP_USER_DATA_TREES.iter().any(|tree| {
        name.strip_prefix(*tree)
            .is_some_and(|rest| rest.starts_with('/'))
    })
}

/// 清单与暂存副本配套：`entries` 为空时 `files` 与暂存也必须为空；清单列出的可恢复文件都在；每一个将被换入的
/// 文件（暂存的白名单文件 + 整树文件）都在 `entries` 里有条目（整树文件同样核，漏摘要不放行）。
/// 返回各暂存文件的摘要条目，顺序同暂存。
fn check_listing<'m>(
    manifest: &'m Manifest,
    names: &[&str],
    staged_files: &[String],
    staged_tree_files: &[String],
) -> Result<Vec<&'m BackupManifestEntry>, FsError> {
    let staged: HashSet<&str> = staged_files
        .iter()
        .chain(staged_tree_files)
        .map(String::as_str)
        .collect();
    if manifest.entries.is_empty() && !(manifest.listed.is_empty() && staged.is_empty()) {
        return Err(manifest_defect("entries 为空，files 或备份内容却不为空"));
    }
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
    staged_files
        .iter()
        .chain(staged_tree_files)
        .map(|name| {
            manifest.entries.get(name).ok_or_else(|| {
                let detail = if manifest.listed.contains(name) {
                    "清单 entries 里没有这个文件的摘要条目"
                } else {
                    "清单里没有这个文件"
                };
                invalid(BackupDefect::Mismatch {
                    file: name.clone(),
                    detail: detail.to_string(),
                })
            })
        })
        .collect()
}

/// 按读取器口径数一份日志 / 归档：`(合法行, 坏行)`。空白行两边都不算（读取器同样略过）。
/// 战绩 WAL 里有认不出的检查点时直接拒绝（见模块头）。
fn count_lines(
    name: &str,
    bytes: &[u8],
    checkers: &BodyCheckers,
) -> Result<(usize, usize), FsError> {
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
        return Ok((good, bad));
    }
    // 两份 WAL：与 `replay_wal` 同一切法（`split_jsonl_lines`，非法 UTF-8 的行算坏行）
    let now = crate::clock::system_now_ms();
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
            match (checkers.match_wal_line)(line) {
                WalLineClass::Valid => true,
                WalLineClass::Bad => false,
                WalLineClass::UnknownCheckpoint => {
                    return Err(body_defect(name, "有认不出的检查点，恢复后战绩库会拒写"));
                }
            }
        };
        if ok {
            good += 1;
        } else {
            bad += 1;
        }
    }
    Ok((good, bad))
}

/// 缺少快照时，带检查点的 WAL 无法证明其独立完整。也用于读取旧暂存标记。
pub(super) fn verify_wal_base(staging: &Path, files: &[String]) -> Result<(), FsError> {
    const MATCH_WAL: &str = "matches.json.wal";
    if files.iter().any(|name| name == MATCH_WAL)
        && !files.iter().any(|name| name == "matches.json")
    {
        let path = backup_join(staging, MATCH_WAL)?;
        let bytes = fs::read(&path).map_err(|e| FsError::io("read", &path, e))?;
        if split_jsonl_lines(&bytes).into_iter().flatten().any(|line| {
            serde_json::from_str::<Value>(line)
                .is_ok_and(|value| value.get("op").and_then(Value::as_str) == Some("checkpoint"))
        }) {
            return Err(body_defect(MATCH_WAL, "含检查点但缺少配套战绩快照"));
        }
    }
    Ok(())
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
    let manifest = read_manifest(backup_dir)?;
    let entries = check_listing(&manifest, names, staged_files, staged_tree_files)?;
    let legacy_restore_delta = !manifest.complete_store_generations
        && backup_dir
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| {
                ["-pre-restore", "-restore-previous", "-restore-rollback"]
                    .iter()
                    .any(|suffix| name.ends_with(suffix))
            });
    let mut skipped_lines = Vec::new();
    let mut legacy_pending_set_aside = false;
    for entry in &entries {
        let name = entry.name.as_str();
        let path = backup_join(staging, name)?;
        let bytes = fs::read(&path).map_err(|e| FsError::io("read", &path, e))?;
        if entry.bytes != bytes.len() as u64 {
            return Err(invalid(BackupDefect::Mismatch {
                file: name.to_string(),
                detail: format!("字节数 {} ≠ 清单 {}", bytes.len(), entry.bytes),
            }));
        }
        if !entry
            .sha256
            .eq_ignore_ascii_case(&hm_core::util::sha256_hex(&bytes))
        {
            return Err(invalid(BackupDefect::Mismatch {
                file: name.to_string(),
                detail: "sha256 不符".to_string(),
            }));
        }
        match user_data_body(name) {
            Some(UserDataBody::Json(root)) => {
                // 与加载同口径：有损解码后解析（非法 UTF-8 加载时只记 issue，不拒绝）
                let text = String::from_utf8_lossy(&bytes);
                let value: Value = serde_json::from_str(&text)
                    .map_err(|e| body_defect(name, format!("JSON 解析失败：{e}")))?;
                if !root_matches(root, &value) {
                    return Err(body_defect(name, format!("顶层应是 {root:?}")));
                }
                if name == "pending-matches.json" {
                    match (checkers.pending_metadata)(value) {
                        PendingMetadata::Load => {}
                        PendingMetadata::SetAside => legacy_pending_set_aside = true,
                        PendingMetadata::Reject => {
                            return Err(body_defect(
                                name,
                                "待重试队列格式、条目或清除元数据无法由当前版本完整读取",
                            ));
                        }
                    }
                }
            }
            Some(UserDataBody::Lines) => {
                if legacy_restore_delta
                    && ["matches.json.wal", "decks.json.wal"].contains(&name)
                    && !staged_files
                        .iter()
                        .any(|file| Some(file.as_str()) == name.strip_suffix(".wal"))
                {
                    return Err(body_defect(
                        name,
                        "旧恢复前备份仅包含差量，无法确认配套快照",
                    ));
                }
                let (good, bad) = count_lines(name, &bytes, checkers)?;
                if good == 0 && bad > 0 {
                    return Err(body_defect(
                        name,
                        format!("{bad} 行全部无法解析，没有一条合法记录"),
                    ));
                }
                if bad > 0 {
                    skipped_lines.push((name.to_string(), bad));
                }
            }
            None => {}
        }
    }
    verify_wal_base(staging, staged_files)?;
    Ok(BackupVerdict {
        digests_checked: entries.len(),
        skipped_lines,
        legacy_pending_set_aside,
        created_at: manifest.created_at,
        app_version: manifest.app_version,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn checkers() -> BodyCheckers {
        BodyCheckers {
            match_wal_line: |_| WalLineClass::Valid,
            deck_wal_line: |_, _| true,
            archive_line: |_| true,
            pending_metadata: |_| PendingMetadata::Load,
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
            let entry = BackupManifestEntry {
                name: "arena.json".to_string(),
                bytes: body.len() as u64,
                sha256: hm_core::util::sha256_hex(body.as_bytes()),
            };
            let manifest = super::super::backup::backup_manifest_json(
                "9.9.9",
                "2026-11-06T00:00:00.000Z",
                &staged,
                &[entry],
                &[],
            )
            .expect("清单");
            fs::write(backup.join(BACKUP_MANIFEST_FILE), manifest).expect("写清单");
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

    /// 战绩 WAL 按判定器的三类下结论：坏行只计数（进 `skipped_lines`）；认不出的检查点拒绝整个备份包，
    /// 前后都是合法行也一样。
    #[test]
    fn match_wal_unknown_checkpoint_rejects_and_bad_lines_are_counted() {
        let dir = tempfile::tempdir().expect("临时目录");
        let backup = dir.path().join("backup");
        let staging = dir.path().join("staging");
        fs::create_dir_all(&backup).expect("建备份目录");
        fs::create_dir_all(&staging).expect("建暂存目录");
        let staged = vec!["matches.json.wal".to_string()];
        let checkers = BodyCheckers {
            match_wal_line: |line| match line {
                "ok" => WalLineClass::Valid,
                "checkpoint?" => WalLineClass::UnknownCheckpoint,
                _ => WalLineClass::Bad,
            },
            ..checkers()
        };
        let verify = |body: &str| {
            fs::write(staging.join("matches.json.wal"), body).expect("写暂存");
            let entry = BackupManifestEntry {
                name: "matches.json.wal".to_string(),
                bytes: body.len() as u64,
                sha256: hm_core::util::sha256_hex(body.as_bytes()),
            };
            let manifest = super::super::backup::backup_manifest_json(
                "9.9.9",
                "2026-11-07T00:00:00.000Z",
                &staged,
                &[entry],
                &[],
            )
            .expect("清单");
            fs::write(backup.join(BACKUP_MANIFEST_FILE), manifest).expect("写清单");
            verify_staged_backup(
                &backup,
                &staging,
                &["matches.json.wal"],
                &staged,
                &[],
                &checkers,
            )
        };
        let verdict = verify("ok\nhalf-line\nok\n").expect("坏行只计数");
        assert_eq!(verdict.skipped_lines, [("matches.json.wal".to_string(), 1)]);
        for body in ["ok\ncheckpoint?\nok\n", "checkpoint?\n"] {
            assert!(
                matches!(
                    verify(body),
                    Err(FsError::BackupInvalid(BackupDefect::Body { file, .. })) if file == "matches.json.wal"
                ),
                "{body}"
            );
        }
    }
}
