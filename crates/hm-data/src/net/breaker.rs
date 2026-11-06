//! 连续失败熔断。
//!
//! 接连 `threshold` 次失败进入冷却，冷却期内调用方不发请求；到期后照常放行，成功即复位，
//! 再接连失败够阈值才重新熔断。时间一律由参数传入。

/// 熔断器。
#[derive(Debug)]
pub struct CircuitBreaker {
    threshold: u32,
    cooldown_ms: i64,
    failures: u32,
    open_until: i64,
}

impl CircuitBreaker {
    /// 接连 `threshold` 次失败熔断 `cooldown_ms`。
    #[must_use]
    pub const fn new(threshold: u32, cooldown_ms: i64) -> Self {
        Self {
            threshold,
            cooldown_ms,
            failures: 0,
            open_until: 0,
        }
    }

    /// 冷却中：不发请求。
    #[must_use]
    pub fn is_open(&self, now_ms: i64) -> bool {
        self.open_until > now_ms
    }

    /// 记一次失败；够阈值即进入冷却、计数归零。
    pub fn note_failure(&mut self, now_ms: i64) {
        self.failures += 1;
        if self.failures >= self.threshold {
            self.open_until = now_ms.saturating_add(self.cooldown_ms);
            self.failures = 0;
        }
    }

    /// 成功：失败计数与冷却一起复位。
    pub fn note_success(&mut self) {
        self.failures = 0;
        self.open_until = 0;
    }

    #[cfg(test)]
    pub(crate) fn failures(&self) -> u32 {
        self.failures
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opens_after_threshold_and_resets_on_success() {
        let mut breaker = CircuitBreaker::new(3, 1_000);
        breaker.note_failure(0);
        breaker.note_failure(0);
        assert!(!breaker.is_open(0), "两次还不够");
        breaker.note_failure(10);
        assert!(breaker.is_open(10));
        assert!(breaker.is_open(1_009));
        assert_eq!(breaker.failures(), 0, "熔断后计数归零");
        assert!(!breaker.is_open(1_010), "冷却到期放行");
        breaker.note_failure(1_010);
        assert!(
            !breaker.is_open(1_010),
            "到期后要再接连失败够阈值才重新熔断"
        );
        breaker.note_success();
        assert_eq!(breaker.failures(), 0);
        breaker.note_failure(2_000);
        breaker.note_failure(2_000);
        assert!(!breaker.is_open(2_000), "成功之后重新计数");

        let mut edge = CircuitBreaker::new(1, i64::MAX);
        edge.note_failure(i64::MAX - 1);
        assert!(edge.is_open(i64::MAX - 1), "冷却截止时刻饱和，不溢出");
    }
}
