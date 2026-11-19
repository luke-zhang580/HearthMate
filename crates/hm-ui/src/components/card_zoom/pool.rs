//! 生成池浏览器：分页、查询与筛选（费用 / 类型 / 身材 / 机制 chip）、分支页签与标签文案（缺译显示原文）、
//! 池数据的分支与背面牌读取、当前页网格与翻页。

use super::*;

/// 生成池页数：至少 1 页。
pub(super) fn gen_pool_page_count(shown: usize, page_size: usize) -> usize {
    shown.div_ceil(page_size.max(1)).max(1)
}

/// 页码夹到有效范围。
pub(super) fn gen_pool_page_clamp(page: usize, shown: usize, page_size: usize) -> usize {
    page.min(gen_pool_page_count(shown, page_size) - 1)
}

/// 一页的下标范围。
pub(super) fn gen_pool_page_range(page: usize, len: usize, page_size: usize) -> Range<usize> {
    let start = page.saturating_mul(page_size).min(len);
    start..start.saturating_add(page_size).min(len)
}

/// 名称或 cardId 包含查询词时匹配，比较不区分大小写。
pub(super) fn gen_pool_query_match(name: &str, card_id: &str, query: &str) -> bool {
    let q = query.to_lowercase();
    name.to_lowercase().contains(&q) || card_id.to_lowercase().contains(&q)
}

/// 费用 chip 的键：负数夹到 0。
pub(super) fn gen_pool_cost_key(cost: i64) -> String {
    cost.max(0).to_string()
}

/// 身材筛选：`6+` 档；其余按字面相等（缺值等于空串）。
pub(super) fn gen_pool_stat_match(value: Option<i64>, selected: &str) -> bool {
    if selected == "6+" {
        return value.unwrap_or(-1) >= 6;
    }
    value.map(|v| v.to_string()).unwrap_or_default() == selected
}

/// 生成池标题键。
pub(super) fn gen_pool_heading_key(source: Option<PoolSource>) -> &'static str {
    match source {
        Some(PoolSource::Deck) => "pop.genPoolDeck",
        Some(PoolSource::Hand) => "pop.genPoolHand",
        Some(PoolSource::Died) => "pop.genPoolDied",
        Some(PoolSource::OppDied) => "pop.genPoolOppDied",
        Some(PoolSource::OppDeck) => "pop.genPoolOppDeck",
        Some(PoolSource::OppClass) => "pop.genPoolOppClass",
        Some(PoolSource::Played) => "pop.genPoolPlayed",
        Some(PoolSource::SecretsTriggered) => "pop.genPoolSecretsTriggered",
        Some(PoolSource::Cast) => "pop.genPoolCast",
        Some(PoolSource::OppPlayed) => "pop.genPoolOppPlayed",
        Some(PoolSource::OppCast) => "pop.genPoolOppCast",
        Some(PoolSource::Discarded) => "pop.genPoolDiscarded",
        Some(PoolSource::StartingHand) => "pop.genPoolStartingHand",
        Some(PoolSource::Collectible) | None => "pop.genPool",
    }
}

/// 按生成池来源选择空态词条；对局历史来源使用本局尚无记录的表述。
pub(super) fn gen_pool_empty_key(source: Option<PoolSource>) -> &'static str {
    match source {
        Some(PoolSource::Deck) => "pop.genPoolDeckEmpty",
        Some(PoolSource::Hand) => "pop.genPoolHandEmpty",
        Some(PoolSource::Died) => "pop.genPoolDiedEmpty",
        Some(PoolSource::OppDied) => "pop.genPoolOppDiedEmpty",
        Some(PoolSource::OppDeck) => "pop.genPoolNeedOppDeck",
        Some(PoolSource::Played) => "pop.genPoolPlayedEmpty",
        Some(PoolSource::SecretsTriggered) => "pop.genPoolSecretsTriggeredEmpty",
        Some(PoolSource::Cast) => "pop.genPoolCastEmpty",
        Some(PoolSource::OppPlayed) => "pop.genPoolOppPlayedEmpty",
        Some(PoolSource::OppCast) => "pop.genPoolOppCastEmpty",
        Some(PoolSource::Discarded) => "pop.genPoolDiscardedEmpty",
        Some(PoolSource::StartingHand) => "pop.genPoolStartingHandEmpty",
        Some(PoolSource::Collectible | PoolSource::OppClass) | None => "pop.genPoolEmpty",
    }
}

