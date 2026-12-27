//! 为体积较大的整帧结构在 Value 树上按字段解码；字段值沿用 ObjDe。
//! 战绩页使用独立薄行契约，不解码整条 MatchRecord。

mod archetypes;
mod arena;
mod builder;
mod cards;
mod combat;
mod deck_cache;
mod enums;
mod main_frame;
mod match_replies;
mod match_summary;
mod metadata;
mod outcomes;
mod overlay_frame;
mod replies;
mod restore;
mod settings_schema;
mod skin;
mod status;

pub(crate) use archetypes::{
    archetype_applied, archetype_matrix, archetype_report, archetype_reverted,
};
pub(crate) use builder::{decode_deck, encode_deck, hero_dbf, search_cards};
pub(crate) use cards::card_detail;
pub(crate) use deck_cache::{deck_analysis, deck_stats_batch};
pub(crate) use enums::{
    arena_mode_set_result, skin_base, skin_bg_fit, skin_bg_mode, skin_class_scheme,
    skin_semantic_scheme,
};
pub(crate) use main_frame::main_state;
pub(crate) use match_replies::{match_detail, match_page, match_replay};
pub(crate) use match_summary::{archive_summary, match_summary};
pub(crate) use metadata::{about_info, meta_decks};
pub(crate) use outcomes::{
    backup_data, clear_matches, diagnostics_export, ipc_result, open_result, pick_hs_dir,
    recheck_log_config, rotate_token, saved_path, set_ui_mode, skin_pick_image, stream_subscribed,
    twitch_auth,
};
pub(crate) use overlay_frame::{overlay_hotkey_payload, overlay_state, ui_text};
#[cfg(test)]
pub(crate) use replies::arena_run;
pub(crate) use replies::{arena_runs, saved_decks};
pub(crate) use restore::restore_data;
pub(crate) use settings_schema::settings_schema;
pub(crate) use skin::{
    ipc_applied, restore_settings, skin_draft, skin_import, skin_presets, skin_rename,
    skin_selection,
};

pub(crate) use status::status_row;
