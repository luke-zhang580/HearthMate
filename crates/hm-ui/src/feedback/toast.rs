//! Toast（FINAL-SPEC v1.1 §4.3 四通道之一；统一通知宿主）。
//!
//! DOM：`#toast-host > .toast.<kind>[role=status][aria-live]` → `svg.ic.lg.f` 状态图标 + `span.txt`
//! + 可选 `button.action` + 常驻条的 `button.close`（`svg.ic.sm` 关闭图标）；样式在
//!   `components-main.css`（CSS 零改动）。
//!
//! 规格：ok / info 4 s、warn 6 s、**err 常驻带关闭键**；hover 暂停（移开重新计满时长）；最多叠 3 条，
//! 叠满时挤掉最旧的一条**可自动消失、无动作**的（IR2-G-09）——常驻条与带动作的条受保护（`data-keep`），
//! 全是受保护的条时允许叠到 5 条，再多才挤最旧的。没有宿主（`ToastHost` 未挂）时打到控制台，不静默吞掉。
//!
//! 实现：条目放在宿主组件创建的信号里（条目是 `Send` 的纯数据）；动作回调（`Fn() + 'static`，不必
//! `Send`）与计时器按条目 id 放在线程局部表里，点动作键时按 id 取回。

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use leptos::prelude::*;

use crate::i18n::Tr;

/// 状态档（TS `ToastKind` 六态；类名即 `tokens.css` 状态六态的 `--st` 挂点）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToastKind {
    Ok,
    Info,
    Warn,
    Err,
    /// 样本不足（`i-sample-f`；悬浮层 notify 带 `sample` 时落到这里）
    Sample,
    /// 状态不明（`i-unknown`；状态页「为什么」说明 `explain`、恢复结论的 unknown 档，TS `toast('unknown', …)`）
    Unknown,
}

impl ToastKind {
    /// class 名（`.toast.ok` …，同时是 `--st` 状态色的挂点）。
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Info => "info",
            Self::Warn => "warn",
            Self::Err => "err",
            Self::Sample => "sample",
            Self::Unknown => "unknown",
        }
    }

    /// 同 TS `ICONS`。
    fn icon(self) -> &'static str {
        match self {
            Self::Ok => "#i-ok-f",
            Self::Info => "#i-info-f",
            Self::Warn => "#i-warn-f",
            Self::Err => "#i-err-f",
            Self::Sample => "#i-sample-f",
            Self::Unknown => "#i-unknown",
        }
    }

    /// §4.3：ok / info / sample / unknown 4 s、warn 6 s、err 常驻（0）。
    fn default_duration_ms(self) -> u32 {
        match self {
            Self::Ok | Self::Info | Self::Sample | Self::Unknown => 4000,
            Self::Warn => 6000,
            Self::Err => 0,
        }
    }
}

/// 可选项（TS `ToastOptions`）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ToastOpts {
    /// 强制常驻（err 默认常驻，无需显式传）
    pub sticky: bool,
    /// 覆盖默认停留时长（毫秒；0 = 用该档默认值）
    pub duration_ms: u32,
}

/// 实际停留时长（0 = 常驻）：`sticky` 优先，其次显式时长，最后按档默认。
pub fn effective_duration_ms(kind: ToastKind, opts: ToastOpts) -> u32 {
    if opts.sticky {
        0
    } else if opts.duration_ms > 0 {
        opts.duration_ms
    } else {
        kind.default_duration_ms()
    }
}

/// 叠满腾位（TS `makeRoom`）：返回按序要挤掉的下标（对照的是挤之前的列表）。
/// `keeps[i]` = 第 i 条受保护（常驻或带动作）。
pub fn evictions(keeps: &[bool]) -> Vec<usize> {
    const MAX_STACK: usize = 3;
    const HARD_MAX_STACK: usize = 5;
    let mut alive: Vec<(usize, bool)> = keeps.iter().copied().enumerate().collect();
    let mut out = Vec::new();
    while alive.len() >= MAX_STACK {
        if let Some(pos) = alive.iter().position(|(_, keep)| !keep) {
            out.push(alive.remove(pos).0);
            continue;
        }
        if alive.len() < HARD_MAX_STACK {
            break;
        }
        out.push(alive.remove(0).0);
    }
    out
}

