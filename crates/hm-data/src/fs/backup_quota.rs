//! 备份包清点、占用上限与按名删除（用户 2026-10-11 裁定）。
//!
//! 裁定原文：备份占用设上限，默认 2 GB（[`DEFAULT_BACKUP_QUOTA_BYTES`]），用户可改；手动备份从不自动删；
//! 超出上限后弹窗让用户自己选择删除。编排细化：超限时先自动清理较旧的「自动备份」
//! （清除前 / 恢复前 / 恢复残留两类），**每一类始终保留最新一份**（最近一次撤销清除 / 撤销恢复仍可用）；
//! 清完仍超限由界面弹窗请用户选（[`QuotaReport::over_cap`] + [`delete_backup_packages`]）。
//!
//! 清点范围与 [`discover_backup_dirs`] 相同：新版 `userData/backups/` 与旧版 userData 根目录下
//! `hearthmate-backup-` 前缀的目录。种类按目录名后缀判定（[`BackupKind::from_dir_name`]）。
//! 本模块只依赖 `fs` 内部与 std（mod-cycles 棘轮：不引 `matches` / `decklib` 等）。
//!
//! 既有的「清除前备份只留 3 份」（[`super::backup::prune_pre_clear_backups`]）照旧，与这里的上限各管各的。

use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use serde::Serialize;

use super::backup::{
    discover_backup_dirs, is_backup_dir_name, latest_pre_clear_backup, BACKUP_DIR_PREFIX,
    PRE_CLEAR_BACKUP_SUFFIX,
};
use super::restore::{
    iso_utc, PRE_RESTORE_BACKUP_SUFFIX, RESTORE_PREVIOUS_BACKUP_SUFFIX,
    RESTORE_ROLLBACK_BACKUP_SUFFIX,
};
use super::FsError;

/// 备份占用上限的默认值：2 GB（2 × 1024³ 字节，用户 10-11 裁定）。`0` 表示不限。
pub const DEFAULT_BACKUP_QUOTA_BYTES: u64 = 2 * 1024 * 1024 * 1024;

/// 备份包种类（按目录名后缀判定）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum BackupKind {
    /// 用户手动做的备份（以及认不出后缀的一切备份包）：从不自动删。
    Manual,
    /// 清除战绩前自动写的备份（[`PRE_CLEAR_BACKUP_SUFFIX`]）。
    PreClear,
    /// 恢复换入前的原文件（[`PRE_RESTORE_BACKUP_SUFFIX`]）。
    PreRestore,
    /// 旧口径 `.restore-previous/` 被替换前落成的备份包（`-restore-previous`）。
    RestorePrevious,
    /// 启动时发现的换入残留 `.restore-rollback/` 落成的备份包（`-restore-rollback`）。
    RestoreRollback,
}

impl BackupKind {
    /// 按目录名后缀判定种类；认不出的后缀一律算 [`BackupKind::Manual`]（宁可不自动删）。
    #[must_use]
    pub fn from_dir_name(name: &str) -> Self {
        if name.ends_with(PRE_CLEAR_BACKUP_SUFFIX) {
            Self::PreClear
        } else if name.ends_with(PRE_RESTORE_BACKUP_SUFFIX) {
            Self::PreRestore
        } else if name.ends_with(RESTORE_PREVIOUS_BACKUP_SUFFIX) {
            Self::RestorePrevious
        } else if name.ends_with(RESTORE_ROLLBACK_BACKUP_SUFFIX) {
            Self::RestoreRollback
        } else {
            Self::Manual
        }
    }

    /// 是否是自动备份（超限时可被 [`enforce_backup_quota`] 自动清理的那几类）。
    #[must_use]
    pub const fn is_auto(self) -> bool {
        !matches!(self, Self::Manual)
    }
}

/// 一个备份包（设置页「备份占用」清单的一行）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupPackage {
    /// 目录名（不含路径），即 [`delete_backup_packages`] 认的名字。
    pub name: String,
    /// 种类。
    pub kind: BackupKind,
    /// 包内全部普通文件的字节数之和（递归；读不到的项跳过，符号链接不跟随、不计）。
    pub bytes: u64,
    /// 创建时间，UTC ISO 8601 毫秒形（`YYYY-MM-DDTHH:MM:SS.mmmZ`）。
    /// 依次取：包内 `manifest.json` 的 `createdAt` → 目录名里的时间戳片段 → 目录 mtime。
    pub created_at: String,
}

/// 备份占用统计（[`backup_usage`] / [`enforce_backup_quota`] 的返回）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QuotaReport {
    /// 全部备份包的字节数之和（自动清理之后）。
    pub total_bytes: u64,
    /// 上限（字节）；`0` 表示不限。
    pub cap_bytes: u64,
    /// 是否仍超上限（`cap_bytes > 0 && total_bytes > cap_bytes`）；为真时界面弹窗请用户选择删除。
    pub over_cap: bool,
    /// 本次自动清理删掉的目录名（旧 → 新）；[`backup_usage`] 恒为空。
    pub pruned: Vec<String>,
}

