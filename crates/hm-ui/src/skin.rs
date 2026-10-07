//! 皮肤 token 注入（主窗注入点，FINAL-SPEC v1.1 §7.5；TS `renderer/src/skin.ts`）。
//!
//! **批 1 过渡口径**：皮肤引擎（`src/shared/skin.ts` 1 649 行：预设 / 简单层派生 / 高级层校验 /
//! 对比度兜底 → `--hm-*` token 表）按台账 C.md §5.1 批 3 下沉为宿主 `SkinVM{cssVars, base,
//! classScheme, panelAlpha}`，本批不在 wasm 里重写一份。批 1 的 WASM 主窗做三件与 TS 注入器相同的事：
//!
//! 1. **首屏预写**（TS `primeSkinFromCache`）：`localStorage` 的 `hm.skin.vars` / `hm.skin.meta`
//!    是 TS 注入器每次真正注入后写下的 token 表与真实底色明暗（同源的两种构建共用）。启动时按同一白名单
//!    （`^--hm-[a-z0-9-]+$`、值 ≤ 200 字）铺到 `documentElement.style`；
//! 2. **随设置刷新**：皮肤设置指纹（12 个 `skin*` 键 + `overlayOpacity` + 系统深浅色，同 TS
//!    `skinFingerprint`）变了才重来一遍——token 表仍取缓存（批 1 期间皮肤只能在 TS 设置页改，改完 TS
//!    注入器即刷新缓存），宿主属性按设置直接算：`data-base` / `data-tile-tone`（主窗二者同源）、
//!    `data-class-scheme`、`data-semantic-scheme`、`body.has-bg-image`；
//! 3. **回退开关** `hm.skin.enabled = "false"` 时完全不注入（§9.5）；
//! 4. **底图探测**（TS `probeBgImage`）：挂了底图就探一次能不能加载，失败摘掉底图层、`--hm-panel-image` 写 `none`，
//!    给 warn toast「背景图加载失败，已改用纯色」（§7.6；NEW-hmui-b1-11）。首屏预写也认 meta 里的
//!    `classScheme: frame`（TS `primeSkinFromCache`），frame 方案首帧前不再闪默认职业色。
//!
//! 缓存缺失（从没跑过 TS 主窗的新环境）时 token 表为空、界面是 tokens.css 的静态默认值，`data-base`
//! 退回名义基底（`skinBase`，`auto` 按系统偏好）。批 3 换成宿主 `SkinVM` 后，[`SkinDoc`] 的来源从缓存
//! 改成 VM，注入路径（[`apply_doc`]）不变。

use std::cell::RefCell;

use hm_contract::types::{AppSettings, SkinBase, SkinClassScheme, SkinSemanticScheme};
use js_sys::Array;
use leptos::prelude::*;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

use crate::bridge;
use crate::feedback::{self, ToastKind};
use crate::i18n::Tr;
use crate::state::StateSignal;

const CACHE_KEY: &str = "hm.skin.vars";
const CACHE_META_KEY: &str = "hm.skin.meta";
const ENABLED_KEY: &str = "hm.skin.enabled";
/// 缓存值长度上限（同 TS：防被篡改的 localStorage 注入超长 CSS）
const MAX_VAR_VALUE_LEN: usize = 200;

/// 实际生效的基底明暗（`auto` 已解析）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Dark,
    Light,
}

/// 同 TS `resolveSkinBase`：`auto` 按系统偏好落档，其余原样。
pub fn resolve_base(setting: SkinBase, prefers_light: bool) -> Tone {
    match setting {
        SkinBase::Dark => Tone::Dark,
        SkinBase::Light => Tone::Light,
        SkinBase::Auto if prefers_light => Tone::Light,
        SkinBase::Auto => Tone::Dark,
    }
}

