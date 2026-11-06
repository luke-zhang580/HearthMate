//! 本机 Power.log 片段 → 逐回合快照 + 文字战报（WP-4E / F1-10 的 M 档）。
//!
//! 片段由 hm-data 在对局结束时截取并压缩保存（`hm_data::matches::snippet`）；这里只做纯计算：
//! 用**生产**解析器 [`PowerLogParser`] 与 [`Tracker`]（与实时追踪同一条路）把整局重放一遍，
//! 在每个回合交接的那一刻取一次快照。
//!
//! # 快照时刻
//!
//! | 模式 | 取快照 | `round` |
//! | --- | --- | --- |
//! | 构筑 | 每条 `Turn` 事件**交给 tracker 之前**（即刚结束的那个日志回合的末状态）+ 结算时补最后一回合 | [`crate::game_turn::game_round`]（双方各走一次 = 1） |
//! | 战棋 | 战斗回合（偶数 TURN）结束、下一条 `Turn` 到来之前 + 结算时补最后一轮 | 第几轮（`ceil(TURN / 2)`） |
//!
//! 片段按设计只含一局；第一次结算之后的行一律不再处理（防止拼接的日志把第二局的快照混进来）。
//!
//! # 文字战报
//!
//! [`replay_report`] 是纯函数：输入快照与一个「按键取模板」的闭包（hm-app 传当前界面语言的
//! `locales` 字典），输出逐行文本。模板缺失时回落到内置中文模板（与 `locales/zh-CN.json`
//! 同文，单测锁定两者一致）。只叙述日志里可见的事实，不做任何打法评价（D-22）。

use std::fmt::Write as _;

use crate::bg::BgOps;
use crate::cards_db::CardsDb;
use crate::events::PowerEvent;
use crate::game_turn::game_round;
use crate::log::power::PowerLogParser;
use crate::tracker::Tracker;
use crate::types::{
    MatchReplayVM, MatchSide, ReplayBgVM, ReplayCardVM, ReplaySideVM, ReplayTurnVM,
};

/// 快照条数上限：构筑一局很少超过 60 个半回合，战棋很少超过 25 轮；损坏日志也不许无限增长。
pub const REPLAY_MAX_TURNS: usize = 240;

/// 重放一段 Power.log 行（片段解压后的原文，一局）。`report` 留空，由 [`replay_report`] 生成。
///
/// 空输入 / 没有开局的输入得到 `turns` 为空的结果，不 panic。
#[must_use]
pub fn replay_power_lines<'a, I>(lines: I, cards: Box<dyn CardsDb>) -> MatchReplayVM
where
    I: IntoIterator<Item = &'a str>,
{
    let mut rec = Recorder::new(cards);
    let mut parser = PowerLogParser::new();
    let mut events: Vec<PowerEvent> = Vec::new();
    for line in lines {
        if rec.game_over {
            break;
        }
        let line = line.strip_suffix('\r').unwrap_or(line);
        if line.is_empty() {
            continue;
        }
        rec.lines += 1;
        events.clear();
        parser.handle_line_into(line, &mut events);
        for ev in &events {
            rec.on_event(ev);
            if rec.game_over {
                break;
            }
        }
    }
    if !rec.game_over {
        events.clear();
        parser.end_batch_into(&mut events);
        for ev in &events {
            rec.on_event(ev);
            if rec.game_over {
                break;
            }
        }
        // 片段在结算前就断了（截断 / 客户端崩溃）：把正在进行的回合也记下来
        rec.snapshot(true);
    }
    rec.finish()
}

/// 逐事件驱动 tracker 并在回合交接处取快照。
struct Recorder {
    tracker: Tracker,
    turns: Vec<ReplayTurnVM>,
    /// 已取过快照的最大日志 TURN（构筑）。
    last_turn_done: i64,
    /// 已取过快照的最大轮次（战棋）。
    last_round_done: i64,
    turns_capped: bool,
    game_over: bool,
    lines: i64,
}

impl Recorder {
    fn new(cards: Box<dyn CardsDb>) -> Self {
        Self {
            tracker: Tracker::new(cards).with_bg(Box::new(BgOps::new())),
            turns: Vec::new(),
            last_turn_done: 0,
            last_round_done: 0,
            turns_capped: false,
            game_over: false,
            lines: 0,
        }
    }

