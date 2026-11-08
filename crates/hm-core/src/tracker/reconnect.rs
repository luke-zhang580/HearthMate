//! `archive/electron-ts:src/main/trackerReconnect.ts` 的机械翻译：一份重连快照 + 三张白名单。
//!
//! TS 侧用 `as const satisfies readonly (keyof ConstructedSession)[]` 三张键清单 +
//! 按清单循环拷贝；Rust 有结构体字段，直接**逐字段写出**即可，漏字段由
//! `#[derive(Default)]` 之外的显式构造与本文件的注释清单兜住。
//!
//! 三组的**恢复策略**不同（这才是分组的意义）：
//!
//! | 组 | 键 | 策略 |
//! | --- | --- | --- |
//! | history | 97 项：标量 47 / Map 8 / Set 5 / 深拷贝 10（TS `RECONNECT_HISTORY_*_KEYS` 四张表的后继；Map 里 2 项是未来的时光流汇的账，第十二轮 L4b）、IR-A-03 补收 14、对手奥秘推断 3（IR2-I2-04）、来源账 / 一次性账 / 奥秘触发次数 / 备牌区 10 | 合成局与离场后重连无条件恢复（其中 5 项走重放命中，见下） |
//! | oracle | `myPlayed` / `oppPlayed` / `playTimeline` / `heldSpellCasts` / `fizzleSnapshot` / `lastBattlecryCardId`（Rust 另加调度记录 `mulligan_capture`，WP-4B），共 7 项 | 无条件恢复 |
//! | deck | `created` / `myDeckOrigin` / `myDeckDebited` / `myDeckGenerated` / `pendingDeckExit`（Rust 另加牌库实体的创建者 `my_deck_creator`，IR-A2-06-r1），共 6 项 | 仅当 `activeCode` 与快照一致 |
//!
//! `oppHand` / `myHandGained` **不整表还原**（断线期间离手的牌不会再有 `from:'HAND'` 事件，
//! 整表还原会留幽灵条目）：改放 `reconnect_*_replay`，由合成重放逐张命中时恢复。
//! 对手奥秘的自动排除集 / 来源 / 已知身份（IR2-I2-04）同理：全量实体快照只能重建「对手有几个
//! 奥秘在场」，重建不了「哪些已被排除」，放进 `reconnect_board_replay`，重放命中的奥秘才回填。
//! 顶层另收：断线时是否轮到我方（`my_turn`，IR2-I2-01）、我方在手实体（`my_hand_entities`，
//! 断线期间抽牌的补扣基线，IR2-I2-02），以及 Tracker 补填的本局身份（来源键 / 开局时刻，B1-03）。
//! 日志断点从同一局重打的 `CREATE_GAME` 起回放时，宿主经 [`Tracker::seed_reconnect_identity`]
//! 种一份只含身份的快照，让重启后的回放沿用断线前的来源键（WCH-01）。
//!
//! **新增 `ConstructedSession` 字段必须同步本文件**（IR-A-03）：测试
//! `tests::every_session_field_is_classified_for_reconnect` 对 `ConstructedSession` 做穷尽解构，
//! 新字段不在那里归类（进快照的哪一组 / 为什么不进）就编不过。批 1 新增的入手回合、
//! 被反制账、延系、预备、无面谜团、未解析抽牌账就是因为没有这道闸漏收的。
//!
//! 反过来，**重连后读点读不到的状态不进快照**（U-5：读不到的状态不存）。纯净圣母给对手手牌的费用修正
//! （`ConstructedSession::opp_hand_cost_delta`，第十二轮 L5a）曾按实体整表带回，但快照重放到对手手里的牌
//! 一律记成「修正未知」、读点回 `None`，重放到别的区的条目随区移动清掉——带回的值没有任何读点能读到
//! （H-165），已从 history 组删去；缺口之后的修正由新的圣母 POWER 块重新累加。

use indexmap::{IndexMap, IndexSet};

use super::session::{BgSession, ConstructedSession};
use super::Tracker;

/// 重连快照的时间印记（T-03）。TS 还随手存了会话键 `logSessionKey`，但从没有读点（有效期只看墙钟），不收。
/// 快照有意跨日志会话使用（崩溃重连会换会话键，`reset_session` 先存快照再换键），不要加会话键检查。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ReconnectStamp {
    pub wall: i64,
}

/// 崩溃→重启→重连整个流程通常 1–3 分钟；超过此窗口的快照视为陈旧。
pub const RECONNECT_SNAPSHOT_TTL_MS: i64 = 15 * 60 * 1000;

/// TS `reconnectSnapshotUsable`。
#[must_use]
pub fn reconnect_snapshot_usable(stamp: Option<&ReconnectStamp>, now: i64, ttl_ms: i64) -> bool {
    stamp.is_some_and(|s| now - s.wall <= ttl_ms)
}

/// 一份重连快照 = 一次深拷贝 + 三张白名单（TS `ReconnectSnapshot`）。
#[derive(Debug, Clone, Default)]
pub struct ReconnectSnapshot {
    pub stamp: ReconnectStamp,
    /// 断线前对手牌库模型已被变形污染：合成局必须继承。
    pub opp_deck_model_tainted: bool,
    /// 我方同上（B2-16）。
    pub my_deck_model_tainted: bool,
    pub history: ReconnectHistory,
    pub oracle: ReconnectOracle,
    /// 断线时仍在手的 held oracle 实体。
    pub held_in_hand: IndexSet<i64>,
    /// 我方卡组快照；无 `activeCode` 时为 `None`。
    pub deck: Option<ReconnectDeck>,
    /// 断线前这一局的战绩来源键（`cs.match_source_key`）。只在「离场后重连」（B1-03）时沿用：
    /// 同一局重打的 CREATE_GAME 行时刻不同，重算会得到另一个键。
    pub match_source_key: Option<String>,
    /// 断线前这一局的开局日志时刻（同上，时长按整局算）。
    pub game_start_log_ts: Option<i64>,
    /// 断线前这一局的开局墙钟（`GameVM.matchStartedAt` 的兜底）。
    pub game_start_wall: i64,
    /// 断线时是否轮到我方（`cs.game.my_turn`，IR2-I2-01）。`game` 整体由全量实体快照重建，唯独
    /// 这一位不能：快照重放的 `CURRENT_PLAYER` 只会把「当前玩家」再报一遍，清场后的 `my_turn = false`
    /// 会把它当成一次回合翻转，把刚恢复的对手元素连击 / 延系「上回合」滚掉。
    pub my_turn: bool,
    /// 断线时我方在手的实体与已知身份（IR2-I2-02）。手牌本身由快照重放重建；这份基线
    /// 只用来认出「断线期间从牌库抽到」的牌（重放成 `CREATED→HAND`，牌库侧的扣账等不到），
    /// 且只在卡组组命中时启用（否则牌库扣账本来就对不上）。
    pub my_hand_entities: IndexMap<i64, String>,
    /// 断线前的整份战棋会话（IR2-I-03；只在战棋局由 Tracker 补填）。离场时 `reset_bg` 会把它整份
    /// 换新：各对手的历史阵容 / 升本记录、血线、英雄候选、饰品与黑暗赠礼选择都在这里，全量实体快照
    /// 只重建得出「此刻」的血量 / 名次 / 酒馆等级与场面。恢复后与客户端内重连同一口径（L2：模型
    /// 原样保留，快照重放在它上面走一遍）。
    pub bg: Option<BgSession>,
}

