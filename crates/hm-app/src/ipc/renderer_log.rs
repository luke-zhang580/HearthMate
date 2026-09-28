//! 渲染层日志通道 `renderer-log`（EN-07）。
//!
//! release 包没有 stderr、悬浮层没有 devtools：渲染层的 `error` / `unhandledrejection`
//! 此前只画横幅，不落盘，诊断包里看不到。这条通道把它们写进主进程的滚动日志
//! （随即经 [`crate::logging`] 的脱敏、截断与同消息折叠）。
//!
//! 所有窗口角色可用，因此必须限流：一个死循环里抛错的面板每帧都会来一条。
//! 每个上下文一只滑动窗口（[`RENDERER_LOG_MAX_PER_WINDOW`] 条 / [`RENDERER_LOG_WINDOW_MS`]，
//! 闸住在 [`crate::context::AppContext::renderer_log_gate`]，C1-10），
//! 超额只计数（`dropped`），下一条放行的日志尾部带上「此前丢弃 N 条」，
//! 累计数进诊断包的 `state.redacted.json`。
//!
//! WASM 批 0 ①（w0-typed-b）：回包类型化为契约 `IpcResult`（`hm_core::ipc`，线上字节不变）。

// 命令返回 `Result<_, ()>`：失败一律走回包里的 `{ ok: false, error }`，`Err` 只在阻塞体 panic 时出现。
#![expect(
    clippy::result_unit_err,
    reason = "IPC 约定：命令体失败已在函数内记日志并回错误帧，Result<_, ()> 只作短路信号"
)]
use hm_core::ipc::IpcResult;
use serde_json::{json, Value};
use tauri::{AppHandle, Manager as _, Window};

use crate::context::AppContext;
use crate::ipc::validate::RateLimiter;

/// 限流窗口。
pub const RENDERER_LOG_WINDOW_MS: i64 = 1000;
/// 每个窗口最多放行几条。
pub const RENDERER_LOG_MAX_PER_WINDOW: usize = 20;
/// 单条正文上限（字符）；前端先截一次，这里再兜底。
pub const RENDERER_LOG_MAX_CHARS: usize = 4000;

/// 日志级别：渲染层只报这三档。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RendererLogLevel {
    Error,
    Warn,
    Info,
}

/// 校验后的一条渲染层日志。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RendererLogEntry {
    pub level: RendererLogLevel,
    pub message: String,
}

/// `{ level, message }` → [`RendererLogEntry`]。级别不认识、正文不是字符串或为空都拒。
///
/// 正文是自由文本，要防日志注入：控制字符换成空格，换行保留但续行前缀 `  | `，
/// 伪造不出一整行带时间戳的日志。
#[must_use]
pub fn parse_renderer_log(raw: Option<&Value>) -> Option<RendererLogEntry> {
    let obj = raw?.as_object()?;
    let level = match obj.get("level")?.as_str()? {
        "error" => RendererLogLevel::Error,
        "warn" => RendererLogLevel::Warn,
        "info" => RendererLogLevel::Info,
        _ => return None,
    };
    let text = obj.get("message")?.as_str()?;
    let mut message = String::with_capacity(text.len().min(RENDERER_LOG_MAX_CHARS));
    for (n, c) in text.chars().enumerate() {
        if n >= RENDERER_LOG_MAX_CHARS {
            message.push_str("…[truncated]");
            break;
        }
        match c {
            '\n' => message.push_str("\n  | "),
            '\r' => {}
            c if c.is_control() => message.push(' '),
            c => message.push(c),
        }
    }
    let message = message.trim_end().to_string();
    (!message.is_empty()).then_some(RendererLogEntry { level, message })
}

/// 限流闸 + 计数。
#[derive(Debug)]
pub struct RendererLogGate {
    limiter: RateLimiter,
    accepted: u64,
    dropped: u64,
    dropped_since_accept: u64,
}

impl Default for RendererLogGate {
    fn default() -> Self {
        RendererLogGate {
            limiter: RateLimiter::new(RENDERER_LOG_WINDOW_MS, RENDERER_LOG_MAX_PER_WINDOW),
            accepted: 0,
            dropped: 0,
            dropped_since_accept: 0,
        }
    }
}

impl RendererLogGate {
    /// 放行返回 `Some(自上一条放行以来丢了几条)`；超额返回 `None` 并计一次 `dropped`。
    pub fn admit(&mut self, now_ms: i64) -> Option<u64> {
        if self.limiter.allow(now_ms) {
            self.accepted += 1;
            Some(std::mem::take(&mut self.dropped_since_accept))
        } else {
            self.dropped += 1;
            self.dropped_since_accept += 1;
            None
        }
    }

    /// `{ accepted, dropped }`（诊断包用）。
    #[must_use]
    pub fn stats(&self) -> Value {
        json!({ "accepted": self.accepted, "dropped": self.dropped })
    }
}

/// 当前计数快照（`state.redacted.json` 的 `rendererLog`）。
///
/// 闸住在上下文里（C1-10，原进程级 `static GATE`）：同进程的多个 `AppContext`（测试）各数各的。
#[must_use]
pub fn renderer_log_stats(ctx: &AppContext) -> Value {
    ctx.renderer_log_gate(|g| g.stats())
}

/// 通道 `renderer-log`：渲染层异常 / 警告落主进程日志。
///
/// 返回 `{ ok: true, error: null }`；被限流时 `{ ok: false, error: 'rate' }`；入参不合法 `invalid`
/// （契约 `IpcResult`）。
#[tauri::command]
pub async fn renderer_log(
    app: AppHandle,
    window: Window,
    payload: Option<Value>,
) -> Result<IpcResult, ()> {
    crate::ipc::blocking(app, move |app| renderer_log_blocking(&app, window, payload)).await
}

