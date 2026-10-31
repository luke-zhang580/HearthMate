//! 状态页的纯函数（原生可测）：六态类名 / 图标、结论条按钮排版、悬停全文、浏览器源地址脱敏、发布页地址。
//!
//! 只做「宿主判定之后的排版」——每行说什么、什么色档、给什么动作全由宿主 `StatusPageVM` 定，这里不重判。

use hm_contract::types::{StatusActionKind, StatusActionVM, StatusHealthKind, StatusTone, UiText};

use crate::pages::{js_num, js_round};

/// `.kv` 行类（TS `setStateClass(row, kind)`：六态类名单源；`hidden` / `kv` 不动）。
pub(crate) fn kv_class(tone: StatusTone) -> &'static str {
    match tone {
        StatusTone::Ok => "kv ok",
        StatusTone::Info => "kv info",
        StatusTone::Warn => "kv warn",
        StatusTone::Err => "kv err",
        StatusTone::Unknown => "kv unknown",
    }
}

/// `.v` 的类：只有 warn / err / unknown 给值文字上色（TS `COLORED_VALUE`，§4.1：ok 行图标绿但文字不变色）。
pub(crate) fn v_class(tone: StatusTone) -> &'static str {
    match tone {
        StatusTone::Warn => "v warn",
        StatusTone::Err => "v err",
        StatusTone::Unknown => "v unknown",
        StatusTone::Ok | StatusTone::Info => "v",
    }
}

/// 六态 → 图标（TS `STATE_ICON`，`<use href>` 的值）。
pub(crate) fn tone_icon(tone: StatusTone) -> &'static str {
    match tone {
        StatusTone::Ok => "#i-ok-f",
        StatusTone::Info => "#i-info-f",
        StatusTone::Warn => "#i-warn-f",
        StatusTone::Err => "#i-err-f",
        StatusTone::Unknown => "#i-unknown",
    }
}

/// 汇总档位的类名后缀（结论条 / 侧栏胶囊）。
pub(crate) fn health_str(kind: StatusHealthKind) -> &'static str {
    match kind {
        StatusHealthKind::Ok => "ok",
        StatusHealthKind::Warn => "warn",
        StatusHealthKind::Err => "err",
    }
}

/// 汇总档位 → 图标；首帧前（`None`）保持 index.html 的 `#i-ok-f`。
pub(crate) fn health_icon(kind: Option<StatusHealthKind>) -> &'static str {
    match kind {
        Some(StatusHealthKind::Warn) => "#i-warn-f",
        Some(StatusHealthKind::Err) => "#i-err-f",
        Some(StatusHealthKind::Ok) | None => "#i-ok-f",
    }
}

/// 结论条的类（`.card.status-hero.col-12` + 汇总档位；首帧前不带档位，同 index.html）。
pub(crate) fn hero_class(kind: Option<StatusHealthKind>) -> &'static str {
    match kind {
        None => "card status-hero col-12",
        Some(StatusHealthKind::Ok) => "card status-hero col-12 ok",
        Some(StatusHealthKind::Warn) => "card status-hero col-12 warn",
        Some(StatusHealthKind::Err) => "card status-hero col-12 err",
    }
}

/// 结论条主动作上限（TS `HERO_MAX_ACTIONS`）。
const HERO_MAX_ACTIONS: usize = 3;

/// 修复动作按钮的类：首颗 `primary`（err 态主按钮是修复动作），进菜单的加 `item`。
pub(crate) fn fix_class(first: bool, in_menu: bool) -> &'static str {
    match (first, in_menu) {
        (true, false) => "btn primary",
        (true, true) => "btn primary item",
        (false, false) => "btn",
        (false, true) => "btn item",
    }
}

