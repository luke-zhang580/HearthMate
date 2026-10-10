//! A10 W-main：hm-ui 主窗（WASM）里只在真 DOM 里成立的接线冒烟——替代 A10 清理时删掉、原生测试写不出行为断言的
//! 三处主窗接线（报告 `impl/r15/reports/a10-cleanup.md` 的 W-main 节，IR-A10-L1 / R1a / R1b）。
//!
//! 三条都走设置页，WASM 主窗上要 `HM_SMOKE_SETTINGS_SCHEMA`（没给记 SKIP，见 [`super::checks::CHECKS`]）。宿主替身的
//! `SC.fail[cmd]` 在找处理函数之前生效（任意命令回固定回包）；替身把 `renderer_log` 记进 `window.__HM_RLOG__`、全部 IPC
//! 调用记进 `window.__HM_CALLS__`。

use super::checks::Outcome;
use super::{OpenOpts, Smoke};
use crate::browser::{Tab, R};
use crate::jobj;
use crate::json::J;

fn outcome(pass: bool, detail: J, expect: &str) -> Outcome {
    Outcome {
        pass,
        detail,
        expect: J::from(expect),
    }
}

async fn goto_tab(tab: &Tab, name: &str) -> R<()> {
    tab.click(&format!(".nav-btn[data-tab=\"{name}\"]"), true)
        .await?;
    tab.settle(400).await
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
    /* ───────── A10-W-04（IR-A10-L1）───────── */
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

                let only_system = revealed.get("revealedFolds").items().len() == 1
                    && revealed.get("revealedFolds").items()[0].as_str() == Some("system");
                let pass = only_system
                    && revealed.get("systemVisible").truthy()
                    && revealed.get("hspathVisible").truthy()
                    && reactivated.get("marks").num() == 0.0
                    && !reactivated.get("systemVisible").truthy()
                    && reactivated.get("normalList").truthy()
                    && expert.get("marks").num() == 0.0
                    && back.get("marks").num() == 0.0
                    && back.get("visibleFolds").items().is_empty();
                Ok(outcome(
                    pass,
                    jobj! { "deeplink" => revealed, "reactivate" => reactivated, "expert" => expert, "backToNormal" => back },
                    "深链后只露出 System 组且 #set-hspath 可见；再点设置导航标记清零、System 组藏回、#settings-normal 仍在；\
                     深链后宿主切专家标记清零，切回普通所有折叠组都藏着",
                ))
            },
        )
        .await
    }

    /* ───────── A10-W-05（IR-A10-R1a）───────── */
    pub(super) async fn w05(&self) -> R<Outcome> {
        self.with_page(
            "skin-write-fail",
            OpenOpts::main(1000, 700, "zh-CN"),
            async |tab: &Tab| {
                goto_tab(tab, "settings").await?;
                let card = "#skin-presets .skin-card[data-preset=\"charcoal-gold\"]";
                tab.wait_for(&format!("!!document.querySelector('{card}')"), 3_000)
                    .await?;
                // 同一段脚本里点完立刻读：预览同步落在根节点上，失败回包排在之后的微任务里
                let click_and_read = format!(
                    "(() => {{ const read = () => document.documentElement.style.getPropertyValue('--hm-accent').trim(); \
                     const before = read(); document.querySelector('{card}').click(); return {{ before, after: read() }}; }})()"
                );
                let first = tab.eval(&click_and_read).await?;
                tab.settle(400).await?;
                let again = tab.eval(&click_and_read).await?;
                tab.settle(400).await?;
                let tail = tab
                    .eval(
                        "(() => ({ accent: document.documentElement.style.getPropertyValue('--hm-accent').trim(), \
                         writes: window.__HM_CALLS__.filter((c) => c.cmd === 'set_setting').length }))()",
                    )
                    .await?;
                let base = first.get("before").js_string();
                let preview = first.get("after").js_string();
                let pass = !preview.is_empty()
                    && preview != base
                    && again.get("before").js_string() == base
                    && again.get("after").js_string() == preview
                    && tail.get("accent").js_string() == base
                    && tail.get("writes").num() >= 2.0;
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

    /* ───────── A10-W-06（IR-A10-R1b）───────── */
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
        let has = |r: &J, a: &str, b: &str| {
            r.get("rlog").items().iter().any(|l| {
                let l = l.js_string();
                l.contains(a) && l.contains(b)
            })
        };
        let pass = has(&refused, "skin-preset-list", "mock-list-refused")
            && has(&refused, "skin-pick-image", "baddata")
            && cancelled.get("picks").num() >= 1.0
            && !has(&cancelled, "skin-pick-image", "");
        Ok(outcome(
            pass,
            jobj! { "refused" => refused, "cancelled" => cancelled },
            "宿主拒列预设 / 取图回 baddata：两条都落宿主日志（命令名 + 拒绝码）；用户取消（cancel）调了取图但不落日志",
        ))
    }
}
