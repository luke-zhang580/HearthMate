//! 布局类源码锁迁来的主窗冒烟（`xtask/src/locks/{layout_locks,tokens,shell_fixes}.rs` 里锁 CSS 写法、间接守布局的
//! 那几条）：在真 Chromium 里量层叠之后的几何与计算样式，断言用户看得见的结果，不再锁样式表原文。
//!
//! - LAYOUT-STYLESHEETS：两个宿主页的样式表加载顺序（令牌 → 组件层 → 宿主自有）、不串宿主，`data-host` 只在悬浮层页；
//! - LAYOUT-SETTINGS：设置页两列断点、普通模式不留空列、导航粘顶只在两列时、窄宽下行说明另起一行、行高随内容、
//!   输入框与同行按钮按中线对齐、「清除全部战绩」行内结果长串折行；
//! - LAYOUT-PAGES：卡组 / 竞技场两列断点与粘顶、卡组库展开行随内容长高、卡组元信息 chip 间距、
//!   主窗卡组行插图铺满、战绩筛选条下拉宽度与搜索框尺寸、战绩行焦点环、条形统计列线对齐。
//!
//! 主窗容器查询的阈值按 `#content` 的宽：出厂 1000×700 时约 800（≥780 两列、≤1099 窄宽档），最小 820×600 时约 620
//! （≤779 单列）。各条在 detail 里记下实测容器宽，阈值漂了一眼看得出。

use super::checks::Outcome;
use super::{OpenOpts, Smoke};
use crate::browser::{Tab, R};
use crate::jobj;
use crate::json::{self, JsExt};
use serde_json::Value;

/// 切页签（侧栏导航按钮）后稳定。
async fn goto(tab: &Tab, name: &str) -> R<()> {
    tab.click(&format!(".nav-btn[data-tab=\"{name}\"]"), true)
        .await?;
    tab.eval(&format!("(() => {{ {BOX_JS} return true; }})()"))
        .await?;
    tab.settle(400).await
}

/// 设置页：展开全部折叠组（量行要它们在屏上），回到顶部。
const SETTINGS_OPEN_JS: &str = "(() => { document.querySelectorAll('#tab-settings details').forEach((d) => { d.open = true; }); \
     document.getElementById('content').scrollTop = 0; return true; })()";

/// 设置页的栅格：容器宽、导航与设置卡的矩形、导航的计算 position、页签内容盒左右缘、前三枚可见导航按钮、`#content` 横向溢出。
const SETTINGS_GRID_JS: &str = "(() => {
    const box = window.__lyBox, shown = window.__lyShown;
    const content = document.getElementById('content');
    const tab = document.getElementById('tab-settings');
    const nav = tab && tab.querySelector('.settings-nav');
    const card = tab && tab.querySelector('.settings');
    if (!content || !tab || !card) return { missing: { tab: !!tab, card: !!card } };
    const cs = getComputedStyle(tab);
    const tb = tab.getBoundingClientRect();
    return {
      container: content.clientWidth,
      navShown: shown(nav), nav: box(nav), card: box(card),
      navPos: nav ? getComputedStyle(nav).position : null, navTop: nav ? window.__lyStickTop(nav) : null,
      tabInner: { l: tb.left + (parseFloat(cs.paddingLeft) || 0), r: tb.right - (parseFloat(cs.paddingRight) || 0) },
      btns: nav ? [...nav.querySelectorAll('.nav-btn')].filter(shown).slice(0, 3).map(box) : [],
      overflow: content.scrollWidth - content.clientWidth,
    };
  })()";

/// 导航随页滚动的实测：`#content` 滚 600 前后导航顶边（粘顶时几乎不动，不粘时跟着上移整段）。
const SETTINGS_STICK_JS: &str = "(async () => {
    const raf = () => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
    const content = document.getElementById('content');
    const nav = document.querySelector('#tab-settings .settings-nav');
    if (!nav) return { missing: true };
    content.scrollTop = 0; await raf();
    const before = nav.getBoundingClientRect().top;
    content.scrollTop = 600; await raf();
    const after = nav.getBoundingClientRect().top;
    const scrolled = content.scrollTop;
    content.scrollTop = 0; await raf();
    return { before, after, scrolled };
  })()";

/// 设置行：窄宽下说明是否另起一行占满整行、每行高是否随内容（不被裁）、带按钮的输入行两者的竖直中线差（控件区按中线
/// 对齐，输入框多带一截下外边距时两者就错开）。
const SETTINGS_ROWS_JS: &str = "(() => {
    const rows = [...document.querySelectorAll('#tab-settings .setting-row')].filter((r) => r.getClientRects().length > 0);
    const wrap = rows.filter((r) => !r.classList.contains('col')).map((r) => {
      const lbl = r.querySelector(':scope > .lbl'), hnt = r.querySelector(':scope > .hnt');
      if (!lbl || !hnt || !(hnt.textContent || '').trim() || !hnt.getClientRects().length) return null;
      const L = lbl.getBoundingClientRect(), H = hnt.getBoundingClientRect(), R = r.getBoundingClientRect();
      return { row: r.id || r.getAttribute('for') || '', ownLine: H.top >= L.bottom - 1, wide: H.width >= R.width * 0.9 };
    }).filter(Boolean);
    const heights = rows.map((r) => ({ row: r.id || r.getAttribute('for') || '',
      h: Math.round(r.getBoundingClientRect().height * 10) / 10, clip: r.scrollHeight - r.clientHeight }));
    const floor = rows.length ? parseFloat(getComputedStyle(rows[0]).getPropertyValue('--setting-row-h')) : NaN;
    const pairs = rows.map((r) => {
      const ctl = r.querySelector(':scope > .ctl');
      const input = ctl && [...ctl.querySelectorAll('input')].find((i) => !['checkbox', 'radio', 'range', 'color'].includes(i.type) && i.getClientRects().length);
      const btn = ctl && [...ctl.querySelectorAll('button')].find((b) => b.getClientRects().length);
      if (!input || !btn) return null;
      const mid = (el) => { const q = el.getBoundingClientRect(); return q.top + q.height / 2; };
      return { row: r.id || r.getAttribute('for') || '', dy: Math.round((mid(input) - mid(btn)) * 10) / 10 };
    }).filter(Boolean);
    return { rows: rows.length, wrap, heights, pairs, floor: Number.isFinite(floor) ? floor : null };
  })()";

/// 「清除全部战绩」行内结果写一条无空格长路径后量：右缘不越出设置卡、折成多行（量完写回原文）。
const CLEAR_MSG_JS: &str = "(() => {
    const msg = document.getElementById('clear-matches-msg');
    const card = msg && msg.closest('.card');
    if (!msg || !card) return { missing: true };
    const keep = msg.textContent;
    msg.textContent = 'C:\\\\Users\\\\Alice\\\\AppData\\\\Roaming\\\\HearthMate\\\\backups\\\\matches.json.before-clear-all-2026-09-24T12-00-00-000Z.corrupt-1789819200000.bak';
    msg.scrollIntoView({ block: 'center' });
    const r = msg.getBoundingClientRect(), c = card.getBoundingClientRect();
    const out = { right: r.right, cardRight: c.right, h: r.height, lh: parseFloat(getComputedStyle(msg).lineHeight) || 16 };
    msg.textContent = keep;
    return out;
  })()";

fn outcome(bad: Vec<String>, detail: Value, expect: &str) -> Outcome {
    let mut detail = detail;
    detail.set(
        "bad",
        Value::Array(bad.iter().cloned().map(json::js).collect()),
    );
    Outcome {
        pass: bad.is_empty(),
        detail,
        expect: json::js(expect),
    }
}

/// 页内几何助手：`__lyBox(el)` 取矩形（四边 + 宽高，保留一位小数），`__lyShown(el)` 有盒且不带 `hidden`，
/// `__lyStickTop(el)` 取粘顶偏移（计算后的 `top`）与它应有的值（同一元素上 `--hm-page-head-h` + `--hm-tab-gap` 的计算值）。
const BOX_JS: &str = "
  window.__lyBox = (el) => { if (!el) return null; const r = el.getBoundingClientRect();
    const f = (v) => Math.round(v * 10) / 10; return { l: f(r.left), t: f(r.top), r: f(r.right), b: f(r.bottom), w: f(r.width), h: f(r.height) }; };
  window.__lyShown = (el) => !!el && !el.classList.contains('hidden') && el.getClientRects().length > 0;
  window.__lyStickTop = (el) => { const c = getComputedStyle(el);
    const want = parseFloat(c.getPropertyValue('--hm-page-head-h')) + parseFloat(c.getPropertyValue('--hm-tab-gap'));
    return { top: c.top, got: parseFloat(c.top), want: Number.isFinite(want) ? want : null }; };
";

/// 主窗页（或悬浮层页）当前挂着的样式表文件名（按文档序）与 `html[data-host]`。
const SHEETS_PROBE: &str = "(() => ({
    sheets: [...document.styleSheets].map((s) => (s.href || '').split('?')[0].split('/').pop()).filter(Boolean),
    host: document.documentElement.getAttribute('data-host'),
  }))()";

