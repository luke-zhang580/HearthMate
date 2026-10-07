//! 设置页宿主元数据（WASM 批 3，M-08，台账 `ir2/raw/C.md` §1.1）：行 / 控件 / 依赖规则 / 普通模式排布。
//!
//! 此前这些全在 TS：行元数据 `src/shared/settingsMeta.ts` 的 `SETTING_ROWS`（控件 / 分组 / 文案键 / 依赖类），
//! 依赖规则 `src/renderer/src/appSettings.ts` 的 `DEP_RULES`（11 条，一行多依赖取 AND），普通模式平铺
//! `NORMAL_ROWS` / `NORMAL_RELABEL` / `normalRowWanted`，以及两条只在普通模式出现的行（「显示内容」档位、
//! 「正在生效的专家设置」）。宿主 `hm-app::settings::ui_schema` 按本模块的类型填表——数值范围取
//! `SETTING_NUM_RANGES`、选项值域取 `setting_enum_values` / 白名单、数字框默认值与「专家设置出厂值」取
//! `AppSettings::default()`、档位取 `uiModeShowPatch(normal)`，与 `SETTING_SCHEMA` 同源——经类型化命令
//! `get-settings-ui-schema` 一次下发（静态数据，不进帧、不进设置分片）。
//!
//! 除纯类型外，这里还放 hm-ui 设置页直接调的几个**纯函数**（无 IO、只读设置的 JSON 映射）：依赖求值
//! [`dep_rule_on`] / [`deps_on`]（多依赖取 AND，IR-G1c-08）、档位判定 [`detail_level_of`] / 档位补丁
//! [`detail_level_patch`]、[`expert_active_anchors`]。它们要在 wasm 里随本地乐观值即时重算（点开关后
//! 依赖行立刻灰 / 亮），不能等宿主回帧；宿主侧的单测调同一份。设置以 `serde_json::Map` 传入：hm-ui 每次
//! 渲染把 `AppSettings` 序列化一次即可，规则按键名取值，不必为每条规则写一个字段访问器。
//!
//! 控件 id / 文案键一个都不改（深链、普通模式搬行、搜索、截图对拍全按它们走），见各字段说明。

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// 本模块结构体共用的 derive 组合（同 `types.rs` 的 `contract!`）。
macro_rules! settings_ui_contract {
    ($(#[$meta:meta])* pub struct $name:ident { $($body:tt)* }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
        #[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
        #[cfg_attr(feature = "ts-export", ts(optional_fields))]
        #[serde(rename_all = "camelCase")]
        pub struct $name { $($body)* }
    };
}

/// 字面量枚举共用的 derive 组合（线上即 camelCase 字面量）。
macro_rules! settings_ui_literal {
    ($(#[$meta:meta])* pub enum $name:ident { $($body:tt)* }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
        #[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
        #[serde(rename_all = "camelCase")]
        pub enum $name { $($body)* }
    };
}

settings_ui_literal! {
    /// 设置页折叠组（TS `SettingGroup`）；[`SettingsUiSchema::groups`] 的顺序即左侧导航顺序。
    pub enum SettingGroup {
        #[default]
        Appearance,
        Overlay,
        Modules,
        /// 计数器三态表（本组没有通用行，表格由 w3-host-counters 的宿主口径另出）
        Counters,
        System,
        Streamer,
        Data,
    }
}

settings_ui_literal! {
    /// 行根标签（TS `SettingRowMeta.tag`）：点击目标唯一的行用 `label`（点标签即切开关），分段 / 多按钮行用 `div`。
    pub enum SettingRowTag {
        #[default]
        Label,
        Div,
    }
}

settings_ui_literal! {
    /// 这一行在哪种界面模式下露出（TS `NORMAL_ROWS` 与「普通模式专属行」）。
    ///
    /// 专家模式按组折叠铺全部 `expertOnly` + `both` 行；普通模式只按 [`SettingsUiSchema::normal_order`]
    /// 平铺 `both` + `normalOnly` 行（折叠组与导航整体退场）。
    pub enum SettingRowMode {
        /// 只在专家模式的折叠组里
        #[default]
        ExpertOnly,
        /// 专家模式在组里、普通模式搬进平铺
        Both,
        /// 只在普通模式平铺里（「显示内容」档位、「正在生效的专家设置」）
        NormalOnly,
    }
}

settings_ui_literal! {
    /// 普通模式平铺里**按条件**出现的行（TS `normalRowWanted` / `normalRow`）。
    pub enum SettingNormalWhen {
        /// 只在本构建配置了更新源时出（`hs.updateSourceConfigured`，IR2-G-15：出厂构建不放一行死开关）
        #[default]
        UpdateSourceConfigured,
        /// 只在有专家设置偏离出厂值时出（[`expert_active_anchors`] 非空，IR2-D-13）
        ExpertActive,
    }
}

settings_ui_literal! {
    /// 行前后说明段落的色调（TS `SettingAside` 的 `note.tone`）。
    pub enum SettingNoteTone {
        #[default]
        Info,
        Warn,
    }
}

settings_ui_literal! {
    /// 行内按钮的样式档（TS 的 `btn secondary` / `btn ghost` / `btn danger`）。
    pub enum SettingButtonVariant {
        #[default]
        Secondary,
        Ghost,
        Danger,
    }
}

settings_ui_contract! {
    /// 一个折叠组：导航按钮与组标题共用文案键，图标是 `icons.svg` 的 symbol id。
    pub struct SettingGroupSchema {
        pub group: SettingGroup,
        pub label_key: String,
        pub icon: String,
    }
}

settings_ui_contract! {
    /// 下拉 / 分段控件的一个选项（值域与宿主净化同源，见模块头）。
    pub struct SettingOption {
        pub value: String,
        pub label_key: String,
    }
}

settings_ui_contract! {
    /// 语言下拉的一个选项：文案是各语言的自称，不翻译。
    pub struct SettingLangOption {
        pub value: String,
        pub label: String,
    }
}

settings_ui_contract! {
    /// 取色行的一个预设色点。
    pub struct SettingColorDot {
        pub color: String,
        pub aria_key: String,
    }
}

settings_ui_contract! {
    /// 行内的一个动作按钮（「浏览…」、底图选择 / 移除、备份三件套、「查看」）。
    pub struct SettingButton {
        pub id: String,
        pub label_key: String,
        /// 图标 symbol id；缺省 = 纯文字按钮
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub icon: Option<String>,
        pub variant: SettingButtonVariant,
    }
}

/// 行前后夹带的小标题 / 说明段落（TS `SettingAside`），跟着行一起生成才不会走散。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum SettingAside {
    SectionTitle {
        label_key: String,
    },
    Note {
        tone: SettingNoteTone,
        label_key: String,
    },
    Hint {
        label_key: String,
    },
}

settings_ui_contract! {
    /// 「显示内容」的一档（普通模式专属行，TS `DETAIL_ON` / `DETAIL_LABELS`）。
    pub struct SettingDetailLevel {
        pub value: String,
        pub label_key: String,
        /// 这一档打开的键（其余档位键一律关）
        pub on: Vec<String>,
    }
}

settings_ui_contract! {
    /// 「正在生效的专家设置」的一项（TS `EXPERT_ACTIVE`）：值偏离出厂值即算在生效。
    pub struct SettingExpertActiveEntry {
        pub key: String,
        /// 出厂值（宿主取 `AppSettings::default()`）
        pub factory: bool,
        /// 那一项设置行的锚点 id（「查看」就地露出它）
        pub anchor: String,
    }
}

/// 一行的控件形态（TS `SettingControl`，按 `kind` 区分）。
///
/// 写回方式由形态决定：`switch` / `range` / `number` / `select` / `text` / `seg` / `color` / `secret` /
/// `hotkey` 按行的 `key` 走 `set-setting`；`lang` 走 `set-lang`；`image` 走 `skin-pick-image` /
/// `skin-remove-image`；`uiMode` 走 `set-ui-mode`；`detailLevel` 一次写档位的全部键（[`detail_level_patch`]）；
/// `actions` / `expertActive` 不写设置。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(optional_fields))]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum SettingControl {
    /// 开关（checkbox）
    #[default]
    Switch,
    /// 滑杆 + 数值回显槽（`<id>-v`）；min / max 即宿主 `SETTING_NUM_RANGES`
    Range { min: f64, max: f64, step: f64 },
    /// 数字框；min / max 即宿主 `SETTING_NUM_RANGES`，默认值即出厂值
    Number {
        min: f64,
        max: f64,
        step: f64,
        default_value: f64,
    },
    /// 下拉；选项值域即宿主净化的枚举 / 白名单（同序）
    Select { options: Vec<SettingOption> },
    /// 文本框（可带占位与右侧「浏览…」按钮）
    Text {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        placeholder: Option<String>,
        #[serde(default)]
        autocomplete_off: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        browse: Option<SettingButton>,
    },
    /// 语言下拉（不是 `set-setting` 键，走 `set-lang`；选项文案不翻译）
    Lang { options: Vec<SettingLangOption> },
    /// 分段单选（`role=radiogroup`）
    Seg { options: Vec<SettingOption> },
    /// 取色器 + 预设色点 + 「恢复默认」图标按钮
    Color {
        reset_id: String,
        reset_color: String,
        reset_aria_key: String,
        /// 取色器右侧的十六进制回显槽（只有背景色行有）
        #[serde(default, skip_serializing_if = "Option::is_none")]
        hex_id: Option<String>,
        #[serde(default)]
        dots: Vec<SettingColorDot>,
    },
    /// 底图：选择 / 缩略图 / 移除三件套（行根挂行 id）
    Image {
        pick: SettingButton,
        thumb_id: String,
        remove: SettingButton,
    },
    /// 密钥：password + 「显示 / 隐藏」眼睛
    Secret {
        eye_id: String,
        eye_aria_key: String,
        #[serde(default)]
        autocomplete_off: bool,
    },
    /// 热键捕获框（只读）+ 清除按钮
    Hotkey {
        clear_id: String,
        clear_label_key: String,
        placeholder_key: String,
    },
    /// 普通 / 专家模式开关（勾上 = 专家），写走 `set-ui-mode`
    UiMode,
    /// 一排动作按钮（不写设置）
    Actions { buttons: Vec<SettingButton> },
    /// 「显示内容」档位（普通模式专属）：分段，点一档按 [`detail_level_patch`] 一次写 `keys` 全部
    DetailLevel {
        keys: Vec<String>,
        levels: Vec<SettingDetailLevel>,
    },
    /// 「正在生效的专家设置」（普通模式专属）：说明按条数取复数文案，「查看」就地露出那些行
    ExpertActive {
        summary_key: String,
        view: SettingButton,
        entries: Vec<SettingExpertActiveEntry>,
    },
}

