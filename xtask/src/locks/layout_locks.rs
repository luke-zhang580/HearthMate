//! `src/test/layoutLocks.test.ts`（布局回归锁，源码锁）的平移，按 prep/r15-del-main-ts 之后的 23 条
//! （TS 主窗删除后读 `index.html` DOM 的两条已由 prep 移交 D2 / cascade-smoke，不在本族）。
//!
//! 两处渲染层前提锁 prep 已改读 hm-ui（`pages/decklib/row.rs` 的 `class:is-expanded=`、`pages/settings/skin.rs` 的
//! `<span class="skin-prev-wrap">`），这里照读同两处。其余全是 `main.css` / `components-main.css` / `tokens.css` 与
//! `locales/zh-CN.json` 的文本断言。

use super::{
    flat_rules, forced_colors_block, locale, must, must_not, read_min, slice_to,
    strip_block_comments, text, COMP_MAIN, MAIN, TOKENS,
};
use crate::util::js_re;

/// 本文件 TS `read` 的长度下限是 200（不是 1000）。
fn read(rel: &str) -> String {
    read_min(rel, 200)
}

/// `css.indexOf(sel)`，断言 `> 0`（TS 原式 `assert.ok(at > 0, …)`）。
fn at_after_start(css: &str, sel: &str, msg: &str) -> usize {
    match css.find(sel) {
        Some(at) if at > 0 => at,
        _ => panic!("{msg}"),
    }
}

/// `css.slice(at, css.indexOf('}', at))`：从选择器起到第一个 `}`（含选择器本身）。
fn block_to_brace<'a>(css: &'a str, sel: &str, msg: &str) -> &'a str {
    let at = at_after_start(css, sel, msg);
    slice_to(css, at, "}", at)
}

/// `css.slice(at, css.indexOf('\n}', at))`：从选择器起到顶格 `}` 所在行之前。
fn block_to_line_brace<'a>(css: &'a str, sel: &str, msg: &str) -> &'a str {
    let at = at_after_start(css, sel, msg);
    slice_to(css, at, "\n}", at)
}

/// 取包含全部给定声明的那个规则块的选择器列表（先剥注释：注释紧贴选择器前面时会被当成选择器的一部分）。
fn rule_with(css: &str, decls: &[&str]) -> Option<Vec<String>> {
    let clean = strip_block_comments(css, "");
    let rules = js_re(r"([^{}]+)\{([^{}]*)\}");
    let caps = rules
        .captures_iter(&clean)
        .find(|c| decls.iter().all(|d| c[2].contains(d)))?;
    Some(
        caps[1]
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect(),
    )
}

/// 选择器列表里含 `sel`（逗号拆开、逐字相等）且声明了 `prop` 的规则里，最后一条的值（同特异性后写的胜出；先剥注释）。
fn last_decl(css: &str, sel: &str, prop: &str) -> Option<String> {
    let head = format!("{prop}:");
    flat_rules(&strip_block_comments(css, ""))
        .into_iter()
        .filter(|(sels, _)| sels.split(',').any(|s| s.trim() == sel))
        .filter_map(|(_, body)| {
            body.split(';')
                .filter_map(|d| d.trim().strip_prefix(head.as_str()))
                .next_back()
                .map(|v| v.trim().to_string())
        })
        .next_back()
}

/// 取 main.css 里某条容器查询的块体（从行首的 at-rule 到块尾的顶格 `}`）。按行首匹配而不是 indexOf：注释里提到
/// 断点时（「见 @container (max-width: …)」）不能被当成规则本身。找不到返回空串。
fn container_block<'a>(css: &'a str, query: &str) -> &'a str {
    let head = js_re(&format!(r"(?m)^@container {} \{{\n", regex::escape(query)));
    match head.find(css) {
        None => "",
        Some(m) => slice_to(css, m.start(), "\n}\n", m.start()),
    }
}

/// layoutLocks「卡组库的行展开（分析 / 编辑）时由内容撑高 —— 写死 height 会溢出 200+px」
#[test]
fn decklib_item_grows_with_content_when_expanded() {
    let tokens = read(COMP_MAIN);
    let block = block_to_brace(
        &tokens,
        ".decklib-item {",
        "components-main.css 缺 .decklib-item",
    );
    // 分析面板与编辑表单都是追加进 .decklib-body 的，行盒必须是下限而非定值
    must_not(
        block,
        r"(?m)(^|[^-])height:\s*\d+px",
        ".decklib-item 不得写死 height",
    );
    must(block, r"min-height:\s*56px", ".decklib-item 缺 min-height");
    must(&tokens, r"\.decklib-item\.is-expanded", "缺展开态规则");
    // 展开态靠渲染层挂类名，漏了的话行会长高但左侧职业方块吊在正中（prep：TS appDeckLib.ts → hm-ui 卡组库条目）
    must(
        &read("crates/hm-ui/src/pages/decklib/row.rs"),
        "class:is-expanded=",
        "hm-ui 卡组库条目未挂 is-expanded",
    );
}

