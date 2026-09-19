//! `src/main/trackerModel.ts` 的机械翻译：会话之外的纯数据结构与纯函数。

use indexmap::{IndexMap, IndexSet};

use crate::cards_db::{CardData, CardsDb};
use crate::collate::{compare_card_name, compare_key};
use crate::types::{
    DeckKnownCardVM, DeckPosition, DeckPositionNamed, EffectKind, GameVM, GraveKind,
    SpellSchoolCountVM, UnsupportedMode,
};

use super::session::DeckKnownEntry;

/// 我方 / 对手卡组里的一条（TS `DeckEntry`）。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct DeckEntry {
    pub dbf_id: i64,
    pub initial: i64,
    pub remaining: i64,
    pub premium: Option<i64>,
}

/// 墓地一条（TS `GraveEntry`）。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct GraveEntry {
    pub card_id: String,
    pub count: i64,
    pub kind: GraveKind,
    pub died_turns: Option<Vec<i64>>,
    pub last_seq: Option<i64>,
}

/// 场上持续物一条（TS `EffectEntry`）。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct EffectEntry {
    pub entity_id: i64,
    pub card_id: String,
    pub controller: i64,
    pub kind: EffectKind,
    pub progress: Option<i64>,
    pub total: Option<i64>,
    pub durability: Option<i64>,
    pub damage: Option<i64>,
    pub atk: Option<i64>,
    pub cooldown: Option<i64>,
}

/// 战棋阵容快照（TS `BgBoardSnap`）。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct BgBoardSnap {
    pub turn: i64,
    pub cards: Vec<crate::types::BgBoardCardVM>,
}

/// 战棋随从战斗状态（TS `BgMinionCombat`）。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct BgMinionCombat {
    pub atk: i64,
    pub health: i64,
    pub damage: i64,
    pub taunt: Option<bool>,
    pub divine_shield: Option<bool>,
    pub poisonous: Option<bool>,
    pub venomous: Option<bool>,
    pub windfury: Option<bool>,
    pub windfury_own: Option<bool>,
    pub reborn: Option<bool>,
    pub cleave: Option<bool>,
    pub mega_windfury: Option<bool>,
}

/// 战棋英雄条目（TS `BgHeroEntry`）。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct BgHeroEntry {
    pub entity_id: i64,
    pub player_id: i64,
    pub hero_card_id: String,
    pub health: i64,
    pub health_known: Option<bool>,
    pub armor: i64,
    pub damage: i64,
    pub tech_level: Option<i64>,
    pub place: Option<i64>,
    pub is_next_opponent: Option<bool>,
    pub last_board: Option<Vec<crate::types::BgBoardCardVM>>,
    pub boards: Option<Vec<BgBoardSnap>>,
    pub trinkets: Option<Vec<BgHeroTrinket>>,
    pub tier_ups: Option<Vec<crate::types::BgTierUpVM>>,
}

/// TS `BgHeroEntry.trinkets[]`：`{ entityId; cardId }`。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct BgHeroTrinket {
    pub entity_id: i64,
    pub card_id: String,
}

/// TS `BG_BOARDS_MAX`。
pub const BG_BOARDS_MAX: usize = 6;

/// TS `MAX_PENDING`：localPlayer 未解析时的事件环形缓冲上限。
pub const MAX_PENDING: usize = 4000;

/// 不占随从格的 CARDTYPE（TS `NON_BOARD_OCCUPANCY_TYPES`）。
pub const NON_BOARD_OCCUPANCY_TYPES: [&str; 8] = [
    "WEAPON",
    "HERO",
    "HERO_POWER",
    "SPELL",
    "ENCHANTMENT",
    "GAME",
    "PLAYER",
    "LOCATION",
];

/// 该 CARDTYPE 是否不占随从格。
#[must_use]
pub fn is_non_board_occupancy_type(card_type: &str) -> bool {
    NON_BOARD_OCCUPANCY_TYPES.contains(&card_type)
}

/// 墓地条目排序权重（TS `GRAVE_KIND_ORDER`）。
#[must_use]
pub fn grave_kind_order(kind: GraveKind) -> i64 {
    match kind {
        GraveKind::Died => 0,
        GraveKind::Discarded => 1,
        GraveKind::Milled => 2,
    }
}

/// 持续物排序权重（TS `EFFECT_KIND_ORDER`）。
#[must_use]
pub fn effect_kind_order(kind: EffectKind) -> i64 {
    match kind {
        EffectKind::Weapon => 0,
        EffectKind::Quest => 1,
        EffectKind::Location => 2,
    }
}

