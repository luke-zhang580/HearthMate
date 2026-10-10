//! A10 W-ovl：hm-ui 悬浮层（WASM，frontendDist 根下的 `overlay.html`）的 DOM 接线冒烟——替代悬浮层源码文本锁里
//! 「W 类」（只在真 DOM 里成立、原生测试写不出行为断言的接线）。
//!
//! 起页：宿主替身同 [`super::MOCK_JS`]（没有 `core.Channel`，hm-ui 回落 `state` 事件），`state` = hm-ui 回放夹具
//! `crates/hm-ui/fixtures/overlay-replay.ndjson` 的第 0 帧（已按宿主装饰的整帧：留牌期 4 格、我方 / 对手面板与对手手牌
//! 标记层都开）+ 当前中文词典；页面里的 `__hmPush(edit)` 改帧后经 `state` 事件下发（seq 递增），用来模拟宿主推新帧。
//! 鼠标走 CDP `Input.dispatchMouseEvent`（Chromium 据此派发 pointer 事件，与真拖动同一条路）。
//!
//! W-ovl2（A10-W-07 起）另用：夹具第 0..=n 帧按顶层键累积的整帧（[`replay_frame`]，经 `__hmPush` 整帧下发）、页内探针
//!（[`POOL_PROBE_JS`] / [`PROBES_JS`]）与字体闸门（[`FONT_GATE_JS`]，扣住 `document.fonts.ready` 由驱动端放行）；
//! 挂这些 init 脚本走 [`Smoke::with_wasm_overlay_opts`]。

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

/* ───────── W-ovl2（A10-W-07 起）的夹具帧、页内探针与稳定助手 ───────── */

/// 夹具里第一帧有战棋随从池（`bgPool` + `bgPanel.pool`）的帧号。
const POOL_FRAME: usize = 53;
/// 夹具里第一帧两侧墓地都有牌的帧号（对手回合，卡组 / 对手面板都开、`oppPanel.sections.grave` 开）。
const GRAVE_FRAME: usize = 27;
/// 离可见区至少这么远的行算「没滚到」（懒加载器预读 120px，再留余量）。
const FAR_PX: f64 = 200.0;

/// 回放夹具第 0..=n 帧按顶层键累积成的整帧（夹具第 0 帧是整帧，其后各帧只带变了的顶层键）。
fn replay_frame(repo: &Path, n: usize) -> R<J> {
    let path = repo.join(REPLAY);
    let text = std::fs::read_to_string(&path).ctx(&format!("读 {}", path.display()))?;
    let mut acc = J::obj();
    let mut seen = 0;
    for line in text.lines().filter(|l| !l.trim().is_empty()).take(n + 1) {
        let frame = J::parse(line).ctx(&format!("解析 {REPLAY} 第 {seen} 帧"))?;
        let J::Obj(kv) = frame else {
            return Err(format!("{REPLAY} 第 {seen} 帧不是对象"));
        };
        for (k, v) in kv {
            acc.set(&k, v);
        }
        seen += 1;
    }
    if seen <= n {
        return Err(format!("{REPLAY} 只有 {seen} 帧，没有第 {n} 帧"));
    }
    Ok(acc)
}

/// init 脚本：`window.__HM_FRAMES__[n]` = 累积到第 n 帧的整帧（[`push_frame`] 下发）。
fn frames_init(repo: &Path, ns: &[usize]) -> R<String> {
    let mut frames = J::obj();
    for &n in ns {
        frames.set(&n.to_string(), replay_frame(repo, n)?);
    }
    Ok(format!("window.__HM_FRAMES__ = {};", frames.to_compact()))
}

/// 把累积到第 n 帧的整帧当宿主新帧下发（词典沿用当前帧的）。
async fn push_frame(tab: &Tab, n: usize) -> R<J> {
    tab.eval(&format!(
        "window.__hmPush((s) => ({{ ...window.__HM_FRAMES__['{n}'], i18n: s.i18n }}))"
    ))
    .await
}

