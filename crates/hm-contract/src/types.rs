//! 渲染契约的**唯一来源**（D-1，推翻规格 §2.1 旧稿）：AppState 及其全部子 VM、AppSettings、
//! 战绩 / 竞技场 / 卡组库记录、卡面详情。
//!
//! 宿主与 WASM 渲染层直接共享这些 Rust 类型。TypeScript 渲染层已归档，类型不再承担逐行
//! 对位要求；`ts-export` 仅保留兼容性检查。更改线上形状时同步契约饱和夹具与消费者。
//!
//! 2026-09-24 起本文件在 `hm-contract`（原 `crates/hm-core/src/types.rs`，WASM 重写批 0）：
//! 这里只放纯类型，`hm_core::types` 全量重导出、旧路径照旧可用。
//!
//! 只给 Rust 内部用、不该出现在线上的字段标 `#[serde(skip)]`（ts-rs 一并跳过，C2-09）；
//! 序列化出 `null` 的可空字段标 `ts(optional = false)`，生成物里是 `T | null`。
//!
//! # 翻译口径
//!
//! | TS | Rust |
//! | --- | --- |
//! | `interface X { … }` | `#[derive(Serialize, Deserialize)] #[serde(rename_all = "camelCase")] struct X` |
//! | `f?: T` | `Option<T>` + `#[serde(skip_serializing_if = "Option::is_none")]`（TS 的 `JSON.stringify` 会省略 undefined，金标比对按「缺省 = 不存在」） |
//! | `'a' \| 'b'` | `enum` + 逐个 `#[serde(rename = "…")]` |
//! | `Record<string, T>` | [`IndexMap<String, T>`]（保序；`Map` 语义被依赖处同样用它） |
//! | `interface X extends Y` | 把 Y 的字段**平铺**进 X（TS 的 extends 在 JSON 上就是平铺；不用 `serde(flatten)`，那样 ts-rs 导出与字段集合比对都会失真） |
//! | 内联对象字面量 | 提升为具名结构体，名字用 `<宿主><字段>`，如 [`DeckRunes`] |
//!
//! 唯一用到 `serde(flatten)` 的地方：落盘记录（[`MatchRecord`] / [`SavedDeck`]）末尾的 `extra`，
//! 收存本构建不认识的字段（IR-C-04）。它不是契约字段，带 `#[cfg_attr(feature = "ts-export", ts(skip))]`，
//! ts-rs 导出与字段集合比对都看不见它；空映射序列化后不占键，线上形状不变。
//!
//! # 数字类型选择
//!
//! 规格 §2.1：「TS `number` 一律 `f64` 除非 TS 侧明确是整数计数」。本文件据此分两类：
//!
//! - **`i64`**：离散计数与标识——`entityId` / `dbfId` / `playerId` / `count` / `turn` /
//!   `seq` / `*Revision` / 各计数器、以及 epoch 毫秒时间戳。TS 侧 `JSON.stringify` 对整数
//!   值不会写成 `1.0`，所以反序列化成 `i64` 安全；写成 `i64` 才能让「计数」在 Rust 侧
//!   保持精确整数语义。时间戳用 `i64` 而非 `u64`：TS 里 `Date.now()` 恒为正，但差值
//!   （`*Delta`）可以是负的，统一有符号免得两处不一致。
//! - **`f64`**：比率、百分比、均值、几何量——`wr` / `rate` / `avgPlace` / `confidence` /
//!   `overlayOpacity` / `skinBgMask`、以及 DIP 矩形与悬浮层坐标（可以是小数；主播遮罩
//!   位置更是 0–1 的屏幕比例）。
//!
//! 金标比对时 `1` 与 `1.0` 视为相等（见 `hm_golden::json_eq_canonical`）。

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};

use crate::match_views::{MatchBarRowsVM, MatchBgStatsVM, PlaceTone};

/// 本文件所有类型共用的 derive 组合。
///
/// `ts-export` feature 打开时额外派生 `ts_rs::TS`，由 hm-app 的契约测试导出
/// `types.rs.ts` 对照件（写在目标目录的 `CARGO_TARGET_TMPDIR/ts_contract/`，C3-14）；
/// 平时不开，免得把 syn/quote 拉进依赖图。
macro_rules! contract {
    ($(#[$meta:meta])* pub struct $name:ident { $($body:tt)* }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
        #[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
        // ts-rs 默认把 `Option<T>` 渲染成 `T | null`；契约里绝大多数 Option 都带
        // `skip_serializing_if`，对应 TS 的 `f?: T`，所以统一按可选字段导出。
        #[cfg_attr(feature = "ts-export", ts(optional_fields))]
        #[serde(rename_all = "camelCase")]
        pub struct $name { $($body)* }
    };
}

/// 同上，但**不**派生 `Default`——用于手写 `Default`（照抄 TS 出厂值）的类型。
macro_rules! contract_custom_default {
    ($(#[$meta:meta])* pub struct $name:ident { $($body:tt)* }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
        #[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
        #[cfg_attr(feature = "ts-export", ts(optional_fields))]
        #[serde(rename_all = "camelCase")]
        pub struct $name { $($body)* }
    };
}

/* ═════════════════════════ 卡牌与卡组 ═════════════════════════ */

contract! {
    /// 我方记牌器里的一张牌。
    pub struct CardVM {
        pub card_id: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub dbf_id: Option<i64>,
        pub name: String,
        pub cost: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub rarity: Option<String>,
        pub initial: i64,
        pub remaining: i64,
        /// 品质：1 金色 / 2 钻石 / 3 异画（无则普通）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub premium: Option<i64>,
        /// 抽牌概率（WASM 批 4 O-01）：概率列开着、这张牌还在牌库里且牌库非空时给（我方主列表 / 对手导入卡组行）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub draw_odds: Option<crate::deck_panel::DrawOddsVM>,
        /// meta 胜率行（WASM 批 4 O-01）：我方主列表、概率列开着且 `metaStats` 多键命中时给
        #[serde(skip_serializing_if = "Option::is_none")]
        pub meta: Option<crate::deck_panel::CardMetaVM>,
        /// 与对手生成 / 衍生物联动（WASM 批 4 O-01，`.linked`）：只标我方主列表还有剩余的行；只写 `Some(true)`
        #[serde(skip_serializing_if = "Option::is_none")]
        pub linked: Option<bool>,
        /// 不进主列表（WASM 批 4 O-01）：「显示已抽」关着时抽光的行；只写 `Some(true)`
        #[serde(skip_serializing_if = "Option::is_none")]
        pub hidden: Option<bool>,
        /// 灰显（WASM 批 4 O-01，`.depleted`）：抽光且剩余可信的行（我方模型未污染 / 备牌区 / 对手模型可信）；只写 `Some(true)`
        #[serde(skip_serializing_if = "Option::is_none")]
        pub depleted: Option<bool>,
    }
}

contract! {
    /// 本局生成的牌（聚合计数）。
    pub struct CreatedCardVM {
        pub card_id: String,
        pub name: String,
        pub cost: i64,
        pub count: i64,
    }
}

contract! {
    /// 备牌区（乐队经理 ETC / 千变机甲）分组。
    pub struct SideboardGroupVM {
        pub owner_card_id: String,
        pub owner_name: String,
        pub cards: Vec<CardVM>,
    }
}

contract! {
    /// 我方当前手牌一张（`DeckVM.hand` 的元素）。
    ///
    /// 悬浮层「手牌」区与手牌 → 记牌器高亮的行都用它；对局中且手牌非空时逐帧产出。
    pub struct OwnHandCardVM {
        pub card_id: String,
        pub name: String,
        /// 当前费用（手牌 COST 标签优先）
        pub cost: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub pos: Option<i64>,
        /// 入手回合（TURN 标签；调度期入手为 0）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub turn: Option<i64>,
        /// 卡库基础费用；仅在与当前费用不同时给出（减费/加费提示）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub base_cost: Option<i64>,
        /// 非本人牌库正常抽到：发现 / 偷取 / 复制 / 生成 / 卡组码外
        #[serde(skip_serializing_if = "Option::is_none")]
        pub gained: Option<bool>,
        /// 生成该牌的创建者（CREATOR / CREATOR_DBID）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub creator_card_id: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub creator_name: Option<String>,
        /// 已在手中的**游戏回合**数（双方各走一次 = 1 回合；不是 TURN 半回合）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub turns_in_hand: Option<i64>,
        /// 锻造完成
        #[serde(skip_serializing_if = "Option::is_none")]
        pub forged: Option<bool>,
        /// 从对手手上偷来
        #[serde(skip_serializing_if = "Option::is_none")]
        pub stolen: Option<bool>,
        /// 来源档（WASM 批 4 O-01）：标记位图标与键值表「来源」行
        #[serde(skip_serializing_if = "Option::is_none")]
        pub source_kind: Option<crate::deck_panel::OwnHandSourceKind>,
        /// 费用变化档（WASM 批 4 O-01）：有变化时右端写「现费←原费」；无变化时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub cost_delta: Option<crate::deck_panel::HandCostDelta>,
        /// 入手回合文案（WASM 批 4 O-01）：调度期入手为 `overlay.oppHandStart`，否则 `overlay.turn`（游戏回合）；无 `turn` 时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub turn_label: Option<UiText>,
    }
}

/// `DeckVM.source`：卡组从哪来。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub enum DeckSource {
    #[serde(rename = "auto")]
    Auto,
    #[serde(rename = "manual")]
    Manual,
    #[default]
    #[serde(rename = "none")]
    None,
}

contract! {
    /// 死亡骑士符文槽（`DeckVM.runes` / `DeckAnalysis.runes` 的内联对象）。
    #[derive(Eq)]
    pub struct DeckRunes {
        pub blood: i64,
        pub frost: i64,
        pub unholy: i64,
    }
}

contract! {
    /// 本机同牌表战绩（`DeckVM.record` 的内联对象）。
    pub struct DeckRecord {
        pub w: i64,
        pub l: i64,
        /// 胜率百分数 0–100（TS `matchRateFromWl` 就是 `round(w / decided * 100)`）
        pub rate: f64,
        /// `rate` 的色阶（WASM 批 1，卡组页战绩胶囊的形状通道）；宿主恒给
        #[serde(skip_serializing_if = "Option::is_none")]
        pub rate_tone: Option<WrTone>,
    }
}

contract! {
    /// 我方卡组面板。
    pub struct DeckVM {
        pub name: String,
        pub source: DeckSource,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub code: Option<String>,
        /// 卡组英雄 dbfId：对局外按它反查职业，取构筑云统计上下文。
        /// **Rust 内部用，不上线**（C2-09：渲染层零读取，`#[serde(skip)]` 连带 ts-rs 一起跳过）。
        #[serde(skip)]
        pub hero_dbf: Option<i64>,
        pub total_remaining: i64,
        pub hand_size: i64,
        pub cards: Vec<CardVM>,
        pub created_cards: Vec<CreatedCardVM>,
        /// 牌库中身份未知的牌数（裂魂者敌方复制、隐藏洗入等）
        pub unknown_count: i64,
        /// 备牌区（乐队经理 ETC / 千变机甲）分组
        pub sideboards: Vec<SideboardGroupVM>,
        /// 调度期我方当前手牌（inGame 且 turn≤1），换牌后实时更新
        #[serde(skip_serializing_if = "Option::is_none")]
        pub mulligan_hand: Option<Vec<CardLiteVM>>,
        /// 我方当前手牌（inGame 且手牌非空时给出；按 pos → cost → 卡名排序）。
        /// 悬浮层「手牌」区与高亮目标用它
        #[serde(skip_serializing_if = "Option::is_none")]
        pub hand: Option<Vec<OwnHandCardVM>>,
        /// 死亡骑士符文槽：卡组内各卡 runeCost 的分量最大值（备牌区一并计入；
        /// 合法卡组三系总和 ≤3）。非 DK / 无符文卡时缺省。
        #[serde(skip_serializing_if = "Option::is_none")]
        pub runes: Option<DeckRunes>,
        /// 本机同牌表战绩（含卡组码不同的版本）；无对局缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub record: Option<DeckRecord>,
        /// 我方牌库顶已知牌（挖掘 / 「置于牌库顶」效果），越靠前越先抽到（L4）
        pub top_known: Vec<DeckKnownCardVM>,
        /// 我方牌库底已知牌（挖掘置底等，L4）
        pub bottom_known: Vec<DeckKnownCardVM>,
        /// 我方牌库整体变形 / 送进虚空（B2-16）：逐张剩余与抽牌概率不再可信，渲染层降级
        /// （剩余按上界显示、不给概率）。只写 `Some(true)`，本局粘性。
        #[serde(skip_serializing_if = "Option::is_none")]
        pub model_tainted: Option<bool>,
        /// 剩余牌库的联动键（WASM 批 4 O-01）：还有剩余的牌剥去 `CORE_` / `VAN_` 后的 id，按主列表顺序去重；
        /// 对手面板手牌的「卡组联动」高亮按它比对。没有剩余牌时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub link_keys: Option<Vec<String>>,
        /// 主列表概率列开着（WASM 批 4 O-01）：概率设置开着且模型未污染；只写 `Some(true)`
        #[serde(skip_serializing_if = "Option::is_none")]
        pub odds_column: Option<bool>,
        /// 行内胜率引用到的来源注记（WASM 批 4 O-01，见 `CardMetaVM.note`）；没有行引用时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub meta_notes: Option<crate::deck_panel::MetaNotesVM>,
        /// 当前卡组是卡组库里的哪一套（r14，`SavedDeck.id`；TS `overlay.ts` `currentDeckIndex` → `deckIndexOf`：先认
        /// 卡组码文本相同的第一套，认不出再按牌表指纹认第一套）。悬浮层切换卡组弹层据此给那一行标 `.on`；
        /// 没有卡组码、或库里没有同牌表的一套时缺省
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub lib_deck_id: Option<String>,
    }
}

contract! {
    /// 卡组类型分布（`DeckAnalysis.types` 的内联对象）。
    pub struct DeckAnalysisTypes {
        pub minion: i64,
        pub spell: i64,
        pub weapon: i64,
        pub location: i64,
    }
}

contract! {
    /// 卡组稀有度分布（`DeckAnalysis.rarity` 的内联对象）。
    pub struct DeckAnalysisRarity {
        pub common: i64,
        pub rare: i64,
        pub epic: i64,
        pub legendary: i64,
    }
}

contract! {
    /// 备牌区单列统计（`DeckAnalysis.sideboard` 的内联对象）。
    pub struct DeckAnalysisSideboard {
        pub cards: i64,
        pub curve: Vec<i64>,
        pub dust: i64,
    }
}

contract! {
    /// 卡组分析结果（`analyze-deck` IPC / `deckAnalysis.analyzeDeck`）。
    pub struct DeckAnalysis {
        /// 法力曲线：0–6 费各一桶，索引 7 为 7+ 费；主卡组 + 备牌区合计，未知卡不计入
        pub curve: Vec<i64>,
        pub types: DeckAnalysisTypes,
        pub rarity: DeckAnalysisRarity,
        /// 合成尘总成本（CORE / EVENT 计 0）
        pub dust: i64,
        pub runes: DeckRunes,
        /// 卡牌库查不到的张数（不进曲线 / 类型 / 尘）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub unknown_cards: Option<i64>,
        /// 备牌区单列（UI 可区分显示）；无备牌区时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub sideboard: Option<DeckAnalysisSideboard>,
    }
}

/* ═════════════════════════ 对手 ═════════════════════════ */

contract! {
    /// 对手已打出的一张牌（聚合计数）。
    pub struct OppCardVM {
        pub card_id: String,
        pub name: String,
        pub cost: i64,
        pub count: i64,
        /// 品质：1 金色 / 2 钻石 / 3 异画（无则普通）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub premium: Option<i64>,
    }
}

contract! {
    /// 未知生成牌的一个可能身份。
    pub struct PossibleCardVM {
        pub card_id: String,
        pub name: String,
        pub cost: i64,
    }
}

/// `OppHandCardVM.origin`：这张手牌是怎么来的。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub enum OppHandOrigin {
    #[default]
    #[serde(rename = "start")]
    Start,
    #[serde(rename = "drawn")]
    Drawn,
    #[serde(rename = "created")]
    Created,
}

contract! {
    /// ATTACHED 附魔（对手手牌上的 buff）。`OppHandCardVM.buffs` 的内联对象。
    pub struct CardBuffVM {
        pub card_id: String,
        pub name: String,
    }
}

contract! {
    /// 对手手牌一张。
    pub struct OppHandCardVM {
        /// 对局内实体编号，区分同名 / 未知手牌；位置变化时仍保持不变。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub entity_id: Option<i64>,
        pub turn: i64,
        pub origin: OppHandOrigin,
        /// 根据开局发牌过程确认是系统给后手的幸运币，而非普通效果生成。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub opening_coin: Option<bool>,
        /// 实际手牌左右位置（ZONE_POSITION，1 起）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub pos: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub card_id: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub name: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub cost: Option<i64>,
        /// 生成该牌的创建者卡牌 id（来自日志 CREATOR）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub creator_card_id: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub creator_name: Option<String>,
        /// 公开效果将此牌从牌库抽入手牌的来源；与 CREATOR 独立。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub drawer_card_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub drawer_name: Option<String>,
        /// 已在手中的**游戏回合**数（双方各走一次 = 1 回合；不是 TURN 半回合）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub turns_in_hand: Option<i64>,
        /// 锻造完成
        #[serde(skip_serializing_if = "Option::is_none")]
        pub forged: Option<bool>,
        /// 从我方偷到对手手牌
        #[serde(skip_serializing_if = "Option::is_none")]
        pub stolen: Option<bool>,
        /// 创建者 RELATED / token 池：未知生成牌的可能身份
        #[serde(skip_serializing_if = "Option::is_none")]
        pub possible_cards: Option<Vec<PossibleCardVM>>,
        /// 噩梦礼品（DARK_GIFTS）池或本身是礼品
        #[serde(skip_serializing_if = "Option::is_none")]
        pub gift: Option<bool>,
        /// 已揭示手牌的机制标记（嘲讽/亡语等）；文案键见 shared/cardMarkers MARKER_I18N
        #[serde(skip_serializing_if = "Option::is_none")]
        pub markers: Option<Vec<TrackedMechanic>>,
        /// ATTACHED 附魔（对手手牌上的 buff）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub buffs: Option<Vec<CardBuffVM>>,
        /// Firestone 具名生成池（CONCOCTIONS / 动物伙伴等）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub pool_key: Option<String>,
        /// 对手把这张牌「预备」过（PREPARE_REVEALED，B2-20）：下回合它会减费
        #[serde(skip_serializing_if = "Option::is_none")]
        pub prepared: Option<bool>,
        // ── WASM 批 4 O-02：宿主口径（TS `shared/overlay/panel.ts` 的 oppHandSource / oppHandKnown / oppHandAged /
        //    oppHandTurnLabel），tracker 组装时填 ──
        /// 来源四分类：从我方偷走的优先于 origin
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub source_kind: Option<crate::opp_panel::OppHandSource>,
        /// 身份已知：cardId 与卡名都有（卡库查不到名字的按未知画）；只写 true
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub known: Option<bool>,
        /// 久持：已在手满 4 个游戏回合；只写 true
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub aged: Option<bool>,
        /// 入手回合标签：起手牌写「起手」，其余给游戏回合（TURN 半回合已折算）
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub turn_label: Option<crate::opp_panel::OppHandTurnLabelVM>,
    }
}

contract! {
    /// 衍生 / 召唤进场的牌（非从手牌打出）。
    pub struct OppSummonedVM {
        pub card_id: String,
        pub name: String,
        pub cost: i64,
        pub count: i64,
        /// 创建者卡牌 id（有 CREATOR 时）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub creator_card_id: Option<String>,
        /// 创建者卡名（如「由 兽群呼唤 生成」），拿不到时为空
        #[serde(skip_serializing_if = "Option::is_none")]
        pub creator_name: Option<String>,
        /// 创建者可能生成的牌（不只标「衍生物」）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub possible_cards: Option<Vec<PossibleCardVM>>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub gift: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub markers: Option<Vec<TrackedMechanic>>,
    }
}

/// `DeckKnownCardVM.source`：知道这张牌在牌库里的原因。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub enum DeckKnownSource {
    #[default]
    #[serde(rename = "reveal")]
    Reveal,
    #[serde(rename = "joust")]
    Joust,
    #[serde(rename = "copied")]
    Copied,
    #[serde(rename = "shuffledByMe")]
    ShuffledByMe,
    #[serde(rename = "dredge")]
    Dredge,
}

/// `DeckKnownCardVM.position`：TS 是 `'top' | 'bottom' | number` 的**混合联合**
///（字面量 + 原始类型），Rust 侧用 untagged 枚举表达。
///
/// 反序列化顺序有意义：先试字面量，再退回数字——`serde(untagged)` 按变体声明序尝试。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[serde(untagged)]
pub enum DeckPosition {
    /// `'top'` / `'bottom'`：效果显式指定了牌库顶 / 底
    Named(DeckPositionNamed),
    /// 日志里的原始序号
    Index(i64),
}

/// [`DeckPosition`] 的字面量分支。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub enum DeckPositionNamed {
    #[serde(rename = "top")]
    Top,
    #[serde(rename = "bottom")]
    Bottom,
}

contract! {
    /// 牌库中身份已知的一张牌（L3/L4）。
    ///
    /// TS：`interface DeckKnownCardVM extends CardLiteVM`——父接口字段在此平铺。
    pub struct DeckKnownCardVM {
        // ── 以下 8 个字段来自 CardLiteVM（TS extends 在 JSON 上就是平铺） ──
        pub card_id: String,
        pub name: String,
        pub cost: i64,
        #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
        pub card_type: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub rarity: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub attack: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub health: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub mechanics: Option<Vec<String>>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub pos: Option<i64>,
        // ── DeckKnownCardVM 自己的字段 ──
        pub source: DeckKnownSource,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub position: Option<DeckPosition>,
        /// 已知来源文案（WASM 批 4 O-01）：`overlay.deckKnown.<source>`
        #[serde(skip_serializing_if = "Option::is_none")]
        pub source_text: Option<UiText>,
        /// 牌库位置文案（WASM 批 4 O-01）：牌库顶 / 牌库底 / 第 N 张；位置不可知时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub position_text: Option<UiText>,
    }
}

contract! {
    /// 本地原型匹配结果（`OppVM.archetype` 的内联对象）。
    pub struct OppArchetypeVM {
        pub name: String,
        pub matched_count: i64,
        /// 置信度 0–1
        #[serde(skip_serializing_if = "Option::is_none")]
        pub confidence: Option<f64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub ambiguous: Option<bool>,
        /// 逐张推测用到的本机历史局数（WP-4A / F1-09）；0 局（只按原型核心牌先验）时缺省
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub history_games: Option<i64>,
        /// 云端胜率表（`CloudVM.archetypes`）的键：Firestone 原型名 slug（IR-G3-01）。
        /// 渲染层按它查环境胜率，不拿本地化显示名去查；云端没有对应时缺省
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub cloud_key: Option<String>,
        /// 云端环境胜率：有 cloudKey 只按键查，没有才按名字三级回退（WASM 批 4 O-02，宿主帧装配叠上）；云统计关着 / 查不到时缺省
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub cloud_wr: Option<CloudArchetypeStat>,
    }
}

contract! {
    /// 原型核心卡猜测（TS 是 `CardLiteVM & { seen: boolean }` 的**交叉类型**，
    /// Rust 没有交叉类型，提升为具名结构体并平铺）。
    pub struct OppGuessCardVM {
        // ── CardLiteVM ──
        pub card_id: String,
        pub name: String,
        pub cost: i64,
        #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
        pub card_type: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub rarity: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub attack: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub health: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub mechanics: Option<Vec<String>>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub pos: Option<i64>,
        // ── `& { seen: boolean }` ──
        pub seen: bool,
        /// 已公开的原始牌库成员所确定的 Fabled 组合；仍未见的同组成员。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub fabled: Option<bool>,
        // ── WP-4A / F1-09：逐张推测 ──
        /// 推测概率 0–1（原型核心牌先验 + 本机历史该原型对手的出现频率；**推测**，不是确定结论）。
        /// 已见的牌不给
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub prob: Option<f64>,
        /// 原型核心牌（否则是本机历史学到的常见牌）
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub core: Option<bool>,
        /// 按基础费用，对手下回合法力不够打出（未计减费 / 过载）
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub unplayable: Option<bool>,
        /// 推测概率的上屏文案（WASM 批 4 O-01，与 `CardVM.drawOdds` 同一份一位小数百分比）：未见、有 `prob`、
        /// 且这一段是推测（未导入卡组、至少一张给了 `prob`）时给
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub prob_pct: Option<String>,
    }
}

contract! {
    /// 与该对手的历史交手战绩（`OppVM.history` 的内联对象）。
    pub struct OppHistoryVM {
        pub wins: i64,
        pub losses: i64,
    }
}

contract! {
    /// 对手面板。
    pub struct OppVM {
        #[serde(skip_serializing_if = "Option::is_none")]
        pub klass: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub name: Option<String>,
        pub hand_size: i64,
        pub deck_count: i64,
        pub played: Vec<OppCardVM>,
        /// 衍生/召唤进场的牌（非从手牌打出：token/复活/从牌库拉出）
        pub summoned: Vec<OppSummonedVM>,
        pub hand: Vec<OppHandCardVM>,
        pub mulligan_count: i64,
        /// 导入的对手卡组剩余推算；未导入时为空数组
        pub deck: Vec<CardVM>,
        pub deck_imported: bool,
        /// 未知身份离库挂账为零时，remaining/deckCount 才可解释为下一抽概率。
        pub deck_model_reliable: bool,
        /// 本地原型匹配结果（疑似套路）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub archetype: Option<OppArchetypeVM>,
        /// 未导入对手卡组时：命中原型的核心卡（已见/未见）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub guess: Option<Vec<OppGuessCardVM>>,
        /// 与该对手历史交手战绩（精确 BattleTag）；0-0 时不填
        #[serde(skip_serializing_if = "Option::is_none")]
        pub history: Option<OppHistoryVM>,
        /// 对手牌库中身份已知的牌（L3）：揭示 / 斗蛐蛐 / 复制 / 我方洗入。
        pub deck_known: Vec<DeckKnownCardVM>,
        // ── WP-4D（F1-06 c） ──
        /// 竞技场对局：对手打出了本机「传说 → 组卡」表里某组的牌时，列出同组其余的牌。
        /// 由 hm-app 按本机表叠加（同 `history`）；非竞技场 / 没有命中时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub arena_package_hints: Option<Vec<ArenaPackageHintVM>>,
        /// 导入卡组行的概率列开着（r14，同 `DeckVM.oddsColumn`；TS `opp.ts` 的 `oddsOn = overlayDrawOdds &&
        /// deckModelReliable`）：概率设置开着且对手卡组模型可信（可信即已导入）。只写 `Some(true)`，由帧装配叠
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub odds_column: Option<bool>,
    }
}

