//! 帧驱动与打点（台账 §5.1 批 4「帧应用耗时 p95 ≤ 2 ms ⚑」的实测工具）。
//!
//! 每 `interval` 毫秒（缺省 16）驱动一帧：
//!   1. `performance.now()` 记 t0；
//!   2. `apply()`：把下一帧写进信号（`json` 模式先 `serde_json::from_str` 整帧）；
//!   3. 向 `MessageChannel` 投一条消息。Leptos 的渲染副作用在微任务里跑，消息回调是下一个宏任务，
//!      所以回调开头的 t1 已包含本帧全部 DOM 写入（**帧应用耗时** = t1 − t0）；
//!   4. 回调里再读一次 `body.offsetHeight` 强制样式 / 布局，t2 − t1 记为**布局耗时**（单列，不混进应用耗时）；
//!   5. `prepare()` 在计时窗口之外生成下一帧（改数据、`json` 模式的序列化）。
//!
//! 渲染探针（r15 s3-probe，只多记不改窗口）：计时帧在 t0 **之前**确保有一个探针 rAF 在途——上一个还没回调就复用它，
//! 不再叠注册（NEW-r15a-ovl-perf-2-02，[`arm_raf`]），回调只记时刻 tr（不读布局）；
//! 另记 `apply()` 同步返回时刻。汇总多出 `syncMs`（同步段 = 返回时刻 − t0）、`rafInWindowShare`（rAF 落进
//! (t0, t1] 的帧占比，落窗即本帧样式 / 布局 / 绘制整段计进了应用耗时）、`rafLagMs`（落窗帧的 tr − t0）、
//! `applyMsRaf` / `applyMsNoRaf`（落窗 / 未落窗两组的应用耗时），见 [`raf_lag`] / [`RafSplit`]。
//!
//! 结果写进隐藏节点 `#hm-perf`（`data-state` = off / waiting / warmup / running / done，统计值在 data-*
//! 与 textContent 的 JSON 里）并打到 console，供 CDP / playwright 读取（`hm-browser measure`）。

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

use crate::boot::{Params, Ready};

/// 页面提供的两段帧逻辑。
pub struct FrameHooks {
    /// 计时窗口外：生成下一帧
    pub prepare: Box<dyn FnMut()>,
    /// 计时窗口内：把帧写进界面
    pub apply: Box<dyn FnMut()>,
}

struct Driver {
    page: &'static str,
    mode: &'static str,
    frames: u32,
    warmup: u32,
    interval_ms: u32,
    ready: Rc<Ready>,
    hooks: RefCell<FrameHooks>,
    perf: web_sys::Performance,
    /// 投递端（每帧 postMessage）
    port: web_sys::MessagePort,
    /// 接收端：挂着 onmessage，这里只持有引用，保证它与投递端同寿
    receiver: web_sys::MessagePort,
    node: web_sys::HtmlElement,
    primed: Cell<bool>,
    pending: Cell<bool>,
    done: Cell<bool>,
    seen: Cell<u32>,
    t0: Cell<f64>,
    /// `apply()` 同步返回的时刻（渲染探针）
    sync_at: Cell<f64>,
    /// 最近一次探针 rAF 回调的时刻（从没回调过是 NaN）
    raf_at: Cell<f64>,
    /// 探针 rAF 在途（已注册、还没回调）：在途时计时帧复用它，不再注册（[`arm_raf`]）
    raf_armed: Cell<bool>,
    started_at: Cell<f64>,
    apply_ms: RefCell<Vec<f64>>,
    layout_ms: RefCell<Vec<f64>>,
    /// 逐帧同步段（返回时刻 − t0）
    sync_ms: RefCell<Vec<f64>>,
    /// 逐帧 rAF 落窗时的 tr − t0（未落窗 `None`），与 `apply_ms` 逐项对齐
    raf_lag: RefCell<Vec<Option<f64>>>,
    interval: Cell<Option<crate::timers::Timer>>,
}

