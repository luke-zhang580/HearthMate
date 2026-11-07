//! 内置原型库对拍。
//!
//! 重放 `archive/electron-ts:src/main/test/archetypes.test.ts` 里「内置数据」那一组断言的**语义**，
//! 数据源是仓库里的 `data/archetypes.json` 本体（不另造夹具——人工策展的那份文件
//! 就是金标，复制一份只会漂移）。覆盖：
//!
//! | TS 测试 | 本文件 |
//! | --- | --- |
//! | 「结构合法、id 唯一、字段完整（v3 格式）」 | [`builtin_file_is_structurally_valid`] |
//! | 「已是 2026 环境数据，不再包含经典系列卡」 | [`builtin_has_no_classic_cards`] |
//! | 「每个原型用自身核心卡即可被 match 命中且过置信门槛」 | [`every_archetype_matches_its_own_core_cards`] |
//! | 「任务原型单卡权重≥3 可单卡判定，其余原型单卡不误标」 | [`single_card_only_concludes_for_quest_archetypes`] |
//! | 「任务卡负信号压制同职业兄弟原型」 | [`quest_exclude_card_suppresses_sibling`] |
//! | 「CORE_ 前缀归一化对真实数据生效」 | [`core_prefix_normalization_on_real_data`] |
//! | 「同职业各原型 coreCards 互不相交（归一化后）」 | [`same_class_core_cards_are_disjoint`] |
//! | 「D12 内置带机读补丁号，与散文注释一致」 | [`builtin_patch_tag_matches_comment`] |
//!
//! 打分类断言（前四条）只看门槛：给每个条目临时补上当前证据、全部核心牌当特征牌再判。
//! 叫名字的口径由后几条锁住：证据字段能由云端证据文件重算出来、热门卡组任何时刻都不叫错名字。

use hm_data::archetypes::db::{
    archetype_card_id, archetype_card_weight, archetype_patch_number, is_valid_archetype,
    Archetype, ArchetypeDb, SINGLE_HIT_MIN_WEIGHT,
};
use hm_data::archetypes::normalize_card_id;
use indexmap::{IndexMap, IndexSet};
use serde_json::Value;
use std::path::PathBuf;

const KNOWN_CLASSES: [&str; 11] = [
    "MAGE",
    "HUNTER",
    "WARRIOR",
    "WARLOCK",
    "PALADIN",
    "ROGUE",
    "DRUID",
    "PRIEST",
    "SHAMAN",
    "DEMONHUNTER",
    "DEATHKNIGHT",
];

fn data_file() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("data")
        .join("archetypes.json")
}

/// 读 `data/archetypes.json` 原文；随仓库入库，缺失即失败（C3-01：不再 skip 成通过）。
fn raw_file() -> Value {
    let path = data_file();
    hm_golden::require_file(&path);
    serde_json::from_str(&std::fs::read_to_string(&path).expect("读 archetypes.json 失败"))
        .expect("解析 archetypes.json 失败")
}

fn builtin_archetypes() -> (Vec<Archetype>, Value) {
    let raw = raw_file();
    let list = raw
        .get("archetypes")
        .and_then(Value::as_array)
        .expect("data/archetypes.json 应含 archetypes 数组");
    let parsed: Vec<Archetype> = list
        .iter()
        .map(|v| serde_json::from_value(v.clone()).expect("原型条目结构非法"))
        .collect();
    (parsed, raw)
}

fn loaded_db() -> ArchetypeDb {
    let raw = raw_file();
    let mut db = ArchetypeDb::new();
    db.load_from_values_indexed(std::slice::from_ref(&raw));
    db
}

/// 原型库标注的补丁号（当作当前补丁）。
fn library_patch() -> String {
    raw_file()["patch"]
        .as_str()
        .expect("patch 必须是字符串")
        .to_owned()
}

