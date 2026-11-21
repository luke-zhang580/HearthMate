//! 战棋会话操作（去模拟）。
//!
//! 生产事件统一由 `Tracker` 分派，经 `tracker::bg_impl` 调用本模块的领域操作。
//!
//! 调用方要保证的时序（与 `trackerCs` 一致）：
//!
//! 1. `ATTACHED` 标签：先跑 `applyHandAttach`（更新 `enchParent` / `enchCards`），再调本模块；
//! 2. `TAG_SCRIPT_DATA_NUM_1/2`：先写进 `scriptDataNum1/2`，再调本模块；
//! 3. `turn` 事件：先把 [`BgContext::turn`] 更新成 `ev.turn`；阶段只看这个值的奇偶
//!    （见 [`BgOps::on_bg_turn`]），与 tracker 的 `game.my_turn` 无关。
//!
//! # 真实日志形态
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
use crate::bg::pool::{bg_pool_base_of, bg_shop_slot, build_bg_pool_vm, BgPoolCache};
use crate::bg::session::{
    bg_hero_eliminated, bg_hero_hp, is_bg_anomaly_card, is_bg_ghost_hero, is_bg_hero_placeholder,
    is_bg_trinket_card, is_bg_trinket_slot, is_bob_hero_card, is_golden_card_id,
    looks_like_bg_hero, looks_like_dark_gift_id, BgBoardSnap, BgHeroEntry, BgHeroPower,
    BgHeroVitals, BgPlayMinion, BgPoolHold, BgQuestReward, BgSession, BgTrinketRef, BG_BOARDS_MAX,
    BG_GOLDEN_POOL_COPIES, BG_MINION_COMBAT_SOFT_CAP, MAX_BG_ENCHANT_IDS,
};
use crate::bg::tribes::normalize_bg_race;
use crate::cards_db::{CardData, CardsDb};
use crate::collate::{compare_card_name, compare_key};
use crate::events::PowerEvent;
use hm_contract::bg::{
    BgBoardCardVM, BgCardRefVM, BgDuoBoardVM, BgDuoBoardsVM, BgHeroVM, BgHpCurvePointVM, BgPoolVM,
    BgTierUpVM,
};
use hm_contract::game_type::is_battlegrounds_duo;
use hm_contract::types::{BgVM, CardLiteVM};

/// 战棋追踪需要的**构筑会话上下文**。
///
/// 每个字段的用处：
///
/// - [`my_player_id`](Self::my_player_id)：我方 / 对手归边，几乎每条分支都用；
/// - [`game_type`](Self::game_type)：`bgMode` 判定与 Duo 判定；
/// - [`turn`](Self::turn)：盘面快照回合、升级时机、血线、英雄选择窗；
/// - [`in_game`](Self::in_game)：保留的对局状态上下文，当前领域操作不读取；
/// - [`my_hand`](Self::my_hand)：「差一张三连」的手牌侧、战斗属性表保活；
/// - [`player_names`](Self::player_names)：`BgHeroVM.playerName`；
/// - [`ench_parent`](Self::ench_parent) / [`ench_cards`](Self::ench_cards)：随从附魔 cardId；
/// - [`script_data_num1`](Self::script_data_num1) / [`script_data_num2`](Self::script_data_num2)：附魔的两个 `TAG_SCRIPT_DATA_NUM`。
///
/// **不含** tracker 的「本回合当前玩家」快照字段：战棋按 `turn` 的正偶数判战斗，
/// 其余判非战斗；阶段切换不依赖 `currentPlayerId`。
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
            .finish_non_exhaustive()
    }
}

/// 附魔反向索引：宿主 entityId → 附魔 entityId（插入序 = 附着序）。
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
/// 持有 [`BgSession`] 与两份缓存（随从池 VM、附魔反向索引）；`tracker::bg_impl`
/// 为本类型实现 `tracker::bg_api::BgOps` 接缝。
#[derive(Debug, Default)]
pub struct BgOps {
    session: BgSession,
    ench_idx: EnchIndex,
    pool_cache: Option<BgPoolCache>,
    /// `bg_pool_seen` 修订号：只在占用变化时递增，替代每次广播排序拼签名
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
    #[cfg(test)]
    pub(crate) fn session_mut(&mut self) -> &mut BgSession {
        &mut self.session
    }

