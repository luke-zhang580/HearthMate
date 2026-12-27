//! `hm-browser cascade-smoke`：主窗「真层叠」冒烟套件。
//! 来源：旧版 `scripts/cascade-smoke/{run,harness,server,summarize,measure}.mjs`。
//!
//! 起真实 Chromium 加载**已构建**的渲染层（`dist/tauri`），替身 Tauri 的 IPC 面（`crates/hm-browser/assets/tauri-mock.js`，
//! 原样注入、不改），核对不做布局的 DOM 模拟量不到的层叠 / 布局回归：主窗与悬浮层几何，
//! 条数以 [`checks::CHECKS`] 为准、不在注释里写死；另有 WASM 悬浮层（`overlay.html`）接线场景
//! （[`wovl`] 及其子模块）、主窗设置页接线场景（[`wmain`]）与 boot.js / 主窗样式补锁场景（[`tsport_b`]）。
//!
//! 主窗：开 `crates/hm-app/tauri.conf.json` 的主窗——只能是 WASM 主窗 `index.html`。
//! 悬浮层几何五条开 hm-ui 悬浮层页 `overlay.html`（唯一的悬浮层页）。
//! WASM 设置页的行由宿主 `get-settings-ui-schema` 下发；标记 `needs_settings_schema` 的检查
//! 要 `HM_SMOKE_SETTINGS_SCHEMA=<settings_ui_schema() 产出的 JSON>`。没给时记 SKIP
//!（`skip: true`，不算失败；汇总时每条发 `::warning`）。
//! 输出：`<out>/summary.json`（每条 `{id, title, pass, skip?, detail, expect?}`）+ 控制台逐条 PASS / FAIL / SKIP；退出码：任一断言未过 → 1，
//! 产物缺页 → 2。`summarize` 子命令把 summary.json 写成作业摘要 + 注解。
//!
//! ## 模块导航（按职责）
//!
//! 部分模块名沿用了历史批次标识以保持锁与文档引用稳定，实际职责如下：
//!
//! | 模块 | 职责 |
//! | --- | --- |
//! | [`checks`] / [`scenarios`] / [`summary`] | 检查注册表（`CHECKS`）、场景与真实词典构造、`summary.json` 与作业摘要输出 |
//! | [`layout`] / [`skin_preview`] / [`async_ui`] / [`tooltips`] | 主窗样式表与设置页双列布局、皮肤预览对比度、异步 IPC 生命周期、双窗提示原位更新 |
//! | [`tsport_b`] | 主窗/悬浮层共用启动脚本 `boot.js`（皮肤缓存、故障兜底）与主窗中文最小字号/窄宽布局 |
//! | [`wmain`] | WASM 主窗设置页接线（schema 拉取失败/重试、写回退、皮肤拒绝提示、主播块显隐） |
//! | [`wovl`] / [`wovl_hit`] / [`wovl_lock`] / [`wovl_arena`] | WASM 悬浮层基础接线、命中矩形与 panic 恢复、锁定角标与切语言、竞技场三选一拖柄复位 |
//! | `wovl_ovlpre1`（`wovl` 子模块） | 悬浮层 `html[lang]` 跟帧与样式纪元（强制配色、切语言手牌标记与副标题重删） |
//! | `wovl_pg`（`wovl` 子模块） | 悬浮层卡名截断自绘 tip 与原生 `title` 暂存/恢复、真鼠标悬停 |
//! | `wovl_layout` / `wovl_layout2`（`wovl` 子模块） | 悬浮层计算样式与几何（第一批：锁态/手牌/留牌；第二批：战棋/设置变更/竞技场三选一） |
//! | `wovl_mulligan` / `wovl_rebuild` / `wovl_subchips`（`wovl` 子模块） | 留牌舞台混合统计对齐、本地子树重建锚点与高亮重涂、面板头部副标题胶囊重删 |
//! | [`highlights`] / `overlay_count` / `overlay_names` / `overlay_states` | D63 真实宿主高亮投影、覆盖窗数量/卡名色与排除/已见/关联状态回归 |

