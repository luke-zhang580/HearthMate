//! 状态流：每窗 Channel 的帧格式、事件名与命令通道名、受众与主窗投影键、订阅回包，以及消费者确认的预算。

use super::*;

/* ───────────── 状态流的每窗 Channel（`subscribe-state-stream`） ───────────── */
/*
 * 三条状态流（`i18n` 字典 / `state-shard` 分片 / `state` 热帧）共用每窗一条 `tauri::ipc::Channel`。
 * 宿主向订阅窗口发送原始字节，`hm-ui` 在 WASM 中解析 JSON。
 *
 * 帧格式（STATE_STREAM_FORMAT = 1）：1 字节流标签（StreamKind::tag）+ 该流载荷的 UTF-8 JSON。
 * 热帧形如 {"seq":N,…}，分片形如 {键: 值}，字典为整本字典。
 * Channel 按消息 index 重排，保持宿主发送顺序：字典 → 分片 → 热帧；流处理还须保持去重与补发约束。
 *
 * 订阅：`invoke('subscribe_state_stream', { onFrame: new __TAURI__.core.Channel() })`，回包
 * `IpcReply<StateStreamSubscribed>`。之后 `renderer-ready` 的整份补发也走这条 Channel。宿主按窗口 label
 * 记一条订阅：同一扇窗再订阅（页面重载）即替换旧的；窗口销毁 / 页面开始重载 / 写失败时摘掉。
 * 没订阅的窗口照旧收全局事件（回落路径：替身宿主没有 `Channel`、订阅被拒）。
 */

/// 状态流 Channel 的帧格式版本（[`StateStreamSubscribed::format`]）。渲染层只认识自己那一版：
/// 回包里的版本对不上就不用 Channel、退回事件路径。
pub const STATE_STREAM_FORMAT: u32 = 1;

/// 宿主推给渲染层的事件名（宿主 `emit`，渲染层 `event.listen`），两边都引这里。
pub mod events {
    /// 整本 i18n 字典（[`super::StreamKind::I18n`] 的事件回落）。
    pub const I18N: &str = "i18n";
    /// 变了的那几片分片（[`super::StreamKind::Shard`] 的事件回落）。
    pub const STATE_SHARD: &str = "state-shard";
    /// 热帧（[`super::StreamKind::State`] 的事件回落）。
    pub const STATE: &str = "state";
    /// 关窗被拦成藏进托盘时推给主窗（无载荷）。
    pub const MAIN_HIDDEN_TO_TRAY: &str = "main-hidden-to-tray";
    /// 全局热键推给悬浮层的动作（载荷 [`crate::overlay::OverlayHotkeyPayload`]）。
    pub const OVERLAY_HOTKEY: &str = "overlay-hotkey";
    /// 锁定态按住 Alt 的临时交互进出（载荷是布尔）。
    pub const OVERLAY_PEEK: &str = "overlay-peek";
    /// Physical Alt key state while the overlay is visible, independent of cursor hit testing.
    pub const OVERLAY_POOL_HOLD: &str = "overlay-pool-hold";
    pub const OVERLAY_PLAYED_POOL_DISMISS: &str = "overlay-played-pool-dismiss";
    /// 宿主命中测试判定光标离开悬浮层可交互区、窗口切回穿透态时通知前端兜底收起悬停浮窗。
    pub const OVERLAY_CURSOR_LEAVE: &str = "overlay-cursor-leave";
    /// 剪贴板里出现新的卡组码时推给主窗（载荷是卡组码字符串），主窗弹导入横幅。
    pub const CLIPBOARD_DECK: &str = "clipboard-deck";
    /// 悬浮层要主窗到前台并深链时，宿主转推给主窗（载荷 `{ tab, anchor? }`；与悬浮层调的同名命令是两条路）。
    pub const FOCUS_MAIN: &str = "focus-main";
    /// 悬浮层要主窗弹一句提示时，宿主转推给主窗（载荷 `{ kind, key }`；与悬浮层调的同名命令是两条路）。
    pub const OVERLAY_NOTIFY: &str = "overlay-notify";
}

/// 渲染层调用的命令通道名（kebab-case，`invoke` 前换成 snake_case 的 Tauri 命令名）：宿主的通道策略表登记的
/// 也是这几个常量。
pub mod commands {
    /// 渲染层就绪：宿主给这扇窗补发整份快照。
    pub const RENDERER_READY: &str = "renderer-ready";
    /// 状态流的消费者确认（见下「状态流的消费者确认」）。
    pub const STATE_STREAM_ACK: &str = "state-stream-ack";
}

