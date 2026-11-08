//! 渲染层 / 悬浮层样式 / 窗口壳修复的回归锁（CSS / 文案那一半）。
//!
//! 读 `src/renderer/styles/*.css` / `locales/*.json`；渲染层前提读 hm-ui，契约前提读 Rust 契约真源。纯函数一半
//! （几何、柱高、协同键）有 hm-ui / 宿主原生用例，不在这里。独立面板窗去框与拖动区、搜索框皮肤、面板标题收缩、手牌标记
//! 胶囊与舞台、留牌舞台、奥秘浮窗穿透已改成 hm-browser cascade-smoke 的 `LAYOUT-OVL-SOLO` / `LAYOUT-PAGES` /
//! `LAYOUT-OVL-PANEL` / `LAYOUT-OVL-STAGE` 在真页面里量。

use super::{locale, must, must_not, read, read_raw, slice_to, text, MAIN, OVERLAY};
use crate::util::js_re;

/// `css.slice(css.indexOf(sel), css.indexOf('}', start))`：从选择器起到其后第一个 `}`；选择器找不到返回空串。
fn rule_from(css: &str, sel: &str) -> String {
    css.find(sel)
        .map_or(String::new(), |at| slice_to(css, at, "}", at).to_string())
}

/// 交手阵容显隐交给 CSS :hover，重建 #bg-main 不再把展开态弄丢（P2-21）。渲染层一半读 hm-ui
/// `overlay/bg/heroes.rs`：阵容浮层恒挂 `.bg-last-board`、不靠切 `hidden`，150 ms 宽限是组上的 `linger` 类。
#[test]
fn p2_21_last_board_shown_by_css_hover() {
    let heroes = read("crates/hm-ui/src/overlay/bg/heroes.rs");
    must(
        &heroes,
        r#"class="bg-last-board""#,
        "阵容浮层不再恒挂 .bg-last-board",
    );
    must_not(
        &heroes,
        r"bg-last-board hidden|class:hidden",
        "阵容浮层又靠切 hidden 显隐",
    );
    must(
        &heroes,
        r#""bg-hero-group linger""#,
        "宽限不再是组上的 linger 类",
    );
    let css = read_raw(OVERLAY);
    must(
        &css,
        r"\.bg-hero-group:hover > \.bg-last-board,\s*\n\.bg-hero-group\.linger > \.bg-last-board \{[^}]*display: block;",
        "悬停 / 宽限时展开阵容的规则不见了",
    );
    // 默认收起写在 .bg-last-board 自身，不再依赖渲染层挂 .hidden
    must(
        &css,
        r"\.bg-last-board \{[^}]*display: none;",
        ".bg-last-board 默认要收起",
    );
    must_not(
        &css,
        r"\.bg-last-board\.hidden \{",
        ".bg-last-board.hidden 规则又回来了",
    );
}

/// 组卡器标准过滤过期提示的文案（X-07）。
#[test]
fn x_07_standard_sets_stale_copy() {
    for lang in ["zh-CN", "en-US"] {
        let dict = locale(lang);
        assert!(
            !text(&dict, "builder.standardSetsStale").trim().is_empty(),
            "{lang} 缺 builder.standardSetsStale"
        );
    }
}

/// 卡组统计失败的两条文案齐备（失败有记忆本身由 DOM 用例覆盖；N02）。
#[test]
fn n02_record_failed_copy() {
    for lang in ["zh-CN", "en-US"] {
        let dict = locale(lang);
        assert!(
            !text(&dict, "decklib.recordFailed").trim().is_empty(),
            "{lang} decklib.recordFailed 不得为空"
        );
    }
}

/// 组卡器结果行（<button>）拿到深色皮肤，不再是系统默认按钮（P2-26）。
#[test]
fn p2_26_builder_result_rows_skinned() {
    let css = read_raw(MAIN);
    let start = css
        .find("#builder-results .card-row,\n#builder-list .card-row {")
        .filter(|&at| at > 0)
        .expect("缺 #builder-results/.card-row 规则");
    let rule = slice_to(&css, start, "}", start);
    for decl in [
        "appearance: none;",
        "background: var(--hm-surface-1);",
        "color: var(--hm-text);",
        "border: 1px solid var(--hm-line);",
        "border-radius: var(--hm-radius-md);",
        "font: inherit;",
    ] {
        assert!(rule.contains(decl), ".card-row 缺 {decl}");
    }
    must(
        &css,
        r"#builder-results \.card-row:hover \{[^}]*background: var\(--hm-surface-hover\);",
        "结果行悬停底色",
    );
    must(
        &css,
        r"#builder-results \.card-row:focus-visible \{[^}]*outline: 2px solid var\(--hm-accent\);",
        "结果行焦点环",
    );
}

