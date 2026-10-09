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
use crate::overlay::ctx::{memo_step, use_overlay, OverlayCtx};
use crate::overlay::frame::OvlBg;

/// 原样战棋数据 `bg` 的一个字段（r15-ovl-perf-s4）：借用上比较（[`memo_step`]），没变不克隆、不通知；没有 `bg` 或该字段
/// 缺省时 `None`。改前 `bg_memo` 在 `bg` 每次变（回放里几乎每帧）时都把异常 / 我方饰品 / 差一张三连整份克隆一次再比较。
fn bg_field<T>(ctx: OverlayCtx, pick: fn(&OvlBg) -> Option<&T>) -> Memo<Option<T>>
where
    T: Clone + PartialEq + Send + Sync + 'static,
{
    Memo::new_owning(move |prev| {
        ctx.frame
            .bg
            .with(|b| memo_step(prev, b.as_ref().and_then(pick)))
    })
}

/// 环境区（`BgPanelVM.env`）的一个字段，同 [`bg_field`]：改前 `env_memo` 每次 `bgPanel` 变都克隆部落 / 商店 / MMR 再比较。
fn env_field<T>(ctx: OverlayCtx, pick: fn(&BgEnvVM) -> Option<&T>) -> Memo<Option<T>>
where
    T: Clone + PartialEq + Send + Sync + 'static,
{
    Memo::new_owning(move |prev| {
        ctx.frame.bg_panel.with(|p| {
            let env = p.as_ref().and_then(|p| p.env.as_ref());
            memo_step(prev, env.and_then(pick))
        })
    })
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
    // 各行字段借用上比较（r15-ovl-perf-s4）；饰品 / 三连两行的外壳（标签、说明）只随「有没有」翻转重建，名单变了只重建 chip
    let anomaly = bg_field(ctx, |bg| bg.anomaly.as_ref());
    let trinkets = bg_field(ctx, |bg| bg.my_trinkets.as_ref());
    let trinkets_on = bg_memo(ctx, |bg| {
        bg.my_trinkets.as_ref().is_some_and(|l| !l.is_empty())
    });
    let triples = bg_field(ctx, |bg| bg.triples_near.as_ref());
    let triples_on = bg_memo(ctx, |bg| {
        bg.triples_near.as_ref().is_some_and(|l| !l.is_empty())
    });
    let tribes = env_field(ctx, |e| e.tribes.as_ref());
    let shop = env_field(ctx, |e| Some(&e.shop));
    let mmr = env_field(ctx, |e| e.opp_mmr.as_ref());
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
                trinkets_on
                    .get()
                    .then(|| {
                        view! {
                            <div class="bg-chip bg-env-trinkets">
                                <span class="bg-env-label">{tr.get("bg.trinkets")}</span>
                                {move || ref_chips(trinkets.get().unwrap_or_default())}
                            </div>
                        }
                    })
            }}
            {move || tribes.get().map(|t| tribes_row(ctx, &t))}
            {move || {
                triples_on
                    .get()
                    .then(|| {
                        let hint = opt(tr.get("bg.tripleNearHint"));
                        view! {
                            <div class="bg-chip bg-env-triples" data-tip=hint.clone() title=hint.clone()>
                                <span class="bg-env-label" data-tip=hint.clone() title=hint.clone()>
                                    {tr.get("bg.tripleNear")}
                                </span>
                                {move || ref_chips(triples.get().unwrap_or_default())}
                            </div>
                        }
                    })
            }}
            {move || {
                let list = shop.get().unwrap_or_default();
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

    /// 源码锁（r15-ovl-perf-s4）：环境区各行字段借用上比较（`bg_field` / `env_field` 走 `memo_step`），不再每帧克隆再比较；
    /// 饰品 / 三连行的外壳只随「有没有」重建。
    #[test]
    fn env_rows_compare_before_clone() {
        let src = include_str!("env.rs");
        let body = src
            .split("fn env_block(")
            .nth(1)
            .and_then(|b| b.split("\n}\n").next())
            .unwrap_or_default();
        assert!(!body.contains(".clone())"), "字段记忆不在比较前克隆");
        assert_eq!(body.matches("bg_field(ctx,").count(), 3);
        assert_eq!(body.matches("env_field(ctx,").count(), 3);
        assert!(body.contains("trinkets_on") && body.contains("triples_on"));
        for f in ["fn bg_field<", "fn env_field<"] {
            let helper = src
                .split(f)
                .nth(1)
                .and_then(|b| b.split("\n}\n").next())
                .unwrap_or_default();
            assert!(helper.contains("memo_step(prev,"), "{f}");
        }
    }
}
