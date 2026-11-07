//! 失败后退避多久：按连续失败次数翻倍、封顶，可选 ±15% 抖动。
//!
//! 重连、写盘重试与常驻循环重启共用这一份公式，各处只给自己的起点与上限。

/// 最多翻倍这么多次（`base × 2²⁰`）。各处的上限远早于此就到了，这里只防移位溢出。
const MAX_DOUBLINGS: u32 = 20;

/// 第 `failures` 次连续失败之后的退避：`base_ms × 2^(failures - 1)`，封顶 `max_ms`；`failures` 为 0 时同 1。
#[must_use]
pub fn doubling_ms(base_ms: u64, failures: u32, max_ms: u64) -> u64 {
    let shift = failures.saturating_sub(1).min(MAX_DOUBLINGS);
    base_ms.saturating_mul(1 << shift).min(max_ms)
}

/// 给一次等待加 ±15% 抖动，免得多个客户端同时重连：`round(delay_ms × (0.85 + rand × 0.3))`，至少 1 ms
/// （再小的输入也不退化成 0 导致忙等）。`rand` 取 `[0, 1)`。
#[must_use]
pub fn jitter_ms(delay_ms: u64, rand: f64) -> u64 {
    // 各处的等待都在几分钟以内，f64 可精确表示；round 之后非负
    let jittered = (delay_ms as f64 * (0.85 + rand * 0.3)).round() as u64;
    jittered.max(1)
}

#[cfg(test)]
mod tests {
    use super::{doubling_ms, jitter_ms};

    #[test]
    fn doubles_then_caps() {
        assert_eq!(doubling_ms(250, 1, 60_000), 250);
        assert_eq!(doubling_ms(250, 2, 60_000), 500);
        assert_eq!(doubling_ms(250, 3, 60_000), 1_000);
        assert_eq!(doubling_ms(250, 40, 60_000), 60_000);
        assert_eq!(doubling_ms(250, 0, 60_000), 250, "0 次同 1 次");
        assert_eq!(
            doubling_ms(250, u32::MAX, u64::MAX),
            250 << 20,
            "翻倍次数有上限"
        );
    }

    #[test]
    fn jitter_stays_within_15_percent() {
        assert_eq!(jitter_ms(10_000, 0.0), 8_500);
        assert_eq!(jitter_ms(10_000, 1.0), 11_500);
        assert_eq!(jitter_ms(10_000, 0.5), 10_000);
        assert_eq!(jitter_ms(20_000, 0.0), 17_000);
        assert_eq!(jitter_ms(300_000, 1.0), 345_000);
        assert_eq!(jitter_ms(0, 0.5), 1);
    }

    /// 收拢前各处各写一份的公式（照原样抄在这里），参数照旧时逐点对拍。
    #[test]
    fn agrees_with_each_former_formula() {
        // 竞技场写盘：250 ms 起、封顶 60 s
        let arena = |n: u32| (250_i64 << n.saturating_sub(1).min(20)).min(60_000);
        // 品质写盘：250 ms 起，生产传的上限是 i64::MAX，等于不设上限
        let quality = |n: u32| 250_i64 << n.saturating_sub(1).min(20);
        // 常驻循环重启：250 ms 起、封顶 30 s
        let restart = |n: u32| {
            250_u64
                .saturating_mul(1_u64 << n.saturating_sub(1).min(16))
                .min(30_000)
        };
        for n in 0..=70 {
            assert_eq!(
                i64::try_from(doubling_ms(250, n, 60_000)),
                Ok(arena(n)),
                "n={n}"
            );
            assert_eq!(
                i64::try_from(doubling_ms(250, n, u64::MAX)),
                Ok(quality(n)),
                "n={n}"
            );
            assert_eq!(doubling_ms(250, n, 30_000), restart(n), "n={n}");
        }
        // OBS / Twitch 重连：等待基数从下限起、每等一次翻倍并封顶（Twitch 先把基数夹进 [下限, 上限]）。
        // 下限 50 ms 是 OBS 单测注入的值。
        for (min, max) in [
            (10_000_u64, 60_000),
            (50, 60_000),
            (1, 60_000),
            (10_000, 300_000),
        ] {
            let mut base = min;
            for n in 1..=70 {
                let clamped = base.clamp(min, max);
                assert_eq!(
                    doubling_ms(min, n, max),
                    clamped,
                    "min={min} max={max} n={n}"
                );
                base = (clamped * 2).min(max);
            }
        }
        // 抖动：OBS 至少 1 ms；Twitch 不夹，它的基数不低于 10 s，夹不到
        let obs = |d: u64, r: f64| ((d as f64 * (0.85 + r * 0.3)).round() as u64).max(1);
        let twitch = |d: u64, r: f64| (d as f64 * (0.85 + r * 0.3)).round() as u64;
        for d in [0, 1, 50, 10_000, 20_000, 60_000, 300_000] {
            for r in [0.0, 0.1, 0.25, 0.5, 0.75, 0.999] {
                assert_eq!(jitter_ms(d, r), obs(d, r), "d={d} r={r}");
                if d >= 10_000 {
                    assert_eq!(jitter_ms(d, r), twitch(d, r), "d={d} r={r}");
                }
            }
        }
    }
}
