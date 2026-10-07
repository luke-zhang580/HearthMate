//! 「关于」对话框（F2-14；TS `ui/about.ts` + `ui/infoDialog.ts` 的 `showInfoDialog`）。
//!
//! 入口：状态页修复动作 `openAbout`（原型库过期 / 侧车偏移可疑）、侧栏版本号、更新横幅「查看」。宿主节点是壳挂的
//! `dialog#hm-info`（`feedback::InfoHost`：标题 / 正文宿主 / 动作行 + 常驻「关闭」）；正文每次打开前清空重铺，
//! 结构与 TS 逐元素相同：`p.about-version` → `h3.about-h` 目录 → 三行 `div.about-dir`（`span.k` + `code.v` +
//! `button.btn.ghost.xs`）→ 发行来源 → `ul.about-sources > li[data-source-key]` → 反馈方式；动作按钮
//! `button.btn.secondary[data-info-action]` 插在「关闭」之前。说明框是一次性内容，按 TS 的写法直接操作 DOM，
//! 不进响应式树。

use hm_contract::ipc::{AboutInfo, IpcOpenResult, IpcReply};
use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::{json, Value};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::JsCast;
use web_sys::{Document, Element, HtmlDialogElement, HtmlElement};

use super::actions::go_status_button;
use super::model::releases_url;
use crate::app::{app_version_label, AppCtx};
use crate::bridge;
use crate::feedback::{toast, ToastKind};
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
        let info =
            match bridge::cmd::<Value, IpcReply<AboutInfo>>("get-about-info", &Value::Null).await {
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

fn el(doc: &Document, tag: &str, class: &str, text: Option<&str>) -> Option<Element> {
    let node = doc.create_element(tag).ok()?;
    if !class.is_empty() {
        node.set_class_name(class);
    }
    if text.is_some() {
        node.set_text_content(text);
    }
    Some(node)
}

fn append(parent: &Element, child: Option<Element>) {
    if let Some(child) = child {
        let _appended = parent.append_child(&child);
    }
}

/// 按钮点击（一次性内容：回调交给 JS GC，同 leptos `request_animation_frame` 的 `into_js_value` 写法）。
fn on_click(node: &Element, run: impl FnMut() + 'static) {
    if let Some(button) = node.dyn_ref::<HtmlElement>() {
        let cb = Closure::<dyn FnMut()>::new(run).into_js_value();
        button.set_onclick(Some(cb.unchecked_ref()));
    }
}

/// 目录行：标签 + 路径（可选中复制）+「打开」（路径为空时禁用）。
fn dir_row(
    doc: &Document,
    dict: &I18n,
    label: &str,
    path: &str,
    kind: &'static str,
) -> Option<Element> {
    let row = el(doc, "div", "about-dir", None)?;
    append(&row, el(doc, "span", "k", Some(&dict.text(label))));
    append(
        &row,
        el(
            doc,
            "code",
            "v",
            Some(if path.is_empty() { "—" } else { path }),
        ),
    );
    let button = el(
        doc,
        "button",
        "btn ghost xs",
        Some(&dict.text("about.open")),
    )?;
    let _typed = button.set_attribute("type", "button");
    if path.is_empty() {
        let _disabled = button.set_attribute("disabled", "");
    }
    let failed = dict.text("about.openFailed");
    on_click(&button, move || {
        let failed = failed.clone();
        spawn_local(async move {
            let res =
                bridge::cmd::<Value, IpcOpenResult>("open-app-dir", &json!({ "kind": kind })).await;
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
    let Some(doc) = web_sys::window().and_then(|w| w.document()) else {
        return;
    };
    let dialog = doc
        .get_element_by_id("hm-info")
        .and_then(|d| d.dyn_into::<HtmlDialogElement>().ok());
    let close = doc
        .get_element_by_id("hm-info-close")
        .and_then(|d| d.dyn_into::<HtmlElement>().ok());
    let (Some(dialog), Some(title), Some(body), Some(actions), Some(close)) = (
        dialog,
        doc.get_element_by_id("hm-info-title"),
        doc.get_element_by_id("hm-info-body"),
        doc.get_element_by_id("hm-info-actions"),
        close,
    ) else {
        return;
    };
    let dict = ctx.tr.now();
    let opener = doc
        .active_element()
        .and_then(|e| e.dyn_into::<HtmlElement>().ok());

    title.set_text_content(Some(&dict.text("about.title")));
    body.set_text_content(None);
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
    append(&body, el(&doc, "p", "about-version", Some(&version_text)));
    let section = |key: &str| append(&body, el(&doc, "h3", "about-h", Some(&dict.text(key))));
    section("about.dirs");
    append(
        &body,
        dir_row(&doc, &dict, "about.dataDir", &info.data_dir, "data"),
    );
    append(
        &body,
        dir_row(&doc, &dict, "about.logsDir", &info.logs_dir, "logs"),
    );
    // IR-G3-04：许可证 / 第三方声明入口
    append(
        &body,
        dir_row(
            &doc,
            &dict,
            "about.licensesDir",
            &info.licenses_dir,
            "licenses",
        ),
    );
    section("about.release");
    let releases = releases_url(&info.update_repo);
    let release_text = match &releases {
        Some(url) => dict.format("about.releaseFrom", &[("url", url.as_str())]),
        None => dict.text("about.releaseNone"),
    };
    append(&body, el(&doc, "p", "", Some(&release_text)));
    section("about.sources");
    if let Some(list) = el(&doc, "ul", "about-sources", None) {
        for key in ABOUT_SOURCE_KEYS {
            if let Some(item) = el(&doc, "li", "", Some(&dict.text(key))) {
                let _keyed = item.set_attribute("data-source-key", key);
                let _appended = list.append_child(&item);
            }
        }
        let _appended = body.append_child(&list);
    }
    section("about.feedbackTitle");
    append(
        &body,
        el(&doc, "p", "", Some(&dict.text("about.feedbackHow"))),
    );

    // 动作按钮排在「关闭」之前；「关闭」常驻（TS showInfoDialog）
    while let Ok(Some(old)) = actions.query_selector("[data-info-action]") {
        old.remove();
    }
    // D3：更新源未配置时不给「检查更新」——那条路径整体禁用
    let mut acts: Vec<&'static str> = Vec::with_capacity(2);
    if releases.is_some() {
        acts.push("about.checkUpdates");
    }
    acts.push("about.feedback");
    let close_node: &web_sys::Node = close.as_ref();
    for key in acts {
        let Some(button) = el(&doc, "button", "btn secondary", Some(&dict.text(key))) else {
            continue;
        };
        let _typed = button.set_attribute("type", "button");
        let _keyed = button.set_attribute("data-info-action", key);
        let target = dialog.clone();
        on_click(&button, move || {
            target.close();
            if key == "about.checkUpdates" {
                go_settings(ctx, "set-updates");
            } else {
                go_status_button(ctx, "btn-export-diagnostics");
            }
        });
        let _inserted = actions.insert_before(&button, Some(close_node));
    }

    // 关闭后焦点回到触发元素（它已脱离文档时不动）；回调只管这一次打开
    let closing = dialog.clone();
    let on_close = Closure::<dyn FnMut()>::new(move || {
        closing.set_onclose(None);
        if let Some(opener) = opener.as_ref().filter(|o| o.is_connected()) {
            let _focused = opener.focus();
        }
    })
    .into_js_value();
    dialog.set_onclose(Some(on_close.unchecked_ref()));
    if !dialog.open() && dialog.show_modal().is_err() {
        let _opened = dialog.set_attribute("open", "");
    }
    let _focused = close.focus();
}