/// history 组：标量 / Map / Set / 深拷贝（TS `RECONNECT_HISTORY_*_KEYS` 四张表的后继）、
/// IR-A-03 补收、对手奥秘推断（IR2-I2-04），另加来源账、奥秘触发次数、备牌区、Q8 已发射星舰，以及第十二轮的
/// 塔雅计次 / 动物伙伴升级记录。
#[derive(Debug, Clone, Default)]
pub struct ReconnectHistory {
    // ── 整局历史：非起始卡组来源账（R20）、奥秘触发次数、备牌区的候选与已取出实体 ──
    pub(crate) origin_history: super::origin::OriginHistory,
    pub(crate) once_per_game: super::once_per_game::OncePerGameLedger,
    pub secret_triggers: IndexMap<i64, IndexMap<String, i64>>,
    pub sideboard_offers: IndexMap<i64, (i64, i64)>,
    pub sideboard_taken: IndexMap<i64, (i64, i64)>,
    /// `card-support-questions.md` Q8：本局已发射星舰（`LAUNCHPAD` 1 → 0），快照重放看不到这次跳变。
    pub starships_launched: Vec<super::session::StarshipLaunch>,
    /// 第十二轮：黑角烧掉的牌 / 囤积者弃掉的牌 / 挖掘工消灭的牌，按发起实体记（`r12-parser-spec.md`
    /// 第 4 / 5 项）。特效与块内区移动都是一次性的，快照重放重建不出来。
    pub deck_burned_by: IndexMap<i64, super::session::ActorCards>,
    pub discarded_by_entity: IndexMap<i64, super::session::ActorCards>,
    pub excavator_removed: IndexMap<i64, super::session::ActorCards>,
    /// Q17 5b：动物伙伴升级记录——来自 `SUB_SPELL_END` 特效事件，快照重放看不到（塔雅计次改读玩家标签 4629，
    /// 全量快照会重发，不进这里；复审 G2-L5c-2）。
    pub companion_upgrades: Vec<super::session::CompanionUpgrade>,
    // ── 标量（TS `RECONNECT_HISTORY_SCALAR_KEYS` 的后继，47 项）──
    pub death_seq: i64,
    pub my_minions_died: i64,
    pub opp_minions_died: i64,
    pub my_cards_drawn: i64,
    pub opp_cards_drawn: i64,
    pub my_dragons_played: i64,
    pub opp_dragons_played: i64,
    pub my_class_played: i64,
    pub opp_class_played: i64,
    pub my_hero_attacks: i64,
    pub opp_hero_attacks: i64,
    pub my_friendly_attacks: i64,
    pub opp_friendly_attacks: i64,
    pub my_damage_on_turn: i64,
    pub opp_damage_on_turn: i64,
    pub my_shuffled: i64,
    pub opp_shuffled: i64,
    pub my_locations_used: i64,
    pub opp_locations_used: i64,
    pub my_discovers: i64,
    pub my_elemental_streak: i64,
    pub opp_elemental_streak: i64,
    pub my_dragons_summoned: i64,
    pub opp_dragons_summoned: i64,
    pub my_pirates_summoned: i64,
    pub opp_pirates_summoned: i64,
    pub my_beasts_summoned: i64,
    pub opp_beasts_summoned: i64,
    pub my_treants: i64,
    pub opp_treants: i64,
    pub my_earthen_golems: i64,
    pub opp_earthen_golems: i64,
    pub my_watch_posts_summoned: i64,
    pub opp_watch_posts_summoned: i64,
    pub my_spell_mana: i64,
    pub opp_spell_mana: i64,
    pub my_deathrattle_summons: i64,
    pub opp_deathrattle_summons: i64,
    pub my_minion_mana: i64,
    pub opp_minion_mana: i64,
    pub my_not_in_deck_played: i64,
    pub opp_not_in_deck_played: i64,
    /// 本局以恰好 2 费打出的牌数：打出时的实付只在那个 PLAY 块里出现一次，快照重放重建不出来。
    pub my_two_mana: i64,
    pub opp_two_mana: i64,
    pub opp_deck_imported: bool,
    pub mulligan_count: i64,
    pub opening_coin_play: Option<crate::types::CoinPlay>,
    // ── 值为不可变标量的 Map（TS `RECONNECT_HISTORY_MAP_KEYS`）──
    pub my_spell_schools: IndexMap<String, i64>,
    pub opp_spell_schools: IndexMap<String, i64>,
    pub opp_deck_origin: IndexMap<i64, String>,
    pub entity_drawers: IndexMap<i64, String>,
    pub opp_premium: IndexMap<String, i64>,
    pub my_hand_creator: IndexMap<i64, String>,
    /// 未来的时光流汇（第十二轮 L4b / G3-D1）：地标本次使用召唤的随从 `(块序号, 卡号)`、复制进手时绑定的身份。
    /// 断线前进手的复制在快照里只剩顶层的 `CREATED→HAND`，不在任何块里，重放既推不回来也不新建绑定（G3-D2）；
    /// 绑定靠这里带回。召唤记录带回来只是整组照搬：块序号进程内单调递增，重连后不会再有同序号的块，它不再命中。
    pub conflux_latest_summon: IndexMap<i64, (i64, String)>,
    pub conflux_hand_guess: IndexMap<i64, String>,
    // ── Set（TS `RECONNECT_HISTORY_SET_KEYS`）──
    pub opp_deck_debited: IndexSet<i64>,
    pub opp_deck_generated: IndexSet<i64>,
    pub stolen_hand: IndexSet<i64>,
    pub my_stolen_hand: IndexSet<i64>,
    pub secret_manual_excluded: IndexSet<String>,
    // ── 深拷贝（TS `RECONNECT_HISTORY_DEEP_KEYS`）──
    pub my_grave: IndexMap<String, super::model::GraveEntry>,
    pub opp_grave: IndexMap<String, super::model::GraveEntry>,
    /// 对手导入的卡组（TS `oppEntries`）：连同 `cardId → dbf` 记忆化表整份带走，恢复时按 T-08 重查。
    pub opp_deck: super::model::DeckIndex,
    pub opp_hand: IndexMap<i64, super::session::OppHandRec>,
    pub opp_summoned: IndexMap<String, super::session::OppSummonedRec>,
    pub opp_hand_buffs: IndexMap<i64, IndexMap<i64, String>>,
    pub my_hand_gained: IndexMap<i64, super::session::HandGained>,
    pub my_deck_known: IndexMap<i64, super::session::DeckKnownEntry>,
    pub opp_deck_known: IndexMap<i64, super::session::DeckKnownEntry>,
    pub deck_positions: IndexMap<i64, (i64, i64)>,
    // ── IR-A-03：批 1 之后新增、此前漏收的历史字段 ──
    /// 我方手牌入手回合：快照重放的 CREATED→HAND 命中已有记录时保留（CR-45）。
    pub my_hand_enter_turn: IndexMap<i64, super::session::HandEnterTurn>,
    /// 被反制的已打出牌（B2-15）：`my_played` / `opp_played` 在 oracle 组里恢复，这两本账不跟上
    /// 就会把被反制的那几张重新计入法术类计数。
    pub my_countered_played: IndexMap<String, i64>,
    pub opp_countered_played: IndexMap<String, i64>,
    pub(crate) my_unconfirmed_spells: IndexMap<String, i64>,
    pub(crate) opp_unconfirmed_spells: IndexMap<String, i64>,
    pub(crate) pending_spell_casts: Vec<super::session::PendingSpellCast>,
    /// 延系（B2-21）：本回合 / 上一回合打出的种族与学派。
    pub my_kindred: super::session::KindredLog,
    pub opp_kindred: super::session::KindredLog,
    /// 对手手牌「已预备」（B2-20）。
    pub opp_prepared: IndexSet<i64>,
    /// 无面谜团钉死信息（B2-03）。
    pub faceless_enigma: IndexMap<i64, super::session::FacelessEnigmaRec>,
    /// 未解析抽牌账（B2-09）：丢了卡库刷新后就不再补扣，新卡那行多 1。
    pub my_unresolved_draws: IndexMap<i64, String>,
    /// 出牌时间线已丢过最早的记录（L9；时间线本体在 oracle 组）。
    pub play_timeline_truncated: bool,
    /// 本局双方思考时长累计（`GameVM.*ThinkSec`）。
    pub my_think_ms: i64,
    pub opp_think_ms: i64,
    // ── IR2-I2-04：对手奥秘的推断历史（不整表还原、走合成重放逐张命中）──
    /// 在场对手奥秘 → 已累积的自动排除集。排除是「我做了动作而奥秘没触发」的推断，不是日志里的
    /// 实体状态，全量实体快照重建不出来；恢复时放进 `reconnect_board_replay`，只给重放命中的实体
    /// 回填（断线期间离场的奥秘不留幽灵）。
    pub active_secrets: IndexMap<i64, IndexSet<String>>,
    /// 对手奥秘的来源（竞技场里决定候选池放宽到狂野；隐藏奥秘的 FULL_ENTITY 带不带 CREATOR 未证）。
    pub secret_creators: IndexMap<i64, String>,
    /// 身份已知的对手奥秘（被偷的我方奥秘等；快照里对手奥秘一律隐藏身份）。
    pub opp_known_secrets: IndexMap<i64, String>,
}

