//! 渲染层 / 悬浮层样式 / 窗口壳修复的回归锁（CSS / 文案那一半）。
//!
//! 读 `crates/hm-ui/static/styles/*.css` / `locales/*.json`；渲染层前提读 hm-ui，契约前提读 Rust 契约真源。纯函数一半
//! （几何、柱高、协同键）有 hm-ui / 宿主原生用例，不在这里。独立面板窗去框与拖动区、搜索框皮肤、面板标题收缩、手牌标记
//! 胶囊与舞台、留牌舞台、奥秘浮窗穿透已改成 hm-browser cascade-smoke 的 `LAYOUT-OVL-SOLO` / `LAYOUT-PAGES` /
//! `LAYOUT-OVL-PANEL` / `LAYOUT-OVL-STAGE` 在真页面里量。

//! 已迁出的布局断言见 hm-browser 的 LAYOUT-PAGES 与 LAYOUT-OVL-{BG,TEXT,SKIN,ARENA}。

use super::{locale, must, must_not, read, read_raw, slice_to, text, MAIN};
use crate::util::js_re;

/// 组卡器标准过滤过期提示的文案。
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

/// 组卡器搜索结果行没有卡图贴底，卡名不得沿用 tokens.css 的「压卡图白字」色阶。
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

/// deck.source==='none' 不再显示成「自动检测」（P3）。契约一半读真源 `crates/hm-contract/src/types/deck.rs` 的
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
    let types = read("crates/hm-contract/src/types/deck.rs");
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