/// 每个条目都当作有当前证据、全部核心牌都是特征牌：只测打分门槛。
fn all_current_db() -> ArchetypeDb {
    let mut raw = raw_file();
    let patch = raw["patch"].clone();
    for a in raw["archetypes"].as_array_mut().expect("archetypes") {
        let core: Vec<Value> = a["coreCards"]
            .as_array()
            .expect("coreCards")
            .iter()
            .map(|c| c.as_str().map_or_else(|| c["id"].clone(), Value::from))
            .collect();
        a["evidencePatch"] = patch.clone();
        a["signatureCards"] = Value::Array(core);
    }
    let mut db = ArchetypeDb::new();
    db.load_from_values_indexed(std::slice::from_ref(&raw));
    db
}

fn core_ids(a: &Archetype) -> Vec<String> {
    a.core_cards
        .iter()
        .map(|e| archetype_card_id(e).to_string())
        .collect()
}

#[test]
fn builtin_file_is_structurally_valid() {
    let (list, raw) = builtin_archetypes();
    assert!(
        list.len() >= 12,
        "原型数应覆盖主流环境，实际 {}",
        list.len()
    );
    let ids: IndexSet<&str> = list.iter().map(|a| a.id.as_str()).collect();
    assert_eq!(ids.len(), list.len(), "id 应唯一");
    let id_ok =
        |c: &str| !c.is_empty() && c.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '_');
    for (a, value) in list
        .iter()
        .zip(raw["archetypes"].as_array().expect("archetypes"))
    {
        assert!(
            is_valid_archetype(value),
            "{}：加载器校验不过（会被整条丢弃）",
            a.id
        );
        assert!(
            KNOWN_CLASSES.contains(&a.klass.as_str()),
            "{}: 未知职业码 {}",
            a.id,
            a.klass
        );
        assert!(
            !a.name.zh.is_empty() && !a.name.en.is_empty(),
            "{}: name.zh/en 必填",
            a.id
        );
        assert!(!a.core_cards.is_empty(), "{}: coreCards 非空", a.id);
        for entry in &a.core_cards {
            let card_id = archetype_card_id(entry);
            assert!(id_ok(card_id), "{}: 核心卡 id 非法 {card_id}", a.id);
            let w = archetype_card_weight(entry);
            // 内置数据保守标注：权重只允许整数 1–3（加载器上限 10 留给用户覆盖实验）
            assert!(
                w.fract() == 0.0 && (1.0..=3.0).contains(&w),
                "{}: 权重越界 {card_id}={w}",
                a.id
            );
        }
        assert!(
            a.min_matches >= 1 && a.min_matches <= a.core_cards.len() as i64,
            "{}: minMatches 取值非法",
            a.id
        );
        if let Some(exclude) = &a.exclude_cards {
            assert!(!exclude.is_empty(), "{}: excludeCards 空数组无意义", a.id);
            let own: IndexSet<&str> = a
                .core_cards
                .iter()
                .map(|e| normalize_card_id(archetype_card_id(e)))
                .collect();
            for ex in exclude {
                assert!(id_ok(ex), "{}: excludeCards id 非法 {ex}", a.id);
                assert!(
                    !own.contains(normalize_card_id(ex)),
                    "{}: excludeCards 不得与自身核心卡相交（{ex}）",
                    a.id
                );
            }
        }
    }
}

#[test]
fn builtin_has_no_classic_cards() {
    let (list, _) = builtin_archetypes();
    // TS：/^(?:CORE_)?(?:EX1|CS1|CS2|NEW1)_/
    let classic = |c: &str| {
        let base = c.strip_prefix("CORE_").unwrap_or(c);
        ["EX1_", "CS1_", "CS2_", "NEW1_"]
            .iter()
            .any(|p| base.starts_with(p))
    };
    for a in &list {
        for c in core_ids(&a.clone())
            .into_iter()
            .chain(a.exclude_cards.clone().unwrap_or_default())
        {
            assert!(
                !classic(&c),
                "{}: 仍引用经典卡 {c}（对 2026 天梯恒不命中）",
                a.id
            );
        }
    }
}

