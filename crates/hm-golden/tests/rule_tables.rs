//! 规则表逐表校验。
//!
//! 没有这一组校验时，`data/rules/*.json` 改卡、改 id、拼错 id、写错卡文语义都不会有任何测试红
//! （`tests/rules.rs` 只拿规则表跟它自己的旧快照比）。本文件：
//!
//! * 夹具 `fixtures/rules/rule-cards.json`：HearthstoneJSON enUS `cards.json` 的子集。只收
//!   [`RuleSet::rule_tables`] 引用到的 id（外加全部可收藏奥秘），带 `text` / `mechanics` /
//!   `referencedTags` / `set`，由 `cargo xtask build-rule-fixture` 生成；
//! * 逐表对 [`RuleExpect`] 求值（类型 / 机制 / 系列 / 名称 / 卡文）；
//! * 覆盖检查：标准与竞技场卡池里每张可收藏奥秘都必须在触发表（⊇ 仅手动表）里——
//!   卡池取**生产卡库**（hm-data 读随包 enUS 快照）的 `secrets_of_class_with`，与奥秘助手
//!   候选池同一口径，新系列进池而规则表没跟上会在这里红。
//!
//! 表里新增一个夹具没有的 id 会报警：先对着 HSJSON 核实，再重跑生成脚本。

use std::collections::BTreeSet;
use std::path::PathBuf;

use hm_contract::repo_root;
use hm_core::rules::gen_pool::{GenPoolFilter, GenPoolSource};
use hm_core::rules::meta::{RuleExpect, RuleTable};
use hm_core::rules::RuleSet;
use hm_golden::checked_rules as rules;
use indexmap::IndexMap;
use regex::Regex;
use serde::Deserialize;

/// 夹具里的一张卡（字段口径同 HSJSON，`text` 已去掉排版标记）。
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RuleCard {
    id: String,
    name: String,
    #[serde(rename = "type")]
    card_type: String,
    #[serde(default)]
    mechanics: Vec<String>,
    #[serde(default)]
    referenced_tags: Vec<String>,
    #[serde(default)]
    set: Option<String>,
    #[serde(default)]
    collectible: bool,
    #[serde(default)]
    text: Option<String>,
}

#[derive(Debug, Deserialize)]
struct Fixture {
    cards: Vec<RuleCard>,
}

fn fixture_path() -> PathBuf {
    repo_root!()
        .join("fixtures")
        .join("rules")
        .join("rule-cards.json")
}

fn fixture() -> IndexMap<String, RuleCard> {
    let text = std::fs::read_to_string(fixture_path()).expect("读 fixtures/rules/rule-cards.json");
    let doc: Fixture = serde_json::from_str(&text).expect("rule-cards.json 不是合法夹具");
    doc.cards.into_iter().map(|c| (c.id.clone(), c)).collect()
}

fn tables(set: &RuleSet) -> Vec<RuleTable> {
    let (ok, bad) = set.rule_tables_checked();
    assert!(bad.is_empty(), "规则表登记失败：{bad:?}");
    ok
}

/// 全部表引用的 id（去重、排序）——夹具生成脚本的输入。
fn all_rule_card_ids(tables: &[RuleTable]) -> BTreeSet<String> {
    tables.iter().flat_map(|t| t.ids.iter().cloned()).collect()
}

fn is_collectible_secret(c: &RuleCard) -> bool {
    c.collectible && c.card_type == "SPELL" && c.mechanics.iter().any(|m| m == "SECRET")
}

fn re(pattern: &str) -> Regex {
    Regex::new(pattern).unwrap_or_else(|e| panic!("非法正则 {pattern}: {e}"))
}

/// 夹具生成脚本用：设置了 `HM_RULE_IDS_OUT` 时把表内 id 写成 JSON 数组，否则什么都不做。
///
/// `cargo xtask build-rule-fixture` 先跑这一条拿到 id 列表，再按 HSJSON 抽夹具——
/// 「哪些 id 属于规则表」只在 Rust 这一处定义，脚本不再手抄一遍各表的 JSON 结构。
#[test]
fn dump_rule_card_ids_for_fixture_script() {
    let Some(out) = std::env::var_os("HM_RULE_IDS_OUT") else {
        return;
    };
    let ids: Vec<String> = all_rule_card_ids(&tables(&rules())).into_iter().collect();
    std::fs::write(
        &out,
        serde_json::to_string(&ids).expect("序列化 id 列表不应失败"),
    )
    .expect("写 HM_RULE_IDS_OUT");
}

#[test]
fn every_table_is_registered_with_src_and_date() {
    let tables = tables(&rules());
    let mut names = BTreeSet::new();
    for t in &tables {
        assert!(!t.src.is_empty(), "{} 缺 src", t.name);
        assert!(
            re(r"^\d{4}-\d{2}-\d{2}$").is_match(&t.verified),
            "{} verified",
            t.name
        );
        assert!(names.insert(t.name.clone()), "重复登记 {}", t.name);
        assert!(!t.ids.is_empty(), "{} 空表", t.name);
    }
    // 各家族都在：墓地池 / 抽牌池 / 生成池 / Oracle / 减费联动 / 奥秘 / 计数器 / 协同高亮 / 牌族 / 对手创建者池 / 套牌模型
    for must in [
        "POOL_RULES",
        "DRAW_POOL_RULES",
        "GENERATED_GENPOOL",
        "MANUAL_GENPOOL",
        "ORACLE_RULES",
        "DECK_AFFECT_RULES",
        "COPIED_FROM_OPPONENT_CREATORS",
        "DEATHRATTLE_GRANTING_ENCHANTMENTS",
        "SECRET_TRIGGERS",
        "PAST_SECRET_ENCHANTMENTS",
        "PAST_SECRET_SOURCES",
        "FACELESS_ENIGMA_IDS",
        "LIBRAM_CARDS",
        "ASSEMBLE_COMPONENTS",
        "ONCE_PER_GAME_RULES",
        "HIGHLIGHT_RULES",
        "HIGHLIGHT_ENEMY_TARGET_SPELLS",
        "OPPONENT_CREATOR_POOLS",
        "SHATTER_FAMILIES",
        "EXCAVATE_REWARDS",
        "EXCAVATE_RANDOM_HERO_POWERS",
        "ENEMY_TARGET_SPELL_SUPPLIERS",
        "TEMPORARY_HAND_CARD_CREATORS",
        "DECK_MODEL_CREATOR_POOL_EXCLUSIONS",
        "DECK_MODEL_CREATOR_DISPLAY_PARENTS",
    ] {
        assert!(names.contains(must), "未登记 {must}");
    }
}

#[test]
fn every_table_id_exists_in_hsjson_fixture() {
    let cards = fixture();
    let tables = tables(&rules());
    let mut missing = Vec::new();
    for t in &tables {
        for id in &t.ids {
            if !cards.contains_key(id) {
                missing.push(format!("{}:{id}", t.name));
            }
        }
    }
    assert!(
        missing.is_empty(),
        "夹具缺 id（改卡 / 拼错？先核对 HSJSON，再 cargo xtask build-rule-fixture）：{missing:?}"
    );
    // 夹具不含表外 id（除全部可收藏奥秘外）：多出来说明表删了 id 但没重生成夹具
    let referenced = all_rule_card_ids(&tables);
    let extra: Vec<&String> = cards
        .values()
        .filter(|c| !referenced.contains(&c.id) && !is_collectible_secret(c))
        .map(|c| &c.id)
        .collect();
    assert!(
        extra.is_empty(),
        "夹具有表外 id：重跑 cargo xtask build-rule-fixture：{extra:?}"
    );
}

/// 一张卡是否满足所在表的语义约束；不满足返回原因。
fn check_expect(table: &str, e: &RuleExpect, c: &RuleCard) -> Option<String> {
    if let Some(types) = &e.types {
        if !types.contains(&c.card_type) {
            return Some(format!(
                "{table}:{} 类型 {} 不在 {}",
                c.id,
                c.card_type,
                types.join("/")
            ));
        }
    }
    if let Some(set) = &e.set {
        if c.set.as_deref() != Some(set.as_str()) {
            return Some(format!("{table}:{} 系列 {:?} ≠ {set}", c.id, c.set));
        }
    }
    if let Some(m) = &e.mechanic {
        if !c.mechanics.iter().any(|x| x == m) {
            return Some(format!("{table}:{} 缺机制 {m}", c.id));
        }
    }
    // 名称 / 卡文类断言允许登记免检 id；类型 / 系列 / 机制不给豁免
    if e.exceptions.as_ref().is_some_and(|x| x.contains(&c.id)) {
        return None;
    }
    let text = c.text.as_deref().unwrap_or("");
    if let Some(p) = &e.name_pattern {
        if !re(p).is_match(&c.name) {
            return Some(format!("{table}:{} 名称「{}」不匹配 {p}", c.id, c.name));
        }
    }
    if let Some(p) = &e.text_pattern {
        if !re(p).is_match(text) {
            return Some(format!("{table}:{} 卡文不匹配 {p}：{text}", c.id));
        }
    }
    if let Some(p) = &e.name_pattern_or_text {
        let r = re(p);
        if !r.is_match(&c.name) && !r.is_match(text) {
            return Some(format!(
                "{table}:{}「{}」名称与卡文都不匹配 {p}",
                c.id, c.name
            ));
        }
    }
    None
}

#[test]
fn exceptions_are_in_table_and_only_waive_name_or_text() {
    for t in tables(&rules()) {
        let Some(e) = &t.expect else { continue };
        let Some(ex) = &e.exceptions else { continue };
        for id in ex {
            assert!(t.ids.contains(id), "{} 免检了表外 id {id}", t.name);
        }
        assert!(
            e.name_pattern.is_some()
                || e.text_pattern.is_some()
                || e.name_pattern_or_text.is_some(),
            "{} 登记了免检却没有名称 / 卡文断言",
            t.name
        );
    }
}

#[test]
fn every_table_matches_its_expect_semantics() {
    let cards = fixture();
    let mut problems = Vec::new();
    for t in tables(&rules()) {
        let Some(e) = &t.expect else { continue };
        for id in &t.ids {
            let Some(c) = cards.get(id) else { continue };
            if let Some(p) = check_expect(&t.name, e, c) {
                problems.push(p);
            }
        }
    }
    assert!(problems.is_empty(), "表语义不符：\n{}", problems.join("\n"));
}

/// 反证：约束求值本身会红（防止 `check_expect` 退化成恒真）。
#[test]
fn expect_checker_rejects_wrong_semantics() {
    let card = RuleCard {
        id: "X_1".to_owned(),
        name: "Libram of Wisdom".to_owned(),
        card_type: "SPELL".to_owned(),
        mechanics: vec!["SECRET".to_owned()],
        referenced_tags: Vec::new(),
        set: Some("BLACK_TEMPLE".to_owned()),
        collectible: true,
        text: Some("Give a minion +1/+1.".to_owned()),
    };
    let ok = RuleExpect::name("(?i)^libram of").with_types(&["SPELL"]);
    assert_eq!(check_expect("T", &ok, &card), None);
    assert!(check_expect("T", &RuleExpect::types(&["MINION"]), &card).is_some());
    assert!(check_expect("T", &RuleExpect::set("DRAGONS"), &card).is_some());
    assert!(check_expect("T", &RuleExpect::text("(?i)shuffl"), &card).is_some());
    assert!(check_expect("T", &RuleExpect::name_or_text("(?i)jade"), &card).is_some());
    let waived = RuleExpect::text("(?i)shuffl").with_exceptions(&["X_1"]);
    assert_eq!(
        check_expect("T", &waived, &card),
        None,
        "免检只豁免名称 / 卡文"
    );
    let mech = RuleExpect {
        mechanic: Some("DEATHRATTLE".to_owned()),
        ..RuleExpect::default()
    };
    assert!(check_expect("T", &mech, &card).is_some());
}

/// 灌注 / 星舰协同表按 HSJSON 的标签生成（IMBUE 只在 `referencedTags`，零件挂
/// `STARSHIP_PIECE`），每个 id 都得真带这些标签——卡文正则之外再核一层结构化字段。
#[test]
fn imbue_and_starship_tables_follow_hsjson_tags() {
    let set = rules();
    let cards = fixture();
    let has = |c: &RuleCard, tags: &[&str]| {
        c.mechanics
            .iter()
            .chain(c.referenced_tags.iter())
            .any(|t| tags.contains(&t.as_str()))
    };
    let tables = set.special_counters();
    for (name, tags) in [
        ("IMBUE_COUNTER_CARDS", &["IMBUE"][..]),
        (
            "STARSHIP_COUNTER_CARDS",
            &["STARSHIP", "STARSHIP_PIECE"][..],
        ),
    ] {
        let ids = tables.table(name);
        assert!(!ids.is_empty(), "{name} 空表");
        for id in ids {
            let c = cards
                .get(id)
                .unwrap_or_else(|| panic!("{name}:{id} 不在夹具"));
            assert!(c.collectible, "{name}:{id} 不是可收藏卡");
            assert!(has(c, tags), "{name}:{id} 不带 {tags:?}");
        }
    }
}

