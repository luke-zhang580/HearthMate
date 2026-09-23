//! 战棋会话操作（`archive/electron-ts:src/main/trackerBg.ts` 的 `BgOps`，去模拟）。
//!
//! TS 侧 `BgOps` 只负责「读写 Tracker 的 bg/cs 会话块」，而战棋事件的分派散在
//! `trackerCs.onZone/onEntityTag/onPlayerTag/onControlChange/onReveal/onAttack` 与
//! `tracker.onGameMeta/onPlayerTeam/onTurn` 里。Rust 侧把这些分支**全部收进**
//! [`BgOps::handle_game_event`]：战棋状态机因此只有一个入口，tracker 不必再抄一遍。
//!
//! 调用方要保证的时序（与 `trackerCs` 一致）：
//!
//! 1. `ATTACHED` 标签：先跑 `applyHandAttach`（更新 `enchParent` / `enchCards`），再调本模块；
//! 2. `TAG_SCRIPT_DATA_NUM_1/2`：先写进 `scriptDataNum1/2`，再调本模块；
//! 3. `turn` 事件：先把 [`BgContext::turn`] 更新成 `ev.turn`（本模块内部另有
//!    「上一拍是否我方回合」的镜像，见 [`BgSession::bg_my_turn`]，不依赖调用方时序）。

use std::fmt;

use indexmap::IndexMap;

use crate::bg::hero_picks::{bg_hero_picks_vm, HERO_PICK_MAX_TURN};
use crate::bg::hp_curve::{snapshot_bg_hp, BG_HP_CURVE_MAX};
use crate::bg::pool::{bg_pool_base_of, build_bg_pool_vm, BgPoolCache};
use crate::bg::session::{
    bg_hero_eliminated, bg_hero_hp, is_bg_anomaly_card, is_bg_hero_placeholder, is_bg_trinket_card,
    is_bob_hero_card, is_golden_card_id, looks_like_bg_hero, looks_like_dark_gift_id, BgBoardSnap,
    BgHeroEntry, BgHeroPower, BgHeroVitals, BgPlayMinion, BgPoolHold, BgQuestReward, BgSession,
    BgTrinketRef, BG_BOARDS_MAX, BG_GOLDEN_POOL_COPIES, BG_MINION_COMBAT_SOFT_CAP,
    MAX_BG_ENCHANT_IDS,
};
use crate::bg::tribes::{apply_bacon_subset_tag, normalize_bg_race};
use crate::cards_db::{BgCard, CardsDb};
use crate::collate::{compare_card_name, compare_key};
use crate::events::PowerEvent;
use crate::game_type::{is_battlegrounds_duo, is_battlegrounds_type};
use crate::types::{
    BgBoardCardVM, BgCardRefVM, BgDuoBoardVM, BgDuoBoardsVM, BgHeroVM, BgHpCurvePointVM, BgPoolVM,
    BgSimUnsupportedReason, BgTierUpVM, BgVM, CardLiteVM,
};

/// 战棋追踪需要的**构筑会话上下文**（TS 里的 `this.cs.*`）。
///
/// 逐条对应 `trackerBg.ts` 实际读到的字段：
///
/// | TS | 本结构 | 用处 |
/// | --- | --- | --- |
/// | `cs.myPlayerId` | [`my_player_id`](Self::my_player_id) | 我方 / 对手归边，几乎每条分支都用 |
/// | `cs.meta.gameType` | [`game_type`](Self::game_type) | `bgMode` 判定与 Duo 判定 |
/// | `cs.game.turn` | [`turn`](Self::turn) | 盘面快照回合、升级时机、血线、英雄选择窗 |
/// | `cs.game.inGame` | [`in_game`](Self::in_game) | 仅 `gameStart` 的「重连回同一局」分支 |
/// | `cs.myHand` | [`my_hand`](Self::my_hand) | 「差一张三连」的手牌侧、战斗属性表保活 |
/// | `cs.playerNames` | [`player_names`](Self::player_names) | `BgHeroVM.playerName` |
/// | `cs.enchParent` / `cs.enchCards` | [`ench_parent`](Self::ench_parent) / [`ench_cards`](Self::ench_cards) | 随从附魔 cardId |
/// | `cs.scriptDataNum1` / `2` | [`script_data_num1`](Self::script_data_num1) / [`script_data_num2`](Self::script_data_num2) | 附魔的两个 `TAG_SCRIPT_DATA_NUM` |
///
/// **不在表里**：`cs.currentPlayerAtTurn`——战棋只用 `turn` 事件自带的 `currentPlayerId`
/// 判开战 / 收战，不读 tracker 的快照字段。
#[derive(Clone, Copy)]
pub struct BgContext<'a> {
    /// 卡库（`CardsDb`）。
    pub cards: &'a dyn CardsDb,
    pub my_player_id: i64,
    pub game_type: Option<&'a str>,
    pub turn: i64,
    pub in_game: bool,
    pub my_hand: &'a IndexMap<i64, String>,
    pub player_names: &'a IndexMap<i64, String>,
    pub ench_parent: &'a IndexMap<i64, i64>,
    pub ench_cards: &'a IndexMap<i64, String>,
    pub script_data_num1: &'a IndexMap<i64, i64>,
    pub script_data_num2: &'a IndexMap<i64, i64>,
    /// 冷启动追赶重放中。
    ///
    /// TS 侧唯一的消费者是 `refreshBgSim`（追赶期把模拟压成一次防抖），模拟不移植后
    /// 本包没有读它的地方；字段保留是为了 tracker 侧的 `BgOps` trait 面不必因此变形，
    /// 也给日后「追赶期跳过高开销组装」留一个现成的开关。
    pub catchup: bool,
}

impl fmt::Debug for BgContext<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BgContext")
            .field("my_player_id", &self.my_player_id)
            .field("game_type", &self.game_type)
            .field("turn", &self.turn)
            .field("in_game", &self.in_game)
            .field("my_hand", &self.my_hand.len())
            .field("ench_parent", &self.ench_parent.len())
            .field("catchup", &self.catchup)
            .finish_non_exhaustive()
    }
}

/// 附魔反向索引（B-14）：宿主 entityId → 附魔 entityId（插入序 = 附着序）。
///
/// `enchParent` 只在 `ENCHANTMENT→GRAVEYARD` 时删除、单局单调膨胀，每张快照卡都全表扫
/// 一遍是 O(n·m)。增量维护：`ATTACHED` 标签与附魔离场各改一条；与 `enchParent` 条目数不
/// 一致时整体重建（兜底任何漏掉的路径）。读取时逐条按 `enchParent` 复核，索引陈旧只会漏、不会错。
#[derive(Debug, Clone, Default)]
struct EnchIndex {
    size: usize,
    by_parent: IndexMap<i64, Vec<i64>>,
    parent_of: IndexMap<i64, i64>,
}

impl EnchIndex {
    fn ensure(&mut self, ench_parent: &IndexMap<i64, i64>) {
        if self.size == ench_parent.len() {
            return;
        }
        self.by_parent.clear();
        self.parent_of.clear();
        for (ench_id, parent) in ench_parent {
            self.by_parent.entry(*parent).or_default().push(*ench_id);
            self.parent_of.insert(*ench_id, *parent);
        }
        self.size = ench_parent.len();
    }

    fn detach(&mut self, ench_id: i64) {
        if let Some(prev) = self.parent_of.shift_remove(&ench_id) {
            if let Some(list) = self.by_parent.get_mut(&prev) {
                list.retain(|id| *id != ench_id);
                if list.is_empty() {
                    self.by_parent.shift_remove(&prev);
                }
            }
        }
    }
}

/// 一次快照里某张随从的附魔（cardId 与两个 `TAG_SCRIPT_DATA_NUM`）。
#[derive(Debug, Clone, Default)]
struct Enchants {
    card_ids: Vec<String>,
    script_nums: Vec<i64>,
    script_nums2: Vec<i64>,
}

/// 战棋会话操作。
///
/// 持有 [`BgSession`] 与两份缓存（随从池 VM、附魔反向索引）。方法名与 TS `BgOps` 的公开
/// 面一一对应（蛇形化）；`bg::tracker_bridge` 在 `tracker/bg_api.rs` 上加
/// `impl BgOps for …` 收口。
#[derive(Debug, Default)]
pub struct BgOps {
    session: BgSession,
    ench_idx: EnchIndex,
    pool_cache: Option<BgPoolCache>,
    /// `bg_pool_seen` 修订号（B-12）：只在占用变化时递增，替代每次广播排序拼签名
    pool_seen_rev: u64,
}

impl BgOps {
    /// 空会话。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 只读访问会话（tracker 的视图层 / 战绩落盘需要）。
    #[must_use]
    pub fn session(&self) -> &BgSession {
        &self.session
    }

