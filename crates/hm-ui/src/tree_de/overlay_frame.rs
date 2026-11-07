//! 悬浮层帧使用与主窗相同的字段读取器，避免大型 serde Visitor 重复生成键匹配与析构代码。
//! 字段顺序、可选性与对应契约一致；既有整帧逐路径对拍同时覆盖这条生产解码路径。

use hm_contract::arena_draft::{ArenaDraftListVM, ArenaDraftStageVM, ArenaDraftVM};
use hm_contract::bg_panel::BgPanelVM;
use hm_contract::deck_panel::DeckPanelVM;
use hm_contract::opp_panel::OppPanelVM;
use hm_contract::overlay::{OverlayPanelsVM, OverlaySoloVM, OverlayVM};
use hm_contract::overlay_stage::{
    MulliganStageCardVM, MulliganStageVM, OppHandMarkerChipVM, OppHandMarkersVM,
};
use serde_json::{Error, Value};

use crate::overlay::{OverlayState, OvlDeck, OvlGame, OvlOpp, OvlSettings};
use crate::value_de::{seq_with, Fields};

pub(crate) fn overlay_state(v: &Value) -> Result<OverlayState, Error> {
    let f = Fields::of(v, "OverlayState")?;
    let out = OverlayState {
        seq: f.req("seq")?,
        lang: f.req("lang")?,
        settings: f.req_with("settings", settings)?,
        hs: f.req("hs")?,
        cards_db: f.req("cardsDb")?,
        deck: f.opt_with("deck", deck)?,
        opp: f.req_with("opp", opp)?,
        game: f.req_with("game", game)?,
        secrets: f.opt_with("secrets", super::combat::secrets)?,
        grave: f.opt_with("grave", super::combat::grave)?,
        board: f.opt_with("board", super::combat::board)?,
        counters: f.opt("counters")?,
        effects: f.opt_with("effects", super::combat::effects)?,
        discover: f.opt_with("discover", super::combat::discover)?,
        bg: f.opt("bg")?,
        bg_pool: f.opt("bgPool")?,
        meta_stats: f.opt("metaStats")?,
        meta_stats_sample: f.req("metaStatsSample")?,
        overlay: f.opt_with("overlay", overlay_vm)?,
        counter_badges: f.opt_with("counterBadges", super::combat::counter_badges)?,
        skin: f.opt_with("skin", super::skin::skin_frame)?,
        arena_draft: f.opt_with("arenaDraft", arena_draft)?,
        opp_panel: f.opt_with("oppPanel", opp_panel)?,
        deck_panel: f.opt_with("deckPanel", deck_panel)?,
        bg_panel: f.opt_with("bgPanel", bg_panel)?,
    };
    Ok(out)
}

fn opp_panel(v: &Value) -> Result<OppPanelVM, Error> {
    let f = Fields::of(v, "OppPanelVM")?;
    Ok(OppPanelVM {
        chips: f.req("chips")?,
        sub_tip: f.opt("subTip")?,
        hand_count: f.opt("handCount")?,
        mulligan: f.opt("mulligan")?,
        sections: f.req("sections")?,
        guess_inferred: f.req("guessInferred")?,
        secrets: f.opt("secrets")?,
        alerts: f.opt("alerts")?,
        ingest_alerts: f.opt("ingestAlerts")?,
        guess_tip: f.opt("guessTip")?,
    })
}

fn deck_panel(v: &Value) -> Result<DeckPanelVM, Error> {
    let f = Fields::of(v, "DeckPanelVM")?;
    Ok(DeckPanelVM {
        alerts: f.req("alerts")?,
        session: f.opt("session")?,
        think: f.opt("think")?,
        turn_no: f.opt("turnNo")?,
    })
}

