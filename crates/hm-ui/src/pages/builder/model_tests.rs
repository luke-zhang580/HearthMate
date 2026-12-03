use hm_contract::deck_rules::{draft_curve, DECK_STANDARD_SIZE};
use hm_contract::ipc::{DeckSideboardCard, DecodedDeckCard, SearchCardRow};
use serde_json::json;

use super::*;

/// 仅提供测试需要的译文，其余回显键名。
fn i18n(pairs: &[(&str, &str)]) -> I18n {
    crate::test_support::i18n_with("zh-CN", pairs)
}

fn decoded(dbf_id: i64, count: i64, card_id: &str, name: &str, cost: i64) -> DecodedDeckCard {
    DecodedDeckCard {
        construction: None,
        card_type: None,
        rune_cost: None,
        deck_eligible: None,
        standard_legal: None,
        dbf_id,
        count,
        card_id: card_id.to_owned(),
        name: name.to_owned(),
        cost,
        rarity: None,
        card_class: None,
        classes: None,
    }
}

/// 卡牌样例：雪崩 3 费两张、寒冰箭 1 费一张。
fn cards() -> Vec<DecodedDeckCard> {
    vec![
        decoded(2, 2, "EX1_002", "雪崩", 3),
        DecodedDeckCard {
            standard_legal: None,
            rarity: Some("COMMON".to_owned()),
            ..decoded(1, 1, "EX1_001", "寒冰箭", 1)
        },
    ]
}

fn reply_ok(cards: Vec<DecodedDeckCard>) -> DecodeDeckReply {
    DecodeDeckReply {
        ok: true,
        format: Some(2),
        cards: Some(cards),
        ..DecodeDeckReply::default()
    }
}

fn names(mem: &BuilderMemory) -> Vec<String> {
    mem.draft
        .iter()
        .map(|c| draft_row_text(&c.name, c.count))
        .collect()
}

fn hit(dbf_id: i64, card_id: &str, name: &str, cost: i64) -> SearchCardRow {
    SearchCardRow {
        standard_legal: None,
        deck_eligible: true,
        card_id: card_id.to_owned(),
        name: name.to_owned(),
        cost,
        dbf_id: Some(dbf_id),
        ..SearchCardRow::default()
    }
}

fn hits(cards: Vec<SearchCardRow>, truncated: bool) -> SearchCardsReply {
    SearchCardsReply { cards, truncated }
}

fn card(dbf_id: i64, cost: i64, rarity: Option<&str>, klass: Option<&str>) -> DraftCard {
    DraftCard {
        construction: None,
        card_type: None,
        rune_cost: None,
        deck_eligible: None,
        standard_legal: None,
        card_id: format!("C{dbf_id}"),
        name: format!("卡{dbf_id}"),
        cost,
        dbf_id,
        count: 1,
        card_class: klass.map(str::to_owned),
        rarity: rarity.map(str::to_owned),
        classes: None,
    }
}

fn rows_len(mem: &BuilderMemory) -> usize {
    match &mem.results {
        Results::Rows(rows) => rows.len(),
        _ => 0,
    }
}

/// 载入卡组码后按费用排序，并采用编码中的职业与格式。
#[test]
fn load_sorts_by_cost_and_follows_hero_and_format() {
    let tr = i18n(&[]);
    let mut mem = BuilderMemory {
        hero: "WARRIOR".to_owned(),
        load_code: "  AAECAf0E  ".to_owned(),
        code: "OLD".to_owned(),
        ..BuilderMemory::default()
    };
    mem.code_rev = Some(mem.draft_rev);
    assert_eq!(
        mem.begin_load(&tr).as_deref(),
        Some("AAECAf0E"),
        "入参先 trim"
    );
    let reply = DecodeDeckReply {
        format: Some(1),
        hero_class: Some("MAGE".to_owned()),
        heroes: Some(vec![637]),
        ..reply_ok(cards())
    };
    assert_eq!(
        mem.apply_decoded(Some(reply), &tr, |a, b| a.cmp(b)),
        Some(0)
    );
    assert_eq!(names(&mem), ["寒冰箭 ×1", "雪崩 ×2"], "按费用升序");
    assert_eq!(mem.hero, "MAGE");
    assert_eq!(mem.format, 1);
    assert_eq!(mem.load_code, "", "载入成功后清空输入框");
    // 载入会让旧卡组码作废，否则复制按钮会把上一份码给出去
    assert_eq!(mem.code, "");
    assert_eq!(mem.reusable_code(), None);
    mem.loaded_msg(0, &tr);
    assert_eq!(mem.msg.text, "builder.loaded");
    assert_eq!(mem.msg.tone, Tone::Ok);
}

/// 同费卡按注入的卡名比较器排序；此处不验证实际 ICU 排序。
#[test]
fn load_uses_the_injected_name_order_for_equal_cost() {
    let tr = i18n(&[]);
    let mut mem = BuilderMemory::default();
    let same_cost = vec![
        decoded(5, 1, "X_005", "b", 3),
        decoded(1, 1, "X_001", "c", 3),
        decoded(2, 1, "X_002", "a", 3),
    ];
    mem.apply_decoded(Some(reply_ok(same_cost)), &tr, |a, b| b.cmp(a));
    assert_eq!(names(&mem), ["c ×1", "b ×1", "a ×1"], "反序比较器 → 反序");
}

/// 卡库没有明细时按 dbfId 降级建行，不拒绝整个草稿。
#[test]
fn load_falls_back_to_dbf_rows() {
    let tr = i18n(&[]);
    let mut mem = BuilderMemory::default();
    let reply = reply_ok(vec![decoded(12345, 2, "", "", 0)]);
    assert_eq!(
        mem.apply_decoded(Some(reply), &tr, |a, b| a.cmp(b)),
        Some(0)
    );
    assert_eq!(names(&mem), ["#12345 ×2"]);
    assert_eq!(mem.draft[0].card_id, "12345");
}