/// 清点到的备份包 + 它的完整路径（路径不外露，删除一律经名字比对）。
struct Scanned {
    pkg: BackupPackage,
    path: PathBuf,
}

/// 全部备份包，按 `created_at` 新 → 旧（同一时刻按目录名倒序）。
#[must_use]
pub fn list_backup_packages(user_data: &Path) -> Vec<BackupPackage> {
    scan(user_data).into_iter().map(|s| s.pkg).collect()
}

/// 只统计占用、不删（`pruned` 为空）。`cap_bytes == 0` 视为不限，`over_cap` 恒为假。
#[must_use]
pub fn backup_usage(user_data: &Path, cap_bytes: u64) -> QuotaReport {
    let total = total_bytes(&scan(user_data));
    report(total, cap_bytes, Vec::new())
}

/// 占用超上限时自动清理较旧的自动备份，返回清理后的统计。
///
/// 只在自动类（[`BackupKind::is_auto`]）里删，按创建时间**旧 → 新**逐个删，直到总量 ≤ 上限或没有可删的包；
/// 每一类最新的一份不删（另外 [`latest_pre_clear_backup`]「撤销清除」用的那份也不删，两种排序口径不一致时
/// 两份都留）；[`BackupKind::Manual`] 从不删。删除失败的包跳过并 warn，不中断，结束时重新清点一次总量。
/// `cap_bytes == 0` 视为不限：只统计、不删、`over_cap` 为假。
pub fn enforce_backup_quota(user_data: &Path, cap_bytes: u64) -> QuotaReport {
    sweep_deleting_leftovers(user_data);
    let found = scan(user_data);
    let mut total = total_bytes(&found);
    if cap_bytes == 0 || total <= cap_bytes {
        return report(total, cap_bytes, Vec::new());
    }
    let protected = protected_paths(user_data, &found);
    let mut pruned = Vec::new();
    let mut failed = false;
    // found 是新 → 旧，倒着走即旧 → 新
    for item in found.iter().rev() {
        if total <= cap_bytes {
            break;
        }
        if !item.pkg.kind.is_auto() || protected.contains(&item.path) {
            continue;
        }
        match remove_backup_dir(&item.path) {
            Ok(()) => {
                total = total.saturating_sub(item.pkg.bytes);
                pruned.push(item.pkg.name.clone());
            }
            // 清点之后被别处删掉了：占用已经不在，照减、不记进 pruned
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                total = total.saturating_sub(item.pkg.bytes);
            }
            Err(e) => {
                failed = true;
                tracing::warn!(
                    "[backup] 超出备份占用上限，自动清理 {} 失败：{e}",
                    item.path.display()
                );
            }
        }
    }
    if failed {
        // 删到一半失败的包可能已少了一部分文件：以实测为准
        total = total_bytes(&scan(user_data));
    }
    report(total, cap_bytes, pruned)
}

/// 按名删除备份包（界面超限弹窗里用户勾选的那些）。
///
/// **校验先行、全有或全无**：`names` 里任一名字为空、含 `/` / `\` / `..`、或不在当下
/// [`list_backup_packages`] 的清单里，返回 [`FsError::BackupNameRejected`]，**一个都不删**。
///
/// 校验通过后逐个经 [`remove_backup_dir`]（先改名移出清单再删，删不了时整包原样保留）删除（同名在新旧两处都有时两处都删；重复的名字只处理一次）。
/// **I/O 失败不返回 `Err`**：失败项 warn 后跳过，返回 `Ok(实际删掉的名字)`——调用方拿它与请求的
/// `names` 比对，差集即删除失败的包（可能已删掉一部分文件，重新 [`list_backup_packages`] 可见现状）。
/// 删除时目录已不存在算删掉了。
///
/// # Errors
/// 名字校验不通过时返回 [`FsError::BackupNameRejected`]（此时未删任何包）。
pub fn delete_backup_packages(user_data: &Path, names: &[String]) -> Result<Vec<String>, FsError> {
    sweep_deleting_leftovers(user_data);
    // 与 list_backup_packages 同一来源（discover_backup_dirs 只收 UTF-8 名），这里不必算体积
    let listed: Vec<(String, PathBuf)> = discover_backup_dirs(user_data)
        .into_iter()
        .filter_map(|dir| Some((dir.file_name()?.to_str()?.to_string(), dir)))
        .collect();
    for name in names {
        let reason = if name.is_empty() {
            Some("名字为空")
        } else if name.contains('/') || name.contains('\\') || name.contains("..") {
            Some("名字含路径分隔符或 ..")
        } else if !is_backup_dir_name(name) || !listed.iter().any(|(n, _)| n == name) {
            Some("不在当前备份清单里")
        } else {
            None
        };
        if let Some(reason) = reason {
            return Err(FsError::BackupNameRejected {
                name: name.clone(),
                reason,
            });
        }
    }
    let mut seen = HashSet::new();
    let mut deleted = Vec::new();
    for name in names {
        if !seen.insert(name.as_str()) {
            continue;
        }
        let mut all_gone = true;
        for (_, dir) in listed.iter().filter(|(n, _)| n == name) {
            match remove_backup_dir(dir) {
                Ok(()) => {}
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => {
                    all_gone = false;
                    tracing::warn!("[backup] 删除备份包 {} 失败：{e}", dir.display());
                }
            }
        }
        if all_gone {
            deleted.push(name.clone());
        }
    }
    Ok(deleted)
}