    fn on_event(&mut self, ev: &PowerEvent) {
        // 交给 tracker 之前：此刻的状态就是刚结束那个回合的末状态。解析器在 TURN 标签与
        // STEP=MAIN_START_TRIGGERS 各发一次同号 Turn（额外回合检测），第二次不是交接，不能记
        if let PowerEvent::Turn { turn, .. } = ev {
            if *turn != self.tracker.cs.game.turn {
                self.snapshot(false);
            }
        }
        let over = matches!(ev, PowerEvent::GameOver { .. });
        self.tracker
            .feed_power_events(std::slice::from_ref(ev), false, false);
        if over {
            self.game_over = true;
            self.snapshot(true);
        }
    }

    /// 取一次快照；`last` = 结算 / 片段结尾（战棋奇数 TURN 也要记）。
    fn snapshot(&mut self, last: bool) {
        if self.turns_capped {
            return;
        }
        // 开局之前（或片段根本没有开局）不记；结算那一拍 in_game 已落下，由 game_over 放行
        if !self.tracker.cs.game.in_game && !self.game_over {
            return;
        }
        let turn = self.tracker.cs.game.turn;
        if turn <= 0 {
            return;
        }
        let snap = if self.tracker.bg.bg_mode {
            // 商店回合（奇数 TURN）结束时不记，等本轮战斗打完
            if !last && turn % 2 != 0 {
                return;
            }
            let round = game_round(turn);
            if round <= self.last_round_done {
                return;
            }
            self.last_round_done = round;
            self.bg_snapshot(turn, round)
        } else {
            if turn <= self.last_turn_done {
                return;
            }
            self.last_turn_done = turn;
            self.constructed_snapshot(turn)
        };
        if self.turns.len() >= REPLAY_MAX_TURNS {
            self.turns_capped = true;
            return;
        }
        self.turns.push(snap);
    }

    fn constructed_snapshot(&self, turn: i64) -> ReplayTurnVM {
        let game = self.tracker.game_vm();
        let board = self.tracker.board_vm();
        let counts = &self.tracker.cs.counts;
        let plays = |side: MatchSide| -> Vec<ReplayCardVM> {
            self.tracker
                .cs
                .play_timeline
                .iter()
                .filter(|p| p.turn == turn && p.side == side)
                .map(|p| ReplayCardVM {
                    card_id: p.card_id.clone(),
                    name: p.name.clone(),
                    atk: None,
                    health: None,
                })
                .collect()
        };
        let minions = |list: Option<&Vec<crate::types::BoardMinionVM>>| -> Vec<ReplayCardVM> {
            list.map_or_else(Vec::new, |l| {
                l.iter()
                    .map(|m| ReplayCardVM {
                        card_id: m.card_id.clone(),
                        name: m.name.clone(),
                        atk: m.atk,
                        health: m.health,
                    })
                    .collect()
            })
        };
        // 行动方取「本回合开始时」的当前玩家：换手时 CURRENT_PLAYER 先翻转，解析器当即发一条
        // 同号 Turn（新当前玩家），到下一条 TURN 取快照时 `my_turn` 已是下一回合的行动方。
        // `current_player_at_turn` 只在 TURN 变化时更新，正好是刚结束这个回合的行动方
        let cs = &self.tracker.cs;
        let my_side = if cs.current_player_at_turn > 0 && cs.my_player_id > 0 {
            cs.current_player_at_turn == cs.my_player_id
        } else {
            game.my_turn
        };
        ReplayTurnVM {
            turn,
            round: game_round(turn),
            side: if my_side {
                MatchSide::Me
            } else {
                MatchSide::Opp
            },
            me: ReplaySideVM {
                hero_hp: game.my_hero_hp,
                hero_armor: game.my_hero_armor,
                hand: counts.my_hand,
                deck: counts.my_deck,
                mana_max: game.my_mana_max,
                board: minions(board.as_ref().map(|b| &b.mine)),
                played: plays(MatchSide::Me),
            },
            opp: ReplaySideVM {
                hero_hp: game.opp_hero_hp,
                hero_armor: game.opp_hero_armor,
                hand: counts.opp_hand,
                deck: counts.opp_deck,
                mana_max: game.opp_mana_max,
                board: minions(board.as_ref().map(|b| &b.opp)),
                played: plays(MatchSide::Opp),
            },
            bg: None,
        }
    }

