//! IR-G-11：往返夹具 `appstate.sample.json` 覆盖契约的每一条字段路径。
//!
//! 期望路径由追踪型反序列化器 [`Probe`] 从 `<AppState as Deserialize>::deserialize` 里问出来：派生代码交给
//! `deserialize_struct` 的 `fields` 就是序列化名，逐个当键交回去、在「父路径.字段」下接着问；`Option` 照常下钻；
//! 序列给一个元素（记 `[]`）、映射给一组键值（记 `{}`）；基本类型给缺省值；外部打标的枚举逐趟换变体，带数据的
//! 变体内容记在「路径.变体名」下（线上就是 `{ "变体": 内容 }`）；具名类型在当前路径上再次出现即止步（递归类型）。
//! `deserialize_any`（`serde_json::Value`、untagged / 内部打标枚举、先读成 `Value` 的手写 `Deserialize`）与
//! `flatten` 结构体（走 `deserialize_map`、不报字段表）看不进去，记成不透明叶子、其下不计路径，名单随失败信息列出。
//!
//! 走不通时不 panic：离出错处最近、能退的一层记下退法——`Option` 给 `None`、序列 / 映射给空、结构体字段不再给键
//! （于是缺必填字段，错误交给再外一层）——整趟重走；记录跨趟累积，直到某一趟一条新退法也没学到。
//!
//! 覆盖口径：每条字段路径在夹具里至少出现一次（数组元素 / 映射值里的嵌套字段任一实例出现即算）；元素是对象的
//! 数组 / 映射至少一个实例非空；对象类位置上的实例取 `null` 一律算缺（逐实例判）；带数据的变体各自至少出现一次。
//! 缺口一次列全，缺席对象的整棵子树一并列出。

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::Path;

use hm_contract::types::AppState;
use serde::de::value::StrDeserializer;
use serde::de::{
    self, DeserializeOwned, DeserializeSeed, EnumAccess, MapAccess, SeqAccess, VariantAccess,
    Visitor,
};
use serde_json::{json, Value};

/// hm-core 契约往返测试的饱和样本（hm-core `tests/contract_sample/` 的类型化样本，`cargo xtask gen-contract-fixture`
/// 写出），只读。
const SAMPLE: &str = "../hm-core/tests/fixtures/appstate.sample.json";

fn read_sample() -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(SAMPLE);
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("读 {} 失败：{e}", path.display()));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{SAMPLE} 不是 JSON：{e}"))
}

/* ───────────────────────── 探针 ───────────────────────── */

/// `handled`：已有一层记下退法，外层只管往上传；`duplicate`：派生代码报的重复字段（别名撞上主名）。
#[derive(Debug)]
struct ProbeError {
    msg: String,
    handled: bool,
    duplicate: Option<&'static str>,
}

impl fmt::Display for ProbeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.msg)
    }
}

impl std::error::Error for ProbeError {}

impl de::Error for ProbeError {
    fn custom<T: fmt::Display>(msg: T) -> Self {
        ProbeError {
            msg: msg.to_string(),
            handled: false,
            duplicate: None,
        }
    }

    fn duplicate_field(field: &'static str) -> Self {
        ProbeError {
            duplicate: Some(field),
            ..Self::custom(format_args!("duplicate field `{field}`"))
        }
    }
}

