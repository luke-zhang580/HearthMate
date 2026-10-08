//! 等待卡 / 无卡组卡 `#deck-waiting`（§6.13；TS `overlay.ts` `applyPhase` 的内容段 838–1011）。
//!
//! 阶段读宿主：全屏层 `OverlayVM.phase`，独立卡组窗 `OverlayVM.solo.deckPhase`，别的独立面板窗没有阶段；
//! `body[data-phase]` 与「藏卡组面板自己的内容」是壳与 CSS 的事。卡片节点常驻 `#deck-body` 首位（`overlay.html` 里就有），
//! 无阶段时挂 `.hidden`、内容停在上一次（同 TS：签名作废、内容不清）。内容按 TS 签名
//! `[phase, lang, running, scene, coach, hotkey, libHas]` 去重（签名也写在 `data-sig` 上，同 TS DOM）。
//!
//! 教练行可见性与「卡组库有没有存货」用 w4-tools 导出的 `coach_visible` / `deck_lib_has_decks`（同一份会话内退化计数与
//! 卡组库缓存）；「教练提示真被看见才上报」也在 w4-tools（读本卡 DOM 判定）。

use hm_contract::overlay::OverlayPhase;
use leptos::prelude::*;

use super::super::ctx::PanelName;
use super::super::host::focus_main;
use super::super::tools::{coach_visible, deck_lib_has_decks};
use super::DeckEnv;
use crate::i18n::Tr;
use crate::pages::tip_kv_attrs;

/// 状态行的悬停：有场景时是键值表（「场景 HUB」，原值），否则整句。
#[derive(Clone, Debug, PartialEq)]
enum StateTip {
    Kv { json: String, native: String },
    Plain(String),
}

/// 状态行（TS：`.state` 清空后放图标 + 一段文案，炉石没开时挂 `.warn`）。
#[derive(Clone, Debug, PartialEq)]
struct StateLine {
    icon: &'static str,
    text: String,
    warn: bool,
    tip: StateTip,
}

/// 按钮行唯一的那颗按钮（等待态「打开设置」、无卡组态「卡组」页）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct WaitButton {
    label_key: &'static str,
    icon: &'static str,
    tab: &'static str,
}

/// 等待卡的一次渲染结果。缺省 = `overlay.html` 的空壳（沙漏图标、无标题、三格空）。
#[derive(Clone, Debug, PartialEq, Default)]
struct WaitingModel {
    /// `data-sig`；无阶段时摘掉（卡片随之 `.hidden`）
    sig: Option<String>,
    /// 无卡组态（图标 `i-deck`、标题 `waiting.noDeck`）；否则等待态（`i-hourglass`、`waiting.title`）
    nodeck: bool,
    title: String,
    state: Option<StateLine>,
    coach: Vec<String>,
    button: Option<WaitButton>,
}

/// 生成一次内容要看的帧外输入（宿主 `hs` / 设置 / 两个 w4-tools 判定）。
struct WaitingInputs<'a> {
    lang: &'a str,
    running: bool,
    scene: &'a str,
    coach: bool,
    hotkey: &'a str,
    lib_has: bool,
}

/// 场景名回显（IR-H-05：`hs.scene` 是内部枚举，走 `scene.*` 字典；缺译时「未知场景（原值）」）。
fn scene_text(tr: Tr, scene: &str) -> String {
    if scene.is_empty() {
        return String::new();
    }
    let key = format!("scene.{scene}");
    let text = tr.get(&key);
    if text != key {
        return text;
    }
    if tr.get("scene.unknown") == "scene.unknown" {
        return format!("Unknown scene ({scene})");
    }
    tr.fmt("scene.unknown", &[("raw", scene)])
}