impl Smoke {
    /// 两个宿主页的样式表加载顺序与不串宿主（见模块头）。
    pub(super) async fn layout_stylesheets(&self) -> R<Outcome> {
        let main = self
            .with_page(
                "modal",
                OpenOpts::main(1280, 800, "zh-CN"),
                async |tab: &Tab| tab.eval(SHEETS_PROBE).await,
            )
            .await?;
        let overlay_opts = OpenOpts {
            page_overlay: true,
            ..OpenOpts::main(1280, 800, "zh-CN")
        };
        let overlay = self
            .with_page("ovl-constructed", overlay_opts, async |tab: &Tab| {
                tab.wait_for(
                    "document.documentElement.hasAttribute('data-overlay-ready') && document.styleSheets.length >= 3",
                    10_000,
                )
                .await?;
                tab.eval(SHEETS_PROBE).await
            })
            .await?;
        let mut bad = Vec::new();
        let names = |r: &Value| -> Vec<String> {
            r.prop("sheets")
                .items()
                .iter()
                .map(Value::js_string)
                .collect()
        };
        let main_sheets = names(&main);
        if main_sheets != ["tokens.css", "components-main.css", "main.css"] {
            bad.push(format!(
                "主窗样式表应依次为 tokens / components-main / main，实为 {main_sheets:?}"
            ));
        }
        if !main.prop("host").is_null() {
            bad.push(format!(
                "主窗页不该有 html[data-host]（实为 {}）",
                main.prop("host").to_compact()
            ));
        }
        let overlay_sheets = names(&overlay);
        if overlay_sheets != ["tokens.css", "components-overlay.css", "overlay.css"] {
            bad.push(format!(
                "悬浮层样式表应依次为 tokens / components-overlay / overlay，实为 {overlay_sheets:?}"
            ));
        }
        if overlay_sheets.iter().any(|s| s == "components-main.css")
            || main_sheets.iter().any(|s| s == "components-overlay.css")
        {
            bad.push(format!(
                "组件层样式串了宿主：主窗 {main_sheets:?} / 悬浮层 {overlay_sheets:?}"
            ));
        }
        if overlay.prop("host").as_str() != Some("overlay") {
            bad.push(format!(
                "悬浮层页 html[data-host] 应为 overlay（实为 {}）",
                overlay.prop("host").to_compact()
            ));
        }
        Ok(outcome(
            bad,
            jobj! { "main" => main, "overlay" => overlay },
            "主窗 document.styleSheets 恰为 tokens / components-main / main；悬浮层恰为 tokens / components-overlay / overlay（与字面表比，不读 hm-ui 插表用的那张）；\
             两边都不挂对方的组件层；html[data-host]=overlay 只在悬浮层页",
        ))
    }

    /// 设置页两列断点、导航粘顶、行高与窄宽下的行说明（见模块头）。
    pub(super) async fn layout_settings(&self) -> R<Outcome> {
        let mut bad = Vec::new();
        let wide = self
            .with_page(
                "settings-expert",
                OpenOpts::main(1000, 700, "zh-CN"),
                async |tab: &Tab| {
                    goto(tab, "settings").await?;
                    tab.eval(SETTINGS_OPEN_JS).await?;
                    tab.settle(300).await?;
                    Ok(jobj! {
                        "grid" => tab.eval(SETTINGS_GRID_JS).await?,
                        "stick" => tab.eval(SETTINGS_STICK_JS).await?,
                        "rows" => tab.eval(SETTINGS_ROWS_JS).await?,
                        "clearMsg" => tab.eval(CLEAR_MSG_JS).await?,
                    })
                },
            )
            .await?;
        judge_settings_wide(&mut bad, &wide);
        let narrow = self
            .with_page(
                "settings-expert",
                OpenOpts::main(820, 600, "zh-CN"),
                async |tab: &Tab| {
                    goto(tab, "settings").await?;
                    tab.eval(SETTINGS_OPEN_JS).await?;
                    tab.settle(300).await?;
                    Ok(jobj! {
                        "grid" => tab.eval(SETTINGS_GRID_JS).await?,
                        "stick" => tab.eval(SETTINGS_STICK_JS).await?,
                    })
                },
            )
            .await?;
        judge_settings_narrow(&mut bad, &narrow);
        let normal = self
            .with_page(
                "settings-normal",
                OpenOpts::main(1000, 700, "zh-CN"),
                async |tab: &Tab| {
                    goto(tab, "settings").await?;
                    tab.eval(SETTINGS_GRID_JS).await
                },
            )
            .await?;
        judge_settings_normal(&mut bad, &normal);
        Ok(outcome(
            bad,
            jobj! { "expert1000" => wide, "expert820" => narrow, "normal1000" => normal },
            "专家 1000×700（容器 ≥780）：导航宽 160–176px 与设置卡并排、导航粘顶（计算 top = 页头高 + 页签间距；页面滚动 ≥300px 后导航顶边的移动比滚动量少 100px 以上）、无横向溢出；\
             窄宽档设置行说明另起一行占满整行；每行高 ≥ --setting-row-h（44px）且不裁内容、至少一行由内容撑高；带按钮的输入行两者竖直中线差 ≤1px；\
             行内结果写长路径折行且不越出卡片。\
             专家 820×600（容器 ≤779）：单列（卡片在导航之下）、导航横排且按钮不撑满、不粘顶、无横向溢出。普通 1000×700：导航隐藏、设置卡占满整行",
        ))
    }
}

impl Smoke {
    /// 卡组库「我的卡组」两栏（`#tab-decklib > .lib-view > .col-8` 与侧栏 `aside.is-sticky`）的几何与侧栏 position。
    async fn decklib_columns(&self, w: i64, h: i64) -> R<Value> {
        self.with_page(
            "decklib-long",
            OpenOpts::main(w, h, "zh-CN"),
            async |tab: &Tab| {
                goto(tab, "decklib").await?;
                tab.wait_for(
                    "document.querySelectorAll('.decklib-item').length >= 1",
                    10_000,
                )
                .await?;
                tab.eval(&columns_js(
                    "tab-decklib",
                    ":scope > .lib-view > .col-8",
                    ":scope > .lib-view > aside.is-sticky",
                ))
                .await
            },
        )
        .await
    }
}

/// 两列页（卡组 `.col-7` / `.col-5`、竞技场 `#arena-main` / `#arena-side`）主栏与粘顶侧栏的几何与侧栏的计算 position。
fn columns_js(tab_id: &str, main_sel: &str, side_sel: &str) -> String {
    format!(
        "(() => {{
    const box = window.__lyBox;
    const tab = document.getElementById('{tab_id}');
    const main = tab && tab.querySelector('{main_sel}');
    const side = tab && tab.querySelector('{side_sel}');
    return {{ container: document.getElementById('content').clientWidth, main: box(main), side: box(side),
      sidePos: side ? getComputedStyle(side).position : null, sideTop: side ? window.__lyStickTop(side) : null }};
  }})()"
    )
}

/// 首页引导卡底部的两句模式说明（`.seg-help`）：卡片内容区右缘、说明块与两段的矩形、每段每一行文字的右端。
const SEG_HELP_JS: &str = "(() => {
    const box = window.__lyBox;
    const card = document.getElementById('onboard-card');
    const help = card && card.querySelector(':scope > .seg-help');
    const ps = help ? [...help.querySelectorAll(':scope > p')] : [];
    const f = (v) => Math.round(v * 10) / 10;
    const lineRights = ps.map((p) => { const r = document.createRange(); r.selectNodeContents(p);
      return [...r.getClientRects()].map((x) => f(x.right)); });
    let innerR = null;
    if (card) { const c = getComputedStyle(card);
      innerR = f(card.getBoundingClientRect().right - parseFloat(c.paddingRight) - parseFloat(c.borderRightWidth)); }
    return { shown: window.__lyShown(help), innerR, help: box(help), ps: ps.map(box), lineRights };
  })()";

/// 卡组页：元信息区 chip 的间距与垂直居中、主窗卡组行插图的 background-size 与淡出宽（`.shade` 里挂一个
/// `width: var(--art-w)` 的探针量出来）。
const DECK_ROWS_JS: &str = "(() => {
    const box = window.__lyBox;
    const tab = document.getElementById('tab-deck');
    const rest = tab && tab.querySelector('.deck-meta-rest');
    const chips = rest ? [...rest.children].filter((c) => c.getClientRects().length > 0).map(box) : [];
    const row = tab && [...tab.querySelectorAll('.deck-row')].find((r) => r.getClientRects().length > 0);
    const shade = row && row.querySelector(':scope > .shade');
    let artW = null;
    if (shade) {
      const p = document.createElement('i');
      p.style.position = 'absolute';
      p.style.width = 'var(--art-w)';
      shade.appendChild(p);
      artW = Math.round(p.getBoundingClientRect().width * 10) / 10;
      p.remove();
    }
    return { chips, row: row ? { size: getComputedStyle(row).backgroundSize, w: box(row).w, artW } : null };
  })()";

