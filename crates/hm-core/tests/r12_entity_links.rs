//! 实体关联标签的消费侧：关联卡号、关联实体与碎裂状态。
//! 解析器已按名字转发 `DISPLAY_CARD_ON_MOUSEOVER`（1078，关联牌 dbfId）/ `TAG_SCRIPT_DATA_ENT_1`（4，实体 id）/
//! `SHATTERED`（4240，=1 才发）；本文件只测 tracker：阿扎达斯之锤 `BE_055t`、恐怖之卵 `EDR_454t`、上层精灵学徒
//! `TIME_704t`（1078 → 单张）、乌索尔的光环 `EDR_259e1`（4 → 实体反查卡号 → 单张）、时间之沙 `TIME_EVENT_999t`
//! 创建的牌（`SHATTERED` 门槛）。每族一条正例、一条「标签缺失不猜」。

use hm_contract::types::{DynamicRelatedKind, DynamicRelatedVM, MatchSide};
use hm_core::cards_db::{CardData, CardPoolFormat, CardsDb, RelatedGroups};
use hm_core::events::PowerEvent;
use hm_core::log::power::PowerLogParser;
use hm_core::rules::gen_pool::GenPoolFilter;
use hm_core::rules::RuleSet;
use hm_core::test_support::scenario::named_card;
use hm_core::test_support::scenario::{lines, ranked_header};
use hm_core::test_support::MapCardsDb;
use hm_core::tracker::Tracker;
use std::path::PathBuf;

/// 卡库替身：时间之沙 `TIME_EVENT_999t` 与另一张生成牌 `OTHER_GEN` 各有两张静态衍生物（对手手牌「候选」的取材），
/// 其余照 [`MapCardsDb`]。
struct LinkDb(MapCardsDb);

