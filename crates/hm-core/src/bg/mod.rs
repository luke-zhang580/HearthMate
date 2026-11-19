//! 酒馆战棋对局追踪：会话状态、事件驱动的领域操作、随从池、血线、英雄选择候选、官方榜 MMR、
//! 可用种族白名单，以及视图 / 面板的纯函数。
//!
//! # 用户定案：战斗模拟不支持
//!
//! `rust/00` §0 第 1 条：不移植 `bgSim*` / `bgBestPos` / `bgManualSim`
//! / `bgSimSanitize` / `bgSimPro.worker`，也不嵌入 JavaScript 运行时。因此：
//!
//! - [`hm_contract::types::BgVM`](hm_contract::types::BgVM) **没有** `sim*` 字段：`showBgSim` 设置、`simulate-bg-battle` 命令
//!   与悬浮层「暂不支持」占位行也随模拟一并删除
//!   （此前是恒缺省的结果字段加恒为 `"unsupported"` 的 `simUnsupportedReason`）。
//!
//! **对局追踪照常**：英雄 / 血量 / 护甲 / 等级 / 名次 / 下个对手 / 历次阵容 / 随从池 /
//! 英雄选择候选 / 榜单 MMR。
//!
//! # 输入：`BgContext`
//!
//! 战棋状态机除 [`crate::events::PowerEvent`] 外还需要少量构筑会话上下文。
//! 字段清单与各自的用处见 [`crate::bg::ops::BgContext`] 的文档。
//!
//! # 被砍掉的模拟相关成员
//!
//! 会话字段：`bgSimResult`、`bgSimUnsupportedReason`、`bgSimUnknownInputs`、`bgSimTiers`、
//! `bgDuoDataReady`、`bgGlobalCounts`、`bgHeroPowerByPid[].exhausted`。
//!
//! `BgOps` 方法：`refreshBgSim`、`scheduleBgSimRefresh`、`bgSimBlock`、
//! `bgLiveSimBlockReason`、`bgManualSimExtras`、`bgSimExtrasFor`、`bgGlobalInfoFor`、
//! `noteBgGlobalCounts`、`bgSimUnknownInputs`、`bgTrinketSupport`、`bgTrinketsUnknown`、
//! `bgTrinketSeasonActive`、`bgTrinketsForPid`、`bgCombatPids`、`cardToSim`、
//! `bgDamageCapContext`、`bgTechLevelForPlayer`、`bgEffectiveHealthForPlayer`、
//! `bgDuoTeams`、`bgDuoBoardForPlayer`、`ensureBgProWarm`、`failCloseBgDarkGift`
//! （`bgDarkGiftSeen` 本身保留，见 [`crate::bg::ops::BgOps::note_bg_dark_gift`]）。
//!
//! 其它模块：`bgSim`、`bgSimPro`、`bgSimSanitize`、`bgEngineCards`、
//! `bgBestPos`、`bgManualSim` 整份不移植。
//!
//! `applyBgBoardSnap` 的 `simNow` 参数随之消失（它只区分「立即算」与「防抖算」）。

pub mod hero_picks;
pub mod hp_curve;
pub mod leaderboard;
pub mod offers;
pub mod ops;
pub mod panel;
pub mod pool;
pub mod session;
mod shop_advice;
pub mod tribes;
pub mod view;

pub use ops::{BgContext, BgOps};
pub use session::{BgHeroEntry, BgSession};
