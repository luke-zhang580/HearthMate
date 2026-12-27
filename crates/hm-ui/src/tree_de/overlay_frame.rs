//! 悬浮层帧使用与主窗相同的字段读取器，避免大型 serde Visitor 重复生成键匹配与析构代码。
//! 字段顺序、可选性与对应契约一致；既有整帧逐路径对拍同时覆盖这条生产解码路径。

use hm_contract::arena_draft::{
    ArenaDraftConditionalOption, ArenaDraftListVM, ArenaDraftRedraftRowVM, ArenaDraftRedraftVM,
    ArenaDraftRowVM, ArenaDraftStageVM, ArenaDraftStatVM, ArenaDraftVM, ArenaDraftWidgetVM,
    ArenaDraftedCardVM,
};
use hm_contract::bg::{
    BgBoardCardVM, BgBoardSnapVM, BgCardRefVM, BgDuoBoardVM, BgDuoBoardsVM, BgPoolMinionVM,
    BgPoolTierVM, BgPoolVM,
};
use hm_contract::bg_panel::{
    BgCombatColumnVM, BgEnvVM, BgHeroBoardVM, BgHeroCloudVM, BgHeroPickRowVM, BgHeroRowVM,
    BgHeroTierVM, BgHpCurveVM, BgKvRowVM, BgKvTipVM, BgLastCombatVM, BgOfferPanelVM, BgOfferRowVM,
    BgPanelVM, BgPinsVM, BgPlaceVM, BgPoolPanelVM, BgPoolPinnedVM, BgRaceChipVM, BgRecentBoardVM,
    BgSessionLineVM, BgSessionMetricVM, BgShopChipVM, BgShopMarkVM, BgSubChipVM, BgTribesVM,
};
use hm_contract::deck_panel::{
    BoardStageSlotVM, BoardStageVM, DeckLiveCostVM, DeckPanelVM, DeckVsClassVM, MetaNotesVM,
    MyOtherCardVM, PanelAlertVM, SessionPillRowVM, SessionPillVM,
};
use hm_contract::opp_panel::{
    OppKvRowVM, OppPanelSectionsVM, OppPanelVM, OppSecretsVM, OppSubChipVM, SecretCandMetaVM,
};
use hm_contract::overlay::{OverlayHotkeyPayload, OverlayPanelsVM, OverlaySoloVM, OverlayVM};
use hm_contract::overlay_stage::{
    MulliganDeckRowVM, MulliganFilterPillVM, MulliganStageCardVM, MulliganStageVM,
    OppHandMarkerChipVM, OppHandMarkersVM,
};
use hm_contract::presentation::UiText;
use hm_contract::types::{
    CardQueryContext, DeckRecord, DeckRunes, OverlayAnchor, OverlayPixelPos, OverlayRatioPos,
    OverlaySize,
};
use serde_json::{Error, Value};

use crate::overlay::{
    CardsRevision, CountersLite, OverlayState, OvlArenaOffer, OvlArenaRedraft, OvlBg, OvlBgHero,
    OvlDeck, OvlGame, OvlHs, OvlHsWindow, OvlMemReader, OvlOfferCard, OvlOpp, OvlRedraftCard,
    OvlSettings,
};
use crate::value_de::{expect_map, seq_with, struct_readers, Fields};

/// 手写 `UiText` 树上解码，避免 4 KB serde `UiText::__Visitor` 在各面板解码器里反复展开。
#[inline(never)]
pub(crate) fn ui_text(v: &Value) -> Result<UiText, Error> {
    let f = Fields::of(v, "UiText")?;
    let key = f.opt("key")?;
    let vars = f.opt_with("vars", |val| {
        let map = expect_map(val)?;
        let mut out = UiText::default().vars.unwrap_or_default();
        out.reserve(map.len());
        for (k, v) in map {
            out.insert(k.clone(), ui_text(v)?);
        }
        Ok(out)
    })?;
    let plural = f.opt("plural")?;
    let fallback = f.opt_with("fallback", ui_text)?.map(Box::new);
    let raw = f.opt("raw")?;
    let parts = f.opt_with("parts", |val| seq_with(val, ui_text))?;
    let sep_key = f.opt("sepKey")?;
    let sep = f.opt("sep")?;
    let format = f.opt_with("format", super::enums::ui_text_format)?;
    let num = f.opt("num")?;
    Ok(UiText {
        key,
        vars,
        plural,
        fallback,
        raw,
        parts,
        sep_key,
        sep,
        format,
        num,
    })
}

