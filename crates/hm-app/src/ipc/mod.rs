//! IPC 命令面：75 条通道的角色 ACL、入参校验与返回形状。
//!
//! # 通道名 ↔ 命令名的映射
//!
//! Electron 版的 55 条通道名是 **kebab-case**（`get-state` / `deck-lib-save` / …，
//! 登记面见 `archive/electron-ts:src/main/ipcSchema.ts` 的 `IPC_CHANNEL_POLICY`）。Tauri v2 的
//! `#[tauri::command]` **不支持重命名命令本身**——`rename_all` 只作用于**参数名**，
//! 命令名恒等于函数名。因此：
//!
//! **函数名 = 通道名的 snake_case 形式**，渲染层（hm-ui）桥在 `window.__TAURI__.core.invoke()` 之前把 `-` 换成 `_`
//!（`crates/hm-ui/src/bridge.rs` 的 `command_name`：`channel.replace('-', "_")`）。
//!
//! 通道名里只有小写字母与 `-`，`-`→`_` 是**单射**（`tests::channel_to_command_is_injective` 锁死）。
//!
//! # 契约变更：位置参数 → 具名参数
//!
//! Electron 的 `ipcRenderer.invoke(channel, a, b)` 是**位置**参数；Tauri 的 `invoke` 是
//! **具名**参数（对象）。渲染层各调用点直接传具名参数对象，参数名见下表「入参」列，
//! 一律 camelCase（Tauri 命令参数的默认 `rename_all`；注意它只作用于**参数名**，
//! 命令名恒等于函数名）。
//!
//! **唯一登记面是 [`IPC_CHANNEL_POLICY`] 的 [`ChannelPolicy::args`]**（见 `docs/rust/01-前端桥.md` 文首的 r15 现状）：
//! `#[tauri::command]` 的形参名（换算成 camelCase）必须与它逐条一致，由本模块的
//! `tests::command_args_match_real_signatures` 读源码锁死。名字对不上 Tauri **不报错**——形参是 `Option<Value>`，
//! 直接收到 `None`，于是命令静默按「没传参」跑（`overlay-set-ignore` 会变成整层死穿透、
//! `get-match-summary` 会变成永不筛选）。
//!
//! 渲染层（hm-ui）没有第二份入参名表：调用点经 `bridge::cmd` / `bridge::cmd_reply` 传 serde 请求结构体，
//! 序列化后的键就是入参名，由各调用点的原生单测断言 JSON 形状（如 `pages/builder/model.rs` 的
//! `ipc_args_match_ts_shapes`）；通道名字面量由 xtask 的 `hm_ui_command_literals_are_registered_ipc_commands`
//! 锁到 `IPC_COMMANDS`。TS 期的 `api.ts` `IPC_ARG_NAMES`、对拍向量 `ipcArgNames`（`tests/ts_contract.rs` →
//! `vectors.ts` → `tauriBridge.test.ts`）已随 r15 删 TS 一并删除。
//!
//! 所有参数都是 `Option<Value>`：缺参等于 TS 里的 `undefined`，由校验器归一化，
//! **不**让 Tauri 的反序列化先报错——那样渲染层拿到的是 Tauri 的英文异常而不是我们的错误码。
//! 唯一的例外是 `subscribe-state-stream` 的 `onFrame`（tauri `Channel`，见 [`stream`]）：缺参 / 形状不对
//! 由 tauri 拒掉，渲染层对任何失败都只做一件事——退回事件路径。
//!
//! # 契约变更：`overlay-set-ignore`
//!
//! TS 版入参是 `boolean`（悬浮层自己做 hover 命中测试，再告诉主进程要不要穿透）。
//! Tauri 版改为 `{ ignore: boolean, rects?: [{x,y,w,h}] }`：
//!
//! - `ignore` 语义不变（`true` = 请求忽略鼠标），仍然是**严格 true** 才算；
//! - `rects` 是**可交互矩形列表**（逻辑像素、相对悬浮层左上角）。Rust 侧 60 fps 轮询
//!   `GetCursorPos` 做命中测试（规格 §2.4）——WebView2 的 hover 事件在一个
//!   `set_ignore_cursor_events(true)` 的窗口上根本不会到达，只靠前端上报布尔值会死锁在
//!   「穿透了 → 收不到 hover → 永远不解除穿透」。矩形上限 64 条。
//!
//! 与渲染层的约定：面板显隐 / 拖动 / 缩放后各上报一次全量矩形；
//! 空列表 = 「没有可交互区域」= 整层穿透。
//!
//! # 角色 ACL（两道，纵深）
//!
//! 1. **Tauri capability**：`build.rs` 用 `tauri_build::AppManifest::commands` 为 75 条命令
//!    各生成一对 `allow-<command>` / `deny-<command>` 权限，三份
//!    `capabilities/{main,overlay,panel}.json` 按窗口 label 只列本角色该有的那些。
//!    不在列表里的命令在**进入命令体之前**就被拒。
//! 2. **命令体内自查**：按 `Window::label()` 求角色（[`role_of`]），不在白名单里返回
//!    [`reply::forbidden`]——与 TS 端 `ipcSenderAllowed` 同样 fail-close。
//!    这一道不能省：capability 是构建期配置，写错了没有运行期兜底；而且
//!    `panel-*` 是通配匹配，将来多一个 label 不该自动获得权限。
//!
//! 两道的真相单源都是 [`IPC_CHANNEL_POLICY`]：`capabilities` 三份 JSON 的内容由
//! `tests::capabilities_match_policy` 逐条比对，漏一条、多一条都红。

pub mod archetypes;
pub mod bridge;
pub mod cards;
pub mod core;
pub mod data;
pub mod deck;
pub mod renderer_log;
pub mod replay;
pub mod reply;
pub mod settings_ui;
pub mod shell;
pub mod stream;
pub mod twitch_auth;
pub mod validate;

use serde::Serialize;

/// 窗口角色，与 `archive/electron-ts:src/main/ipcSchema.ts` 的 `IpcRole` 逐值对应。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum IpcRole {
    /// 主窗口（全量 API）
    Main,
    /// 全屏悬浮层
    Overlay,
    /// 独立面板（双屏，复用悬浮层的最小暴露面）
    Extra,
}

/// 窗口 label → 角色。未登记的 label 返回 `None`，调用方一律拒绝（fail-close）。
///
/// label 约定与 capabilities 一致：`main` / `overlay` / `panel-<deck|opp|bg|arena>`。
/// **注意**：`panel-` 前缀在这里只做粗匹配，真正的四个面板名由
/// [`crate::policy::EXTRA_PANELS`] 收口——`role_of` 宽一点没关系，
/// 因为除了这四个，别的 `panel-*` 窗口我们根本不会创建。
#[must_use]
pub fn role_of(label: &str) -> Option<IpcRole> {
    match label {
        "main" => Some(IpcRole::Main),
        "overlay" => Some(IpcRole::Overlay),
        _ if label.starts_with("panel-") => Some(IpcRole::Extra),
        _ => None,
    }
}

/// `archive/electron-ts:src/main/ipcSchema.ts` 的 `ipcSenderAllowed`：未登记角色一律 false。
#[must_use]
pub fn role_allowed(role: Option<IpcRole>, allowed: &[IpcRole]) -> bool {
    role.is_some_and(|r| allowed.contains(&r))
}

