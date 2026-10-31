//! 构筑对手面板 / 奥秘 / 墓地 / 持续物 / 场面标记的宿主口径（WASM 批 4 O-02，台账 `ir2/raw/C.md` §1.1）。
//!
//! 此前这几块「怎么分类、怎么排、显不显示、写成什么字」全在渲染层：`src/shared/overlay/panel.ts` 的
//! `oppHandSource` / `oppHandAged` / `oppHandTurnLabel` / `sortSecretCandidates` / `graveTotalCount` /
//! `boardKeywordMarks` …、`src/shared/lookup.ts` 的原型 → 云端胜率查找、`overlayConstructed/opp.ts` 的头部 chip 与
//! 提示、`overlayHud.ts` 的奥秘助手 / 墓地 / 持续物 / 入场序区块。批 4 起由宿主（`hm_core::opp_panel`）按同一套分支
//! 判定、随帧下发。形状分两类：
//!
//! 1. **对局态 VM 上的语义字段**：宿主 tracker 组装时就填、进 `tracker_vm` 金标。本模块只定义它们引用的枚举 / 小结构——
//!    [`OppHandSource`] / [`OppHandTurnLabelVM`]（`OppHandCardVM.sourceKind` / `.turnLabel`）、[`GravePoolKey`]
//!    （`GravePoolsVM.badges` / `GraveCardVM.poolMarks`）、[`BoardKeywordMark`]（`BoardMinionVM.marks`）；字段本身追加在
//!    `types.rs` 各结构体末尾。
//! 2. **对手面板 VM**（[`OppPanelVM`]，`AppState.oppPanel`，只发悬浮层类窗口）：要读设置、云统计、预览开关或主播脱敏
//!    之后的名字才定得下来的那部分——头部副标题 chip 与完整提示（含云端环境胜率）、对手手牌分区的计数与调度标签、
//!    面板里各区块显隐、奥秘助手的标题 / 「可能 x/y」/ 演示数据 / 贴屏浮窗门。
//!
//! 窗口与整块面板的显隐仍归 `AppState.overlay`（`hm_contract::overlay`）；本模块只管对手面板**里面**。
//!
//! 只放形状，外加一张演示奥秘常量表（[`DEMO_SECRETS`]）：`hm-ui` 画演示行、宿主算演示标题计数共用这一份，而
//! `hm-ui` 只依赖本 crate。

use serde::{Deserialize, Serialize};

use crate::deck_panel::PanelAlertVM;
use crate::presentation::UiText;

/// 本模块结构体共用的 derive 组合（同 `types.rs` 的 `contract!`）。
macro_rules! opp_contract {
    ($(#[$meta:meta])* pub struct $name:ident { $($body:tt)* }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
        #[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
        #[cfg_attr(feature = "ts-export", ts(optional_fields))]
        #[serde(rename_all = "camelCase")]
        pub struct $name { $($body)* }
    };
}

/// 对手手牌的来源四分类（TS `shared/overlay/panel.ts` 的 `OppHandSource`）：「从我方偷走的」比 `origin` 更有用，
/// 优先于它。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub enum OppHandSource {
    /// 起手牌（调度后留在手里的）
    #[default]
    #[serde(rename = "start")]
    Start,
    /// 从牌库抽到
    #[serde(rename = "drawn")]
    Drawn,
    /// 生成 / 置入
    #[serde(rename = "created")]
    Created,
    /// 从我方偷走
    #[serde(rename = "stolen")]
    Stolen,
}

/// [`OppHandTurnLabelVM::kind`]：起手牌不写回合（它们不是某个回合拿到的），其余写游戏回合。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub enum OppHandTurnKind {
    #[default]
    #[serde(rename = "start")]
    Start,
    #[serde(rename = "turn")]
    Turn,
}

opp_contract! {
    /// 对手手牌的「入手回合」标签（TS `oppHandTurnLabel` 的返回值：`{ kind: 'start' } | { kind: 'turn', round }`）。
    pub struct OppHandTurnLabelVM {
        /// 起手 / 某回合入手
        pub kind: OppHandTurnKind,
        /// 入手的游戏回合（TURN 半回合已折算）；起手牌缺省
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub round: Option<i64>,
    }
}

/// 墓地机制池（TS `GRAVE_POOL_KEYS`，顺序即区头徽章的顺序）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub enum GravePoolKey {
    /// 可复活（全部阵亡随从）
    #[default]
    #[serde(rename = "resurrect")]
    Resurrect,
    /// 亡语
    #[serde(rename = "deathrattle")]
    Deathrattle,
    /// 鱼人
    #[serde(rename = "murloc")]
    Murloc,
}

