//! 战棋会话状态（`src/main/gameSession.ts` 的 `BgSession` 段 + `trackerModel.ts` 的战棋条目）。
//!
//! 字段名与 TS 一一对应（蛇形化）。**只**有战棋局写这些字段，构筑热路径不碰（T-23）。
//!
//! 容器口径（规格 §2.1）：TS `Map` → [`IndexMap`]（保序），TS `Set` 里
//! 「只判存在、顺序无所谓」的用 [`IndexSet`]，「上屏前按 `compareKey` 排序」的直接用
//! [`BTreeSet`]（码点序 = `compareKey`，省一次排序且不可能漏排）。

use std::collections::BTreeSet;
use std::sync::OnceLock;

use indexmap::{IndexMap, IndexSet};
use regex::Regex;

use crate::types::{BgBoardCardVM, BgBoardSnapVM, BgCardRefVM, BgHpCurvePointVM, BgTierUpVM};

/// 每个英雄保留的交手阵容历史条数（TS `BG_BOARDS_MAX`）。
pub const BG_BOARDS_MAX: usize = 6;

/// 随从附魔 cardId 上限：防快照膨胀（TS `MAX_BG_ENCHANT_IDS`）。
pub const MAX_BG_ENCHANT_IDS: usize = 8;

/// 一张金卡 / 三连体在共享池里占的份数。
pub const BG_GOLDEN_POOL_COPIES: i64 = 3;

/// `bgMinionCombat` 软上限（B-15）：超过即清理不在任何活动集合里的条目。
pub const BG_MINION_COMBAT_SOFT_CAP: usize = 1500;

/// 交手阵容快照。TS 的 `BgBoardSnap`（trackerModel）与 `BgBoardSnapVM`（types）
/// 形状逐字相同，Rust 侧直接复用契约类型，省掉一次无意义的搬运。
pub type BgBoardSnap = BgBoardSnapVM;

/// 我方场上 / 商店随从的登记项（TS 的内联 `{ cardId, name, cost }`）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BgPlayMinion {
    pub card_id: String,
    pub name: String,
    pub cost: i64,
}

/// 随从池占用记账的一条（TS 的内联 `{ base, copies }`）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BgPoolHold {
    pub base: String,
    pub copies: i64,
}

/// pid → 当前英雄技能（TS `bgHeroPowerByPid` 的值）。
///
/// TS 里还有一个 `exhausted`（EXHAUSTED tag 镜像，「本回合已用」）——那是喂模拟引擎的，
/// 随模拟一起不移植。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BgHeroPower {
    pub card_id: String,
    pub entity_id: i64,
}

/// 任务奖励实体（TS `bgQuestRewardEids` 的值）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BgQuestReward {
    pub pid: i64,
    pub card_id: String,
}

/// 饰品条目（TS `BgHeroEntry.trinkets[]`）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BgTrinketRef {
    pub entity_id: i64,
    pub card_id: String,
}

/// 随从的战斗属性缓存（TS `BgMinionCombat`）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BgMinionCombat {
    pub atk: i64,
    pub health: i64,
    pub damage: i64,
    pub taunt: bool,
    pub divine_shield: bool,
    pub poisonous: bool,
    pub venomous: bool,
    pub windfury: bool,
    /// 有独立 `WINDFURY` tag 置位（区别于由 `MEGA_WINDFURY` 连带置上的）
    pub windfury_own: bool,
    pub reborn: bool,
    pub cleave: bool,
    pub mega_windfury: bool,
}

/// 一个战棋英雄（TS `BgHeroEntry`）。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct BgHeroEntry {
    pub entity_id: i64,
    pub player_id: i64,
    pub hero_card_id: String,
    pub health: i64,
    pub health_known: bool,
    pub armor: i64,
    pub damage: i64,
    pub tech_level: Option<i64>,
    pub place: Option<i64>,
    pub is_next_opponent: bool,
    pub last_board: Option<Vec<BgBoardCardVM>>,
    pub boards: Option<Vec<BgBoardSnap>>,
    pub trinkets: Option<Vec<BgTrinketRef>>,
    pub tier_ups: Option<Vec<BgTierUpVM>>,
}

