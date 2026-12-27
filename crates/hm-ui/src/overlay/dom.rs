//! 悬浮层各面板共用的命令式 DOM 构造与属性同步助手，统一以 `#[inline(never)]` 折叠重复的 WebIDL 调用。

use web_sys::{Document, Element};

pub(crate) const SVG_NS: &str = "http://www.w3.org/2000/svg";

#[inline(never)]
pub(crate) fn dom_el(doc: &Document, tag: &str, class: &str) -> Option<Element> {
    let el = doc.create_element(tag).ok()?;
    if !class.is_empty() {
        el.set_class_name(class);
    }
    Some(el)
}

#[inline(never)]
pub(crate) fn dom_text(doc: &Document, tag: &str, class: &str, text: &str) -> Option<Element> {
    let el = dom_el(doc, tag, class)?;
    el.set_text_content(Some(text));
    Some(el)
}

#[inline(never)]
pub(crate) fn dom_tip(el: &Element, tip: Option<&str>) {
    if let Some(t) = tip {
        let _ = el.set_attribute("data-tip", t);
        let _ = el.set_attribute("title", t);
    }
}

#[inline(never)]
pub(crate) fn dom_svg_use(doc: &Document, svg_cls: &str, href: &str) -> Option<Element> {
    let svg = doc.create_element_ns(Some(SVG_NS), "svg").ok()?;
    let _ = svg.set_attribute("class", svg_cls);
    let _ = svg.set_attribute("aria-hidden", "true");
    let use_el = doc.create_element_ns(Some(SVG_NS), "use").ok()?;
    if !href.is_empty() {
        let _ = use_el.set_attribute("href", href);
    }
    let _ = svg.append_child(&use_el);
    Some(svg)
}

#[inline(never)]
pub(crate) fn append_svg_ic(doc: &Document, parent: &Element, href: &str) {
    if let Some(svg) = dom_svg_use(doc, "ic", href) {
        let _ = parent.append_child(&svg);
    }
}

#[inline(never)]
pub(crate) fn append_text_span(doc: &Document, parent: &Element, text: &str) {
    if let Some(sp) = dom_text(doc, "span", "", text) {
        let _ = parent.append_child(&sp);
    }
}

/// 属性值不同才写；`None` 表示摘掉。
#[inline(never)]
pub(crate) fn sync_attr(el: &Element, name: &str, value: Option<&str>) {
    if el.get_attribute(name).as_deref() == value {
        return;
    }
    let _ = match value {
        Some(v) => el.set_attribute(name, v),
        None => el.remove_attribute(name),
    };
}

#[inline(never)]
pub(crate) fn sync_text(el: &Element, text: &str) {
    if el.text_content().as_deref() != Some(text) {
        el.set_text_content(Some(text));
    }
}