/// 入场序行的关键词短标（TS `BoardKeywordMark`；文案键 `overlay.board<Mark>` 见 TS `BOARD_MARK_I18N`）。
/// 列表里的先后即 TS `boardKeywordMarks` 的输出顺序。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub enum BoardKeywordMark {
    #[default]
    #[serde(rename = "taunt")]
    Taunt,
    /// 圣盾
    #[serde(rename = "shield")]
    Shield,
    /// 剧毒
    #[serde(rename = "poison")]
    Poison,
    #[serde(rename = "reborn")]
    Reborn,
    #[serde(rename = "windfury")]
    Windfury,
    #[serde(rename = "stealth")]
    Stealth,
    #[serde(rename = "frozen")]
    Frozen,
    #[serde(rename = "dormant")]
    Dormant,
    #[serde(rename = "lifesteal")]
    Lifesteal,
    /// 沉默
    #[serde(rename = "silence")]
    Silence,
    #[serde(rename = "immune")]
    Immune,
    #[serde(rename = "cantAttack")]
    CantAttack,
}

/// [`OppSubChipVM::kind`]：决定样式——疑似套路是推断（`.sub-chip.sample` 形状通道），历史交手带 `i-sword` 图标。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub enum OppSubChipKind {
    /// 职业
    #[default]
    #[serde(rename = "klass")]
    Klass,
    /// 昵称（BattleTag `#` 之前）
    #[serde(rename = "name")]
    Name,
    /// 疑似套路
    #[serde(rename = "archetype")]
    Archetype,
    /// 与该对手的历史交手
    #[serde(rename = "history")]
    History,
}

opp_contract! {
    /// 对手面板头部副标题的一枚 chip（TS `overlayConstructed/opp.ts` 的 `SubChip`）。
    pub struct OppSubChipVM {
        /// 种类（决定样式）
        pub kind: OppSubChipKind,
        /// 文字
        pub text: UiText,
        /// 放不下时的删除次序：小的先删（疑似套路 1 → 历史交手 2 → 昵称 3 → 职业 4）
        pub prio: i64,
    }
}

opp_contract! {
    /// 对手面板里各区块该不该出（窗口与整块面板的显隐见 `AppState.overlay`）。
    pub struct OppPanelSectionsVM {
        /// 奥秘助手：专家模式且开了 showSecrets（普通模式改走贴屏浮窗，门在 `OverlayPanelsVM.secretCands`）
        pub secrets: bool,
        /// 墓地：普通模式恒出，专家模式看 showGrave（卡组面板的我方墓地同一口径）
        pub grave: bool,
        /// 场上持续物：showEffects（卡组面板的我方持续物同一口径）
        pub effects: bool,
        /// 入场序：showPlayOrder
        pub play_order: bool,
        /// 牌库推测：showOppDeckGuess，且导入了对手卡组或有推测行
        pub guess: bool,
    }
}

opp_contract! {
    /// 奥秘助手区块：专家模式对手面板、退到卡组面板时（`OverlayPanelsVM.secretsInDeck`）与普通模式贴屏浮窗共用这一份。
    pub struct OppSecretsVM {
        /// 标题「奥秘 ×N」：演示数据加「(预览示例)」，竞技场局加「(竞技场池)」
        pub title: UiText,
        /// 「可能 x/y」胶囊（候选为空时缺省）；贴屏浮窗的标题行是同一个数
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub possible: Option<UiText>,
        /// 用演示数据：局外、开了预览、又没有真实奥秘——行取 `DEMO_SECRETS`，不读 `AppState.secrets`
        pub demo: bool,
        /// 贴屏浮窗有内容：对手场上仍有未破的奥秘，且有已确认或候选的牌（演示数据不进浮窗）
        pub float_ready: bool,
    }
}

