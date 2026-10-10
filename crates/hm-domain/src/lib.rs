//! # hm-domain
//!
//! HearthMate 的**宿主业务规则层**：从 `hm-app` 下沉出来的纯逻辑（外审 A1 / A2，WP-2C）。
//! 输入是设置值、探测结果与契约类型，输出是策略判定、规整后的设置、状态页 / 引导 VM 与 IPC 校验结论；
//! **不碰 IO / 线程 / Tauri**——读写文件、出网、起线程、窗口句柄一律留在 `hm-app`，由它把结果喂进来。
//!
//! 与相邻 crate 的分工（方案 `impl/r15/WP-2C-PLAN.md` §2.3）：
//!
//! - `hm-core` 是「日志→VM」纯引擎，`hm-data` / `hm-golden` 都依赖它；宿主文案与设置规则放这里，
//!   改状态页文案只重编本 crate 与 `hm-app`，不连带重编数据层与金标。
//! - 依赖只许 `hm-contract`、`hm-core`、`serde`、`serde_json`、`indexmap`、`regex`；
//!   不许依赖 tokio / tauri / reqwest / `hm-data` / `hm-memory`（xtask 用例
//!   `repo_locks::hm_domain_dependencies_stay_on_the_allowlist` 锁住）。
//! - `std::fs` / `std::net` / `std::thread` 由本 crate 的 `clippy.toml`（`disallowed-methods` /
//!   `disallowed-types`）拦；测试夹具确需读文件时就地写 `#[expect(clippy::disallowed_methods, reason = …)]`。
//! - **不得被 `hm-ui` 依赖**：渲染层只依赖 `hm-contract`，wasm 体积不受本 crate 影响
//!   （xtask 用例 `repo_locks::hm_ui_never_depends_on_hm_domain` 锁住）。外审 A6 要的「可编 wasm32 的共享
//!   逻辑 crate」另立项，不是本 crate。
//!
//! 搬迁规则（方案 §2.4）：模块下沉后，`hm-app` 原文件留一行垫片 `pub use hm_domain::X::*;`，
//! `crate::policy::…`、`ts_contract.rs` 的 `hm_app::…` 路径不变；整文件搬迁用 `git mv`，
//! 搬迁时不动 `#[serde]` 属性（契约输出须逐字节一致）。
//!
//! W0 / P0-2 预声明了下表全部模块（空壳），按方案 §3 的分波逐个填入；波次栏标「已下沉」的已填入（截至 W3 / P3-1），
//! 其余仍是空壳。来源栏写 hm-app 的文件与搬了什么，不写行号（随提交漂移）。
//!
//! | 模块 | 从 hm-app 哪里搬来 | 波次 |
//! | --- | --- | --- |
//! | [`policy`] | `policy.rs` 全部 + `integrations/obs.rs` 的 `obs_should_hold_quit`；吃 `hm_memory::protocol::HsWindow` 原始快照的 `hs_window_fingerprint` / `hs_window_to_vm` / `overlay_placement` 三个 `pub fn` 及两个私有换算（`window_mode_str` / `window_mode_vm`）、与 `ipc::validate` 对拍的契约用例留 hm-app | W1 / P1-1，已下沉 |
//! | [`labels`] | `windows.rs` 的窗口标签常量 | W1 / P1-1，已下沉 |
//! | [`log_config_text`] | `log_config.rs` 里 `log.config` 文本读改写的纯逻辑（碰环境变量 / 文件的留 hm-app） | W1 / P1-2，已下沉 |
//! | [`streamer`] | `integrations/streamer.rs`（主播模式脱敏） | W1 / P1-3，已下沉 |
//! | [`settings_rules`] | `settings.rs` 的 schema、sanitize、migrate、redact 与默认值（落盘、密钥后端、`SettingsStore` 留 hm-app） | W2 / P2-1，已下沉 |
//! | [`text`] | `skin_presets.rs` 的 `has_windows_drive_prefix` / `decode_file_url`、`logging.rs` 的 `url_userinfo_at`（及两个私有判据）；`log_config.rs` 没有要搬的 | W2 / P2-1，已下沉 |
//! | [`status`] | `status.rs` 的汇总入口（`status_vm`、`arena_context`、`RowState`） | W3 / P3-1，已下沉 |
//! | [`status_input`] | `status.rs` 拆出的 `StatusInput` / `StatusFlags` 与 `text_on` / `flag_on` / `hs_path_rejected` / `pick_first_err`；另新增设置读取口 `SettingsView`（hm-app 为 `SettingsStore` 实现） | W3 / P3-1，已下沉 |
//! | [`status_page`] | `status_page.rs`（`from_settings` 改泛型 `S: SettingsView`；热键行 id 查 [`settings_ui_schema`] 的行表（W4 删了过渡表）；深链锚点用例留 hm-app） | W3 / P3-1，已下沉 |
//! | [`onboarding`] | `onboarding.rs`（去掉 ui_mode 部分；走真实 `SettingsStore` 落盘的引导开关用例留 hm-app） | W3 / P3-1，已下沉 |
//! | [`ui_mode`] | `onboarding.rs` 拆出的 `ui_mode_show_patch` / `UI_MODE_SHOW_KEYS` / `NORMAL_MODULE_OFF`（及计数器表口径的转出） | W3 / P3-1，已下沉 |
//! | [`ipc_validate`] | `ipc/validate.rs`（调 `hm_data::normalize_meta_format` 的函数留 hm-app；卡面外联限流器在 hm-app 的 `card_art::CardArtLimiter`） | W3 / P3-3，已下沉 |
//! | [`settings_ui_schema`] | `settings/ui_schema.rs` + `settings/ui_schema_tests.rs` | W4 / P4-1，已下沉 |
//! | [`window_geometry`] | `windows.rs` 的窗口几何（可选） | W5 |

#![forbid(unsafe_code)]
#![deny(missing_debug_implementations)]

// W1
pub mod labels;
pub mod log_config_text;
pub mod policy;
pub mod streamer;

// W2
pub mod settings_rules;
pub mod text;

// W3
pub mod ipc_validate;
pub mod onboarding;
pub mod status;
pub mod status_input;
pub mod status_page;
pub mod ui_mode;

// W4 / W5
pub mod settings_ui_schema;
pub mod window_geometry;
