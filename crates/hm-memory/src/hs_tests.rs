use super::*;
use crate::mono::fixture::{FieldSpec, Heap, OFF};

/// 造一份含指定类的 class_cache，并跑真正的 load_classes（连扫表路径一起测）。
struct Game {
    heap: Heap,
    klasses: Vec<u64>,
}

impl Game {
    fn new() -> Self {
        Game {
            heap: Heap::new(),
            klasses: Vec::new(),
        }
    }

    /// 注册一个带 s_instance 静态字段的单例类，返回 (实例地址, vtable)。
    fn singleton_class(&mut self, name: &'static str, mut fields: Vec<FieldSpec>) -> (u64, u64) {
        fields.insert(
            0,
            FieldSpec {
                name: "s_instance",
                offset: 0x0,
                is_static: true,
            },
        );
        let (klass, vtable, static_data) = self.heap.class(name, &fields);
        let inst = self.heap.object(vtable, 0x200);
        self.heap.mem.put_u64(static_data, inst);
        self.klasses.push(klass);
        (inst, vtable)
    }

    fn plain_class(&mut self, name: &'static str, fields: Vec<FieldSpec>) -> (u64, u64) {
        let (klass, vtable, _) = self.heap.class(name, &fields);
        (klass, vtable)
    }

    fn classes(&mut self) -> Classes {
        let table = self.heap.alloc(0x40 + self.klasses.len() * 8);
        for (i, k) in self.klasses.iter().enumerate() {
            self.heap.mem.put_u64(table + (i as u64) * 8, *k);
        }
        let image = self.heap.alloc(0x600);
        self.heap.mem.put_i32(
            image + (OFF.image_class_cache + OFF.hash_table_size) as u64,
            self.klasses.len() as i32,
        );
        self.heap.mem.put_u64(
            image + (OFF.image_class_cache + OFF.hash_table_table) as u64,
            table,
        );
        mono::load_classes(&self.heap.mem, image, &OFF)
    }
}

#[test]
fn card_id_shape_matches_v1() {
    assert!(looks_like_card_id("CS2_029"));
    assert!(looks_like_card_id("BG20_100"));
    assert!(!looks_like_card_id("!!"));
    assert!(!looks_like_card_id("12_ABC"));
    assert!(!looks_like_card_id("ab"));
    assert!(!looks_like_card_id(&"A".repeat(81)));
    assert!(!looks_like_card_id("CS2-029"));
    assert!(is_hero_power_id("HERO_01bp"));
    assert!(!is_hero_power_id("HERO_01"));
}

#[test]
fn reads_scene_from_scene_mgr() {
    let mut g = Game::new();
    let (inst, _) = g.singleton_class(
        "SceneMgr",
        vec![FieldSpec {
            name: "m_mode",
            offset: 0x20,
            is_static: false,
        }],
    );
    g.heap.mem.put_i32(inst + 0x20, SCENE_DRAFT);
    let classes = g.classes();
    let r = Reader::new(&g.heap.mem, &classes, OFF);
    assert_eq!(r.read_scene(), Some(SCENE_DRAFT));
    assert!(r
        .scene_note()
        .expect("note")
        .starts_with("SceneMgr fields="));
}

#[test]
fn reads_rank_and_bg_rating_from_net_cache() {
    let mut g = Game::new();
    let (nc_inst, _) = g.singleton_class(
        "NetCache",
        vec![FieldSpec {
            name: "m_netCache",
            offset: 0x20,
            is_static: false,
        }],
    );
    // 段位对象：NetCacheMedalInfo{Standard,Wild} → MedalFormat{LeagueId,StarLevel,LegendRank}
    let (_, fmt_vt) = g.plain_class(
        "MedalFormat",
        vec![
            FieldSpec {
                name: "LeagueId",
                offset: 0x10,
                is_static: false,
            },
            FieldSpec {
                name: "StarLevel",
                offset: 0x14,
                is_static: false,
            },
            FieldSpec {
                name: "LegendRank",
                offset: 0x18,
                is_static: false,
            },
        ],
    );
    let std_fmt = g.heap.object(fmt_vt, 0x40);
    g.heap.mem.put_i32(std_fmt + 0x10, 5);
    g.heap.mem.put_i32(std_fmt + 0x14, 2);
    g.heap.mem.put_i32(std_fmt + 0x18, 0);
    let wild_fmt = g.heap.object(fmt_vt, 0x40);
    g.heap.mem.put_i32(wild_fmt + 0x10, 0);
    g.heap.mem.put_i32(wild_fmt + 0x14, 0);
    g.heap.mem.put_i32(wild_fmt + 0x18, 120);
    let (_, medal_vt) = g.plain_class(
        "NetCacheMedalInfo",
        vec![
            FieldSpec {
                name: "Standard",
                offset: 0x10,
                is_static: false,
            },
            FieldSpec {
                name: "Wild",
                offset: 0x18,
                is_static: false,
            },
        ],
    );
    let medal = g.heap.object(medal_vt, 0x40);
    g.heap.mem.put_u64(medal + 0x10, std_fmt);
    g.heap.mem.put_u64(medal + 0x18, wild_fmt);

    let (_, bacon_vt) = g.plain_class(
        "NetCacheBaconRatingInfo",
        vec![
            FieldSpec {
                name: "Rating",
                offset: 0x10,
                is_static: false,
            },
            // Duo 分是独立字段
            FieldSpec {
                name: "DuosRating",
                offset: 0x14,
                is_static: false,
            },
        ],
    );
    let bacon = g.heap.object(bacon_vt, 0x40);
    g.heap.mem.put_i32(bacon + 0x10, 4500);
    g.heap.mem.put_i32(bacon + 0x14, 3900);

    // 字典：entries 数组，stride 0x18，value @ +0x10
    let entries = g.heap.alloc(0x40 + 2 * 0x18);
    g.heap.mem.put_i32(entries + PTR_SIZE * 3, 2);
    let data = entries + PTR_SIZE * 4;
    g.heap.mem.put_i32(data, 1);
    g.heap.mem.put_u64(data + 0x10, medal);
    g.heap.mem.put_i32(data + 0x18, 1);
    g.heap.mem.put_u64(data + 0x18 + 0x10, bacon);
    let (_, map_vt) = g.plain_class(
        "Dictionary`2",
        vec![FieldSpec {
            name: "_entries",
            offset: 0x18,
            is_static: false,
        }],
    );
    let map = g.heap.object(map_vt, 0x40);
    g.heap.mem.put_u64(map + 0x18, entries);
    g.heap.mem.put_u64(nc_inst + 0x20, map);

    let classes = g.classes();
    let r = Reader::new(&g.heap.mem, &classes, OFF);
    let full = r.read_net_cache_full();
    let rank = full.rank.as_ref().expect("rank");
    assert_eq!(rank.standard.league, Some(5));
    assert_eq!(rank.standard.stars, Some(2));
    assert_eq!(rank.wild.legend, Some(120));
    assert_eq!(full.bg_rating, Some(4500));
    assert_eq!(full.bg_duos_rating, Some(3900), "Duo 分另读 DuosRating");
}

