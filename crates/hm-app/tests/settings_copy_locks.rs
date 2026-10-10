//! 设置页行表 × 文案的源码锁（r15-css-locks；用户 2026-10-08 拍板 U4 = A）：TS 用例读的设置行表
//! （`CONTRACT_VECTORS.settingsUiRows`，ts_contract 生成的对拍向量，随批 5 删除）改读宿主真源
//! [`settings_ui_schema`]，文案读 `locales/*.json`。同族其余文本锁在 `xtask/src/locks/`（`cargo test -p xtask`）。
//!
//! | TS 用例 | 本文件 |
//! | --- | --- |
//! | `r7UiBUnits`「IR2-G-20：设置行说明 ≤60 字（宿主行表全部 78 行）；超出的细节有「更多说明」键且两种语言都在」 | [`ir2_g_20_setting_hints_at_most_60_chars`] |
//! | `r7UiBUnits`「IR2-G-20：带「实验」角标的行，标签里不再重复「实验性」」 | [`ir2_g_20_badged_labels_do_not_repeat_badge`] |
//! | `proxyPacHint`「IR2-D-02：「更多说明」两语种都在，写清 WPAD → PAC → 固定代理 → 直连与环境变量优先」 | [`ir2_d_02_proxy_hint_more_explains_order`] |
//! | `copyR7a`「IR2-D-12：「战棋时间窗」行的说明是时间窗自己的，不再借挂 MMR 的「无其它可选切片」」 | [`ir2_d_12_bg_time_slice_hint_is_its_own`] |

use std::path::{Path, PathBuf};

use hm_app::settings::ui_schema::settings_ui_schema;
use hm_core::settings_ui::{SettingControl, SettingRowSchema};
use regex::Regex;
use serde_json::{Map, Value};

/// 仓库根，运行期定位（同 xtask `util::repo_root`）：从 `CARGO_MANIFEST_DIR` 与当前目录向上找第一个同时含
/// `Cargo.toml` 与 `xtask/Cargo.toml` 的目录。
fn repo_root() -> PathBuf {
    fn is_root(dir: &Path) -> bool {
        dir.join("Cargo.toml").is_file() && dir.join("xtask").join("Cargo.toml").is_file()
    }
    let mut starts = Vec::new();
    if let Some(dir) = std::env::var_os("CARGO_MANIFEST_DIR").filter(|v| !v.is_empty()) {
        starts.push(PathBuf::from(dir));
    }
    starts.push(std::env::current_dir().expect("当前目录"));
    starts
        .iter()
        .find_map(|s| s.ancestors().find(|d| is_root(d)).map(Path::to_path_buf))
        .expect("找不到仓库根（同时含 Cargo.toml 与 xtask/Cargo.toml 的目录）")
}

/// 一份 locale（键 → 文案）。
fn locale(lang: &str) -> Map<String, Value> {
    let path = repo_root().join("locales").join(format!("{lang}.json"));
    let text =
        std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("读不到 {}：{e}", path.display()));
    serde_json::from_str(&text).expect("locales 是 JSON 对象")
}

/// `dict[key] ?? ''`。
fn text<'a>(dict: &'a Map<String, Value>, key: &str) -> &'a str {
    dict.get(key).and_then(Value::as_str).unwrap_or("")
}

/// 按码点计字数（中文一个字算一个）。
fn chars(s: &str) -> usize {
    s.chars().count()
}

/// 宿主设置行表（r15 起唯一来源）。
fn rows() -> Vec<SettingRowSchema> {
    settings_ui_schema().rows
}

/// r7UiBUnits「IR2-G-20：设置行说明 ≤60 字（宿主行表全部 78 行）；超出的细节有「更多说明」键且两种语言都在」
#[test]
fn ir2_g_20_setting_hints_at_most_60_chars() {
    let zh = locale("zh-CN");
    let en = locale("en-US");
    let rows = rows();
    let mut long = Vec::new();
    let mut keys = Vec::new();
    for row in &rows {
        let Some(hint) = row.hint_key.as_deref() else {
            continue;
        };
        keys.push(hint);
        let z = text(&zh, hint);
        assert!(!z.is_empty(), "zh-CN 缺 {hint}");
        assert!(!text(&en, hint).is_empty(), "en-US 缺 {hint}");
        if chars(z) > 60 {
            long.push(format!("{hint}（{}，{} 字）", row.id, chars(z)));
        }
        if let Some(tip) = row.hint_tip_key.as_deref() {
            assert!(!text(&zh, tip).is_empty(), "zh-CN 缺 {tip}");
            assert!(!text(&en, tip).is_empty(), "en-US 缺 {tip}");
        }
    }
    // NEW-ui-flow-02：TS 时代 index.html 手写的两行（专家模式开关、数据与备份）也在宿主行表里
    assert!(
        keys.contains(&"settings.uiModeHint") && keys.contains(&"settings.dataBackupHint"),
        "宿主行表扫描不全（{keys:?}），扫描不作数"
    );
    // 专家模式开关那一行的细节进了「更多说明」ⓘ
    assert_eq!(
        rows.iter()
            .find(|r| r.id == "set-ui-mode")
            .and_then(|r| r.hint_tip_key.as_deref()),
        Some("settings.uiModeHintMore"),
        "专家模式开关的细节没有进「更多说明」"
    );
    assert!(long.is_empty(), "这些设置行说明超过 60 字：{long:?}");
}

