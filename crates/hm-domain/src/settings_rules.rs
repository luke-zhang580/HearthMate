//! 设置的 schema、规整（sanitize）、迁移（migrate）、脱敏（redact）与默认值（WP-2C W2 / P2-1，
//! 自 hm-app `src/settings.rs` 下沉）。
//!
//! 落盘、密钥后端与 `SettingsStore`（读写文件、锁）留在 hm-app；hm-app 的 `settings.rs` 以
//! `pub use hm_domain::settings_rules::*;` 转出本模块，`crate::settings::…` 路径不变。TS → Rust 对照表与
//! 逐字节兼容口径见 hm-app `settings.rs` 的模块文档。
//!
//! 本 crate 不依赖 `tracing`：净化时因超限丢弃的 JSON 键由 [`oversized_json_settings`] 列出、迁移缺步由
//! [`SettingsMigrateResult::error`] 带出，都由 hm-app 记 `warn!`。

use hm_contract::types::{TURN_CHIME_VOLUME_MAX, TURN_CHIME_VOLUME_MIN};
use hm_core::types::AppSettings;
use serde_json::{Map, Value};

/* ─────────────────────────────── 常量 ─────────────────────────────── */

/// 渲染进程看到的密钥占位符（TS `shared/settingsMeta.SECRET_PLACEHOLDER`，六个 U+2022）。
pub const SECRET_PLACEHOLDER: &str = "••••••";

/// Electron safeStorage 的落盘前缀。Rust 侧改用系统凭据管理器，但**必须认得这个前缀**：
/// 老用户的 settings.json 里存的就是它（见 hm-app `SecretStore` 的迁移说明）。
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
    /// 悬浮层像素位置：带合法 `anchor`，或两轴都是 −1 的哨兵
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
    ("saveReplaySnippets", SettingKind::Bool),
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
    // r15 外审 UI2：主窗几何（隐藏键；宿主在关窗 / 退出时记、启动时按工作区夹取复位，`windows::place_main_window`）
    ("mainWinBounds", SettingKind::Bounds),
    // 用户 2026-10-11 裁定：备份占用上限（GB，0 = 不限）
    ("backupQuotaGb", SettingKind::Num),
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
    // 上限 1.4：再大两侧面板合计遮住 1080p 客户区四成以上
    ("overlayScale", 0.7, 1.4, false),
    ("overlayOpacity", 0.4, 1.0, false),
    ("overlayFontScale", 0.85, 1.3, false),
    // 上下限与 hm-ui 悬浮层提示音夹取同源（hm-contract 常量）
    (
        "turnSoundVolume",
        TURN_CHIME_VOLUME_MIN,
        TURN_CHIME_VOLUME_MAX,
        false,
    ),
    ("httpOverlayPort", 1024.0, 65535.0, true),
    ("skinBgMask", 0.3, 0.9, false),
    ("skinBgBlur", 0.0, 20.0, false),
    ("onboardingStep", 0.0, 5.0, true),
    ("overlayHintsSeen", 0.0, 9.0, true),
    // 备份占用上限（GB）：0 = 不限，上限 200；步长 0.5 只在设置页控件上（宿主不按步长取整）
    ("backupQuotaGb", 0.0, 200.0, false),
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
        _ => return None,
    })
}

