//! `src/main/gameSession.ts` 的机械翻译：对局会话两块状态与其工厂。
//!
//! TS 侧 `emptyConstructedSession()` / `emptyBgSession()` 是「整体换新实例」的重置口径，
//! Rust 侧直接用 `Default`（字段一一对应，漏赋值由类型系统兜住，与 TS 的工厂同义）。
//!
//! # 保序说明（TS 依赖 `Map` 插入序的地方）
//!
//! 下列字段的遍历顺序进入 VM 或影响判定，必须用 [`IndexMap`] / [`IndexSet`]：
//!
//! | 字段 | 依赖点 |
//! | --- | --- |
//! | `created` | `deckVM.createdCards` 先按插入序建表再排序；同 cost 同名不会并列，插入序不外泄，但 `dynamicRelated(REV_246)` 的 fuzzy 集合按插入序去重 |
//! | `my_played` / `opp_played` | `oppVM.played`、`matchRecord.myPlayed`、Tess/Mixtape 生成池、协同签名 `oppDeckSig` 全部按插入序遍历 |
//! | `opp_hand` | `oppVM.hand` 按插入序建表，排序键 `(pos, turn)` 有并列（两张都无 `pos` 且同回合），**稳定排序下插入序即最终序** |
//! | `opp_summoned` | 同上，`oppVM.summoned` 排序键 `(cost, name)` 可并列 |
//! | `my_grave` / `opp_grave` | `graveVM` 与机制池按插入序遍历；`mechanicPoolCards` 的 `seen` 去重取**首次出现**的那张 |
//! | `minions_in_play` | `boardVM` 按插入序建表后按 `play_index` 稳定排序；`secretCtx` 计数与之无关 |
//! | `effects` | `effectsVM` 按插入序建表后按 `(kind, cost, name)` 稳定排序 |
//! | `entity_pos` / `my_hand` | `deckVM.mulliganHand`、`countHandWithRace` 按插入序遍历 |
//! | `active_secrets` | `fireSecretTrigger` 把 `[...keys()]` 存进 `pending_secret_elims`；`secretVM` 按插入序建候选集合数组 |
//! | `my_deck_debited` / `opp_deck_debited` | `replayDeckHistory` 按集合序逐个 `dec`，顺序影响「先扣哪张同名牌」 |
//! | `recent_discovers` | 超出上限时删**最早**插入的那条 |
//! | `opp_entries` | `oppVM.deck` 与 `oppDeckSig` 按插入序遍历 |
//! | `heroes` / `fatigue` / `corpses` / … | `resolveOppPid` 无候选时按插入序吸收 |

use indexmap::{IndexMap, IndexSet};

use crate::events::DiscoverChoice;
use crate::types::{DeckKnownSource, DeckPosition, GameVM, MatchTimelinePlay, OppHandOrigin};

use super::model::{BgBoardSnap, BgHeroEntry, BgMinionCombat, DeckEntry, EffectEntry, GraveEntry};

/// 对手手牌一条（TS `OppHandRec`）。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct OppHandRec {
    pub entity_id: i64,
    pub turn: i64,
    pub origin: OppHandOrigin,
    pub card_id: Option<String>,
    pub creator_card_id: Option<String>,
}

/// 一次发现会话（TS `DiscoverSession`，非导出接口）。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct DiscoverSession {
    pub choice_id: i64,
    pub player_id: Option<i64>,
    pub source_card_id: Option<String>,
    pub cards: Vec<DiscoverChoice>,
}

/// 牌库里身份已知的一张牌（TS `DeckKnownEntry`）。
#[derive(Debug, Clone, PartialEq)]
pub struct DeckKnownEntry {
    pub card_id: String,
    pub position: Option<DeckPosition>,
    pub source: DeckKnownSource,
}

/// 我方手牌「获得」标记（TS `{ cardId: string; foreign: boolean }`）。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct HandGained {
    pub card_id: String,
    pub foreign: bool,
}

/// 持有期施放的法术（TS `{ cardId: string; spells: string[] }`）。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct HeldSpellCasts {
    pub card_id: String,
    pub spells: Vec<String>,
}

