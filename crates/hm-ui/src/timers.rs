//! 计时句柄原样存、原样清（r14-timers；fix13-tip 在 `app/delegates.rs` 的写法抽成共用助手，主窗包与悬浮层包共用）。
//!
//! leptos 的计时句柄是 **i32**：`TimeoutHandle(i32)` / `IntervalHandle(i32)`（leptos_dom 0.8.8 `helpers.rs:266` /
//! `:411`），挂计时走 web-sys `set_timeout_with_callback_and_timeout_and_arguments_0`（返回 `Result<i32, _>`，
//! `helpers.rs:320-326`），清除走 `clear_timeout_with_handle(i32)` / `clear_interval_with_handle(i32)`（`:272` / `:417`）。
//! wasm-bindgen 按 ToInt32 收 JS 返回值：D2 截图台（Playwright `clock.install`）的假时钟 id 从 1e12 起，
//! `1000000000011` 截成 `-727379957`，`clearTimeout` 清了个不存在的 id（静默无效）——去抖多跑、悬停计时到点照出、
//! toast / 宽限计时清不掉，截图里出现「只有 WASM 才有」的差异（fix13-tip 报告 §1 / §5）。真机 WebView2 / WKWebView
//! 的原生 id 是从 1 起的小整数，i32 装得下，不受影响。
//!
//! 这里同 TS 存 `ReturnType<typeof setTimeout>` 的原数：返回值是 JS 数值，按 f64 的位存进 [`Timer`]，清的时候把同一个
//! 数原样交回 `clearTimeout` / `clearInterval`。[`Timer`] 与 leptos 句柄一样是 `Copy` / `Send` / `Sync` / `Eq` / `Hash`，
//! 能照旧放进 `Cell` / `StoredValue` / `on_cleanup` 闭包 / 带 `Debug` 的结构体，调用点只换类型名与函数名。
//! 调用经 [`bridge::call_js_method`]（`Reflect.get` + `Reflect.apply`，不新增 wasm-bindgen 导入）。
//!
//! 只挂不清的「一次性」计时（leptos `set_timeout`、web-sys `set_timeout_with_callback`）不存句柄，不受截断影响，不必改。
//! 本文件测试守两层：id 不经 i32 由 `Timer::from_id` / `Timer::id` 的 `f64` 签名与 `Timer: Copy`（不持有 `Closure`）
//! 在编译期锁住；hm-ui 全部生产源码里不出现 leptos 的 i32 计时句柄、web-sys 的 i32 清除入口与 `once_into_js`
//! 由 crate 级扫描用例守（A10 白名单 K2）。

use std::panic::Location;
use std::time::Duration;

use js_sys::Array;
use wasm_bindgen::prelude::*;

use crate::bridge;

/// 在途计时：`setTimeout` / `setInterval` 返回的 JS 原数（不经 i32）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Timer {
    /// 计时 id（JS 数值）的 IEEE-754 位：按位存才能 `Eq` / `Hash`，取回即原数
    bits: u64,
    /// `setInterval` 挂的（清除用 `clearInterval`）
    repeat: bool,
}

impl Timer {
    fn from_id(id: f64, repeat: bool) -> Self {
        Self {
            bits: id.to_bits(),
            repeat,
        }
    }

    /// 当初 `setTimeout` / `setInterval` 返回的那个数（[`crate::fatal`] 主窗 panic 的「取消自动重载」要把它绑进
    /// `clearTimeout`，trap 之后由 JS 自己撤）。
    pub(crate) fn id(self) -> f64 {
        f64::from_bits(self.bits)
    }

    /// 撤销这只计时：`clearTimeout` / `clearInterval` 收到的是挂计时时返回的原数。已到点 / 已清过的再清是空操作。
    pub(crate) fn clear(&self) {
        let method = if self.repeat {
            "clearInterval"
        } else {
            "clearTimeout"
        };
        if let Some(win) = web_sys::window() {
            let id = Array::of1(&JsValue::from_f64(self.id()));
            let _cleared = bridge::call_js_method(win.as_ref(), method, &id);
        }
    }
}

/// `Duration` → 毫秒数（同 leptos 取整到毫秒：`duration.as_millis()`）。
fn millis(d: Duration) -> f64 {
    d.as_millis() as f64
}

/// 挂计时的共用段（非泛型；各调用点只多一次装箱）：`window[method](cb, ms)`，返回值按原数收进 [`Timer`]。
/// HTML 规范里 `setTimeout` / `setInterval` 返回数值，WebView 与假时钟都是；万一不是数值，当失败把原值交回调用方。
fn arm(method: &str, cb: &JsValue, ms: f64, repeat: bool) -> Result<Timer, JsValue> {
    let win = web_sys::window().ok_or(JsValue::UNDEFINED)?;
    let args = Array::of2(cb, &JsValue::from_f64(ms));
    let id = bridge::call_js_method(win.as_ref(), method, &args)?;
    id.as_f64().map(|n| Timer::from_id(n, repeat)).ok_or(id)
}

