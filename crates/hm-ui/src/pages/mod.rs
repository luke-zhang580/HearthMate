//! 主窗页面（WASM 批 1，w1-pages；台账 `ir2/raw/C.md` §1.1 M-03 / M-07 / M-10）：
//!
//! - [`deck`]：M-03 实时卡组页（对照 `src/renderer/src/appDeck.ts` + `appDeckLib.ts` 的 `renderDeckMatchup`）；
//! - [`arena`]：M-07 竞技场页（对照 `src/renderer/src/appArena.ts`）；
//! - [`share`]：M-10 分享图（对照 `src/renderer/src/appMatches/share.ts`；入口是战绩页页头的分享按钮）；
//! - [`matches`]：M-06 战绩页（WASM 批 2，对照 `src/renderer/src/appMatches.ts` + `appMatches/*.ts`）；
//! - [`analysis_cache`]：卡组页与卡组库页共用的分析 / 战绩统计缓存（TS `appDeckLib.ts` 的模块级 Map）；
//! - [`counter_pending`]：计数器表「待确认写入层」的窗口级存储（TS `settingsCounters.ts` 的模块级 Map，首启 / 设置页共用）。
//!
//! DOM 结构与类名对照 TS 页 1:1（验收靠 D2 截图对拍），样式表原样复用。数据只读 `AppCtx.state` 与经
//! `bridge::cmd` 拉取的类型化回包；宿主缺的字段集中在各页的「宿主读点」小节，缺口清单见交付报告。
//!
//! 本文件放三页共用的小件：JS 数字口径（`String(n)` / `toFixed` / `Math.round`）、胜率色阶、取词辅助、
//! 主窗小构件（chip / badge / note / metric / 职业 tile / 法力曲线，对照 `appDeckLib.ts` 的 `mk*`）、
//! 焦点 / 滚动 / 深链、卡图小图地址。

pub mod analysis_cache;
pub mod arena;
pub mod builder;
pub mod counter_pending;
pub mod deck;
pub mod decklib;
pub mod matches;
pub mod onboarding;
// 分享图入口在战绩页（批 2 接上 `build_share_image`）；只剩确实无生产调用的项各自带 expect
pub mod share;
pub mod status_page;

// 壳（w1-shell `app/shell.rs`）按全路径 `pages::deck::DeckPage` / `pages::arena::ArenaPage` 路由，这里不再重导出

use leptos::prelude::*;
use serde::Serialize;
use wasm_bindgen::{JsCast, JsValue};

use crate::app::{AppCtx, Tab};
use crate::i18n::Tr;

/* ───────────────────────── IPC 入参 ───────────────────────── */

/// 无参命令的入参：序列化成 `{}`（与 TS `ipcArgs(channel, [])` 同形）。
#[derive(Debug, Serialize)]
pub(crate) struct NoArgs {}

/* ───────────────────────── JS 数字口径 ───────────────────────── */

/// JS `String(n)`：整数不带 `.0`、小数取最短往返表示（Rust `f64` 的 `Display` 同口径）；
/// `-0` 写 `0`，非有限值照 JS 写 `NaN` / `Infinity`。
pub(crate) fn js_num(x: f64) -> String {
    if x.is_nan() {
        return "NaN".to_owned();
    }
    if x.is_infinite() {
        return if x > 0.0 { "Infinity" } else { "-Infinity" }.to_owned();
    }
    if x == 0.0 {
        return "0".to_owned();
    }
    format!("{x}")
}

/// JS `Math.round`：恰好一半时朝 +∞（`Math.round(-2.5) === -2`；Rust `round` 是远离 0）。
pub(crate) fn js_round(x: f64) -> f64 {
    if !x.is_finite() {
        return x;
    }
    let floor = x.floor();
    if x - floor >= 0.5 {
        floor + 1.0
    } else {
        floor
    }
}