/// layoutLocks「浅色皮肤：卡图行上的白字都要有底片，一个类名都不能漏」。主窗卡牌行（`.hm-cardrow`）浅色下改走正文
/// 深字 + 面板色光晕、不再垫底片，这一类改锁 main.css 的那套配方。
#[test]
fn light_skin_tile_rows_all_have_name_backing() {
    // 卡牌行基组两窗共用；主窗 deck-row 同时挂 hm-cardrow。
    let tokens = read(TOKENS);
    // 卡牌行基组：全表唯一同时写这两条的块
    let base = rule_with(
        &tokens,
        &[
            "color: var(--hm-text-on-tile)",
            "background-position: right center",
        ],
    )
    .expect("找不到卡牌行基组（.row / .hm-cardrow / …）");
    assert!(
        base.len() >= 3,
        "基组只有 {} 个选择器，扫描不作数",
        base.len()
    );
    assert!(
        base.iter().any(|k| k == ".hm-cardrow"),
        "基组里没有 .hm-cardrow，主窗卡牌行那一半扫空了：{base:?}"
    );
    let light =
        rule_with(&tokens, &["background: var(--hm-tile-text-bg)"]).expect("找不到浅色底片规则");
    // 悬浮层的白字行按实际基础类校验；主窗底色与独立面板的面色都可能为浅色，两种入口均需覆盖。
    let missing: Vec<String> = base
        .iter()
        .filter(|k| *k != ".hm-cardrow")
        .flat_map(|k| ["data-base", "data-tile-tone"].map(|attr| (attr, k)))
        .filter(|(attr, k)| !light.contains(&format!("html[{attr}='light'] {k} .name > span")))
        .map(|(attr, k)| {
            format!("入口 html[{attr}='light'] · 类 {k}：tokens.css 缺 .name > span 底片")
        })
        .collect();
    assert!(
        missing.is_empty(),
        "这些卡图行在浅色皮肤下是白字无底片，卡名会看不见：{missing:?}"
    );
    // 主窗卡牌行：main.css 只在主窗加载、排在 tokens.css 之后；入口只认 data-base（主窗的 data-tile-tone 恒等于基底）。
    let main = read(MAIN);
    let entry = "html[data-base='light']";
    let mut wrong = Vec::new();
    let on_tile = last_decl(&main, &format!("{entry} .hm-cardrow"), "--hm-text-on-tile");
    if on_tile.as_deref() != Some("var(--hm-text)") {
        wrong.push(format!(
            "入口 {entry} · 类 .hm-cardrow：缺行上的 --hm-text-on-tile: var(--hm-text)（现为 {on_tile:?}），卡名仍是白字"
        ));
    }
    // 字色只许在行上重定义：写在带入口的 .name（特异性高过行态字色规则）或 span（盖过继承）上都会压掉行态字色
    for part in [".name", ".name > span"] {
        if let Some(color) = last_decl(&main, &format!("{entry} .hm-cardrow {part}"), "color") {
            wrong.push(format!(
                "入口 {entry} · 类 .hm-cardrow {part}：不得直接写 color（现为 {color}），行态字色会被压掉"
            ));
        }
    }
    let halo = last_decl(&main, &format!("{entry} .hm-cardrow .name"), "text-shadow");
    let surface_halo = js_re(r"rgba\(var\(--hm-surface-rgb\) / [\d.]+\)");
    if !halo.as_deref().is_some_and(|v| surface_halo.is_match(v)) {
        wrong.push(format!(
            "入口 {entry} · 类 .hm-cardrow .name：text-shadow 缺 --hm-surface-rgb 面板色光晕（现为 {halo:?}），卡名伸进卡图读不出"
        ));
    }
    // tokens.css 给主窗卡牌行垫的每张浅色底片（共享白字底片 + 行态面板色底片）都要去掉
    let backed_re = js_re(r"^html\[data-base='light'\] (\.hm-cardrow(?:\.[\w-]+)*) \.name > span$");
    let backed: Vec<String> = flat_rules(&strip_block_comments(&tokens, ""))
        .iter()
        .filter(|(_, body)| body.contains("background:"))
        .flat_map(|(sels, _)| sels.split(','))
        .filter_map(|s| backed_re.captures(s.trim()).map(|c| c[1].to_string()))
        .collect();
    assert!(
        backed.iter().any(|k| k == ".hm-cardrow"),
        "tokens.css 不再给主窗卡牌行垫浅色底片，主窗那一半扫空了：{backed:?}"
    );
    for k in &backed {
        let bg = last_decl(&main, &format!("{entry} {k} .name > span"), "background");
        if bg.as_deref() != Some("none") {
            wrong.push(format!(
                "入口 {entry} · 类 {k}：main.css 没去掉 .name > span 底片（background 现为 {bg:?}）"
            ));
        }
    }
    assert!(
        wrong.is_empty(),
        "主窗卡牌行浅色下改走正文深字 + 面板色光晕，main.css 的配方不全：{wrong:?}"
    );
}

/// layoutLocks「设置行的高度由内容决定 —— 别被悬浮层那条定高的 .row 钉住」
#[test]
fn setting_row_height_follows_content() {
    let tokens = read(COMP_MAIN);
    // 行高下限单源：main.css 要用同一个变量把 .row 的定高顶回去
    let row = block_to_brace(
        &tokens,
        ".setting-row {",
        "components-main.css 缺 .setting-row",
    );
    must(
        row,
        r"--setting-row-h:\s*\d+px",
        ".setting-row 缺 --setting-row-h 单源",
    );
    must(
        row,
        r"min-height:\s*var\(--setting-row-h\)",
        ".setting-row 未用该变量",
    );
    let main = read(MAIN);
    let block = block_to_brace(
        &main,
        ".settings .row {",
        "main.css 缺 .settings .row 还原块",
    );
    // tokens.css 的 .row 同时写了 height 与 min-height: 0，两条都要顶回去，少一条都不够
    must(
        block,
        r"height:\s*auto",
        ".settings .row 必须把 .row 的定高还原成 auto",
    );
    must(
        block,
        r"min-height:\s*var\(--setting-row-h\)",
        ".settings .row 必须把 .row 的 min-height: 0 顶回 --setting-row-h",
    );
}

