//! 悬浮层构筑·卡组面板的渲染契约。
//!
//! 概率、胜率与来源、行联动、灰显与收起、已知牌位置文案及底栏派生由 `hm_core::deck_panel` 计算：
//!
//! - 对局态的逐行事实挂在既有结构体末尾（`CardVM.drawOdds` / `.meta` / `.linked` / `.hidden` / `.depleted`、
//!   `DeckVM.linkKeys` / `.oddsColumn` / `.metaNotes`、`DeckKnownCardVM.sourceText` / `.positionText`），进 `tracker_vm` 金标；
//! - 面板级、只画在悬浮层类窗口的几样（告警行、底栏「今日」与思考胶囊）放 [`DeckPanelVM`](crate::deck_panel::DeckPanelVM)，挂 `AppState.deckPanel`
//!   （帧按窗口裁剪：主窗整键不带）。
//!
//! 这里只放形状（本 crate 的规矩见 `lib.rs` 模块头）；文案一律 [`UiText`](crate::presentation::UiText)（渲染规则见其文档）。

use serde::{Deserialize, Serialize};

use crate::presentation::{StatusTone, UiText};

/// 本模块结构体共用的 derive 组合（同 `types.rs` 的 `contract!`）。
macro_rules! deck_panel_contract {
    ($(#[$meta:meta])* pub struct $name:ident { $($body:tt)* }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
        #[serde(rename_all = "camelCase")]
        pub struct $name { $($body)* }
    };
}

deck_panel_contract! {
    /// 抽牌概率的一个累计档（`DrawOddsVM.within` 的元素）。
    pub struct DrawWithinVM {
        /// 抽数（2 / 3）
        pub draws: i64,
        /// 接下来这么多抽里至少摸到一张的概率，一位小数百分比（如 `86.2%`）
        pub pct: String,
    }
}

deck_panel_contract! {
    /// 一行的抽牌概率（`CardVM.drawOdds`）：超几何、牌库里每张牌等概率。
    ///
    /// 只在「概率列开着（`DeckVM.oddsColumn`）、这张牌还在牌库里、牌库非空」时给；抽光的行在列里留空串，
    /// 不写 `0.0%`。悬停提示：`overlay.drawNext` + 空格 + `pct` 一行，各累计档 `overlay.drawWithin`（`{n}` = 抽数）
    /// + 空格 + 档内 `pct` 各一行。
    pub struct DrawOddsVM {
        /// pct 列文案：下一抽正好摸到它的概率，一位小数百分比（如 `6.7%`）
        pub pct: String,
        /// 悬停的累计档（2 抽内、3 抽内）
        pub within: Vec<DrawWithinVM>,
    }
}

/// 胜率行的来源注记（`CardMetaVM.note`）：取 [`MetaNotesVM`] 里的同名一条。
///
/// 来源句对整帧都一样（只看云统计切片与「示例数据」开关），挂在每行会让三十行各带一份几百字节的同一句话，
/// 故整帧只下发一次（`DeckVM.metaNotes`），行里只给种类。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MetaNoteKind {
    /// 内置示例数据（`meta.sampleTag`）
    #[serde(rename = "sample")]
    Sample,
    /// 云统计来源句，带先后手 / 对阵职业切片
    #[serde(rename = "cloud")]
    Cloud,
    /// 云统计来源句，不带切片（胜率从非切片的原型总表补回）
    #[serde(rename = "cloudUnsliced")]
    CloudUnsliced,
}

deck_panel_contract! {
    /// 一行的 meta 胜率（`CardVM.meta`）：宿主按 `cardIdLookupKeys` 多键回查 `metaStats` / `metaStatsSources` 的结论
    ///
    /// 悬停挂在 pct 格上，所以只在概率列开着、且这张牌有胜率时给（列隐藏时没有对应悬停入口；竞技场表外 / 样本不足
    /// 的牌没有胜率）。渲染：`line`，`note` 有值时换行接 `DeckVM.metaNotes` 里的那条，`sampleN` 有值时再接 ` · ` +
    /// `meta.sampleN`（`{n}` = 样本数）；整行接在概率行之后。
    pub struct CardMetaVM {
        /// 正文：`meta.wr`（`{wr}` 整数原样、否则一位小数）
        pub line: UiText,
        /// 来源注记
        #[serde(skip_serializing_if = "Option::is_none")]
        pub note: Option<MetaNoteKind>,
        /// 样本数（> 0 才给）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub sample_n: Option<i64>,
    }
}

