//! 独立面板窗路由（O-08）：`overlay.html?panel=deck|opp|bg|arena` → 本窗口是哪一块面板的独立窗。
//!
//! `?panel=` 不进 `boot::Params`（boot.rs 归 A 组）；这里自己读 `location.search`。口径同 TS
//! `new URLSearchParams(location.search).get('panel')` + `isSoloPanelName`：取第一个 `panel` 参数，只认白名单
//! [`SOLO_PANEL_NAMES`]（宿主 `policy::ExtraPanel::url_query` 同表）。与 TS 的差别：不在白名单里的值（宿主从不这样开窗）
//! TS 仍把它当「独立窗」处理一部分分支（`!!soloPanel`），这里一律按全屏层。

use super::ctx::PanelName;

/// 独立面板窗白名单（TS `SOLO_PANEL_NAMES`，同序）。
pub(crate) const SOLO_PANEL_NAMES: [PanelName; 4] = PanelName::ALL;

/// 查询串 → 独立面板名：第一个 `panel=` 的值按白名单认，认不出（或没有 `panel`）为 `None`（全屏悬浮层）。
pub(crate) fn solo_from_search(search: &str) -> Option<PanelName> {
    let query = search.strip_prefix('?').unwrap_or(search);
    let value = query.split('&').find_map(|pair| {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        (key == "panel").then_some(value)
    })?;
    SOLO_PANEL_NAMES.into_iter().find(|p| p.as_str() == value)
}

/// 本窗口的独立面板名（读 `location.search`；取不到按全屏层）。
pub(crate) fn solo_panel() -> Option<PanelName> {
    let search = web_sys::window()
        .and_then(|w| w.location().search().ok())
        .unwrap_or_default();
    solo_from_search(&search)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panel_param_maps_whitelist_only() {
        assert_eq!(solo_from_search(""), None);
        assert_eq!(solo_from_search("?page=overlay"), None);
        assert_eq!(solo_from_search("?panel=deck"), Some(PanelName::Deck));
        assert_eq!(
            solo_from_search("?panel=opp&lang=en-US"),
            Some(PanelName::Opp)
        );
        assert_eq!(
            solo_from_search("?lang=en-US&panel=bg"),
            Some(PanelName::Bg)
        );
        assert_eq!(solo_from_search("panel=arena"), Some(PanelName::Arena));
        assert_eq!(solo_from_search("?panel=main"), None, "白名单外");
        assert_eq!(solo_from_search("?panel="), None);
        assert_eq!(solo_from_search("?panel"), None);
        assert_eq!(solo_from_search("?xpanel=deck"), None);
    }

    /// URLSearchParams.get 取第一个：第一个不合法时不往后找。
    #[test]
    fn first_panel_param_wins() {
        assert_eq!(
            solo_from_search("?panel=opp&panel=deck"),
            Some(PanelName::Opp)
        );
        assert_eq!(solo_from_search("?panel=nope&panel=deck"), None);
    }

    /// 白名单与宿主 `ExtraPanel::url_query`（`panel=deck` …）、TS `SOLO_PANEL_NAMES` 同序同名。
    #[test]
    fn whitelist_is_ts_order() {
        let names: Vec<&str> = SOLO_PANEL_NAMES.iter().map(|p| p.as_str()).collect();
        assert_eq!(names, ["deck", "opp", "bg", "arena"]);
    }
}
