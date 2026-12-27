#[path = "../../hm-contract/tests/support/locales.rs"]
mod shared_locales;

use super::*;
use hm_contract::types::{OppHandCardVM, OppSummonedVM, PossibleCardVM, SideboardGroupVM};
use serde_json::json;

const ZH: &[(&str, &str)] = &[
    ("meta.wr", "胜率 {wr}%"),
    ("meta.sampleTag", "示例数据（非实时统计）"),
    (
        "meta.cloudSource",
        "{source} · {format} · {rank} · {time}{slice}{updated}{fetched}",
    ),
    (
        "meta.cloudSourceArchetype",
        "{source} · {archetype}（命中 {matched} 张）{slice} · {format} · {rank} · {time}{updated}{fetched}",
    ),
    ("meta.cloudSlicePlay", "先手"),
    ("meta.cloudSliceCoin", "后手"),
    ("meta.cloudSliceVs", "vs {class}"),
    ("meta.sourceUpdated", "源更新 {t}"),
    ("meta.sourceFetched", "抓取 {t}"),
    ("class.MAGE", "法师"),
    ("ft.FT_STANDARD", "标准"),
    ("slice.legend-diamond", "传说-钻石"),
    ("slice.past-seven", "过去 7 天"),
    ("overlay.deckKnown.dredge", "挖掘"),
    ("overlay.deckKnown.reveal", "被揭示"),
    ("overlay.deckKnown.copied", "复制"),
    ("overlay.deckPosTop", "牌库顶"),
    ("overlay.deckPosBottom", "牌库底"),
    ("overlay.deckPosNth", "第 {n} 张"),
    ("overlay.oppHandStart", "起手"),
    ("overlay.turn", "回合 {n}"),
    ("session.today", "今日 {w}-{l}"),
    ("session.todayBg", "今日战棋 {avg} · 前四 {rate}"),
    ("session.todayDuo", "今日 Duo {avg} · 前二 {rate}"),
    ("session.todayBgAvg", "今日战棋 {avg}"),
    ("session.todayBgRate", "今日战棋 · 前四 {rate}"),
    ("session.todayBgLabel", "今日战棋"),
    ("session.todayDuoAvg", "今日 Duo {avg}"),
    ("counter.think", "思考 {my} / {opp}"),
];

/// 测试用渲染（`UiText` 文档的规则，中文无复数变体）：`parts` → 以 `sep` 连接；`key` → 查字典（缺键走 `fallback`、
/// 再缺写键名）并按 `vars` 插值；`raw` 原样；本地化时间写成 `<time:N>`。
fn render(text: &UiText) -> String {
    if let Some(parts) = &text.parts {
        let sep = text.sep.clone().unwrap_or_default();
        return parts.iter().map(render).collect::<Vec<_>>().join(&sep);
    }
    if let Some(key) = &text.key {
        let Some((_, template)) = ZH.iter().find(|(k, _)| *k == key.as_str()) else {
            return text.fallback.as_deref().map_or_else(|| key.clone(), render);
        };
        let mut out = String::from(*template);
        for (name, value) in text.vars.iter().flatten() {
            out = out.replace(&format!("{{{name}}}"), &render(value));
        }
        if let Some(n) = text.plural {
            out = out.replace("{n}", &n.to_string());
        }
        return out;
    }
    if let Some(raw) = &text.raw {
        return raw.clone();
    }
    text.num.map(|n| format!("<time:{n}>")).unwrap_or_default()
}

fn near(actual: f64, expected: f64) {
    assert!(
        (actual - expected).abs() < 1e-9,
        "期望 {expected}，实际 {actual}"
    );
}

fn card(id: &str, remaining: i64) -> CardVM {
    CardVM {
        card_id: id.to_string(),
        name: id.to_string(),
        initial: 2,
        remaining,
        ..CardVM::default()
    }
}

fn deck_of(cards: Vec<CardVM>) -> DeckVM {
    let total_remaining = cards.iter().map(|c| c.remaining).sum();
    DeckVM {
        cards,
        total_remaining,
        ..DeckVM::default()
    }
}

/// 天梯对局中、回合 3。
fn state_with(deck: DeckVM) -> AppState {
    AppState {
        game: GameVM {
            in_game: true,
            turn: 3,
            my_turn: true,
            game_type: Some("GT_RANKED".to_string()),
            ..GameVM::default()
        },
        deck: Some(deck),
        ..AppState::default()
    }
}

/// 概率列开、灰显档（出厂两项）；胶囊两项关，免得面板级 VM 干扰逐行断言。
fn odds_on() -> DeckPanelSettings {
    DeckPanelSettings {
        draw_odds: true,
        show_drawn: true,
        ..DeckPanelSettings::default()
    }
}

fn attached(mut state: AppState, settings: DeckPanelSettings) -> AppState {
    attach_deck_panel(&mut state, settings, &MetaTables::default());
    state
}

fn deck(state: &AppState) -> &DeckVM {
    state.deck.as_ref().expect("卡组")
}

fn pcts(odds: &DrawOddsVM) -> (String, Vec<(i64, String)>) {
    (
        odds.pct.clone(),
        odds.within
            .iter()
            .map(|w| (w.draws, w.pct.clone()))
            .collect(),
    )
}

/// 下一抽概率为 k/N；牌库空或已抽光时为 0。
#[test]
fn next_draw_chance_is_k_over_n_never_nan() {
    near(next_draw_chance(2, 30), 2.0 / 30.0);
    near(next_draw_chance(1, 3), 1.0 / 3.0);
    near(next_draw_chance(3, 3), 1.0);
    near(next_draw_chance(0, 30), 0.0);
    near(next_draw_chance(2, 0), 0.0);
    near(next_draw_chance(-1, 30), 0.0);
    // 份数比牌库还多（模型出偏差）夹到 1，不许给出 >100% 的概率
    near(next_draw_chance(5, 3), 1.0);
}

