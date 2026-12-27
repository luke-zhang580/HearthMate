//! 场上持续物区块：武器 / 任务进度 / 地标的紧凑小区块。
//!
//! 只读宿主：武器行右端的「攻/剩余耐久」或「耐久 N」是 `EffectVM.atkDurability`（`UiText`），任务达成是
//! `EffectVM.done`（进度 ≥ 目标且目标 > 0）；任务进度与地标次数 / 冷却只是把 VM 里的整数填进文案。

use hm_contract::overlay::OverlayFoldKey;
use hm_contract::types::{EffectKind, EffectVM};
use leptos::prelude::*;

use super::{fold_block, hud_row, row_class, rows_shape, swap_block, HudRowData, RowMarks, Side};
use crate::i18n::Tr;
use crate::overlay::ctx::{times, use_overlay, FoldHead};
use crate::ui_text;

fn fold_key(side: Side) -> &'static str {
    match side {
        Side::Mine => OverlayFoldKey::FxMine.as_str(),
        Side::Opp => OverlayFoldKey::FxOpp.as_str(),
    }
}

/// 一行持续物：任务达成时右端计数走 `.cnt.best` 的 ok 色并补一枚 `i-ok-f`
/// （形状通道，不只靠颜色），行挂 `data-quest-done="1"`。
pub(super) fn effect_row(tr: Tr, lang: &str, e: &EffectVM) -> HudRowData {
    let mut right = match e.kind {
        EffectKind::Permanent | EffectKind::Conditional | EffectKind::Temporary => {
            let key = match e.kind {
                EffectKind::Permanent => "overlay.permanentEffect",
                EffectKind::Conditional => "overlay.remainingEffect",
                _ => "overlay.temporaryEffect",
            };
            let label = tr.get(key);
            e.stacks.map_or(label.clone(), |n| format!("{label} ×{n}"))
        }
        EffectKind::Objective => match (e.progress, e.total.filter(|n| *n > 0)) {
            (Some(progress), Some(total)) => {
                let x = progress.to_string();
                let y = total.to_string();
                format!(
                    "{} {}",
                    tr.get("overlay.ongoingSpell"),
                    tr.fmt(
                        "overlay.questProgress",
                        &[("x", x.as_str()), ("y", y.as_str())],
                    )
                )
            }
            _ => tr.get("overlay.ongoingSpell"),
        },
        // 目标（缺或为 0）与进度都读到才写；缺标签当 0 只由宿主判定
        EffectKind::Quest => match (e.progress, e.total.filter(|n| *n > 0)) {
            (Some(progress), Some(total)) => {
                let x = progress.to_string();
                let y = total.to_string();
                tr.fmt(
                    "overlay.questProgress",
                    &[("x", x.as_str()), ("y", y.as_str())],
                )
            }
            _ => String::new(),
        },
        EffectKind::Weapon => e
            .atk_durability
            .as_ref()
            .map(|t| ui_text::render(tr, t, lang))
            .unwrap_or_default(),
        EffectKind::Location => {
            let uses = e.uses.map(|n| {
                let n = n.to_string();
                tr.fmt("overlay.locationUses", &[("n", n.as_str())])
            });
            let cooldown = e.cooldown.filter(|&n| n > 0).map(|n| {
                let n = n.to_string();
                tr.fmt("overlay.locationCooldown", &[("n", n.as_str())])
            });
            [uses, cooldown]
                .into_iter()
                .flatten()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(" ")
        }
    };
    let done = e.kind == EffectKind::Quest && e.done == Some(true);
    let danger = e.danger == Some(true);
    let mut labels = tr.keyword_labels(e.keywords.as_deref().unwrap_or_default());
    if !labels.is_empty() {
        let compact = ui_text::compact_labels(&labels, 2, " · ");
        if !right.is_empty() {
            right.push(' ');
        }
        right.push_str(&compact);
    }
    if let Some(text) = &e.assemble {
        labels.push(tr.assemble_text(text));
    }
    let tip = (!labels.is_empty()).then(|| labels.join(" · "));
    HudRowData {
        entity_id: e.entity_id,
        card_zone: matches!(e.kind, EffectKind::Weapon | EffectKind::Location).then_some("board"),
        cost: e.cost,
        name: e.name.clone(),
        right,
        tip,
        card_id: e.card_id.clone(),
        class: if danger {
            row_class(false, &["effect-danger"])
        } else {
            row_class(false, &[])
        },
        quest_done: done,
        cnt_best: done,
        marks: if done {
            RowMarks::Added("i-ok-f")
        } else if danger {
            RowMarks::Added("i-warn-f")
        } else {
            RowMarks::None
        },
        ..HudRowData::default()
    }
}