    /// **借入**调用方持有的会话跑一次调用（所有权收口）。
    ///
    /// `bg_api` 定的所有权是「[`crate::tracker::Tracker`] 持 [`BgSession`]，每次调用借
    /// 出」：`trackerCs` 自己也直接写 `bg.bg_board_buf` / `bg.bg_my_play_minions` 等，
    /// 实现方不能独占它。本结构自己那份 `session` 因此降级为**出借期间的空槽**——
    /// 调用期间它装着调用方的会话，返回前原样换回，两次 `swap` 之间没有任何拷贝。
    ///
    /// `Drop` 守卫保证换回：即便 `f` 恐慌，调用方的会话也不会被留在本结构里。
    ///
    /// 不经本方法直接调 `BgOps::*` 时（如 `crates/hm-golden/tests/bg_vm.rs` 的独立
    /// 重放），本结构仍是自己那份会话的主人，语义不变。
    pub fn with_session<'a, R>(
        &'a mut self,
        session: &'a mut BgSession,
        f: impl FnOnce(&mut Self) -> R,
    ) -> R {
        struct Loan<'g> {
            ops: &'g mut BgOps,
            outer: &'g mut BgSession,
        }
        impl Drop for Loan<'_> {
            fn drop(&mut self) {
                std::mem::swap(&mut self.ops.session, self.outer);
            }
        }
        std::mem::swap(&mut self.session, session);
        let loan = Loan {
            ops: self,
            outer: session,
        };
        f(loan.ops)
    }

    /// 可写访问会话。改动 `bg_pool_seen` 之后必须调用 [`Self::bump_pool_seen_rev`]，
    /// 否则随从池 VM 会命中旧缓存。
    pub fn session_mut(&mut self) -> &mut BgSession {
        &mut self.session
    }

    /// 手工使随从池 VM 缓存失效。
    pub fn bump_pool_seen_rev(&mut self) {
        self.pool_seen_rev = self.pool_seen_rev.wrapping_add(1);
    }

    /// 是否战棋局。
    #[must_use]
    pub fn bg_mode(&self) -> bool {
        self.session.bg_mode
    }

    /// 一局结束后整份换新（TS `Tracker.resetBg`：`this.bg = emptyBgSession()`）。
    pub fn reset_after_game(&mut self) {
        self.session = BgSession::default();
        self.ench_idx = EnchIndex::default();
        self.pool_cache = None;
        self.bump_pool_seen_rev();
    }

    /* ═════════════════════ 事件入口 ═════════════════════ */

    /// 战棋状态机的唯一事件入口。
    ///
    /// 覆盖 `trackerCs` / `tracker` 里所有会写 `bg.*` 的分支；构筑专属分支（牌库模型、
    /// 奥秘、墓地、计数器…）不在这里。
    pub fn handle_game_event(&mut self, ev: &PowerEvent, ctx: &BgContext<'_>) {
        match ev {
            PowerEvent::GameStart { reconnect, .. } => {
                // 客户端内断线重连（L2）：同一局重打 CREATE_GAME，模型必须原样保留
                if reconnect.unwrap_or(false) && ctx.in_game {
                    return;
                }
                self.reset_after_game();
            }
            PowerEvent::GameMeta { game_type, .. } => {
                if is_battlegrounds_type(game_type.as_deref()) {
                    self.session.bg_mode = true;
                }
            }
            PowerEvent::PlayerTeam { player_id, team_id } => {
                self.on_player_team(*player_id, *team_id, ctx);
            }
            PowerEvent::Turn {
                turn,
                current_player_id,
            } => {
                // tracker.ts 在调用 bg 之前已把 game.turn 改成 ev.turn；这里就地对齐，
                // 不让调用方的更新顺序变成隐式契约。
                let ctx = BgContext {
                    turn: *turn,
                    ..*ctx
                };
                self.on_turn(*current_player_id, &ctx);
            }
            PowerEvent::Zone { .. } => self.on_zone(ev, ctx),
            PowerEvent::ControlChange { .. } => self.on_control_change(ev, ctx),
            PowerEvent::Reveal { .. } => self.on_reveal(ev, ctx),
            PowerEvent::EntityTag { .. } => self.on_entity_tag(ev, ctx),
            PowerEvent::PlayerTag {
                player_id,
                tag,
                value,
            } => self.on_player_tag(*player_id, tag, *value),
            PowerEvent::Attack { .. } => self.on_attack(ctx),
            _ => {}
        }
    }

    fn on_player_team(&mut self, player_id: i64, team_id: i64, ctx: &BgContext<'_>) {
        // 战棋 Duo 队伍归属；与 localPlayer 解析无关，立即入表（不进 pending 缓冲）
        let previous = self.session.bg_team_by_pid.insert(player_id, team_id);
        // TEAM_ID 可能晚于首攻冻结盘；冻结盘仍按 playerId 保留，补齐关系后立即重建四盘输入
        if previous != Some(team_id)
            && self.session.bg_board_frozen
            && is_battlegrounds_duo(ctx.game_type)
        {
            self.complete_frozen_duo_team_boards(ctx);
        }
    }

    fn on_turn(&mut self, current_player_id: i64, ctx: &BgContext<'_>) {
        let was_my_turn = self.session.bg_my_turn;
        let now_my_turn = ctx.my_player_id > 0 && current_player_id == ctx.my_player_id;
        self.session.bg_my_turn = now_my_turn;
        if !self.session.bg_mode {
            return;
        }
        // 我方回合结束 → 进入对战阶段，开始收集对手场上随从快照
        if was_my_turn && !now_my_turn {
            self.begin_bg_board_snap(ctx);
        }
        // 我方回合开始 → 结束收集，把缓冲提交到交手英雄 / 全局槽；解冻三连提示
        if !was_my_turn && now_my_turn {
            self.session.bg_in_combat = false;
            self.session.bg_triples_frozen = false;
            self.commit_bg_board_snap(ctx);
            self.refresh_bg_triples_near(ctx);
        }
        self.note_bg_hp_curve(ctx);
    }

    fn on_attack(&mut self, ctx: &BgContext<'_>) {
        if self.session.bg_mode {
            self.session.bg_in_combat = true;
        }
        if self.session.bg_mode && self.session.bg_board_collecting && !self.session.bg_board_frozen
        {
            // 开战触发可能在 begin_bg_board_snap 后、首攻前改属性；双方都在同一冻结点重采样
            self.snapshot_my_combat_board(ctx);
            self.commit_bg_board_snap(ctx);
            self.session.bg_board_frozen = true;
        }
    }

    fn on_player_tag(&mut self, player_id: i64, tag: &str, value: i64) {
        if !self.session.bg_mode {
            return;
        }
        match tag {
            "RESOURCES" => {
                self.session.bg_gold.insert(player_id, value);
            }
            "BACON_NUM_GOLD_NEXT_TURN" | "BACON_GOLD_NEXT_TURN" => {
                self.session.bg_gold_next.insert(player_id, value);
            }
            "BACON_BLOODGEMBUFFATKVALUE" | "BLOOD_GEM_ATK" => {
                self.session.bg_blood_gem_atk.insert(player_id, value);
            }
            "BACON_BLOODGEMBUFFHEALTHVALUE" | "BLOOD_GEM_HEALTH" => {
                self.session.bg_blood_gem_health.insert(player_id, value);
            }
            _ => {}
        }
    }

    /// 战棋会话字段是否仍需维护：战棋局，或 GameType 尚未到达（异常可能先于 GameType）。
    fn bg_env_open(&self, ctx: &BgContext<'_>) -> bool {
        self.session.bg_mode || ctx.game_type.is_none()
    }

    fn on_zone(&mut self, ev: &PowerEvent, ctx: &BgContext<'_>) {
        let PowerEvent::Zone {
            entity_id,
            card_id,
            controller,
            from,
            to,
            premium,
            card_type,
            ..
        } = ev
        else {
            return;
        };
        let explicit_type = explicit_card_type(card_type.as_deref());
        if self.bg_env_open(ctx) {
            if *premium > 0 {
                self.session.bg_premium_entities.insert(*entity_id);
            } else {
                self.session.bg_premium_entities.shift_remove(entity_id);
            }
            if self.session.bg_mode && *controller == ctx.my_player_id && to == "HAND" {
                if let Some(t) = explicit_type {
                    self.session.bg_hand_types.insert(*entity_id, t.to_string());
                }
            } else if from == "HAND" {
                self.session.bg_hand_types.shift_remove(entity_id);
            }
        }
        if self.session.bg_mode {
            self.track_bg_zone(ev, ctx);
        }
        // 环境信息：异常可能出现在 GameType 之前，故 GameType 未知时也扫；已知构筑则跳过（T-23）
        if self.bg_env_open(ctx) {
            self.track_bg_env_zone(*entity_id, card_id, *controller, to, ctx);
        }
    }

    fn on_reveal(&mut self, ev: &PowerEvent, ctx: &BgContext<'_>) {
        let PowerEvent::Reveal {
            entity_id,
            card_id,
            controller,
            zone,
            premium,
            ..
        } = ev
        else {
            return;
        };
        self.note_bg_dark_gift(card_id, ctx);
        if *premium > 0 {
            self.session.bg_premium_entities.insert(*entity_id);
        } else {
            self.session.bg_premium_entities.shift_remove(entity_id);
        }
        if !self.session.bg_mode || zone != "PLAY" || card_id.is_empty() {
            return;
        }
        let card = ctx.cards.bg_card(card_id);
        let card_type = card.as_ref().and_then(|c| c.card_type.as_deref());
        // D5 采集（reveal 无 CARDTYPE，按卡库类型判定）：英雄技能揭示身份
        if card_type == Some("HERO_POWER") && *controller > 0 {
            self.session.bg_hero_power_by_pid.insert(
                *controller,
                BgHeroPower {
                    card_id: card_id.clone(),
                    entity_id: *entity_id,
                },
            );
        }
        let hero_eid = if card_type == Some("HERO") || looks_like_bg_hero(card_id) {
            self.ensure_bg_hero(*entity_id, card_id, *controller, ctx)
        } else {
            self.session.heroes_bg.get(entity_id).map(|h| h.entity_id)
        };
        if let Some(eid) = hero_eid {
            if let Some(hero) = self.session.heroes_bg.get_mut(&eid) {
                if !is_bg_hero_placeholder(card_id) {
                    hero.hero_card_id = card_id.clone();
                }
            }
        }
        let name = card_name(card.as_ref(), card_id);
        let cost = card.as_ref().map_or(0, |c| c.cost);
        if let Some(mine) = self.session.bg_my_play_minions.get_mut(entity_id) {
            mine.card_id = card_id.clone();
            mine.name = name.clone();
            mine.cost = cost;
        }
        if self.session.bg_board_buf.contains_key(entity_id) {
            let refreshed = self.make_bg_board_card(*entity_id, card_id, &name, cost, ctx);
            self.session.bg_board_buf.insert(*entity_id, refreshed);
            if self.session.bg_board_collecting && !self.session.bg_board_frozen {
                self.attach_bg_board_live(ctx);
            }
        }
        if self.session.bg_board_collecting && !self.session.bg_board_frozen {
            let duo_pids: Vec<i64> = self
                .session
                .bg_duo_board_buf
                .iter()
                .filter(|(_, board)| board.contains_key(entity_id))
                .map(|(pid, _)| *pid)
                .collect();
            for pid in duo_pids {
                let refreshed = self.make_bg_board_card(*entity_id, card_id, &name, cost, ctx);
                if let Some(board) = self.session.bg_duo_board_buf.get_mut(&pid) {
                    board.insert(*entity_id, refreshed);
                }
            }
        }
        self.refresh_bg_triples_near(ctx);
    }

    fn on_control_change(&mut self, ev: &PowerEvent, ctx: &BgContext<'_>) {
        let PowerEvent::ControlChange {
            entity_id,
            card_id,
            from_controller,
            to_controller,
            zone,
        } = ev
        else {
            return;
        };
        if !self.session.bg_mode || zone != "PLAY" {
            return;
        }
        let to_me = *to_controller == ctx.my_player_id;
        let from_me = *from_controller == ctx.my_player_id;
        let is_duo = is_battlegrounds_duo(ctx.game_type);
        let mine_before_move = self.session.bg_my_play_minions.get(entity_id).cloned();
        if self.session.bg_board_collecting && is_duo {
            let mut moved: Option<BgBoardCardVM> = None;
            let pids: Vec<i64> = self.session.bg_duo_board_buf.keys().copied().collect();
            for pid in pids {
                if let Some(board) = self.session.bg_duo_board_buf.get_mut(&pid) {
                    if let Some(card) = board.shift_remove(entity_id) {
                        moved = Some(card);
                    }
                }
            }
            if moved.is_none() && from_me {
                if let Some(mine) = mine_before_move.clone() {
                    moved = Some(self.make_bg_board_card(
                        *entity_id,
                        &mine.card_id,
                        &mine.name,
                        mine.cost,
                        ctx,
                    ));
                }
            }
            if let (Some(card), true) = (moved, *to_controller > 0) {
                self.session
                    .bg_duo_board_buf
                    .entry(*to_controller)
                    .or_default()
                    .insert(*entity_id, card);
                self.session.bg_duo_observed_pids.insert(*to_controller);
            }
        }
        if to_me {
            let card = ctx.cards.bg_card(card_id);
            let is_minion = self.session.bg_minion_combat.contains_key(entity_id)
                || card.as_ref().and_then(|c| c.card_type.as_deref()) == Some("MINION");
            if is_minion {
                self.session.bg_my_play_minions.insert(
                    *entity_id,
                    BgPlayMinion {
                        card_id: card_id.clone(),
                        name: card_name(card.as_ref(), card_id),
                        cost: card.as_ref().map_or(0, |c| c.cost),
                    },
                );
            }
            self.session.bg_board_buf.shift_remove(entity_id);
            if self.session.bg_board_collecting && !self.session.bg_board_frozen {
                self.attach_bg_board_live(ctx);
            }
        } else if from_me {
            self.session.bg_my_play_minions.shift_remove(entity_id);
            let live = !is_duo
                && self.session.bg_board_collecting
                && !self.session.bg_board_frozen
                && *to_controller > 0;
            if let (true, Some(mine)) = (live, mine_before_move) {
                if self.session.bg_board_owner_pid == 0 {
                    self.session.bg_board_owner_pid = *to_controller;
                }
                let card =
                    self.make_bg_board_card(*entity_id, &mine.card_id, &mine.name, mine.cost, ctx);
                self.session.bg_board_buf.insert(*entity_id, card);
                self.attach_bg_board_live(ctx);
            }
        }
        if self.session.bg_board_collecting && !self.session.bg_board_frozen {
            self.snapshot_my_combat_board(ctx);
        }
        self.refresh_bg_triples_near(ctx);
    }

    fn on_entity_tag(&mut self, ev: &PowerEvent, ctx: &BgContext<'_>) {
        let PowerEvent::EntityTag {
            entity_id,
            tag,
            value,
            ..
        } = ev
        else {
            return;
        };
        // trackerCs.onEntityTag 里这几支都 `return`，走不到 applyBgTag
        if tag.starts_with("BACON_SUBSET_") {
            apply_bacon_subset_tag(&mut self.session.bg_available_races, tag, *value);
            self.pool_cache = None;
            return;
        }
        if tag == "ZONE_POSITION" {
            if self.session.bg_mode {
                if *value > 0 {
                    self.session.bg_play_pos.insert(*entity_id, *value);
                } else {
                    self.session.bg_play_pos.shift_remove(entity_id);
                }
                if self.session.bg_board_collecting
                    && self.session.bg_board_buf.contains_key(entity_id)
                {
                    self.attach_bg_board_live(ctx);
                }
            }
            return;
        }
        if tag == "COPIED_FROM_ENTITY_ID" || tag == "LINKED_ENTITY" || tag == "EXHAUSTED" {
            return;
        }
        if tag == "PREMIUM" {
            if *value > 0 {
                self.session.bg_premium_entities.insert(*entity_id);
            } else {
                self.session.bg_premium_entities.shift_remove(entity_id);
            }
            return;
        }
        if self.session.bg_mode {
            self.apply_bg_tag(ev, ctx);
        }
    }

    /* ═════════════════════ zone 分支 ═════════════════════ */

    /// 战棋 zone 主路径（TS `trackBgZone`）。
    pub fn track_bg_zone(&mut self, ev: &PowerEvent, ctx: &BgContext<'_>) {
        let PowerEvent::Zone {
            entity_id,
            card_id,
            controller,
            from,
            to,
            card_type,
            ..
        } = ev
        else {
            return;
        };
        let entity_id = *entity_id;
        let controller = *controller;
        let explicit_type = explicit_card_type(card_type.as_deref());
        let is_hero = match explicit_type {
            Some(t) => t == "HERO",
            None => looks_like_bg_hero(card_id),
        };
        // D5：英雄技能/任务奖励按日志符号 CARDTYPE 登记（读不到就不猜）；离场即清理
        if to == "PLAY" && !card_id.is_empty() && controller != 0 {
            match explicit_type {
                Some("HERO_POWER") => {
                    self.session.bg_hero_power_by_pid.insert(
                        controller,
                        BgHeroPower {
                            card_id: card_id.clone(),
                            entity_id,
                        },
                    );
                }
                Some("BATTLEGROUND_QUEST_REWARD") => {
                    self.session.bg_quest_reward_eids.insert(
                        entity_id,
                        BgQuestReward {
                            pid: controller,
                            card_id: card_id.clone(),
                        },
                    );
                }
                _ => {}
            }
        } else if from == "PLAY" && to != "PLAY" {
            self.session.bg_quest_reward_eids.shift_remove(&entity_id);
            if controller != 0 {
                let stale = self
                    .session
                    .bg_hero_power_by_pid
                    .get(&controller)
                    .is_some_and(|hp| hp.entity_id == entity_id);
                if stale {
                    self.session.bg_hero_power_by_pid.shift_remove(&controller);
                }
            }
        }
        // B-14：附魔离场（调用方已 detachEnchant）→ 反向索引同步摘除
        if explicit_type == Some("ENCHANTMENT") && to != "PLAY" && to != "HAND" {
            self.note_enchant_gone(entity_id, ctx);
        }
        // B-15：进墓地 / 移出游戏的实体不会再回到场上，战斗属性条目即刻释放
        if to == "GRAVEYARD" || to == "REMOVEDFROMGAME" {
            self.session.bg_minion_combat.shift_remove(&entity_id);
        }
        if !is_hero {
            self.note_bg_pool_holding(ev, ctx);
        }
        self.note_bg_hero_pick(ev, is_hero, ctx);
        if to == "PLAY" && !card_id.is_empty() && is_hero {
            self.ensure_bg_hero(entity_id, card_id, controller, ctx);
            return;
        }
        if from == "PLAY" && to != "PLAY" {
            self.session.bg_play_pos.shift_remove(&entity_id);
            if self.session.bg_board_collecting {
                self.session.bg_board_buf.shift_remove(&entity_id);
                for board in self.session.bg_duo_board_buf.values_mut() {
                    board.shift_remove(&entity_id);
                }
            }
        }
        self.track_bg_my_play_minion(ev, ctx);
        self.track_bg_shop(ev, ctx);
        // 对手随从首次成批出现：若尚未在收集，也开启一轮（保守：不依赖回合信号）
        if to == "PLAY" && !card_id.is_empty() && controller != ctx.my_player_id && !is_hero {
            self.collect_opp_board_minion(entity_id, card_id, controller, explicit_type, ctx);
        } else if from == "PLAY" && controller != ctx.my_player_id {
            self.session.bg_minion_combat.shift_remove(&entity_id);
        }
    }

    fn collect_opp_board_minion(
        &mut self,
        entity_id: i64,
        card_id: &str,
        controller: i64,
        explicit_type: Option<&str>,
        ctx: &BgContext<'_>,
    ) {
        let card = ctx.cards.bg_card(card_id);
        let card_type = card.as_ref().and_then(|c| c.card_type.as_deref());
        // CARDTYPE 可用时只信日志；缺失时再用卡库，二者都缺才保守兼容合成测试 id
        let rejected = match explicit_type {
            Some(t) => t != "MINION",
            None => card_type.is_some_and(|t| t != "MINION"),
        };
        if rejected {
            return;
        }
        let name = card_name(card.as_ref(), card_id);
        let cost = card.as_ref().map_or(0, |c| c.cost);
        if is_battlegrounds_duo(ctx.game_type) {
            if self.session.bg_board_frozen {
                return;
            }
            // B-27 守卫：队伍关系与交手对手都已知时，只收录本场四人组的随从
            if !self.bg_duo_combat_participant(controller, ctx) {
                return;
            }
            if !self.session.bg_board_collecting {
                self.begin_bg_board_snap(ctx);
            }
            self.session.bg_duo_observed_pids.insert(controller);
            let card = self.make_bg_board_card(entity_id, card_id, &name, cost, ctx);
            self.session
                .bg_duo_board_buf
                .entry(controller)
                .or_default()
                .insert(entity_id, card);
        }
        // Duo：队友随从绝不混入「对手阵容」（否则模拟胜率失真）。
        // 已知交手对手（bgNextOppPid）时仅收对手本人的随从；缺失时排除同队（TEAM_ID）
        let excluded = if self.session.bg_next_opp_pid > 0 {
            controller != self.session.bg_next_opp_pid
        } else {
            self.is_bg_teammate(controller, ctx)
        };
        if excluded || self.session.bg_board_frozen {
            return;
        }
        if !self.session.bg_board_collecting {
            self.begin_bg_board_snap(ctx);
        }
        let card = self.make_bg_board_card(entity_id, card_id, &name, cost, ctx);
        self.session.bg_board_buf.insert(entity_id, card);
        // 战斗中实时刷新，便于 UI 在回合切回前也能看到
        self.attach_bg_board_live(ctx);
    }

    /// B-27：Duo 下 pid 是否属于本场四人组；队伍或对手未知时放行（不猜）。
    #[must_use]
    pub fn bg_duo_combat_participant(&self, pid: i64, ctx: &BgContext<'_>) -> bool {
        if pid <= 0 {
            return false;
        }
        let opp_pid = if self.session.bg_next_opp_pid != 0 {
            self.session.bg_next_opp_pid
        } else {
            self.session.bg_board_owner_pid
        };
        let my_mate = self.session.bg_teammate_of(ctx.my_player_id);
        if opp_pid == 0 || my_mate == 0 {
            return true;
        }
        let opp_mate = self.session.bg_teammate_of(opp_pid);
        if opp_mate == 0 {
            return true;
        }
        pid == ctx.my_player_id || pid == my_mate || pid == opp_pid || pid == opp_mate
    }

    /// 我方场上随从表维护（TS `trackBgMyPlayMinion`）。
    fn track_bg_my_play_minion(&mut self, ev: &PowerEvent, ctx: &BgContext<'_>) {
        let PowerEvent::Zone {
            entity_id,
            card_id,
            controller,
            from,
            to,
            card_type,
            ..
        } = ev
        else {
            return;
        };
        if from == "PLAY" && to != "PLAY" {
            self.session.bg_my_play_minions.shift_remove(entity_id);
            self.session.bg_minion_combat.shift_remove(entity_id);
        }
        if *controller != ctx.my_player_id || card_id.is_empty() || to != "PLAY" {
            return;
        }
        let card = ctx.cards.bg_card(card_id);
        let explicit_type = explicit_card_type(card_type.as_deref());
        let is_minion = match explicit_type {
            Some(t) => t == "MINION",
            None => card.as_ref().and_then(|c| c.card_type.as_deref()) == Some("MINION"),
        };
        if !is_minion {
            return;
        }
        self.session.bg_my_play_minions.insert(
            *entity_id,
            BgPlayMinion {
                card_id: card_id.clone(),
                name: card_name(card.as_ref(), card_id),
                cost: card.as_ref().map_or(0, |c| c.cost),
            },
        );
    }

    /// 鲍勃商店随从（TS `trackBgShop`）。
    fn track_bg_shop(&mut self, ev: &PowerEvent, ctx: &BgContext<'_>) {
        let PowerEvent::Zone {
            entity_id,
            card_id,
            controller,
            from,
            to,
            card_type,
            ..
        } = ev
        else {
            return;
        };
        if from == "PLAY" && to != "PLAY" {
            self.session.bg_shop.shift_remove(entity_id);
        }
        if card_id.is_empty() || to != "PLAY" || !self.is_bg_bob_controller(*controller) {
            return;
        }
        let card = ctx.cards.bg_card_by_alias(card_id);
        let explicit_type = explicit_card_type(card_type.as_deref());
        let is_minion = match explicit_type {
            Some(t) => t == "MINION",
            None => card.as_ref().and_then(|c| c.card_type.as_deref()) == Some("MINION"),
        };
        if !is_minion {
            return;
        }
        self.session.bg_shop.insert(
            *entity_id,
            BgPlayMinion {
                card_id: card_id.clone(),
                name: card_name(card.as_ref(), card_id),
                cost: card.as_ref().map_or(0, |c| c.cost),
            },
        );
    }

    /// cardId 是否像战棋英雄（TS `BgOps.looksLikeBgHero`，被 `trackerCs` 直接调用）。
    ///
    /// 判定本身无状态，实现在 [`crate::bg::session::looks_like_bg_hero`]；这里保留实例方法，
    /// 好让 `impl BgOps for …`（`bg::tracker_bridge`）与 TS 的公开面逐条对上。
    #[must_use]
    pub fn looks_like_bg_hero(&self, card_id: &str) -> bool {
        looks_like_bg_hero(card_id)
    }

    /// 该 pid 的英雄是不是酒馆老板 Bob。
    #[must_use]
    pub fn is_bg_bob_controller(&self, pid: i64) -> bool {
        self.session
            .hero_card_for_player(pid)
            .is_some_and(is_bob_hero_card)
    }

    /// 战棋对局环境：异常 + 饰品 + 已见种族（TS `trackBgEnvZone`）。
    pub fn track_bg_env_zone(
        &mut self,
        entity_id: i64,
        card_id: &str,
        controller: i64,
        to: &str,
        ctx: &BgContext<'_>,
    ) {
        if card_id.is_empty() {
            return;
        }
        let card = ctx.cards.bg_card(card_id);
        let card_type = card.as_ref().and_then(|c| c.card_type.as_deref());
        self.note_bg_dark_gift(card_id, ctx);

        if to == "PLAY" || to == "SETASIDE" {
            if is_bg_anomaly_card(card_type, card_id) {
                if self.session.bg_anomaly_card_id.is_none() {
                    self.session.bg_anomaly_card_id = Some(card_id.to_string());
                }
                return;
            }
            if is_bg_trinket_card(card_type, card_id) {
                self.record_bg_trinket(entity_id, card_id, controller, ctx);
                return;
            }
        }

        // 已见种族仅在战棋局收集（避免普通对局污染）
        if !self.session.bg_mode || looks_like_bg_hero(card_id) {
            return;
        }
        if card_type.is_some_and(|t| t != "MINION") {
            return;
        }
        let Some(card) = card else { return };
        for race in &card.races {
            if !race.is_empty() && race != "ALL" {
                // 与 BACON_SUBSET_* 同一口径（MECHANICAL → MECH，CR-16）
                self.session
                    .bg_seen_races
                    .insert(normalize_bg_race(race).to_string());
            }
        }
    }

    /// 噩梦礼品（Dark Gift）出现即记录（TS `noteBgDarkGift`）。
    ///
    /// B2：判定只看「本局是否真出现过礼品实体/附魔」——卡库的 `DARK_GIFTS` 名单优先，
    /// 名单缺失时退回 BG36 礼品附魔 id 形态。以前按 build 号开窗，整赛季拿不到胜率。
    /// 本版本战斗模拟不移植，这个标记不再改变 VM，只作为会话事实保留。
    pub fn note_bg_dark_gift(&mut self, card_id: &str, ctx: &BgContext<'_>) {
        if card_id.is_empty() || self.session.bg_dark_gift_seen {
            return;
        }
        if !ctx.cards.is_dark_gift(card_id) && !looks_like_dark_gift_id(card_id) {
            return;
        }
        self.session.bg_dark_gift_seen = true;
    }

    fn record_bg_trinket(
        &mut self,
        entity_id: i64,
        card_id: &str,
        controller: i64,
        ctx: &BgContext<'_>,
    ) {
        if ctx.my_player_id > 0 && controller == ctx.my_player_id {
            if !self.session.bg_my_trinkets.contains_key(&entity_id) {
                self.session
                    .bg_my_trinkets
                    .insert(entity_id, card_id.to_string());
            }
            // 我方也挂到英雄条目，便于与对手结构一致
            let my_eid = self
                .session
                .bg_player_hero
                .get(&ctx.my_player_id)
                .copied()
                .unwrap_or(self.session.bg_my_hero_eid);
            if self.session.heroes_bg.contains_key(&my_eid) {
                push_hero_trinket(&mut self.session, my_eid, entity_id, card_id);
            } else {
                self.queue_bg_trinket(controller, entity_id, card_id);
            }
            return;
        }
        // 对手：按 controller(=playerId) 找英雄；找不到则排队
        // （悬停对手价值大，但日志未必暴露对手饰品实体）
        match self.session.bg_player_hero.get(&controller).copied() {
            Some(eid) if self.session.heroes_bg.contains_key(&eid) => {
                push_hero_trinket(&mut self.session, eid, entity_id, card_id);
            }
            _ => self.queue_bg_trinket(controller, entity_id, card_id),
        }
    }

    fn queue_bg_trinket(&mut self, player_id: i64, entity_id: i64, card_id: &str) {
        if player_id <= 0 {
            return;
        }
        self.session
            .bg_pending_trinkets
            .entry(player_id)
            .or_default()
            .insert(entity_id, card_id.to_string());
    }

    fn attach_pending_bg_trinkets(&mut self, hero_eid: i64, player_id: i64) {
        let Some(pending) = self.session.bg_pending_trinkets.shift_remove(&player_id) else {
            return;
        };
        for (entity_id, card_id) in pending {
            push_hero_trinket(&mut self.session, hero_eid, entity_id, &card_id);
        }
    }

    /* ═════════════════════ 随从池占用 ═════════════════════ */

    /// 随从池占用记账（TS `noteBgPoolHolding`，口径见 [`crate::bg::pool`]）。
    pub fn note_bg_pool_holding(&mut self, ev: &PowerEvent, ctx: &BgContext<'_>) {
        let PowerEvent::Zone {
            entity_id,
            card_id,
            controller,
            to,
            card_type,
            ..
        } = ev
        else {
            return;
        };
        if !self.session.bg_mode {
            return;
        }
        let mine = ctx.my_player_id > 0 && *controller == ctx.my_player_id;
        let held = self.session.bg_pool_held.get(entity_id).cloned();
        let to_held_zone = to == "PLAY" || to == "HAND";
        if let Some(held) = held {
            if !to_held_zone {
                // 战斗窗口内的离场是过程态（阵亡 / 收尾），不释放份额。只看 bg_in_combat：
                // bg_board_frozen 首攻置位后留到下场战斗才复位，拿它当守卫会拦下整个
                // 商店阶段的卖出 / 三连（CR-14）
                if self.session.bg_in_combat {
                    return;
                }
                self.session.bg_pool_held.shift_remove(entity_id);
                self.session.bg_pool_counted.shift_remove(entity_id);
                let left = self
                    .session
                    .bg_pool_seen
                    .get(&held.base)
                    .copied()
                    .unwrap_or(0)
                    - held.copies;
                if left > 0 {
                    self.session.bg_pool_seen.insert(held.base, left);
                } else {
                    self.session.bg_pool_seen.shift_remove(&held.base);
                }
                self.bump_pool_seen_rev();
            }
            return;
        }
        if !mine || !to_held_zone || card_id.is_empty() {
            return;
        }
        // 战斗期间我方新进 PLAY 的是战斗克隆 / 召唤物，不占池（CR-14）；
        // 战斗中入手的牌（亡语给牌等）会带进商店，照常计
        if self.session.bg_in_combat && to == "PLAY" {
            return;
        }
        if self.is_bg_bob_controller(*controller) {
            return;
        }
        let explicit_type = explicit_card_type(card_type.as_deref());
        let card = ctx.cards.bg_card(card_id);
        let card_type_of = card.as_ref().and_then(|c| c.card_type.as_deref());
        // 手牌里混着酒馆法术 / 饰品：日志 CARDTYPE 优先，缺失时才用卡库，都不能确认就不计
        let is_minion = match explicit_type {
            Some(t) => t == "MINION",
            None if to == "HAND" => card_type_of == Some("MINION"),
            None => card_type_of.is_none() || card_type_of == Some("MINION"),
        };
        if !is_minion {
            return;
        }
        // 金卡 TB_BaconUps_* 按同名同等级池卡归一（CR-15）
        let (base, golden) = bg_pool_base_of(
            card_id,
            self.session.bg_premium_entities.contains(entity_id),
            ctx.cards,
        );
        let copies = if golden { BG_GOLDEN_POOL_COPIES } else { 1 };
        self.session.bg_pool_held.insert(
            *entity_id,
            BgPoolHold {
                base: base.clone(),
                copies,
            },
        );
        self.session.bg_pool_counted.insert(*entity_id);
        let prev = self.session.bg_pool_seen.get(&base).copied().unwrap_or(0);
        self.session.bg_pool_seen.insert(base, prev + copies);
        self.bump_pool_seen_rev();
    }

    /* ═════════════════════ 英雄注册 ═════════════════════ */

    /// 英雄注册 / 占位迁移（TS `ensureBgHero`）；返回落位的英雄实体 id。
    pub fn ensure_bg_hero(
        &mut self,
        entity_id: i64,
        card_id: &str,
        player_id: i64,
        ctx: &BgContext<'_>,
    ) -> Option<i64> {
        if entity_id == 0 {
            return None;
        }
        // B3-02：占位英雄按「无 cardId 的占位」登记，真英雄到达时走下面的占位迁移
        let card_id = if is_bg_hero_placeholder(card_id) {
            ""
        } else {
            card_id
        };
        let mapped_entity_id = if player_id != 0 {
            self.session.bg_player_hero.get(&player_id).copied()
        } else {
            None
        };
        let mapped_is_placeholder = mapped_entity_id
            .and_then(|eid| self.session.heroes_bg.get(&eid))
            .is_some_and(|h| h.hero_card_id.is_empty());
        // PLAYER_TECH_LEVEL 等标签可能先在 Player 实体上创建无 cardId 占位。
        // 真 HERO 到达时迁移同一对象，保留饰品/等级/历史，且修正 playerId→hero 映射。
        if !card_id.is_empty()
            && mapped_is_placeholder
            && mapped_entity_id.is_some_and(|eid| eid != entity_id)
        {
            let mapped_eid = mapped_entity_id.expect("上一行已判定非空");
            self.migrate_hero_placeholder(mapped_eid, entity_id, card_id, player_id, ctx);
            return Some(entity_id);
        }
        // 无身份的英雄（占位英雄、身份未揭示）到达时，该 pid 已有别的占位：并进那一份，
        // 不另建一条看不见的孤儿条目（B3-02：本地 Player 实体的占位与 PH 占位同属一人）
        if card_id.is_empty()
            && mapped_is_placeholder
            && mapped_entity_id.is_some_and(|eid| eid != entity_id)
            && !self.session.heroes_bg.contains_key(&entity_id)
        {
            return mapped_entity_id;
        }
        if let Some(existing) = self.session.heroes_bg.get_mut(&entity_id) {
            if !card_id.is_empty() && existing.hero_card_id.is_empty() {
                existing.hero_card_id = card_id.to_string();
            }
            if player_id != 0 && existing.player_id == 0 {
                existing.player_id = player_id;
                self.session.bg_player_hero.insert(player_id, entity_id);
                self.attach_pending_bg_trinkets(entity_id, player_id);
            }
            return Some(entity_id);
        }
        // 我方已有真实主英雄时，同 playerId 的后续 HERO 视为重复（如切换皮肤）。
        // bgMyHeroEid 若仍指向无 cardId 的 Player 占位，匿名真英雄必须先建自己的实体。
        let current_my_hero_named = (self.session.bg_my_hero_eid != 0)
            .then(|| self.session.heroes_bg.get(&self.session.bg_my_hero_eid))
            .flatten()
            .is_some_and(|h| !h.hero_card_id.is_empty());
        if player_id != 0
            && player_id == ctx.my_player_id
            && self.session.bg_my_hero_eid != 0
            && self.session.bg_my_hero_eid != entity_id
            && current_my_hero_named
        {
            return None;
        }
        let entry = BgHeroEntry {
            entity_id,
            player_id,
            hero_card_id: card_id.to_string(),
            is_next_opponent: player_id > 0 && player_id == self.session.bg_next_opp_pid,
            ..BgHeroEntry::default()
        };
        self.session.heroes_bg.insert(entity_id, entry);
        self.apply_pending_hero_vitals(entity_id);
        if player_id != 0 {
            // 匿名真英雄实体到达时先保留已有 Player 占位映射；身份揭示后再原子迁移
            let take_mapping = match mapped_entity_id {
                None => true,
                Some(eid) => eid == entity_id || !card_id.is_empty(),
            };
            if take_mapping {
                self.session.bg_player_hero.insert(player_id, entity_id);
                self.attach_pending_bg_trinkets(entity_id, player_id);
            }
        }
        if player_id == ctx.my_player_id && self.session.bg_my_hero_eid == 0 {
            self.session.bg_my_hero_eid = entity_id;
        }
        Some(entity_id)
    }

    fn migrate_hero_placeholder(
        &mut self,
        mapped_eid: i64,
        entity_id: i64,
        card_id: &str,
        player_id: i64,
        ctx: &BgContext<'_>,
    ) {
        let target = self
            .session
            .heroes_bg
            .get(&entity_id)
            .filter(|t| t.entity_id != mapped_eid)
            .cloned();
        let mut mapped = self
            .session
            .heroes_bg
            .shift_remove(&mapped_eid)
            .unwrap_or_default();
        if let Some(target) = target {
            // 真英雄可能先以空 CardID 建立自己的占位；合并而非放弃 Player 占位迁移
            if target.health_known {
                mapped.health = target.health;
                mapped.health_known = true;
            }
            if target.armor != 0 {
                mapped.armor = target.armor;
            }
            if target.damage != 0 {
                mapped.damage = target.damage;
            }
            mapped.tech_level = target.tech_level.or(mapped.tech_level);
            mapped.place = target.place.or(mapped.place);
            mapped.is_next_opponent = target.is_next_opponent || mapped.is_next_opponent;
            mapped.last_board = target.last_board.clone().or(mapped.last_board.take());
            if let Some(boards) = target.boards.as_ref().filter(|b| !b.is_empty()) {
                let mut merged: IndexMap<i64, BgBoardSnap> = mapped
                    .boards
                    .take()
                    .unwrap_or_default()
                    .into_iter()
                    .map(|b| (b.turn, b))
                    .collect();
                for board in boards {
                    merged.insert(board.turn, board.clone());
                }
                let mut list: Vec<BgBoardSnap> = merged.into_values().collect();
                list.sort_by_key(|b| b.turn);
                if list.len() > BG_BOARDS_MAX {
                    list.drain(..list.len() - BG_BOARDS_MAX);
                }
                mapped.boards = Some(list);
            }
            for trinket in target.trinkets.iter().flatten() {
                let trinkets = mapped.trinkets.get_or_insert_with(Vec::new);
                if !trinkets.iter().any(|t| t.entity_id == trinket.entity_id) {
                    trinkets.push(trinket.clone());
                }
            }
            if let Some(tier_ups) = target.tier_ups.as_ref().filter(|t| !t.is_empty()) {
                let mut merged: IndexMap<(i64, i64), BgTierUpVM> = mapped
                    .tier_ups
                    .take()
                    .unwrap_or_default()
                    .into_iter()
                    .map(|item| ((item.tier, item.turn), item))
                    .collect();
                for item in tier_ups {
                    merged.insert((item.tier, item.turn), item.clone());
                }
                let mut list: Vec<BgTierUpVM> = merged.into_values().collect();
                list.sort_by_key(|item| item.turn);
                mapped.tier_ups = Some(list);
            }
            self.session.heroes_bg.shift_remove(&entity_id);
        }
        mapped.entity_id = entity_id;
        mapped.hero_card_id = card_id.to_string();
        mapped.player_id = player_id;
        mapped.is_next_opponent = player_id > 0 && player_id == self.session.bg_next_opp_pid;
        self.session.heroes_bg.insert(entity_id, mapped);
        self.apply_pending_hero_vitals(entity_id);
        self.session.bg_player_hero.insert(player_id, entity_id);
        if self.session.bg_my_hero_eid == mapped_eid || player_id == ctx.my_player_id {
            self.session.bg_my_hero_eid = entity_id;
        }
        self.attach_pending_bg_trinkets(entity_id, player_id);
    }

    /// B3-02：把登记前（手牌期）到达的生命 / 护甲 / 伤害补到英雄条目上。
    fn apply_pending_hero_vitals(&mut self, entity_id: i64) {
        let Some(v) = self.session.bg_hero_vitals_pending.shift_remove(&entity_id) else {
            return;
        };
        let Some(hero) = self.session.heroes_bg.get_mut(&entity_id) else {
            return;
        };
        if let Some(health) = v.health {
            hero.health = health;
            hero.health_known = true;
        }
        if let Some(armor) = v.armor {
            hero.armor = armor;
        }
        if let Some(damage) = v.damage {
            hero.damage = damage;
        }
    }

    /// 手牌期英雄的生命标签先记下（候选英雄上限 4 名，另加少量重掷，容量天然有界）。
    fn note_pending_hero_vital(&mut self, entity_id: i64, tag: &str, value: i64) {
        let v: &mut BgHeroVitals = self
            .session
            .bg_hero_vitals_pending
            .entry(entity_id)
            .or_default();
        match tag {
            "HEALTH" => v.health = Some(value),
            "ARMOR" => v.armor = Some(value),
            _ => v.damage = Some(value),
        }
    }

    /* ═════════════════════ 标签 ═════════════════════ */

    /// 战棋标签（TS `applyBgTag`）。
    pub fn apply_bg_tag(&mut self, ev: &PowerEvent, ctx: &BgContext<'_>) {
        let PowerEvent::EntityTag {
            entity_id,
            controller,
            card_id,
            tag,
            value,
            card_type,
            zone,
        } = ev
        else {
            return;
        };
        match tag.as_str() {
            "ATTACHED" => {
                // 调用方的 applyHandAttach 已更新 enchParent；这里只同步反向索引（B-14）
                self.note_enchant_attached(*entity_id, *value, ctx);
            }
            "HEALTH" | "ARMOR" | "DAMAGE" => {
                // 已登记英雄 / 英雄卡 / ARMOR → 走英雄路径；其余视为随从战斗属性
                let as_hero = tag == "ARMOR"
                    || self.session.heroes_bg.contains_key(entity_id)
                    || card_type.as_deref() == Some("HERO")
                    || (card_type.is_none() && !card_id.is_empty() && looks_like_bg_hero(card_id));
                if as_hero {
                    // 英雄三选一候选在 HAND 里带印刷 HEALTH：只有在场（PLAY）的英雄才登记，
                    // 否则第一个候选会被当成「我的英雄」、真选的反被拒收（CR-17）。
                    // 区缺省（日志没给 ZONE）按旧口径放行
                    if zone.as_deref().is_some_and(|z| z != "PLAY") {
                        // 选定进 PLAY 时日志不重发生命，先记下（B3-02）
                        if !self.session.heroes_bg.contains_key(entity_id) {
                            self.note_pending_hero_vital(*entity_id, tag, *value);
                        }
                        return;
                    }
                    let Some(eid) = self.ensure_bg_hero(*entity_id, card_id, *controller, ctx)
                    else {
                        return;
                    };
                    if let Some(hero) = self.session.heroes_bg.get_mut(&eid) {
                        match tag.as_str() {
                            "HEALTH" => {
                                hero.health = *value;
                                hero.health_known = true;
                            }
                            "ARMOR" => hero.armor = *value,
                            _ => hero.damage = *value,
                        }
                    }
                } else {
                    self.apply_bg_minion_combat_tag(*entity_id, tag, *value, ctx);
                }
            }
            // DEATHRATTLE 布尔 tag 本身不写入缓存：引擎不读该标志，亡语类附加效果经
            // enchParent/enchCards → enchantCardIds 恢复。
            "ATK" | "TAUNT" | "DIVINE_SHIELD" | "POISONOUS" | "VENOMOUS" | "WINDFURY"
            | "MEGA_WINDFURY" | "CLEAVE" | "REBORN" => {
                self.apply_bg_minion_combat_tag(*entity_id, tag, *value, ctx);
            }
            "DEATHRATTLE" => {}
            "PLAYER_TECH_LEVEL" | "PLAYER_LEADERBOARD_PLACE" => {
                self.apply_bg_player_tag(*entity_id, *controller, card_id, tag, *value, ctx);
            }
            "NEXT_OPPONENT_PLAYER_ID" => {
                // 日志挂在我方玩家实体；值=对手 playerId。Duo 里队友的 Player 实体也带这个标签，
                // 只收本地玩家那条，否则队友的交手对手会覆盖我的（CR-19）
                if ctx.my_player_id <= 0 || *controller != ctx.my_player_id {
                    return;
                }
                self.session.bg_next_opp_pid = *value;
                self.refresh_bg_next_opp_flags();
            }
            _ => {}
        }
    }

    fn apply_bg_player_tag(
        &mut self,
        entity_id: i64,
        controller: i64,
        card_id: &str,
        tag: &str,
        value: i64,
        ctx: &BgContext<'_>,
    ) {
        // 这些 tag 通常挂在 Player 实体上；用 controller(=playerId) 找英雄
        let mut hero_eid = self.session.bg_player_hero.get(&controller).copied();
        if hero_eid.is_none_or(|eid| !self.session.heroes_bg.contains_key(&eid)) {
            // 兜底：若 tag 直接打在英雄实体上
            hero_eid = self
                .session
                .heroes_bg
                .contains_key(&entity_id)
                .then_some(entity_id);
        }
        if hero_eid.is_none() && controller != 0 {
            // 英雄尚未注册时先占位（等 zone/HEALTH 补 cardId）
            hero_eid = self.ensure_bg_hero(entity_id, card_id, controller, ctx);
        }
        let Some(eid) = hero_eid else { return };
        let turn = ctx.turn;
        let Some(hero) = self.session.heroes_bg.get_mut(&eid) else {
            return;
        };
        if tag == "PLAYER_TECH_LEVEL" {
            let prev = hero.tech_level;
            hero.tech_level = Some(value);
            if prev.is_some_and(|prev| value > prev) {
                hero.tier_ups
                    .get_or_insert_with(Vec::new)
                    .push(BgTierUpVM { tier: value, turn });
            }
        } else {
            hero.place = Some(value);
        }
    }

    fn apply_bg_minion_combat_tag(
        &mut self,
        entity_id: i64,
        tag: &str,
        value: i64,
        ctx: &BgContext<'_>,
    ) {
        let st = self.session.bg_minion_combat.entry(entity_id).or_default();
        let on = value > 0;
        match tag {
            "ATK" => st.atk = value,
            "HEALTH" => st.health = value,
            "DAMAGE" => st.damage = value,
            "TAUNT" => st.taunt = on,
            "DIVINE_SHIELD" => st.divine_shield = on,
            "POISONOUS" => st.poisonous = on,
            "VENOMOUS" => st.venomous = on,
            "WINDFURY" => {
                st.windfury = on;
                st.windfury_own = on;
            }
            "MEGA_WINDFURY" => {
                // 超级风怒同时视为风怒；关闭时若没有独立 WINDFURY tag 置位，连带清除
                if on {
                    st.mega_windfury = true;
                    st.windfury = true;
                } else {
                    st.mega_windfury = false;
                    if !st.windfury_own {
                        st.windfury = false;
                    }
                }
            }
            "CLEAVE" => st.cleave = on,
            "REBORN" => st.reborn = on,
            _ => {}
        }
        // 定义块收尾现已先发战斗 tag 再发 zone；此处仍刷新已在缓冲里的卡，
        // 覆盖战斗中后到的 TAG_CHANGE。首次攻击后冻结。
        let buffered = self.session.bg_board_buf.get(&entity_id).cloned();
        if let Some(buffered) = buffered {
            if self.session.bg_board_collecting && !self.session.bg_board_frozen {
                let card = self.make_bg_board_card(
                    entity_id,
                    &buffered.card_id,
                    &buffered.name,
                    buffered.cost,
                    ctx,
                );
                self.session.bg_board_buf.insert(entity_id, card);
                self.attach_bg_board_live(ctx);
            }
        }
        if self.session.bg_board_collecting && !self.session.bg_board_frozen {
            let targets: Vec<(i64, BgBoardCardVM)> = self
                .session
                .bg_duo_board_buf
                .iter()
                .filter_map(|(pid, board)| board.get(&entity_id).map(|c| (*pid, c.clone())))
                .collect();
            for (pid, buffered) in targets {
                let card = self.make_bg_board_card(
                    entity_id,
                    &buffered.card_id,
                    &buffered.name,
                    buffered.cost,
                    ctx,
                );
                if let Some(board) = self.session.bg_duo_board_buf.get_mut(&pid) {
                    board.insert(entity_id, card);
                }
            }
        }
    }

    fn refresh_bg_next_opp_flags(&mut self) {
        let next = self.session.bg_next_opp_pid;
        for hero in self.session.heroes_bg.values_mut() {
            hero.is_next_opponent = hero.player_id > 0 && hero.player_id == next;
        }
    }

    /* ═════════════════════ 附魔索引 ═════════════════════ */

    /// `ATTACHED` 标签到达后同步反向索引（TS `noteEnchantAttached`）。
    pub fn note_enchant_attached(&mut self, ench_id: i64, parent_id: i64, ctx: &BgContext<'_>) {
        self.ench_idx.ensure(ctx.ench_parent);
        let prev = self.ench_idx.parent_of.get(&ench_id).copied();
        if prev.is_some_and(|prev| prev != parent_id) {
            self.ench_idx.detach(ench_id);
        }
        if parent_id > 0 && prev != Some(parent_id) {
            self.ench_idx.parent_of.insert(ench_id, parent_id);
            self.ench_idx
                .by_parent
                .entry(parent_id)
                .or_default()
                .push(ench_id);
        }
        self.ench_idx.size = ctx.ench_parent.len();
    }

    /// 附魔离场后从索引摘除（TS `noteEnchantGone`）。
    pub fn note_enchant_gone(&mut self, ench_id: i64, ctx: &BgContext<'_>) {
        self.ench_idx.ensure(ctx.ench_parent);
        self.ench_idx.detach(ench_id);
        self.ench_idx.size = ctx.ench_parent.len();
    }

    /// 附魔 cardId 与其两个 `TAG_SCRIPT_DATA_NUM`（B5）。
    ///
    /// 对应引擎 `BoardEnchantment.tagScriptDataNum1 / 2`：前者是「+N/+N」类附魔的攻击加成，
    /// 后者是生命加成——血宝石附魔把攻与血分记在这两个 tag 上。读不到记 0。
    fn enchants_for(&mut self, entity_id: i64, ctx: &BgContext<'_>) -> Option<Enchants> {
        self.ench_idx.ensure(ctx.ench_parent);
        let children = self.ench_idx.by_parent.get(&entity_id)?;
        if children.is_empty() {
            return None;
        }
        let mut out = Enchants::default();
        for ench_id in children {
            // 逐条按 enchParent 复核：索引陈旧时只漏不错
            if ctx.ench_parent.get(ench_id) != Some(&entity_id) {
                continue;
            }
            let Some(card_id) = ctx.ench_cards.get(ench_id).filter(|id| !id.is_empty()) else {
                continue;
            };
            out.card_ids.push(card_id.clone());
            out.script_nums
                .push(ctx.script_data_num1.get(ench_id).copied().unwrap_or(0));
            out.script_nums2
                .push(ctx.script_data_num2.get(ench_id).copied().unwrap_or(0));
            if out.card_ids.len() >= MAX_BG_ENCHANT_IDS {
                break;
            }
        }
        (!out.card_ids.is_empty()).then_some(out)
    }

    /* ═════════════════════ 盘面快照 ═════════════════════ */

    /// 盘面卡组装（TS `makeBgBoardCard`）。
    pub fn make_bg_board_card(
        &mut self,
        entity_id: i64,
        card_id: &str,
        name: &str,
        cost: i64,
        ctx: &BgContext<'_>,
    ) -> BgBoardCardVM {
        let st = self
            .session
            .bg_minion_combat
            .get(&entity_id)
            .cloned()
            .unwrap_or_default();
        let max_hp = st.health;
        let dmg = st.damage;
        let mut card = BgBoardCardVM {
            card_id: card_id.to_string(),
            name: name.to_string(),
            cost,
            atk: Some(st.atk),
            health: Some((max_hp - dmg).max(0)),
            taunt: st.taunt.then_some(true),
            divine_shield: st.divine_shield.then_some(true),
            poisonous: st.poisonous.then_some(true),
            venomous: st.venomous.then_some(true),
            windfury: st.windfury.then_some(true),
            reborn: st.reborn.then_some(true),
            cleave: st.cleave.then_some(true),
            mega_windfury: st.mega_windfury.then_some(true),
            // 酒馆等级来自卡库（缺数据时留空）
            tech_level: ctx.cards.bg_card(card_id).and_then(|c| c.tech_level),
            enchant_card_ids: None,
            enchant_script_nums: None,
            enchant_script_nums2: None,
        };
        // ATTACHED 表在战棋路径同样填充（调用方不因 bgMode 跳过）
        if let Some(enchants) = self.enchants_for(entity_id, ctx) {
            // 全 0 时不传：让引擎走自己的默认，而不是被一串显式 0 顶掉
            if enchants.script_nums.iter().any(|n| *n > 0) {
                card.enchant_script_nums = Some(enchants.script_nums);
            }
            if enchants.script_nums2.iter().any(|n| *n > 0) {
                card.enchant_script_nums2 = Some(enchants.script_nums2);
            }
            card.enchant_card_ids = Some(enchants.card_ids);
        }
        card
    }

    /// 战斗开始：冻结「差一张」快照并复制我方场上随从（TS `beginBgBoardSnap`）。
    pub fn begin_bg_board_snap(&mut self, ctx: &BgContext<'_>) {
        // 开战前冻结「差一张」快照：战斗克隆/阵亡会搅乱 PLAY 计数
        self.session.bg_triples_frozen = false;
        self.refresh_bg_triples_near(ctx);
        self.session.bg_triples_frozen = true;
        self.session.bg_board_buf.clear();
        self.session.bg_duo_board_buf.clear();
        self.session.bg_duo_observed_pids.clear();
        self.session.bg_duo_combat_boards.clear();
        if ctx.my_player_id > 0 {
            self.session.bg_duo_observed_pids.insert(ctx.my_player_id);
        }
        self.session.bg_board_collecting = true;
        self.session.bg_board_frozen = false;
        // 开始收集对手盘面 = 进入战斗阶段（我方回合结束，或战斗中对手随从先到）
        self.session.bg_in_combat = true;
        self.session.bg_board_owner_pid = self.session.bg_next_opp_pid;
        // 冻结战斗回合号：commit 时 TURN 可能已前进
        self.session.bg_board_snap_turn = ctx.turn;
        self.snapshot_my_combat_board(ctx);
        self.prune_bg_minion_combat(ctx);
    }

    /// 战斗收束：把缓冲提交到交手英雄 / 全局槽（TS `commitBgBoardSnap`）。
    pub fn commit_bg_board_snap(&mut self, ctx: &BgContext<'_>) {
        if !self.session.bg_board_collecting && self.session.bg_board_buf.is_empty() {
            return;
        }
        self.session.bg_board_collecting = false;
        self.commit_bg_duo_boards(ctx);
        let snap = self.bg_board_buf_cards();
        self.session.bg_board_buf.clear();
        self.session.bg_duo_board_buf.clear();
        self.apply_bg_board_snap(snap, ctx);
    }

    /// 战斗中实时刷新对手阵容（TS `attachBgBoardLive`）。
    pub fn attach_bg_board_live(&mut self, ctx: &BgContext<'_>) {
        let snap = self.bg_board_buf_cards();
        self.apply_bg_board_snap(snap, ctx);
    }

    /// 归属成功：更新 `lastBoard` + `boards` 历史（TS `applyBgBoardSnap`）。
    ///
    /// TS 的 `simNow` 参数只控制模拟的即时 / 防抖，模拟不移植后整个参数消失。
    fn apply_bg_board_snap(&mut self, snap: Vec<BgBoardCardVM>, ctx: &BgContext<'_>) {
        let mut target = (self.session.bg_board_owner_pid != 0)
            .then(|| {
                self.session
                    .bg_player_hero
                    .get(&self.session.bg_board_owner_pid)
                    .copied()
            })
            .flatten()
            .filter(|eid| self.session.heroes_bg.contains_key(eid));
        if target.is_none() {
            target = self
                .session
                .heroes_bg
                .values()
                .find(|h| h.is_next_opponent)
                .map(|h| h.entity_id);
        }
        // TS：`const turn = this.bg.bgBoardSnapTurn || this.cs.game.turn`
        // ——开战发生在 turn 0 时 `bgBoardSnapTurn` 是 0（JS 里假值），收战时落的是**当前**回合，
        // 于是同一场战斗会在历史里留下开战与收战两条。这个「怪」行为有金标锁着，照抄。
        let turn = self.commit_turn(ctx);
        match target {
            Some(eid) => {
                let player_id = self
                    .session
                    .heroes_bg
                    .get(&eid)
                    .map_or(0, |hero| hero.player_id);
                self.session.bg_last_combat_opp_pid = player_id;
                self.session.bg_last_board_global_known = false;
                if let Some(hero) = self.session.heroes_bg.get_mut(&eid) {
                    hero.last_board = Some(snap.clone());
                    let boards = hero.boards.get_or_insert_with(Vec::new);
                    append_boards_history(boards, turn, snap);
                }
            }
            None => {
                self.session.bg_last_combat_opp_pid = 0;
                self.session.bg_last_board_global = snap.clone();
                self.session.bg_last_board_global_known = true;
                let mut boards = std::mem::take(&mut self.session.bg_boards_global);
                append_boards_history(&mut boards, turn, snap);
                self.session.bg_boards_global = boards;
            }
        }
    }

    /// 我方场上随从快照（TS `snapshotMyCombatBoard`）。
    pub fn snapshot_my_combat_board(&mut self, ctx: &BgContext<'_>) {
        let mut entries: Vec<(i64, BgPlayMinion)> = self
            .session
            .bg_my_play_minions
            .iter()
            .map(|(eid, info)| (*eid, info.clone()))
            .collect();
        self.sort_by_play_pos(&mut entries, |e| e.0);
        let cards: Vec<BgBoardCardVM> = entries
            .into_iter()
            .map(|(eid, info)| {
                self.make_bg_board_card(eid, &info.card_id, &info.name, info.cost, ctx)
            })
            .collect();
        let turn = if self.session.bg_board_snap_turn != 0 {
            self.session.bg_board_snap_turn
        } else {
            ctx.turn
        };
        self.session.my_combat_board = Some(BgBoardSnap { turn, cards });
    }

    fn bg_board_buf_cards(&self) -> Vec<BgBoardCardVM> {
        let mut entries: Vec<(i64, BgBoardCardVM)> = self
            .session
            .bg_board_buf
            .iter()
            .map(|(eid, card)| (*eid, card.clone()))
            .collect();
        self.sort_by_play_pos(&mut entries, |e| e.0);
        entries.into_iter().map(|(_, card)| card).collect()
    }

    fn bg_duo_board_cards(&self, player_id: i64) -> Vec<BgBoardCardVM> {
        let Some(board) = self.session.bg_duo_board_buf.get(&player_id) else {
            return Vec::new();
        };
        let mut entries: Vec<(i64, BgBoardCardVM)> = board
            .iter()
            .map(|(eid, card)| (*eid, card.clone()))
            .collect();
        self.sort_by_play_pos(&mut entries, |e| e.0);
        entries.into_iter().map(|(_, card)| card).collect()
    }

    /// 按站位排序（缺省 99），同站位按 entityId。
    fn sort_by_play_pos<T>(&self, entries: &mut [T], eid_of: impl Fn(&T) -> i64) {
        entries.sort_by(|a, b| {
            let (ea, eb) = (eid_of(a), eid_of(b));
            let pa = self.session.bg_play_pos.get(&ea).copied().unwrap_or(99);
            let pb = self.session.bg_play_pos.get(&eb).copied().unwrap_or(99);
            pa.cmp(&pb).then(ea.cmp(&eb))
        });
    }

    fn commit_bg_duo_boards(&mut self, ctx: &BgContext<'_>) {
        if !is_battlegrounds_duo(ctx.game_type) {
            return;
        }
        self.session.bg_duo_combat_boards.clear();
        if let Some(mine) = self.session.my_combat_board.clone() {
            self.session
                .bg_duo_combat_boards
                .insert(ctx.my_player_id, mine);
        }
        let opp_pid = self.session.bg_opp_pid();
        // 设计取舍（有测试锁定）：已知四人组中存活但未观测到随从的玩家按「真空盘」落盘，
        // 保证队伍关系齐全时双打模拟总能运行；代价是日志漏盘会把缺数据当空场。
        let mut known: Vec<i64> = self.session.bg_duo_observed_pids.iter().copied().collect();
        for pid in [
            ctx.my_player_id,
            self.session.bg_teammate_of(ctx.my_player_id),
            opp_pid,
            self.session.bg_teammate_of(opp_pid),
        ] {
            if pid > 0 && !known.contains(&pid) {
                known.push(pid);
            }
        }
        let turn = self.commit_turn(ctx);
        for player_id in known {
            if player_id == ctx.my_player_id {
                continue;
            }
            let cards = self.bg_duo_board_cards(player_id);
            self.session
                .bg_duo_combat_boards
                .insert(player_id, BgBoardSnap { turn, cards });
        }
    }

    fn commit_turn(&self, ctx: &BgContext<'_>) -> i64 {
        if self.session.bg_board_snap_turn != 0 {
            self.session.bg_board_snap_turn
        } else {
            ctx.turn
        }
    }

    /// TEAM_ID 补齐后重建四盘（TS `completeFrozenDuoTeamBoards`）。
    pub fn complete_frozen_duo_team_boards(&mut self, ctx: &BgContext<'_>) {
        if !self.session.bg_board_frozen {
            return;
        }
        let opp_pid = self.session.bg_opp_pid();
        let players = [
            ctx.my_player_id,
            self.session.bg_teammate_of(ctx.my_player_id),
            opp_pid,
            self.session.bg_teammate_of(opp_pid),
        ];
        let turn = self.commit_turn(ctx);
        for player_id in players {
            if player_id == 0 || self.session.bg_duo_combat_boards.contains_key(&player_id) {
                continue;
            }
            let hero = self.session.hero_entry_for_player(player_id);
            if bg_hero_eliminated(hero) == Some(true) {
                continue;
            }
            let cards = self.bg_duo_board_cards(player_id);
            self.session
                .bg_duo_combat_boards
                .insert(player_id, BgBoardSnap { turn, cards });
        }
    }

    /// B-15：战斗属性表超过软上限时清掉不在任何活动集合里的条目。
    ///
    /// 手牌与商店随从的属性来自早先的 FULL_ENTITY，进场时不会重发，因此必须保留。
    pub fn prune_bg_minion_combat(&mut self, ctx: &BgContext<'_>) {
        if self.session.bg_minion_combat.len() <= BG_MINION_COMBAT_SOFT_CAP {
            return;
        }
        let mut keep: indexmap::IndexSet<i64> = indexmap::IndexSet::new();
        keep.extend(self.session.bg_my_play_minions.keys().copied());
        keep.extend(ctx.my_hand.keys().copied());
        keep.extend(self.session.bg_shop.keys().copied());
        keep.extend(self.session.bg_board_buf.keys().copied());
        for board in self.session.bg_duo_board_buf.values() {
            keep.extend(board.keys().copied());
        }
        self.session
            .bg_minion_combat
            .retain(|eid, _| keep.contains(eid));
    }

    /* ═════════════════════ 三连 / 英雄选择 / 血线 ═════════════════════ */

    /// 刷新「差一张三连」快照（TS `refreshBgTriplesNear`）。
    pub fn refresh_bg_triples_near(&mut self, ctx: &BgContext<'_>) {
        if self.session.bg_board_collecting || self.session.bg_triples_frozen {
            return;
        }
        self.session.bg_triples_near = self.compute_bg_triples_near(ctx);
    }

    /// 场+手「差一张三连」：非金色 MINION、同 cardId 恰好 2 只（TS `computeBgTriplesNear`）。
    ///
    /// 不含商店（SETASIDE 混杂）；整场战斗冻结，避免 PLAY 克隆/阵亡搅乱。
    #[must_use]
    pub fn compute_bg_triples_near(&self, ctx: &BgContext<'_>) -> Vec<BgCardRefVM> {
        let mut counts: IndexMap<String, (i64, String)> = IndexMap::new();
        let mut seen: indexmap::IndexSet<i64> = indexmap::IndexSet::new();
        for (eid, minion) in &self.session.bg_my_play_minions {
            seen.insert(*eid);
            self.count_triple_candidate(&mut counts, *eid, &minion.card_id, true, ctx);
        }
        for (eid, card_id) in ctx.my_hand {
            if seen.contains(eid) {
                continue;
            }
            let known_minion =
                self.session.bg_hand_types.get(eid).map(String::as_str) == Some("MINION");
            self.count_triple_candidate(&mut counts, *eid, card_id, known_minion, ctx);
        }
        let mut out: Vec<BgCardRefVM> = counts
            .into_iter()
            .filter(|(_, (n, _))| *n == 2)
            .map(|(card_id, (_, name))| BgCardRefVM { card_id, name })
            .collect();
        out.sort_by(|a, b| compare_card_name(&a.name, &b.name));
        out
    }

    fn count_triple_candidate(
        &self,
        counts: &mut IndexMap<String, (i64, String)>,
        entity_id: i64,
        card_id: &str,
        known_minion: bool,
        ctx: &BgContext<'_>,
    ) {
        if card_id.is_empty()
            || self.session.bg_premium_entities.contains(&entity_id)
            || is_golden_card_id(card_id)
        {
            return;
        }
        let card = ctx.cards.bg_card(card_id);
        let card_type = card.as_ref().and_then(|c| c.card_type.as_deref());
        // 已确认 MINION（日志或卡库）优先于 id 启发，避免 BG22_HERO_305t 一类随从被误杀
        if card_type != Some("MINION") && !known_minion && looks_like_bg_hero(card_id) {
            return;
        }
        // 场上 Map 只收 parser 已确认的 MINION；手牌没有 cardType 缓存，必须由卡库确认，
        // 卡库未就绪时宁可不提示，也不能把重复酒馆法术误报成三连
        if !known_minion && card_type != Some("MINION") {
            return;
        }
        let name = card_name(card.as_ref(), card_id);
        let entry = counts.entry(card_id.to_string()).or_insert((0, name));
        entry.0 += 1;
    }

    /// 英雄选择阶段的候选识别（TS `trackBgHeroPick`）。
    pub fn note_bg_hero_pick(&mut self, ev: &PowerEvent, is_hero: bool, ctx: &BgContext<'_>) {
        let PowerEvent::Zone {
            entity_id,
            card_id,
            controller,
            from,
            to,
            ..
        } = ev
        else {
            return;
        };
        if !self.session.bg_mode || ctx.my_player_id <= 0 {
            return;
        }
        if from == "HAND" && to != "HAND" {
            self.session.bg_hero_picks.shift_remove(entity_id);
        }
        if !is_hero || to != "HAND" || *controller != ctx.my_player_id {
            return;
        }
        if ctx.turn > HERO_PICK_MAX_TURN || card_id.is_empty() {
            return;
        }
        if self.is_bg_bob_controller(*controller) {
            return;
        }
        self.session
            .bg_hero_picks
            .insert(*entity_id, card_id.clone());
    }

    /// 血线采样（TS `noteBgHpCurve`）。
    pub fn note_bg_hp_curve(&mut self, ctx: &BgContext<'_>) {
        // B-07：按 playerId 走权威映射，别命中匿名真英雄阶段残留的 Player 占位（health=0）
        let Some(mine_hero) = self.session.hero_entry_for_player(ctx.my_player_id) else {
            return;
        };
        // 与存活判定同一算法；已出局或未知在曲线上记 0（曲线要有点，不能缺项）
        let mine = bg_hero_hp(Some(mine_hero)).unwrap_or(0);
        let opp_pid = if self.session.bg_last_combat_opp_pid != 0 {
            self.session.bg_last_combat_opp_pid
        } else {
            self.session.bg_next_opp_pid
        };
        let opp = self
            .session
            .hero_entry_for_player(opp_pid)
            .map(|hero| bg_hero_hp(Some(hero)).unwrap_or(0));
        let point = BgHpCurvePointVM {
            turn: ctx.turn,
            mine,
            opp,
        };
        snapshot_bg_hp(&mut self.session.bg_hp_curve, point, BG_HP_CURVE_MAX);
    }

    /// pid 是否与我同队（TS `isBgTeammate`）。
    ///
    /// 本体是自由函数 [`is_bg_teammate_of`]：`tracker_bridge` 在 `&self`
    /// 路径（`Tracker::resolve_opp_pid`）上拿不到出借中的会话，必须按 `&BgSession` 调。
    #[must_use]
    pub fn is_bg_teammate(&self, pid: i64, ctx: &BgContext<'_>) -> bool {
        is_bg_teammate_of(&self.session, pid, ctx)
    }

    /// 对手最近阵容（TS `latestOppBoardCards`）。
    ///
    /// 本体是自由函数 [`latest_opp_board_cards_of`]（理由同 [`BgOps::is_bg_teammate`]）。
    #[must_use]
    pub fn latest_opp_board_cards(&self) -> Option<Vec<BgBoardCardVM>> {
        latest_opp_board_cards_of(&self.session)
    }

    /* ═════════════════════ VM ═════════════════════ */

    /// 战棋面板 VM（TS `bgVM`）；非战棋局 `None`。
    ///
    /// **契约变更**：本版本不移植战斗模拟，`sim*` 一律缺省，
    /// `simUnsupportedReason` 恒为 [`BgSimUnsupportedReason::Unsupported`]。
    #[must_use]
    pub fn bg_vm(&self, ctx: &BgContext<'_>) -> Option<BgVM> {
        if !self.session.bg_mode {
            return None;
        }
        let mut heroes = self.hero_vms(ctx);
        self.attach_global_boards(&mut heroes, ctx);
        heroes.sort_by(|a, b| {
            a.place
                .unwrap_or(99)
                .cmp(&b.place.unwrap_or(99))
                .then_with(|| compare_card_name(&a.name, &b.name))
        });
        let mut out = BgVM {
            heroes,
            sim_unsupported_reason: Some(BgSimUnsupportedReason::Unsupported),
            ..BgVM::default()
        };
        out.gold = self.session.bg_gold.get(&ctx.my_player_id).copied();
        out.gold_next = self.session.bg_gold_next.get(&ctx.my_player_id).copied();
        out.blood_gem_atk = self
            .session
            .bg_blood_gem_atk
            .get(&ctx.my_player_id)
            .copied();
        out.blood_gem_health = self
            .session
            .bg_blood_gem_health
            .get(&ctx.my_player_id)
            .copied();
        if !self.session.bg_hp_curve.is_empty() {
            out.hp_curve = Some(self.session.bg_hp_curve.clone());
        }
        if !self.session.bg_shop.is_empty() {
            let mut shop: Vec<CardLiteVM> = self
                .session
                .bg_shop
                .values()
                .map(|m| CardLiteVM {
                    card_id: m.card_id.clone(),
                    name: m.name.clone(),
                    cost: m.cost,
                    ..CardLiteVM::default()
                })
                .collect();
            shop.sort_by(|a, b| {
                a.cost
                    .cmp(&b.cost)
                    .then_with(|| compare_card_name(&a.name, &b.name))
            });
            out.shop = Some(shop);
        }
        if self.session.my_combat_board.is_some() {
            out.my_combat_board = self.session.my_combat_board.clone();
        }
        if is_battlegrounds_duo(ctx.game_type) {
            out.duo_boards = self.duo_boards_vm(ctx);
        }
        if let Some(anomaly) = self.session.bg_anomaly_card_id.as_deref() {
            out.anomaly = Some(BgCardRefVM {
                card_id: anomaly.to_string(),
                name: name_of(ctx, anomaly),
            });
        }
        if !self.session.bg_my_trinkets.is_empty() {
            out.my_trinkets = Some(
                self.session
                    .bg_my_trinkets
                    .values()
                    .map(|id| BgCardRefVM {
                        card_id: id.clone(),
                        name: name_of(ctx, id),
                    })
                    .collect(),
            );
        }
        let hero_picks = bg_hero_picks_vm(&self.session.bg_hero_picks, |id| name_of(ctx, id));
        if !hero_picks.is_empty() {
            out.hero_picks = Some(hero_picks);
        }
        if !self.session.bg_seen_races.is_empty() {
            out.seen_races = Some(sorted_races(&self.session.bg_seen_races));
        }
        if !self.session.bg_available_races.is_empty() {
            out.available_races = Some(sorted_races(&self.session.bg_available_races));
        }
        // B-12：视图模型不改写会话状态。战斗中 / 冻结期读冻结快照，否则纯计算当前值
        let triples = if self.session.bg_board_collecting || self.session.bg_triples_frozen {
            self.session.bg_triples_near.clone()
        } else {
            self.compute_bg_triples_near(ctx)
        };
        if !triples.is_empty() {
            out.triples_near = Some(triples);
        }
        Some(out)
    }

    fn hero_vms(&self, ctx: &BgContext<'_>) -> Vec<BgHeroVM> {
        let mut heroes = Vec::new();
        for hero in self.session.heroes_bg.values() {
            if hero.hero_card_id.is_empty() {
                continue;
            }
            // 过滤酒馆老板 Bob（常见 id）；仍保留其它 TB_BaconShop 英雄
            if hero.hero_card_id == "TB_BaconShop_HERO_PH" || hero.hero_card_id == "TB_BaconShopBob"
            {
                continue;
            }
            // 展示用剩余生命（不含护甲，护甲单独一栏）；与「有效生命」不是同一个量
            let hp = (hero.health - hero.damage).max(0);
            let mut vm = BgHeroVM {
                hero_card_id: hero.hero_card_id.clone(),
                name: name_of(ctx, &hero.hero_card_id),
                health: hp,
                armor: hero.armor,
                effective_health: bg_hero_hp(Some(hero)),
                tech_level: hero.tech_level,
                place: hero.place,
                is_mine: (hero.player_id == ctx.my_player_id).then_some(true),
                is_next_opponent: hero.is_next_opponent.then_some(true),
                is_last_combat_opponent: (hero.player_id > 0
                    && hero.player_id == self.session.bg_last_combat_opp_pid)
                    .then_some(true),
                player_name: ctx.player_names.get(&hero.player_id).cloned(),
                ..BgHeroVM::default()
            };
            if let Some(board) = hero.last_board.as_ref().filter(|b| !b.is_empty()) {
                vm.last_board = Some(board.clone());
            }
            if let Some(boards) = hero.boards.as_ref().filter(|b| !b.is_empty()) {
                vm.boards = Some(boards.clone());
            }
            if let Some(trinkets) = hero.trinkets.as_ref().filter(|t| !t.is_empty()) {
                vm.trinkets = Some(
                    trinkets
                        .iter()
                        .map(|t| BgCardRefVM {
                            card_id: t.card_id.clone(),
                            name: name_of(ctx, &t.card_id),
                        })
                        .collect(),
                );
            }
            if let Some(tier_ups) = hero.tier_ups.as_ref().filter(|t| !t.is_empty()) {
                vm.tier_ups = Some(tier_ups.clone());
            }
            if let Some(hp) = self.session.bg_hero_power_by_pid.get(&hero.player_id) {
                vm.hero_power_card_id = Some(hp.card_id.clone());
            }
            let quests = self.bg_quest_rewards_for_pid(hero.player_id);
            if !quests.is_empty() {
                vm.quest_rewards = Some(quests);
            }
            heroes.push(vm);
        }
        heroes
    }

    /// 无人能挂 `lastBoard` 时，把全局槽附到第一个 `isNextOpponent`，否则第一个对手英雄。
    fn attach_global_boards(&self, heroes: &mut [BgHeroVM], ctx: &BgContext<'_>) {
        let need_board = !self.session.bg_last_board_global.is_empty()
            && !heroes
                .iter()
                .any(|h| h.last_board.as_ref().is_some_and(|b| !b.is_empty()));
        let need_history = !self.session.bg_boards_global.is_empty()
            && !heroes
                .iter()
                .any(|h| h.boards.as_ref().is_some_and(|b| !b.is_empty()));
        if !need_board && !need_history {
            return;
        }
        // B-12：宿主查找以前是 heroes × heroesBg 的 O(n²) 扫描，改为一次建表
        let mut pid_by_hero_card: IndexMap<&str, i64> = IndexMap::new();
        for hero in self.session.heroes_bg.values() {
            if !hero.hero_card_id.is_empty() {
                pid_by_hero_card
                    .entry(hero.hero_card_id.as_str())
                    .or_insert(hero.player_id);
            }
        }
        let host = heroes
            .iter()
            .position(|h| h.is_next_opponent == Some(true))
            .or_else(|| {
                heroes.iter().position(|h| {
                    pid_by_hero_card
                        .get(h.hero_card_id.as_str())
                        .is_some_and(|pid| *pid != ctx.my_player_id)
                })
            })
            .or(if heroes.is_empty() { None } else { Some(0) });
        let Some(host) = host else { return };
        if need_board {
            heroes[host].last_board = Some(self.session.bg_last_board_global.clone());
        }
        if need_history {
            heroes[host].boards = Some(self.session.bg_boards_global.clone());
        }
    }

    fn duo_boards_vm(&self, ctx: &BgContext<'_>) -> Option<BgDuoBoardsVM> {
        let opp_pid = self.session.bg_opp_pid();
        let my_mate = self.session.bg_teammate_of(ctx.my_player_id);
        let opp_mate = self.session.bg_teammate_of(opp_pid);
        let to_duo_board = |player_id: i64| -> Option<BgDuoBoardVM> {
            if player_id == 0 {
                return None;
            }
            let board = self.session.bg_duo_combat_boards.get(&player_id)?;
            let hero_card_id = self.session.hero_card_for_player(player_id);
            Some(BgDuoBoardVM {
                player_id,
                hero_card_id: hero_card_id.map(str::to_string),
                hero_name: hero_card_id.map(|id| name_of(ctx, id)),
                board: board.clone(),
            })
        };
        let my_teammate = to_duo_board(my_mate);
        let opp_teammate = to_duo_board(opp_mate);
        if my_teammate.is_none() && opp_teammate.is_none() {
            return None;
        }
        Some(BgDuoBoardsVM {
            my_teammate,
            opp_teammate,
        })
    }

    /// D5：该 pid 在场的任务奖励 cardId（读不到即空表，不猜）。
    #[must_use]
    pub fn bg_quest_rewards_for_pid(&self, pid: i64) -> Vec<String> {
        if pid == 0 {
            return Vec::new();
        }
        self.session
            .bg_quest_reward_eids
            .values()
            .filter(|q| q.pid == pid)
            .map(|q| q.card_id.clone())
            .take(4)
            .collect()
    }

    /// 随从池 VM（TS `bgPoolVM`）；非战棋局 `None`。
    pub fn bg_pool_vm(&mut self, ctx: &BgContext<'_>) -> Option<BgPoolVM> {
        if !self.session.bg_mode {
            self.pool_cache = None;
            return None;
        }
        let by_tier = ctx.cards.bg_minions_by_tier();
        let is_duo = is_battlegrounds_duo(ctx.game_type);
        let vm = build_bg_pool_vm(
            &self.session,
            &by_tier,
            self.pool_seen_rev,
            is_duo,
            &mut self.pool_cache,
        );
        Some(vm)
    }
}