/// 若干抽内概率使用超几何公式，逐项与手算值比较。
#[test]
fn draw_within_chance_matches_hand_computed_values() {
    near(draw_within_chance(2, 30, 1), 2.0 / 30.0);
    near(
        draw_within_chance(2, 30, 2),
        1.0 - (28.0 / 30.0) * (27.0 / 29.0),
    );
    near(
        draw_within_chance(2, 30, 3),
        1.0 - (28.0 / 30.0) * (27.0 / 29.0) * (26.0 / 28.0),
    );
    near(draw_within_chance(1, 3, 3), 1.0);
    near(draw_within_chance(2, 3, 2), 1.0);
    near(draw_within_chance(2, 30, 0), 0.0);
    near(draw_within_chance(0, 30, 3), 0.0);
    near(draw_within_chance(2, 0, 3), 0.0);
    let mut prev = 0.0;
    for d in 1..=10 {
        let now = draw_within_chance(2, 30, d);
        assert!(now >= prev, "第 {d} 抽的累计概率反而变小了");
        prev = now;
    }
}

/// 概率按一位小数百分比显示，并限制在 0–100。
#[test]
fn format_draw_pct_is_one_decimal_and_clamped() {
    assert_eq!(format_draw_pct(2.0 / 3.0), "66.7%");
    assert_eq!(format_draw_pct(1.0 / 3.0), "33.3%");
    assert_eq!(format_draw_pct(0.0), "0.0%");
    assert_eq!(format_draw_pct(1.0), "100.0%");
    assert_eq!(format_draw_pct(1.5), "100.0%");
    assert_eq!(format_draw_pct(-0.2), "0.0%");
    assert_eq!(format_draw_pct(f64::NAN), "", "NaN 不许上屏");
}

/// 抽光的牌不提供概率，保留空格而非 0.0%。
#[test]
fn draw_odds_blank_when_depleted() {
    assert_eq!(draw_odds_vm(0, 30), None);
    assert_eq!(draw_odds_vm(2, 0), None);
    let odds = draw_odds_vm(2, 30).expect("还有两张");
    assert_eq!(odds.pct, format_draw_pct(2.0 / 30.0));
    assert_eq!(
        odds.within.iter().map(|w| w.draws).collect::<Vec<_>>(),
        DRAW_WITHIN_STEPS.to_vec()
    );
    assert_eq!(
        odds.within[0].pct,
        format_draw_pct(draw_within_chance(2, 30, 2))
    );
    assert_eq!(
        odds.within[1].pct,
        format_draw_pct(draw_within_chance(2, 30, 3))
    );
}

/// 已抽牌的灰显保留、隐藏与概率列规则。
#[test]
fn main_list_dims_or_hides_drawn_rows_and_gives_next_draw_odds() {
    let cards = || vec![card("A", 2), card("B", 0), card("C", 1)];
    // ① 灰显档：三行都在，抽光那行 depleted
    let s = attached(state_with(deck_of(cards())), odds_on());
    let d = deck(&s);
    let dimmed: Vec<(Option<bool>, Option<bool>)> =
        d.cards.iter().map(|c| (c.hidden, c.depleted)).collect();
    assert_eq!(dimmed, vec![(None, None), (None, Some(true)), (None, None)]);
    // ③ 牌库 3 张、A 剩 2 → 66.7%；C 33.3%；抽光的不写概率
    let a = d.cards[0].draw_odds.as_ref().expect("A 有概率");
    // ④ 悬停的 2 / 3 抽内累计：非 A 只有 1 张，两抽必中
    assert_eq!(
        pcts(a),
        (
            "66.7%".to_string(),
            vec![(2, "100.0%".to_string()), (3, "100.0%".to_string())]
        )
    );
    assert_eq!(
        d.cards[2].draw_odds.as_ref().map(|o| o.pct.as_str()),
        Some("33.3%")
    );
    assert_eq!(d.cards[1].draw_odds, None);
    assert_eq!(d.odds_column, Some(true));
    // ② 隐藏档：只留牌库里还有的
    let hide = DeckPanelSettings {
        show_drawn: false,
        ..odds_on()
    };
    let s = attached(state_with(deck_of(cards())), hide);
    let shown: Vec<&str> = deck(&s)
        .cards
        .iter()
        .filter(|c| c.hidden != Some(true))
        .map(|c| c.card_id.as_str())
        .collect();
    assert_eq!(shown, vec!["A", "C"]);
    assert_eq!(deck(&s).cards[1].depleted, None, "不进列表的行不必灰显");
    // ⑤ 概率列可关：整列不造（没有概率、列开关缺省）
    let off = DeckPanelSettings {
        draw_odds: false,
        ..odds_on()
    };
    let s = attached(state_with(deck_of(cards())), off);
    assert!(deck(&s).cards.iter().all(|c| c.draw_odds.is_none()));
    assert_eq!(deck(&s).odds_column, None);
}

/// overlayDeckDom ⑧：模型已污染 → 不给概率、抽光的不压暗、出污染告警。
#[test]
fn tainted_deck_drops_odds_and_dimming_and_raises_alert() {
    let mut d = deck_of(vec![card("A", 2), card("B", 0), card("C", 1)]);
    d.model_tainted = Some(true);
    let s = attached(state_with(d), odds_on());
    let d = deck(&s);
    assert!(d
        .cards
        .iter()
        .all(|c| c.draw_odds.is_none() && c.depleted.is_none()));
    assert_eq!(d.odds_column, None);
    let panel = s.deck_panel.as_ref().expect("面板 VM 恒给");
    assert_eq!(
        panel.alerts,
        vec![PanelAlertVM {
            tone: StatusTone::Warn,
            text: UiText::key("overlay.deckModelTainted"),
        }]
    );
}

/// 备牌组抽光后灰显，不读取污染状态或显示概率。
#[test]
fn sideboard_rows_dim_when_spent() {
    let mut d = deck_of(vec![card("A", 1)]);
    d.sideboards = vec![SideboardGroupVM {
        owner_card_id: "ETC_080".to_string(),
        owner_name: "乐队经理".to_string(),
        cards: vec![card("S1", 1), card("S2", 0)],
    }];
    let s = attached(state_with(d), odds_on());
    let sb = &deck(&s).sideboards[0].cards;
    assert_eq!((sb[0].depleted, sb[1].depleted), (None, Some(true)));
    assert!(sb.iter().all(|c| c.draw_odds.is_none()));
}