/// 一条 toast（纯数据，放进信号）。
#[derive(Clone, Debug, PartialEq)]
struct ToastItem {
    id: u64,
    kind: ToastKind,
    text: String,
    action_label: Option<String>,
    /// 停留时长（0 = 常驻，带关闭键）
    duration_ms: u32,
    /// 受保护：常驻或带动作
    keep: bool,
    count: u32,
    paused: bool,
}

/// 带动作的通知可能对应不同的撤销对象，不按文案合并其回调。
fn merge_duplicate(
    items: &mut [ToastItem],
    kind: ToastKind,
    text: &str,
    duration_ms: u32,
) -> Option<(u64, bool)> {
    let item = items.iter_mut().find(|item| {
        item.kind == kind
            && item.text == text
            && item.duration_ms == duration_ms
            && item.action_label.is_none()
    })?;
    item.count = item.count.saturating_add(1);
    Some((item.id, item.paused))
}

#[derive(Clone, Copy)]
struct Store {
    items: RwSignal<Vec<ToastItem>>,
}

thread_local! {
    static STORE: Cell<Option<Store>> = const { Cell::new(None) };
    static NEXT_ID: Cell<u64> = const { Cell::new(1) };
    static ACTIONS: RefCell<HashMap<u64, Rc<dyn Fn()>>> = RefCell::new(HashMap::new());
    static TIMERS: RefCell<HashMap<u64, crate::timers::Timer>> = RefCell::new(HashMap::new());
}

fn clear_timer(id: u64) {
    if let Some(handle) = TIMERS.with_borrow_mut(|t| t.remove(&id)) {
        handle.clear();
    }
}

fn arm(id: u64, duration_ms: u32) {
    clear_timer(id);
    match crate::timers::timeout(
        move || remove(id),
        Duration::from_millis(u64::from(duration_ms)),
    ) {
        Ok(handle) => {
            TIMERS.with_borrow_mut(|t| t.insert(id, handle));
        }
        Err(err) => leptos::logging::warn!("[hm-ui] toast 计时失败：{err:?}"),
    }
}

fn remove(id: u64) {
    clear_timer(id);
    ACTIONS.with_borrow_mut(|a| a.remove(&id));
    if let Some(store) = STORE.get() {
        store.items.update(|items| items.retain(|t| t.id != id));
    }
}

fn push(kind: ToastKind, text: String, action: Option<(String, Rc<dyn Fn()>)>, opts: ToastOpts) {
    let Some(store) = STORE.get() else {
        // 没有宿主：至少留在控制台，不让失败反馈凭空消失
        leptos::logging::warn!("[toast:{}] {text}", kind.as_str());
        return;
    };
    let duration_ms = effective_duration_ms(kind, opts);
    if action.is_none() {
        if let Some((id, paused)) = store
            .items
            .try_update(|items| merge_duplicate(items, kind, &text, duration_ms))
            .flatten()
        {
            if duration_ms > 0 && !paused {
                arm(id, duration_ms);
            }
            return;
        }
    }
    let id = NEXT_ID.get();
    NEXT_ID.set(id + 1);
    let keep = duration_ms == 0 || action.is_some();
    let action_label = action.map(|(label, cb)| {
        ACTIONS.with_borrow_mut(|a| a.insert(id, cb));
        label
    });
    let evicted: Vec<u64> = store.items.with_untracked(|items| {
        let keeps: Vec<bool> = items.iter().map(|t| t.keep).collect();
        evictions(&keeps).into_iter().map(|i| items[i].id).collect()
    });
    for old in &evicted {
        clear_timer(*old);
        ACTIONS.with_borrow_mut(|a| a.remove(old));
    }
    store.items.update(|items| {
        items.retain(|t| !evicted.contains(&t.id));
        items.push(ToastItem {
            id,
            kind,
            text,
            action_label,
            duration_ms,
            keep,
            count: 1,
            paused: false,
        });
    });
    if duration_ms > 0 {
        arm(id, duration_ms);
    }
}

