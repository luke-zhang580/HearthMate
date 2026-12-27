//! `card-art:` 自定义协议。
//!
//! 渲染层把卡图当普通图片用：`<img src="card-art://localhost/tile/EX1_001.png">`。
//! 磁盘缓存本体在 hm-data（`hm_data::art`）；这里只做**协议接线**：
//! 从请求 URI 取缓存键、交给缓存层、把字节拼成 HTTP 响应。
//!
//! # 为什么只看 path、不看 host
//!
//! 两个平台的 webview 把同一个 `card-art://…` 展开成不同形状：
//!
//! | 平台 | 实际请求 URI |
//! | --- | --- |
//! | Linux / WebKitGTK | `card-art://localhost/tile/EX1_001.png` |
//! | Windows / WebView2 | `http://card-art.localhost/tile/EX1_001.png` |
//!
//! 两者的 **path 一致**（`/tile/EX1_001.png`），host 不一致。所以缓存键一律取
//! `request.uri().path()` 去掉前导 `/`，不分平台判 host——判 host 的写法在另一个平台上
//! 必然落空，而且是「图全不显示、日志没异常」的那种落空。
//! `hm_data::art::parse_card_art_key` 对带 / 不带前导斜杠都兼容。

use tauri::http::{Response, StatusCode};

/// 协议名（与渲染层的 `card-art://` 一致）。
pub const SCHEME: &str = "card-art";

/// 请求 URI → 缓存键：取 path 去前导 `/`，并做一次百分号解码（`decodeURIComponent` 口径，非法序列整体作废）。
///
/// 返回空串表示「这不是一个合法的卡图请求」，调用方回 400。
#[must_use]
pub fn cache_key_from_path(path: &str) -> String {
    let trimmed = path.trim_start_matches('/');
    let Some(key) = hm_contract::jsfmt::percent_decode(trimmed) else {
        return String::new();
    };
    // 缓存键会被 hm-data 拼进文件路径：路径穿越按解码后的键查（`%2e%2e%2f`、`%5c`）。解码出来的 `/`（`%2f`）
    // 与空段同样不认，键的层级只能来自原样的 `/`
    let encoded_slash = key.matches('/').count() != trimmed.matches('/').count();
    if encoded_slash
        || key.contains("..")
        || key.contains('\\')
        || key.split('/').any(str::is_empty)
    {
        return String::new();
    }
    key
}

/// 按扩展名给 `Content-Type`；认不出按 `application/octet-stream`。
#[must_use]
pub fn content_type_for(key: &str) -> &'static str {
    match key.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()) {
        Some(e) if e == "png" => "image/png",
        Some(e) if e == "jpg" || e == "jpeg" => "image/jpeg",
        Some(e) if e == "webp" => "image/webp",
        Some(e) if e == "avif" => "image/avif",
        _ => "application/octet-stream",
    }
}

/// 按字节魔数给 `Content-Type`，认不出再按扩展名（[`content_type_for`]）。真机缺陷 #15：战棋英雄的
/// 原画代图是 JPEG，键却是 `.png`；国服官网兜底图同理可能不是 PNG。
#[must_use]
pub fn content_type_of(bytes: &[u8], key: &str) -> &'static str {
    if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        "image/jpeg"
    } else if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        "image/png"
    } else {
        content_type_for(key)
    }
}

/// 回源工作线程数（对齐 Chromium 同源 HTTP/1.1 的 6 路并发连接上限）。
pub const ART_FETCH_WORKERS: usize = 6;
/// 协议请求未命中时最多等回源多久（与单次回源超时同为 5 s：上游不可达时
/// 首屏 tile 在 5 s 内给出确定结果，旧值 10 s 期间 tile 一直空白）。
pub const ART_WAIT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);
/// 品质预加载的完成预算：CDN 两档（各 5 s）+ 官网检索（2 × 15 s）+ 品质图（5 s），
/// 余量留给重试退避和排队。普通图已并行显示；到期仍未完成则保留普通图，阻塞等待不会无限延长。
pub const ART_PREMIUM_WAIT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(60);
/// 回源全失败（上游 404 / 不可达）后的负缓存：期间同一张图直接 404，不再排回源。
pub const ART_NEGATIVE_TTL: std::time::Duration = std::time::Duration::from_secs(5 * 60);
/// 等回源**超时**后的短负缓存：上游「超时型」不可达（丢包而非拒连）时，回源在后台
/// 还没跑完，协议请求已经等满——旧实现不记，容器每重建一次就再等满一轮、再占一条阻塞线程。
/// 期间同一张图直接 404；后台回源成功即撤销（下次重建当场命中），失败改记 [`ART_NEGATIVE_TTL`]。
pub const ART_TIMEOUT_NEGATIVE_TTL: std::time::Duration = std::time::Duration::from_secs(30);
/// 负缓存条数上限（超出时先剔掉已过期的）。
const ART_NEGATIVE_MAX: usize = 2048;
/// 战棋整卡图的原画代图（真机缺陷 #15）在内存里留多久：与 [`ART_NEGATIVE_TTL`] 同为 5 分钟——期间同键
/// 直接回它、不再回源；到期后下一次请求从 `render` 档重新试起，上游补了整卡图即按 `render` 键落盘。
/// 写盘失败的回源结果同样留这么久，到期后重新回源、再试落盘。
pub const ART_FALLBACK_TTL: std::time::Duration = ART_NEGATIVE_TTL;
/// 内存里的图条数上限（原画代图一局战棋至多十来位英雄、单张约 50 KB；写盘失败的回源结果同表）。
const ART_FALLBACK_MAX: usize = 64;
/// 内存里的图总字节上限，与 [`ART_FALLBACK_MAX`] 同时生效：写盘失败的回源结果单张至多
/// [`hm_data::art::cache::CARD_ART_MAX_BYTES`]（2 MiB），最坏也留得下 8 张；按实测约 430 KB 的
/// 512px 整卡图约 38 张，够一屏悬浮层。
const ART_FALLBACK_MAX_BYTES: u64 = 8 * hm_data::art::cache::CARD_ART_MAX_BYTES;

/// 一次回源的结果槽：工作线程填 `Some(成功与否)` 后唤醒所有等它的协议请求。
#[derive(Debug, Default)]
pub struct ArtWaiter {
    done: std::sync::Mutex<Option<bool>>,
    cv: std::sync::Condvar,
}

impl ArtWaiter {
    /// 等结果，最多 `timeout`；超时返回 `None`。
    pub fn wait(&self, timeout: std::time::Duration) -> Option<bool> {
        let guard = self
            .done
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let (guard, _) = self
            .cv
            .wait_timeout_while(guard, timeout, |done| done.is_none())
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *guard
    }

    fn finish(&self, ok: bool) {
        *self
            .done
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(ok);
        self.cv.notify_all();
    }
}

/// 卡图回源池：**单飞集合**（同一缓存键在途只回源一次）+ **有界工作线程**。
///
/// 以前每次未命中新起一条 OS 线程、无去重，且回源全程持着 `Stores.art` 锁——
/// 同步协议处理器在 UI 线程上算路径也要拿这把锁，于是悬浮层一屏卡图未命中就能把界面卡住。
/// 现在：下载在锁外（[`hm_data::art::cache::fetch_card_art_upstream_from`]），只有落盘 / 淘汰
/// （[`hm_data::art::cache::CardArtCache::store_fetched`]）取锁。
///
/// 在途键带结果槽（[`ArtWaiter`]），协议请求可以等这一次回源的结果再回 200 / 404；
/// 回源全失败记负缓存 [`ART_NEGATIVE_TTL`]，
/// 等回源超时记短负缓存 [`ART_TIMEOUT_NEGATIVE_TTL`]。
///
/// 工作线程懒启动；任务自带 `Arc<dyn ArtSink>`（生产是 `Stores`），池本身不持有它（sink 析构即关通道、
/// 线程退出）。
#[derive(Debug, Default)]
struct ArtQueueState {
    jobs: std::collections::VecDeque<ArtJob>,
    closed: bool,
}

/// 后进先出（LIFO）回源工作栈：最新悬停卡与首屏牌面优先出队，已被重新悬停的排队项就地提至栈顶。
#[derive(Debug, Default)]
struct ArtQueue {
    state: std::sync::Mutex<ArtQueueState>,
    cv: std::sync::Condvar,
}

impl ArtQueue {
    fn push_lifo(&self, job: ArtJob) -> bool {
        let mut guard = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if guard.closed {
            return false;
        }
        guard.jobs.push_front(job);
        self.cv.notify_one();
        true
    }

    fn promote(&self, key: &str) {
        let mut guard = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(pos) = guard.jobs.iter().position(|j| j.key == key) {
            if pos > 0 {
                if let Some(job) = guard.jobs.remove(pos) {
                    guard.jobs.push_front(job);
                }
            }
        }
    }

    fn pop(&self) -> Option<ArtJob> {
        let guard = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut guard = self
            .cv
            .wait_while(guard, |s| s.jobs.is_empty() && !s.closed)
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.jobs.pop_front()
    }

    fn close(&self) {
        let mut guard = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.closed = true;
        self.cv.notify_all();
    }
}

#[derive(Debug, Default)]
pub struct ArtFetchPool {
    /// 官网检索额度只由回源管线消费；卡面详情现在只读本地。
    official_limiter: CardArtLimiter,
    inflight: std::sync::Mutex<std::collections::HashMap<String, std::sync::Arc<ArtWaiter>>>,
    /// 负缓存：键 → **到期时刻**（两种时长共用一张表）。
    failed: std::sync::Mutex<std::collections::HashMap<String, std::time::Instant>>,
    /// 只在内存里的图：键 → (到期时刻, 字节)。原画代图（真机缺陷 #15）与写盘失败的回源结果，
    /// 见 [`ART_FALLBACK_TTL`]。
    held: std::sync::Mutex<std::collections::HashMap<String, (std::time::Instant, Vec<u8>)>>,
    queue: std::sync::Mutex<Option<std::sync::Arc<ArtQueue>>>,
}

