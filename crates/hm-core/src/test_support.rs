//! 测试替身（C3-14）：[`CardsDb`] 的内存实现，单测与各 crate 的集成测试共用这一份。
//!
//! 此前 13 个方法的 `impl CardsDb` 桩手抄了 8 份（hm-core 5 个集成测试、`tracker::views` /
//! `bg::ops` 的单测、hm-data 的 `tz_catchup`），trait 加一个方法就要改 8 处。现在各处只拿
//! [`MapCardsDb`] 按需打开开关：
//!
//! | 开关 | 缺省 | 打开后 |
//! | --- | --- | --- |
//! | [`alias_lookup`](MapCardsDb::alias_lookup) | 关：`get_by_alias` 只认精确 id | 走 [`card_id_lookup_keys`]（剥 `CORE_` / `VAN_` 等） |
//! | [`dbf_lookup`](MapCardsDb::dbf_lookup) | 开：按 `dbf_id` 线性查 | 关：`get_by_dbf` 恒 `None` |
//! | [`class_lookup`](MapCardsDb::class_lookup) | 关：`class_of` 恒 `None` | 取 `get_by_alias(id).card_class` |
//! | [`secrets_by_mechanic`](MapCardsDb::secrets_by_mechanic) | [`SecretPoolRule::Empty`]：奥秘池为空 | [`SecretPoolRule::AllMechanic`]：卡库里全部带 `SECRET` 机制的牌，不分职业；[`SecretPoolRule::ByClassAndFormat`]：按职业匹配 + 赛制过滤（IR-G2-05：从布尔开关扩成三态，收编 `secrets_counters.rs` 手抄的 `TinyDb`） |
//! | [`gen_pool`](MapCardsDb::gen_pool) | 关：生成池为空 | 可收藏 + [`card_matches_gen_pool`]，按（费用，卡名）排序 |
//! | [`dark_gifts`](MapCardsDb::dark_gifts) | 空 | `is_dark_gift` 命中列表里的 id |
//! | [`standard_sets`](MapCardsDb::standard_sets) | `true` | `is_standard_set` 的恒定答案 |
//! | [`bg_pool`](MapCardsDb::bg_pool) | [`BgPoolRule::Empty`] | 战棋随从池按 `techLevel` 分桶的口径 |
//!
//! 只在 `cfg(test)` 或 `test-support` feature 下编译，生产构建里没有它。
//! 其它 crate 在 `[dev-dependencies]` 里给 hm-core 打开 `test-support`；hm-core 自己的集成测试
//! 由 `tests/*.rs` 的 `required-features` 之外的办法拿到它：工作区门禁跑 `--all-features`，
//! 单跑 `cargo test -p hm-core` 时 hm-core 的自依赖（`[dev-dependencies] hm-core`）打开该 feature。

use indexmap::IndexMap;
use std::sync::Arc;

use crate::card_id::card_id_lookup_keys;
use crate::cards_db::{BgCard, BgMinionPool, CardData, CardPoolFormat, CardsDb, RelatedGroups};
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

