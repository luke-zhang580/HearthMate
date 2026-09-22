//! 状态装配、分片与广播（`src/main/stateShards.ts` + `main.ts` 的 flushState / broadcast）。
//!
//! # TS → Rust 对应
//!
//! | TS | Rust |
//! | --- | --- |
//! | `stateShards.STATE_SHARD_KEYS` | [`STATE_SHARD_KEYS`]（直接引 `hm_core::types` 的那份，单源） |
//! | `stateShards.splitStateShards` | [`split_state_shards`] |
//! | `stateShards.stateShardDelta` | [`Broadcaster::flush`] 里按 revision 求增量（见下「AR-06」） |
//! | `stateShards.mergeStateShards` | [`merge_state_shards`]（前端 shim 侧的合并，这里保留用于对拍） |
//! | `overlayPolicy.stateContentKey` | [`hot_fingerprint`] |
//! | `main.ts:flushState / broadcast` | [`Broadcaster`] |
//! | `main.ts:ensureI18nPushed` | [`Broadcaster::i18n_pending`] |
//! | `main.ts:pushStateToWindow`（did-finish-load 补发） | [`Broadcaster::on_renderer_ready`] |
//!
//! 广播的三条硬约束，与 TS 完全一致：
//!
//! 1. **顺序**：先 `i18n`、再 `state-shard`、最后 `state`。前端 shim 靠「分片先到」把它们
//!    合回 `AppState`，反了渲染层第一帧就看不到 `state.settings`。
//! 2. **去重**：只对热帧（对局态）求指纹，且剥掉每次必变的 `seq`；分片按**版本号**比对，
//!    没变就不发。
//! 3. **补发**：每个窗口 `renderer-ready` 之后必须拿到一份完整快照，不依赖后续 broadcast。
//!
//! # 成本口径（AR-06）
//!
//! 旧实现每拍：整树 `to_value` → 热帧 `clone` 一次求指纹再 `to_string` 一次 → 每个窗口
//! `emit` 各自再序列化一遍；分片按 `Value` 深比较，已发记账里存着每个窗口一整份分片副本。
//! 现在：
//!
//! - 热帧**只序列化一次**（不含 `seq`），这串字节的 hash 就是去重指纹；下发载荷在它前面
//!   拼上 `"seq":N`，所有窗口共用同一个 `Arc<str>`，Tauri 侧走 `emit_str_to` 不再二次序列化；
//! - 分片带 revision（[`ShardValue::rev`]）：大分片（metaStats / cloud）的 revision 来自
//!   存储层记忆化的版本号，小分片（settings / bgPool / metaStatsSample）按序列化内容取指纹；
//!   每个窗口只记 `键 → revision`，判变是整数比较；分片 JSON 按 revision 缓存，同一版本只序列化一次；
//! - i18n 字典的 JSON 在 [`crate::context::I18n`] 载入时就序列化好。
//!
//! 前端收到的三条事件载荷**语义不变**（键集与值相同，只是 `seq` 排到了热帧对象的最前面）。
//!
//! # 按窗口记账（D-4 未拍板）
//!
//! 改进计划 §8 D-4 建议「热帧全局一次 + 分片 / i18n 定向」并删掉按窗口记账；拍板之前
//! 这里**保留**每窗口的 i18n / 分片 / 首帧记账，只把投递改成定向（`emit_to`，AR-04）。

use std::collections::HashMap;
use std::hash::{Hash as _, Hasher as _};
use std::sync::Arc;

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

/// 字节串指纹（进程内稳定即可：只用于「与上一帧比」，不落盘、不跨进程）。
#[must_use]
pub fn content_hash(bytes: &str) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    bytes.hash(&mut h);
    h.finish()
}

