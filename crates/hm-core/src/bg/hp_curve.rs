//! 战棋血线采样（`archive/electron-ts:src/main/bgHpCurve.ts`）。
//!
//! 同回合同数值不重复采样。TS 版「无变化时返回同一引用，便于上游按引用判断脏」的
//! 优化在 Rust 侧表现为 [`snapshot_bg_hp`] 返回 `false`（未改动），调用方据此跳过写回。

use crate::types::BgHpCurvePointVM;

/// 曲线保留点数上限（TS 的 `max = 16` 缺省值）。
pub const BG_HP_CURVE_MAX: usize = 16;

/// 追加一点血线采样；返回是否真的改动了曲线。
///
/// 对应 TS `snapshotBgHp(prev, point, max = 16)`：末点的 `turn`/`mine`/`opp` 三项
/// 全等即视为重复采样，直接返回。超过上限从头部丢弃。
pub fn snapshot_bg_hp(
    curve: &mut Vec<BgHpCurvePointVM>,
    point: BgHpCurvePointVM,
    max: usize,
) -> bool {
    if let Some(last) = curve.last() {
        if last.turn == point.turn && last.mine == point.mine && last.opp == point.opp {
            return false;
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
        // opp 从缺省变成有值即算变化
        assert!(snapshot_bg_hp(
            &mut curve,
            point(2, 40, Some(35)),
            BG_HP_CURVE_MAX
        ));
        assert_eq!(curve.len(), 2);
    }

    #[test]
    fn curve_drops_oldest_beyond_max() {
        let mut curve = Vec::new();
        for turn in 0..(BG_HP_CURVE_MAX as i64 + 4) {
            assert!(snapshot_bg_hp(
                &mut curve,
                point(turn, 40, None),
                BG_HP_CURVE_MAX
            ));
        }
        assert_eq!(curve.len(), BG_HP_CURVE_MAX);
        assert_eq!(curve[0].turn, 4);
    }
}