/// 卡组库：首行「⋯」菜单里点「编辑」，等行内编辑表单挂出后量行盒、正文、职业方块。
const DECKLIB_EXPAND_JS: &str = "(async () => {
    const box = window.__lyBox;
    const item = document.querySelector('#tab-decklib .decklib-item');
    if (!item) return { missing: true };
    const before = box(item);
    const minH = getComputedStyle(item).minHeight;
    const portrait = item.querySelector('.decklib-klass-bar img');
    const src = portrait?.getAttribute('src');
    portrait?.dispatchEvent(new Event('error'));
    const fallback = portrait?.hidden && !!item.querySelector('.decklib-klass-bar .ic');
    const more = item.querySelector('details.decklib-more');
    if (more) more.open = true;
    const edit = item.querySelectorAll('.decklib-more .menu .item')[2];
    if (!edit) return { missing: true, before };
    edit.click();
    for (let i = 0; i < 80 && !item.querySelector('.decklib-edit-form'); i += 1) await new Promise((r) => setTimeout(r, 25));
    await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
    const form = item.querySelector('.decklib-edit-form');
    return { before, minH, src, fallback, form: box(form), item: box(item), clip: item.scrollHeight - item.clientHeight,
      expanded: item.classList.contains('is-expanded'),
      body: box(item.querySelector('.decklib-body')), bar: box(item.querySelector('.decklib-klass-bar')) };
  })()";

/// 卡组库：首行「⋯」菜单里点「复制卡组码」弹出一条 toast，把正文换成一条无空格长路径后量：正文折行、不越出 toast、
/// toast 本身无横向溢出（量完写回原文）。
const TOAST_JS: &str = "(async () => {
    const item = document.querySelector('#tab-decklib .decklib-item');
    const copy = item && item.querySelectorAll('.decklib-more .menu .item')[0];
    if (!copy) return { missing: 'copy' };
    copy.click();
    let toast = null;
    for (let i = 0; i < 80 && !toast; i += 1) {
      toast = document.querySelector('#toast-host .toast');
      if (!toast) await new Promise((r) => setTimeout(r, 25));
    }
    const txt = toast && toast.querySelector('.txt');
    if (!txt) return { missing: 'toast' };
    const keep = txt.textContent;
    txt.textContent = 'D:\\\\HearthMate\\\\backups\\\\matches.json.before-restore-2026-09-24T12-00-00-000Z.corrupt-1789819200000.bak';
    const t = toast.getBoundingClientRect(), x = txt.getBoundingClientRect();
    const out = { kind: toast.className, toastR: t.right, txtR: x.right, txtH: x.height,
      lh: parseFloat(getComputedStyle(txt).lineHeight) || 18, overflow: toast.scrollWidth - toast.clientWidth };
    txt.textContent = keep;
    const close = toast.querySelector('button.close');
    close?.click();
    for (let i = 0; i < 20 && toast.isConnected; i += 1) await new Promise((r) => setTimeout(r, 25));
    return { ...out, dismissed: !!close && !toast.isConnected };
  })()";

/// 卡组库切到「组卡器」：搜索框与同一视图里的普通文本框（导入卡组码 `#builder-load-code`）同一套皮肤底色，聚焦时换上
/// 同一套焦点样式；每次 `focus()` 后核 `document.activeElement`，没聚焦上就记下来（不能拿未聚焦样式当对照）；根元素原生控件走深色。
const BUILDER_SEARCH_JS: &str = "(async () => {
    const nav = document.querySelector('#decklib-nav [data-view=\"builder\"]');
    if (!nav) return { missing: 'nav' };
    nav.click();
    await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
    const mine = nav.parentElement.querySelector('[data-view=mine]');
    const selected = nav.getAttribute('aria-selected') === 'true' && mine.getAttribute('aria-selected') === 'false'
      && getComputedStyle(nav).backgroundColor !== getComputedStyle(mine).backgroundColor;
    const s = document.getElementById('builder-search');
    const text = document.getElementById('builder-load-code');
    if (!s || !text) return { missing: s ? 'builder-load-code' : 'builder-search' };
    const look = (el) => { const c = getComputedStyle(el);
      return { bg: c.backgroundColor, border: c.borderTopColor, shadow: c.boxShadow, outline: `${c.outlineStyle} ${c.outlineColor}` }; };
    const before = look(s), plain = look(text);
    s.focus();
    const searchActive = document.activeElement === s;
    const focused = look(s);
    s.blur();
    text.focus();
    const textActive = document.activeElement === text;
    const plainFocused = look(text);
    text.blur();
    return { before, plain, focused, plainFocused, searchActive, textActive, selected,
      textType: text.type, scheme: getComputedStyle(document.documentElement).colorScheme };
  })()";

/// 两套同名的环境卡组必须按各自卡组码展开。查看与切换都不保存，只有在牌表里点导入才写入。
const META_DECK_PREVIEW_JS: &str = r#"(async () => {
    const find = (value) => document.querySelectorAll(`[data-meta-decks="${value}"]`);
    const visible = (el) => !!el?.getClientRects().length;
    const wait = async (check) => {
      for (let i = 0; i < 100 && !check(); i++) await new Promise(r => setTimeout(r, 25));
      return !!check();
    };
    const commands = (name) => window.__HM_CALLS__.filter(c => c.cmd === name);
    const queue = window.__HM_SCRIPT__;
    const deck = (deckCode, games) => ({ deckCode, games, klass: 'MAGE', archetypeId: 1, archetypeName: 'same-name', winrate: 55 });
    queue.get_meta_decks = [{ reply: { ok: true, error: null, data: {
      decks: [deck('first-code', 100), deck('second-code', 90)],
      format: 'standard', rank: 'legend', time: 'patch', fetchedAt: Date.now(), stale: false, source: 'firestone'
    } } }];
    const card = (dbfId, cardId, name, count, cost) => ({ dbfId, cardId, name, count, cost });
    const fireball = card(315, 'CS2_029', '火球术', 2, 4);
    const frostbolt = card(555, 'CS2_024', '寒冰箭', 1, 2);
    const decoded = (cards, sideboards = [], sideboardCards = []) => ({
      ok: true, error: null, cards, sideboards, sideboardCards, format: 2, heroes: [637]
    });
    queue.decode_deck = [
      { reply: decoded([fireball], [{ card: 555, owner: 315, count: 1 }], [frostbolt]) },
      { reply: decoded([frostbolt]) },
    ];
    document.querySelector('#decklib-nav [data-view=meta]').click();
    if (!await wait(() => visible(find('load')[0]))) return { missing: 'load' };
    find('load')[0].click();
    if (!await wait(() => find('preview').length === 2)) return { missing: 'rows' };
    const lazy = commands('decode_deck').length === 0 && !Array.from(find('import')).some(visible);
    const panel = (i) => document.getElementById(find('preview')[i].getAttribute('aria-controls'));
    find('preview')[0].click();
    if (!await wait(() => visible(find('import')[0]))) return { missing: 'first preview' };
    const first = panel(0).textContent;
    find('preview')[1].click();
    if (!await wait(() => visible(find('import')[1]))) return { missing: 'second preview' };
    const second = panel(1).textContent;
    const readOnly = commands('deck_lib_save').length === 0;
    find('import')[1].click();
    await wait(() => commands('deck_lib_save').length === 1);
    return { lazy, first, second, readOnly, closed: !visible(panel(0)),
      codes: commands('decode_deck').map(c => c.args.text),
      imported: commands('deck_lib_save')[0]?.args.payload.code };
  })()"#;

/// 战绩页筛选条：先点「更多筛选」展开第二排（两枚文字筛选框都在那里，默认收起），再量下拉的屏上宽、一枚下拉换上超长选项后
/// 的宽，以及每枚文字筛选框（`.fb-field > input[type=search]`）的宽、高、下外边距与宽度上下限——高同时量一枚行内
/// `height: auto` 的克隆，两者相等才说明筛选区把基础输入框组的定高还原成了内容高。
const FILTERS_JS: &str = "(async () => {
    const raf = () => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
    const vis = (el) => el.getClientRects().length > 0;
    const more = document.getElementById('btn-filter-more');
    const panel = document.querySelector('#tab-matches .filter-bar-more');
    if (!more || !panel) return { missing: { more: !!more, panel: !!panel } };
    if (!vis(panel)) { more.click(); await raf(); }
    const r1 = (v) => Math.round(v * 10) / 10;
    const selects = [...document.querySelectorAll('#tab-matches .fb-field > select')].filter(vis)
      .map((s) => r1(s.getBoundingClientRect().width));
    const search = [...document.querySelectorAll('#tab-matches .fb-field > input[type=search]')].filter(vis).map((i) => {
      const c = getComputedStyle(i);
      const probe = i.cloneNode(false);
      probe.removeAttribute('id');
      probe.style.height = 'auto';
      i.after(probe);
      const autoH = probe.getBoundingClientRect().height;
      probe.remove();
      return { id: i.id, w: r1(i.getBoundingClientRect().width), h: r1(i.getBoundingClientRect().height), autoH: r1(autoH),
        mb: c.marginBottom, minW: c.minWidth, maxW: c.maxWidth };
    });
    const sel = document.getElementById('match-filter-mode');
    let longW = null;
    if (sel) {
      const keep = sel.value;
      const opt = document.createElement('option');
      opt.value = '__ly_long';
      opt.textContent = 'Underground Arena · Twist · Wild Heroic Brawl (all seasons)';
      sel.appendChild(opt);
      sel.value = opt.value;
      longW = r1(sel.getBoundingClientRect().width);
      opt.remove();
      sel.value = keep;
    }
    return { opened: vis(panel), selects, search, longW };
  })()";