/// 译文等于键名时使用原文，否则使用译文。
pub(super) fn key_or_raw(translated: String, key: &str, raw: &str) -> String {
    if translated == key {
        raw.to_owned()
    } else {
        translated
    }
}

/// 同时应用生成池的全部筛选条件，保留原牌表顺序。
pub(super) fn pool_filter<'a>(cards: &'a [CardLiteVM], f: &PoolFilter) -> Vec<&'a CardLiteVM> {
    cards
        .iter()
        .filter(|c| {
            (f.query.is_empty() || gen_pool_query_match(&c.name, &c.card_id, &f.query))
                && f.cost
                    .as_deref()
                    .is_none_or(|k| gen_pool_cost_key(c.cost) == k)
                && f.kind
                    .as_deref()
                    .is_none_or(|k| c.card_type.as_deref().unwrap_or_default() == k)
                && f.atk
                    .as_deref()
                    .is_none_or(|k| gen_pool_stat_match(c.attack, k))
                && f.hp
                    .as_deref()
                    .is_none_or(|k| gen_pool_stat_match(c.health, k))
                && f.mech.as_deref().is_none_or(|k| {
                    c.mechanics
                        .as_ref()
                        .is_some_and(|m| m.iter().map(String::as_str).any(|x| x == k))
                })
        })
        .collect()
}

/// 费用 chip 按数值升序去重，并附每档张数。
pub(super) fn pool_cost_chips(cards: &[CardLiteVM]) -> Vec<(String, usize)> {
    let mut costs: Vec<i64> = cards.iter().map(|c| c.cost.max(0)).collect();
    costs.sort_unstable();
    costs.dedup();
    costs
        .into_iter()
        .map(|k| {
            let n = cards.iter().filter(|c| c.cost.max(0) == k).count();
            (k.to_string(), n)
        })
        .collect()
}

/// 类型 chip 去重并按字符串字节字典序排列。
///
/// 二分有序插入与 String 的 Ord 字节字典序一致，
/// 已存在的类型不重复插入，避免额外单态化 String 稳定排序与 B 树批量构造。
/// 二分查到新类型后才克隆，不为已有类型分配新字符串。
pub(super) fn pool_types(cards: &[CardLiteVM]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for t in cards.iter().filter_map(|c| c.card_type.as_deref()) {
        if t.is_empty() {
            continue;
        }
        if let Err(at) = out.binary_search_by(|x| x.as_str().cmp(t)) {
            out.insert(at, t.to_owned());
        }
    }
    out
}

/// 攻击或生命的有效档位多于一个时才生成 chip；小于6的逐值升序，其他归入6+。
/// 两种属性共用同一个循环，避免为两个迭代器闭包分别生成筛选与排序代码。
#[inline(never)]
pub(super) fn pool_stat_chips(
    cards: &[CardLiteVM],
    stat: fn(&CardLiteVM) -> Option<i64>,
) -> Option<(Vec<i64>, bool)> {
    let mut distinct: Vec<i64> = Vec::new();
    for v in cards.iter().filter_map(stat) {
        if !distinct.contains(&v) {
            distinct.push(v);
        }
    }
    if distinct.len() <= 1 {
        return None;
    }
    let mut compact: Vec<i64> = distinct.iter().copied().filter(|n| *n < 6).collect();
    compact.sort_unstable();
    Some((compact, distinct.iter().any(|n| *n >= 6)))
}

