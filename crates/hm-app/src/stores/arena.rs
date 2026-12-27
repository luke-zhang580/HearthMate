//! 竞技场：引擎侧入口、轮次视图与三选一评分、套牌包学习、职业分表按需拉取。

use super::*;

impl Stores {
    /// 宿主只适配日志钟/卡库快照；静默窗与轮次状态由竞技场服务管理。
    pub fn on_arena_event(&self, event: &CoreArenaEvent, catchup: bool) -> bool {
        self.arena.on_event(
            event,
            catchup,
            Clock::System.now_ms(),
            &self.cards_snapshot(),
        )
    }

    pub fn flush_arena_contains(&self) -> bool {
        self.arena.flush_contains(Clock::System.now_ms())
    }

    pub fn cancel_arena_contains(&self) {
        self.arena.cancel_contains();
    }

    pub fn end_arena_log_session(&self) {
        self.arena.end_log_session();
    }

    pub fn bind_arena_queue_deck(&self, deck_id: &str, code: &str) -> bool {
        let changed = self
            .arena
            .bind_queue_deck(deck_id, code, &self.cards_snapshot());
        if changed {
            self.arena.backfill_modes(&self.arena_match_rows());
        }
        changed
    }

    pub(crate) fn arena_deck_model(&self) -> &hm_core::rules::deck_model::DeckModelTables {
        self.arena.deck_model()
    }

    pub fn retry_pending_arena_decks(&self) -> bool {
        self.arena.cards_ready(self.cards_snapshot())
    }

    pub fn arena_deck_frame_stats(
        &self,
    ) -> Option<hm_data::arena::memory_deck::ArenaDeckFrameStats> {
        self.arena.frame_stats()
    }

    pub fn set_arena_package_members(
        &self,
        lookup: Option<Arc<dyn hm_data::arena::store::PackageMembers>>,
    ) {
        self.arena.set_package_members(lookup);
    }

    pub fn schedule_constructed_refresh(&self, input: ConstructedInput, now_ms: i64) -> bool {
        self.cloud.schedule_constructed(input, now_ms)
    }

    pub fn constructed_refresh_due(&self, now_ms: i64) -> bool {
        self.cloud.take_constructed_due(now_ms)
    }

    #[cfg(test)]
    pub(crate) fn claim_arena_class_fetch(&self, class_ctx: &str) -> Option<ArenaClassFetch> {
        self.cloud
            .claim_arena_class_fetch(class_ctx, Clock::System.now_ms())
    }

    #[cfg(test)]
    pub(super) fn claim_arena_class_fetch_at(
        &self,
        class_ctx: &str,
        now: i64,
    ) -> Option<ArenaClassFetch> {
        self.cloud.claim_arena_class_fetch(class_ctx, now)
    }

    #[cfg(test)]
    pub(super) fn finish_arena_class_fetch(
        &self,
        fetch: ArenaClassFetch,
        fetched: (Option<ArenaClassTable>, Option<ArenaClassTable>),
        now: i64,
    ) -> bool {
        self.cloud.finish_arena_class_fetch(fetch, fetched, now)
    }

    /// `get-arena-runs` 的完整载荷：轮次视图按赛季窗口筛选后倒序。
    ///
    /// 每行：`ArenaRun` 的全部字段 + `heroName` / `picks`（**每抓评分**）/ `wins` / `losses` /
    /// `score` / `statsMode` / `statsContext` / `refCards`（**参考榜**，只给进行中的轮次）。
    /// 与帧装配的 `hs.arenaSeason` / `hs.arenaRunsTotal` 共用同一份记忆化视图（`Stores::arena_runs_view_at`）。
    ///
    /// 载荷要交给渲染层，这里是唯一一处复制轮次行：先按引用筛赛季、排倒序，再只克隆可见的那些。
    #[must_use]
    pub fn arena_runs_payload(&self, cloud_enabled: bool) -> Vec<ArenaRunRow> {
        self.arena_runs_view(cloud_enabled).payload()
    }

    /// `hs.arenaRedraft`：进行中轮次处于重抽时的整副排序（测试用；帧装配同口径就地取）。
    #[cfg(test)]
    #[must_use]
    pub fn arena_redraft(&self, cloud_enabled: bool) -> Option<hm_contract::types::ArenaRedraftVM> {
        self.arena
            .is_redrafting()
            .then(|| self.arena_runs_view(cloud_enabled).redraft.clone())
            .flatten()
    }

    /// 本帧内存三选一 + 礼包子卡记进本机「传说 → 组卡」表。
    ///
    /// 偏移失准（`offsetsSuspect`）的帧不学：那时读到的候选可能是垃圾串拼出的合法形状。
    /// 同时记为本轮最近一次见到的传说组候选（[`hm_data::arena::store::ArenaStore::note_recent_packages`]）。
    /// 返回表是否有变化；表只在对局里给对手提示用，调用方**不必**为它广播。
    pub fn learn_arena_packages(&self, mem: &hm_contract::types::MemReaderVM) -> bool {
        self.arena.learn_packages(mem, self.arena_season_start())
    }

