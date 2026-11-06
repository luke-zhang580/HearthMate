//! 墓地和持续效果共用逐字段读取器，避免为两侧列表生成整套 serde Visitor。

use hm_contract::badges::CounterBadgeVM;
use hm_contract::types::{
    DiscoverCardVM, DiscoverVM, EffectVM, EffectsVM, GraveCardVM, GravePoolBadgeVM,
    GravePoolCardVM, GravePoolsVM, GraveVM, SecretCardVM, SecretVM,
};
use serde_json::{Error, Value};

use crate::overlay::{OvlBoard, OvlBoardMinion};
use crate::value_de::{seq_with, Fields};

use super::cards::card_head;

pub(super) fn counter_badges(v: &Value) -> Result<Vec<CounterBadgeVM>, Error> {
    seq_with(v, counter_badge)
}

fn counter_badge(v: &Value) -> Result<CounterBadgeVM, Error> {
    let f = Fields::of(v, "CounterBadgeVM")?;
    Ok(CounterBadgeVM {
        id: f.req("id")?,
        side: f.req("side")?,
        tone: f.req("tone")?,
        label: f.req("label")?,
        text: f.req("text")?,
        tip: f.opt("tip")?,
        visible: f.req("visible")?,
        danger: f.opt("danger")?,
        zero: f.opt("zero")?,
    })
}

pub(super) fn discover(v: &Value) -> Result<DiscoverVM, Error> {
    let f = Fields::of(v, "DiscoverVM")?;
    Ok(DiscoverVM {
        source_name: f.opt("sourceName")?,
        cards: f.req_with("cards", discover_cards)?,
    })
}

fn discover_cards(v: &Value) -> Result<Vec<DiscoverCardVM>, Error> {
    seq_with(v, discover_card)
}

fn discover_card(v: &Value) -> Result<DiscoverCardVM, Error> {
    let f = Fields::of(v, "DiscoverCardVM")?;
    let entity_id = f.opt("entityId")?;
    let assemble_half = f.opt("assembleHalf")?;
    let assemble_selected = f.opt("assembleSelected")?;
    let assemble_hovered = f.opt("assembleHovered")?;
    let assemble = f.opt_with("assemble", super::cards::assemble_component)?;
    let (card_id, name, cost) = card_head(&f)?;
    Ok(DiscoverCardVM {
        entity_id,
        assemble_half,
        assemble_selected,
        assemble_hovered,
        assemble,
        card_id,
        name,
        cost,
        in_arena_pool: f.opt("inArenaPool")?,
        wr: f.opt("wr")?,
        wr_n: f.opt("wrN")?,
    })
}

pub(super) fn board(v: &Value) -> Result<OvlBoard, Error> {
    let f = Fields::of(v, "OvlBoard")?;
    Ok(OvlBoard {
        mine: f.req_with("mine", board_minions)?,
        opp: f.req_with("opp", board_minions)?,
    })
}

fn board_minions(v: &Value) -> Result<Vec<OvlBoardMinion>, Error> {
    seq_with(v, board_minion)
}

fn board_minion(v: &Value) -> Result<OvlBoardMinion, Error> {
    let f = Fields::of(v, "OvlBoardMinion")?;
    let entity_id = f.opt("entityId")?;
    let assemble = f.opt_with("assemble", super::cards::assemble_component)?;
    let (card_id, name, cost) = card_head(&f)?;
    Ok(OvlBoardMinion {
        entity_id,
        assemble,
        card_id,
        name,
        cost,
        play_index: f.req("playIndex")?,
        titan_used: f.opt("titanUsed")?,
        titan_max: f.opt("titanMax")?,
        marks: f.opt("marks")?,
        atk_hp: f.opt("atkHp")?,
        keywords: f.opt("keywords")?,
    })
}

pub(super) fn secrets(v: &Value) -> Result<SecretVM, Error> {
    let f = Fields::of(v, "SecretVM")?;
    Ok(SecretVM {
        count: f.req("count")?,
        candidates: f.req_with("candidates", secret_cards)?,
        known: f.opt_with("known", super::cards::card_lites)?,
        possible_count: f.opt("possibleCount")?,
    })
}

fn secret_cards(v: &Value) -> Result<Vec<SecretCardVM>, Error> {
    seq_with(v, secret_card)
}

fn secret_card(v: &Value) -> Result<SecretCardVM, Error> {
    let f = Fields::of(v, "SecretCardVM")?;
    let (card_id, name, cost) = card_head(&f)?;
    Ok(SecretCardVM {
        card_id,
        name,
        cost,
        possible: f.req("possible")?,
        triggers: f.opt("triggers")?,
        manual_only: f.opt("manualOnly")?,
        conditional: f.opt("conditional")?,
        manual: f.opt("manual")?,
    })
}

