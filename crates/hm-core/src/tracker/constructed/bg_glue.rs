//! 战棋衔接：构筑追踪器里给战棋走的两条分支。

use super::*;

impl Tracker {
    /// 战棋会话字段是否仍需维护。
    pub(super) fn bg_env_open(&self) -> bool {
        self.bg.bg_mode || self.cs.meta.game_type.is_none()
    }

    /// `onControlChange` 的 `zone === 'PLAY'` 分支里的战棋部分。
    ///
    /// 构筑侧也更新战棋队伍缓存与我方随从登记（与战棋操作共用会话，
    /// 见 [`super::bg_api`] 模块文档），Rust 侧照搬。
    pub(super) fn bg_control_change_play(
        &mut self,
        entity_id: i64,
        card_id: &str,
        from_me: bool,
        to_me: bool,
        to_controller: i64,
    ) {
        let is_duo =
            hm_contract::game_type::is_battlegrounds_duo(self.cs.meta.game_type.as_deref());
        let mine_before_move = self.bg.bg_my_play_minions.get(&entity_id).cloned();
        if self.bg.bg_board_collecting && is_duo {
            let mut moved = None;
            for board in self.bg.bg_duo_board_buf.values_mut() {
                if let Some(card) = board.get(&entity_id) {
                    moved = Some(card.clone());
                }
                board.shift_remove(&entity_id);
            }
            if moved.is_none() && from_me {
                if let Some(mine) = self.bg.bg_my_play_minions.get(&entity_id).cloned() {
                    moved = Some(self.with_bg_ctx(|ops, ctx| {
                        ops.make_bg_board_card(ctx, entity_id, &mine.card_id, &mine.name, mine.cost)
                    }));
                }
            }
            if let (Some(moved), true) = (moved, to_controller > 0) {
                self.bg
                    .bg_duo_board_buf
                    .entry(to_controller)
                    .or_default()
                    .insert(entity_id, moved);
                self.bg.bg_duo_observed_pids.insert(to_controller);
            }
        }
        if to_me {
            let card = self.cards.get(card_id);
            let is_minion = self.cs.minions_in_play.contains_key(&entity_id)
                || card.and_then(|c| c.card_type.as_deref()) == Some("MINION");
            if is_minion {
                let (name, cost) =
                    card.map_or_else(|| (card_id.to_string(), 0), |c| (c.name.clone(), c.cost));
                self.bg.bg_my_play_minions.insert(
                    entity_id,
                    super::super::session::BgPlayMinion {
                        card_id: card_id.to_string(),
                        name,
                        cost,
                    },
                );
            }
            self.bg.bg_board_buf.shift_remove(&entity_id);
            if self.bg.bg_board_collecting && !self.bg.bg_board_frozen {
                self.with_bg_ctx(|ops, ctx| ops.attach_bg_board_live(ctx));
            }
        } else if from_me {
            self.bg.bg_my_play_minions.shift_remove(&entity_id);
            let live = !is_duo
                && self.bg.bg_board_collecting
                && !self.bg.bg_board_frozen
                && to_controller > 0;
            if let (true, Some(m)) = (live, mine_before_move) {
                if self.bg.bg_board_owner_pid == 0 {
                    self.bg.bg_board_owner_pid = to_controller;
                }
                let card = self.with_bg_ctx(|ops, ctx| {
                    ops.make_bg_board_card(ctx, entity_id, &m.card_id, &m.name, m.cost)
                });
                self.bg.bg_board_buf.insert(entity_id, card);
                self.with_bg_ctx(|ops, ctx| ops.attach_bg_board_live(ctx));
            }
        }
        if self.bg.bg_board_collecting && !self.bg.bg_board_frozen {
            self.with_bg_ctx(|ops, ctx| ops.snapshot_my_combat_board(ctx));
        }
        self.with_bg_ctx(|ops, ctx| ops.refresh_bg_triples_near(ctx));
    }
}