settings_ui_contract! {
    /// 设置页的一行（TS `SettingRowMeta`，外加手写的模式开关行 / 备份行与两条普通模式专属行）。
    pub struct SettingRowSchema {
        /// 控件（或行根）的 DOM id，深链 / 普通模式平铺 / 搜索定位的锚点
        pub id: String,
        /// 这一行展示 / 写入的 AppSettings 键；缺省 = 不对应单个键
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub key: Option<String>,
        pub group: SettingGroup,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub label_key: Option<String>,
        /// 标签槽 id：没有固定文案键、由页面现场填字的行（好友对战）
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub label_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub hint_key: Option<String>,
        /// 说明槽 id：由页面现场填字或现场显隐的说明
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub hint_id: Option<String>,
        /// 说明槽的附加 CSS 类（照抄 TS，如 `hint` / `hint hidden`）
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub hint_class: Option<String>,
        /// 「更多说明」ⓘ 的文案键（IR2-G-20）
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub hint_tip_key: Option<String>,
        /// 竖排（标签在上、控件占满一行）
        #[serde(default)]
        pub col: bool,
        /// 依赖规则 id（同时是 CSS 类名），全部成立才可用（取 AND，见 deps_on）
        #[serde(default)]
        pub deps: Vec<String>,
        pub tag: SettingRowTag,
        /// 「本版本新增」角标与过滤用的版本号
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub new_in: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub badge_key: Option<String>,
        /// 搜索别名的文案键（值是空格分隔的别名串）
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub keywords_key: Option<String>,
        pub control: SettingControl,
        #[serde(default)]
        pub before: Vec<SettingAside>,
        #[serde(default)]
        pub after: Vec<SettingAside>,
        pub mode: SettingRowMode,
        /// 普通模式平铺里换用的标签文案键（离开组就没了上下文的行）
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub normal_label_key: Option<String>,
        /// 普通模式平铺里按条件出现
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub normal_when: Option<SettingNormalWhen>,
    }
}

