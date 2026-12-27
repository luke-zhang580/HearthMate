//! 布局类源码锁迁来的悬浮层冒烟（`xtask/src/locks/{overlay_ui,overlay_units,shell_fixes,dom_i18n}.rs` 里锁 CSS 写法与
//! hm-ui 源码字面量、间接守悬浮层布局 / 交互的那几条）：起页同 [`super::wovl`]（回放夹具第 0 帧，留牌期、两块面板都开），
//! 改帧走 `__hmPush`，量层叠之后的计算样式、几何与命中。
//!
//! - LAYOUT-OVL-LOCK：锁定态契约三个拖柄选择器各有拖柄且都淡出、不接指针，拉伸把手收起，标题行锁标是带锁图标、不挂
//!   aria-hidden 的按钮；按住 Alt（宿主 `overlay-peek`）时锁标换强调色并接指针、面板描强调线、主播遮罩不描；
//!   解锁态开锁角标的说明是当前语言的 `overlay.unlockedTip`；
//! - LAYOUT-OVL-PANEL：第 2 档宿主节点都在、窄面板配超长卡组名 / 超长告警时标题与告警行单行省略不撑宽面板、HUD 胶囊组
//!   塞满时被挤窄且单行内整枚折走、卡牌行插图按行高贴右且淡出站点跟 `--art-w`、全页没有 backdrop-filter；
//! - LAYOUT-OVL-STAGE：留牌舞台与对手手牌标记层的空白处点击穿透、拖柄可拖且松手落盘到各自的键、评分行在 16vh 且评分格接指针、
//!   标记胶囊横排全圆角且缩放绕中心、胶囊里宝石 / 卡名 / 回合三格与面板行通道的计算样式、舞台不夹宽不整体 transform；奥秘候选浮窗穿透且落在
//!   屏幕中线右侧、11vh 起最高 20vh；
//! - LAYOUT-OVL-SOLO：独立面板窗的面板去掉圆角 / 边框 / 投影，整窗打底可拖、面板挖回、标题栏可拖、大图不可拖。

use hm_contract::overlay::OVERLAY_DRAG_HANDLE_SELS;

use super::{crash_logs, mouse, outcome, raf_settle, strs};
use crate::browser::{sleep, Tab, R};
use crate::jobj;
use crate::json::{self, JsExt};
use crate::smoke::checks::Outcome;
use crate::smoke::{OpenOpts, Smoke};
use serde_json::Value;

/// 每次推帧 / 操作后的稳定时长（rAF 两拍之后再等）。
const STEP_MS: u64 = 250;

/// 标题行带锁标 / 开锁角标的三块面板（战棋面板在回放里不显示，只核属性与计算样式）。
const PANELS: [&str; 3] = ["deck-panel", "opp-panel", "bg-panel"];

/// 量胶囊落点时推的「悬浮层大小」（≠ 1 才看得出缩放是否绕胶囊中心）。
const CHIP_SCALE: f64 = 1.25;

/// 锁定态与窥视态探针（`__lyLock()`）：三枚拖柄（契约表，`window.__HM_HANDLES__` 注入）按选择器分组的计算
/// opacity / pointer-events、两块面板直属拉伸把手的 display、三块面板标题行锁标的标签 / 图标 / aria-hidden / 字色 /
/// display / pointer-events / 中心点命中、卡组面板与主播遮罩的 outline、开锁角标说明；`accent` / `accentLine` 是在卡组
/// 面板里挂探针解出的 `--hm-accent` / `--hm-accent-line` 计算色。
const LOCK_PROBE_JS: &str = r##"(() => {
  const cs = (el) => getComputedStyle(el);
  const tone = (host, v) => { if (!host) return null; const i = document.createElement('i'); i.style.color = `var(${v})`;
    host.appendChild(i); const c = cs(i).color; i.remove(); return c; };
  window.__lyLock = () => {
    const handles = window.__HM_HANDLES__.map((sel) => ({ sel, els: [...document.querySelectorAll(sel)]
      .map((el) => ({ cls: el.className.baseVal ?? el.className, opacity: cs(el).opacity, pe: cs(el).pointerEvents })) }));
    const grips = ['deck-panel', 'opp-panel'].map((id) => {
      const g = document.querySelector(`#${id} > .resize-grip`);
      return { id, display: g ? cs(g).display : null };
    });
    const badges = ['deck-panel', 'opp-panel', 'bg-panel'].map((id) => {
      const b = document.querySelector(`#${id} .panel-title-row .lock-badge`);
      if (!b) return { id, missing: true };
      const r = b.getBoundingClientRect();
      const el = r.width > 0 ? document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2) : null;
      return { id, tag: b.tagName.toLowerCase(), icon: !!b.querySelector('use[href="#i-lock"]'),
        ariaHidden: b.hasAttribute('aria-hidden'), color: cs(b).color, display: cs(b).display, pe: cs(b).pointerEvents,
        hit: !!el && b.contains(el) };
    });
    const panel = document.getElementById('deck-panel');
    const mask = document.getElementById('streamer-mask');
    const unlocks = ['deck-panel', 'opp-panel', 'bg-panel'].map((id) => {
      const u = document.querySelector(`#${id} .panel-title-row .unlock-badge`);
      return { id, shown: !!u && u.getClientRects().length > 0 && cs(u).display !== 'none', tip: u ? u.getAttribute('data-tip') : null };
    });
    return {
      locked: document.documentElement.getAttribute('data-locked'),
      peek: document.documentElement.getAttribute('data-peek'),
      handles, grips, badges,
      outline: panel ? { style: cs(panel).outlineStyle, width: cs(panel).outlineWidth, color: cs(panel).outlineColor } : null,
      maskOutline: mask ? cs(mask).outlineStyle : null,
      accent: tone(panel, '--hm-accent'), accentLine: tone(panel, '--hm-accent-line'),
      unlocks,
      unlockedTip: window.__HM_SCENARIO__.state.i18n['overlay.unlockedTip'] ?? null,
    };
  };
})();"##;