/// oracle 组（TS `RECONNECT_ORACLE_KEYS`）。
#[derive(Debug, Clone, Default)]
pub struct ReconnectOracle {
    pub my_played: IndexMap<String, i64>,
    pub opp_played: IndexMap<String, i64>,
    pub play_timeline: super::model::PlayTimeline,
    pub held_spell_casts: IndexMap<i64, super::session::HeldSpellCasts>,
    pub fizzle_snapshot: Option<Vec<String>>,
    pub last_battlecry_card_id: Option<String>,
    /// 我方调度记录（WP-4B，F1-02）：离场后重连 / 崩溃重连的同一局，战绩照样带起手
    pub mulligan_capture: super::mulligan::MulliganCapture,
}

/// deck 组（TS `ReconnectSnapshot['deck']`）。
#[derive(Debug, Clone, Default)]
pub struct ReconnectDeck {
    pub code: String,
    /// dbfId → 剩余张数。
    pub entries: IndexMap<i64, i64>,
    pub my_deck_count: i64,
    pub state: ReconnectDeckState,
}

/// TS `RECONNECT_DECK_KEYS`。
#[derive(Debug, Clone, Default)]
pub struct ReconnectDeckState {
    pub created: IndexMap<String, i64>,
    pub my_deck_origin: IndexMap<i64, String>,
    pub my_deck_debited: IndexSet<i64>,
    pub my_deck_generated: IndexSet<i64>,
    pub pending_deck_exit: IndexMap<i64, super::session::PendingDeckExit>,
    /// 牌库实体的创建者（IR-A2-06-r1）：与 `created` / `my_deck_origin` 同一本账的逐张来源，
    /// 卡组组不恢复时它也不恢复（否则按 `my_deck_debited` 判在库会对不上）。
    pub my_deck_creator: IndexMap<i64, String>,
}

