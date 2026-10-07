//! 战绩明细行（对照 `appMatches/detail.ts`；单局「留牌对比」对照 `appMatches/mulligan.ts` 的
//! `renderMatchMulligan`）：卡组名 / 赛制 / 先后手、留牌对比、时间轴 + 逐步回放、操作（导入对手卡组 /
//! 导出回放 / 逐回合复盘）、复盘区、双方出牌与笔记。
//!
//! 单局留牌对比只读宿主行上的 `mulliganView`（起手逐张留 / 换、调度时建议、是否一致、换入、一致张次都由宿主
//! 派生，WASM 批 2），前端不再现算 `mulliganDecisions`。笔记失焦保存（乐观更新 + 失败回滚 + 三态提示，
//! §5.5 / §4.1）；归档行只读并说明原因（IR-E-09）。

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use hm_contract::ipc::{IpcReply, IpcResult, IpcSavedPath, MatchPageRow};
use hm_contract::types::{CoinPlay, MatchMulliganViewVM, MatchRecord, MulliganAdvice};
use leptos::prelude::*;
use leptos::task::spawn_local;
use serde::Serialize;
use wasm_bindgen::JsCast;

use super::fetch::reply;
use super::store::{self, sto, KeyArgs, Row, TABLE_COLS};
use super::{board_replay, replay, Env};
use crate::app::is_arena_game_type;
use crate::bridge;
use crate::feedback::{toast, ToastKind};
use crate::i18n::Tr;
use crate::pages::{icon, t_enum, t_or};

/// 保存成功提示自动收起（ms）。
const NOTE_OK_HIDE_MS: u64 = 1600;

#[derive(Serialize)]
struct PayloadArgs<T> {
    payload: T,
}

/// `set-match-note` 的 `payload`。
#[derive(Serialize)]
struct NotePayload<'a> {
    key: &'a str,
    note: &'a str,
}

/// `export-match-replay` 的 `payload`（新 UI 形状 `{ key, preserveRealNames }`）。
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ReplayExport<'a> {
    key: &'a str,
    preserve_real_names: bool,
}

/// 这一行当前的笔记：本会话保存过的（乐观）优先，否则记录里的。
pub(super) fn note_text(key: &str, row: &MatchPageRow) -> String {
    sto(|s| s.notes.with(|n| n.get(key).cloned()))
        .unwrap_or_else(|| row.record.note.clone().unwrap_or_default())
}

/// 卡组名（`displayDeckName`）：有字用原名；竞技场空名用模式名；否则不占行。
fn deck_label(tr: Tr, m: &MatchRecord) -> Option<String> {
    let name = m.deck_name.as_deref().unwrap_or_default().trim();
    if !name.is_empty() {
        return Some(name.to_owned());
    }
    let gt = m.game_type.as_deref();
    is_arena_game_type(gt)
        .then(|| tr.enum_or_empty("gt", gt))
        .filter(|label| !label.is_empty())
}

/// 「标签：值」一行（`matches.detailField`，UI-16：英文半角冒号 + 空格）。
fn detail_field(tr: Tr, label: &str, value: &str) -> String {
    tr.fmt("matches.detailField", &[("label", label), ("value", value)])
}

/// 赛制行（旧记录缺赛制或未知赛制不占行）与先后手行。
fn meta_lines(tr: Tr, m: &MatchRecord) -> (Option<String>, Option<String>) {
    let format = m
        .format_type
        .as_deref()
        .filter(|f| !f.is_empty() && *f != "FT_UNKNOWN")
        .map(|f| {
            let label = t_or(tr, "matches.format", "Format".to_owned());
            detail_field(tr, &label, &t_enum(tr, "ft", Some(f)))
        });
    let coin = m.coin_play.map(|c| {
        let value = tr.get(match c {
            CoinPlay::Play => "matches.filter.play",
            CoinPlay::Coin => "matches.filter.coin",
        });
        detail_field(tr, &tr.get("matches.coinPlay"), &value)
    });
    (format, coin)
}

