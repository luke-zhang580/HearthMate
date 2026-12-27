//! 设置的 schema、规整（sanitize）、脱敏（redact）与默认值。
//!
//! 落盘、密钥后端与 `SettingsStore`（读写文件、锁）由 hm-app 负责；调用方直接引用本模块的规则。
//!
//! 本 crate 不依赖 `tracing`：净化时因超限丢弃的 JSON 键由 [`oversized_json_settings`] 列出，由 hm-app 记 `warn!`。

use hm_contract::settings_guard::overlay_setting_allowed;
use hm_contract::types::AppSettings;
use hm_contract::types::{OverlayAnchor, TURN_CHIME_VOLUME_MAX, TURN_CHIME_VOLUME_MIN};
use serde::Deserialize;
use serde_json::{Map, Value};

/* ─────────────────────────────── 常量 ─────────────────────────────── */

/// 渲染层看到的密钥占位（六个 U+2022）：定义在 [`hm_contract::settings_guard`]，界面保存后回显的与这里丢弃的是同一份。
pub use hm_contract::settings_guard::SECRET_PLACEHOLDER;

/// settings.json 里的密钥占位：真值在系统凭据管理器里。盘上的密钥值只有空串与这种占位两种形态。
pub const KEYRING_SECRET_PREFIX: &str = "keyring:v1:";

/// 两个密钥键。
pub const SECRET_KEYS: [&str; 2] = ["obsPassword", "twitchOauth"];

/// 当前写入磁盘的版本，也是读盘唯一认的版本（[`stored_settings_version_is_current`]）。
pub use hm_contract::types::CURRENT_SETTINGS_VERSION;

/// 高频几何写入的合并窗口（M6）。
pub const SETTINGS_WRITE_DEBOUNCE_MS: u64 = 400;

/// settings.json 存在但 I/O 读失败时拒绝一切落盘的错误标识。
pub const SETTINGS_LOAD_FAILED: &str = "settings load failed; refusing to overwrite settings.json";

pub const MAX_SETTING_STR_LEN: usize = 4096;
pub const MAX_SETTING_NUM: f64 = 1e9;

/// 支持的语言白名单。lang 参与文件名拼接，必须严格枚举。
pub const SUPPORTED_LANGS: [&str; 2] = ["zh-CN", "en-US"];
/// 默认语言标签。
pub const DEFAULT_LANG: &str = "zh-CN";

/// 归一化语言值：白名单内原样返回，其余（含穿越串）回退默认语言。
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

/// 设置键的校验类别。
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
    /// 字符串 id 列表（战棋置顶 cardId / 种族名），见 [`sanitize_setting_id_list`]
    IdList,
}

/// `set-setting` 白名单：AppSettings 全键 → 校验类别（按登记顺序）。
///
/// 这张表是唯一登记面：不在表里的键在净化时被丢弃（读盘时也一样，下次落盘不再写出）。
pub const SETTING_SCHEMA: &[(&str, SettingKind)] = &[
    ("lang", SettingKind::Lang),
    ("overlayEnabled", SettingKind::Bool),
    ("overlayPreview", SettingKind::Bool),
    ("overlayScale", SettingKind::Num),
    ("overlayOpacity", SettingKind::Num),
    ("overlayFontScale", SettingKind::Num),
    ("clickThroughLocked", SettingKind::Bool),
    (hm_contract::hotkey::POOL_HOLD_SETTING, SettingKind::Str),
    ("showOpponentPanel", SettingKind::Bool),
    ("showSecrets", SettingKind::Bool),
    ("showOppHandMarkers", SettingKind::Bool),
    ("showCounters", SettingKind::Bool),
    ("overlayCountersLayout", SettingKind::Enum),
    ("overlayCountersHubScale", SettingKind::Num),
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
    ("overlayPosArenaDeck", SettingKind::PosPx),
    ("overlayPosMulligan", SettingKind::PosPx),
    ("overlayPosOppHandMarkers", SettingKind::PosPx),
    ("overlayPosCountersHub", SettingKind::PosPx),
    ("overlayPosSecretCands", SettingKind::PosPx),
    ("overlayPosDiscover", SettingKind::PosPx),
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
    // 战棋随从 / 种族置顶
    ("bgPinnedMinions", SettingKind::IdList),
    ("bgPinnedRaces", SettingKind::IdList),
    ("bgPinnedTiers", SettingKind::IdList),
    ("bgPinnedMechanics", SettingKind::IdList),
    ("bgPinsRemember", SettingKind::Bool),
    ("bgShopHighlightGolden", SettingKind::Bool),
    ("bgShopSuggestCards", SettingKind::Bool),
    ("bgShopSuggestTribes", SettingKind::Bool),
    ("settingsVersion", SettingKind::Version),
    // 国服官网卡库兜底（缺省关）
    ("cnCardsFallback", SettingKind::Bool),
    // 主窗几何（隐藏键；宿主在关窗 / 退出时记、启动时按工作区夹取复位，`windows::place_main_window`）
    ("mainWinBounds", SettingKind::Bounds),
    // 用户 2026-10-11 裁定：备份占用上限（GB，0 = 不限）
    ("backupQuotaGb", SettingKind::Num),
    // Round 10：拼装排序、留牌驻留与多维切片、竞技场侧栏候选、战场登场序、手牌/牌库指示器
    ("assemblePoolSort", SettingKind::Enum),
    ("mulliganLingerMode", SettingKind::Enum),
    ("mulliganCoinFilter", SettingKind::Enum),
    ("mulliganOppFilter", SettingKind::Enum),
    ("mulliganDataSource", SettingKind::Enum),
    ("arenaShowCurrentOptions", SettingKind::Bool),
    ("showBoardPlayOrder", SettingKind::Bool),
    ("overlayShowStatsChange", SettingKind::Bool),
    ("overlayShowPlaguesOnTop", SettingKind::Bool),
    ("sortHandByZoneOrder", SettingKind::Bool),
    // Round 11：竞技场对手推测传说卡牌包（collapsed / expanded / off）
    ("oppShowArenaLegendaryBuckets", SettingKind::Enum),
];