impl Drop for ArtFetchPool {
    fn drop(&mut self) {
        if let Some(q) = self
            .queue
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
        {
            q.close();
        }
    }
}

/// 卡图回源的宿主口子：回源池与协议体只经它拿缓存根、取数客户端与落盘，
/// **不引用 `crate::stores` / `crate::context`**。生产实现是 `Stores`（stores.rs：回源在锁外，
/// 只有落盘取 `art` 锁）；单测可换假 sink。
///
/// `Send + Sync`：任务带着 `Arc<dyn ArtSink>` 进回源工作线程。
pub trait ArtSink: Send + Sync {
    /// 回源池本身（任务收尾时回到这里填结果槽、记负缓存）。
    fn art_fetch(&self) -> &ArtFetchPool;
    /// 卡图缓存根目录（不可变，无锁）。
    fn card_art_root(&self) -> &std::path::Path;
    /// 同一印次在卡库中的确切写法，用于大小写敏感的卡图回源。
    fn art_printing_id(&self, card_id: &str) -> Option<String>;
    /// 当前取数客户端。
    fn http(&self) -> std::sync::Arc<dyn hm_data::net::HttpClient>;
    /// 单次回源超时与数据源基址（卡图镜像），一次取 `art` 锁读出。
    fn art_fetch_config(&self) -> (std::time::Duration, hm_data::net::DataSourceBases);
    /// 锁外回源拿到的字节落盘（[`hm_data::art::cache::CardArtCache::store_fetched`]，写失败由它记日志），
    /// 返回是否写成。
    fn store_fetched_art(&self, file: &std::path::Path, bytes: &[u8]) -> bool;
    /// CDN 缺品质图时按卡库身份查询官网并下载对应品质，不能返回普通图。
    fn official_premium_art(
        &self,
        http: &dyn hm_data::net::HttpClient,
        art: &hm_data::art::url::NormalizedCardArt,
        timeout: std::time::Duration,
    ) -> Option<Vec<u8>>;
    /// 国服官网卡库兜底：设置开启、中文整卡图、卡库里查得到时才试；不适用或没拿到图返回
    /// `None`，失败由实现方如实记账（状态页「网络」行）。
    fn cn_fallback_art(
        &self,
        http: &dyn hm_data::net::HttpClient,
        art: &hm_data::art::url::NormalizedCardArt,
    ) -> Option<Vec<u8>>;
    /// 协议请求等一次回源的预算：离线快照模式下收紧到快超时。
    fn art_wait_budget(&self, base: std::time::Duration) -> std::time::Duration;
}

struct ArtJob {
    key: String,
    art: hm_data::art::url::NormalizedCardArt,
    sink: std::sync::Arc<dyn ArtSink>,
}

impl std::fmt::Debug for ArtJob {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ArtJob")
            .field("key", &self.key)
            .field("art", &self.art)
            .finish_non_exhaustive()
    }
}

impl ArtFetchPool {
    pub fn allow_official_fetch(&self, now_ms: i64) -> bool {
        let (mut limiter, _) = crate::supervise::lock_recover(&self.official_limiter.0);
        limiter.allow(now_ms)
    }

    /// 排（或并入）一次回源并等结果，最多 `timeout`。返回回源是否成功；
    /// 负缓存期内 / 原画代图未到期 / 超时 / 池不可用返回 `false`。
    pub fn request_and_wait<S: ArtSink + 'static>(
        &self,
        sink: &std::sync::Arc<S>,
        art: hm_data::art::url::NormalizedCardArt,
        timeout: std::time::Duration,
    ) -> bool {
        let key = hm_data::art::url::card_art_cache_key(&art);
        let Some((waiter, _)) = self.enqueue(sink, art) else {
            return false;
        };
        match waiter.wait(timeout) {
            Some(ok) => ok,
            None => {
                // 等满仍没结果（上游超时型不可达）——记短负缓存，重建时不再等满一轮
                self.note_wait_timeout(&key);
                false
            }
        }
    }

    /// 这张图是否在负缓存期内（上游刚回过全失败，或刚等回源超时）。
    #[must_use]
    pub fn recently_failed(&self, key: &str) -> bool {
        self.failed
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(key)
            .is_some_and(|until| std::time::Instant::now() < *until)
    }

    /// 等回源超时：回源仍在途时记 [`ART_TIMEOUT_NEGATIVE_TTL`]（已有更长的负缓存不缩短；
    /// 回源恰好已收尾则不记——成功的已落盘，失败的已记长负缓存）。
    fn note_wait_timeout(&self, key: &str) {
        let still_inflight = self
            .inflight
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .contains_key(key);
        if !still_inflight {
            return;
        }
        let until = std::time::Instant::now() + ART_TIMEOUT_NEGATIVE_TTL;
        let mut failed = self
            .failed
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        Self::prune_negative(&mut failed);
        let entry = failed.entry(key.to_string()).or_insert(until);
        if *entry < until {
            *entry = until;
        }
    }

    /// 负缓存到上限时先剔掉已过期的。
    fn prune_negative(failed: &mut std::collections::HashMap<String, std::time::Instant>) {
        if failed.len() >= ART_NEGATIVE_MAX {
            let now = std::time::Instant::now();
            failed.retain(|_, until| now < *until);
        }
    }

    /// 返回结果槽与「是否新排了任务」；负缓存期内、原画代图未到期时返回 `None`。
    fn enqueue<S: ArtSink + 'static>(
        &self,
        sink: &std::sync::Arc<S>,
        art: hm_data::art::url::NormalizedCardArt,
    ) -> Option<(std::sync::Arc<ArtWaiter>, bool)> {
        let key = hm_data::art::url::card_art_cache_key(&art);
        if self.recently_failed(&key) || self.peek_held(&key, |_| ()).is_some() {
            return None;
        }
        let waiter = {
            let mut inflight = self
                .inflight
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(existing) = inflight.get(&key) {
                let waiter = std::sync::Arc::clone(existing);
                drop(inflight);
                if let Some(q) = self
                    .queue
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .as_ref()
                {
                    q.promote(&key);
                }
                return Some((waiter, false));
            }
            let waiter = std::sync::Arc::new(ArtWaiter::default());
            inflight.insert(key.clone(), std::sync::Arc::clone(&waiter));
            waiter
        };
        let sink: std::sync::Arc<dyn ArtSink> = std::sync::Arc::<S>::clone(sink);
        let job = ArtJob {
            key: key.clone(),
            art,
            sink,
        };
        let sent = self.work_queue().is_some_and(|q| q.push_lifo(job));
        if !sent {
            // 池不可用不算上游失败：不进负缓存
            self.complete(&key, None);
            tracing::warn!("[card-art] 回源池不可用，本次跳过：{key}");
            return None;
        }
        Some((waiter, true))
    }

    /// 内存里还没到期的图（原画代图，或写盘失败的回源结果）。
    #[must_use]
    pub fn held_fallback(&self, key: &str) -> Option<Vec<u8>> {
        self.peek_held(key, <[u8]>::to_vec)
    }

    fn peek_held<R>(&self, key: &str, f: impl FnOnce(&[u8]) -> R) -> Option<R> {
        let held = self
            .held
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        held.get(key)
            .filter(|(until, _)| std::time::Instant::now() < *until)
            .map(|(_, bytes)| f(bytes))
    }

    /// 记一张只在内存里的图，[`ART_FALLBACK_TTL`] 后作废；放进这张会超条数（[`ART_FALLBACK_MAX`]）或
    /// 字节（[`ART_FALLBACK_MAX_BYTES`]）上限时先剔过期的，仍超则按到期时刻从最早的剔起，直到放得下。
    fn hold_fallback(&self, key: &str, bytes: Vec<u8>) {
        let mut held = self
            .held
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let now = std::time::Instant::now();
        held.remove(key);
        let incoming = bytes.len() as u64;
        let over = |held: &std::collections::HashMap<String, (std::time::Instant, Vec<u8>)>| {
            let total: u64 = held.values().map(|(_, b)| b.len() as u64).sum();
            held.len() >= ART_FALLBACK_MAX || total + incoming > ART_FALLBACK_MAX_BYTES
        };
        if over(&held) {
            held.retain(|_, (until, _)| now < *until);
        }
        while over(&held) {
            let Some(oldest) = held
                .iter()
                .min_by_key(|(_, (until, _))| *until)
                .map(|(k, _)| k.clone())
            else {
                break;
            };
            held.remove(&oldest);
        }
        held.insert(key.to_string(), (now + ART_FALLBACK_TTL, bytes));
    }

    /// 在途键数。
    #[cfg(test)]
    #[must_use]
    pub fn inflight(&self) -> usize {
        self.inflight
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .len()
    }

    /// 一次回源收尾：出在途集合、填结果槽；`Some(false)`（上游全失败）记负缓存。
    fn complete(&self, key: &str, ok: Option<bool>) {
        let waiter = self
            .inflight
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(key);
        {
            let mut failed = self
                .failed
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            match ok {
                Some(false) => {
                    Self::prune_negative(&mut failed);
                    failed.insert(
                        key.to_string(),
                        std::time::Instant::now() + ART_NEGATIVE_TTL,
                    );
                }
                // 成功：撤掉负缓存（含等超时记下的短负缓存）
                Some(true) => {
                    failed.remove(key);
                }
                None => {}
            }
        }
        if let Some(waiter) = waiter {
            waiter.finish(ok.unwrap_or(false));
        }
    }

    /// 取工作栈；第一次调用时起 [`ART_FETCH_WORKERS`] 条工作线程。
    fn work_queue(&self) -> Option<std::sync::Arc<ArtQueue>> {
        let mut slot = self
            .queue
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if slot.is_none() {
            let q = std::sync::Arc::new(ArtQueue::default());
            let mut started = 0usize;
            for i in 0..ART_FETCH_WORKERS {
                let worker_q = std::sync::Arc::clone(&q);
                let spawned = std::thread::Builder::new()
                    .name(format!("card-art-fetch-{i}"))
                    .spawn(move || art_worker(&worker_q));
                match spawned {
                    Ok(_) => started += 1,
                    Err(e) => tracing::warn!("[card-art] 起回源线程失败：{e}"),
                }
            }
            if started == 0 {
                return None;
            }
            *slot = Some(q);
        }
        slot.clone()
    }
}

