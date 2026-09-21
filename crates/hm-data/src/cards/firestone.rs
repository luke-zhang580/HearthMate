//! Firestone 解包快照（`src/main/firestonePack.ts` + `firestoneExtract.ts`）。
//!
//! `RELATED_CARDS` / `DARK_GIFTS` / 具名分组 / 公开端点的结构校验、择优加载与查询。
//!
//! # 磁盘格式
//!
//! `<userData>/firestone-pack.json` 与随包 `data/firestone-pack.json`：
//! `{ version, extractedAt, related: {cardId: cardId[]}, groups: {NAME: cardId[]}, endpoints?: {...} }`。
//! 与 TS 逐字节兼容。
//!
use super::{card_id_lookup_keys, strip_set_prefix};
use indexmap::{IndexMap, IndexSet};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Firestone 扩展 id（Overwolf）。
pub const FIRESTONE_EXT_ID: &str = "lnknbakkpommmjjdnelmfbjjdbocfpnpbkijjnob";

const MAX_RELATED_SOURCES: usize = 20_000;
const MAX_RELATED_PER_SOURCE: usize = 200;
const MAX_GROUPS: usize = 400;
const MAX_GROUP_CARDS: usize = 400;
/// 可能牌池展示上限。
pub const POSSIBLE_POOL_MAX: usize = 16;

/// 本机 Firestone 扩展的一份可解包安装。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FirestoneInstall {
    pub version: String,
    pub dir: PathBuf,
    pub related_js: PathBuf,
    pub main_js: Option<PathBuf>,
}