impl CardsDb for LinkDb {
    fn get(&self, card_id: &str) -> Option<&CardData> {
        self.0.get(card_id)
    }
    fn get_by_alias(&self, card_id: &str) -> Option<&CardData> {
        self.0.get_by_alias(card_id)
    }
    fn get_by_dbf(&self, dbf_id: i64) -> Option<&CardData> {
        self.0.get_by_dbf(dbf_id)
    }
    fn related_groups_of(&self, card_id: &str) -> RelatedGroups {
        let tokens = match card_id {
            "TIME_EVENT_999t" => ["TOK_A", "TOK_B"],
            "OTHER_GEN" => ["TOK_C", "TOK_D"],
            _ => return RelatedGroups::default(),
        };
        RelatedGroups {
            parents: Vec::new(),
            tokens: tokens
                .iter()
                .filter_map(|id| self.0.get(id).cloned())
                .collect(),
        }
    }
    fn secrets_of_class(&self, class: &str, format: CardPoolFormat) -> Vec<CardData> {
        self.0.secrets_of_class(class, format)
    }
    fn collectible_pool(
        &self,
        filter: &GenPoolFilter,
        format: CardPoolFormat,
        klass: Option<&str>,
    ) -> Vec<CardData> {
        self.0.collectible_pool(filter, format, klass)
    }
    fn class_of(&self, card_id: &str) -> Option<String> {
        self.0.class_of(card_id)
    }
    fn past_pool(&self, filter: &GenPoolFilter, klass: Option<&str>) -> Option<Vec<CardData>> {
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
    fn arena_set_legality_at_build(&self, set: &str, game_build: Option<i64>) -> Option<bool> {
        matches!(game_build, Some(256_589 | 258_741)).then_some(set == "CORE")
    }
    fn bg_minions_by_tier(&self) -> hm_core::cards_db::BgMinionPool {
        self.0.bg_minions_by_tier()
    }
}

/// 真规则表 + 内存卡库；真实 dbfId（锤 132338 / 蛋 114609 / 学徒 122590 / 光环 116020 / 时间之沙 122549；
/// 奥术飞弹 564、晦鳞巢母 122500 取自真机日志里的 1078 值）。开局由 [`begun`] 经解析器产生。
fn tracker() -> Tracker {
    let rules = RuleSet::load(
        &PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("data")
            .join("rules"),
    );
    assert!(rules.rule_data_issues().is_empty());
    let mut db = MapCardsDb::from_cards([
        named_card(3, "BE_055t", 132_338, "WEAPON"),
        named_card(3, "EDR_454t", 114_609, "MINION"),
        named_card(1, "MEND_046t", 130_722, "MINION"),
        named_card(3, "TIME_704t", 122_590, "MINION"),
        named_card(3, "EDR_259e1", 116_020, "SPELL"),
        named_card(3, "TIME_EVENT_999t", 122_549, "SPELL"),
        named_card(3, "OTHER_GEN", 700, "SPELL"),
        CardData {
            card_class: Some("MAGE".into()),
            ..named_card(3, "SPELL_A", 564, "SPELL")
        },
        named_card(3, "DRAGON_A", 122_500, "MINION"),
        CardData {
            card_class: Some("DRUID".into()),
            ..named_card(3, "SPELL_B", 777, "SPELL")
        },
        named_card(3, "SPELL_C", 888, "SPELL"),
        named_card(4, "CATA_479t", 123141, "SPELL"),
        named_card(4, "CATA_479t2", 123142, "SPELL"),
        named_card(3, "TOK_A", 901, "SPELL"),
        named_card(3, "TOK_B", 902, "SPELL"),
        named_card(3, "TOK_C", 903, "SPELL"),
        named_card(3, "TOK_D", 904, "SPELL"),
    ]);
    db.gen_pool = true;
    Tracker::new(Box::new(LinkDb(db)))
        .with_now(Box::new(|| 1_789_819_200_000))
        .with_rules(Box::new(rules))
}

fn feed(t: &mut Tracker, evs: Vec<PowerEvent>) {
    t.feed_power_events(&evs, false, true);
}

/// 场景行经解析器喂给 tracker（一批）。
fn log(t: &mut Tracker, p: &mut PowerLogParser, text: &str) {
    feed(t, lines(p, text));
}

/// 解析器开一局（`CREATE_GAME` + 天梯形状的名字行 → `GameStart` / `LocalPlayer`，本地 = 1、对手 = 2）到第 3 回合
///（我方行动），再在对局中建好 `entities`（场景行）。
fn begun(t: &mut Tracker, entities: &str) -> PowerLogParser {
    let mut p = PowerLogParser::new();
    feed(t, ranked_header(&mut p));
    log(
        t,
        &mut p,
        "@1 STEP=MAIN_READY\n@1 TURN=3\n@2 CURRENT_PLAYER=1",
    );
    log(t, &mut p, &format!("{entities}\n@1 STEP=MAIN_ACTION"));
    p
}

fn related(
    t: &Tracker,
    card_id: &str,
    side: MatchSide,
    entity_id: Option<i64>,
) -> Option<DynamicRelatedVM> {
    t.dynamic_related_for(card_id, side, entity_id)
}

fn ids(t: &Tracker, card_id: &str, side: MatchSide, entity_id: Option<i64>) -> Option<Vec<String>> {
    let vm = related(t, card_id, side, entity_id)?;
    assert_eq!(vm.kind, DynamicRelatedKind::Genpool);
    assert_eq!(vm.title_key.as_deref(), Some("pop.linkedCard"));
    Some(vm.cards.into_iter().map(|c| c.card_id).collect())
}

fn want(list: &[&str]) -> Option<Vec<String>> {
    Some(list.iter().map(|id| (*id).to_owned()).collect())
}

/// 第 11 族：锤实体的 `DISPLAY_CARD_ON_MOUSEOVER` = 法术 dbfId → 悬停锤列那一张法术；独立 `TAG_CHANGE` 与定义块
/// 里的数值写法（收尾补发）都认；对手的公开装备也能查到。
#[test]
fn hammer_lists_the_spell_named_by_display_card_on_mouseover() {
    let mut t = tracker();
    let mut p = begun(&mut t, "+100 BE_055t\n:t=W\n:p=1\n:z=PLAY");
    log(&mut t, &mut p, "@100 DISPLAY_CARD_ON_MOUSEOVER=564");
    assert_eq!(
        ids(&t, "BE_055t", MatchSide::Me, Some(100)),
        want(&["SPELL_A"])
    );
    // 对手的锤子（公开）：定义块里写数值 1078，收尾补发
    log(
        &mut t,
        &mut p,
        "+101 BE_055t\n:1078=564\n:t=W\n:p=2\n:z=PLAY\n@1 TURN=4",
    );
    assert_eq!(
        ids(&t, "BE_055t", MatchSide::Opp, Some(101)),
        want(&["SPELL_A"])
    );
}

#[test]
fn opponent_hammer_keeps_the_chosen_spell_private_until_equip() {
    for (game_type, format_type) in [
        ("GT_RANKED", Some("FT_STANDARD")),
        ("GT_RANKED", Some("FT_WILD")),
        ("GT_ARENA", None),
        ("GT_UNDERGROUND_ARENA", None),
    ] {
        let mut t = tracker();
        let mut p = begun(&mut t, "+101 BE_055t\n:t=W\n:p=2\n:z=HAND");
        feed(
            &mut t,
            vec![PowerEvent::GameMeta {
                build_number: Some(258_741),
                game_type: Some(game_type.into()),
                format_type: format_type.map(str::to_owned),
                scenario_id: None,
            }],
        );
        log(&mut t, &mut p, "@101 DISPLAY_CARD_ON_MOUSEOVER=564");
        let query = hm_contract::types::CardQueryContext {
            side: MatchSide::Opp,
            entity_id: Some(101),
            match_started_at: t.match_started_at().unwrap(),
        };

        assert!(
            t.card_related_context("BE_055t", Some(&query))
                .dynamic
                .is_none(),
            "{game_type} {format_type:?}"
        );

        log(&mut t, &mut p, ">PLAY 101 0\n@101 z=PLAY\n.");
        let equipped = t
            .card_related_context("BE_055t", Some(&query))
            .dynamic
            .expect("publicly equipped hammer");
        assert_eq!(equipped.title_key.as_deref(), Some("pop.linkedCard"));
        assert_eq!(equipped.cards.len(), 1);
        assert_eq!(equipped.cards[0].card_id, "SPELL_A");

        log(&mut t, &mut p, "@101 z=GRAVEYARD");
        assert_eq!(
            ids(&t, "BE_055t", MatchSide::Opp, Some(101)),
            want(&["SPELL_A"])
        );
    }
}

#[test]
fn hammer_links_only_the_public_spell_resolved_by_its_own_trigger() {
    let mut t = tracker();
    let mut p = begun(
        &mut t,
        "+101 BE_055t\n:t=W\n:p=2\n:z=HAND\n+102 BE_055t\n:t=W\n:p=2\n:z=HAND",
    );
    feed(
        &mut t,
        vec![PowerEvent::GameMeta {
            build_number: Some(258_741),
            game_type: Some("GT_RANKED".into()),
            format_type: Some("FT_STANDARD".into()),
            scenario_id: None,
        }],
    );
    let unresolved = |t: &Tracker, entity| {
        assert!(related(t, "BE_055t", MatchSide::Opp, Some(entity)).is_none());
    };
    unresolved(&t, 101);
    log(&mut t, &mut p, ">PLAY 101 0\n@101 z=PLAY\n.");

    // 非该锤触发的生成者、敌方法术或深层无关触发都不会建立法术关联。
    for (spell, owner, creator, nested) in [
        (201, 2, 102, false),
        (202, 1, 101, false),
        (203, 2, 101, true),
    ] {
        let inner = if nested { ">TRIGGER 102 0\n" } else { "" };
        let close_inner = if nested { ".\n" } else { "" };
        log(&mut t, &mut p, &format!(
            ">TRIGGER 101 0\n{inner}+{spell} SPELL_B\n:t=S\n:p={owner}\n:CREATOR={creator}\n:z=SETASIDE\n\
             @{spell} z=PLAY\n@{spell} REVEALED=1\n>POWER {spell} 0\n.\n{close_inner}."
        ));
        unresolved(&t, 101);
    }

    log(
        &mut t,
        &mut p,
        ">TRIGGER 101 0\n>DEATHS 1 0\n@101 z=GRAVEYARD\n.\n\
         +204 SPELL_A\n:t=S\n:p=2\n:CREATOR=101\n:CREATOR_DBID=132338\n:z=SETASIDE\n\
         @204 z=PLAY\n@204 REVEALED=1\n>POWER 204 0",
    );
    unresolved(&t, 102);
    log(&mut t, &mut p, ".\n.");
    assert_eq!(
        ids(&t, "BE_055t", MatchSide::Opp, Some(101)),
        want(&["SPELL_A"])
    );
    let played = hm_contract::types::CardQueryContext {
        side: MatchSide::Opp,
        entity_id: None,
        match_started_at: t.match_started_at().unwrap(),
    };
    let result = t
        .opponent_row_details("BE_055t", Some(&played))
        .dynamic
        .unwrap();
    assert_eq!(result.title_key.as_deref(), Some("pop.linkedCard"));
    assert_eq!(
        result
            .cards
            .iter()
            .map(|card| card.card_id.as_str())
            .collect::<Vec<_>>(),
        ["SPELL_A"]
    );
    assert!(related(&t, "BE_055t", MatchSide::Me, Some(101)).is_none());
    unresolved(&t, 102);

    log(&mut t, &mut p, "@101 DISPLAY_CARD_ON_MOUSEOVER=777");
    assert_eq!(
        ids(&t, "BE_055t", MatchSide::Opp, Some(101)),
        want(&["SPELL_B"])
    );
}

#[test]
fn hammer_candidates_require_a_known_entity_and_supported_format() {
    let cases = [
        ("GT_RANKED", Some("FT_STANDARD"), true),
        ("GT_RANKED", Some("FT_WILD"), true),
        ("GT_ARENA", None, true),
        ("GT_UNDERGROUND_ARENA", None, true),
        ("GT_ARENA", None, false),
        ("GT_UNDERGROUND_ARENA", None, false),
        ("GT_TAVERNBRAWL", Some("FT_WILD"), true),
    ];
    for (game_type, format_type, known_build) in cases {
        let mut t = tracker();
        let mut p = begun(
            &mut t,
            "+100 BE_055t\n:t=W\n:p=1\n:z=PLAY\n+101 BE_055t\n:t=W\n:p=2\n:z=HAND",
        );
        feed(
            &mut t,
            vec![PowerEvent::GameMeta {
                build_number: known_build.then_some(256_589),
                game_type: Some(game_type.into()),
                format_type: format_type.map(str::to_owned),
                scenario_id: None,
            }],
        );
        for (side, entity) in [(MatchSide::Me, 100), (MatchSide::Opp, 101)] {
            assert!(
                related(&t, "BE_055t", side, Some(entity)).is_none(),
                "{game_type} {side:?}"
            );
            let query = hm_contract::types::CardQueryContext {
                side,
                entity_id: Some(entity),
                match_started_at: t.match_started_at().unwrap(),
            };
            assert!(t
                .card_related_context("BE_055t", Some(&query))
                .dynamic
                .is_none());
        }
        assert!(related(&t, "BE_055t", MatchSide::Opp, Some(100)).is_none());
        assert!(related(&t, "BE_055t", MatchSide::Me, None).is_none());
        log(&mut t, &mut p, "@100 DISPLAY_CARD_ON_MOUSEOVER=777");
        assert_eq!(
            ids(&t, "BE_055t", MatchSide::Me, Some(100)),
            want(&["SPELL_B"])
        );
    }
}

#[test]
fn hammer_without_a_resolvable_spell_link_does_not_infer_the_binding() {
    let mut t = tracker();
    let mut p = begun(&mut t, "+100 BE_055t\n:t=W\n:p=1\n:z=PLAY");
    assert!(
        related(&t, "BE_055t", MatchSide::Me, None).is_none(),
        "没有实体就不能按同名卡猜"
    );
    log(&mut t, &mut p, "@100 DISPLAY_CARD_ON_MOUSEOVER=99999");
    assert!(
        related(&t, "BE_055t", MatchSide::Me, Some(100)).is_none(),
        "卡库解析不到的 dbfId 不出"
    );
    log(&mut t, &mut p, "@100 DISPLAY_CARD_ON_MOUSEOVER=122500");
    assert!(related(&t, "BE_055t", MatchSide::Me, Some(100)).is_none());
    assert!(
        related(&t, "BE_055t", MatchSide::Me, Some(555)).is_none(),
        "别的实体没有标签"
    );
}

/// 第 14 族：真机日志的形状——蛋先在 SETASIDE 建好、再 `TAG_CHANGE` 1078 = 被复制的龙、再上场；墓地里留着，
/// 进 SETASIDE 才清。创建时就带 1078 进 SETASIDE 的也要留着（定义块的标签先于 `CREATED→SETASIDE` 发出）。
#[test]
fn egg_lists_the_dragon_and_forgets_it_when_set_aside() {
    let mut t = tracker();
    let mut p = begun(&mut t, "+131 EDR_454t\n:t=M\n:p=1\n:z=SETASIDE");
    log(
        &mut t,
        &mut p,
        "@131 DISPLAY_CARD_ON_MOUSEOVER=122500\n@131 z=PLAY",
    );
    assert_eq!(
        ids(&t, "EDR_454t", MatchSide::Me, Some(131)),
        want(&["DRAGON_A"])
    );
    log(&mut t, &mut p, "@131 z=GRAVEYARD");
    assert_eq!(
        ids(&t, "EDR_454t", MatchSide::Me, Some(131)),
        want(&["DRAGON_A"]),
        "亡语结算期间蛋在墓地，关联仍在"
    );
    log(&mut t, &mut p, "@131 z=SETASIDE");
    assert!(
        related(&t, "EDR_454t", MatchSide::Me, Some(131)).is_none(),
        "进 SETASIDE 清掉"
    );
    log(
        &mut t,
        &mut p,
        "+132 EDR_454t\n:1078=122500\n:t=M\n:p=1\n:z=SETASIDE\n@132 z=PLAY",
    );
    assert_eq!(
        ids(&t, "EDR_454t", MatchSide::Me, Some(132)),
        want(&["DRAGON_A"]),
        "创建进 SETASIDE 不算离场"
    );
}

/// 第 14 族反例：没有 1078 的蛋不猜（不按「友方龙」卡文列池）。
#[test]
fn egg_without_the_tag_shows_nothing() {
    let mut t = tracker();
    begun(&mut t, "+131 EDR_454t\n:t=M\n:p=1\n:z=PLAY");
    assert!(related(&t, "EDR_454t", MatchSide::Me, Some(131)).is_none());
}

#[test]
fn bashana_treants_show_only_the_spell_linked_to_each_entity() {
    let mut t = tracker();
    let mut p = begun(
        &mut t,
        "+191 MEND_046t\n:t=M\n:p=1\n:z=HAND\n+194 MEND_046t\n:t=M\n:p=1\n:z=HAND\n+300\n:p=2\n:z=HAND",
    );
    log(
        &mut t,
        &mut p,
        "@191 DISPLAY_CARD_ON_MOUSEOVER=777\n@194 1078=700",
    );
    let spells = |t: &Tracker, id| ids(t, "MEND_046t", MatchSide::Me, Some(id));
    assert_eq!(spells(&t, 191), want(&["SPELL_B"]));
    assert_eq!(spells(&t, 194), want(&["OTHER_GEN"]));
    assert!(related(&t, "MEND_046t", MatchSide::Opp, Some(300)).is_none());
    // The real zero occurs inside CHANGE_ENTITY, after the treant leaves hand.
    log(
        &mut t,
        &mut p,
        "@191 z=PLAY\n!191 JAIL_986\n:t=M\n:p=1\n:z=PLAY\n:1078=0\n@1 STEP=MAIN_ACTION",
    );
    assert!(related(&t, "MEND_046t", MatchSide::Me, Some(191)).is_none());
    assert_eq!(spells(&t, 194), want(&["OTHER_GEN"]));
}

/// 第 16 族：学徒在手就有、洗回牌库也在；对手的学徒在手时实体隐藏（没有标签）→ 不出，打出后 `SHOW_ENTITY`
/// 带 1078 → 可见。
#[test]
fn pupil_keeps_its_spell_in_deck_and_opponents_shows_once_played() {
    let mut t = tracker();
    let mut p = begun(
        &mut t,
        "+200 TIME_704t\n:t=M\n:p=1\n:z=HAND\n+300\n:p=2\n:z=HAND",
    );
    log(&mut t, &mut p, "@200 DISPLAY_CARD_ON_MOUSEOVER=777");
    assert_eq!(
        ids(&t, "TIME_704t", MatchSide::Me, Some(200)),
        want(&["SPELL_B"])
    );
    log(&mut t, &mut p, "@200 z=DECK");
    assert_eq!(
        ids(&t, "TIME_704t", MatchSide::Me, Some(200)),
        want(&["SPELL_B"]),
        "洗回牌库仍列那张法术"
    );
    assert!(
        related(&t, "TIME_704t", MatchSide::Opp, Some(300)).is_none(),
        "对手手里的学徒隐藏，没有标签"
    );
    log(
        &mut t,
        &mut p,
        ">PLAY 300 0\n~300 TIME_704t\n:t=M\n:p=2\n:1078=777\n:z=PLAY\n.",
    );
    assert_eq!(
        ids(&t, "TIME_704t", MatchSide::Opp, Some(300)),
        want(&["SPELL_B"]),
        "打出后可见"
    );
}

/// 第 12 族：光环的 `TAG_SCRIPT_DATA_ENT_1` = 要重放那张牌的实体 id → 卡号。手牌 / 牌库里的已知身份直接反查；
/// 真机形状（对手乌索尔）：法术复制匿名建在 SETASIDE、`SHOW_ENTITY` 揭示，光环再建在 SETASIDE、揭示时带
/// ENT_1 进 SECRET——按 SETASIDE 里公开过的身份反查。
#[test]
fn aura_lists_the_replayed_card_by_entity_lookup() {
    let mut t = tracker();
    let mut p = begun(
        &mut t,
        "+40 SPELL_C\n:t=S\n:p=1\n:z=HAND\n+41 EDR_259e1\n:t=S\n:p=1\n:z=SECRET",
    );
    assert!(related(&t, "EDR_259e1", MatchSide::Me, Some(41)).is_none());
    log(&mut t, &mut p, "@41 TAG_SCRIPT_DATA_ENT_1=40");
    assert_eq!(
        ids(&t, "EDR_259e1", MatchSide::Me, Some(41)),
        want(&["SPELL_C"])
    );
    log(
        &mut t,
        &mut p,
        "+196\n:p=2\n:z=SETASIDE\n~196 SPELL_C\n:t=S\n:p=2\n:z=SETASIDE\n\
         +197\n:p=2\n:z=SETASIDE\n~197 EDR_259e1\n:t=S\n:p=2\n:TAG_SCRIPT_DATA_ENT_1=196\n:z=SECRET\n\
         @1 TURN=4",
    );
    assert_eq!(
        ids(&t, "EDR_259e1", MatchSide::Opp, Some(197)),
        want(&["SPELL_C"]),
        "SETASIDE 里揭示过的复制"
    );
    log(&mut t, &mut p, "@196 z=GRAVEYARD");
    assert!(
        related(&t, "EDR_259e1", MatchSide::Opp, Some(197)).is_none(),
        "复制离开 SETASIDE 后没有身份可查，不猜"
    );
}

/// 第 12 族反例：没有 ENT_1、或指向一个从未公开过身份的实体 → 不出。
#[test]
fn aura_without_a_nameable_target_shows_nothing() {
    let mut t = tracker();
    let mut p = begun(
        &mut t,
        "+41 EDR_259e1\n:t=S\n:p=1\n:z=SECRET\n+42\n:p=2\n:z=HAND",
    );
    assert!(related(&t, "EDR_259e1", MatchSide::Me, Some(41)).is_none());
    log(&mut t, &mut p, "@41 TAG_SCRIPT_DATA_ENT_1=42");
    assert!(
        related(&t, "EDR_259e1", MatchSide::Me, Some(41)).is_none(),
        "指向对手手里的隐藏实体，查不到卡号"
    );
    log(&mut t, &mut p, "@41 TAG_SCRIPT_DATA_ENT_1=99");
    assert!(
        related(&t, "EDR_259e1", MatchSide::Me, Some(41)).is_none(),
        "指向从未见过的实体"
    );
}

/// 第 17 族：时间之沙创建进对手手牌的牌，带 `SHATTERED=1` 的才给候选；没带的不给；别的创建者不设门槛。
#[test]
fn sands_of_time_created_cards_need_shattered_for_candidates() {
    let mut t = tracker();
    begun(
        &mut t,
        "+60 TIME_EVENT_999t\n:t=S\n:p=2\n:z=PLAY\n+70 OTHER_GEN\n:t=S\n:p=2\n:z=PLAY\n\
         +61\n:p=2\n:z=HAND\n:CREATOR=60\n:SHATTERED=1\n\
         +62\n:p=2\n:z=HAND\n:CREATOR=60\n\
         +63\n:p=2\n:z=HAND\n:CREATOR=70",
    );
    let hand = t.opp_vm().hand;
    let possible = |entity: i64| -> Option<Vec<String>> {
        let rec = hand
            .iter()
            .find(|c| c.entity_id == entity)
            .unwrap_or_else(|| panic!("对手手牌里应有实体 {entity}"));
        assert_eq!(
            rec.creator_card_id.as_deref(),
            Some(if entity == 63 {
                "OTHER_GEN"
            } else {
                "TIME_EVENT_999t"
            }),
            "用例前提：创建者已记下"
        );
        rec.possible_cards
            .as_ref()
            .map(|p| p.iter().map(|c| c.card_id.clone()).collect())
    };
    assert_eq!(
        possible(61),
        want(&["CATA_479t", "CATA_479t2"]),
        "碎裂标记只给可能入手的碎片"
    );
    assert_eq!(possible(62), None, "没有 SHATTERED 的不给");
    assert_eq!(
        possible(63),
        want(&["TOK_C", "TOK_D"]),
        "别的创建者不设门槛"
    );
}

/// 变形不清：阿扎达斯之锤本身就是被发现的法术在手里经 `CHANGE_ENTITY` 变来的，新身份的 1078
/// 写在同一个定义块里、先于揭示到达——按实体记的关联不能被变形（`identity_changed`）清掉，否则锤子永远列不出
/// 法术。变形后定义块里没再带标签的实体同样留着旧关联（表按实体记），但新身份不在分派表里就不出。
#[test]
fn transformed_entities_keep_their_links() {
    let mut t = tracker();
    let mut p = begun(&mut t, "+100 SPELL_B\n:t=S\n:p=1\n:z=HAND");
    assert!(related(&t, "BE_055t", MatchSide::Me, Some(100)).is_none());
    // 发现得到的法术 100 在手里变成锤子，1078 在 CHANGE_ENTITY 的定义块里
    log(
        &mut t,
        &mut p,
        ">TRIGGER 2 0\n!100 BE_055t\n:t=W\n:1078=564\n.",
    );
    assert_eq!(
        ids(&t, "BE_055t", MatchSide::Me, Some(100)),
        want(&["SPELL_A"]),
        "变形带来的 1078 没被变形本身清掉"
    );
    log(&mut t, &mut p, "@100 z=PLAY");
    assert_eq!(
        ids(&t, "BE_055t", MatchSide::Me, Some(100)),
        want(&["SPELL_A"]),
        "装备后仍在"
    );
    // 学徒 200 带 1078；之后在手里变形成别的牌（定义块里没有 1078）
    log(
        &mut t,
        &mut p,
        "+200 TIME_704t\n:t=M\n:p=1\n:z=HAND\n@200 DISPLAY_CARD_ON_MOUSEOVER=777",
    );
    assert_eq!(
        ids(&t, "TIME_704t", MatchSide::Me, Some(200)),
        want(&["SPELL_B"])
    );
    log(&mut t, &mut p, ">TRIGGER 2 0\n!200 SPELL_C\n:t=S\n.");
    assert_eq!(
        t.cs.linked_dbf.get(&200),
        Some(&777),
        "表按实体记，变形不清"
    );
    assert!(
        related(&t, "SPELL_C", MatchSide::Me, Some(200)).is_none(),
        "新身份不在分派表里，不出"
    );
}

/// 进 `REMOVEDFROMGAME` 清掉：三张表（1078 / `TAG_SCRIPT_DATA_ENT_1` / `SHATTERED`）都随实体
/// 离开游戏而清；进墓地不清（亡语结算期还要查）。
#[test]
fn links_are_forgotten_when_the_entity_is_removed_from_game() {
    let mut t = tracker();
    let mut p = begun(
        &mut t,
        "+131 EDR_454t\n:t=M\n:p=1\n:z=PLAY\n:1078=122500\n\
         +40 SPELL_C\n:t=S\n:p=1\n:z=HAND\n\
         +41 EDR_259e1\n:t=S\n:p=1\n:z=SECRET\n:TAG_SCRIPT_DATA_ENT_1=40\n\
         +60 TIME_EVENT_999t\n:t=S\n:p=2\n:z=PLAY\n\
         +61\n:p=2\n:z=HAND\n:CREATOR=60\n:SHATTERED=1",
    );
    assert_eq!(
        ids(&t, "EDR_454t", MatchSide::Me, Some(131)),
        want(&["DRAGON_A"]),
        "前置：蛋的关联在"
    );
    assert_eq!(
        ids(&t, "EDR_259e1", MatchSide::Me, Some(41)),
        want(&["SPELL_C"]),
        "前置：光环的关联在"
    );
    assert!(t.cs.shattered.contains(&61), "前置：碎裂标记在");
    log(&mut t, &mut p, "@131 z=GRAVEYARD");
    assert_eq!(
        ids(&t, "EDR_454t", MatchSide::Me, Some(131)),
        want(&["DRAGON_A"]),
        "进墓地不清"
    );
    log(
        &mut t,
        &mut p,
        "@131 z=REMOVEDFROMGAME\n@41 z=REMOVEDFROMGAME\n@61 z=REMOVEDFROMGAME",
    );
    assert!(
        related(&t, "EDR_454t", MatchSide::Me, Some(131)).is_none(),
        "1078 清掉"
    );
    assert!(
        related(&t, "EDR_259e1", MatchSide::Me, Some(41)).is_none(),
        "ENT_1 清掉"
    );
    assert!(!t.cs.shattered.contains(&61), "SHATTERED 清掉");
    assert!(
        !t.cs.linked_dbf.contains_key(&131) && !t.cs.linked_entity.contains_key(&41),
        "表里也没有了，不只是查不到"
    );
}
