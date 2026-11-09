//! `OVL-SUBCHIPS`：三块面板头部副标题胶囊（hm-ui `overlay/sub_chips.rs`）的两条行为。是 [`super`]（wovl）的子模块，复用
//! 其起页 / 推帧 / 稳定助手与探针，战棋胶囊的推帧 / 量取复用 [`super::ovlpre1`]。
//!
//! - 战棋头部随字号倍率与客户区重删：三枚胶囊在缺省宽下摘掉一枚；推帧把悬浮层字号倍率 1 → 1.3 → 1（胶囊盒宽随之变，
//!   旧实现只在胶囊文字变时重量，这一步放不下也不摘），再经 CDP 把窗口客户区改到 1280×720 又改回；每步 `#bg-sub`
//!   可见胶囊数等于同状态「当场重画」（改一次金币文案再改回，删减作废、按此刻样式与宽度重量）、不溢出，且字号倍率
//!   1.3 时当场重画的枚数与 1 时不同（场景确实要求重删）；
//! - 拖拽调窄只摘不插：解锁后给对手 / 卡组副标题各 4 枚胶囊、面板宽 420，CDP 鼠标按住面板直属拉伸把手分 16 步往左拖，
//!   拖动期间 MutationObserver 记 `#opp-sub` / `#deck-sub` 里胶囊节点的增删——带键列表单调调窄时只该摘、不该插回（插回 =
//!   删减作废回到全画，先画出一帧未删减的整行再摘）；松手后可见胶囊数等于当场重画、不溢出。松手时尺寸经替身
//!   `set_setting` 回显，`__hmPush` 页内留的那份帧先按替身现状同步一次，免得当场重画把尺寸推回拖之前。

use super::ovlpre1::{bg_fresh, bg_step, OVLPRE1_JS};
use super::{
    crash_logs, frames_init, mouse, outcome, push_frame, raf_settle, refreshed, resize, strs,
    sub_step, POOL_FRAME, PROBES_JS, WIDE,
};
use crate::browser::{Tab, R};
use crate::jobj;
use crate::json::JsExt;
use crate::smoke::checks::Outcome;
use crate::smoke::Smoke;
use serde_json::Value;

/// 拖拽一步往左移的屏上像素与步数（420 拖到约 260，对手 / 卡组 4 枚胶囊在途中被逐枚摘掉）。
const DRAG_STEP_PX: f64 = 10.0;
const DRAG_STEPS: i32 = 16;

/// 本组探针：
/// - `__hmUnlock()`：推帧解锁（拉伸把手要在解锁态才接指针）；
/// - `__hmGrip(panel)`：面板直属拉伸把手的屏上中心；
/// - `__hmWatch(id)` / `__hmWatched()`：开始 / 结束记录 `#id` 里胶囊节点的插入与摘除次数（只数 `.sub-chip` 元素）。
const SUBCHIPS_JS: &str = r"(() => {
  window.__hmUnlock = () => window.__hmPush((s) => ({ ...s, settings: { ...s.settings, clickThroughLocked: false } }));
  window.__hmGrip = (panel) => {
    const g = document.querySelector('#' + panel + ' > .resize-grip');
    if (!g) return null;
    const r = g.getBoundingClientRect();
    return r.width > 0 ? { x: r.left + r.width / 2, y: r.top + r.height / 2 } : null;
  };
  let mo = null;
  let log = null;
  window.__hmWatch = (id) => {
    const el = document.getElementById(id);
    log = { id, added: 0, removed: 0, start: el ? el.querySelectorAll('.sub-chip').length : null };
    const chip = (n) => n.nodeType === 1 && n.classList.contains('sub-chip');
    mo = new MutationObserver((recs) => recs.forEach((r) => {
      r.addedNodes.forEach((n) => { if (chip(n)) log.added += 1; });
      r.removedNodes.forEach((n) => { if (chip(n)) log.removed += 1; });
    }));
    if (el) mo.observe(el, { childList: true });
    return log.start;
  };
  window.__hmWatched = () => {
    if (mo) mo.disconnect();
    const el = log && document.getElementById(log.id);
    return log ? { ...log, end: el ? el.querySelectorAll('.sub-chip').length : null } : null;
  };
})();";

