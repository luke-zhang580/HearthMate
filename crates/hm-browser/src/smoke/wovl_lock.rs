//! 锁定、切语言、折叠与工具弹层的真实 DOM 覆盖，均在 hm-ui 悬浮层页（`overlay.html`）上跑；起页、推帧
//! 与稳定助手沿用 [`super::wovl`]。
//!
//! - 锁定角标的真实 DOM 状态，包括角标可见性、提示文案与工具条显示状态。
//! - 对手面板切语言重渲染：原位更新须与同语言下重建的文本相同。
//! - 区块折叠 / 展开的 DOM 状态、尺寸与焦点（Windows 真机清单 O21）。
//! - 工具条弹层的开 / 关（O12、PD）。
//!
//! 夹具帧都用满足双墓地与手牌/已使用数量前提的整帧（构筑对局中、卡组 / 对手面板都开、两侧墓地有牌、对手手牌 8 张 + 已使用 4 张）。
//! 两份词典由 [`dict_init`] 进页，`__hmLang(lang)` 推帧切语言（`lang` / `settings.lang` / `i18n` 一起换，同宿主切语言后的整帧）。

use std::path::Path;

use chromiumoxide::cdp::browser_protocol::input;
use serde_json::{json, Value};

use super::checks::Outcome;
use super::wovl::{crash_logs, frames_init, mouse, outcome, push_frame, raf_settle, strs};
use super::{scenarios, Smoke};
use crate::browser::{Tab, R};
use crate::jobj;
use crate::json::JsExt;

/// 夹具累积帧（同 [`super::wovl`] 的 `GRAVE_FRAME`）：对局中，两块面板与两侧墓地都在，对手手牌 8 张、已使用 4 张。
const GAME_FRAME: super::wovl::ReplayFrame = super::wovl::ReplayFrame::Grave;
/// 每步推帧 / 操作后的稳定时长（rAF 两拍之后再等）。
const STEP_MS: u64 = 250;
/// 尺寸复原的容差（px）。
const SIZE_EPS: f64 = 2.0;

fn dicts(repo: &Path) -> R<(Value, Value)> {
    Ok((
        scenarios::load_json(repo, "locales/zh-CN.json")?,
        scenarios::load_json(repo, "locales/en-US.json")?,
    ))
}

fn text(dict: &Value, key: &str) -> String {
    dict.prop(key).as_str().unwrap_or_default().to_owned()
}

/// init 脚本：`window.__HM_DICT__[lang]` = 词典；`__hmLang(lang)` 推帧切语言；`__hmLock(bool)` 推帧改锁定；
/// `__hmWrites()` = 替身收到的 `set_setting` 补丁（按先后）。
fn dict_init(zh: &Value, en: &Value) -> String {
    format!(
        "window.__HM_DICT__ = {{ 'zh-CN': {}, 'en-US': {} }};\n{HELPERS_JS}",
        zh.to_compact(),
        en.to_compact()
    )
}

const HELPERS_JS: &str = r#"(() => {
  window.__hmLang = (lang) =>
    window.__hmPush((s) => ({ ...s, lang, settings: { ...s.settings, lang }, i18n: window.__HM_DICT__[lang] }));
  window.__hmLock = (locked) =>
    window.__hmPush((s) => ({ ...s, settings: { ...s.settings, clickThroughLocked: locked } }));
  window.__hmWrites = () =>
    (window.__HM_CALLS__ || [])
      .filter((c) => c.cmd === 'set_setting')
      .map((c) => (c.args && (c.args.patch || c.args)) || null);
})();"#;

/// 锁定角标探针：三块面板各自的 `.lock-badge`（标签名、是否露出、`data-tip` / `aria-label`）、露出的开锁角标、工具条
/// 是否显示（`display` 不是 none；平时 `opacity: 0` 靠悬停现形，不算隐藏），以及 `html[data-locked]`。
const LOCK_PROBE_JS: &str = r#"(() => {
  const shown = (el) => !!el && el.getClientRects().length > 0 && getComputedStyle(el).visibility !== 'hidden';
  window.__hmLockProbe = () => {
    const panels = {};
    let shownPanels = 0, visibleLock = 0, visibleUnlock = 0, toolsShown = 0;
    for (const id of ['deck-panel', 'opp-panel', 'bg-panel']) {
      const p = document.getElementById(id);
      if (!p) { panels[id] = null; continue; }
      const on = shown(p) && !p.classList.contains('hidden');
      const badges = [...p.querySelectorAll('.lock-badge')];
      const unlocks = [...p.querySelectorAll('.unlock-badge')];
      const tools = p.querySelector('.panel-tools');
      panels[id] = {
        shown: on,
        badges: badges.map((b) => ({ tag: b.tagName, visible: shown(b), tip: b.getAttribute('data-tip'), aria: b.getAttribute('aria-label') })),
      };
      if (on) shownPanels += 1;
      visibleLock += badges.filter(shown).length;
      visibleUnlock += unlocks.filter(shown).length;
      if (shown(tools)) toolsShown += 1;
    }
    return { locked: document.documentElement.getAttribute('data-locked'), panels, shownPanels, visibleLock, visibleUnlock, toolsShown };
  };
})();"#;

