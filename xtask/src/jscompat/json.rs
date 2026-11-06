//! JSON.parse / JSON.stringify 的 JS 语义实现。
//!
//! 数字一律 f64（Rust 的 `str::parse::<f64>` 与 JS 一样正确舍入），对象键按 JS 属性序（数组下标式的键
//! 升序排在最前，其余按插入序），字符串转义与 JSON.stringify 逐字节一致。不用 serde_json：它默认的
//! 浮点解析不保证正确舍入，也不按 JS 规则给整数键排序。

use std::collections::HashMap;
use std::fmt::Write as _;

const MAX_DEPTH: usize = 4096;

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum JsValue {
    Null,
    Bool(bool),
    Number(f64),
    String(String),
    Array(Vec<JsValue>),
    Object(JsObject),
}

/// 普通对象：键序即 JS 的 OrdinaryOwnPropertyKeys 序。
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct JsObject {
    entries: Vec<(String, JsValue)>,
}

impl JsObject {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn get(&self, key: &str) -> Option<&JsValue> {
        self.entries.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    pub(crate) fn contains(&self, key: &str) -> bool {
        self.entries.iter().any(|(k, _)| k == key)
    }

    /// `obj[key] = value`：已有的键原位改值；新键追加（数组下标式的键插进前段的升序位置）。
    pub(crate) fn set(&mut self, key: &str, value: JsValue) {
        if let Some(slot) = self.entries.iter_mut().find(|(k, _)| k == key) {
            slot.1 = value;
            return;
        }
        let at = match array_index(key) {
            Some(idx) => self
                .entries
                .iter()
                .position(|(k, _)| array_index(k).is_none_or(|other| other > idx))
                .unwrap_or(self.entries.len()),
            None => self.entries.len(),
        };
        self.entries.insert(at, (key.to_string(), value));
    }

