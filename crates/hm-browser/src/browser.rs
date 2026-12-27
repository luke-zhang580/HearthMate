//! 无头 Chrome 驱动（chromiumoxide / CDP），行为对齐 playwright-core 1.61.1：
//!
//! - 启动参数逐条照抄 Playwright 的 `chromiumSwitches()` + 无头四件套（`--headless --hide-scrollbars --mute-audio
//!   --blink-settings=…hover/pointer…`）+ `--no-sandbox`，再加 hm-browser 自带的 `--font-render-hinting=none --disable-gpu`；
//!   `--hide-scrollbars` 影响 clientWidth、`--blink-settings` 影响 `(hover)` / `(pointer)` 媒体查询，漏了会改排版；
//! - 每个场景一个新 browser context（同 `browser.newContext()`），建页后、导航前按 Playwright crPage 的顺序下发：
//!   焦点模拟、设备尺寸（屏幕 = 视口、dpr 1、横屏）、Accept-Language + locale、时区、无头缺省字体族
//!   （Linux：Times New Roman / Arial / Monospace…，`Page.setFontFamilies`）、媒体特性（深浅色、减少动效）、init 脚本；
//! - `evaluate` 在页面里 `JSON.stringify` 后带回（保序；非有限数另行标记），`click` 照 Playwright 的可操作性检查
//!   （存在 / 严格唯一 / 可见 / 可用 / 一帧内稳定 → 滚进视口 → 取内容四边形中点 → 命中自检 → 鼠标移动 + 按下 + 抬起）。

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use chromiumoxide::browser::{Browser, BrowserConfig};
use chromiumoxide::cdp::browser_protocol::browser::BrowserContextId;
use chromiumoxide::cdp::browser_protocol::target::{
    CreateBrowserContextParams, CreateTargetParams,
};
use chromiumoxide::cdp::browser_protocol::{dom, emulation, input, log, network, page as cdp_page};
use chromiumoxide::cdp::js_protocol::runtime;
use chromiumoxide::{Command, Page};
use futures::StreamExt;
use serde::de::DeserializeOwned;
use serde_json::{json, Value};
use tokio::task::JoinHandle;

use crate::json::{self, JsExt};

pub type R<T> = Result<T, String>;

/// 给错误加一段上下文。
pub trait Ctx<T> {
    fn ctx(self, what: &str) -> R<T>;
}

impl<T, E: std::fmt::Display> Ctx<T> for Result<T, E> {
    fn ctx(self, what: &str) -> R<T> {
        self.map_err(|e| format!("{what}: {e}"))
    }
}

/// Playwright 1.61.1 `chromiumSwitches()`（Linux、非 Android、未设 PLAYWRIGHT_LEGACY_SCREENSHOT），去掉前导 `--`。
const PLAYWRIGHT_SWITCHES: &[&str] = &[
    "disable-field-trial-config",
    "disable-background-networking",
    "disable-background-timer-throttling",
    "disable-backgrounding-occluded-windows",
    "disable-back-forward-cache",
    "disable-breakpad",
    "disable-client-side-phishing-detection",
    "disable-component-extensions-with-background-pages",
    "disable-component-update",
    "no-default-browser-check",
    "disable-default-apps",
    "disable-dev-shm-usage",
    "disable-edgeupdater",
    "disable-extensions",
    "disable-features=AvoidUnnecessaryBeforeUnloadCheckSync,BoundaryEventDispatchTracksNodeRemoval,\
DestroyProfileOnBrowserClose,DialMediaRouteProvider,GlobalMediaControls,HttpsUpgrades,LensOverlay,MediaRouter,\
PaintHolding,ThirdPartyStoragePartitioning,Translate,AutoDeElevate,RenderDocument,OptimizationHints,\
msForceBrowserSignIn,msEdgeUpdateLaunchServicesPreferredVersion",
    "enable-features=CDPScreenshotNewSurface",
    "allow-pre-commit-input",
    "disable-hang-monitor",
    "disable-ipc-flooding-protection",
    "disable-popup-blocking",
    "disable-prompt-on-repost",
    "disable-renderer-backgrounding",
    "force-color-profile=srgb",
    "metrics-recording-only",
    "no-first-run",
    "password-store=basic",
    "use-mock-keychain",
    "no-service-autorun",
    "export-tagged-pdf",
    "disable-search-engine-choice-screen",
    "unsafely-disable-devtools-self-xss-warnings",
    "edge-skip-compat-layer-relaunch",
    "disable-infobars",
    "disable-sync",
    // CDP 版 chromium 启动器额外加的
    "enable-unsafe-swiftshader",
    // headless: true
    "headless",
    "hide-scrollbars",
    "mute-audio",
    "blink-settings=primaryHoverType=2,availableHoverTypes=2,primaryPointerType=4,availablePointerTypes=4",
    // chromiumSandbox 未开
    "no-sandbox",
    // hm-browser 自带的两项
    "font-render-hinting=none",
    "disable-gpu",
    // 非持久上下文
    "no-startup-window",
];

