//! 冒烟 `A10-W-29` 与 `A10-W-30` 的真 DOM 场景。
//! 是 [`super`]（wovl）的子模块，直接复用其私有的起页 / 推帧 / 稳定助手与真鼠标（CDP `Input.dispatchMouseEvent`）。
//!
//! - `A10-W-29`（hm-ui `tip.rs` 的 `hidden_unless_truncated` / `stash_native_title` /
//!   `hide_tip`）：卡名 `data-tip-overflow` 只在被省略号截断时出 tip；悬停期间摘掉原生 `title`，
//!   移开装回；普通 `data-tip` 照常出；双方底部计数徽章只出一份 `#hm-tip`，不再叠加 `#card-pop`
//!   文字浮窗；
//! - `A10-W-30`（hm-ui `overlay/phase.rs` 的 `locked_just_now` → `tools::collapse_floating_pops`、`overlay/hotkey.rs`
//!   的 toggle-lock → `CollapsePops`）：锁上那一帧收起图例 / 工具弹层 / 钉住的大图 / 自绘 tip `#hm-tip`；锁定热键当场
//!   收起钉住的大图与自绘 tip；未翻转的帧不收（大图、tip 各一条反例）。
//!
//! 起页同 wovl 各场景（回放夹具第 0 帧 + 中文词典）；本组探针 `PG_JS` 排在替身与 `__hmPush` 之后。

use super::{crash_logs, frames_init, mouse, outcome, push_frame, raf_settle, strs};
use crate::browser::{sleep, Tab, R};
use crate::jobj;
use crate::json::{self, JsExt};
use crate::smoke::checks::Outcome;
use crate::smoke::Smoke;
use serde_json::Value;

/// 短名：出厂面板宽下不截断。
const SHORT: &str = "火球术";
/// 长名：「炎术士弗林·烈焰吞噬者」在 280px 出厂面板宽、无头 Linux 的 CJK 回落字体下约 11 字宽，
/// 与名字栏可用宽相差无几，可能恰好不截断；后面接一段把它拉到约 20 字，确保截断（仍先断言 `scrollWidth > clientWidth`）。
const LONG: &str = "炎术士弗林·烈焰吞噬者·灰烬之王拉格纳罗斯";
/// 悬停后等多久再判（> tip.rs `SHOW_DELAY_MS` = 350，多留余量给 CDP 往返）。
const HOVER_MS: u64 = 600;
/// 等 tip / 钉住出现的上限。
const WAIT_MS: u64 = 3_000;
/// 推帧 / 点击 / 移动后的稳定（rAF 两拍 + 这么久）。
const STEP_MS: u64 = 250;
/// 构筑对局帧（同 wovl_lock 的 `GAME_FRAME`：对局中、未锁、卡组 / 对手面板都开）。
const GAME_FRAME: super::ReplayFrame = super::ReplayFrame::Grave;