#[test]
fn load_with_sideboard_counts_copies_not_entries() {
    let tr = i18n(&[]);
    let mut mem = BuilderMemory::default();
    let reply = DecodeDeckReply {
        sideboards: Some(vec![
            DeckSideboardCard {
                card: 9,
                owner: 1,
                count: 2,
            },
            DeckSideboardCard {
                card: 10,
                owner: 1,
                count: 1,
            },
        ]),
        ..reply_ok(cards())
    };
    let side = mem.apply_decoded(Some(reply), &tr, |a, b| a.cmp(b));
    assert_eq!(side, Some(3));
    assert_eq!(mem.sideboards.len(), 2);
    assert_eq!(mem.total(), 3);
}

#[test]
fn load_with_sideboard_reports_preservation_without_claiming_editability() {
    for lang in ["zh-CN", "en-US"] {
        let tr = crate::test_support::i18n_locale(lang);
        for known in [false, true] {
            for main_count in [1, 3] {
                let mut owner = decoded(if known { ETC_DBF } else { 1 }, 1, "OWNER", "Owner", 4);
                if known {
                    owner.construction = Some(hm_contract::ipc::DeckConstructionCard {
                        sideboard: Some(hm_contract::ipc::SideboardRule {
                            max_sideboard_cards: 3,
                            ..Default::default()
                        }),
                        ..Default::default()
                    });
                }
                let sides = vec![DeckSideboardCard {
                    card: 9,
                    owner: owner.dbf_id,
                    count: 1,
                }];
                let mut main = vec![owner];
                if main_count == 3 {
                    main.push(decoded(2, 2, "OTHER", "Other", 1));
                }
                let reply = DecodeDeckReply {
                    sideboards: Some(sides.clone()),
                    ..reply_ok(main)
                };
                let mut mem = BuilderMemory::default();
                let side = mem
                    .apply_decoded(Some(reply.clone()), &tr, str::cmp)
                    .unwrap();
                mem.loaded_msg(side, &tr);
                let expected = if lang == "zh-CN" {
                    format!("已载入 {main_count} 张主牌，保留 1 张备牌。")
                } else if main_count == 1 {
                    "Loaded 1 main-deck card; preserved sideboard cards: 1.".into()
                } else {
                    "Loaded 3 main-deck cards; preserved sideboard cards: 1.".into()
                };
                assert_eq!(mem.msg.text, expected, "{lang}, known owner: {known}");
                assert_eq!(mem.sideboards, sides);
                assert_eq!(
                    sideboard_kind(
                        mem.draft
                            .iter()
                            .find(|c| c.dbf_id == sides[0].owner)
                            .unwrap()
                    )
                    .is_some(),
                    known
                );

                let side = mem
                    .apply_decoded(
                        Some(DecodeDeckReply {
                            format: Some(4),
                            ..reply
                        }),
                        &tr,
                        str::cmp,
                    )
                    .unwrap();
                mem.loaded_msg(side, &tr);
                assert!(mem.read_only);
                assert_eq!(mem.msg.text, tr.text("builder.readOnlyFormat"));
                assert_eq!(mem.sideboards, sides);
            }
        }
    }
}

/// 空输入或解码失败时给出错误，并保留既有草稿。
#[test]
fn load_empty_input_and_decode_failure_keep_the_draft() {
    let tr = i18n(&[]);
    let mut mem = BuilderMemory::default();
    mem.apply_decoded(Some(reply_ok(cards())), &tr, |a, b| a.cmp(b));
    assert_eq!(mem.draft.len(), 2);

    mem.load_code = "   ".to_owned();
    assert_eq!(mem.begin_load(&tr), None, "空输入不发 IPC");
    assert_eq!(mem.msg.text, "builder.loadEmpty");
    assert_eq!(mem.msg.tone, Tone::Err);
    assert_eq!(mem.draft.len(), 2, "既有草稿不得被清掉");

    let failed = DecodeDeckReply {
        ok: false,
        error: Some("deckstring: invalid base64".to_owned()),
        ..DecodeDeckReply::default()
    };
    assert_eq!(mem.apply_decoded(Some(failed), &tr, |a, b| a.cmp(b)), None);
    assert_eq!(mem.msg.text, "builder.loadFail");
    assert_eq!(mem.draft.len(), 2);

    // ok 但没有牌表、IPC 本身失败：同一提示
    let no_cards = DecodeDeckReply {
        ok: true,
        ..DecodeDeckReply::default()
    };
    assert_eq!(
        mem.apply_decoded(Some(no_cards), &tr, |a, b| a.cmp(b)),
        None
    );
    assert_eq!(mem.apply_decoded(None, &tr, |a, b| a.cmp(b)), None);
    assert_eq!(mem.msg.text, "builder.loadFail");
    assert_eq!(mem.draft.len(), 2);
}

/// 载入时职业只认组卡器职业；格式 0 / 缺省不动，经典等落到标准
#[test]
fn load_hero_and_format_guards() {
    let tr = i18n(&[]);
    let mut mem = BuilderMemory {
        hero: "PRIEST".to_owned(),
        format: 1,
        ..BuilderMemory::default()
    };
    let reply = DecodeDeckReply {
        hero_class: Some("NEUTRAL".to_owned()),
        format: Some(0),
        ..reply_ok(cards())
    };
    mem.apply_decoded(Some(reply), &tr, |a, b| a.cmp(b));
    assert_eq!(mem.hero, "PRIEST", "NEUTRAL 不是组卡器职业");
    assert_eq!(mem.format, 0, "未知格式原样保留");
    let reply = DecodeDeckReply {
        format: Some(3),
        ..reply_ok(cards())
    };
    mem.apply_decoded(Some(reply), &tr, |a, b| a.cmp(b));
    assert_eq!(mem.format, 3);
    assert!(mem.read_only);
}

