//! 酒馆战棋对局追踪（`archive/electron-ts:src/main/trackerBg.ts` / `bgLeaderboard.ts` / `bgHpCurve.ts`
//! / `src/shared/bgTribes.ts` / `src/shared/bgView.ts` 的纯函数）。
//!
//! # 用户定案：战斗模拟不支持
//!
//! 规格 `docs/rust/00-架构与阶段.md` §0.1：不移植 `bgSim*` / `bgBestPos` / `bgManualSim`
//! / `bgSimSanitize` / `bgSimPro.worker`，不引入任何 JS 运行时。因此：
//!
//! - [`types::BgVM`](crate::types::BgVM) **没有** `sim*` 字段：D-5（2026-09-23）连同
//!   `showBgSim` 设置、`simulate-bg-battle` 命令与悬浮层「暂不支持」占位行一并删除
//!   （此前是恒缺省的结果字段加恒为 `"unsupported"` 的 `simUnsupportedReason`）。
//!
//! **对局追踪照常**：英雄 / 血量 / 护甲 / 等级 / 名次 / 下个对手 / 历次阵容 / 随从池 /
//! 英雄选择候选 / 榜单 MMR。
//!
//! # TS → Rust 对应表
//!
//! | TS | Rust |
//! | --- | --- |
//! | `gameSession.ts` 的 `BgSession` / `emptyBgSession` | [`session::BgSession`] / `BgSession::default` |
//! | `trackerModel.ts` 的 `BgHeroEntry` / `BgBoardSnap` / `BgMinionCombat` | [`session::BgHeroEntry`] / [`session::BgBoardSnap`] / [`session::BgMinionCombat`] |
//! | `trackerModel.ts` 的 `bgTagEffectiveHealth` / `isBgAnomalyCard` / `isBgTrinketCard` | [`session::bg_tag_effective_health`] / [`session::is_bg_anomaly_card`] / [`session::is_bg_trinket_card`] |
//! | `trackerBg.ts` 的 `BgOps` | [`ops::BgOps`] |
//! | `trackerCs.ts` / `tracker.ts` 里所有写 `bg.*` 的分支 | [`ops::BgOps::handle_game_event`] |
//! | `hs/specialCounters.ts` 的 `bgPool*` | [`pool`] |
//! | `trackerBg.ts` 的 `trackBgHeroPick` / `bgHeroPicksVm` | [`ops::BgOps::note_bg_hero_pick`] / [`hero_picks::bg_hero_picks_vm`] |
//! | `bgHpCurve.ts` 的 `snapshotBgHp` | [`hp_curve::snapshot_bg_hp`] |
//! | `bgLeaderboard.ts`（去 fetch） | [`leaderboard`] |
//! | `shared/bgTribes.ts` | [`tribes`] |
//! | `shared/bgView.ts` 的 `bgMinionInAvailableRaces` / `bgPoolRemainingDoubt` | [`view`] |
//! | （Rust 新增，WP-4C）饰品 / 黑暗赠礼选择与本机统计 | [`offers`] |
//! | （WASM 批 5 O-05）`overlayBg.ts` + `overlayBg/*.ts`、`shared/overlay/bg.ts`、`shared/bgTribes.ts` 的面板口径与置顶 | [`panel`]（`AppState.bgPanel`、`bg-pin` 的决策） |
//!
//! # 输入：`BgContext`
//!
//! 战棋状态机除 [`crate::events::PowerEvent`] 外还需要少量构筑会话上下文（TS 里的
//! `this.cs.*`）。字段清单与各自的用处见 [`ops::BgContext`] 的文档表。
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
//! （`bgDarkGiftSeen` 本身保留，见 [`ops::BgOps::note_bg_dark_gift`]）。
//!
//! 其它模块：`bgSim.ts`、`bgSimPro.ts`、`bgSimSanitize.ts`、`bgEngineCards.ts`、
//! `bgBestPos.ts`、`bgManualSim.ts` 整份不移植。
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
pub mod tracker_bridge;
pub mod tribes;
pub mod view;

pub use ops::{BgContext, BgOps};
pub use session::{BgHeroEntry, BgSession};
