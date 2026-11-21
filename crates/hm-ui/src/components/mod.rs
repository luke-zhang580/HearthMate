//! 公共卡牌部件。
//!
//! card_row 提供卡牌行，供卡组、竞技场与悬浮层面板共用；
//!
//! 两窗共用卡图小图地址和取词入口。
//!
//! 本文件集中提供卡图地址与协议键的纯函数，原生测试可验证；
//! 唯一读取浏览器宿主环境的是
//! `art_origin`（读宿主注入的 `card-art` 协议根）。主窗页面（竞技场两行候选行 / 参考榜 `<img>` 回退链）也只用
//! 这里的 card_art_tile_css / card_art_tile_urls，避免各页重复定义白名单和协议根。

pub(crate) mod card_details;
pub mod card_row;

use std::cell::OnceCell;

use leptos::prelude::{expect_context, use_context};
use wasm_bindgen::{JsCast, JsValue};

use crate::i18n::Tr;

/// 两窗通用的取词句柄：悬浮层壳在根组件 `provide_context(tr)`；主窗没有单独提供，
/// 退回 `AppCtx.tr`（同一个句柄，主窗行为不变）。两者都没有时按 `expect_context::<Tr>()` 报错。
pub(crate) fn use_tr() -> Tr {
    use_context::<Tr>()
        .or_else(|| use_context::<crate::app::AppCtx>().map(|app| app.tr))
        .unwrap_or_else(expect_context::<Tr>)
}

/// JS `String(n)`，供 WASM 格式化 CSS 数字。
#[cfg(target_arch = "wasm32")]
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

/// 品质白名单：仅 1 / 2 / 3 有效，其余按普通卡。
fn premium_tier(premium: i64) -> u8 {
    match premium {
        1 => 1,
        2 => 2,
        3 => 3,
        _ => 0,
    }
}

/// cardId 先 trim，再校验 1–64 个 ASCII 字母、数字或下划线；非法值不生成缓存键。
fn card_art_id(card_id: &str) -> Option<&str> {
    let id = card_id.trim();
    let ok =
        (1..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
    ok.then_some(id)
}

/// 协议根通过 window.__TAURI__.core.convertFileSrc("", "card-art") 获取。
/// Windows 常见形态为 http://card-art.localhost/，其余平台为 card-art://localhost/；测试替身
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
/// 双引号包裹（裸 `url(...)` 里一个 `)` 就能截断声明）。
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

pub(crate) fn card_art_pool_face(card_id: &str, lang: &str) -> Option<String> {
    let id = card_art_id(card_id)?;
    let locale = if lang.starts_with("zh") {
        "zhCN"
    } else {
        "enUS"
    };
    Some(format!("{}render/{locale}/256/{id}.png", art_origin()))
}

/// `tile_css_with`，协议根取宿主注入值（行背景）。
pub(crate) fn card_art_tile_css(card_id: &str) -> String {
    tile_css_with(&art_origin(), card_id)
}

/// `tile_urls_with`，协议根取宿主注入值（`<img>` 的 onerror 回退链）。
pub(crate) fn card_art_tile_urls(card_id: &str) -> Vec<String> {
    tile_urls_with(&art_origin(), card_id)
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
    fn tile_css_uses_cache_scheme_and_quotes() {
        assert_eq!(
            tile_css_with(O, "CS2_029"),
            "url(\"card-art://localhost/tile/CS2_029.png\")"
        );
        assert_eq!(tile_css_with(O, "a)b;background:red;url(x"), "none");
        assert_eq!(tile_css_with(O, "A B"), "none");
    }

    #[test]
    fn card_id_whitelist_trims() {
        assert_eq!(card_art_id(" CS2_029 "), Some("CS2_029"));
        assert_eq!(card_art_id(""), None);
        assert_eq!(card_art_id("a-b"), None);
        assert_eq!(card_art_id(&"x".repeat(65)), None);
    }
}
