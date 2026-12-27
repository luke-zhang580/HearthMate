//! 越时因果（`TIME_061`，战吼：倒转你的牌库排序）：打出方牌库的位置情报整体反转。
//!
//! Firestone `cards/timeless-causality.ts` 的 `specialCaseParser` 把施放方牌库里所有「距顶第 n」/
//! 「距底第 m」标记互换。我们的牌库位置情报有三处，一起翻：
//!
//! - `deck_positions`（实体 → (控制者, 日志绝对序号)，1 = 牌库顶）：按当前牌库张数镜像
//!   `n ↦ count + 1 − n`；
//! - `history.deck_known.mine` / `history.deck_known.opp` 各条目的 `position`：`Named(Top) ↔ Named(Bottom)`，
//!   `Index(n)` 同上镜像；
//! - 已知牌表的条目顺序：同一端的多张牌沿日志顺序展示（`DeckEdge` 把置顶的挪到表头、置底的挪到
//!   表尾，表序即「牌库顶 → 底」），整表反转后仍是顶 → 底。
//!
//! 张数未知、序号超出张数时位置拿不准，清掉该位置（身份保留），不乱标。谁打出反转谁的牌库。
//!
//! **反转几次**：牌库顺序反转的是战吼的每一次结算，不是「打出」这个动作；翻两次等于复原。
//! 解析器只给白名单卡发 POWER 块结束事件（`log/power.rs` 的 `POWER_BLOCK_END_CARD_IDS`，越时因果不在
//! 内，加白名单属解析器），区移动的块上下文也只带打出那一刻 PLAY 块的信息，倒转牌库本身不产生任何
//! 区移动——现有事件数不出战吼结算了几次。所以只在「能确定恰好结算一次」时翻：
//!
//! - 施放方场上有布莱恩·铜须（`LOE_077` / `CORE_LOE_077`「你的战吼会触发两次」）→ 可能翻倍，
//!   不猜「两次 = 复原」（沉默、变形、场面账滞后都看不见），清掉施放方的顶 / 底标记；
//! - 施放方本局打出过深岩矿工布莱恩（`DEEP_020`「如果你的套牌里没有相同的牌，则在本局对战的剩余时间内，
//!   你的战吼会触发两次」）→ 条件成没成立从事件里看不出来，打出过就当可能已生效，同样清掉；
//! - 施放方打出沙德沃克（`GIL_820`「重复在本局对战中你所使用过的所有其他卡牌的战吼效果」）且本局打出过
//!   越时因果 → 重放把牌库再翻一次（叠上布莱恩还可能更多），次数拿不准，清掉；
//! - 其余情况翻一次。
//!
//! 边界：只认这三张牌的卡号，别的「战吼翻倍 / 重放」效果不认（按一次翻）；被反制的战吼不结算，不翻也不清；
//! 布莱恩是否被沉默不读，场上有就按拿不准处理。
//! 状态全在 `ConstructedSession` 里：回溯随动作检查点整体回滚，重连快照无需新字段。

use crate::card_id::strip_set_prefix;
use hm_contract::types::{DeckPosition, DeckPositionNamed};

use super::constructed::{is_play_move, ZoneEv};
use super::Tracker;

/// 越时因果。
const TIMELESS_CAUSALITY: &str = "TIME_061";
/// 布莱恩·铜须（`LOE_077` / `CORE_LOE_077`，光环「你的战吼会触发两次」）。
const BRANN: &str = "LOE_077";
/// 深岩矿工布莱恩（战吼：套牌无重复则本局余下时间战吼触发两次）。
const DEEP_ROCK_BRANN: &str = "DEEP_020";
/// 沙德沃克（战吼：重复本局你使用过的所有其他卡牌的战吼）。
const SHUDDERWOCK: &str = "GIL_820";

