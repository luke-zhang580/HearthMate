//! 卡图磁盘缓存（`<userData>/cards/art`）+ `card-art://` 协议的数据层
//! （`src/main/cardArtCache.ts`）。
//!
//! 职责边界：路径 / 校验 / 淘汰这些纯逻辑放这里并单测，Tauri 的
//! `register_uri_scheme_protocol` 注册留在 hm-app（只做最小接线，见 [`super::url`] 模块头）。
//!
//! 语义：命中磁盘直接回本地文件（离线也有图）；未命中才按
//! [`super::url::card_art_upstream_urls`] 依次回源，第一张拿到的就落盘。
//! **回源全失败不写任何占位文件**——下次还要重试，不能把一次断网变成永久空图。
//!
//! # 磁盘格式
//!
//! `<userData>/cards/art/<压平的缓存键>.png`，裸 PNG/JPEG/WebP 字节。与 TS 逐字节兼容。

use super::url::{
    card_art_cache_key, card_art_file_name, card_art_upstream_urls, parse_card_art_key,
    NormalizedCardArt,
};
use crate::net::http_client::{HttpClient, HttpRequest};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// 单张卡图体积上限：实测 512px 整卡渲染约 300–600 KB，2 MB 足够且挡得住异常响应。
pub const CARD_ART_MAX_BYTES: u64 = 2 * 1024 * 1024;
/// 缓存文件数上限；超出按 mtime 最旧淘汰。
pub const CARD_ART_MAX_FILES: usize = 1200;
/// 每次落盘后按 1/32 概率做一次淘汰扫描，避免每张图都 readdir。
const CARD_ART_SWEEP_EVERY: u64 = 32;
/// 只接受 PNG / JPEG / WebP：上游全是 PNG，收窄类型免得把 HTML 错误页当图存下来。
const CARD_ART_CONTENT_TYPES: [&str; 3] = ["image/png", "image/jpeg", "image/webp"];

/// 缓存根目录。
#[must_use]
pub fn card_art_dir(user_data: &Path) -> PathBuf {
    user_data.join("cards").join("art")
}

/// 缓存文件绝对路径。
///
/// 文件名只由 [`card_art_cache_key`] 生成（白名单字符），这里仍做一次
/// 「必须落在 `root` 之下」的复核，杜绝任何拼接意外造成的越界读写。
#[must_use]
pub fn card_art_file_path(root: &Path, art: &NormalizedCardArt) -> Option<PathBuf> {
    let file = root.join(card_art_file_name(&card_art_cache_key(art)));
    // 不用 canonicalize：文件可能还不存在。键本身无 `/` 与 `..`，做一次前缀复核即可。
    let normalized: PathBuf = file
        .components()
        .filter(|c| !matches!(c, std::path::Component::CurDir))
        .collect();
    (normalized == file && file.starts_with(root)).then_some(file)
}

/// 响应头是否可接受（类型在白名单、体积未超限）。
#[must_use]
pub fn card_art_response_acceptable(content_type: Option<&str>, byte_length: u64) -> bool {
    if byte_length == 0 || byte_length > CARD_ART_MAX_BYTES {
        return false;
    }
    let ty = content_type
        .unwrap_or("")
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    CARD_ART_CONTENT_TYPES.contains(&ty.as_str())
}

/// 超出上限时该删哪些文件（按 mtime 最旧优先）。
#[must_use]
pub fn card_art_evictions(entries: &[(String, f64)], max: usize) -> Vec<String> {
    if entries.len() <= max {
        return Vec::new();
    }
    let mut sorted: Vec<&(String, f64)> = entries.iter().collect();
    sorted.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
    sorted
        .into_iter()
        .take(entries.len() - max)
        .map(|(name, _)| name.clone())
        .collect()
}

/// PNG / JPEG / WebP 魔数：挡住把 HTML 错误页或空响应当图片存下来。
#[must_use]
pub fn looks_like_image(bytes: &[u8]) -> bool {
    if bytes.len() < 12 {
        return false;
    }
    if bytes[0..4] == [0x89, 0x50, 0x4e, 0x47] {
        return true;
    }
    if bytes[0..3] == [0xff, 0xd8, 0xff] {
        return true;
    }
    &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP"
}