/* ═════════════════════════ 奥秘 / 墓地 / 场面 ═════════════════════════ */

contract! {
    /// 奥秘候选一张。
    pub struct SecretCardVM {
        pub card_id: String,
        pub name: String,
        pub cost: i64,
        pub possible: bool,
        /// 会被哪些我方动作检验（hs/secrets SecretTrigger 字面量；空则省略）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub triggers: Option<Vec<String>>,
        /// 只能手动排除（不在触发表或条件日志不可知）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub manual_only: Option<bool>,
        /// 条件型：动作发生也未必触发，自动排除更保守
        #[serde(skip_serializing_if = "Option::is_none")]
        pub conditional: Option<bool>,
        /// 用户手动排除（区别于自动排除，可点击恢复）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub manual: Option<bool>,
    }
}

contract! {
    /// 奥秘助手面板。
    pub struct SecretVM {
        pub count: i64,
        pub candidates: Vec<SecretCardVM>,
        /// 身份已知的对手奥秘（我方奥秘被偷等）；不参与候选池淘汰点击。
        #[serde(skip_serializing_if = "Option::is_none")]
        pub known: Option<Vec<CardLiteVM>>,
        /// 仍可能的候选数（「可能 x/y」的 x，y 即候选数）；候选已按「仍可能在前、已排除沉底」排好（WASM 批 4 O-02）
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub possible_count: Option<i64>,
    }
}

/// `GraveCardVM.kind`：这张牌是怎么进墓地的。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub enum GraveKind {
    #[default]
    #[serde(rename = "died")]
    Died,
    #[serde(rename = "discarded")]
    Discarded,
    #[serde(rename = "milled")]
    Milled,
}

contract! {
    /// 墓地一条。
    pub struct GraveCardVM {
        pub card_id: String,
        pub name: String,
        pub cost: i64,
        pub count: i64,
        pub kind: GraveKind,
        /// 阵亡行的机制池标记（亡语 / 鱼人，按本侧机制池的牌判）；只给 died，有才写（WASM 批 4 O-02）
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub pool_marks: Option<Vec<crate::opp_panel::GravePoolKey>>,
    }
}

contract! {
    /// 墓地机制池里的一张牌。
    pub struct GravePoolCardVM {
        pub card_id: String,
        pub name: String,
        pub cost: i64,
        pub count: i64,
    }
}

contract! {
    /// 墓地机制池徽章（我方）：数量 + 前几张牌名供 title；cards 供专用列表。
    pub struct GravePoolBadgeVM {
        pub count: i64,
        pub names: Vec<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub cards: Option<Vec<GravePoolCardVM>>,
    }
}

contract! {
    /// 一侧墓地的机制池统计（可复活 / 亡语 / 鱼人）。
    pub struct GravePoolsVM {
        pub resurrect: GravePoolBadgeVM,
        pub deathrattle: GravePoolBadgeVM,
        pub murloc: GravePoolBadgeVM,
        /// 区头要出的池徽章：数量 > 0 的池，按可复活 / 亡语 / 鱼人的顺序（WASM 批 4 O-02）
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub badges: Option<Vec<crate::opp_panel::GravePoolKey>>,
    }
}

contract! {
    /// 墓地面板。
    pub struct GraveVM {
        pub mine: Vec<GraveCardVM>,
        pub opp: Vec<GraveCardVM>,
        /// 我方机制池统计（可复活 / 亡语 / 鱼人）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub pools: Option<GravePoolsVM>,
        /// 对手墓地机制池（可复活 / 亡语 / 鱼人）；三池皆 0 时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_pools: Option<GravePoolsVM>,
        /// 我方墓地张数合计（区头「墓地 ×N」）（WASM 批 4 O-02）
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub mine_total: Option<i64>,
        /// 对手墓地张数合计（WASM 批 4 O-02）
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub opp_total: Option<i64>,
    }
}

contract! {
    /// 场上随从（入场序号 = 亡语触发顺序近似）。
    pub struct BoardMinionVM {
        pub card_id: String,
        pub name: String,
        pub cost: i64,
        pub play_index: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub atk: Option<i64>,
        /// 剩余生命 HEALTH−DAMAGE
        #[serde(skip_serializing_if = "Option::is_none")]
        pub health: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub taunt: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub divine_shield: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub poisonous: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub reborn: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub windfury: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub stealth: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub frozen: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub dormant: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub lifesteal: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub silenced: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub immune: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub cant_attack: Option<bool>,
        /// 泰坦 / 古神已用技能数（泰坦 0–3，古神 0–4，F1-01）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub titan_used: Option<i64>,
        /// 技能总数：只有古神写 4，缺省按泰坦的 3 显示（F1-01）
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub titan_max: Option<i64>,
        /// 行右侧的关键词短标（嘲讽 / 圣盾 / 剧毒 … 固定顺序）；有才写（WASM 批 4 O-02）
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub marks: Option<Vec<crate::opp_panel::BoardKeywordMark>>,
        /// 身材「攻/血」，缺一项写 `?`；两项都没有时缺省（WASM 批 4 O-02）
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub atk_hp: Option<String>,
    }
}

contract! {
    /// 场上随从入场序。
    pub struct BoardVM {
        pub mine: Vec<BoardMinionVM>,
        pub opp: Vec<BoardMinionVM>,
    }
}

contract! {
    /// 最小卡牌形状（弹层 / 列表通用）。
    pub struct CardLiteVM {
        pub card_id: String,
        pub name: String,
        pub cost: i64,
        #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
        pub card_type: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub rarity: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub attack: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub health: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub mechanics: Option<Vec<String>>,
        /// 调度展示牌 ZONE_POSITION；贴牌舞台按此对齐，缺省则按费用排
        #[serde(skip_serializing_if = "Option::is_none")]
        pub pos: Option<i64>,
    }
}

/* ═════════════════════════ 弹层与计数器 ═════════════════════════ */

/// `DynamicRelatedVM.kind`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub enum DynamicRelatedKind {
    #[default]
    #[serde(rename = "sideboard")]
    Sideboard,
    #[serde(rename = "affected")]
    Affected,
    #[serde(rename = "drawpool")]
    Drawpool,
    #[serde(rename = "oracle")]
    Oracle,
    #[serde(rename = "genpool")]
    Genpool,
}

/// `DynamicRelatedVM.oracleKind`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub enum OracleKind {
    #[serde(rename = "tess")]
    Tess,
    #[serde(rename = "mixtape")]
    Mixtape,
    #[serde(rename = "held3")]
    Held3,
    #[serde(rename = "fizzle")]
    Fizzle,
    #[serde(rename = "macaw")]
    Macaw,
}

/// 与 TS `ORACLE_KINDS` 同集；未知 kind 一律丢弃，不让脏数据进查询路径。
///
/// 原在 `hm_core::rules::oracles`（那里仍重导出）；随 [`OracleKind`] 迁来，`OracleKind::from_key` 靠它反查。
pub const ORACLE_KINDS: [OracleKind; 5] = [
    OracleKind::Tess,
    OracleKind::Mixtape,
    OracleKind::Held3,
    OracleKind::Fizzle,
    OracleKind::Macaw,
];

/// `DynamicRelatedVM.affectKind`：减费 / 牌库加成。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub enum AffectKind {
    #[serde(rename = "costReduce")]
    CostReduce,
    #[serde(rename = "buff")]
    Buff,
}

/// `DynamicRelatedVM.poolSource`：生成池取自哪一侧的哪一区。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub enum PoolSource {
    #[serde(rename = "collectible")]
    Collectible,
    #[serde(rename = "deck")]
    Deck,
    #[serde(rename = "hand")]
    Hand,
    #[serde(rename = "died")]
    Died,
    #[serde(rename = "oppDied")]
    OppDied,
    #[serde(rename = "oppDeck")]
    OppDeck,
    #[serde(rename = "oppClass")]
    OppClass,
    #[serde(rename = "played")]
    Played,
    #[serde(rename = "cast")]
    Cast,
    #[serde(rename = "oppPlayed")]
    OppPlayed,
    #[serde(rename = "oppCast")]
    OppCast,
    #[serde(rename = "discarded")]
    Discarded,
}

contract! {
    /// 生成池分支（`DynamicRelatedVM.branches` 的内联对象）。
    pub struct DynamicRelatedBranchVM {
        pub label: String,
        pub cards: Vec<CardLiteVM>,
        /// 本分支的取材来源（标题与空态跟着分支走，IR-A2-07）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub pool_source: Option<PoolSource>,
    }
}

contract! {
    /// CardDefs 中经标记的拼装组件文案；两半不是独立完整卡文。
    pub struct AssembleComponentVM {
        pub en: [String; 2],
        pub zh: [String; 2],
    }
}

contract! {
    /// 已核实的组件范围。notice 明示尚未确认的配对限制，不能作为合法组合判断。
    pub struct AssemblePoolVM {
        pub game_build: String,
        pub notice: String,
        pub components: IndexMap<String, AssembleComponentVM>,
    }
}

contract! {
    /// 对局动态关联（备牌区内容 / 受影响的牌 / 抽牌池 / 预言 / 生成池）。
    pub struct DynamicRelatedVM {
        pub kind: DynamicRelatedKind,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub oracle_kind: Option<OracleKind>,
        /// 减费 / 牌库加成：有值时弹层用专用标题
        #[serde(skip_serializing_if = "Option::is_none")]
        pub affect_kind: Option<AffectKind>,
        pub cards: Vec<CardLiteVM>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub unknown_count: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub pool_source: Option<PoolSource>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub branches: Option<Vec<DynamicRelatedBranchVM>>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub assemble: Option<AssemblePoolVM>,
    }
}

contract! {
    /// 卡面详情（`get-card-details` IPC）。
    pub struct CardDetailVM {
        /// TS：`CardLiteVM | null` ——**显式 null**（不是缺省），所以序列化时不跳过
        #[cfg_attr(feature = "ts-export", ts(optional = false))]
        pub card: Option<CardLiteVM>,
        /// 会产生这张牌的母卡（本卡为衍生物时）
        pub parents: Vec<CardLiteVM>,
        /// 本卡产生的衍生物 / 相关卡
        pub related: Vec<CardLiteVM>,
        /// 官网金色卡图
        #[serde(skip_serializing_if = "Option::is_none")]
        pub gold_image: Option<String>,
        /// 当前品质官网插画 URL（金色/钻石/异画）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub premium_image: Option<String>,
        /// 对局动态关联：备牌区内容 / 受影响的牌。
        ///
        /// TS 是 `DynamicRelatedVM | null` **且可选**——`Option<Option<_>>` 会把
        /// 「缺省」与「显式 null」区分开，但 serde 默认把两者都反序列化成 `None`，
        /// 这里按单层 `Option` 处理：缺省与 null 在渲染层同义（都走「无动态关联」）。
        // 宿主恒写出（不在对局中 / 没有动态关联时是 `null`）：`get-card-details` 原先手拼 Map 时就这样写，
        // 回包类型化（WASM 批 0 ①，w0-typed-a）后照旧、线上字节不变，所以这里不带 `skip_serializing_if`。
        // 用普通注释而非文档注释：ts-rs 会把字段文档注释写进生成物。
        #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
        pub dynamic: Option<DynamicRelatedVM>,
    }
}

contract! {
    /// 法术学派计数（`CountersVM.mySpellSchools` 的内联对象）。
    pub struct SpellSchoolCountVM {
        pub school: String,
        pub count: i64,
    }
}

contract! {
    /// 机制计数器面板：双方离散计数与协同标志。
    ///
    /// 全部数值字段都是**离散计数**，按口径用 `i64`；`*Synergy` 是 TS 里的 `boolean?`。
    pub struct CountersVM {
        pub my_fatigue: i64,
        pub opp_fatigue: i64,
        pub my_minions_died: i64,
        pub opp_minions_died: i64,
        pub my_spell_schools: Vec<SpellSchoolCountVM>,
        pub opp_spell_schools: Vec<SpellSchoolCountVM>,
        pub my_cards_drawn: i64,
        pub opp_cards_drawn: i64,
        /// 双方场上随从总攻击力（不含英雄）
        pub my_board_atk: i64,
        pub opp_board_atk: i64,
        /// 我方本回合已打出的牌数（PLAY 块内；抄袭/捕鼠同源）
        pub my_cards_played_this_turn: i64,
        pub opp_cards_played_this_turn: i64,
        pub my_corpses: i64,
        pub opp_corpses: i64,
        pub my_corpses_spent: i64,
        pub opp_corpses_spent: i64,
        pub my_excavate: i64,
        pub opp_excavate: i64,
        pub my_dragons_played: i64,
        pub opp_dragons_played: i64,
        pub my_max_resources: i64,
        pub opp_max_resources: i64,
        /// 下回合过载（OVERLOAD_OWED）
        pub my_overload_owed: i64,
        pub opp_overload_owed: i64,
        /// 本回合锁定法力（OVERLOAD_LOCKED）
        pub my_overload_locked: i64,
        pub opp_overload_locked: i64,
        pub my_spells_this_turn: i64,
        pub opp_spells_this_turn: i64,
        pub my_spells_last_turn: i64,
        pub opp_spells_last_turn: i64,
        pub my_elementals_this_turn: i64,
        pub opp_elementals_this_turn: i64,
        pub my_elementals_last_turn: i64,
        pub opp_elementals_last_turn: i64,
        /// 本局已用英雄技能次数（NUM_TIMES_HERO_POWER_USED_THIS_GAME）
        pub my_hero_power: i64,
        pub opp_hero_power: i64,
        /// 本局已打出随从的不重复种族（万灵节）
        pub my_tribes: Vec<String>,
        pub opp_tribes: Vec<String>,
        /// 本职业非中立牌打出次数（Lightray 等）
        pub my_class_played: i64,
        pub opp_class_played: i64,
        /// 克苏恩攻/血加成（CTHUN_*_BUFF，展示时 +6）
        pub my_cthun_atk: i64,
        pub my_cthun_hp: i64,
        pub opp_cthun_atk: i64,
        pub opp_cthun_hp: i64,
        /// 已召唤青玉次数（JADE_GOLEM；下一次体积 = n+1）
        pub my_jade: i64,
        pub opp_jade: i64,
        /// 迦拉克隆祈求次数（INVOKE_COUNTER）
        pub my_galakrond: i64,
        pub opp_galakrond: i64,
        /// 破碎的克苏恩已集齐件数 0–4
        pub my_cthun_pieces: i64,
        pub opp_cthun_pieces: i64,
        pub my_pogo: i64,
        pub opp_pogo: i64,
        pub my_watch_post: i64,
        pub opp_watch_post: i64,
        pub my_libram: i64,
        pub opp_libram: i64,
        pub my_relic: i64,
        pub opp_relic: i64,
        /// 该侧手牌里深渊诅咒伤害合计（回合开始结算）。
        /// 手牌有诅咒但缺 TAG_SCRIPT_DATA_NUM_1 时缺省（整侧隐藏，不默认 1）。
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_abyssal_curse: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_abyssal_curse: Option<i64>,
        pub my_imbue: i64,
        pub opp_imbue: i64,
        /// 星舰发射减费（STARSHIP_LAUNCH_COST_DISCOUNT）
        pub my_starship: i64,
        pub opp_starship: i64,
        /// 本局已打出奥秘（SECRET mechanic）
        pub my_secrets: i64,
        pub opp_secrets: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_secrets_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_secrets_synergy: Option<bool>,
        /// 本局已打出神圣法术
        pub my_holy: i64,
        pub opp_holy: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_holy_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_holy_synergy: Option<bool>,
        /// 场上星舰零件（STARSHIP mechanic 随从）
        pub my_starship_pieces: i64,
        pub opp_starship_pieces: i64,
        // ---- 2026-09 扩充计数器（对标 Firestone；合成夹具验证，待真机复验）----
        /// 本局法术总数
        pub my_spells_played: i64,
        pub opp_spells_played: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_spells_played_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_spells_played_synergy: Option<bool>,
        /// 本局连击牌
        pub my_combo: i64,
        pub opp_combo: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_combo_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_combo_synergy: Option<bool>,
        /// 本局他职业牌
        pub my_other_class: i64,
        pub opp_other_class: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_other_class_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_other_class_synergy: Option<bool>,
        /// 本局洗入牌库次数
        pub my_shuffled: i64,
        pub opp_shuffled: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_shuffled_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_shuffled_synergy: Option<bool>,
        /// 本局英雄攻击次数
        pub my_hero_attacks: i64,
        pub opp_hero_attacks: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_hero_attacks_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_hero_attacks_synergy: Option<bool>,
        /// 元素连续回合（含本回合）
        pub my_elemental_streak: i64,
        pub opp_elemental_streak: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_elemental_streak_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_elemental_streak_synergy: Option<bool>,
        /// 本局地标使用次数
        pub my_locations_used: i64,
        pub opp_locations_used: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_locations_used_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_locations_used_synergy: Option<bool>,
        /// 己方回合内英雄受伤合计
        pub my_damage_on_turn: i64,
        pub opp_damage_on_turn: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_damage_on_turn_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_damage_on_turn_synergy: Option<bool>,
        /// 本局龙进场数
        pub my_dragons_summoned: i64,
        pub opp_dragons_summoned: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_dragons_summoned_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_dragons_summoned_synergy: Option<bool>,
        /// 本局海盗进场数
        pub my_pirates_summoned: i64,
        pub opp_pirates_summoned: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_pirates_summoned_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_pirates_summoned_synergy: Option<bool>,
        /// 本局树人进场数
        pub my_treants: i64,
        pub opp_treants: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_treants_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_treants_synergy: Option<bool>,
        /// 本局树人阵亡数
        pub my_treants_dead: i64,
        pub opp_treants_dead: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_treants_dead_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_treants_dead_synergy: Option<bool>,
        /// 本局土灵魔像进场数
        pub my_earthen_golems: i64,
        pub opp_earthen_golems: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_earthen_golems_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_earthen_golems_synergy: Option<bool>,
        /// 本局不稳定的骷髅阵亡数
        pub my_volatile_skeletons: i64,
        pub opp_volatile_skeletons: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_volatile_skeletons_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_volatile_skeletons_synergy: Option<bool>,
        /// 本局艾尔文野猪阵亡数
        pub my_elwynn_boars: i64,
        pub opp_elwynn_boars: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_elwynn_boars_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_elwynn_boars_synergy: Option<bool>,
        /// 本局混乱触须打出数
        pub my_chaotic_tendrils: i64,
        pub opp_chaotic_tendrils: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_chaotic_tendrils_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_chaotic_tendrils_synergy: Option<bool>,
        /// 本局打出的非起始卡组牌
        pub my_not_in_deck: i64,
        pub opp_not_in_deck: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_not_in_deck_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_not_in_deck_synergy: Option<bool>,
        /// 本局过载总量（OVERLOAD_THIS_GAME）
        pub my_overload_game: i64,
        pub opp_overload_game: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_overload_game_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_overload_game_synergy: Option<bool>,
        /// 本局法术花费法力
        pub my_spell_mana: i64,
        pub opp_spell_mana: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_spell_mana_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_spell_mana_synergy: Option<bool>,
        /// 圣契减费合计
        pub my_libram_reduction: i64,
        pub opp_libram_reduction: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_libram_reduction_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_libram_reduction_synergy: Option<bool>,
        /// 我方发现次数（对手侧日志不可见）
        pub my_discovers: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_discovers_synergy: Option<bool>,
        /// 我方手牌中的龙（对手手牌身份多未知，不提供）
        pub my_dragons_in_hand: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_dragons_in_hand_synergy: Option<bool>,
        /// 无界空宇：双方抽/用/毁事件总数（单例，两侧同值）
        pub ceaseless: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub ceaseless_synergy: Option<bool>,
        pub my_minions_died_this_turn: i64,
        pub opp_minions_died_this_turn: i64,
        pub my_cards_drawn_this_turn: i64,
        pub opp_cards_drawn_this_turn: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_overload_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_overload_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_elementals_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_elementals_synergy: Option<bool>,
        /// 卡组含已核实龙协同卡（Kazakusan / Zarimi）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_dragons_synergy: Option<bool>,
        /// 对手已打出或已导入卡组含龙协同卡，不按职业猜测
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_dragons_synergy: Option<bool>,
        /// 卡组含已核实挖掘协同卡
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_excavate_synergy: Option<bool>,
        /// 对手已打出或已导入卡组含挖掘协同卡
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_excavate_synergy: Option<bool>,
        /// 卡组含已核实非 DK 尸体协同卡（Bygone Echoes）；DK 仍按职业 Auto
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_corpses_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_corpses_synergy: Option<bool>,
        /// 卡组含已核实学派协同卡（本局已施放学系）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_schools_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_schools_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_cthun_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_cthun_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_jade_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_jade_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_galakrond_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_galakrond_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_cthun_shattered_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_cthun_shattered_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_pogo_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_pogo_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_watch_post_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_watch_post_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_libram_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_libram_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_relic_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_relic_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_abyssal_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_abyssal_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_imbue_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_imbue_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_starship_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_starship_synergy: Option<bool>,
        // ---- 2025–26 新机制计数器（B2-21，D-13 放行）----
        // 口径：缺省即 0 / 空 / false——只有非零 / 非空 / 为真才写出。渲染层按缺省读
        // （`num` / `flag` 早就把 undefined 当 0 / false），这样老金标的 391 份 `counters`
        // 不因加字段整体漂移。
        /// 兆示层数（`HERALD_COLOSSAL_AMOUNT`，0 值不覆盖）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_herald: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_herald: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_herald_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_herald_synergy: Option<bool>,
        /// 上一回合打出的种族（Kindred）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_kindred_races: Option<Vec<String>>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_kindred_races: Option<Vec<String>>,
        /// 上一回合施放的法术学派（Kindred）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_kindred_schools: Option<Vec<String>>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_kindred_schools: Option<Vec<String>>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_kindred_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_kindred_synergy: Option<bool>,
        /// 时空大盗拉法姆：已打出的不同拉法姆张数（满 9 张即斩杀）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_rafaam: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_rafaam: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_rafaam_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_rafaam_synergy: Option<bool>,
        /// 克苏恩技能已触发几种（`CTHUN_ABILITY1..4_USED`，0–4；缺省即 0，F1-01）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_cthun_abilities: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_cthun_abilities: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_cthun_abilities_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_cthun_abilities_synergy: Option<bool>,
        /// 本局召唤的亡语随从数（恩佐斯减费进度；缺省 0）。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub my_deathrattle_summons: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub opp_deathrattle_summons: Option<i64>,
        /// 本局实际支付给随从的法力（亚煞极需 30；缺省 0）。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub my_minion_mana: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub opp_minion_mana: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub my_deathrattle_summons_synergy: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub opp_deathrattle_summons_synergy: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub my_minion_mana_synergy: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub opp_minion_mana_synergy: Option<bool>,
    }
}

/* ═════════════════════════ 场上持续物 ═════════════════════════ */

/// `EffectVM.kind`：武器 / 任务进度 / 地标 / 永久玩家效果。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub enum EffectKind {
    #[default]
    #[serde(rename = "weapon")]
    Weapon,
    #[serde(rename = "quest")]
    Quest,
    #[serde(rename = "location")]
    Location,
    #[serde(rename = "permanent")]
    Permanent,
}

contract! {
    /// 场上持续物：武器 / 任务进度 / 地标。
    pub struct EffectVM {
        pub card_id: String,
        pub name: String,
        pub cost: i64,
        pub kind: EffectKind,
        /// 同一永久效果的生效层数；仅可叠加且多于一层时写出。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub stacks: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub progress: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub total: Option<i64>,
        /// 武器：当前耐久 = durability - damage
        #[serde(skip_serializing_if = "Option::is_none")]
        pub durability: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub damage: Option<i64>,
        /// 武器当前攻击
        #[serde(skip_serializing_if = "Option::is_none")]
        pub atk: Option<i64>,
        /// 地标：剩余冷却回合
        #[serde(skip_serializing_if = "Option::is_none")]
        pub cooldown: Option<i64>,
        /// 地标：剩余使用次数（TAG_SCRIPT_DATA_NUM_1，>0 才有）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub uses: Option<i64>,
        /// 武器行右端的文案（TS `overlayHud.ts` `effectsSection`；剩余耐久 = 耐久 − 已受伤害，不低于 0）：有攻击时原样
        /// `攻/剩余耐久`（缺耐久只写攻）；只有耐久时 `overlay.weaponDurability{n}`（「耐久 {n}」）。非武器缺省
        ///（WASM 批 4 O-02；r13 起由裸串改为 `UiText`，渲染层不再自己补「只有耐久」那一支的单位）
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub atk_durability: Option<UiText>,
        /// 任务已达成（进度 ≥ 目标且目标 > 0）；只写 true（WASM 批 4 O-02）
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub done: Option<bool>,
    }
}

contract! {
    /// 场上持续物面板。
    pub struct EffectsVM {
        pub mine: Vec<EffectVM>,
        pub opp: Vec<EffectVM>,
    }
}

/* ═════════════════════════ 酒馆战棋 ═════════════════════════ */

contract! {
    /// 战绩/剪贴板里的战棋随从快照（TS 旧稿 `extends BgMinionTraits`，父字段平铺；D-1 删了那个只剩测试在用的基形状）。
    pub struct MatchBgCombatMinion {
        // ── 战斗特征（原 BgMinionTraits） ──
        #[serde(skip_serializing_if = "Option::is_none")]
        pub cost: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub taunt: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub divine_shield: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub poisonous: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub venomous: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub windfury: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub reborn: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub tech_level: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub cleave: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub mega_windfury: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub enchant_script_nums: Option<Vec<i64>>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub enchant_script_nums2: Option<Vec<i64>>,
        // ── 自有字段 ──
        pub card_id: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub name: Option<String>,
        pub atk: i64,
        pub health: i64,
        /// 盘面导出 v2（B-10）：附加效果 cardId，pro 引擎 enchantments 来源
        #[serde(skip_serializing_if = "Option::is_none")]
        pub enchant_card_ids: Option<Vec<String>>,
    }
}

contract! {
    /// 上次战斗双方阵容（喂模拟器 / 写战绩）。
    pub struct MatchBgCombat {
        pub mine: Vec<MatchBgCombatMinion>,
        pub opp: Vec<MatchBgCombatMinion>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_hero: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_hero: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_tier: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_tier: Option<i64>,
        /// 盘面导出 v2（B-10）：有效生命（生命 + 护甲）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_health: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_health: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub anomaly: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub available_races: Option<Vec<String>>,
    }
}

