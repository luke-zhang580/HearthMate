//! 浏览器验收截图划掉的主页入口与外观页的示意面板。

use super::checks::Outcome;
use super::{OpenOpts, Smoke};
use crate::browser::{Tab, R};
use crate::jobj;
use crate::json::{self, JsExt};
use serde_json::Value;

impl Smoke {
    pub(super) async fn overlay_preview_removed(&self) -> R<Outcome> {
        let mut runs = Vec::new();
        for (lang, width, height) in [("zh-CN", 820, 600), ("en-US", 1200, 800)] {
            let detail = self
                .with_page(
                    "skin-save-preset",
                    OpenOpts::main(width, height, lang),
                    async |tab: &Tab| {
                        tab.wait_for("!!document.querySelector('#home-actions')", 5_000)
                            .await?;
                        let home = tab
                            .eval(
                                r#"(() => {
                                    const old = ['#btn-preview', '#side-overlay',
                                        '#home-actions [data-i18n="home.overlaySettings"]'];
                                    return old.every(selector => !document.querySelector(selector));
                                })()"#,
                            )
                            .await?;
                        tab.click(".nav-btn[data-tab=\"settings\"]", true).await?;
                        tab.wait_for("!!document.querySelector('#skin-presets')", 5_000)
                            .await?;
                        let settings = tab
                            .eval(
                                r#"(() => {
                                    const previewAbsent = !document.querySelector('#skin-preview,.skin-preview-panel');
                                    const skinEditor = !!document.querySelector('#skin-presets');
                                    const overlaySettings = !!document.querySelector('[data-setting="overlayEnabled"]');
                                    const lock = !!document.querySelector('[data-setting="clickThroughLocked"]');
                                    return {previewAbsent, skinEditor, overlaySettings, lock,
                                        pass: previewAbsent && skinEditor && overlaySettings && lock};
                                })()"#,
                            )
                            .await?;
                        let pass = home.truthy() && settings.prop("pass").truthy();
                        Ok(jobj! { "home" => home, "settings" => settings, "pass" => pass })
                    },
                )
                .await?;
            runs.push(jobj! { "lang" => lang, "detail" => detail });
        }
        Ok(Outcome {
            pass: runs.iter().all(|run| run.at(&["detail", "pass"]).truthy()),
            detail: Value::Array(runs),
            expect: json::js(
                "首页预览按钮、侧栏小卡、快捷入口和外观示意均已移除，皮肤及穿透设置仍可打开。",
            ),
        })
    }
}
