//! 全局致命兜底（TS `renderer/src/shared/fatal.ts` 的 `bindFatalHandlers` / `showFatalBanner`，R-02 / O-02；
//! 验收登记 NEW-hmui-b1-03，批 3 前置）：
//!
//! - `window` 的 `error` / `unhandledrejection` → 顶部致命横幅「Unexpected error: …」，同时经 `renderer-log`
//!   落主进程日志（EN-07：release 包没有 stderr，渲染层异常只在 devtools 里可见）；
//! - panic：在 `console_error_panic_hook`（控制台打栈）之后再挂一层 hook，把 panic 文本交给同一条横幅；
//! - 入口初始化失败（壳的 `start_frames` 回调）→ [`show_fatal`]`(FatalKind::Init, …)`，与 TS
//!   `main().catch(showFatalBanner)` 同口径。
//!
//! **panic 路径的约束**：hm-ui 两档 profile 都是 `panic = "abort"`，hook 返回后 wasm 立刻 trap，实例此后
//! 不能再可靠运行（借用标记、响应式图都停在半途）。所以 hook 里只做**同步**的 DOM 写入和一次**同步发出**
//! 的 invoke：不 spawn、不 await、不读信号、RefCell 只用 `try_borrow`（借用冲突时退回英文文案，不再 panic）。
//! `renderer-log` 的 Promise 交给 JS 内建 `Boolean` 收尾（[`crate::bridge::invoke_detached`]），落定时不回 wasm；
//! 「关闭」按钮的点击处理是 `classList.toggle.bind(classList, "hidden", true)`——纯 JS 绑定函数，trap 之后也能关。
//! panic 之后再来的 `error`（trap 本身会以 `RuntimeError: unreachable` 冒到 window）不再改写横幅。
//! trap 后整窗停止响应（帧不再更新、按钮全失效；TS 的异常只中断一个回调），所以 panic 横幅在文案后追加一句
//! 「界面已停止响应」，并在「关闭」前加一颗「重新载入」，点击处理是 `location.reload.bind(location)`（同样是纯 JS
//! 绑定函数；r13 w3-parity-fix P2-4）。普通（非 panic）错误的横幅不变。
//!
//! 横幅 DOM / 类名同 TS：页面已有 `#fatal-banner`（主窗壳 / 状态页 PoC 照 `index.html` 渲染的静态节点）就复用，
//! 没有就照 TS `ensureBanner` 造一个（`banner err fatal fatal-banner hidden`、`role="alert"`、图标 + `.txt` 文案 +
//! `.btn.ghost` 关闭钮，最小内联样式经 CSSOM 写——CSP 安全）。文案：字典就绪时用 `fatal.init` / `fatal.unhandled` /
//! `fatal.dismiss`，否则英文回退同 TS；字典由壳在换字典时经 [`remember_dict`] 抄一份进来。
//!
//! **悬浮层分支**（r14 对等审计 a #7 / #8）：悬浮层壳开头调 [`set_overlay_host`] 后，三类错误都改走 TS 悬浮层
//! `overlay.ts` `showFatalBanner` 的口径——左上角一行 `#overlay-fatal`（`role="alert"`，文案 `head: msg`，不造按钮；
//! 样式在 `overlay.css`：`pointer-events: none`，不挡游戏点击），运行期错误（`Unhandled`）8 s 后自动收起，启动失败与
//! panic 常驻；不复用主窗的通栏 `#fatal-banner`（44 px 整宽、不在命中白名单里、锁定时点不到「关闭」）。全屏穿透层
//! panic 时先发一条空矩形的 `overlay-set-ignore`（宿主对空矩形恒穿透），再画提示：trap 之后命中矩形不再上报，
//! 宿主若沿用最后一次的矩形，面板区域会一直吞掉游戏点击。独立面板窗不走穿透，不发。trap 之后观察器 / rAF / 事件回调
//! 仍会重入 wasm，命中矩形的采样与上报都先看 [`panicked`] 早退，免得报出非空矩形盖掉这条（NEW-r14-ovl-shell-01）。
//!
//! **悬浮层 panic 的恢复**（外部审阅 W1）：悬浮层上没有可点的「重新载入」，r15 切换后也没有 TS 回退，panic 一次整层就
//! 冻到重启。所以悬浮层 panic 时 hook 里（trap 之前）先把 `<body>` 下除 `#overlay-fatal` 外的节点全部藏起
//! （[`conceal_overlay`]：过期的牌表 / 计数不能继续挂在游戏画面上），再按退避排一次 `location.reload`
//! （[`schedule_overlay_reload`]）：重载函数是 `location.reload.bind(location)` 交给 `setTimeout`——纯 JS 绑定函数，
//! trap 之后由浏览器自己执行、不回 wasm；CSP 没有 `unsafe-eval`，不用 `eval` / `new Function` / 字符串 setTimeout。
//! 退避记账在 sessionStorage（同窗口重载后还在；不可用时退到 `window.name`，按首次起算）：5 分钟内第 1 / 2 / 3 次分别等 1 s / 5 s / 30 s，再多就不重载，
//! 致命行第二行改写「已停止自动恢复，请重启 HearthMate」（[`plan_overlay_reload`] / [`overlay_recovery_text`]）。
//!
//! **主窗 panic 的自动恢复**（外部审阅 UI14）：主窗复用同一套退避（[`auto_reload_main`]），账记在另一个键
//! [`MAIN_RELOAD_KEY`]，两窗不互相计数。横幅文案后接一句倒计时，「重新载入」之后加「取消自动重载」（撤计时、删倒计时句、
//! 删自己，都是纯 JS 绑定函数）。页面上还有看得见的未保存输入（[`MAIN_EDITING_SELECTOR`]）时至少等 15 s，倒计时句提醒先
//! 抄走或取消。退避用尽后不再排，横幅停在原样，手动「重新载入」照旧。

use std::cell::{Cell, RefCell};

use js_sys::{Array, Function, Object, Reflect};
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

use crate::i18n::I18n;

/// 单条上报的长度上限（同 TS `RENDERER_LOG_MAX_CHARS`；主进程另有截断）。
pub const RENDERER_LOG_MAX_CHARS: usize = 4000;
/// 错误原文展示的长度上限（同 TS `errorText(err)` 的缺省 `max = 200`；横幅与状态页的失败 toast 共用）。
pub(crate) const DETAIL_MAX_CHARS: usize = 200;
const SVG_NS: &str = "http://www.w3.org/2000/svg";
/// 动态造的横幅在没有对应 CSS 的窗口里也要可见：最小内联样式（与 TS `ensureBanner` 逐字相同）。
const FALLBACK_CSS: &str =
    "position:fixed;top:0;left:0;right:0;z-index:var(--z-fatal,1100);display:flex;\
align-items:center;gap:12px;min-height:44px;padding:0 16px;\
background:var(--hm-err-soft,rgba(120,24,32,.94));color:var(--hm-err-text,#fff);\
border-bottom:1px solid var(--hm-err-line,transparent);\
font:13px/1.4 var(--hm-font,sans-serif)";

/// 致命错误的来源。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FatalKind {
    /// 入口初始化失败（TS `'init'`）
    Init,
    /// 未处理的 Promise 拒绝 / 未捕获异常（TS `'unhandled'`）
    Unhandled,
    /// Rust panic（横幅文案同 `Unhandled`；日志里单独标出）
    Panic,
}

impl FatalKind {
    /// 日志里的种类名（TS `reportRendererError(`[renderer] ${kind}`, …)`）。
    pub fn label(self) -> &'static str {
        match self {
            Self::Init => "init",
            Self::Unhandled => "unhandled",
            Self::Panic => "panic",
        }
    }
}

/// 悬浮层致命行的 id（TS `overlay.ts` `showFatalBanner`；样式 `overlay.css` `#overlay-fatal`）。
const OVERLAY_FATAL_ID: &str = "overlay-fatal";
/// 运行期错误提示的自动收起（TS `setTimeout(…, 8000)`：「不长期挡住游戏画面」）。
const OVERLAY_HIDE_MS: i32 = 8000;

/// panic 后自动重载的退避（W1）：本窗口统计窗内第 1 / 2 / 3 次分别等 1 s / 5 s / 30 s，再有就不重载。
const OVERLAY_RELOAD_BACKOFF_MS: [u32; 3] = [1_000, 5_000, 30_000];
/// 自动重载的统计窗（W1）：只数最近 5 分钟内的。账里是整数毫秒（不链 Rust 浮点格式化 / 解析，体积规约 W-7）。
const OVERLAY_RELOAD_WINDOW_MS: u64 = 300_000;
/// 自动重载的记账（W1）：sessionStorage 键，值是统计窗内各次重载的时刻（epoch ms 整数，逗号分隔）。sessionStorage
/// 跟着窗口走：同窗口 `location.reload` 之后还在，重启应用 / 宿主重建窗口后清零。键名不带点（不像文案键）。
const OVERLAY_RELOAD_KEY: &str = "hmOverlayPanicReloads";
/// sessionStorage 不可用时的退路（W1）：账改记在 `window.name`（同一窗口重载后也在），前缀是键名加 `=`；不带这个
/// 前缀的 name 不是我们的，当空账。
const OVERLAY_RELOAD_NAME_PREFIX: &str = "hmOverlayPanicReloads=";
/// panic 时要藏的节点（W1）：`<body>` 下除致命行以外的全部子节点（面板、校准区、主播遮罩、大图、tooltip）。
const OVERLAY_CONCEAL_SELECTOR: &str = "body > :not(#overlay-fatal)";

