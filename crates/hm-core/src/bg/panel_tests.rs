//! 战棋面板宿主 VM（WASM 批 5 O-05）的用例：平移 `bgPinsDom` / `bgOfferDom` / `bgOverlayDom` / `overlayBgPoolDom` /
//! `overlayBgSessionDuoDom` / `overlayBgDuoTeamDom` 里的口径断言（DOM 节点身份 / 指纹 / 增量渲染那部分是渲染层的事，
//! 留给 hm-ui），外加 `shared/overlay/bg.ts` 纯函数与宿主新增的 `bg-pin` 决策。
//!
//! 挂在 `panel` 模块下（`#[path]`），可直接调本模块的私有判定函数。

use super::*;
use crate::bg::ops::BgOps;
use crate::types::{
    BgBoardCardVM, BgDuoBoardVM, BgDuoBoardsVM, BgHeroPickVM, BgOppMmrVM, BgPoolMinionVM,
    BgPoolTierVM,
};
use serde_json::json;

/* ───────────────────────── 夹具 ───────────────────────── */

/// 用例里用到的文案（与 TS 用例的 I18N 同值；缺的键按 `UiText` 规则写键名 / 回退值）。
const ZH: &[(&str, &str)] = &[
    ("bg.gold", "金币 {n}"),
    ("bg.goldNext", "下回合 {n}"),
    ("bg.bloodGem", "血宝石 +{atk}/+{hp}"),
    ("bg.deity", "神祇 {atk}/{hp}"),
    ("bg.turnLabel", "第 {n} 回合"),
    ("bg.subTavern", "酒馆 {n}"),
    ("bg.tier", "{n} 本"),
    ("cloud.avgPlace", "场均 {n}"),
    ("cloud.top4", "前四 {n}%"),
    ("cloud.top1", "冠军 {n}%"),
    ("meta.sampleN", "样本 {n}"),
    ("cloud.bgSlice", "{source} · {mmr} · {time}"),
    ("bg.offer.trinket", "饰品选择"),
    ("bg.offer.darkGift", "黑暗赠礼"),
    ("bg.offer.hint", "来源 {mmr} {time}"),
    ("bg.offer.hintCloudOff", "云统计已关闭：只看本机"),
    ("bg.offer.pickRate", "选取 {n}%"),
    ("bg.offer.picks", "选 {picked}/{offered}"),
    ("bg.offer.mine", "本机"),
    ("bg.oppMmr", "{name} {n}"),
    ("bg.shopTriple", "可三连"),
    ("bg.pin.shopMinion", "已置顶的随从"),
    ("bg.pin.shopRace", "已置顶的种族"),
    ("bg.myBoard", "我方"),
    ("bg.oppBoard", "对手"),
    ("bg.myTeammateBoard", "我方队友"),
    ("bg.hpCurve", "血线"),
    ("matches.bgPlace", "第 {n} 名"),
    ("bg.encounters", "交手 {n} 次"),
    ("bg.races", "种族"),
    ("bg.tribes", "部落"),
    ("bg.racesApprox", "按已见随从推断"),
    ("session.bgAvg", "场均 {n}"),
    ("session.bgTop1", "吃鸡 ×{n}"),
    ("session.bgTop4", "前四 ×{n}"),
    ("session.bgRating", "分数 {n}"),
    ("session.duoAvg", "Duo 场均 {n}"),
    ("session.duoTop1", "Duo 第一 ×{n}"),
    ("session.duoTop2", "Duo 前二 ×{n}"),
    ("session.duoRating", "Duo 分 {n}"),
];

fn lookup<'a>(dict: &[(&'a str, &'a str)], key: &str) -> Option<&'a str> {
    dict.iter().find(|(k, _)| *k == key).map(|(_, v)| *v)
}

/// 测试用的 `UiText` 渲染（规则见契约 `UiText` 的文档；本模块不产出复数 / 本地化数值，不处理那两支）。
fn render(t: &UiText, dict: &[(&str, &str)]) -> String {
    if let Some(parts) = &t.parts {
        let sep = match t.sep_key.as_deref() {
            Some(k) => lookup(dict, k).unwrap_or(k).to_string(),
            None => t.sep.clone().unwrap_or_default(),
        };
        return parts
            .iter()
            .map(|p| render(p, dict))
            .collect::<Vec<_>>()
            .join(&sep);
    }
    if let Some(key) = &t.key {
        let Some(template) = lookup(dict, key) else {
            return match &t.fallback {
                Some(fallback) => render(fallback, dict),
                None => key.clone(),
            };
        };
        let mut out = template.to_string();
        for (name, value) in t.vars.iter().flatten() {
            out = out.replace(&format!("{{{name}}}"), &render(value, dict));
        }
        return out;
    }
    t.raw.clone().unwrap_or_default()
}

fn zh(t: &UiText) -> String {
    render(t, ZH)
}

fn strings(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| (*s).to_string()).collect()
}

fn hero(card_id: &str) -> BgHeroVM {
    BgHeroVM {
        hero_card_id: card_id.to_string(),
        name: card_id.to_string(),
        health: 30,
        armor: 0,
        ..BgHeroVM::default()
    }
}

fn shop_card(card_id: &str) -> CardLiteVM {
    CardLiteVM {
        card_id: card_id.to_string(),
        name: card_id.to_string(),
        cost: 3,
        ..CardLiteVM::default()
    }
}

fn pool_minion(card_id: &str, race: &str) -> BgPoolMinionVM {
    BgPoolMinionVM {
        card_id: card_id.to_string(),
        name: card_id.to_string(),
        races: vec![race.to_string()],
        remaining: Some(15),
        ..BgPoolMinionVM::default()
    }
}

/// bgPinsDom 的随从池：1 本档鱼人 + 机械（卡库原样给 MECHANICAL）。
fn pins_pool() -> BgPoolVM {
    BgPoolVM {
        tiers: vec![BgPoolTierVM {
            tier: 1,
            minions: vec![
                pool_minion("BG_MURLOC", "MURLOC"),
                pool_minion("BG_MECH", "MECHANICAL"),
            ],
        }],
    }
}

/// bgPinsDom 的战棋面板：商店里一张鱼人、一张机械金卡。
fn pins_bg() -> BgVM {
    BgVM {
        heroes: vec![hero("H")],
        shop: Some(vec![shop_card("BG_MURLOC"), shop_card("BG_MECH_G")]),
        ..BgVM::default()
    }
}

/// 出厂设置口径（设置分片缺省）：云统计开、切片缺省、今日会话关、不记住置顶。
fn factory() -> BgPanelSettings {
    BgPanelSettings::from_settings_json(&Value::Null)
}

fn settings_of(v: &Value) -> BgPanelSettings {
    BgPanelSettings::from_settings_json(v)
}

fn panel(
    bg: &BgVM,
    pool: Option<&BgPoolVM>,
    session_pins: &BgPins,
    s: &BgPanelSettings,
) -> BgPanelVM {
    bg_panel_vm(&BgPanelInput {
        bg,
        pool,
        session: None,
        turn: 0,
        game_type: None,
        session_pins,
        settings: s,
        ingest: IngestAlertFlags::default(),
    })
}

fn toggle(kind: BgPinKind, id: &str) -> BgPinRequest {
    BgPinRequest {
        op: BgPinOp::Toggle,
        kind: Some(kind),
        id: Some(id.to_string()),
        on: None,
    }
}

fn remember(on: bool) -> BgPinRequest {
    BgPinRequest {
        op: BgPinOp::Remember,
        on: Some(on),
        ..BgPinRequest::default()
    }
}

/* ───────────────────────── 置顶：纯函数（bgPinsDom） ───────────────────────── */

