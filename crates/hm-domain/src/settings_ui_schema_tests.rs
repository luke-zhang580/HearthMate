//! `settings_ui_schema` 的表驱动测试：与 `SETTING_SCHEMA` / `SETTING_NUM_RANGES` / 枚举白名单 / 出厂值同源，
//! 并把行表的数值范围、依赖规则、普通模式平铺序、「显示内容」档位与「正在生效的专家设置」的期望值
//! 逐项写死对拍；另有设置行的结构断言。

use std::collections::{BTreeMap, BTreeSet};

use hm_contract::settings_ui::{
    deps_on, detail_level_of, detail_level_patch, expert_active_anchors, SettingAside,
    SettingControl, SettingGroup, SettingNormalWhen, SettingRowMode, SettingRowSchema,
    SettingSlotText, SettingsUiSchema,
};
use hm_contract::types::UiMode;
use serde_json::{json, Map, Value};

use super::{
    option_values, settings_ui_schema, Ctl, DEP_RULES, EXPERT_ACTIVE, HIDDEN_SETTING_KEYS,
    NORMAL_ORDER, ROWS,
};
use crate::settings_rules::{
    default_settings_map, setting_kind, SettingKind, SECRET_KEYS, SETTINGS_HOTKEY_KEYS,
    SETTING_NUM_RANGES, SETTING_SCHEMA, SUPPORTED_LANGS,
};

fn schema() -> SettingsUiSchema {
    settings_ui_schema()
}

fn row<'a>(schema: &'a SettingsUiSchema, id: &str) -> &'a SettingRowSchema {
    schema
        .rows
        .iter()
        .find(|r| r.id == id)
        .unwrap_or_else(|| panic!("缺行 #{id}"))
}

fn row_by_key<'a>(schema: &'a SettingsUiSchema, key: &str) -> Option<&'a SettingRowSchema> {
    schema.rows.iter().find(|r| r.key.as_deref() == Some(key))
}

/// 出厂设置之上叠一层（测依赖 / 档位用）。
fn settings_with(patch: Value) -> Map<String, Value> {
    let mut s = default_settings_map();
    if let Value::Object(p) = patch {
        for (k, v) in p {
            s.insert(k, v);
        }
    }
    s
}

/// 迁移之后新增的设置行，不参与旧版行结构对拍。
const NON_TS_ROWS: [&str; 16] = [
    "set-pool-scroll-binding",
    "set-detail-level",
    "set-expert-active",
    "set-ui-mode",
    "set-data-backup-row",
    "set-backup-quota",
    "set-save-replay-snippets",
    "set-overlay-counters-layout",
    "set-overlay-counters-hub-scale",
    "set-mulligan-linger",
    "set-arena-show-current-options",
    "set-show-board-play-order",
    "set-overlay-show-stats-change",
    "set-overlay-show-plagues-on-top",
    "set-sort-hand-by-zone-order",
    "set-opp-show-arena-legendary-buckets",
];

/* ─────────────────────────────── 键覆盖（表驱动） ─────────────────────────────── */

