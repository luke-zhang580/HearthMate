//! 批 3 末删 TS 前的单测平移（r13 w3-test-port）：宿主设置 schema 与设置页元数据（`settings::ui_schema`）上，
//! `uiMode.test.ts` / `rendererSettingsRows.test.ts` / `settingsR5Dom.test.ts` 里还没被 `settings::ui_schema_tests`、
//! `onboarding::tests`、`settings::tests` 逐条覆盖的逻辑断言。逐条映射见 `impl/r13/reports/w3-test-port.md`。
//!
//! 表驱动守卫「`SETTING_SCHEMA` 每个键在设置页恰好一行，或登记为隐藏」已在
//! `settings::ui_schema_tests::every_schema_key_has_exactly_one_row_or_is_registered_hidden`，这里不重复。

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use hm_app::onboarding::{ui_mode_show_patch, NORMAL_MODULE_OFF, UI_MODE_SHOW_KEYS};
use hm_app::settings::ui_schema::{settings_ui_schema, HIDDEN_SETTING_KEYS};
use hm_app::settings::{
    default_settings_map, migrate_stored_settings, migrate_v2_to_v3, setting_enum_values,
    setting_kind, SettingKind, CURRENT_SETTINGS_VERSION, SETTING_SCHEMA,
};
use hm_core::settings_ui::{
    SettingAside, SettingControl, SettingGroup, SettingRowMode, SettingRowSchema, SettingRowTag,
    SettingsUiSchema,
};
use hm_core::types::UiMode;
use serde_json::{json, Map, Value};

/* ───────────────────────── 公共工具 ───────────────────────── */

/// 仓库根（`crates/hm-app` 向上两级）。
fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// 读仓库里的文本文件（统一换行，同 TS 用例的 `read`）。
fn read_repo(rel: &str) -> String {
    let text = std::fs::read_to_string(repo_root().join(rel))
        .unwrap_or_else(|e| panic!("读 {rel} 失败：{e}"))
        .replace("\r\n", "\n");
    assert!(
        text.len() > 200,
        "{rel} 内容异常（{} 字节），扫描不作数",
        text.len()
    );
    text
}

/// 读一份 locale（键 → 文案）。
fn locale(lang: &str) -> Map<String, Value> {
    serde_json::from_str(&read_repo(&format!("locales/{lang}.json"))).expect("locales 是 JSON 对象")
}

/// locale 里一条文案。
fn text<'a>(dict: &'a Map<String, Value>, key: &str) -> &'a str {
    dict.get(key)
        .and_then(Value::as_str)
        .unwrap_or_else(|| panic!("locale 缺 {key}"))
}

/// TS 侧 `defaultSettings('en-US')` 的产物（与 `settings_compat.rs` 同一份冻结夹具）。
fn ts_defaults() -> Map<String, Value> {
    serde_json::from_str(include_str!("fixtures/ts-default-settings.json"))
        .expect("夹具是 JSON 对象")
}

/// 数值按 f64 比较的 JSON 相等（`{"x":-1}` 与 `{"x":-1.0}` 相等，同 `settings_compat.rs`）。
fn value_eq(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(_), Value::Number(_)) => a.as_f64() == b.as_f64(),
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len()
                && x.iter()
                    .all(|(k, v)| y.get(k).is_some_and(|w| value_eq(v, w)))
        }
        _ => a == b,
    }
}

fn row<'a>(schema: &'a SettingsUiSchema, id: &str) -> &'a SettingRowSchema {
    schema
        .rows
        .iter()
        .find(|r| r.id == id)
        .unwrap_or_else(|| panic!("缺行 #{id}"))
}

/* ───────────────────────── uiMode.test ───────────────────────── */