contract! {
    /// 酒馆战棋：阵容中的单张随从（TS 旧稿 `extends BgMinionTraits`，父字段平铺）。
    ///
    /// **线上只有身份与身材**（`cardId / name / cost / atk / health`，C2-09）：关键词与附魔
    /// 只喂 `bg::view::bg_board_minion_to_json` → `MatchRecord.bgLastCombat`（战绩落库与盘面导出），
    /// 渲染层零读取（悬浮层阵容行只画费用 / 名字 / 身材），每帧热帧里历次阵容 × 8 英雄的这些键
    /// 白白传输。于是一律 `#[serde(skip)]`：Rust 侧照常采集、落库，ts-rs 生成物里没有它们。
    pub struct BgBoardCardVM {
        // ── 战斗特征：Rust 内部用，不上线 ──
        #[serde(skip)]
        pub taunt: Option<bool>,
        #[serde(skip)]
        pub divine_shield: Option<bool>,
        #[serde(skip)]
        pub poisonous: Option<bool>,
        #[serde(skip)]
        pub venomous: Option<bool>,
        #[serde(skip)]
        pub windfury: Option<bool>,
        #[serde(skip)]
        pub reborn: Option<bool>,
        /// 酒馆等级（CardsDb techLevel）
        #[serde(skip)]
        pub tech_level: Option<i64>,
        /// 顺劈（战斗 tag CLEAVE）
        #[serde(skip)]
        pub cleave: Option<bool>,
        /// 超级风怒（战斗 tag MEGA_WINDFURY）
        #[serde(skip)]
        pub mega_windfury: Option<bool>,
        #[serde(skip)]
        pub enchant_script_nums2: Option<Vec<i64>>,
        /// 挂在该随从上的附魔 cardId（磁力 / 临时亡语等）。上限 8。
        #[serde(skip)]
        pub enchant_card_ids: Option<Vec<String>>,
        /// B5：与 enchantCardIds **逐下标对齐**的 TAG_SCRIPT_DATA_NUM_1。
        /// 长度不等于 enchantCardIds 时整体丢弃（宁可不传也不错配）。
        #[serde(skip)]
        pub enchant_script_nums: Option<Vec<i64>>,
        // ── 线上字段 ──
        pub card_id: String,
        pub name: String,
        /// 费用（必填；战绩快照里同名字段是可选）
        pub cost: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub atk: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub health: Option<i64>,
    }
}

contract! {
    /// 酒馆战棋：单次交手阵容快照。
    pub struct BgBoardSnapVM {
        pub turn: i64,
        pub cards: Vec<BgBoardCardVM>,
    }
}

contract! {
    /// Duo 队友盘面。
    pub struct BgDuoBoardVM {
        #[serde(skip_serializing_if = "Option::is_none")]
        pub hero_card_id: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub hero_name: Option<String>,
        pub board: BgBoardSnapVM,
    }
}

contract! {
    /// 卡牌身份对（`BgVM.myTrinkets` / `triplesNear` / `anomaly` / `BgHeroVM.trinkets`
    /// 共用的 `{ cardId, name }` 内联对象）。
    pub struct BgCardRefVM {
        pub card_id: String,
        pub name: String,
    }
}

contract! {
    /// Duo 队友与对方队友的冻结盘面（`BgVM.duoBoards`）。
    pub struct BgDuoBoardsVM {
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_teammate: Option<BgDuoBoardVM>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_teammate: Option<BgDuoBoardVM>,
    }
}

contract! {
    /// 英雄有效生命曲线的一点（`BgVM.hpCurve`）。
    pub struct BgHpCurvePointVM {
        pub turn: i64,
        pub mine: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp: Option<i64>,
    }
}

contract! {
    /// 官方榜命中的对手 MMR（`BgVM.oppMmr`）。
    pub struct BgOppMmrVM {
        pub name: String,
        pub rating: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub rank: Option<i64>,
        /// B9：只按 `#` 前昵称匹配上，UI 必须标「疑似」
        #[serde(skip_serializing_if = "Option::is_none")]
        pub approx: Option<bool>,
    }
}

contract! {
    /// 酒馆升级时机（`BgHeroVM.tierUps`）。
    pub struct BgTierUpVM {
        pub tier: i64,
        pub turn: i64,
    }
}

contract! {
    /// 英雄选择阶段的候选行：身份 + 云端场均。
    pub struct BgHeroPickVM {
        pub hero_card_id: String,
        pub name: String,
        /// Firestone 公开统计：场均名次（可选）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub avg_place: Option<f64>,
        /// Firestone 公开统计：前四率百分比 0–100（可选）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub top4_pct: Option<f64>,
        /// Firestone 公开统计：冠军率百分比 0–100（可选）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub top1_pct: Option<f64>,
        /// Firestone 公开统计样本量
        #[serde(skip_serializing_if = "Option::is_none")]
        pub cloud_n: Option<i64>,
    }
}

contract! {
    /// 酒馆战棋：单个英雄行。
    pub struct BgHeroVM {
        pub hero_card_id: String,
        pub name: String,
        /// 展示用剩余生命（HEALTH − DAMAGE，不含护甲）
        pub health: i64,
        pub armor: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub tech_level: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub place: Option<i64>,
        /// 当前本地玩家；用于重摆时选择正确英雄/等级/生命
        #[serde(skip_serializing_if = "Option::is_none")]
        pub is_mine: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub is_next_opponent: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub is_last_combat_opponent: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub last_board: Option<Vec<BgBoardCardVM>>,
        /// 战网名（日志 PlayerName）；未解析时缺省。**Rust 内部用，不上线**（C2-09）：
        /// 只用来查官方榜对手 MMR（`app.rs`）与主播模式判定，渲染层零读取。
        #[serde(skip)]
        pub player_name: Option<String>,
        /// 与该英雄的交手阵容历史（最近若干次）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub boards: Option<Vec<BgBoardSnapVM>>,
        /// 该英雄已获得的饰品（若日志可见）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub trinkets: Option<Vec<BgCardRefVM>>,
        /// 该英雄的英雄技能 cardId（日志 HERO_POWER 实体；D5）。**不上线**（C2-09）：原本只喂战斗
        /// 模拟（R1 不移植），渲染层零读取；采集逻辑有单测，日后做「对手技能 / 任务奖励」展示时去掉
        /// `skip` 并补 `{cardId, name}` 即可。
        #[serde(skip)]
        pub hero_power_card_id: Option<String>,
        /// 该英雄在场的任务奖励 cardId（日志 BATTLEGROUND_QUEST_REWARD；D5）。**不上线**（C2-09，同上）。
        #[serde(skip)]
        pub quest_rewards: Option<Vec<String>>,
        /// 酒馆升级时机（等级升高时的回合）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub tier_ups: Option<Vec<BgTierUpVM>>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub avg_place: Option<f64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub top4_pct: Option<f64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub top1_pct: Option<f64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub cloud_n: Option<i64>,
        /// Duo：我方队友那一行（IR-B-07）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub is_teammate: Option<bool>,
    }
}

contract! {
    /// 酒馆战棋面板；非战棋对局为 null。
    pub struct BgVM {
        pub heroes: Vec<BgHeroVM>,
        /// 上次战斗开始时我方场上随从快照
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_combat_board: Option<BgBoardSnapVM>,
        /// Duo 队友与对方队友的冻结盘面
        #[serde(skip_serializing_if = "Option::is_none")]
        pub duo_boards: Option<BgDuoBoardsVM>,
        /// 本局异常（开局进入 PLAY/SETASIDE 的异常实体）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub anomaly: Option<BgCardRefVM>,
        /// 我方已获得饰品
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_trinkets: Option<Vec<BgCardRefVM>>,
        /// 本局已见随从种族集合（渐进近似）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub seen_races: Option<Vec<String>>,
        /// 本局可用部落（内存侧车 GameState.AvailableRaces；B3-07 起日志侧不再给，侧车关闭时缺省）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub available_races: Option<Vec<String>>,
        /// 差一张三连（场+手，不含商店）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub triples_near: Option<Vec<BgCardRefVM>>,
        /// 当前金币（RESOURCES，仅战棋）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub gold: Option<i64>,
        /// 下回合金币净调整：`BACON_PLAYER_EXTRA_GOLD_NEXT_TURN` − `BACON_PLAYER_OVERDRAWN_GOLD_NEXT_TURN`（B3-16；两个都没有时缺省）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub gold_next: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub blood_gem_atk: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub blood_gem_health: Option<i64>,
        /// 本地玩家神祇总身材（非加成）；日志尚未提供时缺省。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub deity_atk: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub deity_health: Option<i64>,
        /// 本局英雄有效生命曲线（按回合）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub hp_curve: Option<Vec<BgHpCurvePointVM>>,
        /// 酒馆商店随从：商店阶段座位新进 PLAY 的随从；内存侧车读到商店时以内存为准
        #[serde(skip_serializing_if = "Option::is_none")]
        pub shop: Option<Vec<CardLiteVM>>,
        /// 官方榜命中的对手 MMR；未命中或缺网缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_mmr: Option<Vec<BgOppMmrVM>>,
        /// 英雄选择阶段的候选英雄（叠云端 avgPlace/top4/top1）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub hero_picks: Option<Vec<BgHeroPickVM>>,
        /// WP-4C（F1-07）：饰品 / 黑暗赠礼选择时刻的候选与统计；选择窗口关闭即缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub offer: Option<BgOfferVM>,
        /// Duo 局（名次是队伍名次、前二为胜，IR-B-07）；单人局缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub is_duo: Option<bool>,
    }
}

contract! {
    /// 随从池里的一张牌（`BgPoolVM.tiers[].minions[]`）。
    pub struct BgPoolMinionVM {
        pub card_id: String,
        pub name: String,
        pub races: Vec<String>,
        /// B1：**我方当前占用**的份数（金卡算 3），不是「本局见过的份数」
        #[serde(skip_serializing_if = "Option::is_none")]
        pub seen: Option<i64>,
        /// 份数表未知（表外等级）或口径不可信（见 remainingDoubt）时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub remaining: Option<i64>,
    }
}

contract! {
    /// 随从池的一个酒馆等级档（`BgPoolVM.tiers[]`）。
    pub struct BgPoolTierVM {
        pub tier: i64,
        pub minions: Vec<BgPoolMinionVM>,
    }
}

/// `BgPoolVM.remainingDoubt`：「余 n」口径不可信的原因。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub enum BgPoolRemainingDoubt {
    /// 保留值（R2）：旧口径认为 Duos 份数表不同；D-16 核对后两者相同，当前不再产生
    #[serde(rename = "duo")]
    Duo,
}

contract! {
    /// 战棋随从池浏览器；非战棋对局为 null。
    pub struct BgPoolVM {
        pub tiers: Vec<BgPoolTierVM>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub remaining_doubt: Option<BgPoolRemainingDoubt>,
    }
}

/* ───────── WP-4C：战棋饰品 / 黑暗赠礼选择统计（F1-07 / PR-08） ─────────
 *
 * 选择时刻（饰品四选一、黑暗赠礼三选一）在候选旁显示平均名次与选取率。两路数据：
 * Firestone 公开统计（云统计开关下，D-11 自用口径）与本机战绩派生；战绩里的选择记录
 * 是新增的可选字段 `MatchRecord.bgOfferPicks`（旧记录缺省，R2）。
 */

/// `BgOfferVM.kind` / `MatchBgOfferPick.kind`：选择类型（WP-4C）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub enum BgOfferKind {
    /// 饰品四选一（第 6 回合小型 / 第 9 回合大型）
    #[default]
    #[serde(rename = "trinket")]
    Trinket,
    /// 黑暗赠礼三选一（第 14 赛季，第 3 回合起）
    #[serde(rename = "darkGift")]
    DarkGift,
}

contract! {
    /// 选择时刻的一个候选（`BgOfferVM.candidates[]`，WP-4C）。
    pub struct BgOfferCandidateVM {
        pub card_id: String,
        pub name: String,
        /// 统计口径 id：饰品 = 饰品 cardId；黑暗赠礼 = 礼品法术 cardId（识别不出时缺省）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub stat_id: Option<String>,
        /// 黑暗赠礼：礼品名（识别不出时缺省）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub gift_name: Option<String>,
        /// Firestone 公开统计：选取后的平均名次（云统计开关下才有）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub cloud_avg_place: Option<f64>,
        /// Firestone 公开统计：选取率百分比 0–100
        #[serde(skip_serializing_if = "Option::is_none")]
        pub cloud_pick_pct: Option<f64>,
        /// Firestone 公开统计样本量
        #[serde(skip_serializing_if = "Option::is_none")]
        pub cloud_n: Option<i64>,
        /// 本机战绩（同模式）：它出现在候选里的次数
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_offered: Option<i64>,
        /// 本机战绩（同模式）：选了它的次数
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_picked: Option<i64>,
        /// 本机战绩（同模式）：选了它的那几局的平均名次（有名次的局才计）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_avg_place: Option<f64>,
    }
}

contract! {
    /// 饰品 / 黑暗赠礼选择时刻的候选表（`BgVM.offer`，WP-4C）。
    pub struct BgOfferVM {
        pub kind: BgOfferKind,
        pub candidates: Vec<BgOfferCandidateVM>,
    }
}

contract! {
    /// 战绩里的一次饰品 / 黑暗赠礼选择（`MatchRecord.bgOfferPicks[]`，WP-4C）。
    pub struct MatchBgOfferPick {
        pub kind: BgOfferKind,
        /// 本次给出的候选（统计口径 id，按候选顺序）
        pub offered: Vec<String>,
        /// 选中的那个（统计口径 id）
        pub chosen: String,
    }
}

/* ═════════════════════════ 对局 / 发现 / 会话 ═════════════════════════ */

/// `GameVM.coinPlay` / `MatchRecord.coinPlay`：开局先后手。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub enum CoinPlay {
    /// 后手（拿到硬币）
    #[serde(rename = "coin")]
    Coin,
    /// 先手
    #[serde(rename = "play")]
    Play,
}

/// `GameVM.unsupportedMode`：日志无法完整跟踪的模式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub enum UnsupportedMode {
    #[serde(rename = "mercenaries")]
    Mercenaries,
    /// 构筑双人模式（`GT_HEARTHSTONE_DUOS_*`，37.0 预埋；只做兜底：不记战绩、告警行提示）
    #[serde(rename = "duos")]
    Duos,
}

contract! {
    /// 对局总览。
    pub struct GameVM {
        pub in_game: bool,
        pub turn: i64,
        pub my_turn: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub game_type: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub format_type: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_class: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub result: Option<String>,
        /// 当前回合开始墙钟时间（epoch ms）；catchup / 非对局时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub turn_started_at: Option<i64>,
        /// 思考秒数（可能是小数，故 f64）
        pub my_think_sec: f64,
        pub opp_think_sec: f64,
        /// 开局先后手；调度窗口未看全手牌时缺省，不猜
        #[serde(skip_serializing_if = "Option::is_none")]
        pub coin_play: Option<CoinPlay>,
        /// STEP=BEGIN_MULLIGAN 期间为 true；进入 MAIN_* 回合后清除
        #[serde(skip_serializing_if = "Option::is_none")]
        pub during_mulligan: Option<bool>,
        /// 本局 pending 事件缓冲曾溢出丢最旧（P3-25）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub pending_overflow: Option<bool>,
        /// 本局 localPlayer 至今未解析（L-23）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub local_unresolved: Option<bool>,
        /// 日志无法完整跟踪的模式；有值时 UI 只提示、不造假面板
        #[serde(skip_serializing_if = "Option::is_none")]
        pub unsupported_mode: Option<UnsupportedMode>,
        /// 构筑英雄剩余生命（HEALTH−DAMAGE）；战棋或缺标签缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_hero_hp: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_hero_armor: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_hero_hp: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_hero_armor: Option<i64>,
        /// 构筑剩余法力（RESOURCES − RESOURCES_USED）；战棋走金币，不填
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_mana: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_mana: Option<i64>,
        /// 本回合法力水晶数（RESOURCES）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_mana_max: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_mana_max: Option<i64>,
        /// 构筑英雄当前攻击（武器 + 增益）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_hero_atk: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_hero_atk: Option<i64>,
        /// 当前法术伤害（CURRENT_SPELLPOWER）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_spell_power: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_spell_power: Option<i64>,
        /// 本局开始墙钟（epoch ms）；catchup / 非对局时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub match_started_at: Option<i64>,
        /// 本局打出序列已超长被截断（L9）。
        ///
        /// TS 声明是字面量类型 `true`（不是 `boolean`）——Rust 没有字面量类型，
        /// 用 `Option<bool>` 表达「缺省 / true」，写入方只许写 `Some(true)`。
        #[serde(skip_serializing_if = "Option::is_none")]
        pub play_timeline_truncated: Option<bool>,
        /// 当前是竞技场局（`GT_ARENA` / `GT_UNDERGROUND_ARENA`，WASM 批 1；渲染层 `isArenaGameType` 的宿主版，
        /// 卡组名为空时按它回退到 `gt.<gameType>`）。帧装配时由 `hm-app` 叠上，只写 `Some(true)`，否则缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub is_arena: Option<bool>,
        /// 主播遮罩主贴片（默认档，WASM 批 4 O-07g）的收起时刻（epoch ms，宿主墙钟）：主播模式开着且对局中才给。
        /// 起点取本局开始与对局中途打开主播模式两者较晚的那个，加 20 秒；渲染层 now 小于它即在窗口内，
        /// 到点自己挂定时器收起（常驻档与预览不看它）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub streamer_mask_until: Option<i64>,
    }
}

contract! {
    /// 发现/选择助手的一个候选。
    pub struct DiscoverCardVM {
        pub card_id: String,
        pub name: String,
        pub cost: i64,
        /// 竞技场发现：出现在 Firestone discover/latest 池里
        #[serde(skip_serializing_if = "Option::is_none")]
        pub in_arena_pool: Option<bool>,
        /// 构筑云统计抽到胜率 0–100；样本不足缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub wr: Option<f64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub wr_n: Option<i64>,
    }
}

contract! {
    /// 发现/三选面板。
    pub struct DiscoverVM {
        #[serde(skip_serializing_if = "Option::is_none")]
        pub source_name: Option<String>,
        pub cards: Vec<DiscoverCardVM>,
    }
}

/// `SessionRecapVM.streak.result` / `MatchSummary.streak.result`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub enum StreakResult {
    #[default]
    #[serde(rename = "WON")]
    Won,
    #[serde(rename = "LOST")]
    Lost,
}

contract! {
    /// 连胜 / 连败（`SessionRecapVM.streak` / `MatchSummary.streak` 的内联对象）。
    pub struct StreakVM {
        pub result: StreakResult,
        pub count: i64,
    }
}

contract! {
    /// 今日会话摘要。
    pub struct SessionRecapVM {
        // IR-H2-04：wins / losses / tied / streak 只算非战棋局（战棋前四不算胜）；战棋看 bg* / bgDuo*。
        // 当天只打了战棋时三者全 0，界面走空态、只显示战棋指标。（行注释：doc 注释会进 ts-rs 生成物。）
        pub wins: i64,
        pub losses: i64,
        pub tied: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub streak: Option<StreakVM>,
        pub bg_games: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub bg_avg_place: Option<f64>,
        /// 今日名次墙：下标 0=第1名 次数，长度最多 8
        #[serde(skip_serializing_if = "Option::is_none")]
        pub bg_places: Option<Vec<i64>>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub bg_top1: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub bg_top4: Option<i64>,
        /// 今日首末局官方/内存段位差；缺样本缺省。可正可负，故有符号
        #[serde(skip_serializing_if = "Option::is_none")]
        pub bg_rating_delta: Option<i64>,
        /// B3-11：上面的 bg* 只算单人局；Duo（名次 1–4、独立的 Duo 分）另起一桶，没有 Duo 局时全部缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub bg_duo_games: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub bg_duo_avg_place: Option<f64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub bg_duo_top1: Option<i64>,
        /// Duo 以前二为胜
        #[serde(skip_serializing_if = "Option::is_none")]
        pub bg_duo_top2: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub bg_duo_rating_delta: Option<i64>,
        /// WP-4B（F1-04）：今日 Duo 名次墙，下标 0 = 第 1 名，长度 4；没有 Duo 局时缺省
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub bg_duo_places: Option<Vec<i64>>,
    }
}

/* ═════════════════════════ 存档问题 / 窗口 / 炉石状态 ═════════════════════════ */

/// `StoreIssue.store`：哪一份存档。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub enum StoreKind {
    #[default]
    #[serde(rename = "matches")]
    Matches,
    #[serde(rename = "decks")]
    Decks,
    #[serde(rename = "quality")]
    Quality,
    #[serde(rename = "arena")]
    Arena,
    #[serde(rename = "settings")]
    Settings,
    /// 「从备份恢复」的换入（B4-08）：失败 / 延期时挂一条，界面据此提示没恢复成。
    #[serde(rename = "restore")]
    Restore,
    /// 用户可编辑的配置文件（`archetypes.json` / `meta-stats.json` / `cloud-endpoints.json`）：
    /// 不是 UTF-8 时有损读入并挂一条，`detail` = `invalid-utf8: <文件名>`（IR-C-06）。
    #[serde(rename = "config")]
    Config,
}

/// `StoreIssue.kind`：出了什么问题。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub enum StoreIssueKind {
    #[default]
    #[serde(rename = "corrupt")]
    Corrupt,
    #[serde(rename = "read-error")]
    ReadError,
    #[serde(rename = "archive-failed")]
    ArchiveFailed,
    #[serde(rename = "persist-failed")]
    PersistFailed,
}

/// 密钥（OBS 密码 / Twitch OAuth）在设置加载时被判定不可用的具体原因（IR-D-06）。
///
/// 三种情况此前都会被静默折成空串，界面上与「用户压根没填」无法区分：
/// - `electron-ciphertext`：盘上是 Electron `safeStorage:v1:` 密文，本实现解不开；
/// - `missing`：占位 `keyring:v1:` 还在，但凭据后端（Windows 凭据管理器 / 文件回落）
///   里已经没有这个条目（例如把备份恢复到另一台机器）；
/// - `backend-error`：读凭据后端本身失败（钥匙环被锁定等），是否还在存不确定。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub enum SecretIssueKind {
    #[default]
    #[serde(rename = "electron-ciphertext")]
    ElectronCiphertext,
    #[serde(rename = "missing")]
    Missing,
    #[serde(rename = "backend-error")]
    BackendError,
}

/// `HsVM.restoreNotice.kind`：本次启动「从备份恢复」换入的结论（B4-08）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum RestoreNoticeKind {
    /// 已换入。
    #[default]
    Applied,
    /// 失败、已撤销，下次启动再试。
    Deferred,
    /// 失败且不再重试。
    Failed,
    /// 标记无效，已丢弃（数据未动）。
    Discarded,
}

contract! {
    /// 本次启动「从备份恢复」的换入结论（B4-08）：渲染层按 `ts` 只 toast 一次。
    pub struct RestoreNoticeVM {
        pub kind: RestoreNoticeKind,
        pub files: i64,
        pub attempts: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub error: Option<String>,
        pub ts: i64,
    }
}

contract! {
    /// 本地存档问题（D-02 / D-09 / D-01）：损坏已备份、读失败、归档失败、落盘失败。
    pub struct StoreIssue {
        pub store: StoreKind,
        pub kind: StoreIssueKind,
        pub ts: i64,
        /// 备份文件名（同目录）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub backup: Option<String>,
        /// 元素级损坏：丢弃条数
        #[serde(skip_serializing_if = "Option::is_none")]
        pub dropped: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub total: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub detail: Option<String>,
    }
}

contract! {
    /// DIP（逻辑像素）矩形；与 Electron `BrowserWindow.setBounds` 同形。
    ///
    /// 用 `f64`：DIP 是物理像素除以缩放比，125% / 150% 下必然出现小数。
    pub struct DipRect {
        pub x: f64,
        pub y: f64,
        pub width: f64,
        pub height: f64,
    }
}

/// 炉石窗口显示模式（侧车尽力判定，判不出为 unknown）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub enum HsWindowMode {
    #[serde(rename = "windowed")]
    Windowed,
    #[serde(rename = "borderless")]
    Borderless,
    #[serde(rename = "fullscreen")]
    Fullscreen,
    #[default]
    #[serde(rename = "unknown")]
    Unknown,
}

contract! {
    /// 侧车跟窗快照（DIP）。`updatedAt` 只在内容真正变化时刷新，避免每帧抖动触发广播。
    pub struct HsWindowVM {
        /// 炉石客户区（悬浮层贴合此矩形）
        pub client: DipRect,
        /// 所在显示器工作区；侧车未给 monitor 时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub monitor_work: Option<DipRect>,
        /// 炉石是否在前台；侧车未给时缺省（未知不隐藏，fail-open）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub foreground: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub minimized: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub mode: Option<HsWindowMode>,
        /// GetDpiForWindow，96 = 100%
        #[serde(skip_serializing_if = "Option::is_none")]
        pub dpi: Option<i64>,
        /// 主进程收到该快照的时刻（epoch ms）
        pub updated_at: i64,
    }
}

contract! {
    /// 段位徽章（标准 / 狂野各一份），字段取自游戏的 `MedalInfo`（IR2-C-01 核对）：
    /// - `league`：`LeagueId`，联赛表 id（新手联赛 / 常规天梯之类），**不是段位**、没有大小序，只存不解读；
    /// - `stars`：`StarLevel`，1 = 青铜 10 … 50 = 钻石 1（每 10 级一段）；传说看 `legend`；
    /// - `legend`：传说名次（`LegendRank`，> 0 才有效）。
    pub struct RankMedal {
        #[serde(skip_serializing_if = "Option::is_none")]
        pub league: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub stars: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub legend: Option<i64>,
        // IR2-C-01：`stars` 的量程标记。`Some(50)` = 本版起写入，`stars` 是 1–50 的 StarLevel；
        // 缺省 = 旧版本写的记录——那时落库把 `stars` 夹到 0–10，旧记录的 `stars == 10` 分不清是
        // 青铜 1 还是被夹过的更高段位，渲染层按「不可靠」处理、不编段位（R2：读时兼容，不改盘）。
        // 用 `//` 不用 `///`：字段文档会进 ts-rs 生成物。
        #[serde(skip_serializing_if = "Option::is_none")]
        pub star_scale: Option<i64>,
    }
}

contract! {
    /// 结构化段位：标准 / 狂野；展示串仍走 `HsVM.memoryReader.rank`。
    pub struct RankDetail {
        #[serde(skip_serializing_if = "Option::is_none")]
        pub standard: Option<RankMedal>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub wild: Option<RankMedal>,
    }
}

/// 天梯五段（WASM 批 2，IR2-C-01）：StarLevel 每 10 级一段；线上字面量与 locales 的 `rank.<tier>` 同名。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub enum RankTier {
    #[serde(rename = "bronze")]
    Bronze,
    #[serde(rename = "silver")]
    Silver,
    #[serde(rename = "gold")]
    Gold,
    #[serde(rename = "platinum")]
    Platinum,
    #[serde(rename = "diamond")]
    Diamond,
}

contract! {
    /// 可读段位（WASM 批 2；TS `src/shared/matches.ts` 的 `rankMedalParts`，口径源
    /// `hm_core::rank::rank_label`，WP-2C W3 / P3-1 从 hm-data 下沉，`hm_data::matches::record` 留再导出）：传说给 `legend`，否则给 `tier` + `n`（钻石 5 =
    /// `{ tier: "diamond", n: 5 }`）。线上形状与 TS 函数的返回值相同；读不出段位时整项缺省。
    pub struct RankLabelVM {
        /// 传说名次（> 0）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub legend: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub tier: Option<RankTier>,
        /// 段内级数：10 最低 … 1 最高
        #[serde(skip_serializing_if = "Option::is_none")]
        pub n: Option<i64>,
    }
}

