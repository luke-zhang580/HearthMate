//! 卡组命令的回包：构筑规则与卡牌、卡组战绩（单个与批量）、卡组码编解码与环境卡组。

use super::*;

ipc_contract! {
    /// 官方构筑元数据中的备牌主人；未知子集不自动开放编辑。
    #[derive(Eq)]
    pub struct SideboardRule {
        pub max_sideboard_cards: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub sideboard_subset: Option<String>,
        pub sideboard_ignores_class: bool,
        pub sideboard_cards_count_as_max: bool,
    }
}

ipc_contract! {
    /// 仅对官方分页实际覆盖的卡发送。缺省整个对象表示未核实，空对象表示已核实无特殊限制。
    #[derive(Eq)]
    pub struct DeckConstructionCard {
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pub copy_of_card_ids: Vec<i64>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        pub banned_from_sideboard: bool,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        pub primary_beast: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub sideboard: Option<SideboardRule>,
    }
}

/* ───────────── 卡组战绩（`get-deck-stats`，原 `hm_data::matches::store::DeckStats`） ───────────── */

/// 一套卡组的战绩。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeckStats {
    /// 始终基于活动集（`active`），不复用战绩页当前筛选。
    pub scope: String,
    /// 活动集上限（前端据此解释 scope）。
    pub active_limit: i64,
    /// 牌表指纹；解不出时回退卡组码原文。
    pub list_key: String,
    /// 胜。
    pub w: i64,
    /// 负。
    pub l: i64,
    /// 平。
    pub tied: i64,
    /// 总场次。
    pub total: i64,
    /// 胜率（百分比整数）。
    pub rate: i64,
    /// 按对手职业分桶。
    pub by_opp: IndexMap<String, MatchSummaryBucket>,
    /// 命中记录里有多少是靠卡组名聚进来的（牌表指纹对不上）；0 表示纯精确匹配。
    pub by_name_count: i64,
    /// `byOpp` 的展示行（卡组页「本套对阵」分桶条）：按局数降序，胜率 / 色阶已算好。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by_opp_rows: Option<Vec<crate::types::WlBarRowVM>>,
    /// `rate` 的色阶（卡组库行战绩胶囊的形状 / 颜色通道）
    pub rate_tone: crate::types::WrTone,
}

/// `get-deck-stats` 成功：`{ ok: true, error: null, stats }`（失败走 [`IpcReply::Failed`]：`badData` / `forbidden`）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeckStatsReply {
    /// 恒 `true`
    pub ok: bool,
    /// 恒 `null`（恒写出：渲染层按键存在判定）
    pub error: Option<String>,
    pub stats: DeckStats,
}

impl DeckStatsReply {
    /// `{ ok: true, error: null, stats }`
    #[must_use]
    pub fn of(stats: DeckStats) -> Self {
        Self {
            ok: true,
            error: None,
            stats,
        }
    }
}

/// 批量卡组战绩的一项查询；回包与输入保持同序，允许同一牌表用不同名称查历史回退。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeckStatsBatchQuery {
    pub deck_code: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deck_name: Option<String>,
}

/// `get-deck-stats-batch` 成功回包；`stats[i]` 对应输入的第 i 项。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeckStatsBatchReply {
    pub ok: bool,
    pub stats: Vec<DeckStats>,
}

impl DeckStatsBatchReply {
    #[must_use]
    pub fn of(stats: Vec<DeckStats>) -> Self {
        Self { ok: true, stats }
    }
}

ipc_contract! {
    /// `encode-deck` 的回包：成功 `{ ok: true, error: null, code }`；失败 `{ ok: false, error }`（`badData` / `error` /
    /// `forbidden`）。原为 `{ ...ipcOk(), code }` 的手拼：`error` 在 `code` 之前、恒写出。
    pub struct EncodeDeckReply {
        pub ok: bool,
        pub error: Option<String>,
        /// 编好的卡组码（只在成功时出现）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub code: Option<String>,
    }
}

impl EncodeDeckReply {
    /// `{ ok: true, error: null, code }`
    #[must_use]
    pub fn encoded(code: String) -> Self {
        Self {
            ok: true,
            error: None,
            code: Some(code),
        }
    }

    /// `{ ok: false, error: <error_code> }`
    #[must_use]
    pub fn failed(error_code: IpcErrorCode) -> Self {
        Self {
            ok: false,
            error: Some(error_code.into()),
            code: None,
        }
    }
}

