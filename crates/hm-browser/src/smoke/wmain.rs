//! A10 W-main：hm-ui 主窗（WASM）里只在真 DOM 里成立的接线冒烟——替代 A10 清理时删掉、原生测试写不出行为断言的
//! 设置元数据加载、写入失败回退与皮肤拒绝提示的主窗接线。
//! A10-W-11 ~ 13 覆盖设置页元数据拉取失败后的提示 / 重试 /
//! 卸载后防 panic（settings/mod.rs `load_schema` / `schema_note`）、`revert_failed_write` 在 actions.rs / advanced.rs 的调用点、
//! `report_skin_refusal` 在删除预设 / 导入导出 / 移除底图的调用点。
//! 主播组「连接 Twitch」块按宿主 `twitch-auth` 回包的 `clientIdConfigured` 显隐（出货包没有
//! Twitch 应用 ID 时不露，手工粘贴令牌行照旧），替身按场景的 `twitchClientId` 回两种情况。
//! W-U3（wp17 真机疑点）：外观组「另存为预设」取名框——CDP 真鼠标开框、CDP 真按 Esc 关框后焦点回触发按钮；超长名
//!（80 个 N）真点确认后交给宿主的名字截到 64、存成不落错误 toast。
//!
//! 六条都走设置页，WASM 主窗上要 `HM_SMOKE_SETTINGS_SCHEMA`（没给记 SKIP，见 [`super::checks::CHECKS`]）。宿主替身的
//! `SC.fail[cmd]` 在找处理函数之前生效（任意命令回固定回包）；替身把 `renderer_log` 记进 `window.__HM_RLOG__`、全部 IPC
//! 调用记进 `window.__HM_CALLS__`。

use chromiumoxide::cdp::browser_protocol::input;
use serde_json::{json, Value};

use super::checks::Outcome;
use super::{OpenOpts, Smoke};
use crate::browser::{Tab, R};
use crate::jobj;
use crate::json::{self, js_num, JsExt};

fn outcome(pass: bool, detail: Value, expect: &str) -> Outcome {
    Outcome {
        pass,
        detail,
        expect: json::js(expect),
    }
}

async fn goto_tab(tab: &Tab, name: &str) -> R<()> {
    tab.click(&format!(".nav-btn[data-tab=\"{name}\"]"), true)
        .await?;
    tab.settle(400).await
}

/// 预览经宿主异步求值；压住写回，观察预览生效后再明确释放失败，避免用同步读值或固定 sleep 代替时序。
async fn refused_preview_round(tab: &Tab, selector: &str, expected: &str) -> R<Value> {
    let script = format!(
        "(async () => {{ {RR_HELPERS} const selector={}; const expected={}; {} }})()",
        json::js(selector).to_compact(),
        json::js(expected).to_compact(),
        r#"
 const read=()=>document.documentElement.style.getPropertyValue('--hm-accent').trim();
 const before=read();
 const n=queue('set_setting',[{hold:true,reply:{ok:false}}]);
 const started=performance.now();
 document.querySelector(selector).click();
 await held('set_setting',n);
 try { await until(()=>expected ? read()===expected : !!read() && read()!==before); }
 catch (e) { throw Error(`preview ${selector}: expected ${expected}, got ${read()}`); }
 const after=read(); const previewMs=performance.now()-started;
 await release('set_setting',n);
 await until(()=>read()===before);
 return {before,after,previewMs,rolledBack:read()};
"#,
    );
    tab.eval(&script).await
}

/// 设置页露出状态：带 `data-hm-revealed` 的节点数、露出的折叠组、System 组与 `#set-hspath` 是否可见、可见的折叠组。
const REVEAL_PROBE: &str = "(() => { const vis = (el) => !!el && el.getClientRects().length > 0; \
     const folds = [...document.querySelectorAll('#tab-settings .settings-fold')]; \
     return { marks: document.querySelectorAll('[data-hm-revealed]').length, \
       revealedFolds: folds.filter((f) => f.hasAttribute('data-hm-revealed')).map((f) => f.dataset.group), \
       visibleFolds: folds.filter(vis).map((f) => f.dataset.group), \
       systemVisible: vis(document.querySelector('#tab-settings .settings-fold[data-group=\"system\"]')), \
       hspathVisible: vis(document.getElementById('set-hspath')), \
       normalList: !!document.getElementById('settings-normal') }; })()";

/// 推一帧只改 `settings.uiMode` 的宿主帧（替身的 `getState()` 不随 `emit` 变，`seq` 用 `bump` 拉开）。
fn push_ui_mode(mode: &str, bump: u32) -> String {
    format!(
        "(() => {{ const s = window.__HM_MOCK__.getState(); \
         window.__HM_MOCK__.emit('state', {{ ...s, seq: (s.seq || 0) + {bump}, settings: {{ ...s.settings, uiMode: '{mode}' }} }}); \
         return true; }})()"
    )
}

/// 状态页深链（`#st-hspath` 所在行的修复动作跳到 `set-hspath`），等到设置页打上露出标记。
async fn follow_hspath_deeplink(tab: &Tab) -> R<()> {
    goto_tab(tab, "status").await?;
    // `#st-hspath` 是行里的值 `<span>`，修复动作 `.kv-act` 是它的兄弟，按所在 `.kv` 行取
    tab.click(".kv:has(> #st-hspath) .kv-act button", false)
        .await?;
    tab.wait_for("!!document.querySelector('[data-hm-revealed]')", 3_000)
        .await?;
    tab.settle(200).await
}

impl Smoke {
    /* ────────────────── */
    pub(super) async fn w04(&self) -> R<Outcome> {
        self.with_page(
            "settings-normal",
            OpenOpts::main(1000, 700, "zh-CN"),
            async |tab: &Tab| {
                follow_hspath_deeplink(tab).await?;
                let revealed = tab.eval(REVEAL_PROBE).await?;
                // 再点一次设置导航（`activate`）：露出先收回
                tab.click(".nav-btn[data-tab=\"settings\"]", true).await?;
                tab.settle(300).await?;
                let reactivated = tab.eval(REVEAL_PROBE).await?;
                // 再走一次深链，然后宿主推帧：专家 → 普通。退出普通时要摘标记，回到普通后整组都藏着
                follow_hspath_deeplink(tab).await?;
                tab.eval(&push_ui_mode("expert", 100)).await?;
                tab.settle(300).await?;
                let expert = tab.eval(REVEAL_PROBE).await?;
                tab.eval(&push_ui_mode("normal", 101)).await?;
                tab.settle(300).await?;
                let back = tab.eval(REVEAL_PROBE).await?;

                let only_system = revealed.prop("revealedFolds").items().len() == 1
                    && revealed.prop("revealedFolds").items()[0].as_str() == Some("system");
                let pass = only_system
                    && revealed.prop("systemVisible").truthy()
                    && revealed.prop("hspathVisible").truthy()
                    && reactivated.prop("marks").num() == 0.0
                    && !reactivated.prop("systemVisible").truthy()
                    && reactivated.prop("normalList").truthy()
                    && expert.prop("marks").num() == 0.0
                    && back.prop("marks").num() == 0.0
                    && back.prop("visibleFolds").items().len() == 1
                    && back.prop("visibleFolds").items()[0].as_str() == Some("appearance");
                Ok(outcome(
                    pass,
                    jobj! { "deeplink" => revealed, "reactivate" => reactivated, "expert" => expert, "backToNormal" => back },
                    "深链后只露出 System 组且 #set-hspath 可见；再点设置导航标记清零、System 组藏回、#settings-normal 仍在；\
                     深链后宿主切专家标记清零，切回普通仅外观组常驻",
                ))
            },
        )
        .await
    }

    /* ────────────────── */
    pub(super) async fn w05(&self) -> R<Outcome> {
        self.with_page(
            "skin-write-fail",
            OpenOpts::main(1000, 700, "zh-CN"),
            async |tab: &Tab| {
                goto_tab(tab, "settings").await?;
                let card = "#skin-presets .skin-card[data-preset=\"charcoal-gold\"]";
                tab.wait_for(&format!("!!document.querySelector('{card}')"), 3_000)
                    .await?;
                let first = refused_preview_round(tab, card, "#e0a13a").await?;
                let again = refused_preview_round(tab, card, "#e0a13a").await?;
                let tail = tab
                    .eval(
                        "(() => ({ accent: document.documentElement.style.getPropertyValue('--hm-accent').trim(), \
                         writes: window.__HM_CALLS__.filter((c) => c.cmd === 'set_setting').length }))()",
                    )
                    .await?;
                let base = first.prop("before").js_string();
                let preview = first.prop("after").js_string();
                let pass = !preview.is_empty()
                    && preview != base
                    && again.prop("before").js_string() == base
                    && again.prop("after").js_string() == preview
                    && tail.prop("accent").js_string() == base
                    && tail.prop("writes").num() >= 2.0;
                Ok(outcome(
                    pass,
                    jobj! { "first" => first, "again" => again, "end" => tail },
                    "宿主拒写：点预设当场换肤 → 回包后退回原色；再点同一张卡仍当场换肤（不是裸 reapply 停在原色），\
                     set_setting 至少 2 次",
                ))
            },
        )
        .await
    }

    /* ────────────────── */
    pub(super) async fn w06(&self) -> R<Outcome> {
        let logs = "(() => ({ rlog: window.__HM_RLOG__.map((e) => JSON.stringify(e)), \
             picks: window.__HM_CALLS__.filter((c) => c.cmd === 'skin_pick_image').length }))()";
        let refused = self
            .with_page(
                "skin-refusals",
                OpenOpts::main(1000, 700, "zh-CN"),
                async |tab: &Tab| {
                    goto_tab(tab, "settings").await?;
                    tab.settle(300).await?;
                    tab.click("#btn-skin-bg-pick", true).await?;
                    tab.settle(400).await?;
                    tab.eval(logs).await
                },
            )
            .await?;
        let cancelled = self
            .with_page(
                "skin-pick-cancel",
                OpenOpts::main(1000, 700, "zh-CN"),
                async |tab: &Tab| {
                    goto_tab(tab, "settings").await?;
                    tab.settle(300).await?;
                    tab.click("#btn-skin-bg-pick", true).await?;
                    tab.settle(400).await?;
                    tab.eval(logs).await
                },
            )
            .await?;
        // 有一条日志同时含 a 与 b（b 为空只看 a）
        let has = |r: &Value, a: &str, b: &str| {
            r.prop("rlog").items().iter().any(|l| {
                let l = l.js_string();
                l.contains(a) && l.contains(b)
            })
        };
        let pass = has(&refused, "skin-preset-list", "mock-list-refused")
            && has(&refused, "skin-pick-image", "badData")
            && cancelled.prop("picks").num() >= 1.0
            && !has(&cancelled, "skin-pick-image", "");
        Ok(outcome(
            pass,
            jobj! { "refused" => refused, "cancelled" => cancelled },
            "宿主拒列预设 / 取图回 badData：两条都落宿主日志（命令名 + 拒绝码）；用户取消（cancel）调了取图但不落日志",
        ))
    }
}

/* ───────── W-main2（R15b1-X2）：A10-W-11 起 ───────── */

