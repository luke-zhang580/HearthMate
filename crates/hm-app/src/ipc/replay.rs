//! WP-4E / F1-10：战绩回放与环境卡组两条通道。
//!
//! | 通道 | 入参 | 返回 |
//! | --- | --- | --- |
//! | `get-match-replay` | `key`：战绩键（`source:<sourceKey>`） | `{ ok: true, error: null, replay: MatchReplayVM }`（`IpcReply<MatchReplayReply>`）；没有片段 `notfound`、片段损坏 `corrupt`、读盘失败 `io` |
//! | `get-meta-decks` | `query`：`{ format: 'standard' \| 'wild' }` | `{ ok: true, error: null, data: MetaDecksVM }`（`IpcReply<MetaDecksReply>`）；云统计关闭 `disabled`（**不出网**，D-11）、取不到 `unavailable` |
//!
//! 两条都只读：片段由对局结束时的落库链写（`crate::drain::deliver_drain`），这里只读回
//! `<userData>/replays/` 并用 hm-core 重放；环境卡组的「一键导入」走既有 `deck-lib-save`
//! （卡组码解码与卡组库存储不另起一套）。命令体都在阻塞线程池里跑，不持 `Ctx` 锁做 IO。
//!
//! 回放单次就可能解压 + 重放上百 MiB（审阅 A07），`get-match-replay` 另过 [`ReplayGate`]：同一
//! （战绩键, 界面语言）的并发请求合并成一次计算，全局同时在跑的不超过 [`REPLAY_MAX_CONCURRENT`]，
//! 排到时已无人等待就不开工。

// 命令返回 `Result<回包, ()>`：失败一律走 `IpcReply::Failed` 信封，`Err` 只在阻塞体 panic 时出现。
#![expect(
    clippy::result_unit_err,
    reason = "IPC 约定：命令体失败已在函数内记日志并回错误帧，Result<_, ()> 只作短路信号"
)]
use std::collections::HashMap;
use std::hash::Hash;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use hm_core::ipc::{IpcReply, MatchReplayReply, MetaDecksReply};
use serde_json::Value;
use tauri::{AppHandle, Manager as _, Window};
use tokio::sync::{watch, Semaphore};

use hm_data::matches::snippet::{read_snippet, snippet_dir, SnippetError};

use crate::context::AppContext;
use crate::ipc::validate;
use crate::stores::Stores;

/// 通道 `get-match-replay`：按战绩键找回本局 Power.log 片段，重放出逐回合快照 + 文字战报。
#[tauri::command]
pub async fn get_match_replay(
    app: AppHandle,
    window: Window,
    key: Option<Value>,
) -> Result<SharedReply<IpcReply<MatchReplayReply>>, ()> {
    if let Some(denied) = crate::ipc::deny_reply(window.label(), "get-match-replay") {
        return Ok(SharedReply(Arc::new(IpcReply::Failed(denied))));
    }
    let key = validate::parse_match_key(key.as_ref());
    // 界面语言与它的整本字典：取一份就出锁（`Ctx` 锁可能被追赶解析长占，所以也放进阻塞线程池取），
    // 重放与写战报都在锁外。语言进合并键：同一战绩不同语言的战报不能互相顶替。
    let (lang, dict) = crate::ipc::blocking(app.clone(), |app| {
        app.state::<AppContext>()
            .with(|c| (c.i18n.lang().to_owned(), c.i18n.all()))
    })
    .await?;
    let gate = app.state::<AppContext>().replay_gate().clone();
    let merge_key = (key.clone(), lang);
    gate.run(merge_key, move || {
        let stores = app.state::<AppContext>().stores();
        match_replay_payload(&stores, &dict, &key)
    })
    .await
    .map(SharedReply)
}

