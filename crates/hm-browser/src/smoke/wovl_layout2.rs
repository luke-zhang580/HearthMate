//! 布局类源码锁迁来的悬浮层冒烟，第二批（`xtask/src/locks/{overlay_ui,overlay_units,shell_fixes,tokens}.rs` 里要战棋帧、
//! 改设置或三选一帧的那几条）：起页同 [`super::wovl`]（战棋那组按真实池 / 首个交手阵容语义选帧），再经 `__hmPush` /
//! 替身 `set_setting` 改帧，量层叠之后的计算样式与几何。
//!
//! - LAYOUT-OVL-BG：环境区纵向单列；部落条塞 6 个部落时换到第二行、全部落在条内；超长英文 MMR 行折行、不被裁；
//!   较长的英文饰品名 chip 按内容放宽、不截成省略号；英雄组悬停展开上次交手阵容，悬停中推帧（行原位更新）不收起，移开后
//!   150 ms 宽限（`.linger`）内仍展开、之后收起；
//! - LAYOUT-OVL-TEXT：钉住的协同来源行被指针停住时描边仍是协同那一档（悬停描边不盖它），普通行悬停照常描边；
//!   英文图例弹层的内层不宽于宿主内容区、文字末尾不被裁；
//! - LAYOUT-OVL-SKIN：缩到最小档（视口 1280×720 → 自动基准 0.8，用户倍率 0.7、字号倍率 0.85）时面板里的文字按屏上字号
//!   不低于语言下限（中文 12px、英文 11px）；奥秘候选浮窗随字号 / 用户倍率变、随自动基准只缩放一次，面板高度上限换算到
//!   屏上恒为 82vh；不透明度调到 0.4 时窗壳挂光晕、面板文字吃光晕（主播遮罩不吃）、卡牌行底随之变透，面板面浅色时换亮晕。
//! - LAYOUT-OVL-ARENA：三选一舞台空白处穿透、不夹宽不整体 transform；拖柄接指针、进穿透载荷（整块舞台不进）；评分区
//!   顶对齐，注记横跨三格居中、垫舞台深底、用二级字，三格都有格头行（留牌格同样有），样本量写在格头行、格与数值不降透明不变灰；「推荐」胶囊绝对定位在格顶、字号与内距
//!   守下限并随视口放大、内容不被裁；切英文后整页伪元素的 content 里没有中文。

use super::{
    crash_logs, frames_init, mouse, outcome, push_frame, raf_settle, resize, strs, ReplayFrame,
    POOL_FRAME,
};
use crate::browser::{sleep, Tab, R};
use crate::jobj;
use crate::json::JsExt;
use crate::smoke::checks::Outcome;
use crate::smoke::{OpenOpts, Smoke};
use serde_json::Value;

/// 环境区改帧（真实池场景的环境区）：部落条整份给出 6 个部落（正常口径，不挂 `.approx`）、对手 MMR 一行超长英文、我方饰品一枚较长的英文名。
const ENV_PUSH_JS: &str = "window.__hmPush((s) => ({ ...s,
    bgPanel: { ...s.bgPanel, env: { ...s.bgPanel.env,
      tribes: { label: { key: 'bg.races' }, tip: { key: 'bg.racesApprox' }, approx: false,
        races: ['BEAST', 'DEMON', 'DRAGON', 'MECHANICAL', 'MURLOC', 'PIRATE'].map((race) =>
          ({ race, text: { key: `race.${race}`, fallback: { raw: race } }, pinned: false })) },
      oppMmr: { raw: 'Opponent MMR 7,234 (suspected: matched by display name only, not by account) · seen in this lobby three games ago' } } },
    bg: { ...s.bg, myTrinkets: [{ cardId: 'BG30_MagicItem_301', name: 'Fishy Sticker of Remarkable Length' }] },
  }))";

/// 环境区各行的矩形；部落条与其 chip；MMR 行的行高与内容 / 可视尺寸；饰品 chip 与所在行。
const ENV_MEASURE_JS: &str = "(() => {
    const f = (v) => Math.round(v * 10) / 10;
    const box = (el) => { if (!el) return null; const r = el.getBoundingClientRect();
      return { l: f(r.left), t: f(r.top), r: f(r.right), b: f(r.bottom), w: f(r.width), h: f(r.height) }; };
    const env = document.querySelector('#bg-panel .bg-env');
    if (!env) return { missing: true };
    const rows = [...env.children].filter((e) => e.getClientRects().length > 0);
    const tribes = env.querySelector(':scope > .bg-env-tribes');
    const mmr = env.querySelector(':scope > .bg-env-text');
    const trow = env.querySelector(':scope > .bg-env-trinkets');
    const chip = trow && trow.querySelector('.bg-env-trinket');
    const scroll = (el) => ({ sw: el.scrollWidth, cw: el.clientWidth, sh: el.scrollHeight, ch: el.clientHeight });
    return {
      rows: rows.map((r) => ({ cls: r.className, ...box(r) })), goldRows: env.querySelectorAll('.bg-gold-row').length,
      tribes: tribes ? { row: box(tribes), chips: [...tribes.querySelectorAll('.bg-env-race-chip')].map(box) } : null,
      mmr: mmr ? { text: mmr.textContent, box: box(mmr), lineH: parseFloat(getComputedStyle(mmr).lineHeight), ...scroll(mmr) } : null,
      trinket: chip ? { box: box(chip), row: box(trow), text: chip.textContent, ...scroll(chip) } : null,
    };
  })()";

/// 回放夹具里英雄有交手阵容（`bgPanel.heroes[i].board` 在、阵容里有卡）的帧。
const BOARD_FRAME: ReplayFrame = ReplayFrame::BgBoard;

/// 第一个带阵容的英雄组：英雄行中心（指针移上去用）。
const GROUP_AT_JS: &str = "(() => {
    const g = document.querySelector('#bg-panel .bg-hero-group');
    if (!g) return { missing: true };
    const r = g.querySelector('.bg-hero-row').getBoundingClientRect();
    return { x: r.left + r.width / 2, y: r.top + r.height / 2 };
  })()";

/// 英雄组与阵容浮层此刻的状态：组上的 `linger`、浮层计算 display 与高、英雄行的血量文字。
const BOARD_STATE_JS: &str = "(() => {
    const g = document.querySelector('#bg-panel .bg-hero-group');
    const b = g && g.querySelector(':scope > .bg-last-board');
    const hp = g && g.querySelector('.bg-hero-row .hp');
    return { linger: !!g && g.classList.contains('linger'), display: b ? getComputedStyle(b).display : null,
      h: b ? Math.round(b.getBoundingClientRect().height) : 0, hp: hp ? hp.textContent : null };
  })()";

/// 悬停中推帧：带阵容的英雄血量文字改成 `1+0`（行原位更新、节点不换）。
const HP_PUSH_JS: &str = "window.__hmPush((s) => ({ ...s, bgPanel: { ...s.bgPanel,
    heroes: s.bgPanel.heroes.map((h) => (h.board ? { ...h, hpText: '1+0' } : h)) } }))";

