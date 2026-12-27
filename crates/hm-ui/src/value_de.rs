//! 只认对象形态的 `&Value` 反序列化后端 [`ObjDe`]（体积规约 W-9 的延伸）。
//!
//! 与 `serde_json` 的 `impl Deserializer for &Value` 逐方法同口径（取值、错误种类与文案、「没读完的元素 / 键」检查），
//! 只有一处不同：**结构体只收 JSON 对象**（`deserialize_struct` 遇到数组报 `invalid type: sequence`）。serde 的 derive
//! 给每个结构体同时生成「按键读」（`visit_map`）与「按位置读」（`visit_seq`）两条路，`serde_json` 的 `&Value` 后端
//! 两条都会调到，于是每个契约结构体的位置读法也整份链进 wasm；宿主序列化结构体恒为对象（serde derive 的
//! `serialize_struct`），位置读法从不会被走到。经本后端解码时 `visit_seq` 不被实例化，链接期即剥掉。
//!
//! 嵌套的值（对象的值、数组的元素、枚举的载荷）继续经本后端，同一类型在 wasm 里只有这一份解码代码——调用方必须把
//! 「同一批类型」的解码一律交给它（整帧解码 `state::decode_frame`、回放），否则同一类型会被两个后端各编一份。

use serde::de::value::BorrowedStrDeserializer;
use serde::de::{
    DeserializeSeed, EnumAccess, Error as _, Expected, IntoDeserializer, MapAccess, SeqAccess,
    Unexpected, VariantAccess, Visitor,
};
use serde::Deserializer;
use serde_json::{Error, Map, Value};

/// 只认对象形态结构体的 `&Value` 反序列化器（见模块文档）。
#[derive(Clone, Copy)]
pub(crate) struct ObjDe<'de>(pub(crate) &'de Value);

#[cold]
fn unexpected(v: &Value) -> Unexpected<'_> {
    match v {
        Value::Null => Unexpected::Unit,
        Value::Bool(b) => Unexpected::Bool(*b),
        Value::Number(n) => match (n.as_u64(), n.as_i64()) {
            (Some(u), _) => Unexpected::Unsigned(u),
            (None, Some(i)) => Unexpected::Signed(i),
            (None, None) => Unexpected::Float(n.as_f64().unwrap_or(f64::NAN)),
        },
        Value::String(s) => Unexpected::Str(s),
        Value::Array(_) => Unexpected::Seq,
        Value::Object(_) => Unexpected::Map,
    }
}

#[cold]
pub(crate) fn invalid_type(v: &Value, exp: &dyn Expected) -> Error {
    Error::invalid_type(unexpected(v), exp)
}

#[inline(never)]
fn expect_array(v: &Value) -> Result<&[Value], Error> {
    match v {
        Value::Array(items) => Ok(items),
        other => Err(invalid_type(other, &"a sequence")),
    }
}

#[inline(never)]
pub(crate) fn expect_map(v: &Value) -> Result<&Map<String, Value>, Error> {
    match v {
        Value::Object(map) => Ok(map),
        other => Err(invalid_type(other, &"a map")),
    }
}

#[inline(never)]
pub(crate) fn val_unit(v: &Value) -> Result<(), Error> {
    match v {
        Value::Null => Ok(()),
        other => Err(invalid_type(other, &"unit")),
    }
}

#[inline(never)]
pub(crate) fn val_bool(v: &Value) -> Result<bool, Error> {
    match v {
        Value::Bool(b) => Ok(*b),
        other => Err(invalid_type(other, &"a boolean")),
    }
}

#[inline(never)]
pub(crate) fn val_string(v: &Value) -> Result<String, Error> {
    match v {
        Value::String(s) => Ok(s.clone()),
        other => Err(invalid_type(other, &"a string")),
    }
}

#[inline(never)]
pub(crate) fn val_i64(v: &Value) -> Result<i64, Error> {
    match v {
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                Ok(i)
            } else if let Some(u) = n.as_u64() {
                Err(Error::invalid_value(Unexpected::Unsigned(u), &"i64"))
            } else {
                Err(invalid_type(v, &"i64"))
            }
        }
        other => Err(invalid_type(other, &"i64")),
    }
}

#[inline(never)]
pub(crate) fn val_u64(v: &Value) -> Result<u64, Error> {
    match v {
        Value::Number(n) => {
            if let Some(u) = n.as_u64() {
                Ok(u)
            } else if let Some(i) = n.as_i64() {
                Err(Error::invalid_value(Unexpected::Signed(i), &"u64"))
            } else {
                Err(invalid_type(v, &"u64"))
            }
        }
        other => Err(invalid_type(other, &"u64")),
    }
}

/// 兼容新版 `{ request, escape }` 与旧版裸 `u64` 的宿主池浮窗收起事件载荷。
#[inline(never)]
pub(crate) fn val_played_pool_dismiss(v: &Value) -> Result<(u64, bool), Error> {
    match v {
        Value::Number(_) => Ok((val_u64(v)?, false)),
        Value::Object(map) => {
            let req = map
                .get("request")
                .ok_or_else(|| Error::missing_field("request"))
                .and_then(val_u64)?;
            let esc = map.get("escape").and_then(Value::as_bool).unwrap_or(false);
            Ok((req, esc))
        }
        other => Err(invalid_type(other, &"played pool dismiss payload")),
    }
}

#[inline(never)]
pub(crate) fn val_u32(v: &Value) -> Result<u32, Error> {
    match v {
        Value::Number(n) => {
            if let Some(u) = n.as_u64() {
                u32::try_from(u).map_err(|_| Error::invalid_value(Unexpected::Unsigned(u), &"u32"))
            } else if let Some(i) = n.as_i64() {
                Err(Error::invalid_value(Unexpected::Signed(i), &"u32"))
            } else {
                Err(invalid_type(v, &"u32"))
            }
        }
        other => Err(invalid_type(other, &"u32")),
    }
}