/// `get-match-replay` 的业务体（与命令分开，便于用真存储做行为测试）。
///
/// `dict` 是当前界面语言的 `locales` 字典（文字战报的模板来源）。
pub(crate) fn match_replay_payload(
    stores: &Stores,
    dict: &Value,
    record_key: &str,
) -> IpcReply<MatchReplayReply> {
    // 只有带来源键的战绩才可能有片段（旧记录的 `legacy:` / `ts:` 键没有）
    let Some(source_key) = record_key.strip_prefix("source:").filter(|k| !k.is_empty()) else {
        return IpcReply::failed("notfound");
    };
    let dir = snippet_dir(&stores.paths().user_data);
    let snippet = match read_snippet(&dir, source_key) {
        Ok(s) => s,
        Err(SnippetError::NotFound) => return IpcReply::failed("notfound"),
        Err(SnippetError::Corrupt(detail)) => {
            tracing::warn!("[replay] 片段损坏（{source_key}）：{detail}");
            return IpcReply::failed("corrupt");
        }
        Err(SnippetError::Io(detail)) => {
            tracing::warn!("[replay] 读片段失败（{source_key}）：{detail}");
            return IpcReply::failed("io");
        }
    };
    let cards = crate::engine::SharedCards(stores.cards_snapshot());
    let mut vm = hm_core::replay::replay_power_lines(snippet.lines(), Box::new(cards));
    vm.truncated = snippet.meta.truncated.then_some(true);
    let template = |key: &str| dict.get(key).and_then(Value::as_str).map(str::to_owned);
    vm.report = hm_core::replay::replay_report(&vm, &template);
    IpcReply::Data(MatchReplayReply::of(vm))
}

/* ═════════════════════════ 回放请求闸（审阅 A07）═════════════════════════ */

/// 同时在跑的回放业务体上限（全局）：单次回放解压 + 重放峰值可达数百 MiB，多了排队而不是一起上。
pub(crate) const REPLAY_MAX_CONCURRENT: usize = 2;

/// `get-match-replay` 的合并键：影响回包的全部入参——战绩键（`validate::parse_match_key` 规整后原样）
/// 与界面语言（文字战报的模板来源）。卡牌库快照只随卡库更新变，不计入。
pub(crate) type ReplayKey = (String, String);

/// `get-match-replay` 用的闸（挂在 [`AppContext`] 上）。
pub(crate) type MatchReplayGate = ReplayGate<ReplayKey, IpcReply<MatchReplayReply>>;

/// 闸里一路计算的结果：`Err(())` = 业务体 panic / 计算任务异常退出（业务失败在 `T` 自己的形状里，
/// 如 `IpcReply::Failed`）。
type Outcome<T> = Result<Arc<T>, ()>;

/// 一路在途计算的发布端（在途表与领跑任务各持一份）。
type FlightTx<T> = Arc<watch::Sender<Option<Outcome<T>>>>;

/// 闸里共享出来的回包：序列化时直接借 `Arc` 里的值——同键合并的多个调用方不各克隆一份大对象。
#[derive(Debug)]
pub struct SharedReply<T>(pub(crate) Arc<T>);

impl<T: serde::Serialize> serde::Serialize for SharedReply<T> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.0.as_ref().serialize(serializer)
    }
}

/// 回放请求闸：同键合并 + 全局限并发 + 无人等待不开工（审阅 A07）。
///
/// - **合并**：在途表按键记一路计算（`watch` 通道）；同键后到的请求订阅同一路、等同一个结果
///   （`Arc` 共享）。计算结束即出表——闸不缓存结果（界面侧自有 LRU），之后同键再来另起一路。
/// - **限流**：每路计算由一个分离的异步任务领跑：先**异步**排队拿许可（排队不占阻塞线程），拿到后
///   许可随闭包移进 `spawn_blocking`、持有到业务体结束——调用方中途丢弃 future 也不会提前放许可，
///   实际并发不超上限。
/// - **取消**：排到许可时这一路若已没有任何等待者（调用方 future 全被丢弃），出表、放许可、不开工。
///   业务体一旦开工就跑完（阻塞体不可中断），结果没人要就丢掉。
pub(crate) struct ReplayGate<K, T> {
    inner: Arc<GateInner<K, T>>,
}

struct GateInner<K, T> {
    permits: Arc<Semaphore>,
    /// 在途表。**叶子锁**：持锁只做查 / 插 / 删、订阅与发布，不取别的锁、不做 IO、不跨 `await`。
    flights: Mutex<HashMap<K, FlightTx<T>>>,
}

impl<K, T> GateInner<K, T> {
    fn lock(&self) -> MutexGuard<'_, HashMap<K, FlightTx<T>>> {
        self.flights.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl<K, T> Clone for ReplayGate<K, T> {
    fn clone(&self) -> Self {
        Self {
            inner: Arc::clone(&self.inner),
        }
    }
}

impl<K, T> std::fmt::Debug for ReplayGate<K, T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ReplayGate")
            .field("in_flight", &self.inner.lock().len())
            .field("free_permits", &self.inner.permits.available_permits())
            .finish()
    }
}