/// 战棋会话（TS `BgSession`）。`reset_after_game` 整份换成 [`BgSession::default`]。
#[derive(Debug, Clone, Default)]
pub struct BgSession {
    pub bg_mode: bool,
    pub heroes_bg: IndexMap<i64, BgHeroEntry>,
    pub bg_player_hero: IndexMap<i64, i64>,
    pub bg_my_hero_eid: i64,
    pub bg_next_opp_pid: i64,
    pub bg_team_by_pid: IndexMap<i64, i64>,
    pub bg_board_buf: IndexMap<i64, BgBoardCardVM>,
    pub bg_duo_board_buf: IndexMap<i64, IndexMap<i64, BgBoardCardVM>>,
    pub bg_duo_observed_pids: IndexSet<i64>,
    pub bg_duo_combat_boards: IndexMap<i64, BgBoardSnap>,
    pub bg_board_collecting: bool,
    pub bg_board_frozen: bool,
    /// 战斗阶段（我方回合结束 → 我方下个回合开始）。随从池占用的释放守卫只看它：
    /// `bg_board_frozen` 是阵容快照的冻结位，首攻置位后要留到下场战斗开始才复位，
    /// 拿它当守卫会把整个商店阶段的卖出 / 三连一起拦下（CR-14）。
    pub bg_in_combat: bool,
    pub bg_triples_frozen: bool,
    pub bg_play_pos: IndexMap<i64, i64>,
    pub bg_board_snap_turn: i64,
    pub bg_board_owner_pid: i64,
    pub bg_last_combat_opp_pid: i64,
    pub bg_last_board_global: Vec<BgBoardCardVM>,
    pub bg_last_board_global_known: bool,
    pub bg_boards_global: Vec<BgBoardSnap>,
    pub bg_my_play_minions: IndexMap<i64, BgPlayMinion>,
    pub bg_triples_near: Vec<BgCardRefVM>,
    pub bg_premium_entities: IndexSet<i64>,
    pub bg_hand_types: IndexMap<i64, String>,
    pub bg_minion_combat: IndexMap<i64, BgMinionCombat>,
    pub my_combat_board: Option<BgBoardSnap>,
    /// 本局真出现过噩梦礼品实体/附魔（B2：判定只看实体存在性，不按 build 号开窗）
    pub bg_dark_gift_seen: bool,
    pub bg_anomaly_card_id: Option<String>,
    pub bg_my_trinkets: IndexMap<i64, String>,
    pub bg_pending_trinkets: IndexMap<i64, IndexMap<i64, String>>,
    pub bg_seen_races: BTreeSet<String>,
    pub bg_available_races: BTreeSet<String>,
    /// 随从池占用（T-23 / B1）：基础随从 id → **我方当前占着**的份数（金卡算 3）
    pub bg_pool_seen: IndexMap<String, i64>,
    /// 当前被记为占用的实体 id（= `bg_pool_held` 的键集，供快速判活）
    pub bg_pool_counted: IndexSet<i64>,
    /// 实体 id → 它占用的池份；释放时按这里回补，不再反查卡库
    pub bg_pool_held: IndexMap<i64, BgPoolHold>,
    pub bg_gold: IndexMap<i64, i64>,
    pub bg_gold_next: IndexMap<i64, i64>,
    pub bg_blood_gem_atk: IndexMap<i64, i64>,
    pub bg_blood_gem_health: IndexMap<i64, i64>,
    pub bg_hp_curve: Vec<BgHpCurvePointVM>,
    pub bg_shop: IndexMap<i64, BgPlayMinion>,
    pub bg_hero_power_by_pid: IndexMap<i64, BgHeroPower>,
    pub bg_quest_reward_eids: IndexMap<i64, BgQuestReward>,
    pub bg_hero_picks: IndexMap<i64, String>,
    /// **本包新增**：我方回合镜像。
    ///
    /// TS 侧这个值住在 `cs.game.myTurn`，而 `tracker.ts` 的 `onTurn` 在调用 bg 之前
    /// 就把它改成了新值，开战 / 收战的判定用的是局部变量 `wasMyTurn`。把「上一拍是否我方回合」
    /// 放进 bg 自己的状态，调用方就不必再保证「先调 bg 再更新 game.myTurn」这种隐式时序。
    pub bg_my_turn: bool,
}