/// 牌库已知顶底牌始终给来源，位置已知时才给位置。
#[test]
fn deck_known_rows_carry_source_and_position_texts() {
    let known =
        |id: &str, source: DeckKnownSource, position: Option<DeckPosition>| DeckKnownCardVM {
            card_id: id.to_string(),
            source,
            position,
            ..DeckKnownCardVM::default()
        };
    let mut d = deck_of(vec![card("A", 2)]);
    d.top_known = vec![
        known(
            "T1",
            DeckKnownSource::Dredge,
            Some(DeckPosition::Named(DeckPositionNamed::Top)),
        ),
        known("T2", DeckKnownSource::Reveal, None),
    ];
    d.bottom_known = vec![known(
        "B1",
        DeckKnownSource::Dredge,
        Some(DeckPosition::Named(DeckPositionNamed::Bottom)),
    )];
    let mut state = state_with(d);
    state.opp.deck_known = vec![known(
        "O1",
        DeckKnownSource::Copied,
        Some(DeckPosition::Index(3)),
    )];
    let s = attached(state, odds_on());
    let texts = |c: &DeckKnownCardVM| {
        (
            c.source_text.as_ref().map(render),
            c.position_text.as_ref().map(render),
        )
    };
    let d = deck(&s);
    assert_eq!(
        texts(&d.top_known[0]),
        (Some("挖掘".to_string()), Some("牌库顶".to_string()))
    );
    assert_eq!(texts(&d.top_known[1]), (Some("被揭示".to_string()), None));
    assert_eq!(
        texts(&d.bottom_known[0]),
        (Some("挖掘".to_string()), Some("牌库底".to_string()))
    );
    assert_eq!(
        texts(&s.opp.deck_known[0]),
        (Some("复制".to_string()), Some("第 3 张".to_string()))
    );
}

/// 对手已生成牌与我方剩余牌库的双向联动键。
#[test]
fn link_keys_in_both_directions() {
    let opp = OppVM {
        hand: vec![
            OppHandCardVM {
                origin: OppHandOrigin::Drawn,
                card_id: Some("CS2_029".to_string()),
                ..OppHandCardVM::default()
            },
            OppHandCardVM {
                origin: OppHandOrigin::Created,
                creator_card_id: Some("CORE_NEW1_031".to_string()),
                possible_cards: Some(vec![PossibleCardVM {
                    card_id: "VAN_NEW1_034".to_string(),
                    ..PossibleCardVM::default()
                }]),
                ..OppHandCardVM::default()
            },
        ],
        summoned: vec![OppSummonedVM {
            card_id: "TOK1".to_string(),
            creator_card_id: Some("SRC1".to_string()),
            ..OppSummonedVM::default()
        }],
        ..OppVM::default()
    };
    let keys = opp_created_link_keys(&opp);
    let mut sorted: Vec<&str> = keys.iter().map(String::as_str).collect();
    sorted.sort_unstable();
    assert_eq!(sorted, vec!["NEW1_031", "NEW1_034", "SRC1", "TOK1"]);
    assert_eq!(
        remaining_deck_link_keys(&[card("CORE_NEW1_034", 1), card("X", 0)]),
        vec!["NEW1_034".to_string()]
    );
    assert!(linked_to("VAN_NEW1_034", &keys));
    assert!(!linked_to("CS2_029", &keys));

    // overlayFp：生成的手牌本体、召唤区本体与可能牌都算；起手牌不算；空 id 不联动
    let opp = OppVM {
        hand: vec![
            OppHandCardVM {
                origin: OppHandOrigin::Created,
                card_id: Some("CORE_A".to_string()),
                ..OppHandCardVM::default()
            },
            OppHandCardVM {
                origin: OppHandOrigin::Start,
                card_id: Some("B".to_string()),
                ..OppHandCardVM::default()
            },
        ],
        summoned: vec![OppSummonedVM {
            card_id: "VAN_C".to_string(),
            possible_cards: Some(vec![PossibleCardVM {
                card_id: "D".to_string(),
                ..PossibleCardVM::default()
            }]),
            ..OppSummonedVM::default()
        }],
        ..OppVM::default()
    };
    let keys = opp_created_link_keys(&opp);
    let mut sorted: Vec<&str> = keys.iter().map(String::as_str).collect();
    sorted.sort_unstable();
    assert_eq!(sorted, vec!["A", "C", "D"]);
    assert!(linked_to("CORE_A", &keys) && linked_to("D", &keys));
    assert!(!linked_to("B", &keys) && !linked_to("", &keys));

    // 帧上：我方还有剩余的行才挂联动；联动键按主列表顺序、只收还有剩余的
    let mut state = state_with(deck_of(vec![card("CORE_D", 1), card("A", 0), card("E", 1)]));
    state.opp = opp;
    let s = attached(state, odds_on());
    let d = deck(&s);
    let linked: Vec<Option<bool>> = d.cards.iter().map(|c| c.linked).collect();
    assert_eq!(linked, vec![Some(true), None, None]);
    assert_eq!(d.link_keys, Some(vec!["D".to_string(), "E".to_string()]));
    let empty = attached(state_with(deck_of(vec![card("A", 0)])), odds_on());
    assert_eq!(deck(&empty).link_keys, None, "没有剩余牌时缺省");
}

fn arena_meta() -> (Value, Value) {
    (
        json!({
            "CS2_029": { "wr": 58, "wrN": 5000, "wrReliable": true, "mullKeep": 40 },
            "CS2_033": { "wrN": 40, "wrReliable": false, "mullKeep": 30 },
            "EX1_277": { "wrReliable": false },
        }),
        json!({
            "CS2_029": { "wr": "local", "mullKeep": "cloud" },
            "CS2_033": { "mullKeep": "cloud" },
            "EX1_277": {},
        }),
    )
}