/// r7UiBUnits「IR2-G-20：带「实验」角标的行，标签里不再重复「实验性」」
#[test]
fn ir2_g_20_badged_labels_do_not_repeat_badge() {
    let zh = locale("zh-CN");
    let en = locale("en-US");
    let rows = rows();
    let badged: Vec<(&str, &str)> = rows
        .iter()
        .filter_map(|r| Some((r.label_key.as_deref()?, r.badge_key.as_deref()?)))
        .collect();
    assert!(!badged.is_empty(), "前提：至少一行带角标");
    for (label_key, badge_key) in badged {
        for dict in [&zh, &en] {
            let label = text(dict, label_key);
            let badge = text(dict, badge_key);
            assert!(
                !label.is_empty() && !badge.is_empty(),
                "{label_key} / {badge_key} 缺文案"
            );
            assert!(
                !label.to_lowercase().contains(&badge.to_lowercase()),
                "标签「{label}」又写了「{badge}」"
            );
        }
    }
}

/// proxyPacHint「IR2-D-02：「更多说明」两语种都在，写清 WPAD → PAC → 固定代理 → 直连与环境变量优先」
#[test]
fn ir2_d_02_proxy_hint_more_explains_order() {
    let rows = rows();
    let row = rows.iter().find(|r| r.key.as_deref() == Some("proxyMode"));
    assert_eq!(
        row.and_then(|r| r.hint_key.as_deref()),
        Some("settings.proxyHint")
    );
    assert_eq!(
        row.and_then(|r| r.hint_tip_key.as_deref()),
        Some("settings.proxyHintMore"),
        "代理行要挂「更多说明」"
    );
    let stale = Regex::new("不支持自动配置脚本|scripts? (?:are|is) not supported").expect("正则");
    for (lang, fallback) in [("zh-CN", "固定代理"), ("en-US", "falls back")] {
        let dict = locale(lang);
        let more = text(&dict, "settings.proxyHintMore");
        let manual = text(&dict, "settings.proxyMode.manual");
        assert!(!more.is_empty(), "{lang} 缺 settings.proxyHintMore");
        assert!(
            matches!((more.find("WPAD"), more.find("PAC")), (Some(w), Some(p)) if p > w),
            "{lang}：先写自动检测（WPAD）再写设置脚本（PAC）：{more}"
        );
        assert!(
            more.contains(fallback),
            "{lang}：要写明回落固定代理：{more}"
        );
        assert!(
            more.contains("HTTP_PROXY"),
            "{lang}：要写明环境变量优先：{more}"
        );
        assert!(
            !manual.is_empty() && more.contains(manual),
            "{lang}：要指向「{manual}」"
        );
        assert!(!stale.is_match(more), "{lang}：旧口径残留：{more}");
    }
}

/// copyR7a「IR2-D-12：「战棋时间窗」行的说明是时间窗自己的，不再借挂 MMR 的「无其它可选切片」」
#[test]
fn ir2_d_12_bg_time_slice_hint_is_its_own() {
    let rows = rows();
    let row = rows
        .iter()
        .find(|r| r.key.as_deref() == Some("bgTimeSlice"))
        .expect("SETTING_ROWS 里找不到 bgTimeSlice 行");
    assert_eq!(row.hint_key.as_deref(), Some("settings.bgTimeSliceHint"));
    let SettingControl::Select { options } = &row.control else {
        panic!("bgTimeSlice 行的控件不是 select：{:?}", row.control);
    };
    assert_eq!(options.len(), 3, "时间窗应有三个可选项");
    let zh = locale("zh-CN");
    let en = locale("en-US");
    let borrowed = Regex::new("(?i)无其它可选切片|no other slice").expect("正则");
    for dict in [&zh, &en] {
        let hint = text(dict, "settings.bgTimeSliceHint");
        assert!(!hint.is_empty(), "缺 settings.bgTimeSliceHint");
        assert!(
            !borrowed.is_match(hint),
            "时间窗说明仍借挂 MMR 的说明：{hint}"
        );
        assert!(hint.contains("mmr-100"), "时间窗说明没提 mmr-100：{hint}");
    }
    assert!(
        zh.get("settings.bgMmrHint").is_none(),
        "旧键已改名，不该留成孤儿"
    );
}
