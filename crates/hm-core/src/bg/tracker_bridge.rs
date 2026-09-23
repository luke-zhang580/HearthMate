//! `impl tracker::bg_api::BgOps for bg::BgOps`：把战棋状态机接到
//! 构筑追踪器的战棋接缝上（四条接线之二）。
//!
//! # 两包并行留下的三处落差
//!
//! ## 1. 会话归属：Tracker 持有，每次调用借出
//!
//! `bg_api` 的定案是「[`BgSession`] 留在 `Tracker` 上，每次调用借给实现方」——理由是
//! `trackerCs` 自己也直接写 `bg.bg_board_buf` / `bg.bg_my_play_minions` /
//! `bg.bg_board_frozen`，与 `bgOps.*` 调用交织，实现方不能独占它。而战棋包的
//! [`BgOps`] 为了能被 `bg_vm` 金标独立驱动，自己也持了一份。
//!
//! 收口办法是 [`BgOps::with_session`]：本 `impl` 的每个方法都先把 `ctx.bg`（=
//! `Tracker` 的那份）换进实现方、跑完再换回，两次 `swap` 之间没有拷贝，`Drop` 守卫
//! 保证恐慌也换得回来。**唯一的会话是 `Tracker` 的那份**，`BgOps::session` 在接线
//! 之后只是出借期间的空槽；缓存（`pool_cache` / `ench_idx` / `pool_seen_rev`）仍归
//! 实现方，这正是 `bg_api` 要的「只持缓存与派生状态」。
//!
//! 两个 `&self` 方法（`is_bg_teammate` / `latest_opp_board_cards`）借不到会话——
//! `Tracker::resolve_opp_pid` 是只读路径——改调战棋包的同名自由函数
//! [`is_bg_teammate_of`] / [`latest_opp_board_cards_of`]，直接吃 `ctx.bg`。
//!
//! ## 2. 事件分派：用细口，不用 `handle_game_event`
//!
//! 战棋包把所有会写 `bg.*` 的分支收进了 [`BgOps::handle_game_event`]（含
//! `trackerCs` 的外层部分：`premium` 实体表、手牌类型、`ZONE_POSITION`、玩家标签、
//! 开战冻结…）。tracker 则照 TS 原样把外层留在 `constructed.rs` / `mod.rs` 里，
//! 只在 `trackerCs.ts:258/260/566/742` 等处调细口方法。
//!
//! 本 `impl` **只接细口**（`track_bg_zone` / `track_bg_env_zone` / `apply_bg_tag` /
//! `note_bg_dark_gift` …），绝不调 `handle_game_event`：两者是同一段 TS 的两次翻译，
//! 一起跑会把每条分支做两遍。细口本身是自足的（`note_bg_pool_holding` /
//! `note_bg_hero_pick` / `note_enchant_gone` 在 `track_bg_zone` 内部调，
//! `note_enchant_attached` 在 `apply_bg_tag` 内部调），不依赖 `handle_game_event` 的前置。
//!
//! ## 3. 模拟不移植
//!
//! `refresh_bg_sim` 是空操作（规格 §0.1：不移植战斗模拟，也不引 JS 运行时），
//! `bg_live_sim_block_reason` 恒为 [`BgSimUnsupportedReason::Unsupported`]——与
//! `bg_vm().sim_unsupported_reason` 同一个常量，悬浮层的 fail-close 展示照旧。
//!
//! # 方法表（26 项）
//!
//! | `bg_api::BgOps` | `bg::BgOps` | 备注 |
//! | --- | --- | --- |
//! | `track_bg_zone` | [`BgOps::track_bg_zone`] | 借会话 |
//! | `track_bg_env_zone` | [`BgOps::track_bg_env_zone`] | 借会话；trait 吃整条 `zone` 事件，这里拆成 `(entity_id, card_id, controller, to)` |
//! | `apply_bg_tag` | [`BgOps::apply_bg_tag`] | 借会话 |
//! | `note_bg_dark_gift` | [`BgOps::note_bg_dark_gift`] | 借会话 |
//! | `on_bg_turn` | [`BgOps::on_bg_turn`] | 借会话；B3-03 按 TURN 奇偶切阶段 |
//! | `on_bg_attack` | [`BgOps::on_bg_attack`] | 借会话；战斗阶段内首攻冻结 |
//! | `on_bg_reveal` | [`BgOps::apply_bg_reveal`] | 借会话；tracker 不再自抄一份揭示分支 |
//! | `on_bg_player_tag` | `BgOps::on_player_tag` | 借会话；B3-16 金币 / 下回合金币 / 血宝石 |
//! | `on_bg_discover` / `on_bg_discover_end` | [`BgOps::note_bg_offer`] / [`BgOps::note_bg_offer_end`] | 借会话；WP-4C 饰品 / 黑暗赠礼选择 |
//! | `begin_bg_board_snap` | [`BgOps::begin_bg_board_snap`] | 借会话 |
//! | `commit_bg_board_snap` | [`BgOps::commit_bg_board_snap`] | 借会话 |
//! | `attach_bg_board_live` | [`BgOps::attach_bg_board_live`] | 借会话 |
//! | `snapshot_my_combat_board` | [`BgOps::snapshot_my_combat_board`] | 借会话 |
//! | `complete_frozen_duo_team_boards` | [`BgOps::complete_frozen_duo_team_boards`] | 借会话 |
//! | `latest_opp_board_cards` | [`latest_opp_board_cards_of`] | `&self`：直接读 `ctx.bg` |
//! | `make_bg_board_card` | [`BgOps::make_bg_board_card`] | 借会话（trait 已改 `&mut self`） |
//! | `looks_like_bg_hero` | [`BgOps::looks_like_bg_hero`] | 纯字符串启发，不读会话 |
//! | `ensure_bg_hero` | [`BgOps::ensure_bg_hero`] | 借会话；返回 `heroes_bg` 的键 |
//! | `refresh_bg_triples_near` | [`BgOps::refresh_bg_triples_near`] | 借会话 |
//! | `note_bg_hp_curve` | [`BgOps::note_bg_hp_curve`] | 借会话 |
//! | `refresh_bg_sim` | — | 空操作（模拟不移植） |
//! | `is_bg_teammate` | [`is_bg_teammate_of`] | `&self`：直接读 `ctx.bg` |
//! | `bg_vm` | [`BgOps::bg_vm`] | 借会话 |
//! | `bg_pool_vm` | [`BgOps::bg_pool_vm`] | 借会话（池 VM 缓存归实现方） |
//! | `bg_live_sim_block_reason` | — | 恒 `unsupported` |
//! | `reset` | [`BgOps::reset_after_game`] | `Tracker::reset_bg` 换掉会话后调；这里连缓存一起作废 |
//!
//! `BgCtx::bg_sim_pro_seq` / `bg_sim_debounce_ms` / `settings` 本 `impl` 一概不读：
//! 前两项只服务模拟防抖（已不移植），`settings` 在 `trackerBg.ts` 里也只被模拟分支用。

