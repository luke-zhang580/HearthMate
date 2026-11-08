//! 规则表的外置载入（TS: `archive/electron-ts:src/main/hs/ruleData.ts`）。
//!
//! | TS | Rust |
//! | --- | --- |
//! | `loadRuleFile` | [`RuleLoader::load_rule_file`] |
//! | `ruleDataIssues` | [`RuleLoader::issues`] / [`super::RuleSet::rule_data_issues`] |
//! | `ruleGameBuild` | [`RuleLoader::rule_game_build`] / [`super::RuleSet::rule_game_build`] |
//! | `stringRecord` | [`RuleLoader::string_record_noted`] |
//! | `stringListRecord` | [`RuleLoader::string_list_record_noted`] |
//! | `objectRecord` | [`RuleLoader::object_record_noted`] |
//! | `stringSet` | [`RuleLoader::string_set_noted`] |
//!
//! 装表一律走这四个**留痕版**（与 TS 同口径的宽容自由函数 `string_record` 等只剩单测对拍，`#[cfg(test)]`）（[`RuleLoader::string_record_noted`] /
//! [`RuleLoader::string_list_record_noted`] / [`RuleLoader::object_record_noted`] /
//! [`RuleLoader::string_set_noted`]，外加取段的 [`RuleLoader::object_section`] /
//! [`RuleLoader::array_section`]，IR2-I2-07）：段存在却形态不对、条目值类型不对都留痕，
//! 丢弃口径不变。自由函数保留给不需要留痕的调用方。
//!
//! 失败策略照抄 TS：读不到 / 解析失败 / schema 不符一律**降级为空表并留痕**，
//! 绝不用半份表继续跑——奥秘助手宁可什么都不排除，也不能按残表误排除。
//!
//! # 与 TS 的差异（已登记）
//!
//! 1. TS 的 `candidateDirs()` 从 `__dirname` 上溯三级再以 `cwd` 兜底；Rust 侧由调用方
//!    显式给目录（[`super::RuleSet::load`] 单目录，[`super::RuleSet::load_from_dirs`] 多目录），
//!    hm-core 不猜进程布局。
//! 2. `bad JSON (…)` 括号里的文本来自 `serde_json`，与 V8 的措辞不同（同样是定位信息，
//!    不参与任何判定）。
//! 3. 条目值**结构**不合法时（如 `cost` 写成字符串），TS 会把脏条目留在表里、让匹配函数
//!    自然判否；Rust 侧类型化反序列化失败即丢弃该条目并留痕。两者都是「少匹配」方向，
//!    与文件头的 fail-close 口径一致。

use std::fmt;
use std::path::PathBuf;

use indexmap::{IndexMap, IndexSet};
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

/// 载入过程中出现的问题（文件缺失 / JSON 坏 / schema 不符 / 条目结构非法）；正常为空。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleDataIssue {
    /// 规则文件名，如 `secrets.json`。
    pub file: String,
    /// 失败原因（TS 侧 `issues.push(`${fileName}: ${lastError}`)` 的后半段）。
    pub reason: String,
}

impl fmt::Display for RuleDataIssue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.file, self.reason)
    }
}

/// 规则文件的公共头（`schema` / `gameBuild` / `generatedAt`）。
#[derive(Debug, Clone, Default)]
struct RuleFileMeta {
    schema: Option<String>,
    game_build: Option<String>,
}

fn meta_of(value: &Value) -> RuleFileMeta {
    RuleFileMeta {
        schema: value
            .get("schema")
            .and_then(Value::as_str)
            .map(str::to_owned),
        game_build: value
            .get("gameBuild")
            .and_then(Value::as_str)
            .map(str::to_owned),
    }
}

/// 逐份读规则文件的载入器：累积 `issues` 与首个非空 `gameBuild`。
#[derive(Debug, Clone, Default)]
pub struct RuleLoader {
    dirs: Vec<PathBuf>,
    /// 不碰磁盘时的文本来源（文件名 → 内容）；非空则优先于 `dirs`。
    texts: IndexMap<String, String>,
    issues: Vec<RuleDataIssue>,
    game_build: String,
}

