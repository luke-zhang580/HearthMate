//! 冒烟 `P6A-INTERACTIONS`：Pass 6 Part A 核心交互（`P6A-01` ～ `P6A-08`）真 DOM 回归。
//!
//! 覆盖：
//! - `P6A-01`：钉住 `#hm-pool-tooltip` 后悬停其它卡牌行不被劫持，`×` 干净关闭；
//! - `P6A-02`：锁定态下 `#secret-cands` 拖柄淡出穿透，标题文字（`.secret-cands-title`）保持可见；
//! - `P6A-03`：钉住卡 A 不抑制无关卡 B 的 `#hm-tip`；发现舞台 `.discover-pill.ready` 气泡不被池浮窗抑制；
//! - `P6A-04`：焦点位于 `#hm-pool-tooltip` 内部时关闭浮层，焦点归还触发行；
//! - `P6A-05`：超 48 张池点击「显示全部」保留 `.hm-pool-side` 滚动位置并把焦点移到第 49 张卡；
//! - `P6A-06`：调整 `.tools-pop`「钉住高度」按钮点击切换 `.on` 与 `aria-pressed` 并随帧回显保持同步；
//! - `P6A-07`：嵌套钻取后按 `Escape` 只退一层（同时 80ms 内宿主重复 `escape:true` 事件不双退）；
//! - `P6A-08`：右键点击 `.secret-row` 切换排除态（发出 `toggle-secret`）且不滞留 `#hm-tip`；
//! - `R18.1-01`：悬停态（非钉住）`#hm-pool-tooltip` 按 `Escape` 干净关闭，不僵死在屏幕上；
//! - `R18.1-02`：原地双击 `#deck-panel > .resize-grip` 不误记拖拽冷却，发出 `overlaySizeDeck: { w: -1, h: -1 }` 复位自定义宽高。

use super::{crash_logs, mouse, outcome, raf_settle, strs};
use crate::browser::{sleep, Tab, R};
use crate::jobj;
use crate::json::JsExt;
use crate::smoke::checks::Outcome;
use crate::smoke::{OpenOpts, Smoke};
use chromiumoxide::cdp::browser_protocol::input;
use serde_json::{json, Value};

const STEP_MS: u64 = 240;
const WAIT_MS: u64 = 3_000;

