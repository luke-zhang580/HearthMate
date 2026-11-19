//! 视图：大图内容——侧栏各区块（来源 / 衍生物、动态关联、条件区块、独立高亮）的出现条件、标题与空态键，相关卡网格
//! （收藏式列数），卡图区与文字兜底，钉住胶囊与弹层根 class。

use super::*;

/// 收藏式网格列数。
pub(super) fn pop_rel_gallery_cols(count: usize) -> usize {
    if count == 0 {
        1
    } else {
        count.min(GALLERY_MAX_COLS)
    }
}

/// 没有牌也要出区块的动态关联。
pub(super) fn dynamic_empty_ok(kind: DynamicRelatedKind) -> bool {
    matches!(
        kind,
        DynamicRelatedKind::Drawpool | DynamicRelatedKind::Oracle | DynamicRelatedKind::Genpool
    )
}

/// 动态区块可见性；宿主确认属于该池的隐藏牌可单独显示为牌背。
/// 多分支时背面牌按支算：哪一支带着自己的 `unknownCount`，背面牌就画在那一支的页签里，整块照出；
/// 一支都没带、只有整块合计的旧形状，合计归不到某一支，整块不出（拿不准就不显示）。
pub(super) fn dynamic_visible(dy: &DynamicRelatedVM) -> bool {
    if let Some(branches) = dy.branches.as_deref().filter(|b| b.len() > 1) {
        if branches.iter().any(|b| branch_hidden_count(b).is_some()) {
            return true;
        }
        if hidden_count(dy).is_some() {
            return false;
        }
    }
    !dy.cards.is_empty() || hidden_count(dy).is_some() || dynamic_empty_ok(dy.kind)
}

/// 游戏隐藏了身份、宿主确定在这个池里的张数（只在确定属于时才给）。
pub(super) fn hidden_count(dy: &DynamicRelatedVM) -> Option<i64> {
    dy.unknown_count.filter(|n| *n > 0)
}

/// 来源与衍生物合计最多显示 16 张，优先分配给来源。
pub(super) fn related_split(parents: usize, tokens: usize) -> (usize, usize) {
    let shown_parents = parents.min(POP_REL_MAX);
    (shown_parents, tokens.min(POP_REL_MAX - shown_parents))
}

/// 收起了几张。
pub(super) fn related_hidden_count(
    total: usize,
    shown_parents: usize,
    shown_tokens: usize,
) -> usize {
    total.saturating_sub(shown_parents + shown_tokens)
}

/// 侧栏是否有区块（决定 `.has-related`）。
pub(super) fn has_side_blocks(det: &CardDetailVM) -> bool {
    if det.assemble.is_some() || det.observed_choices.is_some() || det.played_choice.is_some() || det.next_hand_form.is_some() || !det.followup_discovers.is_empty() {
        return true;
    }
    !det.parents.is_empty() || !det.related.is_empty() || has_dynamic_blocks(det)
}

pub(super) fn has_dynamic_blocks(det: &CardDetailVM) -> bool {
    det.highlight.as_ref().is_some_and(|h| !h.cards.is_empty())
        || det.condition_note.is_some()
        || det.condition.as_ref().is_some_and(dynamic_visible)
        || det.dynamic_parts.as_ref().map_or_else(
            || det.dynamic.as_ref().is_some_and(dynamic_visible),
            |parts| parts.iter().any(|p| dynamic_visible(&p.dynamic)),
        )
}

pub(super) fn oracle_pop_keys(kind: Option<OracleKind>) -> OracleKeys {
    match kind {
        Some(OracleKind::Mixtape) => OracleKeys {
            title: "pop.oracleMixtape",
            empty: "pop.oracleMixtapeEmpty",
        },
        Some(OracleKind::Held3) => OracleKeys {
            title: "pop.oracleHeld",
            empty: "pop.oracleHeldEmpty",
        },
        Some(OracleKind::Fizzle) => OracleKeys {
            title: "pop.oracleFizzle",
            empty: "pop.oracleFizzleEmpty",
        },
        Some(OracleKind::Macaw) => OracleKeys {
            title: "pop.oracleMacaw",
            empty: "pop.oracleMacawEmpty",
        },
        Some(OracleKind::Tess) | None => OracleKeys {
            title: "pop.oracle",
            empty: "pop.oracleEmpty",
        },
    }
}

