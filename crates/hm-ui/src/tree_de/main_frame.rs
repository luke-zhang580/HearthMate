//! 主窗整帧投影 [`MainState`] 在帧树上按字段手写解，设置与状态子树只解主窗直接读取的字段。
//! 经 [`crate::state::Frame::decode`] 接进整帧解码；derive 版留给单测对拍。
//!
//! 有效字段与 derive 同值，缺失或错误字段立即拒收；多处出错按字段声明顺序报告。

use hm_contract::types::{
    CounterModes, CounterSideModes, DeckRecord, HotkeyRegisterFailure, HttpOverlayErrorVM,
    LostMatchesVM, SpecialCounterId, StatusPillVM,
};
use serde::de::{Error as _, Unexpected};
use serde_json::{Error, Value};

use crate::app::{
    MainCard, MainCardsDb, MainDeck, MainGame, MainHealth, MainHs, MainOpp, MainSettings,
    MainSideboard, MainState, MainStatus,
};
use crate::value_de::{invalid_type, seq_with, Fields};

use super::enums;
use super::status::{onboarding, status_page};

/// 主窗整帧（同 `MainState` 的 derive；`settings_json` 是 `#[serde(skip)]`，取缺省值，交付时由 `keep_raw` 填）。
pub(crate) fn main_state(v: &Value) -> Result<MainState, Error> {
    let f = Fields::of(v, "MainState")?;
    let out = MainState {
        seq: f.req("seq")?,
        arena_revision: f.req("arenaRevision")?,
        matches_revision: f.req("matchesRevision")?,
        lang: f.req("lang")?,
        settings: f.req_with("settings", app_settings)?,
        hs: f.req_with("hs", main_hs)?,
        cards_db: f.req_with("cardsDb", main_cards_db)?,
        deck: f.opt_with("deck", deck)?,
        opp: f.req_with("opp", main_opp)?,
        game: f.req_with("game", main_game)?,
        session: f.opt_with("session", super::match_summary::session_recap)?,
        cloud: f.opt_with("cloud", super::arena::cloud)?,
        status: f.opt_with("status", status)?,
        skin: f.opt_with("skin", super::skin::skin_frame)?,
        settings_json: Default::default(),
    };
    Ok(out)
}

fn deck(v: &Value) -> Result<MainDeck, Error> {
    let f = Fields::of(v, "MainDeck")?;
    let out = MainDeck {
        name: f.req("name")?,
        source: f.req_with("source", enums::deck_source)?,
        code: f.opt("code")?,
        total_remaining: f.req("totalRemaining")?,
        hand_size: f.req("handSize")?,
        cards: f.req_with("cards", main_cards)?,
        created_cards: f.req_with("createdCards", super::cards::created_cards)?,
        unknown_count: f.req("unknownCount")?,
        sideboards: f.req_with("sideboards", |v| seq_with(v, main_sideboard))?,
        record: f.opt_with("record", deck_record)?,
    };
    Ok(out)
}

fn deck_record(v: &Value) -> Result<DeckRecord, Error> {
    let f = Fields::of(v, "DeckRecord")?;
    Ok(DeckRecord {
        w: f.req("w")?,
        l: f.req("l")?,
        rate: f.req("rate")?,
        rate_tone: f.opt_with("rateTone", enums::wr_tone)?,
    })
}

fn main_cards(v: &Value) -> Result<Vec<MainCard>, Error> {
    seq_with(v, main_card)
}

fn main_card(v: &Value) -> Result<MainCard, Error> {
    let f = Fields::of(v, "MainCard")?;
    Ok(MainCard {
        card_id: f.req("cardId")?,
        name: f.req("name")?,
        cost: f.req("cost")?,
        rarity: f.opt("rarity")?,
        initial: f.req("initial")?,
        remaining: f.req("remaining")?,
        premium: f.opt("premium")?,
    })
}

fn main_sideboard(v: &Value) -> Result<MainSideboard, Error> {
    let f = Fields::of(v, "MainSideboard")?;
    Ok(MainSideboard {
        owner_card_id: f.req("ownerCardId")?,
        owner_name: f.req("ownerName")?,
        cards: f.req_with("cards", main_cards)?,
    })
}

