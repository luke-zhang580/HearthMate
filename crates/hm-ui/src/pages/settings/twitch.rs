//! 主播组「连接 Twitch」（外部审阅 U6 ⑤：Device Code 授权的界面半边；流程在宿主跑，契约见 `hm_contract::ipc::TwitchAuthReply`）。
//!
//! - 手写块，不在宿主行表里（本包只改 hm-ui；行表在 hm-domain 的 `settings_ui_schema.rs`），由 `rows::group_rows` 排在手工粘贴令牌行
//!   [`ANCHOR_ROW`] 之前，挂 `dep-twitch`：与主播组其它 Twitch 行一样只在专家模式出现、总开关关着时灰显。
//! - 「连接 Twitch」→ `twitch-auth {action: start}` → 显示代码（点代码复制）+「打开授权页」（宿主只开它自己从 Twitch 拿到的地址）
//!   +「取消」；之后每 2 s 查一次 `status`。回包不再是等待、状态槽 `#twitch-connect-status` 不在页面上（离开设置页）、有更新的一轮
//!   （重新连接 / 取消 / 断开 / 重进设置页）或本地倒计时过了宽限，都停。
//! - 「已连接」只认设置里有令牌（宿主成功后写 `twitchOauth`，频道名为空时填登录名）：手工清空令牌后不会还显示已连接。
//! - 宿主续期线程报的授权故障记在 `status` 回包（`phase = error` + 原因码）：`refresh-lost`（续期后记录没存下，令牌到期会掉线）
//!   显示「已连接，但到期后会掉线，请重新连接」（外部审阅 R5）；`revoked`（refresh token 被撤销，宿主已清令牌、机器人已下线）
//!   显示「授权已失效，请重新连接」（外部审阅 R6：此前只删续期记录、令牌留着，这里仍显示已连接）。
//! - **只在宿主配了 Twitch 应用 ID 时渲染**（r15d d-twitch，用户 10-11 裁定：出货包暂无应用 ID）：每份回包带
//!   `clientIdConfigured`，块按最近一份回包的这一位决定露不露（[`connect_shown`]）。`status` 还没回、查询失败、旧宿主
//!   没这一位、静态预览没有宿主，一律不露——宁可不露入口，也不让用户点进必失败的流程。构建时配上 `HM_TWITCH_CLIENT_ID`，
//!   入口自动回来；宿主 `start` 没应用 ID 时仍回 `no-client-id`（[`Show::NoClientId`]）兜底。隐藏期间本块的文案键照留。
//! - 手工粘贴令牌行照旧留在下面，作为高级回退（本构建没配应用 ID、或想用别的账号的令牌）。
//! - 原因码（`network` / `http` / `bad-reply` …）不直接给用户看，经 [`reason_key`] 换成一句短因（外部审阅 R12）。
//! - 纯逻辑（回包 → 快照、快照 → 显示态 / 按钮、倒计时、续轮询、动作失败提示、原因码 → 短因）在本文件单测里。

use std::cell::Cell;
use std::time::Duration;

use hm_contract::ipc::{
    IpcReply, TwitchAuthAction, TwitchAuthPhase, TwitchAuthReply, TwitchAuthRequest,
};
use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::{json, Map, Value};

use super::{actions, dom, rows, SettingsCtx};
use crate::bridge::{self, BridgeError};
use crate::feedback::{self, ToastKind};
use crate::i18n::Tr;
use crate::pages::icon;
use crate::pages::status_page::report_refused;
use crate::timers;

const TWITCH_AUTH: &str = "twitch-auth";
/// 本块排在这一行（手工粘贴令牌）之前
pub(super) const ANCHOR_ROW: &str = "set-twitch-oauth";
const STATUS_ID: &str = "twitch-connect-status";
const POLL: Duration = Duration::from_secs(2);
/// 本地倒计时过了这么久宿主还没报过期，就不再查（宿主卡住时不无限轮询）
const GRACE_MS: f64 = 30_000.0;
/// 回包没带地址时展示的 Twitch 授权页
const DEFAULT_URI: &str = "https://www.twitch.tv/activate";
const CONNECT_KEY: &str = "settings.streamer.twitchConnect";
const NOT_WAITING_KEY: &str = "settings.streamer.twitchConnectNotWaiting";
/// 宿主原因码：续期换上了新令牌、但续期记录没存下（令牌照用，到期后掉线）
const REFRESH_LOST: &str = "refresh-lost";
/// 宿主原因码：refresh token 被撤销，令牌已清（授权失效）
const REVOKED: &str = "revoked";

thread_local! {
    /// 轮询代号：开始 / 重进设置页续上 / 取消 / 断开都加一，旧的一轮看到代号变了就停
    static ROUND: Cell<u32> = const { Cell::new(0) };
}

fn next_round() -> u32 {
    let r = ROUND.get().wrapping_add(1);
    ROUND.set(r);
    r
}