/// 在 `core.invoke` 外包一层、按命令推迟回包落定（`window.__HM_DELAY__[cmd] = 毫秒`，0 = 不压）：替身的 `SC.fail` 与调用记录
/// 照旧在发出那一刻生效，只把回包（含失败信封）晚些交回。hm-ui 的桥每次调用都现取 `window.__TAURI__.core.invoke`
///（bridge.rs `call_method`），页内装上即生效。顺带打一个页面标记 `__HM_X2_MARK__`：主窗 panic 后会按退避自动重载，标记不在
/// 即重载过（[`CRASH_PROBE`]）。
const DELAY_JS: &str = "(() => { if (window.__HM_DELAY__) return true; window.__HM_DELAY__ = {}; window.__HM_X2_MARK__ = 1; \
     const core = window.__TAURI__.core; const orig = core.invoke; \
     core.invoke = function (cmd, args) { const p = orig.call(this, cmd, args); const ms = window.__HM_DELAY__[cmd]; \
       if (!ms) return p; \
       return p.then((v) => new Promise((ok) => setTimeout(() => ok(v), ms)), \
         (e) => new Promise((_, no) => setTimeout(() => no(e), ms))); }; \
     return true; })()";

fn delay(cmd: &str, ms: u32) -> String {
    format!("(() => {{ window.__HM_DELAY__['{cmd}'] = {ms}; return true; }})()")
}

/// 页面 panic 过没有：hm-ui 的 panic 钩子（fatal.rs）落一条 `[hm-ui] panic: …` 宿主日志、亮致命横幅，主窗随后按退避自动重载
///（重载后 [`DELAY_JS`] 的标记不在、sessionStorage `hmMainPanicReloads` 记了账）。横幅只进 detail，不作判据。
const CRASH_PROBE: &str = "(() => { const b = document.getElementById('fatal-banner'); let ledger = ''; \
     try { ledger = sessionStorage.getItem('hmMainPanicReloads') || ''; } catch (_) {} \
     return { panics: window.__HM_RLOG__.map((e) => JSON.stringify(e)).filter((l) => l.includes('[hm-ui] panic')).length, \
       reloaded: window.__HM_X2_MARK__ !== 1, ledger, banner: !!b && !b.classList.contains('hidden') }; })()";

fn crashed(p: &Value) -> bool {
    p.prop("panics").num() > 0.0
        || p.prop("reloaded").truthy()
        || !p.prop("ledger").js_string().is_empty()
}

/// 点一个元素（`el.click()`，不做命中测试：确认框 / 折叠里的按钮、被 toast 盖住的都照点）；不在页面上记错。
async fn js_click(tab: &Tab, selector: &str) -> R<()> {
    let sel = json::js(selector).to_compact();
    let hit = tab
        .eval(&format!(
            "(() => {{ const el = document.querySelector({sel}); if (!el) return false; el.click(); return true; }})()"
        ))
        .await?;
    if hit.truthy() {
        Ok(())
    } else {
        Err(format!("{selector} 不在页面上"))
    }
}

/// 设置页元数据的宿主命令（替身里的 snake 名；hm-ui 里是 `get-settings-ui-schema`）。
const SCHEMA_IPC: &str = "get_settings_ui_schema";

/// 卡片顶上那行元数据提示（`schema_note` 是 `.card.settings` 的第一个子元素）：档位 err / info / 无、带不带按钮；折叠组数；
/// 元数据拉取次数；落了几条拒绝日志。
const SCHEMA_PROBE: &str = "(() => { const card = document.querySelector('#tab-settings .card.settings'); \
     const first = card && card.firstElementChild; const note = first && first.matches('p.note') ? first : null; \
     return { mounted: !!document.getElementById('tab-settings'), \
       note: note ? (note.classList.contains('err') ? 'err' : note.classList.contains('info') ? 'info' : 'other') : null, \
       retry: !!(note && note.querySelector('button')), \
       folds: card ? card.querySelectorAll('.settings-fold').length : 0, \
       fetches: window.__HM_CALLS__.filter((c) => c.cmd === 'get_settings_ui_schema').length, \
       logged: window.__HM_RLOG__.filter((e) => JSON.stringify(e).includes('mock-schema-refused')).length }; })()";

/// 失败提示上的「重试」（`note()` 的 ghost 按钮，无 id）。
const SCHEMA_RETRY: &str = "#tab-settings .card.settings > p.note.err > button";

fn note_is(p: &Value, tone: Option<&str>) -> bool {
    p.prop("note").as_str() == tone
}

/// 根节点上的强调色与 `set_setting` 次数。
const ACCENT_PROBE: &str =
    "(() => ({ accent: document.documentElement.style.getPropertyValue('--hm-accent').trim(), \
     writes: window.__HM_CALLS__.filter((c) => c.cmd === 'set_setting').length }))()";

/// 「全部重置外观」一轮：点按钮 → 确认框点确定 → 写回在途（回包已由调用方压后）时量一次 → 回包落定后再量一次。
async fn reset_round(tab: &Tab) -> R<Value> {
    let before = tab.eval(ACCENT_PROBE).await?;
    js_click(tab, "#btn-skin-reset-all").await?;
    tab.wait_for("!!document.getElementById('hm-modal')?.open", 3_000)
        .await?;
    js_click(tab, "#hm-modal-confirm").await?;
    tab.settle(250).await?;
    let mid = tab.eval(ACCENT_PROBE).await?;
    tab.settle(1_200).await?;
    let end = tab.eval(ACCENT_PROBE).await?;
    Ok(jobj! { "before" => before, "mid" => mid, "end" => end })
}

impl Smoke {
    /* ───────── 设置元数据拉取失败、重试与卸载 ───────── */
    pub(super) async fn w11(&self) -> R<Outcome> {
        self.with_page(
            "schema-fail",
            OpenOpts::main(1000, 700, "zh-CN"),
            async |tab: &Tab| {
                tab.eval(DELAY_JS).await?;
                let start = tab.eval(SCHEMA_PROBE).await?;
                // ① 拉取中切走：首拉回包压 1.5 s，进设置页随即切回状态页——失败回包与其后 1 s 的静默重拉定时器都落在页面卸载
                //    之后（load_schema 一律 try_*；回退成 with_untracked 即 panic）
                tab.eval(&delay(SCHEMA_IPC, 1_500)).await?;
                tab.click(".nav-btn[data-tab=\"settings\"]", true).await?;
                tab.settle(150).await?;
                let inflight = tab.eval(SCHEMA_PROBE).await?;
                goto_tab(tab, "status").await?;
                tab.settle(2_800).await?;
                let away = tab.eval(SCHEMA_PROBE).await?;
                let away_crash = tab.eval(CRASH_PROBE).await?;
                // ② 切回：回包不再压，进页那一拉与静默重拉都失败 → 卡片顶上挂 .note.err +「重试」
                tab.eval(&delay(SCHEMA_IPC, 0)).await?;
                goto_tab(tab, "settings").await?;
                tab.wait_for(&format!("!!document.querySelector('{SCHEMA_RETRY}')"), 5_000)
                    .await?;
                let failed = tab.eval(SCHEMA_PROBE).await?;
                // ③ 宿主恢复（页内撤掉 fail，回落替身的 schema 处理函数），回包压 1.2 s：点「重试」→ 回包前错误提示已收起
                //   （回到「正在加载设置…」）且已再发一拉；回包后提示消失、折叠组铺出
                tab.eval(&format!(
                    "(() => {{ delete window.__HM_SCENARIO__.fail.{SCHEMA_IPC}; return true; }})()"
                ))
                .await?;
                tab.eval(&delay(SCHEMA_IPC, 1_200)).await?;
                js_click(tab, SCHEMA_RETRY).await?;
                tab.settle(300).await?;
                let retrying = tab.eval(SCHEMA_PROBE).await?;
                tab.settle(1_500).await?;
                let recovered = tab.eval(SCHEMA_PROBE).await?;
                let crash = tab.eval(CRASH_PROBE).await?;

                let fetches = |p: &Value| p.prop("fetches").num();
                let pass = inflight.prop("mounted").truthy()
                    && note_is(&inflight, Some("info"))
                    && fetches(&inflight) == fetches(&start) + 1.0
                    && !away.prop("mounted").truthy()
                    && !crashed(&away_crash)
                    && note_is(&failed, Some("err"))
                    && failed.prop("retry").truthy()
                    && failed.prop("folds").num() == 0.0
                    && fetches(&failed) >= fetches(&away) + 2.0
                    && note_is(&retrying, Some("info"))
                    && fetches(&retrying) == fetches(&failed) + 1.0
                    && note_is(&recovered, None)
                    && recovered.prop("folds").num() > 0.0
                    && fetches(&recovered) == fetches(&failed) + 1.0
                    && !crashed(&crash);
                Ok(outcome(
                    pass,
                    jobj! {
                        "start" => start, "inflight" => inflight, "away" => away, "awayCrash" => away_crash,
                        "failed" => failed, "retrying" => retrying, "recovered" => recovered, "crash" => crash,
                    },
                    "拉取在途时卡片挂「正在加载」；在途切走设置页，失败回包与 1 s 静默重拉都落在卸载后——无 panic 日志、页面没自动重载；\
                     切回后进页一拉 + 静默重拉都失败 → 卡片第一个子元素是 .note.err 且带「重试」、无折叠组；宿主恢复后点「重试」，\
                     回包前错误提示已换成「正在加载」且元数据拉取 +1，回包后提示消失、折叠组铺出、拉取不再增加",
                ))
            },
        )
        .await
    }

    /* ───────── A10-W-12（R15b1-X2 (b)：revert_failed_write 的 actions.rs / advanced.rs 调用点）───────── */
    pub(super) async fn w12(&self) -> R<Outcome> {
        self.with_page(
            "skin-write-fail-custom",
            OpenOpts::main(1000, 700, "zh-CN"),
            async |tab: &Tab| {
                tab.eval(DELAY_JS).await?;
                goto_tab(tab, "settings").await?;
                let dot = "#tab-settings .color-dot[data-color=\"#30b0c7\"]";
                let dot_js = json::js(dot).to_compact();
                tab.wait_for(
                    &format!(
                        "!!document.querySelector({dot_js}) && !!document.getElementById('btn-skin-reset-all')"
                    ),
                    5_000,
                )
                .await?;
                // 强调色会经过宿主对比度护栏修正；这里验预览/回滚时序，不把输入色当最终 CSS 色。
                let first = refused_preview_round(tab, dot, "").await?;
                let again = refused_preview_round(tab, dot, "").await?;
                let dot_end = tab.eval(ACCENT_PROBE).await?;
                // advanced.rs `reset_appearance`：确认之后才预览出厂外观，写回回包压 800 ms——在途时看预览、落定后看退回；连做两轮
                tab.eval(&delay("set_setting", 800)).await?;
                let reset1 = reset_round(tab).await?;
                let reset2 = reset_round(tab).await?;

                let base = first.prop("before").js_string();
                let preview = first.prop("after").js_string();
                let dot_ok = !base.is_empty()
                    && !preview.is_empty()
                    && preview != base
                    && again.prop("before").js_string() == base
                    && again.prop("after").js_string() == preview
                    && dot_end.prop("accent").js_string() == base
                    && dot_end.prop("writes").num() >= 2.0;
                let round_ok = |r: &Value| {
                    let mid = r.at(&["mid", "accent"]).js_string();
                    r.at(&["before", "accent"]).js_string() == base
                        && !mid.is_empty()
                        && mid != base
                        && r.at(&["mid", "writes"]).num() >= r.at(&["before", "writes"]).num() + 1.0
                        && r.at(&["end", "accent"]).js_string() == base
                };
                let pass = dot_ok && round_ok(&reset1) && round_ok(&reset2);
                Ok(outcome(
                    pass,
                    jobj! { "dotFirst" => first, "dotAgain" => again, "dotEnd" => dot_end, "reset1" => reset1, "reset2" => reset2 },
                    "宿主拒写（set_setting 回 mock-refused）。色点（actions.rs）：点青色当场换肤 → 回包后退回原色（洋红）；再点同一色点\
                     仍当场换肤，set_setting ≥2 次。「全部重置外观」（advanced.rs）：确认后写回在途时根节点已是出厂预览、set_setting +1，\
                     回包后退回原色；第二轮同样",
                ))
            },
        )
        .await
    }