/// 造一个带 m_cardId 的卡对象。
fn card_object(g: &mut Game, vt: u64, card_id: &str) -> u64 {
    let obj = g.heap.object(vt, 0x40);
    let s = g.heap.mono_string(card_id);
    g.heap.mem.put_u64(obj + 0x10, s);
    obj
}

#[test]
fn reads_arena_choices_packages_and_decks() {
    let mut g = Game::new();
    let (_, choice_vt) = g.plain_class(
        "DraftChoice",
        vec![
            FieldSpec {
                name: "m_cardId",
                offset: 0x10,
                is_static: false,
            },
            FieldSpec {
                name: "m_packageCardIds",
                offset: 0x18,
                is_static: false,
            },
        ],
    );
    let c1 = card_object(&mut g, choice_vt, "CS2_029");
    let c2 = card_object(&mut g, choice_vt, "EX1_116");
    let c3 = card_object(&mut g, choice_vt, "NEW1_019");
    // 第一张带礼包子卡（MonoString 列表）
    let pkg_id = g.heap.mono_string("CS2_024");
    let pkg_list = g.heap.list(&[pkg_id]);
    g.heap.mem.put_u64(c1 + 0x18, pkg_list);
    let choices_list = g.heap.list(&[c1, c2, c3]);

    let (display_inst, _) = g.singleton_class(
        "DraftDisplay",
        vec![FieldSpec {
            name: "m_choices",
            offset: 0x20,
            is_static: false,
        }],
    );
    g.heap.mem.put_u64(display_inst + 0x20, choices_list);

    // DraftManager：旗标 + m_draftDeck.m_slots
    let (_, slot_vt) = g.plain_class(
        "DeckSlot",
        vec![
            FieldSpec {
                name: "m_cardId",
                offset: 0x10,
                is_static: false,
            },
            FieldSpec {
                name: "m_count",
                offset: 0x18,
                is_static: false,
            },
        ],
    );
    let s1 = card_object(&mut g, slot_vt, "CS2_029");
    g.heap.mem.put_i32(s1 + 0x18, 2);
    let s2 = card_object(&mut g, slot_vt, "EX1_116");
    g.heap.mem.put_i32(s2 + 0x18, 1);
    let slots_list = g.heap.list(&[s1, s2]);
    let (_, deck_vt) = g.plain_class(
        "DraftDeck",
        vec![FieldSpec {
            name: "m_slots",
            offset: 0x10,
            is_static: false,
        }],
    );
    let deck = g.heap.object(deck_vt, 0x40);
    g.heap.mem.put_u64(deck + 0x10, slots_list);
    let (mgr_inst, _) = g.singleton_class(
        "DraftManager",
        vec![
            FieldSpec {
                name: "m_undergroundActive",
                offset: 0x20,
                is_static: false,
            },
            FieldSpec {
                name: "m_draftDeck",
                offset: 0x28,
                is_static: false,
            },
        ],
    );
    g.heap.mem.put_i32(mgr_inst + 0x20, 1);
    g.heap.mem.put_u64(mgr_inst + 0x28, deck);

    let classes = g.classes();
    let r = Reader::new(&g.heap.mem, &classes, OFF);
    let choices = r.read_arena_choices();
    assert!(choices.is_hit(), "miss={:?}", choices.miss);
    assert_eq!(
        choices.choices.as_deref(),
        Some(&["CS2_029".to_string(), "EX1_116".into(), "NEW1_019".into()][..])
    );
    assert_eq!(
        choices.packages.as_ref().expect("packages"),
        &vec![vec!["CS2_024".to_string()], vec![], vec![]]
    );

    let decks = r.read_draft_decks();
    assert_eq!(decks.underground_active, Some(true));
    let draft = &decks.draft.as_ref().expect("draft slots").slots;
    assert_eq!(draft.len(), 2);
    assert_eq!(draft[0].card_id, "CS2_029");
    assert_eq!(draft[0].count, 2);
    // 未读到的 deck 保持 None，宿主才不会用空集覆盖 ArenaStore
    assert!(decks.underground_draft.is_none());

    let arena = build_arena_draft(&choices, &decks).expect("arenaDraft");
    assert_eq!(arena.underground_active, Some(true));
    assert!(arena.packages.is_some());
    let decks_json = arena.decks.as_ref().expect("decks");
    assert!(decks_json.draft.is_some());
    assert!(decks_json.underground_redraft.is_none());
}