/// 最近一次回包的快照（只存展示要的几位）。
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Flow {
    pub(super) phase: TwitchAuthPhase,
    pub(super) user_code: Option<String>,
    pub(super) verification_uri: Option<String>,
    /// 设备码到期的本地时刻（`Date.now()` 毫秒，回包 `expiresIn` 换算）
    pub(super) deadline_ms: Option<f64>,
    /// 原因码（`phase = error` 时显示）
    pub(super) error: Option<String>,
    /// 令牌经本流程取得、宿主会自动续期
    pub(super) auto_refresh: bool,
    /// 宿主配了 Twitch 应用 ID（回包 `clientIdConfigured`；缺省 `false` = 还没回过 / 未配置，块不露）
    pub(super) client_id_configured: bool,
}

/// 状态槽显示什么。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Show {
    /// 没令牌、也没有进行中的流程：一句说明 +「连接 Twitch」
    Hint,
    Waiting,
    /// 设置里有令牌（本流程或手工粘贴）
    Connected,
    /// 有令牌，但宿主报续期记录没存下（`refresh-lost`）：到期后会掉线，要重新连接
    RefreshLost,
    /// 宿主报授权已被撤销（`revoked`，令牌已清）：要重新连接
    Revoked,
    Expired,
    Denied,
    /// 本构建没配 Twitch 应用 ID（`no-client-id`）
    NoClientId,
    /// 其它失败（原因码随文案显示）
    Failed,
}

/// 各显示态露出哪几颗按钮。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Buttons {
    /// 「连接 Twitch」/「重新连接」的文案键（不露出为 `None`）
    pub(super) connect: Option<&'static str>,
    /// 等待中：代码（点了复制）、「打开授权页」、「取消」
    pub(super) waiting: bool,
    pub(super) disconnect: bool,
}

/// 回包 → 新快照。`start` 没办成一律按失败记（原因码在 `error`）；其余动作没办成（`open` 没开成、`cancel` 时已不在等待）
/// 照回包的阶段记，提示由 [`refusal_key`] 另给。等待中的回包缺代码 / 地址 / 秒数时沿用上一份。
pub(super) fn absorb(
    prev: &Flow,
    action: TwitchAuthAction,
    reply: &TwitchAuthReply,
    now_ms: f64,
) -> Flow {
    let phase = if action == TwitchAuthAction::Start && !reply.ok {
        TwitchAuthPhase::Error
    } else {
        reply.phase
    };
    let waiting = phase == TwitchAuthPhase::Waiting;
    let keep = |new: &Option<String>, old: &Option<String>| {
        waiting
            .then(|| new.clone().or_else(|| old.clone()))
            .flatten()
    };
    Flow {
        phase,
        user_code: keep(&reply.user_code, &prev.user_code),
        verification_uri: keep(&reply.verification_uri, &prev.verification_uri),
        deadline_ms: waiting
            .then(|| {
                reply
                    .expires_in
                    .map(|s| now_ms + s as f64 * 1000.0)
                    .or(prev.deadline_ms)
            })
            .flatten(),
        error: reply
            .error
            .clone()
            .filter(|_| phase == TwitchAuthPhase::Error),
        auto_refresh: reply.auto_refresh,
        client_id_configured: reply.client_id_configured,
    }
}

/// 宿主拒绝（失败信封）或桥失败时的快照：按失败显示原因码（应用 ID 有无沿用上一份回包，信封里没有这一位）。
pub(super) fn failed(prev: &Flow, code: &str) -> Flow {
    Flow {
        phase: TwitchAuthPhase::Error,
        error: Some(code.to_owned()),
        auto_refresh: prev.auto_refresh,
        client_id_configured: prev.client_id_configured,
        ..Flow::default()
    }
}

/// 「连接 Twitch」块露不露：只认宿主回包明说配了应用 ID（还没回过 / 查询失败 / 未配置都不露）。
pub(super) fn connect_shown(flow: &Flow) -> bool {
    flow.client_id_configured
}

pub(super) fn show_of(flow: &Flow, has_token: bool, now_ms: f64) -> Show {
    match flow.phase {
        TwitchAuthPhase::Waiting if flow.deadline_ms.is_some_and(|d| now_ms >= d) => Show::Expired,
        TwitchAuthPhase::Waiting => Show::Waiting,
        TwitchAuthPhase::Expired => Show::Expired,
        TwitchAuthPhase::Denied => Show::Denied,
        TwitchAuthPhase::Error if flow.error.as_deref() == Some("no-client-id") => Show::NoClientId,
        TwitchAuthPhase::Error if flow.error.as_deref() == Some(REVOKED) => Show::Revoked,
        // 令牌已被手工清掉时这条故障不再相干
        TwitchAuthPhase::Error if flow.error.as_deref() == Some(REFRESH_LOST) => {
            if has_token {
                Show::RefreshLost
            } else {
                Show::Hint
            }
        }
        TwitchAuthPhase::Error => Show::Failed,
        TwitchAuthPhase::Idle | TwitchAuthPhase::Success if has_token => Show::Connected,
        TwitchAuthPhase::Idle | TwitchAuthPhase::Success => Show::Hint,
    }
}

