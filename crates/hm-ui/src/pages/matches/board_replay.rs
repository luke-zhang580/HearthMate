//! 明细行的「逐回合复盘」（WP-4E / F1-10；对照 `appMatches/boardReplay.ts`）。
//!
//! 数据来自宿主 `get-match-replay`：对局结束时本机保存的 Power.log 片段经 hm-core 重放出的逐回合快照
//! （双方生命 / 手牌 / 牌库 / 法力 / 场面 / 本回合打出；战棋是每轮的生命 / 酒馆等级 / 名次 / 阵容）与文字
//! 战报。这里只渲染，不做推断。状态按战绩键存在页内状态（[`Board`]），明细行重建时原样恢复（加载中 / 失败 /
//! 当前回合）；回包只落进同一次打开的槽位，收起后、或收起又重开后才到的旧回包一律丢弃（审阅 A06）。

use std::sync::Arc;

use hm_contract::ipc::IpcReply;
use hm_contract::types::{
    MatchReplayVM, MatchSide, ReplayBgVM, ReplayCardVM, ReplaySideVM, ReplayTurnVM,
};
use leptos::prelude::*;
use leptos::task::spawn_local;

use super::store::{book, sto, Board, BoardCache, BoardGuard, KeyArgs};
use crate::app::AppCtx;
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

/// 英雄生命：`24`，有护甲 `24+3`（`replayHeroText`）；生命未知时 `None`。
fn hero_text(side: &ReplaySideVM) -> Option<String> {
    let hp = side.hero_hp?;
    Some(match side.hero_armor {
        Some(armor) if armor > 0 => format!("{hp}+{armor}"),
        _ => hp.to_string(),
    })
}

/// 一方状态行：生命 / 手牌 / 牌库 / 法力逐项写，缺值的那项整段不写（同战棋状态行）。
fn side_stats(tr: Tr, side: &ReplaySideVM) -> String {
    [
        (hero_text(side), "matches.boardReplay.hp"),
        (Some(side.hand.to_string()), "matches.boardReplay.hand"),
        (Some(side.deck.to_string()), "matches.boardReplay.deck"),
        (
            side.mana_max.map(|n| n.to_string()),
            "matches.boardReplay.mana",
        ),
    ]
    .into_iter()
    .filter_map(|(v, key)| v.map(|n| tr.fmt(key, &[("n", n.as_str())])))
    .collect::<Vec<_>>()
    .join(&tr.get("matches.replayReport.sep"))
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
        "busy" => "matches.boardReplay.busy",
        _ => "matches.boardReplay.failed",
    })
}

/* ───────────────────────── 状态 ───────────────────────── */

/// 开合一格（[`toggle`] 的状态部分）：开着就收起、返回 `None`；没开就以新代次占位 `Loading`（顺带按上限回收
/// 别的格）、返回代次。
fn toggle_slot(board: &mut BoardCache, key: &str, guard: &BoardGuard) -> Option<u64> {
    if board.remove(key) {
        None
    } else {
        Some(board.open(key, guard))
    }
}

/// 当前的回收保护名单：展开中的行；正在自动播放 / 方向键焦点的行（审阅 A07）。
fn guard() -> BoardGuard {
    let (expanded, playing) = sto(|s| (s.expanded.get_untracked(), s.playing.get_untracked()));
    let focus = book(|b| b.replay_focus.clone());
    let pinned = playing
        .into_iter()
        .chain((!focus.is_empty()).then_some(focus))
        .collect();
    BoardGuard { expanded, pinned }
}

/// 按上限回收复盘缓存（行折叠后调；没删就不通知）。
pub(super) fn trim_cache() {
    let guard = guard();
    sto(|s| s.board.maybe_update(|b| b.trim(&guard)));
}

