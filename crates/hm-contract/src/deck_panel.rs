//! 悬浮层构筑·卡组面板的渲染契约（WASM 批 4 O-01，台账 `ir2/raw/C.md` §1.1）。
//!
//! 此前卡组面板「这一格写几成概率、悬停写哪条胜率与来源、哪一行与对手联动、抽光的行灰显还是收起、牌库顶 / 底
//! 已知牌与手牌右端写什么、告警行与底栏『今日』『思考』两枚胶囊写什么」全在渲染层算
//! （`src/shared/overlay/prob.ts`、`overlayConstructed/{deck,deckKnown}.ts`、`overlayMath.ts` 的 `metaOf` 多键回查、
//! `overlayHud.ts` 的底栏段）。批 4 起由宿主（`hm_core::deck_panel`）按同一套口径算好随帧下发：
//!
//! - 对局态的逐行事实挂在既有结构体末尾（`CardVM.drawOdds` / `.meta` / `.linked` / `.hidden` / `.depleted`、
//!   `DeckVM.linkKeys` / `.oddsColumn` / `.metaNotes`、`DeckKnownCardVM.sourceText` / `.positionText`、
//!   `OwnHandCardVM.sourceKind` / `.costDelta` / `.turnLabel`），进 `tracker_vm` 金标；
//! - 面板级、只画在悬浮层类窗口的几样（告警行、底栏「今日」与思考胶囊）放 [`DeckPanelVM`]，挂 `AppState.deckPanel`
//!   （帧按窗口裁剪：主窗整键不带）。
//!
//! 这里只放形状（本 crate 的规矩见 `lib.rs` 模块头）；文案一律 [`UiText`]（渲染规则见其文档）。

use serde::{Deserialize, Serialize};

use crate::presentation::{StatusTone, UiText};