/// 结果节点 `<div id="hm-perf" hidden>`，直接挂在 body 上（不进 Leptos 视图，免得打点本身成为被测对象）。
fn perf_node() -> Option<web_sys::HtmlElement> {
    let doc = web_sys::window()?.document()?;
    let node = doc
        .create_element("div")
        .ok()?
        .dyn_into::<web_sys::HtmlElement>()
        .ok()?;
    node.set_id("hm-perf");
    node.set_hidden(true);
    doc.body()?.append_child(&node).ok()?;
    Some(node)
}

fn set_data(node: &web_sys::HtmlElement, key: &str, value: &str) {
    if let Err(err) = node.set_attribute(key, value) {
        leptos::logging::warn!("[hm-ui] 写 #hm-perf {key} 失败：{err:?}");
    }
}

/// 启动帧驱动。`frames == 0` 时只写 `data-state="off"`（静态页，截图对拍用）。
pub fn start(params: &Params, ready: Rc<Ready>, hooks: FrameHooks) {
    let Some(node) = perf_node() else {
        leptos::logging::warn!("[hm-ui] 建不出 #hm-perf 节点，帧驱动不启动");
        return;
    };
    set_data(&node, "data-page", params.page.as_str());
    set_data(&node, "data-mode", params.mode.as_str());
    if params.frames == 0 {
        set_data(&node, "data-state", "off");
        return;
    }
    let Some(perf) = web_sys::window().and_then(|w| w.performance()) else {
        set_data(&node, "data-state", "error");
        return;
    };
    let channel = match web_sys::MessageChannel::new() {
        Ok(c) => c,
        Err(err) => {
            leptos::logging::warn!("[hm-ui] MessageChannel 不可用：{err:?}");
            set_data(&node, "data-state", "error");
            return;
        }
    };
    set_data(&node, "data-state", "waiting");
    let driver = Rc::new(Driver {
        page: params.page.as_str(),
        mode: params.mode.as_str(),
        frames: params.frames,
        warmup: params.warmup,
        interval_ms: params.interval_ms,
        ready,
        hooks: RefCell::new(hooks),
        perf,
        port: channel.port2(),
        receiver: channel.port1(),
        node,
        primed: Cell::new(false),
        pending: Cell::new(false),
        done: Cell::new(false),
        seen: Cell::new(0),
        t0: Cell::new(0.0),
        sync_at: Cell::new(0.0),
        raf_at: Cell::new(f64::NAN),
        raf_armed: Cell::new(false),
        started_at: Cell::new(0.0),
        apply_ms: RefCell::new(Vec::with_capacity(params.frames as usize)),
        layout_ms: RefCell::new(Vec::with_capacity(params.frames as usize)),
        // 探针两列不预留：扩容只发生在 on_message 的 t2 之后，不进窗口
        sync_ms: RefCell::new(Vec::new()),
        raf_lag: RefCell::new(Vec::new()),
        interval: Cell::new(None),
    });

    let on_message = {
        let driver = Rc::clone(&driver);
        Closure::<dyn FnMut(JsValue)>::new(move |_ev: JsValue| driver.on_message())
    };
    driver
        .receiver
        .set_onmessage(Some(on_message.as_ref().unchecked_ref()));
    // 端口与回调伴随页面整个生命周期
    on_message.forget();

    // 渲染探针的 rAF 回调：只记时刻，不读布局。整页只建这一个，交给 JS GC（同 `timers::interval_boxed`），
    // finish 后仍在途的那次 rAF 不会调到已释放的闭包
    let on_raf: js_sys::Function = {
        let driver = Rc::clone(&driver);
        Closure::<dyn FnMut()>::new(move || {
            driver.raf_at.set(driver.perf.now());
            driver.raf_armed.set(false);
        })
        .into_js_value()
        .unchecked_into()
    };
    let tick = {
        let driver = Rc::clone(&driver);
        move || driver.tick(&on_raf)
    };
    match crate::timers::interval(tick, Duration::from_millis(u64::from(params.interval_ms))) {
        Ok(handle) => driver.interval.set(Some(handle)),
        Err(err) => {
            leptos::logging::warn!("[hm-ui] setInterval 失败：{err:?}");
            set_data(&driver.node, "data-state", "error");
        }
    }
}