/// 对手面板行探针（`__hmOppRows(lang)`）：手牌 / 已使用行的行键（种类 + 卡牌 id）、文本与提示属性，区头文本，手牌行
/// 右端 `.cnt` 与压缩行胶囊（`.cnt[data-opp-hand]`）是否都是该语言的「起手」/「回合 N」，手牌区头与「已使用」区头是否
/// 是该语言的词。压缩行里一枚胶囊算一行。
const OPP_PROBE_JS: &str = r#"(() => {
  const norm = (s) => (s || '').replace(/\s+/g, ' ').trim();
  const esc = (s) => s.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
  const attrs = (el) => [el, ...el.querySelectorAll('*')]
    .flatMap((n) => ['data-tip', 'title', 'data-tip-kv', 'aria-label'].map((a) => n.getAttribute(a)))
    .filter((v) => v != null && v !== '')
    .join(' | ');
  window.__hmOppRows = (lang) => {
    const d = window.__HM_DICT__[lang] || {};
    const body = document.getElementById('opp-body');
    if (!body) return null;
    const rows = [...body.querySelectorAll('[data-opp-hand], [data-opp-played]')].map((r) => ({
      k: `${r.hasAttribute('data-opp-hand') ? 'hand' : 'played'}:${r.getAttribute('data-card-id') || ''}`,
      t: norm(r.textContent),
      a: attrs(r),
    }));
    const heads = [...body.querySelectorAll('.sep, .placeholder')].map((h) => norm(h.textContent));
    const start = d['overlay.oppHandStart'];
    const turn = new RegExp(`^${esc(d['overlay.turn'] || '{n}').replace('\\{n\\}', '\\d+')}$`);
    const cnts = [...body.querySelectorAll('[data-opp-hand] .cnt, .cnt[data-opp-hand]')].map((c) => norm(c.textContent));
    const runes = [d['pop.pool_frost'], d['pop.pool_unholy']].join(' + ');
    const hasHint = (key, value) => rows.some((r) => r.k.startsWith('hand:') &&
      r.a.includes(d[key]) && r.a.includes(value));
    return {
      rows,
      runesOk: hasHint('deck.runes', runes),
      summonCostOk: hasHint('overlay.cheeseSummonCost', '7'),
      heads,
      cnts,
      cntsOk: cnts.length > 0 && cnts.every((c) => c === start || turn.test(c)),
      handHead: norm(body.querySelector('[data-opp-hand-head] .sep-label')?.textContent),
      handHeadWant: d['overlay.oppHand'] || null,
      playedHeadOk: heads.includes(d['overlay.played']),
      htmlLang: document.documentElement.getAttribute('lang'),
    };
  };
})();"#;

/// 折叠探针（`__hmFold()`）：对手墓地区头（`.grave-head`，折叠时整块换新）与卡组墓地区头（`.grave-head`，FoldHead
/// 节点不换）各自的 `aria-expanded`、箭头、受管行数、面板高与正文 `scrollHeight`、焦点是否在当前这枚区头上。
/// `__hmFocus(panel, sel)`：把焦点放到区头上（键盘操作的起点）。
const FOLD_PROBE_JS: &str = r#"(() => {
  const side = (panel, headSel, rowSel) => {
    const p = document.getElementById(panel);
    const head = p && p.querySelector(headSel);
    const body = p && p.querySelector('.panel-body');
    return {
      head: !!head,
      expanded: head ? head.getAttribute('aria-expanded') : null,
      chev: head ? (head.querySelector('svg.chev use')?.getAttribute('href') || null) : null,
      rows: p ? p.querySelectorAll(rowSel).length : 0,
      panelH: p ? Math.round(p.getBoundingClientRect().height * 10) / 10 : null,
      bodyH: body ? body.scrollHeight : null,
      focused: !!head && document.activeElement === head,
    };
  };
  window.__hmFold = () => ({
    opp: side('opp-panel', '.grave-head', '.grave-block [data-card-id]'),
    deck: side('deck-panel', '.grave-head', '.grave-block [data-card-id]'),
    active: document.activeElement
      ? document.activeElement.getAttribute('data-focus-key') || document.activeElement.tagName
      : null,
  });
  window.__hmFocus = (panel, sel) => {
    const el = document.querySelector(`#${panel} ${sel}`);
    if (!el) return false;
    el.focus();
    return document.activeElement === el;
  };
})();"#;

/// 工具弹层探针（`__hmTools()`）：开着的 `.tools-pop`（无 `hidden` 且有盒）、卡组「区块」弹层的可点行数与各行箭头、
/// 弹层盒、图例（`#legend-pop` 文字模式）、卡组墓地区头 `aria-expanded`、卡组一次性提示行文本、`html[data-locked]`。
/// `__hmBlank()`：面板 / 弹层 / 按钮之外的一个点（点外部收起用）；`__hmTag(sel, i, id)`：给第 i 个命中节点挂 id。
const TOOLS_PROBE_JS: &str = r#"(() => {
  const shown = (el) => !!el && !el.classList.contains('hidden') && el.getClientRects().length > 0;
  window.__hmTools = () => {
    const deckPop = document.getElementById('deck-tools-pop');
    const rows = deckPop ? [...deckPop.querySelectorAll('.trow.clickable')] : [];
    const box = shown(deckPop) ? deckPop.getBoundingClientRect() : null;
    const pop = document.getElementById('legend-pop');
    const tip = document.getElementById('deck-tool-tip');
    return {
      open: [...document.querySelectorAll('.tools-pop')].filter(shown).map((p) => p.id),
      deckRows: rows.length,
      deckChevs: rows.map((r) => r.querySelector('use')?.getAttribute('href') || null),
      deckPopBox: box ? { w: Math.round(box.width), h: Math.round(box.height) } : null,
      legend: shown(pop),
      legendRows: pop ? pop.querySelectorAll('.legend-row').length : 0,
      deckGrave: document.querySelector('#deck-panel .grave-head')?.getAttribute('aria-expanded') ?? null,
      tip: shown(tip) ? (tip.textContent || '').trim() : null,
      locked: document.documentElement.getAttribute('data-locked'),
    };
  };
  window.__hmBlank = () => {
    const cands = [[960, 540], [960, 80], [960, 1000], [640, 540], [1280, 540], [40, 1040], [1880, 1040]];
    for (const [x, y] of cands) {
      const el = document.elementFromPoint(x, y);
      if (!el || !el.closest('.panel, .tools-pop, .panel-tools, #legend-pop, button, [role=button]')) {
        return { x, y, hit: el ? el.tagName : null };
      }
    }
    return null;
  };
  window.__hmTag = (sel, i, id) => {
    const el = document.querySelectorAll(sel)[i];
    if (!el) return false;
    el.id = id;
    return true;
  };
})();"#;

