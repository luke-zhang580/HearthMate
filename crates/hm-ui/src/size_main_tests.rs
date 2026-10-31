//! r15-size-main（主窗包瘦身）的对拍与源码锁（原生单测）。
//!
//! 主窗包 gz 超上限（1 052 935 > 1 050 000，@11afadb4）；本包只换写法、不改行为，每项都在这里与旧写法逐例对拍：
//!
//! 1. 「数据或失败信封」回包（`IpcReply<T>`）一律在回包树上按变体试（`bridge::cmd_reply` / `decode_ipc_reply`），不再交给
//!    `cmd` / `decode_reply` / 状态页 `call`——那一路经 `IpcReply` 手写的 `Deserialize`，先把回包树深拷贝成新 `Value`，再用
//!    serde_json `&Value` 后端解 `T`，给每个 `T` 连同 `IpcResult` / `UiText` 整套多编一份解码（同悬浮层 r15 s3-size）。
//! 2. 状态页「重新检测」从 `get-state` 快照里取行改在树上解（`ObjDe`），不再 `serde_json::from_value(row.clone())`。
//! 3. 两处 `String` 排序与竞技场高胜场排序改手写稳定插入排序，省掉各自一份 driftsort。

use hm_contract::ipc::{
    AboutInfo, BackupDataReply, ClearMatchesReply, IpcReply, RecheckLogConfigReply,
    RotateHttpOverlayTokenReply, SetUiModeReply, SkinImportReply, SkinPickImageReply,
    SkinPresetListReply, SkinPresetRenameReply, SkinPresetSelectionReply,
};
use hm_contract::prev_settings::RestorePrevSettingsReply;
use hm_contract::settings_ui::SettingsUiSchema;
use hm_contract::types::StatusPageRowVM;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::value_de::{parity, ObjDe};

/* ───────────────────────── 1. IpcReply 回包改在树上解 ───────────────────────── */

/// 树上解（本包改后的路径）与 `IpcReply` 手写 `Deserialize`（改前经 `cmd` / `decode_reply` 的路径）同成败、同变体、
/// 报错文本逐字相同。
fn same_reply<T>(tree: &Value, data: fn(&Value) -> Result<T, serde_json::Error>)
where
    T: DeserializeOwned + PartialEq + std::fmt::Debug,
{
    let ours = crate::bridge::ipc_reply_from_tree_with(tree, data).map_err(str::to_owned);
    let theirs = IpcReply::<T>::deserialize(tree).map_err(|e| e.to_string());
    assert_eq!(ours, theirs, "{tree} as {}", std::any::type_name::<T>());
}

/// 一个回包类型的全套输入：通用形状（失败信封各式、空对象、标量、`null`）+ 该类型默认值序列化出的真实形状，以及真实
/// 形状逐键删掉 / 换成错类型的值。不喂数组：宿主序列化结构体恒为对象，`ObjDe`「结构体只收对象」是两条路已知且唯一的
/// 口径差（`value_de` 模块文档；`()` / `Option` / 数组类型的数组输入由 `bridge` 单测 `ipc_reply_from_tree_matches_the_contract_impl` 覆盖）。
fn check_reply<T>(real: Option<Value>)
where
    T: DeserializeOwned + PartialEq + std::fmt::Debug,
{
    check_reply_with(real, |v| T::deserialize(ObjDe(v)));
}

fn check_reply_with<T>(real: Option<Value>, data: fn(&Value) -> Result<T, serde_json::Error>)
where
    T: DeserializeOwned + PartialEq + std::fmt::Debug,
{
    for input in [
        r#"{"ok":true,"format":1}"#,
        r#"{"ok":false,"error":"forbidden"}"#,
        r#"{"ok":false,"error":"invalid","reason":{"key":"err.kind.other"}}"#,
        r#"{"ok":false,"error":"x","reason":"raw text"}"#,
        r#"{"ok":true,"error":null}"#,
        r#"{"ok":false}"#,
        r#"{"error":"x"}"#,
        "{}",
        "null",
        "42",
        "1.5",
        r#""text""#,
        "true",
    ] {
        let tree: Value = serde_json::from_str(input).expect("合法 JSON");
        same_reply(&tree, data);
    }
    let Some(mut real) = real else {
        return;
    };
    same_reply(&real, data);
    let keys: Vec<String> = real
        .as_object()
        .map(|m| m.keys().cloned().collect())
        .unwrap_or_default();
    for key in keys {
        let Some(old) = real.as_object_mut().and_then(|m| m.remove(&key)) else {
            continue;
        };
        same_reply(&real, data);
        // 不换成数组：结构体字段换成 `[]` 时 `&Value` 后端会按位置读（全字段有缺省即成功），属已知口径差（见上）
        for wrong in [json!(null), json!(42), json!("x"), json!(-1.5), json!({})] {
            if let Some(m) = real.as_object_mut() {
                m.insert(key.clone(), wrong);
            }
            same_reply(&real, data);
        }
        if let Some(m) = real.as_object_mut() {
            m.insert(key, old);
        }
    }
}

