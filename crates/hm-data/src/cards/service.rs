//! 卡库的唯一写者：加载者串行，网络、读盘和落盘均在内容锁外。
//! 查询只借不可变快照；内容提交与 `(revision, Arc<CardsDb>)` 发布在同一段 state 锁内。
//! 状态和下载进度独立读取，不因 304、错误记账或进度变化重建卡库快照。

use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU8, Ordering};
use std::sync::{Arc, Mutex};

use super::db::{self, CardsDb, CardsDbAccess, CardsDbSource, CardsDbStatus};
use super::firestone::FirestonePack;
use crate::net::http_client::HttpClient;
use crate::sync::lock;

pub const CARDS_CATCHUP_INTERVAL_MS: i64 = 30 * 60 * 1000;
pub const CARDS_CATCHUP_PATIENCE_MS: i64 = 12 * 60 * 60 * 1000;
pub const CARDS_CATCHUP_SLOW_INTERVAL_MS: i64 = 3 * 60 * 60 * 1000;

fn catchup_interval(since: i64, last_at: i64) -> i64 {
    if last_at - since >= CARDS_CATCHUP_PATIENCE_MS {
        CARDS_CATCHUP_SLOW_INTERVAL_MS
    } else {
        CARDS_CATCHUP_INTERVAL_MS
    }
}

#[derive(Debug, Default)]
struct Catchup {
    build: i64,
    last_at: i64,
    since: i64,
}

#[derive(Debug)]
pub struct CardsService {
    state: Mutex<CardsDb>,
    published: Mutex<(u64, Arc<CardsDb>)>,
    load: Mutex<()>,
    locale: AtomicU8,
    received: AtomicI64,
    total: AtomicI64,
    progress_dirty: AtomicBool,
    game_build: AtomicI64,
    catchup: Mutex<Catchup>,
}

// 只有服务内部的分段加载能借工作库；宿主不持有锁或传入可写回调。
struct Access<'a>(&'a CardsService);

impl CardsDbAccess for Access<'_> {
    fn with_db<R>(&self, f: impl FnOnce(&mut CardsDb) -> R) -> R {
        let mut db = lock(&self.0.state);
        let before = db.content_revision;
        let legality = db.has_standard_legality();
        let out = f(&mut db);
        if db.content_revision != before || db.has_standard_legality() != legality {
            let snapshot = Arc::new(db.snapshot_copy());
            let mut published = lock(&self.0.published);
            published.0 += 1;
            published.1 = snapshot;
        }
        out
    }
}

// 加载中途 panic 也要复位进度、把「下载中」改成错误，否则状态页一直停在正在加载。
struct LoadReset<'a>(&'a CardsService);

impl Drop for LoadReset<'_> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            Access(self.0).with_db(CardsDb::abort_download);
        }
        self.0.note_progress(None);
    }
}

impl CardsService {
    pub fn new(db: CardsDb, locale: Option<&str>) -> Self {
        let snapshot = Arc::new(db.snapshot_copy());
        Self {
            state: Mutex::new(db),
            published: Mutex::new((0, snapshot)),
            load: Mutex::new(()),
            locale: AtomicU8::new(locale.map_or(0, encode_locale)),
            received: AtomicI64::new(-1),
            total: AtomicI64::new(-1),
            progress_dirty: AtomicBool::new(false),
            game_build: AtomicI64::new(0),
            catchup: Mutex::new(Catchup::default()),
        }
    }

    pub fn snapshot(&self) -> (u64, Arc<CardsDb>) {
        let published = lock(&self.published);
        (published.0, Arc::clone(&published.1))
    }

    pub fn set_locale(&self, locale: &str) {
        self.locale.store(encode_locale(locale), Ordering::Release);
    }

