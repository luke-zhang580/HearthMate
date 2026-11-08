//! WP-4A（F1-03 / F1-09，PR-01 / 02 / 05）：原型库装配、旧战绩重判、本机历史索引、
//! 对阵矩阵与应用内刷新。
//!
//! 是 `stores` 的子模块（直接用 [`Stores`] 的私有字段与锁）。锁序照 `stores.rs` 模块头，
//! 本模块**不新增任何嵌套取锁**——每个操作都是「取一把 → 放 → 再取下一把」：
//!
//! | 操作 | 取锁顺序 |
//! | --- | --- |
//! | 重判 | `archetypes` 读锁里克隆一份原型表（放锁）→ MatchService 事务内：试算 → 备份包 → 改写归档与快照 |
//! | 历史索引 | MatchService 发布快照 → `archetypes` 写锁按单调修订号换上共享历史表 |
//! | 对阵矩阵 | 发布快照修订号 → `memo` 查（放锁）→ 未命中：`archetypes` 取名字表（放锁）→ MatchService 查询 → `memo` 存 |
//! | 刷新草稿 | CloudService 取具体请求副本 → **锁外出网** → 读写文件都不持锁 |
//! | 确认 / 撤销 | 锁外读写文件 → `archetypes` 写锁换库（只做 JSON 解析与编译，不做 IO） |

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::Arc;

use hm_contract::ipc::{
    ArchetypeRefreshApplied, ArchetypeRefreshReply, ArchetypeRefreshReport,
    ArchetypeRefreshReverted, IpcErrorCode,
};
use indexmap::IndexMap;
use serde_json::Value;

use hm_data::archetypes::classify::classify_opp_archetype;
use hm_data::archetypes::db::{ArchetypeDb, ArchetypeLabel, ArchetypeOrigin};
use hm_data::archetypes::draft::{
    build_refresh_draft, is_refresh_generated, library_digest, order_archetype_sources,
    ArchetypeRefreshDraft, CardLookup, DraftSlice, RefreshInput, DRAFT_FILE, LIBRARY_BACKUP_FILE,
    LIBRARY_FILE, REFRESH_TOP_N,
};
use hm_data::archetypes::matrix::{ArchetypeLibraryInfo, ArchetypeMatrix};
use hm_data::archetypes::refresh::{core_card_candidates, CoreCardCandidate};
use hm_data::data_files::JsonFile;
use hm_data::fs::restore::ARCHETYPE_REJUDGE_MARKER_FILE;
use hm_data::fs::{write_json_atomic, AtomicWriteOptions};
use hm_data::matches::filter::MatchFilter;
use hm_data::matches::ArchetypeRejudge;

use super::{StorePaths, Stores};

/// 刷新草稿里每个云端原型最多取几张核心卡候选（与旧 `npm run refresh-archetypes` 相同）。
const DRAFT_CORE_LIMIT: usize = 8;
/// 核心卡候选的最低平均每局携带份数（同上）。
const DRAFT_CORE_MIN_PER_GAME: f64 = 0.5;

/* ───────────────────────── 装配 ───────────────────────── */

/// 读一个 JSON 文件；读不了、不是合法 JSON 都按缺失处理（`read_json` 已各记一条 warn）。
fn read_json(path: &Path) -> Option<Value> {
    hm_data::data_files::read_json(path).value
}

/// 候选原型库文件（用户目录 → 随包；应用内刷新生成的旧文件不遮住更新的内置库）。
fn archetype_sources(paths: &StorePaths) -> Vec<(ArchetypeOrigin, Value)> {
    archetype_sources_read(paths).0
}

/// 同 [`archetype_sources`]，另带回用户目录那一份的读盘结论（读不了、不是合法 JSON、有损读；其中的 `value`
/// 已移进候选）。
fn archetype_sources_read(paths: &StorePaths) -> (Vec<(ArchetypeOrigin, Value)>, JsonFile) {
    let mut user = hm_data::data_files::read_json(&paths.user_data.join(LIBRARY_FILE));
    let bundled = read_json(&paths.bundled_data.join(LIBRARY_FILE));
    let sources = order_archetype_sources(user.value.take(), bundled);
    (sources, user)
}

/// 把候选装进一个原型库并标注来源；返回生效的那份原文（刷新以它为底）。
fn load_sources_into(db: &mut ArchetypeDb, sources: &[(ArchetypeOrigin, Value)]) -> Option<Value> {
    let values: Vec<Value> = sources.iter().map(|(_, v)| v.clone()).collect();
    let picked = db
        .load_from_values_indexed(&values)
        .and_then(|i| sources.get(i));
    db.set_origin(picked.map_or(ArchetypeOrigin::None, |(o, _)| *o));
    picked.map(|(_, v)| v.clone())
}

/// `Stores::open` 第 8 步：装配原型库（读盘在这里，进锁之前）；另带回用户目录那一份的读盘结论，
/// 读不了 / 不是合法 JSON / 有损读都要挂存档问题。
pub(super) fn load_archetype_db(paths: &StorePaths) -> (ArchetypeDb, JsonFile) {
    let (sources, user) = archetype_sources_read(paths);
    let mut db = ArchetypeDb::new();
    let _ = load_sources_into(&mut db, &sources);
    (db, user)
}

/// 当前生效的原型库原文（刷新草稿的底稿）；一个可用的都没有时 `None`。
fn effective_library(paths: &StorePaths) -> Option<Value> {
    let mut probe = ArchetypeDb::new();
    load_sources_into(&mut probe, &archetype_sources(paths))
}

/* ───────────────────────── Stores 上的入口 ───────────────────────── */

