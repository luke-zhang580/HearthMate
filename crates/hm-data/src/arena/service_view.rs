//! 竞技场服务的轮次/三选一缓存。只缓存已取得的输入，评分时不持状态锁。
use super::{lock, ArenaMatchRow, ArenaService};
use crate::arena::store::ArenaOfferSignature;
use crate::arena::view::{
    arena_season_row_of, arena_season_vm, attach_arena_high_win_ranks, ArenaOfferInput,
    ArenaViewBuilder,
};
use crate::arena::{draft_view, live, runs, season};
use hm_contract::ipc::ArenaRunRow;
use hm_contract::types::ArenaRun;
use std::sync::{atomic::Ordering, Arc};

#[derive(Debug)]
pub struct ArenaRunsView {
    /// 全部轮次行（时间正序，未按赛季过滤）。每行一个 `Arc`：重建时没变的轮直接复用上一次的行
    pub rows: Vec<Arc<ArenaRunRow>>,
    /// 赛季摘要
    pub season: crate::arena::season::ArenaSeasonRecap,
    /// `hs.arenaSeason`（类型化，每帧直接克隆这份小对象）
    pub season_vm: hm_contract::types::ArenaSeasonVM,
    /// `hs.arenaRedraft`：进行中轮次处于重抽时的整副排序；与轮次行同一次构建
    pub redraft: Option<hm_contract::types::ArenaRedraftVM>,
}

impl ArenaRunsView {
    pub fn payload(&self) -> Vec<ArenaRunRow> {
        let refs: Vec<&ArenaRunRow> = self.rows.iter().map(|r| &**r).collect();
        let visible =
            season::arena_runs_in_season(&refs, self.season.start_ts, &|r: &&ArenaRunRow| {
                r.start_ts
            });
        let mut rows: Vec<ArenaRunRow> = runs::arena_runs_newest_first(&visible)
            .into_iter()
            .cloned()
            .collect();
        attach_arena_high_win_ranks(&mut rows);
        rows
    }
}

#[derive(Debug, Default)]
pub(super) struct ArenaCache {
    runs: Option<(String, Arc<ArenaRunsView>)>,
    rows: Option<Arc<ArenaRowCache>>,
    builds: u64,
    scored: u64,
    offer: Option<(String, Option<hm_contract::types::ArenaOfferVM>)>,
    offer_builds: u64,
    drafted: Option<(u64, Arc<Vec<hm_contract::arena_draft::ArenaDraftedCardVM>>)>,
}

/// 命中只克隆 Arc；未命中才让宿主取战绩投影，避免每帧复制活动集。
#[derive(Debug)]
pub enum ArenaRunsRequest {
    Cached(Arc<ArenaRunsView>),
    Build(ArenaRunsBuild),
}
#[derive(Debug)]
pub struct ArenaRunsBuild {
    key: String,
    row_token: String,
    season_start: i64,
    runs: Vec<ArenaRun>,
    previous: Option<Arc<ArenaRowCache>>,
}