#[inline(never)]
pub(super) fn ui_texts(v: &Value) -> Result<Vec<UiText>, Error> {
    seq_with(v, ui_text)
}

#[inline(never)]
fn panel_alerts(v: &Value) -> Result<Vec<PanelAlertVM>, Error> {
    seq_with(v, panel_alert)
}

#[inline(never)]
fn bg_race_chips(v: &Value) -> Result<Vec<BgRaceChipVM>, Error> {
    seq_with(v, bg_race_chip)
}

#[inline(never)]
fn bg_card_refs(v: &Value) -> Result<Vec<BgCardRefVM>, Error> {
    seq_with(v, bg_card_ref)
}

#[inline(never)]
fn bg_board_cards(v: &Value) -> Result<Vec<BgBoardCardVM>, Error> {
    seq_with(v, bg_board_card)
}

#[inline(never)]
fn bg_board_snaps(v: &Value) -> Result<Vec<BgBoardSnapVM>, Error> {
    seq_with(v, bg_board_snap)
}

#[inline(never)]
fn bg_heroes(v: &Value) -> Result<Vec<OvlBgHero>, Error> {
    seq_with(v, bg_hero)
}

#[inline(never)]
fn ovl_offer_cards(v: &Value) -> Result<Vec<OvlOfferCard>, Error> {
    seq_with(v, ovl_offer_card)
}

#[inline(never)]
fn ovl_redraft_cards(v: &Value) -> Result<Vec<OvlRedraftCard>, Error> {
    seq_with(v, ovl_redraft_card)
}

#[inline(never)]
fn opp_sub_chips(v: &Value) -> Result<Vec<OppSubChipVM>, Error> {
    seq_with(v, opp_sub_chip)
}

#[inline(never)]
fn opp_kv_rows(v: &Value) -> Result<Vec<OppKvRowVM>, Error> {
    seq_with(v, opp_kv_row)
}

