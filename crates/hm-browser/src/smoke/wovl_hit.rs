//! A10 W-hit（hb-hit-panic，A10-W-25 ~ 28）：WASM 悬浮层（`overlay.html`）的命中矩形上报（hm-ui `overlay/hit.rs`）与
//! panic 自动恢复（hm-ui `fatal.rs` W1）——真机清单 O01 / O02 / O04 / O25 / O30 / O32 里浏览器能复现的半段。宿主据矩形
//! 真把点击穿到游戏窗口、Windows 层叠 / DPI / WebView2 重建窗口这些只能真机验（见 hb-scenarios.md 的「未真机」）。
//!
//! 起页同 [`super::wovl`]（[`Smoke::with_wasm_overlay_opts`]：替身 [`super::MOCK_JS`]，`state` = 回放夹具第 0 帧 + 中文
//! 词典），另挂：
//! - [`HIT_JS`]：`__hmHitPush(edit)` 以最近一次下发的帧（含替身 `set_setting` 的回显）为底改帧再下发；`__hmHit()` 按
//!   hm-ui 的选择器（`geometry.rs` 现读，[`rect_selectors`]）量 DOM 矩形（`Math.round`、零尺寸跳过，同 hit.rs
//!   `rounded_rect`），与替身记下的最后一次 `overlay_set_ignore` 载荷比（`x,y,w,h` 串排序后比，节点表顺序不计）；
//!   `__hmReject(on)` 改替身 `overlay_set_ignore` 的回包（失败信封 = 宿主拒绝，hm-ui 按 `RESEND_BACKOFF_MS` 补排）。
//! - [`PANIC_JS`]（W-27 / 28）：每次起页在 sessionStorage 记起页次数与时刻；`__hmPanicNow()` 注入一次真 Rust panic。
//!
//! **panic 注入**：hm-ui 出货包没有测试钩子（feature `replay` 只带回放 / 测量件，也没有），这里不改生产代码，借 hit.rs
//! 的 RefCell 重入：`collect_rects` 在 `HIT.with_borrow` 里逐个调 `getBoundingClientRect`；包一层该方法，布防后量到
//! `.panel` 时同步派发 `resize`，hit.rs 的 `resize` 监听 `schedule()` 要 `HIT.with_borrow_mut` → `BorrowMutError`
//! panic，走 panic hook（`fatal::on_panic`）全套：空矩形穿透、藏内容、致命行、按退避排 `location.reload`。与真 panic
//! 的差别：事件派发吞掉内层 trap，外层帧在 panic 标记下继续跑到早退（真 panic 整栈 trap）。hit.rs 改了采样写法（不在
//! 借用里量矩形）这条路就会失效——场景会报「panic 没触发」，届时要一个正式钩子（见 hb-scenarios.md）。

use std::path::Path;
use std::time::{Duration, Instant};

use chromiumoxide::cdp::browser_protocol::input;
use serde_json::json;

use super::checks::Outcome;
use super::wovl::OVERLAY_PAGE_WASM;
use super::Smoke;
use crate::browser::{sleep, Ctx, Tab, R};
use crate::jobj;
use crate::json::J;

/// hm-ui 命中矩形选择器所在（`OVERLAY_IGNORE_CLOSEST_SEL` / `OVERLAY_RECT_SEL_LOCKED`）。
const GEOMETRY: &str = "crates/hm-ui/src/overlay/geometry.rs";
/// hm-ui `hit.rs` `RESEND_BACKOFF_MS`：被拒后第 n 次补排前的等待（毫秒）；项数即补排上限。
const RESEND_BACKOFF_MS: [f64; 3] = [50.0, 200.0, 800.0];
/// 补排间隔的容差：下限扣 `performance.now()` 取整，上限留 rAF 对齐与无头调度的余量。
const GAP_SLACK_LO: f64 = 3.0;
const GAP_SLACK_HI: f64 = 500.0;
/// 一轮退避走完（50 + 200 + 800 ms，各加一帧对齐）之后再留余量的等待。
const LADDER_WAIT_MS: u64 = 2_200;
/// hm-ui `fatal.rs` `OVERLAY_RELOAD_KEY`（悬浮层 panic 重载的账：统计窗内各次重载的 epoch ms，逗号分隔）。
const RELOAD_KEY: &str = "hmOverlayPanicReloads";
/// 自动重载的时刻容差上限（新文档起页晚于 `setTimeout` 到点的部分）。
const RELOAD_SLACK_MS: f64 = 3_000.0;
/// 悬浮层首帧挂出（同 wovl 起页的等待条件）。
const MOUNTED: &str = "!!document.querySelector('#mulligan-options .mulligan-card-stats')";
/// 卡组面板拖动位移（朝视口中线取号）。横向只挪 20 px：夹具在留牌期，hm-ui 落位要避让留牌评分格（layout.rs
/// `mulligan_avoid_rects`，TS `mulliganAvoidRects` 对等，有意为之）；原先横挪 160 px 压到评分格的横向范围，松手回显后
/// 面板被推到格下（y 168 → 280），判成「没停在拖到处」（10-10 编排者单跑定位）。
const DRAG_DX: f64 = 20.0;
const DRAG_DY: f64 = 60.0;