impl ArenaService {
    pub fn drafted_cards(
        &self,
        offer: Option<&hm_contract::types::ArenaOfferVM>,
        selected_mode: Option<hm_contract::types::ArenaMode>,
        cards: &crate::cards::CardsDb,
        cards_revision: u64,
        rules: Option<&hm_core::rules::RuleSet>,
        ready_stats: Option<(&str, &ArenaViewBuilder<'_>)>,
    ) -> Arc<Vec<hm_contract::arena_draft::ArenaDraftedCardVM>> {
        use std::hash::{Hash as _, Hasher as _};

        let run = self.current();
        let Some(run) = live::arena_active_draft_run(run.as_ref()) else {
            return Arc::default();
        };
        let effective_mode = selected_mode
            .or_else(|| lock(&self.state).store.select_live_offer_mode(None))
            .or_else(|| {
                offer.and_then(|o| o.stats_mode).map(|m| match m {
                    hm_contract::types::ArenaStatsMode::Underground => {
                        hm_contract::types::ArenaMode::Underground
                    }
                    hm_contract::types::ArenaStatsMode::Normal => {
                        hm_contract::types::ArenaMode::Normal
                    }
                })
            });
        let options: Vec<_> = offer
            .into_iter()
            .flat_map(|offer| &offer.cards)
            .map(|card| card.card_id.as_str())
            .collect::<indexmap::IndexSet<_>>()
            .into_iter()
            .collect();
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        hash_serialized(&mut hasher, run);
        options.hash(&mut hasher);
        effective_mode
            .map(|m| matches!(m, hm_contract::types::ArenaMode::Underground))
            .hash(&mut hasher);
        cards_revision.hash(&mut hasher);
        rules.map(std::ptr::from_ref).hash(&mut hasher);
        ready_stats.map(|(revision, _)| revision).hash(&mut hasher);
        let key = hasher.finish();
        if let Some((_, rows)) = lock(&self.cache)
            .drafted
            .as_ref()
            .filter(|(k, _)| *k == key)
        {
            return Arc::clone(rows);
        }
        let mut rows = draft_view::drafted_cards(run, &options, cards, rules);
        if let Some((_, builder)) = ready_stats {
            builder.attach_ready_deck_stats(run, effective_mode, &mut rows);
        }
        let rows = Arc::new(rows);
        lock(&self.cache).drafted = Some((key, Arc::clone(&rows)));
        rows
    }

    pub fn begin_runs_view(
        &self,
        cards_revision: u64,
        matches_revision: u64,
        cloud_token: &str,
        patch_start: Option<i64>,
        now: i64,
    ) -> ArenaRunsRequest {
        let season_start =
            season::arena_season_start_ts(season::arena_season_clock(now), patch_start);
        let row_token = format!("{cards_revision}|{cloud_token}");
        let key = format!(
            "{}|{}:{matches_revision}|{row_token}|{season_start}",
            self.revision(),
            self.matches_revision.load(Ordering::Acquire)
        );
        let previous = {
            let cache = lock(&self.cache);
            if let Some((cached, view)) = &cache.runs {
                if cached == &key {
                    return ArenaRunsRequest::Cached(Arc::clone(view));
                }
            }
            cache.rows.clone()
        };
        let runs = runs::sort_arena_runs_chronologically(lock(&self.state).store.list());
        ArenaRunsRequest::Build(ArenaRunsBuild {
            key,
            row_token,
            season_start,
            runs,
            previous,
        })
    }

    pub fn finish_runs_view(
        &self,
        work: ArenaRunsBuild,
        matches: &[ArenaMatchRow],
        builder: &ArenaViewBuilder<'_>,
    ) -> Arc<ArenaRunsView> {
        let built_rows = build_rows(
            &work.runs,
            matches,
            builder,
            &work.row_token,
            work.previous.as_deref(),
        );
        let season_rows: Vec<_> = built_rows
            .rows
            .iter()
            .map(|r| arena_season_row_of(r))
            .collect();
        let season = season::arena_season_recap(&season_rows, work.season_start);
        let ArenaRowsBuilt {
            rows,
            redraft,
            cache: rows_cache,
            scored,
        } = built_rows;
        let built = Arc::new(ArenaRunsView {
            season_vm: arena_season_vm(&season),
            season,
            rows,
            redraft,
        });
        let mut cache = lock(&self.cache);
        if let Some((cached, view)) = &cache.runs {
            if cached == &work.key {
                return Arc::clone(view);
            }
        }
        cache.runs = Some((work.key, Arc::clone(&built)));
        cache.rows = Some(Arc::new(rows_cache));
        cache.builds += 1;
        cache.scored += scored as u64;
        built
    }

    pub fn build_offer(
        &self,
        input: &ArenaOfferInput,
        cards_revision: u64,
        cloud_token: &str,
        builder: &ArenaViewBuilder<'_>,
    ) -> Option<hm_contract::types::ArenaOfferVM> {
        use std::hash::Hasher as _;
        let choices = input.choices.as_deref().unwrap_or_default();
        let signature =
            ArenaOfferSignature::new(choices, input.packages.as_deref().unwrap_or_default());
        let has_memory_draft =
            !choices.is_empty() || input.package_popup.as_ref().is_some_and(|p| !p.is_empty());
        let (live, draft_mode, run, offer_epoch, selected_mode) = {
            let mut state = lock(&self.state);
            let selected_mode = state.store.select_live_offer_mode(input.selected_mode);
            if state.store.is_stale_offer(&signature) {
                return crate::arena_pick_score::resolve_arena_live_offer(
                    None,
                    state.store.live_offer(),
                    false,
                    input.scene.as_deref(),
                    state.store.draft_mode(),
                );
            }
            (
                state.store.live_offer().cloned(),
                state.store.draft_mode().map(str::to_owned),
                state.store.current().cloned(),
                state.store.live_offer_epoch(),
                selected_mode,
            )
        };
        if !has_memory_draft && live.is_none() {
            return None;
        }
        let inherited_input = selected_mode
            .filter(|mode| input.selected_mode != Some(*mode))
            .map(|mode| ArenaOfferInput {
                selected_mode: Some(mode),
                ..input.clone()
            });
        let input = inherited_input.as_ref().unwrap_or(input);
        let mut hash = std::collections::hash_map::DefaultHasher::new();
        hash_serialized(
            &mut hash,
            &(
                &input.choices,
                &input.packages,
                &input.package_popup,
                input.selected_mode,
            ),
        );
        hash_serialized(&mut hash, &run);
        let key = format!("{:016x}|{cards_revision}|{cloud_token}", hash.finish());
        let cached = lock(&self.cache)
            .offer
            .as_ref()
            .filter(|(k, _)| *k == key)
            .map(|(_, v)| v.clone());
        let computed = match cached {
            Some(hit) => hit,
            None => {
                let built = builder.score_offer(input, run.as_ref());
                let mut cache = lock(&self.cache);
                cache.offer = Some((key, built.clone()));
                cache.offer_builds += 1;
                built
            }
        };
        let offer = crate::arena_pick_score::resolve_arena_live_offer(
            computed.as_ref(),
            live.as_ref(),
            has_memory_draft,
            input.scene.as_deref(),
            draft_mode.as_deref(),
        );
        let mut state = lock(&self.state);
        // A pick or phase change can arrive while the score is being calculated.
        if state.store.live_offer_epoch() != offer_epoch {
            return None;
        }
        state.store.set_live_offer(signature, offer.clone());
        offer
    }

    /// 既有集成性能断言共享服务计数（轮次视图重建、逐轮评分、三选一评分）；不暴露可变缓存。
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn cache_counts(&self) -> (u64, u64, u64) {
        let c = lock(&self.cache);
        (c.builds, c.scored, c.offer_builds)
    }
}

/// 一轮算好的行（逐轮缓存的一格）。
#[derive(Debug, Clone)]
struct ArenaRowEntry {
    /// [`arena_run_content_hash`]：本轮内容 + 归属战绩的 W-L / 模式
    hash: u64,
    row: Arc<ArenaRunRow>,
    /// 进行中且重抽时的整副排序（与该行同一份统计表口径）
    redraft: Option<hm_contract::types::ArenaRedraftVM>,
}

/// 逐轮评分的增量缓存：随轮次视图一起发布，下一次未命中时按轮复用。
#[derive(Debug, Default)]
struct ArenaRowCache {
    /// 卡库 + 云表指纹：变了整份作废（打分输入变了，每轮都要重算）
    token: String,
    /// 轮次 id → 那一轮的行
    rows: std::collections::HashMap<String, ArenaRowEntry>,
    /// 开局码 → 牌表指纹（只留本次构建用到的码，有界）
    fingerprints: std::collections::HashMap<String, Option<String>>,
}

/// [`build_rows`] 的产物。
#[derive(Debug)]
struct ArenaRowsBuilt {
    /// 全部轮次行（时间正序）
    rows: Vec<Arc<ArenaRunRow>>,
    redraft: Option<hm_contract::types::ArenaRedraftVM>,
    /// 下一次构建要复用的缓存
    cache: ArenaRowCache,
    /// 本次真正重算的轮数
    scored: usize,
}

impl ArenaRowsBuilt {
    fn empty(token: &str) -> Self {
        Self {
            rows: Vec::new(),
            redraft: None,
            cache: ArenaRowCache {
                token: token.to_string(),
                ..ArenaRowCache::default()
            },
            scored: 0,
        }
    }
}

/// 把 serde 序列化的字节直接喂进哈希器（不落中间串）。
struct HashWriter<'a>(&'a mut std::collections::hash_map::DefaultHasher);