use crate::cards_db::CardsDb;
use crate::events::PowerEvent;
use crate::tracker::bg_api::{BgCtx, BgOps as TrackerBgOps, BgReadCtx};
use crate::tracker::session::ConstructedSession;
use crate::types::{BgBoardCardVM, BgPoolVM, BgSimUnsupportedReason, BgVM};

use super::ops::{is_bg_teammate_of, latest_opp_board_cards_of, BgContext, BgOps};
use super::session::BgSession;

/// 构筑会话 + 卡库 → 战棋包的 [`BgContext`]。
///
/// 字段逐一对应 `BgContext` 文档表里的 `cs.*`；`catchup` 由调用方透传
///（本包没有读它的地方，见 `BgContext::catchup` 的注释）。
fn bg_context<'a>(
    cs: &'a ConstructedSession,
    cards: &'a dyn CardsDb,
    catchup: bool,
) -> BgContext<'a> {
    BgContext {
        cards,
        my_player_id: cs.my_player_id,
        game_type: cs.meta.game_type.as_deref(),
        turn: cs.game.turn,
        in_game: cs.game.in_game,
        my_hand: &cs.my_hand,
        player_names: &cs.player_names,
        ench_parent: &cs.ench_parent,
        ench_cards: &cs.ench_cards,
        script_data_num1: &cs.script_data_num1,
        script_data_num2: &cs.script_data_num2,
        catchup,
    }
}

/// 把可写接缝上下文拆成「要借出的会话」与「只读的构筑上下文」。
///
/// 两者是 [`BgCtx`] 的不同字段，借用检查器按字段区分，互不冲突。
fn split<'a>(ctx: &'a mut BgCtx<'_>) -> (&'a mut BgSession, BgContext<'a>) {
    let inner = bg_context(ctx.cs, ctx.cards, ctx.catchup);
    (ctx.bg, inner)
}

/// 只读接缝上下文 → 只读构筑上下文。
fn read_context<'a>(ctx: &BgReadCtx<'a>) -> BgContext<'a> {
    bg_context(ctx.cs, ctx.cards, false)
}

