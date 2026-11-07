//! 状态汇总的输入（[`StatusInput`] / [`StatusFlags`]）、设置读取口（[`SettingsView`]）与判定小函数（`text_on`、
//! `flag_on`、`hs_path_rejected`、`pick_first_err`）。
//!
//! 从 hm-app `src/status.rs` 拆出（WP-2C W3 / P3-1），供 [`crate::status`]、[`crate::status_page`]、
//! [`crate::onboarding`] 共用——三者都只向下引本模块，断开 status ↔ status_page ↔ onboarding 的环。
//! hm-app 的 `status.rs` 垫片同时 `pub use` 本模块与 [`crate::status`]，`crate::status::{StatusFlags, StatusInput}`
//! 路径不变。

use hm_core::types::{CardsDbVM, GameVM, HsVM};
use serde_json::Value;

/// 状态页 / 首启引导从设置里读值的口（WP-2C W3 / P3-1）：hm-domain 不认识 hm-app 的 `SettingsStore`
/// （落盘、密钥后端都在那边），[`StatusFlags::from_settings`] 与
/// [`StatusPageSettings::from_settings`](crate::status_page::StatusPageSettings::from_settings) 只经这几个方法读。
/// hm-app 为 `SettingsStore` 实现（各方法转调同名固有方法）；测试可用任意内存实现。
pub trait SettingsView {
    /// 读一个键的原值（含默认值）；没有这个键 `None`。
    fn get(&self, key: &str) -> Option<&Value>;
    /// 读 bool 键；缺失 / 类型不符按 `false`。
    fn flag(&self, key: &str) -> bool;
    /// 读字符串键；缺失 / 类型不符按空串。
    fn text(&self, key: &str) -> &str;
    /// 生效的穿透锁定态：落盘的 `clickThroughLocked` 叠首启预览的临时解锁（hm-app
    /// `SettingsStore::click_through_locked`；状态页读的是生效值，不是盘上原值）。
    fn click_through_locked(&self) -> bool;
}

/// 状态页用到的设置开关（`state.settings` 里那几项；TS 读的是脱敏后的设置分片，这几项不受脱敏影响）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StatusFlags {
    pub overlay_enabled: bool,
    pub click_through_locked: bool,
    pub obs_enabled: bool,
    pub twitch_enabled: bool,
    pub http_overlay_enabled: bool,
    pub cloud_stats_enabled: bool,
    pub memory_reader_enabled: bool,
}

impl StatusFlags {
    /// 从设置里取（帧装配的壳层段在 `Ctx` 锁内调用，微秒级）。
    #[must_use]
    pub fn from_settings<S: SettingsView + ?Sized>(settings: &S) -> Self {
        StatusFlags {
            overlay_enabled: settings.flag("overlayEnabled"),
            click_through_locked: settings.click_through_locked(),
            obs_enabled: settings.flag("obsEnabled"),
            twitch_enabled: settings.flag("twitchEnabled"),
            http_overlay_enabled: settings.flag("httpOverlayEnabled"),
            cloud_stats_enabled: settings.flag("cloudStatsEnabled"),
            memory_reader_enabled: settings.flag("memoryReaderEnabled"),
        }
    }
}

/// [`status_vm`](crate::status::status_vm) 的输入：整帧里状态页读到的那几片。
#[derive(Debug, Clone, Copy)]
pub struct StatusInput<'a> {
    pub hs: &'a HsVM,
    pub cards_db: &'a CardsDbVM,
    pub game: &'a GameVM,
    pub flags: StatusFlags,
    /// `state.cloud?.degraded`（云统计分片原值；是否启用由 [`StatusFlags::cloud_stats_enabled`] 另判）
    pub cloud_degraded: bool,
    /// `state.cloud?.archetypesStale`
    pub archetypes_stale: bool,
    /// `state.cloud?.archetypesPatch`（原型库行复述的标注补丁号，WASM 批 2）
    pub archetypes_patch: Option<&'a str>,
    /// 活动集战绩里有竞技场局（TS 看的是战绩页已加载的那一页缓存，宿主看整个活动集——只会更早亮起）
    pub has_arena_match: bool,
    /// 安装目录 `client.config` 读改写失败的原文（宿主壳层的结论；只有状态页那一行读，不进 `hs`）
    pub client_config_error: Option<&'a str>,
}

/// 字符串字段的 JS 真值：有值且非空。
pub(crate) fn text_on(v: Option<&str>) -> bool {
    v.is_some_and(|s| !s.is_empty())
}

/// 可选布尔的 JS 真值：为 `true`。
pub(crate) fn flag_on(v: Option<bool>) -> bool {
    v == Some(true)
}

/// 安装目录被拒的原因码是否算数（`app.ts` 的 `hsPathRejectedCode`）：只在确实没找到炉石时。
pub(crate) fn hs_path_rejected(hs: &HsVM) -> bool {
    !text_on(hs.hs_path.as_deref()) && text_on(hs.hs_path_rejected.as_deref())
}

/// 结论条 / 侧栏胶囊复述哪条 err（`app.ts` 的 `ERR_PRIORITY`，F2-03）：安装目录 → 跟窗 → 日志配置 →
/// 存档，其余按页面顺序。
const ERR_PRIORITY: [&str; 4] = ["st-hspath", "st-hswindow", "st-logconfig", "st-store"];

/// `pickFirstErr`（`app.ts`）：`ids` 是页面顺序的 err 行 id。
pub(crate) fn pick_first_err<'a>(ids: &[&'a str]) -> Option<&'a str> {
    ERR_PRIORITY
        .iter()
        .find_map(|want| ids.iter().find(|id| **id == *want).copied())
        .or_else(|| ids.first().copied())
}