impl Smoke {
    /// LAYOUT-OVL-BG：见模块头。
    pub(in crate::smoke) async fn layout_ovl_bg(&self) -> R<Outcome> {
        let init = vec![frames_init(&self.repo, &[POOL_FRAME, BOARD_FRAME])?];
        let steps = self
            .with_wasm_overlay_opts(jobj! {}, init, false, async |tab: &Tab| {
                push_frame(tab, POOL_FRAME).await?;
                tab.wait_for("!!document.querySelector('#bg-panel .bg-env')", 5_000)
                    .await
                    .map_err(|e| format!("{e}（{POOL_FRAME} 场景没挂出战棋环境区）"))?;
                tab.eval(ENV_PUSH_JS).await?;
                raf_settle(tab, 300).await?;
                let mut steps = jobj! {};
                steps.set("env", tab.eval(ENV_MEASURE_JS).await?);
                steps.set("board", last_board_steps(tab).await?);
                steps.set("crash", strs(crash_logs(tab)));
                Ok(steps)
            })
            .await?;
        let bad = judge_env(&steps);
        Ok(outcome(
            bad.is_empty(),
            jobj! { "steps" => steps, "bad" => strs(bad) },
            "战棋环境区（真实池语义选帧 + 显式环境模型）：各行纵向单列、左缘对齐、上下不叠；部落条塞 6 个部落（正常口径）时换到第二行、6 枚都落在条内；\
             首个英雄组有真实非空阵容的语义帧：默认收起，指针停在英雄行上展开，悬停中推帧改血量（文字变了）仍展开，移开后立刻仍展开且组挂 linger、300 ms 后收起；\
             对手 MMR 一行超长英文折成多行（高 ≥ 2 行行高）、内容不被裁（scroll ≤ client）；饰品 chip 写较长英文名时按内容放宽、文字不被截（scrollWidth ≤ clientWidth）、不越出所在行；\
             页面无 panic / 未捕获异常",
        ))
    }
}

/// 推带阵容的帧，量五个时刻：未悬停、悬停、悬停中推帧、刚移开、移开 300 ms。
async fn last_board_steps(tab: &Tab) -> R<Value> {
    push_frame(tab, BOARD_FRAME).await?;
    tab.wait_for(
        "!!document.querySelector('#bg-panel .bg-hero-group')",
        5_000,
    )
    .await
    .map_err(|e| format!("{e}（{BOARD_FRAME} 场景没挂出带阵容的英雄组）"))?;
    raf_settle(tab, 200).await?;
    let mut out = jobj! {};
    out.set("idle", tab.eval(BOARD_STATE_JS).await?);
    let at = tab.eval(GROUP_AT_JS).await?;
    mouse(tab, "mouseMoved", at.prop("x").num(), at.prop("y").num(), 0).await?;
    raf_settle(tab, 100).await?;
    out.set("hover", tab.eval(BOARD_STATE_JS).await?);
    tab.eval(HP_PUSH_JS).await?;
    raf_settle(tab, 200).await?;
    out.set("pushed", tab.eval(BOARD_STATE_JS).await?);
    mouse(tab, "mouseMoved", 1.0, 1.0, 0).await?;
    out.set("left", tab.eval(BOARD_STATE_JS).await?);
    sleep(300).await;
    out.set("after", tab.eval(BOARD_STATE_JS).await?);
    Ok(out)
}

/// 战棋环境区：单列、部落换行全可见、MMR 折行不裁、饰品名不截；英雄组阵容的悬停 / 宽限 / 收起。
fn judge_env(steps: &Value) -> Vec<String> {
    let mut bad: Vec<String> = steps
        .prop("crash")
        .items()
        .iter()
        .map(|l| format!("页面报错：{}", l.to_compact()))
        .collect();
    let env = steps.prop("env");
    if env.prop("missing").truthy() {
        bad.push("战棋环境区没挂出".to_owned());
        return bad;
    }
    let rows = env.prop("rows").items();
    let left = rows.first().map(|r| r.prop("l").num()).unwrap_or_default();
    let stacked = rows
        .windows(2)
        .all(|w| w[1].prop("t").num() >= w[0].prop("b").num() - 0.5);
    if rows.len() < 3 || !stacked || rows.iter().any(|r| (r.prop("l").num() - left).abs() > 1.0) {
        bad.push(format!(
            "环境区应纵向单列、左缘对齐、上下不叠：{}",
            env.prop("rows").to_compact()
        ));
    }
    let tribes = env.prop("tribes");
    let chips = tribes.prop("chips").items();
    let row = tribes.prop("row");
    let mut tops: Vec<i64> = chips
        .iter()
        .map(|c| c.prop("t").num().round() as i64)
        .collect();
    tops.dedup();
    let inside = chips.iter().all(|c| {
        c.prop("b").num() <= row.prop("b").num() + 0.5
            && c.prop("r").num() <= row.prop("r").num() + 0.5
    });
    if chips.len() != 6 || tops.len() < 2 || !inside {
        bad.push(format!(
            "部落条塞 6 个部落应换到第二行、全部落在条内：{}",
            tribes.to_compact()
        ));
    }
    let mmr = env.prop("mmr");
    let mmr_numbers = [
        mmr.at(&["box", "h"]),
        mmr.at(&["box", "w"]),
        mmr.prop("lineH"),
        mmr.prop("sw"),
        mmr.prop("cw"),
        mmr.prop("sh"),
        mmr.prop("ch"),
    ];
    if mmr.is_nullish()
        || mmr_numbers
            .iter()
            .any(|v| !matches!(v.as_num().as_ref(), Some(n) if n.is_finite() && *n > 0.0))
        || !mmr.prop("text").js_string().contains("Opponent MMR 7,234")
        || env.prop("goldRows").num() != 0.0
        || mmr.prop("box").prop("h").num() < 2.0 * mmr.prop("lineH").num() - 0.5
        || mmr.prop("sw").num() > mmr.prop("cw").num() + 1.0
        || mmr.prop("sh").num() > mmr.prop("ch").num() + 1.0
    {
        bad.push(format!(
            "超长英文 MMR 行应折行、不被裁：{}",
            mmr.to_compact()
        ));
    }
    judge_board(&mut bad, steps.prop("board"));
    let t = env.prop("trinket");
    if t.is_nullish()
        || t.prop("sw").num() > t.prop("cw").num() + 1.0
        || t.prop("box").prop("r").num() > t.prop("row").prop("r").num() + 0.5
    {
        bad.push(format!(
            "较长英文饰品名应按内容放宽、不截成省略号、不越出所在行：{}",
            t.to_compact()
        ));
    }
    bad
}

/// 上次交手阵容：默认收起；悬停展开；悬停中推帧仍展开；刚移开在宽限里仍展开；300 ms 后收起。
fn judge_board(bad: &mut Vec<String>, b: &Value) {
    let open = |k: &str| {
        b.prop(k).prop("display").as_str() == Some("block") && b.prop(k).prop("h").num() > 0.0
    };
    let shut = |k: &str| b.prop(k).prop("display").as_str() == Some("none");
    if !shut("idle") {
        bad.push(format!(
            "英雄组阵容默认应收起：{}",
            b.prop("idle").to_compact()
        ));
    }
    if !open("hover") {
        bad.push(format!(
            "指针停在英雄行上应展开上次交手阵容：{}",
            b.prop("hover").to_compact()
        ));
    }
    if !open("pushed") || b.prop("pushed").prop("hp").as_str() != Some("1+0") {
        bad.push(format!(
            "悬停中推帧（行原位更新）不应收起阵容：{}",
            b.prop("pushed").to_compact()
        ));
    }
    if !open("left") || !b.prop("left").prop("linger").truthy() {
        bad.push(format!(
            "刚移开时应在 150 ms 宽限里仍展开、组挂 linger：{}",
            b.prop("left").to_compact()
        ));
    }
    if !shut("after") || b.prop("after").prop("linger").truthy() {
        bad.push(format!(
            "移开 300 ms 后阵容应收起：{}",
            b.prop("after").to_compact()
        ));
    }
}