/// 页内执行 `edit`（推帧 / 点击），稳定后跑 `probe`。
async fn step(tab: &Tab, edit: &str, probe: &str) -> R<Value> {
    tab.eval(edit).await?;
    raf_settle(tab, STEP_MS).await?;
    tab.eval(probe).await
}

/// 真点一次（CDP 鼠标，[`Tab::click`] 的可点判定与落点），稳定后跑 `probe`。
async fn click_step(tab: &Tab, selector: &str, probe: &str) -> R<Value> {
    tab.click(selector, true).await?;
    raf_settle(tab, STEP_MS).await?;
    tab.eval(probe).await
}

/// CDP 按一次键（keyDown + keyUp，派发到当前焦点）。
async fn press(tab: &Tab, key: &str, code: &str, vk: i64, text: &str) -> R<()> {
    for ty in ["keyDown", "keyUp"] {
        let mut ev = json!({
            "type": ty, "key": key, "code": code,
            "windowsVirtualKeyCode": vk, "nativeVirtualKeyCode": vk, "modifiers": 0,
        });
        if ty == "keyDown" {
            ev["text"] = json!(text);
            ev["unmodifiedText"] = json!(text);
        }
        tab.send::<input::DispatchKeyEventParams>(ev).await?;
    }
    Ok(())
}

/// 按一次 Enter（区头的键盘翻转）。
async fn enter(tab: &Tab) -> R<()> {
    press(tab, "Enter", "Enter", 13, "\r").await
}

/// 下发累积到 [`GAME_FRAME`] 的整帧，等 `ready` 成立后稳定一拍。
async fn game_frame(tab: &Tab, ready: &str) -> R<()> {
    push_frame(tab, GAME_FRAME).await?;
    tab.wait_for(ready, 5_000)
        .await
        .map_err(|e| format!("{e}（{GAME_FRAME} 场景没挂出 `{ready}`：{:?}）", tab.logs()))?;
    raf_settle(tab, STEP_MS).await
}

fn check(bad: &mut Vec<String>, ok: bool, msg: impl FnOnce() -> String) {
    if !ok {
        bad.push(msg());
    }
}

fn writes_since(all: &Value, before: usize) -> Vec<Value> {
    all.items().iter().skip(before).cloned().collect()
}

fn is_only_write(writes: &[Value], key: &str, value: bool) -> bool {
    writes.len() == 1 && writes[0].prop(key) == &Value::Bool(value)
}

impl Smoke {
    /// A10-W-21（G26 DOM 半边；台账 G26 原「新增」源码锁 `lock_badges_and_data_locked_follow_ux3` 已删）：
    /// 第 27 帧（未锁）→ 推帧锁定 → 卡组 / 对手 / 战棋三块面板各恰好一枚 `button.lock-badge`，露出的个数 = 显示中的面板数（2），
    /// 每枚 `data-tip` / `aria-label` 是中文词典的 `overlay.lockBadge.{tip,aria}`，`html[data-locked]="true"`，工具条隐藏，
    /// 开锁角标收起 → 推帧切英文，角标说明换英文 → 点卡组角标（Alt 窥视下的点击）只写一次 `clickThroughLocked: false`
    /// → 推帧解锁：锁角标全收、开锁角标与工具条各 2、`data-locked="false"` → 未锁时再点角标不写。
    pub(super) async fn w21(&self) -> R<Outcome> {
        let (zh, en) = dicts(&self.repo)?;
        let init = vec![
            frames_init(&self.repo, &[GAME_FRAME])?,
            dict_init(&zh, &en),
            LOCK_PROBE_JS.to_owned(),
        ];
        let fail = jobj! { "set_setting" => jobj! { "ok" => true } };
        let probe = "window.__hmLockProbe()";
        let steps = self
            .with_wasm_overlay_opts(fail, init, false, async |tab: &Tab| {
                let mut steps = jobj! {};
                game_frame(
                    tab,
                    "document.querySelectorAll('.panel .lock-badge').length >= 2",
                )
                .await?;
                steps.set("unlocked0", tab.eval(probe).await?);
                steps.set("locked", step(tab, "window.__hmLock(true)", probe).await?);
                steps.set(
                    "lockedEn",
                    step(tab, "window.__hmLang('en-US')", probe).await?,
                );
                let before = tab.eval("window.__hmWrites()").await?.len();
                tab.eval("document.querySelector('#deck-panel .lock-badge').click()")
                    .await?;
                raf_settle(tab, STEP_MS).await?;
                let all = tab.eval("window.__hmWrites()").await?;
                steps.set("writesBadge", Value::Array(writes_since(&all, before)));
                steps.set(
                    "unlocked",
                    step(tab, "window.__hmLock(false)", probe).await?,
                );
                let before = tab.eval("window.__hmWrites()").await?.len();
                tab.eval("document.querySelector('#deck-panel .lock-badge').click()")
                    .await?;
                raf_settle(tab, STEP_MS).await?;
                let all = tab.eval("window.__hmWrites()").await?;
                steps.set("writesIdle", Value::Array(writes_since(&all, before)));
                steps.set("crash", strs(crash_logs(tab)));
                Ok(steps)
            })
            .await?;
        let zh_badge = (
            text(&zh, "overlay.lockBadge.tip"),
            text(&zh, "overlay.lockBadge.aria"),
        );
        let en_badge = (
            text(&en, "overlay.lockBadge.tip"),
            text(&en, "overlay.lockBadge.aria"),
        );
        let bad = judge_lock(&steps, &zh_badge, &en_badge);
        Ok(outcome(
            bad.is_empty(),
            jobj! { "steps" => steps, "bad" => strs(bad) },
            "锁定：三块面板各恰好一枚 button.lock-badge，露出 2 枚（卡组 + 对手），data-tip / aria-label 为当前语言的 overlay.lockBadge.{tip,aria}（切英文后换英文），html[data-locked]=true、工具条隐藏、开锁角标收起；点角标只写一次 clickThroughLocked:false；解锁后锁角标 0、开锁角标与工具条各 2、data-locked=false，再点角标不写",
        ))
    }

