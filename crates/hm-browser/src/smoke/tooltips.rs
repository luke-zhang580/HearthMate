//! 中英切换与提示属性原位更新，保留两窗的真实 WASM 委托。

use super::checks::Outcome;
use super::{scenarios, OpenOpts, Smoke};
use crate::browser::{Tab, R};
use crate::jobj;
use crate::json::{self, JsExt};
use serde_json::Value;

impl Smoke {
    pub(super) async fn tooltip_updates(&self) -> R<Outcome> {
        let dictionaries = jobj! {
            "zh-CN" => scenarios::load_json(&self.repo, "locales/zh-CN.json")?,
            "en-US" => scenarios::load_json(&self.repo, "locales/en-US.json")?,
        };
        let init = format!("window.__HM_TIP_DICT__ = {}", dictionaries.to_compact());
        let mut runs = Vec::new();
        for overlay in [false, true] {
            let mut opts = OpenOpts::main(1280, 900, "zh-CN");
            opts.page_overlay = overlay;
            opts.settings = jobj! { "clickThroughLocked" => false };
            let scenario = if overlay {
                "ovl-constructed"
            } else {
                "matches-table"
            };
            let detail = self
                .with_page(scenario, opts, async |tab: &Tab| {
                    tab.eval(&init).await?;
                    tab.eval(include_str!("../../assets/tooltip-updates.js"))
                        .await
                })
                .await?;
            let pass = !detail.items().is_empty()
                && detail.items().iter().all(|row| row.prop("pass").truthy());
            runs.push(jobj! { "window" => if overlay { "overlay" } else { "main" }, "pass" => pass, "detail" => detail });
        }
        Ok(Outcome {
            pass: runs.iter().all(|run| run.prop("pass").truthy()),
            detail: Value::Array(runs),
            expect: json::js(
                "主窗中英提示随语言更新；两窗悬停/聚焦期间更新、清空、同任务移开均不恢复旧标题",
            ),
        })
    }
}
