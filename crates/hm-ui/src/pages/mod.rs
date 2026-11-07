//! 主窗页面（WASM 批 1，w1-pages；台账 `ir2/raw/C.md` §1.1 M-03 / M-07 / M-10）：
//!
//! - [`deck`]：M-03 实时卡组页（对照 `src/renderer/src/appDeck.ts` + `appDeckLib.ts` 的 `renderDeckMatchup`）；
//! - [`arena`]：M-07 竞技场页（对照 `src/renderer/src/appArena.ts`）；
//! - [`share`]：M-10 分享图（对照 `src/renderer/src/appMatches/share.ts`；入口是战绩页页头的分享按钮）；
//! - [`matches`]：M-06 战绩页（WASM 批 2，对照 `src/renderer/src/appMatches.ts` + `appMatches/*.ts`）；
//! - [`analysis_cache`]：卡组页与卡组库页共用的分析 / 战绩统计缓存（TS `appDeckLib.ts` 的模块级 Map）；
//! - [`counter_pending`]：计数器表「待确认写入层」的窗口级存储（TS `settingsCounters.ts` 的模块级 Map，首启 / 设置页共用）。
//!
//! 页面复用共享样式与组件；数据只读 `AppCtx.state` 与 `bridge::cmd` 拉取的类型化回包。
//!
//! 本文件放三页共用的小件：JS 数字口径（`String(n)` / `toFixed` / `Math.round` / `parseFloat`）、卡库代次、取词辅助、
//! 主窗小构件（chip / badge / note / metric / 职业 tile / 法力曲线，对照 `appDeckLib.ts` 的 `mk*`）、
//! 焦点 / 滚动 / 深链。卡图地址口径只在 `components`（`card_art_tile_css` / `card_art_tile_urls`）一处；宿主色阶 /
//! 色档的类名读 `hm_contract::match_views` 的 `WrTone` / `PlaceTone`。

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
// M-08 设置页（WASM 批 3）
pub mod settings;
pub mod status_page;

// 壳（w1-shell `app/shell.rs`）按全路径 `pages::deck::DeckPage` / `pages::arena::ArenaPage` 路由，这里不再重导出

use hm_contract::ipc::IpcApplied;
use leptos::prelude::*;
use serde::Serialize;
use wasm_bindgen::{JsCast, JsValue};

use crate::app::{AppCtx, MainCardsDb, Tab};
use crate::i18n::Tr;

/* ───────────────────────── IPC 入参 ───────────────────────── */

/// 无参命令的入参：序列化成 `{}`（与 TS `ipcArgs(channel, [])` 同形）。
#[derive(Debug, Serialize)]
pub(crate) struct NoArgs {}

/// 发一组设置（各页共用，`patch` 是设置键 → 值的对象）：补丁只有 `lang` 一个键时走 `set-lang`，其余走
/// `set-setting { patch }`；失败信封与桥失败都先落宿主日志。桥失败或回包解不开时为 `None`。
pub(crate) async fn send_settings(patch: &serde_json::Value) -> Option<IpcApplied> {
    let lang = patch
        .as_object()
        .filter(|p| p.len() == 1)
        .and_then(|p| p.get("lang"));
    let (name, args) = match lang {
        Some(lang) => ("set-lang", serde_json::json!({ "lang": lang })),
        None => ("set-setting", serde_json::json!({ "patch": patch })),
    };
    match crate::bridge::cmd_with(name, &args, crate::tree_de::ipc_applied).await {
        Ok(reply) => {
            if !reply.ok {
                status_page::report_refused(name, reply.error.as_deref());
            }
            Some(reply)
        }
        Err(err) => {
            crate::bridge::report_error(name, &err);
            None
        }
    }
}

/* ───────────────────────── JS 数字口径 ───────────────────────── */

