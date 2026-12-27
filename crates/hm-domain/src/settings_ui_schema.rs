//! 设置页宿主元数据：[`settings_ui_schema`] 填 `hm_contract::settings_ui::SettingsUiSchema`，
//! 经 `get-settings-ui-schema` 下发给 hm-ui 设置页（通用行组件按表渲染，设置行只写一份 view）。
//!
//! 整文件从 hm-app `src/settings/ui_schema.rs` 下沉到这里（测试随 `settings_ui_schema_tests.rs` 搬来），
//! 调用方直接从本模块引。原先的 `super::…`（hm-app `settings`）改指 [`crate::settings_rules`]。
//!
//! # 与 `SETTING_SCHEMA` 同源
//!
//! 表里**不抄**宿主已有的口径，构建时从源头取：滑杆 / 数字框的 min·max 取 [`crate::settings_rules::SETTING_NUM_RANGES`]，
//! 下拉 / 分段的选项值与顺序取 [`crate::settings_rules::setting_enum_values`] / `str_whitelist`（表里只写值 → 文案键），
//! 语言选项取 [`crate::settings_rules::SUPPORTED_LANGS`]，数字框默认值、取色「恢复默认」色、专家设置出厂值取
//! [`crate::settings_rules::default_settings_map`]。表驱动测试另把期望值逐项写死对拍，任何一边改了都红；
//! `SETTING_SCHEMA` 的每个键在这里**恰好一行**或登记在 [`HIDDEN_SETTING_KEYS`]。
//!
//! 设置页里不是「行」的块（外观组的预览 / 预设画廊 / 高级 JSON 折叠 / 「恢复全部」，悬浮层组的「复位布局」，
//! 计数器表，系统组的「重看引导 / 恢复上一个」与 `settings.hint1`，主播组的浏览器源地址与复制 / 轮换，
//! 数据组的「清空战绩」与备份说明折叠）不进本表，由 hm-ui 照 index.html 手写；其中挂依赖类的
//! （浏览器源两块挂 `dep-http`）用同一份 `deps_on` 判定。

use hm_contract::settings_ui::{
    SettingAside, SettingButton, SettingButtonVariant, SettingColorDot, SettingControl,
    SettingDepRule, SettingDetailLevel, SettingExpertActiveEntry, SettingGroup, SettingGroupSchema,
    SettingLangOption, SettingNormalWhen, SettingOption, SettingRowMode, SettingRowSchema,
    SettingRowTag, SettingSlotText, SettingsUiSchema,
};
use hm_contract::types::UiMode;
use serde_json::{Map, Value};

/* ─────────────────────────────── 表的形状 ─────────────────────────────── */

/// 一行的静态定义（`&'static` 版的 `SettingRowSchema`；数值范围 / 选项值 / 出厂值不在这里，构建时取源头）。
struct RowDef {
    id: &'static str,
    key: Option<&'static str>,
    group: SettingGroup,
    label_key: Option<&'static str>,
    label_id: Option<&'static str>,
    hint_key: Option<&'static str>,
    hint_id: Option<&'static str>,
    hint_class: Option<&'static str>,
    hint_tip_key: Option<&'static str>,
    col: bool,
    deps: &'static [&'static str],
    tag: SettingRowTag,
    new_in: Option<&'static str>,
    badge_key: Option<&'static str>,
    keywords_key: Option<&'static str>,
    control: Ctl,
    before: &'static [Aside],
    after: &'static [Aside],
    mode: SettingRowMode,
    normal_label_key: Option<&'static str>,
    normal_when: Option<SettingNormalWhen>,
    /// 标签槽现场填的文案：`(文案键, 缺键回退句)`
    label_text: Option<(&'static str, &'static str)>,
    /// 说明槽现场填的文案：`(文案键, 缺键回退句)`
    hint_text: Option<(&'static str, &'static str)>,
    enabled_when: Option<SettingNormalWhen>,
    hint_hidden_when: Option<SettingNormalWhen>,
}

