//! 战绩页 / 卡组库各卡片的展示投影（WASM 批 2 补缺，r10-gaps-a；台账 `ir2/raw/C.md` §4.3「前端不重算宿主
//! 口径」）。
//!
//! 批 2 的 hm-ui 页面（w2-ui-decklib / w2-ui-matches-a / w2-ui-matches-b）有一批数值暂按 TS 公式在前端现算：
//! 四宫格横条的胜率与色阶、战棋统计卡的场均与百分比、原型对阵格的胜率与色阶、战棋场均名次的形状阈值……
//! 这一波由宿主（`hm_data::matches::panels` 等）按同一口径算好、附在回包上，hm-ui 只读。
//!
//! 本模块拥有展示投影及共用的分桶行、胜率色阶；挂到聚合契约上的字段（`MatchSummary.barRows` / `bgStats`、
//! `DeckStats.rateTone` / `lowSample`、`ArchiveSummaryReply.monthRows` …）写在各自的结构体末尾，口径照
//! [`crate::types`] 模块头：`Option` + `skip_serializing_if`（TS `f?: T`），旧宿主缺省即「没有」。
//! `hm_core::match_views` 全量重导出。

use serde::{Deserialize, Serialize};

use crate::macros::contract;

contract! {
    /// 胜负分桶条的一行（WASM 批 1；TS `appMatches/charts.ts` 的 `renderBarSummary` / `appendBarRow`）：
    /// 胜率、色阶、低样本标记由宿主算好，行序即展示顺序。
    pub struct WlBarRowVM {
        /// 桶键（对手职业 / 我方职业 / 月份 `YYYY-MM`；`_` = 未知）
        pub key: String,
        pub w: i64,
        pub l: i64,
        pub tied: i64,
        pub total: i64,
        /// 胜率百分数 0–100（平局不进分母，无胜负记 0）
        pub rate: i64,
        /// `rate` 的色阶（条的颜色与形状通道）
        pub rate_tone: WrTone,
        /// 样本少（0 < total < 200）：悬停说明补「样本少」一行
        pub low_sample: bool,
    }
}

/// 胜率色阶（WASM 批 1）：≥56 高 / ≥45 中 / 其余低，口径同 `src/shared/arena.ts` 的 `arenaOfferWrTone`
/// （渲染层 `wrTone`）。线上字面量就是渲染层的 CSS 类名；形状通道一一对应（高 `good` / 中 `neutral` /
/// 低 `bad`，即 `wrShapeClass`）。宿主由 `hm_data::matches::record::wr_tone` 算好随 VM 下发，
/// 渲染层不再自己比阈值。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub enum WrTone {
    #[serde(rename = "wr-high")]
    High,
    #[default]
    #[serde(rename = "wr-mid")]
    Mid,
    #[serde(rename = "wr-low")]
    Low,
}

impl WrTone {
    /// 线上字面量（= serde 名），也是渲染层的色阶类名。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            WrTone::High => "wr-high",
            WrTone::Mid => "wr-mid",
            WrTone::Low => "wr-low",
        }
    }

    /// 形状通道的类名（TS `wrShapeClass`）：高 `good` / 中 `neutral` / 低 `bad`。
    #[must_use]
    pub const fn shape_class(self) -> &'static str {
        match self {
            WrTone::High => "good",
            WrTone::Mid => "neutral",
            WrTone::Low => "bad",
        }
    }
}

/// 本模块结构体共用的 derive 组合（同 `types.rs` 的 `contract!`：`Option` 字段导出为 TS 可选字段）。
macro_rules! view_contract {
    ($(#[$meta:meta])* pub struct $name:ident { $($body:tt)* }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
        #[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
        #[cfg_attr(feature = "ts-export", ts(optional_fields))]
        #[serde(rename_all = "camelCase")]
        pub struct $name { $($body)* }
    };
}

/// 战棋场均名次的色档（TS `appMatches/ui.ts` 的 `placeShape`，§3.6）：≤3.5 好 / ≥5 差 / 其余中。
///
/// 线上字面量就是渲染层的形状类名（`value shape good|neutral|bad`）。宿主由
/// `hm_data::matches::record::place_tone` 算好随 VM 下发，渲染层不再自己比 3.5 / 5。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub enum PlaceTone {
    #[serde(rename = "good")]
    Good,
    #[default]
    #[serde(rename = "neutral")]
    Neutral,
    #[serde(rename = "bad")]
    Bad,
}

impl PlaceTone {
    /// 线上字面量（= serde 名），也是渲染层的形状类名。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            PlaceTone::Good => "good",
            PlaceTone::Neutral => "neutral",
            PlaceTone::Bad => "bad",
        }
    }
}

