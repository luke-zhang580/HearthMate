//! 同一局重连的历史快照与恢复政策。
//!
//! 直接恢复的历史由 [`SessionHistory`] 共享保存和克隆。活动手牌与奥秘只保存重放基线，
//! 合成快照再次命中实体时才恢复；直接整表恢复会留下断线期间已经离场的幽灵条目。
//! oracle 历史无条件恢复，牌组扣账仅在当前卡组代码与快照一致时恢复。
//!
//! 顶层另存双方牌库模型的污染状态、断线时的回合归属及我方在手实体基线；
//! 来源键和开局时间由 Tracker 补填。日志会话可以改变，但仍属于同一局的快照可继续使用，
//! 有效期只由墙钟判定。恢复的对手牌库会清空旧卡库查询缓存，调度记录会冻结。
//!
//! 新增会话或历史字段必须同步穷尽分类测试。当前实体标签、回合临时量和块内去重表
//! 不因结构分组而进入历史；重连后无法读取的旧状态也不保存。客户端内重连与离场后重连
//! 保持各自的活动实体重放入口。

use indexmap::{IndexMap, IndexSet};

use super::session::{BgSession, ConstructedSession, GameMeta, PerSide, SessionHistory};
use super::Tracker;

/// 重连快照的时间印记。只存墙钟，不存会话键：有效期只看墙钟，会话键没有读点。
/// 快照有意跨日志会话使用（崩溃重连会换会话键，`reset_session` 先存快照再换键），不要加会话键检查。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ReconnectStamp {
    pub wall: i64,
}

/// 崩溃→重启→重连整个流程通常 1–3 分钟；超过此窗口的快照视为陈旧。
pub const RECONNECT_SNAPSHOT_TTL_MS: i64 = 15 * 60 * 1000;

/// 快照是否还在有效期内：有印记，且距 `now` 不超过 `ttl_ms`。
#[must_use]
pub fn reconnect_snapshot_usable(stamp: Option<&ReconnectStamp>, now: i64, ttl_ms: i64) -> bool {
    stamp.is_some_and(|s| now - s.wall <= ttl_ms)
}

/// 重连快照分别保存会话历史、条件重放基线与来源和牌组信息。
#[derive(Debug, Clone, Default)]
pub struct ReconnectSnapshot {
    pub stamp: ReconnectStamp,
    /// Game information may be printed after the reconnect entity snapshot.
    pub meta: GameMeta,
    /// 断线前双方牌库模型的污染状态，合成局按侧继承。
    pub deck_model_tainted: PerSide<bool>,
    pub history: ReconnectHistory,
    pub oracle: ReconnectOracle,
    /// 断线时仍在手的 held oracle 实体。
    pub held_in_hand: IndexSet<i64>,
    /// 我方卡组快照；无 `activeCode` 时为 `None`。
    pub deck: Option<ReconnectDeck>,
    /// 断线前这一局的战绩来源键（`cs.match_source_key`）。只在「离场后重连」时沿用：
    /// 同一局重打的 CREATE_GAME 行时刻不同，重算会得到另一个键。
    pub match_source_key: Option<String>,
    /// 断线前这一局的开局日志时刻（同上，时长按整局算）。
    pub game_start_log_ts: Option<i64>,
    /// 断线前这一局的开局墙钟（`GameVM.matchStartedAt` 的兜底）。
    pub game_start_wall: i64,
    /// 断线时是否轮到我方（`cs.game.my_turn`）。`game` 整体由全量实体快照重建，唯独
    /// 这一位不能：快照重放的 `CURRENT_PLAYER` 只会把「当前玩家」再报一遍，清场后的 `my_turn = false`
    /// 会把它当成一次回合翻转，把刚恢复的对手元素连击 / 延系「上回合」滚掉。
    pub my_turn: bool,
    /// 断线时我方在手的实体与已知身份。手牌本身由快照重放重建；这份基线
    /// 只用来认出「断线期间从牌库抽到」的牌（重放成 `CREATED→HAND`，牌库侧的扣账等不到），
    /// 且只在卡组组命中时启用（否则牌库扣账本来就对不上）。
    pub my_hand_entities: IndexMap<i64, String>,
    /// 断线前的整份战棋会话（只在战棋局由 Tracker 补填）。离场时 `reset_bg` 会把它整份
    /// 换新：各对手的历史阵容 / 升本记录、血线、英雄候选、饰品与黑暗赠礼选择都在这里，全量实体快照
    /// 只重建得出「此刻」的血量 / 名次 / 酒馆等级与场面。恢复后与客户端内重连同一口径（模型
    /// 原样保留，快照重放在它上面走一遍）。
    pub bg: Option<BgSession>,
}

/// history 组：标量 / Map / Set / 深拷贝、补收的历史字段、
/// 对手奥秘推断，另加来源账、奥秘触发次数、备牌区、Q8 已发射星舰，以及
/// 塔雅计次 / 动物伙伴升级记录。
#[derive(Debug, Clone, Default)]
pub struct ReconnectHistory {
    pub state: SessionHistory,
    pub replay: ReconnectReplayHistory,
    /// 对手侧挂账离库位（与 `opp_deck` / `opp_deck_debited` 同生命周期，无绑定我方牌表时也无条件持久恢复，R17.8-04）。
    pub opp_pending_deck_exit: IndexSet<i64>,
}

/// 活动实体的历史基线，只有快照重放命中的实体才恢复到活动集合。
#[derive(Debug, Clone, Default)]
pub struct ReconnectReplayHistory {
    pub opp_hand: IndexMap<i64, super::session::OppHandRec>,
    pub my_hand_gained: IndexMap<i64, super::session::HandGained>,
    // ── 对手奥秘的推断历史（不整表还原、走合成重放逐张命中）──
    /// 在场对手奥秘 → 已累积的自动排除集。排除是「我做了动作而奥秘没触发」的推断，不是日志里的
    /// 实体状态，全量实体快照重建不出来；恢复时放进 `reconnect_board_replay`，只给重放命中的实体
    /// 回填（断线期间离场的奥秘不留幽灵）。
    pub active_secrets: IndexMap<i64, IndexSet<String>>,
    /// 对手奥秘的来源（竞技场里决定候选池放宽到狂野；隐藏奥秘的 FULL_ENTITY 带不带 CREATOR 未证）。
    pub secret_creators: IndexMap<i64, String>,
    pub(super) secret_hand_origins: IndexMap<i64, super::session::SecretHandOrigin>,
    /// 身份已知的对手奥秘（被偷的我方奥秘等；快照里对手奥秘一律隐藏身份）。
    pub opp_known_secrets: IndexMap<i64, String>,
    /// 活跃对手奥秘已公开的 CLASS，快照不一定再次携带该标签。
    pub secret_classes: IndexMap<i64, String>,
}