    /// `delete obj[key]`
    pub(crate) fn remove(&mut self, key: &str) {
        self.entries.retain(|(k, _)| k != key);
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = (&str, &JsValue)> {
        self.entries.iter().map(|(k, v)| (k.as_str(), v))
    }

    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// 数组下标（< 2^32 - 1 的规范十进制整数串）。
fn array_index(key: &str) -> Option<u32> {
    let bytes = key.as_bytes();
    if bytes.is_empty() || bytes.len() > 10 || !bytes.iter().all(u8::is_ascii_digit) {
        return None;
    }
    if bytes.len() > 1 && bytes[0] == b'0' {
        return None;
    }
    let n: u64 = key.parse().ok()?;
    if n <= 4_294_967_294 {
        u32::try_from(n).ok()
    } else {
        None
    }
}

impl JsValue {
    /// `value.key`（非对象一律 undefined）
    pub(crate) fn get(&self, key: &str) -> Option<&JsValue> {
        match self {
            JsValue::Object(o) => o.get(key),
            _ => None,
        }
    }

    pub(crate) fn as_str(&self) -> Option<&str> {
        match self {
            JsValue::String(s) => Some(s.as_str()),
            _ => None,
        }
    }

    pub(crate) fn as_array(&self) -> Option<&[JsValue]> {
        match self {
            JsValue::Array(items) => Some(items.as_slice()),
            _ => None,
        }
    }

    /// JS 真值
    pub(crate) fn truthy(&self) -> bool {
        match self {
            JsValue::Null => false,
            JsValue::Bool(b) => *b,
            JsValue::Number(n) => *n != 0.0 && !n.is_nan(),
            JsValue::String(s) => !s.is_empty(),
            JsValue::Array(_) | JsValue::Object(_) => true,
        }
    }
}

/// 可能是 undefined（`None`）的值的 JS 真值
pub(crate) fn truthy(v: Option<&JsValue>) -> bool {
    v.is_some_and(JsValue::truthy)
}

/// `v === want`（want 是字符串）
pub(crate) fn is_str(v: Option<&JsValue>, want: &str) -> bool {
    matches!(v, Some(JsValue::String(s)) if s == want)
}

pub(crate) fn js_str(s: &str) -> JsValue {
    JsValue::String(s.to_string())
}

/// 对象字面量：值为 `None`（undefined）的键与 JSON.stringify 一样不出现。
pub(crate) fn obj(fields: Vec<(&str, Option<JsValue>)>) -> JsValue {
    let mut o = JsObject::new();
    for (k, v) in fields {
        if let Some(v) = v {
            o.set(k, v);
        }
    }
    JsValue::Object(o)
}

/// `Object.entries(value)`（对象按属性序；数组按下标；其它为空）
pub(crate) fn entries(value: &JsValue) -> Vec<(String, &JsValue)> {
    match value {
        JsValue::Object(o) => o.iter().map(|(k, v)| (k.to_string(), v)).collect(),
        JsValue::Array(items) => items
            .iter()
            .enumerate()
            .map(|(i, v)| (i.to_string(), v))
            .collect(),
        _ => Vec::new(),
    }
}

/// `String(value)` / 模板串 `${value}`（`None` 即 undefined）
pub(crate) fn to_js_string(v: Option<&JsValue>) -> String {
    match v {
        None => "undefined".to_string(),
        Some(JsValue::Null) => "null".to_string(),
        Some(JsValue::Bool(b)) => b.to_string(),
        Some(JsValue::Number(n)) => number_to_string(*n),
        Some(JsValue::String(s)) => s.clone(),
        Some(JsValue::Array(items)) => items
            .iter()
            .map(|item| match item {
                JsValue::Null => String::new(),
                other => to_js_string(Some(other)),
            })
            .collect::<Vec<_>>()
            .join(","),
        Some(JsValue::Object(_)) => "[object Object]".to_string(),
    }
}

/// ECMAScript Number::toString(10)：最短往返位数，指数阈值 1e21 / 1e-7。
pub(crate) fn number_to_string(n: f64) -> String {
    if n.is_nan() {
        return "NaN".to_string();
    }
    if n == 0.0 {
        return "0".to_string();
    }
    if n.is_infinite() {
        let word = if n > 0.0 { "Infinity" } else { "-Infinity" };
        return word.to_string();
    }
    if n < 0.0 {
        return format!("-{}", number_to_string(-n));
    }
    // `{:e}` 给出最短往返的有效数字（形如 1.2345e3 / 1e-7）
    let sci = format!("{n:e}");
    let (mantissa, exp) = sci.split_once('e').unwrap_or((sci.as_str(), "0"));
    let exp: i64 = exp.parse().unwrap_or(0);
    let digits: String = mantissa.chars().filter(|c| *c != '.').collect();
    let k = digits.len() as i64;
    let point = exp + 1;
    if (k..=21).contains(&point) {
        format!("{digits}{}", "0".repeat((point - k) as usize))
    } else if (1..=21).contains(&point) {
        let (int, frac) = digits.split_at(point as usize);
        format!("{int}.{frac}")
    } else if (-5..=0).contains(&point) {
        format!("0.{}{digits}", "0".repeat((-point) as usize))
    } else {
        let e = point - 1;
        let sign = if e < 0 { '-' } else { '+' };
        let (first, rest) = digits.split_at(1);
        if rest.is_empty() {
            format!("{first}e{sign}{}", e.abs())
        } else {
            format!("{first}.{rest}e{sign}{}", e.abs())
        }
    }
}

/// JSON.stringify 的字符串引号与转义
pub(crate) fn quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    quote_into(&mut out, s);
    out
}

fn quote_into(out: &mut String, s: &str) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if u32::from(c) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

/// `JSON.stringify(value, null, gap)`（gap 为空串即紧凑形态）
pub(crate) fn stringify(value: &JsValue, gap: &str) -> String {
    let mut out = String::new();
    write_value(&mut out, value, gap, "");
    out
}

fn write_value(out: &mut String, value: &JsValue, gap: &str, cur: &str) {
    match value {
        JsValue::Null => out.push_str("null"),
        JsValue::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        JsValue::Number(n) => {
            if n.is_finite() {
                out.push_str(&number_to_string(*n));
            } else {
                out.push_str("null");
            }
        }
        JsValue::String(s) => quote_into(out, s),
        JsValue::Array(items) => {
            if items.is_empty() {
                out.push_str("[]");
                return;
            }
            let inner = format!("{cur}{gap}");
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                if !gap.is_empty() {
                    out.push('\n');
                    out.push_str(&inner);
                }
                write_value(out, item, gap, &inner);
            }
            if !gap.is_empty() {
                out.push('\n');
                out.push_str(cur);
            }
            out.push(']');
        }
        JsValue::Object(o) => {
            if o.is_empty() {
                out.push_str("{}");
                return;
            }
            let inner = format!("{cur}{gap}");
            out.push('{');
            for (i, (k, v)) in o.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                if !gap.is_empty() {
                    out.push('\n');
                    out.push_str(&inner);
                }
                quote_into(out, k);
                out.push(':');
                if !gap.is_empty() {
                    out.push(' ');
                }
                write_value(out, v, gap, &inner);
            }
            if !gap.is_empty() {
                out.push('\n');
                out.push_str(cur);
            }
            out.push('}');
        }
    }
}

/// `JSON.parse(text)`（报错文字与 V8 不同，只保证接受 / 拒绝的口径一致）
pub(crate) fn parse(text: &str) -> crate::Result<JsValue> {
    let mut p = Parser { src: text, pos: 0 };
    p.skip_ws();
    let value = p.value(0)?;
    p.skip_ws();
    if p.pos < text.len() {
        return p.fail("JSON 末尾有多余内容");
    }
    Ok(value)
}