/// JS `Number.prototype.toFixed(digits)`。
///
/// 与 Rust `format!("{:.N}")` 只差在**恰好一半**：两者都按二进制值的精确十进制展开取最近，但平局时
/// JS 取绝对值更大的那个（`(0.25).toFixed(1) === "0.3"`），Rust 取偶数（`"0.2"`）。平局只在
/// `|x|·10^d` 精确等于 `k + 0.5` 时出现——乘法用 `mul_add` 验证无舍入，避免把 `0.35`（实为
/// 0.34999…）这类「浮点乘出来恰好 .5」的值误判为平局。
pub(crate) fn to_fixed(x: f64, digits: u32) -> String {
    if !x.is_finite() {
        return js_num(x);
    }
    let d = digits as usize;
    let abs = x.abs();
    let scale = 10_f64.powi(digits as i32);
    let scaled = abs * scale;
    let exact = abs.mul_add(scale, -scaled) == 0.0;
    let body = if exact && (scaled - scaled.floor()) == 0.5 {
        format!("{:.*}", d, (scaled.floor() + 1.0) / scale)
    } else {
        format!("{abs:.d$}")
    };
    // JS 对负数先取绝对值再补 `-`；舍入后为 0 的负数也保留符号（`(-0.04).toFixed(1) === "-0.0"`），
    // 只有 `-0` 本身写 `0.0`
    if x < 0.0 {
        format!("-{body}")
    } else {
        body
    }
}

/* ───────────────────────── 宿主新字段的线上读法 ───────────────────────── */

/// 按线上 JSON 读一个宿主字段（w1-host 批 1 新增的 VM 字段一律经这里读）：字段的 Rust 类型（`Option<T>` /
/// 枚举 / 定长数组）由宿主定，这里只认线上形状，宿主改类型不必改页面；字段名对不上时编译报在读点上。
pub(crate) fn wire<T: Serialize>(value: &T) -> serde_json::Value {
    serde_json::to_value(value).unwrap_or(serde_json::Value::Null)
}

/// [`wire`] 读成非空字符串（枚举字面量 / 可选字符串）。
pub(crate) fn wire_str<T: Serialize>(value: &T) -> Option<String> {
    wire(value)
        .as_str()
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

/// 胜率色阶类名 → 形状类（宿主 `WrTone` 的线上字面量就是 CSS 类名：`wr-high` ▲ good / `wr-mid` ● neutral /
/// `wr-low` ▼ bad，同 `appDeckLib.ts` 的 `wrShapeClass`）。这是类名映射，不比阈值。
pub(crate) fn tone_shape(tone: &str) -> &'static str {
    match tone {
        "wr-high" => "good",
        "wr-low" => "bad",
        _ => "neutral",
    }
}

/* ───────────────────────── 胜率色阶（§3.6 / §3.8） ───────────────────────── */

/// 胜率色阶类（同 `shared/arena.ts` 的 `arenaOfferWrTone`）：≥56 高 / ≥45 中 / 其余低。
/// 只剩「本套对阵」分桶条在用（宿主的 `DeckStats.byOppRows` 合并后改读宿主色阶，见交付报告）。
pub(crate) fn wr_tone(wr: f64) -> &'static str {
    if wr >= 56.0 {
        "wr-high"
    } else if wr >= 45.0 {
        "wr-mid"
    } else {
        "wr-low"
    }
}

/// 胜率形状（同 `appDeckLib.ts` 的 `wrShapeClass`）：形状是主通道、颜色是副通道。
pub(crate) fn wr_shape(wr: f64) -> &'static str {
    match wr_tone(wr) {
        "wr-high" => "good",
        "wr-low" => "bad",
        _ => "neutral",
    }
}

/* ───────────────────────── 取词辅助 ───────────────────────── */

/// 主窗 `tEnum(prefix, raw)`（`shared/format.ts`）：raw 缺失写 `misc.unknown`；缺译写原文。
pub(crate) fn t_enum(tr: Tr, prefix: &str, raw: Option<&str>) -> String {
    match raw.filter(|r| !r.is_empty()) {
        Some(r) => tr.enum_or_empty(prefix, Some(r)),
        None => tr.t("misc.unknown")(),
    }
}

/// `tOr(key, fallback)`：字典里没有这个键（取词回显键名）时用回退文案。
pub(crate) fn t_or(tr: Tr, key: &str, fallback: String) -> String {
    let text = tr.get(key);
    if text == key {
        fallback
    } else {
        text
    }
}

