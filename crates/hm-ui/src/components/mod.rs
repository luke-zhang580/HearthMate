//! 公共卡牌部件（WASM 批 1，包 w1-cards；台账 `ir2/raw/C.md` §5.1 批 1 行）。
//!
//! 两个子模块：`card_row` 是 `src/renderer/src/shared/cardRow.ts` 的 `buildCardRow` 移植（卡组页 /
//! 竞技场页与悬浮层各面板共用）；`card_zoom` 是 O-07b 卡牌大图（`shared/cardPop.ts`：主窗 `#main-card-pop` 与
//! 悬浮层 `#card-pop` 两个宿主，定位、翻边、钉住、关联卡、衍生物、动态关联与生成池浏览器）。
//!
//! 两窗通用（WASM 批 4，w4-zoom）：本模块不依赖主窗的 `AppCtx`——取词经 [`use_tr`]（悬浮层壳
//! `provide_context(Tr)`，主窗退回 `AppCtx.tr`），卡牌大图的宿主环境经 `card_zoom::ZoomEnv` 注入。
//!
//! 本文件放两者共用的卡图地址口径（`src/shared/cardArt.ts` + `renderer/src/shared/dom.ts` 的卡图段 +
//! `src/shared/overlay/pop.ts` 的协议键格式化），全是纯函数，原生 `cargo test` 可跑；唯一碰 JS 的是
//! `art_origin`（读宿主注入的 `card-art` 协议根）。主窗页面（竞技场两行候选行 / 参考榜 `<img>` 回退链）也只用
//! 这里的 [`card_art_tile_css`] / [`card_art_tile_urls`]——卡图地址口径全 crate 只此一份（NEW-hmui-b1-14：此前
//! `pages::art` 另有一份白名单 / 编码 / 协议根探测）。

pub mod card_row;
pub mod card_zoom;

use std::cell::OnceCell;

use hm_contract::types::Lang;
use leptos::prelude::{expect_context, use_context};
use wasm_bindgen::{JsCast, JsValue};

use crate::i18n::Tr;

/// 两窗通用的取词句柄（WASM-BRIEF-w4 §4.5）：悬浮层壳在根组件 `provide_context(tr)`；主窗没有单独提供，
/// 退回 `AppCtx.tr`（同一个句柄，主窗行为不变）。两者都没有时按 `expect_context::<Tr>()` 报错。
pub(crate) fn use_tr() -> Tr {
    use_context::<Tr>()
        .or_else(|| use_context::<crate::app::AppCtx>().map(|app| app.tr))
        .unwrap_or_else(expect_context::<Tr>)
}

/// JS `String(n)`（W-7：浮点格式化走 `Number.prototype.toString`，不链 Rust 的 `f64` 格式化）。悬浮层的卡牌大图
/// （裁高的「还有 N 张」、卡图 `max-height`、meta 行数字）共用；只在 wasm 里有意义，原生单测不调它。
pub(crate) fn js_number_text(n: f64) -> String {
    js_sys::Number::from(n)
        .to_string_with_radix(10)
        .map(String::from)
        .unwrap_or_default()
}

/// 卡图协议名（Rust 宿主 `register_uri_scheme_protocol("card-art")`）。
const CARD_ART_SCHEME: &str = "card-art";

/// 未注入时的协议根（Linux / macOS 形态；无宿主的样例模式与单测都走它）。
const DEFAULT_ART_ORIGIN: &str = "card-art://localhost/";

/// 品质白名单（TS `premiumTier` / `cardArtPremiumOf`）：仅 1 / 2 / 3 有效，其余按普通卡。
fn premium_tier(premium: i64) -> u8 {
    match premium {
        1 => 1,
        2 => 2,
        3 => 3,
        _ => 0,
    }
}

/// `state.lang` → 卡图 CDN 语言段（[`Lang::card_locale`]）：首帧前的空串按出厂语言落到 zhCN。
fn art_locale(lang: &str) -> &'static str {
    Lang::from_tag(lang).card_locale()
}