/// 本组探针：
/// - `__pgNames(short, long)`：推帧把主牌库第 0 / 1 张改名；`__pgName(text)`：卡组面板主牌库行里卡名等于 `text` 的
///   `.name`（滚进视口）的中心点、中心命中、`scrollWidth` / `clientWidth`、`title` / `data-tip` / `data-tip-overflow`；
///   `__pgAt(sel)`：同上，按选择器取；
/// - `__pgTip()`：`#hm-tip` 显示（`!hidden` 且 `.show`）、`hidden` 属性与文本；
/// - `__pgBlank()`：面板 / 弹层 / 按钮 / 任何 tip 或大图锚点之外的一个点（移开用）；
/// - `__pgLock(on)`：推帧改 `clickThroughLocked`；`__pgPops()`：图例（`#card-pop` 文字模式）、`#deck-tools-pop`、
///   大图（`#card-pop` 非文字模式）与钉住态、`html[data-locked]`；
/// - `__pgRow()`：卡组面板正文里第一行中心命中自身的 `[data-card-id]` 行，挂 id `hm-pg-row`（真点它钉住大图）；
/// - `__pgHotkey()`：替身发 `overlay-hotkey {action:"toggle-lock"}`（不推帧）。
const PG_JS: &str = r#"(() => {
  const shown = (el) => !!el && !el.hidden && !el.classList.contains('hidden') && el.getClientRects().length > 0;
  const measure = (n) => {
    if (!n) return null;
    n.scrollIntoView({ block: 'nearest' });
    const r = n.getBoundingClientRect();
    const x = r.left + r.width / 2;
    const y = r.top + r.height / 2;
    const hit = document.elementFromPoint(x, y);
    return { x, y, hit: !!hit && n.contains(hit), sw: n.scrollWidth, cw: n.clientWidth,
      title: n.getAttribute('title'), tip: n.getAttribute('data-tip'),
      overflow: n.hasAttribute('data-tip-overflow') };
  };
  window.__pgNames = (short, long) => window.__hmPush((s) => ({ ...s,
    deck: { ...s.deck, cards: (s.deck.cards || []).map((c, i) =>
      (i === 0 ? { ...c, name: short } : i === 1 ? { ...c, name: long } : c)) } }));
  window.__pgName = (text) => measure([...document.querySelectorAll('#deck-panel [data-deck-main] .name')]
    .find((n) => (n.textContent || '').trim() === text) || null);
  window.__pgAt = (sel) => measure(document.querySelector(sel));
  window.__pgTip = () => {
    const t = document.getElementById('hm-tip');
    return { shown: !!t && !t.hidden && t.classList.contains('show'), hidden: !t || t.hidden,
      text: t ? (t.textContent || '').trim() : null };
  };
  const AVOID = '.panel, .tools-pop, .panel-tools, #card-pop, #hm-tip, button, [role=button], '
    + '[data-tip], [data-tip-kv], [data-tip-legend], [data-tip-title], [data-card-id], [data-possible-pool]';
  window.__pgBlank = () => {
    const cands = [[960, 1000], [960, 80], [40, 1040], [1880, 1040], [960, 540], [640, 540], [1280, 540]];
    for (const [x, y] of cands) {
      const el = document.elementFromPoint(x, y);
      if (!el || !el.closest(AVOID)) return { x, y, hit: el ? el.tagName : null };
    }
    return null;
  };
  window.__pgLock = (on) => window.__hmPush((s) => ({ ...s, settings: { ...s.settings, clickThroughLocked: on } }));
  window.__pgPops = () => {
    const pop = document.getElementById('card-pop');
    const popOn = shown(pop);
    const text = popOn && pop.classList.contains('text-mode');
    return {
      legend: text,
      tools: shown(document.getElementById('deck-tools-pop')),
      zoom: popOn && !text,
      pinned: popOn && !text && pop.classList.contains('is-pinned'),
      locked: document.documentElement.getAttribute('data-locked'),
    };
  };
  window.__pgRow = () => {
    const old = document.getElementById('hm-pg-row');
    if (old) old.removeAttribute('id');
    for (const row of document.querySelectorAll('#deck-body [data-card-id]')) {
      row.scrollIntoView({ block: 'nearest' });
      const r = row.getBoundingClientRect();
      if (r.width < 4 || r.height < 4) continue;
      const hit = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2);
      if (hit && row.contains(hit) && hit.closest('[data-card-id]') === row) {
        row.id = 'hm-pg-row';
        return { card: row.getAttribute('data-card-id') };
      }
    }
    return null;
  };
  window.__pgHotkey = () => { window.__HM_MOCK__.emit('overlay-hotkey', { action: 'toggle-lock' }); return true; };
  window.__pgEsc = () => window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }));
})();"#;

fn js_str(s: &str) -> String {
    json::js(s).to_compact()
}

/// 真鼠标移到探针给的点（`{x, y}`）。
async fn move_to(tab: &Tab, p: &Value) -> R<()> {
    mouse(tab, "mouseMoved", p.prop("x").num(), p.prop("y").num(), 0).await
}

/// 悬停探针给的点 → 等 tip（`want_tip`）或干等 [`HOVER_MS`] → `{ waited, tip, node }`（`node` 按 `probe` 重量）。
async fn hover_step(tab: &Tab, at: &Value, probe: &str, want_tip: bool) -> R<Value> {
    move_to(tab, at).await?;
    let waited = if want_tip {
        tab.wait_for("window.__pgTip().shown", WAIT_MS)
            .await
            .is_ok()
    } else {
        sleep(HOVER_MS).await;
        true
    };
    Ok(jobj! {
        "waited" => waited,
        "tip" => tab.eval("window.__pgTip()").await?,
        "node" => tab.eval(probe).await?,
    })
}

/// 移到空白处、稳定后 → `{ tip, node }`。
async fn leave_step(tab: &Tab, blank: &Value, probe: &str) -> R<Value> {
    move_to(tab, blank).await?;
    raf_settle(tab, STEP_MS).await?;
    Ok(jobj! {
        "tip" => tab.eval("window.__pgTip()").await?,
        "node" => tab.eval(probe).await?,
    })
}