/// 三档角色白名单（与 TS 端同名常量对应）。
pub const ALL_WINDOWS: &[IpcRole] = &[IpcRole::Main, IpcRole::Overlay, IpcRole::Extra];
pub const MAIN_ONLY: &[IpcRole] = &[IpcRole::Main];
/// 悬浮层与独立面板共用同一最小暴露面。
pub const OVERLAY_WINDOWS: &[IpcRole] = &[IpcRole::Overlay, IpcRole::Extra];
/// 只有全屏悬浮层（IR-G-15）：穿透上报作用在悬浮层窗口上，主窗 / 独立面板持有它只是多给的权限面。
pub const OVERLAY_ONLY: &[IpcRole] = &[IpcRole::Overlay];

/// 一条通道的登记项（TS `IpcChannelPolicy` + 通道名）。
#[derive(Debug, Clone, Copy)]
pub struct ChannelPolicy {
    /// kebab-case 通道名（渲染层书写的那个）
    pub channel: &'static str,
    /// 允许调用的窗口角色白名单
    pub roles: &'static [IpcRole],
    /// 入参名（camelCase，供前端 shim 与文档使用）；空 = 无入参
    pub args: &'static [&'static str],
    /// 校验器名（对应 [`validate`] 里的函数，供文档与审阅对照）
    pub validators: &'static [&'static str],
}

impl ChannelPolicy {
    /// 通道名 → Tauri 命令名（`-` 换 `_`）。
    #[must_use]
    pub fn command(&self) -> String {
        self.channel.replace('-', "_")
    }
}