#[test]
fn every_archetype_matches_its_own_core_cards() {
    let (list, _) = builtin_archetypes();
    let db = all_current_db();
    let patch = library_patch();
    for a in &list {
        let played = core_ids(a);
        let hit = db
            .match_archetype(Some(&a.klass), &played, "zh", Some(&patch))
            .unwrap_or_else(|| {
                panic!(
                    "{}: 打出全部核心卡应命中（同职业核心卡互不相交，不会有第二个原型过门槛）",
                    a.id
                )
            });
        assert_eq!(
            hit.name, a.name.zh,
            "{}: 应命中自身而非同职业其他原型",
            a.id
        );
        assert_eq!(hit.matched_count, a.core_cards.len() as i64, "{}", a.id);
        // 英文名同样可取
        let en = db
            .match_archetype(Some(&a.klass), &played, "en", Some(&patch))
            .unwrap_or_else(|| panic!("{}: en 分支应命中", a.id));
        assert_eq!(en.name, a.name.en);
        // core 明细里每一张都应标 seen
        assert!(
            en.core.as_ref().expect("core").iter().all(|c| c.seen),
            "{}: 全核心命中时 core 明细应全部 seen",
            a.id
        );
    }
}

#[test]
fn single_card_only_concludes_for_quest_archetypes() {
    let (list, _) = builtin_archetypes();
    let db = all_current_db();
    let patch = library_patch();
    for a in &list {
        let first = archetype_card_id(&a.core_cards[0]).to_string();
        if a.min_matches == 1 {
            // 单卡原型（任务猎 / 任务法 / 任务牧）：该卡必须是高权重独占签名
            assert_eq!(
                a.core_cards.len(),
                1,
                "{}: minMatches:1 原型应只有唯一信号卡",
                a.id
            );
            assert!(
                archetype_card_weight(&a.core_cards[0]) >= SINGLE_HIT_MIN_WEIGHT,
                "{}: 单卡原型的信号卡权重须 ≥ {SINGLE_HIT_MIN_WEIGHT}",
                a.id
            );
            let hit = db
                .match_archetype(Some(&a.klass), &[first], "zh", Some(&patch))
                .unwrap_or_else(|| panic!("{}: 任务卡单卡应立即判定", a.id));
            assert_eq!(hit.name, a.name.zh);
        } else {
            // P1-10 的核心诉求回归锁：常规原型打出 1 张核心卡不得出结论
            assert!(
                db.match_archetype(Some(&a.klass), &[first], "zh", Some(&patch))
                    .is_none(),
                "{}: 单张核心卡不应触发原型判定",
                a.id
            );
        }
    }
}

#[test]
fn quest_exclude_card_suppresses_sibling() {
    let (list, _) = builtin_archetypes();
    let db = all_current_db();
    let patch = library_patch();
    let face = list
        .iter()
        .find(|a| a.id.starts_with("hunter-companion"))
        .expect("应存在伙伴猎原型");
    let quest = list
        .iter()
        .find(|a| a.id.starts_with("hunter-quest"))
        .expect("应存在任务猎原型");
    let quest_card = archetype_card_id(&quest.core_cards[0]).to_string();
    assert_eq!(
        face.exclude_cards.as_deref(),
        Some([quest_card.clone()].as_slice()),
        "伙伴猎的负信号应正好是任务猎的信号卡"
    );
    // 先出任务卡、再出伙伴猎全核心：负信号把伙伴猎压到门槛之下，任务猎胜出
    let mut played = vec![quest_card.clone()];
    played.extend(core_ids(face));
    let hit = db
        .match_archetype(Some("HUNTER"), &played, "zh", Some(&patch))
        .expect("应命中");
    assert_eq!(hit.name, quest.name.zh);
    // 先叫出了伙伴猎、后出任务卡：撤下，不改叫任务猎
    let mut played = core_ids(face);
    played.push(quest_card);
    assert!(db
        .match_archetype(Some("HUNTER"), &played, "zh", Some(&patch))
        .is_none());
}