    /// [`GAME_FRAME`] 的对手面板切语言：
    /// （手牌 8 张，整行加压缩行胶囊 + 已使用 4 行）中文快照 A → 推帧切英文得 B：行键序列同 A（一行不丢不多），手牌行右端
    /// `.cnt` 与胶囊都是英文的「Opening / Turn N」、每行文本都变了，手牌区头 / 已使用区头是英文 → 清空两张表再放回（行全新建）
    /// 得 B0，须与 B 逐字相同
    ///（原位换语言 = 当场重建）→ 切回中文得 C，须与 A 逐字相同。
    pub(super) async fn w22(&self) -> R<Outcome> {
        let (zh, en) = dicts(&self.repo)?;
        let init = vec![
            frames_init(&self.repo, &[GAME_FRAME])?,
            dict_init(&zh, &en),
            OPP_PROBE_JS.to_owned(),
        ];
        let res = self
            .with_wasm_overlay_opts(jobj! {}, init, false, async |tab: &Tab| {
                let mut res = jobj! {};
                game_frame(
                    tab,
                    "document.querySelectorAll('#opp-body [data-opp-hand]').length >= 2",
                )
                .await?;
                // Exercise the WASM tree reader and both translations with two
                // distinct hand entities. Leave the recorded fixture unchanged.
                res.set(
                    "zh",
                    step(
                        tab,
                        "window.__hmPush((s) => ({ ...s, opp: { ...s.opp, hand: s.opp.hand.map((c, i) => \
                         i === 0 ? { ...c, scionRunes: 6 } : i === 1 ? { ...c, cheeseSummonCost: 7 } : c) } }))",
                        "window.__hmOppRows('zh-CN')",
                    )
                    .await?,
                );
                res.set(
                    "en",
                    step(
                        tab,
                        "window.__hmLang('en-US')",
                        "window.__hmOppRows('en-US')",
                    )
                    .await?,
                );
                let emptied = step(
                    tab,
                    "window.__hmPush((s) => { window.__hmOppSaved = s.opp; \
                     return { ...s, opp: { ...s.opp, hand: [], played: [] } }; })",
                    "window.__hmOppRows('en-US')",
                )
                .await?;
                res.set("emptiedRows", emptied.prop("rows").len());
                res.set(
                    "enRebuilt",
                    step(
                        tab,
                        "window.__hmPush((s) => ({ ...s, opp: window.__hmOppSaved }))",
                        "window.__hmOppRows('en-US')",
                    )
                    .await?,
                );
                res.set(
                    "zhAgain",
                    step(
                        tab,
                        "window.__hmLang('zh-CN')",
                        "window.__hmOppRows('zh-CN')",
                    )
                    .await?,
                );
                res.set("crash", strs(crash_logs(tab)));
                Ok(res)
            })
            .await?;
        let bad = judge_opp_lang(&res);
        Ok(outcome(
            bad.is_empty(),
            jobj! { "steps" => res, "bad" => strs(bad) },
            "zh → en：对手手牌 / 已使用行键序列不变（不丢行），手牌行 .cnt 全为英文「Opening / Turn N」、每行文本都变，区头换英文；清空再放回（全新建）与原位切换逐字相同；切回中文与初次逐字相同；无 panic / 未捕获异常",
        ))
    }

    /// A10-W-23（O21「折叠头 / 墓地区头回车折叠，回车后焦点留在新区头」；O24 同款键盘路径）：第 27 帧，焦点放到对手墓地
    /// 区头按 Enter → `aria-expanded=false`、墓地行全卸、正文 `scrollHeight` 变矮、面板不变高、焦点在换新后的区头上
    ///（`data-focus-key=fold:grave:opp`）→ 再 Enter 展开，行数、面板高与正文高复原（±2px）；卡组墓地区头（FoldHead）按
    /// Space 折起（箭头 `#i-chevron-right`、手牌行全卸、变矮、焦点不动）→ Enter 展开复原；一侧折叠不牵动另一侧。
    pub(super) async fn w23(&self) -> R<Outcome> {
        let init = vec![
            frames_init(&self.repo, &[GAME_FRAME])?,
            FOLD_PROBE_JS.to_owned(),
        ];
        let steps = self
            .with_wasm_overlay_opts(jobj! {}, init, false, async |tab: &Tab| {
                let mut steps = jobj! {};
                game_frame(
                    tab,
                    "!!document.querySelector('#opp-panel .grave-head') && \
                     !!document.querySelector('#deck-panel .grave-head')",
                )
                .await?;
                steps.set("before", tab.eval("window.__hmFold()").await?);
                steps.set(
                    "oppFocus",
                    tab.eval("window.__hmFocus('opp-panel', '.grave-head')")
                        .await?,
                );
                enter(tab).await?;
                raf_settle(tab, STEP_MS).await?;
                steps.set("oppFolded", tab.eval("window.__hmFold()").await?);
                enter(tab).await?;
                raf_settle(tab, STEP_MS).await?;
                steps.set("oppOpen", tab.eval("window.__hmFold()").await?);
                steps.set(
                    "deckFocus",
                    tab.eval("window.__hmFocus('deck-panel', '.grave-head')")
                        .await?,
                );
                press(tab, " ", "Space", 32, " ").await?;
                raf_settle(tab, STEP_MS).await?;
                steps.set("deckFolded", tab.eval("window.__hmFold()").await?);
                enter(tab).await?;
                raf_settle(tab, STEP_MS).await?;
                steps.set("deckOpen", tab.eval("window.__hmFold()").await?);
                steps.set("crash", strs(crash_logs(tab)));
                Ok(steps)
            })
            .await?;
        let bad = judge_fold(&steps);
        Ok(outcome(
            bad.is_empty(),
            jobj! { "steps" => steps, "bad" => strs(bad) },
            "对手墓地区头 Enter：aria-expanded=false、墓地行 0、正文变矮、面板不变高、焦点在换新后的区头（fold:grave:opp）；再 Enter 行数与尺寸复原（±2px）；卡组墓地区头 Space 折起（#i-chevron-right、墓地行 0、变矮、焦点留在区头）→ Enter 复原；另一侧不受牵连",
        ))
    }

