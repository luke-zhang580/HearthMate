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
//! 回放单次就可能解压 + 重放上百 MiB（审阅 A07），`get-match-replay` 另过
//! [`crate::replay_gate::ReplayGate`]：同一（战绩键, 界面语言, 卡库修订号）的请求合并成一次计算。
//! 同时执行不超过 [`crate::replay_gate::REPLAY_MAX_CONCURRENT`]，在途至多 8 路，超出直接回 `busy`；
//! 排到时已无人等待就不开工。闸挂在 `AppContext`
//! 上，本体在顶层叶子模块 `replay_gate`（不放 `ipc` 里，免得 context → ipc 的边把模块绕成环）。

// 命令返回 `Result<回包, ()>`：失败一律走 `IpcReply::Failed` 信封，`Err` 只在阻塞体 panic 时出现。
#![expect(
    clippy::result_unit_err,
    reason = "IPC 约定：命令体失败已在函数内记日志并回错误帧，Result<_, ()> 只作短路信号"
)]
use std::sync::Arc;

use hm_core::ipc::{IpcReply, MatchReplayReply, MetaDecksReply};
use serde_json::Value;
use tauri::{AppHandle, Manager as _, Window};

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
    // 排队前捕获字典与卡库；合并键使用这份快照的修订号，任务开工时不再改取新库。
    let (lang, dict, cards_revision, cards) = crate::ipc::blocking(app.clone(), |app| {
        let ctx = app.state::<AppContext>();
        let (lang, dict) = ctx.read_settings(|c| (c.i18n.lang().to_owned(), c.i18n.all()));
        let (revision, cards) = ctx.stores().cards_snapshot_with_revision();
        (lang, dict, revision, cards)
    })
    .await?;
    let gate = app.state::<AppContext>().replay_gate().clone();
    let merge_key = (key.clone(), lang, cards_revision);
    match gate
        .run(merge_key, move || {
            let stores = app.state::<AppContext>().stores();
            match_replay_payload(&stores, cards, &dict, &key)
        })
        .await
    {
        Ok(reply) => Ok(SharedReply(reply)),
        Err(crate::replay_gate::ReplayGateError::Busy) => {
            Ok(SharedReply(Arc::new(IpcReply::failed("busy"))))
        }
        Err(crate::replay_gate::ReplayGateError::Failed) => Err(()),
    }
}

/// `get-match-replay` 的业务体（与命令分开，便于用真存储做行为测试）。
///
/// `dict` 是当前界面语言的 `locales` 字典（文字战报的模板来源）。
pub(crate) fn match_replay_payload(
    stores: &Stores,
    cards: Arc<hm_data::cards::CardsDb>,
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
    let cards = crate::engine::SharedCards(cards);
    let mut vm = hm_core::replay::replay_power_lines(snippet.lines(), Box::new(cards));
    vm.truncated = snippet.meta.truncated.then_some(true);
    let template = |key: &str| dict.get(key).and_then(Value::as_str).map(str::to_owned);
    vm.report = hm_core::replay::replay_report(&vm, &template);
    IpcReply::Data(MatchReplayReply::of(vm))
}

/// 闸（[`crate::replay_gate::ReplayGate`]）里共享出来的回包：序列化时直接借 `Arc` 里的值——同键合并的
/// 多个调用方不各克隆一份大对象。
#[derive(Debug)]
pub struct SharedReply<T>(pub(crate) Arc<T>);

impl<T: serde::Serialize> serde::Serialize for SharedReply<T> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.0.as_ref().serialize(serializer)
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
    let load = match stores.cloud().query_meta_decks(
        format,
        stores.http().as_ref(),
        hm_data::clock::Clock::System.now_ms(),
    ) {
        Err(_) => return IpcReply::failed("disabled"),
        Ok(None) => return IpcReply::failed("unavailable"),
        Ok(Some(load)) => load,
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
        wire(&super::match_replay_payload(
            stores,
            stores.cards_snapshot(),
            dict,
            record_key,
        ))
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
        let captured = stores.cards_snapshot();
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
        // 排队期间换库：重放仍使用入队时捕获的那一份，不能把新内容挂在旧修订号的合并键下。
        let visible_card = turns
            .iter()
            .find_map(|turn| {
                [
                    "/me/board/0/cardId",
                    "/opp/board/0/cardId",
                    "/me/played/0/cardId",
                    "/opp/played/0/cardId",
                ]
                .iter()
                .find_map(|path| turn.pointer(path).and_then(Value::as_str))
            })
            .expect("真实片段里有已显示的卡牌");
        crate::stores::test_load_cards(
            &stores,
            &serde_json::json!([
                {"id": visible_card, "dbfId": 900001, "name": "updated-while-queued", "cost": 0}
            ]),
        );
        let queued =
            super::match_replay_payload(&stores, captured, &zh_dict(), &format!("source:{key}"));
        assert_eq!(wire(&queued), out, "已捕获的卡库决定本次重放结果");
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
            serde_json::to_string(&super::match_replay_payload(
                &stores,
                stores.cards_snapshot(),
                &dict,
                "legacy:abc"
            ))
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
        let base = hm_data::cloud::endpoints::default_cloud_endpoints().base;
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
