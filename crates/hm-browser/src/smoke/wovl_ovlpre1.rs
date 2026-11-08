//! A10-W-17 ～ 20：ovl-pre-1 四项（r15a A 组，悬浮层切默认 WASM 前必收）的真 DOM 场景——此前只有抽逻辑重放的原生单测
//!（报告 `impl/r15/reports/ovl-pre-1.md`）。是 [`super`]（wovl）的子模块，直接复用其私有的起页 / 推帧 / 稳定助手与探针。
//!
//! - W-17（①，b4866516）：`html[lang]` 跟帧——zh-CN 首帧不重写、en-US 帧到即换 lang / `--hm-font` / 文案、同值与空串不写；
//! - W-18（②，449789f5）：样式纪元——开 / 关强制配色、换语言后对手手牌标记胶囊重排、卡组 / 对手副标题重删；
//! - W-19（③，47e70d3f）：战棋副标题——样式表落定 / 强制配色换代后清掉按旧样式记的摘除数，补回 chip；
//! - W-20（④，3acc8523）：自绘 tip 跟随锚点——带键 `<For>` 挪位就跟、行被摘 / 面板收起就收。
//!
//! 「样式变了」统一用 CSSOM 可构造样式表（[`OVLPRE1_JS`] 的 `__hmSheet`，同 wovl `LATE_FONT_JS`：页面 CSP 拦 `<style>`），
//! 把字号改大的规则挂在被测条件下（`@media (forced-colors: …)` / `html[lang='en-US']`），条件一变才生效；无头 Linux 上
//! 雅黑 / Segoe 都不在，单靠真实字体栈测不出宽度变化。

use chromiumoxide::cdp::browser_protocol::emulation;
use serde_json::json;

use super::{
    crash_logs, frames_init, outcome, push_frame, raf_settle, strs, sub_step, FONT_GATE_JS,
    OHM_FRAME, POOL_FRAME, PROBES_JS, WIDE,
};
use crate::browser::{Tab, R};
use crate::jobj;
use crate::json::J;
use crate::smoke::checks::Outcome;
use crate::smoke::{scenarios, Smoke};

/// 副标题 chip 与对手手牌标记胶囊的大字号（同 wovl `LATE_FONT_JS`：W-10 实测 30px 胶囊构成 >10% 压盖、40px 副标题溢出）。
const BIG_CHIPS: &str = "#opp-sub .sub-chip, #deck-sub .sub-chip { font-size: 40px !important; } \
     #opp-hand-markers-chips .ohm-chip { font-size: 30px !important; }";
/// 同 [`BIG_CHIPS`]，只在 `html[lang='en-US']` 下生效（W-18 换语言一路）。
const BIG_CHIPS_EN: &str =
    "html[lang='en-US'] #opp-sub .sub-chip, html[lang='en-US'] #deck-sub .sub-chip \
     { font-size: 40px !important; } \
     html[lang='en-US'] #opp-hand-markers-chips .ohm-chip { font-size: 30px !important; }";
/// 战棋副标题 chip 大字号（W-19 样式表落定一路：先挂上量出摘除，再摘掉 = 「成品样式更窄」）。
const BG_BIG: &str = "#bg-sub .sub-chip { font-size: 40px !important; }";
/// 同 [`BG_BIG`]，只在没开强制配色时生效（W-19 强制配色一路：开强制配色 = 样式变窄）。
const BG_BIG_UNFORCED: &str =
    "@media (forced-colors: none) { #bg-sub .sub-chip { font-size: 40px !important; } }";

