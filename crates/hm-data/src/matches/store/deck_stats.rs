//! 卡组统计：按卡组聚合的索引、批量查询与懒建。

use super::*;

impl DeckStatsAgg {
    pub(super) fn into_stats(self, list_key: String) -> DeckStats {
        let Self {
            bucket,
            by_opp,
            by_name_count,
        } = self;
        let by_opp_rows = Some(super::super::view::wl_bar_rows_by_total(&by_opp));
        let rate = match_rate_from_wl(bucket.w, bucket.l);
        DeckStats {
            scope: "active".to_string(),
            active_limit: MATCH_ACTIVE_RECORDS_MAX as i64,
            list_key,
            w: bucket.w,
            l: bucket.l,
            tied: bucket.tied,
            total: bucket.total,
            rate,
            by_opp,
            by_name_count,
            by_opp_rows,
            rate_tone: super::super::record::wr_tone(rate as f64),
        }
    }
}

/// 字符串 → 从 1 起的编号（0 留给「没有」）。
pub(super) fn intern_deck_key(
    map: &mut std::collections::HashMap<String, u32>,
    key: String,
) -> u32 {
    let next = u32::try_from(map.len() + 1).unwrap_or(u32::MAX);
    *map.entry(key).or_insert(next)
}

/// 结果串归一到四种（与 [`add_summary_result`] 的分支一一对应）。
pub(super) fn deck_result_tag(result: &str) -> &'static str {
    match result {
        "WON" => "WON",
        "LOST" => "LOST",
        "TIED" => "TIED",
        _ => "",
    }
}

impl DeckStatsIndex {
    pub(super) fn opp_id(&mut self, opp: &str) -> u32 {
        if let Some(id) = self.opp_ids.get(opp) {
            return *id;
        }
        let id = u32::try_from(self.opps.len()).unwrap_or(u32::MAX);
        self.opps.push(opp.to_string());
        self.opp_ids.insert(opp.to_string(), id);
        id
    }

    /// 一次扫描分发到整批查询；同牌表优先，同名命中只补一次，保留对手桶原始顺序。
    pub(super) fn query_many(&self, queries: &[(&str, &str)]) -> Vec<DeckStatsAgg> {
        let mut lists: std::collections::HashMap<u32, Vec<usize>> = Default::default();
        let mut names: std::collections::HashMap<u32, Vec<usize>> = Default::default();
        let mut query_lists = Vec::with_capacity(queries.len());
        let mut out: Vec<_> = queries.iter().map(|_| DeckStatsAgg::default()).collect();
        for (i, (list, name)) in queries.iter().enumerate() {
            let list = self.list_ids.get(*list).copied();
            query_lists.push(list);
            if let Some(list) = list {
                lists.entry(list).or_default().push(i);
            }
            if let Some(name) = self.name_ids.get(*name) {
                names.entry(*name).or_default().push(i);
            }
        }
        for row in &self.rows {
            let opp = self.opps.get(row.opp as usize).map_or("_", String::as_str);
            let mut add = |i: usize, by_name: bool| {
                let agg = &mut out[i];
                agg.by_name_count += i64::from(by_name);
                add_summary_result(&mut agg.bucket, row.result);
                add_summary_result(agg.by_opp.entry(opp.to_string()).or_default(), row.result);
            };
            for &i in lists.get(&row.list).into_iter().flatten() {
                add(i, false);
            }
            for &i in names.get(&row.name).into_iter().flatten() {
                if query_lists[i] != Some(row.list) {
                    add(i, true);
                }
            }
        }
        out
    }
}

impl MatchStore {
    /// 一套卡组的战绩。
    ///
    /// 给了 `deck_name` 就按「同名 ∪ 同牌表」聚合：只按牌表指纹匹配意味着换一张牌统计就归零，
    /// 而玩家心里那套牌是跨小改动连续的。名字为空（竞技场、未命名卡组）时退回纯牌表匹配。
    ///
    /// 战棋 / 佣兵记录一律不算（[`hm_contract::game_type::is_deckless_type`]）：旧版本在
    /// 「同一次启动先构筑后战棋」时把上一局的卡组码 / 卡组名照写进了这类记录，盘上格式不动，
    /// 读时排除——否则战棋前四（`WON`）会算进这副构筑卡组的胜负。
    pub fn deck_stats(&mut self, deck_code: &str, deck_name: Option<&str>) -> DeckStats {
        self.deck_stats_batch(&[(deck_code, deck_name)])
            .pop()
            .expect("单项批量查询有结果")
    }