#[inline(never)]
pub(crate) fn val_u16(v: &Value) -> Result<u16, Error> {
    match v {
        Value::Number(n) => {
            if let Some(u) = n.as_u64() {
                u16::try_from(u).map_err(|_| Error::invalid_value(Unexpected::Unsigned(u), &"u16"))
            } else if let Some(i) = n.as_i64() {
                Err(Error::invalid_value(Unexpected::Signed(i), &"u16"))
            } else {
                Err(invalid_type(v, &"u16"))
            }
        }
        other => Err(invalid_type(other, &"u16")),
    }
}

#[inline(never)]
pub(crate) fn val_u8(v: &Value) -> Result<u8, Error> {
    match v {
        Value::Number(n) => {
            if let Some(u) = n.as_u64() {
                u8::try_from(u).map_err(|_| Error::invalid_value(Unexpected::Unsigned(u), &"u8"))
            } else if let Some(i) = n.as_i64() {
                Err(Error::invalid_value(Unexpected::Signed(i), &"u8"))
            } else {
                Err(invalid_type(v, &"u8"))
            }
        }
        other => Err(invalid_type(other, &"u8")),
    }
}

#[inline(never)]
pub(crate) fn val_i32(v: &Value) -> Result<i32, Error> {
    match v {
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                i32::try_from(i).map_err(|_| Error::invalid_value(Unexpected::Signed(i), &"i32"))
            } else if let Some(u) = n.as_u64() {
                Err(Error::invalid_value(Unexpected::Unsigned(u), &"i32"))
            } else {
                Err(invalid_type(v, &"i32"))
            }
        }
        other => Err(invalid_type(other, &"i32")),
    }
}

#[inline(never)]
pub(crate) fn val_usize(v: &Value) -> Result<usize, Error> {
    match v {
        Value::Number(n) => {
            if let Some(u) = n.as_u64() {
                usize::try_from(u)
                    .map_err(|_| Error::invalid_value(Unexpected::Unsigned(u), &"usize"))
            } else if let Some(i) = n.as_i64() {
                Err(Error::invalid_value(Unexpected::Signed(i), &"usize"))
            } else {
                Err(invalid_type(v, &"usize"))
            }
        }
        other => Err(invalid_type(other, &"usize")),
    }
}

#[inline(never)]
pub(crate) fn val_f64(v: &Value) -> Result<f64, Error> {
    match v {
        Value::Number(n) => n.as_f64().ok_or_else(|| invalid_type(v, &"f64")),
        other => Err(invalid_type(other, &"f64")),
    }
}

struct ArrayLen(usize);

impl Expected for ArrayLen {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "an array of length {}", self.0)
    }
}

/// 树上基础类型解码接口：不经 `ObjDe` / `serde::Visitor`，由非泛型函数直接读取 `serde_json::Value`。
pub(crate) trait FromTree: Sized {
    fn from_tree(v: &Value) -> Result<Self, Error>;
}

impl FromTree for bool {
    fn from_tree(v: &Value) -> Result<Self, Error> {
        val_bool(v)
    }
}

impl FromTree for String {
    fn from_tree(v: &Value) -> Result<Self, Error> {
        val_string(v)
    }
}

impl FromTree for i64 {
    fn from_tree(v: &Value) -> Result<Self, Error> {
        val_i64(v)
    }
}

impl FromTree for u64 {
    fn from_tree(v: &Value) -> Result<Self, Error> {
        val_u64(v)
    }
}

impl FromTree for u32 {
    fn from_tree(v: &Value) -> Result<Self, Error> {
        val_u32(v)
    }
}

impl FromTree for u16 {
    fn from_tree(v: &Value) -> Result<Self, Error> {
        val_u16(v)
    }
}

impl FromTree for u8 {
    fn from_tree(v: &Value) -> Result<Self, Error> {
        val_u8(v)
    }
}

impl FromTree for i32 {
    fn from_tree(v: &Value) -> Result<Self, Error> {
        val_i32(v)
    }
}

impl FromTree for usize {
    fn from_tree(v: &Value) -> Result<Self, Error> {
        val_usize(v)
    }
}

impl FromTree for f64 {
    fn from_tree(v: &Value) -> Result<Self, Error> {
        val_f64(v)
    }
}

impl FromTree for Value {
    fn from_tree(v: &Value) -> Result<Self, Error> {
        Ok(v.clone())
    }
}

impl FromTree for Map<String, Value> {
    fn from_tree(v: &Value) -> Result<Self, Error> {
        expect_map(v).cloned()
    }
}

impl FromTree for hm_contract::presentation::UiText {
    fn from_tree(v: &Value) -> Result<Self, Error> {
        crate::tree_de::ui_text(v)
    }
}

impl<T: FromTree> FromTree for Option<T> {
    fn from_tree(v: &Value) -> Result<Self, Error> {
        if v.is_null() {
            Ok(None)
        } else {
            T::from_tree(v).map(Some)
        }
    }
}

impl<T: FromTree> FromTree for Vec<T> {
    fn from_tree(v: &Value) -> Result<Self, Error> {
        seq_with(v, T::from_tree)
    }
}

impl<T: FromTree, const N: usize> FromTree for [T; N] {
    fn from_tree(v: &Value) -> Result<Self, Error> {
        let items = expect_array(v)?;
        if items.len() != N {
            return Err(Error::invalid_length(items.len(), &ArrayLen(N)));
        }
        let mut vec = Vec::with_capacity(N);
        for elem in items {
            vec.push(T::from_tree(elem)?);
        }
        vec.try_into()
            .map_err(|_| Error::invalid_length(items.len(), &ArrayLen(N)))
    }
}

#[inline(never)]
fn for_each_slice(
    items: &[Value],
    push: &mut dyn FnMut(&Value) -> Result<(), Error>,
) -> Result<(), Error> {
    for elem in items {
        push(elem)?;
    }
    Ok(())
}

/// 数组元素走同一份树上解码函数，错误口径与 Vec 经 ObjDe 相同。
pub(crate) fn seq_with<T>(
    v: &Value,
    item: fn(&Value) -> Result<T, Error>,
) -> Result<Vec<T>, Error> {
    let items = expect_array(v)?;
    let mut out = Vec::with_capacity(items.len());
    for_each_slice(items, &mut |elem| {
        out.push(item(elem)?);
        Ok(())
    })?;
    Ok(out)
}