/// bgPinsDom「F1-05 纯函数：置顶按根 id / 部落口径翻转，记住时用设置里的那份」。
#[test]
fn pins_toggle_by_root_id_and_tribe_key() {
    let empty = BgPins::default();
    let pins = bg_pins_toggle(&empty, BgPinKind::Minion, "BG_A_G");
    assert_eq!(pins.minions, ["BG_A"], "金卡按根 id 记");
    assert!(bg_minion_pinned("CORE_BG_A", &pins), "CORE_ 前缀同一张");
    let pins = bg_pins_toggle(&pins, BgPinKind::Minion, "CORE_BG_A");
    assert!(pins.minions.is_empty(), "再点一次取消");

    let pins = bg_pins_toggle(&empty, BgPinKind::Race, "MECHANICAL");
    assert_eq!(pins.races, ["MECH"], "卡库的 MECHANICAL 记成部落口径 MECH");
    assert!(bg_race_pinned("mech", &pins));
    assert!(!bg_race_pinned("MURLOC", &pins));
    assert_eq!(
        bg_pins_toggle(&pins, BgPinKind::Race, " ").races.len(),
        1,
        "空 id 不动"
    );

    // 每类上限 64，超出丢最早的
    let mut many = BgPins::default();
    for i in 0..70 {
        many = bg_pins_toggle(&many, BgPinKind::Minion, &format!("BG_{i}"));
    }
    assert_eq!(many.minions.len(), BG_PINS_MAX);
    assert_eq!(many.minions.first().map(String::as_str), Some("BG_6"));
}

#[test]
fn pins_effective_follow_remember() {
    let session = BgPins {
        minions: strings(&["BG_S"]),
        races: Vec::new(),
    };
    assert_eq!(bg_pins_effective(&factory(), &session), session);
    let off = settings_of(&json!({ "bgPinsRemember": false, "bgPinnedMinions": ["X"] }));
    assert_eq!(bg_pins_effective(&off, &session), session);
    let on = settings_of(&json!({
        "bgPinsRemember": true,
        "bgPinnedMinions": ["BG_R"],
        "bgPinnedRaces": ["BEAST"],
    }));
    assert_eq!(
        bg_pins_effective(&on, &session),
        BgPins {
            minions: strings(&["BG_R"]),
            races: strings(&["BEAST"]),
        }
    );
}

/// bgPinsDom「F1-05 纯函数：商店高亮判定——随从本身 > 种族（ALL 命中任一）> 无」。
#[test]
fn shop_pin_mark_minion_over_race() {
    let pins = BgPins {
        minions: strings(&["BG_A"]),
        races: strings(&["MURLOC"]),
    };
    let mark = |id: &str, races: Option<&[&str]>, pins: &BgPins| {
        let races = races.map(strings);
        bg_shop_pin_mark(id, races.as_deref(), pins)
    };
    assert_eq!(
        mark("BG_A_G", Some(&["BEAST"][..]), &pins),
        Some(BgPinKind::Minion)
    );
    assert_eq!(
        mark("BG_B", Some(&["MURLOC", "BEAST"][..]), &pins),
        Some(BgPinKind::Race)
    );
    assert_eq!(
        mark("BG_C", Some(&["ALL"][..]), &pins),
        Some(BgPinKind::Race),
        "全部落随从算任一种族"
    );
    assert_eq!(mark("BG_D", Some(&["BEAST"][..]), &pins), None);
    assert_eq!(mark("BG_E", None, &pins), None, "查不到种族只看随从本身");
    assert_eq!(mark("", Some(&["MURLOC"][..]), &pins), None);
    let mech = BgPins {
        minions: Vec::new(),
        races: strings(&["MECH"]),
    };
    assert_eq!(
        mark("BG_M", Some(&["MECHANICAL"][..]), &mech),
        Some(BgPinKind::Race),
        "部落口径归一"
    );
}

/// bgPinsDom「F1-05 纯函数：池的种族索引按根 id 查；置顶分组按置顶顺序、池里没有的跳过」。
#[test]
fn pool_race_index_and_pinned_group_order() {
    let pool = BgPoolVM {
        tiers: vec![
            BgPoolTierVM {
                tier: 1,
                minions: vec![pool_minion("BG_A", "MURLOC")],
            },
            BgPoolTierVM {
                tier: 3,
                minions: vec![pool_minion("BG_B", "BEAST")],
            },
        ],
    };
    // 商店 VM 不带种族：金卡按根 id 从池里查到 MURLOC；池里没有的只看随从本身
    let bg = BgVM {
        heroes: vec![hero("H")],
        shop: Some(vec![shop_card("TB_X"), shop_card("BG_A_G")]),
        ..BgVM::default()
    };
    let race_pins = BgPins {
        minions: Vec::new(),
        races: strings(&["MURLOC"]),
    };
    let chips = shop_chips(&bg, Some(&pool), &race_pins);
    assert_eq!(chips[0].pin, None, "池里查不到种族");
    assert_eq!(chips[1].pin, Some(BgPinKind::Race), "商店里的金卡也查得到");

    let group = BgPins {
        minions: strings(&["BG_B", "BG_GONE", "BG_A"]),
        races: Vec::new(),
    };
    let pinned: Vec<(i64, String)> = pool_vm(&pool, &group)
        .pinned
        .into_iter()
        .map(|p| (p.tier, p.card_id))
        .collect();
    assert_eq!(
        pinned,
        vec![(3, "BG_B".to_string()), (1, "BG_A".to_string())]
    );
}

/* ───────────────────────── 置顶：读写口径（bgPinsDom） ───────────────────────── */

/// bgPinsDom「F1-05：随从池点图钉置顶 → 池顶『已置顶』分组 + 商店里这张描边；再点取消」。
#[test]
fn session_pin_marks_pool_group_and_shop() {
    let s = factory();
    let plan = bg_pin_plan(
        &toggle(BgPinKind::Minion, "BG_MECH"),
        &s,
        &BgPins::default(),
    )
    .expect("入参齐全");
    assert!(plan.patch.is_empty(), "没开「记住」：只在本局，不写设置");
    let session = plan.session.expect("本局置顶换新");
    assert_eq!(session.minions, ["BG_MECH"]);
    assert_eq!(plan.pins.minions, ["BG_MECH"]);
    assert!(!plan.pins.remember);

    let vm = panel(&pins_bg(), Some(&pins_pool()), &session, &s);
    assert_eq!(vm.pins.minions, ["BG_MECH"]);
    let pool = vm.pool.expect("有随从池");
    assert_eq!(
        pool.pinned,
        vec![BgPoolPinnedVM {
            tier: 1,
            card_id: "BG_MECH".to_string(),
        }],
        "池顶出现「已置顶」分组"
    );
    assert_eq!(pool.pinned_rows, ["BG_MECH"], "置顶的行挂 .pinned");
    assert_eq!(pool.pinned_minions, ["BG_MECH"], "图钉按下");
    let env = vm.env.expect("有商店");
    let mech = env
        .shop
        .iter()
        .find(|c| c.card_id == "BG_MECH_G")
        .expect("商店里的机械金卡");
    assert_eq!(mech.pin, Some(BgPinKind::Minion), "金卡按根 id 命中置顶");
    assert_eq!(mech.tip.as_ref().map(zh).as_deref(), Some("已置顶的随从"));
    let murloc = env
        .shop
        .iter()
        .find(|c| c.card_id == "BG_MURLOC")
        .expect("商店里的鱼人");
    assert_eq!(murloc.pin, None);
    assert_eq!(murloc.tip, None);

    // 再点一次：取消
    let again = bg_pin_plan(&toggle(BgPinKind::Minion, "BG_MECH"), &s, &session).expect("入参齐全");
    let cleared = again.session.expect("本局置顶换新");
    assert!(cleared.minions.is_empty());
    let vm = panel(&pins_bg(), Some(&pins_pool()), &cleared, &s);
    assert!(vm.pool.expect("有随从池").pinned.is_empty());
    assert!(vm.env.expect("有商店").shop.iter().all(|c| c.pin.is_none()));
}

