use super::*;

#[test]
fn highlight_is_visible_alongside_every_dynamic_shape() {
    use hm_contract::types::CardDynamicPartVM;
    let highlight = DynamicRelatedVM {
        kind: DynamicRelatedKind::Affected,
        cards: vec![card("MATCH", 1)],
        ..DynamicRelatedVM::default()
    };
    for parts in [
        None,
        Some(Vec::new()),
        Some(vec![CardDynamicPartVM::default()]),
    ] {
        let mut detail = CardDetailVM {
            dynamic_parts: parts,
            highlight: Some(hm_contract::types::HighlightVM {
                excludes_source: false,
                scoped_only: false,
                cards: highlight.cards.clone(),
                targets: Vec::new(),
            }),
            ..CardDetailVM::default()
        };
        assert!(has_dynamic_blocks(&detail));
        detail.condition = Some(highlight.clone());
        detail.dynamic = Some(highlight.clone());
        assert!(has_dynamic_blocks(&detail));
    }
}

fn place(
    prefer_left: bool,
    anchor: (f64, f64, f64),
    pop: (f64, f64),
    inner: (f64, f64),
) -> (f64, f64) {
    card_pop_position(&PopPlacement {
        prefer_left,
        anchor_left: anchor.0,
        anchor_right: anchor.1,
        anchor_top: anchor.2,
        pop_w: pop.0,
        pop_h: pop.1,
        inner_w: inner.0,
        inner_h: inner.1,
        gap: POP_GAP,
        margin: POP_MARGIN,
    })
}

fn card(id: &str, cost: i64) -> CardLiteVM {
    CardLiteVM {
        card_id: id.to_owned(),
        name: id.to_owned(),
        cost,
        ..CardLiteVM::default()
    }
}

// 右侧优先与左侧优先的落位示例。
#[test]
fn card_pop_position_matches_ts_cases() {
    assert_eq!(
        place(true, (400.0, 480.0, 40.0), (270.0, 200.0), (800.0, 600.0)),
        (120.0, 40.0)
    );
    assert_eq!(
        place(false, (400.0, 480.0, 40.0), (270.0, 200.0), (800.0, 600.0)),
        (490.0, 40.0)
    );
}

#[test]
fn card_pop_position_flips_and_clamps() {
    // 右侧放不下 → 翻到锚点左侧；底部放不下 → 上移贴边距
    assert_eq!(
        place(false, (620.0, 700.0, 500.0), (270.0, 200.0), (800.0, 600.0)),
        (340.0, 392.0)
    );
    // 左侧优先但放不下 → 翻到右侧
    assert_eq!(
        place(true, (100.0, 180.0, 40.0), (270.0, 200.0), (800.0, 600.0)),
        (190.0, 40.0)
    );
    // 两侧都放不下（窄视口）→ 夹到 max(边距, 视口宽 − 弹层宽 − 边距)
    assert_eq!(
        place(false, (10.0, 290.0, 40.0), (270.0, 200.0), (300.0, 600.0)),
        (22.0, 40.0)
    );
    // 锚点在视口上沿之外 → y 夹到边距
    assert_eq!(
        place(false, (400.0, 480.0, -50.0), (270.0, 200.0), (800.0, 600.0)),
        (490.0, 8.0)
    );
    // 弹层比视口还高 → y 取边距
    assert_eq!(
        place(false, (400.0, 480.0, 40.0), (270.0, 900.0), (800.0, 600.0)),
        (490.0, 8.0)
    );
}

/// 分轴比较上次写入数值，避免 CSSOM 文本舍入影响小数坐标的相等判断；
/// 同值时两条都不写；只变一轴只写那一轴；会话清空后（没有上次）两条都写。
#[test]
fn place_changes_compare_numbers_not_cssom_text() {
    let at = (123.456, 40.25);
    assert_eq!(place_changes(Some(at), at), [false, false]);
    assert_eq!(place_changes(Some(at), (at.0, 41.5)), [false, true]);
    assert_eq!(place_changes(Some(at), (120.0, at.1)), [true, false]);
    assert_eq!(place_changes(None, at), [true, true]);
}

