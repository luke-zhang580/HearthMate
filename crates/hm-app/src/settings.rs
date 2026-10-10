//! 设置读写、净化、版本迁移与密钥封装。
//!
//! # TS → Rust 对应
//!
//! | TS | Rust |
//! | --- | --- |
//! | `settingsSchema.SETTING_SCHEMA`（89 键 kind） | [`SETTING_SCHEMA`] |
//! | `settingsSchema.SETTING_NUM_RANGES` | [`SETTING_NUM_RANGES`] |
//! | `settingsSchema.SETTING_ENUM_VALUES` | [`setting_enum_values`] |
//! | `settingsSchema.sanitizeSettingsPatch` / `sanitizeStoredSettings` | [`sanitize_settings_patch`] / [`sanitize_stored_settings`] |
//! | `settingsSchema.sanitizeHsPath` / `shared/settingsMeta.hsPathShapeValid` | [`sanitize_hs_path`] / [`hs_path_shape_valid`] |
//! | `settingsSchema.redactSettings` / `SECRET_PLACEHOLDER` | [`redact_settings`] / [`SECRET_PLACEHOLDER`] |
//! | `settingsSchema.restrictSettingsPatchToOverlayKeys` | [`restrict_settings_patch_to_overlay_keys`] |
//! | `settingsSchema.settingsPatchIsGeometryOnly` 与各 `SETTINGS_*_KEYS` | [`settings_patch_is_geometry_only`] / 本模块同名常量 |
//! | `settingsSchema.autoLaunchLoginSettings` / `autoLaunchNeedsWrite` | [`auto_launch_login_settings`] / [`auto_launch_needs_write`] |
//! | `settingsMigrate.*` | [`migrate_stored_settings`] 及同名自由函数 |
//! | `settings.SettingsStore` | [`SettingsStore`] |
//! | `settings.ENCRYPTED_SECRET_PREFIX`（Electron safeStorage） | [`ENCRYPTED_SECRET_PREFIX`] + [`SecretStore`] |
//! | `i18n.normalizeLang` | [`normalize_lang`] |
//!
//! # 逐字节兼容
//!
//! 落盘体是 `{...futureUnknown, ...persisted}`，`persisted` 由 `AppSettings` 序列化而来
//! （camelCase、字段顺序 = `hm_core::types::AppSettings` 的声明顺序 = TS `defaultSettings()`
//! 的书写顺序）。读盘走「迁移 → 净化 → `{...defaults, ...clean}`」，和 TS 完全一致：
//!
//! - 未知键不丢：版本高于当前时进 `futureUnknown`，落盘时合并回去且不降版本号；
//! - 认识但值非法的键丢弃 → 回落默认值（不是回落到「上一次的值」，与 TS 同）；
//! - 读失败（文件在但读不动）时本次会话**拒绝一切落盘**，防止默认值覆盖用户设置。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use hm_core::types::{AppSettings, SecretIssueKind};
use serde_json::{Map, Value};

/// 设置页宿主元数据（M-08，WASM 批 3）：行 / 控件 / 依赖规则 / 普通模式排布，与本模块的 schema 同源。
pub mod ui_schema;

/* ─────────────────────────────── 常量 ─────────────────────────────── */

/// 渲染进程看到的密钥占位符（TS `shared/settingsMeta.SECRET_PLACEHOLDER`，六个 U+2022）。
pub const SECRET_PLACEHOLDER: &str = "••••••";

/// Electron safeStorage 的落盘前缀。Rust 侧改用系统凭据管理器，但**必须认得这个前缀**：
/// 老用户的 settings.json 里存的就是它（见 [`SecretStore`] 的迁移说明）。
pub const ENCRYPTED_SECRET_PREFIX: &str = "safeStorage:v1:";

/// 本 Rust 实现写入 settings.json 的密钥占位：真值在系统凭据管理器里。
pub const KEYRING_SECRET_PREFIX: &str = "keyring:v1:";

/// 两个密钥键（TS `SECRET_KEYS`）。
pub const SECRET_KEYS: [&str; 2] = ["obsPassword", "twitchOauth"];

/// 当前写入磁盘的版本。v1 = 历史无 `settingsVersion` 字段的文件。
pub const CURRENT_SETTINGS_VERSION: i64 = 3;
/// 历史 v1。
pub const LEGACY_SETTINGS_VERSION: i64 = 1;

/// 高频几何写入的合并窗口（M6）。
pub const SETTINGS_WRITE_DEBOUNCE_MS: u64 = 400;

/// settings.json 存在但 I/O 读失败时拒绝一切落盘的错误标识。
pub const SETTINGS_LOAD_FAILED: &str = "settings load failed; refusing to overwrite settings.json";

pub const MAX_SETTING_STR_LEN: usize = 4096;
pub const MAX_SETTING_NUM: f64 = 1e9;

/// 支持的语言白名单（TS `i18n.SUPPORTED_LANGS`）。lang 参与文件名拼接，必须严格枚举。
pub const SUPPORTED_LANGS: [&str; 2] = ["zh-CN", "en-US"];
/// TS `i18n.DEFAULT_LANG`。
pub const DEFAULT_LANG: &str = "zh-CN";

/// 归一化语言值（TS `normalizeLang`）：白名单内原样返回，其余（含穿越串）回退默认语言。
#[must_use]
pub fn normalize_lang(raw: Option<&Value>) -> &'static str {
    let Some(s) = raw.and_then(Value::as_str) else {
        return DEFAULT_LANG;
    };
    SUPPORTED_LANGS
        .into_iter()
        .find(|l| *l == s)
        .unwrap_or(DEFAULT_LANG)
}

/* ─────────────────────────────── schema ─────────────────────────────── */

/// 设置键的校验类别（TS `SettingKind`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingKind {
    Lang,
    Bool,
    Num,
    Str,
    /// 像素坐标（任意有限数）
    PosPx,
    /// 屏幕比例：只接受 0≤x,y≤1 或哨兵 (-1,-1)
    PosRatio,
    Size,
    Bounds,
    CounterModes,
    Version,
    Color,
    Enum,
    Path,
    Json,
    /// 字符串 id 列表（WP-4C 战棋置顶：cardId / 种族名），见 [`sanitize_setting_id_list`]
    IdList,
}

/// `set-setting` 白名单：AppSettings 全键 → 校验类别（TS `SETTING_SCHEMA`，顺序照抄）。
///
/// 这张表是唯一登记面：不在表里的键在净化时被丢弃，磁盘上的同名键进 `futureUnknown`。
pub const SETTING_SCHEMA: &[(&str, SettingKind)] = &[
    ("lang", SettingKind::Lang),
    ("overlayEnabled", SettingKind::Bool),
    ("overlayPreview", SettingKind::Bool),
    ("overlayScale", SettingKind::Num),
    ("overlayOpacity", SettingKind::Num),
    ("overlayFontScale", SettingKind::Num),
    ("clickThroughLocked", SettingKind::Bool),
    ("showOpponentPanel", SettingKind::Bool),
    ("showSecrets", SettingKind::Bool),
    ("showOppHandMarkers", SettingKind::Bool),
    ("showCounters", SettingKind::Bool),
    ("counterModes", SettingKind::CounterModes),
    ("showGrave", SettingKind::Bool),
    ("showTimer", SettingKind::Bool),
    ("showOppDeckGuess", SettingKind::Bool),
    ("overlayShowDrawn", SettingKind::Bool),
    ("overlayDrawOdds", SettingKind::Bool),
    ("showEffects", SettingKind::Bool),
    ("showPlayOrder", SettingKind::Bool),
    ("showBgPanel", SettingKind::Bool),
    ("showDiscover", SettingKind::Bool),
    ("showSession", SettingKind::Bool),
    ("autoDetectDeck", SettingKind::Bool),
    ("hsPath", SettingKind::Str),
    ("overlayPosDeck", SettingKind::PosPx),
    ("overlayPosOpp", SettingKind::PosPx),
    ("overlayPosBg", SettingKind::PosPx),
    ("overlayPosArena", SettingKind::PosPx),
    ("overlayPosMulligan", SettingKind::PosPx),
    ("overlayPosOppHandMarkers", SettingKind::PosPx),
    ("overlaySizeDeck", SettingKind::Size),
    ("overlaySizeOpp", SettingKind::Size),
    ("overlayHideWhenUnfocused", SettingKind::Bool),
    ("notifyTurnFlash", SettingKind::Bool),
    ("hotkeyToggleOverlay", SettingKind::Str),
    ("hotkeyToggleLock", SettingKind::Str),
    ("hotkeyPanelDeck", SettingKind::Str),
    ("hotkeyPanelOpp", SettingKind::Str),
    ("hotkeyPanelBg", SettingKind::Str),
    ("hotkeyPanelArena", SettingKind::Str),
    ("hotkeyNextDeck", SettingKind::Str),
    ("startMinimized", SettingKind::Bool),
    ("trayResident", SettingKind::Bool),
    ("minimizeToTray", SettingKind::Bool),
    ("autoLaunch", SettingKind::Bool),
    ("clipboardWatch", SettingKind::Bool),
    ("clipboardNotify", SettingKind::Bool),
    ("checkUpdates", SettingKind::Bool),
    ("recordFriendlyMatches", SettingKind::Bool),
    ("extraWindows", SettingKind::Bool),
    ("extraWinDeckBounds", SettingKind::Bounds),
    ("extraWinOppBounds", SettingKind::Bounds),
    ("extraWinBgBounds", SettingKind::Bounds),
    ("extraWinArenaBounds", SettingKind::Bounds),
    ("obsEnabled", SettingKind::Bool),
    ("obsUrl", SettingKind::Str),
    ("obsPassword", SettingKind::Str),
    ("obsAllowRemote", SettingKind::Bool),
    ("turnSound", SettingKind::Bool),
    ("turnSoundVolume", SettingKind::Num),
    ("twitchEnabled", SettingKind::Bool),
    ("twitchChannel", SettingKind::Str),
    ("twitchNick", SettingKind::Str),
    ("twitchOauth", SettingKind::Str),
    ("httpOverlayEnabled", SettingKind::Bool),
    ("httpOverlayPort", SettingKind::Num),
    ("cloudStatsEnabled", SettingKind::Bool),
    ("metaDemoMode", SettingKind::Bool),
    ("proxyMode", SettingKind::Enum),
    ("proxyUrl", SettingKind::Str),
    ("constructedRank", SettingKind::Str),
    ("constructedTime", SettingKind::Str),
    ("bgMmrSlice", SettingKind::Str),
    ("bgTimeSlice", SettingKind::Str),
    ("arenaTimeSlice", SettingKind::Str),
    ("memoryReaderEnabled", SettingKind::Bool),
    ("streamerMode", SettingKind::Bool),
    ("streamerMaskAlways", SettingKind::Bool),
    ("overlayPosStreamerMask", SettingKind::PosRatio),
    ("overlayPosStreamerMaskBg", SettingKind::PosRatio),
    ("skinPreset", SettingKind::Str),
    ("skinBase", SettingKind::Enum),
    ("skinBgMode", SettingKind::Enum),
    ("skinBgColor", SettingKind::Color),
    ("skinBgImage", SettingKind::Path),
    ("skinBgMask", SettingKind::Num),
    ("skinBgBlur", SettingKind::Num),
    ("skinBgFit", SettingKind::Enum),
    ("skinAccent", SettingKind::Color),
    ("skinClassScheme", SettingKind::Enum),
    ("skinSemanticScheme", SettingKind::Enum),
    ("skinAdvancedJson", SettingKind::Json),
    ("onboardingDone", SettingKind::Bool),
    ("onboardingStep", SettingKind::Num),
    ("uiMode", SettingKind::Enum),
    ("prevSettingsSnapshot", SettingKind::Json),
    ("overlayHintsSeen", SettingKind::Num),
    ("lastSeenVersion", SettingKind::Str),
    // WP-4C（F1-05）：战棋随从 / 种族置顶
    ("bgPinnedMinions", SettingKind::IdList),
    ("bgPinnedRaces", SettingKind::IdList),
    ("bgPinsRemember", SettingKind::Bool),
    ("settingsVersion", SettingKind::Version),
    // WP-4F / F1-08：国服官网卡库兜底（缺省关）
    ("cnCardsFallback", SettingKind::Bool),
    // r14-ovl-trial：悬浮层引擎试用开关（隐藏键，`ui_schema::HIDDEN_SETTING_KEYS`；宿主建悬浮层 / 面板窗时读，
    // `windows::overlay_page_choice`）
    ("overlayEngine", SettingKind::Enum),
    // r15 外审 UI2：主窗几何（隐藏键；宿主在关窗 / 退出时记、启动时按工作区夹取复位，`windows::place_main_window`）
    ("mainWinBounds", SettingKind::Bounds),
];

/// 键 → kind；未登记返回 `None`。
#[must_use]
pub fn setting_kind(key: &str) -> Option<SettingKind> {
    SETTING_SCHEMA
        .iter()
        .find(|(k, _)| *k == key)
        .map(|(_, v)| *v)
}

/// 数值设置的语义范围（TS `SETTING_NUM_RANGES`）：`(min, max, integer)`。
///
/// 越界的**有限数** clamp 进范围而非拒绝：拒绝会静默回退默认值、丢掉用户 / 磁盘意图；
/// NaN / Infinity / 非数值仍整体丢弃（类型错误没有可挽救的意图）。
pub const SETTING_NUM_RANGES: &[(&str, f64, f64, bool)] = &[
    ("overlayScale", 0.7, 1.6, false),
    ("overlayOpacity", 0.4, 1.0, false),
    ("overlayFontScale", 0.85, 1.3, false),
    ("turnSoundVolume", 0.1, 1.0, false),
    ("httpOverlayPort", 1024.0, 65535.0, true),
    ("skinBgMask", 0.3, 0.9, false),
    ("skinBgBlur", 0.0, 20.0, false),
    ("onboardingStep", 0.0, 5.0, true),
    ("overlayHintsSeen", 0.0, 9.0, true),
];

/// enum 键的合法值表（TS `SETTING_ENUM_VALUES`）。
#[must_use]
pub fn setting_enum_values(key: &str) -> Option<&'static [&'static str]> {
    Some(match key {
        "skinBase" => &["dark", "light", "auto"],
        "skinBgMode" => &["color", "image"],
        "skinBgFit" => &["cover", "contain", "tile"],
        // TS `fetchSafe.PROXY_MODES`
        "proxyMode" => &["system", "direct", "manual"],
        "skinClassScheme" => &["wow", "frame"],
        "skinSemanticScheme" => &["default", "deuteranopia", "tritanopia", "high-contrast"],
        "uiMode" => &["normal", "expert"],
        // 契约 `OverlayEngine`（r14 悬浮层试用开关）
        "overlayEngine" => &["ts", "wasm"],
        _ => return None,
    })
}

/// `kind: 'str'` 里那几个走白名单的键（TS 由 `cloudSlices.parse*` 负责）。
fn str_whitelist(key: &str) -> Option<&'static [&'static str]> {
    Some(match key {
        "constructedRank" => &["legend-diamond", "legend"],
        "constructedTime" => &["last-patch", "past-seven", "past-three"],
        "bgMmrSlice" => &["mmr-100"],
        "bgTimeSlice" => &["last-patch", "past-seven", "past-three"],
        // 竞技场时间窗与构筑拼写不同（past-3 而非 past-three），见 cloudSlices 的实测说明
        "arenaTimeSlice" => &[
            "last-patch",
            "current-season",
            "past-3",
            "past-7",
            "past-20",
        ],
        _ => return None,
    })
}

/// JSON 文本键的体积上限（TS `SETTING_JSON_MAX_BYTES`）。
pub(crate) fn setting_json_max_bytes(key: &str) -> usize {
    match key {
        "skinAdvancedJson" => 64 * 1024,
        // prevSettingsSnapshot
        _ => 16 * 1024,
    }
}

/* ─────────────────────────────── 净化 ─────────────────────────────── */

fn finite_num(v: Option<&Value>) -> Option<f64> {
    let n = v?.as_f64()?;
    (n.is_finite() && n.abs() <= MAX_SETTING_NUM).then_some(n)
}

/// 像素位置（`OverlayPixelPos`）的净化：`x` / `y` 任意有限数（含哨兵 −1）。
///
/// 可选的 `anchor`（WP-3A · D-7，锚边 + 比例）合法才保留；非法只丢 `anchor`、不丢整项——
/// 同一对象里的像素 `x` / `y` 仍是旧构建读得懂的位置，渲染层没有锚点时照旧按像素落位（R2）。
fn sanitize_pixel_pos(value: &Value) -> Option<Value> {
    let x = finite_num(value.get("x"))?;
    let y = finite_num(value.get("y"))?;
    let mut out = serde_json::json!({
        "x": setting_num_value(x),
        "y": setting_num_value(y),
    });
    if let Some(anchor) = value.get("anchor").and_then(sanitize_overlay_anchor) {
        out["anchor"] = anchor;
    }
    Some(out)
}

/// `OverlayAnchor`（WP-3A · D-7）：`h` ∈ left / right / center；left / right 的 `x` 与 `y` 在 0–1，
/// center 的 `x` 是相对缺省落位的偏移 ÷ 客户区高（−2…2）。
#[must_use]
pub fn sanitize_overlay_anchor(value: &Value) -> Option<Value> {
    let h = value.get("h").and_then(Value::as_str)?;
    let x = finite_num(value.get("x"))?;
    let y = finite_num(value.get("y"))?;
    let x_ok = match h {
        "left" | "right" => (0.0..=1.0).contains(&x),
        "center" => (-2.0..=2.0).contains(&x),
        _ => false,
    };
    if !x_ok || !(0.0..=1.0).contains(&y) {
        return None;
    }
    Some(serde_json::json!({
        "h": h,
        "x": setting_num_value(x),
        "y": setting_num_value(y),
    }))
}

/// 数值设置净化（TS `clampSettingNum`）。
#[must_use]
pub fn clamp_setting_num(key: &str, value: &Value) -> Option<f64> {
    let n = value.as_f64()?;
    if !n.is_finite() {
        return None;
    }
    let (_, min, max, integer) = *SETTING_NUM_RANGES.iter().find(|(k, ..)| *k == key)?;
    let clamped = n.clamp(min, max);
    Some(if integer { clamped.round() } else { clamped })
}

/// 净化后的数值落进设置表时的 JSON 形态。
///
/// **整值必须写成整数**：TS 的 `JSON.stringify(4)` 出 `4`，而 `Value::from(4.0_f64)` 出 `4.0`。
/// 两处后果都真实发生过（引擎装配时照出来的）：
///
/// 1. `AppSettings` 里 `httpOverlayPort` / `onboardingStep` / `overlayHintsSeen` 是 `i64`，
///    `4.0` 反序列化直接报 `invalid type: floating point`，[`SettingsStore::typed`] 整份
///    回落出厂值——追踪器会拿着一份假设置跑；
/// 2. settings.json 与 TS 版不再逐字节兼容（规格 §0.1 第 3 条）。
#[must_use]
fn setting_num_value(n: f64) -> Value {
    if n.is_finite() && n.fract() == 0.0 && n.abs() <= MAX_SETTING_NUM {
        return Value::from(n as i64);
    }
    Value::from(n)
}

/// 比例位置（TS `sanitizeRatioPos`）：0≤x,y≤1，或整体哨兵 (-1,-1)；其余拒收。
#[must_use]
pub fn sanitize_ratio_pos(value: &Value) -> Option<Value> {
    let x = finite_num(value.get("x"))?;
    let y = finite_num(value.get("y"))?;
    // 整值（含哨兵 -1）落成整数，与 TS 的 `JSON.stringify(-1)` 一致
    if x == -1.0 && y == -1.0 {
        return Some(serde_json::json!({
            "x": setting_num_value(x),
            "y": setting_num_value(y),
        }));
    }
    if !(0.0..=1.0).contains(&x) || !(0.0..=1.0).contains(&y) {
        return None;
    }
    Some(serde_json::json!({
        "x": setting_num_value(x),
        "y": setting_num_value(y),
    }))
}

/// 炉石安装目录**形状**校验（TS `shared/settingsMeta.hsPathShapeValid`）：
/// 只收本地盘符绝对路径，拒 UNC 与 device 路径；空串表示自动探测。
#[must_use]
pub fn hs_path_shape_valid(value: &str) -> bool {
    let t = value.trim();
    if t.is_empty() {
        return true;
    }
    if t.contains('\0') {
        return false;
    }
    let b = t.as_bytes();
    // 显式拒绝 UNC（\\server\share）与 device 路径
    if b.len() >= 2 && matches!(b[0], b'\\' | b'/') && matches!(b[1], b'\\' | b'/') {
        return false;
    }
    // drive-relative（C:foo）也不收：必须是 `X:\` 或 `X:/`
    b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && matches!(b[2], b'\\' | b'/')
}

/// 安装目录净化（TS `sanitizeHsPath`）：形状校验 + `path.win32.normalize`。
///
/// `normalize` 自己实现（Rust 的 `Path` 在 Linux 上不认 `\`）：折叠重复分隔符、
/// 解析 `.` 与 `..`、统一成 `\`，与 node 的 win32 语义一致。
#[must_use]
pub fn sanitize_hs_path(value: &Value) -> Option<Value> {
    let s = value.as_str()?;
    if s.len() > MAX_SETTING_STR_LEN || s.contains('\0') {
        return None;
    }
    let trimmed = s.trim();
    if trimmed.is_empty() {
        return Some(Value::from(""));
    }
    if !hs_path_shape_valid(trimmed) {
        return None;
    }
    let normalized = win32_normalize(trimmed);
    let b = normalized.as_bytes();
    (b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'\\')
        .then(|| Value::from(normalized))
}

/// `path.win32.normalize` 的等价实现（只处理本函数需要的「盘符 + 绝对路径」形态）。
#[must_use]
pub fn win32_normalize(input: &str) -> String {
    let (prefix, rest) = input.split_at(2.min(input.len()));
    let mut out: Vec<&str> = Vec::new();
    for seg in rest.split(['\\', '/']) {
        match seg {
            "" | "." => {}
            ".." => {
                out.pop();
            }
            s => out.push(s),
        }
    }
    let mut s = String::from(prefix);
    s.push('\\');
    s.push_str(&out.join("\\"));
    // node 的 normalize 保留尾随分隔符；这里的用途（安装目录比对）不需要，统一去掉
    if s.len() > 3 && s.ends_with('\\') {
        s.pop();
    }
    s
}

fn sanitize_setting_color(value: &Value) -> Option<Value> {
    let s = value.as_str()?.trim();
    let hex = s.strip_prefix('#')?;
    if !matches!(hex.len(), 3 | 6 | 8) || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    Some(Value::from(s.to_ascii_lowercase()))
}

fn sanitize_setting_enum(key: &str, value: &Value) -> Option<Value> {
    let s = value.as_str()?;
    setting_enum_values(key)?
        .iter()
        .find(|v| **v == s)
        .map(|v| Value::from(*v))
}