/// 战棋对局类型（TS `isBattlegroundsType`，实现在 `src/shared/matches.ts`）。
#[must_use]
pub fn is_battlegrounds_type(game_type: Option<&str>) -> bool {
    game_type.is_some_and(|gt| gt.starts_with("GT_BATTLEGROUNDS"))
}

/// 不记战绩的对局类型（TS `isUnrecordedGameType`）。
#[must_use]
pub fn is_unrecorded_game_type(game_type: Option<&str>) -> bool {
    let Some(gt) = game_type else { return false };
    if gt.is_empty() {
        return false;
    }
    gt == "GT_VS_AI"
        || gt == "GT_TUTORIAL"
        || gt.ends_with("_AI")
        || gt.contains("_VS_AI")
        || gt.contains("_AI_VS_")
}

/// 日志不可完整跟踪的模式（TS `unsupportedGameMode`）。
#[must_use]
pub fn unsupported_game_mode(game_type: Option<&str>) -> Option<UnsupportedMode> {
    game_type
        .filter(|gt| gt.starts_with("GT_MERCENARIES"))
        .map(|_| UnsupportedMode::Mercenaries)
}

/// 战棋英雄有效生命（TS `bgTagEffectiveHealth`）。
#[must_use]
pub fn bg_tag_effective_health(
    health: i64,
    damage: i64,
    armor: i64,
    health_known: bool,
) -> Option<i64> {
    if !health_known || health <= 0 {
        return None;
    }
    let effective = health - damage + armor;
    (effective > 0).then_some(effective)
}

/// 战绩是否落库（TS `shouldPersistMatch`）。
#[must_use]
pub fn should_persist_match(game_type: Option<&str>, record_friendly_matches: bool) -> bool {
    game_type != Some("GT_VS_FRIEND") || record_friendly_matches
}

/// `power-lines` 的 `catchupFinal` 归一（TS `powerCatchupFinal`）。
#[must_use]
pub fn power_catchup_final(catchup_final: Option<bool>) -> bool {
    catchup_final == Some(true)
}

/// 空 `GameVM`（TS `emptyGame`）。
#[must_use]
pub fn empty_game(in_game: bool) -> GameVM {
    GameVM {
        in_game,
        turn: 0,
        my_turn: false,
        my_think_sec: 0.0,
        opp_think_sec: 0.0,
        ..GameVM::default()
    }
}

/// 学派计数表 → 列表（TS `schoolsToList`；按键的码点序）。
#[must_use]
pub fn schools_to_list(m: &IndexMap<String, i64>) -> Vec<SpellSchoolCountVM> {
    let mut out: Vec<SpellSchoolCountVM> = m
        .iter()
        .map(|(school, count)| SpellSchoolCountVM {
            school: school.clone(),
            count: *count,
        })
        .collect();
    out.sort_by(|a, b| compare_key(&a.school, &b.school));
    out
}

/// 备牌区剩余（TS `sideboardRemaining`）。
#[must_use]
pub fn sideboard_remaining(initial: i64, played: i64) -> i64 {
    (initial - played.max(0)).max(0)
}

const QUEST_MECHANICS: [&str; 3] = ["QUEST", "QUESTLINE", "SIDEQUEST"];

fn has_quest_mechanic(card: &CardData) -> bool {
    card.mechanics
        .as_ref()
        .is_some_and(|m| m.iter().any(|x| QUEST_MECHANICS.contains(&x.as_str())))
}

/// 真·奥秘：SPELL + SECRET 且不带任务机制。查不到不当奥秘（TS `isHsSecretCard`）。
#[must_use]
pub fn is_hs_secret_card(card: Option<&CardData>) -> bool {
    let Some(card) = card else { return false };
    if has_quest_mechanic(card) {
        return false;
    }
    card.card_type.as_deref() == Some("SPELL") && card.has_mechanic("SECRET")
}

/// SECRET 区里的任务 / 任务线（TS `isHsSecretZoneQuest`）。
#[must_use]
pub fn is_hs_secret_zone_quest(card: Option<&CardData>) -> bool {
    let Some(card) = card else { return false };
    if has_quest_mechanic(card) {
        return true;
    }
    card.card_type.as_deref() == Some("SPELL")
        && card.rarity.as_deref() == Some("LEGENDARY")
        && !card.has_mechanic("SECRET")
}

