//! 第十二轮 L1（规则数据组）：Firestone 19.3.2 有、我们规则全集没有的查询卡，按 `data/rules/genPool.json`
//! 手写段新增的 25 条规则逐条断言（`card-support-questions.md` Q8 / r12；规格见
//! 对照源是 Firestone `libs/game-state/src/lib/services/cards/*.ts`）。
//!
//! 规则表用仓库里的真表（`data/rules`），卡库用最小替身（只收可收藏牌、按过滤器真算），所以断言的是
//! 「这条规则在这些形状的牌上选中哪些」，不是生产卡库的实际张数。本地玩家是法师，对手是牧师。

use hm_core::cards_db::{CardData, CardPoolFormat};
use hm_core::events::PowerEvent;
use hm_core::rules::RuleSet;
use hm_core::test_support::scenario::{self, pool_cards, run};
use hm_core::test_support::MapCardsDb;
use hm_core::tracker::Tracker;
use std::path::PathBuf;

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

fn card(id: &str, dbf: i64, cost: i64, card_type: &str, klass: &str) -> CardData {
    CardData {
        id: id.into(),
        dbf_id: dbf,
        name: id.into(),
        cost,
        card_type: Some(card_type.into()),
        card_class: Some(klass.into()),
        collectible: true,
        ..CardData::default()
    }
}

fn token(id: &str, dbf: i64, cost: i64, card_type: &str, klass: &str) -> CardData {
    CardData {
        collectible: false,
        ..card(id, dbf, cost, card_type, klass)
    }
}

fn with_mechanic(mut c: CardData, m: &str) -> CardData {
    c.mechanics = Some(vec![m.into()]);
    c
}

fn with_race(mut c: CardData, race: &str) -> CardData {
    c.races = Some(vec![race.into()]);
    c
}

fn with_school(mut c: CardData, school: &str) -> CardData {
    c.spell_school = Some(school.into());
    c
}

fn with_rarity(mut c: CardData, rarity: &str) -> CardData {
    c.rarity = Some(rarity.into());
    c
}

