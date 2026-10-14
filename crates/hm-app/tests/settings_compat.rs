//! settings.json 的 **TS 兼容性对拍**。
//!
//! 夹具 `fixtures/ts-default-settings.json` 是**真的从 TS 侧跑出来的**，不是手抄：
//!
//! ```sh
//! ./node_modules/.bin/tsc archive/electron-ts:src/main/settings.ts --outDir /tmp/tsout \
//!   --module commonjs --target es2022 --moduleResolution node \
//!   --esModuleInterop --skipLibCheck --resolveJsonModule
//! node -e "process.stdout.write(JSON.stringify(require('/tmp/tsout/main/settings.js').defaultSettings('en-US'), null, 2))" \
//!   > crates/hm-app/tests/fixtures/ts-default-settings.json
//! ```
//!
//! 2026-09-22 起 TS 主进程已归档到分支 `archive/electron-ts`，上面这条生成命令只能在该分支上跑；
//! 本夹具自此是**冻结参照**：新增设置键时按 TS 语义手工追加（WP-2 的两个悬浮层标记键即如此），
//! 删除设置键时同样手工删（D-5 删 `showBgSim`，98 → 97 键；r15 U1 删悬浮层引擎试用键，105 → 104 键）。
//!
//! 它锁住三件事：
//!
//! 1. **字段集合**：`hm_core::types::AppSettings` 与 TS `AppSettings` 一键不差（105 键；D-5 删 showBgSim、WP-4C 追加置顶三键、WP-4F 加 `cnCardsFallback`、r15 U3 加 `trayResident`、r15 R14 加 `clipboardNotify`、r15 UI2 加隐藏键 `mainWinBounds`、2026-10-11 加 `backupQuotaGb`；r14 加、r15 U1 删隐藏键 `overlayEngine`）；
//! 2. **出厂值**：每一项与 `defaultSettings('en-US')` 逐值相同——`uiMode:'normal'`、
//!    `minimizeToTray:true`（2026-09-19 裁决）、`counterModes` 58 项全 auto 这些口径
//!    一旦漂移，全新安装的用户拿到的就不是产品定下的那套；
//! 3. **读老文件不丢键**：v1 形态的 settings.json（没有 `settingsVersion`）读完之后，
//!    用户写过的值原样保留、迁移副作用生效、新键补默认值，总键数仍是 105。
//!
//! 另锁退役键：r14 起每次落盘都写过的 `overlayEngine`（WASM 悬浮层试用开关），r15 读到时静默丢弃、不再写回。

use std::collections::BTreeSet;

use hm_app::settings::{
    default_settings_map, sanitize_stored_settings, FileSecretStore, SettingsStore,
    CURRENT_SETTINGS_VERSION,
};
use serde_json::{Map, Value};

/// TS 侧 `defaultSettings('en-US')` 的产物。
fn ts_defaults() -> Map<String, Value> {
    let text = include_str!("fixtures/ts-default-settings.json");
    match serde_json::from_str(text).expect("夹具不是合法 JSON") {
        Value::Object(m) => m,
        other => panic!("夹具顶层不是对象：{other}"),
    }
}

/// 递归比较，数字按 f64 + 1e-12 容差（规格 §2.1：金标比对时 `1` 与 `1.0` 视为相等）。
///
/// 必须递归：`overlayPosDeck` 这类嵌套对象在 TS 侧是 `{"x":-1}`（整数字面量），
/// Rust 侧是 `{"x":-1.0}`（`f64` 字段）——`serde_json::Value` 的 `==` 会把这两个判为不等。
fn value_eq(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(_), Value::Number(_)) => match (a.as_f64(), b.as_f64()) {
            (Some(x), Some(y)) => (x - y).abs() < 1e-12,
            _ => a == b,
        },
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len()
                && x.iter()
                    .all(|(k, v)| y.get(k).is_some_and(|w| value_eq(v, w)))
        }
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(v, w)| value_eq(v, w))
        }
        _ => a == b,
    }
}

