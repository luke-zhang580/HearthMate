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

/// 本模块结构体共用的 derive 组合（同 `types.rs` 的 `contract!`，但不 derive `Deserialize`：反序列化在本文件下方
/// 「手写反序列化」一节逐个实现，见那里的说明）。
macro_rules! settings_ui_contract {
    ($(#[$meta:meta])* pub struct $name:ident { $($body:tt)* }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, Default, Serialize)]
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
    /// 普通模式平铺里**按条件**出现的行（TS `normalRowWanted` / `normalRow`）。行上的 `enabledWhen` / `hintHiddenWhen`
    /// 用同一种条件取值（r14：此前 hm-ui 按行 id 特判 `set-updates`）。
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
    /// 页面现场填字的槽的文案（TS `renderSettings` 按槽 id 写的 `tOr(key, fallback)`：好友对战行的标签 / 说明、「没配更新源」
    /// 说明）：槽不挂 `data-i18n`（同 TS），字典里缺这个键时写回退句。
    pub struct SettingSlotText {
        pub key: String,
        /// 字典缺键时的回退句（TS `tOr` 的第二参）
        pub fallback: String,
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
///
/// 线上按 `kind` 内部打标；反序列化手写（见本文件 [`aside_from_value`]），线上形状与 derive 版相同。
#[derive(Debug, Clone, PartialEq, Serialize)]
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
///
/// 线上按 `kind` 内部打标（序列化仍用 derive）；反序列化手写（见本文件 [`control_from_value`]），线上形状与
/// derive 版相同。
#[derive(Debug, Clone, PartialEq, Default, Serialize)]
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
    Range {
        min: f64,
        max: f64,
        step: f64,
        /// 回显单位：缺省 = 百分比；给出 = 原值取整加此单位（TS `PX_RANGE_KEYS` 的 `px`）
        #[serde(default, skip_serializing_if = "Option::is_none")]
        unit: Option<String>,
    },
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
        /// 标签槽（`labelId`）现场填的文案（与 `labelKey` 二选一）
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub label_text: Option<SettingSlotText>,
        /// 说明槽（`hintId`）现场填的文案（与 `hintKey` 二选一）
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub hint_text: Option<SettingSlotText>,
        /// 控件只在条件成立时可用（TS `#set-updates` 没配更新源时禁用），与 `deps` 同时生效
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub enabled_when: Option<SettingNormalWhen>,
        /// 说明槽在条件成立时藏起、不填字（TS `#set-updates-nosource` 配了更新源就切 `.hidden`）
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub hint_hidden_when: Option<SettingNormalWhen>,
        /// 出厂值（宿主取 `AppSettings::default()` 里 `key` 那一格的原值）：只给按 `key` 写 `set-setting` 的控件，
        /// 分组导航据此数「已改 n」；语言、模式、图片、密钥与不写设置的控件不给
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts-export", ts(type = "unknown"))]
        pub factory: Option<serde_json::Value>,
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
        /// 回放片段目录（`userData/replays`）当前占用的字节数（审阅 A03 跟进：「数据与备份」行「备份包含回放片段」
        /// 复选框旁的体积）。不是静态元数据：命令回包时现场 stat 填写；纯构建（`settings_ui_schema()`）与读不到时缺省
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub replays_bytes: Option<u64>,
    }
}

/* ─────────────────────────────── 手写反序列化 ─────────────────────────────── */
//
// 本模块的结构体与两个内部打标枚举都不 derive `Deserialize`（字面量枚举仍 derive，各只有一两百字节）。原因（w-size
// 报告 §10.7 写法规约 W-9 / W-12）：
// - `#[serde(tag = "kind")]` 的 derive 反序列化先把输入缓冲成 serde 内部的 `Content` 再按标签分派，WASM 前端里各变体
//   的字段类型（`SettingOption` / `SettingButton` / `SettingColorDot` / …）因此各多编一整份 `Content` 后端；
// - 结构体的 derive 版每个字段要编字段名识别 + 按位置读（数组形式）两套代码，`SettingRowSchema` 21 个字段一份就 9 KB。
// 这里一律先整体读成 `Value`，按键取字段、逐个 `T::deserialize(&Value)`（hm-ui 解码全走 `&serde_json::Value`，
// 与 `bridge::cmd` 共用一个后端）。序列化不动（derive + 原有 serde 属性），线上字节、ts-rs 生成物都不变；字段的
// 必填 / 缺省口径照各字段的 serde 属性（`#[serde(default)]` 与 `Option` 字段缺键取缺省，其余必填）。
//
// 与 derive 版的差别只在宿主不会产出的非法输入上：① 数组形式（derive 允许按位置读，如 `["range", 0, 1, 0.1]`）这里
// 一律拒收；② 同一对象里的重复键，`Content` 保留每一项（报 duplicate field），`Value` 只留最后一项；③ 有多处错误时
// 报哪一处、报错文案可能不同（成败相同，对照单测逐例比过）。

/// `SettingControl` 的全部标签（报 unknown variant 用，顺序同声明）。
const CONTROL_KINDS: &[&str] = &[
    "switch",
    "range",
    "number",
    "select",
    "text",
    "lang",
    "seg",
    "color",
    "image",
    "secret",
    "hotkey",
    "uiMode",
    "actions",
    "detailLevel",
    "expertActive",
];

/// `SettingAside` 的全部标签。
const ASIDE_KINDS: &[&str] = &["sectionTitle", "note", "hint"];

/// 内部打标对象 → (`kind`, 整张字段表)。`kind` 只认字符串（derive 版经 serde_json 读标签也只认字符串）。
fn tagged<'a>(
    value: &'a Value,
    what: &'static str,
) -> Result<(&'a str, &'a Map<String, Value>), serde_json::Error> {
    use serde::de::{Error, Unexpected};
    let map = object(value, what)?;
    let tag = map
        .get("kind")
        .ok_or_else(|| Error::missing_field("kind"))?;
    let kind = tag.as_str().ok_or_else(|| {
        Error::invalid_type(Unexpected::Other("non-string"), &"variant identifier")
    })?;
    Ok((kind, map))
}

/// 结构体的对象形状（非对象报 invalid type）。
fn object<'a>(
    value: &'a Value,
    what: &'static str,
) -> Result<&'a Map<String, Value>, serde_json::Error> {
    value.as_object().ok_or_else(|| {
        serde::de::Error::invalid_type(serde::de::Unexpected::Other("non-object"), &what)
    })
}