/// `SETTING_SCHEMA` 的每个键在设置页恰好一行，或登记在 `HIDDEN_SETTING_KEYS`（二者不兼得）；
/// 行上的键与登记表里的键都必须是 schema 里的键。新加一个设置键却没给它行、也没写明为什么不给，这里就红。
#[test]
fn every_schema_key_has_exactly_one_row_or_is_registered_hidden() {
    let schema = schema();
    let hidden: BTreeMap<&str, _> = HIDDEN_SETTING_KEYS.iter().copied().collect();
    assert_eq!(
        hidden.len(),
        HIDDEN_SETTING_KEYS.len(),
        "隐藏登记表有重复键"
    );
    let mut problems = Vec::new();
    for (key, _) in SETTING_SCHEMA {
        let rows = schema
            .rows
            .iter()
            .filter(|r| r.key.as_deref() == Some(*key))
            .count();
        let registered = hidden.contains_key(key);
        if !matches!((rows, registered), (1, false) | (0, true)) {
            problems.push(format!("{key}：{rows} 行、隐藏登记 {registered}"));
        }
    }
    for r in &schema.rows {
        if let Some(key) = &r.key {
            if setting_kind(key).is_none() {
                problems.push(format!("#{} 的键 {key} 不在 SETTING_SCHEMA", r.id));
            }
        }
    }
    for key in hidden.keys() {
        if setting_kind(key).is_none() {
            problems.push(format!("隐藏登记的 {key} 不在 SETTING_SCHEMA"));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    let with_key = schema.rows.iter().filter(|r| r.key.is_some()).count();
    assert_eq!(with_key + hidden.len(), SETTING_SCHEMA.len());
    assert_eq!(
        SETTING_SCHEMA.len(),
        129,
        "SETTING_SCHEMA 键数变了：先给新键行或隐藏登记"
    );
}

/// 旧版 74 行与迁移后新增行均保留，避免设置入口在调整布局时丢失。
#[test]
fn row_table_ports_all_ts_rows_plus_host_rows() {
    let schema = schema();
    assert_eq!(schema.rows.len(), 74 + NON_TS_ROWS.len());
    let ts_rows = schema
        .rows
        .iter()
        .filter(|r| !NON_TS_ROWS.contains(&r.id.as_str()))
        .count();
    assert_eq!(
        ts_rows, 74,
        "TS SETTING_ROWS 是 74 行（r15 U3 加 set-tray-resident、r15 R14 加 set-clipboard-notify）"
    );
    for id in NON_TS_ROWS {
        row(&schema, id);
    }
    // 普通模式搬行 / 深链靠的就是这些 id，抽查几个跨组的
    for id in [
        "set-lang",
        "set-overlay",
        "set-hotkey",
        "set-skin-base",
        "set-obs-password",
    ] {
        row(&schema, id);
    }
}

/// 行 id 与控件里的子 id（复位点 / 回显槽 / 清除 / 眼睛 / 按钮 / 缩略图）全页唯一；同组的行连续、组序同导航。
#[test]
fn ids_are_unique_and_groups_are_contiguous_in_nav_order() {
    let schema = schema();
    let mut ids = BTreeSet::new();
    let mut dup = Vec::new();
    let mut add = |id: &str| {
        if !ids.insert(id.to_string()) {
            dup.push(id.to_string());
        }
    };
    for r in &schema.rows {
        add(&r.id);
        for id in [&r.label_id, &r.hint_id].into_iter().flatten() {
            add(id);
        }
        match &r.control {
            SettingControl::Color {
                reset_id, hex_id, ..
            } => {
                add(reset_id);
                if let Some(hex) = hex_id {
                    add(hex);
                }
            }
            SettingControl::Text {
                browse: Some(b), ..
            } => add(&b.id),
            SettingControl::Image {
                pick,
                thumb_id,
                remove,
            } => {
                add(&pick.id);
                add(thumb_id);
                add(&remove.id);
            }
            SettingControl::Secret { eye_id, .. } => add(eye_id),
            SettingControl::Hotkey { clear_id, .. } => add(clear_id),
            SettingControl::Actions { buttons } => buttons.iter().for_each(|b| add(&b.id)),
            SettingControl::ExpertActive { view, .. } => add(&view.id),
            _ => {}
        }
    }
    assert!(dup.is_empty(), "重复 id：{dup:?}");

    let order: Vec<SettingGroup> = schema.groups.iter().map(|g| g.group).collect();
    assert_eq!(
        order,
        vec![
            SettingGroup::Appearance,
            SettingGroup::Overlay,
            SettingGroup::Modules,
            SettingGroup::Counters,
            SettingGroup::System,
            SettingGroup::Streamer,
            SettingGroup::Data,
        ]
    );
    let rank = |g: SettingGroup| order.iter().position(|x| *x == g).expect("组已登记");
    for pair in schema.rows.windows(2) {
        assert!(
            rank(pair[0].group) <= rank(pair[1].group),
            "#{} 与 #{} 的组序倒了（同组的行必须连续、组序同导航）",
            pair[0].id,
            pair[1].id
        );
    }
    // 组标题文案键与导航图标（index.html `.settings-nav` 原值）
    let nav: Vec<(&str, &str)> = schema
        .groups
        .iter()
        .map(|g| (g.label_key.as_str(), g.icon.as_str()))
        .collect();
    assert_eq!(
        nav,
        vec![
            ("settings.group.appearance", "i-palette"),
            ("settings.group.overlay", "i-layers"),
            ("settings.group.modules", "i-sliders"),
            ("settings.group.counters", "i-tier"),
            ("settings.group.system", "i-settings"),
            ("settings.group.streamer", "i-eye"),
            ("settings.group.data", "i-folder"),
        ]
    );
}

/* ─────────────────────────────── 控件与宿主口径同源 ─────────────────────────────── */

/// 滑杆 / 数字框的 min·max 即 `SETTING_NUM_RANGES`；step 与写死的期望值逐项对拍。
#[test]
fn numeric_controls_take_ranges_from_setting_num_ranges() {
    let schema = schema();
    // 期望值：(键, min, max, step)
    let ts: [(&str, f64, f64, f64); 9] = [
        ("skinBgMask", 0.3, 0.9, 0.05),
        ("skinBgBlur", 0.0, 20.0, 1.0),
        ("overlayOpacity", 0.4, 1.0, 0.02),
        // 用户 2026-11-06 裁定：上限 1.6 → 1.4
        ("overlayScale", 0.7, 1.4, 0.05),
        ("overlayCountersHubScale", 0.7, 1.4, 0.05),
        ("overlayFontScale", 0.85, 1.3, 0.05),
        ("turnSoundVolume", 0.1, 1.0, 0.05),
        ("httpOverlayPort", 1024.0, 65535.0, 1.0),
        // 用户 2026-10-11 裁定（备份占用上限）
        ("backupQuotaGb", 0.0, 200.0, 0.5),
    ];
    let mut seen = Vec::new();
    for r in &schema.rows {
        let (min, max, step) = match r.control {
            SettingControl::Range { min, max, step, .. }
            | SettingControl::Number { min, max, step, .. } => (min, max, step),
            _ => continue,
        };
        let key = r.key.as_deref().expect("数值行必有键");
        let (_, rmin, rmax, _) = SETTING_NUM_RANGES
            .iter()
            .find(|(k, ..)| *k == key)
            .unwrap_or_else(|| panic!("{key} 不在 SETTING_NUM_RANGES"));
        assert_eq!((min, max), (*rmin, *rmax), "{key} 的范围与宿主不同源");
        let want = ts
            .iter()
            .find(|(k, ..)| *k == key)
            .unwrap_or_else(|| panic!("{key} 不在 TS 对拍表"));
        assert_eq!(
            (min, max, step),
            (want.1, want.2, want.3),
            "{key} 与 TS 原值不一致"
        );
        seen.push(key.to_string());
    }
    assert_eq!(seen.len(), ts.len(), "数值行数与 TS 不一致：{seen:?}");
    // 数字框默认值即出厂值（9666），端口是整数键
    match &row(&schema, "set-http-overlay-port").control {
        SettingControl::Number { default_value, .. } => assert_eq!(*default_value, 9666.0),
        other => panic!("端口行不是数字框：{other:?}"),
    }
    assert!(SETTING_NUM_RANGES
        .iter()
        .any(|(k, _, _, integer)| *k == "httpOverlayPort" && *integer));
}

/// 下拉 / 分段的选项值与顺序即宿主净化表（枚举 / 白名单），文案表与之一一对应、不缺不多。
#[test]
fn option_controls_follow_enum_values_and_whitelists() {
    let mut checked = 0;
    for def in ROWS {
        let labels = match def.control {
            Ctl::Select(labels) | Ctl::Seg(labels) => labels,
            _ => continue,
        };
        let values = option_values(def.key);
        assert!(
            !values.is_empty(),
            "#{} 的键在宿主没有枚举 / 白名单",
            def.id
        );
        let label_values: Vec<&str> = labels.iter().map(|(v, _)| *v).collect();
        assert_eq!(
            label_values,
            values.to_vec(),
            "#{} 的文案表与宿主值域（同序）不一致",
            def.id
        );
        assert!(
            labels.iter().all(|(_, l)| !l.is_empty()),
            "#{} 有空文案键",
            def.id
        );
        checked += 1;
    }
    assert_eq!(checked, 13, "下拉 / 分段行数（5 分段 + 8 下拉）");
    // 构建结果与文案表一致（值来自宿主、文案按值查）
    let schema = schema();
    match &row(&schema, "set-arena-time").control {
        SettingControl::Select { options } => {
            let got: Vec<(&str, &str)> = options
                .iter()
                .map(|o| (o.value.as_str(), o.label_key.as_str()))
                .collect();
            assert_eq!(
                got,
                vec![
                    ("last-patch", "slice.last-patch"),
                    ("current-season", "slice.current-season"),
                    ("past-3", "slice.past-3"),
                    ("past-7", "slice.past-7"),
                    ("past-20", "slice.past-20"),
                ]
            );
        }
        other => panic!("竞技场时间窗不是下拉：{other:?}"),
    }
    match &row(&schema, "set-skin-base").control {
        SettingControl::Seg { options } => assert_eq!(
            options.iter().map(|o| o.value.as_str()).collect::<Vec<_>>(),
            vec!["dark", "light", "auto"]
        ),
        other => panic!("基底不是分段：{other:?}"),
    }
    for r in &schema.rows {
        if matches!(
            r.control,
            SettingControl::Seg { .. } | SettingControl::DetailLevel { .. }
        ) {
            assert_eq!(
                r.tag,
                hm_contract::settings_ui::SettingRowTag::Div,
                "#{} 为分段/档位控件，外层行必须是 div（不可用 label 包裹 radiogroup）",
                r.id
            );
        }
    }
}

/// 语言下拉 = `SUPPORTED_LANGS`，文案是自称；行对应 `lang` 键但写走 `set-lang`。
#[test]
fn lang_row_lists_supported_langs_with_native_names() {
    let schema = schema();
    let r = row(&schema, "set-lang");
    assert_eq!(r.key.as_deref(), Some("lang"));
    match &r.control {
        SettingControl::Lang { options } => {
            let got: Vec<(&str, &str)> = options
                .iter()
                .map(|o| (o.value.as_str(), o.label.as_str()))
                .collect();
            assert_eq!(got, vec![("zh-CN", "简体中文"), ("en-US", "English")]);
            assert_eq!(
                options.iter().map(|o| o.value.as_str()).collect::<Vec<_>>(),
                SUPPORTED_LANGS.to_vec()
            );
        }
        other => panic!("语言行不是 lang 控件：{other:?}"),
    }
}

/// 取色「恢复默认」= 出厂色；强调色带 6 个预设点。
#[test]
fn color_rows_reset_to_factory_colors() {
    let schema = schema();
    let defaults = default_settings_map();
    for (id, key, ts_reset, dots) in [
        ("set-skin-bg-color", "skinBgColor", "#f4f3ef", 0),
        ("set-skin-accent", "skinAccent", "#3568d4", 6),
    ] {
        match &row(&schema, id).control {
            SettingControl::Color {
                reset_color,
                dots: got,
                ..
            } => {
                assert_eq!(reset_color, ts_reset, "#{id} 的复位色与 TS 不一致");
                assert_eq!(Some(reset_color.as_str()), defaults[key].as_str());
                assert_eq!(got.len(), dots);
            }
            other => panic!("#{id} 不是取色：{other:?}"),
        }
    }
}

/// 热键行的键 = 宿主整组重注册的 7 个热键键（同序）；密钥行的键 = `SECRET_KEYS`。
#[test]
fn hotkey_and_secret_rows_cover_the_host_key_sets() {
    let schema = schema();
    let hotkeys: Vec<&str> = schema
        .rows
        .iter()
        .filter(|r| matches!(r.control, SettingControl::Hotkey { .. }))
        .filter_map(|r| r.key.as_deref())
        .collect();
    assert_eq!(
        hotkeys
            .iter()
            .filter(|&&key| key != hm_contract::hotkey::POOL_HOLD_SETTING)
            .copied()
            .collect::<Vec<_>>(),
        SETTINGS_HOTKEY_KEYS.to_vec()
    );
    assert!(hotkeys.contains(&hm_contract::hotkey::POOL_HOLD_SETTING));
    let secrets: Vec<&str> = schema
        .rows
        .iter()
        .filter(|r| matches!(r.control, SettingControl::Secret { .. }))
        .filter_map(|r| r.key.as_deref())
        .collect();
    assert_eq!(secrets, SECRET_KEYS.to_vec());
    // 令牌框关自动完成，OBS 密码不关
    match &row(&schema, "set-twitch-oauth").control {
        SettingControl::Secret {
            autocomplete_off, ..
        } => assert!(*autocomplete_off),
        other => panic!("{other:?}"),
    }
}

/* ─────────────────────────────── 依赖规则 ─────────────────────────────── */

/// 12 条依赖规则逐条写死对拍；布尔规则落在布尔键上，等值规则的值在宿主枚举值域里。
#[test]
fn dep_rules_port_the_twelve_ts_rules() {
    let schema = schema();
    let got: Vec<(&str, &str, Option<&str>)> = schema
        .dep_rules
        .iter()
        .map(|r| (r.id.as_str(), r.key.as_str(), r.equals.as_deref()))
        .collect();
    assert_eq!(
        got,
        vec![
            ("dep-overlay", "overlayEnabled", None),
            ("dep-obs", "obsEnabled", None),
            ("dep-twitch", "twitchEnabled", None),
            ("dep-http", "httpOverlayEnabled", None),
            ("dep-turn-sound", "turnSound", None),
            ("dep-cloud", "cloudStatsEnabled", None),
            ("dep-tray-resident", "trayResident", None),
            ("dep-tray", "minimizeToTray", None),
            ("dep-streamer", "streamerMode", None),
            ("dep-proxy-manual", "proxyMode", Some("manual")),
            ("dep-skin-color", "skinBgMode", Some("color")),
            ("dep-skin-image", "skinBgMode", Some("image")),
            ("dep-counters", "showCounters", None),
        ]
    );
    assert_eq!(DEP_RULES.len(), 13);
    for rule in &schema.dep_rules {
        match &rule.equals {
            None => assert_eq!(
                setting_kind(&rule.key),
                Some(SettingKind::Bool),
                "{}",
                rule.id
            ),
            Some(v) => {
                assert_eq!(
                    setting_kind(&rule.key),
                    Some(SettingKind::Enum),
                    "{}",
                    rule.id
                );
                assert!(
                    option_values(Some(rule.key.as_str())).contains(&v.as_str()),
                    "{}",
                    rule.id
                );
            }
        }
    }
}

/// 行上的依赖都是已登记规则，每条规则至少管一行（死规则 / 拼错的类名都红）。
#[test]
fn every_row_dependency_is_a_known_rule_and_every_rule_is_used() {
    let schema = schema();
    let known: BTreeSet<&str> = schema.dep_rules.iter().map(|r| r.id.as_str()).collect();
    let mut used = BTreeSet::new();
    for r in &schema.rows {
        for d in &r.deps {
            assert!(known.contains(d.as_str()), "#{} 挂了未登记的依赖 {d}", r.id);
            used.insert(d.as_str());
        }
    }
    assert_eq!(used, known, "有规则没管任何一行");
}

/// 嵌套依赖闭包：A 依赖键 k，而 k 自己那一行又依赖 D，则 A 的依赖必须写全 D（`deps_on` 不沿祖先链叠加，
/// 靠这条闭包保证「依赖行套依赖行时内层叠外层结论」）。
#[test]
fn nested_dependencies_are_closed_under_and() {
    let schema = schema();
    let mut nested = 0;
    for r in &schema.rows {
        for d in &r.deps {
            let rule = schema
                .dep_rules
                .iter()
                .find(|x| x.id == *d)
                .expect("已登记");
            let Some(parent) = row_by_key(&schema, &rule.key) else {
                continue;
            };
            for pd in &parent.deps {
                assert!(
                    r.deps.contains(pd),
                    "#{} 依赖 {}（#{}），而 #{} 依赖 {pd}：#{} 的依赖必须写全 {pd}",
                    r.id,
                    d,
                    parent.id,
                    parent.id,
                    r.id
                );
                nested += 1;
            }
        }
    }
    assert!(nested >= 1, "至少有回合音量这一处嵌套");
    assert_eq!(
        row(&schema, "set-turn-volume").deps,
        vec!["dep-turn-sound".to_string(), "dep-overlay".to_string()]
    );
}

/// 多依赖行取 AND：悬浮层关着、回合提示音开着时回合音量不可用。
#[test]
fn turn_volume_takes_and_of_overlay_and_turn_sound() {
    let schema = schema();
    let vol = &row(&schema, "set-turn-volume").deps;
    let on = |overlay: bool, sound: bool| {
        deps_on(
            vol,
            &schema.dep_rules,
            &settings_with(json!({ "overlayEnabled": overlay, "turnSound": sound })),
        )
    };
    assert!(!on(false, true), "悬浮层关着、提示音开着时回合音量仍可改");
    assert!(!on(true, false));
    assert!(on(true, true));
}

/// 各规则管住它该管的行：代理地址只在手动、纯色 / 底图两组按背景模式互斥、启动最小化随托盘、
/// 主播组三套子项随各自总开关。
#[test]
fn dep_rules_gate_the_rows_they_guard() {
    let schema = schema();
    let enabled = |id: &str, patch: Value| {
        deps_on(
            &row(&schema, id).deps,
            &schema.dep_rules,
            &settings_with(patch),
        )
    };
    assert!(!enabled("set-proxy-url", json!({ "proxyMode": "system" })));
    assert!(!enabled("set-proxy-url", json!({ "proxyMode": "direct" })));
    assert!(enabled("set-proxy-url", json!({ "proxyMode": "manual" })));
    assert!(enabled(
        "set-skin-bg-color",
        json!({ "skinBgMode": "color" })
    ));
    assert!(!enabled(
        "set-skin-bg-mask",
        json!({ "skinBgMode": "color" })
    ));
    assert!(!enabled(
        "set-skin-bg-color",
        json!({ "skinBgMode": "image" })
    ));
    for id in [
        "set-skin-bg-image-row",
        "set-skin-bg-mask",
        "set-skin-bg-blur",
        "set-skin-bg-fit",
    ] {
        assert!(enabled(id, json!({ "skinBgMode": "image" })), "#{id}");
    }
    assert!(!enabled(
        "set-start-minimized",
        json!({ "minimizeToTray": false })
    ));
    assert!(enabled(
        "set-start-minimized",
        json!({ "minimizeToTray": true })
    ));
    // 关窗最小化依赖托盘常驻
    assert!(!enabled("set-tray", json!({ "trayResident": false })));
    assert!(enabled("set-tray", json!({ "trayResident": true })));
    for (id, key) in [
        ("set-obs-url", "obsEnabled"),
        ("set-obs-password", "obsEnabled"),
        ("set-obs-allow-remote", "obsEnabled"),
        ("set-twitch-channel", "twitchEnabled"),
        ("set-twitch-nick", "twitchEnabled"),
        ("set-twitch-oauth", "twitchEnabled"),
        ("set-http-overlay-port", "httpOverlayEnabled"),
        ("set-streamer-mask-always", "streamerMode"),
        ("set-constructed-rank", "cloudStatsEnabled"),
        ("set-arena-time", "cloudStatsEnabled"),
    ] {
        assert!(
            !enabled(id, json!({ key: false })),
            "#{id} 在 {key}=false 时仍可用"
        );
        assert!(
            enabled(id, json!({ key: true })),
            "#{id} 在 {key}=true 时不可用"
        );
    }
    // 悬浮层组 / 模块组除总开关外全挂 dep-overlay（模块组 13 行、悬浮层组 17 行 + 档位行）
    for r in &schema.rows {
        let gated = matches!(r.group, SettingGroup::Overlay | SettingGroup::Modules)
            && r.id != "set-overlay"
            || matches!(
                r.id.as_str(),
                "set-opacity" | "set-scale" | "set-font-scale"
            );
        assert_eq!(
            r.deps.iter().any(|d| d.as_str() == "dep-overlay"),
            gated,
            "#{} 的 dep-overlay",
            r.id
        );
    }
    // 总开关自己不挂依赖
    for id in [
        "set-overlay",
        "set-obs-enabled",
        "set-twitch",
        "set-http-overlay",
    ] {
        assert!(row(&schema, id).deps.is_empty(), "#{id}");
    }
}

/* ─────────────────────────────── 普通模式 ─────────────────────────────── */

/// 普通模式平铺顺序写死对拍；`mode` 与平铺名单互相印证；条件行与换标签行逐项断言。
#[test]
fn normal_mode_layout_ports_normal_rows() {
    let schema = schema();
    assert_eq!(
        schema.normal_order,
        NORMAL_ORDER
            .iter()
            .map(|s| (*s).to_string())
            .collect::<Vec<_>>()
    );
    assert_eq!(
        NORMAL_ORDER.to_vec(),
        vec![
            "set-lang",
            "set-autolaunch",
            "set-tray-resident",
            "set-tray",
            "set-overlay",
            "set-clickthrough",
            "set-opacity",
            "set-scale",
            "set-detail-level",
            "set-hotkey",
            "set-pool-scroll-binding",
            "set-skin-base",
            "set-cloud-stats",
            "set-memory-reader",
            "set-updates",
            "set-save-replay-snippets",
            "set-data-backup-row",
            "set-backup-quota",
            "set-expert-active",
            "set-ui-mode",
        ]
    );
    assert_eq!(
        schema.normal_order.last().map(String::as_str),
        Some("set-ui-mode")
    );
    for r in &schema.rows {
        let listed = schema.normal_order.contains(&r.id);
        assert_eq!(
            r.mode != SettingRowMode::ExpertOnly,
            listed,
            "#{} 的 mode {:?} 与普通模式名单不符",
            r.id,
            r.mode
        );
    }
    let normal_only: Vec<&str> = schema
        .rows
        .iter()
        .filter(|r| r.mode == SettingRowMode::NormalOnly)
        .map(|r| r.id.as_str())
        .collect();
    assert_eq!(normal_only, vec!["set-detail-level", "set-expert-active"]);
    let conditional: Vec<(&str, SettingNormalWhen)> = schema
        .rows
        .iter()
        .filter_map(|r| r.normal_when.map(|w| (r.id.as_str(), w)))
        .collect();
    assert_eq!(
        conditional,
        vec![
            ("set-updates", SettingNormalWhen::UpdateSourceConfigured),
            ("set-expert-active", SettingNormalWhen::ExpertActive),
        ]
    );
    let relabel: Vec<(&str, &str)> = schema
        .rows
        .iter()
        .filter_map(|r| r.normal_label_key.as_deref().map(|k| (r.id.as_str(), k)))
        .collect();
    assert_eq!(
        relabel,
        vec![("set-skin-base", "settings.group.appearance")]
    );
    // 锁定悬浮层与内存读取在普通模式里有出口
    for id in ["set-clickthrough", "set-memory-reader"] {
        assert_eq!(row(&schema, id).mode, SettingRowMode::Both, "#{id}");
    }
}

/// 「显示内容」两档：简洁保留墓地 / 战棋面板 / 对手手牌标记，标准 = 普通模式补丁，
/// 档位不碰 showSession；出厂设置正好落在「标准」。
#[test]
fn detail_levels_port_ir_e_17() {
    let schema = schema();
    let SettingControl::DetailLevel { keys, levels } = &row(&schema, "set-detail-level").control
    else {
        panic!("显示内容行不是档位控件");
    };
    let ui_show: Vec<String> = crate::ui_mode::UI_MODE_SHOW_KEYS
        .iter()
        .filter(|k| **k != "showSession")
        .map(|k| (*k).to_string())
        .collect();
    assert_eq!(keys, &ui_show, "档位键 = show* 去掉 showSession");
    assert_eq!(keys.len(), 12);
    assert_eq!(
        levels.iter().map(|l| l.value.as_str()).collect::<Vec<_>>(),
        vec!["lite", "standard"]
    );
    let lite = detail_level_patch(keys, &levels[0]);
    for key in [
        "showGrave",
        "showBgPanel",
        "showOppHandMarkers",
        "showBoardPlayOrder",
    ] {
        assert_eq!(lite[key], json!(true), "简洁档关掉了 {key}");
    }
    for key in [
        "showOpponentPanel",
        "showSecrets",
        "showTimer",
        "showOppDeckGuess",
        "showEffects",
        "showPlayOrder",
        "showDiscover",
        "showCounters",
    ] {
        assert_eq!(lite[key], json!(false), "简洁档没关 {key}");
    }
    assert!(!lite.contains_key("showSession"), "档位不碰 showSession");
    let standard = detail_level_patch(keys, &levels[1]);
    let normal_patch = crate::ui_mode::ui_mode_show_patch(UiMode::Normal);
    let defaults = default_settings_map();
    for (key, on) in &normal_patch {
        assert_eq!(
            standard[*key],
            json!(on),
            "标准档 {key} 与普通模式补丁不一致"
        );
        assert_eq!(defaults[*key], json!(on), "出厂 {key} 与普通模式补丁不一致");
    }
    assert_eq!(standard.len(), crate::ui_mode::UI_MODE_SHOW_KEYS.len() - 1);
    let mut off: Vec<&str> = standard
        .iter()
        .filter(|(k, v)| **v == json!(true) && lite[k.as_str()] == json!(false))
        .map(|(k, _)| k.as_str())
        .collect();
    off.sort_unstable();
    assert_eq!(
        off,
        vec![
            "showOppDeckGuess",
            "showOpponentPanel",
            "showSecrets",
            "showTimer"
        ]
    );
    assert_eq!(detail_level_of(keys, levels, &defaults), Some("standard"));
    assert_eq!(
        detail_level_of(keys, levels, &settings_with(Value::Object(lite.clone()))),
        Some("lite")
    );
    // 逐个改出来的组合哪档都不命中（分段全不高亮，不假装命中）
    assert_eq!(
        detail_level_of(
            keys,
            levels,
            &settings_with(json!({ "showEffects": true, "showGrave": false }))
        ),
        None
    );
}

/// 「正在生效的专家设置」逐项写死对拍（15 项、表序、出厂值 = AppSettings::default()）；
/// 锚点就是那一项设置的行；出厂设置下一项都不算在生效。
#[test]
fn expert_active_entries_port_the_ts_table() {
    let schema = schema();
    let SettingControl::ExpertActive {
        summary_key,
        view,
        entries,
    } = &row(&schema, "set-expert-active").control
    else {
        panic!("专家设置行不是 expertActive 控件");
    };
    assert_eq!(summary_key, "settings.expertActive.hint");
    assert_eq!(view.id, "btn-expert-active-view");
    // 期望值：(键, 出厂值, 锚点)
    let ts: [(&str, bool, &str); 15] = [
        ("extraWindows", false, "set-extra-windows"),
        ("overlayHideWhenUnfocused", true, "set-hide-unfocused"),
        ("streamerMode", false, "set-streamer-mode"),
        ("streamerMaskAlways", false, "set-streamer-mask-always"),
        ("recordFriendlyMatches", true, "set-record-friendly"),
        ("autoDetectDeck", true, "set-autodetect"),
        ("clipboardWatch", false, "set-clipboard"),
        ("turnSound", false, "set-turn-sound"),
        ("obsEnabled", false, "set-obs-enabled"),
        ("twitchEnabled", false, "set-twitch"),
        ("httpOverlayEnabled", false, "set-http-overlay"),
        ("showEffects", false, "set-show-effects"),
        ("showPlayOrder", false, "set-show-playorder"),
        ("showDiscover", false, "set-show-discover"),
        ("showCounters", false, "set-show-counters"),
    ];
    let got: Vec<(&str, bool, &str)> = entries
        .iter()
        .map(|e| (e.key.as_str(), e.factory, e.anchor.as_str()))
        .collect();
    assert_eq!(got, ts.to_vec());
    assert_eq!(EXPERT_ACTIVE.len(), 15);
    for e in entries {
        let r = row(&schema, &e.anchor);
        assert_eq!(
            r.key.as_deref(),
            Some(e.key.as_str()),
            "锚点 #{} 不是 {} 的行",
            e.anchor,
            e.key
        );
        assert_eq!(
            r.mode,
            SettingRowMode::ExpertOnly,
            "#{} 在普通模式本来就露着",
            e.anchor
        );
        assert_eq!(setting_kind(&e.key), Some(SettingKind::Bool));
    }
    let defaults = default_settings_map();
    assert!(expert_active_anchors(entries, &defaults).is_empty());
    assert_eq!(
        expert_active_anchors(
            entries,
            &settings_with(json!({ "extraWindows": true, "autoDetectDeck": false }))
        ),
        vec!["set-extra-windows", "set-autodetect"]
    );
}

/* ─────────────────────────────── 夹带节点与个别行（rendererSettingsRows 平移） ─────────────────────────────── */

/// 夹带节点跟着行：模块组两条小标题 + 卡组面板说明、奥秘助手说明挂在开关行上、主播组三条提示、
/// 回合音量下的说明、模式开关行前的「引导」小标题；模糊行没有说明。
#[test]
fn asides_and_hints_sit_on_their_rows() {
    let schema = schema();
    let title = |k: &str| SettingAside::SectionTitle {
        label_key: k.to_string(),
    };
    let hint = |k: &str| SettingAside::Hint {
        label_key: k.to_string(),
    };
    let module_titles: Vec<&str> = schema
        .rows
        .iter()
        .filter(|r| r.group == SettingGroup::Modules)
        .flat_map(|r| r.before.iter())
        .filter_map(|a| match a {
            SettingAside::SectionTitle { label_key } => Some(label_key.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(
        module_titles,
        vec!["settings.modules.deckPanel", "settings.modules.oppBg"]
    );
    assert_eq!(
        row(&schema, "set-show-counters").before,
        vec![title("settings.modules.deckPanel"), hint("settings.hint3")]
    );
    let secrets = row(&schema, "set-show-secrets");
    assert_eq!(secrets.before, vec![title("settings.modules.oppBg")]);
    assert_eq!(secrets.hint_key.as_deref(), Some("settings.hint4"));
    assert_eq!(row(&schema, "set-skin-bg-blur").hint_key, None);
    assert_eq!(
        row(&schema, "set-streamer-mode").after,
        vec![
            hint("settings.streamerModeHint1"),
            hint("settings.streamerModeHint2"),
            hint("settings.streamerModeHint3"),
        ]
    );
    assert_eq!(
        row(&schema, "set-turn-volume").after,
        vec![hint("settings.hint2")]
    );
    assert_eq!(
        row(&schema, "set-ui-mode").before,
        vec![title("settings.group.guide")]
    );
    // 每个 hint3 / hint4 只出现一次
    let mut all_keys: Vec<&str> = Vec::new();
    for r in &schema.rows {
        all_keys.extend(r.hint_key.as_deref());
        for a in r.before.iter().chain(r.after.iter()) {
            if let SettingAside::Hint { label_key } = a {
                all_keys.push(label_key);
            }
        }
    }
    for k in ["settings.hint3", "settings.hint4"] {
        assert_eq!(all_keys.iter().filter(|x| **x == k).count(), 1, "{k}");
    }
}

/// 演示模式开关：落在数据组、挂 metaDemoMode、文案与说明齐备；好友对战行的标签 / 说明由页面现场填。
#[test]
fn data_group_rows_keep_their_shapes() {
    let schema = schema();
    let demo = row(&schema, "set-meta-demo-mode");
    assert_eq!(demo.group, SettingGroup::Data);
    assert_eq!(demo.key.as_deref(), Some("metaDemoMode"));
    assert_eq!(demo.label_key.as_deref(), Some("settings.metaDemoMode"));
    assert_eq!(demo.hint_key.as_deref(), Some("settings.metaDemoMode.tip"));
    assert_eq!(demo.control, SettingControl::Switch);
    let friendly = row(&schema, "set-record-friendly");
    assert_eq!(friendly.label_key, None);
    assert_eq!(
        friendly.label_id.as_deref(),
        Some("set-record-friendly-label")
    );
    assert_eq!(
        friendly.hint_id.as_deref(),
        Some("set-record-friendly-hint")
    );
    match &row(&schema, "set-data-backup-row").control {
        SettingControl::Actions { buttons } => assert_eq!(
            buttons.iter().map(|b| b.id.as_str()).collect::<Vec<_>>(),
            vec![
                "btn-settings-backup",
                "btn-settings-restore",
                "btn-settings-open-backups"
            ]
        ),
        other => panic!("备份行不是动作按钮：{other:?}"),
    }
    let mode = row(&schema, "set-ui-mode");
    assert_eq!(mode.key.as_deref(), Some("uiMode"));
    assert_eq!(mode.control, SettingControl::UiMode);
    assert_eq!(
        mode.hint_tip_key.as_deref(),
        Some("settings.uiModeHintMore")
    );
}

/// 文案键全部在两份 locales 里（行标签 / 说明 / ⓘ / 搜索别名 / 角标 / 夹带节点 / 选项 / 色点 / 按钮 / 档位 / 组标题）。
#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "夹具读仓库 locales/*.json 核对文案键（只在测试里，生产代码不碰文件系统）"
)]
fn every_i18n_key_exists_in_both_locales() {
    let schema = schema();
    let mut keys: BTreeSet<String> = BTreeSet::new();
    let mut add = |k: &str| {
        keys.insert(k.to_string());
    };
    for g in &schema.groups {
        add(&g.label_key);
    }
    add("settings.newBadge");
    for r in &schema.rows {
        for k in [
            &r.label_key,
            &r.hint_key,
            &r.hint_tip_key,
            &r.keywords_key,
            &r.badge_key,
            &r.normal_label_key,
        ]
        .into_iter()
        .flatten()
        {
            add(k);
        }
        for slot in [&r.label_text, &r.hint_text].into_iter().flatten() {
            add(&slot.key);
        }
        for a in r.before.iter().chain(r.after.iter()) {
            match a {
                SettingAside::SectionTitle { label_key } | SettingAside::Hint { label_key } => {
                    add(label_key)
                }
            }
        }
        match &r.control {
            SettingControl::Select { options } | SettingControl::Seg { options } => {
                options.iter().for_each(|o| add(&o.label_key));
            }
            SettingControl::Text { browse, .. } => browse.iter().for_each(|b| add(&b.label_key)),
            SettingControl::Color {
                reset_aria_key,
                dots,
                ..
            } => {
                add(reset_aria_key);
                dots.iter().for_each(|d| add(&d.aria_key));
            }
            SettingControl::Image { pick, remove, .. } => {
                add(&pick.label_key);
                add(&remove.label_key);
            }
            SettingControl::Secret { eye_aria_key, .. } => add(eye_aria_key),
            SettingControl::Hotkey {
                clear_label_key,
                placeholder_key,
                ..
            } => {
                add(clear_label_key);
                add(placeholder_key);
            }
            SettingControl::Actions { buttons } => buttons.iter().for_each(|b| add(&b.label_key)),
            SettingControl::DetailLevel { levels, .. } => {
                levels.iter().for_each(|l| add(&l.label_key));
            }
            SettingControl::ExpertActive {
                summary_key, view, ..
            } => {
                add(summary_key);
                add(&view.label_key);
            }
            _ => {}
        }
    }
    assert!(
        keys.len() >= 120,
        "只收集到 {} 个文案键，扫描面不作数",
        keys.len()
    );
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    for lang in ["zh-CN", "en-US"] {
        let dict: Map<String, Value> = serde_json::from_str(
            &std::fs::read_to_string(root.join(format!("locales/{lang}.json")))
                .expect("读 locales"),
        )
        .expect("解析 locales");
        let missing: Vec<&String> = keys
            .iter()
            .filter(|k| !dict.contains_key(k.as_str()))
            .collect();
        assert!(missing.is_empty(), "{lang} 缺文案键：{missing:?}");
    }
}

/// 回包整份经 JSON 往返不失真；抽查线上形状（hm-ui 按它反序列化）。
#[test]
fn schema_round_trips_and_keeps_the_wire_shape() {
    let schema = schema();
    let wire = serde_json::to_value(&schema).expect("序列化");
    assert_eq!(
        wire["rows"]
            .as_array()
            .and_then(|rows| rows.iter().find(|r| r["id"] == "set-opacity"))
            .map(|r| r["control"].clone()),
        Some(json!({ "kind": "range", "min": 0.4, "max": 1.0, "step": 0.02 }))
    );
    assert_eq!(
        wire["groups"][0],
        json!({ "group": "appearance", "labelKey": "settings.group.appearance", "icon": "i-palette" })
    );
    // 按 id 找（新增依赖规则会挪动下标）
    assert_eq!(
        wire["depRules"]
            .as_array()
            .and_then(|rules| rules.iter().find(|r| r["id"] == "dep-proxy-manual"))
            .cloned(),
        Some(json!({ "id": "dep-proxy-manual", "key": "proxyMode", "equals": "manual" }))
    );
    // 按值找（新增设置行会挪动下标）
    assert!(
        wire["normalOrder"]
            .as_array()
            .is_some_and(|order| order.iter().any(|id| id == "set-ui-mode")),
        "普通模式顺序表里要有 set-ui-mode"
    );
    let back: SettingsUiSchema = serde_json::from_value(wire).expect("读回");
    assert_eq!(back, schema);
}

/// 此前 hm-ui 通用行按行 id / 键名写死的四处改由表给，期望值写死对拍：
/// ① 页面现场填字的三个槽（好友对战的标签 / 说明、「没配更新源」说明）；② 「没配更新源」说明
/// 只在没配时露出（`hintHiddenWhen`）；③ 「检查更新」只在配了更新源时可用（`enabledWhen`）；④ 底图模糊的数值标签按 px
/// （只有 `skinBgBlur`）。每一项只出现在那几行上，其余行一律缺省（前端对各行一视同仁）。
#[test]
fn former_frontend_special_cases_live_in_the_table() {
    type Slot = Option<(&'static str, &'static str)>;
    // (行 id, 标签槽, 说明槽)：(文案键, 缺键回退句)
    let ts_slots: [(&str, Slot, Slot); 2] = [
        (
            "set-updates",
            None,
            Some((
                "settings.checkUpdates.noSource",
                "Update source not configured; this feature is unavailable",
            )),
        ),
        (
            "set-record-friendly",
            Some(("settings.recordFriendly", "Count friendly matches in stats")),
            Some((
                "settings.recordFriendlyHint",
                "When off, matches against friends are no longer recorded in stats",
            )),
        ),
    ];
    // 返回值借自入参：闭包推不出高阶生命周期（E0521 / lifetime may not live long enough），写成 fn
    fn pair(t: &Option<SettingSlotText>) -> Option<(&str, &str)> {
        t.as_ref().map(|t| (t.key.as_str(), t.fallback.as_str()))
    }
    let schema = schema();
    let mut px_rows = Vec::new();
    for r in &schema.rows {
        let want = ts_slots.iter().find(|(id, ..)| *id == r.id);
        assert_eq!(
            pair(&r.label_text),
            want.and_then(|w| w.1),
            "#{} 的标签槽文案",
            r.id
        );
        assert_eq!(
            pair(&r.hint_text),
            want.and_then(|w| w.2),
            "#{} 的说明槽文案",
            r.id
        );
        // 现场文案只填进槽（槽不挂 data-i18n）：与固定文案键二选一，且必有槽 id；有槽 id 的行必有一种文案
        if r.label_text.is_some() {
            assert!(r.label_key.is_none() && r.label_id.is_some(), "#{}", r.id);
        }
        if r.hint_text.is_some() {
            assert!(r.hint_key.is_none() && r.hint_id.is_some(), "#{}", r.id);
        }
        if r.label_id.is_some() {
            assert!(r.label_text.is_some(), "#{} 的标签槽没有文案", r.id);
        }
        if r.hint_id.is_some() {
            assert!(
                r.hint_text.is_some() || r.hint_key.is_some(),
                "#{} 的说明槽没有文案",
                r.id
            );
        }
        let gated = (r.id == "set-updates").then_some(SettingNormalWhen::UpdateSourceConfigured);
        assert_eq!(r.enabled_when, gated, "#{} 的可用条件", r.id);
        assert_eq!(r.hint_hidden_when, gated, "#{} 的说明槽显隐条件", r.id);
        if let SettingControl::Range { unit, .. } = &r.control {
            if unit.is_some() {
                px_rows.push(r.key.as_deref().unwrap_or_default());
            }
            assert!(
                unit.as_deref().is_none_or(|u| u == "px"),
                "#{} 的单位",
                r.id
            );
        }
    }
    assert_eq!(px_rows, ["skinBgBlur"], "TS PX_RANGE_KEYS");
    // 说明槽默认藏着（hintClass `hint hidden`），露不露由 hintHiddenWhen 接管
    assert_eq!(
        row(&schema, "set-updates").hint_class.as_deref(),
        Some("hint hidden")
    );
}

/// 源码锁白名单：K2 crate 级 lint（编排者 10-09 裁定）——跨工作区按钮 id 对拍（宿主 schema ↔ hm-ui `click_button` 分派），hm-domain 调不到 hm-ui；只读 hm-ui 设置页 `actions.rs` 与 `mod.rs` 两份；
/// 可替代的做法：hm-ui 抽 `fn button_of(id) -> Option<SettingsButton>`，宿主把 schema 按钮 id 导出成 JSON 向量给 hm-ui 用例读。
///
/// 风险：hm-ui 设置页按按钮 id 分派动作（`actions::click_button`），宿主改了表里的按钮 id 时前端不报错、
/// 按钮照样渲染却点了没反应。扫 hm-ui 的分派表：每个 `"btn-…" =>` 分支要么是表里某行的按钮（「浏览…」/ 底图选 · 移 /
/// 备份三件套 / 「查看」），要么是 hm-ui 照 index.html 手写的按钮（设置页 `mod.rs` 里有同名字面量）；表里的按钮也都接了。
#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "夹具读 hm-ui 设置页两份源码对拍按钮 id（只在测试里，生产代码不碰文件系统）"
)]
fn hm_ui_click_dispatch_ids_exist() {
    let schema = schema();
    let mut table: BTreeSet<String> = BTreeSet::new();
    for r in &schema.rows {
        match &r.control {
            SettingControl::Text {
                browse: Some(b), ..
            } => {
                table.insert(b.id.clone());
            }
            SettingControl::Image { pick, remove, .. } => {
                table.insert(pick.id.clone());
                table.insert(remove.id.clone());
            }
            SettingControl::Actions { buttons } => {
                table.extend(buttons.iter().map(|b| b.id.clone()));
            }
            SettingControl::ExpertActive { view, .. } => {
                table.insert(view.id.clone());
            }
            _ => {}
        }
    }
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../hm-ui/src/pages/settings");
    let read = |name: &str| std::fs::read_to_string(dir.join(name)).expect("读 hm-ui 设置页源码");
    let actions = read("actions.rs");
    let page = read("mod.rs");
    let body = actions
        .split("fn click_button(")
        .nth(1)
        .and_then(|b| b.split("\n}\n").next())
        .expect("hm-ui 设置页没有 click_button");
    let arms: Vec<&str> = body
        .lines()
        .filter_map(|l| l.trim().strip_prefix('"'))
        .filter_map(|l| l.split_once("\" =>"))
        .map(|(id, _)| id)
        .collect();
    assert!(arms.len() >= 10, "分派分支没扫到：{arms:?}");
    let unknown: Vec<&str> = arms
        .iter()
        .copied()
        .filter(|id| !table.contains(*id) && !page.contains(&format!("\"{id}\"")))
        .collect();
    assert!(
        unknown.is_empty(),
        "hm-ui 分派了表里与页面上都没有的按钮：{unknown:?}"
    );
    let unwired: Vec<&String> = table
        .iter()
        .filter(|id| !arms.contains(&id.as_str()))
        .collect();
    assert!(unwired.is_empty(), "表里的按钮 hm-ui 没接动作：{unwired:?}");
}

/// 「已改 n」的出厂值：按 `key` 写 `set-setting` 的控件都带上，值就是出厂设置里那一格；语言、模式、图片、密钥与
/// 不写设置的控件不带。
#[test]
fn factory_values_only_on_controls_written_by_key() {
    let s = schema();
    let defaults = default_settings_map();
    let mut carried = 0;
    for r in &s.rows {
        let by_key = matches!(
            r.control,
            SettingControl::Switch
                | SettingControl::Range { .. }
                | SettingControl::Number { .. }
                | SettingControl::Select { .. }
                | SettingControl::Seg { .. }
                | SettingControl::Text { .. }
                | SettingControl::Color { .. }
                | SettingControl::Hotkey { .. }
        );
        match r.key.as_deref() {
            Some(key) if by_key => {
                assert_eq!(r.factory.as_ref(), defaults.get(key), "{} 的出厂值", r.id);
                carried += usize::from(r.factory.is_some());
            }
            _ => assert_eq!(r.factory, None, "{} 不该带出厂值", r.id),
        }
    }
    assert!(carried >= 20, "带出厂值的行太少：{carried}");
    for key in SECRET_KEYS {
        if let Some(r) = row_by_key(&s, key) {
            assert_eq!(r.factory, None, "密钥行 {} 不带出厂值", r.id);
        }
    }
    let overlay = row_by_key(&s, "overlayEnabled").expect("悬浮层总开关行");
    assert_eq!(overlay.factory.as_ref(), defaults.get("overlayEnabled"));
}
