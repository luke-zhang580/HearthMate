//! 契约镜像（PoC 专用，**临时**）。
//!
//! 并行包 r7-wasm0a 正在把 `hm-core::types` 抽成纯类型 crate `hm-contract`，尚未合入。PoC 先在这里
//! 按 `crates/hm-core/src/types.rs` 的字段名与 serde 口径（`rename_all = "camelCase"`、可选字段
//! `skip_serializing_if`）镜像**本 PoC 读到的最小子集**；未列出的字段由 serde 忽略，所以宿主整帧
//! `AppState` 与 `fixtures/deck-frame.json` 都能直接反序列化进来。
//!
//! 合入 hm-contract 后：删除本文件，`AppStateLite` → `hm_contract::AppState`、`OverlaySettings` →
//! `hm_contract::AppSettings`，其余同名类型直接换路径（字段名一致）。`StatusFrame` / `HealthVM`
//! 目前宿主没有对应类型（台账 §1.1 M-00 的 VM 缺口 `StatusVM.health`），批 1 在宿主补上后再对齐。

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// 我方记牌器里的一张牌（镜像 `hm_core::types::CardVM`）。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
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
}

/// 本机同牌表战绩（镜像 `DeckRecord`；`rate` 是 0–100 的百分数）。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DeckRecord {
    pub w: i64,
    pub l: i64,
    pub rate: f64,
}

/// 我方卡组面板（镜像 `DeckVM` 的子集）。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DeckVM {
    pub name: String,
    pub total_remaining: i64,
    pub hand_size: i64,
    pub cards: Vec<CardVM>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub record: Option<DeckRecord>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model_tainted: Option<bool>,
}

/// 对局信息（镜像 `GameVM` 的子集；`coinPlay` 在宿主是枚举，这里按字符串读）。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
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
    pub coin_play: Option<String>,
}

/// 面板尺寸（镜像 `OverlaySize`；`h <= 0` 表示自动高度）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct OverlaySize {
    pub w: f64,
    pub h: f64,
}

impl Default for OverlaySize {
    fn default() -> Self {
        Self { w: 280.0, h: -1.0 }
    }
}

/// 悬浮层用到的设置子集（镜像 `AppSettings`；缺省值照抄宿主出厂值）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct OverlaySettings {
    pub overlay_opacity: f64,
    pub overlay_font_scale: f64,
    pub overlay_scale: f64,
    pub click_through_locked: bool,
    pub overlay_show_drawn: bool,
    pub overlay_draw_odds: bool,
    pub overlay_size_deck: OverlaySize,
}

impl Default for OverlaySettings {
    fn default() -> Self {
        Self {
            overlay_opacity: 0.94,
            overlay_font_scale: 1.0,
            overlay_scale: 1.0,
            click_through_locked: false,
            overlay_show_drawn: true,
            overlay_draw_odds: true,
            overlay_size_deck: OverlaySize::default(),
        }
    }
}

/// 宿主整帧（镜像 `AppState` 的子集）。
///
/// `i18n` 只在 `get-state` 回包里是整字典；`state` 热帧不带字典（M-04），反序列化后为空表，
/// 调用方据此保留上一份字典。`settings` 是低频分片（`STATE_SHARD_KEYS`）：热帧里没有它，
/// 所以这里是 `Option`，缺省时沿用上一份（新值从 `state-shard` 事件来）。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AppStateLite {
    pub seq: i64,
    pub lang: String,
    #[serde(skip_serializing_if = "HashMap::is_empty")]
    pub i18n: HashMap<String, String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub settings: Option<OverlaySettings>,
    pub game: GameVM,
    pub deck: Option<DeckVM>,
}

/// `state-shard` 事件载荷（低频分片，PoC 只关心 `settings`）。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct StateShardLite {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub settings: Option<OverlaySettings>,
}

/// 结论条复述的那一行（对应 TS `app.ts` 的 `ErrRowSummary`：行名 + 短因）。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RowSummary {
    pub row: String,
    pub reason: String,
}

/// 状态页健康汇总（对应 TS `app.ts` 的 `HealthCounts`）。宿主暂无此 VM——TS 至今是扫状态页 DOM
/// 的 `.kv.err/.warn` 类名算出来的（台账 M-00「不够」一栏）；PoC 从 `fixtures/status-frame.json` 读。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct HealthVM {
    pub err: i64,
    pub warn: i64,
    pub unknown: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_err: Option<RowSummary>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_unknown: Option<RowSummary>,
}

/// 状态页 PoC 的样例帧。`sampleErr` 只给帧驱动用：合成帧切到 err 态时复述这一行。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct StatusFrame {
    pub seq: i64,
    pub lang: String,
    pub health: HealthVM,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sample_err: Option<RowSummary>,
}
