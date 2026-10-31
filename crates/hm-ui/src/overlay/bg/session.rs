//! 战棋面板顶部的「今日战棋」一行 `#bg-session`（TS `overlayBg/session.ts`，D2-24 / IR-B-06 / C2-09）。
//!
//! 选桶（Duo 局看 Duo 桶、单人优先、只打 Duo 时看 Duo 桶）、有值的几项、行内文案与名次分布都是宿主结论
//! （`BgPanelVM.session`）；留在渲染层的只有键值表「键」的取词裁剪（契约 `BgSessionMetricVM.labelTemplate`）。
//! 节点是骨架里的常驻节点，没有数据时挂 `hidden`、清空内容与提示。

use hm_contract::bg_panel::{BgSessionLineVM, BgSessionMetricVM};
use leptos::prelude::*;

use super::{ui, Tip};
use crate::i18n::Tr;
use crate::overlay::ctx::use_overlay;

/// 键值表的键：行内短句模板去掉 `{n}` 与句尾的 `×` 再修剪，修剪完是空串时回退原文（TS `label`：
/// `raw.replaceAll('{n}', '').replace(/\s*×\s*$/, '').trim() || raw`；IR2-F-21 起行内写「Top 4 ×{n}」）。
fn template_label(raw: &str) -> String {
    let filled = raw.replace("{n}", "");
    let trimmed = filled.trim_end();
    let body = trimmed.strip_suffix('×').unwrap_or(&filled);
    let out = body.trim();
    if out.is_empty() {
        raw.to_owned()
    } else {
        out.to_owned()
    }
}

/// 一项的键（`labelTemplate` 为真时按模板裁剪，否则直接 `t(labelKey)`）。
fn metric_label(tr: Tr, m: &BgSessionMetricVM) -> String {
    let raw = tr.get(&m.label_key);
    if m.label_template == Some(true) {
        template_label(&raw)
    } else {
        raw
    }
}

/// 键值表：有值的几项 + 名次分布（只进键值表，行内放不下），标题 `session.title`。
fn session_tip(tr: Tr, line: &BgSessionLineVM) -> Tip {
    let mut rows: Vec<(String, String)> = line
        .metrics
        .iter()
        .map(|m| (metric_label(tr, m), m.value.clone()))
        .collect();
    if let Some(places) = &line.places {
        rows.push((tr.get("session.bgPlaces"), places.clone()));
    }
    Tip::kv(&rows, &tr.get("session.title"))
}

const fn session_class(shown: bool) -> &'static str {
    if shown {
        "sep session-recap"
    } else {
        "sep session-recap hidden"
    }
}

/// `#bg-session`：面板不出或宿主没给（今日会话关着 / 今天没打战棋 / 该桶四项全缺）时收起。
#[component]
pub(super) fn SessionLine(show: Memo<bool>) -> impl IntoView {
    let ctx = use_overlay();
    let tr = ctx.tr;
    let line = Memo::new(move |_| {
        if !show.get() {
            return None;
        }
        ctx.frame
            .bg_panel
            .with(|p| p.as_ref().and_then(|p| p.session.clone()))
    });
    let tip = Memo::new(move |_| {
        line.with(|l| l.as_ref().map(|l| session_tip(tr, l)).unwrap_or_default())
    });
    view! {
        <div
            class=move || session_class(line.with(Option::is_some))
            id="bg-session"
            data-tip-kv=move || tip.with(|t| t.kv.clone())
            data-tip-title=move || tip.with(|t| t.kv_title.clone())
            title=move || tip.with(|t| t.title.clone())
        >
            {move || {
                line.with(|l| {
                    l.as_ref()
                        .map(|l| {
                            let text = ui(ctx, &l.text);
                            view! { <span class="txt">{text}</span> }
                        })
                })
            }}
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// overlayBgSessionDuoDom / overlayHud `tLabel` 同口径：去掉 `{n}` 与句尾 ×，空了回退原文。
    #[test]
    fn template_label_strips_placeholder_and_trailing_times() {
        assert_eq!(template_label("场均 {n}"), "场均");
        assert_eq!(template_label("Top 4 ×{n}"), "Top 4");
        assert_eq!(template_label("吃鸡 × {n} "), "吃鸡");
        assert_eq!(template_label("Avg {n} place"), "Avg  place");
        assert_eq!(template_label("{n}"), "{n}", "裁完是空串时回退原文");
        assert_eq!(template_label("前四"), "前四");
        assert_eq!(template_label("×{n}×"), "×", "只摘句尾一个 ×");
        assert_eq!(session_class(false), "sep session-recap hidden");
    }
}