#[derive(Clone, Debug, PartialEq)]
struct EffectsModel {
    title: String,
    collapsed: bool,
    rows: Vec<HudRowData>,
}

/// 本侧持续物区块（`.effects-block`；卡组面板 / 对手面板的常驻宿主 `.sec-host` 里放它）。门：`OppPanelVM.sections.effects`
/// （showEffects，两侧同一口径）且本侧有持续物；门关着不留节点。折叠键 `fxMine` / `fxOpp`。
#[component]
pub(crate) fn EffectsSection(side: Side) -> impl IntoView {
    let ctx = use_overlay();
    let tr = ctx.tr;
    let key = fold_key(side);
    let model = crate::state::memo(move |_| -> Option<EffectsModel> {
        let on = ctx
            .frame
            .opp_panel
            .with(|p| p.as_ref().is_some_and(|p| p.sections.effects));
        if !on {
            return None;
        }
        let collapsed = ctx.ui.collapsed(key);
        let lang = ctx.frame.lang.get();
        let rows: Option<Vec<HudRowData>> = ctx.frame.effects.with(|e| {
            e.as_ref()
                .map(|e| side.of(&e.mine, &e.opp))
                .filter(|list| !list.is_empty())
                .map(|list| {
                    if collapsed {
                        Vec::new()
                    } else {
                        list.iter().map(|x| effect_row(tr, &lang, x)).collect()
                    }
                })
        });
        let rows = rows?;
        Some(EffectsModel {
            title: tr.get("overlay.effects"),
            collapsed,
            rows,
        })
    });
    swap_block(
        model,
        |m: &EffectsModel| rows_shape(m.collapsed, m.rows.iter().map(|r| r.card_id.as_str())),
        move |m| fold_block("effects-block", "sep effects-head", key, m.title, m.rows),
        side.refit(),
    )
}

#[derive(Clone, Debug, PartialEq)]
struct SpecialZoneModel {
    section: EffectsModel,
    hidden: Option<String>,
}

#[derive(Clone, Copy)]
pub(crate) enum SpecialZone {
    Void,
    Godfrey,
}

/// Cards awaiting a delayed return have their own section.
#[component]
pub(crate) fn SpecialZoneSection(side: Side, kind: SpecialZone) -> impl IntoView {
    let ctx = use_overlay();
    let tr = ctx.tr;
    let key = match (kind, side) {
        (SpecialZone::Void, Side::Mine) => OverlayFoldKey::VoidMine.as_str(),
        (SpecialZone::Void, Side::Opp) => OverlayFoldKey::VoidOpp.as_str(),
        (SpecialZone::Godfrey, Side::Mine) => OverlayFoldKey::GodfreyMine.as_str(),
        (SpecialZone::Godfrey, Side::Opp) => OverlayFoldKey::GodfreyOpp.as_str(),
    };
    let marker = match kind {
        SpecialZone::Void => "void",
        SpecialZone::Godfrey => "godfrey",
    };
    let model = crate::state::memo(move |_| {
        if !ctx
            .frame
            .opp_panel
            .with(|p| p.as_ref().is_some_and(|p| p.sections.effects))
        {
            return None;
        }
        let collapsed = ctx.ui.collapsed(key);
        ctx.frame.effects.with(|effects| {
            let effects = effects.as_ref()?;
            let zone = match kind {
                SpecialZone::Void => side.of(&effects.void_mine, &effects.void_opp),
                SpecialZone::Godfrey => side.of(&effects.godfrey_mine, &effects.godfrey_opp),
            }
            .as_ref()?;
            let count = zone.cards.iter().fold(zone.hidden_count, |total, card| {
                total.saturating_add(card.count)
            });
            let title_key = match kind {
                SpecialZone::Void if zone.partial => "overlay.voidConfirmed",
                SpecialZone::Void => "overlay.voidCount",
                SpecialZone::Godfrey => "overlay.godfreyQueue",
            };
            let title = tr.fmt(title_key, &[("n", &count.to_string())]);
            let rows = if collapsed {
                Vec::new()
            } else {
                zone.cards
                    .iter()
                    .map(|card| HudRowData {
                        card_id: card.card_id.clone(),
                        name: card.name.clone(),
                        cost: card.cost,
                        right: times(card.count),
                        class: row_class(false, &[]),
                        ..HudRowData::default()
                    })
                    .collect()
            };
            let hidden = (!collapsed && zone.hidden_count > 0).then(|| {
                tr.fmt(
                    "overlay.specialZoneHidden",
                    &[("n", &zone.hidden_count.to_string())],
                )
            });
            Some(SpecialZoneModel {
                section: EffectsModel {
                    title,
                    collapsed,
                    rows,
                },
                hidden,
            })
        })
    });
    swap_block(
        model,
        |m: &SpecialZoneModel| {
            rows_shape(
                m.section.collapsed,
                m.section
                    .rows
                    .iter()
                    .map(|r| r.card_id.as_str())
                    .chain(m.hidden.as_ref().map(|_| "")),
            )
        },
        move |m| {
            let rows = m.section.rows.into_iter().map(hud_row).collect_view();
            view! {
                <div class="effects-block" data-special-zone=marker>
                    <FoldHead key=key.to_owned() class="sep effects-head">
                        {m.section.title}
                    </FoldHead>
                    {rows}
                    {m.hidden.map(|text| view! { <div class="special-zone-hidden">{text}</div> })}
                </div>
            }
            .into_any()
        },
        side.refit(),
    )
}