    fn bg_snapshot(&mut self, turn: i64, round: i64) -> ReplayTurnVM {
        let vm = self.tracker.bg_vm();
        let mine = vm
            .as_ref()
            .and_then(|v| v.heroes.iter().find(|h| h.is_mine == Some(true)));
        let opponent = vm.as_ref().and_then(|v| {
            v.heroes
                .iter()
                .find(|h| h.is_last_combat_opponent == Some(true))
                .map(|h| h.name.clone())
        });
        let board = vm
            .as_ref()
            .and_then(|v| v.my_combat_board.as_ref())
            .map_or_else(Vec::new, |b| {
                b.cards
                    .iter()
                    .map(|c| ReplayCardVM {
                        card_id: c.card_id.clone(),
                        name: c.name.clone(),
                        atk: c.atk,
                        health: c.health,
                    })
                    .collect()
            });
        ReplayTurnVM {
            turn,
            round,
            side: MatchSide::Me,
            me: ReplaySideVM::default(),
            opp: ReplaySideVM::default(),
            bg: Some(ReplayBgVM {
                health: mine.map(|h| h.health),
                armor: mine.map(|h| h.armor),
                tech_level: mine.and_then(|h| h.tech_level),
                place: mine.and_then(|h| h.place),
                board,
                opponent,
            }),
        }
    }

    fn finish(mut self) -> MatchReplayVM {
        let bg_mode = self.tracker.bg.bg_mode;
        let bg_place = if bg_mode {
            self.tracker.bg_vm().and_then(|v| {
                v.heroes
                    .iter()
                    .find(|h| h.is_mine == Some(true))
                    .and_then(|h| h.place)
            })
        } else {
            None
        };
        MatchReplayVM {
            bg_mode,
            turns: self.turns,
            game_type: self.tracker.cs.meta.game_type.clone(),
            result: self.tracker.cs.game.result.clone(),
            bg_place: if self.game_over { bg_place } else { None },
            truncated: None,
            turns_capped: self.turns_capped.then_some(true),
            lines: self.lines,
            report: Vec::new(),
        }
    }
}

/* ═════════════════════════ 文字战报 ═════════════════════════ */

const KEY_TURN_ME: &str = "matches.replayReport.turnMe";
const KEY_TURN_OPP: &str = "matches.replayReport.turnOpp";
const KEY_PLAYED: &str = "matches.replayReport.played";
const KEY_PLAYED_NONE: &str = "matches.replayReport.playedNone";
const KEY_HP: &str = "matches.replayReport.hp";
const KEY_HP_ME: &str = "matches.replayReport.hpMe";
const KEY_HP_OPP: &str = "matches.replayReport.hpOpp";
const KEY_COUNTS: &str = "matches.replayReport.counts";
/// 状态行里各项之间的分隔（「｜」/「 | 」）：缺值的那一项整段不写（U-7 R5），其余照常相连。
const KEY_ITEM_SEP: &str = "matches.replayReport.sep";
const KEY_BOARD: &str = "matches.replayReport.board";
const KEY_BOARD_EMPTY: &str = "matches.replayReport.boardEmpty";
/// 列举分隔符沿用全局的 `list.sep`（「、」/「, 」）。
const KEY_SEP: &str = "list.sep";
const KEY_BG_ROUND: &str = "matches.replayReport.bgRound";
const KEY_BG_HP: &str = "matches.replayReport.bgHp";
const KEY_BG_TIER: &str = "matches.replayReport.bgTier";
const KEY_BG_RANK: &str = "matches.replayReport.bgRank";
const KEY_BG_BOARD: &str = "matches.replayReport.bgBoard";
const KEY_BG_VS: &str = "matches.replayReport.bgVs";
const KEY_BG_PLACE: &str = "matches.replayReport.bgPlace";
const KEY_RESULT: &str = "matches.replayReport.result";
const KEY_TRUNCATED: &str = "matches.replayReport.truncated";
const KEY_CAPPED: &str = "matches.replayReport.turnsCapped";
const KEY_EMPTY: &str = "matches.replayReport.empty";

/// 文字战报用到的全部文案键（两份 `locales` 都必须有；单测逐键核对）。
pub const REPORT_KEYS: [&str; 27] = [
    KEY_TURN_ME,
    KEY_TURN_OPP,
    KEY_PLAYED,
    KEY_PLAYED_NONE,
    KEY_HP,
    KEY_HP_ME,
    KEY_HP_OPP,
    KEY_COUNTS,
    KEY_ITEM_SEP,
    KEY_BOARD,
    KEY_BOARD_EMPTY,
    KEY_SEP,
    KEY_BG_ROUND,
    KEY_BG_HP,
    KEY_BG_TIER,
    KEY_BG_RANK,
    KEY_BG_BOARD,
    KEY_BG_VS,
    KEY_BG_PLACE,
    KEY_RESULT,
    KEY_TRUNCATED,
    KEY_CAPPED,
    KEY_EMPTY,
    "result.WON",
    "result.LOST",
    "result.TIED",
    "result.UNKNOWN",
];