/// 预览按钮是不是次要样式（否则 primary）：预览开着是次要样式（TS `classList.toggle('secondary', on)`）；有修复动作
/// 时预览退回次要样式，免得同一行两颗 primary（`layoutHeroActions`）。按钮节点常驻，主次随开关就地切类。
pub(crate) fn preview_secondary(on: bool, has_fixes: bool) -> bool {
    on || has_fixes
}

/// 常驻按钮的基础类（预览另按 [`preview_secondary`] 切 `primary` / `secondary`）。
pub(crate) fn static_class(in_menu: bool) -> &'static str {
    if in_menu {
        "btn item"
    } else {
        "btn"
    }
}

/// 结论条常驻按钮（预览之外的三颗）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HeroStatic {
    Refresh,
    Logs,
    Diag,
}

/// 结论条一颗按钮占的位置。
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum HeroSlot {
    /// 修复动作（首颗是主按钮）
    Fix {
        first: bool,
        action: StatusActionVM,
    },
    /// 预览（同一排有修复动作时退回次要样式；开关态在按钮内就地更新）
    Preview {
        has_fixes: bool,
    },
    Static(HeroStatic),
}

/// 结论条一颗按钮：位置 + 是否进了「更多」。
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct HeroItem {
    pub(crate) slot: HeroSlot,
    pub(crate) in_menu: bool,
}

/// 正常态保留四个常驻动作；有修复动作时优先修复，移除预览与重复刷新，日志 / 诊断留在「更多」。
/// `inline` 取平铺的至多三个修复 / 刷新动作，否则取菜单中的动作。
pub(crate) fn hero_items(fixes: &[StatusActionVM], inline: bool) -> Vec<HeroItem> {
    let has_fixes = !fixes.is_empty();
    let refresh = !fixes
        .iter()
        .any(|a| a.kind == StatusActionKind::RefreshCards);
    let cut = if has_fixes {
        (fixes.len() + usize::from(refresh)).min(HERO_MAX_ACTIONS)
    } else {
        4
    };
    let statics = [
        (!has_fixes).then_some(HeroSlot::Preview { has_fixes: false }),
        refresh.then_some(HeroSlot::Static(HeroStatic::Refresh)),
        Some(HeroSlot::Static(HeroStatic::Logs)),
        Some(HeroSlot::Static(HeroStatic::Diag)),
    ];
    fixes
        .iter()
        .enumerate()
        .map(|(i, action)| HeroSlot::Fix {
            first: i == 0,
            action: action.clone(),
        })
        .chain(statics.into_iter().flatten())
        .enumerate()
        .filter(|&(idx, _)| (idx < cut) == inline)
        .map(|(idx, slot)| HeroItem {
            slot,
            in_menu: idx >= cut,
        })
        .collect()
}

/// `.v` 的悬停全文（TS `setTip(el, text)` + `tipRaw(sel, raw)`）：原文已含在可见文案里就不补；补的话是
/// 「可见文案（trim）\n原文（trim）」。
pub(crate) fn tip_with_raw(text: &str, raw: Option<&str>) -> String {
    let original = raw.map(str::trim).unwrap_or("");
    let shown = text.trim();
    if original.is_empty() || shown.contains(original) {
        text.to_owned()
    } else {
        format!("{shown}\n{original}")
    }
}

/// 结论条「就绪 n / 5」的文案键（宿主 `status_page::hero` 在错误全在旅程卡上时给它）。
const JOURNEY_LEAD: &str = "status.hero.journey";

/// 结论条「就绪 n / 5」改用渲染层的就绪步数（NEW-w2-status-03：宿主的 n 不含本会话「开过又关掉预览」那一步，侧栏
/// 进度条含——同一口径见 `pages::onboarding::session_ready`）；别的复述原样（`None`）。
pub(crate) fn journey_lead(lead: &UiText, ready: i64) -> Option<UiText> {
    if lead.key.as_deref() != Some(JOURNEY_LEAD) {
        return None;
    }
    let mut lead = lead.clone();
    lead.vars
        .get_or_insert_with(Default::default)
        .insert("n".to_owned(), UiText::raw(ready.to_string()));
    Some(lead)
}