/// 回源一张卡图（**不碰缓存状态**，可在任何锁外调用）：按 [`card_art_upstream_urls`]
/// 依次尝试，第一张像图片的即返回。
///
/// # Errors
/// 全部候选失败：`Err(Some(最后一次传输错误))`；都是非图片响应时 `Err(None)`。
pub fn fetch_card_art_upstream(
    http: &dyn HttpClient,
    art: &NormalizedCardArt,
    timeout: Duration,
) -> Result<Vec<u8>, Option<String>> {
    let mut last_error = None;
    for url in card_art_upstream_urls(art) {
        let req = HttpRequest::new(&url, CARD_ART_MAX_BYTES, timeout);
        match http.fetch_bytes_limited(&req) {
            Ok(bytes) => {
                if looks_like_image(&bytes) {
                    return Ok(bytes);
                }
            }
            // 逐个候选往下试（品质图缺失时回退普图是正常路径，不该当故障）
            Err(err) => last_error = Some(err.to_string()),
        }
    }
    Err(last_error)
}

/// 一次命中。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CardArtHit {
    pub file: PathBuf,
    pub bytes: Vec<u8>,
}

/// 卡图磁盘缓存。
#[derive(Debug)]
pub struct CardArtCache {
    root: PathBuf,
    fetch_timeout: Duration,
    max_files: usize,
    writes: u64,
    /// 最近一次回源失败原因（状态页 / 排障）。
    pub last_error: Option<String>,
}

impl CardArtCache {
    /// 建缓存。`user_data` 是用户数据根目录。
    #[must_use]
    pub fn new(user_data: &Path) -> Self {
        Self {
            root: card_art_dir(user_data),
            fetch_timeout: Duration::from_millis(10_000),
            max_files: CARD_ART_MAX_FILES,
            writes: 0,
            last_error: None,
        }
    }

    /// 覆盖文件数上限（测试用）。
    #[must_use]
    pub fn with_max_files(mut self, max_files: usize) -> Self {
        self.max_files = max_files;
        self
    }

    /// 覆盖单次回源超时（测试用）。
    #[must_use]
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.fetch_timeout = timeout;
        self
    }

    /// 缓存目录。
    #[must_use]
    pub fn dir(&self) -> &Path {
        &self.root
    }

    /// 协议处理器入口：`card-art://<key>.png` 的路径 → 字节。非法路径返回 `None`。
    ///
    /// 直接传 `request.uri().path()`，前导 `/` 与平台差异由 [`parse_card_art_key`] 吸收。
    pub fn resolve_path(&mut self, http: &dyn HttpClient, pathname: &str) -> Option<CardArtHit> {
        let art = parse_card_art_key(pathname)?;
        self.get(http, &art)
    }

    /// 取一张图：先读磁盘，未命中才回源。
    pub fn get(&mut self, http: &dyn HttpClient, art: &NormalizedCardArt) -> Option<CardArtHit> {
        let file = card_art_file_path(&self.root, art)?;
        if let Ok(bytes) = std::fs::read(&file) {
            if !bytes.is_empty() {
                return Some(CardArtHit { file, bytes });
            }
        }
        self.fetch_and_store(http, art, &file)
    }

    fn fetch_and_store(
        &mut self,
        http: &dyn HttpClient,
        art: &NormalizedCardArt,
        file: &Path,
    ) -> Option<CardArtHit> {
        match fetch_card_art_upstream(http, art, self.fetch_timeout) {
            Ok(bytes) => {
                self.store_fetched(file, &bytes);
                Some(CardArtHit {
                    file: file.to_path_buf(),
                    bytes,
                })
            }
            Err(err) => {
                // 全部候选失败：不写占位文件，下次仍会重试
                if let Some(err) = err {
                    self.last_error = Some(err);
                }
                None
            }
        }
    }

    /// 单次回源超时（调用方在锁外回源时用，见 [`fetch_card_art_upstream`]）。
    #[must_use]
    pub fn fetch_timeout(&self) -> Duration {
        self.fetch_timeout
    }

    /// 锁外回源成功后的落盘段（原子写 + 按概率淘汰）；写失败只记 `last_error`。
    pub fn store_fetched(&mut self, file: &Path, bytes: &[u8]) {
        self.last_error = None;
        self.store(file, bytes);
    }

    /// 锁外回源全失败时记一笔原因（状态页 / 排障）。
    pub fn note_fetch_error(&mut self, err: String) {
        self.last_error = Some(err);
    }

    fn store(&mut self, file: &Path, bytes: &[u8]) {
        if let Err(err) = crate::cards::write_bytes_atomic(file, bytes) {
            // 写盘失败不影响本次显示（字节已在内存里返回给渲染层）
            self.last_error = Some(err);
            return;
        }
        self.writes += 1;
        if self.writes % CARD_ART_SWEEP_EVERY == 0 {
            self.sweep();
        }
    }

    /// 按文件数上限淘汰最旧的缓存文件。返回删除数量。
    pub fn sweep(&self) -> usize {
        let Ok(dir) = std::fs::read_dir(&self.root) else {
            return 0;
        };
        let mut entries: Vec<(String, f64)> = Vec::new();
        for entry in dir.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !name.ends_with(".png") {
                continue;
            }
            let Some(mtime) = entry
                .metadata()
                .ok()
                .and_then(|m| m.modified().ok())
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_nanos() as f64)
            else {
                continue; // 竞态删除：忽略
            };
            entries.push((name, mtime));
        }
        let doomed = card_art_evictions(&entries, self.max_files);
        let mut removed = 0usize;
        for name in &doomed {
            if std::fs::remove_file(self.root.join(name)).is_ok() {
                removed += 1;
            }
        }
        removed
    }
}

