//! 英雄列表（TS `overlayBg/main.ts` `renderBgMain` 的空态与英雄行段）：等待卡、`.bg-hero-row`（名次 tile / 头像 / 名字 /
//! 我方或队友圆点 / 下个对手箭头 / 血量 · 酒馆等级 · 云端场均），带交手阵容时整行与 `.bg-last-board` 包进 `.bg-hero-group`。
//!
//! 原样数据（身份 / 名字 / 名次数字 / 等级数字 / 阵容卡牌）读 `bg.heroes[i]`，派生（名次色档、血量文案、升本回合、云端胶囊、
//! 饰品名、阵容取哪份）读与之逐下标对齐的 `bgPanel.heroes[i]`。结构 = 以 [`RowKey`]（cardId + 同 cardId 第几个 + 带不带阵容）
//! 为键的 `<For>`：宿主每帧按名次重排时只挪行节点，不整段新建 + 卸旧（r15-ovl-perf ①）；每行按行键在行键表里找本帧下标
//! （`row_at`，只在行键表变了时重找），英雄行与阵容各读本行的一半（`HeroPart`，各自只比较自己那一半）。
//! 行内每块各有 `Memo`：战斗阶段每帧只有各行 `.hp` 的文本 / class 在变，名次 / 等级 / 场均 / 阵容只在自己变了时重建那一小块。

use hm_contract::bg_panel::{BgHeroBoardVM, BgHeroCloudVM, BgHeroRowVM, BgHeroTierVM, BgPlaceTone};
use hm_contract::types::{BgBoardCardVM, UiText};
use leptos::prelude::*;

use super::{
    follow_tip, hero_memo, hero_src, kv_tip, opt, ui, BoardCard, HeroPart, HeroSrc, Tip, LINGER,
};
use crate::components::card_art_tile_css;
use crate::components::card_row::CardRow;
use crate::i18n::Tr;
use crate::overlay::ctx::{memo_step, overlay_row_style, use_overlay, OverlayCtx};
use crate::overlay::frame::OvlBgHero as BgHeroVM;

/// `#bg-main` 的英雄段：英雄列表还没解析出来时是等待卡（§6.13 `.waiting-card`），否则逐个英雄一行 / 一组。
/// 行集合是以 [`RowKey`] 为键的 `<For>`：名次变了只挪节点；`grouped` 翻转 = 键变 = 整行换新（同改前）。
#[component]
pub(super) fn HeroList() -> impl IntoView {
    let ctx = use_overlay();
    // 结构：每个英雄一个行键（cardId + 同 cardId 第几个 + 带不带悬停阵容——决定外面包不包 `.bg-hero-group`）
    // 在借用上比较（r15-ovl-perf-rows）：英雄序列没变不分配、不通知（改前每次 `bgPanel` 变都整份重建行键再比较）
    let keys = Memo::new_owning(move |prev: Option<Vec<RowKey>>| {
        ctx.frame.bg_panel.with(|p| {
            let heroes = p.as_ref().map(|p| p.heroes.as_slice()).unwrap_or_default();
            match prev {
                Some(prev) if keys_match(&prev, heroes) => (prev, false),
                _ => (row_keys(heroes), true),
            }
        })
    });
    view! {
        {move || keys.with(Vec::is_empty).then(|| waiting_card(ctx.tr))}
        <For
            each={move || keys.get()}
            key={|k: &RowKey| k.clone()}
            children={move |row: RowKey| {
                // 每行一个下标 Memo（行键表变了才重找），英雄行与阵容共用
                let at = row_at(keys, &row);
                if row.grouped {
                    view! { <HeroGroup at=at/> }.into_any()
                } else {
                    view! { <HeroRow at=at/> }.into_any()
                }
            }}
        />
    }
}

/// 英雄行的键：英雄 cardId（`bgPanel.heroes[i].heroCardId`）+ 同一 cardId 在列表里第几次出现（选人前的占位英雄可能重复，
/// 靠它保证 `<For>` 的键唯一）+ 该行带不带交手阵容（翻转即换键，整行换新）。
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct RowKey {
    card_id: String,
    nth: usize,
    grouped: bool,
}

/// 按显示顺序由派生行算行键（O(n²)，n 是英雄数，至多 8）。
fn row_keys(heroes: &[BgHeroRowVM]) -> Vec<RowKey> {
    heroes
        .iter()
        .enumerate()
        .map(|(i, h)| RowKey {
            card_id: h.hero_card_id.clone(),
            nth: heroes[..i]
                .iter()
                .filter(|prev| prev.hero_card_id == h.hero_card_id)
                .count(),
            grouped: h.board.is_some(),
        })
        .collect()
}

/// 上一份行键与本帧派生行对得上（不分配）：张数相同、逐个 cardId 与「带不带阵容」相同。`nth` 只由 cardId 序列决定，
/// cardId 序列相同则 `nth` 逐个相同，不必再数。
fn keys_match(prev: &[RowKey], heroes: &[BgHeroRowVM]) -> bool {
    prev.len() == heroes.len()
        && prev
            .iter()
            .zip(heroes)
            .all(|(k, h)| k.card_id == h.hero_card_id && k.grouped == h.board.is_some())
}

/// 行键在本帧行键表里的下标 = 本帧派生行里第 `nth` 个 cardId 为 `card_id` 的那行（`grouped` 不看）；已不在列表里时 `None`。
fn key_index(keys: &[RowKey], card_id: &str, nth: usize) -> Option<usize> {
    keys.iter()
        .position(|k| k.card_id == card_id && k.nth == nth)
}

