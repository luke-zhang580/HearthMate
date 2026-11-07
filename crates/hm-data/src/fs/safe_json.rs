//! 安全读 JSON（TS：`archive/electron-ts:src/main/fsSafe.ts` 的 `readJsonSafe` / `readJsonArraySafe` /
//! `readJsonObjectSafe` / `backupCorrupt` / `copyCorrupt` / `pruneCorruptBackups`）。
//!
//! # 三条失败路径，三种处置
//!
//! | 情况 | 磁盘动作 | [`JsonCorruptInfo::kind`] | 调用方 |
//! | --- | --- | --- | --- |
//! | 文件不存在 | 无 | 无 | 首次使用，用 fallback |
//! | I/O 读失败（EACCES / EIO / EISDIR） | **保留原文件** | 无（走 `read_error`） | 本次启动拒写 |
//! | JSON 解析失败 / 根形状不符 | 原文件 **改名** 为 `<file>.corrupt-<ts>` 让位 | `Parse` / `Shape` | 备份缺省 → 拒写 |
//! | 根合法但部分元素通不过清洗 | 原文件 **复制** 一份为 `<file>.corrupt-<ts>` 后原位保留；`rewrite` 时再用清洗结果原子重写 | `Elements` | 备份缺省或要求重写却没重写 → 拒写 |
//! | 含非法 UTF-8（有损解码后 JSON 合法） | 原文件 **复制** 一份为 `<file>.corrupt-<ts>` 后原位保留 | `Encoding` | 备份缺省 → 拒写 |
//!
//! 「拒写」的含义见 `matches::store::MatchStore::snapshot_unprotected` 与
//! `arena::store::ArenaStore`：磁盘上可能还有内存里没有、也没有备份的历史，
//! 此时任何覆盖写都是不可逆的数据丢失。
//!
//! 同一目标的 `.corrupt-<ts>` 只保留最新 [`CORRUPT_BACKUP_KEEP`] 份（TS L-27）。
//!
//! # TS → Rust 对应表
//!
//! | TS | Rust |
//! | --- | --- |
//! | `readJsonArraySafe(file, [], onReadError, {element, rewrite, indent, onCorrupt})` | [`read_json_array_safe`] |
//! | `readJsonObjectSafe(file, {}, onReadError, {onCorrupt})` | [`read_json_object_safe`] |
//! | `JsonCorruptInfo` | [`JsonCorruptInfo`] |
//! | `pruneCorruptBackups(file, keep)` | [`prune_corrupt_backups`] |
//! | `CORRUPT_BACKUP_KEEP` | [`CORRUPT_BACKUP_KEEP`] |

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::{Map, Value};

use super::atomic::{
    parent_dir, read_text_file_with_retry, remove_file_logged, write_json_atomic,
    AtomicWriteOptions,
};
use crate::clock::Clock;

/// 同一目标最多保留的 `.corrupt-*` 备份数；超出删最旧（TS `CORRUPT_BACKUP_KEEP`）。
pub const CORRUPT_BACKUP_KEEP: usize = 5;

/// 内容损坏的类别（TS `JsonCorruptInfo.kind`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JsonCorruptKind {
    /// JSON 解析失败——原文件已改名让位。
    Parse,
    /// 根形状不符（数组读到对象 / 对象读到数组）——原文件已改名让位。
    Shape,
    /// 根合法但部分元素通不过清洗——原文件复制备份后原位保留。
    Elements,
    /// 文件含非法 UTF-8、已有损解码（CR-31）——原文件复制备份后原位保留；
    /// 有备份即可正常运行（后续落盘写的是替换字符，原始字节在备份里）。
    Encoding,
}

/// 内容损坏的结构化信息（TS `JsonCorruptInfo`，规格 D-02 / D-09）。
#[derive(Debug, Clone)]
pub struct JsonCorruptInfo {
    /// 哪一类损坏。
    pub kind: JsonCorruptKind,
    /// 备份文件路径；`None` 表示**没有任何副本**，调用方必须进入拒写模式。
    pub backup: Option<PathBuf>,
    /// 元素级损坏：丢弃条数。
    pub dropped: Option<usize>,
    /// 元素级损坏：原始总条数。
    pub total: Option<usize>,
    /// 元素级损坏：是否已用清洗结果原子重写原文件。
    pub rewritten: bool,
}

impl JsonCorruptInfo {
    fn root(kind: JsonCorruptKind, backup: Option<PathBuf>) -> Self {
        Self {
            kind,
            backup,
            dropped: None,
            total: None,
            rewritten: false,
        }
    }
}

