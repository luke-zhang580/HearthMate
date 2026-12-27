//! 卡牌弹层：动态关联（神谕 / 影响 / 池来源 / 组装）、卡牌查询上下文、动态描述片段、限定区域高亮与卡牌详情视图模型。

use super::*;

/* ═════════════════════════ 弹层与计数器 ═════════════════════════ */

/// `DynamicRelatedVM.kind`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum DynamicRelatedKind {
    #[default]
    #[serde(rename = "sideboard")]
    Sideboard,
    #[serde(rename = "affected")]
    Affected,
    #[serde(rename = "drawpool")]
    Drawpool,
    #[serde(rename = "oracle")]
    Oracle,
    #[serde(rename = "genpool")]
    Genpool,
}

/// `DynamicRelatedVM.oracleKind`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum OracleKind {
    #[serde(rename = "tess")]
    Tess,
    #[serde(rename = "mixtape")]
    Mixtape,
    #[serde(rename = "held3")]
    Held3,
    #[serde(rename = "fizzle")]
    Fizzle,
    #[serde(rename = "macaw")]
    Macaw,
}

/// 预知结果的允许种类；未知 kind 一律丢弃，不让脏数据进入查询路径。
///
/// `OracleKind::from_key` 使用此表反查种类。
pub const ORACLE_KINDS: [OracleKind; 5] = [
    OracleKind::Tess,
    OracleKind::Mixtape,
    OracleKind::Held3,
    OracleKind::Fizzle,
    OracleKind::Macaw,
];

/// `DynamicRelatedVM.affectKind`：减费 / 牌库加成。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AffectKind {
    #[serde(rename = "costReduce")]
    CostReduce,
    #[serde(rename = "buff")]
    Buff,
}

/// `DynamicRelatedVM.poolSource`：生成池取自哪一侧的哪一区。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PoolSource {
    #[serde(rename = "secretsTriggered")]
    SecretsTriggered,
    #[serde(rename = "collectible")]
    Collectible,
    #[serde(rename = "deck")]
    Deck,
    #[serde(rename = "hand")]
    Hand,
    #[serde(rename = "died")]
    Died,
    #[serde(rename = "oppDied")]
    OppDied,
    #[serde(rename = "oppDeck")]
    OppDeck,
    #[serde(rename = "oppClass")]
    OppClass,
    #[serde(rename = "played")]
    Played,
    #[serde(rename = "cast")]
    Cast,
    #[serde(rename = "oppPlayed")]
    OppPlayed,
    #[serde(rename = "oppCast")]
    OppCast,
    #[serde(rename = "discarded")]
    Discarded,
    /// 我方调度结束后的起手
    #[serde(rename = "startingHand")]
    StartingHand,
}

contract! {
    /// 生成池分支（`DynamicRelatedVM.branches` 的内联对象）。
    pub struct DynamicRelatedBranchVM {
        pub label: String,
        pub cards: Vec<CardLiteVM>,
        /// 本分支的取材来源（标题与空态跟着分支走）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub pool_source: Option<PoolSource>,
        /// 确定在本支池内、但身份被游戏隐藏的张数（我方 / 对手牌库里没揭示的牌），与整块的
        /// `unknownCount` 同口径：只在确定属于这一支时才给，拿不准时整支不出。界面按它在这一支里画
        /// 背面牌、页签上计入总数；多于一支时整块不再给合计（归属分不到某一支），只看各支的这一项。
        #[serde(skip_serializing_if = "Option::is_none")]
        pub unknown_count: Option<i64>,
    }
}

contract! {
    /// CardDefs 中经标记的拼装组件文案；两半不是独立完整卡文。
    pub struct AssembleComponentVM {
        pub en: [String; 2],
        pub zh: [String; 2],
    }
}

contract! {
    /// 37.2 拼装单半词条聚合项（按半段文案去重，同时记录出现率与选取率万分比）。
    pub struct AssembleOptionRateVM {
        pub card_id: String,
        pub name: String,
        pub en: String,
        pub zh: String,
        /// 共享同一半段文案的卡牌数量（> 1 时写出）
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub count: Option<u16>,
        /// 出现率万分比（0–10000）
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub appearance_bp: Option<u16>,
        /// 选取率万分比（0–10000）
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub pick_rate_bp: Option<u16>,
    }
}