    /* ───────── A10-W-13（R15b1-X2 (c)：report_skin_refusal 的删除预设 / 导入导出 / 移除底图调用点）───────── */
    pub(super) async fn w13(&self) -> R<Outcome> {
        let probe = "(() => { const n = (cmd) => window.__HM_CALLS__.filter((c) => c.cmd === cmd).length; \
             return { rlog: window.__HM_RLOG__.map((e) => JSON.stringify(e)), \
               calls: { delete: n('skin_preset_delete'), import: n('skin_import'), export: n('skin_export'), \
                 remove: n('skin_remove_image') } }; })()";
        let (refused, cancelled) = self
            .with_page(
                "skin-refusals-more",
                OpenOpts::main(1000, 700, "zh-CN"),
                async |tab: &Tab| {
                    goto_tab(tab, "settings").await?;
                    let del = "#tab-settings .skin-user-preset .skin-user-actions > .btn.danger";
                    let del_js = json::js(del).to_compact();
                    tab.wait_for(&format!("!!document.querySelector({del_js})"), 5_000)
                        .await?;
                    // gallery.rs `remove_user_skin`：确认框点确定后才发 skin-preset-delete
                    js_click(tab, del).await?;
                    tab.wait_for("!!document.getElementById('hm-modal')?.open", 3_000)
                        .await?;
                    js_click(tab, "#hm-modal-confirm").await?;
                    tab.settle(400).await?;
                    // advanced.rs `import` / `export`
                    js_click(tab, "#btn-skin-import").await?;
                    tab.settle(400).await?;
                    js_click(tab, "#btn-skin-export").await?;
                    tab.settle(400).await?;
                    // actions.rs `remove_image`：有底图才可点
                    tab.wait_for(
                        "(() => { const b = document.getElementById('btn-skin-bg-remove'); return !!b && !b.disabled; })()",
                        3_000,
                    )
                    .await?;
                    js_click(tab, "#btn-skin-bg-remove").await?;
                    tab.settle(400).await?;
                    let refused = tab.eval(probe).await?;
                    // 用户在文件框里取消：导入 / 导出改回 cancel，再各点一次——调了命令但不落日志
                    tab.eval(
                        "(() => { const f = window.__HM_SCENARIO__.fail; f.skin_import = { ok: false, error: 'cancel' }; \
                         f.skin_export = { ok: false, error: 'cancel' }; return true; })()",
                    )
                    .await?;
                    js_click(tab, "#btn-skin-import").await?;
                    tab.settle(400).await?;
                    js_click(tab, "#btn-skin-export").await?;
                    tab.settle(400).await?;
                    let cancelled = tab.eval(probe).await?;
                    Ok((refused, cancelled))
                },
            )
            .await?;
        // 含 a 的日志行
        let lines = |r: &Value, a: &str| {
            r.prop("rlog")
                .items()
                .iter()
                .map(Value::js_string)
                .filter(|l| l.contains(a))
                .collect::<Vec<_>>()
        };
        let has = |r: &Value, a: &str, b: &str| lines(r, a).iter().any(|l| l.contains(b));
        let calls = |r: &Value, k: &str| r.at(&["calls", k]).num();
        let pass = has(&refused, "skin-preset-delete", "mock-delete-refused")
            && has(&refused, "skin-import", "mock-import-refused")
            && has(&refused, "skin-export", "mock-export-refused")
            && has(&refused, "skin-remove-image", "mock-remove-refused")
            && calls(&cancelled, "import") > calls(&refused, "import")
            && calls(&cancelled, "export") > calls(&refused, "export")
            && lines(&cancelled, "skin-import").len() == lines(&refused, "skin-import").len()
            && lines(&cancelled, "skin-export").len() == lines(&refused, "skin-export").len();
        Ok(outcome(
            pass,
            jobj! { "refused" => refused, "cancelled" => cancelled },
            "宿主拒删除预设（确认后）/ 导入 / 导出 / 移除底图：四条各落一条宿主日志（命令名 + 拒绝码）；\
             导入 / 导出改回 cancel 再点：命令调了，但两条命令的日志条数不增加",
        ))
    }
}

/* ────────────────── */

/// 主播组 Twitch 两行：「连接 Twitch」块（`#set-twitch-connect`，含状态槽与连接按钮）在不在、手工粘贴令牌行
/// （`#set-twitch-oauth`）在不在、块是否排在令牌行之前、设置页查过几次 `twitch_auth`。
const TWITCH_PROBE: &str = "(() => { const c = document.getElementById('set-twitch-connect'); \
     const o = document.getElementById('set-twitch-oauth'); \
     return { connect: !!c, status: !!document.getElementById('twitch-connect-status'), \
       button: !!document.getElementById('btn-twitch-connect'), oauth: !!o, \
       before: !!c && !!o && !!(c.compareDocumentPosition(o) & Node.DOCUMENT_POSITION_FOLLOWING), \
       queries: window.__HM_CALLS__.filter((x) => x.cmd === 'twitch_auth').length }; })()";

impl Smoke {
    /* ───────── A10-W-31（r15d d-twitch：出货包没有 Twitch 应用 ID，「连接 Twitch」按宿主回包显隐）───────── */
    pub(super) async fn w31(&self) -> R<Outcome> {
        let unconfigured = self
            .with_page(
                "twitch-unconfigured",
                OpenOpts::main(1000, 700, "zh-CN"),
                async |tab: &Tab| {
                    goto_tab(tab, "settings").await?;
                    // 令牌行铺出来、设置页也查过一次 twitch-auth status，再等回包落定后量
                    tab.wait_for(
                        "!!document.getElementById('set-twitch-oauth') && \
                         window.__HM_CALLS__.some((c) => c.cmd === 'twitch_auth')",
                        3_000,
                    )
                    .await?;
                    tab.settle(400).await?;
                    tab.eval(TWITCH_PROBE).await
                },
            )
            .await?;
        let configured = self
            .with_page(
                "twitch-configured",
                OpenOpts::main(1000, 700, "zh-CN"),
                async |tab: &Tab| {
                    goto_tab(tab, "settings").await?;
                    tab.wait_for("!!document.getElementById('set-twitch-connect')", 3_000)
                        .await?;
                    tab.settle(200).await?;
                    tab.eval(TWITCH_PROBE).await
                },
            )
            .await?;
        let pass = unconfigured.prop("oauth").truthy()
            && unconfigured.prop("queries").num() >= 1.0
            && !unconfigured.prop("connect").truthy()
            && !unconfigured.prop("status").truthy()
            && !unconfigured.prop("button").truthy()
            && configured.prop("oauth").truthy()
            && configured.prop("connect").truthy()
            && configured.prop("status").truthy()
            && configured.prop("button").truthy()
            && configured.prop("before").truthy();
        Ok(outcome(
            pass,
            jobj! { "unconfigured" => unconfigured, "configured" => configured },
            "twitch-auth 回包 clientIdConfigured=false：查过 status，「连接 Twitch」块（行 / 状态槽 / 连接按钮）都不在，\
             手工粘贴令牌行照旧；=true：块与连接按钮在、排在令牌行之前",
        ))
    }
}

/* ───────── 审阅 A04 ~ A06（2026-10-11）：异步乱序回归 ─────────
 * 移植审阅附件 browser-repros 的三个时序，断言**正确**行为（修复合入前红是预期）。回包先后由替身的按调用排队脚本
 * （场景 `script`，`__HM_RELEASE__(cmd, n)` 放行第 n 次调用）控制，夹具缩到单条战绩 / 单套卡组。 */

/// 等某命令发出满 `n` 次。
async fn wait_calls(tab: &Tab, cmd: &str, n: u32) -> R<()> {
    tab.wait_for(
        &format!("window.__HM_CALLS__.filter((c) => c.cmd === '{cmd}').length >= {n}"),
        5_000,
    )
    .await
}

/// 放行某命令压住的第 `n` 次调用（还没发出 / 已放行过记错）。
async fn release(tab: &Tab, cmd: &str, n: u32) -> R<()> {
    if tab
        .eval(&format!("window.__HM_RELEASE__('{cmd}', {n})"))
        .await?
        .truthy()
    {
        Ok(())
    } else {
        Err(format!("{cmd} 第 {n} 次调用不在压住队列里"))
    }
}

/// 笔记框填值后失焦（焦点拿不到时补发 blur 事件，hm-ui 的 on:blur 只认事件）。
fn note_fill_blur(text: &str) -> String {
    format!(
        "(() => {{ const ta = document.querySelector('textarea.match-note'); if (!ta) return false; ta.focus(); \
         const focused = document.activeElement === ta; ta.value = '{text}'; \
         ta.dispatchEvent(new Event('input', {{ bubbles: true }})); \
         if (focused) ta.blur(); else ta.dispatchEvent(new FocusEvent('blur')); return true; }})()"
    )
}

const NOTE_PROBE: &str = "(() => { const ta = document.querySelector('textarea.match-note'); \
     const calls = window.__HM_CALLS__.filter((c) => c.cmd === 'set_match_note'); \
     return { value: ta ? ta.value : null, errHint: document.querySelectorAll('.match-note-hint.err').length, \
       saves: calls.length, notes: calls.map((c) => c.args && c.args.payload && c.args.payload.note) }; })()";

const REPLAY_PROBE: &str = "(() => { const box = document.querySelector('.match-board-replay'); \
     const rep = document.querySelector('.match-replay-report'); \
     return { open: !!box, text: box ? box.innerText : null, report: rep ? rep.textContent : null, \
       err: document.querySelectorAll('.match-board-replay .hint.err').length, \
       requests: window.__HM_CALLS__.filter((c) => c.cmd === 'get_match_replay').length }; })()";

const STATS_PROBE: &str = "(() => { const rec = document.querySelector('.decklib-record'); \
     const pill = rec && rec.querySelector('.pill'); \
     return { text: rec ? rec.innerText : null, title: rec ? rec.getAttribute('title') : null, \
       pill: pill ? pill.textContent : null, loading: !!(rec && rec.querySelector('.skel')), \
       requests: window.__HM_CALLS__.filter((c) => c.cmd === 'get_deck_stats_batch').length, \
       batchSizes: window.__HM_CALLS__.filter((c) => c.cmd === 'get_deck_stats_batch').map(c => c.args.payload.length), \
       revision: window.__HM_MOCK__.getState().matchesRevision }; })()";

