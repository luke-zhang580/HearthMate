//! 发现 / 三选助手区块（TS `overlayHud.ts` `discoverSection` 308–347）：卡组面板阶段区块（B 级），不折叠。
//!
//! 只读宿主：竞技场发现池命中（`DiscoverCardVM.inArenaPool`）与构筑云统计抽到胜率（`.wr` / `.wrN`，宿主
//! `attachDiscoverWr` 挂的；不回退 `metaStats`——样本库会把演示胜率画成真数）。胜率按 TS `Math.round` 取整后填文案。

use hm_contract::types::{DiscoverCardVM, DiscoverVM};
use leptos::prelude::*;

use super::{hud_row, row_class, rows_shape, swap_block, HudRowData};
use crate::i18n::Tr;
use crate::overlay::ctx::{use_overlay, PanelName};
use crate::pages::js_round;

/// 区块头（TS：有来源牌名写「发现 · 名字」，否则「发现」）。
pub(super) fn discover_head(tr: Tr, d: &DiscoverVM) -> String {
    match d.source_name.as_deref().filter(|s| !s.is_empty()) {
        Some(name) => tr.fmt("overlay.discoverFrom", &[("name", name)]),
        None => tr.get("overlay.discover"),
    }
}

/// 一行候选：右端「发现池」+「抽到 N%」；在发现池里的行挂 `.arena-offer-best`（只加在行上，`.cnt` 不加 best——TS
/// 这里是事后 `classList.add`，不走 `opts.best`）；有胜率时行说明带样本数。
pub(super) fn discover_row(tr: Tr, c: &DiscoverCardVM) -> HudRowData {
    let in_pool = c.in_arena_pool == Some(true);
    // TS `Math.round(wr)`：胜率 0–100，取整后按整数写（不走浮点格式化）
    let wr =
        c.wr.filter(|w| w.is_finite())
            .map(|w| (js_round(w) as i64).to_string());
    let wr_text = wr
        .as_deref()
        .map(|n| tr.fmt("overlay.discoverWr", &[("n", n)]));
    let half = c.assemble_half.and_then(|half| match half {
        1 => Some(tr.get("pop.assembleTop")),
        2 => Some(tr.get("pop.assembleBottom")),
        _ => None,
    });
    let mut bits = Vec::new();
    if let Some(half) = half {
        bits.push(half);
    }
    if c.assemble_selected == Some(true) {
        bits.push(tr.get("pop.assembleSelected"));
    }
    if c.assemble_hovered == Some(true) {
        bits.push(tr.get("pop.assembleHovered"));
    }
    if in_pool {
        bits.push(tr.get("overlay.discoverInPool"));
    }
    if let Some(wr) = &wr_text {
        bits.push(wr.clone());
    }
    bits.retain(|s| !s.is_empty());
    let right = bits.join(" ");
    let assemble = c.assemble.as_ref().map(|text| tr.assemble_text(text));
    let sample = wr.as_deref().map(|n| match c.wr_n.filter(|s| *s != 0) {
        Some(s) => {
            let s = s.to_string();
            tr.fmt("overlay.discoverWrSample", &[("n", n), ("s", s.as_str())])
        }
        None => wr_text.clone().unwrap_or_default(),
    });
    // 拼装文案与胜率样本都有时两句都留
    let tip = match (assemble, sample) {
        (Some(text), Some(sample)) => Some(format!("{text} · {sample}")),
        (text, sample) => text.or(sample),
    };
    let extra: &[&str] = if in_pool { &["arena-offer-best"] } else { &[] };
    HudRowData {
        entity_id: c.entity_id,
        cost: c.cost,
        name: c.name.clone(),
        right,
        card_id: c.card_id.clone(),
        class: row_class(false, extra),
        tip,
        ..HudRowData::default()
    }
}

#[derive(Clone, Debug, PartialEq)]
struct DiscoverModel {
    head: String,
    rows: Vec<HudRowData>,
}

fn discover_view(m: DiscoverModel) -> AnyView {
    let DiscoverModel { head, rows } = m;
    let rows = rows
        .into_iter()
        .map(|r| hud_row(r).into_any())
        .collect_view();
    view! {
        <div class="discover-block" data-card-side="me">
            <div class="sep discover-head">{head}</div>
            {rows}
        </div>
    }
    .into_any()
}

