//! Tracker ↔ 战棋（[`crate::bg`]）的唯一接缝。
//!
//! # 方法表：`archive/electron-ts:src/main/trackerBg.ts` 的 `BgOps` 里**被构筑侧调用**的那些
//!
//! TS 的 `BgOps` 有 80 余个方法，但只有下面这些被 `trackerBg.ts` 之外的生产代码调用；
//! 其余（`computeBgTriplesNear` / `applyBgBoardSnap` / `bgSimBlock` …）是内部实现，
//! 战棋包可以自由组织。
//!
//! | `BgOps` 方法 | TS（`trackerBg.ts:行`） | 构筑侧调用点 |
//! | --- | --- | --- |
//! | [`BgOps::track_bg_zone`] | `:1477 trackBgZone` | `trackerCs.ts:258`（`bgMode` 时） |
//! | [`BgOps::track_bg_env_zone`] | `:1581 trackBgEnvZone` | `trackerCs.ts:260`（`bgEnvOpen()`：`bgMode` 或 GameType 未知） |
//! | [`BgOps::apply_bg_tag`] | `:1669 applyBgTag` | `trackerCs.ts:566`（`bgMode` 时） |
//! | [`BgOps::note_bg_dark_gift`] | `:1614 noteBgDarkGift` | `trackerCs.ts:742`（`onReveal`，**无闸门**） |
//! | [`BgOps::begin_bg_board_snap`] | `:326 beginBgBoardSnap` | `tracker.ts:795`（我方回合结束）、`tracker.ts:955`（测试入口） |
//! | [`BgOps::commit_bg_board_snap`] | `:553 commitBgBoardSnap` | `tracker.ts:799`、`tracker.ts:959`、`trackerCs.ts:652`（首攻冻结） |
//! | [`BgOps::attach_bg_board_live`] | `:564 attachBgBoardLive` | `trackerCs.ts:411,431,496,842` |
//! | [`BgOps::snapshot_my_combat_board`] | `:484 snapshotMyCombatBoard` | `tracker.ts:951`、`trackerCs.ts:435,651` |
//! | [`BgOps::complete_frozen_duo_team_boards`] | `:766 completeFrozenDuoTeamBoards` | `tracker.ts:704`（TEAM_ID 晚到） |
//! | [`BgOps::latest_opp_board_cards`] | `:684 latestOppBoardCards` | `tracker.ts:963`（测试入口） |
//! | [`BgOps::make_bg_board_card`] | `:366 makeBgBoardCard` | `trackerCs.ts:388,424,835,849` |
//! | [`BgOps::looks_like_bg_hero`] | `:218 looksLikeBgHero` | `trackerCs.ts:822` |
//! | [`BgOps::ensure_bg_hero`] | `:229 ensureBgHero` | `trackerCs.ts:823` |
//! | [`BgOps::refresh_bg_triples_near`] | `:183 refreshBgTriplesNear` | `tracker.ts:800`、`trackerCs.ts:437,858` |
//! | [`BgOps::note_bg_hp_curve`] | `:1428 noteBgHpCurve` | `tracker.ts:802` |
//! | [`BgOps::refresh_bg_sim`] | `:977 refreshBgSim` | `tracker.ts:705` |
//! | [`BgOps::is_bg_teammate`] | `:2062 isBgTeammate` | `tracker.ts:1053`（`resolveOppPid`） |
//! | [`BgOps::bg_vm`] | `:1827 bgVM` | `tracker.ts:929`、`trackerMatch.ts:373` |
//! | [`BgOps::bg_pool_vm`] | `:2012 bgPoolVM` | `tracker.ts:942` |
//! | [`BgOps::bg_live_sim_block_reason`] | `:1180` | `mainIpcHandlers.ts:896`（hm-app，不经 Tracker） |
//! | [`BgOps::on_bg_discover`] / [`BgOps::on_bg_discover_end`] | （Rust 新增，WP-4C） | `constructed.rs` 的 `on_discover` / `on_discover_end`（`bgMode` 时） |
//! | （无：TS `bgManualSimExtras`） | `:1195` | `mainIpcHandlers.ts:897`（未移植，见下） |
//!
//! TS 的 `bgManualSimExtras` 返回形状 `SimSideExtras` 含模拟器输入
//! （`BgsPlayerGlobalInfoPatch` 等），而模拟**已定案不移植**（规格 §0.1 / ROADMAP R1），
//! 所以它没有进 trait，Rust 侧也没有同名函数（C3-18：此前这里的 rustdoc 链接指向已删除的方法）。
//!
//! # 为什么方法都吃一个 [`BgCtx`]
//!
//! TS 的 `BgOps` 不持有对局状态，只持缓存：它通过 `BgHost` 读写 **Tracker 拥有的**
//! `bg` / `cs` / `cardsDb` / `catchup` / `bgSimProSeq`。而 `trackerCs.ts` 自己也直接写
//! `bg.bgBoardBuf` / `bg.bgMyPlayMinions` / `bg.bgBoardOwnerPid` / `bg.bgBoardFrozen`，
//! 与 `bgOps.*` 调用交织。所以战棋实现**不能**独占 `BgSession`——
//! Rust 侧把它留在 `Tracker` 上，每次调用借给实现方。
//!
//! 对 `cs` 一律 `&`（已核对：`trackerBg.ts` 里对 `this.cs.*` 零赋值）。

