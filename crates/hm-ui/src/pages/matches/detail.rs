//! 战绩明细行（对照 `appMatches/detail.ts`；单局「留牌对比」对照 `appMatches/mulligan.ts` 的
//! `renderMatchMulligan`）：卡组名 / 赛制 / 先后手、留牌对比、时间轴 + 逐步回放、操作（导入对手卡组 /
//! 导出回放 / 逐回合复盘）、复盘区、双方出牌与笔记。
//!
//! 单局留牌对比只读宿主行上的 `mulliganView`（起手逐张留 / 换、调度时建议、是否一致、换入、一致张次都由宿主
//! 派生，WASM 批 2），前端不再现算 `mulliganDecisions`。笔记失焦保存（乐观更新 + 失败回滚 + 三态提示，
//! §5.5 / §4.1；按键代次 + 同键串行，旧回包不撤销新结果，审阅 A04）；归档行只读并说明原因（IR-E-09）。

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use hm_contract::ipc::{IpcResult, IpcSavedPath, MatchDetailReply, MatchPageRow};
use hm_contract::types::{CoinPlay, MatchMulliganViewVM, MulliganAdvice};
use leptos::prelude::*;
use leptos::task::spawn_local;
use serde::Serialize;
use wasm_bindgen::JsCast;

use super::fetch::reply;
use super::store::{self, book, sto, Detail, DetailRow, KeyArgs, NoteHint, Row};
use super::{board_replay, finish_export, replay, Env};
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
pub(super) fn note_text(key: &str, row: &MatchDetailReply) -> String {
    sto(|s| s.notes.with(|n| n.get(key).cloned()))
        .unwrap_or_else(|| row.note.clone().unwrap_or_default())
}

/// 卡组名（`displayDeckName`）：有字用原名；竞技场空名用模式名；否则不占行。
fn deck_label(tr: Tr, m: &MatchDetailReply, gt: Option<&str>) -> Option<String> {
    let name = m.deck_name.as_deref().unwrap_or_default().trim();
    if !name.is_empty() {
        return Some(name.to_owned());
    }
    is_arena_game_type(gt)
        .then(|| tr.enum_or_empty("gt", gt))
        .filter(|label| !label.is_empty())
}

/// 「标签：值」一行（`matches.detailField`，UI-16：英文半角冒号 + 空格）。
fn detail_field(tr: Tr, label: &str, value: &str) -> String {
    tr.fmt("matches.detailField", &[("label", label), ("value", value)])
}

