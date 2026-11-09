//! 写入：追加去重、按上限裁剪、备注与侧车补录、职业回填、对手原型重判与对阵矩阵、重放合并，以及记录比对助手。

use super::*;

/// 按对局时刻把一条记录插进活动集：放在最后一条 `ts <= rec.ts` 的记录之后。
///
/// 活动集约定时间升序（分页从尾部倒取、滚动归档从头部淘汰）。旧实现一律 `push`：落库失败进重试
/// 队列的 20:00 那局在 20:30 重投成功时排到了 20:20 那局之后，战绩表把它显示成最新一局，滚动归档
/// 也按插入序淘汰。从尾部往回找——实时对局几乎总是最新的，一步就停；同刻的记录保持先来后到。
/// 对旧版本留下的乱序数组同样有确定结果（重放与实时写入走同一条规则，顺序一致）。
///
/// 返回插入的下标（活动集键记忆据此同步，[`KeyEdit::Inserted`]）。
pub(super) fn insert_by_ts(records: &mut Vec<MatchRecord>, rec: MatchRecord) -> usize {
    let at = records
        .iter()
        .rposition(|r| r.ts <= rec.ts)
        .map_or(0, |i| i + 1);
    records.insert(at, rec);
    at
}

/// 用 `rec` 顶替第 `index` 条（WAL 重放的整条覆盖）：时刻没变原位替换；变了就挪到新时刻的
/// 位置，免得活动集的时间升序被一条改过时刻的记录打破。
pub(super) fn replace_keeping_ts_order(
    records: &mut Vec<MatchRecord>,
    index: usize,
    rec: MatchRecord,
) {
    if records[index].ts == rec.ts {
        records[index] = rec;
    } else {
        records.remove(index);
        insert_by_ts(records, rec);
    }
}

/// 同键重放合并的「无变化」判定：
/// 逐字段相等，但落库时从卡库解析出来的**展示名**不参与比较——
/// - 牌表 `myPlayed` / `oppPlayed` 只比（牌 ID，张数），**不比顺序**：落库按「张数 → 费用 → 卡名」排
///   （`played_list`），卡名换了语言，同张数同费用那几张的先后也跟着变；
/// - `timeline` 逐条比（回合，方位，牌 ID），顺序就是打出顺序，照比；
/// - 调度记录三张表只比牌 ID 与云端建议；战棋英雄名 `bgHeroName`、上次战斗阵容里的随从名同样不比。
///
/// 这些名字都是 `build_match_record` 按**当时**卡库语言解析的，只用于展示，不进任何统计口径（统计都按牌 ID）。
/// 同一局换了语言再重放、只差这些名字时视为同一条：不写 WAL、已存记录原样保留（卡名停在先落库那种语言）——
/// 否则每次切换卡库语言，冷启动追赶都可能为窗口内同一局再写一行 WAL。
/// 用户笔记、卡组名、玩家名是用户文本，不是卡库解析的名字，照样算差异；牌 ID / 张数 / 其余字段任一不同仍覆盖写。
pub(super) fn same_record_ignoring_card_names(a: &MatchRecord, b: &MatchRecord) -> bool {
    strip_card_names(a) == strip_card_names(b)
}

/// [`same_record_ignoring_card_names`] 的归一化：抹掉卡库解析的展示名，牌表按（牌 ID，张数）排序；其余字段原样，
/// 于是两份归一化结果的 `==` 就是「除展示名外逐字段相等」——`MatchRecord` 以后加字段也自动参与比较。
pub(super) fn strip_card_names(record: &MatchRecord) -> MatchRecord {
    fn strip_played(rows: &mut Option<Vec<hm_contract::types::MatchPlayedCard>>) {
        if let Some(rows) = rows.as_mut() {
            for row in rows.iter_mut() {
                row.name.clear();
            }
            rows.sort_unstable_by(|x, y| x.card_id.cmp(&y.card_id).then(x.count.cmp(&y.count)));
        }
    }
    let mut out = record.clone();
    strip_played(&mut out.my_played);
    strip_played(&mut out.opp_played);
    for play in out.timeline.iter_mut().flatten() {
        play.name.clear();
    }
    if let Some(mulligan) = out.mulligan.as_mut() {
        for card in mulligan
            .initial
            .iter_mut()
            .chain(mulligan.replaced.iter_mut())
            .chain(mulligan.final_hand.iter_mut())
        {
            card.name.clear();
        }
    }
    out.bg_hero_name = None;
    if let Some(combat) = out.bg_last_combat.as_mut() {
        for minion in combat.mine.iter_mut().chain(combat.opp.iter_mut()) {
            minion.name = None;
        }
    }
    out
}