impl Smoke {
    /// 锁定态 / 窥视态 / 解锁态下的拖柄、拉伸把手、标题行锁标与开锁角标（见模块头）；点锁标解锁的行为在
    /// `wovl_lock` 的锁定角标场景里断言。
    pub(in crate::smoke) async fn layout_ovl_lock(&self) -> R<Outcome> {
        let en_tip = crate::smoke::scenarios::load_json(&self.repo, "locales/en-US.json")?
            .prop("overlay.unlockedTip")
            .clone();
        let handles: Vec<Value> = OVERLAY_DRAG_HANDLE_SELS
            .iter()
            .map(|s| json::js(*s))
            .collect();
        let init = vec![
            format!(
                "window.__HM_HANDLES__ = {};",
                Value::Array(handles).to_compact()
            ),
            LOCK_PROBE_JS.to_owned(),
        ];
        let steps = self
            .with_wasm_overlay_opts(jobj! {}, init, false, async |tab: &Tab| {
                let mut steps = jobj! {};
                steps.set("unlocked", tab.eval("window.__lyLock()").await?);
                tab.eval("window.__hmPush((s) => ({ ...s, settings: { ...s.settings, clickThroughLocked: true } }))")
                    .await?;
                raf_settle(tab, STEP_MS).await?;
                steps.set("locked", tab.eval("window.__lyLock()").await?);
                tab.eval("window.__HM_MOCK__.emit('overlay-peek', true)")
                    .await?;
                raf_settle(tab, STEP_MS).await?;
                steps.set("peek", tab.eval("window.__lyLock()").await?);
                tab.eval("window.__HM_MOCK__.emit('overlay-peek', false)")
                    .await?;
                raf_settle(tab, STEP_MS).await?;
                steps.set("peekOff", tab.eval("window.__lyLock()").await?);
                steps.set("crash", strs(crash_logs(tab)));
                Ok(steps)
            })
            .await?;
        let mut bad = judge_lock(&steps);
        if !en_tip.as_str().is_some_and(|t| !t.trim().is_empty()) {
            bad.push(format!(
                "英文词典的 overlay.unlockedTip 为空：{}",
                en_tip.to_compact()
            ));
        }
        Ok(outcome(
            bad.is_empty(),
            jobj! { "steps" => steps, "enUnlockedTip" => en_tip, "bad" => strs(bad) },
            "解锁态：卡组 / 对手面板标题行的开锁角标露出，三块面板（含不显示的战棋面板）开锁角标 data-tip = 当前词典 overlay.unlockedTip（英文词典该条也非空）；\
             锁定后：契约 OVERLAY_DRAG_HANDLE_SELS 三个选择器各至少匹配一枚拖柄、全部 opacity 0 且不接指针，两块面板直属 .resize-grip display:none，\
             三块面板标题行锁标是 button、内含 use[href=#i-lock]、不挂 aria-hidden、计算 display 不为 none、字色不是强调色；\
             宿主 overlay-peek=true 时 html[data-peek=true]、三枚锁标字色 = --hm-accent 且接指针，卡组 / 对手两枚中心点命中自己，\
             卡组面板 outline 1px solid、颜色 = --hm-accent-line，#streamer-mask 不描（outline-style none）；overlay-peek=false 后 data-peek 摘掉",
        ))
    }
}

fn judge_lock(s: &Value) -> Vec<String> {
    let mut bad = Vec::new();
    let un = s.prop("unlocked");
    let tip = un.prop("unlockedTip");
    if tip.is_nullish() || tip.as_str() == Some("") {
        bad.push("词典里没有 overlay.unlockedTip（场景不成立）".to_owned());
    }
    let unlocks = un.prop("unlocks").items();
    if unlocks.len() != PANELS.len() {
        bad.push(format!(
            "开锁角标探针应回三块面板：{}",
            un.prop("unlocks").to_compact()
        ));
    }
    for u in unlocks {
        // 战棋面板在回放里不显示，只核说明属性
        let must_show = u.prop("id").as_str() != Some("bg-panel");
        if (must_show && !u.prop("shown").truthy()) || !u.prop("tip").same(tip) {
            bad.push(format!(
                "解锁态开锁角标没露出或说明不是 overlay.unlockedTip：{}",
                u.to_compact()
            ));
        }
    }
    let locked = s.prop("locked");
    if locked.prop("locked").as_str() != Some("true") {
        bad.push(format!(
            "推锁定帧后 html[data-locked] 不是 true：{}",
            locked.prop("locked").to_compact()
        ));
    }
    let groups = locked.prop("handles").items();
    if groups.len() != OVERLAY_DRAG_HANDLE_SELS.len() {
        bad.push(format!(
            "拖柄探针只回了 {} 组（契约 {} 个选择器）",
            groups.len(),
            OVERLAY_DRAG_HANDLE_SELS.len()
        ));
    }
    for g in groups {
        let els = g.prop("els").items();
        if els.is_empty() {
            bad.push(format!(
                "锁定帧里拖柄选择器 {} 一枚都没匹配到（该拖柄没渲染）",
                g.prop("sel").to_compact()
            ));
        }
        for h in els {
            if h.prop("opacity").as_str() != Some("0") || h.prop("pe").as_str() != Some("none") {
                bad.push(format!("锁定态拖柄没淡出 / 仍接指针：{}", h.to_compact()));
            }
        }
    }
    for g in locked.prop("grips").items() {
        if g.prop("display").as_str() != Some("none") {
            bad.push(format!("锁定态拉伸把手没收起：{}", g.to_compact()));
        }
    }
    let badges = locked.prop("badges").items();
    if badges.len() != PANELS.len() {
        bad.push(format!(
            "锁标探针应回三块面板：{}",
            locked.prop("badges").to_compact()
        ));
    }
    for b in badges {
        if b.prop("missing").truthy()
            || b.prop("tag").as_str() != Some("button")
            || !b.prop("icon").truthy()
            || b.prop("ariaHidden").truthy()
            || b.prop("display").as_str() == Some("none")
        {
            bad.push(format!(
                "锁定态标题行锁标应是可见的 button、带 #i-lock 图标、不挂 aria-hidden：{}",
                b.to_compact()
            ));
        }
        if b.prop("color").is_nullish() || b.prop("color").same(locked.prop("accent")) {
            bad.push(format!(
                "锁定态（未窥视）锁标字色不该已是强调色 {}：{}",
                locked.prop("accent").to_compact(),
                b.to_compact()
            ));
        }
    }
    let peek = s.prop("peek");
    let accent = peek.prop("accent");
    if peek.prop("peek").as_str() != Some("true") || accent.is_nullish() {
        bad.push(format!(
            "overlay-peek=true 后 html[data-peek] 不是 true 或强调色没解出：peek={} accent={}",
            peek.prop("peek").to_compact(),
            accent.to_compact()
        ));
    }
    for b in peek.prop("badges").items() {
        // 战棋面板不显示，量不到命中，只核计算样式
        let must_hit = b.prop("id").as_str() != Some("bg-panel");
        if !b.prop("color").same(accent)
            || b.prop("pe").as_str() != Some("auto")
            || (must_hit && !b.prop("hit").truthy())
        {
            bad.push(format!(
                "按住 Alt（overlay-peek）时锁标应换强调色 {}、接指针且中心点命中自己：{}",
                accent.to_compact(),
                b.to_compact()
            ));
        }
    }
    let outline = peek.prop("outline");
    let accent_line = peek.prop("accentLine");
    if outline.prop("style").as_str() != Some("solid")
        || outline.prop("width").as_str() != Some("1px")
        || accent_line.is_nullish()
        || !outline.prop("color").same(accent_line)
    {
        bad.push(format!(
            "按住 Alt 时卡组面板应描 1px solid --hm-accent-line（{}）：{}",
            accent_line.to_compact(),
            outline.to_compact()
        ));
    }
    if peek.prop("maskOutline").as_str() != Some("none") {
        bad.push(format!(
            "按住 Alt 时主播遮罩不该描边（或没找到 #streamer-mask）：{}",
            peek.prop("maskOutline").to_compact()
        ));
    }
    if !s.at(&["peekOff", "peek"]).is_nullish() {
        bad.push(format!(
            "overlay-peek=false 后 data-peek 没摘：{}",
            s.at(&["peekOff", "peek"]).to_compact()
        ));
    }
    if !s.prop("crash").items().is_empty() {
        bad.push(format!("页面报错：{}", s.prop("crash").to_compact()));
    }
    bad
}

