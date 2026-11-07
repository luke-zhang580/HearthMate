//! 卡图磁盘缓存（`<userData>/cards/art`）+ `card-art://` 协议的数据层
//! （`archive/electron-ts:src/main/cardArtCache.ts`）。
//!
//! 职责边界：路径 / 校验 / 淘汰这些纯逻辑放这里并单测，Tauri 的
//! `register_uri_scheme_protocol` 注册留在 hm-app（只做最小接线，见 [`super::url`] 模块头）。
//!
//! 语义：命中磁盘直接回本地文件（离线也有图）；未命中才按
//! [`super::url::card_art_upstream_urls_with`] 依次回源，第一张拿到的就落盘。
//! **回源全失败不写任何占位文件**——下次还要重试，不能把一次断网变成永久空图。
//!
//! # 磁盘格式
//!
//! `<userData>/cards/art/<压平的缓存键>.png`，裸 PNG/JPEG/WebP 字节。与 TS 逐字节兼容。

use super::url::{
    card_art_cache_key, card_art_file_name, card_art_upstream_urls_with, NormalizedCardArt,
};
use crate::net::http_client::{HttpClient, HttpRequest};
use crate::net::sources::DataSourceBases;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// 单张卡图体积上限：实测 512px 整卡渲染约 300–600 KB，2 MB 足够且挡得住异常响应。
pub const CARD_ART_MAX_BYTES: u64 = 2 * 1024 * 1024;
/// 缓存文件数上限；超出按 mtime 最旧淘汰。
pub const CARD_ART_MAX_FILES: usize = 1200;
/// 缓存总字节上限（B4-16）：512px 整卡图约 430 KB / 张，只按文件数封顶时最坏约 500 MB，
/// 而目录在漫游配置 `%APPDATA%` 下。两道上限同时生效。
pub const CARD_ART_MAX_TOTAL_BYTES: u64 = 200 * 1024 * 1024;
/// 每落盘这么多张做一次淘汰扫描，避免每张图都 readdir（启动时另扫一次，见 [`CardArtCache::startup_sweep`]）。
const CARD_ART_SWEEP_EVERY: u64 = 32;
/// 命中后刷新访问时刻的最短间隔（IR-C-12）：同一张图这段时间内多次命中只写一次 mtime。
const CARD_ART_TOUCH_MIN_AGE: Duration = Duration::from_secs(3600);

/// 读一张已缓存的卡图（空、超限或非图片文件当未命中）；命中时把 mtime 刷成现在（IR-C-12）。
///
/// 淘汰按 mtime 最旧优先，而命中读取以前不刷新 mtime——实为按写入时刻的 FIFO，不是 LRU：
/// 最早缓存下来的常用卡组、悬浮层常驻卡的图最先被删，下次显示要等回源。刷新有节流
/// （[`CARD_ART_TOUCH_MIN_AGE`]），不是每次命中都写。hm-app 的协议处理器读盘走这里。
#[must_use]
pub fn read_cached_card_art(file: &Path) -> Option<Vec<u8>> {
    use std::io::Read as _;
    let source = std::fs::File::open(file).ok()?;
    let metadata = source.metadata().ok()?;
    if !metadata.is_file() || metadata.len() > CARD_ART_MAX_BYTES {
        return None;
    }
    // 读同一句柄并再次限流，避免检查后文件增长绕过上限。
    let mut bytes = Vec::new();
    source
        .take(CARD_ART_MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 > CARD_ART_MAX_BYTES || !looks_like_image(&bytes) {
        return None;
    }
    touch_if_stale(file);
    Some(bytes)
}

/// mtime 早于 [`CARD_ART_TOUCH_MIN_AGE`] 才刷新；失败（被占用 / 只读）忽略，只影响淘汰次序。
fn touch_if_stale(file: &Path) {
    let now = std::time::SystemTime::now();
    let stale = std::fs::metadata(file)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| now.duration_since(t).ok())
        .is_some_and(|age| age >= CARD_ART_TOUCH_MIN_AGE);
    if stale {
        let _ = std::fs::File::options()
            .write(true)
            .open(file)
            .and_then(|f| f.set_modified(now));
    }
}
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