impl BgSession {
    /// 按 playerId 取英雄条目（B-07：走 `bg_player_hero` 权威映射，不扫 `heroes_bg`）。
    #[must_use]
    pub fn hero_entry_for_player(&self, player_id: i64) -> Option<&BgHeroEntry> {
        if player_id <= 0 {
            return None;
        }
        let eid = *self.bg_player_hero.get(&player_id)?;
        self.heroes_bg.get(&eid)
    }

    /// 同上，可变版。
    pub fn hero_entry_for_player_mut(&mut self, player_id: i64) -> Option<&mut BgHeroEntry> {
        if player_id <= 0 {
            return None;
        }
        let eid = *self.bg_player_hero.get(&player_id)?;
        self.heroes_bg.get_mut(&eid)
    }

    /// 该玩家的英雄 cardId。
    #[must_use]
    pub fn hero_card_for_player(&self, player_id: i64) -> Option<&str> {
        self.hero_entry_for_player(player_id)
            .map(|h| h.hero_card_id.as_str())
            .filter(|id| !id.is_empty())
    }

    /// Duo 队友 pid（同 `TEAM_ID` 的另一位）；未知返回 0。
    #[must_use]
    pub fn bg_teammate_of(&self, pid: i64) -> i64 {
        let Some(team) = self.bg_team_by_pid.get(&pid).copied() else {
            return 0;
        };
        for (candidate, candidate_team) in &self.bg_team_by_pid {
            if *candidate != pid && *candidate_team == team {
                return *candidate;
            }
        }
        0
    }

    /// 当前交手对手 pid：盘面归属 > 下一对手 > 上次交手（TS `bgSimOppPid`，B-20）。
    #[must_use]
    pub fn bg_opp_pid(&self) -> i64 {
        if self.bg_board_owner_pid != 0 {
            self.bg_board_owner_pid
        } else if self.bg_next_opp_pid != 0 {
            self.bg_next_opp_pid
        } else {
            self.bg_last_combat_opp_pid
        }
    }
}

/// 英雄有效生命的**唯一**算法：生命 − 伤害 + 护甲；生命未知或已出局 → `None`。
///
/// 对应 TS `bgTagEffectiveHealth`。原先仓库里有三套写法并存，第三套在伤害超过生命时
/// 会把护甲当成「还剩这么多血」，与前两套对不上；这里只此一份。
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

/// 英雄有效生命（`None` = 生命未知或已出局）。
#[must_use]
pub fn bg_hero_hp(hero: Option<&BgHeroEntry>) -> Option<i64> {
    let hero = hero?;
    bg_tag_effective_health(hero.health, hero.damage, hero.armor, hero.health_known)
}

/// 英雄是否已出局；生命未知时 `None`（不猜「还活着」也不猜「死了」）。
#[must_use]
pub fn bg_hero_eliminated(hero: Option<&BgHeroEntry>) -> Option<bool> {
    let hero = hero?;
    if !hero.health_known {
        return None;
    }
    Some(bg_hero_hp(Some(hero)).unwrap_or(0) <= 0)
}

/// 是否战棋类对局（`src/shared/matches.ts` 的 `isBattlegroundsType`）。
#[must_use]
pub fn is_battlegrounds_type(game_type: Option<&str>) -> bool {
    game_type.is_some_and(|gt| gt.starts_with("GT_BATTLEGROUNDS"))
}

/// 本局是否双人战棋（Duo）。TS 里原先 8 处各写一遍 `gameType?.includes(...)`。
#[must_use]
pub fn bg_is_duo(game_type: Option<&str>) -> bool {
    game_type.is_some_and(|gt| gt.contains("BATTLEGROUNDS_DUO"))
}