struct Parser<'a> {
    src: &'a str,
    pos: usize,
}

impl Parser<'_> {
    fn peek(&self) -> Option<u8> {
        self.src.as_bytes().get(self.pos).copied()
    }

    fn fail<T>(&self, what: &str) -> crate::Result<T> {
        Err(format!("JSON 解析失败：{what}（字节位置 {}）", self.pos).into())
    }

    fn skip_ws(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.pos += 1;
        }
    }

    fn value(&mut self, depth: usize) -> crate::Result<JsValue> {
        if depth > MAX_DEPTH {
            return self.fail("嵌套过深");
        }
        match self.peek() {
            Some(b'{') => self.object(depth),
            Some(b'[') => self.array(depth),
            Some(b'"') => Ok(JsValue::String(self.string()?)),
            Some(b't') => self.literal("true", JsValue::Bool(true)),
            Some(b'f') => self.literal("false", JsValue::Bool(false)),
            Some(b'n') => self.literal("null", JsValue::Null),
            Some(b'-' | b'0'..=b'9') => self.number(),
            Some(_) => self.fail("意外的字符"),
            None => self.fail("意外的结尾"),
        }
    }

    fn literal(&mut self, word: &str, value: JsValue) -> crate::Result<JsValue> {
        if self.src[self.pos..].starts_with(word) {
            self.pos += word.len();
            Ok(value)
        } else {
            self.fail("意外的字符")
        }
    }

    fn digits(&mut self) {
        while matches!(self.peek(), Some(b'0'..=b'9')) {
            self.pos += 1;
        }
    }

    fn number(&mut self) -> crate::Result<JsValue> {
        let start = self.pos;
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        match self.peek() {
            Some(b'0') => self.pos += 1,
            Some(b'1'..=b'9') => self.digits(),
            _ => return self.fail("数字格式不对"),
        }
        if self.peek() == Some(b'.') {
            self.pos += 1;
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return self.fail("小数点后缺数字");
            }
            self.digits();
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.pos += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return self.fail("指数缺数字");
            }
            self.digits();
        }
        match self.src[start..self.pos].parse::<f64>() {
            Ok(n) => Ok(JsValue::Number(n)),
            Err(_) => self.fail("数字格式不对"),
        }
    }

    fn string(&mut self) -> crate::Result<String> {
        self.pos += 1;
        let mut out = String::new();
        loop {
            let start = self.pos;
            let bytes = self.src.as_bytes();
            while self.pos < bytes.len()
                && bytes[self.pos] != b'"'
                && bytes[self.pos] != b'\\'
                && bytes[self.pos] >= 0x20
            {
                self.pos += 1;
            }
            out.push_str(&self.src[start..self.pos]);
            match self.peek() {
                Some(b'"') => {
                    self.pos += 1;
                    return Ok(out);
                }
                Some(b'\\') => self.escape(&mut out)?,
                Some(_) => return self.fail("字符串里有未转义的控制字符"),
                None => return self.fail("字符串没有结尾"),
            }
        }
    }

    fn hex4(&mut self) -> crate::Result<u32> {
        let Some(hex) = self.src.get(self.pos..self.pos + 4) else {
            return self.fail("\\u 后缺 4 位十六进制");
        };
        if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return self.fail("\\u 后缺 4 位十六进制");
        }
        let unit = u32::from_str_radix(hex, 16).unwrap_or(0xFFFD);
        self.pos += 4;
        Ok(unit)
    }

    fn escape(&mut self, out: &mut String) -> crate::Result<()> {
        self.pos += 1;
        let Some(c) = self.peek() else {
            return self.fail("转义没有结尾");
        };
        self.pos += 1;
        match c {
            b'"' => out.push('"'),
            b'\\' => out.push('\\'),
            b'/' => out.push('/'),
            b'b' => out.push('\u{8}'),
            b'f' => out.push('\u{c}'),
            b'n' => out.push('\n'),
            b'r' => out.push('\r'),
            b't' => out.push('\t'),
            b'u' => {
                let unit = self.hex4()?;
                if (0xD800..0xDC00).contains(&unit) && self.src[self.pos..].starts_with("\\u") {
                    let save = self.pos;
                    self.pos += 2;
                    let low = self.hex4()?;
                    if (0xDC00..0xE000).contains(&low) {
                        let code = 0x10000 + ((unit - 0xD800) << 10) + (low - 0xDC00);
                        out.push(char::from_u32(code).unwrap_or('\u{FFFD}'));
                    } else {
                        // 孤立代理项：Rust 字符串存不下，记成 U+FFFD
                        out.push('\u{FFFD}');
                        self.pos = save;
                    }
                } else {
                    out.push(char::from_u32(unit).unwrap_or('\u{FFFD}'));
                }
            }
            _ => return self.fail("未知的转义"),
        }
        Ok(())
    }

    fn array(&mut self, depth: usize) -> crate::Result<JsValue> {
        self.pos += 1;
        let mut items = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(JsValue::Array(items));
        }
        loop {
            self.skip_ws();
            items.push(self.value(depth + 1)?);
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b']') => {
                    self.pos += 1;
                    return Ok(JsValue::Array(items));
                }
                _ => return self.fail("数组里缺逗号或 ]"),
            }
        }
    }

    fn object(&mut self, depth: usize) -> crate::Result<JsValue> {
        self.pos += 1;
        let mut o = JsObject::new();
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(JsValue::Object(o));
        }
        loop {
            self.skip_ws();
            if self.peek() != Some(b'"') {
                return self.fail("对象键必须是字符串");
            }
            let key = self.string()?;
            self.skip_ws();
            if self.peek() != Some(b':') {
                return self.fail("对象键后缺冒号");
            }
            self.pos += 1;
            self.skip_ws();
            let value = self.value(depth + 1)?;
            o.set(&key, value);
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b'}') => {
                    self.pos += 1;
                    return Ok(JsValue::Object(o));
                }
                _ => return self.fail("对象里缺逗号或 }"),
            }
        }
    }
}

