//! 战绩归档与按月索引（TS：`archive/electron-ts:src/main/stats.ts` 的 `matchArchivePath` /
//! `appendMatchArchive` / `readMatchArchive` / `decodeArchiveIndex` / `archiveIndexFrom`）。
//!
//! # 文件与字节
//!
//! ```text
//! matches.archive.jsonl         只追加；每条一行紧凑 JSON + '\n'
//!                               每个**批次**前再加一个 '\n'（仅当文件已非空），
//!                               把上次崩溃可能留下的半行隔离成独立的坏行
//! matches.archive.index.json    {"v":1,"size":<归档文件字节数>,"total":<条数>,
//!                                "months":{"2026-01":{"w":…,"l":…,"tied":…,"total":…}}}
//! ```
//!
//! **`size` 就是指纹**：归档是 append-only 的，字节数不变即内容不变，索引可直接复用，
//! 不必为了一个「共几局」把整份 JSONL 重读一遍。`clearAll` 把归档截成 0 字节，
//! size 同样变化，不存在「清空后还报旧数字」。
//!
//! 路径派生（大小写不敏感地去掉末尾扩展名，与 TS 的正则一致）：
//!
//! | 输入 | 输出 |
//! | --- | --- |
//! | `matches.json` | `matches.archive.jsonl` |
//! | `matches.archive.jsonl` | `matches.archive.index.json` |
//! | `matches.archive.jsonl` + ts | `matches.archive.pre-clear-<ts>.jsonl` |

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use hm_core::types::{MatchRecord, MatchSummaryBucket};
use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::record::{match_month_key, sanitize_match_record};
use crate::clock::LocalTz;
use crate::fs::FsError;

/// 归档索引格式版本；口径变化时 +1，旧索引直接重建（TS `MATCH_ARCHIVE_INDEX_VERSION`）。
pub const MATCH_ARCHIVE_INDEX_VERSION: i64 = 1;

/// 去掉末尾扩展名（大小写不敏感），对应 TS 的 `.replace(/\.json$/i, '')`。
fn strip_ext_ci(path: &str, ext: &str) -> String {
    if path.len() >= ext.len() && path[path.len() - ext.len()..].eq_ignore_ascii_case(ext) {
        path[..path.len() - ext.len()].to_string()
    } else {
        path.to_string()
    }
}

/// `matches.json` → `matches.archive.jsonl`（TS `matchArchivePath`）。
#[must_use]
pub fn match_archive_path(file: &Path) -> PathBuf {
    let text = file.to_string_lossy();
    PathBuf::from(format!("{}.archive.jsonl", strip_ext_ci(&text, ".json")))
}

/// `matches.archive.jsonl` → `matches.archive.index.json`（TS `matchArchiveIndexPath`，规格 D4）。
#[must_use]
pub fn match_archive_index_path(archive_file: &Path) -> PathBuf {
    let text = archive_file.to_string_lossy();
    PathBuf::from(format!("{}.index.json", strip_ext_ci(&text, ".jsonl")))
}

/// 归档的清除前备份（TS `matchArchivePreClearPath`，规格 P2-19）。
#[must_use]
pub fn match_archive_pre_clear_path(archive_file: &Path, now_ms: i64) -> PathBuf {
    let text = archive_file.to_string_lossy();
    PathBuf::from(format!(
        "{}.pre-clear-{now_ms}.jsonl",
        strip_ext_ci(&text, ".jsonl")
    ))
}

/// `pending-matches.json` → `pending-matches.pre-clear-<ts>.json`（TS `matchPendingPreClearPath`）。
#[must_use]
pub fn match_pending_pre_clear_path(pending_file: &Path, now_ms: i64) -> PathBuf {
    let dir = crate::fs::atomic::parent_dir(pending_file);
    let base = pending_file
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    dir.join(format!(
        "{}.pre-clear-{now_ms}.json",
        strip_ext_ci(&base, ".json")
    ))
}

/// 归档按月聚合索引（TS `MatchArchiveIndex`，规格 D4）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MatchArchiveIndex {
    /// 格式版本。
    pub v: i64,
    /// 生成该索引时归档文件的字节数——**即内容指纹**。
    pub size: u64,
    /// 归档条数。
    pub total: i64,
    /// 按月胜负。
    pub months: IndexMap<String, MatchSummaryBucket>,
}

