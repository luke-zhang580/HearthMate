//! 整帧状态入口：宿主三条状态流 → 合帧 → 按窗口的解码类型解出 → 整帧信号（主窗是
//! `AppCtx.state`）。
//!
//! 合帧语义 [`FrameMerger`]（由本模块的原生单测锁定）：
//! - `state` 热帧按 `seq` 单调去旧；热帧不带低频分片（[`SHARD_KEYS`]）与字典，交付前把最近
//!   一份分片合回去；
//! - `state-shard` / `i18n` 推送不带 seq：到达时按「已知最新 seq + 1」记数据年龄并挂起，随后那条
//!   `state` 到了再确认成它的 seq；`get-state` 回包（完整快照）只在自己的 seq 不小于这个年龄时才覆盖
//!   分片 / 字典——会话中迟到的旧回包不得把新分片盖回去；
//! - 交付给订阅者的帧按 seq 去重（`deliveredSeq`）；交付的帧解不出契约（分片还没到时的热帧）时退回闸门
//!   （[`FrameMerger::reject_delivery`]），晚到的快照 / 分片补齐后同一帧照样补交付。
//!
//! **按窗口的键集**：合帧器只拷、只留本窗口解码的顶层键（[`Frame::KEYS`]，主窗是
//! `hm_contract::ipc::MAIN_PROJECTION_KEYS` 的 15 键）——快照 / 热帧里别的键收下就丢、不进 `last`，推送来的分片不在表里的
//! 不存，交付时不再每帧深拷贝主窗不读的 metaStats（宿主上限 1 万张卡，0.3–3 MB）与对局态子树。键表为空（缺省）时与
//! 改造前逐行同义。订阅时另把 [`Frame::AUDIENCE`] 声明给宿主（`subscribe-state-stream` 的 `audience`），宿主经 Channel
//! 就不再写这些键；首帧 `get-state` 带同一声明（`snapshot_args`），回包同样只有这些键与字典。
//! 事件回落仍是全量（全局事件只有一份载荷），由这里的键集兜住。
//!
//! 字典的两处有意取舍（省拷贝）：
//! 1. **字典不进 `AppState.i18n`**：交付的帧里 `i18n` 恒为空表，字典另走 [`crate::i18n::Tr`]（只在字典
//!    真变了时换一次），免得每帧深拷贝几千条键值。页面取词一律用 `Tr`（主窗投影 [`MainState`] 里没有 `i18n`）。
//! 2. 字典恒取最新一份：「旧快照自带字典」时那一帧也不用快照里的旧字典，直接用新的。
//!
//! **解码类型按窗口分**（[`Frame`]；每个包只链入自己那份解码代码，包体积由 `cargo xtask ui-size` 查）：合帧器只碰 `serde_json::Value`，与解码类型无关；解码 /
//! 交付 / 接线（[`start_frames`]）对 [`Frame`] 泛型，每个 bin 只单态化自己那一份。主窗包解成
//! [`MainState`]——`AppState` 的主窗投影（只含主窗读的顶层字段，顶层键名与线上口径同 `AppState`；子树可以是只含
//! 主窗读到字段的精简结构，见 `app/frame.rs`），悬浮层专属与对局态子树不进主窗包的解码代码；悬浮层包
//! 定义自己的投影并实现 [`Frame`]（含自己的 [`Frame::KEYS`]）即可复用同一套合帧与接线。
//!
//! 帧来源经 [`crate::bridge::subscribe_frames`]（每窗 Channel，替身 / 订阅失败时回落事件；
//! 两条路给出同样的消息，合帧器不区分；两条都挂不上时挂「未处理的错误」横幅）。
//! 无宿主（普通浏览器预览 / 截图）时，测量包（feature `replay`）读内置样例：`locales/<lang>.json` +
//! `samples/appstate.sample.json`（即 `crates/hm-core/tests/fixtures/appstate.sample.json`，契约往返测试用的那份完整快照）；
//! 出货包装配时不带这两样，无宿主按初始化失败挂 `fatal.init` 横幅。

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use hm_contract::ipc::commands;
use leptos::prelude::*;
use serde_json::{Map, Value};

use crate::app::MainState;
use crate::bridge::{self, FrameMsg};
use crate::i18n::{I18n, Tr};

/// 一个窗口的整帧解码类型：合好的整帧（`&Value`）经手写 `tree_de` 解码后进 [`FrameSignal`]。主窗是 [`MainState`]。
pub trait Frame: Sized + Send + Sync + 'static {
    /// 本窗口解码的顶层键（`AppState` 线上名）：合帧器只拷 / 只留这些（[`FrameMerger::with_keys`]）。缺省 `&[]` = 全部键
    /// （与改造前相同）。要解的键漏在表外，必填字段会整帧解不出、可选字段恒为 `None`——各窗口用样例快照的守卫用例核对。
    const KEYS: &'static [&'static str] = &[];

    /// 订阅状态流时向宿主声明的受众（`subscribe-state-stream` 的 `audience`，取值见 `hm_contract::ipc`）：宿主据此只写
    /// 本窗口收的键。缺省 `None` = 不声明（宿主按窗口 label 定受众，与改造前相同）。
    const AUDIENCE: Option<&'static str> = None;

    /// 帧里的界面语言（`AppState.lang`）：交付时据此切 [`Tr`]。
    fn lang(&self) -> &str;

    /// 解码成功后把这一帧的原始 JSON 交过来（随后即丢弃，可以按值拿走子树、不必拷贝）：要保留某个子树原始形状的
    /// 窗口在这里取（主窗留 `settings`，见 `app/frame.rs`）。缺省什么也不做。
    fn keep_raw(&mut self, _frame: Value) {}

    /// 合好的整帧 → 本窗口类型（[`decode_frame`] 调它）。各窗口覆写成在帧树上按字段手写解，与 derive 同成败、同值。
    fn decode(frame: &Value) -> Result<Self, serde_json::Error>;
}

/// 某个窗口的整帧信号：首帧到达前为 `None`。
pub type FrameSignal<F> = RwSignal<Option<Arc<F>>>;

/// 主窗整帧信号（`AppCtx.state`）。
pub type StateSignal = FrameSignal<MainState>;

/// 低频分片键表，与 `hm_contract::types::STATE_SHARD_KEYS` 一一对应。
pub const SHARD_KEYS: [&str; 7] = [
    "settings",
    "metaStats",
    "metaStatsSources",
    "metaStatsSample",
    "cloud",
    "bgPool",
    "skin",
];

fn seq_of(v: &Value) -> i64 {
    v.get("seq")
        .and_then(|s| s.as_i64().or_else(|| s.as_f64().map(|f| f as i64)))
        .unwrap_or(0)
}

/// 字典 JSON → 键值表（非字符串值丢弃）。
fn dict_of(map: &Map<String, Value>) -> HashMap<String, String> {
    map.iter()
        .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_owned())))
        .collect()
}

