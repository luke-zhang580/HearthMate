//! 竞技场领域服务：状态、侧车去重、轮次投影与持久化的唯一所有者。
//!
//! 锁序在服务内闭合：IO 闸 → state → rarity 快照叶子；cache 只查/存，绝不持它取 state。
//! 卡库是不可变发布快照，战绩和云表由调用者提供值/借用；服务不回调宿主锁。
//! 写盘及逐轮评分均在 state 锁外，失败只记账、不丢待写修订。

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI64, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use hm_contract::types::{ArenaMode, ArenaRun, StoreIssue};
use hm_core::log::arena::{ArenaEvent, ARENA_CONTAINS_SETTLE_MS};

use super::memory_deck::{ArenaDeckFrameStats, ArenaMemoryDeckApply, ArenaMemoryDraft};
use super::store::{ArenaFlushStep, ArenaStore, ArenaStoreOptions, RarityLookup, SetRunModeResult};
use super::{runs, wiring, PackageMembers};
use crate::cards::CardsDb;
use crate::clock::Clock;
use crate::sync::lock;

#[path = "service_view.rs"]
mod views;
pub use super::view::ArenaOfferInput;
pub use views::{ArenaRunsRequest, ArenaRunsView};

pub const ARENA_DRAFT_FLUSH_COALESCE_MS: i64 = 60_000;

/// 写盘失败后的退避起点：每连败一次翻倍，封顶 [`FLUSH_RETRY_MAX_MS`]，不放弃。
const FLUSH_RETRY_BASE_MS: u64 = 250;
const FLUSH_RETRY_MAX_MS: u64 = 60_000;

#[derive(Debug)]
struct State {
    store: ArenaStore,
    memory: ArenaMemoryDeckApply,
    contains_due: i64,
    tally_epoch: u64,
    match_modes_revision: u64,
    match_modes: std::collections::HashMap<String, ArenaMatchRow>,
    match_mode_revisions: std::collections::HashMap<String, u64>,
}

#[derive(Debug)]
pub struct ArenaService {
    state: Mutex<State>,
    io: Mutex<()>,
    cache: Mutex<views::ArenaCache>,
    revision: AtomicI64,
    matches_revision: AtomicI64,
    dirty_since: AtomicI64,
    next_flush_at: AtomicI64,
    flush_failures: AtomicU32,
    deck_model_file: PathBuf,
    deck_model: OnceLock<hm_core::rules::deck_model::DeckModelTables>,
    rarity: Arc<CardsRarity>,
}

#[derive(Debug)]
struct CardsRarity(Mutex<(u64, Arc<CardsDb>)>);
impl RarityLookup for CardsRarity {
    fn rarity_of(&self, card_id: &str) -> Option<String> {
        lock(&self.0).1.get(card_id).and_then(|c| c.rarity.clone())
    }
}

/// 竞技场归轮只需要活动战绩的四列，不复制时间轴等明细。
pub use crate::matches::view::ArenaMatchRow;

impl ArenaMatchRow {
    fn as_ref(&self) -> runs::ArenaMatchRef<'_> {
        runs::ArenaMatchRef {
            ts: self.ts,
            game_type: self.game_type.as_deref(),
            result: &self.result,
            deck_code: self.deck_code.as_deref(),
        }
    }
}

/// 每轮最后一局的模式证据；只存四列，不克隆完整战绩，也不读取磁盘。
fn match_modes(
    runs: &[ArenaRun],
    rows: &[ArenaMatchRow],
) -> std::collections::HashMap<String, ArenaMatchRow> {
    let refs: Vec<_> = rows.iter().map(ArenaMatchRow::as_ref).collect();
    let grouped = runs::group_arena_matches_by_run(
        runs,
        &refs,
        Some(&|code| hm_core::deckstring::deck_list_fingerprint(Some(code))),
    );
    runs.iter()
        .zip(grouped)
        .filter_map(|(run, rows)| {
            rows.last().map(|row| {
                (
                    run.id.clone(),
                    ArenaMatchRow {
                        ts: row.ts,
                        game_type: row.game_type.map(str::to_owned),
                        result: row.result.to_owned(),
                        deck_code: row.deck_code.map(str::to_owned),
                    },
                )
            })
        })
        .collect()
}