/// 机制 chip 按次数降序，同次数保留首次出现顺序；filter_chips 再按译文和上限选择实际显示项。
pub(super) fn pool_mech_chips(cards: &[CardLiteVM]) -> Vec<(String, usize)> {
    let mut counts: Vec<(String, usize)> = Vec::new();
    for mech in cards.iter().filter_map(|c| c.mechanics.as_ref()).flatten() {
        match counts.iter_mut().find(|(k, _)| k == mech) {
            Some((_, n)) => *n += 1,
            None => counts.push((mech.clone(), 1)),
        }
    }
    // 次数降序、同数保持首次出现顺序 = `sort_by_key(|a| Reverse(a.1))`。手写插入排序：只在前一项次数严格更少时前移，
    // 同数永不互换（稳定），排出的次序与稳定排序逐项相同；机制只有十几种，不值得为它单态化一份
    // (String, usize) 稳定排序的单态化。
    for i in 1..counts.len() {
        let mut j = i;
        while j > 0 && counts[j - 1].1 < counts[j].1 {
            counts.swap(j - 1, j);
            j -= 1;
        }
    }
    counts
}

/// 机制 chip 的文案：关键词取 `marker.*`，三种生成池专用机制取各自的键；字典里没有的机制不出 chip（不把内部键给用户看）。
pub(super) fn mech_label(tr: Tr, mech: &str) -> Option<String> {
    let key = match mech {
        "OBJECTIVE" => "overlay.ongoingSpell".to_owned(),
        "PALADIN_AURA" => "pop.paladinAura".to_owned(),
        "OLD_GOD" => "pop.oldGod".to_owned(),
        _ => format!("marker.{mech}"),
    };
    Some(tr.get_or(&key, String::new())).filter(|label| !label.is_empty())
}

impl PoolData {
    pub(super) fn dynamic(&self) -> Option<&DynamicRelatedVM> {
        match self.part {
            Some(index) => self
                .detail
                .dynamic_parts
                .as_ref()?
                .get(index)
                .map(|p| &p.dynamic),
            None => self.detail.dynamic.as_ref(),
        }
    }

    pub(super) fn branches(&self) -> &[DynamicRelatedBranchVM] {
        self.dynamic()
            .and_then(|d| d.branches.as_deref())
            .unwrap_or_default()
    }

    pub(super) fn active(&self, branch: usize) -> (&[CardLiteVM], Option<PoolSource>) {
        let Some(dy) = self.dynamic() else {
            return (&[], None);
        };
        if self.branches().is_empty() {
            return (dy.cards.as_slice(), dy.pool_source);
        }
        match self.branches().get(branch) {
            Some(b) => (b.cards.as_slice(), b.pool_source),
            None => (&[], None),
        }
    }

    /// 当前页签的背面牌张数：有分支时取这一支自己的 `unknownCount`，无分支取整块的。
    /// 只给了整块合计的单支旧形状照整块判（宿主给单支池时两处写的是同一个数）。
    pub(super) fn backs(&self, branch: usize) -> Option<i64> {
        let dy = self.dynamic()?;
        let branches = self.branches();
        if branches.is_empty() {
            return hidden_count(dy);
        }
        let own = branch_hidden_count(branches.get(branch)?);
        own.or_else(|| (branches.len() == 1).then(|| hidden_count(dy)).flatten())
    }

    /// 任一页签有背面牌。它们费用、类型都不明，搜索词跨页签保留，所以有一支带背面牌时整个浏览器都不出搜索框。
    pub(super) fn has_backs(&self) -> bool {
        let tabs = self.branches().len().max(1);
        (0..tabs).any(|branch| self.backs(branch).is_some())
    }
}

/// 分支 / 类型标签：`pop.pool_<label>`，缺译显示原文。
pub(super) fn branch_label(tr: Tr, label: &str) -> String {
    if let Some(n) = label.strip_prefix("observedChoice:") {
        return tr.fmt("pop.observedChoiceNumber", &[("n", n)]);
    }
    let key = format!("pop.pool_{label}");
    key_or_raw(tr.fmt(&key, &[]), &key, label)
}

/// 一枚筛选 chip：再点一次取消。
///
/// 回调装箱后交给非泛型的 [`pool_chip_view`]：六个调用点的按钮视图（含 `on:click` 闭包类型）只单态化
/// 一份；调用方本来就 `.into_any()`，这里直接给 `AnyView`（`AnyView::into_any` 原样返回），DOM 与事件逐项不变。
pub(super) fn pool_chip(
    label: String,
    key: String,
    selected: Option<String>,
    on_pick: impl Fn(Option<String>) + 'static,
) -> AnyView {
    pool_chip_view(label, key, selected, false, Box::new(on_pick))
}

