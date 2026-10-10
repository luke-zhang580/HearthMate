//! 树上手写解码（main-size2）：几个 derive 解码代码特别大的契约类型，主窗改在回包 / 整帧的 `Value` 树上按字段手写解，
//! 字段值仍经 [`crate::value_de::ObjDe`]（嵌套类型照旧用 derive）。逐字段读取器与「同成败、同值、同报错」的口径见
//! [`crate::value_de::Fields`]；唯一口径差同 `ObjDe`：结构体只收对象（宿主序列化结构体恒为对象）。
//!
//! **战绩分页行**（`get-match-page`）：`MatchPageRow` 以 `#[serde(flatten)]` 内嵌 `MatchRecord`，后者又以 `flatten` 收
//! 未知键（`extra`）。derive 版先把整行缓冲成 serde 的 `Content`，再用 `FlatMapDeserializer` / `ContentRefDeserializer`
//! 解 `MatchRecord` 整棵子树——战绩行的全部嵌套类型（出牌 / 时间线 / 战棋末战 / 段位 / 留牌 …）在主窗包里各编一份
//! `Content` 后端，另带一份按字节匹配字段名的 `visit_bytes`（twiggy @3ca1fbe6：`FlatMapDeserializer` 版 `MatchRecord`
//! 14 K raw，`Content` 相关 80 余个符号约 48 K raw）。这里在同一棵树上直接取键：先解行自己的四个键（derive 第一遍
//! 就报它们的错），再解 `MatchRecord` 的字段，其余键原样收进 `extra`（键序不变，与 `Content` 往返的值逐值相等）。
//!
//! **主窗整帧**（main-size2b，[`main_frame`]）：`MainState` / `AppSettings`（105 个字段）/ 四个主窗精简结构，经
//! `state::Frame::decode` 接进整帧解码。

use hm_contract::ipc::{MatchPageReply, MatchPageRow};
use hm_contract::types::MatchRecord;
use serde_json::{Error, Map, Value};

use crate::value_de::{seq_with, Fields};

mod main_frame;

pub(crate) use main_frame::main_state;

/// `MatchPageRow` 自己的键（线上名）：derive 第一遍按键序解它们，其余键缓冲给 `MatchRecord`。
const ROW_OWN_KEYS: [&str; 4] = ["recordKey", "archived", "mulliganView", "bgHeroBaseId"];

/// `MatchRecord` 的字段键（线上名，不含 `extra`）：不在这里、也不在 [`ROW_OWN_KEYS`] 里的键进 `extra`。
/// 与 [`match_page_row`] 里逐字段读的键一一对应（单测按全字段样例核对）。
const RECORD_KEYS: [&str; 28] = [
    "ts",
    "sourceKey",
    "gameType",
    "formatType",
    "scenarioId",
    "myClass",
    "oppClass",
    "myName",
    "oppName",
    "result",
    "turns",
    "deckName",
    "deckCode",
    "durationSec",
    "myPlayed",
    "oppPlayed",
    "timeline",
    "note",
    "bgPlace",
    "bgHeroCardId",
    "bgHeroName",
    "bgRating",
    "bgLastCombat",
    "rank",
    "coinPlay",
    "oppArchetype",
    "mulligan",
    "bgOfferPicks",
];

/// `get-match-page` 回包的数据形状（同 `MatchPageReply` 经 `ObjDe` 的 derive）。
pub(crate) fn match_page_reply(v: &Value) -> Result<MatchPageReply, Error> {
    let mut f = Fields::of(v, "MatchPageReply")?;
    let out = MatchPageReply {
        total: f.req("total"),
        records: f.req_with("records", match_page_rows),
        archived: f.opt("archived"),
    };
    f.finish(out)
}

fn match_page_rows(v: &Value) -> Result<Vec<MatchPageRow>, Error> {
    seq_with(v, match_page_row)
}