/// TS `captureReconnectHistory`。
#[must_use]
pub fn capture_reconnect_history(cs: &ConstructedSession) -> ReconnectHistory {
    ReconnectHistory {
        origin_history: cs.origin_history.clone(),
        once_per_game: cs.once_per_game.clone(),
        secret_triggers: cs.secret_triggers.clone(),
        sideboard_offers: cs.sideboard_offers.clone(),
        sideboard_taken: cs.sideboard_taken.clone(),
        starships_launched: cs.starships_launched.clone(),
        deck_burned_by: cs.deck_burned_by.clone(),
        discarded_by_entity: cs.discarded_by_entity.clone(),
        excavator_removed: cs.excavator_removed.clone(),
        companion_upgrades: cs.companion_upgrades.clone(),
        death_seq: cs.death_seq,
        my_minions_died: cs.my_minions_died,
        opp_minions_died: cs.opp_minions_died,
        my_cards_drawn: cs.my_cards_drawn,
        opp_cards_drawn: cs.opp_cards_drawn,
        my_dragons_played: cs.my_dragons_played,
        opp_dragons_played: cs.opp_dragons_played,
        my_class_played: cs.my_class_played,
        opp_class_played: cs.opp_class_played,
        my_hero_attacks: cs.my_hero_attacks,
        opp_hero_attacks: cs.opp_hero_attacks,
        my_friendly_attacks: cs.my_friendly_attacks,
        opp_friendly_attacks: cs.opp_friendly_attacks,
        my_damage_on_turn: cs.my_damage_on_turn,
        opp_damage_on_turn: cs.opp_damage_on_turn,
        my_shuffled: cs.my_shuffled,
        opp_shuffled: cs.opp_shuffled,
        my_locations_used: cs.my_locations_used,
        opp_locations_used: cs.opp_locations_used,
        my_discovers: cs.my_discovers,
        my_elemental_streak: cs.my_elemental_streak,
        opp_elemental_streak: cs.opp_elemental_streak,
        my_dragons_summoned: cs.my_dragons_summoned,
        opp_dragons_summoned: cs.opp_dragons_summoned,
        my_pirates_summoned: cs.my_pirates_summoned,
        opp_pirates_summoned: cs.opp_pirates_summoned,
        my_beasts_summoned: cs.my_beasts_summoned,
        opp_beasts_summoned: cs.opp_beasts_summoned,
        my_treants: cs.my_treants,
        opp_treants: cs.opp_treants,
        my_earthen_golems: cs.my_earthen_golems,
        opp_earthen_golems: cs.opp_earthen_golems,
        my_watch_posts_summoned: cs.my_watch_posts_summoned,
        opp_watch_posts_summoned: cs.opp_watch_posts_summoned,
        my_spell_mana: cs.my_spell_mana,
        opp_spell_mana: cs.opp_spell_mana,
        my_deathrattle_summons: cs.my_deathrattle_summons,
        opp_deathrattle_summons: cs.opp_deathrattle_summons,
        my_minion_mana: cs.my_minion_mana,
        opp_minion_mana: cs.opp_minion_mana,
        my_not_in_deck_played: cs.my_not_in_deck_played,
        opp_not_in_deck_played: cs.opp_not_in_deck_played,
        my_two_mana: cs.my_two_mana,
        opp_two_mana: cs.opp_two_mana,
        opp_deck_imported: cs.opp_deck_imported,
        mulligan_count: cs.mulligan_count,
        opening_coin_play: cs.opening_coin_play,
        my_spell_schools: cs.my_spell_schools.clone(),
        opp_spell_schools: cs.opp_spell_schools.clone(),
        opp_deck_origin: cs.opp_deck_origin.clone(),
        entity_drawers: cs.entity_drawers.clone(),
        opp_premium: cs.opp_premium.clone(),
        my_hand_creator: cs.my_hand_creator.clone(),
        conflux_latest_summon: cs.conflux_latest_summon.clone(),
        conflux_hand_guess: cs.conflux_hand_guess.clone(),
        opp_deck_debited: cs.opp_deck_debited.clone(),
        opp_deck_generated: cs.opp_deck_generated.clone(),
        stolen_hand: cs.stolen_hand.clone(),
        my_stolen_hand: cs.my_stolen_hand.clone(),
        secret_manual_excluded: cs.secret_manual_excluded.clone(),
        my_grave: cs.my_grave.clone(),
        opp_grave: cs.opp_grave.clone(),
        opp_deck: cs.opp_deck.clone(),
        opp_hand: cs.opp_hand.clone(),
        opp_summoned: cs.opp_summoned.clone(),
        opp_hand_buffs: cs.opp_hand_buffs.clone(),
        my_hand_gained: cs.my_hand_gained.clone(),
        my_deck_known: cs.my_deck_known.clone(),
        opp_deck_known: cs.opp_deck_known.clone(),
        deck_positions: cs.deck_positions.clone(),
        my_hand_enter_turn: cs.my_hand_enter_turn.clone(),
        my_countered_played: cs.my_countered_played.clone(),
        opp_countered_played: cs.opp_countered_played.clone(),
        my_unconfirmed_spells: cs.my_unconfirmed_spells.clone(),
        opp_unconfirmed_spells: cs.opp_unconfirmed_spells.clone(),
        pending_spell_casts: cs.pending_spell_casts.clone(),
        my_kindred: cs.my_kindred.clone(),
        opp_kindred: cs.opp_kindred.clone(),
        opp_prepared: cs.opp_prepared.clone(),
        faceless_enigma: cs.faceless_enigma.clone(),
        my_unresolved_draws: cs.my_unresolved_draws.clone(),
        play_timeline_truncated: cs.play_timeline_truncated,
        my_think_ms: cs.my_think_ms,
        opp_think_ms: cs.opp_think_ms,
        active_secrets: cs.active_secrets.clone(),
        secret_creators: cs.secret_creators.clone(),
        opp_known_secrets: cs.opp_known_secrets.clone(),
    }
}