pub mod async_ui;
pub mod checks;
mod highlights;
mod layout;
mod overlay_count;
mod overlay_names;
mod overlay_states;
pub mod scenarios;
mod skin_preview;
pub mod summary;
pub mod tooltips;
pub mod tsport_b;
pub mod wmain;
pub mod wovl;
mod wovl_arena;
pub mod wovl_hit;
pub mod wovl_lock;

use std::path::{Path, PathBuf};

use crate::browser::{Ctx, PageOpts, Session, Tab, R};
use crate::jobj;
use crate::json::{self, JsExt};
use serde_json::Value;

/// 宿主替身：原样注入（早于页面任何脚本执行）。
const MOCK_JS: &str = include_str!("../../assets/tauri-mock.js");

/// 主窗页（相对 frontendDist；`xtask/src/main_window.rs` 的 `MAIN_PAGE`）：WASM 主窗。
const MAIN_PAGE: &str = "index.html";
/// 悬浮层 / 独立面板页（相对 frontendDist 根；`xtask/src/main_window.rs` 的 `OVERLAY_PAGE`）：hm-ui 悬浮层页。
pub const OVERLAY_PAGE: &str = "overlay.html";
const TAURI_CONF: &str = "crates/hm-app/tauri.conf.json";

/// tauri.conf.json 的主窗 `url` 必须是 [`MAIN_PAGE`]（`xtask/src/main_window.rs` 的 `main_page` / `assert_main_page`）。
fn conf_main_page(repo: &Path) -> R<&'static str> {
    let conf = scenarios::load_json(repo, TAURI_CONF)?;
    let windows = conf.at(&["app", "windows"]);
    if !matches!(windows, Value::Array(_)) {
        return Err(format!("{TAURI_CONF} 缺 app.windows"));
    }
    let main = windows
        .items()
        .iter()
        .find(|w| w.prop("label").as_str() == Some("main"))
        .ok_or_else(|| format!("{TAURI_CONF} 的 app.windows 里没有 label=\"main\" 的窗口"))?;
    let url = main.prop("url").as_str().unwrap_or("index.html");
    let clean = url
        .trim_start_matches('/')
        .split(['?', '#'])
        .next()
        .unwrap_or_default();
    if clean == MAIN_PAGE {
        return Ok(MAIN_PAGE);
    }
    Err(format!(
        "{TAURI_CONF} 的主窗 url「{url}」不是 WASM 主窗（{MAIN_PAGE}）"
    ))
}

/// `with_page` 的开页参数。
pub struct OpenOpts {
    pub page_overlay: bool,
    pub lang: String,
    pub width: i64,
    pub height: i64,
    pub light: bool,
    pub settings: Value,
    pub query: Option<String>,
}

impl OpenOpts {
    pub fn main(width: i64, height: i64, lang: &str) -> Self {
        Self {
            page_overlay: false,
            lang: lang.to_owned(),
            width,
            height,
            light: false,
            settings: jobj! {},
            query: None,
        }
    }
}

pub struct Smoke {
    repo: PathBuf,
    origin: String,
    session: Session,
    main_page: &'static str,
    schema: Option<Value>,
}