/// 先取代次再投影战绩；清除与提交共享 state 锁，旧投影不能复活清除前的胜负。
#[derive(Debug)]
pub struct ArenaTallySnapshot {
    epoch: u64,
    runs: Vec<ArenaRun>,
}

impl ArenaService {
    pub fn open(
        file: &Path,
        deck_model_file: PathBuf,
        clock: Clock,
        cards: Arc<CardsDb>,
        matches_revision: u64,
        matches: &[ArenaMatchRow],
    ) -> Self {
        let rarity = Arc::new(CardsRarity(Mutex::new((0, cards))));
        let store = ArenaStore::open(
            file,
            ArenaStoreOptions {
                persist_debounce_ms: super::DEFAULT_PERSIST_DEBOUNCE_MS,
                clock,
                rarity_of: Some(rarity.clone()),
            },
        );
        let ordered = runs::sort_arena_runs_chronologically(store.list());
        let match_modes = match_modes(&ordered, matches);
        Self {
            state: Mutex::new(State {
                store,
                memory: ArenaMemoryDeckApply::default(),
                contains_due: 0,
                tally_epoch: 0,
                match_modes_revision: matches_revision,
                match_modes,
                match_mode_revisions: std::collections::HashMap::new(),
            }),
            io: Mutex::new(()),
            cache: Mutex::new(views::ArenaCache::default()),
            revision: AtomicI64::new(0),
            matches_revision: AtomicI64::new(0),
            dirty_since: AtomicI64::new(0),
            next_flush_at: AtomicI64::new(0),
            flush_failures: AtomicU32::new(0),
            deck_model_file,
            deck_model: OnceLock::new(),
            rarity,
        }
    }

    pub fn revision(&self) -> i64 {
        self.revision.load(Ordering::Acquire)
    }
    /// 云表也会使展示失效；此入口只动原子，不取领域锁。
    pub fn invalidate(&self) -> i64 {
        self.revision.fetch_add(1, Ordering::AcqRel) + 1
    }
    pub fn invalidate_matches(&self) {
        self.matches_revision.fetch_add(1, Ordering::AcqRel);
    }
    pub fn issues(&self) -> Vec<StoreIssue> {
        lock(&self.state).store.issues()
    }
    pub fn write_blocked(&self) -> bool {
        lock(&self.state).store.write_blocked()
    }
    pub fn current(&self) -> Option<ArenaRun> {
        lock(&self.state).store.current().cloned()
    }
    pub fn draft_mode(&self) -> Option<String> {
        lock(&self.state).store.draft_mode().map(str::to_owned)
    }
    pub fn is_redrafting(&self) -> bool {
        lock(&self.state)
            .store
            .current()
            .is_some_and(|r| r.done != Some(true) && r.redrafting == Some(true))
    }
    pub fn package_index(&self) -> Arc<super::ArenaPackageIndex> {
        lock(&self.state).store.package_index()
    }
    pub fn frame_stats(&self) -> Option<ArenaDeckFrameStats> {
        lock(&self.state)
            .memory
            .published()
            .filter(|s| !s.is_empty())
            .cloned()
    }

    pub fn set_run_mode(
        &self,
        run_id: &str,
        mode: ArenaMode,
        matches_revision: u64,
    ) -> SetRunModeResult {
        let mut state = lock(&self.state);
        let out = state.store.set_run_mode(run_id, mode);
        if out != SetRunModeResult::NotFound {
            let watermark = state
                .match_mode_revisions
                .entry(run_id.to_owned())
                .or_default();
            *watermark = (*watermark).max(matches_revision);
        }
        if out == SetRunModeResult::Ok {
            self.invalidate();
        }
        out
    }

