//! Firestone 解包快照。
//!
//! `RELATED_CARDS` / `DARK_GIFTS` / 具名分组 / 公开端点的结构校验、择优加载与查询。
//!
//! # 磁盘格式
//!
//! `<userData>/cards/firestone-pack.json` 与随包 `data/firestone-pack.json`：
//! `{ version, extractedAt, related: {cardId: cardId[]}, groups: {NAME: cardId[]}, endpoints?: {...} }`。
//!
use super::strip_set_prefix;
use indexmap::{IndexMap, IndexSet};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::{SystemTime, UNIX_EPOCH};

/// Firestone 扩展 id（Overwolf）。
pub const FIRESTONE_EXT_ID: &str = "lnknbakkpommmjjdnelmfbjjdbocfpnpbkijjnob";

const MAX_RELATED_SOURCES: usize = 20_000;
const MAX_RELATED_PER_SOURCE: usize = 200;
const MAX_GROUPS: usize = 400;
const MAX_GROUP_CARDS: usize = 400;

/// 本机 Firestone 扩展的一份可解包安装。
#[derive(Debug, Clone)]
pub struct FirestoneInstall {
    pub version: String,
    pub dir: PathBuf,
    pub related_js: PathBuf,
    pub main_js: Option<PathBuf>,
    related_src: Option<String>,
}

impl PartialEq for FirestoneInstall {
    fn eq(&self, other: &Self) -> bool {
        self.version == other.version
            && self.dir == other.dir
            && self.related_js == other.related_js
            && self.main_js == other.main_js
    }
}

impl Eq for FirestoneInstall {}

/// 安装发现 / chunk 读取失败，或关联表的形状认不出。错误文本会直接进启动日志，必须带已检查的路径或表名。
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FirestoneExtractError {
    #[error("Firestone install discovery failed: {0}")]
    Discovery(String),
    #[error("Firestone source read failed: {0}")]
    Read(String),
    #[error("Firestone related cards shape not recognized: {0}")]
    Shape(String),
}

/// 解包快照里记录的公开端点绝对 URL（含 `%modeFilter%` 之类的占位符）。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FirestonePackEndpoints {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub discovery_pool: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub arena_cards: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub arena_draft: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub arena_classes: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub arena_legendary_buckets: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bg_hero: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub patches: Option<String>,
}

/// 解包快照。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FirestonePack {
    pub version: String,
    pub extracted_at: f64,
    /// 源卡 → 可能牌 / 衍生物。
    pub related: IndexMap<String, Vec<String>>,
    /// 具名分组（`DARK_GIFTS` / `CONCOCTIONS` …）。
    pub groups: IndexMap<String, Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub endpoints: Option<FirestonePackEndpoints>,
}

impl Default for FirestonePack {
    fn default() -> Self {
        empty_firestone_pack()
    }
}

/// 空包。版本 `"0"` 是「没有解包」的哨兵。
#[must_use]
pub fn empty_firestone_pack() -> FirestonePack {
    FirestonePack {
        version: "0".into(),
        extracted_at: 0.0,
        related: IndexMap::new(),
        groups: IndexMap::new(),
        endpoints: None,
    }
}