#[test]
fn secret_tables_are_consistent_and_all_secrets() {
    let set = rules();
    let cards = fixture();
    let s = set.secrets();
    for id in s.conditions().keys() {
        assert!(s.triggers().contains_key(id), "条件表 {id} 不在触发表");
    }
    for id in s.manual_only_ids() {
        assert!(s.triggers().contains_key(id), "仅手动表 {id} 不在触发表");
    }
    for id in s.triggers().keys() {
        let c = cards
            .get(id)
            .unwrap_or_else(|| panic!("触发表 {id} 不在夹具"));
        assert_eq!(c.card_type, "SPELL", "{id}");
        assert!(c.mechanics.iter().any(|m| m == "SECRET"), "{id} 不是奥秘");
    }
    for (alias, base) in s.aliases() {
        assert!(
            s.triggers().contains_key(base),
            "别名 {alias} → {base} 指向表外"
        );
    }
    // 过去来源附魔表（原写死在 `tracker/secrets.rs`）——键是夹具里的附魔（类型由表的 expect 核），
    // 值必须是登记了**过去来源**生成池的源卡：`past_secret_filter` 是唯一读者，指向别的规则这条映射就形同虚设。
    assert!(
        !s.past_secret_enchantments().is_empty(),
        "pastSecretEnchantments 空表"
    );
    for (enchantment, source) in s.past_secret_enchantments() {
        assert_eq!(
            cards.get(enchantment).map(|c| c.card_type.as_str()),
            Some("ENCHANTMENT"),
            "{enchantment} 不是夹具里的附魔"
        );
        let filter = set
            .gen_pool()
            .rules()
            .get(source)
            .unwrap_or_else(|| panic!("创建者附魔 {enchantment} → {source} 没有生成池规则"));
        assert_eq!(
            filter.source,
            Some(hm_core::rules::gen_pool::GenPoolSource::Past),
            "{enchantment} → {source} 不是过去来源的池（过去来源之外的创建者不走这张表）"
        );
        assert_eq!(
            s.past_secret_source(enchantment),
            Some(source.as_str()),
            "{enchantment} 查表应得源卡"
        );
    }
    assert_eq!(
        s.past_secret_source("WON_040"),
        None,
        "不在表里的 id 查不到（调用方原样用创建者）"
    );
}

/// 带状态费用 / 相对费用的规则，其来源若是战吼牌（HSJSON `mechanics` 含 BATTLECRY）就必须写明
/// `battlecryOnly`——`true` 表示只有战吼读状态（来源离手后不出），`false` 表示亡语 / 持续效果会再读
///（`WW_814` / `JAIL_122`）；非战吼牌不得写 `true`；没有状态费用的过滤器写它没有意义。递归下钻
/// `branches` / `any`（`LOOT_539` 的费用只在 `summonMinion` 一支里）。
fn push_battlecry_only_problems(
    id: &str,
    filter: &GenPoolFilter,
    card: Option<&RuleCard>,
    out: &mut Vec<String>,
) {
    if let Some(branches) = filter.branches.as_deref() {
        for b in branches {
            push_battlecry_only_problems(id, &b.filter, card, out);
        }
    }
    if let Some(any) = filter.any.as_deref() {
        for sub in any {
            push_battlecry_only_problems(id, &filter.merged_for_any_branch(sub), card, out);
        }
    }
    let stateful = filter.cost_state.is_some() || filter.relative_cost.is_some();
    if !stateful {
        if filter.battlecry_only.is_some() {
            out.push(format!(
                "{id} 没有 costState / relativeCost 却写了 battlecryOnly"
            ));
        }
        return;
    }
    let battlecry = card.is_some_and(|c| c.mechanics.iter().any(|m| m == "BATTLECRY"));
    match (battlecry, filter.battlecry_only) {
        (true, None) => out.push(format!(
            "{id} 是战吼牌的状态费用池，须写明 battlecryOnly（true：离手后不出；false：亡语 / 持续效果会再读）"
        )),
        (false, Some(true)) => out.push(format!("{id} 不是战吼牌却写了 battlecryOnly: true")),
        _ => {}
    }
}

#[test]
fn stateful_gen_pools_of_battlecry_cards_declare_battlecry_only() {
    let set = rules();
    let cards = fixture();
    let mut bad = Vec::new();
    let mut stateful = 0;
    for (id, filter) in set.gen_pool().rules() {
        if filter.cost_state.is_some()
            || filter.relative_cost.is_some()
            || filter.branches.as_deref().is_some_and(|b| {
                b.iter()
                    .any(|b| b.filter.cost_state.is_some() || b.filter.relative_cost.is_some())
            })
        {
            stateful += 1;
        }
        push_battlecry_only_problems(id, filter, cards.get(id), &mut bad);
    }
    assert!(
        stateful >= 50,
        "状态费用规则只有 {stateful} 条，扫描面塌了？"
    );
    assert!(
        bad.is_empty(),
        "battlecryOnly 登记不全或写错（H-118）：\n{}",
        bad.join("\n")
    );
}

#[test]
fn generated_genpool_semantics_hold() {
    let set = rules();
    let cards = fixture();
    let g = set.gen_pool();
    for (id, f) in g.manual() {
        assert_eq!(g.rules().get(id), Some(f), "{id} 手写规则应压过生成表");
    }
    // 发现、随机获得与随机召唤收藏牌都排除来源；直接施放与已有实体池（牌库/手牌/墓地）保留来源。
    let discover = re(r"(?i)\bDiscover\b");
    let random = re(r"(?i)\brandom\b");
    let get_or_summon_random = re(r"(?i)\b(?:add|get|summon) (?:(?:an?|two|three|\d+) )?random\b");
    let cast_random = re(r"(?i)\bcast (?:(?:an?|two|three|\d+) )?random\b");
    let self_qualifier = re(r"(?i)\b(?:other|another|(?:a|one) (?:random )?different)\b");
    let mut collection_generation_with_source = Vec::new();
    let mut discover_with_flag = Vec::new();
    let mut existing_or_cast_missing_flag = Vec::new();
    for (id, f) in g.rules() {
        if f.branches.is_some() || f.any.is_some() || f.all.is_some() || f.ids.is_some() {
            continue;
        }
        let text = cards.get(id).and_then(|c| c.text.as_deref()).unwrap_or("");
        let is_discover = discover.is_match(text);
        let existing_entities = matches!(
            f.source,
            Some(
                GenPoolSource::Deck
                    | GenPoolSource::OppDeck
                    | GenPoolSource::Hand
                    | GenPoolSource::Died
                    | GenPoolSource::OppDied
                    | GenPoolSource::Played
                    | GenPoolSource::OppPlayed
                    | GenPoolSource::Cast
                    | GenPoolSource::OppCast
                    | GenPoolSource::Discarded
                    | GenPoolSource::SecretsTriggered
                    | GenPoolSource::StartingHand
            )
        );
        if get_or_summon_random.is_match(text)
            && !cast_random.is_match(text)
            && matches!(
                f.source,
                None | Some(
                    GenPoolSource::Collectible | GenPoolSource::OppClass | GenPoolSource::Past
                )
            )
            && f.exclude_self == Some(false)
        {
            collection_generation_with_source.push(id.clone());
        }
        if is_discover
            && !random.is_match(text)
            && !existing_entities
            && f.exclude_self == Some(false)
        {
            discover_with_flag.push(id.clone());
        }
        if !is_discover
            && f.exclude_self != Some(true)
            && ((existing_entities && !self_qualifier.is_match(text))
                || (!existing_entities
                    && cast_random.is_match(text)
                    && !get_or_summon_random.is_match(text)))
            && f.exclude_self != Some(false)
        {
            existing_or_cast_missing_flag.push(id.clone());
        }
    }
    assert!(
        collection_generation_with_source.is_empty(),
        "从收藏池随机获得/随机召唤仍包含来源：{collection_generation_with_source:?}"
    );
    assert!(
        discover_with_flag.is_empty(),
        "纯 Discover 规则不该写 excludeSelf: false：{discover_with_flag:?}"
    );
    assert!(
        existing_or_cast_missing_flag.is_empty(),
        "已有实体池或纯随机施放规则缺少 excludeSelf: false：{existing_or_cast_missing_flag:?}"
    );
    for (id, f) in g.rules() {
        if hm_core::rules::gen_pool::gen_pool_needs_klass(f) {
            assert_ne!(f.any_class, Some(true), "{id} anyClass 与需要职业矛盾");
        }
        if f.no_class_fallback == Some(true) {
            assert_ne!(
                f.any_class,
                Some(true),
                "{id} anyClass 与 noClassFallback 矛盾"
            );
        }
    }
}

#[test]
fn grave_pool_kinds_come_only_from_the_table() {
    let set = rules();
    let cards = fixture();
    let pools = set.pools();
    let draw_pool_ids: Vec<String> = tables(&set)
        .into_iter()
        .find(|t| t.name == "DRAW_POOL_RULES")
        .map(|t| t.ids)
        .expect("DRAW_POOL_RULES 表");
    for id in set.gen_pool().rules().keys().chain(draw_pool_ids.iter()) {
        if !pools.pool_rules().contains_key(id) {
            assert_eq!(set.pool_kind_of(id), None, "{id}");
        }
    }
    for (id, kind) in pools.pool_rules() {
        assert!(cards.get(id).is_some(), "墓地池 {id} 不在夹具");
        assert_eq!(set.pool_kind_of(id), Some(*kind), "{id}");
    }
}

const CLASSES: [&str; 11] = [
    "DEATHKNIGHT",
    "DEMONHUNTER",
    "DRUID",
    "HUNTER",
    "MAGE",
    "PALADIN",
    "PRIEST",
    "ROGUE",
    "SHAMAN",
    "WARLOCK",
    "WARRIOR",
];

/// 狂野池里已知不自动排除、也没登记进触发表的奥秘（`rules/secrets.rs` 模块头逐条写了理由）。
/// 新的狂野奥秘不在此列时同样会红——要么补规则，要么写明理由后加进这里。
const WILD_SECRETS_WITHOUT_RULES: [&str; 1] = ["EX1_295"];

