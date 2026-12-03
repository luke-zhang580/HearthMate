//! 衍生关系：关系表的装配与反查、刷新与提交、父卡 / 衍生卡 / 分组查询。

use super::*;

/// 母卡上限：浮窗最多列 8 张。
pub const RELATED_PARENTS_MAX: usize = 8;

impl CardsDb {
    /// 当前生效的衍生关系条目数（母卡 + 衍生卡）。
    #[must_use]
    #[cfg(any(test, feature = "test-support"))]
    pub fn related_entry_count(&self) -> usize {
        related_data_entry_count(&self.related)
    }

    pub(super) fn build_related_reverse(&mut self) {
        self.related_reverse.clear();
        for (parent_dbf, kids) in &self.related.children {
            let Ok(parent) = parent_dbf.parse::<i64>() else {
                continue;
            };
            for k in kids {
                self.related_reverse.entry(*k).or_default().push(parent);
            }
        }
    }

    /// 装入一份衍生关系。
    ///
    /// 多候选文件按 mtime 择优：调用方读文件与 mtime，
    /// 用 [`pick_newest_related`] 选出胜者，再调本方法；数据层不处理文件路径的特殊规则。
    pub fn set_related(&mut self, data: RelatedData) {
        if self.related == data {
            return;
        }
        self.related = data;
        self.build_related_reverse();
        self.mark_content_changed();
    }

    /// 官网全量表优先。特定构建经卡文核对的活动牌可补齐官网尚未覆盖的构筑事实。
    pub fn construction_of(&self, dbf: i64) -> Option<hm_contract::ipc::DeckConstructionCard> {
        let official = self
            .related
            .construction
            .as_ref()
            .and_then(|data| data.card(dbf));
        official.or_else(|| {
            // 37.2 首批可收藏活动牌 BE_EVENT_103..108 均为常规可收藏随从/法术，按官方 E.T.C. 规则可入备牌。
            // 官网全量表补齐后由上方的 `official` 优先接管；未确认卡库版本或该卡不在库中时不兜底。
            const EVENT_37_2_COLLECTIBLE_DBFS: [i64; 6] = [
                129_818, // BE_EVENT_103
                132_666, // BE_EVENT_104
                132_665, // BE_EVENT_105
                132_663, // BE_EVENT_106
                132_533, // BE_EVENT_107
                132_536, // BE_EVENT_108
            ];
            (self
                .index
                .exact_build
                .is_some_and(|build| build >= super::PAST_SETS_BUILD)
                && EVENT_37_2_COLLECTIBLE_DBFS.contains(&dbf)
                && self.get_by_dbf(dbf).is_some())
            .then(Default::default)
        })
    }

    /// 这张卡在 Firestone 解包里的 related 列表。
    #[must_use]
    pub fn firestone_related_ids(&self, card_id: &str) -> &[String] {
        if card_id.is_empty() {
            return &[];
        }
        for key in card_id_lookup_keys(card_id) {
            if let Some(ids) = self.firestone_related.get(&key) {
                if !ids.is_empty() {
                    return ids;
                }
            }
        }
        &[]
    }

    /// 从官网卡牌库 API 重新抓取衍生关系并缓存。
    ///
    /// 返回内存内容是否改变。有效结果始终尝试落盘，写失败记
    /// [`CardsDb::related_persist_error`]，不撤销内存更新。劣化闸门见 [`snapshot_regression`]。
    /// 共享库走 [`refresh_related_phased`]（出网 / 落盘不持锁）。
    pub fn refresh_related(&mut self, http: &dyn HttpClient, save_to: &Path) -> bool {
        let cell = ExclusiveCardsDb(std::cell::RefCell::new(self));
        refresh_related_phased(&cell, http, save_to)
    }