/// 验证首次写入、同值不写、单轴改变与清理会话后的重新写入；会话清空
/// （[`forget_anchor`]）后记忆作废、两条都写。
#[test]
fn place_step_writes_changed_axes_and_session_clear_forgets() {
    let mut placed = None;
    let at = (123.456, 40.25);
    assert_eq!(
        place_step(&mut placed, at),
        [Some(("left", at.0)), Some(("top", at.1))],
        "首次两条都写"
    );
    assert_eq!(place_step(&mut placed, at), [None, None], "同值不写");
    assert_eq!(
        place_step(&mut placed, (at.0, 41.5)),
        [None, Some(("top", 41.5))],
        "只变一轴只写那一轴"
    );
    let mut s = Session {
        placed,
        ..Session::default()
    };
    forget_anchor(&mut s);
    assert_eq!(s.placed, None, "会话清空作废落位记忆");
    assert_eq!(
        place_step(&mut s.placed, (at.0, 41.5)),
        [Some(("left", at.0)), Some(("top", 41.5))],
        "清空后两条都写"
    );
}

#[test]
fn gallery_and_paging_match_ts() {
    assert_eq!(pop_rel_gallery_cols(0), 1);
    assert_eq!(pop_rel_gallery_cols(1), 1);
    assert_eq!(pop_rel_gallery_cols(3), 3);
    assert_eq!(pop_rel_gallery_cols(4), 4);
    assert_eq!(pop_rel_gallery_cols(9), 4);
    assert_eq!(gen_pool_page_count(0, GEN_PAGE), 1);
    assert_eq!(gen_pool_page_count(17, GEN_PAGE), 2);
    assert_eq!(gen_pool_page_count(16, GEN_PAGE), 1);
    // genPoolPageSlice(['a','b','c'], 1, 2) → ['c']
    assert_eq!(gen_pool_page_range(1, 3, 2), 2..3);
    assert_eq!(gen_pool_page_range(5, 3, 2), 3..3);
    assert_eq!(gen_pool_page_clamp(9, 16, GEN_PAGE), 0);
    assert_eq!(gen_pool_page_clamp(2, 17, GEN_PAGE), 1);
    assert_eq!(gen_pool_page_clamp(0, 0, GEN_PAGE), 0);
}

#[test]
fn pool_matchers_match_ts() {
    assert!(gen_pool_query_match("Fireball", "CS2_029", "fire"));
    assert!(gen_pool_query_match("Fireball", "CS2_029", "cs2"));
    assert!(!gen_pool_query_match("Fireball", "CS2_029", "zzz"));
    assert_eq!(gen_pool_cost_key(-1), "0");
    assert_eq!(gen_pool_cost_key(7), "7");
    assert!(gen_pool_stat_match(Some(7), "6+"));
    assert!(!gen_pool_stat_match(Some(5), "6+"));
    assert!(!gen_pool_stat_match(None, "6+"));
    assert!(gen_pool_stat_match(Some(3), "3"));
    assert!(gen_pool_stat_match(None, ""));
}