/// 入手回合（TS `{ turn: number; fromMulligan: boolean }`）。
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct HandEnterTurn {
    pub turn: i64,
    pub from_mulligan: bool,
}

/// 隐藏离库挂账（TS `{ mine: boolean }`）。
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct PendingDeckExit {
    pub mine: bool,
}

/// 对手衍生/召唤计数（TS `{ count: number; creatorCardId?: string }`）。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct OppSummonedRec {
    pub count: i64,
    pub creator_card_id: Option<String>,
}

/// 场上随从登记（TS `{ controller, cardId, seq }`）。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MinionInPlay {
    pub controller: i64,
    pub card_id: String,
    pub seq: i64,
}

/// 构筑英雄血甲（TS `{ health?: number; damage: number; armor: number }`）。
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct HeroVitals {
    pub health: Option<i64>,
    pub damage: i64,
    pub armor: i64,
}

/// 任务进度缓存（TS `{ progress?: number; total?: number }`）。
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct QuestTagCache {
    pub progress: Option<i64>,
    pub total: Option<i64>,
}

/// 一次延迟落账的奥秘排除（TS `{ ids, targets, requireInPlayEntityId? }`）。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PendingSecretElim {
    pub ids: Vec<String>,
    pub targets: Vec<i64>,
    pub require_in_play_entity_id: Option<i64>,
}

/// 双方手牌 / 牌库计数（TS `cs.counts`）。
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Counts {
    pub my_hand: i64,
    pub my_deck: i64,
    pub opp_hand: i64,
    pub opp_deck: i64,
}

/// 对局元信息（TS `cs.meta`）。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct GameMeta {
    pub build_number: Option<i64>,
    pub game_type: Option<String>,
    pub format_type: Option<String>,
    pub scenario_id: Option<i64>,
}

/// 场上随从的布尔战斗关键词（TS `BoardFlag` 联合）。
///
/// TS 用 `Set<BoardFlag>`；这里用定长结构体：集合的**迭代序不外泄**
/// （`boardVMFrom` 按固定字段序逐个写 VM），所以不必 `IndexSet`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct BoardFlags {
    pub taunt: bool,
    pub divine_shield: bool,
    pub poisonous: bool,
    pub reborn: bool,
    pub windfury: bool,
    pub stealth: bool,
    pub frozen: bool,
    pub dormant: bool,
    pub lifesteal: bool,
    pub silenced: bool,
    pub immune: bool,
    pub cant_attack: bool,
}

impl BoardFlags {
    /// 日志标签 → 布尔关键词（TS `BOARD_TAG_FLAGS`；同义标签映到同一关键词）。
    /// 返回字段写入器；tag 不在表内返回 `None`。
    fn field_mut(&mut self, tag: &str) -> Option<&mut bool> {
        Some(match tag {
            "TAUNT" => &mut self.taunt,
            "DIVINE_SHIELD" => &mut self.divine_shield,
            "POISONOUS" | "VENOMOUS" => &mut self.poisonous,
            "REBORN" => &mut self.reborn,
            "WINDFURY" | "MEGA_WINDFURY" => &mut self.windfury,
            "STEALTH" => &mut self.stealth,
            "FROZEN" => &mut self.frozen,
            "DORMANT" => &mut self.dormant,
            "LIFESTEAL" => &mut self.lifesteal,
            "SILENCED" => &mut self.silenced,
            "IMMUNE" => &mut self.immune,
            "CANT_ATTACK" => &mut self.cant_attack,
            _ => return None,
        })
    }

    /// 该标签是否在 `BOARD_TAG_FLAGS` 表内。
    #[must_use]
    pub fn known_tag(tag: &str) -> bool {
        Self::default().field_mut(tag).is_some()
    }

    /// 置位 / 清位；tag 不在表内时什么都不做并返回 `false`。
    pub fn set_tag(&mut self, tag: &str, on: bool) -> bool {
        match self.field_mut(tag) {
            Some(slot) => {
                *slot = on;
                true
            }
            None => false,
        }
    }
}

