//! `hm-browser measure`：hm-ui 实测驱动。
//!
//!   1. 量 `dist/` 里 .wasm / .js 的原始、gzip、brotli 体积（只作参考）。gzip 列用 GNU `gzip -9 -n`（与门禁
//!      `cargo xtask ui-size` 同一量法）；brotli 列要本机有 `brotli` 命令行
//!      （`-q 11`），没有时记 `-`（JSON 里为 null）。体积门禁 = `cargo xtask ui-size`，上限在 `crates/hm-ui/size-budget.json`；
//!   2. 起本地静态服务（`.wasm` 以 application/wasm 发出，`cache-control: no-store`）+ 无头 Chrome，逐个场景（page × mode）
//!      打开 `index.html?page=…&mode=…&frames=…&warmup=…&interval=…`，等 `#hm-perf[data-state="done"]`，读帧耗时统计；
//!   3. 页面外挂一个 MutationObserver，只在 `data-state="running"` 期间数 DOM 变更记录（不含 #hm-perf 自身），
//!      给出「每帧 DOM 变更数」。
//!
//! 前置：**测量包**（`cargo xtask build-ui --measure --force`，trunk
//! `--features replay`）：回放驱动、状态页 PoC 与 `#hm-perf` 只在 hm-ui 的 feature `replay` 里，出货包量不出帧耗时。
//!
//! 用法：hm-browser measure [--dist <dir>] [--pages overlay,status] [--modes fine,json,rebuild] [--frames 600]
//!         [--warmup 30] [--interval 16] [--runs 1] [--out <结果.json>] [--sizes-only] [--timeout-ms <毫秒>]
//! 退出码：0 全部场景完成；1 有场景超时 / 出错；2 参数或环境问题。

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::browser::{PageOpts, Session, R};
use crate::jobj;
use crate::json::{self, js_num, pad_end, pad_start, to_fixed, JsExt};
use serde_json::Value;

struct Opts {
    dist: PathBuf,
    pages: Vec<String>,
    modes: Vec<String>,
    frames: f64,
    warmup: f64,
    interval: f64,
    runs: f64,
    out: Option<PathBuf>,
    sizes_only: bool,
    timeout_ms: f64,
}

impl Opts {
    fn to_json(&self) -> Value {
        let list = |v: &[String]| Value::Array(v.iter().map(json::js).collect());
        jobj! {
            "dist" => self.dist.display().to_string(),
            "pages" => list(&self.pages),
            "modes" => list(&self.modes),
            "frames" => self.frames,
            "warmup" => self.warmup,
            "interval" => self.interval,
            "runs" => self.runs,
            "out" => self.out.as_ref().map_or_else(String::new, |p| p.display().to_string()),
            "sizesOnly" => self.sizes_only,
            "timeoutMs" => self.timeout_ms,
        }
    }
}

/// 按 JS `Number(v)` 转数字（空串 → 0，非法 → NaN）。
fn js_number(v: &str) -> f64 {
    json::js(v).num()
}

fn absolute(p: &str) -> PathBuf {
    let p = PathBuf::from(p);
    if p.is_absolute() {
        p
    } else {
        std::env::current_dir().map(|d| d.join(&p)).unwrap_or(p)
    }
}