/// bgPinsDom「F1-05：选中种族后『置顶该种族』→ 同种族的商店随从描边；换局本局置顶清空」。
#[test]
fn race_pin_marks_chip_rows_and_same_race_shop() {
    let s = factory();
    let plan =
        bg_pin_plan(&toggle(BgPinKind::Race, "MURLOC"), &s, &BgPins::default()).expect("入参齐全");
    let session = plan.session.expect("本局置顶换新");
    assert_eq!(session.races, ["MURLOC"]);
    let vm = panel(&pins_bg(), Some(&pins_pool()), &session, &s);
    let pool = vm.pool.expect("有随从池");
    let races: Vec<(&str, bool)> = pool
        .races
        .iter()
        .map(|c| (c.race.as_str(), c.pinned))
        .collect();
    assert_eq!(
        races,
        vec![("MECHANICAL", false), ("MURLOC", true)],
        "种族 chips 按名字排序，置顶的挂 .pinned"
    );
    assert_eq!(pool.pinned_rows, ["BG_MURLOC"], "同种族的随从行挂 .pinned");
    assert!(pool.pinned_minions.is_empty(), "随从本身没置顶，图钉不按下");
    assert!(pool.pinned.is_empty(), "种族置顶不进「已置顶」分组");
    let env = vm.env.expect("有商店");
    let murloc = env
        .shop
        .iter()
        .find(|c| c.card_id == "BG_MURLOC")
        .expect("商店里的鱼人");
    assert_eq!(murloc.pin, Some(BgPinKind::Race));
    assert_eq!(murloc.tip.as_ref().map(zh).as_deref(), Some("已置顶的种族"));

    // 换局：本局置顶挂在战棋会话上，会话整份换新即清空（TS `syncBgPinsSession`）
    let mut ops = BgOps::new();
    ops.session_mut().bg_session_pins = session;
    ops.reset_after_game();
    assert_eq!(ops.session().bg_session_pins, BgPins::default());
}

/// bgPinsDom「F1-05：『记住置顶』打开时置顶写进设置（跨局），生效的是设置里那份」。
#[test]
fn remember_moves_pins_between_session_and_settings() {
    // 本局先置顶一张，再打开「记住」：当前这份带进设置
    let session = BgPins {
        minions: strings(&["BG_MURLOC"]),
        races: Vec::new(),
    };
    let plan = bg_pin_plan(&remember(true), &factory(), &session).expect("入参齐全");
    assert!(plan.session.is_none(), "打开「记住」不动本局置顶");
    assert!(plan.pins.remember);
    assert_eq!(
        Value::Object(plan.patch),
        json!({ "bgPinsRemember": true, "bgPinnedMinions": ["BG_MURLOC"], "bgPinnedRaces": [] })
    );

    // 设置回写后生效的是设置里那份；随从 + 种族（MECHANICAL = MECH）都命中
    let on = settings_of(&json!({
        "bgPinsRemember": true,
        "bgPinnedMinions": ["BG_MURLOC"],
        "bgPinnedRaces": ["MECH"],
    }));
    let vm = panel(&pins_bg(), Some(&pins_pool()), &BgPins::default(), &on);
    assert!(vm.pins.remember, "「记住」按下");
    let env = vm.env.expect("有商店");
    assert!(env.shop.iter().all(|c| c.pin.is_some()));

    // 再点图钉：改写设置（只写那一类），不动本局置顶
    let plan = bg_pin_plan(
        &toggle(BgPinKind::Minion, "BG_MECH"),
        &on,
        &BgPins::default(),
    )
    .expect("入参齐全");
    assert!(plan.session.is_none());
    assert_eq!(
        Value::Object(plan.patch),
        json!({ "bgPinnedMinions": ["BG_MURLOC", "BG_MECH"] })
    );

    // 关掉「记住」：设置清空，当前这份留在本局
    let plan = bg_pin_plan(&remember(false), &on, &BgPins::default()).expect("入参齐全");
    assert!(!plan.pins.remember);
    let kept = plan.session.expect("当前这份留在本局");
    assert_eq!(kept.minions, ["BG_MURLOC"]);
    assert_eq!(kept.races, ["MECH"]);
    assert_eq!(
        Value::Object(plan.patch),
        json!({ "bgPinsRemember": false, "bgPinnedMinions": [], "bgPinnedRaces": [] })
    );

    // 与当前状态相同（连点 / 两扇窗交错）：什么都不做，不拿本局置顶冲掉记住的那份
    let noop = bg_pin_plan(&remember(true), &on, &BgPins::default()).expect("入参齐全");
    assert!(noop.patch.is_empty() && noop.session.is_none());
    assert_eq!(noop.pins.minions, ["BG_MURLOC"]);
}

#[test]
fn incomplete_pin_requests_are_invalid() {
    let s = factory();
    let empty = BgPins::default();
    let no_id = BgPinRequest {
        op: BgPinOp::Toggle,
        kind: Some(BgPinKind::Minion),
        ..BgPinRequest::default()
    };
    assert!(bg_pin_plan(&no_id, &s, &empty).is_none());
    let no_kind = BgPinRequest {
        op: BgPinOp::Toggle,
        id: Some("BG_A".to_string()),
        ..BgPinRequest::default()
    };
    assert!(bg_pin_plan(&no_kind, &s, &empty).is_none());
    let no_on = BgPinRequest {
        op: BgPinOp::Remember,
        ..BgPinRequest::default()
    };
    assert!(bg_pin_plan(&no_on, &s, &empty).is_none());
    // 键为空（只有空白）：成立但什么都不做
    let blank = bg_pin_plan(&toggle(BgPinKind::Race, "  "), &s, &empty).expect("入参齐全");
    assert!(blank.session.is_none() && blank.patch.is_empty());
}

#[test]
fn settings_parse_with_ts_defaults() {
    let d = factory();
    assert!(d.cloud_on, "cloudStatsEnabled 缺省按开（!== false）");
    assert_eq!(d.mmr_slice, "mmr-100");
    assert_eq!(d.time_slice, "last-patch");
    assert!(!d.show_session);
    assert!(!d.pins_remember);
    let s = settings_of(&json!({
        "cloudStatsEnabled": false,
        "bgTimeSlice": "past-seven",
        "showSession": true,
        "bgPinsRemember": "yes",
        "bgPinnedMinions": ["BG_A", 7, "BG_B"],
    }));
    assert!(!s.cloud_on);
    assert_eq!(s.time_slice, "past-seven");
    assert!(s.show_session);
    assert!(!s.pins_remember, "=== true 才算");
    assert_eq!(s.pinned_minions, ["BG_A", "BG_B"]);
}

/* ───────────────────────── 候选（bgOfferDom / bgOverlayDom） ───────────────────────── */

