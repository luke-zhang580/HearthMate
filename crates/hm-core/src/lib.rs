//! # hm-core
//!
//! HearthMate 的**纯逻辑层**：不做任何 IO，不依赖 Tauri / 文件系统 / 网络。
//! 输入是日志文本行与卡库查询（经 [`CardsDb`] trait 抽象），输出是
//! [`types`] 里的视图模型——渲染契约的唯一来源，TS 由它生成（`src/shared/contract/`，D-1）。
//! 契约类型本身定义在纯类型 crate `hm-contract`（可编到 wasm32，2026-09-24 抽出），
//! [`types`] / [`ipc`] 全量重导出，旧路径不变。
//!
//! 模块划分见 `docs/rust/00-架构与阶段.md` §3：
//!
//! | 模块 | TS 对应 | 阶段 |
//! | --- | --- | --- |
//! | [`types`]  | 原 `src/shared/types.ts`（D-1 起反向生成到 `src/shared/contract/`；定义在 `hm-contract`） | P0-A |
//! | [`events`] | `archive/electron-ts:src/main/hs/powerLog.ts` 的 `PowerEvent` | P0-A |
//! | [`cards_db`] | `archive/electron-ts:src/main/cards.ts` 的查询面（trait，由 `hm-data` 实现） | P0-A，后随 tracker / 战棋扩面 |
//! | [`collate`] | `archive/electron-ts:src/main/collate.ts`（ICU zh 定序，卡名序即契约） | 战棋起步 |
//! | [`log`]    | `hs/{powerLog,logTime,decksLog,arenaLog,loadingScreen,logWatcher}` | 解析 |
//! | [`tracker`] | `gameSession` / `tracker*` | 追踪 |
//! | [`rules`]  | `hs/{ruleData,secrets,poolRules,…}` + `data/rules/*.json` | 规则 |
//! | [`bg`]     | `trackerBg`（去模拟）/ `bgLeaderboard` / `bgHpCurve` | 战棋 |
//! | [`deckstring`] / [`markers`] / [`counters`] / [`card_id`] | 同名 TS 模块 | 规则 |
//! | [`deck_rules`] | `src/shared/deckBuilder.ts` / `curve.ts`（定义在 `hm-contract`，这里重导出） | WASM 批 2 |
//! | [`overlay_vm`] | `src/shared/overlay/panel.ts` 的阶段 / 自动展开 + `overlay.ts` 的面板显隐 | WASM 批 4 |
//! | [`overlay_stage`] | `overlayConstructed/{mulligan,oppHandMarkers}.ts` 的格子 / 胶囊内容 + `overlayHud.ts` 的主播遮罩窗口 | WASM 批 4 |
//! | [`opp_panel`] | `overlayConstructed/opp.ts` / `secretRows.ts`、`overlayBoard.ts`、`overlayHud.ts` 的奥秘 / 墓地 / 持续物 / 入场序口径、`shared/lookup.ts` | WASM 批 4 |
//! | [`deck_panel`] | `src/shared/overlay/prob.ts` + `overlayConstructed/{deck,deckKnown}.ts` + `overlayMath.ts` 的 `metaOf` + `overlayHud.ts` 底栏 | WASM 批 4 |
//! | [`skin`] | `src/shared/skin.ts`（皮肤引擎；定义在 `hm-contract`，这里重导出） | WASM 批 3 |
//!
//! 契约：所有跨 IPC 的结构体遵守规格 §2.1（camelCase、`Option` + `skip_serializing_if`、
//! 字面量枚举 rename、`IndexMap` 保序）。

#![deny(unsafe_code)]
#![deny(missing_debug_implementations)]

/// 卡牌机制标记与「可能牌池」裁剪（`src/shared/cardMarkers.ts` + `archive/electron-ts:src/main/cardMarkers.ts`）。
pub mod markers;

/// cardId 归一化（`src/shared/cardId.ts`）。
pub mod card_id;

/// 酒馆战棋追踪（**不含**战斗模拟，用户已定案不移植）。
pub mod bg;