impl Smoke {
    /* ───────── 旧笔记保存失败不许回滚较新的成功结果 ───────── */
    pub(super) async fn audit_a04(&self) -> R<Outcome> {
        self.with_page(
            "matches-note-race",
            OpenOpts::main(1000, 700, "zh-CN"),
            async |tab: &Tab| {
                goto_tab(tab, "matches").await?;
                tab.wait_for("!!document.querySelector('tr.match-row')", 5_000)
                    .await?;
                let lazy = tab.eval("window.__HM_CALLS__.filter(c => c.cmd === 'get_match_detail').length").await?;
                js_click(tab, "tr.match-row").await?;
                tab.wait_for("!!document.querySelector('textarea.match-note')", 3_000)
                    .await?;
                let start = tab.eval(NOTE_PROBE).await?;
                // 空 → A 失焦保存（压住）→ B 失焦保存：同键串行（A04 修复：宿主写盘可能乱序，界面上一次回包前
                // 不发下一次），B 只排队、不发 → 放 A 失败 → B 续发 → 放 B 成功。审阅原复现的「B 先成功、A 后失败」
                // 在串行下不会再出现；这里断言等价的收敛结果：较早一次的失败不回滚、不亮提示，最终是 B
                tab.eval(&note_fill_blur("smoke-note-A")).await?;
                wait_calls(tab, "set_match_note", 1).await?;
                tab.eval(&note_fill_blur("smoke-note-B")).await?;
                tab.settle(300).await?;
                let queued = tab.eval(NOTE_PROBE).await?;
                release(tab, "set_match_note", 0).await?;
                wait_calls(tab, "set_match_note", 2).await?;
                release(tab, "set_match_note", 1).await?;
                tab.settle(200).await?;
                let settled = tab.eval(NOTE_PROBE).await?;
                // 收起再展开：笔记框按本会话笔记表重建
                js_click(tab, "tr.match-row").await?;
                tab.settle(200).await?;
                js_click(tab, "tr.match-row").await?;
                tab.wait_for("!!document.querySelector('textarea.match-note')", 3_000)
                    .await?;
                tab.settle(200).await?;
                let remount = tab.eval(NOTE_PROBE).await?;

                // 同一条浏览路径验增量：一批在途时连续三个版本只追平一次；删除、更新和 reset 都走同一接口。
                let setup = tab.eval(r#"(() => {
                  const revision = window.__HM_MOCK__.getState().matchesRevision;
                  const count = window.__HM_CALLS__.filter(c => c.cmd === 'get_match_page').length;
                  const row = {recordKey:'source:smoke-race-0',ts:Date.now(),result:'WON',turns:9,durationSec:480,
                    gameType:'GT_RANKED',myClass:'MAGE',oppClass:'WARRIOR',oppName:'H05 updated',hasNote:true};
                  const reply = (rev, records, removedKeys, reset=false) => ({revision:rev,records,removedKeys,reset,total:records.length,archived:0});
                  const queue = window.__HM_SCRIPT__.get_match_page = [];
                  queue[count] = {hold:true,reply:reply(revision+1,[row],[row.recordKey])};
                  queue[count+1] = {reply:reply(revision+3,[{...row,recordKey:'source:smoke-next',oppName:'H05 replacement'}],[row.recordKey])};
                  queue[count+2] = {reply:reply(revision+4,[{...row,oppName:'H05 reset'}],[],true)};
                  window.__HM_MOCK__.patchState({matchesRevision:revision+1});
                  return {revision,count};
                })()"#).await?;
                let page_count = setup.prop("count").num() as u32;
                let revision = setup.prop("revision").num() as i64;
                wait_calls(tab, "get_match_page", page_count + 1).await?;
                tab.eval(&format!("(() => {{ window.__HM_MOCK__.patchState({{matchesRevision:{}}}); window.__HM_MOCK__.patchState({{matchesRevision:{}}}); return true; }})()", revision + 2, revision + 3)).await?;
                tab.settle(150).await?;
                let in_flight = tab.eval("window.__HM_CALLS__.filter(c => c.cmd === 'get_match_page').length").await?;
                release(tab, "get_match_page", page_count).await?;
                wait_calls(tab, "get_match_page", page_count + 2).await?;
                tab.wait_for("document.querySelector('tr.match-row')?.innerText.includes('H05 replacement')", 3_000).await?;
                let delta = tab.eval("({rows:document.querySelectorAll('tr.match-row').length,calls:window.__HM_CALLS__.filter(c=>c.cmd==='get_match_page').map(c=>c.args.query)})").await?;
                tab.eval(&format!("window.__HM_MOCK__.patchState({{matchesRevision:{}}})", revision + 4)).await?;
                tab.wait_for("document.querySelector('tr.match-row')?.innerText.includes('H05 reset')", 3_000).await?;
                let reset = tab.eval("({rows:document.querySelectorAll('tr.match-row').length,pages:window.__HM_CALLS__.filter(c=>c.cmd==='get_match_page').length})").await?;

                let notes = settled.prop("notes").to_compact();
                let pass = lazy.num() == 0.0
                    && start.prop("value").as_str() == Some("")
                    && queued.prop("saves").num() == 1.0
                    && notes == r#"["smoke-note-A","smoke-note-B"]"#
                    && settled.prop("errHint").num() == 0.0
                    && remount.prop("value").as_str() == Some("smoke-note-B")
                    && remount.prop("errHint").num() == 0.0
                    && remount.prop("saves").num() == 2.0
                    && in_flight.num() == (page_count + 1) as f64
                    && delta.prop("rows").num() == 1.0
                    && reset.prop("rows").num() == 1.0
                    && reset.prop("pages").num() == (page_count + 3) as f64;
                Ok(outcome(
                    pass,
                    jobj! { "lazyDetails" => lazy, "start" => start, "queued" => queued, "settled" => settled, "remount" => remount, "delta" => delta, "reset" => reset },
                    "空笔记依次失焦保存 A、B：A 在途时 B 只排队（同键串行，仍只 1 次 set_match_note）；A 回失败后 B 续发并成功：\
                     不亮失败提示；收起再展开后笔记框是 B、仍无失败提示、共 2 次保存",
                ))
            },
        )
        .await
    }

    /* ───────── 统计请求在途时战绩修订变了，旧回包落定后要补取最新修订 ───────── */
    pub(super) async fn audit_a05(&self) -> R<Outcome> {
        self.with_page(
            "decklib-stats-race",
            OpenOpts::main(1000, 700, "zh-CN"),
            async |tab: &Tab| {
                goto_tab(tab, "decklib").await?;
                wait_calls(tab, "get_deck_stats_batch", 1).await?;
                let inflight = tab.eval(STATS_PROBE).await?;
                // 修订 42 的统计压着时宿主推修订 43
                tab.eval("(() => { const s = window.__HM_MOCK__.getState(); \
                          window.__HM_MOCK__.patchState({ matchesRevision: (s.matchesRevision || 0) + 1 }); return true; })()")
                    .await?;
                tab.settle(150).await?;
                let pushed = tab.eval(STATS_PROBE).await?;
                // 放行修订 42（空统计）；修订 43 的补取由脚本第 1 项回 7-3
                release(tab, "get_deck_stats_batch", 0).await?;
                tab.settle(1_200).await?;
                let end = tab.eval(STATS_PROBE).await?;

                let pass = inflight.prop("revision").num() == 42.0
                    && pushed.prop("revision").num() == 43.0
                    && end.prop("requests").num() == 2.0
                    && end.prop("batchSizes").to_compact() == "[2,2]"
                    && end.prop("pill").as_str() == Some("7-3")
                    && !end.prop("loading").truthy();
                Ok(outcome(
                    pass,
                    jobj! { "inflight" => inflight, "pushed" => pushed, "end" => end },
                    "修订 42 的统计在途时推修订 43，放行 42 的空统计后 1.2 s 内补发第 2 次统计（共 2 次），战绩格显示 43 的 7-3、\
                     不停在「暂无战绩」",
                ))
            },
        )
        .await
    }

    /* ───────── 回放关闭再打开，旧回包不许覆盖新结果 ───────── */
    pub(super) async fn audit_a06(&self) -> R<Outcome> {
        self.with_page(
            "matches-replay-race",
            OpenOpts::main(1000, 700, "zh-CN"),
            async |tab: &Tab| {
                let toggle = "[data-board-replay-toggle]";
                goto_tab(tab, "matches").await?;
                tab.wait_for("!!document.querySelector('tr.match-row')", 5_000)
                    .await?;
                js_click(tab, "tr.match-row").await?;
                tab.wait_for(&format!("!!document.querySelector('{toggle}')"), 3_000)
                    .await?;
                // 打开（R1 压住）→ 关闭 → 再打开（R2 压住）
                js_click(tab, toggle).await?;
                wait_calls(tab, "get_match_replay", 1).await?;
                js_click(tab, toggle).await?;
                js_click(tab, toggle).await?;
                wait_calls(tab, "get_match_replay", 2).await?;
                // 先回 R2 成功，再回 R1 失败（io）
                release(tab, "get_match_replay", 1).await?;
                tab.wait_for("!!document.querySelector('.match-replay-report')", 3_000)
                    .await?;
                let before = tab.eval(REPLAY_PROBE).await?;
                release(tab, "get_match_replay", 0).await?;
                tab.settle(300).await?;
                let after = tab.eval(REPLAY_PROBE).await?;

                let shows_r2 = |p: &Value| {
                    p.prop("report")
                        .as_str()
                        .is_some_and(|t| t.contains(super::scenarios::RACE_REPLAY_REPORT))
                };
                let pass = shows_r2(&before)
                    && after.prop("open").truthy()
                    && shows_r2(&after)
                    && after.prop("err").num() == 0.0
                    && after.prop("requests").num() == 2.0;
                Ok(outcome(
                    pass,
                    jobj! { "before" => before, "after" => after },
                    "打开（R1）→ 关闭 → 再打开（R2），R2 成功先显示战报，之后 R1 的 io 失败回包到达：复盘区仍开着、仍是 R2 的战报、\
                     没有「重放失败」提示，共 2 次 get_match_replay",
                ))
            },
        )
        .await
    }
}

/* ───────── W-U3（wp17 真机疑点：取名框 Esc 还焦点 / 超长名存不进）───────── */

/// 外观组「另存为预设」（advanced.rs）。
const SAVE_PRESET_BTN: &str = "btn-skin-save-preset";

/// 取名框开着且露出输入框（modal.rs `prompt`：`#hm-modal-input` 去掉 `hidden`）。
const PROMPT_OPEN: &str = "(() => { const d = document.getElementById('hm-modal'); \
     const i = document.getElementById('hm-modal-input'); \
     return !!d && d.open && !!i && !i.classList.contains('hidden'); })()";

/// 取名框与焦点：框开没开、输入框露没露 / 是否焦点、焦点元素（有 id 记 id，否则记标签名）、输入框值长度与 maxlength、
/// 错误 toast 的条数与文案。
const PROMPT_PROBE: &str = "(() => { const d = document.getElementById('hm-modal'); \
     const i = document.getElementById('hm-modal-input'); const a = document.activeElement; \
     const errs = [...document.querySelectorAll('#toast-host .toast.err')]; \
     return { open: !!d && d.open, inputShown: !!i && !i.classList.contains('hidden'), \
       focus: a ? (a.id || a.tagName.toLowerCase()) : null, inputFocused: !!i && a === i, \
       valueLen: i ? i.value.length : -1, maxlength: i ? i.getAttribute('maxlength') : null, \
       errToasts: errs.length, errTexts: errs.map((t) => t.textContent.trim()) }; })()";

/// 输入框程序写 80 个 N（`value` 赋值不受 maxlength 约束，同粘贴超长名），补一个 input 事件；回写入后的长度。
const FILL_80N: &str =
    "(() => { const i = document.getElementById('hm-modal-input'); i.value = 'N'.repeat(80); \
     i.dispatchEvent(new Event('input', { bubbles: true })); return i.value.length; })()";

