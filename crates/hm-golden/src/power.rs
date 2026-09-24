//! 驱动 [`BgOps`] 所需的**最小构筑上下文**（`gameSession.ConstructedSession` 的一小块）。
//!
//! 金标 `vm.json` 是 TS `Tracker` 喂完整条 Power.log 之后取的，`BgOps` 在那里读的是
//! `this.cs.*`。Rust 侧战棋包不含构筑状态机（那在 `hm_core::tracker`），所以对拍要有一份
//! **自己从事件流推出来**的上下文。
//!
//! # 取舍（与 `archive/electron-ts:src/main/tracker.ts` / `trackerCs.ts` 的对照）
//!
//! | 字段 | 来源 | 与 TS 的差异 |
//! | --- | --- | --- |
//! | `myPlayerId` | `localPlayer` 事件 + 弱启发（`tryGuessLocalPlayer`） | 无 |
//! | `gameType` | `gameMeta` 事件 | 无 |
//! | `turn` | `turn` 事件（含 pending 重放） | 无 |
//! | `inGame` | `gameStart` → true，`gameOver` → false | 无 |
//! | `playerNames` | `playerName` 事件 | 无 |
//! | `myHand` | zone / reveal / controlChange 的手牌进出 | 只搬「登记 / 注销」，不搬构筑侧的来源标注、洗牌计数、奥秘等 |
//! | `enchParent` / `enchCards` | `ATTACHED` 标签 + 附魔进墓地 | 同 `hs/handPools.applyHandAttach` / `detachEnchant` 的主路径 |
//! | `scriptDataNum1` / `2` | `TAG_SCRIPT_DATA_NUM_1/2` 标签 | 无 |
//!
//! **不从 `vm.json.game` 读**：那会让对拍变成「拿答案凑输入」。全部字段都由事件流推出，
//! 因此对拍同时验证了「这些字段能不能只靠 Power 事件复原」。
//!
//! 事件顺序严格照 `trackerCs`：zone 先更新 `myHand` / 附魔表再交给战棋；`entityTag` 先写
//! `scriptDataNum*` / `ATTACHED` 再交给战棋。顺序写反会让「差一张三连」与附魔快照错一拍。
//!
//! # 未复刻
//!
//! `MAX_PENDING`（4000）的环形缓冲丢弃：金标 case 最长 1 万余行但 `localPlayer` 都在
//! 开头几行到达，缓冲从未接近上限。真要越界只会让对拍红，不会静默出错。

use hm_core::bg::{BgContext, BgOps};
use hm_core::cards_db::CardsDb;
use hm_core::events::PowerEvent;
use indexmap::IndexMap;

/// 每积累这么多条缓冲事件就试一次弱启发（TS `LOCAL_GUESS_EVERY`）。
const LOCAL_GUESS_EVERY: usize = 64;
/// 弱启发要求的最少「带身份的入手事件」条数（TS `LOCAL_GUESS_MIN_HAND`）。
const LOCAL_GUESS_MIN_HAND: usize = 2;

/// 最小构筑上下文 + 事件分派。
#[derive(Debug, Default)]
pub struct ConstructedStub {
    pub my_player_id: i64,
    pub game_type: Option<String>,
    pub turn: i64,
    pub in_game: bool,
    pub my_hand: IndexMap<i64, String>,
    pub player_names: IndexMap<i64, String>,
    pub ench_parent: IndexMap<i64, i64>,
    pub ench_cards: IndexMap<i64, String>,
    pub script_data_num1: IndexMap<i64, i64>,
    pub script_data_num2: IndexMap<i64, i64>,
    /// 等 `localPlayer` 的环形缓冲（TS `cs.pending` / `cs.pendingHead`）
    pending: Vec<PowerEvent>,
    local_heuristic: bool,
}

impl ConstructedStub {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 当前上下文快照。
    #[must_use]
    pub fn ctx<'a>(&'a self, cards: &'a dyn CardsDb) -> BgContext<'a> {
        BgContext {
            cards,
            my_player_id: self.my_player_id,
            game_type: self.game_type.as_deref(),
            turn: self.turn,
            in_game: self.in_game,
            my_hand: &self.my_hand,
            player_names: &self.player_names,
            ench_parent: &self.ench_parent,
            ench_cards: &self.ench_cards,
            script_data_num1: &self.script_data_num1,
            script_data_num2: &self.script_data_num2,
            catchup: false,
        }
    }

