//! 竞技场三选一舞台：双击拖柄只复位 `overlayPosArena` 这一个键（hm-ui `overlay/drag.rs`
//! `on_arena_dblclick`）；独立选秀面板共用这个键，会一起回默认位置。
//!
//! 起页同 [`super::wovl`]（[`Smoke::with_wasm_overlay_opts`]：回放夹具第 0 帧 + 中文词典），推帧关留牌舞台（与三选一
//! 舞台同居中）、开三选一舞台（没有 `arenaDraft` 时舞台内容为空，拖柄照挂）；替身 `set_setting` 把补丁合进状态并推帧
//! 回显。三步，每步之间隔开 hm-ui 的 [`RESET_AFTER_DRAG_MS`] 以上：
//! 1. 拖柄拖 (+200, +120) 松手，紧接着原地双击：只有拖动那一个补丁，舞台停在拖到处；
//! 2. 第二下按住移 [`SLIDE_PX`] 再松的双击：第二下就是一次拖动，只写拖动补丁，不复位；
//! 3. 原地双击：两次单击不写，整个双击只发 `{overlayPosArena: {x: -1, y: -1}}` 一个补丁，舞台回到起页的缺省位置。
//!
//! 页面在拖柄上数 `dblclick` 的派发次数：三步都要真派发过一次，否则「不复位」不能说明守卫生效（场景不成立）。

use chromiumoxide::cdp::browser_protocol::input;
use serde_json::{json, Value};

use super::checks::Outcome;
use super::wovl::{outcome, raf_settle};
use super::Smoke;
use crate::browser::{sleep, Tab, R};
use crate::jobj;
use crate::json::{self, JsExt};

/// hm-ui `drag.rs` `RESET_AFTER_DRAG_MS`：越过门槛的拖动松手后这么久之内的双击不复位。步与步之间多等一些。
const RESET_AFTER_DRAG_MS: u64 = 500;
const STEP_GAP_MS: u64 = RESET_AFTER_DRAG_MS + 300;
/// 第 1 步的拖动位移（1920×1080 下舞台居中，朝右下拖不碰边）。
const DRAG_DX: f64 = 200.0;
const DRAG_DY: f64 = 120.0;
/// 第 2 步第二下按住后的位移（过 hm-ui 3 px 拖动门槛）。
const SLIDE_PX: f64 = 10.0;
/// 落位比较容差（px）。
const NEAR_PX: f64 = 3.0;

/// 开三选一舞台、关留牌舞台、解锁穿透；挂拖柄上的 `dblclick` 计数（捕获阶段，hm-ui 的监听之前）。
const SETUP_JS: &str = r"(() => {
  window.__hmDbl = 0;
  document.addEventListener('dblclick', (e) => {
    if (e.target instanceof Element && e.target.closest('#arena-draft-handle')) window.__hmDbl += 1;
  }, true);
  window.__hmPush((s) => ({ ...s,
    settings: { ...s.settings, clickThroughLocked: false },
    overlay: { ...s.overlay, panels: { ...s.overlay.panels, mulliganStage: false, arenaStage: true } } }));
  return true;
})()";

/// 舞台屏上位置、拖柄中心、已派发的双击数、替身收到的全部 `set_setting` 补丁（原样）。
const PROBE_JS: &str = r"(() => {
  const stage = document.getElementById('arena-draft-stage');
  const handle = document.getElementById('arena-draft-handle');
  if (!stage || !handle) return null;
  const s = stage.getBoundingClientRect();
  const h = handle.getBoundingClientRect();
  return { shown: !stage.classList.contains('hidden') && h.width > 0 && h.height > 0,
    left: Math.round(s.left), top: Math.round(s.top), x: h.left + h.width / 2, y: h.top + h.height / 2,
    dbl: window.__hmDbl,
    patches: window.__HM_CALLS__.filter((c) => c.cmd === 'set_setting').map((c) => (c.args || {}).patch || null) };
})()";

const EXPECT: &str = "拖动刚松手的双击、第二下有位移的双击都只写拖动补丁、不复位；原地双击只发一个 overlayPosArena = {x:-1,y:-1}，舞台回到缺省位置；三步都真派发了 dblclick；无 panic";

