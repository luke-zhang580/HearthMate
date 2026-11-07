//! 应用内「刷新原型库」（WP-4A / PR-01）的纯逻辑：云端草稿 → **合并候选库** + 差异报告。
//!
//! 原则沿用 [`super::refresh`]：云端数据只产草稿，绝不直接覆盖人工策展的内容。落地方式：
//!
//! 1. 生成：把当前生效的原型库原样保留（权重、`excludeCards`、中文名、注释一个字节都不动，
//!    只按这次的云端 top 重算 `evidencePatch` / `signatureCards` 两个计算字段），
//!    只追加「云端 top 里本地没有」的原型草稿，得到一份候选库；同时给出差异报告
//!    （疑似过期 / 候选新增 / 核心卡查不到）。候选库连同报告写成 `<userData>/archetypes.draft.json`
//!    ——应用**不读**这份文件当原型库用。
//! 2. 确认：用户在界面上看过报告、点了确认，才把候选库写进 `<userData>/archetypes.json`
//!    （原文件先备份成 `.bak`），并带上 [`REFRESH_SOURCE_MARK`] 标记。
//! 3. 撤销：只撤销带标记的文件（手工放进用户目录的库不碰）。
//!
//! 新增条目的核心卡：取云端明细里平均每局携带 ≥ 0.5 份、卡库里查得到的牌（[`super::refresh::core_card_candidates`]），
//! 再去掉与同职业已有原型重叠的牌（内置库「同职业核心卡互不相交」的约定），剩不到 2 张就不收；
//! 职业按核心卡多数票推断，推不出来的也不收——都列在报告的「未收录」里交人工处理。
//!
//! 数据来源（D-11）：与云统计同一套 Firestone 公开端点，**未获授权、仅供个人使用**；
//! 候选库与草稿里都写明来源，界面同样如实标注。

use indexmap::{IndexMap, IndexSet};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

use super::db::{archetype_patch_number, is_valid_archetype, ArchetypeOrigin};
use super::refresh::{
    diff_archetypes, draft_archetype, local_archetypes_lite, majority_class, ArchetypeDiffReport,
    CloudArchetypeRow, CoreCardCandidate,
};

/// 应用内刷新生成的原型库带的 `_source` 值。
pub const REFRESH_SOURCE_MARK: &str = "in-app-refresh";
/// 用户目录里的原型库文件名（与随包同名，R2）。
pub const LIBRARY_FILE: &str = "archetypes.json";
/// 确认写入前对旧用户库的备份。
pub const LIBRARY_BACKUP_FILE: &str = "archetypes.json.bak";
/// 草稿文件（人可读；应用只在「确认写入」时读它）。
pub const DRAFT_FILE: &str = "archetypes.draft.json";
/// 一次刷新看云端 top 多少个原型（与旧 `npm run refresh-archetypes` 缺省相同）。
pub const REFRESH_TOP_N: usize = 24;
/// 新增条目至少保留几张核心卡（= `minMatches`）。
pub const DRAFT_MIN_CORE_CARDS: usize = 2;
/// 数据来源名（界面与文件里如实标注）。
pub const REFRESH_SOURCE_NAME: &str = "Firestone";

/// 草稿里给界面看的几类条目（切片 / 新增 / 未收录）是 IPC 契约（`refresh-archetypes` 草稿报告），
/// 定义在 `hm_contract::ipc`（IR2-C-05），这里保留旧路径。
pub use hm_contract::ipc::{
    DraftAddition, DraftAdditionCard, DraftSkipReason, DraftSkipped, DraftSlice,
};

/// 刷新草稿（`archetypes.draft.json` 的形状，也是 IPC 回给界面的报告来源）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchetypeRefreshDraft {
    #[serde(rename = "_draft")]
    pub draft: bool,
    #[serde(rename = "_comment")]
    pub comment: String,
    /// 候选库内容的摘要（确认时核对：界面看到的就是要写入的）。
    pub draft_id: String,
    pub generated_at: i64,
    pub source: String,
    pub slice: DraftSlice,
    /// 刷新前原型库标注的补丁号。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_patch: Option<String>,
    /// 上游当前构筑补丁号（写进候选库的 `patch`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upstream_patch: Option<String>,
    /// 刷新前的原型数。
    pub local_count: i64,
    /// 这次看了云端多少个原型。
    pub cloud_count: i64,
    pub report: ArchetypeDiffReport,
    pub additions: Vec<DraftAddition>,
    pub skipped: Vec<DraftSkipped>,
    /// 明细拉取失败的云端原型 id。
    pub detail_failures: Vec<i64>,
    /// 确认后要写入 `<userData>/archetypes.json` 的完整原型库。
    pub library: Value,
}