/// bgOfferDom「F1-07 纯函数」：本机出现过或选过就给场均（有名次时）/ 选取率 / 次数，不设样本门槛；云端开着且有场均才给，
/// 样本数有就带上、多少都不标记。
#[test]
fn offer_views_carry_values_without_sample_thresholds() {
    let mine = |offered: Option<i64>, picked: Option<i64>, avg: Option<f64>| {
        offer_mine_view(&BgOfferCandidateVM {
            my_offered: offered,
            my_picked: picked,
            my_avg_place: avg,
            ..BgOfferCandidateVM::default()
        })
    };
    let mine_ok = |avg: Option<&str>, pick: &str, picked: i64, offered: i64| {
        Some(OfferMineView {
            avg: avg.map(str::to_string),
            pick: pick.to_string(),
            picked,
            offered,
        })
    };
    assert_eq!(mine(None, None, None), None);
    assert_eq!(mine(Some(0), Some(0), None), None);
    assert_eq!(
        mine(Some(5), Some(2), Some(1.0)),
        mine_ok(Some("1.00"), "40", 2, 5)
    );
    assert_eq!(
        mine(Some(4), Some(3), Some(2.3333)),
        mine_ok(Some("2.33"), "75", 3, 4)
    );
    assert_eq!(mine(Some(3), Some(0), None), mine_ok(None, "0", 0, 3));
    // 选中次数比出现次数多（手改过的战绩）按选中次数封顶，选取率不超过 100%
    assert_eq!(mine(Some(2), Some(3), None), mine_ok(None, "100", 3, 3));

    let cloud = |avg: Option<f64>, pick: Option<f64>, n: Option<i64>, on: bool| {
        offer_cloud_view(
            &BgOfferCandidateVM {
                cloud_avg_place: avg,
                cloud_pick_pct: pick,
                cloud_n: n,
                ..BgOfferCandidateVM::default()
            },
            on,
        )
    };
    assert_eq!(cloud(Some(3.0), None, None, false), None);
    assert_eq!(cloud(None, None, None, true), None);
    assert_eq!(cloud(Some(f64::NAN), None, None, true), None);
    assert_eq!(
        cloud(Some(4.0), None, Some(99), true),
        Some(OfferCloudView {
            avg: "4.00".to_string(),
            pick: None,
            n: Some(99),
        })
    );
    assert_eq!(
        cloud(Some(3.456), Some(12.4), Some(5000), true),
        Some(OfferCloudView {
            avg: "3.46".to_string(),
            pick: Some("12".to_string()),
            n: Some(5000),
        })
    );
}

fn offer_bg(kind: BgOfferKind, candidates: Vec<BgOfferCandidateVM>) -> BgVM {
    BgVM {
        heroes: vec![hero("TB_BaconShop_HERO_01")],
        offer: Some(BgOfferVM { kind, candidates }),
        ..BgVM::default()
    }
}

/// bgOfferDom「F1-07：饰品候选同时列 Firestone 与本机统计」：没有数值的那一栏为空（线上是空 `UiText`），本机选得少也照常
/// 给选取率与次数。
#[test]
fn trinket_offer_rows_render_cloud_and_mine() {
    let bg = offer_bg(
        BgOfferKind::Trinket,
        vec![
            BgOfferCandidateVM {
                card_id: "T_A".to_string(),
                name: "多彩罗盘".to_string(),
                stat_id: Some("T_A".to_string()),
                cloud_avg_place: Some(3.7696),
                cloud_pick_pct: Some(33.61),
                cloud_n: Some(37860),
                my_offered: Some(6),
                my_picked: Some(4),
                my_avg_place: Some(3.25),
                ..BgOfferCandidateVM::default()
            },
            BgOfferCandidateVM {
                card_id: "T_B".to_string(),
                name: "冷门饰品".to_string(),
                stat_id: Some("T_B".to_string()),
                my_offered: Some(2),
                my_picked: Some(1),
                ..BgOfferCandidateVM::default()
            },
            BgOfferCandidateVM {
                card_id: "T_C".to_string(),
                name: "没见过".to_string(),
                stat_id: Some("T_C".to_string()),
                ..BgOfferCandidateVM::default()
            },
        ],
    );
    let s = settings_of(&json!({ "cloudStatsEnabled": true }));
    let offer = panel(&bg, None, &BgPins::default(), &s)
        .offer
        .expect("有候选");
    assert_eq!(offer.rows.len(), 3, "每个候选一行");
    assert_eq!(zh(&offer.title), "饰品选择");
    assert_eq!(
        zh(&offer.hint),
        "来源 mmr-100 last-patch",
        "缺省切片写进来源提示"
    );
    assert_eq!(zh(&offer.rows[0].label), "多彩罗盘");
    assert_eq!(
        zh(&offer.rows[0].cloud),
        "Firestone · 场均 3.77 · 选取 34% · 样本 37860"
    );
    assert_eq!(
        zh(&offer.rows[0].mine),
        "本机 · 场均 3.25 · 选取 67% · 选 4/6"
    );
    assert_eq!(zh(&offer.rows[1].cloud), "", "云端没有数值就不写");
    assert_eq!(zh(&offer.rows[1].mine), "本机 · 选取 50% · 选 1/2");
    assert_eq!(zh(&offer.rows[2].cloud), "");
    assert_eq!(zh(&offer.rows[2].mine), "");
    assert_eq!(
        serde_json::to_value(&offer.rows[2].mine).expect("序列化"),
        json!({})
    );
}

/// bgOfferDom「F1-07：云统计关闭时云端一栏为空，标题提示换成只看本机」。
#[test]
fn offer_with_cloud_off_leaves_the_cloud_column_empty() {
    let bg = offer_bg(
        BgOfferKind::Trinket,
        vec![BgOfferCandidateVM {
            card_id: "T_A".to_string(),
            name: "甲".to_string(),
            stat_id: Some("T_A".to_string()),
            cloud_avg_place: Some(3.0),
            ..BgOfferCandidateVM::default()
        }],
    );
    let s = settings_of(&json!({ "cloudStatsEnabled": false }));
    let offer = panel(&bg, None, &BgPins::default(), &s)
        .offer
        .expect("有候选");
    assert_eq!(zh(&offer.rows[0].cloud), "");
    assert_eq!(zh(&offer.hint), "云统计已关闭：只看本机");
}

/// bgOfferDom「F1-07：黑暗赠礼候选带礼品名（认不出时只写随从名），没有选择窗口时不出块」。
#[test]
fn dark_gift_rows_carry_gift_names() {
    let bg = offer_bg(
        BgOfferKind::DarkGift,
        vec![
            BgOfferCandidateVM {
                card_id: "M1".to_string(),
                name: "随从甲".to_string(),
                stat_id: Some("G1".to_string()),
                gift_name: Some("镀金".to_string()),
                ..BgOfferCandidateVM::default()
            },
            BgOfferCandidateVM {
                card_id: "M2".to_string(),
                name: "随从乙".to_string(),
                ..BgOfferCandidateVM::default()
            },
        ],
    );
    let offer = panel(&bg, None, &BgPins::default(), &factory())
        .offer
        .expect("有候选");
    assert_eq!(offer.kind, BgOfferKind::DarkGift);
    assert_eq!(zh(&offer.title), "黑暗赠礼");
    assert_eq!(zh(&offer.rows[0].label), "随从甲 · 镀金");
    assert_eq!(zh(&offer.rows[1].label), "随从乙");
    assert_eq!(zh(&offer.rows[0].cloud), "", "黑暗赠礼没有公开统计");
    let none = panel(
        &BgVM {
            heroes: vec![hero("H")],
            ..BgVM::default()
        },
        None,
        &BgPins::default(),
        &factory(),
    );
    assert!(none.offer.is_none());
    let empty = offer_bg(BgOfferKind::Trinket, Vec::new());
    assert!(panel(&empty, None, &BgPins::default(), &factory())
        .offer
        .is_none());
}