/// 同键重放合并时哪几项变了，只给字段名（日志不写
/// 对手名 / 卡组码）。牌表与逐次打出的牌和张数都相同、只差卡名时记 `*.name`，表示卡库语言前后不同。
/// 只差卡名不触发写入（[`same_record_ignoring_card_names`]），`*.name` 只会与别的差异一起出现在日志里。
pub(super) fn identity_diff_fields(old: &MatchRecord, new: &MatchRecord) -> Vec<&'static str> {
    fn played_ids(
        rows: &Option<Vec<hm_contract::types::MatchPlayedCard>>,
    ) -> Option<Vec<(&str, i64)>> {
        rows.as_ref().map(|v| {
            let mut ids: Vec<(&str, i64)> =
                v.iter().map(|c| (c.card_id.as_str(), c.count)).collect();
            // 卡名换了语言，同张数同费用的排序也会变：按牌比，不按顺序比
            ids.sort_unstable();
            ids
        })
    }
    fn timeline_ids(
        rows: &Option<Vec<hm_contract::types::MatchTimelinePlay>>,
    ) -> Option<Vec<(i64, hm_contract::types::MatchSide, &str)>> {
        rows.as_ref().map(|v| {
            v.iter()
                .map(|p| (p.turn, p.side, p.card_id.as_str()))
                .collect()
        })
    }
    let mut out = Vec::new();
    for (name, differs) in [
        ("ts", old.ts != new.ts),
        ("result", old.result != new.result),
        ("turns", old.turns != new.turns),
        ("durationSec", old.duration_sec != new.duration_sec),
        ("gameType", old.game_type != new.game_type),
        ("formatType", old.format_type != new.format_type),
        ("scenarioId", old.scenario_id != new.scenario_id),
        ("myClass", old.my_class != new.my_class),
        ("oppClass", old.opp_class != new.opp_class),
        ("myName", old.my_name != new.my_name),
        ("oppName", old.opp_name != new.opp_name),
        ("deckName", old.deck_name != new.deck_name),
        ("deckCode", old.deck_code != new.deck_code),
        ("bgPlace", old.bg_place != new.bg_place),
        ("bgHeroCardId", old.bg_hero_card_id != new.bg_hero_card_id),
        ("bgHeroName", old.bg_hero_name != new.bg_hero_name),
        ("bgRating", old.bg_rating != new.bg_rating),
        ("bgLastCombat", old.bg_last_combat != new.bg_last_combat),
        ("rank", old.rank != new.rank),
        ("coinPlay", old.coin_play != new.coin_play),
        ("oppArchetype", old.opp_archetype != new.opp_archetype),
        ("mulligan", old.mulligan != new.mulligan),
        ("bgOfferPicks", old.bg_offer_picks != new.bg_offer_picks),
        ("note", old.note != new.note),
        ("myHero", old.my_hero != new.my_hero),
        ("oppHero", old.opp_hero != new.opp_hero),
    ] {
        if differs {
            out.push(name);
        }
    }
    for (name, name_only, a, b) in [
        ("myPlayed", "myPlayed.name", &old.my_played, &new.my_played),
        (
            "oppPlayed",
            "oppPlayed.name",
            &old.opp_played,
            &new.opp_played,
        ),
    ] {
        if a != b {
            out.push(if played_ids(a) == played_ids(b) {
                name_only
            } else {
                name
            });
        }
    }
    if old.timeline != new.timeline {
        out.push(
            if timeline_ids(&old.timeline) == timeline_ids(&new.timeline) {
                "timeline.name"
            } else {
                "timeline"
            },
        );
    }
    out
}