/// oracle 组。
#[derive(Debug, Clone, Default)]
pub struct ReconnectOracle {
    pub played: PerSide<IndexMap<String, i64>>,

    pub counter_seen: PerSide<IndexSet<String>>,
    pub play_timeline: super::model::PlayTimeline,
    pub held_spell_casts: IndexMap<i64, super::session::HeldSpellCasts>,
    pub fizzle_snapshot: Option<Vec<String>>,
    pub last_battlecry_card_id: Option<String>,
    pub opp_last_battlecry_card_id: Option<String>,
    /// 我方调度记录：离场后重连 / 崩溃重连的同一局，战绩照样带起手
    pub mulligan_capture: super::mulligan::MulliganCapture,
}

/// deck 组。
#[derive(Debug, Clone, Default)]
pub struct ReconnectDeck {
    pub code: String,
    /// dbfId → 剩余张数。
    pub entries: IndexMap<i64, i64>,
    pub my_deck_count: i64,
    pub state: ReconnectDeckState,
}

/// deck 组里随卡组一起恢复的会话字段。
#[derive(Debug, Clone, Default)]
pub struct ReconnectDeckState {
    pub created: IndexMap<String, i64>,
    pub my_deck_origin: IndexMap<i64, String>,
    pub my_deck_debited: IndexSet<i64>,
    pub my_deck_generated: IndexSet<i64>,
    pub my_deck_transformed: IndexSet<i64>,
    pub pending_deck_exit: IndexMap<i64, super::session::PendingDeckExit>,
    /// 牌库实体的创建者：与 `created` / `my_deck_origin` 同一本账的逐张来源，
    /// 卡组组不恢复时它也不恢复（否则按 `my_deck_debited` 判在库会对不上）。
    pub my_deck_creator: IndexMap<i64, String>,
}

/// 采集 history 组。
#[must_use]
pub fn capture_reconnect_history(cs: &ConstructedSession) -> ReconnectHistory {
    ReconnectHistory {
        state: cs.history.clone(),
        replay: ReconnectReplayHistory {
            active_secrets: cs.active_secrets.clone(),
            my_hand_gained: cs.my_hand_gained.clone(),
            opp_hand: cs.opp_hand.clone(),
            opp_known_secrets: cs.opp_known_secrets.clone(),
            secret_creators: cs.secret_creators.clone(),
            secret_hand_origins: cs.secret_hand_origins.clone(),
            secret_classes: cs
                .secret_classes
                .iter()
                .filter(|(entity, _)| cs.active_secrets.contains_key(*entity))
                .map(|(entity, class)| (*entity, class.clone()))
                .collect(),
        },
        opp_pending_deck_exit: cs
            .pending_deck_exit
            .iter()
            .filter_map(|(&eid, p)| p.opp.then_some(eid))
            .collect(),
    }
}

/// 恢复 history 组（无条件）；对手手牌 / 我方「获得」与对手奥秘三张不整表还原，放进重放基线。
pub fn restore_reconnect_history(cs: &mut ConstructedSession, h: &ReconnectHistory) {
    cs.history = h.state.clone();
    for &eid in &h.opp_pending_deck_exit {
        cs.pending_deck_exit.entry(eid).or_default().opp = true;
    }
    for batch in cs.history.beatrix_batches.values_mut() {
        batch.lose_live_positions();
    }
    cs.history.clear_repackaged_live_facts();
    // R17.9-02：离场/崩溃重连跨越历史缺口，清空 Kingslayers 洗入目标防误标无关暗手牌。
    cs.history.opp_known_shuffled_targets.clear();
    for record in cs.history.hand_discoveries.values_mut() {
        record.cards.retain(|_, card| card.card_id.is_some());
    }
    cs.reconnect_board_replay.void_cards = std::mem::take(&mut cs.history.void_cards);
    // 恢复的牌库来自断线前卡库，重新查询时不能沿用旧的卡号缓存。
    cs.history.opp_deck.invalidate_lookup();
    cs.reconnect_opp_hand_replay = h.replay.opp_hand.clone();
    cs.reconnect_my_hand_gained_replay = h.replay.my_hand_gained.clone();
    cs.reconnect_board_replay.secrets = h.replay.active_secrets.clone();
    cs.reconnect_board_replay.secret_creators = h.replay.secret_creators.clone();
    cs.reconnect_board_replay.secret_hand_origins = h.replay.secret_hand_origins.clone();
    cs.reconnect_board_replay.opp_known_secrets = h.replay.opp_known_secrets.clone();
    cs.reconnect_board_replay.secret_classes = h.replay.secret_classes.clone();
}

/// 采集 oracle 组。
fn capture_oracle(cs: &ConstructedSession) -> ReconnectOracle {
    ReconnectOracle {
        played: cs.played.clone(),
        counter_seen: cs.counter_seen.clone(),
        play_timeline: cs.play_timeline.clone(),
        held_spell_casts: cs.held_spell_casts.clone(),
        fizzle_snapshot: cs.fizzle_snapshot.clone(),
        last_battlecry_card_id: cs.last_battlecry_card_id.clone(),
        opp_last_battlecry_card_id: cs.opp_last_battlecry_card_id.clone(),
        mulligan_capture: cs.mulligan_capture.clone(),
    }
}

/// 采集 deck 组里的会话字段。
fn capture_deck_state(cs: &ConstructedSession) -> ReconnectDeckState {
    ReconnectDeckState {
        created: cs.created.clone(),
        my_deck_origin: cs.my_deck_origin.clone(),
        my_deck_debited: cs.my_deck_debited.clone(),
        my_deck_generated: cs.my_deck_generated.clone(),
        my_deck_transformed: cs.my_deck_transformed.clone(),
        pending_deck_exit: cs.pending_deck_exit.clone(),
        my_deck_creator: cs.my_deck_creator.clone(),
    }
}