/// layoutLocks「粘顶三件套只有 .is-sticky 一个出处 —— 复制一份就等于绕开了取消规则」
#[test]
fn sticky_triplet_only_on_is_sticky() {
    let tokens = read(COMP_MAIN);
    let block = block_to_brace(&tokens, ".is-sticky {", "components-main.css 缺 .is-sticky");
    for decl in [
        "position: sticky",
        "top: calc(var(--hm-page-head-h) + var(--hm-tab-gap))",
        "align-self: start",
    ] {
        assert!(block.contains(decl), ".is-sticky 缺 {decl}");
    }
    // .settings-nav 曾经把这三条抄了一份（却没挂类名），窄屏取消规则因此扫不到它
    let nav = block_to_brace(
        &tokens,
        ".settings-nav {",
        "components-main.css 缺 .settings-nav",
    );
    must_not(
        nav,
        r"position:\s*sticky",
        ".settings-nav 不得自带 position: sticky —— 粘顶请挂 .is-sticky 类，别复制声明",
    );
}

/// layoutLocks「窄屏取消粘顶的规则确实存在（其余页 ≤1099），卡组库 / 战绩之类的页面不受 D2-30 断点下调影响」
#[test]
fn narrow_unsticky_rule_exists_and_excludes_780_pages() {
    let main = read(MAIN);
    let query = container_block(&main, "(max-width: 1099px)");
    assert!(!query.is_empty(), "main.css 缺窄屏容器查询");
    must(
        query,
        r"\.is-sticky\s*\{\s*position:\s*static",
        "窄屏未取消粘顶",
    );
    // D2-30 #1+#8：卡组 / 竞技场 / 设置三页断点降到 780，此处必须排除它们，否则两条规则会在 780–1099 区间同时命中
    for id in ["#tab-deck", "#tab-arena", "#tab-settings"] {
        must(
            query,
            &format!(r":not\({id}\)"),
            &format!("1099px 断点必须排除 {id}——它已降到 780（D2-30 #1+#8）"),
        );
    }
}

/// layoutLocks「D2-30 #1+#8：卡组 / 竞技场 / 设置三页的两列断点降到 780（出厂 1000×700 即两列），设置页单列改横排的
/// 规则挪到同一断点」
#[test]
fn d2_30_two_column_breakpoint_is_780() {
    let main = read(MAIN);
    // 用户 2026-09-24 拍板 900 → 780：旧阈值不得残留成真规则
    for stale in ["(min-width: 900px)", "(max-width: 899px)"] {
        assert_eq!(
            container_block(&main, stale),
            "",
            "D2-30 旧断点 {stale} 还在"
        );
    }
    // ≥780 两列网格（原 ≥1100，r5 先降到 900）
    let wide = container_block(&main, "(min-width: 780px)");
    assert!(!wide.is_empty(), "main.css 缺 D2-30 的 ≥780 两列网格断点");
    for sel in [
        "#tab-settings:not(:has(.settings-nav.hidden))",
        "#tab-settings:not(:has(.settings-nav.hidden)) > .settings-nav",
        "#tab-settings:not(:has(.settings-nav.hidden)) > .settings",
    ] {
        assert!(wide.contains(sel), "D2-30：≥780 断点缺 {sel}");
    }
    // 正文列必须能压到内容宽以下（minmax(0, 1fr)），否则 780 宽时长行把导航挤扁 / 顶出横向滚动
    must(
        wide,
        r"grid-template-columns:\s*168px minmax\(0, 1fr\)",
        "D2-30：设置页两列的正文列必须是 minmax(0, 1fr)",
    );
    // ≤779 单列折叠 + 设置页横排导航（原挂在 ≤1099）
    let narrow = container_block(&main, "(max-width: 779px)");
    assert!(!narrow.is_empty(), "main.css 缺 D2-30 的 ≤779 单列折叠断点");
    for sel in [
        "#tab-deck > .col-7",
        "#tab-deck > .col-5",
        "#tab-arena > .col-8",
        "#tab-arena > .col-4",
        "#tab-settings > .col-8",
        "#tab-settings > .col-4",
    ] {
        assert!(narrow.contains(sel), "D2-30：≤779 断点缺 {sel}");
    }
    must(
        narrow,
        r"#tab-deck > \.is-sticky,\s*\n\s*#tab-arena > \.is-sticky,\s*\n\s*#tab-settings > \.is-sticky\s*\{\s*position:\s*static",
        "D2-30：≤779 断点未取消这三页的粘顶",
    );
    // 单列后左栏竖着摆会在正文上方白占一屏三分之一；.nav-btn 基础规则是 width:100%，横排时必须一并放开
    must(
        narrow,
        r"#tab-settings > \.settings-nav\b[\s\S]*?flex-direction:\s*row",
        "D2-30：≤779 断点里设置页左栏未改横排",
    );
    must(
        narrow,
        r"#tab-settings > \.settings-nav \.nav-btn\b[\s\S]*?width:\s*auto",
        "D2-30：横排未放开按钮宽度",
    );
}

