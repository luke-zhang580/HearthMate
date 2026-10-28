//! `hm-browser cascade-smoke`：主窗「真层叠」冒烟套件（替代 `scripts/cascade-smoke/{run,harness,server,summarize,measure}.mjs`）。
//!
//! 起真实 Chromium 加载**已构建**的渲染层（`dist/tauri`），替身 Tauri 的 IPC 面（`crates/hm-browser/assets/tauri-mock.js`，
//! 原样注入、不改），核对 happy-dom 量不到的层叠 / 布局回归：主窗与悬浮层几何（起于 JS 版的主窗 15 + 悬浮层 5 条），条数以 [`checks::CHECKS`] 为准、不在注释里写死；另有 A10 W-ovl 的 WASM 悬浮层（`overlay.html`）接线场景（[`wovl`] 及其子模块）、W-main / W-main2 的主窗设置页接线场景（[`wmain`]）与删 TS 前补锁场景（[`tsport_b`]）。
//!
//! 主窗（r13 w3-switch；r15 删 TS 主窗）：开 `crates/hm-app/tauri.conf.json` 的主窗——只能是 WASM 主窗 `index.html`；
//! r13 的 `--main ts`（`HM_SMOKE_MAIN=ts`）对照随 TS 主窗删除（同 harness.mjs）。悬浮层几何五条开 hm-ui 悬浮层页
//! `overlay.html`（r15 起唯一的悬浮层，TS 的 `renderer/overlay.html` 已删；DOM / 类名与 TS 1:1，选择器不变）。
//! WASM 设置页的行由宿主 `get-settings-ui-schema` 下发：设置页 11 条（IR2-E 4 条 + A10-W-04 ~ 06、11 ~ 13、31）要 `HM_SMOKE_SETTINGS_SCHEMA=<settings_ui_schema() 产出的
//! JSON>`，没给时记 SKIP（`skip: true`，不算失败；汇总时每条发 `::warning`）。
//! 输出：`<out>/summary.json`（与 JS 版同构，键序相同）+ 控制台逐条 PASS / FAIL / SKIP；退出码：任一断言未过 → 1，
//! 产物缺页 → 2。`summarize` 子命令把 summary.json 写成作业摘要 + 注解（同 summarize.mjs）。

pub mod async_ui;
pub mod checks;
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
pub mod wovl_hit;
pub mod wovl_lock;

use std::path::{Path, PathBuf};

use crate::browser::{Ctx, PageOpts, Session, Tab, R};
use crate::jobj;
use crate::json::J;

/// 宿主替身：原样注入（早于页面任何脚本执行）。
const MOCK_JS: &str = include_str!("../../assets/tauri-mock.js");

/// 主窗页（相对 frontendDist；`scripts/lib/mainWindow.mjs` 的 `MAIN_PAGE`）：WASM 主窗。
const MAIN_PAGE: &str = "index.html";
/// r15 已删除的 TS 主窗页（`REMOVED_TS_MAIN_PAGE`）：只用来把 r13 的「一行回退」写法报成可读的错。
const REMOVED_TS_MAIN_PAGE: &str = "renderer/index.html";
/// 悬浮层 / 独立面板页（相对 frontendDist 根；`scripts/lib/mainWindow.mjs` 的 `OVERLAY_PAGE`）：hm-ui 悬浮层页。
/// r15 起是唯一的悬浮层页（TS 的 `renderer/overlay.html` 已删）。
pub const OVERLAY_PAGE: &str = "overlay.html";
const TAURI_CONF: &str = "crates/hm-app/tauri.conf.json";

/// tauri.conf.json 的主窗 `url` 必须是 [`MAIN_PAGE`]（`scripts/lib/mainWindow.mjs` 的 mainPage / assertMainPage）。
fn conf_main_page(repo: &Path) -> R<&'static str> {
    let conf = scenarios::load_json(repo, TAURI_CONF)?;
    let windows = conf.at(&["app", "windows"]);
    if !matches!(windows, J::Arr(_)) {
        return Err(format!("{TAURI_CONF} 缺 app.windows"));
    }
    let main = windows
        .items()
        .iter()
        .find(|w| w.get("label").as_str() == Some("main"))
        .ok_or_else(|| format!("{TAURI_CONF} 的 app.windows 里没有 label=\"main\" 的窗口"))?;
    let url = main.get("url").as_str().unwrap_or("index.html");
    let clean = url
        .trim_start_matches('/')
        .split(['?', '#'])
        .next()
        .unwrap_or_default();
    if clean == MAIN_PAGE {
        return Ok(MAIN_PAGE);
    }
    if clean == REMOVED_TS_MAIN_PAGE {
        return Err(format!(
            "{TAURI_CONF} 的主窗 url「{url}」是 r15 已删除的 TS 主窗页——一行回退已不可用，\
             回退需 revert 删除 TS 主窗的提交（docs/rust/main-window-switch.md §4）"
        ));
    }
    Err(format!(
        "{TAURI_CONF} 的主窗 url「{url}」不是 WASM 主窗（{MAIN_PAGE}）"
    ))
}

