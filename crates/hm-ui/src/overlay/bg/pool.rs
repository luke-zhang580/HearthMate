//! 战棋随从池（TS `overlayBg/pool.ts`）：`#bg-pool-host` 里的 `.bg-pool-block`——种族筛选 chips、置顶操作条、
//! 「已置顶」分组、按酒馆等级的手风琴（默认全收起，展开的等级才建行）。
//!
//! 池本体（等级档 / 随从 / 「余 n」的份数）原样读低频分片 `bgPool`；种族 chips（含置顶标记）、「已置顶」分组、哪些行挂
//! `.pinned`、图钉按下态读宿主派生 `bgPanel.pool`。种族筛选的生效值与「这只随从留不留」直接调契约里的两条纯规则
//! （`hm_contract::bg_panel::bg_pool_effective_race` / `bg_pool_race_matches`），不重写。折叠 / 手风琴 / 选中种族是渲染层的
//! [`BgView`]（跨局保留，同 TS）。
//!
//! 与 TS 的差异：TS 任何变化都整建整个区块（`innerHTML = ''`）；这里结构（档位 / 行集合）与行内数值（「余 n」、置顶标记）
//! 分开更新。行卡图照 TS 经 IntersectionObserver 懒加载（[`super::tiles`]，审计 C-41）：视口外的行先挂 `data-tile-src`、
//! 背景留空，本窗口回填过的同一张直接写。

use hm_contract::bg_panel::{
    bg_pool_effective_race, bg_pool_race_matches, BgPoolPanelVM, BgPoolPinnedVM, BgRaceChipVM,
};
use hm_contract::types::{BgPoolRemainingDoubt, BgPoolVM};
use leptos::prelude::*;

use super::{follow_tip, opt, pins, pressed, tiles, toggle_head, ui, BgView};
use crate::i18n::Tr;
use crate::overlay::ctx::{use_overlay, OverlayCtx};

/// 随从池区块：本帧有随从池（`bgPool` 分片 + 宿主派生）时才建；离开战棋即整块拆掉（TS 清空 `#bg-pool-host`）。
#[component]
pub(super) fn PoolHost(st: BgView) -> impl IntoView {
    let ctx = use_overlay();
    let present = Memo::new(move |_| {
        ctx.frame.bg_pool.with(Option::is_some)
            && ctx
                .frame
                .bg_panel
                .with(|p| p.as_ref().is_some_and(|p| p.pool.is_some()))
    });
    move || present.get().then(|| pool_block(ctx, st))
}

/// 宿主随从池派生的一部分（没有时取缺省）。
fn pool_memo<T>(ctx: OverlayCtx, f: impl Fn(&BgPoolPanelVM) -> T + Send + Sync + 'static) -> Memo<T>
where
    T: Default + PartialEq + Send + Sync + 'static,
{
    Memo::new(move |_| {
        ctx.frame.bg_panel.with(|p| {
            p.as_ref()
                .and_then(|p| p.pool.as_ref())
                .map(&f)
                .unwrap_or_default()
        })
    })
}

/// CR-20：筛选跨局保留，但选中的种族在本局池里轮空时回落「全部」（TS 把 `bgPoolRaceFilter` 置空，之后这局再出现也不自动选回）。
fn race_is_stale(selected: Option<&str>, races: &[BgRaceChipVM]) -> bool {
    selected.is_some_and(|r| !r.is_empty() && r != "ALL")
        && bg_pool_effective_race(selected, races).is_none()
}

/// 筛选后还有随从的等级档：[池里的下标, 等级, 留下的只数]（TS 跳过筛完为空的档）。
fn visible_tiers(pool: &BgPoolVM, race: Option<&str>) -> Vec<(usize, i64, usize)> {
    pool.tiers
        .iter()
        .enumerate()
        .filter_map(|(i, t)| {
            let n = t
                .minions
                .iter()
                .filter(|m| bg_pool_race_matches(m, race))
                .count();
            (n > 0).then_some((i, t.tier, n))
        })
        .collect()
}

/// 某一档筛选后的随从 cardId（池序）。
fn tier_card_ids(pool: Option<&BgPoolVM>, index: usize, race: Option<&str>) -> Vec<String> {
    pool.and_then(|p| p.tiers.get(index))
        .map(|t| {
            t.minions
                .iter()
                .filter(|m| bg_pool_race_matches(m, race))
                .map(|m| m.card_id.clone())
                .collect()
        })
        .unwrap_or_default()
}

/// 种族 chip 的 class（TS：`bg-pool-chip` + 选中 `active` + 置顶 `pinned`）。
const fn chip_class(active: bool, pinned: bool) -> &'static str {
    match (active, pinned) {
        (false, false) => "bg-pool-chip",
        (true, false) => "bg-pool-chip active",
        (false, true) => "bg-pool-chip pinned",
        (true, true) => "bg-pool-chip active pinned",
    }
}