settings_ui_contract! {
    /// 一条依赖规则（TS `DEP_RULES` 的一项）：`equals` 缺省 = 布尔键为真；给出 = 字符串键等于该值。
    pub struct SettingDepRule {
        /// 规则 id，同时是挂在依赖行上的 CSS 类名
        pub id: String,
        pub key: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub equals: Option<String>,
    }
}

settings_ui_contract! {
    /// `get-settings-ui-schema` 的成功回包：整张设置页的宿主元数据（静态，打开设置页时取一次）。
    pub struct SettingsUiSchema {
        /// 导航顺序
        pub groups: Vec<SettingGroupSchema>,
        /// 专家模式的页面顺序（同组的行连续）
        pub rows: Vec<SettingRowSchema>,
        pub dep_rules: Vec<SettingDepRule>,
        /// 普通模式平铺的行 id 顺序（模式开关行固定收尾）
        pub normal_order: Vec<String>,
    }
}

/* ───────────────────────────── 纯函数（hm-ui 与宿主共用） ───────────────────────────── */

/// JS 的 `Boolean(value)`，只用于布尔设置键：缺键 / 非布尔一律当关。
fn flag(settings: &Map<String, Value>, key: &str) -> bool {
    settings.get(key).and_then(Value::as_bool).unwrap_or(false)
}

