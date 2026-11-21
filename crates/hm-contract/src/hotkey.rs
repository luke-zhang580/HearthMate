//! 全局热键的捕获与加速键口径：**纯函数、无 IO**。
//!
//! 包括热键捕获（主键名、捕获框 keydown 的 Escape / Backspace / Delete 分支、本应用内重复判定）与
//! 落盘值的加速键归一。
//!
//! 放在 `hm-contract`：设置页（`hm-ui`，wasm32）与宿主都直接调同一份——
//!
//! - 捕获器的产出（[`accel_from_event`](crate::hotkey::accel_from_event)）只会是 `global-hotkey 0.8`（Tauri 全局热键插件的解析器）认的写法：主键名表
//!   [`CAPTURE_KEYS`](crate::hotkey::CAPTURE_KEYS) 逐项由宿主 `hotkeys::tests` 断言可解析（并与那边 `CAPTURE_MAIN_KEYS` 双向对拍）；
//! - 落盘值的归一（[`normalize_accel`](crate::hotkey::normalize_accel)）：宿主设置净化（`settings.rs` 热键键）与注册前（`hotkeys::parse_accelerator`）
//!   都走这一份；
//! - 「是不是同一个组合」（[`parse_accel`](crate::hotkey::parse_accel) / [`same_accel`](crate::hotkey::same_accel) / [`hotkey_clash`](crate::hotkey::hotkey_clash)）：照 `global-hotkey` 的
//!   `parse_hotkey` / `parse_key`（非 macOS 分支：`CommandOrControl` = Ctrl）解析成「修饰键集合 + 键码名」比较，与宿主
//!   注册前的去重（`hotkey_plan` 按 `Shortcut::id()`）同一口径——宿主用例逐项对拍两边的解析结论。
//!   旧渲染层按「小写 + 修饰键排序」的文本比较（`normAccel`）把 `Control+H` / `Ctrl+H` 当成不同组合，宿主却当成
//!   同一个、注册时报 `duplicate`；解析不了的串才退回那套文本比较。
//!
//! 本模块不依赖 serde（也不需要）：入参是渲染层从 `KeyboardEvent` 取出的几个字段，结论是普通 Rust 值。

/* ───────────────────────────── 捕获：KeyboardEvent → 加速键 ───────────────────────────── */

/// 捕获器能产出的全部主键：`KeyboardEvent.code` → 写进设置的主键名。
///
/// 字母 / 数字取 `code` 去掉 `Key` / `Digit` 前缀；小键盘数字写 `num0`…`num9`；F1–F24 原样；其余具名键见本表，
/// 回车写 `Enter`（`global-hotkey` 不认 `Return`）。宿主 `hotkeys::tests` 逐项断言
/// `Ctrl+<主键名>` 可解析，并与那边的 `CAPTURE_MAIN_KEYS` 双向对拍。
///
/// F 键只收 F1–F24：`KeyboardEvent.code` 不会给出更大的 F 键，`global-hotkey` 也只认到 F24。
pub const CAPTURE_KEYS: [(&str, &str); 93] = [
    ("KeyA", "A"),
    ("KeyB", "B"),
    ("KeyC", "C"),
    ("KeyD", "D"),
    ("KeyE", "E"),
    ("KeyF", "F"),
    ("KeyG", "G"),
    ("KeyH", "H"),
    ("KeyI", "I"),
    ("KeyJ", "J"),
    ("KeyK", "K"),
    ("KeyL", "L"),
    ("KeyM", "M"),
    ("KeyN", "N"),
    ("KeyO", "O"),
    ("KeyP", "P"),
    ("KeyQ", "Q"),
    ("KeyR", "R"),
    ("KeyS", "S"),
    ("KeyT", "T"),
    ("KeyU", "U"),
    ("KeyV", "V"),
    ("KeyW", "W"),
    ("KeyX", "X"),
    ("KeyY", "Y"),
    ("KeyZ", "Z"),
    ("Digit0", "0"),
    ("Digit1", "1"),
    ("Digit2", "2"),
    ("Digit3", "3"),
    ("Digit4", "4"),
    ("Digit5", "5"),
    ("Digit6", "6"),
    ("Digit7", "7"),
    ("Digit8", "8"),
    ("Digit9", "9"),
    ("Numpad0", "num0"),
    ("Numpad1", "num1"),
    ("Numpad2", "num2"),
    ("Numpad3", "num3"),
    ("Numpad4", "num4"),
    ("Numpad5", "num5"),
    ("Numpad6", "num6"),
    ("Numpad7", "num7"),
    ("Numpad8", "num8"),
    ("Numpad9", "num9"),
    ("F1", "F1"),
    ("F2", "F2"),
    ("F3", "F3"),
    ("F4", "F4"),
    ("F5", "F5"),
    ("F6", "F6"),
    ("F7", "F7"),
    ("F8", "F8"),
    ("F9", "F9"),
    ("F10", "F10"),
    ("F11", "F11"),
    ("F12", "F12"),
    ("F13", "F13"),
    ("F14", "F14"),
    ("F15", "F15"),
    ("F16", "F16"),
    ("F17", "F17"),
    ("F18", "F18"),
    ("F19", "F19"),
    ("F20", "F20"),
    ("F21", "F21"),
    ("F22", "F22"),
    ("F23", "F23"),
    ("F24", "F24"),
    ("Space", "Space"),
    ("Enter", "Enter"),
    ("Tab", "Tab"),
    ("Backquote", "`"),
    ("Minus", "-"),
    ("Equal", "="),
    ("BracketLeft", "["),
    ("BracketRight", "]"),
    ("Backslash", "\\"),
    ("Semicolon", ";"),
    ("Quote", "'"),
    ("Comma", ","),
    ("Period", "."),
    ("Slash", "/"),
    ("ArrowUp", "Up"),
    ("ArrowDown", "Down"),
    ("ArrowLeft", "Left"),
    ("ArrowRight", "Right"),
    ("Home", "Home"),
    ("End", "End"),
    ("PageUp", "PageUp"),
    ("PageDown", "PageDown"),
    ("Insert", "Insert"),
];

