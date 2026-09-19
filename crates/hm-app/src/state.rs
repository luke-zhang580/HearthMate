//! 状态装配、分片与广播（`src/main/stateShards.ts` + `main.ts` 的 flushState / broadcast）。
//!
//! # TS → Rust 对应
//!
//! | TS | Rust |
//! | --- | --- |
//! | `stateShards.STATE_SHARD_KEYS` | [`STATE_SHARD_KEYS`]（直接引 `hm_core::types` 的那份，单源） |
//! | `stateShards.splitStateShards` | [`split_state_shards`] |
//! | `stateShards.stateShardDelta` | [`state_shard_delta`] |
//! | `stateShards.mergeSentShards` | [`merge_sent_shards`] |
//! | `stateShards.mergeStateShards` | [`merge_state_shards`]（前端 shim 侧的合并，这里保留用于对拍） |
//! | `overlayPolicy.stateContentKey` | [`state_content_key`] |
//! | `main.ts:flushState / broadcast` | [`Broadcaster`] |
//! | `main.ts:ensureI18nPushed` | [`Broadcaster::i18n_pending`] |
//! | `main.ts:pushStateToWindow`（did-finish-load 补发） | [`Broadcaster::on_renderer_ready`] |
//!
//! 广播的三条硬约束，与 TS 完全一致：
//!
//! 1. **顺序**：先 `i18n`、再 `state-shard`、最后 `state`。前端 shim 靠「分片先到」把它们
//!    合回 `AppState`，反了渲染层第一帧就看不到 `state.settings`。
//! 2. **去重**：只对热帧（对局态）求指纹，且剥掉每次必变的 `seq`；分片按**引用**（这里是
//!    内容指纹）比对，没变就不发。
//! 3. **补发**：每个窗口 `renderer-ready` 之后必须拿到一份完整快照，不依赖后续 broadcast。

use std::collections::HashMap;

use serde_json::{Map, Value};

pub use hm_core::types::STATE_SHARD_KEYS;

/// 主进程 → 渲染层的分片推送通道（TS `STATE_SHARD_CHANNEL`）。
pub const STATE_SHARD_CHANNEL: &str = "state-shard";
/// 热帧通道。
pub const STATE_CHANNEL: &str = "state";
/// i18n 字典通道（M-04：字典不随每帧广播）。
pub const I18N_CHANNEL: &str = "i18n";

/// 一份分片集合：键取自 [`STATE_SHARD_KEYS`]。
pub type StateShards = Map<String, Value>;

/// 把整份 state 拆成「热帧」与「分片」（TS `splitStateShards`）。
///
/// 热帧是原对象去掉分片键后的浅拷贝；分片值本身不复制。
#[must_use]
pub fn split_state_shards(state: &Map<String, Value>) -> (Map<String, Value>, StateShards) {
    let mut hot = state.clone();
    let mut shards = StateShards::new();
    for key in STATE_SHARD_KEYS {
        if let Some(v) = hot.remove(key) {
            shards.insert(key.to_string(), v);
        }
    }
    (hot, shards)
}

/// 相对某个窗口「已收到的分片」求增量（TS `stateShardDelta`）。
///
/// `sent` 为 `None`（新窗口 / 刷新后）时返回全量，保证渲染层第一帧就拿得到 settings。
#[must_use]
pub fn state_shard_delta(sent: Option<&StateShards>, current: &StateShards) -> Option<StateShards> {
    let mut out: Option<StateShards> = None;
    for key in STATE_SHARD_KEYS {
        let Some(cur) = current.get(key) else {
            continue;
        };
        if let Some(s) = sent {
            if s.get(key) == Some(cur) {
                continue;
            }
        }
        out.get_or_insert_with(StateShards::new)
            .insert(key.to_string(), cur.clone());
    }
    out
}

/// 已发分片 + 本次增量 → 该窗口的新「已发」快照（TS `mergeSentShards`）。
#[must_use]
pub fn merge_sent_shards(sent: Option<&StateShards>, delta: &StateShards) -> StateShards {
    let mut out = sent.cloned().unwrap_or_default();
    for (k, v) in delta {
        out.insert(k.clone(), v.clone());
    }
    out
}

/// 渲染层侧的合并（TS `mergeStateShards`）：热帧缺哪个分片就从缓存补哪个，自带的不覆盖。
///
/// 前端 shim（W1-frontend）内联同一份逻辑；这里保留是为了让两边的口径能在 Rust 侧对拍。
#[must_use]
pub fn merge_state_shards(hot: &Map<String, Value>, cache: &StateShards) -> Map<String, Value> {
    let mut out = hot.clone();
    for key in STATE_SHARD_KEYS {
        if out.contains_key(key) {
            continue;
        }
        if let Some(v) = cache.get(key) {
            out.insert(key.to_string(), v.clone());
        }
    }
    out
}