struct_readers! {
    pub(crate) fn overlay_state -> OverlayState {
        req seq,
        req lang,
        req settings: settings,
        req hs: hs,
        req cards_db: cards_revision,
        opt deck: deck,
        req opp: opp,
        req game: game,
        opt secrets: super::combat::secrets,
        opt grave: super::combat::grave,
        opt board: super::combat::board,
        opt counters: counters_lite,
        opt effects: super::combat::effects,
        opt discover: super::combat::discover,
        opt bg: bg,
        opt bg_pool: bg_pool,
        opt overlay: overlay_vm,
        opt counter_badges: super::combat::counter_badges,
        opt skin: super::skin::skin_frame,
        opt arena_draft: arena_draft,
        opt opp_panel: opp_panel,
        opt deck_panel: deck_panel,
        opt bg_panel: bg_panel,
        skip counter_modes_raw,
    }

    fn overlay_anchor -> OverlayAnchor {
        req h: super::enums::overlay_anchor_edge,
        req x,
        req y,
    }

    fn overlay_pixel_pos -> OverlayPixelPos {
        req x,
        req y,
        opt anchor: overlay_anchor,
    }

    fn overlay_ratio_pos -> OverlayRatioPos {
        req x,
        req y,
    }

    fn overlay_size -> OverlaySize {
        req w,
        req h,
    }

    fn card_query_context -> CardQueryContext {
        req side: super::enums::match_side,
        opt entity_id,
        req match_started_at,
    }

    fn deck_runes -> DeckRunes {
        req blood,
        req frost,
        req unholy,
    }

    fn deck_record -> DeckRecord {
        req w,
        req l,
        req rate,
        req rate_tone: super::enums::wr_tone,
    }

    fn meta_notes -> MetaNotesVM {
        opt sample: ui_text,
        opt cloud: ui_text,
        opt cloud_unsliced: ui_text,
    }

    fn bg_card_ref -> BgCardRefVM {
        req card_id,
        req name,
    }

    fn bg_duo_board -> BgDuoBoardVM {
        opt hero_card_id,
        opt hero_name,
        req board: bg_board_snap,
    }

    fn bg_duo_boards -> BgDuoBoardsVM {
        opt my_teammate: bg_duo_board,
        opt opp_teammate: bg_duo_board,
    }

    fn opp_sub_chip -> OppSubChipVM {
        req kind: super::enums::opp_sub_chip_kind,
        req text: ui_text,
        req prio,
    }

    fn opp_kv_row -> OppKvRowVM {
        req key: ui_text,
        req value: ui_text,
    }

    fn opp_panel_sections -> OppPanelSectionsVM {
        req secrets,
        req grave,
        req effects,
        req play_order,
        req guess,
    }

    fn secret_cand_meta -> SecretCandMetaVM {
        req card_id,
        opt card_class,
        req slot_hits,
        req narrowest_pool,
    }

    fn opp_secrets -> OppSecretsVM {
        req title: ui_text,
        opt possible: ui_text,
        opt filter_hint: ui_text,
        req demo,
        req float_ready,
        opt active_slots,
        default cand_meta: |v| seq_with(v, secret_cand_meta),
    }

    fn cards_revision -> CardsRevision {
        opt revision,
    }

    fn counters_lite -> CountersLite {
        opt my_max_resources,
        opt opp_max_resources,
    }

    fn panel_alert -> PanelAlertVM {
        req tone: super::enums::status_tone,
        req text: ui_text,
    }

    fn session_pill_row -> SessionPillRowVM {
        req label_key,
        opt label_template,
        req value,
    }

    fn session_pill -> SessionPillVM {
        req face: ui_text,
        req rows: |v| seq_with(v, session_pill_row),
    }

    fn opp_panel -> OppPanelVM {
        req chips: opp_sub_chips,
        opt sub_tip: ui_text,
        opt hand_count: ui_text,
        opt mulligan: ui_text,
        req sections: opp_panel_sections,
        req guess_inferred,
        opt secrets: opp_secrets,
        opt alerts: panel_alerts,
        opt ingest_alerts: panel_alerts,
        opt guess_tip: opp_kv_rows,
    }

    fn deck_vs_class -> DeckVsClassVM {
        req opp_class,
        req w,
        req l,
        req rate,
    }

    fn my_other_card -> MyOtherCardVM {
        req card_id,
        req name,
        req cost,
        opt rarity,
        req count,
        req tag: super::enums::my_other_tag,
        opt into_name,
        opt into_card_id,
    }

    fn deck_live_cost -> DeckLiveCostVM {
        req card_id,
        req cost,
        req base_cost,
    }

    fn board_stage_slot -> BoardStageSlotVM {
        req entity_id,
        req card_id,
        req zone_pos,
        req order,
        req global_index,
        default_or has_deathrattle: bool::default,
    }

    fn board_stage -> BoardStageVM {
        req my_slots,
        req opp_slots,
        default mine: |v| seq_with(v, board_stage_slot),
        default opp: |v| seq_with(v, board_stage_slot),
    }

    fn deck_panel -> DeckPanelVM {
        req alerts: panel_alerts,
        opt session: session_pill,
        opt think: ui_text,
        opt turn_no: ui_text,
        opt vs_class: deck_vs_class,
        default my_other: |v| seq_with(v, my_other_card),
        default live_costs: |v| seq_with(v, deck_live_cost),
        opt board_stage: board_stage,
    }

}

crate::slim_schema::slim_schema!(OvlSettings, reader [fn settings -> OvlSettings]);
crate::slim_schema::slim_schema!(OvlHs, reader [fn hs -> OvlHs]);
crate::slim_schema::slim_schema!(OvlMemReader, reader [fn mem_reader -> OvlMemReader]);

#[inline(never)]
fn hs_window(v: &Value) -> Result<OvlHsWindow, Error> {
    let _ = Fields::of(v, "OvlHsWindow")?;
    Ok(OvlHsWindow {})
}

crate::slim_schema::slim_schema!(OvlArenaOffer, reader [fn arena_offer -> OvlArenaOffer]);
crate::slim_schema::slim_schema!(OvlOfferCard, reader [fn ovl_offer_card -> OvlOfferCard]);
crate::slim_schema::slim_schema!(OvlArenaRedraft, reader [fn arena_redraft -> OvlArenaRedraft]);
crate::slim_schema::slim_schema!(OvlRedraftCard, reader [fn ovl_redraft_card -> OvlRedraftCard]);
crate::slim_schema::slim_schema!(OvlOpp, reader [fn opp -> OvlOpp]);
crate::slim_schema::slim_schema!(OvlDeck, reader [fn deck -> OvlDeck]);
crate::slim_schema::slim_schema!(OvlBg, reader [fn bg -> OvlBg]);
crate::slim_schema::slim_schema!(OvlBgHero, reader [fn bg_hero -> OvlBgHero]);