/// 战绩行键盘焦点：首行拿到可见焦点后，各格的 inset 描边与行自身的 outline；另取 `--hm-accent` 的计算色（挂一个
/// `color: var(--hm-accent)` 的探针），描边要用它。
const FOCUS_RING_JS: &str = "(() => {
    const row = document.querySelector('#matches-body tr.match-row');
    if (!row) return { missing: true };
    row.focus({ focusVisible: true });
    const tds = [...row.querySelectorAll(':scope > td')];
    const shadow = (td) => getComputedStyle(td).boxShadow;
    const p = document.createElement('i');
    p.style.color = 'var(--hm-accent)';
    tds[0].appendChild(p);
    const accent = getComputedStyle(p).color;
    p.remove();
    return { focusVisible: row.matches(':focus-visible'), outline: getComputedStyle(row).outlineStyle, accent,
      first: shadow(tds[0]), mid: shadow(tds[Math.floor(tds.length / 2)]), last: shadow(tds[tds.length - 1]), tds: tds.length };
  })()";

/// 条形统计（「按职业」）：在最前面插一枚非条形子项（`p.hint`），第一行写上四位数战绩，先按页面实际宽量一次，再把
/// 栅格容器的宽压到 211px 再量一次——211px 是统计视图四列刚成立时（窗口约 1296 宽）单卡内容区的实测宽，是条形容器
/// 真实会遇到的最窄值。两档都量各行三列的列线、轨道宽、数值文字与轨道的间距、横向溢出，以及那枚非条形子项是否独占
/// 一整行（宽 = 容器内宽、在第一行条形之上）。量完都还原。
const BAR_GRID_JS: &str = "(() => {
    const host = document.getElementById('stats-by-class');
    const rows = host ? [...host.querySelectorAll('.bar-row')] : [];
    if (rows.length < 3) return { missing: true, rows: rows.length };
    const text = rows[0].querySelector('.bar-text');
    const keep = text.firstChild ? text.firstChild.textContent : '';
    const put = (s) => { if (text.firstChild) text.firstChild.textContent = s; else text.textContent = s; };
    put('9999-9999 (100%)');
    const note = document.createElement('p');
    note.className = 'hint';
    note.textContent = '—';
    host.insertBefore(note, host.firstChild);
    const card = host.closest('.card') || host;
    const r1 = (v) => Math.round(v * 10) / 10;
    const measure = () => ({
      rows: rows.map((r) => {
        const t = r.querySelector('.bar-track').getBoundingClientRect();
        const v = r.querySelector('.bar-text');
        const range = document.createRange(); range.selectNodeContents(v);
        const tr = range.getBoundingClientRect();
        return { trackL: r1(t.left), trackW: r1(t.width), gap: r1(tr.left - t.right), valueR: r1(v.getBoundingClientRect().right) };
      }),
      overflow: card.scrollWidth - card.clientWidth, hostOverflow: host.scrollWidth - host.clientWidth,
      hostW: host.clientWidth, noteW: r1(note.getBoundingClientRect().width),
      noteAbove: note.getBoundingClientRect().bottom <= rows[0].getBoundingClientRect().top + 0.5,
    });
    const natural = measure();
    const keepW = host.style.width;
    host.style.width = '211px';
    const narrow = measure();
    host.style.width = keepW;
    note.remove();
    put(keep);
    return { natural, narrow };
  })()";

impl Smoke {
    /// 卡组 / 竞技场两列断点与粘顶、卡组库展开行、战绩筛选框与下拉、条形统计、焦点环、组卡器搜索框等（见模块头）。
    /// 不认 subgrid 时的条形退路列宽在 Chromium 里量不到，那一半仍按样式表原文留在 `layout_locks.rs`。
    pub(super) async fn layout_pages(&self) -> R<Outcome> {
        let mut bad = Vec::new();
        let mut detail = jobj! {};
        for (w, h) in [(1000_i64, 700_i64), (820, 600)] {
            let deck = self
                .with_page("modal", OpenOpts::main(w, h, "zh-CN"), async |tab: &Tab| {
                    goto(tab, "deck").await?;
                    let cols = tab
                        .eval(&columns_js(
                            "tab-deck",
                            ":scope > .col-7",
                            ":scope > .col-5",
                        ))
                        .await?;
                    Ok(cols.spread(tab.eval(DECK_ROWS_JS).await?))
                })
                .await?;
            let arena = self
                .with_page(
                    "arena-runs",
                    OpenOpts::main(w, h, "zh-CN"),
                    async |tab: &Tab| {
                        goto(tab, "arena").await?;
                        tab.eval(&columns_js("tab-arena", "#arena-main", "#arena-side"))
                            .await
                    },
                )
                .await?;
            let decklib = self.decklib_columns(w, h).await?;
            judge_columns(&mut bad, &format!("卡组 {w}"), &deck, w >= 1000, 780.0);
            judge_columns(&mut bad, &format!("竞技场 {w}"), &arena, w >= 1000, 780.0);
            judge_columns(&mut bad, &format!("卡组库 {w}"), &decklib, false, 1100.0);
            if w >= 1000 {
                judge_deck_rows(&mut bad, &deck);
            }
            detail.set(&format!("deck{w}"), deck);
            detail.set(&format!("arena{w}"), arena);
            detail.set(&format!("decklibCols{w}"), decklib);
        }
        let decklib_wide = self.decklib_columns(1400, 900).await?;
        judge_columns(&mut bad, "卡组库 1400", &decklib_wide, true, 1100.0);
        detail.set("decklibCols1400", decklib_wide);
        let decklib = self
            .with_page(
                "decklib-long",
                OpenOpts::main(1000, 700, "zh-CN"),
                async |tab: &Tab| {
                    goto(tab, "decklib").await?;
                    tab.wait_for(
                        "document.querySelectorAll('.decklib-item').length >= 1",
                        10_000,
                    )
                    .await?;
                    let toast = tab.eval(TOAST_JS).await?;
                    let expand = tab.eval(DECKLIB_EXPAND_JS).await?;
                    let search = tab.eval(BUILDER_SEARCH_JS).await?;
                    let rows = builder_rows(tab).await?;
                    let meta = tab.eval(META_DECK_PREVIEW_JS).await?;
                    Ok(jobj! { "toast" => toast, "expand" => expand, "builderSearch" => search, "builderRows" => rows, "meta" => meta })
                },
            )
            .await?;
        judge_decklib(&mut bad, &decklib);
        judge_toast(&mut bad, decklib.prop("toast"));
        judge_builder_search(&mut bad, decklib.prop("builderSearch"));
        judge_builder_rows(&mut bad, decklib.prop("builderRows"));
        judge_meta_preview(&mut bad, decklib.prop("meta"));
        detail.set("decklib1000", decklib);
        let seg_help = self
            .with_page(
                "onboarding",
                OpenOpts::main(1000, 700, "zh-CN"),
                async |tab: &Tab| {
                    goto(tab, "status").await?;
                    tab.wait_for(
                        "!!document.querySelector('#onboard-card:not(.hidden) > .seg-help')",
                        10_000,
                    )
                    .await?;
                    tab.eval(SEG_HELP_JS).await
                },
            )
            .await?;
        judge_seg_help(&mut bad, &seg_help);
        detail.set("segHelp1000", seg_help);
        let matches = self
            .with_page(
                "matches-table",
                OpenOpts::main(1000, 700, "en-US"),
                async |tab: &Tab| {
                    goto(tab, "matches").await?;
                    tab.wait_for(
                        "!!document.querySelector('#matches-body tr.match-row')",
                        10_000,
                    )
                    .await?;
                    let filters = tab.eval(FILTERS_JS).await?;
                    let ring = tab.eval(FOCUS_RING_JS).await?;
                    Ok(jobj! { "filters" => filters, "ring" => ring })
                },
            )
            .await?;
        judge_matches(&mut bad, &matches);
        detail.set("matches1000", matches);
        let bars = self
            .with_page(
                "matches-table",
                OpenOpts::main(1280, 900, "zh-CN"),
                async |tab: &Tab| {
                    goto(tab, "matches").await?;
                    tab.click("#matches-views [data-view=\"stats\"]", true)
                        .await?;
                    tab.settle(300).await?;
                    tab.eval(BAR_GRID_JS).await
                },
            )
            .await?;
        judge_bars(&mut bad, &bars);
        detail.set("bars1280", bars);
        let wall = self
            .with_page(
                "matches-bg-top1",
                OpenOpts::main(1000, 700, "zh-CN"),
                async |tab: &Tab| {
                    goto(tab, "matches").await?;
                    tab.click("#matches-views [data-view=\"bg\"]", true).await?;
                    tab.wait_for("!!document.querySelector('.bg-place-wall .col i')", 10_000)
                        .await?;
                    tab.settle(200).await?;
                    tab.eval(PLACE_WALL_JS).await
                },
            )
            .await?;
        judge_place_wall(&mut bad, &wall);
        detail.set("placeWall1000", wall);
        Ok(outcome(
            bad,
            detail,
            "卡组 / 竞技场：1000×700（容器 ≥780）主栏与侧栏并排、侧栏粘顶（top = 页头高 + 页签间距），820×600（≤779）侧栏落到主栏下方、不粘顶；\
             卡组库（分栏在 display: contents 的包裹层里）：1400×900（容器 ≥1100）两列并排、侧栏粘顶，1000×700 / 820×600 侧栏落到主栏下方、不粘顶；\
             首页引导卡底部两句模式说明上下排开、贴卡片内容区右缘、每行右对齐；\
             「复制卡组码」弹出的 toast 正文写无空格长路径后折行、不越出 toast；卡组库行高下限 56px，点「编辑」后行挂 is-expanded、随表单长高不裁内容、职业方块顶对齐；\
             组卡器搜索框与同视图的导入卡组码框同底色，两框 focus() 后都确为 activeElement，搜索框聚焦样式与之不同于未聚焦、与导入框聚焦时相同，根元素 color-scheme 深色；卡组元信息 chip 相邻有间距、垂直居中；主窗卡组行插图 cover、淡出宽 = 行宽；\
             组卡器搜出的结果行去掉原生按钮外观、底色 = surface-1、指针悬停换 surface-hover、键盘焦点有 2px 强调色描边；卡组元信息 chip 相邻有间距、垂直居中；主窗卡组行插图 cover、淡出宽 = 行宽；\
             战绩筛选（英文，展开「更多筛选」）：下拉宽在 120–200 且至少一枚按内容放宽、换上超长选项停在 200；两枚文字筛选框下外边距 0、高随内容、宽夹在 140–220；\
             战绩首行键盘焦点：各格强调色 inset 上下描边、首尾格补左右边、行不画 outline；\
             战棋视图名次全落第 1 名：满格柱按写定的像素高完整放进名次墙、标签可见、墙不溢出；\
             「按职业」写四位数战绩后，页面实际宽与 211px（四列刚成立时单卡内容区的最窄宽）两档：各行轨道列线与宽一致且 ≥32px、数值不压轨道、无横向溢出，非条形子项独占一整行",
        ))
    }
}

