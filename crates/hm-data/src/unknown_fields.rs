//! 存档记录的「未知字段原样保留」（IR-C-04）。
//!
//! 战绩 / 卡组库的清洗按已知字段重建对象。新构建写入的新字段（批 4 的 `oppArchetype` /
//! `mulligan` 一类）以前会在旧构建下一次快照压缩 / 滚动归档时整批剥掉，再升级回来也找不回。
//! 现在把本构建不认识的键原样收进记录的 `extra`（`#[serde(flatten)]`），回写时原样写出——
//! 与设置的 B4-18「同版本未知键原样保留」同口径。
//!
//! 「认不认识」以**类型本身**为准：登记表 `known` 只是快路径，表外的键再用一次探针反序列化
//! 确认。以后别的改动给记录加了具名字段却忘了登记，也只是慢一点，不会把同一个键既当具名
//! 字段又收进 `extra`（那样写出来就是重复键）。

use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

/// `raw` 里本构建不认识的键（值原样克隆）。
///
/// - `known`：类型具名字段的驼峰键（快路径）；
/// - `probe_base`：一份能反序列化成 `T` 的最小对象（必填字段都给了值）；
/// - `extra_of`：取 `T` 的 flatten 映射。
pub(crate) fn unknown_fields<T: DeserializeOwned>(
    raw: &Map<String, Value>,
    known: &[&str],
    probe_base: fn() -> Map<String, Value>,
    extra_of: fn(&T) -> &Map<String, Value>,
) -> Map<String, Value> {
    let mut out = Map::new();
    for (key, value) in raw {
        if known.contains(&key.as_str()) || is_named_field::<T>(key, probe_base, extra_of) {
            continue;
        }
        out.insert(key.clone(), value.clone());
    }
    out
}

/// 探针：`key` 是不是 `T` 的具名字段。
///
/// 未知键带 `null` 一定被 flatten 收进 `extra`；具名的 `Option` 字段收下 `null` 后不在 `extra` 里；
/// 具名的非 `Option` 字段收不下 `null`（反序列化失败）——后两种都算具名。
pub(crate) fn is_named_field<T: DeserializeOwned>(
    key: &str,
    probe_base: fn() -> Map<String, Value>,
    extra_of: fn(&T) -> &Map<String, Value>,
) -> bool {
    let mut probe = probe_base();
    probe.insert(key.to_string(), Value::Null);
    match serde_json::from_value::<T>(Value::Object(probe)) {
        Ok(parsed) => !extra_of(&parsed).contains_key(key),
        Err(_) => true,
    }
}