fn line_of(state: &AppState, i: usize) -> Option<(String, Option<MetaNoteKind>, Option<i64>)> {
    deck(state).cards[i]
        .meta
        .as_ref()
        .map(|m| (render(&m.line), m.note, m.sample_n))
}

/// 没有胜率的牌（竞技场表外 / 样本不足）不写胜率行，竞技场与构筑对局一样；外加 `metaOf` 的多键回查
///（`CORE_CS2_029` 命中表里的 `CS2_029`）。
#[test]
fn meta_rows_use_multi_key_lookup_and_skip_cards_without_wr() {
    let (stats, sources) = arena_meta();
    let meta = MetaTables {
        stats: Some(&stats),
        sources: Some(&sources),
        ..MetaTables::default()
    };
    let cards = || {
        deck_of(vec![
            card("CORE_CS2_029", 1),
            card("CS2_033", 1),
            card("EX1_277", 1),
        ])
    };
    let mut arena = state_with(cards());
    arena.game.game_type = Some("GT_ARENA".to_string());
    attach_deck_panel(&mut arena, odds_on(), &meta);
    assert_eq!(
        line_of(&arena, 0),
        Some(("胜率 58%".to_string(), None, Some(5000)))
    );
    assert_eq!(line_of(&arena, 1), None, "样本不足、没有胜率");
    assert_eq!(line_of(&arena, 2), None, "表外");
    assert_eq!(deck(&arena).meta_notes, None, "local 来源不挂注记");

    let mut ranked = state_with(cards());
    attach_deck_panel(&mut ranked, odds_on(), &meta);
    assert_eq!(line_of(&ranked, 1), None);
    assert_eq!(line_of(&ranked, 2), None);

    // 概率列关着：胜率行没有出口（悬停挂在 pct 格上），不下发
    let mut off = state_with(cards());
    let no_odds = DeckPanelSettings {
        draw_odds: false,
        ..odds_on()
    };
    attach_deck_panel(&mut off, no_odds, &meta);
    assert!(deck(&off).cards.iter().all(|c| c.meta.is_none()));
}

fn constructed_cloud(aggregate: bool) -> Value {
    json!({
        "constructed": {
            "source": "Firestone",
            "format": "standard",
            "rank": "legend-diamond",
            "time": "past-seven",
            "updatedAt": 1_700_000_000_000_i64,
            "aggregate": aggregate,
            "archetypeName": "Tempo Mage",
            "matchedCards": 12,
            "coinPlay": "coin",
            "opponentClass": "mage",
        }
    })
}

/// `metaSampleSuffix` 的四支：示例数据（来源标 sample，或来源缺省而整表是示例）、云统计带切片、云统计不带切片
///（`wrSliced=false`）、云统计来源但没有构筑摘要时不挂；来源句整帧只下发一次。
#[test]
fn meta_notes_cover_sample_and_cloud_slices() {
    // 来源缺省 + 整表是示例数据
    let stats = json!({ "A": { "wr": 50 } });
    let sample = MetaTables {
        stats: Some(&stats),
        sample: true,
        ..MetaTables::default()
    };
    let mut s = state_with(deck_of(vec![card("A", 1)]));
    attach_deck_panel(&mut s, odds_on(), &sample);
    assert_eq!(line_of(&s, 0).and_then(|l| l.1), Some(MetaNoteKind::Sample));
    let notes = deck(&s).meta_notes.as_ref().expect("有行引用");
    assert_eq!(
        notes.sample.as_ref().map(render).as_deref(),
        Some("示例数据（非实时统计）")
    );
    assert_eq!(
        (notes.cloud.as_ref(), notes.cloud_unsliced.as_ref()),
        (None, None)
    );

    // 云统计：A 不切片、B 切片；`metaSourceOf` 跳过空值接着找下一个键
    let stats = json!({ "A": { "wr": 51.5, "wrSliced": false }, "B": { "wr": 49 } });
    let sources = json!({ "A": { "wr": "cloud" }, "CORE_B": null, "B": { "wr": "cloud" } });
    let cloud = constructed_cloud(true);
    let meta = MetaTables {
        stats: Some(&stats),
        sources: Some(&sources),
        cloud: Some(&cloud),
        ..MetaTables::default()
    };
    let mut s = state_with(deck_of(vec![card("A", 1), card("CORE_B", 1)]));
    attach_deck_panel(&mut s, odds_on(), &meta);
    assert_eq!(
        line_of(&s, 0),
        Some((
            "胜率 51.5%".to_string(),
            Some(MetaNoteKind::CloudUnsliced),
            None
        ))
    );
    assert_eq!(line_of(&s, 1).and_then(|l| l.1), Some(MetaNoteKind::Cloud));
    let notes = deck(&s).meta_notes.as_ref().expect("有行引用");
    assert_eq!(notes.sample, None);
    assert_eq!(
        notes.cloud.as_ref().map(render).as_deref(),
        Some("Firestone · 标准 · 传说-钻石 · 过去 7 天 · 后手 · vs 法师 · 源更新 <time:1700000000000>")
    );
    assert_eq!(
        notes.cloud_unsliced.as_ref().map(render).as_deref(),
        Some("Firestone · 标准 · 传说-钻石 · 过去 7 天 · 源更新 <time:1700000000000>")
    );

    // 云统计来源但云统计关着（没有构筑摘要）：不挂注记
    let no_cloud = MetaTables {
        cloud: None,
        ..meta
    };
    let mut s = state_with(deck_of(vec![card("A", 1)]));
    attach_deck_panel(&mut s, odds_on(), &no_cloud);
    assert_eq!(line_of(&s, 0).and_then(|l| l.1), None);
    assert_eq!(deck(&s).meta_notes, None);
}