/// 主窗 panic 后自动重载的记账（UI14）：退避与统计窗同悬浮层，键分开——两窗各数各的，不互相占档。
const MAIN_RELOAD_KEY: &str = "hmMainPanicReloads";
/// 主窗记账的 `window.name` 退路前缀（UI14，同 [`OVERLAY_RELOAD_NAME_PREFIX`]）。
const MAIN_RELOAD_NAME_PREFIX: &str = "hmMainPanicReloads=";
/// 主窗「编辑中」时自动重载至少等这么久（UI14）：留出点「取消自动重载」、把没存的输入抄走的时间。
const MAIN_EDIT_GRACE_MS: u32 = 15_000;
/// 主窗「编辑中」（UI14）：页面上还看得见、一重载就丢的输入。trap 之后读不了信号，只看 DOM（同步 `querySelector`，
/// 不派发事件）：卡组 / 对手卡组导入框、卡组库新增表单里打了字（`:placeholder-shown` 不成立）；卡组库行内编辑展开着；
/// 组卡器草稿非空；有打开着的对话框；焦点停在可输入的框里。设置页逐项即存，只按焦点算。
const MAIN_EDITING_SELECTOR: &str = "#deck-import:not(:placeholder-shown),\
#opp-deck-import:not(:placeholder-shown),#decklib-form [placeholder]:not(:placeholder-shown),\
.decklib-edit-form,#builder-list>*,dialog[open],textarea:focus:not([readonly]),\
input:focus:not([type=checkbox]):not([type=radio]):not([type=range])";

/// 悬浮层模式（[`set_overlay_host`]）。悬浮层专属代码走函数指针、只经 [`set_overlay_host`] 装进来：主窗包不调它，
/// 这几段（含 W1 的藏内容与自动重载）不在主窗包的调用图里，链接期剥掉（同 `card_zoom` 的 `OPS` 做法）。
#[derive(Clone, Copy)]
struct OverlayFatal {
    /// 全屏穿透层（非独立面板窗）：panic 时要先放开宿主的命中矩形
    click_through: bool,
    /// 画悬浮层致命行（[`overlay_line`]；panic 时顺带排自动重载）
    paint: fn(&I18n, FatalKind, &str),
    /// 放开命中矩形（[`release_click_through`]）
    release: fn(),
    /// panic 时藏起悬浮层内容（[`conceal_overlay`]，W1）
    conceal: fn(),
}

thread_local! {
    static INSTALLED: Cell<bool> = const { Cell::new(false) };
    /// 已经因 panic 挂过横幅：之后的 `error`（多半就是 trap 冒出来的 `unreachable`）不再改写它
    static PANICKED: Cell<bool> = const { Cell::new(false) };
    /// 壳最近一次的字典快照（[`remember_dict`]）
    static DICT: RefCell<Option<I18n>> = const { RefCell::new(None) };
    /// 悬浮层模式：`None` = 主窗 / 状态页（通栏 `#fatal-banner`）
    static OVERLAY: Cell<Option<OverlayFatal>> = const { Cell::new(None) };
    /// `#overlay-fatal` 的自动收起计时：(setTimeout 句柄, 到点时刻 epoch ms)。句柄存 JS 原样的 id（[`crate::timers`]，
    /// 不经 i32）；到点时刻用来判断句柄是否还活着（回调是纯 JS 绑定函数，到点后不回 wasm 清这一格）
    static OVERLAY_HIDE_TIMER: Cell<Option<(crate::timers::Timer, f64)>> = const { Cell::new(None) };
}

/// 本实例已经 panic 过（[`on_panic`] 第一步置位；TLS 不可用按已 panic）。悬浮层命中矩形的采样与上报据此早退
/// （`overlay/hit.rs`、`overlay/host.rs` `report_ignore`）；panic 那条空矩形走 [`release_click_through`] 直发，不经这道门。
pub(crate) fn panicked() -> bool {
    PANICKED.try_with(Cell::get).unwrap_or(true)
}

/// 单测：把本线程标成已 panic（libtest 每个用例一条线程，互不串）。
#[cfg(test)]
pub(crate) fn mark_panicked() {
    PANICKED.with(|p| p.set(true));
}

/* ───────────────────────── 纯函数（原生单测） ───────────────────────── */

/// 错误原文的展示形（TS `errorText` 的后半段）：空白折成一个空格、去首尾；空串写 `Unknown error`；
/// 超过 `max` 个字符截成 `max − 1` 个 + `…`（TS 按 UTF-16 码元计，这里按字符计）。
pub fn error_text(raw: &str, max: usize) -> String {
    let text = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.is_empty() {
        return "Unknown error".to_owned();
    }
    if text.chars().count() <= max {
        return text;
    }
    let mut cut: String = text.chars().take(max.saturating_sub(1)).collect();
    cut.push('…');
    cut
}

/// 横幅文案（TS `showFatalBanner` 的两档 `fmtOr`）：字典有键用译文，没有就用英文回退。
pub fn banner_text(dict: &I18n, kind: FatalKind, detail: &str) -> String {
    let vars = [("err", detail)];
    match kind {
        FatalKind::Init => dict.format_or(
            "fatal.init",
            "HearthMate failed to initialize: {err}",
            &vars,
        ),
        FatalKind::Unhandled | FatalKind::Panic => {
            dict.format_or("fatal.unhandled", "Unexpected error: {err}", &vars)
        }
    }
}

/// 悬浮层致命行文案（TS `overlay.ts` `showFatalBanner`：`${head}: ${msg}`，`head` 走 `tOr` 两档）。panic 用运行期那档
/// （TS 没有 panic）；不追加主窗那句「请重新载入」——悬浮层上没有可点的按钮。
fn overlay_fatal_text(dict: &I18n, kind: FatalKind, detail: &str) -> String {
    let head = match kind {
        FatalKind::Init => dict.text_or("overlay.fatalBoot", "HearthMate overlay failed to start"),
        FatalKind::Unhandled | FatalKind::Panic => {
            dict.text_or("overlay.fatalUnhandled", "HearthMate overlay error")
        }
    };
    format!("{head}: {detail}")
}

/// 悬浮层致命行要不要到点收起（TS：启动失败常驻、运行期偶发错误几秒后收起）。panic 之后界面已冻住，常驻。
fn overlay_auto_hide(kind: FatalKind) -> bool {
    kind == FatalKind::Unhandled
}

/// 上一只收起计时还没到点（到点后句柄已失效，不再 `clearTimeout`，免得误清别人复用的句柄）。
fn hide_timer_live(due_ms: f64, now_ms: f64) -> bool {
    now_ms < due_ms
}

/// panic 横幅追加的一句与「重新载入」钮的文案（P2-4）。字典里没有这两个键（panic 早于首个字典、借用冲突退回空字典、
/// 首帧前的启动字典）时用内置双语，英文在前、中文在后。
fn panic_texts(dict: &I18n) -> (String, String) {
    (
        dict.text_or(
            "fatal.stalled",
            "The interface has stopped responding; reload to continue. 界面已停止响应，请重新载入。",
        ),
        dict.text_or("fatal.reload", "Reload · 重新载入"),
    )
}

/// 账里的一个时刻（W1）：只认纯十进制数字（手写，不链 Rust 的数字解析，W-7）；空串、负号、小数点、溢出都不认。
fn ledger_ms(s: &str) -> Option<u64> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    s.bytes().try_fold(0_u64, |acc, b| {
        let digit = b.wrapping_sub(b'0');
        if digit > 9 {
            return None;
        }
        acc.checked_mul(10)?.checked_add(u64::from(digit))
    })
}

/// 本窗口记账里还在统计窗内的重载时刻（W1）：解不出的数丢掉；离现在超过统计窗的丢掉——两个方向都算，时钟回拨后
/// 「未来」很远的旧账也丢，免得一次回拨把自动重载封死。重复的时刻只算一次：两份账（sessionStorage / `window.name`）
/// 合起来读时同一次重载可能两边都有，而两次重载之间至少隔 1 s，不会撞在同一毫秒。
fn recent_reloads(ledger: &str, now_ms: u64) -> Vec<u64> {
    let mut recent = Vec::new();
    for t in ledger.split(',').filter_map(ledger_ms) {
        if t.abs_diff(now_ms) < OVERLAY_RELOAD_WINDOW_MS && !recent.contains(&t) {
            recent.push(t);
        }
    }
    recent
}

/// 这次 panic 要不要自动重载（W1，纯函数）：统计窗内已重载 n 次，n 还在档内就按第 n 档等待，并把这次记进账；
/// 满档返回 `None`（不再重载，致命行常驻）。返回 (等待毫秒, 写回的新账)。整数格式化与包内其他整数共用一份实现。
fn plan_overlay_reload(ledger: &str, now_ms: u64) -> Option<(u32, String)> {
    let mut recent = recent_reloads(ledger, now_ms);
    let delay = *OVERLAY_RELOAD_BACKOFF_MS.get(recent.len())?;
    recent.push(now_ms);
    let next = recent
        .iter()
        .map(u64::to_string)
        .collect::<Vec<_>>()
        .join(",");
    Some((delay, next))
}

/// 主窗这次 panic 的重载计划（UI14，纯函数）：退避与记账同 [`plan_overlay_reload`]；「编辑中」时至少等
/// [`MAIN_EDIT_GRACE_MS`]。满档照样不重载（编辑中也不放宽次数）。
fn plan_main_reload(ledger: &str, now_ms: u64, editing: bool) -> Option<(u32, String)> {
    let (delay, next) = plan_overlay_reload(ledger, now_ms)?;
    let floor = if editing { MAIN_EDIT_GRACE_MS } else { 0 };
    Some((delay.max(floor), next))
}

/// 这次 panic 用的账（W1，纯函数）：sessionStorage 里的（`stored`；不可用 / `getItem` 抛异常是 `None`，没记过账是
/// 空串）与 `window.name` 里带 [`OVERLAY_RELOAD_NAME_PREFIX`] 的拼在一起（重复的由 [`recent_reloads`] 去掉）。
/// 写账时 sessionStorage 写不进去才退到 `window.name`，所以「读得到、写不进」时次数也照样累计。两边都没有就是空账——
/// 按首次处理，不因记不了账就把第一次 panic 说成「反复出错」。
/// `prefix` 是本窗口账在 `window.name` 里的前缀（悬浮层 / 主窗各一个，UI14）。
fn pick_ledger(stored: Option<String>, name: Option<String>, prefix: &str) -> String {
    let mut ledger = stored.unwrap_or_default();
    if let Some(rest) = name.as_deref().and_then(|n| n.strip_prefix(prefix)) {
        ledger.push(',');
        ledger.push_str(rest);
    }
    ledger
}