/// TS `applyPhase` 的内容段（阶段已定）。
fn waiting_model(tr: Tr, phase: OverlayPhase, i: &WaitingInputs<'_>) -> WaitingModel {
    let waiting = phase == OverlayPhase::Waiting;
    let phase_name = if waiting { "waiting" } else { "nodeck" };
    let sig = [
        phase_name,
        i.lang,
        if i.running { "true" } else { "false" },
        i.scene,
        if i.coach { "true" } else { "false" },
        i.hotkey,
        if i.lib_has { "true" } else { "false" },
    ]
    .join("|");

    let text = if !waiting {
        tr.get("waiting.noDeckState")
    } else if !i.running {
        tr.get("waiting.notRunning")
    } else {
        let scene = scene_text(tr, i.scene);
        let running = tr.get("waiting.running");
        if scene.is_empty() {
            running
        } else {
            format!("{running} · {scene}")
        }
    };
    let tip = if i.scene.is_empty() {
        StateTip::Plain(text.clone())
    } else {
        let (json, native) =
            tip_kv_attrs(&[(tr.get("status.scene"), i.scene.to_owned())]).unwrap_or_default();
        StateTip::Kv { json, native }
    };
    let warn = waiting && !i.running;
    let state = StateLine {
        icon: if warn { "i-warn-f" } else { "i-status" },
        text,
        warn,
        tip,
    };

    let coach = if !i.coach {
        Vec::new()
    } else if waiting {
        vec![
            tr.get("waiting.coach1"),
            tr.get("waiting.coach2"),
            if i.hotkey.is_empty() {
                tr.get("waiting.coach3.noHotkey")
            } else {
                tr.fmt("waiting.coach3", &[("hotkey", i.hotkey)])
            },
        ]
    } else if i.lib_has {
        // 卡组库有存货：工具条第一枚「卡组」就能直接换上（IR2-G-26）
        vec![tr.get("waiting.noDeckCoachLib")]
    } else {
        vec![tr.get("waiting.noDeckCoach")]
    };

    WaitingModel {
        sig: Some(sig),
        nodeck: !waiting,
        title: tr.get(if waiting {
            "waiting.title"
        } else {
            "waiting.noDeck"
        }),
        state: Some(state),
        coach,
        button: Some(if waiting {
            WaitButton {
                label_key: "waiting.openSettings",
                icon: "#i-settings",
                tab: "settings",
            }
        } else {
            WaitButton {
                label_key: "nav.deck",
                icon: "#i-deck",
                tab: "deck",
            }
        }),
    }
}