/// 命中单一原型（非聚合表）时来源句说原型与命中张数（`fmtPlural('meta.cloudSourceArchetype', matched, …)`）；
/// 源更新 / 抓取时间各自缺省（或为 0）时整段不写，格式 / 切片表外原样。
#[test]
fn cloud_source_text_names_the_archetype() {
    let src: CloudConstructedVM =
        serde_json::from_value(constructed_cloud(false)["constructed"].clone()).expect("构筑摘要");
    let text = cloud_source_text(&src, true);
    assert_eq!(text.key.as_deref(), Some("meta.cloudSourceArchetype"));
    assert_eq!(text.plural, Some(12));
    assert_eq!(
        render(&text),
        "Firestone · Tempo Mage（命中 12 张） · 后手 · vs 法师 · 标准 · 传说-钻石 · 过去 7 天 · 源更新 <time:1700000000000>"
    );
    let fetched = CloudConstructedVM {
        fetched_at: Some(1_700_000_600_000),
        ..src.clone()
    };
    assert!(render(&cloud_source_text(&fetched, true))
        .ends_with("过去 7 天 · 源更新 <time:1700000000000> · 抓取 <time:1700000600000>"));
    let fetched_only = CloudConstructedVM {
        updated_at: Some(0),
        ..fetched
    };
    assert!(render(&cloud_source_text(&fetched_only, true))
        .ends_with("过去 7 天 · 抓取 <time:1700000600000>"));
    let bare = CloudConstructedVM {
        format: "brawl".to_string(),
        rank: String::new(),
        time: "past-1".to_string(),
        aggregate: true,
        ..CloudConstructedVM::default()
    };
    assert_eq!(
        render(&cloud_source_text(&bare, true)),
        "Firestone · brawl ·  · past-1"
    );
}

fn bg_only() -> SessionRecapVM {
    SessionRecapVM {
        bg_games: 3,
        bg_avg_place: Some(3.3),
        bg_top1: Some(1),
        bg_top4: Some(2),
        bg_rating_delta: Some(40),
        bg_places: Some(vec![1, 0, 0, 1, 1, 0, 0, 0]),
        ..SessionRecapVM::default()
    }
}

fn pill_of(session: SessionRecapVM) -> SessionPillVM {
    let mut state = state_with(deck_of(vec![card("A", 1)]));
    state.session = Some(session);
    let settings = DeckPanelSettings {
        show_session: true,
        ..odds_on()
    };
    let s = attached(state, settings);
    s.deck_panel
        .and_then(|p| p.session)
        .expect("开着会话摘要且有今日会话：出胶囊")
}

fn rows(pill: &SessionPillVM) -> Vec<(&str, bool, &str)> {
    pill.rows
        .iter()
        .map(|r| {
            (
                r.label_key.as_str(),
                r.label_template == Some(true),
                r.value.as_str(),
            )
        })
        .collect()
}

/// 今日胜负剔除战棋；仅有战棋时显示场均与前四率。
#[test]
fn session_pill_splits_battlegrounds_from_the_wl() {
    // ① 只打了战棋：不写「今日 0-0」，写战棋场均 3.3 · 前四 67%；键值表补前四率与样本局数
    let pill = pill_of(bg_only());
    assert_eq!(render(&pill.face), "今日战棋 3.3 · 前四 67%");
    assert_eq!(
        rows(&pill),
        vec![
            ("session.bgAvg", true, "3.3"),
            ("session.bgTop1", true, "1"),
            ("session.bgTop4", true, "2"),
            ("session.metric.bgTop4", false, "67%"),
            ("session.bgRating", true, "+40"),
            ("matches.bgGames", false, "3"),
        ]
    );
    // ② 打完一局构筑：面回到 W-L，战棋项仍在键值表里
    let pill = pill_of(SessionRecapVM {
        wins: 2,
        losses: 1,
        ..bg_only()
    });
    assert_eq!(render(&pill.face), "今日 2-1");
    assert!(rows(&pill).contains(&("session.metric.bgTop4", false, "67%")));
    // ③ 只打 Duo：面上写 Duo 场均 + 前二率
    let pill = pill_of(SessionRecapVM {
        bg_duo_games: Some(2),
        bg_duo_avg_place: Some(2.5),
        bg_duo_top1: Some(0),
        bg_duo_top2: Some(1),
        bg_duo_places: Some(vec![0, 1, 1, 0]),
        ..SessionRecapVM::default()
    });
    assert_eq!(render(&pill.face), "今日 Duo 2.5 · 前二 50%");
    assert!(rows(&pill).contains(&("session.metric.duoTop2", false, "50%")));
    // 缺哪项就不写哪项
    let pill = pill_of(SessionRecapVM {
        bg_top4: None,
        ..bg_only()
    });
    assert_eq!(render(&pill.face), "今日战棋 3.3");
    let pill = pill_of(SessionRecapVM {
        bg_avg_place: None,
        ..bg_only()
    });
    assert_eq!(render(&pill.face), "今日战棋 · 前四 67%");
    let pill = pill_of(SessionRecapVM {
        bg_avg_place: None,
        bg_top4: None,
        ..bg_only()
    });
    assert_eq!(render(&pill.face), "今日战棋");
    let pill = pill_of(SessionRecapVM {
        bg_duo_games: Some(2),
        bg_duo_avg_place: Some(2.5),
        ..SessionRecapVM::default()
    });
    assert_eq!(render(&pill.face), "今日 Duo 2.5");
    // ④ 一局没打：照旧「今日 0-0」，键值表为空
    let pill = pill_of(SessionRecapVM::default());
    assert_eq!(render(&pill.face), "今日 0-0");
    assert!(pill.rows.is_empty());
    // 设置关掉：不出胶囊
    let mut state = state_with(deck_of(vec![card("A", 1)]));
    state.session = Some(bg_only());
    let s = attached(state, odds_on());
    assert_eq!(s.deck_panel.and_then(|p| p.session), None);
}

/// 读 `locales/<lang>.json`（扁平键 → 文案）。
fn locale(lang: &str) -> serde_json::Map<String, Value> {
    shared_locales::load(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."),
        lang,
    )
}