/// [`pool_chip`] 与翻页按钮共用的非泛型本体。
#[inline(never)]
pub(super) fn pool_chip_view(
    label: String,
    key: String,
    selected: Option<String>,
    disabled: bool,
    on_pick: Box<dyn Fn(Option<String>)>,
) -> AnyView {
    let active = selected.as_deref() == Some(key.as_str());
    let class = if active {
        "pop-cost-chip active"
    } else {
        "pop-cost-chip"
    };
    view! {
        <button
            type="button"
            class=class
            disabled=disabled
            on:click=move |ev| {
                ev.prevent_default();
                ev.stop_propagation();
                on_pick((!active).then(|| key.clone()));
            }
        >
            {label}
        </button>
    }
    .into_any()
}

/// 点击当前分支回到第0支；切换时清除筛选与页码，保留搜索词。
/// 页签上的张数 = 这一支的已知牌 + 它自己的背面牌。
pub(super) fn branch_chips(data: &PoolData, ctl: PoolCtl, tr: Tr) -> Vec<AnyView> {
    let current = ctl.branch.get().to_string();
    data.branches()
        .iter()
        .enumerate()
        .map(|(i, b)| {
            let total = (b.cards.len() as i64).saturating_add(data.backs(i).unwrap_or(0));
            let label = format!("{} ×{total}", branch_label(tr, &b.label));
            pool_chip(label, i.to_string(), Some(current.clone()), move |next| {
                ctl.branch
                    .set(next.and_then(|n| n.parse().ok()).unwrap_or(0));
                ctl.filter.update(|f| {
                    *f = PoolFilter {
                        query: std::mem::take(&mut f.query),
                        ..PoolFilter::default()
                    };
                });
                ctl.page.set(0);
            })
            .into_any()
        })
        .collect()
}

/// 身材 chip 一组（攻或血）。
pub(super) fn stat_chips(
    out: &mut Vec<AnyView>,
    values: Option<(Vec<i64>, bool)>,
    labels: (&'static str, &'static str),
    selected: Option<String>,
    ctl: PoolCtl,
    tr: Tr,
    set: fn(&mut PoolFilter, Option<String>),
) {
    let Some((compact, six_plus)) = values else {
        return;
    };
    let pick = move |next: Option<String>| {
        ctl.filter.update(|f| set(f, next));
        ctl.page.set(0);
    };
    for n in compact {
        let n_text = n.to_string();
        let label = tr.fmt(labels.0, &[("n", n_text.as_str())]);
        out.push(pool_chip(label, n_text, selected.clone(), pick).into_any());
    }
    if six_plus {
        let label = tr.fmt(labels.1, &[]);
        out.push(pool_chip(label, "6+".to_owned(), selected, pick).into_any());
    }
}