/// 安装发现 / chunk 读取失败。错误文本会直接进启动日志，必须带已检查的路径。
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FirestoneExtractError {
    #[error("Firestone install discovery failed: {0}")]
    Discovery(String),
    #[error("Firestone source read failed: {0}")]
    Read(String),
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

/// 空包（TS 的 `emptyFirestonePack`）。版本 `"0"` 是「没有解包」的哨兵。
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

/// 解包快照结构校验（TS 的 `isValidFirestonePack`）。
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

/// 版本串比较（TS 的 `compareFirestoneVersion`）：逐段数值比较，缺段当 0。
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

fn newest_js(dir: &Path, prefix: &str) -> Result<Option<PathBuf>, FirestoneExtractError> {
    let entries = std::fs::read_dir(dir).map_err(|e| {
        FirestoneExtractError::Read(format!("read directory {}: {e}", dir.display()))
    })?;
    let mut hits: Vec<(PathBuf, SystemTime, u64)> = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|e| {
            FirestoneExtractError::Read(format!("enumerate directory {}: {e}", dir.display()))
        })?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if !name.starts_with(prefix) || !name.ends_with(".js") {
            continue;
        }
        let meta = entry.metadata().map_err(|e| {
            FirestoneExtractError::Read(format!("stat {}: {e}", entry.path().display()))
        })?;
        if meta.is_file() {
            hits.push((
                entry.path(),
                meta.modified().unwrap_or(UNIX_EPOCH),
                meta.len(),
            ));
        }
    }
    hits.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| b.2.cmp(&a.2)));
    Ok(hits.into_iter().next().map(|(path, _, _)| path))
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
        let related_js = match newest_js(&files_dir, "64.") {
            Ok(Some(path)) => path,
            Ok(None) => {
                diagnostics.push(format!(
                    "{}: latest version {version} has no Files/64.*.js",
                    root.display()
                ));
                continue;
            }
            Err(e) => {
                diagnostics.push(e.to_string());
                continue;
            }
        };
        let main_js = match newest_js(&files_dir, "main.") {
            Ok(path) => path,
            Err(e) => {
                diagnostics.push(e.to_string());
                None
            }
        };
        installs.push(FirestoneInstall {
            version,
            dir,
            related_js,
            main_js,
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

/// 从一组候选文件里挑最优解包快照（TS 的 `loadFirestonePack`）。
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

/// 取一个具名分组（TS 的 `firestoneGroup`）。
#[must_use]
pub fn firestone_group<'a>(pack: &'a FirestonePack, name: &str) -> &'a [String] {
    pack.groups.get(name).map_or(&[], Vec::as_slice)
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

/* ───────── hs/handPools.ts 的具名池判定（CardsDb::special_pool_key 依赖） ───────── */

/// 对手手牌特殊池白名单（`src/main/hs/handPools.ts` 的 `SPECIAL_HAND_POOLS`，保序）。
pub const SPECIAL_HAND_POOLS: [&str; 13] = [
    "CONCOCTIONS",
    "DARK_GIFTS",
    "ANIMAL_COMPANION_TOKENS",
    "LACKEY_TOKENS",
    "DREAM_CARDS",
    "SPARE_PARTS",
    "SILVER_HAND_RECRUIT_TOKEN_IDS_ALL",
    "ADVENTURER_TOKENS",
    "TOTEMS",
    "WILDSEEDS",
    "DREADSEEDS",
    "PLAGUES",
    "CREWMATES",
];

fn group_id_set(ids: &[String]) -> IndexSet<String> {
    let mut out = IndexSet::new();
    for id in ids {
        for key in card_id_lookup_keys(id) {
            out.insert(key);
        }
    }
    out
}

/// 池内每一张都在组里才算；缺一张就不标，避免大发现池误撞。
#[must_use]
pub fn pool_matches_group(ids: &[&str], group: &IndexSet<String>) -> bool {
    if ids.is_empty() || group.is_empty() {
        return false;
    }
    ids.iter().all(|id| {
        card_id_lookup_keys(id)
            .iter()
            .any(|key| group.contains(key) || group.contains(strip_set_prefix(key)))
    })
}

/// 这组牌属于哪个具名池（TS 的 `specialPoolKeyOf`）；按白名单顺序取第一个全中的。
#[must_use]
pub fn special_pool_key_of(ids: &[&str], groups: &IndexMap<String, Vec<String>>) -> Option<String> {
    if ids.is_empty() || groups.is_empty() {
        return None;
    }
    for name in SPECIAL_HAND_POOLS {
        let Some(list) = groups.get(name) else {
            continue;
        };
        if pool_matches_group(ids, &group_id_set(list)) {
            return Some(name.to_string());
        }
    }
    None
}

/* ───────── firestoneExtract.ts 的平台无关部分 ───────── */

/// `CardIds["名字"] = "卡 id"` 表（解包 JS chunk 用）。
#[must_use]
pub fn parse_card_ids(src: &str) -> IndexMap<String, String> {
    let mut out = IndexMap::new();
    // TS：/CardIds\["([^"]+)"\]\s*=\s*"([^"]+)"/g
    let re =
        regex::Regex::new(r#"CardIds\["([^"]+)"\]\s*=\s*"([^"]+)""#).expect("常量正则必然可编译");
    for caps in re.captures_iter(src) {
        let (Some(name), Some(id)) = (caps.get(1), caps.get(2)) else {
            continue;
        };
        if !is_card_id(id.as_str()) {
            continue;
        }
        out.insert(name.as_str().to_string(), id.as_str().to_string());
    }
    out
}

/// 从 `open_idx` 起找配对的闭括号（跳过字符串字面量）；找不到返回 `None`。
///
/// 对应 TS 的 `matchingBracket`（返回 -1 → 这里返回 `None`）。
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

fn parse_list_body(
    body: &str,
    card_ids: &IndexMap<String, String>,
    named: &IndexMap<String, Vec<String>>,
) -> Option<Vec<String>> {
    if regex::Regex::new(r"\bfunction\b|=>")
        .expect("constant regex")
        .is_match(body)
    {
        return None;
    }
    let mut out = Vec::new();
    let mut seen = IndexSet::new();
    let spread_re = regex::Regex::new(r"\.\.\.([A-Z][A-Z0-9_]*)").expect("constant regex");
    for caps in spread_re.captures_iter(body) {
        if let Some(group) = caps.get(1).and_then(|m| named.get(m.as_str())) {
            for id in group {
                if is_card_id(id) && seen.insert(id.clone()) {
                    out.push(id.clone());
                }
            }
        }
    }
    let ref_re =
        regex::Regex::new(r"(?:[\w$]+)\.CardIds\.([A-Za-z0-9_]+)").expect("constant regex");
    for caps in ref_re.captures_iter(body) {
        if let Some(id) = caps.get(1).and_then(|m| card_ids.get(m.as_str())) {
            if is_card_id(id) && seen.insert(id.clone()) {
                out.push(id.clone());
            }
        }
    }
    let ident = body.trim();
    if is_group_name(ident) {
        if let Some(group) = named.get(ident) {
            for id in group {
                if is_card_id(id) && seen.insert(id.clone()) {
                    out.push(id.clone());
                }
            }
        }
    }
    Some(out)
}

fn collect_named_list_bodies(src: &str) -> IndexMap<String, String> {
    let re = regex::Regex::new(r"(?:const\s+|exports\.)([A-Z][A-Z0-9_]*)\s*=\s*\[")
        .expect("constant regex");
    let mut out = IndexMap::new();
    for caps in re.captures_iter(src) {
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
    named
}

fn parse_related_object(
    src: &str,
    export_name: &str,
    card_ids: &IndexMap<String, String>,
    named: &IndexMap<String, Vec<String>>,
) -> IndexMap<String, Vec<String>> {
    let needle = format!("exports.{export_name} = {{");
    let Some(start) = src.find(&needle) else {
        return IndexMap::new();
    };
    let Some(open) = src[start..].find('{').map(|idx| start + idx) else {
        return IndexMap::new();
    };
    let Some(close) = matching_bracket(src, open, '{', '}') else {
        return IndexMap::new();
    };
    let body = &src[open + 1..close];
    let key_re =
        regex::Regex::new(r"\[(?:[\w$]+)\.CardIds\.([A-Za-z0-9_]+)\]\s*:").expect("constant regex");
    let ident_re = regex::Regex::new(r"^([A-Z][A-Z0-9_]*)").expect("constant regex");
    let mut out: IndexMap<String, Vec<String>> = IndexMap::new();
    for caps in key_re.captures_iter(body) {
        let (Some(key), Some(full)) = (caps.get(1), caps.get(0)) else {
            continue;
        };
        let Some(source_id) = card_ids.get(key.as_str()) else {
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
            _ => ident_re
                .captures(&body[i..])
                .and_then(|c| c.get(1))
                .and_then(|m| named.get(m.as_str()).cloned()),
        };
        let Some(ids) = ids else { continue };
        let merged = out.entry(source_id.clone()).or_default();
        let mut seen: IndexSet<String> = merged.iter().cloned().collect();
        for id in ids {
            if id != *source_id && seen.insert(id.clone()) {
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
    out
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

fn first_https(src: &str, pattern: &str) -> Option<String> {
    regex::Regex::new(pattern)
        .expect("constant regex")
        .find(src)
        .map(|m| m.as_str().to_string())
}

#[must_use]
pub fn extract_endpoints_from_main(src: &str) -> FirestonePackEndpoints {
    FirestonePackEndpoints {
        discovery_pool: first_https(
            src,
            r##"https://static\.zerotoheroes\.com/api/arena/stats/discover/[^\s'"`]+"##,
        ),
        arena_cards: first_https(
            src,
            r##"https://static\.zerotoheroes\.com/api/arena/stats/cards/[^\s'"`]+"##,
        ),
        arena_draft: first_https(
            src,
            r##"https://static\.zerotoheroes\.com/api/arena/stats/draft/[^\s'"`]+"##,
        ),
        arena_classes: first_https(
            src,
            r##"https://static\.zerotoheroes\.com/api/arena/stats/classes/[^\s'"`]+"##,
        ),
        bg_hero: first_https(
            src,
            r##"https://static\.zerotoheroes\.com/api/bgs/hero-stats/%mmr-folder%[^\s'"`]*"##,
        ),
        patches: first_https(
            src,
            r"https://static\.zerotoheroes\.com/hearthstone/data/patches\.json",
        ),
    }
}

#[must_use]
pub fn extract_firestone_pack_from_source(
    related_js: &str,
    version: &str,
    main_js: Option<&str>,
    extracted_at: f64,
) -> FirestonePack {
    let card_ids = parse_card_ids(related_js);
    let groups = parse_named_card_lists(related_js, &card_ids);
    let related = merge_related(
        [
            "BG_RELATED_CARDS",
            "JAIL_RELATED_CARDS",
            "RELATED_CARDS_DATA",
        ]
        .into_iter()
        .map(|name| parse_related_object(related_js, name, &card_ids, &groups)),
    );
    let endpoints = main_js
        .map(extract_endpoints_from_main)
        .filter(|ep| ep != &FirestonePackEndpoints::default());
    FirestonePack {
        version: version.to_string(),
        extracted_at,
        related,
        groups,
        endpoints,
    }
}

pub fn extract_firestone_pack_from_install(
    install: &FirestoneInstall,
) -> Result<FirestonePack, FirestoneExtractError> {
    let related_js = std::fs::read_to_string(&install.related_js).map_err(|e| {
        FirestoneExtractError::Read(format!("{}: {e}", install.related_js.display()))
    })?;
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
    Ok(extract_firestone_pack_from_source(
        &related_js,
        &install.version,
        main_js.as_deref(),
        now,
    ))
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
}
