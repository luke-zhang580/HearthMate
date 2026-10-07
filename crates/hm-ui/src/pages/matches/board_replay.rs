//! 明细行的「逐回合复盘」（WP-4E / F1-10；对照 `appMatches/boardReplay.ts`）。
//!
//! 数据来自宿主 `get-match-replay`：对局结束时本机保存的 Power.log 片段经 hm-core 重放出的逐回合快照
//! （双方生命 / 手牌 / 牌库 / 法力 / 场面 / 本回合打出；战棋是每轮的生命 / 酒馆等级 / 名次 / 阵容）与文字
//! 战报。这里只渲染，不做推断。状态按战绩键存在页内状态（[`Board`]），明细行重建时原样恢复（加载中 / 失败 /
//! 当前回合）；收起后才到的回包丢弃。

use std::sync::Arc;

use hm_contract::ipc::{IpcReply, MatchReplayReply};
use hm_contract::types::{MatchReplayVM, MatchSide, ReplayCardVM, ReplaySideVM, ReplayTurnVM};
use leptos::prelude::*;
use leptos::task::spawn_local;

use super::store::{sto, Board, KeyArgs};
use crate::bridge;
use crate::i18n::Tr;
use crate::pages::icon;

/* ───────────────────────── 纯函数：文案 ───────────────────────── */

/// 快照下拉里的回合名：构筑「第 n 回合 · 我方 / 对手」，战棋「第 n 轮」（`replayTurnLabel`）。
fn turn_label(tr: Tr, turn: &ReplayTurnVM) -> String {
    let round = turn.round.to_string();
    let key = if turn.bg.is_some() {
        "matches.replayReport.bgRound"
    } else if turn.side == MatchSide::Me {
        "matches.replayReport.turnMe"
    } else {
        "matches.replayReport.turnOpp"
    };
    tr.fmt(key, &[("round", round.as_str())])
}

/// 数值缺省显示 `?`（与文字战报同口径）。
fn num(v: Option<i64>) -> String {
    v.map_or_else(|| "?".to_owned(), |n| n.to_string())
}

/// 英雄生命：`24`，有护甲 `24+3`（`replayHeroText`）。
fn hero_text(side: &ReplaySideVM) -> String {
    match (side.hero_hp, side.hero_armor) {
        (None, _) => "?".to_owned(),
        (Some(hp), Some(armor)) if armor > 0 => format!("{hp}+{armor}"),
        (Some(hp), _) => hp.to_string(),
    }
}

/// 一张牌：名字，随从带身材 `名字 3/2`（`replayCardText`）。
fn card_text(card: &ReplayCardVM) -> String {
    let name = if card.name.is_empty() {
        &card.card_id
    } else {
        &card.name
    };
    match (card.atk, card.health) {
        (Some(atk), Some(health)) => format!("{name} {atk}/{health}"),
        _ => name.clone(),
    }
}

fn error_text(tr: Tr, error: &str) -> String {
    tr.get(match error {
        "notfound" => "matches.boardReplay.notFound",
        "corrupt" => "matches.boardReplay.corrupt",
        _ => "matches.boardReplay.failed",
    })
}

/* ───────────────────────── 状态 ───────────────────────── */

/// 展开 / 收起复盘区；展开时向宿主要一次重放结果（`toggleBoardReplay`）。
fn toggle(key: String) {
    let open = sto(|s| s.board.with_untracked(|b| b.contains_key(&key)));
    if open {
        sto(|s| {
            s.board.update(|b| {
                b.remove(&key);
            });
        });
        return;
    }
    sto(|s| {
        s.board.update(|b| {
            b.insert(key.clone(), Board::Loading);
        });
    });
    spawn_local(async move {
        let res = bridge::cmd::<_, IpcReply<MatchReplayReply>>(
            "get-match-replay",
            &KeyArgs { key: key.as_str() },
        )
        .await;
        let next = match res {
            Ok(IpcReply::Data(reply)) => Board::Ready {
                vm: Arc::new(reply.replay),
                index: 0,
            },
            Ok(IpcReply::Failed(envelope)) => {
                Board::Error(envelope.error.unwrap_or_else(|| "failed".to_owned()))
            }
            Err(err) => {
                bridge::report_error("get-match-replay", &err);
                Board::Error("failed".to_owned())
            }
        };
        // 收起后才到的结果丢弃
        sto(|s| {
            s.board.update(|b| {
                if let Some(slot) = b.get_mut(&key) {
                    *slot = next;
                }
            });
        });
    });
}

/// 跳到第 `index` 个快照（越界夹住，`setBoardReplayTurn`）。
fn set_turn(key: &str, index: i64) {
    sto(|s| {
        s.board.update(|b| {
            if let Some(Board::Ready { vm, index: cur }) = b.get_mut(key) {
                let last = vm.turns.len().saturating_sub(1);
                *cur = usize::try_from(index.max(0)).map_or(0, |i| i.min(last));
            }
        });
    });
}

