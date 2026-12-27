//! 悬浮层计数徽章的渲染契约。
//!
//! 宿主 `hm_core::counters::badges` 逐帧产出 [`CounterBadgeVM`](crate::badges::CounterBadgeVM) 列表挂到 `AppState.counterBadges`：
//! 每枚徽章显不显、写什么字、属于哪一节、默认收起态露不露、要不要上危险色，全由宿主判定；渲染层只按它建
//! 徽章，不再读 `CountersVM` 的原始字段自己判 Auto / 拼数值。
//!
//! 只放纯类型（本 crate 的规矩见 `lib.rs` 模块头）。本模块直接列出派生，不使用 `macros.rs` 的 `contract!`：
//! `SpecialCounterId` 没有 `Default`，[`CounterBadgeVM`](crate::badges::CounterBadgeVM) 因此也不派生 `Default`。

use serde::{Deserialize, Serialize};

use crate::counters::{CounterSide, SpecialCounterId};
use crate::presentation::UiText;

/// 徽章所属小节（色调点 / 分组）：与设置页「计数器」组的五个小节同一张表。
/// `match` 表示对局内使用的徽章。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CounterBadgeTone {
    /// 回合
    #[default]
    Turn,
    /// 对局（悬浮层旧名 `game`）
    Match,
    /// 资源
    Resource,
    /// 部落
    Tribe,
    /// 卡牌
    Card,
}

/// 一枚计数徽章（`AppState.counterBadges` 的元素）。
///
/// 列表里只有「该侧可得 → 有数据 → 三态判定为显示」的徽章：我方在前、对手在后，各侧按 `SPECIAL_COUNTER_IDS`
/// 的顺序，也是 DOM 顺序。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CounterBadgeVM {
    /// 计数器 id（`data-counter`）
    pub id: SpecialCounterId,
    /// 哪一侧：`mine` 进卡组面板的 `#deck-counters`、`opp` 进对手面板的 `#opp-counters`
    pub side: CounterSide,
    /// 所属小节（`tone-*` 类）
    pub tone: CounterBadgeTone,
    /// 标签（`.counter-label`）：恒为 `counter.<id>`
    pub label: UiText,
    /// 数值（`.counter-val`）
    pub text: UiText,
    /// 悬停详情（title 与文字浮窗正文）：`标签 · 数值` 换行接 `counterTip.<id>`
    pub tip: UiText,
    /// 默认收起态里露出（每侧前 6 枚；锁定穿透时全为 true）；false 的计入「+N」，渲染层展开后照样画
    pub visible: bool,
    /// 数值本身是坏消息（疲劳即将致命）：`.bad` + ▼ 形状；只写 `true`
    #[serde(skip_serializing_if = "Option::is_none")]
    pub danger: Option<bool>,
    /// 数值文案恰为 `0`：`.zero` 降级；只写 `true`
    #[serde(skip_serializing_if = "Option::is_none")]
    pub zero: Option<bool>,
    /// 代表卡牌原画 ID（圆形缩略图 `tile/{id}.png`；支持职业/本回合动态替换）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon_card_id: Option<String>,
}