/// 随包只读图片：`asset:<file>`（TS `SETTING_ASSET_RE`）。
fn is_skin_asset(s: &str) -> bool {
    let Some(name) = s.strip_prefix("asset:") else {
        return false;
    };
    if name.is_empty() || name.len() > 69 {
        return false;
    }
    let Some(dot) = name.rfind('.') else {
        return false;
    };
    let (stem, ext) = name.split_at(dot);
    if stem.is_empty() || stem.len() > 64 {
        return false;
    }
    if !stem
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
    {
        return false;
    }
    matches!(
        &ext.to_ascii_lowercase()[..],
        ".png" | ".jpg" | ".jpeg" | ".webp"
    )
}

/// 图片路径（TS `sanitizeSkinImagePath`）：`asset:` / userData 下 `skins` 的 `file://` / 空串。
fn sanitize_skin_image_path(value: &Value) -> Option<Value> {
    let s = value.as_str()?;
    if s.len() > MAX_SETTING_STR_LEN || s.contains('\0') {
        return None;
    }
    let trimmed = s.trim();
    if trimmed.is_empty() {
        return Some(Value::from(""));
    }
    if is_skin_asset(trimmed) {
        return Some(Value::from(trimmed));
    }
    let rest = trimmed.strip_prefix("file://")?;
    // C3-15 / R2：Rust 版旧 `file_url` 在 Windows 上写出 `file://C:/…`（少一个斜杠，盘符被当主机名），
    // 读回时升级成 `file:///C:/…`；否则会被下面的 UNC 判定丢掉，重启后底图消失
    let upgraded =
        crate::skin_presets::has_windows_drive_prefix(rest).then(|| format!("file:///{rest}"));
    let url = upgraded.as_deref().unwrap_or(trimmed);
    let rest = &url["file://".len()..];
    let decoded = percent_decode(url)?;
    // 路径穿越与 UNC（file://host/share、file:////host、%2F%2Fhost）一律拒绝
    let path_part = &decoded["file://".len()..];
    if decoded.contains("..")
        || !rest.starts_with('/')
        || path_part.replace('\\', "/").starts_with("//")
    {
        return None;
    }
    decoded.contains("/skins/").then(|| Value::from(url))
}

/// `decodeURIComponent` 的等价（非法 `%` 序列返回 `None`，与 TS 的 throw 对应）。
fn percent_decode(s: &str) -> Option<String> {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return None;
            }
            let hi = (bytes[i + 1] as char).to_digit(16)?;
            let lo = (bytes[i + 2] as char).to_digit(16)?;
            out.push((hi * 16 + lo) as u8);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// JSON 文本键（TS `sanitizeSettingJson`）：必须可解析且顶层是对象，受体积上限约束。
///
/// 上限按 **UTF-8 字节**计（IR-G1c-09；渲染层 `shared/settingsMeta.ts:snapshotFitsLimit` 同口径）。
/// 超限只丢这一个键、补丁其余照写——所以这里记一条 `warn!`，不再静默丢弃。
fn sanitize_setting_json(key: &str, value: &Value) -> Option<Value> {
    let s = value.as_str()?;
    let max = setting_json_max_bytes(key);
    if s.len() > max {
        tracing::warn!(
            "[settings] {key} 超过 {max} 字节上限（UTF-8，实为 {} 字节），本次丢弃该键",
            s.len()
        );
        return None;
    }
    let text = if s.trim().is_empty() { "{}" } else { s.trim() };
    let parsed: Value = serde_json::from_str(text).ok()?;
    parsed.is_object().then(|| Value::from(text))
}

/// id 列表单项的长度上限（cardId / 种族名都远短于它）。
pub const MAX_SETTING_ID_LEN: usize = 64;
/// id 列表的项数上限（战棋置顶：每类最多 64 项）。
pub const MAX_SETTING_ID_LIST: usize = 64;

/// id 列表（WP-4C 战棋置顶）：只收 `[A-Za-z0-9_]{1,64}` 的字符串，去重保序，最多
/// [`MAX_SETTING_ID_LIST`] 项；非法项逐个丢弃。不是数组 → 整键丢弃（回落默认空表）。
#[must_use]
pub fn sanitize_setting_id_list(value: &Value) -> Option<Value> {
    let rows = value.as_array()?;
    let mut out: Vec<String> = Vec::new();
    for row in rows {
        let Some(id) = row.as_str().map(str::trim) else {
            continue;
        };
        let valid = !id.is_empty()
            && id.len() <= MAX_SETTING_ID_LEN
            && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
        if !valid || out.iter().any(|x| x == id) {
            continue;
        }
        out.push(id.to_string());
        if out.len() >= MAX_SETTING_ID_LIST {
            break;
        }
    }
    Some(Value::from(out))
}

/// 计数器模式设置值的净化：缺省全 `auto`，逐 id 逐侧覆盖，未登记 id / 非法值忽略。
///
/// IR2-B-02：规则只在 [`hm_core::counters::sanitize_counter_modes`] 一份（`counters` 金标对拍的就是它），
/// 这里只把它的结果序列化成设置值。原先本 crate 另抄了一份遍历 `default_counter_modes()` 序列化键的
/// 实现，生产走这份、金标护那份，改哪一份另一份都照样绿。本构建不认识的 id 由
/// [`collect_unknown_counter_modes`] / [`merge_unknown_counter_modes`] 侧存并回（IR-D-21，依赖盘面原始 JSON，
/// 留在本 crate）。
#[must_use]
pub fn counter_modes_setting_value(value: &Value) -> Option<Value> {
    let modes = hm_core::counters::sanitize_counter_modes(Some(value))?;
    serde_json::to_value(modes).ok()
}

/// 盘上 `counterModes` 里本构建不认识的计数器 id（IR-D-21，B4-18 / D-14 的嵌套层）。
///
/// [`counter_modes_setting_value`] 只遍历本构建的默认表，新版本新增的计数器 id 在旧构建里被丢掉，
/// 任何一次保存都会把它们删掉——用户在新版里把某个新计数器设成 never，回退旧版保存一次再升级
/// 回来，该项被重置为 auto。`CounterModes` 以枚举为键、放不进内存数据，所以侧存在
/// [`SettingsStore`] 里、落盘时并回（[`merge_unknown_counter_modes`]）。只收对象形态的项。
#[must_use]
pub fn collect_unknown_counter_modes(raw: &Map<String, Value>) -> Map<String, Value> {
    let Some(modes) = raw.get("counterModes").and_then(Value::as_object) else {
        return Map::new();
    };
    let Ok(Value::Object(known)) = serde_json::to_value(hm_core::types::default_counter_modes())
    else {
        return Map::new();
    };
    modes
        .iter()
        .filter(|(id, row)| !known.contains_key(id.as_str()) && row.is_object())
        .map(|(id, row)| (id.clone(), row.clone()))
        .collect()
}

/// 把侧存的未知计数器 id 并回落盘体的 `counterModes`（IR-D-21）；本构建认识的 id 以内存值为准。
pub fn merge_unknown_counter_modes(body: &mut Map<String, Value>, unknown: &Map<String, Value>) {
    if unknown.is_empty() {
        return;
    }
    if let Some(Value::Object(modes)) = body.get_mut("counterModes") {
        for (id, row) in unknown {
            if !modes.contains_key(id) {
                modes.insert(id.clone(), row.clone());
            }
        }
    }
}

/// 设置补丁净化的核心（TS `sanitizeSettings`）。
///
/// `drop_secret_placeholders = true` 即 IPC 路径：额外丢弃等于 [`SECRET_PLACEHOLDER`] 的密钥值
/// （设置页回显值防覆盖），并拒绝渲染进程改写 `settingsVersion`。
fn sanitize_settings(raw: &Value, drop_secret_placeholders: bool) -> Map<String, Value> {
    let mut out = Map::new();
    let Some(obj) = raw.as_object() else {
        return out;
    };
    for (key, value) in obj {
        let Some(kind) = setting_kind(key) else {
            continue;
        };
        let v: Option<Value> = match kind {
            SettingKind::Lang => value
                .as_str()
                .filter(|s| SUPPORTED_LANGS.contains(s))
                .map(Value::from),
            SettingKind::Bool => value.as_bool().map(Value::from),
            SettingKind::Num => clamp_setting_num(key, value).map(setting_num_value),
            SettingKind::Str => {
                if key == "hsPath" {
                    sanitize_hs_path(value)
                } else if key == "proxyUrl" {
                    // E1-09：代理规则不带凭据（hm-data 丢掉 userinfo，认证代理回 407），
                    // 写进来的账号密码既不生效又明文落盘——写入 / 读盘时一律剥掉
                    value
                        .as_str()
                        .filter(|s| s.len() <= MAX_SETTING_STR_LEN)
                        .map(|s| Value::from(strip_url_userinfo(s)))
                } else if let Some(list) = str_whitelist(key) {
                    value
                        .as_str()
                        .and_then(|s| list.iter().find(|v| **v == s))
                        .map(|s| Value::from(*s))
                } else if SETTINGS_HOTKEY_KEYS.contains(&key.as_str()) {
                    // IR2-C-02：旧捕获器按 Electron 语法写下的 `…+Return` 读盘 / 写入即改写成
                    // global-hotkey 认的 `…+Enter`（落盘值迁移，与注册前的归一同一处）
                    value
                        .as_str()
                        .filter(|s| s.len() <= MAX_SETTING_STR_LEN)
                        .map(|s| Value::from(crate::policy::normalize_hotkey_accel(s)))
                } else {
                    value
                        .as_str()
                        .filter(|s| s.len() <= MAX_SETTING_STR_LEN)
                        .map(Value::from)
                }
            }
            // 几何四项的分量同样要走 `setting_num_value`：窗口位置 / 尺寸几乎全是整值，
            // 写成 `12.0` 就与 TS 的 settings.json 不再逐字节兼容（规格 §0.1 第 3 条）。
            SettingKind::PosPx => sanitize_pixel_pos(value),
            SettingKind::PosRatio => sanitize_ratio_pos(value),
            SettingKind::Size => match (finite_num(value.get("w")), finite_num(value.get("h"))) {
                (Some(w), Some(h)) => Some(serde_json::json!({
                    "w": setting_num_value(w),
                    "h": setting_num_value(h),
                })),
                _ => None,
            },
            SettingKind::Bounds => match (
                finite_num(value.get("x")),
                finite_num(value.get("y")),
                finite_num(value.get("w")),
                finite_num(value.get("h")),
            ) {
                (Some(x), Some(y), Some(w), Some(h)) => {
                    let mut bounds = serde_json::json!({
                        "x": setting_num_value(x),
                        "y": setting_num_value(y),
                        "w": setting_num_value(w),
                        "h": setting_num_value(h),
                    });
                    // 独立面板的物理左上角（IR2-J-05，混合 DPI 下重启复位到原屏）：两项都合法才留，
                    // 按整像素存；缺了就是旧形状，读的一方按逻辑 x / y 走旧路径（R2 兼容）
                    if let (Some(px), Some(py)) =
                        (finite_num(value.get("px")), finite_num(value.get("py")))
                    {
                        bounds["px"] = setting_num_value(px.round());
                        bounds["py"] = setting_num_value(py.round());
                    }
                    // 主窗记下时的显示器布局指纹（外审 UI2，`windows::display_fingerprint`）：只认 1–32 位十六进制串
                    if let Some(sig) = value.get("sig").and_then(Value::as_str).filter(|s| {
                        (1..=32).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_hexdigit())
                    }) {
                        bounds["sig"] = Value::from(sig);
                    }
                    Some(bounds)
                }
                _ => None,
            },
            SettingKind::CounterModes => counter_modes_setting_value(value),
            SettingKind::Color => sanitize_setting_color(value),
            SettingKind::Enum => sanitize_setting_enum(key, value),
            SettingKind::Path => sanitize_skin_image_path(value),
            SettingKind::Json => sanitize_setting_json(key, value),
            SettingKind::IdList => sanitize_setting_id_list(value),
            SettingKind::Version => {
                // 磁盘接受正整数版本；IPC 补丁一律丢弃，防止渲染进程改写迁移水位
                if drop_secret_placeholders {
                    None
                } else {
                    value
                        .as_i64()
                        .filter(|n| *n >= 1 && (*n as f64) <= MAX_SETTING_NUM)
                        .map(Value::from)
                }
            }
        };
        let Some(v) = v else { continue };
        if drop_secret_placeholders
            && SECRET_KEYS.contains(&key.as_str())
            && v.as_str() == Some(SECRET_PLACEHOLDER)
        {
            continue;
        }
        out.insert(key.clone(), v);
    }
    out
}

/// IPC 层设置补丁净化（TS `sanitizeSettingsPatch`）。
#[must_use]
pub fn sanitize_settings_patch(raw: &Value) -> Map<String, Value> {
    sanitize_settings(raw, true)
}

/// 磁盘设置加载的净化（TS `sanitizeStoredSettings`）。
#[must_use]
pub fn sanitize_stored_settings(raw: &Value) -> Map<String, Value> {
    sanitize_settings(raw, false)
}

/// 广播给渲染进程的设置：密钥换成占位符，空密钥保持空串（TS `redactSettings`）。
#[must_use]
pub fn redact_settings(mut s: Value) -> Value {
    for key in SECRET_KEYS {
        let filled = s
            .get(key)
            .and_then(Value::as_str)
            .is_some_and(|v| !v.is_empty());
        if let Some(slot) = s.get_mut(key) {
            *slot = Value::from(if filled { SECRET_PLACEHOLDER } else { "" });
        }
    }
    s
}

/// URL 里 userinfo 的字节范围（`user:pass@` 含 `@`）；没有则 `None`。
/// 没写 scheme 时整串开头就是 authority（用户常直接填 `user:pass@host:port`）。
///
/// 边界口径与日志脱敏共用 [`crate::logging::url_userinfo_at`]（IR-D-18 / IR-D-18-r1）：记号到第一个
/// 空白为止，密码里含 `/`、`?`、`#`、`@` 时按它的三级判据延伸到真正的 userinfo 结尾——旧实现在第一个
/// `/?#` 处截 authority，`http://bob:p#ss@proxy:8080` 的密码明文写进 settings.json、下发渲染层、带进诊断包。
fn url_userinfo_span(url: &str) -> Option<(usize, usize)> {
    let start = url.find("://").map_or(0, |p| p + 3);
    let limit = url[start..]
        .find(char::is_whitespace)
        .map_or(url.len(), |i| start + i);
    crate::logging::url_userinfo_at(url, start, limit).map(|at| (start, at + 1))
}

/// 剥掉 URL 里的账号密码（E1-09）：`http://user:pass@proxy:8080` → `http://proxy:8080`。
#[must_use]
pub fn strip_url_userinfo(url: &str) -> String {
    match url_userinfo_span(url) {
        Some((a, b)) => format!("{}{}", &url[..a], &url[b..]),
        None => url.to_string(),
    }
}

/// 账号密码打码（E1-09）：`ws://bob:pw@host` → `ws://***@host`；没有 userinfo 原样返回。
#[must_use]
pub fn mask_url_userinfo(url: &str) -> String {
    match url_userinfo_span(url) {
        Some((a, b)) => format!("{}***@{}", &url[..a], &url[b..]),
        None => url.to_string(),
    }
}

/// 诊断包里的设置（E1-09）：在 [`redact_settings`] 之上，对 `proxyUrl` / `obsUrl` 的 userinfo 打码。
///
/// 广播给渲染层的那份**不能**打码：设置页会把收到的值原样写回，打了码就把真实地址写坏了。
#[must_use]
pub fn redact_settings_for_diagnostics(s: Value) -> Value {
    let mut s = redact_settings(s);
    for key in ["proxyUrl", "obsUrl"] {
        if let Some(slot) = s.get_mut(key) {
            if let Some(url) = slot.as_str() {
                *slot = Value::from(mask_url_userinfo(url));
            }
        }
    }
    s
}

/* ────────────────────── 角色过滤 / 副作用键组 ────────────────────── */

/// 悬浮层 / 独立面板允许写入的设置键前缀（TS `OVERLAY_SETTING_KEY_PREFIXES`）。
const OVERLAY_SETTING_KEY_PREFIXES: [&str; 2] = ["overlayPos", "overlaySize"];
/// 悬浮层就地工具条可写的**显式枚举**键（TS `OVERLAY_INPANEL_KEYS`）。
///
/// WP-4C（F1-05）追加战棋置顶三键：置顶在悬浮层的随从池里点，「记住」时要落设置。
const OVERLAY_INPANEL_KEYS: [&str; 6] = [
    "overlayOpacity",
    "overlayFontScale",
    "clickThroughLocked",
    "bgPinnedMinions",
    "bgPinnedRaces",
    "bgPinsRemember",
];

/// TS `overlaySettingKeyWritable`。
#[must_use]
pub fn overlay_setting_key_writable(key: &str) -> bool {
    OVERLAY_SETTING_KEY_PREFIXES
        .iter()
        .any(|p| key.starts_with(p))
        || OVERLAY_INPANEL_KEYS.contains(&key)
}

/// 非主窗角色的 `set-setting` 补丁：只保留悬浮层可写键，其余静默丢弃
/// （TS `restrictSettingsPatchToOverlayKeys`，与 preload 过滤构成纵深）。
#[must_use]
pub fn restrict_settings_patch_to_overlay_keys(raw: &Value) -> Value {
    let mut out = Map::new();
    if let Some(obj) = raw.as_object() {
        for (k, v) in obj {
            if overlay_setting_key_writable(k) {
                out.insert(k.clone(), v.clone());
            }
        }
    }
    Value::Object(out)
}

/// 纯几何补丁（M6）：走合并写；只要出现任何**非**几何键就必须同步 `set()`。
#[must_use]
pub fn settings_patch_is_geometry_only(patch: &Map<String, Value>) -> bool {
    if patch.is_empty() {
        return false;
    }
    patch.keys().all(|k| {
        k.starts_with("overlayPos")
            || k.starts_with("overlaySize")
            || (k.starts_with("extraWin") && k.ends_with("Bounds"))
            || k == "mainWinBounds"
    })
}

/// TS `settingsPatchHasAny`。
#[must_use]
pub fn settings_patch_has_any(patch: &Map<String, Value>, keys: &[&str]) -> bool {
    keys.iter().any(|k| patch.contains_key(*k))
}

pub const SETTINGS_OBS_SYNC_KEYS: [&str; 4] =
    ["obsEnabled", "obsUrl", "obsPassword", "obsAllowRemote"];
pub const SETTINGS_TWITCH_SYNC_KEYS: [&str; 4] = [
    "twitchEnabled",
    "twitchChannel",
    "twitchNick",
    "twitchOauth",
];
pub const SETTINGS_HTTP_OVERLAY_SYNC_KEYS: [&str; 2] = ["httpOverlayEnabled", "httpOverlayPort"];
/// 托盘两项的耦合（r15 U3）：`trayResident = false` 时托盘不建，`minimizeToTray = true` 会让关窗把
/// 主窗藏进一个不存在的托盘——无处可回。这个非法组合**自动纠正、不拒绝**：
///
/// - 补丁里明确把 `minimizeToTray` 设成 true（且没带 `trayResident`）→ 跟着补 `trayResident = true`；
/// - 其余情况（关常驻、两键同在一个补丁、读盘遗留）→ 补 `minimizeToTray = false`。
///
/// `current` 是改之前的整份设置（读盘时传空表，`patch` 即整份数据）；两边都缺键时按出厂值 true。
/// 非 bool 值视同缺键（补丁已过 `sanitize_settings_patch`，正常走不到）。
pub fn couple_tray_patch(current: &Map<String, Value>, patch: &mut Map<String, Value>) {
    fn effective(current: &Map<String, Value>, patch: &Map<String, Value>, key: &str) -> bool {
        patch
            .get(key)
            .and_then(Value::as_bool)
            .or_else(|| current.get(key).and_then(Value::as_bool))
            .unwrap_or(true)
    }
    if effective(current, patch, "trayResident") || !effective(current, patch, "minimizeToTray") {
        return;
    }
    let turning_on_minimize = patch.get("minimizeToTray").and_then(Value::as_bool) == Some(true)
        && !patch.contains_key("trayResident");
    if turning_on_minimize {
        patch.insert("trayResident".to_string(), Value::Bool(true));
    } else {
        patch.insert("minimizeToTray".to_string(), Value::Bool(false));
    }
}

/// 托盘菜单里有勾选态的键（改一项要整表重建）。`overlayPreview` / `onboardingDone` 决定首启预览的临时解锁
/// （U2，[`SettingsStore::click_through_locked`]），「锁定鼠标穿透」的勾选跟着变。
pub const SETTINGS_TRAY_MENU_KEYS: [&str; 5] = [
    "overlayEnabled",
    "clickThroughLocked",
    "lang",
    "overlayPreview",
    "onboardingDone",
];
/// 任一热键改动都要整组重注册。
pub const SETTINGS_HOTKEY_KEYS: [&str; 7] = [
    "hotkeyToggleOverlay",
    "hotkeyToggleLock",
    "hotkeyPanelDeck",
    "hotkeyPanelOpp",
    "hotkeyPanelBg",
    "hotkeyPanelArena",
    "hotkeyNextDeck",
];
/// 网络组：代理两项 + 国服官网卡库兜底（WP-4F；同走 `ApplyProxy`，`Stores::apply_proxy` 一并同步开关）。
pub const SETTINGS_PROXY_SYNC_KEYS: [&str; 3] = ["proxyMode", "proxyUrl", "cnCardsFallback"];
pub const SETTINGS_CLOUD_SYNC_KEYS: [&str; 6] = [
    "cloudStatsEnabled",
    "constructedRank",
    "constructedTime",
    "bgMmrSlice",
    "bgTimeSlice",
    "arenaTimeSlice",
];

/* ─────────────────────────────── 自启 ─────────────────────────────── */

/// 登录项目标值（TS `autoLaunchLoginSettings`）。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LoginItemSettings {
    pub open_at_login: bool,
    /// Portable 安装用 `PORTABLE_EXECUTABLE_FILE` 登记，避免指向临时解压目录
    pub path: Option<String>,
}

#[must_use]
pub fn auto_launch_login_settings(
    auto_launch: bool,
    portable_exe: Option<&str>,
) -> LoginItemSettings {
    let exe = portable_exe.map(str::trim).filter(|s| !s.is_empty());
    LoginItemSettings {
        open_at_login: auto_launch,
        path: exe.map(str::to_string),
    }
}

/// 登录项是否需要改写（TS `autoLaunchNeedsWrite`）：值没变就别写注册表 Run 项。
#[must_use]
pub fn auto_launch_needs_write(
    current: Option<&LoginItemSettings>,
    desired: &LoginItemSettings,
) -> bool {
    let Some(cur) = current else { return true };
    if cur.open_at_login != desired.open_at_login {
        return true;
    }
    // 只在我们显式指定 path（便携版）时才比对路径
    let Some(want) = desired.path.as_deref() else {
        return false;
    };
    let norm = |s: &str| s.trim().trim_matches('"').to_ascii_lowercase();
    norm(cur.path.as_deref().unwrap_or("")) != norm(want)
}

/* ─────────────────────────────── 迁移 ─────────────────────────────── */

/// v1→v2：一次性把云统计与内存侧车重置为新默认 true（TS `migrateV1toV2`）。
pub fn migrate_v1_to_v2(raw: &mut Map<String, Value>) {
    raw.insert("cloudStatsEnabled".to_string(), Value::Bool(true));
    raw.insert("memoryReaderEnabled".to_string(), Value::Bool(true));
}