fn cards() -> Vec<CardData> {
    let mut v = vec![
        card("HERO_08", 637, 0, "HERO", "MAGE"),
        card("HERO_09", 813, 0, "HERO", "PRIEST"),
        // 查询卡（可收藏的那些本身也在收藏池里，断言时按形状算进去）
        card("CATA_616", 1001, 9, "MINION", "NEUTRAL"),
        card("EDR_812", 1002, 3, "WEAPON", "DEATHKNIGHT"),
        card("TIME_714", 1003, 6, "MINION", "WARRIOR"),
        card("BE_588", 1004, 5, "MINION", "HUNTER"),
        card("BE_781", 1005, 7, "MINION", "DEATHKNIGHT"),
        card("ETC_111", 1006, 4, "MINION", "NEUTRAL"),
        card("JAIL_448", 1007, 5, "MINION", "PRIEST"),
        card("JAIL_851", 1008, 3, "MINION", "NEUTRAL"),
        card("JAIL_986", 1009, 3, "MINION", "NEUTRAL"),
        card("WON_145", 1010, 8, "MINION", "NEUTRAL"),
        token("CAP_002e", 1011, 0, "ENCHANTMENT", "ROGUE"),
        token("EDR_449p", 1012, 2, "HERO_POWER", "PRIEST"),
        token("EDR_463b", 1013, 2, "SPELL", "PRIEST"),
        token("END_000p", 1014, 2, "HERO_POWER", "ROGUE"),
        token("JAIL_201b", 1015, 1, "SPELL", "DRUID"),
        token("JAIL_504t3", 1016, 0, "SPELL", "ROGUE"),
        token("JAIL_504t5", 1017, 0, "SPELL", "NEUTRAL"),
        token("TIME_038t1", 1018, 8, "MINION", "NEUTRAL"),
        token("TIME_211t1", 1019, 4, "LOCATION", "DRUID"),
        token("TIME_211t1t", 1024, 4, "LOCATION", "DRUID"),
        token("TLC_900e", 1020, 0, "ENCHANTMENT", "DEMONHUNTER"),
        token("EDR_271t", 1021, 1, "MINION", "DRUID"),
        token("TIME_436t2", 1022, 4, "LOCATION", "PRIEST"),
        token("TIME_EVENT_999t", 1023, 1, "SPELL", "NEUTRAL"),
        // 固定身份的 token
        token("GAME_005", 1101, 0, "SPELL", "NEUTRAL"),
        token("JAIL_504t3p", 1102, 1, "SPELL", "NEUTRAL"),
        // 池里的牌：各职业 / 类型 / 费用 / 稀有度 / 机制 / 学派 / 种族各一两张
        card("M_MAGE_2", 2001, 2, "MINION", "MAGE"),
        card("M_NEU_2", 2002, 2, "MINION", "NEUTRAL"),
        card("M_PRIEST_2", 2003, 2, "MINION", "PRIEST"),
        with_rarity(card("M_LEG_NEU", 2004, 7, "MINION", "NEUTRAL"), "LEGENDARY"),
        with_rarity(
            card("M_LEG_WARLOCK", 2005, 6, "MINION", "WARLOCK"),
            "LEGENDARY",
        ),
        with_mechanic(card("M_STEALTH_MAGE", 2006, 3, "MINION", "MAGE"), "STEALTH"),
        with_mechanic(
            card("M_STEALTH_ROGUE", 2007, 3, "MINION", "ROGUE"),
            "STEALTH",
        ),
        with_race(
            card("M_DRAGON_5_NEU", 2008, 5, "MINION", "NEUTRAL"),
            "DRAGON",
        ),
        with_race(
            card("M_DRAGON_4_NEU", 2009, 4, "MINION", "NEUTRAL"),
            "DRAGON",
        ),
        with_race(
            card("M_DRAGON_9_PRIEST", 2010, 9, "MINION", "PRIEST"),
            "DRAGON",
        ),
        card("S_MAGE_3", 2101, 3, "SPELL", "MAGE"),
        card("S_NEU_1", 2102, 1, "SPELL", "NEUTRAL"),
        card("S_PRIEST_5", 2103, 5, "SPELL", "PRIEST"),
        card("S_PRIEST_7", 2104, 7, "SPELL", "PRIEST"),
        with_school(card("S_FEL_DH", 2105, 2, "SPELL", "DEMONHUNTER"), "FEL"),
        with_school(card("S_FEL_NEU", 2106, 4, "SPELL", "NEUTRAL"), "FEL"),
        with_school(card("S_NATURE_DRUID", 2107, 2, "SPELL", "DRUID"), "NATURE"),
        with_school(card("S_NATURE_MAGE", 2108, 6, "SPELL", "MAGE"), "NATURE"),
        card("W_DRUID_3", 2201, 3, "WEAPON", "DRUID"),
        card("L_DRUID_2", 2202, 2, "LOCATION", "DRUID"),
        card("M_DRUID_4", 2203, 4, "MINION", "DRUID"),
        // 米米尔隆观测名单里的两张，和一张不在名单里的科技牌
        card("EX1_085", 2301, 3, "MINION", "NEUTRAL"),
        card("REV_946", 2302, 5, "MINION", "NEUTRAL"),
        card("EX1_006", 2303, 2, "MINION", "NEUTRAL"),
    ];
    for i in 1..=19 {
        v.push(token(
            &format!("BE_781t{i}"),
            3000 + i,
            7,
            "MINION",
            "DEATHKNIGHT",
        ));
    }
    v
}

/// 替身卡库里全部可收藏法术（商品卖家 / 永恒之井的「任意职业法术」池）。
const ALL_SPELLS: [&str; 8] = [
    "S_MAGE_3",
    "S_NEU_1",
    "S_PRIEST_5",
    "S_PRIEST_7",
    "S_FEL_DH",
    "S_FEL_NEU",
    "S_NATURE_DRUID",
    "S_NATURE_MAGE",
];

fn tracker() -> Tracker {
    tracker_with([])
}

/// 替身卡库 = [`cards`] + `extra`（个别用例要多几张特定形状的牌，不动共用夹具）。
fn tracker_with(extra: impl IntoIterator<Item = CardData>) -> Tracker {
    let db = MapCardsDb {
        alias_lookup: true,
        class_lookup: true,
        gen_pool: true,
        ..MapCardsDb::from_cards(cards().into_iter().chain(extra))
    };
    let mut t = Tracker::new(Box::new(db)).with_rules(Box::new(repo_rules()));
    scenario::reset(&mut t);
    t.cs.heroes.insert(1, "HERO_08".into());
    t.cs.heroes.insert(2, "HERO_09".into());
    t
}

fn ids(t: &Tracker, query: &str) -> Option<Vec<String>> {
    pool_cards(t, query).map(|cards| {
        let mut ids: Vec<String> = cards.into_iter().map(|c| c.card_id).collect();
        ids.sort();
        ids
    })
}

