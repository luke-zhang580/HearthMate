//! 状态分片：按版本号记忆化的重字段（Memo）、锁外查表面、meta / 云统计 / 卡库分片与留牌建议，
//! 以及云统计分片的构造。

use super::*;

impl Memo {
    /// 键命中时返回缓存（**先比键**：调用方据此决定要不要构建）。
    pub(super) fn hit(&self, key: &str) -> Option<crate::state::ShardValue> {
        (self.primed && self.key == key)
            .then(|| crate::state::ShardValue::versioned(self.rev, Arc::clone(&self.value)))
    }

    /// 存一份锁外构建好的值。
    ///
    /// 构建在锁外，两条线程可能同时未命中、各建一份：同键已被别人先存上时沿用那一份
    /// （同键 ⇒ 同输入 ⇒ 同值），`rev` 不空跳——否则分片会被白白重发一次。
    pub(super) fn store(&mut self, key: &str, value: Value) -> crate::state::ShardValue {
        if let Some(hit) = self.hit(key) {
            return hit;
        }
        self.key = key.to_string();
        self.value = Arc::new(value);
        self.rev += 1;
        self.primed = true;
        crate::state::ShardValue::versioned(self.rev, Arc::clone(&self.value))
    }
}

impl Stores {
    /// 锁外取一份 [`StoreLookups`]（按五个版本号记忆化，未变则复用同一个 `Arc`）。
    #[must_use]
    pub fn state_lookups(&self) -> Arc<StoreLookups> {
        self.state_lookups_at(&self.cloud.snapshot(), &self.matches.snapshot())
    }

    pub(crate) fn state_lookups_at(
        &self,
        cloud: &CloudSnapshot,
        match_snapshot: &MatchSnapshot,
    ) -> Arc<StoreLookups> {
        let leaderboard_stamp = cloud.leaderboard_revision;
        let library = self.deck_lib_reader.snapshot();
        let key = format!(
            "{}|{}|{}|{leaderboard_stamp}|{}",
            match_snapshot.revision, cloud.meta_revision, cloud.revision, library.revision,
        );
        let prev = {
            let memo = self.memo.lock();
            if let Some((cached, value)) = memo.lookups.as_ref() {
                if cached == &key {
                    return Arc::clone(value);
                }
            }
            memo.lookups.as_ref().map(|(_, value)| Arc::clone(value))
        };
        let matches = Arc::clone(&match_snapshot.matches);
        let bg_offer_mine = Arc::clone(&match_snapshot.bg_offer_mine);
        let discover_wr = Arc::clone(&cloud.discover_wr);
        let bg_heroes = cloud.state.bg_heroes.clone().unwrap_or_default();
        let leaderboard = Arc::clone(&cloud.state.leaderboard_rows);
        let bg_trinkets = cloud.state.bg_trinkets.clone().unwrap_or_default();
        // id / 码与 revision 来自同一独立发布槽；指纹沿用上一份查表面里同码的结果。
        let known_lib: std::collections::HashMap<&str, &Option<String>> = prev
            .as_deref()
            .map(|p| {
                p.deck_lib
                    .iter()
                    .map(|d| (d.code.as_str(), &d.fingerprint))
                    .collect()
            })
            .unwrap_or_default();
        let deck_lib = library
            .decks
            .iter()
            .map(|row| {
                let (id, code) = (row.id.clone(), row.code.clone());
                let fingerprint = match known_lib.get(code.as_str()) {
                    Some(fp) => (*fp).clone(),
                    None if code.is_empty() => None,
                    None => hm_core::deckstring::deck_list_fingerprint(Some(code.as_str())),
                };
                DeckLibLite {
                    id,
                    code,
                    fingerprint,
                }
            })
            .collect::<Vec<_>>();
        let out = Arc::new(StoreLookups {
            deck_lib_revision: library.revision,
            matches,
            personal_mulligan: Arc::clone(&match_snapshot.personal_mulligan),
            discover_wr,
            bg_heroes,
            leaderboard,
            leaderboard_duo: cloud.state.leaderboard_duo,
            bg_trinkets,
            bg_offer_mine,
            deck_lib,
        });
        let mut memo = self.memo.lock();
        memo.lookups = Some((key, Arc::clone(&out)));
        out
    }

    /// 查表面重建时现算的牌表指纹累计。
    #[cfg(test)]
    pub(crate) fn lookups_fingerprints_computed(&self) -> u64 {
        self.matches.snapshot().fingerprints_computed
    }

    #[must_use]
    pub fn cards_db_vm(&self) -> hm_contract::types::CardsDbVM {
        self.cards.view()
    }