const P6A_JS: &str = r#"(() => {
  const LONG_NAME = '炎术士弗林·烈焰吞噬者·灰烬之王拉格纳罗斯';
  const mkLite = (id, name, cost) => ({
    cardId: id, name, cost, type: 'SPELL', rarity: 'RARE', mechanics: []
  });
  const poolCards = [
    mkLite('CS2_032', '烈焰风暴', 7),
    ...Array.from({ length: 55 }, (_, i) => mkLite(`P6A_T${i + 1}`, `衍生牌 ${i + 1}`, (i % 9) + 1))
  ];
  const detailA = {
    querySide: 'me',
    card: mkLite('CS2_029', '火球术', 4),
    parents: [],
    related: [],
    outcomeGroups: [],
    relatedGroups: [{ labelKey: 'pop.related', cards: poolCards }],
    dynamic: null,
    followupDiscovers: []
  };
  const detailB = {
    querySide: 'me',
    card: mkLite('CS2_032', '烈焰风暴', 7),
    parents: [],
    related: [],
    outcomeGroups: [],
    relatedGroups: [{ labelKey: 'pop.related', cards: [mkLite('CS2_023', '奥术智慧', 3)] }],
    dynamic: null,
    followupDiscovers: []
  };
  window.__p6aScriptDetail = (which) => {
    const used = (window.__HM_CALLS__ || []).filter((c) => c.cmd === 'get_card_details').length;
    const d = which === 'B' ? detailB : detailA;
    window.__HM_SCRIPT__.get_card_details = [...Array(used).fill(null), ...Array(12).fill({ reply: d })];
    return used;
  };
  window.__p6aInstall = () => {
    const st = window.__HM_MOCK__.getState();
    const deckCards = (st.deck?.cards || []).slice();
    if (deckCards.length >= 2) {
      deckCards[0] = { ...deckCards[0], cardId: 'CS2_029', name: '火球术', cost: 4, remaining: 2, total: 2 };
      deckCards[1] = { ...deckCards[1], cardId: 'CS2_032', name: LONG_NAME, cost: 7, remaining: 1, total: 1 };
    }
    const oppPlayed = [
      { cardId: 'EX1_287', name: '法术反制', cost: 3, count: 1 },
      ...(st.opp?.played || []).slice(0, 3)
    ];
    window.__p6aScriptDetail('A');
    window.__HM_MOCK__.patchState({
      settings: {
        ...(st.settings || {}),
        clickThroughLocked: false,
        showDiscover: true,
        overlaySizeDeck: { w: 238, h: -1 },
        overlaySizeOpp: { w: 238, h: -1 }
      },
      deck: { ...(st.deck || {}), cards: deckCards },
      opp: { ...(st.opp || {}), played: oppPlayed },
      overlay: {
        ...(st.overlay || {}),
        panels: { ...(st.overlay?.panels || {}), deck: true, opp: true, secretCands: true }
      }
    });
    return true;
  };
  window.__p6aRect = (sel) => {
    const el = document.querySelector(sel);
    if (!el) return null;
    el.scrollIntoView({ block: 'nearest' });
    const r = el.getBoundingClientRect();
    const x = r.left + r.width / 2;
    const y = r.top + r.height / 2;
    const hit = document.elementFromPoint(x, y);
    return {
      x, y, w: r.width, h: r.height, sw: el.scrollWidth, cw: el.clientWidth,
      hit: !!hit && el.contains(hit),
      hitBy: hit ? `${hit.tagName}#${hit.id}.${String(hit.className || '')}` : null
    };
  };
  window.__p6aPool = () => {
    const el = document.getElementById('hm-pool-tooltip');
    const main = el?.querySelector('.hm-pool-main');
    const side = el?.querySelector('.hm-pool-side');
    const faces = side ? side.querySelectorAll('.hm-pool-face').length : 0;
    const active = document.activeElement;
    return {
      shown: !!el && !el.hidden,
      req: el?.getAttribute('data-played-request') || null,
      base: main?.getAttribute('data-base-card') || null,
      hasBack: !!el?.querySelector('.hm-pool-back-btn'),
      hasExpand: !!el?.querySelector('[data-pool-expand-group]'),
      faces,
      scrollTop: side ? side.scrollTop : 0,
      scrollHeight: side ? side.scrollHeight : 0,
      activeCard: active?.getAttribute?.('data-pool-card') || active?.getAttribute?.('data-card-id') || null,
      activeInsidePool: !!(el && active && el.contains(active))
    };
  };
  window.__p6aTip = () => {
    const t = document.getElementById('hm-tip');
    return { shown: !!t && !t.hidden && t.classList.contains('show'), text: t ? (t.textContent || '').trim() : '' };
  };
  window.__p6aScrollPoolBottom = () => {
    const side = document.querySelector('#hm-pool-tooltip .hm-pool-side');
    if (!side) return 0;
    side.scrollTop = side.scrollHeight;
    return side.scrollTop;
  };
  window.__p6aDispatchEsc = (alsoHost) => {
    const target = document.activeElement || window;
    target.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
    if (alsoHost) {
      const req = Number(document.getElementById('hm-pool-tooltip')?.getAttribute('data-played-request') || 0);
      if (req > 0) window.__HM_MOCK__.emit('overlay-played-pool-dismiss', { request: req, escape: true });
    }
    return true;
  };
  window.__p6aPinState = () => {
    const pop = document.getElementById('deck-tools-pop');
    const btn = pop?.querySelector('[data-pop-act="pin"]');
    return {
      popOpen: !!pop && !pop.classList.contains('hidden'),
      on: !!btn?.classList.contains('on'),
      pressed: btn?.getAttribute('aria-pressed') || null
    };
  };
  window.__p6aEchoDeckPin = (h) => {
    const st = window.__HM_MOCK__.getState();
    window.__HM_MOCK__.patchState({
      settings: { ...(st.settings || {}), overlaySizeDeck: { w: 238, h } }
    });
    return true;
  };
  window.__p6aSetDeckSize = (w, h) => {
    const st = window.__HM_MOCK__.getState();
    window.__HM_MOCK__.patchState({
      settings: { ...(st.settings || {}), clickThroughLocked: false, overlaySizeDeck: { w, h } }
    });
    return (window.__HM_CALLS__ || []).filter((c) => c.cmd === 'set_setting').length;
  };
  window.__p6aResizePatchesSince = (before) => {
    const calls = (window.__HM_CALLS__ || []).filter((c) => c.cmd === 'set_setting');
    return calls.slice(before).map((c) => (c.args || {}).patch || null);
  };
  window.__p6aPushDiscover = () => {
    const st = window.__HM_MOCK__.getState();
    window.__HM_MOCK__.patchState({
      settings: { ...(st.settings || {}), clickThroughLocked: false, showDiscover: true },
      discover: {
        sourceName: '雕文发现',
        cards: [
          {
            entityId: 7001, cardId: 'CS2_029', name: '火球术', cost: 4,
            wr: 58.6, wrN: 420, wrDelta: 4.2,
            conditionReady: { raw: '已满足发现就绪条件' }
          },
          { entityId: 7002, cardId: 'CS2_032', name: '烈焰风暴', cost: 7, wr: 54.1, wrN: 390, wrDelta: 0.4 },
          { entityId: 7003, cardId: 'CS2_023', name: '奥术智慧', cost: 3, wr: 51.8, wrN: 510, wrDelta: -1.1 }
        ]
      }
    });
    return true;
  };
  window.__p6aSecretRightClick = () => {
    const row = document.querySelector('#secret-cands .secret-row:not(.secret-known)[data-card-id]');
    if (!row) return null;
    const cid = row.getAttribute('data-card-id');
    const before = (window.__HM_CALLS__ || []).filter((c) => c.cmd === 'toggle_secret').length;
    row.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, button: 2 }));
    return { cid, before };
  };
  window.__p6aSecretRightClickAfter = (cid, before) => {
    const after = (window.__HM_CALLS__ || []).filter((c) => c.cmd === 'toggle_secret');
    const row = document.querySelector(`#secret-cands .secret-row[data-card-id="${cid}"]`);
    return {
      cid,
      sent: after.length > before,
      lastCardId: after.length ? after[after.length - 1]?.args?.cardId || null : null,
      excludedClass: !!row?.classList.contains('excluded')
    };
  };
  window.__p6aSecretLocked = () => {
    const st = window.__HM_MOCK__.getState();
    window.__HM_MOCK__.patchState({
      settings: { ...(st.settings || {}), clickThroughLocked: true }
    });
    return true;
  };
  window.__p6aSecretProbe = () => {
    const grip = document.querySelector('#secret-cands .secret-cands-grip');
    const title = document.querySelector('#secret-cands .secret-cands-title');
    const gcs = grip ? getComputedStyle(grip) : null;
    const tcs = title ? getComputedStyle(title) : null;
    const tr = title ? title.getBoundingClientRect() : null;
    return {
      locked: document.documentElement.getAttribute('data-locked'),
      gripOpacity: gcs?.opacity || null,
      gripPe: gcs?.pointerEvents || null,
      titleOpacity: tcs?.opacity || null,
      titleText: (title?.textContent || '').trim(),
      titleW: tr ? Math.round(tr.width) : 0,
      titleH: tr ? Math.round(tr.height) : 0
    };
  };
})()"#;

