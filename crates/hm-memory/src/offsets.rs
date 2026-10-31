//! 偏移表（D8：外置 + 版本探测）。
//!
//! 内嵌一份 `offsets/unity-mono-x64.json`，`--offsets <path>` 可整表覆盖而不必重新发版——
//! 炉石换 Unity 版本时只要补一条 entry，不必改代码。字段名与 HmReader.cs 的 `MonoOffsets`
//! 常量逐字对应，便于与 unityspy / Firestone 的表直接对照。

use std::fmt;

use serde::Deserialize;

/// 内嵌表：随二进制发布，`--offsets` 未给或读取失败时使用。
pub const EMBEDDED_JSON: &str = include_str!("../offsets/unity-mono-x64.json");

/// 内嵌表的方案标识；真正上报的是表里的 `schema` 字段，这里只作门禁对照
/// （以 `unity2019-22/` 开头：源自已归档的
/// `archive/electron-ts:src/main/memoryReader.ts` 的 `sidecarHandshakeCompatible`，
/// Rust 宿主在进程内直连本 crate，已不再做握手校验）。
#[cfg(test)]
pub const EMBEDDED_SCHEMA: &str = "unity2019-22/v2";

/// Mono 结构偏移（x64 PE）。全部为相对字节偏移，取值范围小，用 i64 便于与地址相加。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MonoOffsets {
    pub assembly_image: i64,
    pub referenced_assemblies: i64,
    pub image_class_cache: i64,
    pub hash_table_size: i64,
    pub hash_table_table: i64,
    pub type_definition_field_size: i64,
    pub type_definition_parent: i64,
    pub type_definition_name: i64,
    pub type_definition_namespace: i64,
    pub type_definition_vtable_size: i64,
    pub type_definition_fields: i64,
    pub type_definition_runtime_info: i64,
    pub type_definition_field_count: i64,
    pub type_definition_next_class_cache: i64,
    pub type_definition_runtime_info_domain_vtables: i64,
    pub vtable: i64,
}

/// 表条目：一个 Unity 版本前缀对应一套偏移。
#[derive(Debug, Clone)]
pub struct OffsetsEntry {
    pub unity_version_prefix: String,
    pub arch: String,
    pub offsets: MonoOffsets,
}

#[derive(Debug, Clone)]
pub struct OffsetsTable {
    pub schema: String,
    pub entries: Vec<OffsetsEntry>,
    /// 供握手行的 `offsetsSource` 上报：内嵌还是某个文件。
    pub source: OffsetsSource,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OffsetsSource {
    Embedded,
    File(String),
}

impl fmt::Display for OffsetsSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            OffsetsSource::Embedded => write!(f, "embedded"),
            OffsetsSource::File(p) => write!(f, "file:{p}"),
        }
    }
}

/// 版本探测结果：命中的条目 + 未命中时按表序排列的候选（与 v1「先 2021/2022 再 2019/2020」同义）。
#[derive(Debug, Clone)]
pub struct OffsetsSelection {
    /// 命中的版本前缀；None 表示没匹配上，candidates 退化为整表（v1 的依次试探）
    pub matched_prefix: Option<String>,
    pub candidates: Vec<MonoOffsets>,
}

#[derive(Debug)]
pub enum OffsetsError {
    Json(String),
    Schema(String),
    Field(String),
}

impl fmt::Display for OffsetsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            OffsetsError::Json(m) => write!(f, "offsets json: {m}"),
            OffsetsError::Schema(m) => write!(f, "offsets schema: {m}"),
            OffsetsError::Field(m) => write!(f, "offsets field: {m}"),
        }
    }
}

#[derive(Deserialize)]
struct RawTable {
    schema: String,
    entries: Vec<RawEntry>,
}

#[derive(Deserialize)]
struct RawEntry {
    #[serde(rename = "unityVersionPrefix")]
    unity_version_prefix: String,
    #[serde(default = "default_arch")]
    arch: String,
    offsets: serde_json::Map<String, serde_json::Value>,
}

fn default_arch() -> String {
    "x64".to_string()
}

