//! 悬浮层二级投影（w4-size；做法同主窗 `app/frame/slim.rs`，r14-proj2）：[`super::OverlayState`] 里只部分读取的六个子树
//! `settings` / `hs` / `game` / `opp` / `deck` / `bg` 换成这里的精简结构，只声明悬浮层读到的字段。
//!
//! 口径与契约 `hm_contract::types::{AppSettings, HsVM, GameVM, OppVM, DeckVM, BgVM}` 逐字段相同：字段名（`camelCase`）、
//! 类型、serde 属性照抄；`Option` 缺键取 `None`，非 `Option` 照旧必填（缺键 / 类型不对即整帧解不出、退回合帧闸门，与契约
//! 一样）。帧里其余的键由 serde 按未知字段跳过（`&Value` 上是 O(1) 的 `visit_unit`，不解码、不分配），那些字段的反序列化、
//! `Clone` / `PartialEq`（子树记忆 `ctx::subtree` 要用）与析构代码不再链进悬浮层包。再往里收的几层：`hs.memReader` 只取
//! 悬停卡、`hs.hsWindow` 只看有无、`hs.arenaOffer` / `arenaRedraft` 只读卡表且卡只留候选 / 重抽行用到的字段、
//! `bg.heroes[]` 与 `board`（随从入场序）同理（[`OvlMemReader`] / [`OvlHsWindow`] / [`OvlOfferCard`] / [`OvlRedraftCard`] /
//! [`OvlBgHero`] / [`OvlBoard`] / [`OvlBoardMinion`]）；`board` 是第七个换类型的顶层子树。
//!
//! 与契约的唯一差别同一级投影：这些子树里悬浮层不读的字段坏了，以前整帧拒收，现在照收（宿主序列化的是同一份契约，
//! 不会产出这种帧）。不派生 `Serialize`（产品代码不序列化整帧；单测要按线上名逐字段核对，才在 `cfg(test)` 下派生，
//! 不带 `skip_serializing_if`，`None` 写成 `null`）。`Default` 与契约相同：[`OvlSettings`] 取 `AppSettings::default()`
//! （TS 出厂值）的同名字段，其余五个与契约一样是逐字段缺省。
//!
//! 字段的读者（面板模块）写在字段文档里。防漂移由 `super::tests` 两处守卫：`same_name!` 逐字段同名搬（字段名或类型与
//! 契约不一致即编不过）；`slim_fields_match_the_contract` 按样例快照核线上名、形状与「必填 / 缺省」。
//!
//! 维护：悬浮层要读这几个子树里的新字段——照抄契约字段加在这里（`super::tests` 的 `same_name!` 列表同步补上，少补一边
//! 编不过）。面板文件里以契约名别名引入（如 `use crate::overlay::frame::OvlGame as GameVM;`），读法与单测构造
//! （`GameVM { .., ..GameVM::default() }`）都不用改；新代码要写类型时照这样引入，不要再 `use hm_contract::types::GameVM`
//! 传进面板函数（类型不同，编不过）。

use hm_contract::deck_panel::MetaNotesVM;
use hm_contract::opp_panel::BoardKeywordMark;
use hm_contract::types::{
    AppSettings, ArenaPackageHintVM, BgBoardCardVM, BgBoardSnapVM, BgCardRefVM, BgDuoBoardsVM,
    CardVM, CoinPlay, CreatedCardVM, DeckKnownCardVM, DeckRecord, DeckRunes, OppCardVM,
    OppGuessCardVM, OppHandCardVM, OppSummonedVM, OverlayPixelPos, OverlayRatioPos, OverlaySize,
    OwnHandCardVM, SideboardGroupVM, UiMode, WrTone,
};
use serde::Deserialize;