/// 悬浮层 panic 致命行的第二行（W1）：排了重载写「n 秒后自动重新载入」，放弃了写怎么手动恢复。字典里没有这两个键
/// （panic 早于首个字典、借用冲突退回空字典）时用内置双语，英文在前、中文在后（同 [`panic_texts`]）。托盘的「悬浮层」
/// 开关只改设置、不重建窗口，冻住的页面不会因它恢复，所以只说重启应用。r15 R11：托盘可关（`trayResident`），
/// 退出路径不能只靠托盘——没有托盘时关主窗即退出（`main_window_close_should_hide` 看托盘在不在），再兜底任务管理器。
fn overlay_recovery_text(dict: &I18n, delay_ms: Option<u32>) -> String {
    match delay_ms {
        Some(ms) => {
            let sec = (ms / 1000).max(1).to_string();
            dict.format_or(
                "overlay.fatalReloading",
                "Recovering: reloading the overlay in {sec} s… · 正在自动恢复：{sec} 秒后重新载入悬浮层…",
                &[("sec", sec.as_str())],
            )
        }
        None => dict.text_or(
            "overlay.fatalStopped",
            "The overlay kept failing, so automatic recovery has stopped. Restart HearthMate: right-click the \
tray icon and choose Quit; if there is no tray icon, close the main window to quit (if the main window is not \
open, end the HearthMate process in Task Manager), then open it again. 悬浮层反复出错，已停止自动恢复。请重启 \
HearthMate：右键托盘图标选「退出」；没有托盘图标时关闭主窗即可退出（主窗不在时可在任务管理器里结束 HearthMate \
进程），再重新打开。",
        ),
    }
}

/// 主窗 panic 横幅的倒计时句（UI14）：静态秒数（trap 之后不能逐秒刷新）；「编辑中」时提醒先抄走没存的输入或取消。
/// 字典里没有这两个键时用内置双语（同 [`panic_texts`]）。
fn main_reload_text(dict: &I18n, delay_ms: u32, editing: bool) -> String {
    let sec = (delay_ms / 1000).max(1).to_string();
    let vars = [("sec", sec.as_str())];
    if editing {
        dict.format_or(
            "fatal.autoReloadEditing",
            "Reloading in {sec} s; unsaved input will be lost, so copy it first or cancel. \
{sec} 秒后自动重新载入，未保存的输入会丢失，请先复制或取消。",
            &vars,
        )
    } else {
        dict.format_or(
            "fatal.autoReload",
            "Reloading in {sec} s. {sec} 秒后自动重新载入。",
            &vars,
        )
    }
}

/// 一条异常的上报正文（TS `rendererLogText`）：`[hm-ui] <种类>: <正文>`，截到 [`RENDERER_LOG_MAX_CHARS`]。
pub fn log_text(kind: FatalKind, body: &str) -> String {
    format!("[hm-ui] {}: {body}", kind.label())
        .chars()
        .take(RENDERER_LOG_MAX_CHARS)
        .collect()
}

/// panic 载荷里的消息（`panic!("…")` 是 `&str`，带格式参数的是 `String`）。
fn panic_message(payload: &(dyn std::any::Any + Send)) -> String {
    if let Some(s) = payload.downcast_ref::<&str>() {
        (*s).to_owned()
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s.clone()
    } else {
        "panic".to_owned()
    }
}

/* ───────────────────────── 字典 ───────────────────────── */

/// 壳在换字典时抄一份进来（`Effect` 里调，随字典重跑）；致命路径只读、不订阅。
pub fn remember_dict(dict: I18n) {
    DICT.with(|d| {
        if let Ok(mut slot) = d.try_borrow_mut() {
            *slot = Some(dict);
        }
    });
}

/// 当前字典快照；没有 / 借用冲突（panic 正好发生在写字典途中）时用空字典 → 全部英文回退。
fn dict_snapshot() -> I18n {
    DICT.try_with(|d| d.try_borrow().ok().and_then(|slot| slot.clone()))
        .ok()
        .flatten()
        .unwrap_or_default()
}

/* ───────────────────────── 横幅 ───────────────────────── */

fn svg_icon(doc: &web_sys::Document, name: &str, class: &str) -> Option<web_sys::Element> {
    let svg = doc.create_element_ns(Some(SVG_NS), "svg").ok()?;
    svg.set_attribute("class", class).ok()?;
    svg.set_attribute("aria-hidden", "true").ok()?;
    let use_el = doc.create_element_ns(Some(SVG_NS), "use").ok()?;
    use_el.set_attribute("href", &format!("#{name}")).ok()?;
    svg.append_child(&use_el).ok()?;
    Some(svg)
}

/// `target[method].bind(target, ...args)`：纯 JS 绑定函数。挂到按钮的 `onclick` 后点击不经 wasm，trap 之后照样能用。
fn js_bound(target: &JsValue, method: &str, args: &[JsValue]) -> Option<Function> {
    let func = Reflect::get(target, &JsValue::from_str(method)).ok()?;
    let bind: Function = Reflect::get(&func, &JsValue::from_str("bind"))
        .ok()?
        .dyn_into()
        .ok()?;
    let list = Array::new();
    list.push(target);
    for arg in args {
        list.push(arg);
    }
    Reflect::apply(&bind, &func, &list)
        .ok()?
        .dyn_into::<Function>()
        .ok()
}

/// 「关闭」：`banner.classList.toggle.bind(banner.classList, "hidden", true)` 挂到按钮的 `onclick`
/// （纯 JS 绑定函数，trap 之后也能关；属性赋值天然幂等，重复挂不会叠监听）。
fn bind_dismiss(button: &web_sys::Element, banner: &web_sys::Element) {
    let Some(button) = button.dyn_ref::<web_sys::HtmlElement>() else {
        return;
    };
    let list: JsValue = banner.class_list().into();
    let args = [JsValue::from_str("hidden"), JsValue::TRUE];
    if let Some(hide) = js_bound(&list, "toggle", &args) {
        button.set_onclick(Some(&hide));
    }
}

/// panic 横幅的「重新载入」（P2-4）：`.btn.secondary`（同更新横幅的动作钮）+ 刷新图标 + 文案，点击处理是
/// `location.reload.bind(location)`。`margin-left: auto` 经 CSSOM 写，把它和「关闭」并到右侧（主窗 `.fatal-banner`
/// 是 `justify-content: space-between`，三个子节点时它会落在正中）。
fn reload_button(doc: &web_sys::Document, label: &str) -> Option<web_sys::Element> {
    let button = doc.create_element("button").ok()?;
    button.set_attribute("type", "button").ok()?;
    button.set_id("fatal-banner-reload");
    button.set_class_name("btn secondary");
    let icon = svg_icon(doc, "i-refresh", "ic")?;
    let text = doc.create_element("span").ok()?;
    text.set_text_content(Some(label));
    button.append_child(&icon).ok()?;
    button.append_child(&text).ok()?;
    let html = button.dyn_ref::<web_sys::HtmlElement>()?;
    let _margin = html.style().set_property("margin-left", "auto");
    let location: JsValue = web_sys::window()?.location().into();
    html.set_onclick(Some(&js_bound(&location, "reload", &[])?));
    Some(button)
}

/// 「重新载入」插在「关闭」之前（已经有就不再加：每个实例只 panic 一次，这里只是防御）。
fn add_reload(doc: &web_sys::Document, banner: &web_sys::Element, label: &str) {
    if doc.get_element_by_id("fatal-banner-reload").is_some() {
        return;
    }
    let Some(button) = reload_button(doc, label) else {
        return;
    };
    let dismiss = doc.get_element_by_id("fatal-banner-dismiss");
    if banner.insert_before(&button, dismiss.as_deref()).is_err() {
        let _appended = banner.append_child(&button);
    }
}

/// 横幅两个节点：外框与文案槽。
struct BannerNodes {
    banner: web_sys::Element,
    text: web_sys::Element,
}

/// 复用页面里的 `#fatal-banner`，没有就照 TS `ensureBanner` 造一个插到 `<body>` 最前。
fn ensure_banner(doc: &web_sys::Document, dismiss_label: &str) -> Option<BannerNodes> {
    if let (Some(banner), Some(text)) = (
        doc.get_element_by_id("fatal-banner"),
        doc.get_element_by_id("fatal-banner-text"),
    ) {
        if let Some(button) = doc.get_element_by_id("fatal-banner-dismiss") {
            bind_dismiss(&button, &banner);
        }
        return Some(BannerNodes { banner, text });
    }
    let banner = doc.create_element("div").ok()?;
    banner.set_id("fatal-banner");
    // 两窗共用的横幅 .banner + 状态类 .err（tokens.css）；旧类名 .fatal-banner 保留（各窗口 CSS 与测试都认它）
    banner.set_class_name("banner err fatal fatal-banner hidden");
    banner.set_attribute("role", "alert").ok()?;
    if let Some(html) = banner.dyn_ref::<web_sys::HtmlElement>() {
        html.style().set_css_text(FALLBACK_CSS);
    }
    let icon = svg_icon(doc, "i-err-f", "ic lg f")?;
    let text = doc.create_element("span").ok()?;
    text.set_id("fatal-banner-text");
    text.set_class_name("txt");
    let button = doc.create_element("button").ok()?;
    button.set_attribute("type", "button").ok()?;
    button.set_id("fatal-banner-dismiss");
    button.set_class_name("btn ghost");
    // 文案槽结构与 index.html 一致：图标是兄弟 <svg>，文案在内层 <span>（§2.4 按钮结构）
    let close = svg_icon(doc, "i-close", "ic")?;
    let label = doc.create_element("span").ok()?;
    label.set_text_content(Some(dismiss_label));
    button.append_child(&close).ok()?;
    button.append_child(&label).ok()?;
    banner.append_child(&icon).ok()?;
    banner.append_child(&text).ok()?;
    banner.append_child(&button).ok()?;
    doc.body()?.prepend_with_node_1(&banner).ok()?;
    bind_dismiss(&button, &banner);
    Some(BannerNodes { banner, text })
}