    pub(crate) fn cards_frame_view(&self) -> (hm_contract::types::CardsDbVM, Arc<CardsDb>) {
        self.cards.frame_view()
    }

    /// 测试用：在当前云快照上算 [`Stores::meta_shard_at`]。
    #[cfg(test)]
    #[must_use]
    pub fn meta_shard(&self, arena: Option<&ArenaMetaInput>) -> crate::state::ShardValue {
        let cloud = self.cloud.snapshot();
        self.meta_shard_at(&cloud, arena)
    }

    /// `AppState.metaStats`：本地 / 云端构筑 meta；竞技场对局里 `wr` 一列
    /// 换成当前模式 + 职业的竞技场卡牌胜率，竞技场表外 / 样本不足的牌不再保留构筑 `wr`
    /// （见 [`hm_data::arena_pick_score::merge_arena_meta_exclusive`]）。
    /// 云快照由帧装配与其它数据面共用一份（[`crate::app::DataPlane::collect`]）。
    ///
    /// 记忆化键 = `metaStatsRevision`，竞技场对局另加（模式、职业、`arenaRevision`、竞技场云表指纹）。
    /// **先比键再构建**：旧实现每帧先 `to_vm_map()` 整表转换、再发现键没变丢掉。
    pub(crate) fn meta_shard_at(
        &self,
        cloud: &CloudSnapshot,
        arena: Option<&ArenaMetaInput>,
    ) -> crate::state::ShardValue {
        let key = self.meta_shard_key(cloud, arena);
        if let Some(hit) = self.memo.lock().meta.hit(&key) {
            return hit;
        }
        let base = {
            let meta = &cloud.meta;
            (!meta.is_empty()).then(|| meta.to_map())
        };
        let merged = match arena {
            Some(a) => hm_data::arena_pick_score::merge_arena_meta_exclusive(
                base.as_ref(),
                self.arena_meta_table(&cloud.state, a),
            ),
            None => base,
        };
        let map = merged.map(|m| {
            m.iter()
                .map(|(id, st)| (id.clone(), st.to_vm()))
                .collect::<IndexMap<_, _>>()
        });
        let value = match map {
            Some(m) => serde_json::to_value(m).expect("按卡 id 的表：字符串键、契约结构值"),
            None => Value::Null,
        };
        self.memo.lock().meta.store(&key, value)
    }

    /// 测试用：在当前云快照上算 [`Stores::meta_sources_shard_at`]。
    #[cfg(test)]
    #[must_use]
    pub fn meta_sources_shard(&self, arena: Option<&ArenaMetaInput>) -> crate::state::ShardValue {
        let cloud = self.cloud.snapshot();
        self.meta_sources_shard_at(&cloud, arena)
    }

    /// `AppState.metaStatsSources`（同 [`Stores::meta_shard_at`]）。竞技场对局里换上竞技场胜率的牌 `wr` 来源记为
    /// `local`：数值已换成竞技场胜率，不能再挂着「Firestone 构筑 · 段位 · 时间」的云端注记；
    /// 表外 / 样本不足的牌 `wr` 已清空，来源一并撤掉——同样不挂构筑注记。
    pub(crate) fn meta_sources_shard_at(
        &self,
        cloud: &CloudSnapshot,
        arena: Option<&ArenaMetaInput>,
    ) -> crate::state::ShardValue {
        use hm_data::arena_pick_score::{arena_stats_as_meta, arena_wr_covered};
        let key = self.meta_shard_key(cloud, arena);
        if let Some(hit) = self.memo.lock().meta_sources.hit(&key) {
            return hit;
        }
        let mut map = {
            let meta = &cloud.meta;
            (!meta.is_empty()).then(|| meta.to_source_map())
        };
        if let Some(a) = arena {
            let table = self.arena_meta_table(&cloud.state, a);
            let table = table.filter(|m| !m.is_empty());
            if let Some(sources) = map.as_mut() {
                for (id, src) in sources.iter_mut() {
                    src.wr = arena_wr_covered(table, id)
                        .then_some(hm_contract::types::MetaStatSource::Local);
                }
            }
            let overlay = arena_stats_as_meta(table);
            if !overlay.is_empty() {
                let sources = map.get_or_insert_with(IndexMap::new);
                for id in overlay.into_keys() {
                    sources.entry(id).or_default().wr =
                        Some(hm_contract::types::MetaStatSource::Local);
                }
            }
        }
        let value = match map {
            Some(m) => serde_json::to_value(m).expect("按卡 id 的表：字符串键、契约结构值"),
            None => Value::Null,
        };
        self.memo.lock().meta_sources.store(&key, value)
    }