/// 对局中（重新）导入卡组后按本局历史近似重算 remaining（TS `replayDeckHistory`）。
///
/// 返回走的是哪条路径，便于测试与排查。
pub fn replay_deck_history(
    debited: &IndexSet<i64>,
    generated: &IndexSet<i64>,
    origins: &IndexMap<i64, String>,
    played: &IndexMap<String, i64>,
    grave: &IndexMap<String, GraveEntry>,
    hand_from_deck: &[String],
    mut dec: impl FnMut(&str, i64),
) -> ReplayPath {
    if !debited.is_empty() {
        for eid in debited {
            if generated.contains(eid) {
                continue;
            }
            if let Some(card_id) = origins.get(eid) {
                if !card_id.is_empty() {
                    dec(card_id, 1);
                }
            }
        }
        return ReplayPath::Entity;
    }
    for (card_id, n) in played {
        dec(card_id, *n);
    }
    for g in grave.values() {
        if matches!(g.kind, GraveKind::Milled | GraveKind::Discarded) {
            dec(&g.card_id, g.count);
        }
    }
    for card_id in hand_from_deck {
        dec(card_id, 1);
    }
    ReplayPath::Fallback
}

/// [`replay_deck_history`] 走的路径（TS 的 `'entity' | 'fallback'`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplayPath {
    /// 观察到实体级 DECK 事件，按离库实体逐张扣。
    Entity,
    /// 兼容旧 / 不完整追赶日志的近似路径。
    Fallback,
}

/// 我方卡组条目 + `cardId → dbf` 记忆化表的单写端（TS `DeckIndex`，T-08）。
///
/// 不变量：条目成员变化（`add` / `clear`）必然清缓存；卡库变化（`invalidate_lookup`）只清缓存。
#[derive(Debug, Default)]
pub struct DeckIndex {
    map: IndexMap<i64, DeckEntry>,
    /// cardId → 当前卡组 dbf（`Some(None)` = 负缓存）。
    by_card_id: IndexMap<String, Option<i64>>,
}

impl DeckIndex {
    /// 只读视图（形状仍是有序表，供既有宿主接口遍历）。
    #[must_use]
    pub fn entries(&self) -> &IndexMap<i64, DeckEntry> {
        &self.map
    }

