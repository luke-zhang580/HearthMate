//! # hm-core
//!
//! HearthMate 的**纯逻辑层**：不做任何 IO，不依赖 Tauri / 文件系统 / 网络。
//! 输入是日志文本行与卡库查询（经 [`CardsDb`] trait 抽象），输出是
//! [`types`] 里的视图模型——渲染契约的唯一来源。
//! 契约类型本身定义在纯类型 crate `hm-contract`（可编到 wasm32，2026-09-24 抽出），
//! [`types`] 全量重导出；其余契约模块（`ipc`、组卡器规则、皮肤引擎等）调用方直接从 `hm_contract` 引。
//! 例外：[`game_type`] 也整模块重导出（宿主照旧写 `hm_core::game_type`），是过渡做法，等 [`types`] 的全量重导出
//! 撤掉时一并删，宿主届时改从 `hm_contract` 引。
//!
//! 模块划分见 `docs/rust/00-架构与阶段.md` §3：
//!
//! | 模块 | TS 对应 | 阶段 |
//! | --- | --- | --- |
//! | [`types`]  | 原 `src/shared/types.ts`（定义在 `hm-contract`） | P0-A |
//! | [`events`] | `archive/electron-ts:src/main/hs/powerLog.ts` 的 `PowerEvent` | P0-A |
//! | [`cards_db`] | `archive/electron-ts:src/main/cards.ts` 的查询面（trait，由 `hm-data` 实现） | P0-A，后随 tracker / 战棋扩面 |
//! | [`collate`] | `archive/electron-ts:src/main/collate.ts`（ICU zh 定序，卡名序即契约） | 战棋起步 |
//! | [`log`]    | `hs/{powerLog,logTime,decksLog,arenaLog,loadingScreen,logWatcher}` | 解析 |
//! | [`tracker`] | `gameSession` / `tracker*` | 追踪 |
//! | [`rules`]  | `hs/{ruleData,secrets,poolRules,…}` + `data/rules/*.json` | 规则 |
//! | [`bg`]     | `trackerBg`（去模拟）/ `bgLeaderboard` / `bgHpCurve` | 战棋 |
//! | [`deckstring`] / [`markers`] / [`counters`] / [`card_id`] | 同名 TS 模块 | 规则 |
//! | [`overlay_vm`] | `src/shared/overlay/panel.ts` 的阶段 / 自动展开 + `overlay.ts` 的面板显隐 | WASM 批 4 |
//! | [`overlay_stage`] | `overlayConstructed/{mulligan,oppHandMarkers}.ts` 的格子 / 胶囊内容 + `overlayHud.ts` 的主播遮罩窗口 | WASM 批 4 |
//! | [`opp_panel`] | `overlayConstructed/opp.ts` / `secretRows.ts`、`overlayBoard.ts`、`overlayHud.ts` 的奥秘 / 墓地 / 持续物 / 入场序口径、`shared/lookup.ts` | WASM 批 4 |
//! | [`deck_panel`] | `src/shared/overlay/prob.ts` + `overlayConstructed/{deck,deckKnown}.ts` + `overlayMath.ts` 的 `metaOf` + `overlayHud.ts` 底栏 | WASM 批 4 |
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

/// IPC 返回形状的宿主侧派生构造；形状本身在 [`hm_contract::ipc`]。
pub mod ipc;

/// 战绩、对阵矩阵与云统计共用的纯统计计算。
pub mod match_stats;

/// 跨 crate 共用的小纯函数（SHA-256、公历换算）。
pub mod util;

/// 宿主错误的类别：按 `io::ErrorKind` 与 Windows 系统错误码判定（契约 `ErrKind`）。
pub mod err_kind;

/// 对局类型 / 赛制字面量与判定谓词（`isBattlegroundsType` 等）：定义在 [`hm_contract::game_type`]（`hm-ui` 直接调），
/// 这里重导出给宿主。
pub use hm_contract::game_type;

/// 日志 TURN 与游戏回合的共用纯换算。
pub mod game_turn;

/// 对局快照字段的共用纯计算，不依赖宿主设置或面板。
pub mod game_view;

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

/// 构筑对手面板的宿主投影：原型云端胜率、标题、区块显隐与预览（宿主帧装配调）。
/// 契约形状在 `hm_contract::opp_panel`；对局快照字段计算定义在 [`game_view`]。
pub mod opp_panel;

/// 悬浮层构筑·卡组面板（WASM 批 4 O-01）：抽牌概率 / 「显示已抽」过滤 / 两向联动键 / meta 胜率多键回查与来源注记 /
/// 牌库已知牌与手牌标签 → `CardVM` / `DeckVM` 等末尾字段，告警行与底栏胶囊 → `AppState.deckPanel`
///（契约形状在 `hm_contract::deck_panel`，这里重导出）。
pub mod deck_panel;

/// 测试替身（`MapCardsDb` / `NullCardsDb`，C3-14）；只在测试或 `test-support` feature 下编译。
#[cfg(any(test, feature = "test-support"))]
pub mod test_support;

pub use cards_db::CardsDb;