/// 推帧 / 量矩形 / 改替身回包的页内助手（见模块头）。`window.__HM_HIT_SEL__ = { full, locked }` 由驱动端先注入。
const HIT_JS: &str = r"(() => {
  let last = null;
  window.__TAURI__.event.listen('state', (e) => { last = e.payload; });
  window.__hmHitPush = (edit) => {
    const mock = window.__HM_MOCK__;
    const base = JSON.parse(JSON.stringify(last || mock.getState()));
    const next = edit(base) || base;
    next.seq = Math.max(base.seq || 0, mock.getState().seq || 0) + 1;
    mock.emit('state', next);
    return next.seq;
  };
  const panels = (on, keys) => window.__hmHitPush((s) => {
    const p = { ...s.overlay.panels };
    for (const k of keys) p[k] = on;
    return { ...s, overlay: { ...s.overlay, panels: p } };
  });
  window.__hmPanelsOn = (on) => panels(on, ['deck', 'opp']);
  window.__hmDeckOn = (on) => panels(on, ['deck']);
  window.__hmOppOn = (on) => panels(on, ['opp']);
  window.__hmLock = (on) => window.__hmHitPush((s) => ({ ...s, settings: { ...s.settings, clickThroughLocked: on } }));
  window.__hmReject = (on) => {
    const fail = window.__HM_SCENARIO__.fail;
    if (on) fail.overlay_set_ignore = { ok: false, error: 'mock-acl-denied' };
    else delete fail.overlay_set_ignore;
    return true;
  };
  const SEL = window.__HM_HIT_SEL__;
  const box = (r) => [Math.round(r.left), Math.round(r.top), Math.round(r.width), Math.round(r.height)];
  const rectsOf = (els) => els.map((el) => el.getBoundingClientRect())
    .filter((r) => r.width > 0 && r.height > 0).map(box);
  const keyOf = (rects) => rects.map((r) => r.join(',')).sort();
  window.__hmIgnoreCalls = (from) => (window.__HM_CALLS__ || [])
    .filter((c) => c.cmd === 'overlay_set_ignore').slice(from || 0)
    .map((c) => {
      const p = (c.args && c.args.payload) || {};
      return { t: c.t, ignore: p.ignore,
        rects: Array.isArray(p.rects) ? p.rects.map((r) => [r.x, r.y, r.w, r.h]) : null };
    });
  window.__hmHit = () => {
    const locked = document.documentElement.getAttribute('data-locked') === 'true';
    const dom = keyOf(rectsOf([...document.querySelectorAll(locked ? SEL.locked : SEL.full)]));
    const calls = window.__hmIgnoreCalls(0);
    const lastCall = calls.length ? calls[calls.length - 1] : null;
    const sent = lastCall && lastCall.rects ? keyOf(lastCall.rects) : null;
    const handles = keyOf(rectsOf([...document.querySelectorAll('.mulligan-handle, .ohm-handle, .arena-draft-handle')]));
    const deck = document.getElementById('deck-panel');
    let dupes = 0;
    for (let i = 1; i < calls.length; i += 1)
      if (calls[i].ignore === calls[i - 1].ignore
        && JSON.stringify(calls[i].rects) === JSON.stringify(calls[i - 1].rects)) dupes += 1;
    return { locked, n: calls.length, first: calls.length ? calls[0].ignore : null,
      ignore: lastCall ? lastCall.ignore : null,
      same: !!sent && JSON.stringify(sent) === JSON.stringify(dom), dom, sent,
      handles, handlesSent: sent ? handles.filter((h) => sent.includes(h)).length : 0,
      deck: deck && deck.getClientRects().length ? box(deck.getBoundingClientRect()) : null, dupes };
  };
  window.__hmGrip = () => {
    const panel = document.getElementById('deck-panel');
    const head = panel && panel.querySelector('.panel-header');
    if (!head) return null;
    const r = head.getBoundingClientRect();
    const y = r.top + r.height / 2;
    for (const x of [r.left + 8, r.left + 20, r.left + r.width / 3, r.left + r.width / 2]) {
      const hit = document.elementFromPoint(x, y);
      if (hit && hit.closest('.panel-header') === head && !hit.closest('.panel-tools'))
        return { x, y, midX: window.innerWidth / 2, midY: window.innerHeight / 2 };
    }
    return null;
  };
})();";

/// panic 注入与重载记账（见模块头）。`__hmFatal()`：致命行、藏没藏、重载账、起页次数、panic 后最后一次穿透上报、宿主日志。
const PANIC_JS: &str = r"(() => {
  try {
    const n = Number(sessionStorage.getItem('hmSmokeLoads') || 0) + 1;
    sessionStorage.setItem('hmSmokeLoads', String(n));
    const at = JSON.parse(sessionStorage.getItem('hmSmokeLoadAt') || '[]');
    at.push(Date.now());
    sessionStorage.setItem('hmSmokeLoadAt', JSON.stringify(at));
  } catch (_) {}
  const orig = Element.prototype.getBoundingClientRect;
  let armed = false;
  let busy = false;
  window.__hmKicks = 0;
  Element.prototype.getBoundingClientRect = function () {
    if (armed && !busy && !(window.event && window.event.type === 'resize') && this.matches('.panel')) {
      const fatal = document.getElementById('overlay-fatal');
      if (fatal && !fatal.classList.contains('hidden')) {
        armed = false;
      } else {
        busy = true;
        window.__hmKicks += 1;
        try { window.dispatchEvent(new Event('resize')); } finally { busy = false; }
      }
    }
    return orig.call(this);
  };
  window.__hmPanicNow = () => {
    armed = true;
    setTimeout(() => window.dispatchEvent(new Event('resize')), 0);
    return Date.now();
  };
  window.__hmFatal = () => {
    const el = document.getElementById('overlay-fatal');
    const others = [...document.body.children].filter((c) => c.id !== 'overlay-fatal');
    const othersShown = others.filter((c) => getComputedStyle(c).display !== 'none')
      .map((c) => c.id || c.tagName.toLowerCase());
    let ledger = null;
    try { ledger = sessionStorage.getItem('hmOverlayPanicReloads'); } catch (_) {}
    const calls = window.__HM_CALLS__ || [];
    const ign = calls.filter((c) => c.cmd === 'overlay_set_ignore');
    const lastIgnore = ign.length ? ((ign[ign.length - 1].args || {}).payload || null) : null;
    const errLogs = calls.filter((c) => c.cmd === 'renderer_log' && c.args && c.args.payload
      && c.args.payload.level === 'error').length;
    return { shown: !!el && !el.classList.contains('hidden') && !el.hidden,
      role: el ? el.getAttribute('role') : null, text: el ? el.textContent : null,
      others: others.length, othersShown, ledger,
      ledgerN: ledger ? ledger.split(',').filter((s) => s.trim() !== '').length : 0,
      loads: Number(sessionStorage.getItem('hmSmokeLoads') || 0), gen: window.__hmGen || null,
      kicks: window.__hmKicks, lastIgnore, errLogs };
  };
})();";