use crate::cards_db::CardsDb;
use crate::events::PowerEvent;
use crate::types::{AppSettings, BgBoardCardVM, BgPoolVM, BgSimUnsupportedReason, BgVM};

use super::session::{BgSession, ConstructedSession};

/// 只读战棋上下文：给 trait 里签名为 `&self` 的方法用。
///
/// `Tracker::resolve_opp_pid` 等只读路径拿不到 `&mut BgSession`，
/// 因此按「会不会写会话」把上下文拆成两份。
#[derive(Clone, Copy)]
pub struct BgReadCtx<'a> {
    pub bg: &'a BgSession,
    pub cs: &'a ConstructedSession,
    pub cards: &'a dyn CardsDb,
    pub settings: &'a AppSettings,
}

/// 一次可写战棋调用能看到的宿主状态（TS `BgHost` 的 Rust 化）。
pub struct BgCtx<'a> {
    /// 战棋会话。实现方是它的主要写者，但不独占（见模块文档）。
    pub bg: &'a mut BgSession,
    /// 构筑会话。**只读**。
    pub cs: &'a ConstructedSession,
    pub cards: &'a dyn CardsDb,
    pub settings: &'a AppSettings,
    /// 是否在追赶批次内（`refreshBgSim` 唯一的读点：追赶期只排一次防抖）。
    pub catchup: bool,
    /// 异步 pro 模拟的单调失效令牌（`trackerBg.ts` 会 `++`）。
    pub bg_sim_pro_seq: &'a mut i64,
    /// 实时模拟防抖窗口（毫秒）。
    pub bg_sim_debounce_ms: i64,
}

// `dyn CardsDb` 不要求 `Debug`（实现方是卡库索引，打印它没有意义），
// 故两个上下文手写 `Debug`：只露会话与闸门。
impl std::fmt::Debug for BgReadCtx<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BgReadCtx")
            .field("bg_mode", &self.bg.bg_mode)
            .field("my_player_id", &self.cs.my_player_id)
            .finish_non_exhaustive()
    }
}

impl std::fmt::Debug for BgCtx<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BgCtx")
            .field("bg_mode", &self.bg.bg_mode)
            .field("my_player_id", &self.cs.my_player_id)
            .field("catchup", &self.catchup)
            .field("bg_sim_pro_seq", &self.bg_sim_pro_seq)
            .finish_non_exhaustive()
    }
}

impl<'a> BgCtx<'a> {}

impl std::fmt::Debug for dyn BgOps {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("dyn BgOps")
    }
}

/// 战棋追踪面。由 [`crate::bg::BgOps`] 实现（`bg::tracker_bridge`）；本模块只声明形状并提供 [`NoBg`] 空实现。
///
/// 全部 `&mut self`：TS 侧 `BgOps` 持有 `bgPoolCache` / `enchIdx` / `boardsVmMemo`
/// 等记忆化缓存，VM getter 也会写缓存。
pub trait BgOps: Send + Sync {
    /* ── 事件入口（构筑侧分派，无单一 onPower） ── */

