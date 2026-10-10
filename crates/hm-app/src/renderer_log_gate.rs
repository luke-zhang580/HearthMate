//! 渲染层日志闸（L0 基础设施）：[`RendererLogGate`] 与它用的滑动窗口限流器 [`RateLimiter`]。
//!
//! 从 `src/ipc/renderer_log.rs`（闸与窗口常量）、`src/ipc/validate.rs`（限流器本体）搬来（WP-2C W1 / P1-2，
//! 切法 B4）：闸住在 [`crate::context::AppContext`] 上，`context` 与 `diagnostics` 都要碰它，放在 ipc 里就会
//! 向上引用 ipc。本模块是叶子，不引用 `crate::` 下任何模块；旧路径（`ipc::renderer_log::RendererLogGate`、
//! `ipc::validate::RateLimiter`）留 `pub use`。`RateLimiter` 的 `Default`（卡面外联的缺省窗口）仍在
//! `ipc/validate.rs`。

use serde_json::{json, Value};

/// 限流窗口。
pub const RENDERER_LOG_WINDOW_MS: i64 = 1000;
/// 每个窗口最多放行几条。
pub const RENDERER_LOG_MAX_PER_WINDOW: usize = 20;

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

/* ───────────────────────────── 限流 ───────────────────────────── */

/// 滑动窗口限流（TS `RateLimiter`）。
///
/// 卡面详情对所有窗口角色开放，且品质卡会触发官网插画外联。悬浮层 hover 一路划过去
/// 就能打出几十次请求。这里只限**外联**那一段：本地卡牌数据照常返回。
#[derive(Debug)]
pub struct RateLimiter {
    hits: Vec<i64>,
    window_ms: i64,
    max: usize,
}

impl RateLimiter {
    #[must_use]
    pub fn new(window_ms: i64, max: usize) -> Self {
        RateLimiter {
            hits: Vec::new(),
            window_ms,
            max,
        }
    }

    /// 允许则记一次并返回 `true`；超额返回 `false`（**不记**，避免把窗口一直顶满）。
    pub fn allow(&mut self, now: i64) -> bool {
        let from = now - self.window_ms;
        if self.hits.first().is_some_and(|t| *t < from) {
            self.hits.retain(|t| *t >= from);
        }
        if self.hits.len() >= self.max {
            return false;
        }
        self.hits.push(now);
        true
    }

    #[must_use]
    pub fn pending(&self) -> usize {
        self.hits.len()
    }
}
