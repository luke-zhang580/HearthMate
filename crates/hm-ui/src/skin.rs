//! 皮肤 token 注入（主窗注入点，UI-DESIGN-SPEC §2.1；TS `renderer/src/skin.ts`）。
//!
//! **批 3 起皮肤单源**：令牌表与宿主属性不再由前端派生，直接应用宿主下发的 `AppState.skin`
//! （`hm_contract::skin::SkinFrameVM`，r10 w3-host-skin；宿主按皮肤输入指纹只在变化时随低频分片 `skin` 重发）：
//!
//! 1. **挑一套**（[`main_vm`]）：主窗取 `main`；基底「跟随系统」且系统偏好浅色时取 `autoLight.main`（宿主只在
//!    基底为 auto 时给 `autoLight`）。系统深浅色切换（`matchMedia` change）即重挑，不必等宿主；
//! 2. **注入**（同 TS `applySkinFromSettings` 的主窗分支）：`html[data-base]` / `[data-tile-tone]`（VM 的 `base` /
//!    `tileTone`：真实底色与卡图行面板面的明暗，IR-E2-06 / IR-H2-02-r2）、`[data-class-scheme]` /
//!    `[data-semantic-scheme]`；逐键写 `--hm-*` 并清掉上一批里这次没有的键（TS `applySkin`）；`--hm-panel-image`
//!    的 `asset:` / `file://` 经 [`host_bg_image_css`] 换成 webview 取得到的地址（TS `hostBgImageCss`）；
//!    `body.has-bg-image`；挂了底图就探测一次（TS `probeBgImage`，失败摘掉底图层、给 warn toast，§7.6）；
//! 3. **守卫**：VM 按值比较，与上次应用的那一套相同就不动（热帧每秒数帧，皮肤只在分片换时变）。设置页拖动 /
//!    取色的本地预览（[`apply_preview`]）因此不会被下一帧盖回去（IR-E-18）；
//! 4. **缓存**：每次真正注入后写 `hm.skin.vars` / `hm.skin.meta`（内容没变不写，TS `writeLocal`）——两种构建同源
//!    共用，[`prime_from_cache`]（TS `primeSkinFromCache`）首屏前铺上次生效的 token，避免换肤后重启闪一帧默认色；
//! 5. **回退开关** `hm.skin.enabled = "false"` 时完全不注入（§9.5）。
//!
//! 设置页皮肤编辑器（`pages::settings::skin`）用 `hm_contract::skin` 纯函数（与宿主同一份引擎）现算主窗那一套
//! `SkinVM`，经 [`apply_preview`] 走同一条注入路径；预览没落盘就离开控件时 [`reapply`] 扳回宿主那一套；
//! 「全部重置外观」先 [`clear`]。系统深浅色的信号由 [`prefers_light`] / [`prefers_light_now`] 读（编辑器派生
//! `auto` 基底时要用）。帧里没有 `skin` 时不注入，界面停在首屏预写 / tokens.css 静态默认值。
//!
//! 两个注入点（WASM 批 4 起，w4-shell）：主窗 [`install`]（取 `main` / `autoLight.main`，底图失败给 warn toast）与悬浮层 /
//! 独立面板窗 [`install_with`]`(…, `[`overlay_vm`]`, …)`（取 `overlay` / `autoLight.overlay`；那一套带 `panelAlpha`，注入时另写
//! `--panel-alpha`，TS `injectSkinVM`；底图失败不提示——TS 悬浮层没注册 `onSkinImageFailed`）。缓存 `hm.skin.vars` /
//! `hm.skin.meta` 两边共用同一对键（TS 同口径：各宿主写的都是本窗口刚注入的那一套，悬浮层不调首屏预写）。

use std::cell::{Cell, RefCell};

use hm_contract::jsfmt::utf16_len;
use hm_contract::skin::{SkinFrameVM, SkinTone, SkinVM};
use hm_contract::types::{SkinClassScheme, SkinSemanticScheme};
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
/// 缓存值长度上限（同 TS：防被篡改的 localStorage 注入超长 CSS）。按 UTF-16 码元计，同宿主口径与 `boot.js` 的
/// `value.length`：满是 emoji 的值两侧判定一致。
const MAX_VAR_VALUE_LEN: usize = 200;
/// 底图令牌（宿主产出 `none` 或 `url("<src>")`）
const PANEL_IMAGE: &str = "--hm-panel-image";
/// [`write_local`] 的两个槽位
const VARS_SLOT: usize = 0;
const META_SLOT: usize = 1;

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
                if is_skin_var_name(&k) && utf16_len(&s) <= MAX_VAR_VALUE_LEN =>
            {
                Some((k, s))
            }
            _ => None,
        })
        .collect()
}

