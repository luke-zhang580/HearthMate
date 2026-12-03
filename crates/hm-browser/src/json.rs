//! JS 语义的 JSON 值：在 [`serde_json::Value`] 上补齐 JS 对象与 `JSON.stringify` 的口径（[`JsExt`] 与几个构造函数）。
//!
//! 冒烟场景按对象展开的语义拼（`JsExt::spread`，同 `{ ...base, k: v }`），`JSON.stringify` 的输出键序就是插入序；
//! 页面量回来的对象、`summary.json` 也都是插入序。本 crate 的 serde_json 开着 `preserve_order`（见 Cargo.toml），
//! `Map` 按插入序；其余与 JS 的差别由这里补齐：
//! - JSON 写不出的 `undefined`、`NaN`、`±Infinity` 记成只有一个键 [`JS_ONLY`] 的对象（值是 JS `String(v)`，见 [`undef`] /
//!   [`num`]），只经本模块读写：取不到的属性 / 下标得 `undefined`；对象里值为 `undefined` 的键序列化时跳过、数组里写 `null`，
//!   非有限数写 `null`（同 `JSON.stringify`）；
//! - [`JsExt::set`] 是 JS 的赋值语义（已有键原位替换，没有则追加），对象展开就是逐键 `set`；
//! - 数字一律存 f64（同 JS 的 Number），按 JS `Number#toString` 输出（`1280` 不带 `.0`、`1e-7`、`1e+21`）。输出只走
//!   [`JsExt::stringify`] 这一族：serde 的序列化 / `Display` 会把数字写成 `1280.0`、把 `undefined` 写成标记对象；
//! - 相等用 [`JsExt::same`]（对象按键序逐对比、数字按 f64 比，`NaN` 不等于自身）；`Value` 自带的 `==` 不看键序，
//!   两个 `NaN` 标记也算相等；
//! - [`to_fixed`] / [`js_round`] 是 `Number#toFixed` / `Math.round` 的逐位对齐（舍入规则与 Rust 的格式化不同）。

//!
//! 保留的理论边界：只含 `\u0000hm-js` 一个键且值为字符串的普通对象会与内部标记冲突，
//! 被解释为 `undefined` 或非有限数；调用方不得把这种保留形状当普通对象传入。
//! `jobj!` 只用于键不重复的构造；JSON 文本中的重复键则按 [`parse`] 的最后值、首次位置规则处理。

use std::fmt::Write as _;
use std::sync::LazyLock;

use serde_json::{Map, Number, Value};

/// JSON 写不出的 JS 值（`undefined` / `NaN` / `±Infinity`）的标记键：`{ JS_ONLY: String(v) }`。
const JS_ONLY: &str = "\u{0}hm-js";

static UNDEF: LazyLock<Value> = LazyLock::new(undef);

/// 拼对象：`jobj! { "k" => v, ... }`，值经 [`js`] 转换。
#[macro_export]
macro_rules! jobj {
    ($($k:expr => $v:expr),* $(,)?) => {
        ::serde_json::Value::Object(
            [$((($k).to_string(), $crate::json::js($v))),*]
                .into_iter()
                .collect::<::serde_json::Map<::std::string::String, ::serde_json::Value>>(),
        )
    };
}

/// 解析 JSON 文本（重复键：值取最后一个、位置取第一次出现，同 `JSON.parse`）；数字一律存 f64。
pub fn parse(text: &str) -> Result<Value, serde_json::Error> {
    let mut v: Value = serde_json::from_str(text)?;
    numbers_to_f64(&mut v);
    Ok(v)
}

/// serde 把整数解析成 i64 / u64：改存 f64，与 [`num`] 造出来的数字同一表示（派生的 `==` 才一致）。
pub(crate) fn numbers_to_f64(v: &mut Value) {
    match v {
        Value::Number(n) => {
            if let Some(f) = n.as_f64().and_then(Number::from_f64) {
                *n = f;
            }
        }
        Value::Array(items) => items.iter_mut().for_each(numbers_to_f64),
        Value::Object(kv) => kv.values_mut().for_each(numbers_to_f64),
        _ => {}
    }
}

/// 数字：有限数存 f64；`NaN` / `±Infinity` 存标记对象（序列化写 `null`，[`JsExt::num`] 读回原值）。
pub fn num(x: f64) -> Value {
    Number::from_f64(x).map_or_else(|| js_only(&js_num(x)), Value::Number)
}