/// `fmtPlural(key, n)`，n 可以是小数（赛季场均胜场）：整数走 `Tr::fmt_plural`（en 的 1 取 `.one`）；
/// 小数在 zh / en 都是 `other` 档（`Intl.PluralRules('en').select(2.7) === 'other'`），`{n}` 按 `String(n)` 写。
pub(crate) fn fmt_plural_num(tr: Tr, key: &str, n: f64, vars: &[(&str, &str)]) -> String {
    if n.is_finite() && n.fract() == 0.0 && n.abs() < 1e15 {
        return tr.fmt_plural(key, n as i64, vars);
    }
    let text = js_num(n);
    let mut all: Vec<(&str, &str)> = vec![("n", text.as_str())];
    all.extend_from_slice(vars);
    tr.fmt(key, &all)
}

/// 帧里的界面语言；无帧或空串时 `zh-CN`（同 TS `liveState()?.lang ?? 'zh-CN'`）。
pub(crate) fn lang_or_default(lang: &str) -> String {
    if lang.is_empty() {
        "zh-CN".to_owned()
    } else {
        lang.to_owned()
    }
}

/// JS 选项对象（`toLocaleString` 的 options）。
pub(crate) fn js_options(pairs: &[(&str, &str)]) -> js_sys::Object {
    let obj = js_sys::Object::new();
    for (k, v) in pairs {
        // Reflect::set 只在目标不是对象时失败，这里恒为新建的普通对象
        let _ = js_sys::Reflect::set(&obj, &JsValue::from_str(k), &JsValue::from_str(v));
    }
    obj
}

/// 主窗短时间（`shared/format.ts` 的 `fmtTime`：月/日 时:分，本地时区，`FMT_TIME_OPTS`）。
pub(crate) fn fmt_time(lang: &str, ts: i64) -> String {
    let date = js_sys::Date::new(&JsValue::from_f64(ts as f64));
    let opts = js_options(&[
        ("month", "numeric"),
        ("day", "numeric"),
        ("hour", "2-digit"),
        ("minute", "2-digit"),
    ]);
    String::from(date.to_locale_string(lang, &opts))
}

/* ───────────────────────── 焦点 / 滚动 / 深链 ───────────────────────── */

/// CSS 双引号串里的转义（`[data-x="…"]` 选择器用；`CSS.escape` 不在 web-sys 已开特性里）。
fn css_string_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '"' | '\\' => {
                out.push('\\');
                out.push(ch);
            }
            '\n' => out.push_str("\\a "),
            _ => out.push(ch),
        }
    }
    out
}

/// `[attr="value"]` 选择器。
pub(crate) fn attr_selector(attr: &str, value: &str) -> String {
    format!("[{attr}=\"{}\"]", css_string_escape(value))
}

/// 当前焦点元素的 `data-focus-key`（整块重建前记下，重建后按它找回；同 `shared/dom.ts` 的 `preserveFocus`）。
pub(crate) fn active_focus_key() -> Option<String> {
    let doc = web_sys::window()?.document()?;
    doc.active_element()?.get_attribute("data-focus-key")
}

/// 下一帧（重建已落到 DOM 之后）把焦点送回带同一 `data-focus-key` 的新节点。
pub(crate) fn refocus_later(key: String) {
    request_animation_frame(move || {
        let found = web_sys::window()
            .and_then(|w| w.document())
            .and_then(|d| {
                d.query_selector(&attr_selector("data-focus-key", &key))
                    .ok()
                    .flatten()
            })
            .and_then(|el| el.dyn_into::<web_sys::HtmlElement>().ok());
        if let Some(el) = found {
            // 失败只可能是节点已不可聚焦（被隐藏），与 TS `el.focus()` 静默失败同口径
            let _ = el.focus();
        }
    });
}

/// `el.scrollIntoView({ block })`（`ScrollIntoViewOptions` 不在 web-sys 已开特性里，经 Reflect 调）。
pub(crate) fn scroll_into_view(el: &web_sys::Element, block: &str) {
    let opts = js_options(&[("block", block)]);
    let func = js_sys::Reflect::get(el, &JsValue::from_str("scrollIntoView"))
        .ok()
        .and_then(|f| f.dyn_into::<js_sys::Function>().ok());
    if let Some(func) = func {
        let _ = func.call1(el, &opts);
    }
}

