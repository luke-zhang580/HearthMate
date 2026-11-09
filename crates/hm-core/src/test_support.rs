//! 测试替身：[`CardsDb`] 的内存实现，单测与各 crate 的集成测试共用这一份。
//!
//! [`crate::test_support::MapCardsDb`] 通过下列开关构造查询前提，避免各测试自行实现卡库：
//!
//! | 开关 | 缺省 | 打开后 |
//! | --- | --- | --- |
//! | [`alias_lookup`](crate::test_support::MapCardsDb::alias_lookup) | 关：`get_by_alias` 只认精确 id | 走 [`crate::card_id::card_id_lookup_keys`]（剥 `CORE_` / `VAN_` 等） |
//! | [`dbf_lookup`](crate::test_support::MapCardsDb::dbf_lookup) | 开：按 `dbf_id` 线性查 | 关：`get_by_dbf` 恒 `None` |
//! | [`class_lookup`](crate::test_support::MapCardsDb::class_lookup) | 关：`class_of` 恒 `None` | 取 `get_by_alias(id).card_class` |
//! | [`secrets_by_mechanic`](crate::test_support::MapCardsDb::secrets_by_mechanic) | [`crate::test_support::SecretPoolRule::Empty`]：奥秘池为空 | [`crate::test_support::SecretPoolRule::AllMechanic`]：卡库里全部带 `SECRET` 机制的牌，不分职业；[`crate::test_support::SecretPoolRule::ByClassAndFormat`]：按职业匹配 + 赛制过滤 |
//! | [`gen_pool`](crate::test_support::MapCardsDb::gen_pool) | 关：生成池为空 | 可收藏 + [`crate::rules::gen_pool::card_matches_gen_pool`]，按（费用，[`crate::collate::compare_card_name`] 卡名序）排序；不做格式白名单、去重与生成限制（见该方法注释） |
//! | [`dark_gifts`](crate::test_support::MapCardsDb::dark_gifts) | 空 | `is_dark_gift` 命中列表里的 id |
//! | [`standard_sets`](crate::test_support::MapCardsDb::standard_sets) | `true` | `is_standard_set` 的恒定答案（[`standard_set_names`](crate::test_support::MapCardsDb::standard_set_names) 为 `None` 时） |
//! | [`standard_set_names`](crate::test_support::MapCardsDb::standard_set_names) | `None` | `Some(名单)`：`is_standard_set` 按名单判（计数器按模式门控的用例要能造出「标准不可达」） |
//! | [`arena_set_names`](crate::test_support::MapCardsDb::arena_set_names) | `None`：`arena_set_legality` 拿不准 | `Some(名单)`：按名单给 `Some(true / false)` |
//! | [`bg_pool`](crate::test_support::MapCardsDb::bg_pool) | [`crate::test_support::BgPoolRule::Empty`] | 战棋随从池按 `techLevel` 分桶的口径 |
//! | [`unknown_facts`](crate::test_support::MapCardsDb::unknown_facts) | 空：卡库里的牌补充事实都已审阅 | 列表里的牌 `mechanic_facts` 为 `Unknown`，生成池按 hm-data 同口径判拿不准 |
//!
//! 只在 `cfg(test)` 或 `test-support` feature 下编译，生产构建里没有它。
//! 其它 crate 在 `[dev-dependencies]` 里给 hm-core 打开 `test-support`；hm-core 自己的集成测试
//! 由 `tests/*.rs` 的 `required-features` 之外的办法拿到它：工作区门禁跑 `--all-features`，
//! 单跑 `cargo test -p hm-core` 时 hm-core 的自依赖（`[dev-dependencies] hm-core`）打开该 feature。

use indexmap::IndexMap;
use std::sync::Arc;

use crate::card_id::card_id_lookup_keys;
use crate::cards_db::{
    format_allows, BgCard, BgMinionPool, CardData, CardPoolFormat, CardsDb, MechanicFacts,
    RelatedGroups, SUPPLEMENT_ACTIONS, SUPPLEMENT_TAGS,
};
use crate::collate::compare_card_name;
use crate::rules::gen_pool::{card_matches_gen_pool, gen_pool_card_of, GenPoolFilter};

/// 战棋随从池（`bg_minions_by_tier`）的口径。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum BgPoolRule {
    /// 恒为空池（构筑类测试用不到战棋）。
    #[default]
    Empty,
    /// 只收 `bg_pool == true` 且有 `tech_level` 的卡（与生产卡库同口径）。
    BgPoolFlag,
    /// 有 `tech_level` 的卡都算，列表里的 id 除外（金卡 `TB_BaconUps_*` 之类带等级却不在池里）。
    TechLevelExcept(Vec<String>),
}