/// 本组探针（排在替身、`__hmPush` 之后、页面脚本之前）：
/// - `__hmLangLog`：`<html lang>` 每次写入 `[旧值, 新值]`（MutationObserver 从起页就盯着，含 boot.rs 那一次）；
/// - `__hmLang(lang, dict)`：推帧改 `state.lang`，`dict` = `'en'`（`__HM_EN__`）/ `'zh'`（首推时记下的中文词典）/ `null`（不动）；
/// - `__hmLangProbe()`：`html[lang]`、`--hm-font` 计算值、卡组页脚「牌库 N」药丸文案（没有时退到 `#deck-panel` 全文）与写入记录；
/// - `__hmSheet(name, css)`：按名挂 / 换 / 摘（`css` 为空）一张可构造样式表；`__hmForced()`：强制配色此刻是否生效；
/// - `__hmBgSub(gold)` / `__hmBgSubs()`：推帧给战棋头部三枚胶囊（回合 / 酒馆 / 金币，金币文案 = `gold`）/ 量 `#bg-sub`；
/// - `__hmHover(i)`：对卡组面板主牌库第 i 行的 tip 锚点派发 `mouseover`（不动真鼠标：行挪到光标下不会引起真 mouseout /
///   mouseover 把 tip 换走）；`__hmTipShown()` / `__hmTip()`：tip 显隐、锚点是否在文档、落位与按 `tip.rs` `place_tip`
///   公式从锚点当前矩形算出的应在位置；`__hmPlay(ix)`：推帧隐藏当前可见主牌库第 ix 行，保留其余行的稳定键。
pub(super) const OVLPRE1_JS: &str = r"(() => {
  const root = () => document.documentElement;
  const log = [];
  window.__hmLangLog = log;
  new MutationObserver((recs) => {
    const mine = recs.filter((r) => r.target === document.documentElement && r.attributeName === 'lang');
    mine.forEach((r, i) => log.push([r.oldValue,
      i + 1 < mine.length ? mine[i + 1].oldValue : root().getAttribute('lang')]));
  }).observe(document, { subtree: true, attributes: true, attributeOldValue: true, attributeFilter: ['lang'] });
  let zh = null;
  window.__hmLang = (lang, dict) => window.__hmPush((s) => {
    if (!zh) zh = s.i18n;
    const i18n = dict === 'en' ? window.__HM_EN__ : dict === 'zh' ? zh : s.i18n;
    return { ...s, lang, i18n };
  });
  window.__hmLangProbe = () => {
    const pill = document.querySelector('#deck-footer .foot-pill.deck');
    const host = pill || document.getElementById('deck-panel');
    return { lang: root().getAttribute('lang'),
      font: getComputedStyle(root()).getPropertyValue('--hm-font').trim(),
      text: host ? (host.textContent || '').trim() : null, from: pill ? 'pill' : host ? 'panel' : null,
      log: log.slice() };
  };
  const sheets = new Map();
  window.__hmSheet = (name, css) => {
    const old = sheets.get(name);
    sheets.delete(name);
    let list = document.adoptedStyleSheets.filter((s) => s !== old);
    if (css) {
      const sh = new CSSStyleSheet();
      sh.replaceSync(css);
      sheets.set(name, sh);
      list = [...list, sh];
    }
    document.adoptedStyleSheets = list;
    return [...sheets.keys()];
  };
  window.__hmForced = () => matchMedia('(forced-colors: active)').matches;
  const bgSub = (gold) => [
    { kind: 'turn', text: { raw: '第 12 回合' }, prio: 1 },
    { kind: 'tier', text: { raw: '酒馆等级 5' }, prio: 2 },
    { kind: 'gold', text: { raw: gold }, prio: 3 },
  ];
  window.__hmBgSub = (gold) => window.__hmPush((s) => ({ ...s, bgPanel: { ...s.bgPanel, sub: bgSub(gold) } }));
  window.__hmBgSubs = () => {
    const el = document.getElementById('bg-sub');
    if (!el) return null;
    const chips = [...el.querySelectorAll('.sub-chip')].filter((c) => c.getClientRects().length > 0);
    return { n: chips.length, sw: el.scrollWidth, cw: el.clientWidth,
      text: chips.map((c) => (c.textContent || '').trim()) };
  };
  const SEL = '[data-tip], [data-tip-kv], [data-tip-legend], [data-tip-title]';
  window.__hmHover = (i) => {
    const rows = [...document.querySelectorAll('#deck-panel [data-deck-main]')];
    const row = rows[i];
    const a = row ? (row.querySelector('.pct[data-tip]') || (row.matches(SEL) ? row : row.querySelector(SEL))) : null;
    if (!a) return { rows: rows.length, anchor: false };
    window.__hmTipA = a;
    a.dispatchEvent(new MouseEvent('mouseover', { bubbles: true, cancelable: true, composed: true, view: window }));
    return { rows: rows.length, anchor: true, card: row.getAttribute('data-card-id') };
  };
  window.__hmTipShown = () => {
    const t = document.getElementById('hm-tip');
    return !!t && !t.hidden && t.classList.contains('show');
  };
  window.__hmTip = () => {
    const t = document.getElementById('hm-tip');
    const a = window.__hmTipA;
    if (!t || !a) return null;
    const r = a.getBoundingClientRect();
    const b = t.getBoundingClientRect();
    const E = 8;
    let top = r.top - b.height - 8;
    if (top < E) top = r.top + r.height + 8;
    top = Math.round(Math.max(Math.min(top, innerHeight - b.height - E), E));
    const left = Math.round(Math.max(Math.min(r.left + r.width / 2 - b.width / 2, innerWidth - b.width - E), E));
    return { shown: window.__hmTipShown(), connected: a.isConnected,
      aTop: Math.round(r.top), aH: Math.round(r.height), aW: Math.round(r.width),
      left: parseFloat(t.style.left), top: parseFloat(t.style.top), wantLeft: left, wantTop: top };
  };
  window.__hmPlay = (ix) => window.__hmPush((s) => {
    let visible = -1;
    return { ...s, deck: { ...s.deck, cards: (s.deck.cards || []).map((c) =>
      c.hidden ? c : (++visible === ix ? { ...c, hidden: true } : c)) } };
  });
})();";