impl MatchStore {
    /// 追加一条战绩；冷启动 catchup 可重复重放，带稳定 `sourceKey` 的记录只接受一次。
    ///
    /// 返回 `true` = 这是一条新记录；`false` = 命中已有记录并按重放语义合并。
    ///
    /// # Errors
    /// 记录非法（[`MatchStoreError::InvalidRecord`]）或 WAL 写盘失败。随后的快照压缩失败不算
    /// （记录已在 WAL 与内存里，改记 `PersistFailed`）。
    pub fn append_unique(&mut self, rec: &Value) -> Result<bool, MatchStoreError> {
        self.ensure_writable()?;
        let mut clean = sanitize_match_record(rec).ok_or(MatchStoreError::InvalidRecord)?;
        if let Some(root_source_key) = clean.source_key.clone().filter(|k| !k.is_empty()) {
            let family_prefix = collision_family_prefix(&root_source_key);
            let family_indices: Vec<usize> = self
                .records
                .iter()
                .enumerate()
                .filter(|(_, r)| {
                    r.source_key.as_deref() == Some(root_source_key.as_str())
                        || r.source_key
                            .as_deref()
                            .is_some_and(|k| k.starts_with(&family_prefix))
                })
                .map(|(i, _)| i)
                .collect();
            let matching: Vec<usize> = family_indices
                .iter()
                .copied()
                .filter(|i| same_stable_source_match(&self.records[*i], &clean))
                .collect();
            // 缺失字段是「未知」而不是通配授权；多个候选同时兼容时无法安全判断属于哪局，
            // 必须稳定分流，不能用 find 固定污染第一条。
            if matching.len() == 1 {
                self.merge_replay_into(matching[0], &clean)?;
                return Ok(false);
            }
            if !family_indices.is_empty() {
                // 极少数同名日志会话 + 同秒 CREATE_GAME 会撞基础键；按对局指纹稳定分流。
                clean.source_key = Some(collision_source_key(&clean, &root_source_key));
                let collision_index = self
                    .records
                    .iter()
                    .position(|r| r.source_key == clean.source_key);
                if let Some(index) = collision_index {
                    self.merge_replay_into(index, &clean)?;
                    return Ok(false);
                }
            }
        }
        self.append_wal(&WalOp::Append(Box::new(clean.clone())))?;
        // 新局按对局时刻插入
        let at = insert_by_ts(&mut self.records, clean);
        self.sync_active_keys(KeyEdit::Inserted(at));
        self.bump_revision(Some(vec![match_record_key(&self.records[at])]));
        let should_compact = self.wal_ops >= self.next_compact_at;
        self.trim_to_cap(false);
        if should_compact {
            self.compact_after_write();
        }
        Ok(true)
    }