/// 统计标签去掉 n 占位与句尾乘号，再修剪空白；空结果回退原文。
fn t_label(raw: &str) -> String {
    let cut = raw.replace("{n}", "");
    let cut = cut.trim_end();
    let cut = cut.strip_suffix('×').unwrap_or(cut).trim();
    if cut.is_empty() {
        raw.to_string()
    } else {
        cut.to_string()
    }
}

/// 「键 + 值」行的统一形状——`labelTemplate` 为 `true` 当且仅当键文案（两种语言）带 `{n}`
/// 占位，且按 `tLabel` 裁剪后不空、不残留占位与句尾 `×`；缺省的键原样就是标签。战棋面板今日一行的同一守卫在
/// `bg::panel_tests`，主窗状态页会话条（只用不带占位的标签键）在 `hm-app` `status_page`。
#[test]
fn session_row_template_flag_matches_locale_placeholder() {
    let solo = pill_of(bg_only());
    let duo = pill_of(SessionRecapVM {
        bg_duo_games: Some(2),
        bg_duo_avg_place: Some(2.5),
        bg_duo_top1: Some(0),
        bg_duo_top2: Some(1),
        bg_duo_rating_delta: Some(-15),
        ..SessionRecapVM::default()
    });
    let all: Vec<&SessionPillRowVM> = solo.rows.iter().chain(duo.rows.iter()).collect();
    assert_eq!(
        all.len(),
        12,
        "单人 / Duo 两桶各六行（场均 / 第一 / 前四或前二 / 率 / 段位 / 局数）"
    );
    for lang in ["zh-CN", "en-US"] {
        let dict = locale(lang);
        for row in &all {
            let text = dict
                .get(&row.label_key)
                .and_then(Value::as_str)
                .unwrap_or_else(|| panic!("{lang} 缺键 {}", row.label_key));
            let template = row.label_template == Some(true);
            assert_eq!(
                template,
                text.contains("{n}"),
                "{lang} {}：labelTemplate 与文案是否带 {{n}} 不一致（{text}）",
                row.label_key
            );
            if template {
                let key = t_label(text);
                assert!(
                    !key.contains('{') && !key.ends_with('×') && key != text,
                    "{lang} {}：裁剪后的键 {key:?}",
                    row.label_key
                );
            }
        }
    }
}

/// `bgSessionBucket`：Duo 局里有 Duo 数据看 Duo，否则单人优先，只有 Duo 局看 Duo，两桶都空 → 无。
#[test]
fn session_bucket_prefers_duo_only_in_duo_games() {
    let both = SessionRecapVM {
        bg_games: 2,
        bg_duo_games: Some(1),
        ..SessionRecapVM::default()
    };
    assert_eq!(
        session_bg_bucket(Some(&both), Some("GT_BATTLEGROUNDS_DUO")),
        Some(SessionBgBucket::Duo)
    );
    assert_eq!(
        session_bg_bucket(Some(&both), Some("GT_RANKED")),
        Some(SessionBgBucket::Solo)
    );
    let duo_only = SessionRecapVM {
        bg_duo_games: Some(1),
        ..SessionRecapVM::default()
    };
    assert_eq!(
        session_bg_bucket(Some(&duo_only), None),
        Some(SessionBgBucket::Duo)
    );
    assert_eq!(
        session_bg_bucket(Some(&SessionRecapVM::default()), None),
        None
    );
    assert_eq!(session_bg_bucket(None, None), None);
}

/// 计时已开启，且有对局或结算时才显示思考行；局外双 0 隐藏。逐值时间格式用例在
/// hm-contract `jsfmt::tests`。
#[test]
fn think_line_gate_and_mm_ss() {
    let game = |in_game: bool, result: Option<&str>, my: f64| GameVM {
        in_game,
        result: result.map(str::to_string),
        my_think_sec: my,
        ..GameVM::default()
    };
    let think = |g: &GameVM, on: bool| think_text(g, on).as_ref().map(render);
    assert_eq!(
        think(&game(true, None, 0.0), true).as_deref(),
        Some("思考 0:00 / 0:00")
    );
    assert_eq!(think(&game(false, Some("WON"), 0.0), true), None);
    assert_eq!(think(&game(true, None, 3.0), false), None);
    assert_eq!(think(&game(false, None, 3.0), true), None);
    assert_eq!(
        think(&game(false, Some("LOST"), 30.0), true).as_deref(),
        Some("思考 0:30 / 0:00")
    );
    assert_eq!(
        think(&game(true, None, f64::INFINITY), true).as_deref(),
        Some("思考 0:00 / 0:00"),
        "非有限秒数按 0"
    );
}

/// 告警按 err > warn > info 稳定排序；追赶丢事件与
/// 打出序列截断只在对局中出；未置位的不出。
#[test]
fn alerts_rank_err_over_warn_over_info() {
    let mut d = deck_of(vec![card("A", 1)]);
    d.model_tainted = Some(true);
    let mut state = state_with(d);
    state.game.unsupported_mode = Some(UnsupportedMode::Mercenaries);
    state.game.local_unresolved = Some(true);
    state.game.pending_overflow = Some(true);
    state.game.play_timeline_truncated = Some(true);
    state.hs.log_ingest_error = Some("format drift".to_string());
    let s = attached(state, odds_on());
    let order: Vec<(StatusTone, String)> = s
        .deck_panel
        .expect("面板 VM")
        .alerts
        .into_iter()
        .map(|a| (a.tone, a.text.key.unwrap_or_default()))
        .collect();
    assert_eq!(
        order,
        vec![
            (StatusTone::Err, "overlay.localUnresolved".to_string()),
            (StatusTone::Err, "overlay.logIngest".to_string()),
            (
                StatusTone::Warn,
                "overlay.unsupported.mercenaries".to_string()
            ),
            (StatusTone::Warn, "overlay.pendingOverflow".to_string()),
            (StatusTone::Warn, "overlay.deckModelTainted".to_string()),
            (
                StatusTone::Info,
                "overlay.playTimelineTruncated".to_string()
            ),
        ]
    );
    let mut idle = state_with(deck_of(vec![card("A", 1)]));
    idle.game.in_game = false;
    idle.game.pending_overflow = Some(true);
    idle.game.play_timeline_truncated = Some(true);
    idle.game.local_unresolved = Some(false);
    let s = attached(idle, odds_on());
    assert!(s.deck_panel.expect("面板 VM").alerts.is_empty());
    // 没有卡组时告警行照样给（身份未知的对局，面板为空不是「没牌」）
    let mut no_deck = AppState::default();
    no_deck.game.local_unresolved = Some(true);
    attach_deck_panel(&mut no_deck, odds_on(), &MetaTables::default());
    assert_eq!(no_deck.deck_panel.expect("面板 VM").alerts.len(), 1);
}

