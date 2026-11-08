//! 宿主错误到状态页与提示里的短因：错误种类、只剩原文时按系统错误形状的兜底判定，以及国服卡库回落的错误文案。

use super::*;

/* ───────────────────────────── 宿主错误 → 短因 ───────────────────────────── */

/// 宿主错误的短因（状态行口径）：源头判出了类别就取 `err.kind.*`；判不出的按原文兜底（[`user_err`]）。
#[must_use]
pub fn err_text(err: &HostErrorVM) -> UiText {
    kind_text(err, user_err)
}

/// 没地方悬停看原文的位置（toast、首启引导步骤）用的 [`err_text`]：兜底口径同 [`user_err_toast`]。
#[must_use]
pub fn err_toast_text(err: &HostErrorVM) -> UiText {
    kind_text(err, user_err_toast)
}

pub(super) fn kind_text(err: &HostErrorVM, fallback: fn(&str) -> UiText) -> UiText {
    match kind_key(err.kind) {
        Some(key) => k(key),
        None => fallback(&err.detail),
    }
}

/// 类别 → 短因键；`other` 没有专句，由调用方按原文兜底。
pub(super) fn kind_key(kind: ErrKind) -> Option<&'static str> {
    Some(match kind {
        ErrKind::Perm => "err.kind.perm",
        ErrKind::Busy => "err.kind.busy",
        ErrKind::Disk => "err.kind.disk",
        ErrKind::Timeout => "err.kind.timeout",
        ErrKind::Net => "err.kind.net",
        ErrKind::Missing => "err.kind.missing",
        ErrKind::Other => return None,
    })
}

/// 宿主错误的原文（悬停提示）：原文为空不出悬停，行照样露出（有 `HostErrorVM` 就是失败了）。
pub(super) fn err_tip(err: Option<&HostErrorVM>) -> Option<UiText> {
    tip_of(err.map(|e| e.detail.as_str()))
}

/* ───────────────────────────── 只剩原文时的兜底 ───────────────────────────── */

pub(super) fn compile(pattern: &str) -> Regex {
    Regex::new(pattern).expect("状态页短因正则（编译期常量）")
}

/// 原文里的 Windows 系统错误码：Rust `io::Error` 的原文是「系统报错 (os error N)」，报错随 Windows 语言变，错误码不变。
pub(super) static OS_ERROR_CODE: LazyLock<Regex> =
    LazyLock::new(|| compile(r"\(os error ([0-9]+)\)"));

/// 错误码认不出时按 Rust 在 Windows 上产出的说法认：英文 / 中文 Windows 的系统报错（原文被截短、错误码丢了时）、
/// `io::ErrorKind` 的描述、reqwest 的网络错误。按顺序匹配，超时排在网络之前。
pub(super) static ERR_PHRASES: LazyLock<[(Regex, ErrKind); 6]> = LazyLock::new(|| {
    [
        (
            compile(r"(?i)access is denied|permission denied|拒绝访问"),
            ErrKind::Perm,
        ),
        (
            compile(r"(?i)being used by another process|resource busy|另一个程序正在使用"),
            ErrKind::Busy,
        ),
        (
            compile(r"(?i)not enough space on the disk|no storage space|磁盘空间不足"),
            ErrKind::Disk,
        ),
        (compile(r"(?i)timed? ?out(?-u:\b)"), ErrKind::Timeout),
        (
            compile(r"(?i)dns error|connection refused|connection reset|error sending request"),
            ErrKind::Net,
        ),
        (
            compile(r"(?i)cannot find the (?:file|path)|entity not found|系统找不到"),
            ErrKind::Missing,
        ),
    ]
});

/// 像系统错误串：带 Windows 系统错误码，或带 Windows 路径（盘符 / UNC）。
pub(super) static SYSTEM_ERROR_SHAPE: LazyLock<Regex> =
    LazyLock::new(|| compile(r"\(os error [0-9]+\)|(?-u:\b)[A-Za-z]:\\|\\\\"));