/// 两列页：宽档并排 + 侧栏粘顶；窄档侧栏在主栏下方 + 不粘顶。
fn judge_columns(bad: &mut Vec<String>, tag: &str, r: &Value, wide: bool, breakpoint: f64) {
    let (main, side) = (r.prop("main"), r.prop("side"));
    if main.is_nullish() || side.is_nullish() {
        bad.push(format!("{tag}：主栏 / 侧栏没挂出：{}", r.to_compact()));
        return;
    }
    let container = r.prop("container").num();
    if wide != (container >= breakpoint) {
        bad.push(format!("{tag}：#content 宽 {container} 不在预期断点档"));
    }
    let beside = side.prop("l").num() >= main.prop("r").num() - 1.0
        && (side.prop("t").num() - main.prop("t").num()).abs() <= 2.0;
    let below = side.prop("t").num() >= main.prop("b").num() - 1.0;
    let pos = r.prop("sidePos").as_str().unwrap_or_default();
    if wide && (!beside || pos != "sticky" || !stick_top_ok(r.prop("sideTop"))) {
        bad.push(format!(
            "{tag}：应两列并排且侧栏粘顶（top = 页头高 + 页签间距）：main={} side={} position={pos} top={}",
            main.to_compact(),
            side.to_compact(),
            r.prop("sideTop").to_compact()
        ));
    }
    if !wide && (!below || pos != "static") {
        bad.push(format!(
            "{tag}：应单列（侧栏在主栏下方）且不粘顶：main={} side={} position={pos}",
            main.to_compact(),
            side.to_compact()
        ));
    }
}

/// 引导卡的两句模式说明：上下两行排开、说明块贴卡片内容区右缘、每一行文字的右端都贴说明块右缘（右对齐）。
fn judge_seg_help(bad: &mut Vec<String>, r: &Value) {
    let ps = r.prop("ps").items();
    if !r.prop("shown").truthy() || ps.len() != 2 {
        bad.push(format!("引导卡的两句模式说明没挂出：{}", r.to_compact()));
        return;
    }
    let help_r = r.prop("help").prop("r").num();
    if ps[1].prop("t").num() < ps[0].prop("b").num() - 0.5 {
        bad.push(format!(
            "引导卡两句说明应上下排开：{}",
            r.prop("ps").to_compact()
        ));
    }
    if (help_r - r.prop("innerR").num()).abs() > 1.0 {
        bad.push(format!(
            "引导卡说明块应贴卡片内容区右缘：说明右缘 {help_r} / 内容区右缘 {}",
            r.prop("innerR").num()
        ));
    }
    let off: Vec<f64> = r
        .prop("lineRights")
        .items()
        .iter()
        .flat_map(|p| p.items().iter().map(Value::num).collect::<Vec<_>>())
        .filter(|x| (x - help_r).abs() > 1.5)
        .collect();
    if !off.is_empty() {
        bad.push(format!(
            "引导卡说明应右对齐：说明块右缘 {help_r}，行尾 {off:?}"
        ));
    }
}

/// 组卡器搜出的第一枚结果行：`appearance`、底色与 `--hm-surface-1` / `--hm-surface-hover` 的计算值、键盘焦点的描边。
const BUILDER_ROW_JS: &str = "(() => {
    const row = document.querySelector('#builder-results .card-row');
    if (!row) return { missing: true };
    const p = document.createElement('i');
    row.appendChild(p);
    const tok = (v, prop) => { p.style.cssText = `${prop}: var(${v})`; return getComputedStyle(p)[prop]; };
    const surface1 = tok('--hm-surface-1', 'background-color');
    const hover = tok('--hm-surface-hover', 'background-color');
    const accent = tok('--hm-accent', 'color');
    const text = tok('--hm-text', 'color');
    const line = tok('--hm-line', 'color');
    const radius = tok('--hm-radius-md', 'border-top-left-radius');
    p.remove();
    const c = getComputedStyle(row);
    const parent = getComputedStyle(row.parentElement);
    const r = row.getBoundingClientRect();
    return { appearance: c.appearance, bg: c.backgroundColor, surface1, hover, accent,
      color: c.color, text, borderColor: c.borderTopColor, line, borderWidth: c.borderTopWidth,
      borderStyle: c.borderTopStyle, radius: c.borderTopLeftRadius, wantRadius: radius,
      font: [c.fontFamily, c.fontSize, c.fontWeight, c.fontStyle, c.lineHeight],
      parentFont: [parent.fontFamily, parent.fontSize, parent.fontWeight, parent.fontStyle, parent.lineHeight],
      rect: { l: r.left, t: r.top, w: r.width, h: r.height } };
  })()";

/// 指针停在结果行上时的底色。
const BUILDER_ROW_BG_JS: &str =
    "getComputedStyle(document.querySelector('#builder-results .card-row')).backgroundColor";

/// 结果行拿到键盘焦点（`focusVisible`）后的描边。
const BUILDER_ROW_FOCUS_JS: &str = "(() => {
    const row = document.querySelector('#builder-results .card-row');
    row.focus({ focusVisible: true });
    const c = getComputedStyle(row);
    const out = { style: c.outlineStyle, width: c.outlineWidth, color: c.outlineColor, visible: row.matches(':focus-visible') };
    row.blur();
    return out;
  })()";

/// 组卡器搜卡（关键词两个字过门槛，200 ms 防抖）→ 等本次搜索回包落定后量第一枚结果行，指针移上去量悬停底色，再给键盘焦点量描边。
async fn builder_rows(tab: &Tab) -> R<Value> {
    let before = tab
        .eval("window.__HM_CALLS__.filter((c) => c.cmd === 'search_cards').length")
        .await?
        .num() as usize;
    tab.eval(
        "(() => { const s = document.getElementById('builder-search'); s.value = '火球'; \
         s.dispatchEvent(new Event('input', { bubbles: true })); return true; })()",
    )
    .await?;
    tab.wait_for(
        &format!(
            "window.__HM_CALLS__.filter((c) => c.cmd === 'search_cards').length > {before} \
             && document.getElementById('builder-results')?.getAttribute('aria-busy') !== 'true' \
             && document.querySelectorAll('#builder-results .card-row').length >= 1"
        ),
        5_000,
    )
    .await
    .map_err(|e| format!("{e}（组卡器搜索回包未生成结果行）"))?;
    let base = tab.eval(BUILDER_ROW_JS).await?;
    let r = base.prop("rect");
    let (x, y) = (
        r.prop("l").num() + r.prop("w").num() / 2.0,
        r.prop("t").num() + r.prop("h").num() / 2.0,
    );
    super::wovl::mouse(tab, "mouseMoved", x, y, 0).await?;
    tab.settle(150).await?;
    let hover_bg = tab.eval(BUILDER_ROW_BG_JS).await?;
    super::wovl::mouse(tab, "mouseMoved", 1.0, 1.0, 0).await?;
    tab.settle(150).await?;
    let focus = tab.eval(BUILDER_ROW_FOCUS_JS).await?;
    tab.click("#builder-results .card-row:first-child", true)
        .await?;
    tab.wait_for("!!document.querySelector('#builder-list .card-row')", 5_000)
        .await
        .map_err(|e| format!("{e}（真实点击搜索结果后未生成草稿行）"))?;
    super::wovl::mouse(tab, "mouseMoved", 1.0, 1.0, 0).await?;
    tab.settle(150).await?;
    let list = tab
        .eval(&BUILDER_ROW_JS.replace("#builder-results", "#builder-list"))
        .await?;
    Ok(base.spread(jobj! { "hoverBg" => hover_bg, "focus" => focus, "list" => list }))
}