/// TS `restoreReconnectHistory`。
pub fn restore_reconnect_history(cs: &mut ConstructedSession, h: &ReconnectHistory) {
    cs.origin_history = h.origin_history.clone();
    cs.once_per_game = h.once_per_game.clone();
    cs.secret_triggers = h.secret_triggers.clone();
    cs.sideboard_offers = h.sideboard_offers.clone();
    cs.sideboard_taken = h.sideboard_taken.clone();
    cs.starships_launched = h.starships_launched.clone();
    cs.deck_burned_by = h.deck_burned_by.clone();
    cs.discarded_by_entity = h.discarded_by_entity.clone();
    cs.excavator_removed = h.excavator_removed.clone();
    cs.companion_upgrades = h.companion_upgrades.clone();
    cs.death_seq = h.death_seq;
    cs.my_minions_died = h.my_minions_died;
    cs.opp_minions_died = h.opp_minions_died;
    cs.my_cards_drawn = h.my_cards_drawn;
    cs.opp_cards_drawn = h.opp_cards_drawn;
    cs.my_dragons_played = h.my_dragons_played;
    cs.opp_dragons_played = h.opp_dragons_played;
    cs.my_class_played = h.my_class_played;
    cs.opp_class_played = h.opp_class_played;
    cs.my_hero_attacks = h.my_hero_attacks;
    cs.opp_hero_attacks = h.opp_hero_attacks;
    cs.my_friendly_attacks = h.my_friendly_attacks;
    cs.opp_friendly_attacks = h.opp_friendly_attacks;
    cs.my_damage_on_turn = h.my_damage_on_turn;
    cs.opp_damage_on_turn = h.opp_damage_on_turn;
    cs.my_shuffled = h.my_shuffled;
    cs.opp_shuffled = h.opp_shuffled;
    cs.my_locations_used = h.my_locations_used;
    cs.opp_locations_used = h.opp_locations_used;
    cs.my_discovers = h.my_discovers;
    cs.my_elemental_streak = h.my_elemental_streak;
    cs.opp_elemental_streak = h.opp_elemental_streak;
    cs.my_dragons_summoned = h.my_dragons_summoned;
    cs.opp_dragons_summoned = h.opp_dragons_summoned;
    cs.my_pirates_summoned = h.my_pirates_summoned;
    cs.opp_pirates_summoned = h.opp_pirates_summoned;
    cs.my_beasts_summoned = h.my_beasts_summoned;
    cs.opp_beasts_summoned = h.opp_beasts_summoned;
    cs.my_treants = h.my_treants;
    cs.opp_treants = h.opp_treants;
    cs.my_earthen_golems = h.my_earthen_golems;
    cs.opp_earthen_golems = h.opp_earthen_golems;
    cs.my_watch_posts_summoned = h.my_watch_posts_summoned;
    cs.opp_watch_posts_summoned = h.opp_watch_posts_summoned;
    cs.my_spell_mana = h.my_spell_mana;
    cs.opp_spell_mana = h.opp_spell_mana;
    cs.my_deathrattle_summons = h.my_deathrattle_summons;
    cs.opp_deathrattle_summons = h.opp_deathrattle_summons;
    cs.my_minion_mana = h.my_minion_mana;
    cs.opp_minion_mana = h.opp_minion_mana;
    cs.my_not_in_deck_played = h.my_not_in_deck_played;
    cs.opp_not_in_deck_played = h.opp_not_in_deck_played;
    cs.my_two_mana = h.my_two_mana;
    cs.opp_two_mana = h.opp_two_mana;
    cs.opp_deck_imported = h.opp_deck_imported;
    cs.mulligan_count = h.mulligan_count;
    cs.opening_coin_play = h.opening_coin_play;
    cs.my_spell_schools = h.my_spell_schools.clone();
    cs.opp_spell_schools = h.opp_spell_schools.clone();
    cs.opp_deck_origin = h.opp_deck_origin.clone();
    cs.entity_drawers = h.entity_drawers.clone();
    cs.opp_premium = h.opp_premium.clone();
    cs.my_hand_creator = h.my_hand_creator.clone();
    cs.conflux_latest_summon = h.conflux_latest_summon.clone();
    cs.conflux_hand_guess = h.conflux_hand_guess.clone();
    cs.opp_deck_debited = h.opp_deck_debited.clone();
    cs.opp_deck_generated = h.opp_deck_generated.clone();
    cs.stolen_hand = h.stolen_hand.clone();
    cs.my_stolen_hand = h.my_stolen_hand.clone();
    cs.secret_manual_excluded = h.secret_manual_excluded.clone();
    cs.my_grave = h.my_grave.clone();
    cs.opp_grave = h.opp_grave.clone();
    cs.opp_deck = h.opp_deck.clone();
    // 快照里的 `cardId → dbf` 记忆化表是断线前那份卡库下算的，整表换新后作废（T-08 单写端约定）
    cs.opp_deck.invalidate_lookup();
    cs.opp_summoned = h.opp_summoned.clone();
    cs.opp_hand_buffs = h.opp_hand_buffs.clone();
    cs.reconnect_opp_hand_replay = h.opp_hand.clone();
    cs.reconnect_my_hand_gained_replay = h.my_hand_gained.clone();
    // 牌库已知牌整表还原
    cs.my_deck_known = h.my_deck_known.clone();
    cs.opp_deck_known = h.opp_deck_known.clone();
    cs.deck_positions = h.deck_positions.clone();
    // IR-A-03：入手回合整表还原——只按实体查，快照重放命中在手的那几张时保留（`keep_enter_turn`），
    // 断线期间离手的条目不会再被读到
    cs.my_hand_enter_turn = h.my_hand_enter_turn.clone();
    cs.my_countered_played = h.my_countered_played.clone();
    cs.opp_countered_played = h.opp_countered_played.clone();
    cs.my_unconfirmed_spells = h.my_unconfirmed_spells.clone();
    cs.opp_unconfirmed_spells = h.opp_unconfirmed_spells.clone();
    cs.pending_spell_casts = h.pending_spell_casts.clone();
    cs.my_kindred = h.my_kindred.clone();
    cs.opp_kindred = h.opp_kindred.clone();
    cs.opp_prepared = h.opp_prepared.clone();
    cs.faceless_enigma = h.faceless_enigma.clone();
    cs.my_unresolved_draws = h.my_unresolved_draws.clone();
    cs.play_timeline_truncated = h.play_timeline_truncated;
    cs.my_think_ms = h.my_think_ms;
    cs.opp_think_ms = h.opp_think_ms;
    // IR2-I2-04：对手奥秘的推断历史不整表还原——放进重放基线，合成重放命中的奥秘才回填
    cs.reconnect_board_replay.secrets = h.active_secrets.clone();
    cs.reconnect_board_replay.secret_creators = h.secret_creators.clone();
    cs.reconnect_board_replay.opp_known_secrets = h.opp_known_secrets.clone();
}

/// TS `cloneOracle`。
fn capture_oracle(cs: &ConstructedSession) -> ReconnectOracle {
    ReconnectOracle {
        my_played: cs.my_played.clone(),
        opp_played: cs.opp_played.clone(),
        play_timeline: cs.play_timeline.clone(),
        held_spell_casts: cs.held_spell_casts.clone(),
        fizzle_snapshot: cs.fizzle_snapshot.clone(),
        last_battlecry_card_id: cs.last_battlecry_card_id.clone(),
        mulligan_capture: cs.mulligan_capture.clone(),
    }
}

/// TS `cloneDeckState`。
fn capture_deck_state(cs: &ConstructedSession) -> ReconnectDeckState {
    ReconnectDeckState {
        created: cs.created.clone(),
        my_deck_origin: cs.my_deck_origin.clone(),
        my_deck_debited: cs.my_deck_debited.clone(),
        my_deck_generated: cs.my_deck_generated.clone(),
        pending_deck_exit: cs.pending_deck_exit.clone(),
        my_deck_creator: cs.my_deck_creator.clone(),
    }
}

