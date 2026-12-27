//! 卡牌与卡组：我方记牌器的行、生成牌、备牌区、卡组来源 / 符文 / 记录 / 视图模型、卡组分析，以及卡组库条目。

use super::*;

/* ═════════════════════════ 卡牌与卡组 ═════════════════════════ */

contract! {
    /// 我方记牌器里的一张牌。
    pub struct CardVM {
        pub card_id: String,
        pub dbf_id: i64,
        pub name: String,
        pub cost: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub rarity: Option<String>,
        pub initial: i64,
        pub remaining: i64,
        /// 品质：1 金色 / 2 钻石 / 3 异画（无则普通）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub premium: Option<i64>,
        /// 抽牌概率：概率列开着、这张牌还在牌库里且牌库非空时给（我方主列表 / 对手导入卡组行）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub draw_odds: Option<crate::deck_panel::DrawOddsVM>,
        /// meta 胜率行：我方主列表、概率列开着且 `metaStats` 多键命中时给
        #[serde(skip_serializing_if = "Option::is_none")]
        pub meta: Option<crate::deck_panel::CardMetaVM>,
        /// 与对手生成 / 衍生物联动（`.linked`）：只标我方主列表还有剩余的行；只写 `Some(true)`
        #[serde(skip_serializing_if = "Option::is_none")]
        pub linked: Option<bool>,
        /// 不进主列表：「显示已抽」关着时抽光的行；只写 `Some(true)`
        #[serde(skip_serializing_if = "Option::is_none")]
        pub hidden: Option<bool>,
        /// 灰显（`.depleted`）：抽光且剩余可信的行（我方模型未污染 / 备牌区 / 对手模型可信）；只写 `Some(true)`
        #[serde(skip_serializing_if = "Option::is_none")]
        pub depleted: Option<bool>,
        /// 手牌条件已满足的原因（希尔瓦娜斯的胜利 / 怨毒焰魔 / 威拉诺兹 / 智者野语者 / 顽强防御者等
        /// `poolRules.json` `deckCondition` 带 `conditionKind` 的牌）：只在我方主列表、对局中且条件确定满足时给
        /// `cond.*` 文案；不满足、拿不准或不是条件牌时缺省。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub condition_met: Option<UiText>,
        /// 该牌已被探底（Dredge）置于牌库顶；仅存在匹配探底顶牌且仍有剩余时为 `Some(true)`。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub dredged: Option<bool>,
    }
}

contract! {
    /// 本局生成的牌（聚合计数）。
    pub struct CreatedCardVM {
        pub card_id: String,
        pub name: String,
        pub cost: i64,
        pub count: i64,
        /// 抽到时施放（如疫病 / 炸弹 / 灵魂残片等 `CASTS_WHEN_DRAWN` 机制牌）。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub casts_when_drawn: Option<bool>,
    }
}

contract! {
    /// 备牌区（乐队经理 ETC / 千变机甲）分组。
    pub struct SideboardGroupVM {
        pub owner_card_id: String,
        pub owner_name: String,
        pub cards: Vec<CardVM>,
    }
}

/// `DeckVM.source`：卡组从哪来。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum DeckSource {
    #[serde(rename = "auto")]
    Auto,
    #[serde(rename = "manual")]
    Manual,
    #[default]
    #[serde(rename = "none")]
    None,
}

pub use crate::presentation::DeckRunes;

contract! {
    /// 本机同牌表战绩（`DeckVM.record` 的内联对象）。
    pub struct DeckRecord {
        pub w: i64,
        pub l: i64,
        /// 胜率百分数 0–100（`round(w / decided * 100)`）
        pub rate: f64,
        /// `rate` 的色阶（卡组页战绩胶囊的形状通道）
        pub rate_tone: WrTone,
    }
}

contract! {
    /// A card currently in the local player's hand. Entity identity keeps same-name copies separate.
    pub struct OwnHandCardVM {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub condition_met: Option<UiText>,
        pub entity_id: i64,
        pub card_id: String,
        pub name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub cost: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub base_cost: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub rarity: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub pos: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub creator_name: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub acquired: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub forged: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub temporary: Option<bool>,
        /// 献祭（Immolate）燃烧剩余回合数（1..=3），无该附魔时缺省。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub immolate_turns: Option<i64>,
        /// 手牌相对印刷身材的攻/血变化量 `[Δatk, Δhp]`（全 0 或无法判定时缺省）。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub stat_change: Option<[i64; 2]>,
    }
}