/// 安全读的结果（TS 里是三个回调，这里收成一个返回值）。
#[derive(Debug)]
pub struct SafeRead<T> {
    /// 读到的（已清洗的）值；任何失败路径都退化为 fallback。
    pub value: T,
    /// I/O 读失败的错误信息；有值即「保留了原文件，本次启动拒写」。
    pub read_error: Option<io::Error>,
    /// 内容损坏信息；`None` 表示内容没问题。
    pub corrupt: Option<JsonCorruptInfo>,
}

/// [`read_json_array_safe`] 的元素级清洗选项（TS `ReadJsonArrayOptions`）。
#[derive(Debug, Clone)]
pub struct ArrayReadOptions {
    /// 备份成功后是否用清洗结果重写原文件（TS 缺省 false）。
    pub rewrite: bool,
    /// 重写时的 `JSON.stringify` 缩进（TS `indent`）。
    pub indent: Option<usize>,
    /// `.corrupt-<ts>` 文件名里的时间戳来源。
    pub clock: Clock,
}

impl Default for ArrayReadOptions {
    fn default() -> Self {
        Self {
            rewrite: false,
            indent: None,
            clock: Clock::System,
        }
    }
}

/// 读根级 JSON 值：不存在 / I/O 失败 / 解析失败 / 形状不符都退回 `None`。
///
/// `is_valid` 判定根形状；不符即按 [`JsonCorruptKind::Shape`] 改名备份。
/// 返回值的第二项：文件含非法 UTF-8、按有损解码读出（CR-31），调用方据此留底。
fn read_json_root(
    file: &Path,
    is_valid: impl Fn(&Value) -> bool,
    clock: &Clock,
) -> (SafeRead<Option<Value>>, bool) {
    if !file.exists() {
        return (
            SafeRead {
                value: None,
                read_error: None,
                corrupt: None,
            },
            false,
        );
    }
    let (text, lossy) = match read_text_file_with_retry(file) {
        Ok(read) => (read.text, read.lossy),
        Err(error) => {
            // I/O 故障不等于内容损坏；保留原文件，后续启动仍可恢复。
            // （ENOENT 在 exists() 与读之间被删掉也走这里，与 TS 一致地视为读失败。）
            return (
                SafeRead {
                    value: None,
                    read_error: Some(error),
                    corrupt: None,
                },
                false,
            );
        }
    };
    let parsed: Value = match serde_json::from_str(&text) {
        Ok(v) => v,
        Err(_) => {
            let backup = backup_corrupt(file, clock);
            return (
                SafeRead {
                    value: None,
                    read_error: None,
                    corrupt: Some(JsonCorruptInfo::root(JsonCorruptKind::Parse, backup)),
                },
                false,
            );
        }
    };
    if is_valid(&parsed) {
        return (
            SafeRead {
                value: Some(parsed),
                read_error: None,
                corrupt: None,
            },
            lossy,
        );
    }
    let backup = backup_corrupt(file, clock);
    (
        SafeRead {
            value: None,
            read_error: None,
            corrupt: Some(JsonCorruptInfo::root(JsonCorruptKind::Shape, backup)),
        },
        false,
    )
}

/// 有损解码读出的内容：复制留底并报 [`JsonCorruptKind::Encoding`]。
fn encoding_corrupt(file: &Path, clock: &Clock) -> JsonCorruptInfo {
    JsonCorruptInfo::root(JsonCorruptKind::Encoding, copy_corrupt(file, clock))
}

/// 安全读取 JSON 数组并逐元素清洗（TS `readJsonArraySafe`）。
///
/// `element` 返回 `None` 的元素视为损坏元素（D-02）。有任何元素被丢弃时：
/// 先把原文件**复制**为 `.corrupt-<ts>`，再按 `opts.rewrite` 决定是否用清洗后的数组
/// 原子重写原文件。复制失败时不重写（原文件原样保留），`backup` 缺省，
/// 由调用方进入拒写模式。
///
/// 与 TS 的一处刻意对齐：**根级失败（不存在 / 读失败 / 解析失败 / 形状不符）时
/// 不走元素清洗**（TS 用 `raw === fallback` 的身份比较表达同一件事）。
pub fn read_json_array_safe<T, F>(
    file: &Path,
    opts: &ArrayReadOptions,
    element: F,
) -> SafeRead<Vec<T>>
where
    T: Serialize,
    F: Fn(&Value) -> Option<T>,
{
    let (root, lossy) = read_json_root(file, |v| v.is_array(), &opts.clock);
    let Some(Value::Array(raw)) = root.value else {
        return SafeRead {
            value: Vec::new(),
            read_error: root.read_error,
            corrupt: root.corrupt,
        };
    };
    let total = raw.len();
    let mut kept = Vec::with_capacity(total);
    let mut dropped = 0usize;
    for item in &raw {
        match element(item) {
            Some(clean) => kept.push(clean),
            None => dropped += 1,
        }
    }
    if dropped == 0 {
        return SafeRead {
            value: kept,
            read_error: None,
            corrupt: lossy.then(|| encoding_corrupt(file, &opts.clock)),
        };
    }
    // 元素级损坏同时含非法 UTF-8：下面那份复制备份已经留了原始字节，按 Elements 报即可
    let backup = copy_corrupt(file, &opts.clock);
    let mut rewritten = false;
    if backup.is_some() && opts.rewrite {
        // 重写失败：原文件仍在（原子写失败不破坏目标），调用方按未重写处理。
        rewritten =
            write_json_atomic(file, &kept, opts.indent, AtomicWriteOptions::durable()).is_ok();
    }
    SafeRead {
        value: kept,
        read_error: None,
        corrupt: Some(JsonCorruptInfo {
            kind: JsonCorruptKind::Elements,
            backup,
            dropped: Some(dropped),
            total: Some(total),
            rewritten,
        }),
    }
}