fn want(list: &[&str]) -> Option<Vec<String>> {
    let mut v: Vec<String> = list.iter().map(|s| (*s).to_owned()).collect();
    v.sort();
    Some(v)
}

/// 收藏池规则：任意职业 / 本职业 + 中立（发现） / 仅本职业 / 其他职业四种职业口径各自选对，类型 / 费用 /
/// 稀有度 / 机制 / 学派 / 种族按过滤器算。
#[test]
fn collectible_rules_pick_by_type_class_and_shape() {
    let t = tracker();
    // #29 商品卖家：随机法术，任意职业；CORE_ 前缀经剥前缀命中同一条
    assert_eq!(ids(&t, "ETC_111"), want(&ALL_SPELLS));
    assert_eq!(ids(&t, "CORE_ETC_111"), want(&ALL_SPELLS));
    // #30 卡洛夫：随机传说随从，任意职业
    assert_eq!(ids(&t, "JAIL_448"), want(&["M_LEG_NEU", "M_LEG_WARLOCK"]));
    // 衍生 #8 克劳沃斯倒带体：同父卡
    assert_eq!(ids(&t, "TIME_038t1"), want(&["M_LEG_NEU", "M_LEG_WARLOCK"]));
    // 衍生 #1 追寻足迹：发现潜行随从 = 本职业（法师）+ 中立
    assert_eq!(ids(&t, "CAP_002e"), want(&["M_STEALTH_MAGE"]));
    // 衍生 #4 控制藤蔓：随机 2 费随从，任意职业（`EX1_006` 也是 2 费中立随从）
    assert_eq!(
        ids(&t, "EDR_463b"),
        want(&["M_MAGE_2", "M_NEU_2", "M_PRIEST_2", "EX1_006"])
    );
    // 衍生 #5 青铜祝福：其他职业的随从——不含本职业（法师）、不含中立
    assert_eq!(
        ids(&t, "END_000p"),
        want(&[
            "M_PRIEST_2",
            "M_LEG_WARLOCK",
            "M_STEALTH_ROGUE",
            "M_DRAGON_9_PRIEST",
            "M_DRUID_4",
            "TIME_714",
            "BE_588",
            "BE_781",
            "JAIL_448",
        ])
    );
    // 衍生 #6 加一点那个：随机德鲁伊牌——卡文不限类型，地标也算（Firestone 同）
    assert_eq!(
        ids(&t, "JAIL_201b"),
        want(&["S_NATURE_DRUID", "W_DRUID_3", "M_DRUID_4", "L_DRUID_2"])
    );
    // 衍生 #9 永恒之井：随机法术，任意职业（同已有的 TIME_211t1t）
    assert_eq!(ids(&t, "TIME_211t1"), want(&ALL_SPELLS));
    assert_eq!(ids(&t, "TIME_211t1"), ids(&t, "TIME_211t1t"));
    // 衍生 #10 虫巢地图附魔：发现邪能法术 = 本职业 + 中立
    assert_eq!(ids(&t, "TLC_900e"), want(&["S_FEL_NEU"]));
    // 衍生 #13 生机树人：随机自然法术，任意职业（HSJSON 256589 新卡文）
    assert_eq!(
        ids(&t, "EDR_271t"),
        want(&["S_NATURE_DRUID", "S_NATURE_MAGE"])
    );
    // 衍生 #15 未来汇流：发现 ≥5 费的龙 = 本职业 + 中立
    assert_eq!(ids(&t, "TIME_436t2"), want(&["M_DRAGON_5_NEU"]));
    // 衍生 #17 时间之沙：你职业的法术——仅本职业，不含中立
    assert_eq!(
        ids(&t, "TIME_EVENT_999t"),
        want(&["S_MAGE_3", "S_NATURE_MAGE"])
    );
    // #38 具象炉石：全部可用牌（任意职业、任意类型）
    let avatar = ids(&t, "WON_145").expect("具象炉石应出生成池");
    for must in ["M_NEU_2", "M_PRIEST_2", "S_NEU_1", "W_DRUID_3", "L_DRUID_2"] {
        assert!(
            avatar.iter().any(|id| id == must),
            "具象炉石池缺 {must}：{avatar:?}"
        );
    }
    assert_eq!(ids(&t, "CORE_WON_145"), Some(avatar));
}