opp_contract! {
    /// 对手面板（`AppState.oppPanel`，WASM 批 4 O-02）：宿主按本帧对局态、设置、云统计与脱敏后的名字算好，只发悬浮层类窗口。
    ///
    /// 全部字段都是本帧事实的纯函数（不读时钟、不带帧间状态）：内容不变时热帧去重照常生效。逐张的行（对手手牌 / 已使用 /
    /// 奥秘候选 / 墓地 / 持续物 / 入场序）仍读 `AppState` 里各自的 VM，那些 VM 上已带宿主口径的语义字段。
    pub struct OppPanelVM {
        /// 头部副标题 chip，按 DOM 顺序（职业 / 昵称 / 疑似套路 / 历史交手），缺的不出
        pub chips: Vec<OppSubChipVM>,
        /// 副标题完整提示：职业 · 昵称 · 疑似套路 · 历史战绩，存疑说明、云端环境胜率与切片各占一行；全空时缺省
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub sub_tip: Option<UiText>,
        /// 对手手牌分区计数「已知 M / N」：逐张列表漏了牌才有；对手没有手牌行时缺省
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub hand_count: Option<UiText>,
        /// 对手手牌分区的「调度换 N 张」：真换过牌才有；对手没有手牌行时缺省
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub mulligan: Option<UiText>,
        /// 面板里各区块的显隐
        pub sections: OppPanelSectionsVM,
        /// 牌库推测段是「推测」：未导入对手卡组且宿主给了逐张概率——标题挂「推测」标签、行右端让给概率列
        pub guess_inferred: bool,
        /// 奥秘助手区块：本帧有真实奥秘、或用演示数据时才有
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub secrets: Option<OppSecretsVM>,
        /// 对手面板自己的告警（r14，TS `opp.ts` `buildOppBody` 的 `alerts`）：只有「推算不可靠」一条（色档 unknown，
        /// `overlay.oppDeckGuessUnreliable`）——牌库推测段显示、导入了对手卡组且模型不可信时；没有时缺省
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub alerts: Option<Vec<PanelAlertVM>>,
        /// 「整局视图可能不可信」三条告警（r14，TS `opp.ts` `oppIngestAlerts` → `ingestAlertKeys`：本地玩家未解析 /
        /// 追赶丢事件 / 日志摄入异常，与 `DeckPanelVM.alerts` 里那三条同一份口径），已按紧要程度排好（err > warn）；
        /// 一条都没有时缺省。接不接由渲染层定（独立对手窗，或全屏层卡组面板被热键收起时接；卡组面板看得见时不重复）。
        /// 接时排在 `alerts` 之前：这里只有 err / warn、`alerts` 只有 unknown，两段直接拼接即是告警行的全序
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub ingest_alerts: Option<Vec<PanelAlertVM>>,
        /// 牌库推测分节标题的键值提示（r14，TS `opp.ts` `buildOppBody` 的 `sepTip`）：原型置信度（有才给）、「推测」的
        /// 依据（`guessInferred` 时：本机样本局数，或只有核心牌先验）；牌库推测段不显示或两行都没有时缺省
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub guess_tip: Option<Vec<OppKvRowVM>>,
    }
}

opp_contract! {
    /// 键值提示的一行（TS `setTipKv` 的 `[键, 值]`；形状同 `crate::bg_panel::BgKvRowVM`）。
    pub struct OppKvRowVM {
        pub key: UiText,
        pub value: UiText,
    }
}

/// 预览模式的一张演示奥秘（TS `overlayHud.ts` 的 `demoSecrets`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DemoSecret {
    /// 卡牌 id（已有 CORE 复刻，不新造 id；TS `DEMO_SECRET_IDS`）
    pub card_id: &'static str,
    /// 名字的文案键
    pub name_key: &'static str,
    pub cost: i64,
    /// 仍可能（第三张演示「已排除」的压暗样式）
    pub possible: bool,
}

/// 演示奥秘：候选三张、第三张已排除（镜像实体 / 寒冰屏障 / 爆炸符文），用于局外确认奥秘助手的样式与位置。
pub const DEMO_SECRETS: [DemoSecret; 3] = [
    DemoSecret {
        card_id: "CORE_EX1_294",
        name_key: "overlay.secretsDemoMirror",
        cost: 3,
        possible: true,
    },
    DemoSecret {
        card_id: "CORE_EX1_289",
        name_key: "overlay.secretsDemoBarrier",
        cost: 3,
        possible: true,
    },
    DemoSecret {
        card_id: "CORE_LOOT_101",
        name_key: "overlay.secretsDemoRunes",
        cost: 3,
        possible: false,
    },
];

/// 演示数据里「对手在场奥秘数」（TS `demoSecrets().count`）。
pub const DEMO_SECRET_COUNT: i64 = 1;

#[cfg(test)]
mod tests {
    use super::*;