/// `KeyboardEvent.code` → 主键名；捕获不了的键（修饰键本身、Escape、媒体键……）回 `None`。
#[must_use]
pub fn main_key_of(code: &str) -> Option<&'static str> {
    CAPTURE_KEYS
        .iter()
        .find(|(c, _)| *c == code)
        .map(|&(_, key)| key)
}

/// F1–F24 的主键名（无修饰键也可单独成热键）。
fn is_function_key(key: &str) -> bool {
    F_CODES.contains(&key)
}

/// 捕获框收到的一次 keydown（渲染层从 `web_sys::KeyboardEvent` 取：`key()` / `code()` / `ctrl_key()` /
/// `alt_key()` / `shift_key()` / `meta_key()`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct HotkeyKeydown<'a> {
    /// `KeyboardEvent.key`（只用来认 Escape / Backspace / Delete）
    pub key: &'a str,
    /// `KeyboardEvent.code`（物理键位，决定主键名）
    pub code: &'a str,
    pub ctrl_key: bool,
    pub alt_key: bool,
    pub shift_key: bool,
    pub meta_key: bool,
}

/// keydown → 加速键串：修饰键按 `Ctrl` / `Alt` / `Shift` / `Super` 的固定顺序在前，主键名
/// 在后，`+` 连接（Tauri global-shortcut 的写法）。纯修饰键、捕获不了的键、没有修饰键的非 F 键都回 `None`。
#[must_use]
pub fn accel_from_event(ev: &HotkeyKeydown<'_>) -> Option<String> {
    let key = main_key_of(ev.code)?;
    let mods: Vec<&str> = [
        (ev.ctrl_key, "Ctrl"),
        (ev.alt_key, "Alt"),
        (ev.shift_key, "Shift"),
        (ev.meta_key, "Super"),
    ]
    .into_iter()
    .filter_map(|(on, name)| on.then_some(name))
    .collect();
    if mods.is_empty() && !is_function_key(key) {
        return None;
    }
    let mut parts = mods;
    parts.push(key);
    Some(parts.join("+"))
}

/// 捕获框（已进入捕获态）对一次 keydown 的处理结论。渲染层一律先
/// `preventDefault()`。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HotkeyCapture {
    /// Escape：退出捕获态并失焦，不写入
    Cancel,
    /// Backspace / Delete：退出捕获态；本行已有值时弹「清空热键」确认（`confirmHotkeyClear`），本来就空则直接失焦
    Clear,
    /// 录到一个组合：先查本应用内重复（[`hotkey_clash`]：重复则就地提示、不写入），否则写进本行的设置键
    Accel(String),
    /// 别的键（纯修饰键、裸字母……）：保持捕获态，什么也不做
    Ignore,
}