/* ═════════════════════ 自由函数 ═════════════════════ */

/// `pid` 是否与我同队（TS `isBgTeammate`），按显式会话。
#[must_use]
pub fn is_bg_teammate_of(session: &BgSession, pid: i64, ctx: &BgContext<'_>) -> bool {
    if pid == 0 || pid == ctx.my_player_id {
        return false;
    }
    let Some(mine) = session.bg_team_by_pid.get(&ctx.my_player_id) else {
        return false;
    };
    session.bg_team_by_pid.get(&pid) == Some(mine)
}

/// 对手最近阵容（TS `latestOppBoardCards`），按显式会话。
#[must_use]
pub fn latest_opp_board_cards_of(session: &BgSession) -> Option<Vec<BgBoardCardVM>> {
    let locked_pid = if session.bg_board_owner_pid != 0 {
        session.bg_board_owner_pid
    } else {
        session.bg_last_combat_opp_pid
    };
    if locked_pid != 0 {
        let locked = session.hero_entry_for_player(locked_pid);
        if let Some(last) = locked.and_then(|h| h.last_board.clone()) {
            return Some(last);
        }
        return latest_board_cards(locked.and_then(|h| h.boards.as_deref()));
    }
    let next = session.heroes_bg.values().find(|h| h.is_next_opponent);
    if let Some(last) = next.and_then(|h| h.last_board.clone()) {
        return Some(last);
    }
    if let Some(cards) = latest_board_cards(next.and_then(|h| h.boards.as_deref())) {
        return Some(cards);
    }
    if session.bg_last_board_global_known {
        return Some(session.bg_last_board_global.clone());
    }
    None
}