    /// 喂一条事件：先更新构筑上下文，再交给战棋（顺序同 `trackerCs`）。
    pub fn feed(&mut self, bg: &mut BgOps, cards: &dyn CardsDb, ev: &PowerEvent) {
        match ev {
            PowerEvent::GameStart { reconnect, .. } => {
                let reconnecting = reconnect.unwrap_or(false) && self.in_game;
                bg.handle_game_event(ev, &self.ctx(cards));
                if !reconnecting {
                    self.reset();
                    self.in_game = true;
                }
            }
            PowerEvent::GameMeta { game_type, .. } => {
                self.game_type = game_type.clone();
                bg.handle_game_event(ev, &self.ctx(cards));
            }
            PowerEvent::PlayerName { player_id, name } => {
                if !name.is_empty() {
                    self.player_names.insert(*player_id, name.clone());
                }
            }
            PowerEvent::PlayerTeam { .. } => bg.handle_game_event(ev, &self.ctx(cards)),
            PowerEvent::LocalPlayer { player_id, .. } => {
                self.on_local_player(bg, cards, *player_id)
            }
            PowerEvent::Turn { turn, .. } => {
                if self.my_player_id == 0 && !self.try_guess_local_player(bg, cards) {
                    self.enqueue(bg, cards, ev.clone());
                    return;
                }
                // tracker.ts：`cs.game.turn = ev.turn` 在调用战棋之前
                self.turn = *turn;
                bg.handle_game_event(ev, &self.ctx(cards));
            }
            PowerEvent::Mulligan { .. } => {}
            PowerEvent::GameOver { .. } => {
                // IR2-I2-05：生产 `Tracker::on_game_over`（tracker/mod.rs）在结算时直接调
                // `note_bg_hp_curve` 补采终局一点——最后一场战斗之后没有下一个 `TURN`，出局
                // 那场的伤害只能在这里补上，否则曲线停在上一轮开战前、与同一份 VM 里 0 血的
                // 英雄表自相矛盾。`BgOps::handle_game_event` 的分派表管的是「trackerCs /
                // tracker 里所有会写 bg.* 的分支」，GameOver 不在表里（它是 Tracker 直接调用
                // 的特例，见 tracker/mod.rs 的注释），这个对拍副本入口之前没有照抄这一拍，
                // 导致 bg_vm / cards_db_parity 走的重放停在旧末点，与 tracker_vm（走真
                // Tracker）不一致。
                if bg.bg_mode() {
                    bg.note_bg_hp_curve(&self.ctx(cards));
                }
                self.in_game = false;
            }
            // 以下都要先有 myPlayerId 才能归边（tracker.onPower 的 default 分支）
            _ => {
                if self.my_player_id == 0 {
                    self.enqueue(bg, cards, ev.clone());
                    return;
                }
                self.handle_game_event(bg, cards, ev);
            }
        }
    }

    fn handle_game_event(&mut self, bg: &mut BgOps, cards: &dyn CardsDb, ev: &PowerEvent) {
        match ev {
            PowerEvent::Zone { .. } => self.on_zone(ev),
            PowerEvent::Reveal { .. } => self.on_reveal(ev),
            PowerEvent::ControlChange { .. } => self.on_control_change(ev),
            PowerEvent::EntityTag { .. } => self.on_entity_tag(ev),
            _ => {}
        }
        bg.handle_game_event(ev, &self.ctx(cards));
    }

    /// `Tracker.resetAfterGame`：`cs = emptyConstructedSession()`，缓冲一并清空。
    fn reset(&mut self) {
        *self = Self::default();
    }

    fn enqueue(&mut self, bg: &mut BgOps, cards: &dyn CardsDb, ev: PowerEvent) {
        self.pending.push(ev);
        if self.pending.len().is_multiple_of(LOCAL_GUESS_EVERY) {
            self.try_guess_local_player(bg, cards);
        }
    }