/// bgOverlayDom「悬浮层战棋主区：选人阶段渲染候选表」：缺云端数据时数据栏为空，只留英雄名。
#[test]
fn hero_picks_render_cloud_or_leave_the_stat_empty() {
    let bg = BgVM {
        heroes: vec![hero("TB_BaconShop_HERO_01")],
        hero_picks: Some(vec![
            BgHeroPickVM {
                hero_card_id: "H1".to_string(),
                name: "甲".to_string(),
                avg_place: Some(4.12),
                top4_pct: Some(52.3),
                cloud_n: Some(1200),
                ..BgHeroPickVM::default()
            },
            BgHeroPickVM {
                hero_card_id: "H2".to_string(),
                name: "乙".to_string(),
                ..BgHeroPickVM::default()
            },
        ]),
        ..BgVM::default()
    };
    let picks = panel(&bg, None, &BgPins::default(), &factory())
        .hero_picks
        .expect("两个候选");
    assert_eq!(picks.len(), 2, "两个候选各一行");
    assert_eq!(picks[0].name, "甲");
    assert_eq!(zh(&picks[0].stat), "场均 4.12 · 前四 52.3% · 样本 1200");
    assert_eq!(picks[1].name, "乙");
    assert_eq!(picks[1].stat, UiText::default(), "没有数值就不写");
    let none = BgVM {
        hero_picks: Some(Vec::new()),
        ..BgVM::default()
    };
    assert!(panel(&none, None, &BgPins::default(), &factory())
        .hero_picks
        .is_none());
}

/* ───────────────────────── 头部 / 环境区 / 血线（bgOverlayDom） ───────────────────────── */

/// bgOverlayDom「IR-F-10：对手 MMR 行是可折行的文本行；金币行已移出环境区（D2-30 #4）」：金币只在头部胶囊与它的说明里。
#[test]
fn env_has_mmr_and_shop_while_gold_lives_in_the_header() {
    let mut me = hero("TB_BaconShop_HERO_01");
    me.is_mine = Some(true);
    me.tech_level = Some(3);
    let bg = BgVM {
        heroes: vec![me],
        gold: Some(7),
        gold_next: Some(10),
        blood_gem_atk: Some(2),
        blood_gem_health: Some(2),
        deity_atk: Some(17),
        deity_health: Some(19),
        shop: Some(vec![shop_card("BG_S1"), shop_card("BG_S2")]),
        opp_mmr: Some(vec![
            BgOppMmrVM {
                name: "LongNicknamePlayer".to_string(),
                rating: 6500,
                ..BgOppMmrVM::default()
            },
            BgOppMmrVM {
                name: "另一个对手".to_string(),
                rating: 7200,
                ..BgOppMmrVM::default()
            },
        ]),
        ..BgVM::default()
    };
    let vm = bg_panel_vm(&BgPanelInput {
        bg: &bg,
        pool: None,
        session: None,
        turn: 7,
        game_type: Some("GT_BATTLEGROUNDS"),
        session_pins: &BgPins::default(),
        settings: &factory(),
        ingest: IngestAlertFlags::default(),
    });
    let env = vm.env.expect("环境区");
    assert_eq!(
        env.opp_mmr.as_ref().map(zh).as_deref(),
        Some("LongNicknamePlayer 6500 · 另一个对手 7200"),
        "宿主给的分数逐个列出，不加后缀"
    );
    assert_eq!(env.shop.len(), 2);
    assert!(env.shop.iter().all(|c| !c.want && c.pin.is_none()));
    let sub: Vec<(BgSubChipKind, String, i64)> = vm
        .sub
        .iter()
        .map(|c| (c.kind, zh(&c.text), c.prio))
        .collect();
    assert_eq!(
        sub,
        vec![
            (BgSubChipKind::Turn, "第 4 回合".to_string(), 1),
            (BgSubChipKind::Tier, "酒馆 3".to_string(), 2),
            (BgSubChipKind::Gold, "金币 7".to_string(), 3),
            (BgSubChipKind::Deity, "神祇 17/19".to_string(), 4),
        ],
        "回合按游戏回合（TURN 7 = 第 4 回合）"
    );
    assert_eq!(
        vm.gold_tip.as_ref().map(zh).as_deref(),
        Some("金币 7 · 下回合 10 · 血宝石 +2/+2")
    );

    // 什么都没有：环境区不出；没有金币：没有金币胶囊与说明；回合 0 不出回合胶囊
    let bare = panel(
        &BgVM {
            heroes: vec![hero("H")],
            ..BgVM::default()
        },
        None,
        &BgPins::default(),
        &factory(),
    );
    assert!(bare.env.is_none());
    assert!(bare.sub.is_empty());
    assert!(bare.gold_tip.is_none());
}

/// 商店补三连（TS `bgShopCompletesTriple`：场 + 手已有一对，按根 id 比）与提示合并。
#[test]
fn shop_chip_flags_triples_by_root_id() {
    let bg = BgVM {
        heroes: vec![hero("H")],
        shop: Some(vec![shop_card("CORE_BG_X"), shop_card("BG_Y")]),
        triples_near: Some(vec![BgCardRefVM {
            card_id: "BG_X_G".to_string(),
            name: "X".to_string(),
        }]),
        ..BgVM::default()
    };
    let pins = BgPins {
        minions: strings(&["BG_X"]),
        races: Vec::new(),
    };
    let env = panel(&bg, None, &pins, &factory()).env.expect("环境区");
    assert!(env.shop[0].want);
    assert_eq!(
        env.shop[0].tip.as_ref().map(zh).as_deref(),
        Some("可三连 · 已置顶的随从")
    );
    assert!(!env.shop[1].want);
    assert!(env.shop[1].tip.is_none());
}

#[test]
fn tribes_prefer_available_then_seen() {
    let tribes = tribes_vm(
        Some(strings(&["MURLOC", "BEAST", "ALL", "BOGUS"]).as_slice()),
        Some(strings(&["DRAGON"]).as_slice()),
    )
    .expect("部落条");
    assert!(!tribes.approx);
    assert_eq!(zh(&tribes.label), "部落");
    assert!(tribes.tip.is_none());
    let races: Vec<&str> = tribes.races.iter().map(|c| c.race.as_str()).collect();
    assert_eq!(
        races,
        ["BEAST", "MURLOC"],
        "白名单外 / ALL 不出，按名字排序"
    );
    assert_eq!(
        zh(&tribes.races[0].text),
        "BEAST",
        "字典里没有 race.<名> 时写原名"
    );

    let approx = tribes_vm(
        Some(strings(&[]).as_slice()),
        Some(strings(&["MECH", "DRAGON"]).as_slice()),
    )
    .expect("推导");
    assert!(approx.approx);
    assert_eq!(zh(&approx.label), "种族");
    assert_eq!(
        approx.tip.as_ref().map(zh).as_deref(),
        Some("按已见随从推断")
    );
    assert!(tribes_vm(None, None).is_none());
}

/// 种族 chip 缺种族名时文案留空。
#[test]
fn race_chip_text_blank_without_race() {
    assert_eq!(race_chip("", false).text, UiText::default());
    assert_eq!(zh(&race_chip("MURLOC", false).text), "MURLOC");
}

