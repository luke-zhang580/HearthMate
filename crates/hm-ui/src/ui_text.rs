//! `UiText` 渲染器（WASM 批 2，w2-ui-status；宿主契约 `impl/r9/reports/w2-host-status.md` §1.2）。
//!
//! 宿主把状态页 / 首启引导的每段文案定稿成「键 + 变量」（[`hm_contract::types::UiText`]），渲染层只取词插值、
//! 不拼句。规则与 TS `shared/i18n.ts` 的 `t` / `fmt` / `fmtPlural` 同口径，按字段先到先得：
//! 1. `parts` 有值 → 逐段渲染，以 `t(sepKey)`（优先）或字面 `sep`（缺省空串）连接；
//! 2. `key` 有值 → 字典缺这个键且给了 `fallback` → 渲染 `fallback`；否则 `plural` → `fmtPlural(key, plural, vars)`、
//!    `vars` → `fmt(key, vars)`、都没有 → `t(key)`（缺键显示键名）；每个变量值先按本规则递归渲染成串；
//! 3. `raw` 有值 → 原样；
//! 4. `format` + `num` → `localTime`（`Date#toLocaleString(lang)`）/ `clock`（`toLocaleTimeString(lang, 时:分)`）/
//!    `bytes`（`shared/format.ts` 的 `formatByteCount`）；
//! 5. 全缺省 → 空串。
//!
//! 取词经 [`Tr`]（在响应式闭包里调用即订阅字典）；「字典缺键」按键在不在判定（[`Tr::has`]，同 `pages::t_or`）。

use std::cell::RefCell;

use hm_contract::types::{UiText, UiTextFormat};
use wasm_bindgen::JsValue;

use crate::i18n::{I18n, Tr};
use crate::pages::{js_num, js_options, js_round, lang_or_default};

/// A compact row preserves every label in its separate tooltip.
#[inline(never)]
pub(crate) fn compact_labels(labels: &[String], max: usize, sep: &str) -> String {
    use std::fmt::Write;
    let mut text = labels[..labels.len().min(max)].join(sep);
    if labels.len() > max {
        let _ = write!(text, " +{}", labels.len() - max);
    }
    text
}

/// 渲染一段宿主文案（规则见模块头）。`lang` 只给本地化数值用（时间 / 字节数）。
pub(crate) fn render(tr: Tr, t: &UiText, lang: &str) -> String {
    if let Some(parts) = &t.parts {
        let sep = match &t.sep_key {
            Some(key) => tr.get(key),
            None => t.sep.clone().unwrap_or_default(),
        };
        let mut out = String::new();
        for (i, part) in parts.iter().enumerate() {
            if i > 0 {
                out.push_str(&sep);
            }
            out.push_str(&render(tr, part, lang));
        }
        return out;
    }
    if let Some(key) = &t.key {
        // 字典缺这个键才走 fallback：按键在不在判（首帧前的启动字典缺键写空串、不等于键名，NEW-r11-hmui-03）
        if let Some(fallback) = &t.fallback {
            if !tr.has(key) {
                return render(tr, fallback, lang);
            }
        }
        let text = tr.get(key);
        if t.plural.is_none() && t.vars.is_none() {
            return text;
        }
        let vars: Vec<(&str, String)> = t
            .vars
            .iter()
            .flatten()
            .map(|(name, value)| (name.as_str(), render(tr, value, lang)))
            .collect();
        let refs: Vec<(&str, &str)> = vars.iter().map(|(k, v)| (*k, v.as_str())).collect();
        return match t.plural {
            Some(n) => tr.fmt_plural(key, n, &refs),
            None => tr.fmt(key, &refs),
        };
    }
    if let Some(raw) = &t.raw {
        return raw.clone();
    }
    match (t.format, t.num) {
        (Some(format), Some(num)) => format_num(format, num, lang),
        _ => String::new(),
    }
}