impl RuleLoader {
    /// 按给定候选目录顺序查找规则文件（TS 的 `candidateDirs()`）。
    #[must_use]
    pub fn new(dirs: Vec<PathBuf>) -> Self {
        Self {
            dirs,
            texts: IndexMap::new(),
            issues: Vec::new(),
            game_build: String::new(),
        }
    }

    /// 不碰磁盘：直接给出每份文件的文本（键是文件名）。缺的文件按读不到（`not found`）降级。
    #[must_use]
    pub fn from_texts(texts: IndexMap<String, String>) -> Self {
        Self {
            dirs: Vec::new(),
            texts,
            issues: Vec::new(),
            game_build: String::new(),
        }
    }

    /// 规则表对应的游戏 build（`ruleMeta` 用它填 `RuleTable.gameBuild`）；未载入时空串。
    ///
    /// 取**第一份**带非空 `gameBuild` 的文件，与 TS 的 `cachedGameBuild` 同语义；
    /// 载入顺序见 [`super::RuleSet::load_from_dirs`]。
    #[must_use]
    pub fn rule_game_build(&self) -> &str {
        &self.game_build
    }

    /// 载入过程中出现的问题；正常为空。
    #[must_use]
    pub fn issues(&self) -> &[RuleDataIssue] {
        &self.issues
    }

    /// 记下首个非空 `gameBuild` 作全局值（TS `cachedGameBuild` 同语义）。各份文件头自己的 `gameBuild` 只有
    /// 规则表登记要（`TableSource` 随表记）。
    fn remember_build(&mut self, build: Option<String>) {
        if let Some(build) = build.filter(|b| !b.is_empty()) {
            if self.game_build.is_empty() {
                self.game_build = build;
            }
        }
    }

    /// 追加一条留痕（供上层在条目级校验失败时使用）。
    pub fn note(&mut self, file: &str, reason: impl Into<String>) {
        self.issues.push(RuleDataIssue {
            file: file.to_owned(),
            reason: reason.into(),
        });
    }

    /// 文件头 / 段头的核对日期 `verified` 须为 `YYYY-MM-DD`：缺失或格式非法时留痕（`section` 是段名，
    /// 文件头传 `None`；`header` 为 `None` 视为缺失，文件没装上时调用方不调——读不到那一条已经留痕）。
    /// 日期只是核对记录，不参与任何查询，表照常装；规则表登记（测试 / `test-support`）按同一格式拒登，
    /// 这里让宿主的规则数据告警也看得到。
    pub fn verified_noted(&mut self, file: &str, section: Option<&str>, header: Option<&Value>) {
        let verified = header
            .and_then(|v| v.get("verified"))
            .and_then(Value::as_str);
        if verified.is_some_and(is_iso_date) {
            return;
        }
        let key = section.map_or_else(|| "verified".to_owned(), |s| format!("{s}.verified"));
        let reason = match verified {
            Some(got) => format!("{key} 须为 YYYY-MM-DD，实为 {got:?}"),
            None => format!("{key} 缺失（须为 YYYY-MM-DD）"),
        };
        self.note(file, reason);
    }

    /// 读一份规则文件；失败返回 `None` 并记入 [`RuleLoader::issues`]。
    ///
    /// 与 TS 逐分支对应：读失败 → 换下一个目录；读到之后 JSON 坏 / 非对象 / schema 不符 → 直接放弃
    /// （`accept`，与不碰磁盘的文本路径同一份判定）。
    pub fn load_rule_file(&mut self, file_name: &str, schema: &str) -> Option<Value> {
        if !self.texts.is_empty() {
            let Some(text) = self.texts.get(file_name).cloned() else {
                self.note(file_name, "not found");
                return None;
            };
            return self.accept(file_name, &text, schema);
        }
        let mut last_error = String::from("not found");
        let candidates: Vec<PathBuf> = self.dirs.iter().map(|dir| dir.join(file_name)).collect();
        for file in &candidates {
            match std::fs::read_to_string(file) {
                Ok(text) => return self.accept(file_name, &text, schema),
                Err(err) => last_error = read_error_reason(&err),
            }
        }
        self.note(file_name, last_error);
        None
    }