/// hm-ui 命中矩形选择器原文（整张白名单 / 锁定态去拖柄），从 `geometry.rs` 现读，免得与 hm-ui 漂移。
fn rect_selectors(repo: &Path) -> R<(String, String)> {
    let path = repo.join(GEOMETRY);
    let src = std::fs::read_to_string(&path).ctx(&format!("读 {}", path.display()))?;
    let pick = |name: &str| -> R<String> {
        let head = format!("const {name}: &str = \"");
        let start = src
            .find(&head)
            .ok_or_else(|| format!("{GEOMETRY} 里找不到 {name}"))?
            + head.len();
        let len = src[start..]
            .find('"')
            .ok_or_else(|| format!("{GEOMETRY} 的 {name} 没有收尾引号"))?;
        Ok(src[start..start + len].to_owned())
    };
    Ok((
        pick("OVERLAY_IGNORE_CLOSEST_SEL")?,
        pick("OVERLAY_RECT_SEL_LOCKED")?,
    ))
}

/// CDP 鼠标事件（同 wovl：`buttons` = 当前按下的键位掩码）。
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

/// rAF 两拍 + 短等。
async fn frames(tab: &Tab, ms: u64) -> R<()> {
    tab.eval(
        "new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true))))",
    )
    .await?;
    sleep(ms).await;
    Ok(())
}

/// 页内执行 `edit`（推帧等）→ 稳定 → `__hmHit()`。
async fn hit_step(tab: &Tab, edit: &str) -> R<J> {
    tab.eval(edit).await?;
    frames(tab, 300).await?;
    tab.eval("window.__hmHit()").await
}

/// 等页内表达式为真（每 50 ms 量一次，最多 `timeout_ms`）；页面重载途中 eval 报错（执行上下文换了）不算失败、接着等。
async fn wait_soft(tab: &Tab, expr: &str, timeout_ms: u64) -> bool {
    let start = Instant::now();
    loop {
        if tab.eval(expr).await.is_ok_and(|v| v.truthy()) {
            return true;
        }
        if start.elapsed() >= Duration::from_millis(timeout_ms) {
            return false;
        }
        sleep(50).await;
    }
}

/// eval 失败（页面正在重载等）收成 `{ error }`，判定里当缺项。
async fn probe(tab: &Tab, expr: &str) -> J {
    tab.eval(expr)
        .await
        .unwrap_or_else(|e| jobj! { "error" => e })
}

/// 致命行可见且文案含 `needle`。
fn fatal_says(needle: &str) -> String {
    format!(
        "(() => {{ const el = document.getElementById('overlay-fatal'); \
         return !!el && !el.classList.contains('hidden') && (el.textContent || '').includes({}); }})()",
        J::from(needle).to_compact()
    )
}

/// 页面日志里的 Rust panic（`console_error_panic_hook` 的 `panicked at …`），每条截前 200 字。
fn panic_logs(tab: &Tab) -> Vec<String> {
    tab.logs()
        .into_iter()
        .filter(|l| l.contains("panicked at"))
        .map(|l| l.chars().take(200).collect())
        .collect()
}

fn strs(v: Vec<String>) -> J {
    J::Arr(v.into_iter().map(J::from).collect())
}

fn outcome(bad: Vec<String>, detail: J, expect: &str) -> Outcome {
    let mut detail = detail;
    detail.set("bad", strs(bad.clone()));
    Outcome {
        pass: bad.is_empty(),
        detail,
        expect: J::from(expect),
    }
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() <= 3.0
}

impl Smoke {
    /// 开 WASM 悬浮层页（同 [`Self::with_wasm_overlay_opts`]，替身命令全按缺省回包），挂 [`HIT_JS`]；`panic_kit` 时另挂
    /// [`PANIC_JS`]。
    async fn with_hit_overlay<T>(
        &self,
        panic_kit: bool,
        f: impl AsyncFnOnce(&Tab) -> R<T>,
    ) -> R<T> {
        let (full, locked) = rect_selectors(&self.repo)?;
        let mut init = vec![
            format!(
                "window.__HM_HIT_SEL__ = {};",
                jobj! { "full" => full, "locked" => locked }.to_compact()
            ),
            HIT_JS.to_owned(),
        ];
        if panic_kit {
            init.push(PANIC_JS.to_owned());
        }
        self.with_wasm_overlay_opts(J::obj(), init, false, f).await
    }

