//! 对手面板头部（TS `opp.ts` `renderOppPanel` 的头部段 + `ui.ts` `renderSubChips`；骨架 `overlay.html` 2275–2340）。
//!
//! - 标题行：职业点（`data-klass` + 职业名提示）、标题「对手」、锁 / 解锁角标（点击由 w4-tools 的全局委托处理）、
//!   血量胶囊宿主 `#opp-hp`（内容是 w4-opp-b 的 `HeroHpPills`）；
//! - 副标题行：`#opp-sub` 的 chip（宿主 `OppPanelVM.chips`，按 DOM 顺序）与完整提示（`OppPanelVM.subTip`）、工具条
//!   （w4-tools 的 `PanelTools`）。
//!
//! 胶囊放不下时按 `prio` 从小到大摘（疑似套路 1 → 历史交手 2 → 昵称 3 → 职业 4），量宽与删减在
//! [`super::super::sub_chips`]。

use hm_contract::opp_panel::{OppSubChipKind, OppSubChipVM};
use leptos::prelude::*;

use super::super::ctx::{use_overlay, PanelName};
use super::super::hud::{HeroHpPills, Side};
use super::super::sub_chips::{SubChip, SubChipRow};
use super::super::tools::PanelTools;
use super::ui;
use crate::i18n::Tr;

/// 头部两行（整块 `.panel-header`）。`live` = 面板在屏上且有数据；`klass` = `opp.klass ?? ''`（无数据时 `None`）。
#[component]
pub(super) fn OppHeader(live: Memo<bool>, klass: Memo<Option<String>>) -> impl IntoView {
    let ctx = use_overlay();
    let tr = ctx.tr;

    let title = move || {
        if live.get() {
            tr.get("overlay.opponent")
        } else {
            String::new()
        }
    };
    // 职业点的提示：职业名（与职业 chip 同一份宿主文案，TS `setTip(dot, tEnum('class', klass))`）；没有职业时摘掉
    let dot_tip = Memo::new(move |_| {
        if !live.get() {
            return None;
        }
        ctx.frame
            .opp_panel
            .with(|p| {
                p.as_ref()?
                    .chips
                    .iter()
                    .find(|c| c.kind == OppSubChipKind::Klass)
                    .map(|c| ui(tr, &c.text))
            })
            .filter(|t| !t.is_empty())
    });
    let dot_klass = move || klass.get();
    let dot_tip_attr = move || dot_tip.get();
    // 副标题完整提示（职业 · 昵称 · 疑似套路 · 历史战绩，存疑说明、云端环境胜率与切片各占一行）
    let sub_tip = Memo::new(move |_| {
        if !live.get() {
            return None;
        }
        ctx.frame
            .opp_panel
            .with(|p| p.as_ref()?.sub_tip.as_ref().map(|t| ui(tr, t)))
            .filter(|t| !t.is_empty())
    });

    let chips = Memo::new(move |_| {
        if !live.get() {
            return Vec::new();
        }
        ctx.frame.opp_panel.with(|p| {
            p.as_ref()
                .map(|p| chip_models(tr, &p.chips))
                .unwrap_or_default()
        })
    });
    // 面板在屏上（热键收起不算）：不在屏上时副标题不量，显出后按新宽重算
    let visible = Memo::new(move |_| live.get() && !ctx.ui.panel_hidden_by_hotkey(PanelName::Opp));

    let lock_tip = tr.t("overlay.lockBadge.tip");
    let lock_aria = tr.t("overlay.lockBadge.aria");
    let unlock_tip = tr.t("overlay.unlockedTip");
    view! {
        <div class="panel-header">
            <div class="panel-title-row">
                <span
                    class="klass-dot opp"
                    aria-hidden="true"
                    data-klass=dot_klass
                    data-tip=dot_tip_attr
                    title=dot_tip_attr
                ></span>
                <span class="panel-title" id="opp-title">
                    {title}
                </span>
                <button
                    type="button"
                    class="lock-badge"
                    data-bound="1"
                    data-i18n-tip="overlay.lockBadge.tip"
                    data-i18n-aria="overlay.lockBadge.aria"
                    data-tip=lock_tip
                    aria-label=lock_aria
                >
                    <svg class="ic xs" aria-hidden="true">
                        <use href="#i-lock"></use>
                    </svg>
                </button>
                <span class="unlock-badge" data-i18n-tip="overlay.unlockedTip" aria-hidden="true" data-tip=unlock_tip>
                    <svg class="ic xs" aria-hidden="true">
                        <use href="#i-unlock"></use>
                    </svg>
                </span>
                <span class="hud-pills panel-hp" id="opp-hp">
                    <HeroHpPills side=Side::Opp />
                </span>
            </div>
            <div class="panel-sub-row">
                <SubChipRow id="opp-sub" panel=PanelName::Opp chips=chips live=visible tip=sub_tip />
                <PanelTools panel=PanelName::Opp />
            </div>
        </div>
    }
}

/// 宿主 chip → 胶囊：种类定图标（历史交手前置 `i-sword`），文字取词插值；空文字的不出（TS `if (!c.text) continue`）。
pub(super) fn chip_models(tr: Tr, chips: &[OppSubChipVM]) -> Vec<SubChip> {
    chips
        .iter()
        .map(|c| SubChip {
            class: "sub-chip",
            prio: c.prio,
            text: ui(tr, &c.text),
            icon: (c.kind == OppSubChipKind::History).then_some("i-sword"),
            tip: None,
        })
        .filter(|c| !c.text.is_empty())
        .collect()
}

#[cfg(test)]
mod tests {
    use hm_contract::types::UiText;

    use super::super::test_util::tr_with;
    use super::*;

    fn chip(kind: OppSubChipKind, text: UiText, prio: i64) -> OppSubChipVM {
        OppSubChipVM { kind, text, prio }
    }

    /// TS `renderSubChips`：历史交手带 `i-sword`，职业 / 昵称 / 原型是素 chip（原型只给确定结论）；空文字的不出。
    #[test]
    fn chip_models_follow_kind() {
        let tr = crate::test_support::tr_locale("zh-CN");
        let chips = [
            chip(
                OppSubChipKind::Klass,
                UiText::key("class.MAGE").or_missing(UiText::raw("MAGE")),
                4,
            ),
            chip(OppSubChipKind::Name, UiText::raw("对面的人"), 3),
            chip(
                OppSubChipKind::Archetype,
                UiText::raw("原型：奥秘法（7）"),
                1,
            ),
            chip(
                OppSubChipKind::History,
                UiText::with_vars(
                    "overlay.rematchShort",
                    [("w", UiText::raw("3")), ("l", UiText::raw("2"))],
                ),
                2,
            ),
            chip(OppSubChipKind::Name, UiText::raw(""), 3),
        ];
        let models = chip_models(tr, &chips);
        let texts: Vec<&str> = models.iter().map(|m| m.text.as_str()).collect();
        assert_eq!(texts, ["法师", "对面的人", "原型：奥秘法（7）", "3胜2负"]);
        let icons: Vec<Option<&str>> = models.iter().map(|m| m.icon).collect();
        assert_eq!(icons, [None, None, None, Some("i-sword")]);
        let prios: Vec<i64> = models.iter().map(|m| m.prio).collect();
        assert_eq!(prios, [4, 3, 1, 2]);
        // 缺译回退原文（宿主 `or_missing`）
        let bare = chip_models(tr_with(&[]), &chips[..1]);
        assert_eq!(bare[0].text, "MAGE");
    }
}
