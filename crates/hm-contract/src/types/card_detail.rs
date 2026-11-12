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
    /// 已核实的组件范围；不能作为合法组合判断。
    pub struct AssemblePoolVM {
        pub game_build: String,
        pub components: IndexMap<String, AssembleComponentVM>,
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
    }
}

/// 实际命中的我方区域；上游 Other 目前只确认场上随从，映射为 Board。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HighlightTargetZone {
    #[default]
    Hand,
    Deck,
    Board,
}

contract! {
    /// 精确卡号在该实际区域通过了至少一个过滤分支，不代表其他区域也命中。
    pub struct HighlightTargetVM {
        pub card_id: String,
        pub zone: HighlightTargetZone,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        pub secondary: bool,
    }
}

contract! {
    /// 展示清单与涂色资格在同一次匹配中生成；不改变动态池的联动规则。
    pub struct HighlightVM {
        pub cards: Vec<CardLiteVM>,
        #[serde(default)]
        pub targets: Vec<HighlightTargetVM>,
    }
}

contract! {
    /// 卡面详情（`get-card-details` IPC）。
    pub struct CardDetailVM {
        /// Relative sources and branch labels use this controller as their perspective.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub query_side: Option<MatchSide>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub assemble: Option<AssembleComponentVM>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub dynamic_parts: Option<Vec<CardDynamicPartVM>>,
        /// 卡牌详情或显式 `null`；序列化时不跳过字段
        pub card: Option<CardLiteVM>,
        /// 会产生这张牌的母卡（本卡为衍生物时）
        pub parents: Vec<CardLiteVM>,
        /// 本卡产生的衍生物 / 相关卡
        pub related: Vec<CardLiteVM>,
        /// 官网金色卡图
        #[serde(skip_serializing_if = "Option::is_none")]
        pub gold_image: Option<String>,
        /// 当前品质官网插画 URL（金色/钻石/异画）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub premium_image: Option<String>,
        /// 对局动态关联：备牌区内容 / 受影响的牌。
        ///
        /// 单层 `Option` 将缺省与 `null` 都解码为 `None`，渲染层均按无动态关联处理。
        /// 宿主恒写出此字段；不在对局中或没有动态关联时写 `null`，不省略键。
        pub dynamic: Option<DynamicRelatedVM>,
        /// `card-support-questions.md` Q16：“如果你的牌库里没有 X”的条件区块，与 `dynamic` 并存、不替换它。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub condition: Option<DynamicRelatedVM>,
        /// 与动态池、拼装半段及条件区块独立的我方协同高亮。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub highlight: Option<HighlightVM>,
    }
}