    /// meta 两片的记忆化键包含 meta 修订号；竞技场额外包含模式、职业、竞技场修订号和云表指纹，
    /// 因为云刷新换表不一定抬 `arenaRevision`。
    pub(super) fn meta_shard_key(
        &self,
        cloud: &CloudSnapshot,
        arena: Option<&ArenaMetaInput>,
    ) -> String {
        let meta_rev = cloud.meta_revision;
        let Some(a) = arena else {
            return format!("{meta_rev}");
        };
        format!(
            "{meta_rev}|{:?}|{}|{}|{}|{}|{}",
            a.mode,
            a.hero_class.as_deref().unwrap_or(""),
            a.power_context.as_deref().unwrap_or(""),
            a.cloud_enabled,
            self.arena_revision(),
            cloud.revision
        )
    }

    /// 竞技场对局要叠进 meta 的那张竞技场卡牌表：职业分表
    /// 优先、缺表回退全职业表；模式已知，普通 / 地下不交叉回退。云统计关或还没拉到时 `None`。
    pub(super) fn arena_meta_table<'a>(
        &self,
        state: &'a CloudState,
        a: &ArenaMetaInput,
    ) -> Option<&'a ArenaClassTable> {
        let (class, global) = Self::arena_stat_tables(state, a);
        class.or(global)
    }

    pub(crate) fn arena_stat_tables<'a>(
        state: &'a CloudState,
        a: &ArenaMetaInput,
    ) -> (Option<&'a ArenaClassTable>, Option<&'a ArenaClassTable>) {
        if !a.cloud_enabled {
            return (None, None);
        }
        let (global, classes) = match a.mode {
            hm_contract::types::ArenaMode::Normal => {
                (&state.arena_cards, &state.arena_by_class_normal)
            }
            hm_contract::types::ArenaMode::Underground => {
                (&state.arena_ug_cards, &state.arena_by_class_ug)
            }
        };
        let class = a
            .power_context
            .as_deref()
            .and_then(|ctx| classes.get(ctx))
            .filter(|m| !m.is_empty())
            .or_else(|| {
                hm_data::arena_pick_score::arena_class_context(a.hero_class.as_deref())
                    .and_then(|class| classes.get(&class))
                    .filter(|m| !m.is_empty())
            })
            .map(Arc::as_ref);
        (class, global.as_deref().filter(|m| !m.is_empty()))
    }

    /// 调度建议快照：按此刻的 meta 给战绩的起手逐张写「建议留 / 换 / 中性」
    /// （`MatchRecord.mulligan.initial[*].advice`）。口径同悬浮层留牌徽章：数据不可信不给建议。
    ///
    /// 落库前取同一份云与 meta 快照；没有调度记录时不取快照。
    pub fn attach_mulligan_advice(&self, record: &mut hm_contract::types::MatchRecord) {
        use hm_core::tracker::mulligan::{
            attach_mulligan_advice, mulligan_advice_for, MulliganAdviceInput,
        };
        if record.mulligan.is_none() {
            return;
        }
        let cloud = self.cloud.snapshot();
        let context_matches = self
            .constructed_input_for_record(record)
            .is_some_and(|input| cloud.constructed_context_matches(&input));
        let Some(mulligan) = record.mulligan.as_mut() else {
            return;
        };
        // 没匹配到原型时云端构筑是跨原型聚合（`cloud.constructed.aggregate`）
        let cloud_aggregate = !matches!(
            cloud.state.constructed_selection,
            Some(ConstructedSelection::Archetype { .. })
        );
        let meta = &cloud.meta;
        let sample = hm_data::meta::meta_stats_sample_flag(meta.is_empty(), meta.is_sample());
        attach_mulligan_advice(mulligan, |card_id| {
            let st = meta.get(card_id)?;
            let from_cloud = meta.sources_of(card_id).and_then(|s| s.mull_keep)
                == Some(hm_contract::types::MetaStatSource::Cloud);
            if from_cloud && !context_matches {
                return None;
            }
            mulligan_advice_for(&MulliganAdviceInput {
                keep: st.mull_keep,
                keep_n: st.mull_keep_n,
                reliable: st.mull_keep_reliable,
                sliced: st.mull_keep_sliced,
                from_cloud,
                sample,
                cloud_aggregate,
            })
        });
    }

    // 延迟 drain 的记录可能已经不是当前对局；只能以记录自己的牌表和切片核对已加载统计。
    pub(super) fn constructed_input_for_record(
        &self,
        record: &hm_contract::types::MatchRecord,
    ) -> Option<ConstructedInput> {
        use hm_core::deckstring::{decode_deckstring, extract_deckstring};
        use hm_core::rules::deck_model::SideboardKind;
        use hm_data::cloud::parse;
        if !hm_contract::game_type::is_archetype_eligible(record.game_type.as_deref()) {
            return None;
        }
        let code = extract_deckstring(record.deck_code.as_deref()?)?;
        let definition = decode_deckstring(&code).ok()?;
        let cards = self.cards_snapshot();
        let mut ids = definition
            .cards
            .iter()
            .filter(|(_, count)| *count > 0)
            .map(|(dbf, _)| cards.get_by_dbf(*dbf).map(|card| card.id.clone()))
            .collect::<Option<Vec<_>>>()?;
        // 与引擎 initial 一致：仅并入类备牌算进主牌身份，E.T.C. 等附件不算。
        for row in &definition.sideboards {
            let owner = cards.get_by_dbf(row.owner);
            if row.count > 0
                && matches!(
                    self.arena_deck_model().sideboard_kind(owner.map(|c| c.id.as_str()), row.owner),
                    Some(SideboardKind::Merge { copies }) if copies > 0
                )
            {
                ids.push(cards.get_by_dbf(row.card)?.id.clone());
            }
        }
        ids.sort();
        ids.dedup();
        let hero_class = record
            .my_class
            .clone()
            .filter(|c| !c.is_empty())
            .or_else(|| {
                cards
                    .get_by_dbf(*definition.heroes.first()?)?
                    .card_class
                    .clone()
            })?;
        let coin = record
            .coin_play
            .map(|c| c == hm_contract::types::CoinPlay::Coin);
        let format = record
            .format_type
            .as_deref()
            .unwrap_or(if definition.format == 1 {
                "FT_WILD"
            } else {
                "FT_STANDARD"
            });
        Some(ConstructedInput {
            preferred_card_ids: ids,
            deck_fingerprint: hm_core::deckstring::deck_list_fingerprint(Some(&code)),
            mulligan: parse::constructed_mulligan_slice_from(
                coin.map(|coin| if coin { "coin" } else { "play" }),
                record.opp_class.as_deref(),
            ),
            format: parse::constructed_cloud_format(
                true,
                record.game_type.as_deref(),
                Some(format),
            ),
            hero_class,
        })
    }

    /// 测试用：在当前云快照上算 [`Stores::cloud_shard_at`]。
    #[cfg(test)]
    #[must_use]
    pub fn cloud_shard(&self, input: &CloudShardInput) -> crate::state::ShardValue {
        self.cloud_shard_at(&self.cloud.snapshot(), input)
    }

    /// `AppState.cloud`，按输入键记忆化。
    ///
    /// **先比键再构建**：旧实现每帧先 `build_cloud_value` 再发现键没变丢掉。
    ///
    /// 发布快照无需借领域锁；本机原型库与分片 memo 按宿主锁序访问。
    pub(crate) fn cloud_shard_at(
        &self,
        cloud: &CloudSnapshot,
        input: &CloudShardInput,
    ) -> crate::state::ShardValue {
        let archetypes = self.archetypes.read();
        let key = format!(
            "{}|{}|{}|{}|{}",
            cloud.revision,
            self.revisions.archetypes_revision.load(Ordering::Relaxed),
            input.enabled,
            input.constructed_rank,
            input.constructed_time
        );
        if let Some(hit) = self.memo.lock().cloud.hit(&key) {
            return hit;
        }
        let built = build_cloud_value(&cloud.state, input, &archetypes);
        drop(archetypes);
        self.memo.lock().cloud.store(&key, built)
    }

    /// 单测用：只给开关（段位 / 时间切片留空）。
    #[cfg(test)]
    pub(crate) fn cloud_shard_enabled(&self, enabled: bool) -> crate::state::ShardValue {
        self.cloud_shard(&CloudShardInput {
            enabled,
            ..CloudShardInput::default()
        })
    }
}