/// 下一帧把 `selector` 命中的第一个元素滚进视口。
pub(crate) fn scroll_to_later(selector: String, block: &'static str) {
    request_animation_frame(move || {
        let el = web_sys::window()
            .and_then(|w| w.document())
            .and_then(|d| d.query_selector(&selector).ok().flatten());
        if let Some(el) = el {
            scroll_into_view(&el, block);
        }
    });
}

/// 深链到设置页某一行（TS `ui/deepLink.ts` 的 `deepLinkSetting`）：经壳的 `crate::app::deep_link` 切页签，并把
/// 行 id 交给页签同步——上屏后滚到该行并高亮 1.2 s（命中宿主取最近的 `.setting-row / .kv / .fold / .card`）。
/// 行 id 收 `&str`：状态页的锚点来自宿主 VM（w2-ui-status）；空串 = 只切页签。
///
/// 设置页批 3 才迁：现在设置页是占位、找不到锚点，只切页签；折在 `<details>` 里的行先展开、普通模式下摘掉整组
/// `.hidden`（TS `revealSettingAnchor`）随设置页一起接到壳的 `highlight_anchor` 前面。
pub(crate) fn go_settings(ctx: AppCtx, row_id: &str) {
    let anchor = (!row_id.is_empty()).then(|| row_id.to_owned());
    crate::app::deep_link(ctx, Tab::Settings, anchor);
}

/* ───────────────────────── 卡图小图 ───────────────────────── */

/// 卡图小图（列表行背景 / `<img>` 回退链），口径照 `shared/cardArt.ts` + `renderer/shared/dom.ts`：
/// `card-art` 协议地址在前（宿主命中磁盘缓存即本地读），HearthstoneJSON 小图在后。
///
/// 与 `components::card_row`（w1-cards）的同名口径是同一份规则的两处落点，合并后收成一处。
pub(crate) mod art {
    use std::cell::OnceCell;

    use wasm_bindgen::{JsCast, JsValue};

    const DEFAULT_ORIGIN: &str = "card-art://localhost/";
    const HS_TILE_BASE: &str = "https://art.hearthstonejson.com/v1/tiles/";

    thread_local! {
        static ORIGIN: OnceCell<String> = const { OnceCell::new() };
    }

    /// 协议根 URL：`window.__TAURI__.core.convertFileSrc('', 'card-art')`（Windows 为
    /// `http://card-art.localhost/`，其余 `card-art://localhost/`）；无宿主时取后者（同 TS `setArtScheme`）。
    fn origin() -> String {
        ORIGIN.with(|cell| cell.get_or_init(detect_origin).clone())
    }

    fn detect_origin() -> String {
        let converted = web_sys::window()
            .and_then(|w| js_sys::Reflect::get(&w, &JsValue::from_str("__TAURI__")).ok())
            .filter(JsValue::is_object)
            .and_then(|t| js_sys::Reflect::get(&t, &JsValue::from_str("core")).ok())
            .filter(JsValue::is_object)
            .and_then(|core| {
                let func = js_sys::Reflect::get(&core, &JsValue::from_str("convertFileSrc"))
                    .ok()?
                    .dyn_into::<js_sys::Function>()
                    .ok()?;
                func.call2(
                    &core,
                    &JsValue::from_str(""),
                    &JsValue::from_str("card-art"),
                )
                .ok()?
                .as_string()
            });
        converted
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| DEFAULT_ORIGIN.to_owned())
    }

    /// cardId 白名单（`CARD_ID_RE = /^[A-Za-z0-9_]{1,64}$/`）。
    pub(crate) fn valid_card_id(id: &str) -> bool {
        (1..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
    }

    /// JS `encodeURIComponent`（非保留字符 `A-Z a-z 0-9 - _ . ! ~ * ' ( )` 原样，其余按 UTF-8 百分号编码）。
    pub(crate) fn encode_uri_component(s: &str) -> String {
        let mut out = String::with_capacity(s.len());
        for b in s.bytes() {
            let keep = b.is_ascii_alphanumeric()
                || matches!(
                    b,
                    b'-' | b'_' | b'.' | b'!' | b'~' | b'*' | b'\'' | b'(' | b')'
                );
            if keep {
                out.push(char::from(b));
            } else {
                out.push_str(&format!("%{b:02X}"));
            }
        }
        out
    }

    fn hs_tile_url(card_id: &str) -> String {
        format!("{HS_TILE_BASE}{}.png", encode_uri_component(card_id))
    }

    /// 小图回退链（`cardArtTileUrls`）：cardId 不过白名单时为空（拼不出合法地址）。
    pub(crate) fn tile_urls(card_id: &str) -> Vec<String> {
        let id = card_id.trim();
        if !valid_card_id(id) {
            return Vec::new();
        }
        vec![format!("{}tile/{id}.png", origin()), hs_tile_url(id)]
    }

    /// 行背景 CSS 值（`cardArtTileCss`）：合法 id 走协议，不合法退回 CDN 直连（双引号包裹防 `)` 截断）。
    pub(crate) fn tile_css(card_id: &str) -> String {
        let id = card_id.trim();
        if valid_card_id(id) {
            format!("url(\"{}tile/{id}.png\")", origin())
        } else {
            format!("url(\"{}\")", hs_tile_url(card_id))
        }
    }
}