/// token 名白名单（TS `primeSkinFromCache`：`/^--hm-[a-z0-9-]+$/`）。
pub fn is_skin_var_name(name: &str) -> bool {
    name.strip_prefix("--hm-").is_some_and(|rest| {
        !rest.is_empty()
            && rest
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    })
}

/// `hm.skin.vars` 缓存 → 按白名单清洗后的 token 表（缓存损坏 / 不是对象时为空表）。
pub fn sanitize_cached_vars(raw: &str) -> Vec<(String, String)> {
    let Ok(serde_json::Value::Object(map)) = serde_json::from_str::<serde_json::Value>(raw) else {
        return Vec::new();
    };
    map.into_iter()
        .filter_map(|(k, v)| match v {
            serde_json::Value::String(s)
                if is_skin_var_name(&k) && s.chars().count() <= MAX_VAR_VALUE_LEN =>
            {
                Some((k, s))
            }
            _ => None,
        })
        .collect()
}

/// `hm.skin.meta` 缓存：TS 注入时记下的**真实底色**明暗（IR-E2-06，不是名义 `skinBase`）与职业色方案。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CachedMeta {
    pub tone: Option<Tone>,
    /// `classScheme: "frame"`（首屏预写挂 `data-class-scheme="frame"`，同 TS `primeSkinFromCache`）
    pub class_frame: bool,
}

pub fn parse_cached_meta(raw: &str) -> CachedMeta {
    let Ok(meta) = serde_json::from_str::<serde_json::Value>(raw) else {
        return CachedMeta::default();
    };
    let tone = meta
        .get("base")
        .and_then(serde_json::Value::as_str)
        .map(|base| {
            if base == "light" {
                Tone::Light
            } else {
                Tone::Dark
            }
        });
    let class_frame = meta.get("classScheme").and_then(serde_json::Value::as_str) == Some("frame");
    CachedMeta { tone, class_frame }
}

/// `url("…")` → 裸地址（TS `unwrapUrl`：`/^url\(["']?(.*?)["']?\)$/`，首尾各去一个可选引号）；不是 `url(…)` 时空串。
pub fn unwrap_url(value: &str) -> String {
    let Some(inner) = value
        .trim()
        .strip_prefix("url(")
        .and_then(|rest| rest.strip_suffix(')'))
    else {
        return String::new();
    };
    let inner = inner.strip_prefix(['"', '\'']).unwrap_or(inner);
    inner.strip_suffix(['"', '\'']).unwrap_or(inner).to_owned()
}

/// 皮肤输入（TS `SKIN_FP_KEYS`：12 个 `skin*` 键 + `overlayOpacity`），整体比较当指纹用。
#[derive(Clone, Debug, PartialEq)]
pub struct SkinInput {
    pub preset: String,
    pub base: SkinBase,
    pub bg_color: String,
    pub bg_image: String,
    pub bg_mode_image: bool,
    pub bg_mask: f64,
    pub bg_blur: f64,
    pub accent: String,
    pub class_scheme: SkinClassScheme,
    pub semantic_scheme: SkinSemanticScheme,
    pub advanced_json: String,
    pub overlay_opacity: f64,
    pub bg_fit: hm_contract::types::SkinBgFit,
}

impl SkinInput {
    pub fn from_settings(s: &AppSettings) -> Self {
        Self {
            preset: s.skin_preset.clone(),
            base: s.skin_base,
            bg_color: s.skin_bg_color.clone(),
            bg_image: s.skin_bg_image.clone(),
            bg_mode_image: s.skin_bg_mode == hm_contract::types::SkinBgMode::Image,
            bg_mask: s.skin_bg_mask,
            bg_blur: s.skin_bg_blur,
            accent: s.skin_accent.clone(),
            class_scheme: s.skin_class_scheme,
            semantic_scheme: s.skin_semantic_scheme,
            advanced_json: s.skin_advanced_json.clone(),
            overlay_opacity: s.overlay_opacity,
            bg_fit: s.skin_bg_fit,
        }
    }
}