/// v2→v3：老用户升级不得被改现状——标记引导已完成并落 `expert`（TS `migrateV2toV3`）。
pub fn migrate_v2_to_v3(raw: &mut Map<String, Value>) {
    raw.insert("onboardingDone".to_string(), Value::Bool(true));
    raw.insert("uiMode".to_string(), Value::from("expert"));
}

/// TS `readSettingsVersion`。
#[must_use]
pub fn read_settings_version(raw: &Map<String, Value>) -> i64 {
    match raw.get("settingsVersion") {
        Some(v) if v.is_i64() && v.as_i64().is_some_and(|n| n >= 1) => {
            v.as_i64().unwrap_or(CURRENT_SETTINGS_VERSION)
        }
        // 全新安装（文件不存在 → 空对象）没有历史可迁（M-25）
        None if raw.is_empty() => CURRENT_SETTINGS_VERSION,
        // 键缺失 = 历史 v1 文件
        None => LEGACY_SETTINGS_VERSION,
        // 键存在但格式非法（字符串 / 小数 / 负数）：按当前版本处理，宁可少迁不误迁
        Some(_) => CURRENT_SETTINGS_VERSION,
    }
}

/// 已退役的设置键：读盘时丢弃，**不**当「未知键」原样写回（R2 / D-14 的例外）。
///
/// D-14 让同版本的未知键原样保留，好让新构建加的键经得起「回退旧构建 → 保存」；但本构建
/// 主动删掉的键也会因此永远留在 settings.json 里。退役键不升版本号（升了也挡不住：旧构建在
/// future 模式下照样把它写回来），而是在这里点名。只追加、不移除——退役是单向的。
///
/// - `showBgSim`：战棋战斗胜率估算开关。模拟不移植（ROADMAP R1），D-5（2026-09-23）连同
///   `BgVM.sim*` 契约一并删除。
pub const RETIRED_SETTING_KEYS: &[&str] = &["showBgSim"];

/// 版本高于当前时保留的未知键（TS `collectUnknownSettings`）；[`RETIRED_SETTING_KEYS`] 一律不留。
#[must_use]
pub fn collect_unknown_settings(raw: &Map<String, Value>) -> Map<String, Value> {
    let mut out = Map::new();
    for (k, v) in raw {
        if k == "settingsVersion"
            || setting_kind(k).is_some()
            || RETIRED_SETTING_KEYS.contains(&k.as_str())
        {
            continue;
        }
        out.insert(k.clone(), v.clone());
    }
    out
}

/// TS `SettingsMigrateResult`。
#[derive(Debug, Clone, Default)]
pub struct SettingsMigrateResult {
    pub data: Map<String, Value>,
    pub version: i64,
    /// 发生了迁移，调用方应回写磁盘
    pub migrated: bool,
    /// 磁盘版本高于当前：不跑迁移、不降版本、保留未知键
    pub future: bool,
    pub leftover: Map<String, Value>,
    /// 迁移表缺步：停在能到达的最高版本，不 panic（M-25）
    pub error: Option<String>,
}

/// 按版本依次跑迁移（TS `migrateStoredSettings`）。
#[must_use]
pub fn migrate_stored_settings(raw: &Map<String, Value>) -> SettingsMigrateResult {
    let version = read_settings_version(raw);
    if version > CURRENT_SETTINGS_VERSION {
        return SettingsMigrateResult {
            data: raw.clone(),
            version,
            future: true,
            leftover: collect_unknown_settings(raw),
            ..SettingsMigrateResult::default()
        };
    }
    let mut data = raw.clone();
    let mut current = version;
    while current < CURRENT_SETTINGS_VERSION {
        match current {
            1 => migrate_v1_to_v2(&mut data),
            2 => migrate_v2_to_v3(&mut data),
            _ => {
                // 缺步不是用户数据的错：不能让构造点因此炸掉成僵尸进程（M-02）
                let error = format!("settings migration missing: v{current} → v{}", current + 1);
                tracing::warn!("[settings] {error}");
                data.insert("settingsVersion".to_string(), Value::from(current));
                return SettingsMigrateResult {
                    data,
                    version: current,
                    error: Some(error),
                    ..SettingsMigrateResult::default()
                };
            }
        }
        current += 1;
    }
    data.insert(
        "settingsVersion".to_string(),
        Value::from(CURRENT_SETTINGS_VERSION),
    );
    SettingsMigrateResult {
        data,
        version: CURRENT_SETTINGS_VERSION,
        migrated: version < CURRENT_SETTINGS_VERSION,
        ..SettingsMigrateResult::default()
    }
}

/* ─────────────────────────────── 密钥 ─────────────────────────────── */

/// 密钥后端。
///
/// Electron 版用 `safeStorage`（Windows 上是 DPAPI），密文带 `safeStorage:v1:` 前缀写在
/// settings.json 里。Rust 版改用**系统凭据管理器**（Windows Credential Manager，
/// 经 `keyring` crate），settings.json 里只留 `keyring:v1:` 占位。
///
/// 老文件的 `safeStorage:v1:` 密文**解不开**（DPAPI 密文能解，但那是 Electron 的封装格式，
/// 没有公开的解封装契约）。取舍：把它当作「密钥已丢失」，读成空串并在状态页提示用户重填；
/// **不删掉原值**——`persistedSecrets` 会把原始磁盘形态留着，用户没改动时原样写回，
/// 万一回退到 Electron 版还能用。见 [`SettingsStore::secret_migration_pending`]。
///
/// Linux 上没有凭据管理器依赖（不引 libsecret），走 [`FileSecretStore`] 文件回落，
/// 并在诊断里标注 `secrets=file-fallback`。**Linux 只是开发宿主，此路径不作生产承诺。**
pub trait SecretStore: std::fmt::Debug + Send + Sync {
    /// 后端名，进诊断包。
    fn backend(&self) -> &'static str;
    /// 读一个密钥。
    ///
    /// IR-D-06：`Ok(None)` 与 `Err` 是两回事——前者是「后端能查、条目确实不存在」
    /// （例如把备份恢复到另一台机器），后者是「后端本身查不动」（钥匙环被锁定等）。
    /// 旧实现把两者都折成 `None`，界面上看不出该不该提示用户重填。
    fn get(&self, key: &str) -> Result<Option<String>, String>;
    /// 写一个密钥（空串等于删除）。失败返回 `Err`。
    fn set(&self, key: &str, value: &str) -> Result<(), String>;
}

/// Windows 凭据管理器（`keyring`）：薄包装 [`crate::integrations::secrets::KeyringStore`]
/// （E1-10 / IR2-J-17：`keyring::Entry` 只在那一处构造，两套门面不再各写一份；Target Name 形态
/// `<key>.HearthMate` 见 [`crate::integrations::secrets::KEYRING_SERVICE`]）。
#[cfg(windows)]
#[derive(Debug, Default)]
pub struct KeyringSecretStore;

#[cfg(windows)]
impl SecretStore for KeyringSecretStore {
    fn backend(&self) -> &'static str {
        "windows-credential-manager"
    }

    fn get(&self, key: &str) -> Result<Option<String>, String> {
        use crate::integrations::secrets::SecretStore as _;
        crate::integrations::secrets::KeyringStore
            .get(key)
            .map_err(|e| {
                tracing::warn!("[settings] 读凭据失败 {key}: {e}");
                keyring_error_detail(e)
            })
    }

    fn set(&self, key: &str, value: &str) -> Result<(), String> {
        use crate::integrations::secrets::SecretStore as _;
        let store = crate::integrations::secrets::KeyringStore;
        // 空串 = 删除（不存在视为成功，与旧实现同）
        if value.is_empty() {
            store.delete(key)
        } else {
            store.set(key, value)
        }
        .map_err(keyring_error_detail)
    }
}

/// 集成那一侧的密钥错误 → 设置这一侧的错误串（保持旧实现的文案：只要后端给的原因）。
#[cfg(windows)]
fn keyring_error_detail(e: crate::integrations::IntegrationError) -> String {
    match e {
        crate::integrations::IntegrationError::Secret { detail, .. } => detail,
        other => other.to_string(),
    }
}

/// Linux 开发宿主的回落：`<userData>/secrets.json`，**明文**。
///
/// 只为让 Linux 上的端到端能跑通；生产目标平台是 Windows，那条路走凭据管理器。
/// 文件实现与集成那一侧共用 [`crate::integrations::secrets::FileStore`]（E1-10）：同一个文件、
/// 同一把进程内互斥、`0600` 创建。旧实现自己走设置的原子写（按 umask 建文件），两套门面
/// 各自读改写同一个文件，并发时互相覆盖对方的键。
#[derive(Debug)]
pub struct FileSecretStore {
    inner: crate::integrations::secrets::FileStore,
}

impl FileSecretStore {
    #[must_use]
    pub fn new(user_data_dir: &Path) -> Self {
        FileSecretStore {
            inner: crate::integrations::secrets::FileStore::in_dir(user_data_dir),
        }
    }
}

impl SecretStore for FileSecretStore {
    fn backend(&self) -> &'static str {
        "file-fallback"
    }

    fn get(&self, key: &str) -> Result<Option<String>, String> {
        use crate::integrations::secrets::SecretStore as _;
        self.inner.get(key).map_err(|e| {
            tracing::warn!("[settings] 读密钥文件失败 {key}: {e}");
            e.to_string()
        })
    }

    fn set(&self, key: &str, value: &str) -> Result<(), String> {
        use crate::integrations::secrets::SecretStore as _;
        if value.is_empty() {
            self.inner.delete(key)
        } else {
            self.inner.set(key, value)
        }
        .map_err(|e| e.to_string())
    }
}

/// 默认后端：Windows 用凭据管理器，其余平台文件回落。
#[must_use]
pub fn default_secret_store(user_data_dir: &Path) -> Box<dyn SecretStore> {
    #[cfg(windows)]
    {
        let _ = user_data_dir;
        Box::new(KeyringSecretStore)
    }
    #[cfg(not(windows))]
    {
        Box::new(FileSecretStore::new(user_data_dir))
    }
}

/* ─────────────────────────────── 原子写 ─────────────────────────────── */

/// 设置落盘（TS `fsSafe.writeJsonAtomic`）：走 `hm_data::fs::atomic` 的共享实现（CR-39）——
/// 临时文件名 `.<base>.<pid>.<hex>.tmp`、Windows 杀软 / 句柄占用时 rename 有限重试、
/// 失败清掉残留；启动时由 [`SettingsStore::load`] 清理别的进程留下的过期临时文件。
///
/// M6：设置**不** fsync（rename 仍是原子的，崩溃最坏回到上一份完整设置）；
/// 战绩 / 竞技场这类不可再生的记录仍走 fsync 档。
fn write_settings_file(file: &Path, body: &[u8]) -> std::io::Result<()> {
    hm_data::fs::write_file_atomic(file, body, hm_data::fs::AtomicWriteOptions::fast())
        .map_err(hm_data::fs::FsError::into_io)
}

/* ─────────────────────────────── Store ─────────────────────────────── */

/// 存档问题（TS `StoreIssue` 的子集；完整类型在 `hm_core::types`）。
#[derive(Debug, Clone, PartialEq)]
pub struct SettingsIssue {
    pub kind: &'static str,
    pub ts: i64,
    pub detail: Option<String>,
    pub backup: Option<String>,
}

/// `SettingsWrite::persist_payload` 的产物：落盘体 + 本次写成功的密钥磁盘形态 +
/// 此后凭据后端里确定存着的明文（AR-11 的「未变化不重写」判据）。
type PersistPayload = (
    Map<String, Value>,
    BTreeMap<String, String>,
    BTreeMap<String, String>,
);

/// `set` 失败的原因。
#[derive(Debug, thiserror::Error)]
pub enum SettingsError {
    /// 读失败会话内一律拒写：原文件保持原样等待下次启动恢复
    #[error("{SETTINGS_LOAD_FAILED}")]
    LoadFailed,
    #[error("设置落盘失败：{0}")]
    Write(String),
}

/// 一次落盘成功后的密钥记账：`(next_secrets, next_synced)`——密钥的磁盘形态与确定在后端里的明文。
type WrittenSecrets = (BTreeMap<String, String>, BTreeMap<String, String>);

/// 一次设置落盘作业（C1-06）：`Ctx` 锁内由 [`SettingsStore::stage_set`] /
/// [`SettingsStore::stage_flush`] 抄出内存形态，锁外 [`SettingsWrite::run`] 做 IO
/// （凭据管理器 + 原子写），结论交回 [`SettingsStore::finish_write`] 记账或回滚。
///
/// 此前 `set` / `flush` 整段在 `Ctx` 锁内写盘（ext4 上 p50 0.57 ms，Windows + 杀软 + 凭据管理器
/// 更久；托盘两处还在主线程上），穿透轮询 / 喂行 / 广播都排在它后面。
#[derive(Debug)]
pub struct SettingsWrite {
    file: PathBuf,
    secrets: Arc<dyn SecretStore>,
    data: Map<String, Value>,
    future_unknown: Map<String, Value>,
    /// 盘上 `counterModes` 里本构建不认识的计数器 id（IR-D-21）
    counter_modes_unknown: Map<String, Value>,
    persisted_secrets: BTreeMap<String, String>,
    dirty_secrets: BTreeMap<String, ()>,
    synced_secrets: BTreeMap<String, String>,
    load_failed: bool,
    /// `set` 作业的回滚点；`flush` 作业为 `None`
    rollback: Option<SetRollback>,
}

/// `set` 作业失败时的逐键回滚点。
#[derive(Debug)]
struct SetRollback {
    /// 补丁键 → (写入前的值, 本次写入的值)
    keys: Vec<(String, Option<Value>, Value)>,
    previous_dirty: BTreeMap<String, ()>,
    deferred_was_pending: bool,
}

/// [`SettingsWrite::run`] 的结论。
#[derive(Debug)]
pub struct SettingsWriteDone {
    /// 成功时是密钥记账（[`WrittenSecrets`]）
    result: Result<WrittenSecrets, SettingsError>,
    rollback: Option<SetRollback>,
    /// 这次落盘时的脏密钥（成功后只清这些）
    written_dirty: BTreeMap<String, ()>,
    /// 失败时：凭据后端已被本次改写、又没能补偿回去的密钥（IR-D-20）——记账时从同步缓存里
    /// 移除，下一次保存按内存值重写
    unsynced: Vec<String>,
}

impl SettingsWriteDone {
    /// 这次写成了没有（测试 / 诊断用）。
    #[must_use]
    pub fn ok(&self) -> bool {
        self.result.is_ok()
    }
}

impl SettingsWrite {
    /// 做 IO（**在 `Ctx` 锁外调**）：密钥进凭据管理器、`settings.json` 原子写。
    ///
    /// IR-D-20：密钥先进凭据后端、`settings.json` 后写。文件没写成（或第二个密钥写失败）时，
    /// 已经改写的后端条目按写入前确定存着的值补回去；补偿不了的交给记账从同步缓存里移除——
    /// 否则内存回滚到旧值、同步缓存也还是旧值，之后任何一次成功保存都判「后端里已是这个值」
    /// 而跳过重写，重启读到的是那个「没保存上」的新值。
    #[must_use]
    pub fn run(self) -> SettingsWriteDone {
        let mut touched = Vec::new();
        let result = self.persist(&mut touched);
        let unsynced = if result.is_err() {
            self.compensate_secrets(&touched)
        } else {
            Vec::new()
        };
        SettingsWriteDone {
            result,
            rollback: self.rollback,
            written_dirty: self.dirty_secrets,
            unsynced,
        }
    }

    fn persist(&self, touched: &mut Vec<String>) -> Result<WrittenSecrets, SettingsError> {
        if self.load_failed {
            return Err(SettingsError::LoadFailed);
        }
        #[cfg(test)]
        io_probe::note();
        let (body, next_secrets, next_synced) = self.persist_payload(touched)?;
        let text = serde_json::to_string_pretty(&Value::Object(body))
            .map_err(|e| SettingsError::Write(e.to_string()))?;
        write_settings_file(&self.file, text.as_bytes())
            .map_err(|e| SettingsError::Write(e.to_string()))?;
        Ok((next_secrets, next_synced))
    }

    /// 落盘失败后把本次改写过的凭据后端条目补回写入前的值（IR-D-20）。返回补偿不了的键。
    ///
    /// 写入前的值：同步缓存里有 → 那就是后端里确定存着的明文；缓存里没有、盘上也不是
    /// `keyring:v1:` 占位（空 / 明文 / Electron 密文）→ 写入前后端里没有这一项，删掉；
    /// 盘上是占位却不知道原值（加载时后端读失败）→ 补偿不了。
    fn compensate_secrets(&self, touched: &[String]) -> Vec<String> {
        let mut unsynced = Vec::new();
        for key in touched {
            let previous = match self.synced_secrets.get(key) {
                Some(v) => Some(v.as_str()),
                None if !self
                    .persisted_secrets
                    .get(key)
                    .is_some_and(|v| v.starts_with(KEYRING_SECRET_PREFIX)) =>
                {
                    Some("")
                }
                None => None,
            };
            match previous.map(|v| self.secrets.set(key, v)) {
                Some(Ok(())) => {}
                Some(Err(e)) => {
                    tracing::warn!("[settings] 落盘失败后补偿凭据失败 {key}：{e}");
                    unsynced.push(key.clone());
                }
                None => {
                    tracing::warn!("[settings] 落盘失败，凭据 {key} 写入前的值未知，下次保存重写");
                    unsynced.push(key.clone());
                }
            }
        }
        unsynced
    }

    /// 组装落盘内容：密钥搬进凭据管理器，文件里只留 `keyring:v1:<id>` 占位。
    ///
    /// AR-11：只有**值确实变了**（或盘上还不是 `keyring:v1:` 占位，需要迁移）的密钥才进后端；
    /// 已空又被清空一次的也不再删第二遍。`touched` 记下本次真的改写了后端的键（IR-D-20）。
    fn persist_payload(&self, touched: &mut Vec<String>) -> Result<PersistPayload, SettingsError> {
        let mut persisted = self.data.clone();
        let mut next_secrets = BTreeMap::new();
        let mut next_synced = self.synced_secrets.clone();
        for key in SECRET_KEYS {
            let plain = persisted
                .get(key)
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let dirty = self.dirty_secrets.contains_key(key);
            let placeholder = format!("{KEYRING_SECRET_PREFIX}{key}");
            let on_disk = self.persisted_secrets.get(key).map(String::as_str);
            let disk_value = if plain.is_empty() {
                // 读不出来产生的运行时空值 ≠ 用户主动清空
                if dirty && on_disk.is_some_and(|v| !v.is_empty()) {
                    self.secrets.set(key, "").map_err(SettingsError::Write)?;
                    touched.push(key.to_string());
                    next_synced.remove(key);
                    String::new()
                } else if dirty {
                    // 盘上本来就是空：没有东西可删
                    String::new()
                } else {
                    on_disk.unwrap_or_default().to_string()
                }
            } else if on_disk == Some(placeholder.as_str())
                && self.synced_secrets.get(key) == Some(&plain)
            {
                // 后端里已经是这个值：不重写
                placeholder
            } else {
                match self.secrets.set(key, &plain) {
                    Ok(()) => {
                        touched.push(key.to_string());
                        next_synced.insert(key.to_string(), plain.clone());
                        placeholder
                    }
                    Err(e) if dirty => return Err(SettingsError::Write(e)),
                    Err(e) => {
                        // 用户没改这个密钥、后端又坏了：保留磁盘原样，别把它擦掉
                        tracing::warn!("[settings] 写凭据失败 {key}：{e}");
                        self.persisted_secrets.get(key).cloned().unwrap_or_default()
                    }
                }
            };
            persisted.insert(key.to_string(), Value::from(disk_value.clone()));
            next_secrets.insert(key.to_string(), disk_value);
        }
        let mut body = self.future_unknown.clone();
        for (k, v) in persisted {
            body.insert(k, v);
        }
        // IR-D-21：新版本加的计数器 id 原样写回
        merge_unknown_counter_modes(&mut body, &self.counter_modes_unknown);
        Ok((body, next_secrets, next_synced))
    }
}

/// 测试探针（C1-06）：落盘作业真正做 IO 的那一刻回调，测试据此断言「此刻不在 `Ctx` 锁内」。
#[cfg(test)]
pub(crate) mod io_probe {
    use std::cell::RefCell;

    thread_local! {
        static PROBE: RefCell<Option<Box<dyn Fn()>>> = const { RefCell::new(None) };
    }

    /// 在本线程装一个探针（`None` 卸下）。
    pub(crate) fn set(probe: Option<Box<dyn Fn()>>) {
        PROBE.with(|p| *p.borrow_mut() = probe);
    }

    pub(super) fn note() {
        PROBE.with(|p| {
            if let Some(f) = p.borrow().as_ref() {
                f();
            }
        });
    }
}

/// 设置存储（TS `SettingsStore`）。
///
/// 内部状态是 `serde_json::Map`（保序，来自 workspace 的 `serde_json/preserve_order`），
/// 对外用 [`SettingsStore::typed`] 转成 [`AppSettings`]。这样「磁盘形状」与「业务类型」
/// 两件事各归各位：未知键、未来版本键都活在 Map 里，不会因为 Rust 结构体没有对应字段而丢。
#[derive(Debug)]
pub struct SettingsStore {
    file: PathBuf,
    data: Map<String, Value>,
    /// 凭据后端（`Arc`：落盘作业要在 `Ctx` 锁外用它，C1-06）
    secrets: Arc<dyn SecretStore>,
    /// 最近一次成功 / 原始磁盘形态；后端暂不可用时必须原样保留
    persisted_secrets: BTreeMap<String, String>,
    dirty_secrets: BTreeMap<String, ()>,
    /// 凭据后端里**确定**存着的明文（加载时读回的 / 本进程写成功的）。
    ///
    /// AR-11：保存时明文与这里一致、且磁盘占位已是 `keyring:v1:` 的密钥不再重写——
    /// 以前每次 `set`（含几何合并写的 flush）都把全部密钥重写一遍凭据管理器。
    synced_secrets: BTreeMap<String, String>,
    /// 未来版本文件里 sanitize 会丢掉的未知键；保存时原样写回
    future_unknown: Map<String, Value>,
    /// 盘上 `counterModes` 里本构建不认识的计数器 id；保存时并回（IR-D-21）
    counter_modes_unknown: Map<String, Value>,
    load_failed: bool,
    load_failed_at: Option<i64>,
    corrupt_backup: Option<String>,
    corrupt_at: Option<i64>,
    /// 坏档的细分原因（`invalid-utf8` = 有损读入，原文件仍在、留了副本）
    corrupt_detail: Option<&'static str>,
    initial_save_error: Option<String>,
    initial_save_error_at: Option<i64>,
    /// 盘上还留着 Electron safeStorage 密文（本实现解不开）
    secret_migration_pending: bool,
    /// 逐键的密钥缺失原因（IR-D-06）：`SECRET_KEYS` 里查得到值但用不了的才登记；
    /// 用户重填成功（[`SettingsStore::commit_written`]）即清掉。
    secret_issues: BTreeMap<String, SecretIssueKind>,
    /// 待写的合并结果（M6）
    deferred_pending: bool,
    /// 内存设置的修订号：内容每变一次（含回滚）递增（C1-08：`settings` 分片的版本号）
    revision: u64,
    /// 脱敏副本的记忆化：`(revision, 副本)`，见 [`SettingsStore::redacted_shard`]
    redacted_memo: Option<(u64, std::sync::Arc<Value>)>,
    /// U2：本会话里首启预览临时解锁期间有人显式写过 `clickThroughLocked`（托盘 / 热键 / 悬浮层锁定按钮 /
    /// 设置页），之后不再临时解锁、以落盘值为准。只在内存里，不落盘。见 [`SettingsStore::onboarding_preview_unlocked`]
    preview_unlock_released: bool,
    /// r15 R13：本会话里有人把 `overlayPreview` 写成开（且此后还没进过真实对局）。临时解锁只认「这一次运行里
    /// 真的开了预览」：`overlayPreview` 会落盘，重启后盘上的开不算数；真实对局开局即收回（[`SettingsStore::note_real_game`]）。
    /// 只在内存里，不落盘。
    preview_armed: bool,
    /// r15 R13：宿主最近一次报来的「真实对局进行中」（[`SettingsStore::note_real_game`]）；对局中不临时解锁。
    in_real_game: bool,
    /// 加载时 `settings.json` 是否不存在（全新安装 / 被清空重建）。
    ///
    /// IR-D-05：`data` 在 `load()` 里先铺 `default_settings_map()`（`lang` 非空）再叠盘上的值，
    /// 所以 `text("lang").is_empty()` 恒为假，靠它判断「要不要按系统 locale 落一次语言」
    /// 是死代码。改用这个在构造时就定死的标志。
    is_fresh: bool,
}