/// 采集整份重连快照；本局身份与战棋会话由 Tracker 事后补填。
#[must_use]
pub fn capture_reconnect_snapshot(
    cs: &ConstructedSession,
    wall: i64,
    active_code: Option<&str>,
    deck_remaining: &IndexMap<i64, i64>,
) -> ReconnectSnapshot {
    ReconnectSnapshot {
        stamp: ReconnectStamp { wall },
        meta: cs.meta.clone(),
        deck_model_tainted: cs.deck_model_tainted,
        history: capture_reconnect_history(cs),
        oracle: capture_oracle(cs),
        held_in_hand: cs
            .held_spell_casts
            .keys()
            .copied()
            .filter(|eid| cs.my_hand.contains_key(eid))
            .collect(),
        deck: active_code.map(|code| ReconnectDeck {
            code: code.to_string(),
            entries: deck_remaining.clone(),
            my_deck_count: cs.counts.deck.mine,
            state: capture_deck_state(cs),
        }),
        // 以下三项由 Tracker 在 capture 之后补填（它们不在 ConstructedSession 上）
        match_source_key: None,
        game_start_log_ts: None,
        game_start_wall: 0,
        my_turn: cs.game.my_turn,
        my_hand_entities: cs.my_hand.clone(),
        // 战棋会话不在 ConstructedSession 上，由 Tracker 补填
        bg: None,
    }
}

/// 恢复整份重连快照。
///
/// 返回卡组组是否命中：命中时给出 `(dbfId → remaining, myDeckCount)`，
/// 由调用方写回 `DeckIndex`。
pub fn restore_reconnect_snapshot(
    cs: &mut ConstructedSession,
    snapshot: &ReconnectSnapshot,
    active_code: Option<&str>,
) -> Option<(IndexMap<i64, i64>, i64)> {
    cs.meta.clone_from(&snapshot.meta);
    cs.deck_model_tainted.opp = snapshot.deck_model_tainted.opp;
    cs.deck_model_tainted.mine = snapshot.deck_model_tainted.mine;
    let mut deck_restore = None;
    if let Some(deck) = &snapshot.deck {
        if active_code == Some(deck.code.as_str()) {
            deck_restore = Some((deck.entries.clone(), deck.my_deck_count));
            cs.created = deck.state.created.clone();
            cs.my_deck_origin = deck.state.my_deck_origin.clone();
            cs.my_deck_debited = deck.state.my_deck_debited.clone();
            cs.my_deck_generated = deck.state.my_deck_generated.clone();
            cs.my_deck_transformed = deck.state.my_deck_transformed.clone();
            for (&eid, p) in &deck.state.pending_deck_exit {
                if p.mine || p.opp_to_me_placeholders > 0 || p.mine_origin_saved || p.started_on_opp
                {
                    let entry = cs.pending_deck_exit.entry(eid).or_default();
                    if p.mine {
                        entry.mine = true;
                    }
                    entry.opp_to_me_placeholders = p.opp_to_me_placeholders;
                    entry.mine_origin_saved = p.mine_origin_saved;
                    entry.mine_origin = p.mine_origin;
                    entry.started_on_opp = p.started_on_opp;
                }
            }
            cs.my_deck_creator = deck.state.my_deck_creator.clone();
            // 牌库扣账与卡组条目一起回来了：断线期间的抽牌才能按手牌基线补扣
            cs.reconnect_board_replay.hand_baseline = Some(snapshot.my_hand_entities.clone());
        }
    }
    cs.played.mine = snapshot.oracle.played.mine.clone();
    cs.played.opp = snapshot.oracle.played.opp.clone();
    cs.counter_seen.mine = snapshot.oracle.counter_seen.mine.clone();
    cs.counter_seen.opp = snapshot.oracle.counter_seen.opp.clone();
    cs.play_timeline = snapshot.oracle.play_timeline.clone();
    cs.held_spell_casts = snapshot.oracle.held_spell_casts.clone();
    cs.fizzle_snapshot = snapshot.oracle.fizzle_snapshot.clone();
    cs.last_battlecry_card_id = snapshot.oracle.last_battlecry_card_id.clone();
    cs.opp_last_battlecry_card_id = snapshot.oracle.opp_last_battlecry_card_id.clone();
    // 调度早已结束：恢复后冻结，重连重打的快照写不进起手
    cs.mulligan_capture = snapshot.oracle.mulligan_capture.clone();
    cs.mulligan_capture.freeze();
    cs.reconnect_held_replay = snapshot.held_in_hand.clone();
    // 调用方已先 `cs.game = empty_game(true)`：只回填回合归属，回合号等其余字段由
    // 快照重放的 TURN / CURRENT_PLAYER 重建
    cs.game.my_turn = snapshot.my_turn;
    restore_reconnect_history(cs, &snapshot.history);
    deck_restore
}

/// 日志断点要带过重启的本局身份：战绩来源键与开局时刻。
///
/// 客户端内重连在同一局重打 `CREATE_GAME`，断点的恢复起点可能正落在这一行；重启后的新进程没有
/// 断线前的内存状态，按重打行的时刻会算出另一个来源键。宿主把这份身份写进断点，回放前经
/// [`Tracker::seed_reconnect_identity`] 交回，走与「离场后重连」同一条继承路径。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct GameIdentity {
    pub match_source_key: Option<String>,
    pub game_start_log_ts: Option<i64>,
    pub game_start_wall: i64,
    pub meta: GameMeta,
}

impl Tracker {
    /// 本局身份：在局内取当前局；断线离场后取重连快照里存的那一份；都没有为 `None`。
    #[must_use]
    pub fn game_identity(&self) -> Option<GameIdentity> {
        if self.cs.game.in_game {
            return Some(GameIdentity {
                match_source_key: self.cs.match_source_key.clone(),
                game_start_log_ts: self.game_start_log_ts,
                game_start_wall: self.game_start_wall,
                meta: self.cs.meta.clone(),
            });
        }
        self.reconnect_snapshot.as_ref().map(|s| GameIdentity {
            match_source_key: s.match_source_key.clone(),
            game_start_log_ts: s.game_start_log_ts,
            game_start_wall: s.game_start_wall,
            meta: s.meta.clone(),
        })
    }