/// 格式感知的卡库替身（同 `dynamic_related.rs` 的 `VanillaAwareDb`）：标准池只留 `CORE` 系列，
/// 其余格式不裁剪——共用替身 `MapCardsDb` 不看格式，看不出 `format` 键有没有生效。
struct StandardAwareDb(MapCardsDb);

impl hm_core::cards_db::CardsDb for StandardAwareDb {
    fn get(&self, card_id: &str) -> Option<&CardData> {
        self.0.get(card_id)
    }
    fn get_by_alias(&self, card_id: &str) -> Option<&CardData> {
        self.0.get_by_alias(card_id)
    }
    fn get_by_dbf(&self, dbf_id: i64) -> Option<&CardData> {
        self.0.get_by_dbf(dbf_id)
    }
    fn related_groups_of(&self, card_id: &str) -> hm_core::cards_db::RelatedGroups {
        self.0.related_groups_of(card_id)
    }
    fn secrets_of_class(&self, class: &str, format: CardPoolFormat) -> Vec<CardData> {
        self.0.secrets_of_class(class, format)
    }
    fn collectible_pool(
        &self,
        filter: &hm_core::rules::gen_pool::GenPoolFilter,
        format: CardPoolFormat,
        klass: Option<&str>,
    ) -> Vec<CardData> {
        let standard = format == CardPoolFormat::Standard;
        self.0
            .collectible_pool(filter, format, klass)
            .into_iter()
            .filter(|c| !standard || c.set.as_deref() == Some("CORE"))
            .collect()
    }
    fn class_of(&self, card_id: &str) -> Option<String> {
        self.0.class_of(card_id)
    }
    fn past_pool(
        &self,
        filter: &hm_core::rules::gen_pool::GenPoolFilter,
        klass: Option<&str>,
    ) -> Option<Vec<CardData>> {
        self.0.past_pool(filter, klass)
    }
    fn is_dark_gift(&self, card_id: &str) -> bool {
        self.0.is_dark_gift(card_id)
    }
    fn pool_looks_like_dark_gifts(&self, ids: &[&str]) -> bool {
        self.0.pool_looks_like_dark_gifts(ids)
    }
    fn special_pool_key(&self, ids: &[&str]) -> Option<String> {
        self.0.special_pool_key(ids)
    }
    fn is_standard_set(&self, set: &str) -> bool {
        self.0.is_standard_set(set)
    }
    fn bg_minions_by_tier(&self) -> hm_core::cards_db::BgMinionPool {
        self.0.bg_minions_by_tier()
    }
}

/// #38 具象炉石「标准模式可用的牌」：规则写死 `format: standard`，狂野局也只给标准池（Firestone 同口径）；
/// 没写 `format` 的规则（商品卖家）照旧随对局给狂野池。
#[test]
fn avatar_of_hearthstone_keeps_the_standard_pool_in_wild_games() {
    let in_set = |id: &str, dbf: i64, card_type: &str, set: &str| CardData {
        set: Some(set.into()),
        ..card(id, dbf, 3, card_type, "NEUTRAL")
    };
    let cards = vec![
        card("HERO_08", 637, 0, "HERO", "MAGE"),
        in_set("WON_145", 1010, "MINION", "CORE"),
        in_set("ETC_111", 1006, "MINION", "CORE"),
        in_set("M_CORE", 2001, "MINION", "CORE"),
        in_set("S_CORE", 2002, "SPELL", "CORE"),
        in_set("M_GVG", 2003, "MINION", "GVG"),
        in_set("S_GVG", 2004, "SPELL", "GVG"),
    ];
    let db = StandardAwareDb(MapCardsDb {
        alias_lookup: true,
        class_lookup: true,
        gen_pool: true,
        ..MapCardsDb::from_cards(cards)
    });
    let mut t = Tracker::new(Box::new(db)).with_rules(Box::new(repo_rules()));
    scenario::reset(&mut t);
    t.cs.heroes.insert(1, "HERO_08".into());
    t.feed_power_events(
        &[PowerEvent::GameMeta {
            build_number: None,
            game_type: Some("GT_RANKED".into()),
            format_type: Some("FT_WILD".into()),
            scenario_id: None,
        }],
        false,
        true,
    );
    assert_eq!(
        t.constructed_format(),
        CardPoolFormat::Wild,
        "用例前提：这是狂野局"
    );
    let avatar = ids(&t, "WON_145").expect("具象炉石应出生成池");
    assert!(
        avatar.iter().all(|id| !id.contains("GVG")),
        "狂野局里具象炉石仍只给标准池：{avatar:?}"
    );
    for must in ["M_CORE", "S_CORE"] {
        assert!(
            avatar.iter().any(|id| id == must),
            "标准池缺 {must}：{avatar:?}"
        );
    }
    // 对照：没有 format 键的规则随对局给狂野池
    assert_eq!(ids(&t, "ETC_111"), want(&["S_CORE", "S_GVG"]));
}