/// 进页时挂上（[`super::MatchesPage`]）：语言或已发布卡库变化就清空复盘缓存，旧回包随代次失效。
/// 不在本页期间换过数据，进页第一次运行即补上。没有帧 / 帧里没语言时不动。
pub(super) fn install(ctx: AppCtx) {
    let source = Memo::new(move |_| {
        ctx.state.with(|s| {
            s.as_ref()
                .filter(|s| !s.lang.is_empty())
                .map(|s| (s.lang.clone(), s.cards_db.revision))
        })
    });
    Effect::new(move |_| {
        if let Some((lang, revision)) = source.get() {
            sto(|s| s.board.maybe_update(|b| b.sync_source(&lang, revision)));
        }
    });
}

/// 展开 / 收起复盘区；展开时向宿主要一次重放结果（`toggleBoardReplay`）。
fn toggle(key: String) {
    let guard = guard();
    let Some(gen) = sto(|s| s.board.try_update(|b| toggle_slot(b, &key, &guard))).flatten() else {
        return;
    };
    load(key, gen);
}

/// 失败区原地重试：新代次替换错误槽，不必先收起复盘。
fn retry(key: String) {
    let guard = guard();
    let Some(gen) = sto(|s| {
        s.board.try_update(|b| {
            matches!(b.get(&key), Some(Board::Error(_))).then(|| b.open(&key, &guard))
        })
    })
    .flatten() else {
        return;
    };
    load(key, gen);
}