pub(super) fn buttons_of(show: Show, has_token: bool) -> Buttons {
    let connect = match show {
        Show::Hint => Some(CONNECT_KEY),
        Show::Connected
        | Show::RefreshLost
        | Show::Revoked
        | Show::Expired
        | Show::Denied
        | Show::Failed => Some("settings.streamer.twitchConnectAgain"),
        Show::Waiting | Show::NoClientId => None,
    };
    Buttons {
        connect,
        waiting: show == Show::Waiting,
        disconnect: has_token && show != Show::Waiting,
    }
}

/// 设备码还剩几分钟（向上取整，到期为 0）。
pub(super) fn minutes_left(deadline_ms: f64, now_ms: f64) -> i64 {
    ((deadline_ms - now_ms).max(0.0) / 60_000.0).ceil() as i64
}

/// 这一轮还要不要接着查：仍在等待，且本地倒计时没过宽限。
pub(super) fn keep_polling(flow: &Flow, now_ms: f64) -> bool {
    flow.phase == TwitchAuthPhase::Waiting && flow.deadline_ms.is_none_or(|d| now_ms < d + GRACE_MS)
}

/// 授权页地址的展示形：去掉协议与查询串（Twitch 给的地址带 `?device-code=…`，读着长）。
pub(super) fn display_uri(uri: &str) -> &str {
    let bare = uri
        .strip_prefix("https://")
        .or_else(|| uri.strip_prefix("http://"))
        .unwrap_or(uri);
    bare.split(['?', '#']).next().unwrap_or(bare)
}

/// 动作没办成时提示的文案键（`start` / `status` 的结果落在状态槽，不另弹；`cancel` 时已不在等待不算错）。
pub(super) fn refusal_key(action: TwitchAuthAction, error: Option<&str>) -> Option<&'static str> {
    match (action, error) {
        (TwitchAuthAction::Start | TwitchAuthAction::Status, _)
        | (TwitchAuthAction::Cancel, Some("not-waiting")) => None,
        (TwitchAuthAction::Open, Some("not-waiting")) => Some(NOT_WAITING_KEY),
        (TwitchAuthAction::Open, _) => Some("settings.streamer.twitchConnectOpenFailed"),
        (TwitchAuthAction::Cancel | TwitchAuthAction::Disconnect, _) => {
            Some("settings.streamer.twitchConnectActionFailed")
        }
    }
}

/// 原因码 → 一句短因的文案键（外部审阅 R12：原始码不直接给用户看）。宿主的原因码见契约 `TwitchAuthReply.error`；`ipc` 是本页
/// 桥失败时自记的；`not-waiting` 落到状态槽只会是被顶掉的那次 `start`（`open` / `cancel` 的这个码另走 [`refusal_key`]），
/// 给「已被取消，或被新的连接请求取代」；认不出的（含空码、失败信封的 `forbidden` / `invalid`）给通用句。
pub(super) fn reason_key(code: Option<&str>) -> &'static str {
    match code {
        Some("not-waiting") => "settings.streamer.twitchReasonSuperseded",
        Some("network") => "settings.streamer.twitchReasonNetwork",
        Some("http") => "settings.streamer.twitchReasonHttp",
        Some("bad-reply") => "settings.streamer.twitchReasonBadReply",
        Some("write") => "settings.streamer.twitchReasonWrite",
        Some("secret") => "settings.streamer.twitchReasonSecret",
        Some("ipc") => "settings.streamer.twitchReasonIpc",
        _ => "settings.streamer.twitchReasonUnknown",
    }
}

pub(super) fn has_token(m: &Map<String, Value>) -> bool {
    m.get("twitchOauth")
        .and_then(Value::as_str)
        .is_some_and(|s| !s.is_empty())
}

/// 已连接的账号：机器人登录名，没填退频道名（宿主授权成功时频道名为空会填上登录名）。
pub(super) fn account_of(m: &Map<String, Value>) -> String {
    ["twitchNick", "twitchChannel"]
        .iter()
        .find_map(|k| {
            m.get(*k)
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
        })
        .unwrap_or("—")
        .to_owned()
}

fn status_text(tr: Tr, flow: &Flow, show: Show, account: &str, now_ms: f64) -> String {
    match show {
        Show::Hint => tr.get("settings.streamer.twitchConnectHint"),
        Show::Waiting => {
            let code = flow.user_code.as_deref().unwrap_or("—");
            let uri = display_uri(flow.verification_uri.as_deref().unwrap_or(DEFAULT_URI));
            let vars = [("code", code), ("uri", uri)];
            match flow.deadline_ms {
                Some(d) => tr.fmt_plural(
                    "settings.streamer.twitchConnectWaiting",
                    minutes_left(d, now_ms),
                    &vars,
                ),
                None => tr.fmt("settings.streamer.twitchConnectWaitingNoTime", &vars),
            }
        }
        Show::Connected if flow.auto_refresh => tr.fmt(
            "settings.streamer.twitchConnectOkAuto",
            &[("account", account)],
        ),
        Show::Connected => tr.fmt("settings.streamer.twitchConnectOk", &[("account", account)]),
        Show::RefreshLost => tr.fmt(
            "settings.streamer.twitchConnectOkNoRenew",
            &[("account", account)],
        ),
        Show::Revoked => tr.get("settings.streamer.twitchConnectRevoked"),
        Show::Expired => tr.get("settings.streamer.twitchConnectExpired"),
        Show::Denied => tr.get("settings.streamer.twitchConnectDenied"),
        Show::NoClientId => tr.get("settings.streamer.twitchConnectNoClientId"),
        Show::Failed => {
            let reason = tr.get(reason_key(flow.error.as_deref()));
            tr.fmt(
                "settings.streamer.twitchConnectFailed",
                &[("reason", reason.as_str())],
            )
        }
    }
}

