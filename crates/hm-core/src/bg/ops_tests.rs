use super::*;
use crate::cards_db::CardData;
use crate::log::power::PowerLogParser;
use crate::test_support::scenario::{header, lines};
use crate::test_support::{BgPoolRule, MapCardsDb};

/// 最小卡库：只喂战棋要的四项（type / name / cost / races / techLevel）。
///
/// 共用替身：精确 id、不查 dbf、非标准，随从池 = 有 techLevel 的卡减去排除名单
/// （金卡 `TB_BaconUps_*` 之类带等级却不在池里）。
type FakeDb = MapCardsDb;

fn fake_db() -> FakeDb {
    MapCardsDb {
        dbf_lookup: false,
        standard_sets: false,
        bg_pool: BgPoolRule::TechLevelExcept(Vec::new()),
        ..MapCardsDb::default()
    }
}

/// 造卡的便捷方法（扩展 trait：不在共用替身上加只服务本文件的固有方法）。
trait FakeDbExt: Sized {
    fn with(self, id: &str, card_type: &str, cost: i64, tier: Option<i64>) -> Self;
    fn with_races(self, id: &str, tier: i64, races: &[&str]) -> Self;
    /// 带 techLevel 但不在随从池里的卡。
    fn exclude_from_pool(&mut self, id: &str);
}

impl FakeDbExt for FakeDb {
    fn with(mut self, id: &str, card_type: &str, cost: i64, tier: Option<i64>) -> Self {
        self.cards.insert(
            id.to_string(),
            CardData {
                id: id.to_string(),
                name: format!("卡{id}"),
                cost,
                card_type: Some(card_type.to_string()),
                tech_level: tier,
                ..CardData::default()
            },
        );
        self
    }

    fn with_races(mut self, id: &str, tier: i64, races: &[&str]) -> Self {
        self.cards.insert(
            id.to_string(),
            CardData {
                id: id.to_string(),
                name: format!("卡{id}"),
                card_type: Some("MINION".into()),
                races: Some(races.iter().map(|r| (*r).to_string()).collect()),
                tech_level: Some(tier),
                ..CardData::default()
            },
        );
        self
    }

    fn exclude_from_pool(&mut self, id: &str) {
        if let BgPoolRule::TechLevelExcept(excluded) = &mut self.bg_pool {
            excluded.push(id.to_string());
        }
    }
}

/// 上下文字段单独一层：`ops` 与 `cs` 是两个字段，借用互不相干
/// （`h.ops.bg_pool_vm(&h.cs.ctx(db))` 才借得动）。
#[derive(Debug, Default)]
struct Cs {
    my_hand: IndexMap<i64, String>,
    player_names: IndexMap<i64, String>,
    empty_i64: IndexMap<i64, i64>,
    ench_parent: IndexMap<i64, i64>,
    ench_cards: IndexMap<i64, String>,
    game_type: String,
    turn: i64,
}

impl Cs {
    fn ctx<'a>(&'a self, cards: &'a dyn CardsDb) -> BgContext<'a> {
        BgContext {
            cards,
            my_player_id: 1,
            game_type: Some(&self.game_type),
            turn: self.turn,
            in_game: true,
            my_hand: &self.my_hand,
            player_names: &self.player_names,
            ench_parent: &self.ench_parent,
            ench_cards: &self.ench_cards,
            script_data_num1: &self.empty_i64,
            script_data_num2: &self.empty_i64,
        }
    }
}

struct Harness {
    ops: BgOps,
    cs: Cs,
    tracker: crate::tracker::Tracker,
}

impl Harness {
    fn new(game_type: &str) -> Self {
        let mut ops = BgOps::new();
        ops.session_mut().bg_mode = true;
        let mut tracker =
            crate::tracker::Tracker::new(Box::new(fake_db())).with_bg(Box::new(BgOps::new()));
        tracker.cs.my_player_id = 1;
        tracker.cs.game.in_game = true;
        tracker.cs.meta.game_type = Some(game_type.to_string());
        Self {
            ops,
            tracker,
            cs: Cs {
                game_type: game_type.to_string(),
                ..Cs::default()
            },
        }
    }

    fn feed(&mut self, db: &FakeDb, ev: &PowerEvent) {
        // 事件经生产分派；保留直接操作领域状态的测试安排和只读检查。
        self.tracker.set_cards(Box::new(db.clone()));
        self.tracker.bg = std::mem::take(&mut self.ops.session);
        self.tracker.cs.game.turn = self.cs.turn;
        self.tracker.cs.my_hand.clone_from(&self.cs.my_hand);
        self.tracker
            .cs
            .player_names
            .clone_from(&self.cs.player_names);
        self.tracker.cs.ench_parent.clone_from(&self.cs.ench_parent);
        self.tracker.cs.ench_cards.clone_from(&self.cs.ench_cards);
        self.tracker
            .feed_power_events(std::slice::from_ref(ev), false, true);
        self.ops.session = std::mem::take(&mut self.tracker.bg);
        self.ops.bump_pool_seen_rev();
        self.cs.turn = self.tracker.cs.game.turn;
        self.cs.my_hand.clone_from(&self.tracker.cs.my_hand);
        self.cs
            .player_names
            .clone_from(&self.tracker.cs.player_names);
        self.cs.ench_parent.clone_from(&self.tracker.cs.ench_parent);
        self.cs.ench_cards.clone_from(&self.tracker.cs.ench_cards);
    }
}

/// 解析器发出的区移动：`CREATED→to` 是开局定义，其余先在 `from` 建实体再改区。
fn zone(entity_id: i64, card_id: &str, controller: i64, from: &str, to: &str) -> PowerEvent {
    typed_zone(entity_id, card_id, controller, from, to, "MINION")
}

fn typed_zone(
    entity_id: i64,
    card_id: &str,
    controller: i64,
    from: &str,
    to: &str,
    card_type: &str,
) -> PowerEvent {
    let mut p = PowerLogParser::new();
    header(&mut p);
    let text = if from == "CREATED" {
        format!(
            "+{entity_id} {card_id}\n:p={controller}\n:t={card_type}\n:z={to}\n@1 STEP=MAIN_ACTION"
        )
    } else {
        format!(
            "+{entity_id} {card_id}\n:p={controller}\n:t={card_type}\n:z={from}\n@1 STEP=MAIN_READY\n@{entity_id} z={to}"
        )
    };
    lines(&mut p, &text)
        .into_iter()
        .rev()
        .find(|e| {
            matches!(
                e,
                PowerEvent::Zone {
                    entity_id: id,
                    from: f,
                    to: t,
                    ..
                } if *id == entity_id && f == from && t == to
            )
        })
        .expect("parser zone")
}

fn tag(entity_id: i64, controller: i64, card_id: &str, tag: &str, value: i64) -> PowerEvent {
    PowerEvent::EntityTag {
        pending_one_mana_cancelled: false,
        pending_two_mana_cancelled: false,
        cached_cost: false,
        whispers_cost_blocks: Vec::new(),
        entity_id,
        controller,
        card_id: card_id.to_string(),
        tag: tag.to_string(),
        value,
        card_type: None,
        zone: Some("PLAY".to_string()),
    }
}

/// 只记我方占用。商店阶段酒馆座位上的随从是 Bob 的商店，不开盘面收集。
#[test]
fn pool_holding_counts_my_side_only() {
    let db = fake_db().with("BG_A", "MINION", 0, Some(1));
    let mut h = Harness::new("GT_BATTLEGROUNDS");
    h.feed(&db, &turn_at(1, 1));
    h.feed(&db, &zone(50, "BG_A", 1, "HAND", "PLAY"));
    assert_eq!(h.ops.session().bg_pool_seen.get("BG_A"), Some(&1));
    // 酒馆座位（9）的同名随从不计
    h.feed(&db, &zone(51, "BG_A", SEAT, "CREATED", "PLAY"));
    assert_eq!(h.ops.session().bg_pool_seen.get("BG_A"), Some(&1));
    assert!(
        !h.ops.session().bg_board_collecting,
        "商店阶段的座位随从不是对手阵容"
    );
    assert!(h.ops.session().bg_shop.contains_key(&51), "而是商店");
}

/// 卖出 / 回手自动回补——日志里并没有「卖出」这个事件，靠的就是离场释放。
#[test]
fn pool_holding_refunds_on_leave() {
    let db = fake_db().with("BG_A", "MINION", 0, Some(1));
    let mut h = Harness::new("GT_BATTLEGROUNDS");
    h.feed(&db, &zone(50, "BG_A", 1, "HAND", "PLAY"));
    assert_eq!(h.ops.session().bg_pool_seen.get("BG_A"), Some(&1));
    h.feed(&db, &zone(50, "BG_A", 1, "PLAY", "SETASIDE"));
    assert_eq!(h.ops.session().bg_pool_seen.get("BG_A"), None);
}

/// 三连守恒：金卡占 3 份。
#[test]
fn golden_minion_holds_three_copies() {
    let db = fake_db().with("BG_A", "MINION", 0, Some(1));
    let mut h = Harness::new("GT_BATTLEGROUNDS");
    h.feed(&db, &zone(60, "BG_A_G", 1, "HAND", "PLAY"));
    assert_eq!(
        h.ops.session().bg_pool_seen.get("BG_A"),
        Some(&BG_GOLDEN_POOL_COPIES),
        "金卡按基础 id 记 3 份"
    );
}

