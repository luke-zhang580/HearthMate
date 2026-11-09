use super::{sanitize_settings_patch, SecretIssueKind, SettingsStore, StoreIssueKind};
use crate::integration_error::IntegrationError;
use crate::secrets::{FileStore, SecretStore};
use hm_domain::settings_rules::{
    counter_modes_setting_value, couple_tray_patch, default_settings_map, CURRENT_SETTINGS_VERSION,
    SECRET_PLACEHOLDER, SETTINGS_HOTKEY_KEYS, SETTINGS_LOAD_FAILED, SETTING_SCHEMA,
};
use serde_json::{json, Map, Value};

fn patch(v: Value) -> Map<String, Value> {
    sanitize_settings_patch(&v)
}

/// 当前格式的像素位置：拖动 / 拉伸提交写的「像素 + 锚点」。
fn anchored_pos(x: i64, y: i64) -> Value {
    json!({ "x": x, "y": y, "anchor": { "h": "left", "x": 0.25, "y": 0.5 } })
}

/// 源码锁白名单：K：凭据只有一个构造点（安全不变量，按整个 crate 扫描、不写死文件名）：
/// `keyring::Entry` 只在 `secrets::KeyringStore` 里构造，设置与集成共用它；服务名与产品名同源。
#[test]
fn keyring_entries_are_built_in_one_place() {
    fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        for entry in std::fs::read_dir(dir).expect("读 src").flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(&path, out);
            } else if path.extension().is_some_and(|x| x == "rs") {
                out.push(path);
            }
        }
    }
    let mut files = Vec::new();
    walk(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
        &mut files,
    );
    let needle = concat!("keyring::Entry", "::new(");
    let hits: Vec<String> = files
        .iter()
        .filter_map(|p| {
            let n = std::fs::read_to_string(p)
                .expect("读源文件")
                .matches(needle)
                .count();
            (n > 0).then(|| format!("{}×{n}", p.display()))
        })
        .collect();
    assert_eq!(hits.len(), 1, "keyring::Entry 的构造点：{hits:?}");
    assert!(hits[0].contains("secrets.rs×1"), "{hits:?}");
    assert_eq!(
        crate::paths::PRODUCT_NAME,
        crate::secrets::KEYRING_SERVICE,
        "两侧服务名同源"
    );
}

/// 带锚点的位置经 IPC 写入 → 落盘 → 重启读回，`typed()` 拿得到同一个锚点；
/// 只有像素、没有锚点的位置读盘时整项非法，回落出厂哨兵，下次落盘写的也是哨兵。
#[test]
fn anchored_pos_survives_restart_and_pixel_only_pos_falls_back_to_sentinel() {
    use hm_contract::types::{OverlayAnchor, OverlayAnchorEdge};
    let dir = tempfile::tempdir().expect("临时目录");
    let file = dir.path().join("settings.json");
    std::fs::write(
        &file,
        serde_json::to_string(&serde_json::json!({
            "settingsVersion": CURRENT_SETTINGS_VERSION,
            "overlayPosDeck": { "x": 1500, "y": 200 },
            "overlayPosOpp": { "x": 40, "y": 90 },
        }))
        .expect("序列化"),
    )
    .expect("写夹具");
    let load =
        || super::SettingsStore::load(file.clone(), Box::new(FileStore::in_dir(dir.path())), 0);
    let mut store = load();
    let typed = store.typed();
    for pos in [&typed.overlay_pos_deck, &typed.overlay_pos_opp] {
        assert_eq!(
            (pos.x, pos.y, pos.anchor.as_ref()),
            (-1.0, -1.0, None),
            "只有像素：回落出厂哨兵"
        );
    }
    let patch = super::sanitize_settings_patch(&serde_json::json!({
        "overlayPosDeck": { "x": 1500, "y": 200, "anchor": { "h": "right", "x": 0.0729, "y": 0.18519 } },
    }));
    store.set(&patch).expect("写盘");
    let again = load();
    let typed = again.typed();
    assert_eq!(
        typed.overlay_pos_deck.anchor,
        Some(OverlayAnchor {
            h: OverlayAnchorEdge::Right,
            x: 0.0729,
            y: 0.18519,
        })
    );
    assert_eq!(
        (typed.overlay_pos_deck.x, typed.overlay_pos_deck.y),
        (1500.0, 200.0)
    );
    let on_disk: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&file).expect("读回")).expect("合法 JSON");
    let opp = &on_disk["overlayPosOpp"];
    assert_eq!(
        (opp["x"].as_f64(), opp["y"].as_f64(), opp.get("anchor")),
        (Some(-1.0), Some(-1.0), None),
        "只有像素的旧值不再写回：{opp}"
    );
}

/// 经 IPC 写进去的整数设置必须能被 `typed()` 读回来（引擎的追踪器靠它）。
#[test]
fn patched_integer_settings_survive_typed() {
    let dir = tempfile::tempdir().expect("临时目录");
    let mut store = super::SettingsStore::load(
        dir.path().join("settings.json"),
        Box::new(FileStore::in_dir(dir.path())),
        0,
    );
    let patch = super::sanitize_settings_patch(&serde_json::json!({
        "onboardingStep": 4,
        "httpOverlayPort": 9700,
        "overlayOpacity": 0.8,
    }));
    assert_eq!(patch["onboardingStep"], serde_json::json!(4));
    store.set(&patch).expect("写盘");
    let typed = store.typed();
    assert_eq!(typed.onboarding_step, 4);
    assert_eq!(typed.http_overlay_port, 9700);
    assert!((typed.overlay_opacity - 0.8).abs() < 1e-9);
    // 落盘字节也不能出现 `4.0`
    let text = std::fs::read_to_string(dir.path().join("settings.json")).expect("读回");
    assert!(text.contains("\"onboardingStep\": 4"), "{text}");
}

/// settings.json 没有置顶三键 → 补默认（空表 / 不记住）；写进去再重开原样读回。
#[test]
fn bg_pins_persist_and_missing_keys_default() {
    let dir = tempfile::tempdir().expect("临时目录");
    std::fs::write(
        dir.path().join("settings.json"),
        serde_json::to_string(&json!({
            "settingsVersion": CURRENT_SETTINGS_VERSION,
            "lang": "zh-CN"
        }))
        .expect("序列化"),
    )
    .expect("写夹具");
    let mut s = store_in(dir.path());
    let typed = s.typed();
    assert!(typed.bg_pinned_minions.is_empty(), "缺键补默认空表");
    assert!(typed.bg_pinned_races.is_empty());
    assert!(!typed.bg_pins_remember, "缺省只在本局有效");
    s.set(&patch(json!({
        "bgPinsRemember": true,
        "bgPinnedMinions": ["BG_A", "BG_B"],
        "bgPinnedRaces": ["MECH"],
    })))
    .expect("写盘");
    let reopened = store_in(dir.path());
    let typed = reopened.typed();
    assert!(typed.bg_pins_remember);
    assert_eq!(
        typed.bg_pinned_minions,
        vec!["BG_A".to_string(), "BG_B".to_string()]
    );
    assert_eq!(typed.bg_pinned_races, vec!["MECH".to_string()]);
    let text = std::fs::read_to_string(dir.path().join("settings.json")).expect("读回");
    let v: Value = serde_json::from_str(&text).expect("合法 JSON");
    assert_eq!(v["bgPinnedMinions"], json!(["BG_A", "BG_B"]));
    assert_eq!(v["bgPinsRemember"], json!(true));
}

/* ───────────── SettingsStore 的文件行为 ───────────── */

fn store_in(dir: &std::path::Path) -> SettingsStore {
    SettingsStore::load(
        dir.join("settings.json"),
        Box::new(FileStore::in_dir(dir)),
        1_700_000_000_000,
    )
}