/// 一条路径上的形状。
enum Kind {
    Leaf,
    /// 不透明叶子（原因）
    Opaque(String),
    /// 派生代码真要了值的键（别名撞重后剔掉）；递归止步处为空
    Struct(BTreeSet<&'static str>),
    Seq,
    Map,
    Tuple,
    /// 外部打标枚举里带数据的变体
    Enum(BTreeSet<&'static str>),
}

/// 退法。
enum Fallback {
    /// 结构体字段不再给键
    OmitKey,
    /// `Option` 给 `None`
    GiveNone,
    /// 序列 / 映射给空
    GiveEmpty,
}

/// 一个外部打标枚举位置上试过的变体与走通过的那个。
#[derive(Default)]
struct Variants {
    tried: BTreeSet<usize>,
    good: Option<usize>,
}

/// 跨趟累积的记录与退法。
#[derive(Default)]
struct State {
    nodes: BTreeMap<String, Kind>,
    /// 缺省值被拒的叶子（手写 `Deserialize` 校验值域）→ visitor 的期望
    rejected: BTreeMap<String, String>,
    omit: BTreeSet<String>,
    none: BTreeSet<String>,
    empty: BTreeSet<String>,
    /// 别名键（`fields` 里与主名同指一个字段的那些）
    aliases: BTreeSet<String>,
    variants: BTreeMap<String, Variants>,
    /// 当前路径上展开中的具名类型
    stack: Vec<&'static str>,
}

#[derive(Default)]
struct Recorder(RefCell<State>);

impl Recorder {
    fn with<R>(&self, f: impl FnOnce(&mut State) -> R) -> R {
        f(&mut self.0.borrow_mut())
    }

    /// 一条路径的形状认第一次见到的（同一类型每趟问出来都一样）。
    fn kind(&self, path: &str, kind: Kind) {
        self.with(|s| {
            s.nodes.entry(path.to_owned()).or_insert(kind);
        });
    }

    fn on_stack(&self, name: &'static str) -> bool {
        self.with(|s| s.stack.contains(&name))
    }

    /// 离出错处最近、能退的一层记下退法；这层已经退过还走不通，就交给外一层（免得原地空转）。
    fn fall_back(&self, mut e: ProbeError, how: Fallback, path: &str) -> ProbeError {
        if !e.handled {
            e.handled = self.with(|s| {
                let set = match how {
                    Fallback::OmitKey => &mut s.omit,
                    Fallback::GiveNone => &mut s.none,
                    Fallback::GiveEmpty => &mut s.empty,
                };
                set.insert(path.to_owned())
            });
        }
        e
    }

    /// 派生代码把别名与主名一起放进 `fields`，同一字段第二次给键时报重复：重复的是主名，先给的那个键就是别名，
    /// 否则这个键是别名。记下别名、以后不再给，先前记在它名下的路径一并删掉。
    fn alias(&self, mut e: ProbeError, path: &str, offered: &[&'static str]) -> ProbeError {
        let Some(primary) = e.duplicate.take() else {
            return e;
        };
        let alias = match offered {
            [.., last] if *last != primary => *last,
            [.., earlier, _] => *earlier,
            _ => return e,
        };
        let key = format!("{path}.{alias}");
        let fresh = self.with(|s| {
            s.nodes.retain(|p, _| {
                !p.strip_prefix(key.as_str())
                    .is_some_and(|rest| rest.is_empty() || rest.starts_with(['.', '[', '{']))
            });
            if let Some(Kind::Struct(fields)) = s.nodes.get_mut(path) {
                fields.remove(alias);
            }
            s.aliases.insert(key)
        });
        e.handled |= fresh;
        e
    }

    /// 先挨个试没试过的变体，都试过了就用走通过的那个。
    fn pick_variant(&self, path: &str, count: usize) -> Option<usize> {
        self.with(|s| {
            let v = s.variants.entry(path.to_owned()).or_default();
            let pick = (0..count).find(|i| !v.tried.contains(i)).or(v.good)?;
            v.tried.insert(pick);
            Some(pick)
        })
    }

    /// 变体走不通而还有没试过的：这一层接住，下一趟换一个。
    fn variant_outcome<T>(
        &self,
        result: Result<T, ProbeError>,
        path: &str,
        index: usize,
        count: usize,
    ) -> Result<T, ProbeError> {
        self.with(|s| {
            let v = s.variants.entry(path.to_owned()).or_default();
            match result {
                Ok(value) => {
                    v.good.get_or_insert(index);
                    Ok(value)
                }
                Err(mut e) => {
                    e.handled |= v.tried.len() < count;
                    Err(e)
                }
            }
        })
    }

    /// 学到的退法与试过的变体：一趟下来没变就收工。
    fn progress(&self) -> usize {
        self.with(|s| {
            s.omit.len()
                + s.none.len()
                + s.empty.len()
                + s.aliases.len()
                + s.variants.values().map(|v| v.tried.len()).sum::<usize>()
        })
    }
}

/// visitor 自报的期望（派生结构体是 `struct X`）。
fn expecting(visitor: &dyn de::Expected) -> String {
    visitor.to_string()
}

/// 追踪型反序列化器：站在 `path` 上，把派生代码要的形状记下来，再给一个能让它走下去的值。
struct Probe<'a> {
    rec: &'a Recorder,
    path: String,
}

impl<'a> Probe<'a> {
    /// 基本类型：记叶子、给缺省值；手写 `Deserialize` 不收缺省值时记下（叶子本来就没有下一层，只进报告）。
    fn leaf<'de, V: Visitor<'de>>(
        self,
        visitor: V,
        visit: impl FnOnce(V) -> Result<V::Value, ProbeError>,
    ) -> Result<V::Value, ProbeError> {
        self.rec.kind(&self.path, Kind::Leaf);
        let what = expecting(&visitor);
        visit(visitor).inspect_err(|_| {
            self.rec
                .with(|s| s.rejected.insert(self.path.clone(), what));
        })
    }

    /// 进具名类型 `name` 往下问（出错也出栈）；它在当前路径上已经展开过（递归类型）就不再下钻。
    fn named<R>(
        self,
        name: &'static str,
        ask: impl FnOnce(Self) -> Result<R, ProbeError>,
    ) -> Result<R, ProbeError> {
        let rec = self.rec;
        if rec.on_stack(name) {
            rec.kind(&self.path, Kind::Opaque(format!("递归类型 {name}")));
            return Err(de::Error::custom(format_args!("递归类型 {name}")));
        }
        rec.with(|s| s.stack.push(name));
        let result = ask(self);
        rec.with(|s| s.stack.pop());
        result
    }

    /// 结构体（外部打标枚举的结构体变体 `name` 为 `None`）：`fields` 逐个当键交回去。
    fn fields<'de, V: Visitor<'de>>(
        self,
        name: Option<&'static str>,
        fields: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, ProbeError> {
        let Probe { rec, path } = self;
        rec.kind(&path, Kind::Struct(BTreeSet::new()));
        if name.is_some_and(|n| rec.on_stack(n)) {
            // 递归止步：位置本身照样记账（字段在不在、非空、非空数组），其下不展开
            return visitor.visit_map(Entries { rec, path, left: 0 });
        }
        let offered = RefCell::new(Vec::new());
        let keys = Keys {
            rec,
            path: &path,
            fields,
            next: 0,
            current: None,
            offered: &offered,
        };
        rec.with(|s| s.stack.extend(name));
        let result = visitor.visit_map(keys);
        if name.is_some() {
            rec.with(|s| s.stack.pop());
        }
        result.map_err(|e| rec.alias(e, &path, &offered.borrow()))
    }

    /// 外部打标枚举：这一趟取哪个变体由 [`Recorder::pick_variant`] 定。
    fn variant<'de, V: Visitor<'de>>(
        self,
        variants: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, ProbeError> {
        let Probe { rec, path } = self;
        rec.kind(&path, Kind::Enum(BTreeSet::new()));
        let Some(index) = rec.pick_variant(&path, variants.len()) else {
            return Err(de::Error::custom("变体都走不通"));
        };
        let result = visitor.visit_enum(Variant {
            rec,
            path: path.clone(),
            name: variants[index],
        });
        rec.variant_outcome(result, &path, index, variants.len())
    }
}

macro_rules! leaves {
    ($($method:ident => $visit:ident($($zero:expr)?);)*) => {$(
        fn $method<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, ProbeError> {
            self.leaf(visitor, |v| v.$visit($($zero)?))
        }
    )*};
}

impl<'de> de::Deserializer<'de> for Probe<'_> {
    type Error = ProbeError;

    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, ProbeError> {
        let why = format!("deserialize_any，期望 {}", expecting(&visitor));
        self.rec.kind(&self.path, Kind::Opaque(why));
        // 空串：`serde_json::Value` 与带字符串分支的 untagged 枚举都收，少几趟重走
        visitor.visit_str("")
    }

    leaves! {
        deserialize_bool => visit_bool(false);
        deserialize_i8 => visit_i8(0);
        deserialize_i16 => visit_i16(0);
        deserialize_i32 => visit_i32(0);
        deserialize_i64 => visit_i64(0);
        deserialize_i128 => visit_i128(0);
        deserialize_u8 => visit_u8(0);
        deserialize_u16 => visit_u16(0);
        deserialize_u32 => visit_u32(0);
        deserialize_u64 => visit_u64(0);
        deserialize_u128 => visit_u128(0);
        deserialize_f32 => visit_f32(0.0);
        deserialize_f64 => visit_f64(0.0);
        deserialize_char => visit_char(' ');
        deserialize_str => visit_str("");
        deserialize_string => visit_string(String::new());
        deserialize_bytes => visit_bytes(&[]);
        deserialize_byte_buf => visit_byte_buf(Vec::new());
        deserialize_unit => visit_unit();
        deserialize_identifier => visit_str("");
        deserialize_ignored_any => visit_unit();
    }

    fn deserialize_unit_struct<V: Visitor<'de>>(
        self,
        _: &'static str,
        visitor: V,
    ) -> Result<V::Value, ProbeError> {
        self.leaf(visitor, |v| v.visit_unit())
    }

    fn deserialize_option<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, ProbeError> {
        let Probe { rec, path } = self;
        if rec.with(|s| s.none.contains(&path)) {
            return visitor.visit_none();
        }
        visitor
            .visit_some(Probe {
                rec,
                path: path.clone(),
            })
            .map_err(|e| rec.fall_back(e, Fallback::GiveNone, &path))
    }

    fn deserialize_newtype_struct<V: Visitor<'de>>(
        self,
        name: &'static str,
        visitor: V,
    ) -> Result<V::Value, ProbeError> {
        self.named(name, |probe| visitor.visit_newtype_struct(probe))
    }

    fn deserialize_seq<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, ProbeError> {
        let Probe { rec, path } = self;
        rec.kind(&path, Kind::Seq);
        let len = usize::from(!rec.with(|s| s.empty.contains(&path)));
        let items = Items {
            rec,
            path: format!("{path}[]"),
            tuple: false,
            next: 0,
            len,
        };
        visitor
            .visit_seq(items)
            .map_err(|e| rec.fall_back(e, Fallback::GiveEmpty, &path))
    }

    fn deserialize_tuple<V: Visitor<'de>>(
        self,
        len: usize,
        visitor: V,
    ) -> Result<V::Value, ProbeError> {
        let Probe { rec, path } = self;
        rec.kind(&path, Kind::Tuple);
        visitor.visit_seq(Items {
            rec,
            path,
            tuple: true,
            next: 0,
            len,
        })
    }