/* ───────────────────────── 视图 ───────────────────────── */

fn card_list(tr: Tr, title: String, cards: &[ReplayCardVM]) -> AnyView {
    let body = if cards.is_empty() {
        view! { <div class="hint">{tr.get("matches.replayReport.boardEmpty")}</div> }.into_any()
    } else {
        let items = cards
            .iter()
            .map(|c| view! { <li>{card_text(c)}</li> })
            .map(IntoAny::into_any)
            .collect_view();
        view! { <ul>{items}</ul> }.into_any()
    };
    view! {
        <div class="match-board-replay-cards">
            <div class="hint">{title}</div>
            {body}
        </div>
    }
    .into_any()
}

fn side_view(tr: Tr, title: String, side: &ReplaySideVM) -> impl IntoView {
    let (hp, hand, deck, mana) = (
        hero_text(side),
        side.hand.to_string(),
        side.deck.to_string(),
        num(side.mana_max),
    );
    let stats = tr.fmt(
        "matches.boardReplay.stats",
        &[
            ("hp", hp.as_str()),
            ("hand", hand.as_str()),
            ("deck", deck.as_str()),
            ("mana", mana.as_str()),
        ],
    );
    let board = card_list(tr, tr.get("matches.boardReplay.board"), &side.board);
    let played = (!side.played.is_empty())
        .then(|| card_list(tr, tr.get("matches.boardReplay.played"), &side.played));
    view! {
        <div class="match-board-replay-side">
            <h4>{title}</h4>
            <p class="match-board-replay-stat">{stats}</p>
            {board}
            {played}
        </div>
    }
}

/// 一个快照：构筑两列（我方 / 对手），战棋一列（我方）（`renderTurn`）。
fn turn_view(tr: Tr, turn: &ReplayTurnVM) -> AnyView {
    if let Some(bg) = &turn.bg {
        let (hp, tier, place) = (num(bg.health), num(bg.tech_level), num(bg.place));
        let vitals = tr.fmt(
            "matches.replayReport.bgVitals",
            &[
                ("hp", hp.as_str()),
                ("tier", tier.as_str()),
                ("place", place.as_str()),
            ],
        );
        let vs = bg.opponent.as_ref().map(|name| {
            let text = tr.fmt("matches.replayReport.bgVs", &[("name", name.as_str())]);
            view! { <p class="match-board-replay-stat">{text}</p> }
        });
        let warband = card_list(tr, tr.get("matches.boardReplay.warband"), &bg.board);
        return view! {
            <div class="match-board-replay-grid">
                <div class="match-board-replay-side">
                    <h4>{tr.get("matches.replayMine")}</h4>
                    <p class="match-board-replay-stat">{vitals}</p>
                    {vs}
                    {warband}
                </div>
            </div>
        }
        .into_any();
    }
    let mine = side_view(tr, tr.get("matches.replayMine"), &turn.me);
    let opp = side_view(tr, tr.get("matches.replayOpp"), &turn.opp);
    view! {
        <div class="match-board-replay-grid">
            {mine}
            {opp}
        </div>
    }
    .into_any()
}

/// 就绪态：快照切换条 + 当前快照 + 截断说明 + 文字战报（`renderReady`）。
fn ready_view(tr: Tr, key: &str, vm: &MatchReplayVM, index: usize) -> impl IntoView {
    let turns = &vm.turns;
    let nav = turns.last().map(|_| {
        let last = turns.len() - 1;
        let cur = index.min(last);
        let cur_i = cur as i64;
        let (prev_disabled, next_disabled) = (cur == 0, cur >= last);
        let (k_prev, k_next, k_jump) = (key.to_owned(), key.to_owned(), key.to_owned());
        let options = turns
            .iter()
            .enumerate()
            .map(|(i, t)| {
                let label = turn_label(tr, t);
                let picked = i == cur;
                view! { <option value=i.to_string() selected=picked>{label}</option> }
            })
            .map(IntoAny::into_any)
            .collect_view();
        let on_jump = move |ev: web_sys::Event| {
            let value = event_target::<web_sys::HtmlSelectElement>(&ev).value();
            if let Ok(i) = value.parse::<i64>() {
                set_turn(&k_jump, i);
            }
        };
        let snapshot = turns.get(cur).map(|t| turn_view(tr, t));
        view! {
            <div class="match-replay-bar">
                <button
                    type="button"
                    class="btn secondary"
                    data-board-replay="prev"
                    disabled=prev_disabled
                    on:click=move |_| set_turn(&k_prev, cur_i - 1)
                >
                    {icon("i-chevron-left", "ic")}
                    <span>{tr.get("matches.replayPrev")}</span>
                </button>
                <select
                    data-board-replay="jump"
                    aria-label=tr.get("matches.replayTurn")
                    on:change=on_jump
                >
                    {options}
                </select>
                <button
                    type="button"
                    class="btn secondary"
                    data-board-replay="next"
                    disabled=next_disabled
                    on:click=move |_| set_turn(&k_next, cur_i + 1)
                >
                    {icon("i-chevron-right", "ic")}
                    <span>{tr.get("matches.replayNext")}</span>
                </button>
            </div>
            {snapshot}
        }
    });
    let truncated = vm
        .truncated
        .unwrap_or(false)
        .then(|| view! { <p class="hint">{tr.get("matches.replayReport.truncated")}</p> });
    let report = vm.report.join("\n");
    view! {
        {nav}
        {truncated}
        <h4>{tr.get("matches.boardReplay.report")}</h4>
        <pre class="match-replay-report">{report}</pre>
    }
}