/// 页内执行 `edit`（推帧 / 发事件），稳定后量 `__pgPops()`。
async fn pops_after(tab: &Tab, edit: &str) -> R<Value> {
    tab.eval(edit).await?;
    raf_settle(tab, STEP_MS).await?;
    tab.eval("window.__pgPops()").await
}

/// 页内执行 `edit`，稳定后量 `{ pops: __pgPops(), tip: __pgTip() }`。不量卡名：`__pgName` 会 `scrollIntoView`，真滚了
/// 就触发 tip 的 scroll 收起，混淆归因。
async fn tip_after(tab: &Tab, edit: &str) -> R<Value> {
    tab.eval(edit).await?;
    raf_settle(tab, STEP_MS).await?;
    Ok(jobj! {
        "pops" => tab.eval("window.__pgPops()").await?,
        "tip" => tab.eval("window.__pgTip()").await?,
    })
}

/// 自绘 tip 一步：移开、推解锁帧，再真鼠标悬停被截断的长名 [`LONG`]（`data-tip-overflow`，锁定后仍在、不随
/// `.panel-tools` 一起 `display: none`，tip 不会因锚点消失而收）等 `#hm-tip` 出来。返回 `{ unlocked, before, hover }`；
/// 长名没截断 / 中心被遮时不悬停（`hover` 缺省，判场景不成立）。
async fn tip_shown(tab: &Tab, blank: &Value) -> R<Value> {
    move_to(tab, blank).await?;
    let mut step = jobj! { "unlocked" => pops_after(tab, "window.__pgLock(false)").await? };
    let probe = format!("window.__pgName({})", js_str(LONG));
    let before = tab.eval(&probe).await?;
    step.set("before", &before);
    if before.prop("hit").truthy() && before.prop("sw").num() > before.prop("cw").num() {
        step.set("hover", hover_step(tab, &before, &probe, true).await?);
    }
    Ok(step)
}

/// 真点卡组面板一行（[`Tab::click`]）→ 等 `#card-pop.is-pinned`。返回 `{ row, pinned }`（找不到行时 `row` 为 null）。
async fn pin_row(tab: &Tab) -> R<Value> {
    let row = tab.eval("window.__pgRow()").await?;
    if row.is_nullish() {
        return Ok(jobj! { "row" => row, "pinned" => false });
    }
    tab.click("#hm-pg-row", true).await?;
    let pinned = tab
        .wait_for("window.__pgPops().pinned", WAIT_MS)
        .await
        .is_ok();
    Ok(jobj! { "row" => row, "pinned" => pinned })
}