/// `settings` 的悬浮层精简结构（契约 `AppSettings` 104 个字段里的 26 个）。
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[cfg_attr(test, derive(serde::Serialize))]
#[serde(rename_all = "camelCase")]
pub struct OvlSettings {
    /// 锁定态：`ctx`（`frame.locked`）、`hotkey`、`phase`
    pub click_through_locked: bool,
    /// 独立面板窗开关：`chime`（谁放回合提示音）、`phase`
    pub extra_windows: bool,
    /// 等待卡的热键提示：`deck/waiting`
    pub hotkey_toggle_overlay: String,
    /// 主播遮罩：`streamer`
    pub overlay_enabled: bool,
    /// 字号：`layout`、`phase`、`tools_pop`、`arena/stage`、`stage/{mulligan, hand_markers}`
    pub overlay_font_scale: f64,
    /// 等待卡的提示次数：`deck/waiting`
    pub overlay_hints_seen: i64,
    /// 「调整」弹层：`tools_pop`
    pub overlay_opacity: f64,
    /// 落位：`layout`、`arena/stage`
    pub overlay_pos_arena: OverlayPixelPos,
    /// 落位：`layout`
    pub overlay_pos_bg: OverlayPixelPos,
    /// 落位：`layout`
    pub overlay_pos_deck: OverlayPixelPos,
    /// 落位：`layout`、`stage/mulligan`
    pub overlay_pos_mulligan: OverlayPixelPos,
    /// 落位：`layout`
    pub overlay_pos_opp: OverlayPixelPos,
    /// 落位：`layout`、`stage/hand_markers`
    pub overlay_pos_opp_hand_markers: OverlayPixelPos,
    /// 主播遮罩位置：`streamer`
    pub overlay_pos_streamer_mask: OverlayRatioPos,
    /// 主播遮罩（战棋）位置：`streamer`
    pub overlay_pos_streamer_mask_bg: OverlayRatioPos,
    /// 预览模式：`layout`、`phase`、`streamer`
    pub overlay_preview: bool,
    /// 缩放：`layout`、`phase`、`arena/stage`、`stage/{mulligan, hand_markers}`
    pub overlay_scale: f64,
    /// 卡组面板尺寸：`layout`、`tools_pop`、`deck/header`
    pub overlay_size_deck: OverlaySize,
    /// 对手面板尺寸：`layout`、`tools_pop`、`opp/header`
    pub overlay_size_opp: OverlaySize,
    /// 发现区块：`hud/discover`
    pub show_discover: bool,
    /// 回合秒表：`deck/turn`
    pub show_timer: bool,
    /// 主播遮罩：`streamer`
    pub streamer_mask_always: bool,
    /// 主播遮罩：`streamer`
    pub streamer_mode: bool,
    /// 回合提示音：`chime`
    pub turn_sound: bool,
    /// 回合提示音音量：`chime`
    pub turn_sound_volume: f64,
    /// 专家模式：`ctx`（`frame.expert`）
    pub ui_mode: UiMode,
}

impl Default for OvlSettings {
    /// 与契约 `AppSettings::default()`（TS 出厂值）的同名字段相同。
    fn default() -> Self {
        let d = AppSettings::default();
        Self {
            click_through_locked: d.click_through_locked,
            extra_windows: d.extra_windows,
            hotkey_toggle_overlay: d.hotkey_toggle_overlay,
            overlay_enabled: d.overlay_enabled,
            overlay_font_scale: d.overlay_font_scale,
            overlay_hints_seen: d.overlay_hints_seen,
            overlay_opacity: d.overlay_opacity,
            overlay_pos_arena: d.overlay_pos_arena,
            overlay_pos_bg: d.overlay_pos_bg,
            overlay_pos_deck: d.overlay_pos_deck,
            overlay_pos_mulligan: d.overlay_pos_mulligan,
            overlay_pos_opp: d.overlay_pos_opp,
            overlay_pos_opp_hand_markers: d.overlay_pos_opp_hand_markers,
            overlay_pos_streamer_mask: d.overlay_pos_streamer_mask,
            overlay_pos_streamer_mask_bg: d.overlay_pos_streamer_mask_bg,
            overlay_preview: d.overlay_preview,
            overlay_scale: d.overlay_scale,
            overlay_size_deck: d.overlay_size_deck,
            overlay_size_opp: d.overlay_size_opp,
            show_discover: d.show_discover,
            show_timer: d.show_timer,
            streamer_mask_always: d.streamer_mask_always,
            streamer_mode: d.streamer_mode,
            turn_sound: d.turn_sound,
            turn_sound_volume: d.turn_sound_volume,
            ui_mode: d.ui_mode,
        }
    }
}