/// 通道策略表：**唯一登记面**。
///
/// 新增通道必须先在此登记，否则 `tests::command_list_matches_policy` 会红。
/// 顺序照抄 `archive/electron-ts:src/main/ipcSchema.ts` 的 `IPC_CHANNEL_POLICY`，便于逐行对照审阅。
pub const IPC_CHANNEL_POLICY: &[ChannelPolicy] = &[
    // r14-getstate-audience 追加可选的 `audience`：取值与归一同 `subscribe-state-stream`，在命令体里就地归一，
    // 不认识的值按没声明处理，不拒。TS 桥恒不传
    ChannelPolicy {
        channel: "get-state",
        roles: ALL_WINDOWS,
        args: &["audience"],
        validators: &[],
    },
    // 渲染层就绪信号。TS 里是 `ipcMain.on`（无返回值）；Tauri 没有 on/handle 之分，
    // 这里是一条返回 null 的命令，且**常规运行下也有副作用**：补发该窗口的完整快照
    // （Electron 靠 did-finish-load 做这件事，Tauri 的 webview 没有等价事件）。
    ChannelPolicy {
        channel: "renderer-ready",
        roles: ALL_WINDOWS,
        args: &[],
        validators: &[],
    },
    ChannelPolicy {
        channel: "set-lang",
        roles: MAIN_ONLY,
        args: &["lang"],
        validators: &["normalize_lang"],
    },
    ChannelPolicy {
        channel: "set-setting",
        roles: ALL_WINDOWS,
        args: &["patch"],
        validators: &["sanitize_settings_patch"],
    },
    // 跨包（WP-G 悬浮层内切换卡组）：对悬浮层开放。入参仍过 parse_deck_text
    ChannelPolicy {
        channel: "import-deck",
        roles: ALL_WINDOWS,
        args: &["text"],
        validators: &["parse_deck_text"],
    },
    ChannelPolicy {
        channel: "clear-deck",
        roles: MAIN_ONLY,
        args: &[],
        validators: &[],
    },
    ChannelPolicy {
        channel: "import-opp-deck",
        roles: MAIN_ONLY,
        args: &["text"],
        validators: &["parse_deck_text"],
    },
    ChannelPolicy {
        channel: "clear-opp-deck",
        roles: MAIN_ONLY,
        args: &[],
        validators: &[],
    },
    ChannelPolicy {
        channel: "refresh-cards",
        roles: MAIN_ONLY,
        args: &[],
        validators: &[],
    },
    ChannelPolicy {
        channel: "get-match-page",
        roles: MAIN_ONLY,
        args: &["query"],
        validators: &["parse_match_page_query"],
    },
    ChannelPolicy {
        channel: "get-match-detail",
        roles: MAIN_ONLY,
        args: &["key"],
        validators: &["parse_match_key"],
    },
    ChannelPolicy {
        channel: "get-match-summary",
        roles: MAIN_ONLY,
        args: &["query"],
        validators: &["parse_match_filter"],
    },
    ChannelPolicy {
        channel: "get-archive-summary",
        roles: MAIN_ONLY,
        args: &[],
        validators: &[],
    },
    ChannelPolicy {
        channel: "get-arena-runs",
        roles: MAIN_ONLY,
        args: &[],
        validators: &[],
    },
    ChannelPolicy {
        channel: "set-arena-mode",
        roles: MAIN_ONLY,
        args: &["payload"],
        validators: &["parse_arena_mode_payload"],
    },
    ChannelPolicy {
        channel: "set-match-note",
        roles: MAIN_ONLY,
        args: &["payload"],
        validators: &["parse_match_note_payload"],
    },
    // 跨包（WP-G）：悬浮层要列出卡组库才能「切到下一套」；只读，无副作用
    ChannelPolicy {
        channel: "deck-lib-list",
        roles: ALL_WINDOWS,
        args: &[],
        validators: &[],
    },
    ChannelPolicy {
        channel: "analyze-deck",
        roles: MAIN_ONLY,
        args: &["code"],
        validators: &["parse_deck_text"],
    },
    ChannelPolicy {
        channel: "deck-lib-save",
        roles: MAIN_ONLY,
        args: &["payload"],
        validators: &["parse_deck_lib_save"],
    },
    ChannelPolicy {
        channel: "deck-lib-update",
        roles: MAIN_ONLY,
        args: &["payload"],
        validators: &["parse_deck_lib_update"],
    },
    ChannelPolicy {
        channel: "deck-lib-delete",
        roles: MAIN_ONLY,
        args: &["id"],
        validators: &["parse_card_id"],
    },
    ChannelPolicy {
        channel: "deck-lib-save-current",
        roles: MAIN_ONLY,
        args: &[],
        validators: &[],
    },
    // 入参形状已变（见模块头注释）：一个对象 { ignore, rects? }，按登记面叫 payload。
    // 只放行全屏悬浮层（IR-G-15）：命令体覆写全局可交互矩形并作用到悬浮层，主窗从不调用，
    // 独立面板在渲染层就被挡掉（overlayFrame）——两者持有它只会让被注入的页面把悬浮层整层设成不穿透
    ChannelPolicy {
        channel: "overlay-set-ignore",
        roles: OVERLAY_ONLY,
        args: &["payload"],
        validators: &["parse_overlay_ignore", "parse_overlay_rects"],
    },
    ChannelPolicy {
        channel: "open-logs-dir",
        roles: MAIN_ONLY,
        args: &[],
        validators: &[],
    },
    ChannelPolicy {
        channel: "open-backups-dir",
        roles: MAIN_ONLY,
        args: &[],
        validators: &[],
    },
    // 引导第 2 步「我已重启」：炉石退出时会重写 log.config，结论必须重算
    ChannelPolicy {
        channel: "recheck-log-config",
        roles: MAIN_ONLY,
        args: &[],
        validators: &[],
    },
    ChannelPolicy {
        channel: "get-card-details",
        roles: ALL_WINDOWS,
        args: &["cardId", "premium", "context"],
        validators: &["parse_card_id", "parse_premium", "parse_card_query_context"],
    },
    ChannelPolicy {
        channel: "toggle-secret",
        roles: OVERLAY_WINDOWS,
        args: &["cardId"],
        validators: &["parse_card_id"],
    },
    ChannelPolicy {
        channel: "get-http-overlay-url",
        roles: MAIN_ONLY,
        args: &[],
        validators: &[],
    },
    ChannelPolicy {
        channel: "rotate-http-overlay-token",
        roles: MAIN_ONLY,
        args: &[],
        validators: &[],
    },
    ChannelPolicy {
        channel: "export-matches-csv",
        roles: MAIN_ONLY,
        args: &["opts"],
        validators: &["parse_csv_export_opts"],
    },
    ChannelPolicy {
        channel: "backup-data",
        roles: MAIN_ONLY,
        args: &["includeReplays"],
        validators: &["parse_backup_include_replays"],
    },
    ChannelPolicy {
        channel: "export-diagnostics",
        roles: MAIN_ONLY,
        args: &[],
        validators: &[],
    },
    ChannelPolicy {
        channel: "restore-data",
        roles: MAIN_ONLY,
        args: &["opts"],
        validators: &["parse_restore_opts"],
    },
    ChannelPolicy {
        channel: "clear-matches",
        roles: MAIN_ONLY,
        args: &[],
        validators: &[],
    },
    ChannelPolicy {
        channel: "save-share-image",
        roles: MAIN_ONLY,
        args: &["dataUrl"],
        validators: &["parse_share_image_data_url"],
    },
    ChannelPolicy {
        channel: "encode-deck",
        roles: MAIN_ONLY,
        args: &["payload"],
        validators: &["parse_encode_deck"],
    },
    ChannelPolicy {
        channel: "decode-deck",
        roles: MAIN_ONLY,
        args: &["text"],
        validators: &["parse_deck_text"],
    },
    ChannelPolicy {
        channel: "import-opp-from-match",
        roles: MAIN_ONLY,
        args: &["key"],
        validators: &["parse_match_key"],
    },
    ChannelPolicy {
        channel: "export-match-replay",
        roles: MAIN_ONLY,
        args: &["payload"],
        validators: &["parse_replay_export_opts"],
    },
    ChannelPolicy {
        channel: "search-cards",
        roles: MAIN_ONLY,
        args: &["query"],
        validators: &["parse_card_search"],
    },
    ChannelPolicy {
        channel: "hero-dbf-for-class",
        roles: MAIN_ONLY,
        args: &["cardClass"],
        validators: &["parse_hero_class"],
    },
    ChannelPolicy {
        channel: "get-deck-stats",
        roles: MAIN_ONLY,
        args: &["payload"],
        validators: &["parse_deck_stats_query"],
    },
    ChannelPolicy {
        channel: "get-deck-stats-batch",
        roles: MAIN_ONLY,
        args: &["payload"],
        validators: &["parse_deck_stats_batch_query"],
    },
    ChannelPolicy {
        channel: "skin-evaluate-draft",
        roles: MAIN_ONLY,
        args: &["payload"],
        validators: &[],
    },
    ChannelPolicy {
        channel: "skin-pick-image",
        roles: MAIN_ONLY,
        args: &[],
        validators: &[],
    },
    ChannelPolicy {
        channel: "skin-remove-image",
        roles: MAIN_ONLY,
        args: &[],
        validators: &[],
    },
    ChannelPolicy {
        channel: "skin-export",
        roles: MAIN_ONLY,
        args: &["payload"],
        validators: &["parse_skin_export_payload"],
    },
    ChannelPolicy {
        channel: "skin-import",
        roles: MAIN_ONLY,
        args: &[],
        validators: &[],
    },
    ChannelPolicy {
        channel: "skin-preset-list",
        roles: MAIN_ONLY,
        args: &[],
        validators: &[],
    },
    ChannelPolicy {
        channel: "skin-preset-save",
        roles: MAIN_ONLY,
        args: &["payload"],
        validators: &["parse_user_skin_save_payload"],
    },
    ChannelPolicy {
        channel: "skin-preset-rename",
        roles: MAIN_ONLY,
        args: &["payload"],
        validators: &["parse_user_skin_rename_payload"],
    },
    ChannelPolicy {
        channel: "skin-preset-delete",
        roles: MAIN_ONLY,
        args: &["id"],
        validators: &["parse_user_skin_id"],
    },
    ChannelPolicy {
        channel: "skin-preset-select",
        roles: MAIN_ONLY,
        args: &["id"],
        validators: &["parse_user_skin_id"],
    },
    ChannelPolicy {
        channel: "focus-main",
        roles: OVERLAY_WINDOWS,
        args: &["target"],
        validators: &["parse_focus_main_target"],
    },
    // 悬浮层**不直写** overlayHintsSeen（不在写入白名单里），只发这条无参命令
    ChannelPolicy {
        channel: "overlay-hint-shown",
        roles: OVERLAY_WINDOWS,
        args: &[],
        validators: &[],
    },
    ChannelPolicy {
        channel: "overlay-notify",
        roles: OVERLAY_WINDOWS,
        args: &["notice"],
        validators: &["parse_overlay_notice"],
    },
    // EN-07：渲染层异常落主进程日志。所有窗口可用，进程内按条数 / 秒限流（见 renderer_log 模块）
    ChannelPolicy {
        channel: "renderer-log",
        roles: ALL_WINDOWS,
        args: &["payload"],
        validators: &["parse_renderer_log"],
    },
    ChannelPolicy {
        channel: "pick-hs-install-dir",
        roles: MAIN_ONLY,
        args: &[],
        validators: &[],
    },
    ChannelPolicy {
        channel: "get-about-info",
        roles: MAIN_ONLY,
        args: &[],
        validators: &[],
    },
    ChannelPolicy {
        channel: "open-app-dir",
        roles: MAIN_ONLY,
        args: &["kind"],
        validators: &[],
    },
    // WP-4A（PR-02）：「对手原型 × 我的卡组」对阵矩阵；入参同 get-match-summary
    ChannelPolicy {
        channel: "get-archetype-matrix",
        roles: MAIN_ONLY,
        args: &["query"],
        validators: &["parse_match_filter"],
    },
    // WP-4A（PR-01）：应用内刷新原型库——草稿 + 差异报告 → 用户确认才写入 → 可撤销
    ChannelPolicy {
        channel: "refresh-archetypes",
        roles: MAIN_ONLY,
        args: &["payload"],
        validators: &["parse_refresh_archetypes_payload"],
    },
    // WP-4E / F1-10：战绩页逐回合回放（读 `<userData>/replays/` 的本机片段，只读）
    ChannelPolicy {
        channel: "get-match-replay",
        roles: MAIN_ONLY,
        args: &["key"],
        validators: &["parse_match_key"],
    },
    // WP-4E / PR-09：环境卡组榜（Firestone 公开统计；云统计关闭即回 disabled、不出网，D-11）
    ChannelPolicy {
        channel: "get-meta-decks",
        roles: MAIN_ONLY,
        args: &["query"],
        validators: &["parse_meta_decks_query"],
    },
    // IR2-C-06：悬浮层 / 独立面板工具条的「下一套卡组」——与热键同走 `deck_switch::switch_to_next_deck`，
    // 渲染层不再自己在卡组库里定位。主窗没有这个入口
    ChannelPolicy {
        channel: "deck-lib-next",
        roles: OVERLAY_WINDOWS,
        args: &[],
        validators: &[],
    },
    // WASM 批 0 ②（w0-channel）：三条状态流改走每窗 `tauri::ipc::Channel`。每扇窗都要收状态流，
    // 所以三档角色都放行；入参是 tauri 的 Channel（不经本模块的校验器）。r14-frame-keys 追加可选的 `audience`
    // （订阅方声明的受众，`state::FrameAudience::of_subscription` 就地归一：不认识的值按没声明处理，不拒）
    ChannelPolicy {
        channel: "subscribe-state-stream",
        roles: ALL_WINDOWS,
        args: &["onFrame", "audience"],
        validators: &[],
    },
    // WASM 批 2（w2-host-status，M-02）：普通 / 专家模式的宿主原子写（首启第 5 步与设置页模式开关）。
    // 只有主窗有这两处入口；入参按契约 `SetUiModeRequest` 严格反序列化，形状不对回 invalid
    ChannelPolicy {
        channel: "set-ui-mode",
        roles: MAIN_ONLY,
        args: &["payload"],
        validators: &["parse_set_ui_mode"],
    },
    // WASM 批 3（w3-host-counters，M-08 ③）：皮肤画廊「恢复上一个」/ 系统组「恢复上次设置」的宿主原子写。
    // 两个入口都在主窗设置页；入参按契约 `RestorePrevSettingsRequest` 严格反序列化，形状不对回 invalid
    ChannelPolicy {
        channel: "restore-prev-settings",
        roles: MAIN_ONLY,
        args: &["payload"],
        validators: &["parse_restore_prev_settings"],
    },
    // WASM 批 3（w3-host-schema，M-08）：设置页宿主元数据（静态，打开设置页时取一次）。只有主窗有设置页；无入参
    ChannelPolicy {
        channel: "get-settings-ui-schema",
        roles: MAIN_ONLY,
        args: &[],
        validators: &[],
    },
    // WASM 批 5（w5-host-bg，O-05）：战棋随从 / 种族置顶与「记住置顶」的宿主写入（本局置顶在宿主内存）。置顶入口只在
    // 悬浮层与独立战棋窗的随从池里；入参按契约 `BgPinRequest` 严格反序列化，形状不对回 invalid
    ChannelPolicy {
        channel: "bg-pin",
        roles: OVERLAY_WINDOWS,
        args: &["payload"],
        validators: &["parse_bg_pin"],
    },
    // r15 外部审阅 U6：Twitch Device Code 授权。入口只在主窗设置页（主播组「Twitch 账号」一行）；入参按契约
    // `TwitchAuthRequest` 严格反序列化，形状不对回 invalid
    ChannelPolicy {
        channel: "twitch-auth",
        roles: MAIN_ONLY,
        args: &["payload"],
        validators: &["parse_twitch_auth"],
    },
    // 审阅 A08（r16 缓解）：状态流的消费者确认。每扇收状态流的窗都要发，三档角色都放行；身份取调用窗口 label。
    // 入参 `sub` / `received` 是非负整数，在命令体里就地取（形状不对回 invalid）；可选 `resync`（A08 复核）：
    // 缺省 / null 即 false，true 请求整份重发（渲染层丢弃过字典 / 分片帧），不是布尔回 invalid
    ChannelPolicy {
        channel: "state-stream-ack",
        roles: ALL_WINDOWS,
        args: &["sub", "received", "resync"],
        validators: &[],
    },
    // 用户 2026-10-11 裁定（备份占用上限）：查占用与包清单（无入参）、删用户勾选的备份包（入参 `names`：字符串数组，
    // 形状不对回 invalid；包名合法性 / 路径穿越由 hm-data 拒绝后回 write）。只限主窗
    ChannelPolicy {
        channel: "get-backup-usage",
        roles: MAIN_ONLY,
        args: &[],
        validators: &[],
    },
    ChannelPolicy {
        channel: "delete-backups",
        roles: MAIN_ONLY,
        args: &["names"],
        validators: &["parse_backup_names"],
    },
];

