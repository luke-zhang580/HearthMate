//! 入参校验器（`archive/electron-ts:src/main/ipcSchema.ts` 的 `parse*` 一族）：本体已下沉到
//! [`hm_domain::ipc_validate`]（WP-2C W3 / P3-3，外审 A1 / A2），这里是垫片——
//! `pub use hm_domain::ipc_validate::*;` 让 `crate::ipc::validate::…` 调用路径不变。
//!
//! 留在 hm-app 的只有碰宿主的部分：
//! - [`parse_meta_decks_query`]：调 `hm_data::cloud::meta_decks::normalize_meta_format`（hm-domain 不依赖 hm-data）；
//! - [`RateLimiter`] 的旧路径 `pub use`（`ipc::cards::CardArtLimiter` 仍经 `validate::RateLimiter` 取）与它的
//!   `Default`：类型定义在本 crate 的 [`crate::renderer_log_gate`]，孤儿规则要求 `impl Default` 留在本 crate；
//!   缺省窗口取下沉后的 [`CARD_DETAILS_FETCH_WINDOW_MS`] / [`CARD_DETAILS_FETCH_MAX`]。

pub use hm_domain::ipc_validate::*;

use serde_json::Value;

/* ───────────────────────────── 限流 ───────────────────────────── */

// 滑动窗口限流器本体搬到 L0 叶子 `crate::renderer_log_gate`（WP-2C B4：渲染层日志闸要用它，
// 不能反向引用 ipc）；旧路径保留。卡面外联那组缺省窗口仍在这里（同 crate 内给它补 `Default`）。
pub use crate::renderer_log_gate::RateLimiter;

impl Default for RateLimiter {
    fn default() -> Self {
        Self::new(CARD_DETAILS_FETCH_WINDOW_MS, CARD_DETAILS_FETCH_MAX)
    }
}

/// `get-meta-decks` 入参（WP-4E）：`{ format }` 只认 `standard` / `wild`，缺省或其它一律 `standard`。
#[must_use]
pub fn parse_meta_decks_query(raw: Option<&Value>) -> String {
    let format = raw
        .and_then(Value::as_object)
        .and_then(|o| o.get("format"))
        .and_then(Value::as_str);
    hm_data::cloud::meta_decks::normalize_meta_format(format).to_string()
}

#[cfg(test)]
mod tests {
    use super::{RateLimiter, CARD_DETAILS_FETCH_MAX, CARD_DETAILS_FETCH_WINDOW_MS};

    #[test]
    fn rate_limiter_slides_and_does_not_self_extend() {
        let mut rl = RateLimiter::new(1000, 2);
        assert!(rl.allow(0));
        assert!(rl.allow(100));
        assert!(!rl.allow(200), "超额");
        assert_eq!(rl.pending(), 2, "超额不记账，窗口不会被顶满");
        assert!(rl.allow(1100), "第一次已滑出窗口");
    }

    /// 卡面外联缺省窗口：`Default` 取下沉后的 `CARD_DETAILS_FETCH_*`（孤儿规则让它留在 hm-app）。
    #[test]
    fn rate_limiter_default_uses_card_details_window() {
        let mut rl = RateLimiter::default();
        for i in 0..CARD_DETAILS_FETCH_MAX {
            assert!(
                rl.allow(i64::try_from(i).expect("小整数")),
                "第 {i} 次应放行"
            );
        }
        assert!(!rl.allow(0), "窗口内超额");
        assert!(rl.allow(CARD_DETAILS_FETCH_WINDOW_MS + 1), "整窗滑出后恢复");
    }
}