fn art_worker(queue: &ArtQueue) {
    while let Some(job) = queue.pop() {
        // 品质请求等任务完成；单个下载异常也必须填结果槽，不能丢下等待者或终止整条工作线程。
        let ok =
            crate::supervise::guard_main("card-art 回源", || run_art_job(&job)).unwrap_or(false);
        job.sink.art_fetch().complete(&job.key, Some(ok));
    }
}

/// 一次回源：锁外下载，只有落盘取 `art` 锁。返回之后磁盘上或内存里（原画代图，真机缺陷 #15；写盘失败的
/// 回源结果）有没有这张图。
fn run_art_job(job: &ArtJob) -> bool {
    let sink = job.sink.as_ref();
    let Some(file) = hm_data::art::cache::card_art_file_path(sink.card_art_root(), &job.art) else {
        return false;
    };
    // 排队期间别的请求可能已经落过盘
    if std::fs::metadata(&file).is_ok_and(|m| m.len() > 0) {
        return true;
    }
    let http = sink.http();
    // 基址取自覆盖文件（卡图镜像）
    let (timeout, bases) = sink.art_fetch_config();
    match hm_data::art::cache::fetch_card_art_upstream_from(
        http.as_ref(),
        &job.art,
        &bases,
        timeout,
    ) {
        Ok(bytes) => {
            persist_or_hold(job, &file, bytes);
            true
        }
        Err(err) => {
            if let Some(bytes) = sink.official_premium_art(http.as_ref(), &job.art, timeout) {
                persist_or_hold(job, &file, bytes);
                return true;
            }
            // 国服官网卡库兜底（设置开启、中文整卡图）
            if let Some(bytes) = sink.cn_fallback_art(http.as_ref(), &job.art) {
                persist_or_hold(job, &file, bytes);
                return true;
            }
            // 普通整卡多级降级回退：同语言 256 -> enUS 512/256 -> 512x 方幅原画 -> 本地/上游 tile。
            // 次级整卡与 tile 仅写入各自真实缓存键，对原请求一律走内存 hold_fallback（no-store），绝不污染原 render 键。
            for cand in hm_data::art::url::card_art_secondary_render_candidates(&job.art) {
                if let Some(cand_path) =
                    hm_data::art::cache::card_art_file_path(sink.card_art_root(), &cand)
                {
                    if let Some(bytes) = hm_data::art::cache::read_cached_card_art(&cand_path) {
                        job.sink.art_fetch().hold_fallback(&job.key, bytes);
                        return true;
                    }
                    if let Ok(bytes) = hm_data::art::cache::fetch_card_art_upstream_from(
                        http.as_ref(),
                        &cand,
                        &bases,
                        timeout,
                    ) {
                        let _ = sink.store_fetched_art(&cand_path, &bytes);
                        job.sink.art_fetch().hold_fallback(&job.key, bytes);
                        return true;
                    }
                }
            }
            if let Some(url) = hm_data::art::url::card_art_original_fallback_url(&job.art, &bases) {
                let req = hm_data::net::HttpRequest::new(
                    url,
                    hm_data::art::cache::CARD_ART_MAX_BYTES,
                    timeout,
                );
                let fetched = http
                    .fetch_bytes_limited(&req)
                    .ok()
                    .filter(|b| hm_data::art::cache::looks_like_image(b));
                if let Some(bytes) = fetched {
                    tracing::info!(
                        "[card-art] 整卡渲染图缺图，改用 512x 原画（不落 render 键）：{}",
                        job.key
                    );
                    job.sink.art_fetch().hold_fallback(&job.key, bytes);
                    return true;
                }
            }
            if let Some(url) = hm_data::art::url::card_art_tile_fallback_url(&job.art, &bases) {
                if let Some(tile_art) = hm_data::art::url::normalize_card_art(
                    &job.art.card_id,
                    hm_data::art::url::CardArtKind::Tile,
                    None,
                    None,
                    None,
                ) {
                    let tile_path =
                        hm_data::art::cache::card_art_file_path(sink.card_art_root(), &tile_art);
                    if let Some(bytes) = tile_path
                        .as_deref()
                        .and_then(hm_data::art::cache::read_cached_card_art)
                    {
                        job.sink.art_fetch().hold_fallback(&job.key, bytes);
                        return true;
                    }
                    let req = hm_data::net::HttpRequest::new(
                        url,
                        hm_data::art::cache::CARD_ART_MAX_BYTES,
                        timeout,
                    );
                    let fetched = http
                        .fetch_bytes_limited(&req)
                        .ok()
                        .filter(|b| hm_data::art::cache::looks_like_image(b));
                    if let Some(bytes) = fetched {
                        if let Some(tp) = tile_path.as_deref() {
                            let _ = sink.store_fetched_art(tp, &bytes);
                        }
                        job.sink.art_fetch().hold_fallback(&job.key, bytes);
                        return true;
                    }
                }
            }
            if job.art.kind == hm_data::art::url::CardArtKind::Render
                && hm_data::art::url::is_battlegrounds_art_id(&job.art.card_id)
            {
                // 真机缺陷 #15：战棋整卡图 render / bgs 两档都没拿到时留一行（负缓存限频：同键 5 分钟至多一次），
                // 下一轮真机据此区分「上游两档都缺图」（末次错误为空 / 404）与「网络不通」
                tracing::info!(
                    "[card-art] 战棋整卡图回源未命中：{}（末次错误：{}）",
                    hm_data::art::url::card_art_cache_key(&job.art),
                    err.as_deref().unwrap_or("无，均为非图片响应")
                );
            } else {
                tracing::debug!(
                    "[card-art] 回源未命中：{}（末次错误：{}）",
                    job.art.card_id,
                    err.as_deref().unwrap_or("无，均为非图片响应")
                );
            }
            false
        }
    }
}

/// 回源拿到的字节落盘；写盘失败（磁盘满、缓存目录无权限）时同原画代图一样只留在内存里 [`ART_FALLBACK_TTL`]，
/// 这次请求照样回图，期间同键不再回源。
fn persist_or_hold(job: &ArtJob, file: &std::path::Path, bytes: Vec<u8>) {
    if !job.sink.store_fetched_art(file, &bytes) {
        job.sink.art_fetch().hold_fallback(&job.key, bytes);
    }
}

/// 协议的业务体（无 Tauri，便于测试）。
///
/// 磁盘命中即返回字节；普通图未命中最多等 [`ART_WAIT_TIMEOUT`]，品质预加载等 [`ART_PREMIUM_WAIT_TIMEOUT`]。
/// UI 并行展示普通图，品质请求晚到时由 `onload` 升级；不因 5 秒预算提前丢掉升级机会。
/// 回源拿到了就当次回图（写盘失败时回内存里那份），否则 404（旧实现
/// 当次回 404、只在后台排回源，而列表行 tile 是 CSS 背景图，没有 error 事件也没有回退链，要等容器重建才补上）。
/// 回源全失败记负缓存 [`ART_NEGATIVE_TTL`]，等满超时记短负缓存 [`ART_TIMEOUT_NEGATIVE_TTL`]，
/// 期间同一张图直接 404。
/// 本函数跑在阻塞线程池里（协议处理器 `ipc::cards::card_art_protocol`），等待不占 webview / tokio 工作线程。
/// `stores` 是 [`ArtSink`]（生产是 `Stores`；`None` = 宿主还没装好存储，回 404）。
#[must_use]
pub fn respond<S: ArtSink + 'static>(
    stores: Option<&std::sync::Arc<S>>,
    path: &str,
) -> Response<Vec<u8>> {
    // 离线快照模式下只等快超时（后台回源照旧跑完，落盘后下次命中）
    let wait = stores.map_or(ART_WAIT_TIMEOUT, |s| s.art_wait_budget(ART_WAIT_TIMEOUT));
    respond_with_wait(stores, path, wait)
}

fn respond_with_wait<S: ArtSink + 'static>(
    stores: Option<&std::sync::Arc<S>>,
    path: &str,
    wait: std::time::Duration,
) -> Response<Vec<u8>> {
    let key = cache_key_from_path(path);
    if key.is_empty() {
        return error_response(StatusCode::BAD_REQUEST);
    }
    let Some(stores) = stores else {
        return error_response(StatusCode::NOT_FOUND);
    };
    let Some(mut art) = hm_data::art::url::parse_card_art_key(&key) else {
        return error_response(StatusCode::BAD_REQUEST);
    };
    if let Some(card_id) = stores.art_printing_id(&art.card_id) {
        art.card_id = card_id;
    }
    let pool = stores.art_fetch();
    let held_key = hm_data::art::url::card_art_cache_key(&art);
    // 命中刷新访问时刻：缓存淘汰按最近访问而不是写入时刻。
    // 卡图按内容寻址（文件名带版本），可以长缓存
    let read = |candidate: &hm_data::art::url::NormalizedCardArt| {
        let path = hm_data::art::cache::card_art_file_path(stores.card_art_root(), candidate)?;
        hm_data::art::cache::read_cached_card_art(&path)
    };
    let disk = || {
        if let Some(bytes) = read(&art) {
            return Some((bytes, "public, max-age=31536000, immutable"));
        }
        // The gallery and the detail panel display the same localized face at two sizes.
        if art.kind == hm_data::art::url::CardArtKind::Render && art.size == 256 {
            return read(&hm_data::art::url::NormalizedCardArt {
                size: 512,
                ..art.clone()
            })
            .map(|bytes| (bytes, "no-store"));
        }
        None
    };
    // 真机缺陷 #15 及统一多级回退：代图只在内存里短时持有，不让 WebView 长缓存；离线快超时未跑完回源时也检查本地已有的次级整卡或小图。
    let held = || pool.held_fallback(&held_key).map(|b| (b, "no-store"));
    let disk_secondary = || {
        for cand in hm_data::art::url::card_art_secondary_render_candidates(&art) {
            if let Some(bytes) = read(&cand) {
                return Some((bytes, "no-store"));
            }
        }
        if art.kind == hm_data::art::url::CardArtKind::Render
            && art.premium == hm_data::art::url::CardArtPremium::Plain
        {
            if let Some(tile_art) = hm_data::art::url::normalize_card_art(
                &art.card_id,
                hm_data::art::url::CardArtKind::Tile,
                None,
                None,
                None,
            ) {
                if let Some(bytes) = read(&tile_art) {
                    return Some((bytes, "no-store"));
                }
            }
        }
        None
    };
    let hit = disk().or_else(held).or_else(|| {
        let budget = if art.premium == hm_data::art::url::CardArtPremium::Plain {
            wait
        } else {
            ART_PREMIUM_WAIT_TIMEOUT
        };
        let _ok = pool.request_and_wait(stores, art.clone(), budget);
        disk().or_else(held).or_else(disk_secondary)
    });
    let Some((bytes, cache_control)) = hit else {
        return error_response(StatusCode::NOT_FOUND);
    };
    Response::builder()
        .status(StatusCode::OK)
        .header("Content-Type", content_type_of(&bytes, &key))
        .header("Cache-Control", cache_control)
        .body(bytes)
        .unwrap_or_else(|_| error_response(StatusCode::INTERNAL_SERVER_ERROR))
}