/// 写横幅（同步，只碰 DOM）：重复调用覆盖为最新一条。`reload_label` 有值（panic）时加「重新载入」。
fn paint_banner(text: &str, dismiss_label: &str, reload_label: Option<&str>) {
    let Some(doc) = web_sys::window().and_then(|w| w.document()) else {
        return;
    };
    let Some(nodes) = ensure_banner(&doc, dismiss_label) else {
        return;
    };
    nodes.text.set_text_content(Some(text));
    if let Some(label) = reload_label {
        add_reload(&doc, &nodes.banner, label);
    }
    let _shown = nodes.banner.class_list().remove_1("hidden");
    // .hidden 由各窗口 CSS 定义；动态造的横幅清掉内联 display 兜底（同 TS `style.display = ''`）
    if let Some(html) = nodes.banner.dyn_ref::<web_sys::HtmlElement>() {
        let _cleared = html.style().set_property("display", "");
    }
}

/* ───────────────────────── 悬浮层分支 ───────────────────────── */

/// 悬浮层壳挂载前登记（`overlay::page` 开头调一次）：之后的致命错误走 `#overlay-fatal` 一行。
/// `click_through` = 全屏穿透层（独立面板窗为 false：不走穿透，panic 时不发空矩形）。
pub fn set_overlay_host(click_through: bool) {
    let mode = OverlayFatal {
        click_through,
        paint: overlay_line,
        release: release_click_through,
        conceal: conceal_overlay,
    };
    let _set = OVERLAY.try_with(|o| o.set(Some(mode)));
}

/// 悬浮层致命行：文案（[`overlay_fatal_text`]）+ 落 DOM，运行期错误 8 s 收起（审计 a #7）。panic 时（只从
/// [`on_panic`] 来）先按退避排自动重载，第二行写重载倒数或放弃后的手动恢复说明（W1；`#overlay-fatal` 是 `pre-wrap`）。
fn overlay_line(dict: &I18n, kind: FatalKind, detail: &str) {
    let mut text = overlay_fatal_text(dict, kind, detail);
    if kind == FatalKind::Panic {
        text.push('\n');
        text.push_str(&overlay_recovery_text(dict, schedule_overlay_reload()));
    }
    paint_overlay_line(&text, overlay_auto_hide(kind));
}

/// panic 时藏起悬浮层内容（W1；hook 里、trap 之前、画致命行之前调）：trap 之后帧不再更新，过期的牌表 / 计数 / 奥秘
/// 候选不能继续盖在游戏画面上。`<body>` 下除 `#overlay-fatal` 外的子节点一律内联 `display: none !important`——内联
/// `!important` 压得过面板自己的 `display` 规则（`hidden` 属性压不住 `.panel { display: flex }`），整棵子树一起藏。
/// 同步、只写样式，不派发事件；样式变动触发的命中观察器回调重入 wasm 后先看 [`panicked`] 早退。还没造的
/// `#overlay-fatal` 随后追加在 body 末尾，不受影响。
fn conceal_overlay() {
    let Some(doc) = web_sys::window().and_then(|w| w.document()) else {
        return;
    };
    let Ok(nodes) = doc.query_selector_all(OVERLAY_CONCEAL_SELECTOR) else {
        return;
    };
    for i in 0..nodes.length() {
        let Some(node) = nodes.item(i) else {
            continue;
        };
        if let Some(el) = node.dyn_ref::<web_sys::HtmlElement>() {
            let _hidden = el
                .style()
                .set_property_with_priority("display", "none", "important");
        } else if let Some(el) = node.dyn_ref::<web_sys::Element>() {
            // 顶层 SVG 等非 HTML 元素：整条内联样式换掉（页面已冻，不必保留原样式）
            let _hidden = el.set_attribute("style", "display:none !important");
        }
    }
}

/// 悬浮层 panic 的自动重载（W1；只从 [`overlay_line`] 调）：账在 [`OVERLAY_RELOAD_KEY`]。返回等待毫秒。
fn schedule_overlay_reload() -> Option<u32> {
    schedule_reload(
        OVERLAY_RELOAD_KEY,
        OVERLAY_RELOAD_NAME_PREFIX,
        plan_overlay_reload,
    )
    .map(|(delay, _)| delay)
}

/// 按退避排一次 panic 后的自动重载（W1 悬浮层 / UI14 主窗，账各记各的：`key` / `prefix`）。`plan` 给出
/// (等待毫秒, 新账)。返回等待毫秒与计时句柄，`None` = 不再自动重载。
/// - 记账：sessionStorage 的 `key`，经 `Reflect` 取、`getItem` / `setItem` 读写（异常都收成 `Err`，不 panic）。
///   sessionStorage 不可用 / 读写失败时退到 `window.name`（[`pick_ledger`]），按首次起算；两边都写不进去才放弃：
///   记不了账就可能 1 s 一次无限刷；
/// - 重载：`location.reload.bind(location)` 得到的原生绑定函数交给 `setTimeout`——trap 之后由浏览器自己执行，不回
///   wasm（不用 Rust 闭包）；CSP 无 `unsafe-eval`，不用 `eval` / `new Function` / 字符串 setTimeout。
fn schedule_reload(
    key: &str,
    prefix: &str,
    plan: impl FnOnce(&str, u64) -> Option<(u32, String)>,
) -> Option<(u32, crate::timers::Timer)> {
    let win = web_sys::window()?;
    let storage = Reflect::get(win.as_ref(), &JsValue::from_str("sessionStorage"))
        .ok()
        .filter(|s| s.is_object());
    let key = JsValue::from_str(key);
    let stored = storage.as_ref().and_then(|s| {
        crate::bridge::call_js_method(s, "getItem", &Array::of1(&key))
            .ok()
            .map(|v| v.as_string().unwrap_or_default())
    });
    let ledger = pick_ledger(stored, win.name().ok(), prefix);
    // 时刻取整数毫秒（`as` 是饱和截断，不经浮点格式化）
    let (delay, next) = plan(&ledger, js_sys::Date::now() as u64)?;
    let write = Array::of2(&key, &JsValue::from_str(&next));
    let saved = storage
        .as_ref()
        .is_some_and(|s| crate::bridge::call_js_method(s, "setItem", &write).is_ok());
    if !saved {
        let mut name = String::from(prefix);
        name.push_str(&next);
        win.set_name(&name).ok()?;
    }
    let location: JsValue = win.location().into();
    let reload = js_bound(&location, "reload", &[])?;
    let timer = crate::timers::timeout_js(&reload, f64::from(delay)).ok()?;
    Some((delay, timer))
}

/// 主窗 panic 后的自动重载（UI14；hook 里、横幅挂出之后、关框之前调——关框前看「编辑中」才不漏对话框里的输入）：
/// 按退避排一次重载（账在 [`MAIN_RELOAD_KEY`]，与悬浮层分开），横幅文案后接一句倒计时（[`main_reload_text`]），
/// 「关闭」前加「取消自动重载」。取消钮挂三只纯 JS 绑定函数：撤计时（`clearTimeout`）、删倒计时句、删自己——trap
/// 之后照样能点（绑定函数被事件调用时多收的 event 参数这三个方法都不看）。「编辑中」（[`MAIN_EDITING_SELECTOR`]）至少等
/// [`MAIN_EDIT_GRACE_MS`]。退避用尽 / 记不了账就不排，横幅停在原样，只有手动「重新载入」。
fn auto_reload_main(doc: &web_sys::Document, dict: &I18n) {
    let editing = matches!(doc.query_selector(MAIN_EDITING_SELECTOR), Ok(Some(_)));
    let Some((delay, timer)) = schedule_reload(MAIN_RELOAD_KEY, MAIN_RELOAD_NAME_PREFIX, |l, t| {
        plan_main_reload(l, t, editing)
    }) else {
        return;
    };
    let (Some(win), Some(banner), Some(txt)) = (
        web_sys::window(),
        doc.get_element_by_id("fatal-banner"),
        doc.get_element_by_id("fatal-banner-text"),
    ) else {
        return;
    };
    let (Ok(note), Ok(cancel)) = (doc.create_element("span"), doc.create_element("button")) else {
        return;
    };
    let mut sentence = String::from(" ");
    sentence.push_str(&main_reload_text(dict, delay, editing));
    note.set_text_content(Some(&sentence));
    if txt.append_child(&note).is_err() {
        return;
    }
    let _typed = cancel.set_attribute("type", "button");
    cancel.set_id("fatal-banner-cancel-reload");
    cancel.set_class_name("btn ghost");
    cancel.set_text_content(Some(
        &dict.text_or("fatal.cancelReload", "Cancel auto-reload · 取消自动重载"),
    ));
    // 撤不了计时就不给取消钮（点了也拦不住重载）
    let Some(stop) = js_bound(
        win.as_ref(),
        "clearTimeout",
        &[JsValue::from_f64(timer.id())],
    ) else {
        return;
    };
    let handlers = [
        Some(stop),
        js_bound(note.as_ref(), "remove", &[]),
        js_bound(cancel.as_ref(), "remove", &[]),
    ];
    for handler in handlers.iter().flatten() {
        let _bound = cancel.add_event_listener_with_callback("click", handler);
    }
    let dismiss = doc.get_element_by_id("fatal-banner-dismiss");
    if banner.insert_before(&cancel, dismiss.as_deref()).is_err() {
        let _appended = banner.append_child(&cancel);
    }
}

fn overlay_mode() -> Option<OverlayFatal> {
    OVERLAY.try_with(Cell::get).ok().flatten()
}

