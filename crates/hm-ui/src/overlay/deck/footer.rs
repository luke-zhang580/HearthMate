//! 卡组面板底栏 `#deck-footer`（§6.1 槽⑦；TS `deck.ts` 的 `renderDeckFooter` / 无卡组分支、`overlayHud.ts` 1539–1650 的
//! `fillFooterThink` / `patchFooterThink` / `sessionFootPill`）。
//!
//! 三枚胶囊各自一个 Memo，谁变了只原位改谁：牌库（`overlay.deck` + 剩余张数，有主列表才有）、今日（宿主
//! `DeckPanelVM.session`：面文案 + 键值表）、思考时间（宿主 `DeckPanelVM.think`，每帧可能变）。手牌数不再重复（IR2-F-19）。

use hm_contract::deck_panel::SessionPillVM;
use leptos::prelude::*;

use super::super::ctx::PanelName;
use super::super::layout::request_refit;
use super::turn::t_label;
use super::{follow, DeckEnv};
use crate::i18n::Tr;
use crate::pages::tip_kv_attrs;
use crate::ui_text;

/// 「今日」胶囊（TS `sessionFootPill`）：面文案 + 悬停键值表（标题即面文案；空表不挂）。
#[derive(Clone, Debug, PartialEq, Default)]
pub(super) struct TodayPill {
    pub face: String,
    pub rows: Vec<(String, String)>,
}

/// 宿主今日胶囊 → 渲染数据：键带 `{n}` 占位的行内短句按 `tLabel` 去占位（`SessionPillRowVM.labelTemplate`）。
pub(super) fn today_pill(tr: Tr, lang: &str, s: &SessionPillVM) -> TodayPill {
    TodayPill {
        face: ui_text::render(tr, &s.face, lang),
        rows: s
            .rows
            .iter()
            .map(|r| {
                let raw = tr.get(&r.label_key);
                let label = if r.label_template == Some(true) {
                    t_label(&raw, "n")
                } else {
                    raw
                };
                (label, r.value.clone())
            })
            .collect(),
    }
}

