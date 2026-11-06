//! 状态装配、分片与广播（`archive/electron-ts:src/main/stateShards.ts` + `main.ts` 的 flushState / broadcast）。
//!
//! # TS → Rust 对应
//!
//! | TS | Rust |
//! | --- | --- |
//! | `stateShards.STATE_SHARD_KEYS` | [`STATE_SHARD_KEYS`]（直接引 `hm_core::types` 的那份，单源） |
//! | `stateShards.splitStateShards` | 生产不再拆：[`crate::app::compose_frame`] 分开写热帧与分片；`split_state_shards` 只留给测试 |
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
//! # 每窗 Channel（WASM 批 0 ②，w0-channel）
//!
//! 全局 emit 一次仍是「K 扇窗各 eval 一次整份载荷」：载荷被当 JS 字面量解析，进 wasm 还要再过一次
//! 边界（台账 `ir2/raw/C.md` §4.3「热帧反序列化成本」）。现在渲染层先经 `subscribe-state-stream`
//! 交上一条 `tauri::ipc::Channel`（[`FrameChannels`]，按窗口 label 一条），三条流改为往各窗自己的
//! Channel 写**原始字节**（`hm_core::ipc::encode_stream_message`：1 字节流标签 + 与事件载荷逐字节
//! 相同的 JSON），渲染层自己解析；`renderer-ready` 的定向补发同样走那扇窗的 Channel。
//!
//! - **回落**：没订阅的窗口（替身宿主没有 `Channel`、订阅被拒）照旧收事件——全局 emit 照发，
//!   tauri 只在**有该事件 JS 监听**的 webview 里 eval（`emit_js_filter`），订阅了 Channel 的窗口
//!   不挂事件监听，于是不再解析事件载荷；定向补发对没订阅的窗口仍走 `emit_str_to`。
//! - **清理**：窗口销毁、页面开始重新加载（`on_page_load` 的 `Started`，含 WebView2 渲染进程崩溃后的
//!   reload）、窗口已不在、写失败——四种情形都把那扇窗的订阅摘掉，宿主不再往死 Channel 写；页面重载后
//!   新页面重新订阅即换上新 Channel。
//! - **锁序**：订阅表是 `AppContext` 上一把带秩锁（[`crate::lock_order::LockRank::FrameChannels`]，
//!   排在全部存储锁之后、`Ctx` 之前）：投递时持着广播锁取它（正序），`Ctx` 锁内不得碰它（debug 断言）；
//!   持着它只做 Channel 投递 / 换表项，不取任何带秩锁。
//!
//! # 按窗口裁剪（r10-gaps-b）
//!
//! 每窗 Channel 之后，同一条热帧可以按窗口给不同的字节：帧装配（[`crate::app::compose_frame`]）把「只给部分窗口」
//! 的顶层字段（[`ScopedField`]）先从 `AppState` 上摘下、单独序列化，其余字段照旧只序列化一次，再由
//! [`assemble_scoped`] 按受众（[`FrameAudience`]：主窗 / 悬浮层与独立面板）拼回：
//!
//! - [`StateFrame`] 的 `hot_json` 是**全量**（各受众字段的并集）：没声明受众的 `get-state`、事件回落（没订阅 Channel 的窗口，
//!   tauri 的全局 emit 没法按窗口给不同载荷）、去重指纹都用它——任一受众的内容变了，全量必然变；
//! - [`StateFrame`] 的 `views` 是与全量不同的受众裁剪版；广播器把它们挂在热帧那条 [`Emit::views`] 上，
//!   [`FrameChannels::deliver`] 按订阅窗口的受众挑字节（没列出的受众收全量）；
//! - 字典不裁剪；热帧照旧每次广播都发给每扇窗（渲染层靠热帧确认挂起的分片 / 字典，不能按受众跳过）；分片只对
//!   「只收部分顶层键」的受众裁（见下「订阅时声明受众」），其余受众收全量。
//!
//! 两类对称（`app::scoped_fields`）：
//!
//! - **主窗专属**：`status.page` / `status.onboarding`（状态页整页 + 首启引导，每帧 3–6 KB）——悬浮层 / 面板的帧只留
//!   `status.health` / `status.arenaContext`；
//! - **悬浮层类专属**（[`ScopedField::overlay_only`]）：`overlay`（批 4 `OverlayVM`）——主窗的帧整键不带；批 4 的
//!   `counterBadges`、批 5 的 `bgPanel`（战棋面板，只在有战棋 VM 的帧里有）照此一行挂上。
//!
//! # 订阅时声明受众（r14-frame-keys）
//!
//! 受众缺省按窗口 label 定（[`FrameAudience::of_label`]）。`subscribe-state-stream` 可以带 `audience`
//! （[`FrameAudience::of_subscription`]）：hm-ui 主窗包声明 `hm_core::ipc::STATE_STREAM_AUDIENCE_MAIN`，这条订阅的受众
//! 换成 [`FrameAudience::MainProjection`]——只收主窗投影解的顶层键（`hm_core::ipc::MAIN_PROJECTION_KEYS`，
//! [`FrameAudience::keeps`]）：
//!
//! - 热帧按 [`HotBody`] 记下的字段区间挑字段（不再序列化一遍），少对局态 `secrets` / `grave` / `board` / `counters` /
//!   `effects` / `discover` / `bg` 与悬浮层类字段；
//! - 分片少 `metaStats` / `metaStatsSources` / `metaStatsSample` / `bgPool`（这一批里只有这几片变了时写 `{}`）。
//!
//! TS 桥（r15 起只剩悬浮层 / 独立面板窗；TS 主窗已删）恒不声明，收到的字节与改造前相同；事件回落不按订阅区分，
//! 仍是全量（全局 emit 只有一份载荷；hm-ui 主窗在真宿主上走 Channel，只在替身宿主没有 `core.Channel`、或订阅失败时回落，
//! 由 hm-ui 合帧器的键集兜住）。
//!
//! `get-state` 也可带同一声明（r14-getstate-audience，`ipc::core::get_state`）：归一同订阅
//! （[`FrameAudience::of_subscription`]），回包由 [`StateFrame::to_state_map_for`] 按受众合回——主窗投影只带
//! `MAIN_PROJECTION_KEYS` 与字典；没声明 / 不适用时就是 [`StateFrame::to_state_map`]，与改造前逐字节相同。
//!
//! # 成本口径（AR-06）
//!
//! - 热帧**只序列化一次**（不含 `seq`）：由类型化 `AppState` 经 [`hot_frame_body`] 直接写成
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
use std::time::{Duration, Instant};

use hm_core::ipc::{encode_stream_message, StreamKind};
use serde_json::{Map, Value};
use tauri::ipc::{Channel, InvokeResponseBody};

pub use hm_core::types::STATE_SHARD_KEYS;

/// 主进程 → 渲染层的分片推送通道（TS `STATE_SHARD_CHANNEL`）。
pub const STATE_SHARD_CHANNEL: &str = "state-shard";
/// 热帧通道。
pub const STATE_CHANNEL: &str = "state";
/// i18n 字典通道（M-04：字典不随每帧广播）。
pub const I18N_CHANNEL: &str = "i18n";

/// 一份分片集合：键取自 [`STATE_SHARD_KEYS`]。
pub type StateShards = Map<String, Value>;

/// 把整份 state 拆成「热帧」与「分片」（TS `splitStateShards`；只剩测试用）。
///
/// 先整份克隆（`Map` 的克隆连值树一起复制），再把分片键从克隆里挪进分片表。
#[cfg(test)]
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

/// 从一份引擎快照提取构筑云统计上下文，组帧前据此安排刷新。
///
/// 从 `engine.rs` 搬来（WP-2C W1 / P1-3，切法 B6）：帧层不再反向依赖引擎。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ConstructedCloudKeys {
    /// 当前卡组的 `(cardId, initial)`。
    pub deck_cards: Vec<(String, i64)>,
    /// 当前卡组的英雄 dbfId（对局外反查职业用）。
    pub deck_hero_dbf: Option<i64>,
    /// `coin` / `play`。
    pub coin_play: Option<&'static str>,
    pub opp_class: Option<String>,
    pub in_game: bool,
    pub game_type: Option<String>,
    pub format_type: Option<String>,
    pub my_class: Option<String>,
}

impl ConstructedCloudKeys {
    /// 从本帧快照取（C1-05），复用已经算好的 `game` / `deck` / `opp`。
    #[must_use]
    pub fn from_snapshot(snapshot: &hm_core::types::AppState) -> Self {
        Self::from_parts(
            &snapshot.game,
            snapshot.deck.as_ref(),
            snapshot.opp.klass.clone(),
        )
    }

    pub(crate) fn from_parts(
        game: &hm_core::types::GameVM,
        deck: Option<&hm_core::types::DeckVM>,
        opp_class: Option<String>,
    ) -> Self {
        ConstructedCloudKeys {
            deck_cards: deck.map_or_else(Vec::new, |d| {
                d.cards
                    .iter()
                    .map(|c| (c.card_id.clone(), c.initial))
                    .collect()
            }),
            deck_hero_dbf: deck.and_then(|d| d.hero_dbf),
            coin_play: game.coin_play.map(|c| match c {
                hm_core::types::CoinPlay::Coin => "coin",
                hm_core::types::CoinPlay::Play => "play",
            }),
            opp_class,
            in_game: game.in_game,
            game_type: game.game_type.clone(),
            format_type: game.format_type.clone(),
            my_class: game.my_class.clone(),
        }
    }
}

/// 一帧待广播的状态：热帧（不含 `seq`、不含分片）+ 分片。
///
/// 热帧只以 JSON 串的形态存在（C1-08）：生产由 [`hot_frame_body`] 从类型化 `AppState` 一次写成、
/// [`assemble_scoped`] 按受众拼好后交给 [`StateFrame::new`]，指纹随即算好；广播器只拼 `seq`，不再二次序列化。
/// 热帧与裁剪版只在构造时写入、不对外开放写：换了热帧却没重算 `hot_key`，去重就失效了。
#[derive(Debug, Clone)]
pub struct StateFrame {
    pub seq: i64,
    /// 热帧 JSON：`AppState` 去掉 `seq` / `i18n` / 分片键
    hot_json: Arc<str>,
    /// `hot_json` 的内容指纹（TS `overlayPolicy.stateContentKey`；不含 `seq`）
    pub hot_key: u64,
    /// 本帧语言（`i18n` 事件的判变依据）
    pub lang: String,
    /// 分片，键取自 [`STATE_SHARD_KEYS`]
    pub shards: Vec<(&'static str, ShardValue)>,
    /// 按受众裁剪过的热帧 JSON（不含 `seq`；见模块头「按窗口裁剪」）：只列与全量热帧不同的受众，
    /// 经每窗 Channel 投给该受众的窗口时代替全量。
    views: Vec<(FrameAudience, Arc<str>)>,
}

impl StateFrame {
    /// 由拼好的热帧装一帧：`hot` 是 [`assemble_scoped`] 的出口（全量 + 各受众裁剪版），指纹在这里算一次。
    #[must_use]
    pub fn new(
        seq: i64,
        hot: (String, Vec<(FrameAudience, Arc<str>)>),
        lang: String,
        shards: Vec<(&'static str, ShardValue)>,
    ) -> Self {
        let (hot_json, views) = hot;
        StateFrame {
            seq,
            hot_key: content_hash(&hot_json),
            hot_json: Arc::from(hot_json),
            lang,
            shards,
            views,
        }
    }

    /// 全量热帧 JSON（不含 `seq`）。
    #[cfg(test)]
    pub(crate) fn hot_json(&self) -> &str {
        &self.hot_json
    }

    /// 各受众的裁剪版（见字段文档）。
    #[cfg(test)]
    pub(crate) fn views(&self) -> &[(FrameAudience, Arc<str>)] {
        &self.views
    }

    /// 从一份完整 state 拆出帧（`seq` 取自 state；分片一律按内容取指纹；没有裁剪版）。
    ///
    /// 只给测试用；生产广播由 [`crate::app::compose_frame`] 直接构造，大分片的版本号来自存储层。
    #[cfg(test)]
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
        StateFrame::new(seq, (hot_json, Vec::new()), lang, shards)
    }

    /// 热帧解析回 `Map`（`get-state` / `--replay` / 测试用；广播路径不走这里）。
    #[must_use]
    pub fn hot_map(&self) -> Map<String, Value> {
        self.parse_hot(&self.hot_json, None)
    }

    /// 把一份热帧解析回 `Map`。热帧来自类型化 `AppState` 的直出，解析不了说明拼装出口坏了：记 error
    /// （带帧序号与受众），这一帧按空热帧合回，分片与 `seq` 照给。
    fn parse_hot(&self, json: &str, audience: Option<FrameAudience>) -> Map<String, Value> {
        serde_json::from_str(json).unwrap_or_else(|e| {
            tracing::error!(
                seq = self.seq,
                bytes = json.len(),
                "[broadcast] 热帧（受众 {audience:?}）解析回对象失败，按空热帧合回：{e}"
            );
            Map::new()
        })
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

    /// 按受众合回的完整 `AppState`（`get-state` 带了受众声明时用，r14-getstate-audience）。
    ///
    /// - 不按键裁的受众（[`FrameAudience::keeps`] 为 `None`：没声明的主窗、悬浮层类）就是 [`Self::to_state_map`]：热帧取
    ///   **全量**，与改造前逐字节相同。`get-state` 从来不按 label 裁 `status.page` 和悬浮层类字段，这里也不裁。
    /// - 只收部分顶层键的受众（[`FrameAudience::MainProjection`]）：热帧取它经 Channel 收的那份裁剪版，
    ///   分片只留它收的，同一张键表。没有它那份裁剪版的帧按全量取，再按键裁。
    ///   键集与值都同它经 Channel 收到的 `renderer-ready` 整份补发。
    #[must_use]
    pub fn to_state_map_for(&self, audience: FrameAudience) -> Map<String, Value> {
        if audience.keeps().is_none() {
            return self.to_state_map();
        }
        let hot_json = self
            .views
            .iter()
            .find(|(a, _)| *a == audience)
            .map_or(&*self.hot_json, |(_, json)| &**json);
        let hot = self.parse_hot(hot_json, Some(audience));
        let mut out = Map::new();
        out.insert("seq".to_string(), Value::from(self.seq));
        for (k, v) in hot {
            if audience.keeps_key(&k) {
                out.insert(k, v);
            }
        }
        for (k, v) in &self.shards {
            if audience.keeps_key(k) {
                out.insert((*k).to_string(), (*v.value).clone());
            }
        }
        out
    }

    fn shard(&self, key: &str) -> Option<&ShardValue> {
        self.shards.iter().find(|(k, _)| *k == key).map(|(_, v)| v)
    }

    /// 各受众裁剪版的热帧载荷（前面拼上 `seq`，同全量载荷）。
    fn view_payloads(&self) -> Vec<(FrameAudience, Arc<str>)> {
        self.views
            .iter()
            .map(|(audience, json)| (*audience, Arc::from(splice_seq(self.seq, json))))
            .collect()
    }
}

/* ─────────────────────── 按窗口裁剪（r10-gaps-b） ─────────────────────── */

/// 热帧的受众（见模块头「按窗口裁剪」「订阅时声明受众」）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameAudience {
    /// 主窗（label [`hm_domain::labels::MAIN_LABEL`]），订阅时没声明受众（r15 删 TS 主窗前的 TS 桥；现只剩协议兜底）
    Main,
    /// 悬浮层与独立面板（都加载 `overlay.html`，同一套渲染层）
    Overlay,
    /// 主窗、订阅时声明了按主窗投影解帧（hm-ui 主窗包，`hm_core::ipc::STATE_STREAM_AUDIENCE_MAIN`）：
    /// 只收 [`Self::keeps`] 里的顶层键
    MainProjection,
}

/// [`FrameAudience::MainProjection`] 收的顶层键（契约单源，hm-ui 合帧器用同一张表）。
const MAIN_PROJECTION: &[&str] = &hm_core::ipc::MAIN_PROJECTION_KEYS;

impl FrameAudience {
    /// 全部受众（[`assemble_scoped`] 逐个算裁剪版）。
    pub const ALL: [FrameAudience; 3] = [
        FrameAudience::Main,
        FrameAudience::Overlay,
        FrameAudience::MainProjection,
    ];

    /// 窗口 label → 受众：主窗之外一律按悬浮层。
    #[must_use]
    pub fn of_label(label: &str) -> Self {
        if label == hm_domain::labels::MAIN_LABEL {
            FrameAudience::Main
        } else {
            FrameAudience::Overlay
        }
    }