/// 内置中文模板（与 `locales/zh-CN.json` 同文）：宿主取不到模板时的回落。
#[must_use]
pub fn builtin_report_template(key: &str) -> &'static str {
    match key {
        KEY_TURN_ME => "第 {round} 回合 · 我方",
        KEY_TURN_OPP => "第 {round} 回合 · 对手",
        KEY_PLAYED => "打出：{cards}",
        KEY_PLAYED_NONE => "没有打出牌",
        KEY_HP => "生命 我方 {me} · 对手 {opp}",
        KEY_HP_ME => "生命 我方 {me}",
        KEY_HP_OPP => "生命 对手 {opp}",
        KEY_COUNTS => "手牌 {meHand} / {oppHand}｜牌库 {meDeck} / {oppDeck}",
        KEY_ITEM_SEP => "｜",
        KEY_BOARD => "场面 我方 {me} · 对手 {opp}",
        KEY_BOARD_EMPTY => "空",
        KEY_SEP => "、",
        KEY_BG_ROUND => "第 {round} 轮",
        KEY_BG_HP => "生命 {hp}",
        KEY_BG_TIER => "酒馆 {tier} 级",
        KEY_BG_RANK => "排名 {place}",
        KEY_BG_BOARD => "阵容：{cards}",
        KEY_BG_VS => "对手：{name}",
        KEY_BG_PLACE => "最终名次：第 {place} 名",
        KEY_RESULT => "结果：{result}",
        KEY_TRUNCATED => "（日志片段保存时被截断，之后的回合没有记录）",
        KEY_CAPPED => "（回合数超过上限，之后的回合没有列出）",
        KEY_EMPTY => "片段里没有可回放的回合",
        "result.WON" => "胜利",
        "result.LOST" => "失败",
        "result.TIED" => "平局",
        "result.UNKNOWN" => "无结果",
        _ => "",
    }
}

/// `{name}` 占位符替换（单遍扫描：替换进来的值里即使含 `{x}` 也不会再被替换）。
/// 没有对应参数的占位符原样保留。
#[must_use]
pub fn fill_template(template: &str, args: &[(&str, &str)]) -> String {
    let mut out = String::with_capacity(template.len() + 16);
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        let Some(close) = after.find('}') else {
            out.push_str(&rest[open..]);
            return out;
        };
        let name = &after[..close];
        match args.iter().find(|(k, _)| *k == name) {
            Some((_, v)) => out.push_str(v),
            None => {
                out.push('{');
                out.push_str(name);
                out.push('}');
            }
        }
        rest = &after[close + 1..];
    }
    out.push_str(rest);
    out
}

/// 英雄生命的展示串：`24`、护甲 `24+3`、与上一快照相比有变化时加 `(-6)`；生命未知时 `None`（那一项不写）。
fn hp_text(hp: Option<i64>, armor: Option<i64>, prev: Option<i64>) -> Option<String> {
    let hp = hp?;
    let mut s = hp.to_string();
    if let Some(a) = armor.filter(|a| *a > 0) {
        let _ = write!(s, "+{a}");
    }
    if let Some(p) = prev {
        let delta = hp - p;
        if delta != 0 {
            let _ = write!(s, " ({delta:+})");
        }
    }
    Some(s)
}

fn card_name(c: &ReplayCardVM) -> &str {
    if c.name.is_empty() {
        c.card_id.as_str()
    } else {
        c.name.as_str()
    }
}

fn card_text(c: &ReplayCardVM) -> String {
    let name = card_name(c);
    match (c.atk, c.health) {
        (Some(a), Some(h)) => format!("{name} {a}/{h}"),
        _ => name.to_string(),
    }
}

fn cards_text(cards: &[ReplayCardVM], sep: &str, empty: &str) -> String {
    if cards.is_empty() {
        return empty.to_string();
    }
    cards.iter().map(card_text).collect::<Vec<_>>().join(sep)
}

fn result_key(result: &str) -> &'static str {
    match result {
        "WON" => "result.WON",
        "LOST" => "result.LOST",
        "TIED" => "result.TIED",
        _ => "result.UNKNOWN",
    }
}

/// 战报的取模板 + 填参（内置中文模板兜底）。
struct ReportText<'a> {
    text: &'a dyn Fn(&str) -> Option<String>,
    sep: String,
    item_sep: String,
    empty: String,
}