impl<K, T> ReplayGate<K, T>
where
    K: Eq + Hash + Clone + Send + Sync + 'static,
    T: Send + Sync + 'static,
{
    /// 新闸：同时在跑的业务体至多 `max_concurrent` 个（至少 1）。
    pub(crate) fn new(max_concurrent: usize) -> Self {
        Self {
            inner: Arc::new(GateInner {
                permits: Arc::new(Semaphore::new(max_concurrent.max(1))),
                flights: Mutex::new(HashMap::new()),
            }),
        }
    }

    /// 按 `key` 算一次 `body`（阻塞体，在阻塞线程池里跑）：同键在途就等那一路的结果，否则另起一路。
    ///
    /// 返回的 `Arc` 与同路其他调用方共享。`Err(())` 只在业务体 panic / 计算任务异常退出时出现，
    /// 同路的等待者都拿到它；在途表随即清掉这一路，下次同键请求重新开工。
    pub(crate) async fn run(
        &self,
        key: K,
        body: impl FnOnce() -> T + Send + 'static,
    ) -> Outcome<T> {
        let (mut rx, lead) = {
            let mut flights = self.inner.lock();
            if let Some(tx) = flights.get(&key) {
                (tx.subscribe(), None)
            } else {
                let (tx, rx) = watch::channel(None);
                let tx = Arc::new(tx);
                flights.insert(key.clone(), Arc::clone(&tx));
                (rx, Some(tx))
            }
        };
        if let Some(tx) = lead {
            let flight = Flight {
                inner: Arc::clone(&self.inner),
                key,
                tx,
                outcome: None,
            };
            // 分离任务领跑：本调用方被丢弃不影响同路的其他等待者
            tauri::async_runtime::spawn(flight.lead(body));
        }
        let outcome = match rx.wait_for(Option::is_some).await {
            Ok(done) => Option::clone(&done),
            Err(_) => None,
        };
        outcome.unwrap_or(Err(()))
    }

    /// 在途路数（测试用）。
    #[cfg(test)]
    fn in_flight(&self) -> usize {
        self.inner.lock().len()
    }

    /// 某键在途那一路当前的等待者数（没有在途则 0；测试用）。
    #[cfg(test)]
    fn waiters(&self, key: &K) -> usize {
        self.inner
            .lock()
            .get(key)
            .map_or(0, |tx| tx.receiver_count())
    }
}

/// 一路在途计算的领跑者（分离任务持有）。无论正常收工、panic 还是任务被丢弃，[`Drop`] 都会出表并
/// 发布结果（缺省 `Err(())`），等待者不会永远挂着。
struct Flight<K: Eq + Hash, T> {
    inner: Arc<GateInner<K, T>>,
    key: K,
    tx: FlightTx<T>,
    outcome: Option<Outcome<T>>,
}

impl<K, T> Flight<K, T>
where
    K: Eq + Hash + Send + Sync + 'static,
    T: Send + Sync + 'static,
{
    async fn lead(mut self, body: impl FnOnce() -> T + Send + 'static) {
        // 异步排队：排队期间不占阻塞线程。信号量从不关闭；万一失败，按异常收尾（Drop 发布 Err）
        let Ok(permit) = Arc::clone(&self.inner.permits).acquire_owned().await else {
            return;
        };
        if self.abandon_if_unwatched() {
            return;
        }
        let out = tauri::async_runtime::spawn_blocking(move || {
            // 许可随闭包持有到业务体结束：调用方 future 被丢弃也不提前放许可
            let out = body();
            drop(permit);
            out
        })
        .await;
        self.outcome = Some(
            out.map(Arc::new)
                .map_err(|e| tracing::error!("[replay] 回放业务体异常退出：{e}")),
        );
    }

    /// 排到许可时这一路已没有任何等待者：出表并放弃。判定与出表在同一次持表锁内——
    /// 新订阅者也在表锁下加入，不会漏掉刚挂上来的。
    fn abandon_if_unwatched(&self) -> bool {
        let mut flights = self.inner.lock();
        if !self.tx.is_closed() {
            return false;
        }
        remove_flight(&mut flights, &self.key, &self.tx);
        true
    }
}

impl<K: Eq + Hash, T> Drop for Flight<K, T> {
    fn drop(&mut self) {
        let mut flights = self.inner.lock();
        remove_flight(&mut flights, &self.key, &self.tx);
        // 出表与发布在同一次持锁内：已订阅的必收到这次结果，之后来的另起一路
        self.tx
            .send_replace(Some(self.outcome.take().unwrap_or(Err(()))));
    }
}