// `IPC_COMMANDS`：与 `build.rs` 共用同一份清单文件（AR-13）。
include!("commands.rs");

/// 通道 → 登记项。
#[must_use]
pub fn policy_of(channel: &str) -> Option<&'static ChannelPolicy> {
    IPC_CHANNEL_POLICY.iter().find(|p| p.channel == channel)
}

/// 某角色能不能调这条通道（纯函数，ACL 表驱动测试的入口）。
#[must_use]
pub fn channel_allows(channel: &str, role: Option<IpcRole>) -> bool {
    policy_of(channel).is_some_and(|p| role_allowed(role, p.roles))
}

/// 命令体内的 ACL 自查：不放行时返回 [`reply::forbidden`]。
///
/// 未登记的通道名（代码写错）也返回 forbidden 而不是放行——fail-close。
#[must_use]
pub fn deny(label: &str, channel: &str) -> Option<serde_json::Value> {
    if channel_allows(channel, role_of(label)) {
        return None;
    }
    tracing::warn!("[ipc] 窗口 {label} 无权调用 {channel}");
    Some(reply::forbidden())
}

/// 命令开头的 ACL 早退。
///
/// ```text
/// #[tauri::command]
/// pub fn clear_deck(window: tauri::Window, ctx: State<'_, AppContext>) -> Value {
///     guard!(window, "clear-deck");
///     // …业务
/// }
/// ```
#[macro_export]
macro_rules! guard {
    ($window:expr, $channel:literal) => {
        if let Some(denied) = $crate::ipc::deny($window.label(), $channel) {
            return denied;
        }
    };
}

/// AR-01：把同步命令体搬出 UI 主线程，放进 tokio 的阻塞线程池跑。
///
/// Tauri v2 的非 async 命令在主线程内联执行；命令体要抢 `Ctx` 锁（被追赶解析长期占用）、
/// 写设置 / 凭据、读写存储——主线程一卡，窗口消息与 `card-art:` 协议全停。
/// 现在每条命令都是 `async fn`，阻塞部分经这里进 `spawn_blocking`。
///
/// 返回 `Err(())` 只在阻塞体 panic 时出现（渲染层拿到被拒的 promise），正常失败一律走
/// 回包里的 `{ ok: false, error }` 形状。
///
/// 命令体的返回类型 `T` 就是命令的回包类型（WASM 批 0 ①起泛型：类型化的命令回 `hm_core::ipc` 的契约
/// 类型，如 `IpcReply<AboutInfo>` / `IpcApplied`；尚未类型化的仍回 `serde_json::Value`，调用处不用改）。
///
/// # 顺序语义
///
/// 以前所有同步命令在主线程上**隐式串行**；异步化后两次调用可以并行。读-改-写设置、
/// 设置副作用有先后依赖的那一批命令改为在命令体开头取 [`crate::context::AppContext::settings_serial`]；
/// 悬浮层穿透上报取 [`crate::context::AppContext::overlay_serial`]。其余命令都是单次持锁的
/// 原子操作，并行无害。
pub(crate) async fn blocking<T: Send + 'static>(
    app: tauri::AppHandle,
    body: impl FnOnce(tauri::AppHandle) -> T + Send + 'static,
) -> Result<T, ()> {
    tauri::async_runtime::spawn_blocking(move || body(app))
        .await
        .map_err(|e| tracing::error!("[ipc] 命令体异常退出：{e}"))
}