/// 单个场上随从的战斗状态（TS `BoardEntityState`）。
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct BoardEntityState {
    /// ATK 标签的控制者（怒风等按边计数要它）。
    pub controller: Option<i64>,
    pub atk: Option<i64>,
    pub health: Option<i64>,
    pub damage: Option<i64>,
    pub flags: BoardFlags,
}

/// 取（必要时新建）某实体的场面状态（TS `boardEntityState`）。
pub fn board_entity_state(
    board: &mut IndexMap<i64, BoardEntityState>,
    entity_id: i64,
) -> &mut BoardEntityState {
    board.entry(entity_id).or_default()
}

/// 构筑对局会话（TS `ConstructedSession`）。字段名逐个 snake_case 转写，顺序同 TS。
#[derive(Debug, Clone, Default)]
pub struct ConstructedSession {
    pub my_player_id: i64,
    pub pending: Vec<crate::events::PowerEvent>,
    pub pending_head: usize,
    pub created: IndexMap<String, i64>,
    pub my_played: IndexMap<String, i64>,
    pub opp_played: IndexMap<String, i64>,
    pub play_timeline: Vec<MatchTimelinePlay>,
    /// `play_timeline` 已丢过最早的记录（L9）。
    pub play_timeline_truncated: bool,
    pub opp_premium: IndexMap<String, i64>,
    pub opp_summoned: IndexMap<String, OppSummonedRec>,
    pub entity_pos: IndexMap<i64, i64>,
    pub opp_entries: IndexMap<i64, DeckEntry>,
    /// cardId → 对手导入卡组 dbf（`None` 值 = 负缓存）；`opp_entries` 变更时须清空（T-08）。
    pub opp_dbf_by_card_id: IndexMap<String, Option<i64>>,
    pub opp_deck_imported: bool,
    pub opp_deck_model_tainted: bool,
    pub opp_hand: IndexMap<i64, OppHandRec>,
    pub mulligan_count: i64,
    pub opening_coin_play: Option<crate::types::CoinPlay>,
    pub my_hand_gained: IndexMap<i64, HandGained>,
    pub my_hand: IndexMap<i64, String>,
    pub held_spell_casts: IndexMap<i64, HeldSpellCasts>,
    pub reconnect_held_replay: IndexSet<i64>,
    /// 合成重连时对手手牌来源快照。
    pub reconnect_opp_hand_replay: IndexMap<i64, OppHandRec>,
    /// 合成重连时我方手牌「获得」快照（T-01）。
    pub reconnect_my_hand_gained_replay: IndexMap<i64, HandGained>,
    /// 本局 localPlayer 由 tracker 弱启发解析（L-23）。
    pub local_heuristic: bool,
    /// 弱启发结论与解析器随后给出的 localPlayer 不一致（L-23）。
    pub local_heuristic_conflict: bool,
    /// 最近几次发现会话（choiceId → 会话），供迟到的 EntitiesChosen 归因（T-14）。
    pub recent_discovers: IndexMap<i64, DiscoverSession>,
    pub fizzle_snapshot: Option<Vec<String>>,
    pub last_battlecry_card_id: Option<String>,
    pub pending_deck_exit: IndexMap<i64, PendingDeckExit>,
    pub my_deck_origin: IndexMap<i64, String>,
    pub opp_deck_origin: IndexMap<i64, String>,
    pub my_deck_debited: IndexSet<i64>,
    pub opp_deck_debited: IndexSet<i64>,
    pub my_deck_generated: IndexSet<i64>,
    pub opp_deck_generated: IndexSet<i64>,
    /// 牌库中身份已知的牌（L3/L4），按实体 id 索引。
    pub my_deck_known: IndexMap<i64, DeckKnownEntry>,
    pub opp_deck_known: IndexMap<i64, DeckKnownEntry>,
    pub heroes: IndexMap<i64, String>,
    pub counts: Counts,
    pub game: GameVM,
    pub meta: GameMeta,
    pub my_name: Option<String>,
    pub opp_name: Option<String>,
    pub match_source_key: Option<String>,
    pub active_secrets: IndexMap<i64, IndexSet<String>>,
    pub secret_creators: IndexMap<i64, String>,
    /// 我方奥秘被偷后身份仍已知：entityId → cardId。
    pub opp_known_secrets: IndexMap<i64, String>,
    pub secret_manual_excluded: IndexSet<String>,
    pub pending_secret_elims: Vec<PendingSecretElim>,
    pub my_cards_played_this_turn: i64,
    pub opp_cards_played_this_turn: i64,
    pub my_cards_drawn_this_turn: i64,
    pub opp_cards_drawn_this_turn: i64,
    pub my_spells_this_turn: i64,
    pub opp_spells_this_turn: i64,
    pub my_spells_last_turn: i64,
    pub opp_spells_last_turn: i64,
    pub my_elementals_this_turn: i64,
    pub opp_elementals_this_turn: i64,
    pub my_elementals_last_turn: i64,
    pub opp_elementals_last_turn: i64,
    pub overload_owed: IndexMap<i64, i64>,
    pub overload_locked: IndexMap<i64, i64>,
    pub discover: Option<DiscoverSession>,
    pub forged_entities: IndexSet<i64>,
    pub turns_in_hand: IndexMap<i64, i64>,
    pub stolen_hand: IndexSet<i64>,
    pub ench_parent: IndexMap<i64, i64>,
    pub ench_cards: IndexMap<i64, String>,
    pub opp_hand_buffs: IndexMap<i64, IndexMap<i64, String>>,
    pub player_names: IndexMap<i64, String>,
    pub my_hand_enter_turn: IndexMap<i64, HandEnterTurn>,
    pub my_dragons_played: i64,
    pub opp_dragons_played: i64,
    pub my_class_played: i64,
    pub opp_class_played: i64,
    /// 本局英雄攻击次数。
    pub my_hero_attacks: i64,
    pub opp_hero_attacks: i64,
    /// 本局在己方回合内英雄受到的伤害合计。
    pub my_damage_on_turn: i64,
    pub opp_damage_on_turn: i64,
    /// 本局洗入牌库的牌数。
    pub my_shuffled: i64,
    pub opp_shuffled: i64,
    /// 本局地标使用次数。
    pub my_locations_used: i64,
    pub opp_locations_used: i64,
    /// 本局我方发现次数。
    pub my_discovers: i64,
    /// 已完成回合中连续打出元素的回合数。
    pub my_elemental_streak: i64,
    pub opp_elemental_streak: i64,
    /// 本局进场随从按种族/衍生物计数。
    pub my_dragons_summoned: i64,
    pub opp_dragons_summoned: i64,
    pub my_pirates_summoned: i64,
    pub opp_pirates_summoned: i64,
    pub my_treants: i64,
    pub opp_treants: i64,
    pub my_earthen_golems: i64,
    pub opp_earthen_golems: i64,
    /// 本局打出法术实际花费法力合计。
    pub my_spell_mana: i64,
    pub opp_spell_mana: i64,
    /// 本局打出的非起始卡组牌。
    pub my_not_in_deck_played: i64,
    pub opp_not_in_deck_played: i64,
    /// 玩家标签 OVERLOAD_THIS_GAME。
    pub overload_this_game: IndexMap<i64, i64>,
    /// 我方手牌实体的创建者卡牌 id。
    pub my_hand_creator: IndexMap<i64, String>,
    pub corpses: IndexMap<i64, i64>,
    pub corpses_spent: IndexMap<i64, i64>,
    pub excavate_tier: IndexMap<i64, i64>,
    pub max_resources: IndexMap<i64, i64>,
    pub hero_power_used: IndexMap<i64, i64>,
    pub jade_golem: IndexMap<i64, i64>,
    pub invoke_count: IndexMap<i64, i64>,
    pub cthun_atk_buff: IndexMap<i64, i64>,
    pub cthun_hp_buff: IndexMap<i64, i64>,
    pub cthun_eye: IndexMap<i64, i64>,
    pub cthun_body: IndexMap<i64, i64>,
    pub cthun_maw: IndexMap<i64, i64>,
    pub cthun_heart: IndexMap<i64, i64>,
    pub script_data_num1: IndexMap<i64, i64>,
    pub script_data_num2: IndexMap<i64, i64>,
    pub imbue: IndexMap<i64, i64>,
    pub starship_discount: IndexMap<i64, i64>,
    pub titan_used1: IndexMap<i64, i64>,
    pub titan_used2: IndexMap<i64, i64>,
    pub titan_used3: IndexMap<i64, i64>,
    pub hero_vitals: IndexMap<i64, HeroVitals>,
    /// 当前写入 `hero_vitals` 的英雄实体；换英雄时整份重置。
    pub hero_entity_id: IndexMap<i64, i64>,
    pub extra_turn_candidate: bool,
    pub current_player_at_turn: i64,
    pub minions_in_play: IndexMap<i64, MinionInPlay>,
    pub unknown_type_in_play: IndexMap<i64, i64>,
    /// 场上随从的战斗状态，按实体聚合。
    pub board: IndexMap<i64, BoardEntityState>,
    pub mana: IndexMap<i64, i64>,
    pub mana_used: IndexMap<i64, i64>,
    pub hero_atk: IndexMap<i64, i64>,
    pub spell_power: IndexMap<i64, i64>,
    pub weapon_atk: IndexMap<i64, i64>,
    pub entity_cost: IndexMap<i64, i64>,
    pub my_secret_cards: IndexMap<i64, String>,
    pub play_seq: i64,
    pub pending_drop_warned: bool,
    pub pending_overflowed: bool,
    pub my_grave: IndexMap<String, GraveEntry>,
    pub opp_grave: IndexMap<String, GraveEntry>,
    pub death_seq: i64,
    pub fatigue: IndexMap<i64, i64>,
    pub my_minions_died: i64,
    pub opp_minions_died: i64,
    pub my_minions_died_this_turn: i64,
    pub opp_minions_died_this_turn: i64,
    pub my_spell_schools: IndexMap<String, i64>,
    pub opp_spell_schools: IndexMap<String, i64>,
    pub my_cards_drawn: i64,
    pub opp_cards_drawn: i64,
    pub my_think_ms: i64,
    pub opp_think_ms: i64,
    pub turn_start_wall: i64,
    pub effects: IndexMap<i64, EffectEntry>,
    pub quest_tag_cache: IndexMap<i64, QuestTagCache>,
}