    fn deserialize_tuple_struct<V: Visitor<'de>>(
        self,
        name: &'static str,
        len: usize,
        visitor: V,
    ) -> Result<V::Value, ProbeError> {
        self.named(name, |probe| {
            de::Deserializer::deserialize_tuple(probe, len, visitor)
        })
    }

    fn deserialize_map<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, ProbeError> {
        let Probe { rec, path } = self;
        let what = expecting(&visitor);
        if what.starts_with("struct ") {
            // 带 `flatten` 的结构体走这里，不报字段表
            rec.kind(&path, Kind::Opaque(format!("flatten，期望 {what}")));
            return visitor.visit_map(Entries { rec, path, left: 0 });
        }
        rec.kind(&path, Kind::Map);
        let left = usize::from(!rec.with(|s| s.empty.contains(&path)));
        let entries = Entries {
            rec,
            path: format!("{path}{{}}"),
            left,
        };
        visitor
            .visit_map(entries)
            .map_err(|e| rec.fall_back(e, Fallback::GiveEmpty, &path))
    }

    fn deserialize_struct<V: Visitor<'de>>(
        self,
        name: &'static str,
        fields: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, ProbeError> {
        self.fields(Some(name), fields, visitor)
    }

    fn deserialize_enum<V: Visitor<'de>>(
        self,
        name: &'static str,
        variants: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, ProbeError> {
        self.named(name, |probe| probe.variant(variants, visitor))
    }
}