    /// 从同一份最新活动集同步模式；只回写事实变化的轮次，不覆盖未变化的手动选择。
    /// 计算在 state 锁外；清除水位与手动选择水位在提交锁内核对，迟到投影不能回退新状态。
    pub fn apply_match_modes(&self, revision: u64, current: &[ArenaMatchRow]) -> bool {
        let snapshot = self.tally_snapshot();
        let modes = match_modes(&snapshot.runs, current);
        let mut state = lock(&self.state);
        if state.tally_epoch != snapshot.epoch || revision < state.match_modes_revision {
            return false;
        }
        let mut changed = false;
        for (id, row) in &modes {
            if state.match_modes.get(id) == Some(row)
                || state
                    .match_mode_revisions
                    .get(id)
                    .is_some_and(|old| *old >= revision)
            {
                continue;
            }
            // 分组计算期间发生的手动选择以实际提交值为准。
            let captured_mode = snapshot
                .runs
                .iter()
                .find(|run| run.id == *id)
                .and_then(|run| run.mode);
            let current_mode = state
                .store
                .list()
                .iter()
                .find(|run| run.id == *id)
                .and_then(|run| run.mode);
            if current_mode != captured_mode {
                continue;
            }
            if let Some(mode) = runs::arena_mode_from_game_type(row.game_type.as_deref()) {
                changed |= state.store.set_run_mode(id, mode) == SetRunModeResult::Ok;
            }
        }
        state.match_modes_revision = revision;
        state.match_modes = modes;
        if changed {
            self.invalidate();
        }
        changed
    }

    pub fn on_event(&self, event: &ArenaEvent, catchup: bool, now: i64, cards: &CardsDb) -> bool {
        let mut broadcast = true;
        {
            let mut state = lock(&self.state);
            if hm_core::log::arena::arena_should_flush_contains_on_event(
                event,
                state.contains_due > 0,
            ) {
                state.contains_due = 0;
                state.store.finish_contains();
            }
            state.store.set_catching_up(catchup);
            wiring::apply_arena_event(&mut state.store, event, catchup);
            state.store.set_catching_up(false);
            match event {
                ArenaEvent::ContainsBegin { .. } | ArenaEvent::Contains { .. } => {
                    state.contains_due = now + ARENA_CONTAINS_SETTLE_MS;
                    broadcast = false;
                }
                ArenaEvent::Mode { mode, .. }
                    if hm_core::log::arena::arena_draft_mode_ends_run(mode)
                        || mode == "ACTIVE_DRAFT_DECK" =>
                {
                    state.contains_due = 0
                }
                _ => {}
            }
        }
        broadcast |= self.flush_queue_codes(cards);
        if broadcast {
            self.invalidate();
        }
        broadcast
    }

    pub fn flush_contains(&self, now: i64) -> bool {
        let mut state = lock(&self.state);
        if state.contains_due == 0 || now < state.contains_due {
            return false;
        }
        state.contains_due = 0;
        state.store.finish_contains();
        self.invalidate();
        true
    }
    pub fn cancel_contains(&self) {
        lock(&self.state).contains_due = 0;
    }

    pub fn end_log_session(&self) {
        let mut state = lock(&self.state);
        state.contains_due = 0;
        state.store.end_log_session();
        self.invalidate();
    }

    pub fn deck_model(&self) -> &hm_core::rules::deck_model::DeckModelTables {
        self.deck_model.get_or_init(|| {
            let value = std::fs::read_to_string(&self.deck_model_file)
                .ok()
                .and_then(|text| serde_json::from_str(&text).ok())
                .unwrap_or(serde_json::Value::Null);
            hm_core::rules::deck_model::from_value(&value)
        })
    }

    fn decode_code(&self, code: &str, cards: &CardsDb) -> super::ArenaDeckDecode {
        use hm_core::rules::deck_model::SideboardKind;
        super::decode_arena_deckstring_full(
            code,
            &|dbf| cards.get_by_dbf(dbf).map(|c| c.id.clone()),
            &|owner, dbf| match self.deck_model().sideboard_kind(owner, dbf) {
                Some(SideboardKind::Merge { copies }) => Some(copies),
                _ => None,
            },
        )
    }

    pub fn bind_queue_deck(&self, deck_id: &str, code: &str, cards: &CardsDb) -> bool {
        let decoded = self.decode_code(code, cards);
        let changed = lock(&self.state)
            .store
            .bind_decoded_arena_deck(deck_id, code, &decoded);
        let changed = self.flush_queue_codes(cards) || changed;
        if changed {
            self.invalidate();
        }
        changed
    }