#[test]
fn dynamic_and_related_counts_match_ts() {
    assert!(dynamic_empty_ok(DynamicRelatedKind::Drawpool));
    assert!(!dynamic_empty_ok(DynamicRelatedKind::Affected));
    assert!(dynamic_empty_ok(DynamicRelatedKind::Genpool));
    assert!(!dynamic_empty_ok(DynamicRelatedKind::Sideboard));
    let affected = DynamicRelatedVM {
        kind: DynamicRelatedKind::Affected,
        unknown_count: Some(2),
        ..DynamicRelatedVM::default()
    };
    assert!(
        dynamic_visible(&affected),
        "宿主确定在池里的隐藏牌按背面朝上照显，只有它们也出（复审 H-9）"
    );
    let branch = |label: &str| DynamicRelatedBranchVM {
        label: label.to_owned(),
        cards: vec![card("A", 1)],
        pool_source: None,
        unknown_count: None,
    };
    let mut genpool = DynamicRelatedVM {
        kind: DynamicRelatedKind::Genpool,
        branches: Some(vec![branch("mine")]),
        unknown_count: Some(3),
        ..DynamicRelatedVM::default()
    };
    assert!(dynamic_visible(&genpool), "单支：背面牌归这一支");
    genpool.branches = Some(vec![branch("mine"), branch("opp")]);
    assert!(
        !dynamic_visible(&genpool),
        "旧形状：多分支只有合计未知数，归不到某一支"
    );
    genpool.unknown_count = None;
    assert!(dynamic_visible(&genpool));
    // 逐支未知数：各支的背面牌归各支，有牌或有背面牌的支在就出
    let hidden = |label: &str, cards: Vec<CardLiteVM>, n: i64| DynamicRelatedBranchVM {
        label: label.to_owned(),
        cards,
        pool_source: None,
        unknown_count: Some(n),
    };
    genpool.branches = Some(vec![
        hidden("mine", vec![card("A", 1)], 2),
        hidden("opp", Vec::new(), 25),
    ]);
    assert!(dynamic_visible(&genpool), "两支各带自己的未知数");
    genpool.branches = Some(vec![
        hidden("mine", Vec::new(), 0),
        hidden("opp", Vec::new(), 25),
    ]);
    assert!(dynamic_visible(&genpool), "只有对手支有背面牌也出");
    genpool.unknown_count = Some(3);
    assert!(
        dynamic_visible(&genpool),
        "有逐支未知数时整块合计不再决定可见性"
    );
    genpool.branches = Some(vec![
        hidden("mine", Vec::new(), 0),
        hidden("opp", Vec::new(), 0),
    ]);
    assert!(
        !dynamic_visible(&genpool),
        "逐支都是 0 等于没给：仍是只有合计的旧形状"
    );
    assert_eq!(related_hidden_count(20, 16, 0), 4);
    assert_eq!(related_split(20, 3), (16, 0));
    assert_eq!(related_split(2, 30), (2, 14));
    assert_eq!(related_split(0, 5), (0, 5));
}

#[test]
fn has_side_blocks_follows_sections() {
    assert!(!has_side_blocks(&CardDetailVM::default()));
    let with_dynamic = |kind| CardDetailVM {
        dynamic: Some(DynamicRelatedVM {
            kind,
            ..DynamicRelatedVM::default()
        }),
        ..CardDetailVM::default()
    };
    assert!(
        !has_side_blocks(&with_dynamic(DynamicRelatedKind::Affected)),
        "无牌无未知的受影响区块不出"
    );
    assert!(
        has_side_blocks(&with_dynamic(DynamicRelatedKind::Drawpool)),
        "抽牌池空态也出"
    );
    let det = CardDetailVM {
        related: vec![card("TOKEN", 1)],
        ..CardDetailVM::default()
    };
    assert!(has_side_blocks(&det));
    let met = CardDetailVM {
        condition: Some(DynamicRelatedVM {
            kind: DynamicRelatedKind::Drawpool,
            title_key: Some("pop.conditionMet".to_owned()),
            ..DynamicRelatedVM::default()
        }),
        ..CardDetailVM::default()
    };
    assert!(
        has_side_blocks(&met),
        "Q16 条件区块单独也出，空列表 = 条件已满足"
    );
}

