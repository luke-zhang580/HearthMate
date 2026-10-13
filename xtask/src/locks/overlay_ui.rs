//! `src/test/overlayUiLocks.test.ts`（悬浮层视觉修复的样式锁，WP-1J）的平移。10 条里 9 条在这里；
//! 「D2-06」要按皮肤令牌算对比度，在 `crates/hm-contract/tests/css_locks.rs`。
//!
//! 改锚（TS 宿主页 / TS 渲染层随批 5 删除，hm-ui 悬浮层 DOM / 类名与 TS 1:1）：
//! - 样式表加载顺序：`src/renderer/overlay.html` 的 `<link>` → hm-ui `boot.rs` 的 `Page::stylesheets`；
//! - 「TS 侧确实有产出点」：`overlayBg/main.ts` → `crates/hm-ui/src/overlay/bg/`；`overlayConstructed/{arena,mulligan}.ts`
//!   → `crates/hm-ui/src/overlay/arena/stage.rs`、`crates/hm-ui/src/overlay/stage/mulligan.rs`；
//! - 三块面板标题行的锁定角标：`overlay.html` 静态节点 → hm-ui 三个标题行组件（`deck/header.rs`、`opp/header.rs`、
//!   `bg/mod.rs`；从 `id="<标题>"` 起到该行开锁角标为止）。

use super::{
    flat_rules, forced_colors_block, index_of, must, must_not, overlay_sheet_names, read,
    rule_body, rust_sources, strip_block_comments, COMP_OVERLAY, MAIN, OVERLAY, TOKENS,
};
use crate::util::js_re;

/// overlayUiLocks「浅色底片名单与 .bg-hero-row 互不冲突：名字不再是白字，名单里也不该有它」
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

/// overlayUiLocks「D2-04：HUD 胶囊组可收缩、单行高度内折行整枚隐藏；标题有下限 / 整词不缩」
#[test]
fn d2_04_hud_pills_shrink_and_wrap_within_one_row() {
    let css = read(COMP_OVERLAY);
    let hud = rule_body(&css, ".hud-pills,\n#deck-hp,\n#opp-hp {");
    must(hud, "flex: 0 1 auto;", "胶囊组不收缩：标题会被挤到宽 0");
    must(hud, "min-width: 0;", "胶囊组缺 min-width: 0");
    must(
        hud,
        "flex-wrap: wrap;",
        "放不下的胶囊要整枚折走，而不是越出面板",
    );
    must(hud, "height: 18px;", "胶囊组单行高");
    must(hud, "overflow: hidden;", "胶囊组裁掉折走的那行");
    must_not(hud, "flex: none", "胶囊组不得 flex: none");
    must(
        rule_body(&css, "#deck-title {"),
        "min-width: 4em;",
        "#deck-title 缺下限",
    );
    // `#opp-title {` 也是通用标题规则选择器列表的结尾：取单独那条（以右括号开头的下一条规则）
    must(
        rule_body(&css, "}\n#opp-title {"),
        "flex: none;",
        "#opp-title 整词不缩",
    );
    // overlay.css 的 .panel-hp 同口径（此前被 id 选择器的 flex: none 压住）
    must(
        rule_body(&read(OVERLAY), ".panel-hp {"),
        "flex: 0 1 auto;",
        ".panel-hp 应可收缩",
    );
}

/// overlayUiLocks「D2-08：战棋「可用部落 / 饰品 / 差一张三连」行可以换到第二行，不被 .bg-chip 的定高裁掉」
#[test]
fn d2_08_bg_env_rows_wrap_past_bg_chip_height() {
    let chip_css = read(COMP_OVERLAY);
    let chip = rule_body(&chip_css, ".bg-chip {");
    // 前提：.bg-chip 本身是定高 + 裁切（这三行同时挂着它）
    must(chip, "height: 20px;", ".bg-chip 定高前提变了");
    must(chip, "overflow: hidden;", ".bg-chip 裁切前提变了");
    let css = read(OVERLAY);
    let rows = rule_body(&css, ".bg-env-trinkets,\n.bg-env-races,\n.bg-env-triples {");
    must(rows, "flex-wrap: wrap;", "环境行不能换行");
    must(
        rows,
        "height: auto;",
        "可换行却被钉成一行高：第 5 个部落看不见",
    );
    must(rows, "min-height: 20px;", "环境行缺最小高");
    // overlay.css 在 components-overlay.css 之后加载，同特异性后者生效（顺序的唯一来源是 `hm_contract::overlay::OVERLAY_STYLESHEETS`）
    let sheets = overlay_sheet_names();
    let at = |name: &str| sheets.iter().position(|s| s == name);
    assert!(
        matches!((at("components-overlay.css"), at("overlay.css")), (Some(c), Some(o)) if c < o),
        "加载顺序变了：overlay.css 的放开高度会被 .bg-chip 的定高压回去（{sheets:?}）"
    );
    // 渲染层三行确实同时挂着 .bg-chip（否则这条锁锁的是空气；TS overlayBg/main.ts → hm-ui overlay/bg）
    must(
        &rust_sources("crates/hm-ui/src/overlay/bg"),
        r#""bg-chip bg-env-races"#,
        "hm-ui 战棋环境区不再给部落行挂 .bg-chip",
    );
}