/* ───────────────────────── 状态与调用 ───────────────────────── */

/// 设置页上下文里的一格（`SettingsCtx::twitch`）：快照 + 倒计时用的「此刻」（每次回包 / 每轮轮询写一次）。
#[derive(Clone, Copy)]
pub(super) struct TwitchUi {
    flow: RwSignal<Flow>,
    now: RwSignal<f64>,
}

impl TwitchUi {
    pub(super) fn new() -> Self {
        Self {
            flow: RwSignal::new(Flow::default()),
            now: RwSignal::new(0.0),
        }
    }

    /// 记下一份回包；返回是否还要接着查（控件已销毁为 `false`）。
    fn take(self, action: TwitchAuthAction, reply: &TwitchAuthReply) -> bool {
        let now = js_sys::Date::now();
        self.now.try_set(now);
        self.flow
            .try_update(|f| {
                *f = absorb(f, action, reply, now);
                keep_polling(f, now)
            })
            .unwrap_or(false)
    }

    /// 只走倒计时（本轮查询失败）；返回是否还要接着查。
    fn tick(self) -> bool {
        let now = js_sys::Date::now();
        self.now.try_set(now);
        self.flow
            .try_with_untracked(|f| keep_polling(f, now))
            .unwrap_or(false)
    }

    fn fail(self, code: &str) {
        self.flow.try_update(|f| *f = failed(f, code));
    }

    fn uri(self) -> String {
        let uri = self
            .flow
            .try_with_untracked(|f| f.verification_uri.clone())
            .flatten();
        display_uri(uri.as_deref().unwrap_or(DEFAULT_URI)).to_owned()
    }
}

async fn call(action: TwitchAuthAction) -> Result<IpcReply<TwitchAuthReply>, BridgeError> {
    let req = TwitchAuthRequest { action };
    bridge::cmd_reply(TWITCH_AUTH, &json!({ "payload": req })).await
}

/// 回包分路：数据记下并原样交回；失败信封 / 桥失败落宿主日志，交回原因码。
fn settle(
    ui: TwitchUi,
    action: TwitchAuthAction,
    res: Result<IpcReply<TwitchAuthReply>, BridgeError>,
) -> Result<(TwitchAuthReply, bool), String> {
    match res {
        Ok(IpcReply::Data(reply)) => {
            let again = ui.take(action, &reply);
            Ok((reply, again))
        }
        Ok(IpcReply::Failed(f)) => {
            report_refused(TWITCH_AUTH, f.error.as_deref());
            Err(f.error.unwrap_or_default())
        }
        Err(err) => {
            bridge::report_error(TWITCH_AUTH, &err);
            Err("ipc".to_owned())
        }
    }
}

fn toast_refusal(tr: Tr, action: TwitchAuthAction, code: Option<&str>, uri: &str) {
    let Some(key) = refusal_key(action, code) else {
        return;
    };
    let kind = if key == NOT_WAITING_KEY {
        ToastKind::Warn
    } else {
        ToastKind::Err
    };
    let dict = tr.now();
    let reason = dict.text(reason_key(code));
    feedback::toast(
        kind,
        dict.format(key, &[("reason", reason.as_str()), ("uri", uri)]),
    );
}

fn status_shown() -> bool {
    dom::document()
        .and_then(|d| d.get_element_by_id(STATUS_ID))
        .is_some()
}

/// 2 s 后查一次进度（挂不上计时就停在当前显示，用户可重新连接）。
fn schedule(env: SettingsCtx, round: u32) {
    let _armed = timers::timeout(move || spawn_local(poll(env, round)), POLL);
}

async fn poll(env: SettingsCtx, round: u32) {
    if ROUND.get() != round || !status_shown() {
        return;
    }
    let res = call(TwitchAuthAction::Status).await;
    if ROUND.get() != round {
        return;
    }
    let again = match res {
        Ok(IpcReply::Data(reply)) => env.twitch.take(TwitchAuthAction::Status, &reply),
        // 偶发失败（宿主忙 / 桥抖动）不改显示，宽限内接着查
        Ok(IpcReply::Failed(_)) | Err(_) => env.twitch.tick(),
    };
    if again {
        schedule(env, round);
    }
}

/// 重进设置页：查一次进度（宿主的流程不随页面走），还在等待就接着轮询；没有宿主（静态预览）时静默。
fn resume(env: SettingsCtx) {
    spawn_local(async move {
        let round = next_round();
        let res = call(TwitchAuthAction::Status).await;
        if ROUND.get() != round || matches!(res, Err(BridgeError::NoHost)) {
            return;
        }
        if let Ok((_, true)) = settle(env.twitch, TwitchAuthAction::Status, res) {
            schedule(env, round);
        }
    });
}