/// 一次注入要写的全部内容（批 3 起由宿主 `SkinVM` 直接给出）。
#[derive(Clone, Debug, PartialEq)]
pub struct SkinDoc {
    /// `--hm-*` → 值
    pub vars: Vec<(String, String)>,
    /// `html[data-base="light"]` 与主窗的 `html[data-tile-tone="light"]`
    pub light: bool,
    pub class_scheme: &'static str,
    pub semantic_scheme: &'static str,
    /// `body.has-bg-image`（`--hm-panel-image` 不是 `none`）
    pub bg_image: bool,
}

fn class_scheme_attr(v: SkinClassScheme) -> &'static str {
    match v {
        SkinClassScheme::Wow => "wow",
        SkinClassScheme::Frame => "frame",
    }
}

fn semantic_scheme_attr(v: SkinSemanticScheme) -> &'static str {
    match v {
        SkinSemanticScheme::Default => "default",
        SkinSemanticScheme::Deuteranopia => "deuteranopia",
        SkinSemanticScheme::Tritanopia => "tritanopia",
        SkinSemanticScheme::HighContrast => "high-contrast",
    }
}

/// 设置 + 缓存 → 注入内容。明暗优先取缓存里 TS 算好的真实底色，缺缓存才退回名义基底。
pub fn compose_doc(
    input: &SkinInput,
    prefers_light: bool,
    vars: Vec<(String, String)>,
    meta: CachedMeta,
) -> SkinDoc {
    let tone = meta
        .tone
        .unwrap_or_else(|| resolve_base(input.base, prefers_light));
    let bg_image = vars
        .iter()
        .any(|(k, v)| k == "--hm-panel-image" && v.trim() != "none" && !v.trim().is_empty());
    SkinDoc {
        vars,
        light: tone == Tone::Light,
        class_scheme: class_scheme_attr(input.class_scheme),
        semantic_scheme: semantic_scheme_attr(input.semantic_scheme),
        bg_image,
    }
}

/// 换一批 token 时要删掉的键：上一批里这次不再出现的（同 TS `applySkin`）。
pub fn stale_keys(last: &[String], next: &[(String, String)]) -> Vec<String> {
    last.iter()
        .filter(|k| !next.iter().any(|(n, _)| n == *k))
        .cloned()
        .collect()
}

/* ───────────────────────── 注入（DOM） ───────────────────────── */

thread_local! {
    /// 上一次注入的键集合
    static LAST_KEYS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    /// 探测过的底图地址（TS `probedUrl`）：同一地址只探一次，换了地址旧探测的失败回调作废
    static PROBED_URL: RefCell<String> = const { RefCell::new(String::new()) };
}

fn root() -> Option<web_sys::HtmlElement> {
    web_sys::window()?
        .document()?
        .document_element()?
        .dyn_into::<web_sys::HtmlElement>()
        .ok()
}

fn skin_enabled() -> bool {
    bridge::storage_get(ENABLED_KEY).as_deref() != Some("false")
}

fn set_attr(el: &web_sys::HtmlElement, name: &str, value: Option<&str>) {
    let res = match value {
        Some(v) => el.set_attribute(name, v),
        None => el.remove_attribute(name),
    };
    if let Err(err) = res {
        leptos::logging::warn!("[hm-ui] 写 {name} 失败：{err:?}");
    }
}