/// 一行的本帧下标（`hero_src` 的输入）：重排后跟着走。读的是列表层的行键表（r15-ovl-perf-s2）——只在英雄序列 / 带不带
/// 阵容变了时重找；改前每行（带阵容的行两份）每帧订阅整份 `bgPanel`、按 cardId 扫一遍 heroes。
fn row_at(keys: Memo<Vec<RowKey>>, row: &RowKey) -> Memo<Option<usize>> {
    let (card_id, nth) = (row.card_id.clone(), row.nth);
    Memo::new(move |_| keys.with(|ks| key_index(ks, &card_id, nth)))
}

/// 空态（刚进战棋、英雄列表还没解析出来）：图标 + 标题 + 状态行。
fn waiting_card(tr: Tr) -> impl IntoView {
    view! {
        <div class="waiting-card">
            <div class="head">
                <svg class="ic" aria-hidden="true">
                    <use href="#i-status"></use>
                </svg>
                <span>{tr.get("overlay.bgTitle")}</span>
            </div>
            <div class="state">{crate::pages::t_or(tr, "bg.waiting", "…".to_owned())}</div>
        </div>
    }
}

/// 英雄行与阵容浮层的 hover 容器（P2-21）：展开由 CSS `.bg-hero-group:hover` 驱动，JS 只留 150 ms 的 `.linger` 宽限
/// （斜向滑出 / 短暂越界不闪没）。同一时刻至多一个计时器，组件卸载时清掉。
#[component]
fn HeroGroup(at: Memo<Option<usize>>) -> impl IntoView {
    let linger = RwSignal::new(false);
    let timer = StoredValue::new(None::<crate::timers::Timer>);
    let clear = move || {
        timer.update_value(|t| {
            if let Some(handle) = t.take() {
                handle.clear();
            }
        });
    };
    on_cleanup(clear);
    let enter = move |_: web_sys::MouseEvent| {
        clear();
        if linger.get_untracked() {
            linger.set(false);
        }
    };
    let leave = move |_: web_sys::MouseEvent| {
        clear();
        if !linger.get_untracked() {
            linger.set(true);
        }
        let done = move || {
            timer.set_value(None);
            linger.set(false);
        };
        match crate::timers::timeout(done, LINGER) {
            Ok(handle) => timer.set_value(Some(handle)),
            Err(err) => leptos::logging::warn!("[hm-ui] 交手阵容宽限计时失败：{err:?}"),
        }
    };
    view! {
        <div class=move || group_class(linger.get()) on:mouseenter=enter on:mouseleave=leave>
            <HeroRow at=at/>
            <HeroBoard at=at/>
        </div>
    }
}

const fn group_class(linger: bool) -> &'static str {
    if linger {
        "bg-hero-group linger"
    } else {
        "bg-hero-group"
    }
}

/// 英雄行的身份部分（行 class、背景、名字、圆点 / 箭头）。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct HeroIdent {
    card_id: String,
    name: String,
    mine: bool,
    teammate: bool,
    next: bool,
}

impl HeroIdent {
    fn of(h: &BgHeroVM) -> Self {
        Self {
            card_id: h.hero_card_id.clone(),
            name: h.name.clone(),
            mine: h.is_mine == Some(true),
            teammate: h.is_teammate == Some(true),
            next: h.is_next_opponent == Some(true),
        }
    }

    /// 与 [`HeroIdent::of`]`(h)` 相等（借用上比较，不分配）。
    fn same(&self, h: &BgHeroVM) -> bool {
        self.card_id == h.hero_card_id
            && self.name == h.name
            && self.mine == (h.is_mine == Some(true))
            && self.teammate == (h.is_teammate == Some(true))
            && self.next == (h.is_next_opponent == Some(true))
    }
}

/// [`HeroRow`] 身份块的一步（r15-ovl-perf-s2）：与上一份在借用上相等就原样留下（不克隆两段字符串、不通知）。
fn ident_step(prev: Option<Option<HeroIdent>>, s: Option<&HeroSrc>) -> (Option<HeroIdent>, bool) {
    match (prev, s) {
        (Some(Some(p)), Some((h, _))) if p.same(h) => (Some(p), false),
        (Some(None), None) => (None, false),
        (_, s) => (s.map(|(h, _)| HeroIdent::of(h)), true),
    }
}

/// 行 class（TS：`bg-hero-row` + ` next-opp` + ` me` + ` teammate`，按此顺序）。
fn hero_row_class(i: &HeroIdent) -> String {
    let mut cls = String::from("bg-hero-row");
    for (on, name) in [
        (i.next, " next-opp"),
        (i.mine, " me"),
        (i.teammate, " teammate"),
    ] {
        if on {
            cls.push_str(name);
        }
    }
    cls
}

/// 名次 tile 的 class（§6.11 ②：第 1 名 ok 底、前四（Duo 前二）top4、其余 err-soft；色档是宿主结论）。
const fn place_class(tone: BgPlaceTone) -> &'static str {
    match tone {
        BgPlaceTone::Top1 => "bg-place top1",
        BgPlaceTone::Top4 => "bg-place top4",
        BgPlaceTone::Bottom => "bg-place bottom",
    }
}

const fn hp_class(low: bool) -> &'static str {
    if low {
        "hp low"
    } else {
        "hp"
    }
}