/// 浏览器可执行文件：`HM_CHROMIUM` 优先，否则按 chromiumoxide 的探测（PATH 里的 chrome / chromium 等）。
fn chrome_executable() -> R<Option<PathBuf>> {
    match std::env::var_os("HM_CHROMIUM") {
        Some(p) if !p.is_empty() => {
            let p = PathBuf::from(p);
            if p.is_file() {
                Ok(Some(p))
            } else {
                Err(format!("HM_CHROMIUM={} 不是文件", p.display()))
            }
        }
        _ => Ok(None),
    }
}

/// 一个已启动的浏览器（同一时间只开一个）。
pub struct Session {
    browser: Browser,
    handler: JoinHandle<()>,
    user_data: PathBuf,
}

/// 开页参数（同 `browser.newContext()` 的那几项）。
pub struct PageOpts {
    pub width: i64,
    pub height: i64,
    /// `dark` / `light`
    pub color_scheme: &'static str,
    pub locale: Option<String>,
    pub timezone: Option<&'static str>,
    pub init_scripts: Vec<String>,
    /// 收集 console error / warning、pageerror、HTTP ≥ 400（measure 用）
    pub collect_logs: bool,
}

impl Session {
    pub async fn launch() -> R<Self> {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let user_data =
            std::env::temp_dir().join(format!("hm-browser-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(&user_data).ctx("建临时用户目录")?;
        let mut builder = BrowserConfig::builder()
            .with_head() // 无头参数由 PLAYWRIGHT_SWITCHES 自己给（不要 chromiumoxide 那套）
            .disable_default_args()
            .viewport(None) // 不要 chromiumoxide 的缺省 800×600 + 触屏模拟
            .user_data_dir(&user_data)
            .launch_timeout(Duration::from_secs(60))
            .request_timeout(Duration::from_secs(60))
            .args(PLAYWRIGHT_SWITCHES.iter().copied());
        if let Some(exe) = chrome_executable()? {
            builder = builder.chrome_executable(exe);
        }
        let config = builder
            .build()
            .map_err(|e| format!("找不到 Chrome / Chromium（{e}）；设 HM_CHROMIUM=<可执行文件>"))?;
        let (browser, mut handler) = Browser::launch(config).await.ctx("启动浏览器")?;
        let handler = tokio::spawn(async move {
            // 个别事件解析失败只影响那一条，连接断开时 next() 返回 None
            while handler.next().await.is_some() {}
        });
        Ok(Self {
            browser,
            handler,
            user_data,
        })
    }

    pub async fn close(mut self) {
        let _ = self.browser.close().await;
        let _ = self.browser.wait().await;
        self.handler.abort();
        let _ = std::fs::remove_dir_all(&self.user_data);
    }

    /// 新上下文 + 新页（about:blank），下发模拟与 init 脚本；导航由调用方做。
    pub async fn new_tab(&self, opts: &PageOpts) -> R<Tab> {
        let context = self
            .browser
            .create_browser_context(CreateBrowserContextParams {
                dispose_on_detach: Some(true),
                proxy_server: None,
                proxy_bypass_list: None,
                origins_with_universal_network_access: None,
            })
            .await
            .ctx("Target.createBrowserContext")?;
        let mut params = CreateTargetParams::new("about:blank");
        params.browser_context_id = Some(context.clone());
        let page = self
            .browser
            .new_page(params)
            .await
            .ctx("Target.createTarget")?;
        let tab = Tab {
            page,
            context,
            logs: Arc::new(Mutex::new(Vec::new())),
            listeners: Vec::new(),
        };
        let tab = tab.setup(opts).await?;
        Ok(tab)
    }

    pub async fn close_tab(&self, tab: Tab) {
        for l in &tab.listeners {
            l.abort();
        }
        let _ = tab.page.close().await;
        let _ = self.browser.dispose_browser_context(tab.context).await;
    }
}

/// 一个场景页。
pub struct Tab {
    pub page: Page,
    context: BrowserContextId,
    logs: Arc<Mutex<Vec<String>>>,
    listeners: Vec<JoinHandle<()>>,
}

/// 页面里 `JSON.stringify` 时给非有限数打的标记键（NaN / ±Infinity 原样带回，驱动端判定用得到）。
const NONFINITE_KEY: &str = "\u{0}hm-nonfinite";

/// Playwright 的重试间隔（毫秒）：0、20、100、100，之后每次 500。
fn backoff(attempt: usize) -> u64 {
    [0, 20, 100, 100].get(attempt).copied().unwrap_or(500)
}

impl Tab {
    /// 发一条 CDP 命令（参数用协议 JSON 写，经 serde 转成类型化参数）。
    pub async fn send<T>(&self, params: serde_json::Value) -> R<T::Response>
    where
        T: Command + DeserializeOwned,
    {
        let cmd: T = serde_json::from_value(params).ctx("CDP 参数")?;
        let ident = cmd.identifier();
        Ok(self.page.execute(cmd).await.ctx(&ident)?.result)
    }

    async fn release(&self, object_id: &runtime::RemoteObjectId) {
        let _ = self
            .send::<runtime::ReleaseObjectParams>(json!({ "objectId": object_id }))
            .await;
    }

    async fn setup(mut self, opts: &PageOpts) -> R<Self> {
        if opts.collect_logs {
            self.listen_logs().await?;
        }
        self.send::<emulation::SetFocusEmulationEnabledParams>(json!({ "enabled": true }))
            .await?;
        self.send::<emulation::SetDeviceMetricsOverrideParams>(json!({
            "mobile": false,
            "width": opts.width,
            "height": opts.height,
            "screenWidth": opts.width,
            "screenHeight": opts.height,
            "deviceScaleFactor": 1,
            "screenOrientation": { "angle": 0, "type": "landscapePrimary" },
            "dontSetVisibleSize": false,
        }))
        .await?;
        if let Some(locale) = &opts.locale {
            self.send::<emulation::SetUserAgentOverrideParams>(
                json!({ "userAgent": "", "acceptLanguage": locale }),
            )
            .await?;
            self.send::<emulation::SetLocaleOverrideParams>(json!({ "locale": locale }))
                .await?;
        }
        if let Some(tz) = opts.timezone {
            self.send::<emulation::SetTimezoneOverrideParams>(json!({ "timezoneId": tz }))
                .await?;
        }
        self.send::<cdp_page::SetFontFamiliesParams>(json!({
            "fontFamilies": {
                "standard": "Times New Roman",
                "fixed": "Monospace",
                "serif": "Times New Roman",
                "sansSerif": "Arial",
                "cursive": "Comic Sans MS",
                "fantasy": "Impact",
            }
        }))
        .await?;
        self.send::<emulation::SetEmulatedMediaParams>(json!({
            "media": "",
            "features": [
                { "name": "prefers-color-scheme", "value": opts.color_scheme },
                { "name": "prefers-reduced-motion", "value": "reduce" },
                { "name": "forced-colors", "value": "" },
                { "name": "prefers-contrast", "value": "" },
            ],
        }))
        .await?;
        for source in &opts.init_scripts {
            self.send::<cdp_page::AddScriptToEvaluateOnNewDocumentParams>(
                json!({ "source": source, "runImmediately": true }),
            )
            .await?;
        }
        Ok(self)
    }

    /// console error / warning（Runtime.consoleAPICalled + Log.entryAdded）、pageerror、HTTP ≥ 400，
    /// 文字口径同 Playwright 的 `ConsoleMessage#text()` / `Error#message` / `Response#status()`。
    async fn listen_logs(&mut self) -> R<()> {
        let mut console = self
            .page
            .event_listener::<runtime::EventConsoleApiCalled>()
            .await
            .ctx("监听 console")?;
        let mut entries = self
            .page
            .event_listener::<log::EventEntryAdded>()
            .await
            .ctx("监听 Log")?;
        let mut errors = self
            .page
            .event_listener::<runtime::EventExceptionThrown>()
            .await
            .ctx("监听 pageerror")?;
        let mut responses = self
            .page
            .event_listener::<network::EventResponseReceived>()
            .await
            .ctx("监听 response")?;
        let logs = Arc::clone(&self.logs);
        self.listeners.push(tokio::spawn(async move {
            loop {
                let line = tokio::select! {
                    Some(ev) = console.next() => {
                        let v = serde_json::to_value(&*ev).unwrap_or_default();
                        let ty = v["type"].as_str().unwrap_or_default().to_owned();
                        if ty != "error" && ty != "warning" {
                            continue;
                        }
                        let text = v["args"]
                            .as_array()
                            .map(|args| args.iter().map(render_preview).collect::<Vec<_>>().join(" "))
                            .unwrap_or_default();
                        format!("[console.{ty}] {text}")
                    }
                    Some(ev) = entries.next() => {
                        let v = serde_json::to_value(&ev.entry).unwrap_or_default();
                        let level = v["level"].as_str().unwrap_or_default().to_owned();
                        if v["source"] == "worker" || (level != "error" && level != "warning") {
                            continue;
                        }
                        format!("[console.{level}] {}", v["text"].as_str().unwrap_or_default())
                    }
                    Some(ev) = errors.next() => {
                        let v = serde_json::to_value(&ev.exception_details).unwrap_or_default();
                        format!("[pageerror] {}", exception_message(&v))
                    }
                    Some(ev) = responses.next() => {
                        if ev.response.status < 400 {
                            continue;
                        }
                        format!("[http {}] {}", ev.response.status, ev.response.url)
                    }
                    else => break,
                };
                if let Ok(mut l) = logs.lock() {
                    l.push(line);
                }
            }
        }));
        Ok(())
    }

    pub fn logs(&self) -> Vec<String> {
        self.logs.lock().map(|l| l.clone()).unwrap_or_default()
    }

    /// `page.goto(url, { waitUntil: 'load' })`。
    pub async fn goto(&self, url: &str) -> R<()> {
        self.page.goto(url).await.ctx(&format!("page.goto {url}"))?;
        Ok(())
    }

    /// 截取当前视口 PNG 并写入文件（供 `probe` 调试与视觉走查使用）。
    pub async fn screenshot(&self, path: &std::path::Path) -> R<()> {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent).ctx("创建截图目录")?;
        }
        let bytes = self
            .page
            .screenshot(cdp_page::CaptureScreenshotParams::default())
            .await
            .ctx("截取页面 PNG")?;
        std::fs::write(path, bytes).ctx("写入截图 PNG")
    }