#[test]
fn i18n_keys_match_ts() {
    assert_eq!(
        gen_pool_heading_key(Some(PoolSource::Deck)),
        "pop.genPoolDeck"
    );
    assert_eq!(
        gen_pool_heading_key(Some(PoolSource::Discarded)),
        "pop.genPoolDiscarded"
    );
    assert_eq!(
        gen_pool_heading_key(Some(PoolSource::StartingHand)),
        "pop.genPoolStartingHand"
    );
    assert_eq!(gen_pool_heading_key(None), "pop.genPool");
    assert_eq!(
        gen_pool_empty_key(Some(PoolSource::OppDeck)),
        "pop.genPoolNeedOppDeck"
    );
    assert_eq!(
        gen_pool_empty_key(Some(PoolSource::Died)),
        "pop.genPoolDiedEmpty"
    );
    assert_eq!(
        gen_pool_empty_key(Some(PoolSource::OppDied)),
        "pop.genPoolOppDiedEmpty"
    );
    assert_eq!(
        gen_pool_empty_key(Some(PoolSource::Deck)),
        "pop.genPoolDeckEmpty"
    );
    assert_eq!(
        gen_pool_empty_key(Some(PoolSource::Hand)),
        "pop.genPoolHandEmpty"
    );
    assert_eq!(
        gen_pool_empty_key(Some(PoolSource::OppClass)),
        "pop.genPoolEmpty"
    );
    assert_eq!(
        gen_pool_empty_key(Some(PoolSource::Collectible)),
        "pop.genPoolEmpty"
    );
    assert_eq!(gen_pool_empty_key(None), "pop.genPoolEmpty");
    assert_eq!(
        oracle_pop_keys(Some(OracleKind::Mixtape)),
        OracleKeys {
            title: "pop.oracleMixtape",
            empty: "pop.oracleMixtapeEmpty",
        }
    );
    assert_eq!(
        oracle_pop_keys(Some(OracleKind::Held3)).title,
        "pop.oracleHeld"
    );
    assert_eq!(
        oracle_pop_keys(Some(OracleKind::Tess)),
        OracleKeys {
            title: "pop.oracle",
            empty: "pop.oracleEmpty",
        }
    );
    assert_eq!(oracle_pop_keys(None).empty, "pop.oracleEmpty");
}

#[test]
fn dynamic_title_key_follows_ts_chain() {
    use DynamicRelatedKind as K;
    assert_eq!(
        dynamic_title_key(K::Sideboard, Some(AffectKind::Buff), None, None),
        "pop.sideboard"
    );
    assert_eq!(
        dynamic_title_key(K::Affected, Some(AffectKind::CostReduce), None, None),
        "pop.costReduce"
    );
    assert_eq!(
        dynamic_title_key(
            K::Affected,
            Some(AffectKind::CostReduce),
            None,
            Some(PoolSource::Hand)
        ),
        "pop.costReduce",
        "减费标题本来就不分手牌 / 牌库"
    );
    assert_eq!(
        dynamic_title_key(K::Affected, Some(AffectKind::Buff), None, None),
        "pop.deckBuff"
    );
    assert_eq!(
        dynamic_title_key(
            K::Affected,
            Some(AffectKind::Buff),
            None,
            Some(PoolSource::Hand)
        ),
        "pop.handBuff",
        "手牌加成（如拼装半段的手牌池）不写成牌库牌"
    );
    assert_eq!(
        dynamic_title_key(
            K::Affected,
            Some(AffectKind::Buff),
            None,
            Some(PoolSource::Deck)
        ),
        "pop.deckBuff"
    );
    assert_eq!(
        dynamic_title_key(K::Drawpool, None, None, None),
        "pop.drawPool"
    );
    assert_eq!(
        dynamic_title_key(K::Oracle, None, Some(OracleKind::Macaw), None),
        "pop.oracleMacaw"
    );
    assert_eq!(
        dynamic_title_key(K::Affected, None, None, None),
        "pop.affected"
    );
}