/// 本行英雄（[`hero_src`]）一个字段的记忆（r15-ovl-perf-s4）：借用上比较（[`memo_step`]），没变不克隆、不通知；行已
/// 移出或该字段缺省时 `None`。改前各块用 `hero_memo` 在本行任一字段变了（战斗阶段多是血量）时把自己那块整份克隆一次
/// 再比较（饰品 / 名次提示 / 等级键值表 / 场均四块都在克隆）。`pick` 用函数指针：每种字段类型只单态化一份。
fn row_field<T>(src: Memo<Option<HeroSrc>>, pick: fn(&HeroSrc) -> Option<&T>) -> Memo<Option<T>>
where
    T: Clone + PartialEq + Send + Sync + 'static,
{
    Memo::new_owning(move |prev| src.with(|s| memo_step(prev, s.as_ref().and_then(pick))))
}

/// 一个英雄行 `.bg-hero-row`（本帧下标 `at`，见 `row_at`）。
///
/// r15-ovl-perf-s4：字段记忆在借用上比较（[`row_field`]）、小值按值比较（`hero_memo` 只取 `Copy` 值），本行只有血量变的帧
/// 只重跑 `.hp` 文本（低血翻转时才动 class）；只有名次数字 / 色档 / 提示变的帧只改名次 tile 的数字文本 / class / 提示
/// 属性，tile 只在「有没有名次 / 是不是第 1 名（星）」翻转时重建。等级与场均照旧整块重建，但只在自己变了时。
#[component]
fn HeroRow(at: Memo<Option<usize>>) -> impl IntoView {
    let ctx = use_overlay();
    let tr = ctx.tr;
    let src = hero_src(ctx, at, HeroPart::Row);
    let ident = Memo::new_owning(move |prev| src.with(|s| ident_step(prev, s.as_ref())));
    let trinkets = row_field::<String>(src, |s| s.1.trinkets.as_ref());
    let hp_text = row_field::<String>(src, |s| Some(&s.1.hp_text));
    let hp_low = hero_memo(src, |_, r| r.hp_low);
    let place_tone = hero_memo(src, |_, r| r.place.as_ref().map(|p| p.tone));
    let place_star = Memo::new(move |_| place_tone.get().flatten().map(|t| t == BgPlaceTone::Top1));
    let place_n = hero_memo(src, |h, _| h.place.unwrap_or_default());
    let place_tip_src = row_field::<UiText>(src, |s| s.1.place.as_ref().map(|p| &p.tip));
    let place_tip =
        Memo::new(move |_| place_tip_src.with(|t| t.as_ref().and_then(|t| opt(ui(ctx, t)))));
    let level = hero_memo(src, |h, _| h.tech_level);
    let tier = row_field::<BgHeroTierVM>(src, |s| s.1.tier.as_ref());
    let cloud = row_field::<BgHeroCloudVM>(src, |s| s.1.cloud.as_ref());
    let card_id =
        Memo::new(move |_| ident.with(|i| i.as_ref().and_then(|i| opt(i.card_id.clone()))));
    let art = Memo::new(move |_| card_id.with(|id| id.as_deref().map(card_art_tile_css)));
    let name = move || ident.with(|i| i.as_ref().map(|i| i.name.clone()).unwrap_or_default());
    // 对手已获得饰品（日志可见时）：整行与名字都挂键值提示 [[饰品, 名字列表]]，标题是英雄名
    let kv = Memo::new(move |_| {
        trinkets
            .with(|l| {
                l.as_ref()
                    .map(|l| Tip::kv(&[(tr.get("bg.trinkets"), l.clone())], &name()))
            })
            .unwrap_or_default()
    });
    // 名字：先 setTip(name, 英雄名)，有饰品再 setTipKv（title 被改写成键值表的降级文案）
    let name_tip = Memo::new(move |_| Tip::text(name()).then(kv.get()));
    // 饰品名单在悬停中可能变（C-46）：知会 tip 委托
    let row_ref = NodeRef::<leptos::html::Div>::new();
    let name_ref = NodeRef::<leptos::html::Div>::new();
    follow_tip(
        move || row_ref.try_get_untracked().flatten().map(Into::into),
        move || kv.with(|t| t.title.clone()),
    );
    follow_tip(
        move || name_ref.try_get_untracked().flatten().map(Into::into),
        move || name_tip.with(|t| t.title.clone()),
    );
    view! {
        <div
            class=move || ident.with(|i| i.as_ref().map(hero_row_class).unwrap_or_default())
            data-card-id=move || card_id.get()
            style:background-image=move || art.get()
            data-tip-kv=move || kv.with(|t| t.kv.clone())
            data-tip-title=move || kv.with(|t| t.kv_title.clone())
            title=move || kv.with(|t| t.title.clone())
            node_ref=row_ref
        >
            <div class="shade"></div>
            {move || place_star.get().map(|star| place_tile(star, place_tone, place_n, place_tip))}
            <div class="avatar" style:background-image=move || art.get()></div>
            <div
                class="name"
                data-tip=move || name_tip.with(|t| t.tip.clone())
                data-tip-kv=move || name_tip.with(|t| t.kv.clone())
                data-tip-title=move || name_tip.with(|t| t.kv_title.clone())
                title=move || name_tip.with(|t| t.title.clone())
                node_ref=name_ref
            >
                {name}
            </div>
            {move || {
                ident
                    .with(|i| i.as_ref().map(|i| (i.mine, i.teammate)))
                    .and_then(|(mine, mate)| me_dot(tr, mine, mate))
            }}
            {move || ident.with(|i| i.as_ref().is_some_and(|i| i.next)).then(|| next_icon(tr))}
            <div class="bg-meta">
                <span class=move || hp_class(hp_low.get().unwrap_or_default())>
                    {move || hp_text.get().unwrap_or_default()}
                </span>
                {move || {
                    tier.with(|t| {
                        level
                            .get()
                            .flatten()
                            .zip(t.as_ref())
                            .map(|(lv, t)| tier_capsule(ctx, lv, t))
                    })
                }}
                {move || cloud.with(|c| c.as_ref().map(|c| cloud_capsule(ctx, c)))}
            </div>
        </div>
    }
}