    /// 活动集超出上限时：最旧的记录先追加进归档文件，成功后写 WAL `trim` 并移出内存。
    /// 归档失败则本轮不裁剪、不覆盖，并向状态页透出。
    ///
    /// 完整内容已经在归档里的记录不再追加第二份——「归档已写、Trim WAL 未写」的崩溃窗口、或
    /// trim 记录写失败之后，下次启动同一批会再滚一次。`check_archive`（开档时）：归档缓存不在就
    /// 读一遍核对（只在开档要裁剪时发生：升级旧数据 / 上次丢了 trim）；运行期只用现成的缓存，
    /// 不为它整份重读。
    pub(super) fn trim_to_cap(&mut self, check_archive: bool) -> bool {
        if self.records.len() <= MATCH_ACTIVE_RECORDS_MAX {
            return false;
        }
        let overflow = self.records.len() - MATCH_ACTIVE_RECORDS_MAX;
        let evicted: Vec<MatchRecord> = self.records[..overflow].to_vec();
        // 有记忆就取现成的键（开档裁剪时没有记忆，只现算被裁的这几条）
        let keys: Vec<String> = match self.live_active_keys() {
            Some(active) => active[..overflow].to_vec(),
            None => evicted.iter().map(match_record_key).collect(),
        };
        let already = self.archived_records_match(&evicted, &keys, check_archive);
        let (fresh, fresh_keys): (Vec<MatchRecord>, Vec<String>) = evicted
            .into_iter()
            .zip(keys.iter().cloned())
            .zip(already)
            .filter_map(|(row, archived)| (!archived).then_some(row))
            .unzip();
        let placed = if fresh.is_empty() {
            None
        } else {
            match append_match_archive(&self.archive_file, &fresh) {
                Ok(placed) => Some(placed),
                Err(error) => {
                    self.note_issue(
                        StoreIssueKind::ArchiveFailed,
                        None,
                        None,
                        None,
                        None,
                        Some(error.host_error()),
                    );
                    return false;
                }
            }
        };
        self.clear_issue(StoreIssueKind::ArchiveFailed);
        // 归档已成功；trim 记录缺失只会让下次启动把同一批再滚一次（开档时核对归档，不再重复追加）
        if let Err(error) = self.append_wal(&WalOp::Trim(keys.clone())) {
            tracing::warn!("[matches] 归档后的 trim 记录写入失败（下次启动再裁剪这一批）：{error}");
        }
        self.records.drain(..overflow);
        self.sync_active_keys(KeyEdit::Drained(overflow));
        if let Some(placed) = placed {
            self.note_archive_appended(fresh, fresh_keys, &placed);
        }
        self.bump_revision(Some(keys));
        true
    }

    /// 按稳定键定位并更新笔记；成功返回 `true`。
    ///
    /// 只认活动集：归档是只追加的 JSONL，改不了单条——归档行的笔记在渲染层只读（
    /// 分页行带 `archived: true`）。
    ///
    /// # Errors
    /// WAL 追加失败（压缩失败只记 issue）。
    pub fn set_note(&mut self, key: &str, note: &str) -> Result<bool, MatchStoreError> {
        self.ensure_writable()?;
        let Some(index) = self.active_position(key) else {
            return Ok(false);
        };
        let clean = super::super::record::clip_utf16(note, 100_000);
        let record_key = self.active_keys_view()[index].clone();
        self.append_wal(&WalOp::Note {
            key: record_key.clone(),
            note: clean.clone(),
        })?;
        self.records[index].note = Some(clean);
        // 笔记不进身份载荷：键不变
        self.sync_active_keys(KeyEdit::Unchanged);
        self.bump_revision(Some(vec![record_key]));
        if self.wal_ops >= self.next_compact_at {
            self.compact_after_write();
        }
        Ok(true)
    }

    /// 只补写缺失的侧车分数（`bgRating` / `rank`）；已有值不覆盖。
    ///
    /// # Errors
    /// WAL 追加失败（压缩失败只记 issue）。
    pub fn patch_missing_sidecar(
        &mut self,
        key: &str,
        bg_rating: Option<f64>,
        rank: Option<&Value>,
    ) -> Result<bool, MatchStoreError> {
        self.ensure_writable()?;
        let Some(index) = self.active_position(key) else {
            return Ok(false);
        };
        let next_bg = bg_rating
            .filter(|n| n.is_finite())
            .map(|n| n.floor().clamp(0.0, 30_000.0) as i64);
        let next_rank = sanitize_match_rank(rank);
        let write_bg = next_bg.is_some() && self.records[index].bg_rating.is_none();
        let write_rank = next_rank.is_some() && self.records[index].rank.is_none();
        if !write_bg && !write_rank {
            return Ok(false);
        }
        let record_key = self.active_keys_view()[index].clone();
        self.append_wal(&WalOp::Sidecar {
            key: record_key.clone(),
            bg_rating: if write_bg { next_bg } else { None },
            rank: if write_rank { next_rank.clone() } else { None },
        })?;
        if write_bg {
            self.records[index].bg_rating = next_bg;
        }
        if write_rank {
            self.records[index].rank = next_rank;
        }
        // 侧车分数不进身份载荷：键不变
        self.sync_active_keys(KeyEdit::Unchanged);
        self.bump_revision(Some(vec![record_key]));
        if self.wal_ops >= self.next_compact_at {
            self.compact_after_write();
        }
        Ok(true)
    }

