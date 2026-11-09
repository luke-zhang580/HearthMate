//! 汇总：战绩汇总与回包的计算和记忆化、卡组列表指纹。

use super::*;

/// 摘要缓存的范围 + 筛选键（`summary_cache` 与 `summary_reply_cache` 共用）。范围必须进键，否则「含归档」与
/// 「只看活动集」会互相串味；筛选按 [`MatchFilter::cache_key`]（筛选项填空串与不填同键）。
pub(super) fn summary_cache_key(filter: Option<&MatchFilter>, include_archived: bool) -> String {
    format!(
        "{}|{}",
        if include_archived { "all" } else { "active" },
        filter.map(MatchFilter::cache_key).unwrap_or_default()
    )
}

impl MatchStore {
    /// 汇总统计。
    ///
    /// 顶层胜负（`w` / `l` / `tied` / `total`）、`months`、`byCoin`、`byDuration`、
    /// `byClass` / `vsClass` 与 `streak` 只统计**非战棋**局；战棋局只进 `bg` / `bgDuo`。
    /// 筛选范围内的全部局数 = `total + bg.games + bgDuo.games`（`firstTs` / `lastTs` 仍覆盖全部）。
    ///
    /// `byClass` / `vsClass` / `months` / `byDeck` 均只统计筛选后的记录（同一口径）；
    /// `facets` 刻意为**全集**（筛选下拉需要列出所有出现过的模式 / 职业，与聚合口径无关）。
    pub fn summary(
        &mut self,
        filter: Option<&MatchFilter>,
        include_archived: bool,
    ) -> MatchSummary {
        self.cached_summary(filter, include_archived, None)
    }

    /// [`MatchStore::summary`] 的本体（按 [`summary_cache_key`] 记忆化）。`slots` 是调用方已取好的范围
    /// （[`MatchStore::summary_reply`] 未命中时与逐局序列共用一次 [`MatchStore::scope`]）；`None` 时未命中才现取。
    pub(super) fn cached_summary(
        &mut self,
        filter: Option<&MatchFilter>,
        include_archived: bool,
        slots: Option<&[Slot]>,
    ) -> MatchSummary {
        let cache_key = summary_cache_key(filter, include_archived);
        if let Some(cached) = self.summary_cache.get(&cache_key) {
            return cached.clone();
        }
        let out = match slots {
            Some(slots) => self.compute_summary(slots, filter, include_archived),
            None => {
                let slots = self.scope(include_archived);
                self.compute_summary(&slots, filter, include_archived)
            }
        };
        if self.summary_cache.len() >= SUMMARY_CACHE_MAX {
            self.summary_cache.shift_remove_index(0);
        }
        self.summary_cache.insert(cache_key, out.clone());
        out
    }

    /// `get-match-summary` 的回包以摘要为唯一口径：[`MatchStore::summary`] 本体 + 宿主
    /// 派生的展示投影（[`super::super::view::attach_summary_views`]：分享图数字、段位折线、MMR 曲线、月度趋势、
    /// 筛选下拉选项、只有战棋局时的战棋四格）。
    ///
    /// 本体照旧按筛选键缓存（金标只比本体）；逐局序列按同一个范围、同一个筛选（含「结果」筛选；主播模式下
    /// 也按对手名筛，与摘要本体同口径）派生。
    /// 范围是全量（「含归档」时连归档），不再只看渲染层已加载的页。
    ///
    /// 整份回包按「数据代次 + 范围 + 筛选」缓存（`summary_reply_cache`），与摘要本体缓存同时作废
    /// （`bump_revision`：落库 / 改笔记 / 补写 / 回填 / 清除）。翻页、切回同一筛选、重进战绩页
    /// 不再在 matches 锁内重扫全范围；只有每局落库后的第一次取要现算（与摘要本体同一时机）。
    pub fn summary_reply(
        &mut self,
        filter: Option<&MatchFilter>,
        include_archived: bool,
    ) -> MatchSummary {
        let cache_key = format!(
            "{}|{}",
            self.revision,
            summary_cache_key(filter, include_archived)
        );
        if let Some(cached) = self.summary_reply_cache.get(&cache_key) {
            return cached.clone();
        }
        let out = self.compute_summary_reply(filter, include_archived);
        if self.summary_reply_cache.len() >= SUMMARY_REPLY_CACHE_MAX {
            self.summary_reply_cache.shift_remove_index(0);
        }
        self.summary_reply_cache.insert(cache_key, out.clone());
        out
    }