fn re(cell: &'static OnceLock<Regex>, pattern: &'static str) -> &'static Regex {
    // 模式是编译期常量，`Regex::new` 只会在第一次调用时失败或成功；
    // 失败等于编程错误，用 expect 而不是把 Option 传染到每个调用点。
    cell.get_or_init(|| Regex::new(pattern).expect("内建正则必须可编译"))
}

/// 金卡后缀 `_G`（大小写不敏感）。
#[must_use]
pub fn is_golden_card_id(card_id: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    re(&RE, r"(?i)_G$").is_match(card_id)
}

/// cardId 是否像战棋英雄（TS `BgOps.looksLikeBgHero`）。
///
/// 英雄伙伴（Buddy）id 形如 `TB_BaconShop_HERO_<n>_Buddy(_G)`，是随从不是英雄。
#[must_use]
pub fn looks_like_bg_hero(card_id: &str) -> bool {
    if card_id.is_empty() {
        return false;
    }
    static BUDDY: OnceLock<Regex> = OnceLock::new();
    if re(&BUDDY, r"(?i)_Buddy(?:_G)?$").is_match(card_id) {
        return false;
    }
    if card_id.starts_with("TB_BaconShop_HERO") || card_id.starts_with("TB_BaconShopBob") {
        return true;
    }
    static HERO_TAIL: OnceLock<Regex> = OnceLock::new();
    if card_id.contains("_HERO_") || re(&HERO_TAIL, r"_HERO\d*$").is_match(card_id) {
        return true;
    }
    card_id.starts_with("BGDUO_HERO") || card_id.starts_with("BG_Hero")
}

/// 该 pid 的英雄是不是酒馆老板 Bob（TS `isBgBobController` 的判定部分）。
#[must_use]
pub fn is_bob_hero_card(card_id: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    card_id == "TB_BaconShopBob"
        || card_id == "TB_BaconShop_HERO_PH"
        || re(&RE, r"(?i)BaconShopBob").is_match(card_id)
}

/// 本局异常卡（TS `isBgAnomalyCard`）：卡库类型优先，类型未知时才用 id 形态兜底。
#[must_use]
pub fn is_bg_anomaly_card(card_type: Option<&str>, card_id: &str) -> bool {
    if card_id.is_empty() {
        return false;
    }
    match card_type {
        Some("BATTLEGROUND_ANOMALY") => true,
        Some(_) => false,
        None => {
            static RE: OnceLock<Regex> = OnceLock::new();
            re(&RE, r"(?i)^(?:BG\d+|BGDUO)_Anomaly_\d+$").is_match(card_id)
        }
    }
}

/// 饰品卡（TS `isBgTrinketCard`）。
#[must_use]
pub fn is_bg_trinket_card(card_type: Option<&str>, card_id: &str) -> bool {
    if card_id.is_empty() {
        return false;
    }
    match card_type {
        Some("BATTLEGROUND_TRINKET") => true,
        Some(_) => false,
        None => {
            static RE: OnceLock<Regex> = OnceLock::new();
            re(&RE, r"(?i)_(?:MagicItem|Trinket)_").is_match(card_id)
        }
    }
}

