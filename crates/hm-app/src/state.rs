//! 状态装配、分片与广播（`archive/electron-ts:src/main/stateShards.ts` + `main.ts` 的 flushState / broadcast）。
//!
//! # TS → Rust 对应
//!
//! | TS | Rust |
//! | --- | --- |
//! | `stateShards.STATE_SHARD_KEYS` | [`STATE_SHARD_KEYS`]（直接引 `hm_core::types` 的那份，单源） |
//! | `stateShards.splitStateShards` | [`split_state_shards`] |
//! | `stateShards.stateShardDelta` | [`Broadcaster::flush`] 里按 revision 求增量（见下「AR-06」） |
//! | `stateShards.mergeStateShards` | 不移植：只在渲染层（前端 shim）合并 |
//! | `overlayPolicy.stateContentKey` | [`hot_fingerprint`] |
//! | `main.ts:flushState / broadcast` | [`Broadcaster`] |
//! | `main.ts:ensureI18nPushed` | [`Broadcaster::flush`] 的「语言变了才发字典」 |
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
//! # 投递模型（D-4，C1-03）
//!
//! tauri 2.11 的事件投递是「对每个有该事件 JS 监听的 webview 各 `eval` 一次」
//! （`event/listener.rs::emit_js_filter`），**定向** `emit_to(label)` 也不例外：不匹配的窗口
//! 照样把整份载荷当 JS 字面量解析一遍，只是不回调（ids 为空也不短路）。AR-04 把每帧改成
//! 「逐窗定向」之后，K 扇窗每帧就是 K 次 emit × K 次 eval = **K² 次**解析。
//!
//! 所以常规广播一律**全局 emit 一次**（K 次 eval，每窗恰好一次）：
//!
//! - 热帧：内容变了才发；
//! - 分片：只发 revision 变了的那几片（全局一份已发水位）；
//! - 字典：语言变了才发（全局一份已发语言）。
//!
//! **不再按窗口记账**：每扇窗的首帧都由 `get-state`（完整快照，含分片与字典）+
//! `renderer-ready` 补发兜住——两个页面（`index.html` / `overlay.html`）的入口都是
//! 「先订阅三条流 → `getState()` → `onState` → `rendererReady()`」，订阅早于补发，
//! 之后的全局增量不会漏。定向发送只剩 `renderer-ready` 的整份补发（新窗口 / 刷新时各一次）。
//!
//! 前端 shim 的监听仍带本窗口目标（`listenOwn`）：全局事件对它照样命中（tauri
//! `match_any_or_filter` 在无过滤时全放行），而别的定向事件（热键 / 剪贴板 / 聚焦）
//! 不会被它误吃。隐藏窗口照收全局帧——与 AR-04 之前、之后都一样（节流在渲染层的 rAF）。
//!
//! # 成本口径（AR-06）
//!
//! - 热帧**只序列化一次**（不含 `seq`），这串字节的 hash 就是去重指纹；下发载荷在它前面
//!   拼上 `"seq":N`，Tauri 侧走 `emit_str` 不再二次序列化；
//! - 分片带 revision（[`ShardValue::rev`]）：大分片（metaStats / cloud）的 revision 来自
//!   存储层记忆化的版本号，小分片（settings / bgPool / metaStatsSample）按序列化内容取指纹；
//!   判变是整数比较；分片 JSON 按 revision 缓存，同一版本只序列化一次；
//! - i18n 字典的 JSON 在 [`crate::context::I18n`] 载入时就序列化好。
//!
//! 前端收到的三条事件载荷**语义不变**（键集与值相同，只是 `seq` 排到了热帧对象的最前面）。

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

/// 一条消息投到哪里（D-4）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EmitTarget {
    /// 所有有该事件监听的窗口，一次投递（`emit_str`：每个 webview 恰好 eval 一次）。
    All,
    /// 只回调这一扇窗（`emit_str_to(webview_window(label))`）。只给 `renderer-ready` 补发用：
    /// tauri 仍会在每个有监听的 webview 里 eval 一次载荷，所以常规广播不走这条。
    Window(String),
}