/// 写 token 表与宿主属性（同 TS `applySkinFromSettings` 的主窗分支）。
pub fn apply_doc(doc: &SkinDoc) {
    let Some(root) = root() else {
        return;
    };
    let style = root.style();
    LAST_KEYS.with_borrow_mut(|last| {
        for key in stale_keys(last, &doc.vars) {
            let _removed = style.remove_property(&key);
        }
        for (key, value) in &doc.vars {
            if let Err(err) = style.set_property(key, value) {
                leptos::logging::warn!("[hm-ui] setProperty {key} 失败：{err:?}");
            }
        }
        *last = doc.vars.iter().map(|(k, _)| k.clone()).collect();
    });
    let light = doc.light.then_some("light");
    set_attr(&root, "data-base", light);
    set_attr(&root, "data-tile-tone", light);
    set_attr(&root, "data-class-scheme", Some(doc.class_scheme));
    set_attr(&root, "data-semantic-scheme", Some(doc.semantic_scheme));
    if let Some(body) = web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.body())
    {
        let classes = body.class_list();
        let _toggled = classes.toggle_with_force("has-bg-image", doc.bg_image);
    }
}

/// 首屏预写（TS `primeSkinFromCache`）：render 之前铺上次生效的 token，避免换肤后重启闪一帧默认色。
pub fn prime_from_cache() {
    if !skin_enabled() {
        return;
    }
    let Some(raw) = bridge::storage_get(CACHE_KEY) else {
        return;
    };
    let vars = sanitize_cached_vars(&raw);
    let Some(root) = root() else {
        return;
    };
    let style = root.style();
    for (key, value) in &vars {
        let _ok = style.set_property(key, value);
    }
    LAST_KEYS.with_borrow_mut(|last| *last = vars.iter().map(|(k, _)| k.clone()).collect());
    let meta = bridge::storage_get(CACHE_META_KEY)
        .map(|m| parse_cached_meta(&m))
        .unwrap_or_default();
    if meta.tone == Some(Tone::Light) {
        set_attr(&root, "data-base", Some("light"));
        let _ok = style.set_property("color-scheme", "light");
    }
    if meta.class_frame {
        set_attr(&root, "data-class-scheme", Some("frame"));
    }
}

/// 底图加载失败（TS `probeBgImage` 的 `onerror`）：摘掉底图层、`--hm-panel-image` 写 `none`（§7.6 回退纯色）。
fn drop_bg_image() {
    if let Some(body) = web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.body())
    {
        let _toggled = body.class_list().toggle_with_force("has-bg-image", false);
    }
    if let Some(root) = root() {
        let _set = root.style().set_property("--hm-panel-image", "none");
    }
}

/// 探测底图能不能真的加载（TS `probeBgImage`）：离屏 `<img>` 设 `src`，`onerror` 时回退纯色并调 `on_failed`。
/// 同一地址只探一次；回调到时地址已换就作废。
fn probe_bg_image(css_value: &str, on_failed: impl Fn() + 'static) {
    let url = unwrap_url(css_value);
    if url.is_empty() || PROBED_URL.with_borrow(|p| *p == url) {
        return;
    }
    PROBED_URL.with_borrow_mut(|p| p.clone_from(&url));
    let Some(img) = web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.create_element("img").ok())
    else {
        return;
    };
    let probed = url.clone();
    let on_error = Closure::<dyn FnMut(JsValue)>::new(move |_ev: JsValue| {
        if PROBED_URL.with_borrow(|p| *p != probed) {
            return;
        }
        drop_bg_image();
        on_failed();
    })
    .into_js_value();
    let _hooked = js_sys::Reflect::set(&img, &JsValue::from_str("onerror"), &on_error);
    if let Err(err) = img.set_attribute("src", &url) {
        leptos::logging::warn!("[hm-ui] 底图探测失败：{err:?}");
    }
}

/// 系统是否偏好浅色（`matchMedia('(prefers-color-scheme: light)')`；取不到按深色）。
fn media_query() -> Option<JsValue> {
    let win: JsValue = web_sys::window()?.into();
    let args = Array::new();
    args.push(&JsValue::from_str("(prefers-color-scheme: light)"));
    bridge::call_js_method(&win, "matchMedia", &args).ok()
}

fn prefers_light() -> bool {
    media_query()
        .and_then(|mql| js_sys::Reflect::get(&mql, &JsValue::from_str("matches")).ok())
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
}