impl<'a> ReportText<'a> {
    fn new(text: &'a dyn Fn(&str) -> Option<String>) -> Self {
        let mut me = Self {
            text,
            sep: String::new(),
            item_sep: String::new(),
            empty: String::new(),
        };
        me.sep = me.tr(KEY_SEP, &[]);
        me.item_sep = me.tr(KEY_ITEM_SEP, &[]);
        me.empty = me.tr(KEY_BOARD_EMPTY, &[]);
        me
    }

    fn tr(&self, key: &str, args: &[(&str, &str)]) -> String {
        let template = (self.text)(key)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| builtin_report_template(key).to_string());
        fill_template(&template, args)
    }

    /// 回合明细行（行首两个空格）。
    fn detail(&self, key: &str, args: &[(&str, &str)]) -> String {
        format!("  {}", self.tr(key, args))
    }

    /// 由几项拼成的明细行（状态行）；一项都没有时不出这一行。
    fn items_detail(&self, items: Vec<String>) -> Option<String> {
        (!items.is_empty()).then(|| format!("  {}", items.join(&self.item_sep)))
    }

    fn cards(&self, cards: &[ReplayCardVM]) -> String {
        cards_text(cards, &self.sep, &self.empty)
    }

    fn bg_round(
        &self,
        t: &ReplayTurnVM,
        bg: &ReplayBgVM,
        prev: Option<&ReplayTurnVM>,
    ) -> Vec<String> {
        let round = t.round.to_string();
        let prev_hp = prev.and_then(|p| p.bg.as_ref()).and_then(|b| b.health);
        let hp = hp_text(bg.health, bg.armor, prev_hp)
            .map(|hp| self.tr(KEY_BG_HP, &[("hp", hp.as_str())]));
        let tier = bg
            .tech_level
            .map(|tier| self.tr(KEY_BG_TIER, &[("tier", tier.to_string().as_str())]));
        let place = bg
            .place
            .map(|place| self.tr(KEY_BG_RANK, &[("place", place.to_string().as_str())]));
        let mut out = vec![self.tr(KEY_BG_ROUND, &[("round", round.as_str())])];
        out.extend(self.items_detail([hp, tier, place].into_iter().flatten().collect()));
        if let Some(name) = bg.opponent.as_deref().filter(|n| !n.is_empty()) {
            out.push(self.detail(KEY_BG_VS, &[("name", name)]));
        }
        let board = self.cards(&bg.board);
        out.push(self.detail(KEY_BG_BOARD, &[("cards", board.as_str())]));
        out
    }

    fn constructed_turn(&self, t: &ReplayTurnVM, prev: Option<&ReplayTurnVM>) -> Vec<String> {
        let round = t.round.to_string();
        let (head, active) = match t.side {
            MatchSide::Me => (KEY_TURN_ME, &t.me),
            MatchSide::Opp => (KEY_TURN_OPP, &t.opp),
        };
        let mut out = vec![self.tr(head, &[("round", round.as_str())])];
        if active.played.is_empty() {
            out.push(self.detail(KEY_PLAYED_NONE, &[]));
        } else {
            let names: Vec<&str> = active.played.iter().map(card_name).collect();
            let cards = names.join(self.sep.as_str());
            out.push(self.detail(KEY_PLAYED, &[("cards", cards.as_str())]));
        }
        let me_hp = hp_text(
            t.me.hero_hp,
            t.me.hero_armor,
            prev.and_then(|p| p.me.hero_hp),
        );
        let opp_hp = hp_text(
            t.opp.hero_hp,
            t.opp.hero_armor,
            prev.and_then(|p| p.opp.hero_hp),
        );
        let hp = match (me_hp.as_deref(), opp_hp.as_deref()) {
            (Some(me), Some(opp)) => Some(self.tr(KEY_HP, &[("me", me), ("opp", opp)])),
            (Some(me), None) => Some(self.tr(KEY_HP_ME, &[("me", me)])),
            (None, Some(opp)) => Some(self.tr(KEY_HP_OPP, &[("opp", opp)])),
            (None, None) => None,
        };
        let (me_hand, opp_hand) = (t.me.hand.to_string(), t.opp.hand.to_string());
        let (me_deck, opp_deck) = (t.me.deck.to_string(), t.opp.deck.to_string());
        let counts = self.tr(
            KEY_COUNTS,
            &[
                ("meHand", me_hand.as_str()),
                ("oppHand", opp_hand.as_str()),
                ("meDeck", me_deck.as_str()),
                ("oppDeck", opp_deck.as_str()),
            ],
        );
        out.extend(self.items_detail(hp.into_iter().chain([counts]).collect()));
        let me_board = self.cards(&t.me.board);
        let opp_board = self.cards(&t.opp.board);
        out.push(self.detail(
            KEY_BOARD,
            &[("me", me_board.as_str()), ("opp", opp_board.as_str())],
        ));
        out
    }

    /// 结尾：截断 / 封顶提示 + 结果（战棋报名次，构筑报胜负）。
    fn tail(&self, vm: &MatchReplayVM) -> Vec<String> {
        let mut out = Vec::new();
        if vm.truncated == Some(true) {
            out.push(self.tr(KEY_TRUNCATED, &[]));
        }
        if vm.turns_capped == Some(true) {
            out.push(self.tr(KEY_CAPPED, &[]));
        }
        if vm.bg_mode {
            if let Some(place) = vm.bg_place {
                let place = place.to_string();
                out.push(self.tr(KEY_BG_PLACE, &[("place", place.as_str())]));
            }
        } else if let Some(result) = vm.result.as_deref() {
            let word = self.tr(result_key(result), &[]);
            out.push(self.tr(KEY_RESULT, &[("result", word.as_str())]));
        }
        out
    }
}