/// 卡库查询接口：`hm-core` 对卡库的唯一需求面。
pub mod cards_db;

/// 定序器（`archive/electron-ts:src/main/collate.ts`）：卡名按 ICU `zh-Hans-CN` 拼音，键按码点。
pub mod collate;

/// 共享计数器定义与三态可见性（`src/shared/counters.ts`）。
pub mod counters;

/// 卡组码编解码（`archive/electron-ts:src/main/deckstring.ts`）。
pub mod deckstring;

/// `PowerEvent` 等解析器出口事件（`archive/electron-ts:src/main/hs/powerLog.ts`）。
pub mod events;

/// 日志解析（`hs/powerLog` / `logTime` / `decksLog` / `arenaLog` / `loadingScreen` / tail 算法）。
pub mod log;

/// 规则表与 DSL（`hs/ruleData` / `secrets` / `poolRules` / `oracles` …）。
pub mod rules;

/// 对局状态机与 VM 组装（`gameSession` / `trackerCs` / `tracker*`）。
pub mod tracker;

/// 渲染契约（D-1）：定义在 [`hm_contract::types`]（纯类型 crate，WASM 重写批 0 抽出），
/// 这里全量重导出，`hm_core::types::X` 旧路径照旧可用。
pub mod types {
    pub use hm_contract::types::*;
}

/// IPC 返回形状（D-1 / S7）：类型在 [`hm_contract::ipc`]，这里全量重导出并补宿主侧的派生构造。
pub mod ipc;

/// 组卡器规则（M-05，WASM 批 2）：定义在 [`hm_contract::deck_rules`]（纯规则、无 IO，`hm-ui` 直接调），
/// 这里全量重导出给宿主侧调用点——`hm-app` 的 `encode-deck` / `search-cards` / `hero-dbf-for-class`
/// 入参校验、`hm-data` 卡组分析的曲线分桶——与渲染层同一份，不再各写一遍。卡名比较器由调用方注入，
/// 宿主侧传 [`collate::compare_card_name`]。
pub mod deck_rules {
    pub use hm_contract::deck_rules::*;
}

pub use hm_contract::match_sort;

/// 设置页「计数器」组的纯规则（M-08 ①，WASM 批 3）：定义在 [`hm_contract::counters_ui`]（`hm-ui` 直接调），
/// 这里重导出给宿主——`hm-app` 的 `set-ui-mode` 计数器补丁（`onboarding::ui_mode_plan`）与设置页表格同一份口径。
pub mod counters_ui {
    pub use hm_contract::counters_ui::*;
}

/// 全局热键的捕获与加速键口径（M-08 ②，WASM 批 3）：定义在 [`hm_contract::hotkey`]（`hm-ui` 的捕获框直接调），
/// 这里重导出给宿主——`hm-app` 的设置净化（热键键落盘值归一）与注册前归一（`hotkeys::parse_accelerator`）同一份。
pub mod hotkey {
    pub use hm_contract::hotkey::*;
}

/// 「恢复上一个 / 恢复上次设置」快照槽位（M-08 ③，WASM 批 3）：定义在 [`hm_contract::prev_settings`]，这里重导出给宿主——
/// `hm-app` 的 `restore-prev-settings` 命令与 `set-ui-mode` 的 `mode` 快照同一份槽位读写。
pub mod prev_settings {
    pub use hm_contract::prev_settings::*;
}

/// 战绩、对阵矩阵与云统计共用的纯统计计算。
pub mod match_stats;

/// 战绩页 / 卡组库卡片的展示投影类型（WASM 批 2 补缺，r10）：定义在 [`hm_contract::match_views`]，
/// 这里全量重导出；算法在 `hm-data`（`matches::panels` / `matches::view` / `archetypes::matrix`）。
pub mod match_views {
    pub use hm_contract::match_views::*;
}