/// 战斗阶段整段不记账（离场不释放、新进 PLAY 不计），回到商店按场上 + 手牌重算。
#[test]
fn combat_window_does_not_refund_pool_holding() {
    let db = fake_db().with("BG_A", "MINION", 0, Some(1));
    let mut h = Harness::new("GT_BATTLEGROUNDS");
    h.feed(&db, &turn_at(1, 1));
    h.feed(&db, &zone(50, "BG_A", 1, "HAND", "PLAY"));
    h.feed(&db, &turn_at(2, SEAT));
    assert!(h.ops.session().bg_in_combat, "偶数回合是战斗");
    h.feed(&db, &zone(50, "BG_A", 1, "PLAY", "GRAVEYARD"));
    assert_eq!(
        h.ops.session().bg_pool_seen.get("BG_A"),
        Some(&1),
        "战斗中阵亡不回补"
    );
    h.feed(&db, &turn_at(3, 1));
    assert_eq!(
        h.ops.session().bg_pool_seen.get("BG_A"),
        None,
        "回到商店按场上重算：它已不在场"
    );
}

/// 按可用部落过滤；Duo 的「余 n」照常给出。
#[test]
fn pool_vm_filters_races_and_flags_duo_doubt() {
    let db = fake_db()
        .with_races("BG_M", 1, &["MURLOC"])
        .with_races("BG_K", 1, &["MECH"])
        .with_races("BG_N", 1, &[]);
    let mut h = Harness::new("GT_BATTLEGROUNDS");
    // 部落未知 → 不过滤
    let vm = h.ops.bg_pool_vm(&h.cs.ctx(&db)).expect("战棋局必有池");
    assert_eq!(vm.tiers[0].minions.len(), 3);
    assert_eq!(vm.tiers[0].minions[0].remaining, Some(15), "T1 共 15 份");

    h.ops
        .session_mut()
        .bg_available_races
        .insert("MECH".to_string());
    h.ops.bump_pool_seen_rev();
    let vm = h.ops.bg_pool_vm(&h.cs.ctx(&db)).expect("池");
    let ids: Vec<&str> = vm.tiers[0]
        .minions
        .iter()
        .map(|m| m.card_id.as_str())
        .collect();
    assert_eq!(
        ids,
        vec!["BG_K", "BG_N"],
        "轮出的鱼人不再占列表，中立恒保留"
    );

    // Duo 份数表与单人相同，「余 n」照常给出
    let mut duo = Harness::new("GT_BATTLEGROUNDS_DUO");
    let vm = duo.ops.bg_pool_vm(&duo.cs.ctx(&db)).expect("池");
    assert_eq!(vm.tiers[0].minions[0].remaining, Some(15));
}

/// 本构建不提供战斗模拟，`BgVM` 序列化出来没有任何 `sim*` 键
/// （此前恒带 `simUnsupportedReason: "unsupported"`，悬浮层据此常驻一行「暂不支持」）。
#[test]
fn bg_vm_carries_no_simulation_keys() {
    let db = fake_db();
    let h = Harness::new("GT_BATTLEGROUNDS");
    let vm = h.ops.bg_vm(&h.cs.ctx(&db)).expect("战棋局必有 VM");
    let json = serde_json::to_value(&vm).expect("序列化");
    let sim_keys: Vec<&String> = json
        .as_object()
        .expect("对象")
        .keys()
        .filter(|k| k.starts_with("sim"))
        .collect();
    assert!(sim_keys.is_empty(), "BgVM 不得再带模拟字段：{sim_keys:?}");

    let mut off = BgOps::new();
    assert!(off.bg_vm(&h.cs.ctx(&db)).is_none(), "非战棋局 VM 为 null");
    assert!(off.bg_pool_vm(&h.cs.ctx(&db)).is_none());
}

/// 英雄选择候选只在对局早期收；选定后离手即清。
#[test]
fn hero_picks_only_before_turn_cutoff() {
    let db = fake_db();
    let mut h = Harness::new("GT_BATTLEGROUNDS");
    let pick = hero_zone(70, "TB_BaconShop_HERO_11", 1, "CREATED", "HAND");
    h.feed(&db, &pick);
    assert_eq!(h.ops.session().bg_hero_picks.len(), 1);

    // 选定：离开 HAND 即从候选里摘掉
    h.feed(
        &db,
        &hero_zone(70, "TB_BaconShop_HERO_11", 1, "HAND", "PLAY"),
    );
    assert!(h.ops.session().bg_hero_picks.is_empty());

    // 局中换皮肤不算候选
    h.cs.turn = HERO_PICK_MAX_TURN + 1;
    h.feed(&db, &pick);
    assert!(h.ops.session().bg_hero_picks.is_empty());
}

/// Dark Gift：卡库名单优先，名单缺失时退回 BG36 礼品附魔 id 形态。
#[test]
fn dark_gift_falls_back_to_id_shape() {
    let db = fake_db();
    let mut h = Harness::new("GT_BATTLEGROUNDS");
    let ctx_db: &FakeDb = &db;
    h.ops.note_bg_dark_gift("BG36_110", &h.cs.ctx(ctx_db));
    assert!(!h.ops.session().bg_dark_gift_seen);
    h.ops
        .note_bg_dark_gift("BG36_MidGameEffect_007e", &h.cs.ctx(ctx_db));
    assert!(h.ops.session().bg_dark_gift_seen);

    let listed = FakeDb {
        dark_gifts: vec!["WHATEVER".into()],
        ..fake_db()
    };
    let mut h2 = Harness::new("GT_BATTLEGROUNDS");
    let listed_db: &FakeDb = &listed;
    h2.ops.note_bg_dark_gift("WHATEVER", &h2.cs.ctx(listed_db));
    assert!(h2.ops.session().bg_dark_gift_seen);
}

/// 血线走 `bg_hero_hp` 这**唯一**一份有效生命算法；英雄行只给展示用生命 + 护甲两栏
/// （不带 `effectiveHealth`：它原本只喂手动模拟，随模拟一并删掉）。
#[test]
fn hp_curve_and_hero_row_share_one_effective_health() {
    let db = fake_db();
    let mut h = Harness::new("GT_BATTLEGROUNDS");
    h.feed(&db, &tag(10, 1, "TB_BaconShop_HERO_01", "HEALTH", 40));
    h.feed(&db, &tag(10, 1, "TB_BaconShop_HERO_01", "DAMAGE", 12));
    h.feed(&db, &tag(10, 1, "TB_BaconShop_HERO_01", "ARMOR", 5));
    h.cs.turn = 3;
    let ctx_db: &FakeDb = &db;
    h.ops.note_bg_hp_curve(&h.cs.ctx(ctx_db));
    let vm = h.ops.bg_vm(&h.cs.ctx(ctx_db)).expect("VM");
    assert_eq!(vm.heroes[0].health, 28, "展示用剩余生命不含护甲");
    assert_eq!(vm.heroes[0].armor, 5);
    assert_eq!(
        vm.heroes[0].health + vm.heroes[0].armor,
        33,
        "两栏相加即有效生命"
    );
    assert_eq!(
        vm.hp_curve.as_deref(),
        Some(
            &[BgHpCurvePointVM {
                turn: 3,
                mine: 33,
                opp: None
            }][..]
        ),
        "血线记的是有效生命，与英雄行同一算法"
    );
}

/// `NEXT_OPPONENT_PLAYER_ID` 改的是全体英雄的「下个对手」标记（按大厅 PLAYER_ID）。
#[test]
fn next_opponent_flag_is_refreshed_for_all_heroes() {
    let db = fake_db();
    let mut h = Harness::new("GT_BATTLEGROUNDS");
    h.feed(&db, &tag(10, 1, "TB_BaconShop_HERO_01", "HEALTH", 40));
    lobby_hero(&mut h, &db, 11, "TB_BaconShop_HERO_02", 2);
    lobby_hero(&mut h, &db, 12, "TB_BaconShop_HERO_03", 3);
    h.feed(&db, &tag(2, 1, "", "NEXT_OPPONENT_PLAYER_ID", 3));
    let flagged: Vec<i64> = h
        .ops
        .session()
        .heroes_bg
        .values()
        .filter(|hero| hero.is_next_opponent)
        .map(|hero| hero.player_id)
        .collect();
    assert_eq!(flagged, vec![3]);
    h.feed(&db, &tag(2, 1, "", "NEXT_OPPONENT_PLAYER_ID", 2));
    let flagged: Vec<i64> = h
        .ops
        .session()
        .heroes_bg
        .values()
        .filter(|hero| hero.is_next_opponent)
        .map(|hero| hero.player_id)
        .collect();
    assert_eq!(flagged, vec![2], "旧标记必须清掉");
}

/// 一局结束整份换新。
#[test]
fn reset_after_game_clears_everything() {
    let db = fake_db().with("BG_A", "MINION", 0, Some(1));
    let mut h = Harness::new("GT_BATTLEGROUNDS");
    h.feed(&db, &zone(50, "BG_A", 1, "HAND", "PLAY"));
    assert!(!h.ops.session().bg_pool_seen.is_empty());
    h.ops.reset_after_game();
    assert!(h.ops.session().bg_pool_seen.is_empty());
    assert!(!h.ops.session().bg_mode);
    assert!(h.ops.session().heroes_bg.is_empty());
}

/// 酒馆座位的 playerId（真实日志里 PlayerID 10 / 11 / 13 之类，这里取 9）。
const SEAT: i64 = 9;

/// GameEntity `TURN` 事件：奇数商店、偶数战斗。
fn turn_at(turn: i64, current_player_id: i64) -> PowerEvent {
    PowerEvent::Turn {
        turn,
        current_player_id,
    }
}

/// 酒馆座位 SETASIDE 里的排行榜英雄：`PLAYER_ID` 先到，再带 HEALTH（真实日志的块内顺序）。
fn lobby_hero(h: &mut Harness, db: &FakeDb, eid: i64, card: &str, pid: i64) {
    let mut id_tag = tag(eid, SEAT, card, "PLAYER_ID", pid);
    if let PowerEvent::EntityTag {
        card_type, zone, ..
    } = &mut id_tag
    {
        *card_type = Some("HERO".to_string());
        *zone = Some("SETASIDE".to_string());
    }
    h.feed(db, &id_tag);
    let mut hp = tag(eid, SEAT, card, "HEALTH", 40);
    if let PowerEvent::EntityTag {
        card_type, zone, ..
    } = &mut hp
    {
        *card_type = Some("HERO".to_string());
        *zone = Some("SETASIDE".to_string());
    }
    h.feed(db, &hp);
}