/// 空牌集仍是成功读取：选秀一开始 `DraftManager.m_draftDeck` 就在，`m_slots` 还是空表时牌集这一路也算
/// 「读到了」（`Some(vec![])`、`is_hit()` 为真）——`arenaMiss` 因此不能以「牌集也读不到」为前提。
#[test]
fn empty_draft_deck_still_counts_as_read() {
    let mut g = Game::new();
    let (_, deck_vt) = g.plain_class(
        "DraftDeck",
        vec![FieldSpec {
            name: "m_slots",
            offset: 0x10,
            is_static: false,
        }],
    );
    let deck = g.heap.object(deck_vt, 0x40);
    let empty = g.heap.list(&[]);
    g.heap.mem.put_u64(deck + 0x10, empty);
    let (mgr_inst, _) = g.singleton_class(
        "DraftManager",
        vec![FieldSpec {
            name: "m_draftDeck",
            offset: 0x28,
            is_static: false,
        }],
    );
    g.heap.mem.put_u64(mgr_inst + 0x28, deck);
    let classes = g.classes();
    let r = Reader::new(&g.heap.mem, &classes, OFF);
    let decks = r.read_draft_decks();
    assert_eq!(decks.draft.as_ref().map(|deck| deck.slots.len()), Some(0));
    assert!(decks.is_hit(), "空牌集也算读到");
    // DraftDisplay 没加载：候选读不到
    let choices = r.read_arena_choices();
    assert!(!choices.is_hit());
    assert!(
        choices
            .miss
            .as_deref()
            .is_some_and(|m| m.contains("DraftDisplay:absent")),
        "{:?}",
        choices.miss
    );
}

#[test]
fn arena_miss_reports_absent_classes() {
    let mut g = Game::new();
    g.singleton_class(
        "SceneMgr",
        vec![FieldSpec {
            name: "m_mode",
            offset: 0x20,
            is_static: false,
        }],
    );
    let classes = g.classes();
    let r = Reader::new(&g.heap.mem, &classes, OFF);
    let choices = r.read_arena_choices();
    assert!(!choices.is_hit());
    assert_eq!(
        choices.miss.as_deref(),
        Some("DraftDisplay:absent|DraftManager:absent|ArenaDraftManager:absent")
    );
    let decks = r.read_draft_decks();
    assert_eq!(
        decks.miss.as_deref(),
        Some("DraftManager:absent|ArenaDraftManager:absent")
    );
    assert!(build_arena_draft(&choices, &decks).is_none());
}

#[test]
fn arena_hero_powers_require_three_powers_in_a_named_choices_field() {
    let mut g = Game::new();
    let (_, choice_vt) = g.plain_class(
        "DraftChoice",
        vec![FieldSpec {
            name: "m_cardId",
            offset: 0x10,
            is_static: false,
        }],
    );
    let ids = ["HERO_01bp", "HERO_05bp", "HERO_08bp"];
    let a = card_object(&mut g, choice_vt, ids[0]);
    let b = card_object(&mut g, choice_vt, ids[1]);
    let c = card_object(&mut g, choice_vt, ids[2]);
    let spell = card_object(&mut g, choice_vt, "CS2_029");
    let powers = g.heap.list(&[a, b, c]);
    let mixed = g.heap.list(&[a, b, spell]);
    let (display, _) = g.singleton_class(
        "DraftDisplay",
        vec![
            FieldSpec {
                name: "m_choices",
                offset: 0x20,
                is_static: false,
            },
            FieldSpec {
                name: "m_unrelated",
                offset: 0x28,
                is_static: false,
            },
        ],
    );
    g.heap.mem.put_u64(display + 0x20, powers);
    {
        let classes = g.classes();
        let reader = Reader::new(&g.heap.mem, &classes, OFF);
        assert_eq!(
            reader.read_arena_choices().choices,
            Some(ids.map(str::to_owned).to_vec())
        );
    }
    g.heap.mem.put_u64(display + 0x20, mixed);
    g.heap.mem.put_u64(display + 0x28, powers);
    let classes = g.classes();
    let reader = Reader::new(&g.heap.mem, &classes, OFF);
    assert!(reader.read_arena_choices().choices.is_none());
}