/// 托盘两项的四种组合。只有「不常驻 + 关窗最小化」非法，按补丁意图纠正。
#[test]
fn couple_tray_patch_fixes_only_the_hidden_window_without_tray_combo() {
    let run = |cur: Value, p: Value| {
        let Value::Object(cur) = cur else {
            unreachable!("夹具是对象")
        };
        let mut p = patch(p);
        couple_tray_patch(&cur, &mut p);
        p
    };
    // 1. 关常驻（关窗最小化原本开着）→ 补 minimizeToTray = false
    assert_eq!(
        run(
            json!({"trayResident": true, "minimizeToTray": true}),
            json!({"trayResident": false})
        ),
        patch(json!({"trayResident": false, "minimizeToTray": false}))
    );
    // 2. 不常驻时打开关窗最小化 → 跟着补 trayResident = true
    assert_eq!(
        run(
            json!({"trayResident": false, "minimizeToTray": false}),
            json!({"minimizeToTray": true})
        ),
        patch(json!({"trayResident": true, "minimizeToTray": true}))
    );
    // 3. 两键同在一个补丁且非法 → 以关常驻为准
    assert_eq!(
        run(
            json!({"trayResident": true, "minimizeToTray": true}),
            json!({"trayResident": false, "minimizeToTray": true})
        ),
        patch(json!({"trayResident": false, "minimizeToTray": false}))
    );
    // 4. 合法组合原样不动：常驻 + 退出、常驻 + 最小化、不常驻 + 退出、无关键
    for (cur, p) in [
        (
            json!({"trayResident": true, "minimizeToTray": true}),
            json!({"minimizeToTray": false}),
        ),
        (
            json!({"trayResident": true, "minimizeToTray": false}),
            json!({"minimizeToTray": true}),
        ),
        (
            json!({"trayResident": true, "minimizeToTray": false}),
            json!({"trayResident": false}),
        ),
        (
            json!({"trayResident": false, "minimizeToTray": false}),
            json!({"showGrave": false}),
        ),
    ] {
        let expected = patch(p.clone());
        assert_eq!(run(cur, p), expected, "合法组合不该被改");
    }
    // 两边都缺键按出厂值（都开）：只关常驻也要连带关关窗最小化
    assert_eq!(
        run(json!({}), json!({"trayResident": false})),
        patch(json!({"trayResident": false, "minimizeToTray": false}))
    );
}

/// 读盘遗留的非法组合（手改文件）加载时同样纠正，不出现无处可回的隐藏窗口。
#[test]
fn load_corrects_stored_tray_combo_without_resident_tray() {
    let dir = tempfile::tempdir().expect("临时目录");
    std::fs::write(
        dir.path().join("settings.json"),
        serde_json::to_string_pretty(&json!({
            "settingsVersion": CURRENT_SETTINGS_VERSION,
            "trayResident": false,
            "minimizeToTray": true,
            "startMinimized": true
        }))
        .expect("序列化"),
    )
    .expect("写夹具");
    let s = store_in(dir.path());
    assert!(!s.flag("trayResident"), "用户关掉的常驻原样保留");
    assert!(
        !s.flag("minimizeToTray"),
        "无托盘时关窗最小化被纠正为 false"
    );
    assert!(
        s.flag("startMinimized"),
        "startMinimized 原值保留，运行期因关窗最小化为 false 不生效"
    );
}

#[test]
fn fresh_install_writes_defaults_once() {
    let dir = tempfile::tempdir().expect("临时目录");
    let s = store_in(dir.path());
    assert!(!s.read_failed());
    assert!(s.issues().is_empty());
    let text = std::fs::read_to_string(dir.path().join("settings.json")).expect("已落盘");
    let v: Value = serde_json::from_str(&text).expect("合法 JSON");
    assert_eq!(v["settingsVersion"], json!(CURRENT_SETTINGS_VERSION));
    assert_eq!(v["minimizeToTray"], json!(true), "2026-09-19 缺省翻到 true");
    assert_eq!(v["uiMode"], json!("normal"), "全新安装是普通模式");
}

/// 出厂即锁定穿透：全新安装锁定并随首次回写落盘；已有文件里的值原样保留，缺这一键时回落出厂值（锁定）。
#[test]
fn click_through_is_locked_by_default_but_existing_files_keep_their_value() {
    assert_eq!(default_settings_map()["clickThroughLocked"], json!(true));

    // 1. 全新安装：锁定，且随首次回写落盘
    let fresh = tempfile::tempdir().expect("临时目录");
    let s = store_in(fresh.path());
    assert!(s.flag("clickThroughLocked"), "全新安装默认锁定穿透");
    let on_disk: Value = serde_json::from_str(
        &std::fs::read_to_string(fresh.path().join("settings.json")).expect("已落盘"),
    )
    .expect("合法 JSON");
    assert_eq!(on_disk["clickThroughLocked"], json!(true));
    let mut again = store_in(fresh.path());
    assert!(again.flag("clickThroughLocked"));
    // 用户解锁后重启：读的是盘上的用户值
    again
        .set(&patch(json!({"clickThroughLocked": false})))
        .expect("写盘");
    assert!(!store_in(fresh.path()).flag("clickThroughLocked"));

    // 2. 已有文件里显式的 false：原样保留
    let old = tempfile::tempdir().expect("临时目录");
    std::fs::write(
        old.path().join("settings.json"),
        serde_json::to_string(&json!({
            "settingsVersion": CURRENT_SETTINGS_VERSION,
            "clickThroughLocked": false,
        }))
        .expect("序列化"),
    )
    .expect("写夹具");
    assert!(
        !store_in(old.path()).flag("clickThroughLocked"),
        "已有文件里的 false 不被出厂值覆盖"
    );

    // 3. 已有文件缺这个键：回落出厂值，锁定
    let missing = tempfile::tempdir().expect("临时目录");
    std::fs::write(
        missing.path().join("settings.json"),
        serde_json::to_string(&json!({
            "settingsVersion": CURRENT_SETTINGS_VERSION,
            "lang": "zh-CN",
            "overlayOpacity": 0.8,
        }))
        .expect("序列化"),
    )
    .expect("写夹具");
    let s = store_in(missing.path());
    assert!(s.issues().is_empty(), "{:?}", s.issues());
    assert!(s.flag("clickThroughLocked"), "缺键回落出厂值");
}

/// 首启引导预览期间临时解锁——只改读侧（生效值 / 下发分片），盘上始终是锁定；预览关掉 / 引导完成 /
/// 总开关关掉即恢复；重启（含崩溃 / 强退）后盘上仍是锁定；临时解锁期间显式写锁定键后以落盘值为准。
#[test]
fn onboarding_preview_unlocks_temporarily_without_touching_disk() {
    let dir = tempfile::tempdir().expect("临时目录");
    let mut s = store_in(dir.path());
    let disk = |d: &std::path::Path| -> Value {
        serde_json::from_str(&std::fs::read_to_string(d.join("settings.json")).expect("已落盘"))
            .expect("合法 JSON")
    };
    let shard_locked = |s: &mut SettingsStore| s.redacted_shard().1["clickThroughLocked"].clone();
    assert!(s.click_through_locked(), "新装锁定（D-6）");
    assert!(!s.flag("onboardingDone"));
    s.set(&patch(
        json!({"overlayEnabled": true, "overlayPreview": true}),
    ))
    .expect("写盘");
    assert!(s.onboarding_preview_unlocked());
    assert!(!s.click_through_locked(), "预览期间临时解锁");
    assert_eq!(shard_locked(&mut s), json!(false), "下发分片给生效值");
    assert!(s.flag("clickThroughLocked"), "落盘值不动");
    assert_eq!(disk(dir.path())["clickThroughLocked"], json!(true));
    // 强退 / 崩溃：不经任何收尾直接重读，盘上仍锁定；预览位还开着，但不是这次运行里打开的，不再临时解锁
    let reopened = store_in(dir.path());
    assert!(reopened.flag("clickThroughLocked"));
    assert!(reopened.flag("overlayPreview"), "预览位照常落盘");
    assert!(reopened.click_through_locked(), "重启收回临时解锁");
    // 关掉预览：恢复锁定
    s.set(&patch(json!({"overlayPreview": false})))
        .expect("写盘");
    assert!(s.click_through_locked());
    assert_eq!(shard_locked(&mut s), json!(true));
    // 引导完成 / 不再显示：即使预览还开着也恢复锁定
    s.set(&patch(json!({"overlayPreview": true})))
        .expect("写盘");
    assert!(!s.click_through_locked());
    s.set(&patch(json!({"onboardingDone": true})))
        .expect("写盘");
    assert!(s.click_through_locked());
    // 总开关关掉同样恢复
    s.set(&patch(json!({"onboardingDone": false})))
        .expect("写盘");
    assert!(!s.click_through_locked());
    s.set(&patch(json!({"overlayEnabled": false})))
        .expect("写盘");
    assert!(s.click_through_locked());
    // 临时解锁期间显式锁定（值与落盘相同也算）：此后以落盘值为准，不再临时解锁
    s.set(&patch(json!({"overlayEnabled": true})))
        .expect("写盘");
    assert!(!s.click_through_locked());
    s.set(&patch(json!({"clickThroughLocked": true})))
        .expect("写盘");
    assert!(s.click_through_locked(), "用户显式锁定生效");
    assert_eq!(shard_locked(&mut s), json!(true));
    // 老用户自己解过锁：不受影响
    s.set(&patch(json!({"clickThroughLocked": false})))
        .expect("写盘");
    assert!(!s.click_through_locked());
    assert!(!s.onboarding_preview_unlocked());
}

