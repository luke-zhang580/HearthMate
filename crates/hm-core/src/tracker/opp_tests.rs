use super::*;

/// `oppVM.guess` 的逐张推测。
#[cfg(test)]
mod guess_tests {
    use super::HandShift;
    use crate::cards_db::CardData;
    use crate::test_support::MapCardsDb;
    use crate::tracker::{
        ArchetypeCoreCard, ArchetypeDb, ArchetypeGuessCard, ArchetypeHit, Tracker,
    };

    struct FakeDb(ArchetypeHit);

    impl ArchetypeDb for FakeDb {
        fn match_archetype(
            &self,
            _klass: Option<&str>,
            _played: &[String],
            _lang: &str,
        ) -> Option<ArchetypeHit> {
            Some(self.0.clone())
        }
    }

    fn card(id: &str, cost: i64) -> CardData {
        CardData {
            id: id.into(),
            dbf_id: 1000 + cost,
            name: format!("n-{id}"),
            cost,
            ..CardData::default()
        }
    }

    fn tracker(hit: ArchetypeHit) -> Tracker {
        let db = MapCardsDb::from_cards(vec![card("A", 2), card("B", 7), card("C", 1)]);
        let mut t = Tracker::new(Box::new(db)).with_archetypes(Box::new(FakeDb(hit)));
        t.cs.my_player_id = 1;
        t.cs.heroes.insert(2, "HERO_OPP".into());
        t.cs.mana.insert(2, 3);
        t.cs.meta.game_type = Some("GT_RANKED".into());
        t.cs.meta.format_type = Some("FT_STANDARD".into());
        t
    }

    fn g(id: &str, prob: f64, core: bool, seen: bool) -> ArchetypeGuessCard {
        ArchetypeGuessCard {
            card_id: id.into(),
            prob,
            core,
            seen,
        }
    }

    #[test]
    fn only_unambiguous_active_shifting_enchantments_identify_the_pool() {
        let mut tracker = tracker(ArchetypeHit::default());
        let parent = 70;
        let buffs = tracker.cs.history.opp_hand_buffs.entry(parent).or_default();
        buffs.insert(1, "WON_026e2".into());
        assert!(tracker.hand_shifting_effect(parent).is_none());
        for (enchantment, source) in [
            ("OG_123e", "OG_123"),
            ("LOOT_104e", "LOOT_104"),
            ("UNG_929e", "UNG_929"),
            ("WON_026e", "WON_026"),
            ("WON_039e", "WON_039"),
            ("WON_077e", "WON_077"),
        ] {
            tracker.cs.history.opp_hand_buffs[&parent].insert(2, enchantment.into());
            assert_eq!(
                tracker
                    .hand_shifting_effect(parent)
                    .and_then(HandShift::source),
                Some(source)
            );
        }
        tracker.cs.history.opp_hand_buffs[&parent].insert(3, "OG_123e".into());
        assert!(matches!(
            tracker.hand_shifting_effect(parent),
            Some(HandShift::Conflicting)
        ));
        let mut slot = crate::tracker::session::OppHandRec {
            entity_id: parent,
            recovered_card_id: Some("OG_123".into()),
            ..Default::default()
        };
        assert_eq!(tracker.projected_opp_hand_card_id(&slot), None);
        slot.card_id = Some("KAR_035".into());
        assert_eq!(tracker.projected_opp_hand_card_id(&slot), Some("KAR_035"));
    }

    #[test]
    fn guess_carries_probability_without_playability() {
        let hit = ArchetypeHit {
            name: "快攻猎".into(),
            matched_count: 2,
            id: "face".into(),
            history_games: 6,
            core: vec![ArchetypeCoreCard {
                card_id: "A".into(),
                seen: false,
            }],
            guess: vec![
                g("A", 0.9, true, false),
                g("B", 0.5, false, false),
                // 卡库查不到的非核心牌（生成牌 id 之类）丢掉；查不到的核心牌照留
                g("GENERATED_X", 0.4, false, false),
                g("CORE_MISSING", 0.3, true, false),
                g("C", 0.8, true, true),
            ],
            ..ArchetypeHit::default()
        };
        let vm = tracker(hit).opp_vm();
        assert_eq!(vm.archetype.as_ref().and_then(|a| a.history_games), Some(6));
        let guess = vm.guess.expect("有推测");
        let ids: Vec<&str> = guess.iter().map(|c| c.card_id.as_str()).collect();
        assert_eq!(ids, vec!["A", "B", "CORE_MISSING", "C"]);
        let a = &guess[0];
        assert_eq!(a.prob, Some(0.9));
        assert_eq!(a.core, Some(true));
        let b = &guess[1];
        assert_eq!(b.core, None, "历史学到的非核心牌");
        let c = &guess[3];
        assert!(c.seen);
        assert_eq!(c.prob, None, "已见的牌不给概率");
    }