/// 面板探针（`__lyPanel()`）：第 2 档宿主节点、卡组面板标题 / 告警行 / HUD 胶囊组的几何与省略、卡牌行插图与淡出宽、
/// 全页 backdrop-filter。
const PANEL_PROBE_JS: &str = r#"(() => {
  const cs = (el) => getComputedStyle(el);
  const box = (el) => { if (!el) return null; const r = el.getBoundingClientRect();
    const f = (v) => Math.round(v * 10) / 10; return { l: f(r.left), t: f(r.top), r: f(r.right), b: f(r.bottom), w: f(r.width), h: f(r.height) }; };
  window.__lyPanel = () => {
    const nodes = {};
    for (const id of ['deck-panel', 'opp-panel']) {
      const p = document.getElementById(id);
      nodes[id] = ['panel-title-row', 'panel-sub-row', 'panel-tools', 'tools-pop', 'resize-grip', 'klass-dot', 'alert-line', 'counter-more']
        .filter((c) => !p || !p.querySelector('.' + c));
    }
    const panel = document.getElementById('deck-panel');
    const title = document.getElementById('deck-title');
    const oppTitle = document.getElementById('opp-title');
    const sub = document.getElementById('deck-sub');
    const alert = document.getElementById('deck-alert');
    const txt = alert && alert.querySelector('.txt');
    const pills = panel ? [...panel.querySelectorAll('.hud-pills, #deck-hp')].filter((p) => p.getClientRects().length > 0) : [];
    const row = [...document.querySelectorAll('#deck-body .row[data-card-id]')].find((r) => r.getClientRects().length > 0);
    let art = null;
    if (row) {
      const shade = row.querySelector('.shade');
      let artW = null;
      if (shade) {
        const p = document.createElement('i');
        p.style.position = 'absolute';
        p.style.width = 'var(--art-w)';
        shade.appendChild(p);
        artW = Math.round(p.getBoundingClientRect().width * 10) / 10;
        p.remove();
      }
      let shadeArt = null;
      if (shade) {
        const before = cs(shade).backgroundImage;
        const keep = shade.style.getPropertyValue('--art-w');
        shade.style.setProperty('--art-w', '100px');
        const forced = cs(shade).backgroundImage;
        if (keep) shade.style.setProperty('--art-w', keep); else shade.style.removeProperty('--art-w');
        shadeArt = { changed: before !== forced, forced };
      }
      art = { size: cs(row).backgroundSize, pos: cs(row).backgroundPosition, h: box(row).h, artW, shadeArt };
    }
    const blurred = [...document.querySelectorAll('*')].filter((el) => cs(el).backdropFilter !== 'none').map((el) => el.id || el.className);
    const clip = (el) => ({ to: cs(el).textOverflow, ox: cs(el).overflowX, ws: cs(el).whiteSpace });
    return {
      missing: nodes,
      panel: box(panel), panelLayoutW: panel ? panel.offsetWidth : null,
      oppLayoutW: (document.getElementById('opp-panel') || {}).offsetWidth ?? null,
      title: title ? { box: box(title), sw: title.scrollWidth, cw: title.clientWidth, fs: parseFloat(cs(title).fontSize), ...clip(title) } : null,
      oppTitle: oppTitle ? { sw: oppTitle.scrollWidth, cw: oppTitle.clientWidth } : null,
      sub: box(sub),
      alert: alert ? { shown: !alert.classList.contains('hidden') && alert.getClientRects().length > 0, box: box(alert),
        lh: parseFloat(cs(alert).lineHeight) || 0, txtSw: txt ? txt.scrollWidth : null, txtCw: txt ? txt.clientWidth : null,
        txt: txt ? clip(txt) : null } : null,
      pills: pills.map((p) => ({ id: p.id || p.className, box: box(p), kids: p.children.length })),
      art, blurred,
    };
  };
  // 往 #deck-hp / #opp-hp 各塞 8 枚长胶囊，量胶囊组是否被挤窄、单行折走、不越出面板，标题是否守住下限；量完摘掉
  window.__lySqueeze = () => {
    const out = {};
    for (const [hostId, titleId, panelId] of [['deck-hp', 'deck-title', 'deck-panel'], ['opp-hp', 'opp-title', 'opp-panel']]) {
      const host = document.getElementById(hostId);
      const title = document.getElementById(titleId);
      const panel = document.getElementById(panelId);
      if (!host || !title || !panel) { out[hostId] = { missing: true }; continue; }
      const wasHidden = host.classList.contains('hidden');
      host.classList.remove('hidden');
      const added = [];
      for (let i = 0; i < 8; i += 1) {
        const s = document.createElement('span');
        s.className = 'hud-pill';
        s.textContent = `Armor ${10 + i} · Spell Damage +${i}`;
        host.appendChild(s);
        added.push(s);
      }
      const pillsW = added.reduce((n, s) => n + s.getBoundingClientRect().width, 0);
      const hb = box(host);
      // 折到首行之下的最后一枚：被裁掉时它中心打不中它自己（首行第一枚的命中只作参照记下）
      const hitOwn = (el) => { const r = el.getBoundingClientRect();
        const x = r.left + r.width / 2, y = r.top + r.height / 2;
        if (x < 0 || y < 0 || x >= innerWidth || y >= innerHeight) return null;
        const at = document.elementFromPoint(x, y); return !!at && el.contains(at); };
      const last = added[added.length - 1];
      out[hostId] = { host: hb, ch: host.clientHeight, sh: host.scrollHeight, pillsW: Math.round(pillsW * 10) / 10,
        overflowY: cs(host).overflowY, firstHit: hitOwn(host.firstElementChild), lastHit: hitOwn(last),
        lastBelow: last.getBoundingClientRect().top >= host.getBoundingClientRect().bottom - 0.5,
        panelR: box(panel).r, title: { w: box(title).w, fs: parseFloat(cs(title).fontSize), sw: title.scrollWidth, cw: title.clientWidth } };
      added.forEach((s) => s.remove());
      if (wasHidden) host.classList.add('hidden');
    }
    return out;
  };
})();"#;

/// 超长卡组名 + 超长告警 + 面板宽 280（窄面板）。
const LONG_TEXT_PUSH: &str = r#"window.__hmPush((s) => ({ ...s,
  deck: { ...s.deck, name: 'Highlander Reno Mage — Legend #412 list updated after the latest balance patch (copy 3)' },
  deckPanel: { ...s.deckPanel, alerts: [{ tone: 'warn', text: { raw: 'Deck tracking paused: the game log stopped updating for more than thirty seconds, check that the Hearthstone log config is still in place' } }] },
  settings: { ...s.settings, overlaySizeDeck: { ...(s.settings.overlaySizeDeck || {}), w: 280, h: -1 },
    overlaySizeOpp: { ...(s.settings.overlaySizeOpp || {}), w: 280, h: -1 } } }))"#;