/// keydown → 捕获结论。判定顺序：先看 `key` 是不是 Escape，再看 Backspace / Delete（带修饰键也算），最后才按
/// `code` 拼组合。
#[must_use]
pub fn capture_keydown(ev: &HotkeyKeydown<'_>) -> HotkeyCapture {
    match ev.key {
        "Escape" => HotkeyCapture::Cancel,
        "Backspace" | "Delete" => HotkeyCapture::Clear,
        _ => accel_from_event(ev).map_or(HotkeyCapture::Ignore, HotkeyCapture::Accel),
    }
}

/* ───────────────────────────── 归一与解析（global-hotkey 0.8 口径） ───────────────────────────── */

/// 加速键归一：去首尾空白，段的写法原样保留（含大小写与段内空白）。空白串回空串（= 未配置）。
///
/// 宿主设置净化与注册前（`hotkeys::parse_accelerator`）共用这一份（经 `policy::normalize_hotkey_accel`）。
#[must_use]
pub fn normalize_accel(raw: &str) -> String {
    raw.trim().to_owned()
}

pub const POOL_HOLD_SETTING: &str = "poolScrollBinding";
pub const DEFAULT_POOL_HOLD: &str = "Alt";

pub fn default_pool_hold() -> String {
    DEFAULT_POOL_HOLD.into()
}

/// A hold observed without reserving a system shortcut. Key codes are Win32
/// virtual keys so the settings validator and native poller accept the same keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PoolHoldBinding {
    Modifier(i32),
    Key { key: i32, modifiers: ParsedAccel },
    Mouse(i32),
}

impl PoolHoldBinding {
    pub const CTRL: i32 = 0x11;
    pub const ALT: i32 = 0x12;
    pub const SHIFT: i32 = 0x10;

    pub fn parse(raw: &str) -> Option<Self> {
        Some(match raw.trim() {
            "Ctrl" | "Control" => Self::Modifier(Self::CTRL),
            "Alt" => Self::Modifier(Self::ALT),
            "Shift" => Self::Modifier(Self::SHIFT),
            "MouseMiddle" => Self::Mouse(0x04),
            "Mouse4" => Self::Mouse(0x05),
            "Mouse5" => Self::Mouse(0x06),
            accel => {
                let modifiers = parse_accel(accel)?;
                Self::Key {
                    key: pool_virtual_key(modifiers.code)?,
                    modifiers,
                }
            }
        })
    }

    pub fn held(self, alt: bool, down: impl Fn(i32) -> bool) -> bool {
        let matches_modifiers = |ctrl, want_alt, shift, meta| {
            alt == want_alt
                && down(Self::CTRL) == ctrl
                && down(Self::SHIFT) == shift
                && (down(0x5b) || down(0x5c)) == meta
        };
        match self {
            Self::Modifier(key) => matches_modifiers(
                key == Self::CTRL,
                key == Self::ALT,
                key == Self::SHIFT,
                false,
            ),
            Self::Key { key, modifiers } => {
                down(key)
                    && matches_modifiers(
                        modifiers.ctrl,
                        modifiers.alt,
                        modifiers.shift,
                        modifiers.super_key,
                    )
            }
            Self::Mouse(key) => down(key),
        }
    }
}

fn pool_virtual_key(code: &str) -> Option<i32> {
    let byte = |s: &str| (s.len() == 1).then(|| i32::from(s.as_bytes()[0]));
    if let Some(key) = code
        .strip_prefix("Key")
        .or_else(|| code.strip_prefix("Digit"))
    {
        return byte(key);
    }
    if let Some(key) = code.strip_prefix("Numpad").and_then(byte) {
        return Some(0x60 + key - i32::from(b'0'));
    }
    if let Some(number) = code.strip_prefix('F').and_then(|n| n.parse::<i32>().ok()) {
        return Some(0x70 + number - 1);
    }
    Some(match code {
        "Tab" => 0x09,
        "Enter" => 0x0d,
        "Space" => 0x20,
        "PageUp" => 0x21,
        "PageDown" => 0x22,
        "End" => 0x23,
        "Home" => 0x24,
        "ArrowLeft" => 0x25,
        "ArrowUp" => 0x26,
        "ArrowRight" => 0x27,
        "ArrowDown" => 0x28,
        "Insert" => 0x2d,
        "Semicolon" => 0xba,
        "Equal" => 0xbb,
        "Comma" => 0xbc,
        "Minus" => 0xbd,
        "Period" => 0xbe,
        "Slash" => 0xbf,
        "Backquote" => 0xc0,
        "BracketLeft" => 0xdb,
        "Backslash" => 0xdc,
        "BracketRight" => 0xdd,
        "Quote" => 0xde,
        _ => return None,
    })
}