/// 数组 → `visit_seq`，元素经本后端；访问者没读完即报错（同 `serde_json` 的 `visit_array_ref`）。
fn visit_array<'de, V: Visitor<'de>>(array: &'de [Value], visitor: V) -> Result<V::Value, Error> {
    let len = array.len();
    let mut seq = ObjSeq(array.iter());
    let out = visitor.visit_seq(&mut seq)?;
    if seq.0.len() == 0 {
        Ok(out)
    } else {
        Err(Error::invalid_length(len, &"fewer elements in array"))
    }
}

/// 对象 → `visit_map`，值经本后端；访问者没读完即报错（同 `serde_json` 的 `&Map::deserialize_any`）。
fn visit_object<'de, V: Visitor<'de>>(
    object: &'de Map<String, Value>,
    visitor: V,
) -> Result<V::Value, Error> {
    let len = object.len();
    let mut map = ObjMap {
        iter: object.iter(),
        value: None,
    };
    let out = visitor.visit_map(&mut map)?;
    if map.iter.len() == 0 {
        Ok(out)
    } else {
        Err(Error::invalid_length(len, &"fewer elements in map"))
    }
}

/// 结构体名作 `Expected`：与 derive 的 `expecting`（`struct Name`）同文，供 [`Fields::of`] 报非对象。
struct StructName(&'static str);

impl Expected for StructName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "struct {}", self.0)
    }
}

/// 树上的逐字段读取器。字段缺失或类型错误立即返回，整帧交由状态入口拒收。
/// 成功值与 derive 相同；同时存在多个错误时按声明顺序报告首个错误。
pub(crate) struct Fields<'de> {
    obj: &'de Map<String, Value>,
}

impl<'de> Fields<'de> {
    /// 结构体入口：不是对象时与 derive 同文报 `invalid type: …, expected struct {name}`。
    #[inline(never)]
    pub(crate) fn of(v: &'de Value, name: &'static str) -> Result<Self, Error> {
        match v {
            Value::Object(obj) => Ok(Self { obj }),
            other => Err(invalid_type(other, &StructName(name))),
        }
    }