#[test]
fn field_set_matches_ts_default_settings() {
    let ts = ts_defaults();
    let rs = default_settings_map();
    let ts_keys: BTreeSet<&String> = ts.keys().collect();
    let rs_keys: BTreeSet<&String> = rs.keys().collect();
    let only_ts: Vec<_> = ts_keys.difference(&rs_keys).collect();
    let only_rs: Vec<_> = rs_keys.difference(&ts_keys).collect();
    assert!(
        only_ts.is_empty(),
        "Rust 的 AppSettings 缺这些键（老用户的值会丢）：{only_ts:?}"
    );
    assert!(
        only_rs.is_empty(),
        "Rust 的 AppSettings 多出这些键（TS 侧不认识）：{only_rs:?}"
    );
    assert_eq!(
        ts.len(),
        105,
        "出厂键数变了，夹具要同步（WP-4C 追加置顶三键、WP-4F 加 cnCardsFallback、r15 U3 加 trayResident、r15 R14 加 clipboardNotify、r15 UI2 加 mainWinBounds、2026-10-11 加 backupQuotaGb；r14 加、r15 删 overlayEngine）"
    );
}

#[test]
fn factory_values_match_ts_default_settings() {
    let ts = ts_defaults();
    let rs = default_settings_map();
    let mut diffs = Vec::new();
    for (k, want) in &ts {
        // lang 由 OS locale 决定（TS 传 'en-US'，Rust 的 Default 取 zh-CN），
        // 真实值由 app::boot 按系统 locale 覆盖，不参与对拍
        if k == "lang" {
            continue;
        }
        let got = rs.get(k).unwrap_or(&Value::Null);
        if !value_eq(want, got) {
            diffs.push(format!("{k}: TS={want} Rust={got}"));
        }
    }
    assert!(
        diffs.is_empty(),
        "出厂值与 TS 不一致：\n  {}",
        diffs.join("\n  ")
    );
    // 几条产品口径单独点名，改动时用例会指着名字红
    assert_eq!(
        rs["uiMode"],
        Value::from("normal"),
        "全新安装必须是普通模式"
    );
    assert_eq!(
        rs["minimizeToTray"],
        Value::from(true),
        "2026-09-19 裁决：关窗最小化到托盘缺省为 true"
    );
    assert_eq!(rs["showCounters"], Value::from(false));
    assert_eq!(rs["showEffects"], Value::from(false));
    assert_eq!(rs["showPlayOrder"], Value::from(false));
    assert_eq!(rs["showDiscover"], Value::from(false));
    assert_eq!(
        rs["counterModes"].as_object().expect("对象").len(),
        58,
        "机制计数器 58 项（B2-21 追加 herald / kindred / rafaam，F1-01 追加 cthunAbilities）"
    );
    assert!(
        rs["counterModes"]
            .as_object()
            .expect("对象")
            .values()
            .all(|v| v["mine"] == "auto" && v["opp"] == "auto"),
        "缺省全 auto"
    );
}

/// 落盘顺序 = `AppSettings` 的声明顺序 = TS `defaultSettings()` 的书写顺序。
///
/// 键顺序在 JSON 上没有语义，但「逐字节兼容」是迁移的硬约束：顺序一致才能让
/// 升级前后的 settings.json 做纯文本 diff（用户报问题时靠这个）。
#[test]
fn key_order_matches_ts() {
    let ts: Vec<String> = ts_defaults().keys().cloned().collect();
    let rs: Vec<String> = default_settings_map().keys().cloned().collect();
    assert_eq!(ts, rs, "落盘键顺序与 TS 不一致");
}

/// 净化器不该把 TS 出厂值里的任何一项判为非法。
#[test]
fn sanitizer_accepts_every_ts_factory_value() {
    let ts = ts_defaults();
    let clean = sanitize_stored_settings(&Value::Object(ts.clone()));
    let dropped: Vec<&String> = ts.keys().filter(|k| !clean.contains_key(*k)).collect();
    assert!(
        dropped.is_empty(),
        "这些出厂值过不了自己的校验器：{dropped:?}"
    );
}