/// uiMode.test「uiMode：默认值 / 迁移 / 枚举值已归 Rust 设置层」：TS 那条是读 `settings.rs` 原文的源码锁，这里按行为断言——
/// `uiMode` 是两值枚举键；v2→v3 迁移把老用户落到 expert（升级不得把习惯的完整界面悄悄砍简）；当前设置版本 3；
/// 全新安装是普通模式。
#[test]
fn ui_mode_setting_is_a_two_value_enum_and_old_files_land_on_expert() {
    assert_eq!(
        setting_kind("uiMode"),
        Some(SettingKind::Enum),
        "Rust SETTING_SCHEMA 缺 uiMode"
    );
    assert_eq!(
        setting_enum_values("uiMode"),
        Some(&["normal", "expert"][..]),
        "Rust 侧 uiMode 枚举值变了"
    );
    assert_eq!(CURRENT_SETTINGS_VERSION, 3);
    let mut raw = Map::new();
    migrate_v2_to_v3(&mut raw);
    assert_eq!(
        raw.get("uiMode"),
        Some(&json!("expert")),
        "v2→v3 迁移不再把老用户落到 expert"
    );
    let Value::Object(v2) = json!({ "settingsVersion": 2, "uiMode": "normal" }) else {
        unreachable!()
    };
    let migrated = migrate_stored_settings(&v2);
    assert!(migrated.migrated);
    assert_eq!(migrated.version, CURRENT_SETTINGS_VERSION);
    assert_eq!(
        migrated.data["uiMode"],
        json!("expert"),
        "老用户保持完整界面"
    );
    assert_eq!(
        default_settings_map()["uiMode"],
        json!("normal"),
        "全新安装是普通模式"
    );
}

/// uiMode.test「对手手牌标记层两档都出」的登记面：两个设置键在 SETTING_SCHEMA 里 kind 对；开关进模块开关全集、不进
/// NORMAL_MODULE_OFF、两档补丁都打开；设置页有开关行，位置键登记为隐藏（靠拖柄与「复位悬浮层布局」改）。
#[test]
fn opp_hand_markers_are_registered_on_every_surface() {
    assert_eq!(
        setting_kind("showOppHandMarkers"),
        Some(SettingKind::Bool),
        "Rust SETTING_SCHEMA 里 showOppHandMarkers 缺失或 kind 不是 Bool"
    );
    assert_eq!(
        setting_kind("overlayPosOppHandMarkers"),
        Some(SettingKind::PosPx),
        "Rust SETTING_SCHEMA 里 overlayPosOppHandMarkers 缺失或 kind 不是 PosPx"
    );
    assert!(
        UI_MODE_SHOW_KEYS.contains(&"showOppHandMarkers"),
        "标记层开关没进模块开关全集，两处模式补丁就覆盖不到它"
    );
    assert!(
        !NORMAL_MODULE_OFF.contains(&"showOppHandMarkers"),
        "普通模式补丁不得关掉对手手牌标记层（对局事实类）"
    );
    for mode in [UiMode::Normal, UiMode::Expert] {
        assert!(
            ui_mode_show_patch(mode)
                .iter()
                .any(|(key, on)| *key == "showOppHandMarkers" && *on),
            "{mode:?} 模式补丁没打开对手手牌标记层"
        );
    }
    let schema = settings_ui_schema();
    let marker = schema
        .rows
        .iter()
        .find(|r| r.key.as_deref() == Some("showOppHandMarkers"))
        .expect("设置页缺对手手牌标记开关行");
    assert_eq!(marker.group, SettingGroup::Modules);
    assert!(
        HIDDEN_SETTING_KEYS
            .iter()
            .any(|(key, _)| *key == "overlayPosOppHandMarkers"),
        "标记层位置键既没有行也没有隐藏登记"
    );
}

/* ───────────────────────── rendererSettingsRows ───────────────────────── */