    /// 解析一份已读到的文本并做 schema 校验；失败留痕并返回 `None`。
    fn accept(&mut self, file_name: &str, text: &str, schema: &str) -> Option<Value> {
        let parsed: Value = match serde_json::from_str(text) {
            Ok(v) => v,
            Err(err) => {
                self.note(file_name, format!("bad JSON ({err})"));
                return None;
            }
        };
        if !parsed.is_object() {
            self.note(file_name, "not an object");
            return None;
        }
        let meta = meta_of(&parsed);
        if meta.schema.as_deref() != Some(schema) {
            let got = meta.schema.as_deref().unwrap_or("undefined").to_owned();
            self.note(file_name, format!("schema {got} ≠ {schema}"));
            return None;
        }
        self.remember_build(meta.game_build);
        Some(parsed)
    }

    /// [`RuleLoader::object_record_noted`] + 逐条类型化；反序列化失败的条目丢弃并留痕。
    pub fn typed_record<T: DeserializeOwned>(
        &mut self,
        file_name: &str,
        section: &str,
        raw: Option<&Value>,
    ) -> IndexMap<String, T> {
        let mut out = IndexMap::new();
        for (key, value) in self.object_record_noted(file_name, section, raw) {
            match serde_json::from_value::<T>(Value::Object(value)) {
                Ok(parsed) => {
                    out.insert(key, parsed);
                }
                Err(err) => self.note(file_name, format!("条目 {key} 结构非法（{err}），已丢弃")),
            }
        }
        out
    }

    /* ── 段读取的留痕版（IR2-I2-07）──
     *
     * 文件末尾四个宽容自由函数（`string_record` 等，现只在单测里对拍）对「段存在但形态不对」与「条目值类型不对」一律静默
     * 跳过：IR-A-07 声明的「装表前非法项一律留痕」只覆盖了条目级字段与键名。装表一律改走这组
     * 方法——段缺席照旧按空表（不留痕，缺席由各表的计数锁兜），段存在却形态不对、条目值类型
     * 不对都留痕后再按原口径丢弃。 */

    /// 取对象段：缺席返回 `None`；存在却不是对象时留痕并返回 `None`（调用方按空表处理）。
    pub fn object_section<'a>(
        &mut self,
        file: &str,
        section: &str,
        raw: Option<&'a Value>,
    ) -> Option<&'a Map<String, Value>> {
        match raw? {
            Value::Object(map) => Some(map),
            other => {
                self.note(
                    file,
                    format!(
                        "段 {section} 应是对象、实为 {}，整段按空表处理",
                        json_kind(other)
                    ),
                );
                None
            }
        }
    }

    /// 取数组段：缺席返回 `None`；存在却不是数组时留痕并返回 `None`。
    pub fn array_section<'a>(
        &mut self,
        file: &str,
        section: &str,
        raw: Option<&'a Value>,
    ) -> Option<&'a Vec<Value>> {
        match raw? {
            Value::Array(list) => Some(list),
            other => {
                self.note(
                    file,
                    format!(
                        "段 {section} 应是数组、实为 {}，整段按空表处理",
                        json_kind(other)
                    ),
                );
                None
            }
        }
    }

    /// `string_record`（`#[cfg(test)]`，非生产路径）的留痕版：段不是对象、条目值不是非空字符串都留痕。
    pub fn string_record_noted(
        &mut self,
        file: &str,
        section: &str,
        raw: Option<&Value>,
    ) -> IndexMap<String, String> {
        let mut out = IndexMap::new();
        let Some(map) = self.object_section(file, section, raw) else {
            return out;
        };
        for (k, v) in map {
            match v.as_str().filter(|s| !s.is_empty()) {
                Some(s) => {
                    out.insert(k.clone(), s.to_owned());
                }
                None => self.note(
                    file,
                    format!("段 {section} 的条目 {k} 应是非空字符串（{v}），已丢弃"),
                ),
            }
        }
        out
    }

    /// `string_list_record`（`#[cfg(test)]`，非生产路径）的留痕版：段不是对象、条目值不是数组、数组里的非字符串项都留痕。
    pub fn string_list_record_noted(
        &mut self,
        file: &str,
        section: &str,
        raw: Option<&Value>,
    ) -> IndexMap<String, Vec<String>> {
        let mut out = IndexMap::new();
        let Some(map) = self.object_section(file, section, raw) else {
            return out;
        };
        for (k, v) in map {
            let Some(list) = v.as_array() else {
                self.note(
                    file,
                    format!("段 {section} 的条目 {k} 应是字符串数组（{v}），已丢弃"),
                );
                continue;
            };
            let mut items = Vec::with_capacity(list.len());
            for item in list {
                match item.as_str() {
                    Some(s) => items.push(s.to_owned()),
                    None => self.note(
                        file,
                        format!("段 {section} 的条目 {k} 含非字符串项 {item}，已丢弃该项"),
                    ),
                }
            }
            out.insert(k.clone(), items);
        }
        out
    }

    /// `object_record`（`#[cfg(test)]`，非生产路径）的留痕版：段不是对象、条目值不是对象都留痕。
    pub fn object_record_noted(
        &mut self,
        file: &str,
        section: &str,
        raw: Option<&Value>,
    ) -> IndexMap<String, Map<String, Value>> {
        let mut out = IndexMap::new();
        let Some(map) = self.object_section(file, section, raw) else {
            return out;
        };
        for (k, v) in map {
            match v {
                Value::Object(obj) => {
                    out.insert(k.clone(), obj.clone());
                }
                other => self.note(
                    file,
                    format!(
                        "段 {section} 的条目 {k} 应是对象、实为 {}，已丢弃",
                        json_kind(other)
                    ),
                ),
            }
        }
        out
    }

    /// `string_set`（`#[cfg(test)]`，非生产路径）的留痕版：段不是数组、数组里的非字符串项都留痕。
    pub fn string_set_noted(
        &mut self,
        file: &str,
        section: &str,
        raw: Option<&Value>,
    ) -> IndexSet<String> {
        let mut out = IndexSet::new();
        let Some(list) = self.array_section(file, section, raw) else {
            return out;
        };
        for item in list {
            match item.as_str() {
                Some(s) => {
                    out.insert(s.to_owned());
                }
                None => self.note(file, format!("段 {section} 含非字符串项 {item}，已丢弃")),
            }
        }
        out
    }
}