impl Driver {
    fn tick(&self, on_raf: &js_sys::Function) {
        if self.done.get() || self.pending.get() {
            return;
        }
        if !self.ready.all() {
            set_data(&self.node, "data-wait", &self.ready.describe());
            return;
        }
        if !self.primed.get() {
            // 首个就绪拍：只生成第一帧，不计时
            self.primed.set(true);
            let _cleared = self.node.remove_attribute("data-wait");
            set_data(&self.node, "data-state", "warmup");
            let mut hooks = self.hooks.borrow_mut();
            (hooks.prepare)();
            return;
        }
        // 渲染探针：t0 之前确保有一个 rAF 在途（注册本身不进窗口）；上一个还没回调就复用，不叠注册
        if arm_raf(&self.raf_armed) {
            let registered = web_sys::window().and_then(|w| w.request_animation_frame(on_raf).ok());
            self.raf_armed.set(registered.is_some());
        }
        let t0 = self.perf.now();
        self.t0.set(t0);
        if self.seen.get() == self.warmup {
            // 第一个计入统计的帧：在 apply 之前翻成 running，外部 MutationObserver 按这个状态只数计入帧的 DOM 变更
            self.started_at.set(t0);
            set_data(&self.node, "data-state", "running");
        }
        {
            let mut hooks = self.hooks.borrow_mut();
            (hooks.apply)();
        }
        self.sync_at.set(self.perf.now());
        self.pending.set(true);
        if let Err(err) = self.port.post_message(&JsValue::from(0)) {
            leptos::logging::warn!("[hm-ui] postMessage 失败：{err:?}");
            self.pending.set(false);
        }
    }

    fn on_message(&self) {
        let t1 = self.perf.now();
        // 强制样式 / 布局：读一次几何
        let _height = web_sys::window()
            .and_then(|w| w.document())
            .and_then(|d| d.body())
            .map(|b| b.offset_height());
        let t2 = self.perf.now();
        self.pending.set(false);
        let seen = self.seen.get() + 1;
        self.seen.set(seen);
        if seen > self.warmup {
            let t0 = self.t0.get();
            self.apply_ms.borrow_mut().push(t1 - t0);
            self.layout_ms.borrow_mut().push(t2 - t1);
            self.sync_ms.borrow_mut().push(self.sync_at.get() - t0);
            self.raf_lag
                .borrow_mut()
                .push(raf_lag(t0, self.raf_at.get(), t1));
        }
        let measured = self.apply_ms.borrow().len() as u32;
        if measured >= self.frames {
            self.finish(t2);
            return;
        }
        if measured > 0 && measured.is_multiple_of(60) {
            set_data(&self.node, "data-progress", &measured.to_string());
        }
        let mut hooks = self.hooks.borrow_mut();
        (hooks.prepare)();
    }