fn production_db() -> hm_data::cards::CardsDb {
    let dir = std::env::temp_dir().join(format!("hm-golden-rule-tables-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("建临时缓存目录");
    let snapshot = repo_root!()
        .join("data")
        .join("cards-snapshot-enUS.json.gz");
    hm_golden::cards_fixture::production_snapshot_db(&snapshot, &dir).expect("生产库读 enUS 快照")
}

#[test]
fn firestone_candidate_differences_keep_their_evidence_boundaries() {
    for db in [
        hm_golden::cards_fixture::bundled_production_db(),
        std::sync::Arc::new(production_db()),
    ] {
        check_firestone_candidate_differences(&db);
    }
}

// 两份公开合表没有逐局职业和赛制。仅对照有出选和实选的卡号并集。
fn discover_offers(group: &str, source: &str) -> BTreeSet<String> {
    let rows: serde_json::Value = serde_json::from_str(include_str!(
        "../../../fixtures/rules/firestone-discover-260263.json"
    ))
    .expect("Firestone 发现统计夹具损坏");
    rows[group][source]["cards"]
        .as_object()
        .unwrap_or_else(|| panic!("缺少合表来源 {group} {source}"))
        .iter()
        .map(|(id, counts)| {
            let [offered, picked]: [u32; 2] = serde_json::from_value(counts.clone())
                .unwrap_or_else(|_| panic!("缺少出选和实选次数 {group} {source} {id}"));
            assert!(picked > 0 && picked <= offered, "{group} {source} {id}");
            id.clone()
        })
        .collect()
}

fn check_firestone_candidate_differences(db: &std::sync::Arc<hm_data::cards::CardsDb>) {
    use hm_contract::types::{CardLiteVM, MatchSide};
    use hm_core::card_id::strip_set_prefix;
    use hm_core::cards_db::{CardPoolFormat, CardsDb};
    use hm_core::events::PowerEvent;
    use hm_core::tracker::Tracker;
    use std::sync::Arc;

    let rules = hm_golden::shared_rules();
    let keysmith = rules.gen_pool_of("GIL_116").expect("Arcane Keysmith rule");
    let uncertain_sources = ["EDR_493", "WON_026", "WON_039", "WON_077"];
    let summon_sources = ["DINO_431", "SC_013", "EDR_465", "AT_018", "WON_063"];
    let rewind_forms = ["TIME_038", "TIME_038t1", "TIME_038t2", "TIME_038t3"];
    let modes = [
        (
            "GT_RANKED",
            Some("FT_STANDARD"),
            CardPoolFormat::Standard,
            9,
        ),
        ("GT_RANKED", Some("FT_WILD"), CardPoolFormat::Wild, 7),
        ("GT_ARENA", None, CardPoolFormat::Arena, 9),
        ("GT_UNDERGROUND_ARENA", None, CardPoolFormat::Arena, 9),
    ];
    // 以来源、赛制、职业为一组。双方与双语分别验证，不重复计算待实盘的组数。
    let (mut transforms, mut rotated_secrets, mut sif_offers) = (0, 0, 0);
    let mut constructed_studies = BTreeSet::new();
    let mut constructed_secrets = BTreeSet::new();
    // 合表列基础印次。仅本次合表对照允许折叠 CORE_，原始候选仍按精确卡号检查。
    let base_id = |id: &String| id.strip_prefix("CORE_").unwrap_or(id).to_owned();
    for (game_type, format_type, format, expected_fallbacks) in modes {
        let mut arena_studies = BTreeSet::new();
        let mut tracker =
            Tracker::new(Box::new(Arc::clone(db))).with_rules(Box::new(hm_golden::checked_rules()));
        tracker.feed_power_events(
            &[
                PowerEvent::GameStart {
                    synthesized: None,
                    reconnect: None,
                    log_time: None,
                },
                PowerEvent::LocalPlayer {
                    player_id: 1,
                    name: None,
                },
                PowerEvent::GameMeta {
                    build_number: Some(hm_data::cards::db::PAST_SETS_BUILD),
                    game_type: Some(game_type.into()),
                    format_type: format_type.map(str::to_owned),
                    scenario_id: None,
                },
            ],
            false,
            true,
        );
        let mage_secrets = db.collectible_pool(keysmith, format, Some("MAGE"));
        let hunter_secrets = db.collectible_pool(keysmith, format, Some("HUNTER"));
        assert!(!mage_secrets.is_empty(), "{game_type} {format:?}");
        assert!(!hunter_secrets.is_empty(), "{game_type} {format:?}");
        let mut fallbacks = 0;
        for hero in 1..=11 {
            let hero = format!("HERO_{hero:02}");
            let class = db.class_of(&hero).expect("base hero class");
            let class_secrets = db.collectible_pool(keysmith, format, Some(&class));
            if matches!(class.as_str(), "ROGUE" | "PALADIN") {
                assert_eq!(
                    class_secrets.is_empty(),
                    format != CardPoolFormat::Wild,
                    "锁匠受轮换影响的职业 {class} {game_type} {format:?}"
                );
                rotated_secrets += usize::from(class_secrets.is_empty());
            }
            let (expected_keysmith, expected_soloist) = if class_secrets.is_empty() {
                fallbacks += 1;
                (&mage_secrets, &hunter_secrets)
            } else {
                (&class_secrets, &class_secrets)
            };
            let ids = |cards: Vec<CardLiteVM>| {
                cards
                    .into_iter()
                    .map(|c| c.card_id)
                    .collect::<BTreeSet<_>>()
            };
            // 用不同职业对阵，防止误把查看方的职业当成施法者。猎人有自己的奥秘，
            // 因此潜行者、圣骑士回退法师时，取错一侧会产生不同的候选。
            let other = if class == "HUNTER" {
                "HERO_08"
            } else {
                "HERO_05"
            };
            for (side, owner, opponent) in [(MatchSide::Me, 1, 2), (MatchSide::Opp, 2, 1)] {
                tracker.cs.heroes.insert(owner, hero.clone());
                tracker.cs.heroes.insert(opponent, other.into());
                let read_pool = |source| {
                    tracker
                        .dynamic_related_for(source, side, None)
                        .unwrap_or_else(|| {
                            panic!("{source} {side:?} {class} {game_type} {format:?}")
                        })
                        .cards
                };
                let studies = ids(read_pool("SCH_270"));
                let secrets = ids(read_pool("GIL_116"));
                let has_sif = studies.contains("TTN_071");
                assert_eq!(
                    has_sif,
                    class == "MAGE" && format != CardPoolFormat::Standard,
                    "始生研习 → 西芙 {class} {game_type} {format:?} {side:?}"
                );
                sif_offers += usize::from(side == MatchSide::Me && has_sif);
                if matches!(class.as_str(), "MAGE" | "SHAMAN") {
                    if format == CardPoolFormat::Arena {
                        arena_studies.extend(studies.iter().map(base_id));
                    } else {
                        constructed_studies.extend(studies.iter().map(base_id));
                    }
                }
                if format != CardPoolFormat::Arena && matches!(class.as_str(), "MAGE" | "ROGUE") {
                    constructed_secrets.extend(secrets.iter().map(base_id));
                }
                assert_eq!(
                    secrets,
                    expected_keysmith.iter().map(|c| c.id.clone()).collect(),
                    "奥术锁匠 {class} {game_type} {format:?} {side:?}",
                );
                assert_eq!(
                    ids(read_pool("ETC_028")),
                    expected_soloist.iter().map(|c| c.id.clone()).collect(),
                    "口琴独演者 {class} {game_type} {format:?} {side:?}",
                );
                for source in uncertain_sources {
                    let candidates = read_pool(source);
                    let self_expected = format == CardPoolFormat::Wild
                        || (format == CardPoolFormat::Standard && source == "EDR_493");
                    let is_source = |card: &CardLiteVM| strip_set_prefix(&card.card_id) == source;
                    let includes_self = candidates.iter().any(is_source);
                    transforms += usize::from(side == MatchSide::Me && includes_self);
                    assert_eq!(includes_self, self_expected, "{source} {class} {format:?}");
                }
                for source in summon_sources {
                    let candidates = read_pool(source);
                    assert!(
                        candidates
                            .iter()
                            .all(|card| strip_set_prefix(&card.card_id) != source),
                        "{source} {class} {format:?} {side:?}"
                    );
                    if source == "SC_013" {
                        assert!(candidates
                            .iter()
                            .all(|c| strip_set_prefix(&c.card_id) != "TSC_962"));
                    }
                }
                for source in rewind_forms {
                    let candidates = ids(read_pool(source));
                    for form in rewind_forms {
                        assert_eq!(
                            candidates.contains(form),
                            form == "TIME_038" && source != "TIME_038",
                            "{source} -> {form} {class} {format:?} {side:?}"
                        );
                    }
                }
            }
        }
        assert_eq!(fallbacks, expected_fallbacks, "{game_type} {format:?}");
        if format == CardPoolFormat::Arena {
            assert_eq!(
                arena_studies,
                discover_offers("arena", "SCH_270"),
                "{game_type}"
            );
        }
    }
    assert_eq!((transforms, rotated_secrets, sif_offers), (55, 6, 3));
    assert_eq!(
        constructed_studies,
        discover_offers("constructed", "SCH_270")
    );
    let mut offered = discover_offers("constructed", "GIL_116");
    // 圆盘的保留与翻转、奥卡尼的两种反制都不属于奥秘。
    for choice in ["BE_250t", "BE_250t2", "TSC_032t", "TSC_032t2"] {
        assert!(offered.remove(choice));
    }
    assert_eq!(constructed_secrets, offered);
}

/// 衍生卡补充表（hm-data `data/related-supplement.json`）自检：来源卡与衍生卡的 id、dbfId 都与随包快照一致，衍生卡不是魔法效果；
/// 官网 childIds 或 Firestone 已经补上的条目要从补充表删掉（这里会红）。
#[test]
fn related_supplement_matches_the_bundled_snapshot() {
    let db = production_db();
    let read = |name: &str| -> serde_json::Value {
        let text = std::fs::read_to_string(repo_root!().join("data").join(name))
            .unwrap_or_else(|e| panic!("读 {name}：{e}"));
        serde_json::from_str(&text).unwrap_or_else(|e| panic!("{name} 不是 JSON：{e}"))
    };
    let official = read("related-cards.json");
    let firestone = read("firestone-pack.json");
    let supplement: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(repo_root!().join("crates/hm-data/data/related-supplement.json"))
            .expect("读补充表"),
    )
    .expect("补充表是 JSON");
    let entries = supplement["related"].as_object().expect("related 段");
    // Firestone 19.3.2 的包补上了 `BE_013t4`、`BE_552` 与三张 CAP 的关联，这几条已删（16f）
    assert_eq!(entries.len(), 3);
    let mut problems = Vec::new();
    for (src, entry) in entries {
        let src_dbf = entry["dbfId"].as_i64().expect("dbfId");
        if db.get(src).map(|c| c.dbf_id) != Some(src_dbf) {
            problems.push(format!("{src}：快照里的 dbfId 不是 {src_dbf}"));
        }
        let official_kids = official["children"][src_dbf.to_string()]
            .as_array()
            .cloned()
            .unwrap_or_default();
        let firestone_kids = firestone["related"][src.as_str()]
            .as_array()
            .cloned()
            .unwrap_or_default();
        for (token, dbf) in entry["tokens"].as_object().expect("tokens") {
            let dbf = &dbf.as_i64().expect("衍生卡 dbfId");
            match db.get(token) {
                Some(c) if c.dbf_id == *dbf && c.card_type.as_deref() != Some("ENCHANTMENT") => {}
                other => problems.push(format!(
                    "{src} → {token}：快照里是 {:?}",
                    other.map(|c| (c.dbf_id, c.card_type.clone()))
                )),
            }
            if official_kids.iter().any(|v| v.as_i64() == Some(*dbf)) {
                problems.push(format!("{src} → {token}：官网 childIds 已有，删掉这条"));
            }
            if firestone_kids
                .iter()
                .any(|v| v.as_str() == Some(token.as_str()))
            {
                problems.push(format!("{src} → {token}：Firestone 已有，删掉这条"));
            }
        }
    }
    assert!(problems.is_empty(), "{problems:#?}");
}

/// `secrets.json` 里手写的 dbfId 对着随包 enUS 快照核。表里带 dbfId 的只有 `facelessEnigma`
/// 段（无面谜团 `TIME_860` → 119740，HSJSON 256589；日志只给 `CREATOR_DBID` 时按它命中，`rules/secrets.rs`
/// `is_faceless_enigma`）：每条的卡号都得在快照里，且快照的 `dbfId` 与表里写的一致——改错数字、卡号拼错、
/// 换了卡都在这里红。以后再给 `secrets.json` 加带 dbfId 的段落，照这里一并核。
#[test]
fn secrets_table_dbf_ids_match_the_bundled_snapshot() {
    let db = production_db();
    let text = std::fs::read_to_string(hm_golden::rules_dir().join("secrets.json"))
        .expect("读 data/rules/secrets.json");
    let doc: serde_json::Value = serde_json::from_str(&text).expect("secrets.json 不是 JSON");
    let faceless = doc["facelessEnigma"]
        .as_object()
        .expect("facelessEnigma 段是对象");
    assert!(!faceless.is_empty(), "facelessEnigma 段为空，扫描面塌了？");
    let mut problems = Vec::new();
    for (id, value) in faceless {
        let Some(dbf) = value.as_i64() else {
            problems.push(format!("facelessEnigma {id}：dbfId 不是整数（{value}）"));
            continue;
        };
        match db.get(id) {
            Some(c) if c.dbf_id == dbf => {}
            Some(c) => problems.push(format!(
                "facelessEnigma {id}：表里写 {dbf}，随包快照里是 {}",
                c.dbf_id
            )),
            None => problems.push(format!("facelessEnigma {id}：随包快照里没有这张卡")),
        }
    }
    assert!(problems.is_empty(), "{problems:#?}");
    // 装表后的读点按同一数值命中（只有 CREATOR_DBID 的那条路）
    let set = rules();
    for (id, value) in faceless {
        assert!(
            set.secrets().is_faceless_enigma(None, value.as_i64()),
            "{id} 的 dbfId 没装进表"
        );
    }
}

fn uncovered_secrets(
    db: &hm_data::cards::CardsDb,
    set: &RuleSet,
    format: hm_data::cards::db::CardPoolFormat,
) -> (usize, Vec<String>) {
    let s = set.secrets();
    let mut total = 0;
    let mut missing = Vec::new();
    for klass in CLASSES {
        for c in db.secrets_of_class_ruled(klass, format, set) {
            total += 1;
            let nid = s.normalize_secret_id(&c.id);
            if !s.triggers().contains_key(&nid) && !s.manual_only_ids().contains(&nid) {
                missing.push(format!("{klass}:{}（{}）", c.id, c.name));
            }
        }
    }
    (total, missing)
}

#[test]
fn standard_and_arena_secret_pools_are_fully_covered() {
    use hm_data::cards::db::CardPoolFormat;
    let db = production_db();
    let set = rules();
    for format in [CardPoolFormat::Standard, CardPoolFormat::Arena] {
        let (total, missing) = uncovered_secrets(&db, &set, format);
        // 扫描面非空才算数（卡池塌成空集会静默全绿）
        assert!(
            total >= 8,
            "{format:?} 奥秘池只有 {total} 张，快照或系列白名单坏了？"
        );
        assert!(
            missing.is_empty(),
            "{format:?} 池里这些奥秘不在 triggers ∪ manualOnly（补 data/rules/secrets.json）：{missing:?}"
        );
    }
}

#[test]
fn wild_secret_gaps_are_the_registered_ones() {
    use hm_data::cards::db::CardPoolFormat;
    let db = production_db();
    let set = rules();
    let (total, missing) = uncovered_secrets(&db, &set, CardPoolFormat::Wild);
    assert!(total >= 60, "狂野奥秘池只有 {total} 张？");
    let ids: BTreeSet<String> = missing
        .iter()
        .map(|m| {
            m.split(':')
                .nth(1)
                .and_then(|r| r.split('（').next())
                .unwrap_or_default()
                .to_owned()
        })
        .collect();
    let want: BTreeSet<String> = WILD_SECRETS_WITHOUT_RULES
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
    assert_eq!(ids, want, "狂野池未登记奥秘与已登记清单不符：{missing:?}");
}

/// 生成池护栏：`race` 只对随从有意义、`spellSchool` 只对法术有意义——
/// 写反会让过滤器自相矛盾、快照上恒空（如 `TLC_479` 曾写成
/// `type:SPELL + race:BEAST + spellSchool:FEL`，递归下钻 `branches` / `any` 子池）。
/// `playerClassOrNeutral` 只对精确 id 集（`ids`）有意义（没有 `ids` 时本就是「本方职业 + 中立」的缺省口径），
/// 且与 `anyClass` / `classOnly` / `excludePlayerClass` / `poolClasses` 互斥——那几种在运行期会压过它，
/// 写在一起等于一条约束静默失效。
fn push_gen_pool_contradictions(
    table: &str,
    id: &str,
    filter: &GenPoolFilter,
    out: &mut Vec<String>,
) {
    if let Some(branches) = filter.branches.as_deref() {
        for b in branches {
            push_gen_pool_contradictions(table, id, &b.filter, out);
        }
    }
    if let Some(any) = filter.any.as_deref() {
        // 按运行期的合并口径查（`merged_for_any_branch`：父级的 ids / 回合类键不下沉、其余键子池缺省继承父级），
        // 否则父级职业键 + 子池 `ids` + `playerClassOrNeutral` 这类写法护栏放行、运行期却被父级压过
        for sub in any {
            push_gen_pool_contradictions(table, id, &filter.merged_for_any_branch(sub), out);
        }
    }
    if let Some(all) = &filter.all {
        if all.is_empty() {
            out.push(format!("{table}:{id} all 为空"));
        }
        let base = GenPoolFilter {
            all: None,
            any: None,
            ..filter.clone()
        };
        fn conjuncts<'a>(filter: &'a GenPoolFilter, terms: &mut Vec<&'a GenPoolFilter>) {
            terms.push(filter);
            for child in filter.all.iter().flatten() {
                conjuncts(child, terms);
            }
        }
        let mut terms = vec![&base];
        for sub in all {
            conjuncts(sub, &mut terms);
        }
        for sub in all {
            push_gen_pool_contradictions(table, id, sub, out);
        }
        for (i, left) in terms.iter().enumerate() {
            for right in terms.iter().skip(i + 1) {
                if let (Some(a), Some(b)) = (&left.card_type, &right.card_type) {
                    if a != b {
                        out.push(format!("{table}:{id} all 类型冲突 {a}/{b}"));
                    }
                }
                for (name, a, b) in [
                    ("cost", left.cost, right.cost),
                    ("attack", left.attack, right.attack),
                    ("health", left.health, right.health),
                ] {
                    if a.is_some() && b.is_some() && a != b {
                        out.push(format!("{table}:{id} all {name} 精确值冲突"));
                    }
                }
                let flat = |f: &GenPoolFilter| GenPoolFilter {
                    any: None,
                    all: None,
                    branches: None,
                    ..f.clone()
                };
                let (a, b) = (flat(left), flat(right));
                push_gen_pool_contradictions(table, id, &a.merged_with(&b), out);
                push_gen_pool_contradictions(table, id, &b.merged_with(&a), out);
            }
        }
    }
    let ty = filter.card_type.as_deref();
    if filter.race.is_some() && ty == Some("SPELL") {
        out.push(format!(
            "{table}:{id} type:SPELL 却写了 race（只对随从有意义）"
        ));
    }
    if filter.spell_school.is_some() && matches!(ty, Some("MINION") | Some("WEAPON") | Some("HERO"))
    {
        out.push(format!(
            "{table}:{id} type:{} 却写了 spellSchool（只对法术有意义）",
            ty.unwrap_or("?")
        ));
    }
    push_any_of_and_bound_contradictions(table, id, filter, out);
    if filter.player_class_or_neutral == Some(true) {
        if !filter.ids.as_deref().is_some_and(|ids| !ids.is_empty()) {
            out.push(format!(
                "{table}:{id} 没有 ids 却写了 playerClassOrNeutral（无精确 id 集时本就是「本方职业 + 中立」）"
            ));
        }
        let clashing: Vec<&str> = [
            ("anyClass", filter.any_class == Some(true)),
            ("classOnly", filter.class_only == Some(true)),
            (
                "excludePlayerClass",
                filter.exclude_player_class == Some(true),
            ),
            (
                "poolClasses",
                filter
                    .pool_classes
                    .as_deref()
                    .is_some_and(|c| !c.is_empty()),
            ),
        ]
        .into_iter()
        .filter_map(|(key, set)| set.then_some(key))
        .collect();
        if !clashing.is_empty() {
            out.push(format!(
                "{table}:{id} playerClassOrNeutral 与 {clashing:?} 互斥（别的职业口径会压过它）"
            ));
        }
    }
}