/// `^[A-Za-z][A-Za-z0-9_]{1,80}$`
fn is_card_id(value: &str) -> bool {
    let len = value.chars().count();
    if !(2..=81).contains(&len) {
        return false;
    }
    let mut chars = value.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// `^[A-Z][A-Z0-9_]{0,80}$`
fn is_group_name(value: &str) -> bool {
    let len = value.chars().count();
    if !(1..=81).contains(&len) {
        return false;
    }
    let mut chars = value.chars();
    chars.next().is_some_and(|c| c.is_ascii_uppercase())
        && chars.all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
}

fn is_string_list(v: &Value, max: usize) -> bool {
    v.as_array()
        .is_some_and(|a| a.len() <= max && a.iter().all(|x| x.as_str().is_some_and(is_card_id)))
}

/// 解包快照结构校验。
#[must_use]
pub fn is_valid_firestone_pack(v: &Value) -> bool {
    let Some(o) = v.as_object() else {
        return false;
    };
    let version_ok = o
        .get("version")
        .and_then(Value::as_str)
        .is_some_and(|s| !s.is_empty() && s.len() <= 32);
    let extracted_ok = o
        .get("extractedAt")
        .and_then(Value::as_f64)
        .is_some_and(|n| n.is_finite() && n >= 0.0);
    if !(version_ok && extracted_ok) {
        return false;
    }
    let Some(related) = o.get("related").and_then(Value::as_object) else {
        return false;
    };
    if related.len() > MAX_RELATED_SOURCES {
        return false;
    }
    for (key, value) in related {
        if !is_card_id(key) || !is_string_list(value, MAX_RELATED_PER_SOURCE) {
            return false;
        }
    }
    let Some(groups) = o.get("groups").and_then(Value::as_object) else {
        return false;
    };
    if groups.len() > MAX_GROUPS {
        return false;
    }
    for (key, value) in groups {
        if !is_group_name(key) || !is_string_list(value, MAX_GROUP_CARDS) {
            return false;
        }
    }
    match o.get("endpoints") {
        None | Some(Value::Null) => true,
        Some(ep) => ep.as_object().is_some_and(|ep| {
            ep.values().all(|val| {
                val.is_null()
                    || val.as_str().is_some_and(|s| {
                        !s.is_empty() && s.len() <= 2048 && s.starts_with("https://")
                    })
            })
        }),
    }
}

/// 版本串比较：逐段数值比较，缺段当 0。
#[must_use]
pub fn compare_firestone_version(a: &str, b: &str) -> std::cmp::Ordering {
    let parse = |s: &str| -> Vec<i64> {
        s.split('.')
            .map(|seg| leading_int(seg).unwrap_or(0))
            .collect()
    };
    let (av, bv) = (parse(a), parse(b));
    let n = av.len().max(bv.len());
    for i in 0..n {
        let d = av.get(i).copied().unwrap_or(0) - bv.get(i).copied().unwrap_or(0);
        if d != 0 {
            return d.cmp(&0);
        }
    }
    std::cmp::Ordering::Equal
}

/// `Number.parseInt(s, 10)` 的等价：吃掉前导数字，其余忽略；无数字返回 `None`。
fn leading_int(s: &str) -> Option<i64> {
    let trimmed = s.trim_start();
    let digits: String = trimmed
        .strip_prefix('-')
        .map_or_else(|| trimmed.to_string(), |rest| format!("-{rest}"))
        .chars()
        .enumerate()
        .take_while(|(i, c)| c.is_ascii_digit() || (*i == 0 && *c == '-'))
        .map(|(_, c)| c)
        .collect();
    digits.parse().ok()
}

/// Windows 的已知 Firestone 扩展根目录候选。
#[must_use]
pub fn windows_firestone_extension_roots(local_app_data: Option<&Path>) -> Vec<PathBuf> {
    local_app_data
        .map(|root| {
            vec![root
                .join("Overwolf")
                .join("Extensions")
                .join(FIRESTONE_EXT_ID)]
        })
        .unwrap_or_default()
}

fn is_numeric_version_dir(name: &str) -> bool {
    !name.is_empty()
        && name
            .split('.')
            .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
}

/// Webpack 使用数字分块，新版打包产物将纯关联牌表放在 worker 分片中。
fn install_scripts(
    files_dir: &Path,
) -> Result<(PathBuf, Option<PathBuf>, String), FirestoneExtractError> {
    let read_error = |path: &Path, err: std::io::Error| {
        FirestoneExtractError::Read(format!("{}: {err}", path.display()))
    };
    let mut main_scripts = Vec::new();
    let mut chunks = Vec::new();
    for entry in std::fs::read_dir(files_dir).map_err(|e| read_error(files_dir, e))? {
        let entry = match entry {
            Ok(entry) => entry,
            Err(err) => {
                tracing::warn!(
                    "[firestone] skip unreadable dir entry in {}: {err}",
                    files_dir.display()
                );
                continue;
            }
        };
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if !name.ends_with(".js") {
            continue;
        }
        let main = name.starts_with("main.") || name.starts_with("main-");
        let chunk = name.starts_with("worker-")
            || name
                .split_once('.')
                .is_some_and(|(n, _)| n.parse::<u32>().is_ok());
        if !(main || chunk) {
            continue;
        }
        let path = entry.path();
        let meta = match entry.metadata() {
            Ok(meta) => meta,
            Err(err) => {
                tracing::warn!(
                    "[firestone] skip unreadable metadata {}: {err}",
                    path.display()
                );
                continue;
            }
        };
        if !meta.is_file() {
            continue;
        }
        if main {
            main_scripts.push((meta.modified().unwrap_or(UNIX_EPOCH), path));
        } else {
            chunks.push((meta.len(), path));
        }
    }
    main_scripts.sort();
    let main_js = main_scripts.pop().map(|(_, path)| path);
    // 优先选取独立的精简原表，避开在 worker/main 中被降级为 `__spreadProps` 调用的变体；哈希与分块号随版本变化。
    chunks.sort();
    for path in chunks.iter().map(|(_, path)| path).chain(main_js.iter()) {
        let src = match std::fs::read_to_string(path) {
            Ok(src) => src,
            Err(err) => {
                tracing::warn!(
                    "[firestone] skip unreadable script {}: {err}",
                    path.display()
                );
                continue;
            }
        };
        if declaration_open(&src, "RELATED_CARDS_DATA", '{').is_some() {
            return Ok((path.clone(), main_js, src));
        }
    }
    Err(FirestoneExtractError::Discovery(format!(
        "{}: no script contains the related-card table",
        files_dir.display()
    )))
}

/// 在给定扩展根目录中发现最新可解包安装。
pub fn discover_firestone_in_roots(
    roots: &[PathBuf],
) -> Result<FirestoneInstall, FirestoneExtractError> {
    if roots.is_empty() {
        return Err(FirestoneExtractError::Discovery(
            "no candidate roots (LOCALAPPDATA is unavailable)".to_string(),
        ));
    }
    let mut installs = Vec::new();
    let mut diagnostics = Vec::new();
    for root in roots {
        if !root.is_dir() {
            diagnostics.push(format!("{}: directory not found", root.display()));
            continue;
        }
        let entries = match std::fs::read_dir(root) {
            Ok(entries) => entries,
            Err(e) => {
                diagnostics.push(format!("{}: cannot enumerate: {e}", root.display()));
                continue;
            }
        };
        let mut versions: Vec<String> = Vec::new();
        for entry in entries {
            let Ok(entry) = entry else {
                continue;
            };
            let name = entry.file_name().to_string_lossy().to_string();
            if is_numeric_version_dir(&name) && entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                versions.push(name);
            }
        }
        versions.sort_by(|a, b| compare_firestone_version(a, b));
        let Some(version) = versions.pop() else {
            diagnostics.push(format!(
                "{}: no numeric version directories",
                root.display()
            ));
            continue;
        };
        let dir = root.join(&version);
        let files_dir = dir.join("Files");
        let (related_js, main_js, related_src) = match install_scripts(&files_dir) {
            Ok(scripts) => scripts,
            Err(e) => {
                diagnostics.push(e.to_string());
                continue;
            }
        };
        installs.push(FirestoneInstall {
            version,
            dir,
            related_js,
            main_js,
            related_src: Some(related_src),
        });
    }
    installs.sort_by(|a, b| compare_firestone_version(&a.version, &b.version));
    installs.pop().ok_or_else(|| {
        FirestoneExtractError::Discovery(format!(
            "searched [{}]; {}",
            roots
                .iter()
                .map(|p| p.display().to_string())
                .collect::<Vec<_>>()
                .join(", "),
            diagnostics.join("; ")
        ))
    })
}

/// 当前 Windows 用户的 Firestone 安装。非 Windows 明确返回“不支持”。
pub fn find_local_firestone() -> Result<FirestoneInstall, FirestoneExtractError> {
    #[cfg(windows)]
    {
        let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
        discover_firestone_in_roots(&windows_firestone_extension_roots(local.as_deref()))
    }
    #[cfg(not(windows))]
    {
        Err(FirestoneExtractError::Discovery(
            "local Firestone discovery is only supported on Windows".to_string(),
        ))
    }
}

/// 从一组候选文件里挑最优解包快照。
///
/// 择优口径：版本高者胜；同版本取 `extractedAt` 更晚者。全部不可用时返回空包。
#[must_use]
pub fn pick_best_firestone_pack(candidates: &[Value]) -> FirestonePack {
    let mut best: Option<FirestonePack> = None;
    for parsed in candidates {
        if !is_valid_firestone_pack(parsed) {
            continue;
        }
        let Ok(pack) = serde_json::from_value::<FirestonePack>(parsed.clone()) else {
            continue;
        };
        if pack.related.is_empty() && pack.groups.is_empty() {
            continue;
        }
        let better = match &best {
            None => true,
            Some(cur) => {
                compare_firestone_version(&pack.version, &cur.version).is_gt()
                    || (pack.version == cur.version && pack.extracted_at > cur.extracted_at)
            }
        };
        if better {
            best = Some(pack);
        }
    }
    best.unwrap_or_else(empty_firestone_pack)
}

/// 牌池是否「看起来是黑暗馈赠」：命中数 ≥ min(3, 池大小)，1–2 张的小池要全中。
#[must_use]
pub fn dark_gift_pool_hit(ids: &[&str], is_gift: impl Fn(&str) -> bool) -> bool {
    if ids.is_empty() {
        return false;
    }
    let hits = ids.iter().filter(|id| is_gift(id)).count();
    hits >= 3.min(ids.len())
}

/// 候选牌与已选牌之间有没有 Firestone related 协同（双向查）。
#[must_use]
pub fn related_synergy_hit<'a, F>(card_id: &str, picked_card_ids: &[String], related_of: F) -> bool
where
    F: Fn(&str) -> Option<&'a [String]>,
{
    if picked_card_ids.is_empty() {
        return false;
    }
    let want = strip_set_prefix(card_id);
    let card_rel: IndexSet<&str> = related_of(card_id)
        .unwrap_or(&[])
        .iter()
        .map(|id| strip_set_prefix(id))
        .collect();
    for picked in picked_card_ids {
        let p = strip_set_prefix(picked);
        if card_rel.contains(p) {
            return true;
        }
        if related_of(picked)
            .unwrap_or(&[])
            .iter()
            .any(|id| strip_set_prefix(id) == want)
        {
            return true;
        }
    }
    false
}

/* ───────── 具名池判定（CardsDb::special_pool_key 依赖） ───────── */

/// 池内每一张都在组里才算（单源在 `hm_core::rules::hand_pools`）。
pub use hm_core::rules::hand_pools::{pool_matches_group, SPECIAL_HAND_POOLS};