/// 战绩分页的一行（同 `MatchPageRow` 的 derive：先报行自己四个键的错，再报 `MatchRecord` 的错，见模块头）。
pub(crate) fn match_page_row(v: &Value) -> Result<MatchPageRow, Error> {
    let mut own = Fields::of(v, "MatchPageRow")?;
    let record_key = own.opt("recordKey");
    let archived = own.opt("archived");
    let mulligan_view = own.opt("mulliganView");
    let bg_hero_base_id = own.opt("bgHeroBaseId");
    own.finish(())?;
    let mut f = Fields::of(v, "MatchPageRow")?;
    let record = MatchRecord {
        ts: f.req("ts"),
        source_key: f.opt("sourceKey"),
        game_type: f.opt("gameType"),
        format_type: f.opt("formatType"),
        scenario_id: f.opt("scenarioId"),
        my_class: f.opt("myClass"),
        opp_class: f.opt("oppClass"),
        my_name: f.opt("myName"),
        opp_name: f.opt("oppName"),
        result: f.req("result"),
        turns: f.req("turns"),
        deck_name: f.opt("deckName"),
        deck_code: f.opt("deckCode"),
        duration_sec: f.req("durationSec"),
        my_played: f.opt("myPlayed"),
        opp_played: f.opt("oppPlayed"),
        timeline: f.opt("timeline"),
        note: f.opt("note"),
        bg_place: f.opt("bgPlace"),
        bg_hero_card_id: f.opt("bgHeroCardId"),
        bg_hero_name: f.opt("bgHeroName"),
        bg_rating: f.opt("bgRating"),
        bg_last_combat: f.opt("bgLastCombat"),
        rank: f.opt("rank"),
        coin_play: f.opt("coinPlay"),
        opp_archetype: f.opt("oppArchetype"),
        mulligan: f.opt("mulligan"),
        bg_offer_picks: f.opt("bgOfferPicks"),
        extra: record_extra(f.obj()),
    };
    Ok(MatchPageRow {
        record: f.finish(record)?,
        record_key,
        archived,
        mulligan_view,
        bg_hero_base_id,
    })
}

