use serde_json::json;

use super::*;

/// 失败信封与数据形状各自原样写出（untagged）；读回时数据形状不被误读成信封，反之亦然。
#[test]
fn ipc_reply_is_wire_transparent() {
    let failed: IpcReply<DeckStatsReply> = IpcReply::failed(IpcErrorCode::Forbidden);
    assert_eq!(
        serde_json::to_value(&failed).expect("序列化"),
        json!({ "ok": false, "error": "forbidden" })
    );
    let stats = DeckStats {
        scope: "active".into(),
        active_limit: 2000,
        list_key: "k".into(),
        w: 1,
        l: 0,
        tied: 0,
        total: 1,
        rate: 100,
        by_opp: IndexMap::new(),
        by_name_count: 0,
        by_opp_rows: None,
        rate_tone: crate::types::WrTone::High,
    };
    let ok: IpcReply<DeckStatsReply> = IpcReply::Data(DeckStatsReply::of(stats));
    let v = serde_json::to_value(&ok).expect("序列化");
    assert_eq!(v["ok"], json!(true));
    assert_eq!(v["error"], serde_json::Value::Null, "error 恒写出 null");
    assert_eq!(v["stats"]["activeLimit"], json!(2000));
    let back: IpcReply<DeckStatsReply> = serde_json::from_value(v).expect("读回");
    assert_eq!(back, ok);
    let back_failed: IpcReply<DeckStatsReply> =
        serde_json::from_value(json!({ "ok": false, "error": "badData" })).expect("读回");
    assert_eq!(back_failed, IpcReply::failed(IpcErrorCode::BadData));
}

/// 改造前的 derive 版（`#[serde(untagged)]`），作手写 `impl Deserialize` 的对照；同名，错误文案才可逐字比。
mod derived {
    use serde::Deserialize;

    #[derive(Debug, PartialEq, Deserialize)]
    #[serde(untagged)]
    pub(super) enum IpcReply<T> {
        Data(T),
        Failed(crate::ipc::IpcResult),
    }
}

/// 同一段 JSON 经 `from_str` 与 `from_value` 两个入口，手写版与 derive 版逐例同果（含都不匹配时的错误文本）。
fn assert_same_as_derived<T>(input: &str)
where
    T: serde::de::DeserializeOwned + PartialEq + std::fmt::Debug,
{
    type Outcome<T> = Result<IpcReply<T>, String>;
    fn ours<T>(r: Result<IpcReply<T>, serde_json::Error>) -> Outcome<T> {
        r.map_err(|e| e.to_string())
    }
    fn theirs<T>(r: Result<derived::IpcReply<T>, serde_json::Error>) -> Outcome<T> {
        r.map(|d| match d {
            derived::IpcReply::Data(t) => IpcReply::Data(t),
            derived::IpcReply::Failed(f) => IpcReply::Failed(f),
        })
        .map_err(|e| e.to_string())
    }
    assert_eq!(
        ours(serde_json::from_str::<IpcReply<T>>(input)),
        theirs(serde_json::from_str::<derived::IpcReply<T>>(input)),
        "from_str：{input}"
    );
    let value: serde_json::Value = serde_json::from_str(input).expect("用例是合法 JSON");
    assert_eq!(
        ours(serde_json::from_value::<IpcReply<T>>(value.clone())),
        theirs(serde_json::from_value::<derived::IpcReply<T>>(value)),
        "from_value：{input}"
    );
}

/// `IpcReply` 手写的 untagged 反序列化对各类 `T`（结构体 / `()` / `Option` / 数组 /
/// 数值 / `Value`）对数据形状、失败信封、`{ ok: true }` 信封与各种不匹配输入的结果与改造前相同。
#[test]
fn ipc_reply_deserialize_matches_derived_untagged() {
    let stats = DeckStats {
        scope: "active".into(),
        active_limit: 2000,
        list_key: "k".into(),
        w: 3,
        l: 1,
        tied: 0,
        total: 4,
        rate: 75,
        by_opp: IndexMap::new(),
        by_name_count: 0,
        by_opp_rows: None,
        rate_tone: crate::types::WrTone::Mid,
    };
    let data = serde_json::to_string(&IpcReply::Data(DeckStatsReply::of(stats))).expect("序列化");
    let common = [
        r#"{"ok":false,"error":"forbidden"}"#,
        r#"{"ok":true,"error":null}"#,
        r#"{"ok":false}"#,
        r#"{"error":"x"}"#,
        "{}",
        "null",
        "[]",
        "[1,2]",
        "42",
        "1.5",
        r#""text""#,
        "true",
    ];
    for input in std::iter::once(data.as_str()).chain(common) {
        assert_same_as_derived::<DeckStatsReply>(input);
        assert_same_as_derived::<()>(input);
        assert_same_as_derived::<Option<String>>(input);
        assert_same_as_derived::<Vec<i64>>(input);
        assert_same_as_derived::<f64>(input);
        assert_same_as_derived::<i64>(input);
        assert_same_as_derived::<serde_json::Value>(input);
    }
    // 都不匹配：报 untagged 的原文案（与 derive 版逐字相同，上面已逐例比过；这里钉住文本本身）
    let err = serde_json::from_str::<IpcReply<DeckStatsReply>>("42")
        .expect_err("数字既不是数据也不是信封");
    assert_eq!(
        err.to_string(),
        "data did not match any variant of untagged enum IpcReply"
    );
}

/// 刷新三种成功形状与失败信封的线上字节（与改造前 `json!` 手拼同键）。
#[test]
fn archetype_refresh_replies_serialize_like_the_hand_built_json() {
    assert_eq!(
        serde_json::to_value(ArchetypeRefreshReply::Applied(ArchetypeRefreshApplied {
            ok: true,
            added: 2,
            count: 31,
        }))
        .expect("序列化"),
        json!({ "ok": true, "added": 2, "count": 31 })
    );
    assert_eq!(
        serde_json::to_value(ArchetypeRefreshReply::Reverted(ArchetypeRefreshReverted {
            ok: true,
            origin: ArchetypeOrigin::Bundled,
        }))
        .expect("序列化"),
        json!({ "ok": true, "origin": "bundled" })
    );
    let failed = ArchetypeRefreshReply::failed(IpcErrorCode::CloudDisabled);
    assert!(!failed.is_ok());
    assert_eq!(
        serde_json::to_value(&failed).expect("序列化"),
        json!({ "ok": false, "error": "cloudDisabled" })
    );
}

/// `droppedOverlap` 由「空 Vec 不写出」改为 `Option`：旧草稿文件（有 / 无该键）都能读回，写出口径不变。
#[test]
fn draft_addition_dropped_overlap_stays_wire_compatible() {
    let with = json!({
        "id": "a", "cloudId": 1, "klass": "MAGE", "name": "n",
        "coreCards": [{ "id": "C1", "perGame": 1.0 }], "totalGames": 10.0,
        "droppedOverlap": ["D1"]
    });
    let a: DraftAddition = serde_json::from_value(with.clone()).expect("读回");
    assert_eq!(a.dropped_overlap, Some(vec!["D1".to_string()]));
    assert_eq!(serde_json::to_value(&a).expect("序列化"), with);
    let without = json!({
        "id": "a", "cloudId": 1, "klass": "MAGE", "name": "n",
        "coreCards": [], "totalGames": 10.0
    });
    let b: DraftAddition = serde_json::from_value(without.clone()).expect("读回");
    assert_eq!(b.dropped_overlap, None);
    assert_eq!(serde_json::to_value(&b).expect("序列化"), without);
}