    #[test]
    fn archetype_name_only_in_standard_constructed_pvp() {
        let hit = ArchetypeHit {
            name: "快攻猎".into(),
            matched_count: 2,
            guess: vec![g("A", 0.9, true, false)],
            ..ArchetypeHit::default()
        };
        for (game_type, format_type) in [
            (Some("GT_RANKED"), Some("FT_WILD")),
            (Some("GT_ARENA"), Some("FT_STANDARD")),
            (Some("GT_TAVERNBRAWL"), Some("FT_STANDARD")),
            (Some("GT_CASUAL"), None),
            (None, Some("FT_STANDARD")),
        ] {
            let mut t = tracker(hit.clone());
            t.cs.meta.game_type = game_type.map(Into::into);
            t.cs.meta.format_type = format_type.map(Into::into);
            let vm = t.opp_vm();
            // 原型推测跟着原型名一起不出
            let shown = vm.archetype.is_some() || vm.guess.is_some();
            assert!(!shown, "{game_type:?} {format_type:?}");
        }
        for game_type in ["GT_RANKED", "GT_CASUAL", "GT_VS_FRIEND"] {
            let mut t = tracker(hit.clone());
            t.cs.meta.game_type = Some(game_type.into());
            let vm = t.opp_vm();
            assert_eq!(
                vm.archetype.map(|a| a.name).as_deref(),
                Some("快攻猎"),
                "{game_type}"
            );
        }
    }

    /// `OppVM.archetype` 透传宿主给的云端胜率表键，显示名本地化不影响它。
    #[test]
    fn archetype_vm_carries_cloud_key() {
        let hit = ArchetypeHit {
            name: "攻击德（树人德）".into(),
            matched_count: 3,
            cloud_key: Some("attack-druid".into()),
            ..ArchetypeHit::default()
        };
        let vm = tracker(hit).opp_vm();
        let arch = vm.archetype.expect("命中原型");
        assert_eq!(arch.name, "攻击德（树人德）");
        assert_eq!(arch.cloud_key.as_deref(), Some("attack-druid"));
        let json = serde_json::to_value(&arch).expect("序列化");
        assert_eq!(json["cloudKey"], serde_json::json!("attack-druid"));

        let vm = tracker(ArchetypeHit {
            name: "任务猎".into(),
            matched_count: 1,
            ..ArchetypeHit::default()
        })
        .opp_vm();
        let arch = vm.archetype.expect("命中原型");
        assert_eq!(arch.cloud_key, None, "云端没有对应");
        assert!(serde_json::to_value(&arch)
            .expect("序列化")
            .get("cloudKey")
            .is_none());
    }

    #[test]
    fn without_host_guess_falls_back_to_core_list() {
        let hit = ArchetypeHit {
            name: "快攻猎".into(),
            matched_count: 2,
            core: vec![
                ArchetypeCoreCard {
                    card_id: "A".into(),
                    seen: true,
                },
                ArchetypeCoreCard {
                    card_id: "B".into(),
                    seen: false,
                },
            ],
            ..ArchetypeHit::default()
        };
        let vm = tracker(hit).opp_vm();
        assert_eq!(vm.archetype.as_ref().and_then(|a| a.history_games), None);
        let guess = vm.guess.expect("核心牌列表");
        assert_eq!(guess.len(), 2);
        assert!(guess.iter().all(|c| c.prob.is_none()));
        assert!(guess[0].seen && !guess[1].seen);
    }
}

/// 对手未知生成牌的候选池全部下发，不再截到 16 张。
#[cfg(test)]
mod possible_pool_tests {
    use crate::cards_db::{BgMinionPool, CardData, CardPoolFormat, CardsDb, RelatedGroups};
    use crate::rules::gen_pool::GenPoolFilter;
    use crate::test_support::MapCardsDb;
    use crate::tracker::Tracker;
    use hm_contract::types::OppHandOrigin;

    const TOKENS: i64 = 30;

    /// 创建者 `CRE` 关联 30 种衍生物；其余查询转给 [`MapCardsDb`]。
    struct BigPoolDb(MapCardsDb);