/// 广播去重指纹（TS `overlayPolicy.stateContentKey`）。
///
/// 剥离每次必变的 `seq` 与仅随语言切换的 `i18n` 字典（字典已不随每帧下发，
/// 语言仍由 `state.lang` 参与比对）。`versioned` 里的字段以「版本号」替代内容参与比对。
///
/// # Errors
///
/// 状态里混进了非法 JSON（`f64::NAN` 之类）时返回序列化错误；调用方按「指纹不可用」
/// 处理，即本帧不做去重、照常全量推送。
pub fn state_content_key(
    state: &Map<String, Value>,
    versioned: &[(&str, String)],
) -> Result<String, serde_json::Error> {
    let mut probe = state.clone();
    probe.insert("seq".to_string(), Value::from(0));
    probe.insert("i18n".to_string(), Value::Null);
    for (field, version) in versioned {
        if probe.contains_key(*field) {
            probe.insert((*field).to_string(), Value::from(format!("#v{version}")));
        }
    }
    serde_json::to_string(&probe)
}

/// 每个窗口的下发记账（TS 里是三张 `WeakMap`：`i18nPushedLang` / `shardsPushedTo` / `statePushedTo`）。
#[derive(Debug, Default, Clone)]
struct WindowSink {
    i18n_lang: Option<String>,
    shards: Option<StateShards>,
    got_state: bool,
}

/// 单条待发消息。调用方（`app.rs`）按顺序 `emit_to(label, channel, payload)`。
#[derive(Debug, Clone, PartialEq)]
pub struct Emit {
    /// 目标窗口 label
    pub label: String,
    /// 通道名（[`I18N_CHANNEL`] / [`STATE_SHARD_CHANNEL`] / [`STATE_CHANNEL`]）
    pub channel: &'static str,
    pub payload: Value,
}

/// 广播器：把「谁该收到什么」算清楚，真正的 `emit` 留给调用方。
///
/// 抽成纯状态机是为了能对拍 TS 的三条硬约束（顺序 / 去重 / 补发）而不必起窗口。
#[derive(Debug, Default)]
pub struct Broadcaster {
    sinks: HashMap<String, WindowSink>,
    last_hot_key: Option<String>,
}

impl Broadcaster {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 窗口消失：清掉记账（对应 TS 的 WeakMap 随 webContents 回收）。
    pub fn forget(&mut self, label: &str) {
        self.sinks.remove(label);
    }

    /// 某窗口是否还欠一份 i18n 字典。
    #[must_use]
    pub fn i18n_pending(&self, label: &str, lang: &str) -> bool {
        self.sinks
            .get(label)
            .and_then(|s| s.i18n_lang.as_deref())
            .is_none_or(|l| l != lang)
    }

    /// `get-state` 已经把完整快照（含字典语言）交给了该窗口（TS `noteI18nPushed`）。
    pub fn note_i18n_pushed(&mut self, label: &str, lang: &str) {
        self.sinks.entry(label.to_string()).or_default().i18n_lang = Some(lang.to_string());
    }

    /// 一次广播：给 `labels` 里每个还需要更新的窗口算出待发消息（顺序已排好）。
    ///
    /// `i18n` 只在语言与该窗口已持有的不一致时补发；分片只发增量；
    /// 热帧内容未变且该窗口已收到过、且没有待发分片时整帧跳过（TS `flushState` 的
    /// `unchanged && !shardsPending && statePushedTo.has(...)`）。
    pub fn flush(
        &mut self,
        labels: &[String],
        state: &Map<String, Value>,
        i18n: &Value,
        versioned: &[(&str, String)],
    ) -> Vec<Emit> {
        let (hot, shards) = split_state_shards(state);
        let key = state_content_key(&hot, versioned).ok();
        let unchanged = key.is_some() && key == self.last_hot_key;
        if key.is_some() {
            self.last_hot_key.clone_from(&key);
        }
        let lang = hot
            .get("lang")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();

        let mut out = Vec::new();
        for label in labels {
            let sink = self.sinks.entry(label.clone()).or_default();
            let delta = state_shard_delta(sink.shards.as_ref(), &shards);
            if unchanged && delta.is_none() && sink.got_state {
                continue;
            }
            if sink.i18n_lang.as_deref() != Some(lang.as_str()) {
                out.push(Emit {
                    label: label.clone(),
                    channel: I18N_CHANNEL,
                    payload: i18n.clone(),
                });
                sink.i18n_lang = Some(lang.clone());
            }
            if let Some(d) = delta {
                sink.shards = Some(merge_sent_shards(sink.shards.as_ref(), &d));
                out.push(Emit {
                    label: label.clone(),
                    channel: STATE_SHARD_CHANNEL,
                    payload: Value::Object(d),
                });
            }
            out.push(Emit {
                label: label.clone(),
                channel: STATE_CHANNEL,
                payload: Value::Object(hot.clone()),
            });
            sink.got_state = true;
        }
        out
    }