/// 解析后的加速键：修饰键集合 + 主键的键码名（= `keyboard_types::Code` 的 `Display`，如 `KeyA` / `Enter` / `Numpad0` /
/// `ArrowUp`）。两个串解析结果相等 ⇔ 宿主 `Shortcut::id()` 相等（`id = mods << 16 | code`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ParsedAccel {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    /// `Super` / `Command` / `Cmd`（Windows 键）
    pub super_key: bool,
    /// 主键的键码名
    pub code: &'static str,
}

/// 照 `global-hotkey 0.8` 的 `HotKey: FromStr`（`parse_hotkey`，非 macOS 分支）解析，先过 [`normalize_accel`]
/// （与宿主注册前同序）。规则：
///
/// - 只有一段：整段当主键（不认修饰键名，`"Ctrl"` 解析失败）；
/// - 多段：逐段去首尾空白；空段失败；修饰键（`Alt`/`Option`、`Ctrl`/`Control`、`Super`/`Command`/`Cmd`、`Shift`、
///   `CommandOrControl` 一族 = Ctrl）必须都在主键之前，主键之后再有任何一段都失败，没有主键失败；
/// - 名字一律按 Unicode 大写比较（与原实现的 `to_uppercase` 同）。
#[must_use]
pub fn parse_accel(raw: &str) -> Option<ParsedAccel> {
    let accel = normalize_accel(raw);
    if accel.is_empty() {
        return None;
    }
    let tokens: Vec<&str> = accel.split('+').collect();
    let mut out = ParsedAccel {
        ctrl: false,
        alt: false,
        shift: false,
        super_key: false,
        code: "",
    };
    if let [only] = tokens.as_slice() {
        out.code = parse_key(only)?;
        return Some(out);
    }
    let mut key: Option<&'static str> = None;
    for raw_token in tokens {
        let token = raw_token.trim();
        if token.is_empty() || key.is_some() {
            return None;
        }
        match token.to_uppercase().as_str() {
            "OPTION" | "ALT" => out.alt = true,
            "CONTROL" | "CTRL" | "COMMANDORCONTROL" | "COMMANDORCTRL" | "CMDORCTRL"
            | "CMDORCONTROL" => out.ctrl = true,
            "COMMAND" | "CMD" | "SUPER" => out.super_key = true,
            "SHIFT" => out.shift = true,
            _ => key = Some(parse_key(token)?),
        }
    }
    out.code = key?;
    Some(out)
}

/// 字母键码名（`KEYA` / `A` → `KeyA`）。
const LETTER_CODES: [&str; 26] = [
    "KeyA", "KeyB", "KeyC", "KeyD", "KeyE", "KeyF", "KeyG", "KeyH", "KeyI", "KeyJ", "KeyK", "KeyL",
    "KeyM", "KeyN", "KeyO", "KeyP", "KeyQ", "KeyR", "KeyS", "KeyT", "KeyU", "KeyV", "KeyW", "KeyX",
    "KeyY", "KeyZ",
];

/// 数字键码名（`DIGIT0` / `0` → `Digit0`）。
const DIGIT_CODES: [&str; 10] = [
    "Digit0", "Digit1", "Digit2", "Digit3", "Digit4", "Digit5", "Digit6", "Digit7", "Digit8",
    "Digit9",
];

/// 小键盘数字键码名（`NUMPAD0` / `NUM0` → `Numpad0`）。
const NUMPAD_CODES: [&str; 10] = [
    "Numpad0", "Numpad1", "Numpad2", "Numpad3", "Numpad4", "Numpad5", "Numpad6", "Numpad7",
    "Numpad8", "Numpad9",
];

/// F 键键码名（只认 `F1`…`F24` 的原样写法，`F01` 不认）。
const F_CODES: [&str; 24] = [
    "F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "F11", "F12", "F13", "F14", "F15",
    "F16", "F17", "F18", "F19", "F20", "F21", "F22", "F23", "F24",
];