/// 名次 tile 20×20：第 1 名画星，其余画名次数字；名次未解析时不建（宿主 `place` 缺省）。结构只随 `star`（是不是第 1 名）
/// 重建，数字 / 色档 class / 提示各自原位改（r15-ovl-perf-s4；改前名次任一项变都重建整块、重渲染提示）。
fn place_tile(
    star: bool,
    tone: Memo<Option<Option<BgPlaceTone>>>,
    n: Memo<Option<i64>>,
    tip: Memo<Option<String>>,
) -> impl IntoView {
    let inner = if star {
        view! {
            <svg class="ic xs" aria-hidden="true">
                <use href="#i-star-f"></use>
            </svg>
        }
        .into_any()
    } else {
        view! { <span>{move || n.get().unwrap_or_default().to_string()}</span> }.into_any()
    };
    view! {
        <div
            class=move || tone.get().flatten().map_or("bg-place", place_class)
            data-tip=move || tip.get()
            title=move || tip.get()
        >
            {inner}
        </div>
    }
}

/// 自己那行的实心圆点 / Duo 队友的队伍圆点（IR-B-07，提示写明是队友）；都不是时不出。
fn me_dot(tr: Tr, mine: bool, mate: bool) -> Option<AnyView> {
    if mine {
        Some(view! { <span class="me-dot"></span> }.into_any())
    } else if mate {
        let tip = opt(tr.get("bg.myTeammateBoard"));
        Some(
            view! { <span class="me-dot teammate-dot" data-tip=tip.clone() title=tip></span> }
                .into_any(),
        )
    } else {
        None
    }
}

/// 下个对手的箭头（`i-arrow-right-f`，提示 `bg.nextOpp`）。
fn next_icon(tr: Tr) -> impl IntoView {
    let tip = opt(tr.get("bg.nextOpp"));
    view! {
        <svg class="ic next-ic" aria-hidden="true" data-tip=tip.clone() title=tip>
            <use href="#i-arrow-right-f"></use>
        </svg>
    }
}

/// 酒馆等级胶囊（§6.11 ②：`i-tier-up` 图标 + 等级；升过本时右侧小字是最近一次升本回合、全部历史进键值提示）。
fn tier_capsule(ctx: OverlayCtx, level: i64, t: &BgHeroTierVM) -> impl IntoView {
    let Tip {
        tip,
        kv,
        kv_title,
        title,
    } = kv_tip(ctx, &t.tip);
    let up = t.last_up_round.map(|round| {
        view! {
            <span class="up bg-tier-ups">
                <svg class="ic xs" aria-hidden="true">
                    <use href="#i-chevron-up"></use>
                </svg>
                <span>{round.to_string()}</span>
            </span>
        }
    });
    view! {
        <span class="bg-tier" data-tip=tip data-tip-kv=kv data-tip-title=kv_title title=title>
            <svg class="ic xs" aria-hidden="true">
                <use href="#i-tier-up"></use>
            </svg>
            <span>{level.to_string()}</span>
            {up}
        </span>
    }
}

/// Firestone 公开场均胶囊（设置开启且有有限的场均时宿主才给）。
fn cloud_capsule(ctx: OverlayCtx, c: &BgHeroCloudVM) -> impl IntoView {
    let tip = opt(ui(ctx, &c.tip));
    view! {
        <span class="bg-cloud-avg" data-tip=tip.clone() title=tip>
            {ui(ctx, &c.text)}
        </span>
    }
}

/* ───────────────────────── 交手阵容浮层 ───────────────────────── */

/// 悬停展开的交手阵容（已解析好要画的卡与历史段）。
#[derive(Clone, Debug, Default, PartialEq)]
struct BoardView {
    /// 最新一次阵容的卡（宿主 `latest` 缺省 = `lastBoard`，有值 = `boards[latest]`）
    latest: Vec<BoardCard>,
    /// 最近几次历史：[回合标签, 随从名以 ` · ` 连接（空盘「—」）]
    recent: Vec<(UiText, String)>,
    /// 交手次数
    encounters: UiText,
}

/// 历史一段的随从名（TS `snap.cards.map(c => c.name).join(' · ') || '—'`）。
fn names_line(cards: &[BgBoardCardVM]) -> String {
    let line = cards
        .iter()
        .map(|c| c.name.as_str())
        .collect::<Vec<_>>()
        .join(" · ");
    if line.is_empty() {
        "—".to_owned()
    } else {
        line
    }
}

/// `line == names_line(cards)`（`cards` 为 `None` = 宿主下标越界，画「—」），逐段剥前缀比较，不分配。
fn names_eq(line: &str, cards: Option<&[BgBoardCardVM]>) -> bool {
    let cards = cards.unwrap_or_default();
    // `names_line` 拼出空串（没有卡 / 只有一张且名字为空）时写「—」；两张以上必含分隔符，不会是空串
    if cards.is_empty() || matches!(cards, [only] if only.name.is_empty()) {
        return line == "—";
    }
    let mut rest = line;
    for (i, c) in cards.iter().enumerate() {
        if i > 0 {
            let Some(r) = rest.strip_prefix(" · ") else {
                return false;
            };
            rest = r;
        }
        let Some(r) = rest.strip_prefix(c.name.as_str()) else {
            return false;
        };
        rest = r;
    }
    rest.is_empty()
}