    /// 整批卡组只扫一次活动集投影；结果按输入顺序返回，同一修订复用已有统计。
    pub fn deck_stats_batch(&mut self, queries: &[(&str, Option<&str>)]) -> Vec<DeckStats> {
        let normalized: Vec<_> = queries
            .iter()
            .map(|(code, name)| {
                let code = code.trim();
                let list = if code.is_empty() {
                    String::new()
                } else {
                    self.deck_list_fingerprint_memo(code)
                        .unwrap_or_else(|| code.to_string())
                };
                let name = name.unwrap_or("").trim().to_string();
                let key = format!("{list}|{name}|active|{MATCH_ACTIVE_RECORDS_MAX}");
                (list, name, key)
            })
            .collect();
        let mut results: Vec<_> = normalized
            .iter()
            .map(|(_, _, key)| self.deck_stats_cache.get(key).cloned())
            .collect();
        let missing: Vec<_> = results
            .iter()
            .enumerate()
            .filter_map(|(i, value)| value.is_none().then_some(i))
            .collect();
        if !missing.is_empty() {
            self.ensure_deck_stats_index();
            let pending: Vec<_> = missing
                .iter()
                .map(|&i| (normalized[i].0.as_str(), normalized[i].1.as_str()))
                .collect();
            let index = self.deck_stats_index.as_ref().expect("统计索引已建立");
            for (i, agg) in missing.into_iter().zip(index.query_many(&pending)) {
                let stats = agg.into_stats(normalized[i].0.clone());
                if self.deck_stats_cache.len() >= DECK_STATS_CACHE_MAX {
                    self.deck_stats_cache.shift_remove_index(0);
                }
                self.deck_stats_cache
                    .insert(normalized[i].2.clone(), stats.clone());
                results[i] = Some(stats);
            }
        }
        results
            .into_iter()
            .map(|value| value.expect("每条查询都有统计结果"))
            .collect()
    }

    /// 建 [`DeckStatsIndex`]（本修订内还没建过时）。
    pub(super) fn ensure_deck_stats_index(&mut self) {
        if self.deck_stats_index.is_some() {
            return;
        }
        // 先投影出要用的列：卡组码要进指纹记忆化（可变借用 self），遍历记录时不能同时借
        type Raw = (Option<String>, Option<String>, String, &'static str);
        let raw: Vec<Raw> = self
            .records
            .iter()
            // 战棋 / 佣兵不用构筑卡组，旧记录里带的码 / 名是上一局构筑残留的
            .filter(|r| !hm_contract::game_type::is_deckless_type(r.game_type.as_deref()))
            .map(|r| {
                (
                    r.deck_code.clone().filter(|c| !c.is_empty()),
                    r.deck_name
                        .as_deref()
                        .map(str::trim)
                        .filter(|n| !n.is_empty())
                        .map(str::to_owned),
                    r.opp_class
                        .as_deref()
                        .filter(|s| !s.is_empty())
                        .unwrap_or("_")
                        .to_owned(),
                    deck_result_tag(&r.result),
                )
            })
            .collect();
        let mut index = DeckStatsIndex::default();
        for (code, name, opp, result) in raw {
            let list = match code {
                Some(code) => {
                    let key = self.deck_list_fingerprint_memo(&code).unwrap_or(code);
                    intern_deck_key(&mut index.list_ids, key)
                }
                None => 0,
            };
            let name = name.map_or(0, |n| intern_deck_key(&mut index.name_ids, n));
            let opp = index.opp_id(&opp);
            index.rows.push(DeckStatsRow {
                list,
                name,
                opp,
                result,
            });
        }
        self.deck_stats_index = Some(index);
        self.deck_stats_index_builds += 1;
    }
}