/// `kind: 'str'` 里那几个走白名单的键（TS 由 `cloudSlices.parse*` 负责）。
///
/// hm-app 的设置页元数据（`settings/ui_schema.rs` 取下拉选项值）也用它，下沉后跨 crate 调用，故为 `pub`。
pub fn str_whitelist(key: &str) -> Option<&'static [&'static str]> {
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
pub fn setting_json_max_bytes(key: &str) -> usize {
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

/// 像素位置（`OverlayPixelPos`）的净化：`x` / `y` 须是有限数，且带合法的 `anchor`（WP-3A · D-7，锚边 + 比例），
/// 或两轴都是 −1 的哨兵（用缺省落位）；不满足的整项非法。
fn sanitize_pixel_pos(value: &Value) -> Option<Value> {
    let x = finite_num(value.get("x"))?;
    let y = finite_num(value.get("y"))?;
    let mut out = serde_json::json!({
        "x": setting_num_value(x),
        "y": setting_num_value(y),
    });
    match value.get("anchor").and_then(sanitize_overlay_anchor) {
        Some(anchor) => out["anchor"] = anchor,
        None if x == -1.0 && y == -1.0 => {}
        None => return None,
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
///    `4.0` 反序列化直接报 `invalid type: floating point`，hm-app `SettingsStore::typed` 整份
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
    let decoded = percent_decode(trimmed)?;
    // 路径穿越与 UNC（file://host/share、file:////host、%2F%2Fhost）一律拒绝
    let path_part = &decoded["file://".len()..];
    if decoded.contains("..")
        || !rest.starts_with('/')
        || path_part.replace('\\', "/").starts_with("//")
    {
        return None;
    }
    decoded.contains("/skins/").then(|| Value::from(trimmed))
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
/// 超限只丢这一个键、补丁其余照写；不静默丢弃——本 crate 不依赖 `tracing`，超限键由
/// [`oversized_json_settings`] 列出，hm-app 的净化外壳据此记一条 `warn!`。
fn sanitize_setting_json(key: &str, value: &Value) -> Option<Value> {
    let s = value.as_str()?;
    let max = setting_json_max_bytes(key);
    if s.len() > max {
        return None;
    }
    let text = if s.trim().is_empty() { "{}" } else { s.trim() };
    let parsed: Value = serde_json::from_str(text).ok()?;
    parsed.is_object().then(|| Value::from(text))
}

/// 净化时会因超过体积上限（[`setting_json_max_bytes`]，按 UTF-8 字节）被丢弃的 JSON 文本键：
/// `(键, 上限, 实际字节数)`（IR-G1c-09）。本 crate 不依赖 `tracing`，由 hm-app 的
/// `sanitize_settings_patch` / `sanitize_stored_settings` 外壳据此记 `warn!`。
#[must_use]
pub fn oversized_json_settings(raw: &Value) -> Vec<(&str, usize, usize)> {
    let Some(obj) = raw.as_object() else {
        return Vec::new();
    };
    obj.iter()
        .filter(|(key, _)| setting_kind(key) == Some(SettingKind::Json))
        .filter_map(|(key, value)| {
            let len = value.as_str()?.len();
            let max = setting_json_max_bytes(key);
            (len > max).then_some((key.as_str(), max, len))
        })
        .collect()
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
/// hm-app `SettingsStore` 里、落盘时并回（[`merge_unknown_counter_modes`]）。只收对象形态的项。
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
/// 边界口径与日志脱敏共用 [`crate::text::url_userinfo_at`]（IR-D-18 / IR-D-18-r1）：记号到第一个
/// 空白为止，密码里含 `/`、`?`、`#`、`@` 时按它的三级判据延伸到真正的 userinfo 结尾——旧实现在第一个
/// `/?#` 处截 authority，`http://bob:p#ss@proxy:8080` 的密码明文写进 settings.json、下发渲染层、带进诊断包。
fn url_userinfo_span(url: &str) -> Option<(usize, usize)> {
    let start = url.find("://").map_or(0, |p| p + 3);
    let limit = url[start..]
        .find(char::is_whitespace)
        .map_or(url.len(), |i| start + i);
    crate::text::url_userinfo_at(url, start, limit).map(|at| (start, at + 1))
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
/// （U2，hm-app `SettingsStore::click_through_locked`），「锁定鼠标穿透」的勾选跟着变。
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

/// 登录项是否需要改写（TS `autoLaunchNeedsWrite`）：值没变就别写注册表 Run 项。生产路径在 hm-app 的自启写入里
/// 直接比，这里只留给对位用例（WP-2C W2：下沉后进 dead-pub-fns 计数，故只在测试里编）。
#[cfg(test)]
#[must_use]
pub(crate) fn auto_launch_needs_write(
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
/// - `overlayEngine`：r14 的 WASM 悬浮层试用开关（`ts` / `wasm`，只能手改 settings.json）。r15 起悬浮层与独立面板
///   恒为 hm-ui，开关连同契约 `OverlayEngine`、TS 悬浮层一并删除（U1 一步到位）；r14 起每次落盘都写过它，这里点名丢弃。
pub const RETIRED_SETTING_KEYS: &[&str] = &["showBgSim", "overlayEngine"];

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
                // 本 crate 不依赖 tracing：缺步经 `error` 带出，由 hm-app 的 `SettingsStore::load` 记 warn!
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
/// 生效（hm-app `SettingsStore::load` 的 `fresh`），随首次回写落盘，此后就是普通的用户值。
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
    use super::{
        auto_launch_login_settings, auto_launch_needs_write, clamp_setting_num,
        collect_unknown_settings, counter_modes_setting_value, default_settings_map,
        hs_path_shape_valid, migrate_stored_settings, normalize_lang, overlay_setting_key_writable,
        read_settings_version, redact_settings, restrict_settings_patch_to_overlay_keys,
        sanitize_hs_path, sanitize_ratio_pos, sanitize_settings_patch, sanitize_stored_settings,
        settings_patch_is_geometry_only, win32_normalize, LoginItemSettings,
        CURRENT_SETTINGS_VERSION, SECRET_PLACEHOLDER, SETTING_SCHEMA,
    };
    use serde_json::{json, Map, Value};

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
            "overlayPosDeck": { "x": 12.0, "y": 340.0, "anchor": { "h": "left", "x": 0.0, "y": 0.31481 } },
            "overlaySizeDeck": { "w": 1280.0, "h": 800.0 },
            "extraWinDeckBounds": { "x": 1.0, "y": 2.0, "w": 300.0, "h": 400.0 },
            "overlayPosStreamerMask": { "x": -1.0, "y": -1.0 },
        }));
        let text =
            serde_json::to_string(&serde_json::Value::Object(patch.clone())).expect("序列化");
        assert!(!text.contains(".0"), "几何分量不许出现浮点尾巴：{text}");
        assert!(patch["overlayPosDeck"]["x"].is_i64(), "{patch:?}");
        assert!(patch["overlayPosDeck"]["anchor"]["x"].is_i64(), "{patch:?}");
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

    /// WP-3A（D-7）：带合法 `anchor`（锚边 + 比例）的像素位置原样留下；两轴 −1 的哨兵照收。
    #[test]
    fn pixel_pos_keeps_a_valid_anchor_or_the_sentinel() {
        let clean = super::sanitize_settings_patch(&serde_json::json!({
            "overlayPosDeck": { "x": 1612.0, "y": 110, "anchor": { "h": "right", "x": 0.01458, "y": 0.10185 } },
            "overlayPosMulligan": { "x": 300, "y": 40, "anchor": { "h": "center", "x": -0.25, "y": 0.0 } },
            "overlayPosOpp": { "x": -1, "y": -1, "anchor": { "h": "left", "x": 0.05, "y": 0.1 } },
            "overlayPosBg": { "x": -1.0, "y": -1.0 },
            "overlayPosArena": { "x": -1, "y": -1, "anchor": { "h": "top", "x": 0.1, "y": 0.1 } },
        }));
        assert_eq!(
            clean["overlayPosDeck"],
            serde_json::json!({ "x": 1612, "y": 110, "anchor": { "h": "right", "x": 0.01458, "y": 0.10185 } })
        );
        // center 允许负偏移；整值落成整数
        assert_eq!(
            clean["overlayPosMulligan"]["anchor"],
            serde_json::json!({ "h": "center", "x": -0.25, "y": 0 })
        );
        assert!(clean["overlayPosMulligan"]["anchor"]["y"].is_i64());
        // 锚点合法时 x / y 是不是哨兵都照留
        assert_eq!(
            clean["overlayPosOpp"],
            serde_json::json!({ "x": -1, "y": -1, "anchor": { "h": "left", "x": 0.05, "y": 0.1 } })
        );
        // 两轴哨兵（复位 / 出厂值）照收，附带的坏锚点丢掉
        for key in ["overlayPosBg", "overlayPosArena"] {
            assert_eq!(clean[key], serde_json::json!({ "x": -1, "y": -1 }), "{key}");
        }
    }

    /// E-Q6：没有合法锚点的像素位置（D-7 之前只存像素、锚点越界 / 未知锚边 / 形状不对、单轴哨兵）整项非法——
    /// 读盘时丢掉该键、回落出厂哨兵（落位用缺省），IPC 写入时不落。
    #[test]
    fn pixel_pos_without_a_valid_anchor_falls_back_to_the_sentinel() {
        let bad = serde_json::json!({
            "overlayPosDeck": { "x": 900, "y": 120 },
            "overlayPosOpp": { "x": 28, "y": 110, "anchor": { "h": "left", "x": 1.5, "y": 0.1 } },
            "overlayPosBg": { "x": 28, "y": 110, "anchor": { "h": "top", "x": 0.1, "y": 0.1 } },
            "overlayPosArena": { "x": 5, "y": 6, "anchor": "right" },
            "overlayPosOppHandMarkers": { "x": 5, "y": 6, "anchor": { "h": "center", "x": 3, "y": 0 } },
            "overlayPosMulligan": { "x": -1, "y": 40 },
        });
        let stored = super::sanitize_stored_settings(&bad);
        assert!(stored.is_empty(), "{stored:?}");
        let patch = super::sanitize_settings_patch(&bad);
        assert!(patch.is_empty(), "{patch:?}");
        let mut merged = super::default_settings_map();
        merged.extend(stored);
        for key in bad.as_object().expect("夹具").keys() {
            let pos = &merged[key.as_str()];
            assert_eq!(
                (pos["x"].as_f64(), pos["y"].as_f64()),
                (Some(-1.0), Some(-1.0)),
                "{key} 没回落出厂哨兵：{pos}"
            );
            assert!(pos.get("anchor").is_none(), "{key}：{pos}");
            assert_eq!(
                super::sanitize_pixel_pos(pos).as_ref(),
                Some(&serde_json::json!({ "x": -1, "y": -1 })),
                "{key} 的出厂值本身要合法"
            );
        }
        // 锚点合法但缺 x / y：同样非法
        let no_xy = super::sanitize_settings_patch(&serde_json::json!({
            "overlayPosDeck": { "anchor": { "h": "right", "x": 0.01458, "y": 0.10185 } },
        }));
        assert!(no_xy.is_empty(), "{no_xy:?}");
    }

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
        // 旧上限 1.6 存下的值读盘、写入时都钳到 1.4
        assert_eq!(
            sanitize_stored_settings(&json!({"overlayScale": 1.6}))["overlayScale"],
            json!(1.4)
        );
        assert_eq!(
            patch(json!({"overlayScale": 1.5}))["overlayScale"],
            json!(1.4)
        );
    }

    /// 回合提示音量的上下限单一来源在 hm-contract（hm-ui 悬浮层提示音夹取引用同一对常量）；值本身不变（0.1 / 1）。
    #[test]
    fn turn_sound_volume_range_is_shared_with_overlay_chime() {
        use hm_contract::types::{TURN_CHIME_VOLUME_MAX, TURN_CHIME_VOLUME_MIN};
        assert_eq!((TURN_CHIME_VOLUME_MIN, TURN_CHIME_VOLUME_MAX), (0.1, 1.0));
        assert_eq!(
            clamp_setting_num("turnSoundVolume", &json!(0)),
            Some(TURN_CHIME_VOLUME_MIN)
        );
        assert_eq!(
            clamp_setting_num("turnSoundVolume", &json!(3)),
            Some(TURN_CHIME_VOLUME_MAX)
        );
        assert_eq!(clamp_setting_num("turnSoundVolume", &json!(0.5)), Some(0.5));
    }

    #[test]
    fn positions_and_bounds_keep_only_expected_fields() {
        let p = patch(json!({"overlayPosDeck": {
            "x": 5, "y": 6, "evil": 7, "anchor": {"h": "left", "x": 0, "y": 0, "evil": 8}
        }}));
        assert_eq!(
            p["overlayPosDeck"],
            json!({"x": 5, "y": 6, "anchor": {"h": "left", "x": 0, "y": 0}})
        );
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
        // UNC 拒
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

    /// `file://C:/…`（少一个斜杠）不以 `/` 开头，与 UNC 同样非法：写入不落，读盘丢键、回落出厂空串（不显示底图）。
    /// `file:///C:/…` 照常。
    #[test]
    fn two_slash_drive_bg_image_falls_back_to_empty() {
        for bad in [
            "file://C:/u/skins/current/a.png",
            "file://C:/Users/%E8%93%9D/skins/current/bg-1.png",
        ] {
            assert!(patch(json!({ "skinBgImage": bad })).is_empty(), "{bad}");
            let stored = sanitize_stored_settings(&json!({ "skinBgImage": bad }));
            assert!(!stored.contains_key("skinBgImage"), "{bad}");
            let mut merged = default_settings_map();
            merged.extend(stored);
            assert_eq!(merged["skinBgImage"], json!(""), "{bad}");
        }
        let good = "file:///C:/Users/%E8%93%9D/skins/current/bg-1.png";
        assert_eq!(
            sanitize_stored_settings(&json!({ "skinBgImage": good }))["skinBgImage"],
            json!(good)
        );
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

    #[test]
    fn geometry_only_detection() {
        let pos = json!({"x":1,"y":2,"anchor":{"h":"left","x":0,"y":0}});
        assert!(settings_patch_is_geometry_only(&patch(
            json!({"overlayPosDeck": pos})
        )));
        assert!(settings_patch_is_geometry_only(&patch(json!({
            "overlaySizeDeck":{"w":1,"h":2}, "extraWinArenaBounds":{"x":0,"y":0,"w":1,"h":1}
        }))));
        assert!(!settings_patch_is_geometry_only(&patch(json!({
            "overlayPosDeck": pos, "lang":"en-US"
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

    /// IR-G1c-09：超限只丢这一个键，清单交 hm-app 记 warn!；非 JSON 类键再长也不进清单。
    #[test]
    fn oversized_json_settings_lists_only_dropped_json_keys() {
        let big = "x".repeat(16 * 1024 + 1);
        let raw = json!({
            "prevSettingsSnapshot": big,
            "skinAdvancedJson": "{}",
            "showGrave": false,
            "hsPath": "y".repeat(20_000),
        });
        assert_eq!(
            super::oversized_json_settings(&raw),
            vec![("prevSettingsSnapshot", 16 * 1024, 16 * 1024 + 1)]
        );
        assert!(super::oversized_json_settings(&json!([])).is_empty());
    }
}