/// 按动态关联类型选择标题；生成池浏览器另组标题。
/// 加成类按取材区分手牌与牌库：宿主给了 `poolSource: hand` 的写「会加成的手牌」，其余仍是牌库口径。
pub(super) fn dynamic_title_key(
    kind: DynamicRelatedKind,
    affect: Option<AffectKind>,
    oracle: Option<OracleKind>,
    source: Option<PoolSource>,
) -> &'static str {
    if kind == DynamicRelatedKind::Sideboard {
        return "pop.sideboard";
    }
    match (affect, kind) {
        (Some(AffectKind::CostReduce), _) => "pop.costReduce",
        (Some(AffectKind::Buff), _) if source == Some(PoolSource::Hand) => "pop.handBuff",
        (Some(AffectKind::Buff), _) => "pop.deckBuff",
        (None, DynamicRelatedKind::Drawpool) => "pop.drawPool",
        (None, DynamicRelatedKind::Genpool) => "pop.genPool",
        (None, DynamicRelatedKind::Oracle) => oracle_pop_keys(oracle).title,
        (None, _) => "pop.affected",
    }
}

/// 优先使用字典中存在的宿主 titleKey，否则按种类选择标题词条。
pub(super) fn block_title_key(tr: Tr, dy: &DynamicRelatedVM) -> &str {
    dy.title_key
        .as_deref()
        .filter(|k| tr.has(k))
        .unwrap_or_else(|| {
            dynamic_title_key(dy.kind, dy.affect_kind, dy.oracle_kind, dy.pool_source)
        })
}

/// 非生成池区块的空态键。
pub(super) fn empty_key(dy: &DynamicRelatedVM) -> &'static str {
    if dy.kind == DynamicRelatedKind::Oracle {
        oracle_pop_keys(dy.oracle_kind).empty
    } else {
        "pop.drawPoolEmpty"
    }
}

/// 非生成池的空态文案；条件区块不添加空态行，
/// 「条件已满足」，要么是本局 / 本回合 / 上回合 / 牌库张数 / 起始卡组类条件此刻没有可列的牌，「牌库中已无符合条件的牌」
/// 对这些都是错话，只留标题。
pub(super) fn listed_empty_key(dy: &DynamicRelatedVM, condition: bool) -> Option<&'static str> {
    (!condition).then(|| empty_key(dy))
}

/// 抽牌池分支（如克洛诺戈尔的「你抽到的 / 对手抽走的」）：各支分组列出。
pub(super) fn drawpool_branches(dy: &DynamicRelatedVM) -> Option<&[DynamicRelatedBranchVM]> {
    if dy.kind != DynamicRelatedKind::Drawpool {
        return None;
    }
    dy.branches.as_deref().filter(|b| !b.is_empty())
}

/// 固定提示按「 · 」分段，首段进胶囊，其余作为说明句。
pub(super) fn split_pinned_hint(full: &str) -> (String, Option<String>) {
    let mut parts = full.split(" · ");
    let badge = parts.next().unwrap_or_default().to_owned();
    let rest: Vec<&str> = parts.collect();
    (badge, (!rest.is_empty()).then(|| rest.join(" · ")))
}

/// 弹层根 class：隐藏态只有 `hidden`；显示态按需 `is-pinned` / `has-related`。
pub(super) fn pop_class(visible: bool, pinned: bool, related: bool) -> String {
    if !visible {
        return "hidden".to_owned();
    }
    let mut parts: Vec<&str> = Vec::with_capacity(2);
    if pinned {
        parts.push("is-pinned");
    }
    if related {
        parts.push("has-related");
    }
    parts.join(" ")
}

/// 前 `n` 张。
pub(super) fn head(cards: &[CardLiteVM], n: usize) -> &[CardLiteVM] {
    cards.get(..n).unwrap_or(cards)
}

/// 详情（已到达时；读信号，响应式）。
pub(super) fn ready_detail(st: ZoomStore) -> Option<Arc<CardDetailVM>> {
    st.detail.with(|d| match d {
        Detail::Ready(det) => Some(Arc::clone(det)),
        Detail::Pending | Detail::Failed => None,
    })
}