/// 本地化数值（规则 4）。时间两档走 `js_sys::Date`（只在 wasm 里调用），结果按键缓存（[`cached_local`]）；字节数是纯函数（一位小数在 wasm 里交给 JS `toFixed`，W-7）。
/// 失败句拼宿主短因（`IpcResult.reason` / `IpcApplied.reason`；r13 b2-09、外审 U5）：有短因写 `why_key{err}`——通用短因
/// `err.kind.other` 的「（悬停查看详情）」是给状态行写的，toast 没法悬停，换 toast 专用的 `err.kind.otherToast`（详情在宿主
/// 日志）；其余交 `render`（`render(tr, reason, "")`：短因只有「键 / 原文」两种形状）。没有短因回 `plain()`（笼统那一句）。
pub(crate) fn failed_why_text(
    dict: &I18n,
    why_key: &str,
    reason: Option<&UiText>,
    render: impl FnOnce(&UiText) -> String,
    plain: impl FnOnce() -> String,
) -> String {
    let Some(reason) = reason else {
        return plain();
    };
    let err = if reason.key.as_deref() == Some("err.kind.other") && reason.vars.is_none() {
        dict.text("err.kind.otherToast")
    } else {
        render(reason)
    };
    dict.format(why_key, &[("err", err.as_str())])
}

fn format_num(format: UiTextFormat, num: f64, lang: &str) -> String {
    if format == UiTextFormat::Bytes {
        return format_byte_count(num);
    }
    let date = js_sys::Date::new(&JsValue::from_f64(num));
    // 该时刻的时区偏移进键：系统时区 / 夏令时中途变了不会拿到旧文案（不带时区名的本地时间只由偏移决定）
    let key = LocalKey {
        format,
        num: num.to_bits(),
        tz: date.get_timezone_offset().to_bits(),
    };
    cached_local(key, lang, || {
        let lang = lang_or_default(lang);
        if format == UiTextFormat::LocalTime {
            String::from(date.to_locale_string(&lang, &JsValue::UNDEFINED))
        } else {
            let opts = js_options(&[("hour", "2-digit"), ("minute", "2-digit")]);
            String::from(date.to_locale_time_string_with_options(&lang, &opts))
        }
    })
}

/// 本地化时间缓存的条数上限（满了整表清空，不做淘汰）。
const LOCAL_CACHE_MAX: usize = 128;

/// 本地化时间的缓存键（语言另比）：格式 + 数值位型 + 该时刻的时区偏移位型。
#[derive(Clone, Copy, PartialEq)]
struct LocalKey {
    format: UiTextFormat,
    num: u64,
    tz: u64,
}

thread_local! {
    /// 本地化时间缓存（r15-ovl-perf-s2）：`toLocaleString` / `toLocaleTimeString` 每次都经 JS 走 ICU 格式化，悬浮层
    /// 每帧重渲染时同一批时间戳反复格式化。线性表，至多 [`LOCAL_CACHE_MAX`] 条。
    static LOCAL_CACHE: RefCell<Vec<(LocalKey, String, String)>> = const { RefCell::new(Vec::new()) };
}

/// 键与语言都相同就给上次的文案，否则调 `make`（JS 格式化）并记下；满了先整表清空。
fn cached_local(key: LocalKey, lang: &str, make: impl FnOnce() -> String) -> String {
    LOCAL_CACHE.with_borrow_mut(|cache| {
        if let Some((_, _, out)) = cache.iter().find(|(k, l, _)| *k == key && l == lang) {
            return out.clone();
        }
        if cache.len() >= LOCAL_CACHE_MAX {
            cache.clear();
        }
        let out = make();
        cache.push((key, lang.to_owned(), out.clone()));
        out
    })
}

/// 字节单位阶梯（1024 进位，同 TS `BYTE_UNITS`）。
const BYTE_UNITS: [&str; 4] = ["KB", "MB", "GB", "TB"];

/// `formatByteCount(bytes, locale)`（`src/shared/format.ts`）：不足 1 KB 写「512 B」，其余按 KB / MB / GB
/// 自动换单位、保留 1 位小数；按「保留 1 位之后」判进位（1023.96 KB 写 1.0 MB）。
///
/// 数字格式照 `Intl.NumberFormat(locale)`：界面只有 zh-CN / en-US 两种语言，两者都是 `,` 千分位、`.` 小数点；
/// 一位小数的舍入是精确十进制展开、平局取大（halfExpand），与 `toFixed` 同口径（[`to_fixed1`]）。
pub(crate) fn format_byte_count(bytes: f64) -> String {
    let value = if bytes.is_finite() {
        bytes.floor().max(0.0)
    } else {
        0.0
    };
    if value < 1024.0 {
        return format!("{} B", group_thousands(&js_num(value)));
    }
    let mut n = value / 1024.0;
    let mut unit = 0;
    while unit < BYTE_UNITS.len() - 1 && js_round(n * 10.0) / 10.0 >= 1024.0 {
        n /= 1024.0;
        unit += 1;
    }
    format!("{} {}", group_thousands(&to_fixed1(n)), BYTE_UNITS[unit])
}