/// 超出文件数或总字节上限时该删哪些文件（按 mtime 最旧优先，B4-16）。
///
/// `entries` 是 `(文件名, mtime, 字节数)`。
#[must_use]
pub fn card_art_evictions_by_size(
    entries: &[(String, f64, u64)],
    max_files: usize,
    max_bytes: u64,
) -> Vec<String> {
    let mut sorted: Vec<&(String, f64, u64)> = entries.iter().collect();
    sorted.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
    let mut count = sorted.len();
    let mut total: u64 = sorted.iter().map(|e| e.2).sum();
    let mut out = Vec::new();
    for (name, _, size) in sorted {
        if count <= max_files && total <= max_bytes {
            break;
        }
        out.push(name.clone());
        count -= 1;
        total = total.saturating_sub(*size);
    }
    out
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

/// 回源一张卡图（**不碰缓存状态**，可在任何锁外调用）：按
/// [`super::url::card_art_upstream_urls_with`] 依次尝试，第一张像图片的即返回；基址取自覆盖文件
/// （F1-08 / WP-4F：卡图镜像，缺省即内置基址）。原先另有一个固定走内置基址的
/// `fetch_card_art_upstream`，生产零调用，IR2-B-09 删除。
///
/// # Errors
/// 全部候选失败：`Err(Some(最后一次传输错误))`；都是非图片响应时 `Err(None)`。
pub fn fetch_card_art_upstream_from(
    http: &dyn HttpClient,
    art: &NormalizedCardArt,
    bases: &DataSourceBases,
    timeout: Duration,
) -> Result<Vec<u8>, Option<String>> {
    let mut last_error = None;
    for url in card_art_upstream_urls_with(art, bases) {
        let req = HttpRequest::new(&url, CARD_ART_MAX_BYTES, timeout);
        match http.fetch_bytes_limited(&req) {
            Ok(bytes) => {
                if looks_like_image(&bytes) {
                    return Ok(bytes);
                }
            }
            // 当前身份的多个回源尺寸 / 渲染档依次尝试。
            Err(err) => last_error = Some(err.to_string()),
        }
    }
    Err(last_error)
}

/// 一次命中。
#[cfg(test)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CardArtHit {
    pub file: PathBuf,
    pub bytes: Vec<u8>,
}

/// 单次回源（每个候选 URL）的缺省超时（IR-C-13：10 s → 5 s）。上游「超时型」不可达（丢包而非拒连）时，
/// 回源池只有 3 条工作线程，一屏 N 张新 tile 要 N/3 × 超时才排完；协议请求那头也只等 5 s。
pub const CARD_ART_FETCH_TIMEOUT: Duration = Duration::from_millis(5_000);

/// 卡图磁盘缓存。
#[derive(Debug)]
pub struct CardArtCache {
    root: PathBuf,
    fetch_timeout: Duration,
    /// 回源基址（F1-08 / WP-4F：`cloud-endpoints.json` 的 `cardArtBase` / `premiumArtBase`）。
    bases: DataSourceBases,
    max_files: usize,
    max_bytes: u64,
    writes: u64,
    /// 连续写盘失败的次数：只在由好转坏时记一条 warn，恢复时记一条汇总。
    write_failures: u64,
}

impl CardArtCache {
    /// 建缓存。`user_data` 是用户数据根目录。
    #[must_use]
    pub fn new(user_data: &Path) -> Self {
        Self {
            root: card_art_dir(user_data),
            fetch_timeout: CARD_ART_FETCH_TIMEOUT,
            bases: DataSourceBases::default(),
            max_files: CARD_ART_MAX_FILES,
            max_bytes: CARD_ART_MAX_TOTAL_BYTES,
            writes: 0,
            write_failures: 0,
        }
    }

    /// 换回源基址（镜像，F1-08 / WP-4F）。
    #[must_use]
    pub fn with_bases(mut self, bases: DataSourceBases) -> Self {
        self.bases = bases;
        self
    }

    /// 当前回源基址（调用方在锁外回源时用，见 [`fetch_card_art_upstream_from`]）。
    #[must_use]
    pub fn bases(&self) -> &DataSourceBases {
        &self.bases
    }