/// 热帧指纹（TS `overlayPolicy.stateContentKey`）：序列化**一次**，返回 `(hash, json)`。
///
/// 调用方传入的热帧不含 `seq`（每帧必变）与 `i18n`（字典另走事件），所以 hash 即内容指纹；
/// `json` 随即交给 [`splice_seq`] 拼成下发载荷，不再二次序列化。
///
/// # Errors
///
/// 序列化失败（理论上 `Map<String, Value>` 不会失败）时返回错误，调用方本帧不发。
pub fn hot_fingerprint(hot: &Map<String, Value>) -> Result<(u64, String), serde_json::Error> {
    let json = serde_json::to_string(hot)?;
    Ok((content_hash(&json), json))
}

/// 在热帧 JSON 前面拼上 `"seq":N`（`{…}` → `{"seq":N,…}`）。
#[must_use]
pub fn splice_seq(seq: i64, hot_json: &str) -> String {
    let body = hot_json
        .strip_prefix('{')
        .and_then(|s| s.strip_suffix('}'))
        .unwrap_or("");
    if body.trim().is_empty() {
        format!("{{\"seq\":{seq}}}")
    } else {
        format!("{{\"seq\":{seq},{body}}}")
    }
}

/// 一片带版本号的分片值。
///
/// `rev` 是身份：同一个分片键下 `rev` 相同 ⇒ 内容相同（不必再比 `Value`）。
/// `value` 用 `Arc` 共享：每帧从存储层取分片不再深拷贝。
#[derive(Debug, Clone)]
pub struct ShardValue {
    pub rev: u64,
    pub value: Arc<Value>,
    /// 已经序列化过的 JSON（按内容取指纹的分片顺手留下，广播时直接复用）
    json: Option<Arc<str>>,
}

impl Default for ShardValue {
    fn default() -> Self {
        Self::by_content(Value::Null)
    }
}

impl ShardValue {
    /// 存储层给出版本号的分片（记忆化命中时 `value` 是同一个 `Arc`）。
    #[must_use]
    pub fn versioned(rev: u64, value: Arc<Value>) -> Self {
        ShardValue {
            rev,
            value,
            json: None,
        }
    }

    /// 没有现成版本号的小分片（settings / bgPool / metaStatsSample）：按序列化内容取指纹。
    #[must_use]
    pub fn by_content(value: Value) -> Self {
        let json = serde_json::to_string(&value).unwrap_or_else(|_| "null".to_string());
        ShardValue {
            rev: content_hash(&json),
            value: Arc::new(value),
            json: Some(Arc::from(json)),
        }
    }

    fn json(&self) -> Arc<str> {
        match &self.json {
            Some(j) => Arc::clone(j),
            None => Arc::from(
                serde_json::to_string(&*self.value).unwrap_or_else(|_| "null".to_string()),
            ),
        }
    }
}

/// 一帧待广播的状态：热帧（不含 `seq`、不含分片）+ 分片。
#[derive(Debug, Clone, Default)]
pub struct StateFrame {
    pub seq: i64,
    /// 热帧：`AppState` 去掉 `seq` / `i18n` / 分片键
    pub hot: Map<String, Value>,
    /// 分片，键取自 [`STATE_SHARD_KEYS`]
    pub shards: Vec<(&'static str, ShardValue)>,
}

impl StateFrame {
    /// 从一份完整 state 拆出帧（`seq` 取自 state；分片一律按内容取指纹）。
    ///
    /// 测试与「只有 `Map` 在手」的路径用；生产广播由 [`crate::app::build_frame`] 直接构造，
    /// 大分片的版本号来自存储层。
    #[must_use]
    pub fn from_state_map(state: &Map<String, Value>) -> Self {
        let (mut hot, shards) = split_state_shards(state);
        let seq = hot.remove("seq").and_then(|v| v.as_i64()).unwrap_or(0);
        hot.remove("i18n");
        let shards = STATE_SHARD_KEYS
            .iter()
            .filter_map(|k| {
                shards
                    .get(*k)
                    .map(|v| (*k, ShardValue::by_content(v.clone())))
            })
            .collect();
        StateFrame { seq, hot, shards }
    }

