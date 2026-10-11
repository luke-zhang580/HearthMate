//! 主窗整帧投影 [`MainState`] 在帧树上按字段手写解（main-size2b）：替代 `MainState`、`AppSettings`（104 个字段）与四个主窗
//! 精简结构的 derive `visit_map`（twiggy @e98c13c8 未优化字节：`AppSettings` 的 Visitor 29.5 K、`visit_object::<MainState>`
//! 17.4 K、`MainHs` 9.1 K）。经 [`crate::state::Frame::decode`] 接进整帧解码；derive 版只留给单测对拍，生产路径不再引用。
//!
//! 口径同 [`Fields`]：与 derive 经 `ObjDe` 同成败、同值、同报错。缺失字段报的是声明序第一个，所以下面每个结构体字面量的
//! 字段顺序必须与结构体声明序一致。守卫：
//! - 契约给 `AppSettings` / 精简结构加字段，这里的结构体字面量（不带 `..`）编不过；
//! - 键名写错、顺序放错、漏读：单测 `app_settings_reads_exactly_the_serialized_keys_in_order` 从空对象起逐个补上手写路径报缺的键，
//!   核对它认的键与顺序等于 `AppSettings` 序列化的键与顺序；其余结构体由逐键删 / 换值与 derive 的对拍兜住。

use hm_contract::types::AppSettings;
use serde_json::{Error, Value};

use crate::app::{MainCardsDb, MainGame, MainHs, MainOpp, MainState};
use crate::value_de::Fields;

/// 主窗整帧（同 `MainState` 的 derive；`settings_json` 是 `#[serde(skip)]`，取缺省值，交付时由 `keep_raw` 填）。
pub(crate) fn main_state(v: &Value) -> Result<MainState, Error> {
    let mut f = Fields::of(v, "MainState")?;
    let out = MainState {
        seq: f.req("seq"),
        arena_revision: f.req("arenaRevision"),
        matches_revision: f.req("matchesRevision"),
        lang: f.req("lang"),
        settings: f.req_with("settings", app_settings),
        hs: f.req_with("hs", main_hs),
        cards_db: f.req_with("cardsDb", main_cards_db),
        deck: f.opt("deck"),
        opp: f.req_with("opp", main_opp),
        game: f.req_with("game", main_game),
        session: f.opt("session"),
        cloud: f.opt("cloud"),
        status: f.opt("status"),
        skin: f.opt("skin"),
        settings_json: Default::default(),
    };
    f.finish(out)
}