/// 临时解锁只在预览真的在进行时生效——重启后盘上遗留的预览位不算，要重新打开预览；真实对局开局即收回，
/// 对局中开预览也不解锁，散局后要再打开一次预览。原意不变：引导第 4 步打开预览就能拖。
#[test]
fn preview_unlock_ends_at_restart_and_real_game() {
    let dir = tempfile::tempdir().expect("临时目录");
    let mut s = store_in(dir.path());
    let shard_locked = |s: &mut SettingsStore| s.redacted_shard().1["clickThroughLocked"].clone();
    s.set(&patch(
        json!({"overlayEnabled": true, "overlayPreview": true}),
    ))
    .expect("写盘");
    assert!(!s.click_through_locked(), "引导第 4 步打开预览：临时解锁");
    assert!(!s.note_real_game(false), "电平没变是空操作");
    // 1. 应用重启：盘上预览位还开着，但不是本次运行打开的
    let mut reopened = store_in(dir.path());
    assert!(reopened.flag("overlayPreview"));
    assert!(reopened.click_through_locked(), "重启收回");
    assert_eq!(shard_locked(&mut reopened), json!(true));
    reopened
        .set(&patch(json!({"overlayPreview": false})))
        .expect("写盘");
    reopened
        .set(&patch(json!({"overlayPreview": true})))
        .expect("写盘");
    assert!(
        !reopened.click_through_locked(),
        "重新打开预览即恢复临时解锁"
    );
    // 2. 真实对局开局：收回，分片跟着变
    assert_eq!(shard_locked(&mut s), json!(false));
    assert!(s.note_real_game(true), "开局收回，生效值变了");
    assert!(s.click_through_locked());
    assert_eq!(shard_locked(&mut s), json!(true), "修订号已递增，分片重算");
    assert!(!s.note_real_game(true), "对局中重复报不再算变化");
    // 对局中再开预览也不解锁
    s.set(&patch(json!({"overlayPreview": true})))
        .expect("写盘");
    assert!(s.click_through_locked(), "对局中不临时解锁");
    // 3. 散局：开局前的那次预览已作废；对局中重新打开的那次在散局后生效
    assert!(s.note_real_game(false), "对局中开过预览：散局后生效");
    assert!(!s.click_through_locked());
    assert!(s.note_real_game(true));
    assert!(!s.note_real_game(false), "开局作废了预览，散局不恢复");
    assert!(s.click_through_locked());
    // 再打开一次预览才恢复；盘上始终锁定
    s.set(&patch(json!({"overlayPreview": false})))
        .expect("写盘");
    s.set(&patch(json!({"overlayPreview": true})))
        .expect("写盘");
    assert!(!s.click_through_locked());
    assert!(s.flag("clickThroughLocked"), "落盘值不动");
}

/// 出厂不设任何全局热键：全新安装七个热键全空并随首次回写落盘；已有文件里的热键原样保留，缺这一键时
/// 回落出厂值（空）。
#[test]
fn no_global_hotkey_by_default_but_existing_files_keep_theirs() {
    let defaults = default_settings_map();
    for key in SETTINGS_HOTKEY_KEYS {
        assert_eq!(defaults[key], json!(""), "出厂不该预设全局热键：{key}");
    }

    // 1. 全新安装：七个热键全空，且落盘
    let fresh = tempfile::tempdir().expect("临时目录");
    let s = store_in(fresh.path());
    for key in SETTINGS_HOTKEY_KEYS {
        assert_eq!(s.text(key), "", "全新安装不该预设全局热键：{key}");
    }
    let on_disk: Value = serde_json::from_str(
        &std::fs::read_to_string(fresh.path().join("settings.json")).expect("已落盘"),
    )
    .expect("合法 JSON");
    assert_eq!(on_disk["hotkeyToggleOverlay"], json!(""));
    let mut again = store_in(fresh.path());
    assert_eq!(again.text("hotkeyToggleOverlay"), "");
    // 用户自己录了热键：重启后照旧
    again
        .set(&patch(json!({"hotkeyToggleOverlay": "Ctrl+Alt+H"})))
        .expect("写盘");
    assert_eq!(
        store_in(fresh.path()).text("hotkeyToggleOverlay"),
        "Ctrl+Alt+H"
    );

    // 2. 已有文件里的 Alt+H：原样保留
    let old = tempfile::tempdir().expect("临时目录");
    std::fs::write(
        old.path().join("settings.json"),
        serde_json::to_string(&json!({
            "settingsVersion": CURRENT_SETTINGS_VERSION,
            "hotkeyToggleOverlay": "Alt+H",
        }))
        .expect("序列化"),
    )
    .expect("写夹具");
    assert_eq!(store_in(old.path()).text("hotkeyToggleOverlay"), "Alt+H");

    // 3. 已有文件缺这一键：回落出厂值（空）
    let missing = tempfile::tempdir().expect("临时目录");
    std::fs::write(
        missing.path().join("settings.json"),
        serde_json::to_string(&json!({
            "settingsVersion": CURRENT_SETTINGS_VERSION,
            "lang": "zh-CN",
        }))
        .expect("序列化"),
    )
    .expect("写夹具");
    assert_eq!(store_in(missing.path()).text("hotkeyToggleOverlay"), "");
}

/// `fresh()` 必须按「加载时文件是否存在」定死，不能用 `text("lang").is_empty()`
/// 代替——`data` 在 `load()` 里先铺 `default_settings_map()`（lang 非空），叠盘上的值后
/// 那个判断恒为假，用它来判断「是不是全新安装」是死代码（app.rs 曾经踩过
/// 这个坑）。
#[test]
fn fresh_reflects_whether_settings_file_existed_before_load() {
    let dir = tempfile::tempdir().expect("临时目录");
    let s = store_in(dir.path());
    assert!(s.fresh(), "settings.json 加载前不存在，必须是 fresh");
    assert!(
        !s.text("lang").is_empty(),
        "默认值铺底后 lang 永远非空——不能拿它判断是不是全新安装"
    );

    // load() 已经把默认值落盘；同一个文件再 load 一次就不该再是 fresh
    let s2 = store_in(dir.path());
    assert!(!s2.fresh(), "文件已存在，不该再被当成全新安装");
}

