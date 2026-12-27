//! 竞技场选秀悬浮层的渲染契约：`AppState.arenaDraft`。
//!
//! 「舞台上画三张父卡的四格还是一枚原因胶囊、每格写什么数字上什么色、提示里说哪几句、独立竞技场窗
//! 列表的右侧与胜率格写什么、重抽参考的建议行与分节文案」由宿主（`hm_data::arena::draft_view`）
//! 判定、随帧下发；渲染层只按它建 DOM。
//!
//! # 与 `hs.arenaOffer` / `hs.arenaRedraft` 的分工
//!
//! 候选与重抽参考的**数据**（名字 / 费用 / 稀有度 / `wrTone` / 推荐 / 样本少 / 礼包子卡 / 替换张数）照旧在
//! `hs.arenaOffer.cards` / `hs.arenaRedraft.cards`（主窗竞技场页也读）；本 VM 只放悬浮层要的**展示投影**，
//! 不重复数据字段。列表行 [`ArenaDraftListVM::rows`](crate::arena_draft::ArenaDraftListVM::rows) 与 `hs.arenaOffer.cards`、重抽行
//! [`ArenaDraftRedraftVM::rows`](crate::arena_draft::ArenaDraftRedraftVM::rows) 与 `hs.arenaRedraft.cards` 都是同序一一对应（同一帧同一份数据算出）；舞台的三张
//! 父卡 [`ArenaDraftStageVM::cards`](crate::arena_draft::ArenaDraftStageVM::cards) 是自足的（舞台只画评分，不画名字 / 费用）。
//!
//! # 不在这里的
//!
//! - 舞台几何（1.4H × H、默认居中、拖拽落位 `overlayPosArena`）与格内字号（`overlayStageScale`）：归 `hm-ui::geometry`；
//! - 舞台 / 列表面板整块显不显：`AppState.overlay` 的 `panels.arenaStage` / `solo.arena`；
//! - 固定标签（列表标题 `overlay.arenaDraft`、礼包标记 `arena.offerPackage`、整组分提示 `arena.packageTip`、
//!   重抽分节标题 `arena.redraftTitle` 与其提示 `arena.redraftTip`、推荐胶囊 `arena.offerRecommended`）：
//!   不随数据变，渲染层直接取词。
//!
//! 只放纯类型（本 crate 的规矩见 `lib.rs` 模块头）。

use serde::{Deserialize, Serialize};

use crate::presentation::{DeckRunes, UiText};

/// 标注实际轮抽胜场档样本；旧版帧可能仅标识为高胜档。
pub fn high_pick_rate_label(threshold: Option<i64>) -> UiText {
    threshold.map_or_else(
        || UiText::key("arena.refPickRateHigh"),
        |wins| {
            UiText::with_vars(
                "arena.pickRateAtWins",
                [("n", UiText::raw(wins.to_string()))],
            )
        },
    )
}

/// 本模块结构体共用的 derive 组合，与 `macros.rs` 中的 `contract!` 一致。
macro_rules! arena_draft_contract {
    ($(#[$meta:meta])* pub struct $name:ident { $($body:tt)* }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
        #[serde(rename_all = "camelCase")]
        pub struct $name { $($body)* }
    };
}

/// 全屏舞台画什么（三选一）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ArenaDraftStageKind {
    /// 三张父卡的评分格
    Offer,
    /// 重抽改牌阶段：只有一行「可考虑替换」
    Redraft,
    /// 一枚原因胶囊：读不到三张父卡，或三张父卡的统计全缺
    #[default]
    Miss,
}

/// 独立竞技场窗的列表面板画什么（三支）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ArenaDraftListKind {
    /// 候选行（统计全缺时顶上一行说明；重抽中尾部再接重抽参考分节）
    Offer,
    /// 没有三选一、只有重抽参考（重抽的改牌阶段）
    Redraft,
    /// Complete or partially known deck on the ready-up screen.
    Ready,
    /// 等待卡（`.waiting-card`），状态行写五档原因
    #[default]
    Waiting,
}

/// 舞台格数值的类名；线上字面量就是 CSS 类名。缺省 = 不挂类名。
///
/// 形状通道：`impact-pos` 补 ▲（`shape('good')`）、`impact-neg` 补 ▼（`shape('bad')`），其余不补。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ArenaStatTone {
    /// 影响值为正
    #[serde(rename = "impact-pos")]
    ImpactPos,
    /// 影响值为负
    #[serde(rename = "impact-neg")]
    ImpactNeg,
    /// 影响值恰为 0
    #[serde(rename = "impact-mid")]
    ImpactMid,
    /// 英雄分级 S
    #[serde(rename = "tier-s")]
    TierS,
    /// 英雄分级 A
    #[serde(rename = "tier-a")]
    TierA,
    /// 英雄分级 B
    #[serde(rename = "tier-b")]
    TierB,
    /// 英雄分级 C
    #[serde(rename = "tier-c")]
    TierC,
    /// 英雄分级 D
    #[serde(rename = "tier-d")]
    TierD,
    /// 英雄分级 E
    #[serde(rename = "tier-e")]
    TierE,
}