/// 替身记下的 `skin_preset_save`：次数、每次 payload.name 的长度（UTF-16 码元，同 maxlength 口径）与名字；皮肤预设命令落的
/// 宿主日志（失败信封 / 调用失败都落）。
const SAVE_PROBE: &str = "(() => { const c = window.__HM_CALLS__.filter((x) => x.cmd === 'skin_preset_save'); \
     const names = c.map((x) => String(((x.args || {}).payload || {}).name ?? '')); \
     return { calls: c.length, nameLens: names.map((n) => n.length), names, \
       selects: window.__HM_CALLS__.filter((x) => x.cmd === 'skin_preset_select').length, \
       rlog: window.__HM_RLOG__.map((e) => JSON.stringify(e)).filter((l) => l.includes('skin-preset')) }; })()";

/// CDP 真按一次 Esc（rawKeyDown + keyUp，派发到当前焦点；无文本键同 Puppeteer 的写法）——不是页内 `dispatchEvent`，
/// `<dialog>` 的 cancel → close 走浏览器默认行为。
async fn press_escape(tab: &Tab) -> R<()> {
    for ty in ["rawKeyDown", "keyUp"] {
        let ev = json!({
            "type": ty, "key": "Escape", "code": "Escape",
            "windowsVirtualKeyCode": 27, "nativeVirtualKeyCode": 27, "modifiers": 0,
        });
        tab.send::<input::DispatchKeyEventParams>(ev).await?;
    }
    Ok(())
}

/// 真鼠标点「另存为预设」，等取名框露出（不抛：没开记 false，由判据报出来）后稳一拍。
async fn open_prompt(tab: &Tab) -> R<bool> {
    tab.click(&format!("#{SAVE_PRESET_BTN}"), true).await?;
    let opened = tab.wait_for(PROMPT_OPEN, 3_000).await.is_ok();
    tab.settle(100).await?;
    Ok(opened)
}

/// 判据说明（逐条，实测值写在说明里）→ 数组。
fn lines(reasons: Vec<String>) -> Value {
    Value::Array(reasons.into_iter().map(json::js).collect())
}

/// 开框后按 Esc 关闭的判据，实测值直接写进说明。
fn esc_reasons(opened: bool, first: &Value, after_esc: &Value) -> Vec<String> {
    let mut out = Vec::new();
    if !opened {
        out.push(format!(
            "真鼠标点「另存为预设」后取名框没露出（open={}，输入框露出={}）",
            first.prop("open").js_string(),
            first.prop("inputShown").js_string()
        ));
    }
    if !first.prop("inputFocused").truthy() {
        out.push(format!(
            "开框后焦点在 {}（应为 hm-modal-input）",
            first.prop("focus").js_string()
        ));
    }
    if after_esc.prop("open").truthy() {
        out.push("CDP 按 Esc 后取名框没关".to_owned());
    }
    if after_esc.prop("focus").as_str() != Some(SAVE_PRESET_BTN) {
        out.push(format!(
            "Esc 关框后焦点在 {}（应为 {SAVE_PRESET_BTN}）",
            after_esc.prop("focus").js_string()
        ));
    }
    out
}

impl Smoke {
    /* ───────── 取名框 Esc 还焦点 + 超长名截到 64 存成 ───────── */
    pub(super) async fn w_u3(&self) -> R<Outcome> {
        self.with_page(
            "skin-save-preset",
            OpenOpts::main(1000, 700, "zh-CN"),
            async |tab: &Tab| {
                goto_tab(tab, "settings").await?;
                tab.settle(300).await?;
                // ① 真鼠标开框（按钮经鼠标按下拿到焦点，open 记它为还焦点目标）→ CDP 真按 Esc → 框关、焦点回按钮
                let opened = open_prompt(tab).await?;
                let first = tab.eval(PROMPT_PROBE).await?;
                press_escape(tab).await?;
                let _closed = tab
                    .wait_for("!document.getElementById('hm-modal')?.open", 2_000)
                    .await
                    .is_ok();
                tab.settle(150).await?;
                let after_esc = tab.eval(PROMPT_PROBE).await?;
                let mut reasons = esc_reasons(opened, &first, &after_esc);
                if after_esc.prop("open").truthy() {
                    // 框还开着：遮罩挡住按钮，无法再次点击开框，到此为止
                    return Ok(outcome(
                        false,
                        jobj! {
                            "reasons" => lines(reasons),
                            "first" => first,
                            "afterEsc" => after_esc,
                        },
                        W_U3_EXPECT,
                    ));
                }
                // ② 再真点开一次，程序写 80 个 N → 真鼠标点确认 → 等替身记下 skin_preset_save（≤2 s）
                let reopened = open_prompt(tab).await?;
                let before_save = tab.eval(PROMPT_PROBE).await?;
                let filled = tab.eval(FILL_80N).await?;
                tab.click("#hm-modal-confirm", true).await?;
                let saved = tab
                    .wait_for(
                        "window.__HM_CALLS__.some((c) => c.cmd === 'skin_preset_save')",
                        2_000,
                    )
                    .await
                    .is_ok();
                // 存成后界面重拉列表、选中新槽，错误 toast（若有）在这之后才落
                tab.settle(500).await?;
                let after_save = tab.eval(PROMPT_PROBE).await?;
                let save = tab.eval(SAVE_PROBE).await?;
                let name_len = save.prop("nameLens").idx(0).num();
                if !reopened {
                    reasons.push("第二次真点「另存为预设」后取名框没露出".to_owned());
                }
                if !saved || save.prop("calls").num() != 1.0 {
                    reasons.push(format!(
                        "确认后 2 s 内 skin_preset_save 调用 {} 次（应为 1）",
                        save.prop("calls").js_string()
                    ));
                } else if name_len != 64.0 {
                    reasons.push(format!(
                        "交给宿主的 name 长 {}（写入 {} 个 N，应截到 64）",
                        save.prop("nameLens").idx(0).js_string(),
                        filled.js_string()
                    ));
                }
                if after_save.prop("open").truthy() {
                    reasons.push("点确认后取名框没关".to_owned());
                }
                let new_errs =
                    after_save.prop("errToasts").num() - before_save.prop("errToasts").num();
                if new_errs > 0.0 || !save.prop("rlog").items().is_empty() {
                    reasons.push(format!(
                        "存预设后落了错误 toast {} 条（{}）、宿主日志 {} 条",
                        js_num(new_errs),
                        after_save.prop("errTexts").to_compact(),
                        save.prop("rlog").len()
                    ));
                }
                Ok(outcome(
                    reasons.is_empty(),
                    jobj! {
                        "reasons" => lines(reasons),
                        "first" => first,
                        "afterEsc" => after_esc,
                        "beforeSave" => before_save,
                        "filled" => filled,
                        "afterSave" => after_save,
                        "save" => save,
                    },
                    W_U3_EXPECT,
                ))
            },
        )
        .await
    }
}

const W_U3_EXPECT: &str = "真鼠标点「另存为预设」→ 取名框开、焦点在 hm-modal-input；CDP 按 Esc → 框关、焦点回 btn-skin-save-preset；\
     再开、输入框写 80 个 N、真鼠标点确认 → 框关，2 s 内替身记下 1 次 skin_preset_save、payload.name 长 64，不落错误 toast / 宿主日志";

// RR-02～05：通过既有桥替身的 hold/release 精确控制回包顺序。
const RR_HELPERS: &str = r#"
 const frame = () => new Promise(requestAnimationFrame);
 const flush = async () => { await frame(); await frame(); };
 const until = async (p) => { const start=performance.now(); while(!p()) {
   if(performance.now()-start>5000) throw Error('RR wait timed out after '+(results.at(-1)?.name||'setup')); await frame(); } };
 const calls = cmd => window.__HM_CALLS__.filter(x=>x.cmd===cmd);
 const queue = (cmd,steps) => {const n=calls(cmd).length; window.__HM_SCRIPT__[cmd]=[...Array(n).fill(null),...steps]; return n;};
 const held = (cmd,n) => until(()=>!!window.__HM_HELD__[`${cmd}#${n}`]);
 const release = async (cmd,n) => {if(!window.__HM_RELEASE__(cmd,n)) throw Error('missing held reply'); await flush();};
 const click = id => {const el=document.getElementById(id); if(!el) throw Error(id); el.click();};
 const input = (id,value,event='input') => {const el=document.getElementById(id); el.value=value; el.dispatchEvent(new Event(event,{bubbles:true}));};
 const results=[]; const check=(name,pass,detail=null)=>results.push({name,pass:!!pass,detail});
"#;