#[test]
fn core_prefix_normalization_on_real_data() {
    let (list, _) = builtin_archetypes();
    let db = all_current_db();
    let face = list
        .iter()
        .find(|a| a.id.starts_with("hunter-companion"))
        .expect("应存在伙伴猎原型（核心含 CORE_ 前缀卡）");
    // 打出的 id 统一翻转 CORE_ 前缀（有则去、无则加），仍应命中同一原型
    let flipped: Vec<String> = core_ids(face)
        .into_iter()
        .map(|c| {
            c.strip_prefix("CORE_")
                .map_or_else(|| format!("CORE_{c}"), str::to_owned)
        })
        .collect();
    let hit = db
        .match_archetype(Some(&face.klass), &flipped, "en", Some(&library_patch()))
        .expect("CORE_ 翻转后仍应命中");
    assert_eq!(hit.name, face.name.en);
}

#[test]
fn same_class_core_cards_are_disjoint() {
    let (list, _) = builtin_archetypes();
    let mut by_class: IndexMap<&str, Vec<&Archetype>> = IndexMap::new();
    for a in &list {
        by_class.entry(a.klass.as_str()).or_default().push(a);
    }
    for (klass, archetypes) in by_class {
        let mut seen: IndexMap<String, &str> = IndexMap::new();
        for a in archetypes {
            for entry in &a.core_cards {
                let key = normalize_card_id(archetype_card_id(entry)).to_string();
                if let Some(owner) = seen.get(&key) {
                    panic!("{klass}: 核心卡 {key} 同时属于 {owner} 与 {}", a.id);
                }
                seen.insert(key, &a.id);
            }
        }
    }
}

#[test]
fn builtin_patch_tag_matches_comment() {
    let db = loaded_db();
    let raw = raw_file();
    let patch = raw["patch"].as_str().expect("patch 必须是字符串");
    assert_eq!(db.patch_tag(), Some(patch));
    assert!(
        archetype_patch_number(Some(patch)).is_some(),
        "patch 必须能解析成数字"
    );
    let comment = raw["_comment"].as_str().unwrap_or("");
    assert!(
        comment.contains(patch),
        "机读补丁号须与 _comment 里的说法一致（patch={patch}）"
    );
    // D12：只比主版本，小版本翻篇不算过期；构建号不下结论
    assert!(!db.is_stale(Some(patch)));
    assert!(!db.is_stale(Some("251952")), "客户端构建号不是版本串");
    let next_major = archetype_patch_number(Some(patch)).expect("patch") / 100 + 1;
    assert!(
        db.is_stale(Some(&format!("{next_major}.0"))),
        "主版本翻篇应判过期"
    );
}

/// IR-G3-01：Firestone 构筑原型概览快照里的 `archetypeStats[].id → name`（standard / legend-diamond /
/// last-patch，2026-09-19 `npm run refresh-archetypes` 草稿，本地原型库 36.6 据此整理）。
///
/// 云端胜率表（`cloud.archetypes`）以这个 `name`（Firestone slug）为键；本地原型的显示名是
/// 中文 / 英文俗名，按显示名查只有英文 21/28 对得上、中文 0/28。
const CLOUD_OVERVIEW_SNAPSHOT: [(i64, &str); 32] = [
    (42204, "attack-druid"),
    (984, "dragon-warrior"),
    (815, "quest-priest"),
    (41148, "xl-rafaamlock"),
    (42505, "sneaky-harold-rogue"),
    (41865, "harold-warlock"),
    (898, "thief-priest"),
    (665, "control-priest"),
    (42506, "dragon-pirate-warrior"),
    (750, "pirate-warrior"),
    (42096, "leyline-mage"),
    (42166, "void-soul-dh"),
    (41851, "harold-rogue"),
    (42200, "ayaya-rogue"),
    (41854, "bbu-harold-dk"),
    (42470, "raza-dh"),
    (42162, "zee-shaman"),
    (41853, "harold-shaman"),
    (40968, "buu-egg-dk"),
    (3658, "unholy-dk"),
    (637, "pure-paladin"),
    (41151, "divergence-warlock"),
    (733, "burn-mage"),
    (42161, "mug-shaman"),
    (741, "quest-mage"),
    (756, "quest-warrior"),
    (42547, "drake-warlock"),
    (41856, "harold-warrior"),
    (42165, "two-bit-rogue"),
    (41306, "azshara-druid"),
    (666, "demon-warlock"),
    (42095, "companion-hunter"),
];

