//! `src/test/tokens.test.ts`（设计令牌的回归锁，FINAL-SPEC v1.1 §9.1）的平移，按 prep/r15-del-main-ts 之后的 23 条。
//!
//! 全是源码锁：零匹配守卫照搬（扫描面先断言非空）。对比度用例用 TS 原文自带的那份 WCAG 算术（不复用被测模块）。
//!
//! 改锚（批 5 删 TS 悬浮层 / 共享层与 `src/renderer/overlay.html` 之后的扫描面）：
//! - 「两个宿主页的加载顺序」悬浮层一侧：`overlay.html` 的 `<link>` → hm-ui `boot.rs` 的 `Page::stylesheets`；
//!   `<html data-host="overlay">` → `prepare_document` 给悬浮层页写 `data-host="overlay"`；
//! - 「被删的 38 个变量名」「C 段退役的 13 个旧名」的渲染层扫描面：TS 源码 + `overlay.html` → hm-ui 源码
//!   （`crates/hm-ui/src/**/*.rs`、两份 trunk 页、`boot.js`）；
//! - 「D1-15 每个类选择器都有 DOM 来源」的来源：去掉 TS 源码与 `overlay.html`，留 hm-ui（字符串字面量、`format!`
//!   占位符前后缀、`class:` 开关、两份 trunk 页、`boot.js`）与 hm-app 的 `class="…"`；另加宿主设置行表
//!   `hm-domain/src/settings_ui_schema.rs`（WP-2C W4 从 hm-app `settings/ui_schema.rs` 下沉）的字符串（依赖规则 id
//!   即行类名 `dep-*`，由 hm-ui `row_class` 原样拼进 class；TS 时代由 `src/shared/settingsMeta.ts` 产出）。
//!   只剩 TS 碰巧产出的三个类登记进交接表。

use std::collections::{BTreeMap, HashMap, HashSet};

use regex::Captures;

use super::{
    files_with_ext, overlay_sheet_names, read, read_raw, rule_body, rust_lex, strip_block_comments,
    COMP_MAIN, COMP_OVERLAY, MAIN, OVERLAY, TOKENS,
};
use crate::util::{js_re, read_text};

/// 注释里点名「删了哪些」是合法的文档行为，扫描只看真声明 / 真引用（CSS 块注释与 HTML 注释都换成一个空格）。
fn strip_comments(text: &str) -> String {
    let css = strip_block_comments(text, " ");
    js_re(r"<!--[\s\S]*?-->")
        .replace_all(&css, " ")
        .into_owned()
}

/// 一条规则的声明体（同 [`rule_body`]；TS 原式的第三参只是报错标签）。
fn body<'a>(css: &'a str, selector: &str) -> &'a str {
    rule_body(css, selector)
}

/// tokens.css 的 A 段（`:root {`）与 B 段（`html[data-base='light'] {`）。
fn ab_blocks(tokens: &str) -> (&str, &str) {
    (
        body(tokens, ":root {"),
        body(tokens, "html[data-base='light'] {"),
    )
}

/* ───────────────────────── tokens.css 结构 ───────────────────────── */

/// C 段最后 13 个旧名（2026-09-23 D1-15 迁移到 --hm-* 后删除）。渲染层不得再声明或引用。
const RETIRED_LEGACY: [&str; 13] = [
    "--bg-2",
    "--border-strong",
    "--surface",
    "--surface-hover",
    "--border",
    "--text",
    "--text-dim",
    "--text-faint",
    "--muted",
    "--accent",
    "--green",
    "--radius",
    "--radius-sm",
];

/// tokens「tokens.css：令牌段齐全（组件层已拆出），--hm-* 原语与旧名派生都在」
#[test]
fn token_sections_and_primitives_present() {
    let css = read(TOKENS);
    // F / G 段已搬进 components-main.css / components-overlay.css，tokens.css 只剩两窗共用的部分
    for marker in ["A 段", "A'段", "B 段", "C 段", "D 段", "E 段", "H 段"] {
        assert!(css.contains(marker), "缺 {marker}");
    }
    for marker in ["F 段", "G 段"] {
        assert!(
            !css.contains(&format!("   {marker} · ")),
            "{marker} 应已移出 tokens.css"
        );
    }
    // 原语抽查（§2.1.1–2.1.4 每张表各取几个）
    for token in [
        "--hm-base:",
        "--hm-base-sidebar:",
        "--hm-base-elevated:",
        "--hm-surface-rgb:",
        "--hm-row-rgb:",
        "--hm-surface-1:",
        "--hm-surface-3:",
        "--hm-line:",
        "--hm-line-strong:",
        "--hm-text:",
        "--hm-text-2:",
        "--hm-text-3:",
        "--hm-accent:",
        "--hm-ok:",
        "--hm-warn:",
        "--hm-err:",
        "--hm-sample:",
        "--hm-unknown:",
        "--hm-radius-xs:",
        "--hm-radius-sm:",
        "--hm-radius-md:",
        "--hm-radius-lg:",
        "--hm-radius-panel:",
        "--hm-shadow-1:",
        "--hm-shadow-2:",
        "--hm-shadow-pop:",
        "--hm-motion-fast:",
        "--hm-motion-base:",
        "--hm-motion-enter:",
    ] {
        assert!(css.contains(token), "tokens.css 缺原语 {token}");
    }
    // C 段已清空（§2.1「文件与加载」；最后 13 个旧名 2026-09-23 D1-15 迁移后删除）
    let stripped = strip_comments(&css);
    for legacy in RETIRED_LEGACY {
        assert!(
            !stripped.contains(&format!("{legacy}:")),
            "tokens.css 又声明了旧名 {legacy}"
        );
    }
}

/// tokens「tokens.css：8px 档是 --hm-radius-md（旧名 --radius-sm 已退役），.btn 用 --hm-radius-sm（6）」
#[test]
fn radius_md_is_8px_and_btn_uses_radius_sm() {
    let css = read(TOKENS);
    assert!(
        !js_re("--radius-sm:").is_match(&css),
        "旧名 --radius-sm 又声明了"
    );
    assert!(
        js_re(r"--hm-radius-md:\s*8px").is_match(&css),
        "--hm-radius-md 不是 8px"
    );
    assert!(
        js_re(r"--hm-radius-sm:\s*6px").is_match(&css),
        "--hm-radius-sm 不是 6px"
    );
    // §8 按钮：border-radius 必须是 --hm-radius-sm，不能误用旧名（过渡期最高风险的 6/8 错位）
    let btn = body(&css, ".btn {");
    assert!(js_re(r"border-radius:\s*var\(--hm-radius-sm\)").is_match(btn));
    assert!(!js_re(r"border-radius:\s*var\(--radius-sm\)").is_match(btn));
}

/// tokens「tokens.css：--hm-glass 的下限是字面 .4，不许变量化（§0.1 #3 / §3.9 硬约束）」
#[test]
fn glass_floor_is_literal_04() {
    for rel in [TOKENS, OVERLAY] {
        let css = read(rel);
        let line = css
            .split('\n')
            .find(|l| l.contains("--hm-glass:"))
            .unwrap_or_else(|| panic!("{rel} 缺 --hm-glass 声明"));
        assert!(
            js_re(r"max\(var\(--panel-alpha[^)]*\),\s*0?\.4\)").is_match(line),
            "{rel} 的 --hm-glass 下限必须是字面 .4（不能写成 var(--hm-glass-min)）"
        );
    }
}

/// tokens「tokens.css：行底随 --panel-alpha 联动（§0.1 #4，终结「拉到 0.4 只有缝隙透出」）」
#[test]
fn row_bg_follows_panel_alpha() {
    // prettier 会把长声明折行，断言前先把空白压平：这里查的是「联动公式在不在」，不是排版
    let css = js_re(r"\s+").replace_all(&read(TOKENS), " ").into_owned();
    for pat in [
        r"--hm-row-bg: rgba\( ?var\(--hm-row-rgb\) / calc\(",
        r"--hm-row-bg-hover: rgba\( ?var\(--hm-row-rgb\) / calc\(",
        // 公式必须真的引用 --panel-alpha，否则「拉到 0.4 只有缝隙透出」会原样复发
        r"--hm-row-bg: rgba\([^;]*var\(--panel-alpha",
    ] {
        assert!(js_re(pat).is_match(&css), "行底联动公式缺 /{pat}/");
    }
}