    /// 订阅时的受众（`subscribe-state-stream` 的 `audience` 入参）：主窗声明了
    /// `hm_core::ipc::STATE_STREAM_AUDIENCE_MAIN` 才是 [`FrameAudience::MainProjection`]；没声明（TS 桥恒不传）、`null`、
    /// 不认识的值、非主窗声明主窗投影，一律照旧按 label（[`Self::of_label`]）——声明只会让宿主少写，不会多给。
    #[must_use]
    pub fn of_subscription(label: &str, declared: Option<&Value>) -> Self {
        let by_label = Self::of_label(label);
        match declared {
            None | Some(Value::Null) => by_label,
            Some(Value::String(s))
                if s.as_str() == hm_core::ipc::STATE_STREAM_AUDIENCE_MAIN
                    && by_label == FrameAudience::Main =>
            {
                FrameAudience::MainProjection
            }
            Some(other) => {
                tracing::warn!(
                    "[broadcast] 窗口 {label} 声明的状态流受众 {other} 不适用，按窗口 label 收帧"
                );
                by_label
            }
        }
    }

    /// 只收部分顶层键的受众：`Some(键表)`（线上名）——热帧与分片都只写表里的键；`None` = 不按键裁（按受众给不同值的
    /// 字段另见 [`ScopedField`]）。
    #[must_use]
    pub fn keeps(self) -> Option<&'static [&'static str]> {
        match self {
            FrameAudience::MainProjection => Some(MAIN_PROJECTION),
            FrameAudience::Main | FrameAudience::Overlay => None,
        }
    }

    /// 这个受众收不收顶层键 `key`。
    fn keeps_key(self, key: &str) -> bool {
        self.keeps().is_none_or(|keys| keys.contains(&key))
    }
}

/// 只给部分受众的一个顶层字段：帧装配时从 `AppState` 上摘下、单独序列化（`app::scoped_fields`），再由
/// [`assemble_scoped`] 按受众拼回热帧。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScopedField {
    /// 顶层键（线上名）
    pub key: &'static str,
    /// 全量版的值 JSON（`None` = 全量里也不带这个键）
    pub full: Option<String>,
    /// 各受众的值 JSON：列出的受众收这里的版本（`None` = 该受众整键不带），没列出的受众收全量版
    pub views: Vec<(FrameAudience, Option<String>)>,
}

impl ScopedField {
    /// 悬浮层类专属的顶层字段（悬浮层与独立面板收、主窗整键不带）：`full` 是值 JSON（`None` = 本帧没有这个键）。
    #[must_use]
    pub fn overlay_only(key: &'static str, full: Option<String>) -> Self {
        ScopedField {
            key,
            full,
            views: vec![(FrameAudience::Main, None)],
        }
    }

    fn for_audience(&self, audience: FrameAudience) -> Option<&str> {
        match self.views.iter().find(|(a, _)| *a == audience) {
            Some((_, value)) => value.as_deref(),
            None => self.full.as_deref(),
        }
    }
}

/// 在 JSON 对象末尾追加顶层字段（`{…}` → `{…,"k":v,…}`；空对象不补逗号）。键是 ASCII 标识符，不转义；
/// `body` 不是对象时原样交回（热帧序列化失败的兜底是 `{}`，走不到这里）。
fn append_fields(body: &str, fields: &[(&str, &str)]) -> String {
    let Some(inner) = body.strip_prefix('{').and_then(|s| s.strip_suffix('}')) else {
        return body.to_string();
    };
    let extra: usize = fields.iter().map(|(k, v)| k.len() + v.len() + 4).sum();
    let mut out = String::with_capacity(body.len() + extra);
    out.push('{');
    out.push_str(inner);
    let mut first = inner.trim().is_empty();
    for (key, value) in fields {
        if !first {
            out.push(',');
        }
        first = false;
        out.push('"');
        out.push_str(key);
        out.push_str("\":");
        out.push_str(value);
    }
    out.push('}');
    out
}

/// 一份热帧 JSON（[`hot_frame_body`]）与其中每个顶层字段 `"键":值` 的字节区间（按写出顺序，不含分隔的逗号）。
///
/// 区间让「只收部分顶层键」的受众（[`FrameAudience::keeps`]）按键挑字段拼出自己的那份，不必再序列化一遍。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HotBody {
    /// 热帧 JSON（`{…}`）
    pub json: String,
    /// 顶层字段：（线上键名，`json` 里 `"键":值` 的字节区间）
    fields: Vec<(&'static str, std::ops::Range<usize>)>,
}

impl HotBody {
    /// 空热帧 `{}`（序列化失败时的兜底，[`crate::app::compose_frame`]）。
    #[must_use]
    pub fn empty() -> Self {
        HotBody {
            json: "{}".to_string(),
            fields: Vec::new(),
        }
    }

    /// 顶层键（按写出顺序）。
    pub fn keys(&self) -> impl Iterator<Item = &'static str> + '_ {
        self.fields.iter().map(|(key, _)| *key)
    }

    /// 只留 `audience` 收的顶层字段（顺序不变），再按顺序追加 `extra`（同 [`append_fields`] 的写法）。
    fn kept_for(&self, audience: FrameAudience, extra: &[(&str, &str)]) -> String {
        let mut out = String::with_capacity(self.json.len());
        out.push('{');
        let mut first = true;
        let kept = self
            .fields
            .iter()
            .filter(|(key, _)| audience.keeps_key(key))
            .map(|(_, span)| &self.json[span.clone()]);
        for field in kept {
            if !first {
                out.push(',');
            }
            first = false;
            out.push_str(field);
        }
        for (key, value) in extra {
            if !first {
                out.push(',');
            }
            first = false;
            out.push('"');
            out.push_str(key);
            out.push_str("\":");
            out.push_str(value);
        }
        out.push('}');
        out
    }
}

/// 把受众字段拼回热帧（`body` = 摘掉这些字段后的热帧）：交回全量热帧（各受众字段的并集，按 `scoped` 的顺序
/// 追加在末尾）与各受众的裁剪版——与全量相同的受众不列出（投递时用全量）。
///
/// 只收部分顶层键的受众（[`FrameAudience::keeps`]）：`body` 的字段与受众字段都只留它收的键（`body` 按区间挑，不再
/// 序列化）；其余受众的 `body` 原样（与改造前逐字节相同）。
#[must_use]
pub fn assemble_scoped(
    body: &HotBody,
    scoped: &[ScopedField],
) -> (String, Vec<(FrameAudience, Arc<str>)>) {
    let full_fields: Vec<(&str, &str)> = scoped
        .iter()
        .filter_map(|f| f.full.as_deref().map(|v| (f.key, v)))
        .collect();
    let full = append_fields(&body.json, &full_fields);
    let mut views = Vec::new();
    for audience in FrameAudience::ALL {
        let trims_body = body.keys().any(|key| !audience.keeps_key(key));
        let same_fields = scoped.iter().all(|f| {
            let mine = f
                .for_audience(audience)
                .filter(|_| audience.keeps_key(f.key));
            mine == f.full.as_deref()
        });
        if !trims_body && same_fields {
            continue;
        }
        let fields: Vec<(&str, &str)> = scoped
            .iter()
            .filter(|f| audience.keeps_key(f.key))
            .filter_map(|f| f.for_audience(audience).map(|v| (f.key, v)))
            .collect();
        let view = if trims_body {
            body.kept_for(audience, &fields)
        } else {
            append_fields(&body.json, &fields)
        };
        views.push((audience, Arc::from(view)));
    }
    (full, views)
}

/* ─────────────────────── 热帧直出（C1-08） ─────────────────────── */

/// 热帧里不出现的顶层键：`seq`（每帧必变，下发时再拼）、`i18n`（字典另走事件）与全部分片键。
#[must_use]
pub fn is_hot_skipped(key: &str) -> bool {
    key == "seq" || key == "i18n" || STATE_SHARD_KEYS.contains(&key)
}

/// [`hot_frame_body`] 只取 JSON 那一半（测试对拍用）。
///
/// # Errors
///
/// 同 [`hot_frame_body`]。
#[cfg(test)]
pub fn hot_frame_json<T: serde::Serialize + ?Sized>(
    state: &T,
) -> Result<String, serde_json::Error> {
    hot_frame_body(state).map(|body| body.json)
}

/// 把类型化的整帧 `AppState` **直接**写成热帧 JSON（C1-08），外加每个顶层字段的字节区间
/// （[`HotBody`]；r14-frame-keys）：只收部分顶层键的受众按区间挑字段，热帧仍只序列化一次。
///
/// 顶层结构体的字段逐个写，[`is_hot_skipped`] 的键整键跳过；字段序 = 结构体声明序，与旧路径（`to_value` →
/// 保序 `Map` 摘键 → `to_string`）逐字节相同（`hot_frame_json_matches_the_value_tree_path` 对拍）。旧路径每帧
/// 两遍序列化外加一棵 `Value` 树，全在 `Ctx` 锁内。顶层对象由这里逐字段写（`{` · `"键":值` · `,` · … · `}`），
/// 键经 `serde_json` 转义、值经 `serde_json` 紧凑格式写出——与 `serde_json` 序列化一个映射逐字节相同。
///
/// # Errors
///
/// `state` 不是结构体（热帧只接受顶层结构体）或字段序列化失败。
pub fn hot_frame_body<T: serde::Serialize + ?Sized>(
    state: &T,
) -> Result<HotBody, serde_json::Error> {
    let mut out: Vec<u8> = Vec::with_capacity(16 * 1024);
    let mut fields = Vec::new();
    state.serialize(HotFilter {
        out: &mut out,
        fields: &mut fields,
    })?;
    let json = String::from_utf8(out).map_err(<serde_json::Error as serde::ser::Error>::custom)?;
    Ok(HotBody { json, fields })
}

fn not_a_struct() -> serde_json::Error {
    <serde_json::Error as serde::ser::Error>::custom("热帧只接受顶层结构体")
}

/// 已写出的顶层字段：（键，`"键":值` 在输出里的字节区间）。
type FieldSpans = Vec<(&'static str, std::ops::Range<usize>)>;

/// [`hot_frame_body`] 的顶层包装：只认结构体，别的形态一律报错。
struct HotFilter<'a> {
    out: &'a mut Vec<u8>,
    fields: &'a mut FieldSpans,
}

/// 热帧的顶层字段：跳过 [`is_hot_skipped`] 的键，其余逐个写进 JSON 对象并记下区间。
struct HotFields<'a> {
    out: &'a mut Vec<u8>,
    fields: &'a mut FieldSpans,
}

impl serde::ser::SerializeStruct for HotFields<'_> {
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
        if !self.fields.is_empty() {
            self.out.push(b',');
        }
        let start = self.out.len();
        serde_json::to_writer(&mut *self.out, key)?;
        self.out.push(b':');
        serde_json::to_writer(&mut *self.out, value)?;
        self.fields.push((key, start..self.out.len()));
        Ok(())
    }

    fn end(self) -> Result<(), serde_json::Error> {
        self.out.push(b'}');
        Ok(())
    }
}

type NoCompound = serde::ser::Impossible<(), serde_json::Error>;

impl<'a> serde::Serializer for HotFilter<'a> {
    type Ok = ();
    type Error = serde_json::Error;
    type SerializeSeq = NoCompound;
    type SerializeTuple = NoCompound;
    type SerializeTupleStruct = NoCompound;
    type SerializeTupleVariant = NoCompound;
    type SerializeMap = NoCompound;
    type SerializeStruct = HotFields<'a>;
    type SerializeStructVariant = NoCompound;