/// `AppState.cloud` 分片的值：类型化构造（[`build_cloud_vm`]）再序列化；没有可挂的内容时 `null`。
///
/// 序列化失败时给 `null` 会和「没有云统计」分不开，而契约结构体的序列化失败不了，所以直接 `expect`。
pub(super) fn build_cloud_value(
    state: &CloudState,
    input: &CloudShardInput,
    archetypes: &ArchetypeDb,
) -> Value {
    build_cloud_vm(state, input, archetypes).map_or(Value::Null, |vm| {
        serde_json::to_value(vm).expect("CloudVM 是契约结构体")
    })
}

/// `AppState.cloud` 按契约类型 [`hm_contract::types::CloudVM`] 逐字段构造。
///
/// 字段集由契约类型决定，运行期键集另有对拍测试；不依赖手拼键名来维持契约。
/// 没有任何可挂的内容时返回 `None`（帧里是 `null`）。
pub(super) fn build_cloud_vm(
    state: &CloudState,
    input: &CloudShardInput,
    archetypes: &ArchetypeDb,
) -> Option<hm_contract::types::CloudVM> {
    use hm_contract::types::{
        CloudArchetypeStat, CloudArenaClassRow, CloudArenaClassesVM, CloudVM,
    };
    let enabled = input.enabled;
    let mut cloud = CloudVM::default();
    let mut attached = false;
    if hm_data::cloud::parse::cloud_state_should_attach(
        enabled,
        state.archetypes.as_deref().map_or(0, IndexMap::len),
        state.constructed_loaded,
    ) {
        attached = true;
        cloud.archetypes = state
            .archetypes
            .as_ref()
            .filter(|m| !m.is_empty())
            .map(|map| {
                map.iter()
                    .map(|(k, v)| {
                        (
                            k.clone(),
                            CloudArchetypeStat {
                                wr: v.wr,
                                n: v.n as i64,
                            },
                        )
                    })
                    .collect()
            });
        if state.constructed_loaded {
            cloud.constructed = Some(constructed_view(state, input));
        }
    }
    if enabled {
        let ladder =
            |stats: Option<&IndexMap<String, ArenaClassCloudStat>>| -> Vec<CloudArenaClassRow> {
                hm_data::cloud::parse::arena_class_ladder_of(stats)
                    .into_iter()
                    .map(|r| CloudArenaClassRow {
                        player_class: r.player_class,
                        games: r.games as i64,
                        wins: r.wins as i64,
                        // 梯队胜率与细条的色阶随行下发
                        wr_tone: hm_core::match_stats::wr_tone(r.wr),
                        wr: r.wr,
                    })
                    .collect()
            };
        let ug = ladder(state.arena_class_ug.as_deref());
        let normal = ladder(state.arena_class_normal.as_deref());
        if !ug.is_empty() || !normal.is_empty() {
            cloud.arena_classes = Some(CloudArenaClassesVM {
                underground: (!ug.is_empty()).then_some(ug),
                normal: (!normal.is_empty()).then_some(normal),
            });
            attached = true;
        }
    }
    if enabled && state.degraded {
        cloud.degraded = Some(true);
        attached = true;
    }
    // 本地原型库补丁落后上游主版本即提示过期。
    if archetypes.is_stale(state.upstream_constructed_patch.as_deref()) {
        cloud.archetypes_stale = Some(true);
        cloud.archetypes_patch = archetypes.patch_tag().map(str::to_string);
        attached = true;
    }
    attached.then_some(cloud)
}