#[cfg(test)]
mod tests {
    use super::super::test_util::zh;
    use super::*;

    fn effect(id: &str, kind: EffectKind) -> EffectVM {
        EffectVM {
            card_id: id.to_owned(),
            name: id.to_owned(),
            cost: 1,
            kind,
            ..EffectVM::default()
        }
    }

    /// 持续物行：任务进度达成（progress >= total）有形状 + 色两条通道。
    /// 达成态由宿主给（`EffectVM.done`，`hm_core::game_view::decorate_effect` 有 total 为 0 不算达成的用例）。
    #[test]
    fn quest_done_has_shape_and_tone_channels() {
        let tr = zh();
        let going = EffectVM {
            progress: Some(2),
            total: Some(5),
            ..effect("Q1", EffectKind::Quest)
        };
        let done = EffectVM {
            progress: Some(5),
            total: Some(5),
            done: Some(true),
            ..effect("Q2", EffectKind::Quest)
        };
        let weapon = EffectVM {
            atk: Some(3),
            durability: Some(2),
            atk_durability: Some(hm_contract::types::UiText::raw("3/2")),
            ..effect("W1", EffectKind::Weapon)
        };
        let fresh = EffectVM {
            total: Some(0),
            ..effect("Q3", EffectKind::Quest)
        };
        let started = EffectVM {
            progress: Some(0),
            total: Some(3),
            ..effect("Q4", EffectKind::Quest)
        };
        let unread = EffectVM {
            total: Some(3),
            ..effect("Q6", EffectKind::Quest)
        };
        let rows: Vec<HudRowData> = [going, done, weapon, fresh, started, unread]
            .iter()
            .map(|e| effect_row(tr, "zh-CN", e))
            .collect();
        let progress = |x: &str, y: &str| tr.fmt("overlay.questProgress", &[("x", x), ("y", y)]);
        let rights: Vec<&str> = rows.iter().map(|r| r.right.as_str()).collect();
        assert_eq!(
            rights,
            [
                progress("2", "5"),
                progress("5", "5"),
                "3/2".to_owned(),
                String::new(),
                progress("0", "3"),
                String::new(),
            ],
            "目标没读到（0 或缺）不写「0/0」；宿主没给进度不写，界面不补 0"
        );
        assert_eq!(
            effect_row(tr, "zh-CN", &effect("Q5", EffectKind::Quest)).right,
            ""
        );
        // 进行中：没有达成态
        assert!(!rows[0].quest_done && !rows[0].cnt_best);
        assert_eq!(rows[0].marks, RowMarks::None);
        // 达成：.cnt.best + i-ok-f + data-quest-done，行本身不挂 arena-offer-best
        assert!(rows[1].quest_done && rows[1].cnt_best);
        assert_eq!(rows[1].marks, RowMarks::Added("i-ok-f"));
        assert_eq!(rows[1].class, "row");
        // 武器行不受影响
        assert!(!rows[2].quest_done);
    }