async fn start(env: SettingsCtx, btn: web_sys::Element) {
    let round = next_round();
    let was = dom::loading(&btn, true, false);
    let res = call(TwitchAuthAction::Start).await;
    dom::loading(&btn, false, was);
    if ROUND.get() != round {
        return;
    }
    match settle(env.twitch, TwitchAuthAction::Start, res) {
        Ok((_, true)) => schedule(env, round),
        Ok(_) => {}
        Err(code) => env.twitch.fail(&code),
    }
}

/// 打开授权页 / 取消 / 断开：动作没办成按 [`refusal_key`] 弹一条，办成了返回 `true`。
async fn act(env: SettingsCtx, action: TwitchAuthAction) -> bool {
    let res = call(action).await;
    let uri = env.twitch.uri();
    let code = match settle(env.twitch, action, res) {
        Ok((reply, _)) if reply.ok => return true,
        Ok((reply, _)) => reply.error,
        Err(code) => Some(code),
    };
    toast_refusal(env.app.tr, action, code.as_deref(), &uri);
    false
}

async fn disconnect(env: SettingsCtx, btn: web_sys::Element) {
    let tr = env.app.tr;
    if !feedback::confirm(actions::confirm_spec(tr, "twitchDisconnect", true)).await {
        return;
    }
    next_round();
    let was = dom::loading(&btn, true, false);
    let done = act(env, TwitchAuthAction::Disconnect).await;
    dom::loading(&btn, false, was);
    if done {
        feedback::toast(
            ToastKind::Ok,
            tr.now().text("settings.streamer.twitchConnectDisconnected"),
        );
    }
}

async fn copy_code(env: SettingsCtx) {
    let Some(code) = env
        .twitch
        .flow
        .try_with_untracked(|f| f.user_code.clone())
        .flatten()
    else {
        return;
    };
    let dict = env.app.tr.now();
    if dom::write_clipboard(&code).await {
        feedback::toast(
            ToastKind::Ok,
            dict.text("settings.streamer.twitchConnectCopied"),
        );
    } else {
        feedback::toast(ToastKind::Err, dict.text("settings.httpOverlay.copyFailed"));
    }
}

/// 卡片点击委托分派到这里（`actions::click_button`）。
pub(super) fn click(env: SettingsCtx, id: &str, btn: web_sys::Element) {
    match id {
        "btn-twitch-connect" => spawn_local(start(env, btn)),
        "btn-twitch-open" => spawn_local(async move {
            act(env, TwitchAuthAction::Open).await;
        }),
        "btn-twitch-cancel" => {
            next_round();
            spawn_local(async move {
                act(env, TwitchAuthAction::Cancel).await;
            });
        }
        "btn-twitch-disconnect" => spawn_local(disconnect(env, btn)),
        "btn-twitch-copy-code" => spawn_local(copy_code(env)),
        _ => {}
    }
}

/* ───────────────────────── 视图 ───────────────────────── */

/// 「Twitch 账号」一行：标签 + 状态槽 + 按钮（`rows::group_rows` 在手工粘贴令牌行之前调）。宿主没配应用 ID 时整行不渲染
///（[`connect_shown`]）；进度照查（`resume`），回包说配了才露出。
pub(super) fn connect_row(env: SettingsCtx) -> AnyView {
    let tr = env.app.tr;
    let ui = env.twitch;
    let shown = Memo::new(move |_| ui.flow.with(connect_shown));
    let off = Memo::new(move |_| !env.deps_on(&["dep-twitch".to_owned()]));
    let token = Memo::new(move |_| env.settings.with(|m| has_token(m)));
    let show = Memo::new(move |_| ui.flow.with(|f| show_of(f, token.get(), ui.now.get())));
    let buttons = Memo::new(move |_| buttons_of(show.get(), token.get()));
    let disabled: Signal<bool> = off.into();
    let text = move || {
        let account = env.settings.with(|m| account_of(m));
        ui.flow
            .with(|f| status_text(tr, f, show.get(), &account, ui.now.get()))
    };
    let code = move || {
        buttons.get().waiting.then(|| {
            let code = ui.flow.with(|f| f.user_code.clone()).unwrap_or_default();
            let aria = tr.fmt(
                "settings.streamer.twitchConnectCopyCode",
                &[("code", code.as_str())],
            );
            view! {
                <button
                    type="button"
                    class="btn secondary"
                    id="btn-twitch-copy-code"
                    aria-label=aria
                    disabled=move || off.get()
                >
                    {icon("i-copy", "ic")}
                    <span>{code}</span>
                </button>
            }
        })
    };
    let connect = move || {
        buttons.get().connect.map(|key| {
            let class = if key == CONNECT_KEY {
                "btn"
            } else {
                "btn secondary"
            };
            rows::button_view(
                tr,
                "btn-twitch-connect".to_owned(),
                Some("i-link".to_owned()),
                key.to_owned(),
                class,
                disabled,
            )
        })
    };
    let waiting_btn = move |id: &'static str, icon_name: &'static str, key: &'static str, class| {
        move || {
            buttons.get().waiting.then(|| {
                rows::button_view(
                    tr,
                    id.to_owned(),
                    Some(icon_name.to_owned()),
                    key.to_owned(),
                    class,
                    disabled,
                )
            })
        }
    };
    let open = waiting_btn(
        "btn-twitch-open",
        "i-external",
        "settings.streamer.twitchConnectOpen",
        "btn",
    );
    let cancel = waiting_btn(
        "btn-twitch-cancel",
        "i-close",
        "settings.streamer.twitchConnectCancel",
        "btn ghost",
    );
    let disconnect = move || {
        buttons.get().disconnect.then(|| {
            rows::button_view(
                tr,
                "btn-twitch-disconnect".to_owned(),
                Some("i-unlock".to_owned()),
                "settings.streamer.twitchConnectDisconnect".to_owned(),
                "btn danger",
                disabled,
            )
        })
    };
    resume(env);
    let row = move || {
        shown.get().then(|| {
            view! {
                <div class="setting-row row dep dep-twitch" class:off=move || off.get() id="set-twitch-connect">
                    <span class="lbl" data-i18n="settings.streamer.twitchConnectLabel">
                        {dom::hl_slot(env.query, tr.t("settings.streamer.twitchConnectLabel"))}
                    </span>
                    <span class="hnt" id=STATUS_ID role="status">
                        {dom::hl_slot(env.query, text)}
                    </span>
                    <span class="ctl">{code}{connect}{open}{cancel}{disconnect}</span>
                </div>
            }
        })
    };
    view! { {row} }.into_any()
}