/// 任一命中的机制 / 种族集、攻血上限、排除稀有度 / 职业（协同高亮引入的键）的自相矛盾：空集合什么都命中不了；
/// `races` / 攻血上限写在法术上恒空；排除的机制 / 稀有度 / 职业把要求的那一个也排掉；上限低于下限或低于精确值。
fn push_any_of_and_bound_contradictions(
    table: &str,
    id: &str,
    filter: &GenPoolFilter,
    out: &mut Vec<String>,
) {
    let ty = filter.card_type.as_deref();
    if filter
        .mechanics
        .as_deref()
        .is_some_and(<[String]>::is_empty)
    {
        out.push(format!("{table}:{id} mechanics 为空集（什么都命中不了）"));
    }
    if let Some(excluded) = filter.exclude_mechanic.as_deref() {
        if filter.mechanic.as_deref() == Some(excluded) {
            out.push(format!(
                "{table}:{id} mechanic 与 excludeMechanic 同为 {excluded}"
            ));
        }
        if filter
            .mechanics
            .as_deref()
            .is_some_and(|m| m.len() == 1 && m[0] == excluded)
        {
            out.push(format!(
                "{table}:{id} mechanics 只剩 {excluded} 却又 excludeMechanic 它"
            ));
        }
    }
    if let Some(races) = filter.races.as_deref() {
        if races.is_empty() {
            out.push(format!("{table}:{id} races 为空集（什么都命中不了）"));
        }
        if ty == Some("SPELL") {
            out.push(format!(
                "{table}:{id} type:SPELL 却写了 races（只对随从有意义）"
            ));
        }
    }
    for (key, value) in [
        ("maxAttack", filter.max_attack),
        ("maxHealth", filter.max_health),
    ] {
        let Some(bound) = value else { continue };
        if bound < 0 {
            out.push(format!("{table}:{id} {key} 为负（什么都命中不了）"));
        }
        if ty == Some("SPELL") {
            out.push(format!(
                "{table}:{id} type:SPELL 却写了 {key}（法术没有攻击 / 生命）"
            ));
        }
    }
    if let (Some(max), Some(min)) = (filter.max_attack, filter.min_attack) {
        if max < min {
            out.push(format!("{table}:{id} maxAttack {max} < minAttack {min}"));
        }
    }
    if let (Some(max), Some(exact)) = (filter.max_attack, filter.attack) {
        if exact > max {
            out.push(format!("{table}:{id} attack {exact} > maxAttack {max}"));
        }
    }
    if let (Some(max), Some(exact)) = (filter.max_health, filter.health) {
        if exact > max {
            out.push(format!("{table}:{id} health {exact} > maxHealth {max}"));
        }
    }
    if let Some(excluded) = filter.exclude_rarity.as_deref() {
        if excluded.is_empty() {
            out.push(format!("{table}:{id} excludeRarity 为空串"));
        }
        if filter.rarity.as_deref() == Some(excluded) {
            out.push(format!(
                "{table}:{id} rarity 与 excludeRarity 同为 {excluded}"
            ));
        }
    }
    if let Some(excluded) = filter.exclude_classes.as_deref() {
        if excluded.is_empty() {
            out.push(format!("{table}:{id} excludeClasses 为空集"));
        }
        if filter
            .pool_classes
            .as_deref()
            .is_some_and(|pool| !pool.is_empty() && pool.iter().all(|c| excluded.contains(c)))
        {
            out.push(format!("{table}:{id} poolClasses 全被 excludeClasses 排掉"));
        }
    }
}

/// 反证：新键的护栏对空集合、法术上的种族 / 攻血上限、自我排除、上下限倒置都报红，正常写法不报。
#[test]
fn any_of_and_bound_guards_reject_misuse() {
    let check = |json: serde_json::Value| -> Vec<String> {
        let filter: GenPoolFilter = serde_json::from_value(json).expect("过滤器应可反序列化");
        let mut out = Vec::new();
        push_gen_pool_contradictions("HIGHLIGHT_RULES", "X", &filter, &mut out);
        out
    };
    for ok in [
        serde_json::json!({ "mechanics": ["BATTLECRY", "DEATHRATTLE"] }),
        serde_json::json!({ "type": "MINION", "races": ["BEAST", "UNDEAD"] }),
        serde_json::json!({ "type": "MINION", "maxAttack": 2, "minAttack": 1 }),
        serde_json::json!({ "type": "MINION", "maxHealth": 1, "health": 1 }),
        serde_json::json!({ "type": "MINION", "excludeRarity": "LEGENDARY", "rarity": "EPIC" }),
        serde_json::json!({ "type": "MINION", "excludeClasses": ["PALADIN"], "poolClasses": ["PALADIN", "PRIEST"] }),
        serde_json::json!({ "mechanics": ["BATTLECRY", "DEATHRATTLE"], "excludeMechanic": "DEATHRATTLE" }),
    ] {
        assert!(check(ok.clone()).is_empty(), "{ok}");
    }
    for (bad, count) in [
        (serde_json::json!({ "mechanics": [] }), 1),
        (
            serde_json::json!({ "type": "SPELL", "races": ["BEAST"] }),
            1,
        ),
        (serde_json::json!({ "races": [] }), 1),
        (serde_json::json!({ "type": "SPELL", "maxAttack": 2 }), 1),
        (serde_json::json!({ "maxHealth": -1 }), 1),
        (serde_json::json!({ "maxAttack": 1, "minAttack": 2 }), 1),
        (serde_json::json!({ "maxAttack": 1, "attack": 2 }), 1),
        (serde_json::json!({ "maxHealth": 1, "health": 2 }), 1),
        (
            serde_json::json!({ "rarity": "LEGENDARY", "excludeRarity": "LEGENDARY" }),
            1,
        ),
        (serde_json::json!({ "excludeRarity": "" }), 1),
        (serde_json::json!({ "excludeClasses": [] }), 1),
        (
            serde_json::json!({ "poolClasses": ["PALADIN"], "excludeClasses": ["PALADIN", "MAGE"] }),
            1,
        ),
        (
            serde_json::json!({ "mechanic": "TAUNT", "excludeMechanic": "TAUNT" }),
            1,
        ),
        (
            serde_json::json!({ "mechanics": ["TAUNT"], "excludeMechanic": "TAUNT" }),
            1,
        ),
        // 藏在分支 / any 子池里同样查
        (
            serde_json::json!({ "branches": [{ "label": "x", "filter": { "type": "SPELL", "maxAttack": 2 } }] }),
            1,
        ),
        (
            serde_json::json!({ "any": [{ "races": [] }, { "type": "MINION" }] }),
            1,
        ),
    ] {
        assert_eq!(check(bad.clone()).len(), count, "{bad}");
    }
}