/// JS `String(n)`：整数不带 `.0`、小数取最短往返表示；`-0` 写 `0`，非有限值照 JS 写 `NaN` / `Infinity`。
///
/// W-7（悬浮层包不链 Rust 的浮点格式化 flt2dec；悬浮层的舞台 / 手牌标记 / 字号倍率 / 大图 meta / 皮肤透明度都经这里）：
/// `|x| < 1e15` 的整数走 `i64` 整型格式化（转 `i64` 无截断，`-0` → `0`）；其余在 wasm 里交给 JS
/// `Number#toString`（[`crate::components::js_number_text`]，即 `String(n)` 本身），原生单测退回 Rust `Display`——
/// 两者在 `1e-6 ≤ |x| < 1e21` 逐字相同（同为最短往返），这之外 wasm 侧按 JS 写指数（比 Rust `Display` 更贴 TS）。
pub(crate) fn js_num(x: f64) -> String {
    if x.is_nan() {
        return "NaN".to_owned();
    }
    if x.is_infinite() {
        return if x > 0.0 { "Infinity" } else { "-Infinity" }.to_owned();
    }
    if x.fract() == 0.0 && x.abs() < 1e15 {
        return (x as i64).to_string();
    }
    js_num_fraction(x)
}

/// [`js_num`] 的非整数 / 超大数分支（wasm）：JS `Number#toString`，不链 Rust 浮点格式化（W-7）。
#[cfg(target_arch = "wasm32")]
fn js_num_fraction(x: f64) -> String {
    crate::components::js_number_text(x)
}