impl Stores {
    /// 新版卡库补得出的历史英雄职业：只认落库的英雄 ID，不用出牌或卡组猜职业。
    pub fn backfill_match_classes(&self) -> usize {
        let cards = self.cards_snapshot();
        let classes = self
            .matches()
            .missing_class_heroes()
            .into_iter()
            .filter_map(|hero| cards.class_of(&hero).map(|class| (hero, class)))
            .collect();
        let result = self.matches().backfill_classes(&classes);
        match result {
            Ok(0) => 0,
            Ok(count) => {
                self.bump_arena_matches_revision();
                tracing::info!("[matches] 历史英雄职业回填 {count} 条");
                count
            }
            Err(error) => {
                tracing::warn!("[matches] 历史英雄职业回填失败（保留原档，下次再试）：{error}");
                0
            }
        }
    }

    /// 重新装配原型库（刷新确认 / 撤销之后）：读盘在锁外，写锁里只做解析与编译；本机历史索引保留。
    pub fn reload_archetypes(&self) {
        let sources = archetype_sources(&self.paths);
        {
            let mut db = self.archetypes.write();
            let _ = load_sources_into(&mut db, &sources);
        }
        // 云分片的「原型库待更新」读的是库的补丁号：抬代际让分片记忆化失效
        self.revisions.bump_archetypes_revision();
    }

    /// 旧战绩按现行口径一次性重判对手原型（活动集 + 归档，见 `MatchStore::rejudge_opp_archetypes`）。
    ///
    /// 全部记录都判过才在用户目录写 [`ARCHETYPE_REJUDGE_MARKER_FILE`]（重判局数、改为未识别的局数、
    /// 备份包），有它就不再跑；失败、或待重投队列里还有没落库的局时不写，下次启动再判。
    /// 从备份恢复了战绩时换入那一步删掉它，恢复回来的记录同样按现行口径重判。
    pub fn rejudge_opp_archetypes_once(&self) -> Option<ArchetypeRejudge> {
        let marker = self.paths.user_data.join(ARCHETYPE_REJUDGE_MARKER_FILE);
        if marker.exists() {
            return None;
        }
        let db = ArchetypeDb::clone(&self.archetypes.read());
        if db.is_empty() {
            return None;
        }
        let now = crate::logging::now_ms();
        let iso = crate::logging::iso_ms(now);
        let run = match self
            .matches()
            .rejudge_archetypes(&db, env!("CARGO_PKG_VERSION"), &iso, now)
        {
            Ok(run) => run,
            Err(e) => {
                tracing::warn!("[archetypes] 旧战绩重判失败（下次启动再试）：{e}");
                return None;
            }
        };
        let counts = run.counts;
        if counts.changed > 0 {
            self.bump_arena_matches_revision();
        }
        tracing::info!(
            "[archetypes] 旧战绩按现行口径重判 {} 局：改动 {} 局，其中 {} 局改为未识别",
            counts.judged,
            counts.changed,
            counts.unidentified
        );
        if run.queued > 0 {
            tracing::info!(
                "[archetypes] 待重投队列里还有 {} 局没落库：先不记重判完成，下次启动再判",
                run.queued
            );
            return Some(counts);
        }
        let record = serde_json::json!({
            "at": iso,
            "judged": counts.judged,
            "changed": counts.changed,
            "unidentified": counts.unidentified,
            "backup": run.backup.map(|p| p.to_string_lossy().into_owned()),
        });
        if let Err(e) = write_json_atomic(&marker, &record, Some(2), AtomicWriteOptions::durable())
        {
            tracing::warn!("[archetypes] 重判记录写入失败：{e}");
        }
        Some(counts)
    }

    /// 本机历史索引（逐张推测用）过期就重建；返回是否重建了。
    ///
    /// 水位是战绩版本号：持久化线程每批投完、今日战绩回喂时顺带调，版本号没动就立刻返回。
    pub fn refresh_archetype_history(&self) -> bool {
        let snapshot = self.match_snapshot();
        let revision = snapshot.revision as i64;
        let mut db = self.archetypes.write();
        if db
            .history_revision()
            .is_some_and(|current| current >= revision)
        {
            return false;
        }
        db.set_history(Arc::clone(&snapshot.history), revision);
        true
    }

    /// `get-archetype-matrix` 的业务体：范围与筛选同战绩摘要，行名按当前原型库与界面语言解析。
    ///
    /// 记忆化（IR2-H-05 ④）：键 = 战绩存储修订号 + 原型库代际（换库会抬云数据代际）+ 筛选 + 范围 + 语言。
    /// 每局结束主窗都会重拉一次矩阵，旧实现每次全范围重算（勾「含归档」时扫 1 万条），且在 matches 锁内。
    pub fn archetype_matrix(
        &self,
        filter: &MatchFilter,
        include_archived: bool,
        lang: &str,
    ) -> ArchetypeMatrix {
        let short = archetype_lang(lang);
        let key = format!(
            "{}|{}|{}|{include_archived}|{short}",
            self.matches_revision(),
            self.revisions.archetypes_revision.load(Ordering::Relaxed),
            filter.cache_key(),
        );
        let cached = {
            let memo = self.memo.lock();
            memo.archetype_matrix
                .as_ref()
                .filter(|(k, _)| *k == key)
                .map(|(_, v)| v.clone())
        };
        if let Some(hit) = cached {
            return hit;
        }
        let (labels, library) = {
            let db = self.archetypes.read();
            let labels: HashMap<String, ArchetypeLabel> = db
                .all()
                .iter()
                .filter_map(|a| db.label_of(&a.id, short).map(|l| (a.id.clone(), l)))
                .collect();
            let library = ArchetypeLibraryInfo {
                origin: db.origin(),
                count: db.len() as i64,
                patch: db.patch_tag().map(str::to_owned),
            };
            (labels, library)
        };
        let mut out = self
            .matches()
            .archetype_matrix(filter, include_archived, &labels);
        out.library = Some(library);
        let mut memo = self.memo.lock();
        memo.archetype_matrix = Some((key, out.clone()));
        memo.archetype_matrix_builds += 1;
        out
    }