/// 组卡器结果行：原生按钮外观去掉、底色 = surface-1，悬停换 surface-hover，键盘焦点 2px 实线强调色描边。
fn judge_builder_rows(bad: &mut Vec<String>, r: &Value) {
    for (tag, row) in [("results", r), ("list", r.prop("list"))] {
        if row.is_nullish()
            || row.prop("missing").truthy()
            || row.prop("appearance").as_str() != Some("none")
            || !row.prop("bg").same(row.prop("surface1"))
            || !row.prop("color").same(row.prop("text"))
            || !row.prop("borderColor").same(row.prop("line"))
            || row.prop("borderWidth").as_str() != Some("1px")
            || row.prop("borderStyle").as_str() != Some("solid")
            || !row.prop("radius").same(row.prop("wantRadius"))
            || row.prop("font").items().len() != 5
            || !row.prop("font").same(row.prop("parentFont"))
        {
            bad.push(format!(
                "组卡器 {tag} 行皮肤 / 字体继承不符：{}",
                row.to_compact()
            ));
        }
    }

    if r.prop("missing").truthy() {
        bad.push("组卡器搜不出结果行".to_owned());
        return;
    }
    if r.prop("appearance").as_str() != Some("none") {
        bad.push(format!(
            "组卡器结果行应去掉原生按钮外观：appearance={}",
            r.prop("appearance").to_compact()
        ));
    }
    if !r.prop("bg").same(r.prop("surface1")) {
        bad.push(format!(
            "组卡器结果行底色应为 surface-1：{} / {}",
            r.prop("bg").to_compact(),
            r.prop("surface1").to_compact()
        ));
    }
    if !r.prop("hoverBg").same(r.prop("hover")) {
        bad.push(format!(
            "组卡器结果行悬停应换 surface-hover：{} / {}",
            r.prop("hoverBg").to_compact(),
            r.prop("hover").to_compact()
        ));
    }
    let f = r.prop("focus");
    if !f.prop("visible").truthy()
        || f.prop("style").as_str() != Some("solid")
        || f.prop("width").as_str() != Some("2px")
        || !f.prop("color").same(r.prop("accent"))
    {
        bad.push(format!(
            "组卡器结果行键盘焦点应有 2px 强调色实线描边：{} / 强调色 {}",
            f.to_compact(),
            r.prop("accent").to_compact()
        ));
    }
}

/// 战棋视图里每面名次墙：墙的矩形与溢出、每根柱写定的高（`style.height`）与计算高、柱与标签的矩形。
const PLACE_WALL_JS: &str = "(() => {
    const box = window.__lyBox;
    return [...document.querySelectorAll('.bg-place-wall')].filter((w) => w.getClientRects().length > 0).map((w) => ({
      wall: box(w), overflow: w.scrollHeight - w.clientHeight,
      cols: [...w.querySelectorAll(':scope > .col')].map((c) => { const i = c.querySelector(':scope > i');
        const label = c.querySelector(':scope > span');
        return { set: parseFloat(i.style.height), got: parseFloat(getComputedStyle(i).height), bar: box(i), label: box(label) }; }),
    }));
  })()";

/// 名次墙：全落一档时那根满格柱的计算高 = 写定的高（不被压缩），柱与标签都在墙内，墙不溢出。
fn judge_place_wall(bad: &mut Vec<String>, r: &Value) {
    let walls = r.items();
    if walls.is_empty() {
        bad.push("战棋视图没挂出名次墙".to_owned());
        return;
    }
    for w in walls {
        let wall = w.prop("wall");
        let cols = w.prop("cols").items();
        let full = cols
            .iter()
            .max_by(|a, b| a.prop("set").num().total_cmp(&b.prop("set").num()));
        let Some(full) = full else {
            bad.push(format!("名次墙没有柱：{}", w.to_compact()));
            continue;
        };
        let inside = |b: &Value| {
            b.prop("t").num() >= wall.prop("t").num() - 0.5
                && b.prop("b").num() <= wall.prop("b").num() + 0.5
        };
        if (full.prop("got").num() - full.prop("set").num()).abs() > 0.5
            || !inside(full.prop("bar"))
            || !inside(full.prop("label"))
            || w.prop("overflow").num() > 0.5
        {
            bad.push(format!(
                "名次墙满格柱应完整可见、不被压缩或裁切：{}",
                w.to_compact()
            ));
        }
    }
}

/// 卡组页：同一行的 chip 有横向间距且垂直居中，换行后有纵向间距；卡组行插图铺满与淡出宽。
fn judge_deck_rows(bad: &mut Vec<String>, r: &Value) {
    let chips = r.prop("chips").items();
    if chips.len() < 2 {
        bad.push(format!(
            "卡组元信息区只有 {} 枚 chip（场景不成立）",
            chips.len()
        ));
    }
    for chip in chips {
        if ["l", "r", "t", "b", "h"]
            .iter()
            .any(|key| !chip.prop(key).as_num().is_some_and(f64::is_finite))
        {
            bad.push(format!(
                "卡组元信息 chip 几何缺失或不是有限数值：{}",
                chip.to_compact()
            ));
            return;
        }
    }
    let mut line_bottom = f64::NEG_INFINITY;
    for pair in chips.windows(2) {
        line_bottom = line_bottom.max(pair[0].prop("b").num());
        if pair[1].prop("t").num() >= line_bottom {
            let gap = pair[1].prop("t").num() - line_bottom;
            if gap < 2.0 {
                bad.push(format!(
                    "卡组元信息 chip 换行后纵向间距 {gap}：{} {}",
                    pair[0].to_compact(),
                    pair[1].to_compact()
                ));
            }
            line_bottom = pair[1].prop("b").num();
        } else {
            let gap = pair[1].prop("l").num() - pair[0].prop("r").num();
            let mid = |c: &Value| c.prop("t").num() + c.prop("h").num() / 2.0;
            if gap < 2.0 || (mid(&pair[0]) - mid(&pair[1])).abs() > 1.5 {
                bad.push(format!(
                    "卡组元信息相邻 chip 间距 {gap} / 不垂直居中：{} {}",
                    pair[0].to_compact(),
                    pair[1].to_compact()
                ));
            }
        }
    }
    let row = r.prop("row");
    if row.is_nullish() {
        bad.push("卡组页没有卡组行（场景不成立）".to_owned());
    } else if row.prop("size").as_str() != Some("cover")
        || !near(row.prop("artW"), row.prop("w").num(), 1.0)
    {
        bad.push(format!(
            "主窗卡组行插图应 cover 铺满、淡出宽 = 行宽：{}",
            row.to_compact()
        ));
    }
}

/// 卡组库：展开行随内容长高、职业方块顶对齐；缺节点 / 缺数值一律判红。
fn judge_decklib(bad: &mut Vec<String>, r: &Value) {
    let e = r.prop("expand");
    if e.prop("missing").truthy() || e.prop("form").is_nullish() {
        bad.push(format!("卡组库：没能展开编辑表单：{}", e.to_compact()));
        return;
    }
    if !e
        .prop("src")
        .as_str()
        .is_some_and(|src| src.ends_with("/tile/HERO_03.png"))
        || !e.prop("fallback").truthy()
    {
        bad.push(format!(
            "卡组库：盗贼头像或缺图图标未显示：{}",
            e.to_compact()
        ));
    }
    let (item, body, bar) = (e.prop("item"), e.prop("body"), e.prop("bar"));
    let measured = [
        item.prop("h"),
        body.prop("h"),
        body.prop("t"),
        bar.prop("t"),
        e.at(&["before", "h"]),
        e.prop("clip"),
    ];
    if measured
        .iter()
        .any(|v| !matches!(v.as_num().as_ref(), Some(n) if n.is_finite()))
    {
        bad.push(format!(
            "卡组库：展开行 / 正文 / 职业方块没量全：{}",
            e.to_compact()
        ));
        return;
    }
    if !e.prop("expanded").truthy()
        || e.prop("clip").num() > 1.0
        || item.prop("h").num() < body.prop("h").num() - 0.5
        || item.prop("h").num() <= e.at(&["before", "h"]).num() + 20.0
    {
        bad.push(format!(
            "卡组库展开行没随内容长高 / 被裁 / 没挂 is-expanded：{}",
            e.to_compact()
        ));
    }
    if e.prop("minH").as_str() != Some("56px") || e.at(&["before", "h"]).num() < 55.5 {
        bad.push(format!(
            "卡组库行高下限应为 56px：min-height={} 收起时高 {}",
            e.prop("minH").to_compact(),
            e.at(&["before", "h"]).to_compact()
        ));
    }
    if (bar.prop("t").num() - body.prop("t").num()).abs() > 2.0 {
        bad.push(format!(
            "卡组库展开行的职业方块没顶对齐：bar={} body={}",
            bar.to_compact(),
            body.to_compact()
        ));
    }
}

/// toast 正文写长路径：折行、不越出 toast、toast 无横向溢出。
fn judge_toast(bad: &mut Vec<String>, t: &Value) {
    if !t.prop("missing").is_nullish() {
        bad.push(format!("没弹出 toast（场景不成立）：{}", t.to_compact()));
        return;
    }
    if !t.prop("dismissed").truthy() {
        bad.push(format!("普通 toast 无法手动关闭：{}", t.to_compact()));
    }
    if t.prop("txtR").num() > t.prop("toastR").num() + 0.5
        || t.prop("txtH").num() < t.prop("lh").num() * 1.5
        || t.prop("overflow").num() > 1.0
    {
        bad.push(format!(
            "toast 正文写无空格长路径后没折行 / 越出 toast：{}",
            t.to_compact()
        ));
    }
}