impl SettingsStore {
    /// 加载（或创建）`settings.json`。**永不 panic**：读不动就按默认值跑并拒写。
    ///
    /// 与 TS 构造函数一一对应：坏档备份 → 迁移 → 净化 → 密钥解封 → `{...defaults, ...clean}`
    /// →（首装 / 迁移 / 密钥迁移时）机会主义回写。
    #[must_use]
    pub fn load(file: PathBuf, secrets: Box<dyn SecretStore>, now_ms: i64) -> Self {
        // CR-39：上次崩溃在「写临时文件 → rename」之间留下的残留（别的进程、超过 1 h 的才删）
        if let Some(base) = file.file_name().and_then(|n| n.to_str()) {
            let _ = hm_data::fs::cleanup_stale_temp_files(
                file.parent().unwrap_or_else(|| Path::new(".")),
                &hm_data::fs::StaleTempOptions {
                    base_name: Some(base),
                    ..hm_data::fs::StaleTempOptions::default()
                },
            );
        }
        let fresh = !file.exists();
        let mut store = SettingsStore {
            file,
            data: Map::new(),
            secrets: Arc::from(secrets),
            persisted_secrets: BTreeMap::new(),
            dirty_secrets: BTreeMap::new(),
            synced_secrets: BTreeMap::new(),
            future_unknown: Map::new(),
            counter_modes_unknown: Map::new(),
            load_failed: false,
            load_failed_at: None,
            corrupt_backup: None,
            corrupt_at: None,
            corrupt_detail: None,
            initial_save_error: None,
            initial_save_error_at: None,
            secret_migration_pending: false,
            secret_issues: BTreeMap::new(),
            deferred_pending: false,
            revision: 1,
            redacted_memo: None,
            preview_unlock_released: false,
            preview_armed: false,
            in_real_game: false,
            is_fresh: fresh,
        };
        let loaded = store.read_json_object_safe(fresh, now_ms);
        let migrated = migrate_stored_settings(&loaded);
        let mut clean = sanitize_stored_settings(&Value::Object(migrated.data.clone()));

        // 密钥：盘上的形态记进 persistedSecrets，内存里放明文
        for key in SECRET_KEYS {
            let Some(value) = clean
                .get(key)
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
            else {
                continue;
            };
            let value = value.to_string();
            store
                .persisted_secrets
                .insert(key.to_string(), value.clone());
            if let Some(id) = value.strip_prefix(KEYRING_SECRET_PREFIX) {
                match store.secrets.get(id) {
                    Ok(Some(plain)) if !plain.is_empty() => {
                        store.synced_secrets.insert(key.to_string(), plain.clone());
                        clean.insert(key.to_string(), Value::from(plain));
                    }
                    Ok(_) => {
                        // 占位还在，后端里却查不到这个条目（例如备份恢复到了另一台机器）
                        store
                            .secret_issues
                            .insert(key.to_string(), SecretIssueKind::Missing);
                        clean.insert(key.to_string(), Value::from(""));
                    }
                    Err(e) => {
                        // 后端本身读失败（钥匙环锁定等）：是否还在存不确定，不能当「用户没填过」处理
                        tracing::warn!("[settings] 读凭据失败 {key}: {e}");
                        store
                            .secret_issues
                            .insert(key.to_string(), SecretIssueKind::BackendError);
                        clean.insert(key.to_string(), Value::from(""));
                    }
                }
            } else if value.starts_with(ENCRYPTED_SECRET_PREFIX) {
                // Electron safeStorage 密文：本实现解不开，按「已丢失」处理（不删原值）
                store.secret_migration_pending = true;
                store
                    .secret_issues
                    .insert(key.to_string(), SecretIssueKind::ElectronCiphertext);
                clean.insert(key.to_string(), Value::from(""));
            }
            // 明文（safeStorage 不可用时的老形态）原样留在内存里，下次落盘自动搬进凭据管理器
        }

        let mut data = default_settings_map();
        // D-6（WP-3A）：首启口径只压在**全新安装**的出厂值上；已有文件（哪怕缺键）不受影响
        if fresh {
            for (k, v) in first_run_overrides() {
                data.insert(k, v);
            }
        }
        for (k, v) in clean {
            data.insert(k, v);
        }
        // r15 U3：读盘遗留的「不常驻 + 关窗最小化」（手改文件 / 回退旧构建再升级）同样纠正
        couple_tray_patch(&Map::new(), &mut data);
        data.insert("settingsVersion".to_string(), Value::from(migrated.version));
        store.data = data;
        // B4-18（D-14：R2 补充）：同版本的未知键也原样保留。本项目新增设置键不升版本，
        // 旧实现只在版本高于当前时保留——回退到旧构建后任何一次保存都删掉新版本加的键，
        // 再升级回来该项被重置。取迁移**之后**的数据：迁移改名 / 删除的旧键不会被写回来。
        store.future_unknown = if migrated.future {
            migrated.leftover
        } else {
            collect_unknown_settings(&migrated.data)
        };
        // IR-D-21：嵌套一层——`counterModes` 里新版本新增的计数器 id 同样保留
        store.counter_modes_unknown = collect_unknown_counter_modes(&migrated.data);

        // best-effort 回写：磁盘写不动时降级运行，而不是让应用起不来（P2-18）
        let needs_write = fresh || migrated.migrated || store.has_plaintext_secret();
        if needs_write && !store.load_failed {
            if let Err(e) = store.save() {
                store.initial_save_error = Some(e.to_string());
                store.initial_save_error_at = Some(now_ms);
                tracing::warn!("[settings] 首次回写失败，按内存运行：{e}");
            }
        }
        if store.load_failed {
            tracing::warn!("[settings] 读失败，按默认值运行且禁止落盘");
        }
        store
    }

    /// 坏档自动备份为 `.corrupt-<ts>` 并回退默认值（TS `readJsonObjectSafe` 语义）。
    fn read_json_object_safe(&mut self, fresh: bool, now_ms: i64) -> Map<String, Value> {
        if fresh {
            return Map::new();
        }
        // CR-31：按字节读 + 有损解码。GBK 记事本存过的文件以前在这里报 InvalidData，
        // 整个会话拒写设置（TS 是有损解码，属移植回归）。
        let read = match hm_data::fs::read_text_file_with_retry(&self.file) {
            Ok(read) => read,
            Err(e) => {
                self.load_failed = true;
                self.load_failed_at = Some(now_ms);
                tracing::warn!("[settings] 读 settings.json 失败：{e}");
                return Map::new();
            }
        };
        match serde_json::from_str::<Value>(&read.text) {
            Ok(Value::Object(m)) => {
                if read.lossy {
                    self.note_lossy_read(now_ms);
                }
                m
            }
            _ => {
                // CR-39：共享的 backup_corrupt——备份名与 TS 一致（`settings.json.corrupt-<ts>`，
                // 以前是 `settings.corrupt-<ts>`），且同一目标只留最新 5 份
                self.corrupt_at = Some(now_ms);
                match hm_data::fs::backup_corrupt(&self.file, &hm_data::clock::Clock::Fixed(now_ms))
                {
                    Some(backup) => {
                        self.corrupt_backup =
                            backup.file_name().map(|n| n.to_string_lossy().into_owned());
                    }
                    None => {
                        // 没有成功备份时内存是默认值、原文件仍在：后续 set() 必须拒写
                        tracing::warn!("[settings] 坏档备份失败");
                        self.load_failed = true;
                        self.load_failed_at = Some(now_ms);
                    }
                }
                Map::new()
            }
        }
    }

    /// 有损读入（非法 UTF-8）：原始字节复制留底，状态页记 `corrupt`；留底失败则本次拒写。
    fn note_lossy_read(&mut self, now_ms: i64) {
        self.corrupt_at = Some(now_ms);
        self.corrupt_detail = Some(hm_data::fs::INVALID_UTF8_DETAIL);
        match hm_data::fs::copy_corrupt(&self.file, &hm_data::clock::Clock::Fixed(now_ms)) {
            Some(backup) => {
                self.corrupt_backup = backup.file_name().map(|n| n.to_string_lossy().into_owned());
            }
            None => {
                tracing::warn!("[settings] 非 UTF-8 设置文件留底失败，本次会话拒写");
                self.load_failed = true;
                self.load_failed_at = Some(now_ms);
            }
        }
    }

    fn has_plaintext_secret(&self) -> bool {
        SECRET_KEYS.iter().any(|k| {
            self.data
                .get(*k)
                .and_then(Value::as_str)
                .is_some_and(|v| !v.is_empty())
                && !self
                    .persisted_secrets
                    .get(*k)
                    .is_some_and(|p| p.starts_with(KEYRING_SECRET_PREFIX))
        })
    }

    /// 当前设置的磁盘形状（含明文密钥）。
    #[must_use]
    pub fn raw(&self) -> &Map<String, Value> {
        &self.data
    }

    /// 转成业务类型。字段缺失 / 类型不符时回落 [`AppSettings::default`]（不应发生：
    /// `data` 是「默认值 + 净化过的磁盘值」）。
    #[must_use]
    pub fn typed(&self) -> AppSettings {
        serde_json::from_value(Value::Object(self.data.clone())).unwrap_or_else(|e| {
            tracing::error!("[settings] 内存设置无法转成 AppSettings：{e}");
            AppSettings::default()
        })
    }

    /// 读一个键（给托盘 / 热键这类只要一两个值的调用方）。
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.data.get(key)
    }

    /// 读 bool 键；缺失 / 类型不符按 false。
    #[must_use]
    pub fn flag(&self, key: &str) -> bool {
        self.data.get(key).and_then(Value::as_bool).unwrap_or(false)
    }

    /// U2（外审 review-41c644fd，用户裁定 §10）：首启引导第 4 步预览悬浮层期间**临时解锁**穿透，好让新用户
    /// 拖动 / 调整面板（新装出厂锁定，D-6）。
    ///
    /// 条件：落盘值是锁定、引导未完成（`onboardingDone` 假）、总开关与预览都开着、本会话没有显式写过锁定键。
    /// r15 R13 再加两条：预览是**本次运行里**打开的（盘上遗留的 `overlayPreview: true` 不算，重启即收回），且此后
    /// 没进过真实对局、眼下也不在对局中（[`Self::note_real_game`]）——用户关掉引导卡没点「不再显示」、从状态页开着
    /// 预览进了对局，悬浮层不会一直解锁。
    /// **只在读侧生效、从不写盘**：预览关掉、引导完成或「不再显示」、总开关关掉，同一次写入之后条件即不成立，
    /// 恢复原锁定态；应用退出 / 崩溃 / 强退时盘上始终是原来的 `clickThroughLocked: true`，不会留成解锁。
    /// 读穿透的各处（窗口穿透下发、穿透轮询、悬浮层阶段机开关、状态页、托盘勾选、下发渲染层的设置分片）
    /// 一律经 [`SettingsStore::click_through_locked`]，两种悬浮层引擎（TS / WASM）读的都是分片里的生效值。
    #[must_use]
    pub fn onboarding_preview_unlocked(&self) -> bool {
        self.flag("clickThroughLocked")
            && !self.preview_unlock_released
            && !self.flag("onboardingDone")
            && self.flag("overlayEnabled")
            && self.flag("overlayPreview")
            && self.preview_armed
            && !self.in_real_game
    }

    /// r15 R13：宿主报「真实对局进行中」的电平（引擎发布的 `in_game`），可每拍重复调。开局（假 → 真）收回首启预览的
    /// 临时解锁：本次预览作废，要再解锁得重新打开预览；对局中即使开预览也不解锁。
    ///
    /// 返回生效锁定态（[`Self::click_through_locked`]）是否因此变了——变了调用方要重建托盘勾选、重发设置分片
    /// （这里已递增修订号）；穿透轮询每拍读生效值，自己会跟上。
    pub fn note_real_game(&mut self, in_game: bool) -> bool {
        if self.in_real_game == in_game {
            return false;
        }
        let before = self.click_through_locked();
        self.in_real_game = in_game;
        if in_game {
            self.preview_armed = false;
        }
        let changed = before != self.click_through_locked();
        if changed {
            self.touch();
        }
        changed
    }

    /// 生效的穿透锁定态：落盘的 `clickThroughLocked` 叠首启预览的临时解锁（[`Self::onboarding_preview_unlocked`]）。
    #[must_use]
    pub fn click_through_locked(&self) -> bool {
        self.flag("clickThroughLocked") && !self.onboarding_preview_unlocked()
    }

    /// 读字符串键。
    #[must_use]
    pub fn text(&self, key: &str) -> &str {
        self.data.get(key).and_then(Value::as_str).unwrap_or("")
    }

    /// 文件存在但读失败：本次会话拒写。
    #[must_use]
    pub fn read_failed(&self) -> bool {
        self.load_failed
    }

    /// 构造期回写失败的原因；成功 / 未发生回写时 `None`（P2-18）。
    #[must_use]
    pub fn persist_error(&self) -> Option<&str> {
        self.initial_save_error.as_deref()
    }

    /// 盘上仍有 Electron safeStorage 密文（本实现解不开，需用户重填）。
    #[must_use]
    pub fn secret_migration_pending(&self) -> bool {
        self.secret_migration_pending
    }

    /// `key`（`SECRET_KEYS` 之一）当前的缺失原因（IR-D-06）；密钥本来就没填过（或已可用）
    /// 时缺省。用户经 [`SettingsStore::set`] 成功重填后清除。
    #[must_use]
    pub fn secret_issue(&self, key: &str) -> Option<SecretIssueKind> {
        self.secret_issues.get(key).copied()
    }

    /// 加载时 `settings.json` 是否不存在（全新安装）；已有文件时恒为 false（IR-D-05）。
    #[must_use]
    pub fn fresh(&self) -> bool {
        self.is_fresh
    }

    /// 密钥后端名（进诊断包）。
    #[must_use]
    pub fn secret_backend(&self) -> &'static str {
        self.secrets.backend()
    }

    /// 存档问题（TS `issues()`）。
    #[must_use]
    pub fn issues(&self) -> Vec<SettingsIssue> {
        let mut out = Vec::new();
        if self.corrupt_at.is_some() {
            out.push(SettingsIssue {
                kind: "corrupt",
                ts: self.corrupt_at.unwrap_or(0),
                detail: self.corrupt_detail.map(str::to_string),
                backup: self.corrupt_backup.clone(),
            });
        }
        if self.load_failed {
            out.push(SettingsIssue {
                kind: "read-error",
                ts: self.load_failed_at.unwrap_or(0),
                detail: Some(SETTINGS_LOAD_FAILED.to_string()),
                backup: None,
            });
        }
        if let Some(detail) = self.initial_save_error.clone() {
            out.push(SettingsIssue {
                kind: "persist-failed",
                ts: self.initial_save_error_at.unwrap_or(0),
                detail: Some(detail),
                backup: None,
            });
        }
        out
    }

    /// 同步写（TS `set`）：先把待写的几何补丁合并进去，失败回滚内存并返回 `Err`。
    ///
    /// 就地做 IO（启动期 / 测试用）。`Ctx` 里的设置一律走 [`crate::context::AppContext::write_settings`]：
    /// 锁内 [`SettingsStore::stage_set`]、锁外 [`SettingsWrite::run`]、回锁 [`SettingsStore::finish_write`]（C1-06）。
    ///
    /// # Errors
    ///
    /// 读失败会话拒写 / 凭据管理器或原子写失败（内存已回滚）。
    pub fn set(&mut self, patch: &Map<String, Value>) -> Result<(), SettingsError> {
        let done = self.stage_set(patch).run();
        self.finish_write(done, crate::logging::now_ms())
    }

    /// 锁内的那一半（C1-06）：补丁合进内存（含待写的几何合并结果），备好落盘作业。
    ///
    /// 不做 IO；作业交给 [`SettingsWrite::run`] 在 `Ctx` 锁外跑，结论再交回
    /// [`SettingsStore::finish_write`]（失败时按作业里记下的回滚点逐键回滚）。
    pub fn stage_set(&mut self, patch: &Map<String, Value>) -> SettingsWrite {
        let deferred_was_pending = self.deferred_pending;
        self.deferred_pending = false;
        let previous_dirty = self.dirty_secrets.clone();
        for key in SECRET_KEYS {
            if patch.contains_key(key) {
                self.dirty_secrets.insert(key.to_string(), ());
            }
        }
        // U2：临时解锁期间显式写锁定键 = 用户自己定了，此后按落盘值（写的是与落盘相同的 true 也算）
        if patch.contains_key("clickThroughLocked") && self.onboarding_preview_unlocked() {
            self.preview_unlock_released = true;
        }
        // r15 R13：本次运行里打开预览才算数（关掉即撤销；写失败回滚成关时条件里的 `overlayPreview` 自然不成立）
        if let Some(on) = patch.get("overlayPreview").and_then(Value::as_bool) {
            self.preview_armed = on;
        }
        let version = self.data.get("settingsVersion").cloned();
        let mut keys = Vec::with_capacity(patch.len());
        for (k, v) in patch {
            let before = self.data.insert(k.clone(), v.clone());
            keys.push((k.clone(), before, v.clone()));
        }
        if let Some(v) = version {
            self.data.insert("settingsVersion".to_string(), v);
        }
        self.touch();
        self.write_job(Some(SetRollback {
            keys,
            previous_dirty,
            deferred_was_pending,
        }))
    }

    /// 高频几何写入的合并入口（M6，TS `setDeferred`）：只改内存并置位待写。
    ///
    /// 真正的 400 ms 防抖定时器由调用方（`ipc::core`）起——丢掉最后一次面板位置无所谓，
    /// 卡住命令线程才是真问题。
    pub fn set_deferred(&mut self, patch: &Map<String, Value>) {
        if self.load_failed {
            return;
        }
        let version = self.data.get("settingsVersion").cloned();
        for (k, v) in patch {
            self.data.insert(k.clone(), v.clone());
        }
        if let Some(v) = version {
            self.data.insert("settingsVersion".to_string(), v);
        }
        self.touch();
        self.deferred_pending = true;
    }

    /// 有没有待写的合并结果。
    #[must_use]
    pub fn deferred_pending(&self) -> bool {
        self.deferred_pending
    }

    /// 退出 / 备份前把待写结果落盘；无待写时是空操作（TS `flush`）。失败只记账。
    ///
    /// B4-17：失败记下时刻（状态页不再显示 ts=0）、成功清掉错误（TS 异步合并写同口径）——
    /// 旧实现一次瞬时失败后「设置落盘失败」一直挂到下一次显式 `set`。
    ///
    /// 就地做 IO；`Ctx` 里的设置走 [`crate::context::AppContext::flush_settings`]（C1-06）。
    pub fn flush(&mut self) {
        self.flush_at(crate::logging::now_ms());
    }

    /// [`SettingsStore::flush`] 的可注入时刻版。
    pub fn flush_at(&mut self, now_ms: i64) {
        if let Some(job) = self.stage_flush() {
            let done = job.run();
            // 失败已在 finish_write 里记账（B4-17），这里没有别的可做
            let _ = self.finish_write(done, now_ms);
        }
    }

    /// 锁内的那一半（C1-06）：有待写的几何合并结果就备成落盘作业，没有返回 `None`。
    pub fn stage_flush(&mut self) -> Option<SettingsWrite> {
        if !self.deferred_pending {
            return None;
        }
        self.deferred_pending = false;
        Some(self.write_job(None))
    }

    /// 把此刻的内存形态抄进一份落盘作业（持锁时间只花在克隆上）。
    fn write_job(&self, rollback: Option<SetRollback>) -> SettingsWrite {
        SettingsWrite {
            file: self.file.clone(),
            secrets: Arc::clone(&self.secrets),
            data: self.data.clone(),
            future_unknown: self.future_unknown.clone(),
            counter_modes_unknown: self.counter_modes_unknown.clone(),
            persisted_secrets: self.persisted_secrets.clone(),
            dirty_secrets: self.dirty_secrets.clone(),
            synced_secrets: self.synced_secrets.clone(),
            load_failed: self.load_failed,
            rollback,
        }
    }

    /// 回锁记账（C1-06）：成功时记下密钥的磁盘形态、清掉这次写进去的脏标记与落盘错误；
    /// 失败时 `set` 作业逐键回滚内存（只回滚仍是本次写入值的键，作业在锁外期间别处改过的不动），
    /// `flush` 作业只记账（B4-17）。返回这次写的结论。
    ///
    /// # Errors
    ///
    /// 作业的落盘失败原样返回。
    pub fn finish_write(
        &mut self,
        done: SettingsWriteDone,
        now_ms: i64,
    ) -> Result<(), SettingsError> {
        let SettingsWriteDone {
            result,
            rollback,
            written_dirty,
            unsynced,
        } = done;
        // IR-D-20：后端被改写又没能补偿的密钥，下一次保存必须按内存值重写
        for key in &unsynced {
            self.synced_secrets.remove(key);
        }
        match result {
            Ok(written) => {
                self.commit_written(written, &written_dirty);
                self.initial_save_error = None;
                self.initial_save_error_at = None;
                Ok(())
            }
            Err(e) => {
                match rollback {
                    Some(rb) => {
                        for (k, before, written) in rb.keys {
                            if self.data.get(&k) != Some(&written) {
                                continue;
                            }
                            match before {
                                Some(v) => {
                                    self.data.insert(k, v);
                                }
                                None => {
                                    self.data.shift_remove(&k);
                                }
                            }
                        }
                        self.dirty_secrets = rb.previous_dirty;
                        if rb.deferred_was_pending {
                            self.deferred_pending = true;
                        }
                        self.touch();
                    }
                    None => {
                        self.initial_save_error = Some(e.to_string());
                        self.initial_save_error_at = Some(now_ms);
                        tracing::warn!("[settings] flush 失败：{e}");
                    }
                }
                Err(e)
            }
        }
    }

    /// 成功落盘后的密钥记账。
    fn commit_written(
        &mut self,
        (next_secrets, next_synced): WrittenSecrets,
        written_dirty: &BTreeMap<String, ()>,
    ) {
        for (k, v) in next_secrets {
            self.persisted_secrets.insert(k, v);
        }
        self.synced_secrets = next_synced;
        // IR-D-06：用户在这次落盘里主动改过这个密钥（哪怕改成空串主动清空）就清掉缺失提示——
        // 旧的「缺失」是相对旧值说的，用户已经给出新答案，不该继续挂着过时的告警。
        for k in written_dirty.keys() {
            self.secret_issues.remove(k);
        }
        self.dirty_secrets
            .retain(|k, _| !written_dirty.contains_key(k));
    }

    /// 就地落盘（启动期的机会主义回写用）：失败不回滚、不记账，由调用方处理。
    fn save(&mut self) -> Result<(), SettingsError> {
        let done = self.write_job(None).run();
        // IR-D-20：后端被改写又没能补偿的密钥，下一次保存按内存值重写
        for key in &done.unsynced {
            self.synced_secrets.remove(key);
        }
        let written = done.result?;
        self.commit_written(written, &done.written_dirty);
        Ok(())
    }

    /// 下发给渲染层的设置（密钥脱敏）。
    #[must_use]
    pub fn redacted(&self) -> Value {
        redact_settings(Value::Object(self.data.clone()))
    }

    /// 内存设置的修订号：内容每变一次（含写失败回滚）递增。
    #[must_use]
    pub fn revision(&self) -> u64 {
        self.revision
    }

    fn touch(&mut self) {
        self.revision = self.revision.wrapping_add(1);
    }

    /// `settings` 分片：`(revision, 脱敏副本)`，按 revision 记忆化（C1-08）。
    ///
    /// 旧实现每帧 [`SettingsStore::redacted`]（整份克隆 + 脱敏）再序列化取指纹，都在 `Ctx` 锁内；
    /// 现在设置没变时直接复用同一个 `Arc`，revision 就是分片版本号，JSON 由广播器按版本懒序列化。
    pub fn redacted_shard(&mut self) -> (u64, std::sync::Arc<Value>) {
        if let Some((rev, value)) = &self.redacted_memo {
            if *rev == self.revision {
                return (*rev, std::sync::Arc::clone(value));
            }
        }
        let mut value = self.redacted();
        // U2：分片里给生效值（两种悬浮层引擎都读 `settings.clickThroughLocked`）；条件只随设置写入变，
        // 每次写入都会递增 revision，记忆化照常成立
        if self.onboarding_preview_unlocked() {
            if let Some(obj) = value.as_object_mut() {
                obj.insert("clickThroughLocked".to_string(), Value::Bool(false));
            }
        }
        let value = std::sync::Arc::new(value);
        self.redacted_memo = Some((self.revision, std::sync::Arc::clone(&value)));
        (self.revision, value)
    }
}