contract! {
    /// 侧车 m_draftDeck 帧计数（`HsVM.memoryReader.arenaDeckFrameStats` 的值形状）。
    pub struct ArenaDeckFrameStat {
        pub frames: i64,
        pub first_ts: i64,
        pub last_ts: i64,
    }
}

contract! {
    /// 实验性只读内存侧车状态（`HsVM.memoryReader`）。
    pub struct MemReaderVM {
        pub attached: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub scene: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub rank: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub bg_rating: Option<i64>,
        /// 战棋 Duo 分（内存 `DuosRating`，B3-11）；Duo 局的战绩取它而不是单人分
        #[serde(skip_serializing_if = "Option::is_none")]
        pub bg_duos_rating: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub arena_choices: Option<Vec<String>>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub arena_packages: Option<Vec<Vec<String>>>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub arena_package_popup: Option<Vec<String>>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub error: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub offsets_suspect: Option<bool>,
        /// 炉石窗口当前悬停卡；侧车读不到时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub hover_card_id: Option<String>,
        /// 内存读到的商店 cardId（有则覆盖日志商店）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub bg_shop: Option<Vec<String>>,
        /// 结构化段位（标准/狂野）；展示串仍走 rank
        #[serde(skip_serializing_if = "Option::is_none")]
        pub rank_detail: Option<RankDetail>,
        /// 内存读到的本局可用部落 TAG_RACE 整型，已映射为种族名
        #[serde(skip_serializing_if = "Option::is_none")]
        pub bg_races: Option<Vec<String>>,
        /// 握手上报的侧车版本 / 偏移方案 / 能力清单（协议 v2 §2；老侧车缺省）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub sidecar_version: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub offsets_schema: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub capabilities: Option<Vec<String>>,
        /// 协议 v2 §2：侧车实现（rust）与偏移表来源（embedded / file:&lt;path&gt;）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub sidecar_impl: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub offsets_source: Option<String>,
        /// A-01 影响度量：按「有/无进行中轮次 × 快照 none/empty/nonEmpty × scene」计数
        #[serde(skip_serializing_if = "Option::is_none")]
        pub arena_deck_frame_stats: Option<IndexMap<String, ArenaDeckFrameStat>>,
        /// 炉石进程在，但打不开（权限被拒：炉石 / 战网以管理员运行或安全软件拦截，F2-10）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub access_denied: Option<bool>,
        /// 选秀期没读到三张候选时的诊断串（类缺失 / 无单例 / 列表尺寸，F2-10）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub arena_miss: Option<String>,
    }
}

contract! {
    /// 常驻循环健康度（`HsVM.loopHealth`，AR-05）。
    pub struct LoopHealthVM {
        /// 各循环 panic 后被退避重启的累计次数
        pub restarts: i64,
        pub loops: Vec<LoopHealthEntryVM>,
    }
}

contract! {
    /// 一条常驻循环（`HsVM.loopHealth.loops[]`）。
    pub struct LoopHealthEntryVM {
        pub name: String,
        /// 最近一次成功一拍（epoch ms，按 5 s 取整）；从未跑过时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub last_tick_at: Option<i64>,
        pub restarts: i64,
    }
}

contract! {
    /// 战绩落库受控重试队列（`HsVM.pendingMatchWrites`，T-02/T-04）。
    pub struct PendingMatchWritesVM {
        pub retrying: i64,
        pub failed: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub spill_error: Option<String>,
    }
}

contract! {
    /// 本次运行里没能保存的对局（`HsVM.lostMatches`，C8）：落库线程投递 panic 时那份 drain 里带的已完成对局、
    /// 落库重试队列判永久失败（`invalid`）放弃的对局。只增不减，进程重启归零。
    pub struct LostMatchesVM {
        /// 累计局数（本次运行）
        pub count: i64,
        /// 最近一次判定的时刻（epoch ms）
        pub last_at: i64,
    }
}

contract! {
    /// 本赛季本地竞技场摘要（`HsVM.arenaSeason`）。
    pub struct ArenaSeasonVM {
        pub games: i64,
        pub wins: i64,
        pub losses: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub avg_wins: Option<f64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub avg_score: Option<f64>,
        pub high_wins: i64,
        pub start_ts: i64,
        /// 普通竞技场分列（5 胜 2 负，D-15）；本季没有该赛制的轮次时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub normal: Option<ArenaSeasonModeVM>,
        /// 地下竞技场分列（12 胜 3 负）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub underground: Option<ArenaSeasonModeVM>,
    }
}

contract! {
    /// 赛季摘要里某一种赛制的分列（`ArenaSeasonVM.normal` / `.underground`，D-15）。
    pub struct ArenaSeasonModeVM {
        pub games: i64,
        pub wins: i64,
        pub losses: i64,
        /// 场均胜场（只按已结束的轮次）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub avg_wins: Option<f64>,
        /// 高胜套数：普通 = 满 5 胜，地下 = 10 胜以上
        pub high_wins: i64,
    }
}

/// `HsVM.catchup.phase`：冷启动日志追赶阶段。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub enum CatchupPhase {
    /// 定位对局锚点
    #[default]
    #[serde(rename = "scan")]
    Scan,
    /// 分块回放
    #[serde(rename = "replay")]
    Replay,
}

contract! {
    /// 冷启动日志追赶进度（`HsVM.catchup`，L1）。
    pub struct CatchupVM {
        pub phase: CatchupPhase,
        pub bytes_done: i64,
        pub bytes_total: i64,
    }
}

contract! {
    /// 炉石 / 应用运行状态面板。
    pub struct HsVM {
        #[serde(skip_serializing_if = "Option::is_none")]
        pub app_version: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub hs_path: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub logs_dir: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub scene: Option<String>,
        pub process_running: bool,
        /// 进程探测失败（权限/WMI 等）；成功探测后清掉
        #[serde(skip_serializing_if = "Option::is_none")]
        pub process_detection_error: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub log_config_changed: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub log_config_error: Option<String>,
        /// 炉石在跑过了宽限期、最新会话目录里却没有对局日志（F2-01）；正常时缺省。
        /// i18n: logConfig.silent
        #[serde(skip_serializing_if = "Option::is_none")]
        pub logs_silent: Option<bool>,
        /// 设置里的自定义安装目录没被采用的原因码（F2-05）：`shape` / `missing` / `notHs`。
        /// i18n: settings.hsPath.reject.*
        #[serde(skip_serializing_if = "Option::is_none")]
        pub hs_path_rejected: Option<String>,
        /// 日志摄入故障；正常时缺省。i18n: status.logIngestError
        #[serde(skip_serializing_if = "Option::is_none")]
        pub log_ingest_error: Option<String>,
        /// 常驻循环健康度（AR-05）。i18n: status.loopRestarts
        #[serde(skip_serializing_if = "Option::is_none")]
        pub loop_health: Option<LoopHealthVM>,
        /// 检测到的新版本号（如 v1.2.3）；无更新时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub update_available: Option<String>,
        /// 最近一次更新检查失败原因；成功后清掉，不弹窗打扰用户
        #[serde(skip_serializing_if = "Option::is_none")]
        pub update_check_error: Option<String>,
        /// 更新源（UPDATE_REPO）是否已配置；false 时更新检查为禁用态
        pub update_source_configured: bool,
        /// 全局热键注册失败的加速键串。i18n: status.hotkeyRegisterFailed
        #[serde(skip_serializing_if = "Option::is_none")]
        pub hotkey_register_error: Option<String>,
        /// 开机自启设置写入失败信息。i18n: status.autoLaunchFailed
        #[serde(skip_serializing_if = "Option::is_none")]
        pub auto_launch_error: Option<String>,
        /// 战绩落库受控重试队列（T-02/T-04）。i18n: status.pendingMatches
        #[serde(skip_serializing_if = "Option::is_none")]
        pub pending_match_writes: Option<PendingMatchWritesVM>,
        /// 本次运行没能保存的对局（C8）；一局没丢时缺省。i18n: status.lostMatches / lostMatch.toast
        #[serde(skip_serializing_if = "Option::is_none")]
        pub lost_matches: Option<LostMatchesVM>,
        /// 战绩 / 卡组库 / 品质档案的存档问题。i18n: status.storeIssue.*
        #[serde(skip_serializing_if = "Option::is_none")]
        pub store_issues: Option<Vec<StoreIssue>>,
        /// 本次启动「从备份恢复」的换入结论（B4-08）。i18n: status.restoreNotice.*
        #[serde(skip_serializing_if = "Option::is_none")]
        pub restore_notice: Option<RestoreNoticeVM>,
        /// OBS WebSocket 是否已连接（Identified）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub obs_connected: Option<bool>,
        /// OBS 端存在非本端启动的录像（P3-28）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub obs_foreign_recording: Option<bool>,
        /// OBS 认证失败（缺密码/错密码）。i18n: status.obsAuthFailed
        #[serde(skip_serializing_if = "Option::is_none")]
        pub obs_auth_error: Option<String>,
        /// OBS 密码在设置加载时判定不可用的具体原因（IR-D-06）；密码本身缺失（从没填过）时
        /// 缺省，只在「盘上曾经有过、现在读不出来」时才下发。i18n: status.obsSecretIssue.*
        #[serde(skip_serializing_if = "Option::is_none")]
        pub obs_secret_issue: Option<SecretIssueKind>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub extra_deck_window_ready: Option<bool>,
        /// Twitch IRC 机器人是否已连接
        #[serde(skip_serializing_if = "Option::is_none")]
        pub twitch_connected: Option<bool>,
        /// Twitch 登录失败原文。i18n: status.twitchAuthFailed
        #[serde(skip_serializing_if = "Option::is_none")]
        pub twitch_auth_error: Option<String>,
        /// 同 [`HsVM::obs_secret_issue`]，但对应 Twitch OAuth 令牌（IR-D-06）。
        /// i18n: status.twitchSecretIssue.*
        #[serde(skip_serializing_if = "Option::is_none")]
        pub twitch_secret_issue: Option<SecretIssueKind>,
        /// OBS 地址为非本机且未 opt-in 远程连接而被拒连。i18n: status.obsRemoteBlocked
        #[serde(skip_serializing_if = "Option::is_none")]
        pub obs_remote_blocked: Option<bool>,
        /// OBS 浏览器源 HTTP 服务是否已就绪：缺省=功能关闭 / false=启动失败 / true=已监听
        #[serde(skip_serializing_if = "Option::is_none")]
        pub http_overlay_ready: Option<bool>,
        /// http-overlay.token 曾持久化但本机解不开而被重新生成。i18n: status.httpOverlay.tokenReset
        #[serde(skip_serializing_if = "Option::is_none")]
        pub http_overlay_token_reset: Option<bool>,
        /// Firestone 数据源自报更新时间（epoch ms）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub cloud_stats_updated_at: Option<i64>,
        /// 本地最近一次成功抓取时间
        #[serde(skip_serializing_if = "Option::is_none")]
        pub cloud_stats_fetched_at: Option<i64>,
        /// 全部端点 stale 回落时，所用那份过期缓存的落盘时间
        #[serde(skip_serializing_if = "Option::is_none")]
        pub cloud_stats_stale_at: Option<i64>,
        /// 实验性只读内存侧车状态；未启用时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub mem_reader: Option<MemReaderVM>,
        /// 侧车上报的炉石窗口（协议 v2 §4），矩形已转成 DIP
        #[serde(skip_serializing_if = "Option::is_none")]
        pub hs_window: Option<HsWindowVM>,
        /// 本地竞技场**全量**轮次数（不限赛季窗口）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub arena_runs_total: Option<i64>,
        /// 本赛季本地竞技场摘要
        #[serde(skip_serializing_if = "Option::is_none")]
        pub arena_season: Option<ArenaSeasonVM>,
        /// 竞技场当前三选一评分；无可靠候选时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub arena_offer: Option<ArenaOfferVM>,
        /// Arena.log SetDraftMode；未读到时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub arena_draft_mode: Option<String>,
        /// 卡牌库赛季哨兵。i18n: builder.standardSetsStale
        #[serde(skip_serializing_if = "Option::is_none")]
        pub card_sets_degraded: Option<bool>,
        /// 冷启动日志追赶进度（L1）。空闲时缺省。
        #[serde(skip_serializing_if = "Option::is_none")]
        pub catchup: Option<CatchupVM>,
        // ── WP-4D（F1-06 b） ──
        /// 地下竞技场输后重抽的整副排序与「可考虑替换」标记；不在重抽中时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub arena_redraft: Option<ArenaRedraftVM>,
        /// 数据源网络状况（WP-4F / F1-08）：离线快照模式、国服官网卡库兜底不可用时下发，
        /// 一切正常时缺省。i18n: status.net.*
        #[serde(skip_serializing_if = "Option::is_none")]
        pub net_health: Option<NetHealthVM>,
        /// 日志摄入故障的结构化形态（IR-E-05）：渲染层按 i18n 拼句；`logIngestError` 仍是同一组
        /// 问题的英文诊断串（只进悬停提示）。正常时缺省。i18n: status.ingest.*
        #[serde(skip_serializing_if = "Option::is_none")]
        pub log_ingest_issues: Option<Vec<IngestIssue>>,
        /// 注册失败的全部全局热键（IR-E-08）：设置页把错误挂到各自那一行；`hotkeyRegisterError`
        /// 仍是第一个失败的加速键。全部成功时缺省。i18n: status.hotkeyRegisterFailed
        #[serde(skip_serializing_if = "Option::is_none")]
        pub hotkey_register_failures: Option<Vec<HotkeyRegisterFailure>>,
    }
}

/// `IngestIssue.kind`（IR-E-05）：`catchup-skipped` 冷启动追赶读文件连续失败、已跳过追赶只做增量；
/// `read-failing` 增量读连续失败；`parse-errors` 本局 Power.log 解析异常超阈值；`power-silent`
/// 对局中 Power.log 有行无事件（日志格式可能变了）；`arena-dropped` 竞技场事件积压触顶、整份丢弃最旧的；
/// `lines-skipped` 同一行连续让解析器 panic、已判为损坏日志跳过（外审 C5，`n` = 行数）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub enum IngestIssueKind {
    #[default]
    #[serde(rename = "catchup-skipped")]
    CatchupSkipped,
    #[serde(rename = "read-failing")]
    ReadFailing,
    #[serde(rename = "parse-errors")]
    ParseErrors,
    #[serde(rename = "power-silent")]
    PowerSilent,
    #[serde(rename = "arena-dropped")]
    ArenaDropped,
    #[serde(rename = "lines-skipped")]
    LinesSkipped,
}

contract! {
    /// 一条日志摄入故障（`HsVM.logIngestIssues`，IR-E-05）。宿主不再下发拼好的中英混排句子。
    pub struct IngestIssue {
        pub kind: IngestIssueKind,
        /// 次数 / 条数 / 行数：读失败次数、解析异常条数、无事件的行数、丢弃的事件数
        pub n: i64,
        /// 涉及的日志文件（`Power.log` / `LoadingScreen.log` / …）；与具体文件无关时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub file: Option<String>,
        /// 原始诊断（`os error 32`、解析异常的原行片段），只进悬停提示
        #[serde(skip_serializing_if = "Option::is_none")]
        pub detail: Option<String>,
    }
}

/// `HotkeyRegisterFailure.reason`（IR2-J-12）。缺省（`None`）= 系统拒绝注册（多为被其它程序占用，
/// 或加速键解析不了）；`duplicate` = 本应用另一项热键已用了同一组合——宿主注册前按组合去重，
/// 后出现的那一项不再去注册（此前它照样去注册、撞上自家的注册后报「可能被其它程序占用」）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub enum HotkeyFailureReason {
    #[default]
    #[serde(rename = "duplicate")]
    Duplicate,
}

contract! {
    /// 一个注册失败的全局热键（`HsVM.hotkeyRegisterFailures`，IR-E-08）。
    pub struct HotkeyRegisterFailure {
        /// 设置键（`hotkeyToggleOverlay` / `hotkeyToggleLock` / …）：设置页据此把错误挂到那一行
        pub key: String,
        /// 加速键串（如 `Alt+H`）
        pub accel: String,
        /// 失败原因（IR2-J-12）：缺省 = 系统拒绝注册（多为被其它程序占用）；`duplicate` = 与本应用
        /// 另一项热键同一组合（见 `conflictsWith`）。i18n: status.hotkeyDuplicate / settings.hotkeyDuplicate
        #[serde(skip_serializing_if = "Option::is_none")]
        pub reason: Option<HotkeyFailureReason>,
        /// `reason = duplicate` 时先用了这个组合的那一项设置键（设置页据此点名那一行）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub conflicts_with: Option<String>,
    }
}

contract! {
    /// 数据源网络状况（`HsVM.netHealth`，WP-4F / F1-08）。
    pub struct NetHealthVM {
        /// 离线快照模式：近期请求接连超时 / 连不上，已缩短超时、取消重试，
        /// 卡名卡图以随包快照与本地缓存为主。i18n: status.net.slow
        pub slow: bool,
        /// 进入离线快照模式的时刻（epoch ms）；不在该模式时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub slow_since: Option<i64>,
        /// 国服官网卡库兜底已开启、但最近一次请求失败时的原因；可用 / 未开启时缺省。
        /// i18n: status.net.cnFallbackUnavailable
        #[serde(skip_serializing_if = "Option::is_none")]
        pub cn_fallback_error: Option<String>,
    }
}

/// `CardsDbVM.status`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub enum CardsDbStatus {
    #[default]
    #[serde(rename = "idle")]
    Idle,
    #[serde(rename = "downloading")]
    Downloading,
    #[serde(rename = "ready")]
    Ready,
    #[serde(rename = "error")]
    Error,
}

/// `CardsDbVM.source`（D1）：当前卡名数据从哪来。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub enum CardsDbSource {
    /// 还在用随包快照、后台仍在拉最新卡库
    #[serde(rename = "bundled")]
    Bundled,
    #[serde(rename = "cache")]
    Cache,
    #[serde(rename = "network")]
    Network,
}

contract! {
    /// 最近一次衍生关系刷新失败（`CardsDbVM.relatedError`）。
    pub struct CardsDbRelatedError {
        pub message: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub page: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub attempts: Option<i64>,
    }
}

contract! {
    /// 本机 Firestone 解包 related 快照（`CardsDbVM.firestone`）。
    pub struct CardsDbFirestone {
        pub version: String,
        pub related: i64,
    }
}

contract! {
    /// 卡牌库状态。
    pub struct CardsDbVM {
        /// 当前已发布卡库快照的修订号，同数量 / 同 build 的内容更新也会变化。
        #[serde(default)]
        pub revision: u64,
        pub status: CardsDbStatus,
        pub locale: String,
        pub count: i64,
        /// 卡库正文下载进度；仅 `downloading` 阶段提供。
        #[serde(skip_serializing_if = "Option::is_none")]
        pub downloaded_bytes: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub total_bytes: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub error: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub related_error: Option<CardsDbRelatedError>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub firestone: Option<CardsDbFirestone>,
        /// 当前卡名数据的来源（D1）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub source: Option<CardsDbSource>,
        /// 当前数据对应的 HearthstoneJSON build 号（D2 过期判定依据）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub build: Option<i64>,
        /// 游戏客户端 build（Power.log `BuildNumber`）高于卡库 build 时给出（B2-09）：
        /// 补丁日卡库落后，新卡会显示成编号；后台已在刷新，界面据此提示
        #[serde(skip_serializing_if = "Option::is_none")]
        pub game_build: Option<i64>,
        /// 最近一次探测到的 HearthstoneJSON 线上 build（IR-C-09 / IR-E-13）；探测失败（离线）时缺省。
        /// 卡库落后于游戏而它不比 `build` 新 = 数据源还没发布这个客户端 build（等待数据源，不是在下载）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub latest_build: Option<i64>,
        /// 卡库落后于游戏时下一次自动追版本的时刻（epoch ms，IR-E-13；同一游戏 build 前 12 h 每 30 min、之后每 3 h，IR-C-09-r1）；不落后 / 还没试过时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub catchup_next_at: Option<i64>,
    }
}

/* ═════════════════════════ 悬浮层几何与设置 ═════════════════════════ */

contract! {
    /// 悬浮层位置。
    pub struct OverlayPos {
        pub x: f64,
        pub y: f64,
    }
}

contract! {
    /// 悬浮层尺寸。
    pub struct OverlaySize {
        pub w: f64,
        pub h: f64,
    }
}

/* ───── WP-3A（D-7）：悬浮层位置的「锚边 + 比例」 ───── */

/// 悬浮层位置的水平锚边（TS `OverlayAnchorEdge`，WP-3A · D-7）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub enum OverlayAnchorEdge {
    /// 贴客户区左缘：`x` = 面板左缘距左缘 ÷ 客户区宽
    #[default]
    #[serde(rename = "left")]
    Left,
    /// 贴客户区右缘：`x` = 面板右缘距右缘 ÷ 客户区宽
    #[serde(rename = "right")]
    Right,
    /// 舞台类（留牌 / 三选一 / 对手手牌标记，内容按客户区高缩放并水平居中）：
    /// `x` = 相对缺省（居中）落位的水平偏移 ÷ 客户区**高**，取值 −2…2
    #[serde(rename = "center")]
    Center,
}

contract! {
    /// 悬浮层位置的「锚边 + 比例」（TS `OverlayAnchor`，WP-3A · D-7）。
    ///
    /// 旧版只存绝对像素：换分辨率 / 窗口化 / DPI 之后面板要么跑出屏外被夹到边上，要么缩在
    /// 一角。现在按「贴哪条边、离边多远（占客户区的比例）」存，`y` 一律是上缘 ÷ 客户区高
    /// （炉石 UI 纵向随客户区高等比缩放）。挂在 [`OverlayPixelPos::anchor`] 上，同一对象里的
    /// `x` / `y` 像素值照写，回退到旧构建仍读得懂（R2 双向）。
    pub struct OverlayAnchor {
        pub h: OverlayAnchorEdge,
        pub x: f64,
        pub y: f64,
    }
}

/// 以**像素**记忆位置的悬浮层设置值（TS 旧稿 `OverlayPixelPos extends OverlayPos`）。
///
/// TS 侧另有 `readonly __unit?: 'px'` 的**品牌字段**（O-12）：它只在编译期区分像素位与比例位，
/// `JSON.stringify` 永远不会写出来。Rust 没有结构化子类型，两个独立结构体天然互不兼容；
/// 生成物（D-1）靠整型覆写 `ts(type)` 把品牌带过去——覆写与 `rename_all` / `optional_fields`
/// 不兼容，所以这两个类型不走 `contract!`（字段名 `x` / `y` / `anchor` 本就无须改名）。
/// WP-3A（D-7）的可选 `anchor` 因此也要手写进覆写串（集成时补，bless 以 ts-rs 实际输出为准）。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(
    feature = "ts-export",
    ts(type = "{ x: number, y: number, anchor?: OverlayAnchor, readonly __unit?: 'px' }")
)]
pub struct OverlayPixelPos {
    pub x: f64,
    pub y: f64,
    /// WP-3A（D-7）：锚边 + 比例。有它时渲染层按它落位，`x` / `y` 只留给旧构建；
    /// 缺省 = 旧版像素位置（首次在可信客户区里渲染时由渲染层迁移并回写）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor: Option<OverlayAnchor>,
}

/// 以 **0–1 屏幕比例**记忆位置的悬浮层设置值（主播遮罩贴片）；品牌 `__unit?: 'ratio'`，理由见 [`OverlayPixelPos`]。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(
    feature = "ts-export",
    ts(type = "{ x: number, y: number, readonly __unit?: 'ratio' }")
)]
pub struct OverlayRatioPos {
    pub x: f64,
    pub y: f64,
}

contract! {
    /// 独立面板窗口的位置与尺寸；x/y=-1 表示居中偏移。
    ///
    /// TS 是 `type ExtraWinBounds = OverlayPos & OverlaySize`（**交叉类型**），
    /// Rust 无交叉类型，展开成四个字段。
    pub struct ExtraWinBounds {
        pub x: f64,
        pub y: f64,
        pub w: f64,
        pub h: f64,
    }
}

/// 以像素记忆位置的悬浮层设置键（TS `OverlayPixelPosKey`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub enum OverlayPixelPosKey {
    #[serde(rename = "overlayPosDeck")]
    OverlayPosDeck,
    #[serde(rename = "overlayPosOpp")]
    OverlayPosOpp,
    #[serde(rename = "overlayPosBg")]
    OverlayPosBg,
    #[serde(rename = "overlayPosArena")]
    OverlayPosArena,
    #[serde(rename = "overlayPosMulligan")]
    OverlayPosMulligan,
    #[serde(rename = "overlayPosOppHandMarkers")]
    OverlayPosOppHandMarkers,
}

/// 以 0–1 屏幕比例记忆位置的悬浮层设置键（TS `OverlayRatioPosKey`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub enum OverlayRatioPosKey {
    #[serde(rename = "overlayPosStreamerMask")]
    OverlayPosStreamerMask,
    #[serde(rename = "overlayPosStreamerMaskBg")]
    OverlayPosStreamerMaskBg,
}

/// `AppSettings.lang`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub enum Lang {
    #[default]
    #[serde(rename = "zh-CN")]
    ZhCn,
    #[serde(rename = "en-US")]
    EnUs,
}

/// `AppSettings.proxyMode`（M4）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub enum ProxyMode {
    /// 跟随系统（默认）：Windows 按 WinHTTP 逐地址解析 WPAD / PAC / 固定代理，其它平台认代理环境变量（IR2-D-02）
    #[default]
    #[serde(rename = "system")]
    System,
    #[serde(rename = "direct")]
    Direct,
    #[serde(rename = "manual")]
    Manual,
}

/// `AppSettings.constructedRank`：构筑云统计段位切片（白名单）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub enum ConstructedRankSlice {
    #[default]
    #[serde(rename = "legend-diamond")]
    LegendDiamond,
    #[serde(rename = "legend")]
    Legend,
}

/// `AppSettings.constructedTime`：构筑云统计时间窗（白名单）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub enum ConstructedTimeSlice {
    #[default]
    #[serde(rename = "last-patch")]
    LastPatch,
    #[serde(rename = "past-seven")]
    PastSeven,
    #[serde(rename = "past-three")]
    PastThree,
}

/// `AppSettings.bgMmrSlice`：战棋英雄统计 MMR 切片（白名单，上游目前只有一档）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub enum BgMmrSlice {
    #[default]
    #[serde(rename = "mmr-100")]
    Mmr100,
}

/// `AppSettings.bgTimeSlice`：战棋英雄统计时间窗（白名单）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub enum BgTimeSlice {
    #[default]
    #[serde(rename = "last-patch")]
    LastPatch,
    #[serde(rename = "past-seven")]
    PastSeven,
    #[serde(rename = "past-three")]
    PastThree,
}

