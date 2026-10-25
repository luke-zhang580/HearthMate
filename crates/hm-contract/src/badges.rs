//! 悬浮层计数徽章的渲染契约（WASM 批 4，O-03；台账 `ir2/raw/C.md` §1.1）。
//!
//! 宿主 `hm_core::counters::badges` 逐帧产出 [`CounterBadgeVM`] 列表挂到 `AppState.counterBadges`：
//! 每枚徽章显不显、写什么字、属于哪一节、默认收起态露不露、要不要上危险色，全由宿主判定；渲染层只按它建
//! 徽章，不再读 `CountersVM` 的原始字段自己判 Auto / 拼数值（TS `overlayHud.ts` 的 `COUNTER_SPECS`）。
//!
//! 只放纯类型（本 crate 的规矩见 `lib.rs` 模块头）。派生写在这里而不借 `types.rs` 的 `contract!` 宏：宏是那个
//! 文件私有的；且 `SpecialCounterId` 没有 `Default`，[`CounterBadgeVM`] 也就不派生 `Default`。

use serde::{Deserialize, Serialize};

use crate::counters::{CounterSide, SpecialCounterId};
use crate::presentation::UiText;

/// 徽章所属小节（色调点 / 分组）：与设置页「计数器」组的五个小节同一张表（TS `src/shared/counters.ts` 的
/// `CounterTone` / `SPECIAL_COUNTER_TONE`）。悬浮层 `overlayHud.ts` 把「对局」叫 `game`，与这里的 `match` 同义。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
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
/// 的顺序（= TS `COUNTER_SPECS` 的顺序，即 DOM 顺序）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(optional_fields))]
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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tip: Option<UiText>,
    /// 默认收起态里露出（每侧前 6 枚；锁定穿透时全为 true）；false 的计入「+N」，渲染层展开后照样画
    pub visible: bool,
    /// 数值本身是坏消息（疲劳即将致命）：`.bad` + ▼ 形状；只写 `true`
    #[serde(skip_serializing_if = "Option::is_none")]
    pub danger: Option<bool>,
    /// 数值文案恰为 `0`：`.zero` 降级；只写 `true`
    #[serde(skip_serializing_if = "Option::is_none")]
    pub zero: Option<bool>,
}
