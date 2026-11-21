//! 悬浮层视觉修复的样式锁。要按皮肤令牌算对比度的一条在 `crates/hm-contract/tests/css_locks.rs`。
//!
//! 读 hm-ui 源码的前提：
//! - 样式表加载顺序：hm-ui `boot.rs` 的 `Page::stylesheets`；
//! - 渲染层确实有产出点：`crates/hm-ui/src/overlay/bg/`、`crates/hm-ui/src/overlay/arena/stage.rs`、
//!   `crates/hm-ui/src/overlay/stage/mulligan.rs`。
//!
//! HUD 胶囊组的收缩折行、锁定角标（带锁图标、不挂 aria-hidden 的按钮，Alt 窥视时换强调色并接指针）已改成
//! hm-browser cascade-smoke 的 `LAYOUT-OVL-PANEL` /
//! `LAYOUT-OVL-LOCK` 在真页面里量。

//! 已迁出的布局断言见 hm-browser 的 LAYOUT-PAGES 与 LAYOUT-OVL-{BG,TEXT,SKIN,ARENA}。

use super::{forced_colors_block, must, must_not, read, rule_body, OVERLAY, TOKENS};

/// 浅色底片名单与 .bg-hero-row 互不冲突：名字不再是白字，名单里也不该有它。
#[test]
fn light_backing_list_excludes_bg_hero_row() {
    let tokens = read(TOKENS);
    assert!(
        tokens.contains("html[data-base='light'] .row .name > span"),
        "浅色底片名单不见了"
    );
    assert!(
        !tokens.contains("html[data-base='light'] .bg-hero-row"),
        ".bg-hero-row 不再需要底片"
    );
    // 下个对手行原来单独改成 --hm-text 才可读，现在与普通行同色，特例规则只留字重
    let css = read(OVERLAY);
    must(
        rule_body(&css, ".bg-hero-row.next-opp .name {"),
        "font-weight: 600",
        ".bg-hero-row.next-opp .name 只留字重",
    );
}

/// 强制配色（Windows 高对比度）下靠内阴影 / 彩底表达的状态改用 outline / border + 系统色。
#[test]
fn ui_18_forced_colors_use_outline_and_system_colors() {
    let overlay_css = read(OVERLAY);
    let overlay = forced_colors_block(&overlay_css, OVERLAY);
    // 要改的几类：焦点环、协同高亮三档、关联 / 已知左缘线、推荐格、留牌徽章
    for sel in [
        "button:focus-visible",
        ".row.linked::before",
        ".arena-draft-card-widget.arena-offer-best .arena-draft-card-stats",
        ".mulligan-card-widget.mull-offer-best .mulligan-card-stats",
        ".mulligan-card-badge {",
        ".ohm-chips .ohm-chip.known {",
    ] {
        assert!(overlay.contains(sel), "forced-colors 段漏了 {sel}");
    }
    // 协同高亮三档分别锁定系统色描边；主关联规则排除次关联和来源，避免状态互相覆盖。
    for (sel, outline) in [
        (
            ":is([data-card-id], [data-opp-hand][data-entity-id]).synergy:not(.synergy-secondary):not(.synergy-src) {",
            "outline: 1px dashed Highlight;",
        ),
        (
            ".synergy-secondary {",
            "outline: 1px dotted Highlight;",
        ),
        (
            "[data-card-id].synergy-src {",
            "outline: 2px solid Highlight;",
        ),
    ] {
        must(rule_body(overlay, sel), outline, sel);
    }
    // 强制配色下 box-shadow 被丢弃：这一段里写 box-shadow 等于没写
    must_not(overlay, "box-shadow", "forced-colors 段不能再靠 box-shadow");
    must(overlay, "Highlight", "forced-colors 段缺 Highlight");
    must(overlay, "CanvasText", "forced-colors 段缺 CanvasText");
    // 伪元素色条的背景会被系统换掉：必须钉住
    must(overlay, "forced-color-adjust: none;", "伪元素色条没钉住");
    // 两个窗口共用的卡牌行 / 焦点环在 tokens.css
    let tokens = read(TOKENS);
    let shared = forced_colors_block(&tokens, TOKENS);
    must(
        shared,
        r":focus-visible \{\s*outline: 2px solid Highlight;",
        "tokens.css forced-colors 段的焦点环",
    );
    assert!(
        shared.contains(".hm-cardrow.linked"),
        "tokens.css forced-colors 段漏了主窗关联行"
    );
    assert!(
        shared.contains(".row.arena-offer-best"),
        "tokens.css forced-colors 段漏了推荐行"
    );
    must_not(
        shared,
        "box-shadow",
        "tokens.css forced-colors 段不能靠 box-shadow",
    );
}