/// 构造目标控制者未知（0）的战棋攻击事件；本组用例只给出攻击者。
fn attack() -> PowerEvent {
    PowerEvent::Attack {
        attacker_controller: 1,
        attacker_is_hero: false,
        target_controller: 0,
        target_is_hero: false,
        target_has_divine_shield: None,
        has_redirect_target: None,
        attack_resolution: None,
        secret_action: None,
    }
}

/// 一轮「商店 → 战斗 → 商店」的真实形态：开战时把我方场上随从复制到 SETASIDE，
/// 原实体上场战斗、战后移出对局，副本在下个商店回合之前进 PLAY 成为真身。
/// `board` 是开战时我方场上的 `(原实体, 副本实体, cardId)`。返回时已回到商店阶段。
fn run_one_combat(h: &mut Harness, db: &FakeDb, turn: i64, board: &[(i64, i64, &str)]) {
    h.feed(db, &turn_at(turn, SEAT));
    for (_, copy, card) in board {
        h.feed(db, &zone(*copy, card, 1, "CREATED", "SETASIDE"));
    }
    h.feed(db, &attack());
    for (orig, _, card) in board {
        h.feed(db, &zone(*orig, card, 1, "PLAY", "REMOVEDFROMGAME"));
    }
    for (_, copy, card) in board {
        h.feed(db, &zone(*copy, card, 1, "SETASIDE", "PLAY"));
    }
    h.feed(db, &turn_at(turn + 1, 1));
}

/// 战后商店阶段卖出（副本离场）必须回补。
#[test]
fn shop_phase_after_combat_refunds_sold_minion() {
    let db = fake_db().with("BG_A", "MINION", 0, Some(1));
    let mut h = Harness::new("GT_BATTLEGROUNDS");
    h.feed(&db, &turn_at(1, 1));
    h.feed(&db, &zone(50, "BG_A", 1, "HAND", "PLAY"));
    run_one_combat(&mut h, &db, 2, &[(50, 90, "BG_A")]);
    assert!(!h.ops.session().bg_in_combat, "回到商店即出战斗");
    assert_eq!(h.ops.session().bg_pool_seen.get("BG_A"), Some(&1));
    h.feed(&db, &zone(90, "BG_A", 1, "PLAY", "SETASIDE"));
    assert_eq!(
        h.ops.session().bg_pool_seen.get("BG_A"),
        None,
        "战后商店阶段卖出副本必须回补"
    );
}

/// 战后商店阶段三连——两张副本 + 新买一张离场 −3、金卡入手 +3，净 3 份（余 12）。
#[test]
fn triple_in_shop_after_combat_holds_three_copies() {
    let db = fake_db().with("BG_A", "MINION", 0, Some(1));
    let mut h = Harness::new("GT_BATTLEGROUNDS");
    h.feed(&db, &turn_at(1, 1));
    h.feed(&db, &zone(50, "BG_A", 1, "HAND", "PLAY"));
    h.feed(&db, &zone(51, "BG_A", 1, "HAND", "PLAY"));
    run_one_combat(&mut h, &db, 2, &[(50, 90, "BG_A"), (51, 91, "BG_A")]);
    h.feed(&db, &zone(52, "BG_A", 1, "SETASIDE", "HAND"));
    h.feed(&db, &zone(90, "BG_A", 1, "PLAY", "SETASIDE"));
    h.feed(&db, &zone(91, "BG_A", 1, "PLAY", "SETASIDE"));
    h.feed(&db, &zone(52, "BG_A", 1, "HAND", "SETASIDE"));
    h.feed(&db, &zone(60, "BG_A_G", 1, "SETASIDE", "HAND"));
    assert_eq!(
        h.ops.session().bg_pool_seen.get("BG_A"),
        Some(&BG_GOLDEN_POOL_COPIES)
    );
    let vm = h.ops.bg_pool_vm(&h.cs.ctx(&db)).expect("池");
    assert_eq!(vm.tiers[0].minions[0].remaining, Some(12));
}

/// 真实战斗流程里占用跟着副本走。139963 的小鬼 268 → 455 → 705：
/// 开战复制、原实体战后移出对局、副本进 PLAY；战斗中的召唤物不计。回到商店后卖出副本要回补，
/// 以前占用挂在已经消失的原实体上，卖出副本不回补。
#[test]
fn combat_clones_do_not_add_holding() {
    let db = fake_db()
        .with("BG_A", "MINION", 0, Some(1))
        .with("BG_T", "MINION", 0, Some(1));
    let mut h = Harness::new("GT_BATTLEGROUNDS");
    h.feed(&db, &turn_at(1, 1));
    h.feed(&db, &zone(268, "BG_A", 1, "HAND", "PLAY"));
    h.feed(&db, &turn_at(2, SEAT));
    h.feed(&db, &zone(455, "BG_A", 1, "CREATED", "SETASIDE"));
    h.feed(&db, &attack());
    // 战斗中的召唤物进出 PLAY
    h.feed(&db, &zone(730, "BG_T", 1, "CREATED", "PLAY"));
    h.feed(&db, &zone(268, "BG_A", 1, "PLAY", "GRAVEYARD"));
    h.feed(&db, &zone(730, "BG_T", 1, "PLAY", "REMOVEDFROMGAME"));
    h.feed(&db, &zone(268, "BG_A", 1, "GRAVEYARD", "REMOVEDFROMGAME"));
    h.feed(&db, &zone(455, "BG_A", 1, "SETASIDE", "PLAY"));
    assert_eq!(h.ops.session().bg_pool_seen.get("BG_T"), None, "召唤物不计");
    h.feed(&db, &turn_at(3, 1));
    assert_eq!(h.ops.session().bg_pool_seen.get("BG_A"), Some(&1));
    assert!(
        h.ops.session().bg_pool_held.contains_key(&455),
        "占用挂在副本上"
    );
    h.feed(&db, &zone(455, "BG_A", 1, "PLAY", "SETASIDE"));
    assert_eq!(
        h.ops.session().bg_pool_seen.get("BG_A"),
        None,
        "卖出副本回补"
    );
}

/// 内存侧车给的 `MECH` 与卡库随从种族 `MECHANICAL` 同一口径——本局有机械时
/// 机械随从不能整档消失；「已见种族」也按同一口径记。
#[test]
fn mech_subset_keeps_mechanical_minions_in_pool() {
    let db = fake_db()
        .with_races("BG_K", 1, &["MECHANICAL"])
        .with_races("BG_M", 1, &["MURLOC"]);
    let mut h = Harness::new("GT_BATTLEGROUNDS");
    h.ops.session_mut().bg_available_races =
        crate::bg::tribes::bg_tribe_set(&["MECHANICAL".to_string()]);
    let vm = h.ops.bg_pool_vm(&h.cs.ctx(&db)).expect("池");
    let ids: Vec<&str> = vm.tiers[0]
        .minions
        .iter()
        .map(|m| m.card_id.as_str())
        .collect();
    assert_eq!(ids, vec!["BG_K"], "机械在本局，机械随从必须留着");
    h.feed(&db, &zone(50, "BG_K", 1, "HAND", "PLAY"));
    let bg = h.ops.bg_vm(&h.cs.ctx(&db)).expect("VM");
    assert_eq!(bg.seen_races, Some(vec!["MECH".to_string()]));
    // 日志里挂在随从上的 BACON_SUBSET_* 不改本局种族
    h.feed(&db, &tag(50, 1, "BG_K", "BACON_SUBSET_MURLOC", 1));
    assert_eq!(
        h.ops
            .bg_vm(&h.cs.ctx(&db))
            .and_then(|vm| vm.available_races),
        Some(vec!["MECH".to_string()])
    );
}

/// 金卡 `TB_BaconUps_*`：同名同 techLevel、不在池里。
fn with_ups_golden(mut db: FakeDb, golden_id: &str, base_id: &str) -> FakeDb {
    let base = db.cards.get(base_id).expect("先建普通卡").clone();
    db.cards.insert(
        golden_id.to_string(),
        CardData {
            id: golden_id.to_string(),
            ..base
        },
    );
    db.exclude_from_pool(golden_id);
    db
}

/// 池内随从的金卡 id 是 `TB_BaconUps_*`，只剥 `_G` 归一不了；
/// 快照没有 `battlegroundsNormalDbfId`，按「同名 + 同 techLevel 的池卡」归一，且按金卡记 3 份。
#[test]
fn tb_bacon_ups_golden_normalizes_to_pool_card() {
    let db = with_ups_golden(
        fake_db().with("BGS_004", "MINION", 0, Some(1)),
        "TB_BaconUps_079",
        "BGS_004",
    );
    let mut h = Harness::new("GT_BATTLEGROUNDS");
    h.feed(&db, &zone(60, "TB_BaconUps_079", 1, "SETASIDE", "HAND"));
    assert_eq!(
        h.ops.session().bg_pool_seen.get("BGS_004"),
        Some(&BG_GOLDEN_POOL_COPIES),
        "金卡记到池卡的键上"
    );
    assert_eq!(h.ops.session().bg_pool_seen.get("TB_BaconUps_079"), None);
    let vm = h.ops.bg_pool_vm(&h.cs.ctx(&db)).expect("池");
    assert_eq!(vm.tiers[0].minions[0].card_id, "BGS_004");
    assert_eq!(vm.tiers[0].minions[0].remaining, Some(12));
    // 离场释放同一个键
    h.feed(&db, &zone(60, "TB_BaconUps_079", 1, "HAND", "SETASIDE"));
    assert_eq!(h.ops.session().bg_pool_seen.get("BGS_004"), None);
}