/// 页内挂 / 摘一张可构造样式表的表达式（`css` 为 `None` 摘掉）。
fn sheet_js(name: &str, css: Option<&str>) -> String {
    let css = css.map_or_else(|| "null".to_owned(), |c| J::from(c).to_compact());
    format!("window.__hmSheet('{name}', {css})")
}

/// CDP 开 / 关强制配色（`Emulation.setEmulatedMedia` 整组覆盖：深色、减弱动效同起页时 [`crate::browser`] 的设置）。
async fn forced_colors(tab: &Tab, on: bool) -> R<()> {
    let forced = if on { "active" } else { "" };
    tab.send::<emulation::SetEmulatedMediaParams>(json!({
        "media": "",
        "features": [
            { "name": "prefers-color-scheme", "value": "dark" },
            { "name": "prefers-reduced-motion", "value": "reduce" },
            { "name": "forced-colors", "value": forced },
            { "name": "prefers-contrast", "value": "" },
        ],
    }))
    .await?;
    Ok(())
}

/// 战棋副标题的一步：页内执行 `edit`，稳定后量 `__hmBgSubs()`。
pub(super) async fn bg_step(tab: &Tab, edit: &str) -> R<J> {
    tab.eval(edit).await?;
    raf_settle(tab, 300).await?;
    tab.eval("window.__hmBgSubs()").await
}

/// 战棋副标题「当场重画」：金币文案先换再换回 `gold`（胶囊换一组，摘除数从 0 按此刻样式重量），同状态下的正确 chip 数。
pub(super) async fn bg_fresh(tab: &Tab, gold: &str) -> R<J> {
    bg_step(tab, "window.__hmBgSub('金币 99/99')").await?;
    bg_step(tab, &format!("window.__hmBgSub('{gold}')")).await
}

async fn wait_tip(tab: &Tab, what: &str) -> R<()> {
    tab.wait_for("window.__hmTipShown()", 3_000)
        .await
        .map_err(|e| format!("{e}（{what}后 #hm-tip 没出现；页面日志：{:?}）", tab.logs()))
}

impl Smoke {
    /// A10-W-17（ovl-pre-1 ① NEW-r15a-mainui-01，b4866516）：起页（中文首帧）→ `<html lang>` 写入只有 boot.rs 那一次
    ///（首帧与现值同为 zh-CN 不重写）；推 en-US 帧（带英文词典）→ lang = en-US、`--hm-font` 换掉中文栈、页脚「牌库」变
    /// 「Deck」，恰多一次写入；同值帧 / 空串帧 → 不写、lang 仍 en-US；推回 zh-CN → lang、字体栈、文案复原，再多一次写入。
    pub(in crate::smoke) async fn w17(&self) -> R<Outcome> {
        let en = scenarios::load_json(&self.repo, "locales/en-US.json")?;
        let zh = scenarios::load_json(&self.repo, "locales/zh-CN.json")?;
        let word = |d: &J| d.get("overlay.deck").as_str().unwrap_or("?").to_owned();
        let (zh_deck, en_deck) = (word(&zh), word(&en));
        let init = vec![
            format!("window.__HM_EN__ = {};", en.to_compact()),
            OVLPRE1_JS.to_owned(),
        ];
        let res = self
            .with_wasm_overlay_opts(J::obj(), init, false, async |tab: &Tab| {
                let mut out = J::obj();
                out.set("load", tab.eval("window.__hmLangProbe()").await?);
                for (step, edit) in [
                    ("en", "window.__hmLang('en-US', 'en')"),
                    ("enAgain", "window.__hmLang('en-US', null)"),
                    ("empty", "window.__hmLang('', null)"),
                    ("zh", "window.__hmLang('zh-CN', 'zh')"),
                ] {
                    tab.eval(edit).await?;
                    raf_settle(tab, 300).await?;
                    out.set(step, tab.eval("window.__hmLangProbe()").await?);
                }
                out.set("crash", strs(crash_logs(tab)));
                Ok(out)
            })
            .await?;
        let bad = judge_lang(&res, &zh_deck, &en_deck);
        Ok(outcome(
            bad.is_empty(),
            jobj! { "steps" => res, "bad" => strs(bad) },
            "起页 html[lang] 只有 boot 写的一次 zh-CN；en-US 帧 → lang = en-US、--hm-font 换栈、页脚文案换英文、多写一次；同值 / 空串帧不写；切回 zh-CN 全部复原",
        ))
    }