/// [`blocking`] 的类型化别名（IR2-A-04 起的名字，已类型化的命令用它）：命令体返回具名回包类型 `T`
/// （多为 [`hm_core::ipc::IpcReply`]），`#[tauri::command]` 的返回类型随之是 `Result<T, ()>`——回包形状在
/// 编译期落到契约类型上，不再是手拼的 `Value`。WASM 批 0 ①起 [`blocking`] 本身即泛型，两者等价。
pub(crate) async fn blocking_reply<T: Send + 'static>(
    app: tauri::AppHandle,
    body: impl FnOnce(tauri::AppHandle) -> T + Send + 'static,
) -> Result<T, ()> {
    blocking(app, body).await
}

/// [`deny`] 的类型化版本（IR2-A-04）：不放行时返回 `{ ok: false, error: "forbidden" }` 信封，由调用方包进
/// 各自的回包类型（`IpcReply::Failed` 等）。口径与 [`deny`] 相同（未登记的通道同样 fail-close）。
#[must_use]
pub fn deny_reply(label: &str, channel: &str) -> Option<hm_core::ipc::IpcResult> {
    if channel_allows(channel, role_of(label)) {
        return None;
    }
    tracing::warn!("[ipc] 窗口 {label} 无权调用 {channel}");
    Some(hm_core::ipc::IpcResult::failure("forbidden"))
}

/// 把 75 条命令交给 `tauri::Builder::invoke_handler`。
///
/// 单独成函数是为了让 `generate_handler!` 的巨型展开只出现一次，
/// 也让「注册面」与「登记面」能在测试里对齐（[`IPC_COMMANDS`]）。
pub fn handler() -> impl Fn(tauri::ipc::Invoke) -> bool + Send + Sync + 'static {
    tauri::generate_handler![
        core::get_state,
        core::renderer_ready,
        core::set_lang,
        core::set_setting,
        deck::import_deck,
        deck::clear_deck,
        deck::import_opp_deck,
        deck::clear_opp_deck,
        cards::refresh_cards,
        data::get_match_page,
        data::get_match_detail,
        data::get_match_summary,
        data::get_archive_summary,
        data::get_arena_runs,
        data::set_arena_mode,
        data::set_match_note,
        deck::deck_lib_list,
        deck::analyze_deck,
        deck::deck_lib_save,
        deck::deck_lib_update,
        deck::deck_lib_delete,
        deck::deck_lib_save_current,
        shell::overlay_set_ignore,
        shell::open_logs_dir,
        shell::open_backups_dir,
        shell::recheck_log_config,
        cards::get_card_details,
        cards::toggle_secret,
        shell::get_http_overlay_url,
        shell::rotate_http_overlay_token,
        data::export_matches_csv,
        data::backup_data,
        data::export_diagnostics,
        data::restore_data,
        data::clear_matches,
        data::save_share_image,
        deck::encode_deck,
        deck::decode_deck,
        data::import_opp_from_match,
        data::export_match_replay,
        cards::search_cards,
        cards::hero_dbf_for_class,
        cards::get_deck_stats,
        cards::get_deck_stats_batch,
        shell::skin_evaluate_draft,
        shell::skin_pick_image,
        shell::skin_remove_image,
        shell::skin_export,
        shell::skin_import,
        shell::skin_preset_list,
        shell::skin_preset_save,
        shell::skin_preset_rename,
        shell::skin_preset_delete,
        shell::skin_preset_select,
        bridge::focus_main,
        bridge::overlay_hint_shown,
        bridge::overlay_notify,
        renderer_log::renderer_log,
        shell::pick_hs_install_dir,
        shell::get_about_info,
        shell::open_app_dir,
        archetypes::get_archetype_matrix,
        archetypes::refresh_archetypes,
        replay::get_match_replay,
        replay::get_meta_decks,
        deck::deck_lib_next,
        stream::subscribe_state_stream,
        core::set_ui_mode,
        core::restore_prev_settings,
        settings_ui::get_settings_ui_schema,
        core::bg_pin,
        twitch_auth::twitch_auth,
        stream::state_stream_ack,
        data::get_backup_usage,
        data::delete_backups,
    ]
}

#[cfg(test)]
mod tests {
    use super::{
        channel_allows, deny, policy_of, role_allowed, role_of, IpcRole, ALL_WINDOWS,
        IPC_CHANNEL_POLICY, IPC_COMMANDS, MAIN_ONLY, OVERLAY_WINDOWS,
    };
    use std::collections::BTreeSet;

    #[test]
    fn labels_map_to_roles() {
        assert_eq!(role_of("main"), Some(IpcRole::Main));
        assert_eq!(role_of("overlay"), Some(IpcRole::Overlay));
        assert_eq!(role_of("panel-deck"), Some(IpcRole::Extra));
        assert_eq!(role_of("panel-arena"), Some(IpcRole::Extra));
        // 未登记 label（被注入的 webview / 已销毁窗口）拿不到角色
        assert_eq!(role_of("panel"), None);
        assert_eq!(role_of(""), None);
        assert_eq!(role_of("Main"), None);
    }

    #[test]
    fn acl_is_fail_close() {
        assert!(!role_allowed(None, ALL_WINDOWS));
        assert!(role_allowed(role_of("main"), MAIN_ONLY));
        assert!(!role_allowed(role_of("overlay"), MAIN_ONLY));
        assert!(role_allowed(role_of("panel-bg"), OVERLAY_WINDOWS));
        assert!(!role_allowed(role_of("main"), OVERLAY_WINDOWS));
        // 未登记通道也 fail-close
        assert!(!channel_allows("no-such-channel", Some(IpcRole::Main)));
        assert!(deny("main", "no-such-channel").is_some());
        assert!(deny("evil-window", "get-state").is_some());
        assert!(deny("main", "get-state").is_none());
    }