    /// [`GAME_FRAME`] 下的工具弹层与图例互斥、锁定后收起，以及锁定按钮的二次确认：
    /// 真点（CDP 鼠标）卡组「区块」→ 只开 `#deck-tools-pop`（5 个可点行、有盒）→ 点对手「调整」→ 只开对手的（同时至多一个）
    /// → 再点同一按钮收起 → 开卡组「区块」点其中「墓地」行：弹层不收、卡组墓地折起、该行箭头换 `#i-chevron-right` → 在面板外
    /// 按下：弹层收起 → 图例按钮开 / 再点关 → 开「区块」后推帧锁定：弹层收起；解锁开图例后推帧锁定：图例收起 → 解锁，
    /// 卡组「锁定」按钮首点只出 `tools.lockHint` 提示行、不写，再点写一次 `clickThroughLocked: true` 并换 `tools.lockedToast`。
    pub(super) async fn w24(&self) -> R<Outcome> {
        let (zh, en) = dicts(&self.repo)?;
        let init = vec![
            frames_init(&self.repo, &[GAME_FRAME])?,
            dict_init(&zh, &en),
            TOOLS_PROBE_JS.to_owned(),
        ];
        let fail = jobj! { "set_setting" => jobj! { "ok" => true } };
        let probe = "window.__hmTools()";
        let steps = self
            .with_wasm_overlay_opts(fail, init, false, async |tab: &Tab| {
                let mut steps = jobj! {};
                game_frame(
                    tab,
                    "!!document.querySelector('#deck-tool-blocks') && \
                     !!document.querySelector('#opp-tool-adjust') && \
                     !!document.querySelector('#deck-panel .grave-head')",
                )
                .await?;
                steps.set("start", tab.eval(probe).await?);
                steps.set("blocks", click_step(tab, "#deck-tool-blocks", probe).await?);
                steps.set(
                    "adjustOpp",
                    click_step(tab, "#opp-tool-adjust", probe).await?,
                );
                steps.set(
                    "adjustOppAgain",
                    click_step(tab, "#opp-tool-adjust", probe).await?,
                );
                click_step(tab, "#deck-tool-blocks", probe).await?;
                let tagged = tab
                    .eval(
                        "window.__hmTag('#deck-tools-pop .trow.clickable', 4, 'hm-w24-grave-row')",
                    )
                    .await?;
                if !tagged.truthy() {
                    return Err("卡组「区块」弹层没有第 5 个可点行（墓地）".to_owned());
                }
                steps.set(
                    "blockFlip",
                    click_step(tab, "#hm-w24-grave-row", probe).await?,
                );
                let blank = tab.eval("window.__hmBlank()").await?;
                if blank.is_nullish() {
                    return Err("页面上找不到面板 / 弹层之外的空白点".to_owned());
                }
                let (x, y) = (blank.prop("x").num(), blank.prop("y").num());
                mouse(tab, "mouseMoved", x, y, 0).await?;
                mouse(tab, "mousePressed", x, y, 1).await?;
                mouse(tab, "mouseReleased", x, y, 0).await?;
                raf_settle(tab, STEP_MS).await?;
                steps.set("blank", blank);
                steps.set("outside", tab.eval(probe).await?);
                steps.set("legend", click_step(tab, "#deck-tool-legend", probe).await?);
                steps.set(
                    "legendAgain",
                    click_step(tab, "#deck-tool-legend", probe).await?,
                );
                steps.set(
                    "beforeLock1",
                    click_step(tab, "#deck-tool-blocks", probe).await?,
                );
                steps.set("lock1", step(tab, "window.__hmLock(true)", probe).await?);
                step(tab, "window.__hmLock(false)", probe).await?;
                steps.set(
                    "beforeLock2",
                    click_step(tab, "#deck-tool-legend", probe).await?,
                );
                steps.set("lock2", step(tab, "window.__hmLock(true)", probe).await?);
                step(tab, "window.__hmLock(false)", probe).await?;
                let before = tab.eval("window.__hmWrites()").await?.len();
                steps.set("lockHint", click_step(tab, "#deck-tool-lock", probe).await?);
                let all = tab.eval("window.__hmWrites()").await?;
                steps.set("writesHint", Value::Array(writes_since(&all, before)));
                steps.set("lockTool", click_step(tab, "#deck-tool-lock", probe).await?);
                let all = tab.eval("window.__hmWrites()").await?;
                steps.set("writesLock", Value::Array(writes_since(&all, before)));
                steps.set("crash", strs(crash_logs(tab)));
                Ok(steps)
            })
            .await?;
        let hints = (text(&zh, "tools.lockHint"), text(&zh, "tools.lockedToast"));
        let bad = judge_tools(&steps, &hints);
        Ok(outcome(
            bad.is_empty(),
            jobj! { "steps" => steps, "bad" => strs(bad) },
            "区块 → 只开 #deck-tools-pop（5 行、有盒）；对手调整 → 只开 #opp-tools-pop；再点收起；弹层内点墓地行：弹层不收、卡组墓地折起、该行箭头 #i-chevron-right；面板外按下收起；图例开 / 关；锁定那一刻弹层与图例都收；锁定按钮首点只出 lockHint 不写，再点写一次 clickThroughLocked:true 并出 lockedToast；无 panic / 未捕获异常",
        ))
    }
}