/// 这组牌属于哪个具名池；按白名单顺序取第一个全中的。
#[must_use]
pub fn special_pool_key_of(ids: &[&str], groups: &IndexMap<String, Vec<String>>) -> Option<String> {
    if ids.is_empty() || groups.is_empty() {
        return None;
    }
    for name in SPECIAL_HAND_POOLS {
        let name = name.as_str();
        let Some(list) = groups.get(name) else {
            continue;
        };
        if pool_matches_group(ids, &hm_core::card_id::group_id_set(list)) {
            return Some(name.to_string());
        }
    }
    None
}

/* ───────── chunk 文本解析（安装目录定位之外，与平台无关） ───────── */

/// `CardIds["名字"] = "卡 id"` 表（解包 JS chunk 用）。
#[must_use]
pub fn parse_card_ids(src: &str) -> IndexMap<String, String> {
    let mut out = IndexMap::new();
    static RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"\bCardIds[0-9]*\["([^"]+)"\]\s*=\s*"([^"]+)""#).expect("常量正则必然可编译")
    });
    for caps in RE.captures_iter(src) {
        let (Some(name), Some(id)) = (caps.get(1), caps.get(2)) else {
            continue;
        };
        if !is_card_id(id.as_str()) {
            continue;
        }
        out.insert(unescape_js(name.as_str()), id.as_str().to_string());
    }
    out
}

/// esbuild 在字符串中将重音枚举名写为 `\xHH`，在标识符中写为 `\uHHHH`。
fn unescape_js(name: &str) -> String {
    static ESCAPE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"\\(?:u([0-9A-Fa-f]{4})|x([0-9A-Fa-f]{2}))").expect("constant regex")
    });
    ESCAPE
        .replace_all(name, |caps: &regex::Captures<'_>| {
            let hex = caps.get(1).or_else(|| caps.get(2)).expect("one capture");
            u32::from_str_radix(hex.as_str(), 16)
                .ok()
                .and_then(char::from_u32)
                .map_or_else(|| caps[0].to_owned(), |c| c.to_string())
        })
        .into_owned()
}

/// 生成表中的卡牌既可以是字面量卡号，也可以是枚举成员。
fn card_reference<'a>(token: &'a str, card_ids: &'a IndexMap<String, String>) -> Option<&'a str> {
    let token = token.trim();
    if let Some(id) = token
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .or_else(|| token.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')))
    {
        return is_card_id(id).then_some(id);
    }
    let after = token
        .strip_prefix("CardIds")
        .or_else(|| token.split_once(".CardIds").map(|(_, rest)| rest))?;
    let name = after
        .trim_start_matches(|c: char| c.is_ascii_digit())
        .strip_prefix('.')?;
    if name.contains('\\') {
        card_ids.get(&unescape_js(name)).map(String::as_str)
    } else {
        card_ids.get(name).map(String::as_str)
    }
}

/// 单张牌的具名常量（`const IMP_FORMANT = card_ids_1.CardIds.ImpFormantToken_CAP_400t2t;`）：相关牌表会写成
/// `[IMP_FORMANT]`，按一张牌的组解析。
fn parse_scalar_card_ids(
    src: &str,
    card_ids: &IndexMap<String, String>,
) -> IndexMap<String, Vec<String>> {
    static RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r#"(?:const\s+|var\s+|let\s+|exports\.)([A-Z][A-Z0-9_]*)\s*=\s*((?:[\w$]+\.)?CardIds[0-9]*\.[\p{L}\p{N}_\\]+|"[A-Za-z][A-Za-z0-9_]+"|'[A-Za-z][A-Za-z0-9_]+')\s*;"#,
        )
        .expect("constant regex")
    });
    RE.captures_iter(src)
        .filter_map(|caps| {
            let id = card_reference(caps.get(2)?.as_str(), card_ids)?;
            Some((caps[1].to_string(), vec![id.to_owned()]))
        })
        .collect()
}

/// 从 `open_idx` 起找配对的闭括号（跳过字符串字面量）；找不到返回 `None`。
#[must_use]
pub fn matching_bracket(
    src: &str,
    open_idx: usize,
    open_ch: char,
    close_ch: char,
) -> Option<usize> {
    let bytes = src.as_bytes();
    let open = open_ch as u8;
    let close = close_ch as u8;
    let mut depth = 0i32;
    let mut i = open_idx;
    while i < bytes.len() {
        let ch = bytes[i];
        if ch == open {
            depth += 1;
        } else if ch == close {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        } else if matches!(ch, b'"' | b'\'' | b'`') {
            let quote = ch;
            i += 1;
            while i < bytes.len() && bytes[i] != quote {
                if bytes[i] == b'\\' {
                    i += 1;
                }
                i += 1;
            }
        }
        i += 1;
    }
    None
}

/// 按逗号拆开 JS 列表体（跳过字符串、注释与嵌套括号内的逗号）。
fn split_js_list_items(body: &str) -> Vec<&str> {
    let bytes = body.as_bytes();
    let mut out = Vec::new();
    let mut start = 0usize;
    let mut depth = 0i32;
    let mut i = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'"' | b'\'' | b'`' => {
                let quote = bytes[i];
                i += 1;
                while i < bytes.len() && bytes[i] != quote {
                    if bytes[i] == b'\\' {
                        i += 1;
                    }
                    i += 1;
                }
            }
            b'/' if bytes.get(i + 1) == Some(&b'/') => {
                i += 2;
                while i < bytes.len() && bytes[i] != b'\n' {
                    i += 1;
                }
            }
            b'/' if bytes.get(i + 1) == Some(&b'*') => {
                i += 2;
                while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                    i += 1;
                }
                i += 1;
            }
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth = depth.saturating_sub(1),
            b',' if depth == 0 => {
                out.push(body[start..i].trim());
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    if start <= body.len() {
        out.push(body[start..].trim());
    }
    out
}

fn strip_js_comments(src: &str) -> String {
    let bytes = src.as_bytes();
    let mut out = String::with_capacity(src.len());
    let mut i = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'"' | b'\'' | b'`' => {
                let start = i;
                let quote = bytes[i];
                i += 1;
                while i < bytes.len() && bytes[i] != quote {
                    if bytes[i] == b'\\' {
                        i += 1;
                    }
                    i += 1;
                }
                let end = (i + 1).min(bytes.len());
                out.push_str(&src[start..end]);
                i = end;
            }
            b'/' if bytes.get(i + 1) == Some(&b'/') => {
                i += 2;
                while i < bytes.len() && bytes[i] != b'\n' {
                    i += 1;
                }
            }
            b'/' if bytes.get(i + 1) == Some(&b'*') => {
                i += 2;
                while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                    i += 1;
                }
                i = (i + 2).min(bytes.len());
            }
            _ => {
                let ch = src[i..].chars().next().expect("valid utf-8 boundary");
                out.push(ch);
                i += ch.len_utf8();
            }
        }
    }
    out
}