/// 一次合帧的产出：要交付的整帧（已合回分片、`i18n` 为空表）与变了的字典。
#[derive(Debug, Default, PartialEq)]
pub struct Delivery {
    pub frame: Option<Value>,
    pub dict: Option<HashMap<String, String>>,
}

/// 三条状态流的合帧器（纯逻辑，原生可测）。
#[derive(Debug)]
pub struct FrameMerger {
    /// 本窗口解码的顶层键（[`Frame::KEYS`]）：空 = 全部键
    keys: &'static [&'static str],
    /// 已知最新的宿主快照（`lastPushed`，按 seq 单调；存时已摘掉 `i18n`、只留 [`Self::keys`] 里的键）
    last: Option<Map<String, Value>>,
    /// `seqOf(lastPushed)`（未收到任何帧时为 0）
    last_seq: i64,
    /// 最近一份字典（`lastI18n`）及其数据年龄
    dict: Option<Map<String, Value>>,
    dict_seq: i64,
    pending_dict: bool,
    /// 字典自上次交付后是否换过
    dict_dirty: bool,
    shards: Map<String, Value>,
    shard_seq: HashMap<&'static str, i64>,
    pending_shards: Vec<&'static str>,
    /// 已交付的最大 seq（`deliveredSeq`，初值 −1）
    delivered_seq: i64,
    /// 最近一次交付之前的 `delivered_seq`（那一帧解不出契约时退回到它）
    prev_delivered_seq: i64,
}

impl Default for FrameMerger {
    fn default() -> Self {
        Self {
            keys: &[],
            last: None,
            last_seq: 0,
            dict: None,
            dict_seq: 0,
            pending_dict: false,
            dict_dirty: false,
            shards: Map::new(),
            shard_seq: HashMap::new(),
            pending_shards: Vec::new(),
            delivered_seq: -1,
            prev_delivered_seq: -1,
        }
    }
}

impl FrameMerger {
    /// 只拷 / 只留 `keys` 里顶层键的合帧器（[`Frame::KEYS`]；空表 = 全部键，同 [`Default`]）。
    pub fn with_keys(keys: &'static [&'static str]) -> Self {
        Self {
            keys,
            ..Self::default()
        }
    }

    /// 本窗口解不解顶层键 `key`。
    fn wants(&self, key: &str) -> bool {
        self.keys.is_empty() || self.keys.contains(&key)
    }

    fn next_seq(&self) -> i64 {
        self.last_seq + 1
    }

    /// 一条流消息（`subscribe_frames` 的回调直接转进来）。
    pub fn feed(&mut self, msg: FrameMsg) -> Delivery {
        match msg {
            FrameMsg::I18n(payload) => {
                self.on_i18n(payload);
                Delivery::default()
            }
            FrameMsg::Shard(payload) => {
                self.on_shard(payload);
                Delivery::default()
            }
            FrameMsg::State(payload) => self.on_state(payload),
        }
    }

    /// `i18n` 推送：照收，年龄记下界并挂起。
    pub fn on_i18n(&mut self, payload: Value) {
        if let Value::Object(map) = payload {
            self.adopt_dict(map);
            self.dict_seq = self.next_seq();
            self.pending_dict = true;
        }
    }

    /// 收下一份字典；与缓存逐键相同时不置脏（整帧补发 / 快照每次都自带同一份字典时，此前每帧都
    /// 换一次 `Tr`，订阅字典的视图闭包——竞技场轮次列表、壳的 `<html lang>` 与标题——每帧整段重跑）。
    fn adopt_dict(&mut self, dict: Map<String, Value>) {
        if self.dict.as_ref() != Some(&dict) {
            self.dict = Some(dict);
            self.dict_dirty = true;
        }
    }

    /// `state-shard` 推送：总是最新的，照收，年龄记下界并挂起。本窗口不解的分片不存；
    /// 载荷按值拿走、不再拷贝。
    pub fn on_shard(&mut self, payload: Value) {
        let Value::Object(mut map) = payload else {
            return;
        };
        let next = self.next_seq();
        for key in SHARD_KEYS {
            if !self.wants(key) {
                continue;
            }
            if let Some(v) = map.remove(key) {
                self.shards.insert(key.to_owned(), v);
                self.shard_seq.insert(key, next);
                if !self.pending_shards.contains(&key) {
                    self.pending_shards.push(key);
                }
            }
        }
    }

    /// `state` 推送：确认挂起的年龄 → 收进快照 → 交付。
    pub fn on_state(&mut self, payload: Value) -> Delivery {
        self.confirm_pending(seq_of(&payload));
        self.keep_newest(payload);
        self.deliver()
    }

    /// `get-state` 回包（完整快照）：收进快照 → 交付。
    pub fn on_snapshot(&mut self, payload: Value) -> Delivery {
        self.keep_newest(payload);
        self.deliver()
    }

    /// 刚交付的那一帧解不出契约（首帧前只到了热帧、分片还没到）：退回去重闸门，等快照 / 分片补齐后同一帧再交付
    /// （此前 seq 已推进，晚到的 `get-state` 快照 seq 更小，分片收下了却不再交付，要等下一条热帧
    /// 或 renderer-ready 的整份补发才上屏）。
    pub fn reject_delivery(&mut self) {
        self.delivered_seq = self.prev_delivered_seq;
    }

    fn confirm_pending(&mut self, seq: i64) {
        for key in self.pending_shards.drain(..) {
            let entry = self.shard_seq.entry(key).or_insert(0);
            *entry = (*entry).max(seq);
        }
        if self.pending_dict {
            self.dict_seq = self.dict_seq.max(seq);
            self.pending_dict = false;
        }
    }

    /// 快照自带的字典 / 分片只收不比缓存旧的；seq 不小于已知最新才替换快照。本窗口不解的键（分片
    /// 与其余顶层键）收下就丢。
    fn keep_newest(&mut self, payload: Value) {
        let seq = seq_of(&payload);
        let Value::Object(mut map) = payload else {
            return;
        };
        if let Some(Value::Object(dict)) = map.remove("i18n") {
            if seq >= self.dict_seq {
                self.adopt_dict(dict);
                self.dict_seq = seq;
            }
        }
        if !self.keys.is_empty() {
            map.retain(|key, _| self.wants(key));
        }
        for key in SHARD_KEYS {
            let Some(v) = map.get(key) else {
                continue;
            };
            if seq < self.shard_seq.get(key).copied().unwrap_or(0) {
                continue;
            }
            self.shards.insert(key.to_owned(), v.clone());
            self.shard_seq.insert(key, seq);
        }
        if seq >= self.last_seq {
            self.last = Some(map);
            self.last_seq = seq;
        }
    }

    /// 快照里缺的分片合回去；`i18n` 置空表（字典另走 `Tr`，见模块头）。只拷本窗口解的键：`last` 与分片
    /// 缓存里只存着这些，`i18n` 也只在键表要它时才放。
    fn compose(&self, last: &Map<String, Value>) -> Value {
        let mut out = last.clone();
        if self.wants("i18n") {
            out.insert("i18n".to_owned(), Value::Object(Map::new()));
        }
        for key in SHARD_KEYS {
            if out.contains_key(key) {
                continue;
            }
            if let Some(v) = self.shards.get(key) {
                out.insert(key.to_owned(), v.clone());
            }
        }
        Value::Object(out)
    }

    fn deliver(&mut self) -> Delivery {
        let frame = match &self.last {
            Some(last) if self.last_seq > self.delivered_seq => {
                let frame = self.compose(last);
                self.prev_delivered_seq = self.delivered_seq;
                self.delivered_seq = self.last_seq;
                Some(frame)
            }
            _ => None,
        };
        let dict = if self.dict_dirty {
            self.dict_dirty = false;
            self.dict.as_ref().map(dict_of)
        } else {
            None
        };
        Delivery { frame, dict }
    }
}

