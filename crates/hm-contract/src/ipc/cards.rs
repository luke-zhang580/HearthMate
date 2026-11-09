//! 卡牌命令的回包：卡牌搜索与职业英雄的 dbfId。

use super::*;

ipc_contract! {
    /// `search-cards` 的一张牌。
    pub struct SearchCardRow {
        #[serde(skip_serializing_if = "Option::is_none")]
        pub construction: Option<DeckConstructionCard>,
        /// 构筑符文需求；无符文的牌给零值。
        pub rune_cost: crate::types::DeckRunes,
        pub deck_eligible: bool,
        /// 标准卡池事实；卡池过期或信息缺失时不作确定判断。
        #[serde(skip_serializing_if = "Option::is_none")]
        pub standard_legal: Option<bool>,
        pub card_id: String,
        pub name: String,
        pub cost: i64,
        /// 卡库里没有 dbfId 的牌（记 0）缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub dbf_id: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub rarity: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub card_class: Option<String>,
        #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
        pub card_type: Option<String>,
        /// 多职业牌的全部职业（卡库 `classes`）；单职业 / 中立牌缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub classes: Option<Vec<String>>,
    }
}

ipc_contract! {
    /// `search-cards` 的返回：多取一条判断是否截断，渲染层据此提示「结果已截断」。
    pub struct SearchCardsReply {
        pub cards: Vec<SearchCardRow>,
        /// 宿主按上限截断了结果（还有更多匹配）
        pub truncated: bool,
    }
}

ipc_contract! {
    /// `hero-dbf-for-class` 的返回：成功 `{ ok: true, error: null, dbfId }`；失败 `{ ok: false, error }`
    /// （`noClass` / `cardsUnavailable` / `heroMissing`）。
    pub struct HeroDbfReply {
        pub ok: bool,
        pub error: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub dbf_id: Option<i64>,
    }
}

impl From<IpcResult> for HeroDbfReply {
    /// 失败信封（越权 / `noClass` / `cardsUnavailable` / `heroMissing`）→ 本类型，线上同字节（两边 `error`
    /// 都恒写出）。
    fn from(r: IpcResult) -> Self {
        Self {
            ok: r.ok,
            error: r.error,
            dbf_id: None,
        }
    }
}