/// layoutLocks「D2-30（780 口径）/ IR2-E-02：窄栏里的定宽件放开——设置行说明另起一行，竞技场职业榜只让细条让位、
/// 职业名不截断」
#[test]
fn d2_30_ir2_e_02_narrow_column_fixed_widths_relaxed() {
    let main = read(MAIN);
    // 设置页正文 ≤1099 时只剩约 500–820px：说明夹在不折行标签与 240px 下拉之间会被挤成竖条，必须允许换行
    let wrap_at =
        js_re(r"(?m)^@container \(max-width: 1099px\) \{\n\s*#tab-settings \.setting-row")
            .find(&main)
            .map(|m| m.start())
            .filter(|&at| at > 0)
            .expect("main.css 缺设置行 ≤1099 换行规则");
    let wrap = slice_to(&main, wrap_at, "\n}\n", wrap_at);
    must(
        wrap,
        r"#tab-settings \.setting-row:not\(\.col\)\s*\{[^}]*flex-wrap:\s*wrap",
        "设置行窄宽下未允许换行",
    );
    must(
        wrap,
        r"#tab-settings \.setting-row:not\(\.col\) > \.hnt\s*\{[^}]*flex-basis:\s*100%",
        "设置行说明窄宽下未另起一行",
    );
    // 竞技场右栏 780 时约 231px（卡内约 200）：名次 16 + tile 20 + 胜率 + 间距 + 定宽 100 的细条已超出
    let rule = |sel: &str| -> String {
        let at = main
            .find(&format!("\n{sel} {{"))
            .unwrap_or_else(|| panic!("main.css 缺 {sel}"));
        strip_block_comments(slice_to(&main, at, "}", at), "")
    };
    let track = rule(".arena-ladder-track");
    // JS `(?<!-)width:\s*100px`：regex crate 无后行断言，改成「行首或前一字符不是 -」
    must_not(
        &track,
        r"flex:\s*none|(?:^|[^-])width:\s*100px",
        "职业榜细条仍是不可收缩的 100px",
    );
    must(&track, r"min-width:\s*\d+px", "职业榜细条收缩要有下限");
    must(
        &track,
        r"flex:\s*0 [1-9]\d* 100px",
        "挤不下时由细条让宽（flex-shrink > 0，100px 为上限）",
    );
    // IR2-E-02：职业名必须不参与收缩，只让细条缩到下限（真实排版由 cascade-smoke 的 IR2-E-02 兜底）
    let name = rule(".arena-ladder-name");
    must(
        &name,
        r"flex:\s*1 0 auto",
        "IR2-E-02：职业名须按内容宽、不参与收缩（flex-shrink:0）",
    );
    must(&name, r"white-space:\s*nowrap", "职业名不得折行");
}

/// layoutLocks「卡图按行高等比贴右 + .shade 咬住 art 左缘（Firestone 认牌口径）」
#[test]
fn tile_art_auto_100_right_and_shade_follows_art_width() {
    let tokens = read(TOKENS);
    // 锚点挑「同时写了 background-position 的那一组」——`.hm-cardrow,` 在本文件出现两次
    let block = block_to_line_brace(
        &tokens,
        "background-position: right center",
        "tokens.css 缺卡牌行基组的 background-position",
    );
    assert!(block.len() > 20, "卡牌行基组规则体扫空了，断言不作数");
    must(
        block,
        r"background-size:\s*auto 100%",
        "悬浮层卡行必须 auto 100%（认牌口径）",
    );
    must_not(
        block,
        r"background-size:\s*cover",
        "卡行不得回到 cover（纵切 58% 认不出牌）",
    );
    // .shade：站点必须按 --art-w 算，且 --art-w 必须由 --row-h 推出（行高一改就跟着走）
    let shade = block_to_line_brace(&tokens, ".row .shade,", "tokens.css 缺 `.row .shade` 基组");
    assert!(
        shade.contains("linear-gradient"),
        ".shade 规则体扫空了，断言不作数"
    );
    must(
        shade,
        r"--art-w:\s*calc\(var\(--row-h\)[^;]*256[^;]*59[^;]*\)",
        "--art-w 必须按 行高 × 256/59 推出（tile 原图尺寸）",
    );
    let stops = js_re(r"var\(--art-w\)").find_iter(shade).count();
    assert!(
        stops >= 3,
        ".shade 的渐变站点只有 {stops} 处引用 --art-w，淡出位置咬不住 art 左缘"
    );
    let main = read(MAIN);
    let row = block_to_line_brace(&main, ".deck-row {", "main.css 缺 .deck-row");
    assert!(
        row.contains("background-size"),
        ".deck-row 规则体扫空了，断言不作数"
    );
    // 2026-09-19 主窗卡组页报障「插图应该占据一整行」：悬浮层继续锁 auto 100%；主窗 .deck-row 改为 cover
    must(
        row,
        r"background-size:\s*cover",
        "主窗卡组行必须 cover 铺满整行",
    );
    must_not(
        row,
        r"background-size:\s*auto 100%",
        "主窗卡组行不得退回 auto 100%",
    );
    must_not(
        row,
        r"background-size:\s*auto 210%",
        "主窗卡组行不得回到 auto 210%",
    );
    let row_shade = block_to_line_brace(
        &main,
        ".deck-row > .shade",
        "main.css 缺 .deck-row > .shade（铺满后淡出必须跟行宽）",
    );
    must(
        row_shade,
        r"--art-w:\s*100%",
        "主窗卡组行 .shade 必须按整行宽淡出",
    );
}