/// 一轮怎么打开浮层。
#[derive(Clone, Copy)]
enum Open {
    Tool(&'static str),
    Pin,
}

impl Smoke {
    /// `A10-W-29`（hm-ui `tip.rs`）：推帧把主牌库两行改成短名「火球术」与
    /// 长名 → 真鼠标悬停短名 600 ms：`#hm-tip` 不出、该 `.name` 的 `title` 被摘掉，移开后 `title` 装回原名；长名（先断言
    /// `scrollWidth > clientWidth`，否则判场景不成立）悬停出 tip、文本含完整卡名，移开 tip 收起、`title` 装回；对照：
    /// 没挂 `data-tip-overflow` 的工具条按钮 `#deck-tool-adjust` 照常出 tip、文本即其 `data-tip`；双方底部疲劳徽章
    /// 只出 `#hm-tip`，不同时打开 `#card-pop`，且移开后收起提示并装回原生 `title`。
    pub(in crate::smoke) async fn w29(&self) -> R<Outcome> {
        let init = vec![PG_JS.to_owned()];
        let res = self
            .with_wasm_overlay_opts(jobj! {}, init, false, async |tab: &Tab| {
                let mut out = jobj! {};
                tab.eval(&format!(
                    "window.__pgNames({}, {})",
                    js_str(SHORT),
                    js_str(LONG)
                ))
                .await?;
                raf_settle(tab, STEP_MS).await?;
                let blank = tab.eval("window.__pgBlank()").await?;
                out.set("blank", &blank);
                if blank.is_nullish() {
                    return Ok(out);
                }
                move_to(tab, &blank).await?;
                raf_settle(tab, STEP_MS).await?;
                for (key, name, want_tip) in [("short", SHORT, false), ("long", LONG, true)] {
                    let probe = format!("window.__pgName({})", js_str(name));
                    let before = tab.eval(&probe).await?;
                    let mut step = jobj! { "before" => &before };
                    if before.prop("hit").truthy() {
                        step.set("hover", hover_step(tab, &before, &probe, want_tip).await?);
                        step.set("left", leave_step(tab, &blank, &probe).await?);
                    }
                    out.set(key, step);
                }
                // 对照：工具条平时靠 `.panel:hover` 现形，先把指针放到卡组标题上再量按钮
                let title = tab.eval("window.__pgAt('#deck-title')").await?;
                if title.prop("hit").truthy() {
                    move_to(tab, &title).await?;
                    raf_settle(tab, STEP_MS).await?;
                }
                let probe = "window.__pgAt('#deck-tool-adjust')";
                let before = tab.eval(probe).await?;
                let mut ctrl = jobj! { "before" => &before };
                if before.prop("hit").truthy() {
                    ctrl.set("hover", hover_step(tab, &before, probe, true).await?);
                    ctrl.set("left", leave_step(tab, &blank, probe).await?);
                }
                out.set("ctrl", ctrl);
                // 底部计数说明只能出现一份：真实 mouseenter 不得再打开 #card-pop 文字模式。
                tab.eval(
                    r#"window.__hmPush(s => ({ ...s, counterBadges: ['mine', 'opp'].map(side => ({
                  id: 'fatigue', side, tone: 'resource', label: { raw: '疲劳' }, text: { raw: '1' },
                  tip: { raw: '疲劳 · 1 下次疲劳伤害（牌库抽空后逐次递增）' }, visible: true
                })) }))"#,
                )
                .await?;
                raf_settle(tab, STEP_MS).await?;
                let mut badges = Vec::new();
                for side in ["deck", "opp"] {
                    leave_step(tab, &blank, "window.__pgTip()").await?;
                    let probe =
                        format!("window.__pgAt('#{side}-counters [data-counter=\"fatigue\"]')");
                    let before = tab.eval(&probe).await?;
                    let mut step = jobj! { "side" => side, "before" => &before };
                    if before.prop("hit").truthy() {
                        step.set("hover", hover_step(tab, &before, &probe, true).await?);
                        sleep(HOVER_MS).await;
                        step.set("pops", tab.eval("window.__pgPops()").await?);
                        step.set("left", leave_step(tab, &blank, &probe).await?);
                    }
                    badges.push(step);
                }
                out.set("badges", Value::Array(badges));
                out.set("crash", strs(crash_logs(tab)));
                Ok(out)
            })
            .await?;
        let bad = judge_w29(&res);
        Ok(outcome(
            bad.is_empty(),
            jobj! { "steps" => res, "bad" => strs(bad) },
            "卡名 data-tip-overflow：短名不出 tip，长名显示完整卡名；工具条普通提示照常显示；两侧疲劳徽章仅显示 #hm-tip、不打开 #card-pop，悬停期间摘掉原生 title，移开后恢复并收起提示；无 panic / 未捕获异常",
        ))
    }

    /// `A10-W-30`（hm-ui `overlay/phase.rs` 锁定翻转 + `overlay/hotkey.rs`）：
    /// 推 [`GAME_FRAME`]（对局中、卡组 / 对手面板都开）→ 三轮，每轮先推解锁帧、指针移开，
    /// 再分别真点 `#deck-tool-legend` 开图例 /
    /// `#deck-tool-adjust` 开 `#deck-tools-pop` / 真点卡组一行钉住大图（`#card-pop.is-pinned`），推 `clickThroughLocked: true`
    /// 帧、等两帧：对应浮层收起；锁定热键：解锁、钉住大图后替身发 `overlay-hotkey {action:"toggle-lock"}`、不推帧：大图
    /// 当场收起（`html[data-locked]` 仍 false）；反例：再钉住、推一帧仍 `clickThroughLocked: false`：大图仍钉住显示；
    /// 接着派发 Escape keydown：钉住的大图收起（独立面板窗可获焦时的路径）。
    /// 自绘 tip（`collapse_floating_pops` 的 `tip::hide_tip`）：推帧把主牌库第 1 张改成长名 [`LONG`]，解锁后真鼠标悬停
    /// 它等 `#hm-tip` 出来 → 反例：推一帧仍未锁，tip 仍显示 → 推锁定帧：tip 收起；再解锁、悬停出 tip，替身发锁定热键
    /// （不推帧、`data-locked` 仍 false）：tip 当场收起。指针全程停在卡名上，tip 收起只能来自收起浮层。
    pub(in crate::smoke) async fn w30(&self) -> R<Outcome> {
        let init = vec![frames_init(&self.repo, &[GAME_FRAME])?, PG_JS.to_owned()];
        let res = self
            .with_wasm_overlay_opts(jobj! {}, init, false, async |tab: &Tab| {
                let mut out = jobj! {};
                push_frame(tab, GAME_FRAME).await?;
                tab.wait_for(
                    "!!document.querySelector('#deck-body [data-card-id]')",
                    5_000,
                )
                .await
                .map_err(|e| {
                    format!(
                        "{e}（{GAME_FRAME} 场景卡组面板没挂出牌行：{:?}）",
                        tab.logs()
                    )
                })?;
                raf_settle(tab, STEP_MS).await?;
                let blank = tab.eval("window.__pgBlank()").await?;
                out.set("blank", &blank);
                if blank.is_nullish() {
                    return Ok(out);
                }
                let rounds = [
                    ("legend", Open::Tool("#deck-tool-legend")),
                    ("tools", Open::Tool("#deck-tool-adjust")),
                    ("pin", Open::Pin),
                ];
                for (key, open) in rounds {
                    // 先移开再解锁：解锁后指针若还停在上一轮点过的行上，悬停 250 ms 会自己弹出未钉住的大图
                    move_to(tab, &blank).await?;
                    let mut round =
                        jobj! { "unlocked" => pops_after(tab, "window.__pgLock(false)").await? };
                    match open {
                        Open::Tool(sel) => tab.click(sel, true).await?,
                        Open::Pin => round.set("pin", pin_row(tab).await?),
                    }
                    raf_settle(tab, STEP_MS).await?;
                    round.set("open", tab.eval("window.__pgPops()").await?);
                    round.set("locked", pops_after(tab, "window.__pgLock(true)").await?);
                    out.set(key, round);
                }
                // 自绘 tip：改名出长名 → 悬停出 tip → 不翻转的帧不收 → 锁定翻转那一帧收
                tab.eval(&format!(
                    "window.__pgNames({}, {})",
                    js_str(SHORT),
                    js_str(LONG)
                ))
                .await?;
                raf_settle(tab, STEP_MS).await?;
                let mut tip = tip_shown(tab, &blank).await?;
                if tip.at(&["hover", "tip", "shown"]).truthy() {
                    tip.set("flat", tip_after(tab, "window.__pgLock(false)").await?);
                    tip.set("locked", tip_after(tab, "window.__pgLock(true)").await?);
                }
                out.set("tip", tip);
                // 自绘 tip × 锁定热键：解锁、再悬停出 tip，只发热键不推帧
                let mut tip_hotkey = tip_shown(tab, &blank).await?;
                if tip_hotkey.at(&["hover", "tip", "shown"]).truthy() {
                    tip_hotkey.set("after", tip_after(tab, "window.__pgHotkey()").await?);
                }
                out.set("tipHotkey", tip_hotkey);
                // 锁定热键：解锁、钉住后只发热键，不推帧
                move_to(tab, &blank).await?;
                let mut hotkey =
                    jobj! { "unlocked" => pops_after(tab, "window.__pgLock(false)").await? };
                hotkey.set("pin", pin_row(tab).await?);
                hotkey.set("open", tab.eval("window.__pgPops()").await?);
                hotkey.set("after", pops_after(tab, "window.__pgHotkey()").await?);
                out.set("hotkey", hotkey);
                // 反例：未翻转的帧（仍 false）不收
                move_to(tab, &blank).await?;
                raf_settle(tab, STEP_MS).await?;
                let mut same = jobj! { "pin" => pin_row(tab).await? };
                same.set("open", tab.eval("window.__pgPops()").await?);
                same.set("after", pops_after(tab, "window.__pgLock(false)").await?);
                // 仍钉住着按 Esc（独立面板窗可获焦时的路径）→ 大图收起
                same.set("esc", pops_after(tab, "window.__pgEsc()").await?);
                out.set("noFlip", same);
                out.set("crash", strs(crash_logs(tab)));
                Ok(out)
            })
            .await?;
        let bad = judge_w30(&res);
        Ok(outcome(
            bad.is_empty(),
            jobj! { "steps" => res, "bad" => strs(bad) },
            "三轮（图例 / 工具弹层 #deck-tools-pop / 钉住的大图 #card-pop.is-pinned）各自打开后推锁定帧，对应浮层收起；自绘 tip：悬停截断长名出 #hm-tip，推一帧仍未锁 tip 仍显示，推锁定帧 tip 收起；再解锁悬停出 tip 后发锁定热键（不推帧），tip 当场收起、data-locked 仍 false；解锁钉住大图后替身发 overlay-hotkey toggle-lock（不推帧），大图当场收起、data-locked 仍 false；反例：钉住后推一帧仍未锁，大图仍钉住显示；随后派发 Escape keydown，钉住的大图收起；无 panic / 未捕获异常",
        ))
    }
}

