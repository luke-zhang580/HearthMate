//! 启动顺序、状态装配、广播与退出清理。
//!
//! # 启动顺序与依赖
//!
//! 第一阶段（[`boot`]，在 `setup()` 里）：
//!
//! 1. 日志（最先，后面每一步的失败都要能落盘）
//! 2. 设置（`SettingsStore::load`，坏档备份 / 迁移 / 密钥）
//! 3. i18n（按 `settings.lang` 读字典）
//! 4. 上下文装配（`AppContext` 进 `manage`）
//! 5. 主窗接线 → 托盘 → 热键 → 自启 → 按 `startMinimized` 决定显不显示
//!
//! 第二阶段（[`boot_runtime`]，在 `RunEvent::Ready` 上，事件循环已经在跑）：
//!
//! 6. 按悬浮层显隐策略建立窗口与独立面板
//! 7. 常驻服务：跟窗采样 / 穿透轮询 / 剪贴板 / 进程探测 / 更新检查
//!
//! 为什么要分两段见 [`boot_runtime`] 的文档。`--smoke` 时第二阶段整段不跑。

use serde_json::{Map, Value};
use tauri::{AppHandle, Manager as _};

use crate::context::{AppContext, AppPaths, I18n, ShellState};
use crate::settings::SettingsStore;
use hm_data::state_view::{attach_store_lookups, StoreLookups};

mod boot;
use boot::with_arena_deck_frame_stats;
#[cfg(test)]
use boot::{apply_fresh_install_lang, os_locale, pick_os_locale};
pub use boot::{boot, boot_runtime, start_hidden};
#[cfg(test)]
pub(crate) use boot::{ready_steps, ReadyEffects};

mod autostart;
pub use autostart::{
    apply_auto_launch_on_boot, apply_auto_launch_user_toggle, portable_autostart_command,
    startup_approved_disabled, windows_autostart_plan, AutoLaunchSource, WindowsAutostartPlan,
    AUTOSTART_ENTRY_NAME,
};
#[cfg(test)]
use autostart::{auto_launch_on_boot, auto_launch_user_toggle};

mod frame;
#[cfg(test)]
pub use frame::build_frame_with;
#[cfg(test)]
use frame::{attach_arena_package_hints, scoped_fields};
pub use frame::{build_hs_vm_with, compose_frame};

mod broadcast;
pub use broadcast::{
    arena_offer_input, install_bus_hooks, maybe_flash_turn, prewarm_frame_memos,
    push_renderer_ready, serial_frame, state_snapshot, state_snapshot_for,
};

mod hs_process;
use hs_process::hs_window_handle;
pub use hs_process::spawn_hs_process_check;
pub(crate) use hs_process::{
    note_hs_launch, probe_hs_launch, refresh_client_config, refresh_hs_install_dir,
};
#[cfg(test)]
pub(crate) use hs_process::{
    note_hs_process_probe, process_io_steps, refresh_hs_install_dir_in, ProcessIoEffects,
};

mod exit;
#[cfg(test)]
use exit::settle_then_exit;
#[cfg(test)]
pub(crate) use exit::shutdown_steps;
pub use exit::{
    handle_exit_request, on_exit_requested, on_second_instance, restart_after_exit_requested,
    shutdown, ExitEffects,
};
#[cfg(test)]
pub(crate) use exit::{note_second_instance, ShutdownEffects};

/* ─────────────────────────────── 装配 ─────────────────────────────── */

/// 生产的 [`ReadyEffects`]。
struct TauriReady<'a> {
    app: &'a AppHandle,
    smoke: bool,
}

/* ─────────────────── 引擎 → 存储的落库链 ─────────────────── */

// 落库编排（drain_engine / deliver_drain / flush_drains / 今日战绩回喂）由 `crate::drain` 负责。
// 本模块装配持久化线程与「对局没存上」系统通知；下面的导入供装配代码使用。
use crate::drain::sync_session_rows;
use crate::drain::{deliver_drain, drain_engine, flush_drains};

/// 「对局没存上」系统通知的本次运行状态。`seen` 归持久化线程的 `after` 回调独占；`last_sent` 与发通知的
/// 阻塞任务共享（上一条真正发出的时刻，epoch ms；0 = 本次运行还没发过）。
#[derive(Debug, Default)]
struct LostMatchNotice {
    seen: i64,
    last_sent: std::sync::Arc<std::sync::atomic::AtomicI64>,
}

/// 两个自启入口的失败（平台不支持 / 写失败；同一份已写进 `autoLaunchError` 供状态页提示）。`Display` 是原文。
#[derive(Debug, thiserror::Error)]
#[error("{}", .0.detail)]
pub struct AutoLaunchError(hm_contract::types::HostErrorVM);