/// 悬浮层致命行（TS `overlay.ts` `showFatalBanner`，同步、只碰 DOM）：`#overlay-fatal` 没有就造一个追加到 `<body>`
/// 末尾（`role="alert"`），写文案、摘 `hidden`；上一条的收起计时作废；`auto_hide` 时 8 s 后加回 `hidden`——回调是
/// `classList.add.bind(classList, "hidden")` 纯 JS 绑定函数（不回 wasm，panic 路径也安全）。
fn paint_overlay_line(text: &str, auto_hide: bool) {
    let Some(win) = web_sys::window() else {
        return;
    };
    let Some(doc) = win.document() else {
        return;
    };
    let el = match doc.get_element_by_id(OVERLAY_FATAL_ID) {
        Some(el) => el,
        None => {
            let (Ok(el), Some(body)) = (doc.create_element("div"), doc.body()) else {
                return;
            };
            el.set_id(OVERLAY_FATAL_ID);
            let _role = el.set_attribute("role", "alert");
            if body.append_child(&el).is_err() {
                return;
            }
            el
        }
    };
    el.set_text_content(Some(text));
    let _shown = el.class_list().remove_1("hidden");
    let now = js_sys::Date::now();
    if let Some((handle, due)) = OVERLAY_HIDE_TIMER.try_with(Cell::take).ok().flatten() {
        if hide_timer_live(due, now) {
            handle.clear();
        }
    }
    if !auto_hide {
        return;
    }
    let list: JsValue = el.class_list().into();
    let Some(hide) = js_bound(&list, "add", &[JsValue::from_str("hidden")]) else {
        return;
    };
    if let Ok(handle) = crate::timers::timeout_js(&hide, f64::from(OVERLAY_HIDE_MS)) {
        let due = now + f64::from(OVERLAY_HIDE_MS);
        let _armed = OVERLAY_HIDE_TIMER.try_with(|t| t.set(Some((handle, due))));
    }
}

/// panic 时放开全屏穿透层的命中矩形：`overlay-set-ignore { payload: { ignore: true, rects: [] } }`（宿主对空矩形恒
/// 穿透；同 `overlay/host.rs` `report_ignore` 的通道与载荷形状）。同步发出、不等回包、不回 wasm。
fn release_click_through() {
    let payload = Object::new();
    let _ignore = Reflect::set(&payload, &JsValue::from_str("ignore"), &JsValue::TRUE);
    let _rects = Reflect::set(&payload, &JsValue::from_str("rects"), &Array::new());
    let args = Object::new();
    let _payload = Reflect::set(&args, &JsValue::from_str("payload"), &payload);
    let _sent = crate::bridge::invoke_detached("overlay-set-ignore", &args);
}

/// panic 横幅挂出后让它看得见、点得到（R13-X5）。只在 panic 时做：trap 之后整窗冻住，只剩横幅上的纯 JS 按钮能点；
/// TS 的异常不冻界面，横幅同位（`#content` 顶端）、不吸顶、也不关框，hm-ui 普通错误同 TS 不动。
/// - 主窗横幅在 `#content` 滚动区顶端：用户下滚过就看不到「界面已停止响应 / 重新载入」——同步滚回顶部（只写
///   `scrollTop`，`scroll` 事件异步派发，不重入 wasm）；
/// - 模态框（`showModal()`）开着时框外是 inert 的，横幅上的按钮点不到——把打开着的 `<dialog>` 关掉。`close()` 会同步
///   派发焦点事件（委托的 focusout 在 wasm 里），hook 里不能重入，所以交给 `setTimeout` + 纯 JS 绑定函数
///   （`dialog.close.bind(dialog)`），trap 之后由 JS 自己执行，与按 Esc 走原生 `cancel` 相同；关框还焦点之后再滚回顶部一次
///   （同样是绑定函数 `content.scrollTo.bind(content, 0, 0)`）。
fn bring_banner_into_reach(doc: &web_sys::Document) {
    let content = doc.get_element_by_id("content");
    if let Some(content) = &content {
        content.set_scroll_top(0);
    }
    let Some(win) = web_sys::window() else {
        return;
    };
    let selector = Array::new();
    selector.push(&JsValue::from_str("dialog[open]"));
    let Ok(open) = crate::bridge::call_js_method(doc.as_ref(), "querySelectorAll", &selector)
    else {
        return;
    };
    let mut closing = false;
    for dialog in Array::from(&open).iter() {
        if let Some(close) = js_bound(&dialog, "close", &[]) {
            closing |= win.set_timeout_with_callback(&close).is_ok();
        }
    }
    let zero = JsValue::from_f64(0.0);
    let rescroll = content
        .filter(|_| closing)
        .and_then(|c| js_bound(c.as_ref(), "scrollTo", &[zero.clone(), zero]));
    if let Some(rescroll) = rescroll {
        let _timer = win.set_timeout_with_callback(&rescroll);
    }
}

/// 经 `renderer-log` 落主进程日志（同步发出、不等回包；无宿主时什么都不做）。
fn report(message: &str) {
    let payload = Object::new();
    let _level = Reflect::set(
        &payload,
        &JsValue::from_str("level"),
        &JsValue::from_str("error"),
    );
    let _message = Reflect::set(
        &payload,
        &JsValue::from_str("message"),
        &JsValue::from_str(message),
    );
    let args = Object::new();
    let _payload = Reflect::set(&args, &JsValue::from_str("payload"), &payload);
    let _sent = crate::bridge::invoke_detached("renderer_log", &args);
}

/// 致命错误的统一出口：控制台、主进程日志、顶部横幅（TS `showFatalBanner`）。
/// `detail` 是给人看的原文（会再按 TS `errorText` 折空白、截 200 字），`log` 是日志正文（可带栈）。
fn raise(kind: FatalKind, detail: &str, log: &str) {
    if kind != FatalKind::Panic {
        if panicked() {
            return;
        }
        leptos::logging::error!("[hm-ui] fatal {}: {detail}", kind.label());
    }
    report(&log_text(kind, log));
    let dict = dict_snapshot();
    if let Some(mode) = overlay_mode() {
        // 悬浮层（审计 a #7）：左上一行、穿透、不造按钮；运行期错误 8 s 收起
        (mode.paint)(&dict, kind, &error_text(detail, DETAIL_MAX_CHARS));
        return;
    }
    let mut text = banner_text(&dict, kind, &error_text(detail, DETAIL_MAX_CHARS));
    // panic = "abort"：hook 返回即 trap，界面从此冻住——说清楚，并给一颗 trap 后仍能点的「重新载入」（P2-4）
    let reload = (kind == FatalKind::Panic).then(|| {
        let (stalled, reload) = panic_texts(&dict);
        text.push(' ');
        text.push_str(&stalled);
        reload
    });
    paint_banner(
        &text,
        &dict.text_or("fatal.dismiss", "Dismiss"),
        reload.as_deref(),
    );
    if kind == FatalKind::Panic {
        if let Some(doc) = web_sys::window().and_then(|w| w.document()) {
            // UI14：按退避自动重载（横幅上倒计时 + 「取消自动重载」）；在关框之前看「编辑中」
            auto_reload_main(&doc, &dict);
            bring_banner_into_reach(&doc);
        }
    }
}

/// 页面主动报致命错误（壳的入口初始化失败等）。
pub fn show_fatal(kind: FatalKind, detail: &str) {
    raise(kind, detail, detail);
}

/* ───────────────────────── 事件与 panic hook ───────────────────────── */

/// JS 异常 / 拒绝值 → 原文（TS `errorText` 的前半段：null / undefined 为空，其余同 `bridge::js_error_text`）。
fn js_detail(value: &JsValue) -> String {
    if value.is_null() || value.is_undefined() {
        return String::new();
    }
    crate::bridge::js_error_text(value)
}

/// 日志正文：原文 + 栈（有则附，同 TS `rendererLogText`）。
fn js_log(value: &JsValue, detail: &str) -> String {
    let stack = if value.is_object() {
        Reflect::get(value, &JsValue::from_str("stack"))
            .ok()
            .and_then(|s| s.as_string())
    } else {
        None
    };
    match stack {
        Some(stack) => format!("{detail}\n{stack}"),
        None => detail.to_owned(),
    }
}

/// `window` 的 `error`：TS `e.error ?? e.message`。
fn on_error(ev: web_sys::Event) {
    let ev_js: &JsValue = ev.as_ref();
    let error = Reflect::get(ev_js, &JsValue::from_str("error"))
        .ok()
        .filter(|e| !e.is_null() && !e.is_undefined());
    let value = error.unwrap_or_else(|| {
        Reflect::get(ev_js, &JsValue::from_str("message")).unwrap_or(JsValue::UNDEFINED)
    });
    let detail = js_detail(&value);
    raise(FatalKind::Unhandled, &detail, &js_log(&value, &detail));
}

/// `window` 的 `unhandledrejection`：TS `e.reason`。
fn on_rejection(ev: web_sys::Event) {
    let ev_js: &JsValue = ev.as_ref();
    let reason = Reflect::get(ev_js, &JsValue::from_str("reason")).unwrap_or(JsValue::UNDEFINED);
    let detail = js_detail(&reason);
    raise(FatalKind::Unhandled, &detail, &js_log(&reason, &detail));
}

/// panic hook 的第二层（第一层 `console_error_panic_hook` 已把完整栈打到控制台）。
fn on_panic(info: &std::panic::PanicHookInfo<'_>) {
    if PANICKED.try_with(|p| p.replace(true)).unwrap_or(true) {
        // 同一实例第二次 panic（或 TLS 不可用）：不再碰 DOM
        return;
    }
    if let Some(mode) = overlay_mode() {
        // 全屏穿透层（审计 a #8）：trap 后命中矩形不再上报——先报一条空矩形让宿主整窗穿透，再画提示
        if mode.click_through {
            (mode.release)();
        }
        // W1：先藏旧数据（两种悬浮层窗都藏），自动重载随后在画致命行时排（`overlay_line`）
        (mode.conceal)();
    }
    let detail = panic_message(info.payload());
    raise(FatalKind::Panic, &detail, &info.to_string());
}

fn add_window_listener(win: &web_sys::Window, event: &str, handler: fn(web_sys::Event)) {
    let cb = Closure::<dyn FnMut(JsValue)>::new(move |ev: JsValue| {
        handler(ev.unchecked_into::<web_sys::Event>());
    });
    let target: &web_sys::EventTarget = win.as_ref();
    match target.add_event_listener_with_callback(event, cb.as_ref().unchecked_ref()) {
        // 兜底伴随页面整个生命周期，回调交给 JS GC
        Ok(()) => cb.forget(),
        Err(err) => leptos::logging::warn!("[hm-ui] 绑定 window.{event} 失败：{err:?}"),
    }
}