fn check(bad: &mut Vec<String>, ok: bool, msg: impl FnOnce() -> String) {
    if !ok {
        bad.push(msg());
    }
}

fn crash_bad(bad: &mut Vec<String>, res: &Value) {
    let crash = res.prop("crash");
    check(bad, crash.items().is_empty(), || {
        format!("页面有 panic / 未捕获异常：{}", crash.to_compact())
    });
}

/// 悬停期间锚点还在、且原生 `title` 已被摘掉（节点找不到不算摘掉）。
fn title_stashed(hover: &Value) -> bool {
    !hover.prop("node").is_nullish() && hover.at(&["node", "title"]).is_nullish()
}

fn judge_w29(res: &Value) -> Vec<String> {
    let mut bad = Vec::new();
    if res.prop("blank").is_nullish() {
        bad.push("找不到面板 / 锚点之外的空白点（场景不成立）".to_owned());
        return bad;
    }
    for (key, name) in [("short", SHORT), ("long", LONG)] {
        judge_name(&mut bad, res.prop(key), key, name);
    }
    judge_ctrl(&mut bad, res.prop("ctrl"));
    for step in res.prop("badges").items() {
        let want = step.at(&["before", "tip"]).as_str().unwrap_or_default();
        let hover = step.prop("hover");
        let left = step.prop("left");
        check(
            &mut bad,
            step.at(&["before", "hit"]).truthy()
                && !want.is_empty()
                && hover.at(&["tip", "shown"]).truthy()
                && hover.at(&["tip", "text"]).as_str() == Some(want)
                && title_stashed(hover)
                && !step.at(&["pops", "legend"]).truthy()
                && !step.at(&["pops", "zoom"]).truthy()
                && !left.at(&["tip", "shown"]).truthy()
                && left.at(&["node", "title"]).as_str() == Some(want),
            || format!("底部疲劳徽章提示重复或显隐异常：{}", step.to_compact()),
        );
    }
    check(&mut bad, res.prop("badges").items().len() == 2, || {
        "底部提示回归场景未覆盖双方徽章".to_owned()
    });
    crash_bad(&mut bad, res);
    bad
}

