//! 引擎产出到领域存储的宿主接线。FIFO 队列在 [`crate::engine_persist`]；
//! actor 内取走并入队，落盘与战绩派生回喂在引擎线程之外执行。

use crate::context::AppContext;
use crate::engine::{CollectionSync, EngineDrain};
pub use crate::engine_persist::{persistable_matches, DrainPersister, PersistEvent, PersistJob};
use tauri::Manager as _;

/* ─────────────────── 引擎 → 存储的落库链 ─────────────────── */

// 落库编排：取走 + 入队（[`drain_engine`]）、投递本体（[`deliver_drain`]）、
// 排空等待（[`flush_drains`]）、今日战绩回喂（[`sync_session_rows`]）。与上面的持久化线程是同一条落库链的两半，
// 只向下依赖 context / engine / engine_persist / stores / arena_mem_deck / bus / supervise。持久化线程的装配
// （`spawn_drain_persister`）与系统通知要碰窗口与通知（服务层），属启动装配，留在 app。

/// 把引擎攒下的产出投进数据层（战绩、竞技场事件、竞技场开局码、内存牌集四条合在一处）。
///
/// **必须在 [`AppContext::with`] 的闭包之外调**。actor 在同一个命令内取走产出并
/// 送进 [`DrainPersister`]，因此 watcher / 定时器 / replay 的落库顺序等于取走顺序。
/// 真正投递在单一持久化线程上 FIFO 执行；投完仅提交派生快照，不同步等待 actor。
///
/// 顺序是有意的（每份 drain 内）：
///
/// 1. **战绩落库**先于一切（`Stores::on_match` 内部还有一层顺序约束：先提交战绩、再应用竞技场派生）；
///    好友局按「记录好友对战」过滤（不落库、不进重试队列，但照常广播）；
///    落库前叠内存帧的 `bgRating` / `rank`，缺分的近期对局挂侧车补录队列、后续帧补写；
/// 2. 竞技场事件（含 contains 静默窗）；追赶期积压的按块续投，每块同样「锁内取走 + 入队」；
/// 3. Decks.log 的竞技场开局码绑定（卡库就绪后 dbfId → cardId 才查得到，故还要 flush 一轮）；
/// 4. 内存侧的权威牌集；
/// 5. 今日战绩切片回喂引擎（`session` VM 的输入）。
///
/// 返回「调用方是否该立刻广播」：交给持久化线程后恒为 `false`（它投完自己广播）；
/// 持久化线程不在（单测 / 启动失败）时退回同步投递，返回是否有数据变化。
///
/// 对 `R: Runtime` 泛型，MockRuntime 下可以直接驱动（`wiring_tests` 的并发取走用例）。
pub fn drain_engine<R: tauri::Runtime>(app: &tauri::AppHandle<R>) -> bool {
    let Some(ctx) = app.try_state::<AppContext>() else {
        return false;
    };
    // 每一份都在同一个 actor 命令内取走并入队；持久化线程不在（测试 / 启动失败）时
    // 取走与同步投递同样在这一个命令内完成
    let persister = app.try_state::<DrainPersister>().map(|p| p.inner().clone());
    let _serial = ctx.persist_fallback();
    deliver_fallback(&ctx, ctx.engine().drain_to(persister))
}

/// 清除等写作业与 actor 既有产出共享 FIFO。调用方在阻塞线程执行；正常队列只等入队。
pub(crate) fn persist_after_drain(
    ctx: &AppContext,
    persister: Option<DrainPersister>,
    job: PersistJob,
) -> bool {
    let _serial = ctx.persist_fallback();
    let Some((drains, job)) = ctx.engine().persist_after_drain(persister, job) else {
        return false;
    };
    let changed = deliver_fallback(ctx, drains);
    job() | changed
}