/// overlayUiLocks「IR-F-10：战棋环境区单列排布；金币 / MMR 纯文本行可折行，不被 .bg-chip 的 nowrap 硬裁」
#[test]
fn ir_f_10_bg_env_single_column_text_rows_wrap() {
    let css = read(OVERLAY);
    let env = rule_body(&css, ".bg-env {");
    // 旧写法「固定两行、按列增长」：部落 / 金币 / 商店 / 三连 / 饰品 / MMR 常同时 4–6 项 → 三列 × 83px
    must_not(
        env,
        "grid-auto-flow: column",
        "环境区仍按列增长：≥3 项挤成窄列",
    );
    must_not(env, "grid-template-rows", "环境区仍是两行网格");
    must(env, "display: flex;", "环境区应为 flex");
    must(env, "flex-direction: column;", "环境区应单列");
    // 纯文本行（金币 / MMR）：.bg-chip 是定高 20px + nowrap + overflow:hidden，文本超宽被硬裁、无省略号
    let text = rule_body(&css, ".bg-env-text {");
    must(text, "white-space: normal;", ".bg-env-text 不能 nowrap");
    must(text, "height: auto;", ".bg-env-text 不能定高");
    must(text, "overflow-wrap: anywhere;", ".bg-env-text 长串要能断");
    let bg = rust_sources("crates/hm-ui/src/overlay/bg");
    // 金币行 D2-30 #4 起移到头部胶囊（环境区不再有它）；MMR 行仍是整串文本，须挂 .bg-env-text
    must_not(&bg, "bg-gold-row", "环境区仍在造金币行");
    must(
        &bg,
        r#""bg-chip bg-env-races bg-env-text""#,
        "对手 MMR 行没挂 .bg-env-text",
    );
}

/// overlayUiLocks「UI-07：悬浮层面板不再用 backdrop-filter；低不透明度时的文字光晕走 --hm-text-halo（深浅两套）」
#[test]
fn ui_07_no_backdrop_filter_and_text_halo_tokens() {
    // 透明置顶窗里 backdrop-filter 采样不到游戏画面（WebView2 只看得到自己窗口的透明底），白占 GPU
    let comp = read(COMP_OVERLAY);
    must_not(
        rule_body(&comp, "\n.panel {"),
        "backdrop-filter",
        ".panel 仍挂着 backdrop-filter",
    );
    for css in [comp, read(OVERLAY)] {
        must_not(
            &strip_block_comments(&css, ""),
            r"backdrop-filter:\s*blur",
            "悬浮层样式里还有 blur 背景滤镜",
        );
    }
    // 光晕 token：深色（暗晕）与浅色（亮晕）各一份，浅色块必须覆盖
    let tokens = read(TOKENS);
    must(
        rule_body(&tokens, ":root {"),
        "--hm-text-halo:",
        "A 段缺 --hm-text-halo",
    );
    must(
        rule_body(&tokens, "html[data-base='light'] {"),
        "--hm-text-halo:[^;]*255, 255, 255",
        "浅色块没把光晕换成亮色（深字配暗晕更糊）",
    );
    // 窗壳 data-halo=on 时面板文字吃光晕；主播遮罩不透明，不吃
    let overlay = read(OVERLAY);
    must(
        rule_body(
            &overlay,
            "html[data-halo='on'] .panel:not(.streamer-mask) {",
        ),
        r"text-shadow: var\(--hm-text-halo\);",
        "data-halo=on 的面板文字没吃光晕",
    );
}

/// hm-ui 某块面板的标题行：从 `id="<id>"` 起到该行开锁角标的开标签结束（含）。标题行的锁定角标在它之前；
/// 战棋面板的两枚角标由同文件的 `lock_badges` 生成，切片同样覆盖到那段 `view!`。
fn title_row(file: &str, id: &str) -> String {
    let src = read(file);
    let at = src
        .find(&format!("id=\"{id}\""))
        .unwrap_or_else(|| panic!("{file} 找不到 #{id}"));
    let unlock = index_of(&src, "class=\"unlock-badge\"", at)
        .unwrap_or_else(|| panic!("{file} 的 #{id} 之后没有开锁角标"));
    let end = index_of(&src, ">", unlock).map_or(src.len(), |e| e + 1);
    src[at..end].to_string()
}

