//! 取词：宿主通过 get-state 回包或 i18n 事件推送字典，前端将其保存在信号中。
//! 复数 zh / en 两档手写，不把 ICU 编进 wasm。
//!
//! 取词与插值规则：
//! - `t` 缺键显示键名；`text_or` / `format_or` 缺键回退调用点给的英文文案；
//! - `{name}` 占位逐个替换（全部出现处）；
//! - `fmt_plural` 在非 `other` 档且字典里有 `<key>.<cat>` 变体时用变体，`{n}` 自动注入、`vars` 里
//!   再给 n 时使用调用方的值。
//! - `enum_or_empty` / `enum_text` 带前缀的枚举翻译：raw 缺失 → 空值文案，缺译 → 原文。
//!
//! 纯逻辑都在 [`I18n`] 上（原生 `cargo test` 可测），[`Tr`] 只是包一层信号；事件回调 / 异步任务里
//! 取词用 [`Tr::now`] 拿一份不订阅的快照（`Arc` 克隆）。

use hm_contract::types::Lang;
use leptos::prelude::*;
use std::cell::Cell;
use std::collections::HashMap;
use std::sync::Arc;

thread_local! {
    /// 当前页面根组件登记的取词句柄：当动态列表或延迟重建脱离 Leptos `Owner` 链时兜底，避免 `expect_context::<Tr>()` 崩溃。
    static ROOT_TR: Cell<Option<Tr>> = const { Cell::new(None) };
}

/// 登记当前窗口根组件创建的 [`Tr`]，供 [`crate::components::use_tr`] 在缺少上下文时回退。
pub(crate) fn register_root_tr(tr: Tr) {
    ROOT_TR.with(|slot| slot.set(Some(tr)));
}

/// 读取仍然存活的根 [`Tr`]；若对应 `Owner` 已释放则自动清空槽位并返回 `None`。
pub(crate) fn root_tr() -> Option<Tr> {
    ROOT_TR.with(|slot| {
        let tr = slot.get()?;
        if tr.is_alive() {
            Some(tr)
        } else {
            slot.set(None);
            None
        }
    })
}

/// 一份字典（语言 + 键值）。`Arc` 让信号里的克隆是 O(1)。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct I18n {
    lang: String,
    dict: Arc<HashMap<String, String>>,
    /// 首帧前的启动字典（[`I18n::boot`]）：缺键写空串而不是键名，宿主字典一到即换掉
    boot: bool,
}

/// 宿主字典到达前主窗壳的英文文案，页面名称与当前英文导航一致。
/// 其余键在首帧前写空串——不把 `nav.status` / `deck.title` 这类原始键名闪给用户。
const BOOT_TEXT: [(&str, &str); 8] = [
    ("app.title", "HearthMate"),
    ("nav.status", "Home"),
    ("nav.deck", "Deck"),
    ("nav.decklib", "Library"),
    ("nav.matches", "Matches"),
    ("nav.arena", "Arena"),
    ("nav.settings", "Settings"),
    ("status.title", "Home"),
];

/// 按 vars 顺序逐项替换 {k}，替换该占位的全部出现处。
fn fill(template: String, vars: &[(&str, &str)]) -> String {
    let mut out = template;
    for (k, v) in vars {
        out = out.replace(&format!("{{{k}}}"), v);
    }
    out
}