/// 不是当前版本的文件（没有 `settingsVersion`、旧版本、未来版本、版本不是整数）整份按坏档处理：改名留底、状态页记
/// corrupt、按出厂值运行且照常可写；下次落盘是当前版本的出厂值加这次的改动，原文件里的键一个不带。
#[test]
fn settings_file_not_at_current_version_is_backed_up_and_reset() {
    for version in [None, Some(json!(2)), Some(json!(99)), Some(json!("3"))] {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("settings.json");
        let mut body = json!({
            "lang": "en-US",
            "uiMode": "expert",
            "minimizeToTray": false,
            "keyFromAnotherBuild": 1,
        });
        if let Some(v) = &version {
            body["settingsVersion"] = v.clone();
        }
        let text = body.to_string();
        std::fs::write(&file, &text).expect("写夹具");
        let mut s = store_in(dir.path());
        assert!(!s.read_failed(), "{version:?}：留底成功后照常可写");
        let issue = s
            .issues()
            .into_iter()
            .find(|i| i.kind == StoreIssueKind::Corrupt)
            .unwrap_or_else(|| panic!("{version:?}：没按坏档记 corrupt"));
        let backup = dir.path().join(issue.backup.expect("留底"));
        assert_eq!(
            std::fs::read_to_string(&backup).expect("读留底"),
            text,
            "{version:?}"
        );
        assert!(!file.exists(), "{version:?}：原文件已改名留底");
        assert_eq!(s.raw().len(), SETTING_SCHEMA.len(), "{version:?}");
        assert_eq!(s.text("lang"), "zh-CN", "{version:?}：按出厂值运行");
        assert_eq!(s.text("uiMode"), "normal", "{version:?}");
        assert!(s.flag("minimizeToTray"), "{version:?}");
        assert!(!s.flag("onboardingDone"), "{version:?}");
        s.set(&patch(json!({"showGrave": false}))).expect("写盘");
        let v: Value =
            serde_json::from_str(&std::fs::read_to_string(&file).expect("读回")).expect("json");
        assert_eq!(
            v["settingsVersion"],
            json!(CURRENT_SETTINGS_VERSION),
            "{version:?}"
        );
        assert_eq!(v["lang"], json!("zh-CN"), "{version:?}");
        assert_eq!(v["showGrave"], json!(false), "{version:?}");
        assert!(v.get("keyFromAnotherBuild").is_none(), "{version:?}");
    }
}

/// 不认识的键（含退役的设置键）与 `counterModes` 里不认识的计数器 id：读盘时丢弃、不下发，下次落盘不再写出；
/// 认识的计数器 id 照常读写。
#[test]
fn unknown_keys_and_counter_ids_are_dropped_on_save() {
    let dir = tempfile::tempdir().expect("临时目录");
    let file = dir.path().join("settings.json");
    let known = counter_modes_setting_value(&json!({}))
        .expect("对象")
        .as_object()
        .expect("对象")
        .keys()
        .next()
        .expect("至少一项")
        .clone();
    std::fs::write(
        &file,
        json!({
            "settingsVersion": CURRENT_SETTINGS_VERSION,
            "keyFromAnotherBuild": { "a": 1 },
            "showBgSim": false,
            "overlayEngine": "wasm",
            "counterModes": {
                &known: {"mine": "never", "opp": "always"},
                "futureCounter": {"mine": "never", "opp": "auto"},
            },
        })
        .to_string(),
    )
    .expect("写夹具");
    let unknown = ["keyFromAnotherBuild", "showBgSim", "overlayEngine"];
    let mut s = store_in(dir.path());
    for key in unknown {
        assert!(!s.raw().contains_key(key), "{key} 不进内存");
        assert!(s.redacted().get(key).is_none(), "{key} 不下发");
    }
    assert!(s.raw()["counterModes"].get("futureCounter").is_none());
    s.set(&patch(json!({"showGrave": false}))).expect("写盘");
    let v: Value =
        serde_json::from_str(&std::fs::read_to_string(&file).expect("读回")).expect("json");
    for key in unknown {
        assert!(v.get(key).is_none(), "{key} 不写回");
    }
    assert!(
        v["counterModes"].get("futureCounter").is_none(),
        "不认识的计数器 id 不写回"
    );
    assert_eq!(
        v["counterModes"][&known],
        json!({"mine": "never", "opp": "always"})
    );
    assert_eq!(v["showGrave"], json!(false));
}

#[test]
fn corrupt_file_is_backed_up_and_reset() {
    let dir = tempfile::tempdir().expect("临时目录");
    std::fs::write(dir.path().join("settings.json"), "{ not json").expect("写夹具");
    let s = store_in(dir.path());
    assert!(!s.read_failed(), "备份成功后允许继续落盘");
    let issue = s
        .issues()
        .into_iter()
        .find(|i| i.kind == StoreIssueKind::Corrupt)
        .expect("有 corrupt");
    assert!(issue.backup.is_some());
    let backups: Vec<_> = std::fs::read_dir(dir.path())
        .expect("列目录")
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().contains(".corrupt-"))
        .collect();
    assert_eq!(backups.len(), 1);
    assert_eq!(s.text("uiMode"), "normal", "回落默认值");
}