    /// 合回完整 `AppState`（`get-state` / `--replay` 用）。
    #[must_use]
    pub fn to_state_map(&self) -> Map<String, Value> {
        let mut out = Map::new();
        out.insert("seq".to_string(), Value::from(self.seq));
        for (k, v) in &self.hot {
            out.insert(k.clone(), v.clone());
        }
        for (k, v) in &self.shards {
            out.insert((*k).to_string(), (*v.value).clone());
        }
        out
    }

    fn lang(&self) -> &str {
        self.hot
            .get("lang")
            .and_then(Value::as_str)
            .unwrap_or_default()
    }

    fn shard(&self, key: &str) -> Option<&ShardValue> {
        self.shards.iter().find(|(k, _)| *k == key).map(|(_, v)| v)
    }
}

/// 每个窗口的下发记账（TS 里是三张 `WeakMap`：`i18nPushedLang` / `shardsPushedTo` / `statePushedTo`）。
///
/// 分片只记 revision，不再存值副本。
#[derive(Debug, Default, Clone)]
struct WindowSink {
    i18n_lang: Option<String>,
    shard_revs: Option<HashMap<&'static str, u64>>,
    got_state: bool,
}

/// 单条待发消息。调用方（`app.rs`）按顺序 `emit_str_to(webview_window(label), channel, payload)`。
#[derive(Debug, Clone, PartialEq)]
pub struct Emit {
    /// 目标窗口 label
    pub label: String,
    /// 通道名（[`I18N_CHANNEL`] / [`STATE_SHARD_CHANNEL`] / [`STATE_CHANNEL`]）
    pub channel: &'static str,
    /// 已序列化的 JSON 载荷（同一批热帧所有窗口共用一份）
    pub payload: Arc<str>,
}

impl Emit {
    /// 载荷解析回 `Value`（测试断言用）。
    #[must_use]
    pub fn payload_value(&self) -> Value {
        serde_json::from_str(&self.payload).unwrap_or(Value::Null)
    }
}

/// 广播器：把「谁该收到什么」算清楚，真正的 `emit` 留给调用方。
///
/// 抽成纯状态机是为了能对拍 TS 的三条硬约束（顺序 / 去重 / 补发）而不必起窗口。
#[derive(Debug, Default)]
pub struct Broadcaster {
    sinks: HashMap<String, WindowSink>,
    last_hot_key: Option<u64>,
    /// 分片 JSON 缓存：键 → (revision, json)。同一 revision 只序列化一次。
    shard_json: HashMap<&'static str, (u64, Arc<str>)>,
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

    fn shard_json(&mut self, key: &'static str, shard: &ShardValue) -> Arc<str> {
        if let Some((rev, json)) = self.shard_json.get(key) {
            if *rev == shard.rev {
                return Arc::clone(json);
            }
        }
        let json = shard.json();
        self.shard_json.insert(key, (shard.rev, Arc::clone(&json)));
        json
    }

    /// 一次广播：给 `labels` 里每个还需要更新的窗口算出待发消息（顺序已排好）。
    ///
    /// `i18n` 只在语言与该窗口已持有的不一致时补发；分片只发 revision 变了的；
    /// 热帧内容未变且该窗口已收到过、且没有待发分片时整帧跳过（TS `flushState` 的
    /// `unchanged && !shardsPending && statePushedTo.has(...)`）。
    pub fn flush(&mut self, labels: &[String], frame: &StateFrame, i18n: &Arc<str>) -> Vec<Emit> {
        self.flush_inner(labels, frame, i18n, false)
    }