/// 本局留牌对比（`renderMatchMulligan`）：起手逐张「留 / 换」+ 调度时建议 + 换入；没有调度记录不占行。
fn mulligan_view(tr: Tr, vm: &MatchMulliganViewVM) -> Option<AnyView> {
    if vm.decisions.is_empty() {
        return None;
    }
    let items = vm
        .decisions
        .iter()
        .map(|d| {
            let name = if d.name.is_empty() {
                d.card_id.clone()
            } else {
                d.name.clone()
            };
            let (li_class, verdict_class, verdict_key) = if d.kept {
                ("mull-kept", "chip ok", "matches.mulligan.kept")
            } else {
                ("mull-replaced", "chip", "matches.mulligan.replaced")
            };
            let advice = d.advice.map(|a| {
                // 与建议一致 info、不一致 warn、中性（均可）不上色
                let class = match d.agree {
                    None => "chip",
                    Some(true) => "chip info",
                    Some(false) => "chip warn",
                };
                let text = tr.get(match a {
                    MulliganAdvice::Keep => "overlay.mullAdvKeep",
                    MulliganAdvice::Swap => "overlay.mullAdvSwap",
                    MulliganAdvice::Mid => "overlay.mullAdvMid",
                });
                view! { <span class=class>{text}</span> }
            });
            let verdict = tr.get(verdict_key);
            view! {
                <li class=li_class>
                    <span class="mull-card">{name}</span>
                    <span class=verdict_class>{verdict}</span>
                    {advice}
                </li>
            }
        })
        .map(IntoAny::into_any)
        .collect_view();
    let mut meta: Vec<String> = Vec::new();
    if !vm.drawn.is_empty() {
        let names = vm
            .drawn
            .iter()
            .map(|c| {
                if c.name.is_empty() {
                    c.card_id.as_str()
                } else {
                    c.name.as_str()
                }
            })
            .collect::<Vec<_>>()
            .join(" / ");
        meta.push(detail_field(tr, &tr.get("matches.mulligan.drawn"), &names));
    }
    if vm.advice_n > 0 {
        let (agree, n) = (vm.advice_agree.to_string(), vm.advice_n.to_string());
        meta.push(tr.fmt(
            "matches.mulligan.detailAdvice",
            &[("agree", agree.as_str()), ("n", n.as_str())],
        ));
    }
    let line = (!meta.is_empty()).then(|| view! { <p class="hint">{meta.join(" · ")}</p> });
    Some(
        view! {
            <div class="match-mulligan">
                <h3>{tr.get("matches.mulligan.detailTitle")}</h3>
                <ul class="match-mulligan-list">{items}</ul>
                {line}
            </div>
        }
        .into_any(),
    )
}

/// 导入对手卡组按钮的三态（成功换 `i-ok-f` + 文案，失败摘图标换失败文案）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ImportState {
    Idle,
    Done,
    Failed,
}

/// 「导入对手卡组」（只给有对手出牌记录的行；宿主到归档里也找得到这一条，IR-E-09）。
fn import_button(tr: Tr, key: String) -> impl IntoView {
    let busy = RwSignal::new(false);
    let state = RwSignal::new(ImportState::Idle);
    let on_click = move |_| {
        if busy.get_untracked() {
            return;
        }
        busy.set(true);
        let key = key.clone();
        spawn_local(async move {
            let res = bridge::cmd::<_, IpcResult>(
                "import-opp-from-match",
                &KeyArgs { key: key.as_str() },
            )
            .await;
            let dict = tr.now();
            match res {
                Ok(r) if r.ok => {
                    state.set(ImportState::Done);
                    toast(ToastKind::Ok, dict.text("toast.imported"));
                }
                other => {
                    if let Err(err) = &other {
                        bridge::report_error("import-opp-from-match", err);
                    }
                    state.set(ImportState::Failed);
                    toast(ToastKind::Err, dict.text("matches.importOppFail"));
                }
            }
            busy.set(false);
        });
    };
    let label = move || {
        tr.get(match state.get() {
            ImportState::Idle => "matches.importOppDeck",
            ImportState::Done => "matches.importOppOk",
            ImportState::Failed => "matches.importOppFail",
        })
    };
    view! {
        <button
            type="button"
            class="btn secondary"
            class:is-loading=move || busy.get()
            disabled=move || busy.get()
            on:click=on_click
        >
            {move || (state.get() == ImportState::Done).then(|| icon("i-ok-f", "ic f"))}
            <span>{label}</span>
        </button>
    }
}