/// 有效宿主 titleKey 优先；缺译回退种类标题，不把键名显示给用户。
/// 条件区块的空列表不生成牌库空态行，
/// 对此不写牌库空态文案；抽牌池分支分别成组。
#[test]
fn host_title_key_and_drawpool_branches() {
    use DynamicRelatedKind as K;
    let tr = crate::test_support::tr_locale("zh-CN");
    let mut dy = DynamicRelatedVM {
        kind: K::Drawpool,
        ..DynamicRelatedVM::default()
    };
    assert_eq!(block_title_key(tr, &dy), "pop.drawPool");
    assert_eq!(empty_key(&dy), "pop.drawPoolEmpty");
    assert_eq!(drawpool_branches(&dy), None);
    dy.title_key = Some("pop.conditionBlockers".to_owned());
    assert_eq!(block_title_key(tr, &dy), "pop.conditionBlockers");
    dy.title_key = Some("pop.notInDictionary".to_owned());
    assert_eq!(
        block_title_key(tr, &dy),
        "pop.drawPool",
        "字典里没有的键不用"
    );
    dy.title_key = Some("pop.conditionBlockers".to_owned());
    assert_eq!(empty_key(&dy), "pop.drawPoolEmpty", "空态键不随标题键变");
    assert_eq!(
        listed_empty_key(&dy, false),
        Some("pop.drawPoolEmpty"),
        "动态区块的抽牌池空了照写空态"
    );
    assert_eq!(
        listed_empty_key(&dy, true),
        None,
        "条件区块空列表不写「牌库中已无符合条件的牌」"
    );
    for key in [
        "pop.conditionMet",
        "pop.conditionSchoolThisTurn",
        "pop.conditionLastTurnMinions",
        "pop.conditionDeckSize",
        "pop.conditionStartDupes",
    ] {
        dy.title_key = Some(key.to_owned());
        assert_eq!(listed_empty_key(&dy, true), None, "{key}：只留标题");
    }
    dy.title_key = Some("pop.conditionBlockers".to_owned());
    let branch = |label: &str| DynamicRelatedBranchVM {
        label: label.to_owned(),
        cards: vec![card("A", 1)],
        pool_source: None,
        unknown_count: None,
    };
    dy.branches = Some(vec![branch("selfDraws"), branch("oppDraws")]);
    let labels: Vec<&str> = drawpool_branches(&dy)
        .unwrap_or_default()
        .iter()
        .map(|b| b.label.as_str())
        .collect();
    assert_eq!(labels, ["selfDraws", "oppDraws"]);
    dy.branches = Some(Vec::new());
    assert_eq!(drawpool_branches(&dy), None, "空分支表按无分支画");
    let genpool = DynamicRelatedVM {
        kind: K::Genpool,
        branches: Some(vec![branch("mine")]),
        ..DynamicRelatedVM::default()
    };
    assert_eq!(drawpool_branches(&genpool), None, "生成池分支走浏览器页签");
    let oracle = DynamicRelatedVM {
        kind: K::Oracle,
        title_key: Some("pop.conditionBlockers".to_owned()),
        ..DynamicRelatedVM::default()
    };
    assert_eq!(empty_key(&oracle), "pop.oracleEmpty");
}

/// 机制筛选 chip：有 `marker.*` 文案的显示文案，三种生成池专用机制走各自的键，字典里没有的机制不出 chip。
#[test]
fn mech_chip_labels_never_show_raw_keys() {
    let tr = crate::test_support::tr_locale("zh-CN");
    assert_eq!(mech_label(tr, "TAUNT").as_deref(), Some("嘲讽"));
    assert_eq!(mech_label(tr, "OBJECTIVE").as_deref(), Some("持续法术"));
    assert_eq!(
        mech_label(tr, "PALADIN_AURA").as_deref(),
        Some("圣骑士光环")
    );
    assert_eq!(mech_label(tr, "OLD_GOD").as_deref(), Some("古神"));
    assert_eq!(mech_label(tr, "AURA"), None, "未映射的机制不出");
    assert_eq!(mech_label(tr, ""), None);
}

/// 详情回包连同原树一起交回（同卡刷新按原树判断内容有没有变）；`null` 回包没有详情也没有树。
#[test]
fn detail_reply_keeps_the_wire_tree() {
    let wire = serde_json::json!({
        "card": {"cardId": "A", "name": "A", "cost": 1}, "parents": [], "related": [],
        "dynamic": {"kind": "genpool", "cards": [], "unknownCount": 2}
    });
    let (det, tree) = detail_with_tree(&wire).expect("合法详情").expect("有详情");
    assert_eq!(tree, wire);
    assert_eq!(det.dynamic.and_then(|d| d.unknown_count), Some(2));
    assert!(detail_with_tree(&serde_json::Value::Null)
        .expect("null 合法")
        .is_none());
    assert!(detail_with_tree(&serde_json::json!({"ok": false})).is_err());
}

#[test]
fn pinned_hint_splits_on_middle_dot() {
    assert_eq!(
        split_pinned_hint("已固定 · Ctrl 或点击取消"),
        ("已固定".to_owned(), Some("Ctrl 或点击取消".to_owned()))
    );
    assert_eq!(split_pinned_hint("Pinned"), ("Pinned".to_owned(), None));
    assert_eq!(
        split_pinned_hint("a · b · c"),
        ("a".to_owned(), Some("b · c".to_owned()))
    );
}