fn parse_list_body(
    body: &str,
    card_ids: &IndexMap<String, String>,
    named: &IndexMap<String, Vec<String>>,
) -> Option<Vec<String>> {
    static FN_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\bfunction\b|=>").expect("constant regex"));
    let clean = strip_js_comments(body);
    if FN_RE.is_match(&clean) {
        return None;
    }
    let mut ids = IndexSet::new();
    for raw_token in split_js_list_items(&clean) {
        if raw_token.is_empty() {
            continue;
        }
        // `BUDDIES_TRIBE_REQUIREMENTS` 保存 `{ buddy: card, tribe: race }` 结构记录。
        let field = raw_token.trim_start_matches('{').trim_start();
        let token = field
            .strip_prefix("buddy:")
            .map_or(raw_token, |rest| rest.trim().trim_end_matches('}').trim());
        if let Some(id) = card_reference(token, card_ids) {
            ids.insert(id.to_owned());
        } else {
            let reference = token.strip_prefix("...").unwrap_or(token);
            let name = reference.rsplit('.').next().unwrap_or(reference);
            if is_group_name(name) {
                if let Some(group) = named.get(name) {
                    ids.extend(group.iter().cloned());
                }
            }
        }
    }
    Some(ids.into_iter().collect())
}

fn collect_named_list_bodies(src: &str) -> IndexMap<String, String> {
    static RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?:const\s+|var\s+|let\s+|exports\.)([A-Z][A-Z0-9_]*)\s*=\s*\[")
            .expect("constant regex")
    });
    let mut out = IndexMap::new();
    for caps in RE.captures_iter(src) {
        let (Some(name), Some(full)) = (caps.get(1), caps.get(0)) else {
            continue;
        };
        let open = full.end() - 1;
        if let Some(close) = matching_bracket(src, open, '[', ']') {
            out.insert(name.as_str().to_string(), src[open + 1..close].to_string());
        }
    }
    out
}

fn parse_named_card_lists(
    src: &str,
    card_ids: &IndexMap<String, String>,
) -> IndexMap<String, Vec<String>> {
    let raw = collect_named_list_bodies(src);
    let mut named: IndexMap<String, Vec<String>> = IndexMap::new();
    for _ in 0..8 {
        let mut progress = false;
        for (name, body) in &raw {
            let Some(mut resolved) = parse_list_body(body, card_ids, &named) else {
                continue;
            };
            resolved.truncate(MAX_GROUP_CARDS);
            if named
                .get(name)
                .is_none_or(|prev| prev.len() < resolved.len())
            {
                named.insert(name.clone(), resolved);
                progress = true;
            }
        }
        if !progress {
            break;
        }
    }
    // worker 分片还包含无关库的数组（如 XML 事件名）；存在卡牌枚举时以枚举作为卡号合法性的唯一权威。
    let known_ids: IndexSet<_> = card_ids.values().collect();
    named.retain(|_, ids| {
        if !known_ids.is_empty() {
            ids.retain(|id| known_ids.contains(id));
        }
        !ids.is_empty()
    });
    named
}

/// 定位赋值的字面量，不求值扩展表达式。
fn declaration_open(src: &str, name: &str, bracket: char) -> Option<usize> {
    let bytes = src.as_bytes();
    for prefix in ["exports.", "var ", "const ", "let "] {
        let mut offset = 0usize;
        let head = format!("{prefix}{name}");
        while let Some(rel) = src[offset..].find(&head) {
            let mut i = offset + rel + head.len();
            while bytes.get(i).is_some_and(u8::is_ascii_whitespace) {
                i += 1;
            }
            if bytes.get(i) == Some(&b'=') {
                i += 1;
                while bytes.get(i).is_some_and(u8::is_ascii_whitespace) {
                    i += 1;
                }
                if bytes.get(i) == Some(&(bracket as u8)) {
                    return Some(i);
                }
            }
            offset += rel + head.len();
        }
    }
    None
}

fn object_body<'a>(src: &'a str, export_name: &str) -> Option<&'a str> {
    let open = declaration_open(src, export_name, '{')?;
    let close = matching_bracket(src, open, '{', '}')?;
    Some(&src[open + 1..close])
}

/// 对象体里对象层（不在任何括号里）的展开名：`...exports.X` / `...mod_1.X` 取 `X`。
/// 值侧数组里的展开（`[...exports.CREWMATES]`）是具名清单，在括号里，不算。
fn object_spreads(body: &str) -> Vec<String> {
    static NAME_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^\.\.\.\s*(?:[\w$]+\.)*([\w$]+)").expect("constant regex"));
    let bytes = body.as_bytes();
    let mut depth = 0usize;
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'{' | b'[' | b'(' => depth += 1,
            b'}' | b']' | b')' => depth = depth.saturating_sub(1),
            b'"' | b'\'' | b'`' => {
                let quote = bytes[i];
                i += 1;
                while i < bytes.len() && bytes[i] != quote {
                    if bytes[i] == b'\\' {
                        i += 1;
                    }
                    i += 1;
                }
            }
            b'.' if depth == 0 => {
                if let Some(caps) = NAME_RE.captures(&body[i..]) {
                    out.push(caps[1].to_string());
                    i += caps[0].len();
                    continue;
                }
            }
            _ => {}
        }
        i += 1;
    }
    out
}

/// `RELATED_CARDS_DATA` 与它对象层展开进来的各张分表（分表里再展开的也跟进去），按 JS 展开顺序排：
/// 先各分表、后本表自己的键。展开名在 chunk 里找不到 `exports.<名字> = {` 的定义就报错——
/// Firestone 新增分表时宁可提取失败，也不静默少一张表。
fn related_table_bodies(src: &str) -> Result<Vec<&str>, FirestoneExtractError> {
    fn walk<'a>(
        src: &'a str,
        name: &str,
        path: &mut Vec<String>,
        out: &mut Vec<&'a str>,
    ) -> Result<(), FirestoneExtractError> {
        if path.iter().any(|n| n == name) {
            return Err(FirestoneExtractError::Shape(format!(
                "related table `{name}` spreads into itself"
            )));
        }
        let body = object_body(src, name).ok_or_else(|| {
            FirestoneExtractError::Shape(format!(
                "related table `{name}` is not defined as `exports.{name} = {{` in the chunk"
            ))
        })?;
        path.push(name.to_string());
        for spread in object_spreads(body) {
            walk(src, &spread, path, out)?;
        }
        path.pop();
        out.push(body);
        Ok(())
    }
    let mut out = Vec::new();
    walk(src, "RELATED_CARDS_DATA", &mut Vec::new(), &mut out)?;
    Ok(out)
}

/// Resolve the bundle expression without running code from the installed extension.
fn filtered_fable_packages(
    src: &str,
    expression: &str,
    card_ids: &IndexMap<String, String>,
) -> Option<Vec<String>> {
    let (predicate, suffix) = expression
        .strip_prefix("FABLE_PACKAGES.filter(")?
        .split_once(").flat()")?;
    if !matches!(suffix.trim_start().chars().next(), None | Some(',')) {
        return None;
    }
    static BINDING: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?:const|var)\s+FABLE_PACKAGES\s*=\s*(\w+\.)?fablePackages;")
            .expect("constant regex")
    });
    let binding = BINDING.captures(src)?;
    let module = binding.get(1).map_or("", |m| m.as_str());
    let (param, clauses) = predicate.split_once("=>")?;
    let param = param.trim();
    let param = param
        .strip_prefix('(')
        .and_then(|s| s.strip_suffix(')'))
        .unwrap_or(param)
        .trim();
    if param.is_empty()
        || !param
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_')
    {
        return None;
    }
    let mut excluded = IndexSet::new();
    for clause in clauses.split("&&") {
        let (left, right) = clause.split_once("!==")?;
        if left.trim() != param {
            return None;
        }
        excluded.insert(right.trim().strip_prefix(module)?);
    }
    let exported_array = |name: &str| {
        let open = declaration_open(src, name, '[')?;
        let close = matching_bracket(src, open, '[', ']')?;
        Some(&src[open + 1..close])
    };
    let mut rest = exported_array("fablePackages")?.trim();
    let mut ids = Vec::new();
    while !rest.is_empty() {
        let (bundle, tail) = if rest.starts_with('[') {
            let end = matching_bracket(rest, 0, '[', ']')?;
            (Some(&rest[1..end]), &rest[end + 1..])
        } else {
            let end = rest.find(',').unwrap_or(rest.len());
            let name = rest[..end].trim();
            let name = name.strip_prefix("exports.").unwrap_or(name);
            let bundle = if excluded.shift_remove(name) {
                None
            } else {
                Some(exported_array(name)?)
            };
            (bundle, &rest[end..])
        };
        if let Some(bundle) = bundle {
            for member in bundle
                .split(',')
                .map(str::trim)
                .filter(|member| !member.is_empty())
            {
                ids.push(card_reference(member, card_ids)?.to_owned());
            }
        }
        rest = match tail.trim() {
            "" => break,
            more => more.strip_prefix(',')?.trim_start(),
        };
    }
    excluded.is_empty().then_some(ids)
}