/// 发现区块（`.discover-block`；TS 只在卡组面板的阶段区块里出）。门：`settings.showDiscover` 且宿主有候选；门关着不留
/// 节点。`solo` 不参与分支。区块根上的 `order` 由调用方经属性展开给（TS `setOrder(disc, DECK_ORDER.stage)`）。
#[component]
pub(crate) fn DiscoverSection(solo: bool) -> impl IntoView {
    let _ = solo;
    let ctx = use_overlay();
    let tr = ctx.tr;
    let model = Memo::new(move |_| -> Option<DiscoverModel> {
        let on = ctx
            .frame
            .settings
            .with(|s| s.as_ref().is_some_and(|s| s.show_discover));
        if !on {
            return None;
        }
        ctx.frame.discover.with(|d| {
            d.as_ref()
                .filter(|d| !d.cards.is_empty())
                .map(|d| DiscoverModel {
                    head: discover_head(tr, d),
                    rows: d.cards.iter().map(|c| discover_row(tr, c)).collect(),
                })
        })
    });
    swap_block(
        model,
        |m: &DiscoverModel| rows_shape(false, m.rows.iter().map(|r| r.card_id.as_str())),
        discover_view,
        &[PanelName::Deck],
    )
}

#[cfg(test)]
mod tests {
    use super::super::test_util::zh;
    use super::*;

    fn card(id: &str) -> DiscoverCardVM {
        DiscoverCardVM {
            card_id: id.to_owned(),
            name: id.to_owned(),
            cost: 2,
            ..DiscoverCardVM::default()
        }
    }

    #[test]
    fn head_names_the_source_card() {
        let tr = zh();
        let named = |name: Option<&str>| DiscoverVM {
            source_name: name.map(str::to_owned),
            ..DiscoverVM::default()
        };
        assert_eq!(discover_head(tr, &named(None)), tr.get("overlay.discover"));
        assert_eq!(
            discover_head(tr, &named(Some(""))),
            tr.get("overlay.discover"),
            "空名按没有"
        );
        assert_eq!(
            discover_head(tr, &named(Some("探路者"))),
            tr.fmt("overlay.discoverFrom", &[("name", "探路者")])
        );
    }

    #[test]
    fn pool_and_wr_on_the_right_tip_carries_sample() {
        let tr = zh();
        let plain = discover_row(tr, &card("A"));
        assert_eq!(plain.right, "");
        assert_eq!(plain.class, "row");
        assert_eq!(plain.tip, None, "没有胜率不挂说明");
        assert!(!plain.cnt_best);

        let pooled = DiscoverCardVM {
            in_arena_pool: Some(true),
            wr: Some(54.5),
            wr_n: Some(1200),
            ..card("B")
        };
        let row = discover_row(tr, &pooled);
        // Math.round(54.5) === 55
        let wr = tr.fmt("overlay.discoverWr", &[("n", "55")]);
        assert_eq!(
            row.right,
            format!("{} {wr}", tr.get("overlay.discoverInPool"))
        );
        assert_eq!(row.class, "row arena-offer-best");
        assert!(!row.cnt_best, "发现池只标行，不给计数加 best");
        assert_eq!(
            row.tip,
            Some(tr.fmt("overlay.discoverWrSample", &[("n", "55"), ("s", "1200")]))
        );

        let no_sample = DiscoverCardVM {
            wr: Some(40.2),
            wr_n: Some(0),
            ..card("C")
        };
        let row = discover_row(tr, &no_sample);
        assert_eq!(row.tip, Some(tr.fmt("overlay.discoverWr", &[("n", "40")])));
        // 非有限值按没有胜率
        let nan = DiscoverCardVM {
            wr: Some(f64::NAN),
            ..card("D")
        };
        assert_eq!(discover_row(tr, &nan).right, "");
    }

    /// 拼装候选：拼装文案与胜率样本都有时以「 · 」连接，只有一样时只出那一样。
    #[test]
    fn assemble_text_keeps_the_winrate_sample() {
        let tr = zh();
        let text = hm_contract::types::AssembleComponentVM {
            en: ["Top".to_owned(), "Bottom".to_owned()],
            zh: ["上半。".to_owned(), "下半。".to_owned()],
        };
        let sample = tr.fmt("overlay.discoverWrSample", &[("n", "55"), ("s", "1200")]);
        let both = DiscoverCardVM {
            assemble: Some(text.clone()),
            wr: Some(54.5),
            wr_n: Some(1200),
            ..card("E")
        };
        assert_eq!(
            discover_row(tr, &both).tip,
            Some(format!("{} · {sample}", tr.assemble_text(&text)))
        );
        let assemble_only = DiscoverCardVM {
            assemble: Some(text.clone()),
            ..card("F")
        };
        assert_eq!(
            discover_row(tr, &assemble_only).tip,
            Some(tr.assemble_text(&text))
        );
        let wr_only = DiscoverCardVM {
            wr: Some(54.5),
            wr_n: Some(1200),
            ..card("G")
        };
        assert_eq!(discover_row(tr, &wr_only).tip, Some(sample));
    }
}
