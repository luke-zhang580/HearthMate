//! 墓地和持续效果共用逐字段读取器，避免为两侧列表生成整套 serde Visitor。

use hm_contract::types::{
    EffectVM, EffectsVM, GraveCardVM, GravePoolBadgeVM, GravePoolCardVM, GravePoolsVM, GraveVM,
    SecretCardVM, SecretVM,
};
use serde_json::{Error, Value};

use crate::value_de::{seq_with, Fields};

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
    Ok(SecretCardVM {
        card_id: f.req("cardId")?,
        name: f.req("name")?,
        cost: f.req("cost")?,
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
    Ok(GraveCardVM {
        card_id: f.req("cardId")?,
        name: f.req("name")?,
        cost: f.req("cost")?,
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
    Ok(GravePoolCardVM {
        card_id: f.req("cardId")?,
        name: f.req("name")?,
        cost: f.req("cost")?,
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
    Ok(EffectVM {
        card_id: f.req("cardId")?,
        name: f.req("name")?,
        cost: f.req("cost")?,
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
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::value_de::ObjDe;
    use serde::de::DeserializeOwned;
    use serde_json::json;

    // 对每一层对象删键、替换类型、追加未知键；参考路径始终使用契约的 derive。
    fn check<T: DeserializeOwned + PartialEq + std::fmt::Debug>(
        original: Value,
        decode: fn(&Value) -> Result<T, Error>,
    ) {
        fn paths(v: &Value, at: String, out: &mut Vec<String>) {
            out.push(at.clone());
            match v {
                Value::Object(map) => {
                    for (key, child) in map {
                        paths(child, format!("{at}/{key}"), out);
                    }
                }
                Value::Array(items) => {
                    for (i, child) in items.iter().enumerate() {
                        paths(child, format!("{at}/{i}"), out);
                    }
                }
                _ => {}
            }
        }
        let same = |value: &Value, path: &str| {
            assert_eq!(
                decode(value).map_err(|_| ()),
                T::deserialize(ObjDe(value)).map_err(|_| ()),
                "{path}"
            );
        };
        assert!(decode(&original).is_ok(), "有效样例");
        same(&original, "原样");
        let mut all = Vec::new();
        paths(&original, String::new(), &mut all);
        for path in all {
            for replacement in [
                json!(null),
                json!(true),
                json!(0),
                json!(1.5),
                json!("?"),
                json!([]),
                json!({}),
            ] {
                let mut value = original.clone();
                *value.pointer_mut(&path).expect("路径存在") = replacement;
                same(&value, &path);
            }
            if let Some((parent, key)) = path.rsplit_once('/') {
                let mut value = original.clone();
                if let Some(Value::Object(map)) = value.pointer_mut(parent) {
                    map.remove(key);
                    same(&value, &path);
                }
            }
            let mut value = original.clone();
            if let Some(Value::Object(map)) = value.pointer_mut(&path) {
                map.insert("futureField".into(), json!({"nested": [1, null]}));
                same(&value, &path);
            }
        }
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
        for kind in ["weapon", "quest", "location", "permanent"] {
            let row = json!({"cardId":"B", "name":"持续效果", "cost":3, "kind":kind,
                "stacks":2, "progress":1, "total":3, "durability":2, "damage":1,
                "atk":3, "cooldown":1, "uses":2, "done":true,
                "atkDurability":{"key":"overlay.weaponDurability", "vars":{"n":{"num":2}}}});
            check(json!({"mine":[row], "opp":[row]}), effects);
        }
    }
}