/// 战棋会话（TS `BgSession`）。本包只负责**持有**它并交给 [`super::bg_api::BgOps`]；
/// 具体行为属 W1-bg。
#[derive(Debug, Clone, Default)]
pub struct BgSession {
    pub bg_mode: bool,
    pub heroes_bg: IndexMap<i64, BgHeroEntry>,
    pub bg_player_hero: IndexMap<i64, i64>,
    pub bg_my_hero_eid: i64,
    pub bg_next_opp_pid: i64,
    pub bg_team_by_pid: IndexMap<i64, i64>,
    pub bg_board_buf: IndexMap<i64, crate::types::BgBoardCardVM>,
    pub bg_duo_board_buf: IndexMap<i64, IndexMap<i64, crate::types::BgBoardCardVM>>,
    pub bg_duo_observed_pids: IndexSet<i64>,
    pub bg_duo_combat_boards: IndexMap<i64, BgBoardSnap>,
    pub bg_board_collecting: bool,
    pub bg_board_frozen: bool,
    pub bg_triples_frozen: bool,
    pub bg_play_pos: IndexMap<i64, i64>,
    pub bg_board_snap_turn: i64,
    pub bg_board_owner_pid: i64,
    pub bg_last_combat_opp_pid: i64,
    pub bg_last_board_global: Vec<crate::types::BgBoardCardVM>,
    pub bg_last_board_global_known: bool,
    pub bg_boards_global: Vec<BgBoardSnap>,
    pub bg_my_play_minions: IndexMap<i64, BgPlayMinion>,
    pub bg_triples_near: Vec<crate::types::BgCardRefVM>,
    pub bg_premium_entities: IndexSet<i64>,
    pub bg_hand_types: IndexMap<i64, String>,
    pub bg_minion_combat: IndexMap<i64, BgMinionCombat>,
    pub my_combat_board: Option<BgBoardSnap>,
    pub bg_sim_result: Option<crate::types::BgSimResultVM>,
    pub bg_duo_data_ready: bool,
    pub bg_sim_unsupported_reason: Option<crate::types::BgSimUnsupportedReason>,
    pub bg_sim_unknown_inputs: Vec<crate::types::BgSimUnknownInput>,
    pub bg_dark_gift_seen: bool,
    pub bg_sim_tiers: Option<crate::types::BgSimTiersVM>,
    pub bg_anomaly_card_id: Option<String>,
    pub bg_my_trinkets: IndexMap<i64, String>,
    pub bg_pending_trinkets: IndexMap<i64, IndexMap<i64, String>>,
    pub bg_seen_races: IndexSet<String>,
    pub bg_available_races: IndexSet<String>,
    pub bg_pool_seen: IndexMap<String, i64>,
    pub bg_pool_counted: IndexSet<i64>,
    pub bg_pool_held: IndexMap<i64, BgPoolHold>,
    pub bg_gold: IndexMap<i64, i64>,
    pub bg_gold_next: IndexMap<i64, i64>,
    pub bg_blood_gem_atk: IndexMap<i64, i64>,
    pub bg_blood_gem_health: IndexMap<i64, i64>,
    pub bg_hp_curve: Vec<crate::types::BgHpCurvePointVM>,
    pub bg_shop: IndexMap<i64, BgPlayMinion>,
    pub bg_hero_power_by_pid: IndexMap<i64, BgHeroPower>,
    pub bg_quest_reward_eids: IndexMap<i64, BgQuestReward>,
    pub bg_hero_picks: IndexMap<i64, String>,
    pub bg_global_counts: BgGlobalCounts,
}