/// JSON 值的形态名（留痕用）。
fn json_kind(v: &Value) -> &'static str {
    match v {
        Value::Null => "null",
        Value::Bool(_) => "布尔",
        Value::Number(_) => "数值",
        Value::String(_) => "字符串",
        Value::Array(_) => "数组",
        Value::Object(_) => "对象",
    }
}

/// 读规则文件失败的留痕文本：找不到写 `not found`（与不碰磁盘的文本路径同一措辞，留痕不随系统语言变），
/// 其它照操作系统的描述。
fn read_error_reason(err: &std::io::Error) -> String {
    if err.kind() == std::io::ErrorKind::NotFound {
        "not found".to_owned()
    } else {
        err.to_string()
    }
}

/// 核对日期的格式 `YYYY-MM-DD`（TS 的 `/^\d{4}-\d{2}-\d{2}$/`；手写，免得为一条常量正则拉运行期开销）。
pub(super) fn is_iso_date(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 10
        && b[4] == b'-'
        && b[7] == b'-'
        && b[..4].iter().all(u8::is_ascii_digit)
        && b[5..7].iter().all(u8::is_ascii_digit)
        && b[8..].iter().all(u8::is_ascii_digit)
}

/// 只留字符串键 → 非空字符串值的条目（载入的 JSON 是外部数据，不可信）。
#[cfg(test)]
#[must_use]
pub fn string_record(raw: Option<&Value>) -> IndexMap<String, String> {
    let mut out = IndexMap::new();
    let Some(Value::Object(map)) = raw else {
        return out;
    };
    for (k, v) in map {
        if let Some(s) = v.as_str().filter(|s| !s.is_empty()) {
            out.insert(k.clone(), s.to_owned());
        }
    }
    out
}

/// 只留字符串数组条目（数组内的非字符串项逐个丢弃）。
#[cfg(test)]
#[must_use]
pub fn string_list_record(raw: Option<&Value>) -> IndexMap<String, Vec<String>> {
    let mut out = IndexMap::new();
    let Some(Value::Object(map)) = raw else {
        return out;
    };
    for (k, v) in map {
        if let Some(list) = v.as_array() {
            out.insert(
                k.clone(),
                list.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect(),
            );
        }
    }
    out
}