async fn move_center(tab: &Tab, sel: &str) -> R<Value> {
    let rect = tab.eval(&format!("window.__p6aRect({sel:?})")).await?;
    if rect.prop("hit").truthy() {
        mouse(
            tab,
            "mouseMoved",
            rect.prop("x").num(),
            rect.prop("y").num(),
            0,
        )
        .await?;
    }
    Ok(rect)
}

async fn mouse_click_count(tab: &Tab, ty: &str, x: f64, y: f64, buttons: i64, count: i64) -> R<()> {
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

async fn dblclick_at(tab: &Tab, x: f64, y: f64) -> R<()> {
    mouse_click_count(tab, "mouseMoved", x, y, 0, 0).await?;
    mouse_click_count(tab, "mousePressed", x, y, 1, 1).await?;
    mouse_click_count(tab, "mouseReleased", x, y, 0, 1).await?;
    mouse_click_count(tab, "mousePressed", x, y, 1, 2).await?;
    mouse_click_count(tab, "mouseReleased", x, y, 0, 2).await
}

async fn step_pool_core(tab: &Tab) -> R<Value> {
    let mut out = jobj! {};
    // P6A-01: 点击我方卡组首行钉住 #hm-pool-tooltip，再悬停对手行不得劫持
    tab.click("#deck-body .row[data-card-id='CS2_029']", true)
        .await?;
    tab.wait_for("window.__p6aPool().shown && window.__p6aPool().faces >= 24 && window.__p6aPool().hasExpand", WAIT_MS)
        .await
        .map_err(|e| format!("p01-init: {e} logs={:?}", tab.logs()))?;
    out.set("pinnedInit", tab.eval("window.__p6aPool()").await?);
    let opp_rect = move_center(tab, "#opp-panel .row[data-card-id]").await?;
    out.set("oppRect", opp_rect);
    raf_settle(tab, 320).await?;
    out.set("afterOppHover", tab.eval("window.__p6aPool()").await?);

    // P6A-03b: 钉住卡 A 时悬停无关卡 B 的超长截断名，#hm-tip 照常弹出
    let b_rect = move_center(tab, "#deck-body .row[data-card-id='CS2_032'] .name").await?;
    let b_tip_ok = if b_rect.prop("hit").truthy() {
        tab.wait_for("window.__p6aTip().shown", WAIT_MS)
            .await
            .is_ok()
    } else {
        false
    };
    out.set(
        "p6a03b",
        jobj! { "rect" => b_rect, "waited" => b_tip_ok, "tip" => tab.eval("window.__p6aTip()").await? },
    );
    mouse(tab, "mouseMoved", 960.0, 960.0, 0).await?;
    raf_settle(tab, STEP_MS).await?;

    // P6A-05: 滚到池底触发分页到 48 张，再点击「显示全部」：保留滚动位置且焦点落到第 49 张卡
    let _ = tab.eval("window.__p6aScrollPoolBottom()").await?;
    tab.wait_for("window.__p6aPool().faces === 48", WAIT_MS)
        .await
        .map_err(|e| format!("p05-page48: {e} logs={:?}", tab.logs()))?;
    let before_scroll = tab.eval("window.__p6aScrollPoolBottom()").await?;
    raf_settle(tab, 120).await?;
    tab.click("#hm-pool-tooltip [data-pool-expand-group]", true)
        .await?;
    tab.wait_for("window.__p6aPool().faces === 56", WAIT_MS)
        .await
        .map_err(|e| format!("p05-expand56: {e} logs={:?}", tab.logs()))?;
    raf_settle(tab, STEP_MS).await?;
    out.set(
        "p6a05",
        jobj! { "beforeScroll" => before_scroll, "after" => tab.eval("window.__p6aPool()").await? },
    );

    // P6A-07: 点击池内子卡钻取二级，再发 DOM Escape + 宿主重复 escape:true：只退一层且不双退关闭
    tab.eval("window.__p6aScriptDetail('B')").await?;
    tab.eval("(() => { const s = document.querySelector('#hm-pool-tooltip .hm-pool-side'); if (s) s.scrollTop = 0; })()")
        .await?;
    raf_settle(tab, 100).await?;
    tab.click("#hm-pool-tooltip [data-pool-card='CS2_032']", true)
        .await?;
    tab.wait_for(
        "window.__p6aPool().hasBack && window.__p6aPool().base === 'CS2_032'",
        WAIT_MS,
    )
    .await
    .map_err(|e| format!("p07-drill: {e} logs={:?}", tab.logs()))?;
    out.set("drilled", tab.eval("window.__p6aPool()").await?);
    tab.eval("window.__p6aDispatchEsc(true)").await?;
    raf_settle(tab, STEP_MS).await?;
    out.set("afterEscOne", tab.eval("window.__p6aPool()").await?);

    // P6A-04: 焦点置于池内关闭按钮，超过 80ms 去重窗后按 Escape，关闭浮层且焦点还给触发行
    tab.eval("document.querySelector('#hm-pool-tooltip .hm-pool-close')?.focus()")
        .await?;
    sleep(130).await;
    let before_close = tab.eval("window.__p6aPool()").await?;
    tab.eval("window.__p6aDispatchEsc(false)").await?;
    raf_settle(tab, STEP_MS).await?;
    out.set(
        "p6a04",
        jobj! { "before" => before_close, "after" => tab.eval("window.__p6aPool()").await? },
    );
    out.set("hoverEsc", step_pool_hover_esc(tab).await?);
    Ok(out)
}

async fn step_pool_hover_esc(tab: &Tab) -> R<Value> {
    // R18.1-01: 悬停态（非钉住）#hm-pool-tooltip 按 Escape 干净隐藏，不因 close_played 提前清空状态导致僵死
    mouse(tab, "mouseMoved", 960.0, 960.0, 0).await?;
    raf_settle(tab, STEP_MS).await?;
    sleep(130).await;
    tab.eval("window.__p6aScriptDetail('A')").await?;
    let hover_rect = move_center(tab, "#deck-body .row[data-card-id='CS2_029']").await?;
    let hover_waited = if hover_rect.prop("hit").truthy() {
        tab.wait_for(
            "window.__p6aPool().shown && !window.__p6aPool().req",
            WAIT_MS,
        )
        .await
        .is_ok()
    } else {
        false
    };
    let hover_before_esc = tab.eval("window.__p6aPool()").await?;
    tab.eval("window.__p6aDispatchEsc(false)").await?;
    raf_settle(tab, STEP_MS).await?;
    let hover_after_esc = tab.eval("window.__p6aPool()").await?;
    mouse(tab, "mouseMoved", 960.0, 960.0, 0).await?;
    raf_settle(tab, STEP_MS).await?;
    Ok(jobj! {
        "rect" => hover_rect,
        "waited" => hover_waited,
        "before" => hover_before_esc,
        "after" => hover_after_esc
    })
}

async fn step_resize_dblclick(tab: &Tab) -> R<Value> {
    let before = tab.eval("window.__p6aSetDeckSize(320, 420)").await?.num() as i64;
    raf_settle(tab, STEP_MS).await?;
    let rect = tab
        .eval("window.__p6aRect('#deck-panel > .resize-grip')")
        .await?;
    if rect.prop("hit").truthy() {
        dblclick_at(tab, rect.prop("x").num(), rect.prop("y").num()).await?;
    }
    raf_settle(tab, STEP_MS).await?;
    let patches = tab
        .eval(&format!("window.__p6aResizePatchesSince({before})"))
        .await?;
    tab.eval("window.__p6aSetDeckSize(238, -1)").await?;
    raf_settle(tab, STEP_MS).await?;
    Ok(jobj! { "rect" => rect, "patches" => patches })
}

async fn step_tools_pop(tab: &Tab) -> R<Value> {
    tab.click("#deck-tool-adjust", true).await?;
    raf_settle(tab, STEP_MS).await?;
    let init = tab.eval("window.__p6aPinState()").await?;
    tab.click("#deck-tools-pop [data-pop-act='pin']", true)
        .await?;
    raf_settle(tab, STEP_MS).await?;
    let toggled_on = tab.eval("window.__p6aPinState()").await?;
    tab.eval("window.__p6aEchoDeckPin(420)").await?;
    raf_settle(tab, STEP_MS).await?;
    let after_echo = tab.eval("window.__p6aPinState()").await?;
    tab.click("#deck-tools-pop [data-pop-act='pin']", true)
        .await?;
    raf_settle(tab, STEP_MS).await?;
    let toggled_off = tab.eval("window.__p6aPinState()").await?;
    tab.eval("window.__p6aDispatchEsc(false)").await?;
    raf_settle(tab, STEP_MS).await?;
    let after_esc = tab.eval("window.__p6aPinState()").await?;
    Ok(jobj! {
        "init" => init,
        "on" => toggled_on,
        "echo" => after_echo,
        "off" => toggled_off,
        "esc" => after_esc
    })
}

async fn step_secrets_and_discover(tab: &Tab) -> R<Value> {
    // P6A-08: 右键奥秘候选行切换排除态且不滞留 #hm-tip
    let _ = move_center(
        tab,
        "#secret-cands .secret-row:not(.secret-known)[data-card-id]",
    )
    .await?;
    raf_settle(tab, 200).await?;
    let rclick_start = tab.eval("window.__p6aSecretRightClick()").await?;
    raf_settle(tab, STEP_MS).await?;
    let cid = rclick_start.prop("cid").as_str().unwrap_or_default();
    let before = rclick_start.prop("before").num() as i64;
    let rclick = tab
        .eval(&format!(
            "window.__p6aSecretRightClickAfter({cid:?}, {before})"
        ))
        .await?;
    let rclick_tip = tab.eval("window.__p6aTip()").await?;
    // 移到视口空白角（避免落进 #secret-cands 展开的大池内部触发悬停桥接），待悬停池收起后再测发现舞台
    mouse(tab, "mouseMoved", 10.0, 10.0, 0).await?;
    let _ = tab.wait_for("!window.__p6aPool().shown", WAIT_MS).await;
    raf_settle(tab, STEP_MS).await?;

    // P6A-03a: 发现舞台悬停统计卡打开池后，移入 .discover-pill.ready 仍可显示就绪条件 #hm-tip
    tab.eval("window.__p6aScriptDetail('A')").await?;
    tab.eval("window.__p6aPushDiscover()").await?;
    tab.wait_for(
        "!!document.querySelector('#discover-stage .discover-pill.ready')",
        WAIT_MS,
    )
    .await
    .map_err(|e| format!("p03a-discover: {e} logs={:?}", tab.logs()))?;
    raf_settle(tab, STEP_MS).await?;
    let stats_rect = move_center(tab, "#discover-stage .discover-card-stats").await?;
    let pool_opened = if stats_rect.prop("hit").truthy() {
        tab.wait_for("window.__p6aPool().shown", WAIT_MS)
            .await
            .is_ok()
    } else {
        false
    };
    let pill_rect = move_center(tab, "#discover-stage .discover-pill.ready").await?;
    let pill_waited = if pill_rect.prop("hit").truthy() {
        tab.wait_for("window.__p6aTip().shown", WAIT_MS)
            .await
            .is_ok()
    } else {
        false
    };
    let pill_tip = tab.eval("window.__p6aTip()").await?;

    // P6A-02: 锁定态下 .secret-cands-grip 淡出穿透，.secret-cands-title 保持可见
    tab.eval("window.__p6aSecretLocked()").await?;
    raf_settle(tab, STEP_MS).await?;
    let locked_secret = tab.eval("window.__p6aSecretProbe()").await?;

    Ok(jobj! {
        "p6a08" => jobj! { "rclick" => rclick, "tip" => rclick_tip },
        "p6a03a" => jobj! { "statsRect" => stats_rect, "poolOpened" => pool_opened, "rect" => pill_rect, "waited" => pill_waited, "tip" => pill_tip },
        "p6a02" => locked_secret
    })
}

fn check(bad: &mut Vec<String>, ok: bool, msg: impl FnOnce() -> String) {
    if !ok {
        bad.push(msg());
    }
}

fn judge_p6a(res: &Value) -> Vec<String> {
    let mut bad = Vec::new();
    let pool = res.prop("pool");
    check(
        &mut bad,
        pool.at(&["oppRect", "hit"]).truthy()
            && pool.at(&["pinnedInit", "shown"]).truthy()
            && pool.at(&["pinnedInit", "base"]).as_str() == Some("CS2_029")
            && pool.at(&["afterOppHover", "shown"]).truthy()
            && pool.at(&["afterOppHover", "base"]).as_str() == Some("CS2_029"),
        || {
            format!(
                "P6A-01 钉住池被对手悬停劫持或对手行未命中：{}",
                pool.to_compact()
            )
        },
    );
    let p03b = pool.prop("p6a03b");
    check(
        &mut bad,
        p03b.prop("waited").truthy()
            && p03b.at(&["tip", "shown"]).truthy()
            && p03b
                .at(&["tip", "text"])
                .as_str()
                .is_some_and(|t| t.contains("拉格纳罗斯")),
        || {
            format!(
                "P6A-03b 钉住卡 A 不得抑制无关卡 B 提示：{}",
                p03b.to_compact()
            )
        },
    );
    let p05 = pool.prop("p6a05");
    let before_scroll = p05.prop("beforeScroll").num();
    let after_scroll = p05.at(&["after", "scrollTop"]).num();
    check(
        &mut bad,
        before_scroll > 50.0
            && p05.at(&["after", "faces"]).num() as i64 == 56
            && after_scroll >= (before_scroll - 48.0).max(1.0)
            && p05.at(&["after", "activeCard"]).as_str() == Some("P6A_T48"),
        || format!("P6A-05 展开全量池丢失滚动或焦点：{}", p05.to_compact()),
    );
    let esc_one = pool.prop("afterEscOne");
    check(
        &mut bad,
        pool.at(&["drilled", "hasBack"]).truthy()
            && esc_one.prop("shown").truthy()
            && !esc_one.prop("hasBack").truthy()
            && esc_one.prop("base").as_str() == Some("CS2_029"),
        || {
            format!(
                "P6A-07 Escape 未按单层退栈或被宿主事件双退：{}",
                esc_one.to_compact()
            )
        },
    );
    let p04 = pool.prop("p6a04");
    check(
        &mut bad,
        p04.at(&["before", "activeInsidePool"]).truthy()
            && !p04.at(&["after", "shown"]).truthy()
            && p04.at(&["after", "activeCard"]).as_str() == Some("CS2_029"),
        || format!("P6A-04 关闭浮层未归还焦点到触发行：{}", p04.to_compact()),
    );
    let hover_esc = pool.prop("hoverEsc");
    check(
        &mut bad,
        hover_esc.at(&["rect", "hit"]).truthy()
            && hover_esc.prop("waited").truthy()
            && hover_esc.at(&["before", "shown"]).truthy()
            && hover_esc.at(&["before", "req"]).is_null()
            && !hover_esc.at(&["after", "shown"]).truthy(),
        || {
            format!(
                "R18.1-01 悬停态 #hm-pool-tooltip 按 Escape 未干净关闭：{}",
                hover_esc.to_compact()
            )
        },
    );

    let resize = res.prop("resize");
    let patches = resize.prop("patches").items();
    let reset_ok = patches.len() == 1
        && patches[0].at(&["overlaySizeDeck", "w"]).num() == -1.0
        && patches[0].at(&["overlaySizeDeck", "h"]).num() == -1.0;
    check(
        &mut bad,
        resize.at(&["rect", "hit"]).truthy() && reset_ok,
        || {
            format!(
                "R18.1-02 原地双击 .resize-grip 未发出干净 overlaySizeDeck 复位：{}",
                resize.to_compact()
            )
        },
    );

    let tools = res.prop("tools");
    check(
        &mut bad,
        tools.at(&["init", "popOpen"]).truthy()
            && !tools.at(&["init", "on"]).truthy()
            && tools.at(&["init", "pressed"]).as_str() == Some("false")
            && tools.at(&["on", "on"]).truthy()
            && tools.at(&["on", "pressed"]).as_str() == Some("true")
            && tools.at(&["echo", "on"]).truthy()
            && tools.at(&["echo", "pressed"]).as_str() == Some("true")
            && !tools.at(&["off", "on"]).truthy()
            && tools.at(&["off", "pressed"]).as_str() == Some("false")
            && !tools.at(&["esc", "popOpen"]).truthy(),
        || {
            format!(
                "P6A-06/15 调整弹层钉住高度同步或 Esc 收起异常：{}",
                tools.to_compact()
            )
        },
    );

    let sd = res.prop("sd");
    let p08 = sd.prop("p6a08");
    check(
        &mut bad,
        p08.at(&["rclick", "sent"]).truthy()
            && p08.at(&["rclick", "excludedClass"]).truthy()
            && !p08.at(&["tip", "shown"]).truthy(),
        || {
            format!(
                "P6A-08 右键奥秘行未切换排除或滞留 #hm-tip：{}",
                p08.to_compact()
            )
        },
    );
    let p03a = sd.prop("p6a03a");
    check(
        &mut bad,
        p03a.prop("poolOpened").truthy()
            && p03a.prop("waited").truthy()
            && p03a.at(&["tip", "shown"]).truthy()
            && p03a
                .at(&["tip", "text"])
                .as_str()
                .is_some_and(|t| t.contains("已满足发现就绪条件")),
        || {
            format!(
                "P6A-03a 发现舞台就绪胶囊气泡被池浮窗抑制：{}",
                p03a.to_compact()
            )
        },
    );
    let p02 = sd.prop("p6a02");
    check(
        &mut bad,
        p02.prop("locked").as_str() == Some("true")
            && p02.prop("gripOpacity").as_str() == Some("0")
            && p02.prop("gripPe").as_str() == Some("none")
            && p02.prop("titleOpacity").as_str() == Some("1")
            && !p02
                .prop("titleText")
                .as_str()
                .unwrap_or_default()
                .is_empty()
            && p02.prop("titleW").num() > 0.0,
        || {
            format!(
                "P6A-02 锁定态奥秘标题未保持可见或拖柄未穿透：{}",
                p02.to_compact()
            )
        },
    );
    let crash = res.prop("crash");
    check(&mut bad, crash.items().is_empty(), || {
        format!("页面报错：{}", crash.to_compact())
    });
    bad
}

impl Smoke {
    pub(in crate::smoke) async fn p6a_interactions(&self) -> R<Outcome> {
        let res = self
            .with_page(
                "ovl-constructed",
                OpenOpts {
                    page_overlay: true,
                    ..OpenOpts::main(1920, 1080, "zh-CN")
                },
                async |tab: &Tab| {
                    tab.wait_for(
                        "document.documentElement.hasAttribute('data-overlay-ready')",
                        10_000,
                    )
                    .await?;
                    raf_settle(tab, STEP_MS).await?;
                    tab.eval(P6A_JS).await?;
                    tab.eval("window.__p6aInstall()").await?;
                    raf_settle(tab, STEP_MS).await?;
                    let pool = step_pool_core(tab).await?;
                    let tools = step_tools_pop(tab).await?;
                    let resize = step_resize_dblclick(tab).await?;
                    let sd = step_secrets_and_discover(tab).await?;
                    Ok(jobj! {
                        "pool" => pool,
                        "tools" => tools,
                        "resize" => resize,
                        "sd" => sd,
                        "crash" => strs(crash_logs(tab))
                    })
                },
            )
            .await?;
        let bad = judge_p6a(&res);
        Ok(outcome(
            bad.is_empty(),
            jobj! { "steps" => res, "bad" => strs(bad) },
            "Pass 6 Part A（P6A-01..08）核心交互在真实 Chromium WASM DOM 下全部通过且无运行期异常",
        ))
    }
}