/// 结构体的手写 `Deserialize`：`字段: req | dflt ("线上键")`（口径见本节头）。
macro_rules! from_object {
    ($name:ident, $what:literal { $($field:ident: $how:ident($key:literal)),* $(,)? }) => {
        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                fn read(value: &Value) -> Result<$name, serde_json::Error> {
                    let m = object(value, $what)?;
                    Ok($name { $($field: $how(m, $key)?),* })
                }
                read(&Value::deserialize(deserializer)?).map_err(serde::de::Error::custom)
            }
        }
    };
}

from_object!(SettingGroupSchema, "struct SettingGroupSchema" {
    group: req("group"),
    label_key: req("labelKey"),
    icon: req("icon"),
});

from_object!(SettingOption, "struct SettingOption" {
    value: req("value"),
    label_key: req("labelKey"),
});

from_object!(SettingLangOption, "struct SettingLangOption" {
    value: req("value"),
    label: req("label"),
});

from_object!(SettingColorDot, "struct SettingColorDot" {
    color: req("color"),
    aria_key: req("ariaKey"),
});

from_object!(SettingSlotText, "struct SettingSlotText" {
    key: req("key"),
    fallback: req("fallback"),
});

from_object!(SettingButton, "struct SettingButton" {
    id: req("id"),
    label_key: req("labelKey"),
    icon: dflt("icon"),
    variant: req("variant"),
});

from_object!(SettingDetailLevel, "struct SettingDetailLevel" {
    value: req("value"),
    label_key: req("labelKey"),
    on: req("on"),
});

from_object!(SettingExpertActiveEntry, "struct SettingExpertActiveEntry" {
    key: req("key"),
    factory: req("factory"),
    anchor: req("anchor"),
});

from_object!(SettingRowSchema, "struct SettingRowSchema" {
    id: req("id"),
    key: dflt("key"),
    group: req("group"),
    label_key: dflt("labelKey"),
    label_id: dflt("labelId"),
    hint_key: dflt("hintKey"),
    hint_id: dflt("hintId"),
    hint_class: dflt("hintClass"),
    hint_tip_key: dflt("hintTipKey"),
    col: dflt("col"),
    deps: dflt("deps"),
    tag: req("tag"),
    new_in: dflt("newIn"),
    badge_key: dflt("badgeKey"),
    keywords_key: dflt("keywordsKey"),
    control: req("control"),
    before: dflt("before"),
    after: dflt("after"),
    mode: req("mode"),
    normal_label_key: dflt("normalLabelKey"),
    normal_when: dflt("normalWhen"),
    label_text: dflt("labelText"),
    hint_text: dflt("hintText"),
    enabled_when: dflt("enabledWhen"),
    hint_hidden_when: dflt("hintHiddenWhen"),
    factory: dflt("factory"),
});

from_object!(SettingDepRule, "struct SettingDepRule" {
    id: req("id"),
    key: req("key"),
    equals: dflt("equals"),
});

from_object!(SettingsUiSchema, "struct SettingsUiSchema" {
    groups: req("groups"),
    rows: req("rows"),
    dep_rules: req("depRules"),
    normal_order: req("normalOrder"),
    replays_bytes: dflt("replaysBytes"),
});

/// 必填字段（缺键报 missing field）。
fn req<T: serde::de::DeserializeOwned>(
    map: &Map<String, Value>,
    key: &'static str,
) -> Result<T, serde_json::Error> {
    map.get(key)
        .map_or_else(|| Err(serde::de::Error::missing_field(key)), T::deserialize)
}

/// `#[serde(default)]` 字段（缺键取缺省值；在场时照常按类型读，`null` 对 `Option` 为 `None`）。
fn dflt<T: serde::de::DeserializeOwned + Default>(
    map: &Map<String, Value>,
    key: &'static str,
) -> Result<T, serde_json::Error> {
    map.get(key)
        .map_or_else(|| Ok(T::default()), T::deserialize)
}