    /// 缓存目录。
    #[must_use]
    pub fn dir(&self) -> &Path {
        &self.root
    }

    /// 取一张图：先读磁盘，未命中才回源。
    #[cfg(test)]
    pub fn get(&mut self, http: &dyn HttpClient, art: &NormalizedCardArt) -> Option<CardArtHit> {
        let file = card_art_file_path(&self.root, art)?;
        if let Some(bytes) = read_cached_card_art(&file) {
            return Some(CardArtHit { file, bytes });
        }
        self.fetch_and_store(http, art, &file)
    }

    #[cfg(test)]
    fn fetch_and_store(
        &mut self,
        http: &dyn HttpClient,
        art: &NormalizedCardArt,
        file: &Path,
    ) -> Option<CardArtHit> {
        match fetch_card_art_upstream_from(http, art, &self.bases, self.fetch_timeout) {
            Ok(bytes) => {
                self.store_fetched(file, &bytes);
                Some(CardArtHit {
                    file: file.to_path_buf(),
                    bytes,
                })
            }
            // 全部候选失败：不写占位文件，下次仍会重试
            Err(_) => None,
        }
    }

    /// 单次回源超时（调用方在锁外回源时用，见 [`fetch_card_art_upstream_from`]）。
    #[must_use]
    pub fn fetch_timeout(&self) -> Duration {
        self.fetch_timeout
    }

    /// 锁外回源成功后的落盘段（原子写 + 定期淘汰），返回是否写成；写失败记日志。
    pub fn store_fetched(&mut self, file: &Path, bytes: &[u8]) -> bool {
        // 缓存可再生，只需原子替换；直接依赖 fs，保持原来的省 fsync 档。
        if let Err(err) =
            crate::fs::write_file_atomic(file, bytes, crate::fs::AtomicWriteOptions::fast())
        {
            // 没落盘的图下次还要回源；磁盘满、目录无权限时每张都会失败，连续失败只记第一条
            if self.write_failures == 0 {
                tracing::warn!("[card-art] 卡图写盘失败（恢复前不再逐张记录）：{err}");
            }
            self.write_failures += 1;
            return false;
        }
        if self.write_failures > 0 {
            tracing::info!(
                "[card-art] 卡图写盘恢复（此前连续失败 {} 次）",
                self.write_failures
            );
            self.write_failures = 0;
        }
        self.writes += 1;
        if self.writes.is_multiple_of(CARD_ART_SWEEP_EVERY) {
            self.sweep();
        }
        true
    }

    /// 启动时的一次整理（B4-16）：按上限淘汰 + 清掉崩溃留下的超龄临时图。
    ///
    /// 旧实现淘汰只靠「本会话第 32、64… 次落盘」触发、计数每次启动归零——写不满 32 张的会话
    /// 永不淘汰；原子写的 `.tmp` 残留也从来不清。返回 `(淘汰数, 清掉的临时文件数)`。
    pub fn startup_sweep(&self) -> (usize, usize) {
        let temps = crate::fs::cleanup_stale_temp_files(
            &self.root,
            &crate::fs::StaleTempOptions::default(),
        );
        (self.sweep(), temps.len())
    }