/// 应用设置（同 `AppSettings` 的 derive：104 个字段全部必填，没有字段级 serde 属性；顺序 = 声明序）。
fn app_settings(v: &Value) -> Result<AppSettings, Error> {
    let mut f = Fields::of(v, "AppSettings")?;
    let out = AppSettings {
        lang: f.req("lang"),
        overlay_enabled: f.req("overlayEnabled"),
        overlay_preview: f.req("overlayPreview"),
        overlay_scale: f.req("overlayScale"),
        overlay_opacity: f.req("overlayOpacity"),
        overlay_font_scale: f.req("overlayFontScale"),
        click_through_locked: f.req("clickThroughLocked"),
        show_opponent_panel: f.req("showOpponentPanel"),
        show_secrets: f.req("showSecrets"),
        show_opp_hand_markers: f.req("showOppHandMarkers"),
        show_counters: f.req("showCounters"),
        counter_modes: f.req("counterModes"),
        show_grave: f.req("showGrave"),
        show_timer: f.req("showTimer"),
        show_opp_deck_guess: f.req("showOppDeckGuess"),
        overlay_show_drawn: f.req("overlayShowDrawn"),
        overlay_draw_odds: f.req("overlayDrawOdds"),
        show_effects: f.req("showEffects"),
        show_play_order: f.req("showPlayOrder"),
        show_bg_panel: f.req("showBgPanel"),
        show_discover: f.req("showDiscover"),
        show_session: f.req("showSession"),
        auto_detect_deck: f.req("autoDetectDeck"),
        hs_path: f.req("hsPath"),
        overlay_pos_deck: f.req("overlayPosDeck"),
        overlay_pos_opp: f.req("overlayPosOpp"),
        overlay_pos_bg: f.req("overlayPosBg"),
        overlay_pos_arena: f.req("overlayPosArena"),
        overlay_pos_mulligan: f.req("overlayPosMulligan"),
        overlay_pos_opp_hand_markers: f.req("overlayPosOppHandMarkers"),
        overlay_size_deck: f.req("overlaySizeDeck"),
        overlay_size_opp: f.req("overlaySizeOpp"),
        overlay_hide_when_unfocused: f.req("overlayHideWhenUnfocused"),
        notify_turn_flash: f.req("notifyTurnFlash"),
        hotkey_toggle_overlay: f.req("hotkeyToggleOverlay"),
        hotkey_toggle_lock: f.req("hotkeyToggleLock"),
        hotkey_panel_deck: f.req("hotkeyPanelDeck"),
        hotkey_panel_opp: f.req("hotkeyPanelOpp"),
        hotkey_panel_bg: f.req("hotkeyPanelBg"),
        hotkey_panel_arena: f.req("hotkeyPanelArena"),
        hotkey_next_deck: f.req("hotkeyNextDeck"),
        tray_resident: f.req("trayResident"),
        minimize_to_tray: f.req("minimizeToTray"),
        start_minimized: f.req("startMinimized"),
        auto_launch: f.req("autoLaunch"),
        clipboard_watch: f.req("clipboardWatch"),
        clipboard_notify: f.req("clipboardNotify"),
        check_updates: f.req("checkUpdates"),
        record_friendly_matches: f.req("recordFriendlyMatches"),
        extra_windows: f.req("extraWindows"),
        extra_win_deck_bounds: f.req("extraWinDeckBounds"),
        extra_win_opp_bounds: f.req("extraWinOppBounds"),
        extra_win_bg_bounds: f.req("extraWinBgBounds"),
        extra_win_arena_bounds: f.req("extraWinArenaBounds"),
        obs_enabled: f.req("obsEnabled"),
        obs_url: f.req("obsUrl"),
        obs_password: f.req("obsPassword"),
        obs_allow_remote: f.req("obsAllowRemote"),
        turn_sound: f.req("turnSound"),
        turn_sound_volume: f.req("turnSoundVolume"),
        twitch_enabled: f.req("twitchEnabled"),
        twitch_channel: f.req("twitchChannel"),
        twitch_nick: f.req("twitchNick"),
        twitch_oauth: f.req("twitchOauth"),
        http_overlay_enabled: f.req("httpOverlayEnabled"),
        http_overlay_port: f.req("httpOverlayPort"),
        cloud_stats_enabled: f.req("cloudStatsEnabled"),
        meta_demo_mode: f.req("metaDemoMode"),
        proxy_mode: f.req("proxyMode"),
        proxy_url: f.req("proxyUrl"),
        cn_cards_fallback: f.req("cnCardsFallback"),
        constructed_rank: f.req("constructedRank"),
        constructed_time: f.req("constructedTime"),
        bg_mmr_slice: f.req("bgMmrSlice"),
        bg_time_slice: f.req("bgTimeSlice"),
        arena_time_slice: f.req("arenaTimeSlice"),
        memory_reader_enabled: f.req("memoryReaderEnabled"),
        streamer_mode: f.req("streamerMode"),
        streamer_mask_always: f.req("streamerMaskAlways"),
        overlay_pos_streamer_mask: f.req("overlayPosStreamerMask"),
        overlay_pos_streamer_mask_bg: f.req("overlayPosStreamerMaskBg"),
        skin_preset: f.req("skinPreset"),
        skin_base: f.req("skinBase"),
        skin_bg_mode: f.req("skinBgMode"),
        skin_bg_color: f.req("skinBgColor"),
        skin_bg_image: f.req("skinBgImage"),
        skin_bg_mask: f.req("skinBgMask"),
        skin_bg_blur: f.req("skinBgBlur"),
        skin_bg_fit: f.req("skinBgFit"),
        skin_accent: f.req("skinAccent"),
        skin_class_scheme: f.req("skinClassScheme"),
        skin_semantic_scheme: f.req("skinSemanticScheme"),
        skin_advanced_json: f.req("skinAdvancedJson"),
        onboarding_done: f.req("onboardingDone"),
        onboarding_step: f.req("onboardingStep"),
        ui_mode: f.req("uiMode"),
        prev_settings_snapshot: f.req("prevSettingsSnapshot"),
        overlay_hints_seen: f.req("overlayHintsSeen"),
        last_seen_version: f.req("lastSeenVersion"),
        bg_pinned_minions: f.req("bgPinnedMinions"),
        bg_pinned_races: f.req("bgPinnedRaces"),
        bg_pins_remember: f.req("bgPinsRemember"),
        settings_version: f.req("settingsVersion"),
        main_win_bounds: f.req("mainWinBounds"),
        backup_quota_gb: f.req("backupQuotaGb"),
    };
    f.finish(out)
}