/// 全局兜底：入口在 `console_error_panic_hook::set_once()` 之后、挂载之前调一次（幂等）。
pub fn install() {
    if INSTALLED.replace(true) {
        return;
    }
    let console_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        console_hook(info);
        on_panic(info);
    }));
    let Some(win) = web_sys::window() else {
        return;
    };
    add_window_listener(&win, "unhandledrejection", on_rejection);
    add_window_listener(&win, "error", on_error);
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    fn dict(pairs: &[(&str, &str)]) -> I18n {
        let map: HashMap<String, String> = pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        I18n::new("zh-CN".to_owned(), map)
    }

    /// 「编辑中」选择器点名的页面节点与页面渲染用的是同一份 id 常量：页面改名时这里先红，panic 后的编辑宽限不会悄悄失效。
    #[test]
    fn editing_selector_names_the_page_ids() {
        for id in [
            crate::pages::deck::IMPORT_INPUT_ID,
            crate::pages::deck::OPP_IMPORT_INPUT_ID,
            crate::pages::decklib::FORM_ID,
            crate::pages::builder::LIST_ID,
        ] {
            let named = MAIN_EDITING_SELECTOR
                .match_indices(&format!("#{id}"))
                .any(|(at, hit)| {
                    !MAIN_EDITING_SELECTOR[at + hit.len()..]
                        .starts_with(|c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_')
                });
            assert!(named, "{id}");
        }
    }

    /// wasm 起不来时 `boot.js` 自己造启动失败横幅：兜底内联样式与这里动态造的横幅逐字相同。
    #[test]
    fn fallback_css_matches_boot_js() {
        const BOOT_JS: &str = include_str!("../boot.js");
        let head = "const FALLBACK_CSS =";
        let start = BOOT_JS.find(head).expect("boot.js 声明了 FALLBACK_CSS") + head.len();
        let mut rest = &BOOT_JS[start..];
        let mut css = String::new();
        loop {
            let body = rest.trim_start().strip_prefix('\'').expect("单引号串");
            let end = body.find('\'').expect("串收尾");
            css.push_str(&body[..end]);
            rest = body[end + 1..].trim_start();
            match rest.strip_prefix('+') {
                Some(next) => rest = next,
                None => break,
            }
        }
        assert!(rest.starts_with(';'), "声明以分号收尾");
        assert_eq!(css, FALLBACK_CSS);
    }

    /// 字典没就绪（getState 失败时常见）：英文回退与 TS `fmtOr` 的回退串逐字相同。
    #[test]
    fn banner_text_falls_back_to_ts_english() {
        let empty = I18n::default();
        assert_eq!(
            banner_text(&empty, FatalKind::Init, "boom"),
            "HearthMate failed to initialize: boom"
        );
        assert_eq!(
            banner_text(&empty, FatalKind::Unhandled, "boom"),
            "Unexpected error: boom"
        );
        assert_eq!(
            banner_text(&empty, FatalKind::Panic, "index out of bounds"),
            "Unexpected error: index out of bounds",
            "panic 走 unhandled 文案"
        );
    }

    #[test]
    fn banner_text_uses_locale_when_ready() {
        let zh = dict(&[
            ("fatal.init", "HearthMate 初始化失败：{err}。"),
            ("fatal.unhandled", "发生未处理的错误：{err}"),
        ]);
        assert_eq!(
            banner_text(&zh, FatalKind::Init, "x"),
            "HearthMate 初始化失败：x。"
        );
        assert_eq!(
            banner_text(&zh, FatalKind::Panic, "y"),
            "发生未处理的错误：y"
        );
    }

    /// P2-4：panic 横幅的追加句与「重新载入」——字典有键用译文，没有（含首帧前的启动字典）用内置双语。
    #[test]
    fn panic_texts_use_locale_or_bilingual_fallback() {
        let (stalled, reload) = panic_texts(&I18n::default());
        assert!(stalled.contains("stopped responding") && stalled.contains("界面已停止响应"));
        assert!(reload.contains("Reload") && reload.contains("重新载入"));
        let zh = dict(&[
            ("fatal.stalled", "界面已停止响应，请重新载入。"),
            ("fatal.reload", "重新载入"),
        ]);
        assert_eq!(
            panic_texts(&zh),
            (
                "界面已停止响应，请重新载入。".to_owned(),
                "重新载入".to_owned()
            )
        );
    }

    /// TS `errorText`：空白折叠、去首尾、空串兜底、200 字截断加省略号。
    #[test]
    fn error_text_matches_ts_error_text() {
        assert_eq!(error_text("  a \n\t b  ", 200), "a b");
        assert_eq!(error_text("   ", 200), "Unknown error");
        assert_eq!(error_text("", 200), "Unknown error");
        assert_eq!(error_text("abcdef", 6), "abcdef");
        assert_eq!(error_text("abcdefg", 6), "abcde…");
        assert_eq!(
            error_text("中文错误原文很长", 4),
            "中文错…",
            "按字符截，不切坏 UTF-8"
        );
    }

    #[test]
    fn log_text_prefixes_kind_and_caps_length() {
        assert_eq!(log_text(FatalKind::Init, "x"), "[hm-ui] init: x");
        assert_eq!(log_text(FatalKind::Unhandled, "x"), "[hm-ui] unhandled: x");
        assert_eq!(log_text(FatalKind::Panic, "x"), "[hm-ui] panic: x");
        let long = "长".repeat(RENDERER_LOG_MAX_CHARS * 2);
        assert_eq!(
            log_text(FatalKind::Panic, &long).chars().count(),
            RENDERER_LOG_MAX_CHARS
        );
    }

    /// 本文件里某个函数的源码（`fn name(` 到下一个顶格 `}`），源码锁用（只给下面四条 A10 白名单用例用；守卫按调用它的
    /// 用例归属，白名单不单列本助手）。
    fn fn_body(name: &str) -> &'static str {
        const SRC: &str = include_str!("fatal.rs");
        let head = format!("fn {name}(");
        let start = SRC.find(&head).unwrap_or_else(|| panic!("找不到 {head}"));
        let len = SRC[start..].find("\n}\n").unwrap_or(SRC.len() - start);
        &SRC[start..start + len]
    }

    /// 审计 a #7：悬浮层致命行文案同 TS `overlay.ts` `showFatalBanner`（`${head}: ${msg}`，head 走 `tOr` 两档），
    /// 英文回退与 `locales/en-US.json` 同文；panic 用运行期那档、不追加「请重新载入」。
    #[test]
    fn overlay_fatal_text_matches_ts() {
        let empty = I18n::default();
        assert_eq!(
            overlay_fatal_text(&empty, FatalKind::Init, "boom"),
            "HearthMate overlay failed to start: boom"
        );
        assert_eq!(
            overlay_fatal_text(&empty, FatalKind::Unhandled, "boom"),
            "HearthMate overlay error: boom"
        );
        assert_eq!(
            overlay_fatal_text(&empty, FatalKind::Panic, "index out of bounds"),
            "HearthMate overlay error: index out of bounds"
        );
        let zh = dict(&[
            ("overlay.fatalBoot", "HearthMate 悬浮层启动失败"),
            ("overlay.fatalUnhandled", "HearthMate 悬浮层出错"),
        ]);
        assert_eq!(
            overlay_fatal_text(&zh, FatalKind::Init, "x"),
            "HearthMate 悬浮层启动失败: x"
        );
        assert_eq!(
            overlay_fatal_text(&zh, FatalKind::Panic, "y"),
            "HearthMate 悬浮层出错: y"
        );
        let en: serde_json::Value =
            serde_json::from_str(include_str!("../../../locales/en-US.json")).unwrap_or_default();
        assert_eq!(
            en["overlay.fatalBoot"].as_str(),
            Some("HearthMate overlay failed to start")
        );
        assert_eq!(
            en["overlay.fatalUnhandled"].as_str(),
            Some("HearthMate overlay error")
        );
    }

    /// 审计 a #7：启动失败与 panic 常驻，运行期错误 8 s 收起（TS `kind !== 'boot'` 才挂计时）；到点后的句柄不再清。
    #[test]
    fn overlay_line_auto_hides_only_runtime_errors() {
        assert!(overlay_auto_hide(FatalKind::Unhandled));
        assert!(!overlay_auto_hide(FatalKind::Init));
        assert!(!overlay_auto_hide(FatalKind::Panic));
        assert_eq!(OVERLAY_HIDE_MS, 8000);
        assert!(hide_timer_live(10_000.0, 9_999.0));
        assert!(!hide_timer_live(10_000.0, 10_000.0));
        assert!(!hide_timer_live(10_000.0, 12_000.0));
    }

    /// A10 白名单：K（wasm 中止后安全）——悬浮层致命行的收起回调须是交给 `timeout_js` 的纯 JS 绑定函数（计时可能在 trap
    /// 之后到点，不能回 wasm），原生测不到。
    /// 审计 a #7 的 DOM 骨架一半（悬浮层不画通栏横幅、`#overlay-fatal[role=alert]` 挂在 body 下、不造按钮、8 s 后收起）
    /// 由 hm-browser cascade-smoke `A10-W-02` 在真页面里断言，这里只留收起回调不经 wasm 的那一半。
    #[test]
    fn overlay_mode_paints_ts_overlay_line() {
        let paint = fn_body("paint_overlay_line");
        for needle in [
            "js_bound(&list, \"add\"",
            "crate::timers::timeout_js(&hide",
            "handle.clear()",
        ] {
            assert!(paint.contains(needle), "{needle}");
        }
    }

    /// A10 白名单：K（wasm 中止后安全）——panic hook 里先置位、再同步发空矩形放开穿透、再画提示，trap 之后命中上报早退、
    /// 不回 wasm；通道 / 载荷与 `report_ignore` 同形。panic = abort 的 hook 原生测不到。
    /// 审计 a #8（源码锁）：panic hook 在全屏穿透层先发空矩形的 `overlay-set-ignore`、再画提示；通道与载荷形状同
    /// `overlay/host.rs` 的 `report_ignore`（`{ payload: { ignore, rects } }`）。
    #[test]
    fn panic_releases_click_through_before_painting() {
        let hook = fn_body("on_panic");
        let release = hook.find("(mode.release)()");
        let paint = hook.find("raise(FatalKind::Panic");
        assert!(
            matches!((release, paint), (Some(r), Some(p)) if r < p),
            "先放开命中矩形再画提示"
        );
        assert!(hook.contains("if mode.click_through {"), "独立面板窗不发");
        // NEW-r14-ovl-shell-01：先置位再放开（之后的命中上报一律早退），空矩形本身直发、不经 `panicked()` 门
        let set = hook.find("p.replace(true)");
        assert!(
            matches!((set, release), (Some(s), Some(r)) if s < r),
            "先置位再放开"
        );
        assert!(fn_body("set_overlay_host").contains("release: release_click_through"));
        let body = fn_body("release_click_through");
        for needle in [
            "invoke_detached(\"overlay-set-ignore\"",
            "\"ignore\"",
            "JsValue::TRUE",
            "\"rects\"",
            "Array::new()",
            "\"payload\"",
        ] {
            assert!(body.contains(needle), "{needle}");
        }
        assert!(!body.contains("panicked()"), "空矩形不经早退门");
        let host = include_str!("overlay/host.rs");
        assert!(host.contains("bridge::call(\"overlay-set-ignore\""));
        assert!(host.contains("\"payload\": req"));
        let page = include_str!("overlay/mod.rs");
        assert!(
            page.contains("crate::fatal::set_overlay_host(solo.is_none())"),
            "悬浮层壳登记悬浮层模式（全屏层才穿透）"
        );
    }

    /// A10 白名单：K（wasm 中止后安全）——panic hook 里不同步 `close()`（同步派发焦点事件会重入 wasm），关框 / 再滚回交给
    /// `setTimeout` + 纯 JS 绑定函数；悬浮层分支先 return。
    /// R13-X5：panic 横幅挂出之后（只在 panic 时）`#content` 滚回顶部、打开着的 `<dialog>` 经 `setTimeout` + 纯 JS 绑定
    /// 函数关掉——hook 里不同步 `close()`（会同步派发焦点事件重入 wasm）。DOM 行为原生单测里跑不到，锁接线（真机核对
    /// 见报告）：用户下滚后 panic 能看到「重新载入」，模态框开着时 panic 也点得到。
    #[test]
    fn panic_banner_is_brought_into_view_and_out_of_inert() {
        let raise = fn_body("raise");
        let paint = raise.find("paint_banner(").expect("raise 挂横幅");
        let reach = raise
            .find("bring_banner_into_reach(&doc)")
            .expect("panic 横幅挂出后没有滚回 / 关框");
        assert!(paint < reach, "先挂横幅，再滚回 / 关框");
        let gate = raise[..reach]
            .rfind("if kind == FatalKind::Panic {")
            .expect("只在 panic 时做（普通错误界面照常可用，同 TS 不动）");
        assert!(paint < gate);
        // r14 悬浮层分支（审计 a #7）在这之前就 return：悬浮层 panic 不滚 `#content`、不关框
        let overlay = raise.find("(mode.paint)(").expect("悬浮层分支");
        assert!(
            overlay < paint && raise[overlay..paint].contains("return;"),
            "悬浮层分支须在主窗横幅（及滚回 / 关框）之前 return"
        );

        let reach_fn = fn_body("bring_banner_into_reach");
        assert!(
            reach_fn.contains(r#"get_element_by_id("content")"#)
                && reach_fn.contains("set_scroll_top(0)"),
            "#content 滚回顶部"
        );
        assert!(reach_fn.contains(r#""dialog[open]""#), "关掉所有打开着的框");
        assert!(
            reach_fn.contains(r#"js_bound(&dialog, "close", &[])"#)
                && reach_fn.contains("set_timeout_with_callback(&close)"),
            "关框交给 setTimeout + 纯 JS 绑定函数"
        );
        assert!(
            !reach_fn.contains(".close()"),
            "hook 里不同步 close()（同步派发焦点事件会重入 wasm）"
        );
        assert!(
            reach_fn.contains(r#""scrollTo""#),
            "关框还焦点后再滚回顶部一次"
        );
    }

    /// W1：退避 1 s / 5 s / 30 s，5 分钟内第 4 次放弃（账不变）；每次重载把时刻追加进账；出了统计窗的旧账不算。
    #[test]
    fn overlay_reload_backs_off_then_gives_up() {
        assert_eq!(OVERLAY_RELOAD_BACKOFF_MS, [1_000, 5_000, 30_000]);
        assert_eq!(OVERLAY_RELOAD_WINDOW_MS, 300_000);
        // 一串连续 panic：每次重载后没多久又 panic
        let t0 = 1_700_000_000_000_u64;
        let mut ledger = String::new();
        let mut delays = Vec::new();
        for dt in [0, 2_000, 10_000, 45_000] {
            let plan = plan_overlay_reload(&ledger, t0 + dt);
            delays.push(plan.as_ref().map(|(delay, _)| *delay));
            if let Some((_, next)) = plan {
                ledger = next;
            }
        }
        assert_eq!(delays, [Some(1_000), Some(5_000), Some(30_000), None]);
        assert_eq!(ledger, "1700000000000,1700000002000,1700000010000");
        // 最早那次滑出 5 分钟统计窗：还剩两次，按第 3 档再重载一次
        assert_eq!(
            plan_overlay_reload(&ledger, t0 + 300_001),
            Some((
                30_000,
                "1700000002000,1700000010000,1700000300001".to_owned()
            ))
        );
        // 全部滑出：从第 1 档重来
        assert_eq!(
            plan_overlay_reload(&ledger, t0 + 400_000),
            Some((1_000, "1700000400000".to_owned()))
        );
    }

    /// W1：记账容错——坏数丢掉（含小数、负号、溢出：账只记整数毫秒）；正好 5 分钟前的不算；时钟回拨后「未来」统计窗
    /// 内的照算（宁可少重载），很远的丢掉；同一时刻只算一次。
    #[test]
    fn recent_reloads_tolerates_garbage_and_clock_skew() {
        let now = 1_000_000_u64;
        assert_eq!(recent_reloads("", now), Vec::<u64>::new());
        assert_eq!(recent_reloads("x, NaN,inf,,999000", now), vec![999_000]);
        assert_eq!(
            recent_reloads("999000.5,-999000,+999000,1e6,99999999999999999999999", now),
            Vec::<u64>::new()
        );
        assert_eq!(
            recent_reloads(" 999000 ,999000,999001", now),
            vec![999_000, 999_001]
        );
        assert_eq!(recent_reloads("700000,700001", now), vec![700_001]);
        assert_eq!(recent_reloads("1060000,9000000", now), vec![1_060_000]);
        assert_eq!(ledger_ms("18446744073709551615"), Some(u64::MAX));
        assert_eq!(ledger_ms("18446744073709551616"), None);
        assert_eq!(
            plan_overlay_reload("garbage", now),
            Some((1_000, "1000000".to_owned()))
        );
    }

    /// W1（NEW-r15a-ovl-perf-1-03）：sessionStorage 不可用时按首次处理——第一次 panic 排 1 s 重载，不说「反复出错」；
    /// 账改记在 `window.name`，之后照样 1 / 5 / 30 s 退避、第 4 次放弃。别人的 name（不带前缀）当空账。
    #[test]
    fn overlay_reload_without_session_storage_starts_at_first_tier() {
        let t0 = 1_700_000_000_000_u64;
        // 两边都读不到：空账，按首次
        assert_eq!(pick_ledger(None, None, OVERLAY_RELOAD_NAME_PREFIX), "");
        assert_eq!(
            plan_overlay_reload(&pick_ledger(None, None, OVERLAY_RELOAD_NAME_PREFIX), t0),
            Some((1_000, "1700000000000".to_owned()))
        );
        assert_eq!(
            pick_ledger(
                None,
                Some("devtools".to_owned()),
                OVERLAY_RELOAD_NAME_PREFIX
            ),
            ""
        );
        // sessionStorage 读不到也写不进：账在 window.name 里累计
        let mut name: Option<String> = None;
        let mut delays = Vec::new();
        for dt in [0, 2_000, 10_000, 45_000] {
            let plan = plan_overlay_reload(
                &pick_ledger(None, name.clone(), OVERLAY_RELOAD_NAME_PREFIX),
                t0 + dt,
            );
            delays.push(plan.as_ref().map(|(delay, _)| *delay));
            if let Some((_, next)) = plan {
                name = Some(format!("{OVERLAY_RELOAD_NAME_PREFIX}{next}"));
            }
        }
        assert_eq!(delays, [Some(1_000), Some(5_000), Some(30_000), None]);
        // sessionStorage 读得到但写不进（账一直是空串）：window.name 里的照样算上
        let mut name: Option<String> = None;
        let mut delays = Vec::new();
        for dt in [0, 2_000, 10_000, 45_000] {
            let plan = plan_overlay_reload(
                &pick_ledger(
                    Some(String::new()),
                    name.clone(),
                    OVERLAY_RELOAD_NAME_PREFIX,
                ),
                t0 + dt,
            );
            delays.push(plan.as_ref().map(|(delay, _)| *delay));
            if let Some((_, next)) = plan {
                name = Some(format!("{OVERLAY_RELOAD_NAME_PREFIX}{next}"));
            }
        }
        assert_eq!(delays, [Some(1_000), Some(5_000), Some(30_000), None]);
        // 两份账合读：同一次重载两边都有只算一次
        let both = pick_ledger(
            Some("1700000000000".to_owned()),
            Some(format!(
                "{OVERLAY_RELOAD_NAME_PREFIX}1700000000000,1700000002000"
            )),
            OVERLAY_RELOAD_NAME_PREFIX,
        );
        assert_eq!(
            plan_overlay_reload(&both, t0 + 10_000),
            Some((
                30_000,
                "1700000000000,1700000002000,1700000010000".to_owned()
            ))
        );
        // 未满档时第二行是「n 秒后自动重新载入」，不是「反复出错」
        let first = overlay_recovery_text(&I18n::default(), Some(1_000));
        assert!(first.contains("1 秒后") && !first.contains("反复"));
    }

    /// W1：致命行第二行——字典有键用译文（`{sec}` 填秒数），没有用内置双语；两语文案键都在、占位符一致；放弃时只说
    /// 重启应用（托盘「悬浮层」开关不重建窗口，救不回冻住的页面），退出项的叫法同托盘菜单。
    /// r15 R11：托盘可关，放弃文案还得给不靠托盘的退出路径（关主窗 / 任务管理器）。
    #[test]
    fn overlay_recovery_text_uses_locale_or_bilingual_fallback() {
        let empty = I18n::default();
        let reloading = overlay_recovery_text(&empty, Some(5_000));
        assert!(reloading.contains("in 5 s") && reloading.contains("5 秒后"));
        assert!(overlay_recovery_text(&empty, Some(1_000)).contains("1 秒后"));
        let stopped = overlay_recovery_text(&empty, None);
        assert!(stopped.contains("Restart HearthMate") && stopped.contains("choose Quit"));
        assert!(stopped.contains("已停止自动恢复") && stopped.contains("选「退出」"));
        assert!(stopped.contains("no tray icon") && stopped.contains("Task Manager"));
        assert!(stopped.contains("没有托盘图标") && stopped.contains("任务管理器"));
        let zh = dict(&[
            ("overlay.fatalReloading", "{sec} 秒后重新载入"),
            ("overlay.fatalStopped", "已停止自动恢复"),
        ]);
        assert_eq!(overlay_recovery_text(&zh, Some(30_000)), "30 秒后重新载入");
        assert_eq!(overlay_recovery_text(&zh, None), "已停止自动恢复");
        let locales = [
            (
                include_str!("../../../locales/zh-CN.json"),
                ["「退出」", "没有托盘图标", "关闭主窗", "任务管理器"],
            ),
            (
                include_str!("../../../locales/en-US.json"),
                [
                    "Quit",
                    "no tray icon",
                    "close the main window",
                    "Task Manager",
                ],
            ),
        ];
        for (src, needles) in locales {
            let map: serde_json::Value = serde_json::from_str(src).unwrap_or_default();
            let reloading = map["overlay.fatalReloading"].as_str().unwrap_or_default();
            assert!(reloading.contains("{sec}"), "{reloading:?}");
            let stopped = map["overlay.fatalStopped"].as_str().unwrap_or_default();
            assert!(
                stopped.contains("HearthMate") && needles.iter().all(|n| stopped.contains(n)),
                "{stopped:?}"
            );
        }
    }

    /// A10 白名单：K（CSP / wasm 中止后安全）——悬浮层 panic 的自动重载是 `location.reload` 原生绑定函数交给 `setTimeout`，
    /// 不经 Rust 闭包；生产代码无 `eval` / `Function::new` / 字符串计时（CSP 无 unsafe-eval）。
    /// W1（源码锁）：hook 里置位 → 放开命中矩形 → 藏内容 → 画提示；自动重载只在 panic 时排，重载函数是
    /// `location.reload` 的原生绑定函数交给 `setTimeout`（不经 Rust 闭包；不用 eval / new Function / 字符串计时），
    /// 记账走 sessionStorage（排重载那段 UI14 起与主窗共用 `schedule_reload`）；主窗「重新载入」钮不变。
    #[test]
    fn overlay_panic_conceals_then_reloads_without_wasm() {
        let hook = fn_body("on_panic");
        let order = [
            hook.find("p.replace(true)"),
            hook.find("(mode.release)()"),
            hook.find("(mode.conceal)()"),
            hook.find("raise(FatalKind::Panic"),
        ];
        assert!(
            matches!(order, [Some(s), Some(r), Some(c), Some(p)] if s < r && r < c && c < p),
            "置位 → 放开命中矩形 → 藏内容 → 画提示：{order:?}"
        );
        assert!(fn_body("set_overlay_host").contains("conceal: conceal_overlay"));

        assert_eq!(OVERLAY_CONCEAL_SELECTOR, "body > :not(#overlay-fatal)");
        let conceal = fn_body("conceal_overlay");
        for needle in [
            "query_selector_all(OVERLAY_CONCEAL_SELECTOR)",
            r#"set_property_with_priority("display", "none", "important")"#,
        ] {
            assert!(conceal.contains(needle), "{needle}");
        }

        let line = fn_body("overlay_line");
        let gate = line.find("if kind == FatalKind::Panic {");
        let sched = line.find("schedule_overlay_reload()");
        assert!(
            matches!((gate, sched), (Some(g), Some(s)) if g < s),
            "只在 panic 时排重载"
        );

        let reload = fn_body("schedule_reload");
        for needle in [
            r#""sessionStorage""#,
            r#""getItem""#,
            r#""setItem""#,
            "plan(&ledger,",
            r#"js_bound(&location, "reload", &[])"#,
            "crate::timers::timeout_js(&reload",
        ] {
            assert!(reload.contains(needle), "{needle}");
        }
        for forbidden in [
            "eval",
            "Function::new",
            "Closure",
            "timers::timeout(",
            "set_timeout_with_str",
            ".reload()",
        ] {
            assert!(!reload.contains(forbidden), "重载路径不许出现 {forbidden}");
        }
        // 整个文件的生产代码（去掉注释行）也不许有 eval / new Function / 字符串计时（CSP 无 unsafe-eval）
        const SRC: &str = include_str!("fatal.rs");
        let prod = SRC.split("#[cfg(test)]\nmod tests").next().unwrap_or(SRC);
        for line in prod.lines().filter(|l| !l.trim_start().starts_with("//")) {
            for forbidden in ["eval(", "Function::new", "set_timeout_with_str"] {
                assert!(!line.contains(forbidden), "{forbidden}：{line}");
            }
        }
        // 主窗「重新载入」钮仍是 `location.reload` 的绑定函数（UI14 的自动重载与悬浮层共用上面那段排重载）
        assert!(fn_body("reload_button").contains(r#"js_bound(&location, "reload", &[])"#));
    }

    /// UI14：主窗的账与悬浮层分开（键、`window.name` 前缀都不同，互不认对方的账）；退避同悬浮层 1 / 5 / 30 s、
    /// 第 4 次放弃；「编辑中」至少等 15 s（30 s 档不变），满档照样放弃、不因编辑中多给次数。
    #[test]
    fn main_reload_backs_off_on_its_own_ledger() {
        assert_ne!(MAIN_RELOAD_KEY, OVERLAY_RELOAD_KEY);
        assert_eq!(MAIN_RELOAD_NAME_PREFIX, format!("{MAIN_RELOAD_KEY}="));
        assert_eq!(MAIN_EDIT_GRACE_MS, 15_000);
        let overlay_name = format!("{OVERLAY_RELOAD_NAME_PREFIX}1700000000000,1700000002000");
        let main_name = format!("{MAIN_RELOAD_NAME_PREFIX}1700000000000");
        // 悬浮层记满的账不占主窗的档，反之亦然
        assert_eq!(
            pick_ledger(None, Some(overlay_name), MAIN_RELOAD_NAME_PREFIX),
            ""
        );
        assert_eq!(
            pick_ledger(None, Some(main_name.clone()), OVERLAY_RELOAD_NAME_PREFIX),
            ""
        );
        let t0 = 1_700_000_000_000_u64;
        assert_eq!(
            plan_main_reload(
                &pick_ledger(None, Some(main_name), MAIN_RELOAD_NAME_PREFIX),
                t0 + 2_000,
                false
            ),
            Some((5_000, "1700000000000,1700000002000".to_owned()))
        );
        for (editing, want) in [
            (false, [Some(1_000), Some(5_000), Some(30_000), None]),
            (true, [Some(15_000), Some(15_000), Some(30_000), None]),
        ] {
            let mut ledger = String::new();
            let mut delays = Vec::new();
            for dt in [0, 2_000, 10_000, 45_000] {
                let plan = plan_main_reload(&ledger, t0 + dt, editing);
                delays.push(plan.as_ref().map(|(delay, _)| *delay));
                if let Some((_, next)) = plan {
                    ledger = next;
                }
            }
            assert_eq!(delays, want, "editing = {editing}");
            assert_eq!(ledger, "1700000000000,1700000002000,1700000010000");
        }
    }

    /// UI14：主窗倒计时句——字典有键用译文（`{sec}` 填秒数，不足 1 s 记 1），没有用内置双语；「编辑中」那句提醒
    /// 未保存的输入会丢；两语文案键都在、带 `{sec}`；「取消自动重载」两语都有。
    #[test]
    fn main_reload_text_uses_locale_or_bilingual_fallback() {
        let empty = I18n::default();
        let plain = main_reload_text(&empty, 5_000, false);
        assert!(
            plain.contains("in 5 s") && plain.contains("5 秒后自动重新载入"),
            "{plain}"
        );
        assert!(!plain.contains("未保存"));
        let editing = main_reload_text(&empty, 15_000, true);
        assert!(
            editing.contains("in 15 s")
                && editing.contains("15 秒后")
                && editing.contains("未保存的输入"),
            "{editing}"
        );
        assert!(main_reload_text(&empty, 500, false).contains("1 秒后"));
        let zh = dict(&[
            ("fatal.autoReload", "{sec} 秒后重新载入"),
            (
                "fatal.autoReloadEditing",
                "有未保存的输入，{sec} 秒后重新载入",
            ),
        ]);
        assert_eq!(main_reload_text(&zh, 30_000, false), "30 秒后重新载入");
        assert_eq!(
            main_reload_text(&zh, 15_000, true),
            "有未保存的输入，15 秒后重新载入"
        );
        for src in [
            include_str!("../../../locales/zh-CN.json"),
            include_str!("../../../locales/en-US.json"),
        ] {
            let map: serde_json::Value = serde_json::from_str(src).unwrap_or_default();
            for key in ["fatal.autoReload", "fatal.autoReloadEditing"] {
                let text = map[key].as_str().unwrap_or_default();
                assert!(text.contains("{sec}"), "{key}: {text:?}");
            }
            assert!(!map["fatal.cancelReload"]
                .as_str()
                .unwrap_or_default()
                .is_empty());
        }
    }

    #[test]
    fn panic_message_reads_static_and_formatted_payloads() {
        let s: Box<dyn std::any::Any + Send> = Box::new("static msg");
        assert_eq!(panic_message(&*s), "static msg");
        let f: Box<dyn std::any::Any + Send> = Box::new(format!("idx {}", 3));
        assert_eq!(panic_message(&*f), "idx 3");
        let other: Box<dyn std::any::Any + Send> = Box::new(42_u8);
        assert_eq!(panic_message(&*other), "panic");
    }
}