#[cfg(test)]
mod tests {
    use hm_contract::ipc::{TwitchAuthAction as A, TwitchAuthPhase as P, TwitchAuthReply};
    use serde_json::{json, Map, Value};

    use super::*;

    fn reply(ok: bool, phase: P) -> TwitchAuthReply {
        TwitchAuthReply {
            ok,
            phase,
            ..TwitchAuthReply::default()
        }
    }

    fn waiting(code: Option<&str>, expires_in: Option<i64>) -> TwitchAuthReply {
        TwitchAuthReply {
            user_code: code.map(str::to_owned),
            verification_uri: code
                .map(|_| "https://www.twitch.tv/activate?device-code=X".to_owned()),
            expires_in,
            ..reply(true, P::Waiting)
        }
    }

    fn map(v: Value) -> Map<String, Value> {
        match v {
            Value::Object(m) => m,
            _ => Map::new(),
        }
    }

    /// 等待态记代码 / 地址 / 到期时刻；后续回包缺这几位沿用上一份；离开等待清掉。
    #[test]
    fn absorb_keeps_code_while_waiting_and_clears_after() {
        let f = absorb(
            &Flow::default(),
            A::Start,
            &waiting(Some("ABCD-EFGH"), Some(1800)),
            1_000.0,
        );
        assert_eq!(f.phase, P::Waiting);
        assert_eq!(f.user_code.as_deref(), Some("ABCD-EFGH"));
        assert_eq!(f.deadline_ms, Some(1_801_000.0));
        let g = absorb(&f, A::Status, &waiting(None, None), 5_000.0);
        assert_eq!(
            g.user_code.as_deref(),
            Some("ABCD-EFGH"),
            "status 没带代码：沿用"
        );
        assert_eq!(g.deadline_ms, Some(1_801_000.0), "没带秒数：到期时刻不动");
        let done = absorb(&g, A::Status, &reply(true, P::Success), 9_000.0);
        assert_eq!(
            (done.user_code, done.deadline_ms),
            (None, None),
            "离开等待清掉"
        );
    }

    /// `start` 没办成一律按失败；原因码只在失败阶段留着。
    #[test]
    fn absorb_treats_failed_start_as_error() {
        let r = TwitchAuthReply {
            error: Some("no-client-id".to_owned()),
            ..reply(false, P::Idle)
        };
        let f = absorb(&Flow::default(), A::Start, &r, 0.0);
        assert_eq!(
            (f.phase, f.error.as_deref()),
            (P::Error, Some("no-client-id"))
        );
        assert_eq!(show_of(&f, false, 0.0), Show::NoClientId);
        // R12：被顶掉的那次 start（宿主回 not-waiting，阶段 / 代码是新一轮的）按失败显示，短因是「被取代」而非「原因不明」
        let superseded = TwitchAuthReply {
            ok: false,
            error: Some("not-waiting".to_owned()),
            ..waiting(Some("NEW-CODE"), Some(1800))
        };
        let s = absorb(&Flow::default(), A::Start, &superseded, 0.0);
        assert_eq!(show_of(&s, false, 0.0), Show::Failed);
        assert_eq!(
            reason_key(s.error.as_deref()),
            "settings.streamer.twitchReasonSuperseded"
        );
        assert_eq!(s.user_code, None, "不接新一轮的代码");
        let open = TwitchAuthReply {
            error: Some("open".to_owned()),
            ..waiting(Some("C"), Some(60))
        };
        let g = absorb(
            &Flow::default(),
            A::Open,
            &TwitchAuthReply { ok: false, ..open },
            0.0,
        );
        assert_eq!(
            (g.phase, g.error.clone()),
            (P::Waiting, None),
            "open 没开成：阶段照回包、不显示失败"
        );
        assert_eq!(failed(&g, "ipc").error.as_deref(), Some("ipc"));
    }