/// 主窗精简 `hs`（同 `MainHs` 的 derive；`Option` 字段缺键即 `None`）。
fn main_hs(v: &Value) -> Result<MainHs, Error> {
    let mut f = Fields::of(v, "MainHs")?;
    let out = MainHs {
        app_version: f.opt("appVersion"),
        hs_path_rejected: f.opt("hsPathRejected"),
        update_available: f.opt("updateAvailable"),
        update_source_configured: f.req("updateSourceConfigured"),
        hotkey_register_error: f.opt("hotkeyRegisterError"),
        http_overlay_ready: f.opt("httpOverlayReady"),
        arena_season: f.opt("arenaSeason"),
        arena_offer: f.opt("arenaOffer"),
        card_sets_degraded: f.opt("cardSetsDegraded"),
        arena_redraft: f.opt("arenaRedraft"),
        hotkey_register_failures: f.opt("hotkeyRegisterFailures"),
        lost_matches: f.opt("lostMatches"),
        obs_secret_issue: f.opt("obsSecretIssue"),
        twitch_secret_issue: f.opt("twitchSecretIssue"),
    };
    f.finish(out)
}

/// 主窗精简 `cardsDb`（同 `MainCardsDb` 的 derive）。
fn main_cards_db(v: &Value) -> Result<MainCardsDb, Error> {
    let mut f = Fields::of(v, "MainCardsDb")?;
    let out = MainCardsDb {
        status: f.req("status"),
        locale: f.req("locale"),
        count: f.req("count"),
        build: f.opt("build"),
    };
    f.finish(out)
}

/// 主窗精简 `opp`（同 `MainOpp` 的 derive）。
fn main_opp(v: &Value) -> Result<MainOpp, Error> {
    let mut f = Fields::of(v, "MainOpp")?;
    let out = MainOpp {
        name: f.opt("name"),
        deck_imported: f.req("deckImported"),
    };
    f.finish(out)
}

