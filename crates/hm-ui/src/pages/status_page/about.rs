//! 「关于」对话框（F2-14；TS `ui/about.ts` 的 `openAbout`）。
//!
//! 入口：状态页修复动作 `openAbout`（侧车偏移可疑）、侧栏版本号、更新横幅「查看」。经说明框
//! `feedback::show_info`（壳挂的 `dialog#hm-info`）打开；正文结构与 TS 逐元素相同：`p.about-version` →
//! `h3.about-h` 目录 → 三行 `div.about-dir`（`span.k` + `code.v` + `button.btn.ghost.xs`）→ 发行来源 →
//! `ul.about-sources > li[data-source-key]` → 反馈方式；动作「检查更新」（更新源合法时）/「反馈」由说明框插在
//! 「关闭」之前。

use hm_contract::ipc::{AboutInfo, IpcReply};
use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::{json, Value};
use web_sys::Element;

use super::model::releases_url;
use crate::app::{app_version_label, deep_link, AppCtx, Tab};
use crate::bridge;
use crate::feedback::{show_info, toast, InfoAction, InfoBody, ToastKind};
use crate::i18n::I18n;
use crate::pages::go_settings;

/// 数据来源与授权（D-11，顺序即显示顺序；TS `ABOUT_SOURCE_KEYS`）。
const ABOUT_SOURCE_KEYS: [&str; 6] = [
    "about.source.cards",
    "about.source.relatedCards",
    "about.source.firestone",
    "about.source.archetypes",
    "about.source.golden",
    "about.source.blizzard",
];

/// 回落用的版本号：帧里的 `hs.appVersion`（TS `fallbackVersion`）。
fn fallback_version(ctx: AppCtx) -> String {
    ctx.state.with_untracked(|s| {
        s.as_deref()
            .and_then(|s| s.hs.app_version.as_deref())
            .filter(|v| !v.is_empty())
            .map(app_version_label)
            .unwrap_or_default()
    })
}

/// 打开「关于」（TS `openAbout`）：宿主取不到信息时按帧里的版本号降级出框，其余标「—」。
pub(crate) fn open_about(ctx: AppCtx) {
    spawn_local(async move {
        let info = match bridge::cmd_reply_with(
            "get-about-info",
            &Value::Null,
            crate::tree_de::about_info,
        )
        .await
        {
            Ok(IpcReply::Data(info)) => info,
            Ok(IpcReply::Failed(_)) => AboutInfo::default(),
            Err(err) => {
                bridge::report_error("get-about-info", &err);
                AboutInfo::default()
            }
        };
        show(ctx, &info);
    });
}

fn append(parent: &Element, child: Option<Element>) {
    if let Some(child) = child {
        let _appended = parent.append_child(&child);
    }
}

/// 目录行：标签 + 路径（可选中复制）+「打开」（路径为空时禁用）。
fn dir_row(
    body: &InfoBody,
    dict: &I18n,
    label: &str,
    path: &str,
    kind: &'static str,
) -> Option<Element> {
    let row = body.el("div", "about-dir", None)?;
    append(&row, body.el("span", "k", Some(&dict.text(label))));
    append(&row, body.el("code", "v", Some(path)));
    let button = body.el("button", "btn ghost xs", Some(&dict.text("about.open")))?;
    let _typed = button.set_attribute("type", "button");
    if path.is_empty() {
        let _disabled = button.set_attribute("disabled", "");
    }
    let failed = dict.text("about.openFailed");
    body.on_click(&button, move || {
        let failed = failed.clone();
        spawn_local(async move {
            let res = bridge::call("open-app-dir", json!({ "kind": kind }))
                .await
                .and_then(|v| {
                    bridge::decode_reply_with("open-app-dir", &v, crate::tree_de::open_result)
                });
            let ok = match res {
                Ok(reply) => reply.ok,
                Err(err) => {
                    bridge::report_error("open-app-dir", &err);
                    false
                }
            };
            if !ok {
                toast(ToastKind::Err, failed);
            }
        });
    });
    let _appended = row.append_child(&button);
    Some(row)
}

fn show(ctx: AppCtx, info: &AboutInfo) {
    let dict = ctx.tr.now();
    let version = if info.version.is_empty() {
        fallback_version(ctx)
    } else {
        info.version.clone()
    };
    let or_dash = |s: &str| {
        if s.is_empty() {
            "—".to_owned()
        } else {
            s.to_owned()
        }
    };
    let commit = or_dash(&info.commit);
    let date = or_dash(&info.build_date);
    let version_text = dict.format(
        "about.version",
        &[
            ("v", version.as_str()),
            ("commit", commit.as_str()),
            ("date", date.as_str()),
        ],
    );
    let releases = releases_url(&info.update_repo);
    let release_text = match &releases {
        Some(url) => dict.format("about.releaseFrom", &[("url", url.as_str())]),
        None => dict.text("about.releaseNone"),
    };

    // 动作排在「关闭」之前（TS 先「检查更新」后「反馈」）；D3：更新源未配置时不给「检查更新」——那条路径整体禁用
    let mut actions = Vec::with_capacity(2);
    if releases.is_some() {
        actions.push(InfoAction::new("about.checkUpdates", true, move || {
            go_settings(ctx, "set-updates");
        }));
    }
    // 切到首页、滚到快捷操作里的「导出诊断包」并高亮
    actions.push(InfoAction::new("about.feedback", true, move || {
        deep_link(
            ctx,
            Tab::Status,
            Some(super::home::EXPORT_DIAGNOSTICS_ID.to_owned()),
        );
    }));

    show_info(
        &dict.text("about.title"),
        |body| {
            body.paragraph(&version_text, "about-version");
            let section = |key: &str| body.heading(&dict.text(key), "about-h");
            section("about.dirs");
            body.push(dir_row(
                body,
                &dict,
                "about.dataDir",
                &info.data_dir,
                "data",
            ));
            body.push(dir_row(
                body,
                &dict,
                "about.logsDir",
                &info.logs_dir,
                "logs",
            ));
            // IR-G3-04：许可证 / 第三方声明入口
            body.push(dir_row(
                body,
                &dict,
                "about.licensesDir",
                &info.licenses_dir,
                "licenses",
            ));
            section("about.release");
            body.paragraph(&release_text, "");
            section("about.sources");
            if let Some(list) = body.el("ul", "about-sources", None) {
                for key in ABOUT_SOURCE_KEYS {
                    if let Some(item) = body.el("li", "", Some(&dict.text(key))) {
                        let _keyed = item.set_attribute("data-source-key", key);
                        let _appended = list.append_child(&item);
                    }
                }
                body.push(Some(list));
            }
            section("about.feedbackTitle");
            body.paragraph(&dict.text("about.feedbackHow"), "");
        },
        actions,
    );
}