/// 卡组 / 对手 / 战棋三块面板标题行（hm-ui 组件文件, 标题 id）。
const TITLE_ROWS: [(&str, &str); 3] = [
    ("crates/hm-ui/src/overlay/deck/header.rs", "deck-title"),
    ("crates/hm-ui/src/overlay/opp/header.rs", "opp-title"),
    ("crates/hm-ui/src/overlay/bg/mod.rs", "bg-title"),
];

/// overlayUiLocks「UX-3 + IR2-G-04：卡组 / 对手 / 战棋面板标题行都有锁定角标（i-lock + 说明 tip），只在锁定态显示，
/// 且是可点的解锁键」
#[test]
fn ux_3_ir2_g_04_title_rows_carry_clickable_lock_badge() {
    for (file, id) in TITLE_ROWS {
        let row = title_row(file, id);
        assert!(
            row.contains("class=\"lock-badge\""),
            "#{id} 所在标题行没有锁定角标"
        );
        // IR2-G-04：角标是 <button>（此前 aria-hidden 的 span，锁定后悬浮层里没有任何解锁点）
        must(
            &row,
            r#"<button\s+type="button"\s+class="lock-badge""#,
            &format!("#{id} 的锁定角标不是按钮"),
        );
        must_not(
            &row,
            r#"class="lock-badge"[^>]*aria-hidden"#,
            "解锁键不能对读屏隐藏",
        );
        must(&row, r#"data-i18n-tip="overlay\.lockBadge\.tip""#, id);
        must(&row, r#"data-i18n-aria="overlay\.lockBadge\.aria""#, id);
        must(&row, r##"href="#i-lock""##, id);
    }
    let css = read(OVERLAY);
    must(
        rule_body(&css, "\n.lock-badge {"),
        "display: none;",
        "解锁态不该常挂锁标",
    );
    must(
        rule_body(&css, "html[data-locked='true'] .lock-badge {"),
        "display: inline-flex;",
        "锁定态要露出锁标",
    );
    // 按住 Alt（data-peek）时接指针并亮起
    must(
        rule_body(&css, "html[data-peek='true'] .lock-badge {"),
        "pointer-events: auto;",
        "窥视态锁标要接指针",
    );
}

/// overlayUiLocks「UI-18：强制配色（Windows 高对比度）下靠内阴影 / 彩底表达的状态改用 outline / border + 系统色」
#[test]
fn ui_18_forced_colors_use_outline_and_system_colors() {
    let overlay_css = read(OVERLAY);
    let overlay = forced_colors_block(&overlay_css, OVERLAY);
    // 3A 移交清单点名的几类：焦点环、协同高亮三档、关联 / 已知左缘线、推荐格、留牌徽章
    for sel in [
        "button:focus-visible",
        "[data-card-id].synergy {",
        "[data-card-id].synergy-src {",
        "[data-card-id].synergy-locked {",
        ".row.linked::before",
        ".arena-draft-card-widget.arena-offer-best .arena-draft-card-stats",
        ".mulligan-card-widget.mull-offer-best .mulligan-card-stats",
        ".mulligan-card-badge {",
        ".ohm-chips .ohm-chip.known {",
    ] {
        assert!(overlay.contains(sel), "forced-colors 段漏了 {sel}");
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

/// overlayUiLocks「D2-23：悬浮层文字弹层只给宿主定宽，内层随宿主（不再比内容区宽出一个 padding）」
#[test]
fn d2_23_text_pop_width_on_host_only() {
    let tokens = read(TOKENS);
    // 宿主：border-box 定宽 + 内边距 + overflow:hidden（overlay.css）——内层再定同宽必然溢出
    must(
        rule_body(&tokens, "#card-pop.text-mode,\n.pop-text {"),
        "width: 220px;",
        "文字弹层宿主定宽",
    );
    must(
        rule_body(&tokens, "#card-pop {"),
        "padding: 8px;",
        "#card-pop 内边距",
    );
    // 行首锚定：overlay.css 前面还有 `body.solo-panel #card-pop {`（IR-F-02 的 no-drag），子串会先命中它
    must(
        rule_body(&read(OVERLAY), "\n#card-pop {"),
        "overflow: hidden;",
        "#card-pop 要裁切",
    );
    let inner = rule_body(&tokens, "#card-pop.text-mode .pop-text {");
    must(
        inner,
        "width: auto;",
        "内层仍定宽 220：英文图例末尾字母被裁",
    );
    must(inner, "overflow-wrap: break-word;", "内层长词要断");
}

/// overlayUiLocks「D1-13：低样本不降透明 / 不整块变灰，CSS 里不再有写死中文的 content」
#[test]
fn d1_13_low_sample_not_faded_and_no_hardcoded_cjk_content() {
    let low = js_re("low-data");
    let dimming = js_re(r"opacity|filter:\s*grayscale");
    for rel in [OVERLAY, COMP_OVERLAY, MAIN, TOKENS] {
        let css = strip_block_comments(&read(rel), "");
        for (selectors, body) in flat_rules(&css) {
            let selectors = selectors.trim();
            if !low.is_match(selectors) {
                continue;
            }
            assert!(
                !dimming.is_match(&body),
                "{rel} 的 {selectors} 还在靠透明度 / 变灰表达「样本少」（§4.2 数值不变灰、不降透明）"
            );
        }
        // CSS content 里的中文不走 i18n，英文界面照样显示中文（旧的 `○ 样本少` 死规则）
        must_not(
            &css,
            r"content:\s*'[^']*[一-鿿][^']*'",
            &format!("{rel} 的 content 写死了中文"),
        );
    }
    // 低样本类名本身仍由渲染层挂着（语义不丢，只是不再有降透明的表现规则；TS arena.ts → hm-ui arena/stage.rs）
    let arena = read("crates/hm-ui/src/overlay/arena/stage.rs");
    must(
        &arena,
        r#"arena-offer-low-data""#,
        "hm-ui 三选一格不再挂低样本类名",
    );
    let overlay = read(OVERLAY);
    must(
        rule_body(&overlay, ".arena-draft-options {"),
        "align-content: start;",
        ".arena-draft-options 顶对齐",
    );
    let note = rule_body(&overlay, ".arena-draft-options > .arena-draft-note {");
    must(note, "grid-column: 1 / -1;", "注记要跨满整行");
    must(
        note,
        r"background: var\(--hm-stage-bg\);",
        "注记落在游戏画面上，要垫舞台深底",
    );
    must(
        rule_body(&read(COMP_OVERLAY), ".arena-draft-note {"),
        r"color: var\(--hm-text-3\);",
        ".arena-draft-note 用三级字",
    );
    // 头行 / sample 态徽章的样式在
    must(
        rule_body(&overlay, ".arena-draft-card-head .low {"),
        r"color: var\(--hm-sample-text\);",
        "格头行低样本字色",
    );
    must(
        rule_body(&overlay, ".mulligan-card-badge.mull-adv-sample {"),
        r"color: var\(--hm-sample-text\);",
        "留牌徽章 sample 态字色",
    );
    // 渲染层：头行、○、注记都真的有产出点（不是只留 CSS；TS arena.ts / mulligan.ts → hm-ui 同名组件）
    must(&arena, "arena-draft-card-head", "hm-ui 三选一格没有头行");
    must(&arena, "arena-draft-note", "hm-ui 三选一舞台没有注记");
    must(
        &arena,
        r#"class="shape sample pre""#,
        "hm-ui 格头行没有低样本 ○（TS shape('sample', 'pre')）",
    );
    must(
        &read("crates/hm-ui/src/overlay/stage/mulligan.rs"),
        "mulligan-card-head",
        "hm-ui 留牌格没有头行",
    );
}

/// O-8（验收 §2.2 G）：行 hover 的 1px 内描边不得盖掉协同高亮三档。`.row[data-card-id]:hover` 与
/// `[data-card-id].synergy-src.synergy-locked` 同特异性且写在后面：指针停在刚点开钉住的来源行上时，来源行只剩 1px、
/// 没有外发光，比「受影响 + 钉住」那档（1px + 外光）还弱。凡是会落到卡牌行上的 hover 描边规则都要避开三档。
#[test]
fn o_8_row_hover_outline_skips_synergy_rows() {
    let css = strip_block_comments(&read(OVERLAY), "");
    let mut seen = 0;
    for (selectors, body) in flat_rules(&css) {
        if !body.contains("box-shadow") {
            continue;
        }
        for sel in selectors.split(',').map(str::trim) {
            if !(sel.contains(":hover")
                && (sel.contains("[data-card-id]") || sel.contains(".secret-row")))
            {
                continue;
            }
            seen += 1;
            assert!(
                sel.contains(":not(.synergy):not(.synergy-src):not(.synergy-locked)"),
                "overlay.css 的 {sel} 会盖掉协同高亮三档（O-8）"
            );
        }
    }
    assert!(seen >= 2, "卡牌行 hover 描边规则不见了（命中 {seen} 条）");
}