/* ───────────────────────── 主窗小构件（appDeckLib.ts 的 mk*） ───────────────────────── */

/// `mkIcon(name, cls)`：`<svg class aria-hidden><use href="#name"/></svg>`。
pub(crate) fn icon(name: &str, cls: &'static str) -> impl IntoView {
    let href = format!("#{name}");
    view! {
        <svg class=cls aria-hidden="true">
            <use href=href></use>
        </svg>
    }
}

/// `.chip` 20px 小片；`extra` 传六态类（`sample` / `unknown` …）或空串。
pub(crate) fn chip(text: String, extra: &str) -> impl IntoView {
    let class = if extra.is_empty() {
        "chip".to_owned()
    } else {
        format!("chip {extra}")
    };
    view! { <span class=class>{text}</span> }
}

/// `.badge` 18px 胶囊；`tone` 走六态类。
pub(crate) fn badge(text: String, tone: &str) -> impl IntoView {
    let class = if tone.is_empty() {
        "badge".to_owned()
    } else {
        format!("badge {tone}")
    };
    view! { <span class=class>{text}</span> }
}

/// 职业 tile（`mkKlassTile`）：`klass-tile [md|sm]`，`data-klass` 取大写职业、缺省 NEUTRAL。
pub(crate) fn klass_tile(klass: Option<&str>, size: &'static str) -> impl IntoView {
    let class = if size.is_empty() {
        "klass-tile".to_owned()
    } else {
        format!("klass-tile {size}")
    };
    let data = klass
        .filter(|k| !k.is_empty())
        .unwrap_or("NEUTRAL")
        .to_ascii_uppercase();
    view! { <span class=class data-klass=data></span> }
}

/// `.note` 六态单行提示的色档。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NoteTone {
    Err,
    Info,
    Unknown,
}

impl NoteTone {
    fn class(self) -> &'static str {
        match self {
            Self::Err => "note err",
            Self::Info => "note info",
            Self::Unknown => "note unknown",
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Self::Err => "i-err-f",
            Self::Info => "i-info-f",
            Self::Unknown => "i-unknown",
        }
    }
}

/// `.note` 上挂的动作按钮：文案 + 点击回调（事件回调不要求 `Send`）。
pub(crate) type NoteAction = (String, Box<dyn Fn()>);

/// `mkNote(tone, text, act)`：16px 状态图标 + 文字，可挂一个 ghost 按钮。
pub(crate) fn note(tone: NoteTone, text: String, action: Option<NoteAction>) -> impl IntoView {
    note_classed(tone, text, action, "")
}

/// 同 [`note`]，`extra` 追加在 `.note.<tone>` 之后（TS 的 `note.classList.add(extra)`）。
pub(crate) fn note_classed(
    tone: NoteTone,
    text: String,
    action: Option<NoteAction>,
    extra: &'static str,
) -> impl IntoView {
    let class = if extra.is_empty() {
        tone.class().to_owned()
    } else {
        format!("{} {extra}", tone.class())
    };
    let button = action.map(|(label, on_click)| {
        view! {
            <button type="button" class="btn ghost" on:click=move |_| on_click()>
                <span>{label}</span>
            </button>
        }
    });
    view! {
        <p class=class>
            {icon(tone.icon(), "ic")}
            <span>{text}</span>
            {button}
        </p>
    }
}