/// 挂计时失败落一条带调用点的控制台告警（调用方不再各记一遍）。
fn warn_failed(method: &str, at: &Location<'_>, err: &JsValue) {
    leptos::logging::warn!("[hm-ui] {method} 失败（{at}）：{err:?}");
}

/// `setTimeout(cb, delay)`，返回原样 id 的句柄（替代 leptos `set_timeout_with_handle`）；挂不上时在这里记日志（带调用点）
/// 并返回 `None`，调用方不再各记一遍。
#[track_caller]
pub(crate) fn timeout(cb: impl FnOnce() + 'static, delay: Duration) -> Option<Timer> {
    let armed = timeout_boxed(Box::new(cb), delay);
    if let Err(err) = &armed {
        warn_failed("setTimeout", Location::caller(), err);
    }
    armed.ok()
}

fn timeout_boxed(cb: Box<dyn FnOnce()>, delay: Duration) -> Result<Timer, JsValue> {
    // 同 leptos `closure_once`（`helpers.rs:150-161`）：FnMut 包 FnOnce 的 `Closure::new` + `into_js_value()`，JS 函数被
    // 回收时 Rust 闭包随之释放，被 clear 取消、从未调用的计时也一样（R13-X10，与 int/r13 49ef34b1 的 tip 计时同写法）。
    // 不用 `Closure::once_into_js`：它只在被调用时释放，取消的计时（去抖 / 悬停最常见）连同捕获的元素永久泄漏。
    // 也不把 `Closure` 存进 [`Timer`]、clear 时 drop：回调里嵌套触发 clear 会 drop 正在执行的闭包（[`Timer`] 只存 id）。
    let mut cb = Some(cb);
    let js = Closure::<dyn FnMut()>::new(move || {
        if let Some(cb) = cb.take() {
            // 同 leptos：调试构建里回调在「非响应区」跑，回调里读信号不报「在响应上下文外读取」的告警
            #[cfg(debug_assertions)]
            let _zone = leptos::reactive::diagnostics::SpecialNonReactiveZone::enter();
            cb();
        }
    })
    .into_js_value();
    arm("setTimeout", &js, millis(delay), false)
}

/// `setInterval(cb, every)`，返回原样 id 的句柄（替代 leptos `set_interval_with_handle`）；挂不上时在这里记日志（带调用点）
/// 并返回 `None`，调用方不再各记一遍。
#[track_caller]
pub(crate) fn interval(cb: impl FnMut() + 'static, every: Duration) -> Option<Timer> {
    let armed = interval_boxed(Box::new(cb), every);
    if let Err(err) = &armed {
        warn_failed("setInterval", Location::caller(), err);
    }
    armed.ok()
}

fn interval_boxed(mut cb: Box<dyn FnMut()>, every: Duration) -> Result<Timer, JsValue> {
    // 回调交给 JS GC（同 leptos `set_interval_with_handle`，`helpers.rs:469`）
    let js = Closure::<dyn FnMut()>::new(move || {
        #[cfg(debug_assertions)]
        let _zone = leptos::reactive::diagnostics::SpecialNonReactiveZone::enter();
        cb();
    })
    .into_js_value();
    arm("setInterval", &js, millis(every), true)
}