impl Smoke {
    /// 第 2 档节点、窄面板配长标题 / 长告警时单行省略不撑宽、HUD 胶囊组塞满时挤窄并裁掉折走的胶囊、卡牌行插图与淡出
    /// （见模块头）；另量全页 backdrop-filter 都是 none。
    pub(in crate::smoke) async fn layout_ovl_panel(&self) -> R<Outcome> {
        let steps = self
            .with_wasm_overlay_opts(jobj! {}, vec![PANEL_PROBE_JS.to_owned()], false, async |tab: &Tab| {
                let mut steps = jobj! {};
                steps.set("first", tab.eval("window.__lyPanel()").await?);
                tab.eval(LONG_TEXT_PUSH).await?;
                raf_settle(tab, 400).await?;
                steps.set("long", tab.eval("window.__lyPanel()").await?);
                steps.set("squeeze", tab.eval("window.__lySqueeze()").await?);
                tab.eval("window.__hmPush((s) => ({ ...s, overlay: { ...s.overlay, phase: 'waiting' } }))")
                    .await?;
                raf_settle(tab, STEP_MS).await?;
                steps.set(
                    "waiting",
                    tab.eval("(() => { const w = document.querySelector('#deck-panel .waiting-card'); \
                              return { present: !!w, shown: !!w && w.getClientRects().length > 0 }; })()")
                        .await?,
                );
                steps.set("crash", strs(crash_logs(tab)));
                Ok(steps)
            })
            .await?;
        let bad = judge_panel(&steps);
        Ok(outcome(
            bad.is_empty(),
            jobj! { "steps" => steps, "bad" => strs(bad) },
            "两块面板都有标题行 / 副标题行 / 工具条与工具弹层 / 拉伸把手 / 职业点 / 告警行 / 计数器「更多」；阶段改 waiting 后卡组面板露出等待卡；\
             面板宽 280 配超长卡组名：标题计算样式 text-overflow ellipsis + overflow-x hidden、确被截（scrollWidth > clientWidth）、不越出面板、宽 ≥ 4em，\
             副标题不越出面板，对手面板布局宽也是 280 且对手标题不截断；\
             超长告警：单行、正文 .txt 计算样式 ellipsis + overflow-x hidden + nowrap 且确被截、不越出面板、卡组面板布局宽仍是 280；\
             HUD 胶囊组单行（高 ≤ 19px）、不越出面板；往 #deck-hp / #opp-hp 各塞 8 枚长胶囊：胶囊组宽 < 胶囊总宽（被挤窄）、高 ≤ 18.5 且内容高 > 可视高、\
             最后一枚落在首行之下（整枚折走）且被裁掉（胶囊组计算 overflow-y hidden、最后一枚中心点打不中它自己），不越出面板，卡组标题宽仍 ≥ 4em、对手标题不截断；\
             卡牌行插图 auto 100% 贴右、淡出宽 = 行高 × 256 / 59，.shade 上把 --art-w 改成 100px 后渐变随之变且出现 36px 与 72px 站点；全页 backdrop-filter 都是 none",
        ))
    }
}

fn judge_panel(s: &Value) -> Vec<String> {
    let mut bad = Vec::new();
    let first = s.prop("first");
    for (id, missing) in first.prop("missing").as_obj().cloned().unwrap_or_default() {
        if !missing.items().is_empty() {
            bad.push(format!("#{id} 缺第 2 档节点：{}", missing.to_compact()));
        }
    }
    if !s.at(&["waiting", "shown"]).truthy() {
        bad.push(format!(
            "阶段改 waiting 后卡组面板没露出等待卡：{}",
            s.prop("waiting").to_compact()
        ));
    }
    let long = s.prop("long");
    let panel = long.prop("panel");
    let Some(panel_r) = num_opt(panel.prop("r")) else {
        bad.push(format!("推长文字后量不到卡组面板：{}", panel.to_compact()));
        return bad;
    };
    let title = long.prop("title");
    if !matches!(
        (num_opt(title.prop("sw")), num_opt(title.prop("cw"))),
        (Some(sw), Some(cw)) if sw > cw
    ) || !matches!(num_opt(title.at(&["box", "r"])), Some(r) if r <= panel_r + 0.5)
        || !matches!(
            (num_opt(title.at(&["box", "w"])), num_opt(title.prop("fs"))),
            (Some(w), Some(fs)) if w >= 4.0 * fs - 0.5
        )
        || title.prop("to").as_str() != Some("ellipsis")
        || title.prop("ox").as_str() != Some("hidden")
    {
        bad.push(format!(
            "超长卡组名：标题应 ellipsis + overflow-x hidden 且确被截、不越出面板、宽 ≥ 4em：title={} panel={}",
            title.to_compact(),
            panel.to_compact()
        ));
    }
    let opp_title = long.prop("oppTitle");
    if !matches!(
        (num_opt(opp_title.prop("sw")), num_opt(opp_title.prop("cw"))),
        (Some(sw), Some(cw)) if sw <= cw + 0.5
    ) {
        bad.push(format!(
            "对手面板宽 280 时对手标题被压缩截断（应整词不缩）：{}",
            opp_title.to_compact()
        ));
    }
    let sub = long.prop("sub");
    if !matches!(num_opt(sub.prop("r")), Some(r) if r <= panel_r + 0.5) {
        bad.push(format!(
            "卡组副标题越出面板：sub={} panel={}",
            sub.to_compact(),
            panel.to_compact()
        ));
    }
    let alert = long.prop("alert");
    let txt = alert.prop("txt");
    if !alert.prop("shown").truthy()
        || !matches!(
            (num_opt(alert.prop("txtSw")), num_opt(alert.prop("txtCw"))),
            (Some(sw), Some(cw)) if sw > cw
        )
        || !matches!(
            (num_opt(alert.at(&["box", "h"])), num_opt(alert.prop("lh"))),
            (Some(h), Some(lh)) if lh > 0.0 && h <= lh * 1.6 + 4.0
        )
        || !matches!(num_opt(alert.at(&["box", "r"])), Some(r) if r <= panel_r + 0.5)
        || txt.prop("to").as_str() != Some("ellipsis")
        || txt.prop("ox").as_str() != Some("hidden")
        || txt.prop("ws").as_str() != Some("nowrap")
    {
        bad.push(format!(
            "超长告警应单行、.txt 以 ellipsis + overflow-x hidden + nowrap 截断、不越出面板：alert={} panel={}",
            alert.to_compact(),
            panel.to_compact()
        ));
    }
    for (key, name) in [("panelLayoutW", "卡组"), ("oppLayoutW", "对手")] {
        if !matches!(num_opt(long.prop(key)), Some(w) if (w - 280.0).abs() <= 1.0) {
            bad.push(format!(
                "推窄面板 + 超长文字后{name}面板布局宽不是 280：{}",
                long.prop(key).to_compact()
            ));
        }
    }
    let pills = long.prop("pills").items();
    if pills.is_empty() {
        bad.push("卡组面板没有可见的 HUD 胶囊组（场景不成立）".to_owned());
    }
    for p in pills {
        if !matches!(num_opt(p.at(&["box", "h"])), Some(h) if h <= 19.0)
            || !matches!(num_opt(p.at(&["box", "r"])), Some(r) if r <= panel_r + 0.5)
        {
            bad.push(format!(
                "HUD 胶囊组应单行、不越出面板：pills={} panel={}",
                p.to_compact(),
                panel.to_compact()
            ));
        }
    }
    judge_squeeze(&mut bad, s.prop("squeeze"));
    judge_art(&mut bad, first.prop("art"));
    if !first.prop("blurred").items().is_empty() {
        bad.push(format!(
            "悬浮层仍有 backdrop-filter：{}",
            first.prop("blurred").to_compact()
        ));
    }
    if !s.prop("crash").items().is_empty() {
        bad.push(format!("页面报错：{}", s.prop("crash").to_compact()));
    }
    bad
}

/// 卡牌行插图按行高贴右、淡出宽 = 行高 × 256/59，且 .shade 的渐变站点跟 `--art-w` 走。
fn judge_art(bad: &mut Vec<String>, art: &Value) {
    let want_art = art.prop("h").num() * 256.0 / 59.0;
    if art.prop("size").as_str() != Some("auto 100%")
        || art.prop("pos").as_str() != Some("100% 50%")
        || !matches!(num_opt(art.prop("artW")), Some(w) if (w - want_art).abs() <= 1.0)
    {
        bad.push(format!(
            "卡牌行插图应 auto 100% 贴右、淡出宽 = 行高 × 256/59（{want_art:.1}）：{}",
            art.to_compact()
        ));
    }
    let shade = art.prop("shadeArt");
    if !shade.prop("changed").truthy()
        || !shade
            .prop("forced")
            .as_str()
            .is_some_and(|g| g.contains("72px") && g.contains("36px"))
    {
        bad.push(format!(
            "卡牌行 .shade 的渐变站点没跟 --art-w 走（改成 100px 后应出现 36px / 72px 站点）：{}",
            shade.to_compact()
        ));
    }
}