/// 结构体的键：`fields` 逐个给（跳过退掉的与别名），值在「父路径.键」下问。
struct Keys<'a, 'p> {
    rec: &'a Recorder,
    path: &'p str,
    fields: &'static [&'static str],
    next: usize,
    current: Option<&'static str>,
    offered: &'p RefCell<Vec<&'static str>>,
}

impl<'de> MapAccess<'de> for Keys<'_, '_> {
    type Error = ProbeError;

    fn next_key_seed<K: DeserializeSeed<'de>>(
        &mut self,
        seed: K,
    ) -> Result<Option<K::Value>, ProbeError> {
        while let Some(&key) = self.fields.get(self.next) {
            self.next += 1;
            let child = format!("{}.{key}", self.path);
            if self
                .rec
                .with(|s| s.omit.contains(&child) || s.aliases.contains(&child))
            {
                continue;
            }
            self.current = Some(key);
            self.offered.borrow_mut().push(key);
            return seed.deserialize(StrDeserializer::new(key)).map(Some);
        }
        Ok(None)
    }

    fn next_value_seed<V: DeserializeSeed<'de>>(
        &mut self,
        seed: V,
    ) -> Result<V::Value, ProbeError> {
        let key = self
            .current
            .take()
            .ok_or_else(|| de::Error::custom("没给键先要值"))?;
        self.rec.with(|s| {
            if let Some(Kind::Struct(fields)) = s.nodes.get_mut(self.path) {
                fields.insert(key);
            }
        });
        let child = format!("{}.{key}", self.path);
        seed.deserialize(Probe {
            rec: self.rec,
            path: child.clone(),
        })
        .map_err(|e| self.rec.fall_back(e, Fallback::OmitKey, &child))
    }
}