/// 两行真实可见卡牌作 CSS 探针；逐次清理协同类，秘密行变体只验证样式选择器，不冒充业务激活。
fn synergy_prep_js(classes: &str, kind: &str) -> String {
    let secret = kind != "card";
    let known = kind == "known";
    format!(
        r"(() => {{
      const rows = [...document.querySelectorAll('#deck-panel .row[data-card-id]')].filter(r => r.getClientRects().length > 0);
      if (rows.length < 2) return {{ missing: true, rows: rows.length }};
      const [plain, syn] = rows;
      for (const row of [plain, syn]) {{
        row.classList.remove('synergy', 'synergy-src', 'secret-row', 'secret-known');
        row.classList.toggle('secret-row', {secret});
        row.classList.toggle('secret-known', {known});
      }}
      const probe = document.createElement('i'); probe.style.boxShadow = 'inset 2px 0 0 var(--hm-ok)'; plain.appendChild(probe);
      const knownFrame = getComputedStyle(probe).boxShadow; probe.remove();
      plain.dataset.lyProbe = 'plain'; syn.dataset.lyProbe = 'syn';
      syn.classList.add(...'{classes}'.split(' '));
      const at = el => {{ const r = el.getBoundingClientRect(); return {{x:r.left+r.width/2,y:r.top+r.height/2}}; }};
      return {{ plain: at(plain), syn: at(syn), classes: '{classes}', kind: '{kind}', knownFrame,
        plainIdle: getComputedStyle(plain).boxShadow, synIdle: getComputedStyle(syn).boxShadow }};
    }})()"
    )
}

/// 某一探针行此刻的描边与三档 class。
fn probe_shadow_js(tag: &str) -> String {
    format!(
        "(() => {{ const el = document.querySelector('[data-ly-probe={tag}]'); \
         return el ? {{ shadow: getComputedStyle(el).boxShadow, cls: el.className, hover: el.matches(':hover') }} : null; }})()"
    )
}

/// 切英文：词典与 `lang` / `settings.lang` 一起换（同宿主切语言后的整帧）。
const EN_PUSH_JS: &str = "window.__hmPush((s) => ({ ...s, lang: 'en-US', settings: { ...s.settings, lang: 'en-US' }, i18n: window.__HM_EN__ }))";

/// 图例文字弹层：宿主内容区宽、内层宽与滚动、内层所有文字的最右端。
const LEGEND_MEASURE_JS: &str = "(() => {
    const f = (v) => Math.round(v * 10) / 10;
    const host = document.getElementById('legend-pop');
    const inner = host && host.querySelector('.pop-text');
    if (!host || !inner) return { missing: true };
    const c = getComputedStyle(host);
    const hr = host.getBoundingClientRect();
    const padL = parseFloat(c.paddingLeft) + parseFloat(c.borderLeftWidth);
    const padR = parseFloat(c.paddingRight) + parseFloat(c.borderRightWidth);
    let maxR = 0;
    const walk = document.createTreeWalker(inner, NodeFilter.SHOW_TEXT);
    for (let n = walk.nextNode(); n; n = walk.nextNode()) {
      if (!n.textContent.trim()) continue;
      const r = document.createRange(); r.selectNodeContents(n);
      for (const x of r.getClientRects()) maxR = Math.max(maxR, x.right);
    }
    return { textMode: !host.hidden, title: (inner.textContent || '').slice(0, 40),
      contentW: f(hr.width - padL - padR), innerW: f(inner.getBoundingClientRect().width),
      innerSW: inner.scrollWidth, innerCW: inner.clientWidth, maxTextR: f(maxR), contentR: f(hr.right - padR) };
  })()";

impl Smoke {
    /// LAYOUT-OVL-TEXT：见模块头。
    pub(in crate::smoke) async fn layout_ovl_text(&self) -> R<Outcome> {
        let en = crate::smoke::scenarios::load_json(&self.repo, "locales/en-US.json")?;
        let init = vec![format!("window.__HM_EN__ = {};", en.to_compact())];
        let steps = self
            .with_wasm_overlay_opts(jobj! {}, init, false, async |tab: &Tab| {
                let mut steps = jobj! {};
                steps.set("synergy", synergy_steps(tab).await?);
                tab.eval(EN_PUSH_JS).await?;
                raf_settle(tab, 300).await?;
                tab.click("#deck-panel .panel-tools [data-tool=\"legend\"]", true)
                    .await?;
                tab.wait_for(
                    "!!document.querySelector('#legend-pop:not([hidden])')",
                    3_000,
                )
                .await
                .map_err(|e| format!("{e}（图例弹层没打开）"))?;
                raf_settle(tab, 200).await?;
                steps.set("legend", tab.eval(LEGEND_MEASURE_JS).await?);
                steps.set("crash", strs(crash_logs(tab)));
                Ok(steps)
            })
            .await?;
        let mut bad: Vec<String> = steps
            .prop("crash")
            .items()
            .iter()
            .map(|l| format!("页面报错：{}", l.to_compact()))
            .collect();
        judge_synergy(&mut bad, steps.prop("synergy"));
        judge_legend(&mut bad, steps.prop("legend"));
        Ok(outcome(
            bad.is_empty(),
            jobj! { "steps" => steps, "bad" => strs(bad) },
            "三类协同分别单独和叠加注入卡牌行 / 秘密行样式探针：悬停不覆盖协同描边，来源态 2px、锁定态带外发光；\
             第一行（普通行）指针停住时 box-shadow 与静止时不同（悬停描边照常）；\
             切英文后打开工具条图例：#legend-pop 已显示，内层 .pop-text 宽 ≤ 宿主内容区宽、自身不横向滚动、所有文字最右端 ≤ 宿主内容区右缘；\
             页面无 panic / 未捕获异常",
        ))
    }
}

/// 每个协同状态分别量 idle / hover，并测无协同的普通行对照；最后还原探针类。
async fn synergy_steps(tab: &Tab) -> R<Value> {
    let mut cases = Vec::new();
    for kind in ["card", "secret", "known"] {
        for classes in ["synergy", "synergy-src", "synergy synergy-src"] {
            mouse(tab, "mouseMoved", 1.0, 1.0, 0).await?;
            let prep = tab.eval(&synergy_prep_js(classes, kind)).await?;
            if prep.prop("missing").truthy() {
                cases.push(prep);
                continue;
            }
            let mut out = prep.clone();
            mouse(
                tab,
                "mouseMoved",
                prep.at(&["syn", "x"]).num(),
                prep.at(&["syn", "y"]).num(),
                0,
            )
            .await?;
            raf_settle(tab, 0).await?;
            out.set("synHover", tab.eval(&probe_shadow_js("syn")).await?);
            mouse(
                tab,
                "mouseMoved",
                prep.at(&["plain", "x"]).num(),
                prep.at(&["plain", "y"]).num(),
                0,
            )
            .await?;
            raf_settle(tab, 0).await?;
            out.set("plainHover", tab.eval(&probe_shadow_js("plain")).await?);
            cases.push(out);
        }
    }
    mouse(tab, "mouseMoved", 1.0, 1.0, 0).await?;
    tab.eval("document.querySelectorAll('[data-ly-probe]').forEach(el => { el.classList.remove('synergy', 'synergy-src', 'secret-row', 'secret-known'); delete el.dataset.lyProbe; })").await?;
    Ok(Value::Array(cases))
}