/// 读**老格式**（v1，没有 `settingsVersion`）的真实 settings.json：一键不丢。
#[test]
fn reading_a_v1_settings_file_loses_nothing() {
    let dir = tempfile::tempdir().expect("临时目录");
    // 从 TS 出厂值造一份 v1 文件：去掉 v3 才引入的键，再改几项模拟老用户
    let mut old = ts_defaults();
    for k in [
        "settingsVersion",
        "onboardingDone",
        "onboardingStep",
        "uiMode",
        "prevSettingsSnapshot",
        "overlayHintsSeen",
        // WP-4C（F1-05）新增的置顶三键：老文件里没有
        "bgPinnedMinions",
        "bgPinnedRaces",
        "bgPinsRemember",
        // r15 U3 托盘常驻：老文件里没有（不升版本，靠缺省值迁移）
        "trayResident",
        // r15 R14 剪贴板通知开关：老文件里没有（不升版本，靠缺省值迁移）
        "clipboardNotify",
        // r15 UI2 主窗几何：老文件里没有（缺省 x/y=-1 = 居中）
        "mainWinBounds",
        // 2026-10-11 备份占用上限：老文件里没有（不升版本，靠缺省值 2 GB 迁移）
        "backupQuotaGb",
    ] {
        old.remove(k);
    }
    old.insert("lang".to_string(), Value::from("zh-CN"));
    old.insert("minimizeToTray".to_string(), Value::from(false));
    old.insert("overlayOpacity".to_string(), Value::from(0.7));
    old.insert(
        "hotkeyToggleOverlay".to_string(),
        Value::from("Control+Shift+O"),
    );
    old.insert("cloudStatsEnabled".to_string(), Value::from(false));
    old.insert("hsPath".to_string(), Value::from(r"D:\Games\Hearthstone"));
    let file = dir.path().join("settings.json");
    std::fs::write(
        &file,
        serde_json::to_string_pretty(&Value::Object(old)).expect("序列化"),
    )
    .expect("写夹具");

    let store = SettingsStore::load(
        file.clone(),
        Box::new(FileSecretStore::new(dir.path())),
        1_700_000_000_000,
    );
    assert!(!store.read_failed());

    // 1. 用户写过的值原样保留
    assert_eq!(store.text("lang"), "zh-CN");
    assert!(
        !store.flag("minimizeToTray"),
        "老用户的 false 不被新缺省覆盖"
    );
    assert_eq!(store.get("overlayOpacity"), Some(&Value::from(0.7)));
    assert_eq!(store.text("hotkeyToggleOverlay"), "Control+Shift+O");
    assert_eq!(store.text("hsPath"), r"D:\Games\Hearthstone");

    // 2. v1→v2→v3 的迁移副作用生效
    assert!(store.flag("cloudStatsEnabled"), "v1→v2 把云统计重置为 true");
    assert!(store.flag("memoryReaderEnabled"));
    assert!(store.flag("onboardingDone"), "v2→v3 标记引导已完成");
    assert_eq!(store.text("uiMode"), "expert", "老用户保持完整界面");
    assert_eq!(
        store.get("settingsVersion"),
        Some(&Value::from(CURRENT_SETTINGS_VERSION))
    );

    // WP-4C（R2）：老文件没有置顶三键 → 补默认（空表 / 只在本局有效）
    assert_eq!(
        store.get("bgPinnedMinions"),
        Some(&Value::Array(Vec::new()))
    );
    assert_eq!(store.get("bgPinnedRaces"), Some(&Value::Array(Vec::new())));
    assert!(!store.flag("bgPinsRemember"));

    // R2（WP-4F）：老文件没有 cnCardsFallback，补缺省 false（国服兜底默认关）
    assert_eq!(store.get("cnCardsFallback"), Some(&Value::from(false)));

    // r15 UI2：老文件没有 mainWinBounds，补缺省居中哨兵（主窗按工作区夹取后居中）
    assert!(
        value_eq(
            store
                .get("mainWinBounds")
                .expect("老文件缺 mainWinBounds 应补缺省"),
            &serde_json::json!({ "x": -1, "y": -1, "w": 1000, "h": 700 })
        ),
        "老文件缺 mainWinBounds 按出厂居中哨兵"
    );

    // 2026-10-11：老文件没有 backupQuotaGb，补缺省 2（GB）
    assert!(
        value_eq(
            store
                .get("backupQuotaGb")
                .expect("老文件缺 backupQuotaGb 应补缺省"),
            &serde_json::json!(2)
        ),
        "老文件缺 backupQuotaGb 按出厂 2 GB"
    );

    // r15 U3：老文件没有 trayResident，补缺省 true——托盘还在；老用户的 minimizeToTray=false 照留，关窗仍退出
    assert!(
        store.flag("trayResident"),
        "老文件缺 trayResident 按出厂值常驻"
    );

    // r15 R14：老文件没有 clipboardNotify，补缺省 true——识别到卡组码照旧通知（同一卡组码只发一次）
    assert!(
        store.flag("clipboardNotify"),
        "老文件缺 clipboardNotify 按出厂值开"
    );

    // 3. 一键不丢：内存里仍是 105 键，落盘体同样
    assert_eq!(store.raw().len(), 105);
    let on_disk: Value =
        serde_json::from_str(&std::fs::read_to_string(&file).expect("读回")).expect("合法 JSON");
    let on_disk = on_disk.as_object().expect("对象");
    assert_eq!(on_disk.len(), 105, "落盘体丢了键");
    let ts = ts_defaults();
    let missing: Vec<&String> = ts.keys().filter(|k| !on_disk.contains_key(*k)).collect();
    assert!(missing.is_empty(), "落盘体缺这些键：{missing:?}");
}

