//! M-00 主窗壳（台账 C.md §1.1 M-00；TS `app.ts` 导航 / 侧栏 / 横幅 / 入口段 + `ui/deepLink.ts` /
//! `ui/tip.ts` / `ui/disclosure.ts`）。
//!
//! - [`AppCtx`]（WASM-BRIEF-w1 §2 约定）：整帧状态、取词句柄、当前页签，由 [`MainApp`] `provide_context`，
//!   页面用 [`use_app`] 取；整帧的类型是主窗投影 [`MainState`]（`AppState` 里主窗读的顶层字段，`frame.rs`）；
//! - [`Tab`]：侧栏六页 + 组卡器（`Builder`：TS 里组卡器与卡组库同页，`#builder-section`，所以它路由到
//!   卡组库页、导航高亮卡组库、深链锚点是组卡器区块）；
//! - 导航可见性（普通 / 专家模式、竞技场「有上下文才出现」、卡组库「被点名即露出」）是纯函数，原生可测。
//!
//! 页面组件的约定：根节点是与 `index.html` 相同的 `<section id="tab-<key>" class="tab">`；壳只挂当前页，
//! 并在它上屏后按 id 给 `.tab` 补 `.active`（同 TS `activateTab`），页面自己写 `class:active` 也不冲突。

mod delegates;
mod frame;
mod shell;

use std::sync::Arc;

use leptos::prelude::*;

use crate::i18n::Tr;

// 反应式原生 title 经 tip 委托写（hover 中的锚点只改暂存值，NEW-hmui-b1-15；是不是 hover 锚点见 is_tip_anchor，R13-X3）；
// 悬浮层经 set_tip_host 登记自己的 tip 委托，共用部件（CardRow）在那里认的是悬浮层的锚点（fix14-prereq）
pub(crate) use delegates::{is_tip_anchor, set_native_title, set_tip_host, TipHost};
// 深链入口（切页 + 锚点高亮；页面经它跳设置行 / 状态页按钮，r10-gaps-b）
pub(crate) use shell::deep_link;
// 主窗整帧的解码类型（`AppState` 的主窗投影，体积规约 W-10）：页面里要写帧类型时用它；`hs` 子树是主窗精简结构
// `MainHs`（二级投影，`frame/slim.rs`），设置页热键行按它取宿主报的注册失败
pub use frame::{MainHs, MainState};
pub use shell::MainApp;

/// 主窗上下文（WASM-BRIEF-w1 §2 约定字段）。
#[derive(Clone, Copy)]
pub struct AppCtx {
    /// 宿主整帧的主窗投影（合帧后；首帧前为 `None`）：只有主窗读的顶层字段（[`MainState`]），字段名与 `AppState`
    /// 相同（`hs` / `cards_db` / `opp` / `game` 是只含主窗读的字段的精简结构）；不含 `i18n`——取词一律用 [`AppCtx::tr`]
    pub state: RwSignal<Option<Arc<MainState>>>,
    pub tr: Tr,
    /// 当前页签。页面可直接 `set`：切到当前模式下不可见的竞技场 / 卡组库等于「点名」，壳会就地露出
    pub tab: RwSignal<Tab>,
}

/// 取主窗上下文（须在 [`MainApp`] 之下的组件里调用）。
pub fn use_app() -> AppCtx {
    expect_context::<AppCtx>()
}

/// 主窗页签（WASM-BRIEF-w1 §2 约定变体）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Tab {
    #[default]
    Status,
    Deck,
    DeckLib,
    /// 组卡器：与卡组库同页（`#tab-decklib` 里的 `#builder-section`）
    Builder,
    Matches,
    Arena,
    Settings,
}

impl Tab {
    /// 侧栏导航的六页（与 `index.html` 的 `.nav-btn[data-tab]` 同序）。
    pub const NAV: [Tab; 6] = [
        Tab::Status,
        Tab::Deck,
        Tab::DeckLib,
        Tab::Matches,
        Tab::Arena,
        Tab::Settings,
    ];

    /// 页面本体：组卡器落在卡组库页，其余是自己。
    pub fn page(self) -> Tab {
        match self {
            Tab::Builder => Tab::DeckLib,
            other => other,
        }
    }