/// [`SettingControl`] 按 `kind` 分派（字段口径同类型声明：`#[serde(default)]` 的走 [`dflt`]，其余必填）。
fn control_from_value(value: &Value) -> Result<SettingControl, serde_json::Error> {
    let (kind, m) = tagged(value, "internally tagged enum SettingControl")?;
    Ok(match kind {
        "switch" => SettingControl::Switch,
        "range" => SettingControl::Range {
            min: req(m, "min")?,
            max: req(m, "max")?,
            step: req(m, "step")?,
            unit: dflt(m, "unit")?,
        },
        "number" => SettingControl::Number {
            min: req(m, "min")?,
            max: req(m, "max")?,
            step: req(m, "step")?,
            default_value: req(m, "defaultValue")?,
        },
        "select" => SettingControl::Select {
            options: req(m, "options")?,
        },
        "text" => SettingControl::Text {
            placeholder: dflt(m, "placeholder")?,
            autocomplete_off: dflt(m, "autocompleteOff")?,
            browse: dflt(m, "browse")?,
        },
        "lang" => SettingControl::Lang {
            options: req(m, "options")?,
        },
        "seg" => SettingControl::Seg {
            options: req(m, "options")?,
        },
        "color" => SettingControl::Color {
            reset_id: req(m, "resetId")?,
            reset_color: req(m, "resetColor")?,
            reset_aria_key: req(m, "resetAriaKey")?,
            hex_id: dflt(m, "hexId")?,
            dots: dflt(m, "dots")?,
        },
        "image" => SettingControl::Image {
            pick: req(m, "pick")?,
            thumb_id: req(m, "thumbId")?,
            remove: req(m, "remove")?,
        },
        "secret" => SettingControl::Secret {
            eye_id: req(m, "eyeId")?,
            eye_aria_key: req(m, "eyeAriaKey")?,
            autocomplete_off: dflt(m, "autocompleteOff")?,
        },
        "hotkey" => SettingControl::Hotkey {
            clear_id: req(m, "clearId")?,
            clear_label_key: req(m, "clearLabelKey")?,
            placeholder_key: req(m, "placeholderKey")?,
        },
        "uiMode" => SettingControl::UiMode,
        "actions" => SettingControl::Actions {
            buttons: req(m, "buttons")?,
        },
        "detailLevel" => SettingControl::DetailLevel {
            keys: req(m, "keys")?,
            levels: req(m, "levels")?,
        },
        "expertActive" => SettingControl::ExpertActive {
            summary_key: req(m, "summaryKey")?,
            view: req(m, "view")?,
            entries: req(m, "entries")?,
        },
        other => return Err(serde::de::Error::unknown_variant(other, CONTROL_KINDS)),
    })
}

/// [`SettingAside`] 按 `kind` 分派。
fn aside_from_value(value: &Value) -> Result<SettingAside, serde_json::Error> {
    let (kind, m) = tagged(value, "internally tagged enum SettingAside")?;
    Ok(match kind {
        "sectionTitle" => SettingAside::SectionTitle {
            label_key: req(m, "labelKey")?,
        },
        "note" => SettingAside::Note {
            tone: req(m, "tone")?,
            label_key: req(m, "labelKey")?,
        },
        "hint" => SettingAside::Hint {
            label_key: req(m, "labelKey")?,
        },
        other => return Err(serde::de::Error::unknown_variant(other, ASIDE_KINDS)),
    })
}

impl<'de> Deserialize<'de> for SettingControl {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;
        control_from_value(&value).map_err(serde::de::Error::custom)
    }
}