    /// 对阵矩阵真正重算的次数（IR2-H-05 回归）。
    #[cfg(test)]
    pub(crate) fn archetype_matrix_builds(&self) -> u64 {
        self.memo.lock().archetype_matrix_builds
    }
}

/// 界面语言 → 原型库名字语言（`zh*` 取中文名，其余取英文名）。
#[must_use]
pub fn archetype_lang(lang: &str) -> &'static str {
    if lang.to_ascii_lowercase().starts_with("zh") {
        "zh"
    } else {
        "en"
    }
}

/// 启动后台回填：阻塞线程里跑，补到了就抬战绩版本号（渲染层按版本号重拉，历史索引随之重建）。
pub fn spawn_archetype_backfill(stores: Arc<Stores>) {
    tauri::async_runtime::spawn_blocking(move || {
        let _ = stores.backfill_match_classes();
        let _ = stores.rejudge_opp_archetypes_once();
        let _ = stores.refresh_archetype_history();
    });
}

/// 当前构筑补丁（云统计拉到的上游版本串）；没有时按原型库照常判定。
fn current_patch(stores: &Stores) -> Option<String> {
    stores
        .cloud_snapshot()
        .state
        .upstream_constructed_patch
        .clone()
}

/* ───────────────────────── Tracker 桥用的判定 ───────────────────────── */

/// 结算写入战绩的判定（[`super::ArchetypeBridge`] 的 `classify_for_record`）。
pub(super) fn classify_for_record(
    stores: &Stores,
    klass: Option<&str>,
    played: &[String],
) -> Option<hm_core::types::MatchOppArchetype> {
    let patch = current_patch(stores);
    stores.with_archetypes(|db| classify_opp_archetype(db, klass, played, patch.as_deref()))
}

/// 实时匹配 + 逐张推测（[`super::ArchetypeBridge`] 的 `match_archetype`）。
pub(super) fn match_with_guess(
    stores: &Stores,
    klass: Option<&str>,
    played: &[String],
    lang: &str,
) -> Option<hm_core::tracker::ArchetypeHit> {
    let patch = current_patch(stores);
    let (hit, prediction) = stores.with_archetypes(|db| {
        let hit = db.match_archetype(klass, played, lang, patch.as_deref())?;
        let prediction = db.predict_cards(&hit.id, played);
        Some((hit, prediction))
    })?;
    let (guess, history_games) = prediction.map_or((Vec::new(), 0), |p| {
        (
            p.cards
                .into_iter()
                .map(|c| hm_core::tracker::ArchetypeGuessCard {
                    card_id: c.card_id,
                    prob: c.prob,
                    core: c.core,
                    seen: c.seen,
                })
                .collect(),
            i64::from(p.history_games),
        )
    });
    // 叫得出名字就是确定结论
    Some(hm_core::tracker::ArchetypeHit {
        name: hit.name,
        matched_count: hit.matched_count,
        core: hit
            .core
            .unwrap_or_default()
            .into_iter()
            .map(|c| hm_core::tracker::ArchetypeCoreCard {
                card_id: c.card_id,
                seen: c.seen,
            })
            .collect(),
        id: hit.id,
        cloud_id: hit.cloud_id,
        cloud_key: hit.cloud_key,
        guess,
        history_games,
    })
}

/* ───────────────────────── 应用内刷新（PR-01） ───────────────────────── */

fn fail(code: IpcErrorCode) -> ArchetypeRefreshReply {
    ArchetypeRefreshReply::failed(code)
}

/// 草稿 → 回给界面的报告（去掉整份候选库与 `_draft` / `_comment` 文件内标记，只留要看的）。
///
/// IR2-C-05：形状由契约类型 [`ArchetypeRefreshReport`] 定义（此前序列化整份草稿再删键，渲染层手写
/// `ArchetypeRefreshReportVM`）；逐字段构造，草稿加字段而报告没跟时这里不会悄悄多带。
fn draft_view(draft: &ArchetypeRefreshDraft) -> ArchetypeRefreshReply {
    ArchetypeRefreshReply::Report(ArchetypeRefreshReport {
        ok: true,
        draft_id: draft.draft_id.clone(),
        generated_at: draft.generated_at,
        source: draft.source.clone(),
        slice: draft.slice.clone(),
        base_patch: draft.base_patch.clone(),
        upstream_patch: draft.upstream_patch.clone(),
        local_count: draft.local_count,
        cloud_count: draft.cloud_count,
        report: draft.report.clone(),
        additions: draft.additions.clone(),
        skipped: draft.skipped.clone(),
        detail_failures: draft.detail_failures.clone(),
    })
}