/// bgOverlayDom「血线只变数字时原位 patch」那条的数据口径：点串按 100×28 画布、单点画成横线；图例带最新值。
#[test]
fn hp_curve_points_legend_and_tip() {
    let point = |turn: i64, mine: i64, opp: Option<i64>| BgHpCurvePointVM { turn, mine, opp };
    let curve = hp_curve_vm(&[point(1, 40, None), point(3, 34, None)]).expect("有曲线");
    assert_eq!(curve.mine_points, "0,2 100,5.6");
    assert!(curve.opp_points.is_none() && curve.opp_legend.is_none());
    assert_eq!(zh(&curve.mine_legend), "我方 34");
    assert_eq!(zh(&curve.tip.title), "血线");
    let rows: Vec<(String, String)> = curve
        .tip
        .rows
        .iter()
        .map(|r| (zh(&r.key), zh(&r.value)))
        .collect();
    assert_eq!(
        rows,
        vec![
            ("第 1 回合".to_string(), "40".to_string()),
            ("第 2 回合".to_string(), "34".to_string()),
        ]
    );

    // 只剩一个点：画成贯穿画布的一小段横线（单点 polyline 不可见）
    let single = hp_curve_vm(&[point(1, 40, None)]).expect("有曲线");
    assert_eq!(single.mine_points, "0,2 100,2");

    // 对手缺省的回合跳过、线段直接连到下一个有值的点；图例取最新的对手值
    let both = hp_curve_vm(&[
        point(1, 40, Some(40)),
        point(3, 34, None),
        point(5, 30, Some(28)),
    ])
    .expect("有曲线");
    assert_eq!(both.opp_points.as_deref(), Some("0,2 100,9.2"));
    assert_eq!(both.opp_legend.as_ref().map(zh).as_deref(), Some("对手 28"));
    assert_eq!(
        both.tip.rows.last().map(|r| zh(&r.value)).as_deref(),
        Some("30 / 28")
    );
    assert!(hp_curve_vm(&[]).is_none());

    // 键值表只列最近 8 个回合
    let long: Vec<BgHpCurvePointVM> = (1..=12).map(|t| point(t, 40, None)).collect();
    assert_eq!(
        hp_curve_vm(&long).expect("有曲线").tip.rows.len(),
        HP_TIP_ROWS
    );
}

/* ───────────────────────── 英雄列表（overlayBgDuoTeamDom 等） ───────────────────────── */

/// overlayBgDuoTeamDom「IR-B-07：Duo 局按前二着色；单人局仍按前四」。
#[test]
fn place_tone_follows_duo_cut() {
    let with_place = |id: &str, place: i64| {
        let mut h = hero(id);
        h.place = Some(place);
        h
    };
    let heroes = vec![
        with_place("H_ME", 3),
        with_place("H_WIN", 1),
        with_place("H_2ND", 2),
        with_place("H_4TH", 4),
        hero("H_NONE"),
    ];
    let tones = |is_duo: bool| -> Vec<Option<BgPlaceTone>> {
        let bg = BgVM {
            heroes: heroes.clone(),
            is_duo: is_duo.then_some(true),
            ..BgVM::default()
        };
        panel(&bg, None, &BgPins::default(), &factory())
            .heroes
            .iter()
            .map(|r| r.place.as_ref().map(|p| p.tone))
            .collect()
    };
    assert_eq!(
        tones(true),
        vec![
            Some(BgPlaceTone::Bottom),
            Some(BgPlaceTone::Top1),
            Some(BgPlaceTone::Top4),
            Some(BgPlaceTone::Bottom),
            None,
        ],
        "Duo 第 2 名是胜、第 3 / 4 名不是「前四」配色；名次未解析不建 tile"
    );
    assert_eq!(
        tones(false),
        vec![
            Some(BgPlaceTone::Top4),
            Some(BgPlaceTone::Top1),
            Some(BgPlaceTone::Top4),
            Some(BgPlaceTone::Top4),
            None,
        ]
    );
}

#[test]
fn hero_row_hp_tier_cloud_trinkets_and_board() {
    let mut h = hero("H");
    h.health = 10;
    h.armor = 3;
    h.place = Some(2);
    h.tech_level = Some(4);
    h.tier_ups = Some(vec![
        BgTierUpVM { tier: 2, turn: 3 },
        BgTierUpVM { tier: 3, turn: 7 },
        BgTierUpVM { tier: 4, turn: 11 },
    ]);
    h.avg_place = Some(4.123);
    h.top4_pct = Some(51.25);
    h.cloud_n = Some(900);
    h.trinkets = Some(vec![
        BgCardRefVM {
            card_id: "T1".to_string(),
            name: "甲".to_string(),
        },
        BgCardRefVM {
            card_id: "T2".to_string(),
            name: "乙".to_string(),
        },
    ]);
    let snap = |turn: i64| BgBoardSnapVM {
        turn,
        cards: Vec::new(),
    };
    h.boards = Some(vec![snap(5), snap(9), snap(9), snap(3)]);
    let row = hero_row(&h, 4, &factory());
    assert_eq!(row.hp_text, "10+3");
    assert!(row.hp_low, "有效生命 13 < 15");
    assert_eq!(
        row.place.as_ref().map(|p| zh(&p.tip)).as_deref(),
        Some("第 2 名")
    );
    let tier = row.tier.expect("有等级");
    assert_eq!(tier.last_up_round, Some(6), "TURN 11 = 第 6 回合");
    assert_eq!(zh(&tier.tip.title), "4 本");
    let ups: Vec<(String, String)> = tier
        .tip
        .rows
        .iter()
        .map(|r| (zh(&r.key), zh(&r.value)))
        .collect();
    assert_eq!(
        ups[0],
        ("T2".to_string(), "第 2 回合".to_string()),
        "全部历史进键值表"
    );
    assert_eq!(ups.len(), 3);
    let cloud = row.cloud.expect("有场均");
    assert_eq!(zh(&cloud.text), "场均 4.12");
    assert_eq!(
        zh(&cloud.tip),
        "前四 51.3% · 样本 900 · Firestone · mmr-100 · last-patch",
        "toFixed(1) 恰好一半取大；冠军缺省不写"
    );
    assert_eq!(row.trinkets.as_deref(), Some("甲 · 乙"));
    let board = row.board.expect("有交手阵容");
    assert_eq!(
        board.latest,
        Some(1),
        "lastBoard 为空：取回合最大的那份，同回合取先出现的"
    );
    let recent: Vec<(i64, String)> = board
        .recent
        .iter()
        .map(|r| (r.index, zh(&r.label)))
        .collect();
    assert_eq!(
        recent,
        vec![
            (1, "第 5 回合".to_string()),
            (2, "第 5 回合".to_string()),
            (0, "第 3 回合".to_string()),
        ],
        "回合倒序最近 3 次"
    );
    assert_eq!(zh(&board.encounters), "交手 4 次");

    // 只有 lastBoard：画它，一次交手、没有历史段；两样都没有：不出浮层
    let mut only_last = hero("L");
    only_last.last_board = Some(vec![BgBoardCardVM {
        card_id: "BG_A".to_string(),
        name: "甲".to_string(),
        ..BgBoardCardVM::default()
    }]);
    let board = hero_row(&only_last, 4, &factory())
        .board
        .expect("有交手阵容");
    assert_eq!(board.latest, None);
    assert!(board.recent.is_empty());
    assert_eq!(zh(&board.encounters), "交手 1 次");
    let plain = hero_row(&hero("P"), 4, &factory());
    assert!(plain.board.is_none() && plain.tier.is_none() && plain.cloud.is_none());
    assert_eq!(plain.hp_text, "30");
    assert!(!plain.hp_low);
    assert!(plain.trinkets.is_none());
}

/* ───────────────────────── 上次战斗 / 今日战棋 ───────────────────────── */