    /// 不经回包缓存派生一份 [`MatchStore::summary_reply`]（摘要本体仍走自己的缓存）。
    pub(super) fn compute_summary_reply(
        &mut self,
        filter: Option<&MatchFilter>,
        include_archived: bool,
    ) -> MatchSummary {
        self.summary_reply_builds += 1;
        let tz = self.tz;
        // 只取一次范围：摘要本体未命中时与逐局序列共用（「含归档」的 scope 要为活动集逐条算去重键，
        // 无 sourceKey 的旧记录每条一次 JSON + SHA-256）
        let slots = self.scope(include_archived);
        let mut out = self.cached_summary(filter, include_archived, Some(slots.as_slice()));
        let filtered: Vec<&MatchRecord> = slots
            .iter()
            .map(|slot| self.slot_record(*slot))
            .filter(|record| matches_filter(record, filter, tz))
            .collect();
        super::super::view::attach_summary_views(&mut out, &filtered, filter);
        out
    }

    /// 卡组码 → 牌表指纹，带记忆化。
    pub(super) fn deck_list_fingerprint_memo(&mut self, code: &str) -> Option<String> {
        if let Some(cached) = self.fingerprint_cache.get(code) {
            return cached.clone();
        }
        let fp = self.fingerprint.fingerprint(code);
        if self.fingerprint_cache.len() >= FINGERPRINT_CACHE_MAX {
            self.fingerprint_cache.shift_remove_index(0);
        }
        self.fingerprint_cache.insert(code.to_string(), fp.clone());
        fp
    }