#[test]
fn parse_int_prefix_like_js_parse_int() {
    assert_eq!(parse_int_prefix(None), 0);
    assert_eq!(parse_int_prefix(Some("2")), 2);
    assert_eq!(parse_int_prefix(Some(" 3x")), 3);
    assert_eq!(parse_int_prefix(Some("abc")), 0);
    assert_eq!(parse_int_prefix(Some("-1")), -1);
    assert_eq!(parse_int_prefix(Some("")), 0);
}

/// 卡图全失败时，未知费用（问号或空串）只显示卡名，已知费用保留费用前缀。
#[test]
fn pop_fallback_text_omits_unknown_cost() {
    assert_eq!(pop_fallback_text("?", "阿塔尼斯"), "阿塔尼斯");
    assert_eq!(pop_fallback_text("", "阿塔尼斯"), "阿塔尼斯");
    assert_eq!(pop_fallback_text("3", "火球术"), "3 火球术");
    assert_eq!(pop_fallback_text("0", "幸运币"), "0 幸运币");
}

#[test]
fn pop_class_states() {
    assert_eq!(pop_class(false, true, true), "hidden");
    assert_eq!(pop_class(true, false, false), "");
    assert_eq!(pop_class(true, true, false), "is-pinned");
    assert_eq!(pop_class(true, true, true), "is-pinned has-related");
}

#[test]
fn key_or_raw_falls_back_to_raw() {
    assert_eq!(
        key_or_raw("pop.pool_foo".to_owned(), "pop.pool_foo", "foo"),
        "foo"
    );
    assert_eq!(
        key_or_raw("法术".to_owned(), "pop.pool_SPELL", "SPELL"),
        "法术"
    );
}

#[test]
fn attr_value_safe_rejects_selector_breakers() {
    assert!(attr_value_safe("CS2_029"));
    assert!(attr_value_safe("BG-001"));
    assert!(!attr_value_safe(""));
    assert!(!attr_value_safe("a\"]"));
    assert!(!attr_value_safe("a b"));
}

/// pool_types 的二分插入与 pool_mech_chips 的稳定插入排序，分别与参考算法
/// `BTreeSet` 收集 / `sort_by_key(Reverse)` 逐项相同（含空串、重复、非 ASCII、同数并列、超过 8 种不截断）。
#[test]
fn pool_types_and_mech_chips_match_btreeset_and_stable_sort() {
    fn old_types(cards: &[CardLiteVM]) -> Vec<String> {
        cards
            .iter()
            .filter_map(|c| c.card_type.clone().filter(|t| !t.is_empty()))
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect()
    }
    fn old_mech(cards: &[CardLiteVM]) -> Vec<(String, usize)> {
        let mut counts: Vec<(String, usize)> = Vec::new();
        for mech in cards.iter().filter_map(|c| c.mechanics.as_ref()).flatten() {
            match counts.iter_mut().find(|(k, _)| k == mech) {
                Some((_, n)) => *n += 1,
                None => counts.push((mech.clone(), 1)),
            }
        }
        counts.sort_by_key(|a| std::cmp::Reverse(a.1));
        counts
    }
    let types = [
        "SPELL", "MINION", "", "WEAPON", "MINION", "HERO", "LOCATION", "Spell", "随从", "SPELL",
        "A", "",
    ];
    let mechs: [&[&str]; 9] = [
        &["TAUNT", "DAMAGE"],
        &["BATTLECRY"],
        &["DEATHRATTLE", "TAUNT", "RUSH"],
        &[],
        &["A", "B", "C", "D", "E", "F", "G", "H", "I", "J"],
        &["RUSH", "BATTLECRY", "RUSH"],
        &["J", "I"],
        &["DAMAGE"],
        &["战吼"],
    ];
    for n in 0..=types.len() {
        let cards: Vec<CardLiteVM> = (0..n)
            .map(|i| {
                let mut c = card(&format!("C{i}"), 0);
                c.card_type = (i % 5 != 4).then(|| types[i].to_owned());
                c.mechanics = (i % 4 != 3).then(|| {
                    mechs[i % mechs.len()]
                        .iter()
                        .map(|m| (*m).to_owned())
                        .collect()
                });
                c
            })
            .collect();
        assert_eq!(pool_types(&cards), old_types(&cards), "前 {n} 张");
        assert_eq!(pool_mech_chips(&cards), old_mech(&cards), "前 {n} 张");
    }
}