/// 键 → kind；未登记返回 `None`。
#[must_use]
pub fn setting_kind(key: &str) -> Option<SettingKind> {
    SETTING_SCHEMA
        .iter()
        .find(|(k, _)| *k == key)
        .map(|(_, v)| *v)
}

/// 数值设置的语义范围：`(min, max, integer)`。
///
/// 越界的**有限数** clamp 进范围而非拒绝：拒绝会静默回退默认值、丢掉用户 / 磁盘意图；
/// NaN / Infinity / 非数值仍整体丢弃（类型错误没有可挽救的意图）。
pub const SETTING_NUM_RANGES: &[(&str, f64, f64, bool)] = &[
    // 上限 1.4：再大两侧面板合计遮住 1080p 客户区四成以上
    ("overlayScale", 0.7, 1.4, false),
    ("overlayCountersHubScale", 0.7, 1.4, false),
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

/// enum 键的合法值表。
#[must_use]
pub fn setting_enum_values(key: &str) -> Option<&'static [&'static str]> {
    Some(match key {
        "skinBase" => &["dark", "light", "auto"],
        "skinBgMode" => &["color", "image"],
        "skinBgFit" => &["cover", "contain", "tile"],
        // 代理模式白名单
        "proxyMode" => &["system", "direct", "manual"],
        "skinClassScheme" => &["wow", "frame"],
        "skinSemanticScheme" => &["default", "deuteranopia", "tritanopia", "high-contrast"],
        "uiMode" => &["normal", "expert"],
        "overlayCountersLayout" => &["panel", "hub", "both"],
        "assemblePoolSort" => &["appearance", "pickRate"],
        "mulliganLingerMode" => &["off", "5", "10", "persist"],
        "mulliganCoinFilter" => &["auto", "all", "play", "coin"],
        "mulliganOppFilter" => &["current", "all"],
        "mulliganDataSource" => &["both", "community", "personal"],
        "oppShowArenaLegendaryBuckets" => &["collapsed", "expanded", "off"],
        _ => return None,
    })
}