/// 「导出回放」：成功 / 取消 / 失败都给反馈（R-07），按钮只进 loading 态（§4.3）。
fn export_button(tr: Tr, key: String) -> impl IntoView {
    let busy = RwSignal::new(false);
    let on_click = move |_| {
        if busy.get_untracked() {
            return;
        }
        busy.set(true);
        let key = key.clone();
        let preserve = sto(|s| s.preserve_names.get_untracked());
        spawn_local(async move {
            let args = PayloadArgs {
                payload: ReplayExport {
                    key: key.as_str(),
                    preserve_real_names: preserve,
                },
            };
            let res = bridge::cmd::<_, IpcSavedPath>("export-match-replay", &args).await;
            let dict = tr.now();
            match res {
                Ok(r) if r.ok => toast(ToastKind::Ok, dict.text("matches.exportReplayOk")),
                Ok(r) if r.error.as_deref() == Some("cancel") => {
                    toast(ToastKind::Info, dict.text("matches.exportReplayCancel"));
                }
                Ok(_) => toast(ToastKind::Err, dict.text("matches.exportReplayFail")),
                Err(err) => {
                    bridge::report_error("export-match-replay", &err);
                    toast(ToastKind::Err, dict.text("matches.exportReplayFail"));
                }
            }
            busy.set(false);
        });
    };
    view! {
        <button
            type="button"
            class="btn secondary"
            class:is-loading=move || busy.get()
            disabled=move || busy.get()
            on:click=on_click
        >
            {icon("i-download", "ic")}
            <span>{tr.get("matches.exportReplay")}</span>
        </button>
    }
}

/// 笔记保存提示（`setNoteHint`）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hint {
    None,
    Saving,
    Saved,
    Failed,
}

fn hint_view(tr: Tr, hint: Hint) -> AnyView {
    match hint {
        Hint::None => {
            view! { <span class="match-note-hint" role="status" aria-live="polite"></span> }
                .into_any()
        }
        Hint::Saving => view! {
            <span class="match-note-hint info" role="status" aria-live="polite">
                {icon("i-loading", "ic sm spin")}
                <span>{tr.get("settings.saving")}</span>
            </span>
        }
        .into_any(),
        Hint::Saved => view! {
            <span class="match-note-hint ok" role="status" aria-live="polite">
                {icon("i-ok-f", "ic sm f")}
                <span>{tr.get("matches.noteSaved")}</span>
            </span>
        }
        .into_any(),
        // 失败必须打断读屏（§4.1「成功与失败永远不能长得一样」）
        Hint::Failed => view! {
            <span class="match-note-hint err" role="alert" aria-live="assertive">
                {icon("i-err-f", "ic sm f")}
                <span>{tr.get("matches.noteSaveFailed")}</span>
            </span>
        }
        .into_any(),
    }
}

/// 正在编辑笔记的那一行的记录键：焦点在某行明细的 `textarea.match-note` 里（TS `matchNoteEditing`）。首页刷新据此
/// 跳过那一行的重建（NEW-hmui-b2-06）。
pub(super) fn editing_note_key() -> Option<String> {
    let active = web_sys::window()?.document()?.active_element()?;
    if active.tag_name() != "TEXTAREA" || !active.class_list().contains("match-note") {
        return None;
    }
    active
        .closest("tr[data-match-key]")
        .ok()
        .flatten()?
        .get_attribute("data-match-key")
}