struct_readers! {
    fn bg_kv_row -> BgKvRowVM {
        req key: ui_text,
        req value: ui_text,
    }

    fn bg_kv_tip -> BgKvTipVM {
        req title: ui_text,
        req rows: |v| seq_with(v, bg_kv_row),
    }

    fn bg_pins -> BgPinsVM {
        req minions,
        req races,
        opt tiers,
        opt mechanics,
        req remember,
    }

    fn bg_race_chip -> BgRaceChipVM {
        req race,
        req text: ui_text,
        req pinned,
    }

    fn bg_sub_chip -> BgSubChipVM {
        req kind: super::enums::bg_sub_chip_kind,
        req text: ui_text,
        req prio,
    }

    fn bg_tribes -> BgTribesVM {
        req label: ui_text,
        opt tip: ui_text,
        req approx,
        req races: bg_race_chips,
    }

    fn bg_shop_chip -> BgShopChipVM {
        req card_id,
        req name,
        req want,
        opt pin: super::enums::bg_pin_kind,
        opt golden,
        opt suggested,
        opt tip: ui_text,
    }

    fn bg_env -> BgEnvVM {
        opt tribes: bg_tribes,
        req shop: |v| seq_with(v, bg_shop_chip),
        opt opp_mmr: ui_text,
    }

    fn bg_hp_curve -> BgHpCurveVM {
        req mine_points,
        opt opp_points,
        req mine_legend: ui_text,
        opt opp_legend: ui_text,
        req tip: bg_kv_tip,
    }

    fn bg_hero_pick_row -> BgHeroPickRowVM {
        req hero_card_id,
        req name,
        req stat: ui_text,
    }

    fn bg_offer_row -> BgOfferRowVM {
        req card_id,
        req label: ui_text,
        req cloud: ui_text,
        req mine: ui_text,
    }

    fn bg_offer_panel -> BgOfferPanelVM {
        req kind: super::enums::bg_offer_kind,
        req title: ui_text,
        req hint: ui_text,
        req rows: |v| seq_with(v, bg_offer_row),
    }

    fn bg_place -> BgPlaceVM {
        req tone: super::enums::bg_place_tone,
        req tip: ui_text,
    }

    fn bg_hero_tier -> BgHeroTierVM {
        opt last_up_round,
        req tip: bg_kv_tip,
    }

    fn bg_hero_cloud -> BgHeroCloudVM {
        req text: ui_text,
        req tip: ui_text,
    }

    fn bg_recent_board -> BgRecentBoardVM {
        req index,
        req label: ui_text,
    }

    fn bg_hero_board -> BgHeroBoardVM {
        opt latest,
        req recent: |v| seq_with(v, bg_recent_board),
        req encounters: ui_text,
    }

    fn bg_hero_row -> BgHeroRowVM {
        req hero_card_id,
        opt place: bg_place,
        req hp_text,
        req hp_low,
        opt tier: bg_hero_tier,
        opt cloud: bg_hero_cloud,
        opt trinkets,
        opt board: bg_hero_board,
    }

    fn bg_board_card -> BgBoardCardVM {
        skip taunt,
        skip divine_shield,
        skip poisonous,
        skip venomous,
        skip windfury,
        skip reborn,
        skip tech_level,
        skip cleave,
        skip mega_windfury,
        skip enchant_script_nums2,
        skip enchant_card_ids,
        skip enchant_script_nums,
        req card_id,
        req name,
        req cost,
        opt atk,
        opt health,
    }

    fn bg_board_snap -> BgBoardSnapVM {
        req turn,
        req cards: |v| seq_with(v, bg_board_card),
    }

    fn bg_combat_column -> BgCombatColumnVM {
        req side: super::enums::bg_combat_side,
        req title: ui_text,
    }

    fn bg_last_combat -> BgLastCombatVM {
        opt opp_board: bg_board_snap,
        req columns: |v| seq_with(v, bg_combat_column),
    }

    fn bg_session_metric -> BgSessionMetricVM {
        req label_key,
        req value,
    }

    fn bg_session_line -> BgSessionLineVM {
        req bucket: super::enums::session_bg_bucket,
        req text: ui_text,
        req metrics: |v| seq_with(v, bg_session_metric),
        opt places,
    }

    fn bg_pool_pinned -> BgPoolPinnedVM {
        req tier,
        req card_id,
    }

    fn bg_pool_panel -> BgPoolPanelVM {
        req races: bg_race_chips,
        req pinned: |v| seq_with(v, bg_pool_pinned),
        req pinned_rows,
        req pinned_minions,
    }

    fn bg_pool_minion -> BgPoolMinionVM {
        req card_id,
        req name,
        req races,
        opt mechanics,
        opt seen,
        opt remaining,
    }

    fn bg_pool_tier -> BgPoolTierVM {
        req tier,
        req minions: |v| seq_with(v, bg_pool_minion),
    }

    fn bg_pool -> BgPoolVM {
        req tiers: |v| seq_with(v, bg_pool_tier),
    }

    fn bg_panel -> BgPanelVM {
        req sub: |v| seq_with(v, bg_sub_chip),
        opt gold_tip: ui_text,
        opt env: bg_env,
        opt shop_marks: bg_shop_marks,
        opt highlight_golden,
        opt suggest_cards,
        opt suggest_tribes,
        opt hp_curve: bg_hp_curve,
        opt hero_picks: |v| seq_with(v, bg_hero_pick_row),
        opt offer: bg_offer_panel,
        req heroes: |v| seq_with(v, bg_hero_row),
        opt last_combat: bg_last_combat,
        opt session: bg_session_line,
        req pins: bg_pins,
        opt pool: bg_pool_panel,
        opt alerts: panel_alerts,
    }

    fn bg_shop_mark -> BgShopMarkVM {
        req entity_id,
        req pinned,
        req triple,
        opt suggested,
    }

}