/// 搜索在途显示骨架并标 busy，新回包清掉上一轮无结果或截断提示；
/// 乱序旧回包作废」的状态部分
#[test]
fn search_lifecycle_messages_and_stale_replies() {
    fn fire(mem: &mut BuilderMemory, q: &str) -> u64 {
        mem.query = q.to_owned();
        mem.begin_search("zh-CN|zhCN".to_owned())
            .map(|(seq, _)| seq)
            .expect("两个字即可起查")
    }
    let tr = i18n(&[]);
    let mut mem = BuilderMemory::default();

    // ① 在途骨架；回包为空 → 「无结果」
    let seq = fire(&mut mem, "火球");
    assert_eq!(mem.results, Results::Loading);
    assert!(mem.results.has_children(), "骨架行算子节点");
    assert!(mem.finish_search(seq, Some(hits(vec![], false)), &tr));
    assert_eq!(mem.results, Results::Idle);
    assert_eq!(mem.msg.text, "builder.searchEmpty");
    assert_eq!(mem.msg.tone, Tone::Neutral);

    // ② 有结果：过时的「无结果」必须清掉
    let seq = fire(&mut mem, "寒冰");
    mem.finish_search(
        seq,
        Some(hits(vec![hit(1, "CS2_024", "寒冰箭", 2)], false)),
        &tr,
    );
    assert_eq!(mem.msg.text, "", "上一轮的「无结果」残留了");
    assert_eq!(rows_len(&mem), 1);

    // ③ 宿主标了 truncated → 截断提示；再搜一次没截断 → 清掉；条数多但没截断 → 不提示
    let many: Vec<SearchCardRow> = (1..=80)
        .map(|i| hit(i, &format!("C{i}"), &format!("卡{i}"), 1))
        .collect();
    let seq = fire(&mut mem, "随从");
    mem.finish_search(seq, Some(hits(many[..3].to_vec(), true)), &tr);
    assert_eq!(mem.msg.text, "builder.searchTruncated", "只认 truncated");
    assert_eq!(mem.msg.tone, Tone::Warn);
    let seq = fire(&mut mem, "随从甲");
    mem.finish_search(seq, Some(hits(vec![hit(9, "X", "甲", 1)], false)), &tr);
    assert_eq!(mem.msg.text, "", "过时的「已截断」残留了");
    let seq = fire(&mut mem, "随从乙");
    mem.finish_search(seq, Some(hits(many, false)), &tr);
    assert_eq!(mem.msg.text, "", "没截断却提示了「已截断」");

    // ④ 乱序：先发的 A 后回包，不得覆盖 B 的结果与提示
    let a = fire(&mut mem, "甲甲");
    let b = fire(&mut mem, "乙乙");
    assert!(mem.finish_search(b, Some(hits(vec![hit(2, "B", "乙", 1)], false)), &tr));
    assert!(!mem.finish_search(a, Some(hits(vec![], false)), &tr));
    assert_eq!(rows_len(&mem), 1);
    assert_eq!(mem.msg.text, "", "乱序旧回包写进了「无结果」");

    // ⑤ 新搜索一开跑就撤掉上一轮的搜索提示
    let seq = fire(&mut mem, "随从");
    mem.finish_search(seq, Some(hits(vec![], false)), &tr);
    assert_eq!(mem.msg.text, "builder.searchEmpty");
    fire(&mut mem, "随从丙");
    assert_eq!(mem.results, Results::Loading);
    assert_eq!(mem.msg.text, "", "在途期间还挂着上一轮的「无结果」");

    // 失败：清空结果、err 提示（算搜索提示）
    let seq = fire(&mut mem, "失败");
    mem.finish_search(seq, None, &tr);
    assert_eq!(mem.results, Results::Idle);
    assert_eq!(mem.msg.text, "builder.searchFailed");
    assert_eq!(mem.msg.tone, Tone::Err);
    assert!(mem.msg_from_search);
}

/// 有结果的搜索回包不清除载入结果等草稿提示。
#[test]
fn draft_messages_survive_searches() {
    let tr = i18n(&[]);
    let mut mem = BuilderMemory {
        hero: "MAGE".to_owned(),
        ..BuilderMemory::default()
    };
    mem.apply_decoded(Some(reply_ok(cards())), &tr, |a, b| a.cmp(b));
    mem.loaded_msg(0, &tr);
    let before = mem.msg.clone();
    mem.query = "寒冰".to_owned();
    let (seq, _) = mem.begin_search(String::new()).expect("已选职业");
    assert_eq!(mem.msg, before, "开跑时清了不归搜索管的提示");
    mem.finish_search(seq, Some(hits(vec![hit(1, "A", "甲", 1)], false)), &tr);
    assert_eq!(rows_len(&mem), 1);
    assert_eq!(mem.msg, before, "搜索回包清了不归它管的提示");
}

/// 起查门槛（`deck_rules::search_query_ready`）与 `search-cards` 入参形状
#[test]
fn search_gate_and_query_shape() {
    let mut mem = BuilderMemory {
        query: " 火 ".to_owned(),
        results: Results::Loading,
        ..BuilderMemory::default()
    };
    let before = mem.search_seq;
    assert_eq!(
        mem.begin_search(String::new()),
        None,
        "一个字且没选职业不起查"
    );
    assert_eq!(mem.results, Results::Idle, "不起查时清空结果区");
    assert_eq!(mem.search_seq, before + 1, "序号照样加一，在途旧回包作废");

    mem.hero = "MAGE".to_owned();
    mem.query = "  ".to_owned();
    mem.card_type = "SPELL".to_owned();
    mem.cost = "7+".to_owned();
    let (_, query) = mem
        .begin_search("en-US|enUS".to_owned())
        .expect("已选职业即可起查");
    assert_eq!(mem.results_lang_key, "en-US|enUS");
    assert_eq!(
        query.args(),
        json!({ "query": {
            "query": "", "cardClass": "MAGE", "rarity": "", "type": "SPELL", "cost": "7+", "format": 2
        } })
    );
}