/// 失焦保存一条笔记：乐观写进本会话的笔记表（行上的笔记标记随之更新），失败回滚并提示；连续两次失焦时
/// 旧的结果不许覆盖新的提示（提示序号，1.6 s 自动收起也按序号判）。
fn save_note(key: String, value: String, hint: RwSignal<Hint>, seq: Rc<Cell<u64>>) {
    let mine = seq.get() + 1;
    seq.set(mine);
    hint.set(Hint::Saving);
    let prev = sto(|s| s.notes.with_untracked(|n| n.get(&key).cloned()));
    sto(|s| {
        s.notes.update(|n| {
            n.insert(key.clone(), value.clone());
        });
    });
    spawn_local(async move {
        let args = PayloadArgs {
            payload: NotePayload {
                key: key.as_str(),
                note: value.as_str(),
            },
        };
        let res = reply(bridge::cmd::<_, IpcReply<bool>>("set-match-note", &args).await);
        if !matches!(res, Ok(true)) {
            if let Err(err) = &res {
                bridge::report_error("set-match-note", err);
            }
            sto(|s| {
                s.notes.update(|n| match prev {
                    Some(p) => {
                        n.insert(key, p);
                    }
                    None => {
                        n.remove(&key);
                    }
                });
            });
            if seq.get() == mine {
                hint.set(Hint::Failed);
            }
            return;
        }
        // 编辑期间被跳过的重建在此兜底补上（TS 保存成功后 `renderMatches()`；失败不换，保留「保存失败」提示）
        store::apply_deferred_row();
        if seq.get() != mine {
            return;
        }
        hint.set(Hint::Saved);
        set_timeout(
            move || {
                if seq.get() == mine {
                    hint.set(Hint::None);
                }
            },
            Duration::from_millis(NOTE_OK_HIDE_MS),
        );
    });
}

/// 笔记栏（`.match-detail-col.match-note-wrap`）。
fn note_editor(tr: Tr, row: &MatchPageRow, key: String) -> impl IntoView {
    let archived = row.archived.unwrap_or(false);
    let initial = note_text(&key, row);
    let hint = RwSignal::new(Hint::None);
    let seq = Rc::new(Cell::new(0_u64));
    let on_blur = move |ev: web_sys::FocusEvent| {
        if archived {
            return;
        }
        let Some(ta) = ev
            .target()
            .and_then(|t| t.dyn_into::<web_sys::HtmlTextAreaElement>().ok())
        else {
            return;
        };
        save_note(key.clone(), ta.value(), hint, Rc::clone(&seq));
    };
    // IR-E-09：归档是只追加的文件，笔记写不进去——只读并说明原因（不挂保存）
    let (placeholder, hint_part) = if archived {
        (
            String::new(),
            view! {
                <span class="match-note-hint info" role="status" aria-live="polite">
                    {tr.get("matches.noteArchivedReadonly")}
                </span>
            }
            .into_any(),
        )
    } else {
        (
            tr.get("matches.notePlaceholder"),
            (move || hint_view(tr, hint.get())).into_any(),
        )
    };
    view! {
        <div class="match-detail-col match-note-wrap">
            <h3>{tr.get("matches.note")}</h3>
            <textarea
                class="match-note"
                rows="4"
                placeholder=placeholder
                readonly=archived
                prop:value=initial
                on:blur=on_blur
            ></textarea>
            {hint_part}
        </div>
    }
}