fn status(v: &Value) -> Result<MainStatus, Error> {
    let f = Fields::of(v, "MainStatus")?;
    let out = MainStatus {
        health: f.req_with("health", health)?,
        arena_context: f.req("arenaContext")?,
        page: f.req_with("page", status_page)?,
        onboarding: f.req_with("onboarding", onboarding)?,
    };
    Ok(out)
}

fn health(v: &Value) -> Result<MainHealth, Error> {
    let f = Fields::of(v, "MainHealth")?;
    Ok(MainHealth {
        kind: f.req_with("kind", enums::status_health_kind)?,
        pill: f.req_with("pill", status_pill)?,
    })
}

fn status_pill(v: &Value) -> Result<StatusPillVM, Error> {
    let f = Fields::of(v, "StatusPillVM")?;
    Ok(StatusPillVM {
        key: f.req("key")?,
        n: f.opt("n")?,
        plural: f.req("plural")?,
    })
}

/// 计数器模式表（同 `CounterModes` 经 indexmap 的 `visit_map`）：键序照帧里的键序；未知计数器名与派生的
/// `SpecialCounterId` 同文报错。
fn counter_modes(v: &Value) -> Result<CounterModes, Error> {
    let Value::Object(map) = v else {
        return Err(invalid_type(v, &"a map"));
    };
    let mut out = CounterModes::with_capacity(map.len());
    for (key, value) in map {
        let id = SpecialCounterId::from_key(key)
            .ok_or_else(|| Error::invalid_value(Unexpected::Str(key), &"a special counter id"))?;
        out.insert(id, counter_side_modes(value)?);
    }
    Ok(out)
}

fn counter_side_modes(v: &Value) -> Result<CounterSideModes, Error> {
    let f = Fields::of(v, "CounterSideModes")?;
    Ok(CounterSideModes {
        mine: f.req_with("mine", enums::counter_vis)?,
        opp: f.req_with("opp", enums::counter_vis)?,
    })
}

/// 主窗直接读取的设置；通用表单的其余键保留在原始映射，不走类型化解码。
fn app_settings(v: &Value) -> Result<MainSettings, Error> {
    let f = Fields::of(v, "MainSettings")?;
    let out = MainSettings {
        overlay_enabled: f.req("overlayEnabled")?,
        overlay_preview: f.req("overlayPreview")?,
        overlay_opacity: f.req("overlayOpacity")?,
        counter_modes: f.req_with("counterModes", counter_modes)?,
        show_session: f.req("showSession")?,
        http_overlay_enabled: f.req("httpOverlayEnabled")?,
        http_overlay_port: f.req("httpOverlayPort")?,
        cloud_stats_enabled: f.req("cloudStatsEnabled")?,
        memory_reader_enabled: f.req("memoryReaderEnabled")?,
        streamer_mode: f.req("streamerMode")?,
        skin_preset: f.req("skinPreset")?,
        skin_base: f.req_with("skinBase", enums::skin_base)?,
        skin_bg_mode: f.req_with("skinBgMode", enums::skin_bg_mode)?,
        skin_bg_color: f.req("skinBgColor")?,
        skin_bg_image: f.req("skinBgImage")?,
        skin_bg_mask: f.req("skinBgMask")?,
        skin_bg_blur: f.req("skinBgBlur")?,
        skin_bg_fit: f.req_with("skinBgFit", enums::skin_bg_fit)?,
        skin_accent: f.req("skinAccent")?,
        skin_class_scheme: f.req_with("skinClassScheme", enums::skin_class_scheme)?,
        skin_semantic_scheme: f.req_with("skinSemanticScheme", enums::skin_semantic_scheme)?,
        skin_advanced_json: f.req("skinAdvancedJson")?,
        onboarding_done: f.req("onboardingDone")?,
        ui_mode: f.req_with("uiMode", enums::ui_mode)?,
        prev_settings_snapshot: f.req("prevSettingsSnapshot")?,
        last_seen_version: f.req("lastSeenVersion")?,
    };
    Ok(out)
}