/// 合好的整帧 → 本窗口的解码类型（[`Frame::decode`]；在 `&Value` 上就地解，不再拷一份；帧里本窗口不读的键按未知字段跳过）。后端是只认
/// 对象形态结构体的 [`crate::value_de::ObjDe`]（与 `serde_json` 的 `&Value` 后端同口径，只少了「数组按位置读成结构体」
/// 那一路的代码）；回包解码（`bridge`）用同一个后端，契约类型在 wasm 里只编一份。
pub fn decode_frame<F: Frame>(frame: &Value) -> Result<F, serde_json::Error> {
    F::decode(frame)
}

/// 把一次合帧交付写进信号：先换字典 / 语言，再换整帧。交付的帧解不出契约时返回解码错误（调用方据此
/// [`FrameMerger::reject_delivery`]）。
fn apply_delivery<F: Frame>(
    state: FrameSignal<F>,
    tr: Tr,
    delivery: Delivery,
) -> Option<serde_json::Error> {
    let Delivery { frame, dict } = delivery;
    let Some(frame) = frame else {
        if let Some(dict) = dict {
            tr.set_dict(dict);
        }
        return None;
    };
    match decode_frame::<F>(&frame) {
        Ok(mut app) => {
            app.keep_raw(frame);
            match dict {
                Some(dict) => tr.set(I18n::new(app.lang().to_owned(), dict)),
                None => tr.set_lang(app.lang()),
            }
            state.set(Some(Arc::new(app)));
            None
        }
        Err(err) => {
            // 首帧之前只收到热帧（分片还没到）时会走这里：等 get-state 的完整快照
            dev_warn!("[hm-ui] 宿主帧不符合契约（等下一帧）：{err}");
            if let Some(dict) = dict {
                tr.set_dict(dict);
            }
            Some(err)
        }
    }
}

/// 交付一次合帧；帧解不出契约就退回合帧器的去重闸门（借用在交付前已放开：写信号不会同步重入合帧器），并把解码错误
/// 交回调用方。
fn deliver_to<F: Frame>(
    merger: &RefCell<FrameMerger>,
    state: FrameSignal<F>,
    tr: Tr,
    delivery: Delivery,
) -> Option<serde_json::Error> {
    let rejected = apply_delivery(state, tr, delivery);
    if rejected.is_some() {
        merger.borrow_mut().reject_delivery();
    }
    rejected
}

/// `get-state` 的具名参数：声明了受众（[`Frame::AUDIENCE`]）的窗口带上 `audience`，宿主按同一张
/// 键表只回本窗口收的顶层键与字典；不声明时不带参数（`null`），回包与改造前相同。
fn snapshot_args(audience: Option<&str>) -> Value {
    audience.map_or(Value::Null, |audience| {
        let mut args = Map::new();
        args.insert("audience".to_owned(), Value::String(audience.to_owned()));
        Value::Object(args)
    })
}

/// 接宿主：订阅三条流（每窗 Channel，失败回落事件）→ `get-state` 首帧 →
/// `renderer-ready`（等订阅生效后再发：宿主据此把整份快照补发进这条订阅，防订阅窗口期漏帧）。
/// 订阅与 `get-state` 都带本窗口的 [`Frame::AUDIENCE`]（[`snapshot_args`]）。
/// `get-state` 失败即初始化失败，交给 `on_init_error`
/// 落致命横幅；`get-state` 的完整快照合帧后仍解不进本窗口的解码类型（契约漂移，不是「分片还没到」）同样交给它
/// （横幅 + `renderer-log`；此前只进控制台、整窗停在空壳）。热帧解码失败维持只 warn、等下一帧。
/// 订阅失败（Channel 与事件回落都没挂上）时不发 `renderer-ready`，改挂「未处理的
/// 错误」横幅（[`stream_failure_detail`]；此前只进控制台，窗口停在首帧快照上、用户无从知道）。
fn start_host<F: Frame>(
    state: FrameSignal<F>,
    tr: Tr,
    on_fatal: fn(crate::fatal::FatalKind, &str),
) {
    let merger = Rc::new(RefCell::new(FrameMerger::with_keys(F::KEYS)));
    leptos::task::spawn_local(async move {
        let feed = {
            let merger = Rc::clone(&merger);
            move |msg: FrameMsg| {
                let delivery = merger.borrow_mut().feed(msg);
                // 热帧解不出（首帧前分片还没到）：已退回闸门，等快照 / 分片补齐
                let _rejected = deliver_to(&merger, state, tr, delivery);
            }
        };
        let subscribed = match bridge::subscribe_frames(F::AUDIENCE, feed).await {
            Ok(transport) => {
                dev_log!("[hm-ui] 状态流经 {transport:?} 订阅");
                Ok(())
            }
            Err(err) => {
                dev_warn!("[hm-ui] 订阅状态流失败：{err}");
                Err(stream_failure_detail(&err))
            }
        };
        let (cmd, args) = snapshot_request::<F>();
        let (snapshot_ok, init_error) =
            land_snapshot(&merger, state, tr, bridge::call(cmd, args).await);
        if let Some(message) = init_error {
            crate::fatal::remember_dict(tr.now());
            on_fatal(crate::fatal::FatalKind::Init, &message);
        }
        match ready_step(subscribed, snapshot_ok) {
            ReadyStep::Ready => bridge::fire(commands::RENDERER_READY),
            // 字典此时已随快照到了
            ReadyStep::Banner(detail) => {
                crate::fatal::remember_dict(tr.now());
                on_fatal(crate::fatal::FatalKind::Unhandled, &detail);
            }
            ReadyStep::Quiet => {}
        }
    });
}

/// 首帧请求：`get-state` 带本窗口的受众（[`snapshot_args`]`(F::AUDIENCE)`）。
fn snapshot_request<F: Frame>() -> (&'static str, Value) {
    ("get-state", snapshot_args(F::AUDIENCE))
}