    fn flush_inner(
        &mut self,
        labels: &[String],
        frame: &StateFrame,
        i18n: &Arc<str>,
        force: bool,
    ) -> Vec<Emit> {
        let Ok((key, hot_json)) = hot_fingerprint(&frame.hot) else {
            tracing::warn!("[broadcast] 热帧序列化失败，本帧不发");
            return Vec::new();
        };
        let unchanged = !force && self.last_hot_key == Some(key);
        self.last_hot_key = Some(key);
        let lang = frame.lang().to_string();
        // 所有窗口共用同一份热帧载荷（懒建：整帧都被跳过时不拼）
        let mut hot_payload: Option<Arc<str>> = None;

        let mut out = Vec::new();
        for label in labels {
            let sent = self.sinks.get(label).and_then(|s| s.shard_revs.clone());
            // 与已发 revision 比对（新窗口 / 刷新后 = 全量）
            let delta: Vec<(&'static str, &ShardValue)> = STATE_SHARD_KEYS
                .iter()
                .filter_map(|k| frame.shard(k).map(|v| (*k, v)))
                .filter(|(k, v)| sent.as_ref().and_then(|m| m.get(k)) != Some(&v.rev))
                .collect();
            let got_state = self.sinks.get(label).is_some_and(|s| s.got_state);
            if unchanged && delta.is_empty() && got_state {
                continue;
            }
            let i18n_stale =
                self.sinks.get(label).and_then(|s| s.i18n_lang.as_deref()) != Some(lang.as_str());
            if i18n_stale {
                out.push(Emit {
                    label: label.clone(),
                    channel: I18N_CHANNEL,
                    payload: Arc::clone(i18n),
                });
            }
            let shard_payload = if delta.is_empty() {
                None
            } else {
                let mut body = String::from("{");
                for (i, (k, v)) in delta.iter().enumerate() {
                    if i > 0 {
                        body.push(',');
                    }
                    body.push('"');
                    body.push_str(k);
                    body.push_str("\":");
                    body.push_str(&self.shard_json(k, v));
                }
                body.push('}');
                Some(body)
            };
            let sink = self.sinks.entry(label.clone()).or_default();
            if i18n_stale {
                sink.i18n_lang = Some(lang.clone());
            }
            if let Some(body) = shard_payload {
                let revs = sink.shard_revs.get_or_insert_with(HashMap::new);
                for (k, v) in &delta {
                    revs.insert(k, v.rev);
                }
                out.push(Emit {
                    label: label.clone(),
                    channel: STATE_SHARD_CHANNEL,
                    payload: Arc::from(body),
                });
            }
            let payload = hot_payload
                .get_or_insert_with(|| Arc::from(splice_seq(frame.seq, &hot_json)))
                .clone();
            out.push(Emit {
                label: label.clone(),
                channel: STATE_CHANNEL,
                payload,
            });
            sink.got_state = true;
        }
        out
    }

    /// 新窗口 / 刷新后立即补发当前快照（TS `pushStateToWindow`，由 `renderer-ready` 触发）。
    ///
    /// 实现就是「只对这一个窗口做一次 flush，并且先把它的记账清空」——保证一定拿到全量。
    /// 补发不动别的窗口的去重水位：热帧指纹在补发前后保持为补发前的值。
    pub fn on_renderer_ready(
        &mut self,
        label: &str,
        frame: &StateFrame,
        i18n: &Arc<str>,
    ) -> Vec<Emit> {
        self.sinks.remove(label);
        let labels = [label.to_string()];
        let saved = self.last_hot_key;
        let out = self.flush_inner(&labels, frame, i18n, true);
        // 补发必须无视「热帧没变」的去重，但它只发给了这一个窗口：
        // 别的窗口还没收到这一帧，水位若被推进，下一次 flush 会误判「没变」而跳过它们
        self.last_hot_key = saved;
        out
    }
}

#[cfg(test)]
mod tests {
    use super::{
        hot_fingerprint, merge_state_shards, splice_seq, split_state_shards, Broadcaster,
        ShardValue, StateFrame, StateShards, I18N_CHANNEL, STATE_CHANNEL, STATE_SHARD_CHANNEL,
        STATE_SHARD_KEYS,
    };
    use serde_json::{json, Map, Value};
    use std::sync::Arc;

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

    fn frame(seq: i64, turn: i64, settings: Value) -> StateFrame {
        StateFrame::from_state_map(&state(seq, turn, settings))
    }