/// 日志 `CARDTYPE`：`INVALID` 与缺省同义（TS 的 `ev.cardType && ev.cardType !== 'INVALID'`）。
fn explicit_card_type(card_type: Option<&str>) -> Option<&str> {
    card_type.filter(|t| !t.is_empty() && *t != "INVALID")
}

fn card_name(card: Option<&BgCard>, card_id: &str) -> String {
    card.map(|c| c.name.clone())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| card_id.to_string())
}

/// TS 里到处都是的 `this.cardsDb.get(id)?.name ?? id`。
fn name_of(ctx: &BgContext<'_>, card_id: &str) -> String {
    card_name(ctx.cards.bg_card(card_id).as_ref(), card_id)
}

fn sorted_races(set: &std::collections::BTreeSet<String>) -> Vec<String> {
    // BTreeSet 本就是码点序 = compareKey；这里显式再走一遍比较器，免得日后换容器时口径漂移
    let mut out: Vec<String> = set.iter().cloned().collect();
    out.sort_by(|a, b| compare_key(a, b));
    out
}

fn append_boards_history(list: &mut Vec<BgBoardSnap>, turn: i64, cards: Vec<BgBoardCardVM>) {
    let entry = BgBoardSnap { turn, cards };
    match list.iter().position(|b| b.turn == turn) {
        Some(at) => list[at] = entry,
        None => list.push(entry),
    }
    while list.len() > BG_BOARDS_MAX {
        list.remove(0);
    }
}