/// 主窗精简 `hs`（同 `MainHs` 的 derive；`Option` 字段缺键即 `None`）。
fn main_hs(v: &Value) -> Result<MainHs, Error> {
    let f = Fields::of(v, "MainHs")?;
    let out = MainHs {
        app_version: f.opt("appVersion")?,
        hs_path_rejected: f.opt("hsPathRejected")?,
        update_available: f.opt("updateAvailable")?,
        update_source_configured: f.req("updateSourceConfigured")?,
        http_overlay_ready: f.opt("httpOverlayReady")?,
        http_overlay_error: f.opt_with("httpOverlayError", http_overlay_error)?,
        arena_season: f.opt_with("arenaSeason", super::arena::season)?,
        arena_offer: f.opt_with("arenaOffer", super::cards::arena_offer)?,
        card_sets_degraded: f.opt("cardSetsDegraded")?,
        arena_redraft: f.opt_with("arenaRedraft", super::arena::redraft)?,
        hotkey_register_failures: f
            .opt_with("hotkeyRegisterFailures", |v| seq_with(v, hotkey_failure))?,
        lost_matches: f.opt_with("lostMatches", lost_matches)?,
    };
    Ok(out)
}

fn hotkey_failure(v: &Value) -> Result<HotkeyRegisterFailure, Error> {
    let f = Fields::of(v, "HotkeyRegisterFailure")?;
    Ok(HotkeyRegisterFailure {
        key: f.req("key")?,
        accel: f.req("accel")?,
        reason: f.opt_with("reason", enums::hotkey_failure_reason)?,
        conflicts_with: f.opt("conflictsWith")?,
    })
}

fn http_overlay_error(v: &Value) -> Result<HttpOverlayErrorVM, Error> {
    let f = Fields::of(v, "HttpOverlayErrorVM")?;
    Ok(HttpOverlayErrorVM {
        kind: f.req("kind")?,
        port: f.opt("port")?,
        detail: f.req("detail")?,
    })
}

fn lost_matches(v: &Value) -> Result<LostMatchesVM, Error> {
    let f = Fields::of(v, "LostMatchesVM")?;
    Ok(LostMatchesVM {
        count: f.req("count")?,
        last_at: f.req("lastAt")?,
    })
}

/// 主窗精简 `cardsDb`（同 `MainCardsDb` 的 derive）。
fn main_cards_db(v: &Value) -> Result<MainCardsDb, Error> {
    let f = Fields::of(v, "MainCardsDb")?;
    let out = MainCardsDb {
        revision: f.opt("revision")?,
        status: f.req_with("status", enums::cards_db_status)?,
        locale: f.req("locale")?,
        count: f.req("count")?,
        build: f.opt("build")?,
    };
    Ok(out)
}

/// 主窗精简 `opp`（同 `MainOpp` 的 derive）。
fn main_opp(v: &Value) -> Result<MainOpp, Error> {
    let f = Fields::of(v, "MainOpp")?;
    let out = MainOpp {
        name: f.opt("name")?,
        deck_imported: f.req("deckImported")?,
    };
    Ok(out)
}

