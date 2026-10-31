//! 悬浮层模块级用例里的 CSS / 文案源码锁（r15 规约 §2.4 C 类）：`overlayPlacement`（G32–G35）、`overlayR5Units`
//! （G36–G39）、`overlayR7Units` 的文案两条与 IR2-F-10 / F-23 的非层叠一半、`overlayDimRowsContrast` 反证用例的
//! 字面锁一半。依赖层叠求值（`fixtures/cssCascade` 的 `usedValue` / `winning`）的断言不在这里，交 D2。
//!
//! 改锚：三枚拖柄表 `OVERLAY_DRAG_HANDLE_SELS`（TS `shared/overlay/geometry.ts`）→ hm-ui
//! `crates/hm-ui/src/overlay/geometry.rs` 的同名常量（同一张表，命中矩形与锁定态隐藏规则两侧共用）；
//! `overlay.html` 静态标题行 → hm-ui 三个标题行组件。

use serde_json::{Map, Value};

use super::{
    index_of, locale, must, must_not, read, read_raw, rust_str_list, strip_block_comments, text,
    without_at_blocks, COMP_OVERLAY, OVERLAY, TOKENS,
};
use crate::util::js_re;

/// overlayPlacement 的 `ruleBody`：从行首精确匹配 `\n<选择器> {`（免得命中 `.a .b {` 里的 `.b {`），返回从那里到
/// 其后第一个 `}` 之前的文本（含选择器本身）。
fn rule_at_line<'a>(css: &'a str, selector_line: &str) -> &'a str {
    let at = css
        .find(&format!("\n{selector_line} {{"))
        .unwrap_or_else(|| panic!("样式里找不到 {selector_line}"));
    let end = index_of(css, "}", at).unwrap_or(css.len());
    &css[at..end]
}

/// overlayR5Units 的 `ruleBody`：先去注释，按首次出现取规则体（选择器须写全）。
fn rule_body_nc(css: &str, head: &str) -> String {
    let src = strip_block_comments(css, "");
    let at = src
        .find(head)
        .unwrap_or_else(|| panic!("样式里没有 {head}"));
    let open = index_of(&src, "{", at).expect("规则体起点");
    let close = index_of(&src, "}", open).unwrap_or(src.len());
    src[open + 1..close].to_string()
}

/// 两份 locale（zh-CN, en-US）。
fn locales() -> (Map<String, Value>, Map<String, Value>) {
    (locale("zh-CN"), locale("en-US"))
}

/* ───────────────────────── overlayPlacement ───────────────────────── */

/// overlayPlacement「D-8：锁定态三枚拖柄淡出且不接指针、拉伸把手收起；Alt 临时交互给面板描边」（G32）
#[test]
fn d_8_locked_drag_handles_fade_and_grip_hides() {
    let css = read_raw(OVERLAY);
    let hidden = rule_at_line(
        &css,
        "html[data-locked='true'] .arena-draft-stage .arena-draft-handle,\nhtml[data-locked='true'] .mulligan-stage .mulligan-handle,\nhtml[data-locked='true'] .ohm-stage .ohm-handle",
    );
    must(hidden, "opacity: 0;", "锁定态拖柄要淡出");
    must(hidden, "pointer-events: none;", "锁定态拖柄不接指针");
    // 每一枚拖柄都要有对应的锁定态隐藏规则（与命中矩形那一侧同一张表：hm-ui geometry.rs）
    let handles = rust_str_list(
        &read("crates/hm-ui/src/overlay/geometry.rs"),
        "OVERLAY_DRAG_HANDLE_SELS:",
        "三枚拖柄表",
    );
    assert_eq!(handles.len(), 3, "拖柄表不再是三枚：{handles:?}");
    for h in &handles {
        assert!(hidden.contains(&format!(" {h}")), "缺 {h} 的锁定态隐藏规则");
    }
    must(
        rule_at_line(&css, "html[data-locked='true'] .panel > .resize-grip"),
        "display: none;",
        "锁定态拉伸把手要收起",
    );
    must(
        rule_at_line(&css, "html[data-peek='true'] .panel:not(.streamer-mask)"),
        r"outline: 1px solid var\(--hm-accent-line\);",
        "Alt 临时交互要给面板描边",
    );
}

