//! HmReader 侧车的主循环：命令行、stdout / stderr 输出与 stdin 收尾（宿主进程内不走这里）。
//!
//! stdout 逐行 JSON：首行握手，之后是快照帧；stdin 收到 `exit` 或 EOF 即退出。
//! 可执行入口在 `src/bin/HmReader.rs`，只调用本模块的 [`main`]。

use std::io::{BufRead, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use super::App;
use crate::protocol::{Frame, HsWindow};
use crate::sched::Scheduler;
use crate::{offsets, protocol, window};

fn unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn emit(out: &mut impl Write, line: &str) {
    // 写失败说明 Node 端管道没了，下一轮 stdin EOF 会收尾，这里不喧哗
    let _ = writeln!(out, "{line}");
    let _ = out.flush();
}

/// 变化帧：带上一帧完整 v1 字段，Node 端整行替换状态时不会丢 scene/rank；
/// 一次性的 diag 不重复发。
fn window_frame(last_full: &Frame, w: HsWindow) -> Frame {
    let mut frame = last_full.clone();
    frame.diag = None;
    frame.hs_window = Some(w);
    frame
}

#[derive(Debug)]
struct Args {
    offsets_path: Option<String>,
    once: bool,
}

fn parse_args(argv: &[String]) -> Result<Args, String> {
    let mut args = Args {
        offsets_path: None,
        once: false,
    };
    let mut i = 0;
    while i < argv.len() {
        match argv[i].as_str() {
            "--offsets" => {
                i += 1;
                let Some(p) = argv.get(i) else {
                    return Err("--offsets 需要一个路径参数".into());
                };
                args.offsets_path = Some(p.clone());
            }
            "--once" => args.once = true,
            "--version" | "-V" => return Err(format!("__print__{}", protocol::SIDECAR_VERSION)),
            "--help" | "-h" => {
                return Err(
                    "__print__HmReader [--offsets <path>] [--once]\n  --offsets  覆盖内嵌 Mono 偏移表（JSON，见 crates/hm-memory/README.md）\n  --once     只输出握手与一帧快照后退出（诊断用）"
                        .into(),
                )
            }
            other => return Err(format!("未知参数: {other}")),
        }
        i += 1;
    }
    Ok(args)
}

/// 侧车主流程。返回进程退出码（0 正常 / 2 参数错误），由 `src/bin/HmReader.rs` 交给
/// `std::process::exit`——放在 lib 里是为了 hm-app 将来能在进程内复用同一套状态机。
pub fn main() -> i32 {
    // 崩溃也要给 Node 端留一行可解析的错误，语义同 v1 的 catch → Err(...)
    std::panic::set_hook(Box::new(|info| {
        let msg = format!("sidecar panic: {info}");
        let mut out = std::io::stdout().lock();
        let _ = writeln!(out, "{}", protocol::err_line(&msg));
        let _ = out.flush();
    }));

    let argv: Vec<String> = std::env::args().skip(1).collect();
    let args = match parse_args(&argv) {
        Ok(a) => a,
        Err(msg) => {
            if let Some(text) = msg.strip_prefix("__print__") {
                println!("{text}");
                return 0;
            }
            eprintln!("HmReader: {msg}");
            return 2;
        }
    };

    // 协议 §3：所有矩形必须是物理像素
    window::init_dpi_awareness();

    let table = match args.offsets_path.as_deref() {
        Some(path) => match offsets::load_file(path) {
            Ok(t) => t,
            Err(e) => {
                // 偏移表读不了不是致命错误：回落内嵌表，行为与 v1 一致
                eprintln!("HmReader: {e}；回落内嵌偏移表");
                offsets::embedded_table()
            }
        },
        None => offsets::embedded_table(),
    };
    let source = table.source.to_string();
    let mut out = std::io::stdout().lock();
    emit(&mut out, &protocol::hello_line(&table.schema, source));

    let exit = Arc::new(AtomicBool::new(false));
    spawn_stdin_watch(exit.clone());

    let mut app = App::new(table);
    let mut last_full = Frame::detached(None);
    let start = Instant::now();
    let mut sched = Scheduler::new(0);

    while !exit.load(Ordering::Relaxed) {
        let now = start.elapsed().as_millis() as u64;
        let attached = app.attached_pid().is_some();
        let plan = sched.plan(now, attached);
        if plan.full {
            let mut frame = app.capture(now);
            for d in app.diagnostics() {
                eprintln!("HmReader: {d}");
            }
            let facts = app.sample_facts(&frame);
            // 附着时顺带采一次窗口，心跳帧也带上 hsWindow
            if let Some(pid) = app.attached_pid() {
                let w = window::sample(pid, unix_ms());
                sched.note_window(now, &w);
                frame.hs_window = Some(w);
            } else {
                sched.reset_window();
            }
            last_full = frame.clone();
            emit(&mut out, &frame.to_line());
            sched.note_full(
                now,
                facts.attached,
                facts.has_critical,
                facts.hot,
                facts.suspect,
            );
            if args.once {
                break;
            }
        } else if plan.window {
            if let Some(pid) = app.attached_pid() {
                let w = window::sample(pid, unix_ms());
                if sched.note_window(now, &w) {
                    emit(&mut out, &window_frame(&last_full, w).to_line());
                }
            }
        }
        let now = start.elapsed().as_millis() as u64;
        std::thread::sleep(std::time::Duration::from_millis(
            sched.sleep_ms(now, app.attached_pid().is_some()),
        ));
    }
    0
}

/// stdin 收到 `exit` 或 EOF（主进程崩溃 / 管道关闭）即退出，杜绝孤儿进程（A-21）。
fn spawn_stdin_watch(exit: Arc<AtomicBool>) {
    std::thread::spawn(move || {
        let stdin = std::io::stdin();
        for line in stdin.lock().lines() {
            match line {
                Ok(l) if l.trim().eq_ignore_ascii_case("exit") => break,
                Ok(_) => continue,
                Err(_) => break,
            }
        }
        exit.store(true, Ordering::Relaxed);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn args_parse() {
        let a = parse_args(&["--offsets".into(), "/tmp/x.json".into()]).expect("ok");
        assert_eq!(a.offsets_path.as_deref(), Some("/tmp/x.json"));
        assert!(!a.once);
        assert!(parse_args(&["--once".into()]).expect("ok").once);
        assert!(parse_args(&[]).is_ok());
        assert!(parse_args(&["--offsets".into()]).is_err());
        assert!(parse_args(&["--nope".into()]).is_err());
        assert!(parse_args(&["--help".into()])
            .unwrap_err()
            .starts_with("__print__"));
    }

    #[test]
    fn window_change_frame_carries_previous_v1_fields() {
        // 窗口变化帧复用上一完整帧：Node 端 lineToMemState 整行替换时不会丢 scene/rank
        let mut full = Frame::attached(4242);
        full.scene = Some(1);
        full.bg_rating = Some(4500);
        full.diag = Some(protocol::DIAG_OFFSETS_SUSPECT);
        let line = window_frame(&full, HsWindow::absent(7)).to_line();
        assert!(line.contains("\"scene\":1"));
        assert!(line.contains("\"bgRating\":4500"));
        assert!(line.contains("\"hsWindow\":{\"present\":false,\"ts\":7}"));
        assert!(!line.contains("diag"), "一次性诊断不随窗口帧重复");
    }
}
