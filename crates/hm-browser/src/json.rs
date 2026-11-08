//! 保序 JSON 值（与 JS 对象语义同构）。
//!
//! 冒烟场景按对象展开的语义拼（`J::spread`，同 `{ ...base, k: v }`），`JSON.stringify` 的输出键序就是插入序；
//! 页面量回来的对象、`summary.json` 也都是插入序。serde_json 本 crate 没开 `preserve_order`（锁文件里没有 indexmap），
//! 它的 `Map` 按键排序，所以这里自带一个保序的值类型：
//! - [`J::Undef`] 对应 JS 的 `undefined`：对象里的这个键序列化时跳过、数组里写 `null`（同 `JSON.stringify`）；
//! - [`J::set`] 是 JS 的赋值语义（已有键原位替换，没有则追加），对象展开就是逐键 `set`；
//! - 数字一律 f64，按 JS `Number#toString` 输出（`1280` 不带 `.0`、`1e-7`、`1e+21`），非有限数序列化成 `null`；
//! - [`to_fixed`] / [`js_round`] 是 `Number#toFixed` / `Math.round` 的逐位对齐（舍入规则与 Rust 的格式化不同）。

use std::fmt::Write as _;

use serde::de::{self, DeserializeSeed, MapAccess, SeqAccess, Visitor};

/// 保序 JSON 值。
#[derive(Clone, Debug, PartialEq)]
pub enum J {
    Undef,
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<J>),
    Obj(Vec<(String, J)>),
}

static UNDEF: J = J::Undef;

/// 拼对象：`jobj! { "k" => v, ... }`，值经 `J::from` 转换。
#[macro_export]
macro_rules! jobj {
    ($($k:expr => $v:expr),* $(,)?) => {
        $crate::json::J::Obj(vec![$((($k).to_string(), $crate::json::J::from($v))),*])
    };
}

impl J {
    pub fn obj() -> Self {
        J::Obj(Vec::new())
    }

    /// 解析 JSON 文本（重复键：值取最后一个、位置取第一次出现，同 `JSON.parse`）。
    pub fn parse(text: &str) -> Result<Self, serde_json::Error> {
        let mut de = serde_json::Deserializer::from_str(text);
        let v = Seed.deserialize(&mut de)?;
        de.end()?;
        Ok(v)
    }

    /// 取属性；不是对象或没有这个键时得 `undefined`。
    pub fn get(&self, key: &str) -> &J {
        match self {
            J::Obj(kv) => kv.iter().find(|(k, _)| k == key).map_or(&UNDEF, |(_, v)| v),
            _ => &UNDEF,
        }
    }

    /// 按路径取属性（`a.b.c`）。
    pub fn at(&self, path: &[&str]) -> &J {
        path.iter().fold(self, |cur, k| cur.get(k))
    }

    /// 数组下标；越界或不是数组时得 `undefined`。
    pub fn idx(&self, i: usize) -> &J {
        match self {
            J::Arr(items) => items.get(i).unwrap_or(&UNDEF),
            _ => &UNDEF,
        }
    }

    /// JS 赋值语义：已有键原位替换，没有则追加；自身不是对象时先变成空对象。
    pub fn set(&mut self, key: &str, value: impl Into<J>) {
        let value = value.into();
        if !matches!(self, J::Obj(_)) {
            *self = J::obj();
        }
        if let J::Obj(kv) = self {
            if let Some(slot) = kv.iter_mut().find(|(k, _)| k == key) {
                slot.1 = value;
            } else {
                kv.push((key.to_owned(), value));
            }
        }
    }

    /// 可变取属性（没有就先建一个 `undefined` 槽）。
    pub fn get_mut(&mut self, key: &str) -> &mut J {
        if !matches!(self, J::Obj(_)) {
            *self = J::obj();
        }
        let J::Obj(kv) = self else {
            unreachable!("上面已确保是对象")
        };
        let pos = match kv.iter().position(|(k, _)| k == key) {
            Some(pos) => pos,
            None => {
                kv.push((key.to_owned(), J::Undef));
                kv.len() - 1
            }
        };
        &mut kv[pos].1
    }