#[test]
fn arena_hero_power_skins_and_draft_deck_hero_power_card_id_are_recognized() {
    for hp in [
        "HERO_01bp",
        "HERO_01aabp2",
        "HERO_01bkhp_gold",
        "HERO_02ajbp_Copy",
        "HERO_08cshp_bigglesworth",
        "HERO_08cshp_necro",
        "HERO_11behp_necro",
        "HERO_09ce_metahp2",
        "CS2_034",
        "CS2_034_H2",
        "CS2_017_HS1",
        "CS2_102_H1_AT_132",
        "CS1h_001_H1",
        "DS1h_292_H3_AT_132",
    ] {
        assert!(
            is_hero_power_id(hp),
            "{hp} should be recognized as hero power"
        );
    }
    for non_hp in [
        "HERO_01",
        "HERO_08a",
        "HERO_10bpe",
        "HERO_11bpt",
        "HERO_07amhpe",
        "HERO_07amhpt",
        "HERO_08bpt_gold",
        "HERO_08bp_a_b",
        "CS2_029",
        "CS2_017o",
        "CS2_101t",
    ] {
        assert!(
            !is_hero_power_id(non_hp),
            "{non_hp} must NOT be recognized as hero power"
        );
    }

    // 1. 混合皮肤三选一（异画 _necro / _gold + 经典皮肤 _H2）在命名 m_choices 字段可读出；
    //    在非命名候选字段（allow_hero_powers = false）或混入普通卡时一律拦截！
    let mut g = Game::new();
    let (_, choice_vt) = g.plain_class(
        "DraftChoice",
        vec![FieldSpec {
            name: "m_cardId",
            offset: 0x10,
            is_static: false,
        }],
    );
    let skin_ids = ["HERO_08cshp_necro", "HERO_01bkhp_gold", "CS2_034_H2"];
    let a = card_object(&mut g, choice_vt, skin_ids[0]);
    let b = card_object(&mut g, choice_vt, skin_ids[1]);
    let c = card_object(&mut g, choice_vt, skin_ids[2]);
    let spell = card_object(&mut g, choice_vt, "CS2_029");
    let skin_powers = g.heap.list(&[a, b, c]);
    let mixed_skin = g.heap.list(&[a, b, spell]);

    let (display, _) = g.singleton_class(
        "DraftDisplay",
        vec![
            FieldSpec {
                name: "m_choices",
                offset: 0x20,
                is_static: false,
            },
            FieldSpec {
                name: "m_unrelated",
                offset: 0x28,
                is_static: false,
            },
        ],
    );
    g.heap.mem.put_u64(display + 0x20, skin_powers);
    {
        let classes = g.classes();
        let reader = Reader::new(&g.heap.mem, &classes, OFF);
        assert_eq!(
            reader.read_arena_choices().choices,
            Some(skin_ids.map(str::to_owned).to_vec()),
            "mixed skin hero power 3-offer must be read cleanly"
        );
    }
    // allow_hero_powers = false（非命名字段 m_unrelated）与混杂普通卡均拦截
    g.heap.mem.put_u64(display + 0x20, mixed_skin);
    g.heap.mem.put_u64(display + 0x28, skin_powers);
    {
        let classes = g.classes();
        let reader = Reader::new(&g.heap.mem, &classes, OFF);
        assert!(
            reader.read_arena_choices().choices.is_none(),
            "mixed card+skin-HP offer and unnamed allow_hero_powers=false field must reject skin hero powers"
        );
    }

    // 2. DraftDeck.HeroPowerCardID 保留异画与经典皮肤英雄技能（且 m_slots 中的皮肤技能被过滤掉，不混入卡表）
    let mut g2 = Game::new();
    let (_, slot_vt) = g2.plain_class(
        "DeckSlot",
        vec![
            FieldSpec {
                name: "m_cardId",
                offset: 0x10,
                is_static: false,
            },
            FieldSpec {
                name: "m_count",
                offset: 0x18,
                is_static: false,
            },
        ],
    );
    let make_slot = |g: &mut Game, cid: &str, n: i32| {
        let obj = card_object(g, slot_vt, cid);
        g.heap.mem.put_i32(obj + 0x18, n);
        obj
    };
    let s_card = make_slot(&mut g2, "CS2_029", 1);
    let s_hp_skin = make_slot(&mut g2, "HERO_08cshp_necro", 1);
    let slots = g2.heap.list(&[s_card, s_hp_skin]);
    let (_, deck_vt) = g2.plain_class(
        "DraftDeck",
        vec![
            FieldSpec {
                name: "m_slots",
                offset: 0x10,
                is_static: false,
            },
            FieldSpec {
                name: "HeroPowerCardID",
                offset: 0x18,
                is_static: false,
            },
        ],
    );
    let deck = g2.heap.object(deck_vt, 0x40);
    g2.heap.mem.put_u64(deck + 0x10, slots);
    let hp_str = g2.heap.mono_string("HERO_08cshp_necro");
    g2.heap.mem.put_u64(deck + 0x18, hp_str);
    let (mgr, _) = g2.singleton_class(
        "DraftManager",
        vec![FieldSpec {
            name: "m_draftDeck",
            offset: 0x28,
            is_static: false,
        }],
    );
    g2.heap.mem.put_u64(mgr + 0x28, deck);
    let classes = g2.classes();
    let reader = Reader::new(&g2.heap.mem, &classes, OFF);
    let decks = reader.read_draft_decks();
    let draft = decks.draft.expect("draft deck");
    assert_eq!(
        draft.hero_power_card_id.as_deref(),
        Some("HERO_08cshp_necro"),
        "DraftDeck.HeroPowerCardID must retain skin hero power IDs"
    );
    assert_eq!(
        draft.slots.len(),
        1,
        "skin hero power inside m_slots must be filtered out of card slots"
    );
    assert_eq!(draft.slots[0].card_id, "CS2_029");
}