impl Tracker {
    /// 区移动是「从手牌打出越时因果 / 沙德沃克」且战吼会结算时，反转或作废打出方的牌库位置情报（见模块文档）。
    ///
    /// 解析器把打出的 HAND→PLAY 区移动压到 PLAY 块 `BLOCK_END` 才发出（`defer_play_zone`），
    /// 到这里时战吼的 POWER 块与奥秘 TRIGGER 都已消费完：被「反对！」反制的随从战吼不结算，
    /// 不反转；回溯窗口里重放同一张而没有检查点可回滚（旧输入，`rewind_replayed` 同口径）不再
    /// 反转。须在 `note_my_play` / `note_opp_play` 登记 `turn_played` 之前调用。
    pub(super) fn note_deck_reverse_play(&mut self, ev: &ZoneEv<'_>) {
        if self.bg.bg_mode || !is_play_move(ev) || self.cs.countered.contains(&ev.entity_id) {
            return;
        }
        let card = strip_set_prefix(ev.card_id);
        if card != TIMELESS_CAUSALITY && card != SHUDDERWOCK {
            return;
        }
        if self.rewinding(ev) && self.cs.turn_played.contains(&ev.entity_id) {
            return;
        }
        // 「你的牌库」= 打出方；伪装随从可落到对面，按 PLAY 块发起方取
        let caster = ev.from_controller.unwrap_or(ev.controller);
        if caster <= 0 {
            return;
        }
        // 历史有缺口（重连 / 中途接入）：缺口期间打出的深岩矿工布莱恩 / 越时因果都不在打出记录里，
        // 翻几次拿不准——两张牌都作废位置情报，不按「翻一次」给确定值
        if self.cs.play_timeline.has_gap() {
            self.clear_deck_order(caster);
            return;
        }
        if card == SHUDDERWOCK {
            // 重放越时因果的战吼：翻几次拿不准（叠上布莱恩更多），作废
            if self.has_played(caster, TIMELESS_CAUSALITY) {
                self.clear_deck_order(caster);
            }
        } else if self.battlecry_may_double(caster) {
            self.clear_deck_order(caster);
        } else {
            self.reverse_deck_order(caster);
        }
    }

    /// `controller` 的战吼可能结算两次：场上有布莱恩·铜须，或本局打出过深岩矿工布莱恩（见模块文档）。
    fn battlecry_may_double(&self, controller: i64) -> bool {
        self.cs
            .minions_in_play
            .values()
            .any(|m| m.controller == controller && strip_set_prefix(&m.card_id) == BRANN)
            || self.has_played(controller, DEEP_ROCK_BRANN)
    }

    /// `controller` 本局打出过 `card`（剥 `CORE_` / `VAN_` 前缀比对；被反制的也算打出过——
    /// 沙德沃克重不重放它同样拿不准）。
    fn has_played(&self, controller: i64, card: &str) -> bool {
        let played = if controller == self.cs.my_player_id {
            &self.cs.played.mine
        } else {
            &self.cs.played.opp
        };
        played.keys().any(|id| strip_set_prefix(id) == card)
    }

    /// 反转 `controller` 牌库的全部位置情报（见模块文档）。
    fn reverse_deck_order(&mut self, controller: i64) {
        self.deck_ends_mut(controller).reverse();
        let mine = controller == self.cs.my_player_id;
        let counts = self.cs.counts;
        let (deck_count, count_known, hidden_exits) = if mine {
            (
                counts.deck.mine,
                counts.deck_known.mine,
                self.cs.history.my_hidden_non_top_exits,
            )
        } else {
            (
                counts.deck.opp,
                counts.deck_known.opp,
                self.cs.history.opp_hidden_non_top_exits,
            )
        };
        // 序号从顶数：镜像到从底数的同一位置；张数不可靠或已因隐藏离库纪元失效时丢弃（R17.17-02）。
        let mirror = |n: i64| -> Option<i64> {
            (count_known && n >= 1 && n <= deck_count)
                .then_some(deck_count.saturating_add(1).saturating_sub(n))
        };
        let ends = if mine {
            &self.cs.history.deck_ends.mine
        } else {
            &self.cs.history.deck_ends.opp
        };
        self.cs.history.deck_positions.retain(|eid, (pid, pos)| {
            if *pid != controller {
                return true;
            }
            if !ends.has_edge_bound(*eid) {
                return false;
            }
            match mirror(*pos) {
                Some(mirrored) => {
                    *pos = mirrored;
                    true
                }
                None => false,
            }
        });
        let known = if mine {
            self.cs.history.deck_dredged.mine.clear();
            &mut self.cs.history.deck_known.mine
        } else {
            self.cs.history.deck_dredged.opp.clear();
            self.cs.history.opp_anonymous_dredged_top = None;
            &mut self.cs.history.deck_known.opp
        };
        for entry in known.values_mut() {
            let stale_bottom = entry.seen_at_hidden_exits < hidden_exits;
            entry.position = match entry.position {
                Some(DeckPosition::Named(DeckPositionNamed::Top)) => {
                    entry.seen_at_hidden_exits = hidden_exits;
                    Some(DeckPosition::Named(DeckPositionNamed::Bottom))
                }
                Some(DeckPosition::Named(DeckPositionNamed::Bottom)) => {
                    (!stale_bottom).then_some(DeckPosition::Named(DeckPositionNamed::Top))
                }
                Some(DeckPosition::Index(1)) => {
                    entry.seen_at_hidden_exits = hidden_exits;
                    mirror(1).map(DeckPosition::Index)
                }
                Some(DeckPosition::Index(n)) => (!stale_bottom)
                    .then(|| mirror(n))
                    .flatten()
                    .map(DeckPosition::Index),
                None => None,
            };
        }
        known.reverse();
    }
}
