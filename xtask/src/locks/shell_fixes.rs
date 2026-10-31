//! `src/test/renderShellFixes.test.ts`（渲染层 / 悬浮层样式 / 窗口壳修复的回归锁，prep 之后）里的 CSS / 文案半条，
//! 外加 `uiMode.test.ts`「战场部件不吃鼠标」。r15-test-ledger 台账把这些行记为「待迁·css」。
//!
//! 只迁读 `src/renderer/styles/*.css` / `locales/*.json` 的那一半；读 TS 渲染层 / `overlay.html` 的前提改锚 hm-ui
//! （DOM / 类名与 TS 1:1），读 TS 生成物 `src/shared/contract/*.ts` 的改读 Rust 契约真源。纯函数一半（几何、柱高、
//! 协同键）早有 hm-ui / 宿主原生用例，不在本族。

use super::{locale, must, must_not, read, read_raw, slice_to, text, MAIN, OVERLAY, TOKENS};
use crate::util::js_re;

/// `css.slice(css.indexOf(sel), css.indexOf('}', start))`：从选择器起到其后第一个 `}`；选择器找不到返回空串。
fn rule_from(css: &str, sel: &str) -> String {
    css.find(sel)
        .map_or(String::new(), |at| slice_to(css, at, "}", at).to_string())
}

/// renderShellFixes「P1-2：body.solo-panel 同时给出可拖标题栏与无边框窗内的圆角/边框/投影清零」
#[test]
fn p1_2_solo_panel_frame_reset_and_drag_header() {
    let css = read_raw(OVERLAY);
    let panel = match (
        css.find("body.solo-panel .panel {"),
        css.find("body.solo-panel .panel-header {"),
    ) {
        (Some(a), Some(b)) if b > a => &css[a..b],
        _ => "",
    };
    assert!(!panel.is_empty(), "缺少 body.solo-panel .panel 规则");
    for decl in ["border-radius: 0;", "border: none;", "box-shadow: none;"] {
        assert!(panel.contains(decl), "body.solo-panel .panel 缺 {decl}");
    }
    must(
        &css,
        r"body\.solo-panel \.panel-header \{[^}]*-webkit-app-region: drag;",
        "独立窗标题栏要可拖",
    );
}

/// renderShellFixes「P2-21：交手阵容显隐交给 CSS :hover，重建 #bg-main 不再把展开态弄丢」。渲染层一半改锚 hm-ui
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
    // 默认收起写在 .bg-last-board 自身，不再依赖 JS 挂 .hidden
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

/// renderShellFixes「P2-25：组卡器搜索框吃到深色输入框样式，且不改动战绩筛选区的行内尺寸」
#[test]
fn p2_25_search_input_dark_and_filters_unchanged() {
    let css = read_raw(MAIN);
    must(
        &css,
        r"textarea,\s*\ninput\[type='text'\],\s*\ninput\[type='password'\],\s*\ninput\[type='number'\],\s*\ninput\[type='search'\] \{",
        "基础输入框组没纳入 search",
    );
    must(
        &css,
        r"input\[type='search'\]:focus,\s*\nselect:focus \{",
        "search 的焦点样式不见了",
    );
    // 原生控件整体走深色（与 overlay.css 的 html,body{color-scheme:dark} 同口径）
    must(
        &css,
        r"html,\s*\nbody \{[^}]*color-scheme: dark;",
        "main.css 缺 color-scheme: dark",
    );
    // 战绩筛选区显式还原 width/height/margin，避免被新纳入的基础组改样
    let filters = css
        .find(".matches-filters input[type='search'] {")
        .map_or("", |at| &css[at..]);
    let rule = &filters[..filters.find('}').unwrap_or(filters.len())];
    for decl in ["width: auto;", "height: auto;", "margin-bottom: 0;"] {
        assert!(
            rule.contains(decl),
            ".matches-filters input[type='search'] 缺 {decl}"
        );
    }
}

/// renderShellFixes「X-07：组卡器标准过滤过期提示的文案」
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

/// renderShellFixes「N02：卡组统计失败的两条文案齐备（失败有记忆本身由 DOM 用例覆盖）」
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

/// renderShellFixes「P2-26：组卡器结果行（<button>）拿到深色皮肤，不再是系统默认按钮」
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

