//! 墓地和持续效果共用逐字段读取器，避免为两侧列表生成整套 serde Visitor。

use hm_contract::badges::CounterBadgeVM;
use hm_contract::types::{
    DiscoverCardVM, DiscoverGiftVM, DiscoverVM, EffectVM, EffectsVM, GraveCardVM, GravePoolBadgeVM,
    GravePoolCardVM, GravePoolsVM, GraveVM, SecretCardVM, SecretVM, SpecialZoneCardVM,
    SpecialZoneVM,
};
use serde_json::{Error, Value};

use crate::overlay::{OvlBoard, OvlBoardMinion};
use crate::value_de::{seq_with, struct_readers};

use super::cards::card_head;

pub(super) fn counter_badges(v: &Value) -> Result<Vec<CounterBadgeVM>, Error> {
    seq_with(v, counter_badge)
}

struct_readers! {
    fn counter_badge -> CounterBadgeVM {
        req id: super::enums::special_counter_id,
        req side: super::enums::counter_side,
        req tone: super::enums::counter_badge_tone,
        req label: super::overlay_frame::ui_text,
        req text: super::overlay_frame::ui_text,
        req tip: super::overlay_frame::ui_text,
        req visible,
        opt danger,
        opt zero,
        opt icon_card_id,
    }

    pub(super) fn discover -> DiscoverVM {
        opt source_name,
        req cards: discover_cards,
    }
}

fn discover_cards(v: &Value) -> Result<Vec<DiscoverCardVM>, Error> {
    seq_with(v, discover_card)
}

struct_readers! {
    fn discover_gift -> DiscoverGiftVM {
        req entity_id,
        (card_id, name, cost) = card_head,
    }

    fn discover_card -> DiscoverCardVM {
        req entity_id,
        opt dark_gift: discover_gift,
        opt assemble_half,
        opt assemble_selected,
        opt assemble_hovered,
        opt assemble: super::cards::assemble_component,
        (card_id, name, cost) = card_head,
        opt in_arena_pool,
        opt arena_discover_sample_patch,
        opt wr,
        opt wr_n,
        opt arena_drawn_delta,
        opt arena_drawn_global,
        opt condition_ready: super::overlay_frame::ui_text,
        opt wr_delta,
    }

}

crate::slim_schema::slim_schema!(OvlBoard, reader [pub(super) fn board -> OvlBoard]);

fn board_minions(v: &Value) -> Result<Vec<OvlBoardMinion>, Error> {
    seq_with(v, board_minion)
}

crate::slim_schema::slim_schema!(OvlBoardMinion, reader [fn board_minion -> OvlBoardMinion]);

struct_readers! {

    pub(super) fn secrets -> SecretVM {
        req count,
        req candidates: secret_cards,
        opt known: super::cards::card_lites,
        opt possible_count,
    }
}

fn secret_cards(v: &Value) -> Result<Vec<SecretCardVM>, Error> {
    seq_with(v, secret_card)
}

struct_readers! {
    fn secret_card -> SecretCardVM {
        (card_id, name, cost) = card_head,
        req possible,
        opt triggers,
        opt manual_only,
        opt conditional,
        opt manual,
    }

    pub(super) fn grave -> GraveVM {
        req mine: grave_cards,
        req opp: grave_cards,
        opt pools: grave_pools,
        opt opp_pools: grave_pools,
        opt mine_total,
        opt opp_total,
    }
}

fn grave_cards(v: &Value) -> Result<Vec<GraveCardVM>, Error> {
    seq_with(v, grave_card)
}

fn grave_pool_keys(v: &Value) -> Result<Vec<hm_contract::opp_panel::GravePoolKey>, Error> {
    seq_with(v, super::enums::grave_pool_key)
}

struct_readers! {
    fn grave_card -> GraveCardVM {
        (card_id, name, cost) = card_head,
        req count,
        req kind: super::enums::grave_kind,
        opt pool_marks: grave_pool_keys,
    }

    fn grave_pools -> GravePoolsVM {
        req resurrect: grave_badge,
        req deathrattle: grave_badge,
        req murloc: grave_badge,
        opt badges: grave_pool_keys,
    }

    fn grave_badge -> GravePoolBadgeVM {
        req count,
        req names,
        req cards: grave_pool_cards,
    }
}

fn grave_pool_cards(v: &Value) -> Result<Vec<GravePoolCardVM>, Error> {
    seq_with(v, grave_pool_card)
}

struct_readers! {
    fn grave_pool_card -> GravePoolCardVM {
        (card_id, name, cost) = card_head,
        req count,
    }

    pub(super) fn effects -> EffectsVM {
        req mine: effect_rows,
        req opp: effect_rows,
        opt void_mine: special_zone,
        opt void_opp: special_zone,
        opt godfrey_mine: special_zone,
        opt godfrey_opp: special_zone,
    }

    fn special_zone -> SpecialZoneVM {
        req cards: special_zone_cards,
        req hidden_count,
        req partial,
    }

    fn special_zone_card -> SpecialZoneCardVM {
        (card_id, name, cost) = card_head,
        req count,
    }
}

fn special_zone_cards(v: &Value) -> Result<Vec<SpecialZoneCardVM>, Error> {
    seq_with(v, special_zone_card)
}