    /// `page.evaluate(expr)`：表达式（可返回 Promise）的值，经页面 `JSON.stringify` 保序带回。
    pub async fn eval(&self, expr: &str) -> R<Value> {
        let wrapped = format!(
            "(async () => {{ const __hmValue = await ({expr}\n); return JSON.stringify(__hmValue, \
             (k, v) => (typeof v === 'number' && !Number.isFinite(v) ? {{ '\\u0000hm-nonfinite': String(v) }} : v)); }})()"
        );
        let params = runtime::EvaluateParams::builder()
            .expression(wrapped)
            .await_promise(true)
            .return_by_value(true)
            .user_gesture(true)
            .build()
            .ctx("EvaluateParams")?;
        let ret = self.page.execute(params).await.ctx("page.evaluate")?.result;
        if let Some(ex) = ret.exception_details {
            let v = serde_json::to_value(&ex).unwrap_or_default();
            return Err(format!("page.evaluate: {}", exception_message(&v)));
        }
        match ret.result.value {
            Some(serde_json::Value::String(s)) => {
                let v = json::parse(&s).ctx("page.evaluate 结果不是 JSON")?;
                Ok(revive_nonfinite(v))
            }
            _ => Ok(json::undef()),
        }
    }

    /// `settle(page, ms)`：等字体加载 + rAF 两拍，再短等。
    pub async fn settle(&self, ms: u64) -> R<()> {
        self.eval(
            "(async () => { await document.fonts?.ready; \
             await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r))); })()",
        )
        .await?;
        sleep(ms).await;
        Ok(())
    }

