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
//! | `overlayPolicy.stateContentKey` | [`StateFrame::hot_key`] |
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
//! - 热帧**只序列化一次**（不含 `seq`）：由类型化 `AppState` 经 [`hot_frame_json`] 直接写成
//!   JSON 串（C1-08，不再经 `Value` 树），这串字节的 hash 就是去重指纹；下发载荷在它前面
//!   拼上 `"seq":N`，Tauri 侧走 `emit_str` 不再二次序列化；
//! - 分片带 revision（[`ShardValue::rev`]）：metaStats / cloud 用存储层记忆化的版本号，
//!   settings 用 `SettingsStore` 的修订号、bgPool 用引擎的池身份、metaStatsSample 用布尔值本身
//!   （C1-08：不再每帧克隆 + 序列化取指纹）；判变是整数比较；分片 JSON 按 revision 缓存，
//!   同一版本只序列化一次；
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
///
/// 热帧只以 JSON 串的形态存在（C1-08）：生产由 [`hot_frame_json`] 从类型化 `AppState`
/// 一次写成，指纹随即算好；广播器只拼 `seq`，不再二次序列化。
#[derive(Debug, Clone)]
pub struct StateFrame {
    pub seq: i64,
    /// 热帧 JSON：`AppState` 去掉 `seq` / `i18n` / 分片键
    pub hot_json: Arc<str>,
    /// `hot_json` 的内容指纹（TS `overlayPolicy.stateContentKey`；不含 `seq`）
    pub hot_key: u64,
    /// 本帧语言（`i18n` 事件的判变依据）
    pub lang: String,
    /// 分片，键取自 [`STATE_SHARD_KEYS`]
    pub shards: Vec<(&'static str, ShardValue)>,
    /// 构筑云统计的入参，取自本帧快照（C1-05：下发后据此排云侧刷新，不再在 `Ctx` 内重算三件 VM）。
    /// 只有 [`crate::app::compose_frame`] 装得出；其余构造路径为 `None`。
    pub cloud_keys: Option<crate::engine::ConstructedCloudKeys>,
}

impl StateFrame {
    /// 由已写好的热帧 JSON 装一帧（指纹在这里算一次）。
    #[must_use]
    pub fn new(
        seq: i64,
        hot_json: String,
        lang: String,
        shards: Vec<(&'static str, ShardValue)>,
    ) -> Self {
        StateFrame {
            seq,
            hot_key: content_hash(&hot_json),
            hot_json: Arc::from(hot_json),
            lang,
            shards,
            cloud_keys: None,
        }
    }

    /// 从一份完整 state 拆出帧（`seq` 取自 state；分片一律按内容取指纹）。
    ///
    /// 测试与「只有 `Map` 在手」的路径用；生产广播由 [`crate::app::compose_frame`] 直接构造，
    /// 大分片的版本号来自存储层。
    #[must_use]
    pub fn from_state_map(state: &Map<String, Value>) -> Self {
        let (mut hot, shards) = split_state_shards(state);
        let seq = hot.remove("seq").and_then(|v| v.as_i64()).unwrap_or(0);
        hot.remove("i18n");
        let lang = hot
            .get("lang")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let shards = STATE_SHARD_KEYS
            .iter()
            .filter_map(|k| {
                shards
                    .get(*k)
                    .map(|v| (*k, ShardValue::by_content(v.clone())))
            })
            .collect();
        let hot_json = serde_json::to_string(&hot).unwrap_or_else(|_| "{}".to_string());
        StateFrame::new(seq, hot_json, lang, shards)
    }

    /// 热帧解析回 `Map`（`get-state` / `--replay` / 测试用；广播路径不走这里）。
    #[must_use]
    pub fn hot_map(&self) -> Map<String, Value> {
        serde_json::from_str(&self.hot_json).unwrap_or_default()
    }

    /// 合回完整 `AppState`（`get-state` / `--replay` 用）。
    #[must_use]
    pub fn to_state_map(&self) -> Map<String, Value> {
        let mut out = Map::new();
        out.insert("seq".to_string(), Value::from(self.seq));
        for (k, v) in self.hot_map() {
            out.insert(k, v);
        }
        for (k, v) in &self.shards {
            out.insert((*k).to_string(), (*v.value).clone());
        }
        out
    }

    fn shard(&self, key: &str) -> Option<&ShardValue> {
        self.shards.iter().find(|(k, _)| *k == key).map(|(_, v)| v)
    }
}

/* ─────────────────────── 热帧直出（C1-08） ─────────────────────── */

/// 热帧里不出现的顶层键：`seq`（每帧必变，下发时再拼）、`i18n`（字典另走事件）与全部分片键。
#[must_use]
pub fn is_hot_skipped(key: &str) -> bool {
    key == "seq" || key == "i18n" || STATE_SHARD_KEYS.contains(&key)
}

/// 把类型化的整帧 `AppState` **直接**写成热帧 JSON（C1-08）。
///
/// 顶层结构体的字段逐个写，[`is_hot_skipped`] 的键整键跳过；字段序 = 结构体声明序，
/// 与旧路径（`to_value` → 保序 `Map` 摘键 → `to_string`）逐字节相同
/// （`hot_frame_json_matches_the_value_tree_path` 对拍）。旧路径每帧两遍序列化外加一棵
/// `Value` 树，全在 `Ctx` 锁内。
///
/// # Errors
///
/// `state` 不是结构体（热帧只接受顶层结构体）或字段序列化失败。
pub fn hot_frame_json<T: serde::Serialize + ?Sized>(
    state: &T,
) -> Result<String, serde_json::Error> {
    let mut out: Vec<u8> = Vec::with_capacity(16 * 1024);
    state.serialize(HotFilter {
        inner: &mut serde_json::Serializer::new(&mut out),
    })?;
    String::from_utf8(out).map_err(<serde_json::Error as serde::ser::Error>::custom)
}

fn not_a_struct() -> serde_json::Error {
    <serde_json::Error as serde::ser::Error>::custom("热帧只接受顶层结构体")
}

/// [`hot_frame_json`] 的顶层包装：只认结构体，别的形态一律报错。
struct HotFilter<S> {
    inner: S,
}

/// 热帧的顶层字段：跳过 [`is_hot_skipped`] 的键，其余照写进 JSON 对象。
struct HotFields<M> {
    map: M,
}

impl<M> serde::ser::SerializeStruct for HotFields<M>
where
    M: serde::ser::SerializeMap<Ok = (), Error = serde_json::Error>,
{
    type Ok = ();
    type Error = serde_json::Error;

    fn serialize_field<T: ?Sized + serde::Serialize>(
        &mut self,
        key: &'static str,
        value: &T,
    ) -> Result<(), serde_json::Error> {
        if is_hot_skipped(key) {
            return Ok(());
        }
        self.map.serialize_entry(key, value)
    }

    fn end(self) -> Result<(), serde_json::Error> {
        self.map.end()
    }
}

type NoCompound = serde::ser::Impossible<(), serde_json::Error>;

impl<S> serde::Serializer for HotFilter<S>
where
    S: serde::Serializer<Ok = (), Error = serde_json::Error>,
{
    type Ok = ();
    type Error = serde_json::Error;
    type SerializeSeq = NoCompound;
    type SerializeTuple = NoCompound;
    type SerializeTupleStruct = NoCompound;
    type SerializeTupleVariant = NoCompound;
    type SerializeMap = NoCompound;
    type SerializeStruct = HotFields<S::SerializeMap>;
    type SerializeStructVariant = NoCompound;

    fn serialize_struct(
        self,
        _name: &'static str,
        _len: usize,
    ) -> Result<Self::SerializeStruct, serde_json::Error> {
        Ok(HotFields {
            map: self.inner.serialize_map(None)?,
        })
    }

    fn serialize_bool(self, _v: bool) -> Result<(), serde_json::Error> {
        Err(not_a_struct())
    }
    fn serialize_i8(self, _v: i8) -> Result<(), serde_json::Error> {
        Err(not_a_struct())
    }
    fn serialize_i16(self, _v: i16) -> Result<(), serde_json::Error> {
        Err(not_a_struct())
    }
    fn serialize_i32(self, _v: i32) -> Result<(), serde_json::Error> {
        Err(not_a_struct())
    }
    fn serialize_i64(self, _v: i64) -> Result<(), serde_json::Error> {
        Err(not_a_struct())
    }
    fn serialize_u8(self, _v: u8) -> Result<(), serde_json::Error> {
        Err(not_a_struct())
    }
    fn serialize_u16(self, _v: u16) -> Result<(), serde_json::Error> {
        Err(not_a_struct())
    }
    fn serialize_u32(self, _v: u32) -> Result<(), serde_json::Error> {
        Err(not_a_struct())
    }
    fn serialize_u64(self, _v: u64) -> Result<(), serde_json::Error> {
        Err(not_a_struct())
    }
    fn serialize_f32(self, _v: f32) -> Result<(), serde_json::Error> {
        Err(not_a_struct())
    }
    fn serialize_f64(self, _v: f64) -> Result<(), serde_json::Error> {
        Err(not_a_struct())
    }
    fn serialize_char(self, _v: char) -> Result<(), serde_json::Error> {
        Err(not_a_struct())
    }
    fn serialize_str(self, _v: &str) -> Result<(), serde_json::Error> {
        Err(not_a_struct())
    }
    fn serialize_bytes(self, _v: &[u8]) -> Result<(), serde_json::Error> {
        Err(not_a_struct())
    }
    fn serialize_none(self) -> Result<(), serde_json::Error> {
        Err(not_a_struct())
    }
    fn serialize_some<T: ?Sized + serde::Serialize>(
        self,
        _value: &T,
    ) -> Result<(), serde_json::Error> {
        Err(not_a_struct())
    }
    fn serialize_unit(self) -> Result<(), serde_json::Error> {
        Err(not_a_struct())
    }
    fn serialize_unit_struct(self, _name: &'static str) -> Result<(), serde_json::Error> {
        Err(not_a_struct())
    }
    fn serialize_unit_variant(
        self,
        _name: &'static str,
        _variant_index: u32,
        _variant: &'static str,
    ) -> Result<(), serde_json::Error> {
        Err(not_a_struct())
    }
    fn serialize_newtype_struct<T: ?Sized + serde::Serialize>(
        self,
        _name: &'static str,
        _value: &T,
    ) -> Result<(), serde_json::Error> {
        Err(not_a_struct())
    }
    fn serialize_newtype_variant<T: ?Sized + serde::Serialize>(
        self,
        _name: &'static str,
        _variant_index: u32,
        _variant: &'static str,
        _value: &T,
    ) -> Result<(), serde_json::Error> {
        Err(not_a_struct())
    }
    fn serialize_seq(self, _len: Option<usize>) -> Result<NoCompound, serde_json::Error> {
        Err(not_a_struct())
    }
    fn serialize_tuple(self, _len: usize) -> Result<NoCompound, serde_json::Error> {
        Err(not_a_struct())
    }
    fn serialize_tuple_struct(
        self,
        _name: &'static str,
        _len: usize,
    ) -> Result<NoCompound, serde_json::Error> {
        Err(not_a_struct())
    }
    fn serialize_tuple_variant(
        self,
        _name: &'static str,
        _variant_index: u32,
        _variant: &'static str,
        _len: usize,
    ) -> Result<NoCompound, serde_json::Error> {
        Err(not_a_struct())
    }
    fn serialize_map(self, _len: Option<usize>) -> Result<NoCompound, serde_json::Error> {
        Err(not_a_struct())
    }
    fn serialize_struct_variant(
        self,
        _name: &'static str,
        _variant_index: u32,
        _variant: &'static str,
        _len: usize,
    ) -> Result<NoCompound, serde_json::Error> {
        Err(not_a_struct())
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
        let key = frame.hot_key;
        let lang = frame.lang.as_str();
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
            Arc::from(splice_seq(frame.seq, &frame.hot_json)),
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
            payload: Arc::from(splice_seq(frame.seq, &frame.hot_json)),
        });
        out
    }
}