    fn serialize_struct(
        self,
        _name: &'static str,
        _len: usize,
    ) -> Result<Self::SerializeStruct, serde_json::Error> {
        self.out.push(b'{');
        Ok(HotFields {
            out: self.out,
            fields: self.fields,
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
    /// 已序列化的 JSON 载荷（热帧是全量：事件回落与没列出的受众都收它）
    pub payload: Arc<str>,
    /// 按受众裁剪过的载荷：经每窗 Channel 投给列出的受众时代替 `payload`。热帧有（r10-gaps-b）；分片只对
    /// 只收部分顶层键的受众有（r14-frame-keys，[`FrameAudience::keeps`]）；字典没有
    pub views: Vec<(FrameAudience, Arc<str>)>,
}

impl Emit {
    fn all(channel: &'static str, payload: Arc<str>) -> Self {
        Emit {
            target: EmitTarget::All,
            channel,
            payload,
            views: Vec::new(),
        }
    }

    /// 载荷解析回 `Value`（测试断言用）。
    #[cfg(test)]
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
    seq: i64,
    last_hot_key: Option<u64>,
    /// 已全局发出的分片 revision（键 → rev）
    shard_revs: HashMap<&'static str, u64>,
    /// 已全局发出的字典语言
    i18n_lang: Option<String>,
    /// 分片 JSON 缓存：键 → (revision, json)。同一 revision 只序列化一次。
    shard_json: HashMap<&'static str, (u64, Arc<str>)>,
}

impl Broadcaster {
    /// 只在串行发布锁内、各输入采齐后领号；同序组帧并投递。
    pub fn next_seq(&mut self) -> i64 {
        self.seq += 1;
        self.seq
    }
    #[must_use]
    pub fn seq(&self) -> i64 {
        self.seq
    }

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

    /// 分片载荷的受众裁剪版（r14-frame-keys）：只收部分顶层键的受众（[`FrameAudience::keeps`]）在这一批里有它不收的
    /// 分片时列出，只拼它收的那几片（全不收时是 `{}`：渲染层照收、什么也不合）；全收的受众不列（投递时用全量）。
    fn shard_views(
        &mut self,
        shards: &[(&'static str, &ShardValue)],
    ) -> Vec<(FrameAudience, Arc<str>)> {
        let mut out = Vec::new();
        for audience in FrameAudience::ALL {
            if audience.keeps().is_none() {
                continue;
            }
            let kept: Vec<(&'static str, &ShardValue)> = shards
                .iter()
                .copied()
                .filter(|(key, _)| audience.keeps_key(key))
                .collect();
            if kept.len() < shards.len() {
                out.push((audience, self.shard_body(&kept)));
            }
        }
        out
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
            let views = self.shard_views(&delta);
            for (k, v) in &delta {
                self.shard_revs.insert(k, v.rev);
            }
            out.push(Emit {
                views,
                ..Emit::all(STATE_SHARD_CHANNEL, body)
            });
        }
        out.push(Emit {
            views: frame.view_payloads(),
            ..Emit::all(
                STATE_CHANNEL,
                Arc::from(splice_seq(frame.seq, &frame.hot_json)),
            )
        });
        out
    }

    /// 新窗口 / 刷新后立即补发当前快照（TS `pushStateToWindow`，由 `renderer-ready` 触发）。
    ///
    /// 只定向发给这一扇窗：字典 + 全部分片 + 热帧，一定是全量（分片与热帧照常带受众裁剪版，那扇窗经 Channel 收流时
    /// 按自己的受众挑）。**不动全局水位**：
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
            views: Vec::new(),
        }];
        if !shards.is_empty() {
            out.push(Emit {
                target: target.clone(),
                channel: STATE_SHARD_CHANNEL,
                payload: self.shard_body(&shards),
                views: self.shard_views(&shards),
            });
        }
        // 热帧带上各受众裁剪版：那扇窗经 Channel 收流就按它的受众挑，走定向事件（回落）则收全量
        out.push(Emit {
            target,
            channel: STATE_CHANNEL,
            payload: Arc::from(splice_seq(frame.seq, &frame.hot_json)),
            views: frame.view_payloads(),
        });
        out
    }
}

/* ─────────────────────── 每窗 Channel（w0-channel） ─────────────────────── */

/// 状态流 Channel（`tauri::ipc::Channel` 的缺省载荷：原始字节 / JSON 串）。
pub type FrameChannel = Channel<InvokeResponseBody>;

/// 每窗未确认消息的条数上限（审阅 A08；取值理由见契约常量 `hm_core::ipc::STATE_STREAM_MAX_UNACKED`）。
pub const MAX_UNACKED_MSGS: usize = hm_core::ipc::STATE_STREAM_MAX_UNACKED;

/// 每窗未确认消息的字节上限（审阅 A08；取值理由见契约常量 `hm_core::ipc::STATE_STREAM_MAX_UNACKED_BYTES`）。
pub const MAX_UNACKED_BYTES: u64 = hm_core::ipc::STATE_STREAM_MAX_UNACKED_BYTES;

/// 一扇窗（按 label）跨订阅遗留的未确认字节上限（审阅 A08）：64 MiB。
///
/// 页面重载后旧订阅没确认的消息还留在 tauri 的 `ChannelDataIpcQueue` 里（只在关窗 / 关 webview 时清，应用侧调不到
/// `remove_webview_entries`），每次重载至多留下一份在途预算（4 MiB）外加一份整份重发；累计超过 16 份预算还在涨，
/// 说明这扇窗在反复重载且每次都卡住——再写只会继续堆内存，于是停写（降级），重建窗口留给 r16。
pub const MAX_ORPHANED_BYTES: u64 = 64 * 1024 * 1024;

/// 请求过整份重发之后又收到这么多次确认（含心跳，约 2–8 s）仍没发出去，就再请求一次——防重发任务异常退出后
/// 这扇窗永远停写。
const RESYNC_RETRY_ACKS: u64 = 8;

/// 同一订阅受理渲染层 resync 请求（`state-stream-ack` 带 `resync: true`）的最短间隔（审阅 A08 复核）：2 s。
///
/// 界面侧自己限速（同一订阅 2 s 内至多一次、连续 3 次后退避到 10 s）；这里是宿主侧的硬上限，多余的请求只记 debug
/// 并忽略（不报错）。
pub const RESYNC_REQUEST_MIN_INTERVAL: Duration = Duration::from_secs(2);

/// 一条已写出、渲染层还没确认的消息。
#[derive(Debug, Clone, Copy)]
struct Unacked {
    /// 这条订阅上的序号（从 1 起）：渲染层确认 `received >= seq` 即已应用
    seq: u64,
    /// 字节数
    len: u64,
    /// 整份重发（定向补发）的一部分：不计入字节预算的停写判定（见 [`FrameSub::over_budget_with`]）
    replay: bool,
}

/// 一扇窗的订阅。
struct FrameSub {
    label: String,
    /// 订阅代次（[`FrameChannels`] 内全局单调递增，从 1 起）：渲染层确认时带回，旧代确认据此拒掉
    sub: u64,
    /// 这扇窗收哪一份热帧 / 分片（按 label 或订阅时的声明定，订阅时算好）
    audience: FrameAudience,
    channel: FrameChannel,
    /// 这一批里写失败过：本批其余消息不再写，批末摘掉
    failed: bool,
    /// 这条订阅上累计写出的消息条数
    sent: u64,
    /// 渲染层累计确认已应用的条数（≤ `sent`）
    acked: u64,
    /// 已写出、未确认的消息（序号升序）
    unacked: std::collections::VecDeque<Unacked>,
    /// `unacked` 的字节合计
    inflight_bytes: u64,
    /// 其中整份重发的字节
    replay_bytes: u64,
    /// 停写：未确认超预算 / 渲染进程未响应。停写期间常规广播一条不写
    stalled: bool,
    /// 须整份重发：停写期间丢了增量，或渲染层丢弃过字典 / 分片帧（`state-stream-ack` 的 `resync: true`）
    need_resync: bool,
    /// 上一份整份重发写出的最后一条消息的序号（审阅 A08 复核）：渲染层确认越过它之前，这份重发算「未确认完」，
    /// 新的重发请求只合并进 `resync_pending`、不叠发；确认越过它时清掉
    replay_end: Option<u64>,
    /// 上一份整份重发未确认完期间又来了重发请求（`renderer-ready` / 停写恢复 / resync）：确认越过 `replay_end`
    /// 时再发一份——多次请求合并为一份
    resync_pending: bool,
    /// 上次受理渲染层 resync 请求的时刻（同一订阅每 [`RESYNC_REQUEST_MIN_INTERVAL`] 至多受理一次）
    last_resync_request: Option<Instant>,
    /// 限速窗口内到达的 resync 请求（审阅 A08 最终复核）：不丢，窗口一开由后续任一确认（含心跳）受理。
    /// 渲染层发出请求即清自己的待办，宿主按收到时刻限速——IPC 延迟会把两次相隔 > 2 s 的请求压到 < 2 s 到达
    resync_deferred: bool,
    /// 这扇窗跨订阅遗留的未确认字节已超 [`MAX_ORPHANED_BYTES`]（订阅时定）：一条不写
    degraded: bool,
    /// 收到的有效确认次数（含心跳）
    acks: u64,
    /// 上次请求整份重发时的 `acks`；重发写出（或本批判定不发）后清掉
    resync_asked_at: Option<u64>,
    /// 本批定向补发（整份重发）的判定：`None` = 本批还没遇到定向消息；批末清掉
    replay_gate: Option<bool>,
    /// 停写次数（诊断）
    stalls: u64,
}

impl FrameSub {
    fn new(
        label: &str,
        sub: u64,
        audience: FrameAudience,
        channel: FrameChannel,
        degraded: bool,
    ) -> Self {
        FrameSub {
            label: label.to_string(),
            sub,
            audience,
            channel,
            failed: false,
            sent: 0,
            acked: 0,
            unacked: std::collections::VecDeque::new(),
            inflight_bytes: 0,
            replay_bytes: 0,
            stalled: false,
            need_resync: false,
            replay_end: None,
            resync_pending: false,
            last_resync_request: None,
            resync_deferred: false,
            degraded,
            acks: 0,
            resync_asked_at: None,
            replay_gate: None,
            stalls: 0,
        }
    }

    /// 写一条（不看预算），写出后记进未确认环；失败时记下并告警（返回 `false`）。本批已失败过的直接跳过。
    fn write(&mut self, bytes: &[u8], channel: &str, replay: bool) -> bool {
        if self.failed {
            return false;
        }
        match self.channel.send(InvokeResponseBody::Raw(bytes.to_vec())) {
            Ok(()) => {
                let len = bytes.len() as u64;
                self.sent += 1;
                self.unacked.push_back(Unacked {
                    seq: self.sent,
                    len,
                    replay,
                });
                self.inflight_bytes += len;
                if replay {
                    self.replay_bytes += len;
                }
                true
            }
            Err(err) => {
                tracing::warn!(
                    "[broadcast] 窗口 {} 的状态流 Channel 写 {channel} 失败，摘掉订阅：{err}",
                    self.label
                );
                self.failed = true;
                false
            }
        }
    }

    /// 常规广播的一条：降级 / 停写中不写；再写就超预算时停写（本条不写）。
    fn send_budgeted(&mut self, bytes: &[u8], channel: &str) -> bool {
        if self.failed || self.degraded || self.stalled {
            return false;
        }
        if self.over_budget_with(bytes.len() as u64) {
            self.stall("未确认超预算");
            return false;
        }
        self.write(bytes, channel, false)
    }

    /// 再写 `len` 字节是否超预算（条数 / 字节任一）。
    ///
    /// - 环空时恒放行：单条超过字节上限的消息（首帧的整本字典 + 全部分片）不至于永远发不出去；
    /// - 整份重发的字节不计入：快照本身可能接近上限，计入的话重发之后紧接的一帧又停写、又重发，循环不止
    ///   （条数照计；重发的字节由 `replay_end` 管住——上一份没确认完不发下一份，见 [`Self::may_start_replay`]）。
    fn over_budget_with(&self, len: u64) -> bool {
        !self.unacked.is_empty()
            && (self.unacked.len() >= MAX_UNACKED_MSGS
                || self.inflight_bytes - self.replay_bytes + len > MAX_UNACKED_BYTES)
    }

    /// 在途（含整份重发的字节）已降到预算一半以下：停写的窗口可以开始整份重发。
    fn below_resume_mark(&self) -> bool {
        self.unacked.len() <= MAX_UNACKED_MSGS / 2 && self.inflight_bytes <= MAX_UNACKED_BYTES / 2
    }

    /// 停写并记下「恢复时须整份重发」；只在由不停写转为停写时告警一次（不刷屏）。
    fn stall(&mut self, why: &str) {
        self.need_resync = true;
        if !self.stalled {
            self.stalled = true;
            self.stalls += 1;
            tracing::warn!(
                "[broadcast] 窗口 {} 的状态流停写（{why}）：未确认 {} 条 / {} 字节；等渲染层确认后整份重发",
                self.label,
                self.unacked.len(),
                self.inflight_bytes
            );
        }
    }

    /// 处理一次确认的累计条数（`received` 已核过不越界）：按累计确认弹出已确认的条目、只扣这部分；重复 / 旧的
    /// 确认不弹，但照样算「渲染层活着」。确认越过上一份整份重发的结束序号时，那份重发算确认完。
    fn take_ack(&mut self, received: u64) {
        self.acks += 1;
        if received > self.acked {
            while let Some(head) = self.unacked.front().copied() {
                if head.seq > received {
                    break;
                }
                self.unacked.pop_front();
                self.inflight_bytes -= head.len;
                if head.replay {
                    self.replay_bytes -= head.len;
                }
            }
            self.acked = received;
        }
        if self.replay_end.is_some_and(|end| self.acked >= end) {
            self.replay_end = None;
        }
    }

    /// 上一份整份重发还没确认完（渲染层的累计确认没越过它写出的最后一条）。
    fn replay_unconfirmed(&self) -> bool {
        self.replay_end.is_some_and(|end| self.acked < end)
    }

    /// 上一份整份重发没确认完时把这次重发请求合并进 `resync_pending`（只在由无到有时记 debug）。
    fn defer_replay(&mut self, from: &str) {
        if !self.resync_pending {
            tracing::debug!(
                "[broadcast] 窗口 {} 的上一份整份重发还没确认完（结束序号 {:?}，已确认 {}）：{from}的重发请求合并为一份待发",
                self.label,
                self.replay_end,
                self.acked
            );
        }
        self.resync_pending = true;
    }

    /// 渲染层丢弃过字典 / 分片帧、请求整份重发（`state-stream-ack` 的 `resync: true`，审阅 A08 复核）：降级不受理；
    /// 同一订阅每 [`RESYNC_REQUEST_MIN_INTERVAL`] 至多受理一次，多余的只记 debug。受理即置 `need_resync`，何时发
    /// 照合并规则（[`Self::replay_wanted`]）。
    fn request_resync(&mut self, now: Instant) {
        if self.degraded {
            tracing::debug!(
                "[broadcast] 窗口 {} 已降级：不受理状态流 resync 请求",
                self.label
            );
            return;
        }
        if self
            .last_resync_request
            .is_some_and(|at| now.saturating_duration_since(at) < RESYNC_REQUEST_MIN_INTERVAL)
        {
            tracing::debug!(
                "[broadcast] 窗口 {} 的状态流 resync 请求过密（{} ms 内至多一次）：推迟到限速窗口后受理",
                self.label,
                RESYNC_REQUEST_MIN_INTERVAL.as_millis()
            );
            self.resync_deferred = true;
            return;
        }
        self.last_resync_request = Some(now);
        self.resync_deferred = false;
        self.need_resync = true;
    }

    /// 限速窗口已过且有推迟的 resync 请求：受理它（任一确认、含心跳都会走到这里）。
    fn promote_deferred_resync(&mut self, now: Instant) {
        if self.resync_deferred {
            self.request_resync(now);
        }
    }

    /// 现在是否该给这扇窗整份重发（调用方在订阅表锁外 `push_renderer_ready`）：
    ///
    /// - 降级不要；没有待办（`need_resync` / `resync_pending` 都没置）不要；
    /// - 上一份整份重发还没确认完：不要，只置 `resync_pending`——确认越过它的结束序号时再要（合并为一份）；
    /// - 在途还没降到预算一半以下：不要（下一次确认再看）；
    /// - 同一请求在 [`RESYNC_RETRY_ACKS`] 次确认内不重复要。
    fn replay_wanted(&mut self) -> bool {
        if self.degraded || (!self.need_resync && !self.resync_pending) {
            return false;
        }
        if self.replay_unconfirmed() {
            self.defer_replay("确认触发");
            return false;
        }
        if !self.below_resume_mark() {
            return false;
        }
        if self
            .resync_asked_at
            .is_some_and(|at| self.acks < at + RESYNC_RETRY_ACKS)
        {
            return false;
        }
        self.resync_asked_at = Some(self.acks);
        true
    }

    /// 本批第一条定向补发时判定一次（整份重发作为一个整体，只在开始前看预算）：降级不发；上一份整份重发还没确认完
    /// 不发、合并进 `resync_pending`（审阅 A08 复核：重复的 `renderer-ready` / 积压的确认重试不叠发整份快照）；
    /// 停写中且在途还没降到一半以下不发；其余整份发完，单份快照超预算也一次发完。
    fn may_start_replay(&mut self) -> bool {
        if self.degraded {
            return false;
        }
        if self.replay_unconfirmed() {
            self.defer_replay("定向补发");
            return false;
        }
        !self.stalled || self.below_resume_mark()
    }

    /// 整份重发写完：恢复常规投递；记下这份重发的结束序号（本订阅已写出的最后一条），确认越过它之前不再发下一份。
    fn finish_replay(&mut self) {
        if self.stalled {
            tracing::info!(
                "[broadcast] 窗口 {} 的状态流已整份重发，恢复投递",
                self.label
            );
        }
        self.stalled = false;
        self.need_resync = false;
        self.resync_pending = false;
        self.resync_asked_at = None;
        self.replay_end = Some(self.sent);
    }
}

/// 一扇窗（按 label）跨订阅遗留的未确认字节（审阅 A08）。窗口销毁才清。
#[derive(Debug, Default)]
struct Orphaned {
    bytes: u64,
    /// 超上限的 ERROR 已记过（只记一次）
    announced: bool,
}

/// 每窗状态流 Channel 的订阅表（见模块头「每窗 Channel」「消费者确认与在途预算」）。按窗口 label 至多一条。
///
/// 住在 `AppContext` 上一把带秩锁里（[`crate::lock_order::LockRank::FrameChannels`]）；本类型只管表，
/// 不碰窗口 API——「窗口还在不在」由调用方经 `alive` 回答。
#[derive(Default)]
pub struct FrameChannels {
    subs: Vec<FrameSub>,
    /// 上一次分配的订阅代次（0 = 还没分配过；契约里 0 表示「宿主不收确认」）
    last_sub: u64,
    /// 按窗口 label 记的跨订阅遗留（审阅 A08）
    orphaned: HashMap<String, Orphaned>,
    /// 页面重载 / 写失败摘订阅后保留最后进展；窗口销毁才清，未响应恢复不会丢掉已到达的心跳。
    retired_progress: HashMap<String, (u64, u64)>,
}

impl std::fmt::Debug for FrameChannels {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list()
            .entries(self.subs.iter().map(|s| (&s.label, s.channel.id())))
            .finish()
    }
}

/// [`FrameChannels::deliver`] 的结论。
pub struct ChannelDelivery {
    /// 与 `emits` 等长：该条**定向**消息（[`EmitTarget::Window`]）已经由那扇窗的订阅接手（写出，或因停写 / 降级
    /// 有意不写——订阅了 Channel 的窗口不挂事件监听，回落事件只会绕过限流），调用方不必再走事件。
    /// 全局消息恒为 `false`（事件照发，给没订阅的窗口）。
    pub routed: Vec<bool>,
    /// 经 Channel 写出的份数（每扇窗每条消息算一份）
    pub sent: usize,
    /// 这一批摘掉的订阅（窗口已不在 / 写失败）。调用方**在锁外**丢弃：Channel 析构时会往那扇
    /// webview eval 一条 `end`。
    pub dropped: Vec<FrameChannel>,
}

impl std::fmt::Debug for ChannelDelivery {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ChannelDelivery")
            .field("routed", &self.routed)
            .field("sent", &self.sent)
            .field("dropped", &self.dropped.len())
            .finish()
    }
}

/// 渲染层一次确认（`state-stream-ack`）的结论（[`FrameChannels::ack_with`]）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StreamAck {
    /// 接受；`resync` 为真时调用方在订阅表锁外给这扇窗定向整份重发（`app::push_renderer_ready`）
    Accepted { resync: bool },
    /// 这扇窗没有订阅（已摘 / 没订阅过）
    NotSubscribed,
    /// 代次不是这扇窗当前的订阅（上一页 / 上一条订阅的迟到确认）
    StaleSub,
    /// `received` 超过这条订阅已写出的条数
    OutOfRange,
}

impl FrameChannels {
    /// 登记 `label` 这扇窗的 Channel，受众按 label 定（没声明受众的订阅）。同一扇窗已有订阅（页面重载后重新订阅）即
    /// 替换，交回旧的（调用方在锁外丢弃）。
    pub fn subscribe(&mut self, label: &str, channel: FrameChannel) -> Option<FrameChannel> {
        self.subscribe_as(label, FrameAudience::of_label(label), channel)
    }