    /// 本机「传说 → 组卡」表的查表索引（每帧一次，`Arc` 克隆）。只含本赛季见到的组。
    #[must_use]
    pub fn arena_package_index(&self) -> Arc<hm_data::arena::packages::ArenaPackageIndex> {
        let index = self.arena.package_index();
        let season_start = self.arena_season_start();
        if index.all_seen_since(season_start) {
            index
        } else {
            Arc::new(index.since(season_start))
        }
    }

    /// 竞技场本赛季起点：云端补丁日，拿不到时回退 30 天（与竞技场页同口径）。
    pub(super) fn arena_season_start(&self) -> i64 {
        use hm_data::arena::season::{arena_season_clock, arena_season_start_ts};
        arena_season_start_ts(
            arena_season_clock(hm_data::clock::system_now_ms()),
            self.cloud_snapshot().state.arena_patch_start_ms,
        )
    }

    pub(super) fn arena_cloud_token(cloud: &CloudSnapshot, enabled: bool) -> (String, Option<i64>) {
        (
            format!("{enabled}|{}", cloud.arena_revision),
            cloud.state.arena_patch_start_ms,
        )
    }

    /// 命中不投影战绩；未命中只在各依赖锁内采数据，领域评分与缓存归 ArenaService。
    pub(crate) fn arena_runs_view(&self, cloud_enabled: bool) -> Arc<ArenaRunsView> {
        let (revision, cards) = self.cards_snapshot_with_revision();
        self.arena_runs_view_at(
            &self.cloud.snapshot(),
            &self.matches.snapshot(),
            revision,
            &cards,
            cloud_enabled,
        )
    }

    pub(crate) fn arena_runs_view_at(
        &self,
        cloud: &CloudSnapshot,
        matches: &MatchSnapshot,
        cards_revision: u64,
        cards: &CardsDb,
        cloud_enabled: bool,
    ) -> Arc<ArenaRunsView> {
        let (cloud_token, patch_start) = Self::arena_cloud_token(cloud, cloud_enabled);
        let work = match self.arena.begin_runs_view(
            cards_revision,
            matches.arena_revision,
            &cloud_token,
            patch_start,
            Clock::System.now_ms(),
        ) {
            ArenaRunsRequest::Cached(view) => return view,
            ArenaRunsRequest::Build(work) => work,
        };
        #[cfg(test)]
        if under_broadcast_lock() {
            self.arena_builds_locked.fetch_add(1, Ordering::Relaxed);
        }
        let rows = &matches.arena;
        self.arena.finish_runs_view(
            work,
            rows,
            &arena_view_builder(cards, &cloud.state, cloud_enabled),
        )
    }

    pub(super) fn arena_match_rows(&self) -> Arc<Vec<ArenaMatchRow>> {
        Arc::clone(&self.matches.snapshot().arena)
    }

    pub(super) fn settle_arena_run_tallies(&self) -> bool {
        let snapshot = self.arena.tally_snapshot();
        let rows = self.arena_match_rows();
        #[cfg(test)]
        tally_settle_probe::note();
        self.arena.settle_tallies(snapshot, &rows)
    }

    pub fn build_arena_offer(
        &self,
        input: &ArenaOfferInput,
        cloud_enabled: bool,
    ) -> Option<hm_contract::types::ArenaOfferVM> {
        let (revision, cards) = self.cards_snapshot_with_revision();
        self.build_arena_offer_at(
            &self.cloud.snapshot(),
            revision,
            &cards,
            input,
            cloud_enabled,
        )
    }

    pub(crate) fn build_arena_offer_at(
        &self,
        cloud: &CloudSnapshot,
        cards_revision: u64,
        cards: &CardsDb,
        input: &ArenaOfferInput,
        cloud_enabled: bool,
    ) -> Option<hm_contract::types::ArenaOfferVM> {
        let (cloud_token, _) = Self::arena_cloud_token(cloud, cloud_enabled);
        self.arena.build_offer(
            input,
            cards_revision,
            &cloud_token,
            &arena_view_builder(cards, &cloud.state, cloud_enabled),
        )
    }
}

/// [`Stores::arena_drafted_cards_at`] 的输入参数集合。
pub(crate) struct ArenaDraftedCardsInput<'a> {
    pub cloud: &'a CloudSnapshot,
    pub cards_revision: u64,
    pub cards: &'a CardsDb,
    pub offer: Option<&'a hm_contract::types::ArenaOfferVM>,
    pub selected_mode: Option<hm_contract::types::ArenaMode>,
    pub rules: Option<&'a hm_core::rules::RuleSet>,
    pub cloud_enabled: bool,
}

