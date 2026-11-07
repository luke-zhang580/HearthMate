//! 云统计编排的**纯策略层**（`archive/electron-ts:src/main/mainCloud.ts`）。
//!
//! TS 的 `mainCloud.ts` 一半是 Electron 定时器与 `AppContext` 读写（那部分归 hm-app），
//! 一半是「此刻该不该刷 / 刷完怎么记时间戳 / 退避多久」的判定。本模块只移植后者，
//! hm-app 的 `Stores` 直接拿这些判定函数接定时器，不再抄一遍策略。
//!
//! # TS → Rust
//!
//! | TS（`mainCloud.ts`） | Rust |
//! | --- | --- |
//! | `bgLeaderboardWanted` | [`bg_leaderboard_wanted`] |
//! | `bgLeaderboardRefreshBlocked` | [`bg_leaderboard_refresh_blocked`] |
//! | `cloudStatsRetryFailCount` 的推进 | [`CloudRetryState`] |
//! | `refreshCloudStats` 尾部的时间戳赋值 | [`CloudRefreshOutcome::from_round`] |
//! | `syncCloudStats` 的首刷延迟 | [`startup_delay_ms`] |
//! | `resolveArenaCloudSlice` | [`resolve_arena_cloud_slice`] |
//! | `scheduleConstructedDeckRefresh` 的作废判定 | [`deck_refresh_invalidates_cloud`] |

use super::parse::{
    cloud_fetch_has_any, cloud_fetch_incomplete, cloud_retry_backoff_ms,
    constructed_refresh_identity_key, CloudFetchSizes, CLOUD_RETRY_MAX_MS, CLOUD_STATS_RETRY_MS,
};
use super::slices::{arena_overlay_time_slice, CloudSlice, ARENA_TIME_SLICE};

/// 任一地区成功解析后的刷新间隔。榜单按小时级变动。
pub const BG_LEADERBOARD_REFRESH_MS: i64 = 60 * 60 * 1000;
/// 全失败后的短退避，避免把失败锁死成 30 分钟。
pub const BG_LEADERBOARD_RETRY_MS: i64 = 2 * 60 * 1000;

/// 战棋榜此刻值不值得刷（WP-D）。
///
/// 榜单只有一个用途：把对手昵称对到一个 MMR 上。非战棋对局里这份数据一行也用不上，
/// 而它每轮要向暴雪官网打十几次请求。判据取「并」：`bg_present` 是常态信号，
/// `game_type` 覆盖 bgVM 尚未成形（刚进本局、英雄选择之前）的窗口。
#[must_use]
pub fn bg_leaderboard_wanted(bg_present: bool, game_type: Option<&str>) -> bool {
    bg_present || hm_core::game_type::is_battlegrounds_type(game_type)
}

/// 榜单刷新是否被退避挡住。
#[must_use]
pub fn bg_leaderboard_refresh_blocked(now: i64, success_at: i64, failed_at: i64) -> bool {
    if success_at > 0 && now - success_at < BG_LEADERBOARD_REFRESH_MS {
        return true;
    }
    failed_at > 0 && now - failed_at < BG_LEADERBOARD_RETRY_MS
}

/// 连续全失败次数与退避（TS 的模块级 `cloudStatsRetryFailCount`）。
///
/// **成功刷新后必须归零**；`stopCloudStats` 也要清掉，以免禁用后再开沿用旧退避。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CloudRetryState {
    fail_count: i64,
}

impl CloudRetryState {
    /// 新建（计数为 0）。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 当前连续失败次数。
    #[must_use]
    pub fn fail_count(&self) -> i64 {
        self.fail_count
    }

    /// 取本次重试延迟并把计数 +1（TS 的 `scheduleCloudStatsRetry`）。
    pub fn next_delay_ms(&mut self) -> i64 {
        let delay =
            cloud_retry_backoff_ms(self.fail_count, CLOUD_STATS_RETRY_MS, CLOUD_RETRY_MAX_MS);
        self.fail_count += 1;
        delay
    }