/// `#deck-waiting`（`#deck-body` 首位的常驻节点）。
#[component]
pub(super) fn WaitingCard(env: DeckEnv) -> impl IntoView {
    let ctx = env.ctx;
    let tr = ctx.tr;
    let phase = Memo::new(move |_| {
        ctx.frame.overlay.with(|o| {
            o.as_ref().and_then(|o| match ctx.solo {
                None => o.phase,
                Some(PanelName::Deck) => o.solo.deck_phase,
                Some(_) => None,
            })
        })
    });
    let model = Memo::new_owning(move |prev: Option<WaitingModel>| {
        let Some(p) = phase.get() else {
            // 无阶段：只摘签名（卡片 `.hidden`），内容停在上一次
            let mut kept = prev.unwrap_or_default();
            let changed = kept.sig.take().is_some();
            return (kept, changed);
        };
        let (running, scene) = ctx.frame.hs.with(|hs| {
            hs.as_ref().map_or((false, String::new()), |hs| {
                (hs.process_running, hs.scene.clone().unwrap_or_default())
            })
        });
        let (hints_seen, hotkey) = ctx.frame.settings.with(|s| {
            s.as_ref().map_or((0, String::new()), |s| {
                (
                    s.overlay_hints_seen,
                    s.hotkey_toggle_overlay.trim().to_owned(),
                )
            })
        });
        let lib_has = p == OverlayPhase::NoDeck && deck_lib_has_decks();
        let next = ctx.frame.lang.with(|lang| {
            waiting_model(
                tr,
                p,
                &WaitingInputs {
                    lang,
                    running,
                    scene: &scene,
                    coach: coach_visible(hints_seen),
                    hotkey: &hotkey,
                    lib_has,
                },
            )
        });
        let changed = prev.as_ref() != Some(&next);
        (next, changed)
    });

    let class = move || {
        if model.with(|m| m.sig.is_some()) {
            "waiting-card"
        } else {
            "waiting-card hidden"
        }
    };
    let sig = move || model.with(|m| m.sig.clone());
    let head_icon = move || {
        if model.with(|m| m.nodeck) {
            "#i-deck"
        } else {
            "#i-hourglass"
        }
    };
    let title = move || model.with(|m| m.title.clone());
    let state = Memo::new(move |_| model.with(|m| m.state.clone()));
    let state_class = move || {
        if state.with(|s| s.as_ref().is_some_and(|s| s.warn)) {
            "state warn"
        } else {
            "state"
        }
    };
    let state_kv = move || {
        state.with(|s| match s.as_ref().map(|s| &s.tip) {
            Some(StateTip::Kv { json, .. }) => Some(json.clone()),
            _ => None,
        })
    };
    let state_tip = move || {
        state.with(|s| match s.as_ref().map(|s| &s.tip) {
            Some(StateTip::Plain(text)) => Some(text.clone()),
            _ => None,
        })
    };
    let state_title = move || {
        state.with(|s| {
            s.as_ref().map(|s| match &s.tip {
                StateTip::Kv { native, .. } => native.clone(),
                StateTip::Plain(text) => text.clone(),
            })
        })
    };
    let state_body = move || {
        state.with(|s| {
            s.as_ref().map(|s| {
                let text = s.text.clone();
                view! {
                    <svg class="ic" aria-hidden="true">
                        <use href=format!("#{}", s.icon)></use>
                    </svg>
                    <span>{text}</span>
                }
            })
        })
    };
    let coach = move || {
        model.with(|m| {
            m.coach
                .iter()
                .map(|line| view! { <div>{line.clone()}</div> }.into_any())
                .collect_view()
        })
    };
    let button = Memo::new(move |_| model.with(|m| m.button));
    let button_view = move || {
        button.get().map(|b| {
            view! {
                <button
                    type="button"
                    class="btn"
                    on:click=move |ev| {
                        ev.stop_propagation();
                        focus_main(b.tab, None);
                    }
                >
                    <svg class="ic" aria-hidden="true">
                        <use href=b.icon></use>
                    </svg>
                    <span>{tr.t(b.label_key)}</span>
                </button>
            }
        })
    };

    view! {
        <div class=class id="deck-waiting" data-sig=sig>
            <div class="head">
                <svg class="ic" aria-hidden="true">
                    <use href=head_icon></use>
                </svg>
                <span class="t">{title}</span>
            </div>
            <div class=state_class data-tip-kv=state_kv data-tip=state_tip title=state_title>
                {state_body}
            </div>
            <div class="coach">{coach}</div>
            <div class="btn-row">{button_view}</div>
        </div>
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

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

    fn zh() -> Tr {
        tr_with(&[
            ("waiting.title", "等待对局"),
            ("waiting.noDeck", "未识别卡组"),
            ("waiting.running", "炉石运行中"),
            ("waiting.notRunning", "炉石未运行"),
            ("waiting.noDeckState", "本局没认出卡组"),
            ("waiting.coach1", "教练 1"),
            ("waiting.coach2", "教练 2"),
            ("waiting.coach3", "按 {hotkey} 显示 / 隐藏"),
            ("waiting.coach3.noHotkey", "热键未设置"),
            ("waiting.noDeckCoach", "去主窗粘贴卡组码"),
            ("waiting.noDeckCoachLib", "用工具条「卡组」换上"),
            ("scene.COLLECTIONMANAGER", "收藏"),
            ("status.scene", "场景"),
        ])
    }

    fn inputs<'a>(scene: &'a str, hotkey: &'a str) -> WaitingInputs<'a> {
        WaitingInputs {
            lang: "zh-CN",
            running: true,
            scene,
            coach: true,
            hotkey,
            lib_has: false,
        }
    }

    /// overlayWaitingDom：等待态标题、三行教练、状态行本地化场景（不把内部枚举原样上屏）。
    #[test]
    fn waiting_card_content_and_signature() {
        let m = waiting_model(
            zh(),
            OverlayPhase::Waiting,
            &inputs("COLLECTIONMANAGER", "Ctrl+Shift+H"),
        );
        assert_eq!(m.title, "等待对局");
        assert!(!m.nodeck);
        assert_eq!(m.coach, ["教练 1", "教练 2", "按 Ctrl+Shift+H 显示 / 隐藏"]);
        let state = m.state.expect("状态行");
        assert_eq!(state.text, "炉石运行中 · 收藏");
        assert!(!state.text.contains("COLLECTIONMANAGER"));
        assert_eq!(state.icon, "i-status");
        assert!(!state.warn);
        assert_eq!(
            state.tip,
            StateTip::Kv {
                json: r#"[["场景","COLLECTIONMANAGER"]]"#.to_owned(),
                native: "场景 COLLECTIONMANAGER".to_owned()
            }
        );
        assert_eq!(
            m.sig.as_deref(),
            Some("waiting|zh-CN|true|COLLECTIONMANAGER|true|Ctrl+Shift+H|false")
        );
        assert_eq!(m.button.map(|b| b.tab), Some("settings"));
    }

    /// overlaySoloWaitingDom：炉石没开时状态行走 warn 档与警示图标；未设热键时第三行换文案。
    #[test]
    fn not_running_is_warn_and_no_hotkey_line() {
        let i = WaitingInputs {
            running: false,
            ..inputs("", "")
        };
        let m = waiting_model(zh(), OverlayPhase::Waiting, &i);
        let state = m.state.expect("状态行");
        assert_eq!(state.text, "炉石未运行");
        assert!(state.warn);
        assert_eq!(state.icon, "i-warn-f");
        assert_eq!(state.tip, StateTip::Plain("炉石未运行".to_owned()));
        assert_eq!(m.coach[2], "热键未设置");
        // 教练提示看满了：教练格清空
        let quiet = WaitingInputs {
            coach: false,
            ..inputs("", "")
        };
        assert!(waiting_model(zh(), OverlayPhase::Waiting, &quiet)
            .coach
            .is_empty());
    }

    /// overlayWaitingDom「局内无卡组复用同一张卡」+ IR2-G-26：卡组库有存货时教练行指向工具条。
    #[test]
    fn nodeck_card_switches_title_icon_and_coach() {
        let m = waiting_model(zh(), OverlayPhase::NoDeck, &inputs("GAMEPLAY", ""));
        assert!(m.nodeck);
        assert_eq!(m.title, "未识别卡组");
        assert_eq!(
            m.state.as_ref().map(|s| s.text.as_str()),
            Some("本局没认出卡组")
        );
        assert_eq!(m.coach, ["去主窗粘贴卡组码"]);
        assert_eq!(
            m.button.map(|b| (b.label_key, b.tab)),
            Some(("nav.deck", "deck"))
        );
        let lib = WaitingInputs {
            lib_has: true,
            ..inputs("GAMEPLAY", "")
        };
        assert_eq!(
            waiting_model(zh(), OverlayPhase::NoDeck, &lib).coach,
            ["用工具条「卡组」换上"]
        );
    }

    #[test]
    fn scene_text_falls_back_to_unknown_template() {
        let tr = tr_with(&[
            ("scene.HUB", "主界面"),
            ("scene.unknown", "未知场景（{raw}）"),
        ]);
        assert_eq!(scene_text(tr, "HUB"), "主界面");
        assert_eq!(scene_text(tr, "BACON"), "未知场景（BACON）");
        assert_eq!(scene_text(tr, ""), "");
        assert_eq!(scene_text(tr_with(&[]), "BACON"), "Unknown scene (BACON)");
    }

    /// overlayEntryDom「教练行（F2-02）：热键说成『显示 / 隐藏整个悬浮层』并带实际按键，不再说锁定 / 解锁」
    /// （r15-test-ledger G19）：用真字典（`locales/zh-CN.json`）跑一遍，插值与留空两支都看；锁定提示与锁定 toast
    /// 同样不得再说「按 Alt+H 解锁」。按键取自 `settings.hotkeyToggleOverlay`（`WaitingCard` 里 trim 后传入）。
    #[test]
    fn coach_line_names_the_toggle_overlay_hotkey_with_real_dict() {
        let tr = crate::overlay::hud::test_util::zh();
        let m = waiting_model(tr, OverlayPhase::Waiting, &inputs("HUB", "Ctrl+Shift+H"));
        assert_eq!(m.coach.len(), 3);
        assert_eq!(
            m.coach[2],
            tr.fmt("waiting.coach3", &[("hotkey", "Ctrl+Shift+H")])
        );
        assert!(m.coach[2].contains("Ctrl+Shift+H"), "{}", m.coach[2]);
        assert!(m.coach[2].contains("整个悬浮层"), "{}", m.coach[2]);
        for line in &m.coach {
            assert!(
                !line.contains("锁定或解锁") && !line.contains("按 Alt+H 锁定"),
                "教练行仍把热键说成锁定键：{line}"
            );
        }
        let none = waiting_model(tr, OverlayPhase::Waiting, &inputs("HUB", ""));
        assert_eq!(none.coach[2], tr.get("waiting.coach3.noHotkey"));
        assert!(!none.coach[2].contains("{hotkey}"), "{}", none.coach[2]);
        for key in ["tools.lockHint", "tools.lockedToast"] {
            let text = tr.get(key);
            assert!(
                !text.contains("Alt+H") && !text.contains("热键解锁"),
                "{key} 仍说热键能解锁：{text}"
            );
        }
    }
}