    /// 只有客户端自己的手牌在日志里带身份：缓冲里 `to:'HAND'` / `zone:'HAND'` 且 cardId
    /// 非空的事件若只集中在一个 controller，该 controller 就是本地玩家（TS `tryGuessLocalPlayer`）。
    fn try_guess_local_player(&mut self, bg: &mut BgOps, cards: &dyn CardsDb) -> bool {
        if self.my_player_id != 0 {
            return false;
        }
        let mut tally: IndexMap<i64, usize> = IndexMap::new();
        for ev in &self.pending {
            let controller = match ev {
                PowerEvent::Zone {
                    to,
                    card_id,
                    controller,
                    ..
                } if to == "HAND" && !card_id.is_empty() => *controller,
                PowerEvent::Reveal {
                    zone,
                    card_id,
                    controller,
                    ..
                } if zone == "HAND" && !card_id.is_empty() => *controller,
                _ => 0,
            };
            if controller > 0 {
                *tally.entry(controller).or_default() += 1;
            }
        }
        if tally.len() != 1 {
            return false;
        }
        let (pid, count) = tally
            .into_iter()
            .next()
            .expect("上一行已断言恰好一个 controller");
        if count < LOCAL_GUESS_MIN_HAND {
            return false;
        }
        self.local_heuristic = true;
        self.on_local_player(bg, cards, pid);
        true
    }

    fn on_local_player(&mut self, bg: &mut BgOps, cards: &dyn CardsDb, player_id: i64) {
        if self.my_player_id != 0 && self.local_heuristic {
            // 解析器随后给出的权威结论：与弱启发一致只补名字；不一致无法重建
            return;
        }
        self.my_player_id = player_id;
        // turn 也可能早于 localPlayer；必须重新走完整分派
        for ev in std::mem::take(&mut self.pending) {
            self.feed(bg, cards, &ev);
        }
    }

    /* ── 构筑侧最小维护 ── */

    fn on_zone(&mut self, ev: &PowerEvent) {
        let PowerEvent::Zone {
            entity_id,
            card_id,
            controller,
            from,
            to,
            from_controller,
            card_type,
            ..
        } = ev
        else {
            return;
        };
        let mine = *controller == self.my_player_id;
        let from_mine = from_controller.unwrap_or(*controller) == self.my_player_id;
        // ZONE_PIPELINE 第 2 步：离手清理（双方）
        if from == "HAND" && to != "HAND" && from_mine {
            self.my_hand.shift_remove(entity_id);
        }
        // 附魔进墓地 → detachEnchant（在战棋 trackBgZone 之前）
        if card_type.as_deref() == Some("ENCHANTMENT") && to == "GRAVEYARD" {
            self.ench_parent.shift_remove(entity_id);
            self.ench_cards.shift_remove(entity_id);
        }
        // 第 3 步：我方手牌实体登记（cardId 可空，等 SHOW 后补）
        if mine && to == "HAND" {
            self.my_hand.insert(*entity_id, card_id.clone());
        }
    }

    fn on_reveal(&mut self, ev: &PowerEvent) {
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
        // SHOW_ENTITY 后补 cardId（日志先移入手、后揭示）
        if *controller == self.my_player_id
            && zone == "HAND"
            && !card_id.is_empty()
            && self.my_hand.contains_key(entity_id)
        {
            self.my_hand.insert(*entity_id, card_id.clone());
        }
    }

    fn on_control_change(&mut self, ev: &PowerEvent) {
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
        if zone != "HAND" {
            return;
        }
        if *to_controller == self.my_player_id {
            self.my_hand.insert(*entity_id, card_id.clone());
        } else if *from_controller == self.my_player_id {
            self.my_hand.shift_remove(entity_id);
        }
    }

    fn on_entity_tag(&mut self, ev: &PowerEvent) {
        let PowerEvent::EntityTag {
            entity_id,
            card_id,
            tag,
            value,
            ..
        } = ev
        else {
            return;
        };
        match tag.as_str() {
            "TAG_SCRIPT_DATA_NUM_1" => set_or_clear(&mut self.script_data_num1, *entity_id, *value),
            "TAG_SCRIPT_DATA_NUM_2" => set_or_clear(&mut self.script_data_num2, *entity_id, *value),
            "ATTACHED" => {
                // hs/handPools.applyHandAttach 的主路径（`buffs` 是对手手牌展示用，战棋不读）
                if *value <= 0 {
                    self.ench_parent.shift_remove(entity_id);
                    self.ench_cards.shift_remove(entity_id);
                    return;
                }
                self.ench_parent.insert(*entity_id, *value);
                if card_id.is_empty() {
                    self.ench_cards.shift_remove(entity_id);
                } else {
                    self.ench_cards.insert(*entity_id, card_id.clone());
                }
            }
            _ => {}
        }
    }
}

fn set_or_clear(map: &mut IndexMap<i64, i64>, key: i64, value: i64) {
    if value > 0 {
        map.insert(key, value);
    } else {
        map.shift_remove(&key);
    }
}