/// 数值字段：缺字段 / null / 非数都算量不到，不让 NaN 比较悄悄放行。
fn num_opt(v: &Value) -> Option<f64> {
    match v.as_num().as_ref() {
        Some(n) if n.is_finite() => Some(*n),
        _ => None,
    }
}

/// HUD 胶囊组被塞满时：宽被挤到胶囊总宽以下、高守 18px 单行、多出的整枚折到首行之下并被裁掉（计算 overflow-y 为
/// hidden，且折走的最后一枚中心点打不中它自己）、不越出面板，卡组标题仍 ≥ 4em、对手标题不截断。
fn judge_squeeze(bad: &mut Vec<String>, sq: &Value) {
    for (id, own_title_min) in [("deck-hp", true), ("opp-hp", false)] {
        let m = sq.prop(id);
        let host = m.prop("host");
        let wrapped = matches!(
            (num_opt(host.prop("h")), num_opt(m.prop("ch")), num_opt(m.prop("sh"))),
            (Some(h), Some(ch), Some(sh)) if h <= 18.5 && sh > ch + 1.0
        ) && m.prop("lastBelow").truthy();
        let clipped = m.prop("overflowY").as_str() == Some("hidden")
            && !matches!(m.prop("lastHit"), Value::Bool(true));
        let shrunk = matches!(
            (num_opt(host.prop("w")), num_opt(m.prop("pillsW"))),
            (Some(w), Some(total)) if w + 1.0 < total
        );
        let inside = matches!(
            (num_opt(host.prop("r")), num_opt(m.prop("panelR"))),
            (Some(r), Some(pr)) if r <= pr + 0.5
        );
        let t = m.prop("title");
        let title_ok = if own_title_min {
            matches!(
                (num_opt(t.prop("w")), num_opt(t.prop("fs"))),
                (Some(w), Some(fs)) if w >= 4.0 * fs - 0.5
            )
        } else {
            matches!(
                (num_opt(t.prop("sw")), num_opt(t.prop("cw"))),
                (Some(sw), Some(cw)) if sw <= cw + 0.5
            )
        };
        if !(wrapped && clipped && shrunk && inside && title_ok) {
            bad.push(format!(
                "#{id} 塞满长胶囊后应被挤窄、单行整枚折走且折走的被裁掉、不越出面板且标题守住：wrapped={wrapped} clipped={clipped} shrunk={shrunk} inside={inside} title={title_ok} {}",
                m.to_compact()
            ));
        }
    }
}

/// 舞台探针（`__lyStage()`）：留牌舞台与手牌标记层的空白处命中、舞台计算样式、评分格的几何与命中、胶囊的几何。
const STAGE_PROBE_JS: &str = r#"(() => {
  const cs = (el) => getComputedStyle(el);
  const inside = (q, x, y) => !!q && x >= q.left && x <= q.right && y >= q.top && y <= q.bottom;
  const through = (stage, avoid) => {
    if (!stage || !stage.getClientRects().length) return null;
    const r = stage.getBoundingClientRect();
    const rects = avoid.map((el) => el.getBoundingClientRect());
    const pts = [];
    for (let i = 1; i < 10; i += 1) for (let j = 1; j < 4; j += 1) pts.push([r.left + (r.width * i) / 10, r.top + (r.height * j) / 4]);
    const free = pts.filter(([x, y]) => !rects.some((q) => inside(q, x, y)));
    const caught = free.filter(([x, y]) => { const el = document.elementFromPoint(x, y); return !!el && stage.contains(el); });
    return { free: free.length, caught: caught.length, pe: cs(stage).pointerEvents, transform: cs(stage).transform, maxWidth: cs(stage).maxWidth };
  };
  window.__lyStage = () => {
    const mull = document.getElementById('mulligan-stage');
    const cells = [...document.querySelectorAll('#mulligan-options .mulligan-card-stats')];
    const mh = document.getElementById('mulligan-handle');
    const mbar = document.querySelector('#mulligan-stage .mulligan-bar');
    const ohm = document.getElementById('opp-hand-markers');
    const oh = document.getElementById('opp-hand-markers-handle');
    const chips = [...document.querySelectorAll('#opp-hand-markers-chips .ohm-chip')].filter((c) => c.getClientRects().length > 0);
    const opts = document.getElementById('mulligan-options');
    return {
      vh: innerHeight,
      mull: through(mull, [...cells, mh, mbar].filter(Boolean)),
      cellsBottom: cells.length ? Math.max(...cells.map((c) => c.getBoundingClientRect().bottom)) : null,
      cellHits: cells.map((c) => {
        const r = c.getBoundingClientRect();
        const at = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2);
        return { pe: cs(c).pointerEvents, hit: !!at && c.contains(at) };
      }),
      optsTop: opts && mull ? opts.getBoundingClientRect().top - mull.getBoundingClientRect().top : null,
      ohm: through(ohm, [...chips, oh].filter(Boolean)),
      chips: chips.slice(0, 3).map((c) => ({ display: cs(c).display, radius: cs(c).borderTopLeftRadius, h: c.offsetHeight })),
      handDragHandle: !!document.querySelector('#opp-hand-markers-handle, .ohm-handle'),
    };
  };
  // 胶囊在屏上的落点：中心 = 槽位 left（包含块左缘 + offsetLeft），屏上宽 = offsetWidth × --ohm-scale；
  // 再往一枚非久持胶囊里临时塞 .ohm-gem / .ohm-name / .ohm-turn 三格，取计算样式后摘掉
  window.__lyChips = () => {
    const chips = [...document.querySelectorAll('#opp-hand-markers-chips .ohm-chip')].filter((c) => c.getClientRects().length > 0);
    const geo = chips.map((c) => {
      const r = c.getBoundingClientRect();
      const host = c.offsetParent;
      const hr = host ? host.getBoundingClientRect() : null;
      return { cx: (r.left + r.right) / 2, slot: hr ? hr.left + host.clientLeft + c.offsetLeft : null,
        w: r.width, ow: c.offsetWidth, scale: parseFloat(cs(c).getPropertyValue('--ohm-scale')) };
    });
    const chip = chips.find((c) => !c.classList.contains('aged'));
    let cells = null;
    if (chip) {
      const mk = (cls, text) => { const s = document.createElement('span'); s.className = cls; s.textContent = text; chip.appendChild(s); return s; };
      const gem = mk('ohm-gem', '7');
      const name = mk('ohm-name', 'Zilliax Deluxe 3000 · Ultimate Edition');
      const turn = mk('ohm-turn', '12');
      const probe = document.createElement('i');
      probe.style.color = 'var(--hm-text-2)';
      chip.appendChild(probe);
      cells = {
        gem: { display: cs(gem).display, radius: cs(gem).borderTopLeftRadius, h: gem.offsetHeight },
        name: { to: cs(name).textOverflow, ox: cs(name).overflowX },
        turn: { color: cs(turn).color, want: cs(probe).color },
      };
      [gem, name, turn, probe].forEach((s) => s.remove());
    }
    return { geo, cells };
  };
  // 面板行的通道样式：在一行可见的卡组行上临时挂 linked / known / gift / age-old，取计算样式后还原
  window.__lyRowChannels = () => {
    const row = [...document.querySelectorAll('#deck-body .row[data-card-id]')].find((r) => r.getClientRects().length > 0 &&
      r.querySelector('.cnt') && !['linked', 'known', 'gift', 'age-old', 'depleted'].some((c) => r.classList.contains(c)));
    if (!row) return { missing: true };
    const cnt = row.querySelector('.cnt');
    const tone = (v) => { const i = document.createElement('i'); i.style.color = `var(${v})`; row.appendChild(i); const c = cs(i).color; i.remove(); return c; };
    const keep = row.className;
    const bar = (cls) => { row.className = `${keep} ${cls}`; const b = getComputedStyle(row, '::before');
      const out = { content: b.content, pos: b.position, w: b.width, bg: b.backgroundColor }; row.className = keep; return out; };
    const plain = { color: cs(row).color, cnt: cs(cnt).color };
    const linked = bar('linked');
    const known = bar('known');
    row.className = `${keep} gift`;
    const gift = cs(row).color;
    row.className = `${keep} age-old`;
    const ageCnt = cs(cnt).color;
    row.className = keep;
    return { plain, linked, known, gift, ageCnt,
      accent: tone('--hm-accent'), text: tone('--hm-text'), text3: tone('--hm-text-3') };
  };
  window.__lyGrip = (id) => {
    const h = document.getElementById(id);
    if (!h) return null;
    const r = h.getBoundingClientRect();
    return { x: r.left + r.width / 2, y: r.top + r.height / 2 };
  };
  window.__lySecrets = () => {
    const box = document.getElementById('secret-cands');
    if (!box || box.classList.contains('hidden') || !box.getClientRects().length) return { shown: false };
    const r = box.getBoundingClientRect();
    const list = box.querySelector('.secret-cands-list');
    const grip = box.querySelector('.secret-cands-grip');
    const fold = box.querySelector('.secret-cands-fold');
    const lr = list ? list.getBoundingClientRect() : null;
    const gr = grip ? grip.getBoundingClientRect() : null;
    const fr = fold ? fold.getBoundingClientRect() : null;
    const pts = [];
    for (let i = 1; i < 6; i += 1) for (let j = 1; j < 6; j += 1) pts.push([r.left + (r.width * i) / 6, r.top + (r.height * j) / 6]);
    const free = pts.filter(([x, y]) => !inside(lr, x, y) && !inside(gr, x, y) && !inside(fr, x, y));
    const caught = free.filter(([x, y]) => { const el = document.elementFromPoint(x, y); return !!el && box.contains(el); });
    return { shown: true, l: r.left, t: r.top, b: r.bottom, vw: innerWidth, vh: innerHeight, free: free.length, caught: caught.length,
      pe: cs(box).pointerEvents, maxH: parseFloat(cs(box).maxHeight) };
  };
})();"#;

