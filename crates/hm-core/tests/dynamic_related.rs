//! `Tracker::dynamic_related` 六支分派的单点断言（W2-core 补齐 drawpool / genpool /
//! affected 三支之后）。
//!
//! 金标 `vm.json` 只比 11 个 VM 键，**不含** `dynamicRelated`（它是卡图弹层的按需查询，
//! 不进热帧），所以这条路径没有对拍兜底，只能逐分支写断言。
//!
//! 规则表用**仓库里的真表**（`data/rules`）而不是合成表：分派顺序的对错只有在真表的
//! 「同一张卡同时登记了两类规则」上才看得出来，合成表容易把 bug 一起合成没了。
//! 用到的四张卡（`EX1_145` / `DAL_752` / `LOOT_211` / `DAL_173` / `AV_207`）的规则在
//! 文件头逐条注明，赛季改表时这些断言会红——那正是要人看一眼的时候。

use hm_core::cards_db::{BgMinionPool, CardData, CardPoolFormat, CardsDb, RelatedGroups};
use hm_core::deckstring::{encode_deckstring, DeckDefinition};
use hm_core::events::PowerEvent;
use hm_core::rules::gen_pool::{card_matches_gen_pool, gen_pool_card_of, GenPoolFilter};
use hm_core::rules::RuleSet;
use hm_core::tracker::deckstring_impl::HmDeckstring;
use hm_core::tracker::Tracker;
use hm_core::types::{AffectKind, DynamicRelatedKind, PoolSource};
use indexmap::IndexMap;
use std::path::PathBuf;

/* ───────────────────────────── 夹具 ───────────────────────────── */

#[derive(Debug, Default)]
struct TinyDb {
    by_id: IndexMap<String, CardData>,
}

impl TinyDb {
    fn with(cards: Vec<CardData>) -> Self {
        Self {
            by_id: cards.into_iter().map(|c| (c.id.clone(), c)).collect(),
        }
    }
}

impl CardsDb for TinyDb {
    fn get(&self, card_id: &str) -> Option<&CardData> {
        self.by_id.get(card_id)
    }
    fn get_by_alias(&self, card_id: &str) -> Option<&CardData> {
        hm_core::card_id::card_id_lookup_keys(card_id)
            .into_iter()
            .find_map(|k| self.by_id.get(&k))
    }
    fn get_by_dbf(&self, dbf_id: i64) -> Option<&CardData> {
        self.by_id.values().find(|c| c.dbf_id == dbf_id)
    }
    fn related_groups_of(&self, _card_id: &str) -> RelatedGroups {
        RelatedGroups::default()
    }
    fn secrets_of_class(&self, _class: &str, _format: CardPoolFormat) -> Vec<CardData> {
        Vec::new()
    }
    /// 口径同 `hm_data` / 夹具库：可收藏、格式合法、过滤器命中，按（费用，卡名）排序。
    fn collectible_pool(
        &self,
        filter: &GenPoolFilter,
        format: CardPoolFormat,
        klass: Option<&str>,
    ) -> Vec<CardData> {
        if format == CardPoolFormat::None {
            return Vec::new();
        }
        let mut out: Vec<CardData> = self
            .by_id
            .values()
            .filter(|c| c.collectible)
            .filter(|c| card_matches_gen_pool(&gen_pool_card_of(c), filter, klass))
            .cloned()
            .collect();
        out.sort_by(|a, b| a.cost.cmp(&b.cost).then_with(|| a.name.cmp(&b.name)));
        out
    }
    fn class_of(&self, card_id: &str) -> Option<String> {
        self.get_by_alias(card_id)
            .and_then(|c| c.card_class.clone())
    }
    fn is_dark_gift(&self, _card_id: &str) -> bool {
        false
    }
    fn pool_looks_like_dark_gifts(&self, _ids: &[&str]) -> bool {
        false
    }
    fn special_pool_key(&self, _ids: &[&str]) -> Option<String> {
        None
    }
    fn is_standard_set(&self, _set: &str) -> bool {
        true
    }
    fn bg_minions_by_tier(&self) -> BgMinionPool {
        BgMinionPool::default()
    }
}

fn repo_rules() -> RuleSet {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("data")
        .join("rules");
    let rules = RuleSet::load(&dir);
    assert!(
        rules.rule_data_issues().is_empty(),
        "仓库规则表应当干净：{:?}",
        rules.rule_data_issues()
    );
    rules
}