/// 逐回合文字战报（纯函数）。
///
/// `text(key)` 返回该键在当前界面语言下的模板；`None` 或空串时用 [`builtin_report_template`]。
/// 行首两个空格的是该回合的明细行。
#[must_use]
pub fn replay_report(vm: &MatchReplayVM, text: &dyn Fn(&str) -> Option<String>) -> Vec<String> {
    let rt = ReportText::new(text);
    let mut out: Vec<String> = Vec::new();
    if vm.turns.is_empty() {
        out.push(rt.tr(KEY_EMPTY, &[]));
    }
    let mut prev: Option<&ReplayTurnVM> = None;
    for t in &vm.turns {
        match t.bg.as_ref() {
            Some(bg) => out.extend(rt.bg_round(t, bg, prev)),
            None => out.extend(rt.constructed_turn(t, prev)),
        }
        prev = Some(t);
    }
    out.extend(rt.tail(vm));
    out
}

#[cfg(test)]
mod tests {
    use super::{
        builtin_report_template, fill_template, replay_power_lines, replay_report, REPORT_KEYS,
    };
    use crate::test_support::NullCardsDb;
    use crate::types::{
        MatchReplayVM, MatchSide, ReplayBgVM, ReplayCardVM, ReplaySideVM, ReplayTurnVM,
    };

    fn card(name: &str) -> ReplayCardVM {
        ReplayCardVM {
            card_id: format!("ID_{name}"),
            name: name.to_string(),
            atk: None,
            health: None,
        }
    }

    fn minion(name: &str, atk: i64, health: i64) -> ReplayCardVM {
        ReplayCardVM {
            atk: Some(atk),
            health: Some(health),
            ..card(name)
        }
    }

    fn side(hp: i64, hand: i64, deck: i64) -> ReplaySideVM {
        ReplaySideVM {
            hero_hp: Some(hp),
            hand,
            deck,
            ..ReplaySideVM::default()
        }
    }

    /// 两个构筑回合：我方先手打出两张、对手回合什么也没打但我方掉血。
    fn constructed_vm() -> MatchReplayVM {
        let t1 = ReplayTurnVM {
            turn: 1,
            round: 1,
            side: MatchSide::Me,
            me: ReplaySideVM {
                played: vec![card("幸运币"), card("火车王")],
                board: vec![minion("火车王", 1, 1)],
                hero_armor: Some(2),
                ..side(30, 4, 25)
            },
            opp: side(30, 5, 25),
            bg: None,
        };
        let t2 = ReplayTurnVM {
            turn: 2,
            round: 1,
            side: MatchSide::Opp,
            me: ReplaySideVM {
                board: vec![minion("火车王", 1, 1)],
                ..side(27, 4, 25)
            },
            opp: side(30, 6, 24),
            bg: None,
        };
        MatchReplayVM {
            turns: vec![t1, t2],
            result: Some("WON".to_string()),
            lines: 100,
            ..MatchReplayVM::default()
        }
    }

    #[test]
    fn constructed_report_uses_builtin_zh_templates() {
        let lines = replay_report(&constructed_vm(), &|_| None);
        assert_eq!(
            lines,
            vec![
                "第 1 回合 · 我方".to_string(),
                "  打出：幸运币、火车王".to_string(),
                "  生命 我方 30+2 · 对手 30｜手牌 4 / 5｜牌库 25 / 25".to_string(),
                "  场面 我方 火车王 1/1 · 对手 空".to_string(),
                "第 1 回合 · 对手".to_string(),
                "  没有打出牌".to_string(),
                "  生命 我方 27 (-3) · 对手 30｜手牌 4 / 6｜牌库 25 / 24".to_string(),
                "  场面 我方 火车王 1/1 · 对手 空".to_string(),
                "结果：胜利".to_string(),
            ]
        );
    }