    /// A10-W-18（ovl-pre-1 ② NEW-r15a-ovl-perf-1-01，449789f5）：下发第 50 帧（对手手牌标记 9 枚胶囊）、对手副标题凑满 chip。
    /// 构成：直接挂大字号样式表（不经任何换代触发）→ 胶囊压盖 >10%、两处副标题溢出（stale）；摘掉。
    /// 强制配色：大字号规则挂在 `@media (forced-colors: active)` 下，CDP 开强制配色 → 两帧内胶囊重排到压盖 ≤10%（或小于 stale）、
    /// 副标题重删不溢出；关掉 → 回到起始的压盖与 chip 数。换语言：规则挂在 `html[lang='en-US']` 下，推只改 `lang` 的帧（词典不动）
    /// → 同样重排 / 重删；推回 zh-CN → 复原。
    pub(in crate::smoke) async fn w18(&self) -> R<Outcome> {
        let init = vec![
            PROBES_JS.to_owned(),
            OVLPRE1_JS.to_owned(),
            frames_init(&self.repo, &[OHM_FRAME])?,
        ];
        let res = self
            .with_wasm_overlay_opts(J::obj(), init, false, async |tab: &Tab| {
                let mut out = J::obj();
                push_frame(tab, OHM_FRAME).await?;
                raf_settle(tab, 300).await?;
                out.set(
                    "base",
                    sub_step(tab, &format!("window.__hmOppChips({WIDE})")).await?,
                );
                out.set(
                    "stale",
                    sub_step(tab, &sheet_js("stale", Some(BIG_CHIPS))).await?,
                );
                tab.eval(&sheet_js("stale", None)).await?;
                let fc_css = format!("@media (forced-colors: active) {{ {BIG_CHIPS} }}");
                tab.eval(&sheet_js("fc", Some(&fc_css))).await?;
                raf_settle(tab, 200).await?;
                forced_colors(tab, true).await?;
                raf_settle(tab, 400).await?;
                out.set("fcMatch", tab.eval("window.__hmForced()").await?);
                out.set("fcOn", tab.eval("window.__hmSubs()").await?);
                forced_colors(tab, false).await?;
                raf_settle(tab, 400).await?;
                out.set("fcOff", tab.eval("window.__hmSubs()").await?);
                tab.eval(&sheet_js("fc", None)).await?;
                tab.eval(&sheet_js("lang", Some(BIG_CHIPS_EN))).await?;
                raf_settle(tab, 200).await?;
                out.set(
                    "langOn",
                    sub_step(tab, "window.__hmLang('en-US', null)").await?,
                );
                out.set(
                    "langHtml",
                    tab.eval("document.documentElement.getAttribute('lang')")
                        .await?,
                );
                out.set(
                    "langOff",
                    sub_step(tab, "window.__hmLang('zh-CN', null)").await?,
                );
                out.set("crash", strs(crash_logs(tab)));
                Ok(out)
            })
            .await?;
        let bad = judge_restyle(&res);
        Ok(outcome(
            bad.is_empty(),
            jobj! { "steps" => res, "bad" => strs(bad) },
            "第 50 帧：大字号不经换代时胶囊压盖 >10%、副标题溢出（构成）；大字号挂在强制配色 / html[lang=en-US] 下，开强制配色或推 en-US 帧后两帧内胶囊压盖 ≤10% 或减小、卡组 / 对手副标题不溢出；关掉 / 切回后复原",
        ))
    }