#[inline(never)]
fn bg_shop_marks(v: &Value) -> Result<Vec<BgShopMarkVM>, Error> {
    seq_with(v, bg_shop_mark)
}

crate::slim_schema::slim_schema!(OvlGame, reader [fn game -> OvlGame]);

struct_readers! {
    pub(crate) fn overlay_hotkey_payload -> OverlayHotkeyPayload {
        req action: super::enums::overlay_hotkey_action,
        opt panel,
    }

    fn overlay_vm -> OverlayVM {
        req scene: super::enums::overlay_scene,
        req match_key,
        req settling,
        opt phase: super::enums::overlay_phase,
        req panels: overlay_panels,
        req solo: overlay_solo,
        req auto_expand: |v| seq_with(v, super::enums::overlay_fold_key),
        opt mulligan: mulligan_stage,
        opt hand_markers: hand_markers,
        opt power_revision,
        opt trackers_in_background,
    }

    fn overlay_panels -> OverlayPanelsVM {
        req deck,
        req opp,
        req bg,
        req arena_stage,
        opt arena_deck,
        req secret_cands,
        req mulligan_stage,
        req opp_hand_markers,
        req secrets_in_deck,
    }

    fn overlay_solo -> OverlaySoloVM {
        opt deck_phase: super::enums::overlay_phase,
        req bg,
        req arena,
    }

    fn mulligan_deck_row -> MulliganDeckRowVM {
        req card_id,
        req name,
        req cost,
        opt rarity,
        req count,
        opt keep_pct,
        opt wr_impact,
        opt personal_keep,
        opt personal_wr_impact,
        opt drawn_wr,
        opt sample,
        opt tip: ui_text,
        opt in_hand,
        opt mulliganed,
    }

    fn mulligan_filter_pill -> MulliganFilterPillVM {
        req setting_key,
        req next_value,
        req label: ui_text,
        opt active,
        opt tip: ui_text,
    }

    fn mulligan_stage -> MulliganStageVM {
        req cards: |v| seq_with(v, mulligan_card),
        req with_head,
        opt miss: ui_text,
        default deck: |v| seq_with(v, mulligan_deck_row),
        opt slice: ui_text,
        opt slice_key,
        opt slice_next,
        default filters: |v| seq_with(v, mulligan_filter_pill),
        opt sample_pill: ui_text,
    }

    fn mulligan_card -> MulliganStageCardVM {
        req card_id,
        req name,
        opt pos,
        opt keep_pct,
        opt keep_wr,
        opt tone: super::enums::mulligan_advice,
        req advice: ui_text,
        req keep_text: ui_text,
        req wr_text: ui_text,
        opt wr_label: ui_text,
        opt wr_impact: ui_text,
        opt wr_impact_label: ui_text,
        opt personal_keep: ui_text,
        opt sample: ui_text,
        opt tip: ui_text,
    }

    fn hand_markers -> OppHandMarkersVM {
        req compact,
        req chips: |v| seq_with(v, marker_chip),
    }

    fn marker_chip -> OppHandMarkerChipVM {
        req turn: ui_text,
        opt badge: super::enums::opp_hand_marker_badge,
        opt prepared,
        opt health_payment,
        opt temporary,
        opt cost,
        opt name,
        opt buffs,
        opt aged,
        opt round,
        opt prepare_discount,
        opt sequence_info,
        opt immolate_turns,
    }

    fn arena_draft -> ArenaDraftVM {
        req stage: arena_stage,
        req list: arena_list,
        default drafted: arena_drafted_cards,
        opt runes: deck_runes,
    }

    fn arena_draft_conditional_option -> ArenaDraftConditionalOption {
        req card_id,
        req condition: super::enums::arena_draft_condition,
    }

    fn arena_draft_stat -> ArenaDraftStatVM {
        req label: ui_text,
        req value,
        opt tone: super::enums::arena_stat_tone,
    }

    fn arena_draft_widget -> ArenaDraftWidgetVM {
        req card_id,
        req recommended,
        req tip: ui_text,
        opt sample: ui_text,
        req stats: |v| seq_with(v, arena_draft_stat),
        opt package,
        opt low_data,
        opt synergy_count,
        opt hero_tip: ui_text,
    }

    fn arena_stage -> ArenaDraftStageVM {
        req kind: super::enums::arena_draft_stage_kind,
        req cards: |v| seq_with(v, arena_draft_widget),
        req with_head,
        opt note: ui_text,
        opt redraft: ui_text,
        opt miss: ui_text,
        opt package_popup,
    }

    fn arena_draft_row -> ArenaDraftRowVM {
        req card_id,
        opt right: ui_text,
        opt pct: ui_text,
        opt tip: ui_text,
        opt package: ui_text,
    }

    fn arena_draft_redraft_row -> ArenaDraftRedraftRowVM {
        req card_id,
        opt right: ui_text,
        req pct: ui_text,
        opt tip: ui_text,
    }

    fn arena_draft_redraft -> ArenaDraftRedraftVM {
        req sub: ui_text,
        req rows: |v| seq_with(v, arena_draft_redraft_row),
    }

    fn arena_list -> ArenaDraftListVM {
        req kind: super::enums::arena_draft_list_kind,
        opt sub: ui_text,
        opt waiting: ui_text,
        opt stats_miss: ui_text,
        req rows: |v| seq_with(v, arena_draft_row),
        opt redraft: arena_draft_redraft,
    }
}