impl Smoke {
    /// 新上下文、注入场景与替身、开页、等稳定、量、关页。
    pub async fn with_page<T>(
        &self,
        name: &str,
        opts: OpenOpts,
        f: impl AsyncFnOnce(&Tab) -> R<T>,
    ) -> R<T> {
        let mut sc = scenarios::scenario(name, &self.repo, &opts.lang, &opts.settings)?;
        // 全屏悬浮层窗口跟炉石客户区：帧里的 `hs.hsWindow` 按本次视口写（独立面板窗不动，见 `follow_viewport`）
        if opts.page_overlay && opts.query.is_none() {
            scenarios::follow_viewport(&mut sc, opts.width, opts.height);
        }
        if let Some(schema) = &self.schema {
            sc.set("settingsUiSchema", schema.clone());
        }
        let locale = sc.at(&["state", "lang"]);
        let locale = if locale.is_nullish() {
            "zh-CN".to_owned()
        } else {
            locale.js_string()
        };
        let tab = self
            .session
            .new_tab(&PageOpts {
                width: opts.width,
                height: opts.height,
                color_scheme: if opts.light { "light" } else { "dark" },
                locale: Some(locale),
                timezone: Some("Asia/Shanghai"),
                init_scripts: vec![
                    format!("window.__HM_SCENARIO__ = {};", sc.to_compact()),
                    MOCK_JS.to_owned(),
                ],
                // 悬浮层页收日志：据此认出「宿主帧不符合契约」或 fatal init 造成的空页面，防止假绿。
                collect_logs: opts.page_overlay,
            })
            .await?;
        let html = if opts.page_overlay {
            OVERLAY_PAGE
        } else {
            self.main_page
        };
        let qs = opts
            .query
            .as_deref()
            .map_or_else(String::new, |q| format!("?{q}"));
        let url = format!("{}/{html}{qs}", self.origin);
        let result = async {
            tab.goto(&url).await?;
            tab.settle(250).await?;
            f(&tab).await
        }
        .await;
        self.session.close_tab(tab).await;
        result
    }
}

/// 子命令公共参数。
pub struct Args {
    pub repo: PathBuf,
    pub dist: Option<PathBuf>,
    pub out: Option<PathBuf>,
    pub rest: Vec<String>,
}

impl Args {
    fn dist(&self) -> PathBuf {
        self.dist
            .clone()
            .unwrap_or_else(|| self.repo.join("dist/tauri"))
    }

    fn out(&self) -> PathBuf {
        self.out
            .clone()
            .unwrap_or_else(|| self.repo.join("target/cascade-smoke"))
    }
}

/// 设置页宿主元数据：`HM_SMOKE_SETTINGS_SCHEMA` 指向宿主 `settings_ui_schema()` 真实产出的 JSON；没给为 None。
fn settings_schema() -> R<Option<Value>> {
    match std::env::var_os("HM_SMOKE_SETTINGS_SCHEMA") {
        Some(p) if !p.is_empty() => {
            let path = PathBuf::from(p);
            let text = std::fs::read_to_string(&path).ctx(&format!("读 {}", path.display()))?;
            Ok(Some(
                json::parse(&text).ctx(&format!("解析 {}", path.display()))?,
            ))
        }
        _ => Ok(None),
    }
}

/// CI 环境：`CI` 或 `GITHUB_ACTIONS` 非空（GitHub Actions 两个都设；其它 CI 多半设 `CI`）。`var` 是读环境变量的口子，
/// 单测传假环境，不改进程环境（并行用例互相干扰）。
fn in_ci(var: impl Fn(&str) -> Option<std::ffi::OsString>) -> bool {
    ["CI", "GITHUB_ACTIONS"]
        .into_iter()
        .any(|k| var(k).is_some_and(|v| !v.is_empty()))
}

/// [`in_ci`] 的真环境口子（具名函数而不是闭包：`std::env::var_os` 是泛型函数，不能直接当 `Fn(&str)` 传）。
fn process_env(key: &str) -> Option<std::ffi::OsString> {
    std::env::var_os(key)
}

/// 解析 `HM_SMOKE_ONLY`（`raw` 为 None＝未设）：逗号分隔、去空白、丢空项。CI 下只要设了非空值就报错——只跑几条的
/// summary 顶不了整套门禁（summarize 另核条数，见 [`summary::summarize`]）。
fn smoke_only_ids(raw: Option<&str>, ci: bool) -> Result<Vec<String>, String> {
    let raw = raw.unwrap_or_default();
    if ci && !raw.is_empty() {
        return Err(format!(
            "CI 下不许设 HM_SMOKE_ONLY（当前「{raw}」）：它只跑指定场景，整套冒烟是门禁；本机定位单条失败时再用"
        ));
    }
    Ok(raw
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect())
}