    /// A10-W-25（O01 / O02 / O25 的上报半段，hit.rs 矩形上报）：宿主收下每次上报。起页（IR-F-01：首帧即发、无指针时
    /// `ignore = true`）→ 关两面板 → 再开 → 按住卡组面板标题栏拖 ±160 / ±60（拖动中量一次）→ 松手（替身回显）→ 锁定
    /// （`clickThroughLocked`）→ 解锁；每步替身最后收到的矩形 = DOM 按 hm-ui 选择器量的矩形（`Math.round`）。锁定态拖柄
    /// 不在上报里（D-8）、解锁后回来；再派发一次 `resize` 并推一帧原样内容，不多发；全程没有两次相邻的同内容上报。
    pub(super) async fn w25(&self) -> R<Outcome> {
        let res = self
            .with_hit_overlay(false, async |tab: &Tab| {
                let mut out = J::obj();
                out.set("boot", tab.eval("window.__hmHit()").await?);
                out.set("hidden", hit_step(tab, "window.__hmPanelsOn(false)").await?);
                out.set("shown", hit_step(tab, "window.__hmPanelsOn(true)").await?);
                drag_deck(tab, &mut out).await?;
                out.set("locked", hit_step(tab, "window.__hmLock(true)").await?);
                out.set("unlocked", hit_step(tab, "window.__hmLock(false)").await?);
                let before = tab.eval("window.__hmIgnoreCalls(0).length").await?;
                let after = hit_step(
                    tab,
                    "(window.dispatchEvent(new Event('resize')), window.__hmHitPush((s) => s))",
                )
                .await?;
                out.set("dedup", jobj! { "before" => before, "after" => after });
                out.set("panics", strs(panic_logs(tab)));
                Ok(out)
            })
            .await?;
        let mut bad = judge_rects(&res);
        judge_rect_moves(&mut bad, &res);
        Ok(outcome(
            bad,
            jobj! { "steps" => res },
            "首帧即发 ignore=true；关 / 开面板、拖动中、松手、锁定、解锁后，宿主最后收到的矩形 = DOM（hm-ui 选择器、Math.round）；锁定态拖柄不上报、解锁后回来；同内容不重发；无 panic",
        ))
    }

    /// A10-W-26（O02「该接没接」的宿主拒绝一路，hit.rs R15 / NEW-r15a-ovl-perf-1-04）：替身对 `overlay_set_ignore` 回失败
    /// 信封后关卡组面板 → 同一份内容共发 4 次（首发 + 补排 50 / 200 / 800 ms）、补排用尽后 1.5 s 内不再发；仍拒绝时内容
    /// 变了（开卡组面板）照常发新内容（不重发旧内容，次数 ≤ 4，当前口径是只发 1 次）；宿主恢复后改内容只发 1 次；成功一次
    /// 后再拒绝，补排从头再来（又是 4 次、50 / 200 / 800）。每段末尾最后一次上报 = DOM。
    pub(super) async fn w26(&self) -> R<Outcome> {
        let res = self
            .with_hit_overlay(false, async |tab: &Tab| {
                let mut out = J::obj();
                let steps = [
                    (
                        "reject1",
                        "window.__hmReject(true)",
                        "window.__hmDeckOn(false)",
                        LADDER_WAIT_MS,
                    ),
                    ("quiet", "true", "true", 1_500),
                    ("changed", "true", "window.__hmDeckOn(true)", LADDER_WAIT_MS),
                    (
                        "recovered",
                        "window.__hmReject(false)",
                        "window.__hmOppOn(false)",
                        600,
                    ),
                    (
                        "reject2",
                        "window.__hmReject(true)",
                        "window.__hmOppOn(true)",
                        LADDER_WAIT_MS,
                    ),
                ];
                for (name, host, edit, ms) in steps {
                    out.set(name, ladder_step(tab, host, edit, ms).await?);
                }
                out.set("panics", strs(panic_logs(tab)));
                Ok(out)
            })
            .await?;
        let bad = judge_reject(&res);
        Ok(outcome(
            bad,
            jobj! { "steps" => res },
            "被拒后同内容共发 4 次、间隔 ≥ 50 / 200 / 800 ms（各 +500 内），用尽后不再发；仍拒绝时内容变了照常发新内容（≤ 4 次）；宿主恢复后改内容只发 1 次；成功后再拒绝补排从头再来；每段最后一次上报 = DOM",
        ))
    }

    /// A10-W-27（O04 / O30 / O32 前两档，fatal.rs W1）：清空重载账 → 注入 panic → 重载前：`#overlay-fatal[role=alert]`
    /// 第二行「1 秒后重新载入」，body 下其余节点全藏，panic 后宿主最后收到的是 `ignore: true, rects: []`，落了 error 级宿主
    /// 日志，账记 1 次；约 1 s 后自动重载、首帧挂出 → 再注入：倒数 5 秒、账记 2 次、约 5 s 后重载 → 重载后悬浮层恢复（无致命行、
    /// 卡组面板在、首帧上报 = DOM）。页面日志里 `panicked at` 至少 2 条（注入的是真 Rust panic）。
    pub(super) async fn w27(&self) -> R<Outcome> {
        let res = self
            .with_hit_overlay(true, async |tab: &Tab| {
                tab.eval(&format!(
                    "(() => {{ sessionStorage.removeItem('{RELOAD_KEY}'); window.name = ''; window.__hmGen = 1; return true; }})()"
                ))
                .await?;
                let mut rows = Vec::new();
                for (gen, sec) in [(1_usize, 1_u64), (2, 5)] {
                    let row = panic_once(tab, gen, sec).await?;
                    let loaded = row.get("loaded").truthy();
                    rows.push(row);
                    if !loaded {
                        break;
                    }
                    frames(tab, 250).await?;
                    tab.eval(&format!("window.__hmGen = {}", gen + 1)).await?;
                }
                let restored = jobj! {
                    "fatal" => probe(tab, "window.__hmFatal()").await,
                    "hit" => probe(tab, "window.__hmHit()").await,
                };
                Ok(jobj! { "rows" => J::Arr(rows), "restored" => restored, "panics" => strs(panic_logs(tab)) })
            })
            .await?;
        let mut bad = Vec::new();
        for row in res.get("rows").items() {
            judge_reload_row(&mut bad, row);
        }
        if res.get("rows").len() < 2 {
            bad.push("没走完两次 panic → 重载".to_owned());
        }
        judge_restored(&mut bad, res.get("restored"));
        judge_panic_count(&mut bad, &res);
        Ok(outcome(
            bad,
            jobj! { "steps" => res },
            "每次 panic：致命行 role=alert、第二行「1 / 5 秒后重新载入」，其余节点全藏，最后一次穿透上报为 ignore=true + 空矩形，落 error 日志，账记 1 / 2 次；约 1 / 5 s 后自动重载（+3 s 内）；重载后无致命行、卡组面板在、上报 = DOM；panicked at ≥ 2 条",
        ))
    }