/// `AppSettings.arenaTimeSlice`：竞技场云统计时间窗（白名单）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub enum ArenaTimeSlice {
    #[default]
    #[serde(rename = "last-patch")]
    LastPatch,
    #[serde(rename = "current-season")]
    CurrentSeason,
    #[serde(rename = "past-3")]
    Past3,
    #[serde(rename = "past-7")]
    Past7,
    #[serde(rename = "past-20")]
    Past20,
}

/// `AppSettings.skinBase`：基底明暗。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub enum SkinBase {
    #[default]
    #[serde(rename = "dark")]
    Dark,
    #[serde(rename = "light")]
    Light,
    /// 跟随系统深浅色，由渲染层在注入 token 前解析成 dark / light
    #[serde(rename = "auto")]
    Auto,
}

/// `AppSettings.skinBgMode`：背景是纯色还是图片。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub enum SkinBgMode {
    #[default]
    #[serde(rename = "color")]
    Color,
    #[serde(rename = "image")]
    Image,
}

/// `AppSettings.skinBgFit`：底图铺法。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub enum SkinBgFit {
    #[default]
    #[serde(rename = "cover")]
    Cover,
    #[serde(rename = "contain")]
    Contain,
    #[serde(rename = "tile")]
    Tile,
}

/// `AppSettings.skinClassScheme`：职业色表。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub enum SkinClassScheme {
    /// WoW 职业色
    #[default]
    #[serde(rename = "wow")]
    Wow,
    /// 卡框色
    #[serde(rename = "frame")]
    Frame,
}

/// `AppSettings.skinSemanticScheme`：色盲方案。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub enum SkinSemanticScheme {
    #[default]
    #[serde(rename = "default")]
    Default,
    #[serde(rename = "deuteranopia")]
    Deuteranopia,
    #[serde(rename = "tritanopia")]
    Tritanopia,
    #[serde(rename = "high-contrast")]
    HighContrast,
}

/// `AppSettings.uiMode`：信息量档位（§5.2）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub enum UiMode {
    #[default]
    #[serde(rename = "normal")]
    Normal,
    #[serde(rename = "expert")]
    Expert,
}

/// 计数器三态可见性（`src/shared/counters.ts` 的 `CounterVis`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub enum CounterVis {
    #[default]
    #[serde(rename = "auto")]
    Auto,
    #[serde(rename = "always")]
    Always,
    #[serde(rename = "never")]
    Never,
}

contract! {
    /// 单个计数器的双方可见性（`src/shared/counters.ts` 的 `CounterSideModes`）。
    pub struct CounterSideModes {
        pub mine: CounterVis,
        pub opp: CounterVis,
    }
}

/// 专用计数器 id（`src/shared/counters.ts` 的 `SPECIAL_COUNTER_IDS`，57 项）。
///
/// TS 侧由 `as const` 数组推导联合类型；Rust 侧写成枚举，[`SPECIAL_COUNTER_IDS`]
/// 保持与 TS 同序，`counters.test` 的「键集 = 数组」在 Rust 侧由本模块的用例对应。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum SpecialCounterId {
    Fatigue,
    Died,
    Drawn,
    Played,
    Atk,
    Schools,
    Corpses,
    CorpsesSpent,
    Excavate,
    Dragons,
    MaxResources,
    Overload,
    Spells,
    Elementals,
    HeroPower,
    Menagerie,
    ClassPlayed,
    Cthun,
    Jade,
    Galakrond,
    CthunShattered,
    Pogo,
    WatchPost,
    Libram,
    Relic,
    AbyssalCurse,
    Imbue,
    Starship,
    Secrets,
    Holy,
    StarshipPieces,
    SpellsPlayed,
    Combo,
    OtherClass,
    Shuffled,
    Discovers,
    HeroAttacks,
    ElementalStreak,
    LocationsUsed,
    DamageOnTurn,
    DragonsSummoned,
    PiratesSummoned,
    Treants,
    TreantsDead,
    EarthenGolem,
    VolatileSkeleton,
    ElwynnBoar,
    ChaoticTendril,
    Ceaseless,
    DragonsInHand,
    NotInDeck,
    OverloadGame,
    SpellMana,
    LibramReduction,
    /// 兆示层数（CATACLYSM，B2-21）
    Herald,
    /// 上一回合打出的种族 / 学派（Kindred 的激活条件，B2-21）
    Kindred,
    /// 时空大盗拉法姆：已打出的不同拉法姆（B2-21）
    Rafaam,
    /// 克苏恩技能已触发种数（黑暗帝国的统治，F1-01）
    CthunAbilities,
    /// 恩佐斯：本局召唤的亡语随从数（F1-01）
    DeathrattleSummons,
    /// 亚煞极：本局施放随从实际消耗的法力（F1-01）
    MinionMana,
}

/// 与 TS `SPECIAL_COUNTER_IDS` 同序同集。
pub const SPECIAL_COUNTER_IDS: [SpecialCounterId; 60] = {
    use SpecialCounterId as C;
    [
        C::Fatigue,
        C::Died,
        C::Drawn,
        C::Played,
        C::Atk,
        C::Schools,
        C::Corpses,
        C::CorpsesSpent,
        C::Excavate,
        C::Dragons,
        C::MaxResources,
        C::Overload,
        C::Spells,
        C::Elementals,
        C::HeroPower,
        C::Menagerie,
        C::ClassPlayed,
        C::Cthun,
        C::Jade,
        C::Galakrond,
        C::CthunShattered,
        C::Pogo,
        C::WatchPost,
        C::Libram,
        C::Relic,
        C::AbyssalCurse,
        C::Imbue,
        C::Starship,
        C::Secrets,
        C::Holy,
        C::StarshipPieces,
        C::SpellsPlayed,
        C::Combo,
        C::OtherClass,
        C::Shuffled,
        C::Discovers,
        C::HeroAttacks,
        C::ElementalStreak,
        C::LocationsUsed,
        C::DamageOnTurn,
        C::DragonsSummoned,
        C::PiratesSummoned,
        C::Treants,
        C::TreantsDead,
        C::EarthenGolem,
        C::VolatileSkeleton,
        C::ElwynnBoar,
        C::ChaoticTendril,
        C::Ceaseless,
        C::DragonsInHand,
        C::NotInDeck,
        C::OverloadGame,
        C::SpellMana,
        C::LibramReduction,
        C::Herald,
        C::Kindred,
        C::Rafaam,
        C::CthunAbilities,
        C::DeathrattleSummons,
        C::MinionMana,
    ]
};

/// `Record<SpecialCounterId, CounterSideModes>`。键是闭合枚举，仍用 [`IndexMap`] 保序
///（规格 §2.1：`Record` → `IndexMap`），顺序与 [`SPECIAL_COUNTER_IDS`] 一致。
pub type CounterModes = IndexMap<SpecialCounterId, CounterSideModes>;

/// TS `defaultCounterModes()`：全部 57 项双方都是 `auto`。
#[must_use]
pub fn default_counter_modes() -> CounterModes {
    SPECIAL_COUNTER_IDS
        .iter()
        .map(|id| (*id, CounterSideModes::default()))
        .collect()
}

contract_custom_default! {
    /// 应用设置。新增字段须同步出厂值、设置校验与界面 schema；旧文件由设置迁移补默认值。
    ///
    /// [`Default`] 实现照抄 `archive/electron-ts:src/main/settings.ts` 的 `defaultSettings('en-US')`
    /// （皮肤段来自 `src/shared/skin.ts` 的 `SKIN_SETTING_DEFAULTS`）。
    pub struct AppSettings {
        pub lang: Lang,
        pub overlay_enabled: bool,
        pub overlay_preview: bool,
        pub overlay_scale: f64,
        pub overlay_opacity: f64,
        /// 悬浮层根字号缩放（相对 13px，范围约 0.85–1.3）
        pub overlay_font_scale: f64,
        pub click_through_locked: bool,
        pub show_opponent_panel: bool,
        /// 悬浮层模块：奥秘助手
        pub show_secrets: bool,
        /// 悬浮层模块：对手手牌标记层（贴在游戏对手手牌扇形上，Firestone 口径）
        pub show_opp_hand_markers: bool,
        /// 悬浮层模块：机制计数器
        pub show_counters: bool,
        /// 各计数器双方 Auto/Always/Never；缺省全 auto
        pub counter_modes: CounterModes,
        /// 悬浮层模块：墓地
        pub show_grave: bool,
        /// 悬浮层模块：回合计时 / 思考时间
        pub show_timer: bool,
        /// 悬浮层模块：对手牌库推算
        pub show_opp_deck_guess: bool,
        /// 我方记牌器主列表：已抽走的牌灰显留在原位（true，默认）还是整行隐藏（false）
        pub overlay_show_drawn: bool,
        /// 卡牌行右端显示「下一抽 %」（超几何；悬停给 2 / 3 抽内累计）。默认开
        pub overlay_draw_odds: bool,
        /// 悬浮层模块：场上持续物（武器/任务/地标）
        pub show_effects: bool,
        /// 悬浮层模块：场上随从入场序（亡语顺序参考；构筑）
        pub show_play_order: bool,
        /// 悬浮层模块：酒馆战棋面板
        pub show_bg_panel: bool,
        /// 悬浮层模块：发现/三选助手
        pub show_discover: bool,
        /// 主窗口 / 悬浮层：今日会话摘要
        pub show_session: bool,
        pub auto_detect_deck: bool,
        pub hs_path: String,
        pub overlay_pos_deck: OverlayPixelPos,
        pub overlay_pos_opp: OverlayPixelPos,
        /// 战棋面板位置；{-1,-1} 表示用默认角落
        pub overlay_pos_bg: OverlayPixelPos,
        /// 竞技场逐 pick 评分面板位置
        pub overlay_pos_arena: OverlayPixelPos,
        /// 留牌助手贴牌舞台位置；{-1,-1} 表示用默认居中
        pub overlay_pos_mulligan: OverlayPixelPos,
        /// 对手手牌标记层舞台位置；{-1,-1} 表示用缺省几何（居中方形舞台）
        pub overlay_pos_opp_hand_markers: OverlayPixelPos,
        pub overlay_size_deck: OverlaySize,
        pub overlay_size_opp: OverlaySize,
        /// 炉石不在前台时隐藏悬浮层（O1）。默认 true：Alt+Tab 出去后面板不该继续盖在别的窗口上。
        /// 主播模式（遮罩必须常驻）与悬浮层预览为例外；侧车读不到前台状态时不隐藏（fail-open）。
        /// /
        pub overlay_hide_when_unfocused: bool,
        /// 我方回合开始时任务栏闪烁提醒
        pub notify_turn_flash: bool,
        /// 切换悬浮层的全局热键；空字符串=禁用
        pub hotkey_toggle_overlay: String,
        /// 锁定 / 解锁鼠标穿透（O5）；空字符串=禁用
        pub hotkey_toggle_lock: String,
        /// 逐面板显隐（O5）：我方卡组 / 对手 / 战棋 / 竞技场；空字符串=禁用
        pub hotkey_panel_deck: String,
        pub hotkey_panel_opp: String,
        pub hotkey_panel_bg: String,
        pub hotkey_panel_arena: String,
        /// 切换到卡组库里的下一套卡组；空字符串=禁用
        pub hotkey_next_deck: String,
        /// 常驻托盘图标（r15 U3）；false 时不建托盘，`minimize_to_tray` 随之被纠正为 false
        pub tray_resident: bool,
        /// 关闭主窗口时最小化到托盘而非退出（需同时开启 trayResident）
        pub minimize_to_tray: bool,
        /// 启动时直接最小化到托盘（需同时开启关窗最小化到托盘 minimizeToTray）
        pub start_minimized: bool,
        /// 开机自启
        pub auto_launch: bool,
        /// 监听剪贴板中的卡组码
        pub clipboard_watch: bool,
        /// 主窗藏在托盘时识别到卡组码发系统通知（r15 R14；默认开，同一卡组码只发一次）
        pub clipboard_notify: bool,
        /// 启动后检查 GitHub Releases 更新
        pub check_updates: bool,
        /// 好友挑战（GT_VS_FRIEND）对局是否计入战绩；默认记录
        pub record_friendly_matches: bool,
        /// 保存本机对局日志片段，用于逐回合复盘；关闭后保留已有片段。
        pub save_replay_snippets: bool,
        /// HDT 式独立面板窗口（双屏）；开启时隐藏全屏悬浮层（主播模式遮罩除外）
        pub extra_windows: bool,
        /// 我方卡组独立窗口 bounds
        pub extra_win_deck_bounds: ExtraWinBounds,
        /// 对手独立窗口 bounds
        pub extra_win_opp_bounds: ExtraWinBounds,
        /// 战棋独立窗口 bounds
        pub extra_win_bg_bounds: ExtraWinBounds,
        /// 竞技场独立窗口 bounds
        pub extra_win_arena_bounds: ExtraWinBounds,
        /// 对局自动联动 OBS 录制（obs-websocket v5）
        pub obs_enabled: bool,
        /// OBS WebSocket 地址
        pub obs_url: String,
        /// OBS WebSocket 密码（可空）
        pub obs_password: String,
        /// 允许连接非本机 OBS 地址（A-18）。默认 false：密码会派生鉴权材料发往对端，
        /// 非 loopback 地址必须用户显式 opt-in 才连；未开时状态页给 hs.obsRemoteBlocked 提示。
        /// /
        pub obs_allow_remote: bool,
        /// 我方回合开始时播放轻提示音
        pub turn_sound: bool,
        /// 回合提示音量 0.1-1
        pub turn_sound_volume: f64,
        /// Twitch 聊天机器人开关
        pub twitch_enabled: bool,
        /// Twitch 频道名（不含 #）
        pub twitch_channel: String,
        /// Twitch 机器人登录名。空则回退为频道名。
        /// bot 账号与频道不同名时必须填写，否则 IRC NICK 对不上 Token。
        /// /
        pub twitch_nick: String,
        /// Twitch OAuth token。内存中是明文；落盘经 Electron safeStorage 加密
        /// （settings.json 里为 safeStorage:v1: 前缀）。加密不可用时才可能仍是明文。
        /// /
        pub twitch_oauth: String,
        /// OBS 浏览器源 HTTP 服务开关
        pub http_overlay_enabled: bool,
        /// OBS 浏览器源监听端口（仅 127.0.0.1）
        pub http_overlay_port: i64,
        /// 联网拉取 Firestone 公开环境统计（默认开启）
        pub cloud_stats_enabled: bool,
        /// 演示模式（D5）：内置 data/meta-stats.json 是 `_sample: true` 的合成占位数。
        /// 默认关闭——云统计关掉时宁可空着留换建议与胜率，也不拿伪造数字上屏；
        /// 只有用户显式打开本开关（截图 / 演示）才让样本数据参与显示。
        /// /
        pub meta_demo_mode: bool,
        /// 出网代理（M4）：system=跟随系统（默认）；direct=不走代理；manual=用 proxyUrl。
        /// 「跟随系统」在 Windows 上按系统代理设置逐个请求地址取代理（WinHTTP，IR2-D-02）：自动检测（WPAD）→
        /// 设置脚本（PAC）→ 固定代理（ProxyServer，按 ProxyOverride 绕过）→ 直连；自动来源成功即以脚本结果为准，
        /// 全不可用才回落固定代理；本机地址恒直连。进程设了 HTTP(S)_PROXY / ALL_PROXY 时以环境变量为准；
        /// 其它平台只认环境变量。仍连不上时选 manual。
        /// /
        pub proxy_mode: ProxyMode,
        /// 手动代理地址，如 http://127.0.0.1:7890 / socks5://127.0.0.1:1080；仅 proxyMode=manual 生效
        pub proxy_url: String,
        /// 国服官网卡库兜底（WP-4F / F1-08，缺省关闭）：HearthstoneJSON 卡图连不上时，
        /// 按卡名去国服官网卡牌浏览器取中文整卡图；只发卡名，不发账号 / 设备 / 对局信息
        pub cn_cards_fallback: bool,
        /// 构筑云统计段位切片（白名单）
        pub constructed_rank: ConstructedRankSlice,
        /// 构筑云统计时间窗（白名单）
        pub constructed_time: ConstructedTimeSlice,
        /// 战棋英雄统计 MMR 切片（白名单）
        pub bg_mmr_slice: BgMmrSlice,
        /// 战棋英雄统计时间窗（白名单）
        pub bg_time_slice: BgTimeSlice,
        /// 竞技场云统计时间窗（白名单五档，见 hm-data `cloud::slices::ARENA_TIME_SLICES`）
        pub arena_time_slice: ArenaTimeSlice,
        /// 实验性只读内存侧车（unityspy 风格）。
        /// 只读进程内存、不注入、不修改游戏；默认开启。
        /// /
        pub memory_reader_enabled: bool,
        /// 主播模式：悬浮层在游戏画面对手名位置盖不透明遮罩贴片，
        /// 并对广播 state / 战绩 IPC 中的对手名脱敏（底层存储不动）。
        /// /
        pub streamer_mode: bool,
        /// 主播遮罩整局常驻；false = 仅对局开始约 20 秒（覆盖 VS 加载画面时段）
        pub streamer_mask_always: bool,
        /// 主播遮罩位置（屏幕比例 0–1，分辨率无关）；{-1,-1} 表示用默认位置
        pub overlay_pos_streamer_mask: OverlayRatioPos,
        /// 战棋排行榜遮罩位置（屏幕比例 0–1）；{-1,-1} 表示用默认位置
        pub overlay_pos_streamer_mask_bg: OverlayRatioPos,
        // ───── 外观 / 皮肤（FINAL-SPEC v1.1 §7.5，全部扁平键：assertDataSettingsKnown 只认扁平） ─────
        /// 当前主题预设 id；`custom:<slug>` 表示用户槽，故是 str 而非 enum
        pub skin_preset: String,
        /// 基底明暗；light 时 html[data-base="light"] 生效，悬浮层 alpha 由 JS 钳 ≥.55。
        /// `auto` = 跟随系统深浅色，由渲染层在注入 token 前解析成 dark / light。
        /// /
        pub skin_base: SkinBase,
        /// 背景：纯色或图片，二选一
        pub skin_bg_mode: SkinBgMode,
        /// 纯色背景色（#rgb / #rrggbb / #rrggbbaa）
        pub skin_bg_color: String,
        /// 图片背景：`asset:<file>`（随包只读）或 userData/skins 下的 file:// 路径；空串 = 未设置
        pub skin_bg_image: String,
        /// 底图色罩强度 .3–.9（三处同值：简单层 range / SETTING_NUM_RANGES / 高级层 image.mask）
        pub skin_bg_mask: f64,
        /// 底图模糊 0–20px；只作用于底图自身，不模糊游戏画面
        pub skin_bg_blur: f64,
        /// 底图铺法
        pub skin_bg_fit: SkinBgFit,
        /// 强调色（全产品唯一强调色）
        pub skin_accent: String,
        /// 职业色表：WoW 职业色 / 卡框色
        pub skin_class_scheme: SkinClassScheme,
        /// 色盲方案：替换 ok / err / sample 三色（warn 按方案例外处理）
        pub skin_semantic_scheme: SkinSemanticScheme,
        /// 高级层 token JSON（≤64KB）；只在 validateSkin.ok 时落盘
        pub skin_advanced_json: String,

        // ───── 引导与提示（§5.2 / §6.13） ─────
        /// 五步就绪旅程是否走完；老用户由 v2→v3 迁移置 true
        pub onboarding_done: bool,
        /// 就绪旅程当前步 0–5
        pub onboarding_step: i64,
        /// 信息量档位；老用户由 v2→v3 迁移落 'expert'（不改现状）
        pub ui_mode: UiMode,
        /// 首启信息量改写前的设置快照（≤16 KB，按 UTF-8 字节计），供「恢复上次设置」回滚
        pub prev_settings_snapshot: String,
        /// 悬浮层教练提示已展示次数 0–9。
        /// **只由主进程经 IPC `overlayHintShown()` 自增**：悬浮层不在写入白名单里（§7.5）。
        /// /
        pub overlay_hints_seen: i64,
        /// 更新横幅「永久关闭」记住的版本号
        pub last_seen_version: String,

        // ───── WP-4C：战棋随从 / 种族置顶（F1-05） ─────
        /// 跨局记住的置顶随从（cardId）；`bgPinsRemember` 为 false 时恒空（置顶只在本局内存里）
        pub bg_pinned_minions: Vec<String>,
        /// 跨局记住的置顶种族（`MURLOC` / `MECH` …）；同上
        pub bg_pinned_races: Vec<String>,
        /// 置顶跨局记住（缺省 false = 只在本局有效）
        pub bg_pins_remember: bool,

        /// 磁盘 settings.json 版本。缺省视为 v1（历史无版本文件）。
        /// 由主进程迁移管线维护，渲染进程不可写。
        /// /
        pub settings_version: i64,

        // ───── r15 外审 UI2：主窗几何（隐藏键，宿主专用） ─────
        /// 主窗位置与内尺寸（逻辑像素；x/y=-1 表示按主屏工作区居中）。宿主另存外框左上角物理像素 px / py
        /// 与显示器布局指纹 sig（契约不列）；布局变了退回居中
        pub main_win_bounds: ExtraWinBounds,

        // ───── 备份占用上限（用户 2026-10-11 裁定） ─────
        /// `backups/` 下备份包的占用上限（GB，0 = 不限，0–200，步长 0.5；出厂 2）。超出时宿主先自动清理较旧的
        /// 自动备份（清除前 / 恢复前 / 撤销恢复留下的，每类保留最新一份）；手动备份从不自动删，仍超限由主窗弹窗请用户选择删除
        pub backup_quota_gb: f64,
    }
}

impl Default for AppSettings {
    /// 照抄 `archive/electron-ts:src/main/settings.ts` 的 `defaultSettings('en-US')`。
    ///
    /// `lang` 在 TS 侧按 OS locale 选 zh-CN / en-US；Rust 侧的 `Default` 没有 locale
    /// 可读，取 `ZhCn`（与 `Lang::default()` 一致），真实值由 hm-app 启动时按系统
    /// locale 覆盖。其余每一项都与 TS 逐字相同——`settingsMigrate` 的 v2→v3 迁移
    /// 与「普通模式外壳」的模块开关口径都依赖它。
    fn default() -> Self {
        AppSettings {
            lang: Lang::ZhCn,
            overlay_enabled: true,
            overlay_preview: false,
            overlay_scale: 1.0,
            overlay_opacity: 0.94,
            overlay_font_scale: 1.0,
            click_through_locked: false,
            // 模块开关按 uiMode='normal' 落，口径单源 shared/uiMode.uiModeShowPatch
            show_opponent_panel: true,
            show_secrets: true,
            show_opp_hand_markers: true,
            show_counters: false,
            counter_modes: default_counter_modes(),
            show_grave: true,
            show_timer: true,
            show_opp_deck_guess: true,
            overlay_show_drawn: true,
            overlay_draw_odds: true,
            show_effects: false,
            show_play_order: false,
            show_bg_panel: true,
            show_discover: false,
            show_session: true,
            auto_detect_deck: true,
            hs_path: String::new(),
            overlay_pos_deck: OverlayPixelPos {
                x: -1.0,
                y: -1.0,
                anchor: None,
            },
            overlay_pos_opp: OverlayPixelPos {
                x: -1.0,
                y: -1.0,
                anchor: None,
            },
            overlay_pos_bg: OverlayPixelPos {
                x: -1.0,
                y: -1.0,
                anchor: None,
            },
            overlay_pos_arena: OverlayPixelPos {
                x: -1.0,
                y: -1.0,
                anchor: None,
            },
            overlay_pos_mulligan: OverlayPixelPos {
                x: -1.0,
                y: -1.0,
                anchor: None,
            },
            overlay_pos_opp_hand_markers: OverlayPixelPos {
                x: -1.0,
                y: -1.0,
                anchor: None,
            },
            overlay_size_deck: OverlaySize { w: 280.0, h: -1.0 },
            overlay_size_opp: OverlaySize { w: 280.0, h: -1.0 },
            overlay_hide_when_unfocused: true,
            notify_turn_flash: true,
            // 读老文件缺键时回落的冻结出厂值；全新安装由 hm-app `first_run_overrides` 置空（IR2-J-12：
            // 出厂不设任何全局热键，Alt+H 会吞掉 Office / 浏览器的同名快捷键）
            hotkey_toggle_overlay: "Alt+H".to_string(),
            // 热键组（O5）：除整层开关外默认全空——全局热键会抢占系统按键
            hotkey_toggle_lock: String::new(),
            hotkey_panel_deck: String::new(),
            hotkey_panel_opp: String::new(),
            hotkey_panel_bg: String::new(),
            hotkey_panel_arena: String::new(),
            hotkey_next_deck: String::new(),
            tray_resident: true,
            minimize_to_tray: true,
            start_minimized: false,
            auto_launch: false,
            clipboard_watch: false,
            clipboard_notify: true,
            check_updates: false,
            record_friendly_matches: true,
            save_replay_snippets: true,
            extra_windows: false,
            extra_win_deck_bounds: ExtraWinBounds {
                x: -1.0,
                y: -1.0,
                w: 300.0,
                h: 600.0,
            },
            extra_win_opp_bounds: ExtraWinBounds {
                x: -1.0,
                y: -1.0,
                w: 300.0,
                h: 600.0,
            },
            extra_win_bg_bounds: ExtraWinBounds {
                x: -1.0,
                y: -1.0,
                w: 300.0,
                h: 600.0,
            },
            extra_win_arena_bounds: ExtraWinBounds {
                x: -1.0,
                y: -1.0,
                w: 300.0,
                h: 600.0,
            },
            obs_enabled: false,
            obs_url: "ws://127.0.0.1:4455".to_string(),
            obs_password: String::new(),
            obs_allow_remote: false,
            turn_sound: false,
            turn_sound_volume: 0.5,
            twitch_enabled: false,
            twitch_channel: String::new(),
            twitch_nick: String::new(),
            twitch_oauth: String::new(),
            http_overlay_enabled: false,
            http_overlay_port: 9666,
            cloud_stats_enabled: true,
            meta_demo_mode: false,
            proxy_mode: ProxyMode::System,
            proxy_url: String::new(),
            cn_cards_fallback: false,
            constructed_rank: ConstructedRankSlice::LegendDiamond,
            constructed_time: ConstructedTimeSlice::LastPatch,
            bg_mmr_slice: BgMmrSlice::Mmr100,
            bg_time_slice: BgTimeSlice::LastPatch,
            arena_time_slice: ArenaTimeSlice::LastPatch,
            memory_reader_enabled: true,
            streamer_mode: false,
            streamer_mask_always: false,
            overlay_pos_streamer_mask: OverlayRatioPos { x: -1.0, y: -1.0 },
            overlay_pos_streamer_mask_bg: OverlayRatioPos { x: -1.0, y: -1.0 },
            // 皮肤出厂值与 shared/skin.SKIN_SETTING_DEFAULTS（「恢复默认外观」吃那一份）同值：
            // 本段 ↔ 出厂设置夹具由 hm-app settings_compat 锁，TS 常量 ↔ 夹具由
            // src/test/sharedModules.test「IR-G3-02 ③」锁
            skin_preset: "linked".to_string(),
            skin_base: SkinBase::Light,
            skin_bg_mode: SkinBgMode::Color,
            skin_bg_color: "#f4f3ef".to_string(),
            skin_bg_image: String::new(),
            skin_bg_mask: 0.55,
            skin_bg_blur: 6.0,
            skin_bg_fit: SkinBgFit::Cover,
            skin_accent: "#3568d4".to_string(),
            skin_class_scheme: SkinClassScheme::Wow,
            skin_semantic_scheme: SkinSemanticScheme::Default,
            skin_advanced_json: "{}".to_string(),
            onboarding_done: false,
            onboarding_step: 0,
            ui_mode: UiMode::Normal,
            prev_settings_snapshot: "{}".to_string(),
            overlay_hints_seen: 0,
            last_seen_version: String::new(),
            bg_pinned_minions: Vec::new(),
            bg_pinned_races: Vec::new(),
            bg_pins_remember: false,
            settings_version: CURRENT_SETTINGS_VERSION,
            main_win_bounds: ExtraWinBounds {
                x: -1.0,
                y: -1.0,
                w: 1000.0,
                h: 700.0,
            },
            backup_quota_gb: 2.0,
        }
    }
}