/// 三类的孤立与叠加状态都不能被 hover 覆盖；锁定态另核外发光，来源态核 2px 内框。
fn judge_synergy(bad: &mut Vec<String>, cases: &Value) {
    if cases.items().len() != 9 {
        bad.push("协同 CSS 状态未量齐 9 项".to_owned());
    }
    for s in cases.items() {
        let classes = s.prop("classes").as_str().unwrap_or_default();
        let idle = s.prop("synIdle").as_str().unwrap_or_default();
        let hover = s.prop("synHover");
        let has_classes = classes.split_whitespace().all(|c| {
            hover
                .prop("cls")
                .js_string()
                .split_whitespace()
                .any(|x| x == c)
        });
        let expected_width = if classes.contains("synergy-src") {
            "0px 0px 0px 2px inset"
        } else {
            "0px 0px 0px 1px inset"
        };
        if s.prop("missing").truthy()
            || classes.is_empty()
            || !has_classes
            || !hover.prop("hover").truthy()
            || hover.prop("shadow").as_str() != Some(idle)
            || !idle.contains(expected_width)
        {
            bad.push(format!(
                "协同状态 {classes} 不应被悬停描边覆盖：{}",
                s.to_compact()
            ));
        }
        let plain_style_ok = if s.prop("kind").as_str() == Some("known") {
            s.prop("plainIdle").same(s.prop("knownFrame"))
                && s.prop("plainHover")
                    .prop("shadow")
                    .same(s.prop("knownFrame"))
        } else {
            !s.prop("plainHover")
                .prop("shadow")
                .same(s.prop("plainIdle"))
        };
        if !s.prop("plainHover").prop("hover").truthy() || !plain_style_ok {
            bad.push(format!(
                "无协同对照行的悬停样式不符（已确认奥秘应保留绿色左框）：{}",
                s.to_compact()
            ));
        }
    }
}

/// 英文图例：文字模式、内层不宽于宿主内容区、不横向滚动、文字末尾不被裁。
fn judge_legend(bad: &mut Vec<String>, l: &Value) {
    if l.prop("missing").truthy() || !l.prop("textMode").truthy() {
        bad.push(format!("图例文字弹层没挂出：{}", l.to_compact()));
        return;
    }
    if l.prop("innerW").num() > l.prop("contentW").num() + 0.5
        || l.prop("innerSW").num() > l.prop("innerCW").num() + 1.0
        || l.prop("maxTextR").num() > l.prop("contentR").num() + 0.5
    {
        bad.push(format!(
            "英文图例弹层的内层不得宽于宿主、文字末尾不得被裁：{}",
            l.to_compact()
        ));
    }
}

/// 最小档的两项用户设置（`settings_rules` 的下限）：缩放倍率 0.7、字号倍率 0.85。
const MIN_SCALE_PUSH_JS: &str =
    "window.__hmPush((s) => ({ ...s, settings: { ...s.settings, overlayScale: 0.7, overlayFontScale: 0.85 } }))";

/// 可见面板里直接带文字的元素：屏上字号 = 计算字号 × 所在面板的缩放（面板矩形宽 / 布局宽；小元素的整数 offsetWidth
/// 误差太大，按面板量），按从小到大取最小几处，另记三个缩放变量。
const FONT_FLOOR_JS: &str = "(() => {
    const rs = getComputedStyle(document.documentElement);
    const els = [...document.querySelectorAll('.panel *')].filter((el) => el instanceof HTMLElement && el.offsetWidth > 0
      && el.getClientRects().length > 0 && [...el.childNodes].some((n) => n.nodeType === 3 && n.textContent.trim()));
    const out = els.map((el) => {
      const panel = el.closest('.panel');
      const k = panel.getBoundingClientRect().width / panel.offsetWidth;
      return { px: Math.round(parseFloat(getComputedStyle(el).fontSize) * k * 100) / 100, cls: el.className || el.tagName,
        text: el.textContent.trim().slice(0, 16) };
    }).sort((a, b) => a.px - b.px);
    return { page: location.pathname, overlay: !!document.getElementById('deck-panel'), vw: innerWidth, vh: innerHeight, n: out.length, min: out.slice(0, 8), lang: rs.getPropertyValue('--hm-lang').trim() || document.documentElement.lang,
      scale: rs.getPropertyValue('--overlay-scale').trim(), user: rs.getPropertyValue('--overlay-user-scale').trim(),
      font: rs.getPropertyValue('--overlay-font-scale').trim() };
  })()";

impl Smoke {
    /// LAYOUT-OVL-SKIN：最小档字号下限在回放页上量，皮肤 / 缩放那段见 [`Smoke::skin_steps`]。
    pub(in crate::smoke) async fn layout_ovl_skin(&self) -> R<Outcome> {
        let en = crate::smoke::scenarios::load_json(&self.repo, "locales/en-US.json")?;
        let init = vec![format!("window.__HM_EN__ = {};", en.to_compact())];
        let steps = self
            .with_wasm_overlay_opts(jobj! {}, init, false, async |tab: &Tab| {
                let mut steps = jobj! {};
                resize(tab, 1280, 720).await?;
                tab.eval(MIN_SCALE_PUSH_JS).await?;
                raf_settle(tab, 400).await?;
                steps.set("zh", tab.eval(FONT_FLOOR_JS).await?);
                tab.eval(EN_PUSH_JS).await?;
                raf_settle(tab, 400).await?;
                steps.set("en", tab.eval(FONT_FLOOR_JS).await?);
                steps.set("crash", strs(crash_logs(tab)));
                Ok(steps)
            })
            .await?;
        let mut bad: Vec<String> = steps
            .prop("crash")
            .items()
            .iter()
            .map(|l| format!("页面报错：{}", l.to_compact()))
            .collect();
        judge_font_floor(&mut bad, steps.prop("zh"), 12.0, "zh-CN");
        judge_font_floor(&mut bad, steps.prop("en"), 11.0, "en-US");
        let skin = self.skin_steps().await?;
        judge_skin(&mut bad, &skin);
        Ok(outcome(
            bad.is_empty(),
            jobj! { "steps" => steps, "skin" => skin, "bad" => strs(bad) },
            "视口 1280×720（自动基准夹到 0.8）、用户缩放倍率 0.7、字号倍率 0.85：可见面板里直接带文字的元素，屏上字号（计算字号 × 祖先缩放）\
             中文界面都 ≥ 12px、切英文后都 ≥ 11px；页面无 panic / 未捕获异常；\
             ovl-constructed：字号倍率 1 → 1.3 时奥秘候选浮窗字号 ×1.3，视口高 1080 → 1620（自动基准 1.5）时只再 ×1.5，用户倍率 1.2 时 ×1.2；\
             三档（1080 / 1620 / 用户倍率 1.2）卡组面板屏上高 ≤ 82vh、底边不越出视口，摘掉内联上限后样式表算出的 max-height × 缩放 = 82vh（±1px）；\
             不透明度 0.4（< 0.7）时窗壳 data-halo=on、卡组面板文字 text-shadow 非 none、卡牌行底色 alpha 低于默认不透明度时；\
             --hm-row-bg / --hm-row-bg-hover 两枚探针的 alpha 同样随不透明度降、根节点写主题实心行底 --hm-design-row-bg 后两者都等于它；\
             html[data-tile-tone=light]（面板面浅色）时卡组面板文字光晕为亮色（含 255, 255, 255）；开主播模式（常驻）后遮罩文字 text-shadow 为 none",
        ))
    }
}