/// 「余 n」不可信的原因（TS `bg.poolRemainingDoubt.${remainingDoubt}`）。
const fn doubt_key(d: BgPoolRemainingDoubt) -> &'static str {
    match d {
        BgPoolRemainingDoubt::Duo => "bg.poolRemainingDoubt.duo",
    }
}

fn pool_block(ctx: OverlayCtx, st: BgView) -> impl IntoView {
    let tr = ctx.tr;
    let races = pool_memo(ctx, |p| p.races.clone());
    Effect::new(move |_| {
        let stale = races.with(|r| st.race.with(|sel| race_is_stale(sel.as_deref(), r)));
        if stale {
            st.race.set(None);
        }
    });
    let collapsed = st.pool_collapsed;
    // B1：「余 n」是我方占用口径的上界，标签上说清楚
    let basis = move || opt(tr.get("overlay.bgPoolBasis"));
    let label = view! {
        <span class="sep-label" data-tip=basis title=basis>
            {tr.t("overlay.bgPool")}
        </span>
    }
    .into_any();
    view! {
        <div class="bg-pool-block" on:click=pins::row_pin_click>
            {toggle_head(
                "sep bg-pool-head",
                collapsed.into(),
                Box::new(move || collapsed.update(|c| *c = !*c)),
                label,
            )}
            {move || (!collapsed.get()).then(|| pool_body(ctx, st, races))}
        </div>
    }
}

/// 展开后的区块：口径说明 → 种族 chips → 置顶操作条 → 「已置顶」分组 → 等级手风琴。
fn pool_body(ctx: OverlayCtx, st: BgView, races: Memo<Vec<BgRaceChipVM>>) -> impl IntoView {
    let tr = ctx.tr;
    let effective = Memo::new(move |_| {
        races.with(|r| {
            st.race
                .with(|sel| bg_pool_effective_race(sel.as_deref(), r).map(str::to_owned))
        })
    });
    let doubt = Memo::new(move |_| {
        ctx.frame
            .bg_pool
            .with(|p| p.as_ref().and_then(|p| p.remaining_doubt))
    });
    let pinned = pool_memo(ctx, |p| p.pinned.clone());
    let tiers = Memo::new(move |_| {
        effective.with(|race| {
            ctx.frame.bg_pool.with(|p| {
                p.as_ref()
                    .map(|p| visible_tiers(p, race.as_deref()))
                    .unwrap_or_default()
            })
        })
    });
    view! {
        // B1：口径不可信时数字会被隐藏，说明原因（复用「不支持说明」样式）
        {move || doubt.get().map(|d| view! { <div class="bg-unsupported-why">{tr.get(doubt_key(d))}</div> })}
        <div class="bg-pool-chips">
            <button
                type="button"
                class=move || chip_class(effective.with(Option::is_none), false)
                on:click=move |ev: web_sys::MouseEvent| {
                    ev.stop_propagation();
                    st.race.set(Some("ALL".to_owned()));
                }
            >
                {tr.t("race.ALL")}
            </button>
            {move || {
                races.get().into_iter().map(|chip| race_chip(ctx, st, effective, chip)).collect_view()
            }}
        </div>
        {pins::pin_bar(ctx, races, effective)}
        {move || {
            let list = pinned.get();
            (!list.is_empty()).then(|| pinned_group(tr, list))
        }}
        {move || {
            tiers
                .get()
                .into_iter()
                .map(|(index, tier, n)| tier_group(ctx, st, effective, index, tier, n))
                .collect_view()
        }}
    }
}