    #[test]
    fn report_takes_templates_from_host_dictionary() {
        let en = |key: &str| -> Option<String> {
            Some(
                match key {
                    "matches.replayReport.turnMe" => "Turn {round} · You",
                    "matches.replayReport.turnOpp" => "Turn {round} · Opponent",
                    "matches.replayReport.played" => "Played: {cards}",
                    "matches.replayReport.playedNone" => "No cards played",
                    "list.sep" => ", ",
                    "matches.replayReport.boardEmpty" => "empty",
                    "matches.replayReport.result" => "Result: {result}",
                    "result.WON" => "Victory",
                    // 其余键故意缺：回落内置中文模板，不能输出空行
                    _ => return None,
                }
                .to_string(),
            )
        };
        let lines = replay_report(&constructed_vm(), &en);
        assert_eq!(lines[0], "Turn 1 · You");
        assert_eq!(lines[1], "  Played: 幸运币, 火车王");
        assert_eq!(
            lines[2], "  生命 我方 30+2 · 对手 30｜手牌 4 / 5｜牌库 25 / 25",
            "状态行各项与分隔都回落内置模板"
        );
        assert_eq!(lines[3], "  场面 我方 火车王 1/1 · 对手 empty");
        assert_eq!(lines[4], "Turn 1 · Opponent");
        assert_eq!(lines[5], "  No cards played");
        assert_eq!(lines.last().map(String::as_str), Some("Result: Victory"));
        // 宿主给了空串模板也按缺失处理
        let blank = replay_report(&constructed_vm(), &|_| Some(String::new()));
        assert_eq!(blank[0], "第 1 回合 · 我方");
    }

    #[test]
    fn bg_report_lists_rounds_and_final_place() {
        let round = |r: i64, hp: i64, tier: i64, place: i64, opp: Option<&str>| ReplayTurnVM {
            turn: r * 2,
            round: r,
            side: MatchSide::Me,
            me: ReplaySideVM::default(),
            opp: ReplaySideVM::default(),
            bg: Some(ReplayBgVM {
                health: Some(hp),
                armor: Some(0),
                tech_level: Some(tier),
                place: Some(place),
                board: vec![minion("鱼人招潮者", 2, 1)],
                opponent: opp.map(str::to_string),
            }),
        };
        let vm = MatchReplayVM {
            bg_mode: true,
            turns: vec![round(1, 30, 1, 1, Some("雷诺")), round(2, 25, 2, 3, None)],
            bg_place: Some(4),
            result: Some("LOST".to_string()),
            truncated: Some(true),
            ..MatchReplayVM::default()
        };
        let lines = replay_report(&vm, &|_| None);
        assert_eq!(
            lines,
            vec![
                "第 1 轮".to_string(),
                "  生命 30｜酒馆 1 级｜排名 1".to_string(),
                "  对手：雷诺".to_string(),
                "  阵容：鱼人招潮者 2/1".to_string(),
                "第 2 轮".to_string(),
                "  生命 25 (-5)｜酒馆 2 级｜排名 3".to_string(),
                "  阵容：鱼人招潮者 2/1".to_string(),
                "（日志片段保存时被截断，之后的回合没有记录）".to_string(),
                "最终名次：第 4 名".to_string(),
            ],
            "战棋只报名次，不报 WON/LOST"
        );
    }