/// 同名但 techLevel 不同的不是同一只随从，不归一（宁可不扣也不扣错）。
#[test]
fn golden_normalization_requires_same_tier() {
    let mut db = with_ups_golden(
        fake_db().with("BGS_004", "MINION", 0, Some(1)),
        "TB_BaconUps_079",
        "BGS_004",
    );
    db.cards
        .get_mut("TB_BaconUps_079")
        .expect("金卡")
        .tech_level = Some(2);
    let mut h = Harness::new("GT_BATTLEGROUNDS");
    h.feed(&db, &zone(60, "TB_BaconUps_079", 1, "SETASIDE", "HAND"));
    assert_eq!(h.ops.session().bg_pool_seen.get("BGS_004"), None);
}

fn hero_tag(entity_id: i64, card_id: &str, tag_name: &str, value: i64, zone: &str) -> PowerEvent {
    PowerEvent::EntityTag {
        pending_one_mana_cancelled: false,
        pending_two_mana_cancelled: false,
        cached_cost: false,
        whispers_cost_blocks: Vec::new(),
        entity_id,
        controller: 1,
        card_id: card_id.to_string(),
        tag: tag_name.to_string(),
        value,
        card_type: Some("HERO".to_string()),
        zone: Some(zone.to_string()),
    }
}

/// 英雄三选一候选在 HAND 里带印刷 HEALTH；不判区就走英雄路径会把第一个候选
/// 登记成「我的英雄」，真选的那个反被当成重复拒收。
#[test]
fn hero_candidates_in_hand_do_not_claim_my_hero() {
    let db = fake_db();
    let mut h = Harness::new("GT_BATTLEGROUNDS");
    h.feed(
        &db,
        &hero_tag(70, "TB_BaconShop_HERO_11", "HEALTH", 30, "HAND"),
    );
    h.feed(
        &db,
        &hero_tag(71, "TB_BaconShop_HERO_12", "HEALTH", 40, "HAND"),
    );
    h.feed(
        &db,
        &hero_tag(71, "TB_BaconShop_HERO_12", "ARMOR", 5, "HAND"),
    );
    h.feed(
        &db,
        &hero_tag(80, "TB_BaconShop_HERO_12", "HEALTH", 40, "PLAY"),
    );
    assert_eq!(h.ops.session().bg_my_hero_eid, 80, "场上的英雄才是我的英雄");
    assert!(!h.ops.session().heroes_bg.contains_key(&70));
    assert!(!h.ops.session().heroes_bg.contains_key(&71));
    let vm = h.ops.bg_vm(&h.cs.ctx(&db)).expect("VM");
    let mine: Vec<&str> = vm
        .heroes
        .iter()
        .filter(|x| x.is_mine == Some(true))
        .map(|x| x.hero_card_id.as_str())
        .collect();
    assert_eq!(mine, vec!["TB_BaconShop_HERO_12"]);
}

fn hero_zone(entity_id: i64, card_id: &str, controller: i64, from: &str, to: &str) -> PowerEvent {
    typed_zone(entity_id, card_id, controller, from, to, "HERO")
}

/// 真实日志的开局形态——本地 Player 实体先挂 `PLAYER_TECH_LEVEL`（建出无 cardId 占位），
/// `TB_BaconShop_HERO_PH` 带 HEALTH 进 PLAY，两名候选带印刷 HEALTH 进手牌，选定的那名进 PLAY。
/// 占位英雄不是 Bob：候选要收、随从池要记；我方英雄是选定的那名，生命取手牌期的 HEALTH。
#[test]
fn placeholder_hero_is_neither_bob_nor_my_hero() {
    let db = fake_db().with("BG_A", "MINION", 1, Some(1));
    let mut h = Harness::new("GT_BATTLEGROUNDS");
    let mut player_tier = tag(14, 1, "", "PLAYER_TECH_LEVEL", 1);
    if let PowerEvent::EntityTag {
        card_type, zone, ..
    } = &mut player_tier
    {
        *card_type = Some("PLAYER".to_string());
        *zone = Some("PLAY".to_string());
    }
    h.feed(&db, &player_tier);
    h.feed(
        &db,
        &hero_tag(33, "TB_BaconShop_HERO_PH", "HEALTH", 40, "PLAY"),
    );
    h.feed(
        &db,
        &hero_zone(33, "TB_BaconShop_HERO_PH", 1, "CREATED", "PLAY"),
    );
    h.feed(
        &db,
        &hero_tag(91, "TB_BaconShop_HERO_67", "HEALTH", 30, "HAND"),
    );
    h.feed(
        &db,
        &hero_zone(91, "TB_BaconShop_HERO_67", 1, "CREATED", "HAND"),
    );
    h.feed(
        &db,
        &hero_tag(93, "TB_BaconShop_HERO_49", "HEALTH", 40, "HAND"),
    );
    h.feed(
        &db,
        &hero_tag(93, "TB_BaconShop_HERO_49", "ARMOR", 5, "HAND"),
    );
    h.feed(
        &db,
        &hero_zone(93, "TB_BaconShop_HERO_49", 1, "CREATED", "HAND"),
    );
    assert!(!h.ops.is_bg_bob_controller(1), "占位英雄不是 Bob");
    assert_eq!(h.ops.session().bg_hero_picks.len(), 2, "两名候选都收");
    h.feed(
        &db,
        &hero_zone(91, "TB_BaconShop_HERO_67", 1, "HAND", "GRAVEYARD"),
    );
    h.feed(
        &db,
        &hero_zone(93, "TB_BaconShop_HERO_49", 1, "HAND", "PLAY"),
    );
    h.feed(
        &db,
        &hero_zone(33, "TB_BaconShop_HERO_PH", 1, "PLAY", "SETASIDE"),
    );
    h.feed(&db, &zone(50, "BG_A", 1, "HAND", "PLAY"));
    assert_eq!(
        h.ops.session().bg_pool_seen.get("BG_A"),
        Some(&1),
        "随从池照记"
    );
    assert_eq!(h.ops.session().bg_my_hero_eid, 93);
    let vm = h.ops.bg_vm(&h.cs.ctx(&db)).expect("VM");
    let mine: Vec<(&str, i64, i64)> = vm
        .heroes
        .iter()
        .filter(|x| x.is_mine == Some(true))
        .map(|x| (x.hero_card_id.as_str(), x.health, x.armor))
        .collect();
    assert_eq!(mine, vec![("TB_BaconShop_HERO_49", 40, 5)]);
    assert_eq!(
        h.ops.session().heroes_bg.len(),
        1,
        "占位只有一份，迁移后不留孤儿条目"
    );
}

fn player_tag(controller: i64, tag_name: &str, value: i64) -> PowerEvent {
    let mut ev = tag(controller + 100, controller, "", tag_name, value);
    if let PowerEvent::EntityTag {
        card_type, zone, ..
    } = &mut ev
    {
        *card_type = Some("PLAYER".to_string());
        *zone = Some("PLAY".to_string());
    }
    ev
}

/// 酒馆座位下没有 `PLAYER_ID` 的英雄（Bob 皮肤、战斗副本、克尔苏加德）不是大厅玩家；
/// 带同一 `PLAYER_ID` 的副本不另起一行；名次挂在排行榜实体上，不按控制者。
#[test]
fn seat_heroes_are_keyed_by_lobby_player_id() {
    let db = fake_db();
    let mut h = Harness::new("GT_BATTLEGROUNDS");
    h.feed(
        &db,
        &hero_zone(58, "TB_BaconShopBob_SKIN_A", SEAT, "CREATED", "PLAY"),
    );
    h.feed(
        &db,
        &hero_zone(57, "TB_BaconShop_HERO_KelThuzad", 1, "CREATED", "SETASIDE"),
    );
    lobby_hero(&mut h, &db, 201, "BG22_HERO_201", 4);
    let mut place = tag(201, SEAT, "BG22_HERO_201", "PLAYER_LEADERBOARD_PLACE", 6);
    if let PowerEvent::EntityTag {
        card_type, zone, ..
    } = &mut place
    {
        *card_type = Some("HERO".to_string());
        *zone = Some("SETASIDE".to_string());
    }
    h.feed(&db, &place);
    // 第一场战斗：座位 PLAY 里新建对手英雄副本（2022 年的副本不带 PLAYER_ID），Bob 移到 SETASIDE
    h.feed(
        &db,
        &hero_zone(453, "BG22_HERO_201", SEAT, "CREATED", "PLAY"),
    );
    let mut copy_damage = hero_tag(453, "BG22_HERO_201", "DAMAGE", 2, "PLAY");
    if let PowerEvent::EntityTag { controller, .. } = &mut copy_damage {
        *controller = SEAT;
    }
    h.feed(&db, &copy_damage);
    // Duo 的预建副本带同一个 PLAYER_ID
    lobby_hero(&mut h, &db, 471, "BG22_HERO_201", 4);
    assert_eq!(h.ops.session().bg_seat_pid, SEAT, "Bob 的控制者即酒馆座位");
    let rows: Vec<(i64, &str, Option<i64>)> = h
        .ops
        .session()
        .heroes_bg
        .values()
        .map(|x| (x.player_id, x.hero_card_id.as_str(), x.place))
        .collect();
    assert_eq!(rows, vec![(4, "BG22_HERO_201", Some(6))]);
    assert_eq!(
        h.ops.session().heroes_bg[&201].damage,
        0,
        "副本的伤害不写到排行榜实体（它有自己的 DAMAGE）"
    );
}

