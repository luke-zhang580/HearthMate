//! 悬浮层的 CSS / 文案源码锁：落位、教练行 / 推荐胶囊 / 环境区卡名、两条文案、压暗行对比度反证的字面锁一半。依赖
//! 层叠求值的断言不在这里，归台账 D2 类；锁定态拖柄与拉伸把手、独立面板窗拖动区、解锁态角标说明、告警行省略已改成
//! hm-browser cascade-smoke 的 `LAYOUT-OVL-LOCK` / `LAYOUT-OVL-SOLO` / `LAYOUT-OVL-PANEL` 在真页面里量。

//! 已迁出的布局断言见 hm-browser 的 LAYOUT-PAGES 与 LAYOUT-OVL-{BG,TEXT,SKIN,ARENA}。

use serde_json::{Map, Value};

use super::{
    index_of, locale, must, must_not, read, read_raw, strip_block_comments, text, COMP_OVERLAY,
    OVERLAY, TOKENS,
};
use crate::util::js_re;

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
