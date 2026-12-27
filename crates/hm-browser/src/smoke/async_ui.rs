//! 真实 WASM 的异步结果生命周期；宿主替身只控制回包时序。

use super::checks::Outcome;
use super::{OpenOpts, Smoke};
use crate::browser::{Tab, R};
use crate::jobj;
use crate::json::{self, JsExt};
use serde_json::Value;

impl Smoke {
    pub(super) async fn export_focus(&self) -> R<Outcome> {
        let mut runs = Vec::new();
        for lang in ["zh-CN", "en-US"] {
            let detail = self
                .with_page(
                    "matches-replay-race",
                    OpenOpts::main(1000, 700, lang),
                    async |tab: &Tab| tab.eval(include_str!("../../assets/export-focus.js")).await,
                )
                .await?;
            let pass = !detail.items().is_empty()
                && detail.items().iter().all(|row| row.prop("pass").truthy());
            runs.push(jobj! { "lang" => lang, "pass" => pass, "detail" => detail });
        }
        Ok(Outcome {
            pass: runs.iter().all(|run| run.prop("pass").truthy()),
            detail: Value::Array(runs),
            expect: json::js(
                "中英文：导出单飞；成功、取消、失败后不滚动地还焦点；主动移焦及卸载后不抢焦点",
            ),
        })
    }

    pub(super) async fn async_replay_retry(&self) -> R<Outcome> {
        let mut runs = Vec::new();
        for lang in ["zh-CN", "en-US"] {
            let detail = self
                .with_page(
                    "matches-replay-race",
                    OpenOpts::main(1280, 900, lang),
                    async |tab: &Tab| {
                        tab.eval(include_str!("../../assets/async-replay-retry.js"))
                            .await
                    },
                )
                .await?;
            let pass = !detail.items().is_empty()
                && detail.items().iter().all(|row| row.prop("pass").truthy());
            runs.push(jobj! { "lang" => lang, "pass" => pass, "detail" => detail });
        }
        Ok(Outcome {
            pass: runs.iter().all(|run| run.prop("pass").truthy()),
            detail: Value::Array(runs),
            expect: json::js("中英文：回放 busy 后原地重试保持单飞，关闭/卡库换代后旧回包失效"),
        })
    }

    pub(super) async fn async_match_pages(&self) -> R<Outcome> {
        let mut runs = Vec::new();
        for lang in ["zh-CN", "en-US"] {
            let detail = self
                .with_page(
                    "matches-table",
                    OpenOpts::main(1280, 900, lang),
                    async |tab: &Tab| {
                        tab.eval(include_str!("../../assets/async-match-pages.js"))
                            .await
                    },
                )
                .await?;
            let pass = !detail.items().is_empty()
                && detail.items().iter().all(|row| row.prop("pass").truthy());
            runs.push(jobj! { "lang" => lang, "pass" => pass, "detail" => detail });
        }
        Ok(Outcome {
            pass: runs.iter().all(|run| run.prop("pass").truthy()),
            detail: Value::Array(runs),
            expect: json::js("中英文：分页在途期间新增/清除追上最新修订，旧排序回包不覆盖新范围"),
        })
    }

    pub(super) async fn card_preview_removed(&self) -> R<Outcome> {
        let mut runs = Vec::new();
        for overlay in [false, true] {
            let mut opts = OpenOpts::main(1280, 900, "zh-CN");
            opts.page_overlay = overlay;
            opts.settings = jobj! { "clickThroughLocked" => false };
            let scenario = if overlay {
                "ovl-constructed"
            } else {
                "skin-save-preset"
            };
            let detail = self
                .with_page(scenario, opts, async |tab: &Tab| {
                    tab.eval(include_str!("../../assets/card-preview-removed.js"))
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
                "主窗组卡行无预览弹层且不发详情请求；悬浮层已退役旧预览弹层并走统一双栏关联浮层",
            ),
        })
    }
}