impl std::io::Write for HashWriter<'_> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        std::hash::Hasher::write(&mut *self.0, buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// 按 JSON 序列化内容喂哈希（写入端不会报错；类型都是可序列化的数据，失败也只是少喂几个字节）。
fn hash_serialized<T: serde::Serialize + ?Sized>(
    hasher: &mut std::collections::hash_map::DefaultHasher,
    value: &T,
) {
    let _ = serde_json::to_writer(HashWriter(hasher), value);
}

/// 一轮的内容指纹：`ArenaRun` 全部字段 + 归属到它的竞技场局 W-L / 判定模式。
/// 行只由这些 + 卡库 / 云表决定，后两者由缓存的 `token` 管。
fn arena_run_content_hash(
    run: &hm_contract::types::ArenaRun,
    record: &crate::arena::runs::ArenaRunRecord,
) -> u64 {
    use std::hash::{Hash as _, Hasher as _};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    hash_serialized(&mut h, run);
    record.wins.hash(&mut h);
    record.losses.hash(&mut h);
    let mode: u8 = match record.observed_mode {
        None => 0,
        Some(hm_contract::types::ArenaMode::Normal) => 1,
        Some(hm_contract::types::ArenaMode::Underground) => 2,
    };
    mode.hash(&mut h);
    h.finish()
}