pub(super) fn grave(v: &Value) -> Result<GraveVM, Error> {
    let f = Fields::of(v, "GraveVM")?;
    Ok(GraveVM {
        mine: f.req_with("mine", grave_cards)?,
        opp: f.req_with("opp", grave_cards)?,
        pools: f.opt_with("pools", grave_pools)?,
        opp_pools: f.opt_with("oppPools", grave_pools)?,
        mine_total: f.opt("mineTotal")?,
        opp_total: f.opt("oppTotal")?,
    })
}

fn grave_cards(v: &Value) -> Result<Vec<GraveCardVM>, Error> {
    seq_with(v, grave_card)
}

fn grave_card(v: &Value) -> Result<GraveCardVM, Error> {
    let f = Fields::of(v, "GraveCardVM")?;
    let (card_id, name, cost) = card_head(&f)?;
    Ok(GraveCardVM {
        card_id,
        name,
        cost,
        count: f.req("count")?,
        kind: f.req("kind")?,
        pool_marks: f.opt("poolMarks")?,
    })
}

fn grave_pools(v: &Value) -> Result<GravePoolsVM, Error> {
    let f = Fields::of(v, "GravePoolsVM")?;
    Ok(GravePoolsVM {
        resurrect: f.req_with("resurrect", grave_badge)?,
        deathrattle: f.req_with("deathrattle", grave_badge)?,
        murloc: f.req_with("murloc", grave_badge)?,
        badges: f.opt("badges")?,
    })
}

fn grave_badge(v: &Value) -> Result<GravePoolBadgeVM, Error> {
    let f = Fields::of(v, "GravePoolBadgeVM")?;
    Ok(GravePoolBadgeVM {
        count: f.req("count")?,
        names: f.req("names")?,
        cards: f.opt_with("cards", grave_pool_cards)?,
    })
}

fn grave_pool_cards(v: &Value) -> Result<Vec<GravePoolCardVM>, Error> {
    seq_with(v, grave_pool_card)
}

fn grave_pool_card(v: &Value) -> Result<GravePoolCardVM, Error> {
    let f = Fields::of(v, "GravePoolCardVM")?;
    let (card_id, name, cost) = card_head(&f)?;
    Ok(GravePoolCardVM {
        card_id,
        name,
        cost,
        count: f.req("count")?,
    })
}

pub(super) fn effects(v: &Value) -> Result<EffectsVM, Error> {
    let f = Fields::of(v, "EffectsVM")?;
    Ok(EffectsVM {
        mine: f.req_with("mine", effect_rows)?,
        opp: f.req_with("opp", effect_rows)?,
    })
}

fn effect_rows(v: &Value) -> Result<Vec<EffectVM>, Error> {
    seq_with(v, effect)
}

fn effect(v: &Value) -> Result<EffectVM, Error> {
    let f = Fields::of(v, "EffectVM")?;
    let entity_id = f.opt("entityId")?;
    let assemble = f.opt_with("assemble", super::cards::assemble_component)?;
    let (card_id, name, cost) = card_head(&f)?;
    Ok(EffectVM {
        entity_id,
        assemble,
        card_id,
        name,
        cost,
        kind: f.req("kind")?,
        stacks: f.opt("stacks")?,
        progress: f.opt("progress")?,
        total: f.opt("total")?,
        durability: f.opt("durability")?,
        damage: f.opt("damage")?,
        atk: f.opt("atk")?,
        cooldown: f.opt("cooldown")?,
        uses: f.opt("uses")?,
        atk_durability: f.opt("atkDurability")?,
        done: f.opt("done")?,
        keywords: f.opt("keywords")?,
    })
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
                {"cardId":"B","name":"候选乙","cost":3,"inArenaPool":false,"wr":null,"wrN":null}
            ]}),
            discover,
        );
    }

    #[test]
    fn board_tree_keeps_play_order_keywords_and_titan_uses() {
        let minion = json!({"entityId":12, "assemble":{"en":["Top","Bottom"],"zh":["上半","下半"]},
            "cardId":"A", "name":"随从", "cost":4, "playIndex":i64::MAX,
            "titanUsed":2, "titanMax":4, "atkHp":"4/5", "keywords":[{"key":"marker.ELUSIVE"}],
            "marks":["taunt","shield","poison","reborn","windfury","stealth",
                "frozen","dormant","lifesteal","silence","immune","cantAttack"]});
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
}