/// layoutLocks「状态页结论条：放不下时按钮行先折到第二行，文案按真实宽度参与换行、不被挤成竖排，超长两行后省略
/// （IR2-E-01 / IR-H-02）」
#[test]
fn ir2_e_01_ir_h_02_status_hero_wraps_by_real_width() {
    let css = read(COMP_MAIN);
    let rule = |sel: &str| -> String {
        let at = css
            .find(&format!("\n{sel} {{"))
            .unwrap_or_else(|| panic!("components-main.css 缺 {sel}"));
        let body = strip_block_comments(slice_to(&css, at, "\n}", at), "");
        assert!(body.len() > 20, "{sel} 规则体扫空了，断言不作数");
        body
    };
    let hero = rule(".status-hero");
    must(
        &hero,
        r"flex-wrap:\s*wrap",
        "结论条必须允许换行：放不下时按钮行整体折到第二行",
    );
    must(
        &hero,
        r"align-items:\s*flex-start",
        "结论条各项须顶端对齐（两行文案时图标对齐首行）",
    );
    let lead = rule(".status-hero .lead");
    // IR2-E-01：basis 0 让文案的假想宽度恒为 0——按钮行永远排得进第一行，代价全转给文案
    must_not(
        &lead,
        r"flex:\s*1 1 0(px)?\s*;",
        "IR2-E-01：flex-basis 不得是 0——换行判断看不到文案宽度",
    );
    must(
        &lead,
        r"flex:\s*1 1 auto;",
        "IR2-E-01：文案须按真实宽度参与换行判断（basis:auto）",
    );
    // IR-H-02（r1）：长文案的假想宽度不能超过「行宽 − 图标 28 − 间距 12」
    must(
        &lead,
        r"max-width:\s*calc\(100% - 40px\)",
        "IR-H-02（r1）：文案的假想宽度上限须为 行宽 − 图标 − 间距",
    );
    must(
        &lead,
        r"min-width:\s*0",
        "文案须能在极窄时收缩，不把卡片撑出窗口",
    );
    // 超长：两行后省略（不是单行省略），长串（路径 / 技术串）可任意断开
    must(
        &lead,
        r"display:\s*-webkit-box",
        "超长文案两行省略需要 display:-webkit-box",
    );
    must(
        &lead,
        r"-webkit-box-orient:\s*vertical",
        "缺 -webkit-box-orient:vertical，行数截断不生效",
    );
    must(
        &lead,
        r"-webkit-line-clamp:\s*2",
        "超长文案须允许两行再省略（IR2-E-01）",
    );
    must(
        &lead,
        r"overflow:\s*hidden",
        "缺 overflow:hidden，第三行会露出来",
    );
    must(
        &lead,
        r"overflow-wrap:\s*anywhere",
        "长路径 / 技术串须可任意断开，不撑出卡片",
    );
    must_not(
        &lead,
        r"white-space:\s*nowrap",
        "文案不得 nowrap——那会退回单行截断",
    );
    // 折到第二行的按钮行靠右（§5.2「右三按钮」）；同一行时文案已撑满，margin-left:auto 为 0
    must(
        &rule(".status-hero > .btn-row"),
        r"margin-left:\s*auto",
        "按钮行折到第二行时应靠右",
    );
}

/// layoutLocks「IR-H-03：toast 正文允许任意位置折行，不许无空格长串（备份路径）横向溢出压住撤销键」
#[test]
fn ir_h_03_toast_text_breaks_anywhere() {
    let css = read(COMP_MAIN);
    let block = block_to_line_brace(&css, ".toast .txt {", "components-main.css 缺 .toast .txt");
    assert!(block.len() > 10, ".toast .txt 规则体扫空了，断言不作数");
    must(
        block,
        r"min-width:\s*0",
        ".toast .txt 必须能收缩到 0，否则下面的折行无效",
    );
    must(
        block,
        r"overflow-wrap:\s*anywhere",
        "IR-H-03：缺 overflow-wrap:anywhere——备份路径这类无空格长串会横向溢出",
    );
}

/// layoutLocks「IR-H-03-r1：设置页「清除全部战绩」的行内结果消息同样允许任意位置折行，不许备份路径越出卡片右缘」
#[test]
fn ir_h_03_r1_clear_matches_msg_breaks_anywhere() {
    let css = read(MAIN);
    let block = block_to_line_brace(
        &css,
        "#clear-matches-msg {",
        "main.css 缺 #clear-matches-msg 规则",
    );
    assert!(
        block.len() > 10,
        "#clear-matches-msg 规则体扫空了，断言不作数"
    );
    must(
        block,
        r"min-width:\s*0",
        "#clear-matches-msg 必须能收缩到 0，否则下面的折行无效",
    );
    must(
        block,
        r"overflow-wrap:\s*anywhere",
        "IR-H-03-r1：缺 overflow-wrap:anywhere——备份路径会越出设置卡右缘",
    );
}