/// `refresh-archetypes { action: "draft" }`：拉云端 → 生成草稿与差异报告 → 写 `archetypes.draft.json`。
///
/// **不改原型库**；云统计关着时直接返回 `cloudDisabled`、不发请求（D-11）。
pub fn refresh_archetypes_draft(stores: &Stores, now_ms: i64) -> ArchetypeRefreshReply {
    if !stores.cloud_snapshot().enabled {
        return fail(IpcErrorCode::CloudDisabled);
    }
    let cards = stores.cards_snapshot();
    if cards.count() == 0 {
        return fail(IpcErrorCode::CardsNotReady);
    }
    let http = stores.http();
    let query = match stores
        .cloud()
        .query_archetype_inputs(REFRESH_TOP_N, http.as_ref(), now_ms)
    {
        Err(_) => return fail(IpcErrorCode::CloudDisabled),
        Ok(None) => return fail(IpcErrorCode::FetchFailed),
        Ok(Some(query)) => query,
    };
    let inputs = query.inputs;
    let exists = |id: &str| cards.get(id).is_some();
    let class_of = |id: &str| cards.get(id).and_then(|c| c.card_class.clone());
    let name_of = |id: &str| cards.get(id).map(|c| c.name.clone());
    let candidates = |limit: usize| -> IndexMap<i64, Vec<CoreCardCandidate>> {
        inputs
            .details
            .iter()
            .map(|(id, rows)| {
                let games = inputs
                    .top
                    .iter()
                    .find(|a| a.id == *id)
                    .map_or(0.0, |a| a.total_games);
                (
                    *id,
                    core_card_candidates(rows, games, exists, limit, DRAFT_CORE_MIN_PER_GAME),
                )
            })
            .collect()
    };
    let cloud_cores = candidates(DRAFT_CORE_LIMIT);
    let cloud_lists: IndexMap<i64, Vec<String>> = candidates(usize::MAX)
        .into_iter()
        .map(|(id, cards)| (id, cards.into_iter().map(|c| c.id).collect()))
        .collect();
    let local = effective_library(&stores.paths).unwrap_or(Value::Null);
    let upstream = query.upstream_patch;
    let label = hm_data::matches::format_local_iso(now_ms, hm_data::clock::LocalTz::System);
    let slice = DraftSlice {
        format: inputs.format.clone(),
        rank: inputs.rank.clone(),
        time: inputs.time.clone(),
    };
    let draft = build_refresh_draft(
        &RefreshInput {
            local_json: &local,
            cloud_top: &inputs.top,
            cloud_cores: &cloud_cores,
            cloud_lists: &cloud_lists,
            detail_failures: &inputs.failed,
            slice: &slice,
            upstream_patch: upstream.as_deref(),
            generated_at: now_ms,
            generated_label: label.get(..10).unwrap_or(&label),
        },
        &CardLookup {
            exists: &exists,
            class_of: &class_of,
            name_of: &name_of,
        },
    );
    let path = stores.paths.user_data.join(DRAFT_FILE);
    if let Err(e) = write_json_atomic(&path, &draft, Some(2), AtomicWriteOptions::durable()) {
        tracing::warn!("[archetypes] 刷新草稿写入失败：{e}");
        return fail(IpcErrorCode::WriteFailed);
    }
    draft_view(&draft)
}

/// `refresh-archetypes { action: "apply", draftId }`：用户确认后把草稿里的候选库写成用户原型库。
///
/// `draftId` 必须与草稿文件、以及草稿里候选库重新算出的摘要都一致（界面看到的就是要写入的）。
/// 旧用户库的备份口径见 `back_up_user_library`；留底失败一律不写入。
pub fn apply_archetypes_draft(stores: &Stores, draft_id: &str) -> ArchetypeRefreshReply {
    let dir = &stores.paths.user_data;
    let draft_path = dir.join(DRAFT_FILE);
    let draft_text = match hm_data::data_files::read_text(&draft_path) {
        Ok(read) => read.map(|read| read.text),
        Err(e) => {
            tracing::warn!(
                "[stores] {} 读取失败，按缺失处理：{e}",
                draft_path.display()
            );
            None
        }
    };
    let Some(draft) =
        draft_text.and_then(|t| serde_json::from_str::<ArchetypeRefreshDraft>(&t).ok())
    else {
        return fail(IpcErrorCode::NoDraft);
    };
    if draft_id.is_empty()
        || draft.draft_id != draft_id
        || library_digest(&draft.library) != draft_id
    {
        return fail(IpcErrorCode::Stale);
    }
    let mut probe = ArchetypeDb::new();
    if !is_refresh_generated(&draft.library)
        || probe
            .load_from_values_indexed(std::slice::from_ref(&draft.library))
            .is_none()
    {
        return fail(IpcErrorCode::Invalid);
    }
    let lib_path = dir.join(LIBRARY_FILE);
    let bak_path = dir.join(LIBRARY_BACKUP_FILE);
    if let Err(e) = back_up_user_library(&lib_path, &bak_path) {
        tracing::warn!("[archetypes] 旧用户原型库留底失败，放弃写入：{e}");
        return fail(IpcErrorCode::WriteFailed);
    }
    if let Err(e) = write_json_atomic(
        &lib_path,
        &draft.library,
        Some(2),
        AtomicWriteOptions::durable(),
    ) {
        tracing::warn!("[archetypes] 写入原型库失败：{e}");
        return fail(IpcErrorCode::WriteFailed);
    }
    hm_data::fs::remove_file_logged(&draft_path, "[archetypes] 删除已应用的原型草稿");
    stores.reload_archetypes();
    ArchetypeRefreshReply::Applied(ArchetypeRefreshApplied {
        ok: true,
        added: draft.additions.len() as i64,
        count: probe.len() as i64,
    })
}

/// 确认刷新前给旧用户库留底（[`apply_archetypes_draft`]）；返回 `Err` 时不得覆盖用户库。
///
/// 手工放的库、读不出来的用户文件（手改写坏了）都复制成 `.bak`（撤销时还原它）；已是刷新生成的就保留
/// 更早那份备份；原本没有用户库时清掉陈旧的 `.bak`，否则撤销会还原它，而不是回到随包库。
fn back_up_user_library(lib_path: &Path, bak_path: &Path) -> std::io::Result<()> {
    match read_json(lib_path) {
        Some(current) if is_refresh_generated(&current) => return Ok(()),
        Some(_) => {}
        None if lib_path.try_exists()? => {}
        None => {
            return match std::fs::remove_file(bak_path) {
                Err(e) if !hm_data::fs::is_not_found_error(&e) => Err(e),
                _ => Ok(()),
            };
        }
    }
    std::fs::copy(lib_path, bak_path).map(|_| ())
}