/// UI-06：面板高度按缩放前坐标写；奥秘候选独立按视口、字号与用户倍率缩放一次。
#[test]
fn ui_06_panel_max_height_and_secret_font_scale() {
    let css = read_raw(OVERLAY);
    must(
        rule_at_line(&css, ".panel"),
        r"max-height: calc\(82vh / var\(--overlay-scale, 1\)\);",
        ".panel 高度上限要按缩放前坐标写",
    );
    let secrets = rule_at_line(&css, ".secret-cands");
    must(
        secrets,
        r"--hm-type-scale: calc\(var\(--hm-viewport-scale\) \* var\(--overlay-font-scale, 1\) \* var\(--overlay-user-scale, 1\)\);",
        "独立奥秘候选保留视口、字号与用户倍率",
    );
    must(
        secrets,
        r"--fs: calc\(var\(--hm-fs-14\) \* var\(--hm-type-scale\)\);",
        "字号使用统一阶梯",
    );
    must_not(
        secrets,
        r"--fs:[^;]*var\(--overlay-scale",
        "奥秘候选字号不得再乘自动基准",
    );
}

/// overlayPlacement「IR-F-02：独立面板窗整窗兜底可拖——面板被藏（非本模式 / 数据未到）时也不是拖不动的空白窗」（G34）
#[test]
fn ir_f_02_solo_window_drag_region_fallback() {
    let css = read_raw(OVERLAY);
    // 窗口无边框：页面里没有拖动区就拖不走、关不掉。整窗打底 drag，面板本体挖回 no-drag，
    // 标题栏再设 drag——面板在时只有标题栏能拖（行为不变），面板被藏时整窗可拖
    for (sel, value) in [
        ("body.solo-panel", "drag"),
        ("body.solo-panel .panel", "no-drag"),
        ("body.solo-panel .panel-header", "drag"),
        // 面板外的可交互层（卡牌大图里的生成池搜索框）也要挖回 no-drag，不然点进去就成了拖窗口
        ("body.solo-panel #card-pop", "no-drag"),
    ] {
        must(
            rule_at_line(&css, sel),
            &format!("-webkit-app-region: {value};"),
            sel,
        );
    }
}

/// overlayPlacement「IR-F-03：独立面板窗的设置提示与实际行为一致（按模式分窗、全屏层保留贴屏部件）」（G35）
#[test]
fn ir_f_03_extra_windows_hint_matches_behavior() {
    let (zh, en) = locales();
    let zh_hint = text(&zh, "settings.extraWindowsHint");
    let en_hint = text(&en, "settings.extraWindowsHint");
    // 旧文案两处都不成立：并不是「两个」窗口，全屏悬浮层也不会隐藏
    must_not(zh_hint, "两个独立窗口|原全屏悬浮层会隐藏", zh_hint);
    must_not(en_hint, "(?i)overlay is hidden", en_hint);
    // 新文案要说清：按模式出哪几扇窗、游戏画面上留下什么
    for word in ["战棋", "竞技场", "留牌"] {
        must(zh_hint, word, zh_hint);
    }
    must(en_hint, "Battlegrounds", en_hint);
    must(en_hint, "(?i)mulligan", en_hint);
}

/* ───────────────────────── overlayR5Units ───────────────────────── */

/// overlayR5Units「IR-F-12：告警行正文不再按 12 个 UTF-16 单元硬截，截断交给 CSS 按宽度省略」的样式一半（G36）。
/// 前一半（`renderAlertLine` 不截字）是 TS 渲染逻辑，不在本族。
#[test]
fn ir_f_12_alert_line_ellipsis_by_css() {
    // 宽度截断的前提：行 nowrap + overflow:hidden，正文可收缩（min-width:0）且带省略号
    let css = read_raw(COMP_OVERLAY);
    let line = rule_body_nc(&css, ".alert-line {");
    must(&line, "white-space: nowrap;", ".alert-line 要 nowrap");
    must(&line, "overflow: hidden;", ".alert-line 要裁切");
    let txt = rule_body_nc(&css, ".alert-line .txt {");
    must(&txt, "text-overflow: ellipsis;", ".txt 要省略号");
    must(&txt, "overflow: hidden;", ".txt 要裁切");
    must(
        &txt,
        "min-width: 0;",
        ".txt 缺 min-width:0：flex 子项不收缩，省略号出不来",
    );
}