    /// 成功刷新后归零。
    pub fn reset(&mut self) {
        self.fail_count = 0;
    }
}

/// 一轮刷新后该做什么。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CloudRoundAction {
    /// 全失败：不得伪报「刚更新」，按指数退避重试。
    #[default]
    RetryAll,
    /// 部分切片仍缺：继续累计失败次数走指数退避（**不得归零**，否则单端点持续 404
    /// 时每轮都被重置回 60 s，退避形同虚设）。
    RetryPartial,
    /// 全部到齐：归零退避，进入固定 12 h 周期。
    Done,
}

/// 由本轮各切片产出量决定动作。
#[must_use]
pub fn cloud_round_action(sizes: CloudFetchSizes) -> CloudRoundAction {
    if !cloud_fetch_has_any(sizes) {
        return CloudRoundAction::RetryAll;
    }
    if cloud_fetch_incomplete(sizes) {
        CloudRoundAction::RetryPartial
    } else {
        CloudRoundAction::Done
    }
}

/// 一轮刷新要写回 `AppContext` 的三个时间戳。
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct CloudRefreshOutcome {
    /// 数据源自报更新时间（`cloudStatsUpdatedAt`）。
    pub updated_at: Option<f64>,
    /// 本地**真正抓到新鲜数据**的时刻（`cloudStatsFetchedAt`）。
    pub fetched_at: Option<f64>,
    /// stale 回落所用缓存的落盘时间（`cloudStatsStaleAt`）。
    pub stale_at: Option<f64>,
    pub action: CloudRoundAction,
}

impl CloudRefreshOutcome {
    /// 按 TS `refreshCloudStats` 尾部的口径组装。
    ///
    /// D-04：`fetchedAt` **只**在新鲜路径取值。TS 曾写 `?? svc.staleUpdatedAt`，
    /// 把「过期缓存的落盘时间」当抓取时间填进来，状态页会拿一份几天前的缓存显示
    /// 「更新于 …」；这里严格分离，全部 stale 回落时 `fetched_at` 保持缺省，
    /// 由 `stale_at` 如实交代缓存时间（该路径 `cloudDegraded()` 同时为真）。
    #[must_use]
    pub fn from_round(
        sizes: CloudFetchSizes,
        constructed_source_updated_at: Option<f64>,
        constructed_fetched_at: Option<f64>,
        service_updated_at: Option<f64>,
        service_stale_updated_at: Option<f64>,
    ) -> Self {
        let action = cloud_round_action(sizes);
        if action == CloudRoundAction::RetryAll {
            return Self {
                action,
                ..Self::default()
            };
        }
        Self {
            updated_at: constructed_source_updated_at,
            fetched_at: constructed_fetched_at.or(service_updated_at),
            stale_at: service_stale_updated_at,
            action,
        }
    }
}

/// 启动首刷延迟（TS `syncCloudStats` 里的 `cloudStartupDelayMs(age)`）。
#[must_use]
pub fn startup_delay_ms(oldest_cache_age_ms: Option<f64>) -> i64 {
    super::parse::cloud_startup_delay_ms(
        oldest_cache_age_ms.map(|a| a as i64),
        super::parse::CLOUD_CACHE_TTL_MS,
    )
}

/// `last-patch` 默认再按 Firestone overlay 补丁龄改 `past-3`；用户显式切片不改。
///
/// `patch_date_ms` 由调用方从 `loadArenaMetaPatch()` 的 `date` 解析（失败传 `None`）。
#[must_use]
pub fn resolve_arena_cloud_slice(
    settings: &CloudSlice,
    patch_date_ms: Option<i64>,
    now_ms: i64,
) -> CloudSlice {
    let user = settings
        .arena_time_slice
        .clone()
        .unwrap_or_else(|| ARENA_TIME_SLICE.to_string());
    CloudSlice {
        constructed_rank: settings.constructed_rank.clone(),
        constructed_time: settings.constructed_time.clone(),
        // TS 的 `cloudSliceFromSettings` 不带 format：由对局注入，这里保持缺省
        constructed_format: None,
        bg_mmr_slice: settings.bg_mmr_slice.clone(),
        bg_time_slice: settings.bg_time_slice.clone(),
        arena_time_slice: Some(arena_overlay_time_slice(Some(&user), patch_date_ms, now_ms)),
    }
}

