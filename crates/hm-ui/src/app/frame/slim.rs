//! 主窗二级投影：[`super::MainState`] 的 `settings` / `hs` / `opp` / `game` / `cardsDb` / `cloud`
//! 只声明主窗直接读到的字段。
//!
//! 口径与契约逐字段相同：字段名（`camelCase`）、类型照抄；
//! `Option` 缺键取 `None`，非 `Option` 照旧必填（缺键 / 类型不对即整帧解不出、退回合帧闸门，与契约一样）。帧里其余的键
//! 由 serde 按未知字段跳过（`&Value` 上是 O(1) 的 `visit_unit`，不解码、不分配）——那些字段的反序列化代码（如
//! `opp.deck` / `played` / `hand` 的 `CardVM` 列表、`hs` 的十几个状态子 VM）不再链进主窗包。
//!
//! 与契约的唯一差别同一级投影：这些子树里主窗不读的字段坏了，以前整帧拒收，现在照收（宿主序列化的是同一份契约，
//! 不会产出这种帧）。不派生 `Serialize`（产品代码不序列化整帧；单测要按线上名逐字段核对，才在 `cfg(test)` 下派生，
//! 不带 `skip_serializing_if`，`None` 写成 `null`）。
//!
//! 每个字段的读点（@ 50be8a06）写在字段文档里。防漂移由 `super::tests` 两处守卫：`same_name!` 逐字段同名搬（字段名或
//! 类型与契约不一致即编不过）；`slim_fields_match_the_contract` 按样例快照核线上名、形状与「必填 / 缺省」。
//! 主窗要读这几个子树的新字段：在 `crate::slim_schema` 的对应声明中照抄契约字段（`super::tests` 的 `same_name!` 列表同步补上），文档写上读点。

use hm_contract::skin::SkinSettings;
use hm_contract::types::{
    ArenaOfferVM, ArenaRedraftVM, ArenaSeasonVM, CardsDbStatus, CloudArenaClassesVM, CounterModes,
    HotkeyRegisterFailure, HttpOverlayErrorVM, LostMatchesVM, SkinBase, SkinBgFit, SkinBgMode,
    SkinClassScheme, SkinSemanticScheme, UiMode,
};
use serde::Deserialize;

crate::slim_schema::slim_schema!(MainDeckStats, define []);

crate::slim_schema::slim_schema!(MainDeckStatsBatchReply, define []);

crate::slim_schema::slim_schema!(MainDeckAnalysis, define []);

#[cfg(test)]
impl From<hm_contract::ipc::DeckStats> for MainDeckStats {
    fn from(s: hm_contract::ipc::DeckStats) -> Self {
        Self {
            active_limit: s.active_limit,
            w: s.w,
            l: s.l,
            total: s.total,
            rate: s.rate,
            by_name_count: s.by_name_count,
            by_opp_rows: s.by_opp_rows,
            rate_tone: s.rate_tone,
        }
    }
}

#[cfg(test)]
impl From<hm_contract::types::DeckAnalysis> for MainDeckAnalysis {
    fn from(a: hm_contract::types::DeckAnalysis) -> Self {
        Self {
            curve: a.curve,
            types: a.types,
            rarity: a.rarity,
            dust: a.dust,
            runes: a.runes,
            unknown_cards: a.unknown_cards,
        }
    }
}

crate::slim_schema::slim_schema!(MainArenaRun, define []);

#[cfg(test)]
impl From<hm_contract::ipc::ArenaRunRow> for MainArenaRun {
    fn from(r: hm_contract::ipc::ArenaRunRow) -> Self {
        Self {
            id: r.id,
            start_ts: r.start_ts,
            hero_card_id: r.hero_card_id,
            hero_name: r.hero_name,
            picks: r.picks,
            redrafting: r.redrafting,
            mode: r.mode,
            done: r.done,
            wins: r.wins,
            losses: r.losses,
            score: r.score,
            stats_mode: r.stats_mode,
            ref_cards: r.ref_cards,
            sideboards: r.sideboards,
            offer: r.offer,
            tone: r.tone,
            curve: r.curve,
            display_count: r.display_count,
            ref_klass: r.ref_klass,
            high_win_rank: r.high_win_rank,
        }
    }
}