    pub fn flush_queue_codes(&self, cards: &CardsDb) -> bool {
        let pending = lock(&self.state).store.undecoded_queued_codes();
        let ready: Vec<_> = pending
            .into_iter()
            .map(|(id, code)| {
                let decoded = self.decode_code(&code, cards);
                (id, code, decoded)
            })
            .filter(|(_, _, d)| d.complete)
            .collect();
        let mut state = lock(&self.state);
        let mut changed = false;
        for (id, code, decoded) in &ready {
            changed |= state.store.bind_decoded_arena_deck(id, code, decoded);
        }
        state.store.flush_pending_queued_decks() || changed
    }

    pub fn cards_ready(&self, cards: Arc<CardsDb>) -> bool {
        let renormalized = lock(&self.state)
            .store
            .set_rarity_of(Some(self.rarity.clone()));
        let queued = self.flush_queue_codes(&cards);
        if renormalized || queued {
            self.invalidate();
        }
        renormalized || queued
    }

    /// 发布卡库后使轮次展示失效；此叶子不回调工作卡库。并发发布不允许旧代次覆写新快照。
    pub fn publish_cards(&self, revision: u64, cards: Arc<CardsDb>) {
        let mut published = lock(&self.rarity.0);
        if revision > published.0 {
            *published = (revision, cards);
            self.invalidate();
        }
    }

    pub fn apply_memory_draft(
        &self,
        draft: &ArenaMemoryDraft,
        scene: Option<i64>,
        now: i64,
    ) -> bool {
        let mut state = lock(&self.state);
        let State { store, memory, .. } = &mut *state;
        let out = memory.apply(store, draft, scene, now);
        if out.store_changed {
            self.invalidate();
        }
        out.changed()
    }

    pub fn set_package_members(&self, lookup: Option<Arc<dyn PackageMembers>>) {
        lock(&self.state).store.set_package_members_of(lookup);
    }
    /// `season_start`：本赛季起点（`super::season::arena_season_start_ts`），早于它见到的组整组换新。
    pub fn learn_packages(&self, mem: &hm_contract::types::MemReaderVM, season_start: i64) -> bool {
        if mem.offsets_suspect == Some(true) {
            return false;
        }
        let (Some(choices), Some(packages)) =
            (mem.arena_choices.as_deref(), mem.arena_packages.as_deref())
        else {
            return false;
        };
        if choices.len() != 3 || packages.len() != 3 || packages.iter().all(Vec::is_empty) {
            return false;
        }
        let mut state = lock(&self.state);
        state.store.note_recent_packages(choices, packages);
        state.store.learn_packages(choices, packages, season_start)
    }

    pub fn tally_snapshot(&self) -> ArenaTallySnapshot {
        let state = lock(&self.state);
        ArenaTallySnapshot {
            epoch: state.tally_epoch,
            runs: runs::sort_arena_runs_chronologically(state.store.list()),
        }
    }

    pub fn settle_tallies(&self, snapshot: ArenaTallySnapshot, rows: &[ArenaMatchRow]) -> bool {
        let records = views::run_records(&snapshot.runs, rows, None).0;
        let updates: Vec<_> = snapshot
            .runs
            .iter()
            .zip(records)
            .filter_map(|(run, record)| {
                runs::arena_run_tally_update(run.tally.as_ref(), &record)
                    .map(|tally| (run.id.clone(), tally))
            })
            .collect();
        let mut state = lock(&self.state);
        if state.tally_epoch != snapshot.epoch {
            return false;
        }
        let changed = updates.into_iter().fold(false, |changed, (id, tally)| {
            state.store.set_run_tally(&id, tally) || changed
        });
        if changed {
            self.invalidate();
        }
        changed
    }

    pub fn clear_tallies(&self, matches_revision: u64) -> usize {
        let mut state = lock(&self.state);
        state.tally_epoch = state.tally_epoch.wrapping_add(1);
        state.match_modes_revision = state.match_modes_revision.max(matches_revision);
        let cleared = state.store.clear_run_tallies();
        self.invalidate_matches();
        self.invalidate();
        cleared
    }