#[test]
fn reads_hover_shop_and_races() {
    let mut g = Game::new();
    let (_, card_vt) = g.plain_class(
        "Card",
        vec![FieldSpec {
            name: "m_cardId",
            offset: 0x10,
            is_static: false,
        }],
    );
    let hovered = card_object(&mut g, card_vt, "CS2_029");
    let (input_inst, _) = g.singleton_class(
        "InputManager",
        vec![FieldSpec {
            name: "m_mousedOverCard",
            offset: 0x20,
            is_static: false,
        }],
    );
    g.heap.mem.put_u64(input_inst + 0x20, hovered);

    let m1 = card_object(&mut g, card_vt, "BGS_123");
    let m2 = card_object(&mut g, card_vt, "BG20_100");
    let shop_list = g.heap.list(&[m1, m2]);
    let (bacon_inst, _) = g.singleton_class(
        "BaconBoard",
        vec![FieldSpec {
            name: "m_minions",
            offset: 0x20,
            is_static: false,
        }],
    );
    g.heap.mem.put_u64(bacon_inst + 0x20, shop_list);

    let races = g.heap.int_list(&[20, 14, 15]);
    let (gs_inst, _) = g.singleton_class(
        "GameState",
        vec![FieldSpec {
            name: "m_availableRaces",
            offset: 0x20,
            is_static: false,
        }],
    );
    g.heap.mem.put_u64(gs_inst + 0x20, races);

    let classes = g.classes();
    let r = Reader::new(&g.heap.mem, &classes, OFF);
    assert_eq!(r.read_hover_full().card.as_deref(), Some("CS2_029"));
    assert_eq!(
        r.read_shop().as_deref(),
        Some(&["BGS_123".to_string(), "BG20_100".into()][..])
    );
    assert_eq!(r.read_available_races(), Some(vec![20, 14, 15]));
}

/// `card_id_from_object` 把每个非静态字段都当指针读；字段值为 -1（`u64::MAX`）时
/// `read_mono_string` 里的裸 `obj + 0x10` 在 dev / test 档溢出 panic（`cargo tauri dev` 下内存线程
/// 反复重启、`loopHealth` 飙升）。商店列表的 `_items` 为 -1 时 `list_contents` 同理。
/// 修后跳过垃圾字段、照常从下一个字段读出卡 id；垃圾列表读不出即 `None`。
#[test]
fn garbage_field_values_do_not_panic_the_reader() {
    let mut g = Game::new();
    let (_, card_vt) = g.plain_class(
        "Card",
        vec![
            FieldSpec {
                name: "m_cardId",
                offset: 0x10,
                is_static: false,
            },
            FieldSpec {
                name: "m_other",
                offset: 0x18,
                is_static: false,
            },
        ],
    );
    let hovered = g.heap.object(card_vt, 0x40);
    g.heap.mem.put_u64(hovered + 0x10, u64::MAX);
    let good = g.heap.mono_string("CS2_029");
    g.heap.mem.put_u64(hovered + 0x18, good);
    let (input_inst, _) = g.singleton_class(
        "InputManager",
        vec![FieldSpec {
            name: "m_mousedOverCard",
            offset: 0x20,
            is_static: false,
        }],
    );
    g.heap.mem.put_u64(input_inst + 0x20, hovered);

    // 商店：List 对象无 vtable（走硬编码布局回退），`_items` 指向地址空间顶端
    let shop_list = g.heap.alloc(0x40);
    g.heap.mem.put_u64(shop_list + 0x10, u64::MAX - 8);
    g.heap.mem.put_i32(shop_list + 0x18, 3);
    let (bacon_inst, _) = g.singleton_class(
        "BaconBoard",
        vec![FieldSpec {
            name: "m_minions",
            offset: 0x20,
            is_static: false,
        }],
    );
    g.heap.mem.put_u64(bacon_inst + 0x20, shop_list);

    let classes = g.classes();
    let r = Reader::new(&g.heap.mem, &classes, OFF);
    assert_eq!(r.read_hover_full().card.as_deref(), Some("CS2_029"));
    assert_eq!(r.read_shop(), None);
}

#[test]
fn probe_budget_is_shared_across_readers_of_one_capture() {
    // 选秀重扫会换一份类表、从而换一个 Reader；预算必须跟着走，
    // 否则更换 Reader 会重置预算，使单次采样的读取次数突破共同上限。
    let mut g = Game::new();
    let (_, vt) = g.plain_class(
        "Chain",
        vec![FieldSpec {
            name: "m_next",
            offset: 0x10,
            is_static: false,
        }],
    );
    let a = g.heap.object(vt, 0x40);
    let b = g.heap.object(vt, 0x40);
    g.heap.mem.put_u64(a + 0x10, b);
    let classes = g.classes();
    let first = Reader::new(&g.heap.mem, &classes, OFF);
    assert_eq!(first.card_id_from_object(a, 0, &mut HashSet::new()), None);
    let spent = PROBE_BUDGET_PER_CAPTURE - first.probe_budget.get();
    assert!(spent > 0, "第一遍应消耗预算");
    let second = Reader::with_budget(&g.heap.mem, &classes, OFF, first.budget());
    assert_eq!(second.probe_budget.get(), PROBE_BUDGET_PER_CAPTURE - spent);
    assert_eq!(second.card_id_from_object(a, 0, &mut HashSet::new()), None);
    assert!(
        first.probe_budget.get() < PROBE_BUDGET_PER_CAPTURE - spent,
        "两个 Reader 共用同一份预算"
    );
}

#[test]
fn card_id_probe_budget_is_bounded() {
    let mut g = Game::new();
    // 自引用对象图：没有 visited + 预算就会无限递归
    let (_, vt) = g.plain_class(
        "Looper",
        vec![FieldSpec {
            name: "m_self",
            offset: 0x10,
            is_static: false,
        }],
    );
    let obj = g.heap.object(vt, 0x40);
    g.heap.mem.put_u64(obj + 0x10, obj);
    let classes = g.classes();
    let r = Reader::new(&g.heap.mem, &classes, OFF);
    assert_eq!(r.card_id_from_object(obj, 0, &mut HashSet::new()), None);
    r.reset_probe_budget();
    assert_eq!(r.probe_budget.get(), PROBE_BUDGET_PER_CAPTURE);
}

