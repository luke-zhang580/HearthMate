//! 契约往返夹具 `fixtures/appstate.sample.json` 的类型化构造。
//!
//! [`app_state`] 用 hm-contract 的契约类型写出一整帧「每个可选字段都有值」的饱和样本，[`render`] 经 serde 把它写成
//! 夹具文本。`contract_roundtrip` 逐字节比对夹具与 [`render`] 的输出，`HM_CONTRACT_FIXTURE_BLESS=1` 时按它重写夹具，
//! `cargo xtask gen-contract-fixture` 转调的就是这一步。改了契约就改这里的样本，再重写夹具。
//!
//! 结构体一律逐字段写全，不用 `..Default::default()`：契约加了字段而样本没给值，这里就编不过。只有两处例外：
//! `settings` 是出厂值加上像素位置的 `anchor`；[`ui_text`] 里嵌套的三层文案各只带一个字段。

mod arena;
mod bg;
mod counters;
mod game;
mod host;
mod overlay;
mod skin;
mod status;

use hm_contract::presentation::{UiText, UiTextFormat};
use hm_contract::types::{
    AppSettings, AppState, Lang, OverlayAnchor, OverlayAnchorEdge, OverlayPixelPos,
};
use indexmap::IndexMap;
use serde_json::Value;

/// 饱和样本整帧：可空的顶层字段也都给值。
pub fn app_state() -> AppState {
    AppState {
        seq: 17,
        arena_revision: 3,
        matches_revision: 42,
        deck_lib_revision: Some(3),
        lang: "zh-CN".into(),
        i18n: map([
            ("status.title", "状态".into()),
            ("deck.title", "我的卡组".into()),
        ]),
        settings: settings(),
        hs: host::hs(),
        cards_db: host::cards_db(),
        deck: Some(game::deck()),
        opp: game::opp(),
        game: game::game(),
        secrets: Some(game::secrets()),
        grave: Some(game::grave()),
        board: Some(game::board()),
        counters: Some(counters::counters()),
        effects: Some(game::effects()),
        discover: Some(game::discover()),
        session: Some(host::session()),
        bg: Some(bg::bg()),
        bg_pool: Some(bg::bg_pool()),
        meta_stats: Some(host::meta_stats()),
        meta_stats_sources: Some(host::meta_stats_sources()),
        meta_stats_sample: false,
        cloud: Some(host::cloud()),
        status: Some(status::status()),
        overlay: Some(overlay::overlay()),
        counter_badges: Some(counters::counter_badges()),
        skin: Some(skin::skin()),
        arena_draft: Some(arena::arena_draft()),
        opp_panel: Some(overlay::opp_panel()),
        deck_panel: Some(overlay::deck_panel()),
        bg_panel: Some(bg::bg_panel()),
    }
}

/// 夹具文本：[`app_state`] 经 serde 写成两格缩进的 JSON，末尾换行。
///
/// 两处沿用夹具一直以来的版式（JSON 里都不带语义），重写夹具时 diff 里只剩真正变了的值：整值的浮点写成整数
/// （`1` 而不是 `1.0`）；各层对象的键序取 `layout`（现有夹具）同一路径上那个对象的键序，它没有的键按声明序接在后面。
pub fn render(layout: Option<&Value>) -> String {
    let mut value = serde_json::to_value(app_state()).expect("AppState 序列化");
    integral_floats_as_integers(&mut value);
    follow_layout(&mut value, layout);
    serde_json::to_string_pretty(&value).expect("序列化") + "\n"
}

fn integral_floats_as_integers(value: &mut Value) {
    match value {
        Value::Number(n) => {
            if let Some(f) = n
                .as_f64()
                .filter(|f| n.is_f64() && f.fract() == 0.0 && f.abs() < 9_007_199_254_740_992.0)
            {
                *n = serde_json::Number::from(f as i64);
            }
        }
        Value::Array(items) => items.iter_mut().for_each(integral_floats_as_integers),
        Value::Object(map) => map.values_mut().for_each(integral_floats_as_integers),
        _ => {}
    }
}

fn follow_layout(value: &mut Value, layout: Option<&Value>) {
    match value {
        Value::Array(items) => {
            for (i, item) in items.iter_mut().enumerate() {
                follow_layout(item, layout.and_then(|l| l.get(i)));
            }
        }
        Value::Object(map) => {
            if let Some(Value::Object(prev)) = layout {
                let mut entries: Vec<(String, Value)> = std::mem::take(map).into_iter().collect();
                entries
                    .sort_by_key(|(k, _)| prev.keys().position(|p| p == k).unwrap_or(usize::MAX));
                *map = entries.into_iter().collect();
            }
            for (k, v) in map.iter_mut() {
                follow_layout(v, layout.and_then(|l| l.get(k)));
            }
        }
        _ => {}
    }
}

/// 出厂设置，外加像素位置的 `anchor`：出厂值没有它，样本补上以覆盖这条可选路径。`lang` 同出厂设置夹具取 en-US。
fn settings() -> AppSettings {
    let factory = AppSettings::default();
    let anchored = |pos: OverlayPixelPos| OverlayPixelPos {
        anchor: Some(OverlayAnchor {
            h: OverlayAnchorEdge::Right,
            x: 0.05,
            y: 0.125,
        }),
        ..pos
    };
    AppSettings {
        lang: Lang::EnUs,
        overlay_pos_deck: anchored(factory.overlay_pos_deck),
        overlay_pos_opp: anchored(factory.overlay_pos_opp),
        overlay_pos_bg: anchored(factory.overlay_pos_bg),
        overlay_pos_arena_deck: anchored(factory.overlay_pos_arena_deck),
        overlay_pos_arena: anchored(factory.overlay_pos_arena),
        overlay_pos_mulligan: anchored(factory.overlay_pos_mulligan),
        overlay_pos_opp_hand_markers: anchored(factory.overlay_pos_opp_hand_markers),
        overlay_pos_counters_hub: anchored(factory.overlay_pos_counters_hub),
        overlay_pos_secret_cands: anchored(factory.overlay_pos_secret_cands),
        overlay_pos_discover: anchored(factory.overlay_pos_discover),
        ..factory
    }
}

/// 饱和的界面文案：每个可选字段都有值，`vars` / `fallback` / `parts` 各嵌一层只带一个字段的文案；只换文案键。
fn ui_text(key: &str) -> UiText {
    UiText {
        key: Some(key.into()),
        vars: Some(map([(
            "n",
            UiText {
                num: Some(2.5),
                ..UiText::default()
            },
        )])),
        plural: Some(3),
        fallback: Some(Box::new(UiText {
            raw: Some("fallback".into()),
            ..UiText::default()
        })),
        raw: Some("raw".into()),
        parts: Some(vec![UiText {
            key: Some("misc.other".into()),
            ..UiText::default()
        }]),
        sep_key: Some("list.sep".into()),
        sep: Some(" · ".into()),
        format: Some(UiTextFormat::Clock),
        num: Some(1.5),
    }
}

/// 字符串键的保序映射。
fn map<V, const N: usize>(entries: [(&str, V); N]) -> IndexMap<String, V> {
    entries
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v))
        .collect()
}