    /// `{ ...self, ...other }`：other 的每个键按赋值语义写进 self 的副本。
    pub fn spread(&self, other: J) -> J {
        let mut out = match self {
            J::Obj(_) => self.clone(),
            _ => J::obj(),
        };
        if let J::Obj(kv) = other {
            for (k, v) in kv {
                out.set(&k, v);
            }
        }
        out
    }

    /// 数组元素（不是数组时为空）。
    pub fn items(&self) -> &[J] {
        match self {
            J::Arr(items) => items,
            _ => &[],
        }
    }

    pub fn len(&self) -> usize {
        match self {
            J::Arr(items) => items.len(),
            J::Str(s) => s.encode_utf16().count(),
            _ => 0,
        }
    }

    pub fn is_null(&self) -> bool {
        matches!(self, J::Null)
    }

    pub fn is_undef(&self) -> bool {
        matches!(self, J::Undef)
    }

    /// `v === null || v === undefined`（`??` 的判据）。
    pub fn is_nullish(&self) -> bool {
        matches!(self, J::Null | J::Undef)
    }

    /// JS 真值。
    pub fn truthy(&self) -> bool {
        match self {
            J::Undef | J::Null => false,
            J::Bool(b) => *b,
            J::Num(n) => *n != 0.0 && !n.is_nan(),
            J::Str(s) => !s.is_empty(),
            J::Arr(_) | J::Obj(_) => true,
        }
    }

    /// JS `ToNumber`（关系运算 / 算术用）：`null` → 0，`undefined` → NaN。
    pub fn num(&self) -> f64 {
        match self {
            J::Undef => f64::NAN,
            J::Null => 0.0,
            J::Bool(b) => f64::from(u8::from(*b)),
            J::Num(n) => *n,
            J::Str(s) => {
                let t = s.trim();
                if t.is_empty() {
                    0.0
                } else {
                    t.parse().unwrap_or(f64::NAN)
                }
            }
            J::Arr(_) | J::Obj(_) => f64::NAN,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            J::Str(s) => Some(s),
            _ => None,
        }
    }

    /// JS `String(v)`（模板字符串插值）。
    pub fn js_string(&self) -> String {
        match self {
            J::Undef => "undefined".to_owned(),
            J::Null => "null".to_owned(),
            J::Bool(b) => b.to_string(),
            J::Num(n) => js_num(*n),
            J::Str(s) => s.clone(),
            J::Arr(items) => items
                .iter()
                .map(|v| {
                    if v.is_nullish() {
                        String::new()
                    } else {
                        v.js_string()
                    }
                })
                .collect::<Vec<_>>()
                .join(","),
            J::Obj(_) => "[object Object]".to_owned(),
        }
    }

    /// `JSON.stringify(v)`（紧凑）。顶层 `undefined` 得 `None`。
    pub fn stringify(&self) -> Option<String> {
        self.stringify_indent(0)
    }

    /// `JSON.stringify(v, null, indent)`。
    pub fn stringify_indent(&self, indent: usize) -> Option<String> {
        if self.is_undef() {
            return None;
        }
        let mut out = String::new();
        self.write(&mut out, indent, 0);
        Some(out)
    }

    /// 序列化，顶层 `undefined` 记作 `undefined`（打印用，同 `console.log(JSON.stringify(undefined))`）。
    pub fn to_compact(&self) -> String {
        self.stringify().unwrap_or_else(|| "undefined".to_owned())
    }

    fn write(&self, out: &mut String, indent: usize, level: usize) {
        match self {
            J::Undef | J::Null => out.push_str("null"),
            J::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
            J::Num(n) => {
                if n.is_finite() {
                    out.push_str(&js_num(*n));
                } else {
                    out.push_str("null");
                }
            }
            J::Str(s) => quote(out, s),
            J::Arr(items) => {
                if items.is_empty() {
                    out.push_str("[]");
                    return;
                }
                out.push('[');
                for (i, v) in items.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    newline(out, indent, level + 1);
                    v.write(out, indent, level + 1);
                }
                newline(out, indent, level);
                out.push(']');
            }
            J::Obj(kv) => {
                let mut first = true;
                for (k, v) in kv {
                    if v.is_undef() {
                        continue;
                    }
                    out.push(if first { '{' } else { ',' });
                    first = false;
                    newline(out, indent, level + 1);
                    quote(out, k);
                    out.push(':');
                    if indent > 0 {
                        out.push(' ');
                    }
                    v.write(out, indent, level + 1);
                }
                if first {
                    out.push_str("{}");
                } else {
                    newline(out, indent, level);
                    out.push('}');
                }
            }
        }
    }
}