/// 未来版本的文件：不降版本、未知键原样写回。
#[test]
fn a_future_settings_file_survives_a_downgrade() {
    let dir = tempfile::tempdir().expect("临时目录");
    let mut future = ts_defaults();
    future.insert("settingsVersion".to_string(), Value::from(99));
    future.insert(
        "someV99Key".to_string(),
        serde_json::json!({ "nested": [1, 2, 3] }),
    );
    let file = dir.path().join("settings.json");
    std::fs::write(
        &file,
        serde_json::to_string(&Value::Object(future)).expect("序列化"),
    )
    .expect("写夹具");

    let mut store = SettingsStore::load(
        file.clone(),
        Box::new(FileSecretStore::new(dir.path())),
        1_700_000_000_000,
    );
    assert_eq!(store.get("settingsVersion"), Some(&Value::from(99)));
    // 触发一次落盘
    let mut patch = Map::new();
    patch.insert("overlayEnabled".to_string(), Value::from(false));
    store.set(&patch).expect("写盘");

    let on_disk: Value =
        serde_json::from_str(&std::fs::read_to_string(&file).expect("读回")).expect("合法 JSON");
    assert_eq!(on_disk["settingsVersion"], Value::from(99), "不得降版本");
    assert_eq!(
        on_disk["someV99Key"],
        serde_json::json!({ "nested": [1, 2, 3] }),
        "未来版本的未知键必须原样写回"
    );
    assert_eq!(on_disk["overlayEnabled"], Value::from(false));
}

/// r15（U1 一步到位）：WASM 悬浮层试用开关 `overlayEngine` 连同契约字段删除，悬浮层恒为 hm-ui。
///
/// r14 / r15 试用期的 settings.json 里都有这一键（r14 起每次落盘都写出厂值 `"ts"`，真机验收时手改成 `"wasm"`）。
/// 本构建读到它时：照常读入、其余键不受影响；不进内存设置、不下发；下一次保存**不**当同版本未知键写回
/// （`settings::RETIRED_SETTING_KEYS`，D-14 的例外）——不升 `settingsVersion`，不弹迁移。认不出的值同样丢弃。
#[test]
fn retired_overlay_engine_from_a_trial_build_is_dropped_silently() {
    for engine in ["ts", "wasm", "electron"] {
        let dir = tempfile::tempdir().expect("临时目录");
        // r14 试用期的落盘体 = 当时的出厂键 + overlayEngine（现在的出厂键全集再补这一键）
        let mut trial = ts_defaults();
        trial.insert("overlayEngine".to_string(), Value::from(engine));
        trial.insert("showGrave".to_string(), Value::from(false));
        let file = dir.path().join("settings.json");
        std::fs::write(
            &file,
            serde_json::to_string_pretty(&Value::Object(trial)).expect("序列化"),
        )
        .expect("写夹具");

        let mut store = SettingsStore::load(
            file.clone(),
            Box::new(FileSecretStore::new(dir.path())),
            1_700_000_000_000,
        );
        assert!(!store.read_failed(), "{engine}：试用期文件照常读");
        assert!(!store.flag("showGrave"), "{engine}：其余键原样保留");
        assert!(
            !store.raw().contains_key("overlayEngine"),
            "{engine}：退役键不进内存设置"
        );
        assert!(
            store.redacted().get("overlayEngine").is_none(),
            "{engine}：退役键不下发给渲染层"
        );
        assert_eq!(
            store.get("settingsVersion"),
            Some(&Value::from(CURRENT_SETTINGS_VERSION)),
            "{engine}：不为删键升版本"
        );
        assert_eq!(store.raw().len(), 105, "{engine}：内存里仍是出厂键全集");

        let mut patch = Map::new();
        patch.insert("overlayEnabled".to_string(), Value::from(false));
        store.set(&patch).expect("写盘");
        let on_disk: Value = serde_json::from_str(&std::fs::read_to_string(&file).expect("读回"))
            .expect("合法 JSON");
        let on_disk = on_disk.as_object().expect("对象");
        assert!(
            !on_disk.contains_key("overlayEngine"),
            "{engine}：保存后不写回退役键"
        );
        assert_eq!(on_disk.len(), 105, "{engine}：落盘体 = 出厂键全集");
        assert_eq!(on_disk["overlayEnabled"], Value::from(false));
    }
}