/// 首帧 `get-state` 回包落地，返回（`get-state` 成了没有, 要交给 `on_init_error` 的文案）。完整快照合帧后仍解不进本窗口的
/// 解码类型（契约漂移）按 `Decode` 交出、`get-state` 仍算成了；`get-state` 本身失败原文交出、不算成。
fn land_snapshot<F: Frame>(
    merger: &RefCell<FrameMerger>,
    state: FrameSignal<F>,
    tr: Tr,
    reply: Result<Value, bridge::BridgeError>,
) -> (bool, Option<String>) {
    match reply {
        Ok(snapshot) => {
            let delivery = merger.borrow_mut().on_snapshot(snapshot);
            let rejected = deliver_to(merger, state, tr, delivery);
            (
                true,
                rejected.map(|err| bridge::BridgeError::Decode(err.to_string()).to_string()),
            )
        }
        Err(err) => {
            dev_warn!("[hm-ui] get-state 失败：{err}");
            (false, Some(err.to_string()))
        }
    }
}

/// 订阅与首帧之后的收尾（[`ready_step`]）。
#[derive(Debug, PartialEq, Eq)]
enum ReadyStep {
    /// 订阅成了：发 `renderer-ready`（宿主据此把整份快照补发进这条订阅）
    Ready,
    /// 订阅没成、`get-state` 成了：挂「未处理的错误」致命横幅（主窗通栏 / 悬浮层左上一行，同时落 renderer-log）；
    /// 原文是拒绝值（[`stream_failure_detail`]）
    Banner(String),
    /// 订阅没成、`get-state` 也失败：只留初始化失败那条横幅
    Quiet,
}

/// 订阅结局 + `get-state` 成败 → 收尾动作（[`ReadyStep`]）。
fn ready_step(subscribed: Result<(), String>, snapshot_ok: bool) -> ReadyStep {
    match subscribed {
        Ok(()) => ReadyStep::Ready,
        Err(detail) if snapshot_ok => ReadyStep::Banner(detail),
        Err(_) => ReadyStep::Quiet,
    }
}

/// 状态流订阅失败时横幅里的原文：宿主拒绝的就是拒绝值本身（不带「host rejected」前缀），
/// 其余（没有宿主桥等）照 [`bridge::BridgeError`] 的说明。
fn stream_failure_detail(err: &bridge::BridgeError) -> String {
    match err {
        bridge::BridgeError::Rejected(text) => text.clone(),
        other => other.to_string(),
    }
}

/// 无宿主：先读字典再读样例快照（字典先到，首帧不闪键名）；样例以 URL 的 `lang` 为准。
#[cfg(feature = "replay")]
fn start_sample<F: Frame>(state: FrameSignal<F>, tr: Tr, lang: String) {
    leptos::task::spawn_local(async move {
        let dict = match bridge::fetch_text_async(&format!("./locales/{lang}.json")).await {
            Ok(text) => serde_json::from_str::<Map<String, Value>>(&text).unwrap_or_else(|err| {
                dev_warn!("[hm-ui] 字典解析失败：{err}");
                Map::new()
            }),
            Err(err) => {
                dev_warn!("[hm-ui] 读取字典失败：{err:?}");
                Map::new()
            }
        };
        let text = match bridge::fetch_text_async("./samples/appstate.sample.json").await {
            Ok(text) => text,
            Err(err) => {
                dev_warn!("[hm-ui] 读取样例快照失败：{err:?}");
                return;
            }
        };
        let mut snapshot = match serde_json::from_str::<Value>(&text) {
            Ok(Value::Object(map)) => map,
            Ok(_) | Err(_) => {
                dev_warn!("[hm-ui] 样例快照不是 JSON 对象");
                return;
            }
        };
        snapshot.insert("i18n".to_owned(), Value::Object(dict));
        snapshot.insert("lang".to_owned(), Value::String(lang));
        let delivery = FrameMerger::with_keys(F::KEYS).on_snapshot(Value::Object(snapshot));
        // 样例快照是完整的；解不出就只剩控制台那条 warn（没有后续帧可等）
        let _rejected = apply_delivery(state, tr, delivery);
    });
}

/// 启动帧来源（测量包）：有宿主桥走 invoke / listen，否则读内置样例（`sample_lang` 为 URL 的 `lang`）。
#[cfg(feature = "replay")]
pub fn start_frames<F: Frame>(
    state: FrameSignal<F>,
    tr: Tr,
    has_host: bool,
    sample_lang: &str,
    on_fatal: fn(crate::fatal::FatalKind, &str),
) {
    if has_host {
        start_host(state, tr, on_fatal);
    } else {
        start_sample(state, tr, sample_lang.to_owned());
    }
}

/// 启动帧来源（出货包）：一律走宿主桥。没有宿主时订阅与 `get-state` 都以 [`bridge::BridgeError::NoHost`] 失败，
/// `get-state` 那一下按初始化失败交给 `on_fatal`（`fatal.init` 横幅）。
#[cfg(not(feature = "replay"))]
pub fn start_frames<F: Frame>(
    state: FrameSignal<F>,
    tr: Tr,
    _has_host: bool,
    _sample_lang: &str,
    on_fatal: fn(crate::fatal::FatalKind, &str),
) {
    start_host(state, tr, on_fatal);
}

/// 订阅一个派生值，并保证它求过值（hm-ui `.track()` 审计，与 10-09 `settled_memo` 同因）。`Memo::track()` 只登记
/// 订阅、不先求值：从没被读过值的 Memo 还没订阅它自己的上游，上游变了它不会通知，只 `track()` 它的 Effect 也就永远
/// 不因它重跑。读一次值（`with`）既求值、也照常登记订阅。只被订阅、别处不读（或只在条件分支里读）值的 Memo /
/// 派生 `Signal` 一律走这里；`RwSignal` / `ArcRwSignal` 这类源信号没有这个问题，照用 `track()`。
pub(crate) trait TrackValue {
    fn track_value_once(&self);
}

impl<T: Send + Sync + 'static> TrackValue for AnyMemo<T> {
    #[inline]
    fn track_value_once(&self) {
        any_track_value(self.inner);
    }
}

impl<T: Send + Sync + 'static> TrackValue for Memo<T> {
    #[inline]
    fn track_value_once(&self) {
        self.with(|_| ());
    }
}

impl<T: Send + Sync + 'static> TrackValue for Signal<T> {
    #[inline]
    fn track_value_once(&self) {
        self.with(|_| ());
    }
}

impl<T: Send + Sync + 'static> TrackValue for RwSignal<T> {
    #[inline]
    fn track_value_once(&self) {
        self.with(|_| ());
    }
}

pub(crate) fn track_value(source: &impl TrackValue) {
    source.track_value_once();
}

/// 跟帧 Effect 的早退：本轮输入键与上一轮（Effect 的 `prev`）相同就不做副作用、原样交回键；首跑与键变了
/// 才做。`seq` 照旧订阅（触发源不删），只换 `seq` 的同内容帧在这里零 DOM 操作。
pub(crate) fn on_key_change<K: PartialEq>(prev: Option<K>, key: K, act: impl FnOnce()) -> K {
    if prev.as_ref() != Some(&key) {
        act();
    }
    key
}

#[inline(never)]
fn fx_unit(mut f: Box<dyn FnMut()>) -> Effect<leptos::prelude::LocalStorage> {
    Effect::new(move |_| f())
}

