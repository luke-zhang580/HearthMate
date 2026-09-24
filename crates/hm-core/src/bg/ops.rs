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
//! 3. `turn` 事件：先把 [`BgContext::turn`] 更新成 `ev.turn`；阶段只看这个值的奇偶
//!    （B3-03，见 [`BgOps::on_bg_turn`]），与 tracker 的 `game.my_turn` 无关。
//!
//! # 真实日志形态（B3-01 / B3-05）
//!
//! 真实战棋日志只有两个 Player 实体：本地玩家与酒馆座位（`BACON_DUMMY_PLAYER`）。7 名对手的
//! 排行榜英雄都在酒馆座位的 SETASIDE 里、大厅身份只在英雄的 `PLAYER_ID` 上；每场战斗在座位
//! PLAY 里新建对手英雄副本与阵容、座位改名成对手的 BattleTag；我方随从开战时被复制、战后由副本
//! 接替。Duo 的队伍来自 `BACON_DUO_*`，出战者来自两个座位上的 `BACON_CURRENT_COMBAT_PLAYER_ID`。
//! 见 `fixtures/golden/power/real-bg-*` 与 `crates/hm-golden/tests/real_bg.rs`。

use std::fmt;

use indexmap::IndexMap;

use crate::bg::hero_picks::{bg_hero_picks_vm, HERO_PICK_MAX_TURN};
use crate::bg::hp_curve::{snapshot_bg_hp, BG_HP_CURVE_MAX};
use crate::bg::offers::{
    bg_offer_vm, classify_bg_offer, dark_gift_attached, pick_dark_gift, pick_trinket,
};
use crate::bg::pool::{bg_pool_base_of, build_bg_pool_vm, BgPoolCache};
use crate::bg::session::{
    bg_hero_eliminated, bg_hero_hp, is_bg_anomaly_card, is_bg_ghost_hero, is_bg_hero_placeholder,
    is_bg_trinket_card, is_bg_trinket_slot, is_bob_hero_card, is_golden_card_id,
    looks_like_bg_hero, looks_like_dark_gift_id, BgBoardSnap, BgHeroEntry, BgHeroPower,
    BgHeroVitals, BgPlayMinion, BgPoolHold, BgQuestReward, BgSession, BgTrinketRef, BG_BOARDS_MAX,
    BG_GOLDEN_POOL_COPIES, BG_MINION_COMBAT_SOFT_CAP, MAX_BG_ENCHANT_IDS,
};
use crate::bg::tribes::normalize_bg_race;
use crate::cards_db::{BgCard, CardsDb};
use crate::collate::{compare_card_name, compare_key};
use crate::events::PowerEvent;
use crate::game_type::{is_battlegrounds_duo, is_battlegrounds_type};
use crate::types::{
    BgBoardCardVM, BgCardRefVM, BgDuoBoardVM, BgDuoBoardsVM, BgHeroVM, BgHpCurvePointVM, BgPoolVM,
    BgTierUpVM, BgVM, CardLiteVM,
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
    /// TS 侧唯一的消费者是 `refreshBgSim`（追赶期把模拟压成一次防抖），模拟不移植（D-5 已删）后
    /// 本包没有读它的地方；字段保留给日后「追赶期跳过高开销组装」当现成的开关。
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
            PowerEvent::Turn { turn, .. } => {
                // tracker 在调用 bg 之前已把 game.turn 改成 ev.turn；这里就地对齐，
                // 不让调用方的更新顺序变成隐式契约。
                let ctx = BgContext {
                    turn: *turn,
                    ..*ctx
                };
                self.on_bg_turn(&ctx);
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
            PowerEvent::Attack { .. } => self.on_bg_attack(ctx),
            PowerEvent::Discover { .. } => self.note_bg_offer(ev, ctx),
            PowerEvent::DiscoverEnd { choice_id } => self.note_bg_offer_end(*choice_id),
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

    /// 回合事件（B3-03）：战棋的阶段按 GameEntity `TURN` 的奇偶判定——奇数是商店、偶数是战斗
    /// （HDT 同口径）。
    ///
    /// 以前按「我方回合结束 / 开始」判：真实日志里酒馆座位每场战斗改名、`CURRENT_PLAYER`
    /// 解析不到，`myTurn` 恒真，开战 / 收战从不触发。也不能看攻击块：攻击块恒 `Target=0`，
    /// 且 Fishbait 之类会在招募阶段攻击。
    pub fn on_bg_turn(&mut self, ctx: &BgContext<'_>) {
        if !self.session.bg_mode {
            return;
        }
        let combat = ctx.turn > 0 && ctx.turn % 2 == 0;
        if combat && !self.session.bg_in_combat {
            self.begin_bg_board_snap(ctx);
        } else if !combat && self.session.bg_in_combat {
            self.end_bg_combat(ctx);
        }
        self.note_bg_hp_curve(ctx);
    }

    /// 战斗阶段结束 → 商店：提交交手阵容、解冻三连提示、按场上 + 手牌重算随从池占用（B3-04）。
    fn end_bg_combat(&mut self, ctx: &BgContext<'_>) {
        self.session.bg_in_combat = false;
        self.session.bg_triples_frozen = false;
        self.commit_bg_board_snap(ctx);
        self.commit_bg_duo_boards(ctx);
        self.session.bg_duo_board_buf.clear();
        self.session.bg_combat_pid_by_seat.clear();
        self.session.bg_frozen_fighters.clear();
        self.rebuild_bg_pool_holding(ctx);
        self.refresh_bg_triples_near(ctx);
    }

    /// 攻击块（B3-03）：只在战斗阶段里冻结阵容快照；招募阶段的攻击（Fishbait 等）不算开战。
    pub fn on_bg_attack(&mut self, ctx: &BgContext<'_>) {
        if !self.session.bg_mode || !self.session.bg_in_combat {
            return;
        }
        // 当前在场的出战者（两个座位各一名）首攻后阵容冻结；Duo 队友接力上场时重新收集
        let fighters: Vec<i64> = self
            .session
            .bg_combat_pid_by_seat
            .values()
            .copied()
            .collect();
        for pid in fighters {
            if pid > 0 {
                self.session.bg_frozen_fighters.insert(pid);
            }
        }
        if self.session.bg_board_owner_pid > 0 {
            self.session
                .bg_frozen_fighters
                .insert(self.session.bg_board_owner_pid);
        }
        if self.session.bg_board_collecting && !self.session.bg_board_frozen {
            // 开战触发可能在开战后、首攻前改属性；双方都在同一冻结点重采样
            self.snapshot_my_combat_board(ctx);
            self.commit_bg_board_snap(ctx);
            self.session.bg_board_frozen = true;
        }
    }

    /// 玩家标签的战棋分支（tracker 经 `bg_api::BgOps::on_bg_player_tag` 调到这里，共用一份实现）。
    pub fn on_player_tag(&mut self, player_id: i64, tag: &str, value: i64) {
        if !self.session.bg_mode {
            return;
        }
        match tag {
            "RESOURCES" => {
                self.session.bg_gold.insert(player_id, value);
            }
            // B3-16：客户端 GameTag 里没有 BACON_NUM_GOLD_NEXT_TURN / BACON_GOLD_NEXT_TURN（HearthDb 实查），
            // 对应的是「下回合额外金币」与「下回合透支（预支）金币」两个标签；BLOOD_GEM_ATK/HEALTH 同样不存在
            "BACON_PLAYER_EXTRA_GOLD_NEXT_TURN" => {
                self.session.bg_gold_next.insert(player_id, value);
            }
            "BACON_PLAYER_OVERDRAWN_GOLD_NEXT_TURN" => {
                self.session.bg_gold_overdrawn.insert(player_id, value);
            }
            "BACON_BLOODGEMBUFFATKVALUE" => {
                self.session.bg_blood_gem_atk.insert(player_id, value);
            }
            "BACON_BLOODGEMBUFFHEALTHVALUE" => {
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
            self.track_bg_env_zone(
                *entity_id,
                card_id,
                *controller,
                to,
                card_type.as_deref(),
                ctx,
            );
        }
    }

    fn on_reveal(&mut self, ev: &PowerEvent, ctx: &BgContext<'_>) {
        let PowerEvent::Reveal {
            entity_id,
            card_id,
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
        self.apply_bg_reveal(ev, ctx);
    }

    /// 揭示事件的战棋分支（tracker 的 `onReveal` 经 `bg_api::BgOps::on_bg_reveal` 调到这里，
    /// 与本模块的 [`Self::handle_game_event`] 共用一份实现）。
    ///
    /// 噩梦礼品与金色实体表由调用方先处理（tracker 在揭示事件的公共前段做）。
    pub fn apply_bg_reveal(&mut self, ev: &PowerEvent, ctx: &BgContext<'_>) {
        let PowerEvent::Reveal {
            entity_id,
            card_id,
            controller,
            zone,
            ..
        } = ev
        else {
            return;
        };
        if !self.session.bg_mode || card_id.is_empty() {
            return;
        }
        let card = ctx.cards.bg_card(card_id);
        let card_type = card.as_ref().and_then(|c| c.card_type.as_deref());
        // B3-08：饰品槽位经 CHANGE_ENTITY 变成选中的饰品（此刻槽位可能恰在 SETASIDE）；
        // 已在 PLAY 的我方饰品换身份同样就地更新
        if is_bg_trinket_card(card_type, card_id) && !is_bg_trinket_slot(card_id) {
            let mine_now = ctx.my_player_id > 0 && *controller == ctx.my_player_id;
            if mine_now
                && (self.session.bg_my_trinket_slots.contains(entity_id)
                    || self.session.bg_my_trinkets.contains_key(entity_id)
                    || zone == "PLAY")
            {
                self.note_my_trinket(*entity_id, card_id, ctx);
            }
        }
        // B3-09：英雄候选重掷是 CHANGE_ENTITY 改写同一实体（手牌区），候选表跟着换
        if zone == "HAND"
            && self.session.bg_hero_picks.contains_key(entity_id)
            && (card_type == Some("HERO") || looks_like_bg_hero(card_id))
        {
            self.session
                .bg_hero_picks
                .insert(*entity_id, card_id.clone());
        }
        if zone != "PLAY" {
            return;
        }
        // D5 采集（reveal 无 CARDTYPE，按卡库类型判定）：英雄技能揭示身份
        if card_type == Some("HERO_POWER") {
            if let Some(pid) = self.bg_owner_pid_of(*controller, ctx) {
                self.session.bg_hero_power_by_pid.insert(
                    pid,
                    BgHeroPower {
                        card_id: card_id.clone(),
                        entity_id: *entity_id,
                    },
                );
            }
        }
        let hero_eid = if card_type == Some("HERO") || looks_like_bg_hero(card_id) {
            self.register_bg_hero(*entity_id, card_id, *controller, ctx)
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
        let duo_pids: Vec<i64> = self
            .session
            .bg_duo_board_buf
            .iter()
            .filter(|(pid, board)| {
                board.contains_key(entity_id) && !self.session.bg_frozen_fighters.contains(*pid)
            })
            .map(|(pid, _)| *pid)
            .collect();
        for pid in duo_pids {
            let refreshed = self.make_bg_board_card(*entity_id, card_id, &name, cost, ctx);
            if let Some(board) = self.session.bg_duo_board_buf.get_mut(&pid) {
                board.insert(*entity_id, refreshed);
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
        // trackerCs.onEntityTag 里这几支都 `return`，走不到 applyBgTag。
        // （BACON_SUBSET_* 不再由解析器转发：真实日志里它挂在随从上，本局种族只读内存，B3-07）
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
        // WP-4C：黑暗赠礼的候选实体进了我方手牌 / 场上 = 选中了它
        if (to == "HAND" || to == "PLAY") && ctx.my_player_id > 0 && controller == ctx.my_player_id
        {
            self.resolve_dark_gift_pick(entity_id, ctx);
        }
        // D5：英雄技能/任务奖励按日志符号 CARDTYPE 登记（读不到就不猜）；离场即清理。
        // B3-01：归属按大厅 playerId——酒馆座位下的是本场出战者的，商店阶段的座位实体无主
        if to == "PLAY" && !card_id.is_empty() && controller != 0 {
            let owner = self.bg_owner_pid_of(controller, ctx);
            match (explicit_type, owner) {
                (Some("HERO_POWER"), Some(pid)) => {
                    self.session.bg_hero_power_by_pid.insert(
                        pid,
                        BgHeroPower {
                            card_id: card_id.clone(),
                            entity_id,
                        },
                    );
                }
                (Some("BATTLEGROUND_QUEST_REWARD"), Some(pid)) => {
                    self.session.bg_quest_reward_eids.insert(
                        entity_id,
                        BgQuestReward {
                            pid,
                            card_id: card_id.clone(),
                        },
                    );
                }
                _ => {}
            }
        } else if from == "PLAY" && to != "PLAY" {
            self.session.bg_quest_reward_eids.shift_remove(&entity_id);
            // 离场的英雄技能：按实体找回它挂在谁名下（归属不一定是控制者）
            self.session
                .bg_hero_power_by_pid
                .retain(|_, hp| hp.entity_id != entity_id);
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
        // B3-01：带大厅 PLAYER_ID 的英雄（酒馆座位 SETASIDE 里的排行榜实体）不必进 PLAY 也登记
        let lobby_hero = self.session.bg_lobby_pid_by_eid.contains_key(&entity_id)
            && to != "GRAVEYARD"
            && to != "REMOVEDFROMGAME";
        if !card_id.is_empty() && is_hero && (to == "PLAY" || lobby_hero) {
            self.register_bg_hero(entity_id, card_id, controller, ctx);
        }
        if to == "PLAY" && !card_id.is_empty() && is_hero {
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

    /// 战斗阶段新进 PLAY 的非我方随从 → 交手阵容（B3-01 / B3-05）。
    ///
    /// 真实日志只有两个座位：对手随从都在酒馆座位下，归属看该座位此刻的出战者
    /// （`BACON_CURRENT_COMBAT_PLAYER_ID`，没有就是本场交手对手）。商店阶段座位上的随从是
    /// Bob 的商店，不是任何人的阵容。
    fn collect_opp_board_minion(
        &mut self,
        entity_id: i64,
        card_id: &str,
        controller: i64,
        explicit_type: Option<&str>,
        ctx: &BgContext<'_>,
    ) {
        if !self.session.bg_in_combat || !self.is_enemy_seat(controller, ctx) {
            return;
        }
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
        let fighter = self.fighter_on_seat(controller, ctx);
        if is_battlegrounds_duo(ctx.game_type) {
            self.buffer_duo_board_minion(fighter, entity_id, card_id, &name, cost, ctx);
        }
        // 单人与 Duo 的「交手对手」阵容：只收本场主对手（Duo 里对手队友接力上场的随从另存）
        if self.session.bg_board_frozen || !self.session.bg_board_collecting {
            return;
        }
        if self.session.bg_board_owner_pid == 0 {
            self.session.bg_board_owner_pid = fighter;
        } else if fighter > 0 && fighter != self.session.bg_board_owner_pid {
            return;
        }
        let card = self.make_bg_board_card(entity_id, card_id, &name, cost, ctx);
        self.session.bg_board_buf.insert(entity_id, card);
        // 战斗中实时刷新，便于 UI 在回合切回前也能看到
        self.attach_bg_board_live(ctx);
    }

    /// Duo：出战者的阵容按人分桶（首攻后冻结；接力上场的出战者重新开始收集）。
    fn buffer_duo_board_minion(
        &mut self,
        fighter: i64,
        entity_id: i64,
        card_id: &str,
        name: &str,
        cost: i64,
        ctx: &BgContext<'_>,
    ) {
        if fighter <= 0
            || fighter == ctx.my_player_id
            || self.session.bg_frozen_fighters.contains(&fighter)
        {
            return;
        }
        self.session.bg_duo_observed_pids.insert(fighter);
        let card = self.make_bg_board_card(entity_id, card_id, name, cost, ctx);
        self.session
            .bg_duo_board_buf
            .entry(fighter)
            .or_default()
            .insert(entity_id, card);
    }

    /* ── 座位与身份（B3-01） ── */

    /// 控制者是不是酒馆座位（非本地的那个 Player）。真实日志只有两个 Player 实体；座位 pid
    /// 由 `BACON_DUMMY_PLAYER` 或 Bob 的控制者给出，没见到之前任何非本地控制者都按座位算。
    #[must_use]
    pub fn is_enemy_seat(&self, controller: i64, ctx: &BgContext<'_>) -> bool {
        controller > 0
            && controller != ctx.my_player_id
            && (self.session.bg_seat_pid == 0 || controller == self.session.bg_seat_pid)
    }

    /// 某座位此刻出战的大厅 playerId：`BACON_CURRENT_COMBAT_PLAYER_ID` 优先；
    /// 没有时我方座位是本地玩家、对手座位是本场交手对手。
    fn fighter_on_seat(&self, seat: i64, ctx: &BgContext<'_>) -> i64 {
        if let Some(pid) = self
            .session
            .bg_combat_pid_by_seat
            .get(&seat)
            .copied()
            .filter(|p| *p > 0)
        {
            return pid;
        }
        if seat == ctx.my_player_id {
            return ctx.my_player_id;
        }
        if self.session.bg_board_owner_pid > 0 {
            self.session.bg_board_owner_pid
        } else {
            self.session.bg_next_opp_pid
        }
    }

    /// 实体（英雄技能 / 任务奖励 / 饰品）挂到哪个大厅玩家名下：本地控制 → 我方（Duo 队友在我方座位
    /// 出战时是队友）；酒馆座位在战斗中 → 该座位的出战者；商店阶段的座位实体无主。
    fn bg_owner_pid_of(&self, controller: i64, ctx: &BgContext<'_>) -> Option<i64> {
        if controller <= 0 {
            return None;
        }
        if controller == ctx.my_player_id {
            return Some(if self.session.bg_in_combat {
                self.fighter_on_seat(controller, ctx)
            } else {
                controller
            });
        }
        if self.session.bg_in_combat && self.is_enemy_seat(controller, ctx) {
            return Some(self.fighter_on_seat(controller, ctx)).filter(|p| *p > 0);
        }
        None
    }

    /// 按大厅身份登记英雄（B3-01）：英雄实体上的 `PLAYER_ID` 优先；没有时只认本地玩家控制的英雄
    /// （开局占位、选定的英雄）。酒馆座位下没有 `PLAYER_ID` 的英雄——Bob（含皮肤）、每场战斗的
    /// 英雄副本、克尔苏加德——都不是大厅玩家，不登记。
    fn register_bg_hero(
        &mut self,
        entity_id: i64,
        card_id: &str,
        controller: i64,
        ctx: &BgContext<'_>,
    ) -> Option<i64> {
        if is_bob_hero_card(card_id) {
            if controller > 0 && controller != ctx.my_player_id {
                self.session.bg_seat_pid = controller;
            }
            return None;
        }
        if is_bg_ghost_hero(card_id) {
            return None;
        }
        let pid = self
            .session
            .bg_lobby_pid_by_eid
            .get(&entity_id)
            .copied()
            .or_else(|| {
                (ctx.my_player_id > 0 && controller == ctx.my_player_id).then_some(ctx.my_player_id)
            })?;
        self.ensure_bg_hero(entity_id, card_id, pid, ctx)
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
        let name = card_name(card.as_ref(), card_id);
        let cost = card.as_ref().map_or(0, |c| c.cost);
        // B3-05：Duo 队友在我方座位出战时，上场的是队友的阵容
        if self.session.bg_in_combat && is_battlegrounds_duo(ctx.game_type) {
            let fighter = self.fighter_on_seat(*controller, ctx);
            if fighter != ctx.my_player_id {
                self.buffer_duo_board_minion(fighter, *entity_id, card_id, &name, cost, ctx);
            }
        }
        self.session.bg_my_play_minions.insert(
            *entity_id,
            BgPlayMinion {
                card_id: card_id.clone(),
                name,
                cost,
            },
        );
    }

    /// 鲍勃商店随从（TS `trackBgShop`）。
    ///
    /// B3-01：商店 = **商店阶段**酒馆座位上新进 PLAY 的随从。以前按「英雄是 Bob 的控制者」判定，
    /// 占位英雄被当 Bob 时我方场上成了「商店」，首场战斗后座位英雄换成对手副本又不再跟踪。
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
        if card_id.is_empty()
            || to != "PLAY"
            || self.session.bg_in_combat
            || !self.is_enemy_seat(*controller, ctx)
        {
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

    /// 该 pid 是不是酒馆座位（Bob 的控制者）。
    ///
    /// B3-02：占位英雄不算 Bob；B3-01：座位由 `BACON_DUMMY_PLAYER` / Bob 英雄的控制者确定。
    #[must_use]
    pub fn is_bg_bob_controller(&self, pid: i64) -> bool {
        (pid > 0 && pid == self.session.bg_seat_pid)
            || self
                .session
                .hero_card_for_player(pid)
                .is_some_and(is_bob_hero_card)
    }

    /// 战棋对局环境：异常 + 饰品 + 已见种族（TS `trackBgEnvZone`）。
    ///
    /// `log_card_type` 是 zone 事件自带的日志 CARDTYPE：饰品判定优先信它（B3-08：饰品的附魔
    /// `BG30_MagicItem_422e2` 之类 id 也长得像饰品，卡库查不到时会被 id 启发误收）。
    pub fn track_bg_env_zone(
        &mut self,
        entity_id: i64,
        card_id: &str,
        controller: i64,
        to: &str,
        log_card_type: Option<&str>,
        ctx: &BgContext<'_>,
    ) {
        if card_id.is_empty() {
            return;
        }
        let card = ctx.cards.bg_card(card_id);
        let card_type = card.as_ref().and_then(|c| c.card_type.as_deref());
        let trinket_type = explicit_card_type(log_card_type).or(card_type);
        self.note_bg_dark_gift(card_id, ctx);

        if to == "PLAY" || to == "SETASIDE" {
            if is_bg_anomaly_card(card_type, card_id) {
                if self.session.bg_anomaly_card_id.is_none() {
                    self.session.bg_anomaly_card_id = Some(card_id.to_string());
                }
                return;
            }
            if is_bg_trinket_card(trinket_type, card_id) {
                self.record_bg_trinket(entity_id, card_id, controller, to, ctx);
                return;
            }
        }
        // B3-08：饰品移出对局 / 进墓地即不再拥有（留在 SETASIDE 只是战斗期间暂时收起）
        if (to == "GRAVEYARD" || to == "REMOVEDFROMGAME")
            && is_bg_trinket_card(trinket_type, card_id)
        {
            self.forget_bg_trinket(entity_id, ctx);
            return;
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

    /* ═════════════════════ 饰品 / 黑暗赠礼选择（WP-4C） ═════════════════════ */

    /// `discover` 的战棋分支（WP-4C，F1-07）：饰品 / 黑暗赠礼选择时刻登记候选。
    ///
    /// 解析器每读到一行候选就重发一次快照（候选数递增、`choiceId` 不变），这里按最后一份覆盖。
    /// 不是我方的选择、不是这两类选择一律不动——普通发现不打断进行中的结算。
    pub fn note_bg_offer(&mut self, ev: &PowerEvent, ctx: &BgContext<'_>) {
        let PowerEvent::Discover {
            choice_id,
            player_id,
            source_card_id,
            cards,
            ..
        } = ev
        else {
            return;
        };
        if !self.session.bg_mode {
            return;
        }
        if player_id.is_some_and(|pid| ctx.my_player_id > 0 && pid != ctx.my_player_id) {
            return;
        }
        let offer = classify_bg_offer(
            *choice_id,
            source_card_id.as_deref(),
            cards,
            |id| ctx.cards.bg_card(id).and_then(|c| c.card_type),
            |eid| dark_gift_attached(eid, ctx.ench_parent, ctx.ench_cards),
        );
        if let Some(offer) = offer {
            self.session.bg_offer = Some(offer);
        }
    }

    /// `discoverEnd` 的战棋分支（WP-4C）：选择窗口关闭，候选表下屏；待结算的选择保留到认出选中项。
    pub fn note_bg_offer_end(&mut self, choice_id: Option<i64>) {
        if let Some(offer) = self.session.bg_offer.as_mut() {
            if choice_id.is_none_or(|id| id == offer.choice_id) {
                offer.open = false;
            }
        }
    }

    /// 黑暗赠礼结算（WP-4C）：候选实体进了我方手牌 / 场上。
    fn resolve_dark_gift_pick(&mut self, entity_id: i64, ctx: &BgContext<'_>) {
        let Some(pick) = self.session.bg_offer.as_ref().and_then(|offer| {
            pick_dark_gift(offer, entity_id, |eid| {
                dark_gift_attached(eid, ctx.ench_parent, ctx.ench_cards)
            })
        }) else {
            return;
        };
        self.session.bg_offer_picks.push(pick);
        self.session.bg_offer = None;
    }

    /// 饰品登记（B3-08）：只认 **PLAY 区**的真饰品。
    ///
    /// 真实流程：两个槽位 `BG30_Trinket_1st/2nd` 开局就在 PLAY，候选以 SETASIDE 出现后全部移出对局，
    /// 选定后槽位经 CHANGE_ENTITY 变成选中的那件（见 [`Self::apply_bg_reveal`]）；Duo 我方座位的
    /// SETASIDE 里还有别人饰品的预建副本。以前 PLAY / SETASIDE 一律记作已拥有，槽位与候选全混进来。
    /// 归属按大厅 playerId：对手座位在战斗中亮出的饰品挂本场出战者。
    fn record_bg_trinket(
        &mut self,
        entity_id: i64,
        card_id: &str,
        controller: i64,
        to: &str,
        ctx: &BgContext<'_>,
    ) {
        if is_bg_trinket_slot(card_id) {
            if to == "PLAY" && ctx.my_player_id > 0 && controller == ctx.my_player_id {
                self.session.bg_my_trinket_slots.insert(entity_id);
            }
            return;
        }
        if to != "PLAY" {
            return;
        }
        let Some(owner) = self.bg_owner_pid_of(controller, ctx) else {
            return;
        };
        if owner == ctx.my_player_id {
            self.note_my_trinket(entity_id, card_id, ctx);
            return;
        }
        // 对手：按大厅 id 找英雄；找不到则排队（悬停对手价值大，但日志未必暴露对手饰品实体）
        match self.session.bg_player_hero.get(&owner).copied() {
            Some(eid) if self.session.heroes_bg.contains_key(&eid) => {
                push_hero_trinket_card(&mut self.session, eid, entity_id, card_id);
            }
            _ => self.queue_bg_trinket(owner, entity_id, card_id),
        }
    }

    /// 我方饰品（`bg_my_trinkets` 与我方英雄行同一份，同一实体换身份时就地更新）。
    fn note_my_trinket(&mut self, entity_id: i64, card_id: &str, ctx: &BgContext<'_>) {
        self.session
            .bg_my_trinkets
            .insert(entity_id, card_id.to_string());
        // WP-4C：槽位变成了进行中那次饰品选择的候选之一 = 选中了它
        if let Some(pick) = self
            .session
            .bg_offer
            .as_ref()
            .and_then(|offer| pick_trinket(offer, card_id))
        {
            self.session.bg_offer_picks.push(pick);
            self.session.bg_offer = None;
        }
        let my_eid = self
            .session
            .bg_player_hero
            .get(&ctx.my_player_id)
            .copied()
            .unwrap_or(self.session.bg_my_hero_eid);
        if let Some(hero) = self.session.heroes_bg.get_mut(&my_eid) {
            let trinkets = hero.trinkets.get_or_insert_with(Vec::new);
            match trinkets.iter_mut().find(|t| t.entity_id == entity_id) {
                Some(t) => t.card_id = card_id.to_string(),
                None => trinkets.push(BgTrinketRef {
                    entity_id,
                    card_id: card_id.to_string(),
                }),
            }
        } else {
            self.queue_bg_trinket(ctx.my_player_id, entity_id, card_id);
        }
    }

    /// 饰品离场（进墓地 / 移出对局）：从我方表与英雄行摘掉。
    fn forget_bg_trinket(&mut self, entity_id: i64, ctx: &BgContext<'_>) {
        if self
            .session
            .bg_my_trinkets
            .shift_remove(&entity_id)
            .is_none()
        {
            return;
        }
        self.session.bg_my_trinket_slots.shift_remove(&entity_id);
        let my_eid = self
            .session
            .bg_player_hero
            .get(&ctx.my_player_id)
            .copied()
            .unwrap_or(self.session.bg_my_hero_eid);
        if let Some(hero) = self.session.heroes_bg.get_mut(&my_eid) {
            if let Some(trinkets) = hero.trinkets.as_mut() {
                trinkets.retain(|t| t.entity_id != entity_id);
            }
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
        // B3-04：战斗阶段整段不记账。真实日志每场战斗都先复制我方随从（SETASIDE，
        // COPIED_FROM_ENTITY_ID = 原实体），原实体上场战斗、战后移出对局，副本在下个商店回合
        // 之前进 PLAY 成为真身；CR-14 的「拦释放、跳过新进 PLAY」恰好反过来，占用会挂在消失的
        // 实体上。商店阶段开始时按「场上 + 手牌」整份重算（rebuild_bg_pool_holding）。
        if self.session.bg_in_combat {
            return;
        }
        let mine = ctx.my_player_id > 0 && *controller == ctx.my_player_id;
        let held = self.session.bg_pool_held.get(entity_id).cloned();
        let to_held_zone = to == "PLAY" || to == "HAND";
        if let Some(held) = held {
            if !to_held_zone {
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

    /// 商店阶段开始时按「我方 PLAY + HAND 随从」整份重算随从池占用（B3-04）。
    ///
    /// 战斗阶段不记账（见 [`Self::note_bg_pool_holding`]）；战斗中入手的牌（亡语给牌等）
    /// 会带进商店，这里一并计入。口径与逐条记账相同：场上取已确认的随从，手牌以日志
    /// CARDTYPE 优先、缺失时查卡库；金卡按池卡归一记 3 份（CR-15）。
    pub fn rebuild_bg_pool_holding(&mut self, ctx: &BgContext<'_>) {
        let mut held: IndexMap<i64, BgPoolHold> = IndexMap::new();
        let hand_minion = |eid: i64, card_id: &str| -> bool {
            match self.session.bg_hand_types.get(&eid).map(String::as_str) {
                Some(t) => t == "MINION",
                None => {
                    ctx.cards
                        .bg_card(card_id)
                        .and_then(|c| c.card_type)
                        .as_deref()
                        == Some("MINION")
                }
            }
        };
        let mut entries: Vec<(i64, String)> = self
            .session
            .bg_my_play_minions
            .iter()
            .map(|(eid, m)| (*eid, m.card_id.clone()))
            .collect();
        for (eid, card_id) in ctx.my_hand {
            if !card_id.is_empty()
                && !self.session.bg_my_play_minions.contains_key(eid)
                && hand_minion(*eid, card_id)
            {
                entries.push((*eid, card_id.clone()));
            }
        }
        for (eid, card_id) in entries {
            if card_id.is_empty() {
                continue;
            }
            let (base, golden) = bg_pool_base_of(
                &card_id,
                self.session.bg_premium_entities.contains(&eid),
                ctx.cards,
            );
            let copies = if golden { BG_GOLDEN_POOL_COPIES } else { 1 };
            held.insert(eid, BgPoolHold { base, copies });
        }
        let mut seen: IndexMap<String, i64> = IndexMap::new();
        for hold in held.values() {
            *seen.entry(hold.base.clone()).or_insert(0) += hold.copies;
        }
        if seen != self.session.bg_pool_seen || held != self.session.bg_pool_held {
            self.session.bg_pool_counted = held.keys().copied().collect();
            self.session.bg_pool_held = held;
            self.session.bg_pool_seen = seen;
            self.bump_pool_seen_rev();
        }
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
        // B3-01：同一大厅玩家已有有名英雄时，后到的同 pid 英雄是战斗副本 / Duo 预建副本，
        // 不另起一行（以前每场战斗的英雄副本都新增一条，英雄表涨到 17 条）
        let mapped_named = mapped_entity_id
            .filter(|eid| *eid != entity_id)
            .and_then(|eid| self.session.heroes_bg.get(&eid))
            .is_some_and(|h| !h.hero_card_id.is_empty());
        if player_id != 0 && mapped_named {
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
                    let lobby = self.session.bg_lobby_pid_by_eid.contains_key(entity_id);
                    // 没有大厅身份的英雄只在场（PLAY）时登记：三选一候选在 HAND 里带印刷 HEALTH，
                    // 否则第一个候选会被当成「我的英雄」（CR-17）。区缺省（日志没给 ZONE）按旧口径放行。
                    // 排行榜实体（带 PLAYER_ID，在酒馆座位的 SETASIDE）不受区限制（B3-01）
                    if !lobby
                        && !self.session.heroes_bg.contains_key(entity_id)
                        && zone.as_deref().is_some_and(|z| z != "PLAY")
                    {
                        // 选定进 PLAY 时日志不重发生命，先记下（B3-02）
                        self.note_pending_hero_vital(*entity_id, tag, *value);
                        return;
                    }
                    let eid = if self.session.heroes_bg.contains_key(entity_id) {
                        Some(*entity_id)
                    } else {
                        self.register_bg_hero(*entity_id, card_id, *controller, ctx)
                    };
                    let Some(eid) = eid else {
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
                self.apply_bg_player_tag(
                    *entity_id,
                    *controller,
                    card_id,
                    card_type.as_deref(),
                    tag,
                    *value,
                    ctx,
                );
            }
            "PLAYER_ID" => {
                // B3-01：英雄实体上的大厅身份（解析器只对非 Player 实体发这个事件）。
                // 酒馆座位 SETASIDE 里的排行榜实体、战斗副本、Duo 预建副本都带它；副本不另起一行
                if *value > 0 {
                    self.session.bg_lobby_pid_by_eid.insert(*entity_id, *value);
                    let is_hero = match explicit_card_type(card_type.as_deref()) {
                        Some(t) => t == "HERO",
                        None => looks_like_bg_hero(card_id),
                    };
                    if is_hero && !card_id.is_empty() {
                        self.register_bg_hero(*entity_id, card_id, *controller, ctx);
                    }
                } else {
                    self.session.bg_lobby_pid_by_eid.shift_remove(entity_id);
                }
            }
            "BACON_DUMMY_PLAYER" => {
                if *value > 0
                    && card_type.as_deref() == Some("PLAYER")
                    && *controller > 0
                    && *controller != ctx.my_player_id
                {
                    self.session.bg_seat_pid = *controller;
                }
            }
            "BACON_CURRENT_COMBAT_PLAYER_ID" => {
                self.note_bg_combat_player(*controller, card_type.as_deref(), *value, ctx);
            }
            "BACON_DUO_TEAMMATE_PLAYER_ID" => {
                if ctx.my_player_id > 0 && *controller == ctx.my_player_id && *value > 0 {
                    self.session.bg_duo_teammate_pid = *value;
                    self.session.bg_duo_local_pid = ctx.my_player_id;
                }
            }
            "NEXT_OPPONENT_TEAMMATE_PLAYER_ID" => {
                if ctx.my_player_id > 0 && *controller == ctx.my_player_id {
                    self.session.bg_next_opp_mate_pid = *value;
                }
            }
            "BACON_DUO_TEAM_ID" => {
                let pid = if card_type.as_deref() == Some("PLAYER") {
                    (ctx.my_player_id > 0 && *controller == ctx.my_player_id)
                        .then_some(ctx.my_player_id)
                } else {
                    self.session.bg_lobby_pid_by_eid.get(entity_id).copied()
                };
                if let (Some(pid), true) = (pid, *value > 0) {
                    self.session.bg_duo_team_by_pid.insert(pid, *value);
                }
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

    // IR-G2-04：改 `#[expect]`（C3-10 的口径）——战棋玩家态标签的归属判定需要 entity_id /
    // controller / card_type / tag / value / ctx 一起看，拆结构体不会让调用点变清楚。
    #[expect(
        clippy::too_many_arguments,
        reason = "战棋玩家态标签归属判定需要这些字段一起看"
    )]
    fn apply_bg_player_tag(
        &mut self,
        entity_id: i64,
        controller: i64,
        card_id: &str,
        card_type: Option<&str>,
        tag: &str,
        value: i64,
        ctx: &BgContext<'_>,
    ) {
        // B3-01：名次 / 等级挂在本地 Player 实体、本地英雄与酒馆座位 SETASIDE 里的排行榜实体上；
        // 归属按大厅 playerId，不按控制者（7 名对手都挂在酒馆座位下）
        let Some(pid) = self.bg_player_tag_pid(entity_id, controller, card_type, ctx) else {
            return;
        };
        let mut hero_eid = self
            .session
            .bg_player_hero
            .get(&pid)
            .copied()
            .filter(|eid| self.session.heroes_bg.contains_key(eid));
        if hero_eid.is_none() {
            // 英雄尚未注册时先占位（等 zone/HEALTH 补 cardId）；Player 实体不当英雄卡
            let placeholder_card = if card_type == Some("PLAYER") {
                ""
            } else {
                card_id
            };
            hero_eid = self.ensure_bg_hero(entity_id, placeholder_card, pid, ctx);
        }
        let Some(eid) = hero_eid else { return };
        let turn = ctx.turn;
        let Some(hero) = self.session.heroes_bg.get_mut(&eid) else {
            return;
        };
        if tag == "PLAYER_TECH_LEVEL" {
            // IR-B-01：Duo 每场战斗 TagTransfer 换座位时，本地 Player 实体的等级先清 0 再恢复原值
            // （Duo 预建副本移出对局时也清 0）。0 不是等级：不改 tech_level，更不记升本。
            // 升本只在超过已见最高等级时记——战棋等级只升不降，陈旧副本的旧值不会让它回头再记一遍。
            if value > 0 {
                let peak = hero
                    .tier_ups
                    .iter()
                    .flatten()
                    .map(|up| up.tier)
                    .chain(hero.tech_level)
                    .max();
                hero.tech_level = Some(value);
                if peak.is_some_and(|peak| value > peak) {
                    hero.tier_ups
                        .get_or_insert_with(Vec::new)
                        .push(BgTierUpVM { tier: value, turn });
                }
            }
        } else {
            hero.place = Some(value);
        }
    }

    /// 玩家标签（名次 / 等级）属于哪个大厅玩家：本地 Player 实体 → 我；带 `PLAYER_ID` 的英雄 →
    /// 该 pid；已登记的英雄 → 它的 pid；本地控制、尚未带 `PLAYER_ID` 的英雄 → 我。
    /// 酒馆座位的 Player 实体与战斗副本（无 `PLAYER_ID`）不属于任何人。
    fn bg_player_tag_pid(
        &self,
        entity_id: i64,
        controller: i64,
        card_type: Option<&str>,
        ctx: &BgContext<'_>,
    ) -> Option<i64> {
        let me = ctx.my_player_id;
        if card_type == Some("PLAYER") {
            return (me > 0 && controller == me).then_some(me);
        }
        if let Some(pid) = self.session.bg_lobby_pid_by_eid.get(&entity_id) {
            return Some(*pid);
        }
        if let Some(hero) = self.session.heroes_bg.get(&entity_id) {
            return (hero.player_id > 0).then_some(hero.player_id);
        }
        (me > 0 && controller == me).then_some(me)
    }

    /// `BACON_CURRENT_COMBAT_PLAYER_ID`（B3-05）：两个座位都有，值是此刻在该座位出战的大厅玩家。
    /// Duo 里一方出战者阵亡后队友接力上场，值会在同一场战斗里改变。
    fn note_bg_combat_player(
        &mut self,
        seat: i64,
        card_type: Option<&str>,
        value: i64,
        ctx: &BgContext<'_>,
    ) {
        if card_type != Some("PLAYER") || seat <= 0 {
            return;
        }
        if value <= 0 {
            self.session.bg_combat_pid_by_seat.shift_remove(&seat);
            return;
        }
        let previous = self.session.bg_combat_pid_by_seat.insert(seat, value);
        if previous.is_some_and(|p| p != value) {
            // 接力上场的出战者重新开始收集
            self.session.bg_frozen_fighters.shift_remove(&value);
        }
        // 对手座位的首位出战者就是本场交手对手的阵容归属（Duo 里可能是对手的队友先上）
        if seat != ctx.my_player_id
            && self.session.bg_in_combat
            && self.session.bg_board_collecting
            && !self.session.bg_board_frozen
            && self.session.bg_board_buf.is_empty()
        {
            self.session.bg_board_owner_pid = value;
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
    ///
    /// B3-03：由 GameEntity `TURN` 进入偶数回合触发（[`Self::on_bg_turn`]）。
    pub fn begin_bg_board_snap(&mut self, ctx: &BgContext<'_>) {
        // 开战前冻结「差一张」快照：战斗克隆/阵亡会搅乱 PLAY 计数
        self.session.bg_triples_frozen = false;
        self.refresh_bg_triples_near(ctx);
        self.session.bg_triples_frozen = true;
        self.session.bg_board_buf.clear();
        self.session.bg_duo_board_buf.clear();
        self.session.bg_duo_observed_pids.clear();
        self.session.bg_frozen_fighters.clear();
        if ctx.my_player_id > 0 {
            self.session.bg_duo_observed_pids.insert(ctx.my_player_id);
        }
        self.session.bg_board_collecting = true;
        self.session.bg_board_frozen = false;
        self.session.bg_in_combat = true;
        // 交手对手：对手座位已宣告出战者（BACON_CURRENT_COMBAT_PLAYER_ID）时以它为准
        let seat_fighter = self
            .session
            .bg_combat_pid_by_seat
            .iter()
            .find(|(seat, pid)| **seat != ctx.my_player_id && **pid > 0)
            .map(|(_, pid)| *pid);
        self.session.bg_board_owner_pid = seat_fighter.unwrap_or(self.session.bg_next_opp_pid);
        // 冻结战斗回合号：commit 时 TURN 可能已前进
        self.session.bg_board_snap_turn = ctx.turn;
        self.snapshot_my_combat_board(ctx);
        self.prune_bg_minion_combat(ctx);
    }

    /// 交手对手阵容收束：把缓冲提交到交手英雄 / 全局槽（TS `commitBgBoardSnap`）。
    ///
    /// 首攻时提交一次（此后冻结），回到商店时若还没提交过再提交。Duo 的出战者分桶另由
    /// [`Self::commit_bg_duo_boards`] 在战斗结束时提交。
    pub fn commit_bg_board_snap(&mut self, ctx: &BgContext<'_>) {
        if !self.session.bg_board_collecting && self.session.bg_board_buf.is_empty() {
            return;
        }
        self.session.bg_board_collecting = false;
        let snap = self.bg_board_buf_cards();
        self.session.bg_board_buf.clear();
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
    ///
    /// B3-05：Duo 队友在我方座位出战时，座位上是队友的阵容，不覆盖我方快照。
    pub fn snapshot_my_combat_board(&mut self, ctx: &BgContext<'_>) {
        if self.session.bg_in_combat
            && self.fighter_on_seat(ctx.my_player_id, ctx) != ctx.my_player_id
        {
            return;
        }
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

    /// Duo：战斗结束时把各出战者的阵容落盘（B3-05）。
    ///
    /// 真实 Duo 日志里一场战斗先由两队各一人出战，一方阵亡后队友接力；我方队友出战时他的随从
    /// 出现在**我方座位**上。本场没有出战的人保留上一场的盘面（不按空盘落盘）；对手一方的
    /// 出战者同时把盘面记进各自英雄的交手历史。
    fn commit_bg_duo_boards(&mut self, ctx: &BgContext<'_>) {
        if !is_battlegrounds_duo(ctx.game_type) {
            return;
        }
        if let Some(mine) = self.session.my_combat_board.clone() {
            self.session
                .bg_duo_combat_boards
                .insert(ctx.my_player_id, mine);
        }
        let turn = self.commit_turn(ctx);
        let fighters: Vec<i64> = self.session.bg_duo_board_buf.keys().copied().collect();
        let my_mate = self.session.bg_teammate_of(ctx.my_player_id);
        for player_id in fighters {
            if player_id == ctx.my_player_id {
                continue;
            }
            let cards = self.bg_duo_board_cards(player_id);
            self.session.bg_duo_combat_boards.insert(
                player_id,
                BgBoardSnap {
                    turn,
                    cards: cards.clone(),
                },
            );
            if player_id == my_mate || player_id == self.session.bg_last_combat_opp_pid {
                continue;
            }
            if let Some(eid) = self.session.bg_player_hero.get(&player_id).copied() {
                if let Some(hero) = self.session.heroes_bg.get_mut(&eid) {
                    hero.last_board = Some(cards.clone());
                    append_boards_history(hero.boards.get_or_insert_with(Vec::new), turn, cards);
                }
            }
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
    /// 本版本不移植战斗模拟，`BgVM` 没有 `sim*` 字段（D-5）。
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
            // IR-B-07：Duo 的名次是队伍名次（1–4）、前二为胜；渲染层按它换着色口径
            is_duo: is_battlegrounds_duo(ctx.game_type).then_some(true),
            ..BgVM::default()
        };
        out.gold = self.session.bg_gold.get(&ctx.my_player_id).copied();
        // B3-16：下回合金币的净调整 = 额外 − 透支（两个都没有就不显示）
        let extra = self.session.bg_gold_next.get(&ctx.my_player_id).copied();
        let overdrawn = self
            .session
            .bg_gold_overdrawn
            .get(&ctx.my_player_id)
            .copied();
        out.gold_next = match (extra, overdrawn) {
            (None, None) => None,
            (e, o) => Some(e.unwrap_or(0) - o.unwrap_or(0)),
        };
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
        // WP-4C：饰品 / 黑暗赠礼选择窗口打开时出候选表（统计由 hm-app 叠上）
        out.offer = bg_offer_vm(
            self.session.bg_offer.as_ref(),
            |id| name_of(ctx, id),
            |eid| dark_gift_attached(eid, ctx.ench_parent, ctx.ench_cards),
        );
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
        // Duo 队友（B3-05 的 BACON_DUO_* 口径；单人局为 0）
        let my_mate = self.session.bg_teammate_of(ctx.my_player_id);
        for hero in self.session.heroes_bg.values() {
            if hero.hero_card_id.is_empty() {
                continue;
            }
            // 过滤不是大厅玩家的英雄：Bob（含皮肤）、占位英雄、克尔苏加德（B3-01 / B3-02）
            if is_bob_hero_card(&hero.hero_card_id)
                || is_bg_hero_placeholder(&hero.hero_card_id)
                || is_bg_ghost_hero(&hero.hero_card_id)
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
                tech_level: hero.tech_level,
                place: hero.place,
                is_mine: (hero.player_id == ctx.my_player_id).then_some(true),
                is_next_opponent: hero.is_next_opponent.then_some(true),
                is_last_combat_opponent: (hero.player_id > 0
                    && hero.player_id == self.session.bg_last_combat_opp_pid)
                    .then_some(true),
                player_name: ctx.player_names.get(&hero.player_id).cloned(),
                // IR-B-07：队伍口径进实时 VM，渲染层据此标出队友
                is_teammate: (my_mate > 0 && hero.player_id == my_mate).then_some(true),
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

    /// 上一次 [`Self::bg_pool_vm`] 给出的那份池 VM 的身份（C1-08，见 [`BgPoolCache::id`]）；
    /// 非战棋局 / 尚未组装 / 一局结束后为 `None`。
    #[must_use]
    pub fn pool_vm_identity(&self) -> Option<u64> {
        self.pool_cache.as_ref().map(BgPoolCache::id)
    }
}

/* ═════════════════════ 自由函数 ═════════════════════ */

/// `pid` 是否与我同队（TS `isBgTeammate`），按显式会话。
///
/// 与 [`BgSession::bg_teammate_of`] 同一个口径（IR-B-08）：`BACON_DUO_TEAMMATE_PLAYER_ID` /
/// `NEXT_OPPONENT_TEAMMATE_PLAYER_ID` → `BACON_DUO_TEAM_ID` 同队 → 合成夹具才有意义的 `TEAM_ID`。
/// 此前这里只比 `TEAM_ID`（真实日志恒等于 PlayerID），`resolve_opp_pid` 会把队友当成对手。
#[must_use]
pub fn is_bg_teammate_of(session: &BgSession, pid: i64, ctx: &BgContext<'_>) -> bool {
    if pid <= 0 || pid == ctx.my_player_id {
        return false;
    }
    session.bg_teammate_of(ctx.my_player_id) == pid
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

/// 对手饰品：每场战斗亮出的都是新副本实体，按 cardId 去重（B3-08）。
fn push_hero_trinket_card(session: &mut BgSession, hero_eid: i64, entity_id: i64, card_id: &str) {
    let Some(hero) = session.heroes_bg.get_mut(&hero_eid) else {
        return;
    };
    let trinkets = hero.trinkets.get_or_insert_with(Vec::new);
    if trinkets.iter().any(|t| t.card_id == card_id) {
        return;
    }
    trinkets.push(BgTrinketRef {
        entity_id,
        card_id: card_id.to_string(),
    });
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
    use crate::cards_db::CardData;
    use crate::test_support::{BgPoolRule, MapCardsDb};

    /// 最小卡库：只喂战棋要的四项（type / name / cost / races / techLevel）。
    ///
    /// 共用替身（C3-14）：精确 id、不查 dbf、非标准，随从池 = 有 techLevel 的卡减去排除名单
    /// （金卡 `TB_BaconUps_*` 之类带等级却不在池里）。`bg_card` / `bg_card_by_alias` 由 trait
    /// 默认实现从 `CardData` 投影。
    type FakeDb = MapCardsDb;

    fn fake_db() -> FakeDb {
        MapCardsDb {
            dbf_lookup: false,
            standard_sets: false,
            bg_pool: BgPoolRule::TechLevelExcept(Vec::new()),
            ..MapCardsDb::default()
        }
    }

    /// 造卡的便捷方法（扩展 trait：不在共用替身上加只服务本文件的固有方法）。
    trait FakeDbExt: Sized {
        fn with(self, id: &str, card_type: &str, cost: i64, tier: Option<i64>) -> Self;
        fn with_races(self, id: &str, tier: i64, races: &[&str]) -> Self;
        /// 带 techLevel 但不在随从池里的卡。
        fn exclude_from_pool(&mut self, id: &str);
    }

    impl FakeDbExt for FakeDb {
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

        fn exclude_from_pool(&mut self, id: &str) {
            if let BgPoolRule::TechLevelExcept(excluded) = &mut self.bg_pool {
                excluded.push(id.to_string());
            }
        }
    }

    /// 上下文字段单独一层：`ops` 与 `cs` 是两个字段，借用互不相干
    /// （`h.ops.bg_pool_vm(&h.cs.ctx(db))` 才借得动）。
    #[derive(Debug, Default)]
    struct Cs {
        my_hand: IndexMap<i64, String>,
        player_names: IndexMap<i64, String>,
        empty_i64: IndexMap<i64, i64>,
        ench_parent: IndexMap<i64, i64>,
        ench_cards: IndexMap<i64, String>,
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
                ench_parent: &self.ench_parent,
                ench_cards: &self.ench_cards,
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
            block_ctx: None,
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

    /// B1：只记我方占用。B3-01：商店阶段酒馆座位上的随从是 Bob 的商店，不开盘面收集。
    #[test]
    fn pool_holding_counts_my_side_only() {
        let db = fake_db().with("BG_A", "MINION", 0, Some(1));
        let mut h = Harness::new("GT_BATTLEGROUNDS");
        h.feed(&db, &turn_at(1, 1));
        h.feed(&db, &zone(50, "BG_A", 1, "HAND", "PLAY"));
        assert_eq!(h.ops.session().bg_pool_seen.get("BG_A"), Some(&1));
        // 酒馆座位（9）的同名随从不计
        h.feed(&db, &zone(51, "BG_A", SEAT, "CREATED", "PLAY"));
        assert_eq!(h.ops.session().bg_pool_seen.get("BG_A"), Some(&1));
        assert!(
            !h.ops.session().bg_board_collecting,
            "商店阶段的座位随从不是对手阵容"
        );
        assert!(h.ops.session().bg_shop.contains_key(&51), "而是商店");
    }

    /// B1：卖出 / 回手自动回补——日志里并没有「卖出」这个事件，靠的就是离场释放。
    #[test]
    fn pool_holding_refunds_on_leave() {
        let db = fake_db().with("BG_A", "MINION", 0, Some(1));
        let mut h = Harness::new("GT_BATTLEGROUNDS");
        h.feed(&db, &zone(50, "BG_A", 1, "HAND", "PLAY"));
        assert_eq!(h.ops.session().bg_pool_seen.get("BG_A"), Some(&1));
        h.feed(&db, &zone(50, "BG_A", 1, "PLAY", "SETASIDE"));
        assert_eq!(h.ops.session().bg_pool_seen.get("BG_A"), None);
    }

    /// 三连守恒：金卡占 3 份。
    #[test]
    fn golden_minion_holds_three_copies() {
        let db = fake_db().with("BG_A", "MINION", 0, Some(1));
        let mut h = Harness::new("GT_BATTLEGROUNDS");
        h.feed(&db, &zone(60, "BG_A_G", 1, "HAND", "PLAY"));
        assert_eq!(
            h.ops.session().bg_pool_seen.get("BG_A"),
            Some(&BG_GOLDEN_POOL_COPIES),
            "金卡按基础 id 记 3 份"
        );
    }

    /// B3-04：战斗阶段整段不记账（离场不释放、新进 PLAY 不计），回到商店按场上 + 手牌重算。
    #[test]
    fn combat_window_does_not_refund_pool_holding() {
        let db = fake_db().with("BG_A", "MINION", 0, Some(1));
        let mut h = Harness::new("GT_BATTLEGROUNDS");
        h.feed(&db, &turn_at(1, 1));
        h.feed(&db, &zone(50, "BG_A", 1, "HAND", "PLAY"));
        h.feed(&db, &turn_at(2, SEAT));
        assert!(h.ops.session().bg_in_combat, "偶数回合是战斗");
        h.feed(&db, &zone(50, "BG_A", 1, "PLAY", "GRAVEYARD"));
        assert_eq!(
            h.ops.session().bg_pool_seen.get("BG_A"),
            Some(&1),
            "战斗中阵亡不回补"
        );
        h.feed(&db, &turn_at(3, 1));
        assert_eq!(
            h.ops.session().bg_pool_seen.get("BG_A"),
            None,
            "回到商店按场上重算：它已不在场"
        );
    }

    /// 按可用部落过滤 + Duo 的「余 n」不可信标记。
    #[test]
    fn pool_vm_filters_races_and_flags_duo_doubt() {
        let db = fake_db()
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

        // D-16：Duo 份数表与单人相同，「余 n」照常给出
        let mut duo = Harness::new("GT_BATTLEGROUNDS_DUO");
        let vm = duo.ops.bg_pool_vm(&duo.cs.ctx(&db)).expect("池");
        assert_eq!(vm.remaining_doubt, None);
        assert_eq!(vm.tiers[0].minions[0].remaining, Some(15));
    }

    /// D-5：本构建不提供战斗模拟，`BgVM` 序列化出来没有任何 `sim*` 键
    /// （此前恒带 `simUnsupportedReason: "unsupported"`，悬浮层据此常驻一行「暂不支持」）。
    #[test]
    fn bg_vm_carries_no_simulation_keys() {
        let db = fake_db();
        let h = Harness::new("GT_BATTLEGROUNDS");
        let vm = h.ops.bg_vm(&h.cs.ctx(&db)).expect("战棋局必有 VM");
        let json = serde_json::to_value(&vm).expect("序列化");
        let sim_keys: Vec<&String> = json
            .as_object()
            .expect("对象")
            .keys()
            .filter(|k| k.starts_with("sim"))
            .collect();
        assert!(sim_keys.is_empty(), "BgVM 不得再带模拟字段：{sim_keys:?}");

        let mut off = BgOps::new();
        assert!(off.bg_vm(&h.cs.ctx(&db)).is_none(), "非战棋局 VM 为 null");
        assert!(off.bg_pool_vm(&h.cs.ctx(&db)).is_none());
    }

    /// 英雄选择候选只在对局早期收；选定后离手即清。
    #[test]
    fn hero_picks_only_before_turn_cutoff() {
        let db = fake_db();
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
        let db = fake_db();
        let mut h = Harness::new("GT_BATTLEGROUNDS");
        let ctx_db: &dyn CardsDb = &db;
        h.ops.note_bg_dark_gift("BG36_110", &h.cs.ctx(ctx_db));
        assert!(!h.ops.session().bg_dark_gift_seen);
        h.ops
            .note_bg_dark_gift("BG36_MidGameEffect_007e", &h.cs.ctx(ctx_db));
        assert!(h.ops.session().bg_dark_gift_seen);

        let listed = FakeDb {
            dark_gifts: vec!["WHATEVER".into()],
            ..fake_db()
        };
        let mut h2 = Harness::new("GT_BATTLEGROUNDS");
        let listed_db: &dyn CardsDb = &listed;
        h2.ops.note_bg_dark_gift("WHATEVER", &h2.cs.ctx(listed_db));
        assert!(h2.ops.session().bg_dark_gift_seen);
    }

    /// 血线走 `bg_hero_hp` 这**唯一**一份有效生命算法；英雄行只给展示用生命 + 护甲两栏
    /// （`BgHeroVM.effectiveHealth` 原本只喂手动模拟，C2-09 随模拟一并删掉）。
    #[test]
    fn hp_curve_and_hero_row_share_one_effective_health() {
        let db = fake_db();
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
        assert_eq!(
            vm.heroes[0].health + vm.heroes[0].armor,
            33,
            "两栏相加即有效生命"
        );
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

    /// `NEXT_OPPONENT_PLAYER_ID` 改的是全体英雄的「下个对手」标记（B3-01：按大厅 PLAYER_ID）。
    #[test]
    fn next_opponent_flag_is_refreshed_for_all_heroes() {
        let db = fake_db();
        let mut h = Harness::new("GT_BATTLEGROUNDS");
        h.feed(&db, &tag(10, 1, "TB_BaconShop_HERO_01", "HEALTH", 40));
        lobby_hero(&mut h, &db, 11, "TB_BaconShop_HERO_02", 2);
        lobby_hero(&mut h, &db, 12, "TB_BaconShop_HERO_03", 3);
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
        let db = fake_db().with("BG_A", "MINION", 0, Some(1));
        let mut h = Harness::new("GT_BATTLEGROUNDS");
        h.feed(&db, &zone(50, "BG_A", 1, "HAND", "PLAY"));
        assert!(!h.ops.session().bg_pool_seen.is_empty());
        h.ops.reset_after_game();
        assert!(h.ops.session().bg_pool_seen.is_empty());
        assert!(!h.ops.bg_mode());
        assert!(h.ops.session().heroes_bg.is_empty());
    }

    /// 酒馆座位的 playerId（真实日志里 PlayerID 10 / 11 / 13 之类，这里取 9）。
    const SEAT: i64 = 9;

    /// GameEntity `TURN` 事件：奇数商店、偶数战斗（B3-03）。
    fn turn_at(turn: i64, current_player_id: i64) -> PowerEvent {
        PowerEvent::Turn {
            turn,
            current_player_id,
        }
    }

    /// 酒馆座位 SETASIDE 里的排行榜英雄：`PLAYER_ID` 先到，再带 HEALTH（真实日志的块内顺序）。
    fn lobby_hero(h: &mut Harness, db: &dyn CardsDb, eid: i64, card: &str, pid: i64) {
        let mut id_tag = tag(eid, SEAT, card, "PLAYER_ID", pid);
        if let PowerEvent::EntityTag {
            card_type, zone, ..
        } = &mut id_tag
        {
            *card_type = Some("HERO".to_string());
            *zone = Some("SETASIDE".to_string());
        }
        h.feed(db, &id_tag);
        let mut hp = tag(eid, SEAT, card, "HEALTH", 40);
        if let PowerEvent::EntityTag {
            card_type, zone, ..
        } = &mut hp
        {
            *card_type = Some("HERO".to_string());
            *zone = Some("SETASIDE".to_string());
        }
        h.feed(db, &hp);
    }

    /// 真实日志的攻击块恒 `Target=0`：解析器只给攻击者（B3-03）。
    fn attack() -> PowerEvent {
        PowerEvent::Attack {
            attacker_controller: 1,
            attacker_is_hero: false,
            target_controller: 0,
            target_is_hero: false,
            target_has_divine_shield: None,
        }
    }

    /// 一轮「商店 → 战斗 → 商店」的真实形态（B3-04）：开战时把我方场上随从复制到 SETASIDE，
    /// 原实体上场战斗、战后移出对局，副本在下个商店回合之前进 PLAY 成为真身。
    /// `board` 是开战时我方场上的 `(原实体, 副本实体, cardId)`。返回时已回到商店阶段。
    fn run_one_combat(h: &mut Harness, db: &dyn CardsDb, turn: i64, board: &[(i64, i64, &str)]) {
        h.feed(db, &turn_at(turn, SEAT));
        for (_, copy, card) in board {
            h.feed(db, &zone(*copy, card, 1, "CREATED", "SETASIDE"));
        }
        h.feed(db, &attack());
        for (orig, _, card) in board {
            h.feed(db, &zone(*orig, card, 1, "PLAY", "REMOVEDFROMGAME"));
        }
        for (_, copy, card) in board {
            h.feed(db, &zone(*copy, card, 1, "SETASIDE", "PLAY"));
        }
        h.feed(db, &turn_at(turn + 1, 1));
    }

    /// CR-14 / B3-04：战后商店阶段卖出（副本离场）必须回补。
    #[test]
    fn shop_phase_after_combat_refunds_sold_minion() {
        let db = fake_db().with("BG_A", "MINION", 0, Some(1));
        let mut h = Harness::new("GT_BATTLEGROUNDS");
        h.feed(&db, &turn_at(1, 1));
        h.feed(&db, &zone(50, "BG_A", 1, "HAND", "PLAY"));
        run_one_combat(&mut h, &db, 2, &[(50, 90, "BG_A")]);
        assert!(!h.ops.session().bg_in_combat, "回到商店即出战斗");
        assert_eq!(h.ops.session().bg_pool_seen.get("BG_A"), Some(&1));
        h.feed(&db, &zone(90, "BG_A", 1, "PLAY", "SETASIDE"));
        assert_eq!(
            h.ops.session().bg_pool_seen.get("BG_A"),
            None,
            "战后商店阶段卖出副本必须回补"
        );
    }

    /// CR-14 / B3-04：战后商店阶段三连——两张副本 + 新买一张离场 −3、金卡入手 +3，净 3 份（余 12）。
    #[test]
    fn triple_in_shop_after_combat_holds_three_copies() {
        let db = fake_db().with("BG_A", "MINION", 0, Some(1));
        let mut h = Harness::new("GT_BATTLEGROUNDS");
        h.feed(&db, &turn_at(1, 1));
        h.feed(&db, &zone(50, "BG_A", 1, "HAND", "PLAY"));
        h.feed(&db, &zone(51, "BG_A", 1, "HAND", "PLAY"));
        run_one_combat(&mut h, &db, 2, &[(50, 90, "BG_A"), (51, 91, "BG_A")]);
        h.feed(&db, &zone(52, "BG_A", 1, "SETASIDE", "HAND"));
        h.feed(&db, &zone(90, "BG_A", 1, "PLAY", "SETASIDE"));
        h.feed(&db, &zone(91, "BG_A", 1, "PLAY", "SETASIDE"));
        h.feed(&db, &zone(52, "BG_A", 1, "HAND", "SETASIDE"));
        h.feed(&db, &zone(60, "BG_A_G", 1, "SETASIDE", "HAND"));
        assert_eq!(
            h.ops.session().bg_pool_seen.get("BG_A"),
            Some(&BG_GOLDEN_POOL_COPIES)
        );
        let vm = h.ops.bg_pool_vm(&h.cs.ctx(&db)).expect("池");
        assert_eq!(vm.tiers[0].minions[0].remaining, Some(12));
    }

    /// B3-04（CR-14 修错）：真实战斗流程里占用跟着副本走。139963 的小鬼 268 → 455 → 705：
    /// 开战复制、原实体战后移出对局、副本进 PLAY；战斗中的召唤物不计。回到商店后卖出副本要回补，
    /// 以前占用挂在已经消失的原实体上，卖出副本不回补。
    #[test]
    fn combat_clones_do_not_add_holding() {
        let db = fake_db()
            .with("BG_A", "MINION", 0, Some(1))
            .with("BG_T", "MINION", 0, Some(1));
        let mut h = Harness::new("GT_BATTLEGROUNDS");
        h.feed(&db, &turn_at(1, 1));
        h.feed(&db, &zone(268, "BG_A", 1, "HAND", "PLAY"));
        h.feed(&db, &turn_at(2, SEAT));
        h.feed(&db, &zone(455, "BG_A", 1, "CREATED", "SETASIDE"));
        h.feed(&db, &attack());
        // 战斗中的召唤物进出 PLAY
        h.feed(&db, &zone(730, "BG_T", 1, "CREATED", "PLAY"));
        h.feed(&db, &zone(268, "BG_A", 1, "PLAY", "GRAVEYARD"));
        h.feed(&db, &zone(730, "BG_T", 1, "PLAY", "REMOVEDFROMGAME"));
        h.feed(&db, &zone(268, "BG_A", 1, "GRAVEYARD", "REMOVEDFROMGAME"));
        h.feed(&db, &zone(455, "BG_A", 1, "SETASIDE", "PLAY"));
        assert_eq!(h.ops.session().bg_pool_seen.get("BG_T"), None, "召唤物不计");
        h.feed(&db, &turn_at(3, 1));
        assert_eq!(h.ops.session().bg_pool_seen.get("BG_A"), Some(&1));
        assert!(
            h.ops.session().bg_pool_held.contains_key(&455),
            "占用挂在副本上"
        );
        h.feed(&db, &zone(455, "BG_A", 1, "PLAY", "SETASIDE"));
        assert_eq!(
            h.ops.session().bg_pool_seen.get("BG_A"),
            None,
            "卖出副本回补"
        );
    }

    /// CR-16 / B3-07：内存侧车给的 `MECH` 与卡库随从种族 `MECHANICAL` 同一口径——本局有机械时
    /// 机械随从不能整档消失；「已见种族」也按同一口径记。
    #[test]
    fn mech_subset_keeps_mechanical_minions_in_pool() {
        let db =
            fake_db()
                .with_races("BG_K", 1, &["MECHANICAL"])
                .with_races("BG_M", 1, &["MURLOC"]);
        let mut h = Harness::new("GT_BATTLEGROUNDS");
        h.ops.session_mut().bg_available_races =
            crate::bg::tribes::bg_tribe_set(&["MECHANICAL".to_string()]);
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
        // 日志里挂在随从上的 BACON_SUBSET_* 不改本局种族（B3-07）
        h.feed(&db, &tag(50, 1, "BG_K", "BACON_SUBSET_MURLOC", 1));
        assert_eq!(
            h.ops
                .bg_vm(&h.cs.ctx(&db))
                .and_then(|vm| vm.available_races),
            Some(vec!["MECH".to_string()])
        );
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
        db.exclude_from_pool(golden_id);
        db
    }

    /// CR-15：池内随从的金卡 id 是 `TB_BaconUps_*`，只剥 `_G` 归一不了；
    /// 快照没有 `battlegroundsNormalDbfId`，按「同名 + 同 techLevel 的池卡」归一，且按金卡记 3 份。
    #[test]
    fn tb_bacon_ups_golden_normalizes_to_pool_card() {
        let db = with_ups_golden(
            fake_db().with("BGS_004", "MINION", 0, Some(1)),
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
            fake_db().with("BGS_004", "MINION", 0, Some(1)),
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
        let db = fake_db();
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
        let db = fake_db().with("BG_A", "MINION", 1, Some(1));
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

    fn player_tag(controller: i64, tag_name: &str, value: i64) -> PowerEvent {
        let mut ev = tag(controller + 100, controller, "", tag_name, value);
        if let PowerEvent::EntityTag {
            card_type, zone, ..
        } = &mut ev
        {
            *card_type = Some("PLAYER".to_string());
            *zone = Some("PLAY".to_string());
        }
        ev
    }

    /// B3-01：酒馆座位下没有 `PLAYER_ID` 的英雄（Bob 皮肤、战斗副本、克尔苏加德）不是大厅玩家；
    /// 带同一 `PLAYER_ID` 的副本不另起一行；名次挂在排行榜实体上，不按控制者。
    #[test]
    fn seat_heroes_are_keyed_by_lobby_player_id() {
        let db = fake_db();
        let mut h = Harness::new("GT_BATTLEGROUNDS");
        h.feed(
            &db,
            &hero_zone(58, "TB_BaconShopBob_SKIN_A", SEAT, "CREATED", "PLAY"),
        );
        h.feed(
            &db,
            &hero_zone(57, "TB_BaconShop_HERO_KelThuzad", 1, "CREATED", "SETASIDE"),
        );
        lobby_hero(&mut h, &db, 201, "BG22_HERO_201", 4);
        let mut place = tag(201, SEAT, "BG22_HERO_201", "PLAYER_LEADERBOARD_PLACE", 6);
        if let PowerEvent::EntityTag {
            card_type, zone, ..
        } = &mut place
        {
            *card_type = Some("HERO".to_string());
            *zone = Some("SETASIDE".to_string());
        }
        h.feed(&db, &place);
        // 第一场战斗：座位 PLAY 里新建对手英雄副本（2022 年的副本不带 PLAYER_ID），Bob 移到 SETASIDE
        h.feed(
            &db,
            &hero_zone(453, "BG22_HERO_201", SEAT, "CREATED", "PLAY"),
        );
        let mut copy_damage = hero_tag(453, "BG22_HERO_201", "DAMAGE", 2, "PLAY");
        if let PowerEvent::EntityTag { controller, .. } = &mut copy_damage {
            *controller = SEAT;
        }
        h.feed(&db, &copy_damage);
        // Duo 的预建副本带同一个 PLAYER_ID
        lobby_hero(&mut h, &db, 471, "BG22_HERO_201", 4);
        assert_eq!(h.ops.session().bg_seat_pid, SEAT, "Bob 的控制者即酒馆座位");
        let rows: Vec<(i64, &str, Option<i64>)> = h
            .ops
            .session()
            .heroes_bg
            .values()
            .map(|x| (x.player_id, x.hero_card_id.as_str(), x.place))
            .collect();
        assert_eq!(rows, vec![(4, "BG22_HERO_201", Some(6))]);
        assert_eq!(
            h.ops.session().heroes_bg[&201].damage,
            0,
            "副本的伤害不写到排行榜实体（它有自己的 DAMAGE）"
        );
    }

    /// B3-03：招募阶段的攻击（Fishbait 等）不算开战，不冻结任何东西。
    #[test]
    fn recruit_phase_attack_does_not_start_combat() {
        let db = fake_db().with("BG_A", "MINION", 0, Some(1));
        let mut h = Harness::new("GT_BATTLEGROUNDS");
        h.feed(&db, &turn_at(1, 1));
        h.feed(&db, &zone(50, "BG_A", 1, "HAND", "PLAY"));
        h.feed(&db, &attack());
        assert!(!h.ops.session().bg_in_combat);
        assert!(!h.ops.session().bg_board_frozen);
        h.feed(&db, &zone(50, "BG_A", 1, "PLAY", "SETASIDE"));
        assert_eq!(
            h.ops.session().bg_pool_seen.get("BG_A"),
            None,
            "商店阶段卖出照常回补"
        );
    }

    /// B3-01 / B3-03：战斗阶段酒馆座位上新建的随从归本场交手对手（大厅 id），首攻冻结。
    #[test]
    fn combat_seat_minions_belong_to_next_opponent() {
        let db = fake_db()
            .with("BG_A", "MINION", 1, Some(1))
            .with("BG_B", "MINION", 2, Some(2));
        let mut h = Harness::new("GT_BATTLEGROUNDS");
        lobby_hero(&mut h, &db, 143, "TB_BaconShop_HERO_76", 8);
        h.feed(&db, &tag(14, 1, "", "NEXT_OPPONENT_PLAYER_ID", 8));
        h.feed(&db, &turn_at(1, 1));
        h.feed(&db, &zone(60, "BG_B", SEAT, "CREATED", "PLAY"));
        h.feed(&db, &turn_at(2, SEAT));
        h.feed(&db, &zone(701, "BG_A", SEAT, "CREATED", "PLAY"));
        h.feed(&db, &attack());
        h.feed(&db, &zone(701, "BG_A", SEAT, "PLAY", "GRAVEYARD"));
        h.feed(&db, &zone(702, "BG_B", SEAT, "CREATED", "PLAY"));
        h.feed(&db, &turn_at(3, 1));
        let hero = &h.ops.session().heroes_bg[&143];
        let board: Vec<&str> = hero
            .last_board
            .as_ref()
            .expect("交手阵容")
            .iter()
            .map(|c| c.card_id.as_str())
            .collect();
        assert_eq!(board, vec!["BG_A"], "开战时的阵容，首攻后阵亡 / 召唤不改");
        assert_eq!(h.ops.session().bg_last_combat_opp_pid, 8);
    }

    /// IR-B-08：「是否队友」只有一个口径——`is_bg_teammate_of`（tracker 的 `resolve_opp_pid` 用）
    /// 走 `BgSession::bg_teammate_of`（B3-05 的 `BACON_DUO_*`），不再只比真实日志里恒等于
    /// PlayerID、毫无信息量的 `TEAM_ID`。
    #[test]
    fn is_bg_teammate_of_agrees_with_session_teammate() {
        let db = fake_db();
        let mut h = Harness::new("GT_BATTLEGROUNDS_DUO");
        h.feed(
            &db,
            &PowerEvent::PlayerTeam {
                player_id: 1,
                team_id: 1,
            },
        );
        h.feed(
            &db,
            &PowerEvent::PlayerTeam {
                player_id: SEAT,
                team_id: SEAT,
            },
        );
        h.feed(&db, &player_tag(1, "BACON_DUO_TEAMMATE_PLAYER_ID", 3));
        assert_eq!(h.ops.session().bg_teammate_of(1), 3, "前置：会话认出队友 3");
        let ctx = h.cs.ctx(&db);
        assert!(
            is_bg_teammate_of(h.ops.session(), 3, &ctx),
            "与 bg_teammate_of 同口径：3 是队友"
        );
        assert!(!is_bg_teammate_of(h.ops.session(), SEAT, &ctx));
        assert!(!is_bg_teammate_of(h.ops.session(), 1, &ctx), "自己不是队友");
        assert!(!is_bg_teammate_of(h.ops.session(), 0, &ctx));
    }

    /// B3-05：真实 Duo 的队伍关系来自本地 Player 实体的 `BACON_DUO_TEAMMATE_PLAYER_ID` /
    /// `NEXT_OPPONENT_TEAMMATE_PLAYER_ID` 与英雄上的 `BACON_DUO_TEAM_ID`；`TEAM_ID` 恒等于 PlayerID。
    /// 队友在我方座位出战（我方座位的 `BACON_CURRENT_COMBAT_PLAYER_ID` = 队友）时上场的是队友的阵容；
    /// 对手座位上接力上场的对手队友阵容另存。
    #[test]
    fn duo_teammates_and_relay_boards_follow_bacon_tags() {
        let db = fake_db()
            .with("BG_A", "MINION", 1, Some(1))
            .with("BG_M", "MINION", 1, Some(1))
            .with("BG_O", "MINION", 1, Some(1));
        let mut h = Harness::new("GT_BATTLEGROUNDS_DUO");
        h.feed(
            &db,
            &PowerEvent::PlayerTeam {
                player_id: 1,
                team_id: 1,
            },
        );
        h.feed(
            &db,
            &PowerEvent::PlayerTeam {
                player_id: SEAT,
                team_id: SEAT,
            },
        );
        h.feed(&db, &player_tag(1, "BACON_DUO_TEAMMATE_PLAYER_ID", 3));
        lobby_hero(&mut h, &db, 143, "TB_BaconShop_HERO_45", 3);
        lobby_hero(&mut h, &db, 158, "TB_BaconShop_HERO_64", 6);
        lobby_hero(&mut h, &db, 97, "TB_BaconShop_HERO_94", 5);
        h.feed(&db, &tag(14, 1, "", "NEXT_OPPONENT_PLAYER_ID", 6));
        h.feed(&db, &player_tag(1, "NEXT_OPPONENT_TEAMMATE_PLAYER_ID", 5));
        assert_eq!(h.ops.session().bg_teammate_of(1), 3);
        assert_eq!(h.ops.session().bg_teammate_of(6), 5);
        h.feed(&db, &turn_at(1, 1));
        h.feed(&db, &zone(50, "BG_A", 1, "HAND", "PLAY"));
        h.feed(&db, &turn_at(2, SEAT));
        // 本场由队友 3 对阵对手 6 开打
        h.feed(&db, &player_tag(1, "BACON_CURRENT_COMBAT_PLAYER_ID", 3));
        h.feed(&db, &player_tag(SEAT, "BACON_CURRENT_COMBAT_PLAYER_ID", 6));
        h.feed(&db, &zone(80, "BG_M", 1, "CREATED", "PLAY"));
        h.feed(&db, &zone(81, "BG_O", SEAT, "CREATED", "PLAY"));
        h.feed(&db, &attack());
        // 对手 6 阵亡，队友 5 接力上场
        h.feed(&db, &player_tag(SEAT, "BACON_CURRENT_COMBAT_PLAYER_ID", 5));
        h.feed(&db, &zone(82, "BG_A", SEAT, "CREATED", "PLAY"));
        h.feed(&db, &attack());
        h.feed(&db, &zone(80, "BG_M", 1, "PLAY", "REMOVEDFROMGAME"));
        h.feed(&db, &turn_at(3, 1));
        let vm = h.ops.bg_vm(&h.cs.ctx(&db)).expect("VM");
        let duo = vm.duo_boards.expect("Duo 盘面");
        let ids = |b: &Option<BgDuoBoardVM>| -> Vec<String> {
            b.as_ref()
                .map(|x| x.board.cards.iter().map(|c| c.card_id.clone()).collect())
                .unwrap_or_default()
        };
        assert_eq!(ids(&duo.my_teammate), vec!["BG_M"], "队友在我方座位的阵容");
        assert_eq!(ids(&duo.opp_teammate), vec!["BG_A"], "对手队友接力的阵容");
        let opp: Vec<&str> = h.ops.session().heroes_bg[&158]
            .last_board
            .as_ref()
            .expect("主对手阵容")
            .iter()
            .map(|c| c.card_id.as_str())
            .collect();
        assert_eq!(opp, vec!["BG_O"]);
        assert_eq!(
            h.ops.session().bg_pool_seen.get("BG_M"),
            None,
            "队友的随从不占我方的池份"
        );
        assert_eq!(
            h.ops.session().bg_pool_seen.get("BG_A"),
            Some(&1),
            "只有我方场上那张，对手队友的同名随从不计"
        );
    }

    fn hand_zone(h: &mut Harness, db: &dyn CardsDb, eid: i64, card: &str, card_type: &str) {
        let mut ev = zone(eid, card, 1, "SETASIDE", "HAND");
        if let PowerEvent::Zone { card_type: ct, .. } = &mut ev {
            *ct = Some(card_type.to_string());
        }
        h.cs.my_hand.insert(eid, card.to_string());
        h.feed(db, &ev);
    }

    fn triples(h: &Harness, db: &dyn CardsDb) -> Vec<String> {
        h.ops
            .bg_vm(&h.cs.ctx(db))
            .and_then(|vm| vm.triples_near)
            .unwrap_or_default()
            .into_iter()
            .map(|c| c.card_id)
            .collect()
    }

    /// 「差一张三连」：场 + 手恰好 2 只同 cardId 的非金随从；3 只、金色（`_G` 或 PREMIUM）、
    /// 酒馆法术都不提示；英雄伙伴 `_Buddy` 是随从。战斗阶段冻结在开战前的快照
    /// （退役的 battlegrounds-763767a17dc7 / 876ac892bc98 / d283ce71a16b / 9b08743e724f /
    /// 81f7e79d4df0 / 45cd7f6087fa / 46a45561514d / 7ed89ef8fa3e 的真实形态改写，B3-18）。
    #[test]
    fn triples_near_counts_board_and_hand_and_freezes_in_combat() {
        let db = fake_db()
            .with("BG_A", "MINION", 1, Some(1))
            .with("BG_B", "MINION", 1, Some(1))
            .with("TB_BaconShop_HERO_33_Buddy", "MINION", 2, Some(2))
            .with("BG_SPELL", "BATTLEGROUND_SPELL", 1, None);
        let mut h = Harness::new("GT_BATTLEGROUNDS");
        h.feed(&db, &turn_at(1, 1));
        h.feed(&db, &zone(50, "BG_A", 1, "HAND", "PLAY"));
        hand_zone(&mut h, &db, 51, "BG_A", "MINION");
        h.feed(
            &db,
            &zone(52, "TB_BaconShop_HERO_33_Buddy", 1, "HAND", "PLAY"),
        );
        hand_zone(&mut h, &db, 53, "TB_BaconShop_HERO_33_Buddy", "MINION");
        hand_zone(&mut h, &db, 54, "BG_SPELL", "BATTLEGROUND_SPELL");
        hand_zone(&mut h, &db, 55, "BG_SPELL", "BATTLEGROUND_SPELL");
        let mut golden = zone(56, "BG_B", 1, "HAND", "PLAY");
        if let PowerEvent::Zone { premium, .. } = &mut golden {
            *premium = 1;
        }
        h.feed(&db, &golden);
        h.feed(&db, &zone(57, "BG_B", 1, "HAND", "PLAY"));
        let mut near = triples(&h, &db);
        near.sort();
        assert_eq!(near, vec!["BG_A", "TB_BaconShop_HERO_33_Buddy"]);
        // 开战：冻结；战斗中场上多出同名召唤物不改提示
        h.feed(&db, &turn_at(2, SEAT));
        h.feed(&db, &zone(58, "BG_A", 1, "CREATED", "PLAY"));
        let mut frozen = triples(&h, &db);
        frozen.sort();
        assert_eq!(frozen, near, "战斗中冻结");
        h.feed(&db, &zone(58, "BG_A", 1, "PLAY", "REMOVEDFROMGAME"));
        h.feed(&db, &turn_at(3, 1));
        h.feed(&db, &zone(59, "BG_A", 1, "HAND", "PLAY"));
        assert!(
            !triples(&h, &db).contains(&"BG_A".to_string()),
            "回到商店重算：3 只不再提示"
        );
    }

    /// 交手阵容卡的战斗属性：攻 / 血（扣伤害）/ 关键词 / 超级风怒连带风怒、关闭时无独立风怒则一并清掉；
    /// 附魔 cardId 随快照走（退役的 battlegrounds-ec8e669b3fb2、bgSimCapture-24a8daeef934 /
    /// 6c89dab80955、bgEnchant-41fbca1d62ac、bgReviewFixes-c4fef0827cb5 的真实形态改写）。
    #[test]
    fn opponent_board_cards_carry_combat_state_and_enchants() {
        let db = fake_db().with("BG_A", "MINION", 3, Some(3));
        let mut h = Harness::new("GT_BATTLEGROUNDS");
        lobby_hero(&mut h, &db, 143, "TB_BaconShop_HERO_76", 8);
        h.feed(&db, &tag(14, 1, "", "NEXT_OPPONENT_PLAYER_ID", 8));
        h.feed(&db, &turn_at(1, 1));
        h.feed(&db, &turn_at(2, SEAT));
        for (name, value) in [
            ("ATK", 5),
            ("HEALTH", 6),
            ("DAMAGE", 2),
            ("TAUNT", 1),
            ("MEGA_WINDFURY", 1),
        ] {
            h.feed(&db, &tag(701, SEAT, "BG_A", name, value));
        }
        h.cs.ench_parent.insert(900, 701);
        h.cs.ench_cards.insert(900, "BG_A_e".to_string());
        h.feed(&db, &tag(900, SEAT, "BG_A_e", "ATTACHED", 701));
        h.feed(&db, &zone(701, "BG_A", SEAT, "CREATED", "PLAY"));
        h.feed(&db, &tag(701, SEAT, "BG_A", "MEGA_WINDFURY", 0));
        h.feed(&db, &attack());
        let card = h.ops.session().heroes_bg[&143]
            .last_board
            .as_ref()
            .expect("交手阵容")[0]
            .clone();
        assert_eq!(card.atk, Some(5));
        assert_eq!(card.health, Some(4), "生命扣掉伤害");
        assert_eq!(card.taunt, Some(true));
        assert_eq!(card.mega_windfury, None, "超级风怒已关");
        assert_eq!(card.windfury, None, "没有独立风怒时一并清掉");
        assert_eq!(card.tech_level, Some(3), "酒馆等级取卡库");
        assert_eq!(card.enchant_card_ids, Some(vec!["BG_A_e".to_string()]));
    }

    /// 交手历史：按 ZONE_POSITION 保留左右顺序；同一回合覆盖；最多 6 条（退役的 bgBoards-* 改写）。
    #[test]
    fn opponent_board_history_keeps_order_and_caps() {
        let db = fake_db()
            .with("BG_A", "MINION", 1, Some(1))
            .with("BG_B", "MINION", 1, Some(1));
        let mut h = Harness::new("GT_BATTLEGROUNDS");
        lobby_hero(&mut h, &db, 143, "TB_BaconShop_HERO_76", 8);
        h.feed(&db, &tag(14, 1, "", "NEXT_OPPONENT_PLAYER_ID", 8));
        let mut eid = 1000;
        for round in 0..7 {
            let combat = 2 * round + 2;
            h.feed(&db, &turn_at(combat - 1, 1));
            h.feed(&db, &turn_at(combat, SEAT));
            // 右边的先建：BG_B 在 1 号位、BG_A 在 2 号位
            h.feed(&db, &tag(eid, SEAT, "BG_A", "ZONE_POSITION", 2));
            h.feed(&db, &zone(eid, "BG_A", SEAT, "CREATED", "PLAY"));
            h.feed(&db, &tag(eid + 1, SEAT, "BG_B", "ZONE_POSITION", 1));
            h.feed(&db, &zone(eid + 1, "BG_B", SEAT, "CREATED", "PLAY"));
            h.feed(&db, &attack());
            eid += 2;
        }
        h.feed(&db, &turn_at(15, 1));
        let boards = h.ops.session().heroes_bg[&143]
            .boards
            .clone()
            .expect("交手历史");
        assert_eq!(boards.len(), BG_BOARDS_MAX, "最多 6 条");
        assert_eq!(boards[0].turn, 4, "最旧的一条被挤掉");
        let order: Vec<&str> = boards[5].cards.iter().map(|c| c.card_id.as_str()).collect();
        assert_eq!(order, vec!["BG_B", "BG_A"], "按站位");
    }

    /// 英雄技能 / 任务奖励按大厅 playerId 归属：我方的挂我方；对手座位在战斗中亮出的挂本场对手；
    /// 离场清理（退役的 bgSimExtras-f728425ca084 改写，B3-01）。
    #[test]
    fn hero_power_and_quest_reward_are_owned_by_lobby_player() {
        let db = fake_db();
        let mut h = Harness::new("GT_BATTLEGROUNDS");
        h.feed(
            &db,
            &hero_zone(93, "TB_BaconShop_HERO_49", 1, "HAND", "PLAY"),
        );
        lobby_hero(&mut h, &db, 143, "TB_BaconShop_HERO_76", 8);
        h.feed(&db, &tag(14, 1, "", "NEXT_OPPONENT_PLAYER_ID", 8));
        let typed = |eid: i64, card: &str, controller: i64, t: &str, from: &str, to: &str| {
            let mut ev = zone(eid, card, controller, from, to);
            if let PowerEvent::Zone { card_type, .. } = &mut ev {
                *card_type = Some(t.to_string());
            }
            ev
        };
        h.feed(
            &db,
            &typed(
                148,
                "TB_BaconShop_HP_054",
                1,
                "HERO_POWER",
                "CREATED",
                "PLAY",
            ),
        );
        h.feed(
            &db,
            &typed(
                149,
                "BG24_Reward_1",
                1,
                "BATTLEGROUND_QUEST_REWARD",
                "CREATED",
                "PLAY",
            ),
        );
        h.feed(&db, &turn_at(1, 1));
        // 商店阶段 Bob 的技能不属于任何人
        h.feed(
            &db,
            &typed(
                60,
                "TB_BaconShop_HP_Bob",
                SEAT,
                "HERO_POWER",
                "CREATED",
                "PLAY",
            ),
        );
        h.feed(&db, &turn_at(2, SEAT));
        h.feed(
            &db,
            &typed(454, "BG22_HERO_201p", SEAT, "HERO_POWER", "CREATED", "PLAY"),
        );
        let vm = h.ops.bg_vm(&h.cs.ctx(&db)).expect("VM");
        let hp_of = |card: &str| {
            vm.heroes
                .iter()
                .find(|x| x.hero_card_id == card)
                .and_then(|x| x.hero_power_card_id.clone())
        };
        assert_eq!(
            hp_of("TB_BaconShop_HERO_49").as_deref(),
            Some("TB_BaconShop_HP_054")
        );
        assert_eq!(
            hp_of("TB_BaconShop_HERO_76").as_deref(),
            Some("BG22_HERO_201p")
        );
        let mine = vm
            .heroes
            .iter()
            .find(|x| x.is_mine == Some(true))
            .expect("我方");
        assert_eq!(mine.quest_rewards, Some(vec!["BG24_Reward_1".to_string()]));
        h.feed(
            &db,
            &typed(
                149,
                "BG24_Reward_1",
                1,
                "BATTLEGROUND_QUEST_REWARD",
                "PLAY",
                "GRAVEYARD",
            ),
        );
        h.feed(
            &db,
            &typed(
                454,
                "BG22_HERO_201p",
                SEAT,
                "HERO_POWER",
                "PLAY",
                "REMOVEDFROMGAME",
            ),
        );
        let vm = h.ops.bg_vm(&h.cs.ctx(&db)).expect("VM");
        assert!(
            vm.heroes.iter().all(|x| x.quest_rewards.is_none()),
            "离场清理"
        );
        assert_eq!(
            vm.heroes
                .iter()
                .find(|x| x.hero_card_id == "TB_BaconShop_HERO_76")
                .and_then(|x| x.hero_power_card_id.clone()),
            None
        );
    }

    /// 等级升高记 tierUps（按回合）；排行榜实体上的 `PLAYER_TECH_LEVEL` 按大厅 id 归属
    /// （退役的 battlegrounds-12eebd49f4a9 改写）。
    #[test]
    fn tier_ups_are_recorded_on_lobby_heroes() {
        let db = fake_db();
        let mut h = Harness::new("GT_BATTLEGROUNDS");
        lobby_hero(&mut h, &db, 201, "BG22_HERO_201", 4);
        let tier = |value: i64| {
            let mut ev = tag(201, SEAT, "BG22_HERO_201", "PLAYER_TECH_LEVEL", value);
            if let PowerEvent::EntityTag {
                card_type, zone, ..
            } = &mut ev
            {
                *card_type = Some("HERO".to_string());
                *zone = Some("SETASIDE".to_string());
            }
            ev
        };
        h.cs.turn = 1;
        h.feed(&db, &tier(1));
        h.cs.turn = 5;
        h.feed(&db, &tier(2));
        h.cs.turn = 9;
        h.feed(&db, &tier(3));
        let hero = &h.ops.session().heroes_bg[&201];
        assert_eq!(hero.tech_level, Some(3));
        let ups: Vec<(i64, i64)> = hero
            .tier_ups
            .iter()
            .flatten()
            .map(|t| (t.tier, t.turn))
            .collect();
        assert_eq!(ups, vec![(2, 5), (3, 9)]);
    }

    /// IR-B-01：Duo 的 TagTransfer 每场战斗把本地 Player 实体的等级清 0 再恢复——0→N 不是升本；
    /// 陈旧副本带来的旧值（低于已见最高等级）回头再升也不记。0 不覆盖当前等级。
    #[test]
    fn tag_transfer_zero_reset_is_not_a_tier_up() {
        let db = fake_db();
        let mut h = Harness::new("GT_BATTLEGROUNDS_DUO");
        let player_tier = |value: i64| {
            let mut ev = tag(2, 1, "", "PLAYER_TECH_LEVEL", value);
            if let PowerEvent::EntityTag { card_type, .. } = &mut ev {
                *card_type = Some("PLAYER".to_string());
            }
            ev
        };
        let ups = |h: &Harness| -> Vec<(i64, i64)> {
            h.ops
                .session()
                .heroes_bg
                .values()
                .flat_map(|hero| hero.tier_ups.iter().flatten())
                .map(|t| (t.tier, t.turn))
                .collect()
        };
        let my_tier = |h: &Harness| -> Option<i64> {
            h.ops
                .session()
                .heroes_bg
                .values()
                .find_map(|hero| hero.tech_level)
        };
        for (turn, value) in [
            (1, 1),
            (2, 0), // 第一场战斗：TagTransfer 清 0
            (2, 1), // 恢复
            (3, 2), // 真升本
            (4, 0),
            (4, 2),
            (5, 1), // 陈旧副本的旧值
            (6, 2),
            (9, 3), // 真升本
        ] {
            h.cs.turn = turn;
            h.feed(&db, &player_tier(value));
            if value == 0 {
                assert_ne!(my_tier(&h), Some(0), "0 不覆盖当前等级（turn {turn}）");
            }
        }
        assert_eq!(ups(&h), vec![(2, 3), (3, 9)], "只记真升本");
        assert_eq!(my_tier(&h), Some(3));
    }

    /// 金币 / 血宝石取本地玩家的 PlayerTag（退役的 battlegrounds-76dd50cc4846 改写）。
    #[test]
    fn gold_and_blood_gems_follow_local_player_tags() {
        let db = fake_db();
        let mut h = Harness::new("GT_BATTLEGROUNDS");
        for (pid, tag_name, value) in [
            (1, "RESOURCES", 7),
            (SEAT, "RESOURCES", 10),
            (1, "BACON_BLOODGEMBUFFATKVALUE", 2),
            (1, "BACON_BLOODGEMBUFFHEALTHVALUE", 3),
        ] {
            h.feed(
                &db,
                &PowerEvent::PlayerTag {
                    player_id: pid,
                    tag: tag_name.to_string(),
                    value,
                },
            );
        }
        let vm = h.ops.bg_vm(&h.cs.ctx(&db)).expect("VM");
        assert_eq!(vm.gold, Some(7));
        assert_eq!(vm.blood_gem_atk, Some(2));
        assert_eq!(vm.blood_gem_health, Some(3));
    }

    fn reveal(
        entity_id: i64,
        card_id: &str,
        controller: i64,
        zone: &str,
        changed: bool,
    ) -> PowerEvent {
        PowerEvent::Reveal {
            entity_id,
            card_id: card_id.to_string(),
            controller,
            zone: zone.to_string(),
            premium: 0,
            identity_changed: changed.then_some(true),
            creator_dbf_id: None,
            creator_card_id: None,
        }
    }

    fn trinket_zone(eid: i64, card: &str, controller: i64, from: &str, to: &str) -> PowerEvent {
        let mut ev = zone(eid, card, controller, from, to);
        if let PowerEvent::Zone { card_type, .. } = &mut ev {
            *card_type = Some("BATTLEGROUND_TRINKET".to_string());
        }
        ev
    }

    /// B3-08：真实饰品流程（Duo 回放 build 206605 的形态）：两个槽位 `BG30_Trinket_1st/2nd` 在 PLAY，
    /// 四件候选进 SETASIDE 后全部移出对局，槽位经 CHANGE_ENTITY 变成选中的那件（此时槽位恰在 SETASIDE），
    /// 随后回到 PLAY。「我的饰品」只有选中的那件；以前槽位 + 候选共 6 件。
    #[test]
    fn my_trinkets_follow_slot_change_entity_only() {
        let db = fake_db();
        let mut h = Harness::new("GT_BATTLEGROUNDS_DUO");
        h.feed(
            &db,
            &hero_zone(75, "TB_BaconShop_HERO_15", 1, "HAND", "PLAY"),
        );
        h.feed(
            &db,
            &trinket_zone(244, "BG30_Trinket_1st", 1, "CREATED", "PLAY"),
        );
        h.feed(
            &db,
            &trinket_zone(245, "BG30_Trinket_2nd", 1, "CREATED", "PLAY"),
        );
        h.feed(
            &db,
            &trinket_zone(244, "BG30_Trinket_1st", 1, "PLAY", "SETASIDE"),
        );
        for (eid, card) in [
            (4297, "BG30_MagicItem_803"),
            (4298, "BG30_MagicItem_998"),
            (4299, "BG30_MagicItem_426"),
            (4300, "BG30_MagicItem_416"),
        ] {
            h.feed(&db, &trinket_zone(eid, card, 1, "CREATED", "SETASIDE"));
        }
        for (eid, card) in [
            (4297, "BG30_MagicItem_803"),
            (4298, "BG30_MagicItem_998"),
            (4299, "BG30_MagicItem_426"),
            (4300, "BG30_MagicItem_416"),
        ] {
            h.feed(
                &db,
                &trinket_zone(eid, card, 1, "SETASIDE", "REMOVEDFROMGAME"),
            );
        }
        h.feed(&db, &reveal(244, "BG30_MagicItem_426", 1, "SETASIDE", true));
        let mine = |h: &Harness| -> Vec<String> {
            h.ops
                .bg_vm(&h.cs.ctx(&db))
                .and_then(|vm| vm.my_trinkets)
                .unwrap_or_default()
                .into_iter()
                .map(|t| t.card_id)
                .collect()
        };
        assert_eq!(
            mine(&h),
            vec!["BG30_MagicItem_426"],
            "槽位换成选中的饰品即算拥有"
        );
        h.feed(
            &db,
            &trinket_zone(244, "BG30_MagicItem_426", 1, "SETASIDE", "PLAY"),
        );
        assert_eq!(mine(&h), vec!["BG30_MagicItem_426"], "回到 PLAY 不重复");
        let vm = h.ops.bg_vm(&h.cs.ctx(&db)).expect("VM");
        let row: Vec<String> = vm
            .heroes
            .iter()
            .find(|x| x.is_mine == Some(true))
            .and_then(|x| x.trinkets.clone())
            .unwrap_or_default()
            .into_iter()
            .map(|t| t.card_id)
            .collect();
        assert_eq!(row, vec!["BG30_MagicItem_426"], "英雄行同一份");
    }

    /// B3-09：候选 92 从 `TB_BaconShop_HERO_23` 重掷成 `BG22_HERO_003`（CHANGE_ENTITY 改写同一实体），
    /// 候选表要跟着换；以前只看 zone 事件，仍显示旧英雄与旧的云端场均。
    #[test]
    fn hero_pick_reroll_updates_candidate() {
        let db = fake_db();
        let mut h = Harness::new("GT_BATTLEGROUNDS");
        h.feed(
            &db,
            &hero_zone(91, "TB_BaconShop_HERO_67", 1, "CREATED", "HAND"),
        );
        h.feed(
            &db,
            &hero_zone(92, "TB_BaconShop_HERO_23", 1, "CREATED", "HAND"),
        );
        h.feed(&db, &reveal(92, "BG22_HERO_003", 1, "HAND", true));
        let mut picks: Vec<&str> = h
            .ops
            .session()
            .bg_hero_picks
            .values()
            .map(String::as_str)
            .collect();
        picks.sort_unstable();
        assert_eq!(picks, vec!["BG22_HERO_003", "TB_BaconShop_HERO_67"]);
    }

    /// B3-06：单人局的随从池不列 Duo 专属随从（`BGDUO*`）；Duo 局照列。
    #[test]
    fn solo_pool_hides_duo_exclusive_minions() {
        let db = fake_db()
            .with_races("BG_M", 1, &["MURLOC"])
            .with_races("BGDUO_109", 1, &["MURLOC"])
            .with_races("BGDUO31_203", 1, &[]);
        let mut solo = Harness::new("GT_BATTLEGROUNDS");
        let ids = |vm: BgPoolVM| -> Vec<String> {
            vm.tiers
                .into_iter()
                .flat_map(|t| t.minions)
                .map(|m| m.card_id)
                .collect()
        };
        let vm = solo.ops.bg_pool_vm(&solo.cs.ctx(&db)).expect("池");
        assert_eq!(ids(vm), vec!["BG_M"]);
        let mut duo = Harness::new("GT_BATTLEGROUNDS_DUO");
        let vm = duo.ops.bg_pool_vm(&duo.cs.ctx(&db)).expect("池");
        assert_eq!(ids(vm).len(), 3, "Duo 局照列专属随从");
    }

    /// B3-16：下回合金币用真实标签（额外 − 透支）；不存在的旧标签名不再认。
    #[test]
    fn gold_next_uses_real_extra_and_overdrawn_tags() {
        let db = fake_db();
        let mut h = Harness::new("GT_BATTLEGROUNDS");
        let player_tag = |tag_name: &str, value: i64| PowerEvent::PlayerTag {
            player_id: 1,
            tag: tag_name.to_string(),
            value,
        };
        h.feed(&db, &player_tag("BACON_GOLD_NEXT_TURN", 9));
        h.feed(&db, &player_tag("BLOOD_GEM_ATK", 9));
        let vm = h.ops.bg_vm(&h.cs.ctx(&db)).expect("VM");
        assert_eq!(vm.gold_next, None, "客户端不存在的标签名");
        assert_eq!(vm.blood_gem_atk, None);
        h.feed(&db, &player_tag("BACON_PLAYER_EXTRA_GOLD_NEXT_TURN", 3));
        h.feed(&db, &player_tag("BACON_PLAYER_OVERDRAWN_GOLD_NEXT_TURN", 1));
        let vm = h.ops.bg_vm(&h.cs.ctx(&db)).expect("VM");
        assert_eq!(vm.gold_next, Some(2));
    }

    /// CR-19：Duo 里队友的 Player 实体也带 `NEXT_OPPONENT_PLAYER_ID`；只收本地玩家那条，
    /// 否则队友的交手对手会覆盖我的，对手随从全被拒收。
    #[test]
    fn next_opponent_only_from_local_player_entity() {
        let db = fake_db();
        let mut h = Harness::new("GT_BATTLEGROUNDS_DUO");
        h.feed(&db, &tag(2, 1, "", "NEXT_OPPONENT_PLAYER_ID", 3));
        h.feed(&db, &tag(5, 4, "", "NEXT_OPPONENT_PLAYER_ID", 7));
        assert_eq!(
            h.ops.session().bg_next_opp_pid,
            3,
            "队友实体（controller=4）的值不得覆盖"
        );
    }

    /* ── WP-4C：饰品 / 黑暗赠礼选择 ── */

    fn discover(choice_id: i64, player_id: i64, source: &str, cards: &[(i64, &str)]) -> PowerEvent {
        PowerEvent::Discover {
            choice_id,
            player_id: Some(player_id),
            source_card_id: Some(source.to_string()),
            source_entity_id: None,
            cards: cards
                .iter()
                .map(|(entity_id, card_id)| crate::events::DiscoverChoice {
                    entity_id: *entity_id,
                    card_id: (*card_id).to_string(),
                })
                .collect(),
        }
    }

    fn offer_vm(h: &Harness, db: &dyn CardsDb) -> Option<crate::types::BgOfferVM> {
        h.ops.bg_vm(&h.cs.ctx(db)).and_then(|vm| vm.offer)
    }

    /// WP-4C：饰品四选一——窗口打开出候选表、关窗下屏、槽位换身份时认出选中项。
    #[test]
    fn trinket_offer_opens_closes_and_resolves_by_slot_identity() {
        let db = fake_db()
            .with("BG30_MagicItem_1", "BATTLEGROUND_TRINKET", 2, None)
            .with("BG30_MagicItem_2", "BATTLEGROUND_TRINKET", 3, None);
        let mut h = Harness::new("GT_BATTLEGROUNDS");
        h.feed(
            &db,
            &discover(
                2,
                1,
                "BG30_Trinket_1st",
                &[(301, "BG30_MagicItem_1"), (302, "BG30_MagicItem_2")],
            ),
        );
        let offer = offer_vm(&h, &db).expect("窗口打开时出候选表");
        assert_eq!(offer.kind, crate::types::BgOfferKind::Trinket);
        assert_eq!(offer.candidates.len(), 2);
        assert_eq!(offer.candidates[1].name, "卡BG30_MagicItem_2");
        h.feed(&db, &PowerEvent::DiscoverEnd { choice_id: Some(2) });
        assert!(offer_vm(&h, &db).is_none(), "EntitiesChosen 之后下屏");
        assert!(
            h.ops.session().bg_offer_picks.is_empty(),
            "还不知道选了哪个"
        );
        // 槽位 244 经 CHANGE_ENTITY 变成候选之一
        h.feed(
            &db,
            &PowerEvent::Reveal {
                entity_id: 244,
                card_id: "BG30_MagicItem_2".into(),
                controller: 1,
                zone: "PLAY".into(),
                premium: 0,
                identity_changed: Some(true),
                creator_dbf_id: None,
                creator_card_id: None,
            },
        );
        let picks = &h.ops.session().bg_offer_picks;
        assert_eq!(picks.len(), 1);
        assert_eq!(picks[0].chosen, "BG30_MagicItem_2");
        assert_eq!(
            picks[0].offered,
            vec!["BG30_MagicItem_1".to_string(), "BG30_MagicItem_2".into()]
        );
        assert!(h.ops.session().bg_offer.is_none(), "结算后清掉待结算的选择");
    }

    /// WP-4C：黑暗赠礼——候选身上的礼品从附魔反查；选中的候选进我方手牌即结算。
    #[test]
    fn dark_gift_offer_reads_attached_gifts_and_resolves_on_hand_entry() {
        let db = fake_db()
            .with("BG25_040", "MINION", 3, Some(3))
            .with("BG27_024", "MINION", 4, Some(4))
            .with("BG36_MidGameEffect_000t13", "SPELL", 0, None);
        let mut h = Harness::new("GT_BATTLEGROUNDS");
        h.cs.ench_parent.insert(900, 10);
        h.cs.ench_cards
            .insert(900, "BG36_MidGameEffect_000t13e".to_string());
        h.cs.ench_parent.insert(901, 11);
        h.cs.ench_cards
            .insert(901, "BG36_MidGameEffect_000t2e".to_string());
        h.feed(
            &db,
            &discover(
                5,
                1,
                "BG36_Button_DarkGift",
                &[(10, "BG25_040"), (11, "BG27_024")],
            ),
        );
        let offer = offer_vm(&h, &db).expect("候选表");
        assert_eq!(offer.kind, crate::types::BgOfferKind::DarkGift);
        assert_eq!(
            offer.candidates[0].stat_id.as_deref(),
            Some("BG36_MidGameEffect_000t13")
        );
        assert_eq!(
            offer.candidates[0].gift_name.as_deref(),
            Some("卡BG36_MidGameEffect_000t13")
        );
        assert_eq!(
            offer.candidates[1].gift_name.as_deref(),
            Some("BG36_MidGameEffect_000t2"),
            "卡库查不到时礼品名回落 id"
        );
        h.feed(&db, &PowerEvent::DiscoverEnd { choice_id: Some(5) });
        // 选中的候选 11 进我方手牌
        h.feed(&db, &zone(11, "BG27_024", 1, "SETASIDE", "HAND"));
        let picks = &h.ops.session().bg_offer_picks;
        assert_eq!(picks.len(), 1);
        assert_eq!(picks[0].kind, crate::types::BgOfferKind::DarkGift);
        assert_eq!(picks[0].chosen, "BG36_MidGameEffect_000t2");
        assert_eq!(
            picks[0].offered,
            vec![
                "BG36_MidGameEffect_000t13".to_string(),
                "BG36_MidGameEffect_000t2".into()
            ]
        );
    }

    /// WP-4C：别人的选择不登记；普通发现不打断待结算的饰品选择；别的 choiceId 不关窗。
    #[test]
    fn foreign_or_plain_discovers_leave_the_pending_offer_alone() {
        let db = fake_db()
            .with("BG30_MagicItem_1", "BATTLEGROUND_TRINKET", 2, None)
            .with("BG_A", "MINION", 1, Some(1));
        let mut h = Harness::new("GT_BATTLEGROUNDS");
        h.feed(
            &db,
            &discover(3, 2, "BG30_Trinket_1st", &[(301, "BG30_MagicItem_1")]),
        );
        assert!(h.ops.session().bg_offer.is_none(), "别人的选择不登记");
        h.feed(
            &db,
            &discover(4, 1, "BG30_Trinket_1st", &[(302, "BG30_MagicItem_1")]),
        );
        h.feed(&db, &PowerEvent::DiscoverEnd { choice_id: Some(4) });
        h.feed(&db, &discover(5, 1, "BG24_715", &[(400, "BG_A")]));
        let pending = h
            .ops
            .session()
            .bg_offer
            .as_ref()
            .expect("待结算的饰品选择还在");
        assert_eq!(pending.choice_id, 4);
        assert!(!pending.open);
        h.feed(
            &db,
            &discover(6, 1, "BG30_Trinket_2nd", &[(303, "BG30_MagicItem_1")]),
        );
        h.feed(
            &db,
            &PowerEvent::DiscoverEnd {
                choice_id: Some(99),
            },
        );
        assert!(
            h.ops.session().bg_offer.as_ref().is_some_and(|o| o.open),
            "别的 choiceId 的结束不关这扇窗"
        );
        // 一局结束整份换新
        h.ops.reset_after_game();
        assert!(h.ops.session().bg_offer.is_none());
        assert!(h.ops.session().bg_offer_picks.is_empty());
    }
}