/// 筛选 chip 顺序：费用（含全部）、类型、攻击、生命、机制。
pub(super) fn filter_chips(data: &PoolData, ctl: PoolCtl, tr: Tr) -> Vec<AnyView> {
    let f = ctl.filter.get();
    let (cards, _) = data.active(ctl.branch.get());
    let mut out: Vec<AnyView> = Vec::new();
    let costs = pool_cost_chips(cards);
    if costs.len() > 1 {
        let all_selected = Some(f.cost.clone().unwrap_or_default());
        out.push(
            pool_chip(
                tr.t("pop.genPoolAll")(),
                String::new(),
                all_selected,
                move |_| {
                    ctl.filter.update(|f| f.cost = None);
                    ctl.page.set(0);
                },
            )
            .into_any(),
        );
        for (key, n) in costs {
            let label = format!("{key}×{n}");
            out.push(
                pool_chip(label, key, f.cost.clone(), move |next| {
                    ctl.filter.update(|f| f.cost = next);
                    ctl.page.set(0);
                })
                .into_any(),
            );
        }
    }
    let kinds = pool_types(cards);
    if kinds.len() > 1 {
        for kind in kinds {
            let label = branch_label(tr, &kind.to_lowercase());
            out.push(
                pool_chip(label, kind, f.kind.clone(), move |next| {
                    ctl.filter.update(|f| f.kind = next);
                    ctl.page.set(0);
                })
                .into_any(),
            );
        }
    }
    stat_chips(
        &mut out,
        pool_stat_chips(cards, |c| c.attack),
        ("pop.atkN", "pop.atk6plus"),
        f.atk.clone(),
        ctl,
        tr,
        |f, v| f.atk = v,
    );
    stat_chips(
        &mut out,
        pool_stat_chips(cards, |c| c.health),
        ("pop.hpN", "pop.hp6plus"),
        f.hp.clone(),
        ctl,
        tr,
        |f, v| f.hp = v,
    );
    // 有译文的机制按次数排序后最多显示8个。
    let mut mech_shown = 0;
    for (mech, n) in pool_mech_chips(cards) {
        if mech_shown == 8 {
            break;
        }
        let Some(name) = mech_label(tr, &mech) else {
            continue;
        };
        mech_shown += 1;
        let label = format!("{name}×{n}");
        out.push(
            pool_chip(label, mech, f.mech.clone(), move |next| {
                ctl.filter.update(|f| f.mech = next);
                ctl.page.set(0);
            })
            .into_any(),
        );
    }
    out
}

/// 当前页网格标题显示来源与筛后张数，空页使用对应来源的空态词条。
pub(super) fn pool_list(data: &PoolData, ctl: PoolCtl, tr: Tr, locale: &'static str) -> AnyView {
    let f = ctl.filter.get();
    let branch = ctl.branch.get();
    let (cards, source) = data.active(branch);
    let shown = pool_filter(cards, &f);
    let page = gen_pool_page_clamp(ctl.page.get(), shown.len(), GEN_PAGE);
    // 当前页签的背面牌（有它时这一支不出筛选，`shown` 即全部已知牌）排在最后一页末尾；标题写总数
    let backs = data.backs(branch);
    let heading_key = data.dynamic().and_then(|pool| pool.title_key.as_deref())
        .filter(|key| tr.has(key)).unwrap_or_else(|| gen_pool_heading_key(source));
    let heading = format!(
        "{} ×{}",
        tr.fmt(heading_key, &[]),
        (shown.len() as i64).saturating_add(backs.unwrap_or(0))
    );
    let backs = backs.filter(|_| page + 1 == gen_pool_page_count(shown.len(), GEN_PAGE));
    let slice = shown
        .get(gen_pool_page_range(page, shown.len(), GEN_PAGE))
        .unwrap_or_default()
        .to_vec();
    if slice.is_empty() && backs.is_none() {
        let empty = tr.fmt(gen_pool_empty_key(source), &[]);
        view! {
            <div class="pop-title">{heading}</div>
            <div class="pop-rel-more">{empty}</div>
        }
        .into_any()
    } else if let Some(assemble) = data.dynamic().and_then(|d| d.assemble.as_ref()) {
        let selected = data.branches().get(branch).map(|b| b.label.as_str());
        let rows = slice
            .into_iter()
            .filter_map(|card| {
                let text = assemble.components.get(&card.card_id)?;
                let halves = if Lang::from_tag(locale) == Lang::ZhCn {
                    &text.zh
                } else {
                    &text.en
                };
                let top = halves[0].clone();
                let bottom = halves[1].clone();
                let name = format!("{} · {}", card.cost, card.name);
                Some(
                    view! {
                        <details class="pop-assemble-component">
                            <summary>{name}</summary>
                            {(selected != Some("assembleSelectedSecond")).then(|| view! {
                                <p><strong>{tr.t("pop.assembleTop")}</strong>{" · "}{top}</p>
                            })}
                            {(selected != Some("assembleSelectedFirst")).then(|| view! {
                                <p><strong>{tr.t("pop.assembleBottom")}</strong>{" · "}{bottom}</p>
                            })}
                        </details>
                    }
                    .into_any(),
                )
            })
            .collect::<Vec<_>>();
        view! { <div class="pop-title">{heading}</div>{rows} }.into_any()
    } else {
        pop_rel_group("pop-title", heading, slice, backs, locale).into_any()
    }
}