    fn dict() -> Arc<str> {
        Arc::from(r#"{"k":"v"}"#)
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
    fn frame_round_trips_to_the_full_state() {
        let s = state(7, 3, json!({"a":1}));
        let f = StateFrame::from_state_map(&s);
        assert_eq!(f.seq, 7);
        assert!(!f.hot.contains_key("seq"));
        assert_eq!(f.to_state_map(), s);
    }

    #[test]
    fn fingerprint_ignores_seq_and_payload_carries_it() {
        let a = frame(1, 3, json!({}));
        let b = frame(999, 3, json!({}));
        let (ka, ja) = hot_fingerprint(&a.hot).expect("序列化");
        let (kb, _) = hot_fingerprint(&b.hot).expect("序列化");
        assert_eq!(ka, kb, "只有 seq 不同的两帧指纹相同");
        let (kc, _) = hot_fingerprint(&frame(1, 4, json!({})).hot).expect("序列化");
        assert_ne!(ka, kc);
        // 下发载荷 = 同一串热帧 JSON 前面拼上 seq（不再二次序列化）
        let payload: Value = serde_json::from_str(&splice_seq(42, &ja)).expect("合法 JSON");
        assert_eq!(payload["seq"], json!(42));
        assert_eq!(payload["game"]["turn"], json!(3));
        assert_eq!(splice_seq(5, "{}"), r#"{"seq":5}"#);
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
        let out = b.flush(&labels, &frame(1, 1, json!({"a":1})), &dict());
        let channels: Vec<_> = out.iter().map(|e| e.channel).collect();
        assert_eq!(
            channels,
            vec![I18N_CHANNEL, STATE_SHARD_CHANNEL, STATE_CHANNEL]
        );
        // 载荷语义与旧实现一致：字典原样、分片按键、热帧带 seq 且不含分片
        assert_eq!(out[0].payload_value(), json!({"k":"v"}));
        assert_eq!(
            out[1].payload_value(),
            json!({ "settings": {"a":1}, "metaStats": {"a":1}, "bgPool": null })
        );
        let hot = out[2].payload_value();
        assert_eq!(hot["seq"], json!(1));
        assert_eq!(hot["game"]["turn"], json!(1));
        assert!(hot.get("settings").is_none());
    }

    #[test]
    fn unchanged_hot_frame_is_skipped_but_shard_change_still_sends() {
        let mut b = Broadcaster::new();
        let labels = vec!["main".to_string(), "overlay".to_string()];
        b.flush(&labels, &frame(1, 1, json!({"a":1})), &dict());
        // 同样内容、只有 seq 变：两个窗口都跳过
        let again = b.flush(&labels, &frame(2, 1, json!({"a":1})), &dict());
        assert!(again.is_empty(), "热帧没变、分片没变就整帧跳过");
        // settings 变了：热帧仍没变，但分片必须补，且同一批里热帧也跟着发
        let shard_only = b.flush(&labels, &frame(3, 1, json!({"a":2})), &dict());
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
        // 只发变了的那一片
        assert_eq!(
            shard_only[0].payload_value(),
            json!({ "settings": {"a":2} })
        );
        // 热帧真变了：两个窗口各一帧，且共用同一份载荷（只序列化一次）
        let hot = b.flush(&labels, &frame(4, 2, json!({"a":2})), &dict());
        assert_eq!(hot.len(), 2);
        assert!(hot.iter().all(|e| e.channel == STATE_CHANNEL));
        assert!(Arc::ptr_eq(&hot[0].payload, &hot[1].payload));
    }

    /// 分片按 revision 判变：同 rev 视为没变（不看内容），rev 变了才发。
    #[test]
    fn shards_are_compared_by_revision_not_by_value() {
        let mut b = Broadcaster::new();
        let labels = vec!["main".to_string()];
        let mut f = frame(1, 1, json!({"a":1}));
        f.shards
            .push(("cloud", ShardValue::versioned(7, Arc::new(json!({"x":1})))));
        b.flush(&labels, &f, &dict());
        // 同 rev、内容不同：存储层保证同 rev ⇒ 同内容，这里刻意违反以证明不做深比较
        let mut same_rev = frame(2, 2, json!({"a":1}));
        same_rev
            .shards
            .push(("cloud", ShardValue::versioned(7, Arc::new(json!({"x":2})))));
        let out = b.flush(&labels, &same_rev, &dict());
        assert!(
            out.iter().all(|e| e.channel == STATE_CHANNEL),
            "rev 没变不发分片"
        );
        let mut bumped = frame(3, 3, json!({"a":1}));
        bumped
            .shards
            .push(("cloud", ShardValue::versioned(8, Arc::new(json!({"x":2})))));
        let out = b.flush(&labels, &bumped, &dict());
        assert_eq!(out[0].channel, STATE_SHARD_CHANNEL);
        assert_eq!(out[0].payload_value(), json!({ "cloud": {"x":2} }));
    }

    #[test]
    fn i18n_resent_only_on_language_change() {
        let mut b = Broadcaster::new();
        let labels = vec!["main".to_string()];
        b.flush(&labels, &frame(1, 1, json!({"a":1})), &dict());
        assert!(!b.i18n_pending("main", "zh-CN"));
        assert!(b.i18n_pending("main", "en-US"));
        assert!(b.i18n_pending("overlay", "zh-CN"), "没记账的窗口一律欠字典");

        let mut en = state(2, 2, json!({"a":1}));
        en.insert("lang".to_string(), Value::from("en-US"));
        let out = b.flush(&labels, &StateFrame::from_state_map(&en), &dict());
        assert_eq!(out[0].channel, I18N_CHANNEL);
    }

    #[test]
    fn renderer_ready_resends_full_snapshot() {
        let mut b = Broadcaster::new();
        let labels = vec!["main".to_string()];
        b.flush(&labels, &frame(1, 1, json!({"a":1})), &dict());
        // 页面刷新：同样的状态也必须整份重发
        let out = b.on_renderer_ready("main", &frame(2, 1, json!({"a":1})), &dict());
        let ch: Vec<_> = out.iter().map(|e| e.channel).collect();
        assert_eq!(ch, vec![I18N_CHANNEL, STATE_SHARD_CHANNEL, STATE_CHANNEL]);
        // 补发不该污染别的窗口的去重水位：紧接着的一次 flush 仍认为热帧没变
        b.note_i18n_pushed("overlay", "zh-CN");
        let after = b.flush(&["main".to_string()], &frame(3, 1, json!({"a":1})), &dict());
        assert!(after.is_empty());
    }

    /// 补发给刷新的那扇窗之后，别的窗口仍要拿到这一帧新内容。
    ///
    /// 旧实现在补发里把热帧水位推进到新内容：紧接着的广播判「没变」，
    /// 没刷新的窗口（悬浮层）永远停在旧帧上，直到内容再变一次。
    #[test]
    fn renderer_ready_does_not_starve_other_windows_of_a_new_frame() {
        let mut b = Broadcaster::new();
        let labels = vec!["main".to_string(), "overlay".to_string()];
        b.flush(&labels, &frame(1, 1, json!({"a":1})), &dict());
        // 主窗刷新时内容恰好变了（turn 1 → 2）
        let ready = b.on_renderer_ready("main", &frame(2, 2, json!({"a":1})), &dict());
        assert!(ready.iter().any(|e| e.channel == STATE_CHANNEL));
        // 同一份新内容的下一次广播：悬浮层还没收到过 turn 2，必须发给它
        let next = b.flush(&labels, &frame(3, 2, json!({"a":1})), &dict());
        assert!(
            next.iter()
                .any(|e| e.label == "overlay" && e.channel == STATE_CHANNEL),
            "悬浮层被饿死在旧帧上"
        );
    }

    #[test]
    fn forget_drops_bookkeeping() {
        let mut b = Broadcaster::new();
        let labels = vec!["panel-deck".to_string()];
        b.flush(&labels, &frame(1, 1, json!({"a":1})), &dict());
        b.forget("panel-deck");
        assert!(b.i18n_pending("panel-deck", "zh-CN"));
    }
}
