//! 战棋随从池：`#bg-pool-host` 里的 `.bg-pool-block`——种族筛选 chips、置顶操作条、
//! 「已置顶」分组、按酒馆等级的手风琴（默认全收起，展开的等级才建行）。
//!
//! 池本体（等级档 / 随从 / 「余 n」的份数）原样读低频分片 `bgPool`；种族 chips（含置顶标记）、「已置顶」分组、哪些行挂
//! `.pinned`、图钉按下态读宿主派生 `bgPanel.pool`。种族筛选的生效值与「这只随从留不留」直接调契约里的两条纯规则
//! （`hm_contract::bg_panel::bg_pool_effective_race` / `bg_pool_race_matches`），不重写。折叠 / 手风琴 / 选中种族是渲染层的
//! [`BgView`]，面板生命期内跨局保留。
//!
//! 区块结构（档位与行集合）和行内数值（「余 n」、置顶标记）
//! 分开更新。卡图经 IntersectionObserver 懒加载（[`super::tiles`]）：视口外的行先挂 `data-tile-src`，
//! 背景留空，本窗口回填过的同一张直接写。

use hm_contract::bg::BG_POOL_MECHANICS;
use hm_contract::bg_panel::{
    bg_pool_effective_race, bg_pool_race_matches, BgPoolPanelVM, BgPoolPinnedVM, BgRaceChipVM,
};
use hm_contract::types::{BgPoolMinionVM, BgPoolVM};
use leptos::prelude::*;

use super::{opt, pins, pressed, tiles, toggle_head, ui, BgView};
use crate::i18n::Tr;
use crate::overlay::ctx::{use_overlay, OverlayCtx, PanelName};

/// 本帧同时有 `bgPool` 与宿主池派生数据时才建随从池区块，否则卸下。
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

/// 筛选跨局保留，但已选种族在当前池列表中失效时清空选择，随后再出现也不自动选回。
fn race_is_stale(selected: Option<&str>, races: &[BgRaceChipVM]) -> bool {
    selected.is_some_and(|r| !r.is_empty() && r != "ALL")
        && bg_pool_effective_race(selected, races).is_none()
}

#[derive(Default, PartialEq, Eq)]
struct PoolFilter {
    race: Option<String>,
    mechanic: Option<&'static str>,
    query: String,
}

impl PoolFilter {
    fn matches(&self, card: &BgPoolMinionVM) -> bool {
        bg_pool_race_matches(card, self.race.as_deref())
            && self
                .mechanic
                .is_none_or(|key| card.mechanics.iter().any(|tag| tag == key))
            && (self.query.is_empty()
                || card.name.to_lowercase().contains(&self.query)
                || card.card_id.to_ascii_lowercase().contains(&self.query))
    }
}

/// 筛选后仍有随从的等级档，返回池下标、等级与留下的只数；空档省略。
fn visible_tiers(pool: &BgPoolVM, filter: &PoolFilter) -> Vec<(usize, i64, usize)> {
    pool.tiers
        .iter()
        .enumerate()
        .filter_map(|(i, t)| {
            let n = t.minions.iter().filter(|m| filter.matches(m)).count();
            (n > 0).then_some((i, t.tier, n))
        })
        .collect()
}

/// 某一档筛选后的随从 cardId（池序）。
fn tier_card_ids(pool: Option<&BgPoolVM>, index: usize, filter: &PoolFilter) -> Vec<String> {
    pool.and_then(|p| p.tiers.get(index))
        .map(|t| {
            t.minions
                .iter()
                .filter(|m| filter.matches(m))
                .map(|m| m.card_id.clone())
                .collect()
        })
        .unwrap_or_default()
}