/// TS `captureReconnectSnapshot`。
#[must_use]
pub fn capture_reconnect_snapshot(
    cs: &ConstructedSession,
    wall: i64,
    active_code: Option<&str>,
    deck_remaining: &IndexMap<i64, i64>,
) -> ReconnectSnapshot {
    ReconnectSnapshot {
        stamp: ReconnectStamp { wall },
        opp_deck_model_tainted: cs.opp_deck_model_tainted,
        my_deck_model_tainted: cs.my_deck_model_tainted,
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
            my_deck_count: cs.counts.my_deck,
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

/// TS `restoreReconnectSnapshot`。
///
/// 返回卡组组是否命中：命中时给出 `(dbfId → remaining, myDeckCount)`，
/// 由调用方写回 `DeckIndex`（TS 用的是 `applyDeckRemaining` 回调）。
pub fn restore_reconnect_snapshot(
    cs: &mut ConstructedSession,
    snapshot: &ReconnectSnapshot,
    active_code: Option<&str>,
) -> Option<(IndexMap<i64, i64>, i64)> {
    cs.opp_deck_model_tainted = snapshot.opp_deck_model_tainted;
    cs.my_deck_model_tainted = snapshot.my_deck_model_tainted;
    let mut deck_restore = None;
    if let Some(deck) = &snapshot.deck {
        if active_code == Some(deck.code.as_str()) {
            deck_restore = Some((deck.entries.clone(), deck.my_deck_count));
            cs.created = deck.state.created.clone();
            cs.my_deck_origin = deck.state.my_deck_origin.clone();
            cs.my_deck_debited = deck.state.my_deck_debited.clone();
            cs.my_deck_generated = deck.state.my_deck_generated.clone();
            cs.pending_deck_exit = deck.state.pending_deck_exit.clone();
            cs.my_deck_creator = deck.state.my_deck_creator.clone();
            // 牌库扣账与卡组条目一起回来了：断线期间的抽牌才能按手牌基线补扣（IR2-I2-02）
            cs.reconnect_board_replay.hand_baseline = Some(snapshot.my_hand_entities.clone());
        }
    }
    cs.my_played = snapshot.oracle.my_played.clone();
    cs.opp_played = snapshot.oracle.opp_played.clone();
    cs.play_timeline = snapshot.oracle.play_timeline.clone();
    cs.held_spell_casts = snapshot.oracle.held_spell_casts.clone();
    cs.fizzle_snapshot = snapshot.oracle.fizzle_snapshot.clone();
    cs.last_battlecry_card_id = snapshot.oracle.last_battlecry_card_id.clone();
    // 调度早已结束：恢复后冻结，重连重打的快照写不进起手（WP-4B）
    cs.mulligan_capture = snapshot.oracle.mulligan_capture.clone();
    cs.mulligan_capture.freeze();
    cs.reconnect_held_replay = snapshot.held_in_hand.clone();
    // 调用方已先 `cs.game = empty_game(true)`：只回填回合归属（IR2-I2-01），回合号等其余字段由
    // 快照重放的 TURN / CURRENT_PLAYER 重建
    cs.game.my_turn = snapshot.my_turn;
    restore_reconnect_history(cs, &snapshot.history);
    deck_restore
}

/// 日志断点要带过重启的本局身份（WCH-01）：战绩来源键与开局时刻。
///
/// 客户端内重连在同一局重打 `CREATE_GAME`，断点的恢复起点可能正落在这一行；重启后的新进程没有
/// 断线前的内存状态，按重打行的时刻会算出另一个来源键。宿主把这份身份写进断点，回放前经
/// [`Tracker::seed_reconnect_identity`] 交回，走与「离场后重连」（B1-03）同一条继承路径。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct GameIdentity {
    pub match_source_key: Option<String>,
    pub game_start_log_ts: Option<i64>,
    pub game_start_wall: i64,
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
            });
        }
        self.reconnect_snapshot.as_ref().map(|s| GameIdentity {
            match_source_key: s.match_source_key.clone(),
            game_start_log_ts: s.game_start_log_ts,
            game_start_wall: s.game_start_wall,
        })
    }

    /// 日志断点从同一局重打的 `CREATE_GAME` 起回放之前调用（WCH-01）：种一份只含身份、印记为此刻的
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
            ..ReconnectSnapshot::default()
        });
    }
}

#[cfg(test)]
mod tests {
    use super::{
        capture_reconnect_snapshot, reconnect_snapshot_usable, restore_reconnect_snapshot,
        ReconnectStamp, RECONNECT_SNAPSHOT_TTL_MS,
    };
    use crate::events::PowerEvent;
    use crate::tracker::session::ConstructedSession;
    use indexmap::IndexMap;

    /// WP-4B（F1-02）：调度记录跟着重连快照走（离场后重连 / 崩溃重连的同一局战绩照样带起手），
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