/// [`build_refresh_draft`] 的输入。
#[derive(Debug, Clone, Copy)]
pub struct RefreshInput<'a> {
    /// 当前生效的原型库原文（没有时传 `Value::Null`）。
    pub local_json: &'a Value,
    /// 云端 top（按场次降序）。
    pub cloud_top: &'a [CloudArchetypeRow],
    /// 云端原型 id → 核心卡候选（明细拉到的才有）。
    pub cloud_cores: &'a IndexMap<i64, Vec<CoreCardCandidate>>,
    /// 云端原型 id → 代表牌表（与核心卡候选同一携带门槛、不限张数；明细拉到的才有），算特征牌用。
    pub cloud_lists: &'a IndexMap<i64, Vec<String>>,
    /// 明细没拉到的云端原型 id。
    pub detail_failures: &'a [i64],
    pub slice: &'a DraftSlice,
    pub upstream_patch: Option<&'a str>,
    pub generated_at: i64,
    /// 人读的生成日期（写进注释，如 `2026-09-23`）。
    pub generated_label: &'a str,
}

/// 卡库查询（卡是否存在 / 职业 / 名字）。
pub struct CardLookup<'a> {
    pub exists: &'a dyn Fn(&str) -> bool,
    pub class_of: &'a dyn Fn(&str) -> Option<String>,
    pub name_of: &'a dyn Fn(&str) -> Option<String>,
}

impl std::fmt::Debug for CardLookup<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("CardLookup")
    }
}

/// 候选库内容 → 摘要（十六进制前 16 位）。
#[must_use]
pub fn library_digest(library: &Value) -> String {
    // 给空字节会让任意两份库摘要相同（确认刷新时据摘要核对草稿没被改过）
    let bytes = serde_json::to_vec(library).expect("serde_json::Value 序列化不会失败");
    let mut hex = hm_core::util::sha256_hex(&bytes);
    hex.truncate(16);
    hex
}

/// 这份原型库是不是应用内刷新生成的。
#[must_use]
pub fn is_refresh_generated(library: &Value) -> bool {
    library.get("_source").and_then(Value::as_str) == Some(REFRESH_SOURCE_MARK)
}

/// 装配时的候选顺序（WP-4A）：用户目录优先（R2 原口径），只有一个例外——
/// 用户目录里是**应用内刷新生成**的文件、而随包那份标注的补丁**更新**（应用升级带来了新的人工策展库）
/// 时，随包的排前面，免得一次刷新把以后每个版本的内置库都遮住。手工放的用户库一律照旧优先。
#[must_use]
pub fn order_archetype_sources(
    user: Option<Value>,
    bundled: Option<Value>,
) -> Vec<(ArchetypeOrigin, Value)> {
    let patch_of = |v: &Value| archetype_patch_number(v.get("patch").and_then(Value::as_str));
    let bundled_newer = match (user.as_ref(), bundled.as_ref()) {
        (Some(u), Some(b)) if is_refresh_generated(u) => {
            matches!((patch_of(b), patch_of(u)), (Some(bp), Some(up)) if bp > up)
        }
        _ => false,
    };
    let user = user.map(|u| {
        let origin = if is_refresh_generated(&u) {
            ArchetypeOrigin::Refreshed
        } else {
            ArchetypeOrigin::User
        };
        (origin, u)
    });
    let bundled = bundled.map(|b| (ArchetypeOrigin::Bundled, b));
    let mut out = Vec::with_capacity(2);
    if bundled_newer {
        out.extend(bundled);
        out.extend(user);
    } else {
        out.extend(user);
        out.extend(bundled);
    }
    out
}

/// 云端名（多为 `attack-druid` 这种 slug）→ 人读名（`Attack Druid`）。
#[must_use]
pub fn humanize_archetype_name(name: &str, cloud_id: i64) -> String {
    let words: Vec<String> = name
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut chars = w.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().chain(chars).collect(),
                None => String::new(),
            }
        })
        .collect();
    if words.is_empty() {
        format!("Cloud #{cloud_id}")
    } else {
        words.join(" ")
    }
}

/// 新条目 id：`<slug>-cloud<id>`，与已有 id 撞了就加序号。
fn unique_id(name: &str, cloud_id: i64, taken: &mut IndexSet<String>) -> String {
    let mut slug = String::new();
    for c in name.to_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            slug.push(c);
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
    }
    let slug = slug.trim_end_matches('-');
    let base = if slug.is_empty() {
        format!("cloud{cloud_id}")
    } else {
        format!("{slug}-cloud{cloud_id}")
    };
    let mut id = base.clone();
    let mut n = 2;
    while taken.contains(&id) {
        id = format!("{base}-{n}");
        n += 1;
    }
    taken.insert(id.clone());
    id
}