/// 数值显示与概率格 toFixed(1) 的半值处理，按双精度精确值取绝对值较大者；toFixed 的
/// 逐值用例在 hm-contract `jsfmt::tests`）。
#[test]
fn meta_num_and_fixed1_follow_js() {
    assert_eq!(meta_num(12.0), "12");
    assert_eq!(meta_num(12.34), "12.3");
    assert_eq!(meta_num(48.25), "48.3");
    // `Math.round` 半数朝 +∞，`String(-0)` 写 0，≥ 1e21 写指数
    assert_eq!([-0.25, -0.04, 1e21].map(meta_num), ["-0.2", "0", "1e+21"]);
    assert_eq!(
        format_draw_pct(0.0625),
        "6.3%",
        "6.25 恰好一半取大（Rust `{{:.1}}` 写 6.2）"
    );
    assert_eq!(format_draw_pct(1.0), "100.0%");
    assert_eq!(format_draw_pct(1.5), "100.0%", "夹到 100");
    assert_eq!(format_draw_pct(f64::NAN), "");
}

/// 设置读法：四项开关按 `!!` 口径，缺键 / 类型不符为 false。
#[test]
fn settings_from_json_read_four_flags() {
    let s = DeckPanelSettings::from_settings_json(&json!({
        "overlayDrawOdds": true,
        "overlayShowDrawn": false,
        "showSession": true,
        "showTimer": "yes",
    }));
    assert_eq!(
        s,
        DeckPanelSettings {
            draw_odds: true,
            show_drawn: false,
            show_session: true,
            show_timer: false,
        }
    );
    assert_eq!(
        DeckPanelSettings::from_settings_json(&Value::Null),
        DeckPanelSettings::default()
    );
}

/// 对手导入卡组：模型可信时给概率（分母是对手牌库张数）并灰显抽光的行，否则都不给。
#[test]
fn opp_deck_rows_follow_model_reliability() {
    let mut state = state_with(deck_of(vec![card("A", 1)]));
    state.opp.deck = vec![card("O1", 2), card("O2", 0)];
    state.opp.deck_count = 4;
    state.opp.deck_imported = true;
    state.opp.deck_model_reliable = true;
    let s = attached(state.clone(), odds_on());
    assert_eq!(
        s.opp.deck[0].draw_odds.as_ref().map(|o| o.pct.as_str()),
        Some("50.0%")
    );
    assert_eq!(
        (s.opp.deck[1].draw_odds.as_ref(), s.opp.deck[1].depleted),
        (None, Some(true))
    );
    state.opp.deck_model_reliable = false;
    let s = attached(state, odds_on());
    assert!(s
        .opp
        .deck
        .iter()
        .all(|c| c.draw_odds.is_none() && c.depleted.is_none()));
}

/// 对手概率列须设置已开启且模型可信；
/// 设置开着且模型可信才开列（同 `DeckVM.oddsColumn` 只写 `true`）；任一不满足缺省，列关时行上也不给概率。
#[test]
fn opp_odds_column_follows_setting_and_reliability() {
    let mut state = state_with(deck_of(vec![card("A", 1)]));
    state.opp.deck = vec![card("O1", 2)];
    state.opp.deck_count = 4;
    state.opp.deck_imported = true;
    state.opp.deck_model_reliable = true;
    let s = attached(state.clone(), odds_on());
    assert_eq!(s.opp.odds_column, Some(true));
    assert!(s.opp.deck[0].draw_odds.is_some(), "列开着时行上有概率");
    let no_odds = DeckPanelSettings {
        draw_odds: false,
        ..odds_on()
    };
    let s = attached(state.clone(), no_odds);
    assert_eq!(s.opp.odds_column, None, "概率设置关");
    assert!(s.opp.deck[0].draw_odds.is_none());
    state.opp.deck_model_reliable = false;
    let s = attached(state, odds_on());
    assert_eq!(s.opp.odds_column, None, "模型不可信（≤N 上界）不开列");
    // 没导入对手卡组：模型谈不上可信（tracker 的 deckModelReliable 以导入为前提），列不开
    let s = attached(state_with(deck_of(vec![card("A", 1)])), odds_on());
    assert_eq!(s.opp.odds_column, None);
}

/// 回合号只在局内且无结果时提供，将 TURN 换算为游戏回合；结算或局外省略。
#[test]
fn turn_no_only_in_game_without_result() {
    let turn_of = |in_game: bool, turn: i64, result: Option<&str>| {
        let mut state = state_with(deck_of(vec![card("A", 1)]));
        state.game.in_game = in_game;
        state.game.turn = turn;
        state.game.result = result.map(str::to_string);
        attached(state, odds_on())
            .deck_panel
            .expect("面板 VM 恒给")
            .turn_no
    };
    let round = |n: &str| Some(UiText::with_vars("overlay.turn", [("n", UiText::raw(n))]));
    // 日志 TURN 双方各计一步：3 → 第 2 回合、4 → 第 2 回合、1 → 第 1 回合
    assert_eq!(turn_of(true, 3, None), round("2"));
    assert_eq!(turn_of(true, 4, None), round("2"));
    assert_eq!(turn_of(true, 1, None), round("1"));
    // TURN 0（调度期）与局外不写回合
    assert_eq!(turn_of(true, 0, None), None);
    assert_eq!(turn_of(false, 5, None), None);
    // 有结算结果：结算态（局内刚出结果也一样），空串不算结果
    assert_eq!(turn_of(false, 9, Some("WON")), None);
    assert_eq!(turn_of(true, 9, Some("LOST")), None);
    assert_eq!(turn_of(true, 9, Some("")), round("5"));
}