/// rendererSettingsRows「D1-03：『复位悬浮层布局』补丁覆盖全部 overlayPos* / overlaySize* 键，值等于出厂值」的宿主半边：
/// 布局键取自 `SETTING_SCHEMA`（新位置键只登记在宿主也要红），与 TS 冻结夹具 `fixtures/ts-default-settings.json` 的布局键
/// 逐一相同，宿主出厂值与夹具值都等于复位值（位置键 `{-1,-1}`、尺寸键 `{w:280,h:-1}`）。补丁那半边在 hm-ui
/// `pages/settings/actions.rs` 的 `layout_reset_patch_covers_every_layout_key`：`layout_reset_patch()` 整份等于同一夹具的
/// 布局键与值。两段经夹具传递，等价于「补丁覆盖 `SETTING_SCHEMA` 的全部布局键、值等于出厂值」（A10：此前这里按原文读
/// hm-ui 私有函数 `layout_reset_patch` 的源码取键）。
#[test]
fn overlay_layout_keys_match_the_ts_fixture_with_factory_values() {
    let is_layout = |key: &str| key.starts_with("overlayPos") || key.starts_with("overlaySize");
    let layout: BTreeSet<&str> = SETTING_SCHEMA
        .iter()
        .map(|(key, _)| *key)
        .filter(|&key| is_layout(key))
        .collect();
    assert!(
        layout.len() >= 10,
        "只从 SETTING_SCHEMA 取到 {} 个布局键",
        layout.len()
    );
    let fixture = ts_defaults();
    let in_fixture: BTreeSet<&str> = fixture
        .keys()
        .map(String::as_str)
        .filter(|&key| is_layout(key))
        .collect();
    let missing: Vec<&str> = layout.difference(&in_fixture).copied().collect();
    assert!(
        missing.is_empty(),
        "TS 夹具缺这些布局键（hm-ui 复位补丁按夹具对拍，对手手牌标记层这类误拖后会复位不到）：{missing:?}"
    );
    let extra: Vec<&str> = in_fixture.difference(&layout).copied().collect();
    assert!(
        extra.is_empty(),
        "TS 夹具的布局键 SETTING_SCHEMA 里没有：{extra:?}"
    );
    // hm-ui 复位补丁的复位值：位置键一律 {-1,-1}；卡组面板尺寸 {w:280,h:-1}，对手面板宽「自动」{w:-1,h:-1}
    let pos = json!({ "x": -1, "y": -1 });
    let size = json!({ "w": 280, "h": -1 });
    let auto_size = json!({ "w": -1, "h": -1 });
    let defaults = default_settings_map();
    for key in &layout {
        let want = match *key {
            "overlaySizeOpp" => &auto_size,
            k if k.starts_with("overlaySize") => &size,
            _ => &pos,
        };
        let host = defaults.get(*key).expect("宿主默认值缺键");
        assert!(
            value_eq(host, want),
            "{key} 应复位为出厂值：出厂 {host}，复位 {want}"
        );
        let ts = fixture.get(*key).expect("TS 夹具缺键");
        assert!(
            value_eq(ts, want),
            "{key} 应复位为出厂值：TS 出厂 {ts}，复位 {want}"
        );
    }
}

