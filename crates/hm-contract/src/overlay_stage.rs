//! 悬浮层贴屏部件的内容契约：留牌贴牌舞台的逐格评分
//! （[`crate::overlay::OverlayVM::mulligan`]）与对手手牌标记层的逐张胶囊（[`crate::overlay::OverlayVM::hand_markers`]）。
//!
//! 「舞台上每一格写什么、徽章挂什么色、胶囊上露哪几格、卡名裁到几个字」由宿主
//! （`hm_core::overlay_stage`）算好下发。
//!
//! # 分工
//!
//! - 显隐门在 [`crate::overlay::OverlayPanelsVM`]（`mulliganStage` / `oppHandMarkers`）；这里只放门开着时的内容；
//! - 几何（舞台矩形与拖动落位、扇形偏移、拥挤错排、胶囊字号）留给 `hm-ui::geometry`；
//! - 主播遮罩的 20 s 窗口是对局态 `GameVM.streamerMaskUntil`，不在这里。
//!
//! 只放纯类型（本 crate 的规矩见 `lib.rs` 模块头）。

use serde::{Deserialize, Serialize};

use crate::mulligan::MulliganAdvice;
use crate::presentation::UiText;

/// 本模块结构体共用的 derive 组合（同 `overlay.rs` 的 `overlay_contract!`；那个宏是文件私有的）。
macro_rules! stage_contract {
    ($(#[$meta:meta])* pub struct $name:ident { $($body:tt)* }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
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
        /// 换牌后在手胜率 0–100，构筑原型可独立展示。
        #[serde(skip_serializing_if = "Option::is_none")]
        pub keep_wr: Option<f64>,
        /// 留牌色阶（有留牌率就给，不论样本是否可靠）：keep 为留牌率 ≥55、swap 为 ≤45、其余 mid；keep 的格子挂「推荐」
        #[serde(skip_serializing_if = "Option::is_none")]
        pub tone: Option<MulliganAdvice>,
        /// 徽章文案：有留牌率时为建议留 / 建议换 / 均可，无留牌数据为空文案
        pub advice: UiText,
        /// 留牌率格的数值（如 55.3%；无数据为空文案）
        pub keep_text: UiText,
        /// 留牌胜率格的数值（同上）
        pub wr_text: UiText,
        /// 赛制有自己的胜率定义时，附上对应标签。
        #[serde(skip_serializing_if = "Option::is_none")]
        pub wr_label: Option<UiText>,
        /// 换牌后在手胜率与同范围基准的百分点差。
        #[serde(skip_serializing_if = "Option::is_none")]
        pub wr_impact: Option<UiText>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub wr_impact_label: Option<UiText>,
        /// 本机同牌表的历史留牌率和起手出现次数。
        #[serde(skip_serializing_if = "Option::is_none")]
        pub personal_keep: Option<UiText>,
        /// 格子头行的样本量（样本 1.2k）；没有样本量缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub sample: Option<UiText>,
        /// 格的整段悬停提示，
        /// 渲染层原样写进 `data-tip` / `title`。卡名（空时用 cardId）之后，有留牌率时再接 ` · ` 与「留牌一句」：
        /// `meta.keep`（留牌率 / 留牌胜率）+ 来源注记（换行接示例数据或云统计
        /// 来源句；留牌率与留牌胜率有一项从非切片总表补回时不带切片）+ ` · ` 样本 N（原值，不压缩）。卡名、cardId 与
        /// 留牌数据全空时缺省
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub tip: Option<UiText>,
    }
}

stage_contract! {
    /// 留牌阶段「全卡组留牌一览」抽屉里的一行主牌。
    pub struct MulliganDeckRowVM {
        pub card_id: String,
        pub name: String,
        pub cost: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub rarity: Option<String>,
        pub count: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub keep_pct: Option<f64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub wr_impact: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub personal_keep: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub personal_wr_impact: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub drawn_wr: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub sample: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub tip: Option<UiText>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub in_hand: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub mulliganed: Option<bool>,
    }
}

stage_contract! {
    /// 留牌舞台顶栏的一枚维度筛选切换胶囊（点击写入 `settingKey = nextValue`）。
    pub struct MulliganFilterPillVM {
        pub setting_key: String,
        pub next_value: String,
        pub label: UiText,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub active: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub tip: Option<UiText>,
    }
}

stage_contract! {
    /// 留牌贴牌舞台（`OverlayVM.mulligan`；`panels.mulliganStage` 为真时宿主给）。
    pub struct MulliganStageVM {
        /// 候选 3–4 格：去掉幸运币，按 ZONE_POSITION、费用、卡名排序，多的截到 4
        pub cards: Vec<MulliganStageCardVM>,
        /// 有一格有样本量：每格都出头行（没有样本量的格子头行留空，各格保持对齐）
        pub with_head: bool,
        /// 整排都没有留牌率时的原因（真机缺陷 #9）：渲染层收起四格占位、改出一枚原因胶囊（同竞技场舞台 `.arena-draft-miss`）；
        /// 有一格有留牌率就缺省（逐格徽章已能说明）
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub miss: Option<UiText>,
        /// 全卡组留牌一览行（已绑卡组时给出）。
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pub deck: Vec<MulliganDeckRowVM>,
        /// 当前统计切片上下文摘要（如「钻石–传说 · 上次补丁」或「地下竞技场 · 对阵法师」）。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub slice: Option<UiText>,
        /// 一键切换切片对应的设置键（如 `constructedRank` / `arenaTimeSlice`）。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub slice_key: Option<String>,
        /// 一键切换切片的目标值。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub slice_next: Option<String>,
        /// 顶栏多维行内筛选胶囊（先后手 / 对手职业 / 段位 / 时间窗 / 数据来源）。
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pub filters: Vec<MulliganFilterPillVM>,
        /// 顶栏样本量与基准胜率摘要胶囊。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub sample_pill: Option<UiText>,
    }
}

/// 对手手牌标记胶囊的来源角标（图标与对手面板行同一套，按偷取、锻造、礼品、生成的优先级取第一条）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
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
    /// 由延迟效果取回（`i-undo`）
    Recovered,
    /// 通过探底抽入手牌（`i-dredge`）
    Dredged,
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
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub health_payment: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub temporary: Option<bool>,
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
        /// 入手的游戏回合：与 `turn` 胶囊文字里的数同一个（悬停键值表「入手回合」行用它，不必从 `turn` 的变量里
        /// 抠）；调度期（起手、或回合标签还没落地）缺省
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub round: Option<i64>,
        /// 预备减费值（仅 `prepared == Some(true)` 且有明确减费量时给出）
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub prepare_discount: Option<i64>,
        /// 序列信息短标签
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub sequence_info: Option<String>,
        /// 献祭（Immolate）燃烧剩余回合数
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub immolate_turns: Option<i64>,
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
        assert_eq!(v["keepText"]["raw"], "61.5%");
        for absent in ["pos", "keepWr", "sample", "tip"] {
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
        for absent in ["prepared", "cost", "name", "buffs", "aged", "round"] {
            assert!(v.get(absent).is_none(), "缺省的 {absent} 不写出：{v}");
        }
        let back: OppHandMarkerChipVM = serde_json::from_value(v).expect("反序列化");
        assert_eq!(back, chip);

        // tip / round：有值时线上键名 camelCase，往返不变
        let titled = MulliganStageCardVM {
            tip: Some(UiText::join(
                vec![UiText::raw("火球术"), UiText::key("meta.keep")],
                " · ",
            )),
            ..card
        };
        let v = serde_json::to_value(&titled).expect("序列化");
        assert_eq!(v["tip"]["parts"][0]["raw"], "火球术");
        assert_eq!(v["tip"]["sep"], " · ");
        let back: MulliganStageCardVM = serde_json::from_value(v).expect("反序列化");
        assert_eq!(back, titled);
        let entered = OppHandMarkerChipVM {
            turn: UiText::key("overlay.oppHandMarkTurn"),
            round: Some(3),
            ..OppHandMarkerChipVM::default()
        };
        let v = serde_json::to_value(&entered).expect("序列化");
        assert_eq!(v["round"], 3);
        let back: OppHandMarkerChipVM = serde_json::from_value(v).expect("反序列化");
        assert_eq!(back, entered);
    }
}