fn crash_bad(bad: &mut Vec<String>, steps: &Value) {
    check(bad, steps.prop("crash").len() == 0, || {
        format!(
            "页面有 panic / 未捕获异常：{}",
            steps.prop("crash").to_compact()
        )
    });
}

fn judge_lock(steps: &Value, zh: &(String, String), en: &(String, String)) -> Vec<String> {
    let mut bad = Vec::new();
    let plan = [
        ("unlocked0", false, zh),
        ("locked", true, zh),
        ("lockedEn", true, en),
        ("unlocked", false, en),
    ];
    for (name, locked, (tip, aria)) in plan {
        let s = steps.prop(name);
        let want_attr = if locked { "true" } else { "false" };
        let attr = s.prop("locked").as_str();
        check(&mut bad, attr == Some(want_attr), || {
            format!("{name}：html[data-locked] = {attr:?}，应为 {want_attr}")
        });
        let shown = s.prop("shownPanels").num();
        check(&mut bad, shown == 2.0, || {
            format!("{name}：显示中的面板 {shown} 块，应为 2（卡组 + 对手）")
        });
        let (lock_n, open_n) = if locked { (shown, 0.0) } else { (0.0, shown) };
        for (key, want, what) in [
            ("visibleLock", lock_n, "露出的锁角标"),
            ("visibleUnlock", open_n, "露出的开锁角标"),
            ("toolsShown", open_n, "显示的工具条"),
        ] {
            let got = s.prop(key).num();
            check(&mut bad, got == want, || {
                format!("{name}：{what} {got}，应为 {want}")
            });
        }
        for id in ["deck-panel", "opp-panel", "bg-panel"] {
            let p = s.at(&["panels", id]);
            if p.is_nullish() {
                check(&mut bad, id == "bg-panel", || {
                    format!("{name}：#{id} 不在 DOM")
                });
                continue;
            }
            let badges = p.prop("badges").items();
            if badges.len() != 1 || badges[0].prop("tag").as_str() != Some("BUTTON") {
                bad.push(format!(
                    "{name}：#{id} 应恰好一枚 button.lock-badge，实为 {}",
                    p.prop("badges").to_compact()
                ));
                continue;
            }
            let b = &badges[0];
            let want_visible = locked && p.prop("shown").truthy();
            check(&mut bad, b.prop("visible").truthy() == want_visible, || {
                format!(
                    "{name}：#{id} 锁角标露出 = {}，应为 {want_visible}",
                    b.prop("visible").truthy()
                )
            });
            let (got_tip, got_aria) = (b.prop("tip").as_str(), b.prop("aria").as_str());
            check(
                &mut bad,
                got_tip == Some(tip.as_str()) && got_aria == Some(aria.as_str()),
                || {
                    format!(
                        "{name}：#{id} 角标 data-tip / aria-label = {got_tip:?} / {got_aria:?}，应为 {tip:?} / {aria:?}"
                    )
                },
            );
        }
    }
    let badge = steps.prop("writesBadge").items();
    check(
        &mut bad,
        is_only_write(badge, "clickThroughLocked", false),
        || {
            format!(
                "锁定时点角标应只写一次 {{clickThroughLocked:false}}，实为 {}",
                steps.prop("writesBadge").to_compact()
            )
        },
    );
    check(&mut bad, steps.prop("writesIdle").len() == 0, || {
        format!(
            "未锁时点角标不应写设置，实为 {}",
            steps.prop("writesIdle").to_compact()
        )
    });
    crash_bad(&mut bad, steps);
    bad
}

fn row_keys(snap: &Value) -> Vec<String> {
    snap.prop("rows")
        .items()
        .iter()
        .map(|r| r.prop("k").as_str().unwrap_or_default().to_owned())
        .collect()
}