/// IR-G3-01：内置原型每条都带云端键 `cloudName`（Firestone 原型名），与 `cloudId` 在概览快照里对得上；
/// 云端没有对应的（没有 `cloudId`）显式写空串。另拿 4E 的真实环境卡组样本
/// （`fixtures/cloud/constructed-decks-sample.json` 的 `archetypeId → archetypeName`）交叉核对。
#[test]
fn every_builtin_archetype_has_a_resolvable_cloud_key() {
    let raw = raw_file();
    let list = raw["archetypes"].as_array().expect("archetypes");
    let current: Value = serde_json::from_str(include_str!(
        "../../../fixtures/cloud/archetypes-37.0-overview.json"
    ))
    .expect("current cloud evidence");
    let mut snapshot: IndexMap<i64, &str> = CLOUD_OVERVIEW_SNAPSHOT.into_iter().collect();
    assert_eq!(
        snapshot.len(),
        CLOUD_OVERVIEW_SNAPSHOT.len(),
        "快照 id 不重复"
    );
    for row in current["archetypes"].as_array().expect("archetypes") {
        snapshot.insert(
            row["cloudId"].as_i64().expect("cloud id"),
            row["cloudName"].as_str().expect("cloud name"),
        );
    }
    let decks_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/cloud/constructed-decks-sample.json");
    hm_golden::require_file(&decks_path);
    let decks: Value =
        serde_json::from_str(&std::fs::read_to_string(&decks_path).expect("读环境卡组样本"))
            .expect("解析环境卡组样本");
    let mut sample: IndexMap<i64, String> = IndexMap::new();
    for d in decks["deckStats"].as_array().expect("deckStats") {
        if let (Some(id), Some(name)) = (d["archetypeId"].as_i64(), d["archetypeName"].as_str()) {
            sample.insert(id, name.to_string());
        }
    }
    assert!(!sample.is_empty(), "样本里应有 archetypeId → archetypeName");
    for (id, name) in &sample {
        if let Some(snap) = snapshot.get(id) {
            assert_eq!(
                snap, name,
                "快照与环境卡组样本对同一云端 id {id} 的名字不一致"
            );
        }
    }

    let mut with_cloud = 0;
    for v in list {
        let id = v["id"].as_str().unwrap_or("?");
        let key = v
            .get("cloudName")
            .and_then(Value::as_str)
            .unwrap_or_else(|| {
                panic!("{id}：缺 cloudName（Firestone 原型名；云端没有对应写空串）")
            });
        match v.get("cloudId").and_then(Value::as_i64) {
            Some(cloud_id) => {
                assert_eq!(
                    Some(key),
                    snapshot.get(&cloud_id).copied(),
                    "{id}：cloudId {cloud_id} 在概览快照里的名字"
                );
                with_cloud += 1;
            }
            None => assert_eq!(
                key, "",
                "{id}：没有 cloudId 就显式标注「无云端对应」（空串）"
            ),
        }
    }
    assert!(with_cloud >= 20, "带云端键的原型只有 {with_cloud} 条");
}

