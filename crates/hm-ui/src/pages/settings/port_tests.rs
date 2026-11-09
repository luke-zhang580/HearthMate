//! 设置页逻辑的补充单测：本页其余原生单测没逐条覆盖的断言。
//! 只调本页已有的 `pub(super)` 纯函数（不改生产代码）。

use serde_json::{json, Map, Value};

use super::actions::{has_mode_snapshot, parse_int_prefix};
use super::rows::{fill_pct, range_label};

/// 滑杆已填段按 (value-min)/(max-min) 写 --fill，min / 中值 / max 分别为 0% / 50% / 100%
/// （`overlayOpacity` 的 0.4–1；中值 0.7 的浮点商是 49.999…，取整后仍须是 50%）；range 的百分比回显槽跟着值走
/// （0.6 → 60%）。
#[test]
fn range_fill_and_echo_follow_the_ts_points() {
    assert_eq!(fill_pct(0.4, 0.4, 1.0), "0%", "min 值应写 0%");
    assert_eq!(fill_pct(0.7, 0.4, 1.0), "50%", "中值应写 50%");
    assert_eq!(fill_pct(1.0, 0.4, 1.0), "100%", "max 值应写 100%");
    assert_eq!(
        range_label(0.6, None),
        "60%",
        "range 的百分比回显槽要跟着走"
    );
}

/// 整数步长数字框写的是数，不是字符串；清空不写 NaN：按整数前缀取数（`parse_int_prefix`），取不到为 `None`，
/// 由 `actions::on_change` 回落到行的出厂值（`default_value`）。
#[test]
fn number_box_parses_like_parse_int() {
    assert_eq!(parse_int_prefix("4455"), Some(4455), "数字框写的是数");
    assert_eq!(parse_int_prefix(""), None, "清空不写 NaN，回落出厂值");
}

/// 系统组「恢复上次设置」的可用态：旧格式槽位（`{"__kind": …}`）与无标记快照认不出、当空，按钮保持禁用（不论记的是
/// 哪一类）；`{"__v":2,…}` 槽位里有模式快照才可点。
#[test]
fn mode_restore_ignores_legacy_kind_slots() {
    let Value::Object(mut settings) =
        json!({ "uiMode": "expert", "showBgPanel": true, "skinAccent": "#000000" })
    else {
        unreachable!()
    };
    for legacy in [
        r##"{"__kind":"skin","skinAccent":"#112233"}"##,
        r#"{"__kind":"mode","showBgPanel":false}"#,
        r#"{"showBgPanel":false}"#,
    ] {
        assert!(!with_slot(&mut settings, legacy), "{legacy}");
    }
    assert!(with_slot(
        &mut settings,
        r#"{"__v":2,"mode":{"showBgPanel":false}}"#
    ));
}

/// 换上一份快照槽位后，系统组「恢复上次设置」可不可点。
fn with_slot(settings: &mut Map<String, Value>, raw: &str) -> bool {
    settings.insert("prevSettingsSnapshot".to_owned(), json!(raw));
    has_mode_snapshot(settings)
}