    /// 日志断点从同一局重打的 `CREATE_GAME` 起回放之前调用：种一份只含身份、印记为此刻的
    /// 重连快照。回放出的重连开局（解析器按 STEP 标 `reconnect`，Tracker 此时不在局内）按「离场后重连」
    /// 消费它，沿用断线前的来源键与开局时刻；回放起点若是真实开局，`on_game_start` 照常把它作废。
    ///
    /// 快照的历史组与卡组组都是空的：回放起点之前的历史本来不可知。消费它与客户端内重连同口径——
    /// 施法 / 来源历史标为不完整，调度记录冻结（重打的快照不是起手）。
    pub fn seed_reconnect_identity(&mut self, identity: GameIdentity) {
        self.reconnect_snapshot = Some(ReconnectSnapshot {
            stamp: ReconnectStamp {
                wall: self.now_ms(),
            },
            match_source_key: identity.match_source_key,
            game_start_log_ts: identity.game_start_log_ts,
            game_start_wall: identity.game_start_wall,
            meta: identity.meta,
            ..ReconnectSnapshot::default()
        });
    }
}

#[cfg(test)]
mod tests {
    use super::{
        capture_reconnect_snapshot, reconnect_snapshot_usable, restore_reconnect_snapshot,
        ReconnectHistory, ReconnectStamp, SessionHistory, RECONNECT_SNAPSHOT_TTL_MS,
    };
    use crate::events::PowerEvent;
    use crate::tracker::session::ConstructedSession;
    use indexmap::IndexMap;

    /// 调度记录跟着重连快照走（离场后重连 / 崩溃重连的同一局战绩照样带起手），
    /// 恢复后冻结——重连重打的快照写不进起手。
    #[test]
    fn mulligan_capture_survives_reconnect_snapshot() {
        use crate::test_support::scenario::{dealt, effect_parser, lines};
        // 开局发牌期：我方牌库 20 / 21 / 22 / 30 已知，前三张发进手牌（DECK→HAND，setup_phase）。
        let mut p = effect_parser();
        let opening = lines(
            &mut p,
            &format!(
                "{}@20 z=HAND\n@21 z=HAND\n@22 z=HAND",
                dealt("20:A:1:DECK 21:B:1:DECK 22:C:1:DECK 30:D:1:DECK")
            ),
        );
        let mut cs = ConstructedSession::default();
        for ev in &opening {
            cs.mulligan_capture.on_event(ev, 1);
        }
        let before = cs.mulligan_capture.hands();
        assert!(before.is_some(), "用例前提：有起手");
        let snap = capture_reconnect_snapshot(&cs, 0, None, &IndexMap::new());

        let mut fresh = ConstructedSession::default();
        let _ = restore_reconnect_snapshot(&mut fresh, &snap, None);
        assert_eq!(fresh.mulligan_capture.hands(), before);
        assert!(fresh.mulligan_capture.is_frozen());
        for ev in &lines(&mut p, "@30 z=HAND") {
            fresh.mulligan_capture.on_event(ev, 1);
        }
        assert_eq!(fresh.mulligan_capture.hands(), before, "恢复后不再收");
    }