/// [`js_num`] 的非整数 / 超大数分支（原生单测）：JS 不在，用同口径的 Rust `Display`（只编进原生目标）。
#[cfg(not(target_arch = "wasm32"))]
fn js_num_fraction(x: f64) -> String {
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

/// JS `Number.prototype.toFixed(digits)`：浏览器直接调用原生实现，避免把 Rust 浮点格式化链入 wasm。
/// 与 `ui_text::to_fixed1` 同一口径；原生单测仍用宿主契约的逐位实现。
#[cfg(target_arch = "wasm32")]
pub(crate) fn to_fixed(x: f64, digits: u32) -> String {
    js_sys::Number::from(x)
        .to_fixed(digits.min(100) as u8)
        .map(String::from)
        .unwrap_or_default()
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) use hm_contract::jsfmt::js_to_fixed as to_fixed;

/// JS `parseFloat`：跳过前导空白，取最长的十进制数字前缀（`"56px"` → 56）；没有数字为 `None`（JS 的 NaN）。
/// wasm 里直接交给 JS（W-7：悬浮层包不链 Rust 的浮点解析）。
#[cfg(target_arch = "wasm32")]
pub(crate) fn parse_float_prefix(raw: &str) -> Option<f64> {
    Some(js_sys::parse_float(raw)).filter(|v| !v.is_nan())
}

/// [`parse_float_prefix`] 的原生单测版：JS 不在，按十进制定点累加（前导空白、符号、整数 / 小数、指数）——尾数逐位
/// `×10 + d`，小数位与指数合成一个十的幂次，再逐次 `×10` / `÷10`；整数与短小数精确，长小数可能差末位。
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn parse_float_prefix(raw: &str) -> Option<f64> {
    let bytes = raw.trim_start().as_bytes();
    let mut i = 0;
    let negative = match bytes.first() {
        Some(b'-') => {
            i = 1;
            true
        }
        Some(b'+') => {
            i = 1;
            false
        }
        _ => false,
    };
    let mut mantissa = 0.0_f64;
    let mut digits = 0_usize;
    let mut scale = 0_i32;
    while let Some(&d) = bytes.get(i).filter(|b| b.is_ascii_digit()) {
        mantissa = mantissa * 10.0 + f64::from(d - b'0');
        digits += 1;
        i += 1;
    }
    if bytes.get(i) == Some(&b'.') {
        i += 1;
        while let Some(&d) = bytes.get(i).filter(|b| b.is_ascii_digit()) {
            mantissa = mantissa * 10.0 + f64::from(d - b'0');
            digits += 1;
            scale -= 1;
            i += 1;
        }
    }
    if digits == 0 {
        return None;
    }
    if matches!(bytes.get(i), Some(b'e' | b'E')) {
        let mut j = i + 1;
        let exp_negative = match bytes.get(j) {
            Some(b'-') => {
                j += 1;
                true
            }
            Some(b'+') => {
                j += 1;
                false
            }
            _ => false,
        };
        let exp_start = j;
        let mut exp = 0_i32;
        while let Some(&d) = bytes.get(j).filter(|b| b.is_ascii_digit()) {
            exp = exp.saturating_mul(10).saturating_add(i32::from(d - b'0'));
            j += 1;
        }
        // `7e` / `7e+`：指数没有数字，JS 只认到 `7`
        if j > exp_start {
            scale = scale.saturating_add(if exp_negative { -exp } else { exp });
        }
    }
    // 超出 f64 范围的幂次早已是 0 / ∞，封顶免得长串指数空转
    let mut value = mantissa;
    for _ in 0..scale.unsigned_abs().min(400) {
        if scale > 0 {
            value *= 10.0;
        } else {
            value /= 10.0;
        }
    }
    Some(if negative { -value } else { value })
}

/* ───────────────────────── 小表排序 ───────────────────────── */

/// 按 `.0` 升序的稳定排序（同 `sort_by_key(|p| p.0)`：只在前一项**严格**更大时后移，同键保持原序）。手写插入排序，
/// 只给竞技场「高胜场次」这类小表用；省掉该元素类型一份 driftsort（twiggy @11afadb4 约 4 K raw，r15-size-main）。
pub(crate) fn sort_pairs_by_key<T>(v: &mut [(i64, T)]) {
    for i in 1..v.len() {
        let mut j = i;
        while j > 0 && v[j - 1].0 > v[j].0 {
            v.swap(j - 1, j);
            j -= 1;
        }
    }
}

/* ───────────────────────── 宿主字段的线上形状 ───────────────────────── */

/// 卡库代次（[`analysis_cache::db_gen`]）：卡组页与卡组库共用分析缓存，代次同一口径。
pub(crate) fn db_gen_of(db: &MainCardsDb) -> String {
    analysis_cache::db_gen(
        db.status.as_str(),
        &db.locale,
        db.count,
        db.build,
        db.revision,
    )
}

/* ───────────────────────── 取词辅助 ───────────────────────── */

/// 主窗 `tEnum(prefix, raw)`（`shared/format.ts`）：raw 缺失时留空（不写「未知」占位）；缺译写原文。
pub(crate) fn t_enum(tr: Tr, prefix: &str, raw: Option<&str>) -> String {
    match raw.filter(|r| !r.is_empty()) {
        Some(r) => tr.enum_or_empty(prefix, Some(r)),
        None => String::new(),
    }
}

/// `tOr(key, fallback)`：字典里没有这个键时用回退文案（按键在不在判，首帧前的启动字典同样回退，NEW-r11-hmui-03）。
pub(crate) fn t_or(tr: Tr, key: &str, fallback: String) -> String {
    tr.get_or(key, fallback)
}

/// 卡组名展示（TS `displayDeckName`）：按 [`deck_name_or_mode`] 取名，取不到时「我的卡组」。卡组页与悬浮层卡组面板的
/// 标题共用。
pub(crate) fn display_deck_name(
    tr: Tr,
    name: &str,
    game_type: Option<&str>,
    is_arena: bool,
) -> String {
    deck_name_or_mode(tr, name, game_type, is_arena).unwrap_or_else(|| tr.get("overlay.myDeck"))
}

/// 有字用原名（去首尾空白）；竞技场局无名时用模式名 `gt.<gameType>`（缺译回原文）；否则 `None`。
pub(crate) fn deck_name_or_mode(
    tr: Tr,
    name: &str,
    game_type: Option<&str>,
    is_arena: bool,
) -> Option<String> {
    let trimmed = name.trim();
    if !trimmed.is_empty() {
        return Some(trimmed.to_owned());
    }
    is_arena
        .then(|| tr.enum_or_empty("gt", game_type))
        .filter(|label| !label.is_empty())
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
/// 壳定位前先展开包含该行的折叠组，并在普通模式下临时显示目标组。
pub(crate) fn go_settings(ctx: AppCtx, row_id: &str) {
    let anchor = (!row_id.is_empty()).then(|| row_id.to_owned());
    crate::app::deep_link(ctx, Tab::Settings, anchor);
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

/// 迷你费用曲线：0–6 费与 7+ 共 8 根柱，高度按本套最多的那一桶归一；全空时不画。
pub(crate) fn mini_curve(buckets: &[i64]) -> Option<impl IntoView> {
    let max = buckets.iter().copied().max().filter(|m| *m > 0)?;
    let bars = buckets
        .iter()
        .map(|n| {
            let h = (*n).clamp(0, max) * 100 / max;
            view! { <i style:height=format!("{h}%")></i> }
        })
        .collect_view();
    Some(view! { <span class="mini-curve" aria-hidden="true">{bars}</span> })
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
            Self::Unknown => "i-info",
        }
    }
}

/// `.note` 上挂的动作按钮：文案 + 点击回调（事件回调不要求 `Send`）。
pub(crate) type NoteAction = (String, Box<dyn Fn()>);

/// `mkNote(tone, text, act)`：16px 状态图标 + 文字，可挂一个 ghost 按钮。
pub(crate) fn note(tone: NoteTone, text: String, action: Option<NoteAction>) -> AnyView {
    note_classed(tone, text, action, "")
}

/// 同 [`note`]，`extra` 追加在 `.note.<tone>` 之后（TS 的 `note.classList.add(extra)`）。
/// 状态提示在多个页面反复使用；共同入口封装视图，保留原有 DOM 和事件而共享构建实现。
#[inline(never)]
pub(crate) fn note_classed(
    tone: NoteTone,
    text: String,
    action: Option<NoteAction>,
    extra: &'static str,
) -> AnyView {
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
    .into_any()
}

/// `.metric.mini` 的数据（标签 / 值 / 副行 / 整格悬停说明）。
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct MetricModel {
    pub(crate) label: String,
    /// 空串 → `.value.empty` 留空（保住一行高）
    pub(crate) value: String,
    pub(crate) sub: Option<String>,
    pub(crate) tip: Option<String>,
}

/// `mkMetric` + `setTip(box, tip)`。
pub(crate) fn metric(m: MetricModel) -> impl IntoView {
    let empty = m.value.is_empty();
    let sub = m.sub.map(|s| view! { <div class="sub">{s}</div> });
    view! {
        <div class="metric mini" data-tip=m.tip.clone() title=m.tip>
            <div class="label">{m.label}</div>
            <div class="value" class:empty=empty>{m.value}</div>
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

    /// W-7：整数走 `i64` 整型格式化（wasm 里不经 JS、不链 flt2dec），与 JS `String(n)` 逐字相同——负数、大整数、
    /// `i64` 精度内的上界；`1e15` 起与小数同走 `js_num_fraction`，非有限值照 JS。
    #[test]
    fn js_num_integers_take_the_integer_path() {
        assert_eq!(js_num(-216.0), "-216");
        assert_eq!(js_num(1512.0), "1512");
        assert_eq!(js_num(1920.0), "1920");
        assert_eq!(js_num(999_999_999_999_999.0), "999999999999999");
        assert_eq!(js_num(1e15), "1000000000000000");
        assert_eq!(js_num(-0.5), "-0.5");
        assert_eq!(js_num(f64::INFINITY), "Infinity");
        assert_eq!(js_num(f64::NEG_INFINITY), "-Infinity");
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
    fn parse_float_prefix_matches_js_parse_float() {
        assert_eq!(parse_float_prefix("56px"), Some(56.0));
        assert_eq!(parse_float_prefix("  16"), Some(16.0));
        assert_eq!(parse_float_prefix("72.5px"), Some(72.5));
        assert_eq!(parse_float_prefix(".5em"), Some(0.5));
        assert_eq!(parse_float_prefix("-4"), Some(-4.0));
        assert_eq!(parse_float_prefix("1e2px"), Some(100.0));
        assert_eq!(parse_float_prefix("3e"), Some(3.0));
        assert_eq!(parse_float_prefix(""), None);
        assert_eq!(parse_float_prefix("px"), None);
        assert_eq!(parse_float_prefix("-"), None);
        assert_eq!(parse_float_prefix("42vh"), Some(42.0));
        assert_eq!(parse_float_prefix(" 52.5vh"), Some(52.5));
        assert_eq!(parse_float_prefix("-3"), Some(-3.0));
        assert_eq!(parse_float_prefix(".5px"), Some(0.5));
        assert_eq!(parse_float_prefix("1e2x"), Some(100.0));
        assert_eq!(parse_float_prefix("7e"), Some(7.0));
        assert_eq!(parse_float_prefix("vh"), None);
        assert_eq!(parse_float_prefix("-."), None);
        // 定点累加：整数与常见小数精确，指数两向、带符号指数
        assert_eq!(parse_float_prefix("+16vh"), Some(16.0));
        assert_eq!(parse_float_prefix("46."), Some(46.0));
        assert_eq!(parse_float_prefix("25e-1"), Some(2.5));
        assert_eq!(parse_float_prefix("3E+1vh"), Some(30.0));
        assert_eq!(parse_float_prefix("1e999"), Some(f64::INFINITY));
        assert_eq!(parse_float_prefix("e5"), None);
    }

    #[test]
    fn display_deck_name_falls_back_to_arena_mode_then_my_deck() {
        let tr = Tr::default();
        tr.set(crate::i18n::I18n::new(
            "zh-CN".to_owned(),
            [("gt.GT_ARENA", "竞技场"), ("overlay.myDeck", "我的卡组")]
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect(),
        ));
        assert_eq!(display_deck_name(tr, "  快攻  ", None, false), "快攻");
        assert_eq!(
            display_deck_name(tr, "", Some("GT_ARENA"), true),
            "竞技场",
            "竞技场局判定读宿主 isArena"
        );
        assert_eq!(
            display_deck_name(tr, "", Some("GT_UNDERGROUND_ARENA"), true),
            "GT_UNDERGROUND_ARENA",
            "缺译回原文"
        );
        assert_eq!(
            display_deck_name(tr, " ", Some("GT_RANKED"), false),
            "我的卡组"
        );
        assert_eq!(
            display_deck_name(tr, "", None, true),
            "我的卡组",
            "没有模式名时退回「我的卡组」"
        );
        assert_eq!(deck_name_or_mode(tr, " ", Some("GT_ARENA"), false), None);
        assert_eq!(
            deck_name_or_mode(tr, "", Some("GT_ARENA"), true).as_deref(),
            Some("竞技场")
        );
    }

    /// 卡库代次按状态的线上字面量拼（不是 `Debug`），与 `analysis_cache::db_gen` 同口径。
    #[test]
    fn db_gen_of_uses_the_wire_status() {
        let db = MainCardsDb {
            revision: 3,
            status: hm_contract::types::CardsDbStatus::Downloading,
            locale: "enUS".to_owned(),
            count: 1,
            build: Some(2),
        };
        assert_eq!(db_gen_of(&db), "downloading:enUS:1:2:3");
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
}
