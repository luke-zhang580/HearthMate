//! A10 W-ovl：hm-ui 悬浮层（WASM，frontendDist 根下的 `overlay.html`）的 DOM 接线冒烟——替代悬浮层源码文本锁里
//! 「W 类」（只在真 DOM 里成立、原生测试写不出行为断言的接线）。
//!
//! 起页：宿主替身同 [`super::MOCK_JS`]（没有 `core.Channel`，hm-ui 回落 `state` 事件），`state` = hm-ui 回放夹具
//! `crates/hm-ui/fixtures/overlay-replay.ndjson` 的第 0 帧（已按宿主装饰的整帧：留牌期 4 格、我方 / 对手面板与对手手牌
//! 标记层都开）+ 当前中文词典；页面里的 `__hmPush(edit)` 改帧后经 `state` 事件下发（seq 递增），用来模拟宿主推新帧。
//! 鼠标走 CDP `Input.dispatchMouseEvent`（Chromium 据此派发 pointer 事件，与真拖动同一条路）。

use std::path::Path;

use chromiumoxide::cdp::browser_protocol::input;
use serde_json::json;

use super::checks::Outcome;
use super::{scenarios, Smoke, MOCK_JS};
use crate::browser::{sleep, Ctx, PageOpts, Tab, R};
use crate::jobj;
use crate::json::J;

/// WASM 悬浮层页（相对 frontendDist；同 xtask `main_window::OVERLAY_PAGE_WASM`）。
pub const OVERLAY_PAGE_WASM: &str = "overlay.html";
const REPLAY: &str = "crates/hm-ui/fixtures/overlay-replay.ndjson";
/// 待回显超时（hm-ui `overlay::drag::PENDING_ECHO_TIMEOUT_MS` = 1500）之后再留的余量。
const ECHO_TIMEOUT_MS: u64 = 1500;

/// 页面里改帧再下发：`__hmPush(s => ({ ...s, settings: { ...s.settings, x: 1 } }))`，返回新 seq。改过的帧留在页面里，
/// 下一次在它上面接着改（替身自己的 `getState()` 不随 `emit` 变）。
const PUSH_JS: &str = r"(() => {
  let cur = null;
  window.__hmPush = (edit) => {
    const mock = window.__HM_MOCK__;
    const base = JSON.parse(JSON.stringify(cur || mock.getState()));
    const next = edit(base) || base;
    next.seq = Math.max(base.seq || 0, mock.getState().seq || 0) + 1;
    cur = next;
    mock.emit('state', next);
    return next.seq;
  };
})();";

/// 回放夹具第 0 帧（整帧）+ 中文词典 → 场景；`fail` 是替身命令的固定回包（如 `set_setting` 只回 ok、不推帧 = 宿主不回显）。
fn scenario(repo: &Path, fail: J) -> R<J> {
    let path = repo.join(REPLAY);
    let text = std::fs::read_to_string(&path).ctx(&format!("读 {}", path.display()))?;
    let first = text
        .lines()
        .find(|l| !l.trim().is_empty())
        .ok_or_else(|| format!("{REPLAY} 没有帧"))?;
    let mut state = J::parse(first).ctx(&format!("解析 {REPLAY} 第 0 帧"))?;
    state.set("i18n", scenarios::load_json(repo, "locales/zh-CN.json")?);
    Ok(jobj! {
        "label" => "overlay",
        "state" => state,
        "matches" => J::Arr(vec![]),
        "archived" => J::Arr(vec![]),
        "fail" => fail,
    })
}

fn outcome(pass: bool, detail: J, expect: &str) -> Outcome {
    Outcome {
        pass,
        detail,
        expect: J::from(expect),
    }
}

/// CDP 鼠标事件（`buttons` = 当前按下的键位掩码）。
async fn mouse(tab: &Tab, ty: &str, x: f64, y: f64, buttons: i64) -> R<()> {
    let button = if ty == "mouseMoved" && buttons == 0 {
        "none"
    } else {
        "left"
    };
    let mut ev =
        json!({ "type": ty, "x": x, "y": y, "button": button, "buttons": buttons, "modifiers": 0 });
    if ty != "mouseMoved" {
        ev["clickCount"] = json!(1);
    }
    tab.send::<input::DispatchMouseEventParams>(ev).await?;
    Ok(())
}