/// 一条依赖规则在给定设置下是否成立（TS `DEP_RULES[i].on(s)`）。
#[must_use]
pub fn dep_rule_on(rule: &SettingDepRule, settings: &Map<String, Value>) -> bool {
    match &rule.equals {
        None => flag(settings, &rule.key),
        Some(want) => settings.get(&rule.key).and_then(Value::as_str) == Some(want.as_str()),
    }
}

/// 一行（或一块挂着依赖类的区域）可不可用：`deps` 里每条规则都成立才可用（IR-G1c-08：取 AND——此前按
/// 规则顺序逐条写、后写覆盖前写，悬浮层关着时回合音量被「回合提示音」那条重新启用）。依赖行套依赖行时，
/// 内层的 `deps` 已写全外层规则（宿主表驱动测试锁住这条闭包），所以这里不必再沿祖先链叠加。
/// 不认识的规则 id 不改结论（同 TS：没有规则的类不参与判定）。
#[must_use]
pub fn deps_on(deps: &[String], rules: &[SettingDepRule], settings: &Map<String, Value>) -> bool {
    deps.iter().all(|id| {
        rules
            .iter()
            .find(|rule| &rule.id == id)
            .is_none_or(|rule| dep_rule_on(rule, settings))
    })
}

/// 当前设置落在哪一档（TS `detailLevelOf`）；逐个改出来的组合哪档都不命中时 `None`（分段全不高亮）。
#[must_use]
pub fn detail_level_of<'a>(
    keys: &[String],
    levels: &'a [SettingDetailLevel],
    settings: &Map<String, Value>,
) -> Option<&'a str> {
    levels
        .iter()
        .find(|level| {
            keys.iter()
                .all(|key| flag(settings, key) == level.on.contains(key))
        })
        .map(|level| level.value.as_str())
}

/// 点一档写回的补丁（TS `detailPatch`）：`keys` 每个键都写死值，档内的开、其余关。
#[must_use]
pub fn detail_level_patch(keys: &[String], level: &SettingDetailLevel) -> Map<String, Value> {
    keys.iter()
        .map(|key| (key.clone(), Value::Bool(level.on.contains(key))))
        .collect()
}