/// 正在删除的备份包的临时目录名前缀（不以 `hearthmate-backup-` 开头，不会被当成备份包列出或恢复）。
const DELETING_PREFIX: &str = ".hm-deleting-";

/// 删一个备份包，不留「删了一半、仍以备份包名出现」的残缺包：先在同目录原子改名为 `.hm-deleting-<名>-<纳秒>`，
/// 改名失败（Windows 上包内有文件被占用时即失败）= 一个文件都没动，原样返回错误，调用方据此报「已保留」；
/// 改名成功后整树删除，删不净的残留已不在备份清单里，下次清点时由 [`sweep_deleting_leftovers`] 补删。
fn remove_backup_dir(dir: &Path) -> io::Result<()> {
    let (Some(parent), Some(name)) = (dir.parent(), dir.file_name().and_then(|n| n.to_str()))
    else {
        return fs::remove_dir_all(dir);
    };
    let nanos = std::time::SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let tomb = parent.join(format!("{DELETING_PREFIX}{name}-{nanos}"));
    fs::rename(dir, &tomb)?;
    if let Err(e) = fs::remove_dir_all(&tomb) {
        tracing::warn!(
            "[backup] 备份包已移出清单，残留未删净 {}：{e}（下次清点补删）",
            tomb.display()
        );
    }
    Ok(())
}

/// 补删上次没删净的 `.hm-deleting-*` 残留（新版 `backups/` 与旧版 userData 根目录两处）。失败只记日志。
fn sweep_deleting_leftovers(user_data: &Path) {
    for root in [
        super::backup::backups_dir(user_data),
        user_data.to_path_buf(),
    ] {
        let Ok(entries) = fs::read_dir(&root) else {
            continue;
        };
        for entry in entries.flatten() {
            let is_tomb = entry
                .file_name()
                .to_str()
                .is_some_and(|n| n.starts_with(DELETING_PREFIX));
            if is_tomb && entry.file_type().is_ok_and(|t| t.is_dir()) {
                if let Err(e) = fs::remove_dir_all(entry.path()) {
                    tracing::warn!("[backup] 补删残留 {} 失败：{e}", entry.path().display());
                }
            }
        }
    }
}

fn report(total_bytes: u64, cap_bytes: u64, pruned: Vec<String>) -> QuotaReport {
    QuotaReport {
        total_bytes,
        cap_bytes,
        over_cap: cap_bytes > 0 && total_bytes > cap_bytes,
        pruned,
    }
}

fn total_bytes(found: &[Scanned]) -> u64 {
    found
        .iter()
        .fold(0u64, |acc, s| acc.saturating_add(s.pkg.bytes))
}

/// 自动清理不碰的包：每个自动类最新的一份（`found` 新 → 旧，首次出现即最新）+「撤销清除」用的那份。
fn protected_paths(user_data: &Path, found: &[Scanned]) -> HashSet<PathBuf> {
    let mut kinds = Vec::new();
    let mut protected = HashSet::new();
    for item in found {
        if item.pkg.kind.is_auto() && !kinds.contains(&item.pkg.kind) {
            kinds.push(item.pkg.kind);
            protected.insert(item.path.clone());
        }
    }
    if let Some(latest) = latest_pre_clear_backup(user_data) {
        protected.insert(latest);
    }
    protected
}

fn scan(user_data: &Path) -> Vec<Scanned> {
    let mut found: Vec<Scanned> = discover_backup_dirs(user_data)
        .into_iter()
        .filter_map(|path| {
            let name = path.file_name()?.to_str()?.to_string();
            let pkg = BackupPackage {
                kind: BackupKind::from_dir_name(&name),
                bytes: dir_bytes(&path),
                created_at: created_at_of(&path, &name),
                name,
            };
            Some(Scanned { pkg, path })
        })
        .collect();
    // created_at 统一成同一 ISO 形，字符串序即时间序
    found.sort_by(|a, b| {
        b.pkg
            .created_at
            .cmp(&a.pkg.created_at)
            .then_with(|| b.pkg.name.cmp(&a.pkg.name))
    });
    found
}