    /// 75 通道 × 3 角色的**全量**表驱动用例：每一格的期望值直接写死，
    /// 与 `archive/electron-ts:src/main/ipcSchema.ts` 的 `IPC_CHANNEL_POLICY` 逐条对照。
    #[test]
    fn acl_matrix_matches_ipc_schema_ts() {
        /// (通道, main, overlay, extra)
        const MATRIX: &[(&str, bool, bool, bool)] = &[
            ("get-state", true, true, true),
            ("renderer-ready", true, true, true),
            ("set-lang", true, false, false),
            ("set-setting", true, true, true),
            ("import-deck", true, true, true),
            ("clear-deck", true, false, false),
            ("import-opp-deck", true, false, false),
            ("clear-opp-deck", true, false, false),
            ("refresh-cards", true, false, false),
            ("get-match-page", true, false, false),
            ("get-match-detail", true, false, false),
            ("get-match-summary", true, false, false),
            ("get-archive-summary", true, false, false),
            ("get-arena-runs", true, false, false),
            ("set-arena-mode", true, false, false),
            ("set-match-note", true, false, false),
            ("deck-lib-list", true, true, true),
            ("analyze-deck", true, false, false),
            ("deck-lib-save", true, false, false),
            ("deck-lib-update", true, false, false),
            ("deck-lib-delete", true, false, false),
            ("deck-lib-save-current", true, false, false),
            ("overlay-set-ignore", false, true, false),
            ("open-logs-dir", true, false, false),
            ("open-backups-dir", true, false, false),
            ("recheck-log-config", true, false, false),
            ("get-card-details", true, true, true),
            ("toggle-secret", false, true, true),
            ("get-http-overlay-url", true, false, false),
            ("rotate-http-overlay-token", true, false, false),
            ("export-matches-csv", true, false, false),
            ("backup-data", true, false, false),
            ("export-diagnostics", true, false, false),
            ("restore-data", true, false, false),
            ("clear-matches", true, false, false),
            ("save-share-image", true, false, false),
            ("encode-deck", true, false, false),
            ("decode-deck", true, false, false),
            ("import-opp-from-match", true, false, false),
            ("export-match-replay", true, false, false),
            ("search-cards", true, false, false),
            ("hero-dbf-for-class", true, false, false),
            ("get-deck-stats", true, false, false),
            ("get-deck-stats-batch", true, false, false),
            ("skin-evaluate-draft", true, false, false),
            ("skin-pick-image", true, false, false),
            ("skin-remove-image", true, false, false),
            ("skin-export", true, false, false),
            ("skin-import", true, false, false),
            ("skin-preset-list", true, false, false),
            ("skin-preset-save", true, false, false),
            ("skin-preset-rename", true, false, false),
            ("skin-preset-delete", true, false, false),
            ("skin-preset-select", true, false, false),
            ("focus-main", false, true, true),
            ("overlay-hint-shown", false, true, true),
            ("overlay-notify", false, true, true),
            ("renderer-log", true, true, true),
            ("pick-hs-install-dir", true, false, false),
            ("get-about-info", true, false, false),
            ("open-app-dir", true, false, false),
            ("get-archetype-matrix", true, false, false),
            ("refresh-archetypes", true, false, false),
            ("get-match-replay", true, false, false),
            ("get-meta-decks", true, false, false),
            ("deck-lib-next", false, true, true),
            ("subscribe-state-stream", true, true, true),
            ("set-ui-mode", true, false, false),
            ("restore-prev-settings", true, false, false),
            ("get-settings-ui-schema", true, false, false),
            ("bg-pin", false, true, true),
            ("twitch-auth", true, false, false),
            ("state-stream-ack", true, true, true),
            ("get-backup-usage", true, false, false),
            ("delete-backups", true, false, false),
        ];
        assert_eq!(MATRIX.len(), 75);
        for (channel, main, overlay, extra) in MATRIX {
            assert_eq!(
                channel_allows(channel, role_of("main")),
                *main,
                "{channel} × main"
            );
            assert_eq!(
                channel_allows(channel, role_of("overlay")),
                *overlay,
                "{channel} × overlay"
            );
            assert_eq!(
                channel_allows(channel, role_of("panel-deck")),
                *extra,
                "{channel} × extra"
            );
            // 第四种「角色」：未登记窗口，一律拒
            assert!(!channel_allows(channel, None), "{channel} × 未登记");
        }
        let listed: BTreeSet<_> = MATRIX.iter().map(|(c, ..)| *c).collect();
        let policy: BTreeSet<_> = IPC_CHANNEL_POLICY.iter().map(|p| p.channel).collect();
        assert_eq!(listed, policy, "矩阵与登记面必须逐条一致");
    }

    #[test]
    fn policy_has_the_expected_number_of_unique_channels() {
        assert_eq!(IPC_CHANNEL_POLICY.len(), 75);
        let unique: BTreeSet<_> = IPC_CHANNEL_POLICY.iter().map(|p| p.channel).collect();
        assert_eq!(unique.len(), 75, "通道名重复");
    }