/// cardId 白名单（TS `CARD_ID_RE = /^[A-Za-z0-9_]{1,64}$/`）：先 trim，不过白名单拿不到缓存键。
fn card_art_id(card_id: &str) -> Option<&str> {
    let id = card_id.trim();
    let ok =
        (1..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
    ok.then_some(id)
}

/// 品质后缀（Firestone 文件名约定；TS `cardArtPremiumSuffix`）。
fn premium_suffix(premium: u8) -> &'static str {
    match premium {
        1 => "_golden",
        2 => "_diamond",
        3 => "_signature",
        _ => "",
    }
}

/// 宿主注入的协议根：`window.__TAURI__.core.convertFileSrc('', 'card-art')`（TS `bridge.ts` 模块加载即
/// 注入 `setArtScheme`）。Windows 是 `http://card-art.localhost/`，其余 `card-art://localhost/`，审阅替身
/// 是 `<origin>/__proto/card-art/`；取不到（无宿主）时回落默认值。首次取到后缓存（运行期不变）。
fn art_origin() -> String {
    thread_local! {
        static ORIGIN: OnceCell<String> = const { OnceCell::new() };
    }
    ORIGIN.with(|cell| {
        cell.get_or_init(|| {
            tauri_convert_file_src().unwrap_or_else(|| DEFAULT_ART_ORIGIN.to_owned())
        })
        .clone()
    })
}

fn tauri_convert_file_src() -> Option<String> {
    let win = web_sys::window()?;
    let tauri = js_sys::Reflect::get(&win, &JsValue::from_str("__TAURI__")).ok()?;
    if !tauri.is_object() {
        return None;
    }
    let core = js_sys::Reflect::get(&tauri, &JsValue::from_str("core")).ok()?;
    if !core.is_object() {
        return None;
    }
    let convert: js_sys::Function =
        js_sys::Reflect::get(&core, &JsValue::from_str("convertFileSrc"))
            .ok()?
            .dyn_into()
            .ok()?;
    let root = convert
        .call2(
            &core,
            &JsValue::from_str(""),
            &JsValue::from_str(CARD_ART_SCHEME),
        )
        .ok()?;
    root.as_string().filter(|s| !s.is_empty())
}

/// 列表行背景只取宿主小图；非法 id 不发请求。
/// 双引号包裹（R-24：裸 `url(...)` 里一个 `)` 就能截断声明）。
fn tile_css_with(origin: &str, card_id: &str) -> String {
    match card_art_id(card_id) {
        Some(id) => format!("url(\"{origin}tile/{id}.png\")"),
        None => "none".to_owned(),
    }
}

/// 小图由宿主回源；非法 id 不发请求。
fn tile_urls_with(origin: &str, card_id: &str) -> Vec<String> {
    card_art_id(card_id).map_or_else(Vec::new, |id| vec![format!("{origin}tile/{id}.png")])
}

/// 整卡图只给宿主协议键；回源、镜像与品质兜底由宿主统一决定。
/// 语言只认 enUS / zhCN、尺寸只认 256 / 512（其余夹到 256），与 `normalizeCardArt` 同口径。
fn render_urls_with(
    origin: &str,
    locale: &str,
    card_id: &str,
    premium: u8,
    size: u16,
) -> Vec<String> {
    let Some(id) = card_art_id(card_id) else {
        return Vec::new();
    };
    let locale = if locale == "enUS" { "enUS" } else { "zhCN" };
    let size: u16 = if size == 512 { 512 } else { 256 };
    let premium = premium_tier(i64::from(premium));
    vec![format!(
        "{origin}render/{locale}/{size}/{id}{}.png",
        premium_suffix(premium)
    )]
}

/// 品质图不可用时改用独立普通键，避免普图写进品质缓存。所有候选均走宿主。
fn pop_urls_with(origin: &str, locale: &str, card_id: &str, premium: u8) -> Vec<String> {
    let plain = render_urls_with(origin, locale, card_id, 0, 512);
    if premium == 0 {
        return plain;
    }
    let mut out = render_urls_with(origin, locale, card_id, premium, 256);
    out.extend(plain);
    out
}