/// rendererSettingsRows 的结构断言里，`ui_schema_tests` 还没逐项钉住的那部分（DOM 细节——子节点顺序、图标按钮类名、
/// tooltip 落地——由 w3-d2-main 截图对拍覆盖）：
/// - 「行骨架与旧手写 HTML 同形」：开关行是 label、挂悬浮层依赖类、标签 / 说明文案键照旧；
/// - 「各控件形态」：底图铺法下拉的选项带文案键；
/// - 「专用控件」：密钥带眼睛（aria 跟着语言走）、热键带清除、强调色 6 个预设点 + 复位、背景色没有预设点而有十六进制
///   回显槽、两个复位按钮的 aria 文案键；
/// - 「夹带节点」：IR2-E-20 删掉的常驻迁移提示没回到悬浮层组；
/// - 「端到端：深链能定位到生成出来的行」的数据面：深链目标是元数据里的行 id，假锚点不在。
#[test]
fn settings_rows_keep_their_ts_control_shapes() {
    let schema = settings_ui_schema();
    let extra = row(&schema, "set-extra-windows");
    assert_eq!(
        extra.tag,
        SettingRowTag::Label,
        "开关行是 <label>，点标签即切换"
    );
    assert_eq!(extra.control, SettingControl::Switch);
    assert!(
        extra.deps.iter().any(|d| d == "dep-overlay"),
        "依赖灰显类要留着"
    );
    assert_eq!(extra.label_key.as_deref(), Some("settings.extraWindows"));
    assert_eq!(extra.hint_key.as_deref(), Some("settings.extraWindowsHint"));
    match &row(&schema, "set-skin-bg-fit").control {
        SettingControl::Select { options } => assert_eq!(
            options
                .iter()
                .map(|o| (o.value.as_str(), o.label_key.as_str()))
                .collect::<Vec<_>>(),
            vec![
                ("cover", "skin.fitCover"),
                ("contain", "skin.fitContain"),
                ("tile", "skin.fitTile"),
            ]
        ),
        other => panic!("底图铺法不是下拉：{other:?}"),
    }
    match &row(&schema, "set-obs-password").control {
        SettingControl::Secret {
            eye_id,
            eye_aria_key,
            ..
        } => {
            assert_eq!(eye_id, "btn-obs-password-eye", "密钥行少了显示 / 隐藏按钮");
            assert_eq!(eye_aria_key, "a11y.toggleSecret", "aria 要跟着语言走（U2）");
        }
        other => panic!("OBS 密码不是密钥控件：{other:?}"),
    }
    match &row(&schema, "set-hotkey").control {
        SettingControl::Hotkey { clear_id, .. } => assert_eq!(clear_id, "btn-hotkey-clear"),
        other => panic!("热键行不是捕获框：{other:?}"),
    }
    match &row(&schema, "set-skin-accent").control {
        SettingControl::Color {
            reset_id,
            reset_aria_key,
            hex_id,
            dots,
            ..
        } => {
            assert_eq!(reset_id, "btn-skin-accent-reset");
            assert_eq!(reset_aria_key, "a11y.resetAccent");
            assert!(hex_id.is_none(), "强调色行没有十六进制回显槽");
            assert_eq!(dots.len(), 6, "强调色 6 个预设点");
        }
        other => panic!("强调色不是取色控件：{other:?}"),
    }
    match &row(&schema, "set-skin-bg-color").control {
        SettingControl::Color {
            reset_id,
            reset_aria_key,
            hex_id,
            dots,
            ..
        } => {
            assert_eq!(reset_id, "btn-skin-bg-color-reset");
            assert_eq!(reset_aria_key, "a11y.resetBgColor");
            assert_eq!(
                hex_id.as_deref(),
                Some("skin-bg-hex"),
                "背景色行少了十六进制回显槽"
            );
            assert!(dots.is_empty(), "背景色行没有预设点");
        }
        other => panic!("背景色不是取色控件：{other:?}"),
    }
    for r in schema
        .rows
        .iter()
        .filter(|r| r.group == SettingGroup::Overlay)
    {
        assert!(
            !r.before
                .iter()
                .chain(r.after.iter())
                .any(|a| matches!(a, SettingAside::Note { .. })),
            "#{} 前后又夹带了说明段落（IR2-E-20 已删常驻迁移提示）",
            r.id
        );
    }
    for id in ["set-obs-password", "set-memory-reader"] {
        row(&schema, id);
    }
    assert!(
        !schema.rows.iter().any(|r| r.id == "set-not-a-real-anchor"),
        "假锚点不该命中"
    );
}