impl Smoke {
    /// `OVL-SUBCHIPS`：见模块头。
    pub(in crate::smoke) async fn ovl_subchips(&self) -> R<Outcome> {
        let bg = self.subchips_bg().await?;
        let drag = self.subchips_drag().await?;
        let mut bad = Vec::new();
        judge_bg(&mut bad, &bg);
        for side in ["opp", "deck"] {
            judge_drag(&mut bad, drag.prop(side), side);
            let (after, fresh) = (drag.at(&["after", side]), drag.at(&["fresh", side]));
            if after.is_nullish() || !fits(after) || after.prop("n").num() != fresh.prop("n").num()
            {
                bad.push(format!(
                    "{side}：松手后可见胶囊数应等于当场重画、不溢出：{} / {}",
                    after.to_compact(),
                    fresh.to_compact()
                ));
            }
        }
        for (name, r) in [("战棋", &bg), ("拖拽", &drag)] {
            for l in r.prop("crash").items() {
                bad.push(format!("{name}：页面报错 {}", l.to_compact()));
            }
        }
        Ok(outcome(
            bad.is_empty(),
            jobj! { "bg" => bg, "drag" => drag, "bad" => strs(bad) },
            "战棋三枚头部胶囊：字号倍率 1 → 1.3 → 1、窗口 1920×1080 → 1280×720 → 1920×1080，每步 #bg-sub 可见胶囊数 = 同状态当场重画、不溢出，且 1.3 时当场重画的枚数与 1 时不同；\
             对手 / 卡组面板解锁、4 枚胶囊、宽 420，按住拉伸把手往左分 16 步拖：拖动期间副标题里胶囊节点插入 0 次、摘除 ≥ 1 次，\
             松手后可见胶囊数 = 当场重画、不溢出",
        ))
    }

    /// 战棋一路：回放到 [`POOL_FRAME`]（战棋局）、给三枚胶囊，逐档改字号倍率与客户区，
    /// 每档量一次再当场重画一次。
    async fn subchips_bg(&self) -> R<Value> {
        let init = vec![
            OVLPRE1_JS.to_owned(),
            frames_init(&self.repo, &[POOL_FRAME])?,
        ];
        self.with_wasm_overlay_opts(jobj! {}, init, false, async |tab: &Tab| {
            let mut out = jobj! {};
            push_frame(tab, POOL_FRAME).await?;
            tab.wait_for("!!document.getElementById('bg-sub')", 5_000)
                .await
                .map_err(|e| format!("{e}（{POOL_FRAME} 场景没挂出 #bg-sub）"))?;
            out.set("base", bg_step(tab, "window.__hmBgSub('金币 7/10')").await?);
            out.set("baseFresh", bg_fresh(tab, "金币 7/10").await?);
            for (step, scale) in [("grown", 1.3), ("back", 1.0)] {
                tab.eval(&format!(
                    "window.__hmPush((s) => ({{ ...s, settings: {{ ...s.settings, overlayFontScale: {scale} }} }}))"
                ))
                .await?;
                raf_settle(tab, 400).await?;
                out.set(step, tab.eval("window.__hmBgSubs()").await?);
                out.set(&format!("{step}Fresh"), bg_fresh(tab, "金币 7/10").await?);
            }
            for (step, (w, h)) in [("small", (1280, 720)), ("bigAgain", (1920, 1080))] {
                resize(tab, w, h).await?;
                raf_settle(tab, 400).await?;
                out.set(step, tab.eval("window.__hmBgSubs()").await?);
                out.set(&format!("{step}Fresh"), bg_fresh(tab, "金币 7/10").await?);
            }
            out.set("crash", strs(crash_logs(tab)));
            Ok(out)
        })
        .await
    }

    /// 拖拽一路：第 0 帧，解锁、两面板各 4 枚胶囊宽 420；先拖对手面板、再拖卡组面板，各记一遍增删。
    async fn subchips_drag(&self) -> R<Value> {
        let init = vec![PROBES_JS.to_owned(), SUBCHIPS_JS.to_owned()];
        self.with_wasm_overlay_opts(jobj! {}, init, false, async |tab: &Tab| {
            let mut out = jobj! {};
            tab.eval("window.__hmUnlock()").await?;
            let both = format!("window.__hmOppChips({WIDE}), window.__hmDeckChips({WIDE})");
            out.set("wide", sub_step(tab, &both).await?);
            for (side, panel, sub) in [
                ("opp", "opp-panel", "opp-sub"),
                ("deck", "deck-panel", "deck-sub"),
            ] {
                out.set(side, drag_narrow(tab, panel, sub).await?);
            }
            // 松手时尺寸经替身 set_setting 回显；页内 __hmPush 留的那份帧先按替身现状同步，当场重画才不把尺寸推回去
            tab.eval(
                "window.__hmPush(() => JSON.parse(JSON.stringify(window.__HM_MOCK__.getState())))",
            )
            .await?;
            raf_settle(tab, 300).await?;
            out.set("after", tab.eval("window.__hmSubs()").await?);
            out.set("fresh", refreshed(tab).await?);
            out.set("crash", strs(crash_logs(tab)));
            Ok(out)
        })
        .await
    }
}