/// CDP 鼠标事件；`count` = 这次按下 / 松开的连击数（双击的第二下为 2，Chrome 据此派发 `dblclick`）。
async fn mouse(tab: &Tab, ty: &str, (x, y): (f64, f64), buttons: i64, count: i64) -> R<()> {
    let button = if ty == "mouseMoved" && buttons == 0 {
        "none"
    } else {
        "left"
    };
    let mut ev =
        json!({ "type": ty, "x": x, "y": y, "button": button, "buttons": buttons, "modifiers": 0 });
    if ty != "mouseMoved" {
        ev["clickCount"] = json!(count);
    }
    tab.send::<input::DispatchMouseEventParams>(ev).await?;
    Ok(())
}

/// 按住拖柄分 6 步移 (dx, dy) 后松手。
async fn drag(tab: &Tab, at: (f64, f64), dx: f64, dy: f64) -> R<()> {
    mouse(tab, "mouseMoved", at, 0, 0).await?;
    mouse(tab, "mousePressed", at, 1, 1).await?;
    for i in 1..=6_i32 {
        let k = f64::from(i) / 6.0;
        mouse(tab, "mouseMoved", (at.0 + dx * k, at.1 + dy * k), 1, 0).await?;
        sleep(30).await;
    }
    mouse(tab, "mouseReleased", (at.0 + dx, at.1 + dy), 0, 1).await
}

/// 双击：按下 / 松开两次，第二次连击数 2；`slide` 是第二下按住后两轴各移的距离（0 = 原地）。
async fn double_click(tab: &Tab, at: (f64, f64), slide: f64) -> R<()> {
    mouse(tab, "mouseMoved", at, 0, 0).await?;
    mouse(tab, "mousePressed", at, 1, 1).await?;
    mouse(tab, "mouseReleased", at, 0, 1).await?;
    mouse(tab, "mousePressed", at, 1, 2).await?;
    let end = (at.0 + slide, at.1 + slide);
    if slide != 0.0 {
        mouse(tab, "mouseMoved", end, 1, 0).await?;
    }
    mouse(tab, "mouseReleased", end, 0, 2).await
}

/// 等回显落定再量一次。
async fn settled(tab: &Tab) -> R<Value> {
    sleep(STEP_GAP_MS).await;
    raf_settle(tab, 100).await?;
    tab.eval(PROBE_JS).await
}

fn at_handle(probe: &Value) -> (f64, f64) {
    (probe.prop("x").num(), probe.prop("y").num())
}

impl Smoke {
    /// 三选一舞台拖柄双击复位：见模块头。
    pub(super) async fn overlay_arena_reset(&self) -> R<Outcome> {
        let res = self
            .with_wasm_overlay_opts(jobj! {}, Vec::new(), false, async |tab: &Tab| {
                tab.eval(SETUP_JS).await?;
                raf_settle(tab, 300).await?;
                let boot = tab.eval(PROBE_JS).await?;
                if !boot.prop("shown").truthy() {
                    return Ok(jobj! { "boot" => boot });
                }
                let at = at_handle(&boot);
                drag(tab, at, DRAG_DX, DRAG_DY).await?;
                // 拖柄随舞台走了同样的位移；不再量，免得拖慢到守卫窗口之外
                double_click(tab, (at.0 + DRAG_DX, at.1 + DRAG_DY), 0.0).await?;
                let dragged = settled(tab).await?;
                double_click(tab, at_handle(&dragged), SLIDE_PX).await?;
                let slid = settled(tab).await?;
                double_click(tab, at_handle(&slid), 0.0).await?;
                let reset = settled(tab).await?;
                let saved = tab
                    .eval("window.__HM_MOCK__.getState().settings.overlayPosArena")
                    .await?;
                let panics: Vec<Value> = tab
                    .logs()
                    .into_iter()
                    .filter(|l| l.contains("panicked at"))
                    .map(|l| json::js(l.chars().take(200).collect::<String>()))
                    .collect();
                Ok(jobj! {
                    "boot" => boot, "dragged" => dragged, "slid" => slid, "reset" => reset,
                    "saved" => saved, "panics" => Value::Array(panics),
                })
            })
            .await?;
        let bad = judge(&res);
        let mut detail = res;
        detail.set(
            "bad",
            Value::Array(bad.iter().map(|s| json::js(s.as_str())).collect()),
        );
        Ok(outcome(bad.is_empty(), detail, EXPECT))
    }
}