/// rendererSettingsRows「端到端：普通模式把平铺行搬进平铺容器」的后半：内存读取行在普通模式也在（D-19），行上挂的说明键
/// 是 `settings.memoryReaderHint`，两份 locale 的正文不再是 C# 侧车时代的「需 .NET 编译 sidecar」，且说清它用于什么。
#[test]
fn memory_reader_row_is_in_normal_mode_with_a_current_hint() {
    let schema = settings_ui_schema();
    let mem = row(&schema, "set-memory-reader");
    assert_eq!(mem.mode, SettingRowMode::Both, "普通模式找不到关闭入口");
    assert_eq!(mem.hint_key.as_deref(), Some("settings.memoryReaderHint"));
    for lang in ["zh-CN", "en-US"] {
        let dict = locale(lang);
        let hint = text(&dict, "settings.memoryReaderHint");
        let lower = hint.to_lowercase();
        assert!(
            !lower.contains(".net") && !hint.contains("编译") && !lower.contains("sidecar"),
            "{lang} 说明仍是侧车时代的：{hint}"
        );
        assert!(
            hint.contains("竞技场") || hint.contains("Arena"),
            "{lang} 说明没讲它用于什么：{hint}"
        );
    }
}

/* ───────────────────────── settingsR5Dom / uiMode.test：显示内容两档 ───────────────────────── */

/// settingsR5Dom「拍板 IR-E-17：普通模式『简洁』保留战棋面板与对手手牌标记，说明如实列出关掉的项」的说明部分（档位
/// 补丁本身在 `ui_schema_tests::detail_levels_port_ir_e_17`）：行上的说明键是 `settings.overlayDensityHint`；按元数据算出
/// 「标准有、简洁没有」的每个模块，两份说明都点了名；两档都显示的墓地 / 战棋面板 / 手牌标记也写明。
/// 外加 uiMode.test「普通模式『显示内容』只有 简洁 / 标准」：「全部」档的文案键一并删掉、不留孤儿。
#[test]
fn detail_level_hint_names_what_minimal_hides_and_keeps() {
    let schema = settings_ui_schema();
    let detail = row(&schema, "set-detail-level");
    assert_eq!(
        detail.hint_key.as_deref(),
        Some("settings.overlayDensityHint")
    );
    let SettingControl::DetailLevel { keys, levels } = &detail.control else {
        panic!("显示内容行不是档位控件");
    };
    let level = |value: &str| {
        levels
            .iter()
            .find(|l| l.value == value)
            .unwrap_or_else(|| panic!("缺 {value} 档"))
    };
    let (lite, standard) = (level("lite"), level("standard"));
    let off: Vec<&str> = keys
        .iter()
        .filter(|k| standard.on.contains(*k) && !lite.on.contains(*k))
        .map(String::as_str)
        .collect();
    assert!(!off.is_empty(), "两档没有差别，扫描不作数");
    // 模块 → 两份说明里的叫法（TS 用例原表）
    let words: [(&str, &str, &str); 4] = [
        ("showOpponentPanel", "对手面板", "opponent panel"),
        ("showSecrets", "奥秘", "secrets"),
        ("showTimer", "回合计时", "turn timer"),
        ("showOppDeckGuess", "牌库推算", "deck guess"),
    ];
    let zh_dict = locale("zh-CN");
    let en_dict = locale("en-US");
    let zh = text(&zh_dict, "settings.overlayDensityHint");
    let en = text(&en_dict, "settings.overlayDensityHint");
    for key in &off {
        let (_, zh_word, en_word) = words
            .iter()
            .find(|(k, ..)| k == key)
            .unwrap_or_else(|| panic!("简洁档新关了 {key}：说明与本用例的叫法表都要补"));
        assert!(zh.contains(zh_word), "说明没写简洁档关掉的「{zh_word}」");
        assert!(en.contains(en_word), "英文说明没写 {en_word}");
    }
    for word in ["墓地", "战棋面板", "手牌标记"] {
        assert!(zh.contains(word), "说明没写两档都显示的「{word}」");
    }
    for word in ["graveyard", "Battlegrounds panel", "hand markers"] {
        assert!(en.contains(word), "英文说明没写两档都显示的 {word}");
    }
    for (lang, dict) in [("zh-CN", &zh_dict), ("en-US", &en_dict)] {
        assert!(
            !dict
                .keys()
                .any(|k| k.starts_with("settings.overlayDensity.all")),
            "{lang} 仍有孤儿档位文案"
        );
    }
}