    /// A10-W-28（O32 第 3 / 4 次）：重载账预置 5 分钟内 2 次 → 注入 panic：倒数「30 秒后重新载入」、账记 3 次，6 s 内不重载
    /// （不是 1 / 5 s 档）→ 驱动端手动重开同一页（同窗口，sessionStorage 还在；等于 30 s 档到点）→ 再注入：致命行改写
    /// 「已停止自动恢复」、不再倒数，账不变，8.5 s 内不重载、致命行不收起（panic 常驻，运行期错误才 8 s 收起）、其余节点仍藏、
    /// 最后一次穿透上报仍是空矩形。
    pub(super) async fn w28(&self) -> R<Outcome> {
        let url = format!("{}/{OVERLAY_PAGE_WASM}", self.origin);
        let res = self
            .with_hit_overlay(true, async |tab: &Tab| {
                let mut out = J::obj();
                tab.eval(&format!(
                    "(() => {{ const now = Date.now(); \
                     sessionStorage.setItem('{RELOAD_KEY}', [now - 120000, now - 60000].join(',')); \
                     window.name = ''; window.__hmGen = 1; return true; }})()"
                ))
                .await?;
                out.set("third", panic_watch(tab, "30 秒后重新载入", 6_000).await?);
                tab.goto(&url).await?;
                let mounted = wait_soft(tab, MOUNTED, 15_000).await;
                frames(tab, 250).await?;
                tab.eval("window.__hmGen = 2").await?;
                let ledger = probe(tab, &format!("sessionStorage.getItem('{RELOAD_KEY}')")).await;
                out.set("reopened", jobj! { "mounted" => mounted, "ledger" => ledger });
                out.set("fourth", panic_watch(tab, "已停止自动恢复", 8_500).await?);
                out.set("panics", strs(panic_logs(tab)));
                Ok(out)
            })
            .await?;
        let mut bad = Vec::new();
        judge_third(&mut bad, &res);
        judge_fourth(&mut bad, &res);
        judge_panic_count(&mut bad, &res);
        Ok(outcome(
            bad,
            jobj! { "steps" => res },
            "第 3 次：「30 秒后重新载入」、账 3 次、6 s 内不重载；第 4 次：「已停止自动恢复」不倒数、账不变、8.5 s 内不重载且致命行不收起、其余节点仍藏、最后一次穿透上报为空矩形；panicked at ≥ 2 条",
        ))
    }
}

/// W-25 的拖动：卡组面板标题栏上可按的点（避开工具条）按住，分 6 步移到 (dx, dy)，拖动中量 `held`；松手等回显后量
/// `released`。
async fn drag_deck(tab: &Tab, out: &mut J) -> R<()> {
    let grip = tab.eval("window.__hmGrip()").await?;
    if grip.is_nullish() {
        out.set(
            "drag",
            jobj! { "error" => "卡组面板标题栏没挂出 / 找不到不在工具条上的可按点" },
        );
        return Ok(());
    }
    let (x, y) = (grip.get("x").num(), grip.get("y").num());
    let dx = if x < grip.get("midX").num() {
        DRAG_DX
    } else {
        -DRAG_DX
    };
    let dy = if y < grip.get("midY").num() {
        DRAG_DY
    } else {
        -DRAG_DY
    };
    mouse(tab, "mouseMoved", x, y, 0).await?;
    mouse(tab, "mousePressed", x, y, 1).await?;
    for i in 1..=6_i32 {
        let k = f64::from(i) / 6.0;
        mouse(tab, "mouseMoved", x + dx * k, y + dy * k, 1).await?;
        sleep(30).await;
    }
    frames(tab, 120).await?;
    out.set("held", tab.eval("window.__hmHit()").await?);
    mouse(tab, "mouseReleased", x + dx, y + dy, 0).await?;
    sleep(600).await;
    frames(tab, 100).await?;
    out.set("released", tab.eval("window.__hmHit()").await?);
    out.set("drag", jobj! { "x" => x, "y" => y, "dx" => dx, "dy" => dy });
    Ok(())
}

/// W-26 的一段：`host`（改替身回包）→ 记下已有上报数 → `edit`（改帧）→ 等 `ms` → 这段里的 `overlay_set_ignore` 与
/// `__hmHit()`（最后一次上报对 DOM）。
async fn ladder_step(tab: &Tab, host: &str, edit: &str, ms: u64) -> R<J> {
    tab.eval(host).await?;
    let from = tab.eval("window.__hmIgnoreCalls(0).length").await?.num();
    tab.eval(edit).await?;
    sleep(ms).await;
    let calls = tab.eval(&format!("window.__hmIgnoreCalls({from})")).await?;
    let hit = tab.eval("window.__hmHit()").await?;
    Ok(jobj! { "calls" => calls, "hit" => hit })
}