fn settings(v: &Value) -> Result<OvlSettings, Error> {
    let f = Fields::of(v, "OvlSettings")?;
    let out = OvlSettings {
        click_through_locked: f.req("clickThroughLocked")?,
        extra_windows: f.req("extraWindows")?,
        hotkey_toggle_overlay: f.req("hotkeyToggleOverlay")?,
        overlay_enabled: f.req("overlayEnabled")?,
        overlay_font_scale: f.req("overlayFontScale")?,
        overlay_hints_seen: f.req("overlayHintsSeen")?,
        overlay_opacity: f.req("overlayOpacity")?,
        overlay_pos_arena: f.req("overlayPosArena")?,
        overlay_pos_bg: f.req("overlayPosBg")?,
        overlay_pos_deck: f.req("overlayPosDeck")?,
        overlay_pos_mulligan: f.req("overlayPosMulligan")?,
        overlay_pos_opp: f.req("overlayPosOpp")?,
        overlay_pos_opp_hand_markers: f.req("overlayPosOppHandMarkers")?,
        overlay_pos_streamer_mask: f.req("overlayPosStreamerMask")?,
        overlay_pos_streamer_mask_bg: f.req("overlayPosStreamerMaskBg")?,
        overlay_preview: f.req("overlayPreview")?,
        overlay_scale: f.req("overlayScale")?,
        overlay_size_deck: f.req("overlaySizeDeck")?,
        overlay_size_opp: f.req("overlaySizeOpp")?,
        show_discover: f.req("showDiscover")?,
        show_timer: f.req("showTimer")?,
        streamer_mask_always: f.req("streamerMaskAlways")?,
        streamer_mode: f.req("streamerMode")?,
        turn_sound: f.req("turnSound")?,
        turn_sound_volume: f.req("turnSoundVolume")?,
        ui_mode: f.req("uiMode")?,
    };
    Ok(out)
}

fn opp(v: &Value) -> Result<OvlOpp, Error> {
    let f = Fields::of(v, "OvlOpp")?;
    let out = OvlOpp {
        klass: f.opt("klass")?,
        hand_size: f.req("handSize")?,
        deck_count: f.req("deckCount")?,
        played: f.req_with("played", super::cards::played_cards)?,
        summoned: f.req_with("summoned", super::cards::summoned_cards)?,
        hand: f.req_with("hand", super::cards::opp_hands)?,
        deck: f.req_with("deck", super::cards::cards)?,
        deck_imported: f.req("deckImported")?,
        deck_model_reliable: f.req("deckModelReliable")?,
        guess: f.opt_with("guess", super::cards::guess_cards)?,
        deck_known: f.req_with("deckKnown", super::cards::deck_known_cards)?,
        arena_package_hints: f.opt_with("arenaPackageHints", super::cards::arena_packages)?,
        odds_column: f.opt("oddsColumn")?,
    };
    Ok(out)
}

fn deck(v: &Value) -> Result<OvlDeck, Error> {
    let f = Fields::of(v, "OvlDeck")?;
    let out = OvlDeck {
        name: f.req("name")?,
        total_remaining: f.req("totalRemaining")?,
        hand_size: f.req("handSize")?,
        cards: f.req_with("cards", super::cards::cards)?,
        created_cards: f.req_with("createdCards", super::cards::created_cards)?,
        unknown_count: f.req("unknownCount")?,
        sideboards: f.req_with("sideboards", super::cards::sideboards)?,
        hand: f.opt_with("hand", super::cards::own_hands)?,
        runes: f.opt("runes")?,
        record: f.opt("record")?,
        top_known: f.req_with("topKnown", super::cards::deck_known_cards)?,
        bottom_known: f.req_with("bottomKnown", super::cards::deck_known_cards)?,
        model_tainted: f.opt("modelTainted")?,
        odds_column: f.opt("oddsColumn")?,
        meta_notes: f.opt("metaNotes")?,
        lib_deck_id: f.opt("libDeckId")?,
    };
    Ok(out)
}

fn bg_panel(v: &Value) -> Result<BgPanelVM, Error> {
    let f = Fields::of(v, "BgPanelVM")?;
    let out = BgPanelVM {
        sub: f.req("sub")?,
        gold_tip: f.opt("goldTip")?,
        env: f.opt("env")?,
        hp_curve: f.opt("hpCurve")?,
        hero_picks: f.opt("heroPicks")?,
        offer: f.opt("offer")?,
        heroes: f.req("heroes")?,
        last_combat: f.opt("lastCombat")?,
        session: f.opt("session")?,
        pins: f.req("pins")?,
        pool: f.opt("pool")?,
        alerts: f.opt("alerts")?,
    };
    Ok(out)
}