/// 设置页宿主元数据（M-08，WASM 批 3）：定义在 [`hm_contract::settings_ui`]（契约类型 + 依赖求值等纯函数，
/// `hm-ui` 直接调），这里全量重导出给 `hm-app::settings::ui_schema` 填表与 `get-settings-ui-schema` 下发。
pub mod settings_ui {
    pub use hm_contract::settings_ui::*;
}

/// 皮肤引擎（M-08，WASM 批 3）：定义在 [`hm_contract::skin`]（纯函数、无 IO，`hm-ui` 设置页编辑器直接调），
/// 这里全量重导出给宿主：`hm-app` 每次皮肤设置变化算一份 `SkinFrameVM`（低频分片 `skin`），
/// `set-setting` 写 `skinAdvancedJson` / `skin-import` 读文件时用 `advanced_json_accepted` 同一份校验。
pub mod skin {
    pub use hm_contract::skin::*;
}

/// 竞技场选秀悬浮层的契约（WASM 批 5 O-06，`AppState.arenaDraft`）：定义在 [`hm_contract::arena_draft`]，这里全量
/// 重导出；算法在 `hm-data`（`arena::draft_view`），`hm-app` 帧装配挂到悬浮层类窗口的帧上。
pub mod arena_draft {
    pub use hm_contract::arena_draft::*;
}

/// 跨 crate 共用的小纯函数（SHA-256、公历换算）。
pub mod util;

/// 对局类型字面量与判定谓词（`isBattlegroundsType` 等）。
pub mod game_type;

/// 日志 TURN 与游戏回合的共用纯换算。
pub mod game_turn;

/// 天梯段位徽章 → 可读段位（`rankMedalParts`；WP-2C W3 从 `hm-data` 的 `matches::record` 下沉，`hm-domain` 状态页与
/// `hm-data` 战绩摘要共用）。
pub mod rank;

/// 本机 Power.log 片段 → 逐回合快照 + 文字战报（WP-4E / F1-10）。
pub mod replay;

/// 悬浮层阶段机（WASM 批 4 O-00）：场景 / 卡组面板阶段标记 / 面板显隐 / 自动展开 → `AppState.overlay`
/// （契约形状在 `hm_contract::overlay`，这里重导出）。
pub mod overlay_vm;

/// 悬浮层贴屏部件的内容（WASM 批 4 O-04 / O-07d / O-07g）：留牌舞台逐格评分、对手手牌标记胶囊、主播遮罩窗口
/// （契约形状在 `hm_contract::overlay_stage`，这里重导出）。
pub mod overlay_stage;

/// 构筑对手面板 / 奥秘 / 墓地 / 持续物 / 场面标记的宿主口径（WASM 批 4 O-02）：对局态 VM 的语义字段（tracker 组装时调）、
/// 原型云端胜率与 `AppState.oppPanel`（宿主帧装配调）；契约形状在 `hm_contract::opp_panel`，这里重导出。
pub mod opp_panel;

/// 悬浮层构筑·卡组面板（WASM 批 4 O-01）：抽牌概率 / 「显示已抽」过滤 / 两向联动键 / meta 胜率多键回查与来源注记 /
/// 牌库已知牌与手牌标签 → `CardVM` / `DeckVM` 等末尾字段，告警行与底栏胶囊 → `AppState.deckPanel`
///（契约形状在 `hm_contract::deck_panel`，这里重导出）。
pub mod deck_panel;

/// 测试替身（`MapCardsDb` / `NullCardsDb`，C3-14）；只在测试或 `test-support` feature 下编译。
#[cfg(any(test, feature = "test-support"))]
pub mod test_support;

pub use cards_db::CardsDb;

/// JS 数字串口径（`toFixed`，r13）：定义在 [`hm_contract::jsfmt`]（纯函数，`hm-ui` 直接调），这里重导出给宿主——
/// 状态页 MB 数 / 场均、卡组面板抽牌概率、对手面板云端胜率、留牌舞台、战棋面板、竞技场选秀同一份取舍口径。
pub mod jsfmt {
    pub use hm_contract::jsfmt::*;
}