/// 跑全部断言，返回退出码。
pub async fn run(args: &Args) -> R<i32> {
    // 只跑指定场景（定位单条失败用）：`HM_SMOKE_ONLY=A10-W-25,IR-H-01`，逗号分隔、按 id 精确匹配；未设或空串跑全部。
    // 用了它时 summary 只含选中的几条，退出码照常（选中的有 FAIL 即非 0），不能拿来顶整套门禁：CI 下直接报错退出
    // （见 [`smoke_only_ids`]；工作流里写它另由 xtask 的锁拦）。先于构建检查与起浏览器判，几秒内就红
    let only = match smoke_only_ids(
        std::env::var("HM_SMOKE_ONLY").ok().as_deref(),
        in_ci(process_env),
    ) {
        Ok(ids) => ids,
        Err(e) => {
            eprintln!("[cascade-smoke] {e}");
            return Ok(2);
        }
    };
    let dist = args.dist();
    let main_page = conf_main_page(&args.repo)?;
    for page in [main_page, OVERLAY_PAGE] {
        if !dist.join(page).is_file() {
            eprintln!(
                "[cascade-smoke] {} 不存在——先构建前端产物（`cargo xtask build-ui && cargo xtask stage-tauri`），\
                 或用 --dist 指向已装配的 frontendDist",
                dist.join(page).display()
            );
            return Ok(2);
        }
    }
    let schema = settings_schema()?;
    let out_dir = args.out();
    let _ = std::fs::remove_dir_all(&out_dir);
    std::fs::create_dir_all(&out_dir).ctx(&format!("建 {}", out_dir.display()))?;

    let server = crate::server::start(&dist, 0, false).await?;
    let session = Session::launch().await?;
    let smoke = Smoke {
        repo: args.repo.clone(),
        origin: server.origin.clone(),
        session,
        main_page,
        schema,
    };
    println!("[cascade-smoke] 主窗：{main_page}，悬浮层：{OVERLAY_PAGE}");
    if !only.is_empty() {
        println!("[cascade-smoke] HM_SMOKE_ONLY：只跑 {}", only.join(", "));
    }
    let mut results = Vec::new();
    for check in checks::CHECKS {
        if !only.is_empty() && !only.iter().any(|id| id == check.id) {
            continue;
        }
        if check.needs_settings_schema && smoke.schema.is_none() {
            results.push(jobj! {
                "id" => check.id,
                "title" => check.title,
                "pass" => false,
                "skip" => true,
                "detail" => jobj! {
                    "reason" => "WASM 设置页的行由宿主 get-settings-ui-schema 下发，替身没有这份回包：\
                                 设 HM_SMOKE_SETTINGS_SCHEMA=<settings_ui_schema() 产出的 JSON> 再跑",
                },
                "expect" => "（未跑）",
            });
            continue;
        }
        let head = jobj! { "id" => check.id, "title" => check.title };
        let row = match smoke.run_check(check.run).await {
            Ok(o) => {
                head.spread(jobj! { "pass" => o.pass, "detail" => o.detail, "expect" => o.expect })
            }
            Err(e) => head.spread(jobj! { "pass" => false, "detail" => jobj! { "error" => e } }),
        };
        results.push(row);
    }
    let Smoke { session, .. } = smoke;
    session.close().await;
    drop(server);

    let results = Value::Array(results);
    let summary_file = out_dir.join("summary.json");
    std::fs::write(
        &summary_file,
        results.stringify_indent(2).unwrap_or_default(),
    )
    .ctx(&format!("写 {}", summary_file.display()))?;
    let (mut bad, mut skipped) = (0, 0);
    for r in results.items() {
        let mark = if r.prop("pass").truthy() {
            "PASS"
        } else if r.prop("skip").truthy() {
            "SKIP"
        } else {
            "FAIL"
        };
        if r.prop("skip").truthy() {
            skipped += 1;
        } else if !r.prop("pass").truthy() {
            bad += 1;
        }
        println!(
            "[{mark}] {} {}",
            r.prop("id").js_string(),
            r.prop("title").js_string()
        );
        let expect = r.prop("expect");
        println!(
            "       期望: {}",
            if expect.is_nullish() {
                String::new()
            } else {
                expect.js_string()
            }
        );
        println!("       实测: {}", r.prop("detail").to_compact());
    }
    let ran = results.len() - skipped;
    println!(
        "\ncascade-smoke: {}/{ran} passed{}",
        ran - bad,
        if skipped > 0 {
            format!("，{skipped} 条 SKIP")
        } else {
            String::new()
        }
    );
    Ok(i32::from(bad > 0))
}