impl TrackerBgOps for BgOps {
    /* ── 事件入口 ── */

    fn track_bg_zone(&mut self, ctx: &mut BgCtx<'_>, ev: &PowerEvent) {
        let (session, inner) = split(ctx);
        self.with_session(session, |ops| BgOps::track_bg_zone(ops, ev, &inner));
    }

    fn track_bg_env_zone(&mut self, ctx: &mut BgCtx<'_>, ev: &PowerEvent) {
        let PowerEvent::Zone {
            entity_id,
            card_id,
            controller,
            to,
            card_type,
            ..
        } = ev
        else {
            return;
        };
        let (session, inner) = split(ctx);
        self.with_session(session, |ops| {
            BgOps::track_bg_env_zone(
                ops,
                *entity_id,
                card_id,
                *controller,
                to,
                card_type.as_deref(),
                &inner,
            );
        });
    }

    fn apply_bg_tag(&mut self, ctx: &mut BgCtx<'_>, ev: &PowerEvent) {
        let (session, inner) = split(ctx);
        self.with_session(session, |ops| BgOps::apply_bg_tag(ops, ev, &inner));
    }

    fn note_bg_dark_gift(&mut self, ctx: &mut BgCtx<'_>, card_id: &str) {
        let (session, inner) = split(ctx);
        self.with_session(session, |ops| {
            BgOps::note_bg_dark_gift(ops, card_id, &inner)
        });
    }

    /* ── 战棋专属事件 ── */

    fn on_bg_turn(&mut self, ctx: &mut BgCtx<'_>) {
        let (session, inner) = split(ctx);
        self.with_session(session, |ops| BgOps::on_bg_turn(ops, &inner));
    }

    fn on_bg_attack(&mut self, ctx: &mut BgCtx<'_>) {
        let (session, inner) = split(ctx);
        self.with_session(session, |ops| BgOps::on_bg_attack(ops, &inner));
    }

    fn on_bg_reveal(&mut self, ctx: &mut BgCtx<'_>, ev: &PowerEvent) {
        let (session, inner) = split(ctx);
        self.with_session(session, |ops| BgOps::apply_bg_reveal(ops, ev, &inner));
    }

    fn on_bg_player_tag(&mut self, ctx: &mut BgCtx<'_>, player_id: i64, tag: &str, value: i64) {
        let (session, _inner) = split(ctx);
        self.with_session(session, |ops| {
            BgOps::on_player_tag(ops, player_id, tag, value)
        });
    }

    fn on_bg_discover(&mut self, ctx: &mut BgCtx<'_>, ev: &PowerEvent) {
        let (session, inner) = split(ctx);
        self.with_session(session, |ops| BgOps::note_bg_offer(ops, ev, &inner));
    }

    fn on_bg_discover_end(&mut self, ctx: &mut BgCtx<'_>, choice_id: Option<i64>) {
        let (session, _inner) = split(ctx);
        self.with_session(session, |ops| BgOps::note_bg_offer_end(ops, choice_id));
    }

    /* ── 阵容快照生命周期 ── */

    fn begin_bg_board_snap(&mut self, ctx: &mut BgCtx<'_>) {
        let (session, inner) = split(ctx);
        self.with_session(session, |ops| BgOps::begin_bg_board_snap(ops, &inner));
    }

    fn commit_bg_board_snap(&mut self, ctx: &mut BgCtx<'_>) {
        let (session, inner) = split(ctx);
        self.with_session(session, |ops| BgOps::commit_bg_board_snap(ops, &inner));
    }

    fn attach_bg_board_live(&mut self, ctx: &mut BgCtx<'_>) {
        let (session, inner) = split(ctx);
        self.with_session(session, |ops| BgOps::attach_bg_board_live(ops, &inner));
    }

    fn snapshot_my_combat_board(&mut self, ctx: &mut BgCtx<'_>) {
        let (session, inner) = split(ctx);
        self.with_session(session, |ops| BgOps::snapshot_my_combat_board(ops, &inner));
    }

    fn complete_frozen_duo_team_boards(&mut self, ctx: &mut BgCtx<'_>) {
        let (session, inner) = split(ctx);
        self.with_session(session, |ops| {
            BgOps::complete_frozen_duo_team_boards(ops, &inner)
        });
    }

    fn latest_opp_board_cards(&self, ctx: &BgReadCtx<'_>) -> Option<Vec<BgBoardCardVM>> {
        latest_opp_board_cards_of(ctx.bg)
    }

    /* ── 卡面构造 / 英雄登记 ── */