/// 奥秘池（`secrets_of_class`）的口径（从布尔开关扩成三态，收编
/// `crates/hm-core/tests/secrets_counters.rs` 原先手抄的 `TinyDb::secrets_of_class`）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum SecretPoolRule {
    /// 恒为空池。
    #[default]
    Empty,
    /// 卡库里全部带 `SECRET` 机制的牌，不分职业 / 赛制（原布尔开关 `true` 的口径）。
    AllMechanic,
    /// 按职业精确匹配 + 赛制过滤（生产同一份 [`format_allows`]）：`VANILLA` 系列只在
    /// [`CardPoolFormat::Classic`] 下出现，[`CardPoolFormat::Standard`] / [`CardPoolFormat::Arena`]
    /// 各自只认自己的系列白名单，[`CardPoolFormat::Wild`] 与 `Classic`（非 VANILLA）不设白名单，
    /// [`CardPoolFormat::None`] 恒不命中；不可生成系列有意不排除（这里的卡库是测试自己造的）。
    ByClassAndFormat {
        standard_sets: Vec<String>,
        arena_sets: Vec<String>,
    },
}

/// [`CardsDb`] 的内存实现；字段全公开，测试里按需改。
#[derive(Debug, Clone)]
pub struct MapCardsDb {
    /// cardId → 卡面，保序（`bg_minions_by_tier` 的组内顺序即插入序）。
    pub cards: IndexMap<String, CardData>,
    pub alias_lookup: bool,
    pub dbf_lookup: bool,
    pub class_lookup: bool,
    pub secrets_by_mechanic: SecretPoolRule,
    pub gen_pool: bool,
    pub dark_gifts: Vec<String>,
    pub standard_sets: bool,
    /// `Some` 时 `is_standard_set` 按这张系列名单判，`None` 时退回 [`standard_sets`](Self::standard_sets) 的恒定答案。
    pub standard_set_names: Option<Vec<String>>,
    /// `Some` 时 `arena_set_legality` 按这张系列名单给结论，`None` 时与 trait 默认实现一样「拿不准」。
    pub arena_set_names: Option<Vec<String>>,
    pub bg_pool: BgPoolRule,
    /// 补充事实未知的牌（精确 id）。
    pub unknown_facts: Vec<String>,
    /// 精确卡号对应的独立高亮派生标签；不并入卡面 mechanics。
    pub highlight_tags: IndexMap<String, Vec<String>>,
    /// 拼装牌 → 观测统计（不分模式与职业）。
    pub assemble: IndexMap<String, crate::cards_db::AssembleCardPool>,
}

/// 什么都查不到的卡库（原 `NoCards` / 各处空桩）：`NullCardsDb::default()`。
pub type NullCardsDb = MapCardsDb;

impl Default for MapCardsDb {
    fn default() -> Self {
        Self {
            cards: IndexMap::new(),
            alias_lookup: false,
            dbf_lookup: true,
            class_lookup: false,
            secrets_by_mechanic: SecretPoolRule::Empty,
            gen_pool: false,
            dark_gifts: Vec::new(),
            standard_sets: true,
            standard_set_names: None,
            arena_set_names: None,
            bg_pool: BgPoolRule::Empty,
            unknown_facts: Vec::new(),
            highlight_tags: IndexMap::new(),
            assemble: IndexMap::new(),
        }
    }
}

impl MapCardsDb {
    /// 以一组卡面建库，其余开关取缺省。
    #[must_use]
    pub fn from_cards(cards: impl IntoIterator<Item = CardData>) -> Self {
        Self {
            cards: cards.into_iter().map(|c| (c.id.clone(), c)).collect(),
            ..Self::default()
        }
    }

    /// 插入 / 覆盖一张卡。
    pub fn insert(&mut self, card: CardData) {
        self.cards.insert(card.id.clone(), card);
    }

    /// 补充事实未知的牌：逐个假设它另带某个补充标签（或都不带），生成池过滤的结论会变就是拿不准（hm-data 同口径）。
    fn gen_pool_verdict_depends_on_facts(
        &self,
        card: &CardData,
        filter: &GenPoolFilter,
        klass: Option<&str>,
    ) -> bool {
        if !self.unknown_facts.contains(&card.id) {
            return false;
        }
        let base = gen_pool_card_of(card);
        let verdict = card_matches_gen_pool(&base, filter, klass);
        SUPPLEMENT_TAGS
            .iter()
            .chain(&SUPPLEMENT_ACTIONS)
            .any(|tag| {
                let mut with_tag = base.clone();
                with_tag
                    .mechanics
                    .get_or_insert_with(Vec::new)
                    .push((*tag).to_owned());
                card_matches_gen_pool(&with_tag, filter, klass) != verdict
            })
    }
}

impl CardsDb for MapCardsDb {
    fn get(&self, card_id: &str) -> Option<&CardData> {
        self.cards.get(card_id)
    }