arena_draft_contract! {
    /// 舞台评分格里的一格（`.arena-draft-stat`）。
    pub struct ArenaDraftStatVM {
        /// 格标签（`.label`）
        pub label: UiText,
        /// 格数值（`.value`）：宿主已格式化（`1.25` / `-0.40` / `71.0%`）；没有值的格整格不出
        pub value: String,
        /// 数值的类名；缺省 = 不挂类名
        #[serde(skip_serializing_if = "Option::is_none")]
        pub tone: Option<ArenaStatTone>,
    }
}

arena_draft_contract! {
    /// 舞台上的一张父卡（`.arena-draft-card-widget`）。
    pub struct ArenaDraftWidgetVM {
        /// 卡 id（与 `hs.arenaOffer.cards` 里那张同 id）
        pub card_id: String,
        /// 推荐：`.arena-offer-best` + 「推荐」胶囊
        pub recommended: bool,
        /// 整块的悬停提示：名字 · 胜率口径 · 胜率 · 样本 · 打出胜率 · 高胜选率差 · 选后卡组 · 评分 · 卡组修正 · 同族 · 整组分
        pub tip: UiText,
        /// 格头行左「样本 2.4k」；本张没有样本量或三张都不出格头行时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub sample: Option<UiText>,
        /// 四格（顺序即 DOM 顺序）：抽到影响 / 对套牌影响 / 选取率 / 6+ 胜选取率
        pub stats: Vec<ArenaDraftStatVM>,
        /// 整组分格（`.arena-draft-package`）的数值：`52.3 / 47.0`，部分组员有数据时补 ` · 2/3`；不是传说组父卡时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub package: Option<String>,
        /// 样本偏少告警标记（三选一舞台显著提示）。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub low_data: Option<bool>,
        /// 与当前已选套牌产生的实时协同张数（>0 时在舞台格上展示）。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub synergy_count: Option<i64>,
        /// 选英雄阶段的职业选牌策略短评（非英雄选择时缺省）。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub hero_tip: Option<UiText>,
    }
}

arena_draft_contract! {
    /// 全屏舞台（`#arena-draft-stage` 的 `#arena-draft-options`）。
    pub struct ArenaDraftStageVM {
        /// 画什么
        pub kind: ArenaDraftStageKind,
        /// kind = offer：三张父卡，从左到右（去掉礼包子卡后的前三张）；其余为空
        pub cards: Vec<ArenaDraftWidgetVM>,
        /// kind = offer：三格都出格头行（任一张有样本量；保持三格行高一致）
        pub with_head: bool,
        /// kind = offer：舞台下方注记（`.arena-draft-note`）：统计模式 · 样本口径；两项都没有时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub note: Option<UiText>,
        /// kind = offer / redraft：重抽建议行（`.arena-draft-redraft`）；没有可标的牌时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub redraft: Option<UiText>,
        /// kind = miss：原因胶囊（`.arena-draft-miss`）的全文；读不到候选时带主窗参考榜指引，统计全缺时不带
        #[serde(skip_serializing_if = "Option::is_none")]
        pub miss: Option<UiText>,
        /// 当前展示的是地下竞技场传说包竖排弹层子卡（触发 `.is-package-popup` 竖排定位）。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub package_popup: Option<bool>,
    }
}

arena_draft_contract! {
    /// 独立竞技场窗列表里的一行候选（与 `hs.arenaOffer.cards` 同序一一对应）。
    pub struct ArenaDraftRowVM {
        /// 卡 id（对齐校验用）
        pub card_id: String,
        /// 行右侧：推荐时「推荐」，否则「评分 55.2」；都没有时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub right: Option<UiText>,
        /// 胜率格（`.pct`，类名用卡的 `wrTone`）；没有胜率时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub pct: Option<UiText>,
        /// 胜率格的悬停提示（舞台整块提示去掉名字那一段）；没有胜率时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub tip: Option<UiText>,
        /// 行尾整组分（`.arena-offer-package-score`）：「整组 均 52.3 · 低 47.0」，部分组员有数据时补「 · 2/3」；不是传说组父卡时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub package: Option<UiText>,
    }
}

arena_draft_contract! {
    /// 重抽参考里的一行（与 `hs.arenaRedraft.cards` 同序一一对应；替换标记与样本少读那张卡）。
    pub struct ArenaDraftRedraftRowVM {
        /// 卡 id（对齐校验用）
        pub card_id: String,
        /// 行右侧：标了「可考虑替换」时写它（两份只标一份时写「可考虑替换 1 张」）；不在建议之列时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub right: Option<UiText>,
        /// 分数格（`.pct`）：`41.0`；无评分时「无数据」
        pub pct: UiText,
        /// 整行提示：胜率 · 样本 · 样本少 · 替换说明；四项都没有时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub tip: Option<UiText>,
    }
}

arena_draft_contract! {
    /// 独立竞技场窗里的重抽参考分节（`appendArenaRedraftSection`）。
    pub struct ArenaDraftRedraftVM {
        /// 分节副标题（`.arena-redraft-sub`）
        pub sub: UiText,
        /// 整副按分从低到高（与 `hs.arenaRedraft.cards` 同序）
        pub rows: Vec<ArenaDraftRedraftRowVM>,
    }
}