/// 系统深浅色切换时回调（`skinBase = auto` 靠它跟随，同 TS `onSystemSchemeChange`）。
fn on_system_scheme_change(cb: impl Fn() + 'static) {
    let Some(mql) = media_query() else {
        return;
    };
    let handler = Closure::<dyn FnMut(JsValue)>::new(move |_ev: JsValue| cb());
    let args = Array::new();
    args.push(&JsValue::from_str("change"));
    args.push(handler.as_ref());
    if bridge::call_js_method(&mql, "addEventListener", &args).is_ok() {
        // 监听伴随页面整个生命周期
        handler.forget();
    }
}

/// 主窗皮肤注入：设置指纹或系统深浅色变了才重注入一次；挂了底图就探测一次，失败给 warn toast（TS `app.ts` 的
/// `onSkinImageFailed`）。须在响应式 Owner 下调用（壳组件体内）。
pub fn install(state: StateSignal, tr: Tr) {
    let input = Memo::new(move |_| {
        state.with(|s| s.as_ref().map(|s| SkinInput::from_settings(&s.settings)))
    });
    let scheme = RwSignal::new(prefers_light());
    on_system_scheme_change(move || scheme.set(prefers_light()));
    Effect::new(move |_| {
        let light = scheme.get();
        let Some(input) = input.get() else {
            return;
        };
        if !skin_enabled() {
            return;
        }
        let vars = bridge::storage_get(CACHE_KEY)
            .map(|raw| sanitize_cached_vars(&raw))
            .unwrap_or_default();
        let meta = bridge::storage_get(CACHE_META_KEY)
            .map(|m| parse_cached_meta(&m))
            .unwrap_or_default();
        let doc = compose_doc(&input, light, vars, meta);
        apply_doc(&doc);
        let image = doc
            .vars
            .iter()
            .find(|(k, _)| k == "--hm-panel-image")
            .filter(|_| doc.bg_image);
        if let Some((_, image)) = image {
            probe_bg_image(image, move || {
                feedback::toast(ToastKind::Warn, tr.now().text("skin.imageFailed"));
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_base_auto_follows_system() {
        assert_eq!(resolve_base(SkinBase::Auto, true), Tone::Light);
        assert_eq!(resolve_base(SkinBase::Auto, false), Tone::Dark);
        assert_eq!(resolve_base(SkinBase::Light, false), Tone::Light);
        assert_eq!(resolve_base(SkinBase::Dark, true), Tone::Dark);
    }

    #[test]
    fn var_name_whitelist() {
        assert!(is_skin_var_name("--hm-accent"));
        assert!(is_skin_var_name("--hm-surface-1"));
        assert!(!is_skin_var_name("--hm-"));
        assert!(!is_skin_var_name("--hm-Accent"));
        assert!(!is_skin_var_name("--panel-alpha"));
        assert!(!is_skin_var_name("color"));
        assert!(!is_skin_var_name("--hm-x;background:url(x)"));
    }

    #[test]
    fn sanitize_drops_foreign_keys_long_values_and_non_strings() {
        let long = "x".repeat(201);
        let raw = format!(
            r##"{{"--hm-accent":"#3b8de0","--evil":"red","--hm-n":3,"--hm-long":"{long}"}}"##
        );
        assert_eq!(
            sanitize_cached_vars(&raw),
            vec![("--hm-accent".to_owned(), "#3b8de0".to_owned())]
        );
        assert!(sanitize_cached_vars("not json").is_empty());
        assert!(sanitize_cached_vars("[1,2]").is_empty());
    }

    #[test]
    fn cached_meta_reads_true_surface_tone() {
        assert_eq!(
            parse_cached_meta(r#"{"base":"light"}"#).tone,
            Some(Tone::Light)
        );
        assert_eq!(
            parse_cached_meta(r#"{"base":"dark"}"#).tone,
            Some(Tone::Dark)
        );
        assert_eq!(parse_cached_meta("{}").tone, None);
        assert_eq!(parse_cached_meta("garbage").tone, None);
    }

    /// NEW-hmui-b1-11：首屏预写认 meta 里的 `classScheme: frame`（TS `primeSkinFromCache`），其余值不挂。
    #[test]
    fn cached_meta_reads_frame_class_scheme() {
        let meta = parse_cached_meta(r#"{"base":"dark","classScheme":"frame"}"#);
        assert!(meta.class_frame);
        assert_eq!(meta.tone, Some(Tone::Dark));
        assert!(!parse_cached_meta(r#"{"classScheme":"wow"}"#).class_frame);
        assert!(!parse_cached_meta("{}").class_frame);
        assert!(!parse_cached_meta("garbage").class_frame);
    }

    /// TS `unwrapUrl`：首尾各去一个可选引号；不是 `url(…)` 时空串（底图探测据此跳过）。
    #[test]
    fn unwrap_url_matches_ts_regex() {
        assert_eq!(unwrap_url(r#"url("asset://bg.png")"#), "asset://bg.png");
        assert_eq!(unwrap_url("url('a b.jpg')"), "a b.jpg");
        assert_eq!(unwrap_url(" url(plain.png) "), "plain.png");
        assert_eq!(unwrap_url(r#"url("")"#), "");
        assert_eq!(unwrap_url("none"), "");
        assert_eq!(unwrap_url("linear-gradient(red, blue)"), "");
    }

    fn input(base: SkinBase) -> SkinInput {
        SkinInput::from_settings(&AppSettings {
            skin_base: base,
            skin_class_scheme: SkinClassScheme::Frame,
            skin_semantic_scheme: SkinSemanticScheme::HighContrast,
            ..AppSettings::default()
        })
    }

    #[test]
    fn compose_prefers_cached_tone_over_nominal_base() {
        let doc = compose_doc(
            &input(SkinBase::Dark),
            false,
            Vec::new(),
            CachedMeta {
                tone: Some(Tone::Light),
                ..CachedMeta::default()
            },
        );
        assert!(doc.light, "缓存记的是真实底色");
        let doc = compose_doc(
            &input(SkinBase::Auto),
            true,
            Vec::new(),
            CachedMeta::default(),
        );
        assert!(doc.light, "无缓存退回名义基底，auto 按系统");
        assert_eq!(doc.class_scheme, "frame");
        assert_eq!(doc.semantic_scheme, "high-contrast");
    }

    #[test]
    fn compose_detects_bg_image() {
        let with = vec![("--hm-panel-image".to_owned(), "url(\"a.png\")".to_owned())];
        let none = vec![("--hm-panel-image".to_owned(), "none".to_owned())];
        let meta = CachedMeta::default();
        assert!(compose_doc(&input(SkinBase::Dark), false, with, meta).bg_image);
        assert!(!compose_doc(&input(SkinBase::Dark), false, none, meta).bg_image);
    }

    #[test]
    fn stale_keys_are_previous_minus_next() {
        let last = vec!["--hm-a".to_owned(), "--hm-b".to_owned()];
        let next = vec![("--hm-b".to_owned(), "1".to_owned())];
        assert_eq!(stale_keys(&last, &next), vec!["--hm-a".to_owned()]);
    }

    #[test]
    fn skin_input_fingerprint_changes_with_skin_keys_only() {
        let a = SkinInput::from_settings(&AppSettings::default());
        let b = SkinInput::from_settings(&AppSettings {
            overlay_enabled: !AppSettings::default().overlay_enabled,
            ..AppSettings::default()
        });
        assert_eq!(a, b, "非皮肤键不进指纹");
        let c = SkinInput::from_settings(&AppSettings {
            skin_accent: "#ff0000".into(),
            ..AppSettings::default()
        });
        assert_ne!(a, c);
    }
}