/// 侧栏就绪进度条宽度（TS `${Math.round((ready / 5) * 100)}%`）。
pub(crate) fn readiness_width(ready: i64) -> String {
    format!("{}%", js_num(js_round(ready as f64 / 5.0 * 100.0)))
}

/// 密钥占位（`src/shared/settingsMeta.ts` 的 `SECRET_PLACEHOLDER`）。
const SECRET_PLACEHOLDER: &str = "••••••";

/// `HTTP_URL_SHAPE = /^https?:\/\/[^\s/?#]+[^\s]*$/i`：http(s) 开头、主机段非空、整串无空白。
fn http_url_shape(url: &str) -> bool {
    let b = url.as_bytes();
    // 前缀是 ASCII：比对通过时切片落在字符边界上
    let rest = if b.len() >= 8 && b[..8].eq_ignore_ascii_case(b"https://") {
        &url[8..]
    } else if b.len() >= 7 && b[..7].eq_ignore_ascii_case(b"http://") {
        &url[7..]
    } else {
        return false;
    };
    let host_ok = rest
        .chars()
        .next()
        .is_some_and(|c| !c.is_whitespace() && !matches!(c, '/' | '?' | '#'));
    host_ok && !rest.chars().any(char::is_whitespace)
}

/// `maskedHttpOverlayUrl(url)`（`src/shared/settingsMeta.ts`）：query 里第一个 `token=`（不分大小写）只留末 6 位，
/// 前面换成圆点；不像 http(s) 地址的整段占位。宿主不下发带 token 的地址（不进广播帧），渲染层拉
/// `get-http-overlay-url` 后在这里脱敏（宿主报告 §7.1）。
pub(crate) fn masked_http_overlay_url(url: &str) -> String {
    if !http_url_shape(url) {
        return SECRET_PLACEHOLDER.to_owned();
    }
    let bytes = url.as_bytes();
    let found = (0..bytes.len()).find(|&i| {
        matches!(bytes[i], b'?' | b'&')
            && url
                .get(i + 1..i + 7)
                .is_some_and(|s| s.eq_ignore_ascii_case("token="))
    });
    let Some(i) = found else {
        return url.to_owned();
    };
    let start = i + 7;
    let tail = &url[start..];
    let end = start + tail.find(['&', '#']).unwrap_or(tail.len());
    let token = &url[start..end];
    if token.is_empty() {
        return url.to_owned();
    }
    let keep: String = {
        let chars: Vec<char> = token.chars().collect();
        chars[chars.len().saturating_sub(6)..].iter().collect()
    };
    format!("{}{SECRET_PLACEHOLDER}{keep}{}", &url[..start], &url[end..])
}

