//! 会话：线程局部会话与弹层状态的读写（钉住 / 可见、值没变不写）、锚点身份（行上的卡面信息、所属方、
//! 对局上下文与身份核对）、会话清空，以及取详情、按卡库与语言刷新、对局变化后刷新目标池。

use super::*;

/// `parseInt(raw ?? '0', 10) || 0`（锚点 `data-premium` 回读）。
pub(super) fn parse_int_prefix(raw: Option<&str>) -> i64 {
    let s = raw.unwrap_or("0").trim_start();
    let (negative, digits) = match s.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, s.strip_prefix('+').unwrap_or(s)),
    };
    let end = digits
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(digits.len());
    let value = digits
        .get(..end)
        .and_then(|d| d.parse::<i64>().ok())
        .unwrap_or(0);
    if negative {
        -value
    } else {
        value
    }
}

pub(super) fn with_session<R>(f: impl FnOnce(&mut Session) -> R) -> R {
    SESSION.with(|cell| f(&mut cell.borrow_mut()))
}

pub(super) fn store() -> Option<ZoomStore> {
    with_session(|s| s.store)
}

/// 会话里的悬浮层差异（先拷出来再调里面的函数指针：回调会再进会话，不能在借用里调）。
pub(super) fn overlay() -> Option<OverlayHost> {
    with_session(|s| s.ovl)
}

/// 弹层根选择器：主窗 `#main-card-pop`，悬浮层 `#card-pop`。
pub(super) fn pop_sel() -> &'static str {
    match store().map(|st| st.kind) {
        Some(ZoomHostKind::Overlay) => overlay_host::POP_SEL,
        Some(ZoomHostKind::Main) | None => POP_SEL,
    }
}

/// 值没变就不写（`RwSignal::set` 不比较、写了就通知）；信号已销毁时什么也不做。
pub(super) fn set_if_ne<T: PartialEq + Send + Sync + 'static>(sig: RwSignal<T>, value: T) {
    if sig.try_with_untracked(|cur| *cur != value).unwrap_or(false) {
        sig.set(value);
    }
}

pub(super) fn is_pinned() -> bool {
    store().is_some_and(|st| st.pinned.try_get_untracked().unwrap_or(false))
}

/// 有当前悬停卡且弹层未隐藏时，判为可见。
pub(super) fn pop_visible() -> bool {
    with_session(|s| s.hover_card_id.is_some())
        && store().is_some_and(|st| {
            st.shown
                .try_with_untracked(Option::is_some)
                .unwrap_or(false)
        })
}

/// 钉住状态变化时才写信号，并通知悬浮层高亮回调；完整隐藏由 on_hide 另行处理。
pub(super) fn set_pinned(next: bool) {
    let Some(st) = store() else {
        return;
    };
    if !st
        .pinned
        .try_with_untracked(|cur| *cur != next)
        .unwrap_or(false)
    {
        return;
    }
    st.pinned.set(next);
    if let Some(o) = overlay() {
        (o.ops.on_pin_change)(&o, next);
    }
}

pub(super) fn current_locale(st: ZoomStore) -> &'static str {
    st.lang
        .try_with_untracked(|lang| art_locale(lang))
        .unwrap_or(DEFAULT_LOCALE)
}

pub(super) fn detail_source(st: ZoomStore) -> Option<(String, u64)> {
    st.lang
        .try_get_untracked()
        .zip(st.cards_revision.try_get_untracked())
}

/// 只跟随卡库内容与语言；热帧不重复取数，旧来源回包不能覆盖新详情。
pub(super) fn refresh_details(st: ZoomStore, source: (String, u64)) {
    let Some(mut shown) = st.shown.try_get_untracked().flatten() else {
        return;
    };
    if !pop_visible() {
        return;
    }
    if shown.pool_only {
        shown.locale = current_locale(st);
        set_if_ne(st.shown, Some(shown.clone()));
    }
    if let Some(o) = overlay() {
        (o.ops.refresh_possible)(&o);
    }
    if shown.pool_only {
        return;
    }
    let request = with_session(|s| {
        if s.details_source.as_ref() == Some(&source) {
            return None;
        }
        s.details_source = Some(source);
        s.show_seq += 1;
        Some((s.show_seq, s.details_pin_after))
    });
    let Some((seq, pin_after)) = request else {
        return;
    };
    shown.locale = current_locale(st);
    let card_id = shown.card_id.clone();
    let premium = shown.premium;
    set_if_ne(st.shown, Some(shown));
    st.detail.set(Detail::Pending);
    leptos::task::spawn_local(load_details(st, card_id, premium, seq, pin_after));
}