    /// 非泛型按名查键，避免 400+ 个字段调用点各自内联 IndexMap 查找与缺键报错。
    #[inline(never)]
    fn get_key(&self, key: &'static str) -> Option<&'de Value> {
        self.obj.get(key)
    }

    #[inline(never)]
    fn get_req(&self, key: &'static str) -> Result<&'de Value, Error> {
        self.obj.get(key).ok_or_else(|| Error::missing_field(key))
    }

    #[inline(never)]
    fn get_non_null(&self, key: &'static str) -> Option<&'de Value> {
        match self.obj.get(key) {
            None | Some(Value::Null) => None,
            Some(v) => Some(v),
        }
    }

    /// 必填字段；不为错误字段构造无效的缺省值。
    #[inline]
    pub(crate) fn req<T: FromTree>(&self, key: &'static str) -> Result<T, Error> {
        T::from_tree(self.get_req(key)?)
    }

    /// 缺键取缺省值的字段：`Option<T>`（derive 缺键即 `None`，有无 `#[serde(default)]` 同义）与 `#[serde(default)]` 字段。
    #[inline]
    pub(crate) fn opt<T: FromTree + Default>(&self, key: &'static str) -> Result<T, Error> {
        match self.get_key(key) {
            Some(v) => T::from_tree(v),
            None => Ok(T::default()),
        }
    }

    /// `#[serde(default)]` 非 `Option` 字段：缺键取 `Default::default()`，`null` 交给手写解码 `f` 报错（同 serde）。
    #[inline]
    pub(crate) fn default_with<T: Default>(
        &self,
        key: &'static str,
        f: fn(&'de Value) -> Result<T, Error>,
    ) -> Result<T, Error> {
        match self.get_key(key) {
            Some(v) => f(v),
            None => Ok(T::default()),
        }
    }

    /// `#[serde(default = "fn")]` 非 `Option` 字段：缺键调 `fallback()`，`null` 交给树读取器报错（同 serde）。
    #[inline]
    pub(crate) fn default_or<T: FromTree>(
        &self,
        key: &'static str,
        fallback: fn() -> T,
    ) -> Result<T, Error> {
        match self.get_key(key) {
            Some(v) => T::from_tree(v),
            None => Ok(fallback()),
        }
    }

    /// `#[serde(default = "fn")]` 非 `Option` 手写子树字段：缺键调 `fallback()`，`null` 交给 `f` 报错（同 serde）。
    #[inline]
    pub(crate) fn default_or_with<T>(
        &self,
        key: &'static str,
        f: fn(&'de Value) -> Result<T, Error>,
        fallback: fn() -> T,
    ) -> Result<T, Error> {
        match self.get_key(key) {
            Some(v) => f(v),
            None => Ok(fallback()),
        }
    }

    /// 必填字段，值用手写解码 `f`（嵌套的手写结构体）。
    #[inline]
    pub(crate) fn req_with<T>(
        &self,
        key: &'static str,
        f: fn(&'de Value) -> Result<T, Error>,
    ) -> Result<T, Error> {
        f(self.get_req(key)?)
    }

    /// 可选子树：缺键与 null 都是 None，其余值由同一套字段读取器解码。
    #[inline]
    pub(crate) fn opt_with<T>(
        &self,
        key: &'static str,
        f: fn(&'de Value) -> Result<T, Error>,
    ) -> Result<Option<T>, Error> {
        match self.get_non_null(key) {
            None => Ok(None),
            Some(v) => f(v).map(Some),
        }
    }
}

/// 字段名按 [`camel_key`] 转成线上键后的字节数（下划线不计）。
pub(crate) const fn camel_len(field: &str) -> usize {
    let bytes = field.as_bytes();
    let (mut i, mut len) = (0, 0);
    while i < bytes.len() {
        if bytes[i] != b'_' {
            len += 1;
        }
        i += 1;
    }
    len
}

/// 字段名 → 线上键，同 serde 的 `rename_all = "camelCase"`：去掉下划线，下划线后的字符转大写，首字符转小写。
pub(crate) const fn camel_key<const N: usize>(field: &str) -> [u8; N] {
    let bytes = field.as_bytes();
    let mut key = [0; N];
    let (mut i, mut len, mut upper) = (0, 0, false);
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'_' {
            upper = true;
        } else {
            key[len] = if len == 0 {
                b.to_ascii_lowercase()
            } else if upper {
                b.to_ascii_uppercase()
            } else {
                b
            };
            len += 1;
            upper = false;
        }
        i += 1;
    }
    key
}

/// 由字段表生成树上读取器。每项 `fn 名 -> 结构体 { 行, … }` 展开成 `fn 名(v: &Value) -> Result<结构体, Error>`：
/// 先 [`Fields::of`]，再按表的顺序逐字段读、组成结构体字面量，与手写的逐字段调用相同。
///
/// - `req 字段` / `opt 字段`：同 [`Fields::req`] / [`Fields::opt`]；行尾写 `: 解码函数` 时改用 `req_with` / `opt_with`。
/// - 线上键由字段名按 serde `rename_all = "camelCase"` 的规则在编译期推出（[`camel_key`]）；契约另行改名的字段写
///   `字段 as "键"`。
/// - `(a, b, c) = 读取函数`：相邻几个字段由同一个 `fn(&Fields) -> Result<(…), Error>` 一次读出；这一行和它之前的各行
///   先读进局部变量，读取顺序不变。
/// - `skip 字段`：不读线上键，取 `Default::default()`（同 `#[serde(skip)]`）。
/// - `字段 = 表达式`：表达式原样写进字面量（自带 `?`）；要用到入参时表头写成 `fn 名(v) -> …`。
/// - `Fields::of` 报非对象时的结构体名默认取类型名，不同时写 `-> 类型 as "名"`。
macro_rules! struct_readers {
    (@label $ty:ident) => {
        stringify!($ty)
    };
    (@label $ty:ident $label:literal) => {
        $label
    };
    (@key $field:ident) => {{
        const KEY: [u8; $crate::value_de::camel_len(stringify!($field))] =
            $crate::value_de::camel_key(stringify!($field));
        const STR: &str = match ::core::str::from_utf8(&KEY) {
            Ok(key) => key,
            Err(_) => panic!("线上键不是 UTF-8"),
        };
        STR
    }};
    (@key $field:ident $key:literal) => {
        $key
    };
    (@read $f:ident req $key:expr) => {
        $f.req($key)
    };
    (@read $f:ident opt $key:expr) => {
        $f.opt($key)
    };
    (@read $f:ident req $key:expr, $with:expr) => {
        $f.req_with($key, $with)
    };
    (@read $f:ident opt $key:expr, $with:expr) => {
        $f.opt_with($key, $with)
    };
    (@read $f:ident default $key:expr, $with:expr) => {
        $f.default_with($key, $with)
    };
    (@read $f:ident default_or $key:expr, $fallback:expr) => {
        $f.default_or($key, $fallback)
    };
    // 逐行收：`[$lets]` 已写出的局部变量语句，`[$bound]` 已读进局部变量的字段，`[[字段 值]…]` 待写进字面量的行。
    (@rows $f:ident $ty:ident [$($lets:tt)*] [$($bound:ident)*] [$([$field:ident $($value:tt)*])*]) => {{
        $($lets)*
        Ok($ty { $($bound,)* $($field: $($value)*,)* })
    }};
    (@rows $f:ident $ty:ident [$($lets:tt)*] [$($bound:ident)*] [$([$field:ident $($value:tt)*])*]
        ($($part:ident),+) = $shared:path $(, $($rest:tt)*)?) => {
        $crate::value_de::struct_readers!(@rows $f $ty
            [$($lets)* $(let $field = $($value)*;)* let ($($part),+) = $shared(&$f)?;]
            [$($bound)* $($field)* $($part)*]
            []
            $($($rest)*)?)
    };
    (@rows $f:ident $ty:ident [$($lets:tt)*] [$($bound:ident)*] [$($pending:tt)*]
        skip $field:ident $(, $($rest:tt)*)?) => {
        $crate::value_de::struct_readers!(@rows $f $ty [$($lets)*] [$($bound)*]
            [$($pending)* [$field ::core::default::Default::default()]]
            $($($rest)*)?)
    };
    (@rows $f:ident $ty:ident [$($lets:tt)*] [$($bound:ident)*] [$($pending:tt)*]
        $field:ident = $value:expr $(, $($rest:tt)*)?) => {
        $crate::value_de::struct_readers!(@rows $f $ty [$($lets)*] [$($bound)*]
            [$($pending)* [$field $value]]
            $($($rest)*)?)
    };
    (@rows $f:ident $ty:ident [$($lets:tt)*] [$($bound:ident)*] [$($pending:tt)*]
        default_or_with $field:ident $(as $key:literal)? : ($with:expr, $fallback:expr) $(, $($rest:tt)*)?) => {
        $crate::value_de::struct_readers!(@rows $f $ty [$($lets)*] [$($bound)*]
            [$($pending)* [$field $f.default_or_with(
                $crate::value_de::struct_readers!(@key $field $($key)?),
                $with,
                $fallback,
            )?]]
            $($($rest)*)?)
    };
    (@rows $f:ident $ty:ident [$($lets:tt)*] [$($bound:ident)*] [$($pending:tt)*]
        $mode:ident $field:ident $(as $key:literal)? $(: $with:expr)? $(, $($rest:tt)*)?) => {
        $crate::value_de::struct_readers!(@rows $f $ty [$($lets)*] [$($bound)*]
            [$($pending)* [$field $crate::value_de::struct_readers!(@read $f $mode
                $crate::value_de::struct_readers!(@key $field $($key)?) $(, $with)?)?]]
            $($($rest)*)?)
    };
    (@fn [$($attr:tt)*] [$vis:vis] $name:ident [] $($rest:tt)*) => {
        $crate::value_de::struct_readers!(@fn [$($attr)*] [$vis] $name [v] $($rest)*);
    };
    (@fn [$($attr:tt)*] [$vis:vis] $name:ident [$v:ident] $ty:ident [$($label:literal)?]
        [$($rows:tt)*]) => {
        #[inline(never)]
        $($attr)*
        $vis fn $name($v: &::serde_json::Value) -> Result<$ty, ::serde_json::Error> {
            let f = $crate::value_de::Fields::of(
                $v,
                $crate::value_de::struct_readers!(@label $ty $($label)?),
            )?;
            $crate::value_de::struct_readers!(@rows f $ty [] [] [] $($rows)*)
        }
    };
    ($(
        $(#[$attr:meta])*
        $vis:vis fn $name:ident $(($v:ident))? -> $ty:ident $(as $label:literal)? { $($rows:tt)* }
    )*) => {$(
        $crate::value_de::struct_readers!(
            @fn [$(#[$attr])*] [$vis] $name [$($v)?] $ty [$($label)?] [$($rows)*]
        );
    )*};
}
pub(crate) use struct_readers;

macro_rules! number {
    ($($method:ident)*) => {$(
        fn $method<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
            match self.0 {
                Value::Number(n) => n.deserialize_any(visitor),
                other => Err(invalid_type(other, &visitor)),
            }
        }
    )*};
}

impl<'de> Deserializer<'de> for ObjDe<'de> {
    type Error = Error;

    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        match self.0 {
            Value::Null => visitor.visit_unit(),
            Value::Bool(b) => visitor.visit_bool(*b),
            Value::Number(n) => n.deserialize_any(visitor),
            Value::String(s) => visitor.visit_borrowed_str(s),
            Value::Array(a) => visit_array(a, visitor),
            Value::Object(o) => visit_object(o, visitor),
        }
    }

    number!(deserialize_i8 deserialize_i16 deserialize_i32 deserialize_i64 deserialize_u8 deserialize_u16
        deserialize_u32 deserialize_u64 deserialize_f32 deserialize_f64);

    fn deserialize_i128<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        self.0.deserialize_i128(visitor)
    }

    fn deserialize_u128<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        self.0.deserialize_u128(visitor)
    }

    fn deserialize_option<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        match self.0 {
            Value::Null => visitor.visit_none(),
            _ => visitor.visit_some(self),
        }
    }

    fn deserialize_enum<V: Visitor<'de>>(
        self,
        _name: &'static str,
        _variants: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Error> {
        match self.0 {
            Value::Object(o) => {
                let mut iter = o.iter();
                let (Some((variant, value)), None) = (iter.next(), iter.next()) else {
                    return Err(Error::invalid_value(
                        Unexpected::Map,
                        &"map with a single key",
                    ));
                };
                visitor.visit_enum(ObjEnum {
                    variant,
                    value: Some(value),
                })
            }
            Value::String(variant) => visitor.visit_enum(ObjEnum {
                variant,
                value: None,
            }),
            other => Err(Error::invalid_type(unexpected(other), &"string or map")),
        }
    }

    fn deserialize_newtype_struct<V: Visitor<'de>>(
        self,
        _name: &'static str,
        visitor: V,
    ) -> Result<V::Value, Error> {
        visitor.visit_newtype_struct(self)
    }

    fn deserialize_bool<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        match self.0 {
            Value::Bool(b) => visitor.visit_bool(*b),
            other => Err(invalid_type(other, &visitor)),
        }
    }

    fn deserialize_char<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        self.deserialize_str(visitor)
    }