    fn finish(&self, now: f64) {
        self.done.set(true);
        if let Some(handle) = self.interval.take() {
            handle.clear();
        }
        let apply = Stats::of(&self.apply_ms.borrow());
        let layout = Stats::of(&self.layout_ms.borrow());
        let sync = Stats::of(&self.sync_ms.borrow());
        let split = RafSplit::of(&self.apply_ms.borrow(), &self.raf_lag.borrow());
        let wall = now - self.started_at.get();
        // 键值表一次收成对象（比逐键 `json!` 省码，s3-probe 的体积账）；键与取值同原 `json!` 写法
        let fields: [(&str, serde_json::Value); 13] = [
            ("page", self.page.into()),
            ("mode", self.mode.into()),
            ("frames", apply.count.into()),
            ("warmup", self.warmup.into()),
            ("intervalMs", self.interval_ms.into()),
            ("wallMs", round3(wall).into()),
            ("applyMs", apply.to_json()),
            ("layoutMs", layout.to_json()),
            ("syncMs", sync.to_json()),
            ("rafInWindowShare", round3(split.share()).into()),
            ("rafLagMs", Stats::of(&split.lag).to_json()),
            ("applyMsRaf", Stats::of(&split.raf).to_json()),
            ("applyMsNoRaf", Stats::of(&split.no_raf).to_json()),
        ];
        let text =
            serde_json::Value::Object(fields.into_iter().map(|(k, v)| (k.to_owned(), v)).collect())
                .to_string();
        let node = &self.node;
        set_data(node, "data-frames", &apply.count.to_string());
        set_data(node, "data-avg-ms", &format!("{:.3}", apply.avg));
        set_data(node, "data-p50-ms", &format!("{:.3}", apply.p50));
        set_data(node, "data-p95-ms", &format!("{:.3}", apply.p95));
        set_data(node, "data-max-ms", &format!("{:.3}", apply.max));
        set_data(node, "data-layout-avg-ms", &format!("{:.3}", layout.avg));
        set_data(node, "data-layout-max-ms", &format!("{:.3}", layout.max));
        node.set_text_content(Some(&text));
        set_data(node, "data-state", "done");
        leptos::logging::log!("[hm-ui perf] {text}");
    }
}

/// 探针 rAF 要不要新注册（NEW-r15a-ovl-perf-2-02）：已有一个在途（注册了、还没回调）就复用它、返回 `false`；否则记为
/// 在途、返回 `true`。改前每个计时帧都注册一次：计时拍比渲染机会密（间隔短于刷新周期、窗口被遮挡 rAF 暂停而
/// setInterval 照走）时回调成串叠在同一个渲染机会上，探针自己多要渲染，`rafInWindowShare` / `applyMsRaf` 偏高。
/// 在途的那个落进哪一帧的窗口就算哪一帧（落窗判定只看回调时刻 tr，与在哪一拍注册无关）。
fn arm_raf(armed: &Cell<bool>) -> bool {
    !armed.replace(true)
}

/// 渲染落窗判定：探针 rAF 最近一次回调时刻 `tr` 落在测量窗口 (t0, t1] 内时返回 `tr − t0`，否则 `None`。
/// 落窗即本帧的 rAF 回调连同其后的样式 / 布局 / 绘制（同一个渲染任务）整段计进了应用耗时。左端开：上一帧遗留的
/// 回调（tr ≤ t0，粗化时钟下可能与 t0 同值）不算；从没回调过（NaN）不算。
fn raf_lag(t0: f64, tr: f64, t1: f64) -> Option<f64> {
    (t0 < tr && tr <= t1).then_some(tr - t0)
}

/// 按 rAF 是否落窗分组（输入与 `apply_ms` / `raf_lag` 逐项对齐）。
struct RafSplit {
    /// 落窗帧的应用耗时
    raf: Vec<f64>,
    /// 未落窗帧的应用耗时
    no_raf: Vec<f64>,
    /// 落窗帧的 tr − t0
    lag: Vec<f64>,
}

impl RafSplit {
    fn of(apply: &[f64], lag: &[Option<f64>]) -> Self {
        let mut split = Self {
            raf: Vec::new(),
            no_raf: Vec::new(),
            lag: Vec::new(),
        };
        for (&ms, &l) in apply.iter().zip(lag) {
            match l {
                Some(l) => {
                    split.raf.push(ms);
                    split.lag.push(l);
                }
                None => split.no_raf.push(ms),
            }
        }
        split
    }

    /// 落窗帧占比（无样本时 0）
    fn share(&self) -> f64 {
        self.raf.len() as f64 / (self.raf.len() + self.no_raf.len()).max(1) as f64
    }
}

fn round3(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0
}

/// 样本统计（毫秒）。
struct Stats {
    count: usize,
    avg: f64,
    p50: f64,
    p95: f64,
    max: f64,
}