/// 结果行过滤没有 dbfId 的行；首查 / 切语言重查的判定
#[test]
fn rows_skip_missing_dbf_and_prime_refresh_rules() {
    let tr = i18n(&[]);
    let mut mem = BuilderMemory {
        hero: "MAGE".to_owned(),
        ..BuilderMemory::default()
    };
    assert!(mem.prime_needed(), "空结果区要首查");
    let (seq, _) = mem.begin_search("zh-CN|zhCN".to_owned()).expect("已选职业");
    assert!(!mem.prime_needed(), "骨架在 → 不首查");
    assert!(!mem.refresh_needed("zh-CN|zhCN"));
    assert!(
        mem.refresh_needed("zh-CN|zhCN|2"),
        "在途查询也随新卡库重新发起"
    );
    let no_dbf = SearchCardRow {
        standard_legal: None,
        dbf_id: None,
        ..hit(0, "N", "无", 1)
    };
    let zero = hit(0, "Z", "零", 1);
    mem.finish_search(seq, Some(hits(vec![no_dbf, zero], false)), &tr);
    assert_eq!(rows_len(&mem), 0, "没有 dbfId 的行不画");
    assert_eq!(mem.msg.text, "", "宿主给了行就不是「无结果」");
    assert!(
        !mem.refresh_needed("en-US|enUS"),
        "没有结果行时切语言不重查"
    );

    let (seq, _) = mem.begin_search("zh-CN|zhCN".to_owned()).expect("已选职业");
    mem.finish_search(seq, Some(hits(vec![hit(1, "A", "甲", 1)], false)), &tr);
    assert!(!mem.refresh_needed("zh-CN|zhCN"));
    assert!(mem.refresh_needed("en-US|zhCN"), "界面语言变了");
    assert!(mem.refresh_needed("zh-CN|enUS"), "卡库语言变了");
}

/// 份数或总张数超限时不改草稿并报错；职业冲突显示警告。
#[test]
fn add_card_messages_and_class_conflict() {
    let tr = i18n(&[("builder.full", "卡组已满（{cap} 张）")]);
    let mut mem = BuilderMemory {
        hero: "MAGE".to_owned(),
        code: "OLD".to_owned(),
        ..BuilderMemory::default()
    };
    mem.set_msg("旧提示".to_owned(), Tone::Ok, false);
    let legend = card(10, 5, Some("LEGENDARY"), Some("MAGE"));
    assert_eq!(mem.add_card(&legend, &tr), AddVerdict::Ok);
    assert_eq!(mem.code, "", "加牌作废卡组码");
    assert_eq!(mem.msg, Msg::default(), "加上后清提示");
    assert_eq!(mem.add_card(&legend, &tr), AddVerdict::Copies);
    assert_eq!(mem.msg.text, "builder.copiesCap");
    assert_eq!(mem.msg.tone, Tone::Err);
    assert_eq!(mem.total(), 1, "拒绝时草稿不动");

    let rogue = card(11, 2, Some("RARE"), Some("ROGUE"));
    assert_eq!(mem.add_card(&rogue, &tr), AddVerdict::Ok);
    assert_eq!(mem.msg.text, "builder.classConflict");
    assert_eq!(mem.msg.tone, Tone::Warn);

    let mut full = BuilderMemory::default();
    for i in 0..20 {
        full.add_card(&card(100 + i, 1, None, None), &tr);
        full.add_card(&card(100 + i, 1, None, None), &tr);
    }
    assert_eq!(full.total(), 40);
    assert_eq!(
        full.add_card(&card(999, 1, None, None), &tr),
        AddVerdict::Full
    );
    assert_eq!(full.msg.text, "卡组已满（40 张）");
    assert_eq!(full.total(), 40);
    assert_eq!(draft_curve(&full.draft)[1], 40, "曲线按份数计");
}

/// 减少份数，减到零时删行；清空时移除整个草稿。
#[test]
fn remove_and_clear_follow_the_builder_flow() {
    let tr = i18n(&[]);
    let mut mem = BuilderMemory::default();
    mem.apply_decoded(Some(reply_ok(cards())), &tr, |a, b| a.cmp(b));
    let rev = mem.draft_rev;
    assert!(mem.remove_card(2));
    assert_eq!(names(&mem), ["寒冰箭 ×1", "雪崩 ×1"]);
    assert!(mem.draft_rev > rev, "减牌作废卡组码");
    assert!(mem.remove_card(2));
    assert_eq!(names(&mem), ["寒冰箭 ×1"]);
    let rev = mem.draft_rev;
    assert!(!mem.remove_card(2), "没有这张时不动");
    assert_eq!(mem.draft_rev, rev);
    mem.clear_draft(&tr);
    assert!(mem.draft.is_empty());
    assert_eq!(mem.msg.text, "builder.cleared");
    assert_eq!(mem.msg.tone, Tone::Ok);
}