    /// IR-A-03 护栏：`ConstructedSession` 的每个字段都必须在这里归类。
    ///
    /// 穷尽解构（没有 `..`）：新增字段不写进来就编不过——写的时候顺带回答「它是不是本局
    /// 历史、重连后还要不要」。要进快照的，同时改 [`super::ReconnectHistory`] /
    /// [`super::ReconnectOracle`] / [`super::ReconnectDeckState`] 与对应的 capture / restore。
    #[test]
    fn every_session_field_is_classified_for_reconnect() {
        let cs = ConstructedSession::default();
        #[rustfmt::skip]
        let ConstructedSession {
            // ── history 组（`restore_reconnect_history` 无条件恢复）──
            // 来源账、奥秘触发次数、备牌区的候选与已取出实体：整局历史，不能由重连时的当前区域反推
            origin_history: _, once_per_game: _, secret_triggers: _, sideboard_offers: _, sideboard_taken: _,
            starships_launched: _,
            // 第十二轮：按发起实体记的黑角烧牌 / 囤积者弃牌 / 挖掘工消灭账——一次性特效与块内区移动，重放重建不出
            deck_burned_by: _, discarded_by_entity: _, excavator_removed: _,
            // Q17 5b：SUB_SPELL_END 的动物伙伴升级记录，快照重放看不到特效
            companion_upgrades: _,
            death_seq: _, my_minions_died: _, opp_minions_died: _, my_cards_drawn: _,
            opp_cards_drawn: _, my_dragons_played: _, opp_dragons_played: _, my_class_played: _,
            opp_class_played: _, my_hero_attacks: _, opp_hero_attacks: _, my_damage_on_turn: _,
            opp_damage_on_turn: _, my_shuffled: _, opp_shuffled: _, my_locations_used: _,
            opp_locations_used: _, my_discovers: _, my_elemental_streak: _,
            opp_elemental_streak: _, my_dragons_summoned: _, opp_dragons_summoned: _,
            my_pirates_summoned: _, opp_pirates_summoned: _, my_treants: _, opp_treants: _,
            my_friendly_attacks: _, opp_friendly_attacks: _, my_beasts_summoned: _, opp_beasts_summoned: _,
            my_earthen_golems: _, opp_earthen_golems: _, my_spell_mana: _, opp_spell_mana: _,
            my_watch_posts_summoned: _, opp_watch_posts_summoned: _,
            my_deathrattle_summons: _, opp_deathrattle_summons: _, my_minion_mana: _, opp_minion_mana: _,
            my_not_in_deck_played: _, opp_not_in_deck_played: _, opp_deck_imported: _,
            // 2 费打出的牌数：打出时的实付只在那个 PLAY 块里出现一次，快照重放重建不出
            my_two_mana: _, opp_two_mana: _,
            mulligan_count: _, opening_coin_play: _, my_spell_schools: _, opp_spell_schools: _,
            opp_deck_origin: _, entity_drawers: _, opp_premium: _, my_hand_creator: _, opp_deck_debited: _,
            // 未来的时光流汇（第十二轮 L4b）：召唤它的随从可能已离场，快照重放推不回来
            conflux_latest_summon: _, conflux_hand_guess: _,
            opp_deck_generated: _, stolen_hand: _, my_stolen_hand: _, secret_manual_excluded: _,
            my_grave: _, opp_grave: _, opp_deck: _, opp_summoned: _, opp_hand_buffs: _,
            my_deck_known: _, opp_deck_known: _, deck_positions: _,
            // IR-A-03 补收
            my_hand_enter_turn: _, my_countered_played: _, opp_countered_played: _,
            my_unconfirmed_spells: _, opp_unconfirmed_spells: _, pending_spell_casts: _,
            my_kindred: _, opp_kindred: _, opp_prepared: _, faceless_enigma: _,
            my_unresolved_draws: _, play_timeline_truncated: _, my_think_ms: _, opp_think_ms: _,
            // ── history 组里「不整表还原、走合成重放逐张命中」的（见模块头；奥秘三张 IR2-I2-04）──
            opp_hand: _, my_hand_gained: _, active_secrets: _, secret_creators: _,
            opp_known_secrets: _,
            // ── oracle 组（无条件恢复）──
            my_played: _, opp_played: _, play_timeline: _, held_spell_casts: _,
            fizzle_snapshot: _, last_battlecry_card_id: _, mulligan_capture: _,
            // ── deck 组（`activeCode` 与快照一致才恢复）──
            created: _, my_deck_origin: _, my_deck_debited: _, my_deck_generated: _,
            pending_deck_exit: _, my_deck_creator: _,
            // ── 快照顶层：变形污染标记；held oracle 在手实体 ──
            opp_deck_model_tainted: _, my_deck_model_tainted: _,
            // ── 恢复的落点（由快照写入，本身不被采集）──
            reconnect_held_replay: _, reconnect_opp_hand_replay: _,
            reconnect_my_hand_gained_replay: _, reconnect_board_replay: _,
            // ── 不进快照：重连的全量实体快照会把实体 / 玩家标签与区位重放一遍，由它重建 ──
            // （`game.my_turn` 例外：快照顶层单独收，见 `ReconnectSnapshot::my_turn`，IR2-I2-01；
            // `my_hand` 收实体与身份作抽牌基线，见 `ReconnectSnapshot::my_hand_entities`，IR2-I2-02）
            my_player_id: _, entity_pos: _, my_hand: _, entity_keywords: _, partial_keywords: _, heroes: _, hero_classes: _, counts: _, board_positions: _,
            game: _, meta: _,
            my_name: _, opp_name: _, player_names: _, my_secret_cards: _, minions_in_play: _,
            unknown_type_in_play: _, board: _, mana: _, mana_used: _, temp_mana: _, hero_atk: _,
            spell_power: _, spell_power_double: _, leyline_effect_increase: _, weapon_atk: _, effect_damage_unlisted: _, entity_cost: _, hand_attack: _, hero_vitals: _, hero_entity_id: _,
            // 在场英雄技能实体（月亮的祝福读它的 COST，L18）：快照重放 `CREATED → PLAY` 连 COST 一起重建
            hero_power_entity: _,
            // 圣母修正未知集（L5a-1）：正是快照重放到对手手里的 `CREATED → HAND` 把它建出来，不另存
            opp_hand_cost_unknown: _,
            // 圣母给对手手牌的费用修正（L5a）：不进快照、缺口后重建（H-165，U-5）——重放到对手手里的牌全在
            // 上面的未知集里、读点一律 `None`，重放到别的区的条目随区移动清掉，带回的值没有读点能读到；
            // 缺口之后的修正由新的圣母 POWER 块重新累加
            opp_hand_cost_delta: _,
            overload_owed: _, overload_locked: _, overload_this_game: _, corpses: _,
            corpses_spent: _, excavate_tier: _, max_resources: _, hero_power_used: _,
            jade_golem: _, invoke_count: _, cthun_atk_buff: _, cthun_hp_buff: _, cthun_eye: _,
            cthun_body: _, cthun_maw: _, cthun_heart: _, script_data_num1: _, script_data_invalid: _,
            // `alt_text`（955）同 `script_data_num6`：实体标签在定义块收尾补发，快照重放重建（第十二轮第 11 族）
            script_data_num2: _, script_data_num6: _, alt_text: _, abyssal_curse_latest: _, deathwing_discounts: _, golakka_buff: _,
            kiljaeden_buff: _, counter_enchants: _, protoss_discounts: _, ashalon_adapts: _, has_been_reborn: _, nightmare_bonus: _,
            parent_card: _, launchpad: _, launchpad_owner: _, imbue: _, starship_discount: _, titan_used1: _, titan_used2: _,
            // 第十二轮第 6 项的三个实体关联标签：全量快照按实体重放 1078 / 4 / 4240，与 Q8 五个标签同口径
            linked_dbf: _, linked_entity: _, setaside_identity: _, shattered: _,
            titan_used3: _, titan_used4: _, herald: _, amount_healed: _, leyline_trigger: _, asteroid_damage: _,
            // 塔雅的 `EXTRA_ANIMAL_COMPANION`（4629）：玩家标签，全量快照重发（复审 G2-L5c-2）
            extra_animal_companion: _,
            cthun_abilities: _, assembled: _, forged_entities: _, turns_in_hand: _, ench_parent: _,
            ench_cards: _, grave_entity_cards: _, effects: _, quest_tag_cache: _, secret_classes: _, secret_locked: _,
            fatigue: _,
            // ── 不进快照：按回合滚动的临时量（重连落在某个回合中间，回合边界会重置它们）──
            my_cards_played_this_turn: _, opp_cards_played_this_turn: _,
            my_cards_drawn_this_turn: _, opp_cards_drawn_this_turn: _, my_spells_this_turn: _,
            opp_spells_this_turn: _, my_spells_last_turn: _, opp_spells_last_turn: _,
            my_elementals_this_turn: _, opp_elementals_this_turn: _, my_elementals_last_turn: _,
            opp_elementals_last_turn: _, my_minions_died_this_turn: _,
            opp_minions_died_this_turn: _, extra_turn_candidate: _, current_player_at_turn: _,
            turn_start_wall: _, turn_played: _, turn_drawn: _, turn_graved: _,
            combo_this_turn: _, combo_unknown_this_turn: _, hero_hits_this_turn: _,
            // ── 不进快照：按实体 / 按块的去重表（对应的打出、洗入、奥秘触发已记进上面的历史账）──
            countered: _, shuffle_blocks: _, play_seq: _, secret_trigger_blocks: _, two_mana_blocks: _, two_mana_payers: _, two_mana_payment_order: _,
            // ── 不进快照：只活在变异体自己那个 PLAY 块里的待定复制（块尾就消费掉）──
            mutant_copies: _,
            // ── 不进快照：重连 / 中途接入所在的回合看不全，重连时置为未知 ──
            opp_hero_damaged_on_my_turn: _, unobserved_turn: _,
            // ── 不进快照：流水线与会话基础设施（来源键由 Tracker 另存进快照）──
            pending: _, pending_overflowed: _,
            local_heuristic: _, local_heuristic_conflict: _, recent_discovers: _, discover: _,
            pending_secret_elims: _, match_source_key: _,
        } = &cs;
    }