    fn deserialize_str<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        match self.0 {
            Value::String(s) => visitor.visit_borrowed_str(s),
            other => Err(invalid_type(other, &visitor)),
        }
    }

    fn deserialize_string<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        self.deserialize_str(visitor)
    }

    fn deserialize_bytes<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        match self.0 {
            Value::String(s) => visitor.visit_borrowed_str(s),
            Value::Array(a) => visit_array(a, visitor),
            other => Err(invalid_type(other, &visitor)),
        }
    }

    fn deserialize_byte_buf<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        self.deserialize_bytes(visitor)
    }

    fn deserialize_unit<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        match self.0 {
            Value::Null => visitor.visit_unit(),
            other => Err(invalid_type(other, &visitor)),
        }
    }

    fn deserialize_unit_struct<V: Visitor<'de>>(
        self,
        _name: &'static str,
        visitor: V,
    ) -> Result<V::Value, Error> {
        self.deserialize_unit(visitor)
    }

    fn deserialize_seq<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        match self.0 {
            Value::Array(a) => visit_array(a, visitor),
            other => Err(invalid_type(other, &visitor)),
        }
    }

    fn deserialize_tuple<V: Visitor<'de>>(
        self,
        _len: usize,
        visitor: V,
    ) -> Result<V::Value, Error> {
        self.deserialize_seq(visitor)
    }

    fn deserialize_tuple_struct<V: Visitor<'de>>(
        self,
        _name: &'static str,
        _len: usize,
        visitor: V,
    ) -> Result<V::Value, Error> {
        self.deserialize_seq(visitor)
    }

    fn deserialize_map<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        match self.0 {
            Value::Object(o) => visit_object(o, visitor),
            other => Err(invalid_type(other, &visitor)),
        }
    }

    /// 与 `serde_json` 唯一的不同：数组不按位置读（见模块文档），与其它非对象值一样报 `invalid type`。
    fn deserialize_struct<V: Visitor<'de>>(
        self,
        _name: &'static str,
        _fields: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Error> {
        self.deserialize_map(visitor)
    }

    fn deserialize_identifier<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        self.deserialize_str(visitor)
    }

    fn deserialize_ignored_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        visitor.visit_unit()
    }
}

struct ObjSeq<'de>(std::slice::Iter<'de, Value>);

impl<'de> SeqAccess<'de> for ObjSeq<'de> {
    type Error = Error;

    fn next_element_seed<T: DeserializeSeed<'de>>(
        &mut self,
        seed: T,
    ) -> Result<Option<T::Value>, Error> {
        match self.0.next() {
            Some(v) => seed.deserialize(ObjDe(v)).map(Some),
            None => Ok(None),
        }
    }

    fn size_hint(&self) -> Option<usize> {
        Some(self.0.len())
    }
}