/// 相关卡完整卡面：可再点进这张牌；卡图全失败换成「费用 卡名」。
pub(super) fn pop_rel_card(card: &CardLiteVM, locale: &'static str) -> impl IntoView {
    let card_id = card.card_id.clone();
    let name = card.name.clone();
    let cost = card.cost;
    let urls = card_art_render_urls(locale, &card_id, 0, 512);
    let count = urls.len();
    let idx = RwSignal::new(0_usize);
    let failed = Memo::new(move |_| idx.get() >= count);
    let fallback = format!("{cost} {name}");
    let alt = name.clone();
    let label = name.clone();
    let face = move || {
        if failed.get() {
            Either::Left(view! { <div class="pop-fallback">{fallback.clone()}</div> })
        } else {
            let urls = urls.clone();
            Either::Right(view! {
                <img
                    alt=alt.clone()
                    decoding="async"
                    src=move || urls.get(idx.get()).cloned()
                    on:error=move |_| idx.update(|i| *i += 1)
                />
            })
        }
    };
    view! {
        <button
            type="button"
            class="pop-rel-card"
            data-card-id=card_id
            data-card-name=name
            data-card-cost=cost.to_string()
            aria-label=label
        >
            {face}
        </button>
    }
}

/// 一组相关卡：组标题（`head_class`，通常是 `pop-title`）+ `.pop-rel-grid.gallery`（列数经 `--pop-rel-cols`）。
/// `backs`：游戏隐藏身份、确定在池里的张数，排在末尾画成一张背面朝上的牌并写「×n」。
/// 多个静态 / 动态池共用同一份视图构建代码，避免在每个父视图内重复展开完整卡牌网格。
#[inline(never)]
pub(super) fn pop_rel_group(
    head_class: &'static str,
    title: String,
    cards: Vec<&CardLiteVM>,
    backs: Option<i64>,
    locale: &'static str,
) -> Option<AnyView> {
    if cards.is_empty() && backs.is_none() {
        return None;
    }
    let cols = pop_rel_gallery_cols(cards.len() + usize::from(backs.is_some())).to_string();
    let cols_var = cols.clone();
    let cells = cards
        .into_iter()
        .map(|c| pop_rel_card(c, locale))
        .map(IntoAny::into_any)
        .collect_view();
    let back = backs.map(|n| {
        view! { <div class="pop-rel-card pop-back">{format!("×{n}")}</div> }
    });
    Some(
        view! {
            <div class=head_class>{title}</div>
            <div class="pop-rel-grid gallery" data-cols=cols style=("--pop-rel-cols", cols_var)>
                {cells}
                {back}
            </div>
        }
        .into_any(),
    )
}

#[inline(never)]
pub(super) fn detail_note(text: String) -> AnyView {
    view! { <div class="pop-meta">{text}</div> }.into_any()
}

/// 来源 / 衍生物区块。
#[inline(never)]
pub(super) fn related_section(det: &CardDetailVM, tr: Tr, locale: &'static str) -> Option<AnyView> {
    let total = det.parents.len() + det.related.len();
    if total == 0 && det.assemble.is_none() && det.observed_choices.is_none() && det.played_choice.is_none() && det.next_hand_form.is_none() && det.followup_discovers.is_empty() {
        return None;
    }
    let observed = det.observed_choices.as_ref().and_then(|choice| {
        if let Some(branches) = choice.branches.as_ref().filter(|b| !b.is_empty()) {
            return Some(branches.iter().filter_map(|branch| pop_rel_group(
                "pop-title", branch_label(tr, &branch.label), branch.cards.iter().collect(),
                branch.unknown_count, locale,
            )).collect_view().into_any());
        }
        pop_rel_group("pop-title", tr.get("pop.arenaObservedChoices"), choice.cards.iter().collect(),
            choice.unknown_count, locale)
    });
    let played_choice = det.played_choice.as_ref().and_then(|choice| pop_rel_group(
        "pop-title", tr.get("pop.playedChoice"), vec![choice], None, locale,
    ));
    let hand_pools = det.next_hand_form.iter().chain(&det.followup_discovers).filter_map(|pool| pop_rel_group(
        "pop-title", tr.get(pool.title_key.as_deref()?), pool.cards.iter().collect(), pool.unknown_count, locale,
    )).collect_view();
    let assembled = det
        .assemble
        .as_ref()
        .map(|text| detail_note(tr.assemble_text(text)));
    let (shown_parents, shown_tokens) = related_split(det.parents.len(), det.related.len());
    let related_label = tr.get(if det.played_choice.is_some() { "pop.otherRelated" } else { "pop.related" });
    let token_title = if det.related.len() > 1 {
        format!("{related_label} ×{}", det.related.len())
    } else {
        related_label
    };
    let hidden = related_hidden_count(total, shown_parents, shown_tokens);
    let more = (hidden > 0).then(|| {
        let n = hidden.to_string();
        view! { <div class="pop-rel-more">{tr.fmt("pop.more", &[("n", n.as_str())])}</div> }
    });
    let parents = pop_rel_group(
        "pop-title",
        tr.t("pop.sources")(),
        head(&det.parents, shown_parents).iter().collect(),
        None,
        locale,
    );
    let tokens = pop_rel_group(
        "pop-title",
        token_title,
        head(&det.related, shown_tokens).iter().collect(),
        None,
        locale,
    );
    Some(
        view! { <div class="pop-related-wrap pop-related">{played_choice}{observed}{assembled}{hand_pools}{parents}{tokens}{more}</div> }
            .into_any(),
    )
}