fn parse_args(argv: &[String], crate_dir: &Path) -> Result<Opts, String> {
    let mut o = Opts {
        dist: crate_dir.join("dist"),
        pages: vec!["overlay".to_owned(), "status".to_owned()],
        modes: vec!["fine".to_owned(), "json".to_owned(), "rebuild".to_owned()],
        frames: 600.0,
        warmup: 30.0,
        interval: 16.0,
        runs: 1.0,
        out: None,
        sizes_only: false,
        timeout_ms: 0.0,
    };
    let list = |v: &str| {
        v.split(',')
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    let mut it = argv.iter();
    while let Some(flag) = it.next() {
        let mut value = || it.next().cloned().unwrap_or_default();
        match flag.as_str() {
            "--dist" => o.dist = absolute(&value()),
            "--pages" => o.pages = list(&value()),
            "--modes" => o.modes = list(&value()),
            "--frames" => o.frames = js_number(&value()),
            "--warmup" => o.warmup = js_number(&value()),
            "--interval" => o.interval = js_number(&value()),
            "--runs" => o.runs = js_number(&value()),
            "--out" => o.out = Some(absolute(&value())),
            "--timeout-ms" => o.timeout_ms = js_number(&value()),
            "--sizes-only" => o.sizes_only = true,
            other => return Err(format!("[hm-ui measure] 未知参数 {other}")),
        }
    }
    Ok(o)
}

/// 外部压缩命令的输出字节数；命令不在或失败时 None。
fn compressed_len(cmd: &str, args: &[&str], file: &Path) -> Option<u64> {
    let out = Command::new(cmd)
        .args(args)
        .arg(file)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    out.status.success().then_some(out.stdout.len() as u64)
}

fn size_report(dist: &Path) -> R<Value> {
    let mut names: Vec<String> = std::fs::read_dir(dist)
        .map_err(|e| format!("读 {}: {e}", dist.display()))?
        .filter_map(|e| e.ok().and_then(|e| e.file_name().into_string().ok()))
        .collect();
    // 按字节序排；文件名是 ASCII，与 JS `Array#sort()` 的 UTF-16 码元序相同（输出次序与旧版一致）
    names.sort();
    let mut rows = Vec::new();
    let mut wasm_gzip = 0u64;
    for name in names {
        let is_wasm = name.ends_with(".wasm");
        if !is_wasm && !name.ends_with(".js") {
            continue;
        }
        let file = dist.join(&name);
        let raw = std::fs::metadata(&file).map(|m| m.len()).unwrap_or(0);
        let gzip = compressed_len("gzip", &["-9", "-n", "-c"], &file);
        let brotli = compressed_len("brotli", &["-q", "11", "-c"], &file);
        if is_wasm {
            wasm_gzip += gzip.unwrap_or(0);
        }
        rows.push(jobj! { "file" => name, "raw" => raw, "gzip" => gzip, "brotli" => brotli });
    }
    Ok(jobj! { "rows" => Value::Array(rows), "wasmGzip" => wasm_gzip })
}

/// 页面里执行：只在 running 期间数 DOM 变更记录（排除 #hm-perf 自身的打点写入）
const INSTALL_MUTATION_COUNTER: &str = r"(function installMutationCounter() {
  const counter = { records: 0 };
  window.__HM_MUT__ = counter;
  const observer = new MutationObserver((list) => {
    const perf = document.getElementById('hm-perf');
    if (!perf || perf.dataset.state !== 'running') return;
    for (const rec of list) {
      if (!perf.contains(rec.target)) counter.records += 1;
    }
  });
  observer.observe(document, {
    subtree: true,
    childList: true,
    attributes: true,
    characterData: true,
  });
})()";