/// 偏移值允许写成 JSON 数字或 `"0x4d0"` 十六进制串——表是给人读的，十六进制才对得上 unityspy。
fn parse_offset(
    map: &serde_json::Map<String, serde_json::Value>,
    key: &str,
) -> Result<i64, OffsetsError> {
    let v = map
        .get(key)
        .ok_or_else(|| OffsetsError::Field(format!("missing {key}")))?;
    let n = match v {
        serde_json::Value::Number(n) => n
            .as_i64()
            .ok_or_else(|| OffsetsError::Field(format!("{key} is not an integer")))?,
        serde_json::Value::String(s) => {
            let t = s.trim();
            let parsed = if let Some(hex) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
                i64::from_str_radix(hex, 16)
            } else {
                t.parse::<i64>()
            };
            parsed.map_err(|_| OffsetsError::Field(format!("{key} is not a number: {s}")))?
        }
        _ => return Err(OffsetsError::Field(format!("{key} has unsupported type"))),
    };
    // 结构偏移都是小正数；负值或越界值多半是手改表时写错了，早失败好过运行期读野地址。
    if !(0..=0x10000).contains(&n) {
        return Err(OffsetsError::Field(format!("{key} out of range: {n}")));
    }
    Ok(n)
}

pub fn parse_table(json: &str, source: OffsetsSource) -> Result<OffsetsTable, OffsetsError> {
    let raw: RawTable =
        serde_json::from_str(json).map_err(|e| OffsetsError::Json(e.to_string()))?;
    if raw.schema.is_empty() || raw.schema.len() > 64 {
        return Err(OffsetsError::Schema(format!("bad schema: {}", raw.schema)));
    }
    if raw.entries.is_empty() {
        return Err(OffsetsError::Schema("no entries".into()));
    }
    let mut entries = Vec::with_capacity(raw.entries.len());
    for e in raw.entries {
        let m = &e.offsets;
        let offsets = MonoOffsets {
            assembly_image: parse_offset(m, "AssemblyImage")?,
            referenced_assemblies: parse_offset(m, "ReferencedAssemblies")?,
            image_class_cache: parse_offset(m, "ImageClassCache")?,
            hash_table_size: parse_offset(m, "HashTableSize")?,
            hash_table_table: parse_offset(m, "HashTableTable")?,
            type_definition_field_size: parse_offset(m, "TypeDefinitionFieldSize")?,
            type_definition_parent: parse_offset(m, "TypeDefinitionParent")?,
            type_definition_name: parse_offset(m, "TypeDefinitionName")?,
            type_definition_namespace: parse_offset(m, "TypeDefinitionNamespace")?,
            type_definition_vtable_size: parse_offset(m, "TypeDefinitionVTableSize")?,
            type_definition_fields: parse_offset(m, "TypeDefinitionFields")?,
            type_definition_runtime_info: parse_offset(m, "TypeDefinitionRuntimeInfo")?,
            type_definition_field_count: parse_offset(m, "TypeDefinitionFieldCount")?,
            type_definition_next_class_cache: parse_offset(m, "TypeDefinitionNextClassCache")?,
            type_definition_runtime_info_domain_vtables: parse_offset(
                m,
                "TypeDefinitionRuntimeInfoDomainVTables",
            )?,
            vtable: parse_offset(m, "VTable")?,
        };
        if offsets.type_definition_field_size == 0 {
            // 字段步长为 0 会让字段遍历原地打转，表写错时直接拒绝加载
            return Err(OffsetsError::Field(
                "TypeDefinitionFieldSize must not be 0".into(),
            ));
        }
        entries.push(OffsetsEntry {
            unity_version_prefix: e.unity_version_prefix,
            arch: e.arch,
            offsets,
        });
    }
    Ok(OffsetsTable {
        schema: raw.schema,
        entries,
        source,
    })
}

pub fn embedded_table() -> OffsetsTable {
    // 内嵌表随仓库一起进门禁（下方 embedded_table_is_valid 用例），解析失败属于构建期错误。
    parse_table(EMBEDDED_JSON, OffsetsSource::Embedded).expect("embedded offsets table must parse")
}