fn judge_opp_lang(res: &Value) -> Vec<String> {
    let mut bad = Vec::new();
    let (zh, en) = (res.prop("zh"), res.prop("en"));
    if zh.is_nullish() || en.is_nullish() {
        bad.push("没找到 #opp-body".to_owned());
        return bad;
    }
    let keys = row_keys(zh);
    let hand = keys.iter().filter(|k| k.starts_with("hand:")).count();
    let played = keys.iter().filter(|k| k.starts_with("played:")).count();
    check(&mut bad, hand >= 2 && played >= 1, || {
        format!("场景没构成：中文快照手牌 {hand} 行、已使用 {played} 行（应 ≥2 / ≥1）")
    });
    for (name, lang) in [
        ("zh", "zh-CN"),
        ("en", "en-US"),
        ("enRebuilt", "en-US"),
        ("zhAgain", "zh-CN"),
    ] {
        let s = res.prop(name);
        check(
            &mut bad,
            s.prop("runesOk").truthy() && s.prop("summonCostOk").truthy(),
            || format!("{name} 手牌提示缺少对应语言的双符文或召唤随从费用"),
        );
        check(&mut bad, s.prop("htmlLang").as_str() == Some(lang), || {
            format!(
                "{name}：html[lang] = {:?}，应为 {lang}",
                s.prop("htmlLang").as_str()
            )
        });
        check(&mut bad, s.prop("cntsOk").truthy(), || {
            format!(
                "{name}：手牌行 .cnt 不全是 {lang} 的「起手 / 回合 N」：{}",
                s.prop("cnts").to_compact()
            )
        });
        check(
            &mut bad,
            s.prop("handHead").as_str() == s.prop("handHeadWant").as_str(),
            || {
                format!(
                    "{name}：手牌区头 {:?}，应为 {:?}",
                    s.prop("handHead").as_str(),
                    s.prop("handHeadWant").as_str()
                )
            },
        );
        check(&mut bad, s.prop("playedHeadOk").truthy(), || {
            format!(
                "{name}：区头里没有 {lang} 的「已使用」：{}",
                s.prop("heads").to_compact()
            )
        });
    }
    let en_keys = row_keys(en);
    check(&mut bad, en_keys == keys, || {
        format!("切英文后行键序列变了（丢行 / 多行 / 换位）：{keys:?} → {en_keys:?}")
    });
    if en_keys == keys {
        let (zr, er) = (zh.prop("rows").items(), en.prop("rows").items());
        for (i, (a, b)) in zr.iter().zip(er).enumerate() {
            let k = a.prop("k").as_str().unwrap_or_default();
            if k.starts_with("hand:") && a.prop("t").same(b.prop("t")) {
                bad.push(format!(
                    "第 {i} 行（{k}）切英文后文本没变：{:?}",
                    b.prop("t").as_str()
                ));
            }
        }
    }
    let emptied = res.prop("emptiedRows").num();
    check(&mut bad, emptied == 0.0, || {
        format!("清空两张表后仍有 {emptied} 行（没构成重建）")
    });
    let rebuilt = res.prop("enRebuilt");
    for part in ["rows", "heads"] {
        check(&mut bad, en.prop(part).same(rebuilt.prop(part)), || {
            format!(
                "原位切英文的 {part} 与当场重建不同：{} ≠ {}",
                en.prop(part).to_compact(),
                rebuilt.prop(part).to_compact()
            )
        });
        let again = res.prop("zhAgain");
        check(&mut bad, zh.prop(part).same(again.prop(part)), || {
            format!(
                "切回中文的 {part} 与初次不同：{} ≠ {}",
                zh.prop(part).to_compact(),
                again.prop(part).to_compact()
            )
        });
    }
    crash_bad(&mut bad, res);
    bad
}

/// 一侧折叠后的判定：`folded` 为折起那一步、`open` 为展开那一步，`base` 为初态。
fn judge_fold_side(bad: &mut Vec<String>, steps: &Value, side: &str, folded: &str, open: &str) {
    let base = steps.at(&["before", side]);
    let (f, o) = (steps.at(&[folded, side]), steps.at(&[open, side]));
    check(
        bad,
        base.prop("head").truthy()
            && base.prop("expanded").as_str() == Some("true")
            && base.prop("rows").num() >= 1.0,
        || {
            format!(
                "before {side}：区头应在、展开、至少 1 行：{}",
                base.to_compact()
            )
        },
    );
    check(
        bad,
        f.prop("expanded").as_str() == Some("false") && f.prop("rows").num() == 0.0,
        || {
            format!(
                "{folded} {side}：应 aria-expanded=false 且行全卸：{}",
                f.to_compact()
            )
        },
    );
    check(
        bad,
        f.prop("focused").truthy() && o.prop("focused").truthy(),
        || {
            format!(
                "{side}：键盘翻转后焦点应留在（当前这枚）区头上：折起 {} / 展开 {}",
                f.prop("focused").truthy(),
                o.prop("focused").truthy()
            )
        },
    );
    let (b_body, f_body, o_body) = (
        base.prop("bodyH").num(),
        f.prop("bodyH").num(),
        o.prop("bodyH").num(),
    );
    let (b_panel, f_panel, o_panel) = (
        base.prop("panelH").num(),
        f.prop("panelH").num(),
        o.prop("panelH").num(),
    );
    check(bad, f_body < b_body && f_panel <= b_panel + 1.0, || {
        format!("{folded} {side}：正文应变矮、面板不变高：正文 {b_body} → {f_body}，面板 {b_panel} → {f_panel}")
    });
    check(
        bad,
        o.prop("expanded").as_str() == Some("true") && o.prop("rows").same(base.prop("rows")),
        || {
            format!(
                "{open} {side}：应 aria-expanded=true、行数回到 {}：{}",
                base.prop("rows").num(),
                o.to_compact()
            )
        },
    );
    check(
        bad,
        (o_body - b_body).abs() <= SIZE_EPS && (o_panel - b_panel).abs() <= SIZE_EPS,
        || {
            format!("{open} {side}：尺寸应复原（±{SIZE_EPS}px）：正文 {b_body} → {o_body}，面板 {b_panel} → {o_panel}")
        },
    );
}