/// 生成刷新草稿（见模块头）。纯函数：IO（拉云端、读写文件）由调用方做。
#[must_use]
pub fn build_refresh_draft(
    input: &RefreshInput<'_>,
    cards: &CardLookup<'_>,
) -> ArchetypeRefreshDraft {
    let local = local_archetypes_lite(input.local_json);
    let cloud_core_ids: IndexMap<i64, Vec<String>> = input
        .cloud_cores
        .iter()
        .map(|(id, cands)| (*id, cands.iter().map(|c| c.id.clone()).collect()))
        .collect();
    let report = diff_archetypes(
        &local,
        input.cloud_top,
        |id| (cards.exists)(id),
        Some(&cloud_core_ids),
    );

    // 同职业已占用的核心卡（归一后）；新增条目逐个追加进去，保证彼此也不相交
    let mut used_by_class: IndexMap<String, IndexSet<String>> = IndexMap::new();
    for l in &local {
        let Some(k) = l.klass.as_deref() else {
            continue;
        };
        let set = used_by_class.entry(k.to_string()).or_default();
        for c in &l.core_cards {
            set.insert(super::normalize_card_id(c).to_string());
        }
    }
    let mut taken_ids: IndexSet<String> = local.iter().map(|l| l.id.clone()).collect();
    let cloud_by_id: IndexMap<i64, &CloudArchetypeRow> =
        input.cloud_top.iter().map(|c| (c.id, c)).collect();

    let mut additions: Vec<DraftAddition> = Vec::new();
    let mut entries: Vec<Value> = Vec::new();
    let mut skipped: Vec<DraftSkipped> = Vec::new();
    for missing in &report.missing_locally {
        let Some(row) = cloud_by_id.get(&missing.cloud_id).copied() else {
            continue;
        };
        let skip = |reason| DraftSkipped {
            cloud_id: row.id,
            name: row.name.clone(),
            total_games: row.total_games,
            reason,
        };
        let Some(cands) = input.cloud_cores.get(&row.id).filter(|c| !c.is_empty()) else {
            skipped.push(skip(DraftSkipReason::Detail));
            continue;
        };
        let draft = draft_archetype(
            row,
            cands,
            |id| (cards.class_of)(id),
            |id| (cards.name_of)(id),
            |_| None,
        );
        let Some(klass) = draft.klass.clone() else {
            skipped.push(skip(DraftSkipReason::Class));
            continue;
        };
        let used = used_by_class.entry(klass.clone()).or_default();
        let mut kept: Vec<DraftAdditionCard> = Vec::new();
        let mut dropped: Vec<String> = Vec::new();
        for c in &draft.core_cards {
            let norm = super::normalize_card_id(&c.id).to_string();
            if used.contains(&norm) || kept.iter().any(|k| super::normalize_card_id(&k.id) == norm)
            {
                dropped.push(c.id.clone());
                continue;
            }
            kept.push(DraftAdditionCard {
                id: c.id.clone(),
                name: c.name_en.clone(),
                per_game: c.per_game,
            });
        }
        if kept.len() < DRAFT_MIN_CORE_CARDS {
            skipped.push(skip(DraftSkipReason::Cores));
            continue;
        }
        let name = humanize_archetype_name(&row.name, row.id);
        let mut probe_ids = taken_ids.clone();
        let id = unique_id(&row.name, row.id, &mut probe_ids);
        let wr_text = row
            .winrate
            .map(|w| format!("、胜率 {w:.1}%"))
            .unwrap_or_default();
        let entry = json!({
            "id": id,
            "klass": klass,
            "name": { "zh": name, "en": name },
            "cloudId": row.id,
            "cloudName": row.name,
            "_comment": format!(
                "应用内刷新（{}）自 {} 公开统计生成：{} 局{}；核心卡取平均每局携带 ≥0.5 份、与同职业已有原型不重叠的牌。权重、负信号与中文名待人工校对。",
                input.generated_label, REFRESH_SOURCE_NAME, row.total_games.round(), wr_text
            ),
            "coreCards": kept.iter().map(|c| Value::from(c.id.clone())).collect::<Vec<_>>(),
            "minMatches": DRAFT_MIN_CORE_CARDS,
        });
        if !is_valid_archetype(&entry) {
            skipped.push(skip(DraftSkipReason::Invalid));
            continue;
        }
        taken_ids = probe_ids;
        for c in &kept {
            used.insert(super::normalize_card_id(&c.id).to_string());
        }
        entries.push(entry);
        additions.push(DraftAddition {
            id,
            cloud_id: row.id,
            klass,
            name,
            core_cards: kept,
            total_games: row.total_games,
            winrate: row.winrate,
            dropped_overlap: (!dropped.is_empty()).then_some(dropped),
        });
    }

    let base_patch = input
        .local_json
        .get("patch")
        .and_then(Value::as_str)
        .map(str::to_owned);
    let library = merged_library(
        input,
        &entries,
        additions.len(),
        local.len(),
        cards.class_of,
    );
    ArchetypeRefreshDraft {
        draft: true,
        comment: "由应用内「刷新原型库」生成的草稿，供确认前核对；应用不把本文件当原型库读取。library = 确认后写入 archetypes.json 的完整内容。".to_string(),
        draft_id: library_digest(&library),
        generated_at: input.generated_at,
        source: REFRESH_SOURCE_NAME.to_string(),
        slice: input.slice.clone(),
        base_patch,
        upstream_patch: input.upstream_patch.map(str::to_owned),
        local_count: local.len() as i64,
        cloud_count: input.cloud_top.len() as i64,
        report,
        additions,
        skipped,
        detail_failures: input.detail_failures.to_vec(),
        library,
    }
}