impl<'de> Deserialize<'de> for SettingAside {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;
        aside_from_value(&value).map_err(serde::de::Error::custom)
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
            .find(|rule| rule.id == *id)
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
        SettingDetailLevel, SettingExpertActiveEntry, SettingGroup, SettingNormalWhen,
        SettingRowMode, SettingRowSchema, SettingRowTag, SettingSlotText, SettingsUiSchema,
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
        let rules = [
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
        let levels = [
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
        let entries = [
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
            unit: None,
        })
        .expect("序列化");
        assert_eq!(
            range,
            json!({ "kind": "range", "min": 0.4, "max": 1.0, "step": 0.02 }),
            "百分比滑杆不写出 unit（线上字节同旧版）"
        );
        assert_eq!(
            serde_json::to_value(SettingControl::Range {
                min: 0.0,
                max: 20.0,
                step: 1.0,
                unit: Some("px".to_string()),
            })
            .expect("序列化"),
            json!({ "kind": "range", "min": 0.0, "max": 20.0, "step": 1.0, "unit": "px" })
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
                unit: None,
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

    /// r14（LOG-r12 §6.2「4 处设置行特判可进 schema」）：现场填字槽的文案、可用条件、说明槽显隐条件按 camelCase 写在行末，
    /// 缺省一律不写出（没用到的行线上字节同旧版）；往返不失真。
    #[test]
    fn slot_text_and_row_conditions_wire_shape() {
        let slot = |key: &str, fallback: &str| SettingSlotText {
            key: key.to_string(),
            fallback: fallback.to_string(),
        };
        let row = SettingRowSchema {
            id: "set-updates".to_string(),
            key: Some("checkUpdates".to_string()),
            group: SettingGroup::System,
            hint_id: Some("set-updates-nosource".to_string()),
            mode: SettingRowMode::Both,
            hint_text: Some(slot("settings.checkUpdates.noSource", "No source")),
            enabled_when: Some(SettingNormalWhen::UpdateSourceConfigured),
            hint_hidden_when: Some(SettingNormalWhen::UpdateSourceConfigured),
            ..SettingRowSchema::default()
        };
        let wire = serde_json::to_value(&row).expect("序列化");
        assert_eq!(
            wire["hintText"],
            json!({ "key": "settings.checkUpdates.noSource", "fallback": "No source" })
        );
        assert_eq!(wire["enabledWhen"], json!("updateSourceConfigured"));
        assert_eq!(wire["hintHiddenWhen"], json!("updateSourceConfigured"));
        assert!(wire.get("labelText").is_none(), "缺省不写出");
        let back: SettingRowSchema = serde_json::from_value(wire).expect("读回");
        assert_eq!(back, row);

        let friendly = SettingRowSchema {
            label_text: Some(slot("settings.recordFriendly", "Count")),
            ..SettingRowSchema::default()
        };
        let wire = serde_json::to_value(&friendly).expect("序列化");
        assert_eq!(
            wire["labelText"],
            json!({ "key": "settings.recordFriendly", "fallback": "Count" })
        );
        for key in ["hintText", "enabledWhen", "hintHiddenWhen"] {
            assert!(wire.get(key).is_none(), "{key} 缺省不写出");
        }
        let plain = serde_json::to_value(SettingRowSchema::default()).expect("序列化");
        let keys: Vec<&str> = plain
            .as_object()
            .expect("对象")
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(
            keys,
            ["id", "group", "col", "deps", "tag", "control", "before", "after", "mode"],
            "新字段都是可缺省的尾项"
        );
    }

    /// 出厂值照 JSON 原值写在行末（布尔、数值、字符串都不转写），缺省不写出；往返不失真。
    #[test]
    fn factory_wire_shape() {
        let row = SettingRowSchema {
            id: "set-turn-volume".to_string(),
            key: Some("turnSoundVolume".to_string()),
            group: SettingGroup::Overlay,
            mode: SettingRowMode::ExpertOnly,
            factory: Some(json!(0.6)),
            ..SettingRowSchema::default()
        };
        let wire = serde_json::to_value(&row).expect("序列化");
        assert_eq!(wire["factory"], json!(0.6));
        let back: SettingRowSchema = serde_json::from_value(wire).expect("读回");
        assert_eq!(back, row);
        for value in [json!(true), json!("dark"), json!("")] {
            let row = SettingRowSchema {
                factory: Some(value.clone()),
                ..SettingRowSchema::default()
            };
            let wire = serde_json::to_value(&row).expect("序列化");
            let back: SettingRowSchema = serde_json::from_value(wire).expect("读回");
            assert_eq!(back.factory, Some(value));
        }
        let plain = serde_json::to_value(SettingRowSchema::default()).expect("序列化");
        assert!(plain.get("factory").is_none(), "缺省不写出");
    }

    /// 改造前的 derive 版（`#[serde(tag = "kind")]` 内部打标），作手写 `impl Deserialize` 的对照；字段类型与本模块相同，
    /// 同样派生 `Serialize`，两边结果按序列化后的 JSON 比（同一线上形状即同一值）。
    mod derived {
        use serde::{Deserialize, Serialize};

        use crate::settings_ui::{
            SettingButtonVariant, SettingGroup, SettingNormalWhen, SettingNoteTone, SettingRowMode,
            SettingRowTag,
        };

        /// 结构体的 derive 版（字段与 serde 属性照抄本模块）。
        macro_rules! mirror {
            ($(#[$meta:meta])* pub(super) struct $name:ident { $($body:tt)* }) => {
                $(#[$meta])*
                #[derive(Debug, Serialize, Deserialize)]
                #[serde(rename_all = "camelCase")]
                pub(super) struct $name { $($body)* }
            };
        }

        mirror! { pub(super) struct SettingGroupSchema { group: SettingGroup, label_key: String, icon: String } }
        mirror! { pub(super) struct SettingOption { value: String, label_key: String } }
        mirror! { pub(super) struct SettingLangOption { value: String, label: String } }
        mirror! { pub(super) struct SettingColorDot { color: String, aria_key: String } }
        mirror! { pub(super) struct SettingSlotText { key: String, fallback: String } }
        mirror! {
            pub(super) struct SettingButton {
                id: String,
                label_key: String,
                #[serde(default, skip_serializing_if = "Option::is_none")]
                icon: Option<String>,
                variant: SettingButtonVariant,
            }
        }
        mirror! { pub(super) struct SettingDetailLevel { value: String, label_key: String, on: Vec<String> } }
        mirror! { pub(super) struct SettingExpertActiveEntry { key: String, factory: bool, anchor: String } }
        mirror! {
            pub(super) struct SettingRowSchema {
                id: String,
                #[serde(default, skip_serializing_if = "Option::is_none")]
                key: Option<String>,
                group: SettingGroup,
                #[serde(default, skip_serializing_if = "Option::is_none")]
                label_key: Option<String>,
                #[serde(default, skip_serializing_if = "Option::is_none")]
                label_id: Option<String>,
                #[serde(default, skip_serializing_if = "Option::is_none")]
                hint_key: Option<String>,
                #[serde(default, skip_serializing_if = "Option::is_none")]
                hint_id: Option<String>,
                #[serde(default, skip_serializing_if = "Option::is_none")]
                hint_class: Option<String>,
                #[serde(default, skip_serializing_if = "Option::is_none")]
                hint_tip_key: Option<String>,
                #[serde(default)]
                col: bool,
                #[serde(default)]
                deps: Vec<String>,
                tag: SettingRowTag,
                #[serde(default, skip_serializing_if = "Option::is_none")]
                new_in: Option<String>,
                #[serde(default, skip_serializing_if = "Option::is_none")]
                badge_key: Option<String>,
                #[serde(default, skip_serializing_if = "Option::is_none")]
                keywords_key: Option<String>,
                control: SettingControl,
                #[serde(default)]
                before: Vec<SettingAside>,
                #[serde(default)]
                after: Vec<SettingAside>,
                mode: SettingRowMode,
                #[serde(default, skip_serializing_if = "Option::is_none")]
                normal_label_key: Option<String>,
                #[serde(default, skip_serializing_if = "Option::is_none")]
                normal_when: Option<SettingNormalWhen>,
                #[serde(default, skip_serializing_if = "Option::is_none")]
                label_text: Option<SettingSlotText>,
                #[serde(default, skip_serializing_if = "Option::is_none")]
                hint_text: Option<SettingSlotText>,
                #[serde(default, skip_serializing_if = "Option::is_none")]
                enabled_when: Option<SettingNormalWhen>,
                #[serde(default, skip_serializing_if = "Option::is_none")]
                hint_hidden_when: Option<SettingNormalWhen>,
                #[serde(default, skip_serializing_if = "Option::is_none")]
                factory: Option<serde_json::Value>,
            }
        }
        mirror! {
            pub(super) struct SettingDepRule {
                id: String,
                key: String,
                #[serde(default, skip_serializing_if = "Option::is_none")]
                equals: Option<String>,
            }
        }
        mirror! {
            pub(super) struct SettingsUiSchema {
                groups: Vec<SettingGroupSchema>,
                rows: Vec<SettingRowSchema>,
                dep_rules: Vec<SettingDepRule>,
                normal_order: Vec<String>,
                #[serde(default, skip_serializing_if = "Option::is_none")]
                replays_bytes: Option<u64>,
            }
        }

        #[derive(Debug, Serialize, Deserialize)]
        #[serde(
            tag = "kind",
            rename_all = "camelCase",
            rename_all_fields = "camelCase"
        )]
        pub(super) enum SettingAside {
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

        #[derive(Debug, Serialize, Deserialize)]
        #[serde(
            tag = "kind",
            rename_all = "camelCase",
            rename_all_fields = "camelCase"
        )]
        pub(super) enum SettingControl {
            Switch,
            Range {
                min: f64,
                max: f64,
                step: f64,
                #[serde(default, skip_serializing_if = "Option::is_none")]
                unit: Option<String>,
            },
            Number {
                min: f64,
                max: f64,
                step: f64,
                default_value: f64,
            },
            Select {
                options: Vec<SettingOption>,
            },
            Text {
                #[serde(default, skip_serializing_if = "Option::is_none")]
                placeholder: Option<String>,
                #[serde(default)]
                autocomplete_off: bool,
                #[serde(default, skip_serializing_if = "Option::is_none")]
                browse: Option<SettingButton>,
            },
            Lang {
                options: Vec<SettingLangOption>,
            },
            Seg {
                options: Vec<SettingOption>,
            },
            Color {
                reset_id: String,
                reset_color: String,
                reset_aria_key: String,
                #[serde(default, skip_serializing_if = "Option::is_none")]
                hex_id: Option<String>,
                #[serde(default)]
                dots: Vec<SettingColorDot>,
            },
            Image {
                pick: SettingButton,
                thumb_id: String,
                remove: SettingButton,
            },
            Secret {
                eye_id: String,
                eye_aria_key: String,
                #[serde(default)]
                autocomplete_off: bool,
            },
            Hotkey {
                clear_id: String,
                clear_label_key: String,
                placeholder_key: String,
            },
            UiMode,
            Actions {
                buttons: Vec<SettingButton>,
            },
            DetailLevel {
                keys: Vec<String>,
                levels: Vec<SettingDetailLevel>,
            },
            ExpertActive {
                summary_key: String,
                view: SettingButton,
                entries: Vec<SettingExpertActiveEntry>,
            },
        }
    }

    /// 同一段 JSON 经 `from_str` 与 `from_value` 两个入口，手写版与 derive 版同成败、成功时序列化结果逐字节相同。
    fn same_as_derived<Ours, Theirs>(input: &str)
    where
        Ours: serde::de::DeserializeOwned + serde::Serialize,
        Theirs: serde::de::DeserializeOwned + serde::Serialize,
    {
        fn wire<T: serde::Serialize>(r: Result<T, serde_json::Error>) -> Option<Value> {
            r.ok().map(|t| serde_json::to_value(t).expect("序列化"))
        }
        assert_eq!(
            wire(serde_json::from_str::<Ours>(input)),
            wire(serde_json::from_str::<Theirs>(input)),
            "from_str：{input}"
        );
        let value: Value = serde_json::from_str(input).expect("用例是合法 JSON");
        assert_eq!(
            wire(serde_json::from_value::<Ours>(value.clone())),
            wire(serde_json::from_value::<Theirs>(value)),
            "from_value：{input}"
        );
    }

    /// W-9（w3-size-settings）：`SettingControl` / `SettingAside` 去掉 derive 的内部打标反序列化后，15 种控件 / 3 种夹带
    /// 节点的完整形状、缺省字段缺键 / 为 `null`、多余字段、缺必填字段、类型不对、缺 `kind` / 未知 `kind` / 非对象输入，
    /// 结果都与改造前相同；整行 / 整份元数据读回也不变。
    #[test]
    fn tagged_enums_deserialize_like_the_derived_versions() {
        let button = r#"{"id":"b","labelKey":"k","icon":"i-x","variant":"danger"}"#;
        let controls = [
            r#"{"kind":"switch"}"#.to_string(),
            r#"{"kind":"switch","extra":1,"min":"x"}"#.to_string(),
            r#"{"kind":"uiMode"}"#.to_string(),
            r#"{"kind":"range","min":0.4,"max":1,"step":0.02}"#.to_string(),
            r#"{"kind":"range","min":0,"max":1}"#.to_string(),
            r#"{"kind":"range","min":null,"max":1,"step":0.1}"#.to_string(),
            r#"{"kind":"range","min":"0","max":1,"step":0.1}"#.to_string(),
            r#"{"kind":"range","min":0,"max":20,"step":1,"unit":"px"}"#.to_string(),
            r#"{"kind":"range","min":0,"max":20,"step":1,"unit":null}"#.to_string(),
            r#"{"kind":"range","min":0,"max":20,"step":1,"unit":2}"#.to_string(),
            r#"{"kind":"number","min":1024,"max":65535,"step":1,"defaultValue":9666}"#.to_string(),
            r#"{"kind":"number","min":1024,"max":65535,"step":1}"#.to_string(),
            r#"{"kind":"select","options":[{"value":"a","labelKey":"k.a"},{"value":"b","labelKey":"k.b"}]}"#.to_string(),
            r#"{"kind":"select","options":[{"value":"a"}]}"#.to_string(),
            r#"{"kind":"select"}"#.to_string(),
            r#"{"kind":"seg","options":[]}"#.to_string(),
            r#"{"kind":"lang","options":[{"value":"zh-CN","label":"简体中文"}]}"#.to_string(),
            r#"{"kind":"text"}"#.to_string(),
            r#"{"kind":"text","placeholder":null,"autocompleteOff":true}"#.to_string(),
            r#"{"kind":"text","autocompleteOff":null}"#.to_string(),
            format!(r#"{{"kind":"text","placeholder":"D:/Games/HS","autocompleteOff":false,"browse":{button}}}"#),
            r#"{"kind":"text","browse":{"id":"b"}}"#.to_string(),
            r##"{"kind":"color","resetId":"r","resetColor":"#fff","resetAriaKey":"a"}"##.to_string(),
            r##"{"kind":"color","resetId":"r","resetColor":"#fff","resetAriaKey":"a","hexId":"h","dots":[{"color":"#f00","ariaKey":"d"}]}"##.to_string(),
            r##"{"kind":"color","resetId":"r","resetColor":"#fff","resetAriaKey":"a","dots":null}"##.to_string(),
            format!(r#"{{"kind":"image","pick":{button},"thumbId":"t","remove":{button}}}"#),
            format!(r#"{{"kind":"image","pick":{button},"thumbId":"t"}}"#),
            r#"{"kind":"secret","eyeId":"e","eyeAriaKey":"a"}"#.to_string(),
            r#"{"kind":"secret","eyeId":"e","eyeAriaKey":"a","autocompleteOff":true}"#.to_string(),
            r#"{"kind":"hotkey","clearId":"c","clearLabelKey":"l","placeholderKey":"p"}"#.to_string(),
            r#"{"kind":"hotkey","clearId":"c","clearLabelKey":"l"}"#.to_string(),
            format!(r#"{{"kind":"actions","buttons":[{button},{button}]}}"#),
            r#"{"kind":"detailLevel","keys":["showGrave"],"levels":[{"value":"lite","labelKey":"k","on":["showGrave"]}]}"#.to_string(),
            r#"{"kind":"detailLevel","keys":["showGrave"],"levels":[{"value":"lite","labelKey":"k"}]}"#.to_string(),
            format!(r#"{{"kind":"expertActive","summaryKey":"s","view":{button},"entries":[{{"key":"extraWindows","factory":false,"anchor":"set-extra-windows"}}]}}"#),
            r#"{"kind":"expertActive","summaryKey":"s","entries":[]}"#.to_string(),
            r#"{"kind":"nope"}"#.to_string(),
            r#"{"kind":"Switch"}"#.to_string(),
            r#"{"kind":1}"#.to_string(),
            r#"{"kind":0}"#.to_string(),
            r#"{"kind":11,"x":1}"#.to_string(),
            r#"{"kind":99}"#.to_string(),
            r#"{"kind":-1}"#.to_string(),
            r#"{"kind":1.5}"#.to_string(),
            r#"{"kind":null}"#.to_string(),
            r#"{"min":0}"#.to_string(),
            "{}".to_string(),
            "null".to_string(),
            "1".to_string(),
            r#""switch""#.to_string(),
        ];
        for input in &controls {
            same_as_derived::<super::SettingControl, derived::SettingControl>(input);
        }
        let asides = [
            r#"{"kind":"sectionTitle","labelKey":"settings.group.guide"}"#,
            r#"{"kind":"note","tone":"warn","labelKey":"k"}"#,
            r#"{"kind":"note","tone":"info","labelKey":"k","extra":true}"#,
            r#"{"kind":"note","labelKey":"k"}"#,
            r#"{"kind":"note","tone":"loud","labelKey":"k"}"#,
            r#"{"kind":"hint","labelKey":"k"}"#,
            r#"{"kind":"hint"}"#,
            r#"{"kind":"hint","labelKey":null}"#,
            r#"{"kind":"title","labelKey":"k"}"#,
            r#"{"labelKey":"k"}"#,
            "[]",
            "null",
        ];
        for input in asides {
            same_as_derived::<super::SettingAside, derived::SettingAside>(input);
        }
        // 缺 `kind` / 未知 `kind` 的报错文案与 derive 版相同
        let err = |input: &str| {
            serde_json::from_str::<super::SettingControl>(input)
                .expect_err("应拒收")
                .to_string()
        };
        let derived_err = |input: &str| {
            serde_json::from_str::<derived::SettingControl>(input)
                .expect_err("应拒收")
                .to_string()
        };
        for input in [r#"{"min":0}"#, r#"{"kind":"nope"}"#] {
            assert_eq!(
                err(input).split(" at line").next(),
                derived_err(input).split(" at line").next(),
                "{input}"
            );
        }
    }
    /// W-9 / W-12（w3-size-settings）：结构体去掉 derive 的反序列化后，整行 / 整份元数据、按钮 / 选项 / 档位 / 专家项 /
    /// 依赖规则的完整形状、缺省字段缺键 / 为 `null`、多余字段、缺必填、类型不对、非对象输入，结果都与 derive 版相同。
    #[test]
    fn structs_deserialize_like_the_derived_versions() {
        let row = r#"{"id":"set-turn-volume","key":"turnSoundVolume","group":"overlay","labelKey":"settings.turnSoundVolume","labelId":"l","hintKey":"h","hintId":"hi","hintClass":"hint hidden","hintTipKey":"t","col":true,"deps":["dep-turn-sound","dep-overlay"],"tag":"label","newIn":"0.9.1","badgeKey":"b","keywordsKey":"kw","control":{"kind":"range","min":0.1,"max":1,"step":0.05},"before":[{"kind":"sectionTitle","labelKey":"s"}],"after":[{"kind":"hint","labelKey":"settings.hint2"}],"mode":"both","normalLabelKey":"n","normalWhen":"expertActive","labelText":{"key":"lk","fallback":"Label"},"hintText":{"key":"hk","fallback":"Hint"},"enabledWhen":"updateSourceConfigured","hintHiddenWhen":"updateSourceConfigured"}"#;
        let minimal = r#"{"id":"set-x","group":"system","tag":"div","control":{"kind":"switch"},"mode":"expertOnly"}"#;
        let rows = [
            row.to_string(),
            minimal.to_string(),
            r#"{"id":"set-x","group":"system","tag":"div","control":{"kind":"switch"},"mode":"expertOnly","key":null,"labelKey":null,"normalWhen":null,"extra":[1,2]}"#.to_string(),
            r#"{"id":"set-x","group":"system","tag":"div","control":{"kind":"switch"},"mode":"expertOnly","col":null}"#.to_string(),
            r#"{"id":"set-x","group":"system","tag":"div","control":{"kind":"switch"},"mode":"expertOnly","deps":null}"#.to_string(),
            r#"{"id":"set-x","group":"system","tag":"div","control":{"kind":"switch"},"mode":"expertOnly","before":[{"kind":"nope"}]}"#.to_string(),
            r#"{"id":"set-x","group":"system","tag":"div","control":{"kind":"switch"},"mode":"expertOnly","labelText":null,"hintText":null,"enabledWhen":null,"hintHiddenWhen":null}"#.to_string(),
            r#"{"id":"set-x","group":"system","tag":"div","control":{"kind":"switch"},"mode":"expertOnly","hintText":{"key":"k"}}"#.to_string(),
            r#"{"id":"set-x","group":"system","tag":"div","control":{"kind":"switch"},"mode":"expertOnly","labelText":"k"}"#.to_string(),
            r#"{"id":"set-x","group":"system","tag":"div","control":{"kind":"switch"},"mode":"expertOnly","enabledWhen":"always"}"#.to_string(),
            r#"{"id":"set-x","group":"system","tag":"div","control":{"kind":"switch"},"mode":"expertOnly","factory":true}"#.to_string(),
            r#"{"id":"set-x","group":"system","tag":"div","control":{"kind":"range","min":0,"max":1,"step":0.1},"mode":"expertOnly","factory":0.6}"#.to_string(),
            r#"{"id":"set-x","group":"system","tag":"div","control":{"kind":"switch"},"mode":"expertOnly","factory":null}"#.to_string(),
            r#"{"group":"system","tag":"div","control":{"kind":"switch"},"mode":"expertOnly"}"#.to_string(),
            r#"{"id":"set-x","tag":"div","control":{"kind":"switch"},"mode":"expertOnly"}"#.to_string(),
            r#"{"id":"set-x","group":"system","control":{"kind":"switch"},"mode":"expertOnly"}"#.to_string(),
            r#"{"id":"set-x","group":"system","tag":"div","mode":"expertOnly"}"#.to_string(),
            r#"{"id":"set-x","group":"system","tag":"div","control":{"kind":"switch"}}"#.to_string(),
            r#"{"id":"set-x","group":"nowhere","tag":"div","control":{"kind":"switch"},"mode":"expertOnly"}"#.to_string(),
            r#"{"id":7,"group":"system","tag":"div","control":{"kind":"switch"},"mode":"expertOnly"}"#.to_string(),
            r#"{"id":"set-x","group":"system","tag":"div","control":{"kind":"select","options":[{"value":"a"}]},"mode":"expertOnly"}"#.to_string(),
            "null".to_string(),
            "[]".to_string(),
            r#""set-x""#.to_string(),
        ];
        for input in &rows {
            same_as_derived::<super::SettingRowSchema, derived::SettingRowSchema>(input);
        }
        let groups =
            r#"[{"group":"appearance","labelKey":"settings.group.appearance","icon":"i-palette"}]"#;
        let rules = r#"[{"id":"dep-overlay","key":"overlayEnabled"},{"id":"dep-proxy-manual","key":"proxyMode","equals":"manual"}]"#;
        let schemas = [
            format!(
                r#"{{"groups":{groups},"rows":[{row},{minimal}],"depRules":{rules},"normalOrder":["set-x"]}}"#
            ),
            format!(r#"{{"groups":{groups},"rows":[],"depRules":[],"normalOrder":[]}}"#),
            format!(
                r#"{{"groups":{groups},"rows":[],"depRules":[],"normalOrder":[],"replaysBytes":1048576}}"#
            ),
            format!(
                r#"{{"groups":{groups},"rows":[],"depRules":[],"normalOrder":[],"replaysBytes":null}}"#
            ),
            format!(
                r#"{{"groups":{groups},"rows":[],"depRules":[],"normalOrder":[],"replaysBytes":-1}}"#
            ),
            format!(r#"{{"groups":{groups},"rows":[{minimal}],"depRules":{rules}}}"#),
            r#"{"rows":[],"depRules":[],"normalOrder":[]}"#.to_string(),
            format!(
                r#"{{"groups":{groups},"rows":[{{"id":"x"}}],"depRules":[],"normalOrder":[]}}"#
            ),
            r#"{"groups":[{"group":"appearance"}],"rows":[],"depRules":[],"normalOrder":[]}"#
                .to_string(),
            format!(
                r#"{{"groups":{groups},"rows":[],"depRules":[{{"id":"d"}}],"normalOrder":[]}}"#
            ),
            format!(
                r#"{{"groups":{groups},"rows":[],"depRules":[{{"id":"d","key":"k","equals":null}}],"normalOrder":[]}}"#
            ),
        ];
        for input in &schemas {
            same_as_derived::<super::SettingsUiSchema, derived::SettingsUiSchema>(input);
        }
        for input in [
            r#"{"id":"b","labelKey":"k","variant":"ghost"}"#,
            r#"{"id":"b","labelKey":"k","icon":null,"variant":"ghost"}"#,
            r#"{"id":"b","labelKey":"k","icon":"i","variant":"loud"}"#,
            r#"{"id":"b","labelKey":"k"}"#,
            r#"{"labelKey":"k","variant":"ghost"}"#,
            "[]",
        ] {
            same_as_derived::<super::SettingButton, derived::SettingButton>(input);
        }
        for input in [
            r#"{"value":"lite","labelKey":"k","on":["showGrave"]}"#,
            r#"{"value":"lite","labelKey":"k","on":null}"#,
            r#"{"value":"lite","on":[]}"#,
        ] {
            same_as_derived::<super::SettingDetailLevel, derived::SettingDetailLevel>(input);
        }
        for input in [
            r#"{"key":"extraWindows","factory":false,"anchor":"set-extra-windows"}"#,
            r#"{"key":"extraWindows","factory":"no","anchor":"a"}"#,
            r#"{"key":"extraWindows","anchor":"a"}"#,
        ] {
            same_as_derived::<super::SettingExpertActiveEntry, derived::SettingExpertActiveEntry>(
                input,
            );
        }
        for input in [
            r##"{"color":"#f00","ariaKey":"d"}"##,
            r##"{"color":"#f00"}"##,
        ] {
            same_as_derived::<super::SettingColorDot, derived::SettingColorDot>(input);
        }
        for input in [
            r#"{"key":"settings.recordFriendly","fallback":"Count friendly matches in stats"}"#,
            r#"{"key":"k","fallback":"f","extra":1}"#,
            r#"{"key":"k"}"#,
            r#"{"fallback":"f"}"#,
            r#"{"key":1,"fallback":"f"}"#,
            "[]",
        ] {
            same_as_derived::<super::SettingSlotText, derived::SettingSlotText>(input);
        }
        for input in [
            r#"{"value":"zh-CN","label":"简体中文"}"#,
            r#"{"value":"zh-CN"}"#,
        ] {
            same_as_derived::<super::SettingLangOption, derived::SettingLangOption>(input);
        }
        for input in [
            r#"{"group":"data","labelKey":"k","icon":"i"}"#,
            r#"{"group":"data","labelKey":"k"}"#,
        ] {
            same_as_derived::<super::SettingGroupSchema, derived::SettingGroupSchema>(input);
        }
    }
}