/// summary.json 每条的 `main` 字段（summarize 读来写进作业摘要）：r15 起主窗只有 WASM 一种，恒为 `wasm`。
/// 先按 tauri.conf.json 核主窗页；`--main` / `HM_SMOKE_MAIN` 只认 `wasm`（r13 的 `ts` 对照随 TS 主窗删除）。
pub fn main_build(flag: Option<&str>, repo: &Path) -> R<&'static str> {
    let env = std::env::var("HM_SMOKE_MAIN")
        .ok()
        .filter(|s| !s.is_empty());
    if let Some(want) = flag.map(str::to_owned).or(env) {
        if want != "wasm" {
            return Err(format!(
                "cascade-smoke 的主窗只认 wasm（实得「{want}」；r15 起 TS 主窗已删）"
            ));
        }
    }
    conf_main_page(repo)?;
    Ok("wasm")
}

/// 开页参数（run.mjs `withPage` 的 opts）。
pub struct OpenOpts {
    pub page_overlay: bool,
    pub lang: String,
    pub width: i64,
    pub height: i64,
    pub light: bool,
    pub settings: J,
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
            settings: J::obj(),
            query: None,
        }
    }
}

pub struct Smoke {
    repo: PathBuf,
    origin: String,
    session: Session,
    main_build: &'static str,
    main_page: &'static str,
    schema: Option<J>,
}

/// 主窗「旧版加密凭据」首启提示的已提示标记（`crates/hm-ui/src/pages/status_page/sidebar.rs` 的 `LEGACY_SECRET_NOTICE_KEY`）。
const LEGACY_SECRET_SHOWN_JS: &str =
    "try { localStorage.setItem('hm.legacySecretNoticeShown', '1'); } catch (_) {}";

