//! 取词（台账 §4.2 i18n 行）：字典由宿主整份推送（`get-state` 回包 / `i18n` 事件），放进一个信号；
//! 复数 zh / en 两档手写，不把 ICU 编进 wasm。
//!
//! 与 TS `renderer/src/shared/i18n.ts` 同口径：
//! - `t` 缺键显示键名；`text_or` / `format_or` 缺键回退调用点给的英文文案（TS `tOr` / `fmtOr`）；
//! - `{name}` 占位逐个替换（全部出现处）；
//! - `fmt_plural` 在非 `other` 档且字典里有 `<key>.<cat>` 变体时用变体，`{n}` 自动注入、`vars` 里
//!   再给 `n` 会覆盖它（TS `{ n, ...vars }`）；
//! - `enum_or_empty` / `enum_text` 带前缀的枚举翻译（TS `tEnumOr`）：raw 缺失 → 空值文案，缺译 → 原文。
//!
//! 纯逻辑都在 [`I18n`] 上（原生 `cargo test` 可测），[`Tr`] 只是包一层信号；事件回调 / 异步任务里
//! 取词用 [`Tr::now`] 拿一份不订阅的快照（`Arc` 克隆）。

use leptos::prelude::*;
use std::collections::HashMap;
use std::sync::Arc;

/// 一份字典（语言 + 键值）。`Arc` 让信号里的克隆是 O(1)。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct I18n {
    lang: String,
    dict: Arc<HashMap<String, String>>,
    /// 首帧前的启动字典（[`I18n::boot`]）：缺键写空串而不是键名，宿主字典一到即换掉
    boot: bool,
}

/// 首帧前壳上常驻可见的几处文案：与 `src/renderer/index.html` 的静态英文逐字相同（TS 首帧前显示的就是它们）。
/// 其余键在首帧前写空串——不把 `nav.status` / `deck.title` 这类原始键名闪给用户（NEW-hmui-b1-06）。
const BOOT_TEXT: [(&str, &str); 8] = [
    ("app.title", "HearthMate"),
    ("nav.status", "Status"),
    ("nav.deck", "Deck"),
    ("nav.decklib", "Library"),
    ("nav.matches", "Matches"),
    ("nav.arena", "Arena"),
    ("nav.settings", "Settings"),
    ("status.title", "Status"),
];

/// `{k}` → v 逐个替换（同 TS `fmt()`：按 vars 顺序，替换全部出现处）。
fn fill(template: String, vars: &[(&str, &str)]) -> String {
    let mut out = template;
    for (k, v) in vars {
        out = out.replace(&format!("{{{k}}}"), v);
    }
    out
}

/// 复数档：zh 恒为 other；en 只有 1 → one（台账 §4.2：两档手写，不引 ICU；与
/// `Intl.PluralRules('en-US')` 对整数的结果一致）。
pub fn plural_category(lang: &str, n: i64) -> &'static str {
    if lang.starts_with("en") && n == 1 {
        "one"
    } else {
        "other"
    }
}

impl I18n {
    pub fn new(lang: String, dict: HashMap<String, String>) -> Self {
        Self {
            lang,
            dict: Arc::new(dict),
            boot: false,
        }
    }

    /// 首帧前的启动字典（主窗壳用）：只有 [`BOOT_TEXT`] 几条英文，缺键写空串。
    pub fn boot() -> Self {
        Self {
            lang: String::new(),
            dict: Arc::new(
                BOOT_TEXT
                    .iter()
                    .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                    .collect(),
            ),
            boot: true,
        }
    }

    /// 缺键时回退键名本身（同 TS `t()`）；首帧前的启动字典缺键写空串。
    pub fn text(&self, key: &str) -> String {
        match self.dict.get(key) {
            Some(v) => v.clone(),
            None if self.boot => String::new(),
            None => key.to_owned(),
        }
    }

    /// 缺键时回退给定文案（同 TS `tOr()`）。
    pub fn text_or(&self, key: &str, fallback: &str) -> String {
        self.dict
            .get(key)
            .cloned()
            .unwrap_or_else(|| fallback.to_owned())
    }

    pub fn has(&self, key: &str) -> bool {
        self.dict.contains_key(key)
    }

    /// 同 TS `fmt()`。
    pub fn format(&self, key: &str, vars: &[(&str, &str)]) -> String {
        fill(self.text(key), vars)
    }

    /// 同 TS `fmtOr()`。
    pub fn format_or(&self, key: &str, fallback: &str, vars: &[(&str, &str)]) -> String {
        fill(self.text_or(key, fallback), vars)
    }