    /// `page.waitForFunction(pred, arg, { timeout })`：表达式为真为止（Playwright 缺省 30 s）。
    pub async fn wait_for(&self, expr: &str, timeout_ms: u64) -> R<()> {
        let start = Instant::now();
        loop {
            if self.eval(expr).await?.truthy() {
                return Ok(());
            }
            if start.elapsed() >= Duration::from_millis(timeout_ms) {
                return Err(format!(
                    "page.waitForFunction: Timeout {timeout_ms}ms exceeded."
                ));
            }
            sleep(16).await;
        }
    }

    /// `page.locator(sel).click()`（`strict`）或 `.first().click()`（非 strict），超时 30 s。
    pub async fn click(&self, selector: &str, strict: bool) -> R<()> {
        let sel = json::js(selector).to_compact();
        let start = Instant::now();
        let mut attempt = 0;
        let mut last = String::from("未开始");
        loop {
            if start.elapsed() >= Duration::from_secs(30) {
                return Err(format!(
                    "locator.click: Timeout 30000ms exceeded（{selector}：{last}）"
                ));
            }
            sleep(backoff(attempt)).await;
            attempt += 1;
            let state = self
                .eval(&format!("({ACTIONABLE})({sel}, {strict})"))
                .await?;
            let state = state.prop("state").as_str().unwrap_or("?").to_owned();
            match state.as_str() {
                "ok" => {}
                "strict" => {
                    return Err(format!(
                        "locator.click: strict mode violation（{selector} 命中多个元素）"
                    ));
                }
                other => {
                    last = format!("元素 {other}");
                    continue;
                }
            }
            let handle = runtime::EvaluateParams::builder()
                .expression(format!("document.querySelectorAll({sel})[0]"))
                .build()
                .ctx("EvaluateParams")?;
            let obj = self
                .page
                .execute(handle)
                .await
                .ctx("取元素句柄")?
                .result
                .result;
            let Some(object_id) = obj.object_id else {
                last = "元素句柄丢失".to_owned();
                continue;
            };
            if self
                .send::<dom::ScrollIntoViewIfNeededParams>(json!({ "objectId": object_id.clone() }))
                .await
                .is_err()
            {
                self.release(&object_id).await;
                last = "滚进视口失败".to_owned();
                continue;
            }
            let quads = self
                .send::<dom::GetContentQuadsParams>(json!({ "objectId": object_id.clone() }))
                .await;
            self.release(&object_id).await;
            let Ok(quads) = quads else {
                last = "取内容四边形失败".to_owned();
                continue;
            };
            let vp = self
                .eval("({ width: innerWidth, height: innerHeight })")
                .await?;
            let (vw, vh) = (vp.prop("width").num(), vp.prop("height").num());
            let point = quads.quads.iter().find_map(|q| {
                let pts: Vec<(f64, f64)> = q
                    .inner()
                    .chunks(2)
                    .map(|p| (p[0].clamp(0.0, vw), p[1].clamp(0.0, vh)))
                    .collect();
                (pts.len() == 4 && quad_area(&pts) > 0.99).then(|| {
                    let x = pts.iter().map(|p| p.0 / 4.0).sum::<f64>();
                    let y = pts.iter().map(|p| p.1 / 4.0).sum::<f64>();
                    (half_pixel_fix(x), half_pixel_fix(y))
                })
            });
            let Some((x, y)) = point else {
                last = "元素不在视口内".to_owned();
                continue;
            };
            let hit = self
                .eval(&format!(
                    "(() => {{ const el = document.querySelectorAll({sel})[0]; const hit = document.elementFromPoint({x}, {y}); \
                     return !!el && !!hit && (hit === el || el.contains(hit)); }})()"
                ))
                .await?;
            if !hit.truthy() {
                last = format!("({x}, {y}) 处命中的是别的元素");
                continue;
            }
            for (ty, button, buttons) in [
                ("mouseMoved", "none", 0),
                ("mousePressed", "left", 1),
                ("mouseReleased", "left", 0),
            ] {
                let mut ev = json!({ "type": ty, "x": x, "y": y, "button": button, "buttons": buttons, "modifiers": 0 });
                if ty != "mouseMoved" {
                    ev["clickCount"] = json!(1);
                }
                self.send::<input::DispatchMouseEventParams>(ev).await?;
            }
            return Ok(());
        }
    }
}