/// 显示一条 toast（WASM-BRIEF-w1 §2 约定签名）。
pub fn toast(kind: ToastKind, text: String) {
    push(kind, text, None, ToastOpts::default());
}

/// 带一个文字动作的 toast（WASM-BRIEF-w1 §2 约定签名）：点动作后执行回调并收起。
/// `duration_ms = 0` 用该档默认时长；带动作的条受保护、不会被后来的「已保存」挤掉。
pub fn toast_with_action(
    kind: ToastKind,
    text: String,
    action_label: String,
    on_action: impl Fn() + 'static,
    duration_ms: u32,
) {
    let opts = ToastOpts {
        sticky: false,
        duration_ms,
    };
    push(kind, text, Some((action_label, Rc::new(on_action))), opts);
}

/// 全参数版（常驻条 / 自定时长 + 可选动作）。
pub fn toast_opts(
    kind: ToastKind,
    text: String,
    action: Option<(String, Rc<dyn Fn()>)>,
    opts: ToastOpts,
) {
    push(kind, text, action, opts);
}

fn run_action(id: u64) {
    let cb = ACTIONS.with_borrow(|a| a.get(&id).cloned());
    if let Some(cb) = cb {
        cb();
    }
    remove(id);
}

/// hover 暂停：指针移开再重新计满时长（常驻条没有计时器）。
fn pause(id: u64) {
    clear_timer(id);
    set_paused(id, true);
}

fn resume(id: u64, duration_ms: u32) {
    set_paused(id, false);
    if duration_ms > 0 {
        arm(id, duration_ms);
    }
}

fn set_paused(id: u64, paused: bool) {
    if let Some(store) = STORE.get() {
        store.items.update(|items| {
            if let Some(item) = items.iter_mut().find(|item| item.id == id) {
                item.paused = paused;
            }
        });
    }
}

fn toast_view(item: ToastItem, tr: Tr) -> impl IntoView {
    let ToastItem {
        id,
        kind,
        text,
        action_label,
        duration_ms,
        keep,
        ..
    } = item;
    let repeats = move || {
        STORE.get().and_then(|store| {
            store.items.with(|items| {
                items
                    .iter()
                    .find(|item| item.id == id)
                    .and_then(|item| (item.count > 1).then(|| format!(" ×{}", item.count)))
            })
        })
    };
    let class = format!("toast {}", kind.as_str());
    let live = if kind == ToastKind::Err {
        "assertive"
    } else {
        "polite"
    };
    let action = action_label.map(|label| {
        view! {
            <button type="button" class="action" on:click=move |_| run_action(id)>
                {label}
            </button>
        }
    });
    // 常驻条必须给关闭键（§4.3 err 常驻带 i-close）；读作「关闭」（D1-05）
    let close = (duration_ms == 0).then(|| {
        view! {
            <button
                type="button"
                class="close"
                aria-label=tr.t("fatal.dismiss")
                on:click=move |_| remove(id)
            >
                <svg class="ic sm" aria-hidden="true">
                    <use href="#i-close"></use>
                </svg>
            </button>
        }
    });
    view! {
        <div
            class=class
            role="status"
            aria-live=live
            data-keep=keep.then_some("1")
            on:mouseenter=move |_| pause(id)
            on:mouseleave=move |_| resume(id, duration_ms)
        >
            <svg class="ic lg f" aria-hidden="true">
                <use href=kind.icon()></use>
            </svg>
            <span class="txt">{text}{repeats}</span>
            {action}
            {close}
        </div>
    }
}