fn judge_fold(steps: &Value) -> Vec<String> {
    let mut bad = Vec::new();
    for (name, sel) in [("oppFocus", ".grave-head"), ("deckFocus", ".grave-head")] {
        check(&mut bad, steps.prop(name).truthy(), || {
            format!("{sel} 拿不到焦点")
        });
    }
    judge_fold_side(&mut bad, steps, "opp", "oppFolded", "oppOpen");
    judge_fold_side(&mut bad, steps, "deck", "deckFolded", "deckOpen");
    for name in ["oppFolded", "oppOpen"] {
        let active = steps.at(&[name, "active"]).as_str();
        check(&mut bad, active == Some("fold:grave:opp"), || {
            format!("{name}：焦点 data-focus-key = {active:?}，应为 fold:grave:opp")
        });
    }
    // 一侧折叠不牵动另一侧；FoldHead 的箭头随折叠表
    let deck_rows = steps.at(&["before", "deck", "rows"]);
    check(
        &mut bad,
        steps.at(&["oppFolded", "deck", "rows"]).same(deck_rows),
        || "对手墓地折起时卡组手牌行数变了".to_owned(),
    );
    let opp_rows = steps.at(&["before", "opp", "rows"]);
    check(
        &mut bad,
        steps.at(&["deckFolded", "opp", "rows"]).same(opp_rows),
        || "卡组手牌折起时对手墓地行数变了".to_owned(),
    );
    for (name, want) in [
        ("deckFolded", "#i-chevron-right"),
        ("deckOpen", "#i-chevron-down"),
    ] {
        let chev = steps.at(&[name, "deck", "chev"]).as_str();
        check(&mut bad, chev == Some(want), || {
            format!("{name}：卡组墓地区头箭头 {chev:?}，应为 {want}")
        });
    }
    crash_bad(&mut bad, steps);
    bad
}

fn open_pops(s: &Value) -> Vec<String> {
    s.prop("open")
        .items()
        .iter()
        .map(|v| v.as_str().unwrap_or_default().to_owned())
        .collect()
}

fn judge_tools(steps: &Value, (hint, toast): &(String, String)) -> Vec<String> {
    let mut bad = Vec::new();
    let pops = |name: &str, want: &[&str], bad: &mut Vec<String>| {
        let got = open_pops(steps.prop(name));
        check(bad, got == want, || {
            format!("{name}：开着的弹层 {got:?}，应为 {want:?}")
        });
    };
    pops("start", &[], &mut bad);
    pops("blocks", &["deck-tools-pop"], &mut bad);
    let blocks = steps.prop("blocks");
    let box_ok =
        blocks.at(&["deckPopBox", "w"]).num() > 0.0 && blocks.at(&["deckPopBox", "h"]).num() > 0.0;
    check(
        &mut bad,
        blocks.prop("deckRows").num() == 5.0 && box_ok,
        || {
            format!(
                "blocks：卡组「区块」弹层应 5 个可点行且有盒：{} 行，盒 {}",
                blocks.prop("deckRows").num(),
                blocks.prop("deckPopBox").to_compact()
            )
        },
    );
    pops("adjustOpp", &["opp-tools-pop"], &mut bad);
    pops("adjustOppAgain", &[], &mut bad);
    pops("blockFlip", &["deck-tools-pop"], &mut bad);
    let flip = steps.prop("blockFlip");
    check(
        &mut bad,
        steps.at(&["start", "deckGrave"]).as_str() == Some("true")
            && flip.prop("deckGrave").as_str() == Some("false"),
        || {
            format!(
                "blockFlip：卡组墓地区头 aria-expanded 应 true → false，实为 {:?} → {:?}",
                steps.at(&["start", "deckGrave"]).as_str(),
                flip.prop("deckGrave").as_str()
            )
        },
    );
    let chev = flip.prop("deckChevs").idx(4).as_str();
    check(&mut bad, chev == Some("#i-chevron-right"), || {
        format!("blockFlip：弹层「墓地」行箭头 {chev:?}，应为 #i-chevron-right（翻转后重画）")
    });
    pops("outside", &[], &mut bad);
    check(
        &mut bad,
        steps.at(&["outside", "deckGrave"]).as_str() == Some("false"),
        || "outside：点面板外不应翻动墓地折叠".to_owned(),
    );
    for (name, want) in [
        ("legend", true),
        ("legendAgain", false),
        ("beforeLock2", true),
        ("lock2", false),
    ] {
        let got = steps.at(&[name, "legend"]).truthy();
        check(&mut bad, got == want, || {
            format!("{name}：图例开着 = {got}，应为 {want}")
        });
    }
    check(
        &mut bad,
        steps.at(&["legend", "legendRows"]).num() > 0.0,
        || "legend：图例没有行".to_owned(),
    );
    pops("legend", &[], &mut bad);
    pops("beforeLock1", &["deck-tools-pop"], &mut bad);
    pops("lock1", &[], &mut bad);
    for name in ["lock1", "lock2"] {
        let attr = steps.at(&[name, "locked"]).as_str();
        check(&mut bad, attr == Some("true"), || {
            format!("{name}：html[data-locked] = {attr:?}，应为 true")
        });
    }
    let tip = steps.at(&["lockHint", "tip"]).as_str();
    check(&mut bad, tip == Some(hint.as_str()), || {
        format!("lockHint：首点锁定按钮的提示行 {tip:?}，应为 tools.lockHint {hint:?}")
    });
    check(&mut bad, steps.prop("writesHint").len() == 0, || {
        format!(
            "lockHint：首点不应写设置，实为 {}",
            steps.prop("writesHint").to_compact()
        )
    });
    let writes = steps.prop("writesLock").items();
    check(
        &mut bad,
        is_only_write(writes, "clickThroughLocked", true),
        || {
            format!(
                "lockTool：两次点击合计应只写一次 {{clickThroughLocked:true}}，实为 {}",
                steps.prop("writesLock").to_compact()
            )
        },
    );
    let tip = steps.at(&["lockTool", "tip"]).as_str();
    check(&mut bad, tip == Some(toast.as_str()), || {
        format!("lockTool：再点后提示行 {tip:?}，应为 tools.lockedToast {toast:?}")
    });
    crash_bad(&mut bad, steps);
    bad
}