deck_panel_contract! {
    /// 本帧用到的胜率来源注记（`DeckVM.metaNotes`）：只给有行引用的那几条。
    pub struct MetaNotesVM {
        /// `meta.sampleTag`
        #[serde(skip_serializing_if = "Option::is_none")]
        pub sample: Option<UiText>,
        /// `meta.cloudSource`（命中单一原型时 `meta.cloudSourceArchetype`），带切片
        #[serde(skip_serializing_if = "Option::is_none")]
        pub cloud: Option<UiText>,
        /// 同上，不带切片
        #[serde(skip_serializing_if = "Option::is_none")]
        pub cloud_unsliced: Option<UiText>,
    }
}

deck_panel_contract! {
    /// 卡组面板告警行的一条，即 `DeckPanelVM.alerts` 的元素。
    pub struct PanelAlertVM {
        /// 六态里的色档（卡组面板只出 `err` / `warn` / `unknown`）
        pub tone: StatusTone,
        pub text: UiText,
    }
}

deck_panel_contract! {
    /// 「今日」胶囊键值表的一行（`SessionPillVM.rows` 的元素）。
    ///
    /// 「键 + 值」行：`labelKey` + 可选 `labelTemplate`；战棋面板今日一行的 [`crate::bg_panel::BgSessionMetricVM`] 四项恒为
    /// 短句，不带这个标记；主窗状态页的 `StatusSessionMetricVM` 只用不带占位的标签键，按同一规则即「缺省 = `t(labelKey)`」。
    pub struct SessionPillRowVM {
        /// 键的文案键
        pub label_key: String,
        /// 键文案是带 `{n}` 占位的行内短句（`session.bgAvg` 一类）：渲染时去掉 `{n}` 与句尾的 `×` 再修剪
        ///（复用既有文案键，不另设专用键名文案）；缺省按 `t(labelKey)`
        #[serde(skip_serializing_if = "Option::is_none")]
        pub label_template: Option<bool>,
        /// 值（宿主已格式化：名次 / 次数原样，率为整数百分比，段位差带正号）
        pub value: String,
    }
}

deck_panel_contract! {
    /// 底栏「今日」胶囊，即 `DeckPanelVM.session`。
    pub struct SessionPillVM {
        /// 面文案：有非战棋局（或一局没打）写 `session.today`（W-L 只数非战棋）；当天只打了战棋写
        /// `session.todayBg` / `session.todayDuo`（场均一位小数、前四 / 前二率整数百分比）；缺哪项就换成不带它的
        /// `…Avg`（只有场均）/ `…Rate`（只有比率）/ `…Label`（都缺）
        pub face: UiText,
        /// 悬停键值表（标题即面文案）；空表 = 不挂键值表
        pub rows: Vec<SessionPillRowVM>,
    }
}

/// 我方「已使用 / 其他」区单行的状态归类。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MyOtherTag {
    #[default]
    Played,
    Countered,
    Burned,
    Discarded,
    Transformed,
    Stolen,
}

deck_panel_contract! {
    /// 我方「已使用 / 其他」区的一行：覆盖已打出、反制、爆牌、弃牌、变形（含原卡到目标卡）与被偷。
    pub struct MyOtherCardVM {
        pub card_id: String,
        pub name: String,
        pub cost: i64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub rarity: Option<String>,
        pub count: i64,
        pub tag: MyOtherTag,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub into_name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub into_card_id: Option<String>,
    }
}

deck_panel_contract! {
    /// 我方牌库内单卡的实时费用偏移（仅在实时费用与印刷费用不同时下发）。
    pub struct DeckLiveCostVM {
        pub card_id: String,
        pub cost: i64,
        pub base_cost: i64,
    }
}

deck_panel_contract! {
    /// 当前卡组对阵本局对手职业的历史胜率摘要（样本为 0 时缺省）。
    pub struct DeckVsClassVM {
        pub opp_class: String,
        pub w: i64,
        pub l: i64,
        pub rate: f64,
    }
}

fn is_false(b: &bool) -> bool {
    !*b
}