#[test]
fn pool_filter_and_chips() {
    let mut fireball = card("CS2_029", 4);
    fireball.name = "Fireball".to_owned();
    fireball.card_type = Some("SPELL".to_owned());
    fireball.mechanics = Some(vec!["DAMAGE".to_owned()]);
    let mut yeti = card("CS2_182", 4);
    yeti.card_type = Some("MINION".to_owned());
    yeti.attack = Some(4);
    yeti.health = Some(5);
    let mut giant = card("EX1_620", 20);
    giant.card_type = Some("MINION".to_owned());
    giant.attack = Some(8);
    giant.health = Some(8);
    giant.mechanics = Some(vec!["TAUNT".to_owned(), "DAMAGE".to_owned()]);
    let mut wisp = card("CS2_231", -1);
    wisp.card_type = Some("MINION".to_owned());
    wisp.attack = Some(1);
    wisp.health = Some(1);
    wisp.mechanics = Some(vec!["TAUNT".to_owned()]);
    let cards = vec![fireball, yeti, giant, wisp];

    assert_eq!(
        pool_cost_chips(&cards),
        vec![
            ("0".to_owned(), 1),
            ("4".to_owned(), 2),
            ("20".to_owned(), 1)
        ]
    );
    assert_eq!(
        pool_types(&cards),
        vec!["MINION".to_owned(), "SPELL".to_owned()]
    );
    assert_eq!(
        pool_stat_chips(&cards, |c| c.attack),
        Some((vec![1, 4], true))
    );
    let repeated = [Some(3), Some(3), None].map(|attack| CardLiteVM {
        attack,
        ..CardLiteVM::default()
    });
    assert_eq!(pool_stat_chips(&repeated, |c| c.attack), None);
    // 同数（2 次）保持首次出现顺序：DAMAGE 先于 TAUNT
    assert_eq!(
        pool_mech_chips(&cards),
        vec![("DAMAGE".to_owned(), 2), ("TAUNT".to_owned(), 2)]
    );

    let ids = |f: &PoolFilter| -> Vec<String> {
        pool_filter(&cards, f)
            .into_iter()
            .map(|c| c.card_id.clone())
            .collect()
    };
    assert_eq!(ids(&PoolFilter::default()).len(), 4);
    let by_cost = PoolFilter {
        cost: Some("4".to_owned()),
        ..PoolFilter::default()
    };
    assert_eq!(
        ids(&by_cost),
        vec!["CS2_029".to_owned(), "CS2_182".to_owned()]
    );
    let by_cost_zero = PoolFilter {
        cost: Some("0".to_owned()),
        ..PoolFilter::default()
    };
    assert_eq!(ids(&by_cost_zero), vec!["CS2_231".to_owned()]);
    let big = PoolFilter {
        atk: Some("6+".to_owned()),
        mech: Some("TAUNT".to_owned()),
        ..PoolFilter::default()
    };
    assert_eq!(ids(&big), vec!["EX1_620".to_owned()]);
    let spell_query = PoolFilter {
        query: "fire".to_owned(),
        kind: Some("SPELL".to_owned()),
        ..PoolFilter::default()
    };
    assert_eq!(ids(&spell_query), vec!["CS2_029".to_owned()]);
}