/// 本模块结构体共用的 derive 组合（同 `types.rs` 的 `contract!`）。
macro_rules! deck_panel_contract {
    ($(#[$meta:meta])* pub struct $name:ident { $($body:tt)* }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
        #[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
        #[cfg_attr(feature = "ts-export", ts(optional_fields))]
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
    /// 一行的抽牌概率（`CardVM.drawOdds`）：超几何、牌库里每张牌等概率（TS `shared/overlay/prob.ts`）。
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
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub enum MetaNoteKind {
    /// 内置示例数据（`meta.sampleTag`）
    #[serde(rename = "sample")]
    Sample,
    /// 云统计来源句，带先后手 / 对阵职业切片
    #[serde(rename = "cloud")]
    Cloud,
    /// 云统计来源句，不带切片（胜率从非切片的原型总表补回，IR-G1c-04）
    #[serde(rename = "cloudUnsliced")]
    CloudUnsliced,
}

deck_panel_contract! {
    /// 一行的 meta 胜率（`CardVM.meta`）：宿主按 `cardIdLookupKeys` 多键回查 `metaStats` / `metaStatsSources` 的结论
    ///（TS `overlayMath.ts` 的 `metaOf` / `metaSourceOf` + `deck.ts` 的 `deckRowPct` 胜率段）。
    ///
    /// 悬停挂在 pct 格上，所以只在概率列开着时给（列不在时 TS 也看不到这一行）。渲染：`line`，`note` 有值时换行接
    /// `DeckVM.metaNotes` 里的那条，`sampleN` 有值时再接 ` · ` + `meta.sampleN`（`{n}` = 样本数）；整行接在概率行之后。
    pub struct CardMetaVM {
        /// 正文：`meta.wr`（`{wr}` 整数原样、否则一位小数），宿主判样本不可信时后接 ` · ` + `state.lowSample`；
        /// 竞技场对局里表外 / 样本不足（宿主清掉了构筑胜率）时是 `meta.wrArenaLowSample`
        pub line: UiText,
        /// 来源注记（竞技场样本不足行不挂）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub note: Option<MetaNoteKind>,
        /// 样本数（> 0 才给）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub sample_n: Option<i64>,
    }
}

deck_panel_contract! {
    /// 本帧用到的胜率来源注记（`DeckVM.metaNotes`）：只给有行引用的那几条（TS `overlayMath.ts` 的 `metaSampleSuffix`）。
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

/// 我方手牌的来源（`OwnHandCardVM.sourceKind`，TS `ownHandSource`）：偷来的 > 有创建者的 > 非本人牌库起始牌 > 正常抽到。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub enum OwnHandSourceKind {
    /// 正常抽到（不占标记位）
    #[default]
    #[serde(rename = "drawn")]
    Drawn,
    /// 非本人牌库起始牌（发现、卡组码外洗入等）
    #[serde(rename = "gained")]
    Gained,
    /// 有创建者（生成）
    #[serde(rename = "created")]
    Created,
    /// 从对手手上偷来
    #[serde(rename = "stolen")]
    Stolen,
}

/// 我方手牌的费用变化档（`OwnHandCardVM.costDelta`，TS `ownHandCostDelta`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub enum HandCostDelta {
    /// 当前费用低于卡库费用（`.cost-down`）
    #[serde(rename = "down")]
    Down,
    /// 当前费用高于卡库费用（`.cost-up`）
    #[serde(rename = "up")]
    Up,
}

deck_panel_contract! {
    /// 卡组面板告警行的一条（`DeckPanelVM.alerts` 的元素，TS `deck.ts` 的 `buildDeckAlerts`）。
    pub struct PanelAlertVM {
        /// 六态里的色档（卡组面板只出 `err` / `warn` / `unknown`）
        pub tone: StatusTone,
        pub text: UiText,
    }
}

deck_panel_contract! {
    /// 「今日」胶囊键值表的一行（`SessionPillVM.rows` 的元素）。
    ///
    /// 「键 + 值」行的统一形状（r13，NEW-r10-panels-02）：`labelKey` + 可选 `labelTemplate`，战棋面板今日一行的
    /// [`crate::bg_panel::BgSessionMetricVM`] 同形（那边四项恒为短句、恒给 `true`）；主窗状态页的
    /// `StatusSessionMetricVM` 只用不带占位的标签键，按同一规则即「缺省 = `t(labelKey)`」。
    pub struct SessionPillRowVM {
        /// 键的文案键
        pub label_key: String,
        /// 键文案是带 `{n}` 占位的行内短句（`session.bgAvg` 一类）：渲染时去掉 `{n}` 与句尾的 `×` 再修剪
        ///（TS `overlayHud.ts` 的 `tLabel`，复用既有文案键、不另开「键」用的文案）；缺省按 `t(labelKey)`
        #[serde(skip_serializing_if = "Option::is_none")]
        pub label_template: Option<bool>,
        /// 值（宿主已格式化：名次 / 次数原样，率为整数百分比，段位差带正号）
        pub value: String,
    }
}

deck_panel_contract! {
    /// 底栏「今日」胶囊（`DeckPanelVM.session`，TS `overlayHud.ts` 的 `sessionFootPill`，IR-H2-04 / IR-F-13）。
    pub struct SessionPillVM {
        /// 面文案：有非战棋局（或一局没打）写 `session.today`（W-L 只数非战棋）；当天只打了战棋写
        /// `session.todayBg` / `session.todayDuo`（场均一位小数、前四 / 前二率整数百分比，缺数写「—」）
        pub face: UiText,
        /// 悬停键值表（标题即面文案）；空表 = 不挂键值表
        pub rows: Vec<SessionPillRowVM>,
    }
}

deck_panel_contract! {
    /// 卡组面板的面板级宿主口径（`AppState.deckPanel`，WASM 批 4 O-01）：只画在悬浮层类窗口（帧按窗口裁剪，主窗不带）。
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
        /// 回合行的「回合 N」（r14，TS `deck.ts` `renderTurnLine` 的 `turn` 档：`overlay.turn`，`{n}` = 游戏回合，日志
        /// TURN 半回合已折算）：没有结算结果、对局中且 TURN > 0 时才给（TS `turnLineMode` 为 `turn`）；结算态与局外缺省
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub turn_no: Option<UiText>,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 线上字面量与可选字段缺省：枚举写成渲染层读的字符串，`None` 不写出。
    #[test]
    fn wire_literals_and_omitted_optionals() {
        let meta = CardMetaVM {
            line: UiText::key("meta.wrArenaLowSample"),
            ..CardMetaVM::default()
        };
        let v = serde_json::to_value(&meta).expect("序列化");
        assert_eq!(
            v,
            serde_json::json!({ "line": { "key": "meta.wrArenaLowSample" } })
        );
        assert_eq!(
            serde_json::to_value(MetaNoteKind::CloudUnsliced).expect("序列化"),
            "cloudUnsliced"
        );
        assert_eq!(
            serde_json::to_value(OwnHandSourceKind::default()).expect("序列化"),
            "drawn"
        );
        assert_eq!(
            serde_json::to_value(HandCostDelta::Down).expect("序列化"),
            "down"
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
        // r14 追加的 turnNo：缺省不写出（上面 `{ alerts: [] }` 已锁），有值时往返不变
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