fn field(name: &'static str, offset: i64) -> FieldSpec {
    FieldSpec {
        name,
        offset,
        is_static: false,
    }
}

/// 造一个 `object[]`（MonoArray：长度 @ +0x18，元素 @ +0x20 起）。
fn object_array(g: &mut Game, items: &[u64]) -> u64 {
    let arr = g.heap.alloc(0x40 + items.len() * 8);
    g.heap.mem.put_i32(arr + PTR_SIZE * 3, items.len() as i32);
    for (i, it) in items.iter().enumerate() {
        g.heap
            .mem
            .put_u64(arr + PTR_SIZE * 4 + i as u64 * PTR_SIZE, *it);
    }
    arr
}

/// NetCache 单例 + `m_netCache` 指向一个 `Map`2{valueSlots}`，值数组给定。
fn net_cache_with_value_slots(g: &mut Game, values: &[u64]) {
    let (nc_inst, _) = g.singleton_class("NetCache", vec![field("m_netCache", 0x20)]);
    let slots = object_array(g, values);
    let (_, map_vt) = g.plain_class("Map`2", vec![field("valueSlots", 0x28)]);
    let map = g.heap.object(map_vt, 0x40);
    g.heap.mem.put_u64(map + 0x28, slots);
    g.heap.mem.put_u64(nc_inst + 0x20, map);
}

/// 当前客户端的 ServiceManager → NetCache → Map，以及 MedalData 的标准/狂野键值配对。
/// 旧版 singleton + Standard/Wild 形状由 reads_rank_and_bg_rating_from_net_cache 保留覆盖。
#[test]
fn reads_rank_and_ratings_from_map_value_slots_with_backing_fields() {
    let mut g = Game::new();
    let (_, fmt_vt) = g.plain_class(
        "MedalInfoData",
        vec![
            field("<LeagueId>k__BackingField", 0x10),
            field("<StarLevel>k__BackingField", 0x14),
            field("_LegendRank", 0x18),
        ],
    );
    let std_fmt = g.heap.object(fmt_vt, 0x40);
    g.heap.mem.put_i32(std_fmt + 0x10, 5);
    g.heap.mem.put_i32(std_fmt + 0x14, 32);
    let wild_fmt = g.heap.object(fmt_vt, 0x40);
    g.heap.mem.put_i32(wild_fmt + 0x10, 5);
    g.heap.mem.put_i32(wild_fmt + 0x14, 51);
    g.heap.mem.put_i32(wild_fmt + 0x18, 120);
    let (_, medal_vt) = g.plain_class("NetCacheMedalInfo", vec![field("MedalData", 0x10)]);
    let medal = g.heap.object(medal_vt, 0x40);
    let (_, formats_vt) = g.plain_class(
        "Map`2",
        vec![field("keySlots", 0x20), field("valueSlots", 0x28)],
    );
    let formats = g.heap.object(formats_vt, 0x40);
    // 顺序刻意与标准/狂野输出相反；未知模式和删除后空槽不得覆盖结果。
    let keys = g.heap.alloc(0x40);
    g.heap.mem.put_i32(keys + 0x18, 4);
    for (i, key) in [1, 2, 4, 0].iter().enumerate() {
        g.heap.mem.put_i32(keys + 0x20 + i as u64 * 4, *key);
    }
    let values = object_array(&mut g, &[wild_fmt, std_fmt, wild_fmt, 0]);
    g.heap.mem.put_u64(formats + 0x20, keys);
    g.heap.mem.put_u64(formats + 0x28, values);
    g.heap.mem.put_u64(medal + 0x10, formats);
    let (_, bacon_vt) = g.plain_class(
        "NetCacheBaconRatingInfo",
        vec![
            field("<Rating>k__BackingField", 0x10),
            field("<DuosRating>k__BackingField", 0x14),
        ],
    );
    let bacon = g.heap.object(bacon_vt, 0x40);
    g.heap.mem.put_i32(bacon + 0x10, 6400);
    g.heap.mem.put_i32(bacon + 0x14, 5100);
    let (nc_class, nc_vt) = g.plain_class("NetCache", vec![field("m_netCache", 0x20)]);
    g.klasses.push(nc_class);
    let nc = g.heap.object(nc_vt, 0x40);
    let slots = object_array(&mut g, &[medal, 0, bacon]);
    let (_, map_vt) = g.plain_class("Map`2", vec![field("valueSlots", 0x28)]);
    let map = g.heap.object(map_vt, 0x40);
    g.heap.mem.put_u64(map + 0x28, slots);
    g.heap.mem.put_u64(nc + 0x20, map);

    let (_, info_vt) = g.plain_class(
        "ServiceInfo",
        vec![
            field("<Service>k__BackingField", 0x10),
            field("<State>k__BackingField", 0x18),
        ],
    );
    let info = g.heap.object(info_vt, 0x40);
    g.heap.mem.put_u64(info + 0x10, nc);
    g.heap.mem.put_i32(info + 0x18, 4);
    let entries = g.heap.alloc(0x20 + 2 * 0x18);
    g.heap.mem.put_i32(entries + 0x18, 2);
    g.heap.mem.put_i32(entries + 0x20, -1);
    g.heap.mem.put_u64(entries + 0x30, info); // 已删除槽仍有旧指针，也必须跳过。
    g.heap.mem.put_i32(entries + 0x38, 1);
    g.heap.mem.put_u64(entries + 0x48, info);
    let (_, dict_vt) = g.plain_class(
        "Dictionary`2",
        vec![field("_entries", 0x10), field("_count", 0x18)],
    );
    let dict = g.heap.object(dict_vt, 0x40);
    g.heap.mem.put_u64(dict + 0x10, entries);
    g.heap.mem.put_i32(dict + 0x18, 2);
    let (_, locator_vt) = g.plain_class("ServiceLocator", vec![field("m_services", 0x10)]);
    let locator = g.heap.object(locator_vt, 0x40);
    g.heap.mem.put_u64(locator + 0x10, dict);
    let (_, dynamic_vt) = g.plain_class(
        "DynamicServiceLocator",
        vec![field("m_serviceLocator", 0x10)],
    );
    let dynamic = g.heap.object(dynamic_vt, 0x40);
    g.heap.mem.put_u64(dynamic + 0x10, locator);
    let (manager, _, statics) = g.heap.class(
        "ServiceManager",
        &[
            FieldSpec {
                name: "s_runtimeServices",
                offset: 0,
                is_static: true,
            },
            FieldSpec {
                name: "s_dynamicServices",
                offset: 8,
                is_static: true,
            },
        ],
    );
    let namespace = g.heap.cstr("Blizzard.T5.Services");
    g.heap
        .mem
        .put_u64(manager + OFF.type_definition_namespace as u64, namespace);
    g.heap.mem.put_u64(statics, locator);
    g.heap.mem.put_u64(statics + 8, dynamic);
    g.klasses.push(manager);

    let classes = g.classes();
    let read = |mem: &crate::mem::FakeMem| Reader::new(mem, &classes, OFF).read_net_cache_full();
    let full = read(&g.heap.mem);
    let rank = full.rank.expect("valueSlots 布局也要读出段位");
    assert_eq!(rank.standard.league, Some(5));
    assert_eq!(rank.standard.stars, Some(32));
    assert_eq!(rank.wild.stars, Some(51));
    assert_eq!(rank.wild.legend, Some(120));
    assert_eq!(full.bg_rating, Some(6400));
    assert_eq!(full.bg_duos_rating, Some(5100));
    assert_eq!(full.miss, None, "两样都读到不报诊断");
    g.heap.mem.put_i32(info + 0x18, 3);
    assert_eq!(
        read(&g.heap.mem).miss.as_deref(),
        Some("NetCache:serviceNotReady")
    );
    g.heap.mem.put_i32(info + 0x18, 4);
    g.heap.mem.put_i32(entries + 0x38, -1);
    assert_eq!(
        read(&g.heap.mem).miss.as_deref(),
        Some("NetCache:serviceMissing")
    );
    g.heap.mem.put_i32(entries + 0x38, 1);
    g.heap.mem.put_u64(statics, 0);
    assert_eq!(
        read(&g.heap.mem).bg_rating,
        Some(6400),
        "缺 runtime 时按游戏实际路径读 dynamic"
    );
    // runtime 存在却尚无服务时不能越过它，偷偷取 dynamic 的已就绪服务。
    let empty_dict = g.heap.object(dict_vt, 0x40);
    g.heap.mem.put_u64(empty_dict + 0x10, entries);
    let empty_locator = g.heap.object(locator_vt, 0x40);
    g.heap.mem.put_u64(empty_locator + 0x10, empty_dict);
    g.heap.mem.put_u64(statics, empty_locator);
    assert_eq!(
        read(&g.heap.mem).miss.as_deref(),
        Some("NetCache:serviceMissing")
    );
}