/// 一枚种族筛选 chip（文字是宿主取好的种族名，置顶的挂 `.pinned`）。
fn race_chip(
    ctx: OverlayCtx,
    st: BgView,
    effective: Memo<Option<String>>,
    chip: BgRaceChipVM,
) -> AnyView {
    let text = ui(ctx, &chip.text);
    let pinned = chip.pinned;
    let race = chip.race;
    let me = race.clone();
    view! {
        <button
            type="button"
            class=move || chip_class(effective.with(|e| e.as_deref() == Some(me.as_str())), pinned)
            on:click=move |ev: web_sys::MouseEvent| {
                ev.stop_propagation();
                st.race.set(Some(race.clone()));
            }
        >
            {text}
        </button>
    }
    .into_any()
}

/// 「已置顶」分组（WP-4C：置顶的随从单列在最前，不受种族筛选与等级折叠影响；按置顶顺序，本局池里没有的宿主已跳过）。
fn pinned_group(tr: Tr, list: Vec<BgPoolPinnedVM>) -> impl IntoView {
    let label = format!("{} ×{}", tr.get("bg.pin.pinned"), list.len());
    let rows = list
        .into_iter()
        .map(|p| view! { <PoolRow tier=p.tier card_id=p.card_id/> }.into_any())
        .collect_view();
    view! {
        <div class="sep bg-pool-pinned-head">
            <svg class="ic xs" aria-hidden="true">
                <use href="#i-pin"></use>
            </svg>
            <span class="sep-label">{label}</span>
        </div>
        {rows}
    }
}

/// 一个等级档：头（「N 本 ×只数」，点一下展开 / 收起）+ 展开时的随从行。
fn tier_group(
    ctx: OverlayCtx,
    st: BgView,
    effective: Memo<Option<String>>,
    index: usize,
    tier: i64,
    n: usize,
) -> AnyView {
    let tr = ctx.tr;
    let open = Memo::new(move |_| st.open_tiers.with(|t| t.contains(&tier)));
    let ids = Memo::new(move |_| {
        effective.with(|race| {
            ctx.frame
                .bg_pool
                .with(|p| tier_card_ids(p.as_ref(), index, race.as_deref()))
        })
    });
    let label = view! {
        <span class="sep-label">
            {move || format!("{} ×{n}", tr.fmt("bg.tier", &[("n", tier.to_string().as_str())]))}
        </span>
    }
    .into_any();
    let toggle = Box::new(move || {
        st.open_tiers
            .update(|t| match t.iter().position(|x| *x == tier) {
                Some(i) => {
                    t.remove(i);
                }
                None => t.push(tier),
            });
    });
    view! {
        {toggle_head(
            "sep bg-pool-tier tier-head",
            Signal::derive(move || !open.get()),
            toggle,
            label,
        )}
        {move || {
            open.get()
                .then(|| {
                    ids.get()
                        .into_iter()
                        .map(|id| view! { <PoolRow tier=tier card_id=id/> }.into_any())
                        .collect_view()
                })
        }}
    }
    .into_any()
}

/// 随从行的数据：名字、剩余、我方占用（原样读 `bgPool`）。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct PoolMinion {
    name: String,
    remaining: Option<i64>,
    seen: Option<i64>,
}