    /// 复数选键：非 `other` 档且字典里有 `<key>.<cat>` 时用变体，否则 `key`。
    pub fn plural_key(&self, key: &str, n: i64) -> String {
        let cat = plural_category(&self.lang, n);
        let variant = format!("{key}.{cat}");
        if cat != "other" && self.has(&variant) {
            variant
        } else {
            key.to_owned()
        }
    }

    /// 同 TS `fmtPlural()`：`{n}` 自动注入；`vars` 里再给 `n` 时以 `vars` 为准。
    pub fn format_plural(&self, key: &str, n: i64, vars: &[(&str, &str)]) -> String {
        let n_text = n.to_string();
        let mut all: Vec<(&str, &str)> = Vec::with_capacity(vars.len() + 1);
        if !vars.iter().any(|(k, _)| *k == "n") {
            all.push(("n", n_text.as_str()));
        }
        all.extend_from_slice(vars);
        fill(self.text(&self.plural_key(key, n)), &all)
    }

    /// 同 TS `tEnumOr(prefix, raw, empty)`（口径单源 `shared/overlay.i18nEnumValue`）：
    /// raw 缺失 / 空 → `empty`；有 `<prefix>.<raw>` → 译文；缺译 → 原文。
    pub fn enum_text(&self, prefix: &str, raw: Option<&str>, empty: &str) -> String {
        let Some(raw) = raw.filter(|r| !r.is_empty()) else {
            return empty.to_owned();
        };
        let key = format!("{prefix}.{raw}");
        self.dict
            .get(&key)
            .cloned()
            .unwrap_or_else(|| raw.to_owned())
    }
}

/// 取词句柄：包一层信号，`Copy`，可以放进视图闭包（视图闭包必须 `Send`）。
/// 须在响应式 Owner 下创建（页面组件函数体里），信号随根 Owner 存活。
#[derive(Clone, Copy)]
pub struct Tr(RwSignal<I18n>);

impl Default for Tr {
    fn default() -> Self {
        Self(RwSignal::new(I18n::default()))
    }
}

impl Tr {
    /// 主窗壳的取词句柄：首帧前用启动字典（[`I18n::boot`]），宿主字典到了由 [`Tr::set`] / [`Tr::set_dict`] 换掉。
    pub fn boot() -> Self {
        Self(RwSignal::new(I18n::boot()))
    }

    /// 换字典（宿主推新字典 / 样例模式读到 locales 文件时）。
    pub fn set(self, i18n: I18n) {
        self.0.set(i18n);
    }

    /// 只换字典、保留语言（`i18n` 事件的载荷只有键值表）；启动字典随之作废。
    pub fn set_dict(self, dict: HashMap<String, String>) {
        self.0.update(|d| {
            d.dict = Arc::new(dict);
            d.boot = false;
        });
    }

    /// 只换语言（热帧带 `lang`、不带字典；切语言时字典随后由 `i18n` 事件送到）。没变就不通知。
    pub fn set_lang(self, lang: &str) {
        if self.0.with_untracked(|d| d.lang != lang) {
            self.0.update(|d| d.lang = lang.to_owned());
        }
    }