/// renderShellFixes「IR-E2-08：color-scheme:dark 只留 main.css 一份字面锁定的声明，skin.ts 不再重复用 JS 内联写」
/// 的 CSS 一半（`skin.ts` 那一半随 TS 删除）。
#[test]
fn ir_e2_08_color_scheme_only_in_main_css() {
    let tokens = read_raw(TOKENS);
    let dup = js_re(r"html,\s*\nbody \{[^}]*color-scheme: dark;")
        .find_iter(&tokens)
        .count();
    assert_eq!(
        dup, 0,
        "tokens.css 不该再有 `html, body {{ … color-scheme: dark }}`——那份重复声明是死代码"
    );
}

/// renderShellFixes「IR-H2-01：组卡器搜索结果行没有卡图贴底，卡名不得沿用 tokens.css 的「压卡图白字」色阶」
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

/// renderShellFixes「P2-27：名次分布柱按像素算高，柱高与局数成正比而不是一律 2px」的 CSS 一半（柱高算法在 hm-ui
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

/// renderShellFixes「P2-28：.panel-title 补 min-width:0，ellipsis 真正生效」
#[test]
fn p2_28_panel_title_can_shrink() {
    let css = read_raw(OVERLAY);
    let title = rule_from(&css, ".panel-title {");
    assert!(
        title.contains("min-width: 0;"),
        ".panel-title 缺 min-width:0"
    );
    assert!(title.contains("text-overflow: ellipsis;"));
    // 与 .panel-sub 同口径
    assert!(rule_from(&css, ".panel-sub {").contains("min-width: 0;"));
}

/// renderShellFixes「P2-29 的后继：面板行走 .row 五通道，屏上标记层走 .ohm-chip 胶囊（两套各司其职）」
#[test]
fn p2_29_rows_and_hand_marker_chips_stay_separate() {
    let css = read_raw(OVERLAY);
    assert!(css.len() > 1000, "扫描面为空，断言不作数");
    // 通道 ①：身份已知 / 卡组联动都走行的左缘 2px accent
    must(
        &css,
        r"\.row\.linked::before,\s*\n\.row\.known::before \{",
        "行左缘通道",
    );
    must(&css, r"\.row\.gift \{", "礼物行");
    must(&css, r"\.row\.age-old \.cnt \{", "久持只压右端胶囊");
    // 标记层：胶囊不是圆球——同一枚里同时容得下回合、来源、费用宝石与卡名
    let chip_at = css
        .find(".ohm-chips .ohm-chip {")
        .filter(|&at| at > 0)
        .expect("overlay.css 缺 .ohm-chip 规则");
    let chip = slice_to(&css, chip_at, "}", chip_at);
    assert!(
        chip.contains("display: flex;"),
        "胶囊要能横排多格，不是单字符圆球"
    );
    assert!(chip.contains("border-radius: 999px;"), "胶囊是全圆角");
    must_not(chip, r"border-radius:\s*50%", "50% 圆角等于退回 30px 圆球");
    // 缩放只作用到胶囊自身，舞台恒 1:1（P2-23）
    assert!(chip.contains("transform: translateX(-50%) scale(var(--ohm-scale, 1));"));
    assert!(chip.contains("transform-origin: center center;"));
    for sel in [
        ".ohm-chip .ohm-gem",
        ".ohm-chip .ohm-name",
        ".ohm-chip .ohm-turn",
    ] {
        assert!(css.contains(sel), "缺 {sel}（胶囊四格里少一格）");
    }
    // 舞台自身不得被整体缩放 / 夹宽：几何全由 JS 按像素写
    let stage_at = css
        .find(".ohm-stage {")
        .filter(|&at| at > 0)
        .expect("overlay.css 缺 .ohm-stage 规则");
    let stage = slice_to(&css, stage_at, "}", stage_at);
    assert!(
        stage.contains("pointer-events: none;"),
        "舞台整块吃鼠标会吞掉游戏点击"
    );
    must_not(
        stage,
        "max-width:",
        "舞台不得被 max-width 夹宽（P2-30 的教训）",
    );
    must_not(
        stage,
        r"(?:^|[;{])\s*transform\s*:",
        "舞台不得整体 transform（P2-23）",
    );
}