/// 表里该键仍是这一路（`Arc` 同址）才删——已出表后同键另起的新一路不能被误删。
fn remove_flight<K: Eq + Hash, T>(
    flights: &mut HashMap<K, FlightTx<T>>,
    key: &K,
    tx: &FlightTx<T>,
) {
    if flights.get(key).is_some_and(|cur| Arc::ptr_eq(cur, tx)) {
        flights.remove(key);
    }
}

/// 通道 `get-meta-decks`：环境卡组榜（Firestone 公开统计；云统计开关下，D-11）。
#[tauri::command]
pub async fn get_meta_decks(
    app: AppHandle,
    window: Window,
    query: Option<Value>,
) -> Result<IpcReply<MetaDecksReply>, ()> {
    if let Some(denied) = crate::ipc::deny_reply(window.label(), "get-meta-decks") {
        return Ok(IpcReply::Failed(denied));
    }
    let format = validate::parse_meta_decks_query(query.as_ref());
    crate::ipc::blocking_reply(app, move |app| {
        let ctx = app.state::<AppContext>();
        meta_decks_payload(&ctx.stores(), &format)
    })
    .await
}

/// `get-meta-decks` 的业务体：取云服务工作副本（开关 / 切片按当前设置），锁外出网。
///
/// 云统计关着直接回 `disabled`，**一个请求都不发**（D-11「关掉云统计即不请求」）。
pub(crate) fn meta_decks_payload(stores: &Stores, format: &str) -> IpcReply<MetaDecksReply> {
    let mut round = stores.cloud_working_copy();
    if !round.service.enabled {
        return IpcReply::failed("disabled");
    }
    let http = stores.http();
    let Some(load) = round.service.constructed_meta_decks(&*http, format) else {
        return IpcReply::failed("unavailable");
    };
    let data = hm_core::types::MetaDecksVM {
        decks: load.decks,
        format: load.format,
        rank: load.rank,
        time: load.time,
        updated_at: load.source_updated_at.map(|t| t as i64),
        fetched_at: load.fetched_at as i64,
        stale: !load.fresh,
        source: "firestone".to_string(),
    };
    IpcReply::Data(MetaDecksReply::of(data))
}

#[cfg(test)]
mod tests {
    use crate::stores::{test_stores, SettingsSnapshot, Stores};
    use hm_core::ipc::{IpcReply, MatchReplayReply, MetaDecksReply};
    use hm_data::matches::snippet::{save_snippet, snippet_dir, snippet_path, SnippetCapture};
    use hm_data::net::http_client::StubHttpClient;
    use serde_json::Value;
    use std::sync::Arc;

    /// 回包的线上形状（命令经 Tauri 序列化出去的就是它）。
    fn wire<T: serde::Serialize>(x: &T) -> Value {
        serde_json::to_value(x).expect("序列化")
    }

    /// `get-match-replay` 的线上形状（回包类型化后照旧按 JSON 断言）。
    fn match_replay_payload(stores: &Stores, dict: &Value, record_key: &str) -> Value {
        wire(&super::match_replay_payload(stores, dict, record_key))
    }

    /// `get-meta-decks` 的线上形状。
    fn meta_decks_payload(stores: &Stores, format: &str) -> Value {
        wire(&super::meta_decks_payload(stores, format))
    }

    fn keys(v: &Value) -> Vec<&str> {
        v.as_object()
            .expect("对象")
            .keys()
            .map(String::as_str)
            .collect()
    }

    const SESSION: &str = "Logs/Hearthstone_2026_09_10_21_35_00";