/// 宿主下标处那次阵容的卡（越界 / 没有历史时 `None`）。
fn snap_cards(h: &BgHeroVM, i: i64) -> Option<&[BgBoardCardVM]> {
    let boards = h.boards.as_deref().unwrap_or_default();
    usize::try_from(i)
        .ok()
        .and_then(|i| boards.get(i))
        .map(|s| s.cards.as_slice())
}

/// 最新一次阵容的卡：宿主 `latest` 缺省 = `lastBoard`，有值 = `boards[latest]`（越界为空）。
fn latest_cards<'a>(h: &'a BgHeroVM, b: &BgHeroBoardVM) -> &'a [BgBoardCardVM] {
    match b.latest {
        None => h.last_board.as_deref().unwrap_or_default(),
        Some(i) => snap_cards(h, i).unwrap_or_default(),
    }
}

/// 按宿主下标取出要画的阵容（宿主只给下标，不复制卡牌数组）。
fn board_view(h: &BgHeroVM, b: &BgHeroBoardVM) -> BoardView {
    BoardView {
        latest: latest_cards(h, b).iter().map(BoardCard::plain).collect(),
        recent: b
            .recent
            .iter()
            .map(|r| {
                let names = snap_cards(h, r.index).map_or_else(|| "—".to_owned(), names_line);
                (r.label.clone(), names)
            })
            .collect(),
        encounters: b.encounters.clone(),
    }
}

impl BoardView {
    /// 与 [`board_view`]`(h, b)` 相等（借用上比较，不分配）：卡逐张比 `BoardCard::plain` 的四项，历史段比标签与
    /// [`names_eq`]，再比交手次数。
    fn same(&self, h: &BgHeroVM, b: &BgHeroBoardVM) -> bool {
        let latest = latest_cards(h, b);
        self.encounters == b.encounters
            && self.latest.len() == latest.len()
            && self.latest.iter().zip(latest).all(|(p, c)| {
                p.cost == c.cost && p.name == c.name && p.card_id == c.card_id && p.right.is_empty()
            })
            && self.recent.len() == b.recent.len()
            && self
                .recent
                .iter()
                .zip(&b.recent)
                .all(|((label, names), r)| {
                    *label == r.label && names_eq(names, snap_cards(h, r.index))
                })
    }
}

/// [`HeroBoard`] 的一步（r15-ovl-perf-s4）：本行阵容那一半（`hero_src` Board 半）变了时，先在借用上与上一份要画的阵容
/// 比较，相等就原样留下（不分配、不通知、不重建卡牌行）；不等才重新解析。改前每次都整份 `board_view`（逐张克隆卡名 /
/// cardId、拼历史名单）再比较。
fn board_step(
    prev: Option<Option<BoardView>>,
    next: Option<(&BgHeroVM, &BgHeroBoardVM)>,
) -> (Option<BoardView>, bool) {
    match (prev, next) {
        (Some(Some(p)), Some((h, b))) if p.same(h, b) => (Some(p), false),
        (Some(None), None) => (None, false),
        (_, next) => (next.map(|(h, b)| board_view(h, b)), true),
    }
}