/// 在 actor 命令序列中截断清除边界，再由原持久化 FIFO 执行备份和清除。
/// 回包前发布新的会话 / 历史派生输入；不依赖 FIFO 暂时空闲时才执行的 after。
pub(crate) async fn clear_matches<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
) -> hm_data::matches::clear::ClearMatchesResult {
    use hm_data::matches::clear::{ClearMatchesError, ClearMatchesResult};
    let failed = || ClearMatchesResult::failed(ClearMatchesError::Write);
    let Some(ctx) = app.try_state::<AppContext>() else {
        return failed();
    };
    let stores = ctx.stores();
    let (reply, receive) = tokio::sync::oneshot::channel();
    let handle = app.clone();
    let job: PersistJob = Box::new(move || {
        let out = stores.clear_matches();
        let changed = out.ok;
        if changed {
            if let Some(ctx) = handle.try_state::<AppContext>() {
                sync_session_rows(&ctx, &stores);
            }
            crate::bus::broadcast(&handle);
        }
        let _ = reply.send(out);
        changed
    });
    let target = app.try_state::<DrainPersister>().map(|p| p.inner().clone());
    let handle = app.clone();
    crate::supervise::blocking_logged("[matches] 清除战绩", move || {
        if let Some(ctx) = handle.try_state::<AppContext>() {
            persist_after_drain(&ctx, target, job);
        }
    })
    .await;
    receive.await.unwrap_or_else(|_| failed())
}

pub(crate) fn deliver_fallback(ctx: &AppContext, drains: Vec<EngineDrain>) -> bool {
    if drains.is_empty() {
        return false;
    }
    let stores = ctx.stores();
    let mut changed = false;
    for drain in &drains {
        changed |= deliver_drain(&stores, drain);
    }
    changed | sync_session_rows(ctx, &stores)
}

/// 等持久化线程把此刻之前入队的 drain 全部投完（`--replay` dump 前、退出前）。
pub fn flush_drains<R: tauri::Runtime>(app: &tauri::AppHandle<R>, timeout: std::time::Duration) {
    use crate::engine_persist::{FlushError, FlushReport};
    if let Some(p) = app.try_state::<DrainPersister>() {
        match p.flush_report(timeout) {
            Ok(report) if report != FlushReport::default() => tracing::warn!(
                deliver_panics = report.deliver_panics,
                job_panics = report.job_panics,
                after_panics = report.after_panics,
                after_pending = report.after_pending,
                "[drain] 已到达持久化屏障，本次线程运行的前序工作曾失败；排空不等于全部保存成功"
            ),
            Ok(_) => {}
            Err(FlushError::AdmissionTimedOut) => {
                tracing::warn!("[drain] 持久化屏障入队超时（{timeout:?}），尚未入队");
            }
            Err(FlushError::CompletionTimedOut) => {
                tracing::warn!("[drain] 等待已入队的持久化屏障超时（{timeout:?}），收尾仍可能继续");
            }
            Err(FlushError::Disconnected) => {
                tracing::warn!("[drain] 持久化线程已断开，未取得屏障收据");
            }
        }
    }
}