    fn repo_root() -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
    }

    fn zh_dict() -> Value {
        let text =
            std::fs::read_to_string(repo_root().join("locales/zh-CN.json")).expect("读 zh-CN.json");
        serde_json::from_str(&text).expect("解析 zh-CN.json")
    }

    /// 真实竞技场局过生产解析器截成片段，存进这份存储的 `replays/`；返回来源键。
    fn stage_real_snippet(stores: &crate::stores::Stores) -> String {
        let text = std::fs::read_to_string(
            repo_root().join("fixtures/golden/power/real-arena-underground-2026-09-10/input.log"),
        )
        .expect("读真实 Power.log 夹具");
        let mut parser = hm_core::log::power::PowerLogParser::new();
        let mut cap = SnippetCapture::new();
        let mut events = Vec::new();
        for line in text
            .split('\n')
            .map(|l| l.strip_suffix('\r').unwrap_or(l))
            .filter(|l| !l.is_empty())
        {
            let before = events.len();
            parser.handle_line_into(line, &mut events);
            cap.observe_line(line, &events[before..], SESSION);
        }
        let key =
            hm_core::tracker::match_::match_source_key_for_session(SESSION, "21:37:31.5476207")
                .expect("来源键");
        let snippet = cap.claim(&key).expect("片段");
        save_snippet(&snippet_dir(&stores.paths().user_data), &snippet).expect("写盘");
        key
    }

    #[test]
    fn match_replay_payload_replays_saved_snippet_with_localized_report() {
        let dir = tempfile::tempdir().expect("临时目录");
        let stores = test_stores(dir.path());
        let key = stage_real_snippet(&stores);
        let out = match_replay_payload(&stores, &zh_dict(), &format!("source:{key}"));
        assert_eq!(out["ok"], Value::Bool(true), "{out}");
        let replay = &out["replay"];
        assert_eq!(replay["result"], "WON");
        assert_eq!(replay["bgMode"], Value::Bool(false));
        let turns = replay["turns"].as_array().expect("turns");
        assert_eq!(turns.len(), 12);
        assert_eq!(turns[0]["side"], "opp", "后手：第 1 个日志回合是对手的");
        let report: Vec<&str> = replay["report"]
            .as_array()
            .expect("report")
            .iter()
            .filter_map(Value::as_str)
            .collect();
        assert_eq!(report.first().copied(), Some("第 1 回合 · 对手"));
        assert_eq!(report.last().copied(), Some("结果：胜利"));
        assert!(replay.get("truncated").is_none(), "没截断就不写这个键");
        // 回包 `IpcReply<MatchReplayReply>`：键序 `ok, error, replay`（原 `json!` 同），`error` 恒写出 null，读回不变
        assert_eq!(keys(&out), ["ok", "error", "replay"]);
        assert_eq!(out["error"], Value::Null);
        let back: IpcReply<MatchReplayReply> = serde_json::from_value(out.clone()).expect("读回");
        assert_eq!(wire(&back), out);
        assert!(matches!(back, IpcReply::Data(_)));
    }

    #[test]
    fn match_replay_payload_reports_missing_and_corrupt_snippets() {
        let dir = tempfile::tempdir().expect("临时目录");
        let stores = test_stores(dir.path());
        let dict = zh_dict();
        // 旧记录（没有来源键）与没有片段的局：notfound，目录也不会被建出来（R2）
        for key in ["legacy:abc", "ts:123", "source:", ""] {
            assert_eq!(
                match_replay_payload(&stores, &dict, key)["error"],
                "notfound",
                "{key}"
            );
        }
        let missing = hm_core::util::sha256_hex(b"x");
        assert_eq!(
            match_replay_payload(&stores, &dict, &format!("source:{missing}"))["error"],
            "notfound"
        );
        assert!(!snippet_dir(&stores.paths().user_data).exists());
        // 损坏的片段：corrupt，不 panic
        let replays = snippet_dir(&stores.paths().user_data);
        std::fs::create_dir_all(&replays).expect("建目录");
        std::fs::write(snippet_path(&replays, &missing), b"\x1f\x8b\x08 broken").expect("写坏文件");
        assert_eq!(
            match_replay_payload(&stores, &dict, &format!("source:{missing}"))["error"],
            "corrupt"
        );
        // 失败信封与原 `reply::err` / `not_found` 同字节
        assert_eq!(
            serde_json::to_string(&super::match_replay_payload(&stores, &dict, "legacy:abc"))
                .expect("序列化"),
            r#"{"ok":false,"error":"notfound"}"#
        );
    }

    #[test]
    fn meta_decks_query_only_accepts_standard_or_wild() {
        use crate::ipc::validate::parse_meta_decks_query;
        use serde_json::json;
        assert_eq!(
            parse_meta_decks_query(Some(&json!({ "format": "wild" }))),
            "wild"
        );
        assert_eq!(
            parse_meta_decks_query(Some(&json!({ "format": "twist" }))),
            "standard"
        );
        assert_eq!(parse_meta_decks_query(Some(&json!("wild"))), "standard");
        assert_eq!(parse_meta_decks_query(None), "standard");
    }

    /// D-11：云统计关着回 `disabled` 且一个请求都不发；打开后按当前切片拉取并回 MetaDecksVM。
    #[test]
    fn meta_decks_payload_respects_cloud_switch() {
        let dir = tempfile::tempdir().expect("临时目录");
        let stores = test_stores(dir.path());
        let stub = Arc::new(StubHttpClient::new());
        stores.set_http_for_test(stub.clone());
        let off = meta_decks_payload(&stores, "standard");
        assert_eq!(off["ok"], Value::Bool(false));
        assert_eq!(off["error"], "disabled");
        assert_eq!(
            serde_json::to_string(&off).expect("序列化"),
            r#"{"ok":false,"error":"disabled"}"#
        );
        assert_eq!(stub.call_count(""), 0);

        let _ = stores.apply_cloud_settings(&SettingsSnapshot {
            cloud_stats_enabled: true,
            ..SettingsSnapshot::default()
        });
        let base = stores
            .cloud_working_copy()
            .service
            .endpoints_base()
            .trim_end_matches('/')
            .to_string();
        let url = format!(
            "{base}/constructed/stats/decks/standard/legend-diamond/last-patch/overview-from-hourly.gz.json"
        );
        let sample = std::fs::read_to_string(
            repo_root().join("fixtures/cloud/constructed-decks-sample.json"),
        )
        .expect("读环境卡组夹具");
        stub.route_bytes(&url, sample.into_bytes());
        let on = meta_decks_payload(&stores, "standard");
        assert_eq!(on["ok"], Value::Bool(true), "{on}");
        assert_eq!(stub.call_count(&url), 1);
        let data = &on["data"];
        assert_eq!(data["source"], "firestone");
        assert_eq!(data["format"], "standard");
        assert_eq!(data["stale"], Value::Bool(false));
        assert_eq!(data["decks"].as_array().map(Vec::len), Some(8));
        assert_eq!(data["decks"][0]["klass"], "WARRIOR");
        assert!(data["updatedAt"].as_i64().is_some_and(|t| t > 0));
        // 回包 `IpcReply<MetaDecksReply>`：键序 `ok, error, data`（原 `json!` 同），读回不变
        assert_eq!(keys(&on), ["ok", "error", "data"]);
        assert_eq!(on["error"], Value::Null);
        let back: IpcReply<MetaDecksReply> = serde_json::from_value(on.clone()).expect("读回");
        assert_eq!(wire(&back), on);
    }
}

