//! 等待卡与无卡组卡 `#deck-waiting`。
//!
//! 阶段读宿主：全屏层 `OverlayVM.phase`，独立卡组窗 `OverlayVM.solo.deckPhase`，别的独立面板窗没有阶段；
//! `body[data-phase]` 与卡组内容显隐由壳和 CSS 处理；卡片节点常驻 `#deck-body` 首位，
//! 无阶段时挂 `.hidden`，签名作废但内容保留。内容签名按
//! `[phase, lang, running, scene, coach, hotkey, libHas]` 去重，并写入 `data-sig`。
//!
//! 教练行可见性与「卡组库有没有存货」用 `tools` 导出的 `coach_visible` / `deck_lib_has_decks`（同一份会话内退化计数与
//! 卡组库缓存）；「教练提示真被看见才上报」也在 `tools::report_coach_hint_if_shown`（读本卡 DOM 判定）。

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

/// 状态行由图标与文案组成；炉石未运行时使用 `.warn`。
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

/// 等待卡的渲染模型；缺省模型的标题与各内容格为空，视图使用沙漏图标。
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

/// 阶段之外的内容输入（宿主 `hs` / 设置 / `tools` 的教练可见性与卡组库判定）。
struct WaitingInputs<'a> {
    lang: &'a str,
    running: bool,
    scene: &'a str,
    coach: bool,
    hotkey: &'a str,
    lib_has: bool,
}

/// 场景名回显（`hs.scene` 是内部枚举，走 `scene.*` 字典）；字典里没有的场景不写（原值仍在悬停里）。
fn scene_text(tr: Tr, scene: &str) -> String {
    if scene.is_empty() {
        return String::new();
    }
    let key = format!("scene.{scene}");
    let text = tr.get(&key);
    if text == key {
        String::new()
    } else {
        text
    }
}

/// 按已确定的阶段和输入生成等待卡内容。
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
        // 卡组库有存货：工具条第一枚「卡组」就能直接换上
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

fn make_svg_icon(doc: &web_sys::Document, href: &str) -> Option<web_sys::Element> {
    super::super::dom::dom_svg_use(doc, "ic", href)
}

#[inline(never)]
fn render_waiting_dom(el: &web_sys::Element, tr: Tr, m: &WaitingModel) {
    let Some(sig) = m.sig.as_deref() else {
        el.set_class_name("waiting-card hidden");
        let _ = el.remove_attribute("data-sig");
        return;
    };
    el.set_class_name("waiting-card");
    if el.get_attribute("data-sig").as_deref() == Some(sig) {
        return;
    }
    let _ = el.set_attribute("data-sig", sig);
    let Some(doc) = crate::bridge::document() else {
        return;
    };
    el.set_text_content(None);
    if let Ok(head) = doc.create_element("div") {
        head.set_class_name("head");
        let icon = if m.nodeck { "#i-deck" } else { "#i-hourglass" };
        if let Some(svg) = make_svg_icon(&doc, icon) {
            let _ = head.append_child(&svg);
        }
        if let Ok(t) = doc.create_element("span") {
            t.set_class_name("t");
            t.set_text_content(Some(&m.title));
            let _ = head.append_child(&t);
        }
        let _ = el.append_child(&head);
    }
    if let Ok(state_el) = doc.create_element("div") {
        if let Some(ref s) = m.state {
            state_el.set_class_name(if s.warn { "state warn" } else { "state" });
            match &s.tip {
                StateTip::Kv { json, native } => {
                    let _ = state_el.set_attribute("data-tip-kv", json);
                    crate::tip::set_native_title(&state_el, Some(native));
                }
                StateTip::Plain(text) => {
                    let _ = state_el.set_attribute("data-tip", text);
                    crate::tip::set_native_title(&state_el, Some(text));
                }
            }
            if let Some(svg) = make_svg_icon(&doc, &format!("#{}", s.icon)) {
                let _ = state_el.append_child(&svg);
            }
            if let Ok(sp) = doc.create_element("span") {
                sp.set_text_content(Some(&s.text));
                let _ = state_el.append_child(&sp);
            }
        } else {
            state_el.set_class_name("state");
        }
        let _ = el.append_child(&state_el);
    }
    if let Ok(coach_el) = doc.create_element("div") {
        coach_el.set_class_name("coach");
        for line in &m.coach {
            if let Ok(d) = doc.create_element("div") {
                d.set_text_content(Some(line));
                let _ = coach_el.append_child(&d);
            }
        }
        let _ = el.append_child(&coach_el);
    }
    if let Ok(btn_row) = doc.create_element("div") {
        btn_row.set_class_name("btn-row");
        if let Some(b) = m.button {
            if let Ok(btn) = doc.create_element("button") {
                let _ = btn.set_attribute("type", "button");
                btn.set_class_name("btn");
                let _ = btn.set_attribute("data-wait-tab", b.tab);
                if let Some(svg) = make_svg_icon(&doc, b.icon) {
                    let _ = btn.append_child(&svg);
                }
                if let Ok(sp) = doc.create_element("span") {
                    sp.set_text_content(Some(&tr.get(b.label_key)));
                    let _ = btn.append_child(&sp);
                }
                let _ = btn_row.append_child(&btn);
            }
        }
        let _ = el.append_child(&btn_row);
    }
}

/// `#deck-waiting`（`#deck-body` 首位的常驻节点）。
#[component]
pub(super) fn WaitingCard(env: DeckEnv) -> impl IntoView {
    let ctx = env.ctx;
    let tr = ctx.tr;
    let card_ref = NodeRef::<leptos::html::Div>::new();
    let on_click = move |ev: web_sys::MouseEvent| {
        use wasm_bindgen::JsCast;
        let Some(tab) = ev
            .target()
            .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
            .and_then(|el| el.closest("[data-wait-tab]").ok().flatten())
            .and_then(|btn| btn.get_attribute("data-wait-tab"))
        else {
            return;
        };
        ev.stop_propagation();
        focus_main(&tab, None);
    };
    crate::state::fx(move |_| {
        let phase = ctx.frame.overlay.with(|o| {
            o.as_ref().and_then(|o| match ctx.solo {
                None => o.phase,
                Some(PanelName::Deck) => o.solo.deck_phase,
                Some(_) => None,
            })
        });
        let model = if let Some(p) = phase {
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
            ctx.frame.lang.with(|lang| {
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
            })
        } else {
            WaitingModel::default()
        };
        if let Some(el) = card_ref.get() {
            let el: web_sys::Element = el.into();
            render_waiting_dom(&el, tr, &model);
        }
    });
    view! { <div class="waiting-card hidden" id="deck-waiting" node_ref=card_ref on:click=on_click></div> }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::tr_with;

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

    /// 等待态标题、三行教练提示与本地化场景名，不把内部场景枚举直接展示。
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

    /// 炉石未运行时状态行使用警示色档与图标，未设热键时第三行采用对应文案。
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

    /// 无卡组模型切换标题、图标和教练文案：卡组库有存货时指向工具条，否则提示去主窗粘贴卡组码。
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
    fn scene_text_hides_scenes_missing_from_the_dictionary() {
        let tr = tr_with(&[("scene.HUB", "主界面")]);
        assert_eq!(scene_text(tr, "HUB"), "主界面");
        assert_eq!(scene_text(tr, "BACON"), "");
        assert_eq!(scene_text(tr, ""), "");
        assert_eq!(scene_text(tr_with(&[]), "BACON"), "");
    }

    /// 教练行用真实中文字典说明热键控制整个悬浮层的显隐，检查实际按键插值与未设置两支；锁定提示与锁定 toast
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