/// 页面里的可操作性检查（Playwright：attached / strict / visible / enabled / stable）。
const ACTIONABLE: &str = r"async (sel, strict) => {
  const els = document.querySelectorAll(sel);
  if (!els.length) return { state: 'missing' };
  if (strict && els.length > 1) return { state: 'strict' };
  const el = els[0];
  const style = getComputedStyle(el);
  const r1 = el.getBoundingClientRect();
  const visible = style.display === 'contents' ? true : style.visibility === 'visible' && r1.width > 0 && r1.height > 0;
  if (!visible) return { state: 'hidden' };
  if (el.matches(':disabled') || el.closest('[aria-disabled=true]')) return { state: 'disabled' };
  await new Promise((r) => requestAnimationFrame(r));
  const r2 = el.getBoundingClientRect();
  if (r1.top !== r2.top || r1.left !== r2.left || r1.width !== r2.width || r1.height !== r2.height) return { state: 'unstable' };
  return { state: 'ok' };
}";

fn quad_area(p: &[(f64, f64)]) -> f64 {
    let mut area = 0.0;
    for i in 0..p.len() {
        let (a, b) = (p[i], p[(i + 1) % p.len()]);
        area += (a.0 * b.1 - b.0 * a.1) / 2.0;
    }
    area.abs()
}