/// 读 `--offsets <path>` 指定的表；失败时由调用方回落到内嵌表并在 stderr 说明。
pub fn load_file(path: &str) -> Result<OffsetsTable, OffsetsError> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| OffsetsError::Json(format!("cannot read {path}: {e}")))?;
    parse_table(&text, OffsetsSource::File(path.to_string()))
}

impl OffsetsTable {
    /// 按 `UnityPlayer.dll` 版本资源选表；读不到版本或无匹配时给出全部候选（表序）。
    pub fn select(&self, unity_version: Option<&str>) -> OffsetsSelection {
        if let Some(v) = unity_version {
            let v = v.trim();
            if !v.is_empty() {
                // 前缀更长者更精确（"2022.3." 优先于 "2022."）
                let mut hit: Option<&OffsetsEntry> = None;
                for e in &self.entries {
                    if e.arch != "x64" || !v.starts_with(&e.unity_version_prefix) {
                        continue;
                    }
                    if hit
                        .is_none_or(|h| e.unity_version_prefix.len() > h.unity_version_prefix.len())
                    {
                        hit = Some(e);
                    }
                }
                if let Some(e) = hit {
                    return OffsetsSelection {
                        matched_prefix: Some(e.unity_version_prefix.clone()),
                        candidates: vec![e.offsets],
                    };
                }
            }
        }
        OffsetsSelection {
            matched_prefix: None,
            candidates: self
                .entries
                .iter()
                .filter(|e| e.arch == "x64")
                .map(|e| e.offsets)
                .collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_table_is_valid() {
        let t = embedded_table();
        assert_eq!(t.schema, EMBEDDED_SCHEMA);
        assert_eq!(t.source.to_string(), "embedded");
        assert_eq!(t.entries.len(), 5);
        // 2026-09-20 在 Hearthstone 6000.3.11.3145967 真进程验证：
        // 找到 50 个程序集、Assembly-CSharp 与 SceneMgr，确认沿用 2022.3 Mono 布局。
        let u6000 = t.select(Some("6000.3.11.3145967"));
        assert_eq!(u6000.matched_prefix.as_deref(), Some("6000.3"));
        assert_eq!(u6000.candidates[0].image_class_cache, 0x4d0);
        assert_eq!(u6000.candidates[0].type_definition_field_count, 0x100);
        assert_eq!(u6000.candidates[0].vtable, 0x48);
        // 与 HmReader.cs MonoOffsets.Unity2021_2022_x64 / Unity2019_2020_x64 逐字段对齐
        let u22 = t.select(Some("2022.3.20f1"));
        assert_eq!(u22.matched_prefix.as_deref(), Some("2022."));
        let o = u22.candidates[0];
        assert_eq!(o.assembly_image, 0x60);
        assert_eq!(o.referenced_assemblies, 0xa0);
        assert_eq!(o.image_class_cache, 0x4d0);
        assert_eq!(o.type_definition_field_count, 0x100);
        assert_eq!(o.type_definition_next_class_cache, 0x108);
        assert_eq!(o.vtable, 0x48);

        let u19 = t.select(Some("2019.4.40f1"));
        assert_eq!(u19.matched_prefix.as_deref(), Some("2019."));
        let o = u19.candidates[0];
        assert_eq!(o.referenced_assemblies, 0xc8);
        assert_eq!(o.image_class_cache, 0x4c0);
        assert_eq!(o.vtable, 0x40);
        assert_eq!(o.type_definition_field_count, 0x100);
    }

    #[test]
    fn unknown_version_falls_back_to_table_order() {
        let t = embedded_table();
        for probe in [None, Some(""), Some("6000.4.1f1")] {
            let sel = t.select(probe);
            assert!(sel.matched_prefix.is_none(), "{probe:?} 不应命中");
            assert_eq!(sel.candidates.len(), 5);
            // 表序即试探顺序：先已验证的 Unity 6000/2021/2022 布局，再 2019/2020
            assert_eq!(sel.candidates[0].image_class_cache, 0x4d0);
            assert_eq!(sel.candidates[4].image_class_cache, 0x4c0);
        }
    }

    #[test]
    fn longest_prefix_wins() {
        let json = r#"{"schema":"unity2019-22/v2","entries":[
          {"unityVersionPrefix":"2022.","arch":"x64","offsets":{"AssemblyImage":1,"ReferencedAssemblies":1,"ImageClassCache":1,"HashTableSize":1,"HashTableTable":1,"TypeDefinitionFieldSize":1,"TypeDefinitionParent":1,"TypeDefinitionName":1,"TypeDefinitionNamespace":1,"TypeDefinitionVTableSize":1,"TypeDefinitionFields":1,"TypeDefinitionRuntimeInfo":1,"TypeDefinitionFieldCount":1,"TypeDefinitionNextClassCache":1,"TypeDefinitionRuntimeInfoDomainVTables":1,"VTable":1}},
          {"unityVersionPrefix":"2022.3.","arch":"x64","offsets":{"AssemblyImage":2,"ReferencedAssemblies":2,"ImageClassCache":2,"HashTableSize":2,"HashTableTable":2,"TypeDefinitionFieldSize":2,"TypeDefinitionParent":2,"TypeDefinitionName":2,"TypeDefinitionNamespace":2,"TypeDefinitionVTableSize":2,"TypeDefinitionFields":2,"TypeDefinitionRuntimeInfo":2,"TypeDefinitionFieldCount":2,"TypeDefinitionNextClassCache":2,"TypeDefinitionRuntimeInfoDomainVTables":2,"VTable":2}}]}"#;
        let t = parse_table(json, OffsetsSource::File("x.json".into())).expect("parse");
        assert_eq!(t.source.to_string(), "file:x.json");
        let sel = t.select(Some("2022.3.20f1"));
        assert_eq!(sel.matched_prefix.as_deref(), Some("2022.3."));
        assert_eq!(sel.candidates[0].vtable, 2);
        assert_eq!(t.select(Some("2022.1.0f1")).candidates[0].vtable, 1);
    }