#[test]
fn invalid_utf8_file_is_read_lossily_backed_up_and_writable() {
    // GBK 记事本存过的 settings.json 不能让整个会话拒写设置
    let dir = tempfile::tempdir().expect("临时目录");
    let file = dir.path().join("settings.json");
    let mut body = br#"{"settingsVersion":3,"lang":"en-US","hsLogDir":"D:\\"#.to_vec();
    body.extend_from_slice(&[0xc9, 0xe8, 0xd6, 0xc3]); // GBK「设置」（不是合法 UTF-8）
    body.extend_from_slice(br#""}"#);
    std::fs::write(&file, &body).expect("写夹具");
    let mut s = store_in(dir.path());
    assert!(!s.read_failed(), "非法 UTF-8 走有损读，不是读失败");
    assert_eq!(s.text("lang"), "en-US", "其余键照读");
    let issue = s
        .issues()
        .into_iter()
        .find(|i| i.kind == StoreIssueKind::Corrupt)
        .expect("记 issue");
    let backup = dir.path().join(issue.backup.expect("留底"));
    assert_eq!(
        std::fs::read(&backup).expect("读留底"),
        body,
        "原始字节留底"
    );
    s.set(&patch(json!({"overlayEnabled": false})))
        .expect("仍可写");
}

/// 根不是对象（null、数组、字符串、数字）：与解析失败一样整份改名留底、按出厂值运行，照常可写。
#[test]
fn non_object_root_is_backed_up_and_reset() {
    for text in ["null", "[]", r#""x""#, "3"] {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("settings.json");
        std::fs::write(&file, text).expect("写夹具");
        let s = store_in(dir.path());
        assert!(!s.read_failed(), "{text}");
        let issue = s
            .issues()
            .into_iter()
            .find(|i| i.kind == StoreIssueKind::Corrupt)
            .unwrap_or_else(|| panic!("{text}：没按坏档记 corrupt"));
        assert_eq!(issue.ts, 1_700_000_000_000, "{text}");
        let backup = dir.path().join(issue.backup.expect("留底"));
        assert_eq!(
            std::fs::read_to_string(&backup).expect("读留底"),
            text,
            "{text}"
        );
        assert!(!file.exists(), "{text}：原文件已改名让位");
        assert_eq!(s.raw().len(), SETTING_SCHEMA.len(), "{text}");
    }
}

/// 非法 UTF-8 且版本不是当前版本：整份按坏档改名留底（原始字节在备份里），不按有损读入记 `invalid-utf8`。
#[test]
fn lossy_file_at_wrong_version_is_renamed_like_any_corrupt_file() {
    let dir = tempfile::tempdir().expect("临时目录");
    let file = dir.path().join("settings.json");
    let mut body = br#"{"settingsVersion":2,"lang":"en-US","hsPath":"D:\\"#.to_vec();
    body.extend_from_slice(&[0xc9, 0xe8, 0xd6, 0xc3]);
    body.extend_from_slice(br#""}"#);
    std::fs::write(&file, &body).expect("写夹具");
    let s = store_in(dir.path());
    assert!(!s.read_failed());
    let issue = s
        .issues()
        .into_iter()
        .find(|i| i.kind == StoreIssueKind::Corrupt)
        .expect("记 corrupt");
    assert_eq!(issue.detail, None, "不按有损读入记");
    let backup = dir.path().join(issue.backup.expect("留底"));
    assert_eq!(std::fs::read(&backup).expect("读留底"), body);
    assert!(!file.exists(), "原文件已改名让位");
    assert_eq!(s.text("lang"), "zh-CN", "按出厂值运行");
}

/// 文件在但读不动（同名目录占住）：按出厂值运行，状态页只记 read-error（时刻是加载时刻），
/// 本次会话一律拒写，原样留着等下次启动。
#[test]
fn unreadable_settings_file_refuses_writes_for_the_session() {
    let dir = tempfile::tempdir().expect("临时目录");
    let file = dir.path().join("settings.json");
    std::fs::create_dir(&file).expect("同名目录占位");
    let mut s = store_in(dir.path());
    assert!(s.read_failed());
    assert!(!s.fresh(), "文件在，不是全新安装");
    let issues = s.issues();
    assert_eq!(issues.len(), 1, "{issues:?}");
    assert_eq!(issues[0].kind, StoreIssueKind::ReadError);
    assert_eq!(issues[0].ts, 1_700_000_000_000);
    assert_eq!(issues[0].detail.as_deref(), Some(SETTINGS_LOAD_FAILED));
    assert_eq!(s.text("uiMode"), "normal", "按出厂值运行");
    assert!(matches!(
        s.set(&patch(json!({"showGrave": false}))),
        Err(super::SettingsError::LoadFailed)
    ));
    assert!(file.is_dir(), "原样留着");
    let others: Vec<_> = std::fs::read_dir(dir.path())
        .expect("列目录")
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n != "settings.json")
        .collect();
    assert!(others.is_empty(), "读失败不留底：{others:?}");
}

/// 坏档改名留底失败（备份名被同名目录占住）：原文件原样留着、按出厂值运行，状态页记 corrupt（无备份）与
/// read-error，本次会话拒写——内存是出厂值，写盘会盖掉唯一的一份原文件。
#[test]
fn corrupt_file_whose_backup_fails_refuses_writes() {
    let dir = tempfile::tempdir().expect("临时目录");
    let file = dir.path().join("settings.json");
    std::fs::write(&file, "{ not json").expect("写夹具");
    std::fs::create_dir(dir.path().join("settings.json.corrupt-1700000000000"))
        .expect("占住备份名");
    let mut s = store_in(dir.path());
    assert!(s.read_failed());
    let issues = s.issues();
    let corrupt = issues
        .iter()
        .find(|i| i.kind == StoreIssueKind::Corrupt)
        .expect("记 corrupt");
    assert_eq!(
        (
            corrupt.ts,
            corrupt.backup.as_deref(),
            corrupt.detail.as_deref()
        ),
        (1_700_000_000_000, None, None)
    );
    assert!(
        issues
            .iter()
            .any(|i| i.kind == StoreIssueKind::ReadError && i.ts == 1_700_000_000_000),
        "{issues:?}"
    );
    assert_eq!(s.text("uiMode"), "normal", "按出厂值运行");
    assert!(matches!(
        s.set(&patch(json!({"showGrave": false}))),
        Err(super::SettingsError::LoadFailed)
    ));
    assert_eq!(
        std::fs::read_to_string(&file).expect("原文件还在"),
        "{ not json"
    );
}

/// 有损读入（非法 UTF-8）留底失败：其余键照读，状态页记 corrupt（`invalid-utf8`、无备份）与 read-error，
/// 本次会话拒写——之后落盘写的是替换字符，原始字节又没留住。
#[test]
fn lossy_file_whose_copy_fails_refuses_writes() {
    let dir = tempfile::tempdir().expect("临时目录");
    let file = dir.path().join("settings.json");
    let mut body = br#"{"settingsVersion":3,"lang":"en-US","hsPath":"D:\\"#.to_vec();
    body.extend_from_slice(&[0xc9, 0xe8, 0xd6, 0xc3]);
    body.extend_from_slice(br#""}"#);
    std::fs::write(&file, &body).expect("写夹具");
    std::fs::create_dir(dir.path().join("settings.json.corrupt-1700000000000"))
        .expect("占住备份名");
    let mut s = store_in(dir.path());
    assert!(s.read_failed());
    assert_eq!(s.text("lang"), "en-US", "其余键照读");
    let issues = s.issues();
    let corrupt = issues
        .iter()
        .find(|i| i.kind == StoreIssueKind::Corrupt)
        .expect("记 corrupt");
    assert_eq!(
        (
            corrupt.ts,
            corrupt.backup.as_deref(),
            corrupt.detail.as_deref()
        ),
        (1_700_000_000_000, None, Some("invalid-utf8"))
    );
    assert!(
        issues
            .iter()
            .any(|i| i.kind == StoreIssueKind::ReadError && i.ts == 1_700_000_000_000),
        "{issues:?}"
    );
    assert!(matches!(
        s.set(&patch(json!({"showGrave": false}))),
        Err(super::SettingsError::LoadFailed)
    ));
    assert_eq!(std::fs::read(&file).expect("原文件还在"), body);
}

#[test]
fn corrupt_backup_uses_ts_naming_and_is_pruned() {
    // 坏档备份名 `settings.json.corrupt-<ts>`，且只留最新 5 份
    let dir = tempfile::tempdir().expect("临时目录");
    for ts in 1..=6 {
        std::fs::write(dir.path().join(format!("settings.json.corrupt-{ts}")), "{")
            .expect("旧备份");
    }
    std::fs::write(dir.path().join("settings.json"), "{ not json").expect("写夹具");
    let s = store_in(dir.path());
    let issue = s
        .issues()
        .into_iter()
        .find(|i| i.kind == StoreIssueKind::Corrupt)
        .expect("有 corrupt");
    assert_eq!(
        issue.backup.as_deref(),
        Some("settings.json.corrupt-1700000000000")
    );
    let backups: Vec<String> = std::fs::read_dir(dir.path())
        .expect("列目录")
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with("settings.json.corrupt-"))
        .collect();
    assert_eq!(backups.len(), 5, "{backups:?}");
}

#[test]
fn stale_temp_files_from_crashed_writes_are_cleaned() {
    // 共享原子写的临时文件残留（别的进程、超过 1 h）启动时清掉
    let dir = tempfile::tempdir().expect("临时目录");
    let stale = dir.path().join(".settings.json.99999999.deadbeef.tmp");
    std::fs::write(&stale, "{").expect("残留");
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(2 * 3600);
    std::fs::File::options()
        .write(true)
        .open(&stale)
        .and_then(|f| f.set_modified(old))
        .expect("改 mtime");
    let _s = store_in(dir.path());
    assert!(!stale.exists(), "残留临时文件应被清理");
}

#[test]
fn secrets_go_to_the_store_not_the_json() {
    let dir = tempfile::tempdir().expect("临时目录");
    let mut s = store_in(dir.path());
    s.set(&patch(json!({"twitchOauth": "oauth:abcdef"})))
        .expect("写盘");
    let v: Value = serde_json::from_str(
        &std::fs::read_to_string(dir.path().join("settings.json")).expect("读"),
    )
    .expect("合法 JSON");
    assert_eq!(v["twitchOauth"], json!("keyring:v1:twitchOauth"));
    assert!(
        !v.to_string().contains("oauth:abcdef"),
        "明文不得落到 settings.json"
    );
    // 重新加载：从密钥后端读回明文
    let again = store_in(dir.path());
    assert_eq!(again.text("twitchOauth"), "oauth:abcdef");
    // 下发给渲染层的是占位符
    assert_eq!(again.redacted()["twitchOauth"], json!(SECRET_PLACEHOLDER));
}

/// 盘上的密钥值只认空串与 `keyring:v1:` 占位：`safeStorage:v1:` 密文按非法值丢弃、回落空串，不登记缺失原因；
/// 下次落盘写的是空串。
#[test]
fn ciphertext_secret_on_disk_falls_back_to_empty() {
    let dir = tempfile::tempdir().expect("临时目录");
    let file = dir.path().join("settings.json");
    std::fs::write(
        &file,
        json!({
            "settingsVersion": CURRENT_SETTINGS_VERSION,
            "obsPassword": "safeStorage:v1:QUJD"
        })
        .to_string(),
    )
    .expect("写夹具");
    let mut s = store_in(dir.path());
    assert_eq!(s.text("obsPassword"), "");
    assert_eq!(s.secret_issue("obsPassword"), None);
    s.set(&patch(json!({"overlayEnabled": false})))
        .expect("写盘");
    let v: Value =
        serde_json::from_str(&std::fs::read_to_string(&file).expect("读")).expect("json");
    assert_eq!(v["obsPassword"], json!(""));
}

/// 盘上的明文密钥同样是非法值：不当密码用、不搬进凭据后端，下次落盘写空串。
#[test]
fn plaintext_secret_on_disk_is_dropped_not_migrated() {
    use std::sync::atomic::Ordering::SeqCst;
    let dir = tempfile::tempdir().expect("临时目录");
    let file = dir.path().join("settings.json");
    std::fs::write(
        &file,
        json!({"settingsVersion": CURRENT_SETTINGS_VERSION, "obsPassword": "plain"}).to_string(),
    )
    .expect("写夹具");
    let (mut s, writes) = counting_store_in(dir.path());
    assert_eq!(s.text("obsPassword"), "", "明文不当密码用");
    assert_eq!(s.secret_issue("obsPassword"), None);
    s.set(&patch(json!({"showGrave": false}))).expect("写盘");
    assert_eq!(writes.load(SeqCst), 0, "明文不进凭据后端");
    let v: Value =
        serde_json::from_str(&std::fs::read_to_string(&file).expect("读")).expect("json");
    assert_eq!(v["obsPassword"], json!(""));
}

/// `Ok(None)`（占位还在、条目不存在）与 `Err`（后端读失败）是两回事——
/// 前者多半是备份恢复到了另一台机器，后者是钥匙环被锁定这类暂时性故障，界面文案不同。
#[derive(Debug, Default)]
struct FlakySecretStore {
    /// 读这些键时返回 `Err`（模拟后端本身查不动）；其余键返回 `Ok(None)`（模拟条目不存在）
    erroring: std::collections::BTreeSet<&'static str>,
}

impl SecretStore for FlakySecretStore {
    fn get(&self, key: &str) -> Result<Option<String>, IntegrationError> {
        if self.erroring.contains(key) {
            Err(IntegrationError::Secret {
                op: "get",
                detail: "keyring locked".to_string(),
            })
        } else {
            Ok(None)
        }
    }
    fn set(&self, _key: &str, _value: &str) -> Result<(), IntegrationError> {
        Ok(())
    }
    fn delete(&self, _key: &str) -> Result<(), IntegrationError> {
        Ok(())
    }
    fn backend(&self) -> &'static str {
        "flaky"
    }
}