crate::slim_schema::slim_schema!(MainHealth, define []);

crate::slim_schema::slim_schema!(MainStatus, define []);

crate::slim_schema::slim_schema!(MainMatchSummary, define []);

#[cfg(test)]
impl From<hm_contract::types::MatchSummary> for MainMatchSummary {
    fn from(s: hm_contract::types::MatchSummary) -> Self {
        Self {
            w: s.w,
            l: s.l,
            tied: s.tied,
            total: s.total,
            facets: s.facets,
            first_ts: s.first_ts,
            last_ts: s.last_ts,
            streak: s.streak,
            scope: s.scope,
            mulligan: s.mulligan,
            share_card: s.share_card,
            rank_series: s.rank_series,
            bg_rating_series: s.bg_rating_series,
            month_trend: s.month_trend,
            filter_options: s.filter_options,
            bg_only_metrics: s.bg_only_metrics,
            bar_rows: s.bar_rows,
            bg_stats: s.bg_stats,
        }
    }
}

crate::slim_schema::slim_schema!(MainDeck, define []);

crate::slim_schema::slim_schema!(MainCard, define []);

crate::slim_schema::slim_schema!(MainSideboard, define []);

crate::slim_schema::slim_schema!(MainSettings, define []);

impl Default for MainSettings {
    fn default() -> Self {
        let skin = SkinSettings::default();
        Self {
            overlay_enabled: true,
            overlay_preview: false,
            overlay_opacity: 0.94,
            counter_modes: hm_contract::types::default_counter_modes(),
            show_session: true,
            http_overlay_enabled: false,
            http_overlay_port: 9666,
            cloud_stats_enabled: true,
            memory_reader_enabled: true,
            streamer_mode: false,
            skin_preset: skin.skin_preset,
            skin_base: skin.skin_base,
            skin_bg_mode: skin.skin_bg_mode,
            skin_bg_color: skin.skin_bg_color,
            skin_bg_image: skin.skin_bg_image,
            skin_bg_mask: skin.skin_bg_mask,
            skin_bg_blur: skin.skin_bg_blur,
            skin_bg_fit: skin.skin_bg_fit,
            skin_accent: skin.skin_accent,
            skin_class_scheme: skin.skin_class_scheme,
            skin_semantic_scheme: skin.skin_semantic_scheme,
            skin_advanced_json: skin.skin_advanced_json,
            onboarding_done: false,
            ui_mode: UiMode::Normal,
            prev_settings_snapshot: "{}".to_owned(),
            last_seen_version: String::new(),
        }
    }
}

impl From<&MainSettings> for SkinSettings {
    fn from(s: &MainSettings) -> Self {
        Self {
            skin_preset: s.skin_preset.clone(),
            skin_base: s.skin_base,
            skin_bg_mode: s.skin_bg_mode,
            skin_bg_color: s.skin_bg_color.clone(),
            skin_bg_image: s.skin_bg_image.clone(),
            skin_bg_mask: s.skin_bg_mask,
            skin_bg_blur: s.skin_bg_blur,
            skin_bg_fit: s.skin_bg_fit,
            skin_accent: s.skin_accent.clone(),
            skin_class_scheme: s.skin_class_scheme,
            skin_semantic_scheme: s.skin_semantic_scheme,
            skin_advanced_json: s.skin_advanced_json.clone(),
        }
    }
}

crate::slim_schema::slim_schema!(MainCloud, define []);

crate::slim_schema::slim_schema!(MainHs, define []);

crate::slim_schema::slim_schema!(MainOpp, define []);

crate::slim_schema::slim_schema!(MainGame, define []);

crate::slim_schema::slim_schema!(MainCardsDb, define []);