/// W-27：注入一次 panic，致命行写出 `sec` 秒倒数时量一次，再等第 `gen + 1` 次起页、首帧挂出；`delay` = 新页起页时刻 −
/// 注入时刻（ms，同一 `Date.now()` 时钟）。
async fn panic_once(tab: &Tab, gen: usize, sec: u64) -> R<J> {
    let t = tab.eval("window.__hmPanicNow()").await?.num();
    // 1 s 档要在重载前量到：等待上限压在倒数之内
    let painted = wait_soft(tab, &fatal_says(&format!("{sec} 秒后重新载入")), sec * 600).await;
    let fatal = probe(tab, "window.__hmFatal()").await;
    let loaded = wait_soft(
        tab,
        &format!(
            "Number(sessionStorage.getItem('hmSmokeLoads')) === {} && {MOUNTED}",
            gen + 1
        ),
        sec * 1000 + 8_000,
    )
    .await;
    let at = probe(
        tab,
        "JSON.parse(sessionStorage.getItem('hmSmokeLoadAt') || '[]')",
    )
    .await;
    let delay = at.idx(gen).num() - t;
    Ok(jobj! {
        "gen" => gen, "sec" => sec, "painted" => painted, "fatal" => fatal, "loaded" => loaded,
        "delay" => delay, "loadAt" => at,
    })
}

/// W-28：注入一次 panic，等致命行写出 `needle` 后量一次；再静等 `watch_ms` 量一次（`gen` 标记还在、起页次数不变 = 没重载）。
async fn panic_watch(tab: &Tab, needle: &str, watch_ms: u64) -> R<J> {
    tab.eval("window.__hmPanicNow()").await?;
    let painted = wait_soft(tab, &fatal_says(needle), 3_000).await;
    let fatal = probe(tab, "window.__hmFatal()").await;
    sleep(watch_ms).await;
    let later = probe(tab, "window.__hmFatal()").await;
    Ok(jobj! { "painted" => painted, "fatal" => fatal, "later" => later })
}

/* ───────── 判定 ───────── */

/// W-25：首帧、每步「上报 = DOM」、显隐与锁定的场景成立性、去重。
fn judge_rects(res: &J) -> Vec<String> {
    let mut bad = Vec::new();
    let boot = res.get("boot");
    if boot.get("n").num() < 1.0 || !matches!(boot.get("first"), J::Bool(true)) {
        bad.push(format!(
            "boot：首帧没向宿主发穿透（IR-F-01：无指针时首发 ignore=true）：n={}，first={}",
            boot.get("n").to_compact(),
            boot.get("first").to_compact()
        ));
    }
    for step in [
        "boot", "hidden", "shown", "held", "released", "locked", "unlocked",
    ] {
        let row = res.get(step);
        if !row.get("same").truthy() {
            bad.push(format!(
                "{step}：宿主最后收到的矩形 ≠ DOM（sent={}，dom={}）",
                row.get("sent").to_compact(),
                row.get("dom").to_compact()
            ));
        }
    }
    let after = res.at(&["dedup", "after"]);
    if after.get("n").num() != res.at(&["dedup", "before"]).num() {
        bad.push(format!(
            "dedup：派发 resize + 推原样帧后多发了上报（{} → {}）",
            res.at(&["dedup", "before"]).to_compact(),
            after.get("n").to_compact()
        ));
    }
    if after.get("dupes").num() != 0.0 {
        bad.push(format!(
            "dedup：宿主收下的情况下出现 {} 次相邻同内容上报",
            after.get("dupes").to_compact()
        ));
    }
    if !res.get("panics").items().is_empty() {
        bad.push(format!("页面 panic：{}", res.get("panics").to_compact()));
    }
    bad
}

/// W-25：显隐 / 拖动 / 锁定各步的场景成立性（面板真藏了、真跟了指针、拖柄真进出了上报）。
fn judge_rect_moves(bad: &mut Vec<String>, res: &J) {
    let boot_n = res.at(&["boot", "dom"]).len();
    if !res.at(&["hidden", "deck"]).is_null() || res.at(&["hidden", "dom"]).len() >= boot_n {
        bad.push(format!(
            "hidden：关面板后卡组面板仍在 / 矩形没少（场景不成立）：{}",
            res.at(&["hidden", "dom"]).to_compact()
        ));
    }
    if res.at(&["shown", "dom"]).len() != boot_n {
        bad.push(format!(
            "shown：重开面板后矩形数 {} ≠ 起页 {boot_n}",
            res.at(&["shown", "dom"]).len()
        ));
    }
    let drag = res.get("drag");
    if drag.get("error").truthy() || drag.is_undef() {
        bad.push(format!("drag：{}", drag.to_compact()));
    } else {
        let from = res.at(&["shown", "deck"]);
        let held = res.at(&["held", "deck"]);
        let rel = res.at(&["released", "deck"]);
        let mx = held.idx(0).num() - from.idx(0).num();
        let my = held.idx(1).num() - from.idx(1).num();
        let followed = near(mx, drag.get("dx").num()) && near(my, drag.get("dy").num());
        if !followed {
            bad.push(format!(
                "held：拖动中卡组面板没跟指针（{} → {}，应移 {} / {}）",
                from.to_compact(),
                held.to_compact(),
                drag.get("dx").to_compact(),
                drag.get("dy").to_compact()
            ));
        }
        let stayed =
            near(rel.idx(0).num(), held.idx(0).num()) && near(rel.idx(1).num(), held.idx(1).num());
        if !stayed {
            bad.push(format!(
                "released：松手回显后卡组面板没停在拖到处（{} → {}）",
                held.to_compact(),
                rel.to_compact()
            ));
        }
    }
    let locked = res.get("locked");
    if !locked.get("locked").truthy() || !matches!(locked.get("ignore"), J::Bool(true)) {
        bad.push(format!(
            "locked：html[data-locked] 没翻成 true 或最后一次上报 ignore 不是 true（locked={}，ignore={}）",
            locked.get("locked").to_compact(),
            locked.get("ignore").to_compact()
        ));
    }
    if locked.get("handlesSent").num() != 0.0 {
        bad.push(format!(
            "locked：锁定态拖柄仍在上报的矩形里（D-8）：{}",
            locked.get("handles").to_compact()
        ));
    }
    if res.at(&["boot", "handles"]).len() == 0 {
        bad.push("boot：没有可见拖柄（留牌 / 手牌标记层没挂出，D-8 一项不成立）".to_owned());
    }
    let un = res.get("unlocked");
    let un_n = un.get("handles").len();
    if un_n == 0 || un.get("handlesSent").num() != un_n as f64 {
        bad.push(format!(
            "unlocked：解锁后拖柄没全回到上报里（{} / {un_n}）",
            un.get("handlesSent").to_compact()
        ));
    }
}