/// 目录内普通文件字节数之和（递归）。读不到的目录 / 项跳过；符号链接不跟随、不计。
fn dir_bytes(root: &Path) -> u64 {
    let mut total = 0u64;
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            if file_type.is_dir() {
                stack.push(entry.path());
            } else if file_type.is_file() {
                if let Ok(meta) = entry.metadata() {
                    total = total.saturating_add(meta.len());
                }
            }
        }
    }
    total
}

/// 创建时间三级回退：`manifest.json` 的 `createdAt` → 目录名时间戳 → 目录 mtime。
fn created_at_of(dir: &Path, name: &str) -> String {
    manifest_created_at(dir)
        .or_else(|| stamp_created_at(name))
        .unwrap_or_else(|| mtime_iso(dir))
}

fn manifest_created_at(dir: &Path) -> Option<String> {
    let text = fs::read_to_string(dir.join("manifest.json")).ok()?;
    let value: serde_json::Value = serde_json::from_str(&text).ok()?;
    normalize_iso(value.get("createdAt")?.as_str()?)
}

/// 还原 [`super::backup::backup_dir_stamp`]：`hearthmate-backup-2026-10-11T03-20-15-123Z-pre-clear`
/// → `2026-10-11T03:20:15.123Z`（日期之后的 `-` 依次换回 `:`、`:`、`.`）。
fn stamp_created_at(name: &str) -> Option<String> {
    let stamp = name.strip_prefix(BACKUP_DIR_PREFIX)?;
    let end = stamp.find('Z')?;
    let head = stamp.get(..=end)?;
    if !head.is_ascii() || head.len() < 20 {
        return None;
    }
    let (date, time) = head.split_at(10);
    let mut restored = String::with_capacity(head.len());
    restored.push_str(date);
    let mut dashes = 0;
    for c in time.chars() {
        if c == '-' {
            dashes += 1;
            restored.push(if dashes <= 2 { ':' } else { '.' });
        } else {
            restored.push(c);
        }
    }
    normalize_iso(&restored)
}

fn mtime_iso(dir: &Path) -> String {
    let ms = fs::metadata(dir)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .and_then(|d| i64::try_from(d.as_millis()).ok())
        .unwrap_or(0);
    iso_utc(ms)
}