fn real_of<T: Default + Serialize>() -> Option<Value> {
    Some(serde_json::to_value(T::default()).expect("默认值可序列化"))
}

/// 主窗改走树上解码的回包类型逐个对拍（`settings/actions.rs` 五处、`settings/mod.rs` 设置页行表、皮肤五处、
/// 状态页 `get-http-overlay-url` / `get-about-info` / `refresh-cards` / `recheck-log-config` / `set-ui-mode`、
/// 分析缓存 `get-deck-stats` / `analyze-deck`）。
#[test]
fn main_ipc_replies_decode_on_the_tree_like_the_contract_impl() {
    check_reply::<ClearMatchesReply>(real_of::<ClearMatchesReply>());
    check_reply_with(
        real_of::<hm_contract::ipc::MatchPageReply>(),
        crate::tree_de::match_page,
    );
    check_reply_with(
        real_of::<hm_contract::ipc::MatchDetailReply>(),
        crate::tree_de::match_detail,
    );
    check_reply_with(
        Some(
            serde_json::to_value(hm_contract::ipc::MatchReplayReply::of(Default::default()))
                .unwrap(),
        ),
        crate::tree_de::match_replay,
    );
    check_reply_with(
        real_of::<hm_contract::ipc::ArchetypeMatrix>(),
        crate::tree_de::archetype_matrix,
    );
    check_reply_with(
        real_of::<hm_contract::ipc::ArchiveSummaryReply>(),
        crate::tree_de::archive_summary,
    );
    check_reply_with(
        real_of::<crate::app::MainMatchSummary>(),
        crate::tree_de::match_summary,
    );
    check_reply::<BackupDataReply>(real_of::<BackupDataReply>());
    check_reply_with(
        real_of::<RestorePrevSettingsReply>(),
        crate::tree_de::restore_settings,
    );
    check_reply::<RotateHttpOverlayTokenReply>(real_of::<RotateHttpOverlayTokenReply>());
    check_reply::<SkinPickImageReply>(real_of::<SkinPickImageReply>());
    check_reply_with(
        real_of::<SettingsUiSchema>(),
        crate::tree_de::settings_schema,
    );
    check_reply_with(
        real_of::<hm_contract::ipc::SkinDraftReply>(),
        crate::tree_de::skin_draft,
    );
    check_reply_with(
        real_of::<SkinPresetListReply>(),
        crate::tree_de::skin_presets,
    );
    check_reply_with(
        real_of::<SkinPresetSelectionReply>(),
        crate::tree_de::skin_selection,
    );
    check_reply_with(real_of::<SkinImportReply>(), crate::tree_de::skin_import);
    check_reply_with(
        real_of::<SkinPresetRenameReply>(),
        crate::tree_de::skin_rename,
    );
    check_reply_with(real_of::<AboutInfo>(), crate::tree_de::about_info);
    check_reply_with(
        Some(
            serde_json::to_value(hm_contract::ipc::MetaDecksReply::of(Default::default())).unwrap(),
        ),
        crate::tree_de::meta_decks,
    );
    check_reply::<SetUiModeReply>(real_of::<SetUiModeReply>());
    check_reply::<RecheckLogConfigReply>(real_of::<RecheckLogConfigReply>());
    check_reply::<Option<String>>(Some(json!("http://127.0.0.1:17321/overlay?token=t")));
    check_reply::<()>(None);
    check_reply_with(
        real_of::<crate::app::MainDeckStatsBatchReply>(),
        crate::tree_de::deck_stats_batch,
    );
    check_reply_with(
        real_of::<crate::app::MainDeckAnalysis>(),
        crate::tree_de::deck_analysis,
    );

    // 复用这条回包对拍，覆盖 schema 全部控件及嵌套子树；不让默认空 rows 掩盖旧解码回流。
    let button = json!({"id":"browse","labelKey":"browse","icon":"i-folder","variant":"ghost"});
    let mut schema = json!({
        "groups":[{"group":"appearance","labelKey":"appearance","icon":"i-palette"}],
        "rows":[{
            "id":"set-x","key":"x","group":"appearance","labelKey":"label","labelId":"l",
            "hintKey":"hint","hintId":"h","hintClass":"hint","hintTipKey":"tip","col":true,
            "deps":["dep-x"],"tag":"div","newIn":"1.0","badgeKey":"badge","keywordsKey":"words",
            "control":{"kind":"switch"},"mode":"both","normalLabelKey":"normal",
            "normalWhen":"expertActive","labelText":{"key":"label","fallback":"Label"},
            "hintText":{"key":"hint","fallback":"Hint"},"enabledWhen":"updateSourceConfigured",
            "hintHiddenWhen":"expertActive",
            "before":[{"kind":"sectionTitle","labelKey":"section"},{"kind":"note","tone":"warn","labelKey":"note"}],
            "after":[{"kind":"hint","labelKey":"hint"}]
        }],
        "depRules":[{"id":"dep-x","key":"x","equals":"yes"}],
        "normalOrder":["set-x"],"replaysBytes":18446744073709551615_u64,"unknown":{"keptOut":true}
    });
    check_reply_with(Some(schema.clone()), crate::tree_de::settings_schema);
    for control in [
        json!({"kind":"switch","ignored":7}),
        json!({"kind":"range","min":0.1,"max":1,"step":0.05,"unit":"px"}),
        json!({"kind":"number","min":1,"max":65535,"step":1,"defaultValue":9666}),
        json!({"kind":"select","options":[{"value":"a","labelKey":"a"}]}),
        json!({"kind":"text","placeholder":"path","autocompleteOff":true,"browse":button}),
        json!({"kind":"lang","options":[{"value":"zh-CN","label":"简体中文"}]}),
        json!({"kind":"seg","options":[{"value":"b","labelKey":"b"}]}),
        json!({"kind":"color","resetId":"reset","resetColor":"#fff","resetAriaKey":"reset","hexId":"hex","dots":[{"color":"#f00","ariaKey":"red"}]}),
        json!({"kind":"image","pick":button,"thumbId":"thumb","remove":button}),
        json!({"kind":"secret","eyeId":"eye","eyeAriaKey":"eye","autocompleteOff":false}),
        json!({"kind":"hotkey","clearId":"clear","clearLabelKey":"clear","placeholderKey":"hotkey"}),
        json!({"kind":"uiMode"}),
        json!({"kind":"actions","buttons":[button]}),
        json!({"kind":"detailLevel","keys":["x"],"levels":[{"value":"lite","labelKey":"lite","on":["x"]}]}),
        json!({"kind":"expertActive","summaryKey":"summary","view":button,"entries":[{"key":"x","factory":false,"anchor":"set-x"}]}),
    ] {
        schema["rows"][0]["control"] = control;
        assert!(crate::tree_de::settings_schema(&schema).is_ok(), "{schema}");
        same_reply(&schema, crate::tree_de::settings_schema);
        // 缺省/null、必填与嵌套值类型：包括所有仅在某一控件中出现的对象。
        for path in [
            "/rows/0",
            "/rows/0/control",
            "/rows/0/control/options/0",
            "/rows/0/control/browse",
            "/rows/0/control/dots/0",
            "/rows/0/control/pick",
            "/rows/0/control/remove",
            "/rows/0/control/buttons/0",
            "/rows/0/control/levels/0",
            "/rows/0/control/view",
            "/rows/0/control/entries/0",
            "/rows/0/labelText",
            "/rows/0/hintText",
            "/rows/0/before/0",
            "/rows/0/before/1",
            "/rows/0/after/0",
            "/groups/0",
            "/depRules/0",
        ] {
            let Some(object) = schema.pointer(path).and_then(Value::as_object) else {
                continue;
            };
            let keys: Vec<_> = object.keys().cloned().collect();
            for key in keys {
                let old = schema
                    .pointer_mut(path)
                    .and_then(Value::as_object_mut)
                    .expect("对象")
                    .remove(&key)
                    .expect("键");
                same_reply(&schema, crate::tree_de::settings_schema);
                for wrong in [
                    Value::Null,
                    json!(42),
                    json!("unknown"),
                    json!({}),
                    json!([]),
                ] {
                    schema
                        .pointer_mut(path)
                        .and_then(Value::as_object_mut)
                        .expect("对象")
                        .insert(key.clone(), wrong);
                    same_reply(&schema, crate::tree_de::settings_schema);
                }
                schema
                    .pointer_mut(path)
                    .and_then(Value::as_object_mut)
                    .expect("对象")
                    .insert(key, old);
            }
        }
    }
}