/// 真机缺陷 #14 的诊断：`netMiss` 说出停在哪一步——类 / 单例缺失、字典布局认不出（列字段表）、
/// 值里见到了哪些类型、命中了段位类型却读不出数（列该类字段表）。
#[test]
fn net_miss_names_where_the_net_cache_read_stopped() {
    // 类表里没有 NetCache
    let mut g = Game::new();
    let classes = g.classes();
    let r = Reader::new(&g.heap.mem, &classes, OFF);
    assert_eq!(
        r.read_net_cache_full().miss.as_deref(),
        Some("NetCache:absent")
    );

    // 字典布局认不出：列出字典类的字段表
    let mut g = Game::new();
    let (nc_inst, _) = g.singleton_class("NetCache", vec![field("m_netCache", 0x20)]);
    let (_, map_vt) = g.plain_class("Map`2", vec![field("m_slots", 0x10)]);
    let map = g.heap.object(map_vt, 0x40);
    g.heap.mem.put_u64(nc_inst + 0x20, map);
    let classes = g.classes();
    let r = Reader::new(&g.heap.mem, &classes, OFF);
    let read = r.read_net_cache_full();
    assert!(read.rank.is_none() && read.bg_rating.is_none());
    assert_eq!(
        read.miss.as_deref(),
        Some("m_netCache:Map`2:fields=m_slots")
    );

    // 值里只有别的类型 + 一个字段名对不上的段位对象
    let mut g = Game::new();
    let (_, other_vt) = g.plain_class("NetCacheGamesPlayed", vec![field("GamesStarted", 0x10)]);
    let other = g.heap.object(other_vt, 0x40);
    let (_, medal_vt) = g.plain_class(
        "NetCacheMedalInfo",
        vec![field("<MedalData>k__BackingField", 0x10)],
    );
    let medal = g.heap.object(medal_vt, 0x40);
    net_cache_with_value_slots(&mut g, &[other, medal]);
    let classes = g.classes();
    let r = Reader::new(&g.heap.mem, &classes, OFF);
    let read = r.read_net_cache_full();
    assert!(read.rank.is_none());
    assert_eq!(
        read.miss.as_deref(),
        Some(
            "valueSlots:n=2:types=NetCacheGamesPlayed,NetCacheMedalInfo;medal=<MedalData>k__BackingField"
        )
    );
}

