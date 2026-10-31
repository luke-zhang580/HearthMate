//! 只认对象形态的 `&Value` 反序列化后端 [`ObjDe`]（体积规约 W-9 的延伸；w4-size）。
//!
//! 与 `serde_json` 的 `impl Deserializer for &Value` 逐方法同口径（取值、错误种类与文案、「没读完的元素 / 键」检查），
//! 只有一处不同：**结构体只收 JSON 对象**（`deserialize_struct` 遇到数组报 `invalid type: sequence`）。serde 的 derive
//! 给每个结构体同时生成「按键读」（`visit_map`）与「按位置读」（`visit_seq`）两条路，`serde_json` 的 `&Value` 后端
//! 两条都会调到，于是每个契约结构体的位置读法也整份链进 wasm；宿主序列化结构体恒为对象（serde derive 的
//! `serialize_struct`），位置读法从不会被走到。经本后端解码时 `visit_seq` 不被实例化，链接期即剥掉。
//!
//! 嵌套的值（对象的值、数组的元素、枚举的载荷）继续经本后端，同一类型在 wasm 里只有这一份解码代码——调用方必须把
//! 「同一批类型」的解码一律交给它（整帧解码 `state::decode_frame`、回放），否则同一类型会被两个后端各编一份（W-9）。

use serde::de::value::BorrowedStrDeserializer;
use serde::de::{
    DeserializeSeed, EnumAccess, Error as _, Expected, IntoDeserializer, MapAccess, SeqAccess,
    Unexpected, VariantAccess, Visitor,
};
use serde::{Deserialize, Deserializer};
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

/// 数组元素走同一份树上解码函数，错误口径与 Vec 经 ObjDe 相同。
pub(crate) fn seq_with<T>(
    v: &Value,
    item: fn(&Value) -> Result<T, Error>,
) -> Result<Vec<T>, Error> {
    match v {
        Value::Array(items) => items.iter().map(item).collect(),
        other => Err(invalid_type(other, &"a sequence")),
    }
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
    pub(crate) fn of(v: &'de Value, name: &'static str) -> Result<Self, Error> {
        match v {
            Value::Object(obj) => Ok(Self { obj }),
            other => Err(invalid_type(other, &StructName(name))),
        }
    }

    /// 必填字段；不为错误字段构造无效的缺省值。
    pub(crate) fn req<T: Deserialize<'de>>(&self, key: &'static str) -> Result<T, Error> {
        self.req_with(key, |v| T::deserialize(ObjDe(v)))
    }

    /// 缺键取缺省值的字段：`Option<T>`（derive 缺键即 `None`，有无 `#[serde(default)]` 同义）与 `#[serde(default)]` 字段。
    pub(crate) fn opt<T: Deserialize<'de> + Default>(&self, key: &'static str) -> Result<T, Error> {
        match self.obj.get(key) {
            Some(v) => T::deserialize(ObjDe(v)),
            None => Ok(T::default()),
        }
    }

    /// 必填字段，值用手写解码 `f`（嵌套的手写结构体）。
    pub(crate) fn req_with<T>(
        &self,
        key: &'static str,
        f: fn(&'de Value) -> Result<T, Error>,
    ) -> Result<T, Error> {
        match self.obj.get(key) {
            Some(v) => f(v),
            None => Err(Error::missing_field(key)),
        }
    }

    /// 可选子树：缺键与 null 都是 None，其余值由同一套字段读取器解码。
    pub(crate) fn opt_with<T>(
        &self,
        key: &'static str,
        f: fn(&'de Value) -> Result<T, Error>,
    ) -> Result<Option<T>, Error> {
        match self.obj.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(v) => f(v).map(Some),
        }
    }
}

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
}