contract! {
    /// 我方卡组面板。
    pub struct DeckVM {
        pub name: String,
        pub source: DeckSource,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub code: Option<String>,
        /// 卡组英雄 dbfId：对局外按它反查职业，取构筑云统计上下文。
        /// **Rust 内部用，不上线**（渲染层零读取，`#[serde(skip)]`）。
        #[serde(skip)]
        pub hero_dbf: Option<i64>,
        pub total_remaining: i64,
        pub hand_size: i64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub hand: Option<Vec<OwnHandCardVM>>,
        pub cards: Vec<CardVM>,
        pub created_cards: Vec<CreatedCardVM>,
        /// 牌库中身份未知的牌数（裂魂者敌方复制、隐藏洗入等）
        pub unknown_count: i64,
        /// 备牌区（乐队经理 ETC / 千变机甲）分组
        pub sideboards: Vec<SideboardGroupVM>,
        /// 调度期我方当前手牌（inGame 且 turn≤1），换牌后实时更新
        #[serde(skip_serializing_if = "Option::is_none")]
        pub mulligan_hand: Option<Vec<CardLiteVM>>,
        /// 死亡骑士符文槽：卡组内各卡 runeCost 的分量最大值（备牌区一并计入；
        /// 合法卡组三系总和 ≤3）。非 DK / 无符文卡时缺省。
        #[serde(skip_serializing_if = "Option::is_none")]
        pub runes: Option<DeckRunes>,
        /// 本机同牌表战绩（含卡组码不同的版本）；无对局缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub record: Option<DeckRecord>,
        /// 我方牌库顶已知牌（挖掘 / 「置于牌库顶」效果），越靠前越先抽到
        pub top_known: Vec<DeckKnownCardVM>,
        /// 我方牌库底已知牌（挖掘置底等）
        pub bottom_known: Vec<DeckKnownCardVM>,
        /// 我方牌库整体变形 / 送进虚空：逐张剩余与抽牌概率不再可信，张数格留空、不给概率。
        /// 只写 `Some(true)`，本局粘性。
        #[serde(skip_serializing_if = "Option::is_none")]
        pub model_tainted: Option<bool>,
        /// 剩余牌库的联动键：还有剩余的牌剥去 `CORE_` / `VAN_` 后的 id，按主列表顺序去重；
        /// 对手面板手牌的「卡组联动」高亮按它比对。没有剩余牌时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub link_keys: Option<Vec<String>>,
        /// 主列表概率列开着：概率设置开着且模型未污染；只写 `Some(true)`
        #[serde(skip_serializing_if = "Option::is_none")]
        pub odds_column: Option<bool>,
        /// 行内胜率引用到的来源注记（见 `CardMetaVM.note`）；没有行引用时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub meta_notes: Option<crate::deck_panel::MetaNotesVM>,
        /// 当前卡组是卡组库里的哪一套（`SavedDeck.id`；先认
        /// 卡组码文本相同的第一套，认不出再按牌表指纹认第一套）。悬浮层切换卡组弹层据此给那一行标 `.on`；
        /// 没有卡组码、或库里没有同牌表的一套时缺省
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub lib_deck_id: Option<String>,
    }
}

contract! {
    /// 卡组类型分布（`DeckAnalysis.types` 的内联对象）。
    pub struct DeckAnalysisTypes {
        pub minion: i64,
        pub spell: i64,
        pub weapon: i64,
        pub location: i64,
        #[serde(default)]
        pub hero: i64,
    }
}

contract! {
    /// 卡组稀有度分布（`DeckAnalysis.rarity` 的内联对象）。
    pub struct DeckAnalysisRarity {
        pub common: i64,
        pub rare: i64,
        pub epic: i64,
        pub legendary: i64,
    }
}

contract! {
    /// 备牌区单列统计（`DeckAnalysis.sideboard` 的内联对象）。
    pub struct DeckAnalysisSideboard {
        pub cards: i64,
        pub curve: Vec<i64>,
        pub dust: i64,
    }
}

contract! {
    /// 卡组分析结果（`analyze-deck` IPC / `deckAnalysis.analyzeDeck`）。
    pub struct DeckAnalysis {
        /// 法力曲线：0–6 费各一桶，索引 7 为 7+ 费；主卡组 + 备牌区合计，未知卡不计入
        pub curve: Vec<i64>,
        pub types: DeckAnalysisTypes,
        pub rarity: DeckAnalysisRarity,
        /// 合成尘总成本（CORE / EVENT 计 0）
        pub dust: i64,
        pub runes: DeckRunes,
        /// 卡牌库查不到的张数（不进曲线 / 类型 / 尘）
        pub unknown_cards: i64,
        /// 备牌区单列（UI 可区分显示）；无备牌区时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub sideboard: Option<DeckAnalysisSideboard>,
    }
}

/* ───────────── 卡组库 ───────────── */

contract! {
    /// 卡组库里的一套卡组。
    pub struct SavedDeck {
        pub id: String,
        pub name: String,
        pub code: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub klass: Option<String>,
        pub tags: Vec<String>,
        pub notes: String,
        pub created_at: i64,
        pub updated_at: i64,
    }
}