fn game(v: &Value) -> Result<OvlGame, Error> {
    let f = Fields::of(v, "OvlGame")?;
    let out = OvlGame {
        in_game: f.req("inGame")?,
        turn: f.req("turn")?,
        my_turn: f.req("myTurn")?,
        game_type: f.opt("gameType")?,
        format_type: f.opt("formatType")?,
        my_class: f.opt("myClass")?,
        result: f.opt("result")?,
        turn_started_at: f.opt("turnStartedAt")?,
        coin_play: f.opt("coinPlay")?,
        my_hero_hp: f.opt("myHeroHp")?,
        my_hero_max_hp: f.opt("myHeroMaxHp")?,
        my_hero_armor: f.opt("myHeroArmor")?,
        opp_hero_hp: f.opt("oppHeroHp")?,
        opp_hero_max_hp: f.opt("oppHeroMaxHp")?,
        opp_hero_armor: f.opt("oppHeroArmor")?,
        my_hero_keywords: f.opt("myHeroKeywords")?,
        opp_hero_keywords: f.opt("oppHeroKeywords")?,
        my_mana: f.opt("myMana")?,
        opp_mana: f.opt("oppMana")?,
        my_mana_max: f.opt("myManaMax")?,
        opp_mana_max: f.opt("oppManaMax")?,
        my_hero_atk: f.opt("myHeroAtk")?,
        opp_hero_atk: f.opt("oppHeroAtk")?,
        my_spell_power: f.opt("mySpellPower")?,
        opp_spell_power: f.opt("oppSpellPower")?,
        my_spell_power_double: f.opt("mySpellPowerDouble")?,
        opp_spell_power_double: f.opt("oppSpellPowerDouble")?,
        match_started_at: f.opt("matchStartedAt")?,
        is_arena: f.opt("isArena")?,
        streamer_mask_until: f.opt("streamerMaskUntil")?,
    };
    Ok(out)
}

fn overlay_vm(v: &Value) -> Result<OverlayVM, Error> {
    let f = Fields::of(v, "OverlayVM")?;
    let out = OverlayVM {
        scene: f.req("scene")?,
        match_key: f.req("matchKey")?,
        settling: f.req("settling")?,
        phase: f.opt("phase")?,
        panels: f.req_with("panels", overlay_panels)?,
        solo: f.req_with("solo", overlay_solo)?,
        auto_expand: f.req("autoExpand")?,
        mulligan: f.opt_with("mulligan", mulligan_stage)?,
        hand_markers: f.opt_with("handMarkers", hand_markers)?,
    };
    Ok(out)
}

fn overlay_panels(v: &Value) -> Result<OverlayPanelsVM, Error> {
    let f = Fields::of(v, "OverlayPanelsVM")?;
    Ok(OverlayPanelsVM {
        deck: f.req("deck")?,
        opp: f.req("opp")?,
        bg: f.req("bg")?,
        arena_stage: f.req("arenaStage")?,
        secret_cands: f.req("secretCands")?,
        mulligan_stage: f.req("mulliganStage")?,
        opp_hand_markers: f.req("oppHandMarkers")?,
        secrets_in_deck: f.req("secretsInDeck")?,
    })
}

fn overlay_solo(v: &Value) -> Result<OverlaySoloVM, Error> {
    let f = Fields::of(v, "OverlaySoloVM")?;
    Ok(OverlaySoloVM {
        deck_phase: f.opt("deckPhase")?,
        bg: f.req("bg")?,
        arena: f.req("arena")?,
    })
}

fn mulligan_stage(v: &Value) -> Result<MulliganStageVM, Error> {
    let f = Fields::of(v, "MulliganStageVM")?;
    Ok(MulliganStageVM {
        cards: f.req_with("cards", |v| seq_with(v, mulligan_card))?,
        with_head: f.req("withHead")?,
        miss: f.opt("miss")?,
    })
}

fn mulligan_card(v: &Value) -> Result<MulliganStageCardVM, Error> {
    let f = Fields::of(v, "MulliganStageCardVM")?;
    Ok(MulliganStageCardVM {
        card_id: f.req("cardId")?,
        name: f.req("name")?,
        pos: f.opt("pos")?,
        keep_pct: f.opt("keepPct")?,
        keep_wr: f.opt("keepWr")?,
        trusted: f.req("trusted")?,
        tone: f.opt("tone")?,
        advice: f.req("advice")?,
        keep_text: f.req("keepText")?,
        wr_text: f.req("wrText")?,
        sample: f.opt("sample")?,
        tip: f.opt("tip")?,
    })
}