#[test]
fn remove_card_clears_results_for_the_previous_draft() {
    let tr = i18n(&[]);
    for result in ["loaded", "encoded", "saved", "copied"] {
        for copies in [1, 2] {
            let mut mem = BuilderMemory::default();
            mem.apply_decoded(Some(reply_ok(cards())), &tr, |a, b| a.cmp(b));
            mem.draft
                .iter_mut()
                .find(|c| c.dbf_id == 2)
                .expect("雪崩")
                .count = copies;
            mem.encoded("AAEC".to_owned(), mem.draft_rev, false, &tr);
            match result {
                "loaded" => mem.loaded_msg(0, &tr),
                "saved" => mem.saved(true, &tr),
                "copied" => mem.copied(true, &tr),
                _ => {}
            }
            let msg = mem.msg.clone();
            let rev = mem.draft_rev;
            assert!(!msg.text.is_empty());
            assert!(!mem.remove_card(999), "不存在的卡牌不改变反馈");
            mem.read_only = true;
            assert!(!mem.remove_card(2), "只读草稿不改变反馈");
            assert_eq!(mem.msg, msg);
            assert_eq!(mem.draft_rev, rev);
            assert_eq!(mem.reusable_code().as_deref(), Some("AAEC"));
            mem.read_only = false;

            assert!(mem.remove_card(2));
            mem.apply_status(&tr);
            assert_eq!(mem.total(), copies, "另有一张寒冰箭未改动");
            assert!(mem.code.is_empty());
            assert_eq!(mem.reusable_code(), None);
            assert_eq!(mem.msg, Msg::default(), "{result}, copies={copies}");
            assert!(!mem.msg_from_search);
            mem.encoded("LATE".to_owned(), rev, false, &tr);
            assert!(mem.code.is_empty());
            assert_eq!(mem.msg, Msg::default(), "旧编码回包不能恢复反馈");
        }
    }
}

#[test]
fn remove_card_refreshes_class_conflict_feedback() {
    let tr = i18n(&[]);
    let mut mem = BuilderMemory {
        hero: "MAGE".to_owned(),
        ..BuilderMemory::default()
    };
    let rogue = card(11, 2, Some("RARE"), Some("ROGUE"));
    mem.add_card(&rogue, &tr);
    mem.add_card(&rogue, &tr);
    assert_eq!(mem.msg.text, "builder.classConflict");
    assert!(mem.remove_card(11));
    mem.apply_status(&tr);
    assert_eq!(
        mem.msg.text, "builder.classConflict",
        "仍有冲突卡时保留当前警告"
    );
    assert_eq!(mem.msg.tone, Tone::Warn);
    assert!(mem.remove_card(11));
    mem.apply_status(&tr);
    assert_eq!(mem.msg, Msg::default(), "最后一张冲突卡移除后撤销警告");
}

/// 编码拦截提示（`deck_rules::encode_gate`）
#[test]
fn encode_gate_messages() {
    let tr = i18n(&[("builder.tooMany", "卡牌过多：最多 {cap} 张")]);
    let mut mem = BuilderMemory::default();
    assert_eq!(mem.encode_gate_check(&tr), None);
    assert_eq!(mem.msg.text, "builder.needClass", "没选职业优先");
    mem.hero = "MAGE".to_owned();
    assert_eq!(mem.encode_gate_check(&tr), None);
    assert_eq!(mem.msg.text, "builder.needCards");
    mem.draft = vec![DraftCard {
        standard_legal: None,
        count: 41,
        ..card(1, 1, None, None)
    }];
    assert_eq!(mem.encode_gate_check(&tr), None);
    assert_eq!(mem.msg.text, "builder.encodeFail", "份数非法");
    mem.draft = (0..21)
        .map(|i| DraftCard {
            standard_legal: None,
            count: 2,
            ..card(i + 1, 1, None, None)
        })
        .collect();
    assert_eq!(mem.encode_gate_check(&tr), None);
    assert_eq!(mem.msg.text, "卡牌过多：最多 40 张");
    mem.draft.truncate(5);
    let problems = mem.encode_gate_check(&tr).expect("10 张能编码");
    assert!(problems.contains(&DraftProblem::Incomplete));
    assert!(mem.total() < DECK_STANDARD_SIZE);
}

/// 编码成功 / 失败、英雄缺失提示、现成码复用
#[test]
fn encode_results_and_code_reuse() {
    let tr = i18n(&[]);
    let mut mem = BuilderMemory {
        hero: "MAGE".to_owned(),
        ..BuilderMemory::default()
    };
    mem.add_card(&card(7, 1, None, None), &tr);
    let (rev, cards) = mem.encode_cards();
    assert_eq!(cards, [(7, 1)]);
    mem.encoded("AAEC".to_owned(), rev, false, &tr);
    assert_eq!(mem.msg.text, "builder.encodedDraft builder.incompleteSize");
    assert_eq!(mem.msg.tone, Tone::Warn);
    assert_eq!(mem.reusable_code().as_deref(), Some("AAEC"));
    mem.encoded("AAED".to_owned(), rev, true, &tr);
    assert_eq!(mem.msg.text, "builder.encoded");
    assert_eq!(mem.msg.tone, Tone::Ok);

    // 编码在途时草稿变了：回包的码不算当前草稿的现成码
    mem.add_card(&card(8, 1, None, None), &tr);
    mem.encoded("STALE".to_owned(), rev, true, &tr);
    assert_eq!(mem.reusable_code(), None);
    mem.invalidate_code();
    assert_eq!(mem.code, "");

    for (error, key) in [
        ("noClass", "builder.needClass"),
        ("cardsUnavailable", "builder.cardsUnavailable"),
        ("heroMissing", "builder.heroMissing"),
        ("forbidden", "builder.heroMissing"),
    ] {
        mem.hero_failed(error, &tr);
        assert_eq!(mem.msg.text, key, "{error}");
    }
    mem.encode_failed(&tr);
    assert_eq!(mem.msg.text, "builder.encodeFail");
    mem.saved(true, &tr);
    assert_eq!(
        (mem.msg.text.as_str(), mem.msg.tone),
        ("builder.saved builder.incompleteSize", Tone::Warn)
    );
    mem.saved(false, &tr);
    assert_eq!(
        (mem.msg.text.as_str(), mem.msg.tone),
        ("builder.saveFail", Tone::Err)
    );
    mem.copied(true, &tr);
    assert_eq!(
        mem.msg.text,
        "settings.httpOverlay.copied builder.incompleteSize"
    );
    mem.copied(false, &tr);
    assert_eq!(mem.msg.text, "settings.httpOverlay.copyFailed");
    assert_eq!(mem.msg.tone, Tone::Err);
}