    /// 同 [`Self::subscribe`]，受众由订阅方声明（[`FrameAudience::of_subscription`]，r14-frame-keys）。
    pub fn subscribe_as(
        &mut self,
        label: &str,
        audience: FrameAudience,
        channel: FrameChannel,
    ) -> Option<FrameChannel> {
        self.subscribe_tracked(label, audience, channel).1
    }

    /// 同 [`Self::subscribe_as`]，另交回这条订阅的代次（审阅 A08：`subscribe-state-stream` 回包的 `sub`）。
    ///
    /// 被替换的旧订阅没确认的字节记进这扇窗的跨订阅遗留（[`MAX_ORPHANED_BYTES`]）；遗留已超上限时新订阅一登记即降级。
    pub fn subscribe_tracked(
        &mut self,
        label: &str,
        audience: FrameAudience,
        channel: FrameChannel,
    ) -> (u64, Option<FrameChannel>) {
        self.last_sub += 1;
        let sub = self.last_sub;
        self.retired_progress.remove(label);
        let at = self.subs.iter().position(|s| s.label == label);
        if let Some(i) = at {
            let left = self.subs[i].inflight_bytes;
            self.orphan(label, left);
        }
        let fresh = FrameSub::new(label, sub, audience, channel, self.is_degraded(label));
        match at {
            Some(i) => (
                sub,
                Some(std::mem::replace(&mut self.subs[i], fresh).channel),
            ),
            None => {
                self.subs.push(fresh);
                (sub, None)
            }
        }
    }

    /// 摘掉 `label` 的订阅（页面开始重载 / 写失败），交回被摘的 Channel（调用方在锁外丢弃）。没确认的字节记进这扇窗的
    /// 跨订阅遗留——它们还留在 tauri 的队列里，窗口销毁才清。窗口销毁走 [`Self::forget_window`]。
    pub fn remove(&mut self, label: &str) -> Option<FrameChannel> {
        let at = self.subs.iter().position(|s| s.label == label)?;
        let gone = self.subs.remove(at);
        self.retired_progress
            .insert(label.to_owned(), (gone.sub, gone.acks));
        self.orphan(label, gone.inflight_bytes);
        Some(gone.channel)
    }

    /// 窗口销毁：摘掉订阅并清掉这扇窗的跨订阅遗留（tauri 的队列随 webview 一起清；同 label 补建的新窗从零起步）。
    pub fn forget_window(&mut self, label: &str) -> Option<FrameChannel> {
        self.orphaned.remove(label);
        self.retired_progress.remove(label);
        let at = self.subs.iter().position(|s| s.label == label)?;
        Some(self.subs.remove(at).channel)
    }

    /// `label` 这扇窗是否经 Channel 收状态流。
    #[must_use]
    pub fn contains(&self, label: &str) -> bool {
        self.subs.iter().any(|s| s.label == label)
    }

    /// `label` 这扇窗当前订阅的代次。
    #[cfg(test)]
    #[must_use]
    pub fn sub_of(&self, label: &str) -> Option<u64> {
        self.subs.iter().find(|s| s.label == label).map(|s| s.sub)
    }

    /// 当前窗口的订阅代次 / 有效确认次数（含心跳）；无效 ACK 不算进展。
    #[cfg(any(windows, test))]
    pub(crate) fn renderer_progress(&self, label: &str) -> Option<(u64, u64)> {
        self.subs
            .iter()
            .find(|s| s.label == label)
            .map(|s| (s.sub, s.acks))
            .or_else(|| self.retired_progress.get(label).copied())
    }

    /// `label` 这扇窗是否停写中（测试断言用）。
    #[cfg(test)]
    #[must_use]
    pub fn is_stalled(&self, label: &str) -> bool {
        self.subs.iter().any(|s| s.label == label && s.stalled)
    }

    /// `label` 这扇窗跨订阅遗留的未确认字节是否已超上限（降级：一条不写，关窗重开才恢复）。
    #[must_use]
    pub fn is_degraded(&self, label: &str) -> bool {
        self.orphaned
            .get(label)
            .is_some_and(|o| o.bytes > MAX_ORPHANED_BYTES)
    }

    /// 渲染层的一次确认（`state-stream-ack`，审阅 A08），不带 resync 请求：见 [`Self::ack_with`]。
    #[cfg(test)]
    pub fn ack(&mut self, label: &str, sub: u64, received: u64) -> StreamAck {
        self.ack_with(label, sub, received, false, Instant::now())
    }

    /// 渲染层的一次确认（`state-stream-ack`，审阅 A08 / A08 复核）：`sub` 必须是这扇窗当前的订阅、`received` 不得
    /// 超过已写出的条数；累计确认只扣已确认的那部分。
    ///
    /// `resync` 为真（渲染层丢弃过字典 / 分片帧）时先按常规处理 `received`，再对这条订阅置 `need_resync`
    /// （降级不受理；同一订阅每 [`RESYNC_REQUEST_MIN_INTERVAL`] 至多受理一次，`now` 为请求时刻）。
    ///
    /// 结论里要求整份重发的条件（`FrameSub::replay_wanted`）：有待办（停写 / resync / 合并待发），上一份整份重发
    /// 已确认完（确认越过它的结束序号），在途已降到预算一半以下——每条订阅至多一份未确认完的整份重发。
    pub fn ack_with(
        &mut self,
        label: &str,
        sub: u64,
        received: u64,
        resync: bool,
        now: Instant,
    ) -> StreamAck {
        let Some(s) = self.subs.iter_mut().find(|s| s.label == label) else {
            return StreamAck::NotSubscribed;
        };
        if s.sub != sub {
            return StreamAck::StaleSub;
        }
        if received > s.sent {
            return StreamAck::OutOfRange;
        }
        s.take_ack(received);
        if resync {
            s.request_resync(now);
        } else {
            s.promote_deferred_resync(now);
        }
        StreamAck::Accepted {
            resync: s.replay_wanted(),
        }
    }

    /// 把 `label` 这扇窗置为停写、待整份重发（渲染进程未响应，审阅 A08）。不重载页面：恢复靠渲染层的心跳确认。
    /// 这扇窗没有订阅时返回 `false`。
    pub fn stall(&mut self, label: &str, why: &str) -> bool {
        match self.subs.iter_mut().find(|s| s.label == label) {
            Some(s) => {
                s.stall(why);
                true
            }
            None => false,
        }
    }

    /// 诊断快照（审阅 A08）：各订阅的确认账与停写 / 降级状态，外加各 label 的跨订阅遗留。
    #[must_use]
    pub fn diagnostics(&self) -> Value {
        let windows: Map<String, Value> = self
            .subs
            .iter()
            .map(|s| {
                (
                    s.label.clone(),
                    serde_json::json!({
                        "sub": s.sub,
                        "sent": s.sent,
                        "acked": s.acked,
                        "unacked": s.unacked.len(),
                        "inflightBytes": s.inflight_bytes,
                        "stalled": s.stalled,
                        "needResync": s.need_resync,
                        "replayEnd": s.replay_end,
                        "resyncPending": s.resync_pending,
                        "resyncDeferred": s.resync_deferred,
                        "stalls": s.stalls,
                        "degraded": s.degraded,
                    }),
                )
            })
            .collect();
        let orphaned: Map<String, Value> = self
            .orphaned
            .iter()
            .map(|(label, o)| {
                (
                    label.clone(),
                    serde_json::json!({
                        "bytes": o.bytes,
                        "degraded": o.bytes > MAX_ORPHANED_BYTES,
                    }),
                )
            })
            .collect();
        serde_json::json!({ "windows": windows, "orphaned": orphaned })
    }

    /// 按顺序把一批消息写进各窗的 Channel（[`crate::bus::dispatch`] 在广播锁内调：写出顺序与 seq 同序）。
    ///
    /// - [`EmitTarget::All`]：写给每个订阅，受在途预算约束（审阅 A08）：降级 / 停写中的不写，再写就超预算的就地停写；
    /// - [`EmitTarget::Window`]：只写给那扇窗的订阅（没有订阅时 `routed[i]` 为假，调用方走事件）。这是
    ///   `renderer-ready` / 确认触发的整份重发，作为一个整体只在本批第一条前判定一次
    ///   （[`FrameSub::may_start_replay`]），判定发就整份写完（不看预算）并恢复投递；判定不发也算已接手（不回落事件）。
    ///   每条订阅至多一份未确认完的整份重发：上一份没确认完时判定不发、合并成一份待发（审阅 A08 复核）；
    /// - 每个订阅按自己的受众挑字节：[`Emit::views`] 里有它的受众就写裁剪版，否则写全量（r10-gaps-b）；
    /// - 不属于状态流的消息（[`StreamKind::from_event`] 认不出）不经 Channel；
    /// - `alive(label)` 为假（窗口已不在）的订阅先整条摘掉；写失败的本批不再写、批末摘掉。
    pub fn deliver(&mut self, emits: &[Emit], alive: &dyn Fn(&str) -> bool) -> ChannelDelivery {
        let mut out = ChannelDelivery {
            routed: vec![false; emits.len()],
            sent: 0,
            dropped: Vec::new(),
        };
        if self.subs.is_empty() {
            return out;
        }
        self.drop_where(|s| !alive(s.label.as_str()), &mut out.dropped, false);
        for (i, e) in emits.iter().enumerate() {
            let Some(kind) = StreamKind::from_event(e.channel) else {
                continue;
            };
            let full = encode_stream_message(kind, &e.payload);
            // 只编有订阅的受众那几份（r14-frame-keys：主窗投影那份在没有 hm-ui 主窗订阅时没人收）
            let views: Vec<(FrameAudience, Vec<u8>)> = e
                .views
                .iter()
                .filter(|(audience, _)| self.subs.iter().any(|s| s.audience == *audience))
                .map(|(audience, payload)| (*audience, encode_stream_message(kind, payload)))
                .collect();
            match &e.target {
                EmitTarget::All => {
                    for sub in &mut self.subs {
                        let bytes = bytes_for(&full, &views, sub.audience);
                        out.sent += usize::from(sub.send_budgeted(bytes, e.channel));
                    }
                }
                EmitTarget::Window(label) => {
                    if let Some(sub) = self.subs.iter_mut().find(|s| s.label == *label) {
                        let go = if let Some(go) = sub.replay_gate {
                            go
                        } else {
                            let go = sub.may_start_replay();
                            sub.replay_gate = Some(go);
                            go
                        };
                        if go {
                            let bytes = bytes_for(&full, &views, sub.audience);
                            let ok = sub.write(bytes, e.channel, true);
                            out.sent += usize::from(ok);
                            out.routed[i] = ok;
                        } else {
                            // 停写 / 降级 / 上一份重发没确认完：算作已投——这扇窗不挂事件监听，回落事件只会绕过限流；
                            // 停写的由 need_resync、合并的由 resync_pending 兜底
                            out.routed[i] = true;
                        }
                    }
                }
            }
        }
        for sub in &mut self.subs {
            match sub.replay_gate.take() {
                Some(true) if !sub.failed => sub.finish_replay(),
                // 判定不发：清掉这次的请求标记（need_resync / resync_pending 留着），下一次确认再要
                Some(_) => sub.resync_asked_at = None,
                None => {}
            }
        }
        self.drop_where(|s| s.failed, &mut out.dropped, true);
        out
    }

    /// 摘掉满足 `pred` 的订阅（保持其余的先后），被摘的 Channel 放进 `into`。`orphan` 为真时（写失败）没确认的字节
    /// 记进跨订阅遗留；窗口已不在的不记（tauri 的队列随 webview 清了，同 label 补建的新窗从零起步）。
    fn drop_where(
        &mut self,
        pred: impl Fn(&FrameSub) -> bool,
        into: &mut Vec<FrameChannel>,
        orphan: bool,
    ) {
        let (gone, keep): (Vec<FrameSub>, Vec<FrameSub>) =
            std::mem::take(&mut self.subs).into_iter().partition(pred);
        self.subs = keep;
        for sub in gone {
            tracing::info!("[broadcast] 摘掉窗口 {} 的状态流 Channel", sub.label);
            if orphan {
                self.retired_progress
                    .insert(sub.label.clone(), (sub.sub, sub.acks));
                self.orphan(&sub.label, sub.inflight_bytes);
            } else {
                self.retired_progress.remove(&sub.label);
            }
            into.push(sub.channel);
        }
    }

    /// 把一条作废订阅没确认的字节记到 `label` 名下；首次超过 [`MAX_ORPHANED_BYTES`] 时记一条 ERROR。
    fn orphan(&mut self, label: &str, bytes: u64) {
        if bytes == 0 {
            return;
        }
        let entry = self.orphaned.entry(label.to_string()).or_default();
        entry.bytes = entry.bytes.saturating_add(bytes);
        if entry.bytes > MAX_ORPHANED_BYTES && !entry.announced {
            entry.announced = true;
            tracing::error!(
                "[broadcast] 窗口 {label} 跨订阅遗留的未确认状态流已达 {} 字节（上限 {MAX_ORPHANED_BYTES}）：\
                 不再向它写状态流，关窗重开后恢复",
                entry.bytes
            );
        }
    }
}

/// 某受众该收的那份字节：有裁剪版用裁剪版，否则全量。
fn bytes_for<'a>(
    full: &'a [u8],
    views: &'a [(FrameAudience, Vec<u8>)],
    audience: FrameAudience,
) -> &'a [u8] {
    views
        .iter()
        .find(|(a, _)| *a == audience)
        .map_or(full, |(_, bytes)| bytes.as_slice())
}