/// overlayR5Units「IR-F-19：教练行 / 设置提示按实际把手写「右下角」，锁定提示写全三条解锁路径（含锁定热键）」（G37）
#[test]
fn ir_f_19_grip_is_bottom_right_and_unlock_paths_listed() {
    // 实现只有右下角 16px 把手（.resize-grip），没有「拖右缘 / 下缘」的边
    let grip = rule_body_nc(&read_raw(COMP_OVERLAY), ".resize-grip {");
    must(&grip, "right: 0;", ".resize-grip 贴右");
    must(&grip, "bottom: 0;", ".resize-grip 贴底");
    must(&grip, "cursor: nwse-resize;", ".resize-grip 光标");
    let (zh, en) = locales();
    for key in ["waiting.coach1", "settings.hint2"] {
        let (z, e) = (text(&zh, key), text(&en, key));
        must_not(z, "右缘|下缘|边缘", &format!("zh {key} 仍说拖边缘：{z}"));
        must(z, "右下角", &format!("zh {key} 没说右下角把手：{z}"));
        must_not(
            e,
            r"(?i)\bedge\b",
            &format!("en {key} still says edge: {e}"),
        );
        must(
            e,
            "(?i)bottom-right",
            &format!("en {key} lacks the bottom-right grip: {e}"),
        );
    }
    // 锁定后的解锁路径：托盘菜单 / 主窗 / 「锁定 / 解锁鼠标穿透」热键（此前漏了热键）
    let zh_lock = text(&zh, "settings.hotkeyLock");
    let en_lock = text(&en, "settings.hotkeyLock");
    assert!(
        !zh_lock.is_empty() && !en_lock.is_empty(),
        "缺 settings.hotkeyLock"
    );
    for key in ["tools.lockHint", "tools.lockedToast"] {
        let (z, e) = (text(&zh, key), text(&en, key));
        assert!(z.contains("托盘菜单") && z.contains("主窗"), "zh {key}");
        assert!(z.contains(zh_lock), "zh {key} 漏了锁定热键：{z}");
        must(e, "(?i)tray menu", key);
        must(e, "(?i)main window", key);
        assert!(e.contains(en_lock), "en {key} lacks the lock hotkey");
        // 整层显隐热键（Alt+H）不是锁定键：不得写成「按热键解锁」（F2-02，overlayEntryDom 同锁）
        must_not(z, r"Alt\+H|热键解锁", key);
    }
}

/// overlayR5Units「IR-F-14：竞技场「推荐」胶囊只在一处定义，高度随 vh 字号走（不再钉 18px，4K 下字高溢出底色）」（G38）
#[test]
fn ir_f_14_arena_badge_single_rule_sized_by_vh() {
    // 只看常规层：@media（forced-colors 兜底）里的同名选择器是有意的条件覆盖
    let top_level = |rel: &str| without_at_blocks(&strip_block_comments(&read_raw(rel), ""));
    let comp = top_level(COMP_OVERLAY);
    let ovl = top_level(OVERLAY);
    let heads = |css: &str| {
        js_re(r"(^|[},]\s*)\.arena-draft-card-badge\s*[,{]")
            .find_iter(css)
            .count()
    };
    assert_eq!(
        heads(&comp),
        0,
        "components-overlay.css 仍有一份 .arena-draft-card-badge（与 overlay.css 冲突）"
    );
    assert_eq!(
        heads(&ovl),
        1,
        "overlay.css 应恰有一条 .arena-draft-card-badge 主规则"
    );
    let badge = rule_body_nc(&ovl, ".arena-draft-card-badge {");
    must_not(
        &badge,
        r"(^|;)\s*height:",
        "胶囊仍钉死高度（px 高度压不住 vh 字号）",
    );
    must(
        &badge,
        r"font-size: max\(var\(--hm-fs-12\), calc\(var\(--hm-fs-12\) \* var\(--hm-type-scale\)\)\);",
        "胶囊保留原型的 12px 下限，并随大视口与字号设置放大",
    );
    must(
        &badge,
        r"padding: max\(3px, 0\.278vh\) max\(12px, 1\.111vh\);",
        "胶囊保留原型的 3px / 12px 内距下限，并随 vh 放大",
    );
    // 置格顶中央（§6.12「推荐」ok 胶囊置格顶中央 -0.8vh）：定位属性一并落在这一条里
    must(&badge, "position: absolute;", "胶囊绝对定位");
    must(&badge, r"top: -0\.8vh;", "胶囊置格顶");
    // overlay.css 头注释不再说骨架在 tokens.css（实际在 components-overlay.css）
    must_not(
        &read_raw(OVERLAY),
        r"骨架（宽高、玻璃底[^）]*）\s*\n\s*全在 tokens\.css",
        "overlay.css 头注释仍说骨架在 tokens.css",
    );
}

/// overlayR5Units「IR-F-10 收口：环境区单列之后卡名 chip 上限为整行宽，不再按 120px 把英文卡名截成省略号」（G39）
#[test]
fn ir_f_10_trinket_chip_max_width_full_row() {
    let css = read_raw(OVERLAY);
    let chip = rule_body_nc(&css, ".bg-env-trinket {");
    must(&chip, "max-width: 100%;", "卡名 chip 仍有固定像素上限");
    must_not(&chip, r"max-width: \d+px;", "卡名 chip 仍有固定像素上限");
    // 单列前提（PD 的 IR-F-10 修复）仍在：环境区是纵向 flex，不是两行按列增长的网格
    let env = rule_body_nc(&css, ".bg-env {");
    must(&env, "flex-direction: column;", "环境区应单列");
    must_not(&env, "grid-auto-flow: column", "环境区仍按列增长");
}