contract! {
    /// 已核实的组件范围；不能作为合法组合判断。
    pub struct AssemblePoolVM {
        pub game_build: String,
        pub components: IndexMap<String, AssembleComponentVM>,
        /// 主组件统计样本总数（按局数汇总）
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub base_total: Option<i64>,
        /// 副组件统计样本总数（按局数汇总）
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub donor_total: Option<i64>,
        /// 第 1 列：前半词条去重聚合（同时含出现率与选取率）
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub first_options: Option<Vec<AssembleOptionRateVM>>,
        /// 第 2 列：随从本体网格（`bases` 出现率）
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub body_options: Option<Vec<CardLiteVM>>,
        /// 第 3 列：后半词条去重聚合（同时含出现率与选取率）
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub second_options: Option<Vec<AssembleOptionRateVM>>,
        /// 独立额外衍生底栏（如 `BE_553t` 超频，绝不挤入主三列）
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub extra_cards: Option<Vec<CardLiteVM>>,
    }
}

contract! {
    /// 对局动态关联（备牌区内容 / 受影响的牌 / 抽牌池 / 预言 / 生成池）。
    pub struct DynamicRelatedVM {
        pub kind: DynamicRelatedKind,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub oracle_kind: Option<OracleKind>,
        /// 减费 / 牌库加成：有值时弹层用专用标题
        #[serde(skip_serializing_if = "Option::is_none")]
        pub affect_kind: Option<AffectKind>,
        /// 弹层标题的本地化键（Q16）；缺省时界面按 `kind` 等用通用标题
        #[serde(skip_serializing_if = "Option::is_none")]
        pub title_key: Option<String>,
        pub cards: Vec<CardLiteVM>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub unknown_count: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub pool_source: Option<PoolSource>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub branches: Option<Vec<DynamicRelatedBranchVM>>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub assemble: Option<AssemblePoolVM>,
        /// 等权候选池单次命中率（万分比 0–10000，仅无未知项时给出）
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub uniform_odds_bp: Option<u16>,
        /// 等权发现池三选一命中率（万分比 0–10000，仅发现来源且无未知项时给出）
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub discover_hit_bp: Option<u16>,
    }
}

contract! {
    /// A detail query belongs to one live game and one controller.
    pub struct CardQueryContext {
        pub side: MatchSide,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub entity_id: Option<i64>,
        pub match_started_at: i64,
    }
}

contract! {
    /// One independently resolved contribution of an assembled card.
    pub struct CardDynamicPartVM {
        pub source: CardLiteVM,
        pub half: u8,
        /// The contributing half's text, in enUS and zhCN order.
        pub label: [String; 2],
        pub dynamic: DynamicRelatedVM,
        /// 该半段自身存在活跃正向 `highlights.json` 规则时为真，禁止将本半段 `Drawpool` 回落灌入无区域协同集合。
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        pub suppress_drawpool_synergy: bool,
    }
}

/// 实际命中的我方区域；上游 Other 目前只确认场上随从，映射为 Board。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HighlightTargetZone {
    #[default]
    Hand,
    Deck,
    StartingDeck,
    /// 本地牌库中洗入/衍生副本的聚合汇总行。
    AddedDeck,
    Board,
    Graveyard,
}

fn is_local_highlight(side: &MatchSide) -> bool {
    *side == MatchSide::Me
}