fn hand_markers(v: &Value) -> Result<OppHandMarkersVM, Error> {
    let f = Fields::of(v, "OppHandMarkersVM")?;
    Ok(OppHandMarkersVM {
        compact: f.req("compact")?,
        chips: f.req_with("chips", |v| seq_with(v, marker_chip))?,
    })
}

fn marker_chip(v: &Value) -> Result<OppHandMarkerChipVM, Error> {
    let f = Fields::of(v, "OppHandMarkerChipVM")?;
    Ok(OppHandMarkerChipVM {
        turn: f.req("turn")?,
        badge: f.opt("badge")?,
        prepared: f.opt("prepared")?,
        cost: f.opt("cost")?,
        name: f.opt("name")?,
        buffs: f.opt("buffs")?,
        aged: f.opt("aged")?,
        round: f.opt("round")?,
    })
}

fn arena_draft(v: &Value) -> Result<ArenaDraftVM, Error> {
    let f = Fields::of(v, "ArenaDraftVM")?;
    let out = ArenaDraftVM {
        stage: f.req_with("stage", arena_stage)?,
        list: f.req_with("list", arena_list)?,
    };
    Ok(out)
}

fn arena_stage(v: &Value) -> Result<ArenaDraftStageVM, Error> {
    let f = Fields::of(v, "ArenaDraftStageVM")?;
    let out = ArenaDraftStageVM {
        kind: f.req("kind")?,
        cards: f.req("cards")?,
        with_head: f.req("withHead")?,
        note: f.opt("note")?,
        redraft: f.opt("redraft")?,
        miss: f.opt("miss")?,
    };
    Ok(out)
}

fn arena_list(v: &Value) -> Result<ArenaDraftListVM, Error> {
    let f = Fields::of(v, "ArenaDraftListVM")?;
    let out = ArenaDraftListVM {
        kind: f.req("kind")?,
        sub: f.opt("sub")?,
        waiting: f.opt("waiting")?,
        stats_miss: f.opt("statsMiss")?,
        rows: f.req("rows")?,
        redraft: f.opt("redraft")?,
    };
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::value_de::parity::check_tree_with;
    use serde_json::json;

    /// 阶段机的四个子树（面板显隐、独立窗口径、留牌舞台、手牌标记）逐层删键 / 换类型与 derive 同成败、同值。
    #[test]
    fn overlay_vm_subtrees_decode_like_the_derive() {
        let text = json!({"key": "overlay.oppHandMarkTurn", "vars": {"n": {"raw": "3"}}});
        let cell = json!({"cardId": "CS2_029", "name": "火球术", "pos": 2, "keepPct": 61.5,
            "keepWr": 52.25, "trusted": true, "tone": "keep",
            "advice": {"key": "overlay.mullAdvKeep"}, "keepText": {"raw": "61.5%"},
            "wrText": {"raw": "52.3%"}, "sample": {"raw": "1.2k"}, "tip": {"raw": "火球术"}});
        let chip = json!({"turn": text, "badge": "stolen", "prepared": true, "cost": 3,
            "name": "火球", "buffs": 2, "aged": true, "round": 3});
        check_tree_with(
            json!({"scene": "mull", "matchKey": "1|true", "settling": false, "phase": "nodeck",
                "panels": {"deck": true, "opp": true, "bg": false, "arenaStage": false,
                    "secretCands": true, "mulliganStage": true, "oppHandMarkers": true,
                    "secretsInDeck": false},
                "solo": {"deckPhase": "waiting", "bg": false, "arena": true},
                "autoExpand": ["secrets", "myHand"],
                "mulligan": {"cards": [cell, {"cardId": "X", "name": "X", "trusted": false,
                    "advice": {"raw": "—"}, "keepText": {"raw": "—"},
                    "wrText": {"raw": "—"}}], "withHead": true, "miss": {"key": "overlay.mullMiss"}},
                "handMarkers": {"compact": true, "chips": [chip, {"turn": {}}]}}),
            overlay_vm,
        );
    }
}