/// 映射：给 `left` 组键值（0 或 1），值在 `path`（「路径{}」）下问。
struct Entries<'a> {
    rec: &'a Recorder,
    path: String,
    left: usize,
}

impl<'de> MapAccess<'de> for Entries<'_> {
    type Error = ProbeError;

    fn next_key_seed<K: DeserializeSeed<'de>>(
        &mut self,
        seed: K,
    ) -> Result<Option<K::Value>, ProbeError> {
        if self.left == 0 {
            return Ok(None);
        }
        self.left -= 1;
        seed.deserialize(MapKey).map(Some).inspect_err(|e| {
            self.rec
                .kind(&self.path, Kind::Opaque(format!("映射键不收缺省值：{e}")));
        })
    }

    fn next_value_seed<V: DeserializeSeed<'de>>(
        &mut self,
        seed: V,
    ) -> Result<V::Value, ProbeError> {
        seed.deserialize(Probe {
            rec: self.rec,
            path: self.path.clone(),
        })
    }

    fn size_hint(&self) -> Option<usize> {
        Some(self.left)
    }
}

/// 序列给 `len` 个元素，都在 `path`（「路径[]」）下问；元组逐位在「路径[i]」下问。
struct Items<'a> {
    rec: &'a Recorder,
    path: String,
    tuple: bool,
    next: usize,
    len: usize,
}

impl<'de> SeqAccess<'de> for Items<'_> {
    type Error = ProbeError;

    fn next_element_seed<T: DeserializeSeed<'de>>(
        &mut self,
        seed: T,
    ) -> Result<Option<T::Value>, ProbeError> {
        if self.next == self.len {
            return Ok(None);
        }
        let path = if self.tuple {
            format!("{}[{}]", self.path, self.next)
        } else {
            self.path.clone()
        };
        self.next += 1;
        seed.deserialize(Probe {
            rec: self.rec,
            path,
        })
        .map(Some)
    }

    fn size_hint(&self) -> Option<usize> {
        Some(self.len - self.next)
    }
}

/// 外部打标枚举这一趟取的变体。
struct Variant<'a> {
    rec: &'a Recorder,
    path: String,
    name: &'static str,
}

impl<'a> Variant<'a> {
    /// 带数据的变体：线上是 `{ "变体": 内容 }`，内容在「路径.变体」下问。
    fn content(self) -> Probe<'a> {
        let Variant { rec, path, name } = self;
        rec.with(|s| {
            if let Some(Kind::Enum(data)) = s.nodes.get_mut(&path) {
                data.insert(name);
            }
        });
        Probe {
            rec,
            path: format!("{path}.{name}"),
        }
    }
}

impl<'de> EnumAccess<'de> for Variant<'_> {
    type Error = ProbeError;
    type Variant = Self;

    fn variant_seed<T: DeserializeSeed<'de>>(
        self,
        seed: T,
    ) -> Result<(T::Value, Self), ProbeError> {
        let value = seed.deserialize(StrDeserializer::<ProbeError>::new(self.name))?;
        Ok((value, self))
    }
}

impl<'de> VariantAccess<'de> for Variant<'_> {
    type Error = ProbeError;

    fn unit_variant(self) -> Result<(), ProbeError> {
        Ok(())
    }

    fn newtype_variant_seed<T: DeserializeSeed<'de>>(
        self,
        seed: T,
    ) -> Result<T::Value, ProbeError> {
        seed.deserialize(self.content())
    }

    fn tuple_variant<V: Visitor<'de>>(
        self,
        len: usize,
        visitor: V,
    ) -> Result<V::Value, ProbeError> {
        de::Deserializer::deserialize_tuple(self.content(), len, visitor)
    }

    fn struct_variant<V: Visitor<'de>>(
        self,
        fields: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, ProbeError> {
        self.content().fields(None, fields, visitor)
    }
}

/// 映射键：字符串键给空串、整数键给 0、枚举键取第一个变体；不记路径。
struct MapKey;

macro_rules! zeros {
    ($($method:ident => $visit:ident;)*) => {$(
        fn $method<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, ProbeError> {
            visitor.$visit(0)
        }
    )*};
}

impl<'de> de::Deserializer<'de> for MapKey {
    type Error = ProbeError;

    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, ProbeError> {
        visitor.visit_str("")
    }