fn card(id: &str, dbf: i64, name: &str, cost: i64, card_type: &str) -> CardData {
    CardData {
        id: id.into(),
        dbf_id: dbf,
        name: name.into(),
        cost,
        card_type: Some(card_type.into()),
        card_class: Some("MAGE".into()),
        collectible: true,
        ..CardData::default()
    }
}

fn with_mechanic(mut c: CardData, m: &str) -> CardData {
    c.mechanics = Some(vec![m.into()]);
    c
}

fn deck_cards() -> Vec<CardData> {
    vec![
        // 查询卡本身（弹层里点的那张）
        card("EX1_145", 901, "预备", 0, "SPELL"),
        card("DAL_752", 902, "卡组减费随从", 3, "MINION"),
        card("LOOT_211", 903, "抽随从", 2, "SPELL"),
        card("DAL_173", 904, "既抽又发现", 4, "SPELL"),
        card("AV_207", 905, "复活亡语", 5, "SPELL"),
        // 池里的牌
        card("M_1", 101, "随从甲", 1, "MINION"),
        card("M_2", 102, "随从乙", 4, "MINION"),
        with_mechanic(card("M_DR", 103, "亡语随从", 6, "MINION"), "DEATHRATTLE"),
        card("S_1", 201, "法术甲", 2, "SPELL"),
    ]
}

/// 把若干 dbfId 组成卡组码并手动导入（= TS 的 `importDeck`）。
fn import_deck(t: &mut Tracker, cards: &[(i64, i64)]) {
    let def = DeckDefinition {
        format: 2,
        heroes: vec![637],
        cards: cards.to_vec(),
        sideboards: Vec::new(),
    };
    let code = encode_deckstring(&def).expect("编码卡组码");
    t.set_active_deck(&code).expect("导入卡组码");
}

fn tracker() -> Tracker {
    Tracker::new(Box::new(TinyDb::with(deck_cards())))
        .with_rules(Box::new(repo_rules()))
        .with_deckstring(Box::new(HmDeckstring))
        .with_now(Box::new(|| 1_789_819_200_000))
}

/// 开局 + 认领本地玩家（`myPlayerId` 决定职业与「我方」归边）。
fn start(t: &mut Tracker) {
    t.feed_power_events(
        &[
            PowerEvent::GameStart {
                synthesized: None,
                reconnect: None,
                log_time: None,
            },
            PowerEvent::LocalPlayer {
                player_id: 1,
                name: Some("Me#1".into()),
            },
        ],
        false,
        true,
    );
}

fn names(vm: &hm_core::types::DynamicRelatedVM) -> Vec<&str> {
    vm.cards.iter().map(|c| c.card_id.as_str()).collect()
}

/* ───────────────────────────── 断言 ───────────────────────────── */

/// `EX1_145`（预备）：`deckAffect { source: hand, costReduce, type: SPELL }`。
/// 手牌里有法术 → `affected` + `costReduce`；手牌为空 → 该卡没有抽牌池可退，隐藏。
#[test]
fn hand_affect_lists_matching_hand_cards() {
    let mut t = tracker();
    start(&mut t);
    assert!(
        t.dynamic_related("EX1_145").is_none(),
        "手牌里没有法术时整块隐藏，而不是显示空列表"
    );

    t.cs.my_hand.insert(11, "S_1".into());
    t.cs.my_hand.insert(12, "M_1".into());
    let vm = t.dynamic_related("EX1_145").expect("应出减费列表");
    assert_eq!(vm.kind, DynamicRelatedKind::Affected);
    assert_eq!(vm.affect_kind, Some(AffectKind::CostReduce));
    assert_eq!(names(&vm), vec!["S_1"], "只列法术，随从不受预备影响");
}

/// `LOOT_211`：只有抽牌池规则 `{ type: MINION }`。
/// 没导入卡组 → 隐藏（不猜牌库内容）；导入后列出 `remaining > 0` 的随从。
#[test]
fn draw_pool_needs_an_imported_deck() {
    let mut t = tracker();
    start(&mut t);
    assert!(
        t.dynamic_related("LOOT_211").is_none(),
        "没有卡组时抽牌池隐藏"
    );

    import_deck(&mut t, &[(101, 2), (102, 1), (201, 2)]);
    let vm = t.dynamic_related("LOOT_211").expect("应出抽牌池");
    assert_eq!(vm.kind, DynamicRelatedKind::Drawpool);
    assert_eq!(vm.affect_kind, None, "这张卡没有减费规则");
    assert_eq!(names(&vm), vec!["M_1", "M_2"], "按费用升序，法术不进池");
}