    /// 阶段 → 显示态：已连接只认设置里有令牌；本地倒计时到点先显示过期；`no-client-id` 单列。
    #[test]
    fn phase_maps_to_show() {
        let at = |phase, error: Option<&str>| Flow {
            phase,
            error: error.map(str::to_owned),
            deadline_ms: Some(10_000.0),
            ..Flow::default()
        };
        assert_eq!(show_of(&at(P::Idle, None), false, 0.0), Show::Hint);
        assert_eq!(show_of(&at(P::Idle, None), true, 0.0), Show::Connected);
        assert_eq!(show_of(&at(P::Success, None), true, 0.0), Show::Connected);
        assert_eq!(
            show_of(&at(P::Success, None), false, 0.0),
            Show::Hint,
            "令牌被清掉不算已连接"
        );
        assert_eq!(
            show_of(&at(P::Waiting, None), false, 9_999.0),
            Show::Waiting
        );
        assert_eq!(
            show_of(&at(P::Waiting, None), false, 10_000.0),
            Show::Expired
        );
        assert_eq!(show_of(&at(P::Expired, None), true, 0.0), Show::Expired);
        assert_eq!(show_of(&at(P::Denied, None), false, 0.0), Show::Denied);
        assert_eq!(
            show_of(&at(P::Error, Some("network")), false, 0.0),
            Show::Failed
        );
        assert_eq!(
            show_of(&at(P::Error, Some("no-client-id")), true, 0.0),
            Show::NoClientId
        );
        assert_eq!(
            show_of(&at(P::Error, Some("refresh-lost")), true, 0.0),
            Show::RefreshLost,
            "续期记录没存下：仍连着，但要提示到期会掉线"
        );
        assert_eq!(
            show_of(&at(P::Error, Some("refresh-lost")), false, 0.0),
            Show::Hint,
            "令牌已被手工清掉：这条故障不再相干"
        );
        // R6：续期被撤销后宿主清了令牌，不能再落到「没令牌 → 一句说明」，要明说授权已失效
        assert_eq!(
            show_of(&at(P::Error, Some("revoked")), false, 0.0),
            Show::Revoked
        );
        assert_eq!(
            show_of(&at(P::Error, Some("revoked")), true, 0.0),
            Show::Revoked,
            "令牌没清掉也不显示已连接"
        );
    }

    /// 按钮：等待中只露代码 / 打开 / 取消；有令牌才露断开；没配应用 ID 不露连接。
    #[test]
    fn buttons_follow_show() {
        let b = buttons_of(Show::Hint, false);
        assert_eq!(
            (b.connect, b.waiting, b.disconnect),
            (Some(CONNECT_KEY), false, false)
        );
        let b = buttons_of(Show::Waiting, true);
        assert_eq!((b.connect, b.waiting, b.disconnect), (None, true, false));
        let b = buttons_of(Show::Connected, true);
        assert_eq!(b.connect, Some("settings.streamer.twitchConnectAgain"));
        assert!(b.disconnect && !b.waiting);
        let b = buttons_of(Show::NoClientId, true);
        assert_eq!((b.connect, b.disconnect), (None, true));
        assert_eq!(
            buttons_of(Show::Denied, false).connect,
            Some("settings.streamer.twitchConnectAgain")
        );
        let b = buttons_of(Show::Revoked, false);
        assert_eq!(
            (b.connect, b.waiting, b.disconnect),
            (Some("settings.streamer.twitchConnectAgain"), false, false)
        );
        let b = buttons_of(Show::RefreshLost, true);
        assert_eq!(
            (b.connect, b.waiting, b.disconnect),
            (Some("settings.streamer.twitchConnectAgain"), false, true)
        );
    }

    /// r15d d-twitch：块只在宿主回包明说配了应用 ID 时露出。还没回过（缺省快照）、回包标未配置、旧宿主没这一位都不露；
    /// 配了才露；之后的失败信封 / 桥失败沿用上一份的判断，下一份回包说没配就收起。
    #[test]
    fn connect_block_shows_only_when_host_has_a_client_id() {
        assert!(!connect_shown(&Flow::default()), "还没回过：不露");
        let unconfigured = absorb(&Flow::default(), A::Status, &reply(true, P::Idle), 0.0);
        assert!(!connect_shown(&unconfigured), "未配置：不露");
        let legacy: TwitchAuthReply =
            serde_json::from_value(json!({ "ok": true, "phase": "idle", "autoRefresh": false }))
                .expect("旧宿主回包");
        assert!(
            !connect_shown(&absorb(&Flow::default(), A::Status, &legacy, 0.0)),
            "旧宿主没这一位：按未配置"
        );
        let configured = TwitchAuthReply {
            client_id_configured: true,
            ..reply(true, P::Idle)
        };
        let f = absorb(&unconfigured, A::Status, &configured, 0.0);
        assert!(connect_shown(&f), "已配置：露出");
        assert!(connect_shown(&failed(&f, "ipc")), "桥失败沿用上一份");
        assert!(
            !connect_shown(&failed(&unconfigured, "ipc")),
            "没配过的桥失败仍不露"
        );
        let started = TwitchAuthReply {
            client_id_configured: true,
            ..waiting(Some("ABCD"), Some(60))
        };
        assert!(connect_shown(&absorb(&f, A::Start, &started, 0.0)));
        assert!(
            !connect_shown(&absorb(&f, A::Status, &reply(true, P::Idle), 0.0)),
            "下一份回包说没配：收起"
        );
    }

