//! 备份占用上限（用户 2026-10-11 裁定）的宿主侧换算与自动清理挂点。
//!
//! 默认 2 GB、用户可改（`backupQuotaGb`，0 = 不限）；手动备份从不自动删；超限先自动清理较旧的自动备份
//! （每类保留最新一份），仍超限由主窗弹窗请用户勾选删除（`get-backup-usage` / `delete-backups`）。
//! 清点与清理本身在 hm-data（`fs::backup_quota`），这里只做 GB → 字节换算与「清理 + 记日志」。
//!
//! 放在 `stores` 下而不是 `ipc::data`：启动换入恢复（`app`）与 `backup-data` / `clear-matches`（`ipc`）都要调，
//! 放进 ipc 会多出一条 app → ipc 的模块边、把 app / diagnostics / ipc 绕成环（`cargo xtask mod-cycles`）。
//! 本模块只依赖 hm-data 与 tracing，不得引用 app / ipc。

/// 1 GB（1024³ 字节）。
const BYTES_PER_GB: f64 = 1_073_741_824.0;

/// `backupQuotaGb`（GB）→ 字节上限：× 1024³ 取整；0 / 负数 / 非有限 = 0（不限）。
///
/// 设置净化已把值夹进 0–200 GB（≈2.1e11 字节），取整后远在 `u64` 范围内且恒为正；`f64 as u64` 本身是饱和转换
/// （越界夹到端点、NaN → 0），即使绕过净化也不会出未定义值。
#[must_use]
pub(crate) fn backup_quota_cap_bytes(gb: f64) -> u64 {
    if !gb.is_finite() || gb <= 0.0 {
        return 0;
    }
    (gb * BYTES_PER_GB).round() as u64
}

/// 自动清理挂点（手动备份后 / 清除前备份发布后 / 启动换入恢复后）：按上限清理较旧的自动备份，只记日志、不报错。
/// `when` 只进日志（`backup` / `clear` / `restore`）。
pub(crate) fn enforce_backup_quota_logged(
    user_data: &std::path::Path,
    cap_bytes: u64,
    when: &str,
) -> hm_data::fs::backup_quota::QuotaReport {
    let report = hm_data::fs::backup_quota::enforce_backup_quota(user_data, cap_bytes);
    if !report.pruned.is_empty() || report.over_cap {
        tracing::info!(
            "[backup-quota] {when}：自动清理 {} 个较旧的自动备份 {:?}；占用 {} / 上限 {} 字节{}",
            report.pruned.len(),
            report.pruned,
            report.total_bytes,
            report.cap_bytes,
            if report.over_cap {
                "，仍超限（待用户在主窗选择删除）"
            } else {
                ""
            }
        );
    }
    report
}

#[cfg(test)]
mod tests {
    use super::backup_quota_cap_bytes;

    #[test]
    fn quota_gb_converts_to_bytes_and_zero_means_unlimited() {
        assert_eq!(backup_quota_cap_bytes(2.0), 2 * 1024 * 1024 * 1024);
        assert_eq!(backup_quota_cap_bytes(0.5), 512 * 1024 * 1024);
        assert_eq!(backup_quota_cap_bytes(200.0), 200 * 1024 * 1024 * 1024);
        for unlimited in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert_eq!(backup_quota_cap_bytes(unlimited), 0, "{unlimited} = 不限");
        }
    }
}