struct ObjMap<'de> {
    iter: serde_json::map::Iter<'de>,
    value: Option<&'de Value>,
}

impl<'de> MapAccess<'de> for ObjMap<'de> {
    type Error = Error;

    fn next_key_seed<K: DeserializeSeed<'de>>(
        &mut self,
        seed: K,
    ) -> Result<Option<K::Value>, Error> {
        match self.iter.next() {
            Some((key, value)) => {
                self.value = Some(value);
                seed.deserialize(BorrowedStrDeserializer::<Error>::new(key))
                    .map(Some)
            }
            None => Ok(None),
        }
    }

    fn next_value_seed<T: DeserializeSeed<'de>>(&mut self, seed: T) -> Result<T::Value, Error> {
        match self.value.take() {
            Some(v) => seed.deserialize(ObjDe(v)),
            None => Err(Error::custom("value is missing")),
        }
    }

    fn size_hint(&self) -> Option<usize> {
        Some(self.iter.len())
    }
}

struct ObjEnum<'de> {
    variant: &'de str,
    value: Option<&'de Value>,
}

impl<'de> EnumAccess<'de> for ObjEnum<'de> {
    type Error = Error;
    type Variant = ObjVariant<'de>;

    fn variant_seed<V: DeserializeSeed<'de>>(
        self,
        seed: V,
    ) -> Result<(V::Value, Self::Variant), Error> {
        let variant = IntoDeserializer::<'de, Error>::into_deserializer(self.variant);
        let rest = ObjVariant { value: self.value };
        seed.deserialize(variant).map(|v| (v, rest))
    }
}

struct ObjVariant<'de> {
    value: Option<&'de Value>,
}

impl<'de> VariantAccess<'de> for ObjVariant<'de> {
    type Error = Error;

    fn unit_variant(self) -> Result<(), Error> {
        match self.value {
            Some(v) => serde::Deserialize::deserialize(ObjDe(v)),
            None => Ok(()),
        }
    }

    fn newtype_variant_seed<T: DeserializeSeed<'de>>(self, seed: T) -> Result<T::Value, Error> {
        match self.value {
            Some(v) => seed.deserialize(ObjDe(v)),
            None => Err(Error::invalid_type(
                Unexpected::UnitVariant,
                &"newtype variant",
            )),
        }
    }

    fn tuple_variant<V: Visitor<'de>>(self, _len: usize, visitor: V) -> Result<V::Value, Error> {
        match self.value {
            Some(Value::Array(a)) if a.is_empty() => visitor.visit_unit(),
            Some(Value::Array(a)) => visit_array(a, visitor),
            Some(other) => Err(Error::invalid_type(unexpected(other), &"tuple variant")),
            None => Err(Error::invalid_type(
                Unexpected::UnitVariant,
                &"tuple variant",
            )),
        }
    }

    fn struct_variant<V: Visitor<'de>>(
        self,
        _fields: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Error> {
        match self.value {
            Some(Value::Object(o)) => visit_object(o, visitor),
            Some(other) => Err(Error::invalid_type(unexpected(other), &"struct variant")),
            None => Err(Error::invalid_type(
                Unexpected::UnitVariant,
                &"struct variant",
            )),
        }
    }
}

/// 与 `serde_json` `&Value` 后端的逐例对拍（单测用；悬浮层投影在 `overlay/frame.rs` 的单测里也调它）。
#[cfg(test)]
pub(crate) mod parity {
    use super::*;
    use serde::de::DeserializeOwned;

    const SAMPLE: &str = include_str!("../../hm-core/tests/fixtures/appstate.sample.json");

    pub(crate) fn sample() -> Value {
        serde_json::from_str(SAMPLE).expect("样例快照是合法 JSON")
    }

    /// 两个后端同成败：成功时值相同；多处错误按各自的读取顺序返回。
    pub(crate) fn same<T: DeserializeOwned + PartialEq + std::fmt::Debug>(v: &Value, what: &str) {
        same_with::<T>(v, |v| T::deserialize(ObjDe(v)), what);
    }

    /// 同 [`same`]，「我们这条路」换成解码函数 `ours`（树上手写解，main-size2b）；另一边仍是 `serde_json` 的 `&Value` 后端。
    fn same_with<T: DeserializeOwned + PartialEq + std::fmt::Debug>(
        v: &Value,
        ours: fn(&Value) -> Result<T, Error>,
        what: &str,
    ) {
        let ours = ours(v).map_err(|_| ());
        let theirs = T::deserialize(v).map_err(|_| ());
        assert_eq!(ours, theirs, "{what}");
    }

    // 对每一层对象删键、替换类型、追加未知键；参考路径始终使用契约的 derive。
    pub(crate) fn check_tree_with<T: DeserializeOwned + PartialEq + std::fmt::Debug>(
        original: Value,
        decode: fn(&Value) -> Result<T, Error>,
    ) {
        fn paths(v: &Value, at: String, out: &mut Vec<String>) {
            out.push(at.clone());
            match v {
                Value::Object(map) => {
                    for (key, child) in map {
                        let key = key.replace('~', "~0").replace('/', "~1");
                        paths(child, format!("{at}/{key}"), out);
                    }
                }
                Value::Array(items) => {
                    for (i, child) in items.iter().enumerate() {
                        paths(child, format!("{at}/{i}"), out);
                    }
                }
                _ => {}
            }
        }
        let same = |value: &Value, path: &str| {
            assert_eq!(
                decode(value).map_err(|_| ()),
                T::deserialize(ObjDe(value)).map_err(|_| ()),
                "{path}"
            );
        };
        assert!(decode(&original).is_ok(), "有效样例");
        same(&original, "原样");
        let mut all = Vec::new();
        paths(&original, String::new(), &mut all);
        for path in all {
            for replacement in [
                serde_json::json!(null),
                serde_json::json!(true),
                serde_json::json!(0),
                serde_json::json!(1.5),
                serde_json::json!("?"),
                serde_json::json!([]),
                serde_json::json!({}),
            ] {
                let mut value = original.clone();
                *value.pointer_mut(&path).expect("路径存在") = replacement;
                same(&value, &path);
            }
            if let Some((parent, key)) = path.rsplit_once('/') {
                let mut value = original.clone();
                if let Some(Value::Object(map)) = value.pointer_mut(parent) {
                    map.remove(&key.replace("~1", "/").replace("~0", "~"));
                    same(&value, &path);
                }
            }
            let mut value = original.clone();
            if let Some(Value::Object(map)) = value.pointer_mut(&path) {
                map.insert(
                    "futureField".into(),
                    serde_json::json!({"nested": [1, null]}),
                );
                same(&value, &path);
            }
        }
    }