/// `AppSettings::default()`（= TS `defaultSettings('en-US')` 的逐字对应）的 JSON 形态。
///
/// `lang` 由调用方按系统 locale 覆盖（TS 侧 `osLocale.startsWith('zh')`）。
#[must_use]
pub fn default_settings_map() -> Map<String, Value> {
    match serde_json::to_value(AppSettings::default()) {
        Ok(Value::Object(m)) => m,
        _ => Map::new(),
    }
}

/// 全新安装时压在出厂值之上的首启值（D-6，WP-3A）。
///
/// 出厂值（[`default_settings_map`]）是与 TS `defaultSettings()` 逐字对拍的冻结参照
/// （`tests/settings_compat.rs`），也是「读老文件缺键时回落的值」——改它等于连极老版本的
/// 用户一起改了现状（R2 不允许）。所以首启口径单独放在这里：只在 settings.json **不存在**时
/// 生效（[`SettingsStore::load`] 的 `fresh`），随首次回写落盘，此后就是普通的用户值。
#[must_use]
pub fn first_run_overrides() -> Map<String, Value> {
    let mut m = Map::new();
    // D-6：新用户首局不被面板挡住操作——锁定穿透；要看说明时按住 Alt 临时交互（D-12）
    m.insert("clickThroughLocked".to_string(), Value::Bool(true));
    // IR2-J-12：出厂不设任何全局热键。整层开关的 Alt+H 驻留托盘期间对全系统生效，会吞掉 Office
    // 功能区键提示 / 浏览器与编辑器的同名快捷键；老用户（文件已存在，含缺键的老文件）照旧回落 Alt+H，
    // 不做迁移清空（用户裁决：只影响新装）
    m.insert("hotkeyToggleOverlay".to_string(), Value::from(""));
    m
}

/// 系统 locale → 默认语言（TS `defaultSettings(osLocale)` 的第一行）。
#[must_use]
pub fn default_lang_for_locale(os_locale: &str) -> &'static str {
    if os_locale.to_ascii_lowercase().starts_with("zh") {
        "zh-CN"
    } else {
        "en-US"
    }
}

#[cfg(test)]
mod tests {
    use super::setting_num_value;

    /// 整值写成整数：否则 `AppSettings` 的三个 `i64` 字段反序列化会整份失败。
    #[test]
    fn integral_nums_persist_as_integers() {
        assert_eq!(setting_num_value(4.0), serde_json::json!(4));
        assert_eq!(setting_num_value(9666.0), serde_json::json!(9666));
        assert_eq!(setting_num_value(0.0), serde_json::json!(0));
        assert_eq!(setting_num_value(-1.0), serde_json::json!(-1));
        // 小数原样保留
        assert_eq!(setting_num_value(0.94), serde_json::json!(0.94));
        assert!(setting_num_value(4.0).is_i64());
        assert!(setting_num_value(0.94).is_f64());
    }