/// 一行对局的展开明细（`tr.match-detail-row`，紧跟在对局行之后、同 `data-match-key`）。
pub(super) fn detail_row(env: Env, row: Row, key: String) -> impl IntoView {
    let tr = env.tr;
    let m = &row.record;
    let deck = deck_label(tr, m).map(|name| view! { <div class="match-deck-name">{name}</div> });
    let (format_line, coin_line) = meta_lines(tr, m);
    let format_line = format_line.map(|text| view! { <div class="match-format-line">{text}</div> });
    let coin_line = coin_line.map(|text| view! { <div class="match-format-line">{text}</div> });
    let mulligan = row
        .mulligan_view
        .as_ref()
        .and_then(|vm| mulligan_view(tr, vm));
    let timeline = replay::timeline(tr, &row, &key);
    let import = m
        .opp_played
        .as_ref()
        .is_some_and(|p| !p.is_empty())
        .then(|| import_button(tr, key.clone()));
    let export = export_button(tr, key.clone());
    // 逐回合复盘（WP-4E / F1-10）：只有带来源键的战绩才可能存过本局 Power.log 片段
    let board_toggle = m
        .source_key
        .is_some()
        .then(|| board_replay::toggle_button(tr, key.clone()));
    let board = board_replay::section(tr, key.clone());
    let my_played = replay::played_list(tr, m.my_played.as_deref().unwrap_or_default());
    let opp_played = replay::played_list(tr, m.opp_played.as_deref().unwrap_or_default());
    let note = note_editor(tr, &row, key.clone());
    view! {
        <tr class="match-detail-row" data-match-key=key>
            // 明细内点击不触发行折叠
            <td
                colspan=TABLE_COLS
                class="match-detail"
                on:click=|ev: web_sys::MouseEvent| ev.stop_propagation()
            >
                {deck}
                {format_line}
                {coin_line}
                {mulligan}
                {timeline}
                <div class="btn-row">{import}{export}{board_toggle}</div>
                {board}
                <div class="match-detail-grid">
                    <div class="match-detail-col match-played-col">
                        <h3>{tr.get("matches.myPlayed")}</h3>
                        {my_played}
                    </div>
                    <div class="match-detail-col match-played-col">
                        <h3>{tr.get("matches.oppPlayed")}</h3>
                        {opp_played}
                    </div>
                    {note}
                </div>
            </td>
        </tr>
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use hm_contract::types::{MatchMulliganCard, MulliganDecisionVM};

    use super::*;
    use crate::i18n::I18n;

    fn tr() -> Tr {
        let tr = Tr::default();
        let dict: HashMap<String, String> = [
            ("matches.detailField", "{label}：{value}"),
            ("matches.format", "赛制"),
            ("ft.FT_WILD", "狂野"),
            ("matches.coinPlay", "先后手"),
            ("matches.filter.coin", "后手"),
            ("gt.GT_ARENA", "竞技场"),
        ]
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect();
        tr.set(I18n::new("zh-CN".to_owned(), dict));
        tr
    }

    #[test]
    fn deck_label_follows_display_deck_name() {
        let tr = tr();
        let named = MatchRecord {
            deck_name: Some("  快攻  ".into()),
            ..MatchRecord::default()
        };
        assert_eq!(deck_label(tr, &named).as_deref(), Some("快攻"));
        let arena = MatchRecord {
            game_type: Some("GT_ARENA".into()),
            ..MatchRecord::default()
        };
        assert_eq!(deck_label(tr, &arena).as_deref(), Some("竞技场"));
        let ranked = MatchRecord {
            game_type: Some("GT_RANKED".into()),
            ..MatchRecord::default()
        };
        assert_eq!(deck_label(tr, &ranked), None, "无名字且非竞技场不占行");
    }

    #[test]
    fn meta_lines_skip_unknown_format() {
        let tr = tr();
        let m = MatchRecord {
            format_type: Some("FT_WILD".into()),
            coin_play: Some(CoinPlay::Coin),
            ..MatchRecord::default()
        };
        let (format, coin) = meta_lines(tr, &m);
        assert_eq!(format.as_deref(), Some("赛制：狂野"));
        assert_eq!(coin.as_deref(), Some("先后手：后手"));
        let unknown = MatchRecord {
            format_type: Some("FT_UNKNOWN".into()),
            ..MatchRecord::default()
        };
        assert_eq!(meta_lines(tr, &unknown), (None, None));
    }

    #[test]
    fn mulligan_view_needs_decisions() {
        let tr = tr();
        assert!(mulligan_view(tr, &MatchMulliganViewVM::default()).is_none());
        let vm = MatchMulliganViewVM {
            decisions: vec![MulliganDecisionVM {
                card_id: "A".into(),
                kept: true,
                ..MulliganDecisionVM::default()
            }],
            drawn: vec![MatchMulliganCard::default()],
            ..MatchMulliganViewVM::default()
        };
        assert!(mulligan_view(tr, &vm).is_some());
    }

    #[test]
    fn note_text_prefers_session_override() {
        let row = MatchPageRow {
            record: MatchRecord {
                note: Some("旧".into()),
                ..MatchRecord::default()
            },
            ..MatchPageRow::default()
        };
        assert_eq!(note_text("detail-test-key", &row), "旧");
        sto(|s| {
            s.notes.update(|n| {
                n.insert("detail-test-key".to_owned(), "新".to_owned());
            });
        });
        assert_eq!(note_text("detail-test-key", &row), "新");
    }
}