/// 对局变化后刷新正在查看的目标池，保留现有卡面与钉住状态。
pub(crate) fn refresh_gameplay_card_zoom() {
    let Some(st) = store().filter(|_| pop_visible()) else {
        return;
    };
    let Some(shown) = st.shown.get_untracked() else {
        return;
    };
    if let Some(o) = overlay() {
        (o.ops.refresh_possible)(&o);
    }
    if shown.pool_only {
        return;
    }
    let (seq, pin_after) = with_session(|s| {
        s.show_seq += 1;
        (s.show_seq, s.details_pin_after)
    });
    leptos::task::spawn_local(load_details(
        st,
        shown.card_id,
        shown.premium,
        seq,
        pin_after,
    ));
}

impl AnchorMeta {
    /// 没有锚点行（或 retainAnchor：点关联卡）时的口径：名 = cardId、费 = `?`、普通品质。
    pub(super) fn bare(card_id: &str) -> Self {
        Self {
            name: card_id.to_owned(),
            cost: "?".to_owned(),
            premium: 0,
        }
    }
}

pub(super) fn anchor_meta(anchor: Option<&Element>, card_id: &str) -> AnchorMeta {
    let Some(el) = anchor else {
        return AnchorMeta::bare(card_id);
    };
    let text_of = |selector: &str| {
        el.query_selector(selector)
            .ok()
            .flatten()
            .and_then(|n| n.text_content())
            .filter(|t| !t.is_empty())
    };
    let attr_of = |name: &str| el.get_attribute(name).filter(|v| !v.is_empty());
    AnchorMeta {
        name: text_of(".name")
            .or_else(|| attr_of("data-card-name"))
            .unwrap_or_else(|| card_id.to_owned()),
        cost: text_of(".gem")
            .or_else(|| attr_of("data-card-cost"))
            .unwrap_or_else(|| "?".to_owned()),
        premium: premium_tier(parse_int_prefix(
            el.get_attribute("data-premium").as_deref(),
        )),
    }
}

/// 会话里与锚点有关的几项清空（[`clear_card_session`]）：之后可能有别人写 left / top（图例的自定义落位），落位记忆
/// `placed` 一并作废，下次落位两条都写。
pub(super) fn forget_anchor(s: &mut Session) {
    s.hover_card_id = None;
    s.anchor = None;
    s.anchor_box = None;
    s.anchor_card_id = None;
    s.anchor_entity_id = None;
    s.anchor_side = None;
    s.query = None;
    s.placed = None;
}

/// 清理卡牌会话、悬停计时与钉住状态，并收起卡图内容。
/// 悬浮层打开文字浮窗时也走它（卡图与文字模式互斥，文字浮窗收起时才走完整的 [`zoom_hide`]）。
pub(super) fn clear_card_session() -> Option<ZoomStore> {
    clear_hover_timer();
    with_session(forget_anchor);
    let st = store()?;
    set_if_ne(st.pinned, false);
    set_if_ne(st.shown, None);
    if st
        .detail
        .try_with_untracked(|d| !matches!(d, Detail::Pending))
        .unwrap_or(false)
    {
        st.detail.set(Detail::Pending);
    }
    Some(st)
}

pub(super) fn anchor_side(anchor: &Element) -> Option<MatchSide> {
    match anchor
        .closest("[data-card-side]")
        .ok()??
        .get_attribute("data-card-side")?
        .as_str()
    {
        "me" => Some(MatchSide::Me),
        "opp" => Some(MatchSide::Opp),
        _ => None,
    }
}

pub(super) fn anchor_query(anchor: Option<&Element>, st: ZoomStore) -> Option<CardQueryContext> {
    let anchor = anchor?;
    let entity_id = match anchor.get_attribute("data-entity-id") {
        Some(id) => Some(id.parse::<i64>().ok().filter(|n| *n > 0)?),
        None => None,
    };
    Some(CardQueryContext {
        side: anchor_side(anchor)?,
        entity_id,
        match_started_at: st.match_started_at.get_untracked().filter(|n| *n > 0)?,
    })
}

pub(super) fn query_current(st: ZoomStore, query: Option<&CardQueryContext>) -> bool {
    query.is_none_or(|q| st.match_started_at.get_untracked() == Some(q.match_started_at))
}

/// 手牌行按位置复用后，必须核对当前身份，不能仅凭节点仍在就认作原来的牌。
pub(super) fn anchor_matches_card(
    anchor: &Element,
    card_id: Option<&str>,
    entity_id: Option<&str>,
    side: Option<MatchSide>,
) -> bool {
    if !anchor.is_connected() || side.is_some_and(|s| anchor_side(anchor) != Some(s)) {
        return false;
    }
    if entity_id.is_some_and(|id| anchor.get_attribute("data-entity-id").as_deref() != Some(id)) {
        return false;
    }
    let current = anchor.get_attribute("data-card-id");
    match card_id {
        Some(POOL_ONLY_CARD_ID) => {
            current.as_deref().is_none_or(str::is_empty)
                && anchor.get_attribute("data-possible-pool").as_deref() == Some("1")
        }
        Some(id) => current.as_deref() == Some(id),
        None => false,
    }
}