/// 卡组刷新键变化时，旧云数据要不要作废。
///
/// 牌表 / 格式 / 职业变了才作废；切片段（先后手 / 对阵）变化**保留**旧云数据，
/// 避免换牌一开始把留牌率打成「无统计」。
#[must_use]
pub fn deck_refresh_invalidates_cloud(prev_key: &str, next_key: &str) -> bool {
    !prev_key.is_empty()
        && constructed_refresh_identity_key(prev_key) != constructed_refresh_identity_key(next_key)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cloud::parse::{build_constructed_refresh_key, constructed_mulligan_slice_from};
    use crate::cloud::slices::default_cloud_slice;

    fn sizes(bg: usize, constructed: bool) -> CloudFetchSizes {
        CloudFetchSizes {
            bg,
            arena: bg,
            arena_ug: bg,
            archetypes: bg,
            constructed,
        }
    }

    #[test]
    fn leaderboard_wanted_covers_pre_bgvm_window() {
        assert!(bg_leaderboard_wanted(true, None));
        assert!(bg_leaderboard_wanted(false, Some("GT_BATTLEGROUNDS_DUO")));
        assert!(!bg_leaderboard_wanted(false, Some("GT_RANKED")));
        assert!(!bg_leaderboard_wanted(false, None));
    }

    #[test]
    fn leaderboard_backoff_uses_both_clocks() {
        let now = 10_000_000i64;
        assert!(
            bg_leaderboard_refresh_blocked(now, now - 1000, 0),
            "刚成功过"
        );
        assert!(!bg_leaderboard_refresh_blocked(
            now,
            now - BG_LEADERBOARD_REFRESH_MS - 1,
            0
        ));
        assert!(
            bg_leaderboard_refresh_blocked(now, 0, now - 1000),
            "刚失败过"
        );
        assert!(!bg_leaderboard_refresh_blocked(
            now,
            0,
            now - BG_LEADERBOARD_RETRY_MS - 1
        ));
        assert!(!bg_leaderboard_refresh_blocked(now, 0, 0));
    }

    #[test]
    fn retry_state_doubles_then_resets() {
        let mut state = CloudRetryState::new();
        assert_eq!(state.next_delay_ms(), 60_000);
        assert_eq!(state.next_delay_ms(), 120_000);
        assert_eq!(state.fail_count(), 2);
        state.reset();
        assert_eq!(state.next_delay_ms(), 60_000);
    }

    /// 连续失败一路走下去，每次的等待与收拢到 `crate::backoff` 之前的公式（照原样抄在这里）逐次一致。
    #[test]
    fn retry_state_agrees_with_the_former_formula() {
        let former =
            |n: i64| CLOUD_RETRY_MAX_MS.min(CLOUD_STATS_RETRY_MS.saturating_mul(1_i64 << n));
        let mut state = CloudRetryState::new();
        for n in 0..=62 {
            assert_eq!(state.next_delay_ms(), former(n), "n={n}");
        }
    }

    #[test]
    fn round_action_distinguishes_total_and_partial_failure() {
        assert_eq!(
            cloud_round_action(sizes(0, false)),
            CloudRoundAction::RetryAll
        );
        assert_eq!(
            cloud_round_action(sizes(0, true)),
            CloudRoundAction::RetryPartial
        );
        assert_eq!(
            cloud_round_action(sizes(1, false)),
            CloudRoundAction::RetryPartial
        );
        assert_eq!(cloud_round_action(sizes(1, true)), CloudRoundAction::Done);
    }

    #[test]
    fn outcome_never_borrows_stale_time_as_fetched() {
        // 全部 stale 回落：service.updated_at 为 None，只有 stale
        let out =
            CloudRefreshOutcome::from_round(sizes(1, true), Some(900.0), None, None, Some(500.0));
        assert!(out.fetched_at.is_none(), "D-04：stale 时间不得冒充抓取时间");
        assert_eq!(out.stale_at, Some(500.0));
        assert_eq!(out.updated_at, Some(900.0));
        assert_eq!(out.action, CloudRoundAction::Done);
        // 有新鲜数据时优先用构筑自己的抓取时刻
        let fresh = CloudRefreshOutcome::from_round(
            sizes(1, true),
            Some(900.0),
            Some(1200.0),
            Some(1500.0),
            None,
        );
        assert_eq!(fresh.fetched_at, Some(1200.0));
        // 构筑缺时回落整轮 updated_at
        let mixed = CloudRefreshOutcome::from_round(sizes(1, true), None, None, Some(1500.0), None);
        assert_eq!(mixed.fetched_at, Some(1500.0));
    }

    #[test]
    fn total_failure_outcome_clears_timestamps() {
        let out = CloudRefreshOutcome::from_round(
            sizes(0, false),
            Some(900.0),
            Some(1000.0),
            Some(1100.0),
            Some(1200.0),
        );
        assert_eq!(out.action, CloudRoundAction::RetryAll);
        assert!(out.updated_at.is_none() && out.fetched_at.is_none() && out.stale_at.is_none());
    }

    #[test]
    fn startup_delay_waits_out_ttl() {
        assert_eq!(startup_delay_ms(None), 0);
        assert_eq!(startup_delay_ms(Some(60_000.0)), 12 * 3_600_000 - 60_000);
        assert_eq!(startup_delay_ms(Some(1e15)), 0);
    }

    #[test]
    fn arena_slice_resolution_respects_user_choice() {
        let now = 1_789_819_200_000i64;
        let fresh_patch = now - 24 * 3_600_000;
        let default_slice = default_cloud_slice();
        let resolved = resolve_arena_cloud_slice(&default_slice, Some(fresh_patch), now);
        assert_eq!(resolved.arena_time_slice.as_deref(), Some("past-3"));
        let mut user = default_cloud_slice();
        user.arena_time_slice = Some("past-20".into());
        let kept = resolve_arena_cloud_slice(&user, Some(fresh_patch), now);
        assert_eq!(kept.arena_time_slice.as_deref(), Some("past-20"));
        // 无补丁信息 → 保持 last-patch
        let none = resolve_arena_cloud_slice(&default_slice, None, now);
        assert_eq!(none.arena_time_slice.as_deref(), Some("last-patch"));
        assert!(
            none.constructed_format.is_none(),
            "format 由对局注入，不从设置带"
        );
    }

    #[test]
    fn deck_refresh_only_invalidates_on_identity_change() {
        let deck_a = vec!["A".to_string(), "B".into()];
        let deck_b = vec!["A".to_string(), "C".into()];
        let play = constructed_mulligan_slice_from(Some("play"), None);
        let coin = constructed_mulligan_slice_from(Some("coin"), Some("MAGE"));
        let k1 = build_constructed_refresh_key(&deck_a, &play, "standard", "MAGE");
        let k2 = build_constructed_refresh_key(&deck_a, &coin, "standard", "MAGE");
        let k3 = build_constructed_refresh_key(&deck_b, &play, "standard", "MAGE");
        let k4 = build_constructed_refresh_key(&deck_a, &play, "wild", "MAGE");
        assert!(
            !deck_refresh_invalidates_cloud(&k1, &k2),
            "切片变化不得作废"
        );
        assert!(deck_refresh_invalidates_cloud(&k1, &k3), "牌表变化要作废");
        assert!(deck_refresh_invalidates_cloud(&k1, &k4), "环境变化要作废");
        assert!(!deck_refresh_invalidates_cloud("", &k1), "首次没有旧键");
    }
}