    pub fn backfill_modes(&self, rows: &[ArenaMatchRow]) -> bool {
        let snapshot = self.tally_snapshot();
        let pending =
            |r: &ArenaRun| r.mode.is_none() && r.deck_codes.as_ref().is_some_and(|c| !c.is_empty());
        if !snapshot.runs.iter().any(pending) {
            return false;
        }
        let records = views::run_records(&snapshot.runs, rows, None).0;
        let mut state = lock(&self.state);
        if state.tally_epoch != snapshot.epoch {
            return false;
        }
        let mut changed = false;
        for (run, record) in snapshot
            .runs
            .iter()
            .zip(records)
            .filter(|(run, _)| pending(run))
        {
            let mode = match (
                record.normal.0 + record.normal.1 > 0,
                record.underground.0 + record.underground.1 > 0,
            ) {
                (true, false) => ArenaMode::Normal,
                (false, true) => ArenaMode::Underground,
                _ => continue,
            };
            if state
                .store
                .list()
                .iter()
                .any(|r| r.id == run.id && r.mode.is_none())
            {
                changed |= state.store.set_run_mode(&run.id, mode) == SetRunModeResult::Ok;
            }
        }
        if changed {
            self.invalidate();
        }
        changed
    }

    pub fn flush_dirty(&self, now: i64, done_at: impl FnOnce() -> i64) {
        if now < self.next_flush_at.load(Ordering::Relaxed) {
            return;
        }
        let (dirty, drafting) = {
            let state = lock(&self.state);
            (
                state.store.is_dirty(),
                state.store.draft_mode().is_some_and(|m| {
                    m == "DRAFTING" || m == hm_core::log::arena::ARENA_REDRAFTING_MODE
                }),
            )
        };
        if !dirty {
            self.dirty_since.store(0, Ordering::Relaxed);
            return;
        }
        let first = match self.dirty_since.load(Ordering::Relaxed) {
            0 => {
                self.dirty_since.store(now, Ordering::Relaxed);
                now
            }
            at => at,
        };
        if drafting && now - first < ARENA_DRAFT_FLUSH_COALESCE_MS {
            return;
        }
        if self.flush() {
            self.dirty_since.store(0, Ordering::Relaxed);
            self.flush_failures.store(0, Ordering::Relaxed);
            self.next_flush_at.store(0, Ordering::Relaxed);
        } else {
            let failures = self.flush_failures.fetch_add(1, Ordering::Relaxed) + 1;
            let delay =
                crate::backoff::doubling_ms(FLUSH_RETRY_BASE_MS, failures, FLUSH_RETRY_MAX_MS);
            self.next_flush_at.store(
                done_at().saturating_add(i64::try_from(delay).unwrap_or(i64::MAX)),
                Ordering::Relaxed,
            );
        }
    }

    pub fn flush(&self) -> bool {
        use super::packages::ArenaPackageFlushStep;
        let _io = lock(&self.io);
        let (runs, packages) = {
            let mut state = lock(&self.state);
            (
                state.store.begin_flush(),
                state.store.begin_flush_packages(),
            )
        };
        if runs.settled {
            self.invalidate();
        }
        let packages_ok = match packages {
            ArenaPackageFlushStep::Clean => true,
            ArenaPackageFlushStep::Blocked => false,
            ArenaPackageFlushStep::Write(job) => {
                #[cfg(any(test, feature = "test-support"))]
                io_probe::note(self);
                let rev = job.revision();
                let result = job.write();
                lock(&self.state).store.finish_flush_packages(rev, result)
            }
        };
        let runs_ok = match runs.step {
            ArenaFlushStep::Clean => true,
            ArenaFlushStep::Blocked => false,
            ArenaFlushStep::Write(job) => {
                #[cfg(any(test, feature = "test-support"))]
                io_probe::note(self);
                let result = job.write();
                lock(&self.state).store.finish_flush(job.rev(), result)
            }
        };
        runs_ok && packages_ok
    }