/// 单条待发消息。调用方（`app.rs::dispatch`）按顺序投递。
#[derive(Debug, Clone, PartialEq)]
pub struct Emit {
    /// 投递目标
    pub target: EmitTarget,
    /// 通道名（[`I18N_CHANNEL`] / [`STATE_SHARD_CHANNEL`] / [`STATE_CHANNEL`]）
    pub channel: &'static str,
    /// 已序列化的 JSON 载荷
    pub payload: Arc<str>,
}

impl Emit {
    fn all(channel: &'static str, payload: Arc<str>) -> Self {
        Emit {
            target: EmitTarget::All,
            channel,
            payload,
        }
    }

    /// 载荷解析回 `Value`（测试断言用）。
    #[must_use]
    pub fn payload_value(&self) -> Value {
        serde_json::from_str(&self.payload).unwrap_or(Value::Null)
    }
}

/// 广播器：把「这一帧该发什么」算清楚，真正的 `emit` 留给调用方。
///
/// 抽成纯状态机是为了能对拍 TS 的三条硬约束（顺序 / 去重 / 补发）而不必起窗口。
/// 水位是**全局一份**（D-4）：常规广播全局投递，所有窗口收到的是同一串增量。
#[derive(Debug, Default)]
pub struct Broadcaster {
    last_hot_key: Option<u64>,
    /// 已全局发出的分片 revision（键 → rev）
    shard_revs: HashMap<&'static str, u64>,
    /// 已全局发出的字典语言
    i18n_lang: Option<String>,
    /// 分片 JSON 缓存：键 → (revision, json)。同一 revision 只序列化一次。
    shard_json: HashMap<&'static str, (u64, Arc<str>)>,
}

impl Broadcaster {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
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