/// 不等 `document.fonts.ready` 的稳定：rAF 两拍 + 短等（字体闸门场景里 [`Tab::settle`] 会一直等）。
async fn raf_settle(tab: &Tab, ms: u64) -> R<()> {
    tab.eval(
        "new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true))))",
    )
    .await?;
    sleep(ms).await;
    Ok(())
}

/// 随从池行探针。包一层 `IntersectionObserver.prototype` 的 observe / unobserve / disconnect，记下正被观察的节点
///（`__hmIoWatched`：节点 → 是否随从池行）；`__hmPoolRows()` 给每行到可见区（视口 ∩ 各层裁切祖先）的距离
///（负数 = 相交）、行内 `background-image` 是否已写、是否还挂着 `data-tile-src`；`__hmPoolWatched()` 数观察器里的
/// 随从池行与其中已脱离文档的。
const POOL_PROBE_JS: &str = r"(() => {
  const watched = new Map();
  window.__hmIoWatched = watched;
  const P = window.IntersectionObserver && window.IntersectionObserver.prototype;
  if (P) {
    const ob = P.observe, un = P.unobserve, dc = P.disconnect;
    P.observe = function (t) {
      watched.set(t, !!(t && t.matches && t.matches('.row[data-card-id]')));
      return ob.call(this, t);
    };
    P.unobserve = function (t) { watched.delete(t); return un.call(this, t); };
    P.disconnect = function () { watched.clear(); return dc.call(this); };
  }
  const clip = (el) => {
    let r = { l: 0, t: 0, r: window.innerWidth, b: window.innerHeight };
    for (let p = el.parentElement; p; p = p.parentElement) {
      const cs = getComputedStyle(p);
      if (cs.overflowX !== 'visible' || cs.overflowY !== 'visible') {
        const q = p.getBoundingClientRect();
        r = { l: Math.max(r.l, q.left), t: Math.max(r.t, q.top), r: Math.min(r.r, q.right), b: Math.min(r.b, q.bottom) };
      }
    }
    return r;
  };
  window.__hmPoolRows = () => [...document.querySelectorAll('#bg-pool-host .row[data-card-id]')].map((el, i) => {
    const q = el.getBoundingClientRect();
    const c = clip(el);
    const gap = Math.max(c.t - q.bottom, q.top - c.b, c.l - q.right, q.left - c.r);
    const bg = el.style.backgroundImage;
    return { i, id: el.dataset.cardId, gap: Math.round(gap), bg: !!bg && bg !== 'none', pending: el.hasAttribute('data-tile-src') };
  });
  window.__hmPoolWatched = () => {
    let pool = 0, stale = 0;
    for (const [t, isRow] of watched) {
      if (!isRow) continue;
      pool += 1;
      if (!t.isConnected) stale += 1;
    }
    return { pool, stale, rows: document.querySelectorAll('#bg-pool-host .row[data-card-id]').length };
  };
})();";

/// 点开 / 收起随从池前 3 档（各档的头在档内恒在，点一次翻一次）。
const TOGGLE_TIERS_JS: &str = "(() => { const heads = [...document.querySelectorAll('#bg-pool-host .bg-pool-tier')].slice(0, 3); \
     heads.forEach((h) => h.click()); return heads.length; })()";