/// `setTimeout(f, ms)`：回调是现成的 JS 函数（[`crate::fatal`] 的收起回调是纯 JS 绑定函数，到点不回 wasm）。
pub(crate) fn timeout_js(cb: &js_sys::Function, ms: f64) -> Result<Timer, JsValue> {
    arm("setTimeout", cb.as_ref(), ms, false)
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::path::Path;

    use super::*;

    /// fix13-tip 实测的那只假时钟 id：i32 截断后是 `-727379957`，这里存取都是原数。
    #[test]
    fn timer_keeps_raw_js_id() {
        let fake_clock_id = 1_000_000_000_011.0_f64;
        assert_eq!(
            (fake_clock_id as i64) as i32,
            -727_379_957,
            "i32 句柄会截断"
        );
        for id in [
            1.0,
            2_147_483_647.0,
            2_147_483_648.0,
            1e12,
            fake_clock_id,
            9_007_199_254_740_991.0,
        ] {
            let t = Timer::from_id(id, false);
            assert_eq!(t.id().to_bits(), id.to_bits(), "{id} 原样存取");
            assert_eq!(Timer::from_id(id, true).id().to_bits(), id.to_bits());
        }
    }

    /// 句柄身份：同 id 同种类相等；同 id 的 timeout / interval 不混（清除走的方法不同）。
    #[test]
    fn timer_identity_by_id_and_kind() {
        let a = Timer::from_id(1e12 + 1.0, false);
        assert_eq!(a, Timer::from_id(1e12 + 1.0, false));
        assert_ne!(a, Timer::from_id(1e12 + 2.0, false));
        assert_ne!(a, Timer::from_id(1e12 + 1.0, true));
        let set: HashSet<Timer> = [a, a, Timer::from_id(1e12 + 1.0, true)].into();
        assert_eq!(set.len(), 2);
    }

    /// 能顶替 leptos 句柄的那几条性质（`Cell::get` 要 `Copy`；`StoredValue` 缺省存储与 `on_cleanup` 闭包要
    /// `Send + Sync`；`matches::store::Book` 派生 `Debug`）。改成存 `JsValue` 会在这里编不过。
    #[test]
    fn timer_is_a_drop_in_for_leptos_handles() {
        fn drop_in<T: Copy + Send + Sync + Eq + std::hash::Hash + std::fmt::Debug + 'static>() {}
        drop_in::<Timer>();
        // A10（原 `timers_module_uses_raw_js_methods` 源码锁改 T）：id 进出都是 JS 数值原数，签名改成 i32 在这里编不过；
        // `Copy` 已排除句柄持有 `Closure`（clear 时 drop 闭包会砸掉正在执行的回调）
        let _: fn(f64, bool) -> Timer = Timer::from_id;
        let _: fn(Timer) -> f64 = Timer::id;
    }

    #[test]
    fn delay_rounds_down_to_whole_ms_like_leptos() {
        assert_eq!(millis(Duration::from_millis(350)), 350.0);
        assert_eq!(millis(Duration::from_micros(1_999)), 1.0);
        assert_eq!(millis(Duration::from_secs(30)), 30_000.0);
        assert_eq!(millis(Duration::ZERO), 0.0);
    }

    /// 一个源文件的非注释、非测试部分（`#[cfg(test)] mod tests` 之后整段不算；每行 `//` 起的注释去掉）。
    fn production_code(text: &str) -> String {
        let text = text.replace("\r\n", "\n");
        let head = text
            .split("#[cfg(test)]\nmod tests")
            .next()
            .unwrap_or_default();
        head.lines()
            .map(|l| l.split("//").next().unwrap_or_default())
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// `src/` 下全部 `.rs`（`*_tests.rs` 整个文件不算）：（相对 `src/` 的路径, [`production_code`]）。
    fn production_sources() -> Vec<(String, String)> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut stack = vec![root.clone()];
        let mut out = Vec::new();
        while let Some(dir) = stack.pop() {
            for entry in std::fs::read_dir(&dir).expect("读 src 目录") {
                let path = entry.expect("目录项").path();
                let rel = path
                    .strip_prefix(&root)
                    .expect("在 src 下")
                    .to_string_lossy()
                    .replace('\\', "/");
                if path.is_dir() {
                    stack.push(path);
                } else if path.extension().is_some_and(|e| e == "rs") && !rel.ends_with("_tests.rs")
                {
                    let text = std::fs::read_to_string(&path).expect("读源码");
                    out.push((rel, production_code(&text)));
                }
            }
        }
        out
    }

    /// A10 白名单：K2 crate 级 lint：扫 hm-ui 全部生产源码，禁 leptos 的 i32 计时句柄 / 挂计时入口、web-sys 的 i32
    /// 清除入口与 `once_into_js`（不写死某函数某段写法；原生测试无 JS 计时器可驱动行为）。
    /// 源码锁（r14-timers）：hm-ui 生产代码里不再出现 leptos 的 i32 计时句柄 / 挂计时入口与 web-sys 的 i32 清除入口，
    /// 要存句柄的计时一律经本模块（[`timeout`] / [`interval`] / [`timeout_js`]）。
    #[test]
    fn hm_ui_source_has_no_i32_timer_handles() {
        const BANNED: [&str; 7] = [
            "TimeoutHandle",
            "IntervalHandle",
            "set_timeout_with_handle",
            "set_interval_with_handle",
            "clear_timeout_with_handle",
            "clear_interval_with_handle",
            // R13-X10：只在被调用时释放，被 clear 取消的计时连同捕获的元素泄漏
            "once_into_js",
        ];
        let sources = production_sources();
        let mut hits = Vec::new();
        for (rel, code) in &sources {
            for banned in BANNED {
                if code.contains(banned) {
                    hits.push(format!("src/{rel}：{banned}"));
                }
            }
        }
        assert!(
            hits.is_empty(),
            "i32 计时句柄（D2 假时钟下清不掉）改用 crate::timers：\n{}",
            hits.join("\n")
        );
        // 扫描口径失效（目录变了 / 全被当成注释）时先红，不让上面空转成绿
        assert!(sources.len() > 50, "只扫到 {} 个源码文件", sources.len());
        let users = sources
            .iter()
            .filter(|(_, code)| code.contains("crate::timers::"))
            .count();
        assert!(users >= 10, "只有 {users} 个文件经 crate::timers 挂计时");
    }
}