    /// A10-W-19（ovl-pre-1 ③ NEW-r15a-ovl-perf-1-02，47e70d3f）：扣住 `document.fonts.ready`，下发第 53 帧（战棋），推三枚头部
    /// 胶囊（full）。样式表落定一路：挂大字号、改金币文案让它按大字号摘（big）→ 摘掉大字号（stale：仍是旧摘除数）→ 放行
    /// `fonts.ready`（settle_once → restyle）→ chip 数回到同状态当场重画的数，且多于 stale。强制配色一路：大字号挂在
    /// `@media (forced-colors: none)` 下、改金币文案按大字号摘（fcBig）→ CDP 开强制配色（大字号失效 + restyle）→ chip 数
    /// 等于当场重画、多于 fcBig。
    pub(in crate::smoke) async fn w19(&self) -> R<Outcome> {
        let init = vec![
            FONT_GATE_JS.to_owned(),
            OVLPRE1_JS.to_owned(),
            frames_init(&self.repo, &[POOL_FRAME])?,
        ];
        let res = self
            .with_wasm_overlay_opts(J::obj(), init, true, async |tab: &Tab| {
                let mut out = J::obj();
                out.set(
                    "held",
                    tab.eval("window.__hmFontsHeld ? window.__hmFontsHeld() : null")
                        .await?,
                );
                push_frame(tab, POOL_FRAME).await?;
                tab.wait_for("!!document.getElementById('bg-sub')", 5_000)
                    .await
                    .map_err(|e| format!("{e}（第 {POOL_FRAME} 帧没挂出 #bg-sub）"))?;
                let gold = |g: &str| format!("window.__hmBgSub('{g}')");
                out.set("full", bg_step(tab, &gold("金币 7/10")).await?);
                tab.eval(&sheet_js("big", Some(BG_BIG))).await?;
                out.set("big", bg_step(tab, &gold("金币 8/10")).await?);
                out.set("stale", bg_step(tab, &sheet_js("big", None)).await?);
                out.set("settled", bg_step(tab, "window.__hmReleaseFonts()").await?);
                out.set("settledFresh", bg_fresh(tab, "金币 8/10").await?);
                tab.eval(&sheet_js("fc", Some(BG_BIG_UNFORCED))).await?;
                out.set("fcBig", bg_step(tab, &gold("金币 7/10")).await?);
                forced_colors(tab, true).await?;
                raf_settle(tab, 400).await?;
                out.set("fcMatch", tab.eval("window.__hmForced()").await?);
                out.set("fcOn", tab.eval("window.__hmBgSubs()").await?);
                out.set("fcFresh", bg_fresh(tab, "金币 7/10").await?);
                forced_colors(tab, false).await?;
                out.set("crash", strs(crash_logs(tab)));
                Ok(out)
            })
            .await?;
        let bad = judge_bg_sub(&res);
        Ok(outcome(
            bad.is_empty(),
            jobj! { "steps" => res, "bad" => strs(bad) },
            "战棋三枚头部胶囊：按大字号摘过后样式变窄（摘大字号 + 放行 fonts.ready / 开强制配色），chip 数回到同状态当场重画的数、多于换代前、#bg-sub 不溢出",
        ))
    }

    /// A10-W-20（ovl-pre-1 ④ NEW-r15a-ovl-perf-2-03，3acc8523）：第 0 帧，对卡组面板主牌库第 3 行的 tip 锚点派发 `mouseover`，
    /// 等 tip 出现（first：落位 = `place_tip` 公式）。推帧隐藏第 1 行 → 行节点留着（带键 `<For>`）、上移 ≥4px，两帧内 tip
    /// 仍显示且按新矩形落位（moved）；再推帧把这张也打掉 → 行脱离文档，tip 收起（gone）；悬停剩下的第 1 行、出 tip 后推帧
    /// 关卡组 / 对手面板 → tip 收起（folded）。
    pub(in crate::smoke) async fn w20(&self) -> R<Outcome> {
        let init = vec![PROBES_JS.to_owned(), OVLPRE1_JS.to_owned()];
        let res = self
            .with_wasm_overlay_opts(J::obj(), init, false, async |tab: &Tab| {
                let mut out = J::obj();
                let hover = tab.eval("window.__hmHover(2)").await?;
                let anchored = hover.get("anchor").truthy();
                out.set("hover", hover);
                if !anchored {
                    return Ok(out);
                }
                wait_tip(tab, "悬停手牌第 3 行").await?;
                out.set("first", tab.eval("window.__hmTip()").await?);
                for (step, edit) in [
                    ("moved", "window.__hmPlay(0)"),
                    ("gone", "window.__hmPlay(1)"),
                ] {
                    tab.eval(edit).await?;
                    raf_settle(tab, 300).await?;
                    out.set(step, tab.eval("window.__hmTip()").await?);
                }
                out.set("hover2", tab.eval("window.__hmHover(0)").await?);
                wait_tip(tab, "悬停剩下的第 1 行").await?;
                out.set("second", tab.eval("window.__hmTip()").await?);
                tab.eval("window.__hmPanels(false)").await?;
                raf_settle(tab, 300).await?;
                out.set("folded", tab.eval("window.__hmTip()").await?);
                out.set("crash", strs(crash_logs(tab)));
                Ok(out)
            })
            .await?;
        let bad = judge_tip(&res);
        Ok(outcome(
            bad.is_empty(),
            jobj! { "steps" => res, "bad" => strs(bad) },
            "悬停手牌第 3 行出 tip；隐藏第 1 行（行上移）后 tip 仍显示、按新矩形落位（上方居中）；该行被摘后 tip 收起；面板关掉后 tip 收起",
        ))
    }
}

