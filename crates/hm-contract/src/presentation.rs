//! 跨面板共用的展示原语：状态色档与可本地化文案。

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};

use crate::macros::contract;

/// 状态页一行的色档（`.kv` 行类；TS `app.ts` 的六态里状态行实际写出的五态，`sample` 不用于状态行）。
///
/// 缺省 `info`：同 TS `stateKind('')`（无状态的说明行）。只有 `err` / `warn` / `unknown` 计入健康汇总。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub enum StatusTone {
    #[serde(rename = "ok")]
    Ok,
    #[default]
    #[serde(rename = "info")]
    Info,
    #[serde(rename = "warn")]
    Warn,
    #[serde(rename = "err")]
    Err,
    #[serde(rename = "unknown")]
    Unknown,
}

/// [`UiText::format`]：要按界面语言本地化的数值（渲染层用 `Intl` 格式化，宿主不预先拼串）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub enum UiTextFormat {
    /// epoch ms → `new Date(num).toLocaleString(lang)`（TS `ui/statusRows.ts` 的 `localTime`）
    #[default]
    #[serde(rename = "localTime")]
    LocalTime,
    /// epoch ms → `new Date(num).toLocaleTimeString(lang, { hour: '2-digit', minute: '2-digit' })`
    ///（TS `ui/cardsStatus.ts` 的 `clockText`）
    #[serde(rename = "clock")]
    Clock,
    /// 字节数 → `formatByteCount(num, lang)`（TS `src/shared/format.ts`）
    #[serde(rename = "bytes")]
    Bytes,
}

contract! {
    /// 一段由宿主定稿的界面文案（WASM 批 2）：键 + 变量，渲染层只取词插值，不拼句。
    ///
    /// 渲染规则（按字段先到先得，与 TS `shared/i18n.ts` 的 `t` / `fmt` / `fmtPlural` 同口径）：
    /// 1. `parts` 有值：各段依次渲染，以分隔连接——`sepKey` 有值用 `t(sepKey)`，否则 `sep`（缺省空串）；
    /// 2. `key` 有值：字典里**没有**这个键且给了 `fallback` → 渲染 `fallback`；否则 `plural` 有值 →
    ///    `fmtPlural(key, plural, vars)`（`{n}` = `plural`，英文 n = 1 取 `<key>.one`），`vars` 有值 →
    ///    `fmt(key, vars)`，都没有 → `t(key)`（缺键显示键名本身）；每个变量值先按本规则渲染成串；
    /// 3. `raw` 有值：原样（路径 / 版本号 / 加速键 / 比分 / 宿主已格式化的数字）；
    /// 4. `format` + `num`：见 [`UiTextFormat`]；
    /// 5. 全缺省：空串。
    pub struct UiText {
        /// 文案键
        #[serde(skip_serializing_if = "Option::is_none")]
        pub key: Option<String>,
        /// 插值变量（`{name}` → 变量值渲染后的串）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub vars: Option<IndexMap<String, UiText>>,
        /// 走复数时的计数（`fmtPlural(key, n, vars)`）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub plural: Option<i64>,
        /// 字典里没有 `key` 时改用这段（TS `state.i18n[key] ?? fmtOr(…)` 一类回退）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub fallback: Option<Box<UiText>>,
        /// 原样文本
        #[serde(skip_serializing_if = "Option::is_none")]
        pub raw: Option<String>,
        /// 分段：各段渲染后以分隔连接
        #[serde(skip_serializing_if = "Option::is_none")]
        pub parts: Option<Vec<UiText>>,
        /// 分段的分隔文案键（`list.sep` / `list.sepClause`）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub sep_key: Option<String>,
        /// 分段的字面分隔（` · ` / ` / ` / `; ` / 换行）；`sepKey` 优先
        #[serde(skip_serializing_if = "Option::is_none")]
        pub sep: Option<String>,
        /// 本地化数值的格式
        #[serde(skip_serializing_if = "Option::is_none")]
        pub format: Option<UiTextFormat>,
        /// 本地化数值（epoch ms / 字节数）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub num: Option<f64>,
    }
}

impl UiText {
    /// `t(key)`。
    #[must_use]
    pub fn key(key: impl Into<String>) -> Self {
        Self {
            key: Some(key.into()),
            ..Self::default()
        }
    }

    /// 原样文本。
    #[must_use]
    pub fn raw(text: impl Into<String>) -> Self {
        Self {
            raw: Some(text.into()),
            ..Self::default()
        }
    }

    /// `fmt(key, vars)`（变量按给出的顺序）。
    #[must_use]
    pub fn with_vars(
        key: impl Into<String>,
        vars: impl IntoIterator<Item = (&'static str, UiText)>,
    ) -> Self {
        Self {
            key: Some(key.into()),
            vars: Some(vars.into_iter().map(|(k, v)| (k.to_string(), v)).collect()),
            ..Self::default()
        }
    }

    /// `fmtPlural(key, n, vars)`。
    #[must_use]
    pub fn plural(
        key: impl Into<String>,
        n: i64,
        vars: impl IntoIterator<Item = (&'static str, UiText)>,
    ) -> Self {
        let vars: IndexMap<String, UiText> =
            vars.into_iter().map(|(k, v)| (k.to_string(), v)).collect();
        Self {
            key: Some(key.into()),
            vars: (!vars.is_empty()).then_some(vars),
            plural: Some(n),
            ..Self::default()
        }
    }

    /// 各段以字面分隔连接。
    #[must_use]
    pub fn join(parts: Vec<UiText>, sep: impl Into<String>) -> Self {
        Self {
            parts: Some(parts),
            sep: Some(sep.into()),
            ..Self::default()
        }
    }

    /// 各段以 `t(sep_key)` 连接。
    #[must_use]
    pub fn join_key(parts: Vec<UiText>, sep_key: impl Into<String>) -> Self {
        Self {
            parts: Some(parts),
            sep_key: Some(sep_key.into()),
            ..Self::default()
        }
    }

    /// 按界面语言本地化的数值。
    #[must_use]
    pub fn localized(format: UiTextFormat, num: f64) -> Self {
        Self {
            format: Some(format),
            num: Some(num),
            ..Self::default()
        }
    }

    /// 字典里缺 `key` 时改用 `fallback`。
    #[must_use]
    pub fn or_missing(mut self, fallback: UiText) -> Self {
        self.fallback = Some(Box::new(fallback));
        self
    }
}