/// [`drain_engine`] 的前四步（无 `Ctx`、无 `AppHandle`，便于端到端测试直接调）。
///
/// 返回是否有数据变化。
#[must_use]
pub fn deliver_drain(stores: &crate::stores::Stores, drain: &crate::engine::EngineDrain) -> bool {
    use hm_data::matches::pending::{enrich_match_from_sidecar, sidecar_enrich_allowed};
    let mut changed = false;
    let now = hm_data::clock::system_now_ms();
    let mem = drain.mem.as_ref();

    // 1. 战绩落库
    for (rec, catchup) in &drain.matches {
        // 好友挑战按设置过滤：不落库、不进重试队列，
        // 但仍要广播——对局内记牌与结果展示不受影响
        if !hm_core::tracker::model::should_persist_match(
            rec.game_type.as_deref(),
            !drain.skip_friendly_matches,
        ) {
            changed = true;
            continue;
        }
        // 落库前叠内存帧的 MMR / 段位；
        // 追赶重放的旧对局不叠「此刻」的分数（见 `sidecar_enrich_allowed`）
        let mut rec = rec.clone();
        if let Some(m) = mem.filter(|_| sidecar_enrich_allowed(rec.ts, now, *catchup)) {
            // Duo 局取 Duo 分（内存里是两个字段）
            let rating = hm_data::matches::pending::bg_rating_for(
                hm_data::matches::pending::sidecar_enrich_kind(rec.game_type.as_deref()),
                m.bg_rating,
                m.bg_duos_rating,
            );
            enrich_match_from_sidecar(&mut rec, rating, m.rank_detail.as_ref());
        }
        // 调度建议快照（起手逐张的「建议留 / 换」）；追赶重放的旧对局
        // 不叠「此刻」的 meta（此刻的卡组 / 切片不是那一局的，同上面的侧车口径）
        if !*catchup {
            stores.attach_mulligan_advice(&mut rec);
        }
        match serde_json::to_value(&rec) {
            Ok(v) => {
                let landed = stores.on_match(&v, *catchup);
                changed |= landed.appended || landed.queued || landed.failed;
            }
            // 结构上不可能（MatchRecord 全是可序列化字段），但不值得为它 panic
            Err(e) => tracing::error!("[matches] 战绩序列化失败，本条丢弃：{e}"),
        }
    }

    // 1.5 侧车补录队列：本帧读到了 MMR / 段位就补写先前缺分的近期对局
    // 时刻现取：上面刚登记的条目带的是登记那一刻，早于它的 `now` 会被补录窗口当成「未来」丢掉
    if let Some(m) = mem {
        changed |= stores.apply_pending_sidecar_enrichment(
            m.bg_rating,
            m.bg_duos_rating,
            m.rank_detail.as_ref(),
            m.scene,
            hm_data::clock::system_now_ms(),
        );
    }

    // 2. 竞技场事件。Pick 前按当拍内存帧设礼包面卡映射：
    //    提交传说团队面卡时带上子卡；候选不是整三张就清空，免得陈旧映射串到别的轮次。
    //    传说组那一步要等下一张普通选牌才结算，那时当拍映射已是普通候选：由存储侧退回本轮最近一次见到的
    //    传说组候选 / 本机「传说 → 组卡」表（真机缺陷 #13，`ArenaStore::commit_legendary_browse`）
    for (ev, catchup) in &drain.arena_events {
        if matches!(ev, hm_core::log::arena::ArenaEvent::Pick { .. }) {
            stores.set_arena_package_members(crate::stores::arena_package_members(
                mem.and_then(|m| m.arena_choices.as_deref()),
                mem.and_then(|m| m.arena_packages.as_deref()),
            ));
        }
        changed |= stores.on_arena_event(ev, *catchup);
    }

    // 2.5 本机「传说 → 组卡」表：本拍内存候选里的传说组都记下来。
    //     只学不广播：表只在对局里给对手提示用，选秀期间不改任何可见内容
    if let Some(m) = mem {
        stores.learn_arena_packages(m);
    }

    // 3. 竞技场开局码（`Decks.log` 的 queue 块里只有 arena 那一种算数）
    for b in &drain.deck_blocks {
        if b.queue_kind == Some(hm_core::log::decks::QueueKind::Arena) {
            changed |= stores.bind_arena_queue_deck(&b.deck_id, &b.code);
        }
    }
    for sync in &drain.collection_sync {
        changed |= sync_collection(stores, sync);
    }

    // 4. 内存侧车的权威牌集 / 模式回写
    if let Some(draft) = drain.memory_deck.as_ref() {
        changed |= crate::arena_mem_deck::apply_memory_arena_deck(
            stores,
            draft,
            mem.and_then(|m| m.scene),
            hm_data::clock::system_now_ms(),
        );
    }

    // 5. 本局 Power.log 片段：新文件 `<userData>/replays/`，同键已存在（追赶重放）
    //    不重写；写盘失败不影响战绩与广播，记进失败计数，日志断点据此停在原地，重启后重放补写
    if !drain.snippets.is_empty() {
        let user_data = &stores.paths().user_data;
        let dir = hm_data::matches::snippet::snippet_dir(user_data);
        for snippet in &drain.snippets {
            if !stores.replay_capture_enabled() {
                break;
            }
            if let Err(e) = hm_data::matches::snippet::save_snippet(&dir, snippet) {
                tracing::warn!("[replay] 片段写盘失败（{}）：{e}", snippet.source_key);
                note_snippet_write_failure(user_data);
            }
        }
    }
    changed
}