    /// 护栏：`ConstructedSession` 与内嵌 `SessionHistory` 的每个字段都必须在这里归类。
    ///
    /// 穷尽解构不使用 `..`，新增字段必须明确是否保存。直接恢复的历史放入 `SessionHistory`，
    /// 活动实体基线由 `ReconnectReplayHistory` 按重放命中恢复；oracle、牌组与顶层身份分别
    /// 保持各自的采集和恢复策略。修改分类时同步对应的 capture / restore。
    #[test]
    fn every_session_field_is_classified_for_reconnect() {
        let cs = ConstructedSession::default();
        let ConstructedSession {
            // 直接恢复的历史由独立结构逐字段分类。
            history: _,
            // 不保存：重连的全量实体快照会把实体 / 玩家标签与区位重放一遍，由它重建。
            my_player_id: _,
            entity_pos: _,
            my_hand: _,
            pending_hand_exits: _,
            // A fresh options packet is required after reconnect.
            spell_target_options: _,
            spell_target_branches: _,
            // 断线重连后，先前手牌中的动态选项需要重新观测才能恢复。
            uluu_choices: _,
            entity_keywords: _,
            partial_keywords: _,
            heroes: _,
            hero_classes: _,
            current_pool_heroes: _,
            active_faction_heroes: _,
            counts: _,
            game: _,
            // 赛制和版本由 DebugPrintGame 补发，离场后需先恢复同局的已知值。
            meta: _,
            name: _,
            overload_owed: _,
            overload_locked: _,
            forged_entities: _,
            coin_entities: _,
            aya_choices: _,
            opp_aya_replacement: _,
            displayed_hand_creators: _,
            turns_in_hand: _,
            followup_discover_enchants: _,
            ench_parent: _,
            ench_cards: _,
            opp_hand_cost_delta: _,
            opp_dark_gifts: _,
            stitched_spells: _,
            saddle_up_hosts: _,
            secret_zone_owners: _,
            hidden_secret_plays: _,
            pending_uldir_plays: _,
            generated_hand_cost_enchants: _,
            opp_hand_cost_unknown: _,
            player_names: _,
            overload_this_game: _,
            corpses: _,
            corpses_spent: _,
            excavate_tier: _,
            max_excavate_tier: _,
            max_resources: _,
            hero_power_used: _,
            jade_golem: _,
            invoke_count: _,
            cthun_atk_buff: _,
            cthun_hp_buff: _,
            cthun_eye: _,
            cthun_body: _,
            cthun_maw: _,
            cthun_heart: _,
            script_data_num1: _,
            lightbug_bottles: _,
            yshaarj_remaining: _,
            script_data_num2: _,
            script_data_invalid: _,
            abyssal_curse_latest: _,
            deathwing_discounts: _,
            golakka_buff: _,
            kiljaeden_buff: _,
            counter_enchants: _,
            has_been_reborn: _,
            nightmare_bonus: _,
            script_data_num6: _,
            specimen_jar_contents: _,
            parent_card: _,
            launchpad: _,
            launchpad_owner: _,
            protoss_discounts: _,
            ashalon_adapts: _,
            linked_dbf: _,
            linked_entity: _,
            setaside_identity: _,
            shattered: _,
            alt_text: _,
            imbue: _,
            starship_discount: _,
            titan_used1: _,
            titan_used2: _,
            titan_used3: _,
            titan_used4: _,
            hero_vitals: _,
            hero_entity_id: _,
            hero_power_entity: _,
            hero_power_cards: _,
            minions_in_play: _,
            board_positions: _,
            unknown_type_in_play: _,
            board: _,
            mana: _,
            mana_used: _,
            hand_limits: _,
            temp_mana: _,
            hero_atk: _,
            spell_power: _,
            temporary_spell_power: _,
            spell_power_double: _,
            leyline_effect_increase: _,
            weapon_atk: _,
            effect_damage_unlisted: _,
            entity_cost: _,
            entity_alternate_cost: _,
            my_hand_payment: _,
            nagaling_spells: _,
            hand_temporary: _,
            hand_powered_up: _,
            player_generation_effects: _,
            hand_attack: _,
            hand_health: _,
            hand_durability: _,
            hand_immolate: _,
            held_school_spells: _,
            school_holders_at_play: _,
            my_secret_cards: _,
            grave_entity_cards: _,
            fatigue: _,
            effects: _,
            godfrey_queues: _,
            quest_tag_cache: _,
            secret_classes: _,
            secret_locked: _,
            herald: _,
            amount_healed: _,
            last_healing_turn: _,
            last_spell_damage_turn: _,
            healing_deals_damage: _,
            leyline_trigger: _,
            asteroid_damage: _,
            extra_animal_companion: _,
            cthun_abilities: _,
            assembled: _,
            elise_location_parts: _,
            hidden_script_data: _,
            spawn_time_count: _,
            hodir_enchants: _,
            anachronos_banished: _,
            runi_stored_cards: _,
            hero_last_hp: _,
            // 不保存：流水线与会话基础设施（来源键由 Tracker 另存进快照）。
            pending: _,
            local_heuristic: _,
            local_heuristic_conflict: _,
            recent_discovers: _,
            first_corrupted_offers: _,
            map_offers: _,
            match_source_key: _,
            pending_non_spell_plays: _,
            pending_secret_elims: _,
            last_opp_secret_response: _,
            pending_end_mana_secret: _,
            pending_owner_turn_start: _,
            in_turn_start_window: _,
            discover: _,
            pending_overflowed: _,
            whispers_deck_known_writes: _,
            // 仅匹配当前卡组代码时恢复。
            created: _,
            pending_deck_exit: _,
            my_deck_origin: _,
            my_deck_debited: _,
            my_deck_generated: _,
            my_deck_transformed: _,
            my_deck_creator: _,
            // 无条件恢复的观察与 oracle 历史。
            played: _,
            counter_seen: _,
            play_timeline: _,
            held_spell_casts: _,
            fizzle_snapshot: _,
            last_battlecry_card_id: _,
            opp_last_battlecry_card_id: _,
            top_deck_zero_cost: _,
            sandwich_minions: _,
            recent_setaside_minions: _,
            stored_hand_damage: _,
            recent_block_death_stats: _,
            stored_hand_stats: _,
            torch_pending_excess: _,
            mulligan_capture: _,
            // 快照顶层保存的双方模型状态。
            deck_model_tainted: _,
            // 活动实体仅在重放命中后恢复。
            opp_hand: _,
            my_hand_gained: _,
            active_secrets: _,
            secret_creators: _,
            secret_hand_origins: _,
            opp_known_secrets: _,
            // 恢复的落点（由快照写入，本身不被采集）。
            reconnect_held_replay: _,
            reconnect_opp_hand_replay: _,
            reconnect_my_hand_gained_replay: _,
            reconnect_board_replay: _,
            // 不保存：按回合滚动的临时量（重连落在某个回合中间，回合边界会重置它们）。
            cards_played_this_turn: _,
            my_counted_plays: _,
            cards_drawn_this_turn: _,
            spells_this_turn: _,
            spells_last_turn: _,
            elementals_this_turn: _,
            elementals_last_turn: _,
            elemental_cards_this_turn: _,
            elemental_cards_last_turn: _,
            extra_turn_candidate: _,
            current_player_at_turn: _,
            minions_died_this_turn: _,
            reported_turn_deaths: _,
            turn_start_wall: _,
            turn_played: _,
            turn_drawn: _,
            turn_graved: _,
            combo_this_turn: _,
            combo_unknown_this_turn: _,
            hero_hits_this_turn: _,
            spell_damage_this_turn: _,
            hero_damage_taken_this_turn: _,
            first_battlecry_this_turn: _,
            nature_spells_this_turn: _,
            // 不保存：按实体 / 按块的去重表（对应的打出、洗入、奥秘触发已记进上面的历史账）。
            shuffle_blocks: _,
            two_mana_blocks: _,
            two_mana_payers: _,
            two_mana_last_card: _,
            two_mana_payment_order: _,
            one_mana_blocks: _,
            one_mana_payers: _,
            one_mana_payment_order: _,
            play_seq: _,
            secret_trigger_blocks: _,
            countered: _,
            // 不保存：只活在变异体自己那个 PLAY 块里的待定复制（块尾就消费掉）。
            mutant_copies: _,
            hogdriver_draws: _,
            revealed_tourists: _,
            entity_cardtext_entities: _,
            last_affected_by: _,
            discarded_entities: _,
            created_by_entity: _,
            entity_creator_id: _,
            entity_copied_from: _,
            pending_board_copies: _,
            fins_copies: _,
            cheese_upgrades: _,
            // 断线期间组合牌可能移区或变形，快照后需重新取证。
            murozond_members: _,
            shuffled_hand_products: _,
            // 不保存：重连 / 中途接入所在的回合看不全，重连时置为未知。
            opp_hero_damaged_on_my_turn: _,
            unobserved_turn: _,
            // 断线期间的变形与被偷未完整观测，重连后只累计重连后确定观测到的条目。
            my_transformed: _,
            my_stolen: _,
            opp_transformed: _,
            opp_stolen: _,
            // 场攻实时状态与临时星灵附魔由重连全量实体快照重放重建。
            protoss_temp_discounts: _,
            hero_frozen: _,
            hero_windfury: _,
            hero_attacks_this_turn: _,
            hero_extra_attacks_this_turn: _,
            hero_cannot_attack_heroes: _,
            weapon_cannot_attack_heroes: _,
            recruit_atk_buff: _,
            recruit_hp_buff: _,
            companion_hidden_entity: _,
            deck_exit_pending: _,
        } = &cs;
        let SessionHistory {
            kazakus_trials: _,
            archaedas_hammer_spells: _,
            origin_history: _,
            hogger_copies: _,
            beatrix_batches: _,
            repackaged_boxes: _,
            released_repackaged_minions: _,
            mugzee_opening_powers: _,
            opp_beatrix_selection: _,
            play_timeline_truncated: _,
            opp_premium: _,
            opp_last_play: _,
            opp_play_pools: _,
            my_amalgam_plays: _,
            opp_dark_gift_births: _,
            opp_deck_generation_births: _,
            opp_drawn_spell_copies: _,
            opp_shuffled_spell_casts: _,
            imp_formants: _,
            received_trigger_gifts: _,
            opp_play_products: _,
            hand_discoveries: _,
            pillar_hands: _,
            shaladrassil_dreams: _,
            opp_shuffle_choices: _,
            relic_casts: _,
            relic_improvements: _,
            demonic_finale_targets: _,
            opp_footsteps_choices: _,
            opp_later_summons: _,
            replicating_spore_summons: _,
            cthun_triggers: _,
            ectoplasm_births: _,
            informant_outcomes: _,
            observed_assemble_donors: _,
            opp_summoned: _,
            deck_positions: _,
            deck_ends: _,
            opp_deck: _,
            opp_deck_imported: _,
            mulligan_count: _,
            opening_coin_play: _,
            sideboard_offers: _,
            sideboard_taken: _,
            opp_deck_origin: _,
            entity_drawers: _,
            void_cards: _,
            opp_deck_debited: _,
            my_unresolved_draws: _,
            opp_deck_generated: _,
            opp_hidden_transformed: _,
            deck_known: _,
            my_hidden_non_top_exits: _,
            opp_hidden_non_top_exits: _,
            deck_dredged: _,
            opp_anonymous_dredged_top: _,
            deck_removed_to_setaside: _,
            opp_known_shuffled_targets: _,
            old_god_cost_reduction: _,
            old_god_cost_reads: _,
            secret_manual_excluded: _,
            stolen_hand: _,
            opp_hand_buffs: _,
            opp_hand_buff_sources: _,
            my_hand_enter_turn: _,
            dragons_played: _,
            class_played: _,
            hero_attacks: _,
            friendly_attacks: _,
            damage_on_turn: _,
            damage_on_turn_hits: _,
            shuffled: _,
            locations_used: _,
            my_discovers: _,
            elemental_streak: _,
            dragons_summoned: _,
            pirates_summoned: _,
            beasts_summoned: _,
            treants: _,
            treant_cards: _,
            earthen_golems: _,
            watch_posts_summoned: _,
            watch_post_cards: _,
            spell_mana: _,
            deathrattle_summons: _,
            minion_mana: _,
            not_in_deck_played: _,
            two_mana: _,
            my_hand_creator: _,
            conflux_latest_summon: _,
            conflux_hand_guess: _,
            starships_launched: _,
            deck_burned_by: _,
            scythe_consumed: _,
            discarded_by_entity: _,
            excavator_removed: _,
            excavated_twice: _,
            companion_upgrades: _,
            once_per_game: _,
            secret_triggers: _,
            grave: _,
            death_seq: _,
            minions_died: _,
            spell_schools: _,
            cards_drawn: _,
            think_ms: _,
            faceless_enigma: _,
            countered_played: _,
            unconfirmed_spells: _,
            pending_spell_casts: _,
            opp_prepared: _,
            kindred: _,
            hero_power_damage: _,
            totems_summoned: _,
            totem_cards: _,
            weapons_equipped: _,
            weapon_cards: _,
            plagues_shuffled: _,
            plague_cards: _,
            holy_spell_mana: _,
            one_mana: _,
            one_mana_cards: _,
            hero_life_changes_on_turn: _,
            non_class_added_to_hand: _,
            bashana_mana_used: _,
            bashana_treants_cast: _,
            bashana_batches: _,
            bashana_treant_parent: _,
            void_soul_triggers: _,
            opp_starter_off_blood_played: _,
            big_spells_cast: _,
            big_spell_cards: _,
            bonelord_trigger_turn: _,
            ceaseless_extra_destroyed: _,
            shuffled_cards: _,
            locations_used_cards: _,
            opp_discovers: _,
            dragons_summoned_cards: _,
            pirates_summoned_cards: _,
            beasts_summoned_cards: _,
            deathrattle_summon_cards: _,
            not_in_deck_cards: _,
            two_mana_cards: _,
            global_card_effects: _,
            godfrey_burned_pool: _,
            godfrey_resolved_cards: _,
        } = &cs.history;
        let snapshot = super::capture_reconnect_history(&cs);
        let ReconnectHistory {
            state: _,
            replay: _,
            opp_pending_deck_exit: _,
        } = &snapshot;
        let super::ReconnectReplayHistory {
            active_secrets: _,
            my_hand_gained: _,
            opp_hand: _,
            opp_known_secrets: _,
            secret_creators: _,
            secret_hand_origins: _,
            secret_classes: _,
        } = &snapshot.replay;
    }