impl MatchArchiveIndex {
    /// 空索引（TS `emptyArchiveIndex`）。
    #[must_use]
    pub fn empty() -> Self {
        Self {
            v: MATCH_ARCHIVE_INDEX_VERSION,
            size: 0,
            total: 0,
            months: IndexMap::new(),
        }
    }
}

/// 把一条结果记进胜负桶（TS `addSummaryResult`）。
pub(crate) fn add_summary_result(bucket: &mut MatchSummaryBucket, result: &str) {
    bucket.total += 1;
    match result {
        "WON" => bucket.w += 1,
        "LOST" => bucket.l += 1,
        "TIED" => bucket.tied += 1,
        _ => {}
    }
}

/// 索引反序列化（TS `decodeArchiveIndex`）：版本 / 字段不符一律当缺失（重建成本只是一次顺序读）。
#[must_use]
pub fn decode_archive_index(text: &str) -> Option<MatchArchiveIndex> {
    let parsed: Value = serde_json::from_str(text).ok()?;
    let obj = parsed.as_object()?;
    if obj.get("v").and_then(Value::as_i64) != Some(MATCH_ARCHIVE_INDEX_VERSION) {
        return None;
    }
    let size = obj
        .get("size")
        .and_then(Value::as_f64)
        .filter(|n| n.is_finite() && *n >= 0.0)? as u64;
    let total = obj
        .get("total")
        .and_then(Value::as_f64)
        .filter(|n| n.is_finite() && *n >= 0.0)? as i64;
    let raw_months = obj.get("months")?.as_object()?;
    let mut months = IndexMap::new();
    for (key, value) in raw_months {
        // /^\d{4}-\d{2}$/
        let bytes = key.as_bytes();
        let shaped = bytes.len() == 7
            && bytes[..4].iter().all(u8::is_ascii_digit)
            && bytes[4] == b'-'
            && bytes[5..].iter().all(u8::is_ascii_digit);
        if !shaped {
            return None;
        }
        let bucket = value.as_object()?;
        let field = |name: &str| -> Option<i64> {
            bucket
                .get(name)
                .and_then(Value::as_f64)
                .filter(|n| n.is_finite())
                .map(|n| n as i64)
        };
        months.insert(
            key.clone(),
            MatchSummaryBucket {
                w: field("w")?,
                l: field("l")?,
                tied: field("tied")?,
                total: field("total")?,
            },
        );
    }
    Some(MatchArchiveIndex {
        v: MATCH_ARCHIVE_INDEX_VERSION,
        size,
        total,
        months,
    })
}

/// 由归档记录算按月聚合（TS `archiveIndexFrom`）：索引重建与测试共用。
#[must_use]
pub fn archive_index_from(records: &[MatchRecord], size: u64, tz: LocalTz) -> MatchArchiveIndex {
    let mut months: IndexMap<String, MatchSummaryBucket> = IndexMap::new();
    for rec in records {
        let key = match_month_key(rec.ts, tz);
        add_summary_result(months.entry(key).or_default(), &rec.result);
    }
    MatchArchiveIndex {
        v: MATCH_ARCHIVE_INDEX_VERSION,
        size,
        total: records.len() as i64,
        months,
    }
}

/// 追加归档（TS `appendMatchArchive`，规格 D-01）：一次 `O_APPEND` 写入 + fsync。
///
/// 批次前置换行隔离上次崩溃可能留下的半行（JSONL 读取方跳过空行即可）。
/// **返回 `Err` 表示未写入，调用方不得裁剪。**
///
/// # Errors
/// 建目录 / 打开 / 写入 / fsync 任一失败。
pub fn append_match_archive(file: &Path, records: &[MatchRecord]) -> Result<(), FsError> {
    if records.is_empty() {
        return Ok(());
    }
    let dir = crate::fs::atomic::parent_dir(file);
    fs::create_dir_all(&dir).map_err(|e| FsError::io("mkdir", &dir, e))?;
    let mut handle = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(file)
        .map_err(|e| FsError::io("open", file, e))?;
    let size = handle
        .metadata()
        .map_err(|e| FsError::io("fstat", file, e))?
        .len();
    let mut body = String::new();
    for rec in records {
        let line = serde_json::to_string(rec).map_err(FsError::json)?;
        body.push_str(&line);
        body.push('\n');
    }
    let payload = if size > 0 { format!("\n{body}") } else { body };
    handle
        .write_all(payload.as_bytes())
        .map_err(|e| FsError::io("write", file, e))?;
    handle
        .sync_all()
        .map_err(|e| FsError::io("fsync", file, e))?;
    Ok(())
}