/// layoutLocks「IR-H-01：main.css 的 `* {margin:0}` 会压掉 UA 的 `dialog:modal{margin:auto}`，dialog.hm-modal 必须显式声明居中」
#[test]
fn ir_h_01_hm_modal_declares_margin_auto() {
    let reset = read(MAIN);
    let reset_block = block_to_brace(
        &reset,
        "* {",
        "main.css 缺全局 * 清零规则，扫描不作数（回归根因）",
    );
    must(
        reset_block,
        r"margin:\s*0;",
        "main.css 的全局清零规则变了，IR-H-01 的根因假设不成立",
    );
    let css = read(COMP_MAIN);
    let block = block_to_line_brace(
        &css,
        "dialog.hm-modal {",
        "components-main.css 缺 dialog.hm-modal",
    );
    assert!(block.len() > 20, "dialog.hm-modal 规则体扫空了，断言不作数");
    must(
        block,
        r"margin:\s*auto;",
        "dialog.hm-modal 缺显式 margin:auto——主窗对话框会贴在视口左上角",
    );
}

/// layoutLocks「IR-E2-02：.bar-text 挂 .shape 后是 flex 容器，text-align:right 不生效，必须补 justify-content」
#[test]
fn ir_e2_02_bar_text_justifies_end() {
    let main = read(MAIN);
    let block = block_to_line_brace(
        &main,
        ".bar-row .bar-text {",
        "main.css 缺 .bar-row .bar-text",
    );
    assert!(
        block.len() > 20,
        ".bar-row .bar-text 规则体扫空了，断言不作数"
    );
    must(
        block,
        r"justify-content:\s*flex-end",
        "IR-E2-02：.bar-text 是 .shape（inline-flex），text-align:right 对 flex 子项不生效",
    );
}

/// layoutLocks「IR-E2-02 / IR-E2-02-r1：条形三列提到 .bar-stats 容器、数值列按内容定宽，各行 subgrid 共用列线；
/// 最长数值也不压进度条、四宫格四列不溢出卡片」
#[test]
fn ir_e2_02_r1_bar_stats_grid_and_subgrid_rows() {
    let main = read(MAIN);
    let at = at_after_start(&main, "\n.bar-stats {", "main.css 缺 .bar-stats");
    let block = slice_to(&main, at, "\n}", at + 1);
    assert!(block.len() > 20, ".bar-stats 规则体扫空了，断言不作数");
    must(
        block,
        r"display:\s*grid",
        "列线要在容器上：.bar-stats 必须是 grid",
    );
    let caps = js_re(
        r"grid-template-columns:\s*minmax\(([0-9]+)px,\s*([0-9]+)px\)\s+minmax\(([0-9]+)px,\s*1fr\)\s+max-content;",
    )
    .captures(block)
    .unwrap_or_else(|| {
        panic!("IR-E2-02-r1：数值列必须按内容定宽（max-content）——死上限装不下最长数值：{block}")
    });
    let px = |i: usize| -> u32 { caps[i].parse().expect("px") };
    let (label_min, label_max, track_min) = (px(1), px(2), px(3));
    assert!(label_min < label_max, "标签列 minmax 下限应小于上限");
    // 实测（D2 measure）：`9999-9999 (100%)▲` 101.1px；两道 8px 列距 + 标签 / 轨道下限 + 这串实宽须留在单卡内容区（约 213px）
    const LONGEST_VALUE_PX: u32 = 102;
    let total = label_min + track_min + LONGEST_VALUE_PX + 16;
    assert!(
        total <= 213,
        "标签 / 轨道下限 + 最长数值 + 列距合计 {total}px，超出单卡内容区约 213px"
    );
    // 非条形行（空态 .hint、卡组库 .note / 旧壳标题）占整行，别被塞进第一列
    must(
        &main,
        r"\.bar-stats > :not\(\.bar-row\) \{\s*grid-column:\s*1 / -1;",
        ".bar-stats 的非条形子项要跨满三列",
    );
    let comp = read(COMP_MAIN);
    let row = strip_block_comments(
        block_to_line_brace(
            &comp,
            ".bar-stats .bar-row {",
            "components-main.css 缺 .bar-stats .bar-row",
        ),
        "",
    );
    must(&row, r"grid-column:\s*1 / -1;", "每行要跨满容器的三列");
    let cols: Vec<String> = js_re(r"grid-template-columns:\s*([^;]+);")
        .captures_iter(&row)
        .map(|c| c[1].trim().to_string())
        .collect();
    assert_eq!(
        cols.last().map(String::as_str),
        Some("subgrid"),
        "每行必须以 subgrid 共用容器列线（最后一条生效）"
    );
    // 不认 subgrid 的旧 WebView 退回前一条：同样不能给数值列死上限
    for c in &cols[..cols.len() - 1] {
        must_not(
            c,
            r"minmax\([0-9]+px,\s*[0-9]+px\)\s*$",
            &format!("退路列宽的数值列不能是死上限：{c}"),
        );
    }
}

/// layoutLocks「IR-E2-02：中文数值徽章改半角括号（全角会把 76px 数值列撑得更宽）」
#[test]
fn ir_e2_02_zh_bar_line_uses_ascii_parens() {
    let zh = locale("zh-CN");
    assert_eq!(
        text(&zh, "matches.barLine"),
        "{w}-{l} ({rate}%)",
        "zh-CN 的 matches.barLine 应与英文同用半角括号"
    );
    must_not(text(&zh, "matches.barLine"), "[（）]", "不得再含全角括号");
}