/* ─────────────────────────────── 状态 ─────────────────────────────── */

// 生产帧只由 serial_frame 装配：采数据面、引擎发布快照、设置快照，再短取壳层；
// compose_frame 在各内容锁外合成、脱敏与序列化。Broadcaster 在输入采齐后生成全局 seq。

pub use crate::engine_host::{EngineFrameInput, EngineHsInput};

/// 帧的壳层侧输入；壳层字段在锁内采集，对局快照读取与序列化在壳层锁外。
#[derive(Debug)]
pub struct ShellFrameInput {
    /// 主播模式的脱敏文案（对手 / 对手 {n}）；`None` = 不脱敏
    mask: Option<(String, String)>,
    hs: hm_contract::types::HsVM,
    lang: String,
    /// 脱敏后的设置分片（按修订号记忆化：命中时只克隆 `Arc`）
    settings: (u64, std::sync::Arc<Value>),
    /// 状态页健康汇总要读的设置开关（`AppState.status`）
    status_flags: hm_domain::status_input::StatusFlags,
    /// 状态页整页 / 首启引导要读的其余设置（`StatusVM.page` / `.onboarding`）
    page_settings: hm_domain::status_page::StatusPageSettings,
    /// 安装目录 `client.config` 读改写失败的原文（状态页「日志大小上限」一行，不进 `hs`）
    client_config_error: Option<hm_contract::types::HostErrorVM>,
    /// 悬浮层阶段机要读的设置开关（`AppState.overlay`）
    overlay_flags: hm_core::overlay_vm::OverlayFlags,
    trackers_in_background: bool,
}

/// 测试使用的悬浮层设置投影入口；规则由 `settings_state::overlay_flags_of` 提供。
/// `showBgPanel` 仅显式 false 关闭，缺省按开。
#[cfg(test)]
pub(crate) use crate::settings_state::overlay_flags_of;

/// 悬浮层 / 独立面板收的 `status`：整页与首启引导是主窗专属，只留这两项（字段序同 `StatusVM`）。
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct OverlayStatus<'a> {
    health: &'a hm_contract::types::StatusHealthVM,
    arena_context: bool,
}