/// Playwright `compensateHalfIntegerRoundingError`。
fn half_pixel_fix(v: f64) -> f64 {
    let rem = v - v.floor();
    if rem > 0.49 && rem < 0.51 {
        v - 0.02
    } else {
        v
    }
}

/// 把页面标记的非有限数还原成 f64。
fn revive_nonfinite(v: Value) -> Value {
    match v {
        Value::Object(kv) if kv.len() == 1 && kv.contains_key(NONFINITE_KEY) => {
            match kv.values().next().and_then(Value::as_str) {
                Some("Infinity") => json::num(f64::INFINITY),
                Some("-Infinity") => json::num(f64::NEG_INFINITY),
                _ => json::num(f64::NAN),
            }
        }
        Value::Object(kv) => Value::Object(
            kv.into_iter()
                .map(|(k, v)| (k, revive_nonfinite(v)))
                .collect(),
        ),
        Value::Array(items) => Value::Array(items.into_iter().map(revive_nonfinite).collect()),
        other => other,
    }
}

/// Playwright `renderPreview`（console 参数的文字）。
fn render_preview(o: &serde_json::Value) -> String {
    if o["type"] == "undefined" {
        return "undefined".to_owned();
    }
    if let Some(v) = o.get("value") {
        return match v {
            serde_json::Value::String(s) => s.clone(),
            serde_json::Value::Null => "null".to_owned(),
            serde_json::Value::Number(n) => n
                .as_f64()
                .map_or_else(|| n.to_string(), crate::json::js_num),
            other => other.to_string(),
        };
    }
    if let Some(u) = o["unserializableValue"].as_str() {
        return u.to_owned();
    }
    o["description"].as_str().unwrap_or_default().to_owned()
}

/// Playwright `exceptionToError(...).message`：去掉栈与 `Name: ` 前缀。
fn exception_message(details: &serde_json::Value) -> String {
    let full = details["exception"]["description"]
        .as_str()
        .map(str::to_owned)
        .or_else(|| details["exception"]["value"].as_str().map(str::to_owned))
        .unwrap_or_else(|| details["text"].as_str().unwrap_or_default().to_owned());
    let lines: Vec<&str> = full.split('\n').collect();
    let head = match lines.iter().position(|l| l.starts_with("    at")) {
        Some(i) => lines[..i].join("\n"),
        None => full.clone(),
    };
    match head.find(':') {
        Some(i) if i + 2 <= head.len() => head[i + 2..].to_owned(),
        _ => head,
    }
}

pub async fn sleep(ms: u64) {
    if ms > 0 {
        tokio::time::sleep(Duration::from_millis(ms)).await;
    }
}