    /// A10 白名单：凭据只有一个构造点（安全不变量，按整个 crate 扫描、不写死文件名；§3.1 建议日后挪 xtask / clippy `disallowed-methods`）。
    /// IR2-J-17：`keyring::Entry` 在 hm-app 里只有一个构造点（`integrations::secrets::KeyringStore`），
    /// 设置那一侧委托过去；两侧服务名同源。（原「Target Name 注释写对形态」的注释文本锁 A10 已删。）
    #[test]
    fn keyring_entries_are_built_in_one_place() {
        fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
            for entry in std::fs::read_dir(dir).expect("读 src").flatten() {
                let path = entry.path();
                if path.is_dir() {
                    walk(&path, out);
                } else if path.extension().is_some_and(|x| x == "rs") {
                    out.push(path);
                }
            }
        }
        let mut files = Vec::new();
        walk(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
            &mut files,
        );
        let needle = concat!("keyring::Entry", "::new(");
        let hits: Vec<String> = files
            .iter()
            .filter_map(|p| {
                let n = std::fs::read_to_string(p)
                    .expect("读源文件")
                    .matches(needle)
                    .count();
                (n > 0).then(|| format!("{}×{n}", p.display()))
            })
            .collect();
        assert_eq!(hits.len(), 1, "keyring::Entry 的构造点：{hits:?}");
        assert!(hits[0].contains("secrets.rs×1"), "{hits:?}");
        assert_eq!(
            crate::paths::PRODUCT_NAME,
            crate::integrations::secrets::KEYRING_SERVICE,
            "两侧服务名同源"
        );
    }

    /// IR2-J-05：独立面板几何的物理左上角（`px` / `py`）随逻辑四项一起留下（整像素）；只给一半、
    /// 非数值时丢掉这两项、逻辑四项照留（旧形状 = 旧路径）；逻辑四项不全时整项作废（与旧口径同）。
    #[test]
    fn panel_bounds_keep_the_physical_anchor() {
        let patch = super::sanitize_settings_patch(&serde_json::json!({
            "extraWinDeckBounds": { "x": 1333.3333, "y": 66.0, "w": 300.0, "h": 600.0, "px": 2000.0, "py": 99.4 },
            "extraWinOppBounds": { "x": 10.0, "y": 20.0, "w": 300.0, "h": 600.0, "px": 15.0 },
            "extraWinBgBounds": { "x": 10.0, "y": 20.0, "w": 300.0, "h": 600.0, "px": "a", "py": 1.0 },
            "extraWinArenaBounds": { "x": 10.0, "px": 5.0, "py": 5.0 },
        }));
        assert_eq!(
            patch["extraWinDeckBounds"],
            serde_json::json!({ "x": 1333.3333, "y": 66, "w": 300, "h": 600, "px": 2000, "py": 99 })
        );
        assert!(patch["extraWinDeckBounds"]["px"].is_i64());
        assert_eq!(
            patch["extraWinOppBounds"],
            serde_json::json!({ "x": 10, "y": 20, "w": 300, "h": 600 }),
            "只有一半物理坐标：按旧形状"
        );
        assert_eq!(
            patch["extraWinBgBounds"],
            serde_json::json!({ "x": 10, "y": 20, "w": 300, "h": 600 })
        );
        assert!(
            patch.get("extraWinArenaBounds").is_none(),
            "逻辑四项不全：整项作废"
        );
    }

    /// 几何四项（PosPx / PosRatio / Size / Bounds）的分量同样不许落成 `12.0`。
    ///
    /// settings.json 要与 TS 版逐字节兼容（规格 §0.1 第 3 条）：TS 的
    /// `JSON.stringify(12)` 出 `12`，而 `Value::from(12.0_f64)` 出 `12.0`。
    #[test]
    fn geometry_components_persist_as_integers() {
        let patch = super::sanitize_settings_patch(&serde_json::json!({
            "overlayPosDeck": { "x": 12.0, "y": 340.0 },
            "overlaySizeDeck": { "w": 1280.0, "h": 800.0 },
            "extraWinDeckBounds": { "x": 1.0, "y": 2.0, "w": 300.0, "h": 400.0 },
            "overlayPosStreamerMask": { "x": -1.0, "y": -1.0 },
        }));
        let text =
            serde_json::to_string(&serde_json::Value::Object(patch.clone())).expect("序列化");
        assert!(!text.contains(".0"), "几何分量不许出现浮点尾巴：{text}");
        assert!(patch["overlayPosDeck"]["x"].is_i64(), "{patch:?}");
        assert!(patch["overlaySizeDeck"]["w"].is_i64(), "{patch:?}");
        assert!(patch["extraWinDeckBounds"]["h"].is_i64(), "{patch:?}");
        assert_eq!(
            patch["overlayPosStreamerMask"]["x"],
            serde_json::json!(-1),
            "哨兵也是整数"
        );
        // 真·小数（比例位置）原样保留
        let ratio = super::sanitize_ratio_pos(&serde_json::json!({ "x": 0.25, "y": 0.5 }))
            .expect("合法比例");
        assert_eq!(ratio["x"], serde_json::json!(0.25));
        assert_eq!(ratio["y"], serde_json::json!(0.5));
        // 0 / 1 两端落成整数
        let edge =
            super::sanitize_ratio_pos(&serde_json::json!({ "x": 0.0, "y": 1.0 })).expect("合法");
        assert_eq!(edge["x"], serde_json::json!(0));
        assert_eq!(edge["y"], serde_json::json!(1));
    }

    /// WP-3A（D-7）：像素位置上的 `anchor`（锚边 + 比例）合法才保留，非法只丢它不丢整项。
    #[test]
    fn pixel_pos_keeps_a_valid_anchor_and_drops_a_bad_one() {
        let clean = super::sanitize_settings_patch(&serde_json::json!({
            "overlayPosDeck": { "x": 1612.0, "y": 110, "anchor": { "h": "right", "x": 0.01458, "y": 0.10185 } },
            "overlayPosOpp": { "x": 28, "y": 110, "anchor": { "h": "left", "x": 1.5, "y": 0.1 } },
            "overlayPosMulligan": { "x": 300, "y": 40, "anchor": { "h": "center", "x": -0.25, "y": 0.0 } },
            "overlayPosBg": { "x": 28, "y": 110, "anchor": { "h": "top", "x": 0.1, "y": 0.1 } },
            "overlayPosArena": { "x": 5, "y": 6, "anchor": "right" },
            "overlayPosOppHandMarkers": { "x": 5, "y": 6, "anchor": { "h": "center", "x": 3, "y": 0 } },
        }));
        assert_eq!(
            clean["overlayPosDeck"],
            serde_json::json!({ "x": 1612, "y": 110, "anchor": { "h": "right", "x": 0.01458, "y": 0.10185 } })
        );
        // 越界 / 未知锚边 / 形状不对：丢 anchor，像素位置原样保留（旧构建与迁移都靠它）
        for key in [
            "overlayPosOpp",
            "overlayPosBg",
            "overlayPosArena",
            "overlayPosOppHandMarkers",
        ] {
            assert!(
                clean[key].get("anchor").is_none(),
                "{key} 的非法 anchor 没被丢掉"
            );
            assert!(clean[key]["x"].is_i64(), "{key} 的像素位置丢了");
        }
        // center 允许负偏移；整值落成整数
        assert_eq!(
            clean["overlayPosMulligan"]["anchor"],
            serde_json::json!({ "h": "center", "x": -0.25, "y": 0 })
        );
        assert!(clean["overlayPosMulligan"]["anchor"]["y"].is_i64());
        // 没有 anchor 的旧形状照旧通过（R2：读老文件）
        let legacy = super::sanitize_stored_settings(&serde_json::json!({
            "overlayPosDeck": { "x": 900, "y": 120 },
        }));
        assert_eq!(
            legacy["overlayPosDeck"],
            serde_json::json!({ "x": 900, "y": 120 })
        );
    }

    /// WP-3A（D-7）：带锚点的位置经 IPC 写入 → 落盘 → 重启读回，`typed()` 拿得到同一个锚点；
    /// 老文件（只有像素）读回 `anchor: None`，落盘体不凭空多出 `anchor`。
    #[test]
    fn anchored_pos_survives_restart_and_legacy_pos_stays_pixel_only() {
        use hm_core::types::{OverlayAnchor, OverlayAnchorEdge};
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("settings.json");
        std::fs::write(
            &file,
            serde_json::to_string(&serde_json::json!({
                "settingsVersion": super::CURRENT_SETTINGS_VERSION,
                "overlayPosDeck": { "x": 1500, "y": 200 },
                "overlayPosOpp": { "x": 40, "y": 90 },
            }))
            .expect("序列化"),
        )
        .expect("写夹具");
        let load = || {
            super::SettingsStore::load(
                file.clone(),
                Box::new(super::FileSecretStore::new(dir.path())),
                0,
            )
        };
        let mut store = load();
        let typed = store.typed();
        assert_eq!(
            (typed.overlay_pos_deck.x, typed.overlay_pos_deck.y),
            (1500.0, 200.0)
        );
        assert_eq!(
            typed.overlay_pos_deck.anchor, None,
            "老文件只有像素：读回不带锚点"
        );
        let patch = super::sanitize_settings_patch(&serde_json::json!({
            "overlayPosDeck": { "x": 1500, "y": 200, "anchor": { "h": "right", "x": 0.0729, "y": 0.18519 } },
        }));
        store.set(&patch).expect("写盘");
        let again = load();
        let typed = again.typed();
        assert_eq!(
            typed.overlay_pos_deck.anchor,
            Some(OverlayAnchor {
                h: OverlayAnchorEdge::Right,
                x: 0.0729,
                y: 0.18519,
            })
        );
        assert_eq!(
            (typed.overlay_pos_deck.x, typed.overlay_pos_deck.y),
            (1500.0, 200.0)
        );
        let on_disk: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&file).expect("读回"))
                .expect("合法 JSON");
        assert!(
            on_disk["overlayPosOpp"].get("anchor").is_none(),
            "没迁移的键不凭空多出 anchor"
        );
        assert_eq!(
            on_disk["overlayPosOpp"],
            serde_json::json!({ "x": 40, "y": 90 })
        );
    }

    /// 经 IPC 写进去的整数设置必须能被 `typed()` 读回来（引擎的追踪器靠它）。
    #[test]
    fn patched_integer_settings_survive_typed() {
        let dir = tempfile::tempdir().expect("临时目录");
        let mut store = super::SettingsStore::load(
            dir.path().join("settings.json"),
            Box::new(super::FileSecretStore::new(dir.path())),
            0,
        );
        let patch = super::sanitize_settings_patch(&serde_json::json!({
            "onboardingStep": 4,
            "httpOverlayPort": 9700,
            "overlayOpacity": 0.8,
        }));
        assert_eq!(patch["onboardingStep"], serde_json::json!(4));
        store.set(&patch).expect("写盘");
        let typed = store.typed();
        assert_eq!(typed.onboarding_step, 4);
        assert_eq!(typed.http_overlay_port, 9700);
        assert!((typed.overlay_opacity - 0.8).abs() < 1e-9);
        // 落盘字节也不能出现 `4.0`
        let text = std::fs::read_to_string(dir.path().join("settings.json")).expect("读回");
        assert!(text.contains("\"onboardingStep\": 4"), "{text}");
    }

    use super::{
        auto_launch_login_settings, auto_launch_needs_write, clamp_setting_num,
        collect_unknown_settings, counter_modes_setting_value, couple_tray_patch,
        default_settings_map, hs_path_shape_valid, migrate_stored_settings, normalize_lang,
        overlay_setting_key_writable, read_settings_version, redact_settings,
        restrict_settings_patch_to_overlay_keys, sanitize_hs_path, sanitize_ratio_pos,
        sanitize_settings_patch, sanitize_stored_settings, settings_patch_is_geometry_only,
        win32_normalize, FileSecretStore, LoginItemSettings, SecretIssueKind, SettingsStore,
        CURRENT_SETTINGS_VERSION, SECRET_PLACEHOLDER, SETTING_SCHEMA,
    };
    use serde_json::{json, Map, Value};

    fn patch(v: Value) -> Map<String, Value> {
        sanitize_settings_patch(&v)
    }

    /// IR2-C-02：旧热键捕获按 Electron 语法写下的 `…+Return`，global-hotkey 不认；写入与读盘都迁移成
    /// `…+Enter`，其余热键串原样保留。
    #[test]
    fn hotkey_return_is_migrated_to_enter() {
        let p = patch(json!({
            "hotkeyToggleOverlay": "Ctrl+Return",
            "hotkeyNextDeck": "Alt+H",
            "hotkeyToggleLock": "",
        }));
        assert_eq!(p.get("hotkeyToggleOverlay"), Some(&json!("Ctrl+Enter")));
        assert_eq!(p.get("hotkeyNextDeck"), Some(&json!("Alt+H")));
        assert_eq!(p.get("hotkeyToggleLock"), Some(&json!("")));
        let stored = sanitize_stored_settings(&json!({ "hotkeyPanelDeck": "Shift+Return" }));
        assert_eq!(stored.get("hotkeyPanelDeck"), Some(&json!("Shift+Enter")));
    }

    #[test]
    fn schema_covers_every_appsettings_key() {
        let defaults = default_settings_map();
        for key in defaults.keys() {
            assert!(
                super::setting_kind(key).is_some(),
                "AppSettings 的 {key} 没在 SETTING_SCHEMA 登记"
            );
        }
        for (key, _) in SETTING_SCHEMA {
            assert!(
                defaults.contains_key(*key),
                "SETTING_SCHEMA 的 {key} 在 AppSettings 里不存在"
            );
        }
        assert_eq!(SETTING_SCHEMA.len(), defaults.len());
    }

    /// 2026-09-15 裁决 U1：出厂默认必须就是普通模式那套模块开关（`defaultSettings` 与
    /// `uiModeShowPatch('normal')` 逐键一致）。TS 侧载体随 `archive/electron-ts:src/main/settings.ts` 归档
    /// （2026-09-22），改由这里锁：`show*` 键在 `NORMAL_MODULE_OFF` 里的默认 false，其余默认 true。
    ///
    /// 模块开关表（`UI_MODE_SHOW_KEYS` / `NORMAL_MODULE_OFF`）在渲染层 `src/shared/uiMode.ts`，此前这条
    /// 用例直接读那份 TS 源码逐键比对；r7-wasm0a 起 Rust 测试不再读 TS 源（WASM 重写批 0，Rust 为唯一真源）：
    /// 出厂 `show*` 值经对拍向量 `defaultShowSettings`（`tests/ts_contract.rs` 生成到
    /// `src/shared/contract/vectors.ts`）交给 `src/test/contractVectors.test.ts` 逐键比对。这里只锁 Rust 侧：
    /// 出厂 `uiMode` 是 normal，`show*` 模块开关都是布尔且扫描面非空（向量取的就是这些键）。
    #[test]
    fn defaults_are_normal_ui_mode_with_boolean_show_keys() {
        let defaults = default_settings_map();
        assert_eq!(defaults.get("uiMode"), Some(&json!("normal")));
        let show: Vec<(&String, &Value)> = defaults
            .iter()
            .filter(|(key, _)| key.starts_with("show"))
            .collect();
        // 扫描面非空才算数（零匹配会静默全绿）
        assert!(show.len() >= 10, "show* 模块开关扫描面塌了：{show:?}");
        for (key, value) in show {
            assert!(
                value.is_boolean(),
                "AppSettings::default().{key} 不是布尔：{value}"
            );
        }
    }

    #[test]
    fn unknown_and_mistyped_keys_are_dropped() {
        let p = patch(json!({
            "nope": 1,
            "overlayEnabled": "yes",
            "overlayOpacity": "0.5",
            "lang": "fr-FR",
        }));
        assert!(p.is_empty(), "非法值一个都不该留下：{p:?}");
    }

    #[test]
    fn numbers_are_clamped_not_rejected() {
        // 整值落成整数（TS `JSON.stringify(1)` 出 `1`）；见 `setting_num_value`
        assert_eq!(
            patch(json!({"overlayOpacity": 9}))["overlayOpacity"],
            json!(1)
        );
        assert_eq!(
            patch(json!({"overlayOpacity": 0}))["overlayOpacity"],
            json!(0.4)
        );
        // 整数键先 clamp 再取整
        assert_eq!(
            patch(json!({"httpOverlayPort": 80.6}))["httpOverlayPort"],
            json!(1024)
        );
        assert_eq!(
            patch(json!({"onboardingStep": 3.4}))["onboardingStep"],
            json!(3)
        );
        // 非有限数整体丢弃
        assert!(clamp_setting_num("overlayScale", &json!("x")).is_none());
        assert!(patch(json!({"overlayScale": null})).is_empty());
    }

    #[test]
    fn positions_and_bounds_keep_only_expected_fields() {
        let p = patch(json!({"overlayPosDeck": {"x": 5, "y": 6, "evil": 7}}));
        assert_eq!(p["overlayPosDeck"], json!({"x": 5, "y": 6}));
        let b = patch(json!({"extraWinBgBounds": {"x":1,"y":2,"w":3,"h":4}}));
        assert_eq!(b["extraWinBgBounds"], json!({"x":1,"y":2,"w":3,"h":4}));
        // 缺一个字段就整体丢弃
        assert!(patch(json!({"extraWinBgBounds": {"x":1,"y":2,"w":3}})).is_empty());
    }

    #[test]
    fn ratio_pos_rejects_pixel_coords() {
        assert_eq!(
            sanitize_ratio_pos(&json!({"x":0.5,"y":0.25})),
            Some(json!({"x":0.5,"y":0.25}))
        );
        assert_eq!(
            sanitize_ratio_pos(&json!({"x":-1,"y":-1})),
            Some(json!({"x":-1,"y":-1}))
        );
        assert!(
            sanitize_ratio_pos(&json!({"x":-1,"y":0.5})).is_none(),
            "单边哨兵不收"
        );
        assert!(
            sanitize_ratio_pos(&json!({"x":300,"y":200})).is_none(),
            "像素坐标不收"
        );
    }

    #[test]
    fn hs_path_shape_and_normalize() {
        assert!(hs_path_shape_valid(""));
        assert!(hs_path_shape_valid("C:\\Games\\Hearthstone"));
        assert!(hs_path_shape_valid("d:/Hearthstone"));
        assert!(!hs_path_shape_valid("\\\\server\\share"), "UNC 拒绝");
        assert!(!hs_path_shape_valid("C:foo"), "drive-relative 拒绝");
        assert!(!hs_path_shape_valid("/usr/share"), "POSIX 绝对路径拒绝");

        assert_eq!(win32_normalize("C:/Games//HS/./"), "C:\\Games\\HS");
        assert_eq!(win32_normalize("C:\\a\\b\\..\\c"), "C:\\a\\c");
        assert_eq!(
            sanitize_hs_path(&json!("  D:/Program Files/Hearthstone  ")),
            Some(json!("D:\\Program Files\\Hearthstone"))
        );
        assert_eq!(sanitize_hs_path(&json!("   ")), Some(json!("")));
        assert!(sanitize_hs_path(&json!("\\\\srv\\hs")).is_none());
        assert!(sanitize_hs_path(&json!(1)).is_none());
    }

    #[test]
    fn color_enum_path_json_kinds() {
        assert_eq!(
            patch(json!({"skinAccent":" #3B8DE0 "}))["skinAccent"],
            json!("#3b8de0")
        );
        assert!(patch(json!({"skinAccent":"url(x)"})).is_empty());
        assert!(patch(json!({"skinAccent":"#12345"})).is_empty());
        assert_eq!(patch(json!({"uiMode":"expert"}))["uiMode"], json!("expert"));
        assert!(patch(json!({"uiMode":"all"})).is_empty());
        assert_eq!(
            patch(json!({"skinBgImage":"asset:wood.png"}))["skinBgImage"],
            json!("asset:wood.png")
        );
        assert!(patch(json!({"skinBgImage":"asset:../evil.png"})).is_empty());
        assert!(
            patch(json!({"skinBgImage":"file:///home/me/pic.png"})).is_empty(),
            "必须在 skins 目录下"
        );
        assert_eq!(
            patch(json!({"skinBgImage":"file:///c:/u/skins/current/a.png"}))["skinBgImage"],
            json!("file:///c:/u/skins/current/a.png")
        );
        assert!(patch(json!({"skinBgImage":"file:///c:/skins/../..%2fetc/x.png"})).is_empty());
        // C3-15 / R2：Rust 版此前「选底图」在 Windows 上写出的 `file://C:/…`（盘符被当主机名）
        // 读回时升级成 `file:///C:/…`，不再因「不以 / 开头」被当 UNC 丢掉（重启后底图消失）
        assert_eq!(
            patch(json!({"skinBgImage":"file://C:/u/skins/current/a.png"}))["skinBgImage"],
            json!("file:///C:/u/skins/current/a.png")
        );
        let stored = sanitize_stored_settings(&json!({
            "skinBgImage": "file://C:/Users/%E8%93%9D/skins/current/bg-1.png"
        }));
        assert_eq!(
            stored["skinBgImage"],
            json!("file:///C:/Users/%E8%93%9D/skins/current/bg-1.png")
        );
        // 真正的 UNC 仍拒
        assert!(patch(json!({"skinBgImage":"file://host/skins/current/a.png"})).is_empty());
        assert!(patch(json!({"skinBgImage":"file:////host/skins/current/a.png"})).is_empty());
        assert_eq!(
            patch(json!({"skinAdvancedJson":"  "}))["skinAdvancedJson"],
            json!("{}")
        );
        assert!(
            patch(json!({"skinAdvancedJson":"[1]"})).is_empty(),
            "顶层必须是对象"
        );
        assert!(patch(json!({"skinAdvancedJson":"{"})).is_empty());
    }

    #[test]
    fn counter_modes_defaults_then_overrides() {
        let out = counter_modes_setting_value(&json!({})).expect("对象");
        let obj = out.as_object().expect("对象");
        assert!(!obj.is_empty());
        let first = obj.keys().next().expect("至少一项").clone();
        assert_eq!(obj[&first], json!({"mine":"auto","opp":"auto"}));
        let over = counter_modes_setting_value(&json!({ &first: {"mine":"always","opp":"bogus"} }))
            .expect("对象");
        assert_eq!(over[&first], json!({"mine":"always","opp":"auto"}));
        assert!(counter_modes_setting_value(&json!([])).is_none());
    }

    #[test]
    fn secret_placeholder_is_dropped_on_ipc_but_kept_on_disk_read() {
        assert!(patch(json!({ "obsPassword": SECRET_PLACEHOLDER })).is_empty());
        assert_eq!(
            patch(json!({"obsPassword":"real"}))["obsPassword"],
            json!("real")
        );
        // 磁盘路径不套占位符语义，且接受 settingsVersion
        let stored = sanitize_stored_settings(&json!({
            "obsPassword": SECRET_PLACEHOLDER, "settingsVersion": 3
        }));
        assert_eq!(stored["obsPassword"], json!(SECRET_PLACEHOLDER));
        assert_eq!(stored["settingsVersion"], json!(3));
        // IPC 补丁不得改写迁移水位
        assert!(patch(json!({"settingsVersion": 99})).is_empty());
    }

    /// E1-10：设置用的密钥文件回落（`FileSecretStore`）写出来必须是 0600。旧实现走设置的原子写
    /// （`File::create`，0666 去掉 umask，本机得 0664），把 0600 的 secrets.json 整个替换掉。
    #[cfg(unix)]
    #[test]
    fn settings_secret_file_is_owner_only() {
        use super::SecretStore as _;
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir().expect("临时目录");
        let store = FileSecretStore::new(dir.path());
        store.set("obsPassword", "pw").expect("写");
        let mode = std::fs::metadata(dir.path().join("secrets.json"))
            .expect("stat")
            .permissions()
            .mode();
        assert_eq!(
            mode & 0o777,
            0o600,
            "secrets.json 必须是 0600，实得 {:o}",
            mode & 0o777
        );
        assert_eq!(
            store.get("obsPassword").expect("get").as_deref(),
            Some("pw")
        );
    }

    /// E1-10：设置与集成（覆盖页 token）两套门面读改写的是同一个 secrets.json：
    /// 共用一套文件实现与进程内互斥，并发写各自的键互不覆盖。
    #[test]
    fn settings_and_integration_secret_facades_do_not_clobber_each_other() {
        use super::SecretStore as _;
        use crate::integrations::secrets::{FileStore, SecretStore as _};
        let dir = tempfile::tempdir().expect("临时目录");
        let path = dir.path().to_path_buf();
        let barrier = std::sync::Arc::new(std::sync::Barrier::new(2));
        let a = {
            let (path, barrier) = (path.clone(), std::sync::Arc::clone(&barrier));
            std::thread::spawn(move || {
                let store = FileSecretStore::new(&path);
                barrier.wait();
                for i in 0..40 {
                    store.set(&format!("s{i}"), "x").expect("settings 写");
                }
            })
        };
        let b = {
            let (path, barrier) = (path.clone(), std::sync::Arc::clone(&barrier));
            std::thread::spawn(move || {
                let store = FileStore::in_dir(&path);
                barrier.wait();
                for i in 0..40 {
                    store.set(&format!("i{i}"), "y").expect("integrations 写");
                }
            })
        };
        a.join().expect("线程 a");
        b.join().expect("线程 b");
        let store = FileSecretStore::new(&path);
        for i in 0..40 {
            assert_eq!(
                store.get(&format!("s{i}")).unwrap().as_deref(),
                Some("x"),
                "s{i} 丢了"
            );
            assert_eq!(
                store.get(&format!("i{i}")).unwrap().as_deref(),
                Some("y"),
                "i{i} 丢了"
            );
        }
    }

    /// E1-09：代理地址里的账号密码不生效（hm-data 的代理规则会丢掉 userinfo，认证代理回 407），
    /// 却明文落盘。写入与读盘都剥掉 userinfo；设置页提示「不支持带账号的代理」。
    #[test]
    fn proxy_url_userinfo_is_stripped_on_write_and_load() {
        assert_eq!(
            patch(json!({"proxyUrl": "http://user:pass@proxy:8080"}))["proxyUrl"],
            json!("http://proxy:8080")
        );
        assert_eq!(
            patch(json!({"proxyUrl": "user:p%40ss@proxy:8080/"}))["proxyUrl"],
            json!("proxy:8080/")
        );
        assert_eq!(
            patch(json!({"proxyUrl": "socks5://10.0.0.1:1080"}))["proxyUrl"],
            json!("socks5://10.0.0.1:1080")
        );
        let stored = sanitize_stored_settings(&json!({"proxyUrl": "https://a:b@p.lan:3128"}));
        assert_eq!(stored["proxyUrl"], json!("https://p.lan:3128"));
    }

    /// IR-D-18：明文密码里含 `#`、`?`、`/` 时，写入剥离与诊断包打码同样生效。旧实现按第一个
    /// `/?#` 截 authority、找不到 `@`，三种输入都原样通过（密码明文落盘、下发、带进诊断包）。
    #[test]
    fn url_userinfo_with_delimiters_in_password_is_stripped_and_masked() {
        for (input, stripped, masked) in [
            ("http://bob:p#ss@h:1", "http://h:1", "http://***@h:1"),
            ("http://bob:p?ss@h:1", "http://h:1", "http://***@h:1"),
            ("http://bob:pa/ss@h:1", "http://h:1", "http://***@h:1"),
        ] {
            assert_eq!(super::strip_url_userinfo(input), stripped, "{input}");
            assert_eq!(super::mask_url_userinfo(input), masked, "{input}");
            assert_eq!(
                patch(json!({ "proxyUrl": input }))["proxyUrl"],
                json!(stripped)
            );
            let diag = super::redact_settings_for_diagnostics(json!({ "obsUrl": input }));
            assert_eq!(diag["obsUrl"], json!(masked), "{input}");
        }
        // 端口后面是路径：`@` 在路径 / 查询里，不是 userinfo
        for keep in ["http://proxy.lan:8080/path?a=b@c", "socks5://10.0.0.1:1080"] {
            assert_eq!(super::strip_url_userinfo(keep), keep);
            assert_eq!(super::mask_url_userinfo(keep), keep);
        }
    }

    /// IR-D-18-r1：r5 两级判据漏掉的三种形态（纯数字密码、`@` 在 `/?#` 之前、只有 / 空用户名），
    /// 写入剥离、`patch()` 落盘值与诊断包打码同样生效；E1-09 的保留用例不变。
    #[test]
    fn url_userinfo_forms_missed_by_the_two_level_rule_are_stripped_and_masked() {
        for (input, stripped, masked) in [
            ("http://bob:1234/x@h:1", "http://h:1", "http://***@h:1"),
            ("http://bob:p@ss#x@h:1", "http://h:1", "http://***@h:1"),
            ("http://tok#en@h:1", "http://h:1", "http://***@h:1"),
            ("http://:p#ss@h:1", "http://h:1", "http://***@h:1"),
            ("bob:p@ss#x@proxy:8080", "proxy:8080", "***@proxy:8080"),
            // userinfo 之后的查询里还有 `@`：旧口径取最后一个 `@`，把代理主机剥成 `b`
            (
                "http://bob:p/ss@h:1/p?q=a@b",
                "http://h:1/p?q=a@b",
                "http://***@h:1/p?q=a@b",
            ),
        ] {
            assert_eq!(super::strip_url_userinfo(input), stripped, "{input}");
            assert_eq!(super::mask_url_userinfo(input), masked, "{input}");
            assert_eq!(
                patch(json!({ "proxyUrl": input }))["proxyUrl"],
                json!(stripped),
                "{input}"
            );
            let diag = super::redact_settings_for_diagnostics(json!({ "obsUrl": input }));
            assert_eq!(diag["obsUrl"], json!(masked), "{input}");
        }
        // authority 里已是完整的 host:port：只剥 authority 里的 userinfo
        assert_eq!(
            super::strip_url_userinfo("http://u:pw@host:8080/a@b:1"),
            "http://host:8080/a@b:1"
        );
        // 保留用例；`bob:1234/x@h`（最后一个 `@` 之后不带端口）与 E1-09 保留用例逐字节同形，判不出
        for keep in [
            "http://proxy.lan:8080/path?a=b@c",
            "https://host/p@th",
            "ws://[::1]:4455/x@y",
            "http://bob:1234/x@h",
        ] {
            assert_eq!(super::strip_url_userinfo(keep), keep);
            assert_eq!(super::mask_url_userinfo(keep), keep);
        }
    }

    /// IR-G1c-09：JSON 文本键的上限按 UTF-8 字节计（渲染层 `snapshotFitsLimit` 同口径）。
    /// `'中'.repeat(6000)` 的快照 UTF-16 只有 6008 个码元、UTF-8 却有 18008 字节：超限，丢这一个键。
    #[test]
    fn json_setting_limit_counts_utf8_bytes() {
        let snapshot = |n: usize| json!({ "k": "中".repeat(n) }).to_string();
        let small = snapshot(5_458); // 8 + 3×5458 = 16382 字节
        assert!(small.len() <= 16 * 1024);
        assert_eq!(
            patch(json!({ "prevSettingsSnapshot": small.clone(), "showGrave": false }))
                ["prevSettingsSnapshot"],
            json!(small)
        );
        let big = snapshot(6_000);
        assert!(big.chars().count() < 16 * 1024 && big.len() > 16 * 1024);
        let out = patch(json!({ "prevSettingsSnapshot": big, "showGrave": false }));
        assert!(
            !out.contains_key("prevSettingsSnapshot"),
            "超限只丢这一个键"
        );
        assert_eq!(out["showGrave"], json!(false), "补丁其余照写");
    }

    /// E1-09：诊断包里的设置对 `proxyUrl` / `obsUrl` 的 userinfo 打码。
    /// 广播给渲染层的那份（[`redact_settings`]）不动：设置页会把收到的值原样写回。
    #[test]
    fn diagnostic_settings_mask_url_userinfo() {
        let out = super::redact_settings_for_diagnostics(json!({
            "proxyUrl": "http://proxy:8080",
            "obsUrl": "ws://bob:pw@127.0.0.1:4455",
            "obsPassword": "hunter2"
        }));
        assert_eq!(out["obsUrl"], json!("ws://***@127.0.0.1:4455"));
        assert_eq!(out["proxyUrl"], json!("http://proxy:8080"));
        assert_eq!(out["obsPassword"], json!(SECRET_PLACEHOLDER));
        assert_eq!(
            redact_settings(json!({"obsUrl": "ws://bob:pw@127.0.0.1:4455"}))["obsUrl"],
            json!("ws://bob:pw@127.0.0.1:4455")
        );
    }

    #[test]
    fn redaction_masks_only_filled_secrets() {
        let out = redact_settings(json!({"obsPassword":"pw","twitchOauth":"","other":"x"}));
        assert_eq!(out["obsPassword"], json!(SECRET_PLACEHOLDER));
        assert_eq!(out["twitchOauth"], json!(""));
        assert_eq!(out["other"], json!("x"));
    }

    #[test]
    fn overlay_role_can_only_write_geometry_and_three_inpanel_keys() {
        assert!(overlay_setting_key_writable("overlayPosDeck"));
        assert!(overlay_setting_key_writable("overlaySizeOpp"));
        assert!(overlay_setting_key_writable("overlayOpacity"));
        assert!(overlay_setting_key_writable("clickThroughLocked"));
        assert!(
            !overlay_setting_key_writable("overlayScale"),
            "§11 INPANEL_SCALE 未放行"
        );
        assert!(!overlay_setting_key_writable("memoryReaderEnabled"));
        assert!(!overlay_setting_key_writable("twitchOauth"));
        let restricted = restrict_settings_patch_to_overlay_keys(&json!({
            "overlayPosDeck": {"x":1,"y":2}, "twitchOauth": "hack", "extraWindows": true
        }));
        assert_eq!(restricted.as_object().expect("对象").len(), 1);
    }

    /// WP-4C（F1-05）：置顶三键悬浮层可写（在随从池里点），其它集成键照旧挡住。
    #[test]
    fn overlay_role_can_write_bg_pin_keys() {
        for key in ["bgPinnedMinions", "bgPinnedRaces", "bgPinsRemember"] {
            assert!(overlay_setting_key_writable(key), "{key}");
        }
        let restricted = restrict_settings_patch_to_overlay_keys(&json!({
            "bgPinnedMinions": ["BG_A"], "bgPinsRemember": true, "obsPassword": "x"
        }));
        assert_eq!(restricted.as_object().expect("对象").len(), 2);
    }

    /// WP-4C（F1-05）：置顶列表只收 id 形状的字符串，去重保序，封顶 64；不是数组整键丢弃。
    #[test]
    fn bg_pin_lists_are_sanitized() {
        let long = "x".repeat(65);
        let clean = patch(json!({
            "bgPinnedMinions": ["BG_A", " BG_B ", "BG_A", "", 7, "bad id", long],
            "bgPinnedRaces": "MURLOC",
            "bgPinsRemember": "yes",
        }));
        assert_eq!(clean["bgPinnedMinions"], json!(["BG_A", "BG_B"]));
        assert!(!clean.contains_key("bgPinnedRaces"), "不是数组整键丢弃");
        assert!(!clean.contains_key("bgPinsRemember"), "不是布尔整键丢弃");
        let many: Vec<String> = (0..100).map(|i| format!("BG_{i}")).collect();
        let capped = patch(json!({ "bgPinnedRaces": many }));
        assert_eq!(
            capped["bgPinnedRaces"].as_array().expect("数组").len(),
            super::MAX_SETTING_ID_LIST
        );
    }

    /// WP-4C（F1-05，R2）：老 settings.json 没有置顶三键 → 补默认（空表 / 不记住）；
    /// 写进去再重开原样读回。
    #[test]
    fn bg_pins_persist_and_old_files_default() {
        let dir = tempfile::tempdir().expect("临时目录");
        std::fs::write(
            dir.path().join("settings.json"),
            serde_json::to_string(&json!({
                "settingsVersion": CURRENT_SETTINGS_VERSION,
                "lang": "zh-CN"
            }))
            .expect("序列化"),
        )
        .expect("写夹具");
        let mut s = store_in(dir.path());
        let typed = s.typed();
        assert!(typed.bg_pinned_minions.is_empty(), "老文件补默认空表");
        assert!(typed.bg_pinned_races.is_empty());
        assert!(!typed.bg_pins_remember, "缺省只在本局有效");
        s.set(&patch(json!({
            "bgPinsRemember": true,
            "bgPinnedMinions": ["BG_A", "BG_B"],
            "bgPinnedRaces": ["MECH"],
        })))
        .expect("写盘");
        let reopened = store_in(dir.path());
        let typed = reopened.typed();
        assert!(typed.bg_pins_remember);
        assert_eq!(
            typed.bg_pinned_minions,
            vec!["BG_A".to_string(), "BG_B".to_string()]
        );
        assert_eq!(typed.bg_pinned_races, vec!["MECH".to_string()]);
        let text = std::fs::read_to_string(dir.path().join("settings.json")).expect("读回");
        let v: Value = serde_json::from_str(&text).expect("合法 JSON");
        assert_eq!(v["bgPinnedMinions"], json!(["BG_A", "BG_B"]));
        assert_eq!(v["bgPinsRemember"], json!(true));
    }

    #[test]
    fn geometry_only_detection() {
        assert!(settings_patch_is_geometry_only(&patch(
            json!({"overlayPosDeck":{"x":1,"y":2}})
        )));
        assert!(settings_patch_is_geometry_only(&patch(json!({
            "overlaySizeDeck":{"w":1,"h":2}, "extraWinArenaBounds":{"x":0,"y":0,"w":1,"h":1}
        }))));
        assert!(!settings_patch_is_geometry_only(&patch(json!({
            "overlayPosDeck":{"x":1,"y":2}, "lang":"en-US"
        }))));
        assert!(
            !settings_patch_is_geometry_only(&Map::new()),
            "空补丁不算几何"
        );
    }

    #[test]
    fn migration_v1_to_v3_and_future_files() {
        // 无版本字段的老文件 = v1，两步都跑
        let Value::Object(old) = json!({"cloudStatsEnabled": false, "uiMode": "normal"}) else {
            unreachable!()
        };
        let r = migrate_stored_settings(&old);
        assert!(r.migrated);
        assert_eq!(r.version, CURRENT_SETTINGS_VERSION);
        assert_eq!(r.data["cloudStatsEnabled"], json!(true));
        assert_eq!(r.data["memoryReaderEnabled"], json!(true));
        assert_eq!(r.data["onboardingDone"], json!(true));
        assert_eq!(r.data["uiMode"], json!("expert"), "老用户保持完整界面");

        // v3 文件：不动
        let Value::Object(cur) = json!({"settingsVersion": 3, "uiMode": "normal"}) else {
            unreachable!()
        };
        let r = migrate_stored_settings(&cur);
        assert!(!r.migrated);
        assert_eq!(r.data["uiMode"], json!("normal"));

        // 未来版本：不降级、未知键留着
        let Value::Object(future) = json!({"settingsVersion": 9, "futureThing": 1}) else {
            unreachable!()
        };
        let r = migrate_stored_settings(&future);
        assert!(r.future);
        assert_eq!(r.version, 9);
        assert_eq!(r.leftover["futureThing"], json!(1));

        // 全新安装（空对象）不跑带副作用的迁移（M-25）
        assert_eq!(read_settings_version(&Map::new()), CURRENT_SETTINGS_VERSION);
        // 非法版本值按当前版本处理
        let Value::Object(bad) = json!({"settingsVersion": "3"}) else {
            unreachable!()
        };
        assert_eq!(read_settings_version(&bad), CURRENT_SETTINGS_VERSION);
        let Value::Object(neg) = json!({"settingsVersion": -1}) else {
            unreachable!()
        };
        assert_eq!(read_settings_version(&neg), CURRENT_SETTINGS_VERSION);
        // minimizeToTray 缺省翻转刻意没配迁移：老文件的 false 必须原样留着
        let Value::Object(tray) = json!({"settingsVersion": 3, "minimizeToTray": false}) else {
            unreachable!()
        };
        assert_eq!(
            migrate_stored_settings(&tray).data["minimizeToTray"],
            json!(false)
        );
    }

    #[test]
    fn collect_unknown_skips_schema_keys() {
        let Value::Object(m) = json!({"lang":"zh-CN","settingsVersion":9,"weird":1}) else {
            unreachable!()
        };
        let left = collect_unknown_settings(&m);
        assert_eq!(left.len(), 1);
        assert_eq!(left["weird"], json!(1));
    }

    #[test]
    fn normalize_lang_falls_back() {
        assert_eq!(normalize_lang(Some(&json!("en-US"))), "en-US");
        assert_eq!(normalize_lang(Some(&json!("../../etc"))), "zh-CN");
        assert_eq!(normalize_lang(None), "zh-CN");
    }

    #[test]
    fn auto_launch_write_only_on_change() {
        let want = auto_launch_login_settings(true, None);
        assert!(auto_launch_needs_write(None, &want));
        assert!(!auto_launch_needs_write(
            Some(&LoginItemSettings {
                open_at_login: true,
                path: None
            }),
            &want
        ));
        assert!(auto_launch_needs_write(
            Some(&LoginItemSettings {
                open_at_login: false,
                path: None
            }),
            &want
        ));
        // 便携版：只在我们显式指定 path 时比路径，且忽略引号 / 大小写
        let portable = auto_launch_login_settings(true, Some("  C:\\HM\\hearthmate.exe "));
        assert_eq!(portable.path.as_deref(), Some("C:\\HM\\hearthmate.exe"));
        assert!(!auto_launch_needs_write(
            Some(&LoginItemSettings {
                open_at_login: true,
                path: Some("\"c:\\hm\\hearthmate.exe\"".to_string())
            }),
            &portable
        ));
        assert!(auto_launch_needs_write(
            Some(&LoginItemSettings {
                open_at_login: true,
                path: Some("D:\\other.exe".to_string())
            }),
            &portable
        ));
    }

    /* ───────────── SettingsStore 的文件行为 ───────────── */

    fn store_in(dir: &std::path::Path) -> SettingsStore {
        SettingsStore::load(
            dir.join("settings.json"),
            Box::new(FileSecretStore::new(dir)),
            1_700_000_000_000,
        )
    }

    /// r15 U3：托盘两项的四种组合。只有「不常驻 + 关窗最小化」非法，按补丁意图纠正。
    #[test]
    fn couple_tray_patch_fixes_only_the_hidden_window_without_tray_combo() {
        let run = |cur: Value, p: Value| {
            let Value::Object(cur) = cur else {
                unreachable!("夹具是对象")
            };
            let mut p = patch(p);
            couple_tray_patch(&cur, &mut p);
            p
        };
        // 1. 关常驻（关窗最小化原本开着）→ 补 minimizeToTray = false
        assert_eq!(
            run(
                json!({"trayResident": true, "minimizeToTray": true}),
                json!({"trayResident": false})
            ),
            patch(json!({"trayResident": false, "minimizeToTray": false}))
        );
        // 2. 不常驻时打开关窗最小化 → 跟着补 trayResident = true
        assert_eq!(
            run(
                json!({"trayResident": false, "minimizeToTray": false}),
                json!({"minimizeToTray": true})
            ),
            patch(json!({"trayResident": true, "minimizeToTray": true}))
        );
        // 3. 两键同在一个补丁且非法 → 以关常驻为准
        assert_eq!(
            run(
                json!({"trayResident": true, "minimizeToTray": true}),
                json!({"trayResident": false, "minimizeToTray": true})
            ),
            patch(json!({"trayResident": false, "minimizeToTray": false}))
        );
        // 4. 合法组合原样不动：常驻 + 退出、常驻 + 最小化、不常驻 + 退出、无关键
        for (cur, p) in [
            (
                json!({"trayResident": true, "minimizeToTray": true}),
                json!({"minimizeToTray": false}),
            ),
            (
                json!({"trayResident": true, "minimizeToTray": false}),
                json!({"minimizeToTray": true}),
            ),
            (
                json!({"trayResident": true, "minimizeToTray": false}),
                json!({"trayResident": false}),
            ),
            (
                json!({"trayResident": false, "minimizeToTray": false}),
                json!({"showGrave": false}),
            ),
        ] {
            let expected = patch(p.clone());
            assert_eq!(run(cur, p), expected, "合法组合不该被改");
        }
        // 两边都缺键按出厂值（都开）：只关常驻也要连带关关窗最小化
        assert_eq!(
            run(json!({}), json!({"trayResident": false})),
            patch(json!({"trayResident": false, "minimizeToTray": false}))
        );
    }

    /// r15 U3：读盘遗留的非法组合（手改文件 / 回退旧构建）加载时同样纠正，不出现无处可回的隐藏窗口。
    #[test]
    fn load_corrects_stored_tray_combo_without_resident_tray() {
        let dir = tempfile::tempdir().expect("临时目录");
        std::fs::write(
            dir.path().join("settings.json"),
            serde_json::to_string_pretty(&json!({
                "settingsVersion": CURRENT_SETTINGS_VERSION,
                "trayResident": false,
                "minimizeToTray": true,
                "startMinimized": true
            }))
            .expect("序列化"),
        )
        .expect("写夹具");
        let s = store_in(dir.path());
        assert!(!s.flag("trayResident"), "用户关掉的常驻原样保留");
        assert!(
            !s.flag("minimizeToTray"),
            "无托盘时关窗最小化被纠正为 false"
        );
        assert!(
            s.flag("startMinimized"),
            "startMinimized 原值保留，运行期因关窗最小化为 false 不生效"
        );
    }

    #[test]
    fn fresh_install_writes_defaults_once() {
        let dir = tempfile::tempdir().expect("临时目录");
        let s = store_in(dir.path());
        assert!(!s.read_failed());
        assert!(s.persist_error().is_none());
        let text = std::fs::read_to_string(dir.path().join("settings.json")).expect("已落盘");
        let v: Value = serde_json::from_str(&text).expect("合法 JSON");
        assert_eq!(v["settingsVersion"], json!(CURRENT_SETTINGS_VERSION));
        assert_eq!(v["minimizeToTray"], json!(true), "2026-09-19 缺省翻到 true");
        assert_eq!(v["uiMode"], json!("normal"), "全新安装是普通模式");
    }

    /// D-6（WP-3A）：全新安装首启即锁定穿透；已有文件原样保留（R2），缺键的老文件回落出厂值。
    #[test]
    fn first_run_locks_click_through_but_existing_files_keep_their_value() {
        // 1. 全新安装：锁定，且随首次回写落盘（下次启动读的是用户值，不再算首启）
        let fresh = tempfile::tempdir().expect("临时目录");
        let s = store_in(fresh.path());
        assert!(s.flag("clickThroughLocked"), "D-6：首启默认锁定穿透");
        let on_disk: Value = serde_json::from_str(
            &std::fs::read_to_string(fresh.path().join("settings.json")).expect("已落盘"),
        )
        .expect("合法 JSON");
        assert_eq!(on_disk["clickThroughLocked"], json!(true));
        let mut again = store_in(fresh.path());
        assert!(again.flag("clickThroughLocked"));
        // 用户解锁后重启：文件已存在，首启口径不得再次生效
        again
            .set(&patch(json!({"clickThroughLocked": false})))
            .expect("写盘");
        assert!(!store_in(fresh.path()).flag("clickThroughLocked"));

        // 2. 老用户显式 false：原样保留
        let old = tempfile::tempdir().expect("临时目录");
        std::fs::write(
            old.path().join("settings.json"),
            serde_json::to_string(&json!({
                "settingsVersion": CURRENT_SETTINGS_VERSION,
                "clickThroughLocked": false,
            }))
            .expect("序列化"),
        )
        .expect("写夹具");
        assert!(
            !store_in(old.path()).flag("clickThroughLocked"),
            "R2：老用户的 false 不被首启口径覆盖"
        );

        // 3. 老文件缺这个键：不是新安装，回落出厂值 false
        let legacy = tempfile::tempdir().expect("临时目录");
        std::fs::write(
            legacy.path().join("settings.json"),
            serde_json::to_string(&json!({"lang": "zh-CN", "overlayOpacity": 0.8}))
                .expect("序列化"),
        )
        .expect("写夹具");
        assert!(
            !store_in(legacy.path()).flag("clickThroughLocked"),
            "缺键的老文件不是新安装"
        );

        // 4. 出厂值本身不动（与 TS defaultSettings 对拍的冻结参照）
        assert_eq!(default_settings_map()["clickThroughLocked"], json!(false));
        assert_eq!(
            super::first_run_overrides().get("clickThroughLocked"),
            Some(&json!(true))
        );
    }

    /// U2：首启引导预览期间临时解锁——只改读侧（生效值 / 下发分片），盘上始终是锁定；预览关掉 / 引导完成 /
    /// 总开关关掉即恢复；重启（含崩溃 / 强退）后盘上仍是锁定；临时解锁期间显式写锁定键后以落盘值为准。
    #[test]
    fn onboarding_preview_unlocks_temporarily_without_touching_disk() {
        let dir = tempfile::tempdir().expect("临时目录");
        let mut s = store_in(dir.path());
        let disk = |d: &std::path::Path| -> Value {
            serde_json::from_str(&std::fs::read_to_string(d.join("settings.json")).expect("已落盘"))
                .expect("合法 JSON")
        };
        let shard_locked =
            |s: &mut SettingsStore| s.redacted_shard().1["clickThroughLocked"].clone();
        assert!(s.click_through_locked(), "新装锁定（D-6）");
        assert!(!s.flag("onboardingDone"));
        s.set(&patch(
            json!({"overlayEnabled": true, "overlayPreview": true}),
        ))
        .expect("写盘");
        assert!(s.onboarding_preview_unlocked());
        assert!(!s.click_through_locked(), "预览期间临时解锁");
        assert_eq!(shard_locked(&mut s), json!(false), "下发分片给生效值");
        assert!(s.flag("clickThroughLocked"), "落盘值不动");
        assert_eq!(disk(dir.path())["clickThroughLocked"], json!(true));
        // 强退 / 崩溃：不经任何收尾直接重读，盘上仍锁定；r15 R13：预览位还开着，但不是这次运行里打开的，不再临时解锁
        let reopened = store_in(dir.path());
        assert!(reopened.flag("clickThroughLocked"));
        assert!(reopened.flag("overlayPreview"), "预览位照常落盘");
        assert!(reopened.click_through_locked(), "重启收回临时解锁");
        // 关掉预览：恢复锁定
        s.set(&patch(json!({"overlayPreview": false})))
            .expect("写盘");
        assert!(s.click_through_locked());
        assert_eq!(shard_locked(&mut s), json!(true));
        // 引导完成 / 不再显示：即使预览还开着也恢复锁定
        s.set(&patch(json!({"overlayPreview": true})))
            .expect("写盘");
        assert!(!s.click_through_locked());
        s.set(&patch(json!({"onboardingDone": true})))
            .expect("写盘");
        assert!(s.click_through_locked());
        // 总开关关掉同样恢复
        s.set(&patch(json!({"onboardingDone": false})))
            .expect("写盘");
        assert!(!s.click_through_locked());
        s.set(&patch(json!({"overlayEnabled": false})))
            .expect("写盘");
        assert!(s.click_through_locked());
        // 临时解锁期间显式锁定（值与落盘相同也算）：此后以落盘值为准，不再临时解锁
        s.set(&patch(json!({"overlayEnabled": true})))
            .expect("写盘");
        assert!(!s.click_through_locked());
        s.set(&patch(json!({"clickThroughLocked": true})))
            .expect("写盘");
        assert!(s.click_through_locked(), "用户显式锁定生效");
        assert_eq!(shard_locked(&mut s), json!(true));
        // 老用户自己解过锁：不受影响
        s.set(&patch(json!({"clickThroughLocked": false})))
            .expect("写盘");
        assert!(!s.click_through_locked());
        assert!(!s.onboarding_preview_unlocked());
    }

    /// r15 R13：临时解锁只在预览真的在进行时生效——重启后盘上遗留的预览位不算，要重新打开预览；真实对局开局即收回，
    /// 对局中开预览也不解锁，散局后要再打开一次预览。U2 原意不变：引导第 4 步打开预览就能拖。
    #[test]
    fn preview_unlock_ends_at_restart_and_real_game() {
        let dir = tempfile::tempdir().expect("临时目录");
        let mut s = store_in(dir.path());
        let shard_locked =
            |s: &mut SettingsStore| s.redacted_shard().1["clickThroughLocked"].clone();
        s.set(&patch(
            json!({"overlayEnabled": true, "overlayPreview": true}),
        ))
        .expect("写盘");
        assert!(!s.click_through_locked(), "引导第 4 步打开预览：临时解锁");
        assert!(!s.note_real_game(false), "电平没变是空操作");
        // 1. 应用重启：盘上预览位还开着，但不是本次运行打开的
        let mut reopened = store_in(dir.path());
        assert!(reopened.flag("overlayPreview"));
        assert!(reopened.click_through_locked(), "重启收回");
        assert_eq!(shard_locked(&mut reopened), json!(true));
        reopened
            .set(&patch(json!({"overlayPreview": false})))
            .expect("写盘");
        reopened
            .set(&patch(json!({"overlayPreview": true})))
            .expect("写盘");
        assert!(
            !reopened.click_through_locked(),
            "重新打开预览即恢复临时解锁"
        );
        // 2. 真实对局开局：收回，分片跟着变
        assert_eq!(shard_locked(&mut s), json!(false));
        assert!(s.note_real_game(true), "开局收回，生效值变了");
        assert!(s.click_through_locked());
        assert_eq!(shard_locked(&mut s), json!(true), "修订号已递增，分片重算");
        assert!(!s.note_real_game(true), "对局中重复报不再算变化");
        // 对局中再开预览也不解锁
        s.set(&patch(json!({"overlayPreview": true})))
            .expect("写盘");
        assert!(s.click_through_locked(), "对局中不临时解锁");
        // 3. 散局：开局前的那次预览已作废；对局中重新打开的那次在散局后生效
        assert!(s.note_real_game(false), "对局中开过预览：散局后生效");
        assert!(!s.click_through_locked());
        assert!(s.note_real_game(true));
        assert!(!s.note_real_game(false), "开局作废了预览，散局不恢复");
        assert!(s.click_through_locked());
        // 再打开一次预览才恢复；盘上始终锁定
        s.set(&patch(json!({"overlayPreview": false})))
            .expect("写盘");
        s.set(&patch(json!({"overlayPreview": true})))
            .expect("写盘");
        assert!(!s.click_through_locked());
        assert!(s.flag("clickThroughLocked"), "落盘值不动");
    }

    /// IR2-J-12：全新安装不注册任何全局热键（整层开关热键首启为空并随首次回写落盘）；已有文件里的
    /// 热键原样保留，缺键的老文件回落冻结出厂值 Alt+H（用户裁决：只影响新装，不做迁移清空）。
    #[test]
    fn fresh_install_has_no_global_hotkey_but_existing_files_keep_theirs() {
        // 1. 全新安装：七个热键全空，且落盘（下次启动读的是用户值）
        let fresh = tempfile::tempdir().expect("临时目录");
        let s = store_in(fresh.path());
        for key in super::SETTINGS_HOTKEY_KEYS {
            assert_eq!(s.text(key), "", "全新安装不该预设全局热键：{key}");
        }
        let on_disk: Value = serde_json::from_str(
            &std::fs::read_to_string(fresh.path().join("settings.json")).expect("已落盘"),
        )
        .expect("合法 JSON");
        assert_eq!(on_disk["hotkeyToggleOverlay"], json!(""));
        let mut again = store_in(fresh.path());
        assert_eq!(again.text("hotkeyToggleOverlay"), "");
        // 用户自己录了热键：重启后照旧，首启口径不再生效
        again
            .set(&patch(json!({"hotkeyToggleOverlay": "Ctrl+Alt+H"})))
            .expect("写盘");
        assert_eq!(
            store_in(fresh.path()).text("hotkeyToggleOverlay"),
            "Ctrl+Alt+H"
        );

        // 2. 老用户已存的 Alt+H：原样保留，不做迁移清空
        let old = tempfile::tempdir().expect("临时目录");
        std::fs::write(
            old.path().join("settings.json"),
            serde_json::to_string(&json!({
                "settingsVersion": CURRENT_SETTINGS_VERSION,
                "hotkeyToggleOverlay": "Alt+H",
            }))
            .expect("序列化"),
        )
        .expect("写夹具");
        assert_eq!(store_in(old.path()).text("hotkeyToggleOverlay"), "Alt+H");

        // 3. 缺键的老文件不是新安装：回落冻结出厂值（此前的行为）
        let legacy = tempfile::tempdir().expect("临时目录");
        std::fs::write(
            legacy.path().join("settings.json"),
            serde_json::to_string(&json!({"lang": "zh-CN"})).expect("序列化"),
        )
        .expect("写夹具");
        assert_eq!(store_in(legacy.path()).text("hotkeyToggleOverlay"), "Alt+H");

        // 4. 冻结出厂值本身不动（与 TS defaultSettings 对拍）；首启口径里置空
        assert_eq!(
            default_settings_map()["hotkeyToggleOverlay"],
            json!("Alt+H")
        );
        assert_eq!(
            super::first_run_overrides().get("hotkeyToggleOverlay"),
            Some(&json!(""))
        );
    }

    /// IR-D-05：`fresh()` 必须按「加载时文件是否存在」定死，不能用 `text("lang").is_empty()`
    /// 代替——`data` 在 `load()` 里先铺 `default_settings_map()`（lang 非空），叠盘上的值后
    /// 那个判断恒为假，用它来判断「是不是全新安装」是死代码（app.rs 的 IR-D-05 修复正是踩了
    /// 这个坑）。
    #[test]
    fn fresh_reflects_whether_settings_file_existed_before_load() {
        let dir = tempfile::tempdir().expect("临时目录");
        let s = store_in(dir.path());
        assert!(s.fresh(), "settings.json 加载前不存在，必须是 fresh");
        assert!(
            !s.text("lang").is_empty(),
            "默认值铺底后 lang 永远非空——不能拿它判断是不是全新安装"
        );

        // load() 已经把默认值落盘；同一个文件再 load 一次就不该再是 fresh
        let s2 = store_in(dir.path());
        assert!(!s2.fresh(), "文件已存在，不该再被当成全新安装");
    }

    #[test]
    fn old_settings_file_keeps_every_known_key_and_future_unknowns() {
        let dir = tempfile::tempdir().expect("临时目录");
        // 老 v1 文件（无 settingsVersion），带一个我们不认识的键
        std::fs::write(
            dir.path().join("settings.json"),
            serde_json::to_string_pretty(&json!({
                "lang": "en-US",
                "minimizeToTray": false,
                "overlayOpacity": 0.7,
                "hotkeyToggleOverlay": "Alt+H",
                "legacyOnlyKey": 42
            }))
            .expect("序列化"),
        )
        .expect("写夹具");
        let s = store_in(dir.path());
        // 用户显式写过的值原样保留
        assert_eq!(s.text("lang"), "en-US");
        assert!(!s.flag("minimizeToTray"), "老用户的 false 不被新缺省覆盖");
        // r15 U3：不升版本，老文件缺 trayResident 就按出厂值常驻——托盘还在，关窗仍然退出
        assert!(
            s.flag("trayResident"),
            "老文件缺 trayResident 按出厂值 true"
        );
        assert_eq!(s.get("overlayOpacity"), Some(&json!(0.7)));
        // v1→v3 的副作用生效
        assert!(s.flag("onboardingDone"));
        assert_eq!(s.text("uiMode"), "expert");
        assert!(s.flag("cloudStatsEnabled"));
        // 新键补上默认值，一个不少
        assert_eq!(s.raw().len(), SETTING_SCHEMA.len());
        // 当前版本的未知键按 TS 口径丢弃（只有 future 文件才保留）
        assert!(!s.raw().contains_key("legacyOnlyKey"));
        assert!(s.typed().overlay_hide_when_unfocused);
    }

    #[test]
    fn future_version_file_is_not_downgraded() {
        let dir = tempfile::tempdir().expect("临时目录");
        std::fs::write(
            dir.path().join("settings.json"),
            serde_json::to_string(&json!({"settingsVersion": 99, "brandNewKey": {"a": 1}}))
                .expect("序列化"),
        )
        .expect("写夹具");
        let mut s = store_in(dir.path());
        assert_eq!(s.get("settingsVersion"), Some(&json!(99)));
        s.set(&patch(json!({"overlayEnabled": false})))
            .expect("写盘");
        let v: Value = serde_json::from_str(
            &std::fs::read_to_string(dir.path().join("settings.json")).expect("读"),
        )
        .expect("合法 JSON");
        assert_eq!(v["settingsVersion"], json!(99), "不降版本");
        assert_eq!(v["brandNewKey"], json!({"a": 1}), "未知键写回去");
    }

    #[test]
    fn corrupt_file_is_backed_up_and_reset() {
        let dir = tempfile::tempdir().expect("临时目录");
        std::fs::write(dir.path().join("settings.json"), "{ not json").expect("写夹具");
        let s = store_in(dir.path());
        assert!(!s.read_failed(), "备份成功后允许继续落盘");
        let issue = s
            .issues()
            .into_iter()
            .find(|i| i.kind == "corrupt")
            .expect("有 corrupt");
        assert!(issue.backup.is_some());
        let backups: Vec<_> = std::fs::read_dir(dir.path())
            .expect("列目录")
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().contains(".corrupt-"))
            .collect();
        assert_eq!(backups.len(), 1);
        assert_eq!(s.text("uiMode"), "normal", "回落默认值");
    }

    #[test]
    fn invalid_utf8_file_is_read_lossily_backed_up_and_writable() {
        // CR-31：GBK 记事本存过的 settings.json 不能让整个会话拒写设置
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("settings.json");
        let mut body = br#"{"settingsVersion":3,"lang":"en-US","hsLogDir":"D:\\"#.to_vec();
        body.extend_from_slice(&[0xc9, 0xe8, 0xd6, 0xc3]); // GBK「设置」（不是合法 UTF-8）
        body.extend_from_slice(br#""}"#);
        std::fs::write(&file, &body).expect("写夹具");
        let mut s = store_in(dir.path());
        assert!(!s.read_failed(), "非法 UTF-8 走有损读，不是读失败");
        assert_eq!(s.text("lang"), "en-US", "其余键照读");
        let issue = s
            .issues()
            .into_iter()
            .find(|i| i.kind == "corrupt")
            .expect("记 issue");
        let backup = dir.path().join(issue.backup.expect("留底"));
        assert_eq!(
            std::fs::read(&backup).expect("读留底"),
            body,
            "原始字节留底"
        );
        s.set(&patch(json!({"overlayEnabled": false})))
            .expect("仍可写");
    }

    #[test]
    fn corrupt_backup_uses_ts_naming_and_is_pruned() {
        // CR-39：坏档备份名与 TS 一致（`settings.json.corrupt-<ts>`），且只留最新 5 份
        let dir = tempfile::tempdir().expect("临时目录");
        for ts in 1..=6 {
            std::fs::write(dir.path().join(format!("settings.json.corrupt-{ts}")), "{")
                .expect("旧备份");
        }
        std::fs::write(dir.path().join("settings.json"), "{ not json").expect("写夹具");
        let s = store_in(dir.path());
        let issue = s
            .issues()
            .into_iter()
            .find(|i| i.kind == "corrupt")
            .expect("有 corrupt");
        assert_eq!(
            issue.backup.as_deref(),
            Some("settings.json.corrupt-1700000000000")
        );
        let backups: Vec<String> = std::fs::read_dir(dir.path())
            .expect("列目录")
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.starts_with("settings.json.corrupt-"))
            .collect();
        assert_eq!(backups.len(), 5, "{backups:?}");
    }

    #[test]
    fn stale_temp_files_from_crashed_writes_are_cleaned() {
        // CR-39：共享原子写的临时文件残留（别的进程、超过 1 h）启动时清掉
        let dir = tempfile::tempdir().expect("临时目录");
        let stale = dir.path().join(".settings.json.99999999.deadbeef.tmp");
        std::fs::write(&stale, "{").expect("残留");
        let old = std::time::SystemTime::now() - std::time::Duration::from_secs(2 * 3600);
        std::fs::File::options()
            .write(true)
            .open(&stale)
            .and_then(|f| f.set_modified(old))
            .expect("改 mtime");
        let _s = store_in(dir.path());
        assert!(!stale.exists(), "残留临时文件应被清理");
    }

    #[test]
    fn secrets_go_to_the_store_not_the_json() {
        let dir = tempfile::tempdir().expect("临时目录");
        let mut s = store_in(dir.path());
        s.set(&patch(json!({"twitchOauth": "oauth:abcdef"})))
            .expect("写盘");
        let v: Value = serde_json::from_str(
            &std::fs::read_to_string(dir.path().join("settings.json")).expect("读"),
        )
        .expect("合法 JSON");
        assert_eq!(v["twitchOauth"], json!("keyring:v1:twitchOauth"));
        assert!(
            !v.to_string().contains("oauth:abcdef"),
            "明文不得落到 settings.json"
        );
        // 重新加载：从密钥后端读回明文
        let again = store_in(dir.path());
        assert_eq!(again.text("twitchOauth"), "oauth:abcdef");
        // 下发给渲染层的是占位符
        assert_eq!(again.redacted()["twitchOauth"], json!(SECRET_PLACEHOLDER));
    }

    #[test]
    fn electron_safe_storage_ciphertext_is_flagged_not_destroyed() {
        let dir = tempfile::tempdir().expect("临时目录");
        std::fs::write(
            dir.path().join("settings.json"),
            serde_json::to_string(&json!({
                "settingsVersion": 3,
                "obsPassword": "safeStorage:v1:QUJD"
            }))
            .expect("序列化"),
        )
        .expect("写夹具");
        let mut s = store_in(dir.path());
        assert!(s.secret_migration_pending());
        assert_eq!(s.text("obsPassword"), "", "解不开就按丢失处理");
        // IR-D-06：不能只有一个笼统的全局标志位——界面得知道具体是哪个键、为什么不可用
        assert_eq!(
            s.secret_issue("obsPassword"),
            Some(SecretIssueKind::ElectronCiphertext),
            "要逐键标出「Electron 密文解不开」，而不是静默清空又不给理由"
        );
        // 用户没碰这个密钥时，磁盘上的老密文原样留着（回退 Electron 版还能用）
        s.set(&patch(json!({"overlayEnabled": false})))
            .expect("写盘");
        let v: Value = serde_json::from_str(
            &std::fs::read_to_string(dir.path().join("settings.json")).expect("读"),
        )
        .expect("合法 JSON");
        assert_eq!(v["obsPassword"], json!("safeStorage:v1:QUJD"));
        // 用户重填成功后要清掉缺失提示（IR-D-06 验收项）
        s.set(&patch(json!({"obsPassword": "new-pw"})))
            .expect("写盘");
        assert_eq!(
            s.secret_issue("obsPassword"),
            None,
            "重填成功后缺失提示要清掉，不能一直挂着过时的告警"
        );
    }

    /// IR-D-06：`Ok(None)`（占位还在、条目不存在）与 `Err`（后端读失败）是两回事——
    /// 前者多半是备份恢复到了另一台机器，后者是钥匙环被锁定这类暂时性故障，界面文案不同。
    /// 旧实现把两者都折成 `None`（见 `SecretStore::get` 的旧签名），完全分不清。
    #[derive(Debug, Default)]
    struct FlakySecretStore {
        /// 读这些键时返回 `Err`（模拟后端本身查不动）；其余键返回 `Ok(None)`（模拟条目不存在）
        erroring: std::collections::BTreeSet<&'static str>,
    }

    impl super::SecretStore for FlakySecretStore {
        fn backend(&self) -> &'static str {
            "flaky"
        }
        fn get(&self, key: &str) -> Result<Option<String>, String> {
            if self.erroring.contains(key) {
                Err("keyring locked".to_string())
            } else {
                Ok(None)
            }
        }
        fn set(&self, _key: &str, _value: &str) -> Result<(), String> {
            Ok(())
        }
    }

    #[test]
    fn secret_issue_distinguishes_missing_entry_from_backend_error() {
        let dir = tempfile::tempdir().expect("临时目录");
        std::fs::write(
            dir.path().join("settings.json"),
            serde_json::to_string(&json!({
                "settingsVersion": CURRENT_SETTINGS_VERSION,
                "obsPassword": "keyring:v1:obsPassword",
                "twitchOauth": "keyring:v1:twitchOauth",
            }))
            .expect("序列化"),
        )
        .expect("写夹具");
        let mut erroring = std::collections::BTreeSet::new();
        erroring.insert("twitchOauth");
        let s = SettingsStore::load(
            dir.path().join("settings.json"),
            Box::new(FlakySecretStore { erroring }),
            1_700_000_000_000,
        );
        assert_eq!(s.text("obsPassword"), "", "两种情况现状都读成空串");
        assert_eq!(s.text("twitchOauth"), "");
        assert_eq!(
            s.secret_issue("obsPassword"),
            Some(SecretIssueKind::Missing),
            "后端能查、条目确实不存在"
        );
        assert_eq!(
            s.secret_issue("twitchOauth"),
            Some(SecretIssueKind::BackendError),
            "后端本身查不动，不能当「用户没填过」处理"
        );
    }

    #[test]
    fn deferred_writes_merge_until_flush() {
        let dir = tempfile::tempdir().expect("临时目录");
        let mut s = store_in(dir.path());
        let before = std::fs::read_to_string(dir.path().join("settings.json")).expect("读");
        s.set_deferred(&patch(json!({"overlayPosDeck": {"x": 3, "y": 4}})));
        s.set_deferred(&patch(json!({"overlayPosDeck": {"x": 9, "y": 9}})));
        assert!(s.deferred_pending());
        assert_eq!(
            std::fs::read_to_string(dir.path().join("settings.json")).expect("读"),
            before,
            "合并期间不落盘"
        );
        s.flush();
        assert!(!s.deferred_pending());
        let v: Value = serde_json::from_str(
            &std::fs::read_to_string(dir.path().join("settings.json")).expect("读"),
        )
        .expect("合法 JSON");
        // 整值落成整数（与 TS 的 settings.json 逐字节兼容）
        assert_eq!(v["overlayPosDeck"], json!({"x": 9, "y": 9}));
        // 显式 set 会先把待写的合并进去：拖完面板立刻改语言，两个都要在
        s.set_deferred(&patch(json!({"overlayPosOpp": {"x": 1, "y": 1}})));
        s.set(&patch(json!({"lang": "en-US"}))).expect("写盘");
        let v: Value = serde_json::from_str(
            &std::fs::read_to_string(dir.path().join("settings.json")).expect("读"),
        )
        .expect("合法 JSON");
        assert_eq!(v["lang"], json!("en-US"));
        assert_eq!(v["overlayPosOpp"], json!({"x": 1, "y": 1}));
    }

    /// B4-17：几何合并写失败要记时刻（状态页不再显示 ts=0），下一次成功要清掉错误——
    /// 旧实现一次瞬时失败后「设置落盘失败」一直挂到下一次显式 `set`。
    #[test]
    fn deferred_flush_failure_is_timestamped_and_cleared_on_success() {
        let dir = tempfile::tempdir().expect("临时目录");
        let mut s = store_in(dir.path());
        let file = dir.path().join("settings.json");
        std::fs::remove_file(&file).expect("删");
        std::fs::create_dir(&file).expect("占位目录：rename 必失败");
        s.set_deferred(&patch(json!({"overlayPosDeck": {"x": 3, "y": 4}})));
        s.flush_at(42);
        let issue = s
            .issues()
            .into_iter()
            .find(|i| i.kind == "persist-failed")
            .expect("记落盘失败");
        assert_eq!(issue.ts, 42);
        std::fs::remove_dir(&file).expect("移除占位");
        s.set_deferred(&patch(json!({"overlayPosDeck": {"x": 5, "y": 6}})));
        s.flush_at(43);
        assert!(
            s.issues().iter().all(|i| i.kind != "persist-failed"),
            "成功后清掉错误：{:?}",
            s.issues()
        );
    }

    /// B4-18（D-14：R2 补充）：同版本的未知键原样保留——新版本加的设置键不升版本号，
    /// 回退到旧构建（或与归档 Electron 构建来回切）后任何一次保存都不能把它们删掉。
    #[test]
    fn same_version_unknown_keys_survive_a_save_by_an_older_build() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("settings.json");
        std::fs::write(
            &file,
            json!({
                "settingsVersion": super::CURRENT_SETTINGS_VERSION,
                "lang": "zh-CN",
                "keyFromANewerBuild": { "a": 1 },
            })
            .to_string(),
        )
        .expect("写");
        let mut s = store_in(dir.path());
        s.set(&patch(json!({"showGrave": false}))).expect("写盘");
        let v: Value =
            serde_json::from_str(&std::fs::read_to_string(&file).expect("读")).expect("json");
        assert_eq!(v["keyFromANewerBuild"], json!({ "a": 1 }), "未知键原样写回");
        assert_eq!(v["showGrave"], json!(false));
        assert!(
            s.redacted().get("keyFromANewerBuild").is_none(),
            "未知键不下发给渲染层"
        );
    }

    /// D-5（R2）：旧 settings.json 里的 `showBgSim` 照常读得进来——不影响其余键、不下发给渲染层，
    /// 而且下一次保存**不**把它当同版本未知键写回（D-14 的例外，见 `RETIRED_SETTING_KEYS`）。
    /// 老 v1 文件与 future 版本文件同样丢弃。
    #[test]
    fn retired_show_bg_sim_is_read_then_dropped() {
        for version in [None, Some(super::CURRENT_SETTINGS_VERSION), Some(99)] {
            let dir = tempfile::tempdir().expect("临时目录");
            let file = dir.path().join("settings.json");
            let mut body = json!({
                "lang": "en-US",
                "showBgSim": false,
                "showBgPanel": false,
                "keyFromANewerBuild": 1,
            });
            if let Some(v) = version {
                body["settingsVersion"] = json!(v);
            }
            std::fs::write(&file, body.to_string()).expect("写");
            let mut s = store_in(dir.path());
            assert!(!s.read_failed(), "{version:?}：旧文件照常读");
            assert_eq!(s.text("lang"), "en-US", "{version:?}：其余键不受影响");
            assert!(!s.flag("showBgPanel"), "{version:?}：用户的 false 保留");
            assert!(
                !s.raw().contains_key("showBgSim"),
                "{version:?}：不进内存设置"
            );
            assert!(
                s.redacted().get("showBgSim").is_none(),
                "{version:?}：不下发给渲染层"
            );
            s.set(&patch(json!({"showGrave": false}))).expect("写盘");
            let v: Value =
                serde_json::from_str(&std::fs::read_to_string(&file).expect("读")).expect("json");
            assert!(v.get("showBgSim").is_none(), "{version:?}：保存后不写回");
            assert_eq!(
                v["keyFromANewerBuild"],
                json!(1),
                "{version:?}：别的未知键照旧保留"
            );
        }
    }

    /// 数凭据后端写入次数的 [`FileSecretStore`] 包装（AR-11）。
    #[derive(Debug)]
    struct CountingSecrets {
        inner: FileSecretStore,
        writes: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    }

    impl super::SecretStore for CountingSecrets {
        fn backend(&self) -> &'static str {
            "counting"
        }
        fn get(&self, key: &str) -> Result<Option<String>, String> {
            self.inner.get(key)
        }
        fn set(&self, key: &str, value: &str) -> Result<(), String> {
            self.writes
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            self.inner.set(key, value)
        }
    }

    fn counting_store_in(
        dir: &std::path::Path,
    ) -> (
        SettingsStore,
        std::sync::Arc<std::sync::atomic::AtomicUsize>,
    ) {
        let writes = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let store = SettingsStore::load(
            dir.join("settings.json"),
            Box::new(CountingSecrets {
                inner: FileSecretStore::new(dir),
                writes: std::sync::Arc::clone(&writes),
            }),
            1_700_000_000_000,
        );
        (store, writes)
    }

    /// AR-11：保存设置只写 dirty 且值确实变了的密钥。以前每次 `set`（含几何合并写的 flush）
    /// 都把两个密钥整份重写进凭据管理器——Windows 上每次都是一次 `CredWriteW`，还在 `Ctx` 锁内。
    #[test]
    fn saving_settings_only_rewrites_changed_secrets() {
        use std::sync::atomic::Ordering::SeqCst;
        let dir = tempfile::tempdir().expect("临时目录");
        {
            let (mut s, _) = counting_store_in(dir.path());
            s.set(&patch(
                json!({"twitchOauth": "oauth:abc", "obsPassword": "pw"}),
            ))
            .expect("写盘");
        }
        // 重新加载：两个密钥都在凭据后端里
        let (mut s, writes) = counting_store_in(dir.path());
        assert_eq!(s.text("twitchOauth"), "oauth:abc");
        assert_eq!(writes.load(SeqCst), 0, "加载不写凭据");

        // 1. 与密钥无关的补丁：一次都不该写
        s.set(&patch(json!({"showGrave": false}))).expect("写盘");
        assert_eq!(writes.load(SeqCst), 0, "非密钥补丁重写了凭据");
        // 几何合并写的 flush 同理
        s.set_deferred(&patch(json!({"overlayPosDeck": {"x": 3, "y": 4}})));
        s.flush();
        assert_eq!(writes.load(SeqCst), 0, "几何 flush 重写了凭据");

        // 2. 密钥在补丁里但值没变：不写
        s.set(&patch(json!({"twitchOauth": "oauth:abc"})))
            .expect("写盘");
        assert_eq!(writes.load(SeqCst), 0, "值没变的密钥被重写");

        // 3. 真的变了：只写那一个
        s.set(&patch(json!({"twitchOauth": "oauth:new"})))
            .expect("写盘");
        assert_eq!(writes.load(SeqCst), 1);
        // 4. 清空：删一次；再清一次（已经是空）不再动后端
        s.set(&patch(json!({"obsPassword": ""}))).expect("写盘");
        assert_eq!(writes.load(SeqCst), 2);
        s.set(&patch(json!({"obsPassword": ""}))).expect("写盘");
        assert_eq!(writes.load(SeqCst), 2, "已空的密钥又删了一遍");

        // 落盘形态与读回都不受影响
        let v: Value = serde_json::from_str(
            &std::fs::read_to_string(dir.path().join("settings.json")).expect("读"),
        )
        .expect("合法 JSON");
        assert_eq!(v["twitchOauth"], json!("keyring:v1:twitchOauth"));
        assert_eq!(v["obsPassword"], json!(""));
        drop(s);
        let (again, _) = counting_store_in(dir.path());
        assert_eq!(again.text("twitchOauth"), "oauth:new");
        assert_eq!(again.text("obsPassword"), "");
    }

    /// IR-D-20：密钥先进凭据后端、`settings.json` 后写。文件写失败时后端要补回写入前的值——
    /// 旧实现不补偿：内存回滚到旧值、同步缓存也还是旧值，之后任何一次成功保存都判「后端里已是
    /// 这个值」而跳过重写，重启读到的是那条「保存失败」的新令牌。清空密钥同理。
    #[test]
    fn failed_settings_write_restores_the_secret_backend() {
        use super::SecretStore as _;
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("settings.json");
        {
            let mut s = store_in(dir.path());
            s.set(&patch(
                json!({"twitchOauth": "oauth:old", "obsPassword": "pw"}),
            ))
            .expect("写盘");
            // settings.json 被同名目录占住：原子写的 rename 必失败
            std::fs::remove_file(&file).expect("删文件");
            std::fs::create_dir(&file).expect("占位目录");
            assert!(s.set(&patch(json!({"twitchOauth": "oauth:new"}))).is_err());
            assert!(
                s.set(&patch(json!({"obsPassword": ""}))).is_err(),
                "清空也失败"
            );
            let backend = FileSecretStore::new(dir.path());
            assert_eq!(
                backend.get("twitchOauth").expect("读后端").as_deref(),
                Some("oauth:old"),
                "写失败后后端要补回旧值"
            );
            assert_eq!(
                backend.get("obsPassword").expect("读后端").as_deref(),
                Some("pw"),
                "清空失败后后端要补回旧值"
            );
            assert_eq!(s.text("twitchOauth"), "oauth:old", "内存已回滚");
            std::fs::remove_dir(&file).expect("移除占位");
            // 之后别的设置保存成功
            s.set(&patch(json!({"showGrave": false}))).expect("写盘");
        }
        let again = store_in(dir.path());
        assert_eq!(
            again.text("twitchOauth"),
            "oauth:old",
            "重启读到的是保存成功的值"
        );
        assert_eq!(again.text("obsPassword"), "pw");
    }

    /// 补偿写也失败的后端：第 `fail_from` 次起的 `set` 一律失败（IR-D-20）。
    #[derive(Debug)]
    struct FlakySecrets {
        inner: FileSecretStore,
        calls: std::sync::Arc<std::sync::atomic::AtomicUsize>,
        fail_from: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    }

    impl super::SecretStore for FlakySecrets {
        fn backend(&self) -> &'static str {
            "flaky"
        }
        fn get(&self, key: &str) -> Result<Option<String>, String> {
            self.inner.get(key)
        }
        fn set(&self, key: &str, value: &str) -> Result<(), String> {
            use std::sync::atomic::Ordering::SeqCst;
            let n = self.calls.fetch_add(1, SeqCst) + 1;
            if n >= self.fail_from.load(SeqCst) {
                return Err(format!("第 {n} 次写被拒"));
            }
            self.inner.set(key, value)
        }
    }

    /// IR-D-20 的兜底：补偿写也失败时，把这个密钥从同步缓存里移除，下一次成功保存按内存值重写。
    #[test]
    fn uncompensated_secret_is_rewritten_by_the_next_save() {
        use std::sync::atomic::Ordering::SeqCst;
        use std::sync::Arc;
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("settings.json");
        let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let fail_from = Arc::new(std::sync::atomic::AtomicUsize::new(usize::MAX));
        let mut s = SettingsStore::load(
            file.clone(),
            Box::new(FlakySecrets {
                inner: FileSecretStore::new(dir.path()),
                calls: Arc::clone(&calls),
                fail_from: Arc::clone(&fail_from),
            }),
            1_700_000_000_000,
        );
        s.set(&patch(json!({"twitchOauth": "oauth:old"})))
            .expect("写盘");
        std::fs::remove_file(&file).expect("删文件");
        std::fs::create_dir(&file).expect("占位目录");
        // 下一次写（新令牌）成功进后端，紧跟着的补偿写被拒
        fail_from.store(calls.load(SeqCst) + 2, SeqCst);
        assert!(s.set(&patch(json!({"twitchOauth": "oauth:new"}))).is_err());
        fail_from.store(usize::MAX, SeqCst);
        std::fs::remove_dir(&file).expect("移除占位");
        let before = calls.load(SeqCst);
        s.set(&patch(json!({"showGrave": false}))).expect("写盘");
        assert_eq!(
            calls.load(SeqCst),
            before + 1,
            "同步缓存已作废：按内存值重写一次"
        );
        drop(s);
        let again = store_in(dir.path());
        assert_eq!(again.text("twitchOauth"), "oauth:old");
    }

    /// IR-D-21（R2）：`counterModes` 里新版本新增的计数器 id，旧构建保存时原样写回。旧实现
    /// 只保住了顶层未知键：用户在新版里把某个新计数器设成 never，回退到旧版保存一次再升级回来，
    /// 该项被重置为 auto。未知 id 不进内存、不下发渲染层；本构建认识的 id 以内存值为准。
    #[test]
    fn unknown_counter_ids_survive_a_save_by_an_older_build() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("settings.json");
        let known = counter_modes_setting_value(&json!({}))
            .expect("对象")
            .as_object()
            .expect("对象")
            .keys()
            .next()
            .expect("至少一项")
            .clone();
        std::fs::write(
            &file,
            json!({
                "settingsVersion": CURRENT_SETTINGS_VERSION,
                "counterModes": {
                    &known: {"mine": "never", "opp": "always"},
                    "futureCounter": {"mine": "never", "opp": "auto"},
                },
            })
            .to_string(),
        )
        .expect("写夹具");
        let read_back = || -> Value {
            serde_json::from_str(&std::fs::read_to_string(&file).expect("读")).expect("json")
        };
        let mut s = store_in(dir.path());
        assert!(
            s.raw()["counterModes"].get("futureCounter").is_none(),
            "未知 id 不进内存"
        );
        assert!(s.redacted()["counterModes"].get("futureCounter").is_none());
        assert_eq!(
            s.raw()["counterModes"][&known],
            json!({"mine": "never", "opp": "always"})
        );

        s.set(&patch(json!({"showGrave": false}))).expect("写盘");
        let v = read_back();
        assert_eq!(
            v["counterModes"]["futureCounter"],
            json!({"mine": "never", "opp": "auto"}),
            "旧构建保存一次，新版本的计数器 id 仍在"
        );
        assert_eq!(
            v["counterModes"][&known],
            json!({"mine": "never", "opp": "always"})
        );

        // 在旧构建里改了认识的 id：以内存值为准，未知 id 照旧保留
        s.set(&patch(
            json!({"counterModes": { &known: {"mine": "auto", "opp": "auto"} }}),
        ))
        .expect("写盘");
        let v = read_back();
        assert_eq!(
            v["counterModes"][&known],
            json!({"mine": "auto", "opp": "auto"})
        );
        assert_eq!(
            v["counterModes"]["futureCounter"],
            json!({"mine": "never", "opp": "auto"})
        );

        // 再加载、再保存（往返）
        drop(s);
        let mut again = store_in(dir.path());
        again.set(&patch(json!({"showGrave": true}))).expect("写盘");
        assert_eq!(
            read_back()["counterModes"]["futureCounter"],
            json!({"mine": "never", "opp": "auto"})
        );
    }

    /// AR-11 的反面：盘上还是明文（老形态）时，第一次保存必须把它搬进凭据后端。
    #[test]
    fn plaintext_secret_on_disk_is_still_migrated_once() {
        use std::sync::atomic::Ordering::SeqCst;
        let dir = tempfile::tempdir().expect("临时目录");
        std::fs::write(
            dir.path().join("settings.json"),
            serde_json::to_string(&json!({"settingsVersion": 3, "obsPassword": "plain"}))
                .expect("序列化"),
        )
        .expect("写夹具");
        let (mut s, writes) = counting_store_in(dir.path());
        assert_eq!(writes.load(SeqCst), 1, "加载时的机会主义回写要迁明文");
        s.set(&patch(json!({"showGrave": false}))).expect("写盘");
        assert_eq!(writes.load(SeqCst), 1, "迁过之后不再重写");
    }
}