    /// 线上字面量：与 TS 渲染层读的字符串一致（`BOARD_MARK_I18N` 的键、`GRAVE_POOL_KEYS`、`OppHandSource`）。
    #[test]
    fn wire_literals() {
        let lit = |v: serde_json::Value| v.as_str().map(str::to_owned).unwrap_or_default();
        let marks = [
            (BoardKeywordMark::Taunt, "taunt"),
            (BoardKeywordMark::Shield, "shield"),
            (BoardKeywordMark::Poison, "poison"),
            (BoardKeywordMark::Reborn, "reborn"),
            (BoardKeywordMark::Windfury, "windfury"),
            (BoardKeywordMark::Stealth, "stealth"),
            (BoardKeywordMark::Frozen, "frozen"),
            (BoardKeywordMark::Dormant, "dormant"),
            (BoardKeywordMark::Lifesteal, "lifesteal"),
            (BoardKeywordMark::Silence, "silence"),
            (BoardKeywordMark::Immune, "immune"),
            (BoardKeywordMark::CantAttack, "cantAttack"),
        ];
        for (mark, want) in marks {
            assert_eq!(lit(serde_json::to_value(mark).expect("序列化")), want);
        }
        for (key, want) in [
            (GravePoolKey::Resurrect, "resurrect"),
            (GravePoolKey::Deathrattle, "deathrattle"),
            (GravePoolKey::Murloc, "murloc"),
        ] {
            assert_eq!(lit(serde_json::to_value(key).expect("序列化")), want);
        }
        for (source, want) in [
            (OppHandSource::Start, "start"),
            (OppHandSource::Drawn, "drawn"),
            (OppHandSource::Created, "created"),
            (OppHandSource::Stolen, "stolen"),
        ] {
            assert_eq!(lit(serde_json::to_value(source).expect("序列化")), want);
        }
    }

    /// 起手标签不写 `round`；某回合入手写 `{ kind: 'turn', round }`（TS 返回值的两种形态）。
    #[test]
    fn turn_label_shapes() {
        let start = serde_json::to_value(OppHandTurnLabelVM::default()).expect("序列化");
        assert_eq!(start, serde_json::json!({ "kind": "start" }));
        let turn = OppHandTurnLabelVM {
            kind: OppHandTurnKind::Turn,
            round: Some(3),
        };
        let v = serde_json::to_value(&turn).expect("序列化");
        assert_eq!(v, serde_json::json!({ "kind": "turn", "round": 3 }));
        let back: OppHandTurnLabelVM = serde_json::from_value(v).expect("反序列化");
        assert_eq!(back, turn);
    }

    /// r14 追加的三项（`alerts` / `ingestAlerts` / `guessTip`）都可缺省：缺省不写出、旧宿主的回包照样能解；
    /// 有值时线上键名与形状同 `DeckPanelVM.alerts` / `setTipKv` 的 `[键, 值]`，往返不变。
    #[test]
    fn r14_alert_and_tip_fields_are_optional() {
        let empty = serde_json::to_value(OppPanelVM::default()).expect("序列化");
        for absent in ["alerts", "ingestAlerts", "guessTip"] {
            assert!(
                empty.get(absent).is_none(),
                "缺省的 {absent} 不写出：{empty}"
            );
        }
        let old: OppPanelVM = serde_json::from_value(empty).expect("没有新键也能解");
        assert_eq!(old, OppPanelVM::default());
        let vm = OppPanelVM {
            alerts: Some(vec![PanelAlertVM {
                tone: crate::presentation::StatusTone::Unknown,
                text: UiText::key("overlay.oppDeckGuessUnreliable"),
            }]),
            ingest_alerts: Some(vec![PanelAlertVM {
                tone: crate::presentation::StatusTone::Err,
                text: UiText::key("overlay.localUnresolved"),
            }]),
            guess_tip: Some(vec![OppKvRowVM {
                key: UiText::key("overlay.oppDeckGuess"),
                value: UiText::raw("82"),
            }]),
            ..OppPanelVM::default()
        };
        let v = serde_json::to_value(&vm).expect("序列化");
        assert_eq!(v["alerts"][0]["tone"], "unknown");
        assert_eq!(v["ingestAlerts"][0]["tone"], "err");
        assert_eq!(
            v["ingestAlerts"][0]["text"]["key"],
            "overlay.localUnresolved"
        );
        assert_eq!(v["guessTip"][0]["key"]["key"], "overlay.oppDeckGuess");
        assert_eq!(v["guessTip"][0]["value"]["raw"], "82");
        let back: OppPanelVM = serde_json::from_value(v).expect("反序列化");
        assert_eq!(back, vm);
    }

    /// 演示表照 TS `demoSecrets`：三张同费 3，前两张仍可能、第三张已排除；id 是 `DEMO_SECRET_IDS` 的顺序。
    #[test]
    fn demo_secrets_match_ts_demo() {
        let ids: Vec<&str> = DEMO_SECRETS.iter().map(|d| d.card_id).collect();
        assert_eq!(ids, ["CORE_EX1_294", "CORE_EX1_289", "CORE_LOOT_101"]);
        let possible: Vec<bool> = DEMO_SECRETS.iter().map(|d| d.possible).collect();
        assert_eq!(possible, [true, true, false]);
        assert!(DEMO_SECRETS.iter().all(|d| d.cost == 3));
        assert_eq!(DEMO_SECRET_COUNT, 1);
    }
}