fn s_at<'a>(res: &'a J, path: &[&str]) -> &'a str {
    res.at(path).as_str().unwrap_or_default()
}

fn log_len(res: &J, step: &str) -> usize {
    res.at(&[step, "log"]).items().len()
}

/// 写入记录里最后一条 `[旧值, 新值]`。
fn last_write(res: &J, step: &str) -> (String, String) {
    let log = res.at(&[step, "log"]).items();
    let pick = |i: usize| {
        log.last()
            .and_then(|r| r.items().get(i))
            .and_then(J::as_str)
            .unwrap_or("∅")
            .to_owned()
    };
    (pick(0), pick(1))
}

fn judge_lang(res: &J, zh_deck: &str, en_deck: &str) -> Vec<String> {
    let mut bad = Vec::new();
    let lang = |step: &str| s_at(res, &[step, "lang"]);
    let font = |step: &str| s_at(res, &[step, "font"]);
    let text = |step: &str| s_at(res, &[step, "text"]);
    // 起页：静态 zh-CN + boot.rs 写一次；首帧与现值相同不重写（b4866516 前的 root_attr 在首帧再写一次 zh-CN）
    let same_zh = res
        .at(&["load", "log"])
        .items()
        .iter()
        .filter(|r| r.items().get(1).and_then(J::as_str) == Some("zh-CN"))
        .count();
    if lang("load") != "zh-CN" {
        bad.push(format!("起页 html[lang] = {:?}，应为 zh-CN", lang("load")));
    }
    if same_zh > 1 {
        bad.push(format!(
            "起页 html[lang] 被写成 zh-CN {same_zh} 次（boot 之外首帧同值又写了）：{}",
            res.at(&["load", "log"]).to_compact()
        ));
    }
    if !font("load").contains("YaHei") {
        bad.push(format!(
            "中文时 --hm-font 不是 UI10 中文栈（场景不成立）：{:?}",
            font("load")
        ));
    }
    for (step, want, deck) in [("en", "en-US", en_deck), ("zh", "zh-CN", zh_deck)] {
        if lang(step) != want {
            bad.push(format!(
                "{step}：推 {want} 帧后 html[lang] = {:?}（没跟帧）",
                lang(step)
            ));
        }
        if !text(step).contains(deck) {
            bad.push(format!(
                "{step}：页脚文案没随帧词典换成「{deck}」：{:?}（{}）",
                text(step),
                s_at(res, &[step, "from"])
            ));
        }
    }
    if text("load").is_empty() || !text("load").contains(zh_deck) {
        bad.push(format!(
            "起页页脚没有「{zh_deck}」（场景不成立）：{:?}",
            text("load")
        ));
    }
    if font("en") == font("load") {
        bad.push(format!(
            "en：--hm-font 没换栈（html[lang^='zh'] 仍命中？）：{:?}",
            font("en")
        ));
    }
    if font("zh") != font("load") {
        bad.push(format!(
            "zh：切回中文后 --hm-font {:?} ≠ 起页 {:?}",
            font("zh"),
            font("load")
        ));
    }
    let (n_load, n_en) = (log_len(res, "load"), log_len(res, "en"));
    if n_en != n_load + 1 || last_write(res, "en") != ("zh-CN".to_owned(), "en-US".to_owned()) {
        bad.push(format!(
            "en：应恰多一次 zh-CN → en-US 写入：{}",
            res.at(&["en", "log"]).to_compact()
        ));
    }
    for step in ["enAgain", "empty"] {
        if lang(step) != "en-US" {
            bad.push(format!(
                "{step}：html[lang] = {:?}，应保持 en-US",
                lang(step)
            ));
        }
        if log_len(res, step) != n_en {
            bad.push(format!(
                "{step}：同值 / 空串帧不该写 html[lang]：{}",
                res.at(&[step, "log"]).to_compact()
            ));
        }
    }
    if log_len(res, "zh") != n_en + 1
        || last_write(res, "zh") != ("en-US".to_owned(), "zh-CN".to_owned())
    {
        bad.push(format!(
            "zh：应恰多一次 en-US → zh-CN 写入：{}",
            res.at(&["zh", "log"]).to_compact()
        ));
    }
    super::crash_bad(&mut bad, res);
    bad
}

