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
    /// 每份文件头自己的 `gameBuild`（文件名 → 值；空值不记）。IR-A2-08：`RuleTable.gameBuild`
    /// 取各自文件头，不再被第一份文件的值统一覆盖。
    file_builds: IndexMap<String, String>,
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
            file_builds: IndexMap::new(),
        }
    }

    /// 不碰磁盘：直接给出每份文件的文本（键是文件名）。缺的文件按 `ENOENT` 降级。
    #[must_use]
    pub fn from_texts(texts: IndexMap<String, String>) -> Self {
        Self {
            dirs: Vec::new(),
            texts,
            issues: Vec::new(),
            game_build: String::new(),
            file_builds: IndexMap::new(),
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

    /// 各份文件头自己的 `gameBuild`（文件名 → 值；读不到 / 空值的文件不在表里）。
    #[must_use]
    pub fn file_game_builds(&self) -> &IndexMap<String, String> {
        &self.file_builds
    }

    /// 记下一份已接受文件的头信息（首个非空 `gameBuild` 兼作全局值，TS `cachedGameBuild` 同语义）。
    fn remember_build(&mut self, file_name: &str, build: Option<String>) {
        let Some(build) = build.filter(|b| !b.is_empty()) else {
            return;
        };
        if self.game_build.is_empty() {
            self.game_build = build.clone();
        }
        self.file_builds.insert(file_name.to_owned(), build);
    }

    /// 追加一条留痕（供上层在条目级校验失败时使用）。
    pub fn note(&mut self, file: &str, reason: impl Into<String>) {
        self.issues.push(RuleDataIssue {
            file: file.to_owned(),
            reason: reason.into(),
        });
    }

    /// 读一份规则文件；失败返回 `None` 并记入 [`RuleLoader::issues`]。
    ///
    /// 与 TS 逐分支对应：读失败 → 换下一个目录；JSON 坏 / 非对象 / schema 不符 → 直接放弃。
    pub fn load_rule_file(&mut self, file_name: &str, schema: &str) -> Option<Value> {
        let mut last_error = String::from("not found");
        if !self.texts.is_empty() {
            let text = match self.texts.get(file_name) {
                Some(text) => text.clone(),
                None => {
                    self.note(file_name, "ENOENT");
                    return None;
                }
            };
            return self.accept(file_name, &text, schema);
        }
        for dir in &self.dirs {
            let file = dir.join(file_name);
            let text = match std::fs::read_to_string(&file) {
                Ok(text) => text,
                Err(err) => {
                    last_error = io_code(&err);
                    continue;
                }
            };
            let parsed: Value = match serde_json::from_str(&text) {
                Ok(v) => v,
                Err(err) => {
                    last_error = format!("bad JSON ({err})");
                    break;
                }
            };
            if !parsed.is_object() {
                last_error = String::from("not an object");
                break;
            }
            let meta = meta_of(&parsed);
            if meta.schema.as_deref() != Some(schema) {
                last_error = format!(
                    "schema {} ≠ {schema}",
                    meta.schema.as_deref().unwrap_or("undefined")
                );
                break;
            }
            // 循环还借着 `self.dirs`：这里只能按字段写（`remember_build` 要整个 `&mut self`）
            if let Some(build) = meta.game_build.filter(|b| !b.is_empty()) {
                if self.game_build.is_empty() {
                    self.game_build = build.clone();
                }
                self.file_builds.insert(file_name.to_owned(), build);
            }
            return Some(parsed);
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
        self.remember_build(file_name, meta.game_build);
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

/// Node 的 `err.code` 口径（TS 里 `issues` 记的就是它）。
///
/// 按 `ErrorKind` 而不是 `raw_os_error` 判：原先的 2 / 13 / 21 是 Unix errno，Windows 上目录不存在是
/// os error 3（ERROR_PATH_NOT_FOUND），13 是 ERROR_INVALID_DATA，留痕会变成本地化的系统报错原文。
fn io_code(err: &std::io::Error) -> String {
    use std::io::ErrorKind;
    match err.kind() {
        ErrorKind::NotFound => "ENOENT".to_owned(),
        ErrorKind::PermissionDenied => "EACCES".to_owned(),
        ErrorKind::IsADirectory => "EISDIR".to_owned(),
        _ => err.to_string(),
    }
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

/// 从一份规则文件里取 `src` / `verified` 两个登记字段（缺省由调用方兜底）。
#[must_use]
pub fn src_and_verified(section: Option<&Value>) -> (Option<String>, Option<String>) {
    let src = section
        .and_then(|v| v.get("src"))
        .and_then(Value::as_str)
        .map(str::to_owned);
    let verified = section
        .and_then(|v| v.get("verified"))
        .and_then(Value::as_str)
        .map(str::to_owned);
    (src, verified)
}

#[cfg(test)]
mod tests {
    use super::{object_record, string_list_record, string_record, string_set, RuleLoader};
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
        assert_eq!(loader.issues()[0].reason, "ENOENT");
        assert_eq!(loader.rule_game_build(), "");
        assert_eq!(loader.issues()[0].to_string(), "secrets.json: ENOENT");
    }
}