impl Stores {
    pub(crate) fn arena_drafted_cards_at(
        &self,
        input: &ArenaDraftedCardsInput<'_>,
    ) -> Arc<Vec<hm_contract::arena_draft::ArenaDraftedCardVM>> {
        let stats = input.cloud_enabled.then(|| {
            let (token, _) = Self::arena_cloud_token(input.cloud, input.cloud_enabled);
            let mut builder =
                arena_view_builder(input.cards, &input.cloud.state, input.cloud_enabled);
            let state = &input.cloud.state;
            if state.arena_class_normal_time.is_empty()
                || state.arena_class_normal_time != state.arena_class_time_slice
            {
                builder.classes_normal = None;
            }
            if state.arena_class_ug_time.is_empty()
                || state.arena_class_ug_time != state.arena_class_time_slice
            {
                builder.classes_underground = None;
            }
            (token, builder)
        });
        self.arena.drafted_cards(
            input.offer,
            input.selected_mode,
            input.cards,
            input.cards_revision,
            input.rules,
            stats
                .as_ref()
                .map(|(token, builder)| (token.as_str(), builder)),
        )
    }
}

impl Stores {
    #[cfg(test)]
    pub(crate) fn arena_runs_builds(&self) -> u64 {
        self.arena.cache_counts().0
    }

    #[cfg(test)]
    pub(crate) fn arena_rows_scored(&self) -> u64 {
        self.arena.cache_counts().1
    }

    #[cfg(test)]
    pub(crate) fn arena_runs_builds_locked(&self) -> u64 {
        self.arena_builds_locked.load(Ordering::Relaxed)
    }

    #[cfg(test)]
    pub(crate) fn arena_offer_builds(&self) -> u64 {
        self.arena.cache_counts().2
    }
}

pub(super) fn arena_view_builder<'a>(
    cards: &'a CardsDb,
    cloud: &'a CloudState,
    enabled: bool,
) -> ArenaViewBuilder<'a> {
    ArenaViewBuilder {
        cards,
        normal: arena_stat_bundle(cloud, enabled, false),
        underground: arena_stat_bundle(cloud, enabled, true),
        classes_normal: cloud.arena_class_normal.as_deref().filter(|_| enabled),
        classes_underground: cloud.arena_class_ug.as_deref().filter(|_| enabled),
    }
}

/// 借用一个模式下的全职业表与职业分表，避免整表深拷贝；云统计关着时两张都缺省。
pub(super) fn arena_stat_bundle(
    state: &CloudState,
    cloud_enabled: bool,
    underground: bool,
) -> hm_data::arena_pick_score::ArenaStatBundle<'_, ArenaCardCloudStat> {
    let (global, by_class) = if underground {
        (state.arena_ug_cards.as_deref(), &state.arena_by_class_ug)
    } else {
        (state.arena_cards.as_deref(), &state.arena_by_class_normal)
    };
    hm_data::arena_pick_score::ArenaStatBundle {
        global: global.filter(|_| cloud_enabled),
        by_class: cloud_enabled.then_some(by_class),
    }
}

/// 当前轮次的英雄职业。
#[must_use]
pub fn current_arena_hero_class(stores: &Stores) -> Option<String> {
    let hero = stores.arena.current().and_then(|r| r.hero_card_id)?;
    stores.with_cards(|db| {
        hm_data::arena_pick_score::arena_hero_card_class(Some(&hero), |id: &str| {
            db.get(id).and_then(|c| c.card_class.clone())
        })
    })
}

/// 当前轮次的「职业-英雄技能」复合统计键（如 `mage-hero_08bp`），选完英雄技能后供优先预取专属分表。
#[must_use]
pub fn current_arena_hero_power_context(stores: &Stores) -> Option<String> {
    let run = stores.arena.current()?;
    let power = run
        .hero_power_card_id
        .as_deref()
        .filter(|s| !s.is_empty())?;
    let cls = current_arena_hero_class(stores)?;
    stores.with_cards(|db| {
        hm_data::arena::view::normalized_arena_hero_power_context(db, Some(&cls), Some(power))
    })
}

impl hm_data::arena::store::PackageMembers for ChoicePackageMembers {
    fn members_of(&self, face_card_id: &str) -> Option<Vec<String>> {
        let idx = self.choices.iter().position(|c| c == face_card_id)?;
        self.packages.get(idx).cloned()
    }
}

/// 当拍的 `arenaChoices` / `arenaPackages` → 礼包映射。
///
/// **两者都恰好 3 项**才给映射，否则清空（`None`）——
/// 陈旧或残缺的候选不能把别的礼包子卡塞进 picks。
#[must_use]
pub fn arena_package_members(
    choices: Option<&[String]>,
    packages: Option<&[Vec<String>]>,
) -> Option<Arc<dyn hm_data::arena::store::PackageMembers>> {
    let (Some(choices), Some(packages)) = (choices, packages) else {
        return None;
    };
    if choices.len() != 3 || packages.len() != 3 {
        return None;
    }
    Some(Arc::new(ChoicePackageMembers {
        choices: choices.to_vec(),
        packages: packages.to_vec(),
    }))
}
