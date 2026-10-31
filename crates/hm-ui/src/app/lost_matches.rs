//! C8：「刚才那局战绩没能保存」toast（宿主 `hs.lostMatches.count` 是本次运行的累计局数）。
//!
//! 计数比上一帧涨了就弹一条 warn 级、停留较长的 toast，带「打开日志目录」（复用状态页结论条的 `open-logs-dir`）。
//! 页面首帧只记基线、不弹：计数是宿主本次运行内的，宿主重载页面（刷新 / 主窗重建）时首帧可能已非 0，那几局在上一个
//! 页面里已经提示过（主窗当时看不见的，宿主发过系统通知）。

use std::rc::Rc;

use leptos::prelude::*;

use super::AppCtx;
use crate::feedback::{self, ToastKind, ToastOpts};

/// 停留时长：warn 档默认 6 s，游戏中切回主窗常常已经错过，给 20 s（带动作的条本来就不会被「已保存」挤掉）。
const LOST_MATCH_TOAST_MS: u32 = 20_000;

/// 该不该弹、弹哪句：`prev` = 本页面上一帧的累计数（`None` = 还没见过帧），`now` = 本帧累计数。
///
/// 首帧只记基线不弹；计数没涨不弹；涨 1 局弹单局句 `lostMatch.toast`，涨多局（两帧之间丢了不止一局）弹带局数的
/// `lostMatch.toastMany`。返回（文案键, 新丢的局数）。
pub(crate) fn lost_match_toast(prev: Option<i64>, now: i64) -> Option<(&'static str, i64)> {
    let n = now.checked_sub(prev?).filter(|n| *n > 0)?;
    let key = if n == 1 {
        "lostMatch.toast"
    } else {
        "lostMatch.toastMany"
    };
    Some((key, n))
}

/// 装到主窗壳上（`shell.rs` 的 `MainApp`）：订阅整帧里的 `hs.lostMatches.count`。
pub(super) fn install(ctx: AppCtx) {
    let state = ctx.state;
    let count = Memo::new(move |_| {
        state.with(|s| {
            s.as_ref()
                .map(|s| s.hs.lost_matches.as_ref().map_or(0, |l| l.count))
        })
    });
    // 返回值是基线：首帧前（帧暂时缺席）不动，见过帧之后是最近一帧的计数
    Effect::new(move |prev: Option<Option<i64>>| {
        let baseline = prev.flatten();
        let Some(now) = count.get() else {
            return baseline;
        };
        if let Some((key, n)) = lost_match_toast(baseline, now) {
            show(ctx, key, n);
        }
        Some(now)
    });
}

fn show(ctx: AppCtx, key: &'static str, n: i64) {
    let dict = ctx.tr.now();
    let n_text = n.to_string();
    let vars = [("n", n_text.as_str())];
    // 多局句带局数，按复数取（英文 `.one` 变体，D1-10）；键写字面量，两版 i18n 审计才认得出它的 `.one` 变体
    let text = match key {
        "lostMatch.toastMany" => dict.format_plural("lostMatch.toastMany", n, &vars),
        _ => dict.format(key, &vars),
    };
    let tr = ctx.tr;
    let open: Rc<dyn Fn()> = Rc::new(move || crate::pages::status_page::open_logs_dir(tr));
    feedback::toast_opts(
        ToastKind::Warn,
        text,
        Some((dict.text("btn.openLogs"), open)),
        ToastOpts {
            sticky: false,
            duration_ms: LOST_MATCH_TOAST_MS,
        },
    );
}

#[cfg(test)]
mod tests {
    use super::lost_match_toast;

    /// 页面首帧只记基线：宿主重载页面时首帧已是非 0 也不弹。
    #[test]
    fn first_frame_only_sets_the_baseline() {
        assert_eq!(lost_match_toast(None, 0), None);
        assert_eq!(lost_match_toast(None, 3), None);
    }

    /// 计数涨 1 局弹单局句，涨多局弹带局数的句子；没涨（含宿主重启后计数回落）不弹。
    #[test]
    fn toasts_only_when_the_count_grows() {
        assert_eq!(lost_match_toast(Some(0), 0), None);
        assert_eq!(lost_match_toast(Some(0), 1), Some(("lostMatch.toast", 1)));
        assert_eq!(lost_match_toast(Some(1), 1), None);
        assert_eq!(
            lost_match_toast(Some(1), 3),
            Some(("lostMatch.toastMany", 2))
        );
        assert_eq!(lost_match_toast(Some(3), 0), None, "计数回落不弹");
    }
}