    /// 新窗口 / 刷新后立即补发当前快照（TS `pushStateToWindow`，由 `renderer-ready` 触发）。
    ///
    /// 实现就是「只对这一个窗口做一次 flush，并且先把它的记账清空」——保证一定拿到全量。
    pub fn on_renderer_ready(
        &mut self,
        label: &str,
        state: &Map<String, Value>,
        i18n: &Value,
        versioned: &[(&str, String)],
    ) -> Vec<Emit> {
        self.sinks.remove(label);
        let labels = [label.to_string()];
        // 补发必须无视「热帧没变」的去重：先把水位抹掉
        let saved = self.last_hot_key.take();
        let out = self.flush(&labels, state, i18n, versioned);
        if out.is_empty() {
            self.last_hot_key = saved;
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::{
        merge_sent_shards, merge_state_shards, split_state_shards, state_content_key,
        state_shard_delta, Broadcaster, StateShards, I18N_CHANNEL, STATE_CHANNEL,
        STATE_SHARD_CHANNEL, STATE_SHARD_KEYS,
    };
    use serde_json::{json, Map, Value};

    fn state(seq: i64, turn: i64, settings: Value) -> Map<String, Value> {
        let Value::Object(m) = json!({
            "seq": seq,
            "lang": "zh-CN",
            "game": { "turn": turn },
            "settings": settings,
            "metaStats": { "a": 1 },
            "bgPool": null,
        }) else {
            unreachable!()
        };
        m
    }

    #[test]
    fn shard_keys_match_ts() {
        assert_eq!(
            STATE_SHARD_KEYS,
            [
                "settings",
                "metaStats",
                "metaStatsSources",
                "metaStatsSample",
                "cloud",
                "bgPool"
            ]
        );
    }

    #[test]
    fn split_moves_only_registered_keys() {
        let (hot, shards) = split_state_shards(&state(1, 3, json!({"lang":"zh-CN"})));
        assert!(hot.contains_key("game"));
        assert!(!hot.contains_key("settings"));
        assert!(!hot.contains_key("metaStats"));
        // 缺席的分片键不会被凭空造出来
        assert!(!shards.contains_key("cloud"));
        assert_eq!(shards.len(), 3, "settings / metaStats / bgPool");
    }

    #[test]
    fn delta_is_full_for_new_window_then_incremental() {
        let (_, shards) = split_state_shards(&state(1, 3, json!({"a":1})));
        let first = state_shard_delta(None, &shards).expect("新窗口拿全量");
        assert_eq!(first.len(), 3);
        let sent = merge_sent_shards(None, &first);
        assert!(
            state_shard_delta(Some(&sent), &shards).is_none(),
            "没变就不发"
        );

        let (_, shards2) = split_state_shards(&state(2, 3, json!({"a":2})));
        let d = state_shard_delta(Some(&sent), &shards2).expect("settings 变了");
        assert_eq!(d.len(), 1);
        assert!(d.contains_key("settings"));
    }

    #[test]
    fn content_key_ignores_seq_and_i18n() {
        let a = state(1, 3, json!({}));
        let b = state(999, 3, json!({}));
        assert_eq!(
            state_content_key(&a, &[]).expect("序列化"),
            state_content_key(&b, &[]).expect("序列化")
        );
        let c = state(1, 4, json!({}));
        assert_ne!(
            state_content_key(&a, &[]).expect("序列化"),
            state_content_key(&c, &[]).expect("序列化")
        );
        // versioned 字段以版本号替代内容参与比对
        let keyed = state_content_key(&a, &[("metaStats", "7".to_string())]).expect("序列化");
        assert!(keyed.contains("#v7"));
    }

    #[test]
    fn renderer_merge_does_not_overwrite_present_keys() {
        let Value::Object(hot) = json!({ "game": 1, "settings": { "self": true } }) else {
            unreachable!()
        };
        let mut cache = StateShards::new();
        cache.insert("settings".to_string(), json!({ "cached": true }));
        cache.insert("cloud".to_string(), json!({ "x": 1 }));
        let merged = merge_state_shards(&hot, &cache);
        assert_eq!(merged["settings"], json!({ "self": true }));
        assert_eq!(merged["cloud"], json!({ "x": 1 }));
    }

    #[test]
    fn broadcast_order_is_i18n_then_shard_then_state() {
        let mut b = Broadcaster::new();
        let labels = vec!["main".to_string()];
        let out = b.flush(
            &labels,
            &state(1, 1, json!({"a":1})),
            &json!({"k":"v"}),
            &[],
        );
        let channels: Vec<_> = out.iter().map(|e| e.channel).collect();
        assert_eq!(
            channels,
            vec![I18N_CHANNEL, STATE_SHARD_CHANNEL, STATE_CHANNEL]
        );
    }

    #[test]
    fn unchanged_hot_frame_is_skipped_but_shard_change_still_sends() {
        let mut b = Broadcaster::new();
        let labels = vec!["main".to_string(), "overlay".to_string()];
        let i18n = json!({"k":"v"});
        b.flush(&labels, &state(1, 1, json!({"a":1})), &i18n, &[]);
        // 同样内容、只有 seq 变：两个窗口都跳过
        let again = b.flush(&labels, &state(2, 1, json!({"a":1})), &i18n, &[]);
        assert!(again.is_empty(), "热帧没变、分片没变就整帧跳过");
        // settings 变了：热帧仍没变，但分片必须补，且同一批里热帧也跟着发
        let shard_only = b.flush(&labels, &state(3, 1, json!({"a":2})), &i18n, &[]);
        let ch: Vec<_> = shard_only.iter().map(|e| e.channel).collect();
        assert_eq!(
            ch,
            vec![
                STATE_SHARD_CHANNEL,
                STATE_CHANNEL,
                STATE_SHARD_CHANNEL,
                STATE_CHANNEL
            ]
        );
        // 热帧真变了：两个窗口各一帧
        let hot = b.flush(&labels, &state(4, 2, json!({"a":2})), &i18n, &[]);
        assert_eq!(hot.len(), 2);
        assert!(hot.iter().all(|e| e.channel == STATE_CHANNEL));
    }

    #[test]
    fn i18n_resent_only_on_language_change() {
        let mut b = Broadcaster::new();
        let labels = vec!["main".to_string()];
        b.flush(&labels, &state(1, 1, json!({"a":1})), &json!({}), &[]);
        assert!(!b.i18n_pending("main", "zh-CN"));
        assert!(b.i18n_pending("main", "en-US"));
        assert!(b.i18n_pending("overlay", "zh-CN"), "没记账的窗口一律欠字典");

        let mut en = state(2, 2, json!({"a":1}));
        en.insert("lang".to_string(), Value::from("en-US"));
        let out = b.flush(&labels, &en, &json!({}), &[]);
        assert_eq!(out[0].channel, I18N_CHANNEL);
    }

    #[test]
    fn renderer_ready_resends_full_snapshot() {
        let mut b = Broadcaster::new();
        let labels = vec!["main".to_string()];
        let i18n = json!({});
        b.flush(&labels, &state(1, 1, json!({"a":1})), &i18n, &[]);
        // 页面刷新：同样的状态也必须整份重发
        let out = b.on_renderer_ready("main", &state(2, 1, json!({"a":1})), &i18n, &[]);
        let ch: Vec<_> = out.iter().map(|e| e.channel).collect();
        assert_eq!(ch, vec![I18N_CHANNEL, STATE_SHARD_CHANNEL, STATE_CHANNEL]);
        // 补发不该污染别的窗口的去重水位：紧接着的一次 flush 仍认为热帧没变
        b.note_i18n_pushed("overlay", "zh-CN");
        let after = b.flush(
            &["main".to_string()],
            &state(3, 1, json!({"a":1})),
            &i18n,
            &[],
        );
        assert!(after.is_empty());
    }

    #[test]
    fn forget_drops_bookkeeping() {
        let mut b = Broadcaster::new();
        let labels = vec!["panel-deck".to_string()];
        b.flush(&labels, &state(1, 1, json!({"a":1})), &json!({}), &[]);
        b.forget("panel-deck");
        assert!(b.i18n_pending("panel-deck", "zh-CN"));
    }
}
