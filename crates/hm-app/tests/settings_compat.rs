//! 出厂设置快照。
//!
//! 夹具 `fixtures/factory-default-settings.json` 就是 [`default_settings_map`] 的落盘形态：过一遍
//! [`sanitize_stored_settings`]（整值写成整数），键序即 `AppSettings` 的声明顺序，也就是落盘顺序。
//! 改出厂值、加 / 删设置键之后重写夹具，再看 diff 是不是正好这次要改的那几项：
//!
//! ```text
//! HM_SETTINGS_BLESS=1 cargo test -p hm-app --test settings_compat
//! ```
//!
//! hm-ui 的「复位悬浮层布局」补丁与 hm-core 的契约往返也读这份夹具。

use std::path::Path;

use hm_app::settings::sanitize_stored_settings;
use hm_domain::settings_rules::default_settings_map;
use serde_json::{Map, Value};

const FIXTURE: &str = "tests/fixtures/factory-default-settings.json";

/// 出厂值的落盘形态。
fn factory_on_disk() -> Map<String, Value> {
    sanitize_stored_settings(&Value::Object(default_settings_map()))
}

/// 夹具与当前出厂值逐字节相同（含键序）；`HM_SETTINGS_BLESS=1` 时按当前出厂值重写夹具。
#[test]
fn fixture_is_the_factory_settings_snapshot() {
    let want =
        serde_json::to_string_pretty(&Value::Object(factory_on_disk())).expect("序列化") + "\n";
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(FIXTURE);
    if matches!(
        std::env::var("HM_SETTINGS_BLESS").as_deref(),
        Ok("1" | "true")
    ) {
        std::fs::write(&path, &want).unwrap_or_else(|e| panic!("写 {FIXTURE} 失败：{e}"));
        println!("── HM_SETTINGS_BLESS=1：{FIXTURE} 已按出厂值重写，不是一次对拍 ──");
        return;
    }
    let got = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("读 {FIXTURE} 失败：{e}"))
        .replace("\r\n", "\n");
    let diff = got
        .lines()
        .zip(want.lines())
        .enumerate()
        .find(|(_, (g, w))| g != w)
        .map_or_else(
            || {
                format!(
                    "行数不同：夹具 {}，出厂值 {}",
                    got.lines().count(),
                    want.lines().count()
                )
            },
            |(i, (g, w))| format!("第 {} 行：夹具 {g}，出厂值 {w}", i + 1),
        );
    assert!(
        got == want,
        "出厂值与夹具不一致（有意改出厂值就按模块头重写夹具）：{diff}"
    );
}

/// 几条产品口径单独点名：重写夹具时这里不跟着改就红，出厂值不会随一次重写悄悄漂走。
#[test]
fn factory_values_keep_the_product_decisions() {
    let rs = default_settings_map();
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
        89,
        "机制计数器 89 项（含奥秘触发、克苏恩技能、亡语召唤、随从耗蓝、Q17 前五批的 22 项与第十二轮的 5 项）"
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

/// 净化器不该把任何一项出厂值判为非法：否则夹具少了那一键，快照对拍照样是绿的。
#[test]
fn sanitizer_accepts_every_factory_value() {
    let factory = default_settings_map();
    let clean = factory_on_disk();
    let dropped: Vec<&String> = factory.keys().filter(|k| !clean.contains_key(*k)).collect();
    assert!(
        dropped.is_empty(),
        "这些出厂值过不了自己的校验器：{dropped:?}"
    );
}