/// 组卡器搜索结果行没有卡图贴底，卡名不得沿用 tokens.css 的「压卡图白字」色阶（IR-H2-01）。
#[test]
fn ir_h2_01_builder_result_names_use_plain_text() {
    let css = read_raw(MAIN);
    let name_at = css
        .find("#builder-results .card-row .name,\n#builder-list .card-row .name {")
        .filter(|&at| at > 0)
        .expect("缺 #builder-results/#builder-list .card-row .name 规则");
    must(
        slice_to(&css, name_at, "}", name_at),
        r"color: var\(--hm-text\);",
        "搜索结果卡名必须显式取普通文字色",
    );
    let gem_at = css
        .find("#builder-results .card-row .gem,\n#builder-list .card-row .gem {")
        .filter(|&at| at > 0)
        .expect("缺 #builder-results/#builder-list .card-row .gem 规则");
    must_not(
        slice_to(&css, gem_at, "}", gem_at),
        r"color:\s*var\(--hm-text-2\)",
        "宝石数字不得覆盖成 --hm-text-2",
    );
}

/// 名次分布柱按像素算高，柱高与局数成正比而不是一律 2px（P2-27）：这里锁 CSS 一半（柱高算法在 hm-ui
/// `pages/matches/bg_stats.rs` 原生用例）。
#[test]
fn p2_27_place_wall_fits_full_bar() {
    let css = read_raw(MAIN);
    // 轨道 40 + 2 间距 + 一行 11px 标签，墙高必须容得下满格柱
    must(
        &css,
        r"\.bg-place-wall \{[^}]*height: 60px;",
        "名次墙高不是 60px",
    );
    must(
        &css,
        r"\.bg-place-wall \.col i \{[^}]*flex-shrink: 0;",
        "名次柱不得被压缩",
    );
}

/// 悬浮层穿透白名单（契约 `hm-contract/src/overlay.rs` 的 `OVERLAY_IGNORE_CLOSEST_SEL` 字面，hm-ui 直接用它）。
fn ignore_closest_sel() -> String {
    let contract = read("crates/hm-contract/src/overlay.rs");
    js_re(r#"pub const OVERLAY_IGNORE_CLOSEST_SEL: &str = "([^"]*)";"#)
        .captures(&contract)
        .map(|c| c[1].to_string())
        .expect("hm-contract overlay.rs 缺 OVERLAY_IGNORE_CLOSEST_SEL")
}

/// 舞台规则（`<stage> {` 到其后第一个 `}`）：不夹宽、不靠 transform 居中、整块穿透。
fn assert_stage_rule(css: &str, stage: &str) {
    let rule = rule_from(css, &format!("{stage} {{"));
    assert!(!rule.is_empty(), "缺少 {stage}");
    assert!(!rule.contains("max-width"), "{stage} 仍有 max-width");
    assert!(
        !js_re(r"(?:^|[;{])\s*transform\s*:").is_match(&rule),
        "{stage} 仍靠 transform 居中"
    );
    assert!(
        rule.contains("pointer-events: none;"),
        "舞台必须继续穿透游戏点击"
    );
}

/// 舞台有拖动手柄、被穿透白名单放行，CSS 不再写 max-width:100vw（P2-30）。渲染层前提读 hm-ui（拖柄节点
/// `overlay/arena/stage.rs`、拖拽落盘键 `overlay/drag.rs`）与契约的穿透白名单（`hm-contract/src/overlay.rs`）。
#[test]
fn p2_30_arena_stage_handle_and_whitelist() {
    let css = read_raw(OVERLAY);
    assert_stage_rule(&css, ".arena-draft-stage");
    must(
        &css,
        r"\.arena-draft-stage \.arena-draft-handle \{[^}]*pointer-events: auto;",
        "拖柄要接指针",
    );
    must(
        &read("crates/hm-ui/src/overlay/arena/stage.rs"),
        r#"id="arena-draft-handle""#,
        "hm-ui 三选一舞台没有拖柄节点",
    );
    must(
        &read("crates/hm-ui/src/overlay/drag.rs"),
        r#"Self::Stage\(StageKey::Arena\) => "overlayPosArena""#,
        "三选一舞台拖拽不再落 overlayPosArena",
    );
    // 手柄必须在穿透白名单里，否则鼠标压根点不到它
    let white = ignore_closest_sel();
    assert!(white.contains(".arena-draft-handle"));
    assert!(white.contains(".panel"));
}

/// deck.source==='none' 不再显示成「自动检测」（P3）。契约一半读真源 `crates/hm-contract/src/types.rs` 的
/// `DeckSource` 三态。
#[test]
fn p3_deck_source_none_is_not_auto() {
    for lang in ["zh-CN", "en-US"] {
        let dict = locale(lang);
        for k in ["deck.source.auto", "deck.source.manual", "deck.source.none"] {
            assert!(!text(&dict, k).is_empty(), "{lang} 缺 {k}");
        }
        assert_ne!(
            text(&dict, "deck.source.none"),
            text(&dict, "deck.source.auto")
        );
    }
    let types = read("crates/hm-contract/src/types.rs");
    let at = types
        .find("pub enum DeckSource {")
        .expect("契约缺 DeckSource");
    let body = slice_to(&types, at, "}", at);
    let wire: Vec<String> = js_re(r#"#\[serde\(rename = "([a-z]+)"\)\]"#)
        .captures_iter(body)
        .map(|c| c[1].to_string())
        .collect();
    assert_eq!(wire, ["auto", "manual", "none"], "DeckSource 不再是三态");
    // DeckVM.source 用的就是它
    must(
        &types,
        r"pub source: DeckSource",
        "DeckVM.source 不再是 DeckSource",
    );
}