impl Smoke {
    /// 留牌舞台 / 手牌标记层 / 奥秘浮窗的穿透与落位、拖柄落盘、标记胶囊与面板行通道样式（见模块头），都按计算样式与几何量：
    /// 胶囊 transform 与 transform-origin 由「悬浮层大小 ≠ 1 时屏上中心仍等于槽位 left、屏上宽 = offsetWidth × 缩放」守，
    /// 三格选择器由往胶囊里塞 .ohm-gem / .ohm-name / .ohm-turn 取计算样式守，行通道由在卡组行上临时挂类取计算样式守。
    pub(in crate::smoke) async fn layout_ovl_stage(&self) -> R<Outcome> {
        let res = self
            .with_wasm_overlay_opts(
                jobj! {},
                vec![STAGE_PROBE_JS.to_owned()],
                false,
                async |tab: &Tab| {
                    let mut res = jobj! {};
                    res.set("stage", tab.eval("window.__lyStage()").await?);
                    res.set("rows", tab.eval("window.__lyRowChannels()").await?);
                    tab.eval(&format!(
                        "window.__hmPush((s) => ({{ ...s, settings: {{ ...s.settings, overlayScale: {CHIP_SCALE} }} }}))"
                    ))
                    .await?;
                    raf_settle(tab, STEP_MS).await?;
                    res.set("chips", tab.eval("window.__lyChips()").await?);
                    tab.eval("window.__hmPush((s) => ({ ...s, settings: { ...s.settings, overlayScale: 1 } }))")
                        .await?;
                    raf_settle(tab, STEP_MS).await?;
                    let mut drags = jobj! {};
                    drags.set(
                        "mulligan-handle",
                        drag_writes(tab, "mulligan-handle", "overlayPosMulligan").await?,
                    );
                    drags.set(
                        "opp-hand-markers-handle",
                        drag_writes(tab, "opp-hand-markers-handle", "overlayPosOppHandMarkers").await?,
                    );
                    res.set("drags", drags);
                    res.set("crash", strs(crash_logs(tab)));
                    Ok(res)
                },
            )
            .await?;
        let secrets = self
            .with_page(
                "ovl-constructed",
                OpenOpts {
                    page_overlay: true,
                    ..OpenOpts::main(1920, 1080, "en-US")
                },
                async |tab: &Tab| {
                    tab.wait_for(
                        "document.documentElement.hasAttribute('data-overlay-ready')",
                        10_000,
                    )
                    .await?;
                    tab.settle(400).await?;
                    tab.eval(&format!(
                        "(() => {{ {STAGE_PROBE_JS} return window.__lySecrets(); }})()"
                    ))
                    .await
                },
            )
            .await?;
        let mut bad = judge_stage(&res);
        judge_secrets(&mut bad, &secrets);
        Ok(outcome(
            bad.is_empty(),
            jobj! { "overlay" => res, "secrets" => secrets, "bad" => strs(bad) },
            "留牌舞台 / 对手手牌标记层：空白处 elementFromPoint 都穿透（不落在舞台里）、舞台 pointer-events none、不夹宽、不整体 transform；\
             评分行上缘在舞台顶下 16vh（±2px）、评分格底边在屏幕上半、每枚评分格计算 pointer-events auto 且中心点命中它；标记胶囊 flex 横排、圆角是 px 且 ≥ 高 / 2；\
             悬浮层大小 1.25 时每枚胶囊屏上中心 = 槽位 left（±1px）、屏上宽 = offsetWidth × 1.25（±1px）；\
             胶囊内 .ohm-gem 计算 display flex（inline-flex 作胶囊子项块化后）且圆角 px ≥ 高 / 2、.ohm-name ellipsis + overflow-x hidden、.ohm-turn 字色 = --hm-text-2；\
             卡组行挂 .linked / .known 时 ::before 为 2px 宽绝对定位的 --hm-accent 线，挂 .gift 时字色 = --hm-text（普通行不是），挂 .age-old 时数量胶囊 = --hm-text-3；\
             留牌拖柄拖 40px 松手后写入 overlayPosMulligan；手牌标记层无拖柄；\
             奥秘候选浮窗（对局帧）：外层 pointer-events none、列表以外的区域穿透、左缘在屏幕中线右侧、顶边 11vh（±2px）、max-height 20vh、底边 ≤ 31vh + 2px（对手随从行之上）",
        ))
    }
}

