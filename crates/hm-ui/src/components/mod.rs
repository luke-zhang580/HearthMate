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
//! `src/shared/overlay/pop.ts` 的三家 CDN 格式化），全是纯函数，原生 `cargo test` 可跑；唯一碰 JS 的是
//! `art_origin`（读宿主注入的 `card-art` 协议根）。主窗页面（竞技场两行候选行 / 参考榜 `<img>` 回退链）也只用
//! 这里的 [`card_art_tile_css`] / [`card_art_tile_urls`]——卡图地址口径全 crate 只此一份（NEW-hmui-b1-14：此前
//! `pages::art` 另有一份白名单 / 编码 / 协议根探测）。

pub mod card_row;
pub mod card_zoom;

use std::cell::OnceCell;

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

const HS_ART_TILE_BASE: &str = "https://art.hearthstonejson.com/v1/tiles/";
const HS_ART_RENDER_BASE: &str = "https://art.hearthstonejson.com/v1/render/latest/";
const FIRESTONE_CARD_RENDER_BASE: &str = "https://static.firestoneapp.com/cards/";

/// 品质白名单（TS `premiumTier` / `cardArtPremiumOf`）：仅 1 / 2 / 3 有效，其余按普通卡。
fn premium_tier(premium: i64) -> u8 {
    match premium {
        1 => 1,
        2 => 2,
        3 => 3,
        _ => 0,
    }
}

/// `state.lang` → 卡图 CDN 语言段（TS `overlayArtLocale`）：只有 `en-US` 走 enUS，其余 zhCN。
fn art_locale(lang: &str) -> &'static str {
    if lang == "en-US" {
        "enUS"
    } else {
        "zhCN"
    }
}

/// JS `encodeURIComponent`：保留 `A-Z a-z 0-9 - _ . ! ~ * ' ( )`，其余按 UTF-8 字节 `%XX`（大写）。
fn encode_uri_component(raw: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(raw.len());
    for byte in raw.bytes() {
        let keep = byte.is_ascii_alphanumeric()
            || matches!(
                byte,
                b'-' | b'_' | b'.' | b'!' | b'~' | b'*' | b'\'' | b'(' | b')'
            );
        if keep {
            out.push(char::from(byte));
        } else {
            out.push('%');
            out.push(char::from(HEX[usize::from(byte >> 4)]));
            out.push(char::from(HEX[usize::from(byte & 0x0f)]));
        }
    }
    out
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

/// HearthstoneJSON 小图（TS `hsArtTileUrl`）。
fn hs_art_tile_url(card_id: &str) -> String {
    format!("{HS_ART_TILE_BASE}{}.png", encode_uri_component(card_id))
}

/// HearthstoneJSON 整卡图（TS `hsArtRenderUrl`，`size` 形如 `512x`）。
fn hs_art_render_url(locale: &str, card_id: &str, size: u16) -> String {
    format!(
        "{HS_ART_RENDER_BASE}{locale}/{size}x/{}.png",
        encode_uri_component(card_id)
    )
}

/// Firestone 品质整卡图（TS `firestoneCardRenderUrl`，只在品质卡时调用）。
fn firestone_render_url(locale: &str, card_id: &str, size: u16, premium: u8) -> String {
    format!(
        "{FIRESTONE_CARD_RENDER_BASE}{locale}/{size}/{}{}.png",
        encode_uri_component(card_id),
        premium_suffix(premium)
    )
}

/// 列表行背景（TS `cardArtTileCss`）：`card-art://` 小图；id 不过白名单时退回 CDN 直连。
/// 双引号包裹（R-24：裸 `url(...)` 里一个 `)` 就能截断声明）。
fn tile_css_with(origin: &str, card_id: &str) -> String {
    match card_art_id(card_id) {
        Some(id) => format!("url(\"{origin}tile/{id}.png\")"),
        None => format!("url(\"{}\")", hs_art_tile_url(card_id)),
    }
}

/// 小图回退链（TS `cardArtTileUrls`）：`card-art://` 小图在前、HearthstoneJSON 小图在后；id 不过白名单时为空
/// （拼不出合法地址）。
fn tile_urls_with(origin: &str, card_id: &str) -> Vec<String> {
    card_art_id(card_id).map_or_else(Vec::new, |id| {
        vec![format!("{origin}tile/{id}.png"), hs_art_tile_url(id)]
    })
}

/// 整卡回退链（TS `cardArtRenderUrls`）：`card-art://` 在前，宿主回源同口径的 CDN 串在后。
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
    let mut urls = vec![format!(
        "{origin}render/{locale}/{size}/{id}{}.png",
        premium_suffix(premium)
    )];
    if premium > 0 {
        urls.push(firestone_render_url(locale, id, 512, premium));
        urls.push(firestone_render_url(locale, id, 256, premium));
    }
    urls.push(hs_art_render_url(locale, id, size));
    urls
}