/// 安全读取 JSON 对象（TS `readJsonObjectSafe`）：根为 null / 数组 / 非对象视为损坏。
pub fn read_json_object_safe(file: &Path, clock: &Clock) -> SafeRead<Map<String, Value>> {
    read_json_object_safe_with(file, clock, |_| true)
}

/// 同 [`read_json_object_safe`]，根对象还须通过 `accept`（例如版本号必须是当前版本）：通不过与根不是对象
/// 一样按 [`JsonCorruptKind::Shape`] 改名备份，含非法 UTF-8 时也只改名、不另复制。
pub fn read_json_object_safe_with(
    file: &Path,
    clock: &Clock,
    accept: impl Fn(&Map<String, Value>) -> bool,
) -> SafeRead<Map<String, Value>> {
    let (root, lossy) = read_json_root(file, |v| v.as_object().is_some_and(&accept), clock);
    let value = match root.value {
        Some(Value::Object(map)) => map,
        _ => Map::new(),
    };
    let corrupt = root
        .corrupt
        .or_else(|| lossy.then(|| encoding_corrupt(file, clock)));
    SafeRead {
        value,
        read_error: root.read_error,
        corrupt,
    }
}

fn corrupt_backup_name(file: &Path, clock: &Clock) -> PathBuf {
    let mut name = file.as_os_str().to_os_string();
    name.push(format!(".corrupt-{}", clock.now_ms()));
    PathBuf::from(name)
}

/// 改名备份（根级损坏：原文件不可用，让位给后续原子写）；成功返回备份路径。
///
/// 备份失败不应阻断主流程；调用方据 `None` 进入拒写模式。
#[must_use]
pub fn backup_corrupt(file: &Path, clock: &Clock) -> Option<PathBuf> {
    if !file.exists() {
        return None;
    }
    let dest = corrupt_backup_name(file, clock);
    fs::rename(file, &dest).ok()?;
    let _ = prune_corrupt_backups(file, CORRUPT_BACKUP_KEEP);
    Some(dest)
}

/// 复制备份（元素级损坏 / 非法 UTF-8：原文件原位保留）；成功返回备份路径。
///
/// 与 TS 的 `COPYFILE_EXCL` 同语义：目标已存在即失败，不覆盖既有备份。
///
/// A3-05：最新一份 `.corrupt-*` 与当前文件**字节相同**时直接复用它，不再新复制。
/// 有损读 / 元素级损坏不重写原文件的存储（`decks.json` / `arena.json`，以及还没攒够
/// WAL 触发压缩的 `matches.json`）每次启动都会走到这里；旧实现每次复制一份、只留 5 份，
/// 连开 6 次就把更早那份内容不同的坏档备份（往往是唯一的历史）修剪掉。
#[must_use]
pub fn copy_corrupt(file: &Path, clock: &Clock) -> Option<PathBuf> {
    if !file.exists() {
        return None;
    }
    if let Some(same) = latest_identical_corrupt_backup(file) {
        return Some(same);
    }
    let dest = corrupt_backup_name(file, clock);
    copy_exclusive(file, &dest).ok()?;
    let _ = prune_corrupt_backups(file, CORRUPT_BACKUP_KEEP);
    Some(dest)
}