/// `get-card-details`（悬浮层的内存读卡悬停也经它取详情，`overlay::zoom`）。
pub(crate) async fn fetch_details(card_id: String, premium: u8) -> Option<CardDetailVM> {
    fetch_details_context(card_id, premium, None)
        .await
        .map(|(det, _)| det)
}

/// 详情连同回包原树（[`Session::details_tree`] 按原树比较内容）。
pub(super) fn detail_with_tree(
    v: &serde_json::Value,
) -> Result<Option<(CardDetailVM, serde_json::Value)>, serde_json::Error> {
    Ok(crate::tree_de::card_detail(v)?.map(|det| (det, v.clone())))
}

pub(super) async fn fetch_details_context(
    card_id: String,
    premium: u8,
    context: Option<CardQueryContext>,
) -> Option<(CardDetailVM, serde_json::Value)> {
    let args = CardDetailsArgs {
        card_id,
        premium,
        context,
    };
    // 回包是 CardDetailVM 或 null（空 id）；越权 / 非法入参回失败信封（按信封收，不算形状不符）。三者与桥拒绝
    // 一并按失败处理（大图只留卡图）；真正的形状不符由桥按命令名落宿主日志。
    // `cmd_reply` 而不是把 `IpcReply` 当 `cmd` 的回包类型：后者经 `IpcReply` 手写的 `Deserialize`，卡面详情整棵
    // 类型多编一份 `serde_json` `&Value` 后端；两路成败 / 变体 / 报错文本相同（`bridge::ipc_reply_from_tree` 单测）
    match crate::bridge::cmd_reply_with(DETAILS_CMD, &args, detail_with_tree).await {
        Ok(IpcReply::Data(det)) => det,
        Ok(IpcReply::Failed(_)) | Err(_) => None,
    }
}

/// 有锚点但已脱离 DOM 时算丢失；仅给矩形的程序化入口不算锚点丢失。
pub(super) fn anchor_lost() -> bool {
    with_session(|s| match &s.anchor {
        Some(a) => !anchor_matches_card(
            a,
            s.anchor_card_id.as_deref(),
            s.anchor_entity_id.as_deref(),
            s.anchor_side,
        ),
        None => s.anchor_box.is_none(),
    })
}

pub(super) async fn load_details(
    st: ZoomStore,
    card_id: String,
    premium: u8,
    seq: u64,
    pin_after: bool,
) {
    let query = with_session(|s| s.query.clone());
    if !query_current(st, query.as_ref()) {
        zoom_hide();
        return;
    }
    let fetched = fetch_details_context(card_id.clone(), premium, query.clone()).await;
    let source = detail_source(st);
    let current = with_session(|s| {
        query_current(st, query.as_ref())
            && s.query == query
            && s.show_seq == seq
            && s.hover_card_id.as_deref() == Some(card_id.as_str())
            && source.is_some()
            && s.details_source == source
    });
    if current {
        let (details, tree) = match fetched {
            Some((det, tree)) => (Some(Arc::new(det)), Some(tree)),
            None => (None, None),
        };
        let ovl = overlay();
        // 悬浮层：协同高亮记键集合、meta 行
        if let (Some(o), Some(det)) = (ovl, details.as_deref()) {
            (o.ops.after_details)(&o, &card_id, det);
        }
        let ready = details.is_some();
        // 对局帧触发的同卡刷新：内容与在显示的相同就不写，侧栏不重建
        let unchanged = ready
            && st
                .detail
                .try_with_untracked(|d| matches!(d, Detail::Ready(_)))
                .unwrap_or(false)
            && with_session(|s| s.details_tree == tree);
        if !unchanged {
            with_session(|s| s.details_tree = tree);
            st.detail.set(match details {
                Some(det) => Detail::Ready(det),
                None => Detail::Failed,
            });
        }
        // 主窗 hideWhenDetailAnchorLost=false：锚点丢了也按旧矩形定位，不收起；
        // 悬浮层为 true：等详情期间列表重建、锚点已脱离 DOM 时收起，免得大图按旧矩形跳位
        if ready && ovl.is_some() && anchor_lost() {
            zoom_hide();
        } else {
            request_animation_frame(position_now);
        }
        if pin_after && pop_visible() {
            set_pinned(true);
        }
    }
}