/// 赛制行（旧记录缺赛制或未知赛制不占行）与先后手行。
fn meta_lines(tr: Tr, m: &MatchDetailReply) -> (Option<String>, Option<String>) {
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
    let on_click = move |ev: web_sys::MouseEvent| {
        if busy.get_untracked() {
            return;
        }
        let trigger = ev
            .current_target()
            .and_then(|t| t.dyn_into::<web_sys::Element>().ok());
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
            finish_export(busy, trigger);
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
fn hint_view(tr: Tr, hint: NoteHint) -> AnyView {
    match hint {
        NoteHint::None => {
            view! { <span class="match-note-hint" role="status" aria-live="polite"></span> }
                .into_any()
        }
        NoteHint::Saving => view! {
            <span class="match-note-hint info" role="status" aria-live="polite">
                {icon("i-loading", "ic sm spin")}
                <span>{tr.get("settings.saving")}</span>
            </span>
        }
        .into_any(),
        NoteHint::Saved => view! {
            <span class="match-note-hint ok" role="status" aria-live="polite">
                {icon("i-ok-f", "ic sm f")}
                <span>{tr.get("matches.noteSaved")}</span>
            </span>
        }
        .into_any(),
        // 失败必须打断读屏（§4.1「成功与失败永远不能长得一样」）
        NoteHint::Failed => view! {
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

/// 失焦保存一条笔记：乐观写进本会话的笔记表（行上的笔记标记随之更新），失败回滚并提示。代次与在途状态按记录键
/// 记在 store（[`store::NoteSlot`]），明细行重挂载不重置；同键串行——前一次在途时只记待发值，回包后合并发出。
fn save_note(key: String, value: String) {
    if let Some((gen, text)) = store::note_begin(&key, value) {
        spawn_local(send_note(key, gen, text));
    }
}

/// 发出一次 `set-match-note` 并处理回包；回包时若攒下了更新的值，接着发它（同键至多一个在途）。显示值的进退由
/// [`store::note_settle`] 按代次定：旧代次的失败不回滚较新的值，旧代次的成功也盖不过较新的值；提示只认该键最新
/// 代次的结局（1.6 s 自动收起同样按代次判）。
async fn send_note(key: String, gen: u64, text: String) {
    let mut job = (gen, text);
    let (gen, ok, latest) = loop {
        let gen = job.0;
        let args = PayloadArgs {
            payload: NotePayload {
                key: key.as_str(),
                note: job.1.as_str(),
            },
        };
        let res = reply(bridge::cmd_reply::<_, bool>("set-match-note", &args).await);
        if let Err(err) = &res {
            bridge::report_error("set-match-note", err);
        }
        let ok = matches!(res, Ok(true));
        let settled = store::note_settle(&key, gen, ok);
        if ok && settled.latest {
            sto(|s| {
                s.note_drafts.update(|drafts| {
                    if drafts.get(&key) == Some(&job.1) {
                        drafts.remove(&key);
                    }
                })
            });
            if editing_note_key().as_deref() != Some(&key) {
                store::apply_deferred_row();
                if book(|b| b.detail_dirty.remove(&key)) {
                    sto(|s| {
                        s.details.update(|details| {
                            details.remove(&key);
                        })
                    });
                }
            }
        }
        match settled.next {
            Some(next) => job = next,
            None => break (gen, ok, settled.latest),
        }
    };
    if !latest {
        return;
    }
    if !ok {
        store::set_note_hint(&key, NoteHint::Failed);
        return;
    }
    store::set_note_hint(&key, NoteHint::Saved);
    set_timeout(
        move || {
            if store::note_latest(&key) == gen {
                store::set_note_hint(&key, NoteHint::None);
            }
        },
        Duration::from_millis(NOTE_OK_HIDE_MS),
    );
}

/// 笔记栏（`.match-detail-col.match-note-wrap`）。
fn note_editor(
    tr: Tr,
    row: &MatchPageRow,
    detail: &MatchDetailReply,
    key: String,
) -> impl IntoView {
    let archived = row.archived.unwrap_or(false);
    let initial = sto(|s| s.note_drafts.with_untracked(|d| d.get(&key).cloned()))
        .unwrap_or_else(|| note_text(&key, detail));
    let draft_key = key.clone();
    let on_input = move |ev| {
        let value = event_target_value(&ev);
        sto(|s| {
            s.note_drafts.update(|drafts| {
                drafts.insert(draft_key.clone(), value);
            })
        });
    };
    let hint_key = key.clone();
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
        save_note(key.clone(), ta.value());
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
            (move || hint_view(tr, store::note_hint(&hint_key))).into_any(),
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
                on:input=on_input
                on:blur=on_blur
            ></textarea>
            {hint_part}
        </div>
    }
}

/// 新快照或脏键使明细、回放以及它们的在途回包一并失效；聚焦中的笔记延后到保存后更新。
pub(super) fn invalidate(rows: &[Row], dirty: &[String], reset: bool, editing: Option<&str>) {
    let live: HashSet<&str> = rows.iter().map(|r| r.record_key.as_str()).collect();
    let mut deferred = None;
    sto(|s| {
        s.details.update(|details| {
            details.retain(|key, detail| {
                if !live.contains(key.as_str()) {
                    return false;
                }
                if reset || dirty.contains(key) {
                    if editing == Some(key.as_str()) && matches!(detail, Detail::Ready(_)) {
                        deferred = Some(key.clone());
                    } else {
                        return false;
                    }
                }
                true
            })
        });
        s.board.update(|board| {
            if reset {
                board.retain_rows(&[]);
            } else {
                board.retain_rows(rows);
                for key in dirty {
                    board.remove(key);
                }
            }
        });
        s.steps.update(|steps| {
            steps.retain(|(key, _)| live.contains(key.as_str()) && !reset && !dirty.contains(key))
        });
    });
    book(|b| {
        b.detail_dirty.retain(|key| live.contains(key.as_str()));
        if let Some(key) = deferred {
            b.detail_dirty.insert(key);
        }
    });
    if sto(|s| {
        s.playing.with_untracked(|p| {
            p.as_ref()
                .is_some_and(|k| reset || !live.contains(k.as_str()) || dirty.contains(k))
        })
    }) {
        replay::stop_play();
    }
}

fn load_detail(key: String) {
    let needed = sto(|s| {
        s.expanded.with_untracked(|e| e.contains(&key))
            && s.rows
                .with_untracked(|rows| rows.iter().any(|r| r.record_key == key))
            && !s.details.with_untracked(|d| d.contains_key(&key))
    });
    if !needed {
        return;
    }
    let gen = book(|b| {
        b.detail_gen += 1;
        b.detail_gen
    });
    sto(|s| {
        s.details.update(|d| {
            d.insert(key.clone(), Detail::Loading { gen });
        })
    });
    spawn_local(async move {
        let result = reply(
            bridge::cmd_reply_with(
                "get-match-detail",
                &KeyArgs { key: &key },
                crate::tree_de::match_detail,
            )
            .await,
        );
        let current = sto(|s| {
            s.details.with_untracked(
                |d| matches!(d.get(&key), Some(Detail::Loading { gen: g }) if *g == gen),
            )
        });
        if !current {
            return;
        }
        let value = match result {
            Ok(detail) => {
                store::acknowledge_note(&key, detail.note.as_deref().unwrap_or_default());
                Detail::Ready(Arc::new(detail))
            }
            Err(error) => {
                bridge::report_error("get-match-detail", &error);
                Detail::Error
            }
        };
        sto(|s| {
            s.details.update(|d| {
                d.insert(key, value);
            })
        });
    });
}

/// 收起行没有重型明细；展开后按稳定键请求，并让每次打开拥有独立代次。
pub(super) fn detail_row(env: Env, row: Row, key: String) -> impl IntoView {
    let tr = env.tr;
    let read_key = key.clone();
    let detail = Memo::new(move |_| sto(|s| s.details.with(|d| d.get(&read_key).cloned())));
    let request_key = key.clone();
    Effect::new(move |_| {
        if detail.get().is_none() {
            load_detail(request_key.clone());
        }
    });
    let attr_key = row.record_key.clone();
    let content = move || match detail.get() {
        Some(Detail::Ready(data)) => {
            untrack(|| detail_body(env, row.clone(), data, key.clone())).into_any()
        }
        Some(Detail::Error) => {
            let retry_key = key.clone();
            view! { <div role="alert" class="hint err">
                {tr.get("matches.detail.failed")}
                <button type="button" class="btn secondary" on:click=move |_| {
                    sto(|s| s.details.update(|d| { d.remove(&retry_key); }));
                }>{tr.get("act.retry")}</button>
            </div> }
            .into_any()
        }
        _ => view! { <p class="hint" role="status">{tr.get("matches.detail.loading")}</p> }
            .into_any(),
    };
    view! {
        <tr class="match-detail-row" data-match-key=attr_key>
            <td colspan=move || super::table::visible_columns().to_string() class="match-detail" on:click=|ev: web_sys::MouseEvent| ev.stop_propagation()>{content}</td>
        </tr>
    }
}

fn detail_body(env: Env, row: Row, data: DetailRow, key: String) -> impl IntoView {
    let tr = env.tr;
    let m = data.as_ref();
    let deck = deck_label(tr, m, row.game_type.as_deref())
        .map(|name| view! { <div class="match-deck-name">{name}</div> });
    let (format_line, coin_line) = meta_lines(tr, m);
    let format_line = format_line.map(|text| view! { <div class="match-format-line">{text}</div> });
    let coin_line = coin_line.map(|text| view! { <div class="match-format-line">{text}</div> });
    let mulligan = data
        .mulligan_view
        .as_ref()
        .and_then(|vm| mulligan_view(tr, vm));
    let timeline = replay::timeline(tr, &data, &key);
    let import = m
        .opp_played
        .as_ref()
        .is_some_and(|p| !p.is_empty())
        .then(|| import_button(tr, key.clone()));
    let export = export_button(tr, key.clone());
    // 逐回合复盘（WP-4E / F1-10）：只有带来源键的战绩才可能存过本局 Power.log 片段
    let board_toggle = m
        .has_replay_source
        .then(|| board_replay::toggle_button(tr, key.clone()));
    let board = board_replay::section(tr, key.clone());
    let my_played = replay::played_list(tr, m.my_played.as_deref().unwrap_or_default());
    let opp_played = replay::played_list(tr, m.opp_played.as_deref().unwrap_or_default());
    let note = note_editor(tr, &row, m, key.clone());
    view! {
        <div class="match-detail-content">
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
        </div>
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
        let named = MatchDetailReply {
            deck_name: Some("  快攻  ".into()),
            ..MatchDetailReply::default()
        };
        assert_eq!(deck_label(tr, &named, None).as_deref(), Some("快攻"));
        let unnamed = MatchDetailReply::default();
        assert_eq!(
            deck_label(tr, &unnamed, Some("GT_ARENA")).as_deref(),
            Some("竞技场")
        );
        assert_eq!(deck_label(tr, &unnamed, Some("GT_RANKED")), None);
    }

    #[test]
    fn meta_lines_skip_unknown_format() {
        let tr = tr();
        let m = MatchDetailReply {
            format_type: Some("FT_WILD".into()),
            coin_play: Some(CoinPlay::Coin),
            ..MatchDetailReply::default()
        };
        let (format, coin) = meta_lines(tr, &m);
        assert_eq!(format.as_deref(), Some("赛制：狂野"));
        assert_eq!(coin.as_deref(), Some("先后手：后手"));
        let unknown = MatchDetailReply {
            format_type: Some("FT_UNKNOWN".into()),
            ..MatchDetailReply::default()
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
        let row = MatchDetailReply {
            note: Some("旧".into()),
            ..MatchDetailReply::default()
        };
        assert_eq!(note_text("detail-test-key", &row), "旧");
        sto(|s| {
            s.notes.update(|n| {
                n.insert("detail-test-key".to_owned(), "新".to_owned());
            });
        });
        assert_eq!(note_text("detail-test-key", &row), "新");
    }

    /// 同键空闲时失焦：立刻发出，返回代次。
    fn sent(slot: &mut store::NoteSlot, text: &str) -> u64 {
        store::begin_note(slot, text.to_owned())
            .expect("同键空闲时立刻发出")
            .0
    }

    /// 该键最新一次保存的结局、且没有待发值。
    fn last() -> store::NoteSettled {
        store::NoteSettled {
            latest: true,
            next: None,
        }
    }

    #[test]
    fn note_newer_success_survives_older_failure() {
        // 审阅 A04 复现：空 → A 失焦 → B 失焦（A 在途，B 待发）→ A 失败 → B 成功：始终显示 B，不回落到记录值
        let mut slot = store::NoteSlot::default();
        let a = sent(&mut slot, "A");
        assert_eq!(store::begin_note(&mut slot, "B".into()), None);
        assert_eq!(slot.shown(), Some("B"));
        let settled = store::settle_note(&mut slot, a, false);
        assert!(!settled.latest, "A 不是最新一次，不改提示");
        let (b, text) = settled.next.expect("A 回包后接着发 B");
        assert_eq!(text, "B");
        assert_eq!(slot.shown(), Some("B"));
        assert_eq!(store::settle_note(&mut slot, b, true), last());
        assert_eq!(slot.shown(), Some("B"));
        // 迟到 / 重复的旧回包原样忽略
        let stale = store::settle_note(&mut slot, a, false);
        assert_eq!(
            stale,
            store::NoteSettled {
                latest: false,
                next: None
            }
        );
        assert_eq!(slot.shown(), Some("B"));
    }

    #[test]
    fn note_older_success_does_not_override_newer_text() {
        // A 在途、B 待发时 A 成功：显示仍是 B（旧回包不改较新的内容）
        let mut slot = store::NoteSlot::default();
        let a = sent(&mut slot, "A");
        assert_eq!(store::begin_note(&mut slot, "B".into()), None);
        let settled = store::settle_note(&mut slot, a, true);
        assert!(!settled.latest);
        assert_eq!(slot.shown(), Some("B"));
        let (b, _) = settled.next.expect("接着发 B");
        assert_eq!(store::settle_note(&mut slot, b, true), last());
        assert_eq!(slot.shown(), Some("B"));
    }

    #[test]
    fn note_earlier_success_kept_when_later_fails() {
        // A 成功、B 后失败 → 显示 A
        let mut slot = store::NoteSlot::default();
        let a = sent(&mut slot, "A");
        assert_eq!(store::settle_note(&mut slot, a, true), last());
        let b = sent(&mut slot, "B");
        assert_eq!(slot.shown(), Some("B"));
        assert_eq!(store::settle_note(&mut slot, b, false), last());
        assert_eq!(slot.shown(), Some("A"));
    }

    #[test]
    fn note_three_saves_last_wins_despite_middle_failure() {
        // A 成功 → B 在途时 C 失焦 → B 失败（不是最新：不报失败、不回滚）→ C 成功：显示 C
        let mut slot = store::NoteSlot::default();
        let a = sent(&mut slot, "A");
        store::settle_note(&mut slot, a, true);
        let b = sent(&mut slot, "B");
        assert_eq!(store::begin_note(&mut slot, "C".into()), None);
        let settled = store::settle_note(&mut slot, b, false);
        assert!(!settled.latest);
        assert_eq!(slot.shown(), Some("C"));
        let (c, text) = settled.next.expect("接着发 C");
        assert_eq!(text, "C");
        assert_eq!(store::settle_note(&mut slot, c, true), last());
        assert_eq!(slot.shown(), Some("C"));
    }

    #[test]
    fn note_all_failed_falls_back_to_record() {
        let mut slot = store::NoteSlot::default();
        let a = sent(&mut slot, "A");
        assert_eq!(store::begin_note(&mut slot, "B".into()), None);
        let (b, _) = store::settle_note(&mut slot, a, false)
            .next
            .expect("接着发 B");
        assert_eq!(store::settle_note(&mut slot, b, false), last());
        assert_eq!(slot.shown(), None);
    }

    #[test]
    fn note_queue_coalesces_to_last_value() {
        // 在途期间多次失焦：只额外发一次，发的是最后的值；空闲后再失焦立刻发出
        let mut slot = store::NoteSlot::default();
        let a = sent(&mut slot, "A");
        for text in ["B", "C", "D"] {
            assert_eq!(store::begin_note(&mut slot, text.into()), None);
        }
        assert_eq!(slot.shown(), Some("D"));
        let (d, text) = store::settle_note(&mut slot, a, true)
            .next
            .expect("合并成一次");
        assert_eq!((d, text.as_str()), (slot.latest(), "D"));
        assert_eq!(store::settle_note(&mut slot, d, true), last());
        assert!(store::begin_note(&mut slot, "E".into()).is_some());
    }

    #[test]
    fn note_remount_keeps_generation_in_store() {
        // 走 store 入口（与 save_note / send_note 同一路径）：笔记栏收起再展开不带任何状态，代次与在途都在 store
        let key = "detail-note-remount";
        let row = MatchDetailReply {
            note: Some("记录".into()),
            ..MatchDetailReply::default()
        };
        let (a, _) = store::note_begin(key, "A".into()).expect("立刻发出");
        assert_eq!(store::note_hint(key), NoteHint::Saving);
        // 重挂载后再次失焦：A 仍在途 → 记作待发，代次接着涨（旧实现的组件内序号从 0 重来）
        assert_eq!(store::note_begin(key, "B".into()), None);
        assert!(store::note_latest(key) > a);
        assert_eq!(note_text(key, &row), "B");
        // 旧的 A 失败：不回滚 B、不是最新（提示仍是「保存中」），接着发 B
        let settled = store::note_settle(key, a, false);
        assert!(!settled.latest);
        assert_eq!(note_text(key, &row), "B");
        assert_eq!(store::note_hint(key), NoteHint::Saving);
        let (b, _) = settled.next.expect("接着发 B");
        // B 也失败：回到记录里的值
        assert!(store::note_settle(key, b, false).latest);
        assert_eq!(note_text(key, &row), "记录");
    }
}