fn call_key(c: &J) -> String {
    format!(
        "{}|{}",
        c.get("ignore").to_compact(),
        c.get("rects").to_compact()
    )
}

/// W-26：一段完整退避（同一内容 1 + 补排上限次，间隔依次按 [`RESEND_BACKOFF_MS`]），且最后一次上报 = DOM。
fn judge_ladder(bad: &mut Vec<String>, tag: &str, step: &J) {
    let calls = step.get("calls").items();
    let want = 1 + RESEND_BACKOFF_MS.len();
    if calls.len() != want {
        bad.push(format!(
            "{tag}：同一内容应发 {want} 次（首发 + 补排 {}），实发 {}",
            RESEND_BACKOFF_MS.len(),
            calls.len()
        ));
    }
    if let Some(first) = calls.first() {
        let k = call_key(first);
        if calls.iter().any(|c| call_key(c) != k) {
            bad.push(format!("{tag}：补排期间上报内容变了（应只重发被拒的那份）"));
        }
    }
    for (i, (pair, ms)) in calls.windows(2).zip(RESEND_BACKOFF_MS).enumerate() {
        let gap = pair[1].get("t").num() - pair[0].get("t").num();
        let (lo, hi) = (ms - GAP_SLACK_LO, ms + GAP_SLACK_HI);
        if !(lo..=hi).contains(&gap) {
            bad.push(format!(
                "{tag}：第 {} 次补排隔 {gap} ms，应在 [{lo}, {hi}]",
                i + 1
            ));
        }
    }
    if !step.at(&["hit", "same"]).truthy() {
        bad.push(format!(
            "{tag}：最后一次上报 ≠ DOM（sent={}，dom={}）",
            step.at(&["hit", "sent"]).to_compact(),
            step.at(&["hit", "dom"]).to_compact()
        ));
    }
}

fn judge_reject(res: &J) -> Vec<String> {
    let mut bad = Vec::new();
    judge_ladder(&mut bad, "reject1", res.get("reject1"));
    let quiet = res.at(&["quiet", "calls"]).len();
    if quiet != 0 {
        bad.push(format!("quiet：补排用尽后 1.5 s 内又发了 {quiet} 次"));
    }
    let changed = res.at(&["changed", "calls"]).items();
    let old = res.at(&["reject1", "calls"]).items().last().map(call_key);
    if changed.is_empty() || changed.len() > 1 + RESEND_BACKOFF_MS.len() {
        bad.push(format!(
            "changed：仍拒绝时内容变了应照常发（1 ~ {} 次），实发 {}",
            1 + RESEND_BACKOFF_MS.len(),
            changed.len()
        ));
    }
    if changed.iter().any(|c| Some(call_key(c)) == old) {
        bad.push("changed：发的还是被拒的旧内容".to_owned());
    }
    if !res.at(&["changed", "hit", "same"]).truthy() {
        bad.push("changed：最后一次上报 ≠ DOM".to_owned());
    }
    let recovered = res.at(&["recovered", "calls"]).len();
    if recovered != 1 || !res.at(&["recovered", "hit", "same"]).truthy() {
        bad.push(format!(
            "recovered：宿主恢复后改内容应只发 1 次且 = DOM，实发 {recovered}（{}）",
            res.at(&["recovered", "hit"]).to_compact()
        ));
    }
    judge_ladder(
        &mut bad,
        "reject2（成功后补排从头再来）",
        res.get("reject2"),
    );
    if !res.get("panics").items().is_empty() {
        bad.push(format!("页面 panic：{}", res.get("panics").to_compact()));
    }
    bad
}

/// W-27 / 28：panic 后的致命行与现场（O04 / O32）：`role=alert` 可见、其余节点全藏、最后一次穿透上报为空矩形、落 error 日志。
fn judge_fatal(bad: &mut Vec<String>, tag: &str, fatal: &J) {
    if !fatal.get("shown").truthy() || fatal.get("role").as_str() != Some("alert") {
        bad.push(format!(
            "{tag}：#overlay-fatal[role=alert] 没挂出（{}）",
            fatal.to_compact()
        ));
    }
    if fatal.get("othersShown").len() != 0 || fatal.get("others").num() < 1.0 {
        bad.push(format!(
            "{tag}：panic 后仍有内容没藏：{}",
            fatal.get("othersShown").to_compact()
        ));
    }
    let last = fatal.get("lastIgnore");
    let empty = matches!(last.get("rects"), J::Arr(r) if r.is_empty());
    if !matches!(last.get("ignore"), J::Bool(true)) || !empty {
        bad.push(format!(
            "{tag}：panic 后宿主最后收到的不是 ignore=true + 空矩形（O04）：{}",
            last.to_compact()
        ));
    }
    if fatal.get("errLogs").num() < 1.0 {
        bad.push(format!("{tag}：没落 error 级宿主日志（renderer_log）"));
    }
}