/// `summarize`：把 summary.json 写成作业摘要 + 注解（`SMOKE_OUTCOME` 是「跑」那一步的结论）。
pub fn summarize(args: &Args) -> i32 {
    summary::cli(&args.out().join("summary.json"))
}

/// `probe`：单场景量取（调试 / 复现用）。
/// 参数：`<scenario> <lang> <w> <h> <theme> '<js 表达式>' [actions]`，actions 用 `;;` 分隔的 `click::<sel>` / `eval::<js>`。
pub async fn probe(args: &Args) -> R<i32> {
    let a = &args.rest;
    let (Some(name), Some(expr)) = (a.first(), a.get(5)) else {
        eprintln!("用法: hm-browser cascade-smoke probe <scenario> <lang> <w> <h> <theme> '<js 表达式>' [actions]");
        return Ok(2);
    };
    let lang = a.get(1).map_or("zh-CN", String::as_str);
    let num = |i: usize, def: i64| {
        a.get(i)
            .and_then(|v| v.parse().ok())
            .filter(|v| *v != 0)
            .unwrap_or(def)
    };
    let (w, h) = (num(2, 1280), num(3, 800));
    let light = a.get(4).map(String::as_str) == Some("light");
    let actions = a.get(6).cloned().unwrap_or_default();
    let main_page = conf_main_page(&args.repo)?;
    let server =
        crate::server::start_with_art(&args.dist(), 0, false, default_probe_art_dir()).await?;
    let session = Session::launch().await?;
    let smoke = Smoke {
        repo: args.repo.clone(),
        origin: server.origin.clone(),
        session,
        main_page,
        schema: settings_schema()?,
    };
    let opts = OpenOpts {
        page_overlay: name.starts_with("ovl-"),
        light,
        ..OpenOpts::main(w, h, lang)
    };
    let res = smoke
        .with_page(name, opts, async |tab: &Tab| {
            for act in actions.split(";;").filter(|s| !s.is_empty()) {
                let mut parts = act.splitn(2, "::");
                let kind = parts.next().unwrap_or_default();
                let sel = parts.next().unwrap_or_default();
                match kind {
                    "click" => tab.click(sel, false).await?,
                    "hover" => {
                        let pt = tab
                            .eval(&format!(
                                "(() => {{ const el = document.querySelector({}); if (!el) return null; \
                                 const r = el.getBoundingClientRect(); return {{ x: r.left + r.width / 2, y: r.top + r.height / 2 }}; }})()",
                                serde_json::to_string(sel).unwrap_or_default()
                            ))
                            .await?;
                        if !pt.is_nullish() {
                            wovl::mouse(tab, "mouseMoved", pt.prop("x").num(), pt.prop("y").num(), 0).await?;
                        }
                    }
                    "wait" => {
                        let ms = sel.parse::<u64>().unwrap_or(200);
                        crate::browser::sleep(ms).await;
                    }
                    "screenshot" => {
                        tab.screenshot(std::path::Path::new(sel)).await?;
                    }
                    "eval" => {
                        tab.eval(sel).await?;
                    }
                    _ => {}
                }
                crate::browser::sleep(300).await;
            }
            tab.settle(150).await?;
            tab.eval(expr).await
        })
        .await;
    let Smoke { session, .. } = smoke;
    session.close().await;
    drop(server);
    let res = res?;
    println!(
        "{}",
        res.stringify_indent(1)
            .unwrap_or_else(|| "undefined".to_owned())
    );
    Ok(0)
}

