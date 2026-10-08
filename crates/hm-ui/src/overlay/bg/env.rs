//! 战棋主区的环境区与生命曲线（TS `overlayBg/main.ts` 的 `renderBgEnvRow` / `fillBgHpCurve` / `patchBgMainValues`）。
//!
//! 环境区出不出、部落条用哪个口径、商店哪几张补三连 / 命中置顶、对手 MMR 一行都是宿主结论（`BgPanelVM.env`）；
//! 异常 / 我方饰品 / 差一张三连三行原样画 `bg.anomaly` / `bg.myTrinkets` / `bg.triplesNear`。每一行各自一个 `Memo`：
//! 商店刷新只重建商店那一行。生命曲线行的节点常驻，数据变了只改两条折线的 `points`、图例文本与键值提示
//! （TS 的 `patchBgMainValues` 原位 patch），对手线出现 / 消失才重建这一行。

use hm_contract::bg_panel::{BgEnvVM, BgHpCurveVM, BgShopChipVM, BgTribesVM};
use hm_contract::types::BgCardRefVM;
use leptos::prelude::*;

use super::{bg_memo, follow_tip, kv_tip, opt, panel_memo, ui, Tip};
use crate::overlay::ctx::{use_overlay, OverlayCtx};

/// 环境区里一行的数据（`BgPanelVM.env` 的一部分；没有环境区时取缺省）。
fn env_memo<T>(ctx: OverlayCtx, f: impl Fn(&BgEnvVM) -> T + Send + Sync + 'static) -> Memo<T>
where
    T: Default + PartialEq + Send + Sync + 'static,
{
    panel_memo(ctx, move |p| p.env.as_ref().map(&f).unwrap_or_default())
}

/// `.bg-env`：宿主判定环境区该出（异常 / 饰品 / 部落 / 三连 / 血线 / 商店 / MMR 任一有数据）时才建。
#[component]
pub(super) fn EnvRow() -> impl IntoView {
    let ctx = use_overlay();
    let present = panel_memo(ctx, |p| p.env.is_some());
    move || present.get().then(|| env_block(ctx))
}

/// 环境区各行，顺序同 TS：异常 → 我方饰品 → 部落 → 差一张三连 → 商店 → 对手 MMR。
fn env_block(ctx: OverlayCtx) -> impl IntoView {
    let tr = ctx.tr;
    let anomaly = bg_memo(ctx, |bg| bg.anomaly.clone());
    let trinkets = bg_memo(ctx, |bg| bg.my_trinkets.clone().unwrap_or_default());
    let triples = bg_memo(ctx, |bg| bg.triples_near.clone().unwrap_or_default());
    let tribes = env_memo(ctx, |e| e.tribes.clone());
    let shop = env_memo(ctx, |e| e.shop.clone());
    let mmr = env_memo(ctx, |e| e.opp_mmr.clone());
    view! {
        <div class="bg-env">
            {move || {
                anomaly
                    .get()
                    .map(|a| {
                        view! {
                            <div class="bg-chip bg-env-anomaly" data-card-id=a.card_id>
                                <span class="bg-env-label">{tr.get("bg.anomaly")}</span>
                                <span class="name">{a.name}</span>
                            </div>
                        }
                    })
            }}
            {move || {
                let list = trinkets.get();
                (!list.is_empty())
                    .then(|| {
                        view! {
                            <div class="bg-chip bg-env-trinkets">
                                <span class="bg-env-label">{tr.get("bg.trinkets")}</span>
                                {ref_chips(list)}
                            </div>
                        }
                    })
            }}
            {move || tribes.get().map(|t| tribes_row(ctx, &t))}
            {move || {
                let list = triples.get();
                (!list.is_empty())
                    .then(|| {
                        let hint = opt(tr.get("bg.tripleNearHint"));
                        view! {
                            <div class="bg-chip bg-env-triples" data-tip=hint.clone() title=hint.clone()>
                                <span class="bg-env-label" data-tip=hint.clone() title=hint.clone()>
                                    {tr.get("bg.tripleNear")}
                                </span>
                                {ref_chips(list)}
                            </div>
                        }
                    })
            }}
            {move || {
                let list = shop.get();
                (!list.is_empty()).then(|| shop_row(ctx, list))
            }}
            {move || {
                mmr.get()
                    .map(|m| {
                        // B9 / IR-F-10：纯文本行（可折行），只按昵称匹配上的分数宿主已套「疑似」
                        view! { <div class="bg-chip bg-env-races bg-env-text">{ui(ctx, &m)}</div> }
                    })
            }}
        </div>
    }
}

/// 饰品 / 三连一类的名字 chip（悬停出大图：`data-card-id`；`setTip(chip, 名字)`）。
fn ref_chips(list: Vec<BgCardRefVM>) -> impl IntoView {
    list.into_iter()
        .map(|c| {
            let tip = opt(c.name.clone());
            view! {
                <span class="bg-env-trinket" data-card-id=c.card_id data-tip=tip.clone() title=tip>
                    {c.name}
                </span>
            }
            .into_any()
        })
        .collect_view()
}

/// 部落条（宿主 `tribesForDisplay` 口径）：推导口径挂 `.approx`，标签与整行都挂说明。
fn tribes_row(ctx: OverlayCtx, t: &BgTribesVM) -> impl IntoView {
    let tip = t.tip.as_ref().and_then(|x| opt(ui(ctx, x)));
    let class = if t.approx {
        "bg-chip bg-env-races bg-env-tribes approx"
    } else {
        "bg-chip bg-env-races bg-env-tribes"
    };
    let chips = t
        .races
        .iter()
        .map(|c| view! { <span class="bg-env-race-chip">{ui(ctx, &c.text)}</span> }.into_any())
        .collect_view();
    view! {
        <div class=class data-tip=tip.clone() title=tip.clone()>
            <span class="bg-env-label" data-tip=tip.clone() title=tip.clone()>
                {ui(ctx, &t.label)}
            </span>
            {chips}
        </div>
    }
}

/// 商店 chip 的 class（TS：`bg-env-trinket` + 补三连 `want` + 命中置顶 `pinned`）。
const fn shop_chip_class(want: bool, pinned: bool) -> &'static str {
    match (want, pinned) {
        (false, false) => "bg-env-trinket",
        (true, false) => "bg-env-trinket want",
        (false, true) => "bg-env-trinket pinned",
        (true, true) => "bg-env-trinket want pinned",
    }
}