fn sync_collection(stores: &crate::stores::Stores, sync: &CollectionSync) -> bool {
    let deleted = match sync {
        CollectionSync::Saved(_) => std::collections::HashSet::new(),
        CollectionSync::Left { session, .. } => collection_deletions(session),
    };
    let decks = match sync {
        CollectionSync::Saved(deck) => std::slice::from_ref(deck),
        CollectionSync::Left { decks, .. } => decks,
    };
    let cards = stores.cards_snapshot();
    let mut changed = false;
    for deck in decks {
        let Some(id) = deck.collection_id() else {
            continue;
        };
        if deleted.contains(&id) {
            continue;
        }
        let Ok(def) = hm_core::deckstring::decode_deckstring(&deck.code) else {
            continue;
        };
        if def.cards.is_empty() {
            continue;
        }
        let klass = def
            .heroes
            .first()
            .and_then(|dbf| cards.get_by_dbf(*dbf))
            .and_then(|hero| hero.card_class.clone());
        match stores
            .with_deck_lib_mut(|lib| lib.sync_collection_deck(id, &deck.name, &deck.code, klass))
        {
            Ok(written) => changed |= written,
            Err(error) => tracing::warn!("[decklib] 收藏卡组 {id} 同步失败：{error}"),
        }
    }
    changed
}

/// 单个会话目录的 `Net.log` 增量删除游标：记录已消费偏移、头部 1 KiB 指纹和累计删除 ID。
/// 文件被截断或替换（长度缩短或头部变化）时自动归零重扫；支持超过 8 MiB 的长会话。
#[derive(Default)]
struct NetDeletionCursor {
    offset: u64,
    head_sample: Vec<u8>,
    deleted: std::collections::HashSet<u64>,
}

const NET_LOG_HEAD_SAMPLE_BYTES: usize = 1024;
/// 单次增量扫描保护上限（128 MiB），避免异常损坏文件阻塞落库线程；触顶时记日志。
const NET_LOG_SCAN_CAP_BYTES: u64 = 128 * 1024 * 1024;

static NET_DELETION_CURSORS: std::sync::LazyLock<
    std::sync::Mutex<std::collections::HashMap<std::path::PathBuf, NetDeletionCursor>>,
> = std::sync::LazyLock::new(Default::default);

fn parse_delete_deck_line(line: &[u8]) -> Option<u64> {
    let text = std::str::from_utf8(line)
        .ok()?
        .trim_end_matches(['\r', '\n']);
    let (_, body) = hm_core::log::time::split_log_line(text)?;
    body.strip_prefix("Network.DeleteDeck ")?
        .trim()
        .parse()
        .ok()
}

fn collection_deletions(session: &str) -> std::collections::HashSet<u64> {
    use std::io::{BufRead as _, BufReader, Read as _, Seek as _, SeekFrom};

    if session.is_empty() {
        return Default::default();
    }
    let path = std::path::Path::new(session).join("Net.log");
    let Ok(mut file) = std::fs::File::open(&path) else {
        return Default::default();
    };
    let file_len = file.metadata().map(|m| m.len()).unwrap_or(0);
    let head_len = (file_len as usize).min(NET_LOG_HEAD_SAMPLE_BYTES);
    let mut head_sample = vec![0u8; head_len];
    if head_len > 0 && file.read_exact(&mut head_sample).is_err() {
        return Default::default();
    }

    let mut map = NET_DELETION_CURSORS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let cursor = map.entry(path.clone()).or_default();
    let head_changed = cursor.offset > 0
        && (cursor.head_sample.len() > head_sample.len()
            || !head_sample.starts_with(&cursor.head_sample));
    if file_len < cursor.offset || head_changed {
        cursor.offset = 0;
        cursor.deleted.clear();
        cursor.head_sample.clear();
    }
    if cursor.head_sample.len() < head_sample.len() {
        cursor.head_sample = head_sample;
    }

    let mut result = cursor.deleted.clone();
    if file.seek(SeekFrom::Start(cursor.offset)).is_err() {
        return result;
    }
    let mut reader = BufReader::new(file.take(NET_LOG_SCAN_CAP_BYTES));
    let mut line = Vec::new();
    let mut scanned = 0u64;
    loop {
        line.clear();
        match reader.read_until(b'\n', &mut line) {
            Ok(0) => break,
            Ok(n) => {
                scanned += n as u64;
                let ended_with_nl = line.ends_with(b"\n");
                if let Some(id) = parse_delete_deck_line(&line) {
                    result.insert(id);
                    if ended_with_nl {
                        cursor.deleted.insert(id);
                    }
                }
                if ended_with_nl {
                    cursor.offset += n as u64;
                } else {
                    break;
                }
            }
            Err(_) => break,
        }
    }
    if scanned >= NET_LOG_SCAN_CAP_BYTES && cursor.offset < file_len {
        tracing::warn!(
            "[decklib] Net.log 单次扫描触及上限 {} MiB（当前偏移 {} / 总长 {}），跳过余下部分",
            NET_LOG_SCAN_CAP_BYTES / (1024 * 1024),
            cursor.offset,
            file_len
        );
    }
    result
}