/// `hs` 的悬浮层精简结构（契约 `HsVM` 46 个字段里的 7 个）。
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[cfg_attr(test, derive(serde::Serialize))]
#[serde(rename_all = "camelCase")]
pub struct OvlHs {
    /// 等待卡的状态行：`deck/waiting`
    pub scene: Option<String>,
    /// 等待卡的状态行：`deck/waiting`
    pub process_running: bool,
    /// 独立卡组窗就绪（谁放回合提示音）：`chime`
    pub extra_deck_window_ready: Option<bool>,
    /// 内存读卡悬停卡：`zoom`
    pub mem_reader: Option<OvlMemReader>,
    /// 有无炉石窗口矩形：`stage/hand_markers`
    pub hs_window: Option<OvlHsWindow>,
    /// 独立竞技场窗三选一候选卡表：`arena/list`（只读 `cards`，见 [`OvlArenaOffer`]）
    pub arena_offer: Option<OvlArenaOffer>,
    /// 独立竞技场窗重抽参考卡表：`arena/list`（只读 `cards`，见 [`OvlArenaRedraft`]）
    pub arena_redraft: Option<OvlArenaRedraft>,
}

/// `hs.memReader` 的悬浮层精简结构（契约 `MemReaderVM` 只取悬停卡）。
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[cfg_attr(test, derive(serde::Serialize))]
#[serde(rename_all = "camelCase")]
pub struct OvlMemReader {
    /// 炉石窗口当前悬停卡：`zoom`（内存读卡悬停协同高亮）
    pub hover_card_id: Option<String>,
}

/// `hs.hsWindow` 的悬浮层精简结构：悬浮层只看有无（`stage/hand_markers`），不读任何字段。对象照收、`null` / 缺键为
/// `None`，与契约 `Option<HsWindowVM>` 的「有无」相同。
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[cfg_attr(test, derive(serde::Serialize))]
#[serde(rename_all = "camelCase")]
pub struct OvlHsWindow {}

/// `game` 的悬浮层精简结构（契约 `GameVM` 35 个字段里的 28 个）。
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[cfg_attr(test, derive(serde::Serialize))]
#[serde(rename_all = "camelCase")]
pub struct OvlGame {
    /// 对局中：`chime`、`hotkey`、`layout`、`streamer`、`deck/turn`、`hud/hp`
    pub in_game: bool,
    /// 当前 / 上回合动态牌池的失效边界：`zoom`
    pub turn: i64,
    /// 我方回合：`chime`、`deck/turn`
    pub my_turn: bool,
    /// 卡组面板标题回退的模式名：`deck/header`；卡牌大图 meta 行的竞技场判定：`zoom`
    pub game_type: Option<String>,
    /// `deck/header`
    pub format_type: Option<String>,
    /// `deck/header`
    pub my_class: Option<String>,
    /// 结算结果：`deck/turn`
    pub result: Option<String>,
    /// 回合秒表：`deck/turn`
    pub turn_started_at: Option<i64>,
    /// 先后手：`deck/header`
    pub coin_play: Option<CoinPlay>,
    /// 血量胶囊：`hud/hp`（以下 16 项同）
    pub my_hero_hp: Option<i64>,
    pub my_hero_max_hp: Option<i64>,
    pub my_hero_armor: Option<i64>,
    pub opp_hero_hp: Option<i64>,
    pub opp_hero_max_hp: Option<i64>,
    pub opp_hero_armor: Option<i64>,
    pub my_hero_keywords: Option<Vec<hm_contract::types::UiText>>,
    pub opp_hero_keywords: Option<Vec<hm_contract::types::UiText>>,
    pub my_mana: Option<i64>,
    pub opp_mana: Option<i64>,
    pub my_mana_max: Option<i64>,
    pub opp_mana_max: Option<i64>,
    pub my_hero_atk: Option<i64>,
    pub opp_hero_atk: Option<i64>,
    pub my_spell_power: Option<i64>,
    pub opp_spell_power: Option<i64>,
    /// 法术伤害倍数（2^k，k ≥ 1 才给）：`hud/hp`
    pub my_spell_power_double: Option<i64>,
    pub opp_spell_power_double: Option<i64>,
    /// 回合秒表：`deck/turn`；热键：`hotkey`；卡牌详情的查询上下文：`zoom`
    pub match_started_at: Option<i64>,
    /// 竞技场局：`deck/header`
    pub is_arena: Option<bool>,
    /// 主播遮罩到点：`streamer`
    pub streamer_mask_until: Option<i64>,
}