/// 协同高亮表（`highlights.json`，`card-support-questions.md` Q28）：每条的卡号都在随包 enUS 快照里、区域非空、
/// 过滤器不自相矛盾；表的规模不塌（Firestone 19.3.2 选择器里能用静态卡面谓词表达的有六百多张）。
#[test]
fn highlight_rules_resolve_and_are_not_self_contradictory() {
    let names = snapshot_en_names();
    let set = rules();
    let table = set.highlights();
    assert_eq!(table.rules().len(), 1295, "协同高亮表的登记数量");
    let mut problems = Vec::new();
    for (id, rule) in table.rules() {
        if !names.contains_key(id) {
            problems.push(format!("{id} 在随包快照中无记录"));
        }
        if rule.zones.is_empty() {
            problems.push(format!("{id} zones 为空"));
        }
        for filter in rule.filters() {
            push_gen_pool_contradictions("HIGHLIGHT_RULES", id, filter, &mut problems);
            if let Some(key) = hm_core::rules::highlights::non_static_key(filter) {
                problems.push(format!("{id} 用了对局状态键 {key}"));
            }
        }
    }
    assert!(problems.is_empty(), "协同高亮表：\n{}", problems.join("\n"));
    // 登记进规则表：来源卡、点名的卡、虚拟机制集合、敌方指向法术清单（夹具存在性由 `every_table_id_exists_in_hsjson_fixture` 核）
    let registered: BTreeSet<String> = tables(&set).into_iter().map(|t| t.name).collect();
    assert!(registered.contains("HIGHLIGHT_RULES"));
    assert!(registered.contains("HIGHLIGHT_NAMED_IDS"));
    assert!(registered.contains("HIGHLIGHT_MECHANIC_SETS"));
    assert!(registered.contains("HIGHLIGHT_ENEMY_TARGET_SPELLS"));
}

/// 规则里用到的机制 / 种族 / 学派取值必须在「随包 enUS 快照出现过的值 ∪ 补充表」之内（用户 2026-11-08 裁定，线程 C 转达）：
/// 高亮表另纳入独立派生标签白名单；普通生成池不能借此通过不存在的机制取值。
/// 直接走原始 JSON（`data/rules/*.json` 全部文件、任意嵌套深度）：`mechanic` / `excludeMechanic` / `mechanics` /
/// `race` / `races` / `spellSchool` / 手牌条件的 `school`，装表逻辑丢掉的条目也一并核。
#[test]
fn rule_filter_values_exist_in_the_card_pool() {
    use hm_core::cards_db::{SUPPLEMENT_ACTIONS, SUPPLEMENT_TAGS};
    let path = repo_root!()
        .join("data")
        .join("cards-snapshot-enUS.json.gz");
    let file = std::fs::File::open(&path).expect("读随包 enUS 快照");
    let doc: serde_json::Value =
        serde_json::from_reader(flate2::read::GzDecoder::new(std::io::BufReader::new(file)))
            .expect("快照是 gzip JSON");
    let mut mechanics: BTreeSet<String> = SUPPLEMENT_TAGS
        .iter()
        .chain(SUPPLEMENT_ACTIONS.iter())
        .map(|s| (*s).to_owned())
        .collect();
    let mut races = BTreeSet::new();
    let mut schools = BTreeSet::new();
    for card in doc["cards"].as_array().expect("快照带 cards") {
        for m in card["mechanics"].as_array().into_iter().flatten() {
            if let Some(m) = m.as_str() {
                mechanics.insert(m.to_owned());
            }
        }
        for r in card["races"].as_array().into_iter().flatten() {
            if let Some(r) = r.as_str() {
                races.insert(r.to_owned());
            }
        }
        if let Some(r) = card["race"].as_str() {
            races.insert(r.to_owned());
        }
        if let Some(s) = card["spellSchool"].as_str() {
            schools.insert(s.to_owned());
        }
    }
    assert!(
        mechanics.len() > 100 && races.len() > 10 && schools.len() >= 7,
        "快照取值面塌了？"
    );

    fn walk(
        file: &str,
        path: &str,
        value: &serde_json::Value,
        universe: &[(&str, &BTreeSet<String>)],
        seen: &mut usize,
        out: &mut Vec<String>,
    ) {
        match value {
            serde_json::Value::Object(map) => {
                for (key, child) in map {
                    let here = format!("{path}.{key}");
                    let pool = match key.as_str() {
                        "mechanic" | "excludeMechanic" | "mechanics" => Some(universe[0].1),
                        "race" | "races" => Some(universe[1].1),
                        "spellSchool" | "school" => Some(universe[2].1),
                        _ => None,
                    };
                    if let Some(pool) = pool {
                        let values: Vec<&str> = match child {
                            serde_json::Value::String(s) => vec![s.as_str()],
                            serde_json::Value::Array(items) => {
                                items.iter().filter_map(serde_json::Value::as_str).collect()
                            }
                            _ => Vec::new(),
                        };
                        for v in values {
                            *seen += 1;
                            if !pool.contains(v) {
                                out.push(format!("{file}:{here} = {v}"));
                            }
                        }
                        continue;
                    }
                    walk(file, &here, child, universe, seen, out);
                }
            }
            serde_json::Value::Array(items) => {
                for (i, child) in items.iter().enumerate() {
                    walk(file, &format!("{path}[{i}]"), child, universe, seen, out);
                }
            }
            _ => {}
        }
    }

    let mut highlight_mechanics = mechanics.clone();
    highlight_mechanics.extend(
        hm_core::cards_db::HIGHLIGHT_TAGS
            .iter()
            .map(|s| (*s).to_owned()),
    );
    highlight_mechanics.extend(rules().highlights().mechanic_sets().keys().cloned());
    let mut seen = 0usize;
    let mut problems = Vec::new();
    let mut files = 0usize;
    for entry in std::fs::read_dir(hm_golden::rules_dir()).expect("读 data/rules") {
        let entry = entry.expect("目录项");
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.ends_with(".json") {
            continue;
        }
        files += 1;
        let text =
            std::fs::read_to_string(entry.path()).unwrap_or_else(|e| panic!("读 {name}：{e}"));
        let doc: serde_json::Value =
            serde_json::from_str(&text).unwrap_or_else(|e| panic!("{name} 不是 JSON：{e}"));
        let universe = [
            (
                "mechanic",
                if name == "highlights.json" {
                    &highlight_mechanics
                } else {
                    &mechanics
                },
            ),
            ("race", &races),
            ("spellSchool", &schools),
        ];
        walk(&name, "", &doc, &universe, &mut seen, &mut problems);
    }
    assert!(files >= 11, "只扫到 {files} 份规则文件？");
    assert!(seen >= 800, "只核到 {seen} 个取值，扫描面塌了？");
    assert!(
        problems.is_empty(),
        "规则取值不在随包快照 ∪ 补充表里（Firestone 自定义机制 / 快照没有的种族只会让过滤器恒空）：\n{}",
        problems.join("\n")
    );
}

/// 反证：`playerClassOrNeutral` 护栏对「没有 ids」「与别的职业口径并写」都报红，
/// 米米尔隆那种 `ids` + 本键的写法不报；藏在 `any` 子池 / 分支里同样查。
#[test]
fn player_class_or_neutral_guard_rejects_misuse() {
    let check = |json: serde_json::Value| -> Vec<String> {
        let filter: GenPoolFilter = serde_json::from_value(json).expect("过滤器应可反序列化");
        let mut out = Vec::new();
        push_gen_pool_contradictions("MANUAL_GENPOOL", "X", &filter, &mut out);
        out
    };
    assert!(
        check(serde_json::json!({ "playerClassOrNeutral": true, "ids": ["EX1_085"] })).is_empty()
    );
    assert!(check(serde_json::json!({ "ids": ["EX1_085"] })).is_empty());
    assert_eq!(
        check(serde_json::json!({ "playerClassOrNeutral": true, "type": "MINION" })).len(),
        1,
        "没有 ids"
    );
    assert_eq!(
        check(serde_json::json!({ "playerClassOrNeutral": true, "ids": [] })).len(),
        1,
        "ids 为空"
    );
    for clash in [
        serde_json::json!({ "anyClass": true }),
        serde_json::json!({ "classOnly": true }),
        serde_json::json!({ "excludePlayerClass": true }),
        serde_json::json!({ "poolClasses": ["MAGE"] }),
    ] {
        let mut filter = serde_json::json!({ "playerClassOrNeutral": true, "ids": ["EX1_085"] });
        for (k, v) in clash.as_object().expect("对象") {
            filter[k.as_str()] = v.clone();
        }
        assert_eq!(check(filter).len(), 1, "{clash}");
    }
    assert_eq!(
        check(serde_json::json!({ "any": [{ "ids": ["A"] }, { "playerClassOrNeutral": true }] }))
            .len(),
        1,
        "any 子池里没有 ids"
    );
    assert_eq!(
        check(serde_json::json!({
            "branches": [{ "label": "x", "filter": { "playerClassOrNeutral": true, "ids": ["A"], "anyClass": true } }]
        }))
        .len(),
        1,
        "分支里并写 anyClass"
    );
}

/// 米米尔隆 `BE_588`：名单是 Firestone 全体玩家合并观测，表里必须带 `playerClassOrNeutral`（H 01:21 (b)），
/// 从观测名单重新导入时别把这把开关丢了。
#[test]
fn mimiron_exact_ids_keep_the_player_class_trim() {
    let set = rules();
    let filter = set
        .gen_pool()
        .manual()
        .get("BE_588")
        .expect("BE_588 应在手写段");
    assert_eq!(
        filter.player_class_or_neutral,
        Some(true),
        "BE_588 名单要按本方职业 + 中立裁剪"
    );
    assert!(
        filter.ids.as_deref().is_some_and(|ids| !ids.is_empty()),
        "BE_588 应是点名 id 的规则"
    );
    assert!(
        hm_core::rules::gen_pool::gen_pool_needs_klass(filter),
        "职业拿不准时整块不出"
    );
}

#[test]
fn gen_pool_filters_are_not_self_contradictory() {
    let set = rules();
    let gp = set.gen_pool();
    let mut bad = Vec::new();
    for (id, filter) in gp.generated() {
        push_gen_pool_contradictions("GENERATED_GENPOOL", id, filter, &mut bad);
    }
    for (id, filter) in gp.manual() {
        push_gen_pool_contradictions("MANUAL_GENPOOL", id, filter, &mut bad);
    }
    assert!(bad.is_empty(), "生成池过滤器自相矛盾（IR-A2-01）：{bad:?}");
}

/// 生成池分支页签按 `pop.pool_<label>` 取文案——同一张卡的两支同名（`EDR_872`
/// 生命火花曾两支都叫 `spell`，页签显示两个「法术」）或 label 没有文案（退回原串）都算错。
#[test]
fn gen_pool_branch_labels_are_distinct_and_translated() {
    let set = rules();
    let locale = |lang: &str| -> serde_json::Value {
        let path = repo_root!().join("locales").join(format!("{lang}.json"));
        let text = std::fs::read_to_string(&path).expect("读 locales");
        serde_json::from_str(&text).expect("locales 不是合法 JSON")
    };
    let (zh, en) = (locale("zh-CN"), locale("en-US"));
    let mut problems = Vec::new();
    let mut branched = 0;
    for (id, f) in set.gen_pool().rules() {
        let Some(branches) = f.branches.as_deref() else {
            continue;
        };
        branched += 1;
        let mut seen = BTreeSet::new();
        for b in branches {
            if !seen.insert(b.label.as_str()) {
                problems.push(format!("{id}：分支 label {} 重复", b.label));
            }
            let key = format!("pop.pool_{}", b.label);
            for (lang, dict) in [("zh-CN", &zh), ("en-US", &en)] {
                if dict.get(&key).and_then(serde_json::Value::as_str).is_none() {
                    problems.push(format!("{id}：{lang} 缺文案 {key}"));
                }
            }
        }
    }
    assert!(
        branched >= 5,
        "带分支的生成池规则只有 {branched} 条，扫描面塌了？"
    );
    assert!(
        problems.is_empty(),
        "生成池分支页签：\n{}",
        problems.join("\n")
    );
}

/// `specialCounters.json` 的每张白名单都得登记进 `rule_tables()`——漏登记的表
/// （曾是 `LIBRAM_REDUCTION_COUNTER_CARDS`）逐表的 id 存在性 / 语义校验全都绕过。
#[test]
fn every_counter_table_is_registered() {
    let names: BTreeSet<String> = tables(&rules()).into_iter().map(|t| t.name).collect();
    let missing: Vec<&str> = hm_core::rules::special_counters::COUNTER_TABLE_NAMES
        .iter()
        .copied()
        .filter(|n| !names.contains(*n))
        .collect();
    assert!(missing.is_empty(), "未登记的计数器白名单：{missing:?}");
}

/// 还没按随包快照 build 逐条复核过的规则文件。补丁日按
/// `docs/rust/03-补丁日与规则维护.md` §3 第 7 行核对完，改文件头的 `gameBuild` / `verified`，
/// 并从这里删掉——清单过期（文件已跟上）同样会红。
const GAME_BUILD_EXEMPT: [(&str, &str); 0] = [];