/// TS `{ cardId: string; name: string; cost: number }`（`bgMyPlayMinions` / `bgShop` 的值）。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct BgPlayMinion {
    pub card_id: String,
    pub name: String,
    pub cost: i64,
}

/// TS `{ base: string; copies: number }`。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct BgPoolHold {
    pub base: String,
    pub copies: i64,
}

/// TS `{ cardId: string; entityId: number; exhausted?: boolean }`。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct BgHeroPower {
    pub card_id: String,
    pub entity_id: i64,
    pub exhausted: Option<bool>,
}

/// TS `{ pid: number; cardId: string }`。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct BgQuestReward {
    pub pid: i64,
    pub card_id: String,
}

/// TS `BgSession.bgGlobalCounts`。
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct BgGlobalCounts {
    pub golden_played: i64,
    pub pirates_played: i64,
    pub beasts_played: i64,
    pub tavern_spells_game: i64,
    pub turn: i64,
    pub cards_played_turn: i64,
    pub elementals_played_turn: i64,
    pub tavern_spells_turn: i64,
}

#[cfg(test)]
mod tests {
    use super::{board_entity_state, BoardFlags, ConstructedSession};
    use indexmap::IndexMap;

    #[test]
    fn empty_session_matches_ts_factory_defaults() {
        let cs = ConstructedSession::default();
        assert_eq!(cs.my_player_id, 0);
        assert!(!cs.game.in_game);
        assert_eq!(cs.game.turn, 0);
        assert!(!cs.game.my_turn);
        assert!((cs.game.my_think_sec - 0.0).abs() < f64::EPSILON);
        assert!(cs.created.is_empty());
        assert!(cs.discover.is_none());
        assert!(cs.fizzle_snapshot.is_none());
    }

    #[test]
    fn board_tag_flags_map_synonyms() {
        let mut f = BoardFlags::default();
        assert!(f.set_tag("VENOMOUS", true));
        assert!(f.poisonous);
        assert!(f.set_tag("MEGA_WINDFURY", true));
        assert!(f.windfury);
        assert!(!f.set_tag("NOT_A_FLAG", true));
        assert!(f.set_tag("VENOMOUS", false));
        assert!(!f.poisonous);
    }

    #[test]
    fn board_entity_state_creates_on_demand() {
        let mut board = IndexMap::new();
        board_entity_state(&mut board, 7).atk = Some(3);
        assert_eq!(board.get(&7).and_then(|s| s.atk), Some(3));
        assert_eq!(board.len(), 1);
        board_entity_state(&mut board, 7).health = Some(4);
        assert_eq!(board.len(), 1);
    }
}