    /// 按文件数与总字节两道上限淘汰最旧的缓存文件（B4-16）。返回删除数量。
    pub fn sweep(&self) -> usize {
        let Ok(dir) = std::fs::read_dir(&self.root) else {
            return 0;
        };
        let mut entries: Vec<(String, f64, u64)> = Vec::new();
        for entry in dir.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !name.ends_with(".png") {
                continue;
            }
            let Ok(meta) = entry.metadata() else {
                continue; // 竞态删除：忽略
            };
            let Some(mtime) = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_nanos() as f64)
            else {
                continue;
            };
            entries.push((name, mtime, meta.len()));
        }
        let doomed = card_art_evictions_by_size(&entries, self.max_files, self.max_bytes);
        let mut removed = 0usize;
        for name in &doomed {
            let file = self.root.join(name);
            if crate::fs::remove_file_logged(&file, "[card-art] 淘汰缓存卡图") {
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
    fn invalid_disk_cache_is_refetched_and_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let mut cache = CardArtCache::new(dir.path());
        let art = tile("CS2_029");
        let file = card_art_file_path(cache.dir(), &art).unwrap();
        std::fs::create_dir_all(cache.dir()).unwrap();
        let http = StubHttpClient::new();
        let upstream = card_art_upstream_urls_with(&art, &DataSourceBases::default())[0].clone();
        http.route_bytes(&upstream, PNG);
        for corrupt in [
            b"<html>bad gateway</html>".to_vec(),
            vec![0; CARD_ART_MAX_BYTES as usize + 1],
        ] {
            std::fs::write(&file, corrupt).unwrap();
            assert!(read_cached_card_art(&file).is_none());
            assert_eq!(cache.get(&http, &art).unwrap().bytes, PNG);
            assert_eq!(std::fs::read(&file).unwrap(), PNG);
        }
        assert_eq!(http.call_count(&upstream), 2);
        assert_eq!(cache.get(&http, &art).unwrap().bytes, PNG);
        assert_eq!(http.call_count(&upstream), 2);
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
    fn evictions_take_oldest_first() {
        let entries = vec![
            ("c.png".to_string(), 30.0, 1),
            ("a.png".to_string(), 10.0, 1),
            ("b.png".to_string(), 20.0, 1),
        ];
        assert!(card_art_evictions_by_size(&entries, 3, u64::MAX).is_empty());
        assert_eq!(
            card_art_evictions_by_size(&entries, 1, u64::MAX),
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
        assert_eq!(std::fs::read(&hit.file).expect("读回缓存"), PNG);
        assert!(
            std::fs::read_dir(cache.dir())
                .expect("缓存目录")
                .all(|entry| !entry
                    .expect("目录项")
                    .file_name()
                    .to_string_lossy()
                    .ends_with(".tmp")),
            "原子写不留临时文件"
        );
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
        let urls = card_art_upstream_urls_with(&art, &DataSourceBases::default());
        stub.route_status(&urls[0], 404);
        stub.route_bytes(&urls[1], PNG.to_vec());
        let hit = cache.get(&stub, &art).expect("hit");
        assert_eq!(hit.bytes, PNG);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// F1-08 / WP-4F：配了镜像就从镜像回源，缺省地址一次都不碰。
    #[test]
    fn miss_fetches_from_the_mirror_when_configured() {
        let dir = tmp_dir("mirror");
        let bases = DataSourceBases {
            card_art: "https://art.mirror.cn/v1".to_string(),
            ..DataSourceBases::default()
        };
        let mut cache = CardArtCache::new(&dir).with_bases(bases);
        assert_eq!(cache.bases().card_art, "https://art.mirror.cn/v1");
        let art = tile("CS2_029");
        let stub = StubHttpClient::new();
        stub.route_bytes("https://art.mirror.cn/v1/tiles/CS2_029.png", PNG.to_vec());
        let hit = cache.get(&stub, &art).expect("镜像命中");
        assert_eq!(hit.bytes, PNG);
        assert_eq!(
            stub.call_count("https://art.hearthstonejson.com/v1/tiles/CS2_029.png"),
            0,
            "配了镜像就不再打缺省 CDN"
        );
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
        let file = card_art_file_path(cache.dir(), &art).expect("path");
        assert!(!file.exists(), "一次断网不得变成永久空图");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 写盘失败不算一次落盘、回 false；连续失败只计数（日志只记第一条），写成功后清零。
    #[test]
    fn write_failures_are_counted_until_a_write_succeeds() {
        let dir = tempfile::tempdir().unwrap();
        let mut cache = CardArtCache::new(dir.path());
        let file = card_art_file_path(cache.dir(), &tile("CS2_029")).unwrap();
        // 缓存目录的位置被一个普通文件占着：原子写建不了目录
        std::fs::create_dir_all(cache.dir().parent().unwrap()).unwrap();
        std::fs::write(cache.dir(), b"x").unwrap();
        assert!(!cache.store_fetched(&file, &PNG));
        assert!(!cache.store_fetched(&file, &PNG));
        assert_eq!((cache.write_failures, cache.writes), (2, 0));
        std::fs::remove_file(cache.dir()).unwrap();
        assert!(cache.store_fetched(&file, &PNG));
        assert_eq!((cache.write_failures, cache.writes), (0, 1));
        assert_eq!(std::fs::read(&file).unwrap(), PNG);
    }

    /// B4-16：只按文件数封顶时整卡图最坏约 500 MB；总字节超限同样按 mtime 最旧淘汰。
    #[test]
    fn sweep_evicts_by_total_bytes() {
        let dir = tmp_dir("sweep-bytes");
        let cache = CardArtCache {
            max_bytes: 2_500,
            ..CardArtCache::new(&dir)
        };
        std::fs::create_dir_all(cache.dir()).expect("mkdir");
        for name in ["a.png", "b.png", "c.png"] {
            std::fs::write(cache.dir().join(name), vec![0u8; 1_000]).expect("write");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(cache.sweep(), 1, "3000 字节 > 2500：删最旧一张");
        assert!(!cache.dir().join("a.png").exists());
        assert!(cache.dir().join("c.png").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// IR-C-12：命中刷新访问时刻，淘汰按最近访问——旧实现命中不刷新 mtime，实为按写入时刻 FIFO，
    /// 最早缓存的常用卡图最先被删。
    #[test]
    fn hits_refresh_recency_so_sweep_is_lru() {
        let dir = tmp_dir("lru");
        let mut cache = CardArtCache {
            max_files: 2,
            ..CardArtCache::new(&dir)
        };
        std::fs::create_dir_all(cache.dir()).expect("mkdir");
        let arts = [tile("AAA_001"), tile("BBB_002"), tile("CCC_003")];
        let now = std::time::SystemTime::now();
        for (i, art) in arts.iter().enumerate() {
            let file = card_art_file_path(cache.dir(), art).expect("path");
            std::fs::write(&file, PNG).expect("write");
            // 写入时刻递增：a 最早（3 h 前）、c 最近（1 h 前）
            let when = now - Duration::from_secs(3600 * (3 - i as u64));
            std::fs::File::options()
                .write(true)
                .open(&file)
                .and_then(|f| f.set_modified(when))
                .expect("设 mtime");
        }
        let stub = StubHttpClient::new();
        assert!(cache.get(&stub, &arts[0]).is_some(), "a 命中");
        assert_eq!(cache.sweep(), 1);
        let exists =
            |art: &NormalizedCardArt| card_art_file_path(cache.dir(), art).expect("path").exists();
        assert!(exists(&arts[0]), "刚命中的 a 留下");
        assert!(!exists(&arts[1]), "最久没访问的 b 被删");
        assert!(exists(&arts[2]));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn evictions_by_size_honour_both_limits() {
        let entries = vec![
            ("a.png".to_string(), 1.0, 100),
            ("b.png".to_string(), 2.0, 100),
            ("c.png".to_string(), 3.0, 100),
        ];
        assert!(card_art_evictions_by_size(&entries, 3, 300).is_empty());
        assert_eq!(
            card_art_evictions_by_size(&entries, 2, 1_000),
            vec!["a.png"]
        );
        assert_eq!(
            card_art_evictions_by_size(&entries, 10, 150),
            vec!["a.png", "b.png"]
        );
    }

    /// B4-16：启动整理清掉崩溃留下的超龄临时图（非本进程、超过 1 h）。
    #[test]
    fn startup_sweep_removes_stale_temp_files() {
        let dir = tmp_dir("sweep-tmp");
        let cache = CardArtCache::new(&dir);
        std::fs::create_dir_all(cache.dir()).expect("mkdir");
        let stale = cache.dir().join(".tile_X.png.999999.0011aabb.tmp");
        std::fs::write(&stale, b"x").expect("write");
        let old = std::time::SystemTime::now() - std::time::Duration::from_secs(3 * 3600);
        std::fs::File::options()
            .write(true)
            .open(&stale)
            .and_then(|f| f.set_modified(old))
            .expect("设 mtime");
        let (_, temps) = cache.startup_sweep();
        assert_eq!(temps, 1);
        assert!(!stale.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sweep_evicts_over_limit() {
        let dir = tmp_dir("sweep");
        let cache = CardArtCache {
            max_files: 1,
            ..CardArtCache::new(&dir)
        };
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
