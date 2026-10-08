//! 批 3 末删 TS 前的单测平移（r13 w3-test-port）：设置页 TS 用例里属于逻辑、本页原生单测还没逐条覆盖的断言。
//! 只调本页已有的 `pub(super)` 纯函数（不改生产代码）；逐条映射见 `impl/r13/reports/w3-test-port.md`。

use serde_json::{json, Map, Value};

use super::actions::{has_mode_snapshot, parse_int_prefix};
use super::rows::{fill_pct, range_label};

/// rendererSettingsRows「IR-E2-01：滑杆已填段按 (value-min)/(max-min) 写 --fill，min/中值/max 三点都不是缺省 50%」
/// （`overlayOpacity` 的 0.4–1；中值 0.7 的浮点商是 49.999…，取整后仍须是 50%）+「端到端：renderSettings 把 state 铺进
/// 生成的控件」的百分比回显槽（0.6 → 60%）。
#[test]
fn range_fill_and_echo_follow_the_ts_points() {
    assert_eq!(fill_pct(0.4, 0.4, 1.0), "0%", "min 值应写 0%");
    assert_eq!(fill_pct(0.7, 0.4, 1.0), "50%", "中值应写 50%");
    assert_eq!(fill_pct(1.0, 0.4, 1.0), "100%", "max 值应写 100%");
    assert_eq!(
        range_label(0.6, false),
        "60%",
        "range 的百分比回显槽要跟着走"
    );
}

/// rendererSettingsRows「bindDataSettings：…数字框写的是数，不是字符串；清空 → 回落到 data-setting-default，而不是写
/// NaN」：数字框按 `parseInt` 取数；取不到为 `None`，由 `actions::on_change` 回落到行的出厂值（`default_value`）。
#[test]
fn number_box_parses_like_parse_int() {
    assert_eq!(parse_int_prefix("4455"), Some(4455), "数字框写的是数");
    assert_eq!(parse_int_prefix(""), None, "清空不写 NaN，回落出厂值");
}

/// rendererSettingsSnapshot「IR-E-02：两个恢复入口按快照的 kind 各读各的」里系统组「恢复上次设置」的可用态，用该用例
/// 原样的**旧格式**槽位（`{"__kind": …}`；本页既有用例只测了 IR2-G-25 的 `{"__v":2,…}` 新格式）：槽位是皮肤快照时禁用，
/// 是模式快照时可点；IR-E-02 之前的无标记快照当空。
#[test]
fn mode_restore_reads_only_mode_snapshots_in_the_legacy_slot() {
    let Value::Object(mut settings) =
        json!({ "uiMode": "expert", "showBgPanel": true, "skinAccent": "#000000" })
    else {
        unreachable!()
    };
    assert!(
        !with_slot(
            &mut settings,
            r##"{"__kind":"skin","skinAccent":"#112233"}"##
        ),
        "槽位是 skin 快照，系统组恢复按钮应保持禁用"
    );
    assert!(
        with_slot(&mut settings, r#"{"__kind":"mode","showBgPanel":false}"#),
        "槽位是 mode 快照，系统组恢复按钮应可点"
    );
    assert!(
        !with_slot(&mut settings, r#"{"showBgPanel":false}"#),
        "IR-E-02 之前的无标记快照当空"
    );
}

/// 换上一份快照槽位后，系统组「恢复上次设置」可不可点。
fn with_slot(settings: &mut Map<String, Value>, raw: &str) -> bool {
    settings.insert("prevSettingsSnapshot".to_owned(), json!(raw));
    has_mode_snapshot(settings)
}

/// settingsSnapshotLimit「两处写快照都走 snapshotFitsLimit（不再按 json.length），超限时提示」：WASM 主窗两处写快照——
/// 外观预设 / 重置外观（`skin::skin_snapshot`，本地按契约 `compose_snapshot` + `PREV_SETTINGS_SNAPSHOT_MAX_BYTES` 拼）与
/// 模式切换（宿主 `set-ui-mode` 按净化上限拼，回包 `snapshotSkipped`）——都按 UTF-8 字节计上限，超限时提示
/// `toast.snapshotTooLarge`。与 TS 同为源码锁（两处都是带副作用的异步写入，原生单测里跑不到）。
#[test]
fn both_snapshot_writers_use_the_byte_limit_and_warn() {
    let skin = include_str!("skin.rs");
    assert!(
        skin.contains("compose_snapshot("),
        "外观快照没走 compose_snapshot"
    );
    assert!(
        skin.contains("PREV_SETTINGS_SNAPSHOT_MAX_BYTES"),
        "外观快照没按契约上限"
    );
    assert!(
        skin.contains("\"toast.snapshotTooLarge\""),
        "外观快照超限没有提示"
    );
    let mode = include_str!("../status_page/actions.rs");
    assert!(
        mode.contains("reply.snapshot_skipped"),
        "模式切换没读 snapshotSkipped"
    );
    assert!(
        mode.contains("\"toast.snapshotTooLarge\""),
        "模式切换快照超限没有提示"
    );
    for src in [skin, mode] {
        assert!(
            !src.contains("encode_utf16"),
            "按 UTF-16 码元计上限（IR-G1c-09 的旧错）"
        );
    }
}