/// 「关于」的发布页地址（`ui/about.ts` 的 `releasesUrl`）：只认 `owner/repo`（`[\w.-]+/[\w.-]+`）形状。
pub(crate) fn releases_url(repo: &str) -> Option<String> {
    let repo = repo.trim();
    let (owner, name) = repo.split_once('/')?;
    let part_ok = |s: &str| {
        !s.is_empty()
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'))
    };
    (part_ok(owner) && part_ok(name)).then(|| format!("https://github.com/{repo}/releases"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tone_classes_and_icons() {
        assert_eq!(kv_class(StatusTone::Err), "kv err");
        assert_eq!(kv_class(StatusTone::Info), "kv info");
        assert_eq!(v_class(StatusTone::Ok), "v", "ok 行文字不上色");
        assert_eq!(v_class(StatusTone::Info), "v");
        assert_eq!(v_class(StatusTone::Unknown), "v unknown");
        assert_eq!(tone_icon(StatusTone::Unknown), "#i-unknown");
        assert_eq!(tone_icon(StatusTone::Warn), "#i-warn-f");
        assert_eq!(health_icon(None), "#i-ok-f");
        assert_eq!(hero_class(None), "card status-hero col-12");
        assert_eq!(
            hero_class(Some(StatusHealthKind::Err)),
            "card status-hero col-12 err"
        );
    }

    /// 正常态四颗平铺；修复态最多三个主动作，其余动作与诊断工具进入菜单。
    #[test]
    fn hero_layout_limits_repair_actions() {
        assert_eq!(hero_items(&[], true).len(), 4);
        let fixes = [fix("a"), fix("b"), fix("c"), fix("d")];
        assert_eq!(hero_items(&fixes, true).len(), 3);
        assert_eq!(
            ids(&hero_items(&fixes, false)),
            [
                "d",
                "btn-refresh-cards",
                "btn-open-logs",
                "btn-export-diagnostics"
            ]
        );
    }

    /// statusR5Dom：错误态的主按钮是修复动作、同一行只有一颗 primary；没有修复动作时预览仍是主按钮
    #[test]
    fn hero_button_classes() {
        assert_eq!(fix_class(true, false), "btn primary");
        assert_eq!(fix_class(false, true), "btn item");
        assert!(
            !preview_secondary(false, false),
            "没有修复动作：预览是主按钮"
        );
        assert!(preview_secondary(true, false), "预览开着");
        assert!(preview_secondary(false, true), "有修复动作");
        assert_eq!(static_class(true), "btn item");
        assert_eq!(static_class(false), "btn");
    }

    fn fix(label_key: &str) -> StatusActionVM {
        StatusActionVM {
            label_key: label_key.to_owned(),
            ..StatusActionVM::default()
        }
    }

    fn ids(items: &[HeroItem]) -> Vec<String> {
        items
            .iter()
            .map(|it| match &it.slot {
                HeroSlot::Fix { action, first } => {
                    format!("{}{}", action.label_key, if *first { "*" } else { "" })
                }
                HeroSlot::Preview { .. } => "btn-preview".to_owned(),
                HeroSlot::Static(HeroStatic::Refresh) => "btn-refresh-cards".to_owned(),
                HeroSlot::Static(HeroStatic::Logs) => "btn-open-logs".to_owned(),
                HeroSlot::Static(HeroStatic::Diag) => "btn-export-diagnostics".to_owned(),
            })
            .collect()
    }

    /// 修复动作按种类去重常驻刷新；预览不混入错误操作，日志 / 诊断始终可从菜单到达。
    #[test]
    fn hero_items_prioritize_repairs_without_duplicate_refresh() {
        let statics = [
            "btn-preview",
            "btn-refresh-cards",
            "btn-open-logs",
            "btn-export-diagnostics",
        ];
        assert_eq!(ids(&hero_items(&[], true)), statics);
        assert!(hero_items(&[], false).is_empty());
        let err = [fix("act.retry"), fix("act.copyConfig")];
        assert_eq!(
            ids(&hero_items(&err, true)),
            ["act.retry*", "act.copyConfig", "btn-refresh-cards"]
        );
        assert_eq!(
            hero_items(&err, true)[2].slot,
            HeroSlot::Static(HeroStatic::Refresh)
        );
        let menu = hero_items(&err, false);
        assert_eq!(ids(&menu), ["btn-open-logs", "btn-export-diagnostics"]);
        assert!(menu.iter().all(|it| it.in_menu));
        let manual = [fix("act.manualPath")];
        assert_eq!(
            ids(&hero_items(&manual, true)),
            ["act.manualPath*", "btn-refresh-cards"]
        );
        assert_eq!(hero_items(&manual, false).len(), 2);
        let refresh = [StatusActionVM {
            kind: StatusActionKind::RefreshCards,
            label_key: "act.retry".to_owned(),
            ..StatusActionVM::default()
        }];
        assert_eq!(ids(&hero_items(&refresh, true)), ["act.retry*"]);
        assert_eq!(
            ids(&hero_items(&refresh, false)),
            ["btn-open-logs", "btn-export-diagnostics"]
        );
    }

    /// TS `tipRaw`：原文已在可见文案里不补；否则「可见\n原文」
    #[test]
    fn tip_appends_raw_only_when_not_shown() {
        assert_eq!(
            tip_with_raw("写入失败（权限不足）", None),
            "写入失败（权限不足）"
        );
        assert_eq!(
            tip_with_raw("写入失败（权限不足）", Some("EPERM: open 'C:\\x'")),
            "写入失败（权限不足）\nEPERM: open 'C:\\x'"
        );
        assert_eq!(
            tip_with_raw("国服官网卡库暂不可用（HTTP 503）", Some(" HTTP 503 ")),
            "国服官网卡库暂不可用（HTTP 503）"
        );
        assert_eq!(tip_with_raw("a", Some("   ")), "a");
    }

    /// statusR5Dom / 宿主 `hero_defers_journey_rows_to_the_onboarding_card` 的输入：错误全在旅程卡上时结论条只说
    /// 「就绪 n / 5」——n 换成渲染层口径（含会话里完成的第 4 步）；别的复述不动。
    #[test]
    fn journey_lead_takes_the_session_ready_count() {
        let host = UiText::with_vars(JOURNEY_LEAD, [("n", UiText::raw("3"))]);
        assert_eq!(
            journey_lead(&host, 4),
            Some(UiText::with_vars(JOURNEY_LEAD, [("n", UiText::raw("4"))]))
        );
        assert_eq!(journey_lead(&host, 3), Some(host), "同数照旧");
        let err_row = UiText::with_vars(
            "status.hero.errRow",
            [("row", UiText::key("status.hsPath"))],
        );
        assert_eq!(journey_lead(&err_row, 4), None);
        assert_eq!(journey_lead(&UiText::raw("x"), 4), None);
    }

    #[test]
    fn readiness_bar_width() {
        assert_eq!(readiness_width(0), "0%");
        assert_eq!(readiness_width(3), "60%");
        assert_eq!(readiness_width(5), "100%");
    }

    #[test]
    fn masked_url_keeps_last_six_of_token() {
        assert_eq!(
            masked_http_overlay_url("http://127.0.0.1:8765/overlay?token=abcdef123456"),
            "http://127.0.0.1:8765/overlay?token=••••••123456"
        );
        assert_eq!(
            masked_http_overlay_url("HTTP://h/a?x=1&TOKEN=zzzzzzzz9#frag"),
            "HTTP://h/a?x=1&TOKEN=••••••zzzzz9#frag"
        );
        assert_eq!(
            masked_http_overlay_url("https://h/p?token=abc&y=2"),
            "https://h/p?token=••••••abc&y=2"
        );
        assert_eq!(
            masked_http_overlay_url("http://h/p?token=&y=2"),
            "http://h/p?token=&y=2",
            "空 token 原样"
        );
        assert_eq!(
            masked_http_overlay_url("http://h/p"),
            "http://h/p",
            "没有 token"
        );
        assert_eq!(masked_http_overlay_url("not a url"), "••••••");
        assert_eq!(masked_http_overlay_url("http:///x"), "••••••", "主机段为空");
        assert_eq!(masked_http_overlay_url("http://h/a b"), "••••••", "含空白");
        assert_eq!(masked_http_overlay_url(""), "••••••");
    }

    #[test]
    fn releases_url_accepts_owner_repo_only() {
        assert_eq!(
            releases_url(" owner/repo.rs "),
            Some("https://github.com/owner/repo.rs/releases".to_owned())
        );
        assert_eq!(releases_url(""), None);
        assert_eq!(releases_url("owner"), None);
        assert_eq!(releases_url("a/b/c"), None);
        assert_eq!(releases_url("a b/c"), None);
        assert_eq!(releases_url("/repo"), None);
    }
}