/// 招募阶段的攻击（Fishbait 等）不算开战，不冻结任何东西。
#[test]
fn recruit_phase_attack_does_not_start_combat() {
    let db = fake_db().with("BG_A", "MINION", 0, Some(1));
    let mut h = Harness::new("GT_BATTLEGROUNDS");
    h.feed(&db, &turn_at(1, 1));
    h.feed(&db, &zone(50, "BG_A", 1, "HAND", "PLAY"));
    h.feed(&db, &attack());
    assert!(!h.ops.session().bg_in_combat);
    assert!(!h.ops.session().bg_board_frozen);
    h.feed(&db, &zone(50, "BG_A", 1, "PLAY", "SETASIDE"));
    assert_eq!(
        h.ops.session().bg_pool_seen.get("BG_A"),
        None,
        "商店阶段卖出照常回补"
    );
}

/// 战斗阶段酒馆座位上新建的随从归本场交手对手（大厅 id），首攻冻结。
#[test]
fn combat_seat_minions_belong_to_next_opponent() {
    let db = fake_db()
        .with("BG_A", "MINION", 1, Some(1))
        .with("BG_B", "MINION", 2, Some(2));
    let mut h = Harness::new("GT_BATTLEGROUNDS");
    lobby_hero(&mut h, &db, 143, "TB_BaconShop_HERO_76", 8);
    h.feed(&db, &tag(14, 1, "", "NEXT_OPPONENT_PLAYER_ID", 8));
    h.feed(&db, &turn_at(1, 1));
    h.feed(&db, &zone(60, "BG_B", SEAT, "CREATED", "PLAY"));
    h.feed(&db, &turn_at(2, SEAT));
    h.feed(&db, &zone(701, "BG_A", SEAT, "CREATED", "PLAY"));
    h.feed(&db, &attack());
    h.feed(&db, &zone(701, "BG_A", SEAT, "PLAY", "GRAVEYARD"));
    h.feed(&db, &zone(702, "BG_B", SEAT, "CREATED", "PLAY"));
    h.feed(&db, &turn_at(3, 1));
    let hero = &h.ops.session().heroes_bg[&143];
    let board: Vec<&str> = hero
        .last_board
        .as_ref()
        .expect("交手阵容")
        .iter()
        .map(|c| c.card_id.as_str())
        .collect();
    assert_eq!(board, vec!["BG_A"], "开战时的阵容，首攻后阵亡 / 召唤不改");
    assert_eq!(h.ops.session().bg_last_combat_opp_pid, 8);
}

/// 「是否队友」只有一个口径——`is_bg_teammate_of`（tracker 的 `resolve_opp_pid` 用）
/// 走 `BgSession::bg_teammate_of`（按 `BACON_DUO_*` 标签），不再只比真实日志里恒等于
/// PlayerID、毫无信息量的 `TEAM_ID`。
#[test]
fn is_bg_teammate_of_agrees_with_session_teammate() {
    let db = fake_db();
    let mut h = Harness::new("GT_BATTLEGROUNDS_DUO");
    h.feed(
        &db,
        &PowerEvent::PlayerTeam {
            player_id: 1,
            team_id: 1,
        },
    );
    h.feed(
        &db,
        &PowerEvent::PlayerTeam {
            player_id: SEAT,
            team_id: SEAT,
        },
    );
    h.feed(&db, &player_tag(1, "BACON_DUO_TEAMMATE_PLAYER_ID", 3));
    assert_eq!(h.ops.session().bg_teammate_of(1), 3, "前置：会话认出队友 3");
    let ctx = h.cs.ctx(&db);
    assert!(
        is_bg_teammate_of(h.ops.session(), 3, &ctx),
        "与 bg_teammate_of 同口径：3 是队友"
    );
    assert!(!is_bg_teammate_of(h.ops.session(), SEAT, &ctx));
    assert!(!is_bg_teammate_of(h.ops.session(), 1, &ctx), "自己不是队友");
    assert!(!is_bg_teammate_of(h.ops.session(), 0, &ctx));
}

/// 真实 Duo 的队伍关系来自本地 Player 实体的 `BACON_DUO_TEAMMATE_PLAYER_ID` /
/// `NEXT_OPPONENT_TEAMMATE_PLAYER_ID` 与英雄上的 `BACON_DUO_TEAM_ID`；`TEAM_ID` 恒等于 PlayerID。
/// 队友在我方座位出战（我方座位的 `BACON_CURRENT_COMBAT_PLAYER_ID` = 队友）时上场的是队友的阵容；
/// 对手座位上接力上场的对手队友阵容另存。
#[test]
fn duo_teammates_and_relay_boards_follow_bacon_tags() {
    let db = fake_db()
        .with("BG_A", "MINION", 1, Some(1))
        .with("BG_M", "MINION", 1, Some(1))
        .with("BG_O", "MINION", 1, Some(1));
    let mut h = Harness::new("GT_BATTLEGROUNDS_DUO");
    h.feed(
        &db,
        &PowerEvent::PlayerTeam {
            player_id: 1,
            team_id: 1,
        },
    );
    h.feed(
        &db,
        &PowerEvent::PlayerTeam {
            player_id: SEAT,
            team_id: SEAT,
        },
    );
    h.feed(&db, &player_tag(1, "BACON_DUO_TEAMMATE_PLAYER_ID", 3));
    lobby_hero(&mut h, &db, 143, "TB_BaconShop_HERO_45", 3);
    lobby_hero(&mut h, &db, 158, "TB_BaconShop_HERO_64", 6);
    lobby_hero(&mut h, &db, 97, "TB_BaconShop_HERO_94", 5);
    h.feed(&db, &tag(14, 1, "", "NEXT_OPPONENT_PLAYER_ID", 6));
    h.feed(&db, &player_tag(1, "NEXT_OPPONENT_TEAMMATE_PLAYER_ID", 5));
    assert_eq!(h.ops.session().bg_teammate_of(1), 3);
    assert_eq!(h.ops.session().bg_teammate_of(6), 5);
    h.feed(&db, &turn_at(1, 1));
    h.feed(&db, &zone(50, "BG_A", 1, "HAND", "PLAY"));
    h.feed(&db, &turn_at(2, SEAT));
    // 本场由队友 3 对阵对手 6 开打
    h.feed(&db, &player_tag(1, "BACON_CURRENT_COMBAT_PLAYER_ID", 3));
    h.feed(&db, &player_tag(SEAT, "BACON_CURRENT_COMBAT_PLAYER_ID", 6));
    h.feed(&db, &zone(80, "BG_M", 1, "CREATED", "PLAY"));
    h.feed(&db, &zone(81, "BG_O", SEAT, "CREATED", "PLAY"));
    h.feed(&db, &attack());
    // 对手 6 阵亡，队友 5 接力上场
    h.feed(&db, &player_tag(SEAT, "BACON_CURRENT_COMBAT_PLAYER_ID", 5));
    h.feed(&db, &zone(82, "BG_A", SEAT, "CREATED", "PLAY"));
    h.feed(&db, &attack());
    h.feed(&db, &zone(80, "BG_M", 1, "PLAY", "REMOVEDFROMGAME"));
    h.feed(&db, &turn_at(3, 1));
    let vm = h.ops.bg_vm(&h.cs.ctx(&db)).expect("VM");
    let duo = vm.duo_boards.expect("Duo 盘面");
    let ids = |b: &Option<BgDuoBoardVM>| -> Vec<String> {
        b.as_ref()
            .map(|x| x.board.cards.iter().map(|c| c.card_id.clone()).collect())
            .unwrap_or_default()
    };
    assert_eq!(ids(&duo.my_teammate), vec!["BG_M"], "队友在我方座位的阵容");
    assert_eq!(ids(&duo.opp_teammate), vec!["BG_A"], "对手队友接力的阵容");
    let opp: Vec<&str> = h.ops.session().heroes_bg[&158]
        .last_board
        .as_ref()
        .expect("主对手阵容")
        .iter()
        .map(|c| c.card_id.as_str())
        .collect();
    assert_eq!(opp, vec!["BG_O"]);
    assert_eq!(
        h.ops.session().bg_pool_seen.get("BG_M"),
        None,
        "队友的随从不占我方的池份"
    );
    assert_eq!(
        h.ops.session().bg_pool_seen.get("BG_A"),
        Some(&1),
        "只有我方场上那张，对手队友的同名随从不计"
    );
}

fn hand_zone(h: &mut Harness, db: &FakeDb, eid: i64, card: &str, card_type: &str) {
    let ev = typed_zone(eid, card, 1, "SETASIDE", "HAND", card_type);
    h.cs.my_hand.insert(eid, card.to_string());
    h.feed(db, &ev);
}

fn triples(h: &Harness, db: &FakeDb) -> Vec<String> {
    h.ops
        .bg_vm(&h.cs.ctx(db))
        .and_then(|vm| vm.triples_near)
        .unwrap_or_default()
        .into_iter()
        .map(|c| c.card_id)
        .collect()
}