    /// 从已保存的英雄证据回填活动集缺失的职业；已有职业不改写。
    /// 回填前保存包含 WAL 增量的完整快照，职业进入旧记录身份键，更新后重建键缓存。
    ///
    /// # Errors
    /// 存储不可写、备份或快照压缩失败。
    pub fn backfill_classes(
        &mut self,
        mut resolve: impl FnMut(&MatchRecord) -> (Option<String>, Option<String>),
    ) -> Result<usize, MatchStoreError> {
        if self.snapshot_load_failed {
            return Ok(0);
        }
        self.ensure_writable()?;
        let missing = |class: &Option<String>| class.as_ref().is_none_or(|c| c.trim().is_empty());
        let updates: Vec<_> = self
            .records
            .iter()
            .enumerate()
            .filter_map(|(index, rec)| {
                if !missing(&rec.my_class) && !missing(&rec.opp_class) {
                    return None;
                }
                let (my_class, opp_class) = resolve(rec);
                let my_class = my_class.filter(|c| missing(&rec.my_class) && !c.trim().is_empty());
                let opp_class =
                    opp_class.filter(|c| missing(&rec.opp_class) && !c.trim().is_empty());
                (my_class.is_some() || opp_class.is_some()).then_some((index, my_class, opp_class))
            })
            .collect();
        if updates.is_empty() {
            return Ok(0);
        }
        self.compact()?;
        let backup = append_suffix(
            &self.file,
            &format!(".pre-class-backfill-{}", self.clock.now_ms()),
        );
        copy_exclusive(&self.file, &backup).map_err(|e| FsError::io("backup", &backup, e))?;
        fs::File::options()
            .write(true)
            .open(&backup)
            .and_then(|file| file.sync_all())
            .map_err(|e| FsError::io("sync-backup", &backup, e))?;
        let filled = updates.len();
        let mut records = self.records.clone();
        for (index, my_class, opp_class) in updates {
            let rec = &mut records[index];
            if my_class.is_some() {
                rec.my_class = my_class;
            }
            if opp_class.is_some() {
                rec.opp_class = opp_class;
            }
        }
        let payload = to_json_bytes(&records, Some(1))?;
        self.append_wal(&WalOp::Checkpoint {
            snapshot_hash: records_snapshot_hash(&records),
        })?;
        #[cfg(test)]
        self.fail_compact_at("backfill-checkpoint")?;
        write_file_atomic(&self.file, &payload, AtomicWriteOptions::durable())?;
        // 快照替换是提交点；此前失败不发布内存改动，此后清 WAL 失败也不能把成功回填报成失败。
        self.records = records;
        self.active_keys = None;
        self.bump_revision(None);
        match write_file_atomic(&self.wal_file, b"", AtomicWriteOptions::durable()) {
            Ok(()) => self.wal_ops = 0,
            Err(error) => {
                tracing::warn!("[matches] class backfill committed; WAL cleanup deferred: {error}");
                self.note_issue(
                    StoreIssueKind::PersistFailed,
                    None,
                    None,
                    None,
                    None,
                    Some(error.host_error()),
                );
            }
        }
        Ok(filled)
    }