/// 噩梦礼品附魔 id 形态兜底（卡库 `DARK_GIFTS` 名单缺失时用）。
#[must_use]
pub fn looks_like_dark_gift_id(card_id: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    re(&RE, r"(?i)^BG36_MidGameEffect_.*e\d*$").is_match(card_id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn effective_health_is_single_sourced() {
        assert_eq!(bg_tag_effective_health(30, 5, 10, true), Some(35));
        // 伤害超过生命时护甲不得被当成「还剩这么多血」
        assert_eq!(bg_tag_effective_health(30, 40, 10, true), None);
        assert_eq!(bg_tag_effective_health(30, 0, 0, false), None);
        assert_eq!(bg_tag_effective_health(0, 0, 10, true), None);
    }

    #[test]
    fn hero_elimination_never_guesses() {
        let unknown = BgHeroEntry::default();
        assert_eq!(bg_hero_eliminated(Some(&unknown)), None);
        let alive = BgHeroEntry {
            health: 30,
            health_known: true,
            ..BgHeroEntry::default()
        };
        assert_eq!(bg_hero_eliminated(Some(&alive)), Some(false));
        let dead = BgHeroEntry {
            health: 30,
            damage: 30,
            health_known: true,
            ..BgHeroEntry::default()
        };
        assert_eq!(bg_hero_eliminated(Some(&dead)), Some(true));
        assert_eq!(bg_hero_eliminated(None), None);
    }

    #[test]
    fn hero_id_heuristics() {
        assert!(looks_like_bg_hero("TB_BaconShop_HERO_01"));
        assert!(looks_like_bg_hero("BGDUO_HERO_101"));
        assert!(looks_like_bg_hero("BG_Hero_Foo"));
        assert!(looks_like_bg_hero("BG26_HERO_101"));
        assert!(!looks_like_bg_hero("TB_BaconShop_HERO_33_Buddy"));
        assert!(!looks_like_bg_hero("TB_BaconShop_HERO_33_Buddy_G"));
        assert!(!looks_like_bg_hero("BG22_001"));
        assert!(!looks_like_bg_hero(""));
        assert!(is_bob_hero_card("TB_BaconShopBob"));
        assert!(is_bob_hero_card("TB_BaconShop_HERO_PH"));
        assert!(!is_bob_hero_card("TB_BaconShop_HERO_01"));
    }

    #[test]
    fn env_card_kinds_prefer_cards_db_type() {
        assert!(is_bg_anomaly_card(Some("BATTLEGROUND_ANOMALY"), "X"));
        assert!(!is_bg_anomaly_card(Some("MINION"), "BG27_Anomaly_101"));
        assert!(is_bg_anomaly_card(None, "BG27_Anomaly_101"));
        assert!(is_bg_anomaly_card(None, "BGDUO_Anomaly_7"));
        assert!(!is_bg_anomaly_card(None, "BG27_101"));
        assert!(is_bg_trinket_card(Some("BATTLEGROUND_TRINKET"), "X"));
        assert!(!is_bg_trinket_card(Some("SPELL"), "BG30_MagicItem_801"));
        assert!(is_bg_trinket_card(None, "BG30_MagicItem_801"));
        assert!(is_bg_trinket_card(None, "BG30_Trinket_9"));
        assert!(looks_like_dark_gift_id("BG36_MidGameEffect_007e"));
        assert!(!looks_like_dark_gift_id("BG36_110"));
        assert!(is_golden_card_id("BG26_135_G"));
        assert!(!is_golden_card_id("BG26_135"));
    }

    #[test]
    fn game_type_predicates() {
        assert!(is_battlegrounds_type(Some("GT_BATTLEGROUNDS_DUO_FRIENDLY")));
        assert!(!is_battlegrounds_type(Some("GT_RANKED")));
        assert!(!is_battlegrounds_type(None));
        assert!(bg_is_duo(Some("GT_BATTLEGROUNDS_DUO")));
        assert!(!bg_is_duo(Some("GT_BATTLEGROUNDS")));
    }

    #[test]
    fn teammate_lookup_needs_both_sides() {
        let mut session = BgSession::default();
        assert_eq!(session.bg_teammate_of(1), 0);
        session.bg_team_by_pid.insert(1, 7);
        assert_eq!(session.bg_teammate_of(1), 0);
        session.bg_team_by_pid.insert(3, 7);
        session.bg_team_by_pid.insert(2, 8);
        assert_eq!(session.bg_teammate_of(1), 3);
        assert_eq!(session.bg_teammate_of(2), 0);
    }

    #[test]
    fn opp_pid_precedence() {
        let mut session = BgSession {
            bg_last_combat_opp_pid: 4,
            ..BgSession::default()
        };
        assert_eq!(session.bg_opp_pid(), 4);
        session.bg_next_opp_pid = 3;
        assert_eq!(session.bg_opp_pid(), 3);
        session.bg_board_owner_pid = 2;
        assert_eq!(session.bg_opp_pid(), 2);
    }
}
