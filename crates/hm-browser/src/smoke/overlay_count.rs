//! 覆盖窗数量不能被卡图吞掉；保留实际 WASM 行、皮肤契约与 CSS 层叠。

use super::checks::Outcome;
use super::{OpenOpts, Smoke};
use crate::browser::{Tab, R};
use crate::jobj;
use crate::json::{self, JsExt};
use serde_json::Value;

impl Smoke {
    pub(super) async fn overlay_count_contrast(&self) -> R<Outcome> {
        let mut runs = Vec::new();
        for (lang, width, height) in [("zh-CN", 1200, 900), ("en-US", 1366, 768)] {
            let mut opts = OpenOpts::main(width, height, lang);
            opts.page_overlay = true;
            let detail = self
                .with_page("ovl-constructed", opts, async |tab: &Tab| {
                    tab.eval(include_str!("../../assets/overlay-count-contrast.js"))
                        .await
                })
                .await?;
            runs.push(jobj! { "lang" => lang, "detail" => detail });
        }
        Ok(Outcome {
            pass: runs.iter().all(|run| run.at(&["detail", "pass"]).truthy()),
            detail: Value::Array(runs),
            expect: json::js("覆盖窗 ×1/×2：全部内置预设 × 默认/深面/浅面/白行/黑行 × .4/1 透明度 × 黑/白/缺图，中英数量对比度 ≥ 4.5，文本完整落在行内且水平不越出胶囊"),
        })
    }
}