/// `opp` 的悬浮层精简结构（契约 `OppVM` 17 个字段里的 13 个）。
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[cfg_attr(test, derive(serde::Serialize))]
#[serde(rename_all = "camelCase")]
pub struct OvlOpp {
    /// 根与职业点的 `data-klass`：`opp`
    pub klass: Option<String>,
    /// 血量胶囊的手牌数：`hud/hp`
    pub hand_size: i64,
    /// 血量胶囊的牌库数：`hud/hp`
    pub deck_count: i64,
    /// 已打出：`opp/lists`、`opp`
    pub played: Vec<OppCardVM>,
    /// 衍生：`opp/lists`、`opp`
    pub summoned: Vec<OppSummonedVM>,
    /// 手牌：`opp/hand`、`opp`、`stage/hand_markers`
    pub hand: Vec<OppHandCardVM>,
    /// 导入卡组行：`opp/guess`、`opp`
    pub deck: Vec<CardVM>,
    /// `opp/guess`、`opp`
    pub deck_imported: bool,
    /// 导入卡组行的可信态：`opp/guess`
    pub deck_model_reliable: bool,
    /// 原型推测行：`opp/guess`、`opp`
    pub guess: Option<Vec<OppGuessCardVM>>,
    /// 牌库已知牌：`opp/lists`、`opp`
    pub deck_known: Vec<DeckKnownCardVM>,
    /// 竞技场卡包提示：`opp/lists`、`opp`
    pub arena_package_hints: Option<Vec<ArenaPackageHintVM>>,
    /// 导入卡组行的概率列：`opp/guess`
    #[serde(default)]
    pub odds_column: Option<bool>,
}

/// `deck` 的悬浮层精简结构（包含底栏的牌库与手牌汇总）。
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[cfg_attr(test, derive(serde::Serialize))]
#[serde(rename_all = "camelCase")]
pub struct OvlDeck {
    /// 卡组面板标题：`deck/header`
    pub name: String,
    /// 底栏剩余张数：`deck/footer`
    pub total_remaining: i64,
    /// 底栏手牌汇总；不再重复渲染我方手牌列表。
    pub hand_size: i64,
    /// 主列表：`deck`、`deck/rows`、`deck/footer`
    pub cards: Vec<CardVM>,
    /// 衍生行：`deck`、`deck/rows`
    pub created_cards: Vec<CreatedCardVM>,
    /// 未知行：`deck`、`deck/rows`
    pub unknown_count: i64,
    /// 备牌区：`deck`、`deck/rows`
    pub sideboards: Vec<SideboardGroupVM>,
    /// 我方手牌：`deck`、`deck/hand`
    pub hand: Option<Vec<OwnHandCardVM>>,
    /// DK 符文：`deck/header`
    pub runes: Option<DeckRunes>,
    /// 战绩 chip：`deck/header`
    pub record: Option<DeckRecord>,
    /// 牌库顶已知：`deck`、`deck/known`
    pub top_known: Vec<DeckKnownCardVM>,
    /// 牌库底已知：`deck`、`deck/known`
    pub bottom_known: Vec<DeckKnownCardVM>,
    /// 模型失真（撤概率列）：`deck/rows`
    pub model_tainted: Option<bool>,
    /// 概率列：`deck/rows`
    pub odds_column: Option<bool>,
    /// meta 提示：`deck/rows`
    pub meta_notes: Option<MetaNotesVM>,
    /// 选卡组弹层「当前那套」：`tools_pop`
    #[serde(default)]
    pub lib_deck_id: Option<String>,
}

/// `bg` 的悬浮层精简结构（契约 `BgVM` 18 个字段里的 6 个；战棋面板其余内容读宿主 `BgPanelVM`）。
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[cfg_attr(test, derive(serde::Serialize))]
#[serde(rename_all = "camelCase")]
pub struct OvlBg {
    /// 英雄表：`bg`、`bg/heroes`（见 [`OvlBgHero`]）
    pub heroes: Vec<OvlBgHero>,
    /// 畸变：`bg/env`
    pub anomaly: Option<BgCardRefVM>,
    /// 我方饰品：`bg/env`
    pub my_trinkets: Option<Vec<BgCardRefVM>>,
    /// 将成三连：`bg/env`
    pub triples_near: Option<Vec<BgCardRefVM>>,
    /// 上一场战斗我方盘面：`bg/combat`
    pub my_combat_board: Option<BgBoardSnapVM>,
    /// 双打两队盘面：`bg/combat`
    pub duo_boards: Option<BgDuoBoardsVM>,
}