#[cfg(test)]
mod tests {
    use super::{
        hot_frame_json, is_hot_skipped, splice_seq, split_state_shards, Broadcaster, EmitTarget,
        ShardValue, StateFrame, I18N_CHANNEL, STATE_CHANNEL, STATE_SHARD_CHANNEL, STATE_SHARD_KEYS,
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
        assert_eq!(f.lang, "zh-CN");
        assert!(!f.hot_map().contains_key("seq"));
        assert!(!f.hot_map().contains_key("settings"));
        assert_eq!(f.to_state_map(), s);
    }

    #[test]
    fn fingerprint_ignores_seq_and_payload_carries_it() {
        let a = frame(1, 3, json!({}));
        let b = frame(999, 3, json!({}));
        assert_eq!(a.hot_key, b.hot_key, "只有 seq 不同的两帧指纹相同");
        assert_ne!(a.hot_key, frame(1, 4, json!({})).hot_key);
        // 下发载荷 = 同一串热帧 JSON 前面拼上 seq（不再二次序列化）
        let payload: Value = serde_json::from_str(&splice_seq(42, &a.hot_json)).expect("合法 JSON");
        assert_eq!(payload["seq"], json!(42));
        assert_eq!(payload["game"]["turn"], json!(3));
        assert_eq!(splice_seq(5, "{}"), r#"{"seq":5}"#);
    }

    /// C1-08：热帧由类型化 `AppState` 一次直出，与旧路径（`to_value` → 摘键 → `to_string`）
    /// 逐字节相同——字段序、`null` 的写法、浮点与整数的形态都不变。
    #[test]
    fn hot_frame_json_matches_the_value_tree_path() {
        use hm_core::types::{AppState, CardsDbVM, GameVM, HsVM};
        let mut st = AppState {
            seq: 41,
            arena_revision: 3,
            matches_revision: 9,
            lang: "zh-CN".to_string(),
            game: GameVM {
                in_game: true,
                turn: 7,
                ..GameVM::default()
            },
            hs: HsVM {
                app_version: Some("0.9.0".to_string()),
                ..HsVM::default()
            },
            cards_db: CardsDbVM {
                count: 12,
                ..CardsDbVM::default()
            },
            meta_stats_sample: true,
            ..AppState::default()
        };
        st.i18n.insert("k".to_string(), "v".to_string());
        let direct = hot_frame_json(&st).expect("直出");
        let Value::Object(mut tree) = serde_json::to_value(&st).expect("旧路径") else {
            unreachable!()
        };
        tree.retain(|k, _| !is_hot_skipped(k));
        let old = serde_json::to_string(&tree).expect("旧路径");
        assert_eq!(direct, old);
        let parsed: Value = serde_json::from_str(&direct).expect("合法 JSON");
        for key in [
            "seq",
            "i18n",
            "settings",
            "bgPool",
            "metaStatsSample",
            "cloud",
        ] {
            assert!(parsed.get(key).is_none(), "{key} 不进热帧");
        }
        assert_eq!(parsed["game"]["turn"], json!(7));
        // 非结构体一律拒绝（热帧只接受顶层结构体）
        assert!(hot_frame_json(&json!({"a": 1})).is_err());
        assert!(hot_frame_json(&3_i64).is_err());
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