    zeros! {
        deserialize_i8 => visit_i8;
        deserialize_i16 => visit_i16;
        deserialize_i32 => visit_i32;
        deserialize_i64 => visit_i64;
        deserialize_u8 => visit_u8;
        deserialize_u16 => visit_u16;
        deserialize_u32 => visit_u32;
        deserialize_u64 => visit_u64;
    }

    fn deserialize_enum<V: Visitor<'de>>(
        self,
        _: &'static str,
        variants: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, ProbeError> {
        visitor.visit_enum(StrDeserializer::new(
            variants.first().copied().unwrap_or_default(),
        ))
    }

    fn deserialize_newtype_struct<V: Visitor<'de>>(
        self,
        _: &'static str,
        visitor: V,
    ) -> Result<V::Value, ProbeError> {
        visitor.visit_newtype_struct(self)
    }

    serde::forward_to_deserialize_any! {
        bool i128 u128 f32 f64 char str string bytes byte_buf option unit unit_struct seq
        tuple tuple_struct map struct identifier ignored_any
    }
}

/// 用探针把 `T` 的反序列化一趟趟重走，直到某一趟一条新退法也没学到。
fn schema_of<T: DeserializeOwned>() -> Schema {
    let rec = Recorder::default();
    for _ in 0..10_000 {
        let before = rec.progress();
        rec.with(|s| s.stack.clear());
        // 每趟要么走通，要么离出错处最近的一层记下一条新退法，要么在根上走不通收工；结果本身不要
        let _ = T::deserialize(Probe {
            rec: &rec,
            path: "$".to_owned(),
        });
        if rec.progress() == before {
            let State {
                nodes, rejected, ..
            } = rec.0.into_inner();
            return Schema { nodes, rejected };
        }
    }
    panic!("探针重走一万趟还在学新退法");
}

/* ───────────────────────── 比对 ───────────────────────── */

/// 问出来的形状：路径 → 形状，外加缺省值被拒的叶子（只进报告：叶子本来就没有下一层）。
struct Schema {
    nodes: BTreeMap<String, Kind>,
    rejected: BTreeMap<String, String>,
}

/// 夹具里实际出现的路径，外加对象类位置取 null 的实例。
#[derive(Default)]
struct Seen {
    present: BTreeSet<String>,
    nulls: BTreeSet<String>,
}

/// 序列元素 / 映射值所在的路径。
fn items_of(kind: &Kind, path: &str) -> Option<String> {
    match kind {
        Kind::Seq => Some(format!("{path}[]")),
        Kind::Map => Some(format!("{path}{{}}")),
        _ => None,
    }
}

impl Schema {
    /// 对象类：结构体（含递归止步处），或元素 / 值是对象类的序列 / 映射。
    fn object_like(&self, path: &str) -> bool {
        match self.nodes.get(path) {
            Some(Kind::Struct(_)) => true,
            Some(kind) => items_of(kind, path).is_some_and(|items| self.object_like(&items)),
            None => false,
        }
    }