/// 随包卡库快照（enUS）的 build。
fn card_snapshot_build() -> u64 {
    let path = repo_root!()
        .join("data")
        .join("cards-snapshot-enUS.json.gz");
    let file = std::fs::File::open(&path).expect("读随包 enUS 快照");
    let doc: serde_json::Value =
        serde_json::from_reader(flate2::read::GzDecoder::new(std::io::BufReader::new(file)))
            .expect("快照是 gzip JSON");
    doc["build"].as_u64().expect("快照头带 build")
}

/// 规则表登记的 `gameBuild` 不得落后于随包卡库快照，落后的文件必须显式豁免。
#[test]
fn rule_table_builds_are_not_behind_the_card_snapshot() {
    let snapshot = card_snapshot_build();
    let set = rules();
    let mut problems = Vec::new();
    let mut exempt_used = BTreeSet::new();
    for (file, t) in set.rule_tables_by_file() {
        let build: u64 = t
            .game_build
            .as_deref()
            .and_then(|b| b.parse().ok())
            .unwrap_or(0);
        if build >= snapshot {
            continue;
        }
        if GAME_BUILD_EXEMPT.iter().any(|(f, _)| *f == file) {
            exempt_used.insert(file);
            continue;
        }
        problems.push(format!(
            "{file}:{} gameBuild {build} < 快照 {snapshot}",
            t.name
        ));
    }
    assert!(
        problems.is_empty(),
        "规则表落后于随包快照（核对后改文件头，或写进 GAME_BUILD_EXEMPT 并说明理由）：\n{}",
        problems.join("\n")
    );
    for (file, why) in GAME_BUILD_EXEMPT {
        assert!(
            exempt_used.contains(file),
            "{file} 已跟上快照 build {snapshot}，删掉豁免（{why}）"
        );
    }
}

/* ───────────── 生成池两条语义护栏（剥前缀同一性 / 收藏源实算非空） ───────────── */

/// 随包 enUS 快照的「id → 英文名」（精确 id，不做别名回退）。
fn snapshot_en_names() -> std::collections::HashMap<String, String> {
    let path = repo_root!()
        .join("data")
        .join("cards-snapshot-enUS.json.gz");
    let file = std::fs::File::open(&path).expect("读随包 enUS 快照");
    let doc: serde_json::Value =
        serde_json::from_reader(flate2::read::GzDecoder::new(std::io::BufReader::new(file)))
            .expect("快照是 gzip JSON");
    doc["cards"]
        .as_array()
        .expect("快照带 cards")
        .iter()
        .filter_map(|c| Some((c["id"].as_str()?.to_owned(), c["name"].as_str()?.to_owned())))
        .collect()
}

/// 复刻标注（「[CORE 2024] Cheat Death」）不算改名：去掉再比（与 `cargo xtask build-genpool` 同口径）。
fn norm_card_name(name: &str) -> String {
    let t = name.trim();
    let t = match t.strip_prefix('[').and_then(|r| r.split_once(']')) {
        Some((_, rest)) => rest.trim(),
        None => t,
    };
    t.to_lowercase()
}

/// 一张规则表的键集合与查表口径：`exact_first` = 先精确 id 再剥前缀（生成池），
/// 否则只按剥前缀后的 id 查（其余各表）。
struct KeyedTable {
    name: String,
    exact_first: bool,
    keys: BTreeSet<String>,
}

/// 查 `variant` 时会不会落到 `key` 这一条上。
fn lookup_hits(table: &KeyedTable, variant: &str, key: &str) -> bool {
    let base = hm_core::card_id::strip_set_prefix(variant);
    if table.exact_first && table.keys.contains(variant) {
        return variant == key;
    }
    base == key
}

/// 护栏 (a)：任一表 id X 若快照里 X 与 `CORE_X` / `VAN_X` 英文名不同（不是同一张卡），
/// 那张不同名的变体就不得经剥前缀命中 X 的规则——必须以精确 id 另行登记（且该表先精确后剥前缀）。
fn prefix_collisions(
    tables: &[KeyedTable],
    names: &std::collections::HashMap<String, String>,
) -> Vec<String> {
    let mut out = Vec::new();
    for t in tables {
        for key in &t.keys {
            let Some(key_name) = names.get(key) else {
                continue;
            };
            let base = hm_core::card_id::strip_set_prefix(key);
            for variant in [
                base.to_owned(),
                format!("CORE_{base}"),
                format!("VAN_{base}"),
            ] {
                if variant == *key {
                    continue;
                }
                let Some(variant_name) = names.get(&variant) else {
                    continue;
                };
                if norm_card_name(variant_name) == norm_card_name(key_name) {
                    continue;
                }
                if lookup_hits(t, &variant, key) {
                    out.push(format!(
                        "{}:{key}（{key_name}）会被 {variant}（{variant_name}）按剥前缀命中——不是同一张卡，须按精确 id 分开登记",
                        t.name
                    ));
                }
            }
        }
    }
    out
}

/// 仓库全部规则表按查表口径分组：生成池两段合并成一张（运行期查的是合并表）。
fn keyed_tables(set: &RuleSet) -> Vec<KeyedTable> {
    let mut out = vec![KeyedTable {
        name: "GENPOOL（generated ∪ manual）".to_owned(),
        exact_first: true,
        keys: set.gen_pool().rules().keys().cloned().collect(),
    }];
    for (_, t) in set.rule_tables_by_file() {
        if t.name == "GENERATED_GENPOOL" || t.name == "MANUAL_GENPOOL" {
            continue;
        }
        out.push(KeyedTable {
            // 协同高亮按 `card_id_lookup_keys` 查：先精确 id，再剥前缀 / 换系列前缀
            exact_first: t.name == "DRAW_POOL_RULES" || t.name == "HIGHLIGHT_RULES",
            name: t.name.clone(),
            keys: t.ids.iter().cloned().collect(),
        });
    }
    out
}

#[test]
fn rule_ids_do_not_absorb_differently_named_prefix_variants() {
    let names = snapshot_en_names();
    let set = rules();
    let tables = keyed_tables(&set);
    assert!(tables.len() > 50, "规则表只有 {} 张？", tables.len());
    let problems = prefix_collisions(&tables, &names);
    assert!(
        problems.is_empty(),
        "剥前缀撞表（IR-A2-01 护栏 a）：\n{}",
        problems.join("\n")
    );
}

/// 独立核心卡已由共享 id 归一入口保护；护栏仍须拒绝尚未登记的异名别名碰撞。
/// 复刻标注造成的名字差（`[CORE 2024] Cheat Death`）不报。
#[test]
fn prefix_collision_guard_preserves_independent_cards_and_rejects_unknown_aliases() {
    let names: std::collections::HashMap<String, String> = [
        ("EDR_001", "Hopeful Dryad"),
        ("CORE_EDR_001", "Babbling Bookcase"),
        ("TEST_001", "Original Card"),
        ("CORE_TEST_001", "Independent Card"),
        ("LOOT_204", "Cheat Death"),
        ("CORE_LOOT_204", "[CORE 2024] Cheat Death"),
    ]
    .into_iter()
    .map(|(a, b)| (a.to_owned(), b.to_owned()))
    .collect();
    let table = |keys: &[&str], exact_first: bool| KeyedTable {
        name: "T".to_owned(),
        exact_first,
        keys: keys.iter().map(|k| (*k).to_owned()).collect(),
    };
    // 独立核心卡不再剥前缀，无论表是否先查精确 id，都不会命中树妖。
    for exact_first in [true, false] {
        assert!(prefix_collisions(&[table(&["EDR_001"], exact_first)], &names).is_empty());
        assert!(
            prefix_collisions(&[table(&["EDR_001", "CORE_EDR_001"], exact_first)], &names)
                .is_empty()
        );
    }
    // 未登记的异名变体仍会剥前缀；缺少精确条目必须报红。
    assert_eq!(
        prefix_collisions(&[table(&["TEST_001"], true)], &names).len(),
        1
    );
    // 修后：两条各按精确 id 登记
    assert!(prefix_collisions(&[table(&["TEST_001", "CORE_TEST_001"], true)], &names).is_empty());
    // 只剥前缀的表里，两条同登也救不回来（CORE_ 那条永远查不到）
    assert_eq!(
        prefix_collisions(&[table(&["TEST_001", "CORE_TEST_001"], false)], &names).len(),
        1
    );
    // 复刻标注不算改名
    assert!(prefix_collisions(&[table(&["LOOT_204"], false)], &names).is_empty());
}

/// 收藏源部分在 Wild、给定职业下实算的卡 id；对局内来源（牌库 / 墓地 / 已打出 …）返回 `None`。
/// `any` 子池与运行期同口径（`merged_for_any_branch`），`ids` 固定集走精确 id。
fn collectible_pool_ids(
    db: &hm_data::cards::CardsDb,
    filter: &GenPoolFilter,
    klass: &str,
) -> Option<Vec<String>> {
    use hm_core::rules::gen_pool::GenPoolSource;
    use hm_core::CardsDb as _;
    if filter.branches.as_deref().is_some_and(|b| !b.is_empty()) {
        return None;
    }
    if let Some(any) = filter.any.as_deref().filter(|a| !a.is_empty()) {
        let mut out = Vec::new();
        let mut resolvable = false;
        for sub in any {
            if let Some(part) = collectible_pool_ids(db, &filter.merged_for_any_branch(sub), klass)
            {
                resolvable = true;
                out.extend(part);
            }
        }
        return resolvable.then_some(out);
    }
    if filter.source == Some(GenPoolSource::Past) {
        return db
            .past_pool(&filter.without_source(), Some(klass))
            .map(|cards| cards.into_iter().map(|c| c.id).collect());
    }
    if filter.source.unwrap_or(GenPoolSource::Collectible) != GenPoolSource::Collectible {
        return None;
    }
    if let Some(ids) = filter.ids.as_deref().filter(|i| !i.is_empty()) {
        return Some(
            ids.iter()
                .filter(|id| db.get(id).is_some())
                .cloned()
                .collect(),
        );
    }
    // Runtime COST is resolved by Tracker, not by a stateless database. Check the
    // collectible basis here; exact state, empty buckets and unknowns live in card_support.
    let mut basis = filter.collectible_filter_at_build(db.build)?;
    basis.cost_state = None;
    basis.relative_cost = None;
    basis.exclude_starting_deck = None;
    basis.exclude_opponent_deck = None;
    Some(
        db.collectible_pool(&basis, hm_core::cards_db::CardPoolFormat::Wild, Some(klass))
            .into_iter()
            .map(|c| c.id)
            .collect(),
    )
}

/// 「该卡本职业」：多职业卡取 `classes`，单职业卡取 `cardClass`；中立（或查不到职业）取全部职业，
/// 任一职业下非空即可。
fn own_classes(db: &hm_data::cards::CardsDb, card_id: &str) -> Vec<String> {
    let card = db.get(card_id).or_else(|| db.get_by_alias(card_id));
    let multi: Vec<String> = card
        .and_then(|c| c.classes.clone())
        .unwrap_or_default()
        .into_iter()
        .filter(|k| CLASSES.contains(&k.as_str()))
        .collect();
    if !multi.is_empty() {
        return multi;
    }
    match card.and_then(|c| c.card_class.clone()) {
        Some(k) if CLASSES.contains(&k.as_str()) => vec![k],
        _ => CLASSES.iter().map(|k| (*k).to_owned()).collect(),
    }
}

/// 护栏 (c) 的判定：返回「收藏源、本职业下实算为空」的规则（分支逐支判），与参与判定的份数。
fn empty_collectible_rules<'a>(
    db: &hm_data::cards::CardsDb,
    rules: impl IntoIterator<Item = (&'a String, &'a GenPoolFilter)>,
) -> (usize, Vec<String>) {
    let mut checked = 0usize;
    let mut empty = Vec::new();
    for (id, filter) in rules {
        let parts: Vec<(Option<&str>, &GenPoolFilter)> = match filter.branches.as_deref() {
            Some(b) if !b.is_empty() => b
                .iter()
                .map(|b| (Some(b.label.as_str()), &b.filter))
                .collect(),
            _ => vec![(None, filter)],
        };
        let classes = own_classes(db, id);
        for (label, part) in parts {
            let pools: Vec<Option<Vec<String>>> = classes
                .iter()
                .map(|k| collectible_pool_ids(db, part, k))
                .collect();
            if pools.iter().all(Option::is_none) {
                continue;
            }
            checked += 1;
            if !pools.iter().flatten().any(|p| !p.is_empty()) {
                empty.push(match label {
                    Some(l) => format!("{id}[{l}]"),
                    None => id.clone(),
                });
            }
        }
    }
    (checked, empty)
}