/// 控件的静态定义（对应 `SettingControl`；min·max、选项值、默认值、出厂色由构建时补）。
#[derive(Clone, Copy)]
enum Ctl {
    Switch,
    Range {
        step: f64,
        /// 回显单位（缺省 = 百分比；按像素显示的行写 `px`）
        unit: Option<&'static str>,
    },
    Number {
        step: f64,
    },
    /// 值 → 文案键（值域与顺序以宿主枚举 / 白名单为准，见 [`options_of`]）
    Select(&'static [(&'static str, &'static str)]),
    Seg(&'static [(&'static str, &'static str)]),
    Text {
        placeholder: Option<&'static str>,
        browse: Option<Btn>,
    },
    Lang,
    Color {
        reset_id: &'static str,
        reset_aria_key: &'static str,
        hex_id: Option<&'static str>,
        dots: &'static [(&'static str, &'static str)],
    },
    Image,
    Secret {
        eye_id: &'static str,
        eye_aria_key: &'static str,
        autocomplete_off: bool,
    },
    Hotkey {
        clear_id: &'static str,
    },
    UiMode,
    Actions(&'static [Btn]),
    DetailLevel,
    ExpertActive,
}

#[derive(Clone, Copy)]
struct Btn {
    id: &'static str,
    label_key: &'static str,
    icon: Option<&'static str>,
    variant: SettingButtonVariant,
}

/// 行前后夹带的节点（目前只用到小标题与说明两种）。
#[derive(Clone, Copy)]
enum Aside {
    Title(&'static str),
    Hint(&'static str),
}

/// 每行默认值：`label` 根、开关、只在专家模式露出。
const BASE: RowDef = RowDef {
    id: "",
    key: None,
    group: SettingGroup::Appearance,
    label_key: None,
    label_id: None,
    hint_key: None,
    hint_id: None,
    hint_class: None,
    hint_tip_key: None,
    col: false,
    deps: &[],
    tag: SettingRowTag::Label,
    new_in: None,
    badge_key: None,
    keywords_key: None,
    control: Ctl::Switch,
    before: &[],
    after: &[],
    mode: SettingRowMode::ExpertOnly,
    normal_label_key: None,
    normal_when: None,
    label_text: None,
    hint_text: None,
    enabled_when: None,
    hint_hidden_when: None,
};

/* ─────────────────────────────── 组与依赖规则 ─────────────────────────────── */

/// 折叠组：导航顺序、组标题文案键、导航图标（`index.html` 的 `.settings-nav`）。
const GROUPS: [(SettingGroup, &str, &str); 7] = [
    (
        SettingGroup::Appearance,
        "settings.group.appearance",
        "i-palette",
    ),
    (SettingGroup::Overlay, "settings.group.overlay", "i-layers"),
    (SettingGroup::Modules, "settings.group.modules", "i-sliders"),
    (SettingGroup::Counters, "settings.group.counters", "i-tier"),
    (SettingGroup::System, "settings.group.system", "i-settings"),
    (SettingGroup::Streamer, "settings.group.streamer", "i-eye"),
    (SettingGroup::Data, "settings.group.data", "i-folder"),
];

const D_OVERLAY: &str = "dep-overlay";
const D_OBS: &str = "dep-obs";
const D_TWITCH: &str = "dep-twitch";
const D_HTTP: &str = "dep-http";
const D_TURN_SOUND: &str = "dep-turn-sound";
const D_CLOUD: &str = "dep-cloud";
const D_TRAY_RESIDENT: &str = "dep-tray-resident";
const D_TRAY: &str = "dep-tray";
const D_STREAMER: &str = "dep-streamer";
const D_PROXY_MANUAL: &str = "dep-proxy-manual";
const D_SKIN_COLOR: &str = "dep-skin-color";
const D_SKIN_IMAGE: &str = "dep-skin-image";
const D_COUNTERS: &str = "dep-counters";

/// 依赖规则：`(id, 键, 等于)`，`等于` 缺省 = 布尔键为真。
pub const DEP_RULES: [(&str, &str, Option<&str>); 13] = [
    (D_OVERLAY, "overlayEnabled", None),
    (D_OBS, "obsEnabled", None),
    (D_TWITCH, "twitchEnabled", None),
    (D_HTTP, "httpOverlayEnabled", None),
    (D_TURN_SOUND, "turnSound", None),
    (D_CLOUD, "cloudStatsEnabled", None),
    // 「关闭窗口时最小化到托盘」只在托盘常驻时才有意义（宿主 `couple_tray_patch` 兜底纠正）
    (D_TRAY_RESIDENT, "trayResident", None),
    // 「启动时最小化到托盘」只在关窗最小化到托盘时才有意义
    (D_TRAY, "minimizeToTray", None),
    (D_STREAMER, "streamerMode", None),
    // 代理地址只在「出网代理 = 手动指定」时生效（宿主只在 manual 时读它）
    (D_PROXY_MANUAL, "proxyMode", Some("manual")),
    // 背景两组：纯色 / 底图各自的子项
    (D_SKIN_COLOR, "skinBgMode", Some("color")),
    (D_SKIN_IMAGE, "skinBgMode", Some("image")),
    (D_COUNTERS, "showCounters", None),
];

/* ─────────────────────────────── 选项文案 ─────────────────────────────── */

const SKIN_BASE: &[(&str, &str)] = &[
    ("dark", "skin.baseDark"),
    ("light", "skin.baseLight"),
    ("auto", "skin.baseAuto"),
];
const OPP_ARENA_LEGENDARY_BUCKETS: &[(&str, &str)] = &[
    ("collapsed", "settings.oppArenaLegendaryBuckets.collapsed"),
    ("expanded", "settings.oppArenaLegendaryBuckets.expanded"),
    ("off", "settings.oppArenaLegendaryBuckets.off"),
];
const COUNTERS_LAYOUT: &[(&str, &str)] = &[
    ("panel", "settings.countersLayoutPanel"),
    ("hub", "settings.countersLayoutHub"),
    ("both", "settings.countersLayoutBoth"),
];
const SKIN_BG_MODE: &[(&str, &str)] = &[("color", "skin.color"), ("image", "skin.image")];
const SKIN_BG_FIT: &[(&str, &str)] = &[
    ("cover", "skin.fitCover"),
    ("contain", "skin.fitContain"),
    ("tile", "skin.fitTile"),
];
const SKIN_CLASS_SCHEME: &[(&str, &str)] = &[
    ("wow", "skin.classScheme.wow"),
    ("frame", "skin.classScheme.frame"),
];
const SKIN_SEMANTIC_SCHEME: &[(&str, &str)] = &[
    ("default", "skin.semanticScheme.default"),
    ("deuteranopia", "skin.semanticScheme.deuteranopia"),
    ("tritanopia", "skin.semanticScheme.tritanopia"),
    ("high-contrast", "skin.semanticScheme.highContrast"),
];
const PROXY_MODE: &[(&str, &str)] = &[
    ("system", "settings.proxyMode.system"),
    ("direct", "settings.proxyMode.direct"),
    ("manual", "settings.proxyMode.manual"),
];
const CONSTRUCTED_RANK: &[(&str, &str)] = &[
    ("legend-diamond", "slice.legend-diamond"),
    ("legend", "slice.legend"),
];
/// 构筑与战棋的时间窗拼写相同（past-seven / past-three）
const TIME_SLICE: &[(&str, &str)] = &[
    ("last-patch", "slice.last-patch"),
    ("past-seven", "slice.past-seven"),
    ("past-three", "slice.past-three"),
];
/// 竞技场时间窗拼写不同（past-3 而非 past-three，见 `str_whitelist`）
const ARENA_TIME_SLICE: &[(&str, &str)] = &[
    ("last-patch", "slice.last-patch"),
    ("current-season", "slice.current-season"),
    ("past-3", "slice.past-3"),
    ("past-7", "slice.past-7"),
    ("past-20", "slice.past-20"),
];
/// 语言下拉的自称（不翻译）
const LANG_LABELS: [(&str, &str); 2] = [("zh-CN", "简体中文"), ("en-US", "English")];

const ACCENT_DOTS: &[(&str, &str)] = &[
    ("#3b8de0", "a11y.accentBlue"),
    ("#30b0c7", "a11y.accentCyan"),
    ("#2fa3a0", "a11y.accentTeal"),
    ("#e0a13a", "a11y.accentAmber"),
    ("#d94f9a", "a11y.accentMagenta"),
    ("#6a7fe0", "a11y.accentIndigo"),
];

/* ─────────────────────────────── 按钮与固定文案 ─────────────────────────────── */

const HOTKEY_CLEAR_LABEL_KEY: &str = "settings.hotkeyClear";
/// 空值行的占位写清「未设置 · 点击后按组合键」
const HOTKEY_PLACEHOLDER_KEY: &str = "settings.hotkeyUnset";
const SKIN_BG_THUMB_ID: &str = "skin-bg-thumb";
const SKIN_BG_PICK: Btn = Btn {
    id: "btn-skin-bg-pick",
    label_key: "skin.pick",
    icon: Some("i-image"),
    variant: SettingButtonVariant::Secondary,
};
const SKIN_BG_REMOVE: Btn = Btn {
    id: "btn-skin-bg-remove",
    label_key: "skin.remove",
    icon: Some("i-trash"),
    variant: SettingButtonVariant::Ghost,
};
const HS_PATH_BROWSE: Btn = Btn {
    id: "btn-hspath-browse",
    label_key: "settings.hsPath.browse",
    icon: Some("i-folder"),
    variant: SettingButtonVariant::Secondary,
};
/// 数据与备份：备份 / 恢复 / 打开备份目录同处一行
const BACKUP_BUTTONS: &[Btn] = &[
    Btn {
        id: "btn-settings-backup",
        label_key: "btn.backup",
        icon: Some("i-download"),
        variant: SettingButtonVariant::Secondary,
    },
    Btn {
        id: "btn-settings-restore",
        label_key: "btn.restoreData",
        icon: Some("i-upload"),
        variant: SettingButtonVariant::Secondary,
    },
    Btn {
        id: "btn-settings-open-backups",
        label_key: "btn.openBackups",
        icon: Some("i-folder"),
        variant: SettingButtonVariant::Ghost,
    },
];
const EXPERT_ACTIVE_VIEW: Btn = Btn {
    id: "btn-expert-active-view",
    label_key: "settings.expertActive.view",
    icon: None,
    variant: SettingButtonVariant::Secondary,
};
/// 「正在生效的专家设置」的说明：按条数取复数，`{n}` 条数、`{names}` 各行标签
const EXPERT_ACTIVE_SUMMARY_KEY: &str = "settings.expertActive.hint";
const V091: Option<&str> = Some("0.9.1");

/* ─────────────────────────────── 行表 ─────────────────────────────── */

/// 设置页行表。**数组顺序即专家模式的页面顺序**，同组的行连续、组序同 [`GROUPS`]。
const ROWS: &[RowDef] = &[
    /* ── 外观 ── */
    RowDef {
        id: "set-opacity",
        key: Some("overlayOpacity"),
        group: SettingGroup::Appearance,
        label_key: Some("settings.overlayOpacity"),
        deps: &[D_OVERLAY],
        control: Ctl::Range {
            step: 0.02,
            unit: None,
        },
        mode: SettingRowMode::Both,
        ..BASE
    },
    RowDef {
        id: "set-scale",
        key: Some("overlayScale"),
        group: SettingGroup::Appearance,
        label_key: Some("settings.overlayScale"),
        deps: &[D_OVERLAY],
        control: Ctl::Range {
            step: 0.05,
            unit: None,
        },
        mode: SettingRowMode::Both,
        ..BASE
    },
    RowDef {
        id: "set-font-scale",
        key: Some("overlayFontScale"),
        group: SettingGroup::Appearance,
        label_key: Some("settings.fontScale"),
        deps: &[D_OVERLAY],
        control: Ctl::Range {
            step: 0.05,
            unit: None,
        },
        ..BASE
    },
    RowDef {
        id: "set-skin-base",
        key: Some("skinBase"),
        label_key: Some("skin.base"),
        tag: SettingRowTag::Div,
        new_in: V091,
        control: Ctl::Seg(SKIN_BASE),
        mode: SettingRowMode::Both,
        // 「基底」离开外观组就没了上下文，普通模式借组名「外观」
        normal_label_key: Some("settings.group.appearance"),
        ..BASE
    },
    RowDef {
        id: "set-skin-bg-mode",
        key: Some("skinBgMode"),
        label_key: Some("skin.bgMode"),
        tag: SettingRowTag::Div,
        new_in: V091,
        control: Ctl::Seg(SKIN_BG_MODE),
        ..BASE
    },
    RowDef {
        id: "set-skin-bg-color",
        key: Some("skinBgColor"),
        label_key: Some("skin.color"),
        deps: &[D_SKIN_COLOR],
        tag: SettingRowTag::Div,
        new_in: V091,
        control: Ctl::Color {
            reset_id: "btn-skin-bg-color-reset",
            reset_aria_key: "a11y.resetBgColor",
            hex_id: Some("skin-bg-hex"),
            dots: &[],
        },
        ..BASE
    },
    RowDef {
        // 写 skinBgImage，但值由「选择 / 移除」经 skin-pick-image / skin-remove-image 写回
        id: "set-skin-bg-image-row",
        key: Some("skinBgImage"),
        label_key: Some("skin.image"),
        deps: &[D_SKIN_IMAGE],
        tag: SettingRowTag::Div,
        new_in: V091,
        control: Ctl::Image,
        ..BASE
    },
    RowDef {
        id: "set-skin-bg-mask",
        key: Some("skinBgMask"),
        label_key: Some("skin.mask"),
        deps: &[D_SKIN_IMAGE],
        tag: SettingRowTag::Div,
        new_in: V091,
        control: Ctl::Range {
            step: 0.05,
            unit: None,
        },
        ..BASE
    },
    RowDef {
        // 「模糊仅作用于底图」这行说明已删：标签原话复述
        id: "set-skin-bg-blur",
        key: Some("skinBgBlur"),
        label_key: Some("skin.blur"),
        deps: &[D_SKIN_IMAGE],
        tag: SettingRowTag::Div,
        new_in: V091,
        // 数值标签按 px 显示
        control: Ctl::Range {
            step: 1.0,
            unit: Some("px"),
        },
        ..BASE
    },
    RowDef {
        id: "set-skin-bg-fit",
        key: Some("skinBgFit"),
        label_key: Some("skin.fit"),
        deps: &[D_SKIN_IMAGE],
        tag: SettingRowTag::Div,
        new_in: V091,
        control: Ctl::Select(SKIN_BG_FIT),
        ..BASE
    },
    RowDef {
        id: "set-skin-accent",
        key: Some("skinAccent"),
        label_key: Some("skin.accent"),
        tag: SettingRowTag::Div,
        new_in: V091,
        control: Ctl::Color {
            reset_id: "btn-skin-accent-reset",
            reset_aria_key: "a11y.resetAccent",
            hex_id: None,
            dots: ACCENT_DOTS,
        },
        ..BASE
    },
    RowDef {
        id: "set-skin-class-scheme",
        key: Some("skinClassScheme"),
        label_key: Some("skin.classScheme"),
        tag: SettingRowTag::Div,
        new_in: V091,
        control: Ctl::Select(SKIN_CLASS_SCHEME),
        ..BASE
    },
    RowDef {
        id: "set-skin-semantic-scheme",
        key: Some("skinSemanticScheme"),
        label_key: Some("skin.semanticScheme"),
        tag: SettingRowTag::Div,
        new_in: V091,
        control: Ctl::Select(SKIN_SEMANTIC_SCHEME),
        ..BASE
    },
    /* ── 悬浮层（不透明度 / 大小 / 字号两种模式下都在本组） ── */
    RowDef {
        id: "set-overlay",
        key: Some("overlayEnabled"),
        group: SettingGroup::Overlay,
        label_key: Some("settings.overlayEnabled"),
        mode: SettingRowMode::Both,
        ..BASE
    },
    RowDef {
        id: "set-extra-windows",
        key: Some("extraWindows"),
        group: SettingGroup::Overlay,
        label_key: Some("settings.extraWindows"),
        hint_key: Some("settings.extraWindowsHint"),
        hint_tip_key: Some("settings.extraWindowsHintMore"),
        deps: &[D_OVERLAY],
        ..BASE
    },
    RowDef {
        id: "set-showopp",
        key: Some("showOpponentPanel"),
        group: SettingGroup::Overlay,
        label_key: Some("settings.showOpp"),
        deps: &[D_OVERLAY],
        ..BASE
    },
    RowDef {
        // 锁上之后普通模式也得能在这里解
        id: "set-clickthrough",
        key: Some("clickThroughLocked"),
        group: SettingGroup::Overlay,
        label_key: Some("settings.clickThrough"),
        deps: &[D_OVERLAY],
        mode: SettingRowMode::Both,
        ..BASE
    },
    RowDef {
        id: "set-hotkey",
        key: Some("hotkeyToggleOverlay"),
        group: SettingGroup::Overlay,
        label_key: Some("settings.hotkey"),
        keywords_key: Some("settings.hotkey.keywords"),
        deps: &[D_OVERLAY],
        control: Ctl::Hotkey {
            clear_id: "btn-hotkey-clear",
        },
        mode: SettingRowMode::Both,
        ..BASE
    },
    RowDef {
        id: "set-hotkey-lock",
        key: Some("hotkeyToggleLock"),
        group: SettingGroup::Overlay,
        label_key: Some("settings.hotkeyLock"),
        keywords_key: Some("settings.hotkey.keywords"),
        deps: &[D_OVERLAY],
        control: Ctl::Hotkey {
            clear_id: "btn-hotkey-clear-lock",
        },
        ..BASE
    },
    RowDef {
        id: "set-pool-scroll-binding",
        key: Some(hm_contract::hotkey::POOL_HOLD_SETTING),
        group: SettingGroup::Overlay,
        label_key: Some("settings.poolScrollBinding"),
        hint_key: Some("settings.poolScrollBindingHint"),
        deps: &[D_OVERLAY],
        control: Ctl::Hotkey {
            clear_id: "btn-pool-scroll-clear",
        },
        mode: SettingRowMode::Both,
        ..BASE
    },
    RowDef {
        id: "set-hotkey-panel-deck",
        key: Some("hotkeyPanelDeck"),
        group: SettingGroup::Overlay,
        label_key: Some("settings.hotkeyPanelDeck"),
        keywords_key: Some("settings.hotkey.keywords"),
        deps: &[D_OVERLAY],
        control: Ctl::Hotkey {
            clear_id: "btn-hotkey-clear-panel-deck",
        },
        ..BASE
    },
    RowDef {
        id: "set-hotkey-panel-opp",
        key: Some("hotkeyPanelOpp"),
        group: SettingGroup::Overlay,
        label_key: Some("settings.hotkeyPanelOpp"),
        keywords_key: Some("settings.hotkey.keywords"),
        deps: &[D_OVERLAY],
        control: Ctl::Hotkey {
            clear_id: "btn-hotkey-clear-panel-opp",
        },
        ..BASE
    },
    RowDef {
        id: "set-hotkey-panel-bg",
        key: Some("hotkeyPanelBg"),
        group: SettingGroup::Overlay,
        label_key: Some("settings.hotkeyPanelBg"),
        keywords_key: Some("settings.hotkey.keywords"),
        deps: &[D_OVERLAY],
        control: Ctl::Hotkey {
            clear_id: "btn-hotkey-clear-panel-bg",
        },
        ..BASE
    },
    RowDef {
        id: "set-hotkey-panel-arena",
        key: Some("hotkeyPanelArena"),
        group: SettingGroup::Overlay,
        label_key: Some("settings.hotkeyPanelArena"),
        keywords_key: Some("settings.hotkey.keywords"),
        deps: &[D_OVERLAY],
        control: Ctl::Hotkey {
            clear_id: "btn-hotkey-clear-panel-arena",
        },
        ..BASE
    },
    RowDef {
        id: "set-hotkey-next-deck",
        key: Some("hotkeyNextDeck"),
        group: SettingGroup::Overlay,
        label_key: Some("settings.hotkeyNextDeck"),
        keywords_key: Some("settings.hotkey.keywords"),
        deps: &[D_OVERLAY],
        control: Ctl::Hotkey {
            clear_id: "btn-hotkey-clear-next-deck",
        },
        ..BASE
    },
    RowDef {
        id: "set-hide-unfocused",
        key: Some("overlayHideWhenUnfocused"),
        group: SettingGroup::Overlay,
        label_key: Some("settings.overlayHideWhenUnfocused"),
        deps: &[D_OVERLAY],
        ..BASE
    },
    RowDef {
        id: "set-notify-turn",
        key: Some("notifyTurnFlash"),
        group: SettingGroup::Overlay,
        label_key: Some("settings.notifyTurnFlash"),
        deps: &[D_OVERLAY],
        ..BASE
    },
    RowDef {
        id: "set-turn-sound",
        key: Some("turnSound"),
        group: SettingGroup::Overlay,
        label_key: Some("settings.turnSound"),
        deps: &[D_OVERLAY],
        ..BASE
    },
    RowDef {
        // 依赖行套依赖行：回合音量 = 回合提示音 AND 悬浮层
        id: "set-turn-volume",
        key: Some("turnSoundVolume"),
        group: SettingGroup::Overlay,
        label_key: Some("settings.turnSoundVolume"),
        deps: &[D_TURN_SOUND, D_OVERLAY],
        control: Ctl::Range {
            step: 0.05,
            unit: None,
        },
        after: &[Aside::Hint("settings.hint2")],
        ..BASE
    },
    RowDef {
        // 普通模式专属：一次写档位的全部 show* 键，不挂 data-setting；悬浮层关掉时跟其它悬浮层项一起灰
        id: "set-detail-level",
        group: SettingGroup::Overlay,
        label_key: Some("settings.overlayDensity"),
        // 两档是累进的（标准 = 简洁 + 对手面板 / 奥秘 / 回合计时 / 牌库推算），标题看不出来，补一行说明
        hint_key: Some("settings.overlayDensityHint"),
        deps: &[D_OVERLAY],
        tag: SettingRowTag::Div,
        control: Ctl::DetailLevel,
        mode: SettingRowMode::NormalOnly,
        ..BASE
    },
    /* ── 模块开关 ── */
    RowDef {
        id: "set-show-counters",
        key: Some("showCounters"),
        group: SettingGroup::Modules,
        label_key: Some("settings.showCounters"),
        deps: &[D_OVERLAY],
        // 「点击卡牌可查看大图与它生成的牌」挪到「卡组面板」小标题下
        before: &[
            Aside::Title("settings.modules.deckPanel"),
            Aside::Hint("settings.hint3"),
        ],
        ..BASE
    },
    RowDef {
        id: "set-overlay-counters-layout",
        key: Some("overlayCountersLayout"),
        group: SettingGroup::Modules,
        label_key: Some("settings.overlayCountersLayout"),
        hint_key: Some("settings.overlayCountersLayoutHint"),
        hint_class: Some("hint"),
        deps: &[D_OVERLAY, D_COUNTERS],
        tag: SettingRowTag::Div,
        control: Ctl::Seg(COUNTERS_LAYOUT),
        ..BASE
    },
    RowDef {
        id: "set-overlay-counters-hub-scale",
        key: Some("overlayCountersHubScale"),
        group: SettingGroup::Modules,
        label_key: Some("settings.overlayCountersHubScale"),
        hint_key: Some("settings.overlayCountersHubScaleHint"),
        hint_class: Some("hint"),
        deps: &[D_OVERLAY, D_COUNTERS],
        tag: SettingRowTag::Div,
        control: Ctl::Range {
            step: 0.05,
            unit: None,
        },
        ..BASE
    },
    RowDef {
        id: "set-show-grave",
        key: Some("showGrave"),
        group: SettingGroup::Modules,
        label_key: Some("settings.showGrave"),
        deps: &[D_OVERLAY],
        ..BASE
    },
    RowDef {
        id: "set-show-timer",
        key: Some("showTimer"),
        group: SettingGroup::Modules,
        label_key: Some("settings.showTimer"),
        deps: &[D_OVERLAY],
        ..BASE
    },
    RowDef {
        id: "set-show-effects",
        key: Some("showEffects"),
        group: SettingGroup::Modules,
        label_key: Some("settings.showEffects"),
        deps: &[D_OVERLAY],
        ..BASE
    },
    RowDef {
        id: "set-show-playorder",
        key: Some("showPlayOrder"),
        group: SettingGroup::Modules,
        label_key: Some("settings.showPlayOrder"),
        deps: &[D_OVERLAY],
        ..BASE
    },
    RowDef {
        id: "set-show-discover",
        key: Some("showDiscover"),
        group: SettingGroup::Modules,
        label_key: Some("settings.showDiscover"),
        deps: &[D_OVERLAY],
        ..BASE
    },
    RowDef {
        id: "set-show-session",
        key: Some("showSession"),
        group: SettingGroup::Modules,
        label_key: Some("settings.showSession"),
        deps: &[D_OVERLAY],
        ..BASE
    },
    RowDef {
        // 奥秘助手说明挂在本行（原挂在计数器组末尾）
        id: "set-show-secrets",
        key: Some("showSecrets"),
        group: SettingGroup::Modules,
        label_key: Some("settings.showSecrets"),
        hint_key: Some("settings.hint4"),
        hint_class: Some("hint"),
        deps: &[D_OVERLAY],
        before: &[Aside::Title("settings.modules.oppBg")],
        ..BASE
    },
    RowDef {
        id: "set-show-opp-hand-markers",
        key: Some("showOppHandMarkers"),
        group: SettingGroup::Modules,
        label_key: Some("settings.showOppHandMarkers"),
        hint_key: Some("settings.showOppHandMarkersHint"),
        hint_class: Some("hint"),
        deps: &[D_OVERLAY],
        ..BASE
    },
    RowDef {
        id: "set-show-oppdeckguess",
        key: Some("showOppDeckGuess"),
        group: SettingGroup::Modules,
        label_key: Some("settings.showOppDeckGuess"),
        deps: &[D_OVERLAY],
        ..BASE
    },
    RowDef {
        id: "set-opp-show-arena-legendary-buckets",
        key: Some("oppShowArenaLegendaryBuckets"),
        group: SettingGroup::Modules,
        tag: SettingRowTag::Div,
        label_key: Some("settings.oppShowArenaLegendaryBuckets"),
        hint_key: Some("settings.oppShowArenaLegendaryBucketsHint"),
        hint_class: Some("hint"),
        deps: &[D_OVERLAY],
        control: Ctl::Seg(OPP_ARENA_LEGENDARY_BUCKETS),
        ..BASE
    },
    RowDef {
        id: "set-overlay-show-drawn",
        key: Some("overlayShowDrawn"),
        group: SettingGroup::Modules,
        label_key: Some("settings.overlayShowDrawn"),
        hint_key: Some("settings.overlayShowDrawnHint"),
        hint_class: Some("hint"),
        deps: &[D_OVERLAY],
        ..BASE
    },
    RowDef {
        id: "set-overlay-draw-odds",
        key: Some("overlayDrawOdds"),
        group: SettingGroup::Modules,
        label_key: Some("settings.overlayDrawOdds"),
        hint_key: Some("settings.overlayDrawOddsHint"),
        hint_class: Some("hint"),
        deps: &[D_OVERLAY],
        ..BASE
    },
    RowDef {
        id: "set-mulligan-linger",
        key: Some("mulliganLingerMode"),
        group: SettingGroup::Modules,
        tag: SettingRowTag::Div,
        label_key: Some("settings.mulliganLingerMode"),
        hint_key: Some("settings.mulliganLingerModeHint"),
        hint_class: Some("hint"),
        deps: &[D_OVERLAY],
        control: Ctl::Seg(&[
            ("off", "settings.mulliganLinger.off"),
            ("5", "settings.mulliganLinger.5"),
            ("10", "settings.mulliganLinger.10"),
            ("persist", "settings.mulliganLinger.persist"),
        ]),
        ..BASE
    },
    RowDef {
        id: "set-arena-show-current-options",
        key: Some("arenaShowCurrentOptions"),
        group: SettingGroup::Modules,
        label_key: Some("settings.arenaShowCurrentOptions"),
        hint_key: Some("settings.arenaShowCurrentOptionsHint"),
        hint_class: Some("hint"),
        deps: &[D_OVERLAY],
        ..BASE
    },
    RowDef {
        id: "set-show-board-play-order",
        key: Some("showBoardPlayOrder"),
        group: SettingGroup::Modules,
        label_key: Some("settings.showBoardPlayOrder"),
        hint_key: Some("settings.showBoardPlayOrderHint"),
        hint_class: Some("hint"),
        deps: &[D_OVERLAY],
        ..BASE
    },
    RowDef {
        id: "set-overlay-show-stats-change",
        key: Some("overlayShowStatsChange"),
        group: SettingGroup::Modules,
        label_key: Some("settings.overlayShowStatsChange"),
        hint_key: Some("settings.overlayShowStatsChangeHint"),
        hint_class: Some("hint"),
        deps: &[D_OVERLAY],
        ..BASE
    },
    RowDef {
        id: "set-overlay-show-plagues-on-top",
        key: Some("overlayShowPlaguesOnTop"),
        group: SettingGroup::Modules,
        label_key: Some("settings.overlayShowPlaguesOnTop"),
        hint_key: Some("settings.overlayShowPlaguesOnTopHint"),
        hint_class: Some("hint"),
        deps: &[D_OVERLAY],
        ..BASE
    },
    RowDef {
        id: "set-sort-hand-by-zone-order",
        key: Some("sortHandByZoneOrder"),
        group: SettingGroup::Modules,
        label_key: Some("settings.sortHandByZoneOrder"),
        hint_key: Some("settings.sortHandByZoneOrderHint"),
        hint_class: Some("hint"),
        deps: &[D_OVERLAY],
        ..BASE
    },
    RowDef {
        id: "set-show-bg",
        key: Some("showBgPanel"),
        group: SettingGroup::Modules,
        label_key: Some("settings.showBgPanel"),
        deps: &[D_OVERLAY],
        ..BASE
    },
    /* ── 系统 ── */
    RowDef {
        // 语言走专用 set-lang；这里登记它对应的键
        id: "set-lang",
        key: Some("lang"),
        group: SettingGroup::System,
        label_key: Some("settings.language"),
        control: Ctl::Lang,
        mode: SettingRowMode::Both,
        ..BASE
    },
    RowDef {
        id: "set-autodetect",
        key: Some("autoDetectDeck"),
        group: SettingGroup::System,
        label_key: Some("settings.autoDetect"),
        ..BASE
    },
    RowDef {
        // 安装目录不必手敲，右侧「浏览…」
        id: "set-hspath",
        key: Some("hsPath"),
        group: SettingGroup::System,
        label_key: Some("settings.hsPath"),
        col: true,
        control: Ctl::Text {
            placeholder: None,
            browse: Some(HS_PATH_BROWSE),
        },
        ..BASE
    },
    RowDef {
        // 托盘常驻与关窗行为是分开的两项
        id: "set-tray-resident",
        key: Some("trayResident"),
        group: SettingGroup::System,
        label_key: Some("settings.trayResident"),
        hint_key: Some("settings.trayResidentHint"),
        mode: SettingRowMode::Both,
        ..BASE
    },
    RowDef {
        id: "set-tray",
        key: Some("minimizeToTray"),
        group: SettingGroup::System,
        label_key: Some("settings.tray"),
        hint_key: Some("settings.trayHint"),
        deps: &[D_TRAY_RESIDENT],
        mode: SettingRowMode::Both,
        ..BASE
    },
    RowDef {
        id: "set-start-minimized",
        key: Some("startMinimized"),
        group: SettingGroup::System,
        label_key: Some("settings.startMinimized"),
        hint_key: Some("settings.startMinimizedHint"),
        deps: &[D_TRAY, D_TRAY_RESIDENT],
        ..BASE
    },
    RowDef {
        id: "set-autolaunch",
        key: Some("autoLaunch"),
        group: SettingGroup::System,
        label_key: Some("settings.autoLaunch"),
        mode: SettingRowMode::Both,
        ..BASE
    },
    RowDef {
        id: "set-clipboard",
        key: Some("clipboardWatch"),
        group: SettingGroup::System,
        label_key: Some("settings.clipboardWatch"),
        ..BASE
    },
    RowDef {
        // 识别到卡组码的系统通知可关（主播频繁复制卡组码）
        id: "set-clipboard-notify",
        key: Some("clipboardNotify"),
        group: SettingGroup::System,
        label_key: Some("settings.clipboardNotify"),
        hint_key: Some("settings.clipboardNotifyHint"),
        ..BASE
    },
    RowDef {
        // 说明槽默认藏着，没配更新源时由页面填字露出；普通模式只在配了更新源时出这一行
        id: "set-updates",
        key: Some("checkUpdates"),
        group: SettingGroup::System,
        label_key: Some("settings.checkUpdates"),
        hint_id: Some("set-updates-nosource"),
        hint_class: Some("hint hidden"),
        mode: SettingRowMode::Both,
        normal_when: Some(SettingNormalWhen::UpdateSourceConfigured),
        // 没配更新源时禁用开关、说明槽露出并填字（由表给，前端不按行 id 特判）
        hint_text: Some((
            "settings.checkUpdates.noSource",
            "Update source not configured; this feature is unavailable",
        )),
        enabled_when: Some(SettingNormalWhen::UpdateSourceConfigured),
        hint_hidden_when: Some(SettingNormalWhen::UpdateSourceConfigured),
        ..BASE
    },
    RowDef {
        // 行内说明 ≤60 字，WPAD → PAC → 固定代理 → 直连的细节进「更多说明」
        id: "set-proxy-mode",
        key: Some("proxyMode"),
        group: SettingGroup::System,
        label_key: Some("settings.proxyMode"),
        hint_key: Some("settings.proxyHint"),
        hint_tip_key: Some("settings.proxyHintMore"),
        control: Ctl::Select(PROXY_MODE),
        ..BASE
    },
    RowDef {
        // 只在「出网代理 = 手动指定」时可填
        id: "set-proxy-url",
        key: Some("proxyUrl"),
        group: SettingGroup::System,
        label_key: Some("settings.proxyUrl"),
        col: true,
        deps: &[D_PROXY_MANUAL],
        control: Ctl::Text {
            placeholder: Some("http://127.0.0.1:7890"),
            browse: None,
        },
        ..BASE
    },
    RowDef {
        // 卡图连不上时按卡名去国服官网卡库取中文卡图（缺省关）
        id: "set-cn-cards-fallback",
        key: Some("cnCardsFallback"),
        group: SettingGroup::System,
        label_key: Some("settings.cnCardsFallback"),
        hint_key: Some("settings.cnCardsFallback.tip"),
        hint_class: Some("hint"),
        hint_tip_key: Some("settings.cnCardsFallback.tipMore"),
        ..BASE
    },
    RowDef {
        id: "set-cloud-stats",
        key: Some("cloudStatsEnabled"),
        group: SettingGroup::System,
        label_key: Some("settings.cloudStats"),
        hint_key: Some("settings.cloudStatsHint"),
        keywords_key: Some("settings.cloudStats.keywords"),
        mode: SettingRowMode::Both,
        ..BASE
    },
    RowDef {
        id: "set-constructed-rank",
        key: Some("constructedRank"),
        group: SettingGroup::System,
        label_key: Some("settings.constructedRank"),
        deps: &[D_CLOUD],
        control: Ctl::Select(CONSTRUCTED_RANK),
        ..BASE
    },
    RowDef {
        id: "set-constructed-time",
        key: Some("constructedTime"),
        group: SettingGroup::System,
        label_key: Some("settings.constructedTime"),
        deps: &[D_CLOUD],
        control: Ctl::Select(TIME_SLICE),
        ..BASE
    },
    RowDef {
        id: "set-bg-time",
        key: Some("bgTimeSlice"),
        group: SettingGroup::System,
        label_key: Some("settings.bgTimeSlice"),
        hint_key: Some("settings.bgTimeSliceHint"),
        deps: &[D_CLOUD],
        control: Ctl::Select(TIME_SLICE),
        ..BASE
    },
    RowDef {
        id: "set-arena-time",
        key: Some("arenaTimeSlice"),
        group: SettingGroup::System,
        label_key: Some("settings.arenaTimeSlice"),
        hint_key: Some("settings.arenaTimeSliceHint"),
        deps: &[D_CLOUD],
        control: Ctl::Select(ARENA_TIME_SLICE),
        ..BASE
    },
    RowDef {
        // 内存读取放行进普通模式，与云统计并列
        id: "set-memory-reader",
        key: Some("memoryReaderEnabled"),
        group: SettingGroup::System,
        label_key: Some("settings.memoryReader"),
        hint_key: Some("settings.memoryReaderHint"),
        hint_tip_key: Some("settings.memoryReaderHintMore"),
        badge_key: Some("settings.experimental"),
        keywords_key: Some("settings.memoryReader.keywords"),
        mode: SettingRowMode::Both,
        ..BASE
    },
    RowDef {
        // 普通模式专属：只在专家模式露出、却在普通模式照常生效的设置偏离出厂值时出
        id: "set-expert-active",
        group: SettingGroup::System,
        label_key: Some("settings.expertActive"),
        tag: SettingRowTag::Div,
        control: Ctl::ExpertActive,
        mode: SettingRowMode::NormalOnly,
        normal_when: Some(SettingNormalWhen::ExpertActive),
        ..BASE
    },
    RowDef {
        // index.html 手写行 `[data-ui-mode-row]`：普通 / 专家模式开关，两种模式都在，普通模式固定收尾
        id: "set-ui-mode",
        key: Some("uiMode"),
        group: SettingGroup::System,
        label_key: Some("settings.uiMode"),
        hint_key: Some("settings.uiModeHint"),
        // 切换会改写哪些设置、怎么退回的全文在 ⓘ
        hint_tip_key: Some("settings.uiModeHintMore"),
        tag: SettingRowTag::Div,
        control: Ctl::UiMode,
        before: &[Aside::Title("settings.group.guide")],
        mode: SettingRowMode::Both,
        ..BASE
    },
    /* ── 主播工具 ── */
    RowDef {
        id: "set-streamer-mode",
        key: Some("streamerMode"),
        group: SettingGroup::Streamer,
        label_key: Some("settings.streamerMode"),
        after: &[
            Aside::Hint("settings.streamerModeHint1"),
            Aside::Hint("settings.streamerModeHint2"),
            Aside::Hint("settings.streamerModeHint3"),
        ],
        ..BASE
    },
    RowDef {
        id: "set-streamer-mask-always",
        key: Some("streamerMaskAlways"),
        group: SettingGroup::Streamer,
        label_key: Some("settings.streamerMaskAlways"),
        deps: &[D_STREAMER],
        ..BASE
    },
    RowDef {
        id: "set-obs-enabled",
        key: Some("obsEnabled"),
        group: SettingGroup::Streamer,
        label_key: Some("settings.obsEnabled"),
        ..BASE
    },
    RowDef {
        id: "set-obs-url",
        key: Some("obsUrl"),
        group: SettingGroup::Streamer,
        label_key: Some("settings.obsUrl"),
        hint_key: Some("settings.obsHint"),
        hint_tip_key: Some("settings.obsHintMore"),
        col: true,
        deps: &[D_OBS],
        control: Ctl::Text {
            placeholder: Some("ws://127.0.0.1:4455"),
            browse: None,
        },
        ..BASE
    },
    RowDef {
        id: "set-obs-password",
        key: Some("obsPassword"),
        group: SettingGroup::Streamer,
        label_key: Some("settings.obsPassword"),
        col: true,
        deps: &[D_OBS],
        control: Ctl::Secret {
            eye_id: "btn-obs-password-eye",
            eye_aria_key: "a11y.toggleSecret",
            autocomplete_off: false,
        },
        ..BASE
    },
    RowDef {
        id: "set-obs-allow-remote",
        key: Some("obsAllowRemote"),
        group: SettingGroup::Streamer,
        label_key: Some("settings.obsAllowRemote"),
        hint_key: Some("settings.obsAllowRemoteHint"),
        hint_tip_key: Some("settings.obsAllowRemoteHintMore"),
        deps: &[D_OBS],
        ..BASE
    },
    RowDef {
        id: "set-twitch",
        key: Some("twitchEnabled"),
        group: SettingGroup::Streamer,
        label_key: Some("settings.streamer.twitchEnabled"),
        ..BASE
    },
    RowDef {
        id: "set-twitch-channel",
        key: Some("twitchChannel"),
        group: SettingGroup::Streamer,
        label_key: Some("settings.streamer.twitchChannel"),
        col: true,
        deps: &[D_TWITCH],
        control: Ctl::Text {
            placeholder: None,
            browse: None,
        },
        ..BASE
    },
    RowDef {
        id: "set-twitch-nick",
        key: Some("twitchNick"),
        group: SettingGroup::Streamer,
        label_key: Some("settings.streamer.twitchNick"),
        hint_key: Some("settings.streamer.twitchNickHint"),
        col: true,
        deps: &[D_TWITCH],
        control: Ctl::Text {
            placeholder: None,
            browse: None,
        },
        ..BASE
    },
    RowDef {
        id: "set-twitch-oauth",
        key: Some("twitchOauth"),
        group: SettingGroup::Streamer,
        label_key: Some("settings.streamer.twitchOauth"),
        hint_key: Some("settings.streamer.twitchOauthHint"),
        hint_tip_key: Some("settings.streamer.twitchOauthHintMore"),
        col: true,
        deps: &[D_TWITCH],
        control: Ctl::Secret {
            eye_id: "btn-twitch-oauth-eye",
            eye_aria_key: "a11y.toggleToken",
            autocomplete_off: true,
        },
        ..BASE
    },
    RowDef {
        id: "set-http-overlay",
        key: Some("httpOverlayEnabled"),
        group: SettingGroup::Streamer,
        label_key: Some("settings.streamer.httpOverlayEnabled"),
        ..BASE
    },
    RowDef {
        id: "set-http-overlay-port",
        key: Some("httpOverlayPort"),
        group: SettingGroup::Streamer,
        label_key: Some("settings.streamer.httpOverlayPort"),
        col: true,
        deps: &[D_HTTP],
        control: Ctl::Number { step: 1.0 },
        ..BASE
    },
    /* ── 数据 ── */
    RowDef {
        id: "set-save-replay-snippets",
        key: Some("saveReplaySnippets"),
        group: SettingGroup::Data,
        label_key: Some("settings.saveReplaySnippets"),
        hint_key: Some("settings.saveReplaySnippetsHint"),
        hint_class: Some("hint"),
        mode: SettingRowMode::Both,
        ..BASE
    },
    RowDef {
        // 好友对战是否计入战绩：标签 / 说明由页面现场填字（没有固定文案键）
        id: "set-record-friendly",
        key: Some("recordFriendlyMatches"),
        group: SettingGroup::Data,
        label_id: Some("set-record-friendly-label"),
        hint_id: Some("set-record-friendly-hint"),
        hint_class: Some("hint"),
        label_text: Some(("settings.recordFriendly", "Count friendly matches in stats")),
        hint_text: Some((
            "settings.recordFriendlyHint",
            "When off, matches against friends are no longer recorded in stats",
        )),
        ..BASE
    },
    RowDef {
        // 内置示例 meta 是合成占位数，默认不上屏；只有截图 / 演示才需要，留在数据组
        id: "set-meta-demo-mode",
        key: Some("metaDemoMode"),
        group: SettingGroup::Data,
        label_key: Some("settings.metaDemoMode"),
        hint_key: Some("settings.metaDemoMode.tip"),
        hint_class: Some("hint"),
        ..BASE
    },
    RowDef {
        // index.html 手写行：备份 / 恢复 / 打开备份目录，普通模式平铺也带这一行
        id: "set-data-backup-row",
        group: SettingGroup::Data,
        label_key: Some("settings.dataBackup"),
        hint_key: Some("settings.dataBackupHint"),
        tag: SettingRowTag::Div,
        control: Ctl::Actions(BACKUP_BUTTONS),
        mode: SettingRowMode::Both,
        ..BASE
    },
    RowDef {
        // 用户 2026-10-11 裁定：备份占用上限（GB，0 = 不限）；超出时自动清理较旧的自动备份，手动备份请用户选
        id: "set-backup-quota",
        key: Some("backupQuotaGb"),
        group: SettingGroup::Data,
        label_key: Some("settings.backupQuotaGb"),
        hint_key: Some("settings.backupQuotaGbHint"),
        hint_class: Some("hint"),
        col: true,
        control: Ctl::Number { step: 0.5 },
        // 与超限弹窗配套：普通模式也要能改（紧跟「数据与备份」行）
        mode: SettingRowMode::Both,
        ..BASE
    },
];

/// 普通模式平铺的行顺序；专家模式开关固定收尾。
pub const NORMAL_ORDER: [&str; 20] = [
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
];

/// 「显示内容」简洁档打开的键（墓地 / 战棋面板 / 对手手牌标记 / 战场登场序两档都显示）。
/// 「标准」档与档位键全集不在这里：取 `ui_mode::ui_mode_show_patch(normal)`（专家切普通后必然落在「标准」）。
const DETAIL_LITE_ON: [&str; 4] = [
    "showGrave",
    "showBgPanel",
    "showOppHandMarkers",
    "showBoardPlayOrder",
];

/// 只在专家模式露出、却在普通模式照常生效的高影响设置：`(键, 设置行锚点)`。
/// 出厂值不抄，取 `AppSettings::default()`。
pub const EXPERT_ACTIVE: [(&str, &str); 15] = [
    ("extraWindows", "set-extra-windows"),
    ("overlayHideWhenUnfocused", "set-hide-unfocused"),
    ("streamerMode", "set-streamer-mode"),
    ("streamerMaskAlways", "set-streamer-mask-always"),
    ("recordFriendlyMatches", "set-record-friendly"),
    ("autoDetectDeck", "set-autodetect"),
    ("clipboardWatch", "set-clipboard"),
    ("turnSound", "set-turn-sound"),
    ("obsEnabled", "set-obs-enabled"),
    ("twitchEnabled", "set-twitch"),
    ("httpOverlayEnabled", "set-http-overlay"),
    ("showEffects", "set-show-effects"),
    ("showPlayOrder", "set-show-playorder"),
    ("showDiscover", "set-show-discover"),
    ("showCounters", "set-show-counters"),
];

/// `SETTING_SCHEMA` 里没有设置行的键为什么没有。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HiddenReason {
    /// 悬浮层 / 独立窗几何：拖动写回，「复位悬浮层布局」整组复位
    Geometry,
    /// 由通用行以外的界面写：计数器三态表、皮肤预设画廊与高级 JSON、状态页「预览悬浮层」、战棋面板置顶
    OtherSurface,
    /// 宿主 / 流程内部状态：首启步骤、版本水位、「恢复上一个」快照、提示计数
    Internal,
    /// 只有一个合法值、无可选项（战棋 MMR 切片）
    Fixed,
}

/// 没有设置行的 `SETTING_SCHEMA` 键（表驱动测试：每个键恰好一行或在这里登记）。
pub const HIDDEN_SETTING_KEYS: [(&str, HiddenReason); 42] = [
    ("overlayPreview", HiddenReason::OtherSurface),
    ("counterModes", HiddenReason::OtherSurface),
    ("assemblePoolSort", HiddenReason::OtherSurface),
    ("mulliganCoinFilter", HiddenReason::OtherSurface),
    ("mulliganOppFilter", HiddenReason::OtherSurface),
    ("mulliganDataSource", HiddenReason::OtherSurface),
    ("overlayPosDeck", HiddenReason::Geometry),
    ("overlayPosOpp", HiddenReason::Geometry),
    ("overlayPosBg", HiddenReason::Geometry),
    ("overlayPosArena", HiddenReason::Geometry),
    ("overlayPosArenaDeck", HiddenReason::Geometry),
    ("overlayPosMulligan", HiddenReason::Geometry),
    ("overlayPosOppHandMarkers", HiddenReason::Geometry),
    ("overlayPosCountersHub", HiddenReason::Geometry),
    ("overlayPosSecretCands", HiddenReason::Geometry),
    ("overlayPosDiscover", HiddenReason::Geometry),
    ("overlaySizeDeck", HiddenReason::Geometry),
    ("overlaySizeOpp", HiddenReason::Geometry),
    ("extraWinDeckBounds", HiddenReason::Geometry),
    ("extraWinOppBounds", HiddenReason::Geometry),
    ("extraWinBgBounds", HiddenReason::Geometry),
    ("extraWinArenaBounds", HiddenReason::Geometry),
    ("mainWinBounds", HiddenReason::Geometry),
    ("bgMmrSlice", HiddenReason::Fixed),
    ("overlayPosStreamerMask", HiddenReason::Geometry),
    ("overlayPosStreamerMaskBg", HiddenReason::Geometry),
    ("skinPreset", HiddenReason::OtherSurface),
    ("skinAdvancedJson", HiddenReason::OtherSurface),
    ("onboardingDone", HiddenReason::Internal),
    ("onboardingStep", HiddenReason::Internal),
    ("prevSettingsSnapshot", HiddenReason::Internal),
    ("overlayHintsSeen", HiddenReason::Internal),
    ("lastSeenVersion", HiddenReason::Internal),
    ("bgPinnedMinions", HiddenReason::OtherSurface),
    ("bgPinnedRaces", HiddenReason::OtherSurface),
    ("bgPinnedTiers", HiddenReason::OtherSurface),
    ("bgPinnedMechanics", HiddenReason::OtherSurface),
    ("bgPinsRemember", HiddenReason::OtherSurface),
    ("bgShopHighlightGolden", HiddenReason::OtherSurface),
    ("bgShopSuggestCards", HiddenReason::OtherSurface),
    ("bgShopSuggestTribes", HiddenReason::OtherSurface),
    ("settingsVersion", HiddenReason::Internal),
];

/// 某个设置键在设置页上那一行的控件 id（按键找第一行）；没有这一行的键 `None`。
/// 状态页热键行的深链由它定（不另抄一份行 id 表，设置行改 id 时深链跟着走）。唯一调用方是同 crate 的
/// [`crate::status_page::hotkey_row_id`]，故只到 `pub(crate)`。
#[must_use]
pub(crate) fn row_id_of_key(key: &str) -> Option<&'static str> {
    ROWS.iter()
        .find(|def| def.key == Some(key))
        .map(|def| def.id)
}

/* ─────────────────────────────── 构建 ─────────────────────────────── */

/// 整张设置页的宿主元数据（`get-settings-ui-schema` 的回包体）。纯函数：只读静态表与出厂值。
#[must_use]
pub fn settings_ui_schema() -> SettingsUiSchema {
    let defaults = crate::settings_rules::default_settings_map();
    SettingsUiSchema {
        groups: GROUPS
            .iter()
            .map(|(group, label_key, icon)| SettingGroupSchema {
                group: *group,
                label_key: s(label_key),
                icon: s(icon),
            })
            .collect(),
        rows: ROWS.iter().map(|def| build_row(def, &defaults)).collect(),
        dep_rules: DEP_RULES
            .iter()
            .map(|(id, key, equals)| SettingDepRule {
                id: s(id),
                key: s(key),
                equals: opt(*equals),
            })
            .collect(),
        normal_order: NORMAL_ORDER.iter().copied().map(s).collect(),
        // 回放目录体积与双语关联卡名关键词不是静态元数据：`get-settings-ui-schema` 命令回包时现场填（hm-app `ipc::settings_ui`）
        replays_bytes: None,
        counter_keywords: Default::default(),
    }
}

fn s(text: &str) -> String {
    text.to_string()
}

fn opt(text: Option<&str>) -> Option<String> {
    text.map(str::to_string)
}

fn build_row(def: &RowDef, defaults: &Map<String, Value>) -> SettingRowSchema {
    SettingRowSchema {
        id: s(def.id),
        key: opt(def.key),
        group: def.group,
        label_key: opt(def.label_key),
        label_id: opt(def.label_id),
        hint_key: opt(def.hint_key),
        hint_id: opt(def.hint_id),
        hint_class: opt(def.hint_class),
        hint_tip_key: opt(def.hint_tip_key),
        col: def.col,
        deps: def.deps.iter().copied().map(s).collect(),
        tag: def.tag,
        new_in: opt(def.new_in),
        badge_key: opt(def.badge_key),
        keywords_key: opt(def.keywords_key),
        control: build_control(def.key, def.control, defaults),
        before: def.before.iter().map(build_aside).collect(),
        after: def.after.iter().map(build_aside).collect(),
        mode: def.mode,
        normal_label_key: opt(def.normal_label_key),
        normal_when: def.normal_when,
        label_text: def.label_text.map(slot_text),
        hint_text: def.hint_text.map(slot_text),
        enabled_when: def.enabled_when,
        hint_hidden_when: def.hint_hidden_when,
        factory: factory_of(def, defaults),
    }
}

/// 分组导航「已改 n」比对用的出厂值：只给按 `key` 写 `set-setting` 的控件；语言、模式、图片、密钥与不写设置的控件不给。
fn factory_of(def: &RowDef, defaults: &Map<String, Value>) -> Option<Value> {
    let counted = matches!(
        def.control,
        Ctl::Switch
            | Ctl::Range { .. }
            | Ctl::Number { .. }
            | Ctl::Select(_)
            | Ctl::Seg(_)
            | Ctl::Text { .. }
            | Ctl::Color { .. }
            | Ctl::Hotkey { .. }
    );
    counted.then(|| defaults.get(def.key?).cloned()).flatten()
}

fn slot_text((key, fallback): (&str, &str)) -> SettingSlotText {
    SettingSlotText {
        key: s(key),
        fallback: s(fallback),
    }
}

fn build_aside(aside: &Aside) -> SettingAside {
    match *aside {
        Aside::Title(label_key) => SettingAside::SectionTitle {
            label_key: s(label_key),
        },
        Aside::Hint(label_key) => SettingAside::Hint {
            label_key: s(label_key),
        },
    }
}

fn build_button(btn: &Btn) -> SettingButton {
    SettingButton {
        id: s(btn.id),
        label_key: s(btn.label_key),
        icon: opt(btn.icon),
        variant: btn.variant,
    }
}

/// 数值键的语义范围（[`crate::settings_rules::SETTING_NUM_RANGES`]）；未登记时 `(0, 0)`（表驱动测试保证每个滑杆 / 数字框都登记了）。
fn num_range(key: Option<&str>) -> (f64, f64) {
    key.and_then(|k| {
        crate::settings_rules::SETTING_NUM_RANGES
            .iter()
            .find(|(name, ..)| *name == k)
    })
    .map_or((0.0, 0.0), |(_, min, max, _)| (*min, *max))
}

/// 枚举 / 白名单键的合法值（顺序即宿主净化表的顺序）。
fn option_values(key: Option<&str>) -> &'static [&'static str] {
    key.and_then(|k| {
        crate::settings_rules::setting_enum_values(k)
            .or_else(|| crate::settings_rules::str_whitelist(k))
    })
    .unwrap_or(&[])
}

/// 选项：值与顺序取宿主净化表，文案键按值查表（缺文案 = 空串，表驱动测试保证不缺）。
fn options_of(key: Option<&str>, labels: &[(&str, &str)]) -> Vec<SettingOption> {
    option_values(key)
        .iter()
        .map(|value| SettingOption {
            value: s(value),
            label_key: labels
                .iter()
                .find(|(v, _)| v == value)
                .map_or_else(String::new, |(_, label_key)| s(label_key)),
        })
        .collect()
}

fn default_str(defaults: &Map<String, Value>, key: Option<&str>) -> String {
    key.and_then(|k| defaults.get(k))
        .and_then(Value::as_str)
        .map_or_else(String::new, str::to_string)
}

fn build_control(key: Option<&str>, ctl: Ctl, defaults: &Map<String, Value>) -> SettingControl {
    match ctl {
        Ctl::Switch => SettingControl::Switch,
        Ctl::Range { step, unit } => {
            let (min, max) = num_range(key);
            SettingControl::Range {
                min,
                max,
                step,
                unit: opt(unit),
            }
        }
        Ctl::Number { step } => {
            let (min, max) = num_range(key);
            SettingControl::Number {
                min,
                max,
                step,
                default_value: key
                    .and_then(|k| defaults.get(k))
                    .and_then(Value::as_f64)
                    .unwrap_or(min),
            }
        }
        Ctl::Select(labels) => SettingControl::Select {
            options: options_of(key, labels),
        },
        Ctl::Seg(labels) => SettingControl::Seg {
            options: options_of(key, labels),
        },
        Ctl::Text {
            placeholder,
            browse,
        } => SettingControl::Text {
            placeholder: opt(placeholder),
            autocomplete_off: false,
            browse: browse.as_ref().map(build_button),
        },
        Ctl::Lang => SettingControl::Lang {
            options: crate::settings_rules::SUPPORTED_LANGS
                .iter()
                .map(|lang| SettingLangOption {
                    value: s(lang),
                    label: LANG_LABELS
                        .iter()
                        .find(|(v, _)| v == lang)
                        .map_or_else(|| s(lang), |(_, label)| s(label)),
                })
                .collect(),
        },
        Ctl::Color {
            reset_id,
            reset_aria_key,
            hex_id,
            dots,
        } => SettingControl::Color {
            reset_id: s(reset_id),
            // 「恢复默认」色 = 出厂值（背景色在浅色基底下由页面按当前预设改取预设底色）
            reset_color: default_str(defaults, key),
            reset_aria_key: s(reset_aria_key),
            hex_id: opt(hex_id),
            dots: dots
                .iter()
                .map(|(color, aria_key)| SettingColorDot {
                    color: s(color),
                    aria_key: s(aria_key),
                })
                .collect(),
        },
        Ctl::Image => SettingControl::Image {
            pick: build_button(&SKIN_BG_PICK),
            thumb_id: s(SKIN_BG_THUMB_ID),
            remove: build_button(&SKIN_BG_REMOVE),
        },
        Ctl::Secret {
            eye_id,
            eye_aria_key,
            autocomplete_off,
        } => SettingControl::Secret {
            eye_id: s(eye_id),
            eye_aria_key: s(eye_aria_key),
            autocomplete_off,
        },
        Ctl::Hotkey { clear_id } => SettingControl::Hotkey {
            clear_id: s(clear_id),
            clear_label_key: s(HOTKEY_CLEAR_LABEL_KEY),
            placeholder_key: s(HOTKEY_PLACEHOLDER_KEY),
        },
        Ctl::UiMode => SettingControl::UiMode,
        Ctl::Actions(buttons) => SettingControl::Actions {
            buttons: buttons.iter().map(build_button).collect(),
        },
        Ctl::DetailLevel => detail_level_control(),
        Ctl::ExpertActive => expert_active_control(defaults),
    }
}

/// 「显示内容」两档：档位键与「标准」档取普通模式补丁——补丁里没有
/// `showSession`（它也管状态页今日会话，档位不碰），值为真的即标准档打开的键。
fn detail_level_control() -> SettingControl {
    let normal = crate::ui_mode::ui_mode_show_patch(UiMode::Normal);
    let keys: Vec<String> = normal.iter().map(|(key, _)| s(key)).collect();
    let standard: Vec<String> = normal
        .iter()
        .filter(|(_, on)| *on)
        .map(|(key, _)| s(key))
        .collect();
    SettingControl::DetailLevel {
        keys,
        levels: vec![
            SettingDetailLevel {
                value: s("lite"),
                label_key: s("settings.overlayDensity.lite"),
                on: DETAIL_LITE_ON.iter().copied().map(s).collect(),
            },
            SettingDetailLevel {
                value: s("standard"),
                label_key: s("settings.overlayDensity.standard"),
                on: standard,
            },
        ],
    }
}

fn expert_active_control(defaults: &Map<String, Value>) -> SettingControl {
    SettingControl::ExpertActive {
        summary_key: s(EXPERT_ACTIVE_SUMMARY_KEY),
        view: build_button(&EXPERT_ACTIVE_VIEW),
        entries: EXPERT_ACTIVE
            .iter()
            .map(|(key, anchor)| SettingExpertActiveEntry {
                key: s(key),
                factory: defaults.get(*key).and_then(Value::as_bool).unwrap_or(false),
                anchor: s(anchor),
            })
            .collect(),
    }
}

#[cfg(test)]
#[path = "settings_ui_schema_tests.rs"]
mod tests;