    // 在加载闸内选语言：排队前按旧设置创建的请求也跟随当前设置。
    fn target_locale<'a>(&self, requested: &'a str) -> &'a str {
        match self.locale.load(Ordering::Acquire) {
            1 => "zhCN",
            2 => "enUS",
            _ => requested,
        }
    }

    pub fn load(&self, http: &dyn HttpClient, locale: &str, force: bool) -> bool {
        let _load = lock(&self.load);
        let _reset = LoadReset(self);
        db::load_cards_phased(
            &Access(self),
            http,
            self.target_locale(locale),
            force,
            |received, total| self.note_progress(Some((received, total))),
        )
    }

    pub fn load_cache_only(&self, locale: &str) -> bool {
        let _load = lock(&self.load);
        db::load_cards_cache_only_phased(&Access(self), self.target_locale(locale))
    }

    pub fn refresh_standard_sets(&self, http: &dyn HttpClient, force: bool) -> bool {
        let _load = lock(&self.load);
        let before = lock(&self.published).0;
        db::refresh_standard_sets_phased(&Access(self), http, force);
        lock(&self.published).0 != before
    }

    pub fn apply_arena_discover_pool(&self, card_ids: &[String]) -> bool {
        let _load = lock(&self.load);
        db::apply_arena_discover_pool_phased(&Access(self), card_ids)
    }

    pub fn apply_assemble_cloud(
        &self,
        files: &indexmap::IndexMap<String, std::sync::Arc<serde_json::Value>>,
    ) -> bool {
        let _load = lock(&self.load);
        Access(self).with_db(|db| db.apply_assemble_cloud(files))
    }

    pub fn refresh_related(&self, http: &dyn HttpClient, save_to: &Path) -> bool {
        let _load = lock(&self.load);
        db::refresh_related_phased(&Access(self), http, save_to)
    }

    pub fn apply_firestone_pack(&self, pack: &FirestonePack) {
        let _load = lock(&self.load);
        Access(self).with_db(|db| db.load_firestone_pack(Some(pack)));
    }

    pub fn has_cache(&self, locale: &str) -> bool {
        self.snapshot().1.has_cache(locale)
    }

    fn note_progress(&self, progress: Option<(u64, Option<u64>)>) {
        let (received, total) = progress.map_or((-1, -1), |(r, t)| {
            (
                i64::try_from(r).unwrap_or(i64::MAX),
                t.and_then(|t| i64::try_from(t).ok()).unwrap_or(-1),
            )
        });
        let old_received = self.received.swap(received, Ordering::Relaxed);
        let old_total = self.total.swap(total, Ordering::Relaxed);
        if old_received != received || old_total != total {
            self.progress_dirty.store(true, Ordering::Release);
        }
    }

    pub fn take_progress_dirty(&self) -> bool {
        self.progress_dirty.swap(false, Ordering::AcqRel)
    }

    pub fn note_game_build(&self, build: Option<i64>) {
        if let Some(build) = build.filter(|b| *b > 0) {
            self.game_build.store(build, Ordering::Relaxed);
        }
    }

    pub fn behind_game(&self) -> Option<i64> {
        let game = self.game_build.load(Ordering::Relaxed);
        let db = lock(&self.state);
        db.build
            .filter(|cards| game > 0 && *cards < game)
            .map(|_| game)
    }

    pub fn claim_catchup(&self, now: i64) -> bool {
        let Some(game) = self.behind_game() else {
            return false;
        };
        let mut catchup = lock(&self.catchup);
        if catchup.build == game {
            if now - catchup.last_at < catchup_interval(catchup.since, catchup.last_at) {
                return false;
            }
        } else {
            catchup.since = now;
        }
        catchup.build = game;
        catchup.last_at = now;
        true
    }

    pub fn view(&self) -> hm_contract::types::CardsDbVM {
        self.frame_view().0
    }

    /// 状态摘要和内容身份同次捕获，帧内评分与卡库修订不能再各自重读发布槽。
    pub fn frame_view(&self) -> (hm_contract::types::CardsDbVM, Arc<CardsDb>) {
        use hm_contract::types::{CardsDbSource as Src, CardsDbStatus as St};
        let db = lock(&self.state);
        let game = self.game_build.load(Ordering::Relaxed);
        let game_build = db
            .build
            .filter(|cards| game > 0 && *cards < game)
            .map(|_| game);
        let catchup = lock(&self.catchup);
        let catchup_next_at = game_build
            .filter(|game| catchup.build == *game)
            .map(|_| catchup.last_at + catchup_interval(catchup.since, catchup.last_at));
        let (revision, cards) = self.snapshot();
        let view = hm_contract::types::CardsDbVM {
            revision,
            status: match db.status {
                CardsDbStatus::Idle => St::Idle,
                CardsDbStatus::Downloading => St::Downloading,
                CardsDbStatus::Ready => St::Ready,
                CardsDbStatus::Error => St::Error,
            },
            // 有卡牌时与同帧修订号/快照绑定；空库仍显示本次请求语言。
            locale: if cards.count() == 0 {
                db.locale.clone()
            } else {
                cards.locale.clone()
            },
            count: i64::try_from(db.count()).unwrap_or(i64::MAX),
            downloaded_bytes: (db.status == CardsDbStatus::Downloading)
                .then(|| self.received.load(Ordering::Relaxed))
                .filter(|n| *n >= 0),
            total_bytes: (db.status == CardsDbStatus::Downloading)
                .then(|| self.total.load(Ordering::Relaxed))
                .filter(|n| *n > 0),
            error: db.error.clone(),
            related_error: db.last_related_error.as_ref().map(|r| {
                hm_contract::types::CardsDbRelatedError {
                    message: r.message.clone(),
                    page: r.page,
                    attempts: r.attempts,
                }
            }),
            firestone: db.firestone_version.clone().map(|version| {
                hm_contract::types::CardsDbFirestone {
                    version,
                    related: i64::try_from(db.firestone_related_count).unwrap_or(i64::MAX),
                }
            }),
            source: db.source.map(|s| match s {
                CardsDbSource::Bundled => Src::Bundled,
                CardsDbSource::Cache => Src::Cache,
                CardsDbSource::Network => Src::Network,
            }),
            build: db.build,
            game_build,
            latest_build: db.latest_build,
            catchup_next_at,
        };
        (view, cards)
    }

    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn with_db_for_test<R>(
        &self,
        progress: Option<(u64, Option<u64>)>,
        f: impl FnOnce(&mut CardsDb) -> R,
    ) -> R {
        let _load = lock(&self.load);
        if progress.is_some() {
            self.note_progress(progress);
        }
        Access(self).with_db(f)
    }
}