/// 精确 id 集：腐臭吞噬者 19 张变形、米米尔隆观测名单（只列卡库里有的，再按本方职业 + 中立裁剪）、
/// 固定身份（幸运币、卡扎库斯药水）。
#[test]
fn fixed_id_pools_list_tokens_and_fixed_identities() {
    let t = tracker();
    let mut fetid: Vec<String> = (1..=19).map(|i| format!("BE_781t{i}")).collect();
    fetid.sort();
    assert_eq!(ids(&t, "BE_781"), Some(fetid));
    // 名单里卡库有的三张中进池的是两张中立；卡洛夫 JAIL_448 也在观测名单里，但它是牧师牌、本方是法师，
    // 按发现的通用口径「本方职业 + 中立」裁掉（`playerClassOrNeutral`，H 01:21 (b)）；名单外的科技牌（EX1_006）不进。
    // 逐职业的正反例见 `r12_mimiron.rs`。
    assert_eq!(ids(&t, "BE_588"), want(&["EX1_085", "REV_946"]));
    assert_eq!(ids(&t, "JAIL_851"), want(&["GAME_005"]));
    assert_eq!(ids(&t, "JAIL_504t3"), want(&["JAIL_504t3p"]));
    assert_eq!(ids(&t, "JAIL_504t5"), want(&["JAIL_504t3p"]));
}

/// 打出记录池：戈隆巨人 / 符文剑列本方上一张打出的牌（任意类型）；埃博克列对手上回合打出的随从。
#[test]
fn play_history_rules_follow_the_timeline() {
    let mut t = tracker();
    let mut p = scenario::game(&mut t, "");
    assert!(
        ids(&t, "CATA_616").is_none_or(|v| v.is_empty()),
        "没打出过牌时没有候选"
    );
    // 我方第 3 回合先打随从再打法术：上一张 = 法术
    run!(p, t, 1; "+100 M_MAGE_2\n:t=M\n:p=1\n:z=HAND\n>PLAY 100 0\n@100 z=PLAY\n.");
    run!(p, t, 1; "+101 S_MAGE_3\n:t=S\n:p=1\n:z=HAND\n>PLAY 101 0\n@101 z=PLAY\n@101 z=GRAVEYARD\n.");
    assert_eq!(ids(&t, "CATA_616"), want(&["S_MAGE_3"]));
    assert_eq!(ids(&t, "EDR_812"), want(&["S_MAGE_3"]));
    // 对手第 4 回合打出一个随从和一张法术
    run!(p, t, 1; "@1 TURN=4\n@2 CURRENT_PLAYER=0\n@3 CURRENT_PLAYER=1");
    run!(p, t, 1; "+200 M_PRIEST_2\n:t=M\n:p=2\n:z=HAND\n>PLAY 200 0\n@200 z=PLAY\n.");
    run!(p, t, 1; "+201 S_PRIEST_5\n:t=S\n:p=2\n:z=HAND\n>PLAY 201 0\n@201 z=PLAY\n@201 z=GRAVEYARD\n.");
    // 回到我方第 5 回合：埃博克列对手上回合打出的随从，法术不算
    run!(p, t, 1; "@1 TURN=5\n@3 CURRENT_PLAYER=0\n@2 CURRENT_PLAYER=1");
    assert_eq!(ids(&t, "TIME_714"), want(&["M_PRIEST_2"]));
    // 我方的「上一张」仍是第 3 回合的法术（对手的打出不算）
    assert_eq!(ids(&t, "CATA_616"), want(&["S_MAGE_3"]));
}