fn effect_rows(v: &Value) -> Result<Vec<EffectVM>, Error> {
    seq_with(v, effect)
}

struct_readers! {
    fn effect -> EffectVM {
        opt entity_id,
        opt assemble: super::cards::assemble_component,
        (card_id, name, cost) = card_head,
        req kind: super::enums::effect_kind,
        opt stacks,
        opt progress,
        opt total,
        opt durability,
        opt damage,
        opt atk,
        opt cooldown,
        opt uses,
        opt atk_durability: super::overlay_frame::ui_text,
        opt done,
        opt danger,
        opt keywords: super::overlay_frame::ui_texts,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::value_de::parity::check_tree_with as check;
    use serde_json::json;

    #[test]
    fn discover_tree_keeps_source_pool_and_winrate_sample() {
        check(
            json!({"sourceName":"发现来源", "cards":[
                {"entityId":41,"assembleHalf":1,"assembleSelected":true,"assembleHovered":false,
                    "assemble":{"en":["Top","Bottom"],"zh":["上半","下半"]},
                    "cardId":"A","name":"候选甲","cost":2,"inArenaPool":true,"wr":57.5,"wrN":400},
                {"entityId":42,"cardId":"B","name":"候选乙","cost":3,"inArenaPool":false,"wr":null,"wrN":null}
            ]}),
            discover,
        );
    }

    #[test]
    fn board_tree_keeps_play_order_keywords_and_titan_uses() {
        let minion = json!({"entityId":12, "assemble":{"en":["Top","Bottom"],"zh":["上半","下半"]},
            "cardId":"A", "name":"随从", "cost":4, "playIndex":i64::MAX,
            "titanUsed":2, "titanMax":4, "atkHp":"4/5", "keywords":[{"key":"marker.ELUSIVE"}]});
        check(json!({"mine":[minion],"opp":[minion]}), board);
    }

    #[test]
    fn secrets_tree_preserves_known_cards_and_candidate_states() {
        check(
            json!({"count": 2, "possibleCount": 1,
                "candidates": [{"cardId":"S", "name":"奥秘", "cost":3, "possible":false,
                    "triggers":["spell"], "manualOnly":true, "conditional":true, "manual":false}],
                "known": [{"cardId":"K", "name":"已知奥秘", "cost":2, "type":"SPELL",
                    "rarity":"COMMON", "attack":0, "health":1, "mechanics":["SECRET"], "pos":1}]}),
            secrets,
        );
    }

    #[test]
    fn grave_tree_preserves_contract_at_every_depth() {
        let row = json!({"cardId":"A", "name":"鱼人", "cost":1, "count":2,
            "kind":"died", "poolMarks":["resurrect", "deathrattle", "murloc"]});
        let badge = json!({"count":2, "names":["鱼人"],
            "cards":[{"cardId":"A", "name":"鱼人", "cost":1, "count":2}]});
        let pools = json!({"resurrect":badge, "deathrattle":badge, "murloc":badge,
            "badges":["resurrect", "deathrattle", "murloc"]});
        for kind in ["died", "discarded", "milled"] {
            let mut row = row.clone();
            row["kind"] = json!(kind);
            check(
                json!({"mine":[row], "opp":[row], "pools":pools, "oppPools":pools,
                "mineTotal":2, "oppTotal":2}),
                grave,
            );
        }
    }

    #[test]
    fn effects_tree_preserves_contract_at_every_depth() {
        let kinds = [
            "weapon",
            "quest",
            "location",
            "permanent",
            "conditional",
            "temporary",
            "objective",
        ];
        for kind in kinds {
            let row = json!({"entityId":7, "assemble":{"en":["Top","Bottom"],"zh":["上半","下半"]},
                "cardId":"B", "name":"持续效果", "cost":3, "kind":kind,
                "stacks":2, "progress":1, "total":3, "durability":2, "damage":1,
                "atk":3, "cooldown":1, "uses":2, "done":true, "keywords":[{"key":"marker.LIFESTEAL"}],
                "atkDurability":{"key":"overlay.weaponDurability", "vars":{"n":{"num":2}}}});
            check(json!({"mine":[row], "opp":[row]}), effects);
        }
    }
    #[test]
    fn entity_identity_missing_and_null_fail_but_zero_is_preserved() {
        {
            let value =
                serde_json::to_value(hm_contract::types::DiscoverCardVM::default()).unwrap();
            assert_eq!(discover_card(&value).unwrap().entity_id, 0);
            let mut missing = value.clone();
            missing.as_object_mut().unwrap().remove("entityId");
            assert!(discover_card(&missing).is_err());
            let mut null = value;
            null["entityId"] = serde_json::Value::Null;
            assert!(discover_card(&null).is_err());
        }
        {
            let value = serde_json::to_value(OvlBoardMinion::default()).unwrap();
            assert_eq!(board_minion(&value).unwrap().entity_id, 0);
            let mut missing = value.clone();
            missing.as_object_mut().unwrap().remove("entityId");
            assert!(board_minion(&missing).is_err());
            let mut null = value;
            null["entityId"] = serde_json::Value::Null;
            assert!(board_minion(&null).is_err());
        }
    }
}