/// `hs.arenaOffer` 的悬浮层精简结构：独立竞技场窗只读三选一候选卡表（`arena/list`）。
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[cfg_attr(test, derive(serde::Serialize))]
#[serde(rename_all = "camelCase")]
pub struct OvlArenaOffer {
    pub cards: Vec<OvlOfferCard>,
}

/// `hs.arenaOffer.cards[]` 的悬浮层精简结构（契约 `ArenaOfferCard` 29 个字段里的 9 个；`arena/list` 的候选行）。
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[cfg_attr(test, derive(serde::Serialize))]
#[serde(rename_all = "camelCase")]
pub struct OvlOfferCard {
    pub card_id: String,
    pub name: String,
    pub cost: i64,
    pub rarity: Option<String>,
    pub wr: Option<f64>,
    pub wr_tone: Option<WrTone>,
    pub low_data: Option<bool>,
    pub recommended: Option<bool>,
    pub is_package_card: Option<bool>,
}

/// `hs.arenaRedraft` 的悬浮层精简结构：独立竞技场窗只读重抽参考卡表（`arena/list`）。
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[cfg_attr(test, derive(serde::Serialize))]
#[serde(rename_all = "camelCase")]
pub struct OvlArenaRedraft {
    pub cards: Vec<OvlRedraftCard>,
}

/// `hs.arenaRedraft.cards[]` 的悬浮层精简结构（契约 `ArenaRedraftCardVM` 11 个字段里的 5 个；`arena/list` 的重抽行）。
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[cfg_attr(test, derive(serde::Serialize))]
#[serde(rename_all = "camelCase")]
pub struct OvlRedraftCard {
    pub card_id: String,
    pub name: String,
    pub cost: i64,
    pub low_data: Option<bool>,
    pub replace_count: Option<i64>,
}

/// `bg.heroes[]` 的悬浮层精简结构（契约 `BgHeroVM` 线上 15 个字段里的 9 个；英雄行 / 盘面提示读宿主 `BgPanelVM`
/// 之外的这几项：`bg`、`bg/heroes`）。
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[cfg_attr(test, derive(serde::Serialize))]
#[serde(rename_all = "camelCase")]
pub struct OvlBgHero {
    pub hero_card_id: String,
    pub name: String,
    pub tech_level: Option<i64>,
    pub place: Option<i64>,
    pub is_mine: Option<bool>,
    pub is_next_opponent: Option<bool>,
    pub last_board: Option<Vec<BgBoardCardVM>>,
    pub boards: Option<Vec<BgBoardSnapVM>>,
    pub is_teammate: Option<bool>,
}

/// `board` 的悬浮层精简结构（随从入场序：`hud/play_order`）。
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[cfg_attr(test, derive(serde::Serialize))]
#[serde(rename_all = "camelCase")]
pub struct OvlBoard {
    pub mine: Vec<OvlBoardMinion>,
    pub opp: Vec<OvlBoardMinion>,
}

/// `board.mine[]` / `board.opp[]` 的悬浮层精简结构（契约 `BoardMinionVM` 21 个字段里的 7 个；关键词角标读宿主
/// 算好的 `marks`、身材读 `atkHp`，逐项布尔不读：`hud/play_order`）。
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[cfg_attr(test, derive(serde::Serialize))]
#[serde(rename_all = "camelCase")]
pub struct OvlBoardMinion {
    pub entity_id: Option<i64>,
    pub assemble: Option<hm_contract::types::AssembleComponentVM>,
    pub card_id: String,
    pub name: String,
    pub cost: i64,
    pub play_index: i64,
    pub titan_used: Option<i64>,
    /// 技能总数（古神 4；缺省按泰坦 3，F1-01）
    #[serde(default)]
    pub titan_max: Option<i64>,
    #[serde(default)]
    pub marks: Option<Vec<BoardKeywordMark>>,
    #[serde(default)]
    pub atk_hp: Option<String>,
    #[serde(default)]
    pub keywords: Option<Vec<hm_contract::types::UiText>>,
}
