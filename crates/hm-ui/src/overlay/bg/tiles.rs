//! 随从池行卡图懒加载（审计 C-41）：TS `shared/dom.ts` `makeTileLazyLoader` + `overlayBg/state.ts` 的共享实例
//! `bgPoolTiles`（`rootMargin: '120px'`，root = 视口）。
//!
//! - 行挂上时（[`prepare`]）：本窗口已回填过的卡图（IR2-H-14，只记 cardId，窗口生命期内不清）直接写背景；否则背景留空、
//!   挂 `data-tile-src = cardId` 交给观察器，进入视口（含 120px 预读）才写 `background-image`、摘掉 `data-tile-src`、
//!   停止观察这一行。
//! - 行卸下时（[`forget`]）：停止观察（TS 在整建前 `reset()` 断开全部旧目标；这里行是逐行建 / 拆的，逐行断开），
//!   不让脱离文档的行留在观察器里。
//! - 环境没有 `IntersectionObserver` 时同步写背景（TS 兜底）。
//!
//! web-sys 没开 `IntersectionObserver` 特性，照 `pages/decklib/dom.rs` 的惯例经 `js_sys::Reflect` 构造与调用，不改 Cargo.toml。

use std::cell::RefCell;
use std::collections::HashSet;

use js_sys::{Array, Function, Object, Reflect};
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

use crate::bridge;
use crate::components::card_art_tile_css;

/// 待回填的卡图 id 挂在行上的属性（TS `row.dataset.tileSrc`）。
const TILE_SRC_ATTR: &str = "data-tile-src";
/// 预读边距（TS `makeTileLazyLoader(rootMargin = '120px')`）。
const ROOT_MARGIN: &str = "120px";

/// 行挂上时怎么写卡图（TS `TileLazyLoader.prepare` 的两支 + 无观察器兜底）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TilePlan {
    /// 立即写背景：没有观察器，或这张卡图本窗口已回填过
    Now,
    /// 背景留空、挂 `data-tile-src`，进视口再写
    Defer,
}

fn tile_plan(has_observer: bool, already_loaded: bool) -> TilePlan {
    if has_observer && !already_loaded {
        TilePlan::Defer
    } else {
        TilePlan::Now
    }
}

/// 观察器与它的回调（同寿命）+ 已回填过的卡图。
struct LazyTiles {
    /// `None` = 环境没有 `IntersectionObserver`
    observer: Option<JsValue>,
    _callback: Option<Closure<dyn FnMut(JsValue)>>,
    loaded: HashSet<String>,
}

thread_local! {
    /// 本窗口一份（同 TS 模块级 `bgPoolTiles`），第一次 [`prepare`] 时建
    static TILES: RefCell<Option<LazyTiles>> = const { RefCell::new(None) };
}

fn set_tile(row: &web_sys::HtmlElement, card_id: &str) {
    let css = card_art_tile_css(card_id);
    if let Err(err) = web_sys::HtmlElement::style(row).set_property("background-image", &css) {
        leptos::logging::warn!("[hm-ui] 随从池卡图写入失败：{err:?}");
    }
}

/// 观察器实例与它的回调闭包（闭包须与观察器同寿）。
type ObserverParts = (Option<JsValue>, Option<Closure<dyn FnMut(JsValue)>>);

/// 建观察器（TS `new IntersectionObserver(cb, { rootMargin })`）；环境没有时两项都是 `None`。
fn new_observer() -> ObserverParts {
    let ctor = web_sys::window()
        .and_then(|w| Reflect::get(&w, &JsValue::from_str("IntersectionObserver")).ok())
        .and_then(|c| c.dyn_into::<Function>().ok());
    let Some(ctor) = ctor else {
        return (None, None);
    };
    let callback = Closure::<dyn FnMut(JsValue)>::new(on_entries);
    let opts = Object::new();
    // Reflect::set 只在目标不是对象时失败，这里恒为新建的普通对象
    let _set = Reflect::set(
        &opts,
        &JsValue::from_str("rootMargin"),
        &JsValue::from_str(ROOT_MARGIN),
    );
    let args = Array::of2(callback.as_ref(), &opts);
    match Reflect::construct(&ctor, &args) {
        Ok(observer) => (Some(observer), Some(callback)),
        Err(err) => {
            leptos::logging::warn!("[hm-ui] 随从池卡图观察器创建失败：{err:?}");
            (None, None)
        }
    }
}

