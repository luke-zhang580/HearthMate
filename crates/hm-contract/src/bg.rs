//! 战棋阵容、英雄、随从池、选择记录及会话分桶契约；不依赖顶层状态聚合。

use serde::{Deserialize, Serialize};

use crate::macros::contract;

contract! {
    /// One observed tavern position. Spells occupy a slot without a minion ID.
    pub struct BgShopSlotVM {
        pub entity_id: i64,
        pub position: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub minion_card_id: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub spell: Option<BgCardRefVM>,
        /// Normal version when the golden card uses an unrelated card ID.
        #[serde(skip_serializing_if = "Option::is_none")]
        pub normal_card_id: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub tier: Option<i64>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pub mechanics: Vec<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pub races: Vec<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub golden: Option<bool>,
        /// Current friendly source of each recommendation, refreshed every recruit frame.
        #[serde(skip_serializing_if = "Option::is_none")]
        pub card_advice: Option<BgCardRefVM>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub tribe_advice: Option<BgCardRefVM>,
    }
}

contract! {
    /// 战绩/剪贴板里的战棋随从快照（字段平铺）。
    pub struct MatchBgCombatMinion {
        // ── 战斗特征 ──
        #[serde(skip_serializing_if = "Option::is_none")]
        pub cost: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub taunt: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub divine_shield: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub poisonous: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub venomous: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub windfury: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub reborn: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub tech_level: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub cleave: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub mega_windfury: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub enchant_script_nums: Option<Vec<i64>>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub enchant_script_nums2: Option<Vec<i64>>,
        // ── 自有字段 ──
        pub card_id: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub name: Option<String>,
        pub atk: i64,
        pub health: i64,
        /// 盘面导出 v2：附加效果 cardId，pro 引擎 enchantments 来源
        #[serde(skip_serializing_if = "Option::is_none")]
        pub enchant_card_ids: Option<Vec<String>>,
    }
}

contract! {
    /// 上次战斗双方阵容（喂模拟器 / 写战绩）。
    pub struct MatchBgCombat {
        pub mine: Vec<MatchBgCombatMinion>,
        pub opp: Vec<MatchBgCombatMinion>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_hero: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_hero: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_tier: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_tier: Option<i64>,
        /// 盘面导出 v2：有效生命（生命 + 护甲）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_health: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_health: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub anomaly: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub available_races: Option<Vec<String>>,
    }
}

contract! {
    /// 酒馆战棋：阵容中的单张随从（字段平铺）。
    ///
    /// **线上只有身份与身材**（`cardId / name / cost / atk / health`）：关键词与附魔
    /// 只喂 `bg::view::bg_board_minion_to_json` → `MatchRecord.bgLastCombat`（战绩落库与盘面导出），
    /// 渲染层零读取（悬浮层阵容行只画费用 / 名字 / 身材），每帧热帧里历次阵容 × 8 英雄的这些键
    /// 白白传输。于是一律 `#[serde(skip)]`：Rust 侧照常采集、落库，线上不带它们。
    pub struct BgBoardCardVM {
        // ── 战斗特征：Rust 内部用，不上线 ──
        #[serde(skip)]
        pub taunt: Option<bool>,
        #[serde(skip)]
        pub divine_shield: Option<bool>,
        #[serde(skip)]
        pub poisonous: Option<bool>,
        #[serde(skip)]
        pub venomous: Option<bool>,
        #[serde(skip)]
        pub windfury: Option<bool>,
        #[serde(skip)]
        pub reborn: Option<bool>,
        /// 酒馆等级（CardsDb techLevel）
        #[serde(skip)]
        pub tech_level: Option<i64>,
        /// 顺劈（战斗 tag CLEAVE）
        #[serde(skip)]
        pub cleave: Option<bool>,
        /// 超级风怒（战斗 tag MEGA_WINDFURY）
        #[serde(skip)]
        pub mega_windfury: Option<bool>,
        #[serde(skip)]
        pub enchant_script_nums2: Option<Vec<i64>>,
        /// 挂在该随从上的附魔 cardId（磁力 / 临时亡语等）。上限 8。
        #[serde(skip)]
        pub enchant_card_ids: Option<Vec<String>>,
        /// 与 enchantCardIds **逐下标对齐**的 TAG_SCRIPT_DATA_NUM_1。
        /// 长度不等于 enchantCardIds 时整体丢弃（宁可不传也不错配）。
        #[serde(skip)]
        pub enchant_script_nums: Option<Vec<i64>>,
        // ── 线上字段 ──
        pub card_id: String,
        pub name: String,
        /// 费用（必填；战绩快照里同名字段是可选）
        pub cost: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub atk: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub health: Option<i64>,
    }
}

contract! {
    /// 酒馆战棋：单次交手阵容快照。
    pub struct BgBoardSnapVM {
        pub turn: i64,
        pub cards: Vec<BgBoardCardVM>,
    }
}