fn newline(out: &mut String, indent: usize, level: usize) {
    if indent > 0 {
        out.push('\n');
        out.extend(std::iter::repeat_n(' ', indent * level));
    }
}

/// `JSON.stringify` 的字符串转义（QuoteJSONString）。
fn quote(out: &mut String, s: &str) {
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
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

/// 最短往返十进制位串与指数（`d.ddd × 10^exp` 的 `ddd` 与 `exp`）。
///
/// Rust 的 `{:e}` 已是最短往返位数，但「两个同样短、同样近」（真值恰在两者正中，如 f32 转来的 706.44000244140625）时
/// 取的是进位的那个；ECMA-262 Number::toString（V8 实现）取末位为偶数的那个。这里用精确展开判出这种平局并改取偶数。
fn shortest_digits(a: f64) -> (String, i32) {
    let parse = |sci: &str| {
        let (mant, exp) = sci.split_once('e').unwrap_or((sci, "0"));
        let digits: String = mant.chars().filter(char::is_ascii_digit).collect();
        (digits, exp.parse::<i32>().unwrap_or(0))
    };
    let (digits, exp) = parse(&format!("{a:e}"));
    let k = digits.len();
    // 精确展开（f64 的十进制展开有限；多取 40 位足以判断第 k+1 位之后是否全零）
    let (exact, exact_exp) = parse(&format!("{a:.*e}", k + 40));
    let tail = exact.get(k..).unwrap_or_default();
    let tie = exact_exp == exp && tail.starts_with('5') && tail[1..].bytes().all(|b| b == b'0');
    if !tie {
        return (digits, exp);
    }
    let trunc = &exact[..k];
    let last_even = trunc
        .bytes()
        .last()
        .is_some_and(|b| (b - b'0').is_multiple_of(2));
    if last_even {
        let t = trunc.trim_end_matches('0');
        return (
            if t.is_empty() {
                "0".to_owned()
            } else {
                t.to_owned()
            },
            exp,
        );
    }
    // 截断值末位加一（带进位）
    let mut ds: Vec<u8> = trunc.bytes().collect();
    let mut i = ds.len();
    let mut exp = exp;
    loop {
        if i == 0 {
            ds.insert(0, b'1');
            exp += 1;
            break;
        }
        i -= 1;
        if ds[i] == b'9' {
            ds[i] = b'0';
        } else {
            ds[i] += 1;
            break;
        }
    }
    let s = String::from_utf8(ds).unwrap_or_default();
    (s.trim_end_matches('0').to_owned(), exp)
}

/// JS `Number#toString()`（十进制）：最短往返位数，按 ECMA-262 Number::toString 的版式排。
pub fn js_num(x: f64) -> String {
    if x.is_nan() {
        return "NaN".to_owned();
    }
    if x == 0.0 {
        return "0".to_owned();
    }
    if x.is_infinite() {
        return if x > 0.0 { "Infinity" } else { "-Infinity" }.to_owned();
    }
    let (digits, exp) = shortest_digits(x.abs());
    let k = i32::try_from(digits.len()).unwrap_or(i32::MAX);
    let n = exp + 1;
    let zeros = |count: i32| "0".repeat(usize::try_from(count).unwrap_or(0));
    let body = if k <= n && n <= 21 {
        format!("{digits}{}", zeros(n - k))
    } else if 0 < n && n <= 21 {
        let (a, b) = digits.split_at(usize::try_from(n).unwrap_or(0));
        format!("{a}.{b}")
    } else if -6 < n && n <= 0 {
        format!("0.{}{digits}", zeros(-n))
    } else {
        let e = n - 1;
        let sign = if e >= 0 { '+' } else { '-' };
        let (a, b) = digits.split_at(1);
        if b.is_empty() {
            format!("{a}e{sign}{}", e.abs())
        } else {
            format!("{a}.{b}e{sign}{}", e.abs())
        }
    };
    if x < 0.0 {
        format!("-{body}")
    } else {
        body
    }
}

/// JS `Number#toFixed(digits)`：取最接近的 n / 10^digits，**恰好居中时取绝对值大的**（Rust 的 `{:.N}` 是银行家舍入）。
pub fn to_fixed(x: f64, digits: usize) -> String {
    if x.is_nan() {
        return "NaN".to_owned();
    }
    if x.abs() >= 1e21 {
        return js_num(x);
    }
    let neg = x < 0.0;
    let a = x.abs();
    // 精确十进制展开（f64 的展开有限；多取 60 位足以判断第 digits+1 位之后是否全零）
    let long = format!("{:.*}", digits + 60, a);
    let (int_part, frac) = long.split_once('.').unwrap_or((&long, ""));
    let tail = &frac[digits.min(frac.len())..];
    let tie = tail.starts_with('5') && tail[1..].bytes().all(|b| b == b'0');
    let body = if tie {
        // 截断到 digits 位再进一（十进制字符串加一，处理进位）
        let mut ds: Vec<u8> = int_part.bytes().chain(frac[..digits].bytes()).collect();
        let mut i = ds.len();
        loop {
            if i == 0 {
                ds.insert(0, b'1');
                break;
            }
            i -= 1;
            if ds[i] == b'9' {
                ds[i] = b'0';
            } else {
                ds[i] += 1;
                break;
            }
        }
        let s = String::from_utf8(ds).unwrap_or_default();
        let split = s.len() - digits;
        if digits == 0 {
            s
        } else {
            format!("{}.{}", &s[..split], &s[split..])
        }
    } else {
        format!("{:.*}", digits, a)
    };
    if neg {
        format!("-{body}")
    } else {
        body
    }
}

/// JS `Math.round`：恰好 .5 时朝 +∞ 取整。
pub fn js_round(x: f64) -> f64 {
    if !x.is_finite() {
        return x;
    }
    let f = x.floor();
    if x - f >= 0.5 {
        f + 1.0
    } else {
        f
    }
}

/// 按 UTF-16 码元截取前 n 个（`String#slice(0, n)`；不在代理对中间切开）。
pub fn js_slice_utf16(s: &str, n: usize) -> &str {
    let mut units = 0;
    for (i, c) in s.char_indices() {
        units += c.len_utf16();
        if units > n {
            return &s[..i];
        }
    }
    s
}

/// `String#padEnd` / `padStart`（按 UTF-16 码元计宽）。
pub fn pad_end(s: &str, width: usize) -> String {
    let len = s.encode_utf16().count();
    format!("{s}{}", " ".repeat(width.saturating_sub(len)))
}

pub fn pad_start(s: &str, width: usize) -> String {
    let len = s.encode_utf16().count();
    format!("{}{s}", " ".repeat(width.saturating_sub(len)))
}

/* ───────────── 转换 ───────────── */

impl From<&str> for J {
    fn from(s: &str) -> Self {
        J::Str(s.to_owned())
    }
}
impl From<String> for J {
    fn from(s: String) -> Self {
        J::Str(s)
    }
}
impl From<&String> for J {
    fn from(s: &String) -> Self {
        J::Str(s.clone())
    }
}
impl From<bool> for J {
    fn from(b: bool) -> Self {
        J::Bool(b)
    }
}
impl From<f64> for J {
    fn from(n: f64) -> Self {
        J::Num(n)
    }
}
macro_rules! from_int {
    ($($t:ty),*) => {$(
        impl From<$t> for J {
            fn from(n: $t) -> Self {
                J::Num(n as f64)
            }
        }
    )*};
}
from_int!(i32, i64, u32, u64, usize);
impl From<Vec<J>> for J {
    fn from(v: Vec<J>) -> Self {
        J::Arr(v)
    }
}
impl From<&J> for J {
    fn from(v: &J) -> Self {
        v.clone()
    }
}
impl<T: Into<J>> From<Option<T>> for J {
    fn from(v: Option<T>) -> Self {
        v.map_or(J::Null, Into::into)
    }
}

/* ───────────── 解析（serde_json 词法 + 保序装配） ───────────── */

struct Seed;

impl<'de> DeserializeSeed<'de> for Seed {
    type Value = J;
    fn deserialize<D: de::Deserializer<'de>>(self, d: D) -> Result<J, D::Error> {
        d.deserialize_any(JVisitor)
    }
}