/// layoutLocks「IR-E2-11：.fb-field select 改 auto 宽度 + 上下限，不再是裁字的定宽 120px」
#[test]
fn ir_e2_11_filter_select_auto_width_with_bounds() {
    let main = read(MAIN);
    let block = block_to_line_brace(
        &main,
        ".fb-field > select {",
        "main.css 缺 .fb-field > select",
    );
    assert!(
        block.len() > 10,
        ".fb-field > select 规则体扫空了，断言不作数"
    );
    must(
        block,
        r"width:\s*auto",
        "select 必须是 auto 宽度，不能再钉死 120px",
    );
    must(
        block,
        r"min-width:\s*120px",
        "下限仍要保住短选项（如中文）不至于太窄",
    );
    must(block, r"max-width:\s*200px", "上限避免过宽");
    // input 那半不受影响（日期一类仍要固定宽）
    let input = block_to_line_brace(
        &main,
        ".fb-field > input {",
        "main.css 缺 .fb-field > input",
    );
    must(
        input,
        r"width:\s*120px",
        ".fb-field > input 应保持定宽，本条只改 select",
    );
}

/// layoutLocks「IR-H2-05：.deck-meta-rest 必须有自己的 flex + gap，appDeck 塞进去的 chip 才不会首尾相接」
#[test]
fn ir_h2_05_deck_meta_rest_is_flex_with_gap() {
    let main = read(MAIN);
    let block = block_to_line_brace(
        &main,
        ".deck-meta-rest {",
        "main.css 缺 .deck-meta-rest 规则（appDeck.fillDeckMetaRest 的宿主）",
    );
    assert!(block.len() > 10, ".deck-meta-rest 规则体扫空了，断言不作数");
    must(
        block,
        r"display:\s*inline-flex",
        ".deck-meta-rest 必须是 flex 容器才谈得上 gap",
    );
    must(
        block,
        r"gap:\s*4px",
        ".deck-meta-rest 缺 gap，chip 之间零间距",
    );
    must(
        block,
        r"align-items:\s*center",
        ".deck-meta-rest 缺 align-items:center，带图标的 chip 会跟邻居错位",
    );
}

/// layoutLocks「IR-H2-13：.setting-row .ctl input 必须清掉全局 10px 下外边距，否则同行按钮比输入框低」
#[test]
fn ir_h2_13_setting_row_input_clears_margin() {
    let css = read(COMP_MAIN);
    let block = block_to_line_brace(
        &css,
        ".setting-row .ctl input {",
        "components-main.css 缺 .setting-row .ctl input",
    );
    assert!(
        block.len() > 5,
        ".setting-row .ctl input 规则体扫空了，断言不作数"
    );
    must(block, r"margin-bottom:\s*0", "缺 margin-bottom:0");
    // 前提：main.css 那条全局 10px 下外边距（P2-25 锁定）没被动过，否则本条修法失去意义
    must(
        &read(MAIN),
        r"textarea,\s*\ninput\[type='text'\],\s*\ninput\[type='password'\],\s*\ninput\[type='number'\],\s*\ninput\[type='search'\] \{\s*\n\s*margin-bottom:\s*10px;",
        "IR-H2-13 的前提（全局 input 10px margin-bottom）已经变了",
    );
}

/// layoutLocks「IR-H2-12：.seg-help 改右对齐竖排，别再用 grid-auto-flow:column 从卡片左缘横铺两句」
#[test]
fn ir_h2_12_seg_help_right_aligned_column() {
    let css = read(COMP_MAIN);
    let block = block_to_line_brace(&css, ".seg-help {", "components-main.css 缺 .seg-help");
    assert!(block.len() > 10, ".seg-help 规则体扫空了，断言不作数");
    must_not(
        block,
        r"grid-auto-flow:\s*column",
        "IR-H2-12：grid-auto-flow:column 会让两句说明各自撑满内容宽度、从卡片左缘起铺",
    );
    must(
        block,
        r"align-items:\s*flex-end",
        "缺 align-items:flex-end——两句说明应贴右缘",
    );
    must(block, r"text-align:\s*right", "缺 text-align:right");
}

/// layoutLocks「UI-18-r1：主窗专有组件（侧栏导航当前项 / 分段选中项 / 状态页结论条）补 forced-colors 兜底」
#[test]
fn ui_18_r1_main_window_forced_colors_fallbacks() {
    let comp = read(COMP_MAIN);
    let block = forced_colors_block(&comp, COMP_MAIN);
    for sel in [
        ".nav-btn[aria-current='page'],",
        ".nav-btn.active {",
        ".seg > [aria-checked='true'],",
        ".seg > .on {",
        ".status-hero {",
    ] {
        assert!(block.contains(sel), "forced-colors 段漏了 {sel}");
    }
    must(
        block,
        r"outline:\s*2px solid Highlight",
        "侧栏当前项应改 outline + 系统色",
    );
    must(
        block,
        r"border-left:\s*3px solid Highlight",
        "状态页结论条应有醒目左边框",
    );
}

/// forced-colors 段里某条规则的声明体（`<sel> {` 首次出现到其后第一个 `}`）；找不到就失败。
fn fc_rule<'a>(css: &'a str, sel: &str) -> &'a str {
    let at = css
        .find(&format!("{sel} {{"))
        .unwrap_or_else(|| panic!("forced-colors 段漏了 {sel}"));
    slice_to(css, at, "}", at)
}