/// `AppState.cloud.constructed`。
pub(super) fn constructed_view(
    state: &CloudState,
    input: &CloudShardInput,
) -> hm_contract::types::CloudConstructedVM {
    use hm_contract::types::{CloudConstructedVM, CloudSource, CoinPlay};
    let mut out = CloudConstructedVM {
        source: CloudSource::Firestone,
        format: state.constructed_format.clone(),
        // 来源切片按本次输入的构筑段位与时间窗写出。
        rank: input.constructed_rank.clone(),
        time: input.constructed_time.clone(),
        updated_at: state.stats_updated_at.map(|v| v as i64),
        fetched_at: state.stats_fetched_at.map(|v| v as i64),
        aggregate: true,
        ..CloudConstructedVM::default()
    };
    if let Some(ConstructedSelection::Archetype {
        archetype_id,
        archetype_name,
        matched_cards,
        coin_play,
        opponent_class,
    }) = &state.constructed_selection
    {
        out.aggregate = false;
        out.archetype_id = Some(*archetype_id);
        out.archetype_name = Some(archetype_name.clone());
        out.matched_cards = Some(*matched_cards);
        // 切片只收已核实的 coin / play（`constructed_mulligan_slice_from`）
        out.coin_play = coin_play.as_deref().and_then(|cp| match cp {
            "coin" => Some(CoinPlay::Coin),
            "play" => Some(CoinPlay::Play),
            _ => None,
        });
        out.opponent_class = opponent_class.clone();
    }
    out
}