/// 对局动态关联区块：备牌区 / 受影响的牌 / 抽牌池 / 预言 / 生成池。拼装牌（`dynamicParts`）
/// 拼装牌按半段展示，半段文案在前；对手视角说明放在最前。对局上下文由详情请求携带，
/// 此处仅按宿主返回的动态、条件与独立高亮区块渲染。search 决定生成池是否允许搜索框，
/// 全屏穿透层不启用键盘搜索，主窗与可聚焦的独立面板窗可以启用。
#[inline(never)]
pub(super) fn dynamic_section(
    det: &Arc<CardDetailVM>,
    tr: Tr,
    locale: &'static str,
    search: bool,
) -> Option<AnyView> {
    if let Some(parts) = &det.dynamic_parts {
        let mut blocks: Vec<AnyView> = Vec::new();
        if let Some(note) = perspective_note(det.query_side, tr) {
            blocks.push(note);
        }
        let lead = blocks.len();
        for (index, part) in parts.iter().enumerate() {
            let data = PoolData {
                detail: Arc::clone(det),
                part: Some(index),
            };
            let Some(body) = dynamic_pool_section(&data, None, tr, locale, search) else {
                continue;
            };
            let label =
                detail_note(part.label[usize::from(Lang::from_tag(locale) == Lang::ZhCn)].clone());
            let source = part.source.card_id.clone();
            let half = part.half;
            blocks.push(view! { <div data-assemble-half=half data-pool-source-card=source>{label}{body}</div> }.into_any());
        }
        blocks.extend(condition_section(det, tr, locale));
        blocks.extend(highlight_section(det, tr, locale));
        return (blocks.len() > lead).then(|| blocks.into_any());
    }
    let data = PoolData {
        detail: Arc::clone(det),
        part: None,
    };
    let main = dynamic_pool_section(&data, det.query_side, tr, locale, search);
    let condition = condition_section(det, tr, locale);
    let highlight = highlight_section(det, tr, locale);
    (main.is_some() || condition.is_some() || highlight.is_some())
        .then(|| view! { {main}{condition}{highlight} }.into_any())
}

/// 「对手视角」说明（查询方是对手时出）。
pub(super) fn perspective_note(side: Option<MatchSide>, tr: Tr) -> Option<AnyView> {
    (side == Some(MatchSide::Opp)).then(|| detail_note(tr.get("pop.opponentPerspective")))
}

#[inline(never)]
pub(super) fn dynamic_pool_section(
    data: &PoolData,
    side: Option<MatchSide>,
    tr: Tr,
    locale: &'static str,
    search: bool,
) -> Option<AnyView> {
    let dy = data.dynamic()?;
    if !dynamic_visible(dy) {
        return None;
    }
    let perspective = perspective_note(side, tr);
    let genpool = dy.kind == DynamicRelatedKind::Genpool;
    let body = if genpool {
        gen_pool_browser(data, tr, locale, search).into_any()
    } else {
        listed_body(dy, tr, locale, false)
    };
    // 生成池打 .pop-genpool：悬浮层裁高时据此认出「已分页、禁止再裁行」的网格
    let class = if genpool {
        "pop-related-wrap pop-dynamic pop-genpool"
    } else {
        "pop-related-wrap pop-dynamic"
    };
    Some(view! { <div class=class>{perspective}{body}</div> }.into_any())
}