#[test]
fn secret_issue_distinguishes_missing_entry_from_backend_error() {
    let dir = tempfile::tempdir().expect("临时目录");
    std::fs::write(
        dir.path().join("settings.json"),
        serde_json::to_string(&json!({
            "settingsVersion": CURRENT_SETTINGS_VERSION,
            "obsPassword": "keyring:v1:obsPassword",
            "twitchOauth": "keyring:v1:twitchOauth",
        }))
        .expect("序列化"),
    )
    .expect("写夹具");
    let mut erroring = std::collections::BTreeSet::new();
    erroring.insert("twitchOauth");
    let s = SettingsStore::load(
        dir.path().join("settings.json"),
        Box::new(FlakySecretStore { erroring }),
        1_700_000_000_000,
    );
    assert_eq!(s.text("obsPassword"), "", "两种情况现状都读成空串");
    assert_eq!(s.text("twitchOauth"), "");
    assert_eq!(
        s.secret_issue("obsPassword"),
        Some(SecretIssueKind::Missing),
        "后端能查、条目确实不存在"
    );
    assert_eq!(
        s.secret_issue("twitchOauth"),
        Some(SecretIssueKind::BackendError),
        "后端本身查不动，不能当「用户没填过」处理"
    );
}

/// 共享一份 [`crate::secrets::MemoryStore`] 的后端，并记下读过哪些条目。
#[derive(Debug, Clone, Default)]
struct SharedMemorySecrets {
    inner: std::sync::Arc<crate::secrets::MemoryStore>,
    reads: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
}

impl SecretStore for SharedMemorySecrets {
    fn get(&self, key: &str) -> Result<Option<String>, IntegrationError> {
        self.reads.lock().expect("未中毒").push(key.to_string());
        self.inner.get(key)
    }
    fn set(&self, key: &str, value: &str) -> Result<(), IntegrationError> {
        self.inner.set(key, value)
    }
    fn delete(&self, key: &str) -> Result<(), IntegrationError> {
        self.inner.delete(key)
    }
    fn backend(&self) -> &'static str {
        "memory"
    }
}

/// `obsPassword` 的占位被改成 `keyring:v1:twitchOauth`（恢复了一份被改过的备份）。只认 id 等于本键名的
/// 占位：交叉占位登记缺失、不去读那条凭据，保存后两条凭据都不变。旧实现读到 Twitch 令牌，保存时写进
/// `obsPassword`，真实的 OBS 密码被永久覆盖。
#[test]
fn cross_key_keyring_placeholder_is_missing_and_never_copied() {
    let dir = tempfile::tempdir().expect("临时目录");
    let file = dir.path().join("settings.json");
    let secrets = SharedMemorySecrets::default();
    secrets.inner.set("obsPassword", "obs-real").expect("预置");
    secrets
        .inner
        .set("twitchOauth", "oauth:twitch-real")
        .expect("预置");
    let backend = |key: &str| secrets.inner.get(key).expect("内存后端");
    for twitch_on_disk in [None, Some("keyring:v1:twitchOauth")] {
        let mut body = json!({
            "settingsVersion": CURRENT_SETTINGS_VERSION,
            "obsPassword": "keyring:v1:twitchOauth",
        });
        if let Some(placeholder) = twitch_on_disk {
            body["twitchOauth"] = json!(placeholder);
        }
        std::fs::write(&file, body.to_string()).expect("写夹具");
        secrets.reads.lock().expect("未中毒").clear();
        let mut s = SettingsStore::load(file.clone(), Box::new(secrets.clone()), 1_700_000_000_000);
        assert_eq!(s.text("obsPassword"), "", "{twitch_on_disk:?}");
        assert_eq!(
            s.secret_issue("obsPassword"),
            Some(SecretIssueKind::Missing),
            "{twitch_on_disk:?}"
        );
        let reads = secrets.reads.lock().expect("未中毒").clone();
        let own: Vec<String> = twitch_on_disk
            .map(|_| "twitchOauth".into())
            .into_iter()
            .collect();
        assert_eq!(reads, own, "只按本键自己的占位读凭据");
        if twitch_on_disk.is_some() {
            assert_eq!(s.text("twitchOauth"), "oauth:twitch-real");
            assert_eq!(s.secret_issue("twitchOauth"), None);
        }
        s.save().expect("写盘");
        assert_eq!(backend("obsPassword").as_deref(), Some("obs-real"));
        assert_eq!(backend("twitchOauth").as_deref(), Some("oauth:twitch-real"));
        let v: Value =
            serde_json::from_str(&std::fs::read_to_string(&file).expect("读")).expect("json");
        assert_eq!(
            v["obsPassword"],
            json!("keyring:v1:twitchOauth"),
            "用户没碰这一项，磁盘形态原样保留"
        );

        // 用户重填：写本键、换成本键的占位、清掉缺失提示，另一条凭据不动
        s.set(&patch(json!({"obsPassword": "obs-new"})))
            .expect("写盘");
        assert_eq!(backend("obsPassword").as_deref(), Some("obs-new"));
        assert_eq!(backend("twitchOauth").as_deref(), Some("oauth:twitch-real"));
        assert_eq!(s.secret_issue("obsPassword"), None);
        let v: Value =
            serde_json::from_str(&std::fs::read_to_string(&file).expect("读")).expect("json");
        assert_eq!(v["obsPassword"], json!("keyring:v1:obsPassword"));
        secrets.inner.set("obsPassword", "obs-real").expect("复原");
    }
}