    /// `zone` 事件的战棋主入口（`bgMode` 时才调）。
    fn track_bg_zone(&mut self, ctx: &mut BgCtx<'_>, ev: &PowerEvent);

    /// `zone` 事件的环境入口：异常 / 饰品 / 已见种族。**GameType 未知时也调**。
    fn track_bg_env_zone(&mut self, ctx: &mut BgCtx<'_>, ev: &PowerEvent);

    /// `entityTag` 事件的战棋入口（`bgMode` 时才调）。
    fn apply_bg_tag(&mut self, ctx: &mut BgCtx<'_>, ev: &PowerEvent);

    /// `reveal` 事件里的噩梦礼品探测（**无闸门**，构筑局也调）。
    fn note_bg_dark_gift(&mut self, ctx: &mut BgCtx<'_>, card_id: &str);

    /* ── 战棋专属事件（B3-01 / B3-03：与 `bg::BgOps::handle_game_event` 共用一份实现） ── */

    /// `turn` 事件的战棋分支：按 GameEntity `TURN` 奇偶切商店 / 战斗阶段，并采样血线。
    /// 调用前 `cs.game.turn` 已更新为本事件的回合。
    fn on_bg_turn(&mut self, ctx: &mut BgCtx<'_>);

    /// `attack` 事件的战棋分支：战斗阶段内首攻冻结阵容。
    fn on_bg_attack(&mut self, ctx: &mut BgCtx<'_>);

    /// `reveal` 事件的战棋分支（噩梦礼品 / 金色实体表之外的部分）。
    fn on_bg_reveal(&mut self, ctx: &mut BgCtx<'_>, ev: &PowerEvent);

    /// `playerTag` 事件的战棋分支：金币 / 下回合金币 / 血宝石（B3-16）。
    fn on_bg_player_tag(&mut self, ctx: &mut BgCtx<'_>, player_id: i64, tag: &str, value: i64);

    /// `discover` 事件的战棋分支：饰品 / 黑暗赠礼选择时刻登记候选（WP-4C，F1-07）。
    /// 缺省空操作（[`NoBg`] 不必实现）。
    fn on_bg_discover(&mut self, _ctx: &mut BgCtx<'_>, _ev: &PowerEvent) {}

    /// `discoverEnd` 事件的战棋分支：选择窗口关闭（WP-4C）。缺省空操作。
    fn on_bg_discover_end(&mut self, _ctx: &mut BgCtx<'_>, _choice_id: Option<i64>) {}

    /* ── 阵容快照生命周期 ── */

    fn begin_bg_board_snap(&mut self, ctx: &mut BgCtx<'_>);
    fn commit_bg_board_snap(&mut self, ctx: &mut BgCtx<'_>);
    /// 收集中即时更新对手盘（模拟走防抖）。
    fn attach_bg_board_live(&mut self, ctx: &mut BgCtx<'_>);
    fn snapshot_my_combat_board(&mut self, ctx: &mut BgCtx<'_>);
    /// TEAM_ID 晚于首攻冻结盘时补齐 Duo 四盘。
    fn complete_frozen_duo_team_boards(&mut self, ctx: &mut BgCtx<'_>);
    fn latest_opp_board_cards(&self, ctx: &BgReadCtx<'_>) -> Option<Vec<BgBoardCardVM>>;

    /* ── 卡面构造 / 英雄登记 ── */

    /// 盘面卡组装（TS `makeBgBoardCard`）。
    ///
    /// **契约变更**：由 `&self` + [`BgReadCtx`] 改为 `&mut self` +
    /// [`BgCtx`]。实现方要读 `bg.bg_minion_combat` 里的战斗属性，并维护附魔反向索引
    /// （`ATTACHED` 表单局单调膨胀，每张卡全表扫是 O(n·m)）——前者要会话、后者要写缓存，
    /// `&self` 两样都给不了。三处调用点（`trackerCs` 的换控 / 揭示 / Duo 补盘）
    /// 随之改走 `Tracker::with_bg_ctx`。
    fn make_bg_board_card(
        &mut self,
        ctx: &mut BgCtx<'_>,
        entity_id: i64,
        card_id: &str,
        name: &str,
        cost: i64,
    ) -> BgBoardCardVM;

    /// 纯字符串启发（TS 里不读任何会话状态）。
    fn looks_like_bg_hero(&self, card_id: &str) -> bool;

    /// 取（必要时新建）英雄条目。
    ///
    /// TS 返回 `BgHeroEntry | null` 并让调用方**写回** `hero.heroCardId`；
    /// Rust 不能跨调用返回 `&mut`，改返回该条目在 `bg.heroes_bg` 里的键
    /// （= entityId），调用方自行 `get_mut`。
    fn ensure_bg_hero(
        &mut self,
        ctx: &mut BgCtx<'_>,
        entity_id: i64,
        card_id: &str,
        player_id: i64,
    ) -> Option<i64>;

    /* ── 派生状态 ── */

    fn refresh_bg_triples_near(&mut self, ctx: &mut BgCtx<'_>);
    fn note_bg_hp_curve(&mut self, ctx: &mut BgCtx<'_>);
    fn refresh_bg_sim(&mut self, ctx: &mut BgCtx<'_>);
    fn is_bg_teammate(&self, ctx: &BgReadCtx<'_>, pid: i64) -> bool;

    /* ── 视图 ── */

    fn bg_vm(&mut self, ctx: &mut BgCtx<'_>) -> Option<BgVM>;
    fn bg_pool_vm(&mut self, ctx: &mut BgCtx<'_>) -> Option<BgPoolVM>;
    /// 上一次 [`BgOps::bg_pool_vm`] 那份池 VM 的身份（C1-08）：池没变时不变，宿主据此复用
    /// `bgPool` 分片而不必序列化取指纹。给不出身份的实现返回 `None`（宿主退回按内容取指纹）。
    fn bg_pool_identity(&self) -> Option<u64> {
        None
    }
    fn bg_live_sim_block_reason(&self, ctx: &BgReadCtx<'_>) -> Option<BgSimUnsupportedReason>;

    /* ── 生命周期 ── */

    /// 对局结束 / 换会话：`Tracker::reset_bg` 换掉 `BgSession` 后调用，
    /// 让实现方作废自己的缓存（TS 靠 `cache.session === this.bg` 的对象同一性判定，
    /// Rust 没有对象同一性，改为显式通知）。
    fn reset(&mut self);
}

/// 空战棋实现：什么都不做，VM 恒为 `None`。
///
/// 战棋字段（`vm.json` 的 `bg` / `bgPool`）因此全部进金标掩码，见
/// `crates/hm-golden/tests/tracker_vm.rs` 文件头。
#[derive(Debug, Default, Clone, Copy)]
pub struct NoBg;

impl BgOps for NoBg {
    fn track_bg_zone(&mut self, _ctx: &mut BgCtx<'_>, _ev: &PowerEvent) {}
    fn track_bg_env_zone(&mut self, _ctx: &mut BgCtx<'_>, _ev: &PowerEvent) {}
    fn apply_bg_tag(&mut self, _ctx: &mut BgCtx<'_>, _ev: &PowerEvent) {}
    fn note_bg_dark_gift(&mut self, _ctx: &mut BgCtx<'_>, _card_id: &str) {}
    fn on_bg_turn(&mut self, _ctx: &mut BgCtx<'_>) {}
    fn on_bg_attack(&mut self, _ctx: &mut BgCtx<'_>) {}
    fn on_bg_reveal(&mut self, _ctx: &mut BgCtx<'_>, _ev: &PowerEvent) {}
    fn on_bg_player_tag(&mut self, _ctx: &mut BgCtx<'_>, _player_id: i64, _tag: &str, _value: i64) {
    }
    fn begin_bg_board_snap(&mut self, _ctx: &mut BgCtx<'_>) {}
    fn commit_bg_board_snap(&mut self, _ctx: &mut BgCtx<'_>) {}
    fn attach_bg_board_live(&mut self, _ctx: &mut BgCtx<'_>) {}
    fn snapshot_my_combat_board(&mut self, _ctx: &mut BgCtx<'_>) {}
    fn complete_frozen_duo_team_boards(&mut self, _ctx: &mut BgCtx<'_>) {}
    fn latest_opp_board_cards(&self, _ctx: &BgReadCtx<'_>) -> Option<Vec<BgBoardCardVM>> {
        None
    }
    fn make_bg_board_card(
        &mut self,
        _ctx: &mut BgCtx<'_>,
        _entity_id: i64,
        card_id: &str,
        name: &str,
        cost: i64,
    ) -> BgBoardCardVM {
        BgBoardCardVM {
            card_id: card_id.to_string(),
            name: name.to_string(),
            cost,
            ..BgBoardCardVM::default()
        }
    }
    fn looks_like_bg_hero(&self, _card_id: &str) -> bool {
        false
    }
    fn ensure_bg_hero(
        &mut self,
        _ctx: &mut BgCtx<'_>,
        _entity_id: i64,
        _card_id: &str,
        _player_id: i64,
    ) -> Option<i64> {
        None
    }
    fn refresh_bg_triples_near(&mut self, _ctx: &mut BgCtx<'_>) {}
    fn note_bg_hp_curve(&mut self, _ctx: &mut BgCtx<'_>) {}
    fn refresh_bg_sim(&mut self, _ctx: &mut BgCtx<'_>) {}
    fn is_bg_teammate(&self, _ctx: &BgReadCtx<'_>, _pid: i64) -> bool {
        false
    }
    fn bg_vm(&mut self, _ctx: &mut BgCtx<'_>) -> Option<BgVM> {
        None
    }
    fn bg_pool_vm(&mut self, _ctx: &mut BgCtx<'_>) -> Option<BgPoolVM> {
        None
    }
    fn bg_live_sim_block_reason(&self, _ctx: &BgReadCtx<'_>) -> Option<BgSimUnsupportedReason> {
        None
    }
    fn reset(&mut self) {}
}