/// 商店一行（与 `bg.shop` 逐下标对齐的宿主 chip）。
fn shop_row(ctx: OverlayCtx, list: Vec<BgShopChipVM>) -> impl IntoView {
    let chips = list
        .into_iter()
        .map(|c| {
            let tip = c.tip.as_ref().and_then(|t| opt(ui(ctx, t)));
            view! {
                <span
                    class=shop_chip_class(c.want, c.pin.is_some())
                    data-card-id=c.card_id
                    data-tip=tip.clone()
                    title=tip
                >
                    {c.name}
                </span>
            }
            .into_any()
        })
        .collect_view();
    view! {
        <div class="bg-chip bg-env-triples">
            <span class="bg-env-label">{ctx.tr.get("bg.shop")}</span>
            {chips}
        </div>
    }
}

/* ───────────────────────── 生命曲线 ───────────────────────── */

/// 生命曲线行 `.bg-hp-curve`（D2-30 #4：我方 / 对手两条折线 + 两色图例 + 最近 8 回合键值表）。紧跟在 `.bg-env` 之后。
///
/// 行的结构只看「有没有曲线、有没有对手线」：数值变化原位改 `points` / 图例文本 / 提示属性，不重建行
/// （bgOverlayDom「血线只变数字时原位 patch，不重建英雄行」在这里更进一步：血线这一行本身也不换节点）。
#[component]
pub(super) fn HpCurveRow() -> impl IntoView {
    let ctx = use_overlay();
    let curve = panel_memo(ctx, |p| p.hp_curve.clone());
    let shape = Memo::new(move |_| curve.with(|c| c.as_ref().map(|c| c.opp_points.is_some())));
    let tip = Memo::new(move |_| {
        curve.with(|c| c.as_ref().map(|c| kv_tip(ctx, &c.tip)).unwrap_or_default())
    });
    move || {
        shape
            .get()
            .map(|has_opp| hp_curve_row(ctx, curve, tip, has_opp))
    }
}

fn hp_curve_row(
    ctx: OverlayCtx,
    curve: Memo<Option<BgHpCurveVM>>,
    tip: Memo<Tip>,
    has_opp: bool,
) -> impl IntoView {
    let mine_points = move || {
        curve.with(|c| {
            c.as_ref()
                .map(|c| c.mine_points.clone())
                .unwrap_or_default()
        })
    };
    let opp_points = move || {
        curve.with(|c| {
            c.as_ref()
                .and_then(|c| c.opp_points.clone())
                .unwrap_or_default()
        })
    };
    let mine_legend = move || {
        curve.with(|c| {
            c.as_ref()
                .map(|c| ui(ctx, &c.mine_legend))
                .unwrap_or_default()
        })
    };
    let opp_legend = move || {
        curve.with(|c| {
            c.as_ref()
                .and_then(|c| c.opp_legend.as_ref())
                .map(|t| ui(ctx, t))
                .unwrap_or_default()
        })
    };
    // 对手线先画、我方线后画：交叉处我方在上（同 TS）
    let opp_line = has_opp.then(|| view! { <polyline class="opp" points=opp_points></polyline> });
    let opp_key = has_opp.then(|| {
        view! {
            <span class="bg-hp-key k-opp">
                <i aria-hidden="true"></i>
                <span>{opp_legend}</span>
            </span>
        }
    });
    // 悬停中每回合都会变（C-46）：知会 tip 委托，已显示的 tip 跟着换、新 title 不叠系统气泡
    let curve_ref = NodeRef::<leptos::html::Div>::new();
    follow_tip(
        move || curve_ref.try_get_untracked().flatten().map(Into::into),
        move || tip.with(|t| t.title.clone()),
    );
    view! {
        <div
            class="bg-hp-curve"
            data-tip-kv=move || tip.with(|t| t.kv.clone())
            data-tip-title=move || tip.with(|t| t.kv_title.clone())
            title=move || tip.with(|t| t.title.clone())
            node_ref=curve_ref
        >
            <svg class="bg-hp-plot" viewBox="0 0 100 28" preserveAspectRatio="none" aria-hidden="true">
                {opp_line}
                <polyline class="me" points=mine_points></polyline>
            </svg>
            <div class="bg-hp-legend">
                <span class="bg-hp-key k-me">
                    <i aria-hidden="true"></i>
                    <span>{mine_legend}</span>
                </span>
                {opp_key}
            </div>
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shop_chip_classes_follow_ts_order() {
        assert_eq!(shop_chip_class(false, false), "bg-env-trinket");
        assert_eq!(shop_chip_class(true, false), "bg-env-trinket want");
        assert_eq!(shop_chip_class(false, true), "bg-env-trinket pinned");
        assert_eq!(shop_chip_class(true, true), "bg-env-trinket want pinned");
    }
}
