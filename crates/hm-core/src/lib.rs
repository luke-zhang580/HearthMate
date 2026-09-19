//! # hm-core
//!
//! HearthMate 的**纯逻辑层**：不做任何 IO，不依赖 Tauri / 文件系统 / 网络。
//! 输入是日志文本行与卡库查询（经 [`CardsDb`] trait 抽象），输出是
//! [`types`] 里与 `src/shared/types.ts` 逐字段对应的视图模型。
//!
//! 模块划分见 `docs/rust/00-架构与阶段.md` §3：
//!
//! | 模块 | TS 对应 | 阶段 |
//! | --- | --- | --- |
//! | [`types`]  | `src/shared/types.ts` | P0-A |
//! | [`events`] | `src/main/hs/powerLog.ts` 的 `PowerEvent` | P0-A（本包） |
//! | `log`      | `hs/{powerLog,logTime,decksLog,arenaLog,loadingScreen,logWatcher}` | W1-parser |
//! | [`tracker`] | `gameSession` / `tracker*` | W1-tracker（本包） |
//! | [`collate`] | `src/main/collate.ts`（ICU zh 定序） | W1-tracker（本包） |
//! | [`card_id`] / [`markers`] | `src/shared/{cardId,cardMarkers}.ts` | W1-tracker（本包，规格里归 W1-rules） |
//! | `rules`    | `hs/{ruleData,secrets,poolRules,…}` + `data/rules/*.json` | W1-rules |
//! | `bg`       | `trackerBg`（去模拟）/ `bgLeaderboard` / `bgHpCurve` | W1-bg |
//! | `deckstring` / `counters` | 同名 TS 模块 | W1-rules |
//!
//! 契约：所有跨 IPC 的结构体遵守规格 §2.1（camelCase、`Option` + `skip_serializing_if`、
//! 字面量枚举 rename、`IndexMap` 保序）。

#![deny(unsafe_code)]
#![deny(missing_debug_implementations)]

// 波次 1 才填的模块占位。保留模块路径，使并行分支落地时不必再改 `lib.rs`。
pub mod card_id;
pub mod cards_db;
pub mod collate;
pub mod events;
pub mod markers;
pub mod tracker;
pub mod types;

pub use cards_db::CardsDb;

pub mod log {
    //! 日志解析（`hs/powerLog` / `logTime` / `decksLog` / `arenaLog` / `loadingScreen` / tail 算法）。
    //! W1-parser 填充。
}

pub mod rules {
    //! 规则表与 DSL（`hs/ruleData` / `secrets` / `poolRules` / `oracles` …）。W1-rules 填充。
}

pub mod bg {
    //! 酒馆战棋追踪（**不含**战斗模拟，用户已定案不移植）。W1-bg 填充。
}

pub mod deckstring {
    //! 卡组码编解码（`src/main/deckstring.ts`）。W1-rules 填充。
}