#[test]
fn pool_data_prefers_branches() {
    let root = PoolData {
        detail: Arc::new(CardDetailVM {
            dynamic: Some(DynamicRelatedVM {
                cards: vec![card("A", 1)],
                pool_source: Some(PoolSource::Hand),
                unknown_count: Some(2),
                ..DynamicRelatedVM::default()
            }),
            ..CardDetailVM::default()
        }),
        part: None,
    };
    assert_eq!(root.active(3).0.len(), 1);
    assert_eq!(root.active(3).1, Some(PoolSource::Hand));
    assert_eq!(root.backs(0), Some(2));
    assert_eq!(root.backs(3), Some(2), "无分支：取整块，页签下标无关");
    assert!(root.has_backs());
    let branched = PoolData {
        detail: Arc::new(CardDetailVM {
            dynamic: Some(DynamicRelatedVM {
                branches: Some(vec![DynamicRelatedBranchVM {
                    label: "mine".to_owned(),
                    cards: vec![card("B", 2), card("C", 3)],
                    pool_source: Some(PoolSource::Died),
                    unknown_count: None,
                }]),
                cards: vec![card("A", 1)],
                pool_source: Some(PoolSource::Hand),
                ..DynamicRelatedVM::default()
            }),
            ..CardDetailVM::default()
        }),
        part: None,
    };
    assert_eq!(branched.active(0).0.len(), 2);
    assert_eq!(branched.active(0).1, Some(PoolSource::Died));
    assert!(branched.active(1).0.is_empty());
    assert_eq!(branched.active(1).1, None);
    assert_eq!(branched.backs(0), None, "宿主没给未知数就没有背面牌");
    assert!(!branched.has_backs());
    let mut marked = branched.clone();
    let dy = Arc::make_mut(&mut marked.detail).dynamic.as_mut().unwrap();
    dy.unknown_count = Some(3);
    assert_eq!(
        marked.backs(0),
        Some(3),
        "单支只给了整块合计的旧形状照整块判"
    );
    let dy = Arc::make_mut(&mut marked.detail).dynamic.as_mut().unwrap();
    dy.unknown_count = Some(0);
    assert_eq!(marked.backs(0), None, "0 张不画背面牌");
    // 多分支：背面牌各归各的页签；页签越界没有
    let two = PoolData {
        detail: Arc::new(CardDetailVM {
            dynamic: Some(DynamicRelatedVM {
                branches: Some(vec![
                    DynamicRelatedBranchVM {
                        label: "mine".to_owned(),
                        cards: vec![card("B", 2)],
                        pool_source: Some(PoolSource::Deck),
                        unknown_count: Some(2),
                    },
                    DynamicRelatedBranchVM {
                        label: "opp".to_owned(),
                        cards: Vec::new(),
                        pool_source: Some(PoolSource::OppDeck),
                        unknown_count: Some(25),
                    },
                ]),
                cards: vec![card("B", 2)],
                pool_source: Some(PoolSource::Deck),
                ..DynamicRelatedVM::default()
            }),
            ..CardDetailVM::default()
        }),
        part: None,
    };
    assert_eq!(two.backs(0), Some(2), "我方页签只画我方牌库的背面牌");
    assert_eq!(two.backs(1), Some(25), "对手页签画对手牌库的");
    assert_eq!(two.backs(2), None);
    assert!(two.has_backs());
    let encoded = serde_json::to_value(&*two.detail).unwrap();
    assert_eq!(
        encoded["dynamic"]["branches"][1]["unknownCount"],
        serde_json::json!(25),
        "分支的未知数以 unknownCount 上线"
    );
    assert_eq!(
        Some(&*two.detail),
        crate::tree_de::card_detail(&encoded).unwrap().as_ref(),
        "分支的 unknownCount 经树解码不丢"
    );
    Arc::make_mut(&mut marked.detail).dynamic_parts = Some(
        [root.dynamic().unwrap(), marked.dynamic().unwrap()]
            .into_iter()
            .enumerate()
            .map(|(index, dynamic)| hm_contract::types::CardDynamicPartVM {
                source: card("half", 1),
                half: (index + 1) as u8,
                label: ["part".into(), "半段".into()],
                dynamic: dynamic.clone(),
            })
            .collect(),
    );
    let encoded = serde_json::to_value(&*marked.detail).unwrap();
    let decoded = crate::tree_de::card_detail(&encoded).unwrap();
    assert_eq!(
        Some(&*marked.detail),
        decoded.as_ref(),
        "dynamic parts must survive the Value decoder"
    );
    for (part, expected) in [(0, Some(2)), (1, None)] {
        marked.part = Some(part);
        assert_eq!(marked.backs(0), expected, "半段各读自己的未知数");
    }
    marked.part = Some(2);
    assert!(marked.backs(0).is_none());
}
