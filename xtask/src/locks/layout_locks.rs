//! 主窗样式里按数值核算或全文件检查的几条锁：浅色卡牌行的卡名底片、forced-colors 兜底、中文数值徽章的半角括号、
//! 分段说明的对齐；外加「容器 ≤1099 时其余页取消粘顶」的规则锁——真页面里能量的只有卡组库侧栏（同一容器查询里的
//! `.tab > .lib-view > .is-sticky` 选得中它：约 800px 容器下 static、≥1100 时 sticky），改成冒烟留到下一批，先按样式表原文
//! 留着；条形统计每行不认 subgrid 时的退路列宽同理（认 subgrid 的浏览器直接丢掉那条，量不到），也按原文留着。
//! 全是 `main.css` / `components-main.css` / `tokens.css` 与 `locales/zh-CN.json` 的文本断言。
//! 借 CSS 写法间接守布局的那些（断点、粘顶、行高、折行、列线、焦点环、卡牌行插图）已改成 hm-browser cascade-smoke 的
//! `LAYOUT-SETTINGS` / `LAYOUT-PAGES` / `LAYOUT-OVL-PANEL` 在真页面里量。

use super::{
    flat_rules, forced_colors_block, locale, must, must_not, read_min, slice_to,
    strip_block_comments, text, COMP_MAIN, MAIN, TOKENS,
};
use crate::util::js_re;

/// 本文件的读法长度下限是 200（不是 1000）。
fn read(rel: &str) -> String {
    read_min(rel, 200)
}

/// `css.indexOf(sel)`，断言 `> 0`。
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

/// 浅色皮肤：卡图行上的白字都要有底片，一个类名都不能漏。主窗卡牌行（`.hm-cardrow`）浅色下改走正文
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

/// 窄屏取消粘顶的规则确实存在（其余页 ≤1099），卡组库 / 战绩之类的页面不受 D2-30 断点下调影响。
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
    // 卡组 / 竞技场 / 设置三页断点降到 780，此处必须排除它们，否则两条规则会在 780–1099 区间同时命中（D2-30 #1+#8）
    for id in ["#tab-deck", "#tab-arena", "#tab-settings"] {
        must(
            query,
            &format!(r":not\({id}\)"),
            &format!("1099px 断点必须排除 {id}——它已降到 780（D2-30 #1+#8）"),
        );
    }
}

/// 中文数值徽章改半角括号（全角会把 76px 数值列撑得更宽）。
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

/// 不认 subgrid 的旧 WebView 退回 `.bar-stats .bar-row` 里前一条 grid-template-columns：数值列同样不能是死上限。
/// 认 subgrid 的 Chromium 解析时直接丢掉退路那条，真页面里量不到，所以只这一半按样式表原文留着。
#[test]
fn bar_row_non_subgrid_fallback_keeps_value_column_open() {
    let comp = read(COMP_MAIN);
    let row = strip_block_comments(
        block_to_line_brace(
            &comp,
            ".bar-stats .bar-row {",
            "components-main.css 缺 .bar-stats .bar-row",
        ),
        "",
    );
    let cols: Vec<String> = js_re(r"grid-template-columns:\s*([^;]+);")
        .captures_iter(&row)
        .map(|c| c[1].trim().to_string())
        .collect();
    assert!(
        cols.len() >= 2,
        "每行应先写退路列宽、再写 subgrid（现为 {cols:?}）"
    );
    assert_eq!(
        cols.last().map(String::as_str),
        Some("subgrid"),
        "subgrid 必须是最后一条（生效的那条）"
    );
    for c in &cols[..cols.len() - 1] {
        must_not(
            c,
            r"minmax\([0-9]+px,\s*[0-9]+px\)\s*$",
            &format!("退路列宽的数值列不能是死上限：{c}"),
        );
    }
}

/// .seg-help 改右对齐竖排，别再用 grid-auto-flow:column 从卡片左缘横铺两句（IR-H2-12）。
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

/// 主窗专有组件（侧栏导航当前项 / 分段选中项 / 状态页结论条）补 forced-colors 兜底（UI-18-r1）。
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

/// forced-colors 下开关用系统色自绘（轨道描边 + knob 着色、开 / 关两态可分），滑杆轨道与皮肤选中卡不再消失
/// （UI-18-r2）。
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