/// 筛后结果超过一页时才显示分页控件。
pub(super) fn pool_pager(data: &PoolData, ctl: PoolCtl, tr: Tr) -> Option<AnyView> {
    let f = ctl.filter.get();
    let (cards, _) = data.active(ctl.branch.get());
    let total = pool_filter(cards, &f).len();
    if total <= GEN_PAGE {
        return None;
    }
    let pages = gen_pool_page_count(total, GEN_PAGE);
    let page = gen_pool_page_clamp(ctl.page.get(), total, GEN_PAGE);
    let (page_text, pages_text) = ((page + 1).to_string(), pages.to_string());
    let info = tr.fmt(
        "pop.genPoolPage",
        &[("page", page_text.as_str()), ("pages", pages_text.as_str())],
    );
    let at_first = page == 0;
    let at_last = page + 1 >= pages;
    let button = |label, disabled, target| {
        pool_chip_view(
            tr.get(label),
            String::new(),
            None,
            disabled,
            Box::new(move |_| ctl.page.set(target)),
        )
    };
    let prev = button("pop.genPoolPrev", at_first, page.saturating_sub(1));
    let next = button("pop.genPoolNext", at_last, page + 1);
    Some(
        view! {
            {prev}
            <span class="pop-rel-more">{info}</span>
            {next}
        }
        .into_any(),
    )
}

/// 生成池浏览器：[分支页签] [搜索] 筛选 chip、网格、翻页；`search=false` 时不造
/// 搜索框（费用 / 属性 chip 与翻页照常）。
pub(super) fn gen_pool_browser(
    data: &PoolData,
    tr: Tr,
    locale: &'static str,
    search: bool,
) -> AnyView {
    let notice = data
        .dynamic()
        .and_then(|d| d.assemble.as_ref())
        .map(|info| {
            let text = tr.fmt("pop.assembleRange", &[]);
            let build = tr.fmt("pop.assembleBuild", &[("build", &info.game_build)]);
            view! { <div class="pop-meta">{text}</div><div class="pop-rel-more">{build}</div> }
                .into_any()
        });
    // 隐藏身份的牌费用、类型都不明，按条件筛不出它们：有背面牌的页签不出筛选 chip；搜索词跨页签保留，
    // 所以任一页签有背面牌时整个浏览器都不出搜索框
    let searchable = search && !data.has_backs();
    let data = data.clone();
    let ctl = PoolCtl {
        branch: RwSignal::new(0),
        filter: RwSignal::new(PoolFilter::default()),
        page: RwSignal::new(0),
    };
    let tabs = (data.branches().len() > 1).then(|| {
        let data = data.clone();
        view! { <div class="pop-cost-chips">{move || branch_chips(&data, ctl, tr)}</div> }
            .into_any()
    });
    let summary = (data.branches().len() == 1).then(|| {
        let label = branch_label(tr, &data.branches()[0].label);
        view! { <div class="pop-meta">{label}</div> }.into_any()
    });
    let chips = {
        let data = data.clone();
        move || {
            data.backs(ctl.branch.get()).is_none().then(|| {
                view! { <div class="pop-cost-chips">{filter_chips(&data, ctl, tr)}</div> }
            })
        }
    };
    let list = {
        let data = data.clone();
        move || pool_list(&data, ctl, tr, locale)
    };
    let pager = move || pool_pager(&data, ctl, tr);
    let search_box = searchable.then(|| {
        view! {
            <input
                type="search"
                class="pop-gen-search"
                placeholder=tr.t("pop.genPoolSearch")
                on:input=move |ev| {
                    let query = event_target_value(&ev).trim().to_owned();
                    ctl.filter.update(|f| f.query = query);
                    ctl.page.set(0);
                }
                on:click=move |ev| ev.stop_propagation()
            />
        }
        .into_any()
    });
    view! {
        {notice}
        {tabs}
        {summary}
        {search_box}
        {chips}
        <div>{list}</div>
        <div class="pop-gen-pager">{pager}</div>
    }
    .into_any()
}
