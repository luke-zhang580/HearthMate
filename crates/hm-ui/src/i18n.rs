//! 取词（台账 §4.2 i18n 行）：字典由宿主整份推送（`get-state` 回包的 `i18n`），放进一个信号；
//! 复数 zh / en 两档手写，不把 ICU 编进 wasm。
//!
//! 与 TS `renderer/src/shared/i18n.ts` 同口径：缺键显示键名；`{name}` 占位逐个替换；
//! `fmt_plural` 在非 `other` 档且字典里有 `<key>.<cat>` 变体时用变体。
//!
//! 取词一律写成 `tr.t("键")`：根仓库的 `scripts/i18n-audit.mjs --check` 扫 `crates/**/*.rs` 里的
//! `.t("…")` 调用并核对键在 locales 里存在，这样 hm-ui 的静态键也在门禁之内。

use leptos::prelude::*;
use std::collections::HashMap;
use std::sync::Arc;

/// 一份字典（语言 + 键值）。`Arc` 让信号里的克隆是 O(1)。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct I18n {
    lang: String,
    dict: Arc<HashMap<String, String>>,
}

impl I18n {
    pub fn new(lang: String, dict: HashMap<String, String>) -> Self {
        Self {
            lang,
            dict: Arc::new(dict),
        }
    }

    /// 缺键时回退键名本身（同 TS `t()`）。
    fn text(&self, key: &str) -> String {
        self.dict
            .get(key)
            .cloned()
            .unwrap_or_else(|| key.to_owned())
    }

    fn has(&self, key: &str) -> bool {
        self.dict.contains_key(key)
    }
}

/// `{k}` → v 逐个替换（同 TS `fmt()`）。
fn fill(template: String, vars: &[(&str, &str)]) -> String {
    let mut out = template;
    for (k, v) in vars {
        out = out.replace(&format!("{{{k}}}"), v);
    }
    out
}

/// 复数档：zh 恒为 other；en 只有 1 → one（台账 §4.2：两档手写，不引 ICU）。
fn plural_category(lang: &str, n: i64) -> &'static str {
    if lang.starts_with("en") && n == 1 {
        "one"
    } else {
        "other"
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
    /// 换字典（宿主推新字典 / 样例模式读到 locales 文件时）。
    pub fn set(self, i18n: I18n) {
        self.0.set(i18n);
    }

    /// 只换字典、保留语言（`i18n` 事件的载荷只有键值表）。
    pub fn set_dict(self, dict: HashMap<String, String>) {
        self.0.update(|d| d.dict = Arc::new(dict));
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

    /// 带前缀的枚举翻译（同 TS `tEnumOr(prefix, raw, '')`）：raw 缺失 → 空串；缺译 → 原文。
    pub fn enum_or_empty(self, prefix: &str, raw: Option<&str>) -> String {
        let Some(raw) = raw.filter(|r| !r.is_empty()) else {
            return String::new();
        };
        let key = format!("{prefix}.{raw}");
        self.0.with(|d| {
            if d.has(&key) {
                d.text(&key)
            } else {
                raw.to_owned()
            }
        })
    }

    /// 占位替换（同 TS `fmt()`）。
    pub fn fmt(self, key: &str, vars: &[(&str, &str)]) -> String {
        fill(self.get(key), vars)
    }

    /// 复数（同 TS `fmtPlural()`）：`n` 自动作为 `{n}` 填入。
    pub fn fmt_plural(self, key: &str, n: i64, vars: &[(&str, &str)]) -> String {
        let n_text = n.to_string();
        let mut all: Vec<(&str, &str)> = vec![("n", n_text.as_str())];
        all.extend_from_slice(vars);
        self.0.with(|d| {
            let cat = plural_category(&d.lang, n);
            let variant = format!("{key}.{cat}");
            let chosen = if cat != "other" && d.has(&variant) {
                variant.as_str()
            } else {
                key
            };
            fill(d.text(chosen), &all)
        })
    }
}