/// 磁盘 settings.json 的当前版本（`archive/electron-ts:src/main/settingsMigrate.ts` 的 `CURRENT_SETTINGS_VERSION`）。
pub const CURRENT_SETTINGS_VERSION: i64 = 3;

/// 回合提示音量 [`AppSettings::turn_sound_volume`] 的下限（TS `TURN_CHIME_VOLUME_MIN`）。单一来源：宿主设置净化
/// （`hm_domain::settings_rules::SETTING_NUM_RANGES` 的 `turnSoundVolume` 行）与 `hm-ui` 悬浮层提示音夹取
/// （`overlay/chime.rs`）都引用这里，改值两边同步生效。
pub const TURN_CHIME_VOLUME_MIN: f64 = 0.1;

/// 回合提示音量的上限（同 [`TURN_CHIME_VOLUME_MIN`] 的两处引用点）。
pub const TURN_CHIME_VOLUME_MAX: f64 = 1.0;

/* ═════════════════════════ 战绩 / 统计 / 卡组库 / 竞技场 ═════════════════════════ */

contract! {
    /// 对局中打出的牌（写入战绩时已解析好 name）。
    pub struct MatchPlayedCard {
        pub card_id: String,
        pub name: String,
        pub count: i64,
    }
}

/// `MatchTimelinePlay.side`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub enum MatchSide {
    #[default]
    #[serde(rename = "me")]
    Me,
    #[serde(rename = "opp")]
    Opp,
}

contract! {
    /// 逐次打出（不是聚合计数）。旧记录可能缺失。
    pub struct MatchTimelinePlay {
        pub turn: i64,
        pub side: MatchSide,
        pub card_id: String,
        pub name: String,
    }
}

contract! {
    /// 一条战绩。
    pub struct MatchRecord {
        pub ts: i64,
        /// 日志会话目录 + CREATE_GAME 时间组成的稳定键，用于冷启动追赶幂等
        #[serde(skip_serializing_if = "Option::is_none")]
        pub source_key: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub game_type: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub format_type: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub scenario_id: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_class: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_class: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_name: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_name: Option<String>,
        pub result: String,
        pub turns: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub deck_name: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub deck_code: Option<String>,
        pub duration_sec: i64,
        /// 我方本局打出的牌；旧记录可能缺失
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_played: Option<Vec<MatchPlayedCard>>,
        /// 对手本局打出的牌；旧记录可能缺失
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_played: Option<Vec<MatchPlayedCard>>,
        /// 构筑对局逐次打出；缺省=旧记录未采集，空数组=已采集但无打出
        #[serde(skip_serializing_if = "Option::is_none")]
        pub timeline: Option<Vec<MatchTimelinePlay>>,
        /// 用户笔记（文字版战斗回顾）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub note: Option<String>,
        /// 战棋：我方最终名次（1–8）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub bg_place: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub bg_hero_card_id: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub bg_hero_name: Option<String>,
        /// 战棋：终局时内存侧车读到的 MMR；缺省表示未读到
        #[serde(skip_serializing_if = "Option::is_none")]
        pub bg_rating: Option<i64>,
        /// 战棋：终局时上次战斗双方阵容（喂模拟器）；旧记录缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub bg_last_combat: Option<MatchBgCombat>,
        /// 构筑：终局时内存侧车读到的段位；缺省表示未读到
        #[serde(skip_serializing_if = "Option::is_none")]
        pub rank: Option<RankMedal>,
        /// 开局先后手；旧记录或缺证据时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub coin_play: Option<CoinPlay>,
        /// 对手原型（WP-4A / F1-03）：结算时按本地原型库判定写入；历史记录离线回填（带 `backfilled`）。
        /// 旧记录、非构筑 PvP、证据不足或并列时缺省
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub opp_archetype: Option<MatchOppArchetype>,
        /// WP-4B（F1-02）：我方调度记录（起手 / 换掉 / 调度后 / 后手）；构筑对局才有，
        /// 旧记录与战棋缺省（R2：旧战绩照读）
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub mulligan: Option<MatchMulligan>,
        /// WP-4C（F1-07）：战棋饰品 / 黑暗赠礼的选择记录（本机统计的来源）；旧记录与非战棋局缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub bg_offer_picks: Option<Vec<MatchBgOfferPick>>,
        /// 本构建不认识的字段（新构建写入的，IR-C-04）：读入时原样收下，快照压缩 / WAL / 归档回写时
        /// 原样写出，回退旧构建不再把新字段整批剥掉。**不是契约字段**（TS 侧没有），`ts-export` 下跳过；
        /// 空映射序列化后不占任何键。本字段须留在结构体最后。
        #[serde(flatten)]
        #[cfg_attr(feature = "ts-export", ts(skip))]
        pub extra: serde_json::Map<String, serde_json::Value>,
    }
}

contract! {
    /// 胜负桶。
    pub struct MatchSummaryBucket {
        pub w: i64,
        pub l: i64,
        pub tied: i64,
        pub total: i64,
    }
}

contract! {
    /// 筛选面（`MatchSummary.facets`）。
    pub struct MatchSummaryFacets {
        pub game_types: Vec<String>,
        pub my_classes: Vec<String>,
        pub format_types: Vec<String>,
        pub months: Vec<String>,
        pub opp_classes: Vec<String>,
    }
}

contract! {
    /// 战棋英雄统计（`MatchSummary.bg.heroes` 的值形状）。
    pub struct MatchSummaryBgHero {
        pub name: String,
        pub games: i64,
        pub place_n: i64,
        pub place_sum: i64,
        pub top4: i64,
        pub top1: i64,
        /// IR-B-06：前二的场次（只在 Duo 桶的英雄里填，Duo 以前二为胜）
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub top2: Option<i64>,
    }
}

contract! {
    /// 战棋汇总（`MatchSummary.bg`）。
    pub struct MatchSummaryBg {
        pub games: i64,
        pub place_n: i64,
        pub place_sum: i64,
        pub top4: i64,
        pub top1: i64,
        /// 名次墙（索引 0..7 = 第 1..8 名的场次），服务端全量口径；
        /// 缺省时渲染层退回本地已加载记录并在提示里标明样本范围（R-18）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub places: Option<Vec<i64>>,
        pub heroes: IndexMap<String, MatchSummaryBgHero>,
        /// 前二的场次（B3-11：只在 Duo 桶里填，Duo 以前二为胜）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub top2: Option<i64>,
    }
}

/// `MatchSummary.scope`（D4）：统计范围。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub enum MatchSummaryScope {
    /// 仅活动集
    #[serde(rename = "active")]
    Active,
    /// 含已归档历史
    #[serde(rename = "all")]
    All,
}

/* ───────────── WASM 批 1：分桶条与分享图的展示投影（宿主从摘要派生） ───────────── */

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

contract! {
    /// 战棋名次指标（TS `src/shared/matchInsights.ts` 的 `bgPlaceHeadline`）：单人桶有名次时取单人，
    /// 否则取 Duo 桶。
    pub struct BgPlaceHeadlineVM {
        /// 场均名次
        pub avg: f64,
        /// 单人前四率 / Duo 前二率，0–100 整数
        pub rate: i64,
        /// 有名次的局数
        pub n: i64,
        pub duo: bool,
        /// `avg` 的色档（r10 补缺：指标卡④ 的形状通道，TS `placeShape`）；宿主恒给
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub avg_tone: Option<PlaceTone>,
    }
}

contract! {
    /// 分享图下半幅（只有战棋局时）的一行英雄（TS `appMatches/share.ts` 的 `drawBgLowerHalf`）。
    pub struct MatchShareBgHeroVM {
        pub name: String,
        pub games: i64,
        /// 场均名次
        pub avg: f64,
        /// 前四率（Duo 前二率），0–100 整数
        pub rate: i64,
        /// 过半（≥50）画绿条，否则红条（分享图这一栏不设中档）
        pub good: bool,
    }
}

contract! {
    /// 分享图（M-10，TS `appMatches/share.ts` 的 `buildShareImageDataUrl`）要画的数字，WASM 批 1 起由宿主
    /// 从同一份摘要派生；渲染层只管绘制、日期格式与取词。
    pub struct MatchShareCardVM {
        /// 非战棋胜率 0–100（平局不进分母，无胜负记 0）
        pub rate: i64,
        /// 战棋局数（单人 + Duo）
        pub bg_games: i64,
        /// 只有战棋局（非战棋 0 局且战棋有局）：两块大数写「—」，下半幅换成战棋内容
        pub bg_only: bool,
        /// 战棋名次指标；单人、Duo 都没有名次时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub bg_head: Option<BgPlaceHeadlineVM>,
        /// 分职业前 5（按局数降序，同局数保持摘要顺序）
        pub classes: Vec<WlBarRowVM>,
        /// 最近 8 个月（月份升序）
        pub months: Vec<WlBarRowVM>,
        /// 只有战棋局时：英雄按局数前 5（只算有名次的英雄，桶随 `bgHead.duo` 取 Duo 或单人）；否则为空
        pub bg_heroes: Vec<MatchShareBgHeroVM>,
        /// 只有战棋局时：名次墙（单人 8 档 / Duo 4 档，缺档补 0）；否则为空
        pub bg_places: Vec<i64>,
        /// 名次墙的胜线（单人前四 = 4 / Duo 前二 = 2）：名次大于它的柱子画红
        pub bg_win_cut: i64,
        /// `rate` 的色阶（r10 补缺：战绩页指标卡① 胜率大数的形状 / 颜色通道，TS `renderMatchMetrics` 的
        /// `wrShape` / `wrTone`）；宿主恒给
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub rate_tone: Option<WrTone>,
        /// 胜率样本少（非战棋有局且分出胜负的局数 < 200，§3.6）：指标卡① 副行叠 ○「样本 n」（r10 补缺，
        /// TS `renderMatchMetrics`）；宿主恒给
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub low_sample: Option<bool>,
    }
}

/* ───────────── WASM 批 2：战绩页的逐局序列与图表数值（宿主从摘要同一份筛选范围派生） ───────────── */

contract! {
    /// 段位折线上的一个点（WASM 批 2）。
    pub struct MatchRankPointVM {
        pub ts: i64,
        /// 折线分（TS `matchRankScore`）：非传说 = StarLevel 1–50，传说 = 20051 − 名次（恒高于任何非传说）
        pub score: i64,
        /// 数据表与提示使用可读段位；不向用户暴露折线内部的排序分。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub label: Option<RankLabelVM>,
    }
}

contract! {
    /// 段位折线（WASM 批 2；TS `appMatches/charts.ts` 的 `renderRankSparkline`，打分与标注按 IR2-C-01 的
    /// StarLevel 口径）：只取天梯（`GT_RANKED`）的标准 / 狂野局与缺赛制的旧记录（IR2-I-02），只画一个赛制
    /// （IR-E-10）——最近一局所在赛制不足 2 点时改画「自己最近一局」最晚、且点数够的那个（IR-E-10-r1）。
    /// 输入是摘要的全部筛选范围（不再只看渲染层已加载的页）。
    pub struct MatchRankSeriesVM {
        /// 画的赛制（`FT_STANDARD` / `FT_WILD`；缺赛制的旧记录为空串）
        pub format: String,
        /// 最近一局有段位的天梯局所在赛制；与 `format` 不同即改画（说明行用 `matches.rankTrendFallback`）
        pub latest_format: String,
        /// 其余赛制的点数（> 0 时写说明行：`matches.rankTrendOtherFormats` / `matches.rankTrendFallback`）
        pub other_formats: i64,
        /// 本赛制超出点数上限（2000）而没下发的更早点数；0 = 全部下发
        pub omitted: i64,
        /// 按时间升序；少于 2 个点时不画（整块收起）
        pub points: Vec<MatchRankPointVM>,
        /// 末点的段位标注；没有点时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub last: Option<RankLabelVM>,
    }
}

contract! {
    /// MMR 曲线上的一个点（一局结算时侧车读到的分）。
    pub struct MatchRatingPointVM {
        pub ts: i64,
        pub rating: i64,
    }
}

contract! {
    /// 一条 MMR 曲线的首末 / 区间变化 / 最低最高（TS `src/shared/matchInsights.ts` 的 `ratingSeriesStats`）。
    pub struct MatchRatingStatsVM {
        pub first: i64,
        pub last: i64,
        /// `last − first`（界面写带符号整数：+86 / -50 / 0）
        pub delta: i64,
        pub min: i64,
        pub max: i64,
    }
}

contract! {
    /// 一条战棋 MMR 曲线（WASM 批 2）。
    pub struct MatchRatingCurveVM {
        /// 超出点数上限（2000）而没下发的更早点数；0 = 全部下发
        pub omitted: i64,
        /// 按时间升序；少于 2 个点时不画
        pub points: Vec<MatchRatingPointVM>,
        /// 按下发的点算；没有点时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub stats: Option<MatchRatingStatsVM>,
    }
}

contract! {
    /// 战棋 MMR 曲线（WASM 批 2；TS `matchInsights.ts` 的 `bgRatingSeries`）：单人 / Duo 是两套分（B3-11），
    /// 各一条；没读到分（缺省 / ≤ 0）的局跳过。
    pub struct MatchBgRatingSeriesVM {
        pub solo: MatchRatingCurveVM,
        pub duo: MatchRatingCurveVM,
    }
}

contract! {
    /// 月度趋势图的一条纵轴刻度（TS `appMatches/charts.ts` 的 `trendTicks`）。
    pub struct TrendTickVM {
        /// 距柱图顶的比例：0 = 顶（`max`）、1 = 底（0）
        pub frac: f64,
        /// 刻度值（场次）
        pub value: i64,
    }
}

contract! {
    /// 月度趋势图的一根柱（TS `renderMatchTrend`）：柱高 = 场次，柱内按负 / 平 / 胜分段。
    pub struct MatchMonthBarVM {
        /// `YYYY-MM`
        pub ym: String,
        pub w: i64,
        pub l: i64,
        pub tied: i64,
        pub total: i64,
        /// 胜率百分数 0–100（平局不进分母，无胜负记 0）
        pub rate: i64,
        /// 柱高占纵轴的百分数：`max(6, round(total / max × 100))`
        pub height_pct: i64,
        /// 与上一根柱不同年（跨年首月）：标签补「'YY」
        pub year_mark: bool,
    }
}

contract! {
    /// 月度趋势图（WASM 批 2；TS `renderMatchTrend` + `trendTicks`）：只算非战棋局（摘要 `months` 同口径）。
    pub struct MatchMonthTrendVM {
        /// 纵轴上限 = 最多那个月的场次（至少 1）；没有月份时为 0
        pub max: i64,
        /// 纵轴刻度（顶 → 底）；没有月份时为空
        pub ticks: Vec<TrendTickVM>,
        /// 按月份升序；为空时写「暂无统计数据」
        pub bars: Vec<MatchMonthBarVM>,
    }
}

contract! {
    /// 只有战棋局时顶部的战棋四格（WASM 批 2；TS `appMatches/charts.ts` 的 `renderBgOnlyMetrics`，IR2-E-23）：
    /// 单人桶有局时看单人（前四率），否则看 Duo 桶（前二率）。**选桶按「有局」**，与分享图 / 指标卡④ 的
    /// `bgPlaceHeadline`（按「有名次」）不完全同一，照 TS 原样保留。
    pub struct MatchBgOnlyMetricsVM {
        /// 看的是 Duo 桶（标签随之换成 Duo 局数 / 前二率）
        pub duo: bool,
        /// 局数
        pub games: i64,
        /// 看单人桶时另有的 Duo 局数（局数副行注明）；看 Duo 桶时为 0
        pub duo_extra: i64,
        /// 有名次的局数
        pub place_n: i64,
        /// 场均名次；没有名次时缺省（写「—」）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub avg: Option<f64>,
        /// 前四率（Duo 前二率），0–100 整数；没有名次时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub rate: Option<i64>,
        /// 最佳名次（名次墙第一个非零档；没有名次墙时有第一名记 1）；判不出时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub best: Option<i64>,
        /// `avg` 的色档（r10 补缺：TS `placeShape`）；`avg` 缺省时缺省
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub avg_tone: Option<PlaceTone>,
    }
}

contract! {
    /// 战绩汇总（`get-match-summary` IPC）。
    ///
    /// TS：`interface MatchSummary extends MatchSummaryBucket`——父字段在此平铺。
    pub struct MatchSummary {
        // ── MatchSummaryBucket ──
        // IR-H2-04：w / l / tied / total 与 months / byCoin / byDuration / byClass / vsClass / streak
        // 只统计非战棋局（战棋前四不算胜）；战棋只进 bg / bgDuo。全部局数 = total + bg.games + bgDuo.games。
        // （用行注释而不是 `///`：doc 注释会进 ts-rs 生成物。）
        pub w: i64,
        pub l: i64,
        pub tied: i64,
        pub total: i64,
        // ── 自有字段 ──
        pub by_class: IndexMap<String, MatchSummaryBucket>,
        pub vs_class: IndexMap<String, MatchSummaryBucket>,
        pub months: IndexMap<String, MatchSummaryBucket>,
        /// 先后手（只计写入了 coinPlay 的记录）
        pub by_coin: IndexMap<String, MatchSummaryBucket>,
        /// 时长桶 short / mid / long
        pub by_duration: IndexMap<String, MatchSummaryBucket>,
        // `byDeck` / `byDeckList` / `deckListKeys` 随 IR-G1c-11 删除：渲染层从没读过（按卡组的战绩走
        // `get-deck-stats`，同牌表并桶在那边做），每次拉摘要都白算、白传一遍全部卡组码。
        pub facets: MatchSummaryFacets,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub first_ts: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub last_ts: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub streak: Option<StreakVM>,
        /// 战棋单人局（B3-11 起不含 Duo）
        pub bg: MatchSummaryBg,
        /// 战棋 Duo 局（B3-11）：4 队、名次 1–4、以前二为胜；`places` 长 4，`top4` 即全部有名次的局，
        /// 胜场看 `top2`。没有 Duo 局时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub bg_duo: Option<MatchSummaryBg>,
        /// 统计范围（D4）；缺省按 `active` 解读
        #[serde(skip_serializing_if = "Option::is_none")]
        pub scope: Option<MatchSummaryScope>,
        /// WP-4B（F1-02）：留牌统计（卡组 × 对阵职业）；筛选范围内没有带调度记录的对局时缺省
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub mulligan: Option<MulliganSummary>,
        /// 分享图要画的数字（WASM 批 1）：`get-match-summary` 回包由宿主从本摘要派生附上；
        /// 存储层的摘要本体（与金标）不带
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub share_card: Option<MatchShareCardVM>,
        /// 段位折线（WASM 批 2）：`get-match-summary` 回包由宿主按本摘要的筛选范围派生附上（恒给）；
        /// 存储层的摘要本体（与金标）不带，下同
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub rank_series: Option<MatchRankSeriesVM>,
        /// 战棋 MMR 曲线（WASM 批 2，恒给）
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub bg_rating_series: Option<MatchBgRatingSeriesVM>,
        /// 月度趋势图的柱与刻度（WASM 批 2，恒给；由 `months` 派生）
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub month_trend: Option<MatchMonthTrendVM>,
        /// 筛选下拉的选项（WASM 批 2，恒给）：`facets` 全集并上本次查询的选中值（不在全集里时补进去再排序，
        /// 免得下拉把当前选中值清掉，R-05）
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub filter_options: Option<MatchSummaryFacets>,
        /// 只有战棋局时顶部的战棋四格（WASM 批 2）：非战棋 0 局且所选战棋桶有局时给，否则缺省
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub bg_only_metrics: Option<MatchBgOnlyMetricsVM>,
        /// 「分桶统计」四宫格的展示行（r10 补缺，恒给）：分职业 / 对阵职业 / 先后手 / 时长，行序、胜率、色阶、
        /// 低样本由宿主从 `byClass` / `vsClass` / `byCoin` / `byDuration` 派生
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub bar_rows: Option<MatchBarRowsVM>,
        /// 战棋统计卡的总览 / 名次墙 / 英雄表（r10 补缺，恒给）：场均与百分比由宿主从 `bg` / `bgDuo` 派生；
        /// 两桶都缺省时整卡收起
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub bg_stats: Option<MatchBgStatsVM>,
    }
}

/* ───────────── WP-4B：调度记录与留牌统计（F1-02） ───────────── */

/// `MatchMulliganCard.advice`：调度那一刻云端留牌数据给出的建议。
///
/// 口径与悬浮层留牌徽章同源（`src/shared/overlay/panel.ts` 的 `mullKeepTone` /
/// `mullKeepAdviceTrusted`）：留牌率 ≥55 建议留、≤45 建议换、其余中性；数据不可信（演示样本 /
/// 跨原型聚合 / 未标可靠 / 无样本数 / 非切片补回）时不给建议。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub enum MulliganAdvice {
    #[serde(rename = "keep")]
    Keep,
    #[serde(rename = "swap")]
    Swap,
    #[serde(rename = "mid")]
    Mid,
}

contract! {
    /// 调度记录里的一张牌（WP-4B，F1-02）。
    pub struct MatchMulliganCard {
        pub card_id: String,
        /// 写入战绩时解析好的卡名（同 `MatchPlayedCard.name`）
        pub name: String,
        /// 只在 `initial` 里填：调度时的云端建议；没有可信建议时缺省
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub advice: Option<MulliganAdvice>,
    }
}

contract! {
    /// 我方调度记录（WP-4B，F1-02）：`MatchRecord.mulligan`。
    ///
    /// 列表都不含幸运币（后手由 `coin` 表达）；同名多张各占一项。
    pub struct MatchMulligan {
        /// 调度前的起手，按发牌顺序
        pub initial: Vec<MatchMulliganCard>,
        /// 换掉的牌（`initial` 的子序列）
        pub replaced: Vec<MatchMulliganCard>,
        /// 调度后的手牌：留下的起手 + 换入的牌
        #[serde(rename = "final")]
        pub final_hand: Vec<MatchMulliganCard>,
        /// 后手（拿到幸运币）
        pub coin: bool,
    }
}

contract! {
    /// 留牌统计里的一张牌（WP-4B，F1-02）。
    ///
    /// 「次数」按起手里的每一张算（起手两张同名是两次决策）；「胜率」按局算：
    /// 这一局至少留下一张即算「留下的局」，出现在起手却一张没留算「换掉的局」。平局不进分母。
    pub struct MulliganCardStat {
        pub card_id: String,
        pub name: String,
        /// 在起手里出现的张次
        pub offered: i64,
        /// 留下的张次
        pub kept: i64,
        /// 留下的局里赢的局数
        pub kept_wins: i64,
        /// 留下且分出胜负的局数
        pub kept_decided: i64,
        /// 换掉的局里赢的局数
        pub replaced_wins: i64,
        /// 换掉且分出胜负的局数
        pub replaced_decided: i64,
        /// 有「建议留 / 建议换」的决策张次（中性不计）
        pub advice_n: i64,
        /// 其中与建议一致的张次
        pub advice_agree: i64,
        /// `kept_decided` 达到样本下限（`MulliganSummary.minSample`）；否则界面灰显「样本不足」
        pub reliable: bool,
        /// 留牌率 `kept / offered`，0–100 整数（r10 补缺，TS `mulligan.ts` 的 `pctOrNull`；`get-match-summary`
        /// 回包附上，下同）；分母为 0 时缺省（写「—」）
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub keep_rate: Option<i64>,
        /// 留下时胜率 `keptWins / keptDecided`；分母为 0 时缺省
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub kept_wr: Option<i64>,
        /// 换掉时胜率 `replacedWins / replacedDecided`；分母为 0 时缺省
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub replaced_wr: Option<i64>,
        /// 与建议一致率 `adviceAgree / adviceN`；没有建议（`adviceN = 0`）时缺省
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub advice_rate: Option<i64>,
    }
}

contract! {
    /// 留牌统计的一组：一套卡组 × 一个对阵职业（WP-4B，F1-02）。
    pub struct MulliganGroupStat {
        /// 卡组键：牌表指纹（与 `MatchSummary.byDeckList` 同键）；没有卡组码的对局归 `_`
        pub deck_key: String,
        /// 该卡组最近一局的卡组名
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub deck_name: Option<String>,
        /// 该卡组最近一局的我方职业
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub my_class: Option<String>,
        /// 对阵职业；缺省 = 全部对手（同卡组各职业的合计行）；职业未知记 `_`
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub opp_class: Option<String>,
        /// 带调度记录的局数
        pub games: i64,
        pub wins: i64,
        /// 分出胜负的局数
        pub decided: i64,
        /// 全组有建议的决策张次 / 与建议一致的张次
        pub advice_n: i64,
        pub advice_agree: i64,
        /// `decided` 达到样本下限
        pub reliable: bool,
        /// 按起手张次降序
        pub cards: Vec<MulliganCardStat>,
        /// 胜率 `wins / decided`，0–100 整数（r10 补缺，TS `renderGroupLine`；`get-match-summary` 回包附上）；
        /// 没有分出胜负的局时缺省（写「—」）
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub win_rate: Option<i64>,
        /// 全组与建议一致率 `adviceAgree / adviceN`；没有建议时缺省（写「没有可对比的云端建议」）
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub advice_rate: Option<i64>,
    }
}

contract! {
    /// 留牌统计（WP-4B，F1-02）：`MatchSummary.mulligan`。
    pub struct MulliganSummary {
        /// 筛选范围内带调度记录的局数
        pub games: i64,
        /// 样本下限（局，分出胜负的）：低于它的行 `reliable = false`
        pub min_sample: i64,
        /// 按局数降序；同一卡组的「全部对手」行排在该卡组各职业行之前
        pub groups: Vec<MulliganGroupStat>,
    }
}