    #[test]
    fn rejects_malformed_tables() {
        assert!(matches!(
            parse_table("not json", OffsetsSource::Embedded),
            Err(OffsetsError::Json(_))
        ));
        assert!(matches!(
            parse_table(r#"{"schema":"x/v1","entries":[]}"#, OffsetsSource::Embedded),
            Err(OffsetsError::Schema(_))
        ));
        let missing = r#"{"schema":"unity2019-22/v2","entries":[{"unityVersionPrefix":"2022.","offsets":{"AssemblyImage":"0x60"}}]}"#;
        assert!(matches!(
            parse_table(missing, OffsetsSource::Embedded),
            Err(OffsetsError::Field(_))
        ));
        let out_of_range = EMBEDDED_JSON.replace("\"0x4d0\"", "\"0x7fffffff\"");
        assert!(matches!(
            parse_table(&out_of_range, OffsetsSource::Embedded),
            Err(OffsetsError::Field(_))
        ));
    }

    #[test]
    fn hex_and_decimal_offsets_are_equivalent() {
        let decimal = EMBEDDED_JSON
            .replace("\"0x4d0\"", "1232")
            .replace("\"0x60\"", "96");
        let t = parse_table(&decimal, OffsetsSource::Embedded).expect("parse");
        let o = t.select(Some("2021.3.1f1")).candidates[0];
        assert_eq!(o.image_class_cache, 0x4d0);
        assert_eq!(o.assembly_image, 0x60);
    }

    #[test]
    fn load_file_overrides_embedded() {
        let dir = std::env::temp_dir().join(format!("hm-offsets-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("mkdir");
        let path = dir.join("offsets.json");
        std::fs::write(
            &path,
            EMBEDDED_JSON.replace("unity2019-22/v2", "unity2019-22/v3"),
        )
        .expect("write");
        let p = path.to_string_lossy().to_string();
        let t = load_file(&p).expect("load");
        assert_eq!(t.schema, "unity2019-22/v3");
        assert_eq!(t.source, OffsetsSource::File(p));
        assert!(load_file("/definitely/not/here.json").is_err());
        std::fs::remove_dir_all(&dir).ok();
    }
}