    /// 按契约应当出现的路径：字段、带数据的变体，元素是对象类的数组 / 映射记 `(non-empty)`。
    fn expected(&self) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        for (path, kind) in &self.nodes {
            match kind {
                Kind::Struct(keys) | Kind::Enum(keys) => {
                    out.extend(keys.iter().map(|key| format!("{path}.{key}")));
                }
                _ => {
                    if let Some(items) =
                        items_of(kind, path).filter(|items| self.object_like(items))
                    {
                        out.insert(format!("{items} (non-empty)"));
                    }
                }
            }
        }
        out
    }

    fn walk(&self, value: &Value, path: &str, seen: &mut Seen) {
        let Some(kind) = self.nodes.get(path) else {
            return;
        };
        if value.is_null() {
            if self.object_like(path) {
                seen.nulls.insert(format!("{path} (non-null)"));
            }
            return;
        }
        match (kind, value) {
            (Kind::Struct(fields), Value::Object(obj)) => {
                for field in fields {
                    if let Some(child) = obj.get(*field) {
                        self.step(child, format!("{path}.{field}"), seen);
                    }
                }
            }
            (Kind::Enum(data), Value::Object(obj)) if obj.len() == 1 => {
                for (variant, content) in obj {
                    if data.contains(variant.as_str()) {
                        self.step(content, format!("{path}.{variant}"), seen);
                    }
                }
            }
            (Kind::Seq, Value::Array(items)) => self.walk_items(items, &format!("{path}[]"), seen),
            (Kind::Map, Value::Object(obj)) => {
                self.walk_items(obj.values(), &format!("{path}{{}}"), seen);
            }
            (Kind::Tuple, Value::Array(items)) => {
                for (i, item) in items.iter().enumerate() {
                    self.walk(item, &format!("{path}[{i}]"), seen);
                }
            }
            _ => {}
        }
    }

    /// 字段 / 变体出现了：记下，往下走。
    fn step(&self, value: &Value, path: String, seen: &mut Seen) {
        self.walk(value, &path, seen);
        seen.present.insert(path);
    }

    /// 数组元素 / 映射值：任一实例在即算 `(non-empty)`，逐个往下走。
    fn walk_items<'v>(
        &self,
        items: impl IntoIterator<Item = &'v Value>,
        path: &str,
        seen: &mut Seen,
    ) {
        let mut any = false;
        for item in items {
            any = true;
            self.walk(item, path, seen);
        }
        if any {
            seen.present.insert(format!("{path} (non-empty)"));
        }
    }

    /// 缺口：期望里夹具没给的，加上对象类位置取 null 的实例；排好序。
    fn missing(&self, sample: &Value) -> Vec<String> {
        let mut seen = Seen::default();
        self.walk(sample, "$", &mut seen);
        let mut out: Vec<String> = self
            .expected()
            .into_iter()
            .filter(|path| !seen.present.contains(path))
            .collect();
        out.extend(seen.nulls);
        out.sort();
        out
    }

    /// 不透明叶子：路径 → 原因。
    fn opaque(&self) -> BTreeMap<&str, &str> {
        self.nodes
            .iter()
            .filter_map(|(path, kind)| match kind {
                Kind::Opaque(why) => Some((path.as_str(), why.as_str())),
                _ => None,
            })
            .collect()
    }
}

/* ───────────────────────── 用例 ───────────────────────── */

/// 契约加了字段（含嵌套结构体里的）而夹具没补，这里红；在 hm-core `tests/contract_sample/` 补值，再
/// `cargo xtask gen-contract-fixture` 重写夹具。
#[test]
fn appstate_sample_covers_every_contract_path() {
    let schema = schema_of::<AppState>();
    let expected = schema.expected().len();
    assert!(expected > 1000, "探针失灵：只问出 {expected} 条路径");
    let missing = schema.missing(&read_sample());
    let opaque: Vec<String> = schema
        .opaque()
        .into_iter()
        .map(|(path, why)| format!("{path}：{why}"))
        .collect();
    assert!(
        missing.is_empty(),
        "{SAMPLE} 没覆盖 {} 条契约路径（在 hm-core tests/contract_sample/ 补值后重跑 cargo xtask gen-contract-fixture）：\n{}\n\n\
         探针看不进去、其下不计路径的不透明叶子：\n{}",
        missing.len(),
        missing.join("\n"),
        opaque.join("\n"),
    );
}

/// 口径自测用的小契约：只拿派生的 `Deserialize` 喂探针。
#[expect(dead_code, reason = "字段只经派生的 Deserialize 写入，用例从不读")]
mod tiny {
    use std::collections::BTreeMap;

    use hm_contract::types::{DeckPosition, TrackedMechanic};
    use serde::Deserialize;

    #[derive(Deserialize)]
    pub(super) struct Root {
        a: i64,
        b: Option<Inner>,
        list: Vec<Inner>,
        map: BTreeMap<String, Inner>,
        n: Option<Inner>,
        lit: Option<Lit>,
    }

    #[derive(Deserialize)]
    pub(super) struct Inner {
        c: Option<String>,
        d: bool,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "lowercase")]
    pub(super) enum Lit {
        X,
        Y,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub(super) struct Probed {
        shapes: Vec<Shape>,
        raw: serde_json::Value,
        /// untagged，空串两个分支都不收，又是必填
        position: DeckPosition,
        after: Inner,
        tree: Tree,
        #[serde(alias = "aOld")]
        b_new: Inner,
        #[serde(alias = "zOld")]
        c_new: i64,
        /// 手写 `Deserialize`，不收空串
        mechanic: Option<TrackedMechanic>,
    }

    #[derive(Deserialize)]
    pub(super) enum Shape {
        Dot,
        Circle { r: f64 },
        Rect(Size),
    }

    #[derive(Deserialize)]
    pub(super) struct Size {
        w: f64,
        h: f64,
    }

    #[derive(Deserialize)]
    pub(super) struct Tree {
        label: String,
        kids: Vec<Tree>,
        next: Option<Box<Tree>>,
    }
}