/// 主窗精简 `game`（同 `MainGame` 的 derive）。
fn main_game(v: &Value) -> Result<MainGame, Error> {
    let f = Fields::of(v, "MainGame")?;
    let out = MainGame {
        in_game: f.req("inGame")?,
        game_type: f.opt("gameType")?,
        format_type: f.opt("formatType")?,
        my_class: f.opt("myClass")?,
        result: f.opt("result")?,
        is_arena: f.opt("isArena")?,
    };
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::value_de::parity::{check_frame_with, sample};
    use crate::value_de::ObjDe;
    use serde::de::DeserializeOwned;
    use serde::Deserialize;
    use serde_json::{json, Map};

    /// hm-app 的完整出厂设置夹具（TS `defaultSettings('en-US')` 的产物）。
    const TS_DEFAULTS: &str =
        include_str!("../../../hm-app/tests/fixtures/ts-default-settings.json");

    #[test]
    fn main_deck_reader_preserves_counts_premium_and_sideboard_owners() {
        let card = json!({"cardId":"A","name":"主牌","cost":3,"rarity":"EPIC",
            "initial":2,"remaining":1,"premium":2});
        let side = json!({"cardId":"B","name":"备牌","cost":0,"initial":1,
            "remaining":0,"premium":i64::MAX});
        let wire = json!({"name":"Deck","source":"manual","code":"AAE=",
            "totalRemaining":1,"handSize":3,"cards":[card],
            "createdCards":[{"cardId":"TOKEN","name":"生成牌","cost":0,"count":2}],
            "unknownCount":0,"sideboards":[
                {"ownerCardId":"OWNER_A","ownerName":"Owner A","cards":[side]},
                {"ownerCardId":"OWNER_B","ownerName":"Owner B","cards":[]}]});
        let decoded = deck(&wire).expect("主牌与备牌");
        assert_eq!(decoded.cards[0].remaining, 1);
        assert_eq!(decoded.created_cards[0].count, 2);
        assert_eq!(decoded.sideboards[0].cards[0].premium, Some(i64::MAX));
        assert_eq!(decoded.sideboards[1].owner_card_id, "OWNER_B");
        crate::value_de::parity::check_tree_with(wire, deck);
    }

    #[test]
    fn known_deck_card_preserves_source_position_and_text_contracts() {
        use super::super::cards::deck_known_card;
        for source in ["reveal", "joust", "copied", "shuffledByMe", "dredge"] {
            for position in [
                json!("top"),
                json!("bottom"),
                json!(0),
                json!(-1),
                json!(i64::MIN),
                json!(i64::MAX),
            ] {
                let card = json!({"cardId":"K", "name":"已知牌", "cost":2, "type":"MINION",
                    "rarity":"RARE", "attack":3, "health":4, "mechanics":["TAUNT"], "pos":1,
                    "source":source, "position":position, "sourceText":{"key":"known"},
                    "positionText":{"parts":[{"raw":"第"},{"num":2}]}});
                check_keys(&card, deck_known_card, false, "已知牌");
                let mut unknown = card.clone();
                unknown["future"] = json!({"new":[true, null]});
                same(&unknown, deck_known_card, "未知字段");
                for invalid in [
                    json!(1.0),
                    json!(-0.0),
                    json!(u64::MAX),
                    json!("1"),
                    json!("other"),
                ] {
                    let mut probe = card.clone();
                    probe["position"] = invalid;
                    same(
                        &probe,
                        deck_known_card,
                        "位置不能把浮点数或未知文本当作整数",
                    );
                }
            }
        }
    }

    /// 手写与 derive（经 `ObjDe`，即改前的生产路径）同成败、同值；多处错误不比较其报告顺序。
    fn same<T: DeserializeOwned + PartialEq + std::fmt::Debug>(
        v: &Value,
        ours: fn(&Value) -> Result<T, Error>,
        what: &str,
    ) {
        let mine = ours(v).map_err(|_| ());
        let derive = T::deserialize(ObjDe(v)).map_err(|_| ());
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

    /// `MainSettings`：完整设置夹具可解；主窗保留字段的错误处理与 derive 相同。
    #[test]
    fn app_settings_decode_like_the_derive() {
        // 全量夹具里的其余字段由投影忽略；只对保留字段逐键删 / 换值。
        let wire = serde_json::to_value(MainSettings::default()).expect("序列化");
        let keys = wire.as_object().expect("对象");
        let select = |mut value: Value| {
            same(&value, app_settings, "完整设置");
            value
                .as_object_mut()
                .expect("对象")
                .retain(|key, _| keys.contains_key(key));
            assert_eq!(value.as_object().expect("对象").len(), keys.len());
            value
        };
        let settings = select(sample()["settings"].clone());
        check_keys(&settings, app_settings, true, "样例设置");
        let defaults: Value = serde_json::from_str(TS_DEFAULTS).expect("出厂设置夹具是 JSON");
        check_keys(&select(defaults), app_settings, false, "出厂设置");
        // 嵌套值出错：报计数器模式表里的原文。
        let mut v = settings.clone();
        v["counterModes"] = json!({ "fatigue": { "mine": "nope", "opp": "auto" } });
        same(&v, app_settings, "嵌套值出错");
    }

    /// 计数器模式表：键序照帧、未知计数器名与非对象报错，与 derive（indexmap 的 `visit_map` + `SpecialCounterId`）同值、
    /// 同报错；每一行再逐键删 / 换值。
    #[test]
    fn counter_modes_decode_like_the_derive() {
        let modes = serde_json::to_value(hm_contract::types::default_counter_modes())
            .expect("出厂计数器模式");
        let mut reversed = Map::new();
        for (key, value) in modes.as_object().expect("对象").iter().rev() {
            reversed.insert(key.clone(), value.clone());
        }
        let row = json!({"mine": "always", "opp": "never"});
        for v in [
            modes.clone(),
            Value::Object(reversed),
            json!({}),
            json!({"fatigue": row, "died": {"mine": "auto", "opp": "auto"}}),
            json!({"fatigue": row, "nope": row}),
            json!({"Fatigue": row}),
            json!({"fatigue": {"mine": "always"}}),
            json!({"fatigue": {"mine": "sometimes", "opp": "never"}}),
            json!({"fatigue": null}),
            json!({"fatigue": [row]}),
            json!([row]),
            json!(null),
            json!("fatigue"),
        ] {
            let ours = counter_modes(&v).map_err(|e| e.to_string());
            let derive =
                hm_contract::types::CounterModes::deserialize(ObjDe(&v)).map_err(|e| e.to_string());
            assert_eq!(ours, derive, "{v}");
            if let (Ok(ours), Ok(derive)) = (ours, derive) {
                assert!(ours.iter().eq(derive.iter()), "键序：{v}");
            }
        }
        check_keys(&row, counter_side_modes, true, "计数器一行");
    }

    /// 手写路径认的键与顺序 = `MainSettings` 序列化的键与顺序（全部必填）：从空对象起，每次补上手写路径报缺的那个键
    /// （值取序列化结果），直到解得出。投影加字段而手写路径漏读、键名写错、顺序与声明序不同，都在这里失败。
    #[test]
    fn app_settings_reads_exactly_the_serialized_keys_in_order() {
        let Value::Object(wire) = serde_json::to_value(MainSettings::default()).expect("序列化")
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
        check_keys(&frame["hs"]["lostMatches"], lost_matches, true, "丢失对局");
        for failure in [0, 1] {
            check_keys(
                &frame["hs"]["hotkeyRegisterFailures"][failure],
                hotkey_failure,
                true,
                "热键注册失败",
            );
        }
        check_keys(&frame["deck"]["record"], deck_record, true, "卡组战绩");
        check_keys(&frame["cardsDb"], main_cards_db, true, "cardsDb");
        check_keys(&frame["opp"], main_opp, true, "opp");
        check_keys(&frame["game"], main_game, true, "game");
        check_keys(&frame["deck"], deck, true, "deck");
        check_keys(&frame["status"], status, true, "status");
        check_keys(&frame["status"]["health"], health, true, "status.health");
        check_keys(
            &frame["status"]["health"]["pill"],
            status_pill,
            true,
            "status.health.pill",
        );
        check_keys(&frame["status"]["page"], status_page, true, "status.page");
        let contract_summary = hm_contract::types::MatchSummary {
            w: 3,
            l: 2,
            tied: 1,
            total: 6,
            bg: hm_contract::types::MatchSummaryBg {
                games: 7,
                ..Default::default()
            },
            bg_duo: Some(hm_contract::types::MatchSummaryBg {
                games: 4,
                ..Default::default()
            }),
            ..Default::default()
        };
        let full = serde_json::to_value(&contract_summary).expect("完整摘要");
        let projected = crate::app::MainMatchSummary::from(contract_summary);
        assert_eq!(
            crate::tree_de::match_summary(&full).expect("摘要投影"),
            projected
        );
        let summary = serde_json::to_value(&projected).expect("摘要对象");
        check_keys(&summary, crate::tree_de::match_summary, true, "摘要");
        let saved = json!({
            "source": {"version": 1, "flags": [true, null]}, "id": "DECK", "name": "Deck",
            "code": "AAE=", "klass": "MAGE", "tags": ["ladder"], "notes": "Note",
            "createdAt": 12, "updatedAt": 23, "unknown": 42
        });
        check_keys(
            &saved,
            super::super::replies::saved_deck,
            true,
            "卡组库（未知键丢弃）",
        );
        for value in [
            json!([saved]),
            json!([]),
            json!([{}]),
            json!({"ok": false, "error": "forbidden"}),
        ] {
            assert_eq!(
                crate::bridge::ipc_reply_from_tree_with(&value, crate::tree_de::saved_decks),
                crate::bridge::ipc_reply_from_tree::<Vec<hm_contract::types::SavedDeck>>(&value)
            );
        }
        let lite = json!({
            "cardId": "CARD", "name": "Card", "cost": 3, "type": "MINION", "rarity": "RARE",
            "attack": 2, "health": 4, "mechanics": ["TAUNT"], "pos": 1
        });
        check_keys(&lite, super::super::cards::card_lite, true, "详情卡牌");
        let branch = json!({"label": "Deck", "cards": [lite], "poolSource": "deck"});
        check_keys(
            &branch,
            super::super::cards::related_branch,
            true,
            "详情分支",
        );
        let dynamic = json!({
            "kind": "genpool", "oracleKind": "tess", "affectKind": "buff", "cards": [lite],
            "unknownCount": 2, "poolSource": "collectible",
            "branches": [branch],
            "assemble": {"gameBuild": "36.6", "components": {
                "CARD": {"en": ["One", "Two"], "zh": ["甲", "乙"]}
            }}
        });
        check_keys(
            &dynamic,
            super::super::cards::dynamic_related,
            true,
            "动态详情",
        );
        let assemble = json!({"en": ["One", "Two"], "zh": ["甲", "乙"]});
        let part = json!({"source": lite, "half": 2, "label": ["Two", "乙"], "dynamic": dynamic});
        let detail = json!({
            "querySide": "opp", "assemble": assemble, "dynamicParts": [part],
            "card": lite, "parents": [lite], "related": [lite], "goldImage": "gold.png",
            "premiumImage": "premium.png", "dynamic": dynamic, "condition": dynamic
        });
        check_keys(&detail, crate::tree_de::card_detail, true, "卡牌详情");
        let mut empty_parts = detail.clone();
        empty_parts["dynamicParts"] = json!([]);
        same(
            &empty_parts,
            crate::tree_de::card_detail,
            "拼装半段显式空数组",
        );
        for value in [
            detail,
            Value::Null,
            json!({"ok": false, "error": "forbidden"}),
            json!({}),
        ] {
            assert_eq!(
                crate::bridge::ipc_reply_from_tree_with(&value, crate::tree_de::card_detail),
                crate::bridge::ipc_reply_from_tree::<Option<hm_contract::types::CardDetailVM>>(
                    &value
                )
            );
        }
        let card = json!({
            "cardId": "CARD", "dbfId": 123, "name": "Card", "cost": 3,
            "rarity": "RARE", "initial": 2, "remaining": 1, "premium": 1,
            "drawOdds": {"pct": "5.0%", "within": [{"draws": 2, "pct": "10.0%"}]},
            "meta": {"line": {"raw": "Win rate"}, "note": "cloud", "sampleN": 100},
            "linked": true, "hidden": false, "depleted": false
        });
        check_keys(&card, super::super::cards::card, true, "卡组卡牌");
        let sideboard = json!({"ownerCardId": "OWNER", "ownerName": "Owner", "cards": [card]});
        check_keys(&sideboard, super::super::cards::sideboard, true, "备选牌组");
        let own_hand = json!({
            "entityId": 31, "assemble": assemble,
            "cardId": "CARD", "name": "Card", "cost": 2, "pos": 1, "turn": 4,
            "baseCost": 3, "gained": true, "creatorCardId": "CREATOR", "creatorName": "Creator",
            "turnsInHand": 2, "forged": true, "stolen": false, "sourceKind": "created",
            "costDelta": "down", "turnLabel": {"raw": "Turn 4"},
            "keywords": [{"key": "marker.CHARGE"}]
        });
        check_keys(&own_hand, super::super::cards::own_hand, true, "我方手牌");
        let opp_hand = json!({
            "assemble": assemble, "entityId": 32, "openingCoin": false,
            "turn": 4, "origin": "created", "pos": 1, "cardId": "CARD", "name": "Card", "cost": 3,
            "creatorCardId": "CREATOR", "creatorName": "Creator", "drawerCardId": "DRAWER",
            "drawerName": "Drawer", "turnsInHand": 2, "forged": true, "stolen": true,
            "possibleCards": [{"cardId": "POSSIBLE", "name": "Possible", "cost": 1}],
            "gift": true, "markers": ["TAUNT"], "buffs": [{"cardId": "BUFF", "name": "Buff"}],
            "poolKey": "pool", "prepared": true, "sourceKind": "stolen", "known": true,
            "aged": false, "turnLabel": {"kind": "turn", "round": 2}
        });
        check_keys(&opp_hand, super::super::cards::opp_hand, true, "对手手牌");
        let summoned = json!({"cardId":"TOKEN", "name":"Token", "cost":3, "count":2,
            "creatorCardId":"CREATOR", "creatorName":"Creator", "gift":true,
            "possibleCards":[{"cardId":"POSSIBLE", "name":"Possible", "cost":1}],
            "markers":["TAUNT", "BATTLECRY", "REWIND", "ASSEMBLE"]});
        check_keys(
            &summoned,
            super::super::cards::summoned,
            true,
            "衍生牌完整标记",
        );
        check_keys(
            &json!({"cardId":"PLAYED", "name":"Played", "cost":2, "count":3, "premium":1}),
            super::super::cards::played,
            true,
            "已打出牌",
        );
        check_keys(
            &json!({"cardId":"GUESS", "name":"Guess", "cost":3, "type":"MINION",
            "rarity":"RARE", "attack":2, "health":4, "mechanics":["REWIND"], "pos":1,
            "seen":false, "fabled":true, "prob":0.5, "core":true, "probPct":"50%"}),
            super::super::cards::guess,
            true,
            "推测牌完整字段",
        );
        check_keys(
            &json!({"cardId":"POSSIBLE", "name":"Possible", "cost":1}),
            super::super::cards::possible,
            true,
            "候选牌",
        );
        check_keys(
            &json!({"cardId":"CREATED", "name":"Created", "cost":1, "count":2}),
            super::super::cards::created,
            true,
            "生成牌",
        );
        let offer_card = json!({
            "cardId": "CARD", "name": "Card", "cost": 3, "wr": 52.1, "wrKind": "deck",
            "wrTone": "wr-mid", "n": 100, "pickRate": 30.2, "pickRateHighWins": 40.3,
            "pickRateImpact": 10.1, "offeredN": 300, "wrLowerBound": 50.0, "playedWr": 52.2,
            "playedN": 80, "deckImpact": 2.3, "drawnImpact": 1.4, "projectedDeckScore": 51.2,
            "deckAdj": -0.5, "rankScore": 50.7, "recommended": true, "synergies": ["Taunt"],
            "lowData": false, "isPackageCard": true, "packageOf": "PARENT", "packageAvg": 50.2,
            "packageMin": 49.4, "packageSize": 3, "packageScored": 2, "rarity": "RARE"
        });
        check_keys(
            &offer_card,
            super::super::cards::arena_offer_card,
            true,
            "竞技场候选牌",
        );
        let offer = json!({"cards": [offer_card], "source": "memory", "statsMode": "normal",
            "statsContext": "mage", "classWr": 50.1});
        check_keys(&offer, super::super::cards::arena_offer, true, "竞技场选牌");
        let run = json!({
            "id": "run", "startTs": 1, "picks": [], "wins": 2, "losses": 1,
            "format": "normal", "runKey": "stable", "runKeyAliases": ["old"],
            "heroCardId": "HERO_08", "heroName": "Mage", "deck": [],
            "redrafting": false, "redrafted": true, "deckCodes": ["code"],
            "mode": "normal", "done": false, "score": 1.0, "refCards": [],
            "sideboards": [], "tone": "ok", "curve": [1, 2], "displayCount": 3,
            "refKlass": "MAGE", "highWinRank": 0
        });
        let full = hm_contract::ipc::ArenaRunRow::deserialize(&run).expect("宿主轮次契约");
        let projected = crate::app::MainArenaRun::from(full);
        assert_eq!(
            crate::tree_de::arena_run(&run).expect("轮次显示投影"),
            projected
        );
        // 后台归并轮次、补充牌集不会改变显示投影，也就不会仅因此重建轮次行。
        let mut host_only = run.clone();
        for field in [
            "runKey",
            "runKeyAliases",
            "deck",
            "redrafted",
            "deckCodes",
            "format",
            "statsContext",
        ] {
            host_only[field] = json!({"hostOnly": true});
        }
        assert!(hm_contract::ipc::ArenaRunRow::deserialize(&host_only).is_err());
        assert_eq!(
            crate::tree_de::arena_run(&host_only).expect("忽略未读字段"),
            projected
        );
        check_keys(&run, crate::tree_de::arena_run, true, "竞技场轮次");
        for v in [
            json!([run]),
            json!([{}]),
            Value::Null,
            json!({}),
            json!("x"),
        ] {
            same(&v, crate::tree_de::arena_runs, "竞技场轮次数组");
        }
        // 子树里出错：整帧报子树里的原文
        let mut v = frame.clone();
        v["hs"]["updateSourceConfigured"] = json!(1);
        v["settings"]["uiMode"] = json!("xx");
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