#[test]
fn current_cloud_leaders_are_covered_and_new_signatures_have_source_evidence() {
    let evidence: Value = serde_json::from_str(include_str!(
        "../../../fixtures/cloud/archetypes-37.0-overview.json"
    ))
    .expect("cloud evidence");
    let raw = raw_file();
    assert_eq!(raw["patch"], evidence["patch"]);
    let list = raw["archetypes"].as_array().expect("library");
    let rows = evidence["archetypes"].as_array().expect("cloud leaders");
    assert_eq!(rows.len(), 24);
    let cloud: Vec<hm_data::archetypes::refresh::CloudArchetypeRow> = rows
        .iter()
        .map(|row| hm_data::archetypes::refresh::CloudArchetypeRow {
            id: row["cloudId"].as_i64().expect("cloudId"),
            name: row["cloudName"].as_str().expect("cloudName").to_owned(),
            total_games: row["totalGames"].as_f64().expect("totalGames"),
            winrate: None,
        })
        .collect();
    let diff = hm_data::archetypes::refresh::diff_archetypes(
        &hm_data::archetypes::refresh::local_archetypes_lite(&raw),
        &cloud,
        |_| true,
        None,
    );
    assert!(
        diff.missing_locally.is_empty(),
        "刷新时不应重复提出已合并的变体"
    );
    for row in rows {
        let target = list
            .iter()
            .find(|a| a["id"] == row["expectedArchetype"])
            .expect("每个热门原型有本地识别体系");
        assert_eq!(target["klass"], row["klass"]);
        let cloud_id = &row["cloudId"];
        assert!(
            target["cloudId"] == *cloud_id
                || target["cloudIds"]
                    .as_array()
                    .is_some_and(|ids| ids.contains(cloud_id))
        );
    }
    for a in list
        .iter()
        .filter(|a| a["id"].as_str().is_some_and(|id| id.ends_with("-2610")))
    {
        for core in a["coreCards"].as_array().expect("coreCards") {
            let id = core
                .as_str()
                .or_else(|| core["id"].as_str())
                .expect("card id");
            assert!(
                rows.iter()
                    .filter(|r| r["expectedArchetype"] == a["id"])
                    .any(|r| r["coreCards"]
                        .as_array()
                        .expect("source core")
                        .iter()
                        .any(|c| c.as_str() == Some(id))),
                "{} 核心卡 {id} 缺云端来源",
                a["id"]
            );
        }
    }
}

fn cloud_evidence() -> Value {
    serde_json::from_str(include_str!(
        "../../../fixtures/cloud/archetypes-37.0-overview.json"
    ))
    .expect("cloud evidence")
}

fn card_list(row: &Value) -> Vec<String> {
    row["coreCards"]
        .as_array()
        .expect("coreCards")
        .iter()
        .map(|c| c.as_str().expect("card id").to_owned())
        .collect()
}