    /// `data-tab` 值 / 深链与 `focus-main` 事件里的页名。
    pub fn key(self) -> &'static str {
        match self.page() {
            Tab::Status => "status",
            Tab::Deck => "deck",
            Tab::Matches => "matches",
            Tab::Arena => "arena",
            Tab::Settings => "settings",
            Tab::DeckLib | Tab::Builder => "decklib",
        }
    }

    /// 页名 → 页签（`builder` 也认）；不认识的返回 `None`（调用方落回状态页）。
    pub fn from_key(key: &str) -> Option<Tab> {
        Some(match key {
            "status" => Tab::Status,
            "deck" => Tab::Deck,
            "decklib" => Tab::DeckLib,
            "builder" => Tab::Builder,
            "matches" => Tab::Matches,
            "arena" => Tab::Arena,
            "settings" => Tab::Settings,
            _ => return None,
        })
    }

    /// 页容器 id（`#tab-<key>`）。
    pub fn section_id(self) -> &'static str {
        match self.page() {
            Tab::Status => "tab-status",
            Tab::Deck => "tab-deck",
            Tab::Matches => "tab-matches",
            Tab::Arena => "tab-arena",
            Tab::Settings => "tab-settings",
            Tab::DeckLib | Tab::Builder => "tab-decklib",
        }
    }

    /// 切到这一页后要滚到的锚点（组卡器区块）。
    pub fn anchor(self) -> Option<&'static str> {
        (self == Tab::Builder).then_some("builder-section")
    }

    /// 侧栏图标（`index.html` 同款）。
    fn icon(self) -> &'static str {
        match self.page() {
            Tab::Status => "#i-status",
            Tab::Deck => "#i-deck",
            Tab::Matches => "#i-matches",
            Tab::Arena => "#i-arena",
            Tab::Settings => "#i-settings",
            Tab::DeckLib | Tab::Builder => "#i-library",
        }
    }

    /// 侧栏文案键。
    fn nav_key(self) -> &'static str {
        match self.page() {
            Tab::Status => "nav.status",
            Tab::Deck => "nav.deck",
            Tab::Matches => "nav.matches",
            Tab::Arena => "nav.arena",
            Tab::Settings => "nav.settings",
            Tab::DeckLib | Tab::Builder => "nav.decklib",
        }
    }

    /// 页头 h1 的文案键（`index.html` 各页 `.page-head h1[data-i18n]`）。
    fn title_key(self) -> &'static str {
        match self.page() {
            Tab::Status => "status.title",
            Tab::Deck => "deck.title",
            Tab::Matches => "matches.title",
            Tab::Arena => "arena.title",
            Tab::Settings => "settings.title",
            Tab::DeckLib | Tab::Builder => "nav.decklib",
        }
    }

    /// 还没迁到 WASM 的页在哪一批迁（占位页上写明）；批 1 已迁的返回 `None`。
    fn pending_batch(self) -> Option<u8> {
        match self.page() {
            Tab::Deck | Tab::Arena => None,
            Tab::Settings => Some(3),
            Tab::Status | Tab::Matches | Tab::DeckLib | Tab::Builder => Some(2),
        }
    }
}

/// 普通模式保留的侧栏页（TS `NORMAL_NAV_TABS`，白名单：新增页默认只给专家）。
const NORMAL_NAV_TABS: [Tab; 4] = [Tab::Status, Tab::Deck, Tab::Matches, Tab::Settings];

/// 某页在当前模式下该不该出现在侧栏（TS `navTabVisible`）：专家全露；普通模式竞技场要「见过上下文」、
/// 卡组库要「被点名」，其余按白名单。
pub fn nav_tab_visible(tab: Tab, expert: bool, arena_seen: bool, decklib_named: bool) -> bool {
    if expert {
        return true;
    }
    match tab.page() {
        Tab::Arena => arena_seen,
        Tab::DeckLib if decklib_named => true,
        page => NORMAL_NAV_TABS.contains(&page),
    }
}