    /// 整帧类型 `T` 在样例快照上的全套对拍：原样；每一个值（逐路径）换成另一种类型的值（对象 / 数组换成字符串或数，
    /// 标量换成别的标量）；删掉每一个对象键。覆盖必填 / 可选、枚举、untagged 枚举、映射、`default` 字段与未知字段。
    /// 原地改、比完即复原（不逐例克隆整帧）。`max_depth` 限制路径深度（`/a/b` 为 2；整帧解一次在 debug 档约 1 ms，
    /// 全深度逐路径要半分钟，整帧契约核到 4 层、投影核到 3 层）。
    pub(crate) fn check_frame_type<T: DeserializeOwned + PartialEq + std::fmt::Debug>(
        max_depth: usize,
    ) {
        check_frame_with::<T>(max_depth, |v| T::deserialize(ObjDe(v)));
    }

    /// 同 [`check_frame_type`]，「我们这条路」换成解码函数 `ours`（主窗整帧的树上手写解，`tree_de::main_frame`）。
    pub(crate) fn check_frame_with<T: DeserializeOwned + PartialEq + std::fmt::Debug>(
        max_depth: usize,
        ours: fn(&Value) -> Result<T, Error>,
    ) {
        let mut v = sample();
        same_with(&v, ours, "样例原样");
        assert!(ours(&v).is_ok(), "样例解得出");
        let mut paths = Vec::new();
        collect_paths(&v, String::new(), &mut paths);
        // 同一「形状路径」（数组下标记作 `*`）只核第一处：数组里同类元素逐项一样，只有某几项才有的字段仍会各核一次
        let mut seen = std::collections::HashSet::new();
        paths.retain(|p| {
            let shape: Vec<&str> = p
                .split('/')
                .map(|seg| {
                    if seg.parse::<usize>().is_ok() {
                        "*"
                    } else {
                        seg
                    }
                })
                .collect();
            seen.insert(shape.join("/"))
        });
        assert!(paths.len() > 500, "样例够大：{}", paths.len());
        for path in paths
            .iter()
            .filter(|p| !p.is_empty() && p.matches('/').count() <= max_depth)
        {
            let swaps: Vec<Value> = match v.pointer(path).expect("路径") {
                Value::Null => vec![Value::Bool(true)],
                Value::Bool(_) => vec![Value::Null, Value::String(String::new())],
                Value::Number(_) => vec![Value::Bool(false), Value::String("1".to_owned())],
                Value::String(_) => vec![Value::from(1), Value::Null],
                Value::Array(_) | Value::Object(_) => {
                    vec![Value::String("x".to_owned()), Value::from(-1)]
                }
            };
            for swap in swaps {
                let old = std::mem::replace(v.pointer_mut(path).expect("路径"), swap);
                same_with(&v, ours, path);
                *v.pointer_mut(path).expect("路径") = old;
            }
            let (parent, key) = path.rsplit_once('/').expect("有父路径");
            let key = key.replace("~1", "/").replace("~0", "~");
            let removed = match v.pointer_mut(parent) {
                Some(Value::Object(map)) => map.remove(&key),
                _ => None,
            };
            if let Some(old) = removed {
                same_with(&v, ours, &format!("删 {path}"));
                if let Some(Value::Object(map)) = v.pointer_mut(parent) {
                    map.insert(key, old);
                }
            }
        }
    }

    /// 样例里全部值的 JSON Pointer 路径（含根 `""`）。
    fn collect_paths(v: &Value, at: String, out: &mut Vec<String>) {
        match v {
            Value::Object(map) => {
                for (k, child) in map {
                    let key = k.replace('~', "~0").replace('/', "~1");
                    collect_paths(child, format!("{at}/{key}"), out);
                }
            }
            Value::Array(items) => {
                for (i, child) in items.iter().enumerate() {
                    collect_paths(child, format!("{at}/{i}"), out);
                }
            }
            _ => {}
        }
        out.push(at);
    }
}

#[cfg(test)]
mod tests {
    use super::parity::{check_frame_type, same, sample};
    use super::*;
    use crate::app::MainState;
    use hm_contract::types::AppState;
    use serde::Deserialize;

    /// 整帧契约与主窗投影：两个后端逐例同成败、同值、同报错（悬浮层投影见 `overlay/frame.rs`）。
    #[test]
    fn frame_types_decode_like_the_serde_json_value_backend() {
        check_frame_type::<AppState>(4);
        check_frame_type::<MainState>(3);
    }

    /// 枚举的对象形态（`{ "变体": null }`）、多键 / 空对象、未知变体：与 `serde_json` 同口径。
    #[test]
    fn enum_object_forms_match() {
        let mut v = sample();
        for (form, what) in [
            (
                serde_json::json!({ "expert": null }),
                "单键对象形态的单元变体",
            ),
            (serde_json::json!({ "expert": 1 }), "单元变体带载荷"),
            (
                serde_json::json!({ "expert": null, "normal": null }),
                "多键对象",
            ),
            (serde_json::json!({}), "空对象"),
            (Value::String("nope".to_owned()), "未知变体"),
        ] {
            v["settings"]["uiMode"] = form;
            same::<AppState>(&v, what);
        }
    }