/// bgOverlayDom「D-5 / F2-11：『上次战斗』只剩阵容回看」与 Duo 四列：对手那一列取最近交手的英雄，标题带英雄名与回合。
#[test]
fn last_combat_columns_and_opponent_pick() {
    let minion = |id: &str| BgBoardCardVM {
        card_id: id.to_string(),
        name: id.to_string(),
        cost: 2,
        atk: Some(3),
        health: Some(4),
        ..BgBoardCardVM::default()
    };
    let mut opp = hero("H_OPP");
    opp.is_last_combat_opponent = Some(true);
    opp.boards = Some(vec![BgBoardSnapVM {
        turn: 9,
        cards: vec![minion("BG_O")],
    }]);
    let mut bg = BgVM {
        heroes: vec![hero("H_ME"), opp],
        my_combat_board: Some(BgBoardSnapVM {
            turn: 5,
            cards: vec![minion("BG_A")],
        }),
        ..BgVM::default()
    };
    let combat = last_combat_vm(&bg).expect("有我方盘面");
    let opp_board = combat.opp_board.expect("对手盘面");
    assert_eq!(opp_board.turn, 9);
    assert_eq!(opp_board.cards[0].card_id, "BG_O");
    let titles: Vec<(BgCombatSide, String)> = combat
        .columns
        .iter()
        .map(|c| (c.side, zh(&c.title)))
        .collect();
    assert_eq!(
        titles,
        vec![
            (BgCombatSide::Mine, "我方 · 第 3 回合".to_string()),
            (BgCombatSide::Opp, "对手 · H_OPP · 第 5 回合".to_string()),
        ]
    );

    // Duo：我方队友 / 对方队友列只在有冻结盘面时出；没有英雄名只写列名，回合 0 不写回合
    bg.duo_boards = Some(BgDuoBoardsVM {
        my_teammate: Some(BgDuoBoardVM {
            hero_card_id: None,
            hero_name: Some("队友英雄".to_string()),
            board: BgBoardSnapVM {
                turn: 4,
                cards: Vec::new(),
            },
        }),
        opp_teammate: Some(BgDuoBoardVM {
            hero_card_id: None,
            hero_name: None,
            board: BgBoardSnapVM::default(),
        }),
    });
    let combat = last_combat_vm(&bg).expect("有盘面");
    let sides: Vec<BgCombatSide> = combat.columns.iter().map(|c| c.side).collect();
    assert_eq!(
        sides,
        vec![
            BgCombatSide::Mine,
            BgCombatSide::MyTeammate,
            BgCombatSide::Opp,
            BgCombatSide::OppTeammate,
        ]
    );
    assert_eq!(
        zh(&combat.columns[1].title),
        "我方队友 · 队友英雄 · 第 2 回合"
    );
    assert_eq!(
        zh(&combat.columns[3].title),
        "bg.oppTeammateBoard",
        "字典缺键按键名写"
    );

    // 双方都没有盘面：整块不出；只有我方盘面：对手列照出、没有盘面
    assert!(last_combat_vm(&BgVM {
        heroes: vec![hero("H")],
        ..BgVM::default()
    })
    .is_none());
    let mine_only = last_combat_vm(&BgVM {
        heroes: vec![hero("H")],
        my_combat_board: Some(BgBoardSnapVM::default()),
        ..BgVM::default()
    })
    .expect("有我方快照");
    assert!(mine_only.opp_board.is_none());
    assert_eq!(zh(&mine_only.columns[1].title), "对手");
}

fn session_of(session: &SessionRecapVM, game_type: &str, show: bool) -> Option<BgSessionLineVM> {
    let s = settings_of(&json!({ "showSession": show }));
    bg_panel_vm(&BgPanelInput {
        bg: &BgVM::default(),
        pool: None,
        session: Some(session),
        turn: 3,
        game_type: Some(game_type),
        session_pins: &BgPins::default(),
        settings: &s,
        ingest: IngestAlertFlags::default(),
    })
    .session
}

/// overlayBgSessionDuoDom「IR-B-06：战棋面板今日一行——Duo 局看 Duo 桶，单人局单人优先，只打 Duo 时看 Duo 桶」。
#[test]
fn session_line_picks_the_bucket() {
    let both = SessionRecapVM {
        bg_games: 2,
        bg_avg_place: Some(3.5),
        bg_top1: Some(0),
        bg_top4: Some(1),
        bg_rating_delta: Some(20),
        bg_places: Some(vec![1, 0, 0, 1, 1, 0, 0, 0]),
        bg_duo_games: Some(3),
        bg_duo_avg_place: Some(2.3),
        bg_duo_top1: Some(1),
        bg_duo_top2: Some(2),
        bg_duo_rating_delta: Some(-15),
        ..SessionRecapVM::default()
    };
    let duo = session_of(&both, "GT_BATTLEGROUNDS_DUO", true).expect("Duo 局有今日一行");
    assert_eq!(duo.bucket, SessionBgBucket::Duo);
    assert_eq!(
        zh(&duo.text),
        "Duo 场均 2.3 · Duo 第一 ×1 · Duo 前二 ×2 · Duo 分 -15"
    );
    let keys: Vec<&str> = duo.metrics.iter().map(|m| m.label_key.as_str()).collect();
    assert_eq!(
        keys,
        [
            "session.duoAvg",
            "session.duoTop1",
            "session.duoTop2",
            "session.duoRating"
        ]
    );
    assert_eq!(
        duo.places.as_deref(),
        Some("1×1 · 4×1 · 5×1"),
        "名次分布照 TS 读单人桶的 bgPlaces"
    );

    let solo = session_of(&both, "GT_BATTLEGROUNDS", true).expect("单人局有今日一行");
    assert_eq!(solo.bucket, SessionBgBucket::Solo);
    assert_eq!(zh(&solo.text), "场均 3.5 · 吃鸡 ×0 · 前四 ×1 · 分数 +20");

    // 今天只打了 Duo（单人桶为空）：哪怕此刻是单人局也看 Duo 桶，不整行消失
    let only_duo = SessionRecapVM {
        bg_duo_games: Some(2),
        bg_duo_avg_place: Some(1.5),
        bg_duo_top1: Some(1),
        bg_duo_top2: Some(2),
        ..SessionRecapVM::default()
    };
    let line = session_of(&only_duo, "GT_BATTLEGROUNDS", true).expect("只打 Duo 也有一行");
    assert_eq!(line.bucket, SessionBgBucket::Duo);
    assert!(zh(&line.text).starts_with("Duo 场均 1.5"));

    // 今日会话关着 / 今天没打战棋：收起
    assert!(session_of(&both, "GT_BATTLEGROUNDS", false).is_none());
    assert!(session_of(&SessionRecapVM::default(), "GT_BATTLEGROUNDS", true).is_none());
}

/// NEW-r10-panels-02（r13）：今日战棋一行与卡组面板「今日」胶囊同一「键 + 值」形状——四项都是带 `{n}` 的短句，
/// `labelTemplate` 恒为 `true`，且两种语言的键文案确实带 `{n}`、按 TS `label` 裁剪后不空（卡组面板侧的同一守卫在
/// `deck_panel::tests::session_row_template_flag_matches_locale_placeholder`）。
#[test]
fn session_metrics_share_the_template_row_shape() {
    let full = SessionRecapVM {
        bg_games: 2,
        bg_avg_place: Some(3.5),
        bg_top1: Some(0),
        bg_top4: Some(1),
        bg_rating_delta: Some(20),
        bg_duo_games: Some(3),
        bg_duo_avg_place: Some(2.3),
        bg_duo_top1: Some(1),
        bg_duo_top2: Some(2),
        bg_duo_rating_delta: Some(-15),
        ..SessionRecapVM::default()
    };
    let solo = session_of(&full, "GT_BATTLEGROUNDS", true).expect("单人局有今日一行");
    let duo = session_of(&full, "GT_BATTLEGROUNDS_DUO", true).expect("Duo 局有今日一行");
    let metrics: Vec<&BgSessionMetricVM> = solo.metrics.iter().chain(duo.metrics.iter()).collect();
    assert_eq!(metrics.len(), 8, "两桶各四项");
    let v = serde_json::to_value(metrics[0]).expect("序列化");
    assert_eq!(
        v["labelTemplate"], true,
        "线上形状与 SessionPillRowVM 同名同义"
    );
    for lang in ["zh-CN", "en-US"] {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../locales")
            .join(format!("{lang}.json"));
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("读 {} 失败：{e}", path.display()));
        let dict: serde_json::Map<String, Value> =
            serde_json::from_str(&text).expect("字典是扁平的 JSON 对象");
        for m in &metrics {
            assert_eq!(m.label_template, Some(true), "{}", m.label_key);
            let raw = dict
                .get(&m.label_key)
                .and_then(Value::as_str)
                .unwrap_or_else(|| panic!("{lang} 缺键 {}", m.label_key));
            assert!(
                raw.contains("{n}"),
                "{lang} {}：不是短句模板（{raw}）",
                m.label_key
            );
            let cut = raw.replace("{n}", "");
            let cut = cut.trim_end();
            let cut = cut.strip_suffix('×').unwrap_or(cut).trim();
            assert!(
                !cut.is_empty() && !cut.contains('{'),
                "{lang} {}：键 {cut:?}",
                m.label_key
            );
        }
    }
}