/// W-27 的一行：倒数文案、现场、账、自动重载与时刻。
fn judge_reload_row(bad: &mut Vec<String>, row: &J) {
    let gen = row.get("gen").num();
    let sec = row.get("sec").num();
    let tag = format!("第 {gen} 次 panic");
    let fatal = row.get("fatal");
    if !row.get("painted").truthy() {
        bad.push(format!(
            "{tag}：重载前致命行没写出「{sec} 秒后重新载入」（{}；注入 {} 次）",
            fatal.get("text").to_compact(),
            fatal.get("kicks").to_compact()
        ));
    }
    judge_fatal(bad, &tag, fatal);
    if fatal.get("ledgerN").num() != gen {
        bad.push(format!(
            "{tag}：重载账应记 {gen} 次，实记 {}（{}）",
            fatal.get("ledgerN").to_compact(),
            fatal.get("ledger").to_compact()
        ));
    }
    if !row.get("loaded").truthy() {
        bad.push(format!("{tag}：{sec} s 档没自动重载 / 重载后首帧没挂出"));
        return;
    }
    let delay = row.get("delay").num();
    let want = sec * 1000.0;
    if !(want - 20.0..=want + RELOAD_SLACK_MS).contains(&delay) {
        bad.push(format!(
            "{tag}：注入到重载起页 {delay} ms，应在 [{}, {}]",
            want - 20.0,
            want + RELOAD_SLACK_MS
        ));
    }
}

/// W-27：两次重载后悬浮层恢复。
fn judge_restored(bad: &mut Vec<String>, restored: &J) {
    let fatal = restored.get("fatal");
    let hit = restored.get("hit");
    if fatal.get("shown").truthy() || fatal.get("loads").num() != 3.0 {
        bad.push(format!(
            "restored：第 2 次重载后应无致命行、起页 3 次：{}",
            fatal.to_compact()
        ));
    }
    if hit.get("deck").is_nullish() || !hit.get("same").truthy() || hit.get("n").num() < 1.0 {
        bad.push(format!(
            "restored：重载后卡组面板没回来 / 首帧上报 ≠ DOM：{}",
            hit.to_compact()
        ));
    }
}

fn judge_panic_count(bad: &mut Vec<String>, res: &J) {
    let n = res.get("panics").len();
    if n < 2 {
        bad.push(format!(
            "页面日志里 panicked at 只有 {n} 条（应 ≥ 2：注入的是真 Rust panic；没有就是注入没生效，见 hb-scenarios.md 的钩子说明）"
        ));
    }
}

/// W-28 第 3 次：30 s 档、账 3 次、6 s 内不重载。
fn judge_third(bad: &mut Vec<String>, res: &J) {
    let third = res.get("third");
    let fatal = third.get("fatal");
    if !third.get("painted").truthy() {
        bad.push(format!(
            "第 3 次：致命行没写「30 秒后重新载入」（{}；注入 {} 次）",
            fatal.get("text").to_compact(),
            fatal.get("kicks").to_compact()
        ));
    }
    judge_fatal(bad, "第 3 次 panic", fatal);
    if fatal.get("ledgerN").num() != 3.0 {
        bad.push(format!(
            "第 3 次：重载账应记 3 次，实记 {}",
            fatal.get("ledgerN").to_compact()
        ));
    }
    let later = third.get("later");
    if later.get("gen").num() != 1.0 || later.get("loads").num() != 1.0 {
        bad.push(format!(
            "第 3 次：6 s 内就重载了（应等 30 s）：{}",
            later.to_compact()
        ));
    }
    if !res.at(&["reopened", "mounted"]).truthy() {
        bad.push("手动重开后悬浮层首帧没挂出".to_owned());
    }
}

/// W-28 第 4 次：用尽后停在 fatalStopped、账不变、不重载、致命行常驻、内容仍藏、仍是空矩形。
fn judge_fourth(bad: &mut Vec<String>, res: &J) {
    let fourth = res.get("fourth");
    let fatal = fourth.get("fatal");
    if !fourth.get("painted").truthy() {
        bad.push(format!(
            "第 4 次：致命行没写「已停止自动恢复」（{}；注入 {} 次）",
            fatal.get("text").to_compact(),
            fatal.get("kicks").to_compact()
        ));
    }
    if fatal
        .get("text")
        .as_str()
        .is_some_and(|t| t.contains("秒后重新载入"))
    {
        bad.push("第 4 次：用尽后仍在倒数重载".to_owned());
    }
    judge_fatal(bad, "第 4 次 panic", fatal);
    if fatal.get("ledger") != res.at(&["reopened", "ledger"]) {
        bad.push(format!(
            "第 4 次：用尽后账不该再写（{} → {}）",
            res.at(&["reopened", "ledger"]).to_compact(),
            fatal.get("ledger").to_compact()
        ));
    }
    let later = fourth.get("later");
    if later.get("gen").num() != 2.0 || later.get("loads").num() != 2.0 {
        bad.push(format!(
            "第 4 次：用尽后 8.5 s 内仍重载了：{}",
            later.to_compact()
        ));
    } else {
        if !later.get("shown").truthy() {
            bad.push("第 4 次：8.5 s 后致命行收起了（panic 应常驻）".to_owned());
        }
        if later.get("othersShown").len() != 0 {
            bad.push(format!(
                "第 4 次：8.5 s 后有内容重新露出：{}",
                later.get("othersShown").to_compact()
            ));
        }
        let last = later.get("lastIgnore");
        if !matches!(last.get("rects"), J::Arr(r) if r.is_empty()) {
            bad.push(format!(
                "第 4 次：8.5 s 后宿主最后收到的不再是空矩形：{}",
                last.to_compact()
            ));
        }
    }
}