/// 类型擦除的 `Effect`：把上轮状态 `Option<T>` 保存在外层闭包中，所有 `Effect` 统一收敛到唯一一份 `Effect<()>` 状态机。
pub(crate) fn fx<T: 'static>(
    mut f: impl FnMut(Option<T>) -> T + 'static,
) -> Effect<leptos::prelude::LocalStorage> {
    let mut prev: Option<T> = None;
    fx_unit(Box::new(move || {
        prev = Some(f(prev.take()));
    }))
}

type AnyVal = Box<dyn std::any::Any + Send + Sync>;
type AnyMemoFn = Box<dyn Fn(Option<AnyVal>) -> (AnyVal, bool) + Send + Sync>;

#[inline(never)]
fn any_memo_boxed(f: AnyMemoFn) -> Memo<AnyVal> {
    Memo::new_owning(f)
}

#[inline(never)]
fn any_with(m: Memo<AnyVal>, f: &mut dyn FnMut(&dyn std::any::Any)) {
    m.with(|val| f(val.as_ref()));
}

#[inline(never)]
fn any_with_untracked(m: Memo<AnyVal>, f: &mut dyn FnMut(&dyn std::any::Any)) {
    m.with_untracked(|val| f(val.as_ref()));
}

#[inline(never)]
fn any_try_with_untracked(m: Memo<AnyVal>, f: &mut dyn FnMut(&dyn std::any::Any)) -> bool {
    m.try_with_untracked(|val| f(val.as_ref())).is_some()
}

#[inline(never)]
fn any_track(m: Memo<AnyVal>) {
    m.track();
}

#[inline(never)]
fn any_track_value(m: Memo<AnyVal>) {
    m.with(|_| ());
}

/// 类型擦除的 `Memo` 包装：所有值类型 `T` 共用唯一一份 `Memo<Box<dyn Any + Send + Sync>>` 单态化，
/// 避免 100+ 种 `ArcMemo<T>` / `ReadGuard<T>` / `WriteGuard<T>` / `drop_glue` 在 WASM 中重复展开。
pub(crate) struct AnyMemo<T: 'static> {
    inner: Memo<AnyVal>,
    _marker: std::marker::PhantomData<fn() -> T>,
}

impl<T: 'static> Clone for AnyMemo<T> {
    #[inline]
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: 'static> Copy for AnyMemo<T> {}

impl<T: 'static> AnyMemo<T> {
    #[inline]
    pub(crate) fn with<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        let mut f = Some(f);
        let mut out: Option<R> = None;
        any_with(self.inner, &mut |val| {
            if let (Some(typed), Some(f)) = (val.downcast_ref::<T>(), f.take()) {
                out = Some(f(typed));
            }
        });
        out.unwrap_or_else(|| unreachable!())
    }

    #[inline]
    pub(crate) fn with_untracked<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        let mut f = Some(f);
        let mut out: Option<R> = None;
        any_with_untracked(self.inner, &mut |val| {
            if let (Some(typed), Some(f)) = (val.downcast_ref::<T>(), f.take()) {
                out = Some(f(typed));
            }
        });
        out.unwrap_or_else(|| unreachable!())
    }

    #[inline]
    pub(crate) fn try_with_untracked<R>(&self, f: impl FnOnce(&T) -> R) -> Option<R> {
        let mut f = Some(f);
        let mut out: Option<R> = None;
        if any_try_with_untracked(self.inner, &mut |val| {
            if let (Some(typed), Some(f)) = (val.downcast_ref::<T>(), f.take()) {
                out = Some(f(typed));
            }
        }) {
            out
        } else {
            None
        }
    }

    #[inline]
    pub(crate) fn get(&self) -> T
    where
        T: Clone,
    {
        self.with(Clone::clone)
    }

    #[inline]
    pub(crate) fn get_untracked(&self) -> T
    where
        T: Clone,
    {
        self.with_untracked(Clone::clone)
    }

    #[inline]
    pub(crate) fn try_get_untracked(&self) -> Option<T>
    where
        T: Clone,
    {
        self.try_with_untracked(Clone::clone)
    }

    #[inline]
    pub(crate) fn track(&self) {
        any_track(self.inner);
    }
}

impl<T: Clone + Send + Sync + 'static> From<AnyMemo<T>> for Signal<T> {
    #[inline]
    fn from(m: AnyMemo<T>) -> Self {
        Signal::derive(move || m.get())
    }
}

/// 类型擦除的 `Memo`：统一落到唯一一份 `AnyVal` `ArcMemo` 单态化。
pub(crate) fn memo<T: PartialEq + Send + Sync + 'static>(
    f: impl Fn(Option<&T>) -> T + Send + Sync + 'static,
) -> AnyMemo<T> {
    AnyMemo {
        inner: any_memo_boxed(Box::new(move |prev: Option<AnyVal>| {
            let prev_ref = prev.as_ref().and_then(|b| b.downcast_ref::<T>());
            let next = f(prev_ref);
            if prev_ref == Some(&next) {
                if let Some(old) = prev {
                    return (old, false);
                }
            }
            (Box::new(next) as AnyVal, true)
        })),
        _marker: std::marker::PhantomData,
    }
}