/// `step` 比 `prev` 多出来的 `set_setting` 补丁。
fn new_patches<'a>(res: &'a Value, prev: &str, step: &str) -> &'a [Value] {
    let from = res.at(&[prev, "patches"]).len();
    res.at(&[step, "patches"])
        .items()
        .get(from..)
        .unwrap_or(&[])
}

/// 一个只写 `overlayPosArena` 的拖动落点（两轴非负、带锚点）。
fn is_drag_patch(p: &Value) -> bool {
    let Some(kv) = p.as_obj() else {
        return false;
    };
    let pos = p.prop("overlayPosArena");
    kv.len() == 1
        && pos.prop("x").num() >= 0.0
        && pos.prop("y").num() >= 0.0
        && !pos.prop("anchor").is_nullish()
}

fn near(a: &Value, b: &Value) -> bool {
    ["left", "top"]
        .iter()
        .all(|k| (a.prop(k).num() - b.prop(k).num()).abs() <= NEAR_PX)
}

fn judge(res: &Value) -> Vec<String> {
    let boot = res.prop("boot");
    if !boot.prop("shown").truthy() {
        return vec![format!(
            "起页：三选一舞台或拖柄没挂出（场景不成立）：{}",
            boot.to_compact()
        )];
    }
    let mut bad = Vec::new();
    for (prev, step, tag) in [
        ("boot", "dragged", "拖动刚松手的双击"),
        ("dragged", "slid", "第二下有位移的双击"),
        ("slid", "reset", "原地双击"),
    ] {
        let fired = res.at(&[step, "dbl"]).num() - res.at(&[prev, "dbl"]).num();
        if fired != 1.0 {
            bad.push(format!(
                "{tag}：拖柄上应派发 1 次 dblclick，实为 {fired}（场景不成立）"
            ));
        }
    }
    for (prev, step, tag) in [
        ("boot", "dragged", "拖动刚松手的双击"),
        ("dragged", "slid", "第二下有位移的双击"),
    ] {
        let patches = new_patches(res, prev, step);
        if patches.len() != 1 || !is_drag_patch(&patches[0]) {
            bad.push(format!(
                "{tag}：应只有拖动那一个补丁（不复位），实为 {}",
                Value::Array(patches.to_vec()).to_compact()
            ));
        }
    }
    let dragged = res.prop("dragged");
    let moved = (dragged.prop("left").num() - boot.prop("left").num() - DRAG_DX).abs() <= NEAR_PX
        && (dragged.prop("top").num() - boot.prop("top").num() - DRAG_DY).abs() <= NEAR_PX;
    if !moved {
        bad.push(format!(
            "拖动刚松手的双击：舞台没停在拖到处（{} → {}，应移 {DRAG_DX} / {DRAG_DY}）",
            boot.to_compact(),
            dragged.to_compact()
        ));
    }
    let want = jobj! { "overlayPosArena" => jobj! { "x" => -1.0, "y" => -1.0 } };
    let patches = new_patches(res, "slid", "reset");
    if patches.len() != 1 || !patches[0].same(&want) {
        bad.push(format!(
            "原地双击：应只发一个 {{overlayPosArena: {{x: -1, y: -1}}}}，实为 {}",
            Value::Array(patches.to_vec()).to_compact()
        ));
    }
    let reset = res.prop("reset");
    if !near(reset, boot) {
        bad.push(format!(
            "原地双击：舞台没回到起页的缺省位置（起页 {} / {}，复位后 {} / {}）",
            boot.prop("left").to_compact(),
            boot.prop("top").to_compact(),
            reset.prop("left").to_compact(),
            reset.prop("top").to_compact()
        ));
    }
    if res.at(&["saved", "x"]).num() != -1.0 || res.at(&["saved", "y"]).num() != -1.0 {
        bad.push(format!(
            "原地双击：替身状态里的 overlayPosArena 不是复位哨兵：{}",
            res.prop("saved").to_compact()
        ));
    }
    if !res.prop("panics").items().is_empty() {
        bad.push(format!("页面 panic：{}", res.prop("panics").to_compact()));
    }
    bad
}
