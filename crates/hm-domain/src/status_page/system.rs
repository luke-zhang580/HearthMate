//! 系统组的全局热键状态与错误说明；设置行锚点和开机自启行留在父模块。

use super::*;

/* ───────────────────────────── 系统组 ───────────────────────────── */

/// 热键行正文（`ui/hostIssues.ts` 的 `hotkeyStatusText`，IR2-J-12）：系统拒绝的与本应用内重复的分开说。
pub(super) fn hotkey_status_text(failures: &[HotkeyRegisterFailure]) -> UiText {
    let accels = |list: Vec<&HotkeyRegisterFailure>| {
        UiText::join_key(
            list.iter().map(|f| UiText::raw(f.accel.as_str())).collect(),
            "list.sep",
        )
    };
    let (dup, other): (Vec<&HotkeyRegisterFailure>, Vec<&HotkeyRegisterFailure>) = failures
        .iter()
        .partition(|f| f.reason == Some(HotkeyFailureReason::Duplicate));
    let mut parts = Vec::new();
    if !other.is_empty() {
        parts.push(UiText::with_vars(
            "status.hotkeyRegisterFailed",
            [("accel", accels(other))],
        ));
    }
    if !dup.is_empty() {
        parts.push(UiText::with_vars(
            "status.hotkeyDuplicate",
            [("accel", accels(dup))],
        ));
    }
    UiText::join_key(parts, "list.sepClause")
}

/// 热键行（`app.ts`，D4 / IR-E-08）：宿主的注册失败清单（`ui/hostIssues.ts` 的 `hotkeyFailuresOf`）
/// 非空才露出，err +「去设置」深链到第一个失败的那一行。
pub(super) fn hotkey_line(hs: &HsVM) -> Option<Line> {
    let failures = hs.hotkey_register_failures.as_deref()?;
    let anchor = hotkey_row_id(&failures.first()?.key);
    Some(Line::new(StatusTone::Err, hotkey_status_text(failures)).act(go("act.goSettings", anchor)))
}