/// 一步里对手手牌标记胶囊重排过（压盖 ≤10%，或比 stale 小）、两处副标题不溢出。
fn relaid(bad: &mut Vec<String>, res: &J, step: &str, stale_ohm: f64) {
    let ohm = res.at(&[step, "ohm", "overlap"]).num();
    if ohm > 0.1 && ohm >= stale_ohm {
        bad.push(format!(
            "{step}：对手手牌标记胶囊没重排，压盖 {ohm}（stale {stale_ohm}）：{}",
            res.at(&[step, "ohm"]).to_compact()
        ));
    }
    for side in ["opp", "deck"] {
        let v = |k: &str| res.at(&[step, side, k]).num();
        if res.at(&[step, side]).is_nullish() || v("sw") > v("cw") + 1.0 {
            bad.push(format!(
                "{step}：#{side}-sub 没重删，溢出：{}",
                res.at(&[step, side]).to_compact()
            ));
        }
    }
}

/// 一步回到起始：胶囊压盖不比起始大、两处副标题 chip 数同起始。
fn restored(bad: &mut Vec<String>, res: &J, step: &str) {
    let (got, base) = (
        res.at(&[step, "ohm", "overlap"]).num(),
        res.at(&["base", "ohm", "overlap"]).num(),
    );
    if got > base + 0.05 {
        bad.push(format!(
            "{step}：胶囊压盖 {got} 比起始 {base} 大（没按原样式重排）"
        ));
    }
    for side in ["opp", "deck"] {
        super::same_n(bad, res, side, step, "base");
    }
}

fn judge_restyle(res: &J) -> Vec<String> {
    let mut bad = Vec::new();
    let n_ohm = res.at(&["base", "ohm", "n"]).num();
    let stale_ohm = res.at(&["stale", "ohm", "overlap"]).num();
    if n_ohm < 9.0 {
        bad.push(format!(
            "对手手牌标记只有 {n_ohm} 枚胶囊（应为夹具第 {OHM_FRAME} 帧的 9 枚）"
        ));
    } else if stale_ohm <= 0.1 {
        bad.push(format!(
            "大字号不经换代时胶囊压盖只有 {stale_ohm}（≤10%，场景没构成「旧量宽」）：{}",
            res.at(&["stale", "ohm"]).to_compact()
        ));
    }
    for side in ["opp", "deck"] {
        let v = |k: &str| res.at(&["stale", side, k]).num();
        if v("sw") <= v("cw") + 1.0 {
            bad.push(format!(
                "{side}：大字号不经换代时副标题没溢出（场景没构成）：{}",
                res.at(&["stale", side]).to_compact()
            ));
        }
    }
    if !res.get("fcMatch").truthy() {
        bad.push("CDP 开强制配色后 matchMedia('(forced-colors: active)') 仍不成立（仿真没生效，场景不成立）".to_owned());
    }
    relaid(&mut bad, res, "fcOn", stale_ohm);
    restored(&mut bad, res, "fcOff");
    if s_at(res, &["langHtml"]) != "en-US" {
        bad.push(format!(
            "推 en-US 帧后 html[lang] = {:?}（W-17 的问题，本条换语言一路不成立）",
            s_at(res, &["langHtml"])
        ));
    }
    relaid(&mut bad, res, "langOn", stale_ohm);
    restored(&mut bad, res, "langOff");
    super::crash_bad(&mut bad, res);
    bad
}

