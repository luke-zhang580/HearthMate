//! 炉石会话目录 `Net.log` 的增量卡组删除扫描器（`Network.DeleteDeck <id>`）。
//!
//! 职责：供宿主落库链在离开收藏界面时过滤已在游戏内删除的卡组，避免旧快照把刚删掉的套牌写回卡组库。
//!
//! 设计约束（RV-12）：
//! - **单行有界内存**：流式读取固定上限（默认 64 KiB），遇到超长无换行坏行时只丢弃当前行并推进偏移，
//!   既不按整文件分配内存，也不因任意总长上限跳过长会话尾部删除事件；
//! - **未换行尾行不提交**：文件末尾尚未刷出 `\n` 的半行不解析、不推进偏移，防止截断 ID 误判；
//! - **锁外磁盘 I/O 与有界缓存**：按路径缓存游标时在锁外完成文件打开与读取，缓存按 LRU 限制会话数上限；
//! - **文件截断 / 替换自愈**：头部 1 KiB 指纹变化或文件缩短时自动归零重扫，首行自动剥离 UTF-8 BOM。

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};

const NET_LOG_HEAD_SAMPLE_BYTES: usize = 1024;
const NET_LOG_MAX_LINE_BYTES: usize = 64 * 1024;
const MAX_CACHED_SESSIONS: usize = 32;

#[derive(Debug, Clone, Default)]
struct NetDeletionCursor {
    offset: u64,
    head_sample: Vec<u8>,
    deleted: HashSet<u64>,
    last_touch: u64,
}

#[derive(Debug, Default)]
struct CursorCache {
    next_touch: u64,
    entries: HashMap<PathBuf, NetDeletionCursor>,
}

impl CursorCache {
    fn snapshot(&mut self, path: &Path) -> NetDeletionCursor {
        if let Some(entry) = self.entries.get_mut(path) {
            self.next_touch = self.next_touch.wrapping_add(1);
            entry.last_touch = self.next_touch;
            entry.clone()
        } else {
            NetDeletionCursor::default()
        }
    }

    fn store(&mut self, path: PathBuf, mut updated: NetDeletionCursor, max_entries: usize) {
        self.next_touch = self.next_touch.wrapping_add(1);
        updated.last_touch = self.next_touch;
        if let Some(existing) = self.entries.get_mut(&path) {
            // 仅在同一文件代次且不倒退偏移、或明确换代（头部变化 / 缩短）时覆盖，防止并发读回退游标。
            let same_generation = existing.offset == 0
                || (updated.head_sample.len() >= existing.head_sample.len()
                    && updated.head_sample.starts_with(&existing.head_sample));
            if !same_generation || updated.offset >= existing.offset {
                *existing = updated;
            }
            return;
        }
        if max_entries > 0 && self.entries.len() >= max_entries {
            if let Some(oldest_key) = self
                .entries
                .iter()
                .min_by_key(|(_, cursor)| cursor.last_touch)
                .map(|(key, _)| key.clone())
            {
                self.entries.remove(&oldest_key);
            }
        }
        self.entries.insert(path, updated);
    }
}

static NET_DELETION_CURSORS: LazyLock<Mutex<CursorCache>> = LazyLock::new(Default::default);

fn parse_delete_deck_line(line: &[u8], strip_bom: bool) -> Option<u64> {
    let raw = std::str::from_utf8(line).ok()?;
    let raw = if strip_bom {
        raw.strip_prefix('\u{feff}').unwrap_or(raw)
    } else {
        raw
    };
    let text = raw.trim_end_matches(['\r', '\n']);
    let (_, body) = hm_core::log::time::split_log_line(text)?;
    body.strip_prefix("Network.DeleteDeck ")?
        .trim()
        .parse()
        .ok()
}

