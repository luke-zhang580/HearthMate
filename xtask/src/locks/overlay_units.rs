//! 悬浮层的 CSS / 文案源码锁：落位、教练行 / 推荐胶囊 / 环境区卡名、两条文案、压暗行对比度反证的字面锁一半。依赖
//! 层叠求值的断言不在这里，归台账 D2 类；锁定态拖柄与拉伸把手、独立面板窗拖动区、解锁态角标说明、告警行省略已改成
//! hm-browser cascade-smoke 的 `LAYOUT-OVL-LOCK` / `LAYOUT-OVL-SOLO` / `LAYOUT-OVL-PANEL` 在真页面里量。

use serde_json::{Map, Value};

use super::{
    index_of, locale, must, must_not, read, read_raw, strip_block_comments, text,
    without_at_blocks, COMP_OVERLAY, OVERLAY, TOKENS,
};
use crate::util::js_re;

/// 按行首取规则体：从行首精确匹配 `\n<选择器> {`（免得命中 `.a .b {` 里的 `.b {`），返回从那里到
/// 其后第一个 `}` 之前的文本（含选择器本身）。
fn rule_at_line<'a>(css: &'a str, selector_line: &str) -> &'a str {
    let at = css
        .find(&format!("\n{selector_line} {{"))
        .unwrap_or_else(|| panic!("样式里找不到 {selector_line}"));
    let end = index_of(css, "}", at).unwrap_or(css.len());
    &css[at..end]
}

/// 先去注释，按首次出现取规则体（选择器须写全）。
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

/* ───────────────────────── 落位与锁定态 ───────────────────────── */

/// 面板高度按缩放前坐标写；奥秘候选独立按视口、字号与用户倍率缩放一次（UI-06）。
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

/// 独立面板窗的设置提示与实际行为一致（按模式分窗、全屏层保留贴屏部件；IR-F-03，G35）。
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

/* ───────────────────────── 告警行、教练行与推荐胶囊 ───────────────────────── */

/// 教练行 / 设置提示按实际把手写「右下角」，锁定提示写全三条解锁路径（含锁定热键；IR-F-19，G37）。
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
        // 整层显隐热键（Alt+H）不是锁定键：不得写成「按热键解锁」（F2-02）
        must_not(z, r"Alt\+H|热键解锁", key);
    }
}

/// 竞技场「推荐」胶囊只在一处定义，高度随 vh 字号走（不再钉 18px，4K 下字高溢出底色；IR-F-14，G38）。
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
    // 置格顶中央（「推荐」ok 胶囊置格顶中央 -0.8vh）：定位属性一并落在这一条里
    must(&badge, "position: absolute;", "胶囊绝对定位");
    must(&badge, r"top: -0\.8vh;", "胶囊置格顶");
}

/// 环境区单列之后卡名 chip 上限为整行宽，不再按 120px 把英文卡名截成省略号（IR-F-10 收口，G39）。
#[test]
fn ir_f_10_trinket_chip_max_width_full_row() {
    let css = read_raw(OVERLAY);
    let chip = rule_body_nc(&css, ".bg-env-trinket {");
    must(&chip, "max-width: 100%;", "卡名 chip 仍有固定像素上限");
    must_not(&chip, r"max-width: \d+px;", "卡名 chip 仍有固定像素上限");
    // 单列前提（IR-F-10 的修复）仍在：环境区是纵向 flex，不是两行按列增长的网格
    let env = rule_body_nc(&css, ".bg-env {");
    must(&env, "flex-direction: column;", "环境区应单列");
    must_not(&env, "grid-auto-flow: column", "环境区仍按列增长");
}

/* ───────────────────────── 解锁态角标与文案 ───────────────────────── */

/// 战棋今日一行英文数量不再贴在「Top 4」后（「Top 4 2」读成「前 42」；IR2-F-21）。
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

/// 收起的文案两种语言都在（IR2-F-17 / F-13）。
#[test]
fn ir2_f_17_f_13_low_deck_sample_and_collapse_copy() {
    let (zh, en) = locales();
    let key = "overlay.countersCollapse";
    assert!(
        !text(&zh, key).is_empty() && !text(&en, key).is_empty(),
        "缺文案 {key}"
    );
}

/* ───────────────────────── 压暗行对比度 ───────────────────────── */

/// 反证：修前的整行 .5 / .32 与无底场均在同一套合成口径下确实 <3:1（算术锁不是空转；IR2-F-08 / F-09）。这里锁
/// 字面的一半：合成模型的两个前提（名牌区 shade .96、英雄行遮罩右端的不透明度）。反证算术本身要层叠取已用尽行 /
/// 场均的字色与底片，归台账 D2 类。
#[test]
fn ir2_f_08_f_09_counter_proof_premises() {
    // 合成模型的前提：名牌区 shade 恒 .96（改了这里要同步改台账 D2 类合成口径的 PLATE）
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