contract! {
    /// 精确卡号在该实际区域通过了至少一个过滤分支，不代表其他区域也命中。
    pub struct HighlightTargetVM {
        pub card_id: String,
        /// School of the spell in a school-specific synergy.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub spell_school: Option<String>,
        pub zone: HighlightTargetZone,
        /// Actual target side. Older responses default to the local player's side.
        #[serde(default, skip_serializing_if = "is_local_highlight")]
        pub side: MatchSide,
        /// Exact hand slot for rules that distinguish copies of the same card.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub hand_position: Option<i64>,
        /// Exact entity for a board effect that can differ between identical copies.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub entity_id: Option<i64>,
        /// Apply only to explicit deck rows, never aggregated or inferred rows.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        pub known_deck_only: bool,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        pub secondary: bool,
        /// 多条件 / 多分支协同的语义色槽（1..=5），单条件缺省。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub channel: Option<u8>,
    }
}

contract! {
    /// 展示清单与涂色资格在同一次匹配中生成；不改变动态池的联动规则。
    pub struct HighlightVM {
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        pub excludes_source: bool,
        /// Only use qualified targets for row highlighting, even when empty.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        pub scoped_only: bool,
        pub cards: Vec<CardLiteVM>,
        #[serde(default)]
        pub targets: Vec<HighlightTargetVM>,
    }
}

/// 宿主预归类的详情卡面角标展示口径。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CardDetailStats {
    OnSummon,
    OnTransform,
}

contract! {
    /// 宿主按卡牌规则预装配的关联牌 / 对局结果分组（前端不再硬编码卡号拆分）。
    pub struct CardDetailGroupVM {
        pub label_key: String,
        pub cards: Vec<CardLiteVM>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub stats: Option<CardDetailStats>,
        /// 视觉勾划清单标记：`Some(true)` = 已打出/已达成（带勾标降级），`Some(false)` = 剩余未打出（高亮）。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub checked: Option<bool>,
    }
}

contract! {
    /// 卡面详情（`get-card-details` IPC）。
    pub struct CardDetailVM {
        /// 查询所属阵营视角（相对来源与分支标题以此为准）。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub query_side: Option<MatchSide>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub assemble: Option<AssembleComponentVM>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub dynamic_parts: Option<Vec<CardDynamicPartVM>>,
        /// 宿主预装配的古神技能或对手出牌 / 召唤结果分组。
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pub outcome_groups: Vec<CardDetailGroupVM>,
        /// 宿主按源牌规则预分组的静态衍生关联（黑暗之赐 / 玛里苟斯 / 格里伏塔等）。
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pub related_groups: Vec<CardDetailGroupVM>,
        /// 当前我方实体的公开抉择 / 发现分支。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub observed_choices: Option<DynamicRelatedVM>,
        /// 对手上次打出时选择的抉择牌面。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub played_choice: Option<CardLiteVM>,
        /// 本回合赋予该手牌实体的额外发现池。
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pub followup_discovers: Vec<DynamicRelatedVM>,
        /// 下一次手牌变形的候选池。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub next_hand_form: Option<DynamicRelatedVM>,
        /// 卡牌详情或显式 `null`；序列化时不跳过字段
        pub card: Option<CardLiteVM>,
        /// 会产生这张牌的母卡（本卡为衍生物时）
        pub parents: Vec<CardLiteVM>,
        /// 本卡产生的衍生物 / 相关卡
        pub related: Vec<CardLiteVM>,
        /// 对局动态关联：备牌区内容 / 受影响的牌。
        ///
        /// 单层 `Option` 将缺省与 `null` 都解码为 `None`，渲染层均按无动态关联处理。
        /// 宿主恒写出此字段；不在对局中或没有动态关联时写 `null`，不省略键。
        pub dynamic: Option<DynamicRelatedVM>,
        /// `card-support-questions.md` Q16：“如果你的牌库里没有 X”的条件区块，与 `dynamic` 并存、不替换它。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub condition: Option<DynamicRelatedVM>,
        /// Status read from this specific card entity in the current match.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub condition_note: Option<UiText>,
        /// 与动态池、拼装半段及条件区块独立的我方协同高亮。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub highlight: Option<HighlightVM>,
        /// 后端存在显式正向 `highlights.json` 规则（即便 0 命中）时为真，禁止将 `Drawpool` 回落灌入无区域 `keys.dynamic`。
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        pub suppress_drawpool_synergy: bool,
    }
}