/// `dump-scenario <name> [lang] [settings-json]`：打印注入页面的场景 JSON。
pub fn dump_scenario(args: &Args) -> R<i32> {
    let Some(name) = args.rest.first() else {
        eprintln!("用法: hm-browser cascade-smoke dump-scenario <scenario> [lang] [settings-json]");
        return Ok(2);
    };
    let lang = args.rest.get(1).map_or("zh-CN", String::as_str);
    let settings = match args.rest.get(2) {
        Some(s) => json::parse(s).ctx("settings-json")?,
        None => jobj! {},
    };
    let sc = scenarios::scenario(name, &args.repo, lang, &settings)?;
    println!("{}", sc.to_compact());
    Ok(0)
}

/// `serve [--root <dir>] [--port 4790]`：只起静态服务。
pub async fn serve(args: &Args) -> R<i32> {
    let mut root = args.dist();
    let mut port = 4790u16;
    let mut it = args.rest.iter();
    while let Some(flag) = it.next() {
        match flag.as_str() {
            "--root" => root = PathBuf::from(it.next().cloned().unwrap_or_default()),
            "--port" => port = it.next().and_then(|p| p.parse().ok()).unwrap_or(port),
            other => return Err(format!("未知参数 {other}")),
        }
    }
    let server = crate::server::start_with_art(&root, port, false, default_probe_art_dir()).await?;
    println!(
        "cascade-smoke static server: {} (root {})",
        server.origin,
        root.display()
    );
    std::future::pending::<()>().await;
    Ok(0)
}

fn default_probe_art_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("HM_PROBE_ART_DIR") {
        let p = PathBuf::from(dir);
        return (!p.as_os_str().is_empty() && p.is_dir()).then_some(p);
    }
    std::env::var_os("APPDATA")
        .map(|base| {
            PathBuf::from(base)
                .join("HearthMate")
                .join("cards")
                .join("art")
        })
        .filter(|p| p.is_dir())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsString;

    fn env(pairs: &'static [(&'static str, &'static str)]) -> impl Fn(&str) -> Option<OsString> {
        move |k: &str| {
            pairs
                .iter()
                .find(|(n, _)| *n == k)
                .map(|(_, v)| OsString::from(*v))
        }
    }

    #[test]
    fn ci_detected_from_ci_or_github_actions() {
        assert!(in_ci(env(&[("CI", "true")])));
        assert!(in_ci(env(&[("GITHUB_ACTIONS", "true")])));
        assert!(in_ci(env(&[("CI", ""), ("GITHUB_ACTIONS", "1")])));
        assert!(!in_ci(env(&[])));
        // 设成空串不算
        assert!(!in_ci(env(&[("CI", ""), ("GITHUB_ACTIONS", "")])));
    }

    #[test]
    fn smoke_only_parses_ids_locally() {
        assert_eq!(smoke_only_ids(None, false), Ok(vec![]));
        assert_eq!(smoke_only_ids(Some(""), false), Ok(vec![]));
        assert_eq!(
            smoke_only_ids(Some(" A10-W-25 ,,IR-H-01 "), false),
            Ok(vec!["A10-W-25".to_owned(), "IR-H-01".to_owned()])
        );
    }

    #[test]
    fn smoke_only_is_an_error_in_ci() {
        let err = smoke_only_ids(Some("IR-H-01"), true).unwrap_err();
        assert!(err.contains("HM_SMOKE_ONLY"), "{err}");
        // 只有逗号也算设了（CI 里写它本身就不对）
        assert!(smoke_only_ids(Some(","), true).is_err());
        // 未设 / 空串照常跑全部
        assert_eq!(smoke_only_ids(None, true), Ok(vec![]));
        assert_eq!(smoke_only_ids(Some(""), true), Ok(vec![]));
    }
}