/// 口径自测：缺字段、对象数组为空、可空对象取 null、空映射都记为未覆盖，缺席对象的整棵子树一并列出；
/// 数组元素里的字段任一实例出现即算。
#[test]
fn path_coverage_flags_gaps() {
    let schema = schema_of::<tiny::Root>();
    let gaps = json!({
        "a": 1,
        "list": [{ "d": true }, { "c": "x", "d": false }],
        "map": {},
        "n": null,
    });
    assert_eq!(
        schema.missing(&gaps),
        [
            "$.b",
            "$.b.c",
            "$.b.d",
            "$.lit",
            "$.map{} (non-empty)",
            "$.map{}.c",
            "$.map{}.d",
            "$.n (non-null)",
            "$.n.c",
            "$.n.d",
        ]
    );
    let inner = json!({ "c": "x", "d": true });
    let empty_list = json!({
        "a": 1,
        "b": inner,
        "list": [],
        "map": { "k": inner },
        "n": inner,
        "lit": "x",
    });
    assert_eq!(
        schema.missing(&empty_list),
        ["$.list[] (non-empty)", "$.list[].c", "$.list[].d"]
    );
}

/// 探针的走法：外部打标枚举逐个变体走、内容记在「路径.变体」下；`deserialize_any` 与不收缺省值的手写
/// `Deserialize` 不 panic、记成叶子；必填字段走不通时后面的字段照问；递归类型止步；别名不计（主名在前在后都一样）。
#[test]
fn probe_walks_variants_and_survives_opaque_recursive_and_alias_fields() {
    let schema = schema_of::<tiny::Probed>();
    assert_eq!(
        schema.expected().into_iter().collect::<Vec<_>>(),
        [
            "$.after",
            "$.after.c",
            "$.after.d",
            "$.bNew",
            "$.bNew.c",
            "$.bNew.d",
            "$.cNew",
            "$.mechanic",
            "$.position",
            "$.raw",
            "$.shapes",
            "$.shapes[].Circle",
            "$.shapes[].Circle.r",
            "$.shapes[].Rect",
            "$.shapes[].Rect.h",
            "$.shapes[].Rect.w",
            "$.tree",
            "$.tree.kids",
            "$.tree.kids[] (non-empty)",
            "$.tree.label",
            "$.tree.next",
        ]
    );
    assert_eq!(
        schema.opaque().into_keys().collect::<Vec<_>>(),
        ["$.position", "$.raw"]
    );
    assert_eq!(schema.rejected.keys().collect::<Vec<_>>(), ["$.mechanic"]);
    let sample = json!({
        "shapes": ["Dot", { "Circle": { "r": 1.0 } }],
        "raw": { "whatever": [1, 2] },
        "position": "top",
        "after": { "c": "x", "d": true },
        "tree": { "label": "a", "kids": [{ "label": "b", "kids": [] }], "next": null },
        "bNew": { "c": "x", "d": true },
        "cNew": 1,
        "mechanic": "TAUNT",
    });
    assert_eq!(
        schema.missing(&sample),
        [
            "$.shapes[].Rect",
            "$.shapes[].Rect.h",
            "$.shapes[].Rect.w",
            "$.tree.next (non-null)",
        ]
    );
}

/// 真夹具删掉一条已知路径（嵌套对象字段）、清空一个对象数组、把可空对象置 null，检查都得报出来。
#[test]
fn removing_a_known_sample_path_is_reported() {
    let schema = schema_of::<AppState>();
    let mut sample = read_sample();
    let before = schema.missing(&sample);
    sample
        .pointer_mut("/hs")
        .and_then(Value::as_object_mut)
        .and_then(|hs| hs.remove("restoreNotice"))
        .expect("夹具里有 hs.restoreNotice");
    *sample
        .pointer_mut("/hs/loopHealth/loops")
        .expect("夹具里有 hs.loopHealth.loops") = json!([]);
    *sample.pointer_mut("/deck").expect("夹具里有 deck") = Value::Null;
    let after = schema.missing(&sample);
    for path in [
        "$.hs.restoreNotice",
        "$.hs.restoreNotice.kind",
        "$.hs.loopHealth.loops[] (non-empty)",
        "$.hs.loopHealth.loops[].name",
        "$.deck (non-null)",
        "$.deck.cards",
    ] {
        assert!(
            !before.iter().any(|p| p == path) && after.iter().any(|p| p == path),
            "{path}：改夹具前不该报、改后必须报"
        );
    }
}