    /// 按现行口径重判全部战绩的对手原型（活动集 + 归档）；`dry_run` 只计数、不改。
    ///
    /// - `rejudge` 返回 `None` 的记录原样不动，返回 `Some(新字段)` 的整字段替换，其它字段一概不改；
    /// - 归档平时只追加、不改写；这里是一次性迁移，整份原子重写：只重写字段有变化的行，坏行和没变的行
    ///   逐字节保留；之后作废归档缓存与索引；
    /// - 先写归档、再原子压缩快照。中途失败或退出时重跑一遍即可：同一份原型库，判定结果不变。
    ///
    /// 拒写时 `dry_run` 同样报错：调用方按试算结果先写备份包，拒写时备份了也改不成。
    ///
    /// # Errors
    /// 存储拒写（清空还原未完成 / WAL 认不出）、本次没能完整读入活动集
    /// （[`MatchStoreError::SnapshotIncomplete`]）、读归档失败或落盘失败。
    pub fn rejudge_opp_archetypes(
        &mut self,
        mut rejudge: impl FnMut(&MatchRecord) -> Option<Option<MatchOppArchetype>>,
        dry_run: bool,
    ) -> Result<ArchetypeRejudge, MatchStoreError> {
        self.ensure_writable()?;
        if self.snapshot_load_failed {
            return Err(MatchStoreError::SnapshotIncomplete);
        }
        let mut counts = ArchetypeRejudge::default();
        let mut apply = |rec: &mut MatchRecord, counts: &mut ArchetypeRejudge| -> bool {
            let Some(next) = rejudge(rec) else {
                return false;
            };
            counts.judged += 1;
            if rec.opp_archetype == next {
                return false;
            }
            counts.changed += 1;
            if rec.opp_archetype.is_some() && next.is_none() {
                counts.unidentified += 1;
            }
            rec.opp_archetype = next;
            true
        };
        let archive = match crate::fs::read_bytes_with_retry(&self.archive_file) {
            Ok(bytes) => bytes,
            Err(e) if crate::fs::is_not_found_error(&e) => Vec::new(),
            Err(e) => return Err(FsError::io("read", &self.archive_file, e).into()),
        };
        let mut archive_changed = false;
        let mut lines: Vec<Vec<u8>> = Vec::new();
        for raw in archive.split(|b| *b == b'\n') {
            let mut line = raw.to_vec();
            if let Some(mut rec) = parse_match_archive_line(raw) {
                if apply(&mut rec, &mut counts) {
                    line = serde_json::to_vec(&rec).map_err(FsError::json)?;
                    archive_changed = true;
                }
            }
            lines.push(line);
        }
        let mut records = self.records.clone();
        let mut changed_keys = Vec::new();
        for rec in &mut records {
            if apply(rec, &mut counts) {
                changed_keys.push(match_record_key(rec));
            }
        }
        if dry_run || counts.changed == 0 {
            return Ok(counts);
        }
        if archive_changed {
            write_file_atomic(
                &self.archive_file,
                &lines.join(&b'\n'),
                AtomicWriteOptions::durable(),
            )?;
            self.archive_cache = None;
            self.archive_index_cache = None;
            // 索引残留会在下次 archive_index() 时重建
            remove_file_logged(
                &match_archive_index_path(&self.archive_file),
                "[matches] 删除归档索引",
            );
        }
        if !changed_keys.is_empty() {
            let prev = std::mem::replace(&mut self.records, records);
            if let Err(e) = self.compact() {
                self.records = prev;
                return Err(e);
            }
        }
        // 对手原型不进身份载荷：键不变。归档行的改动没有活动集键可报，只能整体重置
        self.sync_active_keys(KeyEdit::Unchanged);
        self.bump_revision((!archive_changed).then_some(changed_keys));
        Ok(counts)
    }