    /// `slots`：[`MatchStore::scope`] 取好的范围（按下标取范围、按引用汇总，旧实现先深拷贝整个范围）。
    pub(super) fn compute_summary(
        &mut self,
        slots: &[Slot],
        filter: Option<&MatchFilter>,
        include_archived: bool,
    ) -> MatchSummary {
        let tz = self.tz;
        // 卡组码 → 指纹先算好（记忆化要可变借用 self，汇总阶段只读借用）；留牌统计按牌表归组。
        let mut codes: indexmap::IndexSet<String> = indexmap::IndexSet::new();
        for slot in slots {
            if let Some(code) = self
                .slot_record(*slot)
                .deck_code
                .as_deref()
                .filter(|c| !c.is_empty())
            {
                if !codes.contains(code) {
                    codes.insert(code.to_string());
                }
            }
        }
        let mut fingerprints: IndexMap<String, String> = IndexMap::new();
        for code in codes {
            let fp = self
                .deck_list_fingerprint_memo(&code)
                .unwrap_or_else(|| code.clone());
            fingerprints.insert(code, fp);
        }
        let scope: Vec<&MatchRecord> = slots.iter().map(|s| self.slot_record(*s)).collect();
        let mut out = MatchSummary {
            w: 0,
            l: 0,
            tied: 0,
            total: 0,
            by_class: IndexMap::new(),
            vs_class: IndexMap::new(),
            months: IndexMap::new(),
            by_coin: IndexMap::new(),
            by_duration: IndexMap::new(),
            facets: MatchSummaryFacets::default(),
            first_ts: None,
            last_ts: None,
            streak: None,
            bg: MatchSummaryBg {
                games: 0,
                place_n: 0,
                place_sum: 0,
                top4: 0,
                top1: 0,
                // 名次墙（索引 0..7 = 第 1..8 名）与其余 bg 字段同口径
                places: vec![0; 8],
                heroes: IndexMap::new(),
                top2: None,
            },
            bg_duo: None,
            scope: if include_archived {
                MatchSummaryScope::All
            } else {
                MatchSummaryScope::Active
            },
            mulligan: None,
            // 分享图数字、逐局序列与图表数值由 `summary_reply`（`get-match-summary` 命令）
            // 从本摘要派生后附上（`super::view::attach_summary_views`），摘要本体不带（金标同口径）
            share_card: None,
            rank_series: None,
            bg_rating_series: None,
            month_trend: None,
            filter_options: None,
            bg_only_metrics: None,
            // 四宫格行与战棋统计卡同上，只附在回包上（`super::panels`）。
            bar_rows: None,
            bg_stats: None,
        };
        // 留牌统计与其余汇总同一遍筛选
        let mut mulligan_scope: Vec<&MatchRecord> = Vec::new();
        let mut game_types: Vec<String> = Vec::new();
        let mut my_classes: Vec<String> = Vec::new();
        let mut format_types: Vec<String> = Vec::new();
        let mut month_keys: Vec<String> = Vec::new();
        let mut opp_classes: Vec<String> = Vec::new();
        let push_unique = |bag: &mut Vec<String>, value: &str| {
            if !bag.iter().any(|v| v == value) {
                bag.push(value.to_string());
            }
        };
        for record in scope.iter().copied() {
            if let Some(v) = record.game_type.as_deref().filter(|s| !s.is_empty()) {
                push_unique(&mut game_types, v);
            }
            if let Some(v) = record.my_class.as_deref().filter(|s| !s.is_empty()) {
                push_unique(&mut my_classes, v);
            }
            if let Some(v) = record.opp_class.as_deref().filter(|s| !s.is_empty()) {
                push_unique(&mut opp_classes, v);
            }
            if let Some(v) = record
                .format_type
                .as_deref()
                .filter(|s| !s.is_empty() && *s != "FT_UNKNOWN")
            {
                push_unique(&mut format_types, v);
            }
            push_unique(&mut month_keys, &match_month_key(record.ts, tz));
            if !matches_filter(record, filter, tz) {
                continue;
            }
            if record.mulligan.is_some() {
                mulligan_scope.push(record);
            }
            // 日期范围照常覆盖全部筛选后的记录：分享图的战棋块与胜负块同一时间段
            out.first_ts = Some(out.first_ts.map_or(record.ts, |v| v.min(record.ts)));
            out.last_ts = Some(out.last_ts.map_or(record.ts, |v| v.max(record.ts)));
            // 战棋局没有我方 / 对手职业，`result` 又是「前四记 WON」——旧实现把它们一律记进
            // `_`（界面叫「未知」），分职业 / 对阵职业各多一行「未知 2-1」，按时长也混进前四率；
            // 总胜负 / 场次 / 月份 / 连胜同样把「前四」当胜。用户拍板：战棋从总胜负里拆出来——
            // 总胜负、场次、月份、先后手、按时长、分职业 / 对阵职业、连胜只统计非战棋局；
            // 战棋另有 `bg` / `bgDuo` 两个桶（场均名次 / 前四率，Duo 前二）。持久化的 `result` 不变。
            let battlegrounds = is_battlegrounds_type(record.game_type.as_deref());
            if !battlegrounds {
                add_summary_result_top(&mut out, &record.result);
                let mine = record
                    .my_class
                    .as_deref()
                    .filter(|s| !s.is_empty())
                    .unwrap_or("_");
                let opp = record
                    .opp_class
                    .as_deref()
                    .filter(|s| !s.is_empty())
                    .unwrap_or("_");
                add_summary_result(
                    out.by_class.entry(mine.to_string()).or_default(),
                    &record.result,
                );
                add_summary_result(
                    out.vs_class.entry(opp.to_string()).or_default(),
                    &record.result,
                );
                let month = match_month_key(record.ts, tz);
                add_summary_result(out.months.entry(month).or_default(), &record.result);
                if let Some(coin) = record.coin_play {
                    let key = match coin {
                        hm_contract::types::CoinPlay::Coin => "coin",
                        hm_contract::types::CoinPlay::Play => "play",
                    };
                    add_summary_result(
                        out.by_coin.entry(key.to_string()).or_default(),
                        &record.result,
                    );
                }
                add_summary_result(
                    out.by_duration
                        .entry(match_duration_bucket(record.duration_sec).to_string())
                        .or_default(),
                    &record.result,
                );
                continue;
            }
            // Duo（4 队、名次 1–4）与单人分桶，前四率 / 场均名次不再混算
            let duo = hm_contract::game_type::is_battlegrounds_duo(record.game_type.as_deref());
            let slots: i64 = if duo { 4 } else { 8 };
            let bucket = if duo {
                out.bg_duo.get_or_insert_with(|| MatchSummaryBg {
                    games: 0,
                    place_n: 0,
                    place_sum: 0,
                    top4: 0,
                    top1: 0,
                    places: vec![0; 4],
                    heroes: IndexMap::new(),
                    top2: Some(0),
                })
            } else {
                &mut out.bg
            };
            bucket.games += 1;
            if let Some(place) = record.bg_place {
                bucket.place_n += 1;
                bucket.place_sum += place;
                if place <= 4 {
                    bucket.top4 += 1;
                }
                if place <= 2 {
                    if let Some(top2) = bucket.top2.as_mut() {
                        *top2 += 1;
                    }
                }
                if place == 1 {
                    bucket.top1 += 1;
                }
                // 越界名次（脏数据）只进 placeN/placeSum，不污染名次墙
                if (1..=slots).contains(&place) {
                    bucket.places[(place - 1) as usize] += 1;
                }
            }
            if let Some(hero_id) = record.bg_hero_card_id.as_deref().filter(|s| !s.is_empty()) {
                // 战绩存原 id（含皮肤），按英雄聚合时归一到基础英雄，同一英雄不因皮肤拆桶
                let hero_id = hm_core::bg::hero_picks::bg_hero_base_id(hero_id);
                let bucket = match out.bg_duo.as_mut() {
                    Some(duo_bucket) if duo => duo_bucket,
                    _ => &mut out.bg,
                };
                let hero = bucket.heroes.entry(hero_id.to_string()).or_insert_with(|| {
                    MatchSummaryBgHero {
                        name: record
                            .bg_hero_name
                            .clone()
                            .filter(|s| !s.is_empty())
                            .unwrap_or_else(|| hero_id.to_string()),
                        games: 0,
                        place_n: 0,
                        place_sum: 0,
                        top4: 0,
                        top1: 0,
                        // Duo 英雄表按前二判胜
                        top2: duo.then_some(0),
                    }
                });
                hero.games += 1;
                if let Some(place) = record.bg_place {
                    hero.place_n += 1;
                    hero.place_sum += place;
                    if place <= 4 {
                        hero.top4 += 1;
                    }
                    if place <= 2 {
                        if let Some(top2) = hero.top2.as_mut() {
                            *top2 += 1;
                        }
                    }
                    if place == 1 {
                        hero.top1 += 1;
                    }
                }
            }
        }
        out.mulligan = super::super::insights::mulligan_summary(mulligan_scope, |code| {
            fingerprints
                .get(code)
                .cloned()
                .unwrap_or_else(|| code.to_string())
        });
        game_types.sort();
        my_classes.sort();
        format_types.sort();
        month_keys.sort();
        opp_classes.sort();
        out.facets = MatchSummaryFacets {
            game_types,
            my_classes,
            format_types,
            months: month_keys,
            opp_classes,
        };
        // 结果筛选只影响列表 / 汇总，不能删除中间败局后伪造连续胜负。
        // 连胜 / 连败与总胜负同口径，只数非战棋局（战棋「前四」不算胜，也不打断构筑连胜）
        let streak_filter = filter.map(MatchFilter::without_result);
        let mut newest: Vec<&MatchRecord> = scope
            .iter()
            .copied()
            .filter(|r| !is_battlegrounds_type(r.game_type.as_deref()))
            .filter(|r| matches_filter(r, streak_filter.as_ref(), tz))
            .collect();
        newest.sort_by_key(|r| std::cmp::Reverse(r.ts));
        let results: Vec<&str> = newest.iter().map(|r| r.result.as_str()).collect();
        out.streak = streak_of_newest_first(&results);
        out
    }
}

/// `MatchSummary` 自身也是一个胜负桶。
pub(super) fn add_summary_result_top(out: &mut MatchSummary, result: &str) {
    out.total += 1;
    match result {
        "WON" => out.w += 1,
        "LOST" => out.l += 1,
        "TIED" => out.tied += 1,
        _ => {}
    }
}