/// 声明值里的系统色关键字（`<prop>:\s*([A-Za-z]+);`）。
fn system_color(body: &str, prop: &str) -> String {
    js_re(&format!(r"{prop}:\s*([A-Za-z]+);"))
        .captures(body)
        .map(|c| c[1].to_string())
        .unwrap_or_else(|| panic!("缺 {prop}（系统色关键字）：{body}"))
}

/// layoutLocks「UI-18-r2：forced-colors 下开关用系统色自绘（轨道描边 + knob 着色、开 / 关两态可分），滑杆轨道与皮肤
/// 选中卡不再消失」
#[test]
fn ui_18_r2_forced_colors_switch_range_and_skin_card() {
    let main = read(MAIN);
    let block = forced_colors_block(&main, MAIN);
    let off_track = fc_rule(block, "  .switch-knob");
    let off_knob = fc_rule(block, "  .switch-knob::after");
    let on_track = fc_rule(block, "  .switch input:checked + .switch-knob");
    let on_knob = fc_rule(block, "  .switch input:checked + .switch-knob::after");
    // 整件退出强制配色，否则轨道与 knob 的背景都会被换成 Canvas（真实仿真：整件不可见）
    must(
        off_track,
        r"forced-color-adjust:\s*none",
        "开关要退出强制配色后自绘",
    );
    let off_track_bg = system_color(off_track, "background");
    let off_ring = system_color(off_track, "border-color");
    let off_dot = system_color(off_knob, "background");
    let on_track_bg = system_color(on_track, "background");
    let on_dot = system_color(on_knob, "background");
    let system = js_re(
        "^(Canvas|CanvasText|ButtonText|ButtonFace|ButtonBorder|Highlight|HighlightText|GrayText)$",
    );
    for c in [&off_track_bg, &off_ring, &off_dot, &on_track_bg, &on_dot] {
        assert!(system.is_match(c), "forced-colors 下只能用系统色：{c}");
    }
    // 轨道轮廓与 knob 都必须和轨道底不同色，否则同色融成一片
    assert_ne!(off_ring, off_track_bg, "关态描边与轨道底同色，轮廓看不见");
    assert_ne!(off_dot, off_track_bg, "关态 knob 与轨道底同色");
    assert_ne!(on_dot, on_track_bg, "开态 knob 与轨道底同色");
    // 开 / 关两态除了 knob 位置，轨道底也要不同
    assert_ne!(
        on_track_bg, off_track_bg,
        "开 / 关两态轨道底同色，状态只剩 knob 位置"
    );
    // 描边要有宽度：常态规则本身得有 1px 实线（forced-colors 段只改颜色）
    let base = block_to_brace(&main, "\n.switch-knob {", "main.css 缺 .switch-knob");
    must(
        base,
        r"border:\s*1px solid",
        ".switch-knob 常态缺 1px 描边，forced-colors 段的 border-color 无处落脚",
    );
    // 同特异性按先后定胜负：forced-colors 段必须写在 main.css 开关常态规则之后
    let last_base = at_after_start(
        &main,
        "\n.switch input:disabled + .switch-knob {",
        "main.css 缺开关禁用态规则",
    );
    assert!(
        main.find("@media (forced-colors: active) {")
            .is_some_and(|at| at > last_base),
        "forced-colors 段写在开关常态规则之前，会被同特异性的常态规则压回去"
    );
    must(
        fc_rule(block, "  .switch input:disabled + .switch-knob"),
        r"border-color:\s*GrayText",
        "禁用态用 GrayText 标出",
    );
    // 同一次仿真里一并露出的两处（常态规则在 components-main.css）
    let comp_css = read(COMP_MAIN);
    let comp = forced_colors_block(&comp_css, COMP_MAIN);
    let range = fc_rule(comp, "  .range-wrap input[type='range']");
    must(
        range,
        r"forced-color-adjust:\s*none",
        "滑杆轨道是渐变，forced-colors 下会被整条丢掉",
    );
    must(range, "Highlight", "滑杆已填段用系统色重画");
    must(
        fc_rule(comp, "  .skin-card.selected .thumb"),
        r"outline:\s*2px solid Highlight",
        "皮肤画廊选中卡只靠 box-shadow，forced-colors 下与未选卡无差",
    );
}

/// layoutLocks「IR-E-07：D2-18 的两列网格只在左栏导航真的可见时生效，普通模式（导航挂 .hidden）不该留出空列」
#[test]
fn ir_e_07_two_column_grid_only_when_nav_visible() {
    let css = read(MAIN);
    let at = at_after_start(
        &css,
        "#tab-settings",
        "main.css 缺 #tab-settings 的两列网格规则（D2-18）",
    );
    let block = slice_to(&css, at, "@container (max-width: 1099px)", at);
    assert!(block.len() > 40, "#tab-settings 规则体扫空了，断言不作数");
    for sel in [
        "#tab-settings:not(:has(.settings-nav.hidden))",
        "#tab-settings:not(:has(.settings-nav.hidden)) > .settings-nav",
        "#tab-settings:not(:has(.settings-nav.hidden)) > .settings",
    ] {
        assert!(
            block.contains(sel),
            "IR-E-07：{sel} 缺失——普通模式下 .settings-nav 挂 .hidden 时，两列网格仍会生效"
        );
    }
}