/// 一个卡名（短 / 长）的悬停前、悬停中、移开后。
fn judge_name(bad: &mut Vec<String>, step: &Value, key: &str, name: &str) {
    let before = step.prop("before");
    if !before.prop("hit").truthy() {
        bad.push(format!(
            "{key}：卡组面板主牌库行里找不到卡名「{name}」的 .name，或中心点被遮（场景不成立）：{}",
            before.to_compact()
        ));
        return;
    }
    let (sw, cw) = (before.prop("sw").num(), before.prop("cw").num());
    check(bad, before.prop("overflow").truthy(), || {
        format!(
            "{key}：.name 没挂 data-tip-overflow：{}",
            before.to_compact()
        )
    });
    check(bad, before.prop("title").as_str() == Some(name), || {
        format!(
            "{key}：悬停前 .name 的 title 应为「{name}」：{}",
            before.to_compact()
        )
    });
    let hover = step.prop("hover");
    let left = step.prop("left");
    if key == "short" {
        check(bad, sw <= cw, || {
            format!("short：短名竟被截断（scrollWidth {sw} > clientWidth {cw}，场景不成立）")
        });
        check(bad, !hover.at(&["tip", "shown"]).truthy(), || {
            format!(
                "short：未截断的卡名悬停 600 ms 出了 #hm-tip（data-tip-overflow 没拦住）：{}",
                hover.to_compact()
            )
        });
        check(bad, title_stashed(hover), || {
            format!(
                "short：悬停期间 .name 仍挂着原生 title（系统气泡会顶上来）：{}",
                hover.to_compact()
            )
        });
    } else {
        if sw <= cw {
            bad.push(format!(
                "long：长名没被省略号截断（scrollWidth {sw} <= clientWidth {cw}，场景不成立）"
            ));
            return;
        }
        let text = hover.at(&["tip", "text"]).as_str().unwrap_or_default();
        check(
            bad,
            hover.prop("waited").truthy() && hover.at(&["tip", "shown"]).truthy(),
            || {
                format!(
                    "long：截断的卡名悬停后 #hm-tip 没出：{}",
                    hover.to_compact()
                )
            },
        );
        check(bad, text.contains(name), || {
            format!("long：tip 文本「{text}」不含完整卡名「{name}」")
        });
        check(bad, title_stashed(hover), || {
            format!(
                "long：tip 显示期间 .name 仍挂着原生 title：{}",
                hover.to_compact()
            )
        });
        check(bad, !left.at(&["tip", "shown"]).truthy(), || {
            format!("long：移开后 #hm-tip 没收起：{}", left.to_compact())
        });
    }
    check(
        bad,
        left.at(&["node", "title"]).as_str() == Some(name),
        || {
            format!(
                "{key}：移开后 .name 的 title 没装回「{name}」：{}",
                left.to_compact()
            )
        },
    );
}