/// 最小档字号：最小一处的屏上字号不低于语言下限（留 0.05px 舍入）。
fn judge_font_floor(bad: &mut Vec<String>, r: &Value, floor: f64, lang: &str) {
    let setting = |key: &str, expected: f64| {
        r.prop(key)
            .as_str()
            .and_then(|s| s.parse::<f64>().ok())
            .is_some_and(|n| n.is_finite() && (n - expected).abs() < 0.001)
    };
    if !r.prop("overlay").truthy()
        || !r.prop("page").js_string().ends_with("overlay.html")
        || r.prop("vw").num() != 1280.0
        || r.prop("vh").num() != 720.0
        || r.prop("lang").as_str() != Some(lang)
        || !setting("scale", 0.56)
        || (r.prop("scale").num() / r.prop("user").num() - 0.8).abs() > 0.001
        || !setting("user", 0.7)
        || !setting("font", 0.85)
    {
        bad.push(format!("{lang}最小档页面或设置未生效：{}", r.to_compact()));
        return;
    }
    let min = r.prop("min").items();
    if r.prop("n").num() < 10.0 || min.is_empty() {
        bad.push(format!(
            "{lang}最小档：面板里可量的文字太少：{}",
            r.to_compact()
        ));
        return;
    }
    let low: Vec<&Value> = min
        .iter()
        .filter(|m| !m.prop("px").num().is_finite() || m.prop("px").num() < floor - 0.05)
        .collect();
    if !low.is_empty() {
        bad.push(format!(
            "{lang}最小档有文字低于 {floor}px：{}（缩放 {} / 用户 {} / 字号 {}）",
            Value::Array(low.into_iter().cloned().collect()).to_compact(),
            r.prop("scale").to_compact(),
            r.prop("user").to_compact(),
            r.prop("font").to_compact()
        ));
    }
}

/// 页内改设置（替身 `set_setting` 合进状态并推帧；`skin*` / `overlayOpacity` 另重算皮肤 VM）。
fn set_setting_js(patch: &str) -> String {
    format!("window.__TAURI__.core.invoke('set_setting', {{ patch: {patch} }}).then(() => true)")
}

/// 皮肤 / 缩放的一次量取：根节点光晕与缩放变量、奥秘候选浮窗字号、卡组面板的屏上高 / 底边与文字光晕、第一枚卡组行的底色、
/// 主播遮罩的文字光晕。运行时的高度上限由布局层按面板顶端写进内联样式（`overlay_panel_auto_max_height`），
/// `deckCssMax` 同步摘掉内联值量样式表兜底的上限，量完放回。
const SKIN_MEASURE_JS: &str = "(() => {
    const rs = getComputedStyle(document.documentElement);
    const deck = document.getElementById('deck-panel');
    const row = deck && [...deck.querySelectorAll('.row[data-card-id]')].find((r) => r.getClientRects().length > 0);
    const sc = document.getElementById('secret-cands');
    const mask = [...document.querySelectorAll('.streamer-mask')].find((m) => m.getClientRects().length > 0);
    const cssMax = (el) => {
      const prev = el.style.getPropertyValue('max-height');
      const pri = el.style.getPropertyPriority('max-height');
      el.style.removeProperty('max-height');
      const v = parseFloat(getComputedStyle(el).maxHeight);
      if (prev) el.style.setProperty('max-height', prev, pri);
      return v;
    };
    return { halo: document.documentElement.getAttribute('data-halo'), base: document.documentElement.getAttribute('data-base'),
      scale: rs.getPropertyValue('--overlay-scale').trim(), panelAlpha: rs.getPropertyValue('--panel-alpha').trim(),
      vh: innerHeight, secretFs: sc && sc.getClientRects().length > 0 ? parseFloat(getComputedStyle(sc).fontSize) : null,
      deckH: deck ? Math.round(deck.getBoundingClientRect().height * 10) / 10 : null,
      deckBottom: deck ? Math.round(deck.getBoundingClientRect().bottom * 10) / 10 : null, deckCssMax: deck ? cssMax(deck) : null,
      deckShadow: deck ? getComputedStyle(deck).textShadow : null, rowBg: row ? getComputedStyle(row).backgroundColor : null,
      maskShadow: mask ? getComputedStyle(mask).textShadow : null };
  })()";

/// 卡牌行底两档 token 的计算值：挂两枚探针取 `var(--hm-row-bg)` / `var(--hm-row-bg-hover)`；再在根节点临时写一份主题实心行底
/// `--hm-design-row-bg`（皮肤 VM 的设计变量同样写在根节点内联）重量一次，量完摘掉。
const ROW_BG_PROBE_JS: &str = "(() => {
    const root = document.documentElement;
    const probe = (v) => {
      const el = document.createElement('div');
      el.style.backgroundColor = `var(${v})`;
      document.body.appendChild(el);
      const c = getComputedStyle(el).backgroundColor;
      el.remove();
      return c;
    };
    const read = () => ({ row: probe('--hm-row-bg'), hover: probe('--hm-row-bg-hover') });
    const own = read();
    const prev = root.style.getPropertyValue('--hm-design-row-bg');
    root.style.setProperty('--hm-design-row-bg', 'rgb(10, 20, 30)');
    const design = read();
    if (prev) root.style.setProperty('--hm-design-row-bg', prev); else root.style.removeProperty('--hm-design-row-bg');
    return { ...own, design };
  })()";

/// 面板面浅色时的光晕：皮肤注入把 VM 的 `tileTone` 写成 `html[data-tile-tone]`（W-O6 用象牙 VM 实测这一步），
/// 这里在光晕已开时直接置成 light、同步量卡组面板文字的计算光晕，量完复原。
const LIGHT_TILE_JS: &str = "(() => {
    const root = document.documentElement;
    const prev = root.getAttribute('data-tile-tone');
    root.setAttribute('data-tile-tone', 'light');
    const deck = document.getElementById('deck-panel');
    const probe = document.createElement('i');
    probe.style.backgroundColor = 'var(--hm-pool-surface)';
    root.appendChild(probe);
    const poolBg = getComputedStyle(probe).backgroundColor;
    probe.remove();
    const r = { halo: root.getAttribute('data-halo'), tone: root.getAttribute('data-tile-tone'),
      deckShadow: deck ? getComputedStyle(deck).textShadow : null, poolBg };
    if (prev === null) root.removeAttribute('data-tile-tone'); else root.setAttribute('data-tile-tone', prev);
    return r;
  })()";