/// `DAL_752`：同时有 `drawPool { type: MINION }` 与
/// `deckAffect { source: deck, costReduce, type: MINION }`。
/// TS 的顺序是「抽牌池优先，顺带挂上 affectKind」——不是两块各出一份。
#[test]
fn deck_affect_rides_on_the_draw_pool_block() {
    let mut t = tracker();
    start(&mut t);
    import_deck(&mut t, &[(101, 2), (201, 2)]);
    let vm = t.dynamic_related("DAL_752").expect("应出抽牌池");
    assert_eq!(vm.kind, DynamicRelatedKind::Drawpool);
    assert_eq!(
        vm.affect_kind,
        Some(AffectKind::CostReduce),
        "抽牌池块上要带减费标记"
    );
    assert_eq!(names(&vm), vec!["M_1"]);
}

/// `AV_207`：`genPool { source: died, anyClass, type: MINION, mechanic: DEATHRATTLE }`。
/// 我方墓地里的亡语随从进池，普通随从不进；带费用分桶与 `poolSource`。
#[test]
fn gen_pool_reads_the_graveyard() {
    let mut t = tracker();
    start(&mut t);
    assert!(
        t.dynamic_related("AV_207")
            .is_some_and(|vm| vm.cards.is_empty()),
        "墓地为空时仍是 genpool 块（只是空池），不隐藏"
    );

    for (eid, id) in [(21, "M_DR"), (22, "M_1")] {
        t.feed_power_events(&[zone(eid, id, 1, "PLAY", "GRAVEYARD")], false, true);
    }
    let vm = t.dynamic_related("AV_207").expect("应出生成池");
    assert_eq!(vm.kind, DynamicRelatedKind::Genpool);
    assert_eq!(vm.pool_source, Some(PoolSource::Died));
    assert_eq!(names(&vm), vec!["M_DR"], "只有亡语随从进复活池");
    assert_eq!(
        vm.cost_buckets.as_ref().and_then(|b| b.get("6")).copied(),
        Some(1),
        "费用分桶按费用字符串计数"
    );
}

/// 分派顺序（W2-core 修的语义差异）：`DAL_173` 同时登记了
/// `drawPool { type: MINION }` 与 `genPool { source: deck, … }`。
/// 抽牌池在前，命中就 `return`；继续往后派会显示生成池，是错的。
#[test]
fn draw_pool_wins_over_gen_pool() {
    let mut t = tracker();
    start(&mut t);
    import_deck(&mut t, &[(101, 2), (201, 2)]);
    let vm = t.dynamic_related("DAL_173").expect("应出抽牌池");
    assert_eq!(
        vm.kind,
        DynamicRelatedKind::Drawpool,
        "抽牌池优先于生成池（TS 的分派顺序）"
    );
    assert!(vm.pool_source.is_none(), "抽牌池块不带 poolSource");
}

/// 空规则表（`NoRules`）下这三支一律不出：宁可什么都不显示，也不按残表乱显示。
#[test]
fn without_rules_the_three_branches_stay_silent() {
    let mut t = Tracker::new(Box::new(TinyDb::with(deck_cards())))
        .with_deckstring(Box::new(HmDeckstring))
        .with_now(Box::new(|| 0));
    start(&mut t);
    import_deck(&mut t, &[(101, 2)]);
    t.cs.my_hand.insert(11, "S_1".into());
    for id in ["EX1_145", "LOOT_211", "DAL_752", "DAL_173", "AV_207"] {
        assert!(t.dynamic_related(id).is_none(), "{id} 在空规则表下应静默");
    }
}

fn zone(entity_id: i64, card_id: &str, controller: i64, from: &str, to: &str) -> PowerEvent {
    PowerEvent::Zone {
        entity_id,
        card_id: card_id.into(),
        controller,
        from: from.into(),
        to: to.into(),
        during_mulligan: false,
        being_played: false,
        setup_phase: false,
        premium: 0,
        creator_card_id: None,
        creator_dbf_id: None,
        from_controller: None,
        secret_triggered: None,
        dormant: None,
        deathrattle: None,
        reborn: None,
        card_type: None,
        identity_changed: None,
        synthesized_snapshot: None,
    }
}