contract! {
    /// Duo 队友盘面。
    pub struct BgDuoBoardVM {
        #[serde(skip_serializing_if = "Option::is_none")]
        pub hero_card_id: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub hero_name: Option<String>,
        pub board: BgBoardSnapVM,
    }
}

contract! {
    /// 卡牌身份对（`BgVM.myTrinkets` / `triplesNear` / `anomaly` / `BgHeroVM.trinkets`
    /// 共用的 `{ cardId, name }` 内联对象）。
    pub struct BgCardRefVM {
        pub card_id: String,
        pub name: String,
    }
}

contract! {
    /// Duo 队友与对方队友的冻结盘面（`BgVM.duoBoards`）。
    pub struct BgDuoBoardsVM {
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_teammate: Option<BgDuoBoardVM>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_teammate: Option<BgDuoBoardVM>,
    }
}

contract! {
    /// 英雄有效生命曲线的一点（`BgVM.hpCurve`）。
    pub struct BgHpCurvePointVM {
        pub turn: i64,
        pub mine: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp: Option<i64>,
    }
}

contract! {
    /// 官方榜命中的对手 MMR（`BgVM.oppMmr`）：只收昵称在榜单与本局都唯一的对手。
    pub struct BgOppMmrVM {
        pub name: String,
        pub rating: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub rank: Option<i64>,
    }
}

contract! {
    /// 酒馆升级时机（`BgHeroVM.tierUps`）。
    pub struct BgTierUpVM {
        pub tier: i64,
        pub turn: i64,
    }
}

contract! {
    /// 英雄选择阶段的候选行：身份 + 云端场均。
    pub struct BgHeroPickVM {
        pub hero_card_id: String,
        pub name: String,
        /// Firestone 公开统计：场均名次（可选）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub avg_place: Option<f64>,
        /// Firestone 公开统计：前四率百分比 0–100（可选）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub top4_pct: Option<f64>,
        /// Firestone 公开统计：冠军率百分比 0–100（可选）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub top1_pct: Option<f64>,
        /// Firestone 公开统计样本量
        #[serde(skip_serializing_if = "Option::is_none")]
        pub cloud_n: Option<i64>,
    }
}

contract! {
    /// 酒馆战棋：单个英雄行。
    pub struct BgHeroVM {
        pub hero_card_id: String,
        pub name: String,
        /// 展示用剩余生命（HEALTH − DAMAGE，不含护甲）
        pub health: i64,
        pub armor: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub tech_level: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub place: Option<i64>,
        /// 当前本地玩家；用于重摆时选择正确英雄/等级/生命
        #[serde(skip_serializing_if = "Option::is_none")]
        pub is_mine: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub is_next_opponent: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub is_last_combat_opponent: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub last_board: Option<Vec<BgBoardCardVM>>,
        /// 战网名（日志 PlayerName）；未解析时缺省。**Rust 内部用，不上线**：
        /// 只用来查官方榜对手 MMR（`app.rs`）与主播模式判定，渲染层零读取。
        #[serde(skip)]
        pub player_name: Option<String>,
        /// 与该英雄的交手阵容历史（最近若干次）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub boards: Option<Vec<BgBoardSnapVM>>,
        /// 该英雄已获得的饰品（若日志可见）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub trinkets: Option<Vec<BgCardRefVM>>,
        /// 该英雄的英雄技能 cardId（日志 HERO_POWER 实体）。**不上线**：原本只喂战棋战斗
        /// 模拟（本项目不做），渲染层零读取；采集逻辑有单测，日后做「对手技能 / 任务奖励」展示时去掉
        /// `skip` 并补 `{cardId, name}` 即可。
        #[serde(skip)]
        pub hero_power_card_id: Option<String>,
        /// 该英雄在场的任务奖励 cardId（日志 BATTLEGROUND_QUEST_REWARD）。**不上线**（同上）。
        #[serde(skip)]
        pub quest_rewards: Option<Vec<String>>,
        /// 酒馆升级时机（等级升高时的回合）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub tier_ups: Option<Vec<BgTierUpVM>>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub avg_place: Option<f64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub top4_pct: Option<f64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub top1_pct: Option<f64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub cloud_n: Option<i64>,
        /// Duo：我方队友那一行
        #[serde(skip_serializing_if = "Option::is_none")]
        pub is_teammate: Option<bool>,
    }
}