impl From<IpcResult> for EncodeDeckReply {
    /// 失败信封（越权）→ 本类型，线上同字节（两边 `error` 都恒写出）。
    fn from(r: IpcResult) -> Self {
        Self {
            ok: r.ok,
            error: r.error,
            code: None,
        }
    }
}

ipc_contract! {
    /// `decode-deck` 的一张牌：卡组码里的 dbfId / 份数 + 宿主从卡库补的明细。卡库没就绪时 `cardId` / `name`
    /// 为空串、`cost` 为 0（渲染层按 dbfId 降级显示）；稀有度 / 职业为空时缺省。
    pub struct DecodedDeckCard {
        #[serde(skip_serializing_if = "Option::is_none")]
        pub construction: Option<DeckConstructionCard>,
        #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
        pub card_type: Option<String>,
        /// 与搜卡相同的构筑事实，导入初始英雄或衍生物也能明确提示。
        #[serde(skip_serializing_if = "Option::is_none")]
        pub rune_cost: Option<crate::types::DeckRunes>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub deck_eligible: Option<bool>,
        /// 标准卡池事实；卡池过期或信息缺失时不作确定判断。
        #[serde(skip_serializing_if = "Option::is_none")]
        pub standard_legal: Option<bool>,
        pub dbf_id: i64,
        pub count: i64,
        pub card_id: String,
        pub name: String,
        pub cost: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub rarity: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub card_class: Option<String>,
        /// 多职业牌的全部职业（卡库 `classes`）；单职业 / 中立牌与卡库查不到时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub classes: Option<Vec<String>>,
    }
}

ipc_contract! {
    /// 卡组码里的一条备牌区（`hm_core::deckstring::SideboardCard` 的线上形状，键序 `card` / `owner` / `count`）。
    pub struct DeckSideboardCard {
        pub card: i64,
        pub owner: i64,
        pub count: i64,
    }
}

ipc_contract! {
    /// `decode-deck` 的回包：成功 `{ ok: true, error: null, format, heroes, cards, sideboards, heroClass? }`；失败
    /// `{ ok: false, error }`（`badData` / `error` / `forbidden`）。字段按声明顺序序列化；成功时
    /// 四个数组 / 数字字段恒写出（备牌区没有时是空数组），`heroClass` 只在卡库查得到首个英雄的职业时出现。
    pub struct DecodeDeckReply {
        pub ok: bool,
        pub error: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub format: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub heroes: Option<Vec<i64>>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub cards: Option<Vec<DecodedDeckCard>>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub sideboards: Option<Vec<DeckSideboardCard>>,
        /// 备牌明细按 dbfId 去重；原始备牌的 owner/count 仍以上面的 sideboards 为准。
        #[serde(skip_serializing_if = "Option::is_none")]
        pub sideboard_cards: Option<Vec<DecodedDeckCard>>,
        /// 首个英雄的职业（卡库查得到时）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub hero_class: Option<String>,
    }
}

impl DecodeDeckReply {
    /// `{ ok: false, error: <error_code> }`
    #[must_use]
    pub fn failed(error_code: IpcErrorCode) -> Self {
        Self {
            ok: false,
            error: Some(error_code.into()),
            ..Self::default()
        }
    }
}

impl From<IpcResult> for DecodeDeckReply {
    /// 失败信封（越权）→ 本类型，线上同字节（两边 `error` 都恒写出）。
    fn from(r: IpcResult) -> Self {
        Self {
            ok: r.ok,
            error: r.error,
            ..Self::default()
        }
    }
}

/// `get-meta-decks` 成功：`{ ok: true, error: null, data }`。失败走 [`IpcReply::Failed`]：
/// 云统计关着 `disabled`（不出网）、取不到 `unavailable`、`forbidden`。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MetaDecksReply {
    /// 恒 `true`
    pub ok: bool,
    /// 恒 `null`（恒写出：渲染层按键存在判定）
    pub error: Option<String>,
    pub data: crate::types::MetaDecksVM,
}

impl MetaDecksReply {
    /// `{ ok: true, error: null, data }`
    #[must_use]
    pub fn of(data: crate::types::MetaDecksVM) -> Self {
        Self {
            ok: true,
            error: None,
            data,
        }
    }
}