/// `hm.skin.meta` 缓存：上次注入时记下的**真实底色**明暗（IR-E-06，不是名义 `skinBase`）与职业色方案。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CachedMeta {
    pub tone: Option<SkinTone>,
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
                SkinTone::Light
            } else {
                SkinTone::Dark
            }
        });
    let class_frame = meta.get("classScheme").and_then(serde_json::Value::as_str) == Some("frame");
    CachedMeta { tone, class_frame }
}

/// `hm.skin.meta` 的写法（TS `JSON.stringify({ base, classScheme })`；两个值都是固定标识符，不用转义）。
pub fn cached_meta_json(vm: &SkinVM) -> String {
    let base = if vm.base == SkinTone::Light {
        "light"
    } else {
        "dark"
    };
    format!(
        r#"{{"base":"{base}","classScheme":"{}"}}"#,
        class_scheme_attr(vm.class_scheme)
    )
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

/// 主窗该用的那一套：基底「跟随系统」且系统偏好浅色时是 `autoLight.main`，其余是 `main`（宿主口径见
/// `hm_contract::skin::SkinFrameVM`：`main` / `overlay` 是系统深色那两套，`autoLight` 只在 auto 基底时给）。
pub fn main_vm(frame: &SkinFrameVM, prefers_light: bool) -> &SkinVM {
    match &frame.auto_light {
        Some(light) if prefers_light => &light.main,
        _ => &frame.main,
    }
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

/// 换一批 token 时要删掉的键：上一批里这次不再出现的（同 TS `applySkin`）。
pub fn stale_keys(last: &[String], next: impl Fn(&str) -> bool) -> Vec<String> {
    last.iter().filter(|k| !next(k.as_str())).cloned().collect()
}

/* ───────────────────────── 底图地址的宿主改写（TS `shared/bridge.ts`） ───────────────────────── */

/// `url("…")` 里的地址（TS `hostBgImageCss` 的 `/^url\("(.*)"\)$/`：`.` 不匹配换行类字符）；不是这个形状或地址为空
/// 时 `None`。
pub fn css_url_src(value: &str) -> Option<&str> {
    let src = value.trim().strip_prefix("url(\"")?.strip_suffix("\")")?;
    let line_break = src.contains(['\n', '\r', '\u{2028}', '\u{2029}']);
    (!src.is_empty() && !line_break).then_some(src)
}

/// 内置纹理 `asset:<名>`（TS `/^asset:([A-Za-z0-9._-]{1,64})$/`）→ 名字。
pub fn asset_name(src: &str) -> Option<&str> {
    let name = src.strip_prefix("asset:")?;
    let ok = (1..=64).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'));
    ok.then_some(name)
}

/// `new URL('assets/skins/<名>', document.baseURI).href`（D2-26：随包纹理映射成与页面同源的绝对地址）。名字只含
/// `[A-Za-z0-9._-]`，不涉编码；按相对路径解析即「去掉查询串 / 片段 → 截到最后一个 `/`」，主机后没有路径时补 `/`。
pub fn asset_url(base_uri: &str, name: &str) -> String {
    let end = base_uri.find(['?', '#']).unwrap_or(base_uri.len());
    let base = &base_uri[..end];
    let dir = match base.find("://") {
        Some(i) => match base[i + 3..].rfind('/') {
            Some(j) => &base[..i + 3 + j + 1],
            None => return format!("{base}/assets/skins/{name}"),
        },
        None => base.rfind('/').map_or("", |j| &base[..=j]),
    };
    format!("{dir}assets/skins/{name}")
}

/// `file:///…` → 资产协议收的文件系统路径（TS `filePathFromFileUrl`）：去掉 `file://`、去掉 Windows 盘符前多余的
/// `/`、按 `decodeURIComponent` 百分号解码（`jsfmt::percent_decode`）；非法百分号序列原样交出去（让资产协议自己 404）。
pub fn file_path_from_file_url(url: &str) -> String {
    let mut path = url.strip_prefix("file://").unwrap_or(url);
    let b = path.as_bytes();
    if b.len() >= 3 && b[0] == b'/' && b[1].is_ascii_alphabetic() && b[2] == b':' {
        path = &path[1..];
    }
    hm_contract::jsfmt::percent_decode(path).unwrap_or_else(|| path.to_owned())
}

fn document_base_uri() -> Option<String> {
    web_sys::window()?.document()?.base_uri().ok().flatten()
}

/// `window.__TAURI__.core.convertFileSrc(path)`（缺省协议 `asset`）；没有宿主时 `None`。
fn convert_file_src(path: &str) -> Option<String> {
    let win = web_sys::window()?;
    let tauri = js_sys::Reflect::get(&win, &JsValue::from_str("__TAURI__"))
        .ok()
        .filter(JsValue::is_object)?;
    let core = js_sys::Reflect::get(&tauri, &JsValue::from_str("core"))
        .ok()
        .filter(JsValue::is_object)?;
    let convert: js_sys::Function =
        js_sys::Reflect::get(&core, &JsValue::from_str("convertFileSrc"))
            .ok()?
            .dyn_into()
            .ok()?;
    convert
        .call1(&core, &JsValue::from_str(path))
        .ok()?
        .as_string()
}

/// 皮肤底图的 CSS 值按宿主改写（TS `hostBgImageCss`）：宿主产出的恒是 `none` 或 `url("<src>")`，`<src>` 只有三种——
/// 内置纹理 `asset:xxx.jpg`（换成页面同源的绝对地址）、用户选图 `file://…`（Tauri 的 webview 不放行 `file://`，换成
/// `convertFileSrc` 的资产协议地址；无宿主时原样）、小体积 `data:`（原样）。设置页底图缩略图也走这里
/// （`url("<src>")` 包一层再调）。
pub(crate) fn host_bg_image_css(value: &str) -> String {
    let Some(src) = css_url_src(value) else {
        return value.to_owned();
    };
    if let Some(name) = asset_name(src) {
        if let Some(base) = document_base_uri() {
            return format!("url(\"{}\")", asset_url(&base, name));
        }
    }
    if !src.starts_with("file://") {
        return value.to_owned();
    }
    match convert_file_src(&file_path_from_file_url(src)) {
        Some(url) => format!("url(\"{url}\")"),
        None => value.to_owned(),
    }
}

/* ───────────────────────── 注入（DOM） ───────────────────────── */

thread_local! {
    /// 上一次注入的键集合
    static LAST_KEYS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    /// 探测过的底图地址（TS `probedUrl`）：同一地址只探一次，换了地址旧探测的失败回调作废
    static PROBED_URL: RefCell<String> = const { RefCell::new(String::new()) };
    /// 最近一次应用的宿主那一套（按值守卫；设置页预览没落盘时据此扳回）
    static HOST_VM: RefCell<Option<SkinVM>> = const { RefCell::new(None) };
    /// 本窗口最近写进 / 读到的缓存值（TS `localMemo`：localStorage 是同步 IO，内容没变不写）
    static CACHE_MEMO: RefCell<[Option<String>; 2]> = const { RefCell::new([None, None]) };
    /// 系统是否偏好浅色（[`install`] 挂 `matchMedia` 监听；设置页派生 `auto` 基底时也读）
    static SCHEME: ArcRwSignal<bool> = ArcRwSignal::new(false);
    /// 底图失败 toast 的取词句柄（[`install`] 时记下，主窗根上建的，整个会话有效）
    static TR: Cell<Option<Tr>> = const { Cell::new(None) };
    /// 底图加载失败时的提示（主窗 [`install`] 挂 warn toast；悬浮层不挂，toast 代码不进悬浮层包）
    static ON_IMAGE_FAILED: Cell<Option<fn()>> = const { Cell::new(None) };
}

fn root() -> Option<web_sys::HtmlElement> {
    web_sys::window()?
        .document()?
        .document_element()?
        .dyn_into::<web_sys::HtmlElement>()
        .ok()
}

fn body() -> Option<web_sys::HtmlElement> {
    web_sys::window()?.document()?.body()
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

/// 底图层的开关类（主窗 `body::before/::after` 由它驱动；TS `toggleBgImage`）。
fn toggle_bg_image(on: bool) {
    if let Some(body) = body() {
        let _toggled = body.class_list().toggle_with_force("has-bg-image", on);
    }
}

/// 内容变化才写（TS `writeLocal`）：先比本窗口记下的值（没有就读一次 localStorage），相同只记下；写失败（隐私模式 /
/// 配额满）不记——缓存只是防闪色的优化，失败不影响功能。
fn write_local(slot: usize, key: &str, value: &str) {
    let known = CACHE_MEMO
        .with_borrow(|memo| memo[slot].clone())
        .or_else(|| bridge::storage_get(key));
    if known.as_deref() != Some(value) && !bridge::storage_set(key, value) {
        return;
    }
    CACHE_MEMO.with_borrow_mut(|memo| memo[slot] = Some(value.to_owned()));
}

/// 逐键写 `--hm-*`，并清掉上一批里这次不再出现的键（TS `applySkin`）。
fn write_vars(root: &web_sys::HtmlElement, vars: &hm_contract::skin::SkinVars) {
    LAST_KEYS.with_borrow_mut(|last| write_scoped_vars(root, vars, last));
}

/// 令牌表的副本，底图地址已按宿主改写（[`host_bg_image_css`]）：注入与设置页预览各改写一次再交给 [`write_scoped_vars`]。
pub(crate) fn with_host_bg_image(
    vars: &hm_contract::skin::SkinVars,
) -> hm_contract::skin::SkinVars {
    let mut vars = vars.clone();
    if let Some(image) = vars.get_mut(PANEL_IMAGE) {
        *image = host_bg_image_css(image);
    }
    vars
}

/// 向一个区域原样写一份令牌表（底图地址先经 [`with_host_bg_image`]）；不改页面皮肤、缓存或底图探测状态。
pub(crate) fn write_scoped_vars(
    root: &web_sys::HtmlElement,
    vars: &hm_contract::skin::SkinVars,
    last: &mut Vec<String>,
) {
    let style = root.style();
    for key in stale_keys(last, |k| vars.contains_key(k)) {
        let _removed = style.remove_property(&key);
    }
    for (key, value) in vars {
        if let Err(err) = style.set_property(key, value) {
            leptos::logging::warn!("[hm-ui] setProperty {key} 失败：{err:?}");
        }
    }
    *last = vars.keys().cloned().collect();
}

/// 写一套 VM（宿主的或设置页现算的预览）：宿主属性 → 令牌表 → 底图层与探测 → 缓存（TS `applySkinFromSettings`
/// 主窗分支的顺序）。
fn apply_vm(vm: &SkinVM) {
    if !skin_enabled() {
        return;
    }
    let Some(root) = root() else {
        return;
    };
    set_attr(
        &root,
        "data-base",
        (vm.base == SkinTone::Light).then_some("light"),
    );
    set_attr(
        &root,
        "data-tile-tone",
        (vm.tile_tone == SkinTone::Light).then_some("light"),
    );
    set_attr(
        &root,
        "data-class-scheme",
        Some(class_scheme_attr(vm.class_scheme)),
    );
    set_attr(
        &root,
        "data-semantic-scheme",
        Some(semantic_scheme_attr(vm.semantic_scheme)),
    );
    let vars = with_host_bg_image(&vm.css_vars);
    write_vars(&root, &vars);
    // 悬浮层 / 独立面板窗那一套才有（§7.7 预设钳制后的面板不透明度）；主窗的 VM 不带
    if let Some(alpha) = vm.panel_alpha {
        if let Err(err) = root
            .style()
            .set_property("--panel-alpha", &crate::pages::js_num(alpha))
        {
            leptos::logging::warn!("[hm-ui] setProperty --panel-alpha 失败：{err:?}");
        }
    }
    let image = vars.get(PANEL_IMAGE).map_or("none", String::as_str);
    toggle_bg_image(image != "none");
    if image != "none" {
        probe_bg_image(image);
    }
    if let Ok(json) = serde_json::to_string(&vars) {
        write_local(VARS_SLOT, CACHE_KEY, &json);
    }
    write_local(META_SLOT, CACHE_META_KEY, &cached_meta_json(vm));
}

/// 设置页的本地预览（拖动 / 取色 / 选预设 / 高级层落盘前后，TS `applyLiveSkin`）：与宿主那一套走同一条注入路径，
/// 但不记作宿主那一套——宿主随后回流的 VM 照常按值比较后应用。
pub(crate) fn apply_preview(vm: &SkinVM) {
    apply_vm(vm);
}

/// 预览没落盘就离开控件（取色框按了取消等）：扳回最近一次应用的宿主那一套。
pub(crate) fn reapply() {
    if let Some(vm) = HOST_VM.with_borrow(Clone::clone) {
        apply_vm(&vm);
    }
}

/// 「全部重置外观」用（TS `clearSkin`）：把注入痕迹清干净，回到 tokens.css 静态默认；缓存 `hm.skin.vars` 写空。
///
/// 守卫里记的宿主那一套**不清**：重置写回之前的热帧带的仍是旧 VM，清了会被当成「变了」整套写回、闪一下旧皮肤
/// （TS 清 `lastLoopFp` 后正是如此）；写回失败由编辑器调 [`reapply`] 扳回。
pub(crate) fn clear() {
    let Some(root) = root() else {
        return;
    };
    let style = root.style();
    LAST_KEYS.with_borrow_mut(|last| {
        for key in last.drain(..) {
            let _removed = style.remove_property(&key);
        }
    });
    for name in [
        "data-base",
        "data-tile-tone",
        "data-class-scheme",
        "data-semantic-scheme",
    ] {
        set_attr(&root, name, None);
    }
    let _removed = style.remove_property("color-scheme");
    if let Some(body) = body() {
        let _removed = body.style().remove_property("color-scheme");
    }
    toggle_bg_image(false);
    write_local(VARS_SLOT, CACHE_KEY, "");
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
    if meta.tone == Some(SkinTone::Light) {
        set_attr(&root, "data-base", Some("light"));
        let _ok = style.set_property("color-scheme", "light");
    }
    if meta.class_frame {
        set_attr(&root, "data-class-scheme", Some("frame"));
    }
}

/// 底图加载失败（TS `probeBgImage` 的 `onerror`）：摘掉底图层、`--hm-panel-image` 写 `none`（§7.6 回退纯色）。
fn drop_bg_image() {
    toggle_bg_image(false);
    if let Some(root) = root() {
        let _set = root.style().set_property(PANEL_IMAGE, "none");
    }
}

/// 探测底图能不能真的加载（TS `probeBgImage`）：离屏 `<img>` 设 `src`，`onerror` 时回退纯色并给 warn toast
/// （TS `app.ts` 的 `onSkinImageFailed`）。同一地址只探一次；回调到时地址已换就作废。
fn probe_bg_image(css_value: &str) {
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
        if let Some(on_failed) = ON_IMAGE_FAILED.get() {
            on_failed();
        }
    })
    .into_js_value();
    let _hooked = js_sys::Reflect::set(&img, &JsValue::from_str("onerror"), &on_error);
    if let Err(err) = img.set_attribute("src", &url) {
        leptos::logging::warn!("[hm-ui] 底图探测失败：{err:?}");
    }
}

/// 系统浅色偏好的媒体查询。
const LIGHT_QUERY: &str = "(prefers-color-scheme: light)";

/// `matchMedia(query)`。
fn media_query(query: &str) -> Option<JsValue> {
    let win: JsValue = web_sys::window()?.into();
    let args = Array::new();
    args.push(&JsValue::from_str(query));
    bridge::call_js_method(&win, "matchMedia", &args).ok()
}

/// 系统此刻是否偏好浅色（取不到按深色，同 TS `prefersLightScheme`）。
fn media_prefers_light() -> bool {
    media_query(LIGHT_QUERY)
        .and_then(|mql| js_sys::Reflect::get(&mql, &JsValue::from_str("matches")).ok())
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
}

/// 媒体查询结果翻转时回调（`matchMedia(query)` 的 `change`，监听与页面同寿）：系统深浅色（`skinBase = auto` 靠它跟随，
/// 同 TS `onSystemSchemeChange`）；悬浮层的强制配色开关（量宽换代，`overlay/mod.rs`）。
pub(crate) fn on_media_change(query: &str, cb: impl Fn() + 'static) {
    let Some(mql) = media_query(query) else {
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

/// 系统是否偏好浅色（**订阅**：在响应式闭包里读，切换系统深浅色时重算）。[`install`] 之前恒为 `false`。
pub(crate) fn prefers_light() -> bool {
    SCHEME.with(|s| s.get())
}

/// 系统是否偏好浅色（不订阅；事件回调 / 异步任务里用）。
pub(crate) fn prefers_light_now() -> bool {
    SCHEME.with(|s| s.get_untracked())
}

/// 主窗底图失败的 warn toast（TS `app.ts` 的 `onSkinImageFailed`）。
fn toast_image_failed() {
    if let Some(tr) = TR.get() {
        let text = tr
            .now()
            .text_or("skin.imageFailed", "Background image failed");
        feedback::toast(ToastKind::Warn, text);
    }
}

/// 两个注入点共用的接线：系统深浅色监听 + 「挑出的那一套与上次应用的不同才注入」的 Effect。`read` 把本窗口的皮肤分片
/// （有才调）借给回调——主窗直接从整帧借、不克隆分片（与 r12 起的行为相同）。
fn install_core(
    read: impl Fn(&mut dyn FnMut(&SkinFrameVM)) + 'static,
    pick: fn(&SkinFrameVM, bool) -> &SkinVM,
) {
    let scheme = SCHEME.with(Clone::clone);
    scheme.set(media_prefers_light());
    let writer = scheme.clone();
    on_media_change(LIGHT_QUERY, move || writer.set(media_prefers_light()));
    Effect::new(move |_| {
        let light = scheme.get();
        read(&mut |frame: &SkinFrameVM| {
            let vm = pick(frame, light);
            if HOST_VM.with_borrow(|last| last.as_ref() == Some(vm)) {
                return;
            }
            HOST_VM.with_borrow_mut(|last| *last = Some(vm.clone()));
            apply_vm(vm);
        });
    });
}

/// 主窗皮肤注入：宿主 `AppState.skin` 或系统深浅色变了、挑出的那一套与上次应用的不同才注入。须在响应式 Owner 下调用
/// （壳组件体内）。与 [`install_with`] 同一份接线（[`install_core`]），只是直接从整帧借分片（不克隆），并挂底图失败 toast。
pub fn install(state: StateSignal, tr: Tr) {
    TR.set(Some(tr));
    ON_IMAGE_FAILED.set(Some(toast_image_failed));
    install_core(
        move |apply: &mut dyn FnMut(&SkinFrameVM)| {
            state.with(|s| {
                if let Some(frame) = s.as_ref().and_then(|s| s.skin.as_ref()) {
                    apply(frame);
                }
            });
        },
        main_vm,
    );
}

/// 悬浮层 / 独立面板窗该用的那一套（同 [`main_vm`]，取 `overlay` / `autoLight.overlay`；独立面板窗与悬浮层同表）。
pub fn overlay_vm(frame: &SkinFrameVM, prefers_light: bool) -> &SkinVM {
    match &frame.auto_light {
        Some(light) if prefers_light => &light.overlay,
        _ => &frame.overlay,
    }
}

/// 通用注入（WASM-BRIEF-w4 §4.4）：`skin` 是本窗口的皮肤分片（悬浮层传子树 Memo，分片不变不通知）、`pick` 选主窗 / 悬浮层
/// 那一套。底图失败不提示（悬浮层压在游戏上，没有 toast 宿主）；`tr` 只记下供本模块取词。须在响应式 Owner 下调用。
pub fn install_with(
    skin: Signal<Option<SkinFrameVM>>,
    pick: fn(&SkinFrameVM, bool) -> &SkinVM,
    tr: Tr,
) {
    TR.set(Some(tr));
    install_core(
        move |apply: &mut dyn FnMut(&SkinFrameVM)| {
            skin.with(|s| {
                if let Some(frame) = s.as_ref() {
                    apply(frame);
                }
            });
        },
        pick,
    );
}

/// 皮肤注入开着（`hm.skin.enabled` 不是 `"false"`）：悬浮层据此判本窗口有没有真注入 `--panel-alpha`（`data-halo`）。
pub(crate) fn enabled() -> bool {
    skin_enabled()
}

#[cfg(test)]
mod tests {
    use hm_contract::skin::SkinHostsVM;

    use super::*;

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

    /// 首屏预写的 token 白名单与值长上限与 `boot.js` 读同一份向量（`boot-vectors.json` 的 `skinVars` 段；JS 一侧由
    /// hm-browser cascade-smoke（`smoke/tsport_b.rs`）在 Chromium 里跑产物 boot.js）。值长按 UTF-16 码元计，同宿主口径。
    #[test]
    fn cached_vars_follow_the_shared_boot_vectors() {
        let all: serde_json::Value =
            serde_json::from_str(include_str!("../boot-vectors.json")).expect("向量是 JSON");
        let vectors = all["skinVars"].as_array().expect("skinVars 段是数组");
        let mut cache = serde_json::Map::new();
        for v in vectors {
            let key = v["key"].as_str().expect("key 是字符串");
            let value = match (v["repeat"].as_str(), v["times"].as_u64()) {
                (Some(unit), Some(n)) => {
                    serde_json::Value::String(unit.repeat(usize::try_from(n).expect("times")))
                }
                _ => v["value"].clone(),
            };
            assert!(
                cache.insert(key.to_owned(), value).is_none(),
                "键重复：{key}"
            );
        }
        let kept: Vec<String> = sanitize_cached_vars(&serde_json::Value::Object(cache).to_string())
            .into_iter()
            .map(|(k, _)| k)
            .collect();
        for v in vectors {
            let key = v["key"].as_str().unwrap_or_default();
            let want = v["primed"].as_bool().expect("primed 是布尔");
            assert_eq!(kept.iter().any(|k| k == key), want, "{v}");
        }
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

    /// 首屏预写在 `boot.js`（wasm 下载前）与 [`prime_from_cache`] 各一份：两边读同一对缓存键与回退开关，token 白名单与
    /// 值长上限同一口径。
    #[test]
    fn boot_js_primes_from_the_same_cache() {
        const BOOT_JS: &str = include_str!("../boot.js");
        for key in [ENABLED_KEY, CACHE_KEY, CACHE_META_KEY] {
            assert!(
                BOOT_JS.contains(&format!("localStorage.getItem('{key}')")),
                "{key}"
            );
        }
        assert!(BOOT_JS.contains("/^--hm-[a-z0-9-]+$/.test(key)"));
        assert!(BOOT_JS.contains(&format!("value.length <= {MAX_VAR_VALUE_LEN}")));
    }

    #[test]
    fn cached_meta_reads_true_surface_tone() {
        assert_eq!(
            parse_cached_meta(r#"{"base":"light"}"#).tone,
            Some(SkinTone::Light)
        );
        assert_eq!(
            parse_cached_meta(r#"{"base":"dark"}"#).tone,
            Some(SkinTone::Dark)
        );
        assert_eq!(parse_cached_meta("{}").tone, None);
        assert_eq!(parse_cached_meta("garbage").tone, None);
    }

    /// NEW-hmui-b1-11：首屏预写认 meta 里的 `classScheme: frame`（TS `primeSkinFromCache`），其余值不挂。
    #[test]
    fn cached_meta_reads_frame_class_scheme() {
        let meta = parse_cached_meta(r#"{"base":"dark","classScheme":"frame"}"#);
        assert!(meta.class_frame);
        assert_eq!(meta.tone, Some(SkinTone::Dark));
        assert!(!parse_cached_meta(r#"{"classScheme":"wow"}"#).class_frame);
        assert!(!parse_cached_meta("{}").class_frame);
        assert!(!parse_cached_meta("garbage").class_frame);
    }

    /// 写进缓存的 meta 与 TS `JSON.stringify({ base, classScheme })` 同字节，且首屏预写读得回来。
    #[test]
    fn cached_meta_json_round_trips() {
        let vm = SkinVM {
            base: SkinTone::Light,
            class_scheme: SkinClassScheme::Frame,
            ..SkinVM::default()
        };
        let json = cached_meta_json(&vm);
        assert_eq!(json, r#"{"base":"light","classScheme":"frame"}"#);
        let meta = parse_cached_meta(&json);
        assert_eq!(meta.tone, Some(SkinTone::Light));
        assert!(meta.class_frame);
        assert_eq!(
            cached_meta_json(&SkinVM::default()),
            r#"{"base":"dark","classScheme":"wow"}"#
        );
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

    fn vm_with_accent(accent: &str) -> SkinVM {
        let mut vm = SkinVM::default();
        vm.css_vars
            .insert("--hm-accent".to_owned(), accent.to_owned());
        vm
    }

    /// 主窗挑哪一套：只有「系统偏好浅色 + 宿主给了 autoLight（基底 auto）」才取浅色那套。
    #[test]
    fn main_vm_takes_auto_light_only_when_system_is_light() {
        let fixed = SkinFrameVM {
            main: vm_with_accent("#111111"),
            overlay: vm_with_accent("#222222"),
            auto_light: None,
        };
        assert_eq!(
            main_vm(&fixed, true),
            &fixed.main,
            "非 auto 基底没有 autoLight"
        );
        assert_eq!(main_vm(&fixed, false), &fixed.main);
        let auto = SkinFrameVM {
            auto_light: Some(SkinHostsVM {
                main: vm_with_accent("#333333"),
                overlay: vm_with_accent("#444444"),
            }),
            ..fixed.clone()
        };
        assert_eq!(main_vm(&auto, false), &auto.main, "系统深色用 main");
        assert_eq!(
            main_vm(&auto, true)
                .css_vars
                .get("--hm-accent")
                .map(String::as_str),
            Some("#333333"),
            "系统浅色用 autoLight.main，不是悬浮层那套"
        );
    }

    /// 悬浮层挑哪一套：同主窗口径，但取 `overlay` / `autoLight.overlay`。
    #[test]
    fn overlay_vm_takes_overlay_sets() {
        let fixed = SkinFrameVM {
            main: vm_with_accent("#111111"),
            overlay: vm_with_accent("#222222"),
            auto_light: None,
        };
        assert_eq!(overlay_vm(&fixed, true), &fixed.overlay);
        assert_eq!(overlay_vm(&fixed, false), &fixed.overlay);
        let auto = SkinFrameVM {
            auto_light: Some(SkinHostsVM {
                main: vm_with_accent("#333333"),
                overlay: vm_with_accent("#444444"),
            }),
            ..fixed.clone()
        };
        assert_eq!(overlay_vm(&auto, false), &auto.overlay);
        assert_eq!(
            overlay_vm(&auto, true)
                .css_vars
                .get("--hm-accent")
                .map(String::as_str),
            Some("#444444")
        );
    }

    #[test]
    fn stale_keys_are_previous_minus_next() {
        let last = vec!["--hm-a".to_owned(), "--hm-b".to_owned()];
        assert_eq!(
            stale_keys(&last, |k| k == "--hm-b"),
            vec!["--hm-a".to_owned()]
        );
    }

    /// TS `hostBgImageCss` 的 `/^url\("(.*)"\)$/`：只认双引号的 `url("…")`，空地址与跨行不算。
    #[test]
    fn css_url_src_matches_ts_regex() {
        assert_eq!(css_url_src(r#"url("asset:a.jpg")"#), Some("asset:a.jpg"));
        assert_eq!(
            css_url_src(r#" url("file:///C:/x.png") "#),
            Some("file:///C:/x.png")
        );
        assert_eq!(css_url_src(r#"url("")"#), None);
        assert_eq!(css_url_src(r#"url(")"#), None);
        assert_eq!(css_url_src("url('a.png')"), None);
        assert_eq!(css_url_src("none"), None);
        assert_eq!(css_url_src("url(\"a\nb\")"), None);
    }

    /// TS `/^asset:([A-Za-z0-9._-]{1,64})$/`。
    #[test]
    fn asset_name_whitelist() {
        assert_eq!(asset_name("asset:paper-01.jpg"), Some("paper-01.jpg"));
        assert_eq!(asset_name("asset:"), None);
        assert_eq!(asset_name("asset:a/b.jpg"), None);
        assert_eq!(asset_name(&format!("asset:{}", "a".repeat(65))), None);
        assert_eq!(asset_name("file:///x.jpg"), None);
    }

    /// `new URL('assets/skins/x', base).href` 的几种基址。
    #[test]
    fn asset_url_resolves_like_url_constructor() {
        assert_eq!(
            asset_url("http://tauri.localhost/index.html", "a.jpg"),
            "http://tauri.localhost/assets/skins/a.jpg"
        );
        assert_eq!(
            asset_url("tauri://localhost/", "a.jpg"),
            "tauri://localhost/assets/skins/a.jpg"
        );
        assert_eq!(
            asset_url("tauri://localhost", "a.jpg"),
            "tauri://localhost/assets/skins/a.jpg"
        );
        assert_eq!(
            asset_url("http://127.0.0.1:8080/d2/index.html?page=main#x", "a.jpg"),
            "http://127.0.0.1:8080/d2/assets/skins/a.jpg"
        );
    }

    /// TS `filePathFromFileUrl`：去盘符前的 `/`、百分号解码；非法序列原样。
    #[test]
    fn file_path_from_file_url_matches_ts() {
        assert_eq!(
            file_path_from_file_url("file:///C:/Users/a%20b/skins/bg.png"),
            "C:/Users/a b/skins/bg.png"
        );
        assert_eq!(
            file_path_from_file_url("file:///home/u/%E7%9A%AE.png"),
            "/home/u/皮.png"
        );
        assert_eq!(file_path_from_file_url("file:///x/%zz.png"), "/x/%zz.png");
        assert_eq!(file_path_from_file_url("file:///x/%E7.png"), "/x/%E7.png");
        assert_eq!(file_path_from_file_url("file:///x/%+F.png"), "/x/%+F.png");
    }
}