    /// 通道名 → 命令名的映射必须是单射（模块头注释的前提）。
    #[test]
    fn channel_to_command_is_injective() {
        let commands: BTreeSet<_> = IPC_CHANNEL_POLICY
            .iter()
            .map(ChannelPolicyExt::cmd)
            .collect();
        assert_eq!(commands.len(), 75, "`-`→`_` 之后出现重名命令");
        for p in IPC_CHANNEL_POLICY {
            assert!(
                p.channel
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b == b'-'),
                "通道名 {} 超出 [a-z-]，映射前提不再成立",
                p.channel
            );
        }
    }

    trait ChannelPolicyExt {
        fn cmd(&self) -> String;
    }
    impl ChannelPolicyExt for super::ChannelPolicy {
        fn cmd(&self) -> String {
            self.command()
        }
    }

    #[test]
    fn command_list_matches_policy() {
        let from_policy: Vec<String> = IPC_CHANNEL_POLICY.iter().map(|p| p.command()).collect();
        let listed: Vec<String> = IPC_COMMANDS.iter().map(|c| (*c).to_string()).collect();
        assert_eq!(
            from_policy, listed,
            "IPC_COMMANDS 与登记面顺序 / 内容必须一致"
        );
    }

    /// 参数名只能是 camelCase（Tauri 命令参数的默认 `rename_all`，前端 shim 照此传）。
    #[test]
    fn arg_names_are_camel_case() {
        for p in IPC_CHANNEL_POLICY {
            for a in p.args {
                assert!(
                    a.chars().next().is_some_and(char::is_lowercase)
                        && a.chars().all(char::is_alphanumeric),
                    "{}: 参数名 {a} 不是 camelCase",
                    p.channel
                );
            }
            // 有校验器就必须有参数（无参通道不该登记校验器）。
            // **不**要求「校验器数 ≤ 参数数」：`overlay-set-ignore` 只有一个 `payload`
            // 对象，里面的 `ignore` / `rects` 两个字段各过一个校验器。
            assert!(
                p.validators.is_empty() || !p.args.is_empty(),
                "{}: 登记了校验器却没有入参",
                p.channel
            );
        }
    }

    /// A10 白名单：K2 crate 级 lint：扫整个 hm-app `src/` 与 hm-domain `src/`，字面量 i18n 键都在 locales 里（缺键静默回落中文）。
    ///
    /// WP-2C P0-2：状态页 / 引导 / 设置规则下沉到 hm-domain 后文案随之搬走，只扫 hm-app 会让这批键静默脱离检查，
    /// 所以扫描根一并加上 `crates/hm-domain/src`（W0 时它只有空模块，扫出 0 个键也不报错；下限按两个根合计算）。
    ///
    /// `i18n.t(key, fallback)` 的 key 必须真的在 `locales/` 里（IR-G-06：这份文档注释此前
    /// 错贴了入参名对拍用例的说明，两条用例各自的注释已拆开；那条用例 r7-wasm0a 起移到 TS 侧）。
    ///
    /// 取不到时 `t()` 回落到硬编码的中文 fallback，**不报错**——于是英文界面上冒出中文，
    /// 而且只有把界面切到英文才看得见。`mask.opponent` 一度被写成 `streamer.opponent`
    /// （仓库里没有这个键），战绩列表的对手名在英文下就是「对手」。
    #[test]
    fn i18n_keys_exist_in_locales() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let dict: serde_json::Map<String, serde_json::Value> = serde_json::from_str(
            &std::fs::read_to_string(root.join("locales/zh-CN.json")).expect("读 zh-CN.json"),
        )
        .expect("解析 zh-CN.json");
        let mut keys: Vec<(String, String)> = Vec::new();
        let mut stack = vec![
            root.join("crates/hm-app/src"),
            root.join("crates/hm-domain/src"),
        ];
        while let Some(dir) = stack.pop() {
            for entry in std::fs::read_dir(&dir).expect("读目录").flatten() {
                let path = entry.path();
                if path.is_dir() {
                    stack.push(path);
                    continue;
                }
                if path.extension().is_none_or(|e| e != "rs") {
                    continue;
                }
                let text = std::fs::read_to_string(&path).expect("读源码");
                // 形如 `i18n.t("dialog.restore.title", "恢复备份")`，允许中间换行缩进
                let mut rest = text.as_str();
                while let Some(at) = rest.find(".t(") {
                    rest = &rest[at + 3..];
                    let head = rest.trim_start();
                    let Some(body) = head.strip_prefix('"') else {
                        continue;
                    };
                    let Some(end) = body.find('"') else { continue };
                    let key = &body[..end];
                    if key.contains('.') && !key.contains(' ') {
                        keys.push((key.to_string(), path.display().to_string()));
                    }
                }
            }
        }
        assert!(
            keys.len() >= 5,
            "只扫到 {} 个 i18n 键，扫描面不作数",
            keys.len()
        );
        let missing: Vec<String> = keys
            .iter()
            .filter(|(k, _)| !dict.contains_key(k.as_str()))
            .map(|(k, f)| format!("{k}（{f}）"))
            .collect();
        assert!(
            missing.is_empty(),
            "locales 里没有这些键：{}",
            missing.join("、")
        );
    }

    /// A10 白名单：K2 crate 级 lint：扫整个 `src/ipc/`，`#[tauri::command]` 一律 async（同步命令在主线程内联、抢 Ctx 锁卡界面，AR-01）。
    ///
    /// AR-01：**没有一条**命令跑在 UI 主线程上。
    ///
    /// Tauri v2 的非 async `#[tauri::command]` 在主线程内联执行；而命令体要抢被追赶解析、
    /// 设置写盘、凭据写入长期占用的 `Ctx` 锁——界面随之卡住。这里读命令源文件，
    /// 每个 `#[tauri::command]` 之后的函数都必须是 `async fn`（阻塞体经 [`blocking`] 进阻塞线程池）。
    #[test]
    fn every_command_is_async() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/ipc");
        let mut sync = Vec::new();
        let mut seen = 0usize;
        for entry in std::fs::read_dir(&dir).expect("读 src/ipc") {
            let path = entry.expect("目录项").path();
            if path.extension().and_then(|e| e.to_str()) != Some("rs") {
                continue;
            }
            let text = std::fs::read_to_string(&path).expect("读源文件");
            let mut lines = text.lines().map(str::trim);
            while let Some(line) = lines.next() {
                if !line.starts_with("#[tauri::command") {
                    continue;
                }
                let Some(sig) = lines.find(|l| l.starts_with("pub ")) else {
                    continue;
                };
                seen += 1;
                if !sig.starts_with("pub async fn ") {
                    sync.push(format!(
                        "{}: {sig}",
                        path.file_name().and_then(|n| n.to_str()).unwrap_or("?")
                    ));
                }
            }
        }
        assert_eq!(seen, IPC_COMMANDS.len(), "扫到的命令数与登记面不一致");
        assert!(
            sync.is_empty(),
            "仍有 {} 条同步命令：\n{}",
            sync.len(),
            sync.join("\n")
        );
    }

    /// `card_id` → `cardId`（Tauri 命令参数的默认 `rename_all`）。
    fn snake_to_camel(s: &str) -> String {
        let mut out = String::with_capacity(s.len());
        let mut upper_next = false;
        for ch in s.chars() {
            if ch == '_' {
                upper_next = true;
            } else if upper_next {
                out.extend(ch.to_uppercase());
                upper_next = false;
            } else {
                out.push(ch);
            }
        }
        out
    }

    /// 按 `,` 顶层切分（`<...>` / `(...)` / `[...]` 内的逗号不算，如
    /// `State<'_, AppContext>`）。
    fn split_top_level_commas(s: &str) -> Vec<&str> {
        let mut depth = 0i32;
        let mut start = 0usize;
        let mut out = Vec::new();
        for (i, ch) in s.char_indices() {
            match ch {
                '<' | '(' | '[' => depth += 1,
                '>' | ')' | ']' => depth -= 1,
                ',' if depth == 0 => {
                    out.push(&s[start..i]);
                    start = i + 1;
                }
                _ => {}
            }
        }
        if start < s.len() {
            out.push(&s[start..]);
        }
        out
    }

    /// 解析源码文本里每个 `#[tauri::command]` 函数的真实形参：剔除框架注入的
    /// `AppHandle` / `Window` / `State<..>`，其余按 snake_case→camelCase 换算。
    /// 返回 `(函数名, 形参名)[]`，顺序即源码里出现的顺序。
    ///
    /// `#[tauri::command` 这串字符本身也会出现在文档注释与本函数自己的字符串字面量里
    /// （本文件的模块级文档、`every_command_is_async` 的字符串常量……），逐字符找子串会
    /// 把这些误当成真实属性。所以命中之后先校验：这一行在该位置之前只有空白——真实属性
    /// 一定顶格或缩进后独占一行，文档注释行会带 `///` / `//!` 前缀，字符串字面量所在的行
    /// 也一定有代码前缀，两者都过不了这一校验。
    fn scan_tauri_command_args(text: &str) -> Vec<(String, Vec<String>)> {
        let mut out = Vec::new();
        let mut pos = 0usize;
        while let Some(rel) = text[pos..].find("#[tauri::command") {
            let at = pos + rel;
            let line_start = text[..at].rfind('\n').map_or(0, |p| p + 1);
            if !text[line_start..at].trim().is_empty() {
                pos = at + 1; // 同一行还可能藏着别的假匹配，逐字符往后找
                continue;
            }
            let Some(fn_rel) = text[at..].find("pub async fn ") else {
                break;
            };
            let fn_at = at + fn_rel;
            let name_start = fn_at + "pub async fn ".len();
            let name_len = text[name_start..]
                .find(|c: char| c == '(' || c.is_whitespace())
                .expect("解不出函数名");
            let name = text[name_start..name_start + name_len].to_string();
            let open = text[name_start..].find('(').expect("函数名后面没有 (") + name_start;
            let mut depth = 0i32;
            let mut end = open;
            for (i, ch) in text[open..].char_indices() {
                match ch {
                    '(' => depth += 1,
                    ')' => {
                        depth -= 1;
                        if depth == 0 {
                            end = open + i;
                            break;
                        }
                    }
                    _ => {}
                }
            }
            let params_text = &text[open + 1..end];
            let args = split_top_level_commas(params_text)
                .into_iter()
                .filter_map(|part| {
                    let part = part.trim();
                    if part.is_empty() {
                        return None;
                    }
                    let (pname, ty) = part
                        .split_once(':')
                        .unwrap_or_else(|| panic!("{name}：形参 `{part}` 没有类型标注"));
                    let ty = ty.trim();
                    if ty.starts_with("AppHandle")
                        || ty.starts_with("Window")
                        || ty.starts_with("State")
                    {
                        None
                    } else {
                        Some(snake_to_camel(pname.trim()))
                    }
                })
                .collect();
            out.push((name, args));
            pos = end + 1;
        }
        out
    }

    /// A10 白名单：K2 crate 级 lint：扫整个 `src/ipc/`，命令真实形参名与 `IPC_CHANNEL_POLICY.args` 一致（形参改名后命令静默缺参，IR-G-02）。
    ///
    /// IR-G-02：扫描 `#[tauri::command]` 函数的真实形参名，剔除框架注入的 `AppHandle` /
    /// `Window` / `State<..>`，按 snake_case→camelCase 换算后与 `IPC_CHANNEL_POLICY.args`
    /// 逐条比对。TS 期的入参名对拍（对拍向量 `ipcArgNames`，已随 r15 删 TS 删除）只比两份手抄的
    /// 登记面（`ChannelPolicy::args` 与 api.ts 的 `IPC_ARG_NAMES`），两边都不读真实签名——形参改名（如 8397fb5 那类
    /// `card_id`→`id`）后 Tauri 按名字取值收不到，命令**静默**按缺参运行，前一道对拍照样
    /// 全绿（见 `ir_g_02_hand_copied_tables_miss_signature_rename` 曾经的红测）。这里直接
    /// 读源码堵住这个盲区。
    #[test]
    fn command_args_match_real_signatures() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/ipc");
        let policy: std::collections::BTreeMap<String, Vec<&str>> = IPC_CHANNEL_POLICY
            .iter()
            .map(|p| (p.command(), p.args.to_vec()))
            .collect();
        let mut seen = 0usize;
        for entry in std::fs::read_dir(&dir).expect("读 src/ipc") {
            let path = entry.expect("目录项").path();
            if path.extension().and_then(|e| e.to_str()) != Some("rs") {
                continue;
            }
            let text = std::fs::read_to_string(&path).expect("读源文件");
            for (name, args) in scan_tauri_command_args(&text) {
                seen += 1;
                let want = policy.get(&name).unwrap_or_else(|| {
                    panic!(
                        "{name}：IPC_CHANNEL_POLICY 里没有这条命令（{}）",
                        path.display()
                    )
                });
                assert_eq!(
                    want.as_slice(),
                    args.iter().map(String::as_str).collect::<Vec<_>>(),
                    "{name}：真实形参（剔除 AppHandle / Window / State 后）与 IPC_CHANNEL_POLICY.args 不一致（{}）",
                    path.display()
                );
            }
        }
        assert_eq!(seen, IPC_COMMANDS.len(), "扫到的命令数与登记面不一致");
    }

    // 历史：入参名与前端 shim 登记面（api.ts 的 `IPC_ARG_NAMES`）的逐条对拍原是这里的
    // `arg_names_match_frontend_shim`（读 TS 源码）。r7-wasm0a（WASM 重写批 0）起 Rust 不再读 TS：
    // `tests/ts_contract.rs` 把 `IPC_CHANNEL_POLICY` 的 (通道, 入参名) 写进对拍向量 `ipcArgNames`，
    // `src/test/tauriBridge.test.ts` 读生成物与 `IPC_ARG_NAMES` 比对（键集相同、逐条入参名相同）。
    // r15 删 TS 后这三样都已删除，渲染层侧入参形状改由 hm-ui 各调用点的原生单测断言（见模块文档）。
    // 真实 `#[tauri::command]` 形参名的对拍仍是上面的 `command_args_match_real_signatures`。

    /// 三份 capability 与登记面逐条对齐：漏一条（命令调不通）、多一条（越权）都红。
    #[test]
    fn capabilities_match_policy() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("capabilities");
        for (file, role) in [
            ("main.json", IpcRole::Main),
            ("overlay.json", IpcRole::Overlay),
            ("panel.json", IpcRole::Extra),
        ] {
            let text = std::fs::read_to_string(dir.join(file))
                .unwrap_or_else(|e| panic!("读 capabilities/{file} 失败：{e}"));
            let json: serde_json::Value =
                serde_json::from_str(&text).unwrap_or_else(|e| panic!("{file} 不是合法 JSON：{e}"));
            let perms: BTreeSet<String> = json["permissions"]
                .as_array()
                .unwrap_or_else(|| panic!("{file} 缺 permissions"))
                .iter()
                .filter_map(|v| v.as_str())
                .filter(|s| s.starts_with("allow-"))
                .map(str::to_string)
                .collect();
            let want: BTreeSet<String> = IPC_CHANNEL_POLICY
                .iter()
                .filter(|p| role_allowed(Some(role), p.roles))
                // tauri-build 的自动权限名：命令名里的 `_` 换成 `-`，即通道名本身
                .map(|p| format!("allow-{}", p.channel))
                .collect();
            assert_eq!(perms, want, "{file} 的命令权限与登记面不一致");
            // EN-08：非命令权限只准出现白名单里的几项（前端 `tauri/api.ts` 只用 core.invoke /
            // convertFileSrc / event.listen；前两者不经 ACL），`core:default` 与任何插件权限都算越权。
            let extra: BTreeSet<String> = json["permissions"]
                .as_array()
                .unwrap_or_else(|| panic!("{file} 缺 permissions"))
                .iter()
                .map(|v| {
                    v.as_str().unwrap_or_else(|| {
                        panic!("{file} 的权限项必须是字符串（不接受带 scope 的对象）")
                    })
                })
                .filter(|s| !s.starts_with("allow-"))
                .map(str::to_string)
                .collect();
            let allowed: BTreeSet<String> = NON_COMMAND_PERMISSIONS
                .iter()
                .map(|s| (*s).to_string())
                .collect();
            assert_eq!(extra, allowed, "{file} 的非命令权限超出白名单");
        }
    }

    /// 三个窗口共用的非命令权限白名单（EN-08）。加一项之前先确认前端真的调用了对应 JS API。
    const NON_COMMAND_PERMISSIONS: &[&str] =
        &["core:event:allow-listen", "core:event:allow-unlisten"];

    #[test]
    fn policy_lookup_reports_args_and_validators() {
        let p = policy_of("get-card-details").expect("已登记");
        assert_eq!(p.args, &["cardId", "premium", "context"]);
        assert_eq!(
            p.validators,
            &["parse_card_id", "parse_premium", "parse_card_query_context"]
        );
        assert_eq!(p.command(), "get_card_details");
        assert!(policy_of("nope").is_none());
    }
}