/// `CN_FALLBACK_KINDS`（`errText.ts`）。
pub(super) static CN_FALLBACK_KINDS: LazyLock<[(Regex, &'static str); 3]> = LazyLock::new(|| {
    [
        (
            compile(r"(?i)fallback paused"),
            "status.net.cnReason.paused",
        ),
        (compile(r"(?i)api returned code"), "status.net.cnReason.api"),
        (
            compile(r"(?i)unexpected cn cards payload"),
            "status.net.cnReason.payload",
        ),
    ]
});

pub(super) static CN_PREFIX: LazyLock<Regex> =
    LazyLock::new(|| compile(r"(?i)^cn cards request failed:\s*"));

/// `HTTP_SHORT_CODE`（`errText.ts`；JS 的 `\d` 只认 ASCII 数字）。
pub(super) static HTTP_SHORT_CODE: LazyLock<Regex> = LazyLock::new(|| compile(r"^HTTP [0-9]{3}$"));

pub(super) static ASCII_PRINTABLE: LazyLock<Regex> = LazyLock::new(|| compile(r"^[\x20-\x7E]+$"));

/// 只有原文时的短因（存档问题、恢复结论、国服兜底，以及源头判不出类别的错误）：认得出类别的换成短因键，
/// 认不出但像系统错误串的换成 `err.kind.other`，其余原样（去首尾空白）。
pub fn user_err(raw: &str) -> UiText {
    user_err_or(raw, "err.kind.other")
}

/// 没地方悬停看原文的位置（首启引导步骤 `OnboardStepVM` 没有 tip）用的 `user_err`：认不出的系统错误串落成
/// toast 口径的 `err.kind.otherToast`（「详情已记入日志」），不出现「（悬停查看详情）」（U12）；其余同 `user_err`。
pub fn user_err_toast(raw: &str) -> UiText {
    user_err_or(raw, "err.kind.otherToast")
}

/// `user_err` / `user_err_toast` 共用：`other` 是认不出但像系统错误串时的兜底键。
pub(super) fn user_err_or(raw: &str, other: &str) -> UiText {
    let text = js_trim(raw);
    if text.is_empty() {
        return UiText::raw("");
    }
    if let Some(key) = guess_kind(text).and_then(kind_key) {
        return k(key);
    }
    if SYSTEM_ERROR_SHAPE.is_match(text) {
        k(other)
    } else {
        UiText::raw(text)
    }
}

/// 从原文认类别：先认 Windows 系统错误码（与源头同一张表），再认说法。
pub(super) fn guess_kind(text: &str) -> Option<ErrKind> {
    OS_ERROR_CODE
        .captures(text)
        .and_then(|c| c[1].parse().ok())
        .and_then(of_os_code)
        .or_else(|| {
            ERR_PHRASES
                .iter()
                .find(|(re, _)| re.is_match(text))
                .map(|(_, kind)| *kind)
        })
}

/// `cnFallbackErrText`（`errText.ts`）：源头判不出类别（`other`）时，国服兜底失败的宿主英文 Display → 短因。
pub(crate) fn cn_fallback_err(raw: &str) -> UiText {
    let text = js_trim(raw);
    if text.is_empty() {
        return UiText::raw("");
    }
    if let Some((_, key)) = CN_FALLBACK_KINDS.iter().find(|(re, _)| re.is_match(text)) {
        return k(key);
    }
    let inner = CN_PREFIX.replace(text, "");
    let inner: &str = &inner;
    let shown = user_err(inner);
    // TS `shown !== inner`：换成了短因（键 / 「发生错误」）
    let changed = shown.raw.as_deref() != Some(inner);
    if changed || HTTP_SHORT_CODE.is_match(inner) {
        return shown;
    }
    if ASCII_PRINTABLE.is_match(inner) {
        k("err.kind.other")
    } else {
        shown
    }
}
