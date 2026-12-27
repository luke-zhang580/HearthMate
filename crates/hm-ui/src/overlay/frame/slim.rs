//! 悬浮层二级投影（做法同主窗 `app/frame/slim.rs`）：[`super::OverlayState`] 里只部分读取的六个子树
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
//! （出厂值）的同名字段，其余五个与契约一样是逐字段缺省。
//!
//! 字段的读者（面板模块）写在字段文档里。防漂移由 `super::tests` 两处守卫：`same_name!` 逐字段同名搬（字段名或类型与
//! 契约不一致即编不过）；`slim_fields_match_the_contract` 按样例快照核线上名、形状与「必填 / 缺省」。
//!
//! 维护：悬浮层要读这几个子树里的新字段——在 `crate::slim_schema` 的对应声明中照抄契约字段（`super::tests` 的 `same_name!` 列表同步补上，少补一边
//! 编不过）。面板文件里以契约名别名引入（如 `use crate::overlay::frame::OvlGame as GameVM;`），读法与单测构造
//! （`GameVM { .., ..GameVM::default() }`）都不用改；新代码要写类型时照这样引入，不要再 `use hm_contract::types::GameVM`
//! 传进面板函数（类型不同，编不过）。

use hm_contract::deck_panel::MetaNotesVM;
use hm_contract::types::{
    AppSettings, ArenaLegendaryBucketVM, ArenaPackageHintVM, BgBoardCardVM, BgBoardSnapVM,
    BgCardRefVM, BgDuoBoardsVM, CardVM, CoinPlay, CreatedCardVM, DeckKnownCardVM, DeckRecord,
    DeckRunes, OppCardVM, OppGuessCardVM, OppHandCardVM, OppSummonedVM, OverlayPixelPos,
    OverlayRatioPos, OverlaySize, SideboardGroupVM, UiMode, WrTone,
};
#[cfg(test)]
use serde::Deserialize;

crate::slim_schema::slim_schema!(OvlSettings, define []);

impl Default for OvlSettings {
    /// 与契约 `AppSettings::default()`（出厂值）的同名字段相同。
    fn default() -> Self {
        let d = AppSettings::default();
        Self {
            click_through_locked: d.click_through_locked,
            pool_scroll_binding: d.pool_scroll_binding,
            assemble_pool_sort: d.assemble_pool_sort,
            mulligan_linger_mode: d.mulligan_linger_mode,
            arena_show_current_options: d.arena_show_current_options,
            show_board_play_order: d.show_board_play_order,
            overlay_show_stats_change: d.overlay_show_stats_change,
            overlay_show_plagues_on_top: d.overlay_show_plagues_on_top,
            sort_hand_by_zone_order: d.sort_hand_by_zone_order,
            opp_show_arena_legendary_buckets: d.opp_show_arena_legendary_buckets,
            overlay_counters_layout: d.overlay_counters_layout,
            overlay_counters_hub_scale: d.overlay_counters_hub_scale,
            extra_windows: d.extra_windows,
            hotkey_toggle_overlay: d.hotkey_toggle_overlay,
            overlay_enabled: d.overlay_enabled,
            overlay_font_scale: d.overlay_font_scale,
            overlay_hints_seen: d.overlay_hints_seen,
            overlay_opacity: d.overlay_opacity,
            overlay_pos_arena: d.overlay_pos_arena,
            overlay_pos_arena_deck: d.overlay_pos_arena_deck,
            overlay_pos_counters_hub: d.overlay_pos_counters_hub,
            overlay_pos_secret_cands: d.overlay_pos_secret_cands,
            overlay_pos_discover: d.overlay_pos_discover,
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

crate::slim_schema::slim_schema!(OvlHs, define []);

crate::slim_schema::slim_schema!(OvlMemReader, define []);

crate::slim_schema::slim_schema!(OvlHsWindow, define []);

crate::slim_schema::slim_schema!(OvlGame, define []);

crate::slim_schema::slim_schema!(OvlOpp, define []);

crate::slim_schema::slim_schema!(OvlDeck, define []);

crate::slim_schema::slim_schema!(OvlBg, define []);

crate::slim_schema::slim_schema!(OvlArenaOffer, define []);

crate::slim_schema::slim_schema!(OvlOfferCard, define []);

crate::slim_schema::slim_schema!(OvlArenaRedraft, define []);

crate::slim_schema::slim_schema!(OvlRedraftCard, define []);

crate::slim_schema::slim_schema!(OvlBgHero, define []);

crate::slim_schema::slim_schema!(OvlBoard, define []);

crate::slim_schema::slim_schema!(OvlBoardMinion, define []);