/// 片段写盘失败的进程内累计，按数据目录分账（测试各用各的临时目录，互不串扰）。
static SNIPPET_WRITE_FAILURES: std::sync::LazyLock<
    std::sync::Mutex<std::collections::HashMap<std::path::PathBuf, u64>>,
> = std::sync::LazyLock::new(Default::default);

fn note_snippet_write_failure(user_data: &std::path::Path) {
    let mut failures = SNIPPET_WRITE_FAILURES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    *failures.entry(user_data.to_path_buf()).or_default() += 1;
}

/// 本进程往 `user_data` 写片段失败的累计次数。只增不减；日志断点只看上次成功保存之后的增量。
pub(crate) fn snippet_write_failures(user_data: &std::path::Path) -> u64 {
    SNIPPET_WRITE_FAILURES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(user_data)
        .copied()
        .unwrap_or(0)
}

/// 今日战绩切片回喂引擎。
///
/// 战绩版本号未变时直接返回；有变化只转交同一发布快照的 SessionRow Arc，不再复制整份记录。
pub(crate) fn sync_session_rows(ctx: &AppContext, stores: &crate::stores::Stores) -> bool {
    let snapshot = stores.match_snapshot();
    let revision = snapshot.revision as i64;
    // 版本号水位住在上下文里（原进程级 static；初值 -1 = 启动后第一拍必喂）
    if ctx
        .runtime()
        .session_rows_revision
        .fetch_max(revision, std::sync::atomic::Ordering::AcqRel)
        >= revision
    {
        return false;
    }
    let rows = std::sync::Arc::clone(&snapshot.session);
    // 合并到最新派生输入槽；持久化线程不等待引擎，也不进 `Ctx`
    ctx.engine().set_session_rows(revision, rows);
    // 逐张推测用的本机原型历史跟着战绩版本号重建（锁外；版本号没动时立刻返回）
    stores.refresh_archetype_history();
    true
}

#[cfg(test)]
mod tests {
    use super::{DrainPersister, PersistEvent};
    use crate::engine::EngineDrain;
    use hm_contract::types::MatchRecord;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    fn batch(n: i64) -> EngineDrain {
        EngineDrain {
            matches: vec![(
                MatchRecord {
                    ts: n,
                    ..MatchRecord::default()
                },
                false,
            )],
            ..EngineDrain::default()
        }
    }