/// 一帧里的数据面快照（在 `Ctx` 锁**之外**算好再传进 [`ShellFrameInput::collect`] / [`compose_frame`]）。
///
/// 进 `hs` / `cardsDb` 的字段一律是契约类型：[`build_hs_vm_with`] 按结构体字面量逐字段
/// 填 `HsVM`，漏一个字段编译不过；手拼 `Map` 时代那种「数据面没带、帧里静默缺键」不再可能。
#[derive(Debug, Clone, Default)]
pub struct DataPlane {
    /// `AppState.cardsDb`（含 source / build / status / 下载进度）
    pub cards_db: hm_contract::types::CardsDbVM,
    /// `AppState.cloud` 的记忆化分片，带 revision
    pub cloud: crate::state::ShardValue,
    /// `AppState.metaStats`（带 revision）
    pub meta: crate::state::ShardValue,
    /// `AppState.metaStatsSources`（带 revision）
    pub meta_sources: crate::state::ShardValue,
    /// `AppState.metaStatsSample`
    pub meta_sample: bool,
    pub cloud_stats_enabled: Option<bool>,
    pub constructed_mulligan_pending: bool,
    pub constructed_mulligan: Option<
        std::sync::Arc<
            indexmap::IndexMap<String, hm_core::overlay_stage::ConstructedMulliganStageStat>,
        >,
    >,
    pub constructed_detail_raw: Option<std::sync::Arc<serde_json::Value>>,
    pub arena_mulligan:
        Option<indexmap::IndexMap<String, hm_core::overlay_stage::ArenaMulliganStageStat>>,
    pub arena_discover: Option<hm_contract::types::DiscoverVM>,
    pub matches_revision: i64,
    pub arena_revision: i64,
    /// `hs.arenaSeason`
    pub arena_season: hm_contract::types::ArenaSeasonVM,
    /// `hs.arenaRunsTotal`（全量轮次数，不限赛季窗口）
    pub arena_runs_total: i64,
    /// `hs.pendingMatchWrites`
    pub pending_match_writes: Option<hm_contract::types::PendingMatchWritesVM>,
    /// `hs.lostMatches`
    pub lost_matches: Option<hm_contract::types::LostMatchesVM>,
    /// `hs.arenaDraftMode`
    pub arena_draft_mode: Option<String>,
    /// `hs.arenaOffer`（内存三选一候选 + `arena_pick_score` 评分）
    pub arena_offer: Option<hm_contract::types::ArenaOfferVM>,
    pub arena_drafted: std::sync::Arc<Vec<hm_contract::arena_draft::ArenaDraftedCardVM>>,
    /// `hs.cloudStatsUpdatedAt` / `FetchedAt` / `StaleAt`
    pub cloud_stats_updated_at: Option<i64>,
    pub cloud_stats_fetched_at: Option<i64>,
    pub cloud_stats_stale_at: Option<i64>,
    /// `hs.cardSetsDegraded`
    pub card_sets_degraded: bool,
    /// `hs.updateSourceConfigured`（内嵌更新源 `update::BUNDLED_UPDATE_REPO` / 环境变量解析得出）。
    ///
    /// **不在 `Ctx` 里**：`update_repo` 挂在 `AppContext` 上，而 [`build_hs_vm_with`] 只拿得到
    /// 锁内状态——早先的缺口（状态页恒显示「更新源未配置」），已随数据面补上。
    pub update_source_configured: bool,
    /// 四个存储的存档问题（设置那一份由 [`build_hs_vm_with`] 自己加）
    pub store_issues: Vec<hm_contract::types::StoreIssue>,
    /// `hs.loopHealth`（住在 `AppContext` 上而不在 `Ctx` 里，所以随数据面带进锁内）
    pub loop_health: hm_contract::types::LoopHealthVM,
    /// 壳层状态：三个集成的状态 + 独立卡组面板存活
    pub shell: crate::context::ShellPlane,
    /// `hs.restoreNotice`：本次启动「从备份恢复」的换入结论（首帧 toast）
    pub restore_notice: Option<hm_contract::types::RestoreNoticeVM>,
    /// 锁外取好的查表面（卡组战绩 / 重逢战绩 / 发现胜率 / 战棋云端英雄 / 官方榜）
    pub lookups: std::sync::Arc<StoreLookups>,
    /// 侧车牌集帧计数的已发布快照（`hs.memReader.arenaDeckFrameStats`）。
    ///
    /// 原先 `build_hs_vm` 在 `Ctx` 锁内去取进程级 static 的锁；现在住在
    /// [`crate::stores::Stores`] 里、随数据面在锁外取。
    pub arena_deck_frame_stats: Option<crate::arena_mem_deck::ArenaDeckFrameStats>,
    /// `hs.arenaRedraft`：地下竞技场输后重抽的整副排序
    pub arena_redraft: Option<hm_contract::types::ArenaRedraftVM>,
    /// 本机「传说 → 组卡」表的查表索引（`opp.arenaPackageHints` 的数据源）
    pub arena_packages: std::sync::Arc<hm_data::arena::packages::ArenaPackageIndex>,
    /// `hs.netHealth`（离线快照模式 / 国服官网卡库兜底不可用）
    pub net_health: Option<hm_contract::types::NetHealthVM>,
    /// 皮肤分片的记忆化（[`AppContext::skin_shards`]）：[`compose_frame`] 按本帧的设置分片取 `skin` 分片
    pub skin: std::sync::Arc<crate::skin_vm::SkinShardCache>,
}

// 独立卡组面板的存活由 `crate::windows::note_extra_deck_window` 记账，销毁回调由 windows 处理。

/* ─────────────────────────────── 广播 ─────────────────────────────── */

// 投递 / 分发 / 去抖广播 / 设置合并写由 `crate::bus` 负责。建帧（`serial_frame`）与
// flush 之后的上层副作用经 `install_bus_hooks` 挂到总线上；此处导入供本模块使用。
use crate::bus::{broadcast, dispatch_via, SerialFrame};

/// 生产的 [`ProcessIoEffects`]（阻塞池线程上：没有 [`crate::blocking::OnBlockingPool`] 造不出来）。
struct TauriProcessIo<'a> {
    handle: &'a AppHandle,
    ctx: &'a AppContext,
    smoke: bool,
    _pool: crate::blocking::OnBlockingPool,
}

/* ─────────────────────────────── 退出 ─────────────────────────────── */

/// 生产的 [`ExitEffects`]：Tauri 的退出 API + 真的清理 / OBS 收尾。
struct TauriExit<'a> {
    app: &'a AppHandle,
    api: &'a tauri::ExitRequestApi,
}

/// 生产的 [`ShutdownEffects`]。
struct TauriShutdown<'a> {
    app: &'a AppHandle,
}

/// 落库链（[`deliver_drain`]）的接线测试：好友局开关、段位 / 战棋分补录、礼包面卡、侧车牌集。
#[cfg(test)]
#[path = "app_drain_tests.rs"]
mod drain_tests;

#[cfg(test)]
#[path = "app_shutdown_tests.rs"]
mod shutdown_tests;

#[cfg(test)]
#[path = "app_tests.rs"]
mod tests;