    /// 可写视图。只许改 `remaining` / `premium`（成员未变不违反不变量）。
    pub fn entries_mut(&mut self) -> &mut IndexMap<i64, DeckEntry> {
        &mut self.map
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.map.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    #[must_use]
    pub fn get(&self, dbf: i64) -> Option<&DeckEntry> {
        self.map.get(&dbf)
    }

    pub fn get_mut(&mut self, dbf: i64) -> Option<&mut DeckEntry> {
        self.map.get_mut(&dbf)
    }

    #[must_use]
    pub fn has(&self, dbf: i64) -> bool {
        self.map.contains_key(&dbf)
    }

    pub fn values(&self) -> impl Iterator<Item = &DeckEntry> {
        self.map.values()
    }

    /// 追加 `count` 张（同 dbf 合并）。
    pub fn add(&mut self, dbf: i64, count: i64) {
        match self.map.get_mut(&dbf) {
            Some(cur) => {
                cur.initial += count;
                cur.remaining += count;
            }
            None => {
                self.map.insert(
                    dbf,
                    DeckEntry {
                        dbf_id: dbf,
                        initial: count,
                        remaining: count,
                        premium: None,
                    },
                );
            }
        }
        self.by_card_id.clear();
    }

    pub fn clear(&mut self) {
        self.map.clear();
        self.by_card_id.clear();
    }

    /// 卡库异步加载 / 换语言：别名可见性变了，负缓存必须作废。
    pub fn invalidate_lookup(&mut self) {
        self.by_card_id.clear();
    }

    /// 记忆化的 `cardId → dbf`（TS `dbfOf`）。
    ///
    /// TS 把 `lookup` 作为闭包参数传进来；Rust 侧直接吃 [`CardsDb`]，
    /// 免得同时可变借 `DeckIndex`、不可变借闭包里的 `DeckIndex::entries`。
    pub fn dbf_of(&mut self, cards: &dyn CardsDb, card_id: &str) -> Option<i64> {
        if card_id.is_empty() {
            return None;
        }
        if let Some(cached) = self.by_card_id.get(card_id) {
            return *cached;
        }
        let found = lookup_dbf_in(cards, card_id, &self.map);
        self.by_card_id.insert(card_id.to_string(), found);
        found
    }

    /// `cardId` 对应的卡组条目（TS `entryOf`）。
    pub fn entry_of_mut(&mut self, cards: &dyn CardsDb, card_id: &str) -> Option<&mut DeckEntry> {
        let dbf = self.dbf_of(cards, card_id)?;
        self.map.get_mut(&dbf)
    }

    /// 测试用：缓存条目数。
    #[must_use]
    pub fn debug_lookup_size(&self) -> usize {
        self.by_card_id.len()
    }

    /// 测试用：缓存里的值（外层 `None` = 未缓存，内层 `None` = 负缓存）。
    #[must_use]
    pub fn debug_lookup_get(&self, card_id: &str) -> Option<Option<i64>> {
        self.by_card_id.get(card_id).copied()
    }
}

/// 卡组条目查找：优先 dbfId，变体按名字兜底（TS `CsOps.lookupDbfIn`）。
#[must_use]
pub fn lookup_dbf_in(
    cards: &dyn CardsDb,
    card_id: &str,
    entries: &IndexMap<i64, DeckEntry>,
) -> Option<i64> {
    let card = cards.get_by_alias(card_id)?;
    if card.dbf_id != 0 && entries.contains_key(&card.dbf_id) {
        return Some(card.dbf_id);
    }
    // 变体卡（如核心系列 / 签名版）兜底：按名字匹配
    let name = card.name.clone();
    for dbf in entries.keys() {
        if let Some(c) = cards.get_by_dbf(*dbf) {
            if c.name == name {
                return Some(*dbf);
            }
        }
    }
    None
}

/// 把牌库已知牌表转成 VM（TS `deckKnownVMs`，L3/L4）。
#[must_use]
pub fn deck_known_vms(
    known: &IndexMap<i64, DeckKnownEntry>,
    cards: &dyn CardsDb,
) -> Vec<DeckKnownCardVM> {
    let mut out: Vec<DeckKnownCardVM> = Vec::new();
    for entry in known.values() {
        if entry.card_id.is_empty() {
            continue;
        }
        let card = cards.get_by_alias(&entry.card_id);
        out.push(DeckKnownCardVM {
            card_id: entry.card_id.clone(),
            name: card.map_or_else(|| entry.card_id.clone(), |c| c.name.clone()),
            cost: card.map_or(0, |c| c.cost),
            rarity: card.and_then(|c| c.rarity.clone()),
            source: entry.source,
            position: entry.position,
            ..DeckKnownCardVM::default()
        });
    }
    out.sort_by(|a, b| {
        deck_known_order(a.position)
            .cmp(&deck_known_order(b.position))
            .then(a.cost.cmp(&b.cost))
            .then_with(|| compare_card_name(&a.name, &b.name))
    });
    out
}

/// TS `Number.MAX_SAFE_INTEGER`。排序权重用它当「位置未知」的哨兵。
const MAX_SAFE_INTEGER: i64 = 9_007_199_254_740_991;

/// 排序权重：牌库顶最前、牌库底最后，中间按原始序号（TS `deckKnownOrder`）。
fn deck_known_order(position: Option<DeckPosition>) -> i64 {
    match position {
        Some(DeckPosition::Named(DeckPositionNamed::Top)) => -1,
        Some(DeckPosition::Named(DeckPositionNamed::Bottom)) => MAX_SAFE_INTEGER,
        Some(DeckPosition::Index(n)) => n,
        None => MAX_SAFE_INTEGER - 1,
    }
}

/// 牌库顶 / 底的已知牌（TS `knownAtDeckEdge`，L4）。
#[must_use]
pub fn known_at_deck_edge(
    cards: &[DeckKnownCardVM],
    edge: DeckPositionNamed,
) -> Vec<DeckKnownCardVM> {
    cards
        .iter()
        .filter(|c| c.position == Some(DeckPosition::Named(edge)))
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{
        bg_tag_effective_health, effect_kind_order, grave_kind_order, is_battlegrounds_type,
        is_unrecorded_game_type, power_catchup_final, replay_deck_history, schools_to_list,
        should_persist_match, sideboard_remaining, unsupported_game_mode, GraveEntry, ReplayPath,
    };
    use crate::types::{EffectKind, GraveKind, UnsupportedMode};
    use indexmap::{IndexMap, IndexSet};

    #[test]
    fn game_type_predicates_match_ts() {
        assert!(is_battlegrounds_type(Some("GT_BATTLEGROUNDS_DUO")));
        assert!(!is_battlegrounds_type(Some("GT_RANKED")));
        assert!(!is_battlegrounds_type(None));

        assert!(is_unrecorded_game_type(Some("GT_VS_AI")));
        assert!(is_unrecorded_game_type(Some("GT_TUTORIAL")));
        assert!(is_unrecorded_game_type(Some("GT_ARENA_AI")));
        assert!(is_unrecorded_game_type(Some("GT_X_VS_AI_Y")));
        assert!(is_unrecorded_game_type(Some("GT_AI_VS_X")));
        assert!(!is_unrecorded_game_type(Some("GT_RANKED")));
        assert!(!is_unrecorded_game_type(None));

        assert_eq!(
            unsupported_game_mode(Some("GT_MERCENARIES_PVP")),
            Some(UnsupportedMode::Mercenaries)
        );
        assert_eq!(unsupported_game_mode(Some("GT_RANKED")), None);
    }

    #[test]
    fn bg_effective_health_hides_unknown_and_dead() {
        assert_eq!(bg_tag_effective_health(30, 5, 2, true), Some(27));
        assert_eq!(bg_tag_effective_health(30, 40, 0, true), None);
        assert_eq!(bg_tag_effective_health(30, 0, 0, false), None);
        assert_eq!(bg_tag_effective_health(0, 0, 5, true), None);
    }

    #[test]
    fn misc_pure_helpers() {
        assert_eq!(sideboard_remaining(3, 5), 0);
        assert_eq!(sideboard_remaining(3, -1), 3);
        assert_eq!(sideboard_remaining(3, 1), 2);
        assert!(!should_persist_match(Some("GT_VS_FRIEND"), false));
        assert!(should_persist_match(Some("GT_VS_FRIEND"), true));
        assert!(should_persist_match(Some("GT_RANKED"), false));
        assert!(power_catchup_final(Some(true)));
        assert!(!power_catchup_final(Some(false)));
        assert!(!power_catchup_final(None));
        assert_eq!(grave_kind_order(GraveKind::Milled), 2);
        assert_eq!(effect_kind_order(EffectKind::Location), 2);
    }

    #[test]
    fn schools_sort_by_code_point() {
        let mut m = IndexMap::new();
        m.insert("FIRE".to_string(), 2);
        m.insert("ARCANE".to_string(), 1);
        let list = schools_to_list(&m);
        assert_eq!(list[0].school, "ARCANE");
        assert_eq!(list[1].school, "FIRE");
    }

    #[test]
    fn replay_prefers_entity_path_when_debited() {
        let mut debited = IndexSet::new();
        debited.insert(1);
        debited.insert(2);
        let mut generated = IndexSet::new();
        generated.insert(2);
        let mut origins = IndexMap::new();
        origins.insert(1, "A".to_string());
        origins.insert(2, "B".to_string());
        let mut hits: Vec<(String, i64)> = Vec::new();
        let path = replay_deck_history(
            &debited,
            &generated,
            &origins,
            &IndexMap::new(),
            &IndexMap::new(),
            &[],
            |id, n| hits.push((id.to_string(), n)),
        );
        assert_eq!(path, ReplayPath::Entity);
        assert_eq!(hits, vec![("A".to_string(), 1)]);
    }

    #[test]
    fn replay_fallback_counts_played_milled_discarded_and_hand() {
        let mut played = IndexMap::new();
        played.insert("P".to_string(), 2);
        let mut grave = IndexMap::new();
        grave.insert(
            "M\0milled".to_string(),
            GraveEntry {
                card_id: "M".into(),
                count: 1,
                kind: GraveKind::Milled,
                ..GraveEntry::default()
            },
        );
        grave.insert(
            "D\0died".to_string(),
            GraveEntry {
                card_id: "D".into(),
                count: 1,
                kind: GraveKind::Died,
                ..GraveEntry::default()
            },
        );
        let mut hits: Vec<(String, i64)> = Vec::new();
        let path = replay_deck_history(
            &IndexSet::new(),
            &IndexSet::new(),
            &IndexMap::new(),
            &played,
            &grave,
            &["H".to_string()],
            |id, n| hits.push((id.to_string(), n)),
        );
        assert_eq!(path, ReplayPath::Fallback);
        assert_eq!(
            hits,
            vec![("P".into(), 2), ("M".into(), 1), ("H".into(), 1)],
            "died 不单独扣（已由 played 覆盖）"
        );
    }
}