/// 「可用的」费用上限：造假者 = 剩余法力 − 造假者当前费用；月亮的祝福 = 剩余法力 − 在场英雄技能实体的当前
/// `COST` + 灌注层数（Firestone 19.3.2 `blessing-of-the-moon.ts`，不钳零；D-57 预审 G1-L1b-1）。
#[test]
fn playable_cost_states_resolve_as_upper_bounds() {
    // 多一张 0 费牧师法术：区分「上限 0 → 只剩它」与「上限为负 → 整块不出」
    let mut t = tracker_with([card("S_PRIEST_0", 2109, 0, "SPELL", "PRIEST")]);
    let mut p = scenario::game(&mut t, "");
    // 10 水晶、已用 3、无临时水晶 → 剩余 7
    run!(p, t, 1; "@2 RESOURCES=10\n@2 TEMP_RESOURCES=0\n@2 RESOURCES_USED=3");
    // 造假者在手、当前费用 3 → 可用 4：任意职业、消耗 ≤ 4 的法术
    run!(p, t, 1; "+100 JAIL_986\n:t=M\n:p=1\n:z=HAND\n:COST=3\n@1 STEP=MAIN_ACTION");
    assert_eq!(
        ids(&t, "JAIL_986#100"),
        want(&[
            "S_PRIEST_0",
            "S_MAGE_3",
            "S_NEU_1",
            "S_FEL_DH",
            "S_FEL_NEU",
            "S_NATURE_DRUID"
        ])
    );
    assert!(
        ids(&t, "JAIL_986").is_none(),
        "没有实体就不知道造假者在不在手里，不猜"
    );
    assert!(ids(&t, "JAIL_986#999").is_none(), "不在手里的实体不猜");
    // 月亮的祝福：在场英雄技能实体 64 费用 2、灌注 1 层 → 上限 7 − 2 + 1 = 6：牧师的随从 / 法术（卡洛夫 5 费也是
    // 牧师随从），7 费以上不算。没有在场英雄技能实体 → 不知道技能费用，不按印刷费 2 猜，不出。
    run!(p, t, 1; "@2 IMBUES_THIS_GAME=1");
    assert!(
        ids(&t, "EDR_449p").is_none(),
        "没有在场英雄技能实体：技能费用未知，不出"
    );
    run!(p, t, 1; "+64 EDR_449p\n:t=P\n:p=1\n:z=PLAY\n@1 STEP=MAIN_ACTION");
    assert_eq!(
        t.cs.hero_power_entity.get(&1),
        Some(&64),
        "在场英雄技能登记"
    );
    assert!(
        ids(&t, "EDR_449p").is_none(),
        "技能实体没给 COST：费用未知，不出"
    );
    run!(p, t, 1; "@64 COST=2");
    assert_eq!(
        ids(&t, "EDR_449p"),
        want(&["S_PRIEST_0", "M_PRIEST_2", "S_PRIEST_5", "JAIL_448"])
    );
    // 灌注再加 2 层 → 上限 8：7 费的牧师法术也进来
    run!(p, t, 1; "@2 IMBUES_THIS_GAME=3");
    assert_eq!(
        ids(&t, "EDR_449p"),
        want(&[
            "S_PRIEST_0",
            "M_PRIEST_2",
            "S_PRIEST_5",
            "S_PRIEST_7",
            "JAIL_448"
        ])
    );
    // 技能被减费到 1：上限随实体费用走（7 − 1 + 3 = 9），不是印刷费推出来的 8
    run!(p, t, 1; "@64 COST=1");
    assert_eq!(
        ids(&t, "EDR_449p"),
        want(&[
            "S_PRIEST_0",
            "M_PRIEST_2",
            "S_PRIEST_5",
            "S_PRIEST_7",
            "M_DRAGON_9_PRIEST",
            "JAIL_448"
        ])
    );
    // 技能付不起：剩余 1、技能费 2、灌注 0 → 上限 −1，不钳到 0（Firestone 不钳），不列 0 费牧师牌，整块不出
    run!(p, t, 1; "@64 COST=2\n@2 IMBUES_THIS_GAME=0\n@2 RESOURCES_USED=9");
    assert!(
        ids(&t, "EDR_449p").is_none(),
        "付不起技能：上限为负，整块不出"
    );
    // 恰好付得起：剩余 2 → 上限 0，只剩 0 费牧师牌（空池不等于隐藏）
    run!(p, t, 1; "@2 RESOURCES_USED=8");
    assert_eq!(ids(&t, "EDR_449p"), want(&["S_PRIEST_0"]));
    // 指名别的实体不出；指名在场技能实体照常
    assert!(
        t.dynamic_related_for("EDR_449p", hm_core::types::MatchSide::Me, Some(100))
            .is_none(),
        "指名的实体不是在场的技能"
    );
    assert!(t
        .dynamic_related_for("EDR_449p", hm_core::types::MatchSide::Me, Some(64))
        .is_some());
    // 剩余法力未知（没有资源标签）→ 不猜
    let t2 = tracker();
    assert!(ids(&t2, "EDR_449p").is_none());
}
