//! O-06 竞技场选秀悬浮层（WASM 批 5，w5-arena）：全屏三选一舞台 `#arena-draft-stage`（[`ArenaStage`]）与
//! 独立竞技场窗的列表面板 `#arena-draft-panel`（[`ArenaDraftPanel`]）。平移 TS `overlayConstructed/arena.ts`。
//!
//! 「画哪一支、每格写什么数字上什么色、提示里说哪几句」在 r10 起已下沉到宿主（`hm_data::arena::draft_view`，
//! 契约 `hm_contract::arena_draft::ArenaDraftVM`，随帧在 `AppState.arenaDraft`）；本模块只按 VM 建 DOM，
//! 不比阈值、不拼句。前端只剩两件事：舞台几何（1.4H × H、默认居中、`overlayPosArena` 落位，`overlay::geometry`）
//! 与格内字号变量 `--arena-draft-font-scale`（`overlay_stage_scale`）。
//!
//! # TS → Rust 对照
//!
//! | TS（`arena.ts`） | Rust |
//! | --- | --- |
//! | `renderArenaDraftUnderCards` / `appendArenaCardHead` / `appendArenaStat` / `appendArenaPackageStat` | `stage::stage_body` + `stage::widget_view` |
//! | `renderArenaRedraftStage` / `arenaRedraftLine` | `StageBody::Redraft` / `stage::redraft_line` |
//! | `renderArenaDraftMiss` | `StageBody::Miss` |
//! | `layoutArenaDraftStage`（几何键去重） | `stage::stage_root` 的几何 `Memo` + `Effect`（与上次写入值比较） |
//! | `hideArenaDraftUi` / 热键收起舞台（`overlay.ts` `applyHotkeyPanelHides`） | `stage::stage_root` 的 `shown` |
//! | `renderArenaDraftListPanel` / `appendArenaRedraftSection` | `list::list_model` + `list::list_body_view` |
//! | `renderArenaDraftPanel` 的显隐分支（`drafting` / `inGame` / `soloPanel`） | 宿主 `OverlayVM.panels.arenaStage` / `.solo.arena`（壳的 `panel_root_class`） |
//! | 内容指纹 `lastFp.arena` | 子树 `Memo`（内容不变不通知）+ tachys 原位按值比较 |
//!
//! # 与 TS 的已知差异（报告 `impl/r14/reports/w5-arena.md` 逐条列出）
//!
//! - 舞台不在屏上时（选秀结束 / 进对局）TS 留着上一次的 DOM 不清；这里的两个内容 `Memo` 同样保留上一次的结论
//!   （宿主此时不发 `arenaDraft`），隐藏中的节点不多做一次整块清空。
//! - TS 拖动中（`isPointerHeld`）与松手到回显前（`resolvePendingPos`）每帧都要守着不写几何；这里几何只在
//!   视口 / `overlayPosArena` / 显隐变化时才重算，拖动中这些都不变，回显到达才按新设置写一次。

mod list;
mod stage;

use hm_contract::types::UiText;
use leptos::prelude::*;

use crate::i18n::Tr;

/// 全屏悬浮层的三选一评分舞台 `#arena-draft-stage`（含左上角拖柄 `#arena-draft-handle` 与内容区
/// `#arena-draft-options`）。独立面板窗里也渲染（同一份骨架），恒带 `hidden`。
#[component]
pub(crate) fn ArenaStage() -> AnyView {
    stage::stage_root().into_any()
}

/// 竞技场列表面板 `#arena-draft-panel`：只在独立竞技场窗（`?panel=arena`）里出现；全屏层与其余独立窗里
/// 照骨架留着、恒带 `hidden`（显隐由壳的 `panel_root_class` 判）。
#[component]
pub(crate) fn ArenaDraftPanel(
    /// 本窗口是独立竞技场窗
    solo: bool,
) -> AnyView {
    list::list_root(solo).into_any()
}

/// 宿主文案渲染成串（规则见 [`crate::ui_text`]）。
fn text(tr: Tr, lang: &str, t: &UiText) -> String {
    crate::ui_text::render(tr, t, lang)
}

/// 可选宿主文案：缺省、或渲染出空串，都按「没有」处理（TS `setTip(el, '')` 摘属性、`filter(Boolean)` 丢空段）。
fn text_opt(tr: Tr, lang: &str, t: Option<&UiText>) -> Option<String> {
    t.map(|t| text(tr, lang, t)).filter(|s| !s.is_empty())
}

/// 原生单测共用：只给出用例要看值的键，其余回显键名（同 TS 用例的 zhDict 子集）。
#[cfg(test)]
fn tr_with(pairs: &[(&str, &str)]) -> Tr {
    use std::collections::HashMap;

    let tr = Tr::default();
    let dict: HashMap<String, String> = pairs
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect();
    tr.set(crate::i18n::I18n::new("zh-CN".to_owned(), dict));
    tr
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_opt_drops_missing_and_empty() {
        let tr = tr_with(&[("arena.offerRecommended", "推荐")]);
        assert_eq!(text_opt(tr, "zh-CN", None), None);
        assert_eq!(text_opt(tr, "zh-CN", Some(&UiText::raw(""))), None);
        assert_eq!(
            text_opt(tr, "zh-CN", Some(&UiText::key("arena.offerRecommended"))),
            Some("推荐".to_owned())
        );
        assert_eq!(
            text(tr, "zh-CN", &UiText::raw("52.3 / 47.0")),
            "52.3 / 47.0"
        );
    }
}