/// Mechanics offered by the minion-pool filter, in display order.
pub const BG_POOL_MECHANICS: &[(&str, &str)] = &[
    ("BATTLECRY", "marker.BATTLECRY"),
    ("DEATHRATTLE", "marker.DEATHRATTLE"),
    ("END_OF_TURN", "bg.pool.endOfTurn"),
    ("BACON_RALLY", "bg.pool.rally"),
    ("CHOOSE_ONE", "marker.CHOOSE_ONE"),
    ("DISCOVER", "marker.DISCOVER"),
    ("INTERACTABLE_OBJECT", "bg.pool.activate"),
    ("DIVINE_SHIELD", "marker.DIVINE_SHIELD"),
    ("CARES_ABOUT_DISCARDS_THIS_GAME", "bg.pool.discard"),
    ("TAUNT", "marker.TAUNT"),
    ("REBORN", "marker.REBORN"),
    ("MAGNETIC", "marker.MAGNETIC"),
    ("BACON_BUFFS_TAVERN_SPELL", "bg.pool.tavernSpell"),
    ("AVENGE", "bg.pool.avenge"),
    ("START_OF_COMBAT", "bg.pool.startOfCombat"),
    ("BACON_SPELLCRAFT_ID", "bg.pool.spellcraft"),
    ("WINDFURY", "marker.WINDFURY"),
    ("VENOMOUS", "bg.pool.venomous"),
];

contract! {
    /// 随从池里的一张牌（`BgPoolVM.tiers[].minions[]`）。
    pub struct BgPoolMinionVM {
        pub card_id: String,
        pub name: String,
        pub races: Vec<String>,
        /// Includes printed mechanics and keywords mentioned by the card.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pub mechanics: Vec<String>,
        /// **我方当前占用**的份数（金卡算 3），不是「本局见过的份数」
        #[serde(skip_serializing_if = "Option::is_none")]
        pub seen: Option<i64>,
        /// 份数表未知（表外等级）时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub remaining: Option<i64>,
    }
}

contract! {
    /// 随从池的一个酒馆等级档（`BgPoolVM.tiers[]`）。
    pub struct BgPoolTierVM {
        pub tier: i64,
        pub minions: Vec<BgPoolMinionVM>,
    }
}

contract! {
    /// 战棋随从池浏览器；非战棋对局为 null。
    pub struct BgPoolVM {
        pub tiers: Vec<BgPoolTierVM>,
    }
}

/* ───────── 战棋饰品 / 黑暗赠礼选择统计 ─────────
 *
 * 选择时刻（饰品四选一、黑暗赠礼三选一）在候选旁显示平均名次与选取率。两路数据：
 * Firestone 公开统计（云统计开关下，仅供个人使用）与本机战绩派生；战绩里的选择记录
 * 是新增的可选字段 `MatchRecord.bgOfferPicks`（旧记录与非战棋局缺省）。
 */

/// `BgOfferVM.kind` / `MatchBgOfferPick.kind`：选择类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum BgOfferKind {
    /// 饰品四选一（第 6 回合小型 / 第 9 回合大型）
    #[default]
    #[serde(rename = "trinket")]
    Trinket,
    /// 黑暗赠礼三选一（第 14 赛季，第 3 回合起）
    #[serde(rename = "darkGift")]
    DarkGift,
}

contract! {
    /// 选择时刻的一个候选（`BgOfferVM.candidates[]`）。
    pub struct BgOfferCandidateVM {
        pub card_id: String,
        pub name: String,
        /// 统计口径 id：饰品 = 饰品 cardId；黑暗赠礼 = 礼品法术 cardId（识别不出时缺省）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub stat_id: Option<String>,
        /// 黑暗赠礼：礼品名（识别不出时缺省）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub gift_name: Option<String>,
        /// Firestone 公开统计：选取后的平均名次（云统计开关下才有）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub cloud_avg_place: Option<f64>,
        /// Firestone 公开统计：选取率百分比 0–100
        #[serde(skip_serializing_if = "Option::is_none")]
        pub cloud_pick_pct: Option<f64>,
        /// Firestone 公开统计样本量
        #[serde(skip_serializing_if = "Option::is_none")]
        pub cloud_n: Option<i64>,
        /// 本机战绩（同模式）：它出现在候选里的次数
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_offered: Option<i64>,
        /// 本机战绩（同模式）：选了它的次数
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_picked: Option<i64>,
        /// 本机战绩（同模式）：选了它的那几局的平均名次（有名次的局才计）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_avg_place: Option<f64>,
    }
}

contract! {
    /// 饰品 / 黑暗赠礼选择时刻的候选表（`BgVM.offer`）。
    pub struct BgOfferVM {
        pub kind: BgOfferKind,
        pub candidates: Vec<BgOfferCandidateVM>,
    }
}

contract! {
    /// 战绩里的一次饰品 / 黑暗赠礼选择（`MatchRecord.bgOfferPicks[]`）。
    pub struct MatchBgOfferPick {
        pub kind: BgOfferKind,
        /// 本次给出的候选（统计口径 id，按候选顺序）
        pub offered: Vec<String>,
        /// 选中的那个（统计口径 id）
        pub chosen: String,
    }
}

/// 今日会话三格看哪个战棋桶。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum SessionBgBucket {
    #[default]
    #[serde(rename = "solo")]
    Solo,
    #[serde(rename = "duo")]
    Duo,
}