    /// 过劣化闸门后仅在内容变化时换内存；相同结果仍返回待落盘数据，以重试上次写入。
    pub(super) fn commit_related(
        &mut self,
        fetched: Result<RelatedData, RelatedFetchError>,
        reported_page_count: Option<i64>,
    ) -> Option<(RelatedData, bool)> {
        match fetched {
            Ok(data) => {
                let regression = snapshot_regression(
                    "related cards",
                    related_data_entry_count(&data),
                    related_data_entry_count(&self.related),
                    SNAPSHOT_MIN_RATIO,
                );
                if let Some(reason) = regression {
                    let page_count =
                        reported_page_count.map_or_else(|| "?".to_string(), |n| n.to_string());
                    let message = format!("{reason} (api pageCount={page_count})");
                    tracing::warn!("[cards] {message}");
                    self.last_related_error = Some(RelatedErrorInfo {
                        message,
                        page: None,
                        attempts: None,
                    });
                    return None;
                }
                let changed = self.related != data;
                if changed {
                    self.related = data;
                    self.build_related_reverse();
                    self.mark_content_changed();
                }
                self.last_related_error = None;
                Some((self.related.clone(), changed))
            }
            Err(RelatedFetchError {
                message,
                page,
                attempts,
            }) => {
                self.last_related_error = Some(RelatedErrorInfo {
                    message,
                    page: Some(page),
                    attempts: Some(attempts),
                });
                None
            }
        }
    }

    /// 母卡集合：官方 `parentId` / `childIds` 反向索引 + Firestone 反向 related。
    /// 按卡名去重（同名多版本只留先到的一张），满 8 张即停。
    pub(super) fn related_parents_of(&self, card_id: &str, base: Option<&CardData>) -> Vec<usize> {
        let mut by_name: IndexMap<String, usize> = IndexMap::new();
        let take = |idx: usize, by_name: &mut IndexMap<String, usize>| -> bool {
            let c = &self.index.cards[idx];
            if c.id != card_id
                && c.card_type.as_deref() != Some("ENCHANTMENT")
                && !by_name.contains_key(&c.name)
            {
                by_name.insert(c.name.clone(), idx);
            }
            by_name.len() >= RELATED_PARENTS_MAX
        };
        if let Some(base) = base.filter(|b| b.dbf_id != 0) {
            let mut parent_dbfs: Vec<i64> = Vec::new();
            if let Some(direct) = self.related.parents.get(&base.dbf_id.to_string()) {
                parent_dbfs.push(*direct);
            }
            if let Some(rev) = self.related_reverse.get(&base.dbf_id) {
                parent_dbfs.extend(rev.iter().copied());
            }
            parent_dbfs
                .extend_from_slice(super::super::related_supplement::parents_of(base.dbf_id));
            for dbf in parent_dbfs {
                if let Some(idx) = self.index.by_dbf.get(&dbf).copied() {
                    if take(idx, &mut by_name) {
                        return by_name.into_values().collect();
                    }
                }
            }
        }
        // Firestone 反向：这张牌被哪些母卡标成 related（含 CORE_/VAN_ 互查）
        let mut seen: IndexSet<String> = IndexSet::new();
        for key in card_id_lookup_keys(card_id) {
            for parent_id in self
                .firestone_parents
                .get(&key)
                .map_or(&[][..], Vec::as_slice)
            {
                seen.insert(parent_id.clone());
            }
        }
        for parent_id in &seen {
            let idx = card_id_lookup_keys(parent_id)
                .iter()
                .find_map(|k| self.index.by_id.get(k).copied());
            if let Some(idx) = idx {
                if take(idx, &mut by_name) {
                    break;
                }
            }
        }
        by_name.into_values().collect()
    }

    /// 衍生物集合：官方 `childIds` + Firestone `RELATED_CARDS_DATA` + token 命名约定兜底。
    pub(super) fn related_tokens_of(&self, card_id: &str, base: Option<&CardData>) -> Vec<usize> {
        let mut out: IndexMap<String, usize> = IndexMap::new();
        let add =
            |idx: usize, keep_self: bool, keep_ench: bool, out: &mut IndexMap<String, usize>| {
                let c = &self.index.cards[idx];
                if !keep_self && c.id == card_id {
                    return;
                }
                if !keep_ench && c.card_type.as_deref() == Some("ENCHANTMENT") {
                    return;
                }
                out.insert(c.id.clone(), idx);
            };
        if let Some(base) = base.filter(|b| b.dbf_id != 0) {
            if let Some(kids) = self.related.children.get(&base.dbf_id.to_string()) {
                for dbf in kids {
                    if let Some(idx) = self.index.by_dbf.get(dbf).copied() {
                        add(idx, false, false, &mut out);
                    }
                }
            }
            for dbf in super::super::related_supplement::children_of(base.dbf_id) {
                if let Some(idx) = self.index.by_dbf.get(dbf).copied() {
                    add(idx, false, false, &mut out);
                }
            }
        }
        for id in self.firestone_related_ids(card_id) {
            let idx = card_id_lookup_keys(id)
                .iter()
                .find_map(|k| self.index.by_id.get(k).copied());
            if let Some(idx) = idx {
                add(idx, false, false, &mut out);
            }
        }
        // token 命名约定兜底：索引在构建期已排除魔法效果，这里只需跳过自身
        let stripped = strip_set_prefix(card_id);
        let keys: Vec<&str> = if stripped == card_id {
            vec![card_id]
        } else {
            vec![card_id, stripped]
        };
        for key in keys {
            if let Some(idxs) = self.index.token_by_base.get(key) {
                for idx in idxs.clone() {
                    add(idx, false, true, &mut out);
                }
            }
        }
        out.into_values().collect()
    }