/// 真机缺陷 #10：点选 / 拖起的手牌在 `m_heldCard`；对局里的 `Card` 卡号挂在 `m_entity` 上。
#[test]
fn hover_falls_back_to_the_held_card_through_its_entity() {
    let mut g = Game::new();
    let (_, entity_vt) = g.plain_class("Entity", vec![field("m_cardId", 0x10)]);
    let entity = card_object(&mut g, entity_vt, "CORE_EX1_116");
    let (_, card_vt) = g.plain_class("Card", vec![field("m_entity", 0x18)]);
    let card = g.heap.object(card_vt, 0x40);
    g.heap.mem.put_u64(card + 0x18, entity);
    let (input_inst, _) = g.singleton_class(
        "InputManager",
        vec![field("m_mousedOverCard", 0x20), field("m_heldCard", 0x28)],
    );
    g.heap.mem.put_u64(input_inst + 0x28, card);
    let classes = g.classes();
    let r = Reader::new(&g.heap.mem, &classes, OFF);
    let read = r.read_hover_full();
    assert_eq!(read.card.as_deref(), Some("CORE_EX1_116"));
    assert_eq!(read.miss, None);
}

/// 真机缺陷 #10 的诊断：没悬停（字段为空）不报；输入类没有任何候选字段、或对象解不出卡号才报。
#[test]
fn hover_miss_reports_structural_gaps_only() {
    // 有字段、没悬停：不报
    let mut g = Game::new();
    let _ = g.singleton_class("InputManager", vec![field("m_mousedOverCard", 0x20)]);
    let classes = g.classes();
    let r = Reader::new(&g.heap.mem, &classes, OFF);
    assert_eq!(r.read_hover_full().miss, None);

    // 候选字段一个都没有（改名）
    let mut g = Game::new();
    let _ = g.singleton_class("InputManager", vec![field("m_somethingElse", 0x20)]);
    let classes = g.classes();
    let r = Reader::new(&g.heap.mem, &classes, OFF);
    assert_eq!(
        r.read_hover_full().miss.as_deref(),
        Some("InputManager:noField")
    );

    // 读到了对象却解不出卡号：记对象类型
    let mut g = Game::new();
    let (_, widget_vt) = g.plain_class("Widget", vec![field("m_count", 0x10)]);
    let widget = g.heap.object(widget_vt, 0x40);
    let (input_inst, _) = g.singleton_class("InputManager", vec![field("m_mousedOverCard", 0x20)]);
    g.heap.mem.put_u64(input_inst + 0x20, widget);
    let classes = g.classes();
    let r = Reader::new(&g.heap.mem, &classes, OFF);
    let read = r.read_hover_full();
    assert_eq!(read.card, None);
    assert_eq!(
        read.miss.as_deref(),
        Some("InputManager.m_mousedOverCard:Widget")
    );

    // 类表里没有任何输入类
    let mut g = Game::new();
    let classes = g.classes();
    let r = Reader::new(&g.heap.mem, &classes, OFF);
    assert_eq!(
        r.read_hover_full().miss.as_deref(),
        Some("InputManager:absent")
    );
}

/// MEM-03：卡组 `ID` 用有符号 64 位整型读取，校验 Mono 类型码 `MONO_TYPE_I8 (0x0a)`，拒绝非 64 位字段或负值。
#[test]
fn draft_deck_id_uses_signed_i64_and_rejects_non_i8_type_code() {
    let build = |id_value: i64, type_code: Option<u8>| {
        let mut g = Game::new();
        let (deck_klass, deck_vt, _) = g.heap.class(
            "DraftDeck",
            &[
                FieldSpec {
                    name: "ID",
                    offset: 0x10,
                    is_static: false,
                },
                FieldSpec {
                    name: "m_slots",
                    offset: 0x18,
                    is_static: false,
                },
            ],
        );
        if let Some(code) = type_code {
            let field_table = g
                .heap
                .mem
                .read_ptr(deck_klass + OFF.type_definition_fields as u64)
                .expect("field table");
            let type_ptr = g.heap.mem.read_ptr(field_table).expect("field type");
            let attrs: u32 = ((code as u32) << 16) | 0x06;
            g.heap.mem.put(type_ptr + PTR_SIZE, &attrs.to_le_bytes());
        }
        let deck = g.heap.object(deck_vt, 0x40);
        g.heap.mem.put(deck + 0x10, &id_value.to_le_bytes());
        let (mgr_inst, _) = g.singleton_class(
            "DraftManager",
            vec![FieldSpec {
                name: "m_draftDeck",
                offset: 0x20,
                is_static: false,
            }],
        );
        g.heap.mem.put_u64(mgr_inst + 0x20, deck);
        let classes = g.classes();
        let r = Reader::new(&g.heap.mem, &classes, OFF);
        r.read_draft_decks().draft.and_then(|d| d.deck_id)
    };

    let big_id: i64 = 0x0000_0005_1234_5678;
    assert_eq!(build(big_id, Some(0x0a)), Some(big_id));
    assert_eq!(build(big_id, None), Some(big_id));
    assert_eq!(
        build(-1, Some(0x0a)),
        None,
        "负值 64 位整数不应被当作正卡组 ID"
    );
    assert_eq!(
        build(big_id, Some(0x08)),
        None,
        "32 位整型字段不得按 i64 读出邻近字节"
    );
}