    fn get_by_alias(&self, card_id: &str) -> Option<&CardData> {
        if self.alias_lookup {
            card_id_lookup_keys(card_id)
                .into_iter()
                .find_map(|k| self.cards.get(&k))
        } else {
            self.cards.get(card_id)
        }
    }

    fn get_by_dbf(&self, dbf_id: i64) -> Option<&CardData> {
        if !self.dbf_lookup {
            return None;
        }
        self.cards.values().find(|c| c.dbf_id == dbf_id)
    }

    fn related_groups_of(&self, _card_id: &str) -> RelatedGroups {
        RelatedGroups::default()
    }

    fn secrets_of_class(&self, class: &str, format: CardPoolFormat) -> Vec<CardData> {
        match &self.secrets_by_mechanic {
            SecretPoolRule::Empty => Vec::new(),
            SecretPoolRule::AllMechanic => self
                .cards
                .values()
                .filter(|c| c.has_mechanic("SECRET"))
                .cloned()
                .collect(),
            SecretPoolRule::ByClassAndFormat {
                standard_sets,
                arena_sets,
            } => self
                .cards
                .values()
                .filter(|c| c.has_mechanic("SECRET") && c.card_class.as_deref() == Some(class))
                .filter(|c| {
                    // 与生产同一份格式准入（标准 / 竞技场按本替身的白名单）；不可生成系列
                    // 有意不排除（见 `SecretPoolRule::ByClassAndFormat`）
                    format_allows(
                        format,
                        c.set.as_deref(),
                        |s| standard_sets.iter().any(|x| x == s),
                        |s| arena_sets.iter().any(|x| x == s),
                    )
                })
                .cloned()
                .collect(),
        }
    }

    /// 只做可收藏 + 过滤器命中，按（费用，[`compare_card_name`] 卡名序）排序；`CardPoolFormat::None` 为空池。
    ///
    /// 与 `hm_data` / hm-golden 夹具库**不同口径**：不按格式裁剪系列、不按卡名去重（也就没有
    /// CORE 优先），不排除不可生成系列（`HERO_SKINS` / `CORE_HIDDEN` / 经典之外的 `VANILLA`），
    /// 也不做普通生成限制（泰坦 / 古神 / 奇闻 / 三符文）。依赖这些口径的断言要用夹具库或生产卡库。
    fn collectible_pool(
        &self,
        filter: &GenPoolFilter,
        format: CardPoolFormat,
        klass: Option<&str>,
    ) -> Vec<CardData> {
        if !self.gen_pool || format == CardPoolFormat::None {
            return Vec::new();
        }
        let mut out: Vec<CardData> = self
            .cards
            .values()
            .filter(|c| c.collectible)
            .filter(|c| card_matches_gen_pool(&gen_pool_card_of(c), filter, klass))
            .filter(|c| !self.gen_pool_verdict_depends_on_facts(c, filter, klass))
            .cloned()
            .collect();
        out.sort_by(|a, b| {
            a.cost
                .cmp(&b.cost)
                .then_with(|| compare_card_name(&a.name, &b.name))
        });
        out
    }

    /// [`unknown_facts`](MapCardsDb::unknown_facts) 里过滤结论随补充事实变化的可收藏牌数（不按卡名去重）。
    fn collectible_pool_unknown(
        &self,
        filter: &GenPoolFilter,
        format: CardPoolFormat,
        klass: Option<&str>,
    ) -> usize {
        if !self.gen_pool || format == CardPoolFormat::None {
            return 0;
        }
        self.cards
            .values()
            .filter(|c| c.collectible)
            .filter(|c| self.gen_pool_verdict_depends_on_facts(c, filter, klass))
            .count()
    }

    fn highlight_tags(&self, card_id: &str) -> Option<&[String]> {
        self.cards.get(card_id)?;
        self.highlight_tags.get(card_id).map(Vec::as_slice)
    }

    fn mechanic_facts(&self, card_id: &str) -> MechanicFacts {
        if self.cards.contains_key(card_id) && !self.unknown_facts.iter().any(|id| id == card_id) {
            MechanicFacts::Reviewed
        } else {
            MechanicFacts::Unknown
        }
    }

    fn class_of(&self, card_id: &str) -> Option<String> {
        if !self.class_lookup {
            return None;
        }
        self.get_by_alias(card_id)
            .and_then(|c| c.card_class.clone())
    }

    fn past_pool(&self, _filter: &GenPoolFilter, _klass: Option<&str>) -> Option<Vec<CardData>> {
        None
    }

    fn assemble_card_pool(
        &self,
        card_id: &str,
        _mode: crate::cards_db::AssembleMode,
        _class: Option<&str>,
    ) -> Option<crate::cards_db::AssembleCardPool> {
        self.assemble.get(card_id).cloned()
    }

    fn is_dark_gift(&self, card_id: &str) -> bool {
        self.dark_gifts.iter().any(|id| id == card_id)
    }