/// 最新一份 `<file>.corrupt-<ts>`；与 `file` 字节完全相同才返回。
fn latest_identical_corrupt_backup(file: &Path) -> Option<PathBuf> {
    let dir = parent_dir(file);
    let base = file.file_name()?.to_str()?;
    let prefix = format!("{base}.corrupt-");
    let newest = fs::read_dir(&dir)
        .ok()?
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_str()?.to_string();
            let ts = name.strip_prefix(&prefix)?.parse::<u128>().ok()?;
            Some((ts, name))
        })
        .max()?;
    let candidate = dir.join(newest.1);
    let same_len = fs::metadata(&candidate).ok()?.len() == fs::metadata(file).ok()?.len();
    (same_len && fs::read(&candidate).ok()? == fs::read(file).ok()?).then_some(candidate)
}

/// `copyFileSync(src, dest, COPYFILE_EXCL)`：dest 已存在即 `AlreadyExists`。
///
/// # Errors
/// 读源 / 建目标 / 写入任一失败。
pub fn copy_exclusive(src: &Path, dest: &Path) -> Result<(), io::Error> {
    use std::io::Write;
    let data = fs::read(src)?;
    let mut out = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(dest)?;
    out.write_all(&data)?;
    Ok(())
}

/// 同一目标的 `.corrupt-<ts>` 只保留最新 `keep` 份（TS `pruneCorruptBackups`）。返回删除的文件名。
#[must_use]
pub fn prune_corrupt_backups(file: &Path, keep: usize) -> Vec<String> {
    let mut removed = Vec::new();
    let dir = parent_dir(file);
    let Some(base) = file.file_name().and_then(|n| n.to_str()) else {
        return removed;
    };
    let prefix = format!("{base}.corrupt-");
    let Ok(entries) = fs::read_dir(&dir) else {
        return removed;
    };
    let mut backups: Vec<(u128, String)> = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        let Some(stamp) = name.strip_prefix(&prefix) else {
            continue;
        };
        // TS: /^\d+$/ —— 只认纯数字时间戳，别的后缀不算备份
        let Ok(ts) = stamp.parse::<u128>() else {
            continue;
        };
        if stamp.is_empty() {
            continue;
        }
        backups.push((ts, name.to_string()));
    }
    backups.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    let mut idx = 0usize;
    while backups.len() - idx > keep {
        let (_, name) = &backups[idx];
        if remove_file_logged(&dir.join(name), "[fs] 轮转删除旧的损坏留底") {
            removed.push(name.clone());
        }
        idx += 1;
    }
    removed
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn num(v: &Value) -> Option<i64> {
        v.as_i64()
    }

    #[test]
    fn missing_file_is_not_corrupt() {
        let dir = tempfile::tempdir().expect("临时目录");
        let out = read_json_array_safe(
            &dir.path().join("nope.json"),
            &ArrayReadOptions::default(),
            num,
        );
        assert!(out.value.is_empty());
        assert!(out.read_error.is_none());
        assert!(out.corrupt.is_none());
    }

    #[test]
    fn root_parse_failure_renames_original() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("a.json");
        fs::write(&file, b"{ not json").expect("写");
        let out = read_json_array_safe(&file, &ArrayReadOptions::default(), num);
        assert!(out.value.is_empty());
        let info = out.corrupt.expect("应判损坏");
        assert_eq!(info.kind, JsonCorruptKind::Parse);
        assert!(info.backup.is_some(), "根级损坏必须改名备份");
        assert!(!file.exists(), "原文件应已让位");
    }

    #[test]
    fn root_shape_failure_renames_original() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("a.json");
        fs::write(&file, b"{\"a\":1}").expect("写");
        let out = read_json_array_safe(&file, &ArrayReadOptions::default(), num);
        let info = out.corrupt.expect("应判损坏");
        assert_eq!(info.kind, JsonCorruptKind::Shape);
    }

    #[test]
    fn element_corruption_copies_and_rewrites() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("a.json");
        fs::write(&file, json!([1, "x", 2, null]).to_string()).expect("写");
        let out = read_json_array_safe(
            &file,
            &ArrayReadOptions {
                rewrite: true,
                indent: Some(1),
                clock: Clock::Fixed(42),
            },
            num,
        );
        assert_eq!(out.value, vec![1, 2]);
        let info = out.corrupt.expect("应判元素级损坏");
        assert_eq!(info.kind, JsonCorruptKind::Elements);
        assert_eq!(info.dropped, Some(2));
        assert_eq!(info.total, Some(4));
        assert!(info.rewritten);
        assert_eq!(
            fs::read_to_string(&file).expect("读回"),
            "[\n 1,\n 2\n]",
            "重写必须用清洗后的数组与指定缩进"
        );
        let backup = info.backup.expect("元素级损坏必须复制备份");
        assert!(backup.exists(), "复制备份须原位保留");
        assert_eq!(
            backup.file_name().and_then(|n| n.to_str()),
            Some("a.json.corrupt-42")
        );
    }

    /// A3-05：同一份坏档连开多次只留一份备份，更早那份内容不同的备份不被挤掉。
    /// 旧实现每次启动复制一份、只留 5 份：连开 6 次后唯一的历史坏档被修剪。
    #[test]
    fn repeated_lossy_reads_reuse_identical_backup_and_keep_older_distinct_one() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("a.json");
        let older = dir.path().join("a.json.corrupt-1600000000000");
        fs::write(&older, b"[1, \"only-copy\"").expect("写旧备份");
        let mut body = b"[1, \"".to_vec();
        body.extend_from_slice(&[0xd5, 0xc5]); // GBK
        body.extend_from_slice(b"\"]");
        fs::write(&file, &body).expect("写");
        let mut backups = Vec::new();
        for i in 0..6i64 {
            let out = read_json_array_safe(
                &file,
                &ArrayReadOptions {
                    rewrite: false,
                    indent: None,
                    clock: Clock::Fixed(1_700_000_000_000 + i * 60_000),
                },
                |v: &Value| Some(v.clone()),
            );
            let info = out.corrupt.expect("非法 UTF-8 要报");
            assert_eq!(info.kind, JsonCorruptKind::Encoding);
            backups.push(info.backup.expect("有备份"));
        }
        assert!(older.exists(), "更早的、内容不同的备份不得被挤掉");
        assert!(
            backups.windows(2).all(|w| w[0] == w[1]),
            "同一份坏档复用同一个备份：{backups:?}"
        );
        assert_eq!(fs::read(&backups[0]).expect("读备份"), body);
        // 内容变了（又被改坏一次）才另起一份
        fs::write(&file, b"[2, \"\xff\"]").expect("写");
        let out = read_json_array_safe(
            &file,
            &ArrayReadOptions {
                rewrite: false,
                indent: None,
                clock: Clock::Fixed(1_800_000_000_000),
            },
            |v: &Value| Some(v.clone()),
        );
        assert_ne!(out.corrupt.and_then(|c| c.backup), Some(backups[0].clone()));
    }

    /// 根对象通不过 `accept`：与根不是对象一样改名备份（Shape）、值退回空对象，含非法 UTF-8 时也不另复制；
    /// 通过 `accept` 的有损读入照常复制留底（Encoding），原文件原位保留。
    #[test]
    fn object_rejected_by_accept_is_renamed_as_shape() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("a.json");
        let v2 = |m: &Map<String, Value>| m.get("v") == Some(&json!(2));
        for body in [b"{\"v\":1}".to_vec(), b"{\"v\":1,\"s\":\"\xff\"}".to_vec()] {
            fs::write(&file, &body).expect("写");
            let out = read_json_object_safe_with(&file, &Clock::Fixed(42), v2);
            assert!(out.value.is_empty());
            let info = out.corrupt.expect("应判损坏");
            assert_eq!(info.kind, JsonCorruptKind::Shape);
            let backup = info.backup.expect("改名备份");
            assert_eq!(fs::read(&backup).expect("读备份"), body);
            assert!(!file.exists(), "原文件应已让位");
            fs::remove_file(&backup).expect("清掉备份");
        }
        let body = b"{\"v\":2,\"s\":\"\xff\"}".to_vec();
        fs::write(&file, &body).expect("写");
        let out = read_json_object_safe_with(&file, &Clock::Fixed(43), v2);
        assert_eq!(out.value.get("v"), Some(&json!(2)));
        let info = out.corrupt.expect("非法 UTF-8 要报");
        assert_eq!(info.kind, JsonCorruptKind::Encoding);
        assert_eq!(
            fs::read(info.backup.expect("复制备份")).expect("读备份"),
            body
        );
        assert!(file.exists(), "原文件原位保留");
    }

    #[test]
    fn prune_keeps_newest() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("a.json");
        for ts in [1u32, 2, 3, 4, 5, 6, 7] {
            fs::write(dir.path().join(format!("a.json.corrupt-{ts}")), b"x").expect("写");
        }
        fs::write(dir.path().join("a.json.corrupt-notanumber"), b"x").expect("写");
        let removed = prune_corrupt_backups(&file, 5);
        assert_eq!(removed, vec!["a.json.corrupt-1", "a.json.corrupt-2"]);
        assert!(dir.path().join("a.json.corrupt-7").exists());
        assert!(
            dir.path().join("a.json.corrupt-notanumber").exists(),
            "非数字后缀不算备份，不得误删"
        );
    }
}