/// 用户清空密钥 = 删掉凭据后端里的条目（不是写进一个空串），盘上写空串。
#[test]
fn clearing_a_secret_deletes_the_backend_entry() {
    let dir = tempfile::tempdir().expect("临时目录");
    let mut s = store_in(dir.path());
    s.set(&patch(json!({"obsPassword": "pw"}))).expect("写盘");
    s.set(&patch(json!({"obsPassword": ""}))).expect("写盘");
    let backend = FileStore::in_dir(dir.path());
    assert_eq!(backend.get("obsPassword").expect("读后端"), None);
    let v: Value = serde_json::from_str(
        &std::fs::read_to_string(dir.path().join("settings.json")).expect("读"),
    )
    .expect("合法 JSON");
    assert_eq!(v["obsPassword"], json!(""));
}

/// 诊断包里的密钥后端名：文件回落叫 `file-fallback`（Windows 是 `windows-credential-manager`）。
#[test]
fn file_backend_is_reported_as_file_fallback() {
    let dir = tempfile::tempdir().expect("临时目录");
    assert_eq!(store_in(dir.path()).secret_backend(), "file-fallback");
}

#[test]
fn deferred_writes_merge_until_flush() {
    let dir = tempfile::tempdir().expect("临时目录");
    let mut s = store_in(dir.path());
    let before = std::fs::read_to_string(dir.path().join("settings.json")).expect("读");
    s.set_deferred(&patch(json!({"overlayPosDeck": anchored_pos(3, 4)})));
    s.set_deferred(&patch(json!({"overlayPosDeck": anchored_pos(9, 9)})));
    assert!(s.deferred_pending());
    assert_eq!(
        std::fs::read_to_string(dir.path().join("settings.json")).expect("读"),
        before,
        "合并期间不落盘"
    );
    s.flush();
    assert!(!s.deferred_pending());
    let v: Value = serde_json::from_str(
        &std::fs::read_to_string(dir.path().join("settings.json")).expect("读"),
    )
    .expect("合法 JSON");
    // 整值落成整数
    assert_eq!(v["overlayPosDeck"], anchored_pos(9, 9));
    // 显式 set 会先把待写的合并进去：拖完面板立刻改语言，两个都要在
    s.set_deferred(&patch(json!({"overlayPosOpp": anchored_pos(1, 1)})));
    s.set(&patch(json!({"lang": "en-US"}))).expect("写盘");
    let v: Value = serde_json::from_str(
        &std::fs::read_to_string(dir.path().join("settings.json")).expect("读"),
    )
    .expect("合法 JSON");
    assert_eq!(v["lang"], json!("en-US"));
    assert_eq!(v["overlayPosOpp"], anchored_pos(1, 1));
}

/// 几何合并写失败要记时刻（状态页不再显示 ts=0），下一次成功要清掉错误——
/// 旧实现一次瞬时失败后「设置落盘失败」一直挂到下一次显式 `set`。
#[test]
fn deferred_flush_failure_is_timestamped_and_cleared_on_success() {
    let dir = tempfile::tempdir().expect("临时目录");
    let mut s = store_in(dir.path());
    let file = dir.path().join("settings.json");
    std::fs::remove_file(&file).expect("删");
    std::fs::create_dir(&file).expect("占位目录：rename 必失败");
    s.set_deferred(&patch(json!({"overlayPosDeck": anchored_pos(3, 4)})));
    s.flush_at(42);
    let issue = s
        .issues()
        .into_iter()
        .find(|i| i.kind == StoreIssueKind::PersistFailed)
        .expect("记落盘失败");
    assert_eq!(issue.ts, 42);
    std::fs::remove_dir(&file).expect("移除占位");
    s.set_deferred(&patch(json!({"overlayPosDeck": anchored_pos(5, 6)})));
    s.flush_at(43);
    assert!(
        s.issues()
            .iter()
            .all(|i| i.kind != StoreIssueKind::PersistFailed),
        "成功后清掉错误：{:?}",
        s.issues()
    );
}

#[test]
fn failed_deferred_flush_retries_without_another_edit() {
    let dir = tempfile::tempdir().expect("临时目录");
    let mut s = store_in(dir.path());
    let file = dir.path().join("settings.json");
    std::fs::remove_file(&file).expect("移除旧文件");
    std::fs::create_dir(&file).expect("占位目录使原子替换失败");
    let geometry = anchored_pos(31, 47);
    s.set_deferred(&patch(json!({"overlayPosDeck": geometry})));
    s.flush_at(42);
    assert!(s.deferred_pending(), "失败的几何仍须由下一次 Flush 重试");
    assert!(s
        .issues()
        .iter()
        .any(|i| i.kind == StoreIssueKind::PersistFailed));

    std::fs::remove_dir(&file).expect("解除写入故障");
    // 没有另一条 set/set_deferred：备份或退出再次 Flush 就应写出此前的值。
    s.flush_at(43);
    assert!(!s.deferred_pending());
    assert!(s
        .issues()
        .iter()
        .all(|i| i.kind != StoreIssueKind::PersistFailed));
    let reopened = store_in(dir.path());
    assert_eq!(reopened.get("overlayPosDeck"), Some(&geometry));
}

/// 设置的三种存档问题经 `HsSettings` 进状态页：`store` 恒为 `settings`，`kind` 的线上字符串逐一锁住。
#[test]
fn settings_issues_reach_the_status_page_with_contract_kinds() {
    let wire = |s: &SettingsStore| -> Vec<(Value, Value)> {
        crate::settings_state::HsSettings::of(s)
            .issues
            .iter()
            .map(|i| {
                let v = serde_json::to_value(i).expect("序列化");
                (v["store"].clone(), v["kind"].clone())
            })
            .collect()
    };
    let dir = tempfile::tempdir().expect("临时目录");
    std::fs::write(dir.path().join("settings.json"), "{ not json").expect("写夹具");
    std::fs::create_dir(dir.path().join("settings.json.corrupt-1700000000000"))
        .expect("占住备份名");
    assert_eq!(
        wire(&store_in(dir.path())),
        [
            (json!("settings"), json!("corrupt")),
            (json!("settings"), json!("read-error")),
        ]
    );

    let dir = tempfile::tempdir().expect("临时目录");
    let mut s = store_in(dir.path());
    let file = dir.path().join("settings.json");
    std::fs::remove_file(&file).expect("删");
    std::fs::create_dir(&file).expect("占位目录：rename 必失败");
    s.set_deferred(&patch(json!({"overlayPosDeck": anchored_pos(3, 4)})));
    s.flush_at(42);
    assert_eq!(wire(&s), [(json!("settings"), json!("persist-failed"))]);
}

/// 数凭据后端写入次数（写与删都算）的 [`FileStore`] 包装。
#[derive(Debug)]
struct CountingSecrets {
    inner: FileStore,
    writes: std::sync::Arc<std::sync::atomic::AtomicUsize>,
}

impl CountingSecrets {
    fn count(&self) {
        self.writes
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }
}

impl SecretStore for CountingSecrets {
    fn get(&self, key: &str) -> Result<Option<String>, IntegrationError> {
        self.inner.get(key)
    }
    fn set(&self, key: &str, value: &str) -> Result<(), IntegrationError> {
        self.count();
        self.inner.set(key, value)
    }
    fn delete(&self, key: &str) -> Result<(), IntegrationError> {
        self.count();
        self.inner.delete(key)
    }
    fn backend(&self) -> &'static str {
        "counting"
    }
}

