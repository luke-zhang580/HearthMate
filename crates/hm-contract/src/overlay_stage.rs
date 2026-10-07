//! 悬浮层贴屏部件的内容契约（WASM 批 4 O-04 / O-07d，台账 `ir2/raw/C.md` §1.1）：留牌贴牌舞台的逐格评分
//! （[`crate::overlay::OverlayVM::mulligan`]）与对手手牌标记层的逐张胶囊（[`crate::overlay::OverlayVM::hand_markers`]）。
//!
//! 此前「舞台上每一格写什么、徽章挂什么色、胶囊上露哪几格、卡名裁到几个字」全在渲染层
//! （`src/renderer/src/overlayConstructed/mulligan.ts` 的 `mulliganAdvice` / `renderMulliganOnCards`，
//! `oppHandMarkers.ts` 的 `buildMarkerChip`，`src/shared/overlay/panel.ts` 的 `mulliganOfferCards` /
//! `mullKeepTone` / `mullKeepAdviceTrusted` / `oppHandMarkerTurn` / `oppHandMarkerName`）。批 4 起由宿主
//! （`hm_core::overlay_stage`）按同一套分支算好下发。
//!
//! # 分工
//!
//! - 显隐门在 [`crate::overlay::OverlayPanelsVM`]（`mulliganStage` / `oppHandMarkers`）；这里只放门开着时的内容；
//! - 几何（舞台矩形与拖动落位、扇形偏移、拥挤错排、胶囊字号）留给 `hm-ui::geometry`；
//! - 主播遮罩的 20 s 窗口是对局态 `GameVM.streamerMaskUntil`（O-07g），不在这里。
//!
//! 只放纯类型（本 crate 的规矩见 `lib.rs` 模块头）。

use serde::{Deserialize, Serialize};

use crate::types::{MulliganAdvice, UiText};

/// 本模块结构体共用的 derive 组合（同 `overlay.rs` 的 `overlay_contract!`；那个宏是文件私有的）。
macro_rules! stage_contract {
    ($(#[$meta:meta])* pub struct $name:ident { $($body:tt)* }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
        #[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
        #[cfg_attr(feature = "ts-export", ts(optional_fields))]
        #[serde(rename_all = "camelCase")]
        pub struct $name { $($body)* }
    };
}

stage_contract! {
    /// 留牌贴牌舞台的一格（与游戏换牌展示牌对位）。
    pub struct MulliganStageCardVM {
        pub card_id: String,
        /// 卡名（悬停提示的标题；卡库查不到时是 cardId）
        pub name: String,
        /// 调度展示牌的 ZONE_POSITION（缺省的排在后面）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub pos: Option<i64>,
        /// 留牌率 0–100；无留牌数据缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub keep_pct: Option<f64>,
        /// 留牌胜率 0–100；只在有留牌率时给
        #[serde(skip_serializing_if = "Option::is_none")]
        pub keep_wr: Option<f64>,
        /// 留牌数据可当建议：非演示、非跨原型聚合、标了可靠、有样本数、不是从非切片总表补回的
        pub trusted: bool,
        /// 留牌色阶（可信时才给）：keep 为留牌率 ≥55、swap 为 ≤45、其余 mid；keep 的格子挂「推荐」
        #[serde(skip_serializing_if = "Option::is_none")]
        pub tone: Option<MulliganAdvice>,
        /// 有留牌数据但不可信：徽章前挂 ○（sample 形状），数值照常显示
        pub low_sample: bool,
        /// 徽章文案：可信时为建议留 / 建议换 / 均可，不可信时写原因（示例 / 聚合数据 / 样本不足），无数据为无统计
        pub advice: UiText,
        /// 留牌率格的数值（如 55.3%；无数据为 —）
        pub keep_text: UiText,
        /// 留牌胜率格的数值（同上）
        pub wr_text: UiText,
        /// 格子头行的样本量（样本 1.2k）；没有样本量缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub sample: Option<UiText>,
    }
}

stage_contract! {
    /// 留牌贴牌舞台（`OverlayVM.mulligan`；`panels.mulliganStage` 为真时宿主给）。
    pub struct MulliganStageVM {
        /// 候选 3–4 格：去掉幸运币，按 ZONE_POSITION、费用、卡名排序，多的截到 4
        pub cards: Vec<MulliganStageCardVM>,
        /// 有一格有样本量：每格都出头行（没有样本量的格子头行留空，各格保持对齐）
        pub with_head: bool,
    }
}

/// 对手手牌标记胶囊的来源角标（图标与对手面板行同一套，按偷取、锻造、礼品、生成的优先级取第一条）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum OppHandMarkerBadge {
    /// 从我方偷走（`i-steal`）
    Stolen,
    /// 锻造完成（`i-forge`）
    Forged,
    /// 噩梦礼品（`i-gift`）
    Gift,
    /// 生成牌（`i-sparkle`）
    Created,
}