/// 复数档只有 one 与 other：en-US 且 n 恰为 1 时用 one，其他情况均为 other。
/// 不引入 ICU；负数也按此显式条件处理。
pub fn plural_category(lang: &str, n: i64) -> &'static str {
    if Lang::from_tag(lang) == Lang::EnUs && n == 1 {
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

    /// 缺键回退键名；启动字典例外，缺键返回空串。
    pub fn text(&self, key: &str) -> String {
        match self.dict.get(key) {
            Some(v) => v.clone(),
            None if self.boot => String::new(),
            None => key.to_owned(),
        }
    }

    /// 缺键时返回调用方给定的回退文案。
    pub fn text_or(&self, key: &str, fallback: &str) -> String {
        self.dict
            .get(key)
            .cloned()
            .unwrap_or_else(|| fallback.to_owned())
    }

    pub fn has(&self, key: &str) -> bool {
        self.dict.contains_key(key)
    }

    /// 先取词，再按 vars 顺序替换全部占位。
    pub fn format(&self, key: &str, vars: &[(&str, &str)]) -> String {
        fill(self.text(key), vars)
    }

    /// 取词缺键时使用 fallback，再按 vars 顺序替换占位。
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

    /// 按复数档选词并插值；自动提供 n，调用方显式传 n 时使用调用方值。
    pub fn format_plural(&self, key: &str, n: i64, vars: &[(&str, &str)]) -> String {
        let n_text = n.to_string();
        let mut all: Vec<(&str, &str)> = Vec::with_capacity(vars.len() + 1);
        if !vars.iter().any(|(k, _)| *k == "n") {
            all.push(("n", n_text.as_str()));
        }
        all.extend_from_slice(vars);
        fill(self.text(&self.plural_key(key, n)), &all)
    }

    /// 按前缀查枚举翻译：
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

    /// 底层信号是否仍存活（所属 `Owner` 未释放）。
    pub(crate) fn is_alive(self) -> bool {
        self.0.try_with_untracked(|_| ()).is_some()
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

    /// Full keyword labels shared by hand chips, summoned rows and opponent hand row tips.
    #[inline(never)]
    pub fn mechanic_labels(self, markers: &[hm_contract::types::TrackedMechanic]) -> Vec<String> {
        markers
            .iter()
            .map(|m| self.get(&format!("marker.{}", m.as_str())))
            .collect()
    }

    #[inline(never)]
    pub fn keyword_labels(self, labels: &[hm_contract::types::UiText]) -> Vec<String> {
        labels
            .iter()
            .map(|label| crate::ui_text::render(self, label, ""))
            .collect()
    }

    /// 拼装牌两半文案连成一句：中文直接相接，英文以空格分开；缺一半时不留多余空白。
    #[inline(never)]
    pub fn assemble_text(self, text: &hm_contract::types::AssembleComponentVM) -> String {
        self.0.with(|d| {
            let (halves, sep) = if Lang::from_tag(&d.lang) == Lang::ZhCn {
                (&text.zh, "")
            } else {
                (&text.en, " ")
            };
            halves.join(sep).trim().to_owned()
        })
    }

    #[inline(never)]
    pub fn assemble_tip(
        self,
        rows: &mut Vec<(String, String)>,
        text: Option<&hm_contract::types::AssembleComponentVM>,
    ) {
        if let Some(text) = text {
            rows.push((self.get("marker.ASSEMBLE"), self.assemble_text(text)));
        }
    }

    /// 字典里有没有这个键（订阅字典）。「缺键走回退」一律按它判，不按「取词结果 == 键名」判：首帧前的启动字典缺键写
    /// 空串，按键名判会把空串当成译文、不走回退。
    pub fn has(self, key: &str) -> bool {
        self.0.with(|d| d.has(key))
    }

    /// 订阅字典并取词；缺键时使用给定文案，启动字典同样遵守该回退规则。
    pub fn get_or(self, key: &str, fallback: String) -> String {
        self.0
            .with(|d| d.dict.get(key).cloned())
            .unwrap_or(fallback)
    }

    /// 当前字典的快照（不订阅；事件回调 / 异步任务里取词用，`Arc` 克隆是 O(1)）。组件体、rAF / 量布局回调同样用它：
    /// 那里不在追踪上下文，追踪读（`get` / `fmt` / `t` …）取值相同，但 debug 构建每次都打 reactive_graph
    /// 会产生追踪上下文告警，因此此类读取使用不订阅快照。
    pub fn now(self) -> I18n {
        self.0.try_get_untracked().unwrap_or_default()
    }

    /// 当前字典的快照（**订阅**字典：放进 `Effect` 里随换字典重跑，如把字典抄给 `fatal.rs`）。
    pub fn tracked(self) -> I18n {
        self.0.get()
    }

    /// 带前缀的枚举翻译：raw 缺失时返回空串，缺译时返回原文。
    pub fn enum_or_empty(self, prefix: &str, raw: Option<&str>) -> String {
        self.0.with(|d| d.enum_text(prefix, raw, ""))
    }

    /// 订阅字典，取词并按 vars 顺序替换占位。
    pub fn fmt(self, key: &str, vars: &[(&str, &str)]) -> String {
        self.0.with(|d| d.format(key, vars))
    }

    /// 订阅字典并按复数规则取词；n 自动填入，调用方显式提供 n 时优先使用调用方值。
    pub fn fmt_plural(self, key: &str, n: i64, vars: &[(&str, &str)]) -> String {
        self.0.with(|d| d.format_plural(key, n, vars))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

    /// 启动字典使用当前英文页面名称，其余缺键写空串（不闪原始键名）；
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

    /// 「缺键走回退」按字典有没有这个键判——首帧前的启动字典缺键写空串，按「取词结果 == 键名」判会把
    /// 空串当成译文而漏掉 fallback；验证 pages::t_or 与 ui_text::render 共用的取词入口。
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
        assert_eq!(plural_category("en-GB", 1), "one");
        assert_eq!(plural_category("EN-US", 1), "one");
        assert_eq!(plural_category("fr", 1), "one");
        assert_eq!(plural_category("", 1), "other");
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

    /// 拼装文案：中文两半直接相接、英文空格相接，缺一半时不留首尾空白。
    #[test]
    fn assemble_text_joins_halves_per_language() {
        use hm_contract::types::AssembleComponentVM;
        let text = |en: [&str; 2], zh: [&str; 2]| AssembleComponentVM {
            en: en.map(str::to_owned),
            zh: zh.map(str::to_owned),
        };
        let both = text(
            ["Deal 3 damage.", "Draw a card."],
            ["造成3点伤害。", "抽一张牌。"],
        );
        let tr = Tr::default();
        tr.set(dict("zh-CN", &[]));
        assert_eq!(tr.assemble_text(&both), "造成3点伤害。抽一张牌。");
        tr.set(dict("en-US", &[]));
        assert_eq!(tr.assemble_text(&both), "Deal 3 damage. Draw a card.");
        let half = text(["", "Draw a card."], ["造成3点伤害。", ""]);
        assert_eq!(tr.assemble_text(&half), "Draw a card.");
        tr.set(dict("zh-CN", &[]));
        assert_eq!(tr.assemble_text(&half), "造成3点伤害。");
        tr.set(dict("", &[]));
        assert_eq!(tr.assemble_text(&both), "造成3点伤害。抽一张牌。");
        tr.set(dict("ZH-CN", &[]));
        assert_eq!(tr.assemble_text(&both), "造成3点伤害。抽一张牌。");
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