/// 其余具名键：大写名 → 键码名（`global-hotkey` `parse_key` 里字母 / 数字 / 小键盘数字 / F 键之外的全部分支）。
const NAMED_KEYS: [(&str, &str); 64] = [
    ("BACKQUOTE", "Backquote"),
    ("`", "Backquote"),
    ("BACKSLASH", "Backslash"),
    ("\\", "Backslash"),
    ("BRACKETLEFT", "BracketLeft"),
    ("[", "BracketLeft"),
    ("BRACKETRIGHT", "BracketRight"),
    ("]", "BracketRight"),
    ("PAUSE", "Pause"),
    ("PAUSEBREAK", "Pause"),
    ("COMMA", "Comma"),
    (",", "Comma"),
    ("EQUAL", "Equal"),
    ("=", "Equal"),
    ("MINUS", "Minus"),
    ("-", "Minus"),
    ("PERIOD", "Period"),
    (".", "Period"),
    ("QUOTE", "Quote"),
    ("'", "Quote"),
    ("SEMICOLON", "Semicolon"),
    (";", "Semicolon"),
    ("SLASH", "Slash"),
    ("/", "Slash"),
    ("BACKSPACE", "Backspace"),
    ("CAPSLOCK", "CapsLock"),
    ("ENTER", "Enter"),
    ("SPACE", "Space"),
    ("TAB", "Tab"),
    ("DELETE", "Delete"),
    ("END", "End"),
    ("HOME", "Home"),
    ("INSERT", "Insert"),
    ("PAGEDOWN", "PageDown"),
    ("PAGEUP", "PageUp"),
    ("PRINTSCREEN", "PrintScreen"),
    ("SCROLLLOCK", "ScrollLock"),
    ("ARROWDOWN", "ArrowDown"),
    ("DOWN", "ArrowDown"),
    ("ARROWLEFT", "ArrowLeft"),
    ("LEFT", "ArrowLeft"),
    ("ARROWRIGHT", "ArrowRight"),
    ("RIGHT", "ArrowRight"),
    ("ARROWUP", "ArrowUp"),
    ("UP", "ArrowUp"),
    ("NUMLOCK", "NumLock"),
    ("NUMPADADD", "NumpadAdd"),
    ("NUMADD", "NumpadAdd"),
    ("NUMPADPLUS", "NumpadAdd"),
    ("NUMPLUS", "NumpadAdd"),
    ("NUMPADDECIMAL", "NumpadDecimal"),
    ("NUMDECIMAL", "NumpadDecimal"),
    ("NUMPADDIVIDE", "NumpadDivide"),
    ("NUMDIVIDE", "NumpadDivide"),
    ("NUMPADENTER", "NumpadEnter"),
    ("NUMENTER", "NumpadEnter"),
    ("NUMPADEQUAL", "NumpadEqual"),
    ("NUMEQUAL", "NumpadEqual"),
    ("NUMPADMULTIPLY", "NumpadMultiply"),
    ("NUMMULTIPLY", "NumpadMultiply"),
    ("NUMPADSUBTRACT", "NumpadSubtract"),
    ("NUMSUBTRACT", "NumpadSubtract"),
    ("ESCAPE", "Escape"),
    ("ESC", "Escape"),
];

/// 媒体 / 音量键：大写名 → 键码名（同上，单列只为表短一点）。
const MEDIA_KEYS: [(&str, &str); 13] = [
    ("AUDIOVOLUMEDOWN", "AudioVolumeDown"),
    ("VOLUMEDOWN", "AudioVolumeDown"),
    ("AUDIOVOLUMEUP", "AudioVolumeUp"),
    ("VOLUMEUP", "AudioVolumeUp"),
    ("AUDIOVOLUMEMUTE", "AudioVolumeMute"),
    ("VOLUMEMUTE", "AudioVolumeMute"),
    ("MEDIAPLAY", "MediaPlay"),
    ("MEDIAPAUSE", "MediaPause"),
    ("MEDIAPLAYPAUSE", "MediaPlayPause"),
    ("MEDIASTOP", "MediaStop"),
    ("MEDIATRACKNEXT", "MediaTrackNext"),
    ("MEDIATRACKPREV", "MediaTrackPrevious"),
    ("MEDIATRACKPREVIOUS", "MediaTrackPrevious"),
];