/// 奥秘池（`secrets_of_class`）的口径（IR-G2-05：从布尔开关扩成三态，收编
/// `crates/hm-core/tests/secrets_counters.rs` 原先手抄的 `TinyDb::secrets_of_class`）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum SecretPoolRule {
    /// 恒为空池。
    #[default]
    Empty,
    /// 卡库里全部带 `SECRET` 机制的牌，不分职业 / 赛制（原布尔开关 `true` 的口径）。
    AllMechanic,
    /// 按职业精确匹配 + 赛制过滤：`VANILLA` 系列只在 [`CardPoolFormat::Classic`] 下出现，
    /// [`CardPoolFormat::Standard`] / [`CardPoolFormat::Arena`] 各自只认自己的系列白名单，
    /// [`CardPoolFormat::Wild`] 与 `Classic`（非 VANILLA）不设白名单，[`CardPoolFormat::None`]
    /// 恒不命中。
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
    pub bg_pool: BgPoolRule,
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
            bg_pool: BgPoolRule::Empty,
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
                    let set = c.set.as_deref().unwrap_or("");
                    if (set == "VANILLA") != (format == CardPoolFormat::Classic) {
                        return false;
                    }
                    match format {
                        CardPoolFormat::Standard => standard_sets.iter().any(|s| s == set),
                        CardPoolFormat::Arena => arena_sets.iter().any(|s| s == set),
                        CardPoolFormat::Wild | CardPoolFormat::Classic => true,
                        CardPoolFormat::None => false,
                    }
                })
                .cloned()
                .collect(),
        }
    }

    /// 口径同 `hm_data` / 夹具库：可收藏、格式合法、过滤器命中，按（费用，卡名）排序。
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
            .cloned()
            .collect();
        out.sort_by(|a, b| a.cost.cmp(&b.cost).then_with(|| a.name.cmp(&b.name)));
        out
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

    fn is_dark_gift(&self, card_id: &str) -> bool {
        self.dark_gifts.iter().any(|id| id == card_id)
    }

    fn pool_looks_like_dark_gifts(&self, _ids: &[&str]) -> bool {
        false
    }

    fn special_pool_key(&self, _ids: &[&str]) -> Option<String> {
        None
    }

    fn is_standard_set(&self, _set: &str) -> bool {
        self.standard_sets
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
    pub use crate::{scenario_run as run, scenario_send as send};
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
        p.end_batch_into(&mut ev);
        ev
    }

    pub fn ctx(
        side: crate::types::MatchSide,
        entity_id: Option<i64>,
    ) -> crate::types::CardQueryContext {
        crate::types::CardQueryContext {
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

    pub fn power(p: &mut P, t: &mut Tracker, text: &str, chunk: usize) -> Vec<E> {
        let lines: Vec<_> = text.lines().collect();
        let mut all = Vec::new();
        for batch in lines.chunks(chunk) {
            let mut ev = Vec::new();
            for line in batch {
                parse(p, &mut ev, "Power", &expand(line));
            }
            p.end_batch_into(&mut ev);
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
        t.now = Box::new(|| 36000000);
        send!(t; &json::from_str::<Vec<E>>(
        r#"[
{"type":"gameStart"},
{"type":"localPlayer","playerId":1,"name":"Alice#111"},
{"type":"turn","turn":3,"currentPlayerId":1}
]"#,
    )
    .expect("start"));
        t
    }

    pub fn zone(eid: i64, card: &str, controller: i64, from: &str, to: &str) -> E {
        json::from_value(json::json!({
            "type":"zone", "entityId":eid, "cardId":card, "controller":controller,
            "from":from, "to":to, "duringMulligan":false, "beingPlayed":false,
            "setupPhase":false, "premium":0
        }))
        .expect("zone")
    }

    pub fn played(eid: i64, card: &str, controller: i64, to: &str) -> E {
        let mut ev = zone(eid, card, controller, "HAND", to);
        if let E::Zone { being_played, .. } = &mut ev {
            *being_played = true;
        }
        ev
    }

    pub fn pool_query(
        query: &str,
    ) -> (
        &str,
        Option<&str>,
        Option<u8>,
        crate::types::CardQueryContext,
    ) {
        let side = if query.starts_with('^') {
            crate::types::MatchSide::Opp
        } else {
            crate::types::MatchSide::Me
        };
        let query = query.trim_start_matches('^');
        let (query, eid) = query
            .split_once('#')
            .map_or((query, None), |(q, e)| (q, e.parse().ok()));
        let (query, half) = query
            .split_once('/')
            .map_or((query, None), |(q, h)| (q, h.parse::<u8>().ok()));
        let (query, branch) = query
            .split_once('@')
            .map_or((query, None), |(q, b)| (q, Some(b)));
        (query, branch, half, ctx(side, eid))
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

    pub fn pool_cards(t: &Tracker, query: &str) -> Option<Vec<crate::types::CardLiteVM>> {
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

    pub fn prepare_pool(mut t: Tracker, mode: &str, inputs: &str, log: Option<&str>) -> Tracker {
        t = ready(t);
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
            run!(p,t,1; = "@1 TURN=3\n@{} CURRENT_PLAYER=1", side.max(1)+1);
        }
        for (n, input) in inputs.split_whitespace().enumerate() {
            seed_pool(&mut t, &mut p, &mode[..1], side, 100 + n as i64, input);
        }
        if let Some(log) = log {
            run!(p,t,1; &log.replace(';', "\n"));
        }
        run!(p, t, 1; "@1 TURN=3");
        t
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
        t = ready(t);
        let mut p = P::new();
        send!(t; &header(&mut p));
        send!(t; &[E::LocalPlayer { player_id: 1, name: Some("Alice#111".into()) }]);
        let pid = side + 1;
        let ending = if close { "\n." } else { "" };
        let setup = target.get(3).copied().unwrap_or_default();
        run!(p,t,chunk; = "@1 STEP=MAIN_READY\n@1 TURN=3\n@{pid} CURRENT_PLAYER=1\n{setup}\n+90\n:t={target_type}\n:p={owner}\n:z=PLAY\n+100 {spell}\n:t=S\n:p={side}\n:z=HAND\n>PLAY 100 {initial}\n@100 z=PLAY\n@100 z=GRAVEYARD\n{}{ending}", body.replace(';', "\n"));
        (t, p)
    }

    pub fn seed_pool(t: &mut Tracker, p: &mut P, kind: &str, side: i64, eid: i64, input: &str) {
        let parts: Vec<_> = input.split(':').collect();
        let id = parts[0];
        let c = t.cards.get_by_alias(id).expect(id).clone();
        match kind {
            "T" => {
                send!(t; &[E::SecretTriggered { entity_id: eid, card_id: id.into(), controller: side, block_seq: eid }])
            }
            "D" => t.deck.add(c.dbf_id, 1),
            "P" => send!(t; &[played(eid, id, side, "PLAY")]),
            "X" => send!(t; &[zone(eid, id, side, "HAND", "GRAVEYARD")]),
            "S" => {
                let mode = parts.get(1).copied().unwrap_or("");
                let owner = if mode == "O" { 2 } else { side };
                if mode == "G" {
                    send!(t; &[zone(eid, id, owner, "SETASIDE", "HAND")]);
                } else {
                    let block = if mode == "E" { "POWER" } else { "PLAY" };
                    let zone = if matches!(mode, "Q" | "E") {
                        "SECRET"
                    } else {
                        "GRAVEYARD"
                    };
                    run!(*p, *t, 1; = "@1 STEP=MAIN_READY\n+{eid} {id}\n:t=S\n:p={owner}\n:z=HAND\n>{block} {eid} 0\n@{eid} COUNTER={}\n@{eid} z={zone}\n.", i32::from(mode == "C"));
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