/// 观察回调（TS `makeTileLazyLoader` 的回调）：进入视口的行回填背景、记进已回填、摘 `data-tile-src`，停止观察。
fn on_entries(entries: JsValue) {
    let list = Array::from(&entries);
    for i in 0..list.length() {
        let entry = list.get(i);
        let hit = Reflect::get(&entry, &JsValue::from_str("isIntersecting"))
            .ok()
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        if !hit {
            continue;
        }
        let Some(row) = Reflect::get(&entry, &JsValue::from_str("target"))
            .ok()
            .and_then(|t| t.dyn_into::<web_sys::HtmlElement>().ok())
        else {
            continue;
        };
        if let Some(id) = row.get_attribute(TILE_SRC_ATTR) {
            set_tile(&row, &id);
            let _removed = row.remove_attribute(TILE_SRC_ATTR);
            TILES.with_borrow_mut(|t| {
                if let Some(t) = t.as_mut() {
                    t.loaded.insert(id);
                }
            });
        }
        forget(&row);
    }
}

/// 行挂上时调（`card_id` 非空）：见模块头。
pub(super) fn prepare(row: &web_sys::HtmlElement, card_id: &str) {
    let plan = TILES.with_borrow_mut(|slot| {
        let tiles = slot.get_or_insert_with(|| {
            let (observer, callback) = new_observer();
            LazyTiles {
                observer,
                _callback: callback,
                loaded: HashSet::new(),
            }
        });
        let plan = tile_plan(tiles.observer.is_some(), tiles.loaded.contains(card_id));
        if plan == TilePlan::Defer {
            if let Some(observer) = &tiles.observer {
                // observe 只在实参不是元素时抛，行恒为元素
                let _observed = bridge::call_js_method(observer, "observe", &Array::of1(row));
            }
        }
        plan
    });
    match plan {
        TilePlan::Now => {
            set_tile(row, card_id);
            let _removed = row.remove_attribute(TILE_SRC_ATTR);
        }
        TilePlan::Defer => {
            let _cleared = web_sys::HtmlElement::style(row).remove_property("background-image");
            let _marked = row.set_attribute(TILE_SRC_ATTR, card_id);
        }
    }
}

/// 行卸下（或已回填）时停止观察。
pub(super) fn forget(row: &web_sys::HtmlElement) {
    TILES.with_borrow(|slot| {
        if let Some(observer) = slot.as_ref().and_then(|t| t.observer.as_ref()) {
            // unobserve 只在实参不是元素时抛，行恒为元素
            let _unobserved = bridge::call_js_method(observer, "unobserve", &Array::of1(row));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// TS `makeTileLazyLoader`：没有观察器同步写；本窗口回填过的同一张直接写（IR2-H-14，不先清空等下一帧）；其余等进视口。
    #[test]
    fn tile_plan_follows_ts_lazy_loader() {
        assert_eq!(
            tile_plan(false, false),
            TilePlan::Now,
            "无 IntersectionObserver 兜底"
        );
        assert_eq!(tile_plan(false, true), TilePlan::Now);
        assert_eq!(tile_plan(true, true), TilePlan::Now, "已回填过");
        assert_eq!(tile_plan(true, false), TilePlan::Defer);
    }

    /// 与 TS 同名属性 / 同一预读边距（D2 探针比 `data-tile-src`）。
    #[test]
    fn lazy_tile_constants_match_ts() {
        assert_eq!(TILE_SRC_ATTR, "data-tile-src", "TS row.dataset.tileSrc");
        assert_eq!(
            ROOT_MARGIN, "120px",
            "TS makeTileLazyLoader 缺省 rootMargin"
        );
    }
}