    /// 把若干分片拼成一条 `state-shard` 载荷（`{"k":v,…}`，各片 JSON 走缓存）。
    fn shard_body(&mut self, shards: &[(&'static str, &ShardValue)]) -> Arc<str> {
        let mut body = String::from("{");
        for (i, (k, v)) in shards.iter().enumerate() {
            if i > 0 {
                body.push(',');
            }
            body.push('"');
            body.push_str(k);
            body.push_str("\":");
            body.push_str(&self.shard_json(k, v));
        }
        body.push('}');
        Arc::from(body)
    }

    /// 一次广播：算出这一帧要**全局**发出的消息（顺序已排好，D-4）。
    ///
    /// `i18n` 只在语言与已发的不一致时补发；分片只发 revision 变了的；热帧内容、分片、
    /// 语言都没变时整帧跳过（TS `flushState` 的 `unchanged && !shardsPending`）。
    /// 与窗口数无关：K 扇窗也只是每条消息一次投递。
    pub fn flush(&mut self, frame: &StateFrame, i18n: &Arc<str>) -> Vec<Emit> {
        let Ok((key, hot_json)) = hot_fingerprint(&frame.hot) else {
            tracing::warn!("[broadcast] 热帧序列化失败，本帧不发");
            return Vec::new();
        };
        let lang = frame.lang();
        let i18n_stale = self.i18n_lang.as_deref() != Some(lang);
        let delta: Vec<(&'static str, &ShardValue)> = STATE_SHARD_KEYS
            .iter()
            .filter_map(|k| frame.shard(k).map(|v| (*k, v)))
            .filter(|(k, v)| self.shard_revs.get(k) != Some(&v.rev))
            .collect();
        if self.last_hot_key == Some(key) && delta.is_empty() && !i18n_stale {
            return Vec::new();
        }
        self.last_hot_key = Some(key);
        let mut out = Vec::with_capacity(3);
        if i18n_stale {
            self.i18n_lang = Some(lang.to_string());
            out.push(Emit::all(I18N_CHANNEL, Arc::clone(i18n)));
        }
        if !delta.is_empty() {
            let body = self.shard_body(&delta);
            for (k, v) in &delta {
                self.shard_revs.insert(k, v.rev);
            }
            out.push(Emit::all(STATE_SHARD_CHANNEL, body));
        }
        out.push(Emit::all(
            STATE_CHANNEL,
            Arc::from(splice_seq(frame.seq, &hot_json)),
        ));
        out
    }

    /// 新窗口 / 刷新后立即补发当前快照（TS `pushStateToWindow`，由 `renderer-ready` 触发）。
    ///
    /// 只定向发给这一扇窗：字典 + 全部分片 + 热帧，一定是全量。**不动全局水位**：
    /// 别的窗口还没收到这一帧，水位若被推进，下一次 [`Broadcaster::flush`] 会误判「没变」
    /// 而跳过它们（旧实现的补发饿死悬浮层就是这么来的）。
    pub fn on_renderer_ready(
        &mut self,
        label: &str,
        frame: &StateFrame,
        i18n: &Arc<str>,
    ) -> Vec<Emit> {
        let Ok((_, hot_json)) = hot_fingerprint(&frame.hot) else {
            tracing::warn!("[broadcast] 热帧序列化失败，补发跳过");
            return Vec::new();
        };
        let target = EmitTarget::Window(label.to_string());
        let shards: Vec<(&'static str, &ShardValue)> = STATE_SHARD_KEYS
            .iter()
            .filter_map(|k| frame.shard(k).map(|v| (*k, v)))
            .collect();
        let mut out = vec![Emit {
            target: target.clone(),
            channel: I18N_CHANNEL,
            payload: Arc::clone(i18n),
        }];
        if !shards.is_empty() {
            out.push(Emit {
                target: target.clone(),
                channel: STATE_SHARD_CHANNEL,
                payload: self.shard_body(&shards),
            });
        }
        out.push(Emit {
            target,
            channel: STATE_CHANNEL,
            payload: Arc::from(splice_seq(frame.seq, &hot_json)),
        });
        out
    }
}

#[cfg(test)]
mod tests {
    use super::{
        hot_fingerprint, splice_seq, split_state_shards, Broadcaster, EmitTarget, ShardValue,
        StateFrame, I18N_CHANNEL, STATE_CHANNEL, STATE_SHARD_CHANNEL, STATE_SHARD_KEYS,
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
    fn broadcast_order_is_i18n_then_shard_then_state() {
        let mut b = Broadcaster::new();
        let out = b.flush(&frame(1, 1, json!({"a":1})), &dict());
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

    /// D-4（C1-03）：常规广播每条消息只投递一次、目标是全局——与窗口数无关。
    /// 旧实现按窗口逐条定向（K 扇窗 K 条），在 tauri 里即 K² 次 eval。
    #[test]
    fn broadcast_is_one_global_emit_per_message() {
        let mut b = Broadcaster::new();
        let first = b.flush(&frame(1, 1, json!({"a":1})), &dict());
        assert_eq!(first.len(), 3, "字典 / 分片 / 热帧各一条");
        assert!(first.iter().all(|e| e.target == EmitTarget::All));
        let next = b.flush(&frame(2, 2, json!({"a":1})), &dict());
        assert_eq!(next.len(), 1, "只有热帧变了：一条全局热帧");
        assert_eq!(next[0].channel, STATE_CHANNEL);
        assert_eq!(next[0].target, EmitTarget::All);
    }

    #[test]
    fn unchanged_hot_frame_is_skipped_but_shard_change_still_sends() {
        let mut b = Broadcaster::new();
        b.flush(&frame(1, 1, json!({"a":1})), &dict());
        // 同样内容、只有 seq 变：整帧跳过
        let again = b.flush(&frame(2, 1, json!({"a":1})), &dict());
        assert!(again.is_empty(), "热帧没变、分片没变就整帧跳过");
        // settings 变了：热帧仍没变，但分片必须补，且同一批里热帧也跟着发
        let shard_only = b.flush(&frame(3, 1, json!({"a":2})), &dict());
        let ch: Vec<_> = shard_only.iter().map(|e| e.channel).collect();
        assert_eq!(ch, vec![STATE_SHARD_CHANNEL, STATE_CHANNEL]);
        // 只发变了的那一片
        assert_eq!(
            shard_only[0].payload_value(),
            json!({ "settings": {"a":2} })
        );
        // 热帧真变了：一条热帧
        let hot = b.flush(&frame(4, 2, json!({"a":2})), &dict());
        assert_eq!(hot.len(), 1);
        assert_eq!(hot[0].channel, STATE_CHANNEL);
    }

    /// 分片按 revision 判变：同 rev 视为没变（不看内容），rev 变了才发。
    #[test]
    fn shards_are_compared_by_revision_not_by_value() {
        let mut b = Broadcaster::new();
        let mut f = frame(1, 1, json!({"a":1}));
        f.shards
            .push(("cloud", ShardValue::versioned(7, Arc::new(json!({"x":1})))));
        b.flush(&f, &dict());
        // 同 rev、内容不同：存储层保证同 rev ⇒ 同内容，这里刻意违反以证明不做深比较
        let mut same_rev = frame(2, 2, json!({"a":1}));
        same_rev
            .shards
            .push(("cloud", ShardValue::versioned(7, Arc::new(json!({"x":2})))));
        let out = b.flush(&same_rev, &dict());
        assert!(
            out.iter().all(|e| e.channel == STATE_CHANNEL),
            "rev 没变不发分片"
        );
        let mut bumped = frame(3, 3, json!({"a":1}));
        bumped
            .shards
            .push(("cloud", ShardValue::versioned(8, Arc::new(json!({"x":2})))));
        let out = b.flush(&bumped, &dict());
        assert_eq!(out[0].channel, STATE_SHARD_CHANNEL);
        assert_eq!(out[0].payload_value(), json!({ "cloud": {"x":2} }));
    }

    #[test]
    fn i18n_resent_only_on_language_change() {
        let mut b = Broadcaster::new();
        let first = b.flush(&frame(1, 1, json!({"a":1})), &dict());
        assert_eq!(first[0].channel, I18N_CHANNEL);
        // 同语言：热帧变了也不再带字典
        let same = b.flush(&frame(2, 2, json!({"a":1})), &dict());
        assert!(same.iter().all(|e| e.channel != I18N_CHANNEL));

        let mut en = state(3, 2, json!({"a":1}));
        en.insert("lang".to_string(), Value::from("en-US"));
        let out = b.flush(&StateFrame::from_state_map(&en), &dict());
        assert_eq!(out[0].channel, I18N_CHANNEL);
        assert_eq!(out[0].target, EmitTarget::All);
    }

    #[test]
    fn renderer_ready_resends_full_snapshot_to_that_window_only() {
        let mut b = Broadcaster::new();
        b.flush(&frame(1, 1, json!({"a":1})), &dict());
        // 页面刷新：同样的状态也必须整份重发，且只发给这一扇窗
        let out = b.on_renderer_ready("main", &frame(2, 1, json!({"a":1})), &dict());
        let ch: Vec<_> = out.iter().map(|e| e.channel).collect();
        assert_eq!(ch, vec![I18N_CHANNEL, STATE_SHARD_CHANNEL, STATE_CHANNEL]);
        assert!(out
            .iter()
            .all(|e| e.target == EmitTarget::Window("main".to_string())));
        // 分片是全量（不是增量）
        assert_eq!(
            out[1].payload_value(),
            json!({ "settings": {"a":1}, "metaStats": {"a":1}, "bgPool": null })
        );
        // 补发不该动全局水位：紧接着的一次广播仍认为热帧没变
        let after = b.flush(&frame(3, 1, json!({"a":1})), &dict());
        assert!(after.is_empty());
    }

    /// 补发给刷新的那扇窗之后，别的窗口仍要拿到这一帧新内容。
    ///
    /// 旧实现在补发里把热帧水位推进到新内容：紧接着的广播判「没变」，
    /// 没刷新的窗口（悬浮层）永远停在旧帧上，直到内容再变一次。
    #[test]
    fn renderer_ready_does_not_starve_other_windows_of_a_new_frame() {
        let mut b = Broadcaster::new();
        b.flush(&frame(1, 1, json!({"a":1})), &dict());
        // 主窗刷新时内容恰好变了（turn 1 → 2），分片也变了
        let ready = b.on_renderer_ready("main", &frame(2, 2, json!({"a":2})), &dict());
        assert!(ready.iter().any(|e| e.channel == STATE_CHANNEL));
        // 同一份新内容的下一次广播：悬浮层还没收到过 turn 2 与新分片，必须全局再发
        let next = b.flush(&frame(3, 2, json!({"a":2})), &dict());
        let ch: Vec<_> = next.iter().map(|e| e.channel).collect();
        assert_eq!(
            ch,
            vec![STATE_SHARD_CHANNEL, STATE_CHANNEL],
            "悬浮层被饿死在旧帧上"
        );
        assert!(next.iter().all(|e| e.target == EmitTarget::All));
    }
}