/// 「差一张三连」：场 + 手恰好 2 只同 cardId 的非金随从；3 只、金色（`_G` 或 PREMIUM）、
/// 酒馆法术都不提示；英雄伙伴 `_Buddy` 是随从。战斗阶段冻结在开战前的快照
/// （退役的 battlegrounds-763767a17dc7 / 876ac892bc98 / d283ce71a16b / 9b08743e724f /
/// 81f7e79d4df0 / 45cd7f6087fa / 46a45561514d / 7ed89ef8fa3e 的真实形态改写）。
#[test]
fn triples_near_counts_board_and_hand_and_freezes_in_combat() {
    let db = fake_db()
        .with("BG_A", "MINION", 1, Some(1))
        .with("BG_B", "MINION", 1, Some(1))
        .with("TB_BaconShop_HERO_33_Buddy", "MINION", 2, Some(2))
        .with("BG_SPELL", "BATTLEGROUND_SPELL", 1, None);
    let mut h = Harness::new("GT_BATTLEGROUNDS");
    h.feed(&db, &turn_at(1, 1));
    h.feed(&db, &zone(50, "BG_A", 1, "HAND", "PLAY"));
    hand_zone(&mut h, &db, 51, "BG_A", "MINION");
    h.feed(
        &db,
        &zone(52, "TB_BaconShop_HERO_33_Buddy", 1, "HAND", "PLAY"),
    );
    hand_zone(&mut h, &db, 53, "TB_BaconShop_HERO_33_Buddy", "MINION");
    hand_zone(&mut h, &db, 54, "BG_SPELL", "BATTLEGROUND_SPELL");
    hand_zone(&mut h, &db, 55, "BG_SPELL", "BATTLEGROUND_SPELL");
    let mut golden = zone(56, "BG_B", 1, "HAND", "PLAY");
    if let PowerEvent::Zone { premium, .. } = &mut golden {
        *premium = 1;
    }
    h.feed(&db, &golden);
    h.feed(&db, &zone(57, "BG_B", 1, "HAND", "PLAY"));
    let mut near = triples(&h, &db);
    near.sort();
    assert_eq!(near, vec!["BG_A", "TB_BaconShop_HERO_33_Buddy"]);
    // 开战：冻结；战斗中场上多出同名召唤物不改提示
    h.feed(&db, &turn_at(2, SEAT));
    h.feed(&db, &zone(58, "BG_A", 1, "CREATED", "PLAY"));
    let mut frozen = triples(&h, &db);
    frozen.sort();
    assert_eq!(frozen, near, "战斗中冻结");
    h.feed(&db, &zone(58, "BG_A", 1, "PLAY", "REMOVEDFROMGAME"));
    h.feed(&db, &turn_at(3, 1));
    h.feed(&db, &zone(59, "BG_A", 1, "HAND", "PLAY"));
    assert!(
        !triples(&h, &db).contains(&"BG_A".to_string()),
        "回到商店重算：3 只不再提示"
    );
}

/// 交手阵容卡的战斗属性：攻 / 血（扣伤害）/ 关键词 / 超级风怒连带风怒、关闭时无独立风怒则一并清掉；
/// 附魔 cardId 随快照走（退役的 battlegrounds-ec8e669b3fb2、bgSimCapture-24a8daeef934 /
/// 6c89dab80955、bgEnchant-41fbca1d62ac、bgReviewFixes-c4fef0827cb5 的真实形态改写）。
#[test]
fn opponent_board_cards_carry_combat_state_and_enchants() {
    let db = fake_db().with("BG_A", "MINION", 3, Some(3));
    let mut h = Harness::new("GT_BATTLEGROUNDS");
    lobby_hero(&mut h, &db, 143, "TB_BaconShop_HERO_76", 8);
    h.feed(&db, &tag(14, 1, "", "NEXT_OPPONENT_PLAYER_ID", 8));
    h.feed(&db, &turn_at(1, 1));
    h.feed(&db, &turn_at(2, SEAT));
    for (name, value) in [
        ("ATK", 5),
        ("HEALTH", 6),
        ("DAMAGE", 2),
        ("TAUNT", 1),
        ("MEGA_WINDFURY", 1),
    ] {
        h.feed(&db, &tag(701, SEAT, "BG_A", name, value));
    }
    h.cs.ench_parent.insert(900, 701);
    h.cs.ench_cards.insert(900, "BG_A_e".to_string());
    h.feed(&db, &tag(900, SEAT, "BG_A_e", "ATTACHED", 701));
    h.feed(&db, &zone(701, "BG_A", SEAT, "CREATED", "PLAY"));
    h.feed(&db, &tag(701, SEAT, "BG_A", "MEGA_WINDFURY", 0));
    h.feed(&db, &attack());
    let card = h.ops.session().heroes_bg[&143]
        .last_board
        .as_ref()
        .expect("交手阵容")[0]
        .clone();
    assert_eq!(card.atk, Some(5));
    assert_eq!(card.health, Some(4), "生命扣掉伤害");
    assert_eq!(card.taunt, Some(true));
    assert_eq!(card.mega_windfury, None, "超级风怒已关");
    assert_eq!(card.windfury, None, "没有独立风怒时一并清掉");
    assert_eq!(card.tech_level, Some(3), "酒馆等级取卡库");
    assert_eq!(card.enchant_card_ids, Some(vec!["BG_A_e".to_string()]));
}

/// 交手历史：按 ZONE_POSITION 保留左右顺序；同一回合覆盖；最多 6 条（退役的 bgBoards-* 改写）。
#[test]
fn opponent_board_history_keeps_order_and_caps() {
    let db = fake_db()
        .with("BG_A", "MINION", 1, Some(1))
        .with("BG_B", "MINION", 1, Some(1));
    let mut h = Harness::new("GT_BATTLEGROUNDS");
    lobby_hero(&mut h, &db, 143, "TB_BaconShop_HERO_76", 8);
    h.feed(&db, &tag(14, 1, "", "NEXT_OPPONENT_PLAYER_ID", 8));
    let mut eid = 1000;
    for round in 0..7 {
        let combat = 2 * round + 2;
        h.feed(&db, &turn_at(combat - 1, 1));
        h.feed(&db, &turn_at(combat, SEAT));
        // 右边的先建：BG_B 在 1 号位、BG_A 在 2 号位
        h.feed(&db, &tag(eid, SEAT, "BG_A", "ZONE_POSITION", 2));
        h.feed(&db, &zone(eid, "BG_A", SEAT, "CREATED", "PLAY"));
        h.feed(&db, &tag(eid + 1, SEAT, "BG_B", "ZONE_POSITION", 1));
        h.feed(&db, &zone(eid + 1, "BG_B", SEAT, "CREATED", "PLAY"));
        h.feed(&db, &attack());
        eid += 2;
    }
    h.feed(&db, &turn_at(15, 1));
    let boards = h.ops.session().heroes_bg[&143]
        .boards
        .clone()
        .expect("交手历史");
    assert_eq!(boards.len(), BG_BOARDS_MAX, "最多 6 条");
    assert_eq!(boards[0].turn, 4, "最旧的一条被挤掉");
    let order: Vec<&str> = boards[5].cards.iter().map(|c| c.card_id.as_str()).collect();
    assert_eq!(order, vec!["BG_B", "BG_A"], "按站位");
}

/// 英雄技能 / 任务奖励按大厅 playerId 归属：我方的挂我方；对手座位在战斗中亮出的挂本场对手；
/// 离场清理（退役的 bgSimExtras-f728425ca084 改写）。
#[test]
fn hero_power_and_quest_reward_are_owned_by_lobby_player() {
    let db = fake_db();
    let mut h = Harness::new("GT_BATTLEGROUNDS");
    h.feed(
        &db,
        &hero_zone(93, "TB_BaconShop_HERO_49", 1, "HAND", "PLAY"),
    );
    lobby_hero(&mut h, &db, 143, "TB_BaconShop_HERO_76", 8);
    h.feed(&db, &tag(14, 1, "", "NEXT_OPPONENT_PLAYER_ID", 8));
    let typed = |eid: i64, card: &str, controller: i64, t: &str, from: &str, to: &str| {
        typed_zone(eid, card, controller, from, to, t)
    };
    h.feed(
        &db,
        &typed(
            148,
            "TB_BaconShop_HP_054",
            1,
            "HERO_POWER",
            "CREATED",
            "PLAY",
        ),
    );
    h.feed(
        &db,
        &typed(
            149,
            "BG24_Reward_1",
            1,
            "BATTLEGROUND_QUEST_REWARD",
            "CREATED",
            "PLAY",
        ),
    );
    h.feed(&db, &turn_at(1, 1));
    // 商店阶段 Bob 的技能不属于任何人
    h.feed(
        &db,
        &typed(
            60,
            "TB_BaconShop_HP_Bob",
            SEAT,
            "HERO_POWER",
            "CREATED",
            "PLAY",
        ),
    );
    h.feed(&db, &turn_at(2, SEAT));
    h.feed(
        &db,
        &typed(454, "BG22_HERO_201p", SEAT, "HERO_POWER", "CREATED", "PLAY"),
    );
    let vm = h.ops.bg_vm(&h.cs.ctx(&db)).expect("VM");
    let hp_of = |card: &str| {
        vm.heroes
            .iter()
            .find(|x| x.hero_card_id == card)
            .and_then(|x| x.hero_power_card_id.clone())
    };
    assert_eq!(
        hp_of("TB_BaconShop_HERO_49").as_deref(),
        Some("TB_BaconShop_HP_054")
    );
    assert_eq!(
        hp_of("TB_BaconShop_HERO_76").as_deref(),
        Some("BG22_HERO_201p")
    );
    let mine = vm
        .heroes
        .iter()
        .find(|x| x.is_mine == Some(true))
        .expect("我方");
    assert_eq!(mine.quest_rewards, Some(vec!["BG24_Reward_1".to_string()]));
    h.feed(
        &db,
        &typed(
            149,
            "BG24_Reward_1",
            1,
            "BATTLEGROUND_QUEST_REWARD",
            "PLAY",
            "GRAVEYARD",
        ),
    );
    h.feed(
        &db,
        &typed(
            454,
            "BG22_HERO_201p",
            SEAT,
            "HERO_POWER",
            "PLAY",
            "REMOVEDFROMGAME",
        ),
    );
    let vm = h.ops.bg_vm(&h.cs.ctx(&db)).expect("VM");
    assert!(
        vm.heroes.iter().all(|x| x.quest_rewards.is_none()),
        "离场清理"
    );
    assert_eq!(
        vm.heroes
            .iter()
            .find(|x| x.hero_card_id == "TB_BaconShop_HERO_76")
            .and_then(|x| x.hero_power_card_id.clone()),
        None
    );
}