impl Smoke {
    /// LAYOUT-OVL-SKIN 的第二段：起 `ovl-constructed`（带奥秘候选浮窗），经替身 `set_setting` 逐项改设置。全页
    /// backdrop-filter 为 none 在 LAYOUT-OVL-PANEL 量。
    async fn skin_steps(&self) -> R<Value> {
        let opts = OpenOpts {
            page_overlay: true,
            ..OpenOpts::main(1920, 1080, "zh-CN")
        };
        self.with_page("ovl-constructed", opts, async |tab: &Tab| {
            tab.wait_for(
                "document.documentElement.hasAttribute('data-overlay-ready')",
                10_000,
            )
            .await?;
            tab.settle(400).await?;
            let mut out = jobj! {};
            out.set("base", tab.eval(SKIN_MEASURE_JS).await?);
            out.set("rowBase", tab.eval(ROW_BG_PROBE_JS).await?);
            tab.eval(&set_setting_js("{ overlayFontScale: 1.3 }"))
                .await?;
            raf_settle(tab, 300).await?;
            out.set("font13", tab.eval(SKIN_MEASURE_JS).await?);
            resize(tab, 1920, 1620).await?;
            raf_settle(tab, 400).await?;
            out.set("tall", tab.eval(SKIN_MEASURE_JS).await?);
            resize(tab, 1920, 1080).await?;
            tab.eval(&set_setting_js(
                "{ overlayFontScale: 1, overlayScale: 1.2 }",
            ))
            .await?;
            raf_settle(tab, 300).await?;
            out.set("user12", tab.eval(SKIN_MEASURE_JS).await?);
            tab.eval(&set_setting_js("{ overlayScale: 1, overlayOpacity: 0.4 }"))
                .await?;
            raf_settle(tab, 400).await?;
            out.set("thin", tab.eval(SKIN_MEASURE_JS).await?);
            out.set("rowThin", tab.eval(ROW_BG_PROBE_JS).await?);
            out.set("light", tab.eval(LIGHT_TILE_JS).await?);
            tab.eval(&set_setting_js(
                "{ streamerMode: true, streamerMaskAlways: true }",
            ))
            .await?;
            raf_settle(tab, 300).await?;
            out.set("streamer", tab.eval(SKIN_MEASURE_JS).await?);
            Ok(out)
        })
        .await
    }
}

/// 卡牌行底色的 alpha（`rgb()` 记 1）。
fn rgba_alpha(c: &Value) -> Option<f64> {
    let s = c.as_str()?;
    let inner = s.split_once('(')?.1.trim_end_matches(')');
    let parts: Vec<&str> = inner.split([',', '/']).map(str::trim).collect();
    match parts.len() {
        3 => Some(1.0),
        4 => parts[3].parse().ok(),
        _ => None,
    }
}

/// 奥秘候选字号随字号倍率 ×1.3、随自动基准只 ×1.5、随用户倍率 ×1.2；面板高度上限换算到屏上恒为 82vh；不透明度 0.4 挂光晕、面板吃光晕、
/// 行底（含悬停档）变透、主题实心行底不变；面板面浅色时换亮晕；主播遮罩不吃光晕。
fn judge_skin(bad: &mut Vec<String>, s: &Value) {
    let fs = |k: &str| s.prop(k).prop("secretFs").num();
    let near = |a: f64, b: f64| (a - b).abs() <= b * 0.03;
    if !(fs("base") > 0.0 && near(fs("font13"), fs("base") * 1.3)) {
        bad.push(format!(
            "奥秘候选字号应随字号倍率 1.3 放大：{} → {}",
            fs("base"),
            fs("font13")
        ));
    }
    if !near(fs("tall"), fs("font13") * 1.5) {
        bad.push(format!(
            "视口高 1620（自动基准 1.5）时奥秘候选只应再 ×1.5、不二次放大：{} → {}",
            fs("font13"),
            fs("tall")
        ));
    }
    if !near(fs("user12"), fs("base") * 1.2) {
        bad.push(format!(
            "用户倍率 1.2 时奥秘候选字号应 ×1.2：{} → {}",
            fs("base"),
            fs("user12")
        ));
    }
    for k in ["base", "tall", "user12"] {
        let r = s.prop(k);
        let (vh, scale) = (
            r.prop("vh").num(),
            r.prop("scale").js_string().parse::<f64>().unwrap_or(0.0),
        );
        let css_cap = r.prop("deckCssMax").num() * scale;
        if r.prop("deckH").num() > 0.82 * vh + 1.0 || r.prop("deckBottom").num() > vh + 1.0 {
            bad.push(format!(
                "卡组面板屏上高应 ≤ 82vh（{:.1}px）、底边不越出视口：{}",
                0.82 * vh,
                r.to_compact()
            ));
        }
        if (css_cap - 0.82 * vh).abs() > 1.0 {
            bad.push(format!("样式表兜底的面板高度上限按缩放前坐标写，屏上应为 82vh（{:.1}px），实为 {css_cap:.1}px：{}", 0.82 * vh, r.to_compact()));
        }
    }
    if s.prop("tall").prop("scale").as_str() != Some("1.5") {
        bad.push(format!(
            "视口 1920×1620 的自动基准应为 1.5：{}",
            s.prop("tall").to_compact()
        ));
    }
    let thin = s.prop("thin");
    let base_a = rgba_alpha(s.prop("base").prop("rowBg")).unwrap_or(0.0);
    let thin_a = rgba_alpha(thin.prop("rowBg")).unwrap_or(1.0);
    if thin.prop("halo").as_str() != Some("on")
        || thin.prop("deckShadow").as_str().unwrap_or("none") == "none"
        || thin_a >= base_a
    {
        bad.push(format!(
            "不透明度 0.4 时应挂光晕、面板文字吃光晕、卡牌行底变透：行底 alpha {base_a} → {thin_a}，{}",
            thin.to_compact()
        ));
    }
    let (rb, rt) = (s.prop("rowBase"), s.prop("rowThin"));
    for k in ["row", "hover"] {
        let (a, b) = (
            rgba_alpha(rb.prop(k)).unwrap_or(0.0),
            rgba_alpha(rt.prop(k)).unwrap_or(1.0),
        );
        if b >= a {
            bad.push(format!(
                "主题没指定行底时 --hm-{k} 行底应随不透明度变透：alpha {a} → {b}"
            ));
        }
        if rt.prop("design").prop(k).as_str() != Some("rgb(10, 20, 30)") {
            bad.push(format!(
                "主题指定实心行底时 {k} 应直接用它、不随不透明度变：{}",
                rt.to_compact()
            ));
        }
    }
    let light = s.prop("light");
    let light_pool_ok = light
        .prop("poolBg")
        .as_str()
        .and_then(|raw| raw.split_once('('))
        .and_then(|(_, rest)| rest.split([',', '/']).next())
        .and_then(|r| r.trim().parse::<f64>().ok())
        .is_some_and(|r| r >= 220.0);
    if light.prop("halo").as_str() != Some("on")
        || !light
            .prop("deckShadow")
            .as_str()
            .unwrap_or_default()
            .contains("255, 255, 255")
        || !light_pool_ok
    {
        bad.push(format!(
            "面板面浅色（data-tile-tone=light）时光晕应换成亮晕且 --hm-pool-surface 为浅色底：{}",
            light.to_compact()
        ));
    }
    let streamer = s.prop("streamer");
    if streamer.prop("halo").as_str() != Some("on")
        || streamer.prop("maskShadow").as_str() != Some("none")
    {
        bad.push(format!(
            "光晕开着时主播遮罩里的文字不吃光晕：{}",
            streamer.to_compact()
        ));
    }
}