pub(crate) fn error_response(status: StatusCode) -> Response<Vec<u8>> {
    Response::builder()
        .status(status)
        .body(Vec::new())
        .unwrap_or_else(|_| Response::new(Vec::new()))
}

/// 官网品质图检索额度，随 [`ArtFetchPool`] 持有；缓存命中与本地卡面详情不消耗额度。
#[derive(Debug)]
pub struct CardArtLimiter(pub std::sync::Mutex<crate::renderer_log_gate::RateLimiter>);

impl Default for CardArtLimiter {
    fn default() -> Self {
        Self(std::sync::Mutex::new(
            crate::renderer_log_gate::RateLimiter::new(
                hm_domain::ipc_validate::CARD_DETAILS_FETCH_WINDOW_MS,
                hm_domain::ipc_validate::CARD_DETAILS_FETCH_MAX,
            ),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::{cache_key_from_path, content_type_for, CardArtLimiter};
    use crate::renderer_log_gate::RateLimiter;
    use hm_domain::ipc_validate::{CARD_DETAILS_FETCH_MAX, CARD_DETAILS_FETCH_WINDOW_MS};

    /// 闸门放行前被锁挡住的线程永远拿不到结果，所以门限只需吸收多路构建同跑时的调度延迟。
    const UNBLOCKED_WITHIN: std::time::Duration = std::time::Duration::from_secs(5);

    #[test]
    fn rate_limiter_slides_and_does_not_self_extend() {
        let mut rl = RateLimiter::new(1000, 2);
        assert!(rl.allow(0));
        assert!(rl.allow(100));
        assert!(!rl.allow(200), "超额");
        assert_eq!(rl.pending(), 2, "超额不记账，窗口不会被顶满");
        assert!(rl.allow(1100), "第一次已滑出窗口");
    }

    /// 卡面外联缺省窗口：`CardArtLimiter::default()` 取 `hm_domain::ipc_validate` 的 `CARD_DETAILS_FETCH_*`。
    #[test]
    fn card_art_limiter_default_uses_card_details_window() {
        let limiter = CardArtLimiter::default();
        let mut rl = limiter.0.lock().expect("未中毒");
        for i in 0..CARD_DETAILS_FETCH_MAX {
            assert!(
                rl.allow(i64::try_from(i).expect("小整数")),
                "第 {i} 次应放行"
            );
        }
        assert!(!rl.allow(0), "窗口内超额");
        assert!(rl.allow(CARD_DETAILS_FETCH_WINDOW_MS + 1), "整窗滑出后恢复");
    }

    /// 官网检索在途（HTTP 桩卡在闸门上）时，`official` 锁在 [`UNBLOCKED_WITHIN`] 内取得到——以前整段持锁
    /// 出网，并发的品质卡详情（哪怕命中缓存）都排在它后面。放行后结果照常写回，再查命中、不再出网。
    #[test]
    fn official_fetch_runs_outside_the_cache_lock() {
        use crate::test_support::{within, GatedHttp};
        use std::sync::Arc;
        use std::time::Duration;
        const GOLD: &str = "https://d15f34w2p8l1cc.cloudfront.net/hearthstone/g.png";
        let dir = tempfile::tempdir().expect("临时目录");
        let stores = crate::stores::test_stores(dir.path());
        let body = serde_json::json!({ "cards": [{ "id": 7, "imageGold": GOLD }] }).to_string();
        let (http, entered) = GatedHttp::new(move |_| Ok(body.clone().into_bytes()));
        stores.set_http_for_test(http.clone());
        let miss = {
            let stores = Arc::clone(&stores);
            std::thread::spawn(move || {
                stores.official_images(stores.http().as_ref(), 7, "Gilded", "en")
            })
        };
        entered
            .recv_timeout(Duration::from_secs(10))
            .expect("检索没发出去");
        let probed = within(UNBLOCKED_WITHIN, {
            let stores = Arc::clone(&stores);
            move || stores.with_official(|c| c.len())
        });
        http.open();
        let (len, _) = probed.expect("官网检索在途时 official 锁被挡住");
        assert_eq!(len, 0, "在途时还没写回");
        let images = miss.join().expect("检索线程").expect("命中");
        assert_eq!(images.image_gold.as_deref(), Some(GOLD));
        assert_eq!(stores.with_official(|c| c.len()), 1, "放行后写回缓存");
        assert!(stores
            .official_images(stores.http().as_ref(), 7, "Gilded", "en")
            .is_some());
        assert_eq!(
            http.calls.load(std::sync::atomic::Ordering::SeqCst),
            1,
            "命中缓存不再出网"
        );
    }

    const PNG: [u8; 16] = [
        0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 13, b'I', b'H', b'D', b'R',
    ];

    fn tile(id: &str) -> hm_data::art::url::NormalizedCardArt {
        hm_data::art::url::parse_card_art_key(&format!("tile/{id}.png")).expect("合法键")
    }

    fn wait_until(what: &str, mut ok: impl FnMut() -> bool) {
        let started = std::time::Instant::now();
        while !ok() {
            assert!(
                started.elapsed() < std::time::Duration::from_secs(10),
                "等不到：{what}"
            );
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    /// 假宿主：拉到的字节收在内存里，不落盘（回源池只认 [`super::ArtSink`]）。
    #[derive(Default)]
    struct FakeSink {
        pool: super::ArtFetchPool,
        root: std::path::PathBuf,
        http: std::sync::Arc<hm_data::net::http_client::StubHttpClient>,
        stored: std::sync::Mutex<Vec<(std::path::PathBuf, Vec<u8>)>>,
    }

    impl super::ArtSink for FakeSink {
        fn art_fetch(&self) -> &super::ArtFetchPool {
            &self.pool
        }
        fn card_art_root(&self) -> &std::path::Path {
            &self.root
        }
        fn art_printing_id(&self, _card_id: &str) -> Option<String> {
            None
        }
        fn http(&self) -> std::sync::Arc<dyn hm_data::net::HttpClient> {
            self.http.clone()
        }
        fn art_fetch_config(&self) -> (std::time::Duration, hm_data::net::DataSourceBases) {
            (
                std::time::Duration::from_secs(5),
                hm_data::net::DataSourceBases::default(),
            )
        }
        fn store_fetched_art(&self, file: &std::path::Path, bytes: &[u8]) -> bool {
            self.stored
                .lock()
                .expect("假 sink 的锁")
                .push((file.to_path_buf(), bytes.to_vec()));
            true
        }
        fn official_premium_art(
            &self,
            _http: &dyn hm_data::net::HttpClient,
            _art: &hm_data::art::url::NormalizedCardArt,
            _timeout: std::time::Duration,
        ) -> Option<Vec<u8>> {
            None
        }
        fn cn_fallback_art(
            &self,
            _http: &dyn hm_data::net::HttpClient,
            _art: &hm_data::art::url::NormalizedCardArt,
        ) -> Option<Vec<u8>> {
            None
        }
        fn art_wait_budget(&self, base: std::time::Duration) -> std::time::Duration {
            base
        }
    }

    /// `ArtFetchPool` 依赖 [`super::ArtSink`] 而不是 `Stores`——换成假 sink，回源拿到的字节经
    /// `store_fetched_art` 写进 sink（按 sink 的缓存根算路径），收尾回到 sink 的池（在途清零）；上游全失败
    /// 不落盘、进负缓存。
    #[test]
    fn fetched_art_is_written_into_the_sink() {
        use std::sync::Arc;
        let dir = tempfile::tempdir().expect("临时目录");
        let http = Arc::new(hm_data::net::http_client::StubHttpClient::new());
        http.route_bytes(
            "https://art.hearthstonejson.com/v1/tiles/EX1_001.png",
            PNG.to_vec(),
        );
        let sink = Arc::new(FakeSink {
            root: dir.path().to_path_buf(),
            http: Arc::clone(&http),
            ..FakeSink::default()
        });
        let wait = std::time::Duration::from_secs(10);

        let art = tile("EX1_001");
        let file = hm_data::art::cache::card_art_file_path(dir.path(), &art).expect("缓存路径");
        assert!(sink.pool.request_and_wait(&sink, art, wait), "回源成功");
        assert_eq!(
            *sink.stored.lock().expect("锁"),
            vec![(file, PNG.to_vec())],
            "拉到的字节写进 sink"
        );
        assert_eq!(sink.pool.inflight(), 0, "收尾回到 sink 的池");

        // 上游全失败（桩上没登记这张图 = 404）：不写 sink、进负缓存
        assert!(!sink.pool.request_and_wait(&sink, tile("GONE_001"), wait));
        assert_eq!(sink.stored.lock().expect("锁").len(), 1, "失败不落盘");
        assert!(sink.pool.recently_failed("tile/GONE_001"));
        assert_eq!(sink.pool.inflight(), 0);
    }

    /// 同一张图并发未命中只回源一次（单飞）；不同的图同时在途不超过工作线程数（有界）。
    /// 以前每次未命中新起一条线程、无去重：5 次同键 = 5 次回源，9 张图 = 9 条线程同时在途。
    #[test]
    fn art_fetch_is_single_flight_and_bounded() {
        use crate::test_support::GatedHttp;
        let dir = tempfile::tempdir().expect("临时目录");
        let stores = crate::stores::test_stores(dir.path());
        let (http, _entered) = GatedHttp::new(|_| Ok(PNG.to_vec()));
        stores.set_http_for_test(http.clone());
        let pool = stores.art_fetch();
        let queued =
            (0..5).filter(|_| matches!(pool.enqueue(&stores, tile("EX1_001")), Some((_, true))));
        assert_eq!(queued.count(), 1, "同键只排一次");
        for i in 0..8 {
            assert!(pool
                .enqueue(&stores, tile(&format!("CS2_{i:03}")))
                .is_some());
        }
        // 闸门关着：给工作线程时间把能拿的任务都拿起来
        wait_until("工作线程拿起任务", || {
            http.calls.load(std::sync::atomic::Ordering::SeqCst) >= super::ART_FETCH_WORKERS
        });
        std::thread::sleep(std::time::Duration::from_millis(100));
        let in_flight = http.max_in_flight.load(std::sync::atomic::Ordering::SeqCst);
        http.open();
        wait_until("回源全部落盘", || stores.art_fetch().inflight() == 0);
        assert!(
            in_flight <= super::ART_FETCH_WORKERS,
            "同时在途 {in_flight} 条，超过工作线程数"
        );
        assert_eq!(
            http.calls.load(std::sync::atomic::Ordering::SeqCst),
            9,
            "同键未去重（或漏了某张）"
        );
        let file =
            hm_data::art::cache::card_art_file_path(stores.card_art_root(), &tile("EX1_001"))
                .expect("路径");
        assert_eq!(std::fs::read(file).expect("已落盘"), PNG.to_vec());
    }

    /// 回源在途（HTTP 桩卡在闸门上）时，已缓存卡图的协议请求在 [`UNBLOCKED_WITHIN`] 内返回。
    /// 以前回源全程持 `art` 锁，而协议处理器算路径也要这把锁。
    #[test]
    fn cached_art_is_served_while_another_fetch_is_in_flight() {
        use crate::test_support::{within, GatedHttp};
        use std::time::Duration;
        let dir = tempfile::tempdir().expect("临时目录");
        let stores = crate::stores::test_stores(dir.path());
        let cached =
            hm_data::art::cache::card_art_file_path(stores.card_art_root(), &tile("CACHED_1"))
                .expect("路径");
        std::fs::create_dir_all(cached.parent().expect("父目录")).expect("建目录");
        std::fs::write(&cached, PNG).expect("写缓存");
        let (http, entered) = GatedHttp::new(|_| Ok(PNG.to_vec()));
        stores.set_http_for_test(http.clone());
        // 未命中的那一次要等回源，放到别的线程里等
        let miss = {
            let stores = std::sync::Arc::clone(&stores);
            std::thread::spawn(move || super::respond(Some(&stores), "/tile/MISS_1.png").status())
        };
        entered
            .recv_timeout(Duration::from_secs(10))
            .expect("回源没发出去");
        let served = within(UNBLOCKED_WITHIN, {
            let stores = std::sync::Arc::clone(&stores);
            move || super::respond(Some(&stores), "/tile/CACHED_1.png").status()
        });
        http.open();
        let (status, _) = served.expect("回源在途时已缓存的卡图被挡住");
        assert_eq!(status, tauri::http::StatusCode::OK);
        assert_eq!(
            miss.join().expect("未命中请求"),
            tauri::http::StatusCode::OK,
            "等到回源落盘，当次回图"
        );
        wait_until("回源收尾", || stores.art_fetch().inflight() == 0);
    }

    /// 未命中时等这一次回源的结果、当次回 200。旧实现当次回 404，
    /// 列表行 tile 是 CSS 背景图、没有回退链，要等容器重建才补上。
    #[test]
    fn miss_waits_for_the_fetch_and_serves_the_image() {
        use crate::test_support::GatedHttp;
        use std::time::Duration;
        let dir = tempfile::tempdir().expect("临时目录");
        let stores = crate::stores::test_stores(dir.path());
        let (http, entered) = GatedHttp::new(|_| Ok(PNG.to_vec()));
        stores.set_http_for_test(http.clone());
        let pending = {
            let stores = std::sync::Arc::clone(&stores);
            std::thread::spawn(move || super::respond(Some(&stores), "/tile/NEW_001.png"))
        };
        entered
            .recv_timeout(Duration::from_secs(10))
            .expect("回源没发出去");
        http.open();
        let res = pending.join().expect("协议请求");
        assert_eq!(res.status(), tauri::http::StatusCode::OK);
        assert_eq!(res.body(), &PNG.to_vec());
    }

    #[test]
    fn core_art_uses_the_catalog_spelling_for_tile_and_render() {
        use hm_data::net::{http_client::StubHttpClient, DataSourceBases};
        use tauri::http::StatusCode;

        let dir = tempfile::tempdir().expect("临时目录");
        let stores = crate::stores::test_stores(dir.path());
        crate::stores::test_load_cards(
            &stores,
            &serde_json::json!([
                {"id":"Core_LOE_115", "dbfId":113109, "name":"Raven Idol", "cost":1, "set":"CORE"},
                {"id":"LOE_115", "dbfId":13335, "name":"Raven Idol", "cost":1, "set":"LOE"}
            ]),
        );
        let bases = DataSourceBases::default();
        let stub = std::sync::Arc::new(StubHttpClient::new());
        let core_tile = bases.art_tile_url("Core_LOE_115");
        let core_render = bases.art_render_url("enUS", 256, "Core_LOE_115");
        let original_tile = bases.art_tile_url("LOE_115");
        let mut original = PNG.to_vec();
        original.push(1);
        stub.route_bytes(&core_tile, PNG);
        stub.route_bytes(&core_render, PNG);
        stub.route_bytes(&original_tile, original.clone());
        stores.set_http_for_test(stub.clone());

        for path in [
            "/tile/CORE_LOE_115.png",
            "/tile/Core_LOE_115.png",
            "/render/enUS/256/CORE_LOE_115.png",
            "/render/enUS/256/Core_LOE_115.png",
        ] {
            let response = super::respond(Some(&stores), path);
            assert_eq!(response.status(), StatusCode::OK, "{path}");
            assert_eq!(response.body().as_slice(), &PNG, "{path}");
        }
        assert_eq!(stub.call_count(&core_tile), 1);
        assert_eq!(stub.call_count(&core_render), 1);
        assert_eq!(stub.call_count(&bases.art_tile_url("CORE_LOE_115")), 0);
        assert_eq!(
            stub.call_count(&bases.art_render_url("enUS", 256, "CORE_LOE_115")),
            0
        );
        assert_eq!(stub.call_count(&original_tile), 0);

        let response = super::respond(Some(&stores), "/tile/LOE_115.png");
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.body(), &original);
        assert_eq!(stub.call_count(&original_tile), 1);
    }

    /// 百分号解码后是非 ASCII 的路径（`/tile/中文`）必须回 400，不得在阻塞池里 panic
    /// （旧实现按字节切 `.png` 后缀，下标落在「中」内部；responder 没回包就被 drop）。
    #[test]
    fn non_ascii_art_path_is_a_bad_request() {
        let dir = tempfile::tempdir().expect("临时目录");
        let stores = crate::stores::test_stores(dir.path());
        for path in [
            "/tile/%E4%B8%AD%E6%96%87",
            "/render/zhCN/256/%E5%8D%A1%E7%89%8C",
        ] {
            assert_eq!(
                super::respond(Some(&stores), path).status(),
                tauri::http::StatusCode::BAD_REQUEST,
                "{path}"
            );
        }
    }

    /// 上游全失败要记负缓存——旧实现每次重建都再排一次回源。
    #[test]
    fn upstream_failure_is_negatively_cached() {
        use hm_data::net::http_client::StubHttpClient;
        let dir = tempfile::tempdir().expect("临时目录");
        let stores = crate::stores::test_stores(dir.path());
        let stub = std::sync::Arc::new(StubHttpClient::new()); // 全部 404
        stores.set_http_for_test(stub.clone());
        let url = "https://art.hearthstonejson.com/v1/tiles/GONE_001.png";
        assert_eq!(
            super::respond(Some(&stores), "/tile/GONE_001.png").status(),
            tauri::http::StatusCode::NOT_FOUND
        );
        let first = stub.call_count(url);
        assert!(first >= 1, "第一次要回源");
        for _ in 0..5 {
            assert_eq!(
                super::respond(Some(&stores), "/tile/GONE_001.png").status(),
                tauri::http::StatusCode::NOT_FOUND
            );
        }
        assert_eq!(stub.call_count(url), first, "负缓存期内不再回源");
        assert!(stores.art_fetch().recently_failed("tile/GONE_001"));
    }

    /// 卡图写盘失败（磁盘满、缓存目录无权限）：这次请求照样回拿到的图，之后同一张图也不逐次回源。
    /// 旧实现回源算成功、不记负缓存，协议层重读磁盘回 404——此后每次请求都重新回源、每次都 404。
    #[test]
    fn art_write_failure_serves_fetched_bytes_without_refetching() {
        use hm_data::net::http_client::StubHttpClient;
        let dir = tempfile::tempdir().expect("临时目录");
        let stores = crate::stores::test_stores(dir.path());
        // 缓存目录的位置被一个普通文件占着：原子写建不了目录
        let root = stores.card_art_root().to_path_buf();
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.parent().expect("父目录")).expect("建目录");
        std::fs::write(&root, b"x").expect("占住缓存目录");
        let url = "https://art.hearthstonejson.com/v1/tiles/EX1_001.png";
        let stub = std::sync::Arc::new(StubHttpClient::new());
        stub.route_bytes(url, PNG.to_vec());
        stores.set_http_for_test(stub.clone());
        for round in 0..3 {
            let res = super::respond(Some(&stores), "/tile/EX1_001.png");
            assert_eq!(res.status(), tauri::http::StatusCode::OK, "第 {round} 次");
            assert_eq!(res.body(), &PNG.to_vec(), "第 {round} 次");
            assert_eq!(
                res.headers()
                    .get("Cache-Control")
                    .and_then(|v| v.to_str().ok()),
                Some("no-store"),
                "没落盘的图不让 WebView 长缓存"
            );
        }
        assert_eq!(stub.call_count(url), 1, "写盘失败后不逐次回源");
        assert!(!stores.art_fetch().recently_failed("tile/EX1_001"));
    }

    /// 把内存里各张图的到期时刻按 `keys` 的顺序排成严格递增（第一个最早），剔除顺序与插入时钟分辨率无关。
    fn order_held(pool: &super::ArtFetchPool, keys: &[String]) {
        let base = std::time::Instant::now() + std::time::Duration::from_secs(60);
        let mut held = pool.held.lock().expect("未中毒");
        for (i, k) in keys.iter().enumerate() {
            held.get_mut(k).expect("在内存里").0 =
                base + std::time::Duration::from_secs(u64::try_from(i).expect("小整数"));
        }
    }

    fn held_bytes(pool: &super::ArtFetchPool) -> u64 {
        let held = pool.held.lock().expect("未中毒");
        held.values().map(|(_, b)| b.len() as u64).sum()
    }

    /// 内存里的图按字节封顶：放进这张会超 `ART_FALLBACK_MAX_BYTES` 时从最旧的剔起，剔到放得下为止，
    /// 最新的这张一定留下；条数远没到 `ART_FALLBACK_MAX` 也照剔。
    #[test]
    fn held_art_is_capped_by_bytes_dropping_oldest_first() {
        use super::{ArtFetchPool, ART_FALLBACK_MAX_BYTES};
        // 远少于条数上限 64，只有字节上限会触发
        const N: usize = 16;
        let pool = ArtFetchPool::default();
        let each = usize::try_from(ART_FALLBACK_MAX_BYTES / N as u64).expect("装得下");
        let keys: Vec<String> = (0..N).map(|i| format!("k{i}")).collect();
        for k in &keys {
            pool.hold_fallback(k, vec![0; each]);
        }
        assert_eq!(held_bytes(&pool), ART_FALLBACK_MAX_BYTES, "恰好装满不剔");
        assert!(keys.iter().all(|k| pool.held_fallback(k).is_some()));
        order_held(&pool, &keys);

        pool.hold_fallback("big", vec![1; 2 * each]);
        assert_eq!(
            pool.held.lock().expect("未中毒").len(),
            N - 1,
            "腾出两张的位置"
        );
        assert_eq!(pool.held_fallback("k0"), None, "最旧的剔掉");
        assert_eq!(pool.held_fallback("k1"), None, "第二旧的也剔掉");
        assert!(keys[2..].iter().all(|k| pool.held_fallback(k).is_some()));
        assert_eq!(
            pool.held_fallback("big"),
            Some(vec![1; 2 * each]),
            "最新的留下"
        );
        assert_eq!(held_bytes(&pool), ART_FALLBACK_MAX_BYTES);

        // 同键重放不把自己算进旧字节：替换后总量不变、不再多剔
        pool.hold_fallback("big", vec![2; 2 * each]);
        assert_eq!(pool.held.lock().expect("未中毒").len(), N - 1);
        assert_eq!(held_bytes(&pool), ART_FALLBACK_MAX_BYTES);
        assert!(keys[2..].iter().all(|k| pool.held_fallback(k).is_some()));
    }

    /// 条数上限与字节上限并存：小图塞满 `ART_FALLBACK_MAX` 条后再放一张，只剔最旧的一张。
    #[test]
    fn held_art_is_still_capped_by_count() {
        use super::{ArtFetchPool, ART_FALLBACK_MAX};
        let pool = ArtFetchPool::default();
        let keys: Vec<String> = (0..ART_FALLBACK_MAX).map(|i| format!("k{i}")).collect();
        for k in &keys {
            pool.hold_fallback(k, vec![0; 16]);
        }
        order_held(&pool, &keys);
        pool.hold_fallback("new", vec![1; 16]);
        assert_eq!(pool.held.lock().expect("未中毒").len(), ART_FALLBACK_MAX);
        assert_eq!(pool.held_fallback("k0"), None, "最旧的剔掉");
        assert!(keys[1..].iter().all(|k| pool.held_fallback(k).is_some()));
        assert_eq!(pool.held_fallback("new"), Some(vec![1; 16]));
    }

    /// 上游「超时型」不可达（回源卡住）时，等满超时的协议请求记短负缓存——同一张图再请求
    /// 立刻 404、不再等满一轮；后台回源稍后成功即撤销，下次请求当场回图。旧实现不记：容器每重建一次
    /// 就再等满（旧值 10 s）并多占一条阻塞线程。
    #[test]
    fn wait_timeout_is_briefly_negatively_cached_until_the_fetch_lands() {
        use crate::test_support::{within, GatedHttp};
        use std::time::Duration;
        assert!(
            super::ART_WAIT_TIMEOUT <= Duration::from_secs(5),
            "首屏 tile 在上游不可达时 ≤5 s 给出确定结果"
        );
        assert!(hm_data::art::cache::CARD_ART_FETCH_TIMEOUT <= Duration::from_secs(5));
        let dir = tempfile::tempdir().expect("临时目录");
        let stores = crate::stores::test_stores(dir.path());
        let (http, entered) = GatedHttp::new(|_| Ok(PNG.to_vec()));
        stores.set_http_for_test(http.clone());
        let first = super::respond_with_wait(
            Some(&stores),
            "/tile/SLOW_001.png",
            Duration::from_millis(50),
        );
        assert_eq!(
            first.status(),
            tauri::http::StatusCode::NOT_FOUND,
            "等满超时回 404"
        );
        entered
            .recv_timeout(Duration::from_secs(10))
            .expect("回源发出去了");
        assert!(
            stores.art_fetch().recently_failed("tile/SLOW_001"),
            "等超时要记短负缓存"
        );
        // 负缓存期内不再等（给 10 s 预算也立即返回）
        let again = within(Duration::from_secs(2), {
            let stores = std::sync::Arc::clone(&stores);
            move || {
                super::respond_with_wait(
                    Some(&stores),
                    "/tile/SLOW_001.png",
                    Duration::from_secs(10),
                )
                .status()
            }
        });
        let (status, _) = again.expect("负缓存期内不该再等满一轮");
        assert_eq!(status, tauri::http::StatusCode::NOT_FOUND);
        // 后台回源成功：撤销负缓存、当场回图
        http.open();
        wait_until("回源成功撤掉负缓存", || {
            !stores.art_fetch().recently_failed("tile/SLOW_001")
        });
        wait_until("回源收尾", || stores.art_fetch().inflight() == 0);
        let res = super::respond(Some(&stores), "/tile/SLOW_001.png");
        assert_eq!(res.status(), tauri::http::StatusCode::OK);
        assert_eq!(res.body(), &PNG.to_vec());
    }

    #[test]
    fn thumbnail_uses_cached_large_face_until_exact_size_is_available() {
        let dir = tempfile::tempdir().unwrap();
        let stores = crate::stores::test_stores(dir.path());
        let cache = stores.card_art_root();
        std::fs::create_dir_all(cache).unwrap();
        std::fs::write(cache.join("render_zhCN_512_EDR_100t7.png"), PNG).unwrap();
        let path = "/render/zhCN/256/EDR_100t7.png";
        let large = super::respond(Some(&stores), path);
        assert_eq!(large.status(), tauri::http::StatusCode::OK);
        assert_eq!(large.body().as_slice(), PNG);
        assert_eq!(large.headers()["Cache-Control"], "no-store");
        let small = [PNG.as_slice(), &[1]].concat();
        std::fs::write(cache.join("render_zhCN_256_EDR_100t7.png"), &small).unwrap();
        let exact = super::respond(Some(&stores), path);
        assert_eq!(exact.body(), &small);
        assert_eq!(
            exact.headers()["Cache-Control"],
            "public, max-age=31536000, immutable"
        );
    }

    /// HearthstoneJSON 卡图全失败时，开了国服兜底就从国服官网卡库取中文整卡图、
    /// 当次回图；关着时国服端点一次都不碰（不开就不联系新的第三方端点）。
    #[test]
    fn cn_fallback_serves_chinese_render_only_when_enabled() {
        use hm_data::net::http_client::{HttpMethod, StubHttpClient};
        let dir = tempfile::tempdir().expect("临时目录");
        let stores = crate::stores::test_stores(dir.path());
        crate::stores::test_load_cards(
            &stores,
            &serde_json::json!([
                { "id": "CS2_029", "dbfId": 315, "name": "火球术", "cost": 4, "collectible": true },
                { "id": "CS2_032", "dbfId": 1004, "name": "烈焰风暴", "cost": 7, "collectible": true }
            ]),
        );
        let search = stores.data_sources().cn_cards_search_url();
        let image = "https://hs.res.netease.com/pc/zt/x/static/img/fireball.png";
        let stub = std::sync::Arc::new(StubHttpClient::new()); // HearthstoneJSON 全部 404
        stub.route_json(
            &search,
            &serde_json::json!({ "code": 0, "message": "成功", "data": {
                "list": [{ "id": 315, "name": "火球术", "image": image }], "total": 1
            } }),
        );
        stub.route_bytes(image, PNG.to_vec());
        stores.set_http_for_test(stub.clone());

        // 关着：照旧 404，国服端点零请求
        assert_eq!(
            super::respond(Some(&stores), "/render/zhCN/256/CS2_032.png").status(),
            tauri::http::StatusCode::NOT_FOUND
        );
        assert_eq!(stub.call_count(&search), 0);

        // 开着：国服卡面落盘、当次回图
        stores.set_cn_fallback_enabled_for_test(true);
        let res = super::respond(Some(&stores), "/render/zhCN/256/CS2_029.png");
        assert_eq!(res.status(), tauri::http::StatusCode::OK);
        assert_eq!(res.body(), &PNG.to_vec());
        assert_eq!(stub.call_count(&search), 1);
        assert_eq!(
            stub.last_request(&search).expect("发过检索").method,
            HttpMethod::Post
        );
        assert!(stores.net_health_vm().is_none(), "兜底可用：状态页不报");
    }

    /// 国服官网卡库不可用时如实进帧（状态页「网络」行），不能静默失败。
    #[test]
    fn cn_fallback_outage_is_reported_in_net_health() {
        use hm_data::net::http_client::StubHttpClient;
        let dir = tempfile::tempdir().expect("临时目录");
        let stores = crate::stores::test_stores(dir.path());
        crate::stores::test_load_cards(
            &stores,
            &serde_json::json!([
                { "id": "CS2_029", "dbfId": 315, "name": "火球术", "cost": 4, "collectible": true }
            ]),
        );
        let stub = std::sync::Arc::new(StubHttpClient::new());
        stub.route_status(stores.data_sources().cn_cards_search_url(), 503);
        stores.set_http_for_test(stub.clone());
        stores.set_cn_fallback_enabled_for_test(true);
        assert_eq!(
            super::respond(Some(&stores), "/render/zhCN/256/CS2_029.png").status(),
            tauri::http::StatusCode::NOT_FOUND
        );
        let vm = stores.net_health_vm().expect("不可用要进帧");
        assert!(!vm.slow);
        assert!(
            vm.cn_fallback_error
                .as_ref()
                .is_some_and(|e| e.detail.contains("HTTP 503")),
            "{vm:?}"
        );
        assert!(stores.take_net_health_dirty(), "可用性翻转要广播");
        // 关掉开关后不再报（未启用时不算故障）
        stores.set_cn_fallback_enabled_for_test(false);
        assert!(stores.net_health_vm().is_none());
    }

    /// 品质键只收品质图。CDN 与官网均无品质图时回 404、HearthstoneJSON 普图一次都不碰
    /// （旧实现把普图落进品质键：渲染层分不清、Firestone 补图后也一直是普图）；普通键照常回普图；
    /// CDN 与官网品质图均通过注入 HTTP 下载并缓存，详情到达顺序不再影响图片。
    #[test]
    fn premium_key_only_serves_premium_art() {
        use hm_data::net::http_client::StubHttpClient;
        let dir = tempfile::tempdir().expect("临时目录");
        let stores = crate::stores::test_stores(dir.path());
        let stub = std::sync::Arc::new(StubHttpClient::new()); // 未登记的一律 404
        crate::stores::test_load_cards(
            &stores,
            &serde_json::json!([
                {"id": "EX1_145", "dbfId": 145, "name": "PlainOnly", "cost": 0},
                {"id": "OFFICIAL_GOLD", "dbfId": 905, "name": "OfficialGold", "cost": 0}
            ]),
        );
        let official_query = |name| {
            hm_data::cards::official::official_images_url(
                &stores.data_sources().official_cards_api,
                "zh_CN",
                name,
            )
        };
        let plain = "https://art.hearthstonejson.com/v1/render/latest/zhCN/256x/EX1_145.png";
        stub.route_bytes(plain, PNG.to_vec());
        stub.route_json(
            official_query("PlainOnly"),
            &serde_json::json!({
                "cards": [{"id": 145, "image": plain}]
            }),
        );
        stores.set_http_for_test(stub.clone());

        assert_eq!(
            super::respond(Some(&stores), "/render/zhCN/256/EX1_145_golden.png").status(),
            tauri::http::StatusCode::NOT_FOUND,
            "Firestone 没有品质图：品质键回 404，不拿普图顶替"
        );
        assert_eq!(stub.call_count(plain), 0, "品质键不回源普图");
        assert!(
            stub.call_count("https://static.firestoneapp.com/cards/zhCN/512/EX1_145_golden.png")
                >= 1,
            "品质键要试 Firestone"
        );
        let res = super::respond(Some(&stores), "/render/zhCN/256/EX1_145.png");
        assert_eq!(
            res.status(),
            tauri::http::StatusCode::OK,
            "普通键照常回普图"
        );

        let gold = "https://static.firestoneapp.com/cards/zhCN/256/CS2_029_golden.png";
        stub.route_bytes(gold, PNG.to_vec());
        let res = super::respond(Some(&stores), "/render/zhCN/256/CS2_029_golden.png");
        assert_eq!(
            res.status(),
            tauri::http::StatusCode::OK,
            "有品质图就当次回图"
        );
        assert_eq!(res.body(), &PNG.to_vec());

        let official_gold = "https://d15f34w2p8l1cc.cloudfront.net/hearthstone/official-gold.png";
        let mut gold_bytes = PNG.to_vec();
        gold_bytes.push(7);
        stub.route_json(
            official_query("OfficialGold"),
            &serde_json::json!({
                "cards": [{"id": 905, "image": plain, "imageGold": official_gold}]
            }),
        );
        stub.route_bytes(official_gold, gold_bytes.clone());
        let path = "/render/zhCN/256/OFFICIAL_GOLD_golden.png";
        let (gated, entered) = crate::test_support::GatedHttp::new({
            let stub = std::sync::Arc::clone(&stub);
            move |req| hm_data::net::HttpClient::fetch_bytes_limited(stub.as_ref(), req)
        });
        stores.set_http_for_test(gated.clone());
        let request = {
            let stores = std::sync::Arc::clone(&stores);
            std::thread::spawn(move || {
                super::respond_with_wait(Some(&stores), path, std::time::Duration::from_millis(1))
            })
        };
        entered
            .recv_timeout(std::time::Duration::from_secs(10))
            .expect("品质回源已开始");
        std::thread::sleep(std::time::Duration::from_millis(20));
        let finished_early = request.is_finished();
        gated.open();
        let res = request.join().expect("品质回源线程");
        assert!(
            !finished_early,
            "品质预加载不能沿用普通图短预算提前失败；晚到官网图须在同次请求显示"
        );
        assert_eq!(
            res.status(),
            tauri::http::StatusCode::OK,
            "官网品质兜底当次回图"
        );
        assert_eq!(res.body(), &gold_bytes);
        let art = hm_data::art::url::parse_card_art_key(path).expect("品质键");
        let file =
            hm_data::art::cache::card_art_file_path(stores.card_art_root(), &art).expect("路径");
        assert_eq!(std::fs::read(file).expect("官网图落盘"), gold_bytes);
        assert_eq!(super::respond(Some(&stores), path).body(), &gold_bytes);
        assert_eq!(
            stub.call_count(official_gold),
            1,
            "再次展示直接命中宿主缓存"
        );
        assert_eq!(stub.call_count(&official_query("OfficialGold")), 1);
    }

    /// 真机缺陷 #15：战棋衍生随从 `render` 档 404 时，普通键经 `bgs` 档当次回图（`render` 档仍先试）；
    /// 品质键只收品质图，`render` 与 `bgs` 两档都不碰。
    #[test]
    fn battlegrounds_render_key_falls_back_to_bgs_tier() {
        use hm_data::net::http_client::StubHttpClient;
        let dir = tempfile::tempdir().expect("临时目录");
        let stores = crate::stores::test_stores(dir.path());
        let stub = std::sync::Arc::new(StubHttpClient::new()); // 未登记的一律 404
        let render =
            "https://art.hearthstonejson.com/v1/render/latest/zhCN/512x/BG31_HERO_802pt4.png";
        let bgs = "https://art.hearthstonejson.com/v1/bgs/latest/zhCN/512x/BG31_HERO_802pt4.png";
        stub.route_bytes(bgs, PNG.to_vec());
        stores.set_http_for_test(stub.clone());

        let res = super::respond(Some(&stores), "/render/zhCN/512/BG31_HERO_802pt4.png");
        assert_eq!(res.status(), tauri::http::StatusCode::OK, "bgs 档当次回图");
        assert_eq!(res.body(), &PNG.to_vec());
        assert!(stub.call_count(render) >= 1, "render 档仍在 bgs 之前");
        assert_eq!(stub.call_count(bgs), 1);

        let bases = hm_data::net::DataSourceBases::default();
        let key = |k: &str| hm_data::art::url::parse_card_art_key(k).expect("合法键");
        assert_eq!(
            hm_data::art::url::card_art_upstream_urls_with(
                &key("render/zhCN/512/BG31_HERO_802pt4_golden.png"),
                &bases
            ),
            vec![
                "https://static.firestoneapp.com/cards/zhCN/512/BG31_HERO_802pt4_golden.png"
                    .to_owned(),
                "https://static.firestoneapp.com/cards/zhCN/256/BG31_HERO_802pt4_golden.png"
                    .to_owned(),
            ],
            "品质键剔掉 render 与 bgs 两个普图档"
        );
    }

    /// 真机缺陷 #15：新战棋英雄本体（阿塔尼斯 `BG31_HERO_802`）`render` / `bgs` 两档都 404 时，普通键当次回
    /// 原画（`512x/{id}.jpg`，Content-Type 按字节给 JPEG、不许 WebView 长缓存），**不按 render 键落盘**、
    /// 不记负缓存；代图期内同键不再回源；代图到期后从 `render` 档重新试起，上游补了整卡图即按 render 键落盘。
    /// 品质键与构筑卡不碰原画档。
    #[test]
    fn battlegrounds_hero_without_render_serves_original_art_without_persisting() {
        use hm_data::net::http_client::StubHttpClient;
        const JPEG: [u8; 12] = [
            0xff, 0xd8, 0xff, 0xe0, 0, 0x10, b'J', b'F', b'I', b'F', 0, 1,
        ];
        let dir = tempfile::tempdir().expect("临时目录");
        let stores = crate::stores::test_stores(dir.path());
        let stub = std::sync::Arc::new(StubHttpClient::new()); // 未登记的一律 404
        let render = "https://art.hearthstonejson.com/v1/render/latest/zhCN/512x/BG31_HERO_802.png";
        let bgs = "https://art.hearthstonejson.com/v1/bgs/latest/zhCN/512x/BG31_HERO_802.png";
        let original = "https://art.hearthstonejson.com/v1/512x/BG31_HERO_802.jpg";
        stub.route_bytes(original, JPEG.to_vec());
        stores.set_http_for_test(stub.clone());
        let path = "/render/zhCN/512/BG31_HERO_802.png";
        let key = "render/zhCN/512/BG31_HERO_802";
        let file = hm_data::art::cache::card_art_file_path(
            stores.card_art_root(),
            &hm_data::art::url::parse_card_art_key(path).expect("合法键"),
        )
        .expect("缓存路径");

        let res = super::respond(Some(&stores), path);
        assert_eq!(res.status(), tauri::http::StatusCode::OK, "当次回原画");
        assert_eq!(res.body(), &JPEG.to_vec());
        assert_eq!(
            res.headers()
                .get("Content-Type")
                .and_then(|v| v.to_str().ok()),
            Some("image/jpeg")
        );
        assert_eq!(
            res.headers()
                .get("Cache-Control")
                .and_then(|v| v.to_str().ok()),
            Some("no-store")
        );
        assert!(
            stub.call_count(render) >= 1 && stub.call_count(bgs) >= 1,
            "两档仍先试"
        );
        assert_eq!(stub.call_count(original), 1);
        assert!(!file.exists(), "原画不按 render 键落盘");
        assert!(!stores.art_fetch().recently_failed(key), "回到原画不算失败");

        // 代图期内：同键直接回内存里的原画，不再回源
        let (r0, b0) = (stub.call_count(render), stub.call_count(bgs));
        let again = super::respond(Some(&stores), path);
        assert_eq!(again.status(), tauri::http::StatusCode::OK);
        assert_eq!(again.body(), &JPEG.to_vec());
        assert_eq!(
            (
                stub.call_count(render),
                stub.call_count(bgs),
                stub.call_count(original)
            ),
            (r0, b0, 1)
        );

        // 品质键只收品质图，不碰原画档；构筑普通整卡键在整卡档缺图时同样回退 512x 原画（不落 render 键）及末级 tile
        let golden = super::respond(Some(&stores), "/render/zhCN/512/BG31_HERO_802_golden.png");
        assert_eq!(golden.status(), tauri::http::StatusCode::NOT_FOUND);
        assert_eq!(stub.call_count(original), 1, "品质键不碰原画档");
        let constructed = "https://art.hearthstonejson.com/v1/512x/CS2_029.jpg";
        stub.route_bytes(constructed, JPEG.to_vec());
        let plain = super::respond(Some(&stores), "/render/zhCN/512/CS2_029.png");
        assert_eq!(
            plain.status(),
            tauri::http::StatusCode::OK,
            "构筑普通键缺整卡时回退 512x 原画"
        );
        assert_eq!(plain.body(), &JPEG.to_vec());
        assert_eq!(stub.call_count(constructed), 1);
        let tile_only_url = "https://art.hearthstonejson.com/v1/tiles/EX1_001.png";
        stub.route_bytes(tile_only_url, PNG.to_vec());
        let tile_fallback = super::respond(Some(&stores), "/render/zhCN/512/EX1_001.png");
        assert_eq!(
            tile_fallback.status(),
            tauri::http::StatusCode::OK,
            "512x 也缺时回退末级 tile"
        );
        assert_eq!(tile_fallback.body(), &PNG.to_vec());
        assert_eq!(
            tile_fallback
                .headers()
                .get("Cache-Control")
                .and_then(|v| v.to_str().ok()),
            Some("no-store")
        );

        // 代图到期（直接把到期时刻改到过去）+ 上游补上了整卡图：从 render 档重新试起、按 render 键落盘
        stub.route_bytes(render, PNG.to_vec());
        {
            let mut held = stores.art_fetch().held.lock().expect("未中毒");
            let past = std::time::Instant::now()
                .checked_sub(std::time::Duration::from_secs(1))
                .expect("单调时钟够大");
            held.get_mut(key).expect("代图在内存里").0 = past;
        }
        assert_eq!(stores.art_fetch().held_fallback(key), None, "到期作废");
        let upgraded = super::respond(Some(&stores), path);
        assert_eq!(upgraded.status(), tauri::http::StatusCode::OK);
        assert_eq!(upgraded.body(), &PNG.to_vec());
        assert_eq!(
            upgraded
                .headers()
                .get("Content-Type")
                .and_then(|v| v.to_str().ok()),
            Some("image/png")
        );
        assert_eq!(
            upgraded
                .headers()
                .get("Cache-Control")
                .and_then(|v| v.to_str().ok()),
            Some("public, max-age=31536000, immutable")
        );
        assert!(file.exists(), "整卡图按 render 键落盘");
        assert_eq!(stub.call_count(original), 1, "拿到整卡图就不再取原画");
    }

    /// 两个平台的 URI 形状不同但 path 相同——这正是「只看 path」的理由。
    #[test]
    fn both_platform_uri_shapes_yield_the_same_key() {
        // WebKitGTK: card-art://localhost/tile/EX1_001.png
        assert_eq!(cache_key_from_path("/tile/EX1_001.png"), "tile/EX1_001.png");
        // WebView2: http://card-art.localhost/tile/EX1_001.png —— path 一模一样
        assert_eq!(cache_key_from_path("/tile/EX1_001.png"), "tile/EX1_001.png");
        // 没有前导斜杠也接受（hm-data 的 parse_card_art_key 同样兼容）
        assert_eq!(cache_key_from_path("tile/EX1_001.png"), "tile/EX1_001.png");
    }

    #[test]
    fn percent_encoded_keys_are_decoded() {
        assert_eq!(cache_key_from_path("/tile/a%20b.png"), "tile/a b.png");
        // 非法 % 序列整体作废：`%` 后只认两位十六进制数字，解出的字节须是合法 UTF-8
        assert_eq!(cache_key_from_path("/tile/a%zz.png"), "");
        assert_eq!(cache_key_from_path("/tile/a%2.png"), "");
        assert_eq!(cache_key_from_path("/tile/a%+F.png"), "");
        assert_eq!(cache_key_from_path("/tile/a%E9.png"), "");
    }

    #[test]
    fn traversal_and_empty_paths_are_rejected() {
        assert_eq!(cache_key_from_path("/"), "");
        assert_eq!(cache_key_from_path(""), "");
        assert_eq!(cache_key_from_path("/../../etc/passwd"), "");
        assert_eq!(cache_key_from_path("/tile/..%2fsecret"), "");
        assert_eq!(cache_key_from_path("/tile\\evil.png"), "");
    }

    /// 穿越检查按解码后的键做。编码过的 `..`、`\`、`/` 都不能绕过；空段同样拒绝。
    #[test]
    fn traversal_is_checked_after_percent_decoding() {
        for path in [
            "/tile/%2e%2e%2fsecret.png",
            "/%2e%2e%2f%2e%2e%2fetc/passwd",
            "/tile/%2E%2E/x.png",
            "/tile/.%2e/x.png",
            "/tile/%5cevil.png",
            "/tile/%5C..%5Cevil.png",
            "/tile%2fEX1_001.png",
            "/%2ftile/EX1_001.png",
            "/tile//EX1_001.png",
            "/tile/EX1_001.png/",
        ] {
            assert_eq!(cache_key_from_path(path), "", "{path}");
        }
        assert_eq!(cache_key_from_path("/tile/EX1_001.png"), "tile/EX1_001.png");
        assert_eq!(
            cache_key_from_path("/render/zhCN/256/EX1_001%5Fgolden.png"),
            "render/zhCN/256/EX1_001_golden.png",
            "与穿越无关的编码照常解码"
        );
        let dir = tempfile::tempdir().expect("临时目录");
        let stores = crate::stores::test_stores(dir.path());
        for path in [
            "/tile/%2e%2e%2fsecret.png",
            "/tile/%5cevil.png",
            "/tile%2fEX1_001.png",
        ] {
            assert_eq!(
                super::respond(Some(&stores), path).status(),
                tauri::http::StatusCode::BAD_REQUEST,
                "{path}"
            );
        }
    }

    #[test]
    fn content_types() {
        assert_eq!(content_type_for("tile/a.png"), "image/png");
        assert_eq!(content_type_for("tile/a.JPG"), "image/jpeg");
        assert_eq!(content_type_for("tile/a.jpeg"), "image/jpeg");
        assert_eq!(content_type_for("tile/a.webp"), "image/webp");
        assert_eq!(content_type_for("tile/a"), "application/octet-stream");
        // 真机缺陷 #15：按字节魔数优先（原画代图是 JPEG、键是 .png），认不出再按扩展名
        assert_eq!(
            super::content_type_of(
                &[0xff, 0xd8, 0xff, 0xe0],
                "render/zhCN/512/BG31_HERO_802.png"
            ),
            "image/jpeg"
        );
        assert_eq!(super::content_type_of(&PNG, "tile/a.jpg"), "image/png");
        assert_eq!(
            super::content_type_of(b"RIFF....WEBP", "tile/a.webp"),
            "image/webp"
        );
    }
}