/// 拖柄按住拖 40px 后松手，替身收到的 `set_setting` 补丁里有没有 `key`。
async fn drag_writes(tab: &Tab, handle: &str, key: &str) -> R<Value> {
    let from = tab
        .eval("(window.__HM_CALLS__ || []).filter((c) => c.cmd === 'set_setting').length")
        .await?
        .num() as usize;
    let grip = tab.eval(&format!("window.__lyGrip('{handle}')")).await?;
    if grip.is_nullish() {
        return Ok(jobj! { "error" => format!("#{handle} 没挂出") });
    }
    let (x, y) = (grip.prop("x").num(), grip.prop("y").num());
    mouse(tab, "mouseMoved", x, y, 0).await?;
    mouse(tab, "mousePressed", x, y, 1).await?;
    for i in 1..=4_i32 {
        mouse(
            tab,
            "mouseMoved",
            x + 10.0 * f64::from(i),
            y + 6.0 * f64::from(i),
            1,
        )
        .await?;
        sleep(30).await;
    }
    mouse(tab, "mouseReleased", x + 40.0, y + 24.0, 0).await?;
    sleep(400).await;
    let keys = tab
        .eval(&format!(
            "(window.__HM_CALLS__ || []).filter((c) => c.cmd === 'set_setting').slice({from}) \
             .flatMap((c) => Object.keys((c.args && (c.args.patch || c.args)) || {{}}))"
        ))
        .await?;
    let wrote = keys.items().iter().any(|k| k.as_str() == Some(key));
    Ok(jobj! { "keys" => keys, "wrote" => wrote })
}

/// 留牌评分格是舞台上唯一接指针的一块：每格计算 pointer-events 为 auto，中心点命中它自己或其后代。
fn judge_cells(bad: &mut Vec<String>, cells: &Value) {
    let cells = cells.items();
    if cells.is_empty() {
        bad.push("留牌评分格没挂出（场景不成立）".to_owned());
    }
    for c in cells {
        if c.prop("pe").as_str() != Some("auto") || !matches!(c.prop("hit"), Value::Bool(true)) {
            bad.push(format!(
                "留牌评分格应接指针（计算 pointer-events auto、中心点命中它）：{}",
                c.to_compact()
            ));
        }
    }
}

fn judge_stage(r: &Value) -> Vec<String> {
    let mut bad = Vec::new();
    let stage = r.prop("stage");
    if !stage.prop("handDragHandle").truthy() {
        bad.push("手牌标记层缺拖柄节点".to_owned());
    }
    for (name, s) in [
        ("留牌舞台", stage.prop("mull")),
        ("手牌标记层", stage.prop("ohm")),
    ] {
        if !matches!(num_opt(s.prop("free")), Some(f) if f >= 3.0) {
            bad.push(format!(
                "{name}没挂出 / 没有空白处可量（场景不成立）：{}",
                s.to_compact()
            ));
            continue;
        }
        if !matches!(num_opt(s.prop("caught")), Some(c) if c < 0.5)
            || s.prop("pe").as_str() != Some("none")
        {
            bad.push(format!(
                "{name}空白处吃了点击（应穿透到游戏）：{}",
                s.to_compact()
            ));
        }
        if s.prop("transform").as_str() != Some("none")
            || s.prop("maxWidth").as_str() != Some("none")
        {
            bad.push(format!("{name}被整体 transform / 夹宽：{}", s.to_compact()));
        }
    }
    let bottom = stage.prop("cellsBottom");
    if !matches!(
        (num_opt(bottom), num_opt(stage.prop("vh"))),
        (Some(b), Some(vh)) if b <= vh / 2.0
    ) {
        bad.push(format!(
            "留牌评分格底边 {} 不在屏幕上半（会压到展示牌）",
            bottom.to_compact()
        ));
    }
    judge_cells(&mut bad, stage.prop("cellHits"));
    let chips = stage.prop("chips").items();
    if chips.is_empty() {
        bad.push("对手手牌标记胶囊没挂出（场景不成立）".to_owned());
    }
    for c in chips {
        if c.prop("display").as_str() != Some("flex") || !px_pill(c.prop("radius"), c.prop("h")) {
            bad.push(format!(
                "标记胶囊应 flex 横排、全圆角（圆角须是 px 且 ≥ 高 / 2）：{}",
                c.to_compact()
            ));
        }
    }
    match num_opt(stage.prop("optsTop")) {
        Some(top) if (top - stage.prop("vh").num() * 0.16).abs() <= 2.0 => {}
        _ => bad.push(format!(
            "留牌评分行上缘应在舞台顶下 16vh（±2px）：{} / vh {}",
            stage.prop("optsTop").to_compact(),
            stage.prop("vh").to_compact()
        )),
    }
    judge_chips(&mut bad, r.prop("chips"));
    judge_row_channels(&mut bad, r.prop("rows"));
    for (handle, d) in r.prop("drags").as_obj().cloned().unwrap_or_default() {
        if !d.prop("wrote").truthy() {
            bad.push(format!(
                "拖动 #{handle} 松手后没写自己的落盘键：{}",
                d.to_compact()
            ));
        }
    }
    if !r.prop("crash").items().is_empty() {
        bad.push(format!("页面报错：{}", r.prop("crash").to_compact()));
    }
    bad
}

/// 圆角是 px（`50%` 之类的百分比不算）且不小于高的一半。
fn px_pill(radius: &Value, h: &Value) -> bool {
    let Some(r) = radius.as_str() else {
        return false;
    };
    let Some(px) = r
        .strip_suffix("px")
        .and_then(|v| v.trim().parse::<f64>().ok())
    else {
        return false;
    };
    matches!(num_opt(h), Some(h) if h > 0.0 && px >= h / 2.0 - 0.5)
}

/// 悬浮层大小 ≠ 1 时：每枚胶囊屏上中心 = 槽位 left（±1px）、屏上宽 = offsetWidth × 缩放（±1px），且缩放确实是推下去的值；
/// 胶囊里的费用宝石是 flex 容器且全圆角（px）、卡名单行省略、入手回合是 --hm-text-2。
fn judge_chips(bad: &mut Vec<String>, c: &Value) {
    let geo = c.prop("geo").items();
    if geo.is_empty() {
        bad.push("推悬浮层大小后没量到标记胶囊（场景不成立）".to_owned());
    }
    for g in geo {
        let centred = matches!(
            (num_opt(g.prop("cx")), num_opt(g.prop("slot"))),
            (Some(cx), Some(slot)) if (cx - slot).abs() <= 1.0
        );
        let scaled = matches!(
            (num_opt(g.prop("w")), num_opt(g.prop("ow")), num_opt(g.prop("scale"))),
            (Some(w), Some(ow), Some(s)) if (s - CHIP_SCALE).abs() < 0.01 && (w - ow * s).abs() <= 1.0
        );
        if !centred || !scaled {
            bad.push(format!(
                "悬浮层大小 {CHIP_SCALE} 下胶囊应以槽位 left 为中心、按 --ohm-scale 绕中心放大：centred={centred} scaled={scaled} {}",
                g.to_compact()
            ));
        }
    }
    let cells = c.prop("cells");
    if cells.is_nullish() {
        bad.push("没有非久持的标记胶囊可塞探针格（场景不成立）".to_owned());
        return;
    }
    let gem = cells.prop("gem");
    // 宝石是 flex 胶囊的直接子项，样式表写的 inline-flex 计算值被块化成 flex；丢了 display 会落成 block
    if gem.prop("display").as_str() != Some("flex") || !px_pill(gem.prop("radius"), gem.prop("h")) {
        bad.push(format!(
            "胶囊费用宝石 .ohm-gem 应是 flex 容器（inline-flex 块化后）、全圆角（px）：{}",
            gem.to_compact()
        ));
    }
    let name = cells.prop("name");
    if name.prop("to").as_str() != Some("ellipsis") || name.prop("ox").as_str() != Some("hidden") {
        bad.push(format!(
            "胶囊卡名 .ohm-name 应 ellipsis + overflow-x hidden：{}",
            name.to_compact()
        ));
    }
    let turn = cells.prop("turn");
    if turn.prop("want").is_nullish() || !turn.prop("color").same(turn.prop("want")) {
        bad.push(format!(
            "胶囊入手回合 .ohm-turn 应是 --hm-text-2：{}",
            turn.to_compact()
        ));
    }
}

