//! 两窗共用的提示锚点观察器：反应式标题在悬停期间进入暂存，离开前收完尚未投递的改写。

use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

pub(crate) const TIP_ATTRS: [&str; 4] = [
    "data-tip",
    "data-tip-kv",
    "data-tip-legend",
    "data-tip-title",
];

const WATCHED_ATTRS: [&str; 5] = [
    "title",
    "data-tip",
    "data-tip-kv",
    "data-tip-title",
    "data-tip-legend",
];

/// 有暂存且节点没有更新后的标题时才恢复；观察器不可用时也不覆盖新的属性。
pub(crate) fn title_to_restore(stashed: Option<String>, anchor_has_title: bool) -> Option<String> {
    stashed.filter(|_| !anchor_has_title)
}

/// `None` 不改暂存；`Some(None)` 清空暂存。提示整条清空时，删除一个已摘掉的 title 不会产生记录。
fn restash(retitled: bool, current: Option<String>, still_tip: bool) -> Option<Option<String>> {
    if retitled {
        Some(current)
    } else if still_tip {
        None
    } else {
        Some(None)
    }
}

/// 每个提示委托懒建一只观察器；回调与窗口同寿，悬停切换只重新观察锚点。
#[derive(Default)]
pub(crate) struct TipObserver(Option<web_sys::MutationObserver>);

impl TipObserver {
    pub(crate) const fn new() -> Self {
        Self(None)
    }

    pub(crate) fn watch(&mut self, target: &web_sys::Element, changed: fn(&JsValue)) {
        if self.0.is_none() {
            let cb = Closure::<dyn FnMut(JsValue)>::new(move |records: JsValue| changed(&records));
            let Ok(observer) = web_sys::MutationObserver::new(cb.as_ref().unchecked_ref()) else {
                return;
            };
            cb.forget();
            self.0 = Some(observer);
        }
        let Some(observer) = &self.0 else {
            return;
        };
        observer.disconnect();
        let init = web_sys::MutationObserverInit::new();
        init.set_attributes(true);
        let filter = js_sys::Array::new();
        for name in WATCHED_ATTRS {
            filter.push(&JsValue::from_str(name));
        }
        init.set_attribute_filter(&JsValue::from(filter));
        if let Err(err) = observer.observe_with_options(target, &init) {
            leptos::logging::warn!("[hm-ui] tip 锚点观察失败：{err:?}");
        }
    }

    /// 接收外部对 title / 提示属性的改写，摘掉新的原生 title，避免与自绘提示重叠。
    pub(crate) fn title_change(
        &self,
        records: &JsValue,
        anchor: &web_sys::Element,
    ) -> Option<Option<String>> {
        let retitled = records.dyn_ref::<js_sys::Array>().is_none_or(|list| {
            list.iter().any(|rec| {
                rec.unchecked_into::<web_sys::MutationRecord>()
                    .attribute_name()
                    .as_deref()
                    == Some("title")
            })
        });
        let still_tip = TIP_ATTRS.iter().any(|name| anchor.has_attribute(name));
        let change = restash(retitled, anchor.get_attribute("title"), still_tip);
        if matches!(change, Some(Some(_))) {
            let _removed = anchor.remove_attribute("title");
            // 自己摘 title 的记录不回灌为「外部清空了标题」。
            if let Some(observer) = &self.0 {
                let _own = observer.take_records();
            }
        }
        change
    }

    /// 改属性后同一任务内移开时，MutationObserver 尚未回调；先收记录再断开，不能恢复旧标题。
    pub(crate) fn finish(&self, anchor: Option<&web_sys::Element>) -> Option<Option<String>> {
        let observer = self.0.as_ref()?;
        let records = observer.take_records();
        let change = if records.length() == 0 {
            None
        } else {
            anchor.and_then(|anchor| self.title_change(records.as_ref(), anchor))
        };
        observer.disconnect();
        change
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restash_follows_title_records_and_cleared_tips() {
        let s = |v: &str| Some(v.to_owned());
        assert_eq!(restash(true, s("取消置顶"), true), Some(s("取消置顶")));
        assert_eq!(restash(true, None, true), Some(None));
        assert_eq!(restash(true, s("新"), false), Some(s("新")));
        assert_eq!(restash(false, None, true), None, "只改提示：保留原生标题");
        assert_eq!(restash(false, None, false), Some(None), "提示整条清空");
    }

    #[test]
    fn watched_attrs_cover_title_and_every_tip_template() {
        assert!(WATCHED_ATTRS.contains(&"title"));
        for attr in TIP_ATTRS {
            assert!(WATCHED_ATTRS.contains(&attr), "{attr}");
        }
        assert_eq!(WATCHED_ATTRS.len(), TIP_ATTRS.len() + 1);
    }
}