    /// IR-A-03：补收的字段真的随快照往返（离场后重连 / 崩溃重连的合成局）。
    #[test]
    fn batch1_history_fields_survive_reconnect_snapshot() {
        use crate::tracker::session::{FacelessEnigmaRec, HandEnterTurn};
        let mut cs = ConstructedSession::default();
        cs.my_hand_enter_turn.insert(
            20,
            HandEnterTurn {
                turn: 1,
                from_mulligan: true,
            },
        );
        cs.my_countered_played.insert("FB".into(), 1);
        cs.opp_countered_played.insert("FROST".into(), 2);
        cs.my_kindred.races_last_turn.insert("BEAST".into());
        cs.opp_kindred.schools_this_turn.insert("FIRE".into());
        cs.opp_prepared.insert(33);
        cs.faceless_enigma.insert(
            5,
            FacelessEnigmaRec {
                offer: vec!["A".into(), "B".into()],
                mine: Some("A".into()),
                opp_secrets: vec![44],
            },
        );
        cs.my_unresolved_draws.insert(21, "NEW_1".into());
        cs.play_timeline_truncated = true;
        cs.my_think_ms = 12_000;
        cs.opp_think_ms = 34_000;
        cs.my_watch_posts_summoned = 3;
        cs.opp_watch_posts_summoned = 2;
        cs.my_two_mana = 4;
        cs.opp_two_mana = 1;
        let snap = capture_reconnect_snapshot(&cs, 0, None, &IndexMap::new());

        let mut fresh = ConstructedSession::default();
        let _ = restore_reconnect_snapshot(&mut fresh, &snap, None);
        assert_eq!(fresh.my_hand_enter_turn, cs.my_hand_enter_turn);
        assert_eq!(fresh.my_countered_played, cs.my_countered_played);
        assert_eq!(fresh.opp_countered_played, cs.opp_countered_played);
        assert_eq!(fresh.my_kindred, cs.my_kindred);
        assert_eq!(fresh.opp_kindred, cs.opp_kindred);
        assert_eq!(fresh.opp_prepared, cs.opp_prepared);
        assert_eq!(fresh.faceless_enigma, cs.faceless_enigma);
        assert_eq!(fresh.my_unresolved_draws, cs.my_unresolved_draws);
        assert!(fresh.play_timeline_truncated);
        assert_eq!((fresh.my_think_ms, fresh.opp_think_ms), (12_000, 34_000));
        assert_eq!(fresh.my_watch_posts_summoned, 3);
        assert_eq!(fresh.opp_watch_posts_summoned, 2);
        assert_eq!((fresh.my_two_mana, fresh.opp_two_mana), (4, 1));
    }

    /// H-165（U-5）：圣母给对手手牌的费用修正不进重连快照——快照里没有这个键，恢复出来的会话里它是空的。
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

    /// TRK-09：来源账（R20）、奥秘触发次数、备牌区、未确认与待定施法随快照往返。待定施法的
    /// 打出观测在采集时脱钩：恢复的是断线那一刻的结论，之后解析器再封口也不会改到快照里那一份。
    #[test]
    fn origin_triggers_sideboards_and_pending_casts_survive_reconnect_snapshot() {
        use crate::events::{PlayTarget, PlayTargetObservation};
        use crate::tracker::session::PendingSpellCast;
        let mut cs = ConstructedSession::default();
        cs.origin_history.begin_game();
        cs.secret_triggers
            .insert(40, IndexMap::from([("EX1_610".to_owned(), 2)]));
        cs.sideboard_offers.insert(70, (102_983, 60_123));
        cs.sideboard_taken.insert(71, (102_983, 60_124));
        cs.starships_launched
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
        cs.deck_burned_by.insert(60, actor("CHEAP_A"));
        cs.discarded_by_entity.insert(50, actor("HELD_A"));
        cs.excavator_removed.insert(70, actor("TOP_A"));
        cs.my_unconfirmed_spells.insert("CS2_029".into(), 1);
        cs.opp_unconfirmed_spells.insert("EX1_277".into(), 2);
        let observation = PlayTargetObservation::pending(PlayTarget::NoTarget);
        cs.pending_spell_casts.push(PendingSpellCast {
            card_id: "CS2_029".into(),
            mine: true,
            turn: 5,
            mana: Some(4),
            school: Some("FIRE".into()),
            observation: observation.clone(),
        });
        let snap = capture_reconnect_snapshot(&cs, 0, None, &IndexMap::new());
        observation.seal(true);

        let mut fresh = ConstructedSession::default();
        let _ = restore_reconnect_snapshot(&mut fresh, &snap, None);
        assert_eq!(
            format!("{:?}", fresh.origin_history),
            format!("{:?}", cs.origin_history),
            "来源账连同「本局历史完整」一起恢复"
        );
        assert_ne!(
            format!("{:?}", fresh.origin_history),
            format!("{:?}", ConstructedSession::default().origin_history),
            "用例前提：开局后的来源账与缺省值可区分"
        );
        assert_eq!(fresh.secret_triggers, cs.secret_triggers);
        assert_eq!(fresh.sideboard_offers, cs.sideboard_offers);
        assert_eq!(fresh.sideboard_taken, cs.sideboard_taken);
        assert_eq!(fresh.starships_launched, cs.starships_launched);
        assert_eq!(fresh.deck_burned_by, cs.deck_burned_by);
        assert_eq!(fresh.discarded_by_entity, cs.discarded_by_entity);
        assert_eq!(fresh.excavator_removed, cs.excavator_removed);
        assert_eq!(fresh.my_unconfirmed_spells, cs.my_unconfirmed_spells);
        assert_eq!(fresh.opp_unconfirmed_spells, cs.opp_unconfirmed_spells);
        let [cast] = fresh.pending_spell_casts.as_slice() else {
            panic!("待定施法应原样恢复一条：{:?}", fresh.pending_spell_casts);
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

    /// WCH-01：日志断点从同一局重打的 `CREATE_GAME` 起回放时，种入的身份让回放出的重连开局沿用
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

    /// 第十二轮 L4b：未来的时光流汇的两本账随 history 组无条件往返（召唤它的随从可能已离场，快照重放推不回来）。
    #[test]
    fn conflux_future_bindings_survive_reconnect_snapshot() {
        let mut cs = ConstructedSession::default();
        cs.conflux_latest_summon.insert(50, (7, "DRAGON_Y".into()));
        cs.conflux_hand_guess.insert(61, "DRAGON_X".into());
        cs.conflux_hand_guess.insert(63, "DRAGON_Y".into());
        let snap = capture_reconnect_snapshot(&cs, 0, None, &IndexMap::new());

        let mut fresh = ConstructedSession::default();
        let _ = restore_reconnect_snapshot(&mut fresh, &snap, None);
        assert_eq!(fresh.conflux_latest_summon, cs.conflux_latest_summon);
        assert_eq!(fresh.conflux_hand_guess, cs.conflux_hand_guess);
    }

    /// IR-A2-06-r1：牌库实体的创建者跟着卡组组走——卡组码一致才恢复；换了卡组不恢复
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