/// NEW-r10-panels-06 / IR-F-07（TS `overlayBg.ts` `renderBgAlert` + `shared/overlay/panel.ts` `ingestAlertKeys`）：战棋面板
/// 告警行只有「整局视图可能不可信」三条，判定与卡组面板同一份（`IngestAlertFlags::of`），按紧要程度排好（err 在 warn 前、
/// 同档保持出处顺序）；一条都没有时缺省。追赶丢事件只在局内算，日志摄入错误是空串不算。
#[test]
fn bg_alert_line_carries_the_three_ingest_alerts() {
    use crate::types::{GameVM, HsVM, StatusTone};

    let game = GameVM {
        in_game: true,
        local_unresolved: Some(true),
        pending_overflow: Some(true),
        ..GameVM::default()
    };
    let hs = HsVM {
        log_ingest_error: Some("tail failed".to_string()),
        ..HsVM::default()
    };
    let flags = IngestAlertFlags::of(&game, &hs);
    assert_eq!(
        flags,
        IngestAlertFlags {
            local_unresolved: true,
            pending_overflow: true,
            log_ingest: true,
        }
    );
    let vm = bg_panel_vm(&BgPanelInput {
        bg: &BgVM::default(),
        pool: None,
        session: None,
        turn: 3,
        game_type: Some("GT_BATTLEGROUNDS"),
        session_pins: &BgPins::default(),
        settings: &factory(),
        ingest: flags,
    });
    let alerts: Vec<(StatusTone, String)> = vm
        .alerts
        .expect("有告警行")
        .into_iter()
        .map(|a| (a.tone, a.text.key.unwrap_or_default()))
        .collect();
    assert_eq!(
        alerts,
        [
            (StatusTone::Err, "overlay.localUnresolved".to_string()),
            (StatusTone::Err, "overlay.logIngest".to_string()),
            (StatusTone::Warn, "overlay.pendingOverflow".to_string()),
        ]
    );
    // 局外的追赶丢事件不算；空的日志摄入错误不算；三条都不成立 → 缺省（收起，线上不写这个键）
    let quiet = IngestAlertFlags::of(
        &GameVM {
            in_game: false,
            pending_overflow: Some(true),
            ..GameVM::default()
        },
        &HsVM {
            log_ingest_error: Some(String::new()),
            ..HsVM::default()
        },
    );
    assert_eq!(quiet, IngestAlertFlags::default());
    let vm = panel(&BgVM::default(), None, &BgPins::default(), &factory());
    assert_eq!(vm.alerts, None);
    let wire = serde_json::to_value(&vm).expect("序列化");
    assert!(wire.get("alerts").is_none(), "缺省不写出");
}

#[test]
fn places_summary_lists_only_seen_places() {
    assert_eq!(bg_places_summary(None), None);
    assert_eq!(bg_places_summary(Some(&[0_i64, 0][..])), None);
    assert_eq!(
        bg_places_summary(Some(&[2_i64, 0, 1][..])).as_deref(),
        Some("1×2 · 3×1")
    );
}

/* ───────────────────────── 随从池（overlayBgPoolDom） ───────────────────────── */

/// overlayBgPoolDom 两条用例的宿主侧：种族 chips 只列本局池里的种族（按名字排序），筛选回落由
/// `hm_contract::bg_panel::bg_pool_effective_race` 按这份 chips 判定。
#[test]
fn pool_race_chips_list_this_game_only() {
    let pool = |races: &[&str]| BgPoolVM {
        tiers: vec![BgPoolTierVM {
            tier: 1,
            minions: races
                .iter()
                .enumerate()
                .map(|(i, r)| pool_minion(&format!("BG_{r}_{i}"), r))
                .collect(),
        }],
    };
    let chips = pool_vm(&pool(&["MURLOC"][..]), &BgPins::default()).races;
    assert_eq!(
        bg_pool_effective_race(Some("MURLOC"), &chips),
        Some("MURLOC")
    );
    // 新局鱼人轮空：上局选中的鱼人回落「全部」
    let chips = pool_vm(&pool(&["DEMON", "BEAST"][..]), &BgPins::default()).races;
    let names: Vec<&str> = chips.iter().map(|c| c.race.as_str()).collect();
    assert_eq!(names, ["BEAST", "DEMON"]);
    assert_eq!(bg_pool_effective_race(Some("MURLOC"), &chips), None);
    assert_eq!(bg_pool_effective_race(Some("BEAST"), &chips), Some("BEAST"));
}

/* ───────────────────────── JS 数字口径 ───────────────────────── */

/// `toFixed` 按精确十进制展开、恰好一半取大；`Math.round(x*10)/10` 的写法与 JS 数字串一致。
#[test]
fn js_number_formatting_matches_ts() {
    for (x, digits, want) in [
        (3.7696, 2, "3.77"),
        (33.61, 0, "34"),
        (3.456, 2, "3.46"),
        (4.0, 2, "4.00"),
        (51.25, 1, "51.3"),
        (0.125, 2, "0.13"),
        (1.005, 2, "1.00"),
        (2.3333, 2, "2.33"),
        (200.0 / 3.0, 0, "67"),
        (12.4, 0, "12"),
        (-0.004, 2, "-0.00"),
    ] {
        assert_eq!(js_to_fixed(x, digits), want, "{x}.toFixed({digits})");
    }
    assert_eq!(js_round1(33.333), "33.3");
    assert_eq!(js_round1(5.6), "5.6");
    assert_eq!(js_round1(100.0), "100");
    assert_eq!(js_round1(0.0), "0");
}

/// 血线坐标按 JS `String(Math.round(x * 10) / 10)`：x·10 恰为 0.49999999999999994 时 `Math.round` 得 0（写成
/// `(x + 0.5).floor()` 会进成 1）；落到 [−0.05, 0) 的 −0 照 `String(-0)` 写 0；非有限值照 JS 写 `Infinity`。
#[test]
fn hp_coordinates_round_like_math_round() {
    assert_eq!(js_round1(0.049999999999999996), "0");
    assert_eq!(js_round1(-0.04), "0");
    assert_eq!(js_round1(f64::INFINITY), "Infinity");
}

/// 置顶种族去首尾空白按 JS `trim`：U+FEFF 与全角空格去掉，U+0085（NEL）不是 JS 空白、照留。
#[test]
fn pin_race_trims_like_js() {
    assert_eq!(bg_pin_race("\u{feff} beast \u{3000}"), "BEAST");
    assert_eq!(bg_pin_race("\u{85}beast"), "\u{85}BEAST");
}