    fn pool_looks_like_dark_gifts(&self, _ids: &[&str]) -> bool {
        false
    }

    fn special_pool_key(&self, _ids: &[&str]) -> Option<String> {
        None
    }

    fn is_standard_set(&self, set: &str) -> bool {
        match &self.standard_set_names {
            Some(names) => names.iter().any(|s| s == set),
            None => self.standard_sets,
        }
    }

    fn arena_set_legality(&self, set: &str) -> Option<bool> {
        self.arena_set_names
            .as_ref()
            .map(|names| names.iter().any(|s| s == set))
    }

    fn bg_minions_by_tier(&self) -> BgMinionPool {
        let admit: Box<dyn Fn(&CardData) -> bool + '_> = match &self.bg_pool {
            BgPoolRule::Empty => return BgMinionPool::default(),
            BgPoolRule::BgPoolFlag => Box::new(|c: &CardData| c.bg_pool),
            BgPoolRule::TechLevelExcept(excluded) => {
                Box::new(move |c: &CardData| !excluded.contains(&c.id))
            }
        };
        let mut buckets: IndexMap<i64, Vec<BgCard>> = IndexMap::new();
        for card in self.cards.values().filter(|c| admit(c)) {
            if let Some(tier) = card.tech_level {
                buckets.entry(tier).or_default().push(card.to_bg_card());
            }
        }
        Arc::new(buckets)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(id: &str, dbf: i64) -> CardData {
        CardData {
            id: id.to_string(),
            dbf_id: dbf,
            card_class: Some("MAGE".into()),
            ..CardData::default()
        }
    }

    #[test]
    fn null_db_finds_nothing() {
        let db = NullCardsDb::default();
        assert!(db.get("X").is_none());
        assert!(db.get_by_dbf(1).is_none());
        assert!(db.class_of("X").is_none());
        assert!(db.is_standard_set("ANY"));
        assert!(db.bg_minions_by_tier().is_empty());
    }

    #[test]
    fn switches_change_only_their_own_method() {
        let mut db = MapCardsDb::from_cards([card("CORE_EX1_001", 7)]);
        assert!(db.get_by_alias("EX1_001").is_none(), "缺省只认精确 id");
        db.alias_lookup = true;
        assert!(db.get_by_alias("EX1_001").is_some());
        assert_eq!(
            db.get_by_dbf(7).map(|c| c.id.as_str()),
            Some("CORE_EX1_001")
        );
        db.dbf_lookup = false;
        assert!(db.get_by_dbf(7).is_none());
        assert!(db.class_of("EX1_001").is_none());
        db.class_lookup = true;
        assert_eq!(db.class_of("EX1_001").as_deref(), Some("MAGE"));
    }

    /// 系列名单开关：没给名单时标准按恒定答案、竞技场拿不准；给了名单就按名单判。
    #[test]
    fn set_name_lists_override_the_constant_answers() {
        let mut db = MapCardsDb::default();
        assert!(db.is_standard_set("GANGS"), "缺省恒真");
        assert_eq!(db.arena_set_legality("CORE"), None, "缺省拿不准");
        db.standard_set_names = Some(vec!["CORE".into()]);
        db.arena_set_names = Some(vec!["TITANS".into()]);
        assert!(db.is_standard_set("CORE"));
        assert!(!db.is_standard_set("GANGS"));
        assert_eq!(db.arena_set_legality("TITANS"), Some(true));
        assert_eq!(db.arena_set_legality("CORE"), Some(false));
    }

    #[test]
    fn pool_query_reads_every_suffix() {
        let (id, branch, half, ctx) = scenario::pool_query("^X@deck/2#7");
        assert_eq!((id, branch, half), ("X", Some("deck"), Some(2)));
        assert_eq!(ctx.side, hm_contract::types::MatchSide::Opp);
        assert_eq!(ctx.entity_id, Some(7));
        let (id, branch, half, ctx) = scenario::pool_query("X");
        assert_eq!((id, branch, half, ctx.entity_id), ("X", None, None, None));
        assert_eq!(ctx.side, hm_contract::types::MatchSide::Me);
    }

    #[test]
    #[should_panic(expected = "is not a number")]
    fn pool_query_rejects_a_suffix_after_the_entity() {
        let _ = scenario::pool_query("X#1@deck");
    }

    #[test]
    #[should_panic(expected = "is not a number")]
    fn pool_query_rejects_a_malformed_half() {
        let _ = scenario::pool_query("X/1@deck");
    }

    #[test]
    fn table_tags_the_line_of_its_first_row() {
        let first = line!() + 2;
        let (file, line, rows) = scenario::table!(
            "a
b"
        );
        assert_eq!((file, line, rows), (file!(), first, "a\nb"));
    }