deck_panel_contract! {
    /// 战场随从登场序舞台锚点槽位（`zone_pos` 为 1..=slots 物理槽位，`order` 为本方在场登场序 1..=N）。
    pub struct BoardStageSlotVM {
        pub entity_id: i64,
        pub card_id: String,
        pub zone_pos: i64,
        pub order: i64,
        pub global_index: i64,
        #[serde(default, skip_serializing_if = "is_false")]
        pub has_deathrattle: bool,
    }
}

deck_panel_contract! {
    /// 战场随从登场序舞台叠加层数据（`my_slots` / `opp_slots` 含地标与休眠实体占位）。
    pub struct BoardStageVM {
        pub my_slots: i64,
        pub opp_slots: i64,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pub mine: Vec<BoardStageSlotVM>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pub opp: Vec<BoardStageSlotVM>,
    }
}

deck_panel_contract! {
    /// 卡组面板的面板级宿主口径（`AppState.deckPanel`）：只画在悬浮层类窗口（帧按窗口裁剪，主窗不带）。
    ///
    /// 全部字段都是本帧事实与设置的纯函数（不读时钟）：内容不变时热帧去重照常生效。
    pub struct DeckPanelVM {
        /// 告警行：已按紧要程度排好（err > warn > unknown，同档保持出处顺序）；渲染层上行第一条、其余计入「+n」，
        /// 全部文案以 ` · ` 连成悬停提示。空表 = 收起告警行
        pub alerts: Vec<PanelAlertVM>,
        /// 底栏「今日」胶囊；设置关掉或今日会话缺省时不给
        #[serde(skip_serializing_if = "Option::is_none")]
        pub session: Option<SessionPillVM>,
        /// 底栏思考时间胶囊（`counter.think`，`{my}` / `{opp}` 为 `m:ss`）；设置关掉、局外无结算或局外双 0 时不给
        #[serde(skip_serializing_if = "Option::is_none")]
        pub think: Option<UiText>,
        /// 回合行的「回合 N」（`overlay.turn`，`{n}` = 游戏回合，日志
        /// TURN 半回合已折算）：没有结算结果、对局中且 TURN > 0 时才给；结算态与局外缺省
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub turn_no: Option<UiText>,
        /// 当前卡组对阵本局对手职业的历史胜率摘要
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub vs_class: Option<DeckVsClassVM>,
        /// 我方「已使用 / 其他」区条目
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pub my_other: Vec<MyOtherCardVM>,
        /// 我方牌库内单卡的实时费用修正
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pub live_costs: Vec<DeckLiveCostVM>,
        /// 战场随从登场序舞台叠加层数据
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub board_stage: Option<BoardStageVM>,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 线上字面量与可选字段缺省：枚举写成渲染层读的字符串，`None` 不写出。
    #[test]
    fn wire_literals_and_omitted_optionals() {
        let meta = CardMetaVM {
            line: UiText::key("meta.wr"),
            ..CardMetaVM::default()
        };
        let v = serde_json::to_value(&meta).expect("序列化");
        assert_eq!(v, serde_json::json!({ "line": { "key": "meta.wr" } }));
        assert_eq!(
            serde_json::to_value(MetaNoteKind::CloudUnsliced).expect("序列化"),
            "cloudUnsliced"
        );
        let panel = DeckPanelVM::default();
        assert_eq!(
            serde_json::to_value(&panel).expect("序列化"),
            serde_json::json!({ "alerts": [] })
        );
        let row = SessionPillRowVM {
            label_key: "session.bgAvg".to_string(),
            label_template: Some(true),
            value: "3.3".to_string(),
        };
        let v = serde_json::to_value(&row).expect("序列化");
        assert_eq!(v["labelKey"], "session.bgAvg");
        assert_eq!(v["labelTemplate"], true);
        let back: SessionPillRowVM = serde_json::from_value(v).expect("反序列化");
        assert_eq!(back, row);
        // turnNo：缺省不写出（上面 `{ alerts: [] }` 已锁），有值时往返不变
        let panel = DeckPanelVM {
            turn_no: Some(UiText::key("overlay.turn")),
            ..DeckPanelVM::default()
        };
        let v = serde_json::to_value(&panel).expect("序列化");
        assert_eq!(v["turnNo"]["key"], "overlay.turn");
        let back: DeckPanelVM = serde_json::from_value(v).expect("反序列化");
        assert_eq!(back, panel);
    }
}