/// `#deck-footer`。
#[component]
pub(super) fn DeckFooter(env: DeckEnv) -> impl IntoView {
    let DeckEnv { ctx, live, .. } = env;
    let tr = ctx.tr;
    // 牌库胶囊只在主列表有牌时出（TS 无卡组分支底栏只剩「今日」与思考）
    let deck = follow(live, move || {
        ctx.frame.deck.with(|d| {
            d.as_ref()
                .filter(|d| !d.cards.is_empty())
                .map(|d| format!("{} {}", tr.get("overlay.deck"), d.total_remaining))
        })
    });
    let today = follow(live, move || {
        ctx.frame.lang.with(|lang| {
            ctx.frame.deck_panel.with(|p| {
                p.as_ref()
                    .and_then(|p| p.session.as_ref())
                    .map(|s| today_pill(tr, lang, s))
            })
        })
    });
    let think = follow(live, move || {
        ctx.frame.lang.with(|lang| {
            ctx.frame.deck_panel.with(|p| {
                p.as_ref()
                    .and_then(|p| p.think.as_ref())
                    .map(|t| ui_text::render(tr, t, lang))
            })
        })
    });

    // 胶囊出没（「今日」首次出现、局中切换 showTimer、有无主列表）改变底栏高度、即正文可用高度：排一次正文 zoom
    // 适配（w4-parity-audit-b #58；不改 `DeckShape`，面板的结构 Effect 管不到）
    let pills = Memo::new(move |_| {
        (
            deck.with(Option::is_some),
            today.with(Option::is_some),
            think.with(Option::is_some),
        )
    });
    Effect::new(move |_| {
        pills.track();
        request_refit(PanelName::Deck);
    });

    let deck_pill = move || {
        deck.get().map(|text| {
            view! {
                <span class="foot-pill deck">
                    <svg class="ic" aria-hidden="true">
                        <use href="#i-deck"></use>
                    </svg>
                    <span>{text}</span>
                </span>
            }
        })
    };
    let today_view = move || {
        today.get().map(|TodayPill { face, rows }| {
            let (kv, native) = tip_kv_attrs(&rows).unzip();
            let title = kv.is_some().then(|| face.clone());
            view! {
                <span class="foot-pill today" data-tip-kv=kv data-tip-title=title title=native>
                    <svg class="ic" aria-hidden="true">
                        <use href="#i-matches"></use>
                    </svg>
                    <span>{face}</span>
                </span>
            }
        })
    };
    let think_pill = move || {
        think.get().map(|text| {
            let tip = text.clone();
            view! {
                <span class="foot-pill think think-line" data-tip=tip.clone() title=tip>
                    <svg class="ic" aria-hidden="true">
                        <use href="#i-timer"></use>
                    </svg>
                    <span>{text}</span>
                </span>
            }
        })
    };
    view! {
        <div class="panel-footer" id="deck-footer">
            {deck_pill}
            {today_view}
            {think_pill}
        </div>
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use hm_contract::deck_panel::SessionPillRowVM;
    use hm_contract::types::UiText;

    use super::*;
    use crate::i18n::I18n;

    fn tr_with(pairs: &[(&str, &str)]) -> Tr {
        let tr = Tr::default();
        let dict: HashMap<String, String> = pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        tr.set(I18n::new("zh-CN".to_owned(), dict));
        tr
    }

    /// 源码锁（#58）：三枚胶囊的有无变了就排一次卡组面板正文 zoom 适配。
    #[test]
    fn footer_pills_request_refit() {
        let src = include_str!("footer.rs");
        let body = src.split("fn DeckFooter(").nth(1).unwrap_or_default();
        let effect = body
            .split("Effect::new(")
            .nth(1)
            .and_then(|e| e.split("});").next())
            .unwrap_or_default();
        assert!(effect.contains("pills.track()"));
        assert!(effect.contains("request_refit(PanelName::Deck)"));
        for pill in [
            "deck.with(Option::is_some)",
            "today.with(Option::is_some)",
            "think.with(Option::is_some)",
        ] {
            assert!(body.contains(pill), "{pill}");
        }
    }

    /// overlayTodayBgSplitDom / overlaySessionRecapDom 的渲染半边：面文案、键值表的键去占位与句尾 ×。
    #[test]
    fn today_pill_renders_face_and_template_labels() {
        let tr = tr_with(&[
            ("session.todayBg", "今日战棋 {avg} · 前四 {rate}"),
            ("session.bgTop4", "前四 ×{n}"),
            ("session.metric.bgTop4", "前四率"),
            ("matches.bgGames", "局数"),
        ]);
        let pill = SessionPillVM {
            face: UiText::with_vars(
                "session.todayBg",
                [("avg", UiText::raw("3.5")), ("rate", UiText::raw("67%"))],
            ),
            rows: vec![
                SessionPillRowVM {
                    label_key: "session.bgTop4".to_owned(),
                    label_template: Some(true),
                    value: "2".to_owned(),
                },
                SessionPillRowVM {
                    label_key: "session.metric.bgTop4".to_owned(),
                    label_template: None,
                    value: "67%".to_owned(),
                },
                SessionPillRowVM {
                    label_key: "matches.bgGames".to_owned(),
                    label_template: None,
                    value: "3".to_owned(),
                },
            ],
        };
        let p = today_pill(tr, "zh-CN", &pill);
        assert_eq!(p.face, "今日战棋 3.5 · 前四 67%");
        assert_eq!(
            p.rows,
            vec![
                ("前四".to_owned(), "2".to_owned()),
                ("前四率".to_owned(), "67%".to_owned()),
                ("局数".to_owned(), "3".to_owned()),
            ]
        );
        // 只打了构筑：W-L 面文案、空键值表（不挂 data-tip-kv）
        let wl = SessionPillVM {
            face: UiText::raw("今日 5-3"),
            rows: Vec::new(),
        };
        let p = today_pill(tr, "zh-CN", &wl);
        assert_eq!(p.face, "今日 5-3");
        assert!(tip_kv_attrs(&p.rows).is_none());
    }
}