/// 容忍文件在 `metadata` 与读取之间并发缩短的头部采样：读满 `max_len` 或到达 EOF 即止。
fn read_head_sample(file: &mut File, max_len: usize) -> std::io::Result<Vec<u8>> {
    let mut buf = vec![0u8; max_len];
    let mut filled = 0;
    while filled < max_len {
        match file.read(&mut buf[filled..]) {
            Ok(0) => break,
            Ok(n) => filled += n,
            Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(err) => return Err(err),
        }
    }
    buf.truncate(filled);
    Ok(buf)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct LineRead {
    bytes: u64,
    ended_with_nl: bool,
    truncated: bool,
}

/// 读取一行但不让内存超过 `max_line_bytes`；超长行丢弃超出部分，继续消耗字节直到 `\n` 或 EOF。
fn read_bounded_line<R: BufRead>(
    reader: &mut R,
    out: &mut Vec<u8>,
    max_line_bytes: usize,
) -> std::io::Result<LineRead> {
    out.clear();
    let mut bytes = 0u64;
    let mut truncated = false;
    loop {
        let available = match reader.fill_buf() {
            Ok(slice) => slice,
            Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(err) => return Err(err),
        };
        if available.is_empty() {
            return Ok(LineRead {
                bytes,
                ended_with_nl: false,
                truncated,
            });
        }
        let (take, found_nl) = match available.iter().position(|&b| b == b'\n') {
            Some(pos) => (pos + 1, true),
            None => (available.len(), false),
        };
        if !truncated {
            let room = max_line_bytes.saturating_sub(out.len());
            if take <= room {
                out.extend_from_slice(&available[..take]);
            } else {
                out.extend_from_slice(&available[..room]);
                truncated = true;
            }
        }
        reader.consume(take);
        bytes += take as u64;
        if found_nl {
            return Ok(LineRead {
                bytes,
                ended_with_nl: true,
                truncated,
            });
        }
    }
}

fn scan_net_log(
    path: &Path,
    cursor: &mut NetDeletionCursor,
    head_sample_bytes: usize,
    max_line_bytes: usize,
) -> HashSet<u64> {
    let Ok(mut file) = File::open(path) else {
        return HashSet::new();
    };
    let file_len = file.metadata().map(|m| m.len()).unwrap_or(0);
    let Ok(head_sample) = read_head_sample(&mut file, head_sample_bytes) else {
        return cursor.deleted.clone();
    };

    let head_changed = cursor.offset > 0
        && (cursor.head_sample.len() > head_sample.len()
            || !head_sample.starts_with(&cursor.head_sample));
    if file_len < cursor.offset || head_changed {
        cursor.offset = 0;
        cursor.deleted.clear();
        cursor.head_sample.clear();
    }
    // 偏移归零时总是以最新头部样本为准，防止未换行重扫前残留旧样本。
    if cursor.offset == 0 || cursor.head_sample.len() < head_sample.len() {
        cursor.head_sample = head_sample;
    }

    if file.seek(SeekFrom::Start(cursor.offset)).is_err() {
        return cursor.deleted.clone();
    }
    let mut reader = BufReader::new(file);
    let mut line = Vec::new();
    loop {
        match read_bounded_line(&mut reader, &mut line, max_line_bytes) {
            Ok(LineRead { bytes: 0, .. }) | Err(_) => break,
            Ok(read) => {
                if !read.ended_with_nl {
                    // 未换行尾行仍在写入中：不解析、不提交偏移，等下次刷出完整行再处理。
                    break;
                }
                let is_first_line = cursor.offset == 0;
                if !read.truncated {
                    if let Some(id) = parse_delete_deck_line(&line, is_first_line) {
                        cursor.deleted.insert(id);
                    }
                }
                cursor.offset += read.bytes;
            }
        }
    }
    cursor.deleted.clone()
}

fn collection_deletions_with_cache(
    cache: &Mutex<CursorCache>,
    session: &str,
    head_sample_bytes: usize,
    max_line_bytes: usize,
    max_entries: usize,
) -> HashSet<u64> {
    if session.is_empty() {
        return HashSet::new();
    }
    let path = Path::new(session).join("Net.log");
    let mut cursor = {
        let mut guard = cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.snapshot(&path)
    };
    let deleted = scan_net_log(&path, &mut cursor, head_sample_bytes, max_line_bytes);
    if cursor.offset > 0 || !cursor.head_sample.is_empty() {
        let mut guard = cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.store(path, cursor, max_entries);
    }
    deleted
}

/// 增量扫描 `session/Net.log` 中累计的 `Network.DeleteDeck <id>` 删除记录。
#[must_use]
pub fn collection_deletions(session: &str) -> HashSet<u64> {
    collection_deletions_with_cache(
        &NET_DELETION_CURSORS,
        session,
        NET_LOG_HEAD_SAMPLE_BYTES,
        NET_LOG_MAX_LINE_BYTES,
        MAX_CACHED_SESSIONS,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn scan(cache: &Mutex<CursorCache>, dir: &Path) -> HashSet<u64> {
        collection_deletions_with_cache(
            cache,
            &dir.to_string_lossy(),
            NET_LOG_HEAD_SAMPLE_BYTES,
            NET_LOG_MAX_LINE_BYTES,
            MAX_CACHED_SESSIONS,
        )
    }

    #[test]
    fn handles_utf8_bom_crlf_and_invalid_utf8_lines() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("Net.log");
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"\xef\xbb\xbfD 10:00:00.0000000 Network.DeleteDeck 101\r\n");
        bytes.extend_from_slice(b"D 10:00:01.0000000 \xff\xfe invalid utf8\r\n");
        bytes.extend_from_slice(b"D 10:00:02.0000000 Network.DeleteDeck 202\n");
        std::fs::write(&path, bytes).expect("write");

        let cache = Mutex::new(CursorCache::default());
        assert_eq!(scan(&cache, dir.path()), HashSet::from([101, 202]));
    }

    #[test]
    fn unterminated_trailing_line_is_held_until_newline_arrives() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("Net.log");
        std::fs::write(&path, b"D 10:00:00.0000000 Network.DeleteDeck 123").expect("partial");

        let cache = Mutex::new(CursorCache::default());
        assert!(
            scan(&cache, dir.path()).is_empty(),
            "未换行尾行不得提前解析出截断 ID 123"
        );

        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .expect("append");
        f.write_all(b"456\n").expect("finish line");
        drop(f);

        assert_eq!(scan(&cache, dir.path()), HashSet::from([123456]));
    }

    #[test]
    fn overlong_line_is_bounded_and_does_not_drop_following_deletions() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("Net.log");
        {
            let mut f = File::create(&path).expect("create");
            // 写一条 256 KiB 无换行脏行，超过 64 KiB 单行上限
            let chunk = vec![b'X'; 4096];
            for _ in 0..64 {
                f.write_all(&chunk).expect("write junk");
            }
            f.write_all(b"\nD 10:01:00.0000000 Network.DeleteDeck 888\n")
                .expect("write delete");
        }
        let cache = Mutex::new(CursorCache::default());
        assert_eq!(scan(&cache, dir.path()), HashSet::from([888]));
    }

    #[test]
    fn streams_large_logs_incrementally_and_resets_on_truncation_or_header_change() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("Net.log");
        {
            let mut f = File::create(&path).expect("create");
            let pad = "D 10:00:00.0000000 Network.Heartbeat padding_line_for_size_check\n";
            for _ in 0..4000 {
                f.write_all(pad.as_bytes()).expect("pad");
            }
            f.write_all(b"D 10:15:00.0000000 Network.DeleteDeck 424242\n")
                .expect("del1");
        }
        let cache = Mutex::new(CursorCache::default());
        // 使用较小的单行上限 256 B 验证多块流式扫描
        let first = collection_deletions_with_cache(
            &cache,
            &dir.path().to_string_lossy(),
            128,
            256,
            MAX_CACHED_SESSIONS,
        );
        assert_eq!(first, HashSet::from([424242]));

        // 追加第二条删除
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .expect("append");
        f.write_all(b"D 10:16:00.0000000 Network.DeleteDeck 999999\n")
            .expect("del2");
        drop(f);
        let second = collection_deletions_with_cache(
            &cache,
            &dir.path().to_string_lossy(),
            128,
            256,
            MAX_CACHED_SESSIONS,
        );
        assert_eq!(second, HashSet::from([424242, 999999]));

        // 日志替换为新文件（更短且头部变化）：旧删除 ID 必须清零
        std::fs::write(&path, b"D 11:00:00.0000000 Network.DeleteDeck 777\n").expect("replace");
        let replaced = collection_deletions_with_cache(
            &cache,
            &dir.path().to_string_lossy(),
            128,
            256,
            MAX_CACHED_SESSIONS,
        );
        assert_eq!(replaced, HashSet::from([777]));
    }

    #[test]
    fn offset_zero_replaces_stale_head_sample_when_file_rewritten_shorter() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("Net.log");
        // 首行未换行：offset 维持 0，但 head_sample 写入较长字节
        std::fs::write(
            &path,
            b"D 10:00:00.0000000 LongUnterminatedHeaderWithoutNewline",
        )
        .expect("initial");
        let cache = Mutex::new(CursorCache::default());
        assert!(scan(&cache, dir.path()).is_empty());

        // 文件被替换为更短的完整行：必须用新 head_sample 覆盖旧样本并正常识别
        std::fs::write(&path, b"D 10:00:01.0000000 Network.DeleteDeck 55\n").expect("short");
        assert_eq!(scan(&cache, dir.path()), HashSet::from([55]));
    }

    #[test]
    fn cursor_cache_evicts_least_recently_used_session() {
        let cache = Mutex::new(CursorCache::default());
        let d1 = tempfile::tempdir().expect("d1");
        let d2 = tempfile::tempdir().expect("d2");
        let d3 = tempfile::tempdir().expect("d3");
        for (d, id) in [(d1.path(), 1), (d2.path(), 2), (d3.path(), 3)] {
            std::fs::write(
                d.join("Net.log"),
                format!("D 10:00:00.0000000 Network.DeleteDeck {id}\n"),
            )
            .expect("write");
        }
        assert_eq!(
            collection_deletions_with_cache(&cache, &d1.path().to_string_lossy(), 128, 1024, 2),
            HashSet::from([1])
        );
        assert_eq!(
            collection_deletions_with_cache(&cache, &d2.path().to_string_lossy(), 128, 1024, 2),
            HashSet::from([2])
        );
        // 再次访问 d1，使 d2 成为最久未访问项
        assert_eq!(
            collection_deletions_with_cache(&cache, &d1.path().to_string_lossy(), 128, 1024, 2),
            HashSet::from([1])
        );
        assert_eq!(
            collection_deletions_with_cache(&cache, &d3.path().to_string_lossy(), 128, 1024, 2),
            HashSet::from([3])
        );
        let guard = cache.lock().expect("lock");
        assert_eq!(guard.entries.len(), 2);
        assert!(guard.entries.contains_key(&d1.path().join("Net.log")));
        assert!(!guard.entries.contains_key(&d2.path().join("Net.log")));
        assert!(guard.entries.contains_key(&d3.path().join("Net.log")));
    }
}