    impl CardsDb for BigPoolDb {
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
            if card_id != "CRE" {
                return RelatedGroups::default();
            }
            RelatedGroups {
                parents: Vec::new(),
                tokens: self
                    .0
                    .cards
                    .values()
                    .filter(|c| c.id.starts_with("TOK_"))
                    .cloned()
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
        fn past_pool(&self, filter: &GenPoolFilter, klass: Option<&str>) -> Option<Vec<CardData>> {
            self.0.past_pool(filter, klass)
        }
        fn class_of(&self, card_id: &str) -> Option<String> {
            self.0.class_of(card_id)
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
        fn bg_minions_by_tier(&self) -> BgMinionPool {
            self.0.bg_minions_by_tier()
        }
    }

    fn card(id: &str, cost: i64) -> CardData {
        CardData {
            id: id.into(),
            name: format!("n-{id}"),
            cost,
            card_type: Some("MINION".into()),
            ..CardData::default()
        }
    }

    #[test]
    fn unknown_created_card_lists_every_candidate() {
        let mut cards = vec![card("CRE", 3)];
        cards.extend((0..TOKENS).map(|i| card(&format!("TOK_{i:02}"), i % 8)));
        let mut t = Tracker::new(Box::new(BigPoolDb(MapCardsDb::from_cards(cards))));
        t.cs.my_player_id = 1;
        t.cs.opp_hand.insert(
            70,
            crate::tracker::session::OppHandRec {
                entity_id: 70,
                turn: 5,
                origin: OppHandOrigin::Created,
                creator_card_id: Some("CRE".into()),
                attack_pool_pick: None,
                scion_runes: 0,
                creation_cost_delta: None,
                pending_discount_source: None,
                ..crate::tracker::session::OppHandRec::default()
            },
        );
        assert!(
            t.opp_vm().hand[0].possible_cards.is_none(),
            "缺规则时不猜池"
        );
        let rules = crate::rules::RuleSet::load(
            &std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data/rules"),
        );
        assert!(rules.rule_data_issues().is_empty());
        let t = t.with_rules(Box::new(rules));
        let vm = t.opp_vm();
        let pool = vm.hand[0].possible_cards.as_deref().expect("候选池");
        assert_eq!(pool.len(), 30, "超过 16 种也全部列出");
        assert!(
            pool.windows(2).all(|w| w[0].cost <= w[1].cost),
            "按费用排序"
        );
        assert_eq!(
            pool.iter().filter(|c| c.cost == 7).count(),
            3,
            "最贵的一档没有被截掉"
        );
    }
}

#[cfg(test)]
mod discover_cost_tests {
    use crate::log::power::PowerLogParser;
    use crate::rules::RuleSet;
    use crate::test_support::{
        scenario::{header, power},
        MapCardsDb,
    };
    use crate::tracker::Tracker;
    use std::path::Path;

    #[test]
    fn treasure_prices_require_the_same_creator_and_follow_the_hand_entity() {
        let rules = RuleSet::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/rules"));
        let mut tracker = Tracker::new(Box::new(MapCardsDb::default())).with_rules(Box::new(rules));
        let mut parser = PowerLogParser::new();
        tracker.feed_power_events(&header(&mut parser), false, true);
        power(
            &mut parser,
            &mut tracker,
            "@1 STEP=MAIN_READY\n@1 TURN=4\n@3 CURRENT_PLAYER=1
+90 WW_001t14\n:t=S\n:p=2\n:z=HAND
+91 WW_001t14\n:t=S\n:p=2\n:z=GRAVEYARD
>PLAY 90 0\n@90 z=PLAY\n>POWER 90 0
+101\n:p=2\n:z=HAND\n+102\n:p=2\n:z=HAND
.\n.\n@102 DISPLAYED_CREATOR=91\n@101 DISPLAYED_CREATOR=90",
            1,
        );
        let prices = |tracker: &Tracker, entity| {
            let card = tracker
                .opp_vm()
                .hand
                .into_iter()
                .find(|c| c.entity_id == entity)
                .unwrap();
            (
                card.discovered_printed_cost,
                card.generation_cost,
                card.visible_cost(),
            )
        };
        assert_eq!(prices(&tracker, 101), (Some(5), Some(0), Some(0)));
        assert_eq!(prices(&tracker, 102), (None, None, None));
        power(&mut parser, &mut tracker, "@101 COST=4", 1);
        assert_eq!(prices(&tracker, 101), (Some(5), Some(0), Some(4)));
    }
}

/// 客户端内重连的快照只列出部分关键词时，对手手牌标记与依赖关键词的候选池都拿不准、不出。
#[cfg(test)]
mod snapshot_keyword_tests {
    use crate::cards_db::CardData;
    use crate::events::PowerEvent as E;
    use crate::log::power::PowerLogParser as P;
    use crate::rules::gen_pool::GenPoolRelativeCost;
    use crate::test_support::scenario::{card, header, power, ready};
    use crate::test_support::MapCardsDb;
    use crate::tracker::Tracker;
    use hm_contract::types::{MatchSide, TrackedMechanic};