/// 候选库：原库的每个键与每个条目原样保留（两个计算字段重算），追加新条目并打上刷新标记。
fn merged_library(
    input: &RefreshInput<'_>,
    entries: &[Value],
    added: usize,
    kept: usize,
    class_of: &dyn Fn(&str) -> Option<String>,
) -> Value {
    let mut obj: Map<String, Value> = input.local_json.as_object().cloned().unwrap_or_default();
    let mut list: Vec<Value> = obj
        .get("archetypes")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    list.extend(entries.iter().cloned());
    let current = restamp_evidence(&mut list, input, class_of);
    obj.entry("version").or_insert(json!(3));
    if let Some(p) = input
        .upstream_patch
        .filter(|p| archetype_patch_number(Some(*p)).is_some())
    {
        let base = obj.get("patch").cloned().unwrap_or(Value::Null);
        obj.insert("_basePatch".to_string(), base);
        obj.insert("patch".to_string(), json!(p));
    }
    obj.insert("_source".to_string(), json!(REFRESH_SOURCE_MARK));
    obj.insert("_refreshedAt".to_string(), json!(input.generated_at));
    obj.insert(
        "_comment_refresh".to_string(),
        json!(format!(
            "由应用内「刷新原型库」于 {} 确认写入：保留原有 {kept} 个原型（人工权重 / 负信号 / 中文名不动），新增 {added} 个云端原型草稿；按本次热门原型重算当前证据与特征牌，有当前证据的 {current} 个。数据来源：{} 公开统计（{} / {} / {}），未获授权、仅供个人使用。战绩页「恢复原型库」可撤销。",
            input.generated_label,
            REFRESH_SOURCE_NAME,
            input.slice.format,
            input.slice.rank,
            input.slice.time
        )),
    );
    obj.insert("archetypes".to_string(), Value::Array(list));
    Value::Object(obj)
}

/// 条目自己声明的云端原型 id（`cloudId` 与同核变体 `cloudIds`）。
fn entry_cloud_ids(entry: &Value) -> Vec<i64> {
    let mut ids: Vec<i64> = entry
        .get("cloudId")
        .and_then(Value::as_i64)
        .into_iter()
        .collect();
    if let Some(more) = entry.get("cloudIds").and_then(Value::as_array) {
        ids.extend(more.iter().filter_map(Value::as_i64));
    }
    ids
}