/// 按等级 + cardId 在池里找一只（先找同等级档，找不到再全池找）。
fn find_minion(pool: Option<&BgPoolVM>, tier: i64, card_id: &str) -> Option<PoolMinion> {
    let pool = pool?;
    let in_tier = pool
        .tiers
        .iter()
        .filter(|t| t.tier == tier)
        .flat_map(|t| t.minions.iter());
    let anywhere = pool.tiers.iter().flat_map(|t| t.minions.iter());
    in_tier
        .chain(anywhere)
        .find(|m| m.card_id == card_id)
        .map(|m| PoolMinion {
            name: m.name.clone(),
            remaining: m.remaining,
            seen: m.seen,
        })
}

/// 行的置顶标记：[挂 `.pinned`（随从本身或它的种族被置顶）, 图钉按下（随从本身被置顶）]。
fn pin_flags(pool: Option<&BgPoolPanelVM>, card_id: &str) -> (bool, bool) {
    pool.map_or((false, false), |p| {
        (
            p.pinned_rows.iter().any(|id| id == card_id),
            p.pinned_minions.iter().any(|id| id == card_id),
        )
    })
}

/// 「余 n」（TS `fmt('overlay.bgPoolLeft', { n: remaining, seen: seen ?? 0 })`；份数未知时空串）。
fn pool_left(tr: Tr, m: &PoolMinion) -> String {
    m.remaining
        .map(|n| {
            tr.fmt(
                "overlay.bgPoolLeft",
                &[
                    ("n", n.to_string().as_str()),
                    ("seen", m.seen.unwrap_or(0).to_string().as_str()),
                ],
            )
        })
        .unwrap_or_default()
}

const fn row_class(pinned: bool) -> &'static str {
    if pinned {
        "row pinned"
    } else {
        "row"
    }
}

const fn pin_class(on: bool) -> &'static str {
    if on {
        "bg-pin on"
    } else {
        "bg-pin"
    }
}