#[inline(never)]
fn arena_drafted_cards(v: &Value) -> Result<Vec<ArenaDraftedCardVM>, Error> {
    seq_with(v, arena_drafted_card)
}

#[inline(never)]
fn arena_conditional_options(v: &Value) -> Result<Vec<ArenaDraftConditionalOption>, Error> {
    seq_with(v, arena_draft_conditional_option)
}

#[inline(never)]
fn arena_drafted_card(v: &Value) -> Result<ArenaDraftedCardVM, Error> {
    let f = Fields::of(v, "ArenaDraftedCardVM")?;
    let (card_id, name, cost) = super::cards::card_head(&f)?;
    Ok(ArenaDraftedCardVM {
        card_id,
        name,
        cost,
        count: f.req("count")?,
        rarity: f.opt("rarity")?,
        card_type: f.opt("cardType")?,
        pick_rate: f.opt("pickRate")?,
        pick_rate_tip: f.opt_with("pickRateTip", ui_text)?,
        deck_impact: f.opt("deckImpact")?,
        deck_impact_tip: f.opt_with("deckImpactTip", ui_text)?,
        linked_options: f.opt("linkedOptions")?,
        discard_options: f.opt("discardOptions")?,
        conditional_options: f.default_with("conditionalOptions", arena_conditional_options)?,
    })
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
            "keepWr": 52.25, "tone": "keep",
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
                "autoExpand": ["secrets", "fxMine"],
                "mulligan": {"cards": [cell, {"cardId": "X", "name": "X",
                    "advice": {"raw": "—"}, "keepText": {"raw": "—"},
                    "wrText": {"raw": "—"}}], "withHead": true, "miss": {"key": "overlay.mullMiss"}},
                "handMarkers": {"compact": true, "chips": [chip, {"turn": {}}]}}),
            overlay_vm,
        );
    }
}