impl Smoke {
    /// run.mjs `withPage` + harness.mjs `openScenario`：新上下文、注入场景与替身、开页、等稳定、量、关页。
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
                    // 外审 M7（k11 33e8bbd3）：样例快照 twitchSecretIssue = electron-ciphertext，主窗首次检测到会弹一次常驻
                    // toast，盖住底部的按钮（gate @0e4dc802 W-04 / W-06「命中的是别的元素」）。冒烟当作已提示过
                    LEGACY_SECRET_SHOWN_JS.to_owned(),
                ],
                // 悬浮层页收日志：IR2-F 各条据此认出「宿主帧不符合契约」/ fatal init 的空页面（防假绿，hb-irf）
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
    pub main: Option<String>,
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
fn settings_schema() -> R<Option<J>> {
    match std::env::var_os("HM_SMOKE_SETTINGS_SCHEMA") {
        Some(p) if !p.is_empty() => {
            let path = PathBuf::from(p);
            let text = std::fs::read_to_string(&path).ctx(&format!("读 {}", path.display()))?;
            Ok(Some(
                J::parse(&text).ctx(&format!("解析 {}", path.display()))?,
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

/// 跑全部断言（run.mjs `main`），返回退出码。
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
    let build = main_build(args.main.as_deref(), &args.repo)?;
    let main_page = MAIN_PAGE;
    for page in [main_page, OVERLAY_PAGE] {
        if !dist.join(page).is_file() {
            eprintln!(
                "[cascade-smoke] {} 不存在——先构建前端产物（`cargo xtask build-ui && cargo xtask stage-tauri`，\
                 或 `cargo xtask build-ui && cargo xtask stage-tauri`）；或用 --dist 指向已装配的 frontendDist",
                dist.join(page).display()
            );
            return Ok(2);
        }
    }
    let schema = settings_schema()?;
    let out_dir = args.out();
    let _ = std::fs::remove_dir_all(&out_dir);
    std::fs::create_dir_all(&out_dir).ctx(&format!("建 {}", out_dir.display()))?;

    let server = crate::server::start(&dist, 0, main_page, false).await?;
    let session = Session::launch().await?;
    let smoke = Smoke {
        repo: args.repo.clone(),
        origin: server.origin.clone(),
        session,
        main_build: build,
        main_page,
        schema,
    };
    println!("[cascade-smoke] 主窗：{build}（{main_page}），悬浮层：{OVERLAY_PAGE}");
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
                "main" => smoke.main_build,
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
        let head = jobj! { "id" => check.id, "title" => check.title, "main" => smoke.main_build };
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

    let results = J::Arr(results);
    let summary_file = out_dir.join("summary.json");
    std::fs::write(
        &summary_file,
        results.stringify_indent(2).unwrap_or_default(),
    )
    .ctx(&format!("写 {}", summary_file.display()))?;
    let (mut bad, mut skipped) = (0, 0);
    for r in results.items() {
        let mark = if r.get("pass").truthy() {
            "PASS"
        } else if r.get("skip").truthy() {
            "SKIP"
        } else {
            "FAIL"
        };
        if r.get("skip").truthy() {
            skipped += 1;
        } else if !r.get("pass").truthy() {
            bad += 1;
        }
        println!(
            "[{mark}] {} {}",
            r.get("id").js_string(),
            r.get("title").js_string()
        );
        let expect = r.get("expect");
        println!(
            "       期望: {}",
            if expect.is_nullish() {
                String::new()
            } else {
                expect.js_string()
            }
        );
        println!("       实测: {}", r.get("detail").to_compact());
    }
    let ran = results.len() - skipped;
    println!(
        "\ncascade-smoke（主窗 {build}）: {}/{ran} passed{}",
        ran - bad,
        if skipped > 0 {
            format!("，{skipped} 条 SKIP")
        } else {
            String::new()
        }
    );
    Ok(i32::from(bad > 0))
}

/// `summarize`：同 summarize.mjs（`SMOKE_OUTCOME` 是「跑」那一步的结论）。
pub fn summarize(args: &Args) -> i32 {
    summary::cli(&args.out().join("summary.json"))
}

/// `probe`：单场景量取（同 scripts/cascade-smoke/measure.mjs，调试 / 复现用）。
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
    let build = main_build(args.main.as_deref(), &args.repo)?;
    let main_page = MAIN_PAGE;
    let server = crate::server::start(&args.dist(), 0, MAIN_PAGE, false).await?;
    let session = Session::launch().await?;
    let smoke = Smoke {
        repo: args.repo.clone(),
        origin: server.origin.clone(),
        session,
        main_build: build,
        main_page,
        schema: None,
    };
    let opts = OpenOpts {
        light,
        ..OpenOpts::main(w, h, lang)
    };
    let res = smoke
        .with_page(name, opts, async |tab: &Tab| {
            for act in actions.split(";;").filter(|s| !s.is_empty()) {
                let mut parts = act.split("::");
                let kind = parts.next().unwrap_or_default();
                let sel = parts.next().unwrap_or_default();
                match kind {
                    "click" => tab.click(sel, false).await?,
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

/// `dump-scenario <name> [lang] [settings-json]`：打印注入页面的场景 JSON（与 JS 版逐字对拍用）。
pub fn dump_scenario(args: &Args) -> R<i32> {
    let Some(name) = args.rest.first() else {
        eprintln!("用法: hm-browser cascade-smoke dump-scenario <scenario> [lang] [settings-json]");
        return Ok(2);
    };
    let lang = args.rest.get(1).map_or("zh-CN", String::as_str);
    let settings = match args.rest.get(2) {
        Some(s) => J::parse(s).ctx("settings-json")?,
        None => J::obj(),
    };
    let sc = scenarios::scenario(name, &args.repo, lang, &settings)?;
    println!("{}", sc.to_compact());
    Ok(0)
}

/// `serve [--root <dir>] [--port 4790]`：只起静态服务（同 `node scripts/cascade-smoke/server.mjs`）。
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
    main_build(args.main.as_deref(), &args.repo)?;
    let index = MAIN_PAGE;
    let server = crate::server::start(&root, port, index, false).await?;
    println!(
        "cascade-smoke static server: {} (root {})",
        server.origin,
        root.display()
    );
    std::future::pending::<()>().await;
    Ok(0)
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