impl Smoke {
    pub(super) async fn rr_restore(&self) -> R<Outcome> {
        let mut runs = Vec::new();
        for lang in ["zh-CN", "en-US"] {
            let run = self.with_page("skin-save-preset", OpenOpts::main(820, 520, lang), async |tab: &Tab| {
                goto_tab(tab, "settings").await?;
                tab.wait_for("!!document.getElementById('btn-settings-restore')", 5_000).await?;
                let setup = format!("(async () => {{ {} {} }})()", RR_HELPERS, r#"
 const preview={sourceName:'hearthmate-backup-2026-10-18',createdAt:'2026-10-18T08:00:00Z',appVersion:'0.9.0',
   entries:[{name:'settings.json',kind:'file',bytes:2048,replacesCurrent:true},{name:'skins',kind:'tree',bytes:0,replacesCurrent:true}],
   displaced:['matches.wal.jsonl'],retainedTrees:['replays'],skippedLines:[{file:'matches.archive.jsonl',lines:2}],replacesScheduledRestore:true};
 queue('restore_data',[{hold:true,reply:{ok:true,preview}},{reply:{ok:true}},{reply:{ok:true,preview}},{hold:true,reply:{ok:true,restored:['settings.json','skins'],restarting:true}}]);
 document.getElementById('btn-settings-restore').focus();click('btn-settings-restore');await held('restore_data',0);await release('restore_data',0);await until(()=>document.getElementById('hm-modal')?.open);await flush();
 const d=document.getElementById('hm-modal'),body=document.getElementById('hm-modal-details'),r=d.getBoundingClientRect();
 const text=body.textContent;
 check('complete preview and safe focus',text.includes(preview.sourceName)&&text.includes('settings.json')&&text.includes('skins/')&&text.includes('matches.wal.jsonl')&&text.includes('replays')&&text.includes('matches.archive.jsonl')&&text.includes('2')&&document.activeElement.id==='hm-modal-cancel'&&calls('restore_data').length===1,{text,focus:document.activeElement.id});
 check('minimum window scrolls contents inside dialog',r.top>=0&&r.bottom<=innerHeight&&r.left>=0&&r.right<=innerWidth&&body.scrollWidth<=body.clientWidth+1,{rect:[r.x,r.y,r.width,r.height],viewport:[innerWidth,innerHeight]});
 window.__restoreResults=results;return true;
"#);
                tab.eval(&setup).await?;
                press_escape(tab).await?;
                wait_calls(tab, "restore_data", 2).await?;
                let finish = format!("(async () => {{ {} {} }})()", RR_HELPERS, r#"
 results.push(...window.__restoreResults);
 const actions=()=>calls('restore_data').map(x=>x.args.opts.action);
 await flush();check('Escape cancels without confirming',JSON.stringify(actions())==='["preview","cancel"]'&&!document.getElementById('hm-modal').open,actions());
 check('Escape returns focus to restore button',document.activeElement.id==='btn-settings-restore',{focus:document.activeElement.id,tag:document.activeElement.tagName});
 click('btn-settings-restore');await until(()=>document.getElementById('hm-modal')?.open);await flush();
 click('hm-modal-confirm');click('hm-modal-confirm');await held('restore_data',3);
 click('btn-settings-restore');await flush();
 check('confirm is single flight',JSON.stringify(actions())==='["preview","cancel","preview","confirm"]',actions());
 await release('restore_data',3);
 check('preview is cleared after close',document.getElementById('hm-modal-details').textContent===''&&!document.getElementById('hm-modal').open);
 for(const [label,error,movedFocus] of [['picker cancel','cancel',false],['invalid backup','invalid',false],['focus moved while pending','cancel',true]]) {
   const button=document.getElementById('btn-settings-restore');button.focus();
   const n=queue('restore_data',[{hold:true,reply:{ok:false,error}}]);click('btn-settings-restore');await held('restore_data',n);
   check(label+' disables the trigger while pending',button.disabled&&document.activeElement===document.body,{disabled:button.disabled,focus:document.activeElement.id});
   if(movedFocus)document.getElementById('settings-search').focus();
   await release('restore_data',n);await until(()=>!button.disabled);
   const expected=movedFocus?'settings-search':'btn-settings-restore';
   check(label+' preserves the intended focus',document.activeElement.id===expected&&!document.getElementById('hm-modal').open,{focus:document.activeElement.id,expected});
 }
 return results;
"#);
                let detail = tab.eval(&finish).await?;
                Ok(outcome(detail.items().iter().all(|r| r.prop("pass").truthy()), detail, "预览后才确认；Esc 取消；重复点击只提交一次；最小窗口可阅读全部内容"))
            }).await?;
            runs.push(jobj! {"lang" => lang, "pass" => run.pass, "detail" => run.detail});
        }
        Ok(outcome(
            runs.iter().all(|r| r.prop("pass").truthy()),
            Value::Array(runs),
            "中英文恢复预览及确认/取消全流程",
        ))
    }

    pub(super) async fn rr_builder(&self) -> R<Outcome> {
        self.with_page("skin-save-preset", OpenOpts::main(1200,900,"zh-CN"), async |tab: &Tab| {
            goto_tab(tab,"decklib").await?;
            tab.wait_for("!!document.getElementById('builder-load-code')",5000).await?;
            let script=format!("(async () => {{ {} {} }})()",RR_HELPERS,r#"
 const deck=(id,format=2,sideboards=[])=>({ok:true,error:null,format,heroes:[637],heroClass:'MAGE',cards:[{dbfId:id,count:1,cardId:`CARD_${id}`,name:`Card ${id}`,cost:1,rarity:'COMMON',cardClass:'NEUTRAL',standardLegal:true,runeCost:{blood:0,frost:0,unholy:0},deckEligible:true}],sideboards});
 const load=text=>{input('builder-load-code',text);click('btn-builder-load');};
 const names=()=>document.getElementById('builder-list').textContent;
 const code=()=>document.getElementById('builder-code').value;
 window.__rrCopied=[];
 Object.defineProperty(navigator,'clipboard',{configurable:true,value:{writeText:async x=>{window.__rrCopied.push(x);}}});
 queue('decode_deck',[{reply:deck(1)}]);load('BASE');await until(()=>names().includes('Card 1'));
 check('load passes captured text',calls('decode_deck').at(-1).args.text==='BASE');
 const options=id=>Array.from(document.getElementById(id).options,x=>x.value);
 check('filter option order preserved',JSON.stringify(options('builder-type'))==='["","MINION","SPELL","WEAPON","LOCATION","HERO"]'&&JSON.stringify(options('builder-rarity'))==='["","COMMON","RARE","EPIC","LEGENDARY"]'&&JSON.stringify(options('builder-cost'))==='["","0","1","2","3","4","5","6","7+"]');
 input('builder-type','SPELL','change');input('builder-rarity','LEGENDARY','change');input('builder-cost','7+','change');
 await until(()=>calls('search_cards').at(-1)?.args.query.cost==='7+');
 const filter=calls('search_cards').at(-1).args.query;check('filters reach search',filter.type==='SPELL'&&filter.rarity==='LEGENDARY',filter);
 input('builder-type','','change');input('builder-rarity','','change');input('builder-cost','','change');await flush();
 input('builder-hero','WARRIOR','change');
 let h=queue('hero_dbf_for_class',[{hold:true,reply:{ok:true,dbfId:7}}]);
 const enc=calls('encode_deck').length;
 click('btn-builder-save');await held('hero_dbf_for_class',h);
 input('builder-hero','DRUID','change');await release('hero_dbf_for_class',h);
 check('hero query edit cancels encode/save',calls('hero_dbf_for_class').at(-1).args.cardClass==='WARRIOR'&&calls('encode_deck').length===enc&&calls('deck_lib_save').length===0);
 queue('hero_dbf_for_class',[{reply:{ok:true,dbfId:274}}]);
 let n=queue('encode_deck',[{hold:true,reply:{ok:true,code:'OLD_SAVE'}}]);
 click('btn-builder-save');await held('encode_deck',n);click('btn-builder-clear');await release('encode_deck',n);
 check('encode clear prevents save/code',calls('deck_lib_save').length===0&&code()==='');
 n=queue('decode_deck',[{hold:true,reply:deck(2)},{hold:true,reply:deck(3)}]);
 load('A');await held('decode_deck',n);load('B');await held('decode_deck',n+1);
 await release('decode_deck',n+1);await until(()=>names().includes('Card 3'));await release('decode_deck',n);
 check('out-of-order loads keep B',names().includes('Card 3')&&!names().includes('Card 2'));
 n=queue('decode_deck',[{hold:true,reply:deck(4)}]);load('C');await held('decode_deck',n);
 click('btn-builder-clear');await release('decode_deck',n);check('clear invalidates load',!names().includes('Card 4'));
 const side=[{card:9,owner:5,count:2}];queue('decode_deck',[{reply:deck(5,1,side)}]);load('SIDES');await until(()=>names().includes('Card 5'));
 await until(()=>document.getElementById('builder-msg').textContent.startsWith('已载入'));
 check('unknown sideboard load reports preserved copies',document.getElementById('builder-msg').textContent==='已载入 1 张主牌，保留 2 张备牌。');
 n=queue('encode_deck',[{hold:true,reply:{ok:true,code:'SIDE_CODE'}}]);click('btn-builder-copy');await held('encode_deck',n);
 const p=calls('encode_deck').at(-1).args.payload;
 check('preserve format heroes cards sideboards',p.format===1&&JSON.stringify(p.heroes)==='[637]'&&JSON.stringify(p.cards)==='[[5,1]]'&&JSON.stringify(p.sideboards)===JSON.stringify(side),p);
 document.querySelector('#builder-list button').click();await until(()=>document.getElementById('hm-modal').open);
 click('hm-modal-cancel');await flush();
 check('cancel preserves owner and unknown sideboard',names().includes('Card 5')&&document.querySelector('[data-sideboard-owner="5"]').textContent.includes('#9 ×2'));
 document.querySelector('#builder-list button').click();await until(()=>document.getElementById('hm-modal').open);
 click('hm-modal-confirm');await until(()=>!names().includes('Card 5'));await release('encode_deck',n);
 check('confirmed owner removal clears its sideboard and cancels old clipboard',window.__rrCopied.length===0&&code()===''&&!names().includes('Card 5')&&!document.querySelector('[data-sideboard-owner="5"]'),{copied:[...window.__rrCopied],code:code(),owner:!!document.querySelector('[data-sideboard-owner="5"]')});
 queue('decode_deck',[{reply:deck(6,4)}]);load('ORIGINAL_UNSUPPORTED');await until(()=>names().includes('Card 6'));
 const readOnlyMessage='此格式或英雄配置暂不支持编辑；可复制原始代码，清空后可新建。';
 await until(()=>document.getElementById('builder-msg').textContent===readOnlyMessage);
 check('unsupported load retains explicit read-only feedback',document.getElementById('builder-msg').textContent===readOnlyMessage);
 click('btn-builder-copy');await until(()=>window.__rrCopied.length===1);
 check('unsupported format read-only original copy',document.getElementById('builder-format').value==='4'&&document.getElementById('btn-builder-save').disabled&&document.getElementById('btn-builder-encode').disabled&&window.__rrCopied[0]==='ORIGINAL_UNSUPPORTED');
 check('no stale persistence',calls('deck_lib_save').length===0);
 queue('decode_deck',[{reply:deck(7)}]);load('SAVE_ME');await until(()=>names().includes('Card 7'));
 queue('encode_deck',[{reply:{ok:true,code:'CAPTURED_SAVE'}}]);
 n=queue('deck_lib_save',[{hold:true,reply:{ok:true}}]);click('btn-builder-save');await held('deck_lib_save',n);
 const saved=calls('deck_lib_save').at(-1).args.payload;
 click('btn-builder-clear');await flush();const msg=document.getElementById('builder-msg').textContent;await release('deck_lib_save',n);
 check('save commits captured code once and leaves newer UI alone',calls('deck_lib_save').length===1&&saved.code==='CAPTURED_SAVE'&&!!saved.name&&JSON.stringify(saved.tags)==='[]'&&saved.notes===''&&code()===''&&document.getElementById('builder-msg').textContent===msg,saved);
 const zill={...deck(102983,1).cards[0],cardId:'TOY_330',name:'Zilliax',rarity:'LEGENDARY'};
 const moduleIds=[...Array.from({length:8},(_,i)=>`TOY_330t${92+i}`),...Array.from({length:8},(_,i)=>`TOY_330t${5+i}`)];
 const related=moduleIds.map((cardId,i)=>({cardId,name:`Module ${i+1}`,cost:i<8?2:0,attack:i<8?3:0,health:i<8?4:0}));
 queue('get_card_details',[{reply:{card:null,parents:[],related,dynamic:null}}]);
 queue('search_cards',[{reply:{cards:[zill],truncated:false}}]);
 input('builder-search','Zilliax');await until(()=>document.querySelector('#builder-results [data-card-id="TOY_330"]'));
 document.querySelector('#builder-results [data-card-id="TOY_330"]').click();
 await until(()=>document.querySelectorAll('.builder-module').length===16&&!document.getElementById('builder-module-104944').disabled);
 check('adding owner opens exact module choices and incomplete draft',!document.querySelector('.builder-sideboard-state.complete')&&document.querySelectorAll('.builder-module-group')[0].querySelectorAll('button').length===8&&document.querySelectorAll('.cosmetics .builder-module').length===8);
 click('builder-module-104944');await flush();click('builder-module-104945');await flush();
 check('two functional modules bound the choice',document.getElementById('builder-module-104946').disabled&&!document.getElementById('builder-module-104944').disabled);
 click('builder-module-110440');await flush();click('builder-module-110441');await flush();
 // Card-hover metadata was retired; verify the cost rendered for the draft instead.
 const zillSnapshot=()=>({
   selected:document.querySelectorAll('.builder-module[aria-pressed="true"]').length,
   priorCosmetic:document.getElementById('builder-module-110440')?.getAttribute('aria-pressed'),
   complete:!!document.querySelector('.builder-sideboard-state.complete'),
   cost:document.querySelector('#builder-list [data-card-id="TOY_330"] .gem')?.textContent?.trim()??null,
   curve:!!document.querySelector('#builder-meta .deck-analysis-bar-col[title="4: 1"]'),
   preview:document.querySelector('.builder-sideboard-preview')?.textContent??null,
 });
 const configured=zillSnapshot();
 check('cosmetic replaces previous and complete preview updates curve',configured.selected===3&&configured.priorCosmetic==='false'&&configured.complete&&configured.cost==='4'&&configured.curve&&/4.*6.*8/.test(configured.preview),configured);
 const config=[{card:104944,owner:102983,count:1},{card:104945,owner:102983,count:1},{card:110441,owner:102983,count:1}];
 queue('hero_dbf_for_class',[{reply:{ok:true,dbfId:637}}]);queue('encode_deck',[{reply:{ok:true,code:'ZILLIAX_SAVED'}}]);
 queue('deck_lib_save',[{reply:{ok:true}}]);click('btn-builder-save');await until(()=>calls('deck_lib_save').length===2);
 check('save captures chosen modules exactly',JSON.stringify(calls('encode_deck').at(-1).args.payload.sideboards)===JSON.stringify(config)&&calls('deck_lib_save').at(-1).args.payload.code==='ZILLIAX_SAVED');
 await flush();click('btn-builder-copy');await until(()=>window.__rrCopied.at(-1)==='ZILLIAX_SAVED');
 check('copy saved modules code',window.__rrCopied.at(-1)==='ZILLIAX_SAVED');
 const zillDeck={...deck(102983,1,config),cards:[zill]};queue('decode_deck',[{reply:zillDeck}]);
 click('btn-builder-clear');await until(()=>!document.querySelector('#builder-list [data-card-id="TOY_330"]'));
 check('clear saved modules draft',!names().includes('Zilliax'));
 const reloadCalls=calls('decode_deck').length;load('ZILLIAX_SAVED');await until(()=>calls('decode_deck').length>reloadCalls);
 check('reload code dispatched',calls('decode_deck').at(-1).args.text==='ZILLIAX_SAVED');
 await until(()=>document.querySelector('#builder-list [data-card-id="TOY_330"]'));
 check('reload owner applied',true,{groups:document.querySelectorAll('.builder-module').length,msg:document.getElementById('builder-msg').textContent});
 try { await until(()=>document.querySelectorAll('.builder-module[aria-pressed="true"]').length===3); }
 catch(e) { throw new Error(`${e.message}: ${JSON.stringify({sideboards:document.getElementById('builder-sideboards').textContent,pressed:document.querySelectorAll('.builder-module[aria-pressed="true"]').length,decode:calls('decode_deck').at(-1)})}`); }
 const reloaded=zillSnapshot();
 check('copy and reload preserve complete configuration',reloaded.complete&&reloaded.cost==='4'&&window.__rrCopied.at(-1)==='ZILLIAX_SAVED',reloaded);
 const candidate=(id,extra={})=>({...deck(id,1).cards[0],type:'MINION',construction:{},...extra});
 const owner=(id,name,cap,subset,ignores=false,exclusive=false)=>candidate(id,{name,rarity:'LEGENDARY',construction:{bannedFromSideboard:true,sideboard:{maxSideboardCards:cap,sideboardSubset:subset,sideboardIgnoresClass:ignores,sideboardCardsCountAsMax:exclusive}}});
 const owners=[owner(90749,'ETC',3,null),owner(125998,'King',3,'non-hunter-beast',true),owner(126621,'Beatrix',1,'2-cost-minions',false,true)];
 const a=candidate(9011),b=candidate(9012),beast=candidate(9021,{cardClass:'ROGUE',construction:{primaryBeast:true}}),neutralBeast=candidate(9022,{construction:{primaryBeast:true}}),hunter=candidate(9023,{cardClass:'HUNTER',construction:{primaryBeast:true}}),donor=candidate(9031,{cost:2,name:'Two-cost donor'}),reprint=candidate(9032,{construction:{copyOfCardIds:[9031]}});
 click('btn-builder-clear');await flush();
 queue('decode_deck',[{reply:{...deck(90749,1),cards:[...owners,{...donor,count:2}]}}]);load('THREE_OWNERS');await until(()=>document.querySelectorAll('[data-sideboard-edit]').length===3);
 check('all official owner editors available',document.querySelectorAll('[data-sideboard-edit]').length===3);
 const group=id=>document.querySelector(`[data-sideboard-owner="${id}"]`);
 const select=async(id,cards)=>{queue('search_cards',[{reply:{cards,truncated:false}}]);document.querySelector(`[data-sideboard-edit="${id}"]`).click();await until(()=>document.querySelector(`#builder-results [data-card-id="${cards[0].cardId}"]`));check(`candidate search carries owner ${id}`,calls('search_cards').at(-1).args.query.sideboardOwner===id);};
 const add=async card=>{document.querySelector(`#builder-results [data-card-id="${card.cardId}"]`).click();await flush();};
 await select(90749,[reprint,a,b]);await add(reprint);
 check('reprint shares main and sideboard copy limit',group(90749).querySelectorAll('[data-sideboard-card]').length===0);
 await add(a);await add(a);await add(b);await add(b);
 check('ETC permits three total and rejects overflow',!!group(90749).querySelector('.complete')&&group(90749).querySelectorAll('[data-sideboard-card]').length===2);
 await select(125998,[hunter,beast,neutralBeast]);await add(hunter);
 check('King excludes Hunter beast',group(125998).querySelectorAll('[data-sideboard-card]').length===0);
 await add(beast);await add(beast);await add(neutralBeast);
 check('King accepts other class and neutral primary beasts',!!group(125998).querySelector('.complete'));
 await select(126621,[donor]);await add(donor);await until(()=>document.getElementById('hm-modal').open);click('hm-modal-cancel');await flush();
 check('Beatrix cancel keeps main copies',document.querySelector('#builder-list [data-card-id="CARD_9031"]')&&group(126621).querySelectorAll('[data-sideboard-card]').length===0);
 await add(donor);await until(()=>document.getElementById('hm-modal').open);click('hm-modal-confirm');await until(()=>!document.querySelector('#builder-list [data-card-id="CARD_9031"]'));
 check('Beatrix confirmed move uses one sideboard entry',!!group(126621).querySelector('.complete')&&group(126621).querySelectorAll('[data-sideboard-card]').length===1);
 queue('search_cards',[{reply:{cards:[donor],truncated:false}}]);document.querySelector('#builder-search-target button').click();await until(()=>!document.getElementById('builder-search-target'));await add(donor);
 check('Beatrix choice cannot also be added to main',!document.querySelector('#builder-list [data-card-id="CARD_9031"]'));
 const allSides=[{card:9011,owner:90749,count:2},{card:9012,owner:90749,count:1},{card:9021,owner:125998,count:2},{card:9022,owner:125998,count:1},{card:9031,owner:126621,count:1}];
 queue('encode_deck',[{reply:{ok:true,code:'THREE_OWNERS_SAVED'}}]);queue('deck_lib_save',[{reply:{ok:true}}]);click('btn-builder-save');await until(()=>calls('deck_lib_save').at(-1)?.args.payload.code==='THREE_OWNERS_SAVED');
 check('all sideboards encode exact counts',JSON.stringify(calls('encode_deck').at(-1).args.payload.sideboards)===JSON.stringify(allSides));
 await flush();click('btn-builder-copy');await until(()=>window.__rrCopied.at(-1)==='THREE_OWNERS_SAVED');
 const sideDetails=[a,b,beast,neutralBeast,donor];
 queue('decode_deck',[{reply:{...deck(90749,1,allSides),cards:owners,sideboardCards:sideDetails}}]);click('btn-builder-clear');await flush();load('THREE_OWNERS_SAVED');await until(()=>document.querySelectorAll('.builder-sideboard-state.complete').length===3);
 check('three owners save copy and reload complete',document.querySelectorAll('[data-sideboard-card]').length===5&&window.__rrCopied.at(-1)==='THREE_OWNERS_SAVED');
 await until(()=>document.getElementById('builder-msg').textContent.startsWith('已载入'));
 check('editable sideboards report seven cards across five entries',document.getElementById('builder-msg').textContent==='已载入 3 张主牌，保留 7 张备牌。');
 await flush();const priorRevision=window.__HM_MOCK__.getState().cardsDb.revision||0;
 const refreshed={reply:{cards:[...owners,{...a,construction:{bannedFromSideboard:true}},b,beast,neutralBeast,donor],truncated:false}};
 const refreshStart=queue('search_cards',[refreshed,refreshed]);
 window.__HM_MOCK__.patchState({cardsDb:{...window.__HM_MOCK__.getState().cardsDb,revision:priorRevision+1}});
 await until(()=>calls('search_cards').slice(refreshStart).some(c=>c.args.query.dbfIds?.length===8));
 check('card database revision requests draft facts once',calls('search_cards').slice(refreshStart).filter(c=>c.args.query.dbfIds).length===1);
 await until(()=>group(90749).textContent.includes('这张牌不能放入备牌区'));
 check('card database revision refreshes facts without discarding draft',document.querySelectorAll('[data-sideboard-card]').length===5&&!group(90749).querySelector('.complete')&&document.querySelectorAll('#builder-list [data-card-id]').length===3);
 document.querySelector('.builder-local-drafts').open=true;
 const drafts=()=>document.getElementById('builder-drafts').options;
 const libraryWrites=calls('deck_lib_save').length;
 queue('decode_deck',[{reply:deck(5,1,side)}]);load('SIDES');await until(()=>names().includes('Card 5'));
 input('builder-draft-name','Local test');
 queue('encode_deck',[{reply:{ok:true,code:'QUJDRA=='}}]);click('btn-builder-draft-save');
 await until(()=>drafts().length===1);
 check('local draft captures code and sideboards without saving to library',
   drafts()[0].textContent.includes('Local test')&&calls('deck_lib_save').length===libraryWrites&&
   JSON.stringify(calls('encode_deck').at(-1).args.payload.sideboards)===JSON.stringify(side)&&
   JSON.parse(localStorage.getItem('hearthmate.builder.drafts.v1'))[0].code==='QUJDRA==');
 queue('decode_deck',[{reply:deck(7)}]);load('EDIT');await until(()=>names().includes('Card 7'));
 click('btn-builder-draft-restore');await until(()=>document.getElementById('hm-modal').open);
 click('hm-modal-cancel');await flush();
 check('declining draft restore preserves edits',names().includes('Card 7'));
 queue('decode_deck',[{reply:deck(5,1,side)}]);
 click('btn-builder-draft-restore');await until(()=>document.getElementById('hm-modal').open);
 click('hm-modal-confirm');await until(()=>names().includes('Card 5'));
 check('restore re-decodes saved draft with its sideboard',calls('decode_deck').at(-1).args.text==='QUJDRA=='&&document.querySelector('[data-sideboard-owner="5"]').textContent.includes('#9 ×2'));
 click('btn-builder-draft-remove');await until(()=>document.getElementById('hm-modal').open);
 click('hm-modal-confirm');await until(()=>drafts().length===0);
 check('deleting a local draft keeps the editor intact',names().includes('Card 5')&&calls('deck_lib_save').length===libraryWrites);
 input('builder-draft-name','Reload test');
 queue('encode_deck',[{reply:{ok:true,code:'UkVMT0FE'}}]);click('btn-builder-draft-save');
 await until(()=>drafts().length===1);
 return results;
"#);
            let mut checks = tab.eval(&script).await?.items().to_vec();
            // 重新加载整个 WASM 主窗，确保不靠上一次挂载的 thread_local 或信号恢复草稿。
            tab.goto(&format!("{}/{}", self.origin, self.main_page)).await?;
            tab.wait_for("!!document.querySelector('.nav-btn[data-tab=decklib]')",5000).await?;
            goto_tab(tab,"decklib").await?;
            tab.wait_for("!!document.getElementById('builder-drafts')",5000).await?;
            let reloaded = tab.eval(r#"document.getElementById('builder-drafts').options[0]?.textContent.includes('Reload test') === true &&
                JSON.parse(localStorage.getItem('hearthmate.builder.drafts.v1'))[0].code === 'UkVMT0FE' &&
                !document.querySelector('#builder-list [data-card-id]')"#).await?;
            checks.push(json!({"name":"draft survives page reload without replacing the editor", "pass":reloaded}));
            Ok(outcome(checks.iter().all(|r|r.prop("pass").truthy()),Value::Array(checks),"快照贯通异步操作，保留未知备牌，校验千变机甲与只读格式，本机草稿可保存、跨页面重载、恢复和删除"))
        }).await
    }

    pub(super) async fn rr_skin(&self) -> R<Outcome> {
        self.with_page("skin-save-preset", OpenOpts::main(1200,900,"zh-CN"), async |tab: &Tab| {
            goto_tab(tab,"settings").await?;
            tab.wait_for("!!document.querySelector('#skin-presets .skin-card[data-preset=\"ivory\"]')",5000).await?;
            let script=format!("(async () => {{ {} {} }})()",RR_HELPERS,r#"
 const read=()=>document.documentElement.style.getPropertyValue('--hm-accent').trim();
 const pick=id=>document.querySelector(`#skin-presets .skin-card[data-preset="${id}"]`).click();
 const base=read();
 const initialSettings=structuredClone(window.__HM_SCENARIO__.state.settings);
 let n=queue('set_setting',[{hold:true,reply:{ok:false}},{hold:true,reply:{ok:false}}]);
 pick('charcoal-gold');await held('set_setting',n);await until(()=>read()==='#e0a13a');
 pick('ivory');await held('set_setting',n+1);await until(()=>read()==='#2468c4');const b=read();
 await release('set_setting',n);check('A failure preserves B',read()===b,{base,b,actual:read()});
 await release('set_setting',n+1);check('current B failure restores host',read()===base,{base,actual:read()});
 n=queue('set_setting',[{hold:true,reply:{ok:false}},{hold:true}]);
 pick('charcoal-gold');await held('set_setting',n);await until(()=>read()==='#e0a13a');
 pick('ivory');await held('set_setting',n+1);await until(()=>read()==='#2468c4');const b2=read();
 await release('set_setting',n+1);await release('set_setting',n);
 check('B success then A failure preserves B',read()===b2 && window.__HM_MOCK__.getState().settings.skinPreset==='ivory',{expected:b2,actual:read(),host:window.__HM_MOCK__.getState().settings.skinPreset});
 // 对比度护栏会调整最终 token。按用例预期的两套设置独立调用只读宿主求值，不从 DOM 或实际 IPC 请求反推期望。
 const accent='#9966cc';
 const catalog=await (await fetch('/__mock/skin-catalog')).json();
 const ivory=catalog.builtins.find(preset=>preset.id==='ivory');
 const charcoal=catalog.builtins.find(preset=>preset.id==='charcoal-gold');
 if(!ivory||!charcoal)throw Error('missing race fixture presets in host catalog');
 const draftKeys=['skinPreset','skinBase','skinBgMode','skinBgColor','skinBgImage','skinBgMask','skinBgBlur',
   'skinBgFit','skinAccent','skinClassScheme','skinSemanticScheme','skinAdvancedJson'];
 const draftInput=settings=>({
   settings:Object.fromEntries(draftKeys.map(key=>[key,settings[key]])),
   overlayOpacity:settings.overlayOpacity,prefersLight:matchMedia('(prefers-color-scheme: light)').matches,
 });
 const ivoryDraft=draftInput({...initialSettings,...ivory.patch,skinPreset:'ivory',skinAccent:accent});
 const charcoalDraft=draftInput({...initialSettings,...charcoal.patch,skinPreset:'charcoal-gold',skinAccent:accent});
 const expectedAccent=async payload=>{
   const response=await fetch('/__mock/skin-evaluate',{
     method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify(payload),
   });
   if(!response.ok)throw Error('draft oracle HTTP '+response.status);
   const reply=await response.json();
   const token=reply.main?.cssVars?.['--hm-accent']?.trim();
   if(!reply.ok||!reply.valid||!/^#[0-9a-f]{6}$/i.test(token??''))throw Error('draft oracle did not return a valid hex accent');
   return token;
 };
 const expected=await expectedAccent(ivoryDraft);
 const expectedPending=await expectedAccent(charcoalDraft);
 check('saved and pending draft accents are distinct',expected!==expectedPending,{expected,expectedPending});
 const matchesDraft=(actual,wanted)=>actual?.overlayOpacity===wanted.overlayOpacity
   &&actual?.prefersLight===wanted.prefersLight&&actual.settings&&Object.keys(actual.settings).length===draftKeys.length
   &&draftKeys.every(key=>actual.settings[key]===wanted.settings[key]);
 const previewAccent=()=>{
   const field=document.querySelector('input[data-setting="skinAccent"]');
   field.value=accent;
   field.dispatchEvent(new Event('input',{bubbles:true}));
 };
 let start=calls('skin_evaluate_draft').length;
 previewAccent();await until(()=>read()===expected);
 let requested=calls('skin_evaluate_draft').slice(start).at(-1)?.args.payload;
 check('saved ivory preview requests the intended draft',matchesDraft(requested,ivoryDraft),{requested,expected,actual:read()});
 n=queue('set_setting',[{hold:true,reply:{ok:false}}]);pick('charcoal-gold');await held('set_setting',n);
 start=calls('skin_evaluate_draft').length;
 previewAccent();await flush();previewAccent();await until(()=>read()===expectedPending);
 requested=calls('skin_evaluate_draft').slice(start).at(-1)?.args.payload;
 check('pending charcoal preview requests the intended draft',matchesDraft(requested,charcoalDraft),{requested,expectedPending,actual:read()});
 // 回滚按落盘预设叠加新草稿异步求值；两帧不能代表宿主求值已完成。
 const draftN=queue('skin_evaluate_draft',[{hold:true}]);
 await release('set_setting',n);
 await held('skin_evaluate_draft',draftN);
 const rollback=calls('skin_evaluate_draft')[draftN].args.payload;
 check('rollback evaluation keeps the saved preset and newer unsubmitted colour',matchesDraft(rollback,ivoryDraft)&&document.querySelector('input[data-setting="skinAccent"]').value===accent&&window.__HM_MOCK__.getState().settings.skinPreset==='ivory',{request:rollback,waitingAccent:read()});
 await release('skin_evaluate_draft',draftN);await until(()=>read()===expected);
 check('multi-key failure preserves newer same-value unsubmitted preview',read()===expected&&document.querySelector('input[data-setting="skinAccent"]').value===accent&&calls('set_setting').length===n+1&&window.__HM_MOCK__.getState().settings.skinPreset==='ivory',{expected,actual:read()});
 const panel=document.querySelector('.skin-preview-panel'),preview=document.getElementById('skin-preview');
 const alpha=()=>Number(panel.style.getPropertyValue('--panel-alpha'));
 const font=()=>parseFloat(getComputedStyle(panel).fontSize);
 // 保存状态先回流，预览仍须等只读求值；先确认 ivory 回滚已渲染，再等待本次 linked 的深色覆盖窗。
 await until(()=>panel.dataset.tileTone==='light');
 const linkedStart=calls('skin_evaluate_draft').length;
 pick('linked');
 await until(()=>window.__HM_MOCK__.getState().settings.skinPreset==='linked'
   &&calls('skin_evaluate_draft').slice(linkedStart).some(call=>call.args.payload.settings.skinPreset==='linked')
   &&panel.dataset.tileTone==='dark');
 check('linked preview uses the overlay palette and readable sample cards',panel.dataset.tileTone==='dark'&&document.documentElement.dataset.base==='light'&&panel.textContent.includes('寒冰箭')&&panel.textContent.includes('已识别卡组')&&preview.textContent.includes('牌桌示意'),{tone:panel.dataset.tileTone,text:panel.textContent});
 const savedAlpha=alpha();n=queue('set_setting',[{hold:true,reply:{ok:false}}]);
 input('set-opacity','0.4');await until(()=>alpha()===0.4);
 check('opacity follows the slider before commit',alpha()===0.4,{alpha:alpha()});
 input('set-opacity','0.4','change');await held('set_setting',n);await release('set_setting',n);
 check('failed opacity save restores the current host value',alpha()===savedAlpha,{expected:savedAlpha,actual:alpha()});
 const savedFont=font();n=queue('set_setting',[{hold:true,reply:{ok:false}}]);
 input('set-font-scale','1.3');await flush();
 check('preview text follows the overlay font control',font()>savedFont*1.2,{before:savedFont,after:font()});
 input('set-font-scale','1.3','change');await held('set_setting',n);await release('set_setting',n);
 const writes=calls('set_setting').length,background=document.querySelector('.skin-preview-table');
 const buttons=preview.querySelectorAll('.skin-preview-backgrounds button');buttons[1].click();await flush();
 check('dim table is local and preserves the preview panel',background.classList.contains('dark')&&buttons[1].getAttribute('aria-pressed')==='true'&&document.querySelector('.skin-preview-panel')===panel&&calls('set_setting').length===writes);
 buttons[0].click();await flush();
 const settings=window.__HM_MOCK__.getState().settings;
 window.__HM_MOCK__.patchState({settings:{...settings,skinAdvancedJson:JSON.stringify({overlay:{surfaceRgb:'35 45 55'}})}});
 await until(()=>panel.style.getPropertyValue('--hm-surface-rgb').trim()==='35 45 55');
 check('advanced overlay colour reaches the scoped preview',panel.style.getPropertyValue('--hm-surface-rgb').trim()==='35 45 55'&&!background.classList.contains('dark'),{surface:panel.style.getPropertyValue('--hm-surface-rgb')});
 const privacy=()=>document.querySelector('input[data-setting="streamerMode"]');
 const togglePrivacy=on=>{privacy().checked=on;privacy().dispatchEvent(new Event('change',{bubbles:true}));};
 const privacyError=()=>[...document.querySelectorAll('#toast-host .toast.err')].filter(t=>t.textContent.includes(window.__HM_MOCK__.getState().i18n['settings.streamerMode.enableFailed'])).length;
 n=queue('set_setting',[{hold:true,reply:{ok:false}},{hold:true}]);
 togglePrivacy(true);await held('set_setting',n);togglePrivacy(false);await held('set_setting',n+1);await release('set_setting',n+1);
 const beforePrivacyError=privacyError();await release('set_setting',n);
 check('stale privacy enable failure preserves newer setting without an error toast',!privacy().checked&&window.__HM_MOCK__.getState().settings.streamerMode===false&&privacyError()===beforePrivacyError);
 n=queue('set_setting',[{hold:true,reply:{ok:false}}]);togglePrivacy(true);await held('set_setting',n);const currentPrivacyErrors=privacyError();await release('set_setting',n);
 check('current privacy enable failure restores the switch and reports failure',!privacy().checked&&privacyError()===currentPrivacyErrors+1);
 return results;
"#);
            let detail=tab.eval(&script).await?;
            Ok(outcome(detail.items().iter().all(|r|r.prop("pass").truthy()),detail,"旧失败不撤新预览；悬浮层示意按真实配色、透明度和字号即时预览并回滚"))
        }).await
    }
}