/// 墓地 / 副标题 / 对手手牌标记层探针与改帧助手：
/// - `__hmGrave()`：两侧面板里墓地区块头的 `aria-expanded`（区块没挂出为 `null`）；
/// - `__hmGraveGate(on)`：推帧改墓地门（宿主派生 `oppPanel.sections.grave`，同时改 `settings.showGrave`）；
/// - `__hmOppChips(w)`：推帧给对手副标题 4 枚 chip（职业 / 昵称 / 历史交手 / 疑似套路）并把对手面板宽改成 `w`；
/// - `__hmSubs()`：`#opp-sub` / `#deck-sub` 的可见 chip 数、`scrollWidth` / `clientWidth`、面板宽；对手手牌标记胶囊
///   两两重叠的最大比例（交叠面积 ÷ 较小一枚的面积）与各枚左上角（判是否重排过）。
const PROBES_JS: &str = r"(() => {
  window.__hmGrave = () => Object.fromEntries(['deck-panel', 'opp-panel'].map((id) => {
    const h = document.querySelector('#' + id + ' .grave-block .grave-head');
    return [id, h ? h.getAttribute('aria-expanded') : null];
  }));
  window.__hmGraveGate = (on) => window.__hmPush((s) => ({ ...s,
    settings: { ...s.settings, showGrave: on },
    oppPanel: { ...s.oppPanel, sections: { ...s.oppPanel.sections, grave: on } } }));
  const CHIPS = [
    { kind: 'klass', text: { key: 'class.MAGE', fallback: { raw: 'MAGE' } }, prio: 4 },
    { kind: 'name', text: { raw: '炉边旅店的一位老朋友' }, prio: 3 },
    { kind: 'history', text: { raw: '历史交手 3 胜 2 负' }, prio: 2 },
    { kind: 'archetype', text: { raw: '疑似 奥秘快攻法师' }, prio: 1 },
  ];
  window.__hmOppChips = (w) => window.__hmPush((s) => ({ ...s,
    oppPanel: { ...s.oppPanel, chips: CHIPS },
    settings: { ...s.settings, overlaySizeOpp: { ...(s.settings.overlaySizeOpp || {}), w, h: -1 } } }));
  const sub = (id) => {
    const el = document.getElementById(id);
    if (!el) return null;
    const chips = [...el.querySelectorAll('.sub-chip')].filter((c) => c.getClientRects().length > 0);
    const panel = el.closest('#deck-panel, #opp-panel');
    return { n: chips.length, sw: el.scrollWidth, cw: el.clientWidth,
      panelW: panel ? Math.round(panel.getBoundingClientRect().width) : 0,
      text: chips.map((c) => (c.textContent || '').trim()) };
  };
  const ohm = () => {
    const r = [...document.querySelectorAll('#opp-hand-markers-chips .ohm-chip')]
      .filter((c) => c.getClientRects().length > 0).map((c) => c.getBoundingClientRect());
    let worst = 0;
    for (let i = 0; i < r.length; i += 1)
      for (let j = i + 1; j < r.length; j += 1) {
        const w = Math.min(r[i].right, r[j].right) - Math.max(r[i].left, r[j].left);
        const h = Math.min(r[i].bottom, r[j].bottom) - Math.max(r[i].top, r[j].top);
        const a = Math.min(r[i].width * r[i].height, r[j].width * r[j].height);
        if (w > 0 && h > 0 && a > 0) worst = Math.max(worst, (w * h) / a);
      }
    return { n: r.length, overlap: Math.round(worst * 100) / 100,
      pos: r.map((q) => `${Math.round(q.left)},${Math.round(q.top)}`).join(' ') };
  };
  window.__hmSubs = () => ({ opp: sub('opp-sub'), deck: sub('deck-sub'), ohm: ohm() });
})();";

/// 字体闸门：把 `document.fonts` 换成只改 `ready` 的代理，`ready` 是驱动端 `__hmReleaseFonts()` 才放行的 Promise
///（悬浮层没有 @font-face，「Web 字体晚到」实际是样式表由 `prepare_document` 异步插入；这里把「就绪」扣住，
/// 换成可控的时刻）。`__hmFontsHeld()` 报代理是否装上 / 是否已放行。
const FONT_GATE_JS: &str = r"(() => {
  const real = document.fonts;
  if (!real) return;
  let release = null;
  const gate = new Promise((r) => { release = r; });
  window.__hmRealFonts = real;
  window.__hmFontsReleased = false;
  window.__hmReleaseFonts = () => { window.__hmFontsReleased = true; release(real); return true; };
  window.__hmFontsHeld = () => ({ proxied: document.fonts !== real, released: window.__hmFontsReleased });
  const proxy = new Proxy(real, {
    get(t, k) {
      if (k === 'ready') return gate;
      const v = Reflect.get(t, k, t);
      return typeof v === 'function' ? v.bind(t) : v;
    },
  });
  Object.defineProperty(document, 'fonts', { configurable: true, get: () => proxy });
})();";