/// 主窗精简 `game`（同 `MainGame` 的 derive）。
fn main_game(v: &Value) -> Result<MainGame, Error> {
    let mut f = Fields::of(v, "MainGame")?;
    let out = MainGame {
        in_game: f.req("inGame"),
        game_type: f.opt("gameType"),
        format_type: f.opt("formatType"),
        my_class: f.opt("myClass"),
        result: f.opt("result"),
        is_arena: f.opt("isArena"),
    };
    f.finish(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::value_de::parity::{check_frame_with, sample};
    use crate::value_de::ObjDe;
    use serde::de::DeserializeOwned;
    use serde_json::{json, Map};

    /// hm-app 的出厂设置夹具（TS `defaultSettings('en-US')` 的产物，104 键）。
    const TS_DEFAULTS: &str =
        include_str!("../../../hm-app/tests/fixtures/ts-default-settings.json");

    /// 手写与 derive（经 `ObjDe`，即改前的生产路径）同成败、同值、同报错。
    fn same<T: DeserializeOwned + PartialEq + std::fmt::Debug>(
        v: &Value,
        ours: fn(&Value) -> Result<T, Error>,
        what: &str,
    ) {
        let mine = ours(v).map_err(|e| e.to_string());
        let derive = T::deserialize(ObjDe(v)).map_err(|e| e.to_string());
        assert_eq!(mine, derive, "{what}");
    }

    /// 换值用的几种错类型 / 边界值。两条路的字段值都经 `ObjDe`，结构体位置喂数组也同口径，不必跳过。
    fn swaps() -> [Value; 12] {
        [
            Value::Null,
            json!(true),
            json!(0),
            json!(-1),
            json!(1.5),
            json!(u64::MAX),
            json!("x"),
            json!("auto"),
            json!({}),
            json!({ "x": 1 }),
            json!([]),
            json!(["x"]),
        ]
    }

    /// 对象 `base` 上的全套对拍：原样；逐键删；逐键换成 [`swaps`] 的每一种；整个值不是对象；`pairs` 时再核两两出错
    /// （一个换成 `"x"`，另一个换成 `{}` 或删掉，键序先后两种都有），即多处出错时报哪一个。
    fn check_keys<T: DeserializeOwned + PartialEq + std::fmt::Debug>(
        base: &Value,
        ours: fn(&Value) -> Result<T, Error>,
        pairs: bool,
        what: &str,
    ) {
        same(base, ours, &format!("{what}：原样"));
        assert!(ours(base).is_ok(), "{what}：样例解得出");
        let keys: Vec<String> = base.as_object().expect("对象").keys().cloned().collect();
        assert!(!keys.is_empty(), "{what}：样例有键");
        for key in &keys {
            let mut v = base.clone();
            v.as_object_mut().expect("对象").shift_remove(key);
            same(&v, ours, &format!("{what}：删 {key}"));
            for swap in swaps() {
                let mut v = base.clone();
                v[key.as_str()] = swap.clone();
                same(&v, ours, &format!("{what}：{key} = {swap}"));
            }
        }
        if pairs {
            for a in &keys {
                for b in &keys {
                    if a == b {
                        continue;
                    }
                    let mut v = base.clone();
                    v[a.as_str()] = json!("x");
                    v[b.as_str()] = json!({});
                    same(&v, ours, &format!("{what}：{a} 与 {b} 同时出错"));
                    v.as_object_mut().expect("对象").shift_remove(b);
                    same(&v, ours, &format!("{what}：{a} 出错且删 {b}"));
                }
            }
        }
        for v in [Value::Null, json!("x"), json!(1), json!([]), json!([1])] {
            same(&v, ours, &format!("{what}：整个值是 {v}"));
        }
    }

    /// 样例快照只留主窗读的 14 个顶层键，外加两个主窗不读的键（解码时按未知字段跳过）。
    fn main_frame_sample() -> Value {
        let Value::Object(all) = sample() else {
            panic!("样例快照是对象");
        };
        let kept: Map<String, Value> = all
            .into_iter()
            .filter(|(k, _)| {
                hm_contract::ipc::MAIN_PROJECTION_KEYS.contains(&k.as_str())
                    || k == "i18n"
                    || k == "board"
            })
            .collect();
        assert!(kept.len() >= hm_contract::ipc::MAIN_PROJECTION_KEYS.len());
        Value::Object(kept)
    }

    /// `AppSettings`：样例快照里的设置与 hm-app 的出厂设置夹具，手写与 derive 逐例同（样例再核两两出错）。
    #[test]
    fn app_settings_decode_like_the_derive() {
        // 两份夹具都带齐 `AppSettings` 序列化的全部键：逐键删 / 换值覆盖每个字段
        let wire = serde_json::to_value(AppSettings::default()).expect("序列化");
        let all_keys = wire.as_object().expect("对象").len();
        let settings = sample()["settings"].clone();
        assert_eq!(settings.as_object().expect("对象").len(), all_keys);
        check_keys(&settings, app_settings, true, "样例设置");
        let defaults: Value = serde_json::from_str(TS_DEFAULTS).expect("出厂设置夹具是 JSON");
        assert_eq!(defaults.as_object().expect("对象").len(), all_keys);
        check_keys(&defaults, app_settings, false, "出厂设置");
        // 嵌套值出错：报嵌套里的原文（位置对象 / 计数器模式表）
        let mut v = settings.clone();
        v["overlayPosDeck"]["x"] = json!("x");
        v["counterModes"] = json!({ "fatigue": { "mine": "nope", "opp": "auto" } });
        same(&v, app_settings, "嵌套值出错");
    }

    /// 手写路径认的键与顺序 = `AppSettings` 序列化的键与顺序（全部必填）：从空对象起，每次补上手写路径报缺的那个键
    /// （值取序列化结果），直到解得出。契约加字段而手写路径漏读、键名写错、顺序与声明序不同，都在这里失败。
    #[test]
    fn app_settings_reads_exactly_the_serialized_keys_in_order() {
        let Value::Object(wire) = serde_json::to_value(AppSettings::default()).expect("序列化")
        else {
            panic!("设置序列化成对象");
        };
        let mut probe = Map::new();
        let mut read: Vec<String> = Vec::new();
        loop {
            let v = Value::Object(probe.clone());
            match app_settings(&v) {
                Ok(_) => {
                    same(&v, app_settings, "补齐全部键");
                    break;
                }
                Err(e) => {
                    let msg = e.to_string();
                    let key = msg
                        .strip_prefix("missing field `")
                        .and_then(|rest| rest.strip_suffix('`'))
                        .unwrap_or_else(|| panic!("缺键时只该报缺字段：{msg}"));
                    let value = wire
                        .get(key)
                        .unwrap_or_else(|| panic!("手写路径读了序列化里没有的键 {key}"));
                    probe.insert(key.to_owned(), value.clone());
                    read.push(key.to_owned());
                    assert!(read.len() <= wire.len(), "手写路径反复报缺 {key}");
                }
            }
        }
        let wire_keys: Vec<String> = wire.keys().cloned().collect();
        assert_eq!(read, wire_keys, "手写路径认的键与顺序 = 序列化的键与顺序");
    }

    /// `MainState`：只留主窗键的样例上逐键删 / 换值 / 两两出错；四个精简子树逐键删 / 换值，都与 derive 逐例同。
    #[test]
    fn main_state_decodes_like_the_derive() {
        let frame = main_frame_sample();
        check_keys(&frame, main_state, true, "主窗整帧");
        check_keys(&frame["hs"], main_hs, true, "hs");
        check_keys(&frame["cardsDb"], main_cards_db, true, "cardsDb");
        check_keys(&frame["opp"], main_opp, true, "opp");
        check_keys(&frame["game"], main_game, true, "game");
        // 子树里出错：整帧报子树里的原文
        let mut v = frame.clone();
        v["hs"]["updateSourceConfigured"] = json!(1);
        v["settings"]["lang"] = json!("xx");
        same(&v, main_state, "两个子树同时出错");
        // 整帧解码入口（`state::decode_frame` → `Frame::decode`）走的就是手写路径
        let decoded = crate::state::decode_frame::<MainState>(&frame).expect("整帧");
        assert_eq!(Ok(decoded), main_state(&frame).map_err(|e| e.to_string()));
    }

    /// 整帧样例逐路径（深 3 层）换类型 / 删键：手写路径与 `serde_json` 的 `&Value` 后端逐例同（同 `value_de` 的整帧对拍）。
    #[test]
    fn main_state_matches_the_serde_json_backend_per_path() {
        check_frame_with::<MainState>(3, main_state);
    }
}