/// 对照：普通 `data-tip` 节点（工具条按钮）照常出 tip。
fn judge_ctrl(bad: &mut Vec<String>, ctrl: &Value) {
    let before = ctrl.prop("before");
    if before.prop("hit").truthy() {
        let want = before.prop("tip").as_str().unwrap_or_default();
        let hover = ctrl.prop("hover");
        let text = hover.at(&["tip", "text"]).as_str().unwrap_or_default();
        check(
            bad,
            !before.prop("overflow").truthy() && !want.is_empty(),
            || {
                format!(
                "ctrl：#deck-tool-adjust 应是没挂 data-tip-overflow 的普通 data-tip 节点（场景不成立）：{}",
                before.to_compact()
            )
            },
        );
        check(
            bad,
            hover.prop("waited").truthy()
                && hover.at(&["tip", "shown"]).truthy()
                && text.contains(want),
            || {
                format!(
                    "ctrl：普通 data-tip 节点悬停后应出 tip「{want}」：{}",
                    hover.to_compact()
                )
            },
        );
    } else {
        bad.push(format!(
            "ctrl：悬停卡组标题后 #deck-tool-adjust 仍不可命中（场景不成立）：{}",
            before.to_compact()
        ));
    }
}

fn judge_w30(res: &Value) -> Vec<String> {
    let mut bad = Vec::new();
    if res.prop("blank").is_nullish() {
        bad.push("找不到面板 / 锚点之外的空白点（场景不成立）".to_owned());
        return bad;
    }
    for (key, field, what) in [
        ("legend", "legend", "图例"),
        ("tools", "tools", "#deck-tools-pop"),
        ("pin", "pinned", "钉住的大图"),
    ] {
        let round = res.prop(key);
        let open = round.prop("open");
        let locked = round.prop("locked");
        check(
            &mut bad,
            round.at(&["unlocked", "locked"]).as_str() == Some("false"),
            || {
                format!(
                    "{key}：推解锁帧后 html[data-locked] 不是 false：{}",
                    round.to_compact()
                )
            },
        );
        if !open.prop(field).truthy() {
            bad.push(format!(
                "{key}：解锁后没能打开{what}（场景不成立）：{}",
                round.to_compact()
            ));
            continue;
        }
        check(
            &mut bad,
            locked.prop("locked").as_str() == Some("true"),
            || {
                format!(
                    "{key}：推锁定帧后 html[data-locked] 不是 true：{}",
                    locked.to_compact()
                )
            },
        );
        check(&mut bad, !locked.prop(field).truthy(), || {
            format!("{key}：锁定翻转那一帧{what}没收起：{}", locked.to_compact())
        });
        if key == "pin" {
            check(&mut bad, !locked.prop("zoom").truthy(), || {
                format!(
                    "pin：锁定后大图仍显示（只摘了钉住态）：{}",
                    locked.to_compact()
                )
            });
        }
    }
    judge_w30_tip(&mut bad, res.prop("tip"), res.prop("tipHotkey"));
    let hotkey = res.prop("hotkey");
    if hotkey.at(&["open", "pinned"]).truthy() {
        let after = hotkey.prop("after");
        check(
            &mut bad,
            !after.prop("zoom").truthy() && !after.prop("pinned").truthy(),
            || {
                format!(
                    "hotkey：发 toggle-lock 热键后钉住的大图没当场收起：{}",
                    after.to_compact()
                )
            },
        );
        check(
            &mut bad,
            after.prop("locked").as_str() == Some("false"),
            || {
                format!(
                    "hotkey：热键后 html[data-locked] 应仍为 false（没推帧，收起只能来自热键）：{}",
                    after.to_compact()
                )
            },
        );
    } else {
        bad.push(format!(
            "hotkey：解锁后没能钉住大图（场景不成立）：{}",
            hotkey.to_compact()
        ));
    }
    let same = res.prop("noFlip");
    if same.at(&["open", "pinned"]).truthy() {
        check(&mut bad, same.at(&["after", "pinned"]).truthy(), || {
            format!(
                "noFlip：推一帧仍未锁（没翻转）后钉住的大图被收起了：{}",
                same.prop("after").to_compact()
            )
        });
        let esc = same.prop("esc");
        check(
            &mut bad,
            !esc.prop("zoom").truthy() && !esc.prop("pinned").truthy(),
            || {
                format!(
                    "noFlip：钉住后按 Esc 大图没收起（O37）：{}",
                    esc.to_compact()
                )
            },
        );
    } else {
        bad.push(format!(
            "noFlip：没能再次钉住大图（场景不成立）：{}",
            same.to_compact()
        ));
    }
    crash_bad(&mut bad, res);
    bad
}