fn latest_board_cards(boards: Option<&[BgBoardSnap]>) -> Option<Vec<BgBoardCardVM>> {
    let boards = boards?;
    if boards.is_empty() {
        return None;
    }
    let mut sorted: Vec<&BgBoardSnap> = boards.iter().collect();
    sorted.sort_by_key(|b| std::cmp::Reverse(b.turn));
    sorted.first().map(|b| b.cards.clone())
}

fn push_hero_trinket(session: &mut BgSession, hero_eid: i64, entity_id: i64, card_id: &str) {
    let Some(hero) = session.heroes_bg.get_mut(&hero_eid) else {
        return;
    };
    let trinkets = hero.trinkets.get_or_insert_with(Vec::new);
    if trinkets.iter().any(|t| t.entity_id == entity_id) {
        return;
    }
    trinkets.push(BgTrinketRef {
        entity_id,
        card_id: card_id.to_string(),
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cards_db::{BgMinionPool, CardData, CardPoolFormat, RelatedGroups};
    use std::sync::Arc;

    /// 最小卡库：只喂战棋要的四项（type / name / cost / races / techLevel）。
    ///
    /// [`CardsDb`] 的查表面统一成 `Option<&CardData>`，
    /// `bg_card` / `bg_card_by_alias` 由 trait 默认实现从它投影，这里只存 `CardData`。
    #[derive(Debug, Default)]
    struct FakeDb {
        cards: IndexMap<String, CardData>,
        dark_gifts: Vec<String>,
        /// 带 techLevel 但不在随从池里的卡（金卡 `TB_BaconUps_*` 之类）。
        not_pool: Vec<String>,
    }

    impl FakeDb {
        fn with(mut self, id: &str, card_type: &str, cost: i64, tier: Option<i64>) -> Self {
            self.cards.insert(
                id.to_string(),
                CardData {
                    id: id.to_string(),
                    name: format!("卡{id}"),
                    cost,
                    card_type: Some(card_type.to_string()),
                    tech_level: tier,
                    ..CardData::default()
                },
            );
            self
        }

        fn with_races(mut self, id: &str, tier: i64, races: &[&str]) -> Self {
            self.cards.insert(
                id.to_string(),
                CardData {
                    id: id.to_string(),
                    name: format!("卡{id}"),
                    card_type: Some("MINION".into()),
                    races: Some(races.iter().map(|r| (*r).to_string()).collect()),
                    tech_level: Some(tier),
                    ..CardData::default()
                },
            );
            self
        }
    }

    impl CardsDb for FakeDb {
        fn get(&self, card_id: &str) -> Option<&CardData> {
            self.cards.get(card_id)
        }
        /// 假库不建别名索引：与合并前 `bg_card_by_alias == bg_card` 的口径一致。
        fn get_by_alias(&self, card_id: &str) -> Option<&CardData> {
            self.cards.get(card_id)
        }
        fn get_by_dbf(&self, _dbf_id: i64) -> Option<&CardData> {
            None
        }
        fn related_groups_of(&self, _card_id: &str) -> RelatedGroups {
            RelatedGroups::default()
        }
        fn secrets_of_class(&self, _class: &str, _format: CardPoolFormat) -> Vec<CardData> {
            Vec::new()
        }
        fn collectible_pool(
            &self,
            _filter: &crate::rules::gen_pool::GenPoolFilter,
            _format: crate::cards_db::CardPoolFormat,
            _klass: Option<&str>,
        ) -> Vec<CardData> {
            Vec::new()
        }
        fn class_of(&self, _card_id: &str) -> Option<String> {
            None
        }
        fn is_dark_gift(&self, card_id: &str) -> bool {
            self.dark_gifts.iter().any(|id| id == card_id)
        }
        fn pool_looks_like_dark_gifts(&self, _ids: &[&str]) -> bool {
            false
        }
        fn special_pool_key(&self, _ids: &[&str]) -> Option<String> {
            None
        }
        fn is_standard_set(&self, _set: &str) -> bool {
            false
        }
        fn bg_minions_by_tier(&self) -> BgMinionPool {
            let mut buckets: IndexMap<i64, Vec<BgCard>> = IndexMap::new();
            for card in self.cards.values() {
                if self.not_pool.contains(&card.id) {
                    continue;
                }
                let Some(tier) = card.tech_level else {
                    continue;
                };
                buckets.entry(tier).or_default().push(card.to_bg_card());
            }
            Arc::new(buckets)
        }
    }

    /// 上下文字段单独一层：`ops` 与 `cs` 是两个字段，借用互不相干
    /// （`h.ops.bg_pool_vm(&h.cs.ctx(db))` 才借得动）。
    #[derive(Debug, Default)]
    struct Cs {
        my_hand: IndexMap<i64, String>,
        player_names: IndexMap<i64, String>,
        empty_i64: IndexMap<i64, i64>,
        empty_str: IndexMap<i64, String>,
        game_type: String,
        turn: i64,
    }

    impl Cs {
        fn ctx<'a>(&'a self, cards: &'a dyn CardsDb) -> BgContext<'a> {
            BgContext {
                cards,
                my_player_id: 1,
                game_type: Some(&self.game_type),
                turn: self.turn,
                in_game: true,
                my_hand: &self.my_hand,
                player_names: &self.player_names,
                ench_parent: &self.empty_i64,
                ench_cards: &self.empty_str,
                script_data_num1: &self.empty_i64,
                script_data_num2: &self.empty_i64,
                catchup: false,
            }
        }
    }

    struct Harness {
        ops: BgOps,
        cs: Cs,
    }

    impl Harness {
        fn new(game_type: &str) -> Self {
            let mut ops = BgOps::new();
            ops.session_mut().bg_mode = true;
            Self {
                ops,
                cs: Cs {
                    game_type: game_type.to_string(),
                    ..Cs::default()
                },
            }
        }

        fn feed(&mut self, db: &dyn CardsDb, ev: &PowerEvent) {
            self.ops.handle_game_event(ev, &self.cs.ctx(db));
        }
    }

    fn zone(entity_id: i64, card_id: &str, controller: i64, from: &str, to: &str) -> PowerEvent {
        PowerEvent::Zone {
            entity_id,
            card_id: card_id.to_string(),
            controller,
            from: from.to_string(),
            to: to.to_string(),
            during_mulligan: false,
            being_played: false,
            setup_phase: false,
            premium: 0,
            creator_card_id: None,
            creator_dbf_id: None,
            from_controller: None,
            secret_triggered: None,
            dormant: None,
            deathrattle: None,
            reborn: None,
            card_type: Some("MINION".to_string()),
            identity_changed: None,
            synthesized_snapshot: None,
            secret_triggered_in_play: None,
        }
    }

    fn tag(entity_id: i64, controller: i64, card_id: &str, tag: &str, value: i64) -> PowerEvent {
        PowerEvent::EntityTag {
            entity_id,
            controller,
            card_id: card_id.to_string(),
            tag: tag.to_string(),
            value,
            card_type: None,
            zone: Some("PLAY".to_string()),
        }
    }

    /// B1：只记我方占用（对手每场战斗都是新建实体，计进去只会越打越离谱）。
    #[test]
    fn pool_holding_counts_my_side_only() {
        let db = FakeDb::default().with("BG_A", "MINION", 0, Some(1));
        let mut h = Harness::new("GT_BATTLEGROUNDS");
        h.feed(&db, &zone(50, "BG_A", 1, "HAND", "PLAY"));
        assert_eq!(h.ops.session().bg_pool_seen.get("BG_A"), Some(&1));
        // 对手的同名随从不计（它同时会开一轮盘面收集，这是 TS 的既有行为）
        h.feed(&db, &zone(51, "BG_A", 2, "CREATED", "PLAY"));
        assert_eq!(h.ops.session().bg_pool_seen.get("BG_A"), Some(&1));
        assert!(
            h.ops.session().bg_board_collecting,
            "对手随从进场即开始收集"
        );
    }

    /// B1：卖出 / 回手自动回补——日志里并没有「卖出」这个事件，靠的就是离场释放。
    #[test]
    fn pool_holding_refunds_on_leave() {
        let db = FakeDb::default().with("BG_A", "MINION", 0, Some(1));
        let mut h = Harness::new("GT_BATTLEGROUNDS");
        h.feed(&db, &zone(50, "BG_A", 1, "HAND", "PLAY"));
        assert_eq!(h.ops.session().bg_pool_seen.get("BG_A"), Some(&1));
        h.feed(&db, &zone(50, "BG_A", 1, "PLAY", "SETASIDE"));
        assert_eq!(h.ops.session().bg_pool_seen.get("BG_A"), None);
    }

    /// 三连守恒：金卡占 3 份。
    #[test]
    fn golden_minion_holds_three_copies() {
        let db = FakeDb::default().with("BG_A", "MINION", 0, Some(1));
        let mut h = Harness::new("GT_BATTLEGROUNDS");
        h.feed(&db, &zone(60, "BG_A_G", 1, "HAND", "PLAY"));
        assert_eq!(
            h.ops.session().bg_pool_seen.get("BG_A"),
            Some(&BG_GOLDEN_POOL_COPIES),
            "金卡按基础 id 记 3 份"
        );
    }

    /// 战斗窗口内的离场是过程态，不释放份额（否则「余 n」会在每场战斗里来回跳）。
    #[test]
    fn combat_window_does_not_refund_pool_holding() {
        let db = FakeDb::default().with("BG_A", "MINION", 0, Some(1));
        let mut h = Harness::new("GT_BATTLEGROUNDS");
        h.feed(&db, &zone(50, "BG_A", 1, "HAND", "PLAY"));
        h.ops.session_mut().bg_in_combat = true;
        h.feed(&db, &zone(50, "BG_A", 1, "PLAY", "GRAVEYARD"));
        assert_eq!(
            h.ops.session().bg_pool_seen.get("BG_A"),
            Some(&1),
            "战斗中阵亡不回补"
        );
        h.ops.session_mut().bg_in_combat = false;
        h.feed(&db, &zone(50, "BG_A", 1, "PLAY", "GRAVEYARD"));
        assert_eq!(h.ops.session().bg_pool_seen.get("BG_A"), None);
    }

    /// 按可用部落过滤 + Duo 的「余 n」不可信标记。
    #[test]
    fn pool_vm_filters_races_and_flags_duo_doubt() {
        let db = FakeDb::default()
            .with_races("BG_M", 1, &["MURLOC"])
            .with_races("BG_K", 1, &["MECH"])
            .with_races("BG_N", 1, &[]);
        let mut h = Harness::new("GT_BATTLEGROUNDS");
        // 部落未知 → 不过滤
        let vm = h.ops.bg_pool_vm(&h.cs.ctx(&db)).expect("战棋局必有池");
        assert_eq!(vm.tiers[0].minions.len(), 3);
        assert_eq!(vm.remaining_doubt, None);
        assert_eq!(vm.tiers[0].minions[0].remaining, Some(15), "T1 共 15 份");

        h.ops
            .session_mut()
            .bg_available_races
            .insert("MECH".to_string());
        h.ops.bump_pool_seen_rev();
        let vm = h.ops.bg_pool_vm(&h.cs.ctx(&db)).expect("池");
        let ids: Vec<&str> = vm.tiers[0]
            .minions
            .iter()
            .map(|m| m.card_id.as_str())
            .collect();
        assert_eq!(
            ids,
            vec!["BG_K", "BG_N"],
            "轮出的鱼人不再占列表，中立恒保留"
        );

        let mut duo = Harness::new("GT_BATTLEGROUNDS_DUO");
        let vm = duo.ops.bg_pool_vm(&duo.cs.ctx(&db)).expect("池");
        assert_eq!(
            vm.remaining_doubt,
            Some(crate::types::BgPoolRemainingDoubt::Duo)
        );
        assert_eq!(
            vm.tiers[0].minions[0].remaining, None,
            "Duo 下份数表不可信，隐藏数字"
        );
    }

    /// 契约：本构建不提供战斗模拟。
    #[test]
    fn bg_vm_always_reports_simulation_unsupported() {
        let db = FakeDb::default();
        let h = Harness::new("GT_BATTLEGROUNDS");
        let vm = h.ops.bg_vm(&h.cs.ctx(&db)).expect("战棋局必有 VM");
        assert_eq!(
            vm.sim_unsupported_reason,
            Some(BgSimUnsupportedReason::Unsupported)
        );
        assert!(vm.sim_result.is_none());
        assert!(vm.sim_tiers.is_none());
        assert!(vm.sim_context.is_none());
        assert!(vm.sim_unknown_inputs.is_none());
        assert!(vm.sim_unsupported_trinkets.is_none());

        let mut off = BgOps::new();
        assert!(off.bg_vm(&h.cs.ctx(&db)).is_none(), "非战棋局 VM 为 null");
        assert!(off.bg_pool_vm(&h.cs.ctx(&db)).is_none());
    }

    /// 英雄选择候选只在对局早期收；选定后离手即清。
    #[test]
    fn hero_picks_only_before_turn_cutoff() {
        let db = FakeDb::default();
        let mut h = Harness::new("GT_BATTLEGROUNDS");
        let mut hero_zone = zone(70, "TB_BaconShop_HERO_11", 1, "CREATED", "HAND");
        if let PowerEvent::Zone { card_type, .. } = &mut hero_zone {
            *card_type = Some("HERO".to_string());
        }
        h.feed(&db, &hero_zone);
        assert_eq!(h.ops.session().bg_hero_picks.len(), 1);

        // 选定：离开 HAND 即从候选里摘掉
        let mut chosen = zone(70, "TB_BaconShop_HERO_11", 1, "HAND", "PLAY");
        if let PowerEvent::Zone { card_type, .. } = &mut chosen {
            *card_type = Some("HERO".to_string());
        }
        h.feed(&db, &chosen);
        assert!(h.ops.session().bg_hero_picks.is_empty());

        // 局中换皮肤不算候选
        h.cs.turn = HERO_PICK_MAX_TURN + 1;
        h.feed(&db, &hero_zone);
        assert!(h.ops.session().bg_hero_picks.is_empty());
    }

    /// Dark Gift：卡库名单优先，名单缺失时退回 BG36 礼品附魔 id 形态。
    #[test]
    fn dark_gift_falls_back_to_id_shape() {
        let db = FakeDb::default();
        let mut h = Harness::new("GT_BATTLEGROUNDS");
        let ctx_db: &dyn CardsDb = &db;
        h.ops.note_bg_dark_gift("BG36_110", &h.cs.ctx(ctx_db));
        assert!(!h.ops.session().bg_dark_gift_seen);
        h.ops
            .note_bg_dark_gift("BG36_MidGameEffect_007e", &h.cs.ctx(ctx_db));
        assert!(h.ops.session().bg_dark_gift_seen);

        let listed = FakeDb {
            dark_gifts: vec!["WHATEVER".into()],
            ..FakeDb::default()
        };
        let mut h2 = Harness::new("GT_BATTLEGROUNDS");
        let listed_db: &dyn CardsDb = &listed;
        h2.ops.note_bg_dark_gift("WHATEVER", &h2.cs.ctx(listed_db));
        assert!(h2.ops.session().bg_dark_gift_seen);
    }

    /// 血线与英雄行都走 `bg_hero_hp` 这**唯一**一份有效生命算法。
    #[test]
    fn hp_curve_and_hero_row_share_one_effective_health() {
        let db = FakeDb::default();
        let mut h = Harness::new("GT_BATTLEGROUNDS");
        h.feed(&db, &tag(10, 1, "TB_BaconShop_HERO_01", "HEALTH", 40));
        h.feed(&db, &tag(10, 1, "TB_BaconShop_HERO_01", "DAMAGE", 12));
        h.feed(&db, &tag(10, 1, "TB_BaconShop_HERO_01", "ARMOR", 5));
        h.cs.turn = 3;
        let ctx_db: &dyn CardsDb = &db;
        h.ops.note_bg_hp_curve(&h.cs.ctx(ctx_db));
        let vm = h.ops.bg_vm(&h.cs.ctx(ctx_db)).expect("VM");
        assert_eq!(vm.heroes[0].health, 28, "展示用剩余生命不含护甲");
        assert_eq!(vm.heroes[0].armor, 5);
        assert_eq!(vm.heroes[0].effective_health, Some(33));
        assert_eq!(
            vm.hp_curve.as_deref(),
            Some(
                &[BgHpCurvePointVM {
                    turn: 3,
                    mine: 33,
                    opp: None
                }][..]
            ),
            "血线记的是有效生命，与英雄行同一算法"
        );
    }

    /// `NEXT_OPPONENT_PLAYER_ID` 改的是全体英雄的「下个对手」标记。
    #[test]
    fn next_opponent_flag_is_refreshed_for_all_heroes() {
        let db = FakeDb::default();
        let mut h = Harness::new("GT_BATTLEGROUNDS");
        h.feed(&db, &tag(10, 1, "TB_BaconShop_HERO_01", "HEALTH", 40));
        h.feed(&db, &tag(11, 2, "TB_BaconShop_HERO_02", "HEALTH", 40));
        h.feed(&db, &tag(12, 3, "TB_BaconShop_HERO_03", "HEALTH", 40));
        h.feed(&db, &tag(2, 1, "", "NEXT_OPPONENT_PLAYER_ID", 3));
        let flagged: Vec<i64> = h
            .ops
            .session()
            .heroes_bg
            .values()
            .filter(|hero| hero.is_next_opponent)
            .map(|hero| hero.player_id)
            .collect();
        assert_eq!(flagged, vec![3]);
        h.feed(&db, &tag(2, 1, "", "NEXT_OPPONENT_PLAYER_ID", 2));
        let flagged: Vec<i64> = h
            .ops
            .session()
            .heroes_bg
            .values()
            .filter(|hero| hero.is_next_opponent)
            .map(|hero| hero.player_id)
            .collect();
        assert_eq!(flagged, vec![2], "旧标记必须清掉");
    }

    /// 一局结束整份换新。
    #[test]
    fn reset_after_game_clears_everything() {
        let db = FakeDb::default().with("BG_A", "MINION", 0, Some(1));
        let mut h = Harness::new("GT_BATTLEGROUNDS");
        h.feed(&db, &zone(50, "BG_A", 1, "HAND", "PLAY"));
        assert!(!h.ops.session().bg_pool_seen.is_empty());
        h.ops.reset_after_game();
        assert!(h.ops.session().bg_pool_seen.is_empty());
        assert!(!h.ops.bg_mode());
        assert!(h.ops.session().heroes_bg.is_empty());
    }

    fn turn(current_player_id: i64) -> PowerEvent {
        PowerEvent::Turn {
            turn: 0,
            current_player_id,
        }
    }

    fn attack() -> PowerEvent {
        PowerEvent::Attack {
            attacker_controller: 1,
            attacker_is_hero: false,
            target_controller: 2,
            target_is_hero: false,
            target_has_divine_shield: None,
        }
    }

    /// 一轮「商店 → 战斗 → 商店」：返回时已回到我方回合（商店阶段）。
    fn run_one_combat(h: &mut Harness, db: &dyn CardsDb) {
        h.feed(db, &turn(2)); // 我方回合结束 → 战斗
        h.feed(db, &attack()); // 首攻冻结盘面
        h.feed(db, &turn(1)); // 我方回合开始 → 商店
    }

    /// CR-14：首攻置位的 `bg_board_frozen` 一直留到下个战斗，商店阶段卖出也被当成
    /// 「战斗过程态」拦下 → 卖出不回补。释放守卫只看 `bg_in_combat`。
    #[test]
    fn shop_phase_after_combat_refunds_sold_minion() {
        let db = FakeDb::default().with("BG_A", "MINION", 0, Some(1));
        let mut h = Harness::new("GT_BATTLEGROUNDS");
        h.feed(&db, &turn(1));
        h.feed(&db, &zone(50, "BG_A", 1, "HAND", "PLAY"));
        run_one_combat(&mut h, &db);
        assert!(!h.ops.session().bg_in_combat, "回到商店即出战斗");
        h.feed(&db, &zone(50, "BG_A", 1, "PLAY", "SETASIDE"));
        assert_eq!(
            h.ops.session().bg_pool_seen.get("BG_A"),
            None,
            "战后商店阶段卖出必须回补"
        );
    }

    /// CR-14：战后商店阶段三连——3 张普通离场 −3、金卡入手 +3，净 3 份（余 12，不是 9）。
    #[test]
    fn triple_in_shop_after_combat_holds_three_copies() {
        let db = FakeDb::default().with("BG_A", "MINION", 0, Some(1));
        let mut h = Harness::new("GT_BATTLEGROUNDS");
        h.feed(&db, &turn(1));
        h.feed(&db, &zone(50, "BG_A", 1, "HAND", "PLAY"));
        h.feed(&db, &zone(51, "BG_A", 1, "HAND", "PLAY"));
        run_one_combat(&mut h, &db);
        h.feed(&db, &zone(52, "BG_A", 1, "SETASIDE", "HAND"));
        for eid in [50, 51, 52] {
            h.feed(
                &db,
                &zone(
                    eid,
                    "BG_A",
                    1,
                    if eid == 52 { "HAND" } else { "PLAY" },
                    "SETASIDE",
                ),
            );
        }
        h.feed(&db, &zone(60, "BG_A_G", 1, "SETASIDE", "HAND"));
        assert_eq!(
            h.ops.session().bg_pool_seen.get("BG_A"),
            Some(&BG_GOLDEN_POOL_COPIES)
        );
        let vm = h.ops.bg_pool_vm(&h.cs.ctx(&db)).expect("池");
        assert_eq!(vm.tiers[0].minions[0].remaining, Some(12));
    }

    /// CR-14：战斗窗口内我方新进 PLAY 的实体是战斗克隆 / 召唤物，不新增占用；
    /// 战斗中阵亡的原占用照旧不释放。
    #[test]
    fn combat_clones_do_not_add_holding() {
        let db = FakeDb::default().with("BG_A", "MINION", 0, Some(1));
        let mut h = Harness::new("GT_BATTLEGROUNDS");
        h.feed(&db, &turn(1));
        h.feed(&db, &zone(50, "BG_A", 1, "HAND", "PLAY"));
        h.feed(&db, &turn(2));
        assert!(h.ops.session().bg_in_combat, "我方回合结束即进战斗");
        h.feed(&db, &zone(90, "BG_A", 1, "SETASIDE", "PLAY"));
        h.feed(&db, &attack());
        h.feed(&db, &zone(91, "BG_A", 1, "SETASIDE", "PLAY"));
        h.feed(&db, &zone(50, "BG_A", 1, "PLAY", "GRAVEYARD"));
        h.feed(&db, &zone(90, "BG_A", 1, "PLAY", "GRAVEYARD"));
        assert_eq!(h.ops.session().bg_pool_seen.get("BG_A"), Some(&1));
        h.feed(&db, &turn(1));
        h.feed(&db, &zone(91, "BG_A", 1, "PLAY", "SETASIDE"));
        assert_eq!(
            h.ops.session().bg_pool_seen.get("BG_A"),
            Some(&1),
            "克隆从未计入，战后离场也不该扣回"
        );
    }

    /// CR-16：`BACON_SUBSET_MECHANICAL` 归一成 `MECH`，卡库随从种族是 `MECHANICAL`——
    /// 本局有机械时机械随从不能整档消失；「已见种族」也按同一口径记。
    #[test]
    fn mech_subset_keeps_mechanical_minions_in_pool() {
        let db = FakeDb::default()
            .with_races("BG_K", 1, &["MECHANICAL"])
            .with_races("BG_M", 1, &["MURLOC"]);
        let mut h = Harness::new("GT_BATTLEGROUNDS");
        h.feed(&db, &tag(1, 1, "", "BACON_SUBSET_MECHANICAL", 1));
        let vm = h.ops.bg_pool_vm(&h.cs.ctx(&db)).expect("池");
        let ids: Vec<&str> = vm.tiers[0]
            .minions
            .iter()
            .map(|m| m.card_id.as_str())
            .collect();
        assert_eq!(ids, vec!["BG_K"], "机械在本局，机械随从必须留着");
        h.feed(&db, &zone(50, "BG_K", 1, "HAND", "PLAY"));
        let bg = h.ops.bg_vm(&h.cs.ctx(&db)).expect("VM");
        assert_eq!(bg.seen_races, Some(vec!["MECH".to_string()]));
    }

    /// 金卡 `TB_BaconUps_*`：同名同 techLevel、不在池里。
    fn with_ups_golden(mut db: FakeDb, golden_id: &str, base_id: &str) -> FakeDb {
        let base = db.cards.get(base_id).expect("先建普通卡").clone();
        db.cards.insert(
            golden_id.to_string(),
            CardData {
                id: golden_id.to_string(),
                ..base
            },
        );
        db.not_pool.push(golden_id.to_string());
        db
    }

    /// CR-15：池内随从的金卡 id 是 `TB_BaconUps_*`，只剥 `_G` 归一不了；
    /// 快照没有 `battlegroundsNormalDbfId`，按「同名 + 同 techLevel 的池卡」归一，且按金卡记 3 份。
    #[test]
    fn tb_bacon_ups_golden_normalizes_to_pool_card() {
        let db = with_ups_golden(
            FakeDb::default().with("BGS_004", "MINION", 0, Some(1)),
            "TB_BaconUps_079",
            "BGS_004",
        );
        let mut h = Harness::new("GT_BATTLEGROUNDS");
        h.feed(&db, &zone(60, "TB_BaconUps_079", 1, "SETASIDE", "HAND"));
        assert_eq!(
            h.ops.session().bg_pool_seen.get("BGS_004"),
            Some(&BG_GOLDEN_POOL_COPIES),
            "金卡记到池卡的键上"
        );
        assert_eq!(h.ops.session().bg_pool_seen.get("TB_BaconUps_079"), None);
        let vm = h.ops.bg_pool_vm(&h.cs.ctx(&db)).expect("池");
        assert_eq!(vm.tiers[0].minions[0].card_id, "BGS_004");
        assert_eq!(vm.tiers[0].minions[0].remaining, Some(12));
        // 离场释放同一个键
        h.feed(&db, &zone(60, "TB_BaconUps_079", 1, "HAND", "SETASIDE"));
        assert_eq!(h.ops.session().bg_pool_seen.get("BGS_004"), None);
    }

    /// CR-15：同名但 techLevel 不同的不是同一只随从，不归一（宁可不扣也不扣错）。
    #[test]
    fn golden_normalization_requires_same_tier() {
        let mut db = with_ups_golden(
            FakeDb::default().with("BGS_004", "MINION", 0, Some(1)),
            "TB_BaconUps_079",
            "BGS_004",
        );
        db.cards
            .get_mut("TB_BaconUps_079")
            .expect("金卡")
            .tech_level = Some(2);
        let mut h = Harness::new("GT_BATTLEGROUNDS");
        h.feed(&db, &zone(60, "TB_BaconUps_079", 1, "SETASIDE", "HAND"));
        assert_eq!(h.ops.session().bg_pool_seen.get("BGS_004"), None);
    }

    fn hero_tag(
        entity_id: i64,
        card_id: &str,
        tag_name: &str,
        value: i64,
        zone: &str,
    ) -> PowerEvent {
        PowerEvent::EntityTag {
            entity_id,
            controller: 1,
            card_id: card_id.to_string(),
            tag: tag_name.to_string(),
            value,
            card_type: Some("HERO".to_string()),
            zone: Some(zone.to_string()),
        }
    }

    /// CR-17：英雄三选一候选在 HAND 里带印刷 HEALTH；不判区就走英雄路径会把第一个候选
    /// 登记成「我的英雄」，真选的那个反被当成重复拒收。
    #[test]
    fn hero_candidates_in_hand_do_not_claim_my_hero() {
        let db = FakeDb::default();
        let mut h = Harness::new("GT_BATTLEGROUNDS");
        h.feed(
            &db,
            &hero_tag(70, "TB_BaconShop_HERO_11", "HEALTH", 30, "HAND"),
        );
        h.feed(
            &db,
            &hero_tag(71, "TB_BaconShop_HERO_12", "HEALTH", 40, "HAND"),
        );
        h.feed(
            &db,
            &hero_tag(71, "TB_BaconShop_HERO_12", "ARMOR", 5, "HAND"),
        );
        h.feed(
            &db,
            &hero_tag(80, "TB_BaconShop_HERO_12", "HEALTH", 40, "PLAY"),
        );
        assert_eq!(h.ops.session().bg_my_hero_eid, 80, "场上的英雄才是我的英雄");
        assert!(!h.ops.session().heroes_bg.contains_key(&70));
        assert!(!h.ops.session().heroes_bg.contains_key(&71));
        let vm = h.ops.bg_vm(&h.cs.ctx(&db)).expect("VM");
        let mine: Vec<&str> = vm
            .heroes
            .iter()
            .filter(|x| x.is_mine == Some(true))
            .map(|x| x.hero_card_id.as_str())
            .collect();
        assert_eq!(mine, vec!["TB_BaconShop_HERO_12"]);
    }

    fn hero_zone(
        entity_id: i64,
        card_id: &str,
        controller: i64,
        from: &str,
        to: &str,
    ) -> PowerEvent {
        let mut ev = zone(entity_id, card_id, controller, from, to);
        if let PowerEvent::Zone { card_type, .. } = &mut ev {
            *card_type = Some("HERO".to_string());
        }
        ev
    }

    /// B3-02：真实日志的开局形态——本地 Player 实体先挂 `PLAYER_TECH_LEVEL`（建出无 cardId 占位），
    /// `TB_BaconShop_HERO_PH` 带 HEALTH 进 PLAY，两名候选带印刷 HEALTH 进手牌，选定的那名进 PLAY。
    /// 占位英雄不是 Bob：候选要收、随从池要记；我方英雄是选定的那名，生命取手牌期的 HEALTH。
    #[test]
    fn placeholder_hero_is_neither_bob_nor_my_hero() {
        let db = FakeDb::default().with("BG_A", "MINION", 1, Some(1));
        let mut h = Harness::new("GT_BATTLEGROUNDS");
        let mut player_tier = tag(14, 1, "", "PLAYER_TECH_LEVEL", 1);
        if let PowerEvent::EntityTag {
            card_type, zone, ..
        } = &mut player_tier
        {
            *card_type = Some("PLAYER".to_string());
            *zone = Some("PLAY".to_string());
        }
        h.feed(&db, &player_tier);
        h.feed(
            &db,
            &hero_tag(33, "TB_BaconShop_HERO_PH", "HEALTH", 40, "PLAY"),
        );
        h.feed(
            &db,
            &hero_zone(33, "TB_BaconShop_HERO_PH", 1, "CREATED", "PLAY"),
        );
        h.feed(
            &db,
            &hero_tag(91, "TB_BaconShop_HERO_67", "HEALTH", 30, "HAND"),
        );
        h.feed(
            &db,
            &hero_zone(91, "TB_BaconShop_HERO_67", 1, "CREATED", "HAND"),
        );
        h.feed(
            &db,
            &hero_tag(93, "TB_BaconShop_HERO_49", "HEALTH", 40, "HAND"),
        );
        h.feed(
            &db,
            &hero_tag(93, "TB_BaconShop_HERO_49", "ARMOR", 5, "HAND"),
        );
        h.feed(
            &db,
            &hero_zone(93, "TB_BaconShop_HERO_49", 1, "CREATED", "HAND"),
        );
        assert!(!h.ops.is_bg_bob_controller(1), "占位英雄不是 Bob");
        assert_eq!(h.ops.session().bg_hero_picks.len(), 2, "两名候选都收");
        h.feed(
            &db,
            &hero_zone(91, "TB_BaconShop_HERO_67", 1, "HAND", "GRAVEYARD"),
        );
        h.feed(
            &db,
            &hero_zone(93, "TB_BaconShop_HERO_49", 1, "HAND", "PLAY"),
        );
        h.feed(
            &db,
            &hero_zone(33, "TB_BaconShop_HERO_PH", 1, "PLAY", "SETASIDE"),
        );
        h.feed(&db, &zone(50, "BG_A", 1, "HAND", "PLAY"));
        assert_eq!(
            h.ops.session().bg_pool_seen.get("BG_A"),
            Some(&1),
            "随从池照记"
        );
        assert_eq!(h.ops.session().bg_my_hero_eid, 93);
        let vm = h.ops.bg_vm(&h.cs.ctx(&db)).expect("VM");
        let mine: Vec<(&str, i64, i64)> = vm
            .heroes
            .iter()
            .filter(|x| x.is_mine == Some(true))
            .map(|x| (x.hero_card_id.as_str(), x.health, x.armor))
            .collect();
        assert_eq!(mine, vec![("TB_BaconShop_HERO_49", 40, 5)]);
        assert_eq!(
            h.ops.session().heroes_bg.len(),
            1,
            "占位只有一份，迁移后不留孤儿条目"
        );
    }

    /// CR-19：Duo 里队友的 Player 实体也带 `NEXT_OPPONENT_PLAYER_ID`；只收本地玩家那条，
    /// 否则队友的交手对手会覆盖我的，对手随从全被拒收。
    #[test]
    fn next_opponent_only_from_local_player_entity() {
        let db = FakeDb::default();
        let mut h = Harness::new("GT_BATTLEGROUNDS_DUO");
        h.feed(&db, &tag(2, 1, "", "NEXT_OPPONENT_PLAYER_ID", 3));
        h.feed(&db, &tag(5, 4, "", "NEXT_OPPONENT_PLAYER_ID", 7));
        assert_eq!(
            h.ops.session().bg_next_opp_pid,
            3,
            "队友实体（controller=4）的值不得覆盖"
        );
    }
}