/// 独立协同清单与生成池、拼装区块及抽牌条件并存。
pub(super) fn highlight_section(
    det: &CardDetailVM,
    tr: Tr,
    locale: &'static str,
) -> Option<AnyView> {
    let highlight = det.highlight.as_ref().filter(|h| !h.cards.is_empty())?;
    let body = pop_rel_group(
        "pop-title",
        tr.get("pop.synergy"),
        highlight.cards.iter().collect(),
        None,
        locale,
    );
    Some(view! { <div class="pop-related-wrap pop-dynamic pop-highlight">{body}</div> }.into_any())
}

/// 条件区块使用抽牌池式布局，与动态和独立高亮区块并存；空列表仅留标题
/// （[`listed_empty_key`]）。
pub(super) fn condition_section(
    det: &CardDetailVM,
    tr: Tr,
    locale: &'static str,
) -> Option<AnyView> {
    if let Some(note) = &det.condition_note {
        return Some(detail_note(crate::ui_text::render(tr, note, "")));
    }
    let dy = det.condition.as_ref().filter(|dy| dynamic_visible(dy))?;
    let body = listed_body(dy, tr, locale, true);
    Some(view! { <div class="pop-related-wrap pop-dynamic">{body}</div> }.into_any())
}

/// 非生成池区块的正文：抽牌池分支各成一组，其余一张列表；背面牌计进张数。`condition` 是条件区块
/// （空列表不写空态行，见 [`listed_empty_key`]）。
pub(super) fn listed_body(
    dy: &DynamicRelatedVM,
    tr: Tr,
    locale: &'static str,
    condition: bool,
) -> AnyView {
    let backs = hidden_count(dy);
    let empty_row = || {
        listed_empty_key(dy, condition)
            .map(|key| view! { <div class="pop-rel-more">{tr.fmt(key, &[])}</div> })
    };
    if let Some(branches) = drawpool_branches(dy) {
        let title = tr.fmt(block_title_key(tr, dy), &[]);
        // 每个抽牌分支独立成组；这里的牌背参数读取整块 hidden_count。
        let groups: Vec<AnyView> = branches
            .iter()
            .filter_map(|b| {
                let n = (b.cards.len() as i64).saturating_add(backs.unwrap_or(0));
                let label = format!("{} ×{n}", branch_label(tr, &b.label));
                let cards = head(&b.cards, POP_REL_MAX).iter().collect();
                pop_rel_group("pop-meta", label, cards, backs, locale)
            })
            .collect();
        let empty = groups.is_empty().then(empty_row).flatten();
        view! {
            <div class="pop-title">{title}</div>
            {groups}
            {empty}
        }
        .into_any()
    } else {
        let mut title = tr.fmt(block_title_key(tr, dy), &[]);
        // 有背面牌时标题写总数（已知 + 背面）
        if let Some(n) = backs {
            title = format!("{title} ×{}", n.saturating_add(dy.cards.len() as i64));
        }
        if dy.cards.is_empty() && backs.is_none() {
            view! {
                <div class="pop-title">{title}</div>
                {empty_row()}
            }
            .into_any()
        } else {
            let cards = head(&dy.cards, POP_REL_MAX).iter().collect();
            pop_rel_group("pop-title", title, cards, backs, locale).into_any()
        }
    }
}

/// 侧栏：详情到达且有区块时插在 `.pop-main` 前。
pub(super) fn side_view(st: ZoomStore) -> impl IntoView {
    move || {
        let det = ready_detail(st)?;
        let locale = st
            .shown
            .with(|s| s.as_ref().map(|s| s.locale))
            .unwrap_or(DEFAULT_LOCALE);
        let mut blocks: Vec<AnyView> = Vec::with_capacity(2);
        blocks.extend(related_section(&det, st.tr, locale));
        blocks.extend(dynamic_section(&det, st.tr, locale, true));
        (!blocks.is_empty()).then(|| view! { <div class="pop-side">{blocks}</div> })
    }
}