/// 对手推测段：宿主给逐张概率即进入推测。未见的牌写 `formatDrawPct(prob)`，已见的牌省略。
/// 导入了卡组时推测段不出百分比；一张都没给概率（原型只有核心牌）时也不写。
#[test]
fn opp_guess_rows_format_inferred_probabilities() {
    use hm_contract::types::OppGuessCardVM;
    let guess = |id: &str, seen: bool, prob: Option<f64>| OppGuessCardVM {
        card_id: id.to_string(),
        seen,
        prob,
        ..OppGuessCardVM::default()
    };
    let mut state = state_with(deck_of(vec![card("A", 1)]));
    state.opp.guess = Some(vec![
        guess("G1", false, Some(2.0 / 3.0)),
        guess("G2", true, None),
        guess("G3", false, None),
    ]);
    let s = attached(state.clone(), odds_on());
    let pcts: Vec<Option<String>> = s
        .opp
        .guess
        .iter()
        .flatten()
        .map(|g| g.prob_pct.clone())
        .collect();
    assert_eq!(pcts, vec![Some("66.7%".to_string()), None, None]);
    state.opp.deck_imported = true;
    let s = attached(state, odds_on());
    assert!(s.opp.guess.iter().flatten().all(|g| g.prob_pct.is_none()));
    let mut core_only = state_with(deck_of(vec![card("A", 1)]));
    core_only.opp.guess = Some(vec![guess("C1", false, None)]);
    let s = attached(core_only, odds_on());
    assert!(s.opp.guess.iter().flatten().all(|g| g.prob_pct.is_none()));
}

/// 纯函数：同一帧再叠一次结果不变（帧装配的热帧去重靠它）。
#[test]
fn attach_twice_is_a_no_op() {
    let mut d = deck_of(vec![card("A", 2), card("B", 0)]);
    d.top_known = vec![DeckKnownCardVM {
        card_id: "T".to_string(),
        ..DeckKnownCardVM::default()
    }];
    let mut state = state_with(d);
    state.session = Some(bg_only());
    let settings = DeckPanelSettings {
        show_session: true,
        show_timer: true,
        ..odds_on()
    };
    let once = attached(state, settings);
    let twice = attached(once.clone(), settings);
    assert_eq!(once, twice);
}

/* ── 胜率样本不可信的行、已知牌来源的五个线上取值 ── */

/// 胜率样本标不可信（`wrReliable: false`）的牌与可信的写法一样：只写胜率，样本数照带。
#[test]
fn unreliable_wr_line_reads_like_any_other() {
    let stats = json!({
        "A": { "wr": 60, "wrN": 12, "wrReliable": false },
        "B": { "wr": 55.5, "wrN": 1200, "wrReliable": true },
    });
    let meta = MetaTables {
        stats: Some(&stats),
        ..MetaTables::default()
    };
    let mut s = state_with(deck_of(vec![card("A", 1), card("B", 1)]));
    attach_deck_panel(&mut s, odds_on(), &meta);
    assert_eq!(
        line_of(&s, 0),
        Some(("胜率 60%".to_string(), None, Some(12)))
    );
    assert_eq!(
        line_of(&s, 1),
        Some(("胜率 55.5%".to_string(), None, Some(1200)))
    );
}

/// G17：已知牌库来源的五个枚举值均有装饰文案；decorate_known 的
/// `match` 对枚举穷尽（少一支编不过），这里再锁线上字面量全集，以及每个取值都落到 `overlay.deckKnown.<字面量>`。
#[test]
fn deck_known_source_covers_five_wire_literals() {
    let all = [
        DeckKnownSource::Reveal,
        DeckKnownSource::Joust,
        DeckKnownSource::Copied,
        DeckKnownSource::ShuffledByMe,
        DeckKnownSource::Dredge,
    ];
    let mut wire: Vec<String> = Vec::new();
    for source in all {
        let lit = serde_json::to_value(source)
            .expect("序列化")
            .as_str()
            .expect("字符串字面量")
            .to_string();
        let mut c = DeckKnownCardVM {
            source,
            ..DeckKnownCardVM::default()
        };
        decorate_known(&mut c);
        // 不写成 `format!` 拼键：i18n-audit 会把测试里的 `format!("前缀.{…}")` 也当成未登记的动态键族
        let key = c.source_text.and_then(|t| t.key).unwrap_or_default();
        assert_eq!(
            key.strip_prefix("overlay.deckKnown."),
            Some(lit.as_str()),
            "{lit}"
        );
        wire.push(lit);
    }
    wire.sort();
    assert_eq!(
        wire,
        ["copied", "dredge", "joust", "reveal", "shuffledByMe"]
    );
}

#[test]
fn r10_dredged_marks_only_remaining_cards_from_dredge_source() {
    let mut state = state_with(deck_of(vec![card("A", 1), card("B", 0), card("C", 1)]));
    state.deck.as_mut().expect("deck").top_known = vec![
        DeckKnownCardVM {
            card_id: "A".into(),
            source: DeckKnownSource::Dredge,
            ..DeckKnownCardVM::default()
        },
        DeckKnownCardVM {
            card_id: "B".into(),
            source: DeckKnownSource::Dredge,
            ..DeckKnownCardVM::default()
        },
        DeckKnownCardVM {
            card_id: "C".into(),
            source: DeckKnownSource::Reveal,
            ..DeckKnownCardVM::default()
        },
    ];
    let s = attached(state, odds_on());
    let deck = s.deck.as_ref().expect("deck");
    assert_eq!(deck.cards[0].dredged, Some(true), "remaining + Dredge");
    assert_eq!(deck.cards[1].dredged, None, "depleted card not marked");
    assert_eq!(deck.cards[2].dredged, None, "non-Dredge source not marked");
}