/// 只认 UTC 的 `YYYY-MM-DDTHH:MM:SS[.f…]Z`，统一成毫秒形 `YYYY-MM-DDTHH:MM:SS.mmmZ`；
/// 带时区偏移或形状不对返回 `None`（交给下一级回退）。
fn normalize_iso(s: &str) -> Option<String> {
    if !s.is_ascii() || s.len() < 20 || !s.ends_with('Z') {
        return None;
    }
    let b = s.as_bytes();
    let digits = |from: usize, to: usize| b[from..to].iter().all(u8::is_ascii_digit);
    let shape = digits(0, 4)
        && b[4] == b'-'
        && digits(5, 7)
        && b[7] == b'-'
        && digits(8, 10)
        && b[10] == b'T'
        && digits(11, 13)
        && b[13] == b':'
        && digits(14, 16)
        && b[16] == b':'
        && digits(17, 19);
    if !shape {
        return None;
    }
    let rest = &s[19..s.len() - 1];
    let millis = if rest.is_empty() {
        "000".to_string()
    } else {
        let frac = rest.strip_prefix('.')?;
        if frac.is_empty() || !frac.bytes().all(|c| c.is_ascii_digit()) {
            return None;
        }
        let mut m: String = frac.chars().take(3).collect();
        while m.len() < 3 {
            m.push('0');
        }
        m
    };
    Some(format!("{}.{millis}Z", &s[..19]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fs::backup::backups_dir;

    /// 在 `parent` 下建备份包 `hearthmate-backup-<rest>`，放一个 `bytes` 字节的数据文件（不写 manifest）。
    fn make_pkg(parent: &Path, rest: &str, bytes: usize) -> PathBuf {
        let dir = parent.join(format!("{BACKUP_DIR_PREFIX}{rest}"));
        fs::create_dir_all(&dir).expect("建备份包目录");
        fs::write(dir.join("matches.json"), vec![b'x'; bytes]).expect("写数据文件");
        dir
    }

    fn names(pkgs: &[BackupPackage]) -> Vec<String> {
        pkgs.iter().map(|p| p.name.clone()).collect()
    }

    fn user_dir() -> (tempfile::TempDir, PathBuf) {
        let tmp = tempfile::tempdir().expect("临时目录");
        let user = tmp.path().join("userData");
        fs::create_dir_all(backups_dir(&user)).expect("建 backups");
        (tmp, user)
    }

    /// 四种自动后缀 + 手动（无后缀 / 认不出的后缀）。
    #[test]
    fn kinds_follow_dir_suffix() {
        let cases = [
            (
                "hearthmate-backup-2026-10-01T00-00-00-000Z",
                BackupKind::Manual,
            ),
            (
                "hearthmate-backup-2026-10-01T00-00-00-000Z-pre-clear",
                BackupKind::PreClear,
            ),
            (
                "hearthmate-backup-2026-10-01T00-00-00-000Z-pre-restore",
                BackupKind::PreRestore,
            ),
            (
                "hearthmate-backup-2026-10-01T00-00-00-000Z-restore-previous",
                BackupKind::RestorePrevious,
            ),
            (
                "hearthmate-backup-2026-10-01T00-00-00-000Z-restore-rollback",
                BackupKind::RestoreRollback,
            ),
            ("hearthmate-backup-my-copy", BackupKind::Manual),
        ];
        for (name, kind) in cases {
            assert_eq!(BackupKind::from_dir_name(name), kind, "{name}");
        }
        let auto: Vec<bool> = cases.iter().map(|(_, kind)| kind.is_auto()).collect();
        assert_eq!(auto, vec![false, true, true, true, true, false]);

        let (_tmp, user) = user_dir();
        let root = backups_dir(&user);
        for (name, _) in cases {
            let rest = name.strip_prefix(BACKUP_DIR_PREFIX).expect("前缀");
            make_pkg(&root, rest, 1);
        }
        let listed = list_backup_packages(&user);
        assert_eq!(listed.len(), cases.len());
        for (name, kind) in cases {
            let pkg = listed.iter().find(|p| p.name == name).expect("列出");
            assert_eq!(pkg.kind, kind, "{name}");
        }
    }

    /// bytes 递归统计包内全部文件（含 manifest 与子目录），与包外文件无关。
    #[test]
    fn bytes_sum_files_recursively() {
        let (_tmp, user) = user_dir();
        let dir = make_pkg(&backups_dir(&user), "2026-10-01T00-00-00-000Z", 100);
        fs::write(dir.join("manifest.json"), vec![b'{'; 20]).expect("写");
        fs::create_dir_all(dir.join("replays").join("2026")).expect("建子目录");
        fs::write(dir.join("replays").join("a.json"), vec![b'a'; 300]).expect("写");
        fs::write(
            dir.join("replays").join("2026").join("b.json"),
            vec![b'b'; 5],
        )
        .expect("写");
        fs::create_dir_all(dir.join("empty")).expect("建空目录");
        fs::write(user.join("matches.json"), vec![b'z'; 999]).expect("包外文件");
        let listed = list_backup_packages(&user);
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].bytes, 100 + 20 + 300 + 5);
        assert_eq!(backup_usage(&user, 0).total_bytes, 425);
    }

    /// created_at：manifest → 目录名时间戳 → 目录 mtime；manifest 里的值不像 UTC ISO 时落到下一级。
    #[test]
    fn created_at_falls_back_manifest_then_stamp_then_mtime() {
        let (_tmp, user) = user_dir();
        let root = backups_dir(&user);
        let with_manifest = make_pkg(&root, "2026-01-01T00-00-00-000Z", 1);
        fs::write(
            with_manifest.join("manifest.json"),
            r#"{"format":2,"createdAt":"2026-10-05T01:02:03.456Z"}"#,
        )
        .expect("写 manifest");
        let bad_manifest = make_pkg(&root, "2026-02-03T04-05-06-789Z-pre-clear", 1);
        fs::write(
            bad_manifest.join("manifest.json"),
            r#"{"createdAt":"yesterday"}"#,
        )
        .expect("写 manifest");
        make_pkg(&root, "2026-03-04T05-06-07-008Z-restore-rollback", 1);
        let no_stamp = make_pkg(&root, "my-copy", 1);

        let listed = list_backup_packages(&user);
        let created = |name: &str| {
            listed
                .iter()
                .find(|p| p.name == format!("{BACKUP_DIR_PREFIX}{name}"))
                .expect("列出")
                .created_at
                .clone()
        };
        assert_eq!(
            created("2026-01-01T00-00-00-000Z"),
            "2026-10-05T01:02:03.456Z"
        );
        assert_eq!(
            created("2026-02-03T04-05-06-789Z-pre-clear"),
            "2026-02-03T04:05:06.789Z"
        );
        assert_eq!(
            created("2026-03-04T05-06-07-008Z-restore-rollback"),
            "2026-03-04T05:06:07.008Z"
        );
        let mtime_ms = fs::metadata(&no_stamp)
            .and_then(|m| m.modified())
            .expect("mtime")
            .duration_since(UNIX_EPOCH)
            .expect("晚于 1970")
            .as_millis();
        assert_eq!(
            created("my-copy"),
            iso_utc(i64::try_from(mtime_ms).expect("毫秒"))
        );
    }

    #[test]
    fn normalize_iso_accepts_only_utc_shapes() {
        assert_eq!(
            normalize_iso("2026-10-05T01:02:03Z").as_deref(),
            Some("2026-10-05T01:02:03.000Z")
        );
        assert_eq!(
            normalize_iso("2026-10-05T01:02:03.4Z").as_deref(),
            Some("2026-10-05T01:02:03.400Z")
        );
        assert_eq!(
            normalize_iso("2026-10-05T01:02:03.123456Z").as_deref(),
            Some("2026-10-05T01:02:03.123Z")
        );
        assert_eq!(normalize_iso("2026-10-05T01:02:03+08:00"), None);
        assert_eq!(normalize_iso("2026-10-05 01:02:03.000Z"), None);
        assert_eq!(normalize_iso("2026-10-05T01:02:03.Z"), None);
    }

    /// 排序按 created_at 新 → 旧，跨新旧两处目录混排；manifest 时间可改变名字序。
    #[test]
    fn packages_sorted_newest_first() {
        let (_tmp, user) = user_dir();
        let root = backups_dir(&user);
        make_pkg(&root, "2026-10-01T00-00-00-000Z", 1);
        make_pkg(&root, "2026-10-03T00-00-00-000Z-pre-clear", 1);
        make_pkg(&user, "2026-10-02T00-00-00-000Z", 1);
        let late = make_pkg(&root, "2026-09-01T00-00-00-000Z-pre-restore", 1);
        fs::write(
            late.join("manifest.json"),
            r#"{"createdAt":"2026-10-04T00:00:00.000Z"}"#,
        )
        .expect("写 manifest");
        let listed = list_backup_packages(&user);
        assert_eq!(
            names(&listed),
            vec![
                "hearthmate-backup-2026-09-01T00-00-00-000Z-pre-restore",
                "hearthmate-backup-2026-10-03T00-00-00-000Z-pre-clear",
                "hearthmate-backup-2026-10-02T00-00-00-000Z",
                "hearthmate-backup-2026-10-01T00-00-00-000Z",
            ]
        );
    }

    /// 旧版落在 userData 根目录的备份包也列出；非前缀目录、前缀同名的文件、暂存目录不算。
    #[test]
    fn legacy_root_packages_are_listed() {
        let (_tmp, user) = user_dir();
        make_pkg(&user, "2025-01-01T00-00-00-000Z", 7);
        make_pkg(&backups_dir(&user), "2026-10-01T00-00-00-000Z", 3);
        fs::create_dir_all(user.join("not-a-backup")).expect("mkdir");
        fs::write(user.join("hearthmate-backup-file"), b"x").expect("写");
        fs::create_dir_all(user.join(".hearthmate-backup-1-2.tmp")).expect("mkdir");
        let listed = list_backup_packages(&user);
        assert_eq!(
            names(&listed),
            vec![
                "hearthmate-backup-2026-10-01T00-00-00-000Z",
                "hearthmate-backup-2025-01-01T00-00-00-000Z",
            ]
        );
        assert_eq!(listed[1].kind, BackupKind::Manual);
        assert_eq!(listed[1].bytes, 7);
        assert_eq!(backup_usage(&user, 0).total_bytes, 10);
    }

    /// 8 个包各 100 字节：手动 1 个；清除前 3 个、恢复前 2 个、两类恢复残留各 1 个。
    fn quota_fixture(user: &Path) {
        let root = backups_dir(user);
        for rest in [
            "2026-09-01T00-00-00-000Z",
            "2026-09-02T00-00-00-000Z-pre-clear",
            "2026-09-03T00-00-00-000Z-pre-restore",
            "2026-09-04T00-00-00-000Z-restore-previous",
            "2026-09-05T00-00-00-000Z-pre-clear",
            "2026-09-06T00-00-00-000Z-pre-restore",
            "2026-09-07T00-00-00-000Z-restore-rollback",
            "2026-09-08T00-00-00-000Z-pre-clear",
        ] {
            make_pkg(&root, rest, 100);
        }
    }

    fn pkg_name(rest: &str) -> String {
        format!("{BACKUP_DIR_PREFIX}{rest}")
    }

    /// 超限时按旧 → 新删自动包，删到不超限即停；每类最新一份与手动包不动。
    #[test]
    fn enforce_prunes_oldest_auto_until_under_cap() {
        let (_tmp, user) = user_dir();
        quota_fixture(&user);
        assert_eq!(backup_usage(&user, 650).total_bytes, 800);
        let report = enforce_backup_quota(&user, 650);
        assert_eq!(
            report.pruned,
            vec![
                pkg_name("2026-09-02T00-00-00-000Z-pre-clear"),
                pkg_name("2026-09-03T00-00-00-000Z-pre-restore"),
            ]
        );
        assert_eq!(report.total_bytes, 600);
        assert_eq!(report.cap_bytes, 650);
        assert!(!report.over_cap);
        let left = names(&list_backup_packages(&user));
        assert_eq!(left.len(), 6);
        assert!(!left.contains(&pkg_name("2026-09-02T00-00-00-000Z-pre-clear")));
        assert!(left.contains(&pkg_name("2026-09-05T00-00-00-000Z-pre-clear")));
        // 已不超限：再跑一次什么也不删
        assert!(enforce_backup_quota(&user, 650).pruned.is_empty());
    }

    /// 删到不超限即停：刚好删一个就够时只删最旧的那个自动包。
    #[test]
    fn enforce_stops_once_under_cap() {
        let (_tmp, user) = user_dir();
        quota_fixture(&user);
        let report = enforce_backup_quota(&user, 700);
        assert_eq!(
            report.pruned,
            vec![pkg_name("2026-09-02T00-00-00-000Z-pre-clear")]
        );
        assert_eq!(report.total_bytes, 700);
        assert!(!report.over_cap);
    }

    /// 上限很小：可删的自动包删光仍超限，`over_cap` 为真；每类最新一份与手动包都还在。
    #[test]
    fn enforce_keeps_newest_per_kind_and_manual() {
        let (_tmp, user) = user_dir();
        quota_fixture(&user);
        let report = enforce_backup_quota(&user, 100);
        assert_eq!(
            report.pruned,
            vec![
                pkg_name("2026-09-02T00-00-00-000Z-pre-clear"),
                pkg_name("2026-09-03T00-00-00-000Z-pre-restore"),
                pkg_name("2026-09-05T00-00-00-000Z-pre-clear"),
            ]
        );
        assert_eq!(report.total_bytes, 500);
        assert!(report.over_cap);
        let left = list_backup_packages(&user);
        assert_eq!(
            names(&left),
            vec![
                pkg_name("2026-09-08T00-00-00-000Z-pre-clear"),
                pkg_name("2026-09-07T00-00-00-000Z-restore-rollback"),
                pkg_name("2026-09-06T00-00-00-000Z-pre-restore"),
                pkg_name("2026-09-04T00-00-00-000Z-restore-previous"),
                pkg_name("2026-09-01T00-00-00-000Z"),
            ]
        );
    }

    /// 全是手动包：一个都不删，`over_cap` 为真（界面据此弹窗）。
    #[test]
    fn enforce_never_deletes_manual() {
        let (_tmp, user) = user_dir();
        let root = backups_dir(&user);
        make_pkg(&root, "2026-09-01T00-00-00-000Z", 100);
        make_pkg(&root, "2026-09-02T00-00-00-000Z", 100);
        make_pkg(&user, "2025-09-03T00-00-00-000Z", 100);
        let report = enforce_backup_quota(&user, 150);
        assert!(report.pruned.is_empty());
        assert_eq!(report.total_bytes, 300);
        assert!(report.over_cap);
        assert_eq!(list_backup_packages(&user).len(), 3);
        assert_eq!(backup_usage(&user, 150), report);
    }

    /// `cap_bytes == 0` 视为不限：只统计、不删、不超限。
    #[test]
    fn enforce_with_zero_cap_only_counts() {
        let (_tmp, user) = user_dir();
        quota_fixture(&user);
        let report = enforce_backup_quota(&user, 0);
        assert_eq!(
            report,
            QuotaReport {
                total_bytes: 800,
                cap_bytes: 0,
                over_cap: false,
                pruned: Vec::new(),
            }
        );
        assert_eq!(list_backup_packages(&user).len(), 8);
    }

    /// 按名删除：新旧两处的包都能删；返回实际删掉的名字。
    #[test]
    fn delete_removes_listed_packages() {
        let (_tmp, user) = user_dir();
        let new_pkg = make_pkg(&backups_dir(&user), "2026-10-01T00-00-00-000Z", 1);
        let old_pkg = make_pkg(&user, "2025-10-01T00-00-00-000Z", 1);
        let keep = make_pkg(&backups_dir(&user), "2026-10-02T00-00-00-000Z", 1);
        let req = vec![
            pkg_name("2026-10-01T00-00-00-000Z"),
            pkg_name("2025-10-01T00-00-00-000Z"),
            pkg_name("2026-10-01T00-00-00-000Z"),
        ];
        let deleted = delete_backup_packages(&user, &req).expect("删除");
        assert_eq!(
            deleted,
            vec![
                pkg_name("2026-10-01T00-00-00-000Z"),
                pkg_name("2025-10-01T00-00-00-000Z"),
            ]
        );
        assert!(!new_pkg.exists());
        assert!(!old_pkg.exists());
        assert!(keep.exists());
    }

    /// 删除先改名再删：删完不留 `hearthmate-backup-*`，也不留 `.hm-deleting-*`；上次残留的 `.hm-deleting-*`
    /// 在下一次删除 / 清点时补删，且残留从不出现在备份清单里。
    #[test]
    fn delete_renames_away_before_removing_and_sweeps_leftovers() {
        let (_tmp, user) = user_dir();
        let pkg = make_pkg(&backups_dir(&user), "2026-10-01T00-00-00-000Z", 1);
        let leftover =
            backups_dir(&user).join(format!("{DELETING_PREFIX}{BACKUP_DIR_PREFIX}old-1"));
        fs::create_dir_all(&leftover).expect("建残留");
        fs::write(leftover.join("matches.json"), b"x").expect("写残留");
        assert!(
            names(&list_backup_packages(&user))
                .iter()
                .all(|n| !n.starts_with(DELETING_PREFIX)),
            "残留不进清单"
        );
        let deleted =
            delete_backup_packages(&user, &[pkg_name("2026-10-01T00-00-00-000Z")]).expect("删除");
        assert_eq!(deleted, vec![pkg_name("2026-10-01T00-00-00-000Z")]);
        assert!(!pkg.exists());
        assert!(!leftover.exists(), "上次的残留已补删");
        let rest: Vec<_> = fs::read_dir(backups_dir(&user))
            .expect("读 backups")
            .flatten()
            .map(|e| e.file_name())
            .collect();
        assert!(rest.is_empty(), "不留任何临时目录：{rest:?}");
    }

    /// 自动清理同样经改名删除，并顺带补删残留。
    #[test]
    fn enforce_sweeps_deleting_leftovers() {
        let (_tmp, user) = user_dir();
        let leftover = user.join(format!("{DELETING_PREFIX}x"));
        fs::create_dir_all(&leftover).expect("建残留");
        let _ = enforce_backup_quota(&user, 1);
        assert!(!leftover.exists());
    }

    /// 路径穿越 / 分隔符 / 空名 / 不在清单的名字一律拒绝，且整批一个都不删。
    #[test]
    fn delete_rejects_traversal_and_unknown_names() {
        let (_tmp, user) = user_dir();
        let pkg = make_pkg(&backups_dir(&user), "2026-10-01T00-00-00-000Z", 1);
        let outside = user.join("settings.json");
        fs::write(&outside, b"{}").expect("写");
        let valid = pkg_name("2026-10-01T00-00-00-000Z");
        for bad in [
            String::new(),
            "../settings.json".to_string(),
            "backups/hearthmate-backup-2026-10-01T00-00-00-000Z".to_string(),
            "backups\\hearthmate-backup-2026-10-01T00-00-00-000Z".to_string(),
            "hearthmate-backup-..".to_string(),
            "..".to_string(),
            "settings.json".to_string(),
            "backups".to_string(),
            pkg_name("2099-01-01T00-00-00-000Z"),
        ] {
            let err =
                delete_backup_packages(&user, &[valid.clone(), bad.clone()]).expect_err("应拒绝");
            assert!(
                matches!(&err, FsError::BackupNameRejected { name, .. } if *name == bad),
                "{bad:?}: {err}"
            );
            assert!(pkg.exists(), "校验失败时不删任何包：{bad:?}");
        }
        assert!(outside.exists());
        assert!(backups_dir(&user).is_dir());
    }

    /// 自动清理不碰「撤销清除」用的那份（latest_pre_clear_backup 认带 manifest 的、按名字序最新的一份）。
    #[test]
    fn enforce_keeps_undo_clear_backup() {
        let (_tmp, user) = user_dir();
        let root = backups_dir(&user);
        // 名字序最新、带 manifest：撤销清除取它
        let undo = make_pkg(&root, "2026-09-10T00-00-00-000Z-pre-clear", 100);
        fs::write(
            undo.join("manifest.json"),
            r#"{"createdAt":"2026-09-01T00:00:00.000Z"}"#,
        )
        .expect("写 manifest");
        // created_at 更新但不带 manifest：按 created_at 是「本类最新」
        make_pkg(&root, "2026-09-05T00-00-00-000Z-pre-clear", 100);
        make_pkg(&root, "2026-09-03T00-00-00-000Z-pre-clear", 100);
        let report = enforce_backup_quota(&user, 1);
        assert_eq!(
            report.pruned,
            vec![pkg_name("2026-09-03T00-00-00-000Z-pre-clear")]
        );
        assert!(undo.exists());
        assert!(report.over_cap);
    }
}