fn counting_store_in(
    dir: &std::path::Path,
) -> (
    SettingsStore,
    std::sync::Arc<std::sync::atomic::AtomicUsize>,
) {
    let writes = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let store = SettingsStore::load(
        dir.join("settings.json"),
        Box::new(CountingSecrets {
            inner: FileStore::in_dir(dir),
            writes: std::sync::Arc::clone(&writes),
        }),
        1_700_000_000_000,
    );
    (store, writes)
}

/// 保存设置只写 dirty 且值确实变了的密钥。以前每次 `set`（含几何合并写的 flush）
/// 都把两个密钥整份重写进凭据管理器——Windows 上每次都是一次 `CredWriteW`，还在 `Ctx` 锁内。
#[test]
fn saving_settings_only_rewrites_changed_secrets() {
    use std::sync::atomic::Ordering::SeqCst;
    let dir = tempfile::tempdir().expect("临时目录");
    {
        let (mut s, _) = counting_store_in(dir.path());
        s.set(&patch(
            json!({"twitchOauth": "oauth:abc", "obsPassword": "pw"}),
        ))
        .expect("写盘");
    }
    // 重新加载：两个密钥都在凭据后端里
    let (mut s, writes) = counting_store_in(dir.path());
    assert_eq!(s.text("twitchOauth"), "oauth:abc");
    assert_eq!(writes.load(SeqCst), 0, "加载不写凭据");

    // 1. 与密钥无关的补丁：一次都不该写
    s.set(&patch(json!({"showGrave": false}))).expect("写盘");
    assert_eq!(writes.load(SeqCst), 0, "非密钥补丁重写了凭据");
    // 几何合并写的 flush 同理
    s.set_deferred(&patch(json!({"overlayPosDeck": anchored_pos(3, 4)})));
    s.flush();
    assert_eq!(writes.load(SeqCst), 0, "几何 flush 重写了凭据");

    // 2. 密钥在补丁里但值没变：不写
    s.set(&patch(json!({"twitchOauth": "oauth:abc"})))
        .expect("写盘");
    assert_eq!(writes.load(SeqCst), 0, "值没变的密钥被重写");

    // 3. 真的变了：只写那一个
    s.set(&patch(json!({"twitchOauth": "oauth:new"})))
        .expect("写盘");
    assert_eq!(writes.load(SeqCst), 1);
    // 4. 清空：删一次；再清一次（已经是空）不再动后端
    s.set(&patch(json!({"obsPassword": ""}))).expect("写盘");
    assert_eq!(writes.load(SeqCst), 2);
    s.set(&patch(json!({"obsPassword": ""}))).expect("写盘");
    assert_eq!(writes.load(SeqCst), 2, "已空的密钥又删了一遍");

    // 落盘形态与读回都不受影响
    let v: Value = serde_json::from_str(
        &std::fs::read_to_string(dir.path().join("settings.json")).expect("读"),
    )
    .expect("合法 JSON");
    assert_eq!(v["twitchOauth"], json!("keyring:v1:twitchOauth"));
    assert_eq!(v["obsPassword"], json!(""));
    drop(s);
    let (again, _) = counting_store_in(dir.path());
    assert_eq!(again.text("twitchOauth"), "oauth:new");
    assert_eq!(again.text("obsPassword"), "");
}

/// 密钥先进凭据后端、`settings.json` 后写。文件写失败时后端要补回写入前的值——
/// 旧实现不补偿：内存回滚到旧值、同步缓存也还是旧值，之后任何一次成功保存都判「后端里已是
/// 这个值」而跳过重写，重启读到的是那条「保存失败」的新令牌。清空密钥同理。
#[test]
fn failed_settings_write_restores_the_secret_backend() {
    let dir = tempfile::tempdir().expect("临时目录");
    let file = dir.path().join("settings.json");
    {
        let mut s = store_in(dir.path());
        s.set(&patch(
            json!({"twitchOauth": "oauth:old", "obsPassword": "pw"}),
        ))
        .expect("写盘");
        // settings.json 被同名目录占住：原子写的 rename 必失败
        std::fs::remove_file(&file).expect("删文件");
        std::fs::create_dir(&file).expect("占位目录");
        assert!(s.set(&patch(json!({"twitchOauth": "oauth:new"}))).is_err());
        assert!(
            s.set(&patch(json!({"obsPassword": ""}))).is_err(),
            "清空也失败"
        );
        let backend = FileStore::in_dir(dir.path());
        assert_eq!(
            backend.get("twitchOauth").expect("读后端").as_deref(),
            Some("oauth:old"),
            "写失败后后端要补回旧值"
        );
        assert_eq!(
            backend.get("obsPassword").expect("读后端").as_deref(),
            Some("pw"),
            "清空失败后后端要补回旧值"
        );
        assert_eq!(s.text("twitchOauth"), "oauth:old", "内存已回滚");
        std::fs::remove_dir(&file).expect("移除占位");
        // 之后别的设置保存成功
        s.set(&patch(json!({"showGrave": false}))).expect("写盘");
    }
    let again = store_in(dir.path());
    assert_eq!(
        again.text("twitchOauth"),
        "oauth:old",
        "重启读到的是保存成功的值"
    );
    assert_eq!(again.text("obsPassword"), "pw");
}

/// 补偿写也失败的后端：第 `fail_from` 次起的写（含删）一律失败。
#[derive(Debug)]
struct FlakySecrets {
    inner: FileStore,
    calls: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    fail_from: std::sync::Arc<std::sync::atomic::AtomicUsize>,
}

impl FlakySecrets {
    fn admit(&self) -> Result<(), IntegrationError> {
        use std::sync::atomic::Ordering::SeqCst;
        let n = self.calls.fetch_add(1, SeqCst) + 1;
        if n >= self.fail_from.load(SeqCst) {
            return Err(IntegrationError::Secret {
                op: "set",
                detail: format!("第 {n} 次写被拒"),
            });
        }
        Ok(())
    }
}

impl SecretStore for FlakySecrets {
    fn get(&self, key: &str) -> Result<Option<String>, IntegrationError> {
        self.inner.get(key)
    }
    fn set(&self, key: &str, value: &str) -> Result<(), IntegrationError> {
        self.admit()?;
        self.inner.set(key, value)
    }
    fn delete(&self, key: &str) -> Result<(), IntegrationError> {
        self.admit()?;
        self.inner.delete(key)
    }
    fn backend(&self) -> &'static str {
        "flaky"
    }
}

/// 兜底：补偿写也失败时，把这个密钥从同步缓存里移除，下一次成功保存按内存值重写。
#[test]
fn uncompensated_secret_is_rewritten_by_the_next_save() {
    use std::sync::atomic::Ordering::SeqCst;
    use std::sync::Arc;
    let dir = tempfile::tempdir().expect("临时目录");
    let file = dir.path().join("settings.json");
    let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let fail_from = Arc::new(std::sync::atomic::AtomicUsize::new(usize::MAX));
    let mut s = SettingsStore::load(
        file.clone(),
        Box::new(FlakySecrets {
            inner: FileStore::in_dir(dir.path()),
            calls: Arc::clone(&calls),
            fail_from: Arc::clone(&fail_from),
        }),
        1_700_000_000_000,
    );
    s.set(&patch(json!({"twitchOauth": "oauth:old"})))
        .expect("写盘");
    std::fs::remove_file(&file).expect("删文件");
    std::fs::create_dir(&file).expect("占位目录");
    // 下一次写（新令牌）成功进后端，紧跟着的补偿写被拒
    fail_from.store(calls.load(SeqCst) + 2, SeqCst);
    assert!(s.set(&patch(json!({"twitchOauth": "oauth:new"}))).is_err());
    fail_from.store(usize::MAX, SeqCst);
    std::fs::remove_dir(&file).expect("移除占位");
    let before = calls.load(SeqCst);
    s.set(&patch(json!({"showGrave": false}))).expect("写盘");
    assert_eq!(
        calls.load(SeqCst),
        before + 1,
        "同步缓存已作废：按内存值重写一次"
    );
    drop(s);
    let again = store_in(dir.path());
    assert_eq!(again.text("twitchOauth"), "oauth:old");
}