fn parse_related_object(
    src: &str,
    body: &str,
    card_ids: &IndexMap<String, String>,
    named: &IndexMap<String, Vec<String>>,
) -> Result<IndexMap<String, Vec<String>>, FirestoneExtractError> {
    static KEY_RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r#"\[((?:[\w$]+\.)?CardIds[0-9]*\.[\p{L}\p{N}_\\]+|"[A-Za-z][A-Za-z0-9_]+"|'[A-Za-z][A-Za-z0-9_]+')\]\s*:"#,
        )
        .expect("constant regex")
    });
    static IDENT_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^([A-Z][A-Z0-9_]*)").expect("constant regex"));
    let (key_re, ident_re) = (&*KEY_RE, &*IDENT_RE);
    let mut out: IndexMap<String, Vec<String>> = IndexMap::new();
    for caps in key_re.captures_iter(body) {
        let (Some(key), Some(full)) = (caps.get(1), caps.get(0)) else {
            continue;
        };
        let Some(source_id) = card_reference(key.as_str(), card_ids) else {
            continue;
        };
        let mut i = full.end();
        while body.as_bytes().get(i).is_some_and(u8::is_ascii_whitespace) {
            i += 1;
        }
        let ids = match body.as_bytes().get(i) {
            Some(b'[') => {
                let Some(end) = matching_bracket(body, i, '[', ']') else {
                    continue;
                };
                parse_list_body(&body[i + 1..end], card_ids, named)
            }
            _ if body[i..].starts_with("FABLE_PACKAGES.filter(") => Some(
                filtered_fable_packages(src, &body[i..], card_ids).ok_or_else(|| {
                    FirestoneExtractError::Shape(format!(
                        "unresolved Fabled bundles for {source_id}"
                    ))
                })?,
            ),
            _ => ident_re
                .captures(&body[i..])
                .and_then(|c| c.get(1))
                .and_then(|m| named.get(m.as_str()).cloned()),
        };
        let Some(ids) = ids else { continue };
        let merged = out.entry(source_id.to_owned()).or_default();
        let mut seen: IndexSet<String> = merged.iter().cloned().collect();
        for id in ids {
            if id != source_id && seen.insert(id.clone()) {
                merged.push(id);
                if merged.len() >= MAX_RELATED_PER_SOURCE {
                    break;
                }
            }
        }
        if out.len() >= MAX_RELATED_SOURCES {
            break;
        }
    }
    out.retain(|_, ids| !ids.is_empty());
    Ok(out)
}

fn merge_related(
    maps: impl IntoIterator<Item = IndexMap<String, Vec<String>>>,
) -> IndexMap<String, Vec<String>> {
    let mut out: IndexMap<String, Vec<String>> = IndexMap::new();
    for map in maps {
        for (source, ids) in map {
            let merged = out.entry(source.clone()).or_default();
            let mut seen: IndexSet<String> = merged.iter().cloned().collect();
            for id in ids {
                if id != source && seen.insert(id.clone()) {
                    merged.push(id);
                    if merged.len() >= MAX_RELATED_PER_SOURCE {
                        break;
                    }
                }
            }
        }
    }
    out.retain(|_, ids| !ids.is_empty());
    out
}