/// 护栏 (c)：每条收藏源生成池规则在生产 enUS 快照、该卡本职业下实算池非空（Wild）。
/// 自相矛盾 / 写错字段的过滤器（如修前的 `TLC_479`）弹层只会说「没有符合条件的可收藏牌」。
#[test]
fn collectible_gen_pool_rules_are_non_empty_on_the_snapshot() {
    let db = production_db();
    let set = rules();
    let (checked, empty) = empty_collectible_rules(&db, set.gen_pool().rules());
    // 2026-09-24 仓库表：395 条（分支逐支计）
    assert!(
        checked >= 300,
        "收藏源规则只判到 {checked} 条，扫描面塌了？"
    );
    assert!(
        empty.is_empty(),
        "收藏源生成池在快照上实算为空（IR-A2-01 护栏 c）：{empty:?}"
    );
}

/// 反证：护栏 (c) 对修前 `TLC_479` 的过滤器（`type:SPELL + race:BEAST + spellSchool:FEL`）报红。
#[test]
fn empty_pool_guard_rejects_the_pre_fix_tlc_479_filter() {
    let db = production_db();
    let bad: GenPoolFilter = serde_json::from_value(serde_json::json!({
        "anyClass": true, "spellSchool": "FEL", "race": "BEAST", "type": "SPELL", "excludeSelf": false
    }))
    .expect("过滤器应可反序列化");
    let id = "TLC_479".to_owned();
    let (checked, empty) = empty_collectible_rules(&db, [(&id, &bad)]);
    assert_eq!((checked, empty), (1, vec!["TLC_479".to_owned()]));
}

/// 卡文写的是「直接上场的随机 / 发现随从」：召唤随机随从、召唤 N 费随从（随机不言自明）、填满战场、
/// 发现后召唤 / 孵化、场上变形成随机 / 相邻费用的随从。句号、分号、引号不跨（`AT_062` 召唤的蛛网蜘蛛
/// 带「亡语：获得随机野兽」是进手）。
const SUMMON_INTO_PLAY_TEXT: [&str; 5] = [
    r#"(?i)\bsummons?\b[^.;"]*\brandom\b"#,
    r"(?i)\bsummons? (?:a|an|two|three|\d+) \d+-cost\b",
    r#"(?i)\bfill\b[^.;"]*\bboard with\b"#,
    r#"(?i)\bdiscover\b[^.;"]*\b(?:to summon|and summon|to hatch)\b|\bsummon (?:it|them|two copies of it)\b"#,
    r#"(?i)\btransforms?\b[^.;"]*\b(?:random|that costs?|ones that cost|into ones)\b"#,
];

/// 命中 [`SUMMON_INTO_PLAY_TEXT`] 而允许巨型的来源。手牌 / 牌库变形不直接上场，
/// 王冠和充能召唤的发现池有公开实盘统计支持。
/// 登记的例外必须仍然命中且没有写禁配。
const COLOSSAL_GUARD_EXCEPTIONS: [(&str, &str); 16] = [
    ("DRG_062", "牌库里的中立牌变形成随机本职业牌，不上场"),
    ("DRG_092", "抽到的牌在手牌里变形成随机传说随从，不上场"),
    ("EDR_493", "手牌里的随从变形成随机恶魔，不上场"),
    ("EDR_873", "牌库里的中立牌变形成随机德鲁伊牌，不上场"),
    (
        "LOOT_998j",
        "原版王冠与 VAC_702t 卡文一致，Firestone 两个模块均先发现再召唤复制，公开汇总有巨型实选",
    ),
    ("OG_123", "每回合在手牌里变形成随机随从，不上场"),
    ("SC_003", "入手的是幼虫，虫群候选用于该实体后续的手牌变形"),
    (
        "SC_003t",
        "244584 狂野原局逐回合变形时，幼虫实体一直留在手牌",
    ),
    (
        "SW_035",
        "Firestone 256589 的构筑发现统计记录 TID_712 出选 22 次、实选 18 次",
    ),
    ("SW_078", "牌库里的随从变形成随机龙，不上场"),
    ("TOY_388", "先从牌库抽随从，再在手牌里变形成随机传说随从"),
    ("WON_026", "每回合在手牌里变形成随机 3 费随从，不上场"),
    ("WON_039", "每回合在手牌里变形成随机 2 费随从，不上场"),
    ("WON_077", "每回合在手牌里变形成随机 4 费随从，不上场"),
    ("TTN_485", "手牌里的随从按费用变形，不上场"),
    (
        "VAC_702t",
        "Firestone 256589 的发现观测含 10 张可收藏巨型传说随从，共 194 次",
    ),
];

/// 收藏源 / 过去源的随从叶子（分支各算一片、`any` 子池按运行期 `merged_for_any_branch` 合并）
/// 是否都带 `randomToBoard`；点名 id 的固定集与显式巨型池（`CATA_EVENT_000`）不算。
/// 返回 `(叶子数, 缺禁配的叶子数)`。
///
/// 「不限牌型」的叶子（既没写 `type` 也没写 `types`）也算随从叶子：这样的池什么类型都出得来，自然也
/// 抽得到巨型随从。只写「牌」的池不再补 `types: [MINION, SPELL, WEAPON]` 之后这类叶子变多，
/// 直接上场却不限类型的池与写明随从的池一样要禁配。
fn colossal_coverage(filter: &GenPoolFilter) -> (usize, usize) {
    use hm_core::rules::gen_pool::GenPoolSource;
    if let Some(branches) = filter.branches.as_deref().filter(|b| !b.is_empty()) {
        return branches
            .iter()
            .map(|b| colossal_coverage(&b.filter))
            .fold((0, 0), |(a, b), (c, d)| (a + c, b + d));
    }
    if let Some(any) = filter.any.as_deref().filter(|a| !a.is_empty()) {
        return any
            .iter()
            .map(|sub| colossal_coverage(&filter.merged_for_any_branch(sub)))
            .fold((0, 0), |(a, b), (c, d)| (a + c, b + d));
    }
    let collectible = matches!(
        filter.source,
        None | Some(GenPoolSource::Collectible | GenPoolSource::Past)
    );
    let untyped =
        filter.card_type.is_none() && filter.types.as_deref().is_none_or(|t| t.is_empty());
    let minion = untyped
        || filter.card_type.as_deref() == Some("MINION")
        || filter
            .types
            .as_deref()
            .is_some_and(|t| t.iter().any(|x| x == "MINION"));
    let explicit = filter.ids.as_deref().is_some_and(|i| !i.is_empty())
        || filter.mechanic.as_deref() == Some("COLOSSAL");
    if !collectible || !minion || explicit {
        return (0, 0);
    }
    let covered = filter.random_to_board == Some(true);
    (1, usize::from(!covered))
}

/// 直接上场的随机 / 发现随从池用 `randomToBoard` 排除巨型与须由战吼启动的休眠牌。
///
/// 依据：官方 28.0.2 补丁同一批修了两条——许愿井（进手）「couldn't be created」是 bug，Glaciate /
/// Azerite Ox「could summon Colossal minions directly into play」也是 bug；27.0.2 / 28.2 又给
/// `TTN_429t3`、`AT_018` / `WON_063` 补同样的修正。项目口径（`card-support-questions.md` Q8）据此定为：
/// 直接上场的随机生成不取巨型，进手 / 进牌库的不限。新卡命中卡文而缺禁配时这里红：补禁配，或写明理由
/// 登进 [`COLOSSAL_GUARD_EXCEPTIONS`]（拿不准就补禁配：界面只显示确定的候选，不显示比猜着显示稳）。
#[test]
fn summon_into_play_pools_exclude_colossal() {
    let set = rules();
    let cards = fixture();
    let patterns: Vec<Regex> = SUMMON_INTO_PLAY_TEXT.iter().map(|p| re(p)).collect();
    let exceptions: IndexMap<&str, &str> = COLOSSAL_GUARD_EXCEPTIONS.into_iter().collect();
    let mut matched = 0usize;
    let mut missing = Vec::new();
    let mut live_exceptions = BTreeSet::new();
    for (id, filter) in set.gen_pool().rules() {
        let text = cards.get(id).and_then(|c| c.text.as_deref()).unwrap_or("");
        if !patterns.iter().any(|p| p.is_match(text)) {
            continue;
        }
        let (leaves, uncovered) = colossal_coverage(filter);
        if leaves == 0 {
            continue;
        }
        matched += 1;
        if uncovered == 0 {
            continue;
        }
        if exceptions.contains_key(id.as_str()) {
            live_exceptions.insert(id.as_str());
            continue;
        }
        missing.push(format!("{id}（{} / {leaves} 片缺禁配）：{text}", uncovered));
    }
    // 2026-11-07 仓库表：220 条命中（含 93 条生成段）
    assert!(
        matched >= 150,
        "只命中 {matched} 条上场类随从池，扫描面塌了？"
    );
    assert!(
        missing.is_empty(),
        "直接上场的随机 / 发现随从池缺 randomToBoard（补禁配，或附理由登进 COLOSSAL_GUARD_EXCEPTIONS）：\n{}",
        missing.join("\n")
    );
    let stale: Vec<&str> = exceptions
        .keys()
        .copied()
        .filter(|id| !live_exceptions.contains(id))
        .collect();
    assert!(
        stale.is_empty(),
        "COLOSSAL_GUARD_EXCEPTIONS 里这些 id 已不命中卡文或已写了禁配，删掉：{stale:?}"
    );
    for (id, reason) in COLOSSAL_GUARD_EXCEPTIONS {
        assert!(!reason.trim().is_empty(), "{id} 的例外没写理由");
    }
}

/// 反证：守卫对修前的 `BE_781t10`（召唤两个随机 9 费随从、没写禁配）与分支 / `any` 子池都能判出缺口，
/// 对不限牌型的叶子也判，对明确不含随从的、点名 id 的固定集与显式巨型池不报。
#[test]
fn colossal_coverage_sees_through_branches_and_skips_explicit_pools() {
    let f = |v: serde_json::Value| -> GenPoolFilter {
        serde_json::from_value(v).expect("过滤器应可反序列化")
    };
    assert_eq!(
        colossal_coverage(&f(serde_json::json!({
            "anyClass": true, "cost": 9, "type": "MINION", "excludeSelf": false
        }))),
        (1, 1)
    );
    assert_eq!(
        colossal_coverage(&f(serde_json::json!({ "anyClass": true, "cost": 3 }))),
        (1, 1),
        "不限牌型的池也出得来随从"
    );
    assert_eq!(
        colossal_coverage(&f(serde_json::json!({
            "anyClass": true, "cost": 3, "randomToBoard": true
        }))),
        (1, 0),
        "不限牌型但写了禁配"
    );
    assert_eq!(
        colossal_coverage(&f(serde_json::json!({ "types": ["SPELL"] }))),
        (0, 0),
        "明确不含随从"
    );
    assert_eq!(
        colossal_coverage(&f(
            serde_json::json!({ "anyClass": true, "type": "WEAPON" })
        )),
        (0, 0),
        "明确不含随从（单类型）"
    );
    assert_eq!(
        colossal_coverage(&f(serde_json::json!({
            "anyClass": true, "cost": 9, "type": "MINION", "excludeSelf": false, "randomToBoard": true
        }))),
        (1, 0)
    );
    assert_eq!(
        colossal_coverage(&f(serde_json::json!({ "branches": [
            { "label": "cost6", "filter": { "anyClass": true, "cost": 6, "type": "MINION", "randomToBoard": true } },
            { "label": "cost5", "filter": { "anyClass": true, "cost": 5, "type": "MINION" } },
            { "label": "spell", "filter": { "anyClass": true, "cost": 5, "type": "SPELL" } }
        ] }))),
        (2, 1),
        "分支逐支判，法术支不算"
    );
    assert_eq!(
        colossal_coverage(&f(serde_json::json!({
            "anyClass": true, "randomToBoard": true,
            "any": [{ "race": "BEAST", "type": "MINION" }, { "race": "DRAGON", "type": "MINION" }]
        }))),
        (2, 0),
        "any 子池继承父级的禁配"
    );
    assert_eq!(
        colossal_coverage(&f(
            serde_json::json!({ "source": "deck", "type": "MINION" })
        )),
        (0, 0),
        "牌库来源召唤的就是牌库里那张"
    );
    assert_eq!(
        colossal_coverage(&f(serde_json::json!({
            "source": "past", "type": "MINION", "mechanic": "COLOSSAL", "anyClass": true
        }))),
        (0, 0),
        "显式巨型池"
    );
    assert_eq!(
        colossal_coverage(&f(
            serde_json::json!({ "ids": ["TSC_937"], "type": "MINION" })
        )),
        (0, 0),
        "点名固定集"
    );
}