/// 三选一帧：三张父卡（第一张推荐、第三张样本量为 120）、三格都出格头行、舞台带注记，列表面板留空；顺带开三选一舞台、关留牌舞台（两者同
/// 居中）、解锁穿透。
const ARENA_PUSH_JS: &str = "(() => {
    const stat = (label, value, tone) => ({ label: { raw: label }, value, ...(tone ? { tone } : {}) });
    const card = (cardId, recommended, sample) => ({ cardId, recommended, tip: { raw: cardId }, sample: { key: 'meta.sampleN', vars: { n: { raw: sample } } },
      stats: [stat('抽到影响', '+1.25', 'impact-pos'), stat('对套牌影响', '-0.40', 'impact-neg'), stat('选取率', '41.0%'),
        stat('6+ 胜选取率', '38.2%')] });
    window.__hmPush((s) => ({ ...s,
      settings: { ...s.settings, clickThroughLocked: false },
      overlay: { ...s.overlay, panels: { ...s.overlay.panels, mulliganStage: false, arenaStage: true } },
      arenaDraft: {
        stage: { kind: 'offer', withHead: true, note: { raw: '统计模式：最近 7 天 · 样本口径：全部分段' },
          cards: [card('CS2_029', true, '2.4k'), card('CS2_032', false, '980'), card('EX1_279', false, '120')] },
        list: { kind: 'offer', rows: [] } } }));
    return true;
  })()";

/// 三选一舞台的一次量取：舞台空白处命中与计算样式；拖柄中心命中、最后一次穿透载荷里有没有拖柄 / 整块舞台的矩形；
/// 评分区的对齐、注记的横跨与配色（探针解出 `--hm-stage-bg` / `--hm-text-2`）、格头行数；推荐胶囊的计算样式与内容高。
const ARENA_PROBE_JS: &str = "(() => {
    const cs = (el) => getComputedStyle(el);
    const tone = (host, prop, v) => { const i = document.createElement('i'); i.style[prop] = `var(${v})`; host.appendChild(i);
      const c = cs(i)[prop]; i.remove(); return c; };
    const stage = document.getElementById('arena-draft-stage');
    const opts = document.getElementById('arena-draft-options');
    if (!stage || !opts || stage.classList.contains('hidden') || !stage.getClientRects().length) return { shown: false };
    const handle = document.getElementById('arena-draft-handle');
    const widgets = [...opts.querySelectorAll('.arena-draft-card-widget')];
    const note = opts.querySelector('.arena-draft-note');
    const badges = [...opts.querySelectorAll('.arena-draft-card-badge')];
    const key = (r) => [Math.round(r.left), Math.round(r.top), Math.round(r.width), Math.round(r.height)].join(',');
    const inside = (q, x, y) => x >= q.left && x <= q.right && y >= q.top && y <= q.bottom;
    const r = stage.getBoundingClientRect();
    const solid = [...widgets, note, handle].filter(Boolean).map((el) => el.getBoundingClientRect());
    const pts = [];
    for (let i = 1; i < 10; i += 1) for (let j = 1; j < 4; j += 1) pts.push([r.left + (r.width * i) / 10, r.top + (r.height * j) / 4]);
    const free = pts.filter(([x, y]) => !solid.some((q) => inside(q, x, y)));
    const caught = free.filter(([x, y]) => { const el = document.elementFromPoint(x, y); return !!el && stage.contains(el); });
    const hr = handle ? handle.getBoundingClientRect() : null;
    const hit = hr && hr.width > 0 ? document.elementFromPoint(hr.left + hr.width / 2, hr.top + hr.height / 2) : null;
    const calls = (window.__HM_CALLS__ || []).filter((c) => c.cmd === 'overlay_set_ignore');
    const p = calls.length ? (calls[calls.length - 1].args || {}).payload || {} : {};
    const sent = Array.isArray(p.rects) ? p.rects.map((q) => [q.x, q.y, q.w, q.h].join(',')) : [];
    const wl = widgets.map((w) => w.getBoundingClientRect());
    const nr = note ? note.getBoundingClientRect() : null;
    const b = badges[0];
    const bs = b ? cs(b) : null;
    const faded = widgets.flatMap((w) => [w, ...w.querySelectorAll('.arena-draft-card-stats, .arena-draft-stat, .value')])
      .filter((el) => cs(el).opacity !== '1' || cs(el).filter !== 'none').length;
    const lowHead = widgets[2] ? widgets[2].querySelector('.arena-draft-card-head') : null;
    return { shown: true, vh: innerHeight,
      stage: { free: free.length, caught: caught.length, pe: cs(stage).pointerEvents, transform: cs(stage).transform,
        maxWidth: cs(stage).maxWidth },
      handle: { grabs: !!hit && !!handle && handle.contains(hit), sent: !!hr && sent.includes(key(hr)), stageSent: sent.includes(key(r)),
        ignore: p.ignore ?? null, rects: sent.length },
      align: cs(opts).alignContent, widgets: widgets.length, heads: opts.querySelectorAll('.arena-draft-card-head').length,
      faded, lowHead: lowHead ? lowHead.textContent : null,
      note: nr && wl.length ? { l: nr.left, r: nr.right, cl: Math.min(...wl.map((q) => q.left)), cr: Math.max(...wl.map((q) => q.right)),
        below: nr.top >= Math.max(...wl.map((q) => q.bottom)) - 1, bg: cs(note).backgroundColor, color: cs(note).color,
        wantBg: tone(opts, 'backgroundColor', '--hm-stage-bg'), wantColor: tone(opts, 'color', '--hm-text-2') } : null,
      badges: badges.length,
      badge: b ? { best: !!b.closest('.arena-offer-best'), pos: bs.position, top: parseFloat(bs.top), fs: parseFloat(bs.fontSize),
        pt: parseFloat(bs.paddingTop), pb: parseFloat(bs.paddingBottom), pl: parseFloat(bs.paddingLeft), ch: b.clientHeight,
        sh: b.scrollHeight } : null };
  })()";

/// 整页伪元素的 content 里有没有中文（英文界面下仍显示中文 = 写死在样式里、没走词典）。
const PSEUDO_CJK_JS: &str = "(() => {
    const cjk = /[\\u4e00-\\u9fff]/;
    const els = [...document.querySelectorAll('body *')];
    const hits = [];
    for (const el of els) for (const pseudo of ['::before', '::after']) {
      const c = getComputedStyle(el, pseudo).content;
      if (c && c !== 'none' && c !== 'normal' && cjk.test(c)) hits.push(`${el.id || el.className}${pseudo} ${c}`);
    }
    return { n: els.length, lang: document.documentElement.lang, hits: hits.slice(0, 8) };
  })()";