/// `.bg-last-board`：标题 + 最近一次阵容（卡牌行）+ 最近 2–3 次历史（标题 + 随从名）+ 交手次数。显隐全交给 CSS。
#[component]
fn HeroBoard(at: Memo<Option<usize>>) -> impl IntoView {
    let ctx = use_overlay();
    let tr = ctx.tr;
    let src = hero_src(ctx, at, HeroPart::Board);
    let board = Memo::new_owning(move |prev| {
        src.with(|s| {
            board_step(
                prev,
                s.as_ref().and_then(|(h, r)| Some((h, r.board.as_ref()?))),
            )
        })
    });
    view! {
        <div class="bg-last-board">
            {move || {
                board
                    .get()
                    .map(|b| {
                        let rows = b
                            .latest
                            .into_iter()
                            .map(|c| {
                                view! { <CardRow data=c.row_data() style=overlay_row_style()/> }
                                    .into_any()
                            })
                            .collect_view();
                        let recent = b
                            .recent
                            .into_iter()
                            .map(|(label, names)| {
                                view! {
                                    <div class="sep bg-board-turn">{ui(ctx, &label)}</div>
                                    <div class="bg-board-names">{names}</div>
                                }
                                    .into_any()
                            })
                            .collect_view();
                        view! {
                            <div class="sep">{tr.get("bg.lastBoard")}</div>
                            {rows}
                            {recent}
                            <div class="bg-encounters">{ui(ctx, &b.encounters)}</div>
                        }
                    })
            }}
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hm_contract::bg_panel::BgRecentBoardVM;
    use hm_contract::types::BgBoardSnapVM;

    fn card(id: &str, name: &str) -> BgBoardCardVM {
        BgBoardCardVM {
            card_id: id.to_owned(),
            name: name.to_owned(),
            cost: 1,
            ..BgBoardCardVM::default()
        }
    }

    /// overlayBgDuoTeamDom：队友行带 `.teammate`、自己不标队友；名次色档类名照宿主色档。
    #[test]
    fn row_and_place_classes() {
        let me = HeroIdent {
            mine: true,
            ..HeroIdent::default()
        };
        assert_eq!(hero_row_class(&me), "bg-hero-row me");
        let mate = HeroIdent {
            teammate: true,
            next: true,
            ..HeroIdent::default()
        };
        assert_eq!(hero_row_class(&mate), "bg-hero-row next-opp teammate");
        assert_eq!(hero_row_class(&HeroIdent::default()), "bg-hero-row");
        assert_eq!(place_class(BgPlaceTone::Top1), "bg-place top1");
        assert_eq!(place_class(BgPlaceTone::Top4), "bg-place top4");
        assert_eq!(place_class(BgPlaceTone::Bottom), "bg-place bottom");
        assert_eq!(hp_class(true), "hp low");
        assert_eq!(group_class(true), "bg-hero-group linger");
        // TS 的 truthy：缺省 = false
        let h = BgHeroVM {
            hero_card_id: "H".to_owned(),
            name: "英雄".to_owned(),
            is_mine: Some(false),
            is_next_opponent: Some(true),
            ..BgHeroVM::default()
        };
        let i = HeroIdent::of(&h);
        assert!(!i.mine && !i.teammate && i.next);
    }

    /// 交手阵容：latest 缺省画 lastBoard、有值画 boards[latest]；历史段按宿主下标取名、空盘写「—」。
    #[test]
    fn board_view_resolves_host_indices() {
        let h = BgHeroVM {
            last_board: Some(vec![card("A", "甲")]),
            boards: Some(vec![
                BgBoardSnapVM {
                    turn: 3,
                    cards: vec![card("B", "乙"), card("C", "丙")],
                },
                BgBoardSnapVM {
                    turn: 5,
                    cards: Vec::new(),
                },
            ]),
            ..BgHeroVM::default()
        };
        let vm = BgHeroBoardVM {
            latest: None,
            recent: vec![
                BgRecentBoardVM {
                    index: 1,
                    label: UiText::raw("T3"),
                },
                BgRecentBoardVM {
                    index: 0,
                    label: UiText::raw("T2"),
                },
                BgRecentBoardVM {
                    index: 9,
                    label: UiText::raw("T?"),
                },
            ],
            encounters: UiText::raw("2"),
        };
        let v = board_view(&h, &vm);
        assert_eq!(
            v.latest
                .iter()
                .map(|c| c.card_id.as_str())
                .collect::<Vec<_>>(),
            ["A"]
        );
        assert_eq!(
            v.recent.iter().map(|(_, n)| n.as_str()).collect::<Vec<_>>(),
            ["—", "乙 · 丙", "—"]
        );
        let latest = BgHeroBoardVM {
            latest: Some(0),
            ..vm
        };
        assert_eq!(
            board_view(&h, &latest)
                .latest
                .iter()
                .map(|c| c.name.as_str())
                .collect::<Vec<_>>(),
            ["乙", "丙"]
        );
        assert!(board_view(&BgHeroVM::default(), &latest).latest.is_empty());
    }

    fn hero_row(id: &str, grouped: bool) -> BgHeroRowVM {
        BgHeroRowVM {
            hero_card_id: id.to_owned(),
            board: grouped.then(BgHeroBoardVM::default),
            ..BgHeroRowVM::default()
        }
    }

    /// 行键表里的下标（`row_at` 的口径）。
    fn index_in(heroes: &[BgHeroRowVM], card_id: &str, nth: usize) -> Option<usize> {
        key_index(&row_keys(heroes), card_id, nth)
    }

    /// r15-ovl-perf-s2：在行键表里找下标与改前「在派生行里数第 nth 个同 cardId」同判。
    #[test]
    fn key_index_matches_scanning_the_rows() {
        let scan = |heroes: &[BgHeroRowVM], card_id: &str, nth: usize| {
            heroes
                .iter()
                .enumerate()
                .filter(|(_, h)| h.hero_card_id == card_id)
                .nth(nth)
                .map(|(i, _)| i)
        };
        let lists = [
            vec![
                hero_row("P", false),
                hero_row("Q", true),
                hero_row("P", true),
            ],
            vec![hero_row("A", false)],
            vec![],
        ];
        for heroes in &lists {
            for id in ["P", "Q", "A", "Z"] {
                for nth in 0..3 {
                    assert_eq!(
                        index_in(heroes, id, nth),
                        scan(heroes, id, nth),
                        "{id} {nth}"
                    );
                }
            }
        }
    }

    /// r15-ovl-perf-s2：身份块在借用上比较——只有名字 / cardId / 三个标记变了才通知。
    #[test]
    fn ident_step_skips_equal_idents() {
        let h = BgHeroVM {
            hero_card_id: "BG_A".to_owned(),
            name: "A".to_owned(),
            is_mine: Some(true),
            ..BgHeroVM::default()
        };
        let src: HeroSrc = (h.clone(), BgHeroRowVM::default());
        let (first, changed) = ident_step(None, Some(&src));
        assert!(changed);
        assert_eq!(first, Some(HeroIdent::of(&h)));
        let mut hp = src.clone();
        hp.0.place = Some(3);
        hp.1.hp_text = "12".to_owned();
        let (same, changed) = ident_step(Some(first), Some(&hp));
        assert!(!changed);
        let mut next = hp.clone();
        next.0.is_next_opponent = Some(true);
        let (moved, changed) = ident_step(Some(same), Some(&next));
        assert!(changed);
        assert!(moved.as_ref().is_some_and(|i| i.next));
        assert!(moved.as_ref().is_some_and(|i| i.same(&next.0)));
        let (gone, changed) = ident_step(Some(moved), None);
        assert!(changed && gone.is_none());
        assert!(!ident_step(Some(None), None).1);
    }

    fn key(id: &str, nth: usize, grouped: bool) -> RowKey {
        RowKey {
            card_id: id.to_owned(),
            nth,
            grouped,
        }
    }

    /// r15-ovl-perf ①：选人前占位英雄 cardId 重复时靠 `nth` 区分，键两两不同；`key_index` 按 (cardId, nth) 找回各自下标。
    #[test]
    fn hero_row_keys_unique_with_duplicate_card_ids() {
        let heroes = [
            hero_row("TB_P", false),
            hero_row("H1", false),
            hero_row("TB_P", false),
            hero_row("TB_P", true),
        ];
        let keys = row_keys(&heroes);
        assert_eq!(
            keys,
            [
                key("TB_P", 0, false),
                key("H1", 0, false),
                key("TB_P", 1, false),
                key("TB_P", 2, true),
            ]
        );
        for (i, k) in keys.iter().enumerate() {
            assert!(keys[..i].iter().all(|prev| prev != k), "键重复：{k:?}");
            assert_eq!(index_in(&heroes, &k.card_id, k.nth), Some(i));
        }
        assert_eq!(index_in(&heroes, "TB_P", 3), None);
        assert_eq!(index_in(&heroes, "H9", 0), None);
        assert!(row_keys(&[]).is_empty());
    }

    /// 宿主按名次重排：键集合不变、只换顺序（`<For>` 只挪节点），各键的 `key_index` 跟到新位置。
    #[test]
    fn hero_row_keys_follow_reorder() {
        let before = [
            hero_row("A", false),
            hero_row("B", true),
            hero_row("C", false),
        ];
        let after = [
            hero_row("C", false),
            hero_row("A", false),
            hero_row("B", true),
        ];
        let kb = row_keys(&before);
        let ka = row_keys(&after);
        assert_eq!(ka, [kb[2].clone(), kb[0].clone(), kb[1].clone()]);
        assert_eq!(index_in(&after, "A", 0), Some(1));
        assert_eq!(index_in(&after, "B", 0), Some(2));
        assert_eq!(index_in(&after, "C", 0), Some(0));
        // 重复 cardId 换位：nth 按显示顺序重编，同 (cardId, nth) 仍是唯一一行
        let dup = [
            hero_row("P", false),
            hero_row("Q", false),
            hero_row("P", false),
        ];
        assert_eq!(index_in(&dup, "P", 1), Some(2));
    }

    /// 带不带交手阵容翻转 = 键变（整行换新、外面包 / 不包 `.bg-hero-group`，同改前）；`key_index` 不看 grouped。
    #[test]
    fn hero_row_key_changes_when_grouped_flips() {
        let plain = row_keys(&[hero_row("A", false), hero_row("B", false)]);
        let grouped = row_keys(&[hero_row("A", true), hero_row("B", false)]);
        assert_ne!(plain[0], grouped[0]);
        assert_eq!(grouped[0], key("A", 0, true));
        assert_eq!(plain[1], grouped[1], "没翻转的行键不变");
        assert_eq!(
            index_in(&[hero_row("A", true)], "A", 0),
            index_in(&[hero_row("A", false)], "A", 0)
        );
    }

    /// 源码锁（r15-ovl-perf ①）：英雄列表是带键 `<For>`（重排只挪节点），不再整段 `collect_view` 重建。
    #[test]
    fn hero_list_is_keyed_for() {
        let src = include_str!("heroes.rs");
        let body = src
            .split("fn HeroList(")
            .nth(1)
            .and_then(|b| b.split("\n}\n").next())
            .unwrap_or_default();
        assert!(body.contains("<For"));
        assert!(!body.contains(concat!(".collect", "_view()")));
    }

    /// r15-ovl-perf-rows：`keys_match` 与「重建行键再比较」同判——英雄序列、带不带阵容、张数任一变了都不匹配；只有
    /// 非结构字段（血量文案）变了照旧匹配（不分配、不通知）。
    #[test]
    fn keys_match_agrees_with_rebuilt_keys() {
        let base = vec![
            hero_row("A", false),
            hero_row("B", true),
            hero_row("A", false),
        ];
        let keys = row_keys(&base);
        assert!(keys_match(&keys, &base));
        let cases = [
            vec![
                hero_row("B", true),
                hero_row("A", false),
                hero_row("A", false),
            ],
            vec![
                hero_row("A", false),
                hero_row("B", false),
                hero_row("A", false),
            ],
            vec![hero_row("A", false), hero_row("B", true)],
            vec![
                hero_row("A", false),
                hero_row("B", true),
                hero_row("C", false),
            ],
        ];
        for heroes in &cases {
            assert_ne!(row_keys(heroes), keys);
            assert!(!keys_match(&keys, heroes), "{heroes:?}");
        }
        let mut hp = base.clone();
        hp[1].hp_text = "12".to_owned();
        assert!(keys_match(&keys, &hp));
        assert_eq!(row_keys(&hp), keys);
    }

    /// 源码锁（r15-ovl-perf-rows → s2）：英雄行 / 阵容各块都读本行的 `hero_src`（每帧只比较一次本行、且只比较自己那一半），
    /// 不再每块各订阅整份帧子树；下标由列表层每行建一份（读行键表），英雄行与阵容共用。
    #[test]
    fn hero_blocks_read_one_row_source() {
        let src = include_str!("heroes.rs");
        for (f, part) in [
            ("fn HeroRow(", "hero_src(ctx, at, HeroPart::Row)"),
            ("fn HeroBoard(", "hero_src(ctx, at, HeroPart::Board)"),
        ] {
            let body = src
                .split(f)
                .nth(1)
                .and_then(|b| b.split("\n}\n").next())
                .unwrap_or_default();
            assert_eq!(body.matches("hero_src(").count(), 1, "{f}");
            assert!(body.contains(part), "{f}");
            assert!(!body.contains("hero_memo(ctx,"), "{f}");
            assert!(!body.contains("row_at("), "{f}");
        }
        let list = src
            .split("fn HeroList(")
            .nth(1)
            .and_then(|b| b.split("\n}\n").next())
            .unwrap_or_default();
        assert!(list.contains("keys_match(&prev, heroes)"));
        assert_eq!(list.matches("row_at(keys, &row)").count(), 1);
    }

    /// r15-ovl-perf-s4：`names_eq` 与「拼出名单再比较」同判（含空盘 / 唯一空名字写「—」、分隔符错位、顺序颠倒）。
    #[test]
    fn names_eq_agrees_with_names_line() {
        let sets: [&[&str]; 6] = [&[], &[""], &["甲"], &["甲", "乙"], &["", ""], &["—"]];
        let lines = ["—", "", "甲", "甲 · 乙", " · ", "甲 · ", "甲乙", "乙 · 甲"];
        for names in sets {
            let cards: Vec<BgBoardCardVM> = names.iter().map(|n| card("X", n)).collect();
            let own = names_line(&cards);
            for line in lines.iter().copied().chain([own.as_str()]) {
                assert_eq!(
                    names_eq(line, Some(cards.as_slice())),
                    line == names_line(&cards),
                    "{names:?} / {line:?}"
                );
            }
        }
        assert!(names_eq("—", None), "下标越界画「—」");
        assert!(!names_eq("甲", None));
    }

    /// r15-ovl-perf-s4：阵容一步——要画的阵容没变（借用上比较）不通知、不重建；卡名 / 费用 / 取哪份 / 历史名单 / 历史标签 /
    /// 交手次数任一变了都通知，结果等于重新解析；`same` 与「重新解析再比较」同判。
    #[test]
    fn board_step_skips_equal_views() {
        let h = BgHeroVM {
            last_board: Some(vec![card("A", "甲")]),
            boards: Some(vec![BgBoardSnapVM {
                turn: 3,
                cards: vec![card("B", "乙"), card("C", "丙")],
            }]),
            ..BgHeroVM::default()
        };
        let recent = |label: &str| {
            vec![
                BgRecentBoardVM {
                    index: 0,
                    label: UiText::raw(label),
                },
                BgRecentBoardVM {
                    index: 7,
                    label: UiText::raw("T?"),
                },
            ]
        };
        let vm = BgHeroBoardVM {
            latest: None,
            recent: recent("T3"),
            encounters: UiText::raw("2"),
        };
        let (first, changed) = board_step(None, Some((&h, &vm)));
        assert!(changed, "首帧通知");
        assert_eq!(first, Some(board_view(&h, &vm)));
        let (same, changed) = board_step(Some(first), Some((&h, &vm)));
        assert!(!changed, "同阵容不通知");
        let mut renamed = h.clone();
        renamed.last_board = Some(vec![card("A", "甲2")]);
        let mut cost = h.clone();
        cost.last_board = Some(vec![BgBoardCardVM {
            cost: 2,
            ..card("A", "甲")
        }]);
        let mut snap = h.clone();
        snap.boards = Some(vec![BgBoardSnapVM {
            turn: 3,
            cards: vec![card("B", "乙")],
        }]);
        let latest = BgHeroBoardVM {
            latest: Some(0),
            ..vm.clone()
        };
        let label = BgHeroBoardVM {
            recent: recent("T4"),
            ..vm.clone()
        };
        let enc = BgHeroBoardVM {
            encounters: UiText::raw("3"),
            ..vm.clone()
        };
        let cases = [
            (&renamed, &vm),
            (&cost, &vm),
            (&snap, &vm),
            (&h, &latest),
            (&h, &label),
            (&h, &enc),
        ];
        let prev = same.clone().expect("有阵容");
        assert!(prev.same(&h, &vm));
        for (hh, bb) in cases {
            assert!(!prev.same(hh, bb), "{bb:?}");
            assert_ne!(prev, board_view(hh, bb), "{bb:?}");
            let (next, changed) = board_step(Some(same.clone()), Some((hh, bb)));
            assert!(changed, "{bb:?}");
            assert_eq!(next, Some(board_view(hh, bb)));
        }
        let (gone, changed) = board_step(Some(same), None);
        assert!(changed && gone.is_none(), "阵容消失要通知");
        assert_eq!(board_step(Some(None), None), (None, false));
    }

    /// 源码锁（r15-ovl-perf-s4）：英雄行各块不在比较前克隆——`hero_memo` 只取 `Copy` 值，带分配的字段走 `row_field`
    /// （借用上比较）；`.hp` 的文本与 class 分开订阅；名次 tile 只随「是不是第 1 名」重建，数字 / class / 提示原位改。
    #[test]
    fn hero_row_fields_compare_before_clone() {
        let src = include_str!("heroes.rs");
        let block = |f: &str| {
            src.split(f)
                .nth(1)
                .and_then(|b| b.split("\n}\n").next())
                .unwrap_or_default()
        };
        let body = block("fn HeroRow(");
        for line in body.lines().filter(|l| l.contains("hero_memo(")) {
            assert!(!line.contains(".clone()"), "{line}");
        }
        assert!(body.contains("row_field::<String>(src, |s| Some(&s.1.hp_text))"));
        assert!(body.contains("hp_class(hp_low.get()"));
        assert!(body.contains("place_star.get().map(|star| place_tile(star,"));
        let tile = block("fn place_tile(");
        assert!(tile.contains("move || n.get()"));
        assert!(tile.contains("class=move || tone.get()"));
        assert!(!tile.contains("ui("), "提示在行里记忆，tile 不重渲染");
        assert!(block("fn row_field<").contains("memo_step(prev,"));
        assert!(block("fn HeroBoard(").contains("board_step("));
    }
}
