//! 原生单测共用的小件：手写的最小字典（只给出用例要看值的键）与仓库里的真字典（`locales/*.json`）。

use std::collections::HashMap;

use crate::i18n::{I18n, Tr};

const ZH_CN: &str = include_str!("../../../locales/zh-CN.json");
const EN_US: &str = include_str!("../../../locales/en-US.json");

fn pairs_dict(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect()
}

/// 指定语言的最小字典：只给出用例要看值的键，其余回显键名（同 TS `t()`）；同一个键写两次时后写的算。
pub(crate) fn i18n_with(lang: &str, pairs: &[(&str, &str)]) -> I18n {
    I18n::new(lang.to_owned(), pairs_dict(pairs))
}

/// 带一份最小字典的取词句柄（[`i18n_with`]），指定语言（复数 / 按语言分支的取词用）。
pub(crate) fn tr_lang_with(lang: &str, pairs: &[(&str, &str)]) -> Tr {
    let tr = Tr::default();
    tr.set(i18n_with(lang, pairs));
    tr
}

/// 带一份最小 zh-CN 字典的取词句柄（[`tr_lang_with`]）。
pub(crate) fn tr_with(pairs: &[(&str, &str)]) -> Tr {
    tr_lang_with("zh-CN", pairs)
}

/// 仓库里的真字典（`locales/zh-CN.json` / `locales/en-US.json`）。
pub(crate) fn locale(lang: &str) -> HashMap<String, String> {
    let raw = match lang {
        "zh-CN" => ZH_CN,
        "en-US" => EN_US,
        other => panic!("没有 {other} 的字典"),
    };
    serde_json::from_str(raw).expect("字典是键 → 文案的 JSON 对象")
}

/// 真字典（[`locale`]）。
pub(crate) fn i18n_locale(lang: &str) -> I18n {
    I18n::new(lang.to_owned(), locale(lang))
}

/// 真字典的取词句柄（[`locale`]）：用例按仓库里的现行文案比对。
pub(crate) fn tr_locale(lang: &str) -> Tr {
    let tr = Tr::default();
    tr.set(i18n_locale(lang));
    tr
}