    /// 一张卡的「相关衍生卡」，按角色分组。
    #[must_use]
    pub fn related_groups(&self, card_id: &str) -> RelatedGroups {
        let base = self.get_by_alias(card_id);
        let parent_idxs = self.related_parents_of(card_id, base);
        let token_idxs = self.related_tokens_of(card_id, base);
        let mut parents: Vec<CardData> = parent_idxs
            .iter()
            .map(|i| self.index.cards[*i].clone())
            .collect();
        parents.sort_by(compare_by_cost_then_name);
        let parent_ids: IndexSet<&str> = parents.iter().map(|c| c.id.as_str()).collect();
        let mut tokens: Vec<CardData> = token_idxs
            .iter()
            .map(|i| self.index.cards[*i].clone())
            .filter(|c| !parent_ids.contains(c.id.as_str()))
            .collect();
        tokens.sort_by(compare_by_cost_then_name);
        RelatedGroups { parents, tokens }
    }
}

/// 多个候选衍生关系文件按 mtime 择优。
///
/// 现有快照没有版本元数据，因此在全部合法候选（[`related::is_valid_related_data`]，构筑事实必填）中
/// 按 mtime 选最新者；同 mtime 保持传入优先级。时钟漂移的未来文件按「刚更新」处理（钳到 `now_ms`）。
#[must_use]
pub fn pick_newest_related(candidates: &[(Value, i64)], now_ms: i64) -> Option<RelatedData> {
    let mut best: Option<(RelatedData, i64)> = None;
    for (parsed, raw_mtime) in candidates {
        if !related::is_valid_related_data(parsed) {
            continue;
        }
        let Ok(data) = serde_json::from_value::<RelatedData>(parsed.clone()) else {
            continue;
        };
        if data.children.is_empty() && data.parents.is_empty() {
            continue;
        }
        let mtime = (*raw_mtime).min(now_ms);
        if best.as_ref().is_none_or(|(_, m)| mtime > *m) {
            best = Some((data, mtime));
        }
    }
    best.map(|(data, _)| data)
}

/// 分段刷新衍生卡关系：抓取（无锁）→ 劣化闸门 + 换内存（锁内）→ 落盘（无锁）→ 记账（锁内）。
///
/// 语义与 [`CardsDb::refresh_related`] 相同（后者就是走这里）。
pub fn refresh_related_phased<A: CardsDbAccess + ?Sized>(
    db: &A,
    http: &dyn HttpClient,
    save_to: &Path,
) -> bool {
    let mut reported_page_count: Option<i64> = None;
    let api_base = db.with_db(|d| d.sources.official_cards_api.clone());
    let fetched = related::fetch_related_from_blizzard(http, &api_base, |_page, page_count| {
        reported_page_count.get_or_insert(page_count);
    });
    let accepted = db.with_db(|d| d.commit_related(fetched, reported_page_count));
    let Some((data, changed)) = accepted else {
        return false;
    };
    let result = super::super::write_json_atomic(save_to, &data);
    db.with_db(|d| match result {
        Ok(()) => d.related_persist_error = None,
        Err(err) => {
            tracing::warn!("[cards] related cache persist failed: {err}");
            d.related_persist_error = Some(err.to_string());
        }
    });
    changed
}