/// 只留对象值条目（过滤器类表：结构由各消费方自行收窄）。
#[cfg(test)]
#[must_use]
pub fn object_record(raw: Option<&Value>) -> IndexMap<String, Map<String, Value>> {
    let mut out = IndexMap::new();
    let Some(Value::Object(map)) = raw else {
        return out;
    };
    for (k, v) in map {
        if let Value::Object(obj) = v {
            out.insert(k.clone(), obj.clone());
        }
    }
    out
}

/// 字符串数组 → 只读集合（保序）。
#[cfg(test)]
#[must_use]
pub fn string_set(raw: Option<&Value>) -> IndexSet<String> {
    let Some(Value::Array(list)) = raw else {
        return IndexSet::new();
    };
    list.iter()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect()
}

/// 一份规则文件（或其中一段）的登记头：数据来源 `src`、逐 id 核对日期 `verified`，以及所在文件头的
/// `gameBuild`（每张表记自己文件核对到的 build，不借第一份文件的）。只有规则表登记
/// （[`super::meta::rule_table`]，测试 / `test-support`）读它；装表时 `verified` 的格式留痕走
/// [`RuleLoader::verified_noted`]，不经这里。
#[cfg(any(test, feature = "test-support"))]
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TableSource {
    pub src: String,
    pub verified: String,
    pub game_build: String,
}