    /// 补收的字段真的随快照往返（离场后重连 / 崩溃重连的合成局）。
    #[test]
    fn batch1_history_fields_survive_reconnect_snapshot() {
        use crate::tracker::session::{FacelessEnigmaRec, HandEnterTurn};
        let mut cs = ConstructedSession::default();
        cs.history.my_hand_enter_turn.insert(
            20,
            HandEnterTurn {
                turn: 1,
                from_mulligan: true,
            },
        );
        cs.history.countered_played.mine.insert("FB".into(), 1);
        cs.history.countered_played.opp.insert("FROST".into(), 2);
        cs.history
            .kindred
            .mine
            .races_last_turn
            .insert("BEAST".into());
        cs.history
            .kindred
            .opp
            .schools_this_turn
            .insert("FIRE".into());
        cs.history.opp_prepared.insert(33, 4);
        cs.history.faceless_enigma.insert(
            5,
            FacelessEnigmaRec {
                offer: vec!["A".into(), "B".into()],
                mine: Some("A".into()),
                opp_secrets: vec![44],
            },
        );
        cs.history.my_unresolved_draws.insert(21, "NEW_1".into());
        cs.history.play_timeline_truncated = true;
        cs.history.think_ms.mine = 12_000;
        cs.history.think_ms.opp = 34_000;
        cs.history.watch_posts_summoned.mine = 3;
        cs.history.watch_posts_summoned.opp = 2;
        cs.history.two_mana.mine = 4;
        cs.history.two_mana.opp = 1;
        let snap = capture_reconnect_snapshot(&cs, 0, None, &IndexMap::new());

        let mut fresh = ConstructedSession::default();
        let _ = restore_reconnect_snapshot(&mut fresh, &snap, None);
        assert_eq!(
            fresh.history.my_hand_enter_turn,
            cs.history.my_hand_enter_turn
        );
        assert_eq!(
            fresh.history.countered_played.mine,
            cs.history.countered_played.mine
        );
        assert_eq!(
            fresh.history.countered_played.opp,
            cs.history.countered_played.opp
        );
        assert_eq!(fresh.history.kindred.mine, cs.history.kindred.mine);
        assert_eq!(fresh.history.kindred.opp, cs.history.kindred.opp);
        assert_eq!(fresh.history.opp_prepared, cs.history.opp_prepared);
        assert_eq!(fresh.history.faceless_enigma, cs.history.faceless_enigma);
        assert_eq!(
            fresh.history.my_unresolved_draws,
            cs.history.my_unresolved_draws
        );
        assert!(fresh.history.play_timeline_truncated);
        assert_eq!(
            (fresh.history.think_ms.mine, fresh.history.think_ms.opp),
            (12_000, 34_000)
        );
        assert_eq!(fresh.history.watch_posts_summoned.mine, 3);
        assert_eq!(fresh.history.watch_posts_summoned.opp, 2);
        assert_eq!(
            (fresh.history.two_mana.mine, fresh.history.two_mana.opp),
            (4, 1)
        );
    }