/// 提示条三态：空文案时连「来自搜索」一起清
#[test]
fn msg_tones_and_search_flag() {
    let mut mem = BuilderMemory::default();
    mem.set_msg(String::new(), Tone::Err, true);
    assert!(!mem.msg_from_search, "空文案不算搜索提示");
    mem.set_msg("x".to_owned(), Tone::Warn, true);
    assert!(mem.msg_from_search);
    mem.clear_search_msg();
    assert_eq!(mem.msg, Msg::default());
    assert_eq!(Tone::Neutral.class(), "form-msg");
    assert_eq!(Tone::Warn.class(), "form-msg warn");
    assert_eq!(Tone::Neutral.icon(), None);
    assert_eq!(Tone::Ok.icon(), Some("i-ok-f"));
    assert_eq!(Tone::Err.icon(), Some("i-err-f"));
}

/// IPC 入参逐键检查形状与内容。
#[test]
fn ipc_args_match_ts_shapes() {
    let encode = EncodePayload {
        format: 2,
        heroes: vec![7],
        cards: vec![(1, 2), (3, 1)],
        sideboards: Vec::new(),
    };
    assert_eq!(
        encode.args(),
        json!({ "payload": { "format": 2, "heroes": [7], "cards": [[1, 2], [3, 1]] } })
    );
}

/// 环 / 宝石 / 行文本 / 语言键 / 职业初值 / 格式解析 / 卡组名
#[test]
fn small_helpers_match_ts() {
    assert_eq!(ring_dasharray(0, 30), "0.0 88.0", "首屏空环也写 dasharray");
    assert_eq!(ring_dasharray(15, 30), "44.0 88.0");
    assert_eq!(ring_dasharray(45, 40), "88.0 88.0", "夹到 1");
    assert_eq!(ring_dasharray(3, 0), "0.0 88.0");
    assert!(ring_full(30, 30));
    assert!(!ring_full(29, 30));
    assert!(!ring_full(0, 0));

    assert_eq!(gem_class(Some("LEGENDARY")), "gem r-legendary");
    assert_eq!(gem_class(Some("COMMON")), "gem r-common");
    assert_eq!(gem_class(Some("legendary")), "gem", "白名单大小写敏感");
    assert_eq!(gem_class(Some("WEIRD")), "gem");
    assert_eq!(gem_class(None), "gem");

    assert_eq!(draft_row_text("寒冰箭", 2), "寒冰箭 ×2");

    assert_eq!(lang_key(None), "||0");
    let mut state = MainState {
        lang: "en-US".to_owned(),
        ..MainState::default()
    };
    state.cards_db.locale = "zhCN".to_owned();
    assert_eq!(lang_key(Some(&state)), "en-US|zhCN|0");
    state.cards_db.revision = 4;
    assert_eq!(lang_key(Some(&state)), "en-US|zhCN|4");

    assert_eq!(default_hero(Some("MAGE")), "MAGE");
    assert_eq!(default_hero(Some("NEUTRAL")), "WARRIOR");
    assert_eq!(default_hero(None), "WARRIOR");

    assert_eq!(parse_format("1"), 1);
    assert_eq!(parse_format("2"), 2);
    assert_eq!(parse_format(""), 2);
    assert_eq!(parse_format("0"), 2);

    let tr = i18n(&[("class.MAGE", "法师"), ("builder.title", "组卡")]);
    assert_eq!(save_name(&tr, "MAGE"), "法师");
    assert_eq!(save_name(&tr, "DEMONHUNTER"), "DEMONHUNTER", "缺译写原文");
    assert_eq!(save_name(&tr, ""), "组卡");
}

#[test]
fn requests_capture_sideboards_heroes_and_invalidate_on_edits_or_new_actions() {
    let tr = i18n(&[]);
    let mut mem = BuilderMemory {
        load_code: "ORIGINAL".into(),
        ..BuilderMemory::default()
    };
    let sideboards = vec![DeckSideboardCard {
        card: 9,
        owner: 1,
        count: 2,
    }];
    mem.apply_decoded(
        Some(DecodeDeckReply {
            heroes: Some(vec![637]),
            hero_class: Some("MAGE".into()),
            sideboards: Some(sideboards.clone()),
            ..reply_ok(cards())
        }),
        &tr,
        str::cmp,
    );
    let request = mem.begin_encode(&tr).unwrap();
    assert_eq!(request.payload.heroes, [637]);
    assert_eq!(request.payload.sideboards, sideboards);
    assert_eq!(request.payload.format, 2);
    assert!(mem.is_current(request.operation));
    mem.begin_operation();
    assert!(!mem.is_current(request.operation));
    let request = mem.begin_encode(&tr).unwrap();
    mem.remove_card(1);
    assert!(!mem.is_current(request.operation));
    assert_eq!(mem.editing_problem(), Some("builder.sideboardConflict"));
    assert!(mem.begin_encode(&tr).is_none());
    assert_eq!(mem.sideboards, sideboards, "不能静默丢弃备牌");
    mem.clear_draft(&tr);
    assert!(mem.sideboards.is_empty() && mem.heroes.is_empty());

    assert_module_request_lifecycle(&mut mem);
    assert_sideboard_facts_refresh(&mut mem);
}