fn load(key: String, gen: u64) {
    spawn_local(async move {
        let res = bridge::cmd_reply_with(
            "get-match-replay",
            &KeyArgs { key: key.as_str() },
            crate::tree_de::match_replay,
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
        // 只认这次打开的代次：收起后、或收起又重开后才到的旧结果丢弃（审阅 A06）
        sto(|s| s.board.maybe_update(|b| b.land(&key, gen, next)));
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
    let stats = side_stats(tr, side);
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

/// 战棋状态行：生命 / 酒馆等级 / 排名逐项写，缺值的那项整段不写（与宿主文字战报同一组分项键）。
fn bg_vitals(tr: Tr, bg: &ReplayBgVM) -> String {
    [
        (bg.health, "matches.replayReport.bgHp", "hp"),
        (bg.tech_level, "matches.replayReport.bgTier", "tier"),
        (bg.place, "matches.replayReport.bgRank", "place"),
    ]
    .into_iter()
    .filter_map(|(v, key, var)| v.map(|n| tr.fmt(key, &[(var, n.to_string().as_str())])))
    .collect::<Vec<_>>()
    .join(&tr.get("matches.replayReport.sep"))
}

/// 一个快照：构筑两列（我方 / 对手），战棋一列（我方）（`renderTurn`）。
fn turn_view(tr: Tr, turn: &ReplayTurnVM) -> AnyView {
    if let Some(bg) = &turn.bg {
        let vitals = bg_vitals(tr, bg);
        let vitals =
            (!vitals.is_empty()).then(|| view! { <p class="match-board-replay-stat">{vitals}</p> });
        let vs = bg.opponent.as_ref().map(|name| {
            let text = tr.fmt("matches.replayReport.bgVs", &[("name", name.as_str())]);
            view! { <p class="match-board-replay-stat">{text}</p> }
        });
        let warband = card_list(tr, tr.get("matches.boardReplay.warband"), &bg.board);
        return view! {
            <div class="match-board-replay-grid">
                <div class="match-board-replay-side">
                    <h4>{tr.get("matches.replayMine")}</h4>
                    {vitals}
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
    let turns_capped = vm
        .turns_capped
        .unwrap_or(false)
        .then(|| view! { <p class="hint">{tr.get("matches.boardReplay.turnsCapped")}</p> });
    let report = vm.report.join("\n");
    view! {
        {nav}
        {truncated}
        {turns_capped}
        <h4>{tr.get("matches.boardReplay.report")}</h4>
        <pre class="match-replay-report">{report}</pre>
    }
}

fn section_view(tr: Tr, key: &str, state: Board) -> AnyView {
    let body = match state {
        Board::Loading { .. } => view! {
            <p class="hint" role="status">{tr.get("matches.boardReplay.loading")}</p>
        }
        .into_any(),
        Board::Error(code) => {
            let key = key.to_owned();
            view! {
                <p class="hint err" role="alert">{error_text(tr, &code)}</p>
                <button type="button" class="btn secondary" data-board-replay-retry="1"
                    on:click=move |_| retry(key.clone())>{tr.get("act.retry")}</button>
            }
            .into_any()
        }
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
        assert_eq!(hero_text(&side).as_deref(), Some("24+3"));
        assert_eq!(
            hero_text(&ReplaySideVM {
                hero_hp: Some(30),
                hero_armor: Some(0),
                ..ReplaySideVM::default()
            })
            .as_deref(),
            Some("30")
        );
        assert_eq!(hero_text(&ReplaySideVM::default()), None);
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
    }

    /// 构筑状态行：只知一方生命时另一方那段不写；生命、法力都不知时只剩手牌与牌库，不写「?」。
    #[test]
    fn side_stats_skip_unknown_items() {
        let tr = Tr::default();
        let dict: HashMap<String, String> = [
            ("matches.boardReplay.hp", "生命 {n}"),
            ("matches.boardReplay.hand", "手牌 {n}"),
            ("matches.boardReplay.deck", "牌库 {n}"),
            ("matches.boardReplay.mana", "法力 {n}"),
            ("matches.replayReport.sep", "｜"),
        ]
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect();
        tr.set(I18n::new("zh-CN".to_owned(), dict));
        let me = ReplaySideVM {
            hero_hp: Some(24),
            hero_armor: Some(3),
            hand: 4,
            deck: 20,
            mana_max: Some(6),
            ..ReplaySideVM::default()
        };
        let opp = ReplaySideVM {
            hand: 5,
            deck: 18,
            mana_max: Some(6),
            ..ReplaySideVM::default()
        };
        assert_eq!(side_stats(tr, &me), "生命 24+3｜手牌 4｜牌库 20｜法力 6");
        assert_eq!(
            side_stats(tr, &opp),
            "手牌 5｜牌库 18｜法力 6",
            "只知我方生命"
        );
        let blind = ReplaySideVM {
            hand: 3,
            deck: 25,
            ..ReplaySideVM::default()
        };
        assert_eq!(
            side_stats(tr, &blind),
            "手牌 3｜牌库 25",
            "生命、法力都不知"
        );
        assert!(!side_stats(tr, &blind).contains('?'));
    }

    #[test]
    fn turn_labels_and_errors() {
        let tr = Tr::default();
        let dict: HashMap<String, String> = [
            ("matches.replayReport.turnOpp", "第 {round} 回合 · 对手"),
            ("matches.replayReport.bgRound", "第 {round} 轮"),
            ("matches.replayReport.bgHp", "生命 {hp}"),
            ("matches.replayReport.bgTier", "酒馆 {tier} 级"),
            ("matches.replayReport.bgRank", "排名 {place}"),
            ("matches.replayReport.sep", "｜"),
            ("matches.boardReplay.failed", "读取失败"),
            ("matches.boardReplay.busy", "请稍后重试"),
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
            bg: Some(ReplayBgVM::default()),
            ..ReplayTurnVM::default()
        };
        assert_eq!(turn_label(tr, &bg), "第 5 轮");
        let vitals = |health, tech_level, place| {
            bg_vitals(
                tr,
                &ReplayBgVM {
                    health,
                    tech_level,
                    place,
                    ..ReplayBgVM::default()
                },
            )
        };
        assert_eq!(
            vitals(Some(30), Some(4), Some(2)),
            "生命 30｜酒馆 4 级｜排名 2"
        );
        assert_eq!(
            vitals(Some(30), None, Some(2)),
            "生命 30｜排名 2",
            "缺值那项整段不写"
        );
        assert_eq!(vitals(None, None, None), "");
        assert_eq!(error_text(tr, "io"), "读取失败");
        assert_eq!(error_text(tr, "busy"), "请稍后重试");
    }

    /// `turns` 个空快照的就绪态（`index` 0）。
    fn ready(turns: usize) -> Board {
        Board::Ready {
            vm: Arc::new(MatchReplayVM {
                turns: vec![ReplayTurnVM::default(); turns],
                ..MatchReplayVM::default()
            }),
            index: 0,
        }
    }

    fn index_of(board: &BoardCache, key: &str) -> Option<usize> {
        match board.get(key) {
            Some(Board::Ready { index, .. }) => Some(*index),
            _ => None,
        }
    }

    #[test]
    fn stale_failure_does_not_override_newer_success_a06() {
        let mut board = BoardCache::default();
        let r1 = toggle_slot(&mut board, "k", &BoardGuard::default()).expect("R1 打开");
        assert_eq!(board.get("k"), Some(&Board::Loading { gen: r1 }));
        assert_eq!(
            toggle_slot(&mut board, "k", &BoardGuard::default()),
            None,
            "再点一次是收起"
        );
        assert!(!board.contains_key("k"));
        let r2 = toggle_slot(&mut board, "k", &BoardGuard::default()).expect("R2 重开");
        assert!(r2 > r1, "重开发新代次");
        assert!(board.land("k", r2, ready(3)), "R2 成功落值");
        assert!(
            !board.land("k", r1, Board::Error("failed".to_owned())),
            "R1 的失败晚到不落"
        );
        assert_eq!(board.get("k"), Some(&ready(3)));
    }

    #[test]
    fn stale_success_neither_overrides_nor_resets_turn_a06() {
        let mut board = BoardCache::default();
        let r1 = toggle_slot(&mut board, "k", &BoardGuard::default()).expect("R1 打开");
        toggle_slot(&mut board, "k", &BoardGuard::default());
        let r2 = toggle_slot(&mut board, "k", &BoardGuard::default()).expect("R2 重开");
        // R1 的成功先于 R2 到：槽位是 R2 的 Loading，不落
        assert!(!board.land("k", r1, ready(5)));
        assert_eq!(board.get("k"), Some(&Board::Loading { gen: r2 }));
        // R2 失败落值；R1 的成功再晚到也不盖
        assert!(board.land("k", r2, Board::Error("notfound".to_owned())));
        assert!(!board.land("k", r1, ready(5)));
        assert_eq!(board.get("k"), Some(&Board::Error("notfound".to_owned())));
        // 收起重开 R3 成功、用户选到第 2 回合后，R1 / R2 的旧回包都不重置回第 0 个
        toggle_slot(&mut board, "k", &BoardGuard::default());
        let r3 = toggle_slot(&mut board, "k", &BoardGuard::default()).expect("R3 重开");
        assert!(board.land("k", r3, ready(4)));
        if let Some(Board::Ready { index, .. }) = board.get_mut("k") {
            *index = 2;
        }
        assert!(!board.land("k", r1, ready(4)));
        assert!(!board.land("k", r2, ready(4)));
        assert_eq!(index_of(&board, "k"), Some(2));
    }

    #[test]
    fn single_open_lands_once_and_close_drops_reply_a06() {
        let mut board = BoardCache::default();
        let gen = toggle_slot(&mut board, "a", &BoardGuard::default()).expect("打开");
        assert!(board.land("a", gen, ready(2)));
        assert_eq!(index_of(&board, "a"), Some(0));
        assert!(!board.land("a", gen, ready(9)), "同一代次只落一次");
        assert_eq!(board.get("a"), Some(&ready(2)));
        // 在途时收起：回包丢弃，也不把格重新开出来
        let gen_b = toggle_slot(&mut board, "b", &BoardGuard::default()).expect("打开");
        toggle_slot(&mut board, "b", &BoardGuard::default());
        assert!(!board.land("b", gen_b, ready(2)));
        assert!(!board.contains_key("b"));
        // 代次全局单调、不按键复用：a 的代次落不进 b
        let gen_b2 = toggle_slot(&mut board, "b", &BoardGuard::default()).expect("重开");
        assert!(!board.land("b", gen, ready(1)));
        assert!(board.land("b", gen_b2, ready(1)));
    }
}
