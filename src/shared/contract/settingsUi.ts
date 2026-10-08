// 本文件由 ts-rs 从 Rust 契约类型生成（D-1），不要手改。
// 重新生成：HM_TS_BLESS=1 cargo test -p hm-app --test ts_contract（生成物与提交内容不一致时该测试失败）。
// 设置页宿主元数据（M-08）：get-settings-ui-schema 的回包——行 / 控件 / 依赖规则 / 普通模式排布

export type SettingGroup = "appearance" | "overlay" | "modules" | "counters" | "system" | "streamer" | "data";

export type SettingGroupSchema = { group: SettingGroup, labelKey: string, icon: string, };

export type SettingRowTag = "label" | "div";

export type SettingRowMode = "expertOnly" | "both" | "normalOnly";

export type SettingNormalWhen = "updateSourceConfigured" | "expertActive";

export type SettingNoteTone = "info" | "warn";

export type SettingButtonVariant = "secondary" | "ghost" | "danger";

export type SettingOption = { value: string, labelKey: string, };

export type SettingLangOption = { value: string, label: string, };

export type SettingColorDot = { color: string, ariaKey: string, };

export type SettingButton = { id: string, labelKey: string, 
/**
 * 图标 symbol id；缺省 = 纯文字按钮
 */
icon?: string, variant: SettingButtonVariant, };

export type SettingAside = { "kind": "sectionTitle", labelKey: string, } | { "kind": "note", tone: SettingNoteTone, labelKey: string, } | { "kind": "hint", labelKey: string, };

export type SettingDetailLevel = { value: string, labelKey: string, 
/**
 * 这一档打开的键（其余档位键一律关）
 */
on: Array<string>, };

export type SettingExpertActiveEntry = { key: string, 
/**
 * 出厂值（宿主取 `AppSettings::default()`）
 */
factory: boolean, 
/**
 * 那一项设置行的锚点 id（「查看」就地露出它）
 */
anchor: string, };

export type SettingControl = { "kind": "switch" } | { "kind": "range", min: number, max: number, step: number, 
/**
 * 回显单位：缺省 = 百分比；给出 = 原值取整加此单位（TS `PX_RANGE_KEYS` 的 `px`）
 */
unit?: string, } | { "kind": "number", min: number, max: number, step: number, defaultValue: number, } | { "kind": "select", options: Array<SettingOption>, } | { "kind": "text", placeholder?: string, autocompleteOff: boolean, browse?: SettingButton, } | { "kind": "lang", options: Array<SettingLangOption>, } | { "kind": "seg", options: Array<SettingOption>, } | { "kind": "color", resetId: string, resetColor: string, resetAriaKey: string, 
/**
 * 取色器右侧的十六进制回显槽（只有背景色行有）
 */
hexId?: string, dots: Array<SettingColorDot>, } | { "kind": "image", pick: SettingButton, thumbId: string, remove: SettingButton, } | { "kind": "secret", eyeId: string, eyeAriaKey: string, autocompleteOff: boolean, } | { "kind": "hotkey", clearId: string, clearLabelKey: string, placeholderKey: string, } | { "kind": "uiMode" } | { "kind": "actions", buttons: Array<SettingButton>, } | { "kind": "detailLevel", keys: Array<string>, levels: Array<SettingDetailLevel>, } | { "kind": "expertActive", summaryKey: string, view: SettingButton, entries: Array<SettingExpertActiveEntry>, };

export type SettingRowSchema = { 
/**
 * 控件（或行根）的 DOM id，深链 / 普通模式平铺 / 搜索定位的锚点
 */
id: string, 
/**
 * 这一行展示 / 写入的 AppSettings 键；缺省 = 不对应单个键
 */
key?: string, group: SettingGroup, labelKey?: string, 
/**
 * 标签槽 id：没有固定文案键、由页面现场填字的行（好友对战）
 */
labelId?: string, hintKey?: string, 
/**
 * 说明槽 id：由页面现场填字或现场显隐的说明
 */
hintId?: string, 
/**
 * 说明槽的附加 CSS 类（照抄 TS，如 `hint` / `hint hidden`）
 */
hintClass?: string, 
/**
 * 「更多说明」ⓘ 的文案键（IR2-G-20）
 */
hintTipKey?: string, 
/**
 * 竖排（标签在上、控件占满一行）
 */
col: boolean, 
/**
 * 依赖规则 id（同时是 CSS 类名），全部成立才可用（取 AND，见 deps_on）
 */
deps: Array<string>, tag: SettingRowTag, 
/**
 * 「本版本新增」角标与过滤用的版本号
 */
newIn?: string, badgeKey?: string, 
/**
 * 搜索别名的文案键（值是空格分隔的别名串）
 */
keywordsKey?: string, control: SettingControl, before: Array<SettingAside>, after: Array<SettingAside>, mode: SettingRowMode, 
/**
 * 普通模式平铺里换用的标签文案键（离开组就没了上下文的行）
 */
normalLabelKey?: string, 
/**
 * 普通模式平铺里按条件出现
 */
normalWhen?: SettingNormalWhen, 
/**
 * 标签槽（`labelId`）现场填的文案（与 `labelKey` 二选一）
 */
labelText?: SettingSlotText, 
/**
 * 说明槽（`hintId`）现场填的文案（与 `hintKey` 二选一）
 */
hintText?: SettingSlotText, 
/**
 * 控件只在条件成立时可用（TS `#set-updates` 没配更新源时禁用），与 `deps` 同时生效
 */
enabledWhen?: SettingNormalWhen, 
/**
 * 说明槽在条件成立时藏起、不填字（TS `#set-updates-nosource` 配了更新源就切 `.hidden`）
 */
hintHiddenWhen?: SettingNormalWhen, };

export type SettingDepRule = { 
/**
 * 规则 id，同时是挂在依赖行上的 CSS 类名
 */
id: string, key: string, equals?: string, };

export type SettingsUiSchema = { 
/**
 * 导航顺序
 */
groups: Array<SettingGroupSchema>, 
/**
 * 专家模式的页面顺序（同组的行连续）
 */
rows: Array<SettingRowSchema>, depRules: Array<SettingDepRule>, 
/**
 * 普通模式平铺的行 id 顺序（模式开关行固定收尾）
 */
normalOrder: Array<string>, };

export type SettingSlotText = { key: string, 
/**
 * 字典缺键时的回退句（TS `tOr` 的第二参）
 */
fallback: string, };