fn assert_module_request_lifecycle(mem: &mut BuilderMemory) {
    let tr = i18n(&[]);
    // 同一草稿链路：编辑模块使在途编码失效，完成 2+1 后费用/曲线和编码载荷一致。
    mem.hero = "MAGE".into();
    mem.add_card(
        &card(ZILLIAX_DBF, 0, Some("LEGENDARY"), Some("NEUTRAL")),
        &tr,
    );
    assert!(mem.problems().contains(&DraftProblem::SideboardIncomplete));
    let related = ZILLIAX_MODULES
        .iter()
        .map(|m| CardLiteVM {
            card_id: m.card_id.into(),
            name: m.card_id.into(),
            cost: if m.cosmetic { 0 } else { 2 },
            attack: Some(if m.cosmetic { 0 } else { 3 }),
            health: Some(if m.cosmetic { 0 } else { 4 }),
            ..CardLiteVM::default()
        })
        .collect::<Vec<_>>();
    let detail = CardDetailVM {
        related,
        ..CardDetailVM::default()
    };
    let seq = mem.begin_modules("en|1".into(), false).unwrap();
    assert!(mem.complete_modules(seq, Some(detail.clone())));
    let request = mem.begin_encode(&tr).unwrap();
    assert!(mem.toggle_module(104944));
    assert!(!mem.is_current(request.operation));
    assert!(mem.toggle_module(104945));
    assert!(!mem.toggle_module(104946), "两个功能位已占满");
    assert!(mem.toggle_module(110440));
    assert!(zilliax_complete(&mem.sideboards));
    assert_eq!(mem.module_stats(), Some((4, 6, 8)));
    assert_eq!(mem.draft[0].cost, 4);
    assert_eq!(draft_curve(&mem.draft)[4], 1);
    assert!(mem.toggle_module(110441), "外观单选替换");
    assert_eq!(mem.sideboards.len(), 3);
    let request = mem.begin_encode(&tr).unwrap();
    assert_eq!(request.payload.sideboards, mem.sideboards);
    let encoded_rows = mem.sideboards.clone();
    let mut owner = decoded(ZILLIAX_DBF, 1, "TOY_330", "Zilliax", 4);
    owner.rarity = Some("LEGENDARY".into());
    mem.apply_decoded(
        Some(DecodeDeckReply {
            ok: true,
            format: Some(1),
            heroes: Some(vec![637]),
            hero_class: Some("MAGE".into()),
            cards: Some(vec![owner]),
            sideboards: Some(encoded_rows.clone()),
            ..DecodeDeckReply::default()
        }),
        &tr,
        str::cmp,
    );
    assert_eq!(mem.sideboards, encoded_rows);
    assert!(zilliax_complete(&mem.sideboards));
    assert_eq!(mem.module_stats(), Some((4, 6, 8)));
    let old = mem.begin_modules("en|2".into(), false).unwrap();
    let current = mem.begin_modules("zh|3".into(), false).unwrap();
    assert!(
        !mem.complete_modules(old, Some(detail.clone())),
        "旧卡库回包不覆盖新语言"
    );
    assert!(mem.complete_modules(current, Some(detail)));
    assert!(mem.remove_sideboard(ZILLIAX_DBF, None));
    assert!(mem.remove_card(ZILLIAX_DBF));
    assert!(mem.sideboards.is_empty() && mem.draft.is_empty());
}

fn assert_sideboard_facts_refresh(mem: &mut BuilderMemory) {
    let tr = i18n(&[]);
    // 比阿特丽斯明确确认后移除主牌中的同名份数，不把“10份”写成十张备牌。
    let mut owner = card(BEATRIX_DBF, 5, Some("LEGENDARY"), Some("NEUTRAL"));
    owner.construction = Some(hm_contract::ipc::DeckConstructionCard {
        sideboard: Some(hm_contract::ipc::SideboardRule {
            max_sideboard_cards: 1,
            sideboard_subset: Some("2-cost-minions".into()),
            sideboard_cards_count_as_max: true,
            ..Default::default()
        }),
        ..Default::default()
    });
    let mut minion = card(42, 2, None, Some("NEUTRAL"));
    minion.construction = Some(Default::default());
    minion.card_type = Some("MINION".into());
    minion.deck_eligible = Some(true);
    minion.standard_legal = Some(true);
    mem.add_card(&owner, &tr);
    mem.add_card(&minion, &tr);
    mem.add_card(&minion, &tr);
    assert!(!mem.add_sideboard_card(BEATRIX_DBF, &minion, false, &tr));
    assert_eq!(mem.total(), 3);
    assert!(mem.add_sideboard_card(BEATRIX_DBF, &minion, true, &tr));
    assert_eq!(mem.total(), 1);
    assert_eq!(mem.sideboard_issue(BEATRIX_DBF), None);
    assert_eq!(mem.sideboards[0].count, 1);
    assert_eq!(mem.add_card(&minion, &tr), AddVerdict::Copies);

    mem.adopt_facts("en|1".into());
    let payload = mem.begin_encode(&tr).unwrap().payload;
    mem.code = "SAVED".into();
    let (old, _) = mem.begin_facts("en|2".into(), false).unwrap();
    assert_eq!(
        mem.sideboard_issue(BEATRIX_DBF),
        Some(SideboardIssue::Unknown)
    );
    let (latest, ids) = mem.begin_facts("en|3".into(), false).unwrap();
    assert_eq!(ids, vec![42, BEATRIX_DBF]);
    assert!(!mem.complete_facts(old, Some(hits(Vec::new(), false))));
    assert!(mem.complete_facts(latest, None));
    assert!(mem.facts_failed);
    let (retry, _) = mem.begin_facts("en|3".into(), true).unwrap();
    let facts = [&owner, &minion].map(|c| SearchCardRow {
        construction: c.construction.clone(),
        card_type: c.card_type.clone(),
        deck_eligible: c.deck_eligible.unwrap_or(true),
        standard_legal: c.standard_legal,
        card_class: c.card_class.clone(),
        rarity: c.rarity.clone(),
        ..hit(c.dbf_id, &c.card_id, &c.name, c.cost)
    });
    assert!(mem.complete_facts(retry, Some(hits(facts.into(), false))));
    assert!(!mem.facts_failed && !mem.facts_loading);
    assert_eq!(mem.sideboard_issue(BEATRIX_DBF), None);
    assert_eq!(mem.sideboards, payload.sideboards);
    assert_eq!(mem.code, "SAVED", "更新事实不改草稿载荷/现成码");
    assert!(mem.begin_facts("en|3".into(), false).is_none());
}