/// 大图回退链（TS `cardArtPopUrls`，IR2-A-15）：普通卡同 `render_urls_with`；品质卡为
/// 品质键 `card-art://`（256）→ 普通键 `card-art://`（512）→ 品质卡的 CDN 直连。
fn pop_urls_with(origin: &str, locale: &str, card_id: &str, premium: u8) -> Vec<String> {
    let plain = render_urls_with(origin, locale, card_id, 0, 512);
    if premium == 0 {
        return plain;
    }
    let mut premium_chain = render_urls_with(origin, locale, card_id, premium, 256).into_iter();
    let mut out = Vec::new();
    out.extend(premium_chain.next());
    out.extend(plain.first().cloned());
    out.extend(premium_chain);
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
    fn art_locale_only_en_us_is_enus() {
        assert_eq!(art_locale("en-US"), "enUS");
        assert_eq!(art_locale("zh-CN"), "zhCN");
        assert_eq!(art_locale(""), "zhCN");
    }

    #[test]
    fn encode_uri_component_matches_js() {
        assert_eq!(encode_uri_component("CS2_029"), "CS2_029");
        assert_eq!(encode_uri_component("A B"), "A%20B");
        assert_eq!(encode_uri_component("a)b;c"), "a)b%3Bc");
        assert_eq!(encode_uri_component("\"/"), "%22%2F");
        assert_eq!(encode_uri_component("火"), "%E7%81%AB");
        assert_eq!(encode_uri_component("-_.!~*'()"), "-_.!~*'()");
    }

    // rendererCardArt.test.ts「小图背景走 card-art://，url() 值仍被引号包裹」
    #[test]
    fn tile_css_uses_cache_scheme_and_quotes() {
        assert_eq!(
            tile_css_with(O, "CS2_029"),
            "url(\"card-art://localhost/tile/CS2_029.png\")"
        );
        let evil = tile_css_with(O, "a)b;background:red;url(x");
        assert!(evil.starts_with("url(\"") && evil.ends_with("\")"));
        assert!(evil.contains(HS_ART_TILE_BASE));
        // overlayCounters.test.ts：hsArtTileCss('A B') 含 A%20B
        assert!(tile_css_with(O, "A B").contains("A%20B"));
        assert_eq!(
            hs_art_tile_url("CS2_029"),
            "https://art.hearthstonejson.com/v1/tiles/CS2_029.png"
        );
    }

    // rendererCardArt.test.ts「小图回退链：card-art:// 在前、CDN 在后」；id 先 trim、不过白名单不拼地址
    #[test]
    fn tile_urls_put_cache_scheme_first_and_skip_invalid_ids() {
        assert_eq!(
            tile_urls_with(O, " CS2_029 "),
            vec![
                "card-art://localhost/tile/CS2_029.png".to_owned(),
                "https://art.hearthstonejson.com/v1/tiles/CS2_029.png".to_owned(),
            ]
        );
        assert!(tile_urls_with(O, "A B").is_empty());
        assert!(tile_urls_with(O, "").is_empty());
        assert!(tile_urls_with(O, &"x".repeat(65)).is_empty());
    }

    // rendererCardArt.test.ts「整卡渲染：第一档是 card-art://，CDN 直连留在后面当回退」+ 契约向量
    #[test]
    fn render_urls_match_ts_and_host_vectors() {
        assert_eq!(
            render_urls_with(O, "zhCN", "CS2_029", 0, 256),
            vec![
                "card-art://localhost/render/zhCN/256/CS2_029.png".to_owned(),
                "https://art.hearthstonejson.com/v1/render/latest/zhCN/256x/CS2_029.png".to_owned(),
            ]
        );
        assert_eq!(
            render_urls_with(O, "enUS", "EX1_145", 0, 512),
            vec![
                "card-art://localhost/render/enUS/512/EX1_145.png".to_owned(),
                "https://art.hearthstonejson.com/v1/render/latest/enUS/512x/EX1_145.png".to_owned(),
            ]
        );
        assert_eq!(
            render_urls_with(O, "zhCN", "EX1_145", 1, 512),
            vec![
                "card-art://localhost/render/zhCN/512/EX1_145_golden.png".to_owned(),
                "https://static.firestoneapp.com/cards/zhCN/512/EX1_145_golden.png".to_owned(),
                "https://static.firestoneapp.com/cards/zhCN/256/EX1_145_golden.png".to_owned(),
                "https://art.hearthstonejson.com/v1/render/latest/zhCN/512x/EX1_145.png".to_owned(),
            ]
        );
        let signature = render_urls_with(O, "zhCN", "EX1_145", 3, 512);
        assert_eq!(
            signature.first().map(String::as_str),
            Some("card-art://localhost/render/zhCN/512/EX1_145_signature.png")
        );
        // overlayCounters.test.ts：firestoneCardRenderUrl('enUS', 'EX1_145', { premium: 1, size: 256 })
        assert_eq!(
            firestone_render_url("enUS", "EX1_145", 256, 1),
            "https://static.firestoneapp.com/cards/enUS/256/EX1_145_golden.png"
        );
        assert!(hs_art_render_url("zhCN", "CS2_029", 256).ends_with("/zhCN/256x/CS2_029.png"));
        // 归一：未知语言回 zhCN、未知尺寸回 256；非法 id 不拼地址
        assert_eq!(
            render_urls_with(O, "deDE", "CS2_029", 0, 300)
                .first()
                .map(String::as_str),
            Some("card-art://localhost/render/zhCN/256/CS2_029.png")
        );
        assert!(render_urls_with(O, "zhCN", "a)b", 0, 512).is_empty());
    }

    // rendererCardArt.test.ts「IR2-A-15：浮窗回退链首档恒为 card-art://…」
    #[test]
    fn pop_urls_premium_key_then_plain_key_then_cdn() {
        assert_eq!(
            pop_urls_with(O, "zhCN", "EX1_145", 0),
            render_urls_with(O, "zhCN", "EX1_145", 0, 512)
        );
        for premium in 1..=3_u8 {
            let chain = pop_urls_with(O, "zhCN", "EX1_145", premium);
            let premium_chain = render_urls_with(O, "zhCN", "EX1_145", premium, 256);
            let plain_chain = render_urls_with(O, "zhCN", "EX1_145", 0, 512);
            let mut want = vec![premium_chain[0].clone(), plain_chain[0].clone()];
            want.extend(premium_chain[1..].iter().cloned());
            assert_eq!(chain, want);
            assert!(chain[0].starts_with("card-art://localhost/render/zhCN/256/EX1_145_"));
            assert_eq!(chain[1], "card-art://localhost/render/zhCN/512/EX1_145.png");
            assert!(chain[2..]
                .iter()
                .any(|u| u.starts_with(FIRESTONE_CARD_RENDER_BASE)));
        }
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