    #[test]
    #[should_panic(expected = "failing rows:\n  t.rs:11: b\n  t.rs:13: d")]
    fn check_table_runs_every_row_and_names_the_failing_ones() {
        let rows = ("t.rs", 10, "a\nb\nc\nd");
        scenario::check_table(rows, |row| assert!(matches!(row, "a" | "c")));
    }

    #[test]
    #[should_panic(expected = "unknown cast mode")]
    fn seed_pool_rejects_an_unknown_cast_mode() {
        let mut t = scenario::started(vec![scenario::card("X", 1, "SPELL")]);
        scenario::seed_pool(&mut t, &mut scenario::effect_parser(), "S", 1, 100, "X:Z");
    }
}

/// Shared raw-log preparation for scenario tests; contains no card behavior expectations.
pub mod scenario {
    use super::MapCardsDb;
    use crate::{
        cards_db::CardData, events::PowerEvent as E, log::power::PowerLogParser as P,
        tracker::Tracker,
    };
    use serde_json as json;
    #[macro_export]
    macro_rules! scenario_send {
        ($t:expr; $events:expr) => {
            $t.feed_power_events($events, false, true)
        };
    }
    #[macro_export]
    macro_rules! scenario_run {
    ($p:expr, $t:expr, $c:expr; = $($f:tt)*) => { $crate::test_support::scenario::power(&mut $p, &mut $t, &format!($($f)*), $c) };
    ($p:expr, $t:expr, $c:expr; $text:expr) => { $crate::test_support::scenario::power(&mut $p, &mut $t, $text, $c) };
}
    /// Tags a multi-row literal for `check_table` with the file and line of its
    /// first row: rustfmt always moves a multi-line literal argument to the line
    /// after `table!(`.
    #[macro_export]
    macro_rules! scenario_table {
        ($rows:literal) => {
            (file!(), line!() + 1, $rows)
        };
    }
    pub use crate::{scenario_run as run, scenario_send as send, scenario_table as table};
    const HEAD: &str = "CREATE_GAME
GameEntity EntityID=1
    tag=CARDTYPE value=GAME
Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]
    tag=CARDTYPE value=PLAYER
Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]
    tag=CARDTYPE value=PLAYER";
    const NAMES: &[&str] = &[
        "PlayerID=1, PlayerName=Alice#111",
        "PlayerID=2, PlayerName=Bob#222",
    ];

    pub fn parse(p: &mut P, ev: &mut Vec<E>, kind: &str, text: &str) {
        p.handle_line_into(
            &format!("D 10:00:00.0000000 GameState.DebugPrint{kind}() - {text}"),
            ev,
        );
    }

    pub fn header(p: &mut P) -> Vec<E> {
        let mut ev = Vec::new();
        for line in HEAD.lines() {
            parse(p, &mut ev, "Power", line);
        }
        for line in NAMES {
            parse(p, &mut ev, "Game", line);
        }
        ev
    }

    /// Name lines of a ranked / casual / arena game: only the local battle tag is
    /// printed, the opponent is still `UNKNOWN HUMAN PLAYER`.
    const RANKED_NAMES: &[&str] = &[
        "PlayerID=1, PlayerName=Alice#111",
        "PlayerID=2, PlayerName=UNKNOWN HUMAN PLAYER",
    ];

    /// [`header`] in the ranked shape: `CREATE_GAME`, two players and `RANKED_NAMES`.
    /// With a single printed battle tag the parser resolves the local player from the
    /// name lines itself (`try_resolve_local_from_names`) and the returned events carry
    /// its own `LocalPlayer` (player 1, `Alice#111`); the opponent gets no `PlayerName`.
    /// Use it when a scenario must not construct `LocalPlayer` by hand.
    pub fn ranked_header(p: &mut P) -> Vec<E> {
        let mut ev = Vec::new();
        for line in HEAD.lines() {
            parse(p, &mut ev, "Power", line);
        }
        for line in RANKED_NAMES {
            parse(p, &mut ev, "Game", line);
        }
        ev
    }

    pub fn ctx(
        side: hm_contract::types::MatchSide,
        entity_id: Option<i64>,
    ) -> hm_contract::types::CardQueryContext {
        hm_contract::types::CardQueryContext {
            side,
            entity_id,
            match_started_at: 36000000,
        }
    }
    pub fn effect_parser() -> P {
        let mut p = P::new();
        header(&mut p);
        p
    }

    pub fn card(id: &str, dbf_id: i64, card_type: &str) -> CardData {
        CardData {
            id: id.into(),
            name: id.into(),
            dbf_id,
            card_type: Some(card_type.into()),
            collectible: true,
            ..Default::default()
        }
    }

    /// A collectible test card with a localized label and an explicit mana cost.
    pub fn named_card(cost: i64, id: &str, dbf_id: i64, card_type: &str) -> CardData {
        CardData {
            name: format!("卡{id}"),
            cost,
            ..card(id, dbf_id, card_type)
        }
    }

    /// A real deckstring for `def`, ready for `set_active_deck` / `import_opponent_deck`.
    /// hm-core owns the codec and the tracker decodes for real, so tests feed real codes.
    /// Decoding groups cards by count (singles, pairs, rest): the decoded card order is
    /// not the order given here.
    pub fn deck_code(def: &crate::deckstring::DeckDefinition) -> String {
        crate::deckstring::encode_deckstring(def).expect("test deck encodes")
    }

    pub fn expand(line: &str) -> String {
        if line.starts_with(['@', ':']) {
            let (prefix, tag) = if let Some(tag) = line.strip_prefix('@') {
                let (eid, tag) = tag.split_once(' ').expect("tag");
                (format!("TAG_CHANGE Entity={eid} "), tag)
            } else {
                ("    ".into(), &line[1..])
            };
            let (key, value) = tag.split_once('=').expect("tag");
            let value = match (key, value) {
                ("t", "M") => "MINION",
                ("t", "S") => "SPELL",
                ("t", "H") => "HERO",
                ("t", "P") => "HERO_POWER",
                ("t", "W") => "WEAPON",
                (_, v) => v,
            };
            let key = match key {
                "p" => "CONTROLLER",
                "t" => "CARDTYPE",
                "z" => "ZONE",
                k => k,
            };
            format!("{prefix}tag={key} value={value}")
        } else if line.starts_with(['~', '!', '%']) {
            let (id, card) = line[1..].split_once(' ').expect("update");
            let kind = match line.as_bytes()[0] {
                b'~' => "SHOW",
                b'!' => "CHANGE",
                _ => "FULL",
            };
            format!("{kind}_ENTITY - Updating Entity={id} CardID={card}")
        } else if let Some(rest) = line.strip_prefix('+') {
            let (id, card) = rest.split_once(' ').unwrap_or((rest, ""));
            format!("FULL_ENTITY - Creating ID={id} CardID={card}")
        } else if let Some(block) = line.strip_prefix('>') {
            let f: Vec<_> = block.split_whitespace().collect();
            let extra = f
                .get(3)
                .map(|n| {
                    if n.parse::<i64>().is_ok() {
                        format!(" SubOption={n}")
                    } else {
                        format!(" TriggerKeyword={n}")
                    }
                })
                .unwrap_or_default();
            format!(
                "BLOCK_START BlockType={} Entity={} EffectCardId= EffectIndex=0 Target={}{extra}",
                f[0], f[1], f[2]
            )
        } else if line == "." {
            "BLOCK_END".into()
        } else {
            line.to_owned()
        }
    }

    /// Runs `check` on every row of a `table!` literal, then fails once naming
    /// each failing row with its `file:line`.
    #[track_caller]
    pub fn check_table((file, line, rows): (&str, u32, &str), mut check: impl FnMut(&str)) {
        use std::panic::{catch_unwind, AssertUnwindSafe};
        let mut bad = String::new();
        for (n, row) in (line..).zip(rows.lines()) {
            if catch_unwind(AssertUnwindSafe(|| check(row))).is_err() {
                bad += &format!("\n  {file}:{n}: {row}");
            }
        }
        assert!(bad.is_empty(), "failing rows:{bad}");
    }

    pub fn power(p: &mut P, t: &mut Tracker, text: &str, chunk: usize) -> Vec<E> {
        let lines: Vec<_> = text.lines().collect();
        let mut all = Vec::new();
        for batch in lines.chunks(chunk) {
            let mut ev = Vec::new();
            for line in batch {
                parse(p, &mut ev, "Power", &expand(line));
            }
            t.feed_power_events(&ev, false, true);
            all.extend(ev);
        }
        all
    }

    pub fn started(cards: Vec<CardData>) -> Tracker {
        ready(empty(cards))
    }

    pub fn empty(cards: Vec<CardData>) -> Tracker {
        Tracker::new(Box::new(MapCardsDb::from_cards(cards)))
    }

    pub fn ready(mut t: Tracker) -> Tracker {
        reset(&mut t);
        t
    }

    /// [`ready`] in place: a new game with player 1 local on turn 3.
    pub fn reset(t: &mut Tracker) {
        t.set_now(Box::new(|| 36000000));
        send!(t; &json::from_str::<Vec<E>>(
        r#"[
{"type":"gameStart"},
{"type":"localPlayer","playerId":1,"name":"Alice#111"},
{"type":"turn","turn":3,"currentPlayerId":1}
]"#,
    )
    .expect("start"));
    }

    /// [`reset`], then a parsed game with player 1 local: `deal` entities
    /// (`eid:card:controller:zone`, whitespace separated, card may be empty)
    /// are created before `MAIN_READY`, so a deck dealt there is the starting
    /// deck rather than a mid-game shuffle; it ends on turn 3, player 1 to act.
    pub fn game(t: &mut Tracker, deal: &str) -> P {
        reset(t);
        let mut p = P::new();
        send!(t; &header(&mut p));
        send!(t; &[E::LocalPlayer { player_id: 1, name: Some("Alice#111".into()) }]);
        let text = dealt(deal) + "@1 STEP=MAIN_READY\n@1 TURN=3\n@2 CURRENT_PLAYER=1";
        power(&mut p, t, &text, usize::MAX);
        p
    }

    /// Parses scenario lines on top of `p`'s state as one batch, without a tracker.
    /// As in a live log, an entity definition on the last line stays open (no
    /// events yet) until a later line closes it.
    pub fn lines(p: &mut P, text: &str) -> Vec<E> {
        let mut ev = Vec::new();
        for line in text.lines() {
            parse(p, &mut ev, "Power", &expand(line));
        }
        ev
    }

    /// Scenario lines creating each `eid:card:controller:zone` of [`game`]'s `deal`.
    pub fn dealt(deal: &str) -> String {
        let mut text = String::new();
        for spec in deal.split_whitespace() {
            let f: Vec<_> = spec.split(':').collect();
            let [eid, card, controller, zone] = f[..] else {
                panic!("deal {spec:?} is not eid:card:controller:zone");
            };
            text += &format!("+{eid} {card}\n:p={controller}\n:z={zone}\n");
        }
        text
    }

    /// `[^]id[@branch][/half][#entity]`; a malformed number panics instead of
    /// silently querying the whole card or no entity.
    pub fn pool_query(
        raw: &str,
    ) -> (
        &str,
        Option<&str>,
        Option<u8>,
        hm_contract::types::CardQueryContext,
    ) {
        let side = if raw.starts_with('^') {
            hm_contract::types::MatchSide::Opp
        } else {
            hm_contract::types::MatchSide::Me
        };
        let query = raw.trim_start_matches('^');
        let (query, eid) = query
            .split_once('#')
            .map_or((query, None), |(q, e)| (q, Some(number(raw, e))));
        let (query, half) = query
            .split_once('/')
            .map_or((query, None), |(q, h)| (q, Some(number(raw, h))));
        let (query, branch) = query
            .split_once('@')
            .map_or((query, None), |(q, b)| (q, Some(b)));
        (query, branch, half, ctx(side, eid))
    }

    fn number<T: std::str::FromStr>(query: &str, part: &str) -> T {
        part.parse()
            .unwrap_or_else(|_| panic!("pool query {query:?}: {part:?} is not a number"))
    }

    /// Select actual card-detail results. Expectations stay in scenario tests.
    pub fn sideboard_remaining(t: &Tracker) -> Vec<i64> {
        t.deck_vm()
            .expect("deck VM")
            .sideboards
            .iter()
            .flat_map(|s| s.cards.iter().map(|c| c.remaining))
            .collect()
    }

    pub fn cast_stats(t: &Tracker, side: i64) -> (i64, i64, i64) {
        let c = t.counters_vm().expect("counters VM");
        if side == 1 {
            (c.my_spells_played, c.my_spell_mana, c.my_spells_this_turn)
        } else {
            (
                c.opp_spells_played,
                c.opp_spell_mana,
                c.opp_spells_this_turn,
            )
        }
    }

    pub fn pool_cards(t: &Tracker, query: &str) -> Option<Vec<hm_contract::types::CardLiteVM>> {
        let (query, branch, half, context) = pool_query(query);
        let detail = t.card_related_context(query, Some(&context));
        let data = if let Some(half) = half {
            detail
                .dynamic_parts
                .and_then(|p| p.into_iter().find(|p| p.half == half))
                .map(|p| p.dynamic)
        } else {
            detail.dynamic
        };
        data.and_then(|d| match branch {
            Some(label) => d
                .branches?
                .into_iter()
                .find(|b| b.label == label)
                .map(|b| b.cards),
            None => Some(d.cards),
        })
    }

    pub fn prepare_pool(t: &mut Tracker, mode: &str, inputs: &str, log: Option<&str>) {
        reset(t);
        t.deck.clear();
        let mut p = P::new();
        send!(t; &header(&mut p));
        for pid in [1, 2] {
            t.cs.heroes.insert(pid, "HERO_03".into());
        }
        let side: i64 = mode[1..].parse().expect("pool side");
        if side == 0 {
            t.cs.heroes.clear();
        }
        if mode.starts_with('S') {
            run!(p,*t,1; = "@1 TURN=3\n@{} CURRENT_PLAYER=1", side.max(1)+1);
        }
        for (n, input) in inputs.split_whitespace().enumerate() {
            seed_pool(t, &mut p, &mode[..1], side, 100 + n as i64, input);
        }
        if let Some(log) = log {
            run!(p,*t,1; &log.replace(';', "\n"));
        }
        run!(p, *t, 1; "@1 TURN=3");
    }

    /// A raw PLAY fixture. All identities, target facts and subsequent tag
    /// changes are supplied by the caller; no rule expectations live here.
    pub fn cast_scenario(
        mut t: Tracker,
        side: i64,
        spell: &str,
        target: &[&str],
        body: &str,
        chunk: usize,
        close: bool,
    ) -> (Tracker, P) {
        let p = stage_cast(&mut t, side, spell, target, body, chunk, close);
        (t, p)
    }

    /// [`cast_scenario`] on a borrowed tracker.
    pub fn stage_cast(
        t: &mut Tracker,
        side: i64,
        spell: &str,
        target: &[&str],
        body: &str,
        chunk: usize,
        close: bool,
    ) -> P {
        let (target_type, relative_owner, initial) = (
            target[0],
            target[1].parse::<i64>().expect("target owner"),
            target[2],
        );
        let owner = if relative_owner == 0 {
            0
        } else if side == 1 {
            relative_owner
        } else {
            3 - relative_owner
        };
        reset(t);
        let mut p = P::new();
        send!(t; &header(&mut p));
        send!(t; &[E::LocalPlayer { player_id: 1, name: Some("Alice#111".into()) }]);
        let pid = side + 1;
        let ending = if close { "\n." } else { "" };
        let setup = target.get(3).copied().unwrap_or_default();
        run!(p,*t,chunk; = "@1 STEP=MAIN_READY\n@1 TURN=3\n@{pid} CURRENT_PLAYER=1\n{setup}\n+90\n:t={target_type}\n:p={owner}\n:z=PLAY\n+100 {spell}\n:t=S\n:p={side}\n:z=HAND\n>PLAY 100 {initial}\n@100 z=PLAY\n@100 z=GRAVEYARD\n{}{ending}", body.replace(';', "\n"));
        p
    }

    /// Scenario lines creating `card` after the opening: during setup the parser takes the
    /// controller of a revealed card in hand or deck for the local player.
    fn live_card(eid: i64, card: &str, card_type: &str, controller: i64, zone: &str) -> String {
        format!("@1 STEP=MAIN_READY\n+{eid} {card}\n:t={card_type}\n:p={controller}\n:z={zone}")
    }

    pub fn seed_pool(t: &mut Tracker, p: &mut P, kind: &str, side: i64, eid: i64, input: &str) {
        let parts: Vec<_> = input.split(':').collect();
        let id = parts[0];
        let c = t.cards.get_by_alias(id).expect(id).clone();
        match kind {
            "T" => {
                send!(t; &[E::SecretTriggered { entity_id: eid, card_id: id.into(), controller: side, block_seq: eid, root_block_seq: eid }])
            }
            "D" => t.deck.add(c.dbf_id, 1),
            "P" | "X" => {
                let held = live_card(eid, id, &c.card_type.expect(id), side, "HAND");
                let exit = if kind == "P" {
                    format!(">PLAY {eid} 0\n@{eid} z=PLAY\n.")
                } else {
                    format!("@{eid} z=GRAVEYARD")
                };
                run!(*p, *t, 1; = "{held}\n{exit}");
            }
            "S" => {
                let mode = parts.get(1).copied().unwrap_or("");
                assert!(
                    matches!(mode, "" | "O" | "G" | "E" | "Q" | "C"),
                    "unknown cast mode in {input:?}"
                );
                let owner = if mode == "O" { 2 } else { side };
                if mode == "G" {
                    run!(*p, *t, 1; = "{}\n@{eid} z=HAND", live_card(eid, id, "S", owner, "SETASIDE"));
                } else {
                    let block = if mode == "E" { "POWER" } else { "PLAY" };
                    let zone = if matches!(mode, "Q" | "E") {
                        "SECRET"
                    } else {
                        "GRAVEYARD"
                    };
                    run!(*p, *t, 1; = "{}\n>{block} {eid} 0\n@{eid} COUNTER={}\n@{eid} z={zone}\n.", live_card(eid, id, "S", owner, "HAND"), i32::from(mode == "C"));
                }
            }
            "H" | "B" | "K" => {
                if kind == "K" {
                    t.deck.add(c.dbf_id, 1);
                }
                let cost = parts.get(1).map_or(c.cost, |s| s.parse().expect(id));
                let atk = parts
                    .get(2)
                    .map_or(c.attack.unwrap_or(0), |s| s.parse().expect(id));
                let zone = match kind {
                    "H" => "HAND",
                    "K" => "DECK",
                    _ => "PLAY",
                };
                run!(*p, *t, 1; = "+{eid} {id}
:t={}
:p={side}
:z={zone}
:COST={cost}
:ATK={atk}", c.card_type.expect(id));
                if let Some(n) = parts.get(3) {
                    run!(*p,*t,1; = "@{eid} TAG_SCRIPT_DATA_NUM_1={n}");
                }
            }
            _ => unreachable!(),
        }
    }
}