/* ───────────────────────── 旧字面清零 ───────────────────────── */

/// §9.1 点名的旧字面：任何一处残留都会在换肤 / 0.4 透明度下露馅。
const DEAD_LITERALS: [&str; 9] = [
    "#23242b",
    "#16161a",
    "#1c1c22",
    "rgba(28,28,30",
    "rgba(10,132,255",
    "#8cc4ff",
    "#9cc7ff",
    "#7ab8ff",
    "rgba(8,10,16",
];

/// tokens「两份 CSS 都不再含 §9.1 点名的旧字面（漏一处，0.4 透明度就露出不透明块）」
#[test]
fn dead_literals_gone_from_main_and_overlay_css() {
    assert_eq!(
        DEAD_LITERALS.len(),
        9,
        "旧字面清单被改动过，请同步规范 §9.1"
    );
    for rel in [MAIN, OVERLAY] {
        let css = read(rel).to_lowercase();
        for lit in DEAD_LITERALS {
            let lit = lit.to_lowercase();
            // 逐条定位到行号，失败时直接告诉人改哪一行
            let lines: Vec<usize> = css
                .split('\n')
                .enumerate()
                .filter(|(_, l)| l.contains(&lit))
                .map(|(i, _)| i + 1)
                .collect();
            assert!(lines.is_empty(), "{rel} 仍含旧字面 {lit}（行 {lines:?}）");
        }
    }
}

/// tokens「悬浮层两份 CSS：字号一律 em + 兜底公式，不再有裸 px 字号（§2.2）」
#[test]
fn overlay_css_has_no_bare_px_font_size() {
    let css = format!("{}\n{}", read(OVERLAY), read(COMP_OVERLAY));
    let px = js_re(r"font-size:\s*[0-9.]+px");
    // 兜底公式里的 9px 在 calc() 内，是分母补偿，不算裸字号
    let bare: Vec<String> = css
        .split('\n')
        .enumerate()
        .filter(|(_, l)| px.is_match(l) && !l.contains("calc("))
        .map(|(i, l)| format!("{}: {}", i + 1, l.trim()))
        .collect();
    assert!(
        bare.is_empty(),
        "悬浮层 CSS 仍有裸 px 字号：\n{}",
        bare.join("\n")
    );
}

/// tokens「overlay.css：兜底公式确实用上了（0.7 缩放下不得低于 9px）」
#[test]
fn overlay_css_uses_9px_floor_formula() {
    let hits = js_re(r"max\(var\(--fs[^)]*\),\s*calc\(9px\s*/\s*var\(--overlay-scale")
        .find_iter(&read(OVERLAY))
        .count();
    // 零匹配守卫：规范 §2.2 列了 13 个类要用这条公式，少于 8 处说明根本没落实
    assert!(hits >= 8, "兜底公式只出现 {hits} 处，§2.2 要求覆盖 13 个类");
}

/* ───────────────────────── 两个宿主都挂上了 tokens.css ───────────────────────── */