/// 一条生成池规则里点名的 id（根、分支、`any` 子池），连同它所在的键，给守卫逐张核系列。
fn explicit_ids_of<'a>(key: &str, filter: &'a GenPoolFilter, out: &mut Vec<(String, &'a str)>) {
    if let Some(ids) = filter.ids.as_deref() {
        out.extend(ids.iter().map(|id| (key.to_owned(), id.as_str())));
    }
    for b in filter.branches.as_deref().unwrap_or_default() {
        explicit_ids_of(&format!("{key}@{}", b.label), &b.filter, out);
    }
    for sub in filter.any.as_deref().unwrap_or_default() {
        explicit_ids_of(&format!("{key}/any"), sub, out);
    }
}

/// 点名 id 的生成池（`ids`）走白名单、不经普通池的不可生成系列过滤
/// （`cards_db.rs` `UNGENERATABLE_SETS`），所以表里不许出现英雄皮肤（`set: HERO_SKINS`）——它们只能选作
/// 英雄，任何效果都生成不出来。米米尔隆 `BE_588` 的 Firestone 观测名单里曾混进 4 张（`HERO_05` /
/// `HERO_05ax` / `HERO_05bm` / `HERO_05ce`，各观测 1 次，HSJSON 标 `collectible: true` 才没被当噪声剔掉），
/// 2026-11-08 删去（292 → 288）；再从观测名单导入时这里红。系列以随包 enUS 快照为准（全卡都在，刚加进表、
/// 夹具还没重生成的 id 也能判），快照里没有的再看夹具。
#[test]
fn explicit_gen_pool_ids_never_name_hero_skins() {
    let set = rules();
    let cards = fixture();
    let db = production_db();
    let mut named = Vec::new();
    for (id, filter) in set.gen_pool().rules() {
        explicit_ids_of(id, filter, &mut named);
    }
    assert!(
        named.len() >= 400,
        "只扫到 {} 个点名 id，扫描面塌了？",
        named.len()
    );
    let set_of = |id: &str| -> Option<String> {
        db.get(id)
            .and_then(|c| c.set.clone())
            .or_else(|| cards.get(id).and_then(|c| c.set.clone()))
    };
    let skins: Vec<String> = named
        .iter()
        .filter(|(_, id)| set_of(id).as_deref() == Some("HERO_SKINS"))
        .map(|(key, id)| format!("{key}:{id}"))
        .collect();
    assert!(
        skins.is_empty(),
        "生成池点名了英雄皮肤（HERO_SKINS 生成不出来，从名单里删掉）：{skins:?}"
    );
    // 米米尔隆名单本身：288 张、无重复、没有英雄皮肤
    let mimiron = set
        .gen_pool()
        .gen_pool_of("BE_588")
        .and_then(|f| f.ids.clone())
        .expect("BE_588 应是点名 id 的规则");
    assert_eq!(mimiron.len(), 288, "BE_588 名单张数");
    assert_eq!(
        mimiron.iter().collect::<BTreeSet<_>>().len(),
        mimiron.len(),
        "BE_588 名单有重复"
    );
    assert!(
        mimiron.iter().all(|id| !id.starts_with("HERO_")),
        "BE_588 名单仍含英雄皮肤"
    );
}

fn is_exact_coin_highlight(
    id: &str,
    rule: &hm_core::rules::highlights::HighlightRule,
    filter: &GenPoolFilter,
) -> bool {
    use hm_core::rules::highlights::HighlightZone::{Deck, Hand};
    let coin_filter = GenPoolFilter {
        mechanic: Some("IS_COIN".to_owned()),
        ..GenPoolFilter::default()
    };
    match (id, rule.zones.as_slice()) {
        ("JAIL_503", [Hand]) => *filter == coin_filter,
        ("JAIL_504", [Hand, Deck]) => {
            *filter == coin_filter
                || *filter
                    == GenPoolFilter {
                        any: Some(vec![
                            coin_filter,
                            GenPoolFilter {
                                ids: Some(vec!["CFM_630".to_owned()]),
                                ..GenPoolFilter::default()
                            },
                        ]),
                        ..GenPoolFilter::default()
                    }
        }
        _ => false,
    }
}

#[test]
fn every_highlight_branch_matches_a_collectible_card_or_the_exact_coin_set() {
    use hm_core::cards_db::CardsDb as _;
    let db = production_db();
    let names = snapshot_en_names();
    let candidates: Vec<_> = names
        .keys()
        .filter_map(|id| db.get(id))
        .filter(|c| c.collectible)
        .collect();
    let table: serde_json::Value =
        serde_json::from_str(include_str!("../../hm-data/data/firestone-card-tags.json"))
            .expect("tag table");
    let build = hm_data::cards::db::PAST_SETS_BUILD.to_string();
    let entries = table["builds"]
        .as_object()
        .expect("exact builds")
        .values()
        .find(|entry| entry["hsBuild"] == build.as_str())
        .expect("exact highlight tags for the bundled build")["cards"]
        .as_object()
        .expect("exact entries");
    // Generated treasures can be held alongside collectible copy sources.
    // Check the exact IDs reach the runtime database through both identity gates.
    let mut copy_sources = std::collections::BTreeSet::new();
    for (id, row) in entries {
        if !row["tags"]
            .as_array()
            .expect("tags")
            .iter()
            .any(|v| v == "COPIES_FROM_OPPONENT")
        {
            continue;
        }
        let card = db
            .get(id)
            .expect("copy supplier exists in bundled snapshot");
        assert_eq!(card.id, *id);
        assert_eq!(Some(card.dbf_id), row["dbfId"].as_i64());
        assert!(db
            .highlight_tags(id)
            .expect("exact tag facts")
            .iter()
            .any(|t| t == "COPIES_FROM_OPPONENT"));
        copy_sources.insert(id.as_str());
    }
    assert_eq!(copy_sources.len(), 56);
    assert!(copy_sources.contains("VAC_464t10") && copy_sources.contains("ONY_005ta10"));
    let coins: Vec<_> = entries
        .iter()
        .filter(|(_, row)| {
            row["tags"]
                .as_array()
                .expect("tags")
                .iter()
                .any(|v| v == "IS_COIN")
        })
        .map(|(id, row)| {
            let card = db.get(id).expect("coin exists in bundled snapshot");
            assert_eq!(card.id, *id);
            assert_eq!(Some(card.dbf_id), row["dbfId"].as_i64());
            assert!(!card.collectible);
            assert!(db
                .highlight_tags(id)
                .expect("exact tag facts")
                .iter()
                .any(|tag| tag == "IS_COIN"));
            card
        })
        .collect();
    assert_eq!(coins.len(), 69);
    assert!(coins.iter().any(|c| c.id == "BE_COIN4"));
    let set = rules();
    let coin_rule = set
        .highlights()
        .highlight_of("JAIL_503")
        .expect("coin source");
    let coin_branch = coin_rule.filters().next().expect("JAIL_503 coin branch");
    assert!(is_exact_coin_highlight("JAIL_503", coin_rule, coin_branch));
    let jail504 = set.highlights().highlight_of("JAIL_504").unwrap();
    let jail504_branch = jail504.filters().next().expect("JAIL_504 coin branch");
    assert!(is_exact_coin_highlight("JAIL_504", jail504, jail504_branch));
    assert!(
        !is_exact_coin_highlight("OTHER", coin_rule, coin_branch),
        "ordinary empty rules have no token exception"
    );
    let mut changed = coin_rule.clone();
    changed
        .zones
        .push(hm_core::rules::highlights::HighlightZone::Deck);
    assert!(!is_exact_coin_highlight("JAIL_503", &changed, coin_branch));
    let mut bad_filter = coin_branch.clone();
    bad_filter.mechanic = Some("NO_MATCH".into());
    assert!(!is_exact_coin_highlight("JAIL_503", coin_rule, &bad_filter));
    let mut empty = Vec::new();
    for (id, rule) in set.highlights().rules() {
        for (index, filter) in rule.filters().enumerate() {
            let matches = |card: &&hm_core::cards_db::CardData| {
                set.highlight_filter_matches(&db, card, filter) == Some(true)
            };
            let regular = candidates.iter().any(matches);
            let exact_coins =
                is_exact_coin_highlight(id, rule, filter) && coins.iter().all(matches);
            let fixed_token = match id.as_str() {
                "CAP_401" | "CAP_406" | "CAP_406e" => Some("CAP_400t2t"),
                "CAP_103" | "CAP_106" | "CAP_107" => Some("CAP_107t"),
                "TIME_890" => Some("TIME_890t2"),
                "TIME_890t2" => Some("TIME_890t"),
                _ => None,
            };
            let exact_token = fixed_token.is_some_and(|token| {
                filter
                    == &GenPoolFilter {
                        ids: Some(vec![token.to_owned()]),
                        ..Default::default()
                    }
                    && db.get(token).as_ref().is_some_and(matches)
            });
            if !regular && !exact_coins && !exact_token {
                empty.push(format!("{id} branch {index}"));
            }
        }
    }
    assert!(empty.is_empty(), "zero-match highlight branches: {empty:?}");
}

#[test]
fn conjunction_guard_checks_conflicts_across_terms() {
    for value in [
        serde_json::json!({"all":[{"type":"SPELL"},{"race":"BEAST"}]}),
        serde_json::json!({"all":[{"mechanic":"BATTLECRY"},{"excludeMechanic":"BATTLECRY"}]}),
        serde_json::json!({"all":[{"minAttack":4},{"maxAttack":2}]}),
        serde_json::json!({"all":[{"cost":1},{"cost":2}]}),
        serde_json::json!({"all":[{"type":"SPELL"},{"all":[{"race":"BEAST"}]}]}),
    ] {
        let filter = serde_json::from_value(value).expect("filter");
        let mut out = Vec::new();
        push_gen_pool_contradictions("HIGHLIGHT_RULES", "X", &filter, &mut out);
        assert!(!out.is_empty());
    }
    let filter = serde_json::from_value(
        serde_json::json!({"all":[{"mechanic":"BATTLECRY"},{"mechanic":"REF_DISCOVER"}]}),
    )
    .expect("filter");
    let mut out = Vec::new();
    push_gen_pool_contradictions("HIGHLIGHT_RULES", "X", &filter, &mut out);
    assert!(
        out.is_empty(),
        "distinct required mechanics can coexist: {out:?}"
    );
}

#[test]
fn arena_reprints_pairs_match_bundled_snapshot() {
    let doc: serde_json::Value =
        serde_json::from_str(include_str!("../../hm-data/data/arena-reprints.json"))
            .expect("arena-reprints.json 应为合法 JSON");
    assert_eq!(doc["version"].as_i64(), Some(1));
    assert!(
        doc["verifiedBuild"].as_i64().is_some_and(|b| b > 0),
        "verifiedBuild 必填且为正整数"
    );
    let pairs = doc["pairs"].as_array().expect("pairs 数组");
    assert!(!pairs.is_empty(), "arena-reprints.json 不得为空");
    let db = production_db();
    let mut seen_keys = BTreeSet::new();
    for pair in pairs {
        let arr = pair.as_array().expect("等价对为二元数组");
        assert_eq!(arr.len(), 2, "等价对长度必须为 2：{pair}");
        let left_key = arr[0].as_str().expect("左键");
        let right_id = arr[1].as_str().expect("右卡号");
        assert_eq!(
            hm_core::card_id::strip_set_prefix(left_key),
            left_key,
            "左键必须是剥掉系列前缀后的基键（否则 arena_stat_id_keys 永远命中不了）：{left_key}"
        );
        assert!(
            seen_keys.insert(left_key.to_owned()),
            "arena-reprints.json 存在重复左键：{left_key}"
        );
        assert_ne!(left_key, right_id, "等价对不得自反：{left_key}");
        let left = db
            .get(left_key)
            .or_else(|| db.get(&format!("CORE_{left_key}")))
            .unwrap_or_else(|| {
                panic!("arena-reprints.json 左键 {left_key}（及 CORE_{left_key}）均不在随包快照中")
            });
        let right = db
            .get(right_id)
            .unwrap_or_else(|| panic!("arena-reprints.json 右侧卡号不在随包快照中：{right_id}"));
        assert_ne!(left.id, right.id, "等价对左右指向同一张卡：{}", left.id);
        assert_eq!(left.card_type, right.card_type, "{} vs {right_id}", left.id);
        assert_eq!(
            left.card_class, right.card_class,
            "{} vs {right_id}",
            left.id
        );
        assert_eq!(left.cost, right.cost, "{} vs {right_id}", left.id);
        assert_eq!(left.attack, right.attack, "{} vs {right_id}", left.id);
        assert_eq!(left.health, right.health, "{} vs {right_id}", left.id);
        assert_eq!(left.rarity, right.rarity, "{} vs {right_id}", left.id);
    }
}