/* ───────────────────────── overlayR7Units ───────────────────────── */

/// overlayR7Units「IR2-F-10 / F-23：解锁态工具条 / 拉伸把手常显、回合计时图标用正文色；解锁态有开锁角标、锁定态有锁标」
/// 的非层叠一半：三块面板标题行都有带说明文案键的开锁角标，说明文案两种语言都在。常显 / 色值 / 两态 display
/// 的层叠求值交 D2。
#[test]
fn ir2_f_10_f_23_title_rows_have_unlock_badge_with_tip() {
    for (file, id) in [
        ("crates/hm-ui/src/overlay/deck/header.rs", "deck-title"),
        ("crates/hm-ui/src/overlay/opp/header.rs", "opp-title"),
        ("crates/hm-ui/src/overlay/bg/mod.rs", "bg-title"),
    ] {
        let src = read(file);
        let at = src
            .find(&format!("id=\"{id}\""))
            .unwrap_or_else(|| panic!("{file} 找不到 #{id}"));
        let unlock = index_of(&src, "class=\"unlock-badge\"", at)
            .unwrap_or_else(|| panic!("{id}：标题行没有 .unlock-badge"));
        let tag_end = index_of(&src, ">", unlock).unwrap_or(src.len());
        assert!(
            src[unlock..tag_end].contains("data-i18n-tip=\"overlay.unlockedTip\""),
            "{id}：开锁角标没挂 overlay.unlockedTip 说明"
        );
    }
    let (zh, en) = locales();
    assert!(
        !text(&zh, "overlay.unlockedTip").is_empty()
            && !text(&en, "overlay.unlockedTip").is_empty(),
        "overlay.unlockedTip 缺语言"
    );
}

/// overlayR7Units「IR2-F-21：战棋今日一行英文数量不再贴在「Top 4」后（「Top 4 2」读成「前 42」）」
#[test]
fn ir2_f_21_bg_today_counts_prefixed_with_times() {
    let en = locale("en-US");
    for key in [
        "session.bgTop1",
        "session.bgTop4",
        "session.duoTop1",
        "session.duoTop2",
    ] {
        let v = text(&en, key);
        must(v, r"×\{n\}", &format!("{key} 数量前缺 ×：{v}"));
    }
    must_not(
        text(&en, "session.bgTop4"),
        r"Top 4 \{n\}",
        "session.bgTop4 仍把数量贴在 Top 4 后",
    );
}

/// overlayR7Units「IR2-F-17 / F-13 文案：入组样本少与收起两种语言都在」
#[test]
fn ir2_f_17_f_13_low_deck_sample_and_collapse_copy() {
    let (zh, en) = locales();
    for key in [
        "arena.lowDeckSample",
        "arena.offerLowDeckSampleTip",
        "overlay.countersCollapse",
    ] {
        assert!(
            !text(&zh, key).is_empty() && !text(&en, key).is_empty(),
            "缺文案 {key}"
        );
    }
    // 「入组样本少」与胜率格的「样本 N」不是一个口径：说明里两个都点名
    assert!(text(&zh, "arena.offerLowDeckSampleTip").contains("样本"));
}

/* ───────────────────────── overlayDimRowsContrast ───────────────────────── */

/// overlayDimRowsContrast「IR2-F-08 / F-09：反证——修前的整行 .5 / .32 与无底场均在同一套合成口径下确实 <3:1
/// （算术锁不是空转）」的字面锁一半：合成模型的两个前提（名牌区 shade .96、英雄行遮罩右端的不透明度）。
/// 反证算术本身要层叠取已用尽行 / 场均的字色与底片，交 D2。
#[test]
fn ir2_f_08_f_09_counter_proof_premises() {
    // 合成模型的前提：名牌区 shade 恒 .96（改了这里要同步改 D2 合成口径的 PLATE）
    must(
        &read(TOKENS),
        r"rgba\(var\(--hm-row-rgb\) / 0\.96\) 100%",
        "名牌区 shade 不再是 .96",
    );
    let overlay = read(OVERLAY);
    let hero_shade =
        js_re(r"\.bg-hero-row \.shade \{[^}]*rgba\(var\(--hm-shade-rgb\) / (0?\.[0-9]+)\)\s*\)")
            .captures(&overlay)
            .map(|c| c[1].to_string())
            .expect("取不到英雄行遮罩右端的不透明度");
    assert!(
        hero_shade.parse::<f64>().is_ok(),
        "英雄行遮罩右端的不透明度不是数：{hero_shade}"
    );
}