/// 舞台节点的行内落位与缩放变量（`{ left, top, scale, shown }`，left / top 为 px 数）。
fn stage_probe(stage: &str, var: &str) -> String {
    format!(
        "(() => {{ const el = document.getElementById('{stage}'); if (!el) return null; \
         return {{ left: parseFloat(el.style.left), top: parseFloat(el.style.top), \
           scale: el.style.getPropertyValue('{var}').trim(), shown: !el.classList.contains('hidden') }}; }})()"
    )
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() <= 2.0
}

impl Smoke {
    /// 开 WASM 悬浮层页（1920×1080 深色、中文），等我方面板挂上并稳定后跑 `f`，关页。
    async fn with_wasm_overlay<T>(&self, fail: J, f: impl AsyncFnOnce(&Tab) -> R<T>) -> R<T> {
        let sc = scenario(&self.repo, fail)?;
        let tab = self
            .session
            .new_tab(&PageOpts {
                width: 1920,
                height: 1080,
                color_scheme: "dark",
                locale: Some("zh-CN".to_owned()),
                timezone: Some("Asia/Shanghai"),
                init_scripts: vec![
                    format!("window.__HM_SCENARIO__ = {};", sc.to_compact()),
                    MOCK_JS.to_owned(),
                    PUSH_JS.to_owned(),
                ],
                collect_logs: true,
            })
            .await?;
        let url = format!("{}/{OVERLAY_PAGE_WASM}", self.origin);
        let result = async {
            tab.goto(&url).await?;
            tab.wait_for(
                "!!document.querySelector('#mulligan-options .mulligan-card-stats')",
                15_000,
            )
            .await
            .map_err(|e| format!("{e}（悬浮层首帧没挂出留牌格；页面日志：{:?}）", tab.logs()))?;
            tab.settle(250).await?;
            f(&tab).await
        }
        .await;
        self.session.close_tab(tab).await;
        result
    }