/// 行里既不是 `MatchPageRow` 自己的、也不是 `MatchRecord` 字段的键，按原键序原样拷贝（`MatchRecord::extra`）。
fn record_extra(obj: &Map<String, Value>) -> Map<String, Value> {
    obj.iter()
        .filter(|(k, _)| !RECORD_KEYS.contains(&k.as_str()) && !ROW_OWN_KEYS.contains(&k.as_str()))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bridge::{ipc_reply_from_tree, ipc_reply_from_tree_with};
    use crate::value_de::ObjDe;
    use hm_contract::types::{
        CoinPlay, MatchBgCombat, MatchBgOfferPick, MatchMulligan, MatchMulliganViewVM,
        MatchOppArchetype, MatchPlayedCard, MatchTimelinePlay, RankMedal,
    };
    use serde::Deserialize;
    use serde_json::json;

    /// 全字段的一行：`MatchRecord` 每个可选字段都有值（嵌套类型取缺省值），行自己的四个键都在，外加三个未知键
    /// （头 / 中 / 尾，值含嵌套对象与浮点数）。
    fn full_row() -> Value {
        let record = MatchRecord {
            ts: 1_700_000_000_000,
            source_key: Some("src".to_owned()),
            game_type: Some("ranked".to_owned()),
            format_type: Some("standard".to_owned()),
            scenario_id: Some(2),
            my_class: Some("MAGE".to_owned()),
            opp_class: Some("ROGUE".to_owned()),
            my_name: Some("me".to_owned()),
            opp_name: Some("opp".to_owned()),
            result: "win".to_owned(),
            turns: 9,
            deck_name: Some("deck".to_owned()),
            deck_code: Some("AAE".to_owned()),
            duration_sec: 420,
            my_played: Some(vec![MatchPlayedCard::default()]),
            opp_played: Some(vec![MatchPlayedCard::default()]),
            timeline: Some(vec![MatchTimelinePlay::default()]),
            note: Some("n".to_owned()),
            bg_place: Some(3),
            bg_hero_card_id: Some("TB_H".to_owned()),
            bg_hero_name: Some("hero".to_owned()),
            bg_rating: Some(6000),
            bg_last_combat: Some(MatchBgCombat::default()),
            rank: Some(RankMedal::default()),
            coin_play: Some(CoinPlay::Coin),
            opp_archetype: Some(MatchOppArchetype::default()),
            mulligan: Some(MatchMulligan::default()),
            bg_offer_picks: Some(vec![MatchBgOfferPick::default()]),
            extra: Map::new(),
        };
        let row = MatchPageRow {
            record,
            record_key: Some("k1".to_owned()),
            archived: Some(true),
            mulligan_view: Some(MatchMulliganViewVM::default()),
            bg_hero_base_id: Some("TB_B".to_owned()),
        };
        let Value::Object(fields) = serde_json::to_value(row).expect("序列化") else {
            unreachable!("结构体序列化成对象")
        };
        let mut out = Map::new();
        out.insert(
            "aFuture".to_owned(),
            json!({ "x": [1, 2.5, null], "y": "z" }),
        );
        let half = fields.len() / 2;
        for (i, (k, v)) in fields.into_iter().enumerate() {
            if i == half {
                out.insert("midFuture".to_owned(), json!(-3));
            }
            out.insert(k, v);
        }
        out.insert("zFuture".to_owned(), json!(1.5));
        Value::Object(out)
    }

    /// `MatchRecord` 里值是结构体的键（不喂数组，见下）。
    const STRUCT_KEYS: [&str; 4] = ["bgLastCombat", "rank", "oppArchetype", "mulligan"];

    /// 手写与 derive（经 `ObjDe`，即改前的生产路径）同成败、同值、同报错。
    fn same_row(v: &Value, what: &str) {
        let ours = match_page_row(v).map_err(|e| e.to_string());
        let theirs = MatchPageRow::deserialize(ObjDe(v)).map_err(|e| e.to_string());
        assert_eq!(ours, theirs, "{what}");
    }

    fn same_reply(v: &Value, what: &str) {
        let ours = match_page_reply(v).map_err(|e| e.to_string());
        let theirs = MatchPageReply::deserialize(ObjDe(v)).map_err(|e| e.to_string());
        assert_eq!(ours, theirs, "{what}");
    }

    /// 换值用的几种错类型 / 边界值（不喂数组给结构体位置：唯一口径差同 `ObjDe`，见模块头）。
    fn swaps() -> Vec<Value> {
        vec![
            Value::Null,
            json!(true),
            json!(0),
            json!(-1),
            json!(1.5),
            json!(u64::MAX),
            json!("x"),
            json!("coin"),
            json!({}),
            json!({ "k": 1 }),
            json!([]),
            json!(["x"]),
        ]
    }

    #[test]
    fn match_page_row_decodes_like_the_flatten_derive() {
        let row = full_row();
        let decoded = match_page_row(&row).expect("全字段样例解得出");
        // 键表与逐字段读的键一致：全字段样例里只有三个未知键进 `extra`
        assert_eq!(
            decoded.record.extra.keys().collect::<Vec<_>>(),
            ["aFuture", "midFuture", "zFuture"]
        );
        same_row(&row, "全字段样例原样");
        let Value::Object(map) = &row else {
            unreachable!()
        };
        let keys: Vec<String> = map.keys().cloned().collect();
        assert_eq!(keys.len(), RECORD_KEYS.len() + ROW_OWN_KEYS.len() + 3);
        for key in &keys {
            let mut v = row.clone();
            v.as_object_mut().expect("对象").shift_remove(key);
            same_row(&v, &format!("删 {key}"));
            for swap in swaps() {
                // 结构体位置不喂数组：derive 版在 `Content` 上会按位置读结构体，`ObjDe` 只收对象（模块头的唯一口径差）
                if swap.is_array() && STRUCT_KEYS.contains(&key.as_str()) {
                    continue;
                }
                let mut v = row.clone();
                v[key.as_str()] = swap.clone();
                same_row(&v, &format!("{key} = {swap}"));
            }
        }
        // 多处出错时报哪一个：两两组合（行自己的键 / 记录字段 / 必填缺失，键序先后两种），与 derive 逐字相同
        for a in &keys {
            for b in &keys {
                if a == b {
                    continue;
                }
                let mut v = row.clone();
                v[a.as_str()] = json!("x");
                v[b.as_str()] = json!({});
                same_row(&v, &format!("{a} 与 {b} 同时出错"));
                v.as_object_mut().expect("对象").shift_remove(b);
                same_row(&v, &format!("{a} 出错且删 {b}"));
            }
        }
        for v in [Value::Null, json!("x"), json!(1), json!([])] {
            same_row(&v, &format!("整行 {v}"));
        }
    }

    /// 嵌套层也有值的一行（NEW-size2-01）：在 [`full_row`] 上把结构体 / 数组位置填上非缺省值，行下最深到第 4 层。
    fn deep_row() -> Value {
        let mut row = full_row();
        row["myPlayed"] = json!([{ "cardId": "CS2_029", "name": "火球术", "count": 2 }]);
        row["oppPlayed"] = json!([
            { "cardId": "EX1_001", "name": "n", "count": 1 },
            { "cardId": "EX1_002", "name": "m", "count": 3 }
        ]);
        row["timeline"][0]["turn"] = json!(3);
        row["timeline"][0]["cardId"] = json!("CS2_029");
        row["rank"] = json!({ "league": 1, "stars": 2, "legend": 300, "starScale": 3 });
        row["oppArchetype"] = json!({
            "id": "a", "cloudId": 7, "confidence": 0.5, "ambiguous": true, "backfilled": false
        });
        row["mulligan"]["initial"] = json!([{ "cardId": "c1", "name": "n1" }]);
        row["mulligan"]["final"] = json!([{ "cardId": "c2", "name": "n2" }]);
        row["mulligan"]["coin"] = json!(true);
        row["bgOfferPicks"][0]["offered"] = json!(["a", "b"]);
        row["bgOfferPicks"][0]["chosen"] = json!("a");
        row["bgLastCombat"]["myHero"] = json!("TB_H");
        row["bgLastCombat"]["myTier"] = json!(4);
        row["mulliganView"]["drawn"] = json!([{ "cardId": "c3", "name": "n3" }]);
        row["mulliganView"]["adviceAgree"] = json!(2);
        row
    }

    /// `v`（位于指针 `at`）之下 `depth` 层的全部 JSON 指针：对象逐键、数组逐元素（深的在前）。
    fn nested_pointers(v: &Value, at: &str, depth: usize, out: &mut Vec<String>) {
        if depth == 0 {
            return;
        }
        let kids: Vec<(String, &Value)> = match v {
            Value::Object(m) => m.iter().map(|(k, c)| (format!("{at}/{k}"), c)).collect(),
            Value::Array(a) => a
                .iter()
                .enumerate()
                .map(|(i, c)| (format!("{at}/{i}"), c))
                .collect(),
            _ => return,
        };
        for (p, c) in kids {
            nested_pointers(c, &p, depth - 1, out);
            out.push(p);
        }
    }

    /// 删掉指针所指的值（对象删键、数组删元素）。
    fn remove_at(v: &mut Value, ptr: &str) {
        let (parent, last) = ptr.rsplit_once('/').expect("指针");
        match v.pointer_mut(parent).expect("父节点") {
            Value::Object(m) => {
                m.shift_remove(last);
            }
            Value::Array(a) => {
                a.remove(last.parse::<usize>().expect("下标"));
            }
            _ => unreachable!("父节点是容器"),
        }
    }

    /// 对 `base` 的每个指针逐个删掉 / 换成 [`swaps`] 的值，交给 `check` 对拍。结构体位置（原值是对象）不喂数组（模块头
    /// 的唯一口径差：derive 在 `Content` / `&Value` 上会按位置读结构体，`ObjDe` 只收对象）。
    fn each_path_edit(base: &Value, paths: &[String], check: impl Fn(&Value, &str)) {
        for ptr in paths {
            let mut v = base.clone();
            remove_at(&mut v, ptr);
            check(&v, &format!("删 {ptr}"));
            let was_object = base.pointer(ptr).is_some_and(Value::is_object);
            for swap in swaps() {
                if swap.is_array() && was_object {
                    continue;
                }
                let mut v = base.clone();
                *v.pointer_mut(ptr).expect("路径") = swap.clone();
                check(&v, &format!("{ptr} = {swap}"));
            }
        }
    }

    /// NEW-size2-01：嵌套层逐路径对拍——行里每个顶层键之下 3 层（行下第 2–4 层）的每个值逐个删掉 / 换值，手写与 derive
    /// （经 `ObjDe`，改前的生产路径：嵌套类型走 `Content`）同成败、同值、同报错。
    #[test]
    fn match_page_row_nested_paths_decode_like_the_derive() {
        let row = deep_row();
        let decoded = match_page_row(&row).expect("嵌套样例解得出");
        assert_eq!(
            decoded.record.my_played.as_ref().map(|p| p[0].count),
            Some(2)
        );
        assert_eq!(
            decoded.record.rank.as_ref().and_then(|r| r.legend),
            Some(300)
        );
        same_row(&row, "嵌套样例原样");
        let mut paths = Vec::new();
        for (key, value) in row.as_object().expect("对象") {
            nested_pointers(value, &format!("/{key}"), 3, &mut paths);
        }
        assert!(
            paths.iter().any(|p| p == "/mulligan/initial/0/cardId"),
            "最深到行下第 4 层"
        );
        each_path_edit(&row, &paths, same_row);
    }

    /// NEW-size2-02：`MatchPageReply` 手写解与 serde_json 自己的 `&Value` 后端（derive 直接吃 `&Value`）直接对拍——顶层三键
    /// 与两行里行下 4 层的每个值逐个删掉 / 换值：成功时值逐值相等、失败时两边都失败（报错措辞已与 `ObjDe` 逐字对拍）。
    #[test]
    fn match_page_reply_matches_the_serde_json_value_backend() {
        let reply = json!({ "total": 2, "records": [full_row(), deep_row()], "archived": 1 });
        let check = |v: &Value, what: &str| {
            let ours = match_page_reply(v).ok();
            let theirs = MatchPageReply::deserialize(v).ok();
            assert_eq!(ours, theirs, "{what}");
        };
        assert!(match_page_reply(&reply).is_ok(), "两行样例解得出");
        check(&reply, "原样");
        let mut paths = vec!["/total".to_owned(), "/archived".to_owned()];
        nested_pointers(&reply["records"], "/records", 5, &mut paths);
        paths.push("/records".to_owned());
        each_path_edit(&reply, &paths, check);
        check(&json!({ "total": 0, "records": [] }), "空页");
    }

    #[test]
    fn match_page_reply_decodes_like_the_derive() {
        let row = full_row();
        let reply = json!({ "total": 2, "records": [row.clone(), row], "archived": 1 });
        same_reply(&reply, "原样");
        assert_eq!(match_page_reply(&reply).expect("解得出").records.len(), 2);
        for key in ["total", "records", "archived"] {
            let mut v = reply.clone();
            v.as_object_mut().expect("对象").shift_remove(key);
            same_reply(&v, &format!("删 {key}"));
            for swap in swaps() {
                let mut v = reply.clone();
                v[key] = swap.clone();
                same_reply(&v, &format!("{key} = {swap}"));
            }
        }
        let mut v = reply.clone();
        v["records"][1]["ts"] = json!("x");
        same_reply(&v, "第二行出错");
        same_reply(&json!({ "total": 0, "records": [] }), "空页");
        // 「数据或失败信封」层：与泛型版逐例同（失败信封 / 都不是）
        for v in [
            reply,
            json!({ "ok": false, "error": "forbidden" }),
            json!({ "total": 1 }),
            Value::Null,
        ] {
            let ours = ipc_reply_from_tree_with(&v, match_page_reply);
            let theirs = ipc_reply_from_tree::<MatchPageReply>(&v);
            assert_eq!(ours, theirs, "{v}");
        }
    }
}
