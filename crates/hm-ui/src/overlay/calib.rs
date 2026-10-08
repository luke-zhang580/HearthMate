//! O-07f 布局校准层 `#calib-zones`（TS `overlay.ts` 431–467 `renderCalibZones`，UX-1 / WP-3A）。
//!
//! 按当前客户区画出游戏界面里悬浮层不该压住的五块避让区（几何单源 `geometry::overlay_avoid_zones`，
//! TS `shared/overlay.overlayAvoidZones`）：`div.calib-zone[data-zone]`（`left` / `top` / `width` / `height`
//! 走 CSSOM）> `span.calib-zone-label`。显隐只靠 CSS（`html[data-calib='preview']` / `html[data-dragging]`，
//! 根属性由壳写），这里只在客户区尺寸变了时重建（TS 的 `lastCalibKey` = 尺寸 + 语言；语言变了只改标签文字）。
//! 独立面板窗与首帧前不画（TS：`soloPanel` 早退、`applyFrameChrome` 首帧才跑）。
//!
//! 订阅面（r15-ovl-perf-rows）：只有客户区尺寸信号（`resize`）与「首帧到了没有」这一次性的闩；首帧之后不订阅任何帧子树。
//! 改前经 `use_viewport` 订阅整份 `settings`、`started` 也订阅 `settings`——每帧都把这一层标脏、唤醒一次渲染副作用。
//! 不按「校准模式开着」才建：避让区显隐只靠 CSS（`html[data-calib]` / `html[data-dragging]`），拖拽面板时也要露出，
//! DOM 一直在（与 TS 同）。

use leptos::prelude::*;

use super::ctx::use_overlay;
use super::geometry::overlay_avoid_zones;
use super::layout::window_size;

/// 五块避让区的 `data-zone` 与标签键，**顺序同 `overlay_avoid_zones` 的返回序**（TS `overlayAvoidZones`：
/// 结束回合 / 出牌历史 / 对手英雄簇 / 我方英雄簇 / 对手手牌；两个英雄簇共用一个名字，TS `CALIB_ZONE_LABEL`）。
const CALIB_ZONES: [(&str, &str); 5] = [
    ("endTurn", "overlay.zone.endTurn"),
    ("history", "overlay.zone.history"),
    ("heroOpp", "overlay.zone.hero"),
    ("heroMine", "overlay.zone.hero"),
    ("oppHand", "overlay.zone.oppHand"),
];

/// 几何给的是已取整的客户区像素（TS `box()` 里 `Math.round`）：按整数写，不链接 Rust 浮点 `Display`（W-7）。
fn int_px(v: f64) -> String {
    format!("{}px", v as i64)
}

/// 布局校准层（壳把它放在骨架里 `#calib-zones` 的位置：图标 sprite 之后、主播遮罩之前）。
#[component]
pub(crate) fn CalibZones() -> impl IntoView {
    let ctx = use_overlay();
    let tr = ctx.tr;
    let solo = ctx.solo.is_some();
    // 只跟客户区尺寸（不经 `use_viewport`：那份还跟缩放设置，每帧被标脏）
    let win = window_size();
    let size = Memo::new(move |_| win.get());
    // 首帧到了就闩上：之后不再读 `settings`、不再订阅帧（帧信号只会从 `None` 变 `Some`，不会退回）
    let started = Memo::new(move |prev: Option<&bool>| {
        prev.copied().unwrap_or(false) || ctx.frame.settings.with(Option::is_some)
    });
    let zones = move || {
        if solo || !started.get() {
            return Vec::new();
        }
        let (w, h) = size.get();
        overlay_avoid_zones(w, h)
            .into_iter()
            .zip(CALIB_ZONES)
            .map(|(zone, (id, label))| {
                view! {
                    <div
                        class="calib-zone"
                        data-zone=id
                        style:left=int_px(zone.x)
                        style:top=int_px(zone.y)
                        style:width=int_px(zone.w)
                        style:height=int_px(zone.h)
                    >
                        <span class="calib-zone-label">{tr.t(label)}</span>
                    </div>
                }
                .into_any()
            })
            .collect::<Vec<_>>()
    };
    view! { <div id="calib-zones" class="calib-zones" aria-hidden="true">{zones}</div> }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calib_zone_table_matches_ts_labels() {
        assert_eq!(
            CALIB_ZONES.map(|z| z.0),
            ["endTurn", "history", "heroOpp", "heroMine", "oppHand"]
        );
        // 两个英雄簇共用一个名字
        assert_eq!(CALIB_ZONES[2].1, CALIB_ZONES[3].1);
        for (_, key) in CALIB_ZONES {
            assert!(key.starts_with("overlay.zone."), "{key}");
        }
    }

    /// 几何返回的五块与本表一一对应（按下标配对，见 `CALIB_ZONES` 注释）。
    #[test]
    fn avoid_zones_pair_one_to_one_with_labels() {
        assert_eq!(overlay_avoid_zones(1920.0, 1080.0).len(), CALIB_ZONES.len());
        assert_eq!(overlay_avoid_zones(1280.0, 800.0).len(), CALIB_ZONES.len());
    }

    /// r15-ovl-perf-rows 源码锁：校准层不经 `use_viewport`（它订阅整份 `settings`），首帧闩上后不再读帧。
    #[test]
    fn calib_zones_do_not_follow_frames() {
        let src = include_str!("calib.rs");
        let body = src
            .split("fn CalibZones(")
            .nth(1)
            .and_then(|b| b.split("\n}\n").next())
            .unwrap_or_default();
        assert!(!body.contains(concat!("use_", "viewport(")));
        assert!(body.contains("window_size()"));
        assert!(body.contains("prev.copied().unwrap_or(false) || ctx.frame.settings"));
        assert_eq!(
            body.matches("ctx.frame.").count(),
            1,
            "只读一次帧（首帧闩）"
        );
    }

    #[test]
    fn int_px_writes_whole_pixels() {
        assert_eq!(int_px(1385.0), "1385px");
        assert_eq!(int_px(0.0), "0px");
    }
}