/// 只有一个字节的 `rest` 在 `table` 里的项（`first` 对应 `table[0]`）：`indexed(&LETTER_CODES, "C", b'A')` → `KeyC`。
fn indexed(table: &[&'static str], rest: &str, first: u8) -> Option<&'static str> {
    let [b] = rest.as_bytes() else {
        return None;
    };
    table.get(usize::from(b.checked_sub(first)?)).copied()
}

/// `A`…`Z` → `KeyA`…`KeyZ`。
fn letter_code(rest: &str) -> Option<&'static str> {
    indexed(&LETTER_CODES, rest, b'A')
}

/// `0`…`9` → `Digit0`…`Digit9`。
fn digit_code(rest: &str) -> Option<&'static str> {
    indexed(&DIGIT_CODES, rest, b'0')
}

/// `0`…`9` → `Numpad0`…`Numpad9`。
fn numpad_code(rest: &str) -> Option<&'static str> {
    indexed(&NUMPAD_CODES, rest, b'0')
}

/// `global-hotkey` 的 `parse_key`：主键名（按 Unicode 大写比较）→ 键码名；不认识回 `None`。
fn parse_key(token: &str) -> Option<&'static str> {
    let upper = token.to_uppercase();
    let up = upper.as_str();
    if let Some(&(_, code)) = NAMED_KEYS
        .iter()
        .chain(MEDIA_KEYS.iter())
        .find(|(name, _)| *name == up)
    {
        return Some(code);
    }
    if let Some(code) = F_CODES.iter().copied().find(|c| *c == up) {
        return Some(code);
    }
    letter_code(up)
        .or_else(|| up.strip_prefix("KEY").and_then(letter_code))
        .or_else(|| digit_code(up))
        .or_else(|| up.strip_prefix("DIGIT").and_then(digit_code))
        .or_else(|| up.strip_prefix("NUMPAD").and_then(numpad_code))
        .or_else(|| up.strip_prefix("NUM").and_then(numpad_code))
}

/// 文本归一：段去空白、转小写、去空段，修饰键排序 + 主键（最后一段）在后。只在解析不了时兜底比较用。
fn norm_accel_text(accel: &str) -> String {
    let mut parts: Vec<String> = accel
        .split('+')
        .map(|p| p.trim().to_lowercase())
        .filter(|p| !p.is_empty())
        .collect();
    let key = parts.pop().unwrap_or_default();
    parts.sort();
    parts.push(key);
    parts.join("+")
}

/// 两个加速键是不是同一个组合：都解析得了按 [`ParsedAccel`] 比（= 宿主 `Shortcut::id()` 口径）；任一解析不了退回
/// 文本归一后的比较（`norm_accel_text`）。空白串（未配置）与任何串都不算同一个。
#[must_use]
pub fn same_accel(a: &str, b: &str) -> bool {
    if a.trim().is_empty() || b.trim().is_empty() {
        return false;
    }
    match (parse_accel(a), parse_accel(b)) {
        (Some(x), Some(y)) => x == y,
        _ => norm_accel_text(a) == norm_accel_text(b),
    }
}

