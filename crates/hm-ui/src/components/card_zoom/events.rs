//! 事件：document / window 上的悬停、焦点、指针、键盘与滚动委托（只挂一次），悬停计时，弹层的离开与点击；
//! 以及找锚点用的 DOM 小工具（悬停容器判定、按 cardId / 坐标找回锚点、可安全内插进属性选择器的 cardId）。

use super::*;

/// 文档级事件名与处理函数（统一在 `document` 上接管悬停 / 聚焦 / 按键 / 滚动）。
pub(super) type DocHandler = (&'static str, fn(&Event));

/// cardId 插入属性选择器前仅允许字母、数字、下划线与连字符。
pub(super) fn attr_value_safe(card_id: &str) -> bool {
    !card_id.is_empty()
        && card_id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

pub(super) fn pop_element() -> Option<HtmlElement> {
    store()?
        .pop_ref
        .try_get_untracked()
        .flatten()
        .map(HtmlElement::from)
}

pub(super) fn content_root() -> Option<Element> {
    let doc = document()?;
    doc.get_element_by_id(CONTENT_ID)
        .or_else(|| doc.body().map(Element::from))
}

pub(super) fn element_of(target: Option<EventTarget>) -> Option<Element> {
    target?.dyn_into::<Element>().ok()
}

pub(super) fn node_of(target: Option<EventTarget>) -> Option<Node> {
    target?.dyn_into::<Node>().ok()
}

pub(super) fn node_contains(parent: &Element, child: &Node) -> bool {
    parent.contains(Some(child))
}

pub(super) fn matches_closest(el: &Element, selector: &str) -> bool {
    el.closest(selector).ok().flatten().is_some()
}

/// 节点在不在悬停容器里：主窗是 `#content`（缺失时 body），悬浮层是 `OVERLAY_HOVER_CONTAINERS` 那几块。
pub(super) fn hover_root_contains(node: &Node) -> bool {
    match overlay() {
        Some(o) => (o.ops.in_hover_root)(&o, node),
        None => content_root().is_some_and(|root| root.contains(Some(node))),
    }
}

/// 事件目标是否位于当前宿主的悬停容器内。
pub(super) fn in_container(target: Option<EventTarget>) -> bool {
    node_of(target).is_some_and(|node| hover_root_contains(&node))
}

/// 找出容器内且不属于弹层本身的卡牌锚点。
pub(super) fn anchor_in_container(target: Option<EventTarget>) -> Option<Element> {
    let row = element_of(target)?.closest(ANCHOR_SEL).ok().flatten()?;
    let row_node: &Node = row.as_ref();
    if !hover_root_contains(row_node) {
        return None;
    }
    if pop_element().is_some_and(|pop| pop.contains(Some(row_node))) {
        return None;
    }
    Some(row)
}

/// 可编辑目标上按 Ctrl 不切换钉住。
pub(super) fn is_editable(target: Option<EventTarget>) -> bool {
    let Some(el) = element_of(target) else {
        return false;
    };
    matches!(el.tag_name().as_str(), "INPUT" | "TEXTAREA" | "SELECT")
        || el
            .dyn_ref::<HtmlElement>()
            .is_some_and(HtmlElement::is_content_editable)
}

/// 主窗在当前页签范围内按 cardId 查找锚点。
pub(super) fn find_anchor(card_id: &str) -> Option<Element> {
    if !attr_value_safe(card_id) {
        return None;
    }
    let doc = document()?;
    let selector = format!("[data-card-id=\"{card_id}\"]");
    match doc.query_selector(ACTIVE_TAB_SEL).ok().flatten() {
        Some(tab) => tab.query_selector(&selector).ok().flatten(),
        None => doc.query_selector(&selector).ok().flatten(),
    }
}

/// 找回锚点：主窗限当前 tab（[`find_anchor`]），悬浮层全文档。
pub(super) fn find_anchor_any(
    card_id: &str,
    entity_id: Option<&str>,
    side: Option<MatchSide>,
) -> Option<Element> {
    if entity_id.is_some() || side.is_some() {
        let list = document()?.query_selector_all(ANCHOR_SEL).ok()?;
        return (0..list.length())
            .filter_map(|i| list.item(i)?.dyn_into::<Element>().ok())
            .find(|el| anchor_matches_card(el, Some(card_id), entity_id, side));
    }
    match overlay() {
        Some(o) => (o.ops.find_anchor)(card_id),
        None => find_anchor(card_id),
    }
}

/// 程序化入口只给了矩形：按矩形中心找行（找到且 cardId 相符才认，用于读卡名 / 品质与后续跟随）。
pub(super) fn anchor_at_point(rect: &DomRect, card_id: &str) -> Option<Element> {
    let x = rect.left() + rect.width() / 2.0;
    let y = rect.top() + rect.height() / 2.0;
    let hit = document()?.element_from_point(x as f32, y as f32)?;
    let row = hit.closest(ANCHOR_SEL).ok().flatten()?;
    let inside_pop = pop_element().is_some_and(|pop| {
        let row_node: &Node = row.as_ref();
        pop.contains(Some(row_node))
    });
    (!inside_pop && row.get_attribute("data-card-id").unwrap_or_default() == card_id).then_some(row)
}

pub(super) fn take_pending_anchor(card_id: &str) -> Option<Element> {
    let el = with_session(|s| s.pending_anchor.take())?;
    (el.get_attribute("data-card-id").unwrap_or_default() == card_id).then_some(el)
}

pub(super) fn clear_hover_timer() {
    if let Some(handle) = with_session(|s| s.hover_timer.take()) {
        handle.clear();
    }
}

/// 已钉住、按住 Ctrl、移到另一锚点或移入弹层时保持显示。
pub(super) fn should_keep_on_leave(to: Option<&Element>, ctrl: bool) -> bool {
    if is_pinned() {
        return true;
    }
    if ctrl && pop_visible() {
        set_pinned(true);
        return true;
    }
    to.is_some_and(|el| matches_closest(el, ANCHOR_SEL) || matches_closest(el, pop_sel()))
}

pub(super) fn show_from_anchor(row: Element) {
    if !row.is_connected() {
        return;
    }
    // 延迟悬停期间行可能已被复用，身份必须在真正打开时读取。
    let card_id = row.get_attribute("data-card-id").unwrap_or_default();
    let rect = row.get_bounding_client_rect();
    with_session(|s| s.pending_anchor = Some(row));
    show_card_zoom(&card_id, rect);
}

pub(super) fn on_mouseover(ev: &Event) {
    let Some(me) = ev.dyn_ref::<MouseEvent>() else {
        return;
    };
    let Some(row) = anchor_in_container(ev.target()) else {
        return;
    };
    if node_of(me.related_target()).is_some_and(|from| node_contains(&row, &from)) {
        return;
    }
    clear_hover_timer();
    if let Some(handle) = crate::timers::timeout(move || show_from_anchor(row), HOVER_DELAY) {
        with_session(|s| s.hover_timer = Some(handle));
    }
}

pub(super) fn on_mouseout(ev: &Event) {
    let Some(me) = ev.dyn_ref::<MouseEvent>() else {
        return;
    };
    let Some(row) = anchor_in_container(ev.target()) else {
        return;
    };
    let to = me.related_target();
    if node_of(to.clone()).is_some_and(|n| node_contains(&row, &n)) {
        return;
    }
    clear_hover_timer();
    if should_keep_on_leave(element_of(to).as_ref(), me.ctrl_key()) {
        return;
    }
    zoom_hide();
}

/// 键盘聚焦立即出图；紧跟在鼠标按下之后的那次 focusin 不接管。
pub(super) fn on_focusin(ev: &Event) {
    let target = ev.target();
    if !in_container(target.clone()) {
        return;
    }
    if with_session(|s| std::mem::take(&mut s.pointer_focus)) {
        return;
    }
    let Some(row) = anchor_in_container(target) else {
        return;
    };
    clear_hover_timer();
    show_from_anchor(row);
}

pub(super) fn on_focusout(ev: &Event) {
    let Some(fe) = ev.dyn_ref::<FocusEvent>() else {
        return;
    };
    let Some(row) = anchor_in_container(ev.target()) else {
        return;
    };
    let to = fe.related_target();
    if node_of(to.clone()).is_some_and(|n| node_contains(&row, &n)) {
        return;
    }
    if element_of(to).is_some_and(|el| matches_closest(&el, pop_sel())) {
        return;
    }
    if is_pinned() {
        return;
    }
    zoom_hide();
}

pub(super) fn on_pointerdown(ev: &Event) {
    if in_container(ev.target()) {
        with_session(|s| s.pointer_focus = true);
    }
}

/// 按键把「鼠标按下」标记作废，免得键盘聚焦被一次无关的点击吞掉。
pub(super) fn on_document_keydown(_ev: &Event) {
    with_session(|s| s.pointer_focus = false);
}

/// 容器及其内层滚动（捕获阶段）：未钉住收起，已钉住跟随锚点。
pub(super) fn on_scroll(ev: &Event) {
    if !in_container(ev.target()) {
        return;
    }
    if is_pinned() {
        zoom_reconcile();
    } else {
        zoom_hide();
    }
}

/// 主窗可聚焦：Ctrl 直接切换钉住 / 关闭（输入框里不接管）。
pub(super) fn on_window_keydown(ev: &Event) {
    let Some(ke) = ev.dyn_ref::<KeyboardEvent>() else {
        return;
    };
    if ke.key() != "Control" || ke.repeat() || is_editable(ev.target()) {
        return;
    }
    toggle_pin_or_hide();
}

pub(super) fn listen(target: &EventTarget, name: &str, capture: bool, handler: fn(&Event)) {
    let callback = Closure::<dyn FnMut(Event)>::new(move |ev: Event| handler(&ev));
    if let Err(err) = target.add_event_listener_with_callback_and_bool(
        name,
        callback.as_ref().unchecked_ref(),
        capture,
    ) {
        leptos::logging::warn!("[hm-ui] 卡牌大图监听 {name} 失败：{err:?}");
    }
    // 页面生命周期内只挂一次（`listening` 闸门），回调常驻
    callback.forget();
}

pub(super) fn install_listeners() {
    if with_session(|s| std::mem::replace(&mut s.listening, true)) {
        return;
    }
    let Some(win) = web_sys::window() else {
        return;
    };
    let Some(doc) = win.document() else {
        return;
    };
    let document_handlers: [DocHandler; 7] = [
        ("mouseover", on_mouseover),
        ("mouseout", on_mouseout),
        ("focusin", on_focusin),
        ("focusout", on_focusout),
        ("pointerdown", on_pointerdown),
        ("keydown", on_document_keydown),
        ("scroll", on_scroll),
    ];
    for (name, handler) in document_handlers {
        listen(&doc, name, true, handler);
    }
    listen(&win, "keydown", false, on_window_keydown);
}

pub(super) fn on_pop_leave(ev: &MouseEvent) {
    // 悬浮层 guardPopLeave：落点仍在弹层里 / 指针几何上没离开弹层（穿透区的假 mouseleave）时保持
    if let (Some(o), Some(pop)) = (overlay(), pop_element()) {
        if (o.ops.guard_leave)(&pop, ev) {
            return;
        }
    }
    let to = element_of(ev.related_target());
    if should_keep_on_leave(to.as_ref(), ev.ctrl_key()) {
        return;
    }
    zoom_hide();
}

/// 点击关联卡时换卡不换锚点，并在详情落定后钉住。
pub(super) fn on_pop_click(ev: &MouseEvent) {
    let Some(cell) =
        element_of(ev.target()).and_then(|el| el.closest(".pop-rel-card").ok().flatten())
    else {
        return;
    };
    ev.prevent_default();
    ev.stop_propagation();
    let next = cell.get_attribute("data-card-id").unwrap_or_default();
    let (current, has_anchor) = with_session(|s| {
        let live = s.anchor.as_ref().is_some_and(|a| a.is_connected());
        (s.hover_card_id.clone(), live || s.anchor_box.is_some())
    });
    if next.is_empty() || current.as_deref() == Some(next.as_str()) || !has_anchor {
        return;
    }
    zoom_show(ShowReq {
        card_id: next,
        anchor: None,
        anchor_box: None,
        retain_anchor: true,
        pin_after: true,
    });
}