contract! {
    /// 单局「留牌对比」里的一张起手（WASM 批 2；TS `src/shared/matchInsights.ts` 的 `mulliganDecisions`）。
    pub struct MulliganDecisionVM {
        pub card_id: String,
        pub name: String,
        /// 留下（同名多张时前面的先记为换掉，换掉的张数与 `replaced` 一致）
        pub kept: bool,
        /// 调度时的云端建议；没有可信建议时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub advice: Option<MulliganAdvice>,
        /// 与建议一致：建议留且留下 / 建议换且换掉；中性或无建议时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub agree: Option<bool>,
    }
}

contract! {
    /// 单局「留牌对比」（WASM 批 2；TS `matchInsights.ts` 的 `mulliganDecisions` / `mulliganDrawn` /
    /// `mulliganAdviceAgreement`）：`get-match-detail` 的明细（`MatchDetailReply.mulliganView`）由宿主从
    /// `MatchRecord.mulligan` 派生附上；起手为空（旧记录 / 战棋）时整项缺省。
    pub struct MatchMulliganViewVM {
        /// 起手逐张，按发牌顺序
        pub decisions: Vec<MulliganDecisionVM>,
        /// 换入的牌：调度后手牌减去留下的起手（多重集差，保序）
        pub drawn: Vec<MatchMulliganCard>,
        /// 与建议一致的张次
        pub advice_agree: i64,
        /// 有「建议留 / 建议换」的张次（中性不计）；0 时不写这一句
        pub advice_n: i64,
    }
}

contract! {
    /// 卡组库里的一套卡组。
    pub struct SavedDeck {
        pub id: String,
        pub name: String,
        pub code: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub klass: Option<String>,
        pub tags: Vec<String>,
        pub notes: String,
        pub created_at: i64,
        pub updated_at: i64,
        /// 本构建不认识的字段（IR-C-04，口径同 [`MatchRecord::extra`]）。不是契约字段。
        #[serde(flatten)]
        #[cfg_attr(feature = "ts-export", ts(skip))]
        pub extra: serde_json::Map<String, serde_json::Value>,
    }
}

/// `ArenaOfferCard.wrKind`：胜率口径。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub enum ArenaWrKind {
    /// 入组胜率
    #[serde(rename = "deck")]
    Deck,
    /// 抽到胜率
    #[serde(rename = "drawn")]
    Drawn,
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

contract! {
    /// 竞技场三选一里的一张候选牌。
    ///
    /// 这里的数值几乎全是**百分比 / 百分点 / 评分**，一律 `f64`；只有样本量是计数。
    pub struct ArenaOfferCard {
        pub card_id: String,
        pub name: String,
        pub cost: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub wr: Option<f64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub wr_kind: Option<ArenaWrKind>,
        /// `wr` 的色阶（WASM 批 1）；`wr` 缺省时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub wr_tone: Option<WrTone>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub n: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub pick_rate: Option<f64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub pick_rate_high_wins: Option<f64>,
        /// Firestone pickRateImpact = 高胜选率 − 0 胜选率（百分点）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub pick_rate_impact: Option<f64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub offered_n: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub wr_lower_bound: Option<f64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub played_wr: Option<f64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub played_n: Option<i64>,
        /// 入组胜率 − 职业平均（Firestone overlay deckImpact，百分点）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub deck_impact: Option<f64>,
        /// 抽到胜率 − 职业平均
        #[serde(skip_serializing_if = "Option::is_none")]
        pub drawn_impact: Option<f64>,
        /// 若选这张：职业胜率 + 当前卡组（含这张）平均 impact
        #[serde(skip_serializing_if = "Option::is_none")]
        pub projected_deck_score: Option<f64>,
        /// 相对已选牌的透明修正（曲线 / 同族 / 重复 / 类型），不进入推荐分
        #[serde(skip_serializing_if = "Option::is_none")]
        pub deck_adj: Option<f64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub rank_score: Option<f64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub recommended: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub synergies: Option<Vec<String>>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub low_data: Option<bool>,
        /// Firestone overlay：礼包子卡
        #[serde(skip_serializing_if = "Option::is_none")]
        pub is_package_card: Option<bool>,
        /// 父选项 cardId（三选一里的那张礼包）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub package_of: Option<String>,
        // ── WP-4D（F1-06 a）：传说组整组分，只挂在带礼包子卡的父卡上 ──
        /// 整组（父卡 + 礼包子卡）评分的均值，与 `rankScore` 同口径；组里没有一张有评分时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub package_avg: Option<f64>,
        /// 整组评分最低的那一张
        #[serde(skip_serializing_if = "Option::is_none")]
        pub package_min: Option<f64>,
        /// 整组张数（父卡 + 子卡）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub package_size: Option<i64>,
        /// 其中有评分的张数；小于 `packageSize` 时均值 / 最低只按有数据的几张算
        #[serde(skip_serializing_if = "Option::is_none")]
        pub package_scored: Option<i64>,
        /// 稀有度（卡库原值 `LEGENDARY` / `EPIC` / `RARE` / `COMMON` / `FREE`，IR2-E-19）：宝石按它着色；卡库查不到时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub rarity: Option<String>,
    }
}

/// `ArenaOfferVM.source`：TS 里是**单值字面量** `'memory'`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub enum ArenaOfferSource {
    #[default]
    #[serde(rename = "memory")]
    Memory,
}

/// `ArenaOfferVM.statsMode`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub enum ArenaStatsMode {
    #[serde(rename = "normal")]
    Normal,
    #[serde(rename = "underground")]
    Underground,
}

/// 竞技场云统计上下文（`src/shared/arena.ts` 的 `ArenaStatContext`）：
/// global 全职业表或 Firestone 职业分表。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum ArenaStatContext {
    #[default]
    Global,
    Deathknight,
    Demonhunter,
    Druid,
    Hunter,
    Mage,
    Paladin,
    Priest,
    Rogue,
    Shaman,
    Warlock,
    Warrior,
}

contract! {
    /// 竞技场逐 pick 评分面板。
    pub struct ArenaOfferVM {
        pub cards: Vec<ArenaOfferCard>,
        pub source: ArenaOfferSource,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub stats_mode: Option<ArenaStatsMode>,
        /// global = 全职业表；mage 等 = Firestone 职业分表
        #[serde(skip_serializing_if = "Option::is_none")]
        pub stats_context: Option<ArenaStatContext>,
        /// 职业平均入组胜率 0–100（Firestone class overview）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub class_wr: Option<f64>,
    }
}

/* ── 地下竞技场辅助（WP-4D，F1-06 b / c）：重抽整副排序、对手传说组提示 ── */

contract! {
    /// 重抽参考里的一张牌（`ArenaRedraftVM.cards` 的元素；WP-4D，F1-06 b）。
    pub struct ArenaRedraftCardVM {
        pub card_id: String,
        pub name: String,
        pub cost: i64,
        /// 当前牌组里的张数
        pub count: i64,
        /// 云端评分：与三选一 `rankScore` 同口径、按空牌组投影（有入组样本时即入组胜率）；无样本缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub score: Option<f64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub wr: Option<f64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub wr_kind: Option<ArenaWrKind>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub n: Option<i64>,
        /// 入组胜率 − 职业平均（百分点）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub deck_impact: Option<f64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub low_data: Option<bool>,
        /// 标为「可考虑替换」的张数（1..=count）；不在建议之列时缺省。
        /// 只是按分数给的建议：样本不足或无数据的牌一律不标
        #[serde(skip_serializing_if = "Option::is_none")]
        pub replace_count: Option<i64>,
    }
}

contract! {
    /// 地下竞技场输后重抽的整副排序（`HsVM.arenaRedraft`；WP-4D，F1-06 b）。
    ///
    /// 只在进行中的轮次处于重抽（`redrafting`）且有云统计表时给出。
    pub struct ArenaRedraftVM {
        /// 所属轮次（主窗据此挂到对应的轮次卡片上）
        pub run_id: String,
        /// 按评分从低到高；无样本的排在最后
        pub cards: Vec<ArenaRedraftCardVM>,
        /// 本次最多标出几张（地下竞技场每次重抽 5 张）
        pub replace_n: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub stats_mode: Option<ArenaStatsMode>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub stats_context: Option<ArenaStatContext>,
    }
}

contract! {
    /// 对手传说组提示（`OppVM.arenaPackageHints` 的元素；WP-4D，F1-06 c）。
    ///
    /// 「传说 → 组卡」表是本机从选秀候选里累积的（`arena-packages.json`），覆盖率随使用增长，
    /// 界面标「本机学习」；对手未必带齐整组，只是「可能还有」。
    pub struct ArenaPackageHintVM {
        /// 传说组面卡（选秀三选一里的那张传说）
        pub face: CardLiteVM,
        /// 本局对手已打出的同组牌（触发这条提示的那几张）
        pub played: Vec<CardLiteVM>,
        /// 同组里对手还没打出的牌
        pub rest: Vec<CardLiteVM>,
    }
}

/* ═════════════════════════ 竞技场轮次存档 ═════════════════════════ */

contract! {
    /// 竞技场一次三选一的结果（`archive/electron-ts:src/main/arenaStore.ts` 的 `ArenaPick`）。
    pub struct ArenaPick {
        pub card_id: String,
        pub name: String,
    }
}

contract! {
    /// 竞技场牌集里的一条（`ArenaRun.deck` 的内联对象）。
    pub struct ArenaDeckEntry {
        pub card_id: String,
        pub count: i64,
    }
}

/// `ArenaRun.mode`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub enum ArenaMode {
    #[default]
    #[serde(rename = "normal")]
    Normal,
    #[serde(rename = "underground")]
    Underground,
}

contract! {
    /// 一轮竞技场（`archive/electron-ts:src/main/arenaStore.ts` 的 `ArenaRun`；`get-arena-runs` IPC 的元素）。
    ///
    /// 生成物在 `src/shared/contract/records.ts`（D-1）；形状以 `arenaStore.ts` 为准。
    pub struct ArenaRun {
        pub id: String,
        /// Arena.log 中 Draft Deck ID 派生的稳定键；旧存档可缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub run_key: Option<String>,
        /// 同一轮在 OnBegin / OnChoicesAndContents 中出现的其他稳定 ID
        #[serde(skip_serializing_if = "Option::is_none")]
        pub run_key_aliases: Option<Vec<String>>,
        pub start_ts: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub hero_card_id: Option<String>,
        pub picks: Vec<ArenaPick>,
        /// 权威牌集快照（并入前的主牌区，IR2-I-08）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub deck: Option<Vec<ArenaDeckEntry>>,
        /// 地下竞技场重抽进行中（OnRedraftBegin 置位）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub redrafting: Option<bool>,
        /// 本轮发生过重抽。TS 声明是字面量 `true`，Rust 用 `Option<bool>`（只写 `Some(true)`）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub redrafted: Option<bool>,
        /// 本轮排队进对局用过的开局卡组码（上限 `ARENA_RUN_MAX_DECK_CODES`）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub deck_codes: Option<Vec<String>>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub mode: Option<ArenaMode>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub done: Option<bool>,
        /// 本轮胜负的固化快照（IR2-I-05）：每局竞技场落库后按当时的活动集记一次，只增不减。
        /// 活动集滚动归档之后，现算的胜负少于它时以它为准；旧存档缺省走现算。清除全部战绩时清零（撤销清除时恢复）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub tally: Option<ArenaRunTally>,
        /// 开局码里的备牌区（IR2-I-08）：主牌区之外、随主人一起带进对局的牌。`deck` 存并入前的主牌区，「组卡时并入牌库」类在取数时按份数并入牌表
        #[serde(skip_serializing_if = "Option::is_none")]
        pub sideboards: Option<Vec<ArenaSideboardEntry>>,
    }
}

contract! {
    /// 竞技场开局码里的一条备牌区（`ArenaRun.sideboards`，IR2-I-08）。
    ///
    /// 36.0 起竞技场可以选到带备牌区的卡（E.T.C. / 奇利亚斯豪华版 3000 / 指挥官贝阿特丽克丝 / 下水道之王…），
    /// 开局码的备牌区段此前整段丢弃。这里原样记下「主人 → 牌 × 张数」；是否进牌库按 `deckModel.json` 的
    /// 类型而定——只有「组卡时并入牌库」类（贝阿特丽克丝）带 `mergeCopies`（每张并入的份数），取数时按份数
    /// 并入牌表（`hm_data::arena::arena_deck_with_sideboards`，用户裁决）；其余类型不进牌库、单列展示。
    pub struct ArenaSideboardEntry {
        pub owner_card_id: String,
        pub card_id: String,
        pub count: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub merge_copies: Option<i64>,
    }
}

contract! {
    /// 一轮竞技场按模式分账的胜负（`ArenaRun.tally`，IR2-I-05）。
    ///
    /// 只存分账、不存「取哪个模式」：轮次模式可在界面上改（`set-arena-mode`），取数时按当时的
    /// 模式与 `hm_data::arena::runs::arena_run_record_from_split` 同口径重算。
    /// 「清除全部战绩」时清零（用户裁决）；撤销清除换回清除前备份包里的 `arena.json`，一并恢复。
    pub struct ArenaRunTally {
        pub normal_wins: i64,
        pub normal_losses: i64,
        pub underground_wins: i64,
        pub underground_losses: i64,
    }
}

/// 单轮保留的开局码上限（`arenaStore.ts` 的 `ARENA_RUN_MAX_DECK_CODES`）。
pub const ARENA_RUN_MAX_DECK_CODES: usize = 8;

/// 轮抽记录滚动上限（`arenaStore.ts` 的 `MAX_ARENA_RUNS`）。
pub const MAX_ARENA_RUNS: usize = 500;

/* ═════════════════════════ 卡牌机制标记 ═════════════════════════ */

/// 会在手牌 / 召唤物上展示的机制标记（`src/shared/cardMarkers.ts` 的 `TRACKED_MECHANICS`）。
///
/// 值就是炉石日志里的 mechanic 名（全大写下划线），故逐个 `rename`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub enum TrackedMechanic {
    #[serde(rename = "TAUNT")]
    Taunt,
    #[serde(rename = "DEATHRATTLE")]
    Deathrattle,
    #[serde(rename = "DIVINE_SHIELD")]
    DivineShield,
    #[serde(rename = "POISONOUS")]
    Poisonous,
    #[serde(rename = "LIFESTEAL")]
    Lifesteal,
    #[serde(rename = "RUSH")]
    Rush,
    #[serde(rename = "CHARGE")]
    Charge,
    #[serde(rename = "STEALTH")]
    Stealth,
    #[serde(rename = "SECRET")]
    Secret,
    #[serde(rename = "REBORN")]
    Reborn,
    #[serde(rename = "WINDFURY")]
    Windfury,
    #[serde(rename = "DISCOVER")]
    Discover,
    #[serde(rename = "OVERLOAD")]
    Overload,
    #[serde(rename = "COMBO")]
    Combo,
    #[serde(rename = "OUTCAST")]
    Outcast,
    #[serde(rename = "FORGE")]
    Forge,
    #[serde(rename = "TRADEABLE")]
    Tradeable,
    #[serde(rename = "TITAN")]
    Titan,
}

/// 与 TS `TRACKED_MECHANICS` 同序同集。
pub const TRACKED_MECHANICS: [TrackedMechanic; 18] = {
    use TrackedMechanic as M;
    [
        M::Taunt,
        M::Deathrattle,
        M::DivineShield,
        M::Poisonous,
        M::Lifesteal,
        M::Rush,
        M::Charge,
        M::Stealth,
        M::Secret,
        M::Reborn,
        M::Windfury,
        M::Discover,
        M::Overload,
        M::Combo,
        M::Outcast,
        M::Forge,
        M::Tradeable,
        M::Titan,
    ]
};

/* ═════════════════════════ AppState ═════════════════════════ */

contract! {
    /// 本地 meta 卡牌表现的一条（`AppState.metaStats` 的值形状）。
    pub struct MetaStatEntry {
        /// 胜率 0–100
        #[serde(skip_serializing_if = "Option::is_none")]
        pub wr: Option<f64>,
        /// 调度留牌率 0–100
        #[serde(skip_serializing_if = "Option::is_none")]
        pub mull_keep: Option<f64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub mull_wr: Option<f64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub wr_n: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub mull_keep_n: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub mull_wr_n: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub wr_reliable: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub mull_keep_reliable: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub mull_wr_reliable: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub wr_sliced: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub mull_keep_sliced: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub mull_wr_sliced: Option<bool>,
    }
}

/// 单条 meta 指标的来源（`AppState.metaStatsSources` 的字段值）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub enum MetaStatSource {
    /// 内置演示样本
    #[serde(rename = "sample")]
    Sample,
    #[serde(rename = "local")]
    Local,
    #[serde(rename = "cloud")]
    Cloud,
}

contract! {
    /// 逐卡逐指标来源（`AppState.metaStatsSources` 的值形状）。
    pub struct MetaStatSourceEntry {
        #[serde(skip_serializing_if = "Option::is_none")]
        pub wr: Option<MetaStatSource>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub mull_keep: Option<MetaStatSource>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub mull_wr: Option<MetaStatSource>,
    }
}

contract! {
    /// 原型环境胜率（`AppState.cloud.archetypes` 的值形状）。
    pub struct CloudArchetypeStat {
        /// 环境胜率 0–100
        pub wr: f64,
        pub n: i64,
    }
}

/// `AppState.cloud.constructed.source`：TS 里是**单值字面量** `'Firestone'`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub enum CloudSource {
    #[default]
    #[serde(rename = "Firestone")]
    Firestone,
}

contract! {
    /// 构筑云统计摘要（`AppState.cloud.constructed`）。
    pub struct CloudConstructedVM {
        pub source: CloudSource,
        pub format: String,
        pub rank: String,
        pub time: String,
        /// 数据源自报更新时间
        #[serde(skip_serializing_if = "Option::is_none")]
        pub updated_at: Option<i64>,
        /// 本地抓取/缓存时间，与数据源更新时间分开展示
        #[serde(skip_serializing_if = "Option::is_none")]
        pub fetched_at: Option<i64>,
        pub aggregate: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub archetype_id: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub archetype_name: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub matched_cards: Option<i64>,
        /// 命中单一原型后实际用上的先后手切片；未切或缺嵌套时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub coin_play: Option<CoinPlay>,
        /// Firestone 小写职业键，如 mage / deathknight
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opponent_class: Option<String>,
    }
}

contract! {
    /// 竞技场职业梯队的一行（`AppState.cloud.arenaClasses.*[]`）。
    pub struct CloudArenaClassRow {
        pub player_class: String,
        pub games: i64,
        pub wins: i64,
        /// 胜率 0–100
        pub wr: f64,
        /// `wr` 的色阶（WASM 批 1，职业梯队的胜率与细条）；宿主恒给
        #[serde(skip_serializing_if = "Option::is_none")]
        pub wr_tone: Option<WrTone>,
    }
}

contract! {
    /// 竞技场职业梯队（云端 overview）；按胜率降序。
    pub struct CloudArenaClassesVM {
        #[serde(skip_serializing_if = "Option::is_none")]
        pub underground: Option<Vec<CloudArenaClassRow>>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub normal: Option<Vec<CloudArenaClassRow>>,
    }
}

contract! {
    /// Firestone 公开云端统计摘要（`AppState.cloud`）；未启用或无数据时为 null。
    pub struct CloudVM {
        /// 任一云端点降级（网络/结构校验失败）：UI 挂「数据源异常」徽标（P2-20c）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub degraded: Option<bool>,
        /// 本地原型库标注的补丁与上游当前补丁主版本不一致（D12）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub archetypes_stale: Option<bool>,
        /// 本地原型库标注的补丁号（如 `36.2`）；只在 archetypesStale 为真时下发
        #[serde(skip_serializing_if = "Option::is_none")]
        pub archetypes_patch: Option<String>,
        /// 原型名 → 环境胜率
        #[serde(skip_serializing_if = "Option::is_none")]
        pub archetypes: Option<IndexMap<String, CloudArchetypeStat>>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub constructed: Option<CloudConstructedVM>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub arena_classes: Option<CloudArenaClassesVM>,
    }
}

/* ═════════════════════════ 主窗壳 / 状态页健康汇总（WASM 批 1） ═════════════════════════ */

/// 状态页分组（`#tab-status .st-group[data-group]`，页面顺序即枚举顺序）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub enum StatusGroup {
    /// 游戏（安装目录 / 日志目录 / 进程 / 场景 / 日志配置 / 悬浮层开关）
    #[default]
    #[serde(rename = "game")]
    Game,
    /// 数据（卡库 / 更新 / 存档 / 落库队列 / 常驻循环 / 网络 / 追赶 / 摄入 / 本地玩家 / 恢复 / 原型库）
    #[serde(rename = "data")]
    Data,
    /// 集成（OBS / Twitch / 浏览器源 / 云统计 / 内存侧车 / 跟窗）
    #[serde(rename = "integrations")]
    Integrations,
    /// 系统（热键 / 开机自启）
    #[serde(rename = "system")]
    System,
}

/// 计入健康汇总的状态行档位（六态里只有这三态计入；`ok` / `info` / `sample` 行不下发）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub enum StatusRowKind {
    #[default]
    #[serde(rename = "err")]
    Err,
    #[serde(rename = "warn")]
    Warn,
    /// 与 warn 同档计入「待处理」（IR-E-12）
    #[serde(rename = "unknown")]
    Unknown,
}

/// 健康汇总档位（同 `app.ts` 的 `healthKind`：有 err 即 err，有 warn / unknown 即 warn，否则 ok）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub enum StatusHealthKind {
    #[default]
    #[serde(rename = "ok")]
    Ok,
    #[serde(rename = "warn")]
    Warn,
    #[serde(rename = "err")]
    Err,
}

contract! {
    /// 一条计入健康汇总的状态行（`StatusHealthVM.rows` 的元素）。
    pub struct StatusHealthRowVM {
        /// 行 id：状态页该行 `.v` 的元素 id（如 `st-hspath`）
        pub id: String,
        pub group: StatusGroup,
        pub kind: StatusRowKind,
    }
}

contract! {
    /// 状态页一组的计数（组标题 `.normal` 的文案输入，`app.ts` 的 `groupAttentionText`）。
    pub struct StatusGroupHealthVM {
        pub group: StatusGroup,
        /// 本组 err 行数
        pub err: i64,
        /// 本组 warn + unknown 行数
        pub pending: i64,
    }
}

contract! {
    /// 侧栏健康胶囊的文案（`app.ts` 的 `syncSidebarHealth` / `pillErrText`）：`plural` 为真时按 `n`
    /// 取复数变体（`fmtPlural(key, n)`），否则 `n` 有值时 `fmt(key, { n })`、缺省时 `t(key)`。
    pub struct StatusPillVM {
        /// 文案键：`status.health.ok` / `status.health.pending` / `status.health.errors` / `status.health.err`
        pub key: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub n: Option<i64>,
        pub plural: bool,
    }
}

contract! {
    /// 状态页健康汇总（`StatusVM.health`，WASM 批 1）。此前由 `app.ts` 的 `summarizeStatusRows` 扫描
    /// 状态页 DOM 上 `.kv` 的 `err` / `warn` / `unknown` 类名得出；现在宿主按同一套行级判定
    /// （`hm-app` 的 `status` 模块，逐行对照 `renderStatus`）算好下发。
    pub struct StatusHealthVM {
        pub kind: StatusHealthKind,
        pub err: i64,
        pub warn: i64,
        pub unknown: i64,
        /// 计入的行（err / warn / unknown），页面顺序
        pub rows: Vec<StatusHealthRowVM>,
        /// 四组各自的计数（页面顺序，恒四项）
        pub groups: Vec<StatusGroupHealthVM>,
        /// 结论条 / 侧栏胶囊复述的 err 行 id：安装目录 → 跟窗 → 日志配置 → 存档，其余按页面顺序（F2-03）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub first_err: Option<String>,
        /// 第一条 warn 行 id（IR2-E-18）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub first_warn: Option<String>,
        /// 第一条 unknown 行 id（IR-E-12）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub first_unknown: Option<String>,
        /// 侧栏健康胶囊文案（首启旅程未完成时胶囊让位给就绪进度，由渲染层按 `settings.onboardingDone` 显隐）
        pub pill: StatusPillVM,
    }
}

contract! {
    /// 主窗壳的宿主 VM（`AppState.status`，WASM 批 1；台账 `ir2/raw/C.md` §1.1 M-00）。
    pub struct StatusVM {
        pub health: StatusHealthVM,
        /// 「这个人玩竞技场」的现成信号（`app.ts` 的 `hasArenaContext`，普通模式下竞技场页签的显隐依据）：
        /// 全量轮次数 / 本赛季轮次数 / 三选一评分 / SetDraftMode / 侧车候选 / 当前是竞技场局 /
        /// 活动集战绩里有竞技场局，任一即真。「一经出现本次会话不再隐藏」的粘滞由渲染层保留
        pub arena_context: bool,
        /// 状态页整页（WASM 批 2，M-01）：每行说哪句 / 什么色档 / 显不显 / 给什么动作、结论条、会话条，全由宿主判定
        #[serde(skip_serializing_if = "Option::is_none")]
        pub page: Option<StatusPageVM>,
        /// 首启引导卡（WASM 批 2，M-02）：五步的完成判定与文案
        #[serde(skip_serializing_if = "Option::is_none")]
        pub onboarding: Option<OnboardingVM>,
    }
}