/// 本应用内的热键重复：`others` 是**其余各行**的（设置键, 当前值），
/// 按页面 / 注册顺序给出；返回第一个与 `want` 是同一组合的设置键（渲染层再取那一行的标签，没有标签退回它的值）。
/// 空值的行跳过。
#[must_use]
pub fn hotkey_clash<'a>(want: &str, others: &[(&'a str, &str)]) -> Option<&'a str> {
    others
        .iter()
        .find(|(_, value)| same_accel(want, value))
        .map(|&(key, _)| key)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(code: &str) -> HotkeyKeydown<'_> {
        HotkeyKeydown {
            code,
            ..HotkeyKeydown::default()
        }
    }

    fn ctrl(code: &str) -> HotkeyKeydown<'_> {
        HotkeyKeydown {
            code,
            ctrl_key: true,
            ..HotkeyKeydown::default()
        }
    }

    /// 回车记成 Enter：`Ctrl+Enter`、`Alt+Shift+Enter`；裸回车不成热键。
    #[test]
    fn enter_is_captured_as_enter_not_return() {
        assert_eq!(main_key_of("Enter"), Some("Enter"));
        assert_eq!(
            accel_from_event(&ctrl("Enter")).as_deref(),
            Some("Ctrl+Enter")
        );
        let alt_shift = HotkeyKeydown {
            code: "Enter",
            alt_key: true,
            shift_key: true,
            ..HotkeyKeydown::default()
        };
        assert_eq!(
            accel_from_event(&alt_shift).as_deref(),
            Some("Alt+Shift+Enter")
        );
        assert_eq!(
            accel_from_event(&ev("Enter")),
            None,
            "裸回车与其它非 F 键同口径"
        );
    }

    /// hotkeyCapture.test「捕获器能产出的每个主键名」：字母 / 数字 / 小键盘 / F1–F24 / 具名键逐个产出 `Ctrl+<主键>`，
    /// 产出集合恰好是 [`CAPTURE_KEYS`] 的主键名集合（无重复），且每个都能按 global-hotkey 口径解析。
    #[test]
    fn every_capture_code_produces_a_parsable_accel() {
        let mut produced: Vec<&str> = Vec::new();
        for (code, key) in CAPTURE_KEYS {
            let accel = accel_from_event(&ctrl(code)).expect("能捕获");
            assert_eq!(accel, format!("Ctrl+{key}"), "{code}");
            assert!(parse_accel(&accel).is_some(), "{accel} 解析不了");
            produced.push(key);
        }
        let mut uniq = produced.clone();
        uniq.sort_unstable();
        uniq.dedup();
        assert_eq!(uniq.len(), produced.len(), "主键名重复");
        assert!(produced.contains(&"Enter") && !produced.contains(&"Return"));
        assert_eq!(main_key_of("ShiftLeft"), None);
        assert_eq!(main_key_of("Escape"), None);
        assert_eq!(main_key_of("F25"), None);
    }

    /// `accelFromEvent`：修饰键固定顺序 Ctrl / Alt / Shift / Super；纯修饰键空；裸字母空、裸 F 键可以。
    #[test]
    fn modifier_order_and_bare_keys() {
        let all = HotkeyKeydown {
            key: "h",
            code: "KeyH",
            ctrl_key: true,
            alt_key: true,
            shift_key: true,
            meta_key: true,
        };
        assert_eq!(
            accel_from_event(&all).as_deref(),
            Some("Ctrl+Alt+Shift+Super+H")
        );
        assert_eq!(accel_from_event(&ev("KeyH")), None);
        assert_eq!(accel_from_event(&ev("F9")).as_deref(), Some("F9"));
        assert_eq!(accel_from_event(&ev("F24")).as_deref(), Some("F24"));
        assert_eq!(accel_from_event(&ctrl("ControlLeft")), None, "纯修饰键");
        assert_eq!(
            accel_from_event(&ctrl("Numpad7")).as_deref(),
            Some("Ctrl+num7")
        );
        assert_eq!(
            accel_from_event(&ctrl("ArrowUp")).as_deref(),
            Some("Ctrl+Up")
        );
    }

    /// 捕获框 keydown：Escape 先于一切；Backspace / Delete（带修饰键也算）清空；其余按组合键；录不到的保持捕获态。
    #[test]
    fn capture_keydown_branches() {
        let key = |key: &'static str, code: &'static str| HotkeyKeydown {
            key,
            code,
            ctrl_key: true,
            ..HotkeyKeydown::default()
        };
        assert_eq!(
            capture_keydown(&key("Escape", "Escape")),
            HotkeyCapture::Cancel
        );
        assert_eq!(
            capture_keydown(&key("Backspace", "Backspace")),
            HotkeyCapture::Clear
        );
        assert_eq!(
            capture_keydown(&key("Delete", "Delete")),
            HotkeyCapture::Clear
        );
        assert_eq!(
            capture_keydown(&key("h", "KeyH")),
            HotkeyCapture::Accel("Ctrl+H".into())
        );
        assert_eq!(
            capture_keydown(&key("Control", "ControlLeft")),
            HotkeyCapture::Ignore
        );
        assert_eq!(
            capture_keydown(&HotkeyKeydown {
                key: "a",
                code: "KeyA",
                ..HotkeyKeydown::default()
            }),
            HotkeyCapture::Ignore,
            "裸字母不成热键"
        );
    }

    /// 归一只去首尾空白：`Return` 不改写成 `Enter`，段的写法原样保留（大小写、段内空白）；空白串 = 未配置。
    #[test]
    fn normalize_only_trims() {
        assert_eq!(normalize_accel("  Ctrl+Return "), "Ctrl+Return");
        assert_eq!(normalize_accel("Shift+RETURN"), "Shift+RETURN");
        assert_eq!(normalize_accel("Alt+h"), "Alt+h");
        assert_eq!(normalize_accel("   "), "");
        assert_eq!(
            normalize_accel(" Ctrl + Enter "),
            "Ctrl + Enter",
            "段内空白只在比较时不计"
        );
    }

    /// global-hotkey `parse_hotkey` 的规则：别名、大小写、修饰键在前、单段只认主键、空段 / 多主键 / 无主键失败。
    #[test]
    fn parse_accel_follows_global_hotkey() {
        let p = parse_accel;
        let h = p("Ctrl+Shift+H").expect("解析");
        assert!(h.ctrl && h.shift && !h.alt && !h.super_key);
        assert_eq!(h.code, "KeyH");
        assert_eq!(p("control+shift+keyh"), Some(h));
        assert_eq!(
            p("CommandOrControl+Shift+H"),
            Some(h),
            "非 macOS：CommandOrControl = Ctrl"
        );
        assert_eq!(p(" Shift + Ctrl + H "), Some(h), "修饰键顺序与段内空白不计");
        assert_eq!(p("Ctrl+Enter").map(|a| a.code), Some("Enter"));
        assert_eq!(p("Alt+num0").map(|a| a.code), Some("Numpad0"));
        assert_eq!(p("Alt+Numpad9").map(|a| a.code), Some("Numpad9"));
        assert_eq!(p("Alt+Digit5"), p("Alt+5"));
        assert_eq!(p("Alt+Up").map(|a| a.code), Some("ArrowUp"));
        assert_eq!(p("Alt+`").map(|a| a.code), Some("Backquote"));
        assert_eq!(p("Alt+NumPlus").map(|a| a.code), Some("NumpadAdd"));
        assert_eq!(
            p("Alt+MediaTrackPrevious").map(|a| a.code),
            Some("MediaTrackPrevious")
        );
        assert_eq!(
            p("Super+F24").map(|a| (a.super_key, a.code)),
            Some((true, "F24"))
        );
        assert_eq!(p("Cmd+F1"), p("Super+F1"));
        assert_eq!(p("F7").map(|a| a.code), Some("F7"), "单段：裸 F 键");
        assert_eq!(p("KeyX").map(|a| a.code), Some("KeyX"), "单段：裸主键");
        for bad in [
            "",
            "   ",
            "Ctrl",
            "Ctrl+Shift",
            "Ctrl++",
            "Ctrl+A+B",
            "Ctrl+H+Shift",
            "Ctrl+F25",
            "Ctrl+F01",
            "Ctrl+Hyper",
            "Ctrl+Return",
            "Return",
            "NotAKey+++",
            "💥",
        ] {
            assert_eq!(p(bad), None, "{bad:?} 不该解析");
        }
    }

    /// 本应用内重复按解析口径判（与宿主去重同口径）；空值跳过；解析不了时退回 `norm_accel_text` 文本比较。
    #[test]
    fn clash_uses_the_host_dedup_rule() {
        assert!(
            same_accel("Ctrl+Alt+H", "alt+ctrl+h"),
            "TS normAccel 也认的同一组合"
        );
        assert!(
            same_accel("Control+Enter", "Ctrl+Enter"),
            "宿主按同一个键去重"
        );
        assert!(
            !same_accel("Ctrl+Return", "Ctrl+Enter"),
            "Return 不是 Enter 的别名"
        );
        assert!(same_accel("Control+H", "Ctrl+H"));
        assert!(!same_accel("Ctrl+H", "Ctrl+Shift+H"));
        assert!(!same_accel("", ""), "未配置不算重复");
        assert!(same_accel("Foo+Bar", " foo + BAR "), "解析不了退回文本比较");
        assert!(
            !same_accel("Foo+Bar", "Bar+Foo"),
            "文本比较里最后一段是主键"
        );
        let others = [
            ("hotkeyToggleOverlay", "Alt+H"),
            ("hotkeyToggleLock", ""),
            ("hotkeyNextDeck", "Ctrl+Enter"),
        ];
        assert_eq!(hotkey_clash("alt+h", &others), Some("hotkeyToggleOverlay"));
        assert_eq!(
            hotkey_clash("Control+Enter", &others),
            Some("hotkeyNextDeck")
        );
        assert_eq!(hotkey_clash("Ctrl+Return", &others), None);
        assert_eq!(hotkey_clash("Ctrl+L", &others), None);
    }
}