/// `refresh-archetypes { action: "revert" }`：撤销应用内刷新（只动带刷新标记的用户库）。
///
/// 有 `.bak` 就还原它（刷新前手工放的库），没有就删掉用户库（回到随包库）。
pub fn revert_archetypes(stores: &Stores) -> ArchetypeRefreshReply {
    let dir = &stores.paths.user_data;
    let lib_path = dir.join(LIBRARY_FILE);
    let bak_path = dir.join(LIBRARY_BACKUP_FILE);
    if !read_json(&lib_path).is_some_and(|v| is_refresh_generated(&v)) {
        return fail(IpcErrorCode::NotRefreshed);
    }
    let result = if bak_path.exists() {
        hm_data::fs::rename_with_retry(&bak_path, &lib_path)
    } else {
        std::fs::remove_file(&lib_path)
    };
    if let Err(e) = result {
        tracing::warn!("[archetypes] 撤销刷新失败：{e}");
        return fail(IpcErrorCode::WriteFailed);
    }
    stores.reload_archetypes();
    let origin = stores.archetypes.read().origin();
    ArchetypeRefreshReply::Reverted(ArchetypeRefreshReverted { ok: true, origin })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stores::test_stores;
    use hm_data::archetypes::draft::REFRESH_SOURCE_MARK;
    use serde_json::json;

    /// 回包的线上 JSON（断言按渲染层看到的形状写）。
    fn wire(r: ArchetypeRefreshReply) -> Value {
        serde_json::to_value(r).expect("序列化回包")
    }

    fn match_rec(ts: i64, opp: &[&str]) -> Value {
        json!({
            "ts": ts,
            "sourceKey": format!("s-{ts}"),
            "gameType": "GT_RANKED",
            "formatType": "FT_STANDARD",
            "myClass": "MAGE",
            "oppClass": "DRUID",
            "result": "WON",
            "turns": 9,
            "durationSec": 300,
            "oppPlayed": opp.iter().map(|id| json!({ "cardId": id, "name": id, "count": 1 })).collect::<Vec<_>>(),
        })
    }

    /// 内置库（仓库 `data/archetypes.json`）里恩佐斯亡语德的两张招牌卡加一张普通核心牌。
    const DRUID_CORE: [&str; 3] = ["BE_017", "BE_852", "BE_861"];
    const DRUID_ID: &str = "druid-deathrattle-2610";

    #[test]
    fn boot_loads_bundled_library_and_marks_origin() {
        let dir = tempfile::tempdir().expect("临时目录");
        let stores = test_stores(dir.path());
        stores.with_archetypes(|db| {
            assert!(db.len() >= 12, "随包原型库");
            assert_eq!(db.origin(), ArchetypeOrigin::Bundled);
        });
    }

    #[test]
    fn rejudge_runs_once_with_a_backup_and_feeds_the_index() {
        let dir = tempfile::tempdir().expect("临时目录");
        let stores = test_stores(dir.path());
        for ts in 1..=3 {
            assert!(stores.on_match(&match_rec(ts, &DRUID_CORE), true).appended);
        }
        // 一局带旧标签、按现行口径判不出：重判后改记未识别
        let mut old = match_rec(4, &["BE_017"]);
        old["oppArchetype"] = json!({ "id": "druid-attack-2609", "confidence": 0.4 });
        assert!(stores.on_match(&old, true).appended);
        let rev = stores.matches_revision();
        let counts = stores.rejudge_opp_archetypes_once().expect("第一次要重判");
        assert_eq!(
            (counts.judged, counts.changed, counts.unidentified),
            (4, 4, 1)
        );
        assert!(stores.matches_revision() > rev, "有改动要抬版本号");
        stores.with_matches(|m| {
            for r in m.records() {
                if r.ts == 4 {
                    assert_eq!(r.opp_archetype, None, "判不出的改记未识别");
                    continue;
                }
                let a = r.opp_archetype.as_ref().expect("已重判");
                assert_eq!(a.id, DRUID_ID);
                assert_eq!(a.backfilled, Some(true));
            }
        });
        let marker: Value = serde_json::from_str(
            &std::fs::read_to_string(dir.path().join(ARCHETYPE_REJUDGE_MARKER_FILE))
                .expect("重判记录"),
        )
        .expect("JSON");
        assert_eq!(marker["judged"], json!(4));
        assert_eq!(marker["unidentified"], json!(1));
        let backup = std::path::PathBuf::from(marker["backup"].as_str().expect("备份包"));
        assert!(
            backup.join("manifest.json").is_file(),
            "改写前先写了标准备份包"
        );
        assert!(
            backup.join("matches.json").is_file() || backup.join("matches.json.wal").is_file(),
            "备份包带着战绩（刚落库的还在 WAL 里）"
        );
        assert!(
            stores.rejudge_opp_archetypes_once().is_none(),
            "已经重判过：不再跑"
        );
        assert!(stores.refresh_archetype_history());
        assert!(!stores.refresh_archetype_history(), "版本号没动不重建");
        let games = stores.with_archetypes(|db| db.history_of(DRUID_ID).map(|h| h.games));
        assert_eq!(games, Some(3));
        // 实时匹配带上逐张推测：当前补丁不知道时按原型库照常叫，已知补丁与原型库主版本不同时不叫
        let played: Vec<String> = DRUID_CORE[..2].iter().map(|s| (*s).to_string()).collect();
        assert_eq!(
            match_with_guess(&stores, Some("DRUID"), &played, "zh").map(|h| h.id),
            Some(DRUID_ID.to_owned())
        );
        stores.with_cloud_state_mut_for_test(|st| {
            st.upstream_constructed_patch = Some("38.0".to_string());
        });
        assert!(match_with_guess(&stores, Some("DRUID"), &played, "zh").is_none());
        assert!(classify_for_record(&stores, Some("DRUID"), &played).is_none());
        stores.with_cloud_state_mut_for_test(|st| {
            st.upstream_constructed_patch = Some("37.2".to_string());
        });
        let hit = match_with_guess(&stores, Some("DRUID"), &played, "zh").expect("命中亡语德");
        assert_eq!(hit.id, DRUID_ID);
        assert_eq!(hit.history_games, 3);
        let be_861 = hit
            .guess
            .iter()
            .find(|g| g.card_id == "BE_861")
            .expect("本机 3 局都出的核心牌");
        assert!(!be_861.seen);
        // (3 + 3 × 0.7) / (3 + 3) = 0.85：先验 0.7 被本机「每局都出」拉高
        assert_eq!(be_861.prob, 0.85);
        assert!(hit.guess.iter().any(|g| g.seen && g.card_id == "BE_017"));
        assert_eq!(
            classify_for_record(&stores, Some("DRUID"), &played)
                .map(|a| a.id)
                .as_deref(),
            Some(DRUID_ID),
            "结算判定与实时同口径"
        );
    }

    /// 判不出的旧标签：重判会改写它。
    fn old_label_rec(ts: i64) -> Value {
        let mut rec = match_rec(ts, &DRUID_CORE);
        rec["oppArchetype"] = json!({ "id": "druid-attack-2609", "confidence": 0.4 });
        rec
    }

    fn has_marker(dir: &Path) -> bool {
        dir.join(ARCHETYPE_REJUDGE_MARKER_FILE).exists()
    }

    #[test]
    fn rejudge_leaves_no_marker_when_the_snapshot_was_not_read() {
        let dir = tempfile::tempdir().expect("临时目录");
        let snapshot = dir.path().join("matches.json");
        std::fs::write(&snapshot, "{ 写坏了").expect("写坏快照");
        let stores = test_stores(dir.path());
        assert!(stores.rejudge_opp_archetypes_once().is_none());
        assert!(!has_marker(dir.path()), "没读全：不算重判过");
        drop(stores);

        std::fs::write(
            &snapshot,
            serde_json::to_string(&json!([old_label_rec(1)])).expect("json"),
        )
        .expect("快照修好了");
        let stores = test_stores(dir.path());
        let counts = stores.rejudge_opp_archetypes_once().expect("下次启动重判");
        assert_eq!(counts.changed, 1);
        assert!(has_marker(dir.path()));
    }

    #[test]
    fn rejudge_in_a_write_refused_store_writes_neither_backup_nor_marker() {
        let dir = tempfile::tempdir().expect("临时目录");
        let stores = test_stores(dir.path());
        assert!(stores.on_match(&old_label_rec(1), true).appended);
        stores.shutdown();
        drop(stores);
        let journal = dir.path().join("matches.clear-journal.json");
        std::fs::create_dir(&journal).expect("读不出的清空事务日志");

        let stores = test_stores(dir.path());
        assert!(stores.rejudge_opp_archetypes_once().is_none());
        assert!(!has_marker(dir.path()));
        assert!(
            hm_data::fs::backup::discover_backup_dirs(dir.path()).is_empty(),
            "拒写时不写备份包"
        );
        stores.shutdown();
        drop(stores);

        std::fs::remove_dir(&journal).expect("解除拒写");
        let stores = test_stores(dir.path());
        assert_eq!(
            stores.rejudge_opp_archetypes_once().map(|c| c.changed),
            Some(1)
        );
        assert!(has_marker(dir.path()));
    }

    #[test]
    fn rejudge_waits_for_the_redelivery_queue_before_writing_the_marker() {
        let dir = tempfile::tempdir().expect("临时目录");
        std::fs::write(
            dir.path().join("pending-matches.json"),
            serde_json::to_string(&json!({
                "v": 1,
                "pending": [{
                    "record": old_label_rec(1),
                    "context": { "catchup": false },
                    "attempts": 1
                }],
                "failed": []
            }))
            .expect("json"),
        )
        .expect("上次退出时没落库的一局");
        let stores = test_stores(dir.path());
        assert!(stores.rejudge_opp_archetypes_once().is_some());
        assert!(!has_marker(dir.path()), "队列里那局还没判");

        assert_eq!(stores.replay_pending_matches(), 1);
        let counts = stores.rejudge_opp_archetypes_once().expect("重投之后再判");
        assert_eq!(counts.changed, 1);
        assert!(has_marker(dir.path()));
        stores.with_matches(|m| {
            assert_eq!(
                m.records()[0].opp_archetype.as_ref().map(|a| a.id.as_str()),
                Some(DRUID_ID)
            );
        });
    }

    #[test]
    fn restoring_matches_from_a_backup_rejudges_them_again() {
        use hm_data::fs::restore::{apply_pending_restore, prepare_restore, stage_restore};
        let dir = tempfile::tempdir().expect("临时目录");
        let stores = test_stores(dir.path());
        assert!(stores.on_match(&old_label_rec(1), true).appended);
        stores.rejudge_opp_archetypes_once().expect("第一次重判");
        let marker: Value = serde_json::from_str(
            &std::fs::read_to_string(dir.path().join(ARCHETYPE_REJUDGE_MARKER_FILE))
                .expect("重判记录"),
        )
        .expect("JSON");
        let backup = std::path::PathBuf::from(marker["backup"].as_str().expect("重判前备份包"));
        let prepared = prepare_restore(
            &hm_data::fs::backup::BACKUP_USER_DATA_FILES,
            &backup,
            dir.path(),
            &hm_data::restore_checks::body_checkers(),
        )
        .expect("校验")
        .expect("有内容");
        stage_restore(prepared).expect("暂存");
        stores.shutdown();
        drop(stores);

        assert!(matches!(
            apply_pending_restore(dir.path()).expect("换入"),
            hm_data::fs::restore::RestoreOutcome::Applied { .. }
        ));
        assert!(!has_marker(dir.path()), "换回了战绩：重判记录作废");
        let stores = test_stores(dir.path());
        let counts = stores.rejudge_opp_archetypes_once().expect("恢复后重判");
        assert_eq!(counts.changed, 1, "换回来的旧标签按现行口径改写");
        assert!(has_marker(dir.path()));
    }

    #[test]
    fn matrix_resolves_names_by_language() {
        let dir = tempfile::tempdir().expect("临时目录");
        let stores = test_stores(dir.path());
        assert!(stores.on_match(&match_rec(1, &DRUID_CORE), true).appended);
        assert!(stores.on_match(&match_rec(2, &["X"]), true).appended);
        stores.rejudge_opp_archetypes_once();
        let zh = stores.archetype_matrix(&MatchFilter::default(), false, "zh-CN");
        assert_eq!(zh.total, 2);
        assert_eq!(zh.identified, 1);
        assert_eq!(zh.rows[0].id, DRUID_ID);
        assert!(zh.rows[0].name.contains('德'), "{}", zh.rows[0].name);
        assert_eq!(zh.rows[1].id, "", "未识别");
        let library = zh.library.expect("库信息");
        assert_eq!(library.origin, ArchetypeOrigin::Bundled);
        assert!(library.count >= 12);
        let en = stores.archetype_matrix(&MatchFilter::default(), false, "en-US");
        assert_eq!(en.rows[0].name, "N'Zoth Deathrattle Druid");
    }

    /// IR2-H-05 ④：对阵矩阵按（战绩修订号、原型库代际、筛选、范围、语言）记忆化——连续两次同参不重算；
    /// 落一局、换语言、换范围各重算一次。旧实现每次全范围重算。
    #[test]
    fn matrix_is_memoized_until_matches_or_params_change() {
        let dir = tempfile::tempdir().expect("临时目录");
        let stores = test_stores(dir.path());
        assert!(stores.on_match(&match_rec(1, &DRUID_CORE), true).appended);
        let filter = MatchFilter::default();
        let first = stores.archetype_matrix(&filter, false, "zh-CN");
        let again = stores.archetype_matrix(&filter, false, "zh-CN");
        assert_eq!(first, again);
        assert_eq!(stores.archetype_matrix_builds(), 1, "同参第二次不重算");
        assert!(stores.on_match(&match_rec(2, &["X"]), true).appended);
        let after = stores.archetype_matrix(&filter, false, "zh-CN");
        assert_eq!(after.total, 2, "落库后是新数据");
        assert_eq!(stores.archetype_matrix_builds(), 2);
        let _ = stores.archetype_matrix(&filter, false, "en-US");
        assert_eq!(stores.archetype_matrix_builds(), 3, "换语言重算");
        let _ = stores.archetype_matrix(&filter, true, "en-US");
        assert_eq!(stores.archetype_matrix_builds(), 4, "换范围重算");
        let _ = stores.archetype_matrix(&filter, true, "en-US");
        assert_eq!(stores.archetype_matrix_builds(), 4);
    }

    /// 一份刷新草稿：在 `base` 末尾追加一个云端原型，带刷新标记。
    fn refresh_draft(base: &Value, local_count: i64) -> ArchetypeRefreshDraft {
        let mut library = base.clone();
        library["_source"] = json!(REFRESH_SOURCE_MARK);
        if let Some(list) = library["archetypes"].as_array_mut() {
            list.push(json!({
                "id": "new-cloud9",
                "klass": "HUNTER",
                "name": { "zh": "New", "en": "New" },
                "cloudId": 9,
                "coreCards": ["TIME_600", "TIME_601"],
                "minMatches": 2
            }));
        }
        ArchetypeRefreshDraft {
            draft: true,
            comment: String::new(),
            draft_id: library_digest(&library),
            generated_at: 1,
            source: "Firestone".into(),
            slice: DraftSlice::default(),
            base_patch: None,
            upstream_patch: None,
            local_count,
            cloud_count: 1,
            report: Default::default(),
            additions: Vec::new(),
            skipped: Vec::new(),
            detail_failures: Vec::new(),
            library,
        }
    }

    fn write_draft(user_data: &Path, draft: &ArchetypeRefreshDraft) -> std::path::PathBuf {
        let path = user_data.join(DRAFT_FILE);
        write_json_atomic(&path, draft, Some(2), AtomicWriteOptions::durable()).expect("写草稿");
        path
    }

    /// TD-E-06：用户原型库读不出来（手改写坏了）时同样先留底；留底失败就放弃写入，原文件原样留着。
    #[test]
    fn apply_keeps_an_unreadable_user_library_when_its_backup_fails() {
        let dir = tempfile::tempdir().expect("临时目录");
        let stores = test_stores(dir.path());
        let draft = refresh_draft(&effective_library(&stores.paths).expect("随包库"), 0);
        let draft_path = write_draft(dir.path(), &draft);
        let lib_path = dir.path().join(LIBRARY_FILE);
        let bak_path = dir.path().join(LIBRARY_BACKUP_FILE);
        std::fs::write(&lib_path, "{ 写坏了").expect("写坏用户库");
        // `.bak` 的位置被目录占着：复制必失败
        std::fs::create_dir(&bak_path).expect("占位目录");

        let out = wire(apply_archetypes_draft(&stores, &draft.draft_id));
        assert_eq!(out["error"], json!("writeFailed"), "{out}");
        assert_eq!(
            std::fs::read_to_string(&lib_path).expect("读用户库"),
            "{ 写坏了",
            "留底失败不覆盖"
        );
        assert!(draft_path.exists(), "草稿留着，挪开占位后还能再确认");

        std::fs::remove_dir(&bak_path).expect("挪开占位");
        let out = wire(apply_archetypes_draft(&stores, &draft.draft_id));
        assert_eq!(out["ok"], json!(true), "{out}");
        assert_eq!(
            std::fs::read_to_string(&bak_path).expect("读备份"),
            "{ 写坏了",
            "先留底再覆盖"
        );
    }

    /// TD-E-06：原本没有用户库时要清掉陈旧的 `.bak`（否则撤销会还原它）；清不掉就放弃写入。
    #[test]
    fn apply_gives_up_when_a_stale_backup_cannot_be_removed() {
        let dir = tempfile::tempdir().expect("临时目录");
        let stores = test_stores(dir.path());
        let draft = refresh_draft(&effective_library(&stores.paths).expect("随包库"), 0);
        let draft_path = write_draft(dir.path(), &draft);
        let bak_path = dir.path().join(LIBRARY_BACKUP_FILE);
        std::fs::create_dir(&bak_path).expect("删不掉的 .bak");
        std::fs::write(bak_path.join("x"), "x").expect("占位");

        let out = wire(apply_archetypes_draft(&stores, &draft.draft_id));
        assert_eq!(out["error"], json!("writeFailed"), "{out}");
        assert!(!dir.path().join(LIBRARY_FILE).exists(), "没写用户库");
        assert!(draft_path.exists());
        assert_eq!(
            stores.with_archetypes(ArchetypeDb::origin),
            ArchetypeOrigin::Bundled
        );
    }

    /// 草稿文件 → 确认 → 撤销的整条文件路径（云端那一段在 hm-data 单测里用桩测）。
    #[test]
    fn apply_and_revert_round_trip() {
        let dir = tempfile::tempdir().expect("临时目录");
        let stores = test_stores(dir.path());
        let before = stores.with_archetypes(ArchetypeDb::len);
        // 手工放过一份用户库：确认后应备份、撤销后还原
        let manual = effective_library(&stores.paths).expect("随包库");
        std::fs::write(
            dir.path().join(LIBRARY_FILE),
            serde_json::to_string(&manual).expect("json"),
        )
        .expect("写手工库");
        stores.reload_archetypes();
        assert_eq!(
            stores.with_archetypes(ArchetypeDb::origin),
            ArchetypeOrigin::User
        );

        let draft = refresh_draft(&manual, before as i64);
        let draft_path = write_draft(dir.path(), &draft);

        // 摘要对不上：拒绝，什么都不写
        assert_eq!(
            wire(apply_archetypes_draft(&stores, "deadbeef"))["error"],
            json!("stale")
        );
        assert!(draft_path.exists());
        assert_eq!(stores.with_archetypes(ArchetypeDb::len), before);

        // 确认：写入用户库、手工库留底、草稿删掉、内存库换新
        let out = wire(apply_archetypes_draft(&stores, &draft.draft_id));
        assert_eq!(out["ok"], json!(true), "{out}");
        assert_eq!(out["added"], json!(0), "草稿 additions 为空：{out}");
        assert_eq!(out["count"], json!(before + 1), "{out}");
        assert!(!draft_path.exists());
        assert!(dir.path().join(LIBRARY_BACKUP_FILE).exists(), "手工库备份");
        assert_eq!(stores.with_archetypes(ArchetypeDb::len), before + 1);
        assert_eq!(
            stores.with_archetypes(ArchetypeDb::origin),
            ArchetypeOrigin::Refreshed
        );
        assert_eq!(
            wire(apply_archetypes_draft(&stores, &draft.draft_id))["error"],
            json!("noDraft"),
            "草稿用过即删"
        );

        // 撤销：还原手工库
        let out = wire(revert_archetypes(&stores));
        assert_eq!(out["ok"], json!(true), "{out}");
        assert_eq!(out["origin"], json!("user"));
        assert_eq!(stores.with_archetypes(ArchetypeDb::len), before);
        assert!(!dir.path().join(LIBRARY_BACKUP_FILE).exists());
        // 手工库不是刷新生成的：不许撤销
        assert_eq!(
            wire(revert_archetypes(&stores))["error"],
            json!("notRefreshed")
        );
    }

    #[test]
    fn draft_is_refused_when_cloud_stats_are_off() {
        let dir = tempfile::tempdir().expect("临时目录");
        let stores = test_stores(dir.path());
        // 云统计开关以设置为准；这里显式关掉
        stores.apply_cloud_settings(&crate::stores::SettingsSnapshot {
            cloud_stats_enabled: false,
            ..crate::stores::SettingsSnapshot::default()
        });
        let out = wire(refresh_archetypes_draft(&stores, 1));
        assert_eq!(out, json!({ "ok": false, "error": "cloudDisabled" }));
        assert!(!dir.path().join(DRAFT_FILE).exists(), "关着就不产草稿");
    }

    /// IR2-C-05：草稿报告按契约类型逐字段构造——键集与「序列化整份草稿、删 library / _draft /
    /// _comment、补 ok」的旧口径相同（线上字节不变），且不含候选库本体。
    #[test]
    fn draft_view_matches_the_old_hand_built_shape() {
        let draft = ArchetypeRefreshDraft {
            draft: true,
            comment: "c".into(),
            draft_id: "abc".into(),
            generated_at: 7,
            source: "Firestone".into(),
            slice: hm_data::archetypes::draft::DraftSlice {
                format: "standard".into(),
                rank: "all".into(),
                time: "past-7".into(),
            },
            base_patch: Some("36.4".into()),
            upstream_patch: None,
            local_count: 3,
            cloud_count: 5,
            report: Default::default(),
            additions: Vec::new(),
            skipped: Vec::new(),
            detail_failures: vec![9],
            library: json!({ "archetypes": [] }),
        };
        let mut old = serde_json::to_value(&draft).expect("序列化草稿");
        if let Some(o) = old.as_object_mut() {
            o.remove("library");
            o.remove("_draft");
            o.remove("_comment");
            o.insert("ok".to_string(), json!(true));
        }
        assert_eq!(wire(draft_view(&draft)), old);
    }
}