struct JVisitor;

impl<'de> Visitor<'de> for JVisitor {
    type Value = J;

    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("JSON 值")
    }
    fn visit_unit<E>(self) -> Result<J, E> {
        Ok(J::Null)
    }
    fn visit_none<E>(self) -> Result<J, E> {
        Ok(J::Null)
    }
    fn visit_bool<E>(self, v: bool) -> Result<J, E> {
        Ok(J::Bool(v))
    }
    fn visit_i64<E>(self, v: i64) -> Result<J, E> {
        Ok(J::from(v))
    }
    fn visit_u64<E>(self, v: u64) -> Result<J, E> {
        Ok(J::from(v))
    }
    fn visit_f64<E>(self, v: f64) -> Result<J, E> {
        Ok(J::Num(v))
    }
    fn visit_str<E>(self, v: &str) -> Result<J, E> {
        Ok(J::Str(v.to_owned()))
    }
    fn visit_string<E>(self, v: String) -> Result<J, E> {
        Ok(J::Str(v))
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<J, A::Error> {
        let mut items = Vec::new();
        while let Some(v) = seq.next_element_seed(Seed)? {
            items.push(v);
        }
        Ok(J::Arr(items))
    }
    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<J, A::Error> {
        let mut obj = J::obj();
        while let Some(k) = map.next_key::<String>()? {
            let v = map.next_value_seed(Seed)?;
            obj.set(&k, v);
        }
        Ok(obj)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_print_like_js() {
        for (x, want) in [
            (1280.0, "1280"),
            (0.5, "0.5"),
            (-12.25, "-12.25"),
            (0.1 + 0.2, "0.30000000000000004"),
            (1e21, "1e+21"),
            (1.5e-7, "1.5e-7"),
            (0.000_001, "0.000001"),
            (123_456_789_012.5, "123456789012.5"),
            (-0.0, "0"),
            // f32 转来的值：精确展开 706.44000244140625 恰在两个 16 位候选正中，V8 取末位偶数
            (f64::from(706.44_f32), "706.4400024414062"),
            (f64::from(629.44_f32), "629.4400024414062"),
        ] {
            assert_eq!(js_num(x), want, "{x}");
        }
    }

    #[test]
    fn to_fixed_rounds_half_away_like_js() {
        assert_eq!(to_fixed(0.5, 0), "1");
        assert_eq!(to_fixed(2.5, 0), "3");
        assert_eq!(to_fixed(368.5, 0), "369");
        assert_eq!(to_fixed(-2.5, 0), "-3");
        assert_eq!(to_fixed(1.005, 2), "1.00"); // 1.005 的二进制略小于 1.005
        assert_eq!(to_fixed(9.95, 1), "9.9"); // 9.95 的二进制略小于 9.95
        assert_eq!(to_fixed(99.5, 0), "100");
        assert_eq!(to_fixed(12.0, 1), "12.0");
        assert_eq!(to_fixed(0.796_875, 3), "0.797");
    }

    #[test]
    fn math_round_matches_js() {
        assert!((js_round(2.5) - 3.0).abs() < f64::EPSILON);
        assert!((js_round(-2.5) + 2.0).abs() < f64::EPSILON);
        assert!(js_round(0.499_999_999_999_999_94).abs() < f64::EPSILON);
    }

    #[test]
    fn objects_keep_insertion_order_and_skip_undefined() {
        let mut v = J::parse(r#"{"b":1,"a":{"x":[1,2]},"c":"s"}"#).expect("合法 JSON");
        v.set("a", J::Undef);
        v.set("d", true);
        assert_eq!(v.to_compact(), r#"{"b":1,"c":"s","d":true}"#);
        let spread = v.spread(jobj! { "b" => 2, "e" => J::Null });
        assert_eq!(spread.to_compact(), r#"{"b":2,"c":"s","d":true,"e":null}"#);
        assert_eq!(
            jobj! { "a" => J::Arr(vec![]), "o" => J::obj(), "n" => J::Num(f64::INFINITY) }
                .stringify_indent(2)
                .expect("非 undefined"),
            "{\n  \"a\": [],\n  \"o\": {},\n  \"n\": null\n}"
        );
    }

    #[test]
    fn strings_escape_like_json_stringify() {
        assert_eq!(
            J::from("a\"b\\c\n\u{1}é").to_compact(),
            r#""a\"b\\c\n\u0001é""#
        );
    }
}