/// `kind: 'str'` 里那几个走白名单的键。
///
/// 同 crate 的 `settings_ui_schema::option_values` 也从这里读取下拉选项白名单。
pub fn str_whitelist(key: &str) -> Option<&'static [&'static str]> {
    Some(match key {
        "constructedRank" => &["legend-diamond", "legend"],
        "constructedTime" => &["last-patch", "past-seven", "past-three"],
        "bgMmrSlice" => &["mmr-100"],
        "bgTimeSlice" => &["last-patch", "past-seven", "past-three"],
        // 竞技场时间窗与构筑拼写不同：past-3 而非 past-three。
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

/// JSON 文本键的体积上限。
pub fn setting_json_max_bytes(key: &str) -> usize {
    match key {
        "skinAdvancedJson" => hm_contract::skin::MAX_SKIN_JSON_BYTES,
        _ => hm_contract::prev_settings::PREV_SETTINGS_SNAPSHOT_MAX_BYTES,
    }
}

/* ─────────────────────────────── 净化 ─────────────────────────────── */

fn finite_num(v: Option<&Value>) -> Option<f64> {
    let n = v?.as_f64()?;
    (n.is_finite() && n.abs() <= MAX_SETTING_NUM).then_some(n)
}

/// 像素位置（`OverlayPixelPos`）的净化：`x` / `y` 须是有限数，且带合法的 `anchor`（锚边 + 比例），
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

/// `OverlayAnchor`：按契约类型解出锚边与两轴比例，数值域走 [`OverlayAnchor::is_valid`]（悬浮层落位读锚点用的同一份）；
/// 不是对象、缺字段、锚边不是字符串或不认识、越界的整项非法。只写回 `h` / `x` / `y` 三键，整值落成整数。
#[must_use]
pub fn sanitize_overlay_anchor(value: &Value) -> Option<Value> {
    // serde 解枚举时单键对象（`{"left": null}`）也算单元变体，锚边得先判是字符串
    if !value.is_object() || !value.get("h").is_some_and(Value::is_string) {
        return None;
    }
    let anchor = OverlayAnchor::deserialize(value)
        .ok()
        .filter(OverlayAnchor::is_valid)?;
    Some(serde_json::json!({
        "h": anchor.h,
        "x": setting_num_value(anchor.x),
        "y": setting_num_value(anchor.y),
    }))
}

/// 数值设置净化。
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
/// **整值必须写成整数**：`Value::from(4.0_f64)` 出 `4.0`，而 `AppSettings` 里 `httpOverlayPort` /
/// `onboardingStep` / `overlayHintsSeen` 是 `i64`，`4.0` 反序列化直接报 `invalid type: floating point`，
/// hm-app `SettingsStore::typed` 整份回落出厂值——追踪器会拿着一份假设置跑（引擎装配时真实发生过）。
#[must_use]
fn setting_num_value(n: f64) -> Value {
    if n.is_finite() && n.fract() == 0.0 && n.abs() <= MAX_SETTING_NUM {
        return Value::from(n as i64);
    }
    Value::from(n)
}

/// 比例位置：0≤x,y≤1，或整体哨兵 (-1,-1)；其余拒收。
#[must_use]
pub fn sanitize_ratio_pos(value: &Value) -> Option<Value> {
    let x = finite_num(value.get("x"))?;
    let y = finite_num(value.get("y"))?;
    // 整值（含哨兵 -1）使用 JS `JSON.stringify` 的整数写法。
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

/// 炉石安装目录**形状**校验（只收本地盘符绝对路径，拒 UNC 与 device 路径；空串表示自动探测）：定义在
/// [`hm_contract::settings_guard`]，设置页即时校验调同一份。
pub use hm_contract::settings_guard::hs_path_shape_valid;

/// 安装目录净化：形状校验 + `path.win32.normalize`。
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

/// 随包只读图片：`asset:<file>`。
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

/// 图片路径：`asset:` / userData 下 `skins` 的 `file://` / 空串。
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
    // 路径穿越、UNC（file://host/share、file:////host、%2F%2Fhost）、NUL 与非绝对路径由形状关一律拒绝
    let path = crate::text::decode_file_url(trimmed)?;
    path.to_str()
        .is_some_and(|p| p.contains("/skins/"))
        .then(|| Value::from(trimmed))
}

/// JSON 文本键：必须可解析且顶层是对象，受体积上限约束。
///
/// 上限按 **UTF-8 字节**计。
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
/// `(键, 上限, 实际字节数)`。本 crate 不依赖 `tracing`，由 hm-app 的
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

/// id 列表（战棋置顶）：只收 `[A-Za-z0-9_]{1,64}` 的字符串，去重保序，最多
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
/// 规则只在 [`hm_core::counters::sanitize_counter_modes`] 一份（`counters` 金标对拍的就是它），
/// 这里只把它的结果序列化成设置值。原先本 crate 另抄了一份遍历 `default_counter_modes()` 序列化键的
/// 实现，生产走这份、金标护那份，改哪一份另一份都照样绿。
#[must_use]
pub fn counter_modes_setting_value(value: &Value) -> Option<Value> {
    let modes = hm_core::counters::sanitize_counter_modes(Some(value))?;
    Some(serde_json::to_value(modes).expect("计数器模式表的键是字符串、值是枚举"))
}

/// 设置补丁净化的核心。
///
/// `drop_secret_placeholders = true` 即 IPC 路径：额外丢弃等于 [`SECRET_PLACEHOLDER`] 的密钥值
/// （设置页回显值防覆盖），并拒绝渲染层改写 `settingsVersion`。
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
                    // 代理规则不带凭据（hm-data 丢掉 userinfo，认证代理回 407），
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
                } else if key == hm_contract::hotkey::POOL_HOLD_SETTING {
                    value
                        .as_str()
                        .filter(|s| s.len() <= MAX_SETTING_STR_LEN)
                        .map(str::trim)
                        .filter(|s| {
                            s.is_empty() || hm_contract::hotkey::PoolHoldBinding::parse(s).is_some()
                        })
                        .map(Value::from)
                } else if SETTINGS_HOTKEY_KEYS.contains(&key.as_str()) {
                    // 与注册前同一道归一（去首尾空白）
                    value
                        .as_str()
                        .filter(|s| s.len() <= MAX_SETTING_STR_LEN)
                        .map(|s| Value::from(crate::policy::normalize_hotkey_accel(s)))
                } else if !drop_secret_placeholders && SECRET_KEYS.contains(&key.as_str()) {
                    // 盘上只认空串与 `keyring:v1:` 占位，明文也是非法值；占位与键名对不对得上由 hm-app 加载时核对
                    value
                        .as_str()
                        .filter(|s| {
                            s.is_empty()
                                || (s.starts_with(KEYRING_SECRET_PREFIX)
                                    && s.len() <= MAX_SETTING_STR_LEN)
                        })
                        .map(Value::from)
                } else {
                    value
                        .as_str()
                        .filter(|s| s.len() <= MAX_SETTING_STR_LEN)
                        .map(Value::from)
                }
            }
            // 几何四项的分量同样走 `setting_num_value`：窗口位置 / 尺寸几乎全是整值，与其他数值同一种落盘写法。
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
                    // 独立面板的物理左上角（混合 DPI 下重启复位到原屏）：两项都合法才留，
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
            // 版本只由宿主写：IPC 补丁一律丢弃；磁盘只认当前版本
            SettingKind::Version => (!drop_secret_placeholders
                && value.as_i64() == Some(CURRENT_SETTINGS_VERSION))
            .then(|| Value::from(CURRENT_SETTINGS_VERSION)),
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

/// IPC 层设置补丁净化。
#[must_use]
pub fn sanitize_settings_patch(raw: &Value) -> Map<String, Value> {
    sanitize_settings(raw, true)
}

/// 磁盘设置加载的净化。
#[must_use]
pub fn sanitize_stored_settings(raw: &Value) -> Map<String, Value> {
    sanitize_settings(raw, false)
}

/// 广播给渲染层的设置：密钥换成占位符，空密钥保持空串。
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
/// 边界口径与日志脱敏共用 [`crate::text::url_userinfo_at`]：记号到第一个
/// 空白为止，密码里含 `/`、`?`、`#`、`@` 时按它的三级判据延伸到真正的 userinfo 结尾——旧实现在第一个
/// `/?#` 处截 authority，`http://bob:p#ss@proxy:8080` 的密码明文写进 settings.json、下发渲染层、带进诊断包。
fn url_userinfo_span(url: &str) -> Option<(usize, usize)> {
    let start = url.find("://").map_or(0, |p| p + 3);
    let limit = url[start..]
        .find(char::is_whitespace)
        .map_or(url.len(), |i| start + i);
    crate::text::url_userinfo_at(url, start, limit).map(|at| (start, at + 1))
}

/// 剥掉 URL 里的账号密码：`http://user:pass@proxy:8080` → `http://proxy:8080`。
#[must_use]
pub fn strip_url_userinfo(url: &str) -> String {
    match url_userinfo_span(url) {
        Some((a, b)) => format!("{}{}", &url[..a], &url[b..]),
        None => url.to_string(),
    }
}

/// 账号密码打码：`ws://bob:pw@host` → `ws://***@host`；没有 userinfo 原样返回。
#[must_use]
pub fn mask_url_userinfo(url: &str) -> String {
    match url_userinfo_span(url) {
        Some((a, b)) => format!("{}***@{}", &url[..a], &url[b..]),
        None => url.to_string(),
    }
}

/// 诊断包里的设置：在 [`redact_settings`] 之上，对 `proxyUrl` / `obsUrl` 的 userinfo 打码。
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

/// 非主窗角色的 `set-setting` 补丁：只保留悬浮层可写键（[`overlay_setting_allowed`]），其余静默丢弃
/// （悬浮层发命令前按同一份白名单先滤，与宿主入口检查构成纵深）。
#[must_use]
pub fn restrict_settings_patch_to_overlay_keys(raw: &Value) -> Value {
    let mut out = Map::new();
    if let Some(obj) = raw.as_object() {
        for (k, v) in obj {
            if overlay_setting_allowed(k) {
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

/// 补丁是否包含给定键集合中的任意一项。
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
/// 托盘两项的耦合：`trayResident = false` 时托盘不建，`minimizeToTray = true` 会让关窗把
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
/// 网络组：代理两项 + 国服官网卡库兜底（同走 `ApplyProxy`，`Stores::apply_proxy` 一并同步开关）。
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

/// 登录项目标值。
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

/* ─────────────────────────────── 版本 ─────────────────────────────── */

/// 读盘时整份文件是不是当前格式：`settingsVersion` 必须正好是 [`CURRENT_SETTINGS_VERSION`]。缺键、旧版本、
/// 未来版本、非整数都不是——hm-app 读盘时按坏档处理（改名留底、按出厂值运行）。
#[must_use]
pub fn stored_settings_version_is_current(raw: &Map<String, Value>) -> bool {
    raw.get("settingsVersion").and_then(Value::as_i64) == Some(CURRENT_SETTINGS_VERSION)
}

/// `AppSettings::default()` 的 JSON 对象形态。
///
/// `lang` 由调用方按系统 locale 覆盖。
#[must_use]
pub fn default_settings_map() -> Map<String, Value> {
    // 给空表会让所有键都成未知键，所以这里宁可失败得响亮
    let value = serde_json::to_value(AppSettings::default())
        .expect("AppSettings 的字段都是可序列化的具名类型");
    let Value::Object(map) = value else {
        unreachable!("具名字段的结构体序列化成 JSON 对象");
    };
    map
}

/// 系统 locale → 默认语言。
#[must_use]
pub fn default_lang_for_locale(os_locale: &str) -> &'static str {
    hm_contract::types::Lang::from_tag(os_locale).tag()
}

#[cfg(test)]
mod tests {
    use super::setting_num_value;
    use super::{
        auto_launch_login_settings, clamp_setting_num, counter_modes_setting_value,
        default_lang_for_locale, default_settings_map, normalize_lang, redact_settings,
        restrict_settings_patch_to_overlay_keys, sanitize_hs_path, sanitize_ratio_pos,
        sanitize_settings_patch, sanitize_stored_settings, setting_enum_values,
        settings_patch_is_geometry_only, stored_settings_version_is_current, str_whitelist,
        win32_normalize, AppSettings, LoginItemSettings, CURRENT_SETTINGS_VERSION,
        SECRET_PLACEHOLDER, SETTING_SCHEMA, SUPPORTED_LANGS,
    };
    use hm_contract::types::{
        ArenaTimeSlice, BgMmrSlice, BgTimeSlice, ConstructedRankSlice, ConstructedTimeSlice, Lang,
        ProxyMode, SkinBase, SkinBgFit, SkinBgMode, SkinClassScheme, SkinSemanticScheme, UiMode,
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

    /// 独立面板几何的物理左上角（`px` / `py`）随逻辑四项一起留下（整像素）；只给一半、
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

    /// 几何四项（PosPx / PosRatio / Size / Bounds）的分量同样不许落成 `12.0`：与其他数值同一种
    /// 落盘写法，整值写成整数（见 `setting_num_value`）。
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

    /// 带合法 `anchor`（锚边 + 比例）的像素位置原样留下；两轴 −1 的哨兵照收。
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

    /// 没有合法锚点的像素位置（仅含像素而没有锚点、锚点越界 / 未知锚边 / 形状不对、单轴哨兵）整项非法——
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

    /// 锚点按契约类型解出后判数值域：数组写法（结构体的 serde 解码也认）照旧不收，多余的键不写回。
    #[test]
    fn overlay_anchor_needs_an_object_and_keeps_three_keys() {
        assert_eq!(
            super::sanitize_overlay_anchor(&json!(["left", 0.5, 0.5])),
            None
        );
        assert_eq!(
            super::sanitize_overlay_anchor(&json!({ "h": "left", "x": 0.5, "y": 1, "w": 3 })),
            Some(json!({ "h": "left", "x": 0.5, "y": 1 }))
        );
        assert_eq!(
            super::sanitize_overlay_anchor(&json!({ "h": "center", "x": -2, "y": 0.5 })),
            Some(json!({ "h": "center", "x": -2, "y": 0.5 }))
        );
        assert_eq!(
            super::sanitize_overlay_anchor(&json!({ "h": "Left", "x": 0.5, "y": 0.5 })),
            None,
            "锚边区分大小写"
        );
    }

    /// 锚边只认字符串：单键对象 `{"left": null}` 能被 serde 解成单元变体，也不收。
    #[test]
    fn overlay_anchor_edge_must_be_a_string() {
        for h in [
            json!({ "left": null }),
            json!({ "center": [] }),
            json!(null),
            json!(0),
        ] {
            assert_eq!(
                super::sanitize_overlay_anchor(&json!({ "h": h, "x": 0.5, "y": 0.5 })),
                None,
                "{h}"
            );
        }
    }

    fn patch(v: Value) -> Map<String, Value> {
        sanitize_settings_patch(&v)
    }

    /// 热键串写入与读盘只去首尾空白：`…+Return` 不改写成 `…+Enter`（原样留着，注册时按解析不了报失败）。
    #[test]
    fn hotkey_values_are_trimmed_not_rewritten() {
        let p = patch(json!({
            "hotkeyToggleOverlay": "Ctrl+Return",
            "hotkeyNextDeck": " Alt+H ",
            "hotkeyToggleLock": "",
        }));
        assert_eq!(p.get("hotkeyToggleOverlay"), Some(&json!("Ctrl+Return")));
        assert_eq!(p.get("hotkeyNextDeck"), Some(&json!("Alt+H")));
        assert_eq!(p.get("hotkeyToggleLock"), Some(&json!("")));
        let stored = sanitize_stored_settings(&json!({ "hotkeyPanelDeck": "Shift+Return" }));
        assert_eq!(stored.get("hotkeyPanelDeck"), Some(&json!("Shift+Return")));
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

    /// 派生 `Deserialize` 的枚举把全部线上变体名（按 `rename` 改名后）交给 `deserialize_enum`；这个反序列化器
    /// 只记下它们就报错收工，枚举加 / 改变体不用在这里手抄。
    struct VariantNamesOf<'a>(&'a mut Option<&'static [&'static str]>);

    impl<'de> serde::Deserializer<'de> for VariantNamesOf<'_> {
        type Error = serde::de::value::Error;

        fn deserialize_any<V: serde::de::Visitor<'de>>(
            self,
            _: V,
        ) -> Result<V::Value, Self::Error> {
            Err(serde::de::Error::custom("只认枚举"))
        }

        fn deserialize_enum<V: serde::de::Visitor<'de>>(
            self,
            _: &'static str,
            variants: &'static [&'static str],
            _: V,
        ) -> Result<V::Value, Self::Error> {
            *self.0 = Some(variants);
            Err(serde::de::Error::custom("变体名已记下"))
        }

        serde::forward_to_deserialize_any! {
            bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
            bytes byte_buf option unit unit_struct newtype_struct seq tuple
            tuple_struct map struct identifier ignored_any
        }
    }

    /// 契约枚举的线上变体名（排好序）。
    fn wire_names<T: serde::de::DeserializeOwned>() -> Vec<&'static str> {
        let mut variants = None;
        assert!(T::deserialize(VariantNamesOf(&mut variants)).is_err());
        let mut names = variants
            .expect("派生的 Deserialize 经 deserialize_enum 报出变体表")
            .to_vec();
        names.sort_unstable();
        names
    }

    /// 字面量白名单（`SUPPORTED_LANGS`、`setting_enum_values`、`str_whitelist`）逐组与 `AppSettings` 对应字段的契约
    /// 枚举同集：白名单多出的值净化照收，`AppSettings` 反序列化随之失败，`typed()` 整份回落出厂值；少了的值是用户
    /// 选的合法值在净化时被丢掉。带白名单的键都要在这张表里。
    #[test]
    fn whitelists_match_the_contract_enums() {
        let groups: [(&str, Vec<&str>); 20] = [
            ("lang", wire_names::<Lang>()),
            ("proxyMode", wire_names::<ProxyMode>()),
            ("constructedRank", wire_names::<ConstructedRankSlice>()),
            ("constructedTime", wire_names::<ConstructedTimeSlice>()),
            ("bgMmrSlice", wire_names::<BgMmrSlice>()),
            ("bgTimeSlice", wire_names::<BgTimeSlice>()),
            ("arenaTimeSlice", wire_names::<ArenaTimeSlice>()),
            ("skinBase", wire_names::<SkinBase>()),
            ("skinBgMode", wire_names::<SkinBgMode>()),
            ("skinBgFit", wire_names::<SkinBgFit>()),
            ("skinClassScheme", wire_names::<SkinClassScheme>()),
            ("skinSemanticScheme", wire_names::<SkinSemanticScheme>()),
            ("uiMode", wire_names::<UiMode>()),
            (
                "overlayCountersLayout",
                wire_names::<hm_contract::types::OverlayCountersLayout>(),
            ),
            (
                "assemblePoolSort",
                wire_names::<hm_contract::types::AssemblePoolSort>(),
            ),
            (
                "mulliganLingerMode",
                wire_names::<hm_contract::types::MulliganLingerMode>(),
            ),
            (
                "mulliganCoinFilter",
                wire_names::<hm_contract::types::MulliganCoinFilter>(),
            ),
            (
                "mulliganOppFilter",
                wire_names::<hm_contract::types::MulliganOppFilter>(),
            ),
            (
                "mulliganDataSource",
                wire_names::<hm_contract::types::MulliganDataSource>(),
            ),
            (
                "oppShowArenaLegendaryBuckets",
                wire_names::<hm_contract::types::OppArenaLegendaryBucketsMode>(),
            ),
        ];
        let whitelist = |key: &str| match key {
            "lang" => Some(&SUPPORTED_LANGS[..]),
            _ => setting_enum_values(key).or_else(|| str_whitelist(key)),
        };
        for (key, _) in SETTING_SCHEMA {
            assert_eq!(
                whitelist(key).is_some(),
                groups.iter().any(|(k, _)| k == key),
                "{key}：带白名单的键要在上表登记它的契约枚举"
            );
        }
        for (key, wire) in &groups {
            let mut listed = whitelist(key).expect("上表的键都有白名单").to_vec();
            listed.sort_unstable();
            assert_eq!(&listed, wire, "{key} 的白名单与契约枚举的 serde 名不一致");
            // 键与字段对得上：每个合法值放进出厂设置都能转成 AppSettings 并原样写回
            for value in wire {
                let mut map = default_settings_map();
                map.insert((*key).to_string(), json!(value));
                let typed: AppSettings = serde_json::from_value(Value::Object(map))
                    .unwrap_or_else(|e| panic!("{key} = {value}：{e}"));
                let back = serde_json::to_value(typed).expect("AppSettings 可序列化");
                assert_eq!(back[*key], json!(value), "{key} = {value}");
            }
        }
    }

    /// 出厂 `uiMode` 为 normal；`show*` 模块开关都是布尔值，且扫描集合非空。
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
        // 整数不带小数部分（JS `JSON.stringify(1)` 输出 `1`）；见 `setting_num_value`。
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

    /// 皮肤底图走 [`crate::text::decode_file_url`] 那道形状关：解码出的 NUL 不收；本平台上不是绝对路径的
    /// （Windows 上没有盘符）同样不收。
    #[test]
    fn skin_image_path_goes_through_the_shared_file_url_gate() {
        assert!(patch(json!({"skinBgImage":"file:///c:/u/skins/current/a%00.png"})).is_empty());
        #[cfg(windows)]
        assert!(patch(json!({"skinBgImage":"file:///home/u/skins/current/a.png"})).is_empty());
        assert_eq!(
            patch(json!({"skinBgImage":"file:///c:/u/skins/current/a%2Bb.png"}))["skinBgImage"],
            json!("file:///c:/u/skins/current/a%2Bb.png")
        );
    }

    /// 皮肤底图设置与 [`crate::text::decode_file_url`] 对同一批输入判得一致：设置收 ⇔ 形状关收且路径含 `/skins/`。
    /// `..` 只按整段拒，名字里带 `..` 的两边都收。
    #[test]
    fn skin_image_and_file_url_gate_agree() {
        let no_drive_ok = !cfg!(windows);
        // (输入, 形状关收, 路径含 `/skins/`)
        let mut cases = vec![
            ("file:///C:/Users/john..doe/skins/current/a.png", true, true),
            (
                "file:///C:/Users/u/skins/current/%2e%2e/secret.png",
                false,
                true,
            ),
            (
                "file:///C:/Users/u/skins/current/../secret.png",
                false,
                true,
            ),
            ("file:///C:/Users/u/skins/current/a%+Fb.png", false, true),
            ("file:///C:/Users/u/skins/current/a%00.png", false, true),
            ("file:///home/u/skins/current/a.png", no_drive_ok, true),
            ("file:///C:/Users/u/pics/a.png", true, false),
        ];
        if cfg!(windows) {
            cases.push((
                "file:///C:/Users/u/skins/current/..%5Csecret.png",
                false,
                true,
            ));
        }
        for (url, gate_ok, under_skins) in cases {
            assert_eq!(
                crate::text::decode_file_url(url).is_some(),
                gate_ok,
                "{url}"
            );
            let setting_ok = patch(json!({ "skinBgImage": url })).contains_key("skinBgImage");
            assert_eq!(setting_ok, gate_ok && under_skins, "{url}");
        }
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

    /// 磁盘上的密钥只认空串与 `keyring:v1:` 占位（占位指向哪一条由 hm-app 加载时核对）；明文、Electron 密文、
    /// 设置页的回显占位符都按非法值丢弃。IPC 补丁照收用户输入的明文，回显占位符不覆盖真值。
    #[test]
    fn stored_secrets_accept_only_empty_or_a_keyring_placeholder() {
        assert!(patch(json!({ "obsPassword": SECRET_PLACEHOLDER })).is_empty());
        for bad in ["plain", "safeStorage:v1:QUJD", SECRET_PLACEHOLDER] {
            let stored =
                sanitize_stored_settings(&json!({ "obsPassword": bad, "twitchOauth": bad }));
            assert!(stored.is_empty(), "{bad}：{stored:?}");
        }
        let stored = sanitize_stored_settings(&json!({
            "obsPassword": "keyring:v1:obsPassword",
            "twitchOauth": "keyring:v1:obsPassword",
        }));
        assert_eq!(stored["obsPassword"], json!("keyring:v1:obsPassword"));
        assert_eq!(stored["twitchOauth"], json!("keyring:v1:obsPassword"));
        assert_eq!(
            sanitize_stored_settings(&json!({ "obsPassword": "" }))["obsPassword"],
            json!("")
        );
        assert_eq!(
            patch(json!({ "obsPassword": "plain" }))["obsPassword"],
            json!("plain")
        );
    }

    /// 磁盘上的 `settingsVersion` 只认当前版本，别的版本号（含未来版本）、非整数与缺键都不收；IPC 补丁一律不收。
    #[test]
    fn stored_settings_version_must_be_current() {
        let current = json!({ "settingsVersion": CURRENT_SETTINGS_VERSION });
        assert_eq!(
            sanitize_stored_settings(&current)["settingsVersion"],
            json!(CURRENT_SETTINGS_VERSION)
        );
        assert!(stored_settings_version_is_current(
            current.as_object().expect("对象")
        ));
        for other in [
            json!(1),
            json!(2),
            json!(4),
            json!(99),
            json!("3"),
            json!(3.5),
        ] {
            let raw = json!({ "settingsVersion": other });
            assert!(sanitize_stored_settings(&raw).is_empty(), "{other}");
            assert!(
                !stored_settings_version_is_current(raw.as_object().expect("对象")),
                "{other}"
            );
        }
        assert!(!stored_settings_version_is_current(&Map::new()), "缺键");
        assert!(patch(json!({ "settingsVersion": CURRENT_SETTINGS_VERSION })).is_empty());
    }

    /// 代理地址里的账号密码不生效（hm-data 的代理规则会丢掉 userinfo，认证代理回 407），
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

    /// 明文密码里含 `#`、`?`、`/` 时，写入剥离与诊断包打码同样生效。旧实现按第一个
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

    /// 凭据的三种边界形态（纯数字密码、`@` 在 `/?#` 之前、只有 / 空用户名），
    /// 写入剥离、`patch()` 落盘值与诊断包打码同样生效；不含可判定凭据的 URL 原样保留。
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
        // 这些 URL 不含可判定的凭据；`bob:1234/x@h` 的最后一个 `@` 之后不带端口，无法据此判定 userinfo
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

    /// JSON 文本键的上限按 UTF-8 字节计（渲染层 `snapshotFitsLimit` 同口径）。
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

    /// `skinAdvancedJson` 的上限与皮肤导入同值（按 UTF-8 字节）：正好上限照收，多一个字节只丢这一个键。
    #[test]
    fn skin_advanced_json_limit_matches_skin_import() {
        let max = hm_contract::skin::MAX_SKIN_JSON_BYTES;
        let json_of_len = |n: usize| {
            let text = format!(r#"{{"k":"{}"}}"#, "x".repeat(n - 8));
            assert_eq!(text.len(), n);
            text
        };
        let at_limit = json_of_len(max);
        assert_eq!(
            patch(json!({ "skinAdvancedJson": at_limit.clone() }))["skinAdvancedJson"],
            json!(at_limit)
        );
        let out = patch(json!({ "skinAdvancedJson": json_of_len(max + 1), "showGrave": false }));
        assert!(!out.contains_key("skinAdvancedJson"), "超限只丢这一个键");
        assert_eq!(out["showGrave"], json!(false));
    }

    /// 诊断包里的设置对 `proxyUrl` / `obsUrl` 的 userinfo 打码。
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

    /// 白名单逐键的用例在 hm-contract `settings_guard`，这里只看补丁过滤。
    #[test]
    fn overlay_role_can_only_write_geometry_and_three_inpanel_keys() {
        let restricted = restrict_settings_patch_to_overlay_keys(&json!({
            "overlayPosDeck": {"x":1,"y":2}, "twitchOauth": "hack", "extraWindows": true
        }));
        assert_eq!(restricted.as_object().expect("对象").len(), 1);
    }

    /// 置顶三键悬浮层可写（在随从池里点），其它集成键照旧挡住。
    #[test]
    fn overlay_role_can_write_bg_pin_keys() {
        let restricted = restrict_settings_patch_to_overlay_keys(&json!({
            "bgPinnedMinions": ["BG_A"], "bgPinsRemember": true, "obsPassword": "x"
        }));
        assert_eq!(restricted.as_object().expect("对象").len(), 2);
    }

    /// 置顶列表只收 id 形状的字符串，去重保序，封顶 64；不是数组整键丢弃。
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
    fn normalize_lang_falls_back() {
        assert_eq!(normalize_lang(Some(&json!("en-US"))), "en-US");
        assert_eq!(normalize_lang(Some(&json!("../../etc"))), "zh-CN");
        assert_eq!(normalize_lang(None), "zh-CN");
    }

    /// 首装语言按系统 locale：`zh` 开头（不分大小写）是中文，其余是英文。
    #[test]
    fn default_lang_follows_the_os_locale() {
        for (os, want) in [
            ("zh-CN", "zh-CN"),
            ("ZH_cn.UTF-8", "zh-CN"),
            ("zh-Hant-TW", "zh-CN"),
            ("en-US", "en-US"),
            ("en-GB", "en-US"),
            ("fr-FR", "en-US"),
            ("", "zh-CN"),
        ] {
            assert_eq!(default_lang_for_locale(os), want, "{os:?}");
        }
    }

    /// 登录项目标值：开关照抄，便携版路径去首尾空白；没给路径时不带路径。
    #[test]
    fn auto_launch_login_settings_trims_the_portable_path() {
        assert_eq!(
            auto_launch_login_settings(true, None),
            LoginItemSettings {
                open_at_login: true,
                path: None
            }
        );
        let portable = auto_launch_login_settings(true, Some("  C:\\HM\\hearthmate.exe "));
        assert_eq!(portable.path.as_deref(), Some("C:\\HM\\hearthmate.exe"));
    }

    /// 超限只丢这一个键，清单交 hm-app 记 warn!；非 JSON 类键再长也不进清单。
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