/// 审阅 A07：回放请求闸（合并 / 限并发 / 取消）。业务体做成可注入的闭包，计数照
/// `test_support::GatedHttp` 的 in_flight / max_in_flight 写法。
#[cfg(test)]
mod gate_tests {
    use super::ReplayGate;
    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
    use std::sync::{Arc, Condvar, Mutex, PoisonError};
    use std::time::{Duration, Instant};
    use tokio::sync::mpsc;

    type Gate = ReplayGate<(String, String), String>;

    /// 业务体探针：记调用数 / 同时在跑数，开工时报到，闸门打开才收工。
    struct Probe {
        calls: AtomicUsize,
        in_flight: AtomicUsize,
        max_in_flight: AtomicUsize,
        open: Mutex<bool>,
        cv: Condvar,
        entered: mpsc::UnboundedSender<String>,
    }

    impl Probe {
        fn new() -> (Arc<Self>, mpsc::UnboundedReceiver<String>) {
            let (entered, rx) = mpsc::unbounded_channel();
            let probe = Arc::new(Self {
                calls: AtomicUsize::new(0),
                in_flight: AtomicUsize::new(0),
                max_in_flight: AtomicUsize::new(0),
                open: Mutex::new(false),
                cv: Condvar::new(),
                entered,
            });
            (probe, rx)
        }

        /// 一个业务体：报到 → 等闸门 → 收工回 `out:<name>`；`fail` 时以 panic 收尾（模拟阻塞体异常退出）。
        fn body(
            self: &Arc<Self>,
            name: &str,
            fail: bool,
        ) -> impl FnOnce() -> String + Send + 'static {
            let probe = Arc::clone(self);
            let name = name.to_string();
            move || {
                probe.calls.fetch_add(1, SeqCst);
                let now = probe.in_flight.fetch_add(1, SeqCst) + 1;
                probe.max_in_flight.fetch_max(now, SeqCst);
                let _ = probe.entered.send(name.clone());
                probe.wait_open();
                probe.in_flight.fetch_sub(1, SeqCst);
                if fail {
                    panic!("业务体失败（模拟）：{name}");
                }
                format!("out:{name}")
            }
        }