/// `<` 之后到配对的 `>` 之前（turbofish 的类型实参）。
fn turbofish(after_lt: &str) -> &str {
    let mut depth = 1usize;
    for (i, c) in after_lt.char_indices() {
        match c {
            '<' => depth += 1,
            '>' => {
                depth -= 1;
                if depth == 0 {
                    return &after_lt[..i];
                }
            }
            _ => {}
        }
    }
    after_lt
}

#[test]
fn turbofish_takes_the_balanced_type_arguments() {
    assert_eq!(
        turbofish("Value, IpcReply<Option<String>>>(x)"),
        "Value, IpcReply<Option<String>>"
    );
    assert_eq!(turbofish("IpcApplied>(SET_SETTING"), "IpcApplied");
    assert_eq!(turbofish("_, Vec<i64>>(\"a\")"), "_, Vec<i64>");
}

/* ───────────────────────── 2. 状态页快照行改在树上解 ───────────────────────── */

/// 状态页 `snapshot_row`：共用 `tree_de::status_row` 与改前的
/// `serde_json::from_value(row.clone()).ok()` 逐例同解——样例快照的每一行原样、逐键删掉、逐键换成错类型的值。
/// 调用方只取 `.ok()`，所以比 `Option`（成功时值相同、失败时同为 `None`）。
#[test]
fn snapshot_rows_decode_on_the_tree_like_from_value() {
    fn same(row: &Value) {
        let ours = crate::tree_de::status_row(row).ok();
        let theirs = serde_json::from_value::<StatusPageRowVM>(row.clone()).ok();
        assert_eq!(ours, theirs, "{row}");
    }
    let sample = parity::sample();
    let rows = sample["status"]["page"]["rows"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    assert!(!rows.is_empty(), "样例快照里有状态页行");
    for mut row in rows {
        same(&row);
        assert!(
            crate::tree_de::status_row(&row).is_ok(),
            "样例行解得出：{row}"
        );
        let keys: Vec<String> = row
            .as_object()
            .map(|m| m.keys().cloned().collect())
            .unwrap_or_default();
        for key in keys {
            let Some(old) = row.as_object_mut().and_then(|m| m.remove(&key)) else {
                continue;
            };
            same(&row);
            // 不换成数组（结构体按位置读是已知口径差，见 `check_reply`）
            for wrong in [json!(null), json!(7), json!("x"), json!({}), json!(true)] {
                if let Some(m) = row.as_object_mut() {
                    m.insert(key.clone(), wrong);
                }
                same(&row);
            }
            if let Some(m) = row.as_object_mut() {
                m.insert(key, old);
            }
        }
    }
}

/* ───────────────────────── 3. 竞技场高胜场次排序 ───────────────────────── */

/// `pages::sort_pairs_by_key` 与改前的 `sort_by_key(|(rank, _)| *rank)` 逐项同排列（含同名次保序）：0～9 项的
/// 各种名次组合（升序、降序、全同、交错、负数、`i64` 两端），第二元记原下标以核稳定性。
#[test]
fn rank_sort_matches_stable_sort_by_key() {
    let mut cases: Vec<Vec<i64>> = vec![
        vec![],
        vec![1],
        vec![2, 1],
        vec![1, 1],
        vec![3, 1, 2, 1, 3, 2],
        vec![5, 4, 3, 2, 1, 0, -1, -2, -3],
        vec![7, 7, 7, 7, 7],
        vec![i64::MAX, i64::MIN, 0, i64::MAX, i64::MIN],
        vec![1, 2, 3, 4, 5, 6, 7, 8, 9],
        vec![2, 1, 2, 1, 2, 1, 2, 1],
    ];
    // 小范围名次的全部 4 项组合（0..3 的 81 种）
    for n in 0..81 {
        cases.push(vec![n % 3, n / 3 % 3, n / 9 % 3, n / 27 % 3]);
    }
    for ranks in cases {
        let pairs: Vec<(i64, usize)> = ranks.iter().copied().zip(0..).collect();
        let mut ours = pairs.clone();
        crate::pages::sort_pairs_by_key(&mut ours);
        let mut theirs = pairs;
        theirs.sort_by_key(|(rank, _)| *rank);
        assert_eq!(ours, theirs, "{ranks:?}");
    }
}

/* ───────────────────────── 4. 原型库刷新回包改在树上解 ───────────────────────── */

/// `bridge::archetype_refresh_from_tree` 与改前的路径（`bridge::cmd` → `decode_reply` →
/// `ArchetypeRefreshReply::deserialize(ObjDe(..))`，即 derive 的 untagged：`Content` 缓冲 + 逐变体试）同成败、同变体、
/// 报错文本逐字相同。
fn same_refresh(tree: &Value) {
    use hm_contract::ipc::ArchetypeRefreshReply;

    let ours = crate::bridge::archetype_refresh_from_tree(tree).map_err(str::to_owned);
    let theirs = ArchetypeRefreshReply::deserialize(ObjDe(tree)).map_err(|e| e.to_string());
    assert_eq!(ours, theirs, "{tree}");
}

/// 通用形状 + 四个变体的真实形状（报告取 `archetype_matrix` 单测的 TS 样例）原样、逐键删掉、逐键换错类型；报告再
/// 改几处嵌套值（切片 / 差异报告 / 新增 / 未收录里的字段）。不喂数组（结构体按位置读是已知口径差，见 `check_reply`）。
#[test]
fn archetype_refresh_replies_decode_on_the_tree_like_the_derive() {
    for input in [
        r#"{"ok":false,"error":"cloudDisabled"}"#,
        r#"{"ok":false,"error":"noDraft","reason":{"key":"err.kind.other"}}"#,
        r#"{"ok":true,"error":null}"#,
        r#"{"ok":false}"#,
        r#"{"error":"x"}"#,
        "{}",
        "null",
        "42",
        r#""text""#,
        "true",
    ] {
        let tree: Value = serde_json::from_str(input).expect("合法 JSON");
        same_refresh(&tree);
    }
    let report = json!({
        "ok": true, "draftId": "0123abcd0123abcd", "generatedAt": 1, "source": "Firestone",
        "slice": { "format": "standard", "rank": "legend-diamond", "time": "last-patch" },
        "basePatch": "36.6", "upstreamPatch": "36.8", "localCount": 28, "cloudCount": 24,
        "report": {
            "likelyStale": [{ "id": "mage-old", "nameEn": "Old Mage" }],
            "missingLocally": [], "unknownCoreCards": []
        },
        "additions": [{
            "id": "face-hunter-cloud2", "cloudId": 2, "klass": "HUNTER", "name": "Face Hunter",
            "coreCards": [{ "id": "H1", "name": "猎1", "perGame": 1.8 }, { "id": "H2", "perGame": 1.2 }],
            "totalGames": 799.6
        }],
        "skipped": [{ "cloudId": 3, "name": "mixed", "totalGames": 10.0, "reason": "class" }],
        "detailFailures": [7]
    });
    let shapes = [
        report.clone(),
        json!({ "ok": true, "added": 2, "count": 31 }),
        json!({ "ok": true, "origin": "bundled" }),
        json!({ "ok": false, "error": "stale" }),
    ];
    for mut shape in shapes {
        same_refresh(&shape);
        assert!(
            crate::bridge::archetype_refresh_from_tree(&shape).is_ok(),
            "真实形状解得出：{shape}"
        );
        let keys: Vec<String> = shape
            .as_object()
            .map(|m| m.keys().cloned().collect())
            .unwrap_or_default();
        for key in keys {
            let Some(old) = shape.as_object_mut().and_then(|m| m.remove(&key)) else {
                continue;
            };
            same_refresh(&shape);
            for wrong in [
                json!(null),
                json!(5),
                json!("x"),
                json!(2.5),
                json!({}),
                json!(false),
            ] {
                if let Some(m) = shape.as_object_mut() {
                    m.insert(key.clone(), wrong);
                }
                same_refresh(&shape);
            }
            if let Some(m) = shape.as_object_mut() {
                m.insert(key, old);
            }
        }
    }
    // 报告里的嵌套值
    for (pointer, wrong) in [
        ("/slice/format", json!(1)),
        ("/slice/rank", json!(null)),
        ("/report/likelyStale/0/id", json!(3)),
        ("/report/likelyStale/0/nameEn", json!(null)),
        ("/additions/0/cloudId", json!("2")),
        ("/additions/0/coreCards/1/perGame", json!("1.2")),
        ("/additions/0/totalGames", json!(800)),
        ("/skipped/0/reason", json!("nope")),
        ("/skipped/0/reason", json!({ "class": null })),
        ("/skipped/0/totalGames", json!(null)),
        ("/detailFailures/0", json!(1.5)),
    ] {
        let mut tree = report.clone();
        if let Some(slot) = tree.pointer_mut(pointer) {
            *slot = wrong;
        }
        same_refresh(&tree);
    }
}
