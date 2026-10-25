//! 战棋血线采样（`archive/electron-ts:src/main/bgHpCurve.ts`）。
//!
//! **每轮一点**（IR-B-09）：宿主在每个 `TURN` 事件都采一次样（商店阶段开始、战斗阶段开始各一次，
//! 同一轮里对手变了还会多采），同一轮（`TURN` 半回合折成游戏回合，见
//! [`crate::game_turn::game_round`]）的后一次采样**覆盖**前一次，不另起一根柱。
//! 上限按轮数给（[`BG_HP_CURVE_MAX`]），满了才从头部丢——TS 版上限 16 点又每个 `TURN` 都采，
//! 整局只剩最后五六轮、每轮两三根柱。
//!
//! **终局补采**（IR2-I2-05）：最后一场战斗之后没有下一个 `TURN`，`Tracker::on_game_over` 在战棋局
//! 结算时再采一次（同一轮覆盖末点），出局的那场伤害才进得了曲线。
//!
//! 同一点三项全等不重复写。TS 版「无变化时返回同一引用，便于上游按引用判断脏」的优化在 Rust
//! 侧表现为 [`snapshot_bg_hp`] 返回 `false`（未改动），调用方据此跳过写回。

use crate::types::BgHpCurvePointVM;

/// 曲线保留点数上限，单位是**游戏回合**（一轮一点）：单人局打满 16 轮以上也有富余，
/// 只在异常长局才从头部丢。
pub const BG_HP_CURVE_MAX: usize = 40;

/// 追加（或覆盖本轮的）一点血线采样；返回是否真的改动了曲线。
///
/// 末点与新点同一轮：三项全等即视为重复采样直接返回，否则就地覆盖末点。
/// 新的一轮才追加；超过上限从头部丢弃。
pub fn snapshot_bg_hp(
    curve: &mut Vec<BgHpCurvePointVM>,
    point: BgHpCurvePointVM,
    max: usize,
) -> bool {
    if let Some(last) = curve.last_mut() {
        if last.turn == point.turn && last.mine == point.mine && last.opp == point.opp {
            return false;
        }
        if crate::game_turn::game_round(last.turn) == crate::game_turn::game_round(point.turn) {
            *last = point;
            return true;
        }
    }
    curve.push(point);
    if curve.len() > max {
        let drop = curve.len() - max;
        curve.drain(..drop);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::{snapshot_bg_hp, BG_HP_CURVE_MAX};
    use crate::types::BgHpCurvePointVM;

    fn point(turn: i64, mine: i64, opp: Option<i64>) -> BgHpCurvePointVM {
        BgHpCurvePointVM { turn, mine, opp }
    }

    #[test]
    fn identical_last_point_is_not_resampled() {
        let mut curve = Vec::new();
        assert!(snapshot_bg_hp(
            &mut curve,
            point(2, 40, None),
            BG_HP_CURVE_MAX
        ));
        assert!(!snapshot_bg_hp(
            &mut curve,
            point(2, 40, None),
            BG_HP_CURVE_MAX
        ));
        // opp 从缺省变成有值即算变化：同一轮就地覆盖，不另起一点（IR-B-09）
        assert!(snapshot_bg_hp(
            &mut curve,
            point(2, 40, Some(35)),
            BG_HP_CURVE_MAX
        ));
        assert_eq!(curve, vec![point(2, 40, Some(35))]);
    }

    /// IR-B-09：同一轮（TURN 3 商店、TURN 4 战斗）的两次采样合并成一点，下一轮才追加。
    #[test]
    fn samples_within_one_round_overwrite() {
        let mut curve = Vec::new();
        assert!(snapshot_bg_hp(
            &mut curve,
            point(3, 40, None),
            BG_HP_CURVE_MAX
        ));
        assert!(snapshot_bg_hp(
            &mut curve,
            point(4, 40, Some(38)),
            BG_HP_CURVE_MAX
        ));
        assert_eq!(
            curve,
            vec![point(4, 40, Some(38))],
            "TURN 3 / 4 同属第 2 轮"
        );
        assert!(snapshot_bg_hp(
            &mut curve,
            point(5, 33, Some(38)),
            BG_HP_CURVE_MAX
        ));
        assert_eq!(curve.len(), 2, "TURN 5 是第 3 轮");
    }

    #[test]
    fn curve_drops_oldest_beyond_max() {
        let mut curve = Vec::new();
        // 每轮一个商店 TURN（奇数）：轮数 = 点数
        for round in 0..(BG_HP_CURVE_MAX as i64 + 4) {
            assert!(snapshot_bg_hp(
                &mut curve,
                point(round * 2 + 1, 40, None),
                BG_HP_CURVE_MAX
            ));
        }
        assert_eq!(curve.len(), BG_HP_CURVE_MAX);
        assert_eq!(curve[0].turn, 9, "丢掉的是最早 4 轮");
    }

    /// 打满 16 轮的单人局（32 个 TURN、每个都采样）整局都在曲线上。
    #[test]
    fn a_full_game_keeps_every_round() {
        let mut curve = Vec::new();
        for turn in 1..=32 {
            snapshot_bg_hp(
                &mut curve,
                point(turn, 40 - turn, Some(40)),
                BG_HP_CURVE_MAX,
            );
        }
        assert_eq!(curve.len(), 16);
        assert_eq!(curve[0].turn, 2, "第 1 轮留的是该轮最后一次采样");
    }
}