/// 读取归档文件（TS `readMatchArchive`）：跳过空行与半行；读不到（含读失败）返回空表。
///
/// 只给不关心「读失败」的调用方（工具 / 测试）用；存储层走 [`read_match_archive_checked`]，
/// 否则一次读失败会被当成「归档是空的」建索引落盘（B4-01）。
#[must_use]
pub fn read_match_archive(file: &Path) -> Vec<MatchRecord> {
    read_match_archive_checked(file).unwrap_or_default()
}

/// 读取归档文件，区分「不存在 = 空」与「读失败 = 错误」（B4-01）。
///
/// 按**字节**切行、逐行有损解码（CR-31 同口径）：截在多字节字符中间的半行只算坏行，
/// GBK 字节换成 U+FFFD 后该行 JSON 仍合法就保留（TS `readFileSync(file, 'utf8')` 同口径）。
/// 旧实现 `read_to_string` 遇到一个非法字节就整份失败——全部归档记录从「含归档」里消失。
///
/// # Errors
/// 文件存在但读不出来（权限 / 占用 / 是目录），带短退避重试后仍失败。
pub fn read_match_archive_checked(file: &Path) -> Result<Vec<MatchRecord>, std::io::Error> {
    let bytes = match crate::fs::read_bytes_with_retry(file) {
        Ok(bytes) => bytes,
        Err(error) if crate::fs::is_not_found_error(&error) => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    Ok(parse_match_archive_bytes(&bytes))
}

/// 归档正文 → 记录（坏行 / 半行 / 清洗不过的一律跳过）。
#[must_use]
pub fn parse_match_archive_bytes(bytes: &[u8]) -> Vec<MatchRecord> {
    let mut out = Vec::new();
    for raw in bytes.split(|b| *b == b'\n') {
        let raw = raw.strip_suffix(b"\r").unwrap_or(raw);
        if raw.iter().all(u8::is_ascii_whitespace) {
            continue;
        }
        let line = String::from_utf8_lossy(raw);
        // 半行 / 非法 JSON / 清洗不过：跳过
        if let Ok(value) = serde_json::from_str::<Value>(&line) {
            if let Some(rec) = sanitize_match_record(&value) {
                out.push(rec);
            }
        }
    }
    out
}

/// 归档文件的字节数；读不到（尚不存在）返回 0（TS `archiveSize`）。
#[must_use]
pub fn archive_size(file: &Path) -> u64 {
    fs::metadata(file).map_or(0, |m| m.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn rec(ts: i64, result: &str) -> MatchRecord {
        MatchRecord {
            ts,
            result: result.to_string(),
            ..MatchRecord::default()
        }
    }

    #[test]
    fn paths_are_derived_case_insensitively() {
        assert_eq!(
            match_archive_path(Path::new("/u/matches.JSON")),
            Path::new("/u/matches.archive.jsonl")
        );
        assert_eq!(
            match_archive_index_path(Path::new("/u/matches.archive.jsonl")),
            Path::new("/u/matches.archive.index.json")
        );
        assert_eq!(
            match_archive_pre_clear_path(Path::new("/u/matches.archive.jsonl"), 7),
            Path::new("/u/matches.archive.pre-clear-7.jsonl")
        );
        assert_eq!(
            match_pending_pre_clear_path(Path::new("/u/pending-matches.json"), 7),
            Path::new("/u/pending-matches.pre-clear-7.json")
        );
    }

    #[test]
    fn batches_are_separated_by_a_leading_newline() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("matches.archive.jsonl");
        append_match_archive(&file, &[rec(1, "WON")]).expect("首批");
        append_match_archive(&file, &[rec(2, "LOST")]).expect("次批");
        let text = fs::read_to_string(&file).expect("读回");
        assert!(!text.starts_with('\n'), "首批不加前置换行");
        assert_eq!(
            text.matches('\n').count(),
            3,
            "两条各一换行 + 批次分隔一换行"
        );
        assert_eq!(read_match_archive(&file).len(), 2);
    }

    #[test]
    fn half_lines_are_skipped() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("a.jsonl");
        fs::write(
            &file,
            "{\"ts\":1,\"result\":\"WON\"}\n{\"ts\":2,\"resu\n{\"ts\":3,\"result\":\"LOST\"}\n",
        )
        .expect("写");
        let got = read_match_archive(&file);
        assert_eq!(got.len(), 2);
        assert_eq!(got[0].ts, 1);
        assert_eq!(got[1].ts, 3);
    }

    /// B4-01：半行截在多字节 UTF-8 中间（追加中途被杀 / 掉电）。旧实现 `read_to_string`
    /// 整份失败 → 一条都读不出；现在只丢那一行（TS `readMatchArchive` 口径）。
    #[test]
    fn utf8_torn_half_line_only_drops_that_line() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("a.jsonl");
        let good1 = r#"{"ts":1,"result":"WON","oppName":"对手甲"}"#;
        let good2 = r#"{"ts":3,"result":"LOST","oppName":"对手丙"}"#;
        let torn = r#"{"ts":2,"result":"WON","oppName":"对手乙"}"#;
        let cut = torn.find("对手").expect("有中文") + 4; // 截在「手」的 3 字节中间
        let mut bytes = Vec::new();
        bytes.extend_from_slice(good1.as_bytes());
        bytes.push(b'\n');
        bytes.extend_from_slice(&torn.as_bytes()[..cut]);
        bytes.push(b'\n');
        bytes.extend_from_slice(good2.as_bytes());
        bytes.push(b'\n');
        fs::write(&file, &bytes).expect("写");
        let got = read_match_archive(&file);
        assert_eq!(got.iter().map(|r| r.ts).collect::<Vec<_>>(), vec![1, 3]);
        // GBK 字节（记事本另存 ANSI）同理：有损解码后该行 JSON 仍合法就保留
        let mut gbk = br#"{"ts":4,"result":"WON","oppName":""#.to_vec();
        gbk.extend_from_slice(&[0xd5, 0xc5]);
        gbk.extend_from_slice(b"\"}\n");
        fs::write(&file, &gbk).expect("写");
        assert_eq!(read_match_archive(&file).len(), 1);
    }

    /// B4-01：读不到（不存在）是「空」，读失败是错误——两者必须分开。
    #[test]
    fn checked_read_separates_missing_from_unreadable() {
        let dir = tempfile::tempdir().expect("临时目录");
        let missing = dir.path().join("none.jsonl");
        assert!(read_match_archive_checked(&missing)
            .expect("不存在 = 空")
            .is_empty());
        // 目录冒充文件：读必失败（跨平台的「读不到」）
        let as_dir = dir.path().join("dir.jsonl");
        fs::create_dir(&as_dir).expect("建目录");
        assert!(read_match_archive_checked(&as_dir).is_err());
    }

    #[test]
    fn index_round_trips_and_rejects_bad_shapes() {
        let index = archive_index_from(
            &[
                rec(1_768_478_400_000, "WON"),
                rec(1_768_478_400_000, "LOST"),
            ],
            123,
            LocalTz::Fixed(0),
        );
        assert_eq!(index.total, 2);
        assert_eq!(
            index.months.get("2026-01"),
            Some(&MatchSummaryBucket {
                w: 1,
                l: 1,
                tied: 0,
                total: 2
            })
        );
        let text = serde_json::to_string(&index).expect("序列化");
        assert_eq!(decode_archive_index(&text), Some(index));
        // 版本不符 / months 键不是 YYYY-MM / 缺字段 → 全部当缺失
        assert!(
            decode_archive_index(&json!({"v":2,"size":0,"total":0,"months":{}}).to_string())
                .is_none()
        );
        assert!(decode_archive_index(
            &json!({"v":1,"size":0,"total":0,"months":{"2026":{"w":0,"l":0,"tied":0,"total":0}}})
                .to_string()
        )
        .is_none());
        assert!(decode_archive_index(
            &json!({"v":1,"size":0,"total":0,"months":{"2026-01":{"w":0}}}).to_string()
        )
        .is_none());
        assert!(decode_archive_index("not json").is_none());
    }
}