/// JS 的 `undefined`（放进对象的键序列化时跳过，见 [`JsExt::stringify`]）。
pub fn undef() -> Value {
    js_only("undefined")
}

fn js_only(s: &str) -> Value {
    let mut kv = Map::new();
    kv.insert(JS_ONLY.to_owned(), Value::String(s.to_owned()));
    Value::Object(kv)
}

/// 按 JS 的类型看一个值：标记对象还原成 `undefined` / 非有限数。
enum Kind<'a> {
    Undef,
    Null,
    Bool(bool),
    Num(f64),
    Str(&'a str),
    Arr(&'a [Value]),
    Obj(&'a Map<String, Value>),
}

fn kind(v: &Value) -> Kind<'_> {
    match v {
        Value::Null => Kind::Null,
        Value::Bool(b) => Kind::Bool(*b),
        Value::Number(n) => Kind::Num(n.as_f64().unwrap_or(f64::NAN)),
        Value::String(s) => Kind::Str(s),
        Value::Array(items) => Kind::Arr(items),
        Value::Object(kv) => match marker(kv) {
            Some("undefined") => Kind::Undef,
            Some("Infinity") => Kind::Num(f64::INFINITY),
            Some("-Infinity") => Kind::Num(f64::NEG_INFINITY),
            Some(_) => Kind::Num(f64::NAN),
            None => Kind::Obj(kv),
        },
    }
}

/// 标记对象里记的 `String(v)`；普通对象为 None。
fn marker(kv: &Map<String, Value>) -> Option<&str> {
    if kv.len() == 1 {
        kv.get(JS_ONLY).and_then(Value::as_str)
    } else {
        None
    }
}

/// 自身不是对象（含标记）时先换成空对象，返回它的键值表。
fn object_mut(v: &mut Value) -> &mut Map<String, Value> {
    if v.as_obj().is_none() {
        *v = Value::Object(Map::new());
    }
    match v {
        Value::Object(kv) => kv,
        _ => unreachable!("上面已确保是对象"),
    }
}

/// [`Value`] 上的 JS 语义操作。取属性叫 `prop` / `prop_mut`（避开 `Value::get` / `get_mut`，那两个返回 `Option`）；
/// `is_null` / `as_str` 用 `Value` 自带的（标记对象不是 `null` 也不是字符串，口径相同）。
pub trait JsExt {
    /// 取属性；不是对象或没有这个键时得 `undefined`。
    fn prop(&self, key: &str) -> &Value;
    /// 按路径取属性（`a.b.c`）。
    fn at(&self, path: &[&str]) -> &Value;
    /// 数组下标；越界或不是数组时得 `undefined`。
    fn idx(&self, i: usize) -> &Value;
    /// JS 赋值语义：已有键原位替换，没有则追加；自身不是对象时先变成空对象。
    fn set(&mut self, key: &str, value: impl IntoJs);
    /// 可变取属性（没有就先建一个 `undefined` 槽；自身不是对象时先变成空对象）。
    fn prop_mut(&mut self, key: &str) -> &mut Value;
    /// `{ ...self, ...other }`：other 的每个键按赋值语义写进 self 的副本。
    fn spread(&self, other: Value) -> Value;
    /// 数组元素（不是数组时为空）。
    fn items(&self) -> &[Value];
    /// 数组长度 / 字符串的 UTF-16 码元数，其余为 0。
    fn len(&self) -> usize;
    fn is_undef(&self) -> bool;
    /// `v === null || v === undefined`（`??` 的判据）。
    fn is_nullish(&self) -> bool;
    /// JS 真值。
    fn truthy(&self) -> bool;
    /// JS `ToNumber`（关系运算 / 算术用）：`null` → 0，`undefined` → NaN。
    fn num(&self) -> f64;
    /// 是数字（含 `NaN` / `±Infinity`）时的值。
    fn as_num(&self) -> Option<f64>;
    /// 是对象（不含 `undefined` / 非有限数的标记）时的键值表。
    fn as_obj(&self) -> Option<&Map<String, Value>>;
    /// 同 [`JsExt::as_obj`]，按值取出。
    fn into_obj(self) -> Option<Map<String, Value>>;
    /// JS `String(v)`（模板字符串插值）。
    fn js_string(&self) -> String;
    /// `JSON.stringify(v)`（紧凑）。顶层 `undefined` 得 `None`。
    fn stringify(&self) -> Option<String>;
    /// `JSON.stringify(v, null, indent)`。
    fn stringify_indent(&self, indent: usize) -> Option<String>;
    /// 序列化，顶层 `undefined` 记作 `undefined`（打印用，同 `console.log(JSON.stringify(undefined))`）。
    fn to_compact(&self) -> String;
    /// 逐项相等：对象按键序逐对比（含值为 `undefined` 的键）、数字按 f64 比（`NaN` 不等于自身，`0` 等于 `-0`）。
    fn same(&self, other: &Value) -> bool;
}

impl JsExt for Value {
    fn prop(&self, key: &str) -> &Value {
        match kind(self) {
            Kind::Obj(kv) => kv.get(key).unwrap_or(&UNDEF),
            _ => &UNDEF,
        }
    }

    fn at(&self, path: &[&str]) -> &Value {
        path.iter().fold(self, |cur, k| cur.prop(k))
    }

    fn idx(&self, i: usize) -> &Value {
        match self {
            Value::Array(items) => items.get(i).unwrap_or(&UNDEF),
            _ => &UNDEF,
        }
    }

    fn set(&mut self, key: &str, value: impl IntoJs) {
        let value = value.into_js();
        object_mut(self).insert(key.to_owned(), value);
    }

    fn prop_mut(&mut self, key: &str) -> &mut Value {
        object_mut(self).entry(key).or_insert_with(undef)
    }

    fn spread(&self, other: Value) -> Value {
        let mut out = match self.as_obj() {
            Some(_) => self.clone(),
            None => Value::Object(Map::new()),
        };
        if let Some(kv) = other.into_obj() {
            for (k, v) in kv {
                out.set(&k, v);
            }
        }
        out
    }

    fn items(&self) -> &[Value] {
        match self {
            Value::Array(items) => items,
            _ => &[],
        }
    }

    fn len(&self) -> usize {
        match self {
            Value::Array(items) => items.len(),
            Value::String(s) => s.encode_utf16().count(),
            _ => 0,
        }
    }

    fn is_undef(&self) -> bool {
        matches!(kind(self), Kind::Undef)
    }

    fn is_nullish(&self) -> bool {
        matches!(kind(self), Kind::Null | Kind::Undef)
    }

    fn truthy(&self) -> bool {
        match kind(self) {
            Kind::Undef | Kind::Null => false,
            Kind::Bool(b) => b,
            Kind::Num(n) => n != 0.0 && !n.is_nan(),
            Kind::Str(s) => !s.is_empty(),
            Kind::Arr(_) | Kind::Obj(_) => true,
        }
    }

    fn num(&self) -> f64 {
        match kind(self) {
            Kind::Undef => f64::NAN,
            Kind::Null => 0.0,
            Kind::Bool(b) => f64::from(u8::from(b)),
            Kind::Num(n) => n,
            Kind::Str(s) => {
                let t = s.trim();
                if t.is_empty() {
                    0.0
                } else {
                    t.parse().unwrap_or(f64::NAN)
                }
            }
            Kind::Arr(_) | Kind::Obj(_) => f64::NAN,
        }
    }

    fn as_num(&self) -> Option<f64> {
        match kind(self) {
            Kind::Num(n) => Some(n),
            _ => None,
        }
    }

    fn as_obj(&self) -> Option<&Map<String, Value>> {
        match kind(self) {
            Kind::Obj(kv) => Some(kv),
            _ => None,
        }
    }

    fn into_obj(self) -> Option<Map<String, Value>> {
        match self {
            Value::Object(kv) if marker(&kv).is_none() => Some(kv),
            _ => None,
        }
    }

    fn js_string(&self) -> String {
        match kind(self) {
            Kind::Undef => "undefined".to_owned(),
            Kind::Null => "null".to_owned(),
            Kind::Bool(b) => b.to_string(),
            Kind::Num(n) => js_num(n),
            Kind::Str(s) => s.to_owned(),
            Kind::Arr(items) => items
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
            Kind::Obj(_) => "[object Object]".to_owned(),
        }
    }

    fn stringify(&self) -> Option<String> {
        self.stringify_indent(0)
    }

    fn stringify_indent(&self, indent: usize) -> Option<String> {
        if self.is_undef() {
            return None;
        }
        let mut out = String::new();
        write(self, &mut out, indent, 0);
        Some(out)
    }

    fn to_compact(&self) -> String {
        self.stringify().unwrap_or_else(|| "undefined".to_owned())
    }

    fn same(&self, other: &Value) -> bool {
        match (kind(self), kind(other)) {
            (Kind::Undef, Kind::Undef) | (Kind::Null, Kind::Null) => true,
            (Kind::Bool(a), Kind::Bool(b)) => a == b,
            (Kind::Num(a), Kind::Num(b)) => a == b,
            (Kind::Str(a), Kind::Str(b)) => a == b,
            (Kind::Arr(a), Kind::Arr(b)) => {
                a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.same(y))
            }
            (Kind::Obj(a), Kind::Obj(b)) => {
                a.len() == b.len()
                    && a.iter()
                        .zip(b)
                        .all(|((ka, va), (kb, vb))| ka == kb && va.same(vb))
            }
            _ => false,
        }
    }
}