    /// 缺生命 / 酒馆等级 / 名次时那一项整段不写，不写 `?`（U-7 R5）；一项都没有时整行不出。
    #[test]
    fn empty_replay_says_so_and_missing_vitals_are_left_out() {
        let lines = replay_report(&MatchReplayVM::default(), &|_| None);
        assert_eq!(lines, vec!["片段里没有可回放的回合".to_string()]);
        let vm = MatchReplayVM {
            turns: vec![ReplayTurnVM {
                turn: 3,
                round: 2,
                side: MatchSide::Me,
                ..ReplayTurnVM::default()
            }],
            result: Some("SOMETHING".to_string()),
            turns_capped: Some(true),
            ..MatchReplayVM::default()
        };
        let lines = replay_report(&vm, &|_| None);
        assert_eq!(lines[0], "第 2 回合 · 我方");
        assert_eq!(lines[2], "  手牌 0 / 0｜牌库 0 / 0");
        assert_eq!(lines[4], "（回合数超过上限，之后的回合没有列出）");
        assert_eq!(lines[5], "结果：无结果", "认不出的结果串走 result.UNKNOWN");
        assert!(lines.iter().all(|l| !l.contains('?')), "{lines:?}");

        // 只知道一方的生命：只写那一方
        let one_side = |me: Option<i64>, opp: Option<i64>| {
            let vm = MatchReplayVM {
                turns: vec![ReplayTurnVM {
                    turn: 1,
                    round: 1,
                    side: MatchSide::Me,
                    me: ReplaySideVM {
                        hero_hp: me,
                        ..side(0, 3, 26)
                    },
                    opp: ReplaySideVM {
                        hero_hp: opp,
                        ..side(0, 4, 26)
                    },
                    bg: None,
                }],
                ..MatchReplayVM::default()
            };
            replay_report(&vm, &|_| None)[2].clone()
        };
        assert_eq!(
            one_side(Some(30), None),
            "  生命 我方 30｜手牌 3 / 4｜牌库 26 / 26"
        );
        assert_eq!(
            one_side(None, Some(28)),
            "  生命 对手 28｜手牌 3 / 4｜牌库 26 / 26"
        );

        // 战棋：缺等级 / 名次的那一项不写；三项全缺时不出状态行
        let bg_round = |health: Option<i64>, tier: Option<i64>, place: Option<i64>| {
            let vm = MatchReplayVM {
                bg_mode: true,
                turns: vec![ReplayTurnVM {
                    turn: 2,
                    round: 1,
                    side: MatchSide::Me,
                    me: ReplaySideVM::default(),
                    opp: ReplaySideVM::default(),
                    bg: Some(ReplayBgVM {
                        health,
                        armor: None,
                        tech_level: tier,
                        place,
                        board: Vec::new(),
                        opponent: None,
                    }),
                }],
                ..MatchReplayVM::default()
            };
            replay_report(&vm, &|_| None)
        };
        assert_eq!(bg_round(Some(30), None, Some(2))[1], "  生命 30｜排名 2");
        assert_eq!(bg_round(None, Some(3), None)[1], "  酒馆 3 级");
        assert_eq!(
            bg_round(None, None, None),
            vec!["第 1 轮".to_string(), "  阵容：空".to_string()]
        );
    }

    #[test]
    fn fill_template_is_single_pass() {
        assert_eq!(
            fill_template("第 {round} 回合 {x}", &[("round", "{x}")]),
            "第 {x} 回合 {x}",
            "替换进来的值不再二次替换；缺参的占位符原样保留"
        );
        assert_eq!(
            fill_template("半截 {round", &[("round", "1")]),
            "半截 {round"
        );
        assert_eq!(fill_template("", &[]), "");
    }

    /// 文案键两份 locales 都得有，且内置模板与 zh-CN 同文（i18n 审计只查 `.t("…")`，
    /// hm-core 里的键是裸字面量，漏加不会被别处拦下）。
    #[test]
    fn report_keys_exist_in_both_locales_and_builtin_matches_zh() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        for lang in ["zh-CN", "en-US"] {
            let text = std::fs::read_to_string(root.join(format!("locales/{lang}.json")))
                .expect("读 locales");
            let dict: serde_json::Map<String, serde_json::Value> =
                serde_json::from_str(&text).expect("解析 locales");
            for key in REPORT_KEYS {
                let v = dict.get(key).and_then(serde_json::Value::as_str);
                assert!(v.is_some_and(|s| !s.is_empty()), "{lang} 缺 {key}");
                if lang == "zh-CN" {
                    assert_eq!(
                        v,
                        Some(builtin_report_template(key)),
                        "{key} 内置模板与 zh-CN 不一致"
                    );
                }
            }
        }
    }

    /// 空输入 / 不成局的输入不 panic，得到空快照。
    #[test]
    fn replay_of_garbage_is_empty() {
        let vm = replay_power_lines(Vec::<&str>::new(), Box::new(NullCardsDb::default()));
        assert!(vm.turns.is_empty());
        assert_eq!(vm.lines, 0);
        let vm = replay_power_lines(
            ["not a log line", "", "D 10:00:00.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=TURN value=3"],
            Box::new(NullCardsDb::default()),
        );
        assert!(vm.turns.is_empty(), "没有开局就没有快照：{:?}", vm.turns);
        assert_eq!(vm.lines, 2, "空行不计");
        assert_eq!(vm.result, None);
    }
}