    /// 字段表推出的线上键与 serde `rename_all = "camelCase"` 逐字相同（含数字、单字母字段）。
    #[test]
    fn struct_reader_keys_follow_serde_camel_case() {
        #[derive(Default, serde::Serialize)]
        #[serde(rename_all = "camelCase")]
        struct Probe {
            w: i64,
            card_id: i64,
            top1_rate: i64,
            bg_duo_top2: i64,
            replaces_scheduled_restore: i64,
        }
        let wire = serde_json::to_value(Probe::default()).expect("序列化");
        let keys: Vec<&str> = wire
            .as_object()
            .expect("对象")
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(
            keys,
            [
                struct_readers!(@key w),
                struct_readers!(@key card_id),
                struct_readers!(@key top1_rate),
                struct_readers!(@key bg_duo_top2),
                struct_readers!(@key replaces_scheduled_restore),
            ]
        );
    }

    /// 字段表生成的读取器与 derive 同值、同报错文案：共用读取函数、必填 / 缺省、解码函数、改名键与结构体名。
    #[test]
    fn struct_readers_decode_like_the_derive() {
        #[derive(Debug, PartialEq, Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Probe {
            head_a: String,
            head_b: i64,
            plain: i64,
            maybe: Option<String>,
            #[serde(rename = "type")]
            kind: Option<String>,
            nested: Vec<i64>,
            nested_opt: Option<Vec<i64>>,
            #[serde(default)]
            listed: Vec<i64>,
            #[serde(skip)]
            cached: Vec<i64>,
        }
        fn head(f: &Fields<'_>) -> Result<(String, i64), Error> {
            Ok((f.req("headA")?, f.req("headB")?))
        }
        fn ints(v: &Value) -> Result<Vec<i64>, Error> {
            seq_with(v, |v| i64::deserialize(ObjDe(v)))
        }
        fn listed_or_empty(v: &Value) -> Result<Vec<i64>, Error> {
            v.get("listed").map_or_else(|| Ok(Vec::new()), ints)
        }
        struct_readers! {
            fn probe(v) -> Probe {
                (head_a, head_b) = head,
                req plain,
                opt maybe,
                opt kind as "type",
                req nested: ints,
                opt nested_opt: ints,
                listed = listed_or_empty(v)?,
                skip cached,
            }

            fn renamed(v) -> Probe as "Renamed" {
                req head_a,
                req head_b,
                req plain,
                opt maybe,
                opt kind as "type",
                req nested: ints,
                opt nested_opt: ints,
                listed = listed_or_empty(v)?,
                skip cached,
            }
        }
        let base = serde_json::json!({"headA": "a", "headB": 1, "plain": 2, "maybe": "m",
            "type": "t", "nested": [1, 2], "nestedOpt": [3], "listed": [5], "cached": [4],
            "extra": {"x": [null]}});
        let mut cases = vec![base.clone(), Value::Null, serde_json::json!([]), "x".into()];
        for key in [
            "headA",
            "headB",
            "plain",
            "maybe",
            "type",
            "nested",
            "nestedOpt",
            "listed",
        ] {
            let mut missing = base.clone();
            missing.as_object_mut().expect("对象").remove(key);
            cases.push(missing);
            for bad in [
                Value::Null,
                "x".into(),
                serde_json::json!(1.5),
                serde_json::json!([true]),
            ] {
                let mut wrong = base.clone();
                wrong[key] = bad;
                cases.push(wrong);
            }
        }
        for v in cases {
            let derive = Probe::deserialize(ObjDe(&v)).map_err(|e| e.to_string());
            assert_eq!(probe(&v).map_err(|e| e.to_string()), derive, "{v}");
            assert_eq!(renamed(&v).is_ok(), derive.is_ok(), "{v}");
        }
        assert_eq!(
            renamed(&Value::Null).map_err(|e| e.to_string()),
            Err("invalid type: null, expected struct Renamed".to_owned())
        );
    }

    /// 唯一的不同：结构体不按位置读。`serde_json` 的 `&Value` 后端把数组按字段顺序读成结构体；本后端报
    /// `invalid type: sequence`（宿主序列化结构体恒为对象，线上不会出现这种形状）。元组 / 序列照旧按位置读。
    #[test]
    fn structs_only_accept_objects() {
        #[derive(Debug, PartialEq, serde::Deserialize)]
        struct Pair {
            a: i64,
            b: String,
        }
        let pair = || Pair {
            a: 1,
            b: "x".to_owned(),
        };
        let arr = serde_json::json!([1, "x"]);
        assert_eq!(
            Pair::deserialize(&arr).expect("serde_json 按位置读"),
            pair()
        );
        let err = Pair::deserialize(ObjDe(&arr)).expect_err("只认对象");
        assert_eq!(
            err.to_string(),
            "invalid type: sequence, expected struct Pair"
        );
        let obj = serde_json::json!({ "a": 1, "b": "x", "c": [1, 2] });
        assert_eq!(Pair::deserialize(ObjDe(&obj)).expect("对象"), pair());
        same::<(i64, String)>(&arr, "元组");
        same::<(i64, String)>(&serde_json::json!([1]), "元组少一项");
        same::<(i64, String)>(&serde_json::json!([1, "x", 2]), "元组多一项");
        same::<Vec<i64>>(&serde_json::json!([1, 2, "3"]), "序列里类型不对");
    }

    #[test]
    fn played_pool_dismiss_decodes_object_and_legacy_number() {
        assert_eq!(
            val_played_pool_dismiss(&serde_json::json!({ "request": 42, "escape": true }))
                .expect("object escape=true"),
            (42, true)
        );
        assert_eq!(
            val_played_pool_dismiss(&serde_json::json!({ "request": 42, "escape": false }))
                .expect("object escape=false"),
            (42, false)
        );
        assert_eq!(
            val_played_pool_dismiss(&serde_json::json!({ "request": 7 }))
                .expect("object defaults escape=false"),
            (7, false)
        );
        assert_eq!(
            val_played_pool_dismiss(&serde_json::json!(99)).expect("legacy u64"),
            (99, false)
        );
        assert!(val_played_pool_dismiss(&serde_json::json!({ "escape": true })).is_err());
        assert!(val_played_pool_dismiss(&serde_json::json!("bad")).is_err());
    }
}