pub(super) fn run_records(
    runs: &[ArenaRun],
    rows: &[ArenaMatchRow],
    prev_fingerprints: Option<&std::collections::HashMap<String, Option<String>>>,
) -> (
    Vec<runs::ArenaRunRecord>,
    std::collections::HashMap<String, Option<String>>,
) {
    use crate::arena::runs as runs_mod;
    let refs: Vec<runs_mod::ArenaMatchRef<'_>> = rows.iter().map(ArenaMatchRow::as_ref).collect();
    // 开局码指纹优先归轮，时间窗只兜底。同一串码在轮次表与战绩里反复出现：
    // 本次构建内按码记忆化，并沿用上一次构建算过的
    let fp_memo: std::cell::RefCell<std::collections::HashMap<String, Option<String>>> =
        std::cell::RefCell::default();
    let fingerprint_of = |code: &str| -> Option<String> {
        if let Some(hit) = fp_memo.borrow().get(code) {
            return hit.clone();
        }
        let fp = match prev_fingerprints.and_then(|p| p.get(code)) {
            Some(hit) => hit.clone(),
            None => hm_core::deckstring::deck_list_fingerprint(Some(code)),
        };
        fp_memo.borrow_mut().insert(code.to_string(), fp.clone());
        fp
    };
    let records: Vec<crate::arena::runs::ArenaRunRecord> =
        runs_mod::group_arena_matches_by_run(runs, &refs, Some(&fingerprint_of))
            .iter()
            .zip(runs)
            .map(|(window, run)| runs_mod::arena_run_record_from_matches(run.mode, window))
            .collect();
    (records, fp_memo.into_inner())
}
fn build_rows(
    runs: &[ArenaRun],
    matches: &[ArenaMatchRow],
    builder: &ArenaViewBuilder<'_>,
    token: &str,
    prev: Option<&ArenaRowCache>,
) -> ArenaRowsBuilt {
    use crate::arena::runs as runs_mod;
    let prev = prev.filter(|p| p.token == token);
    if runs.is_empty() {
        return ArenaRowsBuilt::empty(token);
    }
    let (computed, fingerprints) = run_records(runs, matches, prev.map(|p| &p.fingerprints));
    // 逐轮指纹：命中上一次的直接复用，没命中的记下来一次性重算
    let mut slots: Vec<Option<ArenaRowEntry>> = Vec::with_capacity(runs.len());
    let mut misses: Vec<(usize, u64, runs_mod::ArenaRunRecord)> = Vec::new();
    for (i, (run, computed)) in runs.iter().zip(computed).enumerate() {
        // 活动集滚动归档后现算会变少甚至 0-0，与固化快照取局数多的一份
        let record = runs_mod::arena_run_record_with_tally(run.mode, computed, run.tally.as_ref());
        let hash = arena_run_content_hash(run, &record);
        match prev
            .and_then(|p| p.rows.get(&run.id))
            .filter(|e| e.hash == hash)
        {
            Some(hit) => slots.push(Some(hit.clone())),
            None => {
                slots.push(None);
                misses.push((i, hash, record));
            }
        }
    }
    let scored = misses.len();
    if !misses.is_empty() {
        for (i, hash, record) in misses {
            let (row, redraft) = builder.run_row(&runs[i], &record);
            slots[i] = Some(ArenaRowEntry {
                hash,
                row: Arc::new(row),
                redraft,
            });
        }
    }
    let mut out = Vec::with_capacity(runs.len());
    let mut redraft: Option<hm_contract::types::ArenaRedraftVM> = None;
    let mut entries: std::collections::HashMap<String, ArenaRowEntry> =
        std::collections::HashMap::with_capacity(runs.len());
    for (run, slot) in runs.iter().zip(slots) {
        let Some(entry) = slot else { continue };
        if entry.redraft.is_some() {
            redraft.clone_from(&entry.redraft);
        }
        out.push(Arc::clone(&entry.row));
        entries.insert(run.id.clone(), entry);
    }
    ArenaRowsBuilt {
        rows: out,
        redraft,
        cache: ArenaRowCache {
            token: token.to_string(),
            rows: entries,
            fingerprints,
        },
        scored,
    }
}