/// 侧栏某页露不露（壳用）：首帧前（`expert` 为 `None`）六项全露——TS `syncNavVisibility` 在 `!state` 时不动 DOM、
/// index.html 静态六项全显（NEW-hmui-b1-06）；有帧后按 [`nav_tab_visible`]。
pub fn nav_tab_shown(
    tab: Tab,
    expert: Option<bool>,
    arena_seen: bool,
    decklib_named: bool,
) -> bool {
    expert.is_none_or(|expert| nav_tab_visible(tab, expert, arena_seen, decklib_named))
}

/// 「这个人玩竞技场」的现成信号（TS `hasArenaContext`）：读宿主 `StatusVM.arenaContext`（w1-host `3d880077`：
/// 全量轮次数 / 本赛季轮次数 / 三选一评分 / SetDraftMode / 侧车候选 / 当前是竞技场局 / 活动集战绩里有竞技场局，
/// 任一即真）。不在前端重算（C.md §4.3；NEW-hmui-b1-07：此前前端现算且缺「战绩里有竞技场局」这条兜底）。
/// 帧里没有 `status`（旧宿主 / 样例帧）时按没有上下文；「一经出现本次会话不再隐藏」的粘滞在壳里。
pub fn has_arena_context(state: &MainState) -> bool {
    state.status.as_ref().is_some_and(|s| s.arena_context)
}

/// 竞技场 / 地下竞技场对局类型（TS `isArenaLiveGameType`）。
pub fn is_arena_game_type(game_type: Option<&str>) -> bool {
    matches!(game_type, Some("GT_ARENA" | "GT_UNDERGROUND_ARENA"))
}

/// 更新横幅要不要出、出哪个版本（TS `syncUpdateBanner`）：有新版本且不是用户永久关闭过的那个。
pub fn update_banner_version<'a>(
    update_available: Option<&'a str>,
    last_seen: &str,
) -> Option<&'a str> {
    update_available.filter(|v| !v.is_empty() && *v != last_seen)
}

/// 侧栏版本号（TS `appVersionLabel`：去掉一个前导 v / V 再补 `v`）。
pub fn app_version_label(raw: &str) -> String {
    let bare = raw
        .strip_prefix('v')
        .or_else(|| raw.strip_prefix('V'))
        .unwrap_or(raw);
    format!("v{bare}")
}

