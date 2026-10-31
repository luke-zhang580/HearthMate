//! 悬浮层包（`overlay.html`，trunk `data-bin="hm-ui-overlay"`）：悬浮层 PoC + 状态页打点 PoC，不链入主窗页面，
//! 见 [`hm_ui::run_overlay_window`]。

fn main() {
    hm_ui::run_overlay_window();
}