#[cfg(test)]
mod tests {
    use super::super::url::{normalize_card_art, CardArtKind};
    use super::*;
    use crate::net::http_client::StubHttpClient;

    const PNG: [u8; 16] = [
        0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 13, b'I', b'H', b'D', b'R',
    ];

    fn tmp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "hm-art-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        std::fs::create_dir_all(&dir).expect("mkdir");
        dir
    }

    fn tile(card_id: &str) -> NormalizedCardArt {
        normalize_card_art(card_id, CardArtKind::Tile, None, None, None).expect("normalize")
    }

    #[test]
    fn dir_layout_matches_ts() {
        let root = card_art_dir(Path::new("/u"));
        assert!(root.ends_with("cards/art"));
    }

    #[test]
    fn file_path_stays_inside_root() {
        let root = Path::new("/u/cards/art");
        let path = card_art_file_path(root, &tile("CS2_029")).expect("path");
        assert_eq!(path, root.join("tile_CS2_029.png"));
        assert!(path.starts_with(root));
    }

    #[test]
    fn magic_bytes_gate() {
        assert!(looks_like_image(&PNG));
        let mut jpeg = vec![0xff, 0xd8, 0xff];
        jpeg.extend_from_slice(&[0u8; 12]);
        assert!(looks_like_image(&jpeg));
        let mut webp = b"RIFF\0\0\0\0WEBP".to_vec();
        webp.push(0);
        assert!(looks_like_image(&webp));
        assert!(!looks_like_image(b"<!DOCTYPE html><html>"));
        assert!(!looks_like_image(b"short"));
        assert!(!looks_like_image(&[]));
    }

    #[test]
    fn response_header_gate() {
        assert!(card_art_response_acceptable(Some("image/png"), 100));
        assert!(card_art_response_acceptable(
            Some("IMAGE/PNG; charset=x"),
            100
        ));
        assert!(!card_art_response_acceptable(Some("text/html"), 100));
        assert!(!card_art_response_acceptable(Some("image/png"), 0));
        assert!(!card_art_response_acceptable(
            Some("image/png"),
            CARD_ART_MAX_BYTES + 1
        ));
        assert!(!card_art_response_acceptable(None, 100));
    }

    #[test]
    fn evictions_take_oldest_first() {
        let entries = vec![
            ("c.png".to_string(), 30.0),
            ("a.png".to_string(), 10.0),
            ("b.png".to_string(), 20.0),
        ];
        assert_eq!(card_art_evictions(&entries, 3), Vec::<String>::new());
        assert_eq!(
            card_art_evictions(&entries, 1),
            vec!["a.png".to_string(), "b.png".to_string()]
        );
    }

    #[test]
    fn disk_hit_avoids_network() {
        let dir = tmp_dir("hit");
        let mut cache = CardArtCache::new(&dir);
        let art = tile("CS2_029");
        let file = card_art_file_path(cache.dir(), &art).expect("path");
        std::fs::create_dir_all(cache.dir()).expect("mkdir");
        std::fs::write(&file, PNG).expect("write");
        let stub = StubHttpClient::new();
        let hit = cache.get(&stub, &art).expect("hit");
        assert_eq!(hit.bytes, PNG);
        assert_eq!(
            stub.call_count("https://art.hearthstonejson.com/v1/tiles/CS2_029.png"),
            0,
            "磁盘命中不得打网"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn miss_fetches_and_stores() {
        let dir = tmp_dir("miss");
        let mut cache = CardArtCache::new(&dir);
        let art = tile("CS2_029");
        let stub = StubHttpClient::new();
        stub.route_bytes(
            "https://art.hearthstonejson.com/v1/tiles/CS2_029.png",
            PNG.to_vec(),
        );
        let hit = cache.get(&stub, &art).expect("hit");
        assert_eq!(hit.bytes, PNG);
        assert!(hit.file.exists(), "落盘");
        assert!(cache.last_error.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn premium_falls_back_through_candidates() {
        let dir = tmp_dir("premium");
        let mut cache = CardArtCache::new(&dir);
        let art = normalize_card_art(
            "CS2_029",
            CardArtKind::Render,
            Some(1),
            Some("zhCN"),
            Some(256),
        )
        .expect("normalize");
        let stub = StubHttpClient::new();
        let urls = card_art_upstream_urls(&art);
        stub.route_status(&urls[0], 404);
        stub.route_status(&urls[1], 404);
        stub.route_bytes(&urls[2], PNG.to_vec());
        let hit = cache.get(&stub, &art).expect("hit");
        assert_eq!(hit.bytes, PNG);
        assert!(cache.last_error.is_none(), "最终成功要清掉错误");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn non_image_body_is_not_stored() {
        let dir = tmp_dir("html");
        let mut cache = CardArtCache::new(&dir);
        let art = tile("CS2_029");
        let stub = StubHttpClient::new();
        stub.route_bytes(
            "https://art.hearthstonejson.com/v1/tiles/CS2_029.png",
            b"<!DOCTYPE html><html></html>".to_vec(),
        );
        assert!(cache.get(&stub, &art).is_none());
        let file = card_art_file_path(cache.dir(), &art).expect("path");
        assert!(!file.exists(), "错误页不得落盘");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn total_failure_writes_no_placeholder() {
        let dir = tmp_dir("fail");
        let mut cache = CardArtCache::new(&dir);
        let art = tile("CS2_029");
        let stub = StubHttpClient::new();
        assert!(cache.get(&stub, &art).is_none());
        assert!(cache.last_error.is_some());
        let file = card_art_file_path(cache.dir(), &art).expect("path");
        assert!(!file.exists(), "一次断网不得变成永久空图");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn resolve_path_accepts_protocol_pathname() {
        let dir = tmp_dir("protocol");
        let mut cache = CardArtCache::new(&dir);
        let stub = StubHttpClient::new();
        stub.route_bytes(
            "https://art.hearthstonejson.com/v1/tiles/CS2_029.png",
            PNG.to_vec(),
        );
        // WebKitGTK / WebView2 两种形态的 pathname 都是这一串
        let hit = cache.resolve_path(&stub, "/tile/CS2_029.png").expect("hit");
        assert_eq!(hit.bytes, PNG);
        assert!(cache.resolve_path(&stub, "/bogus").is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sweep_evicts_over_limit() {
        let dir = tmp_dir("sweep");
        let cache = CardArtCache::new(&dir).with_max_files(1);
        std::fs::create_dir_all(cache.dir()).expect("mkdir");
        std::fs::write(cache.dir().join("a.png"), PNG).expect("write");
        std::thread::sleep(std::time::Duration::from_millis(5));
        std::fs::write(cache.dir().join("b.png"), PNG).expect("write");
        std::fs::write(cache.dir().join("note.txt"), b"x").expect("write");
        assert_eq!(cache.sweep(), 1);
        assert!(!cache.dir().join("a.png").exists(), "最旧的被淘汰");
        assert!(cache.dir().join("b.png").exists());
        assert!(cache.dir().join("note.txt").exists(), "非 png 不动");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