/// `#toast-host`（固定在内容区右下 16 px）：壳挂一次，此后全局 [`toast`] 都落到这里。
#[component]
pub fn ToastHost(tr: Tr) -> impl IntoView {
    let items = RwSignal::new(Vec::<ToastItem>::new());
    STORE.set(Some(Store { items }));
    on_cleanup(|| {
        STORE.set(None);
        let timers: Vec<crate::timers::Timer> =
            TIMERS.with_borrow_mut(|t| t.drain().map(|(_, h)| h).collect());
        for handle in timers {
            handle.clear();
        }
        ACTIONS.with_borrow_mut(|a| a.clear());
    });
    view! {
        <div id="toast-host" aria-live="polite">
            <For
                each=move || items.get()
                key=|item: &ToastItem| item.id
                children=move |item: ToastItem| toast_view(item, tr).into_any()
            />
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duplicates_merge_but_actions_and_durations_stay_distinct() {
        let mut items = vec![ToastItem {
            id: 7,
            kind: ToastKind::Ok,
            text: "Saved".into(),
            action_label: None,
            duration_ms: 4000,
            keep: false,
            count: 1,
            paused: true,
        }];
        assert_eq!(
            merge_duplicate(&mut items, ToastKind::Ok, "Saved", 4000),
            Some((7, true))
        );
        assert_eq!(items[0].count, 2);
        assert_eq!(
            merge_duplicate(&mut items, ToastKind::Warn, "Saved", 4000),
            None
        );
        assert_eq!(
            merge_duplicate(&mut items, ToastKind::Ok, "Saved", 6000),
            None
        );
        items[0].action_label = Some("Undo".into());
        assert_eq!(
            merge_duplicate(&mut items, ToastKind::Ok, "Saved", 4000),
            None
        );
    }

    #[test]
    fn durations_follow_spec() {
        let d = ToastOpts::default();
        assert_eq!(effective_duration_ms(ToastKind::Ok, d), 4000);
        assert_eq!(effective_duration_ms(ToastKind::Info, d), 4000);
        assert_eq!(effective_duration_ms(ToastKind::Warn, d), 6000);
        assert_eq!(effective_duration_ms(ToastKind::Err, d), 0, "err 常驻");
        let long = ToastOpts {
            sticky: false,
            duration_ms: 15_000,
        };
        assert_eq!(effective_duration_ms(ToastKind::Ok, long), 15_000);
        let sticky = ToastOpts {
            sticky: true,
            duration_ms: 15_000,
        };
        assert_eq!(
            effective_duration_ms(ToastKind::Ok, sticky),
            0,
            "sticky 优先"
        );
    }

    /// TS `ui/toast.ts` 的 `ICONS` / `DURATION` 六态逐项对照（类名即 `.toast.<kind>`）。
    #[test]
    fn six_kinds_match_ts_icons_and_durations() {
        let d = ToastOpts::default();
        let table = [
            (ToastKind::Ok, "ok", "#i-ok-f", 4000),
            (ToastKind::Info, "info", "#i-info-f", 4000),
            (ToastKind::Warn, "warn", "#i-warn-f", 6000),
            (ToastKind::Err, "err", "#i-err-f", 0),
            (ToastKind::Sample, "sample", "#i-sample-f", 4000),
            (ToastKind::Unknown, "unknown", "#i-unknown", 4000),
        ];
        for (kind, class, icon, ms) in table {
            assert_eq!(kind.as_str(), class);
            assert_eq!(kind.icon(), icon, "{class}");
            assert_eq!(effective_duration_ms(kind, d), ms, "{class}");
        }
    }

    #[test]
    fn below_limit_nothing_is_evicted() {
        assert!(evictions(&[]).is_empty());
        assert!(evictions(&[false, false]).is_empty());
    }

    #[test]
    fn full_stack_evicts_oldest_unprotected_first() {
        // [撤销(带动作), 已保存, 已保存] + 新条 → 挤掉下标 1，不动带动作的那条
        assert_eq!(evictions(&[true, false, false]), vec![1]);
        assert_eq!(evictions(&[false, true, false]), vec![0]);
    }

    #[test]
    fn protected_stack_may_grow_to_five_then_evicts_oldest() {
        assert!(
            evictions(&[true, true, true]).is_empty(),
            "全受保护可超过 3 条"
        );
        assert!(evictions(&[true, true, true, true]).is_empty());
        assert_eq!(evictions(&[true, true, true, true, true]), vec![0]);
    }

    #[test]
    fn overfull_stack_evicts_repeatedly() {
        // 4 条（1 受保护）+ 新条 → 挤到只剩 2 条：先挤两条可挤的
        assert_eq!(evictions(&[false, true, false, false]), vec![0, 2]);
    }
}