/// 随从池一行（TS `poolMinionRow`）：悬浮层卡牌行（宝石写酒馆等级——战棋随从 cost 多为 0，卡图背景懒加载）+ 行尾图钉按钮。
///
/// DOM 与 `CardRow`（`overlay_row_style()`，`.row`）这一档完全相同——`[.shade][.gem][.name > span][.cnt]`，没有品质 / 稀有度 /
/// 标记 / pct——外加 TS 事后 `row.append(btn)` 的 `button.bg-pin`；`CardRow` 不收子节点，所以这一种行在这里照它的 DOM 写一份
/// （报告「偏离」一节）。数值（「余 n」、置顶标记、图钉文案）各自原位更新。
#[component]
fn PoolRow(tier: i64, card_id: String) -> impl IntoView {
    let ctx = use_overlay();
    let tr = ctx.tr;
    let find_id = card_id.clone();
    let minion = Memo::new(move |_| {
        ctx.frame
            .bg_pool
            .with(|p| find_minion(p.as_ref(), tier, &find_id))
    });
    let flag_id = card_id.clone();
    let flags = Memo::new(move |_| {
        ctx.frame
            .bg_panel
            .with(|p| pin_flags(p.as_ref().and_then(|p| p.pool.as_ref()), &flag_id))
    });
    let name = move || minion.with(|m| m.as_ref().map(|m| m.name.clone()).unwrap_or_default());
    let name_tip = move || opt(name());
    let right = move || minion.with(|m| m.as_ref().map(|m| pool_left(tr, m)).unwrap_or_default());
    let label = move || {
        tr.get(if flags.get().1 {
            "bg.pin.unpin"
        } else {
            "bg.pin.pin"
        })
    };
    let row_ref = NodeRef::<leptos::html::Div>::new();
    if !card_id.is_empty() {
        // 卡图背景（TS `mkRow` → `bgPoolTiles.prepare`）：挂上后交懒加载器，卸下时停止观察（TS 整建前 `reset()`）
        let tile_id = card_id.clone();
        Effect::new(move |_| {
            if let Some(row) = row_ref.get() {
                tiles::prepare(&row, &tile_id);
            }
        });
        on_cleanup(move || {
            if let Some(Some(row)) = row_ref.try_get_untracked() {
                tiles::forget(&row);
            }
        });
    }
    // 点图钉后指针多半还停在按钮上（C-46）：文案翻成「取消置顶」时知会 tip 委托，自绘 tip 跟着换、不叠系统气泡
    let pin_ref = NodeRef::<leptos::html::Button>::new();
    follow_tip(
        move || pin_ref.try_get_untracked().flatten().map(Into::into),
        move || Some(label()),
    );
    let data_id = (!card_id.is_empty()).then_some(card_id);
    view! {
        <div class=move || row_class(flags.get().0) data-card-id=data_id node_ref=row_ref>
            <div class="shade"></div>
            <div class="gem">{tier.to_string()}</div>
            <div class="name" data-tip=name_tip title=name_tip data-tip-overflow="">
                <span>{name}</span>
            </div>
            <div class="cnt">{right}</div>
            <button
                type="button"
                class=move || pin_class(flags.get().1)
                aria-pressed=move || pressed(flags.get().1)
                aria-label=label
                data-tip=label
                title=label
                node_ref=pin_ref
            >
                <svg class="ic xs" aria-hidden="true">
                    <use href="#i-pin"></use>
                </svg>
            </button>
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hm_contract::types::{BgPoolMinionVM, BgPoolTierVM, UiText};

    fn minion(id: &str, races: &[&str], remaining: Option<i64>) -> BgPoolMinionVM {
        BgPoolMinionVM {
            card_id: id.to_owned(),
            name: format!("名{id}"),
            races: races.iter().map(|r| (*r).to_owned()).collect(),
            seen: None,
            remaining,
        }
    }

    fn pool() -> BgPoolVM {
        BgPoolVM {
            tiers: vec![
                BgPoolTierVM {
                    tier: 1,
                    minions: vec![
                        minion("BG_MURLOC", &["MURLOC"], Some(15)),
                        minion("BG_MECH", &["MECHANICAL"], Some(15)),
                    ],
                },
                BgPoolTierVM {
                    tier: 3,
                    minions: vec![minion("BG_BEAST", &["BEAST"], None)],
                },
            ],
            remaining_doubt: None,
        }
    }

    fn chip(race: &str) -> BgRaceChipVM {
        BgRaceChipVM {
            race: race.to_owned(),
            text: UiText::raw(race),
            pinned: false,
        }
    }

    /// overlayBgPoolDom「CR-20：上局选中的种族在新局轮空时回落『全部』」与对照：本局仍在时保持；`ALL` / 没选不算轮空。
    #[test]
    fn stale_race_falls_back() {
        let races = [chip("BEAST"), chip("DEMON")];
        assert!(race_is_stale(Some("MURLOC"), &races));
        assert!(!race_is_stale(Some("BEAST"), &races));
        assert!(!race_is_stale(Some("ALL"), &races));
        assert!(!race_is_stale(None, &races));
        assert!(!race_is_stale(Some(""), &races));
    }

    /// 等级手风琴：筛完为空的档不出；头上的只数是筛选后的只数；行按池序。
    #[test]
    fn tiers_follow_the_race_filter() {
        let p = pool();
        assert_eq!(visible_tiers(&p, None), vec![(0, 1, 2), (1, 3, 1)]);
        assert_eq!(visible_tiers(&p, Some("BEAST")), vec![(1, 3, 1)]);
        assert_eq!(
            visible_tiers(&p, Some("MECH")),
            Vec::<(usize, i64, usize)>::new(),
            "按原名比对，不做部落归一（同 TS）"
        );
        assert_eq!(tier_card_ids(Some(&p), 0, None), ["BG_MURLOC", "BG_MECH"]);
        assert_eq!(tier_card_ids(Some(&p), 0, Some("MURLOC")), ["BG_MURLOC"]);
        assert!(tier_card_ids(Some(&p), 9, None).is_empty());
        assert!(tier_card_ids(None, 0, None).is_empty());
    }

    /// bgPinsDom：置顶的行挂 `.pinned`、图钉按下态只看随从本身；「余 n」只在份数已知时写。
    #[test]
    fn row_flags_and_left_text() {
        let vm = BgPoolPanelVM {
            pinned_rows: vec!["BG_MURLOC".to_owned(), "BG_MECH".to_owned()],
            pinned_minions: vec!["BG_MECH".to_owned()],
            ..BgPoolPanelVM::default()
        };
        assert_eq!(pin_flags(Some(&vm), "BG_MECH"), (true, true));
        assert_eq!(
            pin_flags(Some(&vm), "BG_MURLOC"),
            (true, false),
            "种族置顶命中：行描边、图钉不按下"
        );
        assert_eq!(pin_flags(Some(&vm), "BG_X"), (false, false));
        assert_eq!(pin_flags(None, "BG_MECH"), (false, false));
        assert_eq!(row_class(true), "row pinned");
        assert_eq!(pin_class(true), "bg-pin on");
        assert_eq!(chip_class(true, true), "bg-pool-chip active pinned");
        assert_eq!(chip_class(false, false), "bg-pool-chip");
        assert_eq!(
            doubt_key(BgPoolRemainingDoubt::Duo),
            "bg.poolRemainingDoubt.duo"
        );
        let p = pool();
        let m = find_minion(Some(&p), 1, "BG_MECH").expect("一本档里有机械");
        assert_eq!(m.remaining, Some(15));
        assert_eq!(
            find_minion(Some(&p), 1, "BG_BEAST").map(|m| m.name),
            Some("名BG_BEAST".to_owned()),
            "等级对不上时全池找"
        );
        assert_eq!(find_minion(Some(&p), 1, "BG_NONE"), None);
    }

    /// C-41 接线锁（观察器跑不到原生单测里）：行背景不再随行同步写，挂上后交懒加载器、卸下时停止观察。
    #[test]
    fn pool_row_tiles_go_through_lazy_loader() {
        let src = include_str!("pool.rs");
        let body = &src[src.find("fn PoolRow(").expect("PoolRow")..];
        let body = &body[..body.find("\n}\n").expect("PoolRow 结尾")];
        assert!(
            body.contains("tiles::prepare(&row, &tile_id)"),
            "挂上后交懒加载器"
        );
        assert!(body.contains("tiles::forget(&row)"), "卸下时停止观察");
        assert!(!body.contains("style:background-image"), "不再同步写行背景");
    }

    /// `overlay.bgPoolLeft`：`{n}` 剩余、`{seen}` 我方占用（缺省 0）；份数未知时空串。
    #[test]
    fn pool_left_formats_remaining_and_seen() {
        let tr = Tr::default();
        tr.set(crate::i18n::I18n::new(
            "zh-CN".to_owned(),
            [(
                "overlay.bgPoolLeft".to_owned(),
                "余 {n}（{seen}）".to_owned(),
            )]
            .into_iter()
            .collect(),
        ));
        let known = PoolMinion {
            name: String::new(),
            remaining: Some(12),
            seen: Some(3),
        };
        assert_eq!(pool_left(tr, &known), "余 12（3）");
        let unseen = PoolMinion {
            seen: None,
            ..known.clone()
        };
        assert_eq!(pool_left(tr, &unseen), "余 12（0）");
        let unknown = PoolMinion {
            remaining: None,
            ..known
        };
        assert_eq!(pool_left(tr, &unknown), "");
    }
}