stage_contract! {
    /// 对手手牌标记层的一枚胶囊（`OverlayVM.handMarkers.chips[i]` 对应 `opp.hand[i]`，同下标）。
    pub struct OppHandMarkerChipVM {
        /// 左端入手回合：起手或回合标签未落地写调度标记，其余写游戏回合
        pub turn: UiText,
        /// 来源角标；拥挤态的已知牌不出（来源进悬停提示）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub badge: Option<OppHandMarkerBadge>,
        /// 已预备角标（拥挤态不出）；只写 true
        #[serde(skip_serializing_if = "Option::is_none")]
        pub prepared: Option<bool>,
        /// 身份已知（cardId 与卡名都有）时的费用宝石；未知牌缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub cost: Option<i64>,
        /// 卡名缩写：身份已知且不拥挤时给，按全宽字记 1、其余记 0.5 的宽度预算 4 裁剪，裁过补省略号
        #[serde(skip_serializing_if = "Option::is_none")]
        pub name: Option<String>,
        /// 增益角标的计数（拥挤态不出）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub buffs: Option<i64>,
        /// 久持（在手满 4 个游戏回合）：只压一档字色；只写 true
        #[serde(skip_serializing_if = "Option::is_none")]
        pub aged: Option<bool>,
    }
}

stage_contract! {
    /// 对手手牌标记层（`OverlayVM.handMarkers`；`panels.oppHandMarkers` 为真时宿主给）。
    pub struct OppHandMarkersVM {
        /// 手牌拥挤（≥7 张）：已知牌只留回合与宝石、未知牌只留回合与来源，其余进悬停提示
        pub compact: bool,
        /// 逐张胶囊，顺序同 `opp.hand`（已按 ZONE_POSITION 排好）
        pub chips: Vec<OppHandMarkerChipVM>,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 线上字面量与可选字段：角标四值、色阶沿用调度建议的 keep / swap / mid，缺省字段不写出。
    #[test]
    fn wire_literals_and_omitted_optionals() {
        for (badge, lit) in [
            (OppHandMarkerBadge::Stolen, "stolen"),
            (OppHandMarkerBadge::Forged, "forged"),
            (OppHandMarkerBadge::Gift, "gift"),
            (OppHandMarkerBadge::Created, "created"),
        ] {
            assert_eq!(
                serde_json::to_value(badge).expect("序列化"),
                serde_json::Value::from(lit)
            );
        }
        let card = MulliganStageCardVM {
            card_id: "CS2_029".to_string(),
            name: "火球术".to_string(),
            keep_pct: Some(61.5),
            trusted: true,
            tone: Some(MulliganAdvice::Keep),
            advice: UiText::key("overlay.mullAdvKeep"),
            keep_text: UiText::raw("61.5%"),
            wr_text: UiText::raw("—"),
            ..MulliganStageCardVM::default()
        };
        let v = serde_json::to_value(&card).expect("序列化");
        assert_eq!(v["cardId"], "CS2_029");
        assert_eq!(v["keepPct"], 61.5);
        assert_eq!(v["tone"], "keep");
        assert_eq!(v["lowSample"], false);
        assert_eq!(v["keepText"]["raw"], "61.5%");
        for absent in ["pos", "keepWr", "sample"] {
            assert!(v.get(absent).is_none(), "缺省的 {absent} 不写出：{v}");
        }
        let back: MulliganStageCardVM = serde_json::from_value(v).expect("反序列化");
        assert_eq!(back, card);

        let chip = OppHandMarkerChipVM {
            turn: UiText::key("overlay.oppHandMarkMull"),
            badge: Some(OppHandMarkerBadge::Created),
            ..OppHandMarkerChipVM::default()
        };
        let v = serde_json::to_value(&chip).expect("序列化");
        assert_eq!(v["badge"], "created");
        for absent in ["prepared", "cost", "name", "buffs", "aged"] {
            assert!(v.get(absent).is_none(), "缺省的 {absent} 不写出：{v}");
        }
        let back: OppHandMarkerChipVM = serde_json::from_value(v).expect("反序列化");
        assert_eq!(back, chip);
    }
}