contract! {
    /// 主进程推给渲染层的整帧状态。
    ///
    /// 可空字段（TS 写成 `X | null`）在 Rust 侧是 `Option<X>` 且**不跳过序列化**——
    /// TS 端 `JSON.stringify` 会把 `null` 写出来，渲染层也按「键存在、值为 null」读，
    /// 跳过会让 `'settings' in src` 一类判断（preload 的分片合并）失效。这些字段逐个标
    /// `ts(optional = false)`，生成物里是 `x: X | null` 而不是 `x?: X`（D-1）。
    pub struct AppState {
        /// 单调递增序号：preload/渲染端据此丢弃乱序到达的旧快照
        pub seq: i64,
        pub arena_revision: i64,
        /// 战绩存储发生追加/补全时递增；包括启动 catchup，不依赖 game.result 边沿
        pub matches_revision: i64,
        pub lang: String,
        pub i18n: IndexMap<String, String>,
        pub settings: AppSettings,
        pub hs: HsVM,
        pub cards_db: CardsDbVM,
        #[cfg_attr(feature = "ts-export", ts(optional = false))]
        pub deck: Option<DeckVM>,
        pub opp: OppVM,
        pub game: GameVM,
        #[cfg_attr(feature = "ts-export", ts(optional = false))]
        pub secrets: Option<SecretVM>,
        #[cfg_attr(feature = "ts-export", ts(optional = false))]
        pub grave: Option<GraveVM>,
        /// 场上随从入场序；无随从时 null
        #[cfg_attr(feature = "ts-export", ts(optional = false))]
        pub board: Option<BoardVM>,
        #[cfg_attr(feature = "ts-export", ts(optional = false))]
        pub counters: Option<CountersVM>,
        #[cfg_attr(feature = "ts-export", ts(optional = false))]
        pub effects: Option<EffectsVM>,
        /// 发现/三选；无进行中的选择时为 null
        #[cfg_attr(feature = "ts-export", ts(optional = false))]
        pub discover: Option<DiscoverVM>,
        /// 今日会话；无战绩时仍给出 0-0
        #[cfg_attr(feature = "ts-export", ts(optional = false))]
        pub session: Option<SessionRecapVM>,
        #[cfg_attr(feature = "ts-export", ts(optional = false))]
        pub bg: Option<BgVM>,
        #[cfg_attr(feature = "ts-export", ts(optional = false))]
        pub bg_pool: Option<BgPoolVM>,
        /// 本地 meta 卡牌表现（胜率 / 调度留牌）；无数据时为 null
        #[cfg_attr(feature = "ts-export", ts(optional = false))]
        pub meta_stats: Option<IndexMap<String, MetaStatEntry>>,
        /// 逐卡逐指标来源
        #[cfg_attr(feature = "ts-export", ts(optional = false))]
        pub meta_stats_sources: Option<IndexMap<String, MetaStatSourceEntry>>,
        /// metaStats 来自内置演示样本时为 true
        pub meta_stats_sample: bool,
        /// Firestone 公开云端统计摘要；未启用或无数据时为 null
        #[cfg_attr(feature = "ts-export", ts(optional = false))]
        pub cloud: Option<CloudVM>,
        /// 主窗壳的宿主 VM（WASM 批 1：健康汇总 / 竞技场上下文）；宿主每帧恒给，热帧里（不是分片）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub status: Option<StatusVM>,
        /// 悬浮层阶段机（WASM 批 4 O-00：场景 / 阶段标记 / 面板显隐 / 自动展开）；宿主每帧恒给，热帧里
        #[serde(skip_serializing_if = "Option::is_none")]
        pub overlay: Option<crate::overlay::OverlayVM>,
        /// 悬浮层计数徽章（WASM 批 4 O-03）：两侧要画的徽章，我方在前、各侧按计数器表顺序；宿主每帧恒给（关掉计数器 / 无数据时为空表）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub counter_badges: Option<Vec<crate::badges::CounterBadgeVM>>,
        /// 皮肤（WASM 批 3，M-08）：主窗 / 悬浮层各自的令牌表与宿主属性，宿主按皮肤设置算好；低频分片（不进热帧）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub skin: Option<crate::skin::SkinFrameVM>,
        /// 竞技场选秀悬浮层（WASM 批 5 O-06）：舞台 / 独立竞技场窗要画的文案与色调；只在选秀界面进行中且不在对局时给，悬浮层类窗口专属（主窗帧不带）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub arena_draft: Option<crate::arena_draft::ArenaDraftVM>,
        /// 对手面板（WASM 批 4 O-02）：头部 chip 与提示（含云端环境胜率）、手牌分区计数、区块显隐、奥秘助手标题与演示数据；宿主每帧恒给，只发悬浮层类窗口
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_panel: Option<crate::opp_panel::OppPanelVM>,
        /// 悬浮层构筑·卡组面板的面板级口径（WASM 批 4 O-01：告警行 / 底栏「今日」与思考胶囊）；宿主每帧恒给，热帧里、只发悬浮层类窗口
        #[serde(skip_serializing_if = "Option::is_none")]
        pub deck_panel: Option<crate::deck_panel::DeckPanelVM>,
        /// 战棋面板（WASM 批 5 O-05）：环境行 / 英雄行 / 候选 / 上次战斗 / 今日战棋 / 置顶 / 随从池派生；有战棋 VM 时宿主每帧给，只发悬浮层类窗口
        #[serde(skip_serializing_if = "Option::is_none")]
        pub bg_panel: Option<crate::bg_panel::BgPanelVM>,
    }
}

/* ═════════════════════════ WP-4A 对手原型（F1-03 / F1-09） ═════════════════════════ */

contract! {
    /// 对局记录里的对手原型（`MatchRecord.oppArchetype`，WP-4A / F1-03）。
    ///
    /// 只存稳定的原型库条目 id：显示名在读取时按当前原型库与界面语言解析（库里已没有这个 id
    /// 就显示 id 本身）。判定口径见 `hm_data::archetypes::classify`（结算与离线回填共用）。
    pub struct MatchOppArchetype {
        /// 本地原型库条目 id（如 `druid-attack-2609`）
        pub id: String,
        /// 云端（Firestone）原型 id；原型库条目没标时缺省
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub cloud_id: Option<i64>,
        /// 判定置信度 0–1（3 位小数）
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub confidence: Option<f64>,
        /// 榜首与次名分差过小（判定存疑）
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub ambiguous: Option<bool>,
        /// 离线回填（不是结算当时判定的）
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub backfilled: Option<bool>,
    }
}

/// 低频分片键（`archive/electron-ts:src/main/stateShards.ts` 的 `STATE_SHARD_KEYS`，preload 的合并语义依赖它）。
///
/// `skin`（WASM 批 3）：宿主出的 `SkinFrameVM` 只随皮肤设置变化，按皮肤输入指纹记版本，不进热帧。
pub const STATE_SHARD_KEYS: [&str; 7] = [
    "settings",
    "metaStats",
    "metaStatsSources",
    "metaStatsSample",
    "cloud",
    "bgPool",
    "skin",
];

/* ═════════════════════════ 回放与环境卡组（WP-4E / F1-10） ═════════════════════════ */
//
// 两条新 IPC 的返回体，不进 `AppState`：
// - `get-match-replay`：本机保存的 Power.log 片段（`<userData>/replays/`）经 hm-core 重放出的
//   逐回合快照 + 文字战报（`hm_core::replay`）；
// - `get-meta-decks`：Firestone 公开统计里的环境卡组（云统计开关下，D-11 自用口径）。

contract! {
    /// 回放快照里的一张牌（打出的牌 / 场上随从 / 战棋阵容）。
    pub struct ReplayCardVM {
        pub card_id: String,
        pub name: String,
        /// 随从攻击（场上 / 阵容才有）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub atk: Option<i64>,
        /// 随从剩余生命（HEALTH − DAMAGE）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub health: Option<i64>,
    }
}

contract! {
    /// 回放：一方在某回合结束时的状态（构筑）。
    pub struct ReplaySideVM {
        /// 英雄剩余生命（HEALTH − DAMAGE，不含护甲）；缺标签时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub hero_hp: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub hero_armor: Option<i64>,
        /// 手牌张数
        pub hand: i64,
        /// 牌库张数
        pub deck: i64,
        /// 法力水晶（RESOURCES）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub mana_max: Option<i64>,
        /// 回合末场上随从（入场序）
        pub board: Vec<ReplayCardVM>,
        /// 本回合打出的牌（按打出顺序；只在行动方一侧有值）
        pub played: Vec<ReplayCardVM>,
    }
}

contract! {
    /// 回放：战棋一轮（商店 + 战斗）结束时的我方状态。
    pub struct ReplayBgVM {
        /// 剩余生命（不含护甲）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub health: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub armor: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub tech_level: Option<i64>,
        /// 当时的排行榜名次
        #[serde(skip_serializing_if = "Option::is_none")]
        pub place: Option<i64>,
        /// 本轮战斗开始时的我方阵容
        pub board: Vec<ReplayCardVM>,
        /// 本轮交手的对手英雄名
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opponent: Option<String>,
    }
}

contract! {
    /// 回放的一个快照：构筑是一个日志回合（半回合）结束时，战棋是一轮结束时。
    pub struct ReplayTurnVM {
        /// 日志 TURN（构筑是半回合计数；战棋是本轮战斗的 TURN）
        pub turn: i64,
        /// 游戏回合（双方各走一次 = 1；战棋 = 第几轮）
        pub round: i64,
        /// 本回合行动方（战棋恒 `me`）
        pub side: MatchSide,
        pub me: ReplaySideVM,
        pub opp: ReplaySideVM,
        /// 战棋专有部分；构筑缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub bg: Option<ReplayBgVM>,
    }
}

contract! {
    /// `get-match-replay` 的回放体：本机保存的 Power.log 片段经 hm-core 重放得出（F1-10 M 档）。
    pub struct MatchReplayVM {
        pub bg_mode: bool,
        pub turns: Vec<ReplayTurnVM>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub game_type: Option<String>,
        /// `WON` / `LOST` / `TIED`；片段里没有结算时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub result: Option<String>,
        /// 战棋最终名次
        #[serde(skip_serializing_if = "Option::is_none")]
        pub bg_place: Option<i64>,
        /// 片段保存时超出上限被截断（后半局缺失）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub truncated: Option<bool>,
        /// 快照数到了上限，之后的回合没有列出
        #[serde(skip_serializing_if = "Option::is_none")]
        pub turns_capped: Option<bool>,
        /// 重放的日志行数
        pub lines: i64,
        /// 文字战报（本地逐回合叙述，不含 AI；按界面语言）
        pub report: Vec<String>,
    }
}

contract! {
    /// 环境卡组一条（`get-meta-decks`；Firestone 公开统计，D-11 自用口径）。
    pub struct MetaDeckVM {
        pub deck_code: String,
        /// 大写职业码（与 `MatchRecord.myClass` 同口径，如 `DEATHKNIGHT`）
        pub klass: String,
        /// 上游原型 id；缺省为 0
        pub archetype_id: i64,
        /// 上游原型名（英文短名，如 `dragon-warrior`）；缺省为空串
        pub archetype_name: String,
        /// 胜率 0–100
        pub winrate: f64,
        /// 场次
        pub games: i64,
    }
}

contract! {
    /// `get-meta-decks` 的返回体（`ok: true` 时的 `data`）。
    pub struct MetaDecksVM {
        pub decks: Vec<MetaDeckVM>,
        /// `standard` / `wild`
        pub format: String,
        /// 段位切片（云统计设置里的构筑段位）
        pub rank: String,
        /// 时间窗切片（云统计设置里的构筑时间窗）
        pub time: String,
        /// 数据源自报的更新时间（epoch ms）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub updated_at: Option<i64>,
        /// 本地抓取 / 缓存落盘时间（epoch ms）
        pub fetched_at: i64,
        /// 网络失败、用的是过期缓存
        pub stale: bool,
        /// 数据来源标注（恒 `firestone`，界面按它写出处与「未获授权、仅供个人使用」）
        pub source: String,
    }
}

/* ═════════════════════════ 状态页 / 首启引导（WASM 批 2，M-01 / M-02） ═════════════════════════ */
//
// 台账 `ir2/raw/C.md` §1.1 M-01 / M-02：状态页「每行说哪一句 / 什么色档 / 显不显 / 给什么修复动作」与首启
// 五步的完成判定此前全在 `app.ts`。批 2 起由宿主（`hm-app` 的 `status_page` / `onboarding` 模块）判定，
// 文案一律给键 + 变量（[`UiText`]），渲染层只取词插值、不在前端拼句。

/// 状态页一行的色档（`.kv` 行类；TS `app.ts` 的六态里状态行实际写出的五态，`sample` 不用于状态行）。
///
/// 缺省 `info`：同 TS `stateKind('')`（无状态的说明行）。只有 `err` / `warn` / `unknown` 计入健康汇总。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub enum StatusTone {
    #[serde(rename = "ok")]
    Ok,
    #[default]
    #[serde(rename = "info")]
    Info,
    #[serde(rename = "warn")]
    Warn,
    #[serde(rename = "err")]
    Err,
    #[serde(rename = "unknown")]
    Unknown,
}

/// [`UiText::format`]：要按界面语言本地化的数值（渲染层用 `Intl` 格式化，宿主不预先拼串）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub enum UiTextFormat {
    /// epoch ms → `new Date(num).toLocaleString(lang)`（TS `ui/statusRows.ts` 的 `localTime`）
    #[default]
    #[serde(rename = "localTime")]
    LocalTime,
    /// epoch ms → `new Date(num).toLocaleTimeString(lang, { hour: '2-digit', minute: '2-digit' })`
    ///（TS `ui/cardsStatus.ts` 的 `clockText`）
    #[serde(rename = "clock")]
    Clock,
    /// 字节数 → `formatByteCount(num, lang)`（TS `src/shared/format.ts`）
    #[serde(rename = "bytes")]
    Bytes,
}

contract! {
    /// 一段由宿主定稿的界面文案（WASM 批 2）：键 + 变量，渲染层只取词插值，不拼句。
    ///
    /// 渲染规则（按字段先到先得，与 TS `shared/i18n.ts` 的 `t` / `fmt` / `fmtPlural` 同口径）：
    /// 1. `parts` 有值：各段依次渲染，以分隔连接——`sepKey` 有值用 `t(sepKey)`，否则 `sep`（缺省空串）；
    /// 2. `key` 有值：字典里**没有**这个键且给了 `fallback` → 渲染 `fallback`；否则 `plural` 有值 →
    ///    `fmtPlural(key, plural, vars)`（`{n}` = `plural`，英文 n = 1 取 `<key>.one`），`vars` 有值 →
    ///    `fmt(key, vars)`，都没有 → `t(key)`（缺键显示键名本身）；每个变量值先按本规则渲染成串；
    /// 3. `raw` 有值：原样（路径 / 版本号 / 加速键 / 比分 / 宿主已格式化的数字）；
    /// 4. `format` + `num`：见 [`UiTextFormat`]；
    /// 5. 全缺省：空串。
    pub struct UiText {
        /// 文案键
        #[serde(skip_serializing_if = "Option::is_none")]
        pub key: Option<String>,
        /// 插值变量（`{name}` → 变量值渲染后的串）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub vars: Option<IndexMap<String, UiText>>,
        /// 走复数时的计数（`fmtPlural(key, n, vars)`）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub plural: Option<i64>,
        /// 字典里没有 `key` 时改用这段（TS `state.i18n[key] ?? fmtOr(…)` 一类回退）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub fallback: Option<Box<UiText>>,
        /// 原样文本
        #[serde(skip_serializing_if = "Option::is_none")]
        pub raw: Option<String>,
        /// 分段：各段渲染后以分隔连接
        #[serde(skip_serializing_if = "Option::is_none")]
        pub parts: Option<Vec<UiText>>,
        /// 分段的分隔文案键（`list.sep` / `list.sepClause`）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub sep_key: Option<String>,
        /// 分段的字面分隔（` · ` / ` / ` / `; ` / 换行）；`sepKey` 优先
        #[serde(skip_serializing_if = "Option::is_none")]
        pub sep: Option<String>,
        /// 本地化数值的格式
        #[serde(skip_serializing_if = "Option::is_none")]
        pub format: Option<UiTextFormat>,
        /// 本地化数值（epoch ms / 字节数）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub num: Option<f64>,
    }
}

impl UiText {
    /// `t(key)`。
    #[must_use]
    pub fn key(key: impl Into<String>) -> Self {
        Self {
            key: Some(key.into()),
            ..Self::default()
        }
    }

    /// 原样文本。
    #[must_use]
    pub fn raw(text: impl Into<String>) -> Self {
        Self {
            raw: Some(text.into()),
            ..Self::default()
        }
    }

    /// `fmt(key, vars)`（变量按给出的顺序）。
    #[must_use]
    pub fn with_vars(
        key: impl Into<String>,
        vars: impl IntoIterator<Item = (&'static str, UiText)>,
    ) -> Self {
        Self {
            key: Some(key.into()),
            vars: Some(vars.into_iter().map(|(k, v)| (k.to_string(), v)).collect()),
            ..Self::default()
        }
    }

    /// `fmtPlural(key, n, vars)`。
    #[must_use]
    pub fn plural(
        key: impl Into<String>,
        n: i64,
        vars: impl IntoIterator<Item = (&'static str, UiText)>,
    ) -> Self {
        let vars: IndexMap<String, UiText> =
            vars.into_iter().map(|(k, v)| (k.to_string(), v)).collect();
        Self {
            key: Some(key.into()),
            vars: (!vars.is_empty()).then_some(vars),
            plural: Some(n),
            ..Self::default()
        }
    }

    /// 各段以字面分隔连接。
    #[must_use]
    pub fn join(parts: Vec<UiText>, sep: impl Into<String>) -> Self {
        Self {
            parts: Some(parts),
            sep: Some(sep.into()),
            ..Self::default()
        }
    }

    /// 各段以 `t(sep_key)` 连接。
    #[must_use]
    pub fn join_key(parts: Vec<UiText>, sep_key: impl Into<String>) -> Self {
        Self {
            parts: Some(parts),
            sep_key: Some(sep_key.into()),
            ..Self::default()
        }
    }

    /// 按界面语言本地化的数值。
    #[must_use]
    pub fn localized(format: UiTextFormat, num: f64) -> Self {
        Self {
            format: Some(format),
            num: Some(num),
            ..Self::default()
        }
    }

    /// 字典里缺 `key` 时改用 `fallback`。
    #[must_use]
    pub fn or_missing(mut self, fallback: UiText) -> Self {
        self.fallback = Some(Box::new(fallback));
        self
    }
}

/// 状态行 / 引导步骤 / 结论条修复动作的种类（TS `app.ts` 各 `KvAct` 的 `run`）。渲染层按它绑定点击行为。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum StatusActionKind {
    /// 去设置页某一行：`deepLink('settings', anchor)`
    #[default]
    DeepLink,
    /// 「重新选择」安装目录：`pick-hs-install-dir`（`app.ts` 的 `repickHsPath`）
    RepickHsPath,
    /// 当场重探 log.config 并刷新状态页（`recheckStatus`）
    Recheck,
    /// 「复制配置」：`recheck-log-config` 取配置全文进剪贴板（`copyLogConfig`）
    CopyLogConfig,
    /// 「重新启用」悬浮层：写 `{ overlayEnabled: true }`
    EnableOverlay,
    /// 「解锁」穿透：写 `{ clickThroughLocked: false }`
    UnlockOverlay,
    /// 刷新卡牌数据：`refresh-cards`（`runRefreshCards`）
    RefreshCards,
    /// 「了解原因」：弹一条 `unknown` toast，文案 `messageKey`
    Explain,
    /// 导出诊断包：`export-diagnostics`（`runExportDiagnostics`）
    ExportDiagnostics,
    /// 打开备份目录：`open-backups-dir`
    OpenBackups,
    /// 打开数据目录：`open-app-dir('data')`
    OpenDataDir,
    /// 打开「关于」（`runOpenAbout`）
    OpenAbout,
    /// 侧车「重试」：关掉再打开 `memoryReaderEnabled`（`retryMemoryReader`）
    RetryMemoryReader,
    /// 首启第 4 步：切换预览（`runTogglePreview`，总开关关着时一次写 `overlayEnabled` + `overlayPreview`）
    TogglePreview,
}

contract! {
    /// 一个修复动作（TS `KvAct`）：按钮文案键 + 种类 + 深链锚点。
    pub struct StatusActionVM {
        pub kind: StatusActionKind,
        /// 按钮文案键（`act.retry` / `act.goSettings` / …）
        pub label_key: String,
        /// `deepLink` 去往的设置行 id（`set-hspath` / `set-proxy-mode` / …）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub anchor: Option<String>,
        /// `explain` 弹出的文案键
        #[serde(skip_serializing_if = "Option::is_none")]
        pub message_key: Option<String>,
    }
}

contract! {
    /// 状态页的一行（`#tab-status .st-group .kv`）。只下发**露出**的行：不在列表里的行渲染层整行收起（`.hidden`）。
    pub struct StatusPageRowVM {
        /// 行 id：该行 `.v` 的元素 id（`st-hspath` / `st-cards` / …）
        pub id: String,
        pub group: StatusGroup,
        pub tone: StatusTone,
        /// `.v` 的文案（单行省略，悬停看全文）
        pub text: UiText,
        /// 悬停在全文之后补的原文 / 诊断（TS `tipRaw` / `setTip` 附加段）：渲染后若 `.v` 文案已含这段则不补
        #[serde(skip_serializing_if = "Option::is_none")]
        pub tip_raw: Option<UiText>,
        /// `.kv-act` 里的修复动作（页面顺序）
        pub actions: Vec<StatusActionVM>,
    }
}

contract! {
    /// 状态页一组的组标题计数文案（`h2 .normal`，TS `groupAttentionText`）。
    pub struct StatusPageGroupVM {
        pub group: StatusGroup,
        pub text: UiText,
    }
}

contract! {
    /// 健康总览结论条（`.status-hero`，TS `renderStatusHero` / `layoutHeroActions`）。
    pub struct StatusHeroVM {
        /// 结论条档位（同侧栏胶囊）
        pub tone: StatusHealthKind,
        /// `#status-hero-lead` 的文案（单行省略，悬停看全文）
        pub lead: UiText,
        /// err 态复述行的修复动作（行上的动作 + 登记了设置行时补的「去设置」）；排在常驻四颗之前，首颗为主按钮。
        /// 「≤3 颗平铺、溢出不止一颗才进『更多』」的排版仍在渲染层
        pub fixes: Vec<StatusActionVM>,
    }
}

contract! {
    /// 结论条常驻「预览」按钮的状态（`#btn-preview`）。
    pub struct StatusPreviewVM {
        /// 按钮文案键：`btn.overlayPreview.enable`（总开关关着）/ `.on` / `.off`
        pub label_key: String,
        /// 预览开着（`aria-pressed`，图标 `i-eye-off`，次要样式）
        pub on: bool,
    }
}

/// 今日会话三格看哪个战棋桶（TS `ui/sessionStrip.ts` 的 `sessionBgBucket`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub enum SessionBgBucket {
    #[default]
    #[serde(rename = "solo")]
    Solo,
    #[serde(rename = "duo")]
    Duo,
}

contract! {
    /// 会话条右侧的一格 mini 指标（`[data-metric]`）。
    pub struct StatusSessionMetricVM {
        /// `data-metric`：`bgAvg` / `bgTop4` / `bgTop1`
        pub metric: String,
        /// 标签文案键（Duo 桶换成 `session.metric.duo*`）
        pub label_key: String,
        /// 数值（`3.7` / `67%`）；缺省写「—」并加 `.empty`
        #[serde(skip_serializing_if = "Option::is_none")]
        pub value: Option<String>,
    }
}

contract! {
    /// 今日会话指标条（`#status-session-strip`，TS `renderSessionStrip`）。
    pub struct StatusSessionVM {
        /// 首格 W-L 大数（`#st-session`）；缺省 = 空态「—」（未开会话 / 只打了战棋）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub value: Option<UiText>,
        /// 副行（`#st-session-sub`）
        pub sub: UiText,
        /// 三格看哪个战棋桶；缺省 = 今天没打战棋，三格整组收起
        #[serde(skip_serializing_if = "Option::is_none")]
        pub bucket: Option<SessionBgBucket>,
        /// 三格（有桶时恒三项、页面顺序；没有桶时空）
        pub metrics: Vec<StatusSessionMetricVM>,
    }
}

contract! {
    /// 一条要弹的 toast（「从备份恢复」的换入结论，TS `maybeToastRestoreNotice`）。按 `id` 去重的会话记忆留在渲染层。
    pub struct StatusToastVM {
        /// 去重键（`restoreNotice.ts`）
        pub id: i64,
        pub tone: StatusTone,
        pub text: UiText,
        /// 常驻到用户关掉
        pub sticky: bool,
    }
}

contract! {
    /// 状态页整页（`StatusVM.page`，WASM 批 2，M-01）。
    pub struct StatusPageVM {
        /// 露出的行，页面顺序（`index.html` 里 `.st-group` 的 DOM 顺序）
        pub rows: Vec<StatusPageRowVM>,
        /// 四组的组标题文案（页面顺序，恒四项）
        pub groups: Vec<StatusPageGroupVM>,
        pub hero: StatusHeroVM,
        pub session: StatusSessionVM,
        pub preview: StatusPreviewVM,
        /// 页脚「独占全屏下悬浮层无法显示」（`#status-tip`）露出：窗口模式未知或确为独占全屏
        pub footer_tip: bool,
        /// 本次启动「从备份恢复」的结论 toast
        #[serde(skip_serializing_if = "Option::is_none")]
        pub restore_toast: Option<StatusToastVM>,
    }
}

contract! {
    /// 首启引导的一步（`#onboard-card .step`，TS `app.ts` 的 `OnboardStep`）。
    pub struct OnboardStepVM {
        pub done: bool,
        pub err: bool,
        /// 进行中（序号位换成 loading 图标）
        pub loading: bool,
        /// `.state` 的文案
        pub text: UiText,
        /// `.act` 里的按钮（第 5 步的分段控件是静态的，恒缺省）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub action: Option<StatusActionVM>,
    }
}

contract! {
    /// 首启引导卡里的一个就地开关（`OnboardingVM.toggles`，外审 U4：内存读取 / 云统计）。渲染层画成
    /// `span.switch > input#<id>`，勾选读 `on`；切换时经 `set-setting` 写 [`OnboardToggleVM::patch`]
    ///（与设置页同一写入路径）。只照实显示设置当前值，不改任何默认值。
    pub struct OnboardToggleVM {
        /// 设置键（`memoryReaderEnabled` / `cloudStatsEnabled`）
        pub key: String,
        /// 开关 `input` 的 id；标签 id 为 `<id>-lbl`、说明 id 为 `<id>-hint`
        pub id: String,
        /// 标签文案键（开关叫什么、用来做什么）
        pub label_key: String,
        /// 说明文案键（读取 / 下载什么、关掉少什么）
        pub hint_key: String,
        /// 设置当前值
        pub on: bool,
    }
}

impl OnboardToggleVM {
    /// 把开关切到 `on` 要写的设置补丁 `{ <key>: on }`。
    #[must_use]
    pub fn patch(&self, on: bool) -> serde_json::Value {
        let mut patch = serde_json::Map::new();
        patch.insert(self.key.clone(), serde_json::Value::Bool(on));
        serde_json::Value::Object(patch)
    }
}

contract! {
    /// 首启引导卡（`StatusVM.onboarding`，WASM 批 2，M-02；TS `onboardStepModels`）。
    pub struct OnboardingVM {
        /// 引导未完成（`!settings.onboardingDone`）：卡片展开、侧栏胶囊让位给就绪进度
        pub active: bool,
        /// 五步（页面顺序，恒五项）
        pub steps: Vec<OnboardStepVM>,
        /// 已完成步数（侧栏 `status.readiness` 的 `{n}`、进度条 n / 5）
        pub ready: i64,
        /// 五步全绿（渲染层 400 ms 后折叠并写 `onboardingDone`）
        pub all_done: bool,
        /// 第 5 步分段的选中值；还没选过档时缺省（两项都不选中，IR2-G-11）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub ui_mode_pick: Option<UiMode>,
        /// 第 4 步因「正在对局」而算完成、但还没落盘：渲染层应写 `{ onboardingStep: previewStepValue }`
        ///（「开过又关掉预览」的会话记忆仍在渲染层，满足时同样写这个值）
        pub preview_mark_due: bool,
        /// 第 4 步落盘时要写的 `onboardingStep`（保留已选档那一位，IR-E-06 的位编码由宿主算）
        pub preview_step_value: i64,
        /// 卡片底部的就地开关（外审 U4，恒两项、页面顺序：内存读取、云统计）。跳过引导不另弹窗，状态页照旧
        pub toggles: Vec<OnboardToggleVM>,
    }
}