impl Stats {
    fn of(samples: &[f64]) -> Self {
        if samples.is_empty() {
            return Self {
                count: 0,
                avg: 0.0,
                p50: 0.0,
                p95: 0.0,
                max: 0.0,
            };
        }
        let mut sorted = samples.to_vec();
        sorted.sort_by(f64::total_cmp);
        let pick = |q: f64| {
            let idx = ((sorted.len() - 1) as f64 * q).round() as usize;
            sorted[idx.min(sorted.len() - 1)]
        };
        Self {
            count: samples.len(),
            avg: samples.iter().sum::<f64>() / samples.len() as f64,
            p50: pick(0.5),
            p95: pick(0.95),
            max: sorted[sorted.len() - 1],
        }
    }

    fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "avg": round3(self.avg),
            "p50": round3(self.p50),
            "p95": round3(self.p95),
            "max": round3(self.max),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 落窗判定（r15 s3-probe）：窗口 (t0, t1] 左开右闭；上一帧遗留、窗口后、从没回调都不算。
    #[test]
    fn raf_lag_counts_only_callbacks_inside_window() {
        assert_eq!(raf_lag(10.0, 13.5, 18.0), Some(3.5));
        assert_eq!(raf_lag(10.0, 18.0, 18.0), Some(8.0));
        assert_eq!(raf_lag(10.0, 10.0, 18.0), None);
        assert_eq!(raf_lag(10.0, 4.0, 18.0), None);
        assert_eq!(raf_lag(10.0, 18.5, 18.0), None);
        assert_eq!(raf_lag(10.0, f64::NAN, 18.0), None);
    }

    /// NEW-r15a-ovl-perf-2-02：探针 rAF 至多一个在途——回调前的计时拍复用在途的那个、不叠注册；回调后下一拍再注册。
    /// 复用的那个落进哪一帧的窗口就记给哪一帧。
    #[test]
    fn probe_keeps_at_most_one_raf_in_flight() {
        let armed = Cell::new(false);
        let mut registered = 0;
        let mut tr = f64::NAN;
        let mut lags = Vec::new();
        // (t0, 这一拍之后到下一拍之前的 rAF 回调时刻, t1)：第 2、3 拍落在同一个渲染机会之前（拍比刷新密）
        for (t0, fired, t1) in [
            (0.0, None, 1.0),
            (8.0, None, 9.0),
            (12.0, Some(16.5), 17.0),
            (20.0, None, 21.0),
        ] {
            if arm_raf(&armed) {
                registered += 1;
            }
            if let Some(at) = fired {
                tr = at;
                armed.set(false);
            }
            lags.push(raf_lag(t0, tr, t1));
        }
        assert_eq!(
            registered, 2,
            "第 1 拍注册、第 2 / 3 拍复用、回调后第 4 拍再注册"
        );
        assert_eq!(lags, [None, None, Some(4.5), None]);
        assert!(armed.get(), "第 4 拍注册的那个回调前仍在途");
        assert!(!arm_raf(&armed));
    }

    /// 分组统计：两组按帧序各自收集，滞后只收落窗帧；占比按总帧数；分组后照旧走 `Stats`。
    #[test]
    fn raf_split_groups_apply_by_window() {
        let apply = [2.0, 7.5, 3.0, 9.0, 2.5];
        let lag = [None, Some(4.0), None, Some(5.5), None];
        let split = RafSplit::of(&apply, &lag);
        assert_eq!(split.raf, vec![7.5, 9.0]);
        assert_eq!(split.no_raf, vec![2.0, 3.0, 2.5]);
        assert_eq!(split.lag, vec![4.0, 5.5]);
        assert_eq!(split.share(), 0.4);
        let no_raf = Stats::of(&split.no_raf);
        assert_eq!((no_raf.p50, no_raf.p95, no_raf.max), (2.5, 3.0, 3.0));
        let empty = RafSplit::of(&[], &[]);
        assert_eq!(empty.share(), 0.0);
        assert_eq!(Stats::of(&empty.raf).count, 0);
    }
}