/// 等级升高记 tierUps（按回合）；排行榜实体上的 `PLAYER_TECH_LEVEL` 按大厅 id 归属
/// （退役的 battlegrounds-12eebd49f4a9 改写）。
#[test]
fn tier_ups_are_recorded_on_lobby_heroes() {
    let db = fake_db();
    let mut h = Harness::new("GT_BATTLEGROUNDS");
    lobby_hero(&mut h, &db, 201, "BG22_HERO_201", 4);
    let tier = |value: i64| {
        let mut ev = tag(201, SEAT, "BG22_HERO_201", "PLAYER_TECH_LEVEL", value);
        if let PowerEvent::EntityTag {
            card_type, zone, ..
        } = &mut ev
        {
            *card_type = Some("HERO".to_string());
            *zone = Some("SETASIDE".to_string());
        }
        ev
    };
    h.cs.turn = 1;
    h.feed(&db, &tier(1));
    h.cs.turn = 5;
    h.feed(&db, &tier(2));
    h.cs.turn = 9;
    h.feed(&db, &tier(3));
    let hero = &h.ops.session().heroes_bg[&201];
    assert_eq!(hero.tech_level, Some(3));
    let ups: Vec<(i64, i64)> = hero
        .tier_ups
        .iter()
        .flatten()
        .map(|t| (t.tier, t.turn))
        .collect();
    assert_eq!(ups, vec![(2, 5), (3, 9)]);
}

/// Duo 的 TagTransfer 每场战斗把本地 Player 实体的等级清 0 再恢复——0→N 不是升本；
/// 陈旧副本带来的旧值（低于已见最高等级）回头再升也不记。0 不覆盖当前等级。
#[test]
fn tag_transfer_zero_reset_is_not_a_tier_up() {
    let db = fake_db();
    let mut h = Harness::new("GT_BATTLEGROUNDS_DUO");
    let player_tier = |value: i64| {
        let mut ev = tag(2, 1, "", "PLAYER_TECH_LEVEL", value);
        if let PowerEvent::EntityTag { card_type, .. } = &mut ev {
            *card_type = Some("PLAYER".to_string());
        }
        ev
    };
    let ups = |h: &Harness| -> Vec<(i64, i64)> {
        h.ops
            .session()
            .heroes_bg
            .values()
            .flat_map(|hero| hero.tier_ups.iter().flatten())
            .map(|t| (t.tier, t.turn))
            .collect()
    };
    let my_tier = |h: &Harness| -> Option<i64> {
        h.ops
            .session()
            .heroes_bg
            .values()
            .find_map(|hero| hero.tech_level)
    };
    for (turn, value) in [
        (1, 1),
        (2, 0), // 第一场战斗：TagTransfer 清 0
        (2, 1), // 恢复
        (3, 2), // 真升本
        (4, 0),
        (4, 2),
        (5, 1), // 陈旧副本的旧值
        (6, 2),
        (9, 3), // 真升本
    ] {
        h.cs.turn = turn;
        h.feed(&db, &player_tier(value));
        if value == 0 {
            assert_ne!(my_tier(&h), Some(0), "0 不覆盖当前等级（turn {turn}）");
        }
    }
    assert_eq!(ups(&h), vec![(2, 3), (3, 9)], "只记真升本");
    assert_eq!(my_tier(&h), Some(3));
}

/// 金币 / 血宝石取本地玩家的 PlayerTag（退役的 battlegrounds-76dd50cc4846 改写）。
#[test]
fn gold_and_blood_gems_follow_local_player_tags() {
    let db = fake_db();
    let mut h = Harness::new("GT_BATTLEGROUNDS");
    for (pid, tag_name, value) in [
        (1, "RESOURCES", 7),
        (SEAT, "RESOURCES", 10),
        (1, "BACON_BLOODGEMBUFFATKVALUE", 2),
        (1, "BACON_BLOODGEMBUFFHEALTHVALUE", 3),
        (1, "BACON_OLD_GOD_ATTACK", 31),
        (1, "BACON_OLD_GOD_HEALTH", 42),
        (SEAT, "BACON_OLD_GOD_ATTACK", 99),
    ] {
        h.feed(
            &db,
            &PowerEvent::PlayerTag {
                player_id: pid,
                tag: tag_name.to_string(),
                value,
            },
        );
    }
    let vm = h.ops.bg_vm(&h.cs.ctx(&db)).expect("VM");
    assert_eq!(vm.gold, Some(7));
    assert_eq!(vm.blood_gem_atk, Some(2));
    assert_eq!(vm.blood_gem_health, Some(3));
    assert_eq!(vm.deity_atk, Some(31));
    assert_eq!(vm.deity_health, Some(42));
}

fn reveal(entity_id: i64, card_id: &str, controller: i64, zone: &str, changed: bool) -> PowerEvent {
    PowerEvent::Reveal {
        deck_observation: Default::default(),
        entity_id,
        card_id: card_id.to_string(),
        controller,
        zone: zone.to_string(),
        premium: 0,
        identity_changed: changed.then_some(true),
        creator_dbf_id: None,
        creator_card_id: None,
    }
}

fn trinket_zone(eid: i64, card: &str, controller: i64, from: &str, to: &str) -> PowerEvent {
    typed_zone(eid, card, controller, from, to, "BATTLEGROUND_TRINKET")
}

/// 真实饰品流程（Duo 回放 build 206605 的形态）：两个槽位 `BG30_Trinket_1st/2nd` 在 PLAY，
/// 四件候选进 SETASIDE 后全部移出对局，槽位经 CHANGE_ENTITY 变成选中的那件（此时槽位恰在 SETASIDE），
/// 随后回到 PLAY。「我的饰品」只有选中的那件；以前槽位 + 候选共 6 件。
#[test]
fn my_trinkets_follow_slot_change_entity_only() {
    let db = fake_db();
    let mut h = Harness::new("GT_BATTLEGROUNDS_DUO");
    h.feed(
        &db,
        &hero_zone(75, "TB_BaconShop_HERO_15", 1, "HAND", "PLAY"),
    );
    h.feed(
        &db,
        &trinket_zone(244, "BG30_Trinket_1st", 1, "CREATED", "PLAY"),
    );
    h.feed(
        &db,
        &trinket_zone(245, "BG30_Trinket_2nd", 1, "CREATED", "PLAY"),
    );
    h.feed(
        &db,
        &trinket_zone(244, "BG30_Trinket_1st", 1, "PLAY", "SETASIDE"),
    );
    for (eid, card) in [
        (4297, "BG30_MagicItem_803"),
        (4298, "BG30_MagicItem_998"),
        (4299, "BG30_MagicItem_426"),
        (4300, "BG30_MagicItem_416"),
    ] {
        h.feed(&db, &trinket_zone(eid, card, 1, "CREATED", "SETASIDE"));
    }
    for (eid, card) in [
        (4297, "BG30_MagicItem_803"),
        (4298, "BG30_MagicItem_998"),
        (4299, "BG30_MagicItem_426"),
        (4300, "BG30_MagicItem_416"),
    ] {
        h.feed(
            &db,
            &trinket_zone(eid, card, 1, "SETASIDE", "REMOVEDFROMGAME"),
        );
    }
    h.feed(&db, &reveal(244, "BG30_MagicItem_426", 1, "SETASIDE", true));
    let mine = |h: &Harness| -> Vec<String> {
        h.ops
            .bg_vm(&h.cs.ctx(&db))
            .and_then(|vm| vm.my_trinkets)
            .unwrap_or_default()
            .into_iter()
            .map(|t| t.card_id)
            .collect()
    };
    assert_eq!(
        mine(&h),
        vec!["BG30_MagicItem_426"],
        "槽位换成选中的饰品即算拥有"
    );
    h.feed(
        &db,
        &trinket_zone(244, "BG30_MagicItem_426", 1, "SETASIDE", "PLAY"),
    );
    assert_eq!(mine(&h), vec!["BG30_MagicItem_426"], "回到 PLAY 不重复");
    let vm = h.ops.bg_vm(&h.cs.ctx(&db)).expect("VM");
    let row: Vec<String> = vm
        .heroes
        .iter()
        .find(|x| x.is_mine == Some(true))
        .and_then(|x| x.trinkets.clone())
        .unwrap_or_default()
        .into_iter()
        .map(|t| t.card_id)
        .collect();
    assert_eq!(row, vec!["BG30_MagicItem_426"], "英雄行同一份");
}

/// 候选 92 从 `TB_BaconShop_HERO_23` 重掷成 `BG22_HERO_003`（CHANGE_ENTITY 改写同一实体），
/// 候选表要跟着换；以前只看 zone 事件，仍显示旧英雄与旧的云端场均。
#[test]
fn hero_pick_reroll_updates_candidate() {
    let db = fake_db();
    let mut h = Harness::new("GT_BATTLEGROUNDS");
    h.feed(
        &db,
        &hero_zone(91, "TB_BaconShop_HERO_67", 1, "CREATED", "HAND"),
    );
    h.feed(
        &db,
        &hero_zone(92, "TB_BaconShop_HERO_23", 1, "CREATED", "HAND"),
    );
    h.feed(&db, &reveal(92, "BG22_HERO_003", 1, "HAND", true));
    let mut picks: Vec<&str> = h
        .ops
        .session()
        .bg_hero_picks
        .values()
        .map(String::as_str)
        .collect();
    picks.sort_unstable();
    assert_eq!(picks, vec!["BG22_HERO_003", "TB_BaconShop_HERO_67"]);
}

/// 单人局的随从池不列 Duo 专属随从（`BGDUO*`）；Duo 局照列。
#[test]
fn solo_pool_hides_duo_exclusive_minions() {
    let db = fake_db()
        .with_races("BG_M", 1, &["MURLOC"])
        .with_races("BGDUO_109", 1, &["MURLOC"])
        .with_races("BGDUO31_203", 1, &[]);
    let mut solo = Harness::new("GT_BATTLEGROUNDS");
    let ids = |vm: BgPoolVM| -> Vec<String> {
        vm.tiers
            .into_iter()
            .flat_map(|t| t.minions)
            .map(|m| m.card_id)
            .collect()
    };
    let vm = solo.ops.bg_pool_vm(&solo.cs.ctx(&db)).expect("池");
    assert_eq!(ids(vm), vec!["BG_M"]);
    let mut duo = Harness::new("GT_BATTLEGROUNDS_DUO");
    let vm = duo.ops.bg_pool_vm(&duo.cs.ctx(&db)).expect("池");
    assert_eq!(ids(vm).len(), 3, "Duo 局照列专属随从");
}