    /// 只供跨 crate 现有夹具装配；生产不能借出可变存储或在领域锁内回调宿主。
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn with_store_for_test<R>(&self, f: impl FnOnce(&mut ArenaStore) -> R) -> R {
        f(&mut lock(&self.state).store)
    }
}

#[cfg(any(test, feature = "test-support"))]
#[doc(hidden)]
pub mod io_probe {
    use std::cell::RefCell;
    type Probe = Box<dyn Fn(bool)>;
    thread_local! { static PROBE: RefCell<Option<Probe>> = const { RefCell::new(None) }; }
    pub fn set(probe: Option<Probe>) {
        PROBE.with(|p| *p.borrow_mut() = probe);
    }
    pub(super) fn note(service: &super::ArenaService) {
        PROBE.with(|p| {
            if let Some(f) = p.borrow().as_ref() {
                f(service.state.try_lock().is_ok());
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::arena::view::ArenaViewBuilder;
    use crate::arena_pick_score::ArenaStatBundle;
    use crate::cards::db::CardsDbOptions;

    const NOW: i64 = 1_789_819_200_000;

    fn open(dir: &Path, cards: &Arc<CardsDb>) -> ArenaService {
        ArenaService::open(
            &dir.join("arena.json"),
            dir.join("deck-model.json"),
            Clock::Fixed(NOW),
            Arc::clone(cards),
            0,
            &[],
        )
    }

    /// 轮次列表（行数）与赛季摘要（轮次数）；键没变时拿到的是缓存。
    fn view(service: &ArenaService, cards: &CardsDb) -> (usize, i64) {
        let view = match service.begin_runs_view(0, 0, "", None, NOW) {
            ArenaRunsRequest::Cached(view) => view,
            ArenaRunsRequest::Build(work) => {
                let none = || ArenaStatBundle {
                    global: None,
                    by_class: None,
                };
                let builder = ArenaViewBuilder {
                    cards,
                    normal: none(),
                    underground: none(),
                    hero_guides: None,
                    classes_normal: None,
                    classes_underground: None,
                };
                service.finish_runs_view(work, &[], &builder)
            }
        };
        let season = &view.season;
        let games = season
            .normal
            .iter()
            .chain(&season.underground)
            .map(|m| m.games)
            .sum();
        (view.payload().len(), games)
    }

    /// 落盘前结算的牌集快照新建了轮次，写盘被拒（拒写模式 / 写失败）也要让展示失效，
    /// 列表与摘要一起看到新轮次；结算没有改动时版本号不动。
    #[test]
    fn flush_settlement_invalidates_even_when_the_write_is_refused() {
        for blocked in [true, false] {
            let dir = tempfile::tempdir().expect("临时目录");
            let cards = Arc::new(CardsDb::new(
                dir.path().join("cards"),
                CardsDbOptions::default(),
            ));
            // 目录占住 arena.json：先占是读盘失败进入拒写，后占是写盘失败
            if blocked {
                std::fs::create_dir(dir.path().join("arena.json")).expect("占位目录");
            }
            let service = open(dir.path(), &cards);
            if !blocked {
                std::fs::create_dir(dir.path().join("arena.json")).expect("占位目录");
            }
            assert_eq!(service.write_blocked(), blocked);
            assert_eq!(view(&service, &cards), (0, 0), "blocked={blocked}");
            service.with_store_for_test(|store| {
                store.begin_contains(None, None, Some(NOW - 1_000));
                store.add_contains("CS2_029");
            });
            let before = service.revision();
            assert!(!service.flush(), "blocked={blocked}：写盘被拒");
            assert!(
                service.revision() > before,
                "blocked={blocked}：结算改动了轮次"
            );
            assert_eq!(service.with_store_for_test(|store| store.list().len()), 1);
            assert_eq!(view(&service, &cards), (1, 1), "blocked={blocked}");

            let settled = service.revision();
            assert!(!service.flush(), "blocked={blocked}：仍是脏数据、仍写不进");
            assert_eq!(
                service.revision(),
                settled,
                "blocked={blocked}：没有结算就不失效"
            );
        }
    }
}