/// hm-ui 穿透白名单（`overlay/geometry.rs` 的 `OVERLAY_IGNORE_CLOSEST_SEL` 字面）。
fn ignore_closest_sel() -> String {
    let geometry = read("crates/hm-ui/src/overlay/geometry.rs");
    js_re(r#"const OVERLAY_IGNORE_CLOSEST_SEL: &str = "([^"]*)";"#)
        .captures(&geometry)
        .map(|c| c[1].to_string())
        .expect("geometry.rs 缺 OVERLAY_IGNORE_CLOSEST_SEL")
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

/// renderShellFixes「P2-30：舞台有拖动手柄、被穿透白名单放行，CSS 不再写 max-width:100vw」。CSS 一半照搬；
/// `overlay.html` / `overlay.ts` 的前提改锚 hm-ui（拖柄节点 `overlay/arena/stage.rs`、拖拽落盘键 `overlay/drag.rs`、
/// 穿透白名单 `overlay/geometry.rs`）。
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

/// renderShellFixes「留牌舞台：叠在展示牌上方、可拖、进入回合后由 duringMulligan 收起」的 CSS 一半与宿主节点 / 拖拽 /
/// 白名单前提（改锚 hm-ui `overlay/stage/mulligan.rs`、`overlay/drag.rs`、`overlay/geometry.rs`）。收起时机在宿主
/// `hm-core overlay_stage`，不在本族。
#[test]
fn mulligan_stage_above_cards_and_draggable() {
    let css = read_raw(OVERLAY);
    assert_stage_rule(&css, ".mulligan-stage");
    must(
        &css,
        r"\.mulligan-stage \.mulligan-handle \{[^}]*pointer-events: auto;",
        "留牌拖柄要接指针",
    );
    must(
        &css,
        r"\.mulligan-options \{[^}]*top: 16vh;",
        "留牌评分格落位",
    );
    let mulligan = read("crates/hm-ui/src/overlay/stage/mulligan.rs");
    must(
        &mulligan,
        r#"id="mulligan-handle""#,
        "hm-ui 留牌舞台没有拖柄节点",
    );
    must(
        &mulligan,
        r#"id="mulligan-options""#,
        "hm-ui 留牌舞台没有评分格容器",
    );
    must(
        &read("crates/hm-ui/src/overlay/drag.rs"),
        r#"Self::Stage\(StageKey::Mulligan\) => "overlayPosMulligan""#,
        "留牌舞台拖拽不再落 overlayPosMulligan",
    );
    assert!(ignore_closest_sel().contains(".mulligan-handle"));
}

/// renderShellFixes「P3：deck.source==='none' 不再显示成「自动检测」」。契约一半从 TS 生成物
/// `src/shared/contract/cards.ts` 改读真源 `crates/hm-contract/src/types.rs` 的 `DeckSource` 三态。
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

/// `s.slice(at, at + n)`，`n` 按 UTF-16 码元计（同 JS 字符串下标）；落在代理对中间时整字保留。
fn utf16_window(s: &str, at: usize, n: usize) -> &str {
    let mut units = 0;
    let mut end = s.len();
    for (i, c) in s[at..].char_indices() {
        if units >= n {
            end = at + i;
            break;
        }
        units += c.len_utf16();
    }
    &s[at..end]
}

/// uiMode「战场部件不吃鼠标 —— 否则会吞掉屏幕中央的游戏点击」
#[test]
fn board_widgets_ignore_pointer() {
    let css = super::read_min(OVERLAY, 200);
    let at = css
        .find(".secret-cands {")
        .filter(|&at| at > 0)
        .expect("overlay.css 缺 .secret-cands");
    let block = utf16_window(&css, at, 2800);
    must(
        block,
        r"pointer-events:\s*none",
        ".secret-cands 必须 pointer-events: none",
    );
    // UI-03 / D2-29：奥秘浮窗在对手英雄簇右侧、对手手牌下方，底边停在对手随从行之上
    must(
        block,
        r"left:\s*calc\(50% \+ 24vh\)",
        "奥秘浮窗须在对手英雄簇右侧",
    );
    must(block, r"top:\s*11vh", "奥秘浮窗须在对手手牌扇形下方");
    must(
        block,
        r"max-height:\s*20vh",
        "奥秘浮窗底边须停在对手随从行之上",
    );
    must_not(
        block,
        r"--board-inset|top:\s*36vh",
        "旧落位（压随从行）不许回来",
    );
}

#[test]
fn utf16_window_counts_code_units() {
    assert_eq!(utf16_window("a中b𝄞c", 0, 3), "a中b");
    assert_eq!(utf16_window("a中b𝄞c", 1, 2), "中b");
    // 跨边界的代理对整字保留（JS 会切出半个代理项，Rust 字符串表示不了）
    assert_eq!(utf16_window("a中b𝄞c", 1, 3), "中b𝄞");
    assert_eq!(utf16_window("ab", 0, 10), "ab");
}