    /// 倒计时向上取整、到期为 0；轮询在等待且没过宽限时续。
    #[test]
    fn countdown_and_polling() {
        assert_eq!(minutes_left(1_800_000.0, 0.0), 30);
        assert_eq!(minutes_left(60_001.0, 0.0), 2);
        assert_eq!(minutes_left(1.0, 0.0), 1);
        assert_eq!(minutes_left(0.0, 5.0), 0);
        let f = Flow {
            phase: P::Waiting,
            deadline_ms: Some(10_000.0),
            ..Flow::default()
        };
        assert!(keep_polling(&f, 10_000.0 + GRACE_MS - 1.0));
        assert!(!keep_polling(&f, 10_000.0 + GRACE_MS));
        assert!(keep_polling(
            &Flow {
                deadline_ms: None,
                ..f.clone()
            },
            1e12
        ));
        assert!(!keep_polling(
            &Flow {
                phase: P::Success,
                ..f
            },
            0.0
        ));
    }

    #[test]
    fn uri_account_token_and_refusals() {
        assert_eq!(
            display_uri("https://www.twitch.tv/activate?public=true&device-code=X"),
            "www.twitch.tv/activate"
        );
        assert_eq!(
            display_uri("www.twitch.tv/activate"),
            "www.twitch.tv/activate"
        );
        let m = map(json!({ "twitchNick": " ", "twitchChannel": "streamer", "twitchOauth": "" }));
        assert_eq!(account_of(&m), "streamer", "登录名空白退频道名");
        assert!(!has_token(&m));
        assert_eq!(account_of(&Map::new()), "—");
        assert!(has_token(&map(json!({ "twitchOauth": "••••••" }))));
        assert_eq!(refusal_key(A::Start, Some("network")), None);
        assert_eq!(refusal_key(A::Cancel, Some("not-waiting")), None);
        assert_eq!(
            refusal_key(A::Open, Some("not-waiting")),
            Some(NOT_WAITING_KEY)
        );
        assert_eq!(
            refusal_key(A::Open, Some("open")),
            Some("settings.streamer.twitchConnectOpenFailed")
        );
        assert_eq!(
            refusal_key(A::Disconnect, Some("secret")),
            Some("settings.streamer.twitchConnectActionFailed")
        );
    }

    /// R12：原因码换成短因键；认不出的（空码、失败信封码、新码）给通用句。两种语言都有这些键，失败句与动作失败句填进
    /// 短因后不留占位符。
    #[test]
    fn reason_codes_map_to_short_sentences() {
        let known = [
            ("network", "settings.streamer.twitchReasonNetwork"),
            ("http", "settings.streamer.twitchReasonHttp"),
            ("bad-reply", "settings.streamer.twitchReasonBadReply"),
            ("write", "settings.streamer.twitchReasonWrite"),
            ("secret", "settings.streamer.twitchReasonSecret"),
            ("ipc", "settings.streamer.twitchReasonIpc"),
            ("not-waiting", "settings.streamer.twitchReasonSuperseded"),
        ];
        for (code, key) in known {
            assert_eq!(reason_key(Some(code)), key, "{code}");
        }
        for code in [
            None,
            Some(""),
            Some("forbidden"),
            Some("invalid"),
            Some("新码"),
        ] {
            assert_eq!(
                reason_key(code),
                "settings.streamer.twitchReasonUnknown",
                "{code:?}"
            );
        }
        for (lang, raw) in [
            ("zh-CN", include_str!("../../../../../locales/zh-CN.json")),
            ("en-US", include_str!("../../../../../locales/en-US.json")),
        ] {
            let dict: std::collections::HashMap<String, String> =
                serde_json::from_str(raw).expect("字典");
            let dict = crate::i18n::I18n::new(lang.to_owned(), dict);
            for code in [
                Some("network"),
                Some("bad-reply"),
                Some("ipc"),
                Some("not-waiting"),
                None,
            ] {
                let key = reason_key(code);
                assert!(dict.has(key), "{lang} 缺 {key}");
                let reason = dict.text(key);
                for template in [
                    "settings.streamer.twitchConnectFailed",
                    "settings.streamer.twitchConnectActionFailed",
                ] {
                    let text = dict.format(template, &[("reason", reason.as_str())]);
                    assert!(text.contains(reason.as_str()), "{lang} {template}：{text}");
                    assert!(!text.contains('{'), "{lang} {template} 留了占位符：{text}");
                }
            }
        }
    }
}