/// 「真字体到了」：副标题 chip 与对手手牌标记胶囊的字号突然变大（加一张样式表，不经任何宿主帧 / 视口变化）。
/// 走 CSSOM 的可构造样式表（`adoptedStyleSheets`）：悬浮层页 CSP 是 `style-src 'self'`，插 `<style>` 元素会被拦下、
/// 字号根本不变（wsmoke @0ccbd988 实测 W-10「放行前改大字号没有溢出」）；CSSOM 不受 style-src 管。
const LATE_FONT_JS: &str =
    "(() => { const sh = new CSSStyleSheet(); \
     sh.replaceSync('#opp-sub .sub-chip, #deck-sub .sub-chip { font-size: 40px !important; } \
     #opp-hand-markers-chips .ohm-chip { font-size: 30px !important; }'); \
     document.adoptedStyleSheets = [...document.adoptedStyleSheets, sh]; return true; })()";

impl Smoke {
    /// 开 WASM 悬浮层页（1920×1080 深色、中文），等我方面板挂上并稳定后跑 `f`，关页。
    async fn with_wasm_overlay<T>(&self, fail: J, f: impl AsyncFnOnce(&Tab) -> R<T>) -> R<T> {
        self.with_wasm_overlay_opts(fail, Vec::new(), false, f)
            .await
    }