    /// 逐行与整批两种喂法。
    const BOTH: [usize; 2] = [1, usize::MAX];

    /// 客户端内重连重打的 CREATE_GAME（第 3 回合我方回合），后接全量实体快照。
    const RECREATE: &str = "CREATE_GAME
    GameEntity EntityID=1
        tag=CARDTYPE value=GAME
        tag=TURN value=3
        tag=STEP value=MAIN_ACTION
    Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]
        tag=CONTROLLER value=1
        tag=CARDTYPE value=PLAYER
        tag=CURRENT_PLAYER value=1
    Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]
        tag=CONTROLLER value=2
        tag=CARDTYPE value=PLAYER";

    /// 对手手里公开的 K1（嘲讽 + 圣盾）、对手场上的潜行随从 S1、我方场上的 F1。
    const LIVE: &str = "@1 STEP=MAIN_READY
@1 TURN=3
@2 CURRENT_PLAYER=1
+90 K1
:t=M
:p=2
:z=HAND
:TAUNT=1
:DIVINE_SHIELD=1
+60 S1
:t=M
:p=2
:z=PLAY
:COST=3
:STEALTH=1
+61 F1
:t=M
:p=1
:z=PLAY
:COST=2
@1 STEP=MAIN_ACTION";

    /// 快照重新定义三者：K1 只列嘲讽，S1 / F1 只列费用。
    const SNAPSHOT: &str = "+90 K1
:t=M
:p=2
:z=HAND
:TAUNT=1
+60 S1
:t=M
:p=2
:z=PLAY
:COST=3
+61 F1
:t=M
:p=1
:z=PLAY
:COST=2
@1 STEP=MAIN_ACTION";

    /// 快照之后补发的真值。
    const RESENT: &str = "@90 DIVINE_SHIELD=1
@60 STEALTH=1
@61 TAUNT=1";

    fn minion(id: &str, dbf_id: i64, cost: i64, mechanics: &[&str]) -> CardData {
        CardData {
            cost,
            mechanics: Some(mechanics.iter().map(|m| (*m).to_string()).collect()),
            ..card(id, dbf_id, "MINION")
        }
    }

    type Read = (
        Option<Vec<TrackedMechanic>>,
        Option<Vec<(i64, i64)>>,
        Option<Vec<(i64, i64)>>,
    );

    /// （对手手牌 90 的标记，指向敌方随从的法术费用来源，友方随从费用来源）
    fn read(t: &Tracker) -> Read {
        let rule = |json| -> GenPoolRelativeCost { serde_json::from_value(json).expect("规则") };
        let marks = t
            .opp_vm()
            .hand
            .into_iter()
            .find(|c| c.entity_id == 90)
            .and_then(|c| c.markers);
        let enemy = t.relative_pool_costs(
            &rule(serde_json::json!({ "source": "enemyMinions", "targeting": "spell" })),
            MatchSide::Me,
            None,
        );
        let friendly = t.relative_pool_costs(
            &rule(serde_json::json!({ "source": "friendlyMinions" })),
            MatchSide::Me,
            None,
        );
        (marks, enemy, friendly)
    }

    fn replay(chunk: usize) -> [Read; 3] {
        let mut t = ready(Tracker::new(Box::new(MapCardsDb::from_cards([
            minion("K1", 1, 2, &["TAUNT", "DIVINE_SHIELD"]),
            minion("S1", 2, 3, &["STEALTH"]),
            minion("F1", 3, 2, &[]),
        ]))));
        let mut p = P::new();
        t.feed_power_events(&header(&mut p), false, true);
        t.feed_power_events(
            &[E::LocalPlayer {
                player_id: 1,
                name: Some("Alice#111".into()),
            }],
            false,
            true,
        );
        power(&mut p, &mut t, LIVE, chunk);
        let live = read(&t);
        power(&mut p, &mut t, &format!("{RECREATE}\n{SNAPSHOT}"), chunk);
        let redefined = read(&t);
        power(&mut p, &mut t, RESENT, chunk);
        [live, redefined, read(&t)]
    }