        fn wait_open(&self) {
            let deadline = Instant::now() + Duration::from_secs(20);
            let mut open = self.open.lock().unwrap_or_else(PoisonError::into_inner);
            while !*open {
                let left = deadline.saturating_duration_since(Instant::now());
                assert!(!left.is_zero(), "闸门 20 s 没开");
                open = self
                    .cv
                    .wait_timeout(open, left)
                    .unwrap_or_else(PoisonError::into_inner)
                    .0;
            }
        }

        /// 放行全部（已在等的与之后的）业务体。
        fn open(&self) {
            *self.open.lock().unwrap_or_else(PoisonError::into_inner) = true;
            self.cv.notify_all();
        }
    }

    fn key(record: &str) -> (String, String) {
        (format!("source:{record}"), "zh-CN".to_string())
    }

    /// 起一个调用方任务（丢掉它的 JoinHandle = 丢弃调用方 future）。
    fn call(
        gate: &Gate,
        key: (String, String),
        body: impl FnOnce() -> String + Send + 'static,
    ) -> tauri::async_runtime::JoinHandle<Result<Arc<String>, ()>> {
        let gate = gate.clone();
        // 不用裸 `tokio::spawn`：hm-app 源码守卫（integrations::tests）只许它出现在白名单 async 函数里
        tauri::async_runtime::spawn(async move { gate.run(key, body).await })
    }

    async fn until(what: &str, cond: impl Fn() -> bool) {
        for _ in 0..2000 {
            if cond() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        panic!("10 s 内等不到：{what}");
    }

    async fn next_entered(rx: &mut mpsc::UnboundedReceiver<String>) -> String {
        tokio::time::timeout(Duration::from_secs(10), rx.recv())
            .await
            .expect("10 s 内没有业务体开工")
            .expect("探针通道不会关")
    }

    async fn assert_none_entered(rx: &mut mpsc::UnboundedReceiver<String>, ms: u64) {
        if let Ok(name) = tokio::time::timeout(Duration::from_millis(ms), rx.recv()).await {
            panic!("不该有业务体开工：{name:?}");
        }
    }

    /// 同键并发 8 个：业务体只跑一次，8 个都拿到同一个结果（同一个 `Arc`，不各克隆一份），结束后出表。
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn same_key_requests_share_one_run() {
        let gate = Gate::new(2);
        let (probe, mut entered) = Probe::new();
        let callers: Vec<_> = (0..8)
            .map(|_| call(&gate, key("a"), probe.body("a", false)))
            .collect();
        assert_eq!(next_entered(&mut entered).await, "a");
        until("8 个调用方都挂在同一路上", || {
            gate.waiters(&key("a")) == 8
        })
        .await;
        assert_eq!(gate.in_flight(), 1);
        probe.open();
        let mut outs = Vec::new();
        for c in callers {
            outs.push(c.await.expect("调用方任务").expect("回放结果"));
        }
        assert_eq!(*outs[0], "out:a");
        assert!(outs.iter().all(|o| Arc::ptr_eq(o, &outs[0])), "同一个 Arc");
        assert_eq!(probe.calls.load(SeqCst), 1, "业务体只跑一次");
        assert_eq!(gate.in_flight(), 0, "收工即出表");
        assert_none_entered(&mut entered, 50).await;
    }

    /// 不同键（含同一战绩的不同语言）并发 6 个：同时在跑的业务体至多 2 个，每个键各跑一次。
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn distinct_keys_run_at_most_two_at_a_time() {
        let gate = Gate::new(super::REPLAY_MAX_CONCURRENT);
        let (probe, mut entered) = Probe::new();
        let keys = [
            ("source:a", "zh-CN"),
            ("source:a", "en-US"),
            ("source:b", "zh-CN"),
            ("source:c", "zh-CN"),
            ("source:d", "zh-CN"),
            ("source:e", "zh-CN"),
        ];
        let callers: Vec<_> = keys
            .iter()
            .map(|(record, lang)| {
                let name = format!("{record}/{lang}");
                let body = probe.body(&name, false);
                (
                    name,
                    call(&gate, ((*record).to_string(), (*lang).to_string()), body),
                )
            })
            .collect();
        next_entered(&mut entered).await;
        next_entered(&mut entered).await;
        assert_none_entered(&mut entered, 200).await;
        assert_eq!(probe.in_flight.load(SeqCst), 2);
        probe.open();
        for (name, c) in callers {
            let out = c.await.expect("调用方任务").expect("回放结果");
            assert_eq!(*out, format!("out:{name}"));
        }
        assert_eq!(probe.calls.load(SeqCst), 6, "每个键各跑一次");
        assert_eq!(probe.max_in_flight.load(SeqCst), 2, "同时在跑至多 2 个");
        assert_eq!(gate.in_flight(), 0);
    }

    /// 业务体异常退出：同路的全部等待者都拿到错误，在途表清空，下次同键请求重新开工并成功。
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn failed_run_reaches_every_waiter_and_can_be_retried() {
        let gate = Gate::new(2);
        let (probe, mut entered) = Probe::new();
        let callers: Vec<_> = (0..4)
            .map(|_| call(&gate, key("a"), probe.body("a", true)))
            .collect();
        next_entered(&mut entered).await;
        until("4 个调用方都挂在同一路上", || {
            gate.waiters(&key("a")) == 4
        })
        .await;
        probe.open();
        for c in callers {
            assert_eq!(
                c.await.expect("调用方任务"),
                Err(()),
                "每个等待者都拿到错误"
            );
        }
        assert_eq!(gate.in_flight(), 0, "失败的一路也出表");
        let again = gate
            .run(key("a"), probe.body("a", false))
            .await
            .expect("重试成功");
        assert_eq!(*again, "out:a");
        assert_eq!(probe.calls.load(SeqCst), 2, "重试重新开工");
        assert_eq!(gate.in_flight(), 0);
    }

    /// 许可随阻塞体持有到业务体结束：开工后丢弃调用方 future 不放许可——此时来的别的键照样排队，
    /// 同时在跑的仍 ≤ 2；被丢弃的两路照样跑完（阻塞体不可中断），结果无人接收。
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn dropping_callers_after_start_keeps_the_permit() {
        let gate = Gate::new(2);
        let (probe, mut entered) = Probe::new();
        let a = call(&gate, key("a"), probe.body("a", false));
        let b = call(&gate, key("b"), probe.body("b", false));
        next_entered(&mut entered).await;
        next_entered(&mut entered).await;
        a.abort();
        b.abort();
        until("两路的调用方都已丢弃", || {
            gate.waiters(&key("a")) == 0 && gate.waiters(&key("b")) == 0
        })
        .await;
        assert_eq!(gate.in_flight(), 2, "业务体还在跑，两路仍在表里");
        let c = call(&gate, key("c"), probe.body("c", false));
        until("c 已挂上", || gate.waiters(&key("c")) == 1).await;
        assert_none_entered(&mut entered, 200).await;
        assert_eq!(probe.in_flight.load(SeqCst), 2);
        probe.open();
        let out = c.await.expect("调用方任务").expect("回放结果");
        assert_eq!(*out, "out:c");
        assert_eq!(probe.calls.load(SeqCst), 3, "被丢弃的两路也跑完了");
        assert_eq!(probe.max_in_flight.load(SeqCst), 2, "并发没有突破上限");
        until("在途表清空", || gate.in_flight() == 0).await;
    }

    /// 排队期间调用方全被丢弃：排到许可时不开工、出表；之后同键再来另起一路照常开工。
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn abandoned_flight_does_not_start() {
        let gate = Gate::new(2);
        let (probe, mut entered) = Probe::new();
        let a = call(&gate, key("a"), probe.body("a", false));
        let b = call(&gate, key("b"), probe.body("b", false));
        next_entered(&mut entered).await;
        next_entered(&mut entered).await;
        let c = call(&gate, key("c"), probe.body("c", false));
        until("c 已挂上", || gate.waiters(&key("c")) == 1).await;
        c.abort();
        until("c 的调用方已丢弃", || gate.waiters(&key("c")) == 0).await;
        probe.open();
        assert_eq!(*a.await.expect("调用方任务").expect("结果"), "out:a");
        assert_eq!(*b.await.expect("调用方任务").expect("结果"), "out:b");
        until("在途表清空", || gate.in_flight() == 0).await;
        assert_eq!(probe.calls.load(SeqCst), 2, "无人等待的一路没开工");
        assert_none_entered(&mut entered, 50).await;
        let again = gate
            .run(key("c"), probe.body("c", false))
            .await
            .expect("同键再来照常开工");
        assert_eq!(*again, "out:c");
        assert_eq!(probe.calls.load(SeqCst), 3);
    }
}