    fn make_bg_board_card(
        &mut self,
        ctx: &mut BgCtx<'_>,
        entity_id: i64,
        card_id: &str,
        name: &str,
        cost: i64,
    ) -> BgBoardCardVM {
        let (session, inner) = split(ctx);
        self.with_session(session, |ops| {
            BgOps::make_bg_board_card(ops, entity_id, card_id, name, cost, &inner)
        })
    }

    fn looks_like_bg_hero(&self, card_id: &str) -> bool {
        BgOps::looks_like_bg_hero(self, card_id)
    }

    fn ensure_bg_hero(
        &mut self,
        ctx: &mut BgCtx<'_>,
        entity_id: i64,
        card_id: &str,
        player_id: i64,
    ) -> Option<i64> {
        let (session, inner) = split(ctx);
        self.with_session(session, |ops| {
            BgOps::ensure_bg_hero(ops, entity_id, card_id, player_id, &inner)
        })
    }

    /* ── 派生状态 ── */

    fn refresh_bg_triples_near(&mut self, ctx: &mut BgCtx<'_>) {
        let (session, inner) = split(ctx);
        self.with_session(session, |ops| BgOps::refresh_bg_triples_near(ops, &inner));
    }

    fn note_bg_hp_curve(&mut self, ctx: &mut BgCtx<'_>) {
        let (session, inner) = split(ctx);
        self.with_session(session, |ops| BgOps::note_bg_hp_curve(ops, &inner));
    }

    fn refresh_bg_sim(&mut self, _ctx: &mut BgCtx<'_>) {
        // 规格 §0.1：战斗模拟不移植，没有要刷新的东西（防抖与 pro 序号一并作废）。
    }

    fn is_bg_teammate(&self, ctx: &BgReadCtx<'_>, pid: i64) -> bool {
        is_bg_teammate_of(ctx.bg, pid, &read_context(ctx))
    }

    /* ── 视图 ── */

    fn bg_vm(&mut self, ctx: &mut BgCtx<'_>) -> Option<BgVM> {
        let (session, inner) = split(ctx);
        self.with_session(session, |ops| BgOps::bg_vm(ops, &inner))
    }

    fn bg_pool_vm(&mut self, ctx: &mut BgCtx<'_>) -> Option<BgPoolVM> {
        let (session, inner) = split(ctx);
        self.with_session(session, |ops| BgOps::bg_pool_vm(ops, &inner))
    }

    fn bg_pool_identity(&self) -> Option<u64> {
        self.pool_vm_identity()
    }

    fn bg_live_sim_block_reason(&self, _ctx: &BgReadCtx<'_>) -> Option<BgSimUnsupportedReason> {
        Some(BgSimUnsupportedReason::Unsupported)
    }

    /* ── 生命周期 ── */

    fn reset(&mut self) {
        // `Tracker::reset_bg` 已经把自己那份会话换成了空的；这里作废实现方的缓存，
        // 顺带把出借空槽也清干净（残留内容永远不会被读到，但留着没有意义）。
        self.reset_after_game();
    }
}

#[cfg(test)]
mod tests {
    use super::BgOps;
    use crate::bg::session::BgSession;

    /// 出借期间实现方看到的就是调用方那份会话，返回后原样换回。
    #[test]
    fn with_session_lends_and_returns_the_callers_session() {
        let mut ops = BgOps::new();
        let mut outer = BgSession {
            bg_mode: true,
            bg_board_owner_pid: 7,
            ..BgSession::default()
        };
        let seen = ops.with_session(&mut outer, |inner| {
            let seen = (inner.session().bg_mode, inner.session().bg_board_owner_pid);
            inner.session_mut().bg_board_owner_pid = 9;
            seen
        });
        assert_eq!(seen, (true, 7), "出借期间读到的是调用方的会话");
        assert_eq!(outer.bg_board_owner_pid, 9, "写回调用方");
        assert!(!ops.session().bg_mode, "空槽换回，实现方不再持有调用方会话");
    }

    /// 恐慌也要把会话换回去（`Drop` 守卫）。
    #[test]
    fn with_session_restores_on_panic() {
        let mut ops = BgOps::new();
        let mut outer = BgSession {
            bg_board_owner_pid: 5,
            ..BgSession::default()
        };
        let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            ops.with_session(&mut outer, |inner| {
                inner.session_mut().bg_board_owner_pid = 11;
                panic!("借出期间恐慌");
            })
        }));
        assert!(caught.is_err());
        assert_eq!(outer.bg_board_owner_pid, 11, "恐慌前的写入留在调用方那份上");
        assert_eq!(ops.session().bg_board_owner_pid, 0, "空槽已换回");
    }
}