/// `tile_css_with`，协议根取宿主注入值（行背景）。
pub(crate) fn card_art_tile_css(card_id: &str) -> String {
    tile_css_with(&art_origin(), card_id)
}

/// `tile_urls_with`，协议根取宿主注入值（`<img>` 的 onerror 回退链）。
pub(crate) fn card_art_tile_urls(card_id: &str) -> Vec<String> {
    tile_urls_with(&art_origin(), card_id)
}

/// `render_urls_with`，协议根取宿主注入值。
fn card_art_render_urls(locale: &str, card_id: &str, premium: u8, size: u16) -> Vec<String> {
    render_urls_with(&art_origin(), locale, card_id, premium, size)
}

/// `pop_urls_with`，协议根取宿主注入值。
fn card_art_pop_urls(locale: &str, card_id: &str, premium: u8) -> Vec<String> {
    pop_urls_with(&art_origin(), locale, card_id, premium)
}

#[cfg(test)]
mod tests {
    use super::*;

    const O: &str = DEFAULT_ART_ORIGIN;

    #[test]
    fn premium_whitelist() {
        assert_eq!(premium_tier(0), 0);
        assert_eq!(premium_tier(1), 1);
        assert_eq!(premium_tier(3), 3);
        assert_eq!(premium_tier(4), 0);
        assert_eq!(premium_tier(-1), 0);
    }

    #[test]
    fn art_locale_follows_the_ui_language() {
        assert_eq!(art_locale("en-US"), "enUS");
        assert_eq!(art_locale("zh-CN"), "zhCN");
        assert_eq!(art_locale(""), "zhCN");
        assert_eq!(art_locale("EN-US"), "enUS");
        assert_eq!(art_locale("en-GB"), "enUS");
    }

    #[test]
    fn tile_css_uses_cache_scheme_and_quotes() {
        assert_eq!(
            tile_css_with(O, "CS2_029"),
            "url(\"card-art://localhost/tile/CS2_029.png\")"
        );
        assert_eq!(tile_css_with(O, "a)b;background:red;url(x"), "none");
        assert_eq!(tile_css_with(O, "A B"), "none");
    }

    #[test]
    fn art_urls_stay_on_host_and_keep_quality_keys_separate() {
        assert_eq!(
            tile_urls_with(O, " CS2_029 "),
            ["card-art://localhost/tile/CS2_029.png"]
        );
        assert_eq!(
            render_urls_with(O, "enUS", "EX1_145", 0, 512),
            ["card-art://localhost/render/enUS/512/EX1_145.png"]
        );
        assert_eq!(
            render_urls_with(O, "deDE", "CS2_029", 0, 300),
            ["card-art://localhost/render/zhCN/256/CS2_029.png"]
        );
        assert_eq!(
            pop_urls_with(O, "zhCN", "EX1_145", 0),
            render_urls_with(O, "zhCN", "EX1_145", 0, 512)
        );
        for (premium, suffix) in [(1, "golden"), (2, "diamond"), (3, "signature")] {
            assert_eq!(
                pop_urls_with(O, "zhCN", "EX1_145", premium),
                [
                    format!("card-art://localhost/render/zhCN/256/EX1_145_{suffix}.png"),
                    "card-art://localhost/render/zhCN/512/EX1_145.png".to_owned(),
                ]
            );
        }
        assert!(tile_urls_with(O, "A B").is_empty());
        assert!(render_urls_with(O, "zhCN", "a)b", 0, 512).is_empty());
        assert!(pop_urls_with(O, "zhCN", "a)b", 1).is_empty());
    }

    #[test]
    fn card_id_whitelist_trims() {
        assert_eq!(card_art_id(" CS2_029 "), Some("CS2_029"));
        assert_eq!(card_art_id(""), None);
        assert_eq!(card_art_id("a-b"), None);
        assert_eq!(card_art_id(&"x".repeat(65)), None);
    }
}