fn judge_meta_preview(bad: &mut Vec<String>, preview: &Value) {
    let first = preview.prop("first").js_string();
    let second = preview.prop("second").js_string();
    let codes = preview.prop("codes").items();
    let codes: Vec<_> = codes.iter().filter_map(Value::as_str).collect();
    if !preview.prop("lazy").truthy()
        || !preview.prop("readOnly").truthy()
        || !preview.prop("closed").truthy()
        || !["火球术", "×2", "备牌", "寒冰箭"]
            .iter()
            .all(|s| first.contains(s))
        || !second.contains("寒冰箭")
        || second.contains("火球术")
        || codes != ["first-code", "second-code"]
        || preview.prop("imported").as_str() != Some("second-code")
    {
        bad.push(format!(
            "环境卡组未按套展示或导入牌表：{}",
            preview.to_compact()
        ));
    }
}

/// 组卡器搜索框：两框都真聚焦上，底色同导入卡组码框、聚焦换上与它相同的焦点样式；根元素 color-scheme 深色。
fn judge_builder_search(bad: &mut Vec<String>, s: &Value) {
    if !s.prop("missing").is_nullish() {
        bad.push(format!(
            "组卡器搜索框没挂出（场景不成立）：{}",
            s.to_compact()
        ));
        return;
    }
    if !s.prop("selected").truthy() {
        bad.push(format!("组卡器页签没有选中样式：{}", s.to_compact()));
    }
    if !s.prop("searchActive").truthy() || !s.prop("textActive").truthy() {
        bad.push(format!(
            "组卡器搜索框 / 导入卡组码框 focus() 后没成为 activeElement（不能拿未聚焦样式作对照）：search={} text={}",
            s.prop("searchActive").to_compact(),
            s.prop("textActive").to_compact()
        ));
        return;
    }
    let (before, plain, focused) = (s.prop("before"), s.prop("plain"), s.prop("focused"));
    if !before.prop("bg").same(plain.prop("bg")) {
        bad.push(format!(
            "组卡器搜索框没吃到皮肤输入框底色：search={} text={}",
            before.prop("bg").to_compact(),
            plain.prop("bg").to_compact()
        ));
    }
    let plain_focused = s.prop("plainFocused");
    if before.to_compact() == focused.to_compact()
        || !focused.prop("border").same(plain_focused.prop("border"))
        || !focused.prop("shadow").same(plain_focused.prop("shadow"))
        || !focused.prop("outline").same(plain_focused.prop("outline"))
    {
        bad.push(format!(
            "组卡器搜索框聚焦应换上与普通文本框聚焦相同的焦点样式：search={} text={}",
            focused.to_compact(),
            plain_focused.to_compact()
        ));
    }
    if !s
        .prop("scheme")
        .as_str()
        .is_some_and(|v| v.contains("dark"))
    {
        bad.push(format!(
            "主窗根元素 color-scheme 不是 dark：{}",
            s.prop("scheme").to_compact()
        ));
    }
}

/// 战绩筛选条与行焦点环。
fn judge_matches(bad: &mut Vec<String>, r: &Value) {
    let f = r.prop("filters");
    if !f.prop("missing").is_nullish() || !f.prop("opened").truthy() {
        bad.push(format!(
            "战绩筛选条没能展开「更多筛选」（场景不成立）：{}",
            f.to_compact()
        ));
        return;
    }
    let selects: Vec<f64> = f.prop("selects").items().iter().map(Value::num).collect();
    if selects.is_empty() {
        bad.push("战绩筛选条没有下拉（场景不成立）".to_owned());
    }
    if selects.iter().any(|w| !(119.5..=200.5).contains(w)) || !selects.iter().any(|w| *w > 120.5) {
        bad.push(format!(
            "战绩筛选下拉宽应在 120–200 且按内容放宽：{selects:?}"
        ));
    }
    if !near(f.prop("longW"), 200.0, 0.5) {
        bad.push(format!(
            "战绩筛选下拉换上超长选项后应停在上限 200：{}",
            f.prop("longW").to_compact()
        ));
    }
    let search = f.prop("search").items();
    if search.len() < 2 {
        bad.push(format!(
            "展开后只量到 {} 枚文字筛选框（对手名 / 备注两枚，场景不成立）",
            search.len()
        ));
    }
    for s in search {
        let w = s.prop("w").num();
        if s.prop("mb").as_str() != Some("0px")
            || !near(s.prop("h"), s.prop("autoH").num(), 0.5)
            || s.prop("minW").as_str() != Some("140px")
            || s.prop("maxW").as_str() != Some("220px")
            || !(139.5..=220.5).contains(&w)
        {
            bad.push(format!(
                "战绩文字筛选框应还原基础输入框组的尺寸（下外边距 0、高随内容、宽 auto 夹在 140–220）：{}",
                s.to_compact()
            ));
        }
    }
    let ring = r.prop("ring");
    let inset = |s: &Value, part: &str| s.as_str().is_some_and(|v| v.contains(part));
    let tb = |s: &Value| inset(s, "0px 2px 0px 0px inset") && inset(s, "0px -2px 0px 0px inset");
    let accent = ring.prop("accent").js_string();
    if ring.prop("missing").truthy()
        || !ring.prop("focusVisible").truthy()
        || ring.prop("outline").as_str() != Some("none")
        || !tb(ring.prop("mid"))
        || !tb(ring.prop("first"))
        || !inset(ring.prop("first"), " 2px 0px 0px 0px inset")
        || !inset(ring.prop("last"), "-2px 0px 0px 0px inset")
        || accent.is_empty()
        || ["first", "mid", "last"]
            .iter()
            .any(|k| !inset(ring.prop(k), &accent))
    {
        bad.push(format!(
            "战绩行焦点环应画在格内（强调色 inset 上下边、首尾格补左右边）、行不画 outline：{}",
            ring.to_compact()
        ));
    }
}

/// 条形统计：页面实际宽与 211px 两档都要轨道列线一致、宽 ≥32、数值不压轨道、无横向溢出，非条形子项独占一整行。
fn judge_bars(bad: &mut Vec<String>, r: &Value) {
    if r.prop("missing").truthy() {
        bad.push(format!("「按职业」条形统计不足 3 行：{}", r.to_compact()));
        return;
    }
    for (tag, m) in [("实际宽", r.prop("natural")), ("211px", r.prop("narrow"))] {
        let rows = m.prop("rows").items();
        let Some(first) = rows.first() else {
            bad.push(format!("条形统计（{tag}）没量到行：{}", m.to_compact()));
            continue;
        };
        for row in rows {
            if !near(row.prop("trackL"), first.prop("trackL").num(), 0.5)
                || !near(row.prop("trackW"), first.prop("trackW").num(), 0.5)
                || !near(row.prop("valueR"), first.prop("valueR").num(), 0.5)
            {
                bad.push(format!(
                    "条形统计（{tag}）各行列线不齐：{} vs {}",
                    row.to_compact(),
                    first.to_compact()
                ));
                break;
            }
        }
        if !matches!(first.prop("trackW").as_num().as_ref(), Some(w) if *w >= 31.5)
            || rows
                .iter()
                .any(|row| !matches!(row.prop("gap").as_num().as_ref(), Some(g) if *g >= 0.0))
        {
            bad.push(format!(
                "条形统计（{tag}）写四位数战绩后轨道被压到 32px 以下 / 数值压进轨道：{}",
                m.prop("rows").to_compact()
            ));
        }
        if !matches!(m.prop("overflow").as_num().as_ref(), Some(v) if *v <= 1.0)
            || !matches!(m.prop("hostOverflow").as_num().as_ref(), Some(v) if *v <= 1.0)
        {
            bad.push(format!(
                "条形统计（{tag}）写四位数战绩后横向溢出：{} / {}",
                m.prop("overflow").to_compact(),
                m.prop("hostOverflow").to_compact()
            ));
        }
        if !near(m.prop("noteW"), m.prop("hostW").num(), 1.0) || !m.prop("noteAbove").truthy() {
            bad.push(format!(
                "条形统计（{tag}）的非条形子项没独占一整行：宽 {} / 容器内宽 {}",
                m.prop("noteW").to_compact(),
                m.prop("hostW").to_compact()
            ));
        }
    }
}

fn near(a: &Value, b: f64, eps: f64) -> bool {
    matches!(a.as_num().as_ref(), Some(n) if (*n - b).abs() <= eps)
}

/// `__lyStickTop` 的结果：两个数都量到、相差不过半像素。
fn stick_top_ok(t: &Value) -> bool {
    matches!(t.prop("want").as_num().as_ref(), Some(want) if near(t.prop("got"), *want, 0.5))
}