fn section_view(tr: Tr, key: &str, state: Board) -> AnyView {
    let body = match state {
        Board::Loading => view! {
            <p class="hint" role="status">{tr.get("matches.boardReplay.loading")}</p>
        }
        .into_any(),
        Board::Error(code) => view! {
            <p class="hint err" role="alert">{error_text(tr, &code)}</p>
        }
        .into_any(),
        Board::Ready { vm, index } => ready_view(tr, key, &vm, index).into_any(),
    };
    view! {
        <div class="match-board-replay" data-board-replay-key=key.to_owned()>
            <h3>{tr.get("matches.boardReplay.title")}</h3>
            <p class="hint">{tr.get("matches.boardReplay.source")}</p>
            {body}
        </div>
    }
    .into_any()
}

/// 复盘区（展开时；收起时不占位）：状态一变整块重建（TS 的 `rerender` 只替换这一块）。
pub(super) fn section(tr: Tr, key: String) -> impl IntoView {
    let k_state = key.clone();
    let state = Memo::new(move |_| sto(|s| s.board.with(|b| b.get(&k_state).cloned())));
    move || state.get().map(|st| untrack(|| section_view(tr, &key, st)))
}

/// 操作区的开合按钮（只给带来源键的战绩；沙漏图标与「逐条显示出牌」的 ▷ 区分，IR2-E-34）。
pub(super) fn toggle_button(tr: Tr, key: String) -> impl IntoView {
    let k_open = key.clone();
    let open = Memo::new(move |_| sto(|s| s.board.with(|b| b.contains_key(&k_open))));
    view! {
        <button
            type="button"
            class="btn secondary"
            data-board-replay-toggle="1"
            aria-expanded=move || if open.get() { "true" } else { "false" }
            on:click=move |_| toggle(key.clone())
        >
            {icon("i-hourglass", "ic")}
            <span>
                {move || {
                    tr.get(
                        if open.get() {
                            "matches.boardReplay.close"
                        } else {
                            "matches.boardReplay.open"
                        },
                    )
                }}
            </span>
        </button>
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;
    use crate::i18n::I18n;

    #[test]
    fn replay_texts_match_ts() {
        let side = ReplaySideVM {
            hero_hp: Some(24),
            hero_armor: Some(3),
            ..ReplaySideVM::default()
        };
        assert_eq!(hero_text(&side), "24+3");
        assert_eq!(
            hero_text(&ReplaySideVM {
                hero_hp: Some(30),
                hero_armor: Some(0),
                ..ReplaySideVM::default()
            }),
            "30"
        );
        assert_eq!(hero_text(&ReplaySideVM::default()), "?");
        let minion = ReplayCardVM {
            card_id: "CS2_120".into(),
            name: "河爪鳄鱼".into(),
            atk: Some(2),
            health: Some(3),
        };
        assert_eq!(card_text(&minion), "河爪鳄鱼 2/3");
        let spell = ReplayCardVM {
            card_id: "CS2_029".into(),
            ..ReplayCardVM::default()
        };
        assert_eq!(card_text(&spell), "CS2_029", "无名字回卡 id");
        assert_eq!(num(None), "?");
    }

    #[test]
    fn turn_labels_and_errors() {
        let tr = Tr::default();
        let dict: HashMap<String, String> = [
            ("matches.replayReport.turnOpp", "第 {round} 回合 · 对手"),
            ("matches.replayReport.bgRound", "第 {round} 轮"),
            ("matches.boardReplay.failed", "读取失败"),
        ]
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect();
        tr.set(I18n::new("zh-CN".to_owned(), dict));
        let turn = ReplayTurnVM {
            round: 3,
            side: MatchSide::Opp,
            ..ReplayTurnVM::default()
        };
        assert_eq!(turn_label(tr, &turn), "第 3 回合 · 对手");
        let bg = ReplayTurnVM {
            round: 5,
            bg: Some(hm_contract::types::ReplayBgVM::default()),
            ..ReplayTurnVM::default()
        };
        assert_eq!(turn_label(tr, &bg), "第 5 轮");
        assert_eq!(error_text(tr, "io"), "读取失败");
    }
}