/// 偏离出厂值的专家设置 → 各自设置行的锚点（按表序，TS `expertActiveAnchors`）。
#[must_use]
pub fn expert_active_anchors<'a>(
    entries: &'a [SettingExpertActiveEntry],
    settings: &Map<String, Value>,
) -> Vec<&'a str> {
    entries
        .iter()
        .filter(|entry| flag(settings, &entry.key) != entry.factory)
        .map(|entry| entry.anchor.as_str())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{
        dep_rule_on, deps_on, detail_level_of, detail_level_patch, expert_active_anchors,
        SettingAside, SettingButton, SettingButtonVariant, SettingControl, SettingDepRule,
        SettingDetailLevel, SettingExpertActiveEntry, SettingGroup, SettingRowMode,
        SettingRowSchema, SettingRowTag, SettingsUiSchema,
    };
    use serde_json::{json, Map, Value};

    fn settings(v: Value) -> Map<String, Value> {
        match v {
            Value::Object(m) => m,
            _ => Map::new(),
        }
    }

    fn rule(id: &str, key: &str, equals: Option<&str>) -> SettingDepRule {
        SettingDepRule {
            id: id.to_string(),
            key: key.to_string(),
            equals: equals.map(str::to_string),
        }
    }

    fn strings(xs: &[&str]) -> Vec<String> {
        xs.iter().map(|s| (*s).to_string()).collect()
    }

    /// 布尔规则看真值、等值规则看字符串；缺键 / 类型不对一律不成立（TS 的 `undefined` 为假）。
    #[test]
    fn dep_rule_reads_flags_and_equality() {
        let overlay = rule("dep-overlay", "overlayEnabled", None);
        let manual = rule("dep-proxy-manual", "proxyMode", Some("manual"));
        assert!(dep_rule_on(
            &overlay,
            &settings(json!({ "overlayEnabled": true }))
        ));
        assert!(!dep_rule_on(
            &overlay,
            &settings(json!({ "overlayEnabled": false }))
        ));
        assert!(!dep_rule_on(&overlay, &settings(json!({}))));
        assert!(!dep_rule_on(
            &overlay,
            &settings(json!({ "overlayEnabled": "true" }))
        ));
        assert!(dep_rule_on(
            &manual,
            &settings(json!({ "proxyMode": "manual" }))
        ));
        assert!(!dep_rule_on(
            &manual,
            &settings(json!({ "proxyMode": "system" }))
        ));
        assert!(!dep_rule_on(&manual, &settings(json!({}))));
    }

    /// IR-G1c-08：多依赖取 AND——悬浮层关着、回合提示音开着时回合音量不可用；不认识的 id 不改结论。
    #[test]
    fn multi_dependency_rows_take_and() {
        let rules = vec![
            rule("dep-overlay", "overlayEnabled", None),
            rule("dep-turn-sound", "turnSound", None),
        ];
        let deps = strings(&["dep-turn-sound", "dep-overlay"]);
        let on = |overlay: bool, sound: bool| {
            deps_on(
                &deps,
                &rules,
                &settings(json!({ "overlayEnabled": overlay, "turnSound": sound })),
            )
        };
        assert!(!on(false, true), "悬浮层关着时回合音量仍可用");
        assert!(!on(true, false));
        assert!(!on(false, false));
        assert!(on(true, true));
        assert!(
            deps_on(&[], &rules, &settings(json!({}))),
            "无依赖的行恒可用"
        );
        assert!(deps_on(
            &strings(&["dep-unknown"]),
            &rules,
            &settings(json!({}))
        ));
    }

    /// 档位：全中才算命中；补丁写满全部键。
    #[test]
    fn detail_levels_match_whole_patterns() {
        let keys = strings(&["showGrave", "showTimer", "showEffects"]);
        let levels = vec![
            SettingDetailLevel {
                value: "lite".to_string(),
                label_key: "settings.overlayDensity.lite".to_string(),
                on: strings(&["showGrave"]),
            },
            SettingDetailLevel {
                value: "standard".to_string(),
                label_key: "settings.overlayDensity.standard".to_string(),
                on: strings(&["showGrave", "showTimer"]),
            },
        ];
        let s = |grave: bool, timer: bool, effects: bool| {
            settings(json!({ "showGrave": grave, "showTimer": timer, "showEffects": effects }))
        };
        assert_eq!(
            detail_level_of(&keys, &levels, &s(true, false, false)),
            Some("lite")
        );
        assert_eq!(
            detail_level_of(&keys, &levels, &s(true, true, false)),
            Some("standard")
        );
        assert_eq!(detail_level_of(&keys, &levels, &s(true, true, true)), None);
        let patch = detail_level_patch(&keys, &levels[0]);
        assert_eq!(
            Value::Object(patch),
            json!({ "showGrave": true, "showTimer": false, "showEffects": false })
        );
    }

    /// 只列偏离出厂值的项，按表序。
    #[test]
    fn expert_active_lists_deviations_in_table_order() {
        let entries = vec![
            SettingExpertActiveEntry {
                key: "extraWindows".to_string(),
                factory: false,
                anchor: "set-extra-windows".to_string(),
            },
            SettingExpertActiveEntry {
                key: "overlayHideWhenUnfocused".to_string(),
                factory: true,
                anchor: "set-hide-unfocused".to_string(),
            },
        ];
        let all_factory =
            settings(json!({ "extraWindows": false, "overlayHideWhenUnfocused": true }));
        assert!(expert_active_anchors(&entries, &all_factory).is_empty());
        let both = settings(json!({ "extraWindows": true, "overlayHideWhenUnfocused": false }));
        assert_eq!(
            expert_active_anchors(&entries, &both),
            vec!["set-extra-windows", "set-hide-unfocused"]
        );
    }

    /// 线上形状：控件按 `kind` 内部打标、字段 camelCase、缺省字段不写出；整份往返不失真。
    #[test]
    fn schema_wire_shape_is_tagged_camel_case_and_round_trips() {
        let range = serde_json::to_value(SettingControl::Range {
            min: 0.4,
            max: 1.0,
            step: 0.02,
        })
        .expect("序列化");
        assert_eq!(
            range,
            json!({ "kind": "range", "min": 0.4, "max": 1.0, "step": 0.02 })
        );
        assert_eq!(
            serde_json::to_value(SettingControl::Switch).expect("序列化"),
            json!({ "kind": "switch" })
        );
        let hotkey = serde_json::to_value(SettingControl::Hotkey {
            clear_id: "btn-hotkey-clear".to_string(),
            clear_label_key: "settings.hotkeyClear".to_string(),
            placeholder_key: "settings.hotkeyUnset".to_string(),
        })
        .expect("序列化");
        assert_eq!(
            hotkey,
            json!({
                "kind": "hotkey",
                "clearId": "btn-hotkey-clear",
                "clearLabelKey": "settings.hotkeyClear",
                "placeholderKey": "settings.hotkeyUnset",
            })
        );
        let text = serde_json::to_value(SettingControl::Text {
            placeholder: None,
            autocomplete_off: false,
            browse: Some(SettingButton {
                id: "btn-hspath-browse".to_string(),
                label_key: "settings.hsPath.browse".to_string(),
                icon: Some("i-folder".to_string()),
                variant: SettingButtonVariant::Secondary,
            }),
        })
        .expect("序列化");
        assert_eq!(
            text,
            json!({
                "kind": "text",
                "autocompleteOff": false,
                "browse": {
                    "id": "btn-hspath-browse",
                    "labelKey": "settings.hsPath.browse",
                    "icon": "i-folder",
                    "variant": "secondary",
                },
            })
        );
        assert_eq!(
            serde_json::to_value(SettingAside::SectionTitle {
                label_key: "settings.group.guide".to_string()
            })
            .expect("序列化"),
            json!({ "kind": "sectionTitle", "labelKey": "settings.group.guide" })
        );

        let row = SettingRowSchema {
            id: "set-turn-volume".to_string(),
            key: Some("turnSoundVolume".to_string()),
            group: SettingGroup::Overlay,
            label_key: Some("settings.turnSoundVolume".to_string()),
            deps: vec!["dep-turn-sound".to_string(), "dep-overlay".to_string()],
            tag: SettingRowTag::Label,
            control: SettingControl::Range {
                min: 0.1,
                max: 1.0,
                step: 0.05,
            },
            after: vec![SettingAside::Hint {
                label_key: "settings.hint2".to_string(),
            }],
            mode: SettingRowMode::ExpertOnly,
            ..SettingRowSchema::default()
        };
        assert_eq!(
            serde_json::to_value(&row).expect("序列化"),
            json!({
                "id": "set-turn-volume",
                "key": "turnSoundVolume",
                "group": "overlay",
                "labelKey": "settings.turnSoundVolume",
                "col": false,
                "deps": ["dep-turn-sound", "dep-overlay"],
                "tag": "label",
                "control": { "kind": "range", "min": 0.1, "max": 1.0, "step": 0.05 },
                "before": [],
                "after": [{ "kind": "hint", "labelKey": "settings.hint2" }],
                "mode": "expertOnly",
            })
        );
        let schema = SettingsUiSchema {
            rows: vec![row],
            dep_rules: vec![rule("dep-overlay", "overlayEnabled", None)],
            normal_order: vec!["set-turn-volume".to_string()],
            ..SettingsUiSchema::default()
        };
        let wire = serde_json::to_value(&schema).expect("序列化");
        assert_eq!(
            wire["depRules"][0],
            json!({ "id": "dep-overlay", "key": "overlayEnabled" })
        );
        let back: SettingsUiSchema = serde_json::from_value(wire).expect("读回");
        assert_eq!(back, schema);
    }
}