/// `.metric.mini` 的数据（标签 / 值 / 副行 / 整格悬停说明）。
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct MetricModel {
    pub(crate) label: String,
    /// 空串 → `.value.empty` 写「—」
    pub(crate) value: String,
    pub(crate) sub: Option<String>,
    pub(crate) tip: Option<String>,
}

/// `mkMetric` + `setTip(box, tip)`。
pub(crate) fn metric(m: MetricModel) -> impl IntoView {
    let empty = m.value.is_empty();
    let value = if empty { "—".to_owned() } else { m.value };
    let sub = m.sub.map(|s| view! { <div class="sub">{s}</div> });
    view! {
        <div class="metric mini" data-tip=m.tip.clone() title=m.tip>
            <div class="label">{m.label}</div>
            <div class="value" class:empty=empty>{value}</div>
            {sub}
        </div>
    }
}

/// 法力曲线柱高百分比（`shared/overlay/geometry.ts` 的 `curveBarHeightPct`）。
pub(crate) fn curve_bar_height_pct(count: i64, max: i64) -> i64 {
    js_round(count as f64 / max.max(1) as f64 * 100.0) as i64
}

/// 8 桶标签：0–6 原样，7 为 `7+`（`curveBarLabel`）。
pub(crate) fn curve_bar_label(i: usize) -> String {
    if i == 7 {
        "7+".to_owned()
    } else {
        i.to_string()
    }
}

/// `mkCurveChart(curve, titleKey)`：`extra_class` 追加在 `.deck-analysis-curve` 之后（竞技场传 `arena-curve`）。
pub(crate) fn curve_chart(
    title: String,
    curve: &[i64],
    extra_class: &'static str,
) -> impl IntoView {
    let max = curve.iter().copied().max().unwrap_or(0).max(1);
    let class = if extra_class.is_empty() {
        "deck-analysis-curve".to_owned()
    } else {
        format!("deck-analysis-curve {extra_class}")
    };
    let cols = (0..8)
        .map(|i| {
            let n = curve.get(i).copied().unwrap_or(0);
            let label = curve_bar_label(i);
            let tip = format!("{label}: {n}");
            let top = if n > 0 { n.to_string() } else { String::new() };
            let height = format!("{}%", curve_bar_height_pct(n, max));
            view! {
                <div class="deck-analysis-bar-col" data-tip=tip.clone() title=tip>
                    <span class="deck-analysis-bar-lab">{top}</span>
                    <div class="deck-analysis-bar-track">
                        <div class="deck-analysis-bar" style:height=height></div>
                    </div>
                    <span class="deck-analysis-bar-lab">{label}</span>
                </div>
            }
        })
        .map(IntoAny::into_any)
        .collect_view();
    view! {
        <div class=class>
            <div class="deck-analysis-label">{title}</div>
            <div class="deck-analysis-bars">{cols}</div>
        </div>
    }
}