arena_draft_contract! {
    /// 独立竞技场窗的列表面板（`#arena-draft-panel`）。
    pub struct ArenaDraftListVM {
        /// 画什么
        pub kind: ArenaDraftListKind,
        /// 副标题（`#arena-draft-sub`）：统计模式 · 样本口径；两项都没有时缺省（写空）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub sub: Option<UiText>,
        /// kind = waiting：等待卡状态行（五档原因，与舞台原因胶囊同源）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub waiting: Option<UiText>,
        /// kind = offer：候选统计全缺时列表顶上的说明（`.arena-draft-miss-note`）；有统计时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub stats_miss: Option<UiText>,
        /// kind = offer：候选行，与 `hs.arenaOffer.cards` 同序一一对应；其余为空
        pub rows: Vec<ArenaDraftRowVM>,
        /// 重抽参考分节：kind = redraft 恒有；kind = offer 时重抽中才有
        #[serde(skip_serializing_if = "Option::is_none")]
        pub redraft: Option<ArenaDraftRedraftVM>,
    }
}

arena_draft_contract! {
    /// 已选牌表的一行，以及会与它产生协同的当前选项。
    pub struct ArenaDraftedCardVM {
        pub card_id: String,
        pub name: String,
        pub cost: i64,
        pub count: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub rarity: Option<String>,
        /// 卡牌类型（`MINION` / `SPELL` / `WEAPON` / `LOCATION` 等），供选牌摘要统计构成。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub card_type: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub pick_rate: Option<f64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub pick_rate_tip: Option<UiText>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub deck_impact: Option<f64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub deck_impact_tip: Option<UiText>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pub linked_options: Vec<String>,
        /// Current options involved in a possible discard, separate from support.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pub discard_options: Vec<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pub conditional_options: Vec<ArenaDraftConditionalOption>,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ArenaDraftCondition {
    WeaponSlot,
    HeroAttackBonus,
    DiscoverThenCast,
    RandomPirate,
    ObtainCoin,
    HoldCoin,
    UpgradeCoin,
    GenerateOutcast,
    DrawOutcast,
    ProvideTreant,
    ControlMech,
    ControlMurloc,
    ObtainEnemyTargetSpell,
    TargetEnemyWithQuickdraw,
    TargetEnemyWithoutQuickdraw,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArenaDraftConditionalOption {
    pub card_id: String,
    pub condition: ArenaDraftCondition,
}

arena_draft_contract! {
    /// 竞技场选秀悬浮层（`AppState.arenaDraft`）：全屏舞台与独立竞技场窗两份展示，各窗口只读自己那份。
    pub struct ArenaDraftVM {
        /// 全屏悬浮层的三选一舞台
        pub stage: ArenaDraftStageVM,
        /// 独立竞技场窗的列表面板
        pub list: ArenaDraftListVM,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pub drafted: Vec<ArenaDraftedCardVM>,
        /// 死亡骑士已选套牌符文需求（非死骑或 0 符文时缺省）。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub runes: Option<DeckRunes>,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 线上字面量：舞台格类名就是 CSS 类名，两个 kind 枚举是小写。
    #[test]
    fn wire_literals() {
        let tones = [
            (ArenaStatTone::ImpactPos, "impact-pos"),
            (ArenaStatTone::ImpactNeg, "impact-neg"),
            (ArenaStatTone::ImpactMid, "impact-mid"),
            (ArenaStatTone::TierS, "tier-s"),
            (ArenaStatTone::TierA, "tier-a"),
            (ArenaStatTone::TierB, "tier-b"),
            (ArenaStatTone::TierC, "tier-c"),
            (ArenaStatTone::TierD, "tier-d"),
            (ArenaStatTone::TierE, "tier-e"),
        ];
        for (tone, want) in tones {
            assert_eq!(serde_json::to_value(tone).expect("序列化"), want);
        }
        let stage = [
            (ArenaDraftStageKind::Offer, "offer"),
            (ArenaDraftStageKind::Redraft, "redraft"),
            (ArenaDraftStageKind::Miss, "miss"),
        ];
        for (kind, want) in stage {
            assert_eq!(serde_json::to_value(kind).expect("序列化"), want);
        }
        let list = [
            (ArenaDraftListKind::Offer, "offer"),
            (ArenaDraftListKind::Redraft, "redraft"),
            (ArenaDraftListKind::Waiting, "waiting"),
        ];
        for (kind, want) in list {
            assert_eq!(serde_json::to_value(kind).expect("序列化"), want);
        }
    }

    /// 可选字段缺省时不写出、必填字段恒写出（默认值即「原因胶囊 + 等待卡」的空壳）。
    #[test]
    fn default_shape() {
        let v = serde_json::to_value(ArenaDraftVM::default()).expect("序列化");
        assert_eq!(
            v,
            serde_json::json!({
                "stage": { "kind": "miss", "cards": [], "withHead": false },
                "list": { "kind": "waiting", "rows": [] },
            })
        );
    }
}