/// 自绘 tip 能显示（[`tip_shown`] 的一步）：解锁帧生效、长名截断且可命中、悬停后 `#hm-tip` 出来；否则判场景不成立。
fn tip_step_ok(bad: &mut Vec<String>, key: &str, step: &Value) -> bool {
    check(
        bad,
        step.at(&["unlocked", "locked"]).as_str() == Some("false"),
        || {
            format!(
                "{key}：推解锁帧后 html[data-locked] 不是 false：{}",
                step.prop("unlocked").to_compact()
            )
        },
    );
    let before = step.prop("before");
    if !before.prop("hit").truthy() || before.prop("sw").num() <= before.prop("cw").num() {
        bad.push(format!(
            "{key}：卡组面板主牌库行里找不到被截断且可命中的长名「{LONG}」（场景不成立）：{}",
            before.to_compact()
        ));
        return false;
    }
    let hover = step.prop("hover");
    if !(hover.prop("waited").truthy() && hover.at(&["tip", "shown"]).truthy()) {
        bad.push(format!(
            "{key}：解锁后悬停截断的长名没出 #hm-tip（场景不成立）：{}",
            hover.to_compact()
        ));
        return false;
    }
    true
}

/// `#hm-tip` 已收起：不显示且挂着 `hidden`。
fn tip_gone(tip: &Value) -> bool {
    !tip.prop("shown").truthy() && tip.prop("hidden").truthy()
}

/// 自绘 tip：未翻转的帧不收（反例）、锁定翻转那一帧收、锁定热键（不推帧）当场收。
fn judge_w30_tip(bad: &mut Vec<String>, tip: &Value, hotkey: &Value) {
    if tip_step_ok(bad, "tip", tip) {
        let flat = tip.prop("flat");
        check(bad, flat.at(&["tip", "shown"]).truthy(), || {
            format!(
                "tip：推一帧仍未锁（没翻转）后自绘 tip 被收起了（反例不成立，锁定那一步的收起无从归因）：{}",
                flat.to_compact()
            )
        });
        let locked = tip.prop("locked");
        check(
            bad,
            locked.at(&["pops", "locked"]).as_str() == Some("true"),
            || {
                format!(
                    "tip：推锁定帧后 html[data-locked] 不是 true：{}",
                    locked.to_compact()
                )
            },
        );
        check(bad, tip_gone(locked.prop("tip")), || {
            format!(
                "tip：锁定翻转那一帧自绘 tip #hm-tip 没收起：{}",
                locked.to_compact()
            )
        });
    }
    if tip_step_ok(bad, "tipHotkey", hotkey) {
        let after = hotkey.prop("after");
        check(bad, tip_gone(after.prop("tip")), || {
            format!(
                "tipHotkey：发 toggle-lock 热键后自绘 tip #hm-tip 没当场收起：{}",
                after.to_compact()
            )
        });
        check(
            bad,
            after.at(&["pops", "locked"]).as_str() == Some("false"),
            || {
                format!(
                    "tipHotkey：热键后 html[data-locked] 应仍为 false（没推帧，收起只能来自热键）：{}",
                    after.to_compact()
                )
            },
        );
    }
}