    /// 杂务与投递同一条 FIFO（先入队先执行），返回的「有变化」汇进这一批的 `after`；
    /// 杂务 panic 只丢这一件、计一次健康事件，线程接着处理后面的消息。
    #[test]
    fn jobs_share_the_fifo_with_drains_and_feed_after() {
        let order: Arc<Mutex<Vec<String>>> = Arc::default();
        let afters: Arc<Mutex<Vec<bool>>> = Arc::default();
        let panics: Arc<Mutex<Vec<&'static str>>> = Arc::default();
        let (gate_tx, gate_rx) = std::sync::mpsc::channel::<()>();
        let gate_rx = Mutex::new(gate_rx);
        let persister = {
            let (order, afters, panics) =
                (Arc::clone(&order), Arc::clone(&afters), Arc::clone(&panics));
            DrainPersister::spawn(
                move |d| {
                    let ts = d.matches[0].0.ts;
                    if ts == 1 {
                        // 第一批投递时等用例把后面的消息都排好，保证它们落在同一批里
                        let _ = gate_rx
                            .lock()
                            .expect("锁")
                            .recv_timeout(Duration::from_secs(5));
                    }
                    order.lock().expect("锁").push(format!("drain{ts}"));
                    false
                },
                move |changed| afters.lock().expect("锁").push(changed),
                move |event| {
                    if let PersistEvent::Panicked { what, .. } = event {
                        panics.lock().expect("锁").push(what);
                    }
                },
            )
            .expect("起线程")
        };
        persister.send(batch(1)).expect("入队");
        let job_order = Arc::clone(&order);
        persister
            .run_job(Box::new(move || {
                job_order.lock().expect("锁").push("job".to_string());
                true
            }))
            .map_err(|_| "线程已退出")
            .expect("排杂务");
        persister
            .run_job(Box::new(|| -> bool { panic!("坏杂务") }))
            .map_err(|_| "线程已退出")
            .expect("排杂务");
        persister.send(batch(2)).expect("入队");
        let _ = gate_tx.send(());
        assert!(persister.flush(Duration::from_secs(5)), "排空");
        assert_eq!(
            *order.lock().expect("锁"),
            vec!["drain1", "job", "drain2"],
            "杂务按入队顺序夹在两份投递之间"
        );
        assert_eq!(*panics.lock().expect("锁"), vec!["杂务"]);
        assert!(
            afters.lock().expect("锁").iter().any(|c| *c),
            "杂务报了变化：这一批的 after 要广播"
        );
    }

    /// 两个调用方并发 drain，落库顺序 == 取走顺序。
    ///
    /// 场景是旧实现下必然乱序的那种：第 1 批的投递要等「第 2 批已投」（最多 500 ms）。
    /// 旧实现（出锁后各自投递）里 B 线程先投第 2 批，顺序成了 [2, 1]；单一持久化线程里
    /// 第 2 批只能排在第 1 批之后，等待超时后顺序是 [1, 2]。
    #[test]
    fn concurrent_drains_are_delivered_in_take_order() {
        let delivered: Arc<Mutex<Vec<i64>>> = Arc::default();
        let second_done = Arc::new((Mutex::new(false), std::sync::Condvar::new()));
        let persister = {
            let delivered = Arc::clone(&delivered);
            let second_done = Arc::clone(&second_done);
            DrainPersister::spawn(
                move |d| {
                    let ts = d.matches[0].0.ts;
                    if ts == 1 {
                        let (lock, cv) = &*second_done;
                        let done = lock.lock().expect("锁");
                        let _ = cv
                            .wait_timeout_while(done, Duration::from_millis(500), |d| !*d)
                            .expect("等");
                    }
                    delivered.lock().expect("锁").push(ts);
                    if ts == 2 {
                        let (lock, cv) = &*second_done;
                        *lock.lock().expect("锁") = true;
                        cv.notify_all();
                    }
                    true
                },
                |_| {},
                |_| {},
            )
            .expect("起线程")
        };
        let persister = Arc::new(persister);
        // 充当 `Ctx` 锁 + 引擎里的待取队列
        let engine: Arc<Mutex<Vec<i64>>> = Arc::new(Mutex::new(vec![1, 2]));
        let take_and_enqueue = |engine: &Mutex<Vec<i64>>, persister: &DrainPersister| {
            let mut queue = engine.lock().expect("锁");
            let n = queue.remove(0);
            persister.send(batch(n)).expect("入队");
        };
        let (taken_tx, taken_rx) = std::sync::mpsc::channel();
        let a = {
            let (engine, persister) = (Arc::clone(&engine), Arc::clone(&persister));
            std::thread::spawn(move || {
                take_and_enqueue(&engine, &persister);
                let _ = taken_tx.send(());
            })
        };
        // B 一定在 A 取走第 1 批之后才取
        taken_rx.recv().expect("A 取走");
        let b = {
            let (engine, persister) = (Arc::clone(&engine), Arc::clone(&persister));
            std::thread::spawn(move || take_and_enqueue(&engine, &persister))
        };
        a.join().expect("A");
        b.join().expect("B");
        assert!(persister.flush(Duration::from_secs(5)), "队列没排空");
        assert_eq!(*delivered.lock().expect("锁"), vec![1, 2]);
    }