impl Smoke {
    /// LAYOUT-OVL-ARENA：见模块头。拖柄拖动落盘 `overlayPosArena` 由 OVERLAY-ARENA-RESET 的真拖动守；
    /// 格头文案复用宿主 meta.sampleN 词条，低样本只显示数量；这里量格子不降透明、不变灰。
    pub(in crate::smoke) async fn layout_ovl_arena(&self) -> R<Outcome> {
        let en = crate::smoke::scenarios::load_json(&self.repo, "locales/en-US.json")?;
        let init = vec![format!("window.__HM_EN__ = {};", en.to_compact())];
        let steps = self
            .with_wasm_overlay_opts(jobj! {}, init, false, async |tab: &Tab| {
                let mut steps = jobj! {};
                steps.set(
                    "mullHeads",
                    tab.eval(
                        "document.querySelectorAll('#mulligan-options .mulligan-card-head').length",
                    )
                    .await?,
                );
                tab.eval(ARENA_PUSH_JS).await?;
                raf_settle(tab, 400).await?;
                sleep(300).await;
                steps.set("hd", tab.eval(ARENA_PROBE_JS).await?);
                resize(tab, 3840, 2160).await?;
                raf_settle(tab, 400).await?;
                steps.set("uhd", tab.eval(ARENA_PROBE_JS).await?);
                resize(tab, 1920, 1080).await?;
                tab.eval(EN_PUSH_JS).await?;
                raf_settle(tab, 400).await?;
                steps.set("pseudo", tab.eval(PSEUDO_CJK_JS).await?);
                steps.set("crash", strs(crash_logs(tab)));
                Ok(steps)
            })
            .await?;
        let mut bad: Vec<String> = steps
            .prop("crash")
            .items()
            .iter()
            .map(|l| format!("页面报错：{}", l.to_compact()))
            .collect();
        judge_arena(&mut bad, &steps);
        Ok(outcome(
            bad.is_empty(),
            jobj! { "steps" => steps, "bad" => strs(bad) },
            "明确 synthetic 评分就绪的留牌模型格有 .mulligan-card-head；推三选一帧（三张父卡、第一张推荐、带注记）后：舞台空白处 elementFromPoint 都穿透、\
             pointer-events none、transform / max-width 都是 none；拖柄中心命中拖柄、最后一次 overlay_set_ignore 载荷含拖柄矩形且不含整块舞台；\
             #arena-draft-options align-content start、三格都有 .arena-draft-card-head，低样本格头行显示样本量 120且三格的格 / 统计格 / 数值计算 opacity 都是 1、filter 都是 none；注记在三格之下、中心 = 三格外缘中点（±1.5px）、\
             背景 = --hm-stage-bg、字色 = --hm-text-2（压在游戏画面上）；只有一枚「推荐」胶囊且在推荐格里，绝对定位、top = -0.8vh（±0.5px）；\
             1920×1080 与 3840×2160 两档胶囊字号 ≥ 12px 且 4K 更大、上内距 = max(3px, 0.278vh)、左内距 = max(12px, 1.111vh)（±0.3px）、\
             内容高 ≥ 字号 + 上下内距且 scrollHeight ≤ clientHeight + 1；切英文后整页 ::before / ::after 的 content 无中文；无 panic",
        ))
    }
}

fn judge_arena(bad: &mut Vec<String>, s: &Value) {
    if s.prop("mullHeads").num() < 1.0 {
        bad.push(format!(
            "留牌格没有格头行：{}",
            s.prop("mullHeads").to_compact()
        ));
    }
    let hd = s.prop("hd");
    if !hd.prop("shown").truthy() || hd.prop("widgets").num() != 3.0 {
        bad.push(format!(
            "三选一舞台没挂出三张父卡（场景不成立）：{}",
            hd.to_compact()
        ));
        return;
    }
    let st = hd.prop("stage");
    if st.prop("free").num() < 3.0
        || st.prop("caught").num() > 0.0
        || st.prop("pe").as_str() != Some("none")
        || st.prop("transform").as_str() != Some("none")
        || st.prop("maxWidth").as_str() != Some("none")
    {
        bad.push(format!(
            "三选一舞台空白处应穿透、不夹宽、不整体 transform：{}",
            st.to_compact()
        ));
    }
    let h = hd.prop("handle");
    if !h.prop("grabs").truthy() || !h.prop("sent").truthy() || h.prop("stageSent").truthy() {
        bad.push(format!(
            "拖柄应接指针并进穿透载荷（整块舞台不进）：{}",
            h.to_compact()
        ));
    }
    if hd.prop("align").as_str() != Some("start") || hd.prop("heads").num() != 3.0 {
        bad.push(format!(
            "评分区应顶对齐、三格都有格头行：align-content {}，格头行 {}",
            hd.prop("align").to_compact(),
            hd.prop("heads").to_compact()
        ));
    }
    if hd.prop("faded").num() != 0.0
        || !hd.prop("lowHead").js_string().contains("120")
        || hd.prop("lowHead").js_string().contains('○')
    {
        bad.push(format!(
            "样本量 120 写在格头行且不带低样本标记，格与数值不降透明、不变灰：降透明 / 变灰 {} 处，低样本格头行 {}",
            hd.prop("faded").to_compact(),
            hd.prop("lowHead").to_compact()
        ));
    }
    let n = hd.prop("note");
    // 注记按内容收窄、在横跨整行的格子区域里居中：中心对齐三格外缘的中点（只占第一列时中心落在第一列中点）
    let spans =
        ((n.prop("l").num() + n.prop("r").num()) - (n.prop("cl").num() + n.prop("cr").num())).abs()
            <= 3.0;
    if n.is_nullish()
        || !spans
        || !n.prop("below").truthy()
        || !n.prop("bg").same(n.prop("wantBg"))
        || !n.prop("color").same(n.prop("wantColor"))
    {
        bad.push(format!(
            "注记应在三格之下、横跨三格居中、垫舞台深底、用二级字：{}",
            n.to_compact()
        ));
    }
    if hd.prop("badges").num() != 1.0 || !hd.prop("badge").prop("best").truthy() {
        bad.push(format!(
            "应只有一枚「推荐」胶囊且落在推荐格里：{}",
            hd.to_compact()
        ));
    }
    for k in ["hd", "uhd"] {
        let r = s.prop(k);
        let (vh, b) = (r.prop("vh").num(), r.prop("badge"));
        let near = |a: f64, want: f64| (a - want).abs() <= 0.3;
        let ok = b.prop("pos").as_str() == Some("absolute")
            && (b.prop("top").num() + 0.008 * vh).abs() <= 0.5
            && b.prop("fs").num() >= 11.99
            && near(b.prop("pt").num(), (0.002_78 * vh).max(3.0))
            && near(b.prop("pl").num(), (0.011_11 * vh).max(12.0))
            && b.prop("ch").num()
                >= b.prop("fs").num() + b.prop("pt").num() + b.prop("pb").num() - 1.0
            && b.prop("sh").num() <= b.prop("ch").num() + 1.0;
        if !ok {
            bad.push(format!(
                "视口高 {vh} 时「推荐」胶囊的定位 / 字号 / 内距 / 内容高不对：{}",
                b.to_compact()
            ));
        }
    }
    if s.prop("uhd").prop("badge").prop("fs").num() <= hd.prop("badge").prop("fs").num() {
        bad.push("4K 下「推荐」胶囊字号应随视口放大".to_owned());
    }
    let ps = s.prop("pseudo");
    if ps.prop("n").num() < 100.0
        || ps.prop("lang").as_str() != Some("en-US")
        || !ps.prop("hits").items().is_empty()
    {
        bad.push(format!(
            "英文界面下伪元素 content 里有中文（或页面没起来）：{}",
            ps.to_compact()
        ));
    }
}