/// 按住 `panel` 的拉伸把手分 [`DRAG_STEPS`] 步往左拖、每步等两帧，拖动期间记 `sub` 里胶囊节点的增删，松手前收账。
async fn drag_narrow(tab: &Tab, panel: &str, sub: &str) -> R<Value> {
    let grip = tab.eval(&format!("window.__hmGrip('{panel}')")).await?;
    if grip.is_nullish() {
        return Ok(jobj! { "error" => format!("#{panel} 没有可见的拉伸把手（没解锁？）") });
    }
    let (x, y) = (grip.prop("x").num(), grip.prop("y").num());
    mouse(tab, "mouseMoved", x, y, 0).await?;
    mouse(tab, "mousePressed", x, y, 1).await?;
    raf_settle(tab, 60).await?;
    let start = tab.eval(&format!("window.__hmWatch('{sub}')")).await?;
    for i in 1..=DRAG_STEPS {
        mouse(tab, "mouseMoved", x - DRAG_STEP_PX * f64::from(i), y, 1).await?;
        raf_settle(tab, 30).await?;
    }
    let watched = tab.eval("window.__hmWatched()").await?;
    let end_x = x - DRAG_STEP_PX * f64::from(DRAG_STEPS);
    mouse(tab, "mouseReleased", end_x, y, 0).await?;
    raf_settle(tab, 400).await?;
    Ok(jobj! { "start" => start, "watched" => watched })
}

/// 一步量到的 `{n, sw, cw}`：不溢出（留 1px 取整）。
fn fits(r: &Value) -> bool {
    r.prop("cw").num() > 0.0 && r.prop("sw").num() <= r.prop("cw").num() + 1.0
}

fn judge_bg(bad: &mut Vec<String>, r: &Value) {
    let steps = ["base", "grown", "back", "small", "bigAgain"];
    for step in steps {
        for k in [step.to_owned(), format!("{step}Fresh")] {
            let s = r.prop(&k);
            if s.is_nullish() || !fits(s) {
                bad.push(format!(
                    "战棋 {k}：#bg-sub 没挂出或溢出：{}",
                    s.to_compact()
                ));
            }
        }
        let (n, fresh) = (
            r.at(&[step, "n"]).num(),
            r.at(&[&format!("{step}Fresh"), "n"]).num(),
        );
        if n != fresh {
            bad.push(format!(
                "战棋 {step}：可见胶囊 {n} 枚，同状态当场重画 {fresh} 枚"
            ));
        }
    }
    if r.at(&["grownFresh", "n"]).num() == r.at(&["baseFresh", "n"]).num() {
        bad.push(format!(
            "战棋：字号倍率 1 → 1.3 当场重画的枚数没变，场景没构成重删：{} / {}",
            r.prop("baseFresh").to_compact(),
            r.prop("grownFresh").to_compact()
        ));
    }
}

fn judge_drag(bad: &mut Vec<String>, r: &Value, side: &str) {
    let w = r.prop("watched");
    if !r.prop("error").is_nullish() || w.is_nullish() {
        bad.push(format!("{side}：拖拽没成立：{}", r.to_compact()));
        return;
    }
    if w.prop("added").num() > 0.0 {
        bad.push(format!(
            "{side}：拖拽调窄期间副标题插回过胶囊（先画出未删减的整行再摘）：{}",
            w.to_compact()
        ));
    }
    if w.prop("removed").num() < 1.0 {
        bad.push(format!(
            "{side}：拖拽调窄期间一枚都没摘，场景没构成删减：{}",
            w.to_compact()
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drag_judge_flags_reinserted_chips() {
        let ok = jobj! { "start" => 4, "watched" => jobj! { "added" => 0, "removed" => 2, "start" => 4, "end" => 2 } };
        let mut bad = Vec::new();
        judge_drag(&mut bad, &ok, "opp");
        assert!(bad.is_empty(), "{bad:?}");
        let flash = jobj! { "watched" => jobj! { "added" => 3, "removed" => 5 } };
        judge_drag(&mut bad, &flash, "opp");
        assert_eq!(bad.len(), 1, "{bad:?}");
        let idle = jobj! { "watched" => jobj! { "added" => 0, "removed" => 0 } };
        judge_drag(&mut bad, &idle, "deck");
        assert_eq!(bad.len(), 2, "{bad:?}");
    }
}