    #[test]
    fn location_uses_and_cooldown_join_with_space() {
        let tr = zh();
        let loc = EffectVM {
            uses: Some(2),
            cooldown: Some(1),
            ..effect("L1", EffectKind::Location)
        };
        let n = |key: &str, v: &str| tr.fmt(key, &[("n", v)]);
        assert_eq!(
            effect_row(tr, "zh-CN", &loc).right,
            format!(
                "{} {}",
                n("overlay.locationUses", "2"),
                n("overlay.locationCooldown", "1")
            )
        );
        let bare = effect("L2", EffectKind::Location);
        assert_eq!(effect_row(tr, "zh-CN", &bare).right, "");
        // 宿主没给武器文案（两项都缺）时右端留空
        assert_eq!(
            effect_row(tr, "zh-CN", &effect("W2", EffectKind::Weapon)).right,
            ""
        );
        let permanent = EffectVM {
            stacks: Some(2),
            ..effect("BE_852", EffectKind::Permanent)
        };
        assert_eq!(effect_row(tr, "zh-CN", &permanent).right, "永久 ×2");
    }

    /// 条件 / 临时玩家效果与持续法术：右端各用自己的文案，玩家效果叠层带「×N」；都不挂任务达成态。
    #[test]
    fn conditional_temporary_and_objective_rows() {
        let tr = zh();
        let row = |kind, stacks| {
            effect_row(
                tr,
                "zh-CN",
                &EffectVM {
                    stacks,
                    ..effect("X", kind)
                },
            )
        };
        let conditional = tr.get("overlay.remainingEffect");
        let temporary = tr.get("overlay.temporaryEffect");
        assert_eq!(row(EffectKind::Conditional, None).right, conditional);
        assert_eq!(
            row(EffectKind::Conditional, Some(3)).right,
            format!("{conditional} ×3")
        );
        assert_eq!(row(EffectKind::Temporary, None).right, temporary);
        assert_eq!(
            row(EffectKind::Temporary, Some(2)).right,
            format!("{temporary} ×2")
        );
        let objective = row(EffectKind::Objective, Some(2));
        assert_eq!(
            objective.right,
            tr.get("overlay.ongoingSpell"),
            "持续法术不写叠层"
        );
        assert!(!objective.quest_done && !objective.cnt_best);
        assert_eq!(objective.marks, RowMarks::None);
    }

    /// 关键词压缩：右端只留前两个（「 · 」连接，多的写「+N」），全部关键词与拼装文案进行说明。
    #[test]
    fn keywords_compact_on_the_right_and_stay_whole_in_the_tip() {
        let tr = zh();
        let keys = ["marker.LIFESTEAL", "marker.TAUNT", "marker.RUSH"];
        let labels: Vec<String> = keys.iter().map(|k| tr.get(k)).collect();
        let keyworded = EffectVM {
            keywords: Some(
                keys.iter()
                    .map(|k| hm_contract::types::UiText::key(*k))
                    .collect(),
            ),
            ..effect("P1", EffectKind::Permanent)
        };
        let row = effect_row(tr, "zh-CN", &keyworded);
        assert_eq!(
            row.right,
            format!(
                "{} {} · {} +1",
                tr.get("overlay.permanentEffect"),
                labels[0],
                labels[1]
            )
        );
        assert_eq!(row.tip, Some(labels.join(" · ")));
        let text = hm_contract::types::AssembleComponentVM {
            en: ["Top".to_owned(), "Bottom".to_owned()],
            zh: ["上半。".to_owned(), "下半。".to_owned()],
        };
        let assembled = EffectVM {
            keywords: Some(vec![hm_contract::types::UiText::key("marker.TAUNT")]),
            assemble: Some(text.clone()),
            ..effect("L3", EffectKind::Location)
        };
        let row = effect_row(tr, "zh-CN", &assembled);
        assert_eq!(row.right, labels[1], "地标没有次数时右端只剩关键词");
        assert_eq!(
            row.tip,
            Some(format!("{} · {}", labels[1], tr.assemble_text(&text)))
        );
        let bare = effect_row(tr, "zh-CN", &effect("W3", EffectKind::Weapon));
        assert_eq!(bare.tip, None, "没有关键词与拼装文案不挂说明");
        // 宿主有一份学派未知时整组不给（keywords = None）：只剩「剩余」，不出学派分组
        let schools = effect_row(tr, "zh-CN", &effect("S1", EffectKind::Conditional));
        assert_eq!(schools.right, tr.get("overlay.remainingEffect"));
        assert_eq!(schools.tip, None);
    }
}