/// `URLSearchParams` 的值编码（application/x-www-form-urlencoded）。
fn form_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'*' | b'-' | b'.' | b'_' => {
                out.push(b as char)
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

async fn run_scenario(session: &Session, origin: &str, page: &str, mode: &str, o: &Opts) -> Value {
    let tab = match session
        .new_tab(&PageOpts {
            width: 1280,
            height: 800,
            color_scheme: "dark",
            locale: Some("zh-CN".to_owned()),
            timezone: None,
            init_scripts: vec![INSTALL_MUTATION_COUNTER.to_owned()],
            collect_logs: true,
        })
        .await
    {
        Ok(tab) => tab,
        Err(e) => {
            return jobj! { "page" => page, "mode" => mode, "ok" => false, "error" => e, "perfNode" => Value::Null, "errors" => Value::Array(vec![]) };
        }
    };
    let query = [
        ("page", page.to_owned()),
        ("mode", mode.to_owned()),
        ("frames", js_num(o.frames)),
        ("warmup", js_num(o.warmup)),
        ("interval", js_num(o.interval)),
    ]
    .iter()
    .map(|(k, v)| format!("{k}={}", form_encode(v)))
    .collect::<Vec<_>>()
    .join("&");
    let timeout = if o.timeout_ms > 0.0 {
        o.timeout_ms
    } else {
        (o.frames + o.warmup) * o.interval * 4.0 + 30000.0
    };
    let attempt = async {
        tab.goto(&format!("{origin}/index.html?{query}")).await?;
        // waitForSelector(state: 'attached')：照 Playwright 从驱动端按 0 / 20 / 50 / 100 / 100 / 500… 毫秒退避轮询
        // （首版每 16 ms 发一次 Runtime.evaluate，与 16 ms 一帧的帧驱动争主线程）
        let start = Instant::now();
        let mut attempt = 0usize;
        loop {
            if tab.eval("!!document.querySelector('#hm-perf[data-state=\"done\"]')").await?.truthy() {
                break;
            }
            if start.elapsed() >= Duration::from_secs_f64(timeout.max(0.0) / 1000.0) {
                return Err(format!(
                    "TimeoutError: page.waitForSelector: Timeout {}ms exceeded.",
                    js_num(timeout)
                ));
            }
            crate::browser::sleep([0, 20, 50, 100, 100].get(attempt).copied().unwrap_or(500)).await;
            attempt += 1;
        }
        tab.eval(
            "(() => { const node = document.getElementById('hm-perf'); \
             return { summary: JSON.parse(node?.textContent || '{}'), mutations: window.__HM_MUT__?.records ?? null, \
               boot: window.__HM_BOOT__ ?? null, rows: document.querySelectorAll('#deck-body .row').length }; })()",
        )
        .await
    }
    .await;
    let row = match attempt {
        Ok(result) => {
            let frames = result.at(&["summary", "frames"]);
            let mutations = result.prop("mutations");
            let per_frame = if frames.truthy() && !mutations.is_null() {
                json::num(mutations.num() / frames.num())
            } else {
                Value::Null
            };
            jobj! { "page" => page, "mode" => mode, "ok" => true }
                .spread(result)
                .spread(jobj! { "mutationsPerFrame" => per_frame, "errors" => Value::Array(tab.logs().into_iter().map(json::js).collect()) })
        }
        Err(e) => {
            let perf = tab
                .eval("(() => { const node = document.getElementById('hm-perf'); return node ? { ...node.dataset } : null; })()")
                .await
                .unwrap_or(Value::Null);
            jobj! {
                "page" => page,
                "mode" => mode,
                "ok" => false,
                "error" => e,
                "perfNode" => perf,
                "errors" => Value::Array(tab.logs().into_iter().map(json::js).collect()),
            }
        }
    };
    session.close_tab(tab).await;
    row
}

fn fmt(v: &Value) -> String {
    match v.as_num().as_ref() {
        Some(n) => to_fixed(*n, 3),
        _ => "-".to_owned(),
    }
}

fn kb(n: &Value) -> String {
    if n.is_nullish() {
        "-".to_owned()
    } else {
        format!("{} KB", to_fixed(n.num() / 1024.0, 1))
    }
}

/// 返回退出码。
pub async fn main(argv: &[String], crate_dir: &Path) -> i32 {
    let o = match parse_args(argv, crate_dir) {
        Ok(o) => o,
        Err(e) => {
            eprintln!("{e}");
            return 2;
        }
    };
    if !o.dist.join("index.html").is_file() {
        eprintln!(
            "[hm-ui measure] {}/index.html 不存在——先在 crates/hm-ui 下 trunk build --release",
            o.dist.display()
        );
        return 2;
    }
    let sizes = match size_report(&o.dist) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("[hm-ui measure] {e}");
            return 2;
        }
    };
    println!("== 体积（dist/*.wasm, *.js）==");
    for r in sizes.prop("rows").items() {
        println!(
            "{} raw {}  gzip {}  br {}",
            pad_end(&r.prop("file").js_string(), 44),
            pad_start(&kb(r.prop("raw")), 10),
            pad_start(&kb(r.prop("gzip")), 10),
            pad_start(&kb(r.prop("brotli")), 10)
        );
    }
    println!(
        "wasm gzip 合计 {}（GNU gzip -9 -n，两包相加，只作参考；分包门禁：cargo xtask ui-size，上限见 crates/hm-ui/size-budget.json）",
        kb(sizes.prop("wasmGzip"))
    );
    let mut report = jobj! {
        "generatedAt" => iso_now(),
        "options" => o.to_json(),
        "sizes" => sizes,
        "scenarios" => Value::Array(vec![]),
    };
    let mut failed = 0;
    if !o.sizes_only {
        let server = match crate::server::start(&o.dist, 0, true).await {
            Ok(s) => s,
            Err(e) => {
                eprintln!("[hm-ui measure] {e}");
                return 2;
            }
        };
        let session = match Session::launch().await {
            Ok(s) => s,
            Err(e) => {
                eprintln!("[hm-ui measure] {e}");
                return 2;
            }
        };
        let mut scenarios = Vec::new();
        let mut run = 1.0;
        while run <= o.runs {
            for page in &o.pages {
                for mode in &o.modes {
                    let r = run_scenario(&session, &server.origin, page, mode, &o).await;
                    if !r.prop("ok").truthy() {
                        failed += 1;
                    }
                    scenarios.push(jobj! { "run" => run }.spread(r));
                }
            }
            run += 1.0;
        }
        session.close().await;
        drop(server);
        println!("\n== 帧耗时（毫秒；apply = 写信号到 DOM 写完，layout = 其后强制样式/布局）==");
        println!("run page     mode     frames  avg     p50     p95     max     layoutAvg mut/frame rows bootMs");
        for s in &scenarios {
            let run_s = pad_end(&s.prop("run").js_string(), 3);
            let page = pad_end(&s.prop("page").js_string(), 8);
            let mode = pad_end(&s.prop("mode").js_string(), 8);
            if !s.prop("ok").truthy() {
                println!(
                    "{run_s} {page} {mode} 失败：{}",
                    s.prop("error").js_string()
                );
                continue;
            }
            let a = s.at(&["summary", "applyMs"]);
            let l = s.at(&["summary", "layoutMs"]);
            println!(
                "{}",
                [
                    run_s,
                    page,
                    mode,
                    pad_end(&s.at(&["summary", "frames"]).js_string(), 7),
                    pad_end(&fmt(a.prop("avg")), 7),
                    pad_end(&fmt(a.prop("p50")), 7),
                    pad_end(&fmt(a.prop("p95")), 7),
                    pad_end(&fmt(a.prop("max")), 7),
                    pad_end(&fmt(l.prop("avg")), 9),
                    pad_end(&fmt(s.prop("mutationsPerFrame")), 9),
                    pad_end(&s.prop("rows").js_string(), 4),
                    fmt(s.at(&["boot", "initMs"])),
                ]
                .join(" ")
            );
            for e in s.prop("errors").items() {
                println!("    {}", e.js_string());
            }
        }
        report.set("scenarios", Value::Array(scenarios));
    }
    if let Some(out) = &o.out {
        let text = format!("{}\n", report.stringify_indent(2).unwrap_or_default());
        if let Err(e) = std::fs::write(out, text) {
            eprintln!("[hm-ui measure] 写 {} 失败：{e}", out.display());
            return 2;
        }
        println!("\n结果已写入 {}", out.display());
    }
    i32::from(failed > 0)
}

/// `new Date().toISOString()`（UTC，毫秒精度）。
fn iso_now() -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    let ms = now.as_millis();
    let secs = i64::try_from(ms / 1000).unwrap_or(0);
    let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    let (y, m, d) = civil_from_days(days);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{:03}Z",
        rem / 3600,
        (rem % 3600) / 60,
        rem % 60,
        ms % 1000
    )
}

/// 天数（自 1970-01-01）→ 公历年月日（Howard Hinnant 的 days_from_civil 逆算法）。
fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn civil_dates() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(20_720), (2026, 9, 24));
    }

    #[test]
    fn query_is_form_encoded_like_urlsearchparams() {
        assert_eq!(form_encode("overlay"), "overlay");
        assert_eq!(form_encode("a b/c"), "a+b%2Fc");
    }

    #[test]
    fn kb_and_fmt_like_js() {
        assert_eq!(kb(&json::js(343_424u64)), "335.4 KB");
        assert_eq!(kb(&Value::Null), "-");
        assert_eq!(fmt(&json::num(0.123_45)), "0.123");
        assert_eq!(fmt(&Value::Null), "-");
    }
}
