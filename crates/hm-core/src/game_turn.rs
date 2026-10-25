//! 日志 TURN 与游戏回合、手牌滞留时长的纯换算。
//!
//! Tracker、战棋血线与宿主投影共享同一口径，不依赖任何会话或面板。

/// 游戏回合序号：双方各走一次记作 1 个游戏回合，`game_round(t) = ceil(t / 2)`。
///
/// 日志里的 `TURN` 是**半回合**计数（先手 1、后手 2、先手 3 …），直接拿它做差得到的
/// 是「经过了几个半回合」，对人没有意义——玩家说的「这张牌在手里攥了三回合」指的是
/// 游戏回合。`turn <= 0` 视作尚未开局，记 0。
#[must_use]
pub const fn game_round(turn: i64) -> i64 {
    if turn <= 0 {
        0
    } else {
        (turn + 1) / 2
    }
}

/// 一张手牌的滞留时长，单位**游戏回合**（`OppHandCardVM` / `OwnHandCardVM` 的 `turnsInHand`）。
///
/// 同一张牌只能有一个数，所以两条来源路径在这里收口，不再各说各话：
/// - **入手 TURN 已知**（常态）：`game_round(当前 TURN) − game_round(入手 TURN)`，精确；
/// - **入手 TURN 未知**（重连补档：实体是从快照里捡回来的，没有入手时刻）：退到
///   `NUM_TURNS_IN_HAND` 标签。该标签按 TURN 递增，折算 `game_round(n)`。
///
/// 精确路径优先于标签，是因为标签的零点不在 0：真实日志
/// （`fixtures/golden/power/real-arena-underground-2026-09-10`）里逐实体核对的结果是
/// `n = (当前 TURN − 入手 TURN) + 2`（进手当回合即记 2），拿它当半回合数会高报一到两个
/// 游戏回合。入手 TURN 已知时没有理由改用次优的那条。
#[must_use]
pub fn hand_age_rounds(game_turn: i64, enter_turn: Option<i64>, tagged: Option<i64>) -> i64 {
    if game_turn > 0 {
        if let Some(enter) = enter_turn.filter(|t| *t > 0) {
            return (game_round(game_turn) - game_round(enter)).max(0);
        }
    }
    tagged.map_or(0, game_round)
}

#[cfg(test)]
mod tests {
    use super::{game_round, hand_age_rounds};

    #[test]
    fn game_round_is_ceil_half_turn() {
        assert_eq!(game_round(-3), 0);
        assert_eq!(game_round(0), 0);
        assert_eq!(game_round(1), 1);
        assert_eq!(game_round(2), 1);
        assert_eq!(game_round(3), 2);
        assert_eq!(game_round(4), 2);
        assert_eq!(game_round(11), 6);
        assert_eq!(game_round(12), 6);
    }

    #[test]
    fn hand_age_prefers_the_enter_turn() {
        // 真实夹具 real-arena-underground-2026-09-10 的终局：game.turn = 12
        assert_eq!(hand_age_rounds(12, Some(1), None), 5);
        assert_eq!(hand_age_rounds(12, Some(3), None), 4);
        assert_eq!(hand_age_rounds(12, Some(5), None), 3);
        assert_eq!(hand_age_rounds(12, Some(7), None), 2);
        assert_eq!(hand_age_rounds(12, Some(9), None), 1);
        assert_eq!(hand_age_rounds(12, Some(11), None), 0);
        // 有标签也不改口径：入手 TURN 是精确的那条
        assert_eq!(hand_age_rounds(12, Some(11), Some(13)), 0);
    }

    #[test]
    fn hand_age_falls_back_to_the_tag() {
        assert_eq!(hand_age_rounds(12, None, Some(4)), 2);
        assert_eq!(hand_age_rounds(12, Some(0), Some(4)), 2);
        assert_eq!(hand_age_rounds(0, None, Some(3)), 2);
        // 两条路径都没有 → 0（VM 侧据此缺省该字段）
        assert_eq!(hand_age_rounds(12, None, None), 0);
        assert_eq!(hand_age_rounds(0, Some(0), None), 0);
    }

    #[test]
    fn hand_age_never_goes_negative() {
        assert_eq!(hand_age_rounds(3, Some(9), None), 0);
    }
}