/// 类型擦除的 `Memo::new_owning`：统一落到唯一一份 `AnyVal` `ArcMemo` 单态化。
pub(crate) fn memo_owning<T: Send + Sync + 'static>(
    f: impl Fn(Option<T>) -> (T, bool) + Send + Sync + 'static,
) -> AnyMemo<T> {
    AnyMemo {
        inner: any_memo_boxed(Box::new(move |prev: Option<AnyVal>| {
            let prev_t = prev.and_then(|b| b.downcast::<T>().ok()).map(|b| *b);
            let (next, changed) = f(prev_t);
            (Box::new(next) as AnyVal, changed)
        })),
        _marker: std::marker::PhantomData,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const SAMPLE: &str = include_str!("../../hm-core/tests/fixtures/appstate.sample.json");

    fn sample() -> Value {
        serde_json::from_str(SAMPLE).expect("样例快照是合法 JSON")
    }

    /// 热帧 = 完整快照去掉分片与字典
    fn hot(mut v: Value, seq: i64) -> Value {
        let map = v.as_object_mut().expect("对象");
        map.remove("i18n");
        for key in SHARD_KEYS {
            map.remove(key);
        }
        map.insert("seq".into(), json!(seq));
        v
    }

    /// 主窗投影（测试里用它当解码类型）
    fn decode(frame: &Value) -> Result<MainState, serde_json::Error> {
        decode_frame::<MainState>(frame)
    }

    #[test]
    fn sample_snapshot_decodes_into_contract() {
        let mut m = FrameMerger::default();
        let d = m.on_snapshot(sample());
        let frame = d.frame.expect("首帧交付");
        let app = decode(&frame).expect("契约反序列化");
        assert_eq!(app.seq, 17);
        assert_eq!(frame["i18n"], json!({}), "字典不进交付的帧，另走 Tr");
        let dict = d.dict.expect("首帧带字典");
        assert_eq!(dict.get("status.title").map(String::as_str), Some("状态"));
    }

    #[test]
    fn hot_frame_gets_shards_merged_back_and_decodes() {
        let mut m = FrameMerger::default();
        let _ = m.on_snapshot(sample());
        let d = m.on_state(hot(sample(), 18));
        let frame = d.frame.expect("新帧交付");
        assert!(frame.get("settings").is_some(), "分片合回");
        assert!(d.dict.is_none(), "字典没变就不重发");
        let app = decode(&frame).expect("合帧后契约完整");
        assert_eq!(app.seq, 18);
    }

    #[test]
    fn hot_frame_before_any_shard_cannot_decode() {
        let mut m = FrameMerger::default();
        let d = m.on_state(hot(sample(), 5));
        let frame = d.frame.expect("照样交付");
        assert!(decode(&frame).is_err(), "缺 settings 等必填分片");
    }

    /// 首帧前热帧（seq 18）先到、解不出契约 → 退回闸门；晚到的 get-state 快照（seq 17）带来分片后，
    /// 同一帧合回分片补交付，之后不再重复交付。
    #[test]
    fn rejected_hot_frame_is_redelivered_once_late_snapshot_brings_shards() {
        let mut m = FrameMerger::default();
        let d = m.on_state(hot(sample(), 18));
        assert!(decode(&d.frame.expect("照样交付")).is_err());
        m.reject_delivery();
        let d = m.on_snapshot(sample());
        let app = decode(&d.frame.expect("补交付")).expect("合回分片后契约完整");
        assert_eq!(app.seq, 18, "交付的是较新的热帧，不是旧快照");
        assert!(
            m.on_snapshot(sample()).frame.is_none(),
            "同一帧不再重复交付"
        );
    }

    /// `get-state` 的完整快照合帧后仍解不进本窗口的类型（契约漂移，
    /// 不是「分片还没到」）——`deliver_to` 把解码错误交回、帧不上屏、退回合帧闸门（之后契约完整的同 seq 快照照常交付）；
    /// `start_host` 的快照分支据此经 `on_init_error` 挂 `fatal.init` 横幅并落 `renderer-log`（热帧分支仍只 warn）。
    #[test]
    fn drifted_snapshot_reports_decode_error_and_rearms_the_gate() {
        let merger = RefCell::new(FrameMerger::default());
        let state: FrameSignal<MainState> = RwSignal::new(None);
        let tr = Tr::default();
        let mut drifted = sample();
        drifted["hs"] = json!("not an HsVM");
        let delivery = merger.borrow_mut().on_snapshot(drifted);
        assert!(
            deliver_to(&merger, state, tr, delivery).is_some(),
            "契约漂移：交回解码错误"
        );
        assert!(state.get_untracked().is_none(), "解不出的帧不上屏");
        let delivery = merger.borrow_mut().on_snapshot(sample());
        assert!(deliver_to(&merger, state, tr, delivery).is_none());
        assert_eq!(
            state.get_untracked().map(|s| s.seq),
            Some(17),
            "闸门已退回：同 seq 的完整快照照常交付"
        );

        // 首帧快照分支（`start_host` 经 `land_snapshot` 落地）：解不进契约 → 文案交给 on_init_error（fatal.init 横幅 +
        // renderer-log）、get-state 仍算成了、闸门退回；契约完整的同 seq 快照照常交付、不交文案；get-state 本身失败原文交出
        let merger = RefCell::new(FrameMerger::default());
        let mut drifted = sample();
        drifted["hs"] = json!("not an HsVM");
        let (ok, init_error) = land_snapshot(&merger, state, tr, Ok(drifted));
        assert!(ok && init_error.is_some(), "契约漂移：交 on_init_error");
        assert_eq!(
            land_snapshot(&merger, state, tr, Ok(sample())),
            (true, None)
        );
        assert_eq!(state.get_untracked().map(|s| s.seq), Some(17));
        assert_eq!(
            land_snapshot(&merger, state, tr, Err(bridge::BridgeError::NoHost)),
            (false, Some(bridge::BridgeError::NoHost.to_string())),
            "get-state 失败：初始化失败、不算成"
        );
    }

    #[test]
    fn stale_and_duplicate_frames_are_dropped() {
        let mut m = FrameMerger::default();
        let _ = m.on_snapshot(sample());
        assert!(m.on_state(hot(sample(), 20)).frame.is_some());
        assert!(m.on_state(hot(sample(), 19)).frame.is_none(), "乱序旧帧");
        assert!(m.on_state(hot(sample(), 20)).frame.is_none(), "重复帧");
        assert!(
            m.on_snapshot(sample()).frame.is_none(),
            "迟到的 get-state（seq 17）"
        );
    }

    #[test]
    fn pushed_shard_is_confirmed_by_next_state_and_survives_late_snapshot() {
        let mut m = FrameMerger::default();
        let _ = m.on_snapshot(sample()); // seq 17
        m.on_shard(json!({ "metaStatsSample": true, "unrelated": 1 }));
        let d = m.on_state(hot(sample(), 18));
        let frame = d.frame.expect("交付");
        assert_eq!(frame["metaStatsSample"], json!(true), "推送分片生效");
        assert!(frame.get("unrelated").is_none(), "非分片键不收");
        // 迟到的旧快照（seq 17 < 分片年龄 18）不得把分片盖回去
        let mut late = sample();
        late["metaStatsSample"] = json!(false);
        let _ = m.on_snapshot(late);
        let d = m.on_state(hot(sample(), 19));
        assert_eq!(d.frame.expect("交付")["metaStatsSample"], json!(true));
    }

    #[test]
    fn pushed_dict_is_delivered_with_next_frame_and_not_overwritten_by_old_snapshot() {
        let mut m = FrameMerger::default();
        let _ = m.on_snapshot(sample()); // seq 17，字典 2 条
        m.on_i18n(json!({ "status.title": "Status" }));
        let d = m.on_state(hot(sample(), 18));
        let dict = d.dict.expect("新字典随下一帧交付");
        assert_eq!(dict.get("status.title").map(String::as_str), Some("Status"));
        // 旧快照（seq 17）自带的旧字典不收
        let d = m.on_snapshot(sample());
        assert!(d.dict.is_none());
    }

    #[test]
    fn dict_only_update_is_delivered_without_frame() {
        let mut m = FrameMerger::default();
        let _ = m.on_snapshot(sample());
        let _ = m.on_state(hot(sample(), 18));
        // 同 seq 的快照带了更新的字典（seq 18 ≥ 字典年龄 17）：只交付字典
        let mut snap = sample();
        snap["seq"] = json!(18);
        snap["i18n"] = json!({ "a.b": "c" });
        let d = m.on_snapshot(snap);
        assert!(d.frame.is_none());
        assert_eq!(
            d.dict.expect("字典").get("a.b").map(String::as_str),
            Some("c")
        );
    }

    /// 每帧都自带同一份字典（整帧补发、get-state 回包、替身的 `state` 推送）时只在首帧交付字典；
    /// 内容变了（同 seq 快照 / `i18n` 推送 / 带新字典的帧）照常交付。
    #[test]
    fn identical_dict_is_not_redelivered() {
        let mut m = FrameMerger::default();
        assert!(m.on_snapshot(sample()).dict.is_some(), "首帧带字典");
        let mut again = sample();
        again["seq"] = json!(18);
        let d = m.on_state(again);
        assert!(d.frame.is_some(), "帧照常交付");
        assert!(d.dict.is_none(), "字典逐键相同不再交付");
        m.on_i18n(sample()["i18n"].clone());
        assert!(
            m.on_state(hot(sample(), 19)).dict.is_none(),
            "同内容的 i18n 推送不再交付"
        );
        let mut changed = sample();
        changed["seq"] = json!(20);
        changed["i18n"]["status.title"] = json!("Status");
        let dict = m.on_state(changed).dict.expect("内容变了照常交付");
        assert_eq!(dict.get("status.title").map(String::as_str), Some("Status"));
    }

    #[test]
    fn non_object_payloads_are_ignored() {
        let mut m = FrameMerger::default();
        m.on_i18n(json!("x"));
        m.on_shard(json!(3));
        assert_eq!(m.on_state(json!(null)), Delivery::default());
    }

    #[test]
    fn feed_routes_messages() {
        let mut m = FrameMerger::default();
        assert_eq!(
            m.feed(FrameMsg::I18n(json!({"k": "v"}))),
            Delivery::default()
        );
        let d = m.feed(FrameMsg::State(hot(sample(), 3)));
        assert!(d.frame.is_some());
        assert_eq!(
            d.dict.expect("字典").get("k").map(String::as_str),
            Some("v")
        );
    }

    /* ─────────── 按窗口的键集 ─────────── */

    /// 不覆写键集 / 受众的解码类型（`Frame` 的缺省常量）：整帧照收。
    #[derive(serde::Deserialize)]
    #[serde(transparent)]
    struct Whole {
        frame: Value,
    }

    impl Frame for Whole {
        fn lang(&self) -> &str {
            self.frame["lang"].as_str().unwrap_or_default()
        }

        fn decode(frame: &Value) -> Result<Self, serde_json::Error> {
            use serde::Deserialize;
            Self::deserialize(crate::value_de::ObjDe(frame))
        }
    }

    /// 主窗以外的对局态 / 悬浮层类热帧键与 metaStats 类分片（宿主对声明了主窗投影的订阅不写）。
    const NOT_MAIN: [&str; 18] = [
        "secrets",
        "grave",
        "board",
        "counters",
        "effects",
        "discover",
        "bg",
        "overlay",
        "counterBadges",
        "arenaDraft",
        "oppPanel",
        "deckPanel",
        "bgPanel",
        "bgPool",
        "metaStats",
        "metaStatsSources",
        "metaStatsSample",
        "i18n",
    ];

    fn sorted_keys(frame: &Value) -> Vec<String> {
        let mut keys: Vec<String> = frame.as_object().expect("对象").keys().cloned().collect();
        keys.sort();
        keys
    }

    /// 主窗声明投影的键与受众（契约单源）；缺省常量是「全部键、不声明」。
    #[test]
    fn frame_types_declare_their_keys_and_audience() {
        assert_eq!(MainState::KEYS, hm_contract::ipc::MAIN_PROJECTION_KEYS);
        assert_eq!(
            MainState::AUDIENCE,
            Some(hm_contract::ipc::STATE_STREAM_AUDIENCE_MAIN)
        );
        assert!(<Whole as Frame>::KEYS.is_empty(), "缺省：全部键");
        assert_eq!(<Whole as Frame>::AUDIENCE, None, "缺省：不声明受众");
        assert!(
            MainState::KEYS.iter().all(|k| !NOT_MAIN.contains(k)),
            "主窗键表与宿主不写的键不相交"
        );
    }

    /// 主窗合帧器交付的键与投影一致，解出的投影与缺省合帧器（整帧）的相同——键表没
    /// 漏掉主窗要解的键（样例里投影的可选字段都有值，漏了会变 `None` 或整帧解不出）。
    #[test]
    fn keyed_merger_delivers_only_the_window_keys_and_decodes_the_same() {
        let mut snapshot = sample();
        snapshot["deckLibRevision"] = json!(1);
        let mut keyed = FrameMerger::with_keys(MainState::KEYS);
        let d = keyed.on_snapshot(snapshot.clone());
        assert!(d.dict.is_some(), "字典照常交付");
        let frame = d.frame.expect("首帧交付");
        let mut want: Vec<String> = MainState::KEYS.iter().map(|k| (*k).to_owned()).collect();
        want.sort();
        assert_eq!(sorted_keys(&frame), want);
        let full = FrameMerger::default()
            .on_snapshot(snapshot.clone())
            .frame
            .expect("整帧");
        assert_eq!(
            decode(&frame).expect("键集合帧解得出"),
            decode(&full).expect("整帧解得出")
        );
        // 快照里的主窗不读的分片不进缓存；推送来的同样不存
        assert!(!keyed.shards.contains_key("metaStats"));
        assert!(!keyed.shards.contains_key("bgPool"));
        keyed.on_shard(json!({
            "metaStats": { "CS2_029": { "wr": 55.0 } },
            "bgPool": null,
            "cloud": sample()["cloud"].clone(),
        }));
        assert!(!keyed.shards.contains_key("metaStats"));
        assert!(!keyed.shards.contains_key("bgPool"));
        assert!(keyed.pending_shards.iter().all(|k| *k == "cloud"));
        // 宿主经 Channel 给声明了主窗投影的订阅的热帧（不带主窗不读的键）：合回分片照样解出
        snapshot["deckLibRevision"] = json!(2);
        let mut lean = hot(snapshot.clone(), 18);
        for key in NOT_MAIN {
            lean.as_object_mut().expect("对象").remove(key);
        }
        let frame = keyed.on_state(lean).frame.expect("交付");
        assert_eq!(sorted_keys(&frame), want);
        assert_eq!(decode(&frame).expect("合帧后契约完整").seq, 18);
        assert_eq!(decode(&frame).unwrap().deck_lib_revision, Some(2));
        // 事件回落 / 没声明受众时宿主发全量热帧：收下就丢
        let frame = keyed.on_state(hot(snapshot, 19)).frame.expect("交付");
        assert_eq!(sorted_keys(&frame), want);
    }

    /// 缺省键集（空表）与改造前同义：整帧照收、`i18n` 置空表、主窗不读的分片照存；`with_keys(&[])` 与 `default()` 逐帧相同。
    #[test]
    fn default_key_set_keeps_the_old_behaviour() {
        let d = FrameMerger::default().on_snapshot(sample());
        let frame = d.frame.expect("首帧交付");
        assert_eq!(sorted_keys(&frame), sorted_keys(&sample()), "整帧照收");
        assert_eq!(frame["i18n"], json!({}));
        assert_eq!(frame["metaStats"], sample()["metaStats"]);
        assert_eq!(
            FrameMerger::with_keys(&[]).on_snapshot(sample()),
            FrameMerger::default().on_snapshot(sample())
        );
        let mut m = FrameMerger::with_keys(<Whole as Frame>::KEYS);
        let _ = m.on_snapshot(sample());
        m.on_shard(json!({ "metaStats": { "x": 1 } }));
        let frame = m.on_state(hot(sample(), 18)).frame.expect("交付");
        assert_eq!(frame["metaStats"], json!({ "x": 1 }), "推送分片照收");
        let whole = decode_frame::<Whole>(&frame).expect("整帧");
        assert_eq!(whole.lang(), "zh-CN");
    }

    /* ─────────── 首帧 `get-state` 带受众 ─────────── */

    /// 首帧 `get-state` 带本窗口声明的受众：主窗是 `{"audience":"mainProjection"}`；不声明的窗口不带参数（`null`），同改造前。
    /// 接线：`start_host` 发的就是 [`snapshot_request`]`::<F>()`。
    #[test]
    fn first_snapshot_request_declares_the_window_audience() {
        assert_eq!(
            snapshot_args(MainState::AUDIENCE),
            json!({ "audience": hm_contract::ipc::STATE_STREAM_AUDIENCE_MAIN })
        );
        assert_eq!(
            snapshot_args(<Whole as Frame>::AUDIENCE),
            Value::Null,
            "不声明：不带参数"
        );
        assert_eq!(
            snapshot_request::<MainState>(),
            (
                "get-state",
                json!({ "audience": hm_contract::ipc::STATE_STREAM_AUDIENCE_MAIN })
            ),
            "首帧 get-state 必须带 F::AUDIENCE"
        );
        assert_eq!(snapshot_request::<Whole>(), ("get-state", Value::Null));
    }

    /// 状态流订阅失败（Channel 与事件回落都没挂上）挂「未处理的错误」横幅，横幅原文是拒绝值本身。
    /// 此前只进控制台：窗口停在首帧快照上不再更新，用户无从知道。
    #[test]
    fn stream_subscribe_failure_raises_the_unhandled_banner() {
        use crate::bridge::BridgeError;
        use crate::fatal::{banner_text, FatalKind};
        let detail = stream_failure_detail(&BridgeError::Rejected(
            "event.listen not allowed".to_owned(),
        ));
        assert_eq!(
            detail, "event.listen not allowed",
            "原文同 TS errorText(e.reason)：不带 host rejected 前缀"
        );
        assert_eq!(
            banner_text(&I18n::default(), FatalKind::Unhandled, &detail),
            "Unexpected error: event.listen not allowed"
        );
        assert_eq!(
            stream_failure_detail(&BridgeError::NoHost),
            BridgeError::NoHost.to_string()
        );

        // 收尾（`start_host` 经 `ready_step`）：订阅成了才发 renderer-ready；订阅失败且 get-state 已成改挂横幅、原文带下去；
        // get-state 也失败时不挂（只留初始化失败那条）
        assert_eq!(ready_step(Ok(()), true), ReadyStep::Ready);
        assert_eq!(ready_step(Ok(()), false), ReadyStep::Ready);
        assert_eq!(
            ready_step(Err(detail.clone()), true),
            ReadyStep::Banner(detail)
        );
        assert_eq!(ready_step(Err("x".to_owned()), false), ReadyStep::Quiet);
    }

    /// 宿主按主窗投影裁过的 `get-state` 回包：字典照收、首帧不闪键名；合出的帧与整份快照合出的逐键相同。
    #[test]
    fn trimmed_snapshot_reply_merges_like_the_full_one() {
        let mut lean = sample();
        lean.as_object_mut()
            .expect("对象")
            .retain(|key, _| key == "i18n" || MainState::KEYS.contains(&key.as_str()));
        let d = FrameMerger::with_keys(MainState::KEYS).on_snapshot(lean);
        let dict = d.dict.expect("裁剪回包仍带字典");
        assert_eq!(dict.get("status.title").map(String::as_str), Some("状态"));
        let frame = d.frame.expect("首帧交付");
        let full = FrameMerger::with_keys(MainState::KEYS)
            .on_snapshot(sample())
            .frame
            .expect("整份快照");
        assert_eq!(frame, full, "与整份快照合出的帧相同");
        assert_eq!(decode(&frame).expect("契约反序列化").seq, 17);
    }

    /// hm-ui `.track()` 审计：没人读过值的 Memo 只 `track()` 订不上上游，订阅它的 Effect 不重跑；[`track_value`] 读一次
    /// 值再订阅，上游每变一次（且派生值真变了）就重跑一次。用探针 Memo 拉取计次（同 `frame_memos_do_not_subscribe_to_the_whole_frame`）：
    /// `ImmediateEffect` 在体内首次读 Memo 会同步重入自己而卡死（门禁实测挂住 20 分钟），生产里的订阅者都是异步 `Effect`。
    #[test]
    fn track_value_follows_a_memo_nobody_reads() {
        use std::sync::atomic::{AtomicU32, Ordering};
        static TRACK_ONLY: AtomicU32 = AtomicU32::new(0);
        static READ_FIRST: AtomicU32 = AtomicU32::new(0);
        let owner = Owner::new();
        owner.with(|| {
            let src = RwSignal::new(0_u32);
            let only_tracked = Memo::new(move |_| src.get() / 2);
            let read_first = Memo::new(move |_| src.get() / 2);
            let tracked_probe = Memo::new(move |_| {
                only_tracked.track();
                TRACK_ONLY.fetch_add(1, Ordering::Relaxed);
            });
            let read_probe = Memo::new(move |_| {
                track_value(&read_first);
                READ_FIRST.fetch_add(1, Ordering::Relaxed);
            });
            let pull = || {
                tracked_probe.get();
                read_probe.get();
            };
            pull();
            assert_eq!(TRACK_ONLY.load(Ordering::Relaxed), 1);
            assert_eq!(READ_FIRST.load(Ordering::Relaxed), 1);
            src.set(2);
            pull();
            assert_eq!(
                TRACK_ONLY.load(Ordering::Relaxed),
                1,
                "只 track()：上游变了也不重跑"
            );
            assert_eq!(READ_FIRST.load(Ordering::Relaxed), 2, "先读值：跟上游");
            src.set(3);
            pull();
            assert_eq!(
                READ_FIRST.load(Ordering::Relaxed),
                2,
                "派生值没变（3 / 2 == 1）：不重跑"
            );
            src.set(4);
            pull();
            assert_eq!(READ_FIRST.load(Ordering::Relaxed), 3);
            // 派生 Signal 包着的 Memo 同理
            let wrapped: Signal<u32> = Memo::new(move |_| src.get() + 1).into();
            let runs = std::sync::Arc::new(AtomicU32::new(0));
            let counted = std::sync::Arc::clone(&runs);
            let wrapped_probe = Memo::new(move |_| {
                track_value(&wrapped);
                counted.fetch_add(1, Ordering::Relaxed);
            });
            wrapped_probe.get();
            src.set(5);
            wrapped_probe.get();
            assert_eq!(runs.load(Ordering::Relaxed), 2);
        });
    }
}