/// 状态流 Channel 上的三种消息（与事件路径的三个事件名一一对应）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StreamKind {
    /// 整本 i18n 字典（事件 `i18n`）
    I18n,
    /// 变了的那几片分片（事件 `state-shard`）
    Shard,
    /// 热帧（事件 `state`，带 `seq`）
    State,
}

impl StreamKind {
    /// 全部三种，按同一次广播里的发出顺序。
    pub const ALL: [StreamKind; 3] = [StreamKind::I18n, StreamKind::Shard, StreamKind::State];

    /// 消息首字节（ASCII：`i` / `h` / `s`）。
    #[must_use]
    pub const fn tag(self) -> u8 {
        match self {
            StreamKind::I18n => b'i',
            StreamKind::Shard => b'h',
            StreamKind::State => b's',
        }
    }

    /// 首字节 → 流；不认识的标签返回 `None`（渲染层丢弃该条）。
    #[must_use]
    pub const fn from_tag(tag: u8) -> Option<Self> {
        match tag {
            b'i' => Some(StreamKind::I18n),
            b'h' => Some(StreamKind::Shard),
            b's' => Some(StreamKind::State),
            _ => None,
        }
    }

    /// 对应的事件名（回落路径与宿主的 `Emit::channel` 用的就是它）。
    #[must_use]
    pub const fn event(self) -> &'static str {
        match self {
            StreamKind::I18n => events::I18N,
            StreamKind::Shard => events::STATE_SHARD,
            StreamKind::State => events::STATE,
        }
    }

    /// 事件名 → 流；别的事件（热键 / 剪贴板 / 聚焦……）不走状态流 Channel，返回 `None`。
    #[must_use]
    pub fn from_event(event: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.event() == event)
    }
}

/// 编一条状态流消息：标签字节 + 载荷 JSON 原样。
#[must_use]
pub fn encode_stream_message(kind: StreamKind, json: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(json.len() + 1);
    out.push(kind.tag());
    out.extend_from_slice(json.as_bytes());
    out
}

/// 拆一条状态流消息：`(流, 载荷 JSON 字节)`；空消息 / 不认识的标签返回 `None`。
#[must_use]
pub fn decode_stream_message(bytes: &[u8]) -> Option<(StreamKind, &[u8])> {
    let (&tag, body) = bytes.split_first()?;
    StreamKind::from_tag(tag).map(|kind| (kind, body))
}

/* 订阅时声明受众：`subscribe-state-stream` 的可选入参 `audience`。
 *
 * 不声明（悬浮层包 / 独立面板窗不传）：宿主按窗口 label 定受众（主窗 / 悬浮层类）。声明 [`STATE_STREAM_AUDIENCE_MAIN`]（hm-ui 主窗包；只在
 * 主窗 label 上认）：宿主经这条 Channel 只写 [`MAIN_PROJECTION_KEYS`] 里的顶层键——热帧少对局态 7 键与悬浮层类字段，
 * 分片少 metaStats 三片与 bgPool。事件回落不裁（没有按订阅区分的余地，仍是全量）；`get-state` 回包见下。
 */

/// `subscribe-state-stream` 入参 `audience` 的取值：订阅方按主窗投影解帧（hm-ui 主窗包的 `MainState`）。
pub const STATE_STREAM_AUDIENCE_MAIN: &str = "mainProjection";

/// 主窗投影解的顶层键（`AppState` 的线上名，按 `AppState` 字段序）：hm-ui 主窗的合帧器只拷 / 只留这些，
/// 声明了 [`STATE_STREAM_AUDIENCE_MAIN`] 的订阅宿主只写这些（含分片键 `settings` / `cloud` / `skin`）。
/// hm-ui `MainState` 增删顶层字段时同步这里（hm-ui `state.rs` 的守卫用例按样例快照核对解码结果不变）。
pub const MAIN_PROJECTION_KEYS: [&str; 15] = [
    "seq",
    "arenaRevision",
    "matchesRevision",
    "deckLibRevision",
    "lang",
    "settings",
    "hs",
    "cardsDb",
    "deck",
    "opp",
    "game",
    "session",
    "cloud",
    "status",
    "skin",
];

/* `get-state` 同样可声明受众：可缺省的具名入参 `audience`，取值与归一同 `subscribe-state-stream`
 * （只在主窗 label 上认 [`STATE_STREAM_AUDIENCE_MAIN`]；没声明、`null`、不认识的值、非主窗声明，一律按没声明处理）。
 *
 * 声明了：回包（完整快照）只带 [`MAIN_PROJECTION_KEYS`] 里的顶层键，外加字典 `i18n`（字典不按受众裁，同状态流）——热帧部分
 * 就是这扇窗经 Channel 收的那份，分片只留 `settings` / `cloud` / `skin`。不声明（悬浮层包不传、主窗状态页重探也不传）：
 * 回包是完整快照。没有新增类型，只是入参。
 */