/// 专家模式 1000×700：两列、粘顶、窄宽档的行、行高、输入框对齐、行内结果折行。
fn judge_settings_wide(bad: &mut Vec<String>, r: &Value) {
    let grid = r.prop("grid");
    if grid.prop("missing").truthy() {
        bad.push(format!("1000：设置页没挂出：{}", grid.to_compact()));
        return;
    }
    let (nav, card) = (grid.prop("nav"), grid.prop("card"));
    if grid.prop("container").num() < 780.0 {
        bad.push(format!(
            "1000：#content 宽 {} < 780，场景不在两列档",
            grid.prop("container").to_compact()
        ));
    }
    if !grid.prop("navShown").truthy()
        || nav.prop("r").num() > card.prop("l").num() + 1.0
        || (nav.prop("t").num() - card.prop("t").num()).abs() > 2.0
        || !(160.0..=176.0).contains(&nav.prop("w").num())
    {
        bad.push(format!(
            "1000：导航与设置卡不是「约 168px + 正文」两列并排：nav={} card={}",
            nav.to_compact(),
            card.to_compact()
        ));
    }
    let stick = r.prop("stick");
    let moved = stick.prop("before").num() - stick.prop("after").num();
    if grid.prop("navPos").as_str() != Some("sticky")
        || !stick_top_ok(grid.prop("navTop"))
        || !matches!(stick.prop("scrolled").as_num().as_ref(), Some(s) if *s >= 300.0)
        || stick.prop("after").as_num().is_none()
        || moved > stick.prop("scrolled").num() - 100.0
    {
        bad.push(format!(
            "1000：导航没有粘顶（position={}，top={}，滚动 {} 顶边移动 {moved}）",
            grid.prop("navPos").to_compact(),
            grid.prop("navTop").to_compact(),
            stick.prop("scrolled").to_compact()
        ));
    }
    if !matches!(grid.prop("overflow").as_num().as_ref(), Some(v) if *v <= 1.0) {
        bad.push(format!(
            "1000：#content 横向溢出 {}px",
            grid.prop("overflow").to_compact()
        ));
    }
    let rows = r.prop("rows");
    let wrap = rows.prop("wrap").items();
    if wrap.len() < 3 {
        bad.push(format!("1000：带说明的设置行只量到 {} 行", wrap.len()));
    }
    for w in wrap {
        if !w.prop("ownLine").truthy() || !w.prop("wide").truthy() {
            bad.push(format!(
                "1000（窄宽档）：行说明没另起一行占满整行：{}",
                w.to_compact()
            ));
        }
    }
    let heights = rows.prop("heights").items();
    let floor = match rows.prop("floor") {
        v if v.as_num().is_some_and(|f| (40.0..=60.0).contains(&f)) => v.num(),
        other => {
            bad.push(format!(
                "设置行上读不到行高下限 --setting-row-h（或不在 40–60px）：{}",
                other.to_compact()
            ));
            44.0
        }
    };
    for h in heights {
        if !matches!(h.prop("clip").as_num().as_ref(), Some(c) if *c <= 1.0)
            || !matches!(h.prop("h").as_num().as_ref(), Some(v) if *v >= floor - 0.5)
        {
            bad.push(format!(
                "设置行高被钉住 / 低于下限 {floor}px / 内容被裁：{}",
                h.to_compact()
            ));
        }
    }
    if !heights.iter().any(|h| h.prop("h").num() > floor + 1.0) {
        bad.push("没有一行由内容撑高（行高像是定值）".to_owned());
    }
    let pairs = rows.prop("pairs").items();
    if pairs.is_empty() {
        bad.push("没找到带按钮的输入行（场景不成立）".to_owned());
    }
    for p in pairs {
        if !near(p.prop("dy"), 0.0, 1.0) {
            bad.push(format!(
                "输入框与同行按钮没对齐（中线差）：{}",
                p.to_compact()
            ));
        }
    }
    let msg = r.prop("clearMsg");
    if msg.prop("missing").truthy() {
        bad.push("没有 #clear-matches-msg".to_owned());
    } else if msg.prop("right").num() > msg.prop("cardRight").num() + 0.5
        || msg.prop("h").num() < msg.prop("lh").num() * 1.5
    {
        bad.push(format!(
            "「清除全部战绩」行内结果写长路径后没折行 / 越出卡片：{}",
            msg.to_compact()
        ));
    }
}

/// 专家模式 820×600：单列、导航横排、不粘顶、无横向溢出。
fn judge_settings_narrow(bad: &mut Vec<String>, r: &Value) {
    let grid = r.prop("grid");
    if grid.prop("missing").truthy() {
        bad.push(format!("820：设置页没挂出：{}", grid.to_compact()));
        return;
    }
    if grid.prop("container").num() > 779.0 {
        bad.push(format!(
            "820：#content 宽 {} > 779，场景不在单列档",
            grid.prop("container").to_compact()
        ));
    }
    let (nav, card) = (grid.prop("nav"), grid.prop("card"));
    if card.prop("t").num() < nav.prop("b").num() - 1.0 {
        bad.push(format!(
            "820：设置卡没落到导航下方（单列）：nav={} card={}",
            nav.to_compact(),
            card.to_compact()
        ));
    }
    let btns = grid.prop("btns").items();
    let row = btns.len() >= 2 && (btns[0].prop("t").num() - btns[1].prop("t").num()).abs() <= 1.0;
    let narrow_btns = btns
        .iter()
        .all(|b| b.prop("w").num() < nav.prop("w").num() * 0.6);
    if !row || !narrow_btns {
        bad.push(format!(
            "820：导航按钮没有横排或仍撑满整行：{}",
            grid.prop("btns").to_compact()
        ));
    }
    let stick = r.prop("stick");
    let moved = stick.prop("before").num() - stick.prop("after").num();
    if grid.prop("navPos").as_str() != Some("static")
        || (moved - stick.prop("scrolled").num()).abs() > 2.0
    {
        bad.push(format!(
            "820：导航仍粘顶（position={}，滚动 {} 顶边移动 {moved}）",
            grid.prop("navPos").to_compact(),
            stick.prop("scrolled").to_compact()
        ));
    }
    if grid.prop("overflow").num() > 1.0 {
        bad.push(format!(
            "820：#content 横向溢出 {}px",
            grid.prop("overflow").to_compact()
        ));
    }
}

/// 普通模式 1000×700：导航隐藏，设置卡占满页签内容盒（不留空列）。
fn judge_settings_normal(bad: &mut Vec<String>, r: &Value) {
    if r.prop("missing").truthy() {
        bad.push(format!("普通模式：设置页没挂出：{}", r.to_compact()));
        return;
    }
    let (card, inner) = (r.prop("card"), r.prop("tabInner"));
    if r.prop("navShown").truthy()
        || (card.prop("l").num() - inner.prop("l").num()).abs() > 1.0
        || (card.prop("r").num() - inner.prop("r").num()).abs() > 1.0
    {
        bad.push(format!(
            "普通模式：设置卡没占满整行（导航隐藏时留了空列）：card={} 页签内容盒={}",
            card.to_compact(),
            inner.to_compact()
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chip(left: f64, top: f64, width: f64, height: f64) -> Value {
        serde_json::json!({
            "l": left, "t": top, "r": left + width, "b": top + height,
            "w": width, "h": height,
        })
    }

    fn check_chips(chips: Vec<Value>) -> Vec<String> {
        let mut bad = Vec::new();
        judge_deck_rows(
            &mut bad,
            &serde_json::json!({
                "chips": chips,
                "row": { "size": "cover", "w": 100, "artW": 100 },
            }),
        );
        bad
    }

    #[test]
    fn deck_chips_accept_aligned_items_and_wrapped_lines() {
        for chips in [
            vec![
                chip(243.0, 159.0, 62.0, 20.0),
                chip(309.0, 160.0, 58.0, 18.0),
            ],
            vec![
                chip(243.0, 159.0, 62.0, 20.0),
                chip(309.0, 159.0, 58.0, 20.0),
                chip(243.0, 183.0, 78.3, 18.0),
            ],
        ] {
            let bad = check_chips(chips);
            assert!(bad.is_empty(), "{bad:?}");
        }
    }

    #[test]
    fn deck_chips_reject_horizontal_overlap() {
        assert!(!check_chips(vec![
            chip(0.0, 0.0, 62.0, 20.0),
            chip(61.0, 0.0, 58.0, 20.0),
        ])
        .is_empty());
    }

    #[test]
    fn deck_chips_reject_misalignment_within_a_line() {
        assert!(!check_chips(vec![
            chip(0.0, 0.0, 62.0, 20.0),
            chip(66.0, 3.0, 58.0, 20.0),
        ])
        .is_empty());
    }

    #[test]
    fn deck_chips_check_wrap_spacing_below_the_tallest_item() {
        assert!(!check_chips(vec![
            chip(0.0, 0.0, 62.0, 20.0),
            chip(66.0, 1.0, 58.0, 18.0),
            chip(0.0, 21.0, 78.3, 18.0),
        ])
        .is_empty());
    }

    #[test]
    fn deck_chips_reject_missing_or_nonfinite_geometry() {
        let mut missing = chip(0.0, 0.0, 62.0, 20.0);
        let missing_fields = missing.as_object_mut().expect("chip object");
        assert!(missing_fields.remove("b").is_some());
        assert!(!check_chips(vec![missing, chip(61.0, 0.0, 58.0, 20.0)]).is_empty());

        for key in ["l", "r", "t", "b", "h"] {
            // 普通 JSON 会把非有限浮点数写成 null；这里也用浏览器协议的标记值，
            // 覆盖 as_num() 实际读到 NaN / Infinity 的路径。
            for invalid in [
                Value::Null,
                serde_json::json!("NaN"),
                serde_json::json!("Infinity"),
                serde_json::json!("-Infinity"),
                serde_json::json!("20"),
                crate::json::num(f64::NAN),
                crate::json::num(f64::INFINITY),
                crate::json::num(f64::NEG_INFINITY),
            ] {
                let description = format!("{key}={invalid:?}");
                let mut malformed = chip(0.0, 0.0, 62.0, 20.0);
                malformed[key] = invalid;
                let bad = check_chips(vec![malformed, chip(66.0, 0.0, 58.0, 20.0)]);
                assert!(!bad.is_empty(), "{description}");
            }
        }
    }
}