    /// 同 [`Self::with_wasm_overlay`]，另挂 `extra_init`（排在替身与 `__hmPush` 之后、页面脚本之前执行）。
    /// `fonts_gated`：`extra_init` 里扣住了 `document.fonts.ready`（[`FONT_GATE_JS`]），起页后的稳定改走 [`raf_settle`]
    ///（[`Tab::settle`] 会等 `fonts.ready`，放行前一直等不到）。
    async fn with_wasm_overlay_opts<T>(
        &self,
        fail: J,
        extra_init: Vec<String>,
        fonts_gated: bool,
        f: impl AsyncFnOnce(&Tab) -> R<T>,
    ) -> R<T> {
        let sc = scenario(&self.repo, fail)?;
        let mut init_scripts = vec![
            format!("window.__HM_SCENARIO__ = {};", sc.to_compact()),
            MOCK_JS.to_owned(),
            PUSH_JS.to_owned(),
        ];
        init_scripts.extend(extra_init);
        let tab = self
            .session
            .new_tab(&PageOpts {
                width: 1920,
                height: 1080,
                color_scheme: "dark",
                locale: Some("zh-CN".to_owned()),
                timezone: Some("Asia/Shanghai"),
                init_scripts,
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
            if fonts_gated {
                raf_settle(&tab, 250).await?;
            } else {
                tab.settle(250).await?;
            }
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

/* ───────── W-ovl2：A10-W-07 起 ───────── */

fn strs(v: Vec<String>) -> J {
    J::Arr(v.into_iter().map(J::from).collect())
}

/// 页面日志里 Rust panic / 未捕获异常（卡图 404 之类的资源错误不算）。
fn crash_logs(tab: &Tab) -> Vec<String> {
    tab.logs()
        .into_iter()
        .filter(|l| l.contains("panicked") || l.contains("Uncaught") || l.contains("RuntimeError"))
        .collect()
}

impl Smoke {
    /// A10-W-07（替 bg/pool.rs `pool_row_tiles_go_through_lazy_loader`，审计 C-41）：下发回放夹具累积到第 53 帧的整帧
    ///（战棋、有随从池），点开随从池与前 3 档 → 可见区（视口 ∩ 各层裁切祖先）内的行写了 `background-image`、摘了
    /// `data-tile-src`，离可见区 ≥200px 的行背景空着、挂着 `data-tile-src`；把一行没滚到的行滚进来 → 补上背景；
    /// 收起这 3 档（行卸下）→ 观察器里不留脱离文档的行，页面无 panic / 未捕获异常。
    pub(super) async fn w07(&self) -> R<Outcome> {
        let init = vec![
            frames_init(&self.repo, &[POOL_FRAME])?,
            POOL_PROBE_JS.to_owned(),
        ];
        let res = self
            .with_wasm_overlay_opts(J::obj(), init, false, async |tab: &Tab| {
                push_frame(tab, POOL_FRAME).await?;
                tab.wait_for(
                    "!!document.querySelector('#bg-pool-host .bg-pool-head')",
                    5_000,
                )
                .await
                .map_err(|e| format!("{e}（第 {POOL_FRAME} 帧没挂出随从池）"))?;
                tab.eval(
                    "(() => { if (!document.querySelector('#bg-pool-host .bg-pool-tier')) \
                     document.querySelector('#bg-pool-host .bg-pool-head').click(); return true; })()",
                )
                .await?;
                raf_settle(tab, 100).await?;
                let opened = tab.eval(TOGGLE_TIERS_JS).await?;
                raf_settle(tab, 500).await?;
                let first = tab.eval("window.__hmPoolRows()").await?;
                let target = first
                    .items()
                    .iter()
                    .find(|r| r.get("gap").num() >= FAR_PX)
                    .map(|r| r.get("i").num());
                let mut second = J::Null;
                if let Some(i) = target {
                    tab.eval(&format!(
                        "(() => {{ const el = document.querySelectorAll('#bg-pool-host .row[data-card-id]')[{i}]; \
                         if (el) el.scrollIntoView({{ block: 'center' }}); return !!el; }})()"
                    ))
                    .await?;
                    raf_settle(tab, 500).await?;
                    second = tab.eval("window.__hmPoolRows()").await?;
                }
                let watched = tab.eval("window.__hmPoolWatched()").await?;
                tab.eval(TOGGLE_TIERS_JS).await?;
                raf_settle(tab, 300).await?;
                let after = tab.eval("window.__hmPoolWatched()").await?;
                Ok(jobj! {
                    "opened" => opened,
                    "target" => target.map_or(J::Null, J::from),
                    "first" => first,
                    "second" => second,
                    "watched" => watched,
                    "after" => after,
                    "crash" => strs(crash_logs(tab)),
                })
            })
            .await?;
        let bad = judge_pool(&res);
        let rows = res.get("first").items();
        let brief = |pick: &dyn Fn(f64) -> bool| {
            J::Arr(
                rows.iter()
                    .filter(|r| pick(r.get("gap").num()))
                    .take(6)
                    .cloned()
                    .collect(),
            )
        };
        Ok(outcome(
            bad.is_empty(),
            jobj! {
                "rows" => rows.len(),
                "inViewSample" => brief(&|g| g <= -4.0),
                "farSample" => brief(&|g| g >= FAR_PX),
                "target" => res.get("target").clone(),
                "watched" => res.get("watched").clone(),
                "after" => res.get("after").clone(),
                "crash" => res.get("crash").clone(),
                "bad" => strs(bad),
            },
            "可见区内的行有行内 background-image、无 data-tile-src；离可见区 ≥200px 的行无背景、挂 data-tile-src；滚进来的行补上背景；收起后观察器里 0 个脱离文档的随从池行，无 panic / 未捕获异常",
        ))
    }

    /// A10-W-08（替 hud/grave.rs `grave_reset_is_installed_by_the_resident_deck_panel`，#103）：下发累积到第 27 帧的整帧
    ///（两侧墓地都有牌）→ 两侧墓地展开；点两侧墓地头折叠；墓地门关（`oppPanel.sections.grave = false`，区块卸下）再开、
    /// 不换局 → 仍折叠（折叠态跨卸载保留）；门关 → 改 `overlay.matchKey`（换局）→ 门开 → 两侧都回到展开。
    pub(super) async fn w08(&self) -> R<Outcome> {
        let init = vec![
            frames_init(&self.repo, &[GRAVE_FRAME])?,
            PROBES_JS.to_owned(),
        ];
        let steps = self
            .with_wasm_overlay_opts(J::obj(), init, false, async |tab: &Tab| {
                let mut steps = J::obj();
                push_frame(tab, GRAVE_FRAME).await?;
                tab.wait_for(
                    "document.querySelectorAll('#deck-panel .grave-head, #opp-panel .grave-head').length >= 2",
                    5_000,
                )
                .await
                .map_err(|e| format!("{e}（第 {GRAVE_FRAME} 帧两侧墓地没都挂出：{:?}）", tab.logs()))?;
                raf_settle(tab, 200).await?;
                steps.set("open", tab.eval("window.__hmGrave()").await?);
                tab.eval(
                    "(() => { document.querySelectorAll('#deck-panel .grave-head, #opp-panel .grave-head')\
                     .forEach((h) => h.click()); return true; })()",
                )
                .await?;
                raf_settle(tab, 200).await?;
                steps.set("folded", tab.eval("window.__hmGrave()").await?);
                tab.eval("window.__hmGraveGate(false)").await?;
                raf_settle(tab, 200).await?;
                steps.set("hidden", tab.eval("window.__hmGrave()").await?);
                tab.eval("window.__hmGraveGate(true)").await?;
                raf_settle(tab, 200).await?;
                steps.set("sameMatch", tab.eval("window.__hmGrave()").await?);
                tab.eval("window.__hmGraveGate(false)").await?;
                raf_settle(tab, 200).await?;
                tab.eval(
                    "window.__hmPush((s) => ({ ...s, overlay: { ...s.overlay, matchKey: `${s.overlay.matchKey}|a10-w08` } }))",
                )
                .await?;
                raf_settle(tab, 200).await?;
                steps.set("newMatchHidden", tab.eval("window.__hmGrave()").await?);
                tab.eval("window.__hmGraveGate(true)").await?;
                raf_settle(tab, 200).await?;
                steps.set("newMatch", tab.eval("window.__hmGrave()").await?);
                Ok(steps)
            })
            .await?;
        let want: [(&str, Option<&str>); 6] = [
            ("open", Some("true")),
            ("folded", Some("false")),
            ("hidden", None),
            ("sameMatch", Some("false")),
            ("newMatchHidden", None),
            ("newMatch", Some("true")),
        ];
        let mut bad = Vec::new();
        for (step, exp) in want {
            for side in ["deck-panel", "opp-panel"] {
                let got = steps.at(&[step, side]).as_str();
                if got != exp {
                    bad.push(format!(
                        "{step} {side}：aria-expanded {got:?}，应为 {exp:?}"
                    ));
                }
            }
        }
        Ok(outcome(
            bad.is_empty(),
            jobj! { "steps" => steps, "bad" => strs(bad) },
            "两侧墓地：初始展开 → 折叠 → 门关卸下 → 同局门开仍折叠 → 门关后换局 → 门开两侧都回到展开（aria-expanded=true）",
        ))
    }

    /// A10-W-09（替 opp/header.rs `chips_retrim_on_viewport_and_panel_size`，w4-parity-audit-b #66）：对手副标题给 4 枚
    /// chip，只推帧改「对手面板尺寸」`overlaySizeOpp.w` 280 → 640 → 280 → 每一步 `#opp-sub` 不溢出（scrollWidth ≤
    /// clientWidth），宽了以后留下的 chip 变多、改回窄后回到原数。
    pub(super) async fn w09(&self) -> R<Outcome> {
        let res = self
            .with_wasm_overlay_opts(
                J::obj(),
                vec![PROBES_JS.to_owned()],
                false,
                async |tab: &Tab| {
                    let mut out = J::obj();
                    for (step, w) in [("narrow", 280), ("wide", 640), ("narrowAgain", 280)] {
                        tab.eval(&format!("window.__hmOppChips({w})")).await?;
                        raf_settle(tab, 300).await?;
                        out.set(step, tab.eval("window.__hmSubs()").await?);
                    }
                    Ok(out)
                },
            )
            .await?;
        let mut bad = Vec::new();
        let opp = |step: &str, k: &str| res.at(&[step, "opp", k]).num();
        for step in ["narrow", "wide", "narrowAgain"] {
            if res.at(&[step, "opp"]).is_nullish() {
                bad.push(format!("{step}：没有 #opp-sub"));
            } else if opp(step, "cw") <= 0.0 {
                bad.push(format!("{step}：#opp-sub 宽 0（面板没显示）"));
            } else if opp(step, "sw") > opp(step, "cw") + 1.0 {
                bad.push(format!(
                    "{step}：#opp-sub 溢出 scrollWidth {} > clientWidth {}",
                    opp(step, "sw"),
                    opp(step, "cw")
                ));
            }
        }
        if opp("wide", "panelW") <= opp("narrow", "panelW") + 100.0 {
            bad.push(format!(
                "面板没变宽：{} → {}",
                opp("narrow", "panelW"),
                opp("wide", "panelW")
            ));
        }
        if opp("wide", "n") <= opp("narrow", "n") {
            bad.push(format!(
                "变宽后 chip 没变多：{} → {}",
                opp("narrow", "n"),
                opp("wide", "n")
            ));
        }
        if opp("narrowAgain", "n") != opp("narrow", "n") {
            bad.push(format!(
                "改回窄后 chip 数 {} ≠ 初次窄时 {}",
                opp("narrowAgain", "n"),
                opp("narrow", "n")
            ));
        }
        Ok(outcome(
            bad.is_empty(),
            jobj! { "steps" => res, "bad" => strs(bad) },
            "overlaySizeOpp.w 280 → 640 → 280：每步 #opp-sub 不溢出；640 时可见 chip 多于 280 时；改回 280 后 chip 数同初次",
        ))
    }

    /// A10-W-10（替 overlay/mod.rs `page_settles_layout_after_fonts_are_ready` 与 layout.rs
    /// `text_measuring_effects_track_the_settled_epoch`，r15 ②）：init 脚本扣住 `document.fonts.ready`；起页、给对手副标题
    /// 4 枚 chip 并把对手面板拉到 640 → 量一次（base）；插样式表把副标题 chip / 对手手牌标记胶囊字号改大（模拟真字体
    /// 到达，不经宿主帧 / 视口变化）→ 放行前仍是旧删减：对手 / 卡组副标题溢出（stale）；放行 `fonts.ready` → 两帧内
    /// 两处副标题按新字宽重删到不溢出、可见 chip 变少；对手手牌标记胶囊若 stale 时互相压盖（>10%），放行后须重排（压盖减小或位置变了）。
    pub(super) async fn w10(&self) -> R<Outcome> {
        let init = vec![FONT_GATE_JS.to_owned(), PROBES_JS.to_owned()];
        let res = self
            .with_wasm_overlay_opts(J::obj(), init, true, async |tab: &Tab| {
                let held = tab
                    .eval("window.__hmFontsHeld ? window.__hmFontsHeld() : null")
                    .await?;
                tab.eval("window.__hmOppChips(640)").await?;
                raf_settle(tab, 300).await?;
                let base = tab.eval("window.__hmSubs()").await?;
                tab.eval(LATE_FONT_JS).await?;
                raf_settle(tab, 300).await?;
                let stale = tab.eval("window.__hmSubs()").await?;
                tab.eval("window.__hmReleaseFonts()").await?;
                raf_settle(tab, 400).await?;
                let after = tab.eval("window.__hmSubs()").await?;
                Ok(jobj! {
                    "held" => held,
                    "base" => base,
                    "stale" => stale,
                    "after" => after,
                    "crash" => strs(crash_logs(tab)),
                })
            })
            .await?;
        let bad = judge_fonts(&res);
        Ok(outcome(
            bad.is_empty(),
            jobj! { "probe" => res, "bad" => strs(bad) },
            "fonts.ready 扣住期间改大 chip 字号：对手 / 卡组副标题溢出（未重量）；放行后两帧内两处都不溢出且可见 chip 变少；标记胶囊 stale 压盖 >10% 时放行后重排（压盖减小或位置变了）",
        ))
    }
}

/// 行已回填：行内 `background-image` 已写、`data-tile-src` 已摘。
fn tile_loaded(r: &J) -> bool {
    r.get("bg").truthy() && !r.get("pending").truthy()
}

/// 行待加载：背景空着、挂着 `data-tile-src`。
fn tile_deferred(r: &J) -> bool {
    !r.get("bg").truthy() && r.get("pending").truthy()
}

fn judge_pool(res: &J) -> Vec<String> {
    let mut bad = Vec::new();
    let rows = res.get("first").items();
    if rows.is_empty() {
        bad.push(format!(
            "随从池没有行（点开了 {} 档）",
            res.get("opened").js_string()
        ));
        return bad;
    }
    let in_view: Vec<&J> = rows.iter().filter(|r| r.get("gap").num() <= -4.0).collect();
    let far: Vec<&J> = rows
        .iter()
        .filter(|r| r.get("gap").num() >= FAR_PX)
        .collect();
    if in_view.is_empty() {
        bad.push("可见区内没有随从池行".to_owned());
    }
    if far.is_empty() {
        bad.push(format!(
            "没有离可见区 ≥{FAR_PX}px 的行（{} 行都在附近）",
            rows.len()
        ));
    }
    for r in in_view.iter().filter(|r| !tile_loaded(r)) {
        bad.push(format!("可见区内的行没回填背景：{}", r.to_compact()));
    }
    for r in far.iter().filter(|r| !tile_deferred(r)) {
        bad.push(format!(
            "没滚到的行提前写了背景 / 没挂 data-tile-src：{}",
            r.to_compact()
        ));
    }
    if let J::Num(i) = *res.get("target") {
        let row = res
            .get("second")
            .items()
            .iter()
            .find(|r| r.get("i").num() == i);
        match row {
            Some(r) if r.get("gap").num() <= -4.0 && tile_loaded(r) => {}
            Some(r) => bad.push(format!("滚进来的行没补上背景：{}", r.to_compact())),
            None => bad.push(format!("滚动后找不到第 {i} 行")),
        }
    }
    let watched = res.get("watched");
    if watched.get("pool").num() <= 0.0 {
        bad.push(format!(
            "收起前观察器里没有待加载的随从池行：{}",
            watched.to_compact()
        ));
    }
    let after = res.get("after");
    if after.get("rows").num() != 0.0 {
        bad.push(format!("收起 3 档后仍有行：{}", after.to_compact()));
    }
    if after.get("stale").num() != 0.0 {
        bad.push(format!(
            "行卸下后观察器仍在观察脱离文档的行：{}",
            after.to_compact()
        ));
    }
    if !res.get("crash").items().is_empty() {
        bad.push(format!(
            "页面 panic / 未捕获异常：{}",
            res.get("crash").to_compact()
        ));
    }
    bad
}

fn judge_fonts(res: &J) -> Vec<String> {
    let mut bad = Vec::new();
    if !res.at(&["held", "proxied"]).truthy() {
        bad.push(format!("字体闸门没装上：{}", res.get("held").to_compact()));
    }
    let v = |step: &str, side: &str, k: &str| res.at(&[step, side, k]).num();
    for side in ["opp", "deck"] {
        if res.at(&["stale", side]).is_nullish() || v("base", side, "n") <= 0.0 {
            bad.push(format!(
                "{side}：副标题没有 chip（base {}）",
                res.at(&["base", side]).to_compact()
            ));
            continue;
        }
        if v("stale", side, "sw") <= v("stale", side, "cw") + 1.0 {
            bad.push(format!(
                "{side}：放行前改大字号没有溢出（场景没构成「量的是旧字体」）：{}",
                res.at(&["stale", side]).to_compact()
            ));
        }
        if v("after", side, "sw") > v("after", side, "cw") + 1.0 {
            bad.push(format!(
                "{side}：fonts.ready 放行后没重删，仍溢出：{}",
                res.at(&["after", side]).to_compact()
            ));
        }
        if v("after", side, "n") >= v("stale", side, "n") {
            bad.push(format!(
                "{side}：放行后可见 chip 没变少：{} → {}",
                v("stale", side, "n"),
                v("after", side, "n")
            ));
        }
    }
    let (stale_ohm, after_ohm) = (
        res.at(&["stale", "ohm", "overlap"]).num(),
        res.at(&["after", "ohm", "overlap"]).num(),
    );
    let moved = res.at(&["stale", "ohm", "pos"]).js_string()
        != res.at(&["after", "ohm", "pos"]).js_string();
    if stale_ohm > 0.1 && after_ohm >= stale_ohm && !moved {
        bad.push(format!(
            "对手手牌标记胶囊放行后没重排：压盖 {stale_ohm} → {after_ohm}"
        ));
    }
    if !res.get("crash").items().is_empty() {
        bad.push(format!(
            "页面 panic / 未捕获异常：{}",
            res.get("crash").to_compact()
        ));
    }
    bad
}
