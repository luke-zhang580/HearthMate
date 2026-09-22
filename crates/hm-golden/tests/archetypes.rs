//! 内置原型库对拍（W1-cards-cloud）。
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

use hm_data::archetypes::db::{
    archetype_card_id, archetype_card_weight, archetype_patch_number, is_valid_archetype,
    Archetype, ArchetypeDb, ARCHETYPE_CONFIDENCE_GATE, SINGLE_HIT_MIN_WEIGHT,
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

/// 读 `data/archetypes.json` 原文；缺失时返回 `None`（skip 而不是红）。
fn raw_file() -> Option<Value> {
    let path = data_file();
    if !path.is_file() {
        println!("skip: {} 不存在", path.display());
        return None;
    }
    Some(
        serde_json::from_str(&std::fs::read_to_string(&path).expect("读 archetypes.json 失败"))
            .expect("解析 archetypes.json 失败"),
    )
}

fn builtin_archetypes() -> Option<(Vec<Archetype>, Value)> {
    let raw = raw_file()?;
    let list = raw
        .get("archetypes")
        .and_then(Value::as_array)
        .expect("data/archetypes.json 应含 archetypes 数组");
    let parsed: Vec<Archetype> = list
        .iter()
        .map(|v| serde_json::from_value(v.clone()).expect("原型条目结构非法"))
        .collect();
    Some((parsed, raw))
}

fn loaded_db() -> Option<ArchetypeDb> {
    let raw = raw_file()?;
    let mut db = ArchetypeDb::new();
    db.load_from_values(std::slice::from_ref(&raw));
    Some(db)
}

fn core_ids(a: &Archetype) -> Vec<String> {
    a.core_cards
        .iter()
        .map(|e| archetype_card_id(e).to_string())
        .collect()
}

#[test]
fn builtin_file_is_structurally_valid() {
    let Some((list, raw)) = builtin_archetypes() else {
        return;
    };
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
    let Some((list, _)) = builtin_archetypes() else {
        return;
    };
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
    let (Some((list, _)), Some(db)) = (builtin_archetypes(), loaded_db()) else {
        return;
    };
    for a in &list {
        let played = core_ids(a);
        let hit = db
            .match_archetype(Some(&a.klass), &played, "zh")
            .unwrap_or_else(|| panic!("{}: 打出全部核心卡应命中", a.id));
        assert_eq!(
            hit.name, a.name.zh,
            "{}: 应命中自身而非同职业其他原型",
            a.id
        );
        assert_eq!(hit.matched_count, a.core_cards.len() as i64, "{}", a.id);
        assert!(
            hit.confidence >= ARCHETYPE_CONFIDENCE_GATE,
            "{}: 全核心命中应过门槛（{}）",
            a.id,
            hit.confidence
        );
        assert!(
            !hit.ambiguous,
            "{}: 全核心命中不应歧义（同职业核心卡互不相交）",
            a.id
        );
        // 英文名同样可取
        let en = db
            .match_archetype(Some(&a.klass), &played, "en")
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
    let (Some((list, _)), Some(db)) = (builtin_archetypes(), loaded_db()) else {
        return;
    };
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
                .match_archetype(Some(&a.klass), &[first], "zh")
                .unwrap_or_else(|| panic!("{}: 任务卡单卡应立即判定", a.id));
            assert_eq!(hit.name, a.name.zh);
            assert!(hit.confidence >= ARCHETYPE_CONFIDENCE_GATE);
        } else {
            // P1-10 的核心诉求回归锁：常规原型打出 1 张核心卡不得出结论
            assert!(
                db.match_archetype(Some(&a.klass), &[first], "zh").is_none(),
                "{}: 单张核心卡不应触发原型判定",
                a.id
            );
        }
    }
}

#[test]
fn quest_exclude_card_suppresses_sibling() {
    let (Some((list, _)), Some(db)) = (builtin_archetypes(), loaded_db()) else {
        return;
    };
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
    // 伙伴猎全核心 + 任务卡：负信号把伙伴猎压到门槛之下，任务猎无歧义胜出
    let mut played = core_ids(face);
    played.push(quest_card);
    let hit = db
        .match_archetype(Some("HUNTER"), &played, "zh")
        .expect("应命中");
    assert_eq!(hit.name, quest.name.zh);
    assert!(!hit.ambiguous);
}

#[test]
fn core_prefix_normalization_on_real_data() {
    let (Some((list, _)), Some(db)) = (builtin_archetypes(), loaded_db()) else {
        return;
    };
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
        .match_archetype(Some(&face.klass), &flipped, "en")
        .expect("CORE_ 翻转后仍应命中");
    assert_eq!(hit.name, face.name.en);
}

#[test]
fn same_class_core_cards_are_disjoint() {
    let Some((list, _)) = builtin_archetypes() else {
        return;
    };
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
    let (Some(db), Some(raw)) = (loaded_db(), raw_file()) else {
        return;
    };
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