/// 下回合金币用真实标签（额外 − 透支）；不存在的旧标签名不再认。
#[test]
fn gold_next_uses_real_extra_and_overdrawn_tags() {
    let db = fake_db();
    let mut h = Harness::new("GT_BATTLEGROUNDS");
    let player_tag = |tag_name: &str, value: i64| PowerEvent::PlayerTag {
        player_id: 1,
        tag: tag_name.to_string(),
        value,
    };
    h.feed(&db, &player_tag("BACON_GOLD_NEXT_TURN", 9));
    h.feed(&db, &player_tag("BLOOD_GEM_ATK", 9));
    let vm = h.ops.bg_vm(&h.cs.ctx(&db)).expect("VM");
    assert_eq!(vm.gold_next, None, "客户端不存在的标签名");
    assert_eq!(vm.blood_gem_atk, None);
    h.feed(&db, &player_tag("BACON_PLAYER_EXTRA_GOLD_NEXT_TURN", 3));
    h.feed(&db, &player_tag("BACON_PLAYER_OVERDRAWN_GOLD_NEXT_TURN", 1));
    let vm = h.ops.bg_vm(&h.cs.ctx(&db)).expect("VM");
    assert_eq!(vm.gold_next, Some(2));
}

/// Duo 里队友的 Player 实体也带 `NEXT_OPPONENT_PLAYER_ID`；只收本地玩家那条，
/// 否则队友的交手对手会覆盖我的，对手随从全被拒收。
#[test]
fn next_opponent_only_from_local_player_entity() {
    let db = fake_db();
    let mut h = Harness::new("GT_BATTLEGROUNDS_DUO");
    h.feed(&db, &tag(2, 1, "", "NEXT_OPPONENT_PLAYER_ID", 3));
    h.feed(&db, &tag(5, 4, "", "NEXT_OPPONENT_PLAYER_ID", 7));
    assert_eq!(
        h.ops.session().bg_next_opp_pid,
        3,
        "队友实体（controller=4）的值不得覆盖"
    );
}

/* ── 饰品 / 黑暗赠礼选择 ── */

fn discover(choice_id: i64, player_id: i64, source: &str, cards: &[(i64, &str)]) -> PowerEvent {
    PowerEvent::Discover {
        originating_card_id: None,
        originating_entity_id: None,
        choice_id,
        player_id: Some(player_id),
        source_card_id: Some(source.to_string()),
        source_entity_id: None,
        cards: cards
            .iter()
            .map(|(entity_id, card_id)| crate::events::DiscoverChoice {
                entity_id: *entity_id,
                card_id: (*card_id).to_string(),
                ..Default::default()
            })
            .collect(),
    }
}

fn offer_vm(h: &Harness, db: &FakeDb) -> Option<hm_contract::bg::BgOfferVM> {
    h.ops.bg_vm(&h.cs.ctx(db)).and_then(|vm| vm.offer)
}

/// 饰品四选一——窗口打开出候选表、关窗下屏、槽位换身份时认出选中项。
#[test]
fn trinket_offer_opens_closes_and_resolves_by_slot_identity() {
    let db = fake_db()
        .with("BG30_MagicItem_1", "BATTLEGROUND_TRINKET", 2, None)
        .with("BG30_MagicItem_2", "BATTLEGROUND_TRINKET", 3, None);
    let mut h = Harness::new("GT_BATTLEGROUNDS");
    h.feed(
        &db,
        &discover(
            2,
            1,
            "BG30_Trinket_1st",
            &[(301, "BG30_MagicItem_1"), (302, "BG30_MagicItem_2")],
        ),
    );
    let offer = offer_vm(&h, &db).expect("窗口打开时出候选表");
    assert_eq!(offer.kind, hm_contract::bg::BgOfferKind::Trinket);
    assert_eq!(offer.candidates.len(), 2);
    assert_eq!(offer.candidates[1].name, "卡BG30_MagicItem_2");
    h.feed(
        &db,
        &PowerEvent::DiscoverEnd {
            choice_id: Some(2),
            hidden_discover: None,
        },
    );
    assert!(offer_vm(&h, &db).is_none(), "EntitiesChosen 之后下屏");
    assert!(
        h.ops.session().bg_offer_picks.is_empty(),
        "还不知道选了哪个"
    );
    // 槽位 244 经 CHANGE_ENTITY 变成候选之一
    h.feed(
        &db,
        &PowerEvent::Reveal {
            deck_observation: Default::default(),
            entity_id: 244,
            card_id: "BG30_MagicItem_2".into(),
            controller: 1,
            zone: "PLAY".into(),
            premium: 0,
            identity_changed: Some(true),
            creator_dbf_id: None,
            creator_card_id: None,
        },
    );
    let picks = &h.ops.session().bg_offer_picks;
    assert_eq!(picks.len(), 1);
    assert_eq!(picks[0].chosen, "BG30_MagicItem_2");
    assert_eq!(
        picks[0].offered,
        vec!["BG30_MagicItem_1".to_string(), "BG30_MagicItem_2".into()]
    );
    assert!(h.ops.session().bg_offer.is_none(), "结算后清掉待结算的选择");
}

/// 黑暗赠礼——候选身上的礼品从附魔反查；选中的候选进我方手牌即结算。
#[test]
fn dark_gift_offer_reads_attached_gifts_and_resolves_on_hand_entry() {
    let db = fake_db()
        .with("BG25_040", "MINION", 3, Some(3))
        .with("BG27_024", "MINION", 4, Some(4))
        .with("BG36_MidGameEffect_000t13", "SPELL", 0, None);
    let mut h = Harness::new("GT_BATTLEGROUNDS");
    h.cs.ench_parent.insert(900, 10);
    h.cs.ench_cards
        .insert(900, "BG36_MidGameEffect_000t13e".to_string());
    h.cs.ench_parent.insert(901, 11);
    h.cs.ench_cards
        .insert(901, "BG36_MidGameEffect_000t2e".to_string());
    h.feed(
        &db,
        &discover(
            5,
            1,
            "BG36_Button_DarkGift",
            &[(10, "BG25_040"), (11, "BG27_024")],
        ),
    );
    let offer = offer_vm(&h, &db).expect("候选表");
    assert_eq!(offer.kind, hm_contract::bg::BgOfferKind::DarkGift);
    assert_eq!(
        offer.candidates[0].stat_id.as_deref(),
        Some("BG36_MidGameEffect_000t13")
    );
    assert_eq!(
        offer.candidates[0].gift_name.as_deref(),
        Some("卡BG36_MidGameEffect_000t13")
    );
    assert_eq!(
        offer.candidates[1].gift_name.as_deref(),
        Some("BG36_MidGameEffect_000t2"),
        "卡库查不到时礼品名回落 id"
    );
    h.feed(
        &db,
        &PowerEvent::DiscoverEnd {
            choice_id: Some(5),
            hidden_discover: None,
        },
    );
    // 选中的候选 11 进我方手牌
    h.feed(&db, &zone(11, "BG27_024", 1, "SETASIDE", "HAND"));
    let picks = &h.ops.session().bg_offer_picks;
    assert_eq!(picks.len(), 1);
    assert_eq!(picks[0].kind, hm_contract::bg::BgOfferKind::DarkGift);
    assert_eq!(picks[0].chosen, "BG36_MidGameEffect_000t2");
    assert_eq!(
        picks[0].offered,
        vec![
            "BG36_MidGameEffect_000t13".to_string(),
            "BG36_MidGameEffect_000t2".into()
        ]
    );
}

/// 别人的选择不登记；普通发现不打断待结算的饰品选择；别的 choiceId 不关窗。
#[test]
fn foreign_or_plain_discovers_leave_the_pending_offer_alone() {
    let db = fake_db()
        .with("BG30_MagicItem_1", "BATTLEGROUND_TRINKET", 2, None)
        .with("BG_A", "MINION", 1, Some(1));
    let mut h = Harness::new("GT_BATTLEGROUNDS");
    h.feed(
        &db,
        &discover(3, 2, "BG30_Trinket_1st", &[(301, "BG30_MagicItem_1")]),
    );
    assert!(h.ops.session().bg_offer.is_none(), "别人的选择不登记");
    h.feed(
        &db,
        &discover(4, 1, "BG30_Trinket_1st", &[(302, "BG30_MagicItem_1")]),
    );
    h.feed(
        &db,
        &PowerEvent::DiscoverEnd {
            choice_id: Some(4),
            hidden_discover: None,
        },
    );
    h.feed(&db, &discover(5, 1, "BG24_715", &[(400, "BG_A")]));
    let pending = h
        .ops
        .session()
        .bg_offer
        .as_ref()
        .expect("待结算的饰品选择还在");
    assert_eq!(pending.choice_id, 4);
    assert!(!pending.open);
    h.feed(
        &db,
        &discover(6, 1, "BG30_Trinket_2nd", &[(303, "BG30_MagicItem_1")]),
    );
    h.feed(
        &db,
        &PowerEvent::DiscoverEnd {
            choice_id: Some(99),
            hidden_discover: None,
        },
    );
    assert!(
        h.ops.session().bg_offer.as_ref().is_some_and(|o| o.open),
        "别的 choiceId 的结束不关这扇窗"
    );
    // 一局结束整份换新
    h.ops.reset_after_game();
    assert!(h.ops.session().bg_offer.is_none());
    assert!(h.ops.session().bg_offer_picks.is_empty());
}