    /// 「对手原型 × 我的卡组」对阵矩阵：范围与筛选同 [`MatchStore::summary`]，
    /// 卡组按牌表指纹合并（同 `byDeckList`）；分桶见 [`crate::archetypes::matrix`]。
    pub fn archetype_matrix(
        &mut self,
        filter: Option<&MatchFilter>,
        include_archived: bool,
        label_of: &dyn Fn(&str) -> Option<crate::archetypes::db::ArchetypeLabel>,
    ) -> crate::archetypes::matrix::ArchetypeMatrix {
        use crate::archetypes::matrix::{build_archetype_matrix, MatrixInput, MATRIX_MAX_DECKS};
        let tz = self.tz;
        let slots = self.scope(include_archived);
        let hits: Vec<Slot> = slots
            .into_iter()
            .filter(|s| {
                let r = self.slot_record(*s);
                hm_contract::game_type::archetype_names_apply(
                    r.game_type.as_deref(),
                    r.format_type.as_deref(),
                ) && matches_filter(r, filter, tz)
            })
            .collect();
        // 卡组键先算好（指纹记忆化要可变借用 self，分桶阶段只读借用）
        let mut keys: Vec<String> = Vec::with_capacity(hits.len());
        for slot in &hits {
            let (code, name) = {
                let r = self.slot_record(*slot);
                (
                    r.deck_code.clone().filter(|c| !c.is_empty()),
                    r.deck_name.clone().filter(|n| !n.is_empty()),
                )
            };
            keys.push(match (code, name) {
                (Some(code), _) => self.deck_list_fingerprint_memo(&code).unwrap_or(code),
                (None, Some(name)) => format!("name:{name}"),
                (None, None) => String::new(),
            });
        }
        let inputs: Vec<MatrixInput<'_>> = hits
            .iter()
            .zip(keys.iter())
            .map(|(slot, key)| MatrixInput {
                record: self.slot_record(*slot),
                deck_key: key.as_str(),
            })
            .collect();
        let mut out = build_archetype_matrix(&inputs, label_of, MATRIX_MAX_DECKS);
        out.scope = if include_archived { "all" } else { "active" }.to_string();
        out
    }

    /// 重放命中已有记录：新字段覆盖旧字段，但保留原 `sourceKey`、用户笔记与
    /// `ts` / `durationSec`（后两者原记录缺失时才取重放值）。完整合并结果无变化才不写 WAL
    /// （重复 catchup 不膨胀日志）；「无变化」不看卡库解析的卡名（[`same_record_ignoring_card_names`]）。
    pub(super) fn merge_replay_into(
        &mut self,
        index: usize,
        clean: &MatchRecord,
    ) -> Result<(), MatchStoreError> {
        let existing = self.records[index].clone();
        let mut merged = clean.clone();
        merged.source_key = existing.source_key.clone();
        // 时刻以先落库的那条为准（实时记录的 ts / 时长是墙钟直接算的，
        // 追赶重放只能靠日志时刻折日，错一个时区就会改写正确值）；原记录缺时长才由重放补
        merged.ts = existing.ts;
        if existing.duration_sec > 0 {
            merged.duration_sec = existing.duration_sec;
        }
        if existing.note.is_some() && clean.note.is_none() {
            merged.note = existing.note.clone();
        }
        // 重放那份没判出原型（或当时没有原型库）时，保留已有的（含离线回填的）
        if existing.opp_archetype.is_some() && clean.opp_archetype.is_none() {
            merged.opp_archetype = existing.opp_archetype.clone();
        }
        // 重放那份没认出英雄时保留已有的（职业回填靠它）
        if clean.my_hero.is_none() {
            merged.my_hero = existing.my_hero.clone();
        }
        if clean.opp_hero.is_none() {
            merged.opp_hero = existing.opp_hero.clone();
        }
        // 只差卡名语言（含随之而变的牌表顺序）也算相同：不写、已存记录原样保留
        if same_record_ignoring_card_names(&existing, &merged) {
            return Ok(());
        }
        // 同键重放确有字段不同才会走到这里（相同的上面已返回、不写 WAL）；记下是哪几项（只记字段名）
        tracing::info!(
            "[matches] 同键重放与已存记录不同，覆盖写一行 WAL：{}",
            identity_diff_fields(&existing, &merged).join(",")
        );
        self.append_wal(&WalOp::Append(Box::new(merged.clone())))?;
        self.records[index] = merged;
        // sourceKey 沿用原记录，键通常不变；照样按整条换过同步（新键只是拼一个字符串）
        self.sync_active_keys(KeyEdit::Replaced(index));
        self.bump_revision(Some(vec![
            match_record_key(&existing),
            match_record_key(&self.records[index]),
        ]));
        Ok(())
    }
}