    /// A10-W-01（替 stage/mulligan.rs `widget_root_carries_card_id_around_the_stats`，回归史 G23）：留牌期 4 格，
    /// 每格评分块中心点命中的节点 `closest('[data-card-id]')` 是 `#mulligan-options` 直接子节点 `section.mulligan-card-widget`，
    /// `data-card-id` 依次等于宿主下发的卡牌 id。
    pub(super) async fn w01(&self) -> R<Outcome> {
        let res = self
            .with_wasm_overlay(J::obj(), async |tab: &Tab| {
                tab.eval(
                    "(() => { const opts = document.getElementById('mulligan-options');
                      const want = window.__HM_SCENARIO__.state.overlay.mulligan.cards.map((c) => c.cardId);
                      const cells = [...document.querySelectorAll('#mulligan-options .mulligan-card-stats')].map((s) => {
                        const r = s.getBoundingClientRect();
                        const hit = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2);
                        const root = (hit && s.contains(hit) ? hit : s).closest('[data-card-id]');
                        return root ? { tag: root.tagName.toLowerCase(), widget: root.classList.contains('mulligan-card-widget'),
                          direct: root.parentElement === opts, id: root.dataset.cardId, hitInside: !!hit && s.contains(hit) } : null;
                      });
                      return { want, cells }; })()",
                )
                .await
            })
            .await?;
        let want = res.get("want").items();
        let cells = res.get("cells").items();
        let mut bad = Vec::new();
        if cells.len() != want.len() || cells.is_empty() {
            bad.push(format!(
                "评分块 {} 个，宿主下发 {} 张",
                cells.len(),
                want.len()
            ));
        }
        for (i, (cell, id)) in cells.iter().zip(want).enumerate() {
            let ok = cell.get("tag").as_str() == Some("section")
                && cell.get("widget").truthy()
                && cell.get("direct").truthy()
                && cell.get("id").as_str() == id.as_str();
            if !ok {
                bad.push(format!("第 {i} 格：{}", cell.to_compact()));
            }
        }
        Ok(outcome(
            bad.is_empty(),
            jobj! { "cells" => res.get("cells").clone(), "bad" => J::Arr(bad.into_iter().map(J::from).collect()) },
            "每个 .mulligan-card-stats 的 closest('[data-card-id]') 是 #mulligan-options 的直接子节点 section.mulligan-card-widget，data-card-id 依次等于宿主卡牌 id",
        ))
    }

    /// A10-W-02（替 fatal.rs `overlay_mode_paints_ts_overlay_line` 的 W 半段）：悬浮层页触发一次 `unhandledrejection` →
    /// body 直接子节点里出现唯一的 `#overlay-fatal[role=alert]`（不画主窗通栏横幅、没有按钮、文案带错误原因），8 s 后带上 `hidden`。
    pub(super) async fn w02(&self) -> R<Outcome> {
        let probe = "(() => { const el = document.getElementById('overlay-fatal');
            return el ? { role: el.getAttribute('role'), inBody: el.parentElement === document.body,
              buttons: el.querySelectorAll('button').length, hidden: el.classList.contains('hidden') || el.hidden,
              hasReason: (el.textContent || '').includes('a10-w02'), alerts: document.querySelectorAll('[role=alert]').length,
              dialogs: document.querySelectorAll('dialog[open]').length } : null; })()";
        let (shown, later) = self
            .with_wasm_overlay(J::obj(), async |tab: &Tab| {
                tab.eval("(() => { Promise.reject(new Error('a10-w02')); return true; })()")
                    .await?;
                sleep(500).await;
                let shown = tab.eval(probe).await?;
                sleep(8_000).await;
                let later = tab.eval(probe).await?;
                Ok((shown, later))
            })
            .await?;
        let pass = shown.get("role").as_str() == Some("alert")
            && shown.get("inBody").truthy()
            && shown.get("buttons").num() == 0.0
            && !shown.get("hidden").truthy()
            && shown.get("hasReason").truthy()
            && shown.get("alerts").num() == 1.0
            && shown.get("dialogs").num() == 0.0
            && later.get("hidden").truthy();
        Ok(outcome(
            pass,
            jobj! { "shown" => shown, "after8s" => later },
            "0.5 s 时 #overlay-fatal：role=alert、body 直接子节点、0 个按钮、未隐藏、带错误原因，全页唯一 [role=alert]、无打开的 dialog；8.5 s 时已隐藏",
        ))
    }

    /// A10-W-03（替 stage/mod.rs `stage_style_is_wired_to_pending_echo`，回归史 w4-parity-audit-b §9-10）：
    /// 留牌舞台 / 对手手牌标记层各跑两遍。宿主不回显：按住拖柄拖 ±300 / +40，拖动中推一帧改悬浮层大小 → 拖动中 left / top
    /// 只随指针、缩放变量已更新；松手后到超时前停在拖到处；超时后回到原位。宿主回显：松手 2 s 后仍停在拖到处。
    pub(super) async fn w03(&self) -> R<Outcome> {
        let stages = [
            ("mulligan-stage", "mulligan-handle", "--mulligan-font-scale"),
            ("opp-hand-markers", "opp-hand-markers-handle", "--ohm-scale"),
        ];
        let mut rows = Vec::new();
        let mut bad = Vec::new();
        for (stage, handle, var) in stages {
            for echo in [false, true] {
                let fail = if echo {
                    J::obj()
                } else {
                    jobj! { "set_setting" => jobj! { "ok" => true, "error" => J::Null } }
                };
                let row = self
                    .with_wasm_overlay(fail, async |tab: &Tab| {
                        drag_stage(tab, stage, handle, var, echo).await
                    })
                    .await
                    .unwrap_or_else(|e| jobj! { "error" => e });
                let tag = format!(
                    "{stage}{}",
                    if echo {
                        "（回显）"
                    } else {
                        "（不回显）"
                    }
                );
                let errs = judge_drag(&row, echo);
                bad.extend(errs.into_iter().map(|e| format!("{tag}：{e}")));
                rows.push(jobj! { "case" => tag, "row" => row });
            }
        }
        Ok(outcome(
            bad.is_empty(),
            jobj! { "cases" => J::Arr(rows), "bad" => J::Arr(bad.into_iter().map(J::from).collect()) },
            "拖动中 left/top = 起点 + 指针位移（±2px）且缩放变量随新帧更新；不回显：松手 0.6 s 仍在拖到处、2 s 后回到起点；回显：松手 2 s 后仍在拖到处",
        ))
    }
}