/// `setTipKv` 的两个属性值：`data-tip-kv` 的 JSON（`JSON.stringify([[k, v], …])`）与降级 `title`
/// （逐行 `k v`）。空表返回 `None`（TS 不写属性）。
pub(crate) fn tip_kv_attrs(rows: &[(String, String)]) -> Option<(String, String)> {
    if rows.is_empty() {
        return None;
    }
    let json = serde_json::to_string(rows).unwrap_or_default();
    let title = rows
        .iter()
        .map(|(k, v)| format!("{k} {v}"))
        .collect::<Vec<_>>()
        .join("\n");
    Some((json, title))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn js_num_matches_js_string_of_number() {
        assert_eq!(js_num(6.0), "6");
        assert_eq!(js_num(2.7), "2.7");
        assert_eq!(js_num(-0.0), "0");
        assert_eq!(js_num(55.25), "55.25");
        assert_eq!(js_num(f64::NAN), "NaN");
    }

    #[test]
    fn js_round_rounds_half_toward_positive_infinity() {
        assert_eq!(js_round(2.5), 3.0);
        assert_eq!(js_round(-2.5), -2.0);
        assert_eq!(js_round(61.4), 61.0);
        assert_eq!(js_round(61.5), 62.0);
    }

    #[test]
    fn to_fixed_breaks_exact_ties_like_js() {
        // 精确平局：JS 取绝对值更大者
        assert_eq!(to_fixed(0.25, 1), "0.3");
        assert_eq!(to_fixed(55.25, 1), "55.3");
        assert_eq!(to_fixed(-0.25, 1), "-0.3");
        assert_eq!(to_fixed(0.125, 2), "0.13");
        // 看似平局、实为二进制下略小：两边都舍
        assert_eq!(to_fixed(0.35, 1), "0.3");
        assert_eq!(to_fixed(1.005, 2), "1.00");
        // 常规
        assert_eq!(to_fixed(56.4, 1), "56.4");
        assert_eq!(to_fixed(1.25, 2), "1.25");
        assert_eq!(to_fixed(48.0, 1), "48.0");
        assert_eq!(to_fixed(57.0, 1), "57.0");
        assert_eq!(to_fixed(-0.0, 1), "0.0");
        assert_eq!(to_fixed(3.0, 0), "3");
    }

    #[test]
    fn wr_tone_and_shape_share_thresholds() {
        assert_eq!((wr_tone(56.0), wr_shape(56.0)), ("wr-high", "good"));
        assert_eq!((wr_tone(55.9), wr_shape(55.9)), ("wr-mid", "neutral"));
        assert_eq!((wr_tone(45.0), wr_shape(45.0)), ("wr-mid", "neutral"));
        assert_eq!((wr_tone(44.9), wr_shape(44.9)), ("wr-low", "bad"));
    }

    #[test]
    fn host_tone_maps_to_shape_and_wire_reads_any_type() {
        assert_eq!(tone_shape("wr-high"), "good");
        assert_eq!(tone_shape("wr-mid"), "neutral");
        assert_eq!(tone_shape("wr-low"), "bad");
        assert_eq!(tone_shape(""), "neutral");
        // 线上读法与字段的 Rust 类型无关：可选串、枚举字面量、缺省都读得出
        assert_eq!(wire_str(&Some("ok")), Some("ok".to_owned()));
        assert_eq!(wire_str(&None::<String>), None);
        assert_eq!(wire_str(&""), None, "空串按缺省");
        assert_eq!(wire(&Some(3_i64)).as_i64(), Some(3));
    }

    #[test]
    fn curve_bar_geometry_matches_ts() {
        assert_eq!(curve_bar_height_pct(3, 6), 50);
        assert_eq!(curve_bar_height_pct(0, 0), 0);
        assert_eq!(curve_bar_height_pct(1, 3), 33);
        assert_eq!(curve_bar_label(6), "6");
        assert_eq!(curve_bar_label(7), "7+");
    }

    #[test]
    fn tip_kv_attrs_serialize_like_json_stringify() {
        assert_eq!(tip_kv_attrs(&[]), None);
        let rows = vec![
            ("胜率".to_owned(), "55%".to_owned()),
            ("样本".to_owned(), "12\"3".to_owned()),
        ];
        let (json, title) = tip_kv_attrs(&rows).expect("非空表");
        assert_eq!(json, r#"[["胜率","55%"],["样本","12\"3"]]"#);
        assert_eq!(title, "胜率 55%\n样本 12\"3");
    }

    #[test]
    fn attr_selector_escapes_quotes() {
        assert_eq!(
            attr_selector("data-run-id", "a\"b"),
            "[data-run-id=\"a\\\"b\"]"
        );
    }

    #[test]
    fn art_card_id_whitelist_and_encoding() {
        assert!(art::valid_card_id("CS2_029"));
        assert!(!art::valid_card_id(""));
        assert!(!art::valid_card_id("A B"));
        assert!(!art::valid_card_id(&"x".repeat(65)));
        assert_eq!(art::encode_uri_component("A B)"), "A%20B)");
        assert_eq!(art::encode_uri_component("火"), "%E7%81%AB");
    }
}