/// tokens「两个宿主页各自按 tokens → 组件层 → 自有样式的顺序加载，且不串宿主」
#[test]
fn hosts_load_tokens_then_components_then_own() {
    // 主窗：出货的 WASM 主窗页 crates/hm-ui/index.html（首帧骨架静态挂三张表，prep 同此）
    let rel = "crates/hm-ui/index.html";
    let html = read(rel);
    let pos = |needle: &str| html.find(needle).filter(|&at| at > 0);
    let tokens_at = pos("styles/tokens.css").expect("index.html 没引入 tokens.css");
    let comp_at = pos("styles/components-main.css").expect("index.html 没引入 components-main.css");
    let own_at = pos("styles/main.css").expect("index.html 没引入 main.css");
    // 覆盖链：令牌在最前，组件层居中，宿主自有样式最后（它要能盖住前两者）
    assert!(
        tokens_at < comp_at,
        "{rel} 必须先引 tokens.css 再引 components-main.css"
    );
    assert!(
        comp_at < own_at,
        "{rel} 必须先引 components-main.css 再引 main.css"
    );
    // 拆分的全部收益在这一条：别的宿主那份组件层不该被加载
    assert!(
        !html.contains("components-overlay"),
        "{rel} 不该加载 components-overlay"
    );
    // 悬浮层：hm-ui 悬浮层页由 boot.rs 按页插三张（TS overlay.html 的 <link> 随批 5 删除）
    let sheets = overlay_sheet_names();
    assert_eq!(
        sheets,
        ["tokens.css", "components-overlay.css", "overlay.css"],
        "悬浮层必须按 tokens → components-overlay → overlay 加载"
    );
    assert!(
        !sheets.iter().any(|s| s.contains("components-main")),
        "悬浮层不该加载 components-main"
    );
    // A' 段的 --hm-surface-rgb: 15 16 22 挂在 html[data-host="overlay"] 上：悬浮层页由 boot.rs 写这条属性
    assert!(
        js_re(r#"Page::Overlay \{\s*set_root_attr\("data-host", "overlay"\)"#)
            .is_match(&read("crates/hm-ui/src/boot.rs")),
        "悬浮层页不再写 <html data-host=\"overlay\">"
    );
    assert!(
        !js_re("<html[^>]*data-host=").is_match(&html),
        "主窗页不该静态挂 data-host"
    );
}

/// tokens「主窗与悬浮层的 :root 只做旧名派生，不再自带字面值（§2.1「文件与加载」）」
#[test]
fn root_blocks_only_derive_names() {
    // 主窗旧名 2026-09-23 全部迁走（D1-15），main.css 不再有 :root
    assert!(
        !strip_comments(&read(MAIN)).contains(":root {"),
        "main.css 又长出了 :root 旧名块"
    );
    let css = read(OVERLAY);
    let decls: Vec<&str> = body(&css, ":root {")
        .split('\n')
        .map(str::trim)
        .filter(|l| l.starts_with("--"))
        .collect();
    // 悬浮层的旧名兼容面 2026-09-19 整体删除，:root 只剩 --hm-glass 一条
    let names: Vec<&str> = decls
        .iter()
        .map(|d| d.split(':').next().unwrap_or("").trim())
        .collect();
    assert_eq!(
        names,
        ["--hm-glass"],
        "overlay.css 的 :root 只该剩 --hm-glass，别再往回加旧名别名"
    );
    let allowed = js_re("--hm-glass:|--klass|--z-|--hm-radius-panel:|--hm-glass-top:");
    for decl in decls {
        assert!(
            decl.contains("var(--hm-") || allowed.is_match(decl),
            "{OVERLAY} 的 :root 仍有字面值：{decl}"
        );
    }
}

/* ─────────────────── 旧名别名清除（2026-09-19 用户裁决） ─────────────────── */

/// 被删的 38 个死变量（零 `var()` 引用）。名单与 UI-DESIGN-SPEC §2.1「文件与加载」同源。
const DELETED_VARS: [&str; 38] = [
    // 主窗旧名
    "--bg",
    "--bg-sidebar",
    "--bg-input",
    "--surface-solid",
    "--surface-active",
    "--font",
    "--accent-hover",
    "--orange",
    "--danger",
    "--shadow",
    "--ease",
    // 悬浮层旧名
    "--hm-label",
    "--hm-secondary",
    "--hm-tertiary",
    "--hm-hairline",
    "--hm-divider",
    "--hm-fill",
    "--hm-fill-hover",
    "--hm-green",
    "--hm-orange",
    "--hm-yellow",
    "--hm-red",
    "--hm-purple",
    "--hm-teal",
    "--hm-pink",
    "--hm-radius",
    "--hm-shadow",
    "--hm-inset",
    "--hm-ease",
    // 组件局部（非旧名）：色点已废，值色走 --tone-text
    "--tone",
    // 2026-09-22 UI-08：最后一处引用 td.loss 改走 --hm-err-text（--hm-err 作字不达 AA），随之删除
    "--red",
    // 间距阶 --hm-sp-1..7：产品 CSS 从未引用，间距一律写字面值
    "--hm-sp-1",
    "--hm-sp-2",
    "--hm-sp-3",
    "--hm-sp-4",
    "--hm-sp-5",
    "--hm-sp-6",
    "--hm-sp-7",
];

/// 五份产品样式表。
const CSS_FILES: [&str; 5] = [TOKENS, COMP_MAIN, MAIN, COMP_OVERLAY, OVERLAY];

/// 渲染层（hm-ui）的源码与页面：`.rs`、两份 trunk 页、`boot.js`（相对仓库根 → 原文）。
fn renderer_files() -> Vec<(String, String)> {
    let root = super::root();
    let mut out: Vec<(String, String)> = [
        "crates/hm-ui/index.html",
        "crates/hm-ui/overlay.html",
        "crates/hm-ui/boot.js",
    ]
    .into_iter()
    .map(|rel| (rel.to_string(), read_raw(rel)))
    .collect();
    let rs = files_with_ext("crates/hm-ui/src", "rs");
    assert!(
        rs.len() > 50,
        "hm-ui 只扫到 {} 个 .rs，扫描不作数",
        rs.len()
    );
    for path in rs {
        let rel = crate::util::rel_slash(&root, &path);
        let text = read_text(&path).unwrap_or_else(|err| panic!("{rel}：{err}"));
        out.push((rel, text));
    }
    out
}

/// `NAME(?![\w-])`：regex crate 无先行断言，改成「其后是非 `[A-Za-z0-9_-]` 字符或文本结束」。
fn bare_name(name: &str) -> regex::Regex {
    js_re(&format!("{}(?:[^A-Za-z0-9_-]|$)", regex::escape(name)))
}

/// tokens「被删的 38 个变量名不再出现在任何 CSS / HTML / TS 里（注释除外）」
#[test]
fn deleted_vars_never_reappear() {
    // 30 个是 src/renderer/styles 实测的零 var() 引用声明，7 个是只活在设计系统副本里的间距阶，1 个（--red）后删
    assert_eq!(DELETED_VARS.len(), 38, "被删名单被改动过，请同步规范 §2.1");
    let mut files: Vec<(String, String)> = CSS_FILES
        .into_iter()
        .chain(["docs/ui-design/tokens.css"])
        .map(|rel| (rel.to_string(), read_raw(rel)))
        .collect();
    let root = super::root();
    for path in files_with_ext("docs/ui-design/prototype/boards", "html") {
        let rel = crate::util::rel_slash(&root, &path);
        let text = read_text(&path).unwrap_or_else(|err| panic!("{rel}：{err}"));
        files.push((rel, text));
    }
    files.extend(renderer_files());
    // 零匹配守卫：扫描面必须像样，且扫描器要能在同一批文件里真的命中「仍在用」的名字
    assert!(
        files.len() > 60,
        "扫描面只有 {} 个文件，扫描不作数",
        files.len()
    );
    let texts: Vec<(String, String)> = files
        .into_iter()
        .map(|(rel, text)| (rel, strip_comments(&text)))
        .collect();
    for live in ["--hm-surface-1", "--hm-radius-md", "--hm-glass"] {
        let re = bare_name(live);
        assert!(
            texts.iter().any(|(_, t)| re.is_match(t)),
            "扫描器连在用的 {live} 都找不到，说明扫描逻辑坏了"
        );
    }
    let mut hits = Vec::new();
    for name in DELETED_VARS {
        let re = bare_name(name);
        for (rel, text) in &texts {
            if let Some(line) = text.split('\n').position(|l| re.is_match(l)) {
                hits.push(format!("{rel}:{} {name}", line + 1));
            }
        }
    }
    assert!(
        hits.is_empty(),
        "被删的变量名又出现了：\n{}",
        hits.join("\n")
    );
}

/* ───────────────────────── 窗口底色 ───────────────────────── */

/// tokens「窗口底色与 --hm-base 同值（消首屏闪色，§5.1 / §9.1）」
#[test]
fn window_background_matches_hm_base() {
    // 主进程归档到 archive/electron-ts 后，窗口底色由 Tauri 的窗口声明给出
    let conf = read("crates/hm-app/tauri.conf.json");
    let hits = conf.matches(r##""backgroundColor": "#151517""##).count();
    assert!(
        hits >= 1,
        "tauri.conf.json 里没有 #151517 的窗口底色，实际 {hits} 处"
    );
    assert!(!conf.contains("#131120"), "仍残留旧底色 #131120");
    assert!(js_re(r"--hm-base:\s*#151517").is_match(&read(TOKENS)));
}

/* ───────────────────────── 对比度（数值复核） ───────────────────────── */

/// 颜色（0–255 通道 + alpha）。
type Rgba = [f64; 4];

/// sRGB 通道线性化（TS 用例原式，阈值 0.03928）。
fn lin(c: f64) -> f64 {
    let v = c / 255.0;
    if v <= 0.03928 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

fn lum(c: Rgba) -> f64 {
    0.2126 * lin(c[0]) + 0.7152 * lin(c[1]) + 0.0722 * lin(c[2])
}

fn ratio(a: f64, b: f64) -> f64 {
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// `#rrggbb` → 通道；解析失败直接失败（而不是返回 0 让断言静默通过）。
fn hex_rgb(hex: &str) -> Rgba {
    let caps = js_re("(?i)^#([0-9a-f]{6})$")
        .captures(hex.trim())
        .unwrap_or_else(|| panic!("不是 #rrggbb：{hex}"));
    let h = &caps[1];
    let ch = |i: usize| f64::from(u8::from_str_radix(&h[i..i + 2], 16).expect("hex"));
    [ch(0), ch(2), ch(4), 1.0]
}

/// WCAG 2.x 相对亮度对比度（只收 #rrggbb）。
fn wcag(fg: &str, bg: &str) -> f64 {
    ratio(lum(hex_rgb(fg)), lum(hex_rgb(bg)))
}

/// 从一条规则体里取 `--name: #hex` 的值；取不到就失败。
fn token_hex(body: &str, name: &str, label: &str) -> String {
    js_re(&format!(
        r"{}:\s*(#[0-9a-fA-F]{{6}})\b",
        regex::escape(name)
    ))
    .captures(body)
    .map(|c| c[1].to_string())
    .unwrap_or_else(|| panic!("{label} 里找不到 {name} 的十六进制值"))
}

/// tokens「UI-08：primary 实底三档与 err 文字在两种基底上都达 AA 4.5:1」
#[test]
fn ui_08_accent_fills_and_err_text_reach_aa() {
    let css = read(TOKENS);
    let (dark, light) = ab_blocks(&css);
    let white = token_hex(dark, "--hm-text-on-accent", "A 段");
    let mut rows: Vec<(String, f64)> = Vec::new();
    for (label, block) in [("深", dark), ("浅", light)] {
        for name in [
            "--hm-accent-fill",
            "--hm-accent-fill-hover",
            "--hm-accent-fill-active",
        ] {
            rows.push((
                format!("{label} {name} on on-accent 白字"),
                wcag(&white, &token_hex(block, name, label)),
            ));
        }
    }
    // err 文字：主窗底、悬浮层行底（#23242b = --hm-row-rgb 35 36 43）、浅色底
    let err_dark = token_hex(dark, "--hm-err-text", "A 段");
    rows.push((
        "深 --hm-err-text on --hm-base".into(),
        wcag(&err_dark, &token_hex(dark, "--hm-base", "A 段")),
    ));
    rows.push((
        "深 --hm-err-text on 悬浮层行底 #23242b".into(),
        wcag(&err_dark, "#23242b"),
    ));
    let err_light = token_hex(light, "--hm-err-text", "B 段");
    rows.push((
        "浅 --hm-err-text on --hm-base".into(),
        wcag(&err_light, &token_hex(light, "--hm-base", "B 段")),
    ));
    let bad: Vec<String> = rows
        .iter()
        .filter(|(_, r)| *r < 4.5)
        .map(|(what, r)| format!("{what}: {r:.2}"))
        .collect();
    assert!(bad.is_empty(), "不达 AA：\n{}", bad.join("\n"));
    // 反证：accent 本身压白字确实不达标（这才需要单独一档 fill）
    assert!(wcag(&white, &token_hex(dark, "--hm-accent", "A 段")) < 4.5);
}

/// tokens「UI-09：四个薄叠加层令牌深色给白 alpha、浅色给黑 alpha（浅色主题下不再整片消失）」
#[test]
fn ui_09_thin_overlays_white_on_dark_black_on_light() {
    let css = read(TOKENS);
    let (dark, light) = ab_blocks(&css);
    let alpha_of = |block: &str, name: &str, label: &str| -> (String, f64) {
        let caps = js_re(&format!(
            r"{}:\s*rgba\(([0-9]+), ([0-9]+), ([0-9]+), ([0-9.]+)\)",
            regex::escape(name)
        ))
        .captures(block)
        .unwrap_or_else(|| panic!("{label} 缺 {name}（或不是 rgba 字面）"));
        (
            format!("{} {} {}", &caps[1], &caps[2], &caps[3]),
            caps[4].parse().expect("alpha"),
        )
    };
    for name in ["--hm-scroll-thumb", "--hm-skel", "--hm-grid", "--hm-track"] {
        let (d_rgb, d_a) = alpha_of(dark, name, "A 段");
        let (l_rgb, l_a) = alpha_of(light, name, "B 段");
        assert_eq!(d_rgb, "255 255 255", "{name} 深色应是白 alpha");
        assert_eq!(l_rgb, "0 0 0", "{name} 浅色应是黑 alpha");
        assert!(
            d_a > 0.0 && d_a < 0.5 && l_a > 0.0 && l_a < 0.5,
            "{name} alpha 越界"
        );
    }
}

/// tokens「IR2-E-10：四种稀有度宝石渐变的两端色标对白色费用数字都 ≥4.5:1（两窗共用，不计投影 / 描边）」
#[test]
fn ir2_e_10_gem_gradient_stops_hold_white_digits() {
    let css = read(TOKENS);
    let dark = body(&css, ":root {");
    let gem = body(&css, ".gem {");
    // 宝石数字恒白：主窗 / 悬浮层 / 弹层都是这一条（浅色基底也不换字色）
    assert!(
        js_re(r"(?:^|[\s;])color:\s*#fff;").is_match(gem),
        ".gem 的数字色不再是白色，本用例的前提变了"
    );
    let mut rows = Vec::new();
    for rarity in ["common", "rare", "epic", "legendary"] {
        let caps = js_re(&format!(
            r"(?i)--hm-gem-{rarity}:\s*linear-gradient\(180deg,\s*(#[0-9a-f]{{6}}),\s*(#[0-9a-f]{{6}})\)"
        ))
        .captures(dark)
        .unwrap_or_else(|| panic!("A 段缺 --hm-gem-{rarity} 两色标渐变"));
        for stop in [&caps[1], &caps[2]] {
            let r = wcag("#ffffff", stop);
            if r < 4.5 {
                rows.push(format!("--hm-gem-{rarity} 色标 {stop}: 白字 {r:.2}"));
            }
        }
    }
    assert!(rows.is_empty(), "宝石白字不达 AA：\n{}", rows.join("\n"));
    // 反证：修前的上段色标确实不达标（传说 #e0a13a 2.25、普通 #8a9099 3.22、稀有 #4a8ee8 3.32）
    for old in ["#e0a13a", "#8a9099", "#4a8ee8"] {
        assert!(wcag("#ffffff", old) < 4.5, "{old} 压白字本应 <4.5");
    }
}

/// 从规则体解析 `--name: value`（prettier 会把长值折行，先压平空白；后出现的覆盖先出现的）。
fn token_table(bodies: &[&str]) -> HashMap<String, String> {
    let decl = js_re(r"(--[a-z0-9-]+):\s*([^;]+);");
    let mut map = HashMap::new();
    for body in bodies {
        let flat = js_re(r"\s+")
            .replace_all(&strip_block_comments(body, ""), " ")
            .replace("( ", "(")
            .replace(" )", ")");
        for c in decl.captures_iter(&flat) {
            map.insert(c[1].to_string(), c[2].trim().to_string());
        }
    }
    map
}

/// 令牌 → 颜色：只认 `#rrggbb`、`rgba(r, g, b, a)`、`var(--x)`、`color-mix(in srgb, var(--x) p%, #fff)`；解析不了就失败。
fn resolve_token(map: &HashMap<String, String>, name: &str) -> Rgba {
    resolve_at(map, name, 0)
}

fn resolve_at(map: &HashMap<String, String>, name: &str, depth: u32) -> Rgba {
    assert!(depth < 8, "{name} 的 var() 链过深");
    let raw = map
        .get(name)
        .unwrap_or_else(|| panic!("令牌表里没有 {name}"));
    if js_re("(?i)^#([0-9a-f]{6})$").is_match(raw) {
        return hex_rgb(raw);
    }
    if let Some(c) =
        js_re(r"^rgba?\(\s*([0-9]+),\s*([0-9]+),\s*([0-9]+)(?:,\s*([0-9.]+))?\s*\)$").captures(raw)
    {
        let n = |i: usize| -> f64 { c[i].parse().expect("通道") };
        let a = c.get(4).map_or(1.0, |m| m.as_str().parse().expect("alpha"));
        return [n(1), n(2), n(3), a];
    }
    if let Some(c) = js_re(r"^var\((--[a-z0-9-]+)\)$").captures(raw) {
        return resolve_at(map, &c[1], depth + 1);
    }
    if let Some(c) =
        js_re(r"^color-mix\(in srgb, var\((--[a-z0-9-]+)\) ([0-9]+)%, #fff\)$").captures(raw)
    {
        let base = resolve_at(map, &c[1], depth + 1);
        let p: f64 = c[2].parse::<f64>().expect("百分比") / 100.0;
        let mix = |v: f64| v * p + 255.0 * (1.0 - p);
        return [mix(base[0]), mix(base[1]), mix(base[2]), 1.0];
    }
    panic!("{name} 的值写法本测试不认识：{raw}")
}

/// `top` 按 alpha 叠到 `bottom` 上（结果不透明）。
fn over(top: Rgba, bottom: Rgba) -> Rgba {
    let a = top[3];
    [
        top[0] * a + bottom[0] * (1.0 - a),
        top[1] * a + bottom[1] * (1.0 - a),
        top[2] * a + bottom[2] * (1.0 - a),
        1.0,
    ]
}

/// 自底向上逐层合成（最底层必须不透明）。
fn flatten(layers: &[Rgba]) -> Rgba {
    assert!(
        (layers[0][3] - 1.0).abs() < f64::EPSILON,
        "最底层必须不透明"
    );
    layers[1..].iter().fold(layers[0], |acc, l| over(*l, acc))
}

/// 多层合成后的 WCAG 对比度（layers 自底向上；最底层必须不透明）。
fn layered(fg: Rgba, layers: &[Rgba]) -> f64 {
    let bg = flatten(layers);
    ratio(lum(over(fg, bg)), lum(bg))
}

/// tokens「IR2-E-04：依赖未开启的设置行不再整行 opacity，行名 / 数值 / 键值降到三级字（≥4.5，高于压暗行 3:1 下限），
/// 说明段不再额外压暗」
#[test]
fn ir2_e_04_dep_off_rows_dim_text_not_opacity() {
    let comp = read(COMP_MAIN);
    // 压暗规则：选择器组以 `.dep.off {` 收尾（前面是 :has() 的无 JS 兜底）
    let at = comp
        .find("\n.dep.off {")
        .filter(|&at| at > 0)
        .unwrap_or_else(|| panic!("{COMP_MAIN} 缺 .dep.off 规则"));
    let close = super::index_of(&comp, "}", at).unwrap_or(comp.len());
    let off = strip_block_comments(&comp[at..close], "");
    assert!(
        js_re(r"pointer-events:\s*none").is_match(&off),
        "依赖行仍要挡住指针"
    );
    assert!(
        !js_re("opacity").is_match(&off),
        "整行 opacity 回来了：说明段又会降到 1.87 / 2.0（IR2-E-04）"
    );
    // 行内文字降一档：行名 / 滑杆数值 / 键值行（浏览器源地址）
    assert!(js_re(r"color:\s*var\(--hm-text-3\)").is_match(body(&comp, ".dep.off .lbl,")));
    let sel_at = comp.find(".dep.off .lbl,").expect(".dep.off .lbl,");
    let sel = &comp[sel_at..super::index_of(&comp, "{", sel_at).unwrap_or(comp.len())];
    for part in [
        ".dep.off .lbl",
        ".dep.off .val",
        ".dep.off > .k",
        ".dep.off > .v",
    ] {
        assert!(sel.contains(part), "压暗行文字规则缺 {part}");
    }
    // 说明段本就是三级字，不得在压暗行里再被 opacity / 更淡的颜色压一次
    assert!(js_re(r"color:\s*var\(--hm-text-3\)").is_match(body(&comp, ".setting-row .hnt {")));
    assert!(
        !js_re(r"\.dep\.off[^{]*\.hnt[^{]*\{").is_match(&strip_block_comments(&comp, "")),
        "压暗行不该再单独改 .hnt"
    );
    // 数值：三级字在卡片上两主题 ≥4.5（设置页整页在 .card 里）；修前整行 .45 的说明段确实 <3
    let tokens = read(TOKENS);
    let (dark, light) = ab_blocks(&tokens);
    for (label, map) in [
        ("深", token_table(&[dark])),
        ("浅", token_table(&[dark, light])),
    ] {
        let card = [
            resolve_token(&map, "--hm-base"),
            resolve_token(&map, "--hm-surface-1"),
        ];
        let t3 = resolve_token(&map, "--hm-text-3");
        let r = layered(t3, &card);
        assert!(r >= 4.5, "{label} 压暗行三级字在卡片上 {r:.2} < 4.5");
        let old = layered([t3[0], t3[1], t3[2], t3[3] * 0.45], &card);
        assert!(
            old < 3.0,
            "{label} 修前整行 .45 的说明段本应 <3（实测 {old:.2}）"
        );
    }
}

/// 规则体里某条声明的值（`(?:^|[\s;])<prop>:\s*([^;]+);`，先去注释）；缺了就失败（零匹配不许静默通过）。
fn decl(body: &str, prop: &str, label: &str) -> String {
    js_re(&format!(r"(?:^|[\s;]){}:\s*([^;]+);", regex::escape(prop)))
        .captures(&strip_block_comments(body, ""))
        .map(|c| c[1].trim().to_string())
        .unwrap_or_else(|| panic!("{label} 缺 {prop}"))
}

/// CSS 颜色写法 → 颜色：`#abc`、`var(--x)`（查令牌表）、`#rrggbb` / `rgb(a)(…)` 字面。
fn to_rgba(map: &HashMap<String, String>, raw: &str, label: &str) -> Rgba {
    if let Some(c) = js_re("(?i)^#([0-9a-f]{3})$").captures(raw) {
        let ch = |k: usize| {
            let d = &c[1][k..=k];
            f64::from(u8::from_str_radix(&format!("{d}{d}"), 16).expect("hex"))
        };
        return [ch(0), ch(1), ch(2), 1.0];
    }
    if let Some(c) = js_re(r"^var\((--[a-z0-9-]+)\)$").captures(raw) {
        return resolve_token(map, &c[1]);
    }
    assert!(
        js_re(r"(?i)^(#[0-9a-f]{6}|rgba?\([^)]*\))$").is_match(raw),
        "{label} 的颜色写法本测试不认识：{raw}"
    );
    let literal = HashMap::from([("--literal".to_string(), raw.to_string())]);
    resolve_token(&literal, "--literal")
}

/// `border: 1px solid <色>;` 的颜色；缺了就失败。
fn solid_border(body: &str, label: &str) -> String {
    js_re(r"(?:^|[\s;])border:\s*1px solid ([^;]+);")
        .captures(&strip_block_comments(body, ""))
        .map(|c| c[1].trim().to_string())
        .unwrap_or_else(|| panic!("{label} 缺 1px 实线描边"))
}

/// 下拉箭头 data URI 里的 stroke 颜色。
fn stroke_of(body: &str, label: &str) -> Rgba {
    let caps = js_re("(?i)stroke='%23([0-9a-f]{6}|[0-9a-f]{3})'")
        .captures(body)
        .unwrap_or_else(|| panic!("{label} 的下拉箭头 data URI 里找不到 stroke 颜色"));
    to_rgba(&HashMap::new(), &format!("#{}", &caps[1]), label)
}

/// IR-E-2-05-r1 用到的规则体（各自从 CSS 里现取）。
struct NonTextRules<'a> {
    arrows: [Rgba; 2],
    done: &'a str,
    err: &'a str,
    off_track: &'a str,
    off_knob: &'a str,
    on_track: &'a str,
    on_knob: &'a str,
    thumb: &'a str,
}

/// 一个主题下的 IR-E2-05-r1 矩阵：低于门槛的对写进 `rows`，返回核算对数。
fn non_text_matrix(
    label: &str,
    map: &HashMap<String, String>,
    arrow: Rgba,
    r: &NonTextRules<'_>,
    rows: &mut Vec<String>,
) -> usize {
    let tok = |n: &str| resolve_token(map, n);
    let col = |raw: &str, what: &str| to_rgba(map, raw, what);
    let mut checked = 0;
    let mut need = |what: String, ratio: f64, min: f64| {
        checked += 1;
        if ratio < min {
            rows.push(format!("{what}: {ratio:.2} < {min}"));
        }
    };
    let base = tok("--hm-base");
    let card = [base, tok("--hm-surface-1")];
    let input = tok("--hm-surface-3");
    // ① 首启引导圆点：白色图标 / 数字压实底按文字算；圆点本身对卡片按非文本算
    for (name, rule) in [("已完成", r.done), ("出错", r.err)] {
        let bg = col(&decl(rule, "background", name), name);
        let fg = col(&decl(rule, "color", name), name);
        need(
            format!("{label} 引导{name}圆点 字 on 底"),
            layered(fg, &[bg]),
            4.5,
        );
        need(
            format!("{label} 引导{name}圆点 底 on 卡片"),
            layered(bg, &card),
            3.0,
        );
    }
    // ② 下拉箭头：输入框凹底（surface-3）叠在 base / 卡片 / 页头上
    for (place, layers) in [
        ("base", vec![base, input]),
        ("卡片", vec![card[0], card[1], input]),
        ("页头", vec![tok("--hm-base-elevated"), input]),
    ] {
        need(
            format!("{label} 下拉箭头 on 输入框（{place}）"),
            layered(arrow, &layers),
            3.0,
        );
    }
    // ③ 开关：关态轨道描边对卡片、关态 knob 对关态轨道；开态轨道对卡片、开态 knob 对开态轨道
    let off_track = [
        card[0],
        card[1],
        col(&decl(r.off_track, "background", ".switch-knob"), "关态轨道"),
    ];
    let ring_color = col(&solid_border(r.off_track, ".switch-knob"), "描边");
    let off_ring = flatten(&[off_track[0], off_track[1], off_track[2], ring_color]);
    need(
        format!("{label} 开关关态描边 on 卡片"),
        layered(off_ring, &[flatten(&card)]),
        3.0,
    );
    let off_knob = col(&decl(r.off_knob, "background", "关态 knob"), "关态 knob");
    need(
        format!("{label} 开关关态 knob on 关态轨道"),
        layered(off_knob, &off_track),
        3.0,
    );
    let on_track = col(&decl(r.on_track, "background", "开态轨道"), "开态轨道");
    need(
        format!("{label} 开关开态轨道 on 卡片"),
        layered(on_track, &card),
        3.0,
    );
    let on_knob = col(&decl(r.on_knob, "background", "开态 knob"), "开态 knob");
    need(
        format!("{label} 开关开态 knob on 开态轨道"),
        layered(on_knob, &[card[0], card[1], on_track]),
        3.0,
    );
    // ④ 滑杆 thumb：描边叠在 thumb 自己的底上，对卡片 / 未填轨道（--hm-track）
    let thumb_fill = col(&decl(r.thumb, "background", "thumb"), "thumb");
    let ring = flatten(&[
        thumb_fill,
        col(&solid_border(r.thumb, "thumb"), "thumb 描边"),
    ]);
    need(
        format!("{label} 滑杆 thumb 描边 on 卡片"),
        layered(ring, &[flatten(&card)]),
        3.0,
    );
    let unfilled = flatten(&[card[0], card[1], tok("--hm-track")]);
    need(
        format!("{label} 滑杆 thumb 描边 on 未填轨道"),
        layered(ring, &[unfilled]),
        3.0,
    );
    checked
}

/// tokens「IR-E2-05-r1：引导圆点白字 ≥4.5，下拉箭头 / 开关 / 滑杆 thumb ≥3（两主题 × 真实表面逐层合成）」
#[test]
fn ir_e2_05_r1_non_text_ui_contrast() {
    let tokens = read(TOKENS);
    let (dark, light) = ab_blocks(&tokens);
    let comp = read(COMP_MAIN);
    let main = read(MAIN);
    let sel_at = comp
        .find("\nselect {\n  appearance: none;")
        .filter(|&at| at > 0)
        .expect("components-main.css 缺 `select { appearance: none; … }`（下拉箭头那条）");
    let sel_close = super::index_of(&comp, "}", sel_at).unwrap_or(comp.len());
    let rules = NonTextRules {
        arrows: [
            stroke_of(&comp[sel_at..sel_close], "select"),
            stroke_of(
                body(&comp, "html[data-base='light'] select {"),
                "html[data-base='light'] select",
            ),
        ],
        done: body(&comp, "#onboard-card .step.done .num {"),
        err: body(&comp, "#onboard-card .step.err .num {"),
        off_track: body(&main, ".switch-knob {"),
        off_knob: body(&main, ".switch-knob::after {"),
        on_track: body(&main, ".switch input:checked + .switch-knob {"),
        on_knob: body(&main, ".switch input:checked + .switch-knob::after {"),
        thumb: body(&comp, "input[type='range']::-webkit-slider-thumb {"),
    };
    let mut rows = Vec::new();
    let mut checked = 0;
    for (i, (label, map)) in [
        ("深", token_table(&[dark])),
        ("浅", token_table(&[dark, light])),
    ]
    .into_iter()
    .enumerate()
    {
        checked += non_text_matrix(label, &map, rules.arrows[i], &rules, &mut rows);
    }
    assert!(checked >= 26, "只核算了 {checked} 对，扫描不作数");
    assert!(
        rows.is_empty(),
        "不达标（非文本 ≥3:1 / 圆点字 ≥4.5:1）：\n{}",
        rows.join("\n")
    );
    // 反证：修前的写法在同一套表面上确实不达标（回退任何一处，上面的矩阵就会变红）
    let d = token_table(&[dark]);
    let l = token_table(&[dark, light]);
    let white = [255.0, 255.0, 255.0, 1.0];
    assert!(
        layered(white, &[resolve_token(&d, "--hm-ok")]) < 4.5,
        "深色 --hm-ok 压白字本应 <4.5"
    );
    let light_card_input = [
        resolve_token(&l, "--hm-base"),
        resolve_token(&l, "--hm-surface-1"),
        resolve_token(&l, "--hm-surface-3"),
    ];
    assert!(
        layered([153.0, 153.0, 153.0, 1.0], &light_card_input) < 3.0,
        "浅色 #999 箭头本应 <3"
    );
}

/// tokens「D1-08：两主题的文字 / 状态徽章在卡片、侧栏、输入框、页头上都达 AA 4.5:1（浅色进测试矩阵）」
#[test]
fn d1_08_text_and_badges_reach_aa_on_all_surfaces() {
    let css = read(TOKENS);
    let (dark, light) = ab_blocks(&css);
    let mut rows = Vec::new();
    let mut checked = 0;
    for (label, map) in [
        ("深", token_table(&[dark])),
        ("浅", token_table(&[dark, light])),
    ] {
        let tok = |n: &str| resolve_token(&map, n);
        let base = tok("--hm-base");
        let bgs: [(&str, Vec<Rgba>); 5] = [
            ("base", vec![base]),
            ("卡片", vec![base, tok("--hm-surface-1")]),
            ("侧栏", vec![tok("--hm-base-sidebar")]),
            ("输入框", vec![base, tok("--hm-surface-3")]),
            ("页头 / 菜单", vec![tok("--hm-base-elevated")]),
        ];
        for (bg_name, layers) in &bgs {
            for fg in ["--hm-text", "--hm-text-2", "--hm-text-3"] {
                let r = layered(tok(fg), layers);
                checked += 1;
                if r < 4.5 {
                    rows.push(format!("{label} {fg} on {bg_name}: {r:.2}"));
                }
            }
            // 徽章 / chip / 胶囊：`-text` 字压在「底 + 该色 14%」上（tokens.css -soft 公式）
            for st in ["ok", "warn", "err", "sample", "unknown", "info"] {
                let c = tok(&format!("--hm-{st}"));
                let mut with_soft = layers.clone();
                with_soft.push([c[0], c[1], c[2], 0.14]);
                let r = layered(tok(&format!("--hm-{st}-text")), &with_soft);
                checked += 1;
                if r < 4.5 {
                    rows.push(format!(
                        "{label} --hm-{st}-text on {st}-soft（{bg_name}）: {r:.2}"
                    ));
                }
            }
        }
        // IR2-E-03：卡片里再叠一层卡片——每叠一层 --hm-surface-1 底色抬一档，三档文字在这一层也要 ≥4.5
        let nested = [base, tok("--hm-surface-1"), tok("--hm-surface-1")];
        for fg in ["--hm-text", "--hm-text-2", "--hm-text-3"] {
            let r = layered(tok(fg), &nested);
            checked += 1;
            if r < 4.5 {
                rows.push(format!("{label} {fg} on 嵌套卡面: {r:.2}"));
            }
        }
    }
    assert!(checked >= 86, "只核算了 {checked} 对，扫描不作数");
    assert!(rows.is_empty(), "不达 AA：\n{}", rows.join("\n"));
    // 反证：修前深色三级字 rgba(242,242,244,.5) 在嵌套卡面上确实不达标（回退令牌这里就会变红）
    let dark0 = token_table(&[dark]);
    let card0 = resolve_token(&dark0, "--hm-surface-1");
    assert!(
        layered(
            [242.0, 242.0, 244.0, 0.5],
            &[resolve_token(&dark0, "--hm-base"), card0, card0]
        ) < 4.5,
        "深色 .5 三级字在嵌套卡面上本应 <4.5（IR2-E-03 实测 4.42）"
    );
}

/// tokens「IR-E2-05：胜率 / 胜负「原色作字」都必须走 -text，且在卡片、卡片 + 悬停行、卡片 + 展开行三种表面达 AA」
#[test]
fn ir_e2_05_win_rate_text_tokens_reach_aa_on_row_surfaces() {
    let css = read(TOKENS);
    let (dark, light) = ab_blocks(&css);
    // 令牌本身必须指向 -text（不是原始 --hm-ok/--hm-err，那两条要留给需要饱和色的 .bar-fill 背景）
    for (name, text_of) in [
        ("--hm-wr-high-text", "--hm-ok-text"),
        ("--hm-wr-low-text", "--hm-err-text"),
    ] {
        assert!(
            js_re(&format!(r"{name}:\s*var\({text_of}\)")).is_match(dark),
            "A 段：{name} 必须指向 {text_of}"
        );
    }
    assert!(
        js_re(r"--hm-wr-high:\s*var\(--hm-ok\);").is_match(dark),
        "--hm-wr-high（背景用）不该被顺手改掉"
    );
    assert!(
        js_re(r"--hm-wr-low:\s*var\(--hm-err\);").is_match(dark),
        "--hm-wr-low（背景用）不该被顺手改掉"
    );
    // 选择器必须换成 -text 版本
    assert!(
        js_re(r"\.wr-high\s*\{\s*color:\s*var\(--hm-wr-high-text\)").is_match(&css),
        ".wr-high 应作 -text"
    );
    assert!(
        js_re(r"\.wr-low\s*\{\s*color:\s*var\(--hm-wr-low-text\)").is_match(&css),
        ".wr-low 应作 -text"
    );
    assert!(
        body(&css, ".res-win {").contains("var(--hm-ok-text)"),
        ".res-win 应作 -text（IR-E2-05，UI-08 当时漏了这条）"
    );
    assert!(
        body(&css, ".res-tie {").contains("var(--hm-tie-text)"),
        ".res-tie 应作 -text"
    );
    let main = read(MAIN);
    assert!(
        body(&main, "td.win {").contains("var(--hm-ok-text)"),
        "td.win 应作 -text（IR-E2-05，UI-08 当时漏了这条）"
    );
    // 对比度：卡片 / 卡片 + 悬停行 / 卡片 + 展开行三种表面，两主题（悬停与展开都要先叠卡片那层）
    let mut rows = Vec::new();
    let mut checked = 0;
    for (label, map) in [
        ("深", token_table(&[dark])),
        ("浅", token_table(&[dark, light])),
    ] {
        let tok = |n: &str| resolve_token(&map, n);
        let base = tok("--hm-base");
        let accent = tok("--hm-accent");
        let card = tok("--hm-surface-1");
        let surfaces: [(&str, Vec<Rgba>); 3] = [
            ("卡片", vec![base, card]),
            ("卡片 + 悬停行", vec![base, card, tok("--hm-surface-hover")]),
            (
                "卡片 + 展开行",
                vec![base, card, [accent[0], accent[1], accent[2], 0.14]],
            ),
        ];
        for (surface, layers) in &surfaces {
            for fg in [
                "--hm-wr-high-text",
                "--hm-wr-low-text",
                "--hm-ok-text",
                "--hm-tie-text",
            ] {
                let r = layered(tok(fg), layers);
                checked += 1;
                if r < 4.5 {
                    rows.push(format!("{label} {fg} on {surface}: {r:.2}"));
                }
            }
        }
    }
    assert!(checked >= 20, "只核算了 {checked} 对，扫描不作数");
    assert!(rows.is_empty(), "不达 AA：\n{}", rows.join("\n"));
}

/* ───────── D1-15（= C2-16）：选择器必须有来源；同一选择器不在组件层与页面层各写一份 ───────── */

/// 死选择器交接表。TS 版为空；批 5 删掉 TS 悬浮层 / 共享层之后，下面三个类只剩 TS 「碰巧」产出（hm-ui 没有）：
/// - `gained`（overlay.css `.sep .sep-count.gained`）、`stolen`（tokens.css `.row.stolen`）：TS 的来源只是类型字面量
///   `'gained'` / `'stolen'`（`shared/overlay/panel.ts`），从不当类名挂到 DOM 上；
/// - `pop-tip`（tokens.css `.pop-tip` 键值表段）：唯一产出点是生产零调用的 `shared/cardPopText.ts` `showKvPop`。
///
/// 修掉（删 CSS 或 hm-ui 补产出）后必须从表里删除（下面「已解决」断言会红）。
const PENDING_DEAD: [&str; 3] = ["gained", "pop-tip", "stolen"];

/// 同名选择器冲突交接表（TS 版同为空，IR-F-14 已清零）。
const PENDING_DUP_OVERLAY: [&str; 0] = [];

/// 渲染层能产出的 class 名：完整 token、动态前缀（`format!("pq-{…}")` 的 `pq-`）、动态后缀。
struct Producers {
    tokens: HashSet<String>,
    prefixes: HashSet<String>,
    suffixes: HashSet<String>,
    split: regex::Regex,
    tail: regex::Regex,
    head: regex::Regex,
}

impl Producers {
    fn new() -> Self {
        Producers {
            tokens: HashSet::new(),
            prefixes: HashSet::new(),
            suffixes: HashSet::new(),
            split: js_re(r#"[\s"'`,;:()\[\]{}<>=]+"#),
            tail: js_re("([A-Za-z0-9_-]+)$"),
            head: js_re("^([A-Za-z0-9_-]+)"),
        }
    }

    /// 按 `[\s"'`,;:()[\]{}<>=]+` 切词，每词去掉一个前导 `.`。
    fn add(&mut self, s: &str) {
        for t in self.split.split(s) {
            if !t.is_empty() {
                self.tokens
                    .insert(t.strip_prefix('.').unwrap_or(t).to_string());
            }
        }
    }

    /// 带占位符的字符串：静态段照收，占位符前的尾词记前缀、之后的首词记后缀（长度 ≥2）。
    fn add_template(&mut self, parts: &[&str]) {
        for (i, p) in parts.iter().enumerate() {
            self.add(p);
            let tail = self.tail.captures(p).map(|c| c[1].to_string());
            if let Some(t) = tail.filter(|t| i + 1 < parts.len() && t.chars().count() >= 2) {
                self.prefixes.insert(t);
            }
            let head = self.head.captures(p).map(|c| c[1].to_string());
            if let Some(h) = head.filter(|h| i > 0 && h.chars().count() >= 2) {
                self.suffixes.insert(h);
            }
        }
    }

    fn produces(&self, name: &str) -> bool {
        self.tokens.contains(name)
            || self
                .prefixes
                .iter()
                .any(|p| name.starts_with(p.as_str()) && name.len() > p.len())
            || self
                .suffixes
                .iter()
                .any(|s| name.ends_with(s.as_str()) && name.len() > s.len())
    }
}

/// 批 5 之后渲染层的 class 来源（见模块头「改锚」）。
fn class_producers() -> Producers {
    let mut p = Producers::new();
    let attr = js_re(r#"\s[a-zA-Z-]+="([^"]*)""#);
    for rel in ["crates/hm-ui/index.html", "crates/hm-ui/overlay.html"] {
        for c in attr.captures_iter(&read_raw(rel)) {
            p.add(&c[1]);
        }
    }
    for c in js_re("'([^'\n]*)'|\"([^\"\n]*)\"|`([^`]*)`")
        .captures_iter(&read_raw("crates/hm-ui/boot.js"))
    {
        let s = c
            .get(1)
            .or_else(|| c.get(2))
            .or_else(|| c.get(3))
            .map_or("", |m| m.as_str());
        p.add(s);
    }
    let host_class = js_re(r#"class=\\?"([^"\\]*)"#);
    for path in files_with_ext("crates/hm-app/src", "rs") {
        let src = read_text(&path).unwrap_or_else(|err| panic!("{}：{err}", path.display()));
        for c in host_class.captures_iter(&src) {
            p.add(&c[1]);
        }
    }
    // 宿主设置行表：依赖规则 id（`dep-*`）即设置行类名，hm-ui `pages/settings/rows.rs` 的 `row_class` 原样拼进 class
    for s in rust_lex(&read_raw("crates/hm-domain/src/settings_ui_schema.rs")).strings {
        p.add(&s);
    }
    // hm-ui：字符串字面量照 TS 的口径全收；`format!` 的 `{…}` 占位符当模板插值，切出动态前后缀
    let ui_files = files_with_ext("crates/hm-ui/src", "rs");
    assert!(
        ui_files.len() > 50,
        "hm-ui 只扫到 {} 个 .rs，扫描不作数",
        ui_files.len()
    );
    let toggle = js_re(r"\bclass:([A-Za-z_][A-Za-z0-9_-]*)");
    let escaped_braces = js_re(r"\{\{|\}\}");
    let placeholder = js_re(r"\{[^{}]*\}");
    for path in ui_files {
        let src = read_text(&path).unwrap_or_else(|err| panic!("{}：{err}", path.display()));
        for c in toggle.captures_iter(&src) {
            p.tokens.insert(c[1].to_string());
        }
        for s in rust_lex(&src).strings {
            let s = escaped_braces.replace_all(&s, " ");
            let parts: Vec<&str> = placeholder.split(&s).collect();
            p.add_template(&parts);
        }
    }
    p
}

/// CSS 去注释但保留每个字符的位置与换行（报错行号不漂）。
fn blank_comments(css: &str) -> String {
    js_re(r"/\*[\s\S]*?\*/")
        .replace_all(css, |c: &Captures| {
            c[0].chars()
                .map(|ch| if ch == '\n' { '\n' } else { ' ' })
                .collect::<String>()
        })
        .into_owned()
}

/// tokens「D1-15：五份 CSS 的每个类选择器都有 DOM 来源（死样式清零；悬浮层待交接项单列）」
#[test]
fn d1_15_every_class_selector_has_a_dom_source() {
    let producers = class_producers();
    assert!(
        producers.tokens.len() > 1500,
        "只收集到 {} 个候选 class，扫描不作数",
        producers.tokens.len()
    );
    let head = js_re(r"([^{}]+)\{");
    let at_rule = js_re(r"^\s*@");
    let class = js_re(r"\.(-?[_a-zA-Z][_a-zA-Z0-9-]*)");
    let mut dead: BTreeMap<String, String> = BTreeMap::new();
    let mut classes = 0;
    for rel in CSS_FILES {
        let css = blank_comments(&read(rel));
        for m in head.captures_iter(&css) {
            let sel = m.get(1).expect("选择器");
            if at_rule.is_match(sel.as_str()) {
                continue;
            }
            for cm in class.captures_iter(sel.as_str()) {
                let name = &cm[1];
                classes += 1;
                if producers.produces(name) || dead.contains_key(name) {
                    continue;
                }
                let offset = sel.start() + cm.get(0).expect("类选择器").start();
                let line = css[..offset].matches('\n').count() + 1;
                dead.insert(name.to_string(), format!("{rel}:{line}"));
            }
        }
    }
    assert!(classes > 1500, "只扫到 {classes} 处类选择器，扫描不作数");
    let unexpected: Vec<String> = dead
        .iter()
        .filter(|(n, _)| !PENDING_DEAD.contains(&n.as_str()))
        .map(|(n, at)| format!(".{n}（{at}）"))
        .collect();
    assert!(
        unexpected.is_empty(),
        "这些选择器全仓零来源：{unexpected:?}"
    );
    let resolved: Vec<&str> = PENDING_DEAD
        .into_iter()
        .filter(|n| !dead.contains_key(*n))
        .collect();
    assert!(
        resolved.is_empty(),
        "交接表里这些已经有来源 / 已删，请从 PENDING_DEAD 移除：{resolved:?}"
    );
}

/// 规则体按选择器拆开（@media 内的规则不参与：那是有意的条件覆盖）：选择器 → { 属性 → 值 }。
fn top_level_rules(rel: &str) -> BTreeMap<String, BTreeMap<String, String>> {
    let css = strip_block_comments(&read(rel), "");
    let bytes = css.as_bytes();
    let ws = js_re(r"\s+");
    let mut out: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    let (mut depth, mut i, mut start) = (0usize, 0usize, 0usize);
    while i < bytes.len() {
        match bytes[i] {
            b'{' => {
                let head = css[start..i].trim();
                if depth == 0 && !head.starts_with('@') {
                    let close = super::index_of(&css, "}", i).unwrap_or(css.len());
                    let mut props = BTreeMap::new();
                    for d in css[i + 1..close].split(';') {
                        if let Some(k) = d.find(':').filter(|&k| k > 0) {
                            props.insert(d[..k].trim().to_string(), d[k + 1..].trim().to_string());
                        }
                    }
                    for s in head.split(',') {
                        let s = ws.replace_all(s.trim(), " ").into_owned();
                        let entry = out.entry(s).or_default();
                        for (k, v) in &props {
                            entry.insert(k.clone(), v.clone());
                        }
                    }
                    i = close + 1;
                    start = i;
                    continue;
                }
                depth += 1;
                start = i + 1;
            }
            b'}' => {
                depth = depth.saturating_sub(1);
                start = i + 1;
            }
            b';' if depth == 0 => start = i + 1,
            _ => {}
        }
        i += 1;
    }
    out
}

/// tokens「D1-15：同一选择器不在组件层与页面层各写一份同名属性（后者静默覆盖前者，改一处不生效）」
#[test]
fn d1_15_no_selector_property_split_between_layers() {
    let mut bad = Vec::new();
    let mut still_pending: HashSet<String> = HashSet::new();
    for (a, b, pending) in [
        (COMP_MAIN, MAIN, &[][..]),
        (COMP_OVERLAY, OVERLAY, &PENDING_DUP_OVERLAY[..]),
    ] {
        let rules_a = top_level_rules(a);
        let rules_b = top_level_rules(b);
        assert!(
            rules_a.len() > 80 && rules_b.len() > 80,
            "{a} / {b} 规则数异常，扫描不作数"
        );
        for (sel, props) in &rules_a {
            let Some(other) = rules_b.get(sel) else {
                continue;
            };
            let overlap: Vec<&str> = props
                .keys()
                .filter(|k| other.contains_key(*k))
                .map(String::as_str)
                .collect();
            if overlap.is_empty() {
                continue;
            }
            if pending.contains(&sel.as_str()) {
                still_pending.insert(sel.clone());
                continue;
            }
            bad.push(format!("{sel}：{}（{a} ↔ {b}）", overlap.join(", ")));
        }
    }
    assert!(bad.is_empty(), "冲突声明（各留一份）：{bad:?}");
    let resolved: Vec<&str> = PENDING_DUP_OVERLAY
        .into_iter()
        .filter(|s| !still_pending.contains(*s))
        .collect();
    assert!(
        resolved.is_empty(),
        "交接表里这些冲突已消除，请从 PENDING_DUP_OVERLAY 移除：{resolved:?}"
    );
}

/// tokens「D1-15：C 段退役的 13 个旧名在渲染层零残留（声明与 var() 引用都不许回来）」
#[test]
fn d1_15_retired_legacy_names_never_return() {
    let mut files: Vec<(String, String)> = CSS_FILES
        .into_iter()
        .map(|rel| (rel.to_string(), read_raw(rel)))
        .collect();
    files.extend(renderer_files());
    assert!(
        files.len() > 60,
        "扫描面只有 {} 个文件，扫描不作数",
        files.len()
    );
    let mut hits = Vec::new();
    for (rel, text) in &files {
        let text = strip_comments(text);
        for name in RETIRED_LEGACY {
            // JS `(?:var\(|^\s*)NAME(?![\w-])`（m 标志）：先行断言改成消耗一个非 [\w-] 字符或行尾
            let re = js_re(&format!(
                r"(?m)(?:var\(|^\s*){}(?:[^A-Za-z0-9_-]|$)",
                regex::escape(name)
            ));
            if re.is_match(&text) {
                hits.push(format!("{rel} {name}"));
            }
        }
    }
    assert!(hits.is_empty(), "旧名又回来了：{hits:?}");
}

/// tokens「D1-21：战绩行的键盘焦点环画在格子里（inset），不再落到会被横向滚动容器裁掉的 outline」
#[test]
fn d1_21_match_row_focus_ring_inset() {
    let css = strip_comments(&read(COMP_MAIN));
    // UI-17 摘掉 tr 的 role=button 之后，专给它的焦点规则已不命中任何行
    assert!(
        !css.contains("tr[role='button']"),
        "死选择器 tr[role=button] 还在"
    );
    let ring = body(&css, "tr.match-row:focus-visible > td {");
    assert!(js_re(r"box-shadow:[^;]*inset 0 2px 0 var\(--hm-accent\)").is_match(ring));
    assert!(js_re(r"inset 0 -2px 0 var\(--hm-accent\)").is_match(ring));
    for edge in ["first-child", "last-child"] {
        assert!(
            css.contains(&format!("tr.match-row:focus-visible > td:{edge} {{")),
            "首尾格要补左右边（{edge}）"
        );
    }
    assert!(
        js_re(r"outline:\s*none").is_match(body(&css, "tr.match-row:focus-visible {")),
        "行本身的 outline 要关掉，否则两层框"
    );
}

/// tokens「D2-05：舞台容器把文字 / 语义色重映射到 --hm-stage-*，A 段有深色默认值、B 段不覆盖」
#[test]
fn d2_05_stage_remaps_to_stage_tokens() {
    let tokens = read(TOKENS);
    let (dark, light) = ab_blocks(&tokens);
    let mut remapped: Vec<String> = ["text", "text-2", "text-3", "line"]
        .into_iter()
        .map(String::from)
        .collect();
    for s in ["ok", "warn", "err", "sample", "unknown"] {
        remapped.extend([s.to_string(), format!("{s}-text"), format!("{s}-line")]);
    }
    for key in &remapped {
        assert!(
            dark.contains(&format!("--hm-stage-{key}:")),
            "A 段缺 --hm-stage-{key}"
        );
        assert!(
            !light.contains(&format!("--hm-stage-{key}:")),
            "B 段不得覆盖 --hm-stage-{key}（舞台恒深）"
        );
    }
    // 舞台的默认文字是深色版：浅字
    assert_eq!(token_hex(dark, "--hm-stage-text", "A 段"), "#f2f2f4");
    let css = read(OVERLAY);
    let stage = body(&css, ".arena-draft-stage,\n.mulligan-stage {");
    for key in &remapped {
        assert!(
            stage.contains(&format!("--hm-{key}: var(--hm-stage-{key});")),
            "舞台容器没把 --hm-{key} 换成 --hm-stage-{key}"
        );
    }
    // 重映射块不能抢在主规则前面：renderShellFixes 按首个 `.mulligan-stage {` 锁主规则体
    let main_rule = css.find(".mulligan-stage {");
    let remap = css.find(".arena-draft-stage,\n.mulligan-stage {");
    assert!(
        matches!((main_rule, remap), (Some(a), Some(b)) if a < b),
        "舞台重映射块抢在主规则前面"
    );
    // 拖柄与舞台格同一块深底（浅色皮肤下不再是白圆片压浅字）
    for sel in [
        ".arena-draft-stage .arena-draft-handle {",
        ".mulligan-stage .mulligan-handle {",
    ] {
        assert!(
            js_re(r"background: var\(--hm-stage-bg\)").is_match(body(&css, sel)),
            "{sel} 不是舞台深底"
        );
    }
}