/// 一次拖动：起点 → 按住拖柄移到 (dx, +40)（朝视口中线方向）→（不回显时拖动中推帧改 overlayScale 1.25、量完改回）→
/// 松手 → 量。
async fn drag_stage(tab: &Tab, stage: &str, handle: &str, var: &str, echo: bool) -> R<J> {
    let probe = stage_probe(stage, var);
    let start = tab.eval(&probe).await?;
    let grip = tab
        .eval(&format!(
            "(() => {{ const h = document.getElementById('{handle}'); if (!h) return null; const r = h.getBoundingClientRect(); \
             return {{ x: r.left + r.width / 2, y: r.top + r.height / 2, mid: window.innerWidth / 2 }}; }})()"
        ))
        .await?;
    if start.is_nullish() || grip.is_nullish() || !start.get("shown").truthy() {
        return Ok(
            jobj! { "error" => "舞台或拖柄没挂出 / 未显示", "start" => start, "grip" => grip },
        );
    }
    let (x, y) = (grip.get("x").num(), grip.get("y").num());
    let dx = if x < grip.get("mid").num() {
        300.0
    } else {
        -300.0
    };
    let dy = 40.0;
    mouse(tab, "mouseMoved", x, y, 0).await?;
    mouse(tab, "mousePressed", x, y, 1).await?;
    for i in 1..=6_i32 {
        let k = f64::from(i) / 6.0;
        mouse(tab, "mouseMoved", x + dx * k, y + dy * k, 1).await?;
        sleep(30).await;
    }
    if !echo {
        tab.eval(
            "window.__hmPush((s) => ({ ...s, settings: { ...s.settings, overlayScale: 1.25 } }))",
        )
        .await?;
    }
    tab.settle(50).await?;
    let held = tab.eval(&probe).await?;
    if !echo {
        // 改回原值再松手：缺省落位随悬浮层大小变，弹回要和起点同一口径
        tab.eval(
            "window.__hmPush((s) => ({ ...s, settings: { ...s.settings, overlayScale: window.__HM_MOCK__.getState().settings.overlayScale } }))",
        )
        .await?;
    }
    mouse(tab, "mouseReleased", x + dx, y + dy, 0).await?;
    sleep(600).await;
    let released = tab.eval(&probe).await?;
    sleep(ECHO_TIMEOUT_MS + 400 - 600).await;
    tab.settle(50).await?;
    let after = tab.eval(&probe).await?;
    Ok(
        jobj! { "dx" => dx, "dy" => dy, "start" => start, "held" => held, "released" => released, "after" => after },
    )
}

fn judge_drag(row: &J, echo: bool) -> Vec<String> {
    if !row.get("error").is_nullish() {
        return vec![row.get("error").js_string()];
    }
    let (dx, dy) = (row.get("dx").num(), row.get("dy").num());
    let at = |k: &str| (row.at(&[k, "left"]).num(), row.at(&[k, "top"]).num());
    let (x0, y0) = at("start");
    let moved = |p: (f64, f64)| near(p.0, x0 + dx) && near(p.1, y0 + dy);
    let home = |p: (f64, f64)| near(p.0, x0) && near(p.1, y0);
    let mut bad = Vec::new();
    if !moved(at("held")) {
        bad.push(format!("拖动中不在起点 + 位移：{:?}", at("held")));
    }
    if !echo && row.at(&["held", "scale"]).js_string() == row.at(&["start", "scale"]).js_string() {
        bad.push("拖动中推帧后缩放变量没更新".to_owned());
    }
    if !moved(at("released")) {
        bad.push(format!("松手 0.6 s 不在拖到处：{:?}", at("released")));
    }
    let after = at("after");
    if echo && !moved(after) {
        bad.push(format!("宿主回显了仍弹走：{after:?}"));
    }
    if !echo && !home(after) {
        bad.push(format!("不回显超时后没弹回起点：{after:?}"));
    }
    bad
}
