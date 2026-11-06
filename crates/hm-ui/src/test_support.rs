//! 原生单测共用的小件。

use std::collections::HashMap;

use crate::i18n::{I18n, Tr};

/// 带一份最小 zh-CN 字典的取词句柄：只给出用例要看值的键，其余回显键名（同 TS `t()`）。
pub(crate) fn tr_with(pairs: &[(&str, &str)]) -> Tr {
    let tr = Tr::default();
    let dict: HashMap<String, String> = pairs
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect();
    tr.set(I18n::new("zh-CN".to_owned(), dict));
    tr
}