/// `n.toFixed(1)`（wasm）：交给 JS `Number#toFixed`。W-7：`hm_contract::jsfmt::js_to_fixed` 走 Rust 的 `{:.*}`，会把
/// flt2dec 链进悬浮层包（宿主文案经 [`render`] 进悬浮层）；位数 1 合法，JS 不会抛。
#[cfg(target_arch = "wasm32")]
fn to_fixed1(n: f64) -> String {
    js_sys::Number::from(n)
        .to_fixed(1)
        .map(String::from)
        .unwrap_or_default()
}

/// `n.toFixed(1)`（原生单测）：JS 不在，用逐位仿 JS 的 `js_to_fixed`（与宿主同一份，只编进原生目标）。
#[cfg(not(target_arch = "wasm32"))]
fn to_fixed1(n: f64) -> String {
    crate::pages::to_fixed(n, 1)
}

/// 十进制串的整数部分加 `,` 千分位（`1023` → `1,023`、`1000.5` → `1,000.5`）。
fn group_thousands(num: &str) -> String {
    let (int, frac) = match num.split_once('.') {
        Some((i, f)) => (i, Some(f)),
        None => (num, None),
    };
    let digits = int.len();
    let mut out = String::with_capacity(num.len() + digits / 3);
    for (i, ch) in int.chars().enumerate() {
        if i > 0 && (digits - i) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    if let Some(frac) = frac {
        out.push('.');
        out.push_str(frac);
    }
    out
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;
    use crate::i18n::I18n;

    fn tr_with(lang: &str, pairs: &[(&str, &str)]) -> Tr {
        let tr = Tr::default();
        let dict: HashMap<String, String> = pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        tr.set(I18n::new(lang.to_owned(), dict));
        tr
    }

    fn k(key: &str) -> UiText {
        UiText::key(key)
    }

    fn plural(key: &str, n: i64) -> UiText {
        UiText {
            key: Some(key.to_owned()),
            plural: Some(n),
            ..UiText::default()
        }
    }

    #[test]
    fn key_reads_dict_and_missing_key_shows_key_name() {
        let tr = tr_with("zh-CN", &[("status.normal", "正常")]);
        assert_eq!(render(tr, &k("status.normal"), "zh-CN"), "正常");
        assert_eq!(render(tr, &k("status.nope"), "zh-CN"), "status.nope");
        // vars 给了空表：与 t(key) 相同
        let empty = UiText {
            key: Some("status.normal".to_owned()),
            vars: Some(Default::default()),
            ..UiText::default()
        };
        assert_eq!(render(tr, &empty, "zh-CN"), "正常");
    }

    /// 宿主 `log_config_line`：`logConfig.error{err: userErr(..)}`，变量值本身也是 UiText（短因键）
    #[test]
    fn vars_are_rendered_recursively() {
        let tr = tr_with(
            "zh-CN",
            &[
                ("logConfig.error", "日志配置写入失败：{err}"),
                ("err.kind.perm", "权限不足"),
            ],
        );
        let text = UiText::with_vars("logConfig.error", [("err", k("err.kind.perm"))]);
        assert_eq!(render(tr, &text, "zh-CN"), "日志配置写入失败：权限不足");
        let raw = UiText::with_vars("logConfig.error", [("err", UiText::raw("HTTP 503"))]);
        assert_eq!(render(tr, &raw, "zh-CN"), "日志配置写入失败：HTTP 503");
    }

    /// 宿主 `groupAttentionText`：`fmtPlural('status.health.errors', n)` + `fmt('status.health.pending', {n})` 以 ` · ` 连接
    #[test]
    fn plural_picks_english_one_variant_and_zh_always_other() {
        let en = tr_with(
            "en-US",
            &[
                ("status.health.errors", "{n} errors"),
                ("status.health.errors.one", "{n} error"),
                ("status.health.pending", "{n} to check"),
            ],
        );
        assert_eq!(
            render(en, &plural("status.health.errors", 1), "en-US"),
            "1 error"
        );
        assert_eq!(
            render(en, &plural("status.health.errors", 2), "en-US"),
            "2 errors"
        );
        let group = UiText::join(
            vec![
                plural("status.health.errors", 2),
                UiText::with_vars("status.health.pending", [("n", UiText::raw("1"))]),
            ],
            " · ",
        );
        assert_eq!(render(en, &group, "en-US"), "2 errors · 1 to check");
        let zh = tr_with(
            "zh-CN",
            &[
                ("status.health.errors", "{n} 项错误"),
                ("status.health.errors.one", "不该用"),
            ],
        );
        assert_eq!(
            render(zh, &plural("status.health.errors", 1), "zh-CN"),
            "1 项错误"
        );
    }

    /// 宿主 `heroErrText`：`fmtPlural('status.hero.errRows', n, {row, reason})`——`{n}` 在前、vars 在后
    #[test]
    fn plural_with_vars() {
        let tr = tr_with(
            "zh-CN",
            &[("status.hero.errRows", "{row}：{reason}（共 {n} 项）")],
        );
        let mut text = UiText::with_vars(
            "status.hero.errRows",
            [
                ("row", UiText::raw("日志配置")),
                ("reason", UiText::raw("权限不足")),
            ],
        );
        text.plural = Some(3);
        assert_eq!(render(tr, &text, "zh-CN"), "日志配置：权限不足（共 3 项）");
    }

    /// 宿主 `scene_label`：字典没有 `scene.<raw>` 时回退「未知场景（{raw}）」
    #[test]
    fn fallback_only_when_key_is_missing() {
        let tr = tr_with(
            "zh-CN",
            &[
                ("scene.HUB", "酒馆"),
                ("scene.unknown", "未知场景（{raw}）"),
            ],
        );
        let scene = |raw: &str| {
            k(&format!("scene.{raw}")).or_missing(UiText::with_vars(
                "scene.unknown",
                [("raw", UiText::raw(raw))],
            ))
        };
        assert_eq!(render(tr, &scene("HUB"), "zh-CN"), "酒馆");
        assert_eq!(render(tr, &scene("FOO"), "zh-CN"), "未知场景（FOO）");
    }

    /// NEW-r11-hmui-03：首帧前的启动字典缺键写空串（不是键名），`fallback` 照样生效；没给 `fallback` 时仍是空串。
    #[test]
    fn fallback_applies_under_the_boot_dict() {
        let tr = Tr::default();
        tr.set(I18n::boot());
        let text = k("status.scene").or_missing(UiText::raw("Scene"));
        assert_eq!(render(tr, &text, "en-US"), "Scene");
        assert_eq!(
            render(tr, &k("status.scene"), "en-US"),
            "",
            "无回退：启动字典写空串"
        );
        assert_eq!(
            render(tr, &k("nav.deck").or_missing(UiText::raw("x")), "en-US"),
            "Deck",
            "启动字典里有的键不回退"
        );
    }

    /// 宿主 `store_line`：各条以 `t('list.sepClause')` 连接；`parts` 先于 `key`
    #[test]
    fn parts_join_with_sep_key_or_literal() {
        let tr = tr_with(
            "zh-CN",
            &[("list.sepClause", "；"), ("a", "甲"), ("b", "乙")],
        );
        let clause = UiText::join_key(vec![k("a"), k("b")], "list.sepClause");
        assert_eq!(render(tr, &clause, "zh-CN"), "甲；乙");
        let dot = UiText::join(vec![k("a"), UiText::raw("x"), k("b")], " · ");
        assert_eq!(render(tr, &dot, "zh-CN"), "甲 · x · 乙");
        let bare = UiText {
            parts: Some(vec![k("a"), k("b")]),
            ..UiText::default()
        };
        assert_eq!(render(tr, &bare, "zh-CN"), "甲乙", "无分隔 = 空串");
        let mut both = UiText::join_key(vec![k("a"), k("b")], "list.sepClause");
        both.sep = Some(" / ".to_owned());
        assert_eq!(render(tr, &both, "zh-CN"), "甲；乙", "sepKey 优先");
    }

    #[test]
    fn raw_bytes_and_empty() {
        let tr = tr_with("zh-CN", &[]);
        assert_eq!(
            render(tr, &UiText::raw("C:\\Hearthstone"), "zh-CN"),
            "C:\\Hearthstone"
        );
        assert_eq!(render(tr, &UiText::default(), "zh-CN"), "");
        let bytes = UiText::localized(UiTextFormat::Bytes, 12_345_678.0);
        assert_eq!(render(tr, &bytes, "zh-CN"), "11.8 MB");
        // 宿主 `cards_downloading_text`：字节进度两段都是本地化数值
        let tr = tr_with(
            "zh-CN",
            &[(
                "cards.downloadingProgress",
                "{received} / {total}（{percent}%）",
            )],
        );
        let progress = UiText::with_vars(
            "cards.downloadingProgress",
            [
                (
                    "received",
                    UiText::localized(UiTextFormat::Bytes, 12_345_678.0),
                ),
                (
                    "total",
                    UiText::localized(UiTextFormat::Bytes, 41_943_040.0),
                ),
                ("percent", UiText::raw("29")),
            ],
        );
        assert_eq!(render(tr, &progress, "zh-CN"), "11.8 MB / 40.0 MB（29%）");
    }

    /// 平移 TS `formatByteCount` 的口径（IR-H2-11）
    #[test]
    fn byte_count_matches_format_byte_count() {
        assert_eq!(format_byte_count(512.0), "512 B");
        assert_eq!(format_byte_count(1023.0), "1,023 B");
        assert_eq!(format_byte_count(0.0), "0 B");
        assert_eq!(format_byte_count(-5.0), "0 B");
        assert_eq!(format_byte_count(f64::NAN), "0 B");
        assert_eq!(format_byte_count(1536.0), "1.5 KB");
        assert_eq!(format_byte_count(1_000_000.0), "976.6 KB");
        assert_eq!(format_byte_count(1_024_000.0), "1,000.0 KB");
        // 1023.999 KB 按「保留 1 位之后」进位成 MB
        assert_eq!(format_byte_count(1_048_575.0), "1.0 MB");
        assert_eq!(format_byte_count(12_345_678.0), "11.8 MB");
        assert_eq!(format_byte_count(41_943_040.0), "40.0 MB");
        assert_eq!(format_byte_count(1_073_741_824.0), "1.0 GB");
    }

    /// r15-ovl-perf-s2：本地化时间按（格式, 数值, 时区偏移, 语言）缓存——同键只格式化一次，任一项不同都重算；满 128 条整表清空。
    #[test]
    fn local_time_cache_formats_each_key_once() {
        LOCAL_CACHE.with_borrow_mut(Vec::clear);
        let calls = std::cell::Cell::new(0);
        let key = |format, num: f64, tz: f64| LocalKey {
            format,
            num: num.to_bits(),
            tz: tz.to_bits(),
        };
        let fmt = |k: LocalKey, lang: &str| {
            cached_local(k, lang, || {
                calls.set(calls.get() + 1);
                format!("{lang}:{}", calls.get())
            })
        };
        let base = key(UiTextFormat::LocalTime, 1.0e12, -480.0);
        assert_eq!(fmt(base, "zh-CN"), "zh-CN:1");
        assert_eq!(fmt(base, "zh-CN"), "zh-CN:1");
        assert_eq!(calls.get(), 1);
        assert_eq!(fmt(base, "en-US"), "en-US:2");
        assert_eq!(
            fmt(key(UiTextFormat::Clock, 1.0e12, -480.0), "zh-CN"),
            "zh-CN:3"
        );
        assert_eq!(
            fmt(key(UiTextFormat::LocalTime, 1.0e12 + 1.0, -480.0), "zh-CN"),
            "zh-CN:4"
        );
        assert_eq!(
            fmt(key(UiTextFormat::LocalTime, 1.0e12, 0.0), "zh-CN"),
            "zh-CN:5"
        );
        assert_eq!(calls.get(), 5);
        for i in 0..LOCAL_CACHE_MAX {
            let _ = fmt(key(UiTextFormat::Clock, i as f64, 0.0), "x");
        }
        assert!(LOCAL_CACHE.with_borrow(Vec::len) <= LOCAL_CACHE_MAX);
        // 满表清空后旧键重新格式化
        let before = calls.get();
        assert_eq!(fmt(base, "zh-CN"), format!("zh-CN:{}", before + 1));
        LOCAL_CACHE.with_borrow_mut(Vec::clear);
    }

    #[test]
    fn thousands_grouping() {
        assert_eq!(group_thousands("1"), "1");
        assert_eq!(group_thousands("999"), "999");
        assert_eq!(group_thousands("1000"), "1,000");
        assert_eq!(group_thousands("1234567.8"), "1,234,567.8");
    }
}