/// 剪贴板横幅里的卡组码预览（TS：超过 12 字截断加省略号）。
pub fn clipboard_preview(code: &str) -> String {
    if code.chars().count() > 12 {
        let head: String = code.chars().take(12).collect();
        format!("{head}…")
    } else {
        code.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tab_keys_round_trip() {
        for tab in Tab::NAV {
            assert_eq!(Tab::from_key(tab.key()), Some(tab));
            assert_eq!(tab.section_id(), format!("tab-{}", tab.key()));
        }
        assert_eq!(Tab::from_key("builder"), Some(Tab::Builder));
        assert_eq!(Tab::from_key("nope"), None);
    }

    #[test]
    fn builder_routes_to_decklib_with_anchor() {
        assert_eq!(Tab::Builder.page(), Tab::DeckLib);
        assert_eq!(Tab::Builder.key(), "decklib");
        assert_eq!(Tab::Builder.section_id(), "tab-decklib");
        assert_eq!(Tab::Builder.anchor(), Some("builder-section"));
        assert_eq!(Tab::DeckLib.anchor(), None);
    }

    #[test]
    fn only_deck_and_arena_are_migrated_in_batch_1() {
        assert_eq!(Tab::Deck.pending_batch(), None);
        assert_eq!(Tab::Arena.pending_batch(), None);
        assert_eq!(Tab::Status.pending_batch(), Some(2));
        assert_eq!(Tab::Builder.pending_batch(), Some(2));
        assert_eq!(Tab::Settings.pending_batch(), Some(3));
    }

    #[test]
    fn expert_sees_every_tab() {
        for tab in Tab::NAV {
            assert!(nav_tab_visible(tab, true, false, false));
        }
    }

    #[test]
    fn normal_mode_whitelist_and_sticky_exceptions() {
        assert!(nav_tab_visible(Tab::Status, false, false, false));
        assert!(nav_tab_visible(Tab::Deck, false, false, false));
        assert!(nav_tab_visible(Tab::Matches, false, false, false));
        assert!(nav_tab_visible(Tab::Settings, false, false, false));
        assert!(!nav_tab_visible(Tab::DeckLib, false, false, false));
        assert!(!nav_tab_visible(Tab::Builder, false, false, false));
        assert!(!nav_tab_visible(Tab::Arena, false, false, false));
        assert!(
            nav_tab_visible(Tab::Arena, false, true, false),
            "见过竞技场上下文"
        );
        assert!(
            nav_tab_visible(Tab::DeckLib, false, false, true),
            "卡组库被点名"
        );
        assert!(nav_tab_visible(Tab::Builder, false, false, true));
    }

    #[test]
    fn every_tab_is_shown_before_the_first_frame() {
        for tab in Tab::NAV {
            assert!(nav_tab_shown(tab, None, false, false), "首帧前六项全露");
        }
        assert!(!nav_tab_shown(Tab::Arena, Some(false), false, false));
        assert!(nav_tab_shown(Tab::Arena, Some(true), false, false));
        assert!(nav_tab_shown(Tab::DeckLib, Some(false), false, true));
    }

    /// NEW-hmui-b1-07：竞技场上下文只读宿主 `status.arenaContext`，前端不再按 hs 字段重算。
    #[test]
    fn arena_context_reads_host_status() {
        use hm_contract::types::StatusVM;
        assert!(
            !has_arena_context(&MainState::default()),
            "没有 status 按没有上下文"
        );
        // 主窗投影的 `hs` 里没有竞技场轮次等字段（二级投影），前端无从重算
        let mut s = MainState {
            status: Some(StatusVM::default()),
            ..MainState::default()
        };
        assert!(!has_arena_context(&s), "宿主说没有就没有");
        s.status = Some(StatusVM {
            arena_context: true,
            ..StatusVM::default()
        });
        assert!(has_arena_context(&s));
        assert!(is_arena_game_type(Some("GT_UNDERGROUND_ARENA")));
        assert!(!is_arena_game_type(Some("GT_RANKED")));
    }

    #[test]
    fn update_banner_hides_dismissed_version() {
        assert_eq!(update_banner_version(Some("1.2.0"), ""), Some("1.2.0"));
        assert_eq!(update_banner_version(Some("1.2.0"), "1.2.0"), None);
        assert_eq!(update_banner_version(Some(""), ""), None);
        assert_eq!(update_banner_version(None, "1.1.0"), None);
    }

    /// LOG-r13 §6.3 P3（fix14-prereq）：壳里的聚焦一律经 `feedback::focus_quietly`（TS `focus({ preventScroll: true })`），
    /// 不再有裸 `.focus()`——更新红点那次此前先瞬跳一次、再做平滑的 nearest 滚动。只看非注释行。
    #[test]
    fn shell_focuses_without_scrolling() {
        let code = include_str!("shell.rs")
            .lines()
            .filter(|l| !l.trim_start().starts_with("//"))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            !code.contains(".focus()"),
            "shell.rs 不得有裸 .focus()（改用 feedback::focus_quietly）"
        );
        let dot = &code[code.find("let on_dot = ").expect("更新红点的点击处理")..];
        let dot = &dot[..dot.find("let on_lang = ").expect("on_dot 之后是 on_lang")];
        assert!(
            dot.contains("feedback::focus_quietly(&banner)"),
            "更新横幅聚焦须不滚动"
        );
        assert!(
            dot.contains("scroll_into_view(&banner, \"nearest\", true)"),
            "滚动只走这一次平滑的 nearest"
        );
    }

    #[test]
    fn version_label_normalizes_prefix() {
        assert_eq!(app_version_label("0.9.3"), "v0.9.3");
        assert_eq!(app_version_label("v0.9.3"), "v0.9.3");
        assert_eq!(app_version_label("V1.0.0"), "v1.0.0");
    }

    #[test]
    fn clipboard_preview_truncates_after_12_chars() {
        assert_eq!(clipboard_preview("AAECAf0E"), "AAECAf0E");
        assert_eq!(clipboard_preview("AAECAf0EBsQB"), "AAECAf0EBsQB");
        assert_eq!(clipboard_preview("AAECAf0EBsQBx"), "AAECAf0EBsQB…");
    }
}