/// 随包库的 `evidencePatch` / `signatureCards` 不是手填的：拿云端证据文件走一遍应用内刷新的重算，
/// 结果必须与随包库逐条相同。
#[test]
fn evidence_fields_are_reproducible_from_the_stored_cloud_evidence() {
    use hm_data::archetypes::draft::{build_refresh_draft, CardLookup, DraftSlice, RefreshInput};
    use hm_data::archetypes::refresh::CloudArchetypeRow;
    let evidence = cloud_evidence();
    let raw = raw_file();
    let rows = evidence["archetypes"].as_array().expect("rows");
    let top: Vec<CloudArchetypeRow> = rows
        .iter()
        .map(|r| CloudArchetypeRow {
            id: r["cloudId"].as_i64().expect("cloudId"),
            name: r["cloudName"].as_str().expect("cloudName").to_owned(),
            total_games: r["totalGames"].as_f64().expect("totalGames"),
            winrate: None,
        })
        .collect();
    let lists: IndexMap<i64, Vec<String>> = rows
        .iter()
        .map(|r| (r["cloudId"].as_i64().expect("cloudId"), card_list(r)))
        .collect();
    let exists = |_: &str| true;
    let class_of = |_: &str| None;
    let name_of = |_: &str| None;
    let draft = build_refresh_draft(
        &RefreshInput {
            local_json: &raw,
            cloud_top: &top,
            cloud_cores: &IndexMap::new(),
            cloud_lists: &lists,
            detail_failures: &[],
            slice: &DraftSlice::default(),
            upstream_patch: raw["patch"].as_str(),
            generated_at: 0,
            generated_label: "",
        },
        &CardLookup {
            exists: &exists,
            class_of: &class_of,
            name_of: &name_of,
        },
    );
    assert!(draft.additions.is_empty(), "热门原型都已收录");
    let restamped = draft.library["archetypes"].as_array().expect("archetypes");
    let shipped = raw["archetypes"].as_array().expect("archetypes");
    assert_eq!(restamped.len(), shipped.len());
    let mut current = 0;
    for (a, b) in shipped.iter().zip(restamped) {
        for key in ["evidencePatch", "signatureCards"] {
            assert_eq!(a.get(key), b.get(key), "{}：{key}", a["id"]);
        }
        current += usize::from(a.get("evidencePatch").is_some());
    }
    assert_eq!(current, 19, "37.0 热门前 24 对应的本地原型数");
}

/// 37.0 热门卡组（代表牌表按原顺序、倒序逐张打出）：任何时刻要么不叫名字，要么叫对；
/// 云端「龙战」整副牌表叫龙战，不再被叫成龙海盗战。
#[test]
fn current_decks_are_named_correctly_or_not_at_all() {
    let db = loaded_db();
    let patch = library_patch();
    let mut unnamed: Vec<String> = Vec::new();
    for row in cloud_evidence()["archetypes"].as_array().expect("rows") {
        let name = row["cloudName"].as_str().expect("cloudName");
        let expected = row["expectedArchetype"].as_str().expect("target");
        let klass = row["klass"].as_str();
        let forward = card_list(row);
        let backward: Vec<String> = forward.iter().rev().cloned().collect();
        for order in [&forward, &backward] {
            for k in 1..=order.len() {
                if let Some(hit) = db.match_archetype(klass, &order[..k], "en", Some(&patch)) {
                    assert_eq!(hit.id, expected, "{name}：打出前 {k} 张时叫错");
                }
            }
        }
        if db
            .match_archetype(klass, &forward, "en", Some(&patch))
            .is_none()
        {
            unnamed.push(name.to_owned());
        }
    }
    assert_eq!(
        unnamed,
        [
            "cthun-warlock",
            "pure-paladin",
            "harold-cthun-warlock",
            "holy-paladin",
            "xl-rafaamlock",
        ],
        "这几副和同职业另一个热门原型共用核心牌（颅骨术的核心牌全在克苏恩术牌表里，纯正骑与神圣骑互相共用），\
         或自己没有特征牌：宁可不叫"
    );
    let dragon = cloud_evidence()["archetypes"]
        .as_array()
        .expect("rows")
        .iter()
        .find(|r| r["cloudName"] == "dragon-warrior")
        .map(card_list)
        .expect("龙战");
    assert_eq!(
        db.match_archetype(Some("WARRIOR"), &dragon, "zh", Some(&patch))
            .map(|m| m.name)
            .as_deref(),
        Some("龙战")
    );
}

/// 没有当前证据的旧条目：打满全部核心牌也不叫名字。
#[test]
fn entries_without_current_evidence_never_name() {
    let (list, _) = builtin_archetypes();
    let db = loaded_db();
    let patch = library_patch();
    let mut old = 0;
    for a in list.iter().filter(|a| a.evidence_patch.is_none()) {
        old += 1;
        assert!(
            db.match_archetype(Some(&a.klass), &core_ids(a), "zh", Some(&patch))
                .is_none(),
            "{}",
            a.id
        );
    }
    assert_eq!(old, 21);
}