#[cfg(test)]
mod tests {
    use super::{
        assemble_scoped, hot_frame_json, is_hot_skipped, splice_seq, split_state_shards,
        Broadcaster, EmitTarget, FrameAudience, ScopedField, ShardValue, StateFrame, I18N_CHANNEL,
        STATE_CHANNEL, STATE_SHARD_CHANNEL, STATE_SHARD_KEYS,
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
                "bgPool",
                "skin"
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

    /// r10-gaps-b：受众字段按 `scoped` 的顺序追加在热帧末尾；全量是各受众的并集，与全量相同的受众不列出，
    /// 列出的受众按自己的版本拼（`None` = 整键不带）。
    /// 测试用热帧主体：只有 `lang`（主窗投影收）。
    #[derive(serde::Serialize)]
    struct LangOnly {
        lang: &'static str,
    }

    /// 测试用热帧主体：没有顶层字段（`{}`）。
    #[derive(serde::Serialize)]
    struct NoFields {}

    fn lang_body() -> super::HotBody {
        super::hot_frame_body(&LangOnly { lang: "zh-CN" }).expect("热帧")
    }

    #[test]
    fn assemble_scoped_appends_fields_and_trims_per_audience() {
        let status = ScopedField {
            key: "status",
            full: Some(r#"{"health":1,"page":{"rows":[]}}"#.to_string()),
            views: vec![(FrameAudience::Overlay, Some(r#"{"health":1}"#.to_string()))],
        };
        let (full, views) = assemble_scoped(&lang_body(), std::slice::from_ref(&status));
        assert_eq!(
            full,
            r#"{"lang":"zh-CN","status":{"health":1,"page":{"rows":[]}}}"#
        );
        assert_eq!(
            views.len(),
            1,
            "主窗与全量相同：不列；主窗投影收 lang / status，也与全量相同"
        );
        assert_eq!(views[0].0, FrameAudience::Overlay);
        assert_eq!(&*views[0].1, r#"{"lang":"zh-CN","status":{"health":1}}"#);

        // 悬浮层类专属字段（主窗整键不带，批 4 OverlayVM 的挂法）：三个受众各有一份裁剪版
        let overlay_only =
            ScopedField::overlay_only("overlay", Some(r#"{"phase":"game"}"#.to_string()));
        let empty = super::hot_frame_body(&NoFields {}).expect("热帧");
        assert_eq!(empty, super::HotBody::empty());
        let (full, views) = assemble_scoped(&empty, &[status, overlay_only]);
        assert_eq!(
            full, r#"{"status":{"health":1,"page":{"rows":[]}},"overlay":{"phase":"game"}}"#,
            "空对象不补逗号"
        );
        assert_eq!(
            views
                .iter()
                .find(|(a, _)| *a == FrameAudience::MainProjection)
                .map(|(_, json)| json.to_string())
                .as_deref(),
            Some(r#"{"status":{"health":1,"page":{"rows":[]}}}"#),
            "主窗投影：status 收整份、overlay 不在键表里"
        );
        let view = |audience: FrameAudience| {
            views
                .iter()
                .find(|(a, _)| *a == audience)
                .map(|(_, json)| json.to_string())
        };
        assert_eq!(
            view(FrameAudience::Main).as_deref(),
            Some(r#"{"status":{"health":1,"page":{"rows":[]}}}"#)
        );
        assert_eq!(
            view(FrameAudience::Overlay).as_deref(),
            Some(r#"{"status":{"health":1},"overlay":{"phase":"game"}}"#)
        );
        for (_, json) in &views {
            serde_json::from_str::<Value>(json).expect("合法 JSON");
        }

        // 没有受众字段 / 本帧没有这个键：原样，没有裁剪版（热帧主体只有主窗投影收的键）
        let (same, none) = assemble_scoped(&lang_body(), &[]);
        assert_eq!(same, r#"{"lang":"zh-CN"}"#);
        assert!(none.is_empty());
        let (same, none) =
            assemble_scoped(&lang_body(), &[ScopedField::overlay_only("overlay", None)]);
        assert_eq!(same, r#"{"lang":"zh-CN"}"#);
        assert!(none.is_empty(), "缺席的悬浮层字段不造出裁剪版");
        assert_eq!(FrameAudience::of_label("main"), FrameAudience::Main);
        assert_eq!(FrameAudience::of_label("overlay"), FrameAudience::Overlay);
        assert_eq!(
            FrameAudience::of_label("panel-deck"),
            FrameAudience::Overlay
        );
    }

    /// r10-gaps-b：裁剪版挂在热帧上（拼好 seq），字典不裁剪，分片只给只收部分键的受众（主窗投影，r14-frame-keys）裁；
    /// `renderer-ready` 的补发同样带上。
    #[test]
    fn hot_frame_carries_audience_views_with_seq() {
        let mut f = frame(5, 1, json!({"a":1}));
        f.views = vec![(FrameAudience::Overlay, Arc::from(r#"{"lang":"zh-CN"}"#))];
        let mut b = Broadcaster::new();
        let out = b.flush(&f, &dict());
        let channels: Vec<_> = out.iter().map(|e| e.channel).collect();
        assert_eq!(
            channels,
            vec![I18N_CHANNEL, STATE_SHARD_CHANNEL, STATE_CHANNEL]
        );
        assert!(out[0].views.is_empty(), "字典不裁剪");
        let shard_views: Vec<(FrameAudience, &str)> =
            out[1].views.iter().map(|(a, j)| (*a, &**j)).collect();
        assert_eq!(
            shard_views,
            vec![(FrameAudience::MainProjection, r#"{"settings":{"a":1}}"#)],
            "分片只有主窗投影一份裁剪版（metaStats / bgPool 不收），悬浮层与没声明的主窗收全量"
        );
        assert_eq!(out[2].views.len(), 1);
        assert_eq!(&*out[2].views[0].1, r#"{"seq":5,"lang":"zh-CN"}"#);
        assert_eq!(
            out[2].payload_value()["game"]["turn"],
            json!(1),
            "全量载荷照旧"
        );
        let ready = b.on_renderer_ready("overlay", &f, &dict());
        assert_eq!(
            ready.last().map(|e| e.views.len()),
            Some(1),
            "补发的热帧同样带裁剪版"
        );
        assert!(ready[0].views.is_empty(), "补发的字典不裁剪");
        assert_eq!(ready[1].channel, STATE_SHARD_CHANNEL);
        assert_eq!(
            ready[1].views.iter().map(|(a, _)| *a).collect::<Vec<_>>(),
            vec![FrameAudience::MainProjection],
            "补发的分片同样带主窗投影那份"
        );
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

    /* ─────────── r14-frame-keys：订阅时声明受众（主窗投影） ─────────── */

    /// 对局态 7 键都有值的一帧（`seq` / 字典 / 分片照旧不进热帧主体；`status` 由受众字段另挂，同生产装配先摘下）。
    fn in_game_state() -> hm_core::types::AppState {
        use hm_core::types::{AppState, GameVM};
        AppState {
            seq: 9,
            lang: "zh-CN".to_string(),
            game: GameVM {
                in_game: true,
                turn: 4,
                ..GameVM::default()
            },
            secrets: Some(Default::default()),
            grave: Some(Default::default()),
            board: Some(Default::default()),
            counters: Some(Default::default()),
            effects: Some(Default::default()),
            discover: Some(Default::default()),
            bg: Some(Default::default()),
            session: Some(Default::default()),
            meta_stats_sample: true,
            ..AppState::default()
        }
    }

    /// 热帧主体逐字段记下的区间：每段恰好是 `"键":值`，按序用逗号拼回即整串热帧；键序与旧路径（`to_value` → 摘键）相同。
    #[test]
    fn hot_frame_body_records_each_top_level_field() {
        let st = in_game_state();
        let body = super::hot_frame_body(&st).expect("直出");
        assert_eq!(body.json, hot_frame_json(&st).expect("直出"));
        let Value::Object(mut tree) = serde_json::to_value(&st).expect("旧路径") else {
            unreachable!()
        };
        tree.retain(|k, _| !is_hot_skipped(k));
        let keys: Vec<&str> = body.keys().collect();
        let want: Vec<&str> = tree.keys().map(String::as_str).collect();
        assert_eq!(keys, want, "键序同旧路径");
        let mut rebuilt = String::from("{");
        for (i, (key, span)) in body.fields.iter().enumerate() {
            let text = &body.json[span.clone()];
            let value = text
                .strip_prefix(&format!("\"{key}\":"))
                .unwrap_or_else(|| panic!("{key} 段不以 \"键\": 开头：{text}"));
            assert_eq!(
                serde_json::from_str::<Value>(value).expect("值是 JSON"),
                tree[*key],
                "{key}"
            );
            if i > 0 {
                rebuilt.push(',');
            }
            rebuilt.push_str(text);
        }
        rebuilt.push('}');
        assert_eq!(rebuilt, body.json);
    }

    /// 主窗投影只收 `MAIN_PROJECTION_KEYS`：热帧主体按区间挑（对局态 7 键不收）、受众字段里悬浮层类的不收、`status` 收整份；
    /// 收下的每个键与全量逐值相同。没声明受众的主窗（TS 桥）这一帧与全量相同、不列裁剪版。
    #[test]
    fn main_projection_view_keeps_only_projection_keys() {
        let st = in_game_state();
        let body = super::hot_frame_body(&st).expect("直出");
        let status = ScopedField {
            key: "status",
            full: Some(r#"{"health":1,"page":{"rows":[]}}"#.to_string()),
            views: vec![(FrameAudience::Overlay, Some(r#"{"health":1}"#.to_string()))],
        };
        let overlay = ScopedField::overlay_only("overlay", Some(r#"{"phase":"game"}"#.to_string()));
        // 只有悬浮层类字段挂在主窗外：没声明受众的主窗也有一份（少 overlay）
        let (full, views) = assemble_scoped(&body, &[status.clone(), overlay]);
        let full: Map<String, Value> = serde_json::from_str(&full).expect("合法 JSON");
        let view = |audience: FrameAudience| -> Map<String, Value> {
            let json = views
                .iter()
                .find(|(a, _)| *a == audience)
                .map(|(_, json)| json.to_string())
                .expect("该受众有裁剪版");
            serde_json::from_str(&json).expect("合法 JSON")
        };
        let main = view(FrameAudience::Main);
        let lean = view(FrameAudience::MainProjection);
        let dropped: Vec<&str> = full
            .keys()
            .map(String::as_str)
            .filter(|k| !lean.contains_key(*k))
            .collect();
        assert_eq!(
            dropped,
            ["secrets", "grave", "board", "counters", "effects", "discover", "bg", "overlay"],
            "主窗投影少对局态 7 键与悬浮层类字段"
        );
        for (key, value) in &lean {
            assert!(
                hm_core::ipc::MAIN_PROJECTION_KEYS.contains(&key.as_str()),
                "{key} 不在主窗投影键表里"
            );
            assert_eq!(value, &full[key], "{key} 与全量同值");
        }
        assert_eq!(lean["status"], full["status"], "status 收整份（含 page）");
        // 没声明受众的主窗：对局态 7 键照收（与改造前相同），只少悬浮层类字段
        let mut main_rest = full.clone();
        main_rest.remove("overlay");
        assert_eq!(main, main_rest);

        // 没有悬浮层类字段时：没声明的主窗与全量相同（不列），主窗投影照样有自己那份
        let (_, views) = assemble_scoped(&body, std::slice::from_ref(&status));
        let audiences: Vec<FrameAudience> = views.iter().map(|(a, _)| *a).collect();
        assert_eq!(
            audiences,
            [FrameAudience::Overlay, FrameAudience::MainProjection]
        );
    }

    /// 声明的受众：只有主窗声明主窗投影才换成 `MainProjection`；没声明 / `null` / 不认识的值 / 非主窗声明，一律按 label。
    #[test]
    fn declared_audience_only_applies_main_projection_on_the_main_window() {
        let main_projection = json!(hm_core::ipc::STATE_STREAM_AUDIENCE_MAIN);
        assert_eq!(
            FrameAudience::of_subscription("main", Some(&main_projection)),
            FrameAudience::MainProjection
        );
        assert_eq!(
            FrameAudience::of_subscription("main", None),
            FrameAudience::Main,
            "TS 桥恒不传"
        );
        assert_eq!(
            FrameAudience::of_subscription("main", Some(&Value::Null)),
            FrameAudience::Main
        );
        for odd in [json!("overlay"), json!(1), json!({ "keys": ["seq"] })] {
            assert_eq!(
                FrameAudience::of_subscription("main", Some(&odd)),
                FrameAudience::Main,
                "{odd}"
            );
        }
        for label in ["overlay", "panel-deck"] {
            assert_eq!(
                FrameAudience::of_subscription(label, Some(&main_projection)),
                FrameAudience::Overlay,
                "{label} 声明主窗投影不认"
            );
        }
        assert_eq!(FrameAudience::Main.keeps(), None);
        assert_eq!(FrameAudience::Overlay.keeps(), None);
        assert_eq!(
            FrameAudience::MainProjection.keeps(),
            Some(&hm_core::ipc::MAIN_PROJECTION_KEYS[..])
        );
    }

    /// 分片对主窗投影只发 settings / cloud / skin：这一批只有 metaStats 类变了时它那份是 `{}`，只有它收的分片变了时
    /// 不列裁剪版；悬浮层与没声明的主窗照旧收全量。
    #[test]
    fn shards_are_trimmed_for_the_main_projection_only() {
        let mut b = Broadcaster::new();
        let shard_view = |out: &[super::Emit]| -> Option<String> {
            out.iter()
                .find(|e| e.channel == STATE_SHARD_CHANNEL)
                .and_then(|e| {
                    e.views
                        .iter()
                        .find(|(a, _)| *a == FrameAudience::MainProjection)
                        .map(|(_, json)| json.to_string())
                })
        };
        let first = b.flush(&frame(1, 1, json!({"a":1})), &dict());
        assert_eq!(
            shard_view(&first).as_deref(),
            Some(r#"{"settings":{"a":1}}"#)
        );
        assert_eq!(
            first[1].payload_value(),
            json!({ "settings": {"a":1}, "metaStats": {"a":1}, "bgPool": null }),
            "全量照旧"
        );
        // 只有 metaStats 变了：主窗投影那份是空对象
        let mut meta_only = state(2, 1, json!({"a":1}));
        meta_only.insert("metaStats".to_string(), json!({ "b": 2 }));
        let out = b.flush(&StateFrame::from_state_map(&meta_only), &dict());
        assert_eq!(shard_view(&out).as_deref(), Some("{}"));
        assert_eq!(out[0].payload_value(), json!({ "metaStats": { "b": 2 } }));
        // 只有 settings 变了：主窗投影与全量相同，不列
        let mut settings_only = state(3, 1, json!({"a":2}));
        settings_only.insert("metaStats".to_string(), json!({ "b": 2 }));
        let out = b.flush(&StateFrame::from_state_map(&settings_only), &dict());
        assert_eq!(out[0].channel, STATE_SHARD_CHANNEL);
        assert!(out[0].views.is_empty(), "主窗投影全收：不列");
    }

    /* ─────────── r14-getstate-audience：`get-state` 按受众出快照 ─────────── */

    /// 不按键裁的受众（没声明的主窗、悬浮层类）的快照就是 `to_state_map`：全量热帧，与改造前逐字节相同。
    ///
    /// 主窗投影只留 `MAIN_PROJECTION_KEYS`：热帧取它的裁剪版（`status` 整份，不收对局态 7 键与悬浮层类字段），分片只留
    /// settings / cloud / skin，收下的键与全量逐值相同。没算裁剪版的帧按全量取，同样按键裁。
    #[test]
    fn state_map_for_audience_trims_only_the_main_projection() {
        let body = super::hot_frame_body(&in_game_state()).expect("直出");
        let status = ScopedField {
            key: "status",
            full: Some(r#"{"health":1,"page":{"rows":[]}}"#.to_string()),
            views: vec![(FrameAudience::Overlay, Some(r#"{"health":1}"#.to_string()))],
        };
        let overlay = ScopedField::overlay_only("overlay", Some(r#"{"phase":"game"}"#.to_string()));
        let hot = assemble_scoped(&body, &[status, overlay]);
        let shards = STATE_SHARD_KEYS
            .iter()
            .map(|key| (*key, ShardValue::by_content(json!({ "shard": key }))))
            .collect();
        let frame = StateFrame::new(9, hot, "zh-CN".to_string(), shards);

        // 没声明 / 悬浮层类：与改造前同一条路径、同一串字节
        let whole = frame.to_state_map();
        let old = serde_json::to_string(&whole).expect("序列化");
        for audience in [FrameAudience::Main, FrameAudience::Overlay] {
            assert_eq!(
                serde_json::to_string(&frame.to_state_map_for(audience)).expect("序列化"),
                old,
                "{audience:?}：全量热帧，不按 label 裁"
            );
        }
        assert_eq!(
            whole["status"]["page"],
            json!({ "rows": [] }),
            "全量带 status.page"
        );
        assert!(whole.contains_key("overlay"), "全量带悬浮层类字段");

        // 主窗投影
        let lean = frame.to_state_map_for(FrameAudience::MainProjection);
        let dropped: Vec<&str> = whole
            .keys()
            .map(String::as_str)
            .filter(|k| !lean.contains_key(*k))
            .collect();
        assert_eq!(
            dropped,
            [
                "secrets",
                "grave",
                "board",
                "counters",
                "effects",
                "discover",
                "bg",
                "overlay",
                "metaStats",
                "metaStatsSources",
                "metaStatsSample",
                "bgPool",
            ],
            "只少对局态 7 键、悬浮层类字段与 metaStats 类 / bgPool 分片"
        );
        for (key, value) in &lean {
            assert!(
                hm_core::ipc::MAIN_PROJECTION_KEYS.contains(&key.as_str()),
                "{key} 不在主窗投影键表里"
            );
            assert_eq!(Some(value), whole.get(key), "{key} 与全量同值");
        }
        assert_eq!(lean.keys().next().map(String::as_str), Some("seq"));
        assert_eq!(lean["status"], whole["status"], "status 收整份（含 page）");

        // 没算裁剪版的帧：按全量取，同样按键裁
        let bare = StateFrame::from_state_map(&state(3, 1, json!({"a":1})));
        assert!(bare.views.is_empty());
        let mut keys: Vec<String> = bare
            .to_state_map_for(FrameAudience::MainProjection)
            .keys()
            .cloned()
            .collect();
        // seq 恒在首位；其余键的先后随 serde_json Map 的实现（preserve_order 是否经 feature 合并打开）而变，不比顺序
        assert_eq!(keys.first().map(String::as_str), Some("seq"));
        keys.sort();
        assert_eq!(keys, ["game", "lang", "seq", "settings"]);
        assert_eq!(
            bare.to_state_map_for(FrameAudience::Main),
            bare.to_state_map()
        );
    }
}

/// 每窗 Channel 订阅表（w0-channel）：不起窗口，`Channel::new` 的回调直接抓包（`test_support`）。
#[cfg(test)]
mod channel_tests {
    use super::{
        Broadcaster, Emit, EmitTarget, FrameAudience, FrameChannels, StateFrame, I18N_CHANNEL,
        STATE_CHANNEL, STATE_SHARD_CHANNEL,
    };
    use crate::test_support::{
        capture_channel as capture, decode_frames as decoded, failing_channel as failing,
    };
    use hm_core::ipc::StreamKind;
    use serde_json::{json, Value};
    use std::sync::atomic::Ordering;
    use std::sync::Arc;

    fn frame(seq: i64, turn: i64) -> StateFrame {
        let Value::Object(state) = json!({
            "seq": seq,
            "lang": "zh-CN",
            "game": { "turn": turn },
            "settings": { "a": 1 },
            "bgPool": null,
        }) else {
            unreachable!()
        };
        StateFrame::from_state_map(&state)
    }

    fn dict() -> Arc<str> {
        Arc::from(r#"{"k":"v"}"#)
    }

    /// 「窗口都还在」。
    fn all_alive(_: &str) -> bool {
        true
    }

    /// 三个事件名与 Channel 帧标签一一对应（渲染层按标签分流、回落路径按事件名订阅，两边同一张表）。
    #[test]
    fn stream_kinds_match_the_event_channels() {
        assert_eq!(StreamKind::from_event(I18N_CHANNEL), Some(StreamKind::I18n));
        assert_eq!(
            StreamKind::from_event(STATE_SHARD_CHANNEL),
            Some(StreamKind::Shard)
        );
        assert_eq!(
            StreamKind::from_event(STATE_CHANNEL),
            Some(StreamKind::State)
        );
    }

    /// 全局广播：每个订阅按「字典 → 分片 → 热帧」收到三条，载荷与事件路径逐字节相同；
    /// 全局消息不算「已定向投出」（事件照发，给没订阅的窗口）。
    #[test]
    fn every_subscriber_gets_each_stream_in_order_with_event_identical_payloads() {
        let mut b = Broadcaster::new();
        let emits = b.flush(&frame(1, 3), &dict());
        let mut table = FrameChannels::default();
        let (overlay, got_overlay) = capture();
        let (panel, got_panel) = capture();
        assert!(table.subscribe("overlay", overlay).is_none());
        assert!(table.subscribe("panel-deck", panel).is_none());
        let out = table.deliver(&emits, &all_alive);
        assert_eq!(out.sent, 6, "两扇窗 × 三条");
        assert_eq!(out.routed, vec![false; 3]);
        assert!(out.dropped.is_empty());
        for got in [&got_overlay, &got_panel] {
            let msgs = decoded(got);
            let kinds: Vec<StreamKind> = msgs.iter().map(|(k, _)| *k).collect();
            assert_eq!(
                kinds,
                vec![StreamKind::I18n, StreamKind::Shard, StreamKind::State]
            );
            for ((_, payload), e) in msgs.iter().zip(&emits) {
                assert_eq!(
                    *payload,
                    e.payload_value(),
                    "{} 载荷与事件路径不同",
                    e.channel
                );
            }
            // 原始字节 = 标签 + 事件载荷原样（不是再序列化一遍的等价 JSON）
            let raw = got.lock().expect("抓包");
            assert_eq!(&raw[2][1..], emits[2].payload.as_bytes());
        }
        assert_eq!(decoded(&got_overlay)[2].1["game"]["turn"], json!(3));
    }

    /// `renderer-ready` 的整份补发只写那扇窗的 Channel（并标为已定向投出）；没订阅的窗口不经 Channel。
    #[test]
    fn renderer_ready_replay_goes_only_to_that_windows_channel() {
        let mut b = Broadcaster::new();
        let mut table = FrameChannels::default();
        let (overlay, got_overlay) = capture();
        let (panel, got_panel) = capture();
        table.subscribe("overlay", overlay);
        table.subscribe("panel-deck", panel);
        let out = table.deliver(
            &b.on_renderer_ready("overlay", &frame(2, 1), &dict()),
            &all_alive,
        );
        assert_eq!(out.routed, vec![true; 3], "三条定向消息都经 Channel 投出");
        assert_eq!(out.sent, 3);
        assert_eq!(decoded(&got_overlay).len(), 3);
        assert!(
            got_panel.lock().expect("抓包").is_empty(),
            "别的窗口不收补发"
        );
        // 没订阅的窗口（回落到事件路径）：Channel 一条不写，由调用方 emit_str_to
        let out = table.deliver(
            &b.on_renderer_ready("main", &frame(3, 1), &dict()),
            &all_alive,
        );
        assert_eq!(out.routed, vec![false; 3]);
        assert_eq!(out.sent, 0);
    }

    /// 页面重载后重新订阅：同一扇窗的旧 Channel 被替换并交回，之后只写新的。
    #[test]
    fn resubscribe_replaces_and_hands_back_the_old_channel() {
        let mut table = FrameChannels::default();
        let (old, got_old) = capture();
        let old_id = old.id();
        let (new, got_new) = capture();
        assert!(table.subscribe("main", old).is_none());
        let replaced = table.subscribe("main", new).expect("旧订阅交回");
        assert_eq!(replaced.id(), old_id);
        drop(replaced);
        let mut b = Broadcaster::new();
        table.deliver(&b.flush(&frame(1, 1), &dict()), &all_alive);
        assert!(
            got_old.lock().expect("抓包").is_empty(),
            "旧页面的 Channel 不再写"
        );
        assert_eq!(decoded(&got_new).len(), 3);
        assert!(table.contains("main"));
        assert!(table.remove("main").is_some());
        assert!(!table.contains("main"));
        assert!(table.remove("main").is_none());
    }

    /// 关窗 / 写失败：窗口已不在的订阅先摘掉、一条不写；写失败的本批不再写、批末摘掉，之后也不再写。
    #[test]
    fn closed_windows_and_failed_writes_are_dropped() {
        let mut table = FrameChannels::default();
        let (overlay, got_overlay) = capture();
        let (dead, dead_calls) = failing();
        let (closed, got_closed) = capture();
        table.subscribe("overlay", overlay);
        table.subscribe("panel-deck", dead);
        table.subscribe("panel-opp", closed);
        let alive = |label: &str| label != "panel-opp";
        let mut b = Broadcaster::new();
        let out = table.deliver(&b.flush(&frame(1, 1), &dict()), &alive);
        assert_eq!(dead_calls.load(Ordering::SeqCst), 1, "写失败之后本批不再写");
        assert!(
            got_closed.lock().expect("抓包").is_empty(),
            "窗口已不在：一条不写"
        );
        assert_eq!(out.dropped.len(), 2);
        assert_eq!(out.sent, 3, "只有 overlay 的三条");
        assert!(table.contains("overlay"));
        assert!(!table.contains("panel-deck"));
        assert!(!table.contains("panel-opp"));
        drop(out);
        table.deliver(&b.flush(&frame(2, 2), &dict()), &all_alive);
        assert_eq!(
            dead_calls.load(Ordering::SeqCst),
            1,
            "摘掉之后不再往死 Channel 写"
        );
        assert_eq!(decoded(&got_overlay).len(), 4, "热帧变了：overlay 再收一条");
    }

    /// r10-gaps-b：按受众挑热帧字节——主窗收全量，悬浮层 / 面板收裁剪版；字典 / 分片人人相同；`renderer-ready`
    /// 的定向补发按那扇窗的受众收。
    #[test]
    fn each_window_gets_the_hot_frame_for_its_audience() {
        // 裁剪版去掉了 `game`（全量热帧是 `{"lang":"zh-CN","game":{"turn":3}}`）
        let lite = r#"{"lang":"zh-CN"}"#;
        let mut f = frame(1, 3);
        f.views = vec![(FrameAudience::Overlay, Arc::from(lite))];
        let mut b = Broadcaster::new();
        let emits = b.flush(&f, &dict());
        assert_eq!(emits.len(), 3);
        let mut table = FrameChannels::default();
        let (main, got_main) = capture();
        let (overlay, got_overlay) = capture();
        let (panel, got_panel) = capture();
        table.subscribe("main", main);
        table.subscribe("overlay", overlay);
        table.subscribe("panel-deck", panel);
        let out = table.deliver(&emits, &all_alive);
        assert_eq!(out.sent, 9, "三扇窗 × 三条");
        assert_eq!(out.routed, vec![false; 3]);
        {
            let raw = got_main.lock().expect("抓包");
            assert_eq!(&raw[2][1..], emits[2].payload.as_bytes(), "主窗：全量热帧");
        }
        assert_eq!(decoded(&got_main)[2].1["game"]["turn"], json!(3));
        for got in [&got_overlay, &got_panel] {
            let raw = got.lock().expect("抓包");
            assert_eq!(&raw[0][1..], emits[0].payload.as_bytes(), "字典不分受众");
            assert_eq!(&raw[1][1..], emits[1].payload.as_bytes(), "分片不分受众");
            assert_eq!(
                &raw[2][1..],
                br#"{"seq":1,"lang":"zh-CN"}"#.as_slice(),
                "悬浮层 / 面板：裁剪版"
            );
        }
        // 定向补发：悬浮层按自己的受众收；主窗收全量
        table.deliver(&b.on_renderer_ready("overlay", &f, &dict()), &all_alive);
        assert_eq!(
            decoded(&got_overlay).last().map(|(_, v)| v.clone()),
            Some(json!({ "seq": 1, "lang": "zh-CN" }))
        );
        table.deliver(&b.on_renderer_ready("main", &f, &dict()), &all_alive);
        assert_eq!(
            decoded(&got_main).last().map(|(_, v)| v.clone()),
            Some(emits[2].payload_value())
        );
    }

    /// r14-frame-keys：声明了主窗投影的主窗订阅只收投影的键（热帧少对局态 7 键、分片少 metaStats / bgPool），整份补发
    /// 同样；没声明受众的主窗（协议兜底；r15 起没有 TS 主窗）与悬浮层收到的字节与事件载荷逐字节相同。
    #[test]
    fn declared_main_projection_gets_trimmed_bytes_and_undeclared_windows_do_not() {
        use super::ShardValue;
        let st = hm_core::types::AppState {
            lang: "zh-CN".to_string(),
            secrets: Some(Default::default()),
            counters: Some(Default::default()),
            bg: Some(Default::default()),
            ..hm_core::types::AppState::default()
        };
        let body = super::hot_frame_body(&st).expect("直出");
        let f = StateFrame::new(
            3,
            super::assemble_scoped(&body, &[]),
            "zh-CN".to_string(),
            vec![
                ("settings", ShardValue::by_content(json!({ "a": 1 }))),
                (
                    "metaStats",
                    ShardValue::by_content(json!({ "CS2_029": { "wr": 55.0 } })),
                ),
                ("bgPool", ShardValue::by_content(Value::Null)),
            ],
        );
        let mut b = Broadcaster::new();
        let emits = b.flush(&f, &dict());
        assert_eq!(emits.len(), 3);

        // 两张表：订阅表按 label 一条，同一个 label 的两种订阅分开看
        let declared = json!(hm_core::ipc::STATE_STREAM_AUDIENCE_MAIN);
        let mut hm_ui = FrameChannels::default();
        let (lean, got_lean) = capture();
        hm_ui.subscribe_as(
            "main",
            FrameAudience::of_subscription("main", Some(&declared)),
            lean,
        );
        let mut ts = FrameChannels::default();
        let (main, got_main) = capture();
        let (overlay, got_overlay) = capture();
        ts.subscribe("main", main);
        ts.subscribe("overlay", overlay);
        hm_ui.deliver(&emits, &all_alive);
        ts.deliver(&emits, &all_alive);

        for got in [&got_main, &got_overlay] {
            let raw = got.lock().expect("抓包");
            assert_eq!(raw.len(), 3);
            for (bytes, e) in raw.iter().zip(&emits) {
                assert_eq!(
                    &bytes[1..],
                    e.payload.as_bytes(),
                    "{} 逐字节同事件载荷",
                    e.channel
                );
            }
        }
        let lean = decoded(&got_lean);
        assert_eq!(lean[0].1, json!({ "k": "v" }), "字典不分受众");
        assert_eq!(
            lean[1].1,
            json!({ "settings": { "a": 1 } }),
            "分片只收 settings"
        );
        let full = emits[2].payload_value();
        let mut want = full.as_object().expect("对象").clone();
        for key in [
            "secrets", "grave", "board", "counters", "effects", "discover", "bg",
        ] {
            assert!(want.remove(key).is_some(), "全量带 {key}");
        }
        assert_eq!(
            lean[2].1,
            Value::Object(want),
            "热帧少对局态 7 键，其余同全量"
        );
        assert_eq!(lean[2].1["seq"], json!(3));

        // 页面重载后的整份补发：同样按声明的受众收
        hm_ui.deliver(&b.on_renderer_ready("main", &f, &dict()), &all_alive);
        let lean = decoded(&got_lean);
        assert_eq!(lean.len(), 6);
        assert_eq!(lean[4].1, json!({ "settings": { "a": 1 } }));
        assert!(lean[5].1.get("secrets").is_none());
        assert!(lean[5].1.get("bg").is_none());
    }

    /// 非状态流的消息（热键 / 剪贴板 / 聚焦……）不经 Channel。
    #[test]
    fn non_stream_messages_do_not_use_channels() {
        let mut table = FrameChannels::default();
        let (overlay, got) = capture();
        table.subscribe("overlay", overlay);
        let hotkey = Emit {
            target: EmitTarget::Window("overlay".to_string()),
            channel: "overlay-hotkey",
            payload: Arc::from(r#"{"action":"toggle-lock"}"#),
            views: Vec::new(),
        };
        let out = table.deliver(&[hotkey], &all_alive);
        assert_eq!(out.routed, vec![false]);
        assert_eq!(out.sent, 0);
        assert!(got.lock().expect("抓包").is_empty());
    }
}

/// 状态流消费者确认与在途预算（审阅 A08）：不起窗口，`Channel::new` 的回调直接抓包 / 计数。
///
/// 大消息一律写进只计数的 Channel（[`sink`]），不让抓包把测试内存撑大；单测峰值约 3 份最大载荷（≤ 20 MiB）。
#[cfg(test)]
mod stream_ack_tests {
    use super::{
        Broadcaster, Emit, EmitTarget, FrameAudience, FrameChannel, FrameChannels, StateFrame,
        StreamAck, MAX_ORPHANED_BYTES, MAX_UNACKED_BYTES, MAX_UNACKED_MSGS,
        RESYNC_REQUEST_MIN_INTERVAL, RESYNC_RETRY_ACKS, STATE_CHANNEL,
    };
    use crate::test_support::{capture_channel as capture, decode_frames as decoded};
    use hm_core::ipc::StreamKind;
    use serde_json::{json, Value};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    const MIB: usize = 1024 * 1024;

    fn frame(seq: i64) -> StateFrame {
        let Value::Object(state) = json!({
            "seq": seq,
            "lang": "zh-CN",
            "game": { "turn": 1 },
            "settings": { "a": 1 },
            "bgPool": null,
        }) else {
            unreachable!()
        };
        StateFrame::from_state_map(&state)
    }

    fn dict() -> Arc<str> {
        Arc::from(r#"{"k":"v"}"#)
    }

    /// 「窗口都还在」。
    fn all_alive(_: &str) -> bool {
        true
    }

    /// 一条热帧广播（载荷 `{"seq":n}`）。
    fn hot(n: usize) -> Emit {
        Emit::all(STATE_CHANNEL, Arc::from(format!(r#"{{"seq":{n}}}"#)))
    }

    /// 恰好 `len` 字节的 JSON 串载荷（写进 Channel 是 `len + 1` 字节：多 1 字节帧标签）。
    fn blob(len: usize) -> Arc<str> {
        let mut s = String::with_capacity(len);
        s.push('"');
        s.extend(std::iter::repeat_n('x', len - 2));
        s.push('"');
        Arc::from(s)
    }

    /// 定向给 `label` 的一条热帧（整份重发的形状：`renderer-ready` / 确认触发的补发都是定向消息）。
    fn replay_to(label: &str, payload: Arc<str>) -> Emit {
        Emit {
            target: EmitTarget::Window(label.to_string()),
            channel: STATE_CHANNEL,
            payload,
            views: Vec::new(),
        }
    }

    /// 只计数、不留字节的 Channel。
    fn sink() -> (FrameChannel, Arc<AtomicUsize>) {
        let writes = Arc::new(AtomicUsize::new(0));
        let hits = Arc::clone(&writes);
        let channel = FrameChannel::new(move |_| {
            hits.fetch_add(1, Ordering::SeqCst);
            Ok(())
        });
        (channel, writes)
    }

    /// 前 `ok` 次写成功、之后一律失败的 Channel（渲染进程中途没了）。
    fn flaky(ok: usize) -> FrameChannel {
        let calls = AtomicUsize::new(0);
        FrameChannel::new(move |_| {
            if calls.fetch_add(1, Ordering::SeqCst) < ok {
                Ok(())
            } else {
                Err(tauri::Error::WindowNotFound)
            }
        })
    }

    /// 按 label 定受众登记，交回代次（被替换的旧 Channel 直接丢弃）。
    fn join(table: &mut FrameChannels, label: &str, channel: FrameChannel) -> u64 {
        table
            .subscribe_tracked(label, FrameAudience::of_label(label), channel)
            .0
    }

    /// 这扇窗当前订阅的确认账（[`FrameChannels::diagnostics`]）。
    fn diag(table: &FrameChannels, label: &str) -> Value {
        table.diagnostics()["windows"][label].clone()
    }

    /// 这扇窗跨订阅遗留的账；没有遗留时为 `null`。
    fn orphaned(table: &FrameChannels, label: &str) -> Value {
        table.diagnostics()["orphaned"][label].clone()
    }

    fn accepted(resync: bool) -> StreamAck {
        StreamAck::Accepted { resync }
    }

    /// 不确认、一批连发 `n` 条热帧（载荷 `{"seq":1}` 起），交回写出的份数。
    fn flood(table: &mut FrameChannels, n: usize) -> usize {
        let emits: Vec<Emit> = (1..=n).map(hot).collect();
        table.deliver(&emits, &all_alive).sent
    }

    /// 连发 40 帧不确认：只写出前 32 条（条数预算），第 33 条起停写并记「恢复时整份重发」；停写只记一次
    /// （`stalls` = 1，告警随之只打一次），停写期间再来的热帧一条不写。字节预算同理：1 MiB 的消息写到第 4 条超 4 MiB。
    #[test]
    fn forty_unacked_frames_write_at_most_the_budget_then_stall_once_a08() {
        assert_eq!(MAX_UNACKED_MSGS, 32);
        assert_eq!(MAX_UNACKED_BYTES, 4 * MIB as u64);
        let mut table = FrameChannels::default();
        let (overlay, got) = capture();
        join(&mut table, "overlay", overlay);
        assert_eq!(flood(&mut table, 40), MAX_UNACKED_MSGS);
        let seqs: Vec<Value> = decoded(&got)
            .into_iter()
            .map(|(_, v)| v["seq"].clone())
            .collect();
        let want: Vec<Value> = (1..=MAX_UNACKED_MSGS).map(|n| json!(n)).collect();
        assert_eq!(seqs, want, "写出的是前 32 条，超预算的丢弃");
        assert!(table.is_stalled("overlay"));
        let d = diag(&table, "overlay");
        assert_eq!(d["sent"], json!(32));
        assert_eq!(d["unacked"], json!(32));
        assert_eq!(d["needResync"], json!(true));
        assert_eq!(d["stalls"], json!(1), "40 条里 8 条撞预算，停写只记一次");
        // 停写期间：再来一批照样不写，也不再记停写
        assert_eq!(flood(&mut table, 5), 0);
        assert_eq!(got.lock().expect("抓包").len(), 32);
        assert_eq!(diag(&table, "overlay")["stalls"], json!(1));

        let mut table = FrameChannels::default();
        let (panel, writes) = sink();
        join(&mut table, "panel-deck", panel);
        let mib = blob(MIB);
        let emits: Vec<Emit> = (0..5)
            .map(|_| Emit::all(STATE_CHANNEL, Arc::clone(&mib)))
            .collect();
        assert_eq!(table.deliver(&emits, &all_alive).sent, 3);
        assert_eq!(writes.load(Ordering::SeqCst), 3);
        assert!(table.is_stalled("panel-deck"));
        let d = diag(&table, "panel-deck");
        assert_eq!(d["inflightBytes"], json!(3 * (MIB as u64 + 1)));
        assert_eq!(d["stalls"], json!(1));
    }

    /// 累计确认只扣已确认的那部分：发 10 条、确认 4 → 在途 6；重复 / 更旧的确认不弹出、不回退，但都算心跳；
    /// 确认 10 → 清零。
    #[test]
    fn cumulative_ack_releases_only_the_acknowledged_part_a08() {
        let mut table = FrameChannels::default();
        let (overlay, got) = capture();
        let sub = join(&mut table, "overlay", overlay);
        assert_eq!(flood(&mut table, 10), 10);
        let lens: Vec<u64> = got
            .lock()
            .expect("抓包")
            .iter()
            .map(|m| m.len() as u64)
            .collect();
        let tail = |from: usize| -> u64 { lens[from..].iter().sum() };
        assert_eq!(diag(&table, "overlay")["inflightBytes"], json!(tail(0)));

        assert_eq!(table.ack("overlay", sub, 4), accepted(false));
        let d = diag(&table, "overlay");
        assert_eq!(d["acked"], json!(4));
        assert_eq!(d["unacked"], json!(6));
        assert_eq!(d["inflightBytes"], json!(tail(4)), "只扣前 4 条的字节");

        // 重复确认 / 比已确认还旧的确认：不弹出、不回退
        assert_eq!(table.ack("overlay", sub, 4), accepted(false));
        assert_eq!(table.ack("overlay", sub, 2), accepted(false));
        let d = diag(&table, "overlay");
        assert_eq!(d["acked"], json!(4));
        assert_eq!(d["unacked"], json!(6));
        assert_eq!(d["inflightBytes"], json!(tail(4)));
        assert_eq!(table.subs[0].acks, 3, "三次确认都算心跳");

        assert_eq!(table.ack("overlay", sub, 10), accepted(false));
        let d = diag(&table, "overlay");
        assert_eq!(d["acked"], json!(10));
        assert_eq!(d["unacked"], json!(0));
        assert_eq!(d["inflightBytes"], json!(0));
        assert_eq!(d["stalled"], json!(false));
    }

    /// 被拒的确认（`state-stream-ack` 回包：`stale-sub` / `out-of-range` / `not-subscribed`）：上一条订阅或 0 代的
    /// 迟到确认、超过已写出条数的、没订阅的窗口；被拒的不算心跳。
    #[test]
    fn acks_from_another_subscription_beyond_sent_or_unsubscribed_are_rejected_a08() {
        let mut table = FrameChannels::default();
        let (old, _) = capture();
        let (new, _) = capture();
        let first = join(&mut table, "main", old);
        assert_eq!(first, 1, "代次从 1 起（0 = 宿主不收确认）");
        let second = join(&mut table, "main", new);
        assert!(second > first, "同一扇窗重新订阅换新代次");
        assert_eq!(table.sub_of("main"), Some(second));
        assert_eq!(table.renderer_progress("main"), Some((second, 0)));
        assert_eq!(table.ack("main", first, 0), StreamAck::StaleSub);
        assert_eq!(table.ack("main", 0, 0), StreamAck::StaleSub);
        assert_eq!(
            table.ack("main", second, 1),
            StreamAck::OutOfRange,
            "一条没写"
        );
        assert_eq!(flood(&mut table, 2), 2);
        assert_eq!(table.ack("main", second, 3), StreamAck::OutOfRange);
        assert_eq!(
            table.renderer_progress("main"),
            Some((second, 0)),
            "无效确认不延长未响应恢复期"
        );
        assert_eq!(table.ack("main", second, 2), accepted(false));
        assert_eq!(table.subs[0].acks, 1, "被拒的确认不算心跳");
        assert_eq!(table.ack("overlay", second, 0), StreamAck::NotSubscribed);
        assert!(table.remove("main").is_some());
        assert_eq!(table.sub_of("main"), None);
        assert_eq!(table.ack("main", second, 2), StreamAck::NotSubscribed);
        assert_eq!(
            table.renderer_progress("main"),
            Some((second, 1)),
            "导航摘订阅不丢已确认的进展"
        );
        table.forget_window("main");
        assert_eq!(table.renderer_progress("main"), None);
    }

    /// 停写后的确认（含心跳）把在途降到一半（16 条）以下 → 要定向整份重发，紧接的心跳不重复要；调用方锁外
    /// `push_renderer_ready` 的整份重发按「字典 → 分片 → 热帧」写完（不看预算），need_resync 清掉、恢复常规投递。
    #[test]
    fn stalled_window_asks_for_resync_once_inflight_halves_and_replay_resumes_it_a08() {
        let mut table = FrameChannels::default();
        let (overlay, got) = capture();
        let sub = join(&mut table, "overlay", overlay);
        assert_eq!(flood(&mut table, 40), 32);
        assert!(table.is_stalled("overlay"));
        assert_eq!(table.ack("overlay", sub, 15), accepted(false), "在途 17 条");
        assert_eq!(table.ack("overlay", sub, 16), accepted(true), "在途 16 条");
        assert_eq!(table.ack("overlay", sub, 16), accepted(false), "不重复要");
        assert!(table.is_stalled("overlay"), "重发写出之前仍停写");
        assert_eq!(flood(&mut table, 1), 0);

        let mut b = Broadcaster::new();
        let out = table.deliver(
            &b.on_renderer_ready("overlay", &frame(41), &dict()),
            &all_alive,
        );
        assert_eq!(out.routed, vec![true; 3]);
        assert_eq!(out.sent, 3);
        let msgs = decoded(&got);
        assert_eq!(msgs.len(), 35);
        let kinds: Vec<StreamKind> = msgs[32..].iter().map(|(k, _)| *k).collect();
        assert_eq!(
            kinds,
            vec![StreamKind::I18n, StreamKind::Shard, StreamKind::State]
        );
        assert_eq!(msgs[34].1["seq"], json!(41));
        assert!(!table.is_stalled("overlay"));
        let d = diag(&table, "overlay");
        assert_eq!(d["needResync"], json!(false));
        assert_eq!(d["unacked"], json!(19), "旧的 16 条 + 重发 3 条");
        assert_eq!(d["stalls"], json!(1));
        assert_eq!(flood(&mut table, 1), 1, "恢复常规投递");
        assert_eq!(table.ack("overlay", sub, 36), accepted(false));
        assert_eq!(diag(&table, "overlay")["unacked"], json!(0));
    }

    /// 请求过整份重发后又收到 8 次确认仍没发出（重发任务异常退出），就再请求一次。
    #[test]
    fn resync_request_repeats_when_no_replay_follows_within_eight_acks_a08() {
        let mut table = FrameChannels::default();
        let (overlay, _) = sink();
        let sub = join(&mut table, "overlay", overlay);
        flood(&mut table, 40);
        assert_eq!(table.ack("overlay", sub, 16), accepted(true));
        for _ in 1..RESYNC_RETRY_ACKS {
            assert_eq!(table.ack("overlay", sub, 16), accepted(false));
        }
        assert_eq!(
            table.ack("overlay", sub, 16),
            accepted(true),
            "第 8 次心跳仍没等到重发：再要一次"
        );
        assert_eq!(table.ack("overlay", sub, 16), accepted(false));
    }

    /// 停写期间（在途还没降到一半）的定向整份重发判定不发，但三条都算已接手、不回落事件（订阅了 Channel 的窗口
    /// 不挂事件监听，回落只会绕过限流）；常规广播一条不写；没订阅的窗口照旧回落事件。判定不发不留重发请求。
    #[test]
    fn stalled_window_swallows_targeted_replay_instead_of_falling_back_to_events_a08() {
        let mut table = FrameChannels::default();
        let (overlay, got) = capture();
        let sub = join(&mut table, "overlay", overlay);
        flood(&mut table, 40);
        let mut b = Broadcaster::new();
        let out = table.deliver(
            &b.on_renderer_ready("overlay", &frame(41), &dict()),
            &all_alive,
        );
        assert_eq!(out.routed, vec![true; 3], "已接手，调用方不再走事件");
        assert_eq!(out.sent, 0);
        assert_eq!(got.lock().expect("抓包").len(), 32);
        assert!(table.is_stalled("overlay"));
        assert_eq!(diag(&table, "overlay")["needResync"], json!(true));

        let out = table.deliver(&[hot(42)], &all_alive);
        assert_eq!(out.routed, vec![false], "全局消息本就不算定向");
        assert_eq!(out.sent, 0);
        assert_eq!(got.lock().expect("抓包").len(), 32);

        let out = table.deliver(
            &b.on_renderer_ready("main", &frame(43), &dict()),
            &all_alive,
        );
        assert_eq!(out.routed, vec![false; 3], "没订阅的窗口回落事件");

        assert_eq!(table.ack("overlay", sub, 16), accepted(true));
    }

    /// 跨订阅遗留：替换 / 摘掉（页面重载）时旧订阅没确认的字节记到 label 名下，累计超 64 MiB 后新订阅一登记即
    /// 降级（一条不写、定向的也算已接手、不要重发），页面重载不清；窗口销毁（`forget_window`）才清零。
    ///
    /// 每条订阅只留一份 4 MiB 的整份重发没确认（定向补发不看预算），16 份恰过 64 MiB；载荷共用一份，写进只计数的
    /// Channel，峰值约 12 MiB。
    #[test]
    fn orphaned_bytes_across_resubscriptions_degrade_the_window_until_it_is_destroyed_a08() {
        let snapshot = blob(4 * MIB);
        let each = snapshot.len() as u64 + 1;
        assert!(15 * each <= MAX_ORPHANED_BYTES && 16 * each > MAX_ORPHANED_BYTES);
        let mut table = FrameChannels::default();
        for round in 0..16u64 {
            if round % 2 == 1 {
                // 页面开始重载：先摘（`forget_frame_channel`），再订阅
                assert!(table.remove("main").is_some());
            }
            let (main, writes) = sink();
            join(&mut table, "main", main);
            let want = if round == 0 {
                Value::Null
            } else {
                json!(round * each)
            };
            assert_eq!(orphaned(&table, "main")["bytes"], want, "第 {round} 轮");
            assert!(!table.is_degraded("main"));
            let out = table.deliver(&[replay_to("main", Arc::clone(&snapshot))], &all_alive);
            assert_eq!(out.sent, 1, "第 {round} 轮");
            assert_eq!(writes.load(Ordering::SeqCst), 1);
        }

        let (main, got) = capture();
        let sub = join(&mut table, "main", main);
        assert!(table.is_degraded("main"));
        assert_eq!(
            orphaned(&table, "main"),
            json!({ "bytes": 16 * each, "degraded": true })
        );
        assert_eq!(diag(&table, "main")["degraded"], json!(true));
        assert_eq!(table.deliver(&[hot(1)], &all_alive).sent, 0);
        let mut b = Broadcaster::new();
        let out = table.deliver(&b.on_renderer_ready("main", &frame(2), &dict()), &all_alive);
        assert_eq!(out.routed, vec![true; 3], "降级：定向的也算已接手");
        assert_eq!(out.sent, 0);
        assert!(got.lock().expect("抓包").is_empty());
        assert!(table.stall("main", "测试"));
        assert_eq!(
            table.ack("main", sub, 0),
            accepted(false),
            "降级的窗不要重发"
        );

        // 页面重载不清遗留
        assert!(table.remove("main").is_some());
        let (again, _) = capture();
        join(&mut table, "main", again);
        assert!(table.is_degraded("main"));

        // 窗口销毁才清：同 label 补建的新窗从零起步
        assert!(table.forget_window("main").is_some());
        assert!(!table.contains("main"));
        assert!(!table.is_degraded("main"));
        assert_eq!(orphaned(&table, "main"), Value::Null);
        let (fresh, got) = capture();
        join(&mut table, "main", fresh);
        assert_eq!(diag(&table, "main")["degraded"], json!(false));
        assert_eq!(table.deliver(&[hot(3)], &all_alive).sent, 1);
        assert_eq!(decoded(&got).len(), 1);
    }

    /// 写失败摘掉的订阅：没确认的字节记进遗留；窗口已不在（`alive` 为假）的不记（tauri 的队列随 webview 清了）。
    #[test]
    fn failed_writes_orphan_unacked_bytes_but_closed_windows_do_not_a08() {
        let mut table = FrameChannels::default();
        join(&mut table, "panel-deck", flaky(2));
        assert_eq!(table.deliver(&[hot(1), hot(2)], &all_alive).sent, 2);
        let inflight = diag(&table, "panel-deck")["inflightBytes"].clone();
        assert_eq!(inflight, json!(2 * (r#"{"seq":1}"#.len() as u64 + 1)));
        let out = table.deliver(&[hot(3)], &all_alive);
        assert_eq!(out.sent, 0);
        assert_eq!(out.dropped.len(), 1);
        assert!(!table.contains("panel-deck"));
        assert_eq!(orphaned(&table, "panel-deck")["bytes"], inflight);

        let (opp, _) = capture();
        join(&mut table, "panel-opp", opp);
        assert_eq!(table.deliver(&[hot(4)], &all_alive).sent, 1);
        let alive = |label: &str| label != "panel-opp";
        let out = table.deliver(&[hot(5)], &alive);
        assert_eq!(out.dropped.len(), 1);
        assert_eq!(orphaned(&table, "panel-opp"), Value::Null);
    }

    /// 环空时单条超过字节上限的消息照样放行（之后再来的才停写）；整份重发的字节不计入停写判定，但计入恢复判定。
    #[test]
    fn oversized_message_passes_on_an_empty_ring_and_replay_bytes_do_not_stall_a08() {
        let mut table = FrameChannels::default();
        let (overlay, writes) = sink();
        let sub = join(&mut table, "overlay", overlay);
        let huge = blob(5 * MIB);
        assert!(huge.len() as u64 > MAX_UNACKED_BYTES);
        let huge = Emit::all(STATE_CHANNEL, huge);
        assert_eq!(table.deliver(&[huge], &all_alive).sent, 1);
        assert!(!table.is_stalled("overlay"));
        assert_eq!(table.deliver(&[hot(2)], &all_alive).sent, 0);
        assert!(table.is_stalled("overlay"));
        assert_eq!(table.ack("overlay", sub, 1), accepted(true));
        assert_eq!(writes.load(Ordering::SeqCst), 1);

        // 3 条 1 MiB 常规帧（seq 1..=3）+ 一份 3 MiB 整份重发（seq 4）：在途已超 4 MiB，但不算重发的只有 3 MiB 出头
        let mut table = FrameChannels::default();
        let (overlay, writes) = sink();
        let sub = join(&mut table, "overlay", overlay);
        let mib = blob(MIB);
        let frames: Vec<Emit> = (0..3)
            .map(|_| Emit::all(STATE_CHANNEL, Arc::clone(&mib)))
            .collect();
        assert_eq!(table.deliver(&frames, &all_alive).sent, 3);
        let out = table.deliver(&[replay_to("overlay", blob(3 * MIB))], &all_alive);
        assert_eq!(out.sent, 1);
        let inflight = diag(&table, "overlay")["inflightBytes"]
            .as_u64()
            .expect("字节数");
        assert!(inflight > MAX_UNACKED_BYTES, "在途 {inflight} 已超字节上限");
        assert_eq!(
            table.deliver(&[hot(5)], &all_alive).sent,
            1,
            "重发的字节不计入停写判定"
        );
        assert!(!table.is_stalled("overlay"));
        let one_more = Emit::all(STATE_CHANNEL, Arc::clone(&mib));
        assert_eq!(table.deliver(&[one_more], &all_alive).sent, 0);
        assert!(table.is_stalled("overlay"));
        // 确认前 3 条：剩下的几乎全是重发（3 MiB 出头 > 2 MiB），不到恢复线
        assert_eq!(table.ack("overlay", sub, 3), accepted(false));
        assert_eq!(table.ack("overlay", sub, 4), accepted(true));
        assert_eq!(writes.load(Ordering::SeqCst), 5);
    }

    /// 整份重发作为整体只在开始前看一次预算：不停写时 40 条定向一次写完；条数照计，之后的常规帧停写。
    #[test]
    fn replay_is_judged_once_and_written_whole_but_still_counts_a08() {
        let mut table = FrameChannels::default();
        let (overlay, writes) = sink();
        join(&mut table, "overlay", overlay);
        let replay: Vec<Emit> = (1..=40)
            .map(|n| replay_to("overlay", Arc::from(format!(r#"{{"seq":{n}}}"#))))
            .collect();
        let out = table.deliver(&replay, &all_alive);
        assert_eq!(out.sent, 40);
        assert_eq!(out.routed, vec![true; 40]);
        assert!(!table.is_stalled("overlay"));
        assert_eq!(diag(&table, "overlay")["unacked"], json!(40));
        assert_eq!(table.deliver(&[hot(41)], &all_alive).sent, 0);
        assert!(table.is_stalled("overlay"));
        assert_eq!(writes.load(Ordering::SeqCst), 40);
    }

    /// `stall(label)`（渲染进程未响应）：置停写与 need_resync，重复调用不重复记；停写期间常规广播不写；渲染层恢复
    /// 后的心跳确认（没有新确认）触发整份重发，重发写完恢复投递。没订阅的窗口返回 `false`。
    #[test]
    fn explicit_stall_holds_writes_until_a_heartbeat_ack_triggers_resync_a08() {
        let mut table = FrameChannels::default();
        let (overlay, got) = capture();
        let sub = join(&mut table, "overlay", overlay);
        assert_eq!(flood(&mut table, 2), 2);
        assert!(table.stall("overlay", "渲染进程未响应"));
        assert!(!table.stall("panel-deck", "渲染进程未响应"), "没订阅的窗口");
        assert!(table.is_stalled("overlay"));
        let d = diag(&table, "overlay");
        assert_eq!(d["needResync"], json!(true));
        assert_eq!(d["stalls"], json!(1));
        assert!(table.stall("overlay", "渲染进程未响应"));
        assert_eq!(
            diag(&table, "overlay")["stalls"],
            json!(1),
            "已停写：不重复记"
        );
        assert_eq!(flood(&mut table, 3), 0, "停写期间常规广播不写");
        assert_eq!(table.ack("overlay", sub, 0), accepted(true), "心跳即恢复");

        let mut b = Broadcaster::new();
        let out = table.deliver(
            &b.on_renderer_ready("overlay", &frame(9), &dict()),
            &all_alive,
        );
        assert_eq!(out.sent, 3);
        assert!(!table.is_stalled("overlay"));
        assert_eq!(diag(&table, "overlay")["needResync"], json!(false));
        assert_eq!(flood(&mut table, 1), 1);
        assert_eq!(decoded(&got).len(), 6);
    }

    /* ───── 审阅 A08 复核：整份重发按订阅合并、未确认期间不叠发；确认可带 resync 请求 ───── */

    /// 给 `label` 定向整份重发一次（字典 → 分片 → 热帧，共 3 条），交回投递结论。
    fn ready(
        table: &mut FrameChannels,
        b: &mut Broadcaster,
        label: &str,
        seq: i64,
    ) -> super::ChannelDelivery {
        table.deliver(
            &b.on_renderer_ready(label, &frame(seq), &dict()),
            &all_alive,
        )
    }

    /// 上一份整份重发没确认完时，再来的 `renderer-ready` 不发第二份（算已接手、不回落事件）、只置 pending；停写恢复
    /// 的心跳确认同样等着；确认越过上一份的结束序号后恰好要一份，发完 pending / need_resync 清掉、记下新的结束序号。
    #[test]
    fn unconfirmed_replay_defers_renderer_ready_and_stall_recovery_until_acked_a08r2() {
        let mut table = FrameChannels::default();
        let (overlay, got) = capture();
        let sub = join(&mut table, "overlay", overlay);
        let mut b = Broadcaster::new();
        assert_eq!(ready(&mut table, &mut b, "overlay", 1).sent, 3);
        assert_eq!(diag(&table, "overlay")["replayEnd"], json!(3));

        let out = ready(&mut table, &mut b, "overlay", 2);
        assert_eq!(out.routed, vec![true; 3], "已接手，调用方不再走事件");
        assert_eq!(out.sent, 0, "上一份没确认完：不发第二份");
        assert_eq!(diag(&table, "overlay")["resyncPending"], json!(true));
        assert_eq!(flood(&mut table, 1), 1, "常规广播照写（seq 4）");

        // 停写恢复路径同样遵守：心跳确认没越过上一份的结束序号就不要
        assert!(table.stall("overlay", "渲染进程未响应"));
        assert_eq!(table.ack("overlay", sub, 0), accepted(false), "心跳");
        assert_eq!(table.ack("overlay", sub, 2), accepted(false));
        assert_eq!(table.ack("overlay", sub, 3), accepted(true), "越过结束序号");
        assert_eq!(table.ack("overlay", sub, 3), accepted(false), "不重复要");
        assert_eq!(diag(&table, "overlay")["replayEnd"], Value::Null);

        assert_eq!(ready(&mut table, &mut b, "overlay", 3).sent, 3);
        assert!(!table.is_stalled("overlay"));
        let d = diag(&table, "overlay");
        assert_eq!(d["resyncPending"], json!(false));
        assert_eq!(d["needResync"], json!(false));
        assert_eq!(d["replayEnd"], json!(7));
        assert_eq!(decoded(&got).len(), 7, "两份重发 + 一条常规帧");
        assert_eq!(
            table.ack("overlay", sub, 7),
            accepted(false),
            "没有待发的了"
        );
        assert_eq!(diag(&table, "overlay")["replayEnd"], Value::Null);
    }

    /// 一份整份重发没确认完期间连来 5 次重发请求（`renderer-ready` ×3、resync ×2）只合并成一份：确认越过结束序号时
    /// 要一次，发完之后再确认不再要。
    #[test]
    fn five_replay_requests_during_one_unconfirmed_replay_merge_into_one_a08r2() {
        let mut table = FrameChannels::default();
        let (overlay, writes) = sink();
        let sub = join(&mut table, "overlay", overlay);
        let mut b = Broadcaster::new();
        let t0 = Instant::now();
        assert_eq!(ready(&mut table, &mut b, "overlay", 1).sent, 3);
        for seq in 2..=4 {
            assert_eq!(
                ready(&mut table, &mut b, "overlay", seq).sent,
                0,
                "seq {seq}"
            );
        }
        assert_eq!(table.ack_with("overlay", sub, 1, true, t0), accepted(false));
        assert_eq!(
            table.ack_with("overlay", sub, 2, true, t0 + RESYNC_REQUEST_MIN_INTERVAL),
            accepted(false),
            "隔满 2 s 的 resync 受理了，但上一份没确认完：合并"
        );
        assert_eq!(writes.load(Ordering::SeqCst), 3);
        assert_eq!(diag(&table, "overlay")["resyncPending"], json!(true));

        assert_eq!(table.ack("overlay", sub, 3), accepted(true));
        assert_eq!(table.ack("overlay", sub, 3), accepted(false));
        assert_eq!(ready(&mut table, &mut b, "overlay", 5).sent, 3);
        assert_eq!(
            table.ack("overlay", sub, 6),
            accepted(false),
            "合并成的那一份发完就没有待发的了"
        );
        assert_eq!(writes.load(Ordering::SeqCst), 6);
    }

    /// `ack(resync = true)`：先按常规处理 received，再置 need_resync；不停写、常规广播照写；结论里要一份整份重发，
    /// 重发写完 need_resync 清掉。
    #[test]
    fn ack_with_resync_marks_need_resync_and_yields_one_replay_a08r2() {
        let mut table = FrameChannels::default();
        let (overlay, got) = capture();
        let sub = join(&mut table, "overlay", overlay);
        assert_eq!(flood(&mut table, 2), 2);
        assert_eq!(
            table.ack_with("overlay", sub, 2, true, Instant::now()),
            accepted(true)
        );
        let d = diag(&table, "overlay");
        assert_eq!(d["needResync"], json!(true));
        assert_eq!(d["unacked"], json!(0), "received 照常处理");
        assert!(!table.is_stalled("overlay"), "resync 不停写");
        assert_eq!(table.ack("overlay", sub, 2), accepted(false), "不重复要");
        assert_eq!(flood(&mut table, 1), 1, "常规广播照写");

        let mut b = Broadcaster::new();
        assert_eq!(ready(&mut table, &mut b, "overlay", 4).sent, 3);
        let d = diag(&table, "overlay");
        assert_eq!(d["needResync"], json!(false));
        assert_eq!(d["replayEnd"], json!(6));
        let kinds: Vec<StreamKind> = decoded(&got)[3..].iter().map(|(k, _)| *k).collect();
        assert_eq!(
            kinds,
            vec![StreamKind::I18n, StreamKind::Shard, StreamKind::State]
        );
    }

    /// 同一订阅 2 s 内第二次 resync 请求只记 debug、忽略（不报错、不置 need_resync）；满 2 s 再受理。新订阅从零起步。
    #[test]
    fn second_resync_request_within_two_seconds_is_ignored_a08r2() {
        assert_eq!(RESYNC_REQUEST_MIN_INTERVAL, Duration::from_secs(2));
        let mut table = FrameChannels::default();
        let (overlay, writes) = sink();
        let sub = join(&mut table, "overlay", overlay);
        let mut b = Broadcaster::new();
        let t0 = Instant::now();
        assert_eq!(table.ack_with("overlay", sub, 0, true, t0), accepted(true));
        assert_eq!(ready(&mut table, &mut b, "overlay", 1).sent, 3);
        assert_eq!(
            table.ack("overlay", sub, 3),
            accepted(false),
            "这份确认完，没有待办"
        );

        let soon = t0 + RESYNC_REQUEST_MIN_INTERVAL - Duration::from_millis(1);
        assert_eq!(
            table.ack_with("overlay", sub, 3, true, soon),
            accepted(false)
        );
        assert_eq!(diag(&table, "overlay")["needResync"], json!(false));
        assert_eq!(
            diag(&table, "overlay")["resyncDeferred"],
            json!(true),
            "窗口内的请求推迟、不丢"
        );
        assert_eq!(
            table.ack_with("overlay", sub, 3, true, t0 + RESYNC_REQUEST_MIN_INTERVAL),
            accepted(true)
        );
        assert_eq!(diag(&table, "overlay")["resyncDeferred"], json!(false));
        assert_eq!(writes.load(Ordering::SeqCst), 3);

        let (again, _) = sink();
        let fresh = join(&mut table, "overlay", again);
        assert_eq!(
            table.ack_with("overlay", fresh, 0, true, soon),
            accepted(true),
            "新订阅的限流从零起步"
        );
    }

    /// 审阅 A08 最终复核的反例：界面两次 resync 相隔 2.1 s，第一次 IPC 晚到 0.4 s，宿主收到间隔只有 1.7 s——
    /// 第二次不得丢：推迟到限速窗口开后，由不带 resync 的心跳确认受理并要一份整份重发。
    #[test]
    fn resync_arriving_inside_the_window_is_deferred_not_dropped_a08r3() {
        let mut table = FrameChannels::default();
        let (overlay, _writes) = sink();
        let sub = join(&mut table, "overlay", overlay);
        let mut b = Broadcaster::new();
        let t0 = Instant::now();
        // 第一次请求（界面 t=0 发出，宿主 t0 收到）：受理、整份重发并确认完
        assert_eq!(table.ack_with("overlay", sub, 0, true, t0), accepted(true));
        let sent = u64::try_from(ready(&mut table, &mut b, "overlay", 1).sent).expect("条数");
        assert_eq!(
            table.ack_with("overlay", sub, sent, false, t0),
            accepted(false)
        );
        // 第二次请求（界面 t=2.1 s 发出、第一次晚到 0.4 s → 宿主收到间隔 1.7 s）：推迟
        let second = t0 + Duration::from_millis(1_700);
        assert_eq!(
            table.ack_with("overlay", sub, sent, true, second),
            accepted(false)
        );
        assert_eq!(diag(&table, "overlay")["resyncDeferred"], json!(true));
        // 窗口未开的心跳：仍推迟
        let early = t0 + Duration::from_millis(1_900);
        assert_eq!(
            table.ack_with("overlay", sub, sent, false, early),
            accepted(false)
        );
        assert_eq!(diag(&table, "overlay")["resyncDeferred"], json!(true));
        // 窗口开后的心跳（不带 resync）：受理推迟的请求，要一份整份重发
        let heartbeat = t0 + RESYNC_REQUEST_MIN_INTERVAL + Duration::from_millis(100);
        assert_eq!(
            table.ack_with("overlay", sub, sent, false, heartbeat),
            accepted(true)
        );
        assert_eq!(diag(&table, "overlay")["resyncDeferred"], json!(false));
        assert_eq!(diag(&table, "overlay")["needResync"], json!(true));
    }

    /// 降级的窗口不受理 resync：不置 need_resync / pending、结论里不要重发；定向补发也一条不写。
    #[test]
    fn degraded_window_does_not_accept_resync_a08r2() {
        let mut table = FrameChannels::default();
        table.orphan("main", MAX_ORPHANED_BYTES + 1);
        let (main, got) = capture();
        let sub = join(&mut table, "main", main);
        assert!(table.is_degraded("main"));
        let t0 = Instant::now();
        assert_eq!(table.ack_with("main", sub, 0, true, t0), accepted(false));
        let d = diag(&table, "main");
        assert_eq!(d["needResync"], json!(false));
        assert_eq!(d["resyncPending"], json!(false));
        let mut b = Broadcaster::new();
        let out = ready(&mut table, &mut b, "main", 1);
        assert_eq!(out.routed, vec![true; 3]);
        assert_eq!(out.sent, 0);
        assert_eq!(
            table.ack_with("main", sub, 0, true, t0 + RESYNC_REQUEST_MIN_INTERVAL),
            accepted(false)
        );
        assert!(got.lock().expect("抓包").is_empty());
    }
}