    /// 圣母给对手手牌的费用修正不进重连快照——快照里没有这个键，恢复出来的会话里它是空的。
    /// 带回也没人能读：重放到对手手里的牌记成「修正未知」、读点回 `None`（`tests/r12_mother.rs` 的重连 /
    /// 中途接入用例），重放到别的区的条目随区移动清掉；缺口之后由新的圣母块重新累加。
    #[test]
    fn mother_hand_cost_delta_is_not_carried_by_the_reconnect_snapshot() {
        let mut cs = ConstructedSession::default();
        cs.opp_hand_cost_delta.insert(32, -5);
        cs.opp_hand_cost_delta.insert(31, -4);
        let snap = capture_reconnect_snapshot(&cs, 0, None, &IndexMap::new());
        assert!(
            !format!("{:?}", snap.history).contains("opp_hand_cost_delta"),
            "快照的 history 组里不再有圣母费用修正这个键"
        );

        let mut fresh = ConstructedSession::default();
        let _ = restore_reconnect_snapshot(&mut fresh, &snap, None);
        assert!(
            fresh.opp_hand_cost_delta.is_empty(),
            "恢复后不带缺口前的修正：{:?}",
            fresh.opp_hand_cost_delta
        );
    }

    /// 来源账、奥秘触发次数、备牌区、未确认与待定施法随快照往返。待定施法的
    /// 打出观测在采集时脱钩：恢复的是断线那一刻的结论，之后解析器再封口也不会改到快照里那一份。
    #[test]
    fn origin_triggers_sideboards_and_pending_casts_survive_reconnect_snapshot() {
        use crate::events::{PlayTarget, PlayTargetObservation};
        use crate::tracker::session::PendingSpellCast;
        let mut cs = ConstructedSession::default();
        cs.history.origin_history.begin_game();
        cs.history
            .secret_triggers
            .insert(40, IndexMap::from([("EX1_610".to_owned(), 2)]));
        cs.history.sideboard_offers.insert(70, (102_983, 60_123));
        cs.history.sideboard_taken.insert(71, (102_983, 60_124));
        cs.history
            .starships_launched
            .push(crate::tracker::session::StarshipLaunch {
                controller: 1,
                starship_id: "SC_999".into(),
                pieces: vec!["SC_999p".into()],
                has_unknown_piece: true,
            });
        let actor = |card: &str| crate::tracker::session::ActorCards {
            controller: 2,
            cards: vec![card.to_owned()],
        };
        cs.history.deck_burned_by.insert(60, actor("CHEAP_A"));
        cs.history.discarded_by_entity.insert(50, actor("HELD_A"));
        cs.history.excavator_removed.insert(70, actor("TOP_A"));
        cs.history
            .unconfirmed_spells
            .mine
            .insert("CS2_029".into(), 1);
        cs.history
            .unconfirmed_spells
            .opp
            .insert("EX1_277".into(), 2);
        let observation = PlayTargetObservation::pending(PlayTarget::NoTarget);
        cs.history.pending_spell_casts.push(PendingSpellCast {
            entity_id: 90,
            card_id: "CS2_029".into(),
            mine: true,
            turn: 5,
            mana: Some(4),
            effective_cost: 4,
            alt_paid: false,
            observed_payment: None,
            school: Some("FIRE".into()),
            from_bashana: false,
            bashana_parent: None,
            observation: observation.clone(),
        });
        let snap = capture_reconnect_snapshot(&cs, 0, None, &IndexMap::new());
        observation.seal(true);

        let mut fresh = ConstructedSession::default();
        let _ = restore_reconnect_snapshot(&mut fresh, &snap, None);
        assert_eq!(
            format!("{:?}", fresh.history.origin_history),
            format!("{:?}", cs.history.origin_history),
            "来源账连同「本局历史完整」一起恢复"
        );
        assert_ne!(
            format!("{:?}", fresh.history.origin_history),
            format!("{:?}", ConstructedSession::default().history.origin_history),
            "用例前提：开局后的来源账与缺省值可区分"
        );
        assert_eq!(fresh.history.secret_triggers, cs.history.secret_triggers);
        assert_eq!(fresh.history.sideboard_offers, cs.history.sideboard_offers);
        assert_eq!(fresh.history.sideboard_taken, cs.history.sideboard_taken);
        assert_eq!(
            fresh.history.starships_launched,
            cs.history.starships_launched
        );
        assert_eq!(fresh.history.deck_burned_by, cs.history.deck_burned_by);
        assert_eq!(
            fresh.history.discarded_by_entity,
            cs.history.discarded_by_entity
        );
        assert_eq!(
            fresh.history.excavator_removed,
            cs.history.excavator_removed
        );
        assert_eq!(
            fresh.history.unconfirmed_spells.mine,
            cs.history.unconfirmed_spells.mine
        );
        assert_eq!(
            fresh.history.unconfirmed_spells.opp,
            cs.history.unconfirmed_spells.opp
        );
        let [cast] = fresh.history.pending_spell_casts.as_slice() else {
            panic!(
                "待定施法应原样恢复一条：{:?}",
                fresh.history.pending_spell_casts
            );
        };
        assert_eq!(
            (
                cast.card_id.as_str(),
                cast.mine,
                cast.turn,
                cast.mana,
                cast.school.as_deref()
            ),
            ("CS2_029", true, 5, Some(4), Some("FIRE"))
        );
        assert_eq!(
            cast.observation.get(),
            None,
            "断线时尚未封口，恢复后仍未封口"
        );
        assert!(!cast.observation.countered(), "解析器后来的封口不写进快照");
        assert_eq!(observation.get(), Some(PlayTarget::NoTarget));
    }