fn encode_locale(locale: &str) -> u8 {
    match locale {
        "zhCN" => 1,
        "enUS" => 2,
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cards::db::CardsDbOptions;
    use crate::cards::snapshot;
    use crate::net::http_client::{
        HttpError, HttpRequest, HttpResponse, OfflineHttpClient, StubHttpClient,
    };
    use serde_json::json;

    fn seeded(dir: &Path, locale: &str, name: &str) -> CardsService {
        std::fs::write(
            dir.join(format!("cards-{locale}-v7.json")),
            json!([{ "id": "CS2_029", "dbfId": 315, "name": name, "cost": 4 }]).to_string(),
        )
        .expect("seed cache");
        let service = CardsService::new(CardsDb::new(dir, CardsDbOptions::default()), None);
        assert!(service.load_cache_only(locale));
        service
    }

    #[derive(Debug)]
    struct InspectingHttp<'a> {
        service: &'a CardsService,
        inner: StubHttpClient,
        frames: Mutex<Vec<(hm_contract::types::CardsDbVM, Arc<CardsDb>)>>,
    }

    impl HttpClient for InspectingHttp<'_> {
        fn fetch_response_limited_with_progress(
            &self,
            req: &HttpRequest,
            progress: &mut dyn FnMut(u64, Option<u64>),
        ) -> Result<HttpResponse, HttpError> {
            lock(&self.frames).push(self.service.frame_view());
            self.inner
                .fetch_response_limited_with_progress(req, progress)
        }
    }

    #[test]
    fn loading_another_locale_keeps_frame_identity_on_published_cards() {
        for (initial, initial_name, target, target_name) in [
            ("zhCN", "火球术", "enUS", "Fireball"),
            ("enUS", "Fireball", "zhCN", "火球术"),
        ] {
            let dir = tempfile::tempdir().expect("tempdir");
            let service = seeded(dir.path(), initial, initial_name);
            let (before, old_cards) = service.frame_view();
            service.set_locale(target);

            // 未找到目标缓存时仍保留旧索引；不能仅因开始读新语言而改写身份。
            assert!(!service.load_cache_only(target));
            let (pending, cards) = service.frame_view();
            assert_eq!(pending.status, hm_contract::types::CardsDbStatus::Ready);
            assert_eq!(pending.locale, initial);
            assert_eq!(pending.revision, before.revision);
            assert!(Arc::ptr_eq(&cards, &old_cards));

            let client = InspectingHttp {
                service: &service,
                inner: StubHttpClient::new(),
                frames: Mutex::new(Vec::new()),
            };
            client.inner.route_bytes(
                snapshot::HSJSON_LATEST_INDEX_URL,
                b"<a href=\"/v1/999999/\">".to_vec(),
            );
            client.inner.route_json(
                snapshot::hsjson_cards_url(target),
                &json!([{ "id": "CS2_029", "dbfId": 315, "name": target_name, "cost": 4 }]),
            );
            assert!(service.load(&client, target, true));
            let frames = lock(&client.frames);
            assert!(frames.len() >= 2, "目录与正文请求都检查加载中身份");
            for (view, cards) in frames.iter() {
                assert_eq!(view.status, hm_contract::types::CardsDbStatus::Downloading);
                assert_eq!(view.locale, initial);
                assert_eq!(view.locale, cards.locale);
                assert_eq!(view.revision, before.revision);
                assert_eq!(cards.get("CS2_029").expect("old card").name, initial_name);
            }
            let (ready, cards) = service.frame_view();
            assert_eq!(ready.status, hm_contract::types::CardsDbStatus::Ready);
            assert_eq!(ready.locale, target);
            assert_eq!(ready.locale, cards.locale);
            assert!(ready.revision > before.revision);
            assert_eq!(cards.get("CS2_029").expect("new card").name, target_name);
            assert_eq!(old_cards.locale, initial);
            assert_eq!(
                old_cards.get("CS2_029").expect("retained card").name,
                initial_name
            );
        }
    }

    #[test]
    fn failed_language_load_cannot_relabel_a_later_content_snapshot() {
        for (initial, initial_name, target) in
            [("zhCN", "火球术", "enUS"), ("enUS", "Fireball", "zhCN")]
        {
            let dir = tempfile::tempdir().expect("tempdir");
            let service = seeded(dir.path(), initial, initial_name);
            let (before, old_cards) = service.frame_view();
            service.set_locale(target);
            service.load(&OfflineHttpClient, target, true);
            assert_eq!(
                service.view().status,
                hm_contract::types::CardsDbStatus::Error
            );
            assert_eq!(service.snapshot().0, before.revision);
            // 随后的衍生数据更新会发布新快照，但它仍然使用原语言卡牌。
            service.apply_firestone_pack(&FirestonePack {
                version: "identity-regression".into(),
                ..FirestonePack::default()
            });
            let (view, cards) = service.frame_view();
            assert!(view.revision > before.revision);
            assert!(cards.shares_index_with(&old_cards));
            assert_eq!(cards.locale, initial);
            assert_eq!(view.locale, initial);
            assert_eq!(
                cards.get("CS2_029").expect("retained card").name,
                initial_name
            );
        }
    }

    /// 目录探测照常走桩；卡表正文报过一段进度、帧循环取走进度标记之后 panic。
    #[derive(Debug)]
    struct PanicsMidBody<'a> {
        service: &'a CardsService,
        inner: StubHttpClient,
    }

    impl HttpClient for PanicsMidBody<'_> {
        fn fetch_response_limited_with_progress(
            &self,
            req: &HttpRequest,
            progress: &mut dyn FnMut(u64, Option<u64>),
        ) -> Result<HttpResponse, HttpError> {
            if req.url == snapshot::HSJSON_LATEST_INDEX_URL {
                return self
                    .inner
                    .fetch_response_limited_with_progress(req, progress);
            }
            progress(512, Some(4096));
            self.service.take_progress_dirty();
            panic!("传输层缺陷");
        }
    }

    #[test]
    fn panicking_load_resets_progress_and_reports_an_error() {
        let dir = tempfile::tempdir().expect("tempdir");
        let service = CardsService::new(CardsDb::new(dir.path(), CardsDbOptions::default()), None);
        service.load(&OfflineHttpClient, "zhCN", true);
        assert!(service.view().error.is_some(), "先留下一次失败的原因");

        let http = PanicsMidBody {
            service: &service,
            inner: StubHttpClient::new(),
        };
        http.inner.route_bytes(
            snapshot::HSJSON_LATEST_INDEX_URL,
            b"<a href=\"/v1/999999/\">".to_vec(),
        );
        let crashed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            service.load(&http, "zhCN", true)
        }));
        assert!(crashed.is_err());
        let view = service.view();
        assert_eq!(view.status, hm_contract::types::CardsDbStatus::Error);
        assert_eq!(view.error, None, "上一次的原因不挂到这次");
        assert_eq!(
            (
                service.received.load(Ordering::Relaxed),
                service.total.load(Ordering::Relaxed)
            ),
            (-1, -1)
        );
        assert!(service.take_progress_dirty(), "复位后要推一帧");

        // 加载闸没被卡住：下一次照常装上
        let ok = StubHttpClient::new();
        ok.route_bytes(
            snapshot::HSJSON_LATEST_INDEX_URL,
            b"<a href=\"/v1/999999/\">".to_vec(),
        );
        ok.route_json(
            snapshot::hsjson_cards_url("zhCN"),
            &json!([{ "id": "CS2_029", "dbfId": 315, "name": "火球术", "cost": 4 }]),
        );
        assert!(service.load(&ok, "zhCN", true));
        assert_eq!(
            service.view().status,
            hm_contract::types::CardsDbStatus::Ready
        );
    }

    #[test]
    fn empty_failed_load_reports_the_requested_locale() {
        let dir = tempfile::tempdir().expect("tempdir");
        let service = CardsService::new(CardsDb::new(dir.path(), CardsDbOptions::default()), None);
        service.load(&OfflineHttpClient, "enUS", true);
        let (view, cards) = service.frame_view();
        assert_eq!(view.count, 0);
        assert_eq!(cards.count(), 0);
        assert_eq!(view.status, hm_contract::types::CardsDbStatus::Error);
        assert_eq!(view.locale, "enUS");
    }
}