    /// 取词闭包：放进 `view!` 做文本 / 属性，字典变化时只更新这一处。
    pub fn t(self, key: &'static str) -> impl Fn() -> String + Copy + Send + Sync + 'static {
        move || self.0.with(|d| d.text(key))
    }

    /// 动态键取词（在响应式闭包里调用时会订阅字典）。
    pub fn get(self, key: &str) -> String {
        self.0.with(|d| d.text(key))
    }

    /// 字典里有没有这个键（订阅字典）。「缺键走回退」一律按它判，不按「取词结果 == 键名」判：首帧前的启动字典缺键写
    /// 空串，按键名判会把空串当成译文、不走回退（NEW-r11-hmui-03）。
    pub fn has(self, key: &str) -> bool {
        self.0.with(|d| d.has(key))
    }

    /// 缺键时回退给定文案（同 TS `tOr`：`i18n[key] ?? fallback`，订阅字典）；首帧前的启动字典同样走回退。
    pub fn get_or(self, key: &str, fallback: String) -> String {
        self.0
            .with(|d| d.dict.get(key).cloned())
            .unwrap_or(fallback)
    }

    /// 当前字典的快照（不订阅；事件回调 / 异步任务里取词用，`Arc` 克隆是 O(1)）。
    pub fn now(self) -> I18n {
        self.0.get_untracked()
    }

    /// 当前字典的快照（**订阅**字典：放进 `Effect` 里随换字典重跑，如把字典抄给 `fatal.rs`）。
    pub fn tracked(self) -> I18n {
        self.0.get()
    }

    /// 带前缀的枚举翻译（同 TS `tEnumOr(prefix, raw, '')`）：raw 缺失 → 空串；缺译 → 原文。
    pub fn enum_or_empty(self, prefix: &str, raw: Option<&str>) -> String {
        self.0.with(|d| d.enum_text(prefix, raw, ""))
    }

    /// 占位替换（同 TS `fmt()`）。
    pub fn fmt(self, key: &str, vars: &[(&str, &str)]) -> String {
        self.0.with(|d| d.format(key, vars))
    }

    /// 复数（同 TS `fmtPlural()`）：`n` 自动作为 `{n}` 填入。
    pub fn fmt_plural(self, key: &str, n: i64, vars: &[(&str, &str)]) -> String {
        self.0.with(|d| d.format_plural(key, n, vars))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 一段源码里对字典信号的**追踪**读（`Tr` 上订阅字典的方法；`tr.now()` 是快照、不算）。
    fn tracked_dict_reads(body: &str) -> Vec<&'static str> {
        const READS: [&str; 8] = [
            "tr.get(",
            "tr.has(",
            "tr.fmt(",
            "tr.fmt_plural(",
            "tr.get_or(",
            "tr.enum_or_empty(",
            "tr.tracked(",
            "tr.t(",
        ];
        READS
            .into_iter()
            .filter(|pat| {
                body.match_indices(pat).any(|(i, _)| {
                    !body[..i].ends_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
                })
            })
            .collect()
    }

    /// r15（源码锁）：组件体与 rAF / 量布局回调都不在追踪上下文里，在这些地方追踪读字典信号 debug 构建每次都打
    /// `log_warning`（reactive_graph `Track::track` 的「outside a reactive tracking context」，不是已释放——已释放的信号
    /// `track` 直接返回、不告警）。悬浮层每帧重建的卡牌行（`CardRow` 组件体）是 300 帧回放里 200 ms `console.warn`
    /// 的来源；下列回调现在也没有，锁住不回潮。要当前值一律 `tr.now()`。
    #[test]
    fn untracked_contexts_read_the_dict_by_snapshot() {
        let card_row = include_str!("components/card_row.rs");
        let layout = include_str!("overlay/layout.rs");
        let markers = include_str!("overlay/stage/hand_markers.rs");
        let deck_header = include_str!("overlay/deck/header.rs");
        let opp_header = include_str!("overlay/opp/header.rs");
        let overlay = include_str!("overlay/mod.rs");
        let zoom = include_str!("overlay/zoom.rs");
        let fn_end = "\n}\n";
        let spots: [(&str, &str, &str, &str); 13] = [
            (
                "CardRow 组件体",
                card_row,
                "pub fn CardRow(",
                "\n    view! {",
            ),
            ("run_pass", layout, "fn run_pass(", fn_end),
            ("fit_zoom", layout, "fn fit_zoom(", fn_end),
            ("counters_refit", layout, "fn counters_refit(", fn_end),
            ("counter_sig", layout, "fn counter_sig(", fn_end),
            ("fit_bodies_zoom", layout, "fn fit_bodies_zoom(", fn_end),
            ("measure_layout", markers, "fn measure_layout(", fn_end),
            ("chip_size", markers, "fn chip_size(", fn_end),
            ("measure_cut", deck_header, "fn measure_cut(", fn_end),
            ("paint_chips", opp_header, "fn paint_chips(", fn_end),
            ("chip_element", opp_header, "fn chip_element(", fn_end),
            ("run_repaint", overlay, "fn run_repaint(", fn_end),
            ("synergy_repaint", zoom, "fn synergy_repaint(", fn_end),
        ];
        for (name, src, anchor, end) in spots {
            let body = src
                .split(anchor)
                .nth(1)
                .and_then(|s| s.split(end).next())
                .unwrap_or_default();
            assert!(!body.is_empty(), "{name}：锚点没找到");
            assert!(
                tracked_dict_reads(body).is_empty(),
                "{name}：{:?}",
                tracked_dict_reads(body)
            );
        }
        // 自检：判据认得出追踪读，也不把 `attr.get(` 这类别的标识符算进来
        assert_eq!(tracked_dict_reads("let a = tr.fmt(k, &[]);"), ["tr.fmt("]);
        assert!(tracked_dict_reads("attr.get(x); tr.now().text(k)").is_empty());
    }

    fn dict(lang: &str, pairs: &[(&str, &str)]) -> I18n {
        I18n::new(
            lang.to_owned(),
            pairs
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect(),
        )
    }

    #[test]
    fn missing_key_falls_back_to_key_or_fallback() {
        let d = dict("zh-CN", &[("a.b", "甲")]);
        assert_eq!(d.text("a.b"), "甲");
        assert_eq!(d.text("x.y"), "x.y");
        assert_eq!(d.text_or("x.y", "Fallback"), "Fallback");
        assert_eq!(d.text_or("a.b", "Fallback"), "甲");
    }

    /// NEW-hmui-b1-06：首帧前的启动字典——壳上常驻几处给 index.html 的静态英文，其余缺键写空串（不闪原始键名）；
    /// 默认字典（单测 / 悬浮层 PoC）仍回显键名。
    #[test]
    fn boot_dict_shows_static_english_and_blanks_other_keys() {
        let boot = I18n::boot();
        assert_eq!(boot.text("nav.decklib"), "Library");
        assert_eq!(boot.text("app.title"), "HearthMate");
        assert_eq!(boot.text("deck.title"), "", "缺键写空串，不是键名");
        assert_eq!(boot.format("status.updateAvailable", &[("v", "1.0")]), "");
        assert_eq!(boot.text_or("fatal.dismiss", "Dismiss"), "Dismiss");
        assert_eq!(I18n::default().text("deck.title"), "deck.title");
        let host = I18n::new("zh-CN".to_owned(), HashMap::new());
        assert_eq!(
            host.text("deck.title"),
            "deck.title",
            "宿主字典照旧回显键名"
        );
    }

    /// NEW-r11-hmui-03：「缺键走回退」按字典有没有这个键判——首帧前的启动字典缺键写空串，按「取词结果 == 键名」判会把
    /// 空串当成译文、不走回退（`pages::t_or`、`ui_text::render` 的 `fallback` 都改调这两个方法）。
    #[test]
    fn fallback_checks_presence_not_echo_even_before_the_first_frame() {
        let tr = Tr::default();
        tr.set(I18n::boot());
        assert_eq!(tr.get("deck.title"), "", "启动字典缺键写空串");
        assert!(!tr.has("deck.title"));
        assert_eq!(
            tr.get_or("deck.title", "Deck".to_owned()),
            "Deck",
            "首帧前缺键走回退"
        );
        assert!(tr.has("nav.deck"));
        assert_eq!(tr.get_or("nav.deck", "x".to_owned()), "Deck");
        tr.set(dict("zh-CN", &[("a.b", "甲")]));
        assert_eq!(tr.get_or("a.b", "F".to_owned()), "甲");
        assert_eq!(
            tr.get_or("x.y", "F".to_owned()),
            "F",
            "宿主字典缺键同 TS tOr"
        );
        assert!(!tr.has("x.y"));
    }

    #[test]
    fn format_replaces_every_occurrence_in_var_order() {
        let d = dict("zh-CN", &[("k", "{a}-{b}-{a}")]);
        assert_eq!(d.format("k", &[("a", "1"), ("b", "2")]), "1-2-1");
        assert_eq!(d.format_or("missing", "{v} left", &[("v", "3")]), "3 left");
    }

    #[test]
    fn plural_category_zh_is_always_other_en_one_only_for_1() {
        assert_eq!(plural_category("zh-CN", 1), "other");
        assert_eq!(plural_category("en-US", 1), "one");
        assert_eq!(plural_category("en-US", 0), "other");
        assert_eq!(plural_category("en-US", 2), "other");
    }

    #[test]
    fn format_plural_picks_variant_only_when_present() {
        let en = dict("en-US", &[("c", "{n} cards"), ("c.one", "{n} card")]);
        assert_eq!(en.format_plural("c", 1, &[]), "1 card");
        assert_eq!(en.format_plural("c", 3, &[]), "3 cards");
        let en_no_variant = dict("en-US", &[("c", "{n} cards")]);
        assert_eq!(en_no_variant.format_plural("c", 1, &[]), "1 cards");
        let zh = dict("zh-CN", &[("c", "{n} 张"), ("c.one", "不该用")]);
        assert_eq!(zh.format_plural("c", 1, &[]), "1 张");
    }

    #[test]
    fn format_plural_lets_vars_override_n() {
        let en = dict("en-US", &[("c", "{n} games")]);
        assert_eq!(
            en.format_plural("c", 1200, &[("n", "1,200")]),
            "1,200 games"
        );
    }

    #[test]
    fn enum_text_empty_raw_missing_translation() {
        let d = dict("zh-CN", &[("class.MAGE", "法师")]);
        assert_eq!(d.enum_text("class", Some("MAGE"), ""), "法师");
        assert_eq!(d.enum_text("class", Some("DEMONHUNTER"), ""), "DEMONHUNTER");
        assert_eq!(d.enum_text("class", None, "未知"), "未知");
        assert_eq!(d.enum_text("class", Some(""), "未知"), "未知");
    }
}