    #[test]
    fn partly_listed_keywords_hide_markers_and_keyword_pools() {
        let [line, batch] = BOTH.map(replay);
        assert_eq!(line, batch, "逐行与整批一致");
        let [live, redefined, resent] = batch;
        assert_eq!(
            live,
            (
                Some(vec![TrackedMechanic::Taunt, TrackedMechanic::DivineShield]),
                Some(Vec::new()),
                Some(vec![(2, 0)]),
            ),
            "现场看到的完整定义照常：潜行的敌方随从不可选，友方随从计入"
        );
        assert_eq!(
            redefined,
            (None, None, None),
            "快照只列一部分：标记不出；潜行 / 休眠未知，两个池都不出"
        );
        assert_eq!(
            resent,
            (None, Some(Vec::new()), None),
            "补发的真值也只是一部分：标记仍不出；补发的潜行能确定敌方随从不可选，友方的休眠仍未知"
        );
    }

    #[test]
    fn r8_generic_enchant_parent_copy_links_dredge_and_opp_status_tags() {
        let mut db_cards = vec![
            CardData {
                id: "TEST_BASE".into(),
                dbf_id: 9001,
                name: "源卡".into(),
                cost: 3,
                card_type: Some("MINION".into()),
                ..CardData::default()
            },
            CardData {
                id: "TEST_BASEe2".into(),
                dbf_id: 9002,
                name: "附魔".into(),
                cost: 0,
                card_type: Some("ENCHANTMENT".into()),
                ..CardData::default()
            },
            CardData {
                id: "CS2_029".into(),
                dbf_id: 315,
                name: "火球术".into(),
                cost: 4,
                card_type: Some("SPELL".into()),
                ..CardData::default()
            },
            CardData {
                id: "CS2_tk1".into(),
                dbf_id: 1098,
                name: "绵羊".into(),
                cost: 1,
                card_type: Some("MINION".into()),
                ..CardData::default()
            },
        ];
        db_cards.push(minion("STOLEN_1", 9003, 2, &[]));
        let mut t = ready(Tracker::new(Box::new(MapCardsDb::from_cards(db_cards))));
        t.cs.my_player_id = 1;
        t.cs.game.in_game = true;
        t.cs.game.turn = 4;

        // 1) 通用 ENCHANTMENT 父卡剥离（TEST_BASEe2 -> TEST_BASE）
        assert_eq!(
            t.display_creator(Some("TEST_BASEe2")).as_deref(),
            Some("TEST_BASE")
        );

        // 2) 双向复制链接与 sequence_info / dredged
        for entity_id in [50, 51] {
            t.cs.opp_hand.insert(
                entity_id,
                crate::tracker::session::OppHandRec {
                    entity_id,
                    turn: 4,
                    origin: hm_contract::types::OppHandOrigin::Created,
                    dredged: entity_id == 50,
                    ..Default::default()
                },
            );
        }
        t.link_opp_hand_copies(50, 51);
        let vm_before = t.opp_vm();
        let c50 = vm_before.hand.iter().find(|h| h.entity_id == 50).unwrap();
        let c51 = vm_before.hand.iter().find(|h| h.entity_id == 51).unwrap();
        assert_eq!(c50.dredged, Some(true));
        assert_eq!(c50.sequence_info.as_deref(), Some("=1"));
        assert_eq!(c51.sequence_info.as_deref(), Some("=1"));

        // 揭示 50 后，双向传播至 51
        t.on_power(&E::Reveal {
            deck_observation: Default::default(),
            entity_id: 50,
            card_id: "CS2_029".into(),
            controller: 2,
            zone: "HAND".into(),
            premium: 0,
            identity_changed: None,
            creator_dbf_id: None,
            creator_card_id: None,
        });
        let vm_after = t.opp_vm();
        let c51_after = vm_after.hand.iter().find(|h| h.entity_id == 51).unwrap();
        assert_eq!(c51_after.card_id.as_deref(), Some("CS2_029"));

        // 3) 对手已使用区行内状态标签（变形 / 被偷）
        t.cs.opp_transformed
            .insert(("CS2_029".into(), "CS2_tk1".into()), 1);
        t.cs.opp_stolen.insert("STOLEN_1".into(), 1);
        let vm_tags = t.opp_vm();
        assert!(vm_tags.played.iter().any(|p| {
            p.card_id == "CS2_029"
                && p.tag == Some(hm_contract::deck_panel::MyOtherTag::Transformed)
                && p.into_card_id.as_deref() == Some("CS2_tk1")
                && p.into_name.as_deref() == Some("绵羊")
        }));
        assert!(vm_tags.played.iter().any(|p| {
            p.card_id == "STOLEN_1" && p.tag == Some(hm_contract::deck_panel::MyOtherTag::Stolen)
        }));
    }
}