/// uiMode.test「普通模式的搜索会告诉用户『还有 N 项在专家模式下』」的文案面（hm-ui 设置页脚注 `filter_note` 读这三把键；
/// 命中计数是 DOM 扫描，由截图对拍覆盖）+ settingsR5Dom「拍板 IR-E-04：『高级』开关整行删掉（HTML / CSS / 文案一起）」
/// 的文案面。
#[test]
fn settings_filter_note_keys_exist_and_retired_advanced_key_is_gone() {
    for lang in ["zh-CN", "en-US"] {
        let dict = locale(lang);
        for key in [
            "settings.filterMoreInExpert",
            "settings.filterSwitchExpert",
            "settings.filterEmpty",
        ] {
            assert!(dict.contains_key(key), "{lang} 缺 {key}");
        }
        assert!(
            !dict.contains_key("settings.advanced"),
            "{lang} 仍有「高级」文案"
        );
    }
}

/// 冒烟夹具导出（不进常规跑）：把宿主 `settings_ui_schema()` 的回包原样写到 `HM_SMOKE_SCHEMA_OUT`，交给
/// hm-browser / JS cascade-smoke 的 `HM_SMOKE_SETTINGS_SCHEMA`——WASM 设置页的行由宿主下发，替身没有这份回包时
/// 设置页几条冒烟只能记 SKIP。用法：`HM_SMOKE_SCHEMA_OUT=<路径> cargo test -p hm-app --test port_settings_schema
/// -- --ignored export_settings_ui_schema_for_smoke`。
///
/// 同目录顺带写 [`SMOKE_SKIN_VM_FILE`]（wp17 W-O6）：象牙预设 + 深色基底时宿主下发的 `AppState.skin`（与
/// `skin_vm::skin_shard` 同一份引擎）。悬浮层 / 独立面板窗的皮肤只认宿主下发的 VM、不按设置现算，冒烟光改帧里的
/// `skinPreset` / `skinBase` 量到的仍是夹具那套；hm-browser 按 `HM_SMOKE_SETTINGS_SCHEMA` 同目录找这份。
#[test]
#[ignore = "冒烟夹具导出，门禁按需跑"]
fn export_settings_ui_schema_for_smoke() {
    let out = std::env::var_os("HM_SMOKE_SCHEMA_OUT").expect("要设 HM_SMOKE_SCHEMA_OUT=<输出路径>");
    let wire = serde_json::to_string(&settings_ui_schema()).expect("序列化");
    std::fs::write(&out, wire).unwrap_or_else(|e| panic!("写 {out:?} 失败：{e}"));
    let skin_out = Path::new(&out).with_file_name(SMOKE_SKIN_VM_FILE);
    let skin = serde_json::to_string(&smoke_skin_vm_ivory_dark()).expect("序列化");
    std::fs::write(&skin_out, skin).unwrap_or_else(|e| panic!("写 {skin_out:?} 失败：{e}"));
}

/// W-O6 皮肤 VM 夹具的文件名（hm-browser `smoke/checks.rs` 的 `SKIN_VM_FILE` 同名）。
const SMOKE_SKIN_VM_FILE: &str = "skin-vm-ivory-dark.json";

/// 画廊点「象牙」写下的简单层键（hm-ui `gallery.rs` `preset_patch`：基底 / 强调色 / 底色随预设）再把基底改成深色——
/// 真机记录的那套组合；其余皮肤键取出厂值。hm-browser W-O6 推帧时设置里写同一组键（两边改动要同步）。
fn smoke_skin_vm_ivory_dark() -> hm_core::skin::SkinFrameVM {
    let settings = json!({
        "skinPreset": "ivory",
        "skinBase": "dark",
        "skinAccent": "#2468c4",
        "skinBgColor": "#f2f2f5",
    });
    let (inputs, opacity) = hm_app::skin_vm::skin_inputs(&settings);
    hm_core::skin::skin_frame_vm(&inputs, opacity)
}