    /// 手工使随从池 VM 缓存失效。
    pub fn bump_pool_seen_rev(&mut self) {
        self.pool_seen_rev = self.pool_seen_rev.wrapping_add(1);
    }

    /// 一局结束后整份换新：会话、附魔索引、池缓存全部回到初始值。
    pub fn reset_after_game(&mut self) {
        self.session = BgSession::default();
        self.ench_idx = EnchIndex::default();
        self.pool_cache = None;
        self.bump_pool_seen_rev();
    }

    /// 回合事件：战棋的阶段按 GameEntity `TURN` 的奇偶判定——奇数是商店、偶数是战斗
    /// （HDT 同口径）。
    ///
    /// 不以当前玩家或攻击块判阶段：酒馆座位切换会影响当前玩家信息，
    /// 招募阶段也可能发生攻击。阶段变化统一由 `TURN` 的奇偶决定。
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

    /// 战斗阶段结束 → 商店：提交交手阵容、解冻三连提示、按场上 + 手牌重算随从池占用。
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

    /// 攻击块：只在战斗阶段里冻结阵容快照；招募阶段的攻击（Fishbait 等）不算开战。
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
            "RESOURCES_USED" => {
                self.session.bg_gold_used.insert(player_id, value);
            }
            "TEMP_RESOURCES" => {
                self.session.bg_gold_temp.insert(player_id, value);
            }
            // 客户端 GameTag 里没有 BACON_NUM_GOLD_NEXT_TURN / BACON_GOLD_NEXT_TURN（HearthDb 实查），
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
            // HDT BgCounters/DeitySizeCounter.cs @ 555499e；玩家实体给总身材。
            "BACON_OLD_GOD_ATTACK" => {
                self.session.bg_deity_atk.insert(player_id, value);
            }
            "BACON_OLD_GOD_HEALTH" => {
                self.session.bg_deity_health.insert(player_id, value);
            }
            _ => {}
        }
    }

    /// 揭示事件的战棋分支；噩梦礼品与金色实体表由 Tracker 的公共前段处理。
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
        let card = ctx.cards.get(card_id);
        let card_type = card.and_then(|c| c.card_type.as_deref());
        // 饰品槽位经 CHANGE_ENTITY 变成选中的饰品（此刻槽位可能恰在 SETASIDE）；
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
        // 英雄候选重掷是 CHANGE_ENTITY 改写同一实体（手牌区），候选表跟着换
        if zone == "HAND"
            && self.session.bg_hero_picks.contains_key(entity_id)
            && (card_type == Some("HERO") || looks_like_bg_hero(card_id))
        {
            self.session
                .bg_hero_picks
                .insert(*entity_id, card_id.clone());
        }
        if zone != "PLAY" {
            if zone == "HAND" && *controller == ctx.my_player_id {
                if let Some(card_type) = card_type {
                    self.session
                        .bg_hand_types
                        .insert(*entity_id, card_type.to_string());
                }
                self.refresh_bg_triples_near(ctx);
            }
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
        let name = card_name(card, card_id);
        let cost = card.map_or(0, |c| c.cost);
        for minions in [
            &mut self.session.bg_my_play_minions,
            &mut self.session.bg_shop,
        ] {
            if card_type.is_some_and(|t| t != "MINION") {
                minions.shift_remove(entity_id);
            } else if let Some(minion) = minions.get_mut(entity_id) {
                minion.card_id = card_id.clone();
                minion.name = name.clone();
                minion.cost = cost;
            }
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

    /* ═════════════════════ zone 分支 ═════════════════════ */

    /// 战棋 zone 主路径。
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
        // 黑暗赠礼的候选实体进了我方手牌 / 场上 = 选中了它
        if (to == "HAND" || to == "PLAY") && ctx.my_player_id > 0 && controller == ctx.my_player_id
        {
            self.resolve_dark_gift_pick(entity_id, ctx);
        }
        // D5：英雄技能/任务奖励按日志符号 CARDTYPE 登记（读不到就不猜）；离场即清理。
        // 归属按大厅 playerId——酒馆座位下的是本场出战者的，商店阶段的座位实体无主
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
        // 附魔离场（调用方已 detachEnchant）→ 反向索引同步摘除
        if explicit_type == Some("ENCHANTMENT") && to != "PLAY" && to != "HAND" {
            self.note_enchant_gone(entity_id, ctx);
        }
        // 实体进墓地 / 移出游戏时释放其战斗属性缓存。
        if to == "GRAVEYARD" || to == "REMOVEDFROMGAME" {
            self.session.bg_minion_combat.shift_remove(&entity_id);
        }
        if !is_hero {
            self.note_bg_pool_holding(ev, ctx);
        }
        self.note_bg_hero_pick(ev, is_hero, ctx);
        // 带大厅 PLAYER_ID 的英雄（酒馆座位 SETASIDE 里的排行榜实体）不必进 PLAY 也登记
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

    /// 战斗阶段新进 PLAY 的非我方随从 → 交手阵容。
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
        let card = ctx.cards.get(card_id);
        let card_type = card.and_then(|c| c.card_type.as_deref());
        // CARDTYPE 可用时只信日志；缺失时再用卡库，二者都缺才保守兼容合成测试 id
        let rejected = match explicit_type {
            Some(t) => t != "MINION",
            None => card_type.is_some_and(|t| t != "MINION"),
        };
        if rejected {
            return;
        }
        let name = card_name(card, card_id);
        let cost = card.map_or(0, |c| c.cost);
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

    /* ── 座位与身份 ── */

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

    /// 按大厅身份登记英雄：英雄实体上的 `PLAYER_ID` 优先；没有时只认本地玩家控制的英雄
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

    /// 我方场上随从表维护。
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
        let card = ctx.cards.get(card_id);
        let explicit_type = explicit_card_type(card_type.as_deref());
        let is_minion = match explicit_type {
            Some(t) => t == "MINION",
            None => card.and_then(|c| c.card_type.as_deref()) == Some("MINION"),
        };
        if !is_minion {
            return;
        }
        let name = card_name(card, card_id);
        let cost = card.map_or(0, |c| c.cost);
        // Duo 队友在我方座位出战时，上场的是队友的阵容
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

    /// 鲍勃商店随从。
    ///
    /// 商店 = **商店阶段**酒馆座位上新进 PLAY 的随从。以前按「英雄是 Bob 的控制者」判定，
    /// 占位英雄被当 Bob 时我方场上成了「商店」，首场战斗后座位英雄换成对手副本又不再跟踪。
    fn track_bg_shop(&mut self, ev: &PowerEvent, ctx: &BgContext<'_>) {
        let PowerEvent::Zone {
            entity_id,
            card_id,
            controller,
            from,
            to,
            card_type,
            premium,
            block_ctx,
            ..
        } = ev
        else {
            return;
        };
        let on_tavern_side = to == "PLAY" && self.is_enemy_seat(*controller, ctx);
        if from == "PLAY" && !on_tavern_side {
            self.session.bg_shop.shift_remove(entity_id);
            self.session.bg_shop_slots.shift_remove(entity_id);
        }
        if card_id.is_empty() || !on_tavern_side || self.session.bg_in_combat {
            return;
        }
        let card = ctx.cards.get_by_alias(card_id);
        let kind = explicit_card_type(card_type.as_deref())
            .or_else(|| card.and_then(|c| c.card_type.as_deref()));
        let is_minion = kind == Some("MINION");
        if is_minion || kind == Some("BATTLEGROUND_SPELL") {
            self.session.bg_shop_slots.insert(
                *entity_id,
                bg_shop_slot(
                    *entity_id,
                    block_ctx.bg_play_position.map_or(0, |pos| pos.get()),
                    card_id,
                    is_minion,
                    *premium == 1,
                    ctx.cards,
                ),
            );
        }
        if !is_minion {
            return;
        }
        self.session.bg_shop.insert(
            *entity_id,
            BgPlayMinion {
                card_id: card_id.clone(),
                name: card_name(card, card_id),
                cost: card.map_or(0, |c| c.cost),
            },
        );
    }

    /// 该 pid 是不是酒馆座位（Bob 的控制者）。
    ///
    /// 占位英雄不算 Bob；座位由 `BACON_DUMMY_PLAYER` / Bob 英雄的控制者确定。
    #[must_use]
    #[cfg(test)]
    fn is_bg_bob_controller(&self, pid: i64) -> bool {
        (pid > 0 && pid == self.session.bg_seat_pid)
            || self
                .session
                .hero_card_for_player(pid)
                .is_some_and(is_bob_hero_card)
    }

    /// 战棋对局环境：异常 + 饰品 + 已见种族。
    ///
    /// `log_card_type` 是 zone 事件自带的日志 CARDTYPE：饰品判定优先信它（饰品的附魔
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
        let card = ctx.cards.get(card_id);
        let card_type = card.and_then(|c| c.card_type.as_deref());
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
        // 饰品移出对局 / 进墓地即不再拥有（留在 SETASIDE 只是战斗期间暂时收起）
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
        for race in card.races.iter().flatten() {
            if !race.is_empty() && race != "ALL" {
                // 与 BACON_SUBSET_* 同一口径（MECHANICAL → MECH）
                self.session
                    .bg_seen_races
                    .insert(normalize_bg_race(race).to_string());
            }
        }
    }

    /// 噩梦礼品（Dark Gift）出现即记录。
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

    /* ═════════════════════ 饰品 / 黑暗赠礼选择 ═════════════════════ */

    /// `discover` 的战棋分支：饰品 / 黑暗赠礼选择时刻登记候选。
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
            |id| ctx.cards.get(id).and_then(|c| c.card_type.clone()),
            |eid| dark_gift_attached(eid, ctx.ench_parent, ctx.ench_cards),
        );
        if let Some(offer) = offer {
            self.session.bg_offer = Some(offer);
        }
    }

    /// `discoverEnd` 的战棋分支：选择窗口关闭，候选表下屏；待结算的选择保留到认出选中项。
    pub fn note_bg_offer_end(&mut self, choice_id: Option<i64>) {
        if let Some(offer) = self.session.bg_offer.as_mut() {
            if choice_id.is_none_or(|id| id == offer.choice_id) {
                offer.open = false;
            }
        }
    }

    /// 黑暗赠礼结算：候选实体进了我方手牌 / 场上。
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

    /// 饰品登记：只认 **PLAY 区**的真饰品。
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
        // 槽位变成了进行中那次饰品选择的候选之一 = 选中了它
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

    /// 随从池占用记账（口径见 [`crate::bg::pool`]）。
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
        // 战斗阶段整段不记账。真实日志每场战斗都先复制我方随从（SETASIDE，
        // COPIED_FROM_ENTITY_ID = 原实体），原实体上场战斗、战后移出对局，副本在下个商店回合
        // 之前进 PLAY 成为真身；若战斗中只「拦释放、跳过新进 PLAY」，占用会挂在消失的
        // 实体上。商店阶段开始时按「场上 + 手牌」整份重算（rebuild_bg_pool_holding）。
        if self.session.bg_in_combat {
            return;
        }
        let mine = ctx.my_player_id > 0 && *controller == ctx.my_player_id;
        let held = self.session.bg_pool_held.get(entity_id).cloned();
        let to_held_zone = to == "PLAY" || to == "HAND";
        if let Some(held) = held {
            if !mine || !to_held_zone {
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
        let card_type_of = ctx.cards.get(card_id).and_then(|c| c.card_type.as_deref());
        // 手牌里混着酒馆法术 / 饰品：日志 CARDTYPE 优先，缺失时才用卡库，都不能确认就不计
        let is_minion = match explicit_type {
            Some(t) => t == "MINION",
            None if to == "HAND" => card_type_of == Some("MINION"),
            None => card_type_of.is_none() || card_type_of == Some("MINION"),
        };
        if !is_minion {
            return;
        }
        // 金卡 TB_BaconUps_* 按同名同等级池卡归一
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

    /// 商店阶段开始时按「我方 PLAY + HAND 随从」整份重算随从池占用。
    ///
    /// 战斗阶段不记账（见 [`Self::note_bg_pool_holding`]）；战斗中入手的牌（亡语给牌等）
    /// 会带进商店，这里一并计入。口径与逐条记账相同：场上取已确认的随从，手牌以日志
    /// CARDTYPE 优先、缺失时查卡库；金卡按池卡归一记 3 份。
    pub fn rebuild_bg_pool_holding(&mut self, ctx: &BgContext<'_>) {
        let mut held: IndexMap<i64, BgPoolHold> = IndexMap::new();
        let hand_minion = |eid: i64, card_id: &str| -> bool {
            match self.session.bg_hand_types.get(&eid).map(String::as_str) {
                Some(t) => t == "MINION",
                None => {
                    ctx.cards.get(card_id).and_then(|c| c.card_type.as_deref()) == Some("MINION")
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

    /// 英雄注册 / 占位迁移；返回落位的英雄实体 id。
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
        // 占位英雄按「无 cardId 的占位」登记，真英雄到达时走下面的占位迁移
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
        // 不另建一条看不见的孤儿条目（本地 Player 实体的占位与 PH 占位同属一人）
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
        // 同一大厅玩家已有有名英雄时，后到的同 pid 英雄是战斗副本 / Duo 预建副本，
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

    /// 把登记前（手牌期）到达的生命 / 护甲 / 伤害补到英雄条目上。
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

    /// 战棋标签。
    pub fn apply_bg_tag(&mut self, ev: &PowerEvent, ctx: &BgContext<'_>) {
        let PowerEvent::EntityTag {
            entity_id,
            controller,
            card_id,
            tag,
            value,
            card_type,
            zone,
            ..
        } = ev
        else {
            return;
        };
        match tag.as_str() {
            "ATTACHED" => {
                // 调用方的 applyHandAttach 已更新 enchParent；这里只同步反向索引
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
                    // 否则第一个候选会被当成「我的英雄」。区缺省（日志没给 ZONE）按旧口径放行。
                    // 排行榜实体（带 PLAYER_ID，在酒馆座位的 SETASIDE）不受区限制
                    if !lobby
                        && !self.session.heroes_bg.contains_key(entity_id)
                        && zone.as_deref().is_some_and(|z| z != "PLAY")
                    {
                        // 选定进 PLAY 时日志不重发生命，先记下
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
                // 英雄实体上的大厅身份（解析器只对非 Player 实体发这个事件）。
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
                // 只收本地玩家那条，否则队友的交手对手会覆盖我的
                if ctx.my_player_id <= 0 || *controller != ctx.my_player_id {
                    return;
                }
                self.session.bg_next_opp_pid = *value;
                self.refresh_bg_next_opp_flags();
            }
            _ => {}
        }
    }

    // 用 `#[expect]` 而不是 `#[allow]`（不再触发时会提醒撤掉）——战棋玩家态标签的归属判定需要 entity_id /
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
        // 名次 / 等级挂在本地 Player 实体、本地英雄与酒馆座位 SETASIDE 里的排行榜实体上；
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
            // Duo 每场战斗 TagTransfer 换座位时，本地 Player 实体的等级先清 0 再恢复原值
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

    /// `BACON_CURRENT_COMBAT_PLAYER_ID`：两个座位都有，值是此刻在该座位出战的大厅玩家。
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

    /// `ATTACHED` 标签到达后同步反向索引。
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

    /// 附魔离场后从索引摘除。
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

    /// 盘面卡组装。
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
            tech_level: ctx.cards.get(card_id).and_then(|c| c.tech_level),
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

    /// 战斗开始：冻结「差一张」快照并复制我方场上随从。
    ///
    /// 由 GameEntity `TURN` 进入偶数回合触发（[`Self::on_bg_turn`]）。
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

    /// 交手对手阵容收束：把缓冲提交到交手英雄 / 全局槽。
    ///
    /// 首攻时提交一次（此后冻结），回到商店时若还没提交过再提交。Duo 的出战者分桶另由
    /// `commit_bg_duo_boards` 在战斗结束时提交。
    pub fn commit_bg_board_snap(&mut self, ctx: &BgContext<'_>) {
        if !self.session.bg_board_collecting && self.session.bg_board_buf.is_empty() {
            return;
        }
        self.session.bg_board_collecting = false;
        let snap = self.bg_board_buf_cards();
        self.session.bg_board_buf.clear();
        self.apply_bg_board_snap(snap, ctx);
    }

    /// 战斗中实时刷新对手阵容。
    pub fn attach_bg_board_live(&mut self, ctx: &BgContext<'_>) {
        let snap = self.bg_board_buf_cards();
        self.apply_bg_board_snap(snap, ctx);
    }

    /// 归属成功：更新 `lastBoard` + `boards` 历史。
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
        // 回合取 `bg_board_snap_turn`，为 0 时退回当前回合（`commit_turn`）
        // ——开战发生在 turn 0 时快照回合是 0、被当成「没有」，收战时落的是**当前**回合，
        // 于是同一场战斗会在历史里留下开战与收战两条。这个「怪」行为有金标锁着，保持不变。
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

    /// 我方场上随从快照。
    ///
    /// Duo 队友在我方座位出战时，座位上是队友的阵容，不覆盖我方快照。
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

    /// Duo：战斗结束时把各出战者的阵容落盘。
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

    /// TEAM_ID 补齐后重建四盘。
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

    /// 战斗属性表超过软上限时清掉不在任何活动集合里的条目。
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

    /// 刷新「差一张三连」快照。
    pub fn refresh_bg_triples_near(&mut self, ctx: &BgContext<'_>) {
        if self.session.bg_board_collecting || self.session.bg_triples_frozen {
            return;
        }
        self.session.bg_triples_near = self.compute_bg_triples_near(ctx);
    }

    /// 场+手「差一张三连」：非金色 MINION、同 cardId 恰好 2 只。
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
        let card = ctx.cards.get(card_id);
        let card_type = card.and_then(|c| c.card_type.as_deref());
        // 已确认 MINION（日志或卡库）优先于 id 启发，避免 BG22_HERO_305t 一类随从被误杀
        if card_type != Some("MINION") && !known_minion && looks_like_bg_hero(card_id) {
            return;
        }
        // 场上 Map 只收 parser 已确认的 MINION；手牌没有 cardType 缓存，必须由卡库确认，
        // 卡库未就绪时宁可不提示，也不能把重复酒馆法术误报成三连
        if !known_minion && card_type != Some("MINION") {
            return;
        }
        let name = card_name(card, card_id);
        let entry = counts.entry(card_id.to_string()).or_insert((0, name));
        entry.0 += 1;
    }

    /// 英雄选择阶段的候选识别。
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

    /// 血线采样。
    pub fn note_bg_hp_curve(&mut self, ctx: &BgContext<'_>) {
        // 按 playerId 走权威映射，别命中匿名真英雄阶段残留的 Player 占位（health=0）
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

    /* ═════════════════════ VM ═════════════════════ */

    /// 战棋面板 VM；非战棋局 `None`。
    ///
    /// 本版本不移植战斗模拟，`BgVM` 没有 `sim*` 字段。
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
            // Duo 的名次是队伍名次（1–4）、前二为胜；渲染层按它换着色口径
            is_duo: is_battlegrounds_duo(ctx.game_type).then_some(true),
            ..BgVM::default()
        };
        out.gold = self
            .session
            .bg_gold
            .get(&ctx.my_player_id)
            .map(|resources| {
                resources
                    .saturating_add(
                        self.session
                            .bg_gold_temp
                            .get(&ctx.my_player_id)
                            .copied()
                            .unwrap_or(0),
                    )
                    .saturating_sub(
                        self.session
                            .bg_gold_used
                            .get(&ctx.my_player_id)
                            .copied()
                            .unwrap_or(0),
                    )
                    .max(0)
            });
        // 下回合金币的净调整 = 额外 − 透支（两个都没有就不显示）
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
        out.deity_atk = self.session.bg_deity_atk.get(&ctx.my_player_id).copied();
        out.deity_health = self.session.bg_deity_health.get(&ctx.my_player_id).copied();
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
        if ctx.in_game && ctx.turn > 0 && !self.session.bg_in_combat {
            let mut slots: Vec<_> = self.session.bg_shop_slots.values().collect();
            slots.sort_by_key(|slot| slot.position);
            // A purchase and the positions of its neighbours can arrive on separate lines.
            // Wait for a complete ordering before putting pins back on the board.
            if !slots.is_empty()
                && slots
                    .iter()
                    .map(|slot| slot.position)
                    .eq(1..=slots.len() as i64)
            {
                let tier = out
                    .heroes
                    .iter()
                    .find(|hero| hero.is_mine == Some(true))
                    .and_then(|hero| hero.tech_level);
                let advice =
                    crate::bg::shop_advice::ShopAdvice::new(&self.session, ctx.my_player_id, tier);
                out.shop_slots = Some(
                    slots
                        .into_iter()
                        .cloned()
                        .map(|mut slot| {
                            advice.apply(&mut slot, ctx.cards);
                            slot
                        })
                        .collect(),
                );
            }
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
        // 饰品 / 黑暗赠礼选择窗口打开时出候选表（统计由 hm-app 叠上）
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
        // 视图模型不改写会话状态。战斗中 / 冻结期读冻结快照，否则纯计算当前值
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
        // Duo 队友（按 BACON_DUO_* 标签判定；单人局为 0）
        let my_mate = self.session.bg_teammate_of(ctx.my_player_id);
        for hero in self.session.heroes_bg.values() {
            if hero.hero_card_id.is_empty() {
                continue;
            }
            // 过滤不是大厅玩家的英雄：Bob（含皮肤）、占位英雄、克尔苏加德
            if is_bob_hero_card(&hero.hero_card_id)
                || is_bg_hero_placeholder(&hero.hero_card_id)
                || is_bg_ghost_hero(&hero.hero_card_id)
            {
                continue;
            }
            // 展示用剩余生命（不含护甲，护甲单独一栏）；与「有效生命」不是同一个量
            let hp = hero.health.saturating_sub(hero.damage).max(0);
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
                // 队伍口径进实时 VM，渲染层据此标出队友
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
        // 宿主查找以前是 heroes × heroesBg 的 O(n²) 扫描，改为一次建表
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

    /// 随从池 VM；非战棋局 `None`。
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
            ctx.my_player_id,
            &mut self.pool_cache,
        );
        Some(vm)
    }

    /// 上一次 [`Self::bg_pool_vm`] 给出的那份池 VM 的身份（见 [`BgPoolCache::id`]）；
    /// 非战棋局 / 尚未组装 / 一局结束后为 `None`。
    #[must_use]
    pub fn pool_vm_identity(&self) -> Option<u64> {
        self.pool_cache.as_ref().map(BgPoolCache::id)
    }
}

/* ═════════════════════ 自由函数 ═════════════════════ */

/// `pid` 是否与我同队，按显式会话。
///
/// 与 [`BgSession::bg_teammate_of`] 同一个口径：`BACON_DUO_TEAMMATE_PLAYER_ID` /
/// `NEXT_OPPONENT_TEAMMATE_PLAYER_ID` → `BACON_DUO_TEAM_ID` 同队 → 合成夹具才有意义的 `TEAM_ID`。
/// 此前这里只比 `TEAM_ID`（真实日志恒等于 PlayerID），`resolve_opp_pid` 会把队友当成对手。
#[must_use]
pub fn is_bg_teammate_of(session: &BgSession, pid: i64, ctx: &BgContext<'_>) -> bool {
    if pid <= 0 || pid == ctx.my_player_id {
        return false;
    }
    session.bg_teammate_of(ctx.my_player_id) == pid
}

/// 日志 `CARDTYPE`：空串与 `INVALID` 都当缺省。
fn explicit_card_type(card_type: Option<&str>) -> Option<&str> {
    card_type.filter(|t| !t.is_empty() && *t != "INVALID")
}

fn card_name(card: Option<&CardData>, card_id: &str) -> String {
    card.map(|c| c.name.as_str())
        .filter(|n| !n.is_empty())
        .unwrap_or(card_id)
        .to_string()
}

/// 卡库里的卡名，查不到（或名字为空）时退回 cardId。
fn name_of(ctx: &BgContext<'_>, card_id: &str) -> String {
    card_name(ctx.cards.get(card_id), card_id)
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

/// 对手饰品：每场战斗亮出的都是新副本实体，按 cardId 去重。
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
#[path = "ops_tests.rs"]
mod tests;