fn write(v: &Value, out: &mut String, indent: usize, level: usize) {
    match kind(v) {
        Kind::Undef | Kind::Null => out.push_str("null"),
        Kind::Bool(b) => out.push_str(if b { "true" } else { "false" }),
        Kind::Num(n) => {
            if n.is_finite() {
                out.push_str(&js_num(n));
            } else {
                out.push_str("null");
            }
        }
        Kind::Str(s) => quote(out, s),
        Kind::Arr(items) => {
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
                write(v, out, indent, level + 1);
            }
            newline(out, indent, level);
            out.push(']');
        }
        Kind::Obj(kv) => {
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
                write(v, out, indent, level + 1);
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

/// 转成 [`Value`]：数字一律存 f64（见 [`num`]），`None` 为 `null`。
pub trait IntoJs {
    fn into_js(self) -> Value;
}

/// [`IntoJs`] 的函数形式（`jobj!` 的值、`.map(js)`）。
pub fn js(v: impl IntoJs) -> Value {
    v.into_js()
}

impl IntoJs for Value {
    fn into_js(self) -> Value {
        self
    }
}
impl IntoJs for &Value {
    fn into_js(self) -> Value {
        self.clone()
    }
}
impl IntoJs for &str {
    fn into_js(self) -> Value {
        Value::String(self.to_owned())
    }
}
impl IntoJs for String {
    fn into_js(self) -> Value {
        Value::String(self)
    }
}
impl IntoJs for &String {
    fn into_js(self) -> Value {
        Value::String(self.clone())
    }
}
impl IntoJs for bool {
    fn into_js(self) -> Value {
        Value::Bool(self)
    }
}
impl IntoJs for f64 {
    fn into_js(self) -> Value {
        num(self)
    }
}
macro_rules! into_js_int {
    ($($t:ty),*) => {$(
        impl IntoJs for $t {
            fn into_js(self) -> Value {
                num(self as f64)
            }
        }
    )*};
}
into_js_int!(i32, i64, u32, u64, usize);
impl IntoJs for Vec<Value> {
    fn into_js(self) -> Value {
        Value::Array(self)
    }
}
impl<T: IntoJs> IntoJs for Option<T> {
    fn into_js(self) -> Value {
        self.map_or(Value::Null, IntoJs::into_js)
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
        let mut v = parse(r#"{"b":1,"a":{"x":[1,2]},"c":"s"}"#).expect("合法 JSON");
        v.set("a", undef());
        v.set("d", true);
        assert_eq!(v.to_compact(), r#"{"b":1,"c":"s","d":true}"#);
        let spread = v.spread(jobj! { "b" => 2, "e" => Value::Null });
        assert_eq!(spread.to_compact(), r#"{"b":2,"c":"s","d":true,"e":null}"#);
        // 键原位留着：再赋值回到第二位
        v.set("a", 0);
        assert_eq!(v.to_compact(), r#"{"b":1,"a":0,"c":"s","d":true}"#);
        assert_eq!(
            jobj! { "a" => Value::Array(vec![]), "o" => jobj! {}, "n" => num(f64::INFINITY) }
                .stringify_indent(2)
                .expect("非 undefined"),
            "{\n  \"a\": [],\n  \"o\": {},\n  \"n\": null\n}"
        );
    }

    #[test]
    fn strings_escape_like_json_stringify() {
        assert_eq!(js("a\"b\\c\n\u{1}é").to_compact(), r#""a\"b\\c\n\u0001é""#);
    }

    #[test]
    fn undefined_differs_from_null() {
        let v = jobj! { "n" => Value::Null };
        let missing = v.prop("x");
        assert!(missing.is_undef() && missing.is_nullish() && !missing.is_null());
        assert!(missing.num().is_nan());
        assert_eq!(missing.js_string(), "undefined");
        assert_eq!(missing.stringify(), None);
        assert_eq!(missing.to_compact(), "undefined");
        let null = v.prop("n");
        assert!(null.is_null() && null.is_nullish() && !null.is_undef());
        assert_eq!(null.num(), 0.0);
        assert_eq!(null.js_string(), "null");
        assert_eq!(js(vec![undef(), Value::Null]).to_compact(), "[null,null]");
        assert_eq!(js(vec![undef(), js(1)]).js_string(), ",1");
        assert!(v.at(&["n", "x"]).is_undef() && v.idx(0).is_undef());
        assert!(json_undef_is_not_object() && v.into_obj().is_some_and(|kv| kv.len() == 1));
    }

    fn json_undef_is_not_object() -> bool {
        undef().as_obj().is_none()
            && undef().into_obj().is_none()
            && num(f64::NAN).into_obj().is_none()
    }

    #[test]
    fn non_finite_numbers_read_back_and_print_null() {
        let nan = num(f64::NAN);
        assert!(nan.num().is_nan() && !nan.truthy() && !nan.is_nullish());
        assert_eq!(nan.js_string(), "NaN");
        assert_eq!(nan.to_compact(), "null");
        assert!(!nan.same(&num(f64::NAN)));
        let inf = num(f64::NEG_INFINITY);
        assert_eq!(inf.num(), f64::NEG_INFINITY);
        assert_eq!(inf.as_num(), Some(f64::NEG_INFINITY));
        assert!(inf.truthy() && inf.as_obj().is_none() && inf.prop("x").is_undef());
        assert_eq!(js(vec![inf]).js_string(), "-Infinity");
    }

    #[test]
    fn numbers_are_stored_as_f64() {
        let v =
            parse(r#"{"i":1280,"n":-3,"f":1.0,"big":12345678901234567890}"#).expect("合法 JSON");
        assert_eq!(
            v.to_compact(),
            r#"{"i":1280,"n":-3,"f":1,"big":12345678901234567000}"#
        );
        assert_eq!(*v.prop("i"), num(1280.0));
        assert_eq!(*v.prop("f"), js(1));
        assert!(v.prop("n").same(&js(-3_i64)));
        assert!(num(-0.0).same(&num(0.0)));
    }

    #[test]
    fn same_compares_keys_in_order() {
        let a = parse(r#"{"x":1,"y":2}"#).expect("合法 JSON");
        let b = parse(r#"{"y":2,"x":1}"#).expect("合法 JSON");
        assert!(a.same(&a.clone()) && !a.same(&b));
        assert_eq!(a, b, "Value 自带的 == 不看键序");
        assert!(!jobj! { "x" => 1, "u" => undef() }.same(&jobj! { "x" => 1 }));
        assert!(undef().same(&undef()) && !undef().same(&Value::Null));
    }

    #[test]
    fn parse_keeps_first_position_of_duplicate_keys() {
        let v = parse(r#"{"a":1,"b":2,"a":3}"#).expect("合法 JSON");
        assert_eq!(v.to_compact(), r#"{"a":3,"b":2}"#);
    }

    #[test]
    fn prop_mut_and_set_turn_non_objects_into_objects() {
        let mut v = js(1);
        v.prop_mut("a").set("b", "x");
        assert_eq!(v.to_compact(), r#"{"a":{"b":"x"}}"#);
        let mut w = jobj! {};
        let _ = w.prop_mut("slot");
        assert_eq!(w.to_compact(), "{}");
        w.set("slot", 2);
        assert_eq!(w.to_compact(), r#"{"slot":2}"#);
        assert_eq!(js("𝄞a").len(), 3);
    }
}