/// 种族 chip 的 class：`bg-pool-chip`，按选择与置顶状态追加 `active` / `pinned`。
const fn chip_class(active: bool, pinned: bool) -> &'static str {
    match (active, pinned) {
        (false, false) => "bg-pool-chip",
        (true, false) => "bg-pool-chip active",
        (false, true) => "bg-pool-chip pinned",
        (true, true) => "bg-pool-chip active pinned",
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
    // 「余 n」是我方占用口径的上界，标签上说清楚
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

/// 展开后的区块：种族 chips → 置顶操作条 → 「已置顶」分组 → 等级手风琴。
fn pool_body(ctx: OverlayCtx, st: BgView, races: Memo<Vec<BgRaceChipVM>>) -> impl IntoView {
    let tr = ctx.tr;
    let effective = Memo::new(move |_| {
        races.with(|r| {
            st.race
                .with(|sel| bg_pool_effective_race(sel.as_deref(), r).map(str::to_owned))
        })
    });
    let mechanics = Memo::new(move |_| {
        ctx.frame.bg_pool.with(|p| {
            let available: std::collections::HashSet<_> = p
                .iter()
                .flat_map(|pool| &pool.tiers)
                .flat_map(|tier| &tier.minions)
                .flat_map(|card| card.mechanics.iter().map(String::as_str))
                .collect();
            BG_POOL_MECHANICS
                .iter()
                .copied()
                .filter(|(key, _)| available.contains(key))
                .collect::<Vec<_>>()
        })
    });
    Effect::new(move |_| {
        if st.pool_mechanic.get().is_some_and(|key| {
            mechanics.with(|options| !options.iter().any(|(tag, _)| *tag == key))
        }) {
            st.pool_mechanic.set(None);
        }
    });
    let filter = Memo::new(move |_| PoolFilter {
        race: effective.get(),
        mechanic: st.pool_mechanic.get(),
        query: st.pool_query.with(|query| query.trim().to_lowercase()),
    });
    let pinned = pool_memo(ctx, |p| p.pinned.clone());
    let tiers = Memo::new(move |_| {
        filter.with(|filter| {
            ctx.frame.bg_pool.with(|p| {
                p.as_ref()
                    .map(|p| visible_tiers(p, filter))
                    .unwrap_or_default()
            })
        })
    });
    Effect::new(move |_| {
        if filter.with(|f| f.mechanic.is_some() || !f.query.is_empty()) {
            st.open_tiers
                .set(tiers.with(|tiers| tiers.iter().map(|(_, tier, _)| *tier).collect()));
        }
    });
    view! {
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
        {mechanic_picker(tr, st, mechanics)}
        {if ctx.solo == Some(PanelName::Bg) {
            Some(view! {
                <input
                    class="bg-pool-search"
                    type="search"
                    placeholder=tr.t("bg.pool.search")
                    aria-label=tr.t("bg.pool.search")
                    prop:value=move || st.pool_query.get()
                    on:input=move |event| st.pool_query.set(event_target_value(&event))
                />
            })
        } else {
            None
        }}
        {pins::pin_bar(ctx, races, effective, st.pool_mechanic)}
        {move || {
            let list = pinned.get();
            (!list.is_empty()).then(|| pinned_group(tr, list))
        }}
        {move || {
            tiers
                .get()
                .into_iter()
                .map(|(index, tier, n)| tier_group(ctx, st, filter, index, tier, n))
                .collect_view()
        }}
        {move || tiers.with(Vec::is_empty).then(|| view! {
            <div class="bg-pool-empty" role="status">{tr.t("bg.pool.noMatches")}</div>
        })}
    }
}

#[inline(never)]
fn mechanic_picker(
    tr: Tr,
    st: BgView,
    options: Memo<Vec<(&'static str, &'static str)>>,
) -> AnyView {
    let expanded = RwSignal::new(false);
    let selected_label = move || {
        let label = st.pool_mechanic.get().and_then(|selected| {
            options.with(|options| {
                options
                    .iter()
                    .find(|(key, _)| *key == selected)
                    .map(|(_, label)| *label)
            })
        });
        tr.get(label.unwrap_or("bg.pool.mechanics"))
    };
    (move || {
        (!options.with(Vec::is_empty)).then(|| {
            view! {
                <button
                    type="button"
                    class=move || chip_class(st.pool_mechanic.with(Option::is_some), false)
                    aria-expanded=move || pressed(expanded.get())
                    on:click=move |_| expanded.update(|open| *open = !*open)
                >
                    {selected_label}
                </button>
                {move || expanded.get().then(|| {
                    let chips = std::iter::once((None, "race.ALL"))
                        .chain(options.get().into_iter().map(|(key, label)| (Some(key), label)))
                        .map(|(key, label)| view! {
                            <button
                                type="button"
                                class=move || chip_class(st.pool_mechanic.get() == key, false)
                                aria-pressed=move || pressed(st.pool_mechanic.get() == key)
                                on:click=move |_| {
                                    st.pool_mechanic.set(key);
                                    expanded.set(false);
                                }
                            >
                                {tr.t(label)}
                            </button>
                        })
                        .collect_view();
                    view! { <div class="bg-pool-chips">{chips}</div> }
                })}
            }
        })
    })
    .into_any()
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

/// 「已置顶」分组单列在等级列表之前，不受种族筛选与等级折叠影响；按宿主给定的置顶顺序显示。
#[inline(never)]
fn pinned_group(tr: Tr, list: Vec<BgPoolPinnedVM>) -> AnyView {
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
    .into_any()
}

/// 一个等级档：头（「N 本 ×只数」，点一下展开 / 收起）+ 展开时的随从行。
fn tier_group(
    ctx: OverlayCtx,
    st: BgView,
    filter: Memo<PoolFilter>,
    index: usize,
    tier: i64,
    n: usize,
) -> AnyView {
    let tr = ctx.tr;
    let open = Memo::new(move |_| st.open_tiers.with(|t| t.contains(&tier)));
    let ids = Memo::new(move |_| {
        filter.with(|filter| {
            ctx.frame
                .bg_pool
                .with(|p| tier_card_ids(p.as_ref(), index, filter))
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
        <div class="bg-pool-tier-controls">
            {toggle_head(
                "sep bg-pool-tier tier-head",
                Signal::derive(move || !open.get()),
                toggle,
                label,
            )}
            {pins::shop_pin_button(ctx, hm_contract::bg_panel::BgPinKind::Tier,
                tier.to_string(), "bg.tier", true)}
        </div>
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

/// 份数格（`overlay.bgPoolLeft`）：`{k}` 该等级每张的总份数、`{seen}` 我方占用（缺省 0）、`{n}` = k − seen；
/// 份数未知时空串。宿主的 `remaining` 是 k − seen 夹到 ≥ 0，我方占用不会超过总份数，所以 k 按两者相加还原。
fn pool_left(tr: Tr, m: &PoolMinion) -> String {
    m.remaining
        .map(|n| {
            let seen = m.seen.unwrap_or(0);
            tr.fmt(
                "overlay.bgPoolLeft",
                &[
                    ("k", (n + seen).to_string().as_str()),
                    ("n", n.to_string().as_str()),
                    ("seen", seen.to_string().as_str()),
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

/// 随从池一行：悬浮层卡牌行（宝石写酒馆等级——战棋随从 cost 多为 0，卡图背景懒加载）+ 行尾图钉按钮。
///
/// DOM 与 `OverlayCardRow`（`overlay_row_style()`，`.row`）这一档完全相同——`[.shade][.gem][.name > span][.cnt]`，没有品质 /
/// 稀有度 / 标记 / pct 槽，末尾另加 `button.bg-pin`；行类、卡名、「余 n」和图钉文案随信号原位更新，
/// 共用骨架 `card_row::row_shell` 是按值建的，所以这一种行照它的 DOM 另写一份。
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
        // 挂载后交给卡图懒加载器，卸载时停止观察。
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
            mechanics: Vec::new(),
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
        }
    }

    fn chip(race: &str) -> BgRaceChipVM {
        BgRaceChipVM {
            race: race.to_owned(),
            text: UiText::raw(race),
            pinned: false,
        }
    }

    /// 已选种族不在当前宿主种族列表时判为失效，供筛选状态回落全部；仍在时保持，`ALL` / 空值不算失效。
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
        let all = PoolFilter::default();
        let for_race = |race: &str| PoolFilter {
            race: Some(race.to_owned()),
            ..PoolFilter::default()
        };
        assert_eq!(visible_tiers(&p, &all), vec![(0, 1, 2), (1, 3, 1)]);
        assert_eq!(visible_tiers(&p, &for_race("BEAST")), vec![(1, 3, 1)]);
        assert_eq!(
            visible_tiers(&p, &for_race("MECH")),
            Vec::<(usize, i64, usize)>::new(),
            "按原名比对，不做部落归一"
        );
        assert_eq!(tier_card_ids(Some(&p), 0, &all), ["BG_MURLOC", "BG_MECH"]);
        assert_eq!(
            tier_card_ids(Some(&p), 0, &for_race("MURLOC")),
            ["BG_MURLOC"]
        );
        assert!(tier_card_ids(Some(&p), 9, &all).is_empty());
        assert!(tier_card_ids(None, 0, &all).is_empty());
    }

    /// 置顶行挂 `.pinned`，图钉按下态只看随从本身；余量已知时才显示「余 n」。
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

    /// `overlay.bgPoolLeft`：`{k}` 总份数、`{seen}` 我方占用（缺省 0）、`{n}` 剩余；份数未知时空串。
    #[test]
    fn pool_left_formats_copies_seen_and_remaining() {
        let with =
            |template: &str| crate::test_support::tr_with(&[("overlay.bgPoolLeft", template)]);
        let known = PoolMinion {
            name: String::new(),
            remaining: Some(12),
            seen: Some(3),
        };
        let tr = with("共 {k} · 我方 {seen}");
        assert_eq!(pool_left(tr, &known), "共 15 · 我方 3");
        let unseen = PoolMinion {
            seen: None,
            ..known.clone()
        };
        assert_eq!(pool_left(tr, &unseen), "共 12 · 我方 0");
        assert_eq!(pool_left(with("余 {n}（{seen}）"), &known), "余 12（3）");
        let unknown = PoolMinion {
            remaining: None,
            ..known
        };
        assert_eq!(pool_left(tr, &unknown), "");
    }
}