fn judge_bg_sub(res: &J) -> Vec<String> {
    let mut bad = Vec::new();
    let n = |step: &str| res.at(&[step, "n"]).num();
    let overflow = |step: &str| res.at(&[step, "sw"]).num() > res.at(&[step, "cw"]).num() + 1.0;
    if !res.at(&["held", "proxied"]).truthy() {
        bad.push(format!("字体闸门没装上：{}", res.get("held").to_compact()));
    }
    if res.get("full").is_nullish() || n("full") < 2.0 {
        bad.push(format!(
            "战棋头部胶囊不足 2 枚（场景不成立）：{}",
            res.get("full").to_compact()
        ));
        return bad;
    }
    // 构成：大字号下确实摘过，且摘掉大字号后旧账还在（fit_round 只摘不补）
    if n("big") >= n("full") {
        bad.push(format!(
            "挂大字号后没摘 chip（场景没构成）：{} → {}",
            n("full"),
            n("big")
        ));
    }
    if n("stale") >= n("settledFresh") {
        bad.push(format!(
            "摘掉大字号后 chip 数 {} 不少于同状态当场重画的 {}（场景没构成旧摘除数）",
            n("stale"),
            n("settledFresh")
        ));
    }
    if n("settled") != n("settledFresh") || overflow("settled") {
        bad.push(format!(
            "放行 fonts.ready（样式表落定换代）后 chip 数 {} ≠ 当场重画的 {}（旧摘除数没清）：{}",
            n("settled"),
            n("settledFresh"),
            res.get("settled").to_compact()
        ));
    }
    if !res.get("fcMatch").truthy() {
        bad.push("CDP 开强制配色后 matchMedia('(forced-colors: active)') 仍不成立（仿真没生效，场景不成立）".to_owned());
    }
    if n("fcBig") >= n("fcFresh") {
        bad.push(format!(
            "强制配色一路：大字号下 chip 数 {} 不少于开强制配色后当场重画的 {}（场景没构成）",
            n("fcBig"),
            n("fcFresh")
        ));
    }
    if n("fcOn") != n("fcFresh") || overflow("fcOn") {
        bad.push(format!(
            "开强制配色（换代）后 chip 数 {} ≠ 当场重画的 {}（旧摘除数没清）：{}",
            n("fcOn"),
            n("fcFresh"),
            res.get("fcOn").to_compact()
        ));
    }
    super::crash_bad(&mut bad, res);
    bad
}

/// tip 落位等于按锚点此刻矩形算的应在位置（±2px）。
fn placed_on_anchor(r: &J) -> bool {
    let d = |a: &str, b: &str| (r.get(a).num() - r.get(b).num()).abs() <= 2.0;
    d("left", "wantLeft") && d("top", "wantTop")
}

fn judge_tip(res: &J) -> Vec<String> {
    let mut bad = Vec::new();
    let hover = res.get("hover");
    if !hover.get("anchor").truthy() || hover.get("rows").num() < 3.0 {
        bad.push(format!(
            "卡组面板主牌库不足 3 行或第 3 行没有 tip 锚点（场景不成立）：{}",
            hover.to_compact()
        ));
        return bad;
    }
    let step = |s: &str| res.get(s);
    if !step("first").get("shown").truthy() || !placed_on_anchor(step("first")) {
        bad.push(format!(
            "首次落位与 place_tip 公式不符（探针与 tip.rs 不一致，场景不成立）：{}",
            step("first").to_compact()
        ));
    }
    let moved = step("moved");
    if !moved.get("connected").truthy() {
        bad.push(format!(
            "隐藏第 1 行后悬停行节点被换掉（不是带键 <For> 挪位，场景没走到跟随路径）：{}",
            moved.to_compact()
        ));
    } else if (moved.get("aTop").num() - step("first").get("aTop").num()).abs() < 4.0 {
        bad.push(format!(
            "隐藏第 1 行后悬停行没挪位（场景不成立）：{} → {}",
            step("first").get("aTop").num(),
            moved.get("aTop").num()
        ));
    } else if !moved.get("shown").truthy() {
        bad.push(format!(
            "行挪位后 tip 被收起（应跟随）：{}",
            moved.to_compact()
        ));
    } else if !placed_on_anchor(moved) {
        bad.push(format!(
            "行挪位后 tip 没跟到新矩形（仍在旧位置）：{}",
            moved.to_compact()
        ));
    }
    let gone = step("gone");
    if gone.get("connected").truthy() {
        bad.push(format!(
            "隐藏这行后行仍在文档里（场景不成立）：{}",
            gone.to_compact()
        ));
    } else if gone.get("shown").truthy() {
        bad.push(format!("锚点行被摘后 tip 仍挂着：{}", gone.to_compact()));
    }
    if !step("second").get("shown").truthy() {
        bad.push(format!(
            "悬停剩下的第 1 行没出 tip：{}",
            step("second").to_compact()
        ));
    } else if step("folded").get("shown").truthy() {
        bad.push(format!(
            "面板关掉（锚点矩形全 0 / 脱离）后 tip 仍挂着：{}",
            step("folded").to_compact()
        ));
    }
    super::crash_bad(&mut bad, res);
    bad
}