view_contract! {
    /// 战绩页「分桶统计」四宫格（`MatchSummary.barRows`；TS `appMatches/charts.ts` 的 `renderMatchCharts`
    /// 四宫格段 + `renderBarSummary` / `appendBarRow` / `durationOrdered`）：行序即展示顺序，胜率 / 色阶 /
    /// 低样本已算好。只算非战棋局（摘要同口径，IR-H2-04）。
    pub struct MatchBarRowsVM {
        /// 我方职业：局数降序（同局数保持摘要顺序）
        pub by_class: Vec<WlBarRowVM>,
        /// 对手职业：同上
        pub vs_class: Vec<WlBarRowVM>,
        /// 先后手（键 `play` / `coin`）：同上
        pub by_coin: Vec<WlBarRowVM>,
        /// 时长（键 `short` / `mid` / `long`）：固定短 / 中 / 长，其余未知键按摘要顺序跟在后面（IR2-E-25）
        pub by_duration: Vec<WlBarRowVM>,
    }
}

view_contract! {
    /// 战棋统计卡英雄表的一行（TS `charts.ts` 的 `renderBgStats` 英雄表、`bgInsights.ts` 的 `renderDuoHeroes`）。
    pub struct MatchBgHeroRowVM {
        /// 基础英雄 id（摘要按基础英雄聚合的键，B3-10）：单人表据此悬停出英雄大图
        pub card_id: String,
        pub name: String,
        pub games: i64,
        /// 场均名次；没有名次时缺省（写「—」）
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub avg: Option<f64>,
        /// 前四率（Duo 表为前二率），0–100 整数；没有名次（或 Duo 英雄缺前二计数）时缺省
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub top_rate: Option<i64>,
        /// 第一率，0–100 整数；没有名次时缺省
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub top1_rate: Option<i64>,
    }
}

view_contract! {
    /// 战棋统计卡的一桶（单人 / Duo）：总览四格、名次墙与英雄表（TS `renderBgStats` 的单人段、
    /// `bgInsights.ts` 的 `renderBgDuoOverview`）。
    pub struct MatchBgBucketStatsVM {
        pub games: i64,
        /// 有名次的局数
        pub place_n: i64,
        /// 场均名次；没有名次时缺省（写「—」）
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub avg: Option<f64>,
        /// 前四率（Duo 为前二率），0–100 整数；没有名次（或 Duo 桶缺前二计数）时缺省
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub top_rate: Option<i64>,
        /// 第一率，0–100 整数；没有名次时缺省
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub top1_rate: Option<i64>,
        /// 名次墙（索引 0 = 第 1 名的局数；单人 8 档 / Duo 4 档，负数记 0）；摘要的名次墙档数不对或
        /// 全为 0 时为空（不画）
        pub wall: Vec<i64>,
        /// 英雄按局数降序（同局数保持摘要顺序）
        pub heroes: Vec<MatchBgHeroRowVM>,
    }
}

view_contract! {
    /// 战棋统计卡（`MatchSummary.bgStats`）：单人 / Duo 两桶（B3-11，Duo 以前二为胜）。两桶都缺省时整卡收起。
    pub struct MatchBgStatsVM {
        /// 单人桶；单人 0 局时缺省（总览与英雄表整块收起，IR2-E-23 / IR-B-06-r1）
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub solo: Option<MatchBgBucketStatsVM>,
        /// Duo 桶；Duo 0 局时缺省
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub duo: Option<MatchBgBucketStatsVM>,
    }
}

view_contract! {
    /// 原型对阵矩阵一格的展示投影（TS `appMatches/archetypeMatrix.ts` 的 `rateOf` / `fillBucketCell`）。
    pub struct ArchetypeCellVM {
        /// 胜率 0–100（平局不进分母）；没有分出胜负的局时缺省（格里不写胜率、说明里写「—」）
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub rate: Option<i64>,
        /// `rate` 的色阶；`rate` 缺省时缺省
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub rate_tone: Option<WrTone>,
        /// 样本少（0 < 局数 < `ArchetypeMatrix.thinMin`）：格挂 `.matrix-thin` 并叠 ○ 样本标记
        pub thin: bool,
    }
}

#[cfg(test)]
mod tests {
    use serde::Serialize;

    use super::{PlaceTone, WrTone};

    /// `as_str` 恰好是 serde 名（线上写出的那个字面量）。
    fn assert_serde_name<T: Serialize>(value: T, name: &str) {
        assert_eq!(
            serde_json::to_value(value).expect("序列化"),
            serde_json::json!(name),
            "{name}：as_str 与 serde 名不一致"
        );
    }

    #[test]
    fn as_str_is_the_serde_name() {
        for tone in [WrTone::High, WrTone::Mid, WrTone::Low] {
            assert_serde_name(tone, tone.as_str());
        }
        for tone in [PlaceTone::Good, PlaceTone::Neutral, PlaceTone::Bad] {
            assert_serde_name(tone, tone.as_str());
        }
    }

    /// 胜率色阶的形状通道（TS `wrShapeClass`）：高 ▲ `good` / 中 ● `neutral` / 低 ▼ `bad`。
    #[test]
    fn wr_tone_shape_class_follows_the_tone() {
        assert_eq!(
            [WrTone::High, WrTone::Mid, WrTone::Low].map(WrTone::shape_class),
            ["good", "neutral", "bad"]
        );
    }
}