fn renderer_log_blocking(app: &AppHandle, window: Window, payload: Option<Value>) -> IpcResult {
    if let Some(denied) = crate::ipc::deny_reply(window.label(), "renderer-log") {
        return denied;
    }
    let Some(entry) = parse_renderer_log(payload.as_ref()) else {
        return IpcResult::failure("invalid");
    };
    let now = crate::logging::now_ms();
    // 上下文还没装配（极早期）时不限流：此刻不可能有渲染层在刷日志
    let admitted = app
        .try_state::<AppContext>()
        .map_or(Some(0), |ctx| ctx.renderer_log_gate(|g| g.admit(now)));
    let Some(skipped) = admitted else {
        return IpcResult::failure("rate");
    };
    let label = window.label();
    let suffix = if skipped > 0 {
        format!("（此前限流丢弃 {skipped} 条）")
    } else {
        String::new()
    };
    let msg = &entry.message;
    match entry.level {
        RendererLogLevel::Error => tracing::error!("[renderer:{label}] {msg}{suffix}"),
        RendererLogLevel::Warn => tracing::warn!("[renderer:{label}] {msg}{suffix}"),
        RendererLogLevel::Info => tracing::info!("[renderer:{label}] {msg}{suffix}"),
    }
    IpcResult::success()
}

#[cfg(test)]
mod tests {
    use super::{
        parse_renderer_log, RendererLogGate, RendererLogLevel, RENDERER_LOG_MAX_CHARS,
        RENDERER_LOG_MAX_PER_WINDOW, RENDERER_LOG_WINDOW_MS,
    };
    use serde_json::json;

    #[test]
    fn parse_accepts_three_levels_and_rejects_junk() {
        let e = parse_renderer_log(Some(&json!({ "level": "error", "message": "boom" })))
            .expect("合法");
        assert_eq!(e.level, RendererLogLevel::Error);
        assert_eq!(e.message, "boom");
        assert!(parse_renderer_log(Some(&json!({ "level": "warn", "message": "w" }))).is_some());
        assert!(parse_renderer_log(Some(&json!({ "level": "info", "message": "i" }))).is_some());
        for bad in [
            json!(null),
            json!("boom"),
            json!({ "level": "fatal", "message": "x" }),
            json!({ "level": "error" }),
            json!({ "level": "error", "message": 5 }),
            json!({ "level": "error", "message": "   " }),
        ] {
            assert!(parse_renderer_log(Some(&bad)).is_none(), "{bad}");
        }
        assert!(parse_renderer_log(None).is_none());
    }

    /// 自由文本不能伪造日志行：换行后加续行前缀，控制字符抹成空格，超长截断。
    #[test]
    fn parse_neutralises_line_injection_and_truncates() {
        let e = parse_renderer_log(Some(&json!({
            "level": "error",
            "message": "a\r\n2026-01-01T00:00:00.000Z [ERROR] forged\u{7}x",
        })))
        .expect("合法");
        assert_eq!(
            e.message,
            "a\n  | 2026-01-01T00:00:00.000Z [ERROR] forged x"
        );
        let long = "x".repeat(RENDERER_LOG_MAX_CHARS + 50);
        let e =
            parse_renderer_log(Some(&json!({ "level": "warn", "message": long }))).expect("合法");
        assert!(e.message.ends_with("…[truncated]"));
        assert_eq!(
            e.message.chars().count(),
            RENDERER_LOG_MAX_CHARS + "…[truncated]".chars().count()
        );
    }

    /// 条数 / 秒限流：超额只计数，下一条放行时带出丢了几条；窗口滑过后恢复。
    #[test]
    fn gate_limits_per_second_and_counts_dropped() {
        let mut g = RendererLogGate::default();
        for _ in 0..RENDERER_LOG_MAX_PER_WINDOW {
            assert_eq!(g.admit(1_000), Some(0));
        }
        assert_eq!(g.admit(1_000), None);
        assert_eq!(g.admit(1_500), None);
        assert_eq!(g.admit(1_999), None);
        assert_eq!(
            g.stats(),
            json!({ "accepted": RENDERER_LOG_MAX_PER_WINDOW, "dropped": 3 })
        );
        // 窗口滑过：放行，并报告此前丢的 3 条（只报一次）
        assert_eq!(g.admit(1_000 + RENDERER_LOG_WINDOW_MS + 1), Some(3));
        assert_eq!(g.admit(1_000 + RENDERER_LOG_WINDOW_MS + 2), Some(0));
        assert_eq!(g.stats()["dropped"], 3);
    }

    /// WASM 批 0 ①（w0-typed-b）：`renderer-log` 的三个出口（放行 / 限流 / 入参非法）与越权，类型化回包
    /// （`IpcResult`）与改造前的 `reply::*` 逐字节相同，并能读回。
    #[test]
    fn renderer_log_replies_match_the_hand_built_json() {
        use crate::ipc::reply;
        use hm_core::ipc::IpcResult;
        for (typed, old) in [
            (IpcResult::success(), reply::ok()),
            (IpcResult::failure("rate"), reply::err("rate")),
            (IpcResult::failure("invalid"), reply::invalid()),
            (IpcResult::failure("forbidden"), reply::forbidden()),
        ] {
            let typed_wire = serde_json::to_string(&typed).expect("序列化");
            assert_eq!(typed_wire, serde_json::to_string(&old).expect("序列化"));
            let back: IpcResult = serde_json::from_str(&typed_wire).expect("读回");
            assert_eq!(back, typed);
        }
    }
}
