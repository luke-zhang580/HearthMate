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

use crate::overlay::{OverlayState, OvlDeck, OvlGame, OvlOpp, OvlSettings};
use crate::value_de::{seq_with, struct_readers};

struct_readers! {
    pub(crate) fn overlay_state -> OverlayState {
        req seq,
        req lang,
        req settings: settings,
        req hs,
        req cards_db,
        opt deck: deck,
        req opp: opp,
        req game: game,
        opt secrets: super::combat::secrets,
        opt grave: super::combat::grave,
        opt board: super::combat::board,
        opt counters,
        opt effects: super::combat::effects,
        opt discover: super::combat::discover,
        opt bg,
        opt bg_pool,
        opt overlay: overlay_vm,
        opt counter_badges: super::combat::counter_badges,
        opt skin: super::skin::skin_frame,
        opt arena_draft: arena_draft,
        opt opp_panel: opp_panel,
        opt deck_panel: deck_panel,
        opt bg_panel: bg_panel,
    }

    fn opp_panel -> OppPanelVM {
        req chips,
        opt sub_tip,
        opt hand_count,
        opt mulligan,
        req sections,
        req guess_inferred,
        opt secrets,
        opt alerts,
        opt ingest_alerts,
        opt guess_tip,
    }

    fn deck_panel -> DeckPanelVM {
        req alerts,
        opt session,
        opt think,
        opt turn_no,
    }

}

crate::slim_schema::slim_schema!(OvlSettings, reader [fn settings -> OvlSettings]);

crate::slim_schema::slim_schema!(OvlOpp, reader [fn opp -> OvlOpp]);

crate::slim_schema::slim_schema!(OvlDeck, reader [fn deck -> OvlDeck]);

struct_readers! {

    fn bg_panel -> BgPanelVM {
        req sub,
        opt gold_tip,
        opt env,
        opt shop_marks,
        opt highlight_golden,
        opt suggest_cards,
        opt suggest_tribes,
        opt hp_curve,
        opt hero_picks,
        opt offer,
        req heroes,
        opt last_combat,
        opt session,
        req pins,
        opt pool,
        opt alerts,
    }

}

crate::slim_schema::slim_schema!(OvlGame, reader [fn game -> OvlGame]);

struct_readers! {

    fn overlay_vm -> OverlayVM {
        req scene,
        req match_key,
        req settling,
        opt phase,
        req panels: overlay_panels,
        req solo: overlay_solo,
        req auto_expand,
        opt mulligan: mulligan_stage,
        opt hand_markers: hand_markers,
        opt power_revision,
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
        opt deck_phase,
        req bg,
        req arena,
    }

    fn mulligan_stage -> MulliganStageVM {
        req cards: |v| seq_with(v, mulligan_card),
        req with_head,
        opt miss,
    }

    fn mulligan_card -> MulliganStageCardVM {
        req card_id,
        req name,
        opt pos,
        opt keep_pct,
        opt keep_wr,
        opt tone,
        req advice,
        req keep_text,
        req wr_text,
        opt wr_label,
        opt wr_impact,
        opt wr_impact_label,
        opt personal_keep,
        opt sample,
        opt tip,
    }

    fn hand_markers -> OppHandMarkersVM {
        req compact,
        req chips: |v| seq_with(v, marker_chip),
    }

    fn marker_chip -> OppHandMarkerChipVM {
        req turn,
        opt badge,
        opt prepared,
        opt health_payment,
        opt temporary,
        opt cost,
        opt name,
        opt buffs,
        opt aged,
        opt round,
    }

    fn arena_draft -> ArenaDraftVM {
        req stage: arena_stage,
        req list: arena_list,
        opt drafted,
    }

    fn arena_stage -> ArenaDraftStageVM {
        req kind,
        req cards,
        req with_head,
        opt note,
        opt redraft,
        opt miss,
    }

    fn arena_list -> ArenaDraftListVM {
        req kind,
        opt sub,
        opt waiting,
        opt stats_miss,
        req rows,
        opt redraft,
    }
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