/// 按这次的云端 top 重算每个条目的 `evidencePatch` / `signatureCards`（口径见 `super::db` 模块头）；
/// 返回有当前证据的条目数。
///
/// 只按 `cloudId` / `cloudIds` 认对应关系。上游补丁号不可用时一律清掉；牌表没拉全的职业不给特征牌
/// （核对不了「只有自己带」）。热门原型的职业：对应到本地条目就用条目的，否则按牌表多数票，推不出来的
/// 算作和每个职业都同职业。
fn restamp_evidence(
    list: &mut [Value],
    input: &RefreshInput<'_>,
    class_of: &dyn Fn(&str) -> Option<String>,
) -> usize {
    let patch = input
        .upstream_patch
        .filter(|p| archetype_patch_number(Some(*p)).is_some());
    let mut owner: IndexMap<i64, usize> = IndexMap::new();
    for (i, entry) in list.iter().enumerate() {
        for id in entry_cloud_ids(entry) {
            owner.entry(id).or_insert(i);
        }
    }
    struct Row {
        owner: Option<usize>,
        klass: Option<String>,
        cards: Option<IndexSet<String>>,
    }
    let rows: Vec<Row> = input
        .cloud_top
        .iter()
        .map(|row| {
            let owner = owner.get(&row.id).copied();
            let list_ids = input.cloud_lists.get(&row.id);
            let klass = owner
                .and_then(|i| list[i].get("klass").and_then(Value::as_str))
                .map(str::to_owned)
                .or_else(|| list_ids.and_then(|ids| majority_class(ids, class_of)));
            let cards = list_ids.map(|ids| {
                ids.iter()
                    .map(|id| super::normalize_card_id(id).to_string())
                    .collect()
            });
            Row {
                owner,
                klass,
                cards,
            }
        })
        .collect();
    let stamps: Vec<Option<Vec<String>>> = list
        .iter()
        .enumerate()
        .map(|(i, entry)| {
            let own: Vec<&Row> = rows.iter().filter(|r| r.owner == Some(i)).collect();
            if patch.is_none() || own.is_empty() {
                return None;
            }
            let klass = entry.get("klass").and_then(Value::as_str);
            let others: Vec<&Row> = rows
                .iter()
                .filter(|r| {
                    r.owner != Some(i) && r.klass.as_deref().is_none_or(|k| Some(k) == klass)
                })
                .collect();
            let (Some(own_cards), Some(other_cards)) = (
                own.iter()
                    .map(|r| r.cards.as_ref())
                    .collect::<Option<Vec<_>>>(),
                others
                    .iter()
                    .map(|r| r.cards.as_ref())
                    .collect::<Option<Vec<_>>>(),
            ) else {
                return Some(Vec::new());
            };
            let core = entry
                .get("coreCards")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|c| c.as_str().or_else(|| c.get("id").and_then(Value::as_str)));
            Some(
                core.filter(|id| {
                    let norm = super::normalize_card_id(id);
                    own_cards.iter().any(|s| s.contains(norm))
                        && !other_cards.iter().any(|s| s.contains(norm))
                })
                .map(str::to_owned)
                .collect(),
            )
        })
        .collect();
    let mut current = 0;
    for (entry, stamp) in list.iter_mut().zip(stamps) {
        let Some(obj) = entry.as_object_mut() else {
            continue;
        };
        match (patch, stamp) {
            (Some(patch), Some(signature)) => {
                obj.insert("evidencePatch".to_string(), json!(patch));
                if signature.is_empty() {
                    obj.remove("signatureCards");
                } else {
                    obj.insert("signatureCards".to_string(), json!(signature));
                }
                current += 1;
            }
            _ => {
                obj.remove("evidencePatch");
                obj.remove("signatureCards");
            }
        }
    }
    current
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::archetypes::db::ArchetypeDb;

    fn local_lib() -> Value {
        json!({
            "version": 3,
            "patch": "36.6",
            "_comment": "人工策展",
            "archetypes": [
                {
                    "id": "druid-attack",
                    "klass": "DRUID",
                    "name": { "zh": "攻击德", "en": "Attack Druid" },
                    "cloudId": 1,
                    "_comment": "人工注释",
                    "coreCards": [{ "id": "D1", "weight": 2 }, "D2", "D3"],
                    "minMatches": 2
                },
                {
                    "id": "mage-old",
                    "klass": "MAGE",
                    "name": { "zh": "老法", "en": "Old Mage" },
                    "coreCards": ["M1", "M2"],
                    "minMatches": 2,
                    "excludeCards": ["MX"]
                }
            ]
        })
    }

    fn cloud(id: i64, name: &str, games: f64) -> CloudArchetypeRow {
        CloudArchetypeRow {
            id,
            name: name.into(),
            total_games: games,
            winrate: Some(55.0),
        }
    }

    fn cands(ids: &[&str]) -> Vec<CoreCardCandidate> {
        ids.iter()
            .map(|id| CoreCardCandidate {
                id: (*id).into(),
                per_game: 1.8,
            })
            .collect()
    }

    fn class_of(id: &str) -> Option<String> {
        match id.chars().next() {
            Some('D') => Some("DRUID".into()),
            Some('M') => Some("MAGE".into()),
            Some('H') => Some("HUNTER".into()),
            Some('P') => Some("PRIEST".into()),
            _ => Some("NEUTRAL".into()),
        }
    }

    fn slice() -> DraftSlice {
        DraftSlice {
            format: "standard".into(),
            rank: "legend-diamond".into(),
            time: "last-patch".into(),
        }
    }

    fn build(
        local: &Value,
        top: &[CloudArchetypeRow],
        cores: &IndexMap<i64, Vec<CoreCardCandidate>>,
        failures: &[i64],
    ) -> ArchetypeRefreshDraft {
        let lists: IndexMap<i64, Vec<String>> = cores
            .iter()
            .map(|(id, c)| (*id, c.iter().map(|c| c.id.clone()).collect()))
            .collect();
        build_with_lists(local, top, cores, &lists, failures, Some("36.8"))
    }

    fn build_with_lists(
        local: &Value,
        top: &[CloudArchetypeRow],
        cores: &IndexMap<i64, Vec<CoreCardCandidate>>,
        lists: &IndexMap<i64, Vec<String>>,
        failures: &[i64],
        upstream: Option<&str>,
    ) -> ArchetypeRefreshDraft {
        let exists = |id: &str| id != "GHOST";
        let class = |id: &str| class_of(id);
        let name = |id: &str| Some(format!("name-{id}"));
        let s = slice();
        build_refresh_draft(
            &RefreshInput {
                local_json: local,
                cloud_top: top,
                cloud_cores: cores,
                cloud_lists: lists,
                detail_failures: failures,
                slice: &s,
                upstream_patch: upstream,
                generated_at: 1_790_000_000_000,
                generated_label: "2026-09-23",
            },
            &CardLookup {
                exists: &exists,
                class_of: &class,
                name_of: &name,
            },
        )
    }

    #[test]
    fn draft_keeps_curated_entries_and_appends_new_ones() {
        let local = local_lib();
        let top = vec![
            cloud(1, "attack-druid", 1000.0),
            cloud(2, "face-hunter", 800.0),
            cloud(3, "mixed-thing", 500.0),
        ];
        let cores = IndexMap::from([
            (1, cands(&["D1", "D2", "D3"])),
            (2, cands(&["H1", "H2", "H3"])),
            // 一半法师一半牧师：职业并列推不出
            (3, cands(&["M7", "P7"])),
        ]);
        let d = build(&local, &top, &cores, &[]);
        assert!(d.draft);
        assert_eq!(d.local_count, 2);
        assert_eq!(d.cloud_count, 3);
        assert_eq!(
            d.report
                .likely_stale
                .iter()
                .map(|s| s.id.as_str())
                .collect::<Vec<_>>(),
            vec!["mage-old"],
            "本地有、云端 top 里找不到"
        );
        assert_eq!(d.additions.len(), 1);
        let add = &d.additions[0];
        assert_eq!(add.cloud_id, 2);
        assert_eq!(add.klass, "HUNTER");
        assert_eq!(add.name, "Face Hunter");
        assert_eq!(add.id, "face-hunter-cloud2");
        assert_eq!(d.skipped.len(), 1);
        assert_eq!(d.skipped[0].cloud_id, 3);
        assert_eq!(d.skipped[0].reason, DraftSkipReason::Class);

        // 候选库：原条目除两个计算字段外逐字节保留、只追加
        let list = d.library["archetypes"].as_array().expect("archetypes");
        assert_eq!(list.len(), 3);
        let mut curated = list[0].clone();
        assert_eq!(
            curated["evidencePatch"],
            json!("36.8"),
            "在云端 top 里：有当前证据"
        );
        assert_eq!(curated["signatureCards"], json!(["D1", "D2", "D3"]));
        for key in ["evidencePatch", "signatureCards"] {
            curated.as_object_mut().expect("obj").remove(key);
        }
        assert_eq!(
            curated, local["archetypes"][0],
            "人工条目原样保留（含权重 / 注释）"
        );
        assert_eq!(
            list[1], local["archetypes"][1],
            "疑似过期的也不删，只在报告里提示；没有当前证据就不打这两个字段"
        );
        assert_eq!(list[2]["evidencePatch"], json!("36.8"));
        assert_eq!(list[2]["cloudId"], json!(2));
        assert_eq!(
            list[2]["cloudName"],
            json!("face-hunter"),
            "新条目带云端胜率表的键（IR-G3-01）"
        );
        assert_eq!(d.library["_comment"], json!("人工策展"), "原文件的键保留");
        assert_eq!(d.library["patch"], json!("36.8"), "补丁号跟上游");
        assert_eq!(d.library["_basePatch"], json!("36.6"));
        assert!(is_refresh_generated(&d.library));
        assert!(d.library["_comment_refresh"]
            .as_str()
            .is_some_and(|s| s.contains("Firestone") && s.contains("仅供个人使用")));

        // 候选库能被加载器完整读进来，新原型能用自己的核心卡命中
        let mut db = ArchetypeDb::new();
        db.load_from_values(std::slice::from_ref(&d.library));
        assert_eq!(db.len(), 3);
        let hit = db
            .match_archetype(
                Some("HUNTER"),
                &["H1".into(), "H2".into()],
                "en",
                Some("36.8"),
            )
            .expect("新原型可命中");
        assert_eq!(hit.id, "face-hunter-cloud2");
        assert_eq!(hit.cloud_id, Some(2));
        assert_eq!(hit.cloud_key.as_deref(), Some("face-hunter"));
    }

    #[test]
    fn refresh_restamps_evidence_and_signature_cards() {
        let local = json!({
            "version": 3,
            "patch": "36.6",
            "archetypes": [
                {
                    "id": "druid-a", "klass": "DRUID", "name": { "zh": "甲", "en": "A" },
                    "cloudId": 1, "coreCards": ["D1", "D2", "N1"], "minMatches": 2
                },
                {
                    "id": "druid-b", "klass": "DRUID", "name": { "zh": "乙", "en": "B" },
                    "cloudId": 2, "coreCards": ["D5", "D6"], "minMatches": 2,
                    "evidencePatch": "36.0", "signatureCards": ["D5"]
                },
                {
                    "id": "mage-c", "klass": "MAGE", "name": { "zh": "丙", "en": "C" },
                    "cloudId": 30, "cloudIds": [3], "coreCards": ["M1", "M2"], "minMatches": 2
                },
                {
                    "id": "priest-old", "klass": "PRIEST", "name": { "zh": "丁", "en": "D" },
                    "cloudId": 9, "coreCards": ["P1", "P2"], "minMatches": 2,
                    "evidencePatch": "36.6", "signatureCards": ["P1"]
                }
            ]
        });
        let top = vec![
            cloud(1, "druid-a", 900.0),
            cloud(2, "druid-b", 800.0),
            cloud(3, "mage-c", 700.0),
        ];
        let no_cores = IndexMap::new();
        let ids = |list: &[&str]| list.iter().map(|s| (*s).to_string()).collect::<Vec<_>>();
        let lists = IndexMap::from([
            (1, ids(&["D1", "D2", "N1", "D5"])),
            (2, ids(&["D5", "D6"])),
            (3, ids(&["M1", "M2", "N1"])),
        ]);
        let stamp = |d: &ArchetypeRefreshDraft, i: usize| {
            let e = &d.library["archetypes"][i];
            (
                e.get("evidencePatch").cloned(),
                e.get("signatureCards").cloned(),
            )
        };
        let d = build_with_lists(&local, &top, &no_cores, &lists, &[], Some("36.8"));
        assert_eq!(
            stamp(&d, 0),
            (Some(json!("36.8")), Some(json!(["D1", "D2", "N1"]))),
            "别的职业也带的中立牌不影响"
        );
        assert_eq!(
            stamp(&d, 1),
            (Some(json!("36.8")), Some(json!(["D6"]))),
            "同职业别家牌表里也有的 D5 不算特征牌"
        );
        assert_eq!(
            stamp(&d, 2),
            (Some(json!("36.8")), Some(json!(["M1", "M2"]))),
            "同核变体的云端 id 也认"
        );
        assert_eq!(stamp(&d, 3), (None, None), "不在这次 top 里：清掉旧证据");
        assert!(d.library["_comment_refresh"]
            .as_str()
            .is_some_and(|s| s.contains("有当前证据的 3 个")));

        let partial = IndexMap::from([(1, ids(&["D1", "D2", "N1"])), (3, ids(&["M1", "M2"]))]);
        let d = build_with_lists(&local, &top, &no_cores, &partial, &[2], Some("36.8"));
        assert_eq!(
            stamp(&d, 0),
            (Some(json!("36.8")), None),
            "同职业有一份牌表没拉到：核对不了，不给特征牌"
        );
        assert_eq!(stamp(&d, 1), (Some(json!("36.8")), None));
        assert_eq!(
            stamp(&d, 2),
            (Some(json!("36.8")), Some(json!(["M1", "M2"])))
        );

        let d = build_with_lists(&local, &top, &no_cores, &lists, &[], None);
        for i in 0..4 {
            assert_eq!(
                stamp(&d, i),
                (None, None),
                "上游补丁号不可用：一律不算当前证据"
            );
        }
    }

    #[test]
    fn draft_id_tracks_library_content() {
        let local = local_lib();
        let top = vec![cloud(2, "face-hunter", 800.0)];
        let cores = IndexMap::from([(2, cands(&["H1", "H2"]))]);
        let a = build(&local, &top, &cores, &[]);
        let b = build(&local, &top, &cores, &[]);
        assert_eq!(a.draft_id, b.draft_id, "同样的输入同一个摘要");
        assert_eq!(a.draft_id, library_digest(&a.library));
        assert_eq!(a.draft_id.len(), 16);
        let cores2 = IndexMap::from([(2, cands(&["H1", "H2", "H3"]))]);
        let c = build(&local, &top, &cores2, &[]);
        assert_ne!(a.draft_id, c.draft_id, "内容变了摘要就变");
    }

    #[test]
    fn overlapping_cores_are_dropped_and_thin_drafts_skipped() {
        let local = local_lib();
        let top = vec![
            cloud(5, "tempo-druid", 700.0),
            cloud(6, "ramp-druid", 600.0),
            cloud(7, "big-mage", 400.0),
        ];
        let cores = IndexMap::from([
            // D1 / CORE_D2 与本地攻击德重叠 → 去掉，只剩 D8、D9
            (5, cands(&["D1", "CORE_D2", "D8", "D9"])),
            // D8 已被上一个新增占用，只剩 D10 一张 → 不收
            (6, cands(&["D8", "D10"])),
        ]);
        let d = build(&local, &top, &cores, &[7]);
        assert_eq!(d.additions.len(), 1);
        let add = &d.additions[0];
        assert_eq!(
            add.core_cards
                .iter()
                .map(|c| c.id.as_str())
                .collect::<Vec<_>>(),
            vec!["D8", "D9"]
        );
        assert_eq!(
            add.dropped_overlap,
            Some(vec!["D1".to_string(), "CORE_D2".into()])
        );
        let reasons: Vec<(i64, DraftSkipReason)> =
            d.skipped.iter().map(|s| (s.cloud_id, s.reason)).collect();
        assert_eq!(
            reasons,
            vec![(6, DraftSkipReason::Cores), (7, DraftSkipReason::Detail)]
        );
        assert_eq!(d.detail_failures, vec![7]);
    }

    #[test]
    fn empty_local_library_still_builds() {
        let top = vec![cloud(2, "face-hunter", 800.0)];
        let cores = IndexMap::from([(2, cands(&["H1", "H2"]))]);
        let d = build(&Value::Null, &top, &cores, &[]);
        assert_eq!(d.local_count, 0);
        assert_eq!(d.library["version"], json!(3));
        assert_eq!(d.library["archetypes"].as_array().map(Vec::len), Some(1));
        assert_eq!(d.library["_basePatch"], Value::Null);
    }

    #[test]
    fn ids_never_collide() {
        let mut taken: IndexSet<String> = ["face-hunter-cloud2".to_string()].into_iter().collect();
        assert_eq!(
            unique_id("Face Hunter", 2, &mut taken),
            "face-hunter-cloud2-2"
        );
        assert_eq!(unique_id("!!!", 9, &mut taken), "cloud9");
        assert_eq!(humanize_archetype_name("attack-druid", 1), "Attack Druid");
        assert_eq!(humanize_archetype_name("--", 4), "Cloud #4");
    }

    #[test]
    fn source_order_prefers_user_except_stale_refresh() {
        let bundled = json!({ "patch": "37.2", "archetypes": [] });
        let manual = json!({ "patch": "36.0", "archetypes": [] });
        let order = order_archetype_sources(Some(manual.clone()), Some(bundled.clone()));
        assert_eq!(
            order.iter().map(|(o, _)| *o).collect::<Vec<_>>(),
            vec![ArchetypeOrigin::User, ArchetypeOrigin::Bundled],
            "手工放的用户库照旧优先（R2）"
        );
        let refreshed_old =
            json!({ "patch": "36.8", "_source": REFRESH_SOURCE_MARK, "archetypes": [] });
        let order = order_archetype_sources(Some(refreshed_old), Some(bundled.clone()));
        assert_eq!(
            order.iter().map(|(o, _)| *o).collect::<Vec<_>>(),
            vec![ArchetypeOrigin::Bundled, ArchetypeOrigin::Refreshed],
            "应用升级带来更新的内置库：不被旧刷新文件遮住"
        );
        let refreshed_new =
            json!({ "patch": "37.2", "_source": REFRESH_SOURCE_MARK, "archetypes": [] });
        let order = order_archetype_sources(Some(refreshed_new), Some(bundled.clone()));
        assert_eq!(
            order[0].0,
            ArchetypeOrigin::Refreshed,
            "同补丁：刷新结果优先"
        );
        let order = order_archetype_sources(None, Some(bundled));
        assert_eq!(order.len(), 1);
        assert_eq!(order[0].0, ArchetypeOrigin::Bundled);
        assert!(order_archetype_sources(None, None).is_empty());
    }
}