/// JS `Map`（字符串键）：插入序遍历，已有的键原位改值。
pub(crate) struct OrderedMap<V> {
    index: HashMap<String, usize>,
    entries: Vec<(String, V)>,
}

impl<V> Default for OrderedMap<V> {
    fn default() -> Self {
        Self {
            index: HashMap::new(),
            entries: Vec::new(),
        }
    }
}

impl<V> OrderedMap<V> {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn get(&self, key: &str) -> Option<&V> {
        self.index.get(key).map(|&i| &self.entries[i].1)
    }

    pub(crate) fn contains(&self, key: &str) -> bool {
        self.index.contains_key(key)
    }

    pub(crate) fn insert(&mut self, key: String, value: V) {
        if let Some(&i) = self.index.get(&key) {
            self.entries[i].1 = value;
            return;
        }
        self.index.insert(key.clone(), self.entries.len());
        self.entries.push((key, value));
    }

    pub(crate) fn get_or_insert_with(&mut self, key: &str, make: impl FnOnce() -> V) -> &mut V {
        let i = match self.index.get(key) {
            Some(&i) => i,
            None => {
                let i = self.entries.len();
                self.index.insert(key.to_string(), i);
                self.entries.push((key.to_string(), make()));
                i
            }
        };
        &mut self.entries[i].1
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = (&str, &V)> {
        self.entries.iter().map(|(k, v)| (k.as_str(), v))
    }

    pub(crate) fn keys(&self) -> impl Iterator<Item = &str> {
        self.entries.iter().map(|(k, _)| k.as_str())
    }

    /// JS `Map.prototype.size`
    pub(crate) fn size(&self) -> usize {
        self.entries.len()
    }
}

#[cfg(test)]
mod tests {
    use super::{number_to_string, stringify, JsValue};
    use crate::jscompat::json;

    #[test]
    fn number_to_string_matches_js() {
        assert_eq!(number_to_string(0.0), "0");
        assert_eq!(number_to_string(-0.0), "0");
        assert_eq!(number_to_string(7.0), "7");
        assert_eq!(number_to_string(0.62), "0.62");
        assert_eq!(number_to_string(0.05), "0.05");
        assert_eq!(number_to_string(-25.0), "-25");
        assert_eq!(number_to_string(1_758_268_800_200.0), "1758268800200");
        assert_eq!(number_to_string(1e21), "1e+21");
        assert_eq!(number_to_string(1.5e-7), "1.5e-7");
        assert_eq!(number_to_string(1e-6), "0.000001");
        assert_eq!(
            number_to_string(123_456_789_012_345_680_000.0),
            "123456789012345680000"
        );
    }

    #[test]
    fn parse_and_stringify_follow_js() {
        let v = json::parse(r#"{"b":1,"2":true,"a":[1.0,"x\u00e9\n"],"1":null,"b":2}"#).unwrap();
        assert_eq!(
            stringify(&v, ""),
            r#"{"1":null,"2":true,"b":2,"a":[1,"xé\n"]}"#
        );
        assert_eq!(
            stringify(&v, "  "),
            "{\n  \"1\": null,\n  \"2\": true,\n  \"b\": 2,\n  \"a\": [\n    1,\n    \"xé\\n\"\n  ]\n}"
        );
        assert!(json::parse("[1,]").is_err());
        assert!(json::parse("{\"a\":1} x").is_err());
        assert_eq!(
            json::parse("\"\\ud83d\\ude00\"").unwrap(),
            JsValue::String("😀".into())
        );
    }
}