#[cfg(any(test, feature = "test-support"))]
impl TableSource {
    /// 读段头 `header` 的 `src` / `verified` 与文件 `file` 头的 `gameBuild`（文件级的表两者传同一个；缺省空串，
    /// `verified` 为空会让该段的表登记失败）。
    #[must_use]
    pub fn of(file: &Value, header: Option<&Value>) -> Self {
        let text = |doc: Option<&Value>, key: &str| {
            doc.and_then(|v| v.get(key))
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned()
        };
        Self {
            src: text(header, "src"),
            verified: text(header, "verified"),
            game_build: text(Some(file), "gameBuild"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        is_iso_date, object_record, string_list_record, string_record, string_set, RuleLoader,
        TableSource,
    };
    use serde_json::json;

    #[test]
    fn sanitizers_drop_wrong_shapes() {
        let raw = json!({ "a": "x", "b": 1, "c": "", "d": null });
        assert_eq!(string_record(Some(&raw)).keys().collect::<Vec<_>>(), ["a"]);

        let raw = json!({ "a": ["x", 1, "y"], "b": "nope" });
        let got = string_list_record(Some(&raw));
        assert_eq!(got.len(), 1);
        assert_eq!(got["a"], vec!["x", "y"]);

        let raw = json!({ "a": { "k": 1 }, "b": [1], "c": "s" });
        assert_eq!(object_record(Some(&raw)).keys().collect::<Vec<_>>(), ["a"]);

        assert_eq!(string_set(Some(&json!(["a", 1, "b"]))).len(), 2);
        assert!(string_set(Some(&json!({}))).is_empty());
        assert!(string_record(None).is_empty());
    }

    #[test]
    fn missing_file_degrades_to_empty_and_records_issue() {
        let mut loader = RuleLoader::new(vec![std::path::PathBuf::from("/nonexistent-hm-rules")]);
        assert!(loader.load_rule_file("secrets.json", "x/1").is_none());
        assert_eq!(loader.issues().len(), 1);
        assert_eq!(loader.issues()[0].file, "secrets.json");
        assert_eq!(loader.issues()[0].reason, "not found");
        assert_eq!(loader.rule_game_build(), "");
        assert_eq!(loader.issues()[0].to_string(), "secrets.json: not found");
    }

    /// 磁盘路径与文本路径同一份 `accept`：坏 JSON / 非对象 / schema 不符各留一条痕，文件头的 `gameBuild`
    /// 记下第一份非空的；读不到的目录换下一个。
    #[test]
    fn disk_and_text_paths_accept_files_the_same_way() {
        let dir = std::env::temp_dir().join(format!("hm-rules-data-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("建临时目录");
        let write =
            |name: &str, text: &str| std::fs::write(dir.join(name), text).expect("写临时文件");
        write("ok.json", r#"{"schema":"x/1","gameBuild":"7"}"#);
        write("bad.json", "{");
        write("array.json", "[]");
        write("schema.json", r#"{"schema":"y/1"}"#);
        let missing = std::path::PathBuf::from("/nonexistent-hm-rules");
        let mut disk = RuleLoader::new(vec![missing, dir.clone()]);
        let mut texts = indexmap::IndexMap::new();
        for name in ["ok.json", "bad.json", "array.json", "schema.json"] {
            texts.insert(
                name.to_owned(),
                std::fs::read_to_string(dir.join(name)).expect("读回临时文件"),
            );
        }
        let mut text = RuleLoader::from_texts(texts);
        for loader in [&mut disk, &mut text] {
            assert!(loader.load_rule_file("ok.json", "x/1").is_some());
            assert!(loader.load_rule_file("bad.json", "x/1").is_none());
            assert!(loader.load_rule_file("array.json", "x/1").is_none());
            assert!(loader.load_rule_file("schema.json", "x/1").is_none());
            assert!(loader.load_rule_file("none.json", "x/1").is_none());
        }
        let fallback = dir.join("fallback");
        std::fs::create_dir_all(&fallback).expect("建后续候选目录");
        for name in ["bad.json", "array.json", "schema.json"] {
            std::fs::write(fallback.join(name), r#"{"schema":"x/1","gameBuild":"9"}"#)
                .expect("写后续合法文件");
            let mut disk = RuleLoader::new(vec![dir.clone(), fallback.clone()]);
            assert!(disk.load_rule_file(name, "x/1").is_none());
            assert_eq!(disk.issues().len(), 1);
            assert_eq!(disk.rule_game_build(), "");
        }
        std::fs::remove_dir_all(&dir).ok();
        let reasons = |loader: &RuleLoader| -> Vec<String> {
            loader.issues().iter().map(ToString::to_string).collect()
        };
        assert_eq!(reasons(&disk), reasons(&text));
        let got = reasons(&disk);
        assert_eq!(got.len(), 4, "{got:?}");
        assert!(got[0].starts_with("bad.json: bad JSON ("), "{got:?}");
        assert_eq!(got[1], "array.json: not an object");
        assert_eq!(got[2], "schema.json: schema y/1 ≠ x/1");
        assert_eq!(got[3], "none.json: not found");
        assert_eq!(disk.rule_game_build(), "7");
        assert_eq!(text.rule_game_build(), "7");
    }

    /// `verified` 缺失 / 不是字符串 / 不是 `YYYY-MM-DD` 都留痕（段头带段名），合法的不留。
    #[test]
    fn verified_format_is_noted_at_load() {
        assert!(is_iso_date("2026-09-09"));
        assert!(!is_iso_date("2026-9-9"));
        assert!(!is_iso_date(""));
        let mut loader = RuleLoader::from_texts(indexmap::IndexMap::new());
        loader.verified_noted("a.json", None, Some(&json!({ "verified": "2026-11-08" })));
        assert!(loader.issues().is_empty());
        loader.verified_noted("a.json", None, Some(&json!({ "src": "t" })));
        loader.verified_noted("a.json", None, Some(&json!({ "verified": 20_261_108 })));
        loader.verified_noted("a.json", None, Some(&json!({ "verified": "2026-9-9" })));
        loader.verified_noted("b.json", Some("manual"), None);
        let got: Vec<String> = loader.issues().iter().map(ToString::to_string).collect();
        assert_eq!(
            got,
            [
                "a.json: verified 缺失（须为 YYYY-MM-DD）",
                "a.json: verified 缺失（须为 YYYY-MM-DD）",
                "a.json: verified 须为 YYYY-MM-DD，实为 \"2026-9-9\"",
                "b.json: manual.verified 缺失（须为 YYYY-MM-DD）",
            ]
        );
        let file = json!({ "gameBuild": "7", "src": "t", "verified": "2026-11-08" });
        assert_eq!(
            TableSource::of(&file, Some(&file)),
            TableSource {
                src: "t".to_owned(),
                verified: "2026-11-08".to_owned(),
                game_build: "7".to_owned(),
            }
        );
        assert_eq!(
            TableSource::of(&file, None),
            TableSource {
                game_build: "7".to_owned(),
                ..TableSource::default()
            },
            "段缺席：来源与日期空，build 仍取文件头"
        );
    }
}