/// 解包主 chunk 里七个云端点的 URL 形状（按 [`FirestonePackEndpoints`] 字段序）。
static ENDPOINT_RES: LazyLock<[Regex; 7]> = LazyLock::new(|| {
    let literal = r"https://static\.zerotoheroes\.com";
    let template = r"(?:https://static\.zerotoheroes\.com|\$\{ZEROTOHEROES\})";
    [
        (template, r##"/api/arena/stats/discover/[^\s'"`]+"##),
        (literal, r##"/api/arena/stats/cards/[^\s'"`]+"##),
        // 选牌统计要保留时间和职业参数，跳过仅供传说组推断用的固定 global 路径。
        (literal, r##"/api/arena/stats/draft/[^\s'"`]+"##),
        (literal, r##"/api/arena/stats/classes/[^\s'"`]+"##),
        (
            template,
            r##"/api/arena/stats/legendary-buckets/[^\s'"`]+"##,
        ),
        (literal, r##"/api/bgs/hero-stats/%mmr-folder%[^\s'"`]*"##),
        (template, r"/hearthstone/data/patches\.json"),
    ]
    .map(|(host, path)| Regex::new(&format!("{host}{path}")).expect("constant regex"))
});

#[must_use]
pub fn extract_endpoints_from_main(src: &str) -> FirestonePackEndpoints {
    // 20.0.12 对局用的是常量拼接的 last-patch，统计页另有 %timePeriod%。
    // 仅展开已知 CDN 与模式变量，不求值脚本，也不把其他插值送到云端。
    static CDN: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?m)^\s*(?:var|let|const) ZEROTOHEROES\s*=\s*["']https://static\.zerotoheroes\.com["'];"#)
            .expect("constant regex")
    });
    let has_cdn = CDN.is_match(src);
    let first_https = |re: &Regex| {
        re.find_iter(src).find_map(|m| {
            let url = m.as_str();
            if url.starts_with('$') && !has_cdn {
                return None;
            }
            let url = url
                .replace("${ZEROTOHEROES}", "https://static.zerotoheroes.com")
                .replace("${mode}", "%mode%");
            (!url.contains("${")).then_some(url)
        })
    };
    let [discovery_pool, arena_cards, arena_draft, arena_classes, arena_legendary_buckets, bg_hero, patches] =
        &*ENDPOINT_RES;
    FirestonePackEndpoints {
        discovery_pool: first_https(discovery_pool),
        arena_cards: first_https(arena_cards),
        arena_draft: first_https(arena_draft),
        arena_classes: first_https(arena_classes),
        arena_legendary_buckets: first_https(arena_legendary_buckets),
        bg_hero: first_https(bg_hero),
        patches: first_https(patches),
    }
}

pub fn extract_firestone_pack_from_source(
    related_js: &str,
    version: &str,
    main_js: Option<&str>,
    extracted_at: f64,
) -> Result<FirestonePack, FirestoneExtractError> {
    let card_ids = parse_card_ids(related_js);
    let groups = parse_named_card_lists(related_js, &card_ids);
    // 单张牌的常量只参与解析，不进 `groups`
    let mut lookup = parse_scalar_card_ids(related_js, &card_ids);
    lookup.extend(groups.iter().map(|(name, ids)| (name.clone(), ids.clone())));
    let related = merge_related(
        related_table_bodies(related_js)?
            .into_iter()
            .map(|body| parse_related_object(related_js, body, &card_ids, &lookup))
            .collect::<Result<Vec<_>, _>>()?,
    );
    let endpoints = main_js
        .map(extract_endpoints_from_main)
        .filter(|ep| ep != &FirestonePackEndpoints::default());
    Ok(FirestonePack {
        version: version.to_string(),
        extracted_at,
        related,
        groups,
        endpoints,
    })
}

pub fn extract_firestone_pack_from_install(
    install: &FirestoneInstall,
) -> Result<FirestonePack, FirestoneExtractError> {
    let owned_related;
    let related_js = if let Some(cached) = install.related_src.as_deref() {
        cached
    } else {
        owned_related = std::fs::read_to_string(&install.related_js).map_err(|e| {
            FirestoneExtractError::Read(format!("{}: {e}", install.related_js.display()))
        })?;
        &owned_related
    };
    let main_js = install
        .main_js
        .as_ref()
        .map(|path| {
            std::fs::read_to_string(path)
                .map_err(|e| FirestoneExtractError::Read(format!("{}: {e}", path.display())))
        })
        .transpose()?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0.0, |d| d.as_millis() as f64);
    extract_firestone_pack_from_source(related_js, &install.version, main_js.as_deref(), now)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn pack_json(version: &str, extracted_at: f64) -> Value {
        json!({
            "version": version,
            "extractedAt": extracted_at,
            "related": { "EDR_100": ["EDR_100t8"] },
            "groups": { "DARK_GIFTS": ["DG_1", "DG_2"] }
        })
    }

    #[test]
    fn validation_enforces_id_and_group_shapes() {
        assert!(is_valid_firestone_pack(&pack_json("18.13.9", 1.0)));
        assert!(!is_valid_firestone_pack(
            &json!({ "version": "", "extractedAt": 0, "related": {}, "groups": {} })
        ));
        assert!(!is_valid_firestone_pack(&json!({
            "version": "1", "extractedAt": 0, "related": { "1BAD": [] }, "groups": {}
        })));
        assert!(!is_valid_firestone_pack(&json!({
            "version": "1", "extractedAt": 0, "related": {}, "groups": { "lower": [] }
        })));
        assert!(!is_valid_firestone_pack(&json!({
            "version": "1", "extractedAt": 0, "related": {}, "groups": {},
            "endpoints": { "bgHero": "http://insecure" }
        })));
        assert!(is_valid_firestone_pack(&json!({
            "version": "1", "extractedAt": 0, "related": {}, "groups": {},
            "endpoints": { "bgHero": "https://ok/x" }
        })));
    }

    #[test]
    fn version_compare_is_numeric_per_segment() {
        assert!(compare_firestone_version("18.13.9", "18.9.0").is_gt());
        assert!(compare_firestone_version("18.13", "18.13.0").is_eq());
        assert!(compare_firestone_version("2", "10").is_lt());
        assert!(compare_firestone_version("x", "0").is_eq());
    }

    #[test]
    fn best_pack_prefers_version_then_extracted_at() {
        let best = pick_best_firestone_pack(&[
            pack_json("18.1.0", 100.0),
            pack_json("18.13.9", 1.0),
            pack_json("18.13.9", 50.0),
        ]);
        assert_eq!(best.version, "18.13.9");
        assert_eq!(best.extracted_at, 50.0);
    }

    #[test]
    fn best_pack_falls_back_to_empty() {
        let empty = pick_best_firestone_pack(&[json!({ "nope": 1 })]);
        assert_eq!(empty.version, "0");
        assert!(empty.related.is_empty());
        // 空 related+groups 的合法包也不采纳
        let skipped = pick_best_firestone_pack(&[json!({
            "version": "1", "extractedAt": 0, "related": {}, "groups": {}
        })]);
        assert_eq!(skipped.version, "0");
    }

    #[test]
    fn dark_gift_hit_needs_min_three_or_all() {
        let is_gift = |id: &str| id.starts_with("DG_");
        assert!(dark_gift_pool_hit(&["DG_1", "DG_2"], is_gift));
        assert!(!dark_gift_pool_hit(&["DG_1", "X"], is_gift));
        assert!(dark_gift_pool_hit(&["DG_1", "DG_2", "DG_3", "X"], is_gift));
        assert!(!dark_gift_pool_hit(&[], is_gift));
    }

    #[test]
    fn special_pool_key_respects_whitelist_order() {
        let mut groups = IndexMap::new();
        groups.insert(
            "DARK_GIFTS".to_string(),
            vec!["DG_1".to_string(), "DG_2".to_string()],
        );
        groups.insert(
            "CONCOCTIONS".to_string(),
            vec!["DG_1".to_string(), "DG_2".to_string()],
        );
        // CONCOCTIONS 在白名单里更靠前，两组都全中时取它
        assert_eq!(
            special_pool_key_of(&["DG_1", "DG_2"], &groups).as_deref(),
            Some("CONCOCTIONS")
        );
        assert!(special_pool_key_of(&["OTHER"], &groups).is_none());
        assert!(special_pool_key_of(&[], &groups).is_none());
    }

    #[test]
    fn special_pool_matching_is_core_prefix_insensitive() {
        let mut groups = IndexMap::new();
        groups.insert("TOTEMS".to_string(), vec!["CS2_050".to_string()]);
        assert_eq!(
            special_pool_key_of(&["CORE_CS2_050"], &groups).as_deref(),
            Some("TOTEMS")
        );
    }

    #[test]
    fn related_synergy_is_bidirectional() {
        let a: Vec<String> = vec!["B_1".into()];
        let empty: Vec<String> = Vec::new();
        let related_of = |id: &str| -> Option<&[String]> {
            match id {
                "A_1" => Some(a.as_slice()),
                _ => Some(empty.as_slice()),
            }
        };
        assert!(related_synergy_hit("A_1", &["B_1".into()], related_of));
        assert!(related_synergy_hit("B_1", &["A_1".into()], related_of));
        assert!(!related_synergy_hit("C_1", &["D_1".into()], related_of));
        assert!(!related_synergy_hit("A_1", &[], related_of));
    }

    #[test]
    fn card_ids_table_parsing_skips_bad_ids() {
        let src = r#"CardIds["Fireball"] = "CS2_029"; CardIds["Bad"] = "1nope";"#;
        let table = parse_card_ids(src);
        assert_eq!(table.get("Fireball").map(String::as_str), Some("CS2_029"));
        assert!(table.get("Bad").is_none());
    }

    #[test]
    fn bracket_matching_skips_string_literals() {
        let src = r#"[1, "]", 2]"#;
        assert_eq!(matching_bracket(src, 0, '[', ']'), Some(src.len() - 1));
        assert!(matching_bracket("[1, 2", 0, '[', ']').is_none());
    }

    #[test]
    fn disk_shape_round_trips() {
        let text = r#"{"version":"18.13.9","extractedAt":1.0,"related":{"EDR_100":["EDR_100t8"]},"groups":{"DARK_GIFTS":["DG_1","DG_2"]}}"#;
        let pack: FirestonePack = serde_json::from_str(text).expect("parse");
        assert_eq!(serde_json::to_string(&pack).expect("serialize"), text);
    }

    /// 19.3.2 的形状：`RELATED_CARDS_DATA` 由四张分表展开合成、展开带模块前缀、`CardIds` 名字含非 ASCII 字母
    /// （表里写成 `\u00E9` 转义）、相关牌写成单张牌的具名常量。
    #[test]
    fn related_tables_spread_into_the_main_table_are_all_read() {
        let js = r#"
            CardIds["Alpha_CAP_001"] = "CAP_001";
            CardIds["Beta_CAP_002"] = "CAP_002";
            CardIds["LandHo_CAP_102"] = "CAP_102";
            CardIds["Cannonmaster_CannoneerToken_CAP_107t"] = "CAP_107t";
            CardIds["Gamma_BE_014"] = "BE_014";
            CardIds["FoodFight_VAC_533"] = "VAC_533";
            CardIds["FoodFight_Entr\u00E9eToken_VAC_533t"] = "VAC_533t";
            CardIds["Captain_GDB_100"] = "GDB_100";
            CardIds["MateA_GDB_101"] = "GDB_101";
            CardIds["MateB_GDB_102"] = "GDB_102";
            exports.CREWMATES = [r.CardIds.MateA_GDB_101, r.CardIds.MateB_GDB_102];
            const CREW_COPY = [...exports.CREWMATES];
            const CANNONEER = card_ids_1.CardIds.Cannonmaster_CannoneerToken_CAP_107t;
            exports.BG_RELATED_CARDS = {};
            exports.JAIL_RELATED_CARDS = {};
            exports.AZEROTHS_MOST_WANTED_RELATED_CARDS = {
                [r.CardIds.Alpha_CAP_001]: [r.CardIds.Beta_CAP_002],
                [r.CardIds.LandHo_CAP_102]: [CANNONEER],
            };
            exports.BLACK_EMPIRE_RELATED_CARDS = { [r.CardIds.Gamma_BE_014]: [r.CardIds.Alpha_CAP_001] };
            exports.RELATED_CARDS_DATA = {
                ...exports.BG_RELATED_CARDS,
                ...exports.JAIL_RELATED_CARDS,
                ...exports.AZEROTHS_MOST_WANTED_RELATED_CARDS,
                ...exports.BLACK_EMPIRE_RELATED_CARDS,
                [r.CardIds.FoodFight_VAC_533]: [r.CardIds.FoodFight_EntréeToken_VAC_533t],
                [r.CardIds.Captain_GDB_100]: [...exports.CREWMATES],
            };
        "#;
        let pack =
            extract_firestone_pack_from_source(js, "19.3.2", None, 1.0).expect("四张分表都认得");
        let related = |id: &str| pack.related.get(id).cloned().unwrap_or_default();
        assert_eq!(related("CAP_001"), ["CAP_002"]);
        assert_eq!(related("CAP_102"), ["CAP_107t"]);
        assert_eq!(related("BE_014"), ["CAP_001"]);
        assert_eq!(related("VAC_533"), ["VAC_533t"]);
        assert_eq!(related("GDB_100"), ["GDB_101", "GDB_102"]);
        assert_eq!(pack.groups.get("CREW_COPY").map(Vec::len), Some(2));
        assert!(
            !pack.groups.contains_key("CANNONEER"),
            "单张牌的常量不进组表"
        );
    }

    #[test]
    fn filtered_fabled_bundle_keeps_only_included_packages() {
        let js = r#"
            CardIds["Dragon"] = "TOT_332";
            CardIds["One"] = "TIME_009";
            CardIds["Two"] = "TIME_009t1";
            CardIds["Three"] = "TIME_005";
            CardIds["Skip"] = "TIME_020";
            exports.kept = [api.CardIds.Three];
            exports.skipped = [api.CardIds.Skip];
            exports.fablePackages = [[api.CardIds.One, api.CardIds.Two], exports.skipped, exports.kept];
            const FABLE_PACKAGES = utils.fablePackages;
            exports.RELATED_CARDS_DATA = {
              [api.CardIds.Dragon]: FABLE_PACKAGES.filter(p => p !== utils.skipped).flat()
            };
        "#;
        let extract =
            |source: &str| extract_firestone_pack_from_source(source, "19.3.2", None, 1.0);
        assert_eq!(
            extract(js).unwrap().related["TOT_332"],
            ["TIME_009", "TIME_009t1", "TIME_005"]
        );
        assert!(extract(&js.replace("!== utils.skipped", "!== utils.unknown")).is_err());
        assert!(extract(&js.replace("api.CardIds.Three]", "api.CardIds.Unknown]")).is_err());
    }

    /// 合并哪些分表只看 `RELATED_CARDS_DATA` 对象层的展开（分表里再展开的也跟进去）；
    /// 值侧数组里的展开是具名清单；不认识的展开名、自我展开、没有主表都报错。
    #[test]
    fn related_tables_follow_object_spreads_and_unknown_spreads_fail() {
        let js = r#"
            CardIds["Alpha_CAP_001"] = "CAP_001";
            CardIds["Beta_CAP_002"] = "CAP_002";
            CardIds["Gamma_BE_014"] = "BE_014";
            exports.DARK_GIFTS = [r.CardIds.Beta_CAP_002];
            exports.INNER_RELATED_CARDS = { [r.CardIds.Gamma_BE_014]: [r.CardIds.Alpha_CAP_001] };
            exports.OUTER_RELATED_CARDS = { ...inner_1.INNER_RELATED_CARDS };
            exports.UNUSED_RELATED_CARDS = { [r.CardIds.Beta_CAP_002]: [r.CardIds.Alpha_CAP_001] };
            exports.RELATED_CARDS_DATA = {
                ...outer_1.OUTER_RELATED_CARDS,
                "...QUOTED_KEY": [],
                [r.CardIds.Alpha_CAP_001]: [...exports.DARK_GIFTS],
            };
        "#;
        let extract = |src: &str| extract_firestone_pack_from_source(src, "19.4.0", None, 1.0);
        let pack = extract(js).expect("分表都认得");
        let related = |id: &str| pack.related.get(id).cloned().unwrap_or_default();
        assert_eq!(related("BE_014"), ["CAP_001"], "分表里再展开的也读");
        assert_eq!(related("CAP_001"), ["CAP_002"], "值侧展开按具名清单解");
        assert!(related("CAP_002").is_empty(), "没展开进主表的分表不读");

        let unknown = js.replace(
            "...outer_1.OUTER_RELATED_CARDS,",
            "...outer_1.OUTER_RELATED_CARDS, ...new_1.NEW_RELATED_CARDS,",
        );
        let err = extract(&unknown).expect_err("不认识的分表");
        assert!(
            matches!(&err, FirestoneExtractError::Shape(m) if m.contains("NEW_RELATED_CARDS")),
            "{err}"
        );
        let cyclic = js.replace(
            "{ ...inner_1.INNER_RELATED_CARDS }",
            "{ ...inner_1.INNER_RELATED_CARDS, ...exports.OUTER_RELATED_CARDS }",
        );
        assert!(matches!(
            extract(&cyclic),
            Err(FirestoneExtractError::Shape(_))
        ));
        let rootless = js.replace("exports.RELATED_CARDS_DATA = {", "exports.OTHER_DATA = {");
        assert!(matches!(
            extract(&rootless),
            Err(FirestoneExtractError::Shape(_))
        ));
    }

    #[test]
    fn extractor_handles_numbered_card_ids_let_single_quotes_and_unreadable_chunks() {
        let js = r#"
            CardIds2["Alpha_CAP_001"] = "CAP_001";
            CardIds2["Beta_CAP_002"] = "CAP_002";
            CardIds2["Gamma_CAP_003"] = "CAP_003";
            let SCALAR_ONE = mod_1.CardIds2.Beta_CAP_002;
            let GROUP_ONE=[mod_1.CardIds2.Gamma_CAP_003, /* note */ 'CAP_002'];
            let RELATED_CARDS_DATA={
                [mod_1.CardIds2.Alpha_CAP_001]: [SCALAR_ONE, ...GROUP_ONE],
                ['CAP_002']: [{ tribe: 'BEAST', buddy: mod_1.CardIds2.Alpha_CAP_001 }]
            };
        "#;
        let pack = extract_firestone_pack_from_source(js, "19.6.0", None, 1.0)
            .expect("numbered CardIds2 / let / single quotes");
        assert_eq!(pack.related["CAP_001"], ["CAP_002", "CAP_003"]);
        assert_eq!(pack.related["CAP_002"], ["CAP_001"]);

        // 坏 UTF-8 分片不得中止扫描；仍应找到后面的合法分片并复用已读源码。
        let dir = tempfile::tempdir().unwrap();
        let files = dir.path().join("19.6.0").join("Files");
        std::fs::create_dir_all(&files).unwrap();
        std::fs::write(files.join("1.bad.js"), [0xff, 0xfe, 0xfd]).unwrap();
        std::fs::write(files.join("2.good.js"), js).unwrap();
        let install = discover_firestone_in_roots(&[dir.path().to_path_buf()]).unwrap();
        assert_eq!(install.related_js, files.join("2.good.js"));
        // 删除磁盘文件验证 extract 复用了已读缓存而非二次读盘
        std::fs::remove_file(&install.related_js).unwrap();
        let cached_pack = extract_firestone_pack_from_install(&install).unwrap();
        assert_eq!(cached_pack.related["CAP_001"], ["CAP_002", "CAP_003"]);
    }

    #[test]
    fn extracts_all_seven_endpoints_including_arena_legendary_buckets() {
        let main_js = r#"
            var DISCOVER = "https://static.zerotoheroes.com/api/arena/stats/discover/latest.gz.json";
            var CARDS = `https://static.zerotoheroes.com/api/arena/stats/cards/%modeFilter%/%timePeriod%/%context%.gz.json?v=6`;
            var DRAFT = `https://static.zerotoheroes.com/api/arena/stats/draft/%modeFilter%/%timePeriod%/%context%.gz.json?v=6`;
            var CLASSES = `https://static.zerotoheroes.com/api/arena/stats/classes/%modeFilter%/%timePeriod%/overview.gz.json?v=6`;
            var LEGENDARY_BUCKETS_URL = "https://static.zerotoheroes.com/api/arena/stats/legendary-buckets/%mode%/last-patch.gz.json?v=1";
            var ARENA_LEGENDARY_BUCKETS_URL = `https://static.zerotoheroes.com/api/arena/stats/legendary-buckets/%mode%/%timePeriod%.gz.json?v=1`;
            var BG = "https://static.zerotoheroes.com/api/bgs/hero-stats/%mmr-folder%/%timePeriod%/overview-from-hourly.gz.json";
            var PATCHES = "https://static.zerotoheroes.com/hearthstone/data/patches.json";
        "#;
        let ep = extract_endpoints_from_main(main_js);
        assert_eq!(
            ep.arena_legendary_buckets.as_deref(),
            Some("https://static.zerotoheroes.com/api/arena/stats/legendary-buckets/%mode%/last-patch.gz.json?v=1")
        );
        assert!(ep.discovery_pool.is_some());
        assert!(ep.arena_cards.is_some());
        assert!(ep.arena_draft.is_some());
        assert!(ep.arena_classes.is_some());
        assert!(ep.bg_hero.is_some());
        assert!(ep.patches.is_some());
    }

    #[test]
    fn extracts_v20_template_endpoints_without_evaluating_javascript() {
        let src = r#"
            var ZEROTOHEROES = "https://static.zerotoheroes.com";
            const patches = `${ZEROTOHEROES}/hearthstone/data/patches.json`;
            const discovery = `${ZEROTOHEROES}/api/arena/stats/discover/latest.gz.json`;
            const offers = mode => `${ZEROTOHEROES}/api/arena/stats/draft/${mode}/last-patch/global.gz.json?v=6`;
            const draft = "https://static.zerotoheroes.com/api/arena/stats/draft/%modeFilter%/%timePeriod%/%context%.gz.json?v=6";
            const buckets = mode => `${ZEROTOHEROES}/api/arena/stats/legendary-buckets/${mode}/last-patch.gz.json?v=1`;
            const stats = `https://static.zerotoheroes.com/api/arena/stats/legendary-buckets/%mode%/%timePeriod%.gz.json?v=1`;
        "#;
        let ep = extract_endpoints_from_main(src);
        assert!(ep.arena_draft.unwrap().contains("%timePeriod%/%context%"));
        assert_eq!(
            ep.patches.as_deref(),
            Some("https://static.zerotoheroes.com/hearthstone/data/patches.json")
        );
        assert_eq!(
            ep.discovery_pool.as_deref(),
            Some("https://static.zerotoheroes.com/api/arena/stats/discover/latest.gz.json")
        );
        assert_eq!(ep.arena_legendary_buckets.as_deref(), Some("https://static.zerotoheroes.com/api/arena/stats/legendary-buckets/%mode%/last-patch.gz.json?v=1"));
        let untrusted = src.replace("static.zerotoheroes.com", "other.example");
        assert_eq!(
            extract_endpoints_from_main(&untrusted),
            FirestonePackEndpoints::default()
        );
        assert!(
            extract_endpoints_from_main(&src.replace("latest", "${other}"))
                .discovery_pool
                .is_none()
        );
    }

    #[test]
    #[ignore = "manual refresh helper: reads HM_FIRESTONE_RAW_DIR and writes data/firestone-pack.json"]
    fn refresh_bundled_firestone_pack_from_raw_dir() {
        let raw_dir = std::path::PathBuf::from(
            std::env::var("HM_FIRESTONE_RAW_DIR").expect("HM_FIRESTONE_RAW_DIR"),
        );
        let manifest: Value = serde_json::from_str(
            &std::fs::read_to_string(raw_dir.join("manifest.json")).expect("manifest.json"),
        )
        .expect("parse manifest");
        let version = manifest["meta"]["version"]
            .as_str()
            .or_else(|| manifest["version"].as_str())
            .expect("version");
        // 可直接指定安装版本根目录，也兼容按原文件名平铺的离线样本。
        let files = raw_dir.join("Files");
        let (related_js, main_js, related_src) =
            install_scripts(if files.is_dir() { &files } else { &raw_dir }).expect("scripts");
        assert!(main_js.is_some(), "main chunk");
        let pack = extract_firestone_pack_from_install(&FirestoneInstall {
            version: version.to_owned(),
            dir: raw_dir,
            related_js,
            main_js,
            related_src: Some(related_src),
        })
        .expect("extract");
        let val = serde_json::to_value(&pack).expect("to_value");
        assert!(is_valid_firestone_pack(&val), "valid pack");
        let out = std::env::var_os("HM_FIRESTONE_PACK_OUT")
            .map(PathBuf::from)
            .unwrap_or_else(|| hm_contract::repo_root!().join("data/firestone-pack.json"));
        std::fs::write(&out, serde_json::to_string(&pack).expect("json")).expect("write");
    }
}