ipc_contract! {
    /// `subscribe-state-stream` 的成功回包：`{ ok: true, format, sub }`。`format` 是宿主写出的帧格式版本
    /// （[`STATE_STREAM_FORMAT`]），渲染层不认识就退回事件路径；失败（越权 `forbidden`）走
    /// `IpcReply::Failed` 的 `{ ok: false, error }` 信封。
    pub struct StateStreamSubscribed {
        pub ok: bool,
        pub format: u32,
        /// 这条订阅的代次：宿主全局单调递增、每次订阅分配新值，从 1 起。渲染层确认
        /// （`state-stream-ack`）时原样带回，宿主据此拒掉上一页 / 上一条订阅的迟到确认
        pub sub: u64,
    }
}

/* 状态流的消费者确认（`state-stream-ack`）
 *
 * Tauri 的 `Channel::send` 成功只说明消息进了宿主侧队列（≥1024 字节的进 `ChannelDataIpcQueue`，等页面来取），
 * 不说明渲染层已消费；渲染层卡住时宿主若照写，队列只涨不消。于是渲染层按订阅累计确认：
 *
 * - 入参：`invoke('state_stream_ack', { sub, received })`。`sub` = 订阅回包里的 [`StateStreamSubscribed::sub`]；
 *   `received` = 渲染层在这条订阅上**累计已应用**的消息条数（每条 Channel 消息计 1，从 0 起，不随重发清零）。
 *   身份取调用窗口的 label，不看载荷。回包是 [`IpcResult`]：接受 `{ ok: true, error: null }`；旧代 / 越界 /
 *   这扇窗没有订阅时 `{ ok: false, error }`（不是故障，渲染层忽略即可）；越权 `forbidden`。
 * - 节流：至多每 [`STATE_STREAM_ACK_THROTTLE_MS`] 一次；未确认达预算一半（条数或字节）立即发；最后一条消息后
 *   [`STATE_STREAM_ACK_THROTTLE_MS`] 补一个尾包；另每 [`STATE_STREAM_ACK_HEARTBEAT_MS`] 心跳一次（`received`
 *   没变也发）——宿主靠它判断渲染层还活着。
 * - 宿主：每窗未确认至多 [`STATE_STREAM_MAX_UNACKED`] 条且 [`STATE_STREAM_MAX_UNACKED_BYTES`] 字节，超了这扇窗
 *   停写；之后收到确认（含心跳）且在途降到一半以下，宿主给这扇窗定向整份重发（字典 → 全部分片 → 热帧），
 *   渲染层照 `renderer-ready` 的补发处理即可。
 * - 可选入参 `resync`：`invoke('state_stream_ack', { sub, received, resync: true })` 表示渲染层
 *   丢弃过字典 / 分片帧（解码失败）、需要整份重发；缺省 / `null` 即 `false`，不是布尔回 `invalid`。被丢弃的消息
 *   照样计入 `received`（它只数「处理过」的条数，否则累计确认永远越不过去）。宿主先按常规处理 `received`，再对
 *   这条订阅记下待重发；同一订阅每 2 s 至多受理一次，多余的忽略（不报错），降级的窗口不受理。渲染层侧自己限速：
 *   同一订阅 2 s 内至多一次，连续 3 次后退避到 10 s。
 * - 合并：每条订阅至多一份未确认完的整份重发。上一份重发写出的最后一条还没被确认越过时，新的重发请求
 *   （`renderer-ready`、停写恢复、`resync`）不叠发，只合并成一份待发；确认越过上一份的结束序号后宿主再发这一份。
 */

/// 每窗状态流未确认消息的条数上限。广播去抖 80 ms，一秒至多约 12 条热帧；渲染层每 250 ms
/// 确认一次时在途通常只有 3–4 条，32 条约合 2.5 s 不确认——足够区分「一时繁忙」与「卡住」。
pub const STATE_STREAM_MAX_UNACKED: usize = 32;

/// 每窗状态流未确认消息的字节上限：4 MiB。热帧通常几到几十 KB，这个量够正常收流不触发；卡住的
/// 渲染层最多让宿主侧队列积压这么多（外加至多一份整份重发）。
pub const STATE_STREAM_MAX_UNACKED_BYTES: u64 = 4 * 1024 * 1024;

/// 渲染层确认的节流间隔与尾包延迟（毫秒）。
pub const STATE_STREAM_ACK_THROTTLE_MS: u32 = 250;

/// 渲染层确认的心跳间隔（毫秒）：`received` 没变也发，宿主据此判断渲染层活着、可以恢复停写的窗口。
pub const STATE_STREAM_ACK_HEARTBEAT_MS: u32 = 1000;