    /// 某一份投递 panic（hm-data 竞技场 / 战绩逻辑的下标越界之类）只丢那一份，
    /// 已入队的后续 drain 照常落库，`flush` 照常等到排空；旧实现线程直接退出、rx 随之析构，
    /// 已入队的 2、3 既不落库也不退回，`flush` 立刻返回 false。
    #[test]
    fn a_panicking_drain_is_skipped_and_the_queue_keeps_flowing() {
        let delivered: Arc<Mutex<Vec<i64>>> = Arc::default();
        let events: Arc<Mutex<Vec<String>>> = Arc::default();
        let gate = Arc::new(std::sync::Barrier::new(2));
        let persister = {
            let (delivered, gate) = (Arc::clone(&delivered), Arc::clone(&gate));
            let events = Arc::clone(&events);
            DrainPersister::spawn(
                move |d| {
                    let ts = d.matches[0].0.ts;
                    if ts == 0 {
                        gate.wait(); // 等测试把 1 / 2 / 3 都塞进队列
                    }
                    assert!(ts != 1, "注入：投递 ts=1 时 panic");
                    delivered.lock().expect("锁").push(ts);
                    true
                },
                |_| {},
                move |e| events.lock().expect("锁").push(event_text(&e)),
            )
            .expect("起线程")
        };
        for n in 0..4 {
            assert!(persister.send(batch(n)).is_ok(), "入队：{n}");
        }
        gate.wait();
        assert!(
            persister.flush(Duration::from_secs(5)),
            "线程还活着：flush 等到排空"
        );
        assert_eq!(
            *delivered.lock().expect("锁"),
            vec![0, 2, 3],
            "只丢 panic 的那一份"
        );
        assert!(
            persister.send(batch(9)).is_ok(),
            "之后照常入队，不退回同步投递"
        );
        assert!(persister.flush(Duration::from_secs(5)));
        assert_eq!(delivered.lock().expect("锁").last(), Some(&9));
        let events = events.lock().expect("锁").clone();
        assert_eq!(
            events.iter().filter(|e| e.starts_with("panicked")).count(),
            1,
            "panic 报一次（进 hs.loopHealth）：{events:?}"
        );
        assert!(
            events[0].contains("投递") && events[0].contains("ts=1"),
            "{events:?}"
        );
        assert!(events.iter().any(|e| e == "batch"), "之后的批次照常报健在");
    }