/// 面板行通道：linked / known 的 ::before 是 2px 宽、绝对定位、强调色的左缘线；gift 行字色换 --hm-text；
/// age-old 只把数量胶囊压成 --hm-text-3。
fn judge_row_channels(bad: &mut Vec<String>, r: &Value) {
    if r.prop("missing").truthy() {
        bad.push("卡组面板没有可挂通道类的普通行（场景不成立）".to_owned());
        return;
    }
    let accent = r.prop("accent");
    for cls in ["linked", "known"] {
        let b = r.prop(cls);
        if b.prop("pos").as_str() != Some("absolute")
            || b.prop("w").as_str() != Some("2px")
            || accent.is_nullish()
            || !b.prop("bg").same(accent)
            || b.prop("content")
                .as_str()
                .is_none_or(|c| c == "none" || c == "normal")
        {
            bad.push(format!(
                "行挂 .{cls} 后 ::before 应是 2px 宽、绝对定位、--hm-accent（{}）的左缘线：{}",
                accent.to_compact(),
                b.to_compact()
            ));
        }
    }
    let text = r.prop("text");
    if text.is_nullish() || r.at(&["plain", "color"]).same(text) {
        bad.push(format!(
            "普通行字色已经是 --hm-text，gift 通道看不出差别（场景不成立）：{}",
            r.prop("plain").to_compact()
        ));
    } else if !r.prop("gift").same(text) {
        bad.push(format!(
            "行挂 .gift 后字色应换 --hm-text（{}）：{}",
            text.to_compact(),
            r.prop("gift").to_compact()
        ));
    }
    let text3 = r.prop("text3");
    if text3.is_nullish() || !r.prop("ageCnt").same(text3) || r.at(&["plain", "cnt"]).same(text3) {
        bad.push(format!(
            "行挂 .age-old 后数量胶囊应压成 --hm-text-3（{}），且普通行不是：plain={} age-old={}",
            text3.to_compact(),
            r.at(&["plain", "cnt"]).to_compact(),
            r.prop("ageCnt").to_compact()
        ));
    }
}

fn judge_secrets(bad: &mut Vec<String>, s: &Value) {
    if !s.prop("shown").truthy() {
        bad.push("对局帧里奥秘候选浮窗没出来（场景不成立）".to_owned());
        return;
    }
    if !matches!(num_opt(s.prop("caught")), Some(c) if c < 0.5)
        || !matches!(num_opt(s.prop("free")), Some(f) if f >= 3.0)
    {
        bad.push(format!(
            "奥秘候选浮窗列表以外的区域吃了点击：{}",
            s.to_compact()
        ));
    }
    if s.prop("pe").as_str() != Some("none") {
        bad.push(format!(
            "奥秘候选浮窗外层应 pointer-events none：{}",
            s.prop("pe").to_compact()
        ));
    }
    let placed = match (
        num_opt(s.prop("vw")),
        num_opt(s.prop("vh")),
        num_opt(s.prop("l")),
        num_opt(s.prop("t")),
        num_opt(s.prop("b")),
        num_opt(s.prop("maxH")),
    ) {
        (Some(vw), Some(vh), Some(l), Some(t), Some(b), Some(max_h)) => {
            let want_max = (vh * 0.52).min(520.0);
            l > vw / 2.0
                && (t - vh * 0.11).abs() <= 2.0
                && (max_h - want_max).abs() <= 1.5
                && b <= t + want_max + 2.0
        }
        _ => false,
    };
    if !placed {
        bad.push(format!(
            "奥秘候选浮窗应在中线右侧、顶边 11vh、最高 20vh（底边不过 31vh，对手随从行之上）：{}",
            s.to_compact()
        ));
    }
}

impl Smoke {
    /// 独立面板窗的面板框与拖动区（见模块头）。
    pub(in crate::smoke) async fn layout_ovl_solo(&self) -> R<Outcome> {
        let opts = OpenOpts {
            page_overlay: true,
            query: Some("panel=deck".to_owned()),
            settings: jobj! { "extraWindows" => true },
            ..OpenOpts::main(300, 640, "zh-CN")
        };
        let r = self
            .with_page("ovl-constructed", opts, async |tab: &Tab| {
                tab.wait_for("document.documentElement.hasAttribute('data-overlay-ready')", 10_000)
                    .await?;
                tab.settle(400).await?;
                tab.eval(
                    "(() => { const p = document.getElementById('deck-panel'); if (!p) return { missing: true }; const cs = getComputedStyle(p); \
                     const h = p.querySelector('.panel-header'); const app = (el) => el ? getComputedStyle(el).getPropertyValue('app-region') || getComputedStyle(el).getPropertyValue('-webkit-app-region') : null; \
                     return { shown: !p.classList.contains('hidden') && p.getClientRects().length > 0, solo: document.body.classList.contains('solo-panel'), \
                       radius: cs.borderTopLeftRadius, border: cs.borderTopWidth + ' ' + cs.borderTopStyle, shadow: cs.boxShadow, \
                       region: { body: app(document.body), panel: app(p), header: app(h), pop: app(document.getElementById('legend-pop')) } }; })()",
                )
                .await
            })
            .await?;
        let mut bad = Vec::new();
        if r.prop("missing").truthy() || !r.prop("shown").truthy() || !r.prop("solo").truthy() {
            bad.push(format!(
                "独立卡组窗没显示面板（场景不成立）：{}",
                r.to_compact()
            ));
        } else {
            if r.prop("radius").as_str() != Some("0px")
                || !r
                    .prop("border")
                    .as_str()
                    .is_some_and(|b| b.starts_with("0px") || b.ends_with("none"))
                || r.prop("shadow").as_str() != Some("none")
            {
                bad.push(format!(
                    "独立面板窗的面板应去掉圆角 / 边框 / 投影：{}",
                    r.to_compact()
                ));
            }
            let region = r.prop("region");
            for (part, want) in [
                ("body", "drag"),
                ("panel", "no-drag"),
                ("header", "drag"),
                ("pop", "no-drag"),
            ] {
                if region.prop(part).as_str() != Some(want) {
                    bad.push(format!(
                        "独立面板窗拖动区：{part} 应为 {want}，实为 {}",
                        region.prop(part).to_compact()
                    ));
                }
            }
        }
        Ok(outcome(
            bad.is_empty(),
            jobj! { "solo" => r, "bad" => strs(bad) },
            "?panel=deck 300×640 独立窗（body.solo-panel）：#deck-panel 圆角 0、无边框、无投影（窗口自带边框，面板不再叠一层）；\
             拖动区：body 整窗打底 drag（面板被藏时整窗可拖），面板本体 no-drag、标题栏 drag（面板在时只有标题栏能拖），大图 no-drag",
        ))
    }
}