#[test]
fn black_empire_old_gods_cover_main_and_etc_band() {
    let warning = "只能携带一张上古之神牌。";
    let tr = i18n(&[("builder.oldGodLimit", warning)]);
    let etc = DraftCard {
        construction: Some(hm_contract::ipc::DeckConstructionCard {
            sideboard: Some(hm_contract::ipc::SideboardRule {
                max_sideboard_cards: 3,
                ..Default::default()
            }),
            ..Default::default()
        }),
        ..card(ETC_DBF, 4, Some("LEGENDARY"), Some("NEUTRAL"))
    };
    let new_god = |dbf_id| DraftCard {
        construction: Some(Default::default()),
        deck_eligible: Some(true),
        ..card(dbf_id, 10, None, Some("NEUTRAL"))
    };
    let cthun = new_god(132_339);
    let yogg = new_god(132_547);
    let mut mem = BuilderMemory {
        format: BUILDER_FORMAT_WILD,
        hero: "MAGE".into(),
        draft: vec![etc],
        ..BuilderMemory::default()
    };
    assert_eq!(mem.add_card(&cthun, &tr), AddVerdict::Ok);
    assert_eq!(mem.add_card(&yogg, &tr), AddVerdict::OldGodLimit);
    assert_eq!(mem.msg.text, warning);
    assert!(!mem.add_sideboard_card(ETC_DBF, &yogg, false, &tr));
    assert_eq!(mem.msg.text, warning);
    assert!(mem.sideboards.is_empty());

    assert!(mem.remove_card(cthun.dbf_id));
    assert!(mem.add_sideboard_card(ETC_DBF, &yogg, false, &tr));
    assert_eq!(mem.add_card(&cthun, &tr), AddVerdict::OldGodLimit);
    assert!(!mem.add_sideboard_card(ETC_DBF, &cthun, false, &tr));
    assert_eq!(mem.msg.text, warning);
    assert_eq!(mem.add_card(&yogg, &tr), AddVerdict::Copies);
    assert!(!mem.problems().contains(&DraftProblem::OldGodLimit));
    assert!(mem.remove_sideboard_one(ETC_DBF, yogg.dbf_id));
    assert_eq!(mem.add_card(&cthun, &tr), AddVerdict::Ok);
}

#[test]
fn imported_old_god_conflict_warns_without_preventing_edits_or_encoding() {
    let warning = "只能携带一张上古之神牌。";
    let tr = i18n(&[("builder.oldGodLimit", warning)]);
    let mut mem = BuilderMemory {
        hero: "MAGE".into(),
        ..BuilderMemory::default()
    };
    let main = vec![
        decoded(ETC_DBF, 1, "ETC_080", "乐队经理", 4),
        decoded(132_339, 1, "BE_013", "克苏恩", 10),
        decoded(128_389, 1, "BE_017", "恩佐斯", 10),
    ];
    let reply = DecodeDeckReply {
        format: Some(BUILDER_FORMAT_WILD),
        sideboards: Some(vec![DeckSideboardCard {
            owner: ETC_DBF,
            card: 132_547,
            count: 1,
        }]),
        ..reply_ok(main.clone())
    };
    let op = mem.begin_operation();
    mem.complete_load(op, "IMPORTED", Some(reply.clone()), &tr, str::cmp)
        .unwrap();
    let assert_warning = |mem: &BuilderMemory| {
        assert_eq!(mem.validation_hint(&tr).matches(warning).count(), 1);
        assert_eq!(
            mem.problems()
                .iter()
                .filter(|&&p| p == DraftProblem::OldGodLimit)
                .count(),
            1
        );
    };
    assert_warning(&mem);
    assert_eq!(
        mem.add_card(&card(38_505, 10, None, None), &tr),
        AddVerdict::Ok
    );
    assert_eq!(mem.begin_encode(&tr).unwrap().payload.sideboards.len(), 1);
    assert!(mem.remove_card(128_389));
    assert_warning(&mem);
    assert!(mem.remove_sideboard_one(ETC_DBF, 132_547));
    assert!(!mem.validation_hint(&tr).contains(warning));

    let op = mem.begin_operation();
    mem.complete_load(
        op,
        "READONLY",
        Some(DecodeDeckReply {
            format: Some(4),
            ..reply
        }),
        &tr,
        str::cmp,
    )
    .unwrap();
    assert_eq!(mem.reusable_code().as_deref(), Some("READONLY"));
    assert!(!mem.problems().contains(&DraftProblem::OldGodLimit));
}

#[test]
fn unsupported_format_is_read_only_and_original_code_can_be_copied() {
    let tr = i18n(&[]);
    let mut mem = BuilderMemory {
        load_code: "ORIGINAL".into(),
        ..BuilderMemory::default()
    };
    let op = mem.begin_operation();
    mem.load_code = "NEW INPUT WHILE WAITING".into();
    mem.complete_load(
        op,
        "ORIGINAL",
        Some(DecodeDeckReply {
            format: Some(4),
            ..reply_ok(cards())
        }),
        &tr,
        str::cmp,
    );
    assert!(mem
        .complete_load(op, "STALE", Some(reply_ok(cards())), &tr, str::cmp)
        .is_none());
    let before = mem.draft.clone();
    assert_eq!(mem.format, 4);
    assert!(mem.read_only);
    assert_eq!(mem.reusable_code().as_deref(), Some("ORIGINAL"));
    assert!(mem.begin_encode(&tr).is_none());
    assert!(!mem.remove_card(1));
    mem.add_card(&card(88, 1, None, None), &tr);
    assert_eq!(mem.draft, before);
    mem.clear_draft(&tr);
    assert!(!mem.read_only);
    assert_eq!(mem.format, 2);
}