    /// 投递 panic 时上报这份 drain 里要落库的对局数——带一局战绩报 1；不带对局（只有竞技场分块之类）报 0；
    /// 「记录好友对战」关着时的好友局本来就不落库，也报 0。杂务 panic 不带对局，报 0。
    #[test]
    fn a_panicking_drain_reports_the_matches_it_dropped() {
        let reported: Arc<Mutex<Vec<(&'static str, u32)>>> = Arc::default();
        let persister = {
            let reported = Arc::clone(&reported);
            DrainPersister::spawn(
                |_| -> bool { panic!("注入：每份投递都 panic") },
                |_| {},
                move |e| {
                    if let PersistEvent::Panicked { what, matches, .. } = e {
                        reported.lock().expect("锁").push((what, matches));
                    }
                },
            )
            .expect("起线程")
        };
        persister.send(batch(1)).expect("入队");
        persister.send(EngineDrain::default()).expect("入队");
        let friendly = EngineDrain {
            matches: vec![(
                MatchRecord {
                    ts: 2,
                    game_type: Some("GT_VS_FRIEND".to_string()),
                    ..MatchRecord::default()
                },
                false,
            )],
            skip_friendly_matches: true,
            ..EngineDrain::default()
        };
        persister.send(friendly).expect("入队");
        persister
            .run_job(Box::new(|| -> bool { panic!("坏杂务") }))
            .map_err(|_| "线程已退出")
            .expect("排杂务");
        assert!(persister.flush(Duration::from_secs(5)), "排空");
        assert_eq!(
            *reported.lock().expect("锁"),
            vec![("投递", 1), ("投递", 0), ("投递", 0), ("杂务", 0)]
        );
    }

    /// 同一份里两局战绩、一局是不记的好友局：只数要落库的那一局；好友局开着记录时两局都算。
    #[test]
    fn persistable_matches_skips_unrecorded_friendly_games() {
        let mut drain = batch(1);
        drain.matches.push((
            MatchRecord {
                ts: 2,
                game_type: Some("GT_VS_FRIEND".to_string()),
                ..MatchRecord::default()
            },
            false,
        ));
        drain.skip_friendly_matches = true;
        assert_eq!(super::persistable_matches(&drain), 1);
        drain.skip_friendly_matches = false;
        assert_eq!(super::persistable_matches(&drain), 2);
        assert_eq!(super::persistable_matches(&EngineDrain::default()), 0);
    }

    fn event_text(e: &PersistEvent<'_>) -> String {
        match e {
            PersistEvent::BatchDone => "batch".to_string(),
            PersistEvent::Panicked {
                what,
                payload,
                matches,
            } => format!(
                "panicked {what} matches={matches}: {}",
                crate::logging::panic_payload_text(*payload)
            ),
        }
    }

    /// 一批之后的 `after`（今日战绩回喂 + 广播）panic 同样隔离：flush 照常返回、下一批照常投。
    #[test]
    fn a_panicking_after_hook_does_not_stop_the_thread() {
        let afters = Arc::new(std::sync::atomic::AtomicU32::new(0));
        let persister = {
            let afters = Arc::clone(&afters);
            DrainPersister::spawn(
                |_| true,
                move |_| {
                    let n = afters.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    assert!(n != 0, "注入：第一批的 after panic");
                },
                |_| {},
            )
            .expect("起线程")
        };
        persister.send(batch(1)).expect("入队");
        assert!(
            persister.flush(Duration::from_secs(5)),
            "after panic 之后线程还在"
        );
        persister.send(batch(2)).expect("入队");
        assert!(persister.flush(Duration::from_secs(5)));
        assert!(afters.load(std::sync::atomic::Ordering::SeqCst) >= 2);
    }

    /// `after` 在一批投完后调用，flush 等到它跑完才返回。
    #[test]
    fn flush_waits_for_after_hook() {
        let afters: Arc<Mutex<Vec<bool>>> = Arc::default();
        let persister = {
            let afters = Arc::clone(&afters);
            DrainPersister::spawn(
                |d| !d.matches.is_empty(),
                move |c| {
                    afters.lock().expect("锁").push(c);
                },
                |_| {},
            )
            .expect("起线程")
        };
        persister.send(batch(7)).expect("入队");
        assert!(persister.flush(Duration::from_secs(5)));
        assert!(afters.lock().expect("锁").contains(&true));
    }

    #[test]
    fn collection_deletions_reads_past_8mib_and_handles_log_replacement() {
        use std::io::Write as _;

        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("Net.log");
        {
            let mut f = std::fs::File::create(&path).expect("create");
            let filler = b"D 10:00:00.0000000 Net.Traffic - padding line for long session\n";
            let mut written = 0usize;
            while written < 8 * 1024 * 1024 + 4096 {
                f.write_all(filler).expect("write filler");
                written += filler.len();
            }
            f.write_all(b"D 10:15:00.0000000 Network.DeleteDeck 424242\n")
                .expect("write delete");
        }
        let session = dir.path().to_str().expect("utf8 path");
        let first = super::collection_deletions(session);
        assert!(first.contains(&424242), "超过 8 MiB 后的删牌记录也必须读到");

        // 追加新删牌：增量续读应合并两条记录
        {
            let mut f = std::fs::OpenOptions::new()
                .append(true)
                .open(&path)
                .expect("append");
            f.write_all(b"D 10:16:00.0000000 Network.DeleteDeck 999999\n")
                .expect("write second delete");
        }
        let second = super::collection_deletions(session);
        assert!(second.contains(&424242) && second.contains(&999999));

        // 日志被截断替换：旧删除集合应清空、只保留新文件内容
        std::fs::write(&path, "D 11:00:00.0000000 Network.DeleteDeck 777\n").expect("replace");
        let replaced = super::collection_deletions(session);
        assert!(!replaced.contains(&424242));
        assert!(replaced.contains(&777));
    }
}