    /// 日志断点从同一局重打的 `CREATE_GAME` 起回放时，种入的身份让回放出的重连开局沿用
    /// 断线前的来源键与开局时刻；不种时按重打行的时刻算出另一个键（重启后重复战绩的成因）。
    /// 回放起点是真实开局时种子作废，此后的重连开局不得误继承。
    #[test]
    fn seeded_identity_is_inherited_only_by_the_replayed_reconnect() {
        use super::GameIdentity;
        use crate::test_support::MapCardsDb;
        use crate::tracker::Tracker;
        const SESSION: &str = r"C:\Logs\Hearthstone_2026_11_06_20_00_00";
        let start = |reconnect: Option<bool>, at: &str| PowerEvent::GameStart {
            synthesized: None,
            reconnect,
            log_time: Some(at.to_owned()),
        };
        let tracker = || {
            let mut t = Tracker::new(Box::new(MapCardsDb::default()));
            t.reset_session(SESSION);
            t
        };
        let original =
            crate::tracker::match_::match_source_key_for_session(SESSION, "20:10:00.0000000");
        let identity = GameIdentity {
            match_source_key: original.clone(),
            game_start_log_ts: Some(1_000),
            game_start_wall: 2_000,
            ..GameIdentity::default()
        };

        let mut plain = tracker();
        plain.on_power(&start(Some(true), "20:30:00.0000000"));
        assert!(plain.cs.match_source_key.is_some());
        assert_ne!(
            plain.cs.match_source_key, original,
            "不种身份：重打行算出新键"
        );

        let mut seeded = tracker();
        assert_eq!(seeded.game_identity(), None, "开局前没有身份");
        seeded.seed_reconnect_identity(identity.clone());
        seeded.on_power(&start(Some(true), "20:30:00.0000000"));
        assert_eq!(seeded.game_identity(), Some(identity.clone()));
        assert!(seeded.reconnect_snapshot.is_none(), "种子已消费");
        assert!(seeded.cs.mulligan_capture.is_frozen(), "重打的快照不是起手");

        let mut real_start = tracker();
        real_start.seed_reconnect_identity(identity);
        real_start.on_power(&start(None, "20:40:00.0000000"));
        assert!(real_start.reconnect_snapshot.is_none(), "真实开局作废种子");
        let own = real_start.cs.match_source_key.clone();
        assert!(own.is_some() && own != original);
        assert_eq!(
            real_start.game_identity().map(|i| i.match_source_key),
            Some(own)
        );
    }

    /// 未来的时光流汇的两本账随 history 组无条件往返（召唤它的随从可能已离场，快照重放推不回来）。
    #[test]
    fn conflux_future_bindings_survive_reconnect_snapshot() {
        let mut cs = ConstructedSession::default();
        cs.history
            .conflux_latest_summon
            .insert(50, (7, "DRAGON_Y".into()));
        cs.history.conflux_hand_guess.insert(61, "DRAGON_X".into());
        cs.history.conflux_hand_guess.insert(63, "DRAGON_Y".into());
        let snap = capture_reconnect_snapshot(&cs, 0, None, &IndexMap::new());

        let mut fresh = ConstructedSession::default();
        let _ = restore_reconnect_snapshot(&mut fresh, &snap, None);
        assert_eq!(
            fresh.history.conflux_latest_summon,
            cs.history.conflux_latest_summon
        );
        assert_eq!(
            fresh.history.conflux_hand_guess,
            cs.history.conflux_hand_guess
        );
    }

    /// 牌库实体的创建者跟着卡组组走——卡组码一致才恢复；换了卡组不恢复
    /// （`created` / `my_deck_origin` 同样不恢复，逐张来源单独留下只会对不上账）。
    #[test]
    fn deck_creator_rides_with_the_deck_group() {
        let mut cs = ConstructedSession::default();
        cs.created.insert("P_3".into(), 1);
        cs.my_deck_origin.insert(16, "P_3".into());
        cs.my_deck_creator.insert(16, "ICC_215".into());
        let snap = capture_reconnect_snapshot(&cs, 0, Some("CODE"), &IndexMap::new());

        let mut same = ConstructedSession::default();
        let restored = restore_reconnect_snapshot(&mut same, &snap, Some("CODE"));
        assert!(restored.is_some(), "卡组码一致：卡组组命中");
        assert_eq!(same.my_deck_creator, cs.my_deck_creator);
        assert_eq!(same.created, cs.created);

        let mut other = ConstructedSession::default();
        let restored = restore_reconnect_snapshot(&mut other, &snap, Some("OTHER"));
        assert!(restored.is_none());
        assert!(
            other.my_deck_creator.is_empty(),
            "换了卡组：逐张来源随卡组组一起不恢复"
        );
    }

    #[test]
    fn snapshot_ttl_gate() {
        let stamp = ReconnectStamp { wall: 1000 };
        assert!(reconnect_snapshot_usable(
            Some(&stamp),
            1000 + RECONNECT_SNAPSHOT_TTL_MS,
            RECONNECT_SNAPSHOT_TTL_MS
        ));
        assert!(!reconnect_snapshot_usable(
            Some(&stamp),
            1001 + RECONNECT_SNAPSHOT_TTL_MS,
            RECONNECT_SNAPSHOT_TTL_MS
        ));
        assert!(!reconnect_snapshot_usable(
            None,
            0,
            RECONNECT_SNAPSHOT_TTL_MS
        ));
    }
}