/// 卡图全失败时的文字兜底「费用 卡名」；费用未知（锚点行没有费用：`?` / 空，如战棋排行榜行）只写卡名
/// 避免显示问号费用作为卡名的一部分。
pub(super) fn pop_fallback_text(cost: &str, name: &str) -> String {
    if cost.is_empty() || cost == "?" {
        name.to_owned()
    } else {
        format!("{cost} {name}")
    }
}

/// 卡图区：普通图立即展示，品质图并行预加载、到达即替换；官网品质兜底在宿主回源内完成。
/// async_art 控制悬浮层 img.decoding=async；加载后的重定位由悬浮层宿主监听处理。
pub(super) fn pop_art(shown: &Shown, st: ZoomStore, async_art: bool) -> impl IntoView {
    let premium = shown.premium;
    let chain = StoredValue::new(card_art_render_urls(shown.locale, &shown.card_id, 0, 512));
    let premium_url = (premium > 0)
        .then(|| {
            card_art_pop_urls(shown.locale, &shown.card_id, premium)
                .into_iter()
                .next()
        })
        .flatten();
    let quality_loaded = RwSignal::new(false);
    let idx = RwSignal::new(0_usize);
    let exhausted = Memo::new(move |_| chain.with_value(|urls| idx.get() >= urls.len()));
    let (row_name, row_cost) = (shown.row_name.clone(), shown.row_cost.clone());
    let fallback = move || {
        ready_detail(st)
            .and_then(|det| {
                det.card
                    .as_ref()
                    .map(|c| pop_fallback_text(&c.cost.to_string(), &c.name))
            })
            .unwrap_or_else(|| pop_fallback_text(&row_cost, &row_name))
    };
    let alt_name = shown.row_name.clone();
    let alt = move || {
        st.detail
            .with(|d| match d {
                Detail::Ready(det) => det.card.as_ref().map(|c| c.name.clone()),
                Detail::Pending | Detail::Failed => None,
            })
            .unwrap_or_else(|| alt_name.clone())
    };
    let art_class = if premium > 0 {
        format!("pop-art pq-{premium}")
    } else {
        "pop-art".to_owned()
    };
    let quality_image = premium_url.map(|url| {
        let alt = alt.clone();
        view! {
            <img
                class:hidden=move || !quality_loaded.get()
                alt=alt
                decoding=async_art.then_some("async")
                src=url
                on:load=move |_| quality_loaded.set(true)
            />
        }
    });
    let face = move || {
        if exhausted.get() {
            Either::Left(
                view! { <div class="pop-fallback" class:hidden=move || quality_loaded.get()>{fallback.clone()}</div> },
            )
        } else {
            Either::Right(view! {
                <img
                    class:hidden=move || quality_loaded.get()
                    alt=alt.clone()
                    decoding=async_art.then_some("async")
                    src=move || chain.with_value(|urls| urls.get(idx.get()).cloned())
                    on:error=move |_| idx.update(|i| *i += 1)
                />
            })
        }
    };
    view! { <div class=art_class>{face}{quality_image}</div> }
}

/// 固定提示胶囊包含 i-pin 与首段文案，其余说明放入 .pop-meta。
pub(super) fn pin_chrome(st: ZoomStore) -> impl IntoView {
    move || {
        st.pinned.get().then(|| {
            let full = st.tr.t("pop.pinnedHint")();
            let (badge, rest) = split_pinned_hint(&full);
            view! {
                <button
                    type="button"
                    class="pop-pin-hint"
                    data-tip=full.clone()
                    title=full
                    on:click=move |ev| {
                        ev.prevent_default();
                        ev.stop_propagation();
                        hide_card_zoom();
                    }
                >
                    <svg class="ic" aria-hidden="true">
                        <use href="#i-pin"></use>
                    </svg>
                    <span>{badge}</span>
                </button>
                {rest.map(|note| view! { <div class="pop-meta pop-pin-note">{note}</div> })}
            }
        })
    }
}

/// 每次写入新的 show 状态时重建 .pop-main 卡图区。
pub(super) fn main_view(st: ZoomStore) -> impl IntoView {
    move || {
        st.shown.get().map(|shown| {
            view! {
                <div class="pop-main">
                    {pop_art(&shown, st, false)}
                    {pin_chrome(st)}
                </div>
            }
        })
    }
}
