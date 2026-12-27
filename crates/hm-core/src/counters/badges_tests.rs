use super::*;
use hm_contract::counters::CounterSideModes;
use hm_contract::types::{DeckVM, GameVM, OppVM};

use hm_contract::counters::SpecialCounterId as C;

/// 测试用渲染：`parts` → 各段以 `sep` 连接；`key` → 查 `dict`，缺键走 `fallback`、再缺写键名；否则 `raw`。
fn render(text: &UiText, dict: &[(&str, &str)]) -> String {
    if let Some(parts) = &text.parts {
        let sep = text.sep.clone().unwrap_or_default();
        return parts
            .iter()
            .map(|p| render(p, dict))
            .collect::<Vec<_>>()
            .join(&sep);
    }
    if let Some(key) = &text.key {
        return match dict.iter().find(|(k, _)| *k == key.as_str()) {
            Some((_, v)) => String::from(*v),
            None => text
                .fallback
                .as_deref()
                .map_or_else(|| key.clone(), |f| render(f, dict)),
        };
    }
    text.raw.clone().unwrap_or_default()
}

/// 一帧的输入夹具：天梯对局中、法师对战士、两侧牌库 30、
/// 计数器模块开、模式表空（全 auto）、未锁定。
struct Fx {
    counters: CountersVM,
    settings: BadgeSettings,
    in_game: bool,
    game_type: &'static str,
    my_class: &'static str,
    opp_class: &'static str,
    my_deck_left: Option<i64>,
    opp_deck_left: i64,
    spell_results_lost: (bool, bool),
    history_gap: Option<HistoryGap>,
    turn: i64,
    unknown: Vec<UnknownCounter>,
    unreachable: Vec<UnreachableCounter>,
}

impl Fx {
    fn new() -> Self {
        Fx {
            counters: CountersVM::default(),
            settings: BadgeSettings {
                show_counters: true,
                ..BadgeSettings::default()
            },
            in_game: true,
            game_type: "GT_RANKED",
            my_class: "MAGE",
            opp_class: "WARRIOR",
            my_deck_left: Some(30),
            opp_deck_left: 30,
            spell_results_lost: (false, false),
            history_gap: None,
            turn: 3,
            unknown: Vec::new(),
            unreachable: Vec::new(),
        }
    }

    fn mode(mut self, id: SpecialCounterId, mine: CounterVis, opp: CounterVis) -> Self {
        self.settings
            .counter_modes
            .insert(id, CounterSideModes { mine, opp });
        self
    }

    /// 全部计数器两侧都设 Always（数值格式用例：不受 Auto 影响）。
    fn all_always(mut self) -> Self {
        for id in SPECIAL_COUNTER_IDS {
            self = self.mode(id, CounterVis::Always, CounterVis::Always);
        }
        self
    }

    fn badges(&self) -> Vec<CounterBadgeVM> {
        counter_badges(&BadgeInput {
            counters: Some(&self.counters),
            settings: &self.settings,
            in_game: self.in_game,
            game_type: Some(self.game_type),
            my_class: Some(self.my_class),
            opp_class: Some(self.opp_class),
            my_deck_left: self.my_deck_left,
            opp_deck_left: self.opp_deck_left,
            my_spell_results_lost: self.spell_results_lost.0,
            opp_spell_results_lost: self.spell_results_lost.1,
            history_gap: self.history_gap,
            turn: self.turn,
            unknown: &self.unknown,
            unreachable: &self.unreachable,
            my_starship_pool: false,
            opp_starship_pool: false,
            extra: None,
        })
    }
}

fn find(
    badges: &[CounterBadgeVM],
    id: SpecialCounterId,
    side: CounterSide,
) -> Option<&CounterBadgeVM> {
    badges.iter().find(|b| b.id == id && b.side == side)
}

fn ids(badges: &[CounterBadgeVM], side: CounterSide) -> Vec<SpecialCounterId> {
    badges
        .iter()
        .filter(|b| b.side == side)
        .map(|b| b.id)
        .collect()
}

/// 我方某枚徽章的数值文案（原样文本）。
fn mine_text(badges: &[CounterBadgeVM], id: SpecialCounterId) -> String {
    let b = find(badges, id, CounterSide::Mine).unwrap_or_else(|| panic!("缺我方 {id:?}"));
    render(&b.text, &[])
}

const MINE: CounterSide = CounterSide::Mine;
const OPP: CounterSide = CounterSide::Opp;

#[test]
fn lost_spell_results_hide_only_that_sides_cast_counters() {
    use SpecialCounterId as C;
    let cast = [
        C::Schools,
        C::Spells,
        C::Secrets,
        C::Holy,
        C::SpellsPlayed,
        C::SpellMana,
        C::VoidSoul,
        C::BigSpells,
        C::Colossus,
        C::TargetSpells,
        C::FelSpells,
    ];
    for (lost, hidden, kept) in [((true, false), MINE, OPP), ((false, true), OPP, MINE)] {
        let mut fx = Fx::new().all_always();
        fx.spell_results_lost = lost;
        // 这几个缺省为空（没有数据连 Always 也不出），给两侧都填上才看得出隐藏的是哪一侧
        let c = &mut fx.counters;
        (c.my_void_soul, c.opp_void_soul) = (Some(2), Some(2));
        (c.my_big_spells, c.opp_big_spells) = (Some(2), Some(2));
        (c.my_colossus, c.opp_colossus) = (Some(2), Some(2));
        (c.my_target_spells, c.opp_target_spells) = (Some(2), Some(2));
        (c.my_fel_spells, c.opp_fel_spells) = (Some(2), Some(2));
        let badges = fx.badges();
        for id in cast {
            assert!(find(&badges, id, hidden).is_none(), "{id:?} {hidden:?}");
            assert!(find(&badges, id, kept).is_some(), "{id:?} {kept:?}");
        }
        assert!(
            find(&badges, C::Played, hidden).is_some(),
            "出牌数不靠施放结果"
        );
    }
}

/// 历史有缺口时，按事件累计的计数（整局 / 回合窗口）两侧连 Always 也不出，读标签的照出；
/// 缺口回合还没观测到（`turn: None`）时回合窗口类也不出；缺口止于第 g 回合则 g、g+1、g+2 回合窗口类仍不出，
/// g+3 起恢复；整局类此后一直不出。没有缺口时三类都照常。
#[test]
fn history_gap_hides_event_counters_until_the_window_is_trusted() {
    use SpecialCounterId as C;
    let mut fx = Fx::new().all_always();
    fx.counters.my_max_resources = 5;
    fx.counters.opp_max_resources = 4;
    fx.counters.my_minions_died = 2;
    fx.counters.my_cards_played_this_turn = 1;
    fx.counters.opp_spells_last_turn = 2;
    fx.turn = 7;
    let b = fx.badges();
    for (id, side) in [
        (C::MaxResources, MINE),
        (C::Died, MINE),
        (C::Played, MINE),
        (C::Spells, OPP),
    ] {
        assert!(find(&b, id, side).is_some(), "无缺口 {id:?} {side:?} 照出");
    }

    fx.history_gap = Some(HistoryGap { turn: None });
    let b = fx.badges();
    assert_eq!(mine_text(&b, C::MaxResources), "5", "标签类不受影响");
    for (id, side) in [(C::Died, MINE), (C::Played, MINE), (C::Spells, OPP)] {
        assert!(
            find(&b, id, side).is_none(),
            "缺口回合未知：{id:?} {side:?} 不出"
        );
    }

    fx.history_gap = Some(HistoryGap { turn: Some(7) });
    for turn in [7, 8, 9] {
        fx.turn = turn;
        let b = fx.badges();
        assert!(
            find(&b, C::Played, MINE).is_none(),
            "第 {turn} 回合本回合出牌不出"
        );
        assert!(
            find(&b, C::Spells, OPP).is_none(),
            "第 {turn} 回合上回合法术不出"
        );
        assert!(find(&b, C::Died, MINE).is_none(), "第 {turn} 回合阵亡不出");
        assert!(
            find(&b, C::MaxResources, OPP).is_some(),
            "第 {turn} 回合标签类照出"
        );
    }
    fx.turn = 10;
    let b = fx.badges();
    assert_eq!(
        mine_text(&b, C::Played),
        "1",
        "缺口回合 + 3 起回合窗口类恢复"
    );
    assert_eq!(
        render(&find(&b, C::Spells, OPP).expect("对手法术").text, &[]),
        "0/2"
    );
    assert!(find(&b, C::Died, MINE).is_none(), "整局累计此后一直不出");
    assert_eq!(mine_text(&b, C::MaxResources), "5");
}

/// 门与分类表一致——全 Always、有缺口（回合未知）时，我方剩下的恰是 `Tag` 类（按 id 表顺序），
/// 对手侧同样（再去掉对手不可得的三项）。
#[test]
fn history_gap_leaves_exactly_the_tag_counters() {
    let mut fx = Fx::new().all_always();
    fx.counters.my_abyssal_curse = Some(1);
    fx.counters.opp_abyssal_curse = Some(1);
    fx.counters.my_combo = Some(0);
    fx.counters.opp_combo = Some(0);
    fx.history_gap = Some(HistoryGap { turn: None });
    let b = fx.badges();
    let tags: Vec<SpecialCounterId> = SPECIAL_COUNTER_IDS
        .into_iter()
        .filter(|id| reads_history(*id) == HistoryKind::Tag)
        .collect();
    assert!(!tags.is_empty());
    assert_eq!(ids(&b, MINE), tags);
    let opp_tags: Vec<SpecialCounterId> = tags
        .iter()
        .copied()
        .filter(|id| counter_side_available(*id, OPP))
        .collect();
    assert_eq!(ids(&b, OPP), opp_tags);
}

/// tracker 说「不知道」的那（计数器，侧）连 Always 也不出，只影响点名的那一侧那一项；
/// 表空时死亡之翼 / 葛拉卡 / 基尔加丹的缺省照旧（Always 出 0，Auto 有协同出 0）。
#[test]
fn unknown_counters_hide_exactly_the_named_side() {
    use SpecialCounterId as C;
    let mut fx = Fx::new().all_always();
    fx.counters.my_deathwing = Some(7);
    fx.counters.opp_golakka = Some(2);
    let b = fx.badges();
    assert_eq!(mine_text(&b, C::Deathwing), "-7");
    assert_eq!(mine_text(&b, C::Golakka), "+0/+0", "Always 下缺省出 0");
    assert_eq!(mine_text(&b, C::Kiljaeden), "+0/+0");
    assert_eq!(
        render(&find(&b, C::Golakka, OPP).expect("对手葛拉卡").text, &[]),
        "+2/+2"
    );

    fx.unknown = vec![
        (C::Deathwing, MINE),
        (C::Golakka, MINE),
        (C::Kiljaeden, OPP),
    ];
    let b = fx.badges();
    assert!(find(&b, C::Deathwing, MINE).is_none(), "Always 也不出");
    assert!(find(&b, C::Golakka, MINE).is_none());
    assert!(find(&b, C::Kiljaeden, OPP).is_none());
    assert_eq!(mine_text(&b, C::Kiljaeden), "+0/+0", "没点名的那一侧照旧");
    assert_eq!(
        render(&find(&b, C::Golakka, OPP).expect("对手葛拉卡").text, &[]),
        "+2/+2"
    );

    // Auto：有协同本来出 0，不知道时也不出
    let mut fx = Fx::new();
    fx.counters.my_golakka_synergy = Some(true);
    assert_eq!(mine_text(&fx.badges(), C::Golakka), "+0/+0");
    fx.unknown = vec![(C::Golakka, MINE)];
    assert!(find(&fx.badges(), C::Golakka, MINE).is_none());
}

/// tracker 说「相关卡在本局模式用不了、该侧也没出现过」的那（计数器，侧）只收 auto：点名的那一侧不出，
/// 另一侧照旧；同一项设成 Always 照出、Never 照旧不出；没点名的计数器不受影响。
#[test]
fn unreachable_counters_gate_only_the_auto_mode_of_the_named_side() {
    use SpecialCounterId as C;
    let mut fx = Fx::new();
    fx.counters.my_secrets_triggered = Some(2);
    fx.counters.opp_secrets_triggered = Some(1);
    fx.counters.my_hero_power = 3;
    fx.counters.my_hero_power_synergy = Some(true);
    let b = fx.badges();
    assert_eq!(
        mine_text(&b, C::SecretsTriggered),
        "2",
        "前置：有值即自动显示"
    );
    assert_eq!(
        render(&find(&b, C::SecretsTriggered, OPP).expect("对手").text, &[]),
        "1"
    );

    fx.unreachable = vec![UnreachableCounter {
        id: C::SecretsTriggered,
        side: MINE,
    }];
    let b = fx.badges();
    assert!(
        find(&b, C::SecretsTriggered, MINE).is_none(),
        "auto 档按模式收起"
    );
    assert_eq!(
        render(&find(&b, C::SecretsTriggered, OPP).expect("对手").text, &[]),
        "1",
        "没点名的那一侧照旧"
    );
    assert_eq!(mine_text(&b, C::HeroPower), "3", "没点名的计数器照旧");

    let always = fx.mode(C::SecretsTriggered, CounterVis::Always, CounterVis::Auto);
    assert_eq!(
        mine_text(&always.badges(), C::SecretsTriggered),
        "2",
        "Always 不受门控影响"
    );
    let never = always.mode(C::SecretsTriggered, CounterVis::Never, CounterVis::Auto);
    assert!(find(&never.badges(), C::SecretsTriggered, MINE).is_none());
}

/* ───────────── 纯函数 ───────────── */

/// 本回合出牌计数只在对局中且出过牌时显示。
#[test]
fn played_this_turn_visible_only_in_game_with_plays() {
    assert!(played_this_turn_visible(true, 2));
    assert!(!played_this_turn_visible(true, 0));
    assert!(
        !played_this_turn_visible(false, 3),
        "结算画面不得残留本回合出牌"
    );
    assert!(!played_this_turn_visible(false, 0));
}

/// 种族组合与卡牌专属 auto 显隐（英雄技能次数不按“用过才显”，见
/// `five_match_counters_show_only_with_a_related_card`）。
#[test]
fn menagerie_and_card_counter_autos() {
    assert!(!menagerie_auto_visible(1));
    assert!(menagerie_auto_visible(2));
    assert!(!class_played_auto_visible(0, false));
    assert!(class_played_auto_visible(2, false));
    assert!(!class_played_auto_visible(2, true));
    assert!(!card_specific_counter_auto(true, 4, true));
    assert!(!card_specific_counter_auto(false, 0, false));
    assert!(card_specific_counter_auto(false, 0, true));
    assert!(card_specific_counter_auto(false, 2, false));
    assert!(!abyssal_auto_visible(Some(0), false));
    assert!(abyssal_auto_visible(Some(3), false));
    assert!(!abyssal_auto_visible(Some(3), true));
    assert!(!abyssal_auto_visible(None, false));
    assert_eq!(cthun_body_stats(0, 0), (6, 6));
    assert_eq!(cthun_body_stats(4, 2), (10, 8));
    assert_eq!(next_jade_size(0), 1);
    assert_eq!(next_jade_size(4), 5);
    assert!(fatigue_auto_visible(0, 0, 6));
    assert!(!fatigue_auto_visible(0, 0, 7));
    assert!(fatigue_auto_visible(0, 1, 30));
    assert_eq!(fatigue_next_damage(0), 1);
    assert_eq!(fatigue_next_damage(4), 5);
}

/// 本回合计数的后缀（场面攻血 / 法力 / 武器行
/// 不属于计数徽章，由场面与持续物视图覆盖）。
#[test]
fn counter_turn_suffix_only_brackets_this_turn() {
    assert_eq!(counter_turn_suffix(8, 0), "8");
    assert_eq!(counter_turn_suffix(8, 2), "8 (2)");
}

/// 各计数器的 auto 显隐与徽章文案。
#[test]
fn extended_counter_autos_and_labels() {
    assert!(synergy_only_auto(false, true));
    assert!(!synergy_only_auto(false, false));
    assert!(!synergy_only_auto(true, true), "战棋不显示");
    assert!(
        !elemental_streak_auto(false, 5, false, false),
        "我方无协同不凭数值显示"
    );
    assert!(
        elemental_streak_auto(true, 2, false, false),
        "对手连 2 回合即显示"
    );
    assert!(!elemental_streak_auto(true, 1, false, false));
    assert!(!elemental_streak_auto(true, 3, true, true));
    assert_eq!(ceaseless_label(0, 100), "100 (0)");
    assert_eq!(ceaseless_label(37, 100), "63 (37)");
    assert_eq!(ceaseless_label(140, 100), "0 (140)");
    assert_eq!(ceaseless_label(20, 125), "105 (20)");
    assert_eq!(naga_giant_cost(0), 20);
    assert_eq!(naga_giant_cost(7), 13);
    assert_eq!(naga_giant_cost(25), 0);
    assert_eq!(overload_label(2, 0), "2");
    assert_eq!(overload_label(2, 3), "2/3");
}

/* ───────────── 徽章行为 ───────────── */

/// 疲劳危险色按各自牌库判断：我方牌库只剩 2 张、对手 30 张，
/// 只有我方那枚是危险色；反过来亦然。两侧都设 always 才比得出同一帧里两枚上色不同。
#[test]
fn fatigue_danger_follows_each_sides_own_deck() {
    let mut fx = Fx::new().mode(C::Fatigue, CounterVis::Always, CounterVis::Always);
    fx.my_deck_left = Some(2);
    let b = fx.badges();
    let mine = find(&b, C::Fatigue, MINE).expect("缺我方疲劳徽章");
    let opp = find(&b, C::Fatigue, OPP).expect("缺对手疲劳徽章");
    assert_eq!(render(&mine.text, &[]), "1");
    assert_eq!(mine.danger, Some(true), "我方牌库只剩 2 张，该是危险色");
    assert_eq!(
        opp.danger, None,
        "对手还有 30 张牌，那枚徽章不该跟着我方牌库变红"
    );

    fx.my_deck_left = Some(30);
    fx.opp_deck_left = 1;
    let b = fx.badges();
    assert_eq!(find(&b, C::Fatigue, MINE).expect("我方").danger, None);
    assert_eq!(find(&b, C::Fatigue, OPP).expect("对手").danger, Some(true));

    // 下次伤害 > 1（已疲劳）也是危险色；没有卡组时按 99 张算（不触发 ≤ 3）
    fx.opp_deck_left = 30;
    fx.my_deck_left = None;
    fx.counters.my_fatigue = 2;
    let b = fx.badges();
    let mine = find(&b, C::Fatigue, MINE).expect("我方");
    assert_eq!(render(&mine.text, &[]), "3");
    assert_eq!(mine.danger, Some(true));
}

/// 疲劳的 Auto：任一方疲劳或牌库 ≤ 6，再按本侧收窄——对手已疲劳不该带出我方满牌库的 0。
#[test]
fn fatigue_auto_narrows_to_the_own_side() {
    let mut fx = Fx::new();
    fx.counters.opp_fatigue = 1;
    let b = fx.badges();
    assert!(find(&b, C::Fatigue, OPP).is_some());
    assert!(find(&b, C::Fatigue, MINE).is_none());
    fx.counters.opp_fatigue = 0;
    fx.my_deck_left = Some(6);
    let b = fx.badges();
    assert!(find(&b, C::Fatigue, MINE).is_some(), "牌库 ≤ 6 即提示");
    assert!(find(&b, C::Fatigue, OPP).is_none());
}

/// 深渊诅咒协同门控：有标签但当前为 0 时可因协同显示；缺标签则整侧隐藏，
/// 协同不得凭空造一个 0。
#[test]
fn abyssal_curse_synergy_gate_needs_the_tag() {
    let mut fx = Fx::new();
    fx.counters.my_abyssal_curse = Some(0);
    fx.counters.my_abyssal_synergy = Some(true);
    let b = fx.badges();
    let mine = find(&b, C::AbyssalCurse, MINE).expect("卡组里有深渊诅咒相关卡时该自动显示");
    assert_eq!(render(&mine.text, &[]), "0 | 0");
    assert_eq!(mine.zero, Some(true));
    assert!(
        find(&b, C::AbyssalCurse, OPP).is_none(),
        "对手没有标签也没有协同，不显示"
    );

    fx.counters.my_abyssal_curse = None;
    assert!(
        find(&fx.badges(), C::AbyssalCurse, MINE).is_none(),
        "缺 TAG_SCRIPT_DATA_NUM_1 时整侧隐藏，协同不得凭空造一个 0"
    );
    // 连 Always 也不出（value 为 null）
    let fx = fx.mode(C::AbyssalCurse, CounterVis::Always, CounterVis::Always);
    assert!(find(&fx.badges(), C::AbyssalCurse, MINE).is_none());
    // 手牌伤害 > 0 无需协同
    let mut fx = Fx::new();
    fx.counters.opp_abyssal_curse = Some(3);
    assert_eq!(
        render(
            &find(&fx.badges(), C::AbyssalCurse, OPP).expect("对手").text,
            &[]
        ),
        "3 | 0"
    );
}

/// 兆示、延系与拉法姆按协同显示，字段缺省按 0 或空读。
#[test]
fn b2_21_herald_kindred_rafaam() {
    let dict = [("race.BEAST", "野兽"), ("school.FIRE", "火焰")];
    // 没有协同、字段全缺省：auto 下三枚都不出
    let b = Fx::new().badges();
    for id in [
        C::Herald,
        C::Kindred,
        C::Rafaam,
        C::DeathrattleSummons,
        C::MinionMana,
    ] {
        assert!(find(&b, id, MINE).is_none(), "{id:?} 无协同不该自动出现");
    }

    let mut fx = Fx::new();
    fx.counters.my_herald = Some(2);
    fx.counters.my_herald_synergy = Some(true);
    fx.counters.my_kindred_races = Some(vec!["BEAST".to_string()]);
    fx.counters.my_kindred_schools = Some(vec!["FIRE".to_string()]);
    fx.counters.my_kindred_synergy = Some(true);
    fx.counters.my_rafaam = Some(3);
    fx.counters.my_rafaam_synergy = Some(true);
    fx.counters.my_deathrattle_summons = Some(4);
    fx.counters.my_deathrattle_summons_synergy = Some(true);
    fx.counters.my_minion_mana = Some(30);
    fx.counters.my_minion_mana_synergy = Some(true);
    let b = fx.badges();
    assert_eq!(mine_text(&b, C::Herald), "2");
    let kindred = find(&b, C::Kindred, MINE).expect("延系");
    assert_eq!(render(&kindred.text, &dict), "野兽 火焰");
    assert_eq!(mine_text(&b, C::Rafaam), "3/9");
    assert_eq!(mine_text(&b, C::DeathrattleSummons), "4");
    assert_eq!(mine_text(&b, C::MinionMana), "30/30");

    // Always 模式下字段缺省：显示 0，不抛
    let b = Fx::new()
        .mode(C::Herald, CounterVis::Always, CounterVis::Auto)
        .mode(C::Kindred, CounterVis::Always, CounterVis::Auto)
        .mode(C::Rafaam, CounterVis::Always, CounterVis::Auto)
        .mode(C::DeathrattleSummons, CounterVis::Always, CounterVis::Auto)
        .mode(C::MinionMana, CounterVis::Always, CounterVis::Auto)
        .badges();
    assert_eq!(mine_text(&b, C::Herald), "0");
    assert_eq!(mine_text(&b, C::Kindred), "0");
    assert_eq!(mine_text(&b, C::Rafaam), "0/9");
    assert_eq!(mine_text(&b, C::DeathrattleSummons), "0");
    assert_eq!(mine_text(&b, C::MinionMana), "0/30");
}

/* ───────────── 默认最多 6 枚 ───────────── */

/// 9 枚 always 的我方计数器：默认收起态只露前 6 枚（按计数器表顺序），其余计入「+N」；锁定穿透时同样仅露前 6 枚（与现行口径一致）。
#[test]
fn at_most_six_visible_even_when_click_through_locked() {
    let nine = [
        C::Fatigue,
        C::Died,
        C::Drawn,
        C::Played,
        C::Atk,
        C::Corpses,
        C::CorpsesSpent,
        C::Excavate,
        C::Dragons,
    ];
    let mut fx = Fx::new();
    for id in nine {
        fx = fx.mode(id, CounterVis::Always, CounterVis::Never);
    }
    let b = fx.badges();
    assert_eq!(ids(&b, MINE), nine, "id 序即计数器表顺序");
    assert!(ids(&b, OPP).is_empty());
    let visible: Vec<bool> = b.iter().map(|x| x.visible).collect();
    assert_eq!(
        visible,
        [true, true, true, true, true, true, false, false, false],
        "前置：9 枚计数器默认只出 6 枚，「+3」"
    );

    fx.settings.click_through_locked = true;
    let locked_visible: Vec<bool> = fx.badges().into_iter().map(|x| x.visible).collect();
    assert_eq!(
        locked_visible,
        [true, true, true, true, true, true, false, false, false],
        "锁定态面板仍可直接点 +N，默认同样只露前 6 枚"
    );
}

/// 两侧各自数 6 枚：我方挤满不占对手的名额。
#[test]
fn each_side_counts_its_own_six() {
    let b = Fx::new().all_always().badges();
    let visible_of = |side: CounterSide| b.iter().filter(|x| x.side == side && x.visible).count();
    assert_eq!(visible_of(MINE), 6);
    assert_eq!(visible_of(OPP), 6);
    let first_opp = b.iter().position(|x| x.side == OPP).expect("对手侧");
    assert!(
        b[..first_opp].iter().all(|x| x.side == MINE),
        "我方在前、对手在后"
    );
    assert!(b[first_opp..].iter().all(|x| x.side == OPP));
}

/* ───────────── 三态与侧可用性 ───────────── */

/// 每个计数器恰好登记一条规格——全 Always、深渊诅咒有标签、连击与奥秘触发有数时，我方 57 枚按 id 表
/// 顺序一枚不缺，对手侧 54 枚（去掉单例与对手不可得的三项）。
#[test]
fn every_counter_id_has_exactly_one_badge_under_always() {
    let mut fx = Fx::new().all_always();
    fx.counters.my_abyssal_curse = Some(1);
    fx.counters.opp_abyssal_curse = Some(1);
    fx.counters.my_combo = Some(0);
    fx.counters.opp_combo = Some(0);
    fx.counters.my_secrets_triggered = Some(0);
    fx.counters.opp_secrets_triggered = Some(0);
    // 两个回合窗口量：缺省 = 这一回合没看全，连 Always 也不出；看全了写 0
    fx.counters.my_combo_this_turn = Some(0);
    fx.counters.opp_combo_this_turn = Some(0);
    fx.counters.my_enemy_hero_hits_this_turn = Some(0);
    fx.counters.opp_enemy_hero_hits_this_turn = Some(0);
    let b = fx.badges();
    assert_eq!(ids(&b, MINE), SPECIAL_COUNTER_IDS);
    let want_opp: Vec<SpecialCounterId> = SPECIAL_COUNTER_IDS
        .into_iter()
        .filter(|id| {
            !matches!(
                id,
                C::Ceaseless | C::DragonsInHand | C::NonClassCardsAddedToHand
            )
        })
        .collect();
    assert_eq!(ids(&b, OPP), want_opp);
    for x in &b {
        assert_eq!(x.tone, counter_tone(x.id), "{:?}", x.id);
        assert_eq!(
            x.label,
            UiText::key(format!("counter.{}", x.id.as_str())),
            "{:?}",
            x.id
        );
    }
}

/// 三态：never 压过 auto=true；always 连 0 也显示（零值降级）；模式表缺这一格按 auto。
/// 英雄技能次数的 auto 要本侧有相关卡，两侧都给协同位。
#[test]
fn never_beats_auto_and_always_shows_zero() {
    let mut fx = Fx::new();
    fx.counters.my_hero_power = 2;
    fx.counters.opp_hero_power = 1;
    fx.counters.my_hero_power_synergy = Some(true);
    fx.counters.opp_hero_power_synergy = Some(true);
    let b = fx.badges();
    assert_eq!(mine_text(&b, C::HeroPower), "2");
    assert!(find(&b, C::HeroPower, OPP).is_some());

    let fx = fx.mode(C::HeroPower, CounterVis::Never, CounterVis::Auto);
    let b = fx.badges();
    assert!(find(&b, C::HeroPower, MINE).is_none(), "never 压过 auto");
    assert!(find(&b, C::HeroPower, OPP).is_some(), "另一侧不受影响");

    let b = Fx::new()
        .mode(C::MaxResources, CounterVis::Always, CounterVis::Auto)
        .badges();
    let max = find(&b, C::MaxResources, MINE).expect("always 显示 0");
    assert_eq!(render(&max.text, &[]), "0");
    assert_eq!(max.zero, Some(true));
    assert!(find(&b, C::MaxResources, OPP).is_none());
}

/// 模式表缺项按 auto：与显式 auto 得到相同结果。
#[test]
fn missing_mode_reads_as_auto() {
    let mut fx = Fx::new();
    fx.counters.my_hero_power = 1;
    fx.counters.my_hero_power_synergy = Some(true);
    assert!(fx.settings.counter_modes.is_empty());
    let implicit = fx.badges();
    let fx = fx.mode(C::HeroPower, CounterVis::Auto, CounterVis::Auto);
    assert_eq!(fx.badges(), implicit);
    assert!(find(&implicit, C::HeroPower, MINE).is_some());
}

/// 计数器模块关闭或本帧无 counters 时，两侧都不显示。
#[test]
fn module_off_or_no_counters_yields_nothing() {
    let mut fx = Fx::new().all_always();
    assert!(!fx.badges().is_empty());
    fx.settings.show_counters = false;
    assert!(fx.badges().is_empty());
    let settings = BadgeSettings {
        show_counters: true,
        ..BadgeSettings::default()
    };
    let state = AppState::default();
    assert!(counter_badges(&BadgeInput::from_state(&state, &settings)).is_empty());
}

/* ───────────── 各条 Auto 口径的门控 ───────────── */

/// 战棋局：卡牌 / 协同 / 场攻 / 法力上限 / 本职业牌的 Auto 关掉；死亡、抽牌这类不看战棋。
#[test]
fn battlegrounds_gates_card_synergy_and_board_counters() {
    let mut fx = Fx::new();
    fx.counters.my_galakrond = 3;
    fx.counters.my_galakrond_synergy = Some(true);
    fx.counters.my_combo_synergy = Some(true);
    fx.counters.my_combo = Some(0);
    fx.counters.my_board_atk = 5;
    fx.counters.my_max_resources = 4;
    fx.counters.my_class_played = 2;
    fx.counters.my_minions_died = 2;
    let gated = [
        C::Galakrond,
        C::Combo,
        C::Atk,
        C::MaxResources,
        C::ClassPlayed,
    ];
    let b = fx.badges();
    for id in gated {
        assert!(find(&b, id, MINE).is_some(), "构筑局 {id:?} 该出现");
    }
    fx.game_type = "GT_BATTLEGROUNDS_FRIENDLY";
    let b = fx.badges();
    for id in gated {
        assert!(find(&b, id, MINE).is_none(), "战棋局 {id:?} 不该自动出现");
    }
    assert_eq!(mine_text(&b, C::Died), "2", "死亡数不看战棋");
}

/// 本回合出牌 / 场攻 / 法力上限只在对局中自动显示（结算画面不残留）。
#[test]
fn in_game_gates_played_atk_and_max_resources() {
    let mut fx = Fx::new();
    fx.counters.my_cards_played_this_turn = 3;
    fx.counters.my_board_atk = 5;
    fx.counters.my_max_resources = 4;
    let b = fx.badges();
    assert_eq!(mine_text(&b, C::Played), "3");
    assert_eq!(mine_text(&b, C::Atk), "5");
    assert_eq!(mine_text(&b, C::MaxResources), "4");
    fx.in_game = false;
    let b = fx.badges();
    for id in [C::Played, C::Atk, C::MaxResources] {
        assert!(find(&b, id, MINE).is_none(), "{id:?} 局外不残留");
    }
}

/// 尸体两项：死亡骑士按职业自动显示（连 0 也出）；过载：萨满按职业自动显示；职业取本侧。
#[test]
fn class_gates_corpses_and_overload_per_side() {
    let mut fx = Fx::new();
    fx.my_class = "DEATHKNIGHT";
    fx.opp_class = "SHAMAN";
    let b = fx.badges();
    assert_eq!(mine_text(&b, C::Corpses), "0");
    assert_eq!(mine_text(&b, C::CorpsesSpent), "0");
    assert!(find(&b, C::Corpses, OPP).is_none());
    let overload = find(&b, C::Overload, OPP).expect("对手萨满");
    assert_eq!(render(&overload.text, &[]), "0");
    assert!(find(&b, C::Overload, MINE).is_none());
    // 非死亡骑士：花过尸体也带出「尸体」本项
    let mut fx = Fx::new();
    fx.counters.opp_corpses_spent = 2;
    let b = fx.badges();
    assert!(find(&b, C::Corpses, OPP).is_some());
    assert!(find(&b, C::CorpsesSpent, OPP).is_some());
}

/// 元素连击：对手连 2 回合即显示，我方无协同不凭数值显示（elementalStreakAuto 的接线）。
#[test]
fn elemental_streak_shows_for_opponent_streak_only() {
    let mut fx = Fx::new();
    fx.counters.my_elemental_streak = 5;
    fx.counters.opp_elemental_streak = 2;
    let b = fx.badges();
    assert!(find(&b, C::ElementalStreak, MINE).is_none());
    assert_eq!(
        render(&find(&b, C::ElementalStreak, OPP).expect("对手").text, &[]),
        "2"
    );
}

/// 万灵节：至少两种种族才自动显示；法术学派：只在本侧有相关卡时自动显示，施放过几种学派不单独拉起。
#[test]
fn menagerie_and_schools_autos() {
    let mut fx = Fx::new();
    fx.counters.my_tribes = vec!["MURLOC".to_string()];
    fx.counters.my_spell_schools = vec![SpellSchoolCountVM {
        school: "FIRE".to_string(),
        count: 2,
    }];
    fx.counters.opp_schools_synergy = Some(true);
    let b = fx.badges();
    assert!(find(&b, C::Menagerie, MINE).is_none());
    assert!(
        find(&b, C::Schools, MINE).is_none(),
        "施放过火焰法术但没有相关卡：不自动显示"
    );
    assert_eq!(
        render(&find(&b, C::Schools, OPP).expect("对手学派").text, &[]),
        "0"
    );
    fx.counters.my_tribes.push("BEAST".to_string());
    assert!(find(&fx.badges(), C::Menagerie, MINE).is_some());
}

/// 亡语召唤数 / 随从法力 / 英雄技能次数 / 龙 / 法术学派：有值没相关卡不自动显示，本侧有相关卡才出（0 也出）、
/// 另一侧不受影响；「总是」照出、「从不」照不出；战棋不自动显示。友方随从阵亡维持「有值或有相关卡」。
#[test]
fn five_match_counters_show_only_with_a_related_card() {
    use SpecialCounterId as C;
    let five = [
        C::DeathrattleSummons,
        C::MinionMana,
        C::HeroPower,
        C::Dragons,
        C::Schools,
    ];
    let mut fx = Fx::new();
    let c = &mut fx.counters;
    (c.my_deathrattle_summons, c.opp_deathrattle_summons) = (Some(3), Some(1));
    (c.my_minion_mana, c.opp_minion_mana) = (Some(12), Some(4));
    (c.my_hero_power, c.opp_hero_power) = (2, 1);
    (c.my_dragons_played, c.opp_dragons_played) = (1, 2);
    c.my_spell_schools = vec![SpellSchoolCountVM {
        school: "FROST".to_string(),
        count: 1,
    }];
    c.my_minions_died = 2;
    let b = fx.badges();
    for id in five {
        assert!(
            find(&b, id, MINE).is_none(),
            "{id:?} 我方有值没相关卡不自动显示"
        );
        if id == C::DeathrattleSummons {
            assert_eq!(
                render(
                    &find(&b, id, OPP).expect("对手亡语召唤≥1自动显示").text,
                    &[]
                ),
                "1"
            );
        } else {
            assert!(find(&b, id, OPP).is_none(), "{id:?} 有值没相关卡不自动显示");
        }
    }
    assert_eq!(mine_text(&b, C::Died), "2", "友方随从阵亡仍按有值显示");

    let c = &mut fx.counters;
    c.my_deathrattle_summons_synergy = Some(true);
    c.opp_minion_mana_synergy = Some(true);
    c.my_hero_power_synergy = Some(true);
    c.opp_dragons_synergy = Some(true);
    c.my_schools_synergy = Some(true);
    let b = fx.badges();
    assert_eq!(mine_text(&b, C::DeathrattleSummons), "3");
    assert_eq!(
        render(
            &find(&b, C::DeathrattleSummons, OPP)
                .expect("对手亡语召唤")
                .text,
            &[]
        ),
        "1"
    );
    assert_eq!(
        render(
            &find(&b, C::MinionMana, OPP).expect("对手随从法力").text,
            &[]
        ),
        "4/30"
    );
    assert!(find(&b, C::MinionMana, MINE).is_none());
    assert_eq!(mine_text(&b, C::HeroPower), "2");
    assert!(find(&b, C::HeroPower, OPP).is_none());
    assert_eq!(
        render(&find(&b, C::Dragons, OPP).expect("对手龙").text, &[]),
        "2"
    );
    assert!(find(&b, C::Dragons, MINE).is_none());
    assert_eq!(
        render(&find(&b, C::Schools, MINE).expect("我方学派").text, &[]),
        "FROST×1"
    );
    assert!(find(&b, C::Schools, OPP).is_none());

    // 有相关卡、还没有值：0 也出
    let mut zero = Fx::new();
    zero.counters.my_dragons_synergy = Some(true);
    zero.counters.my_minion_mana_synergy = Some(true);
    let b = zero.badges();
    assert_eq!(mine_text(&b, C::Dragons), "0");
    assert_eq!(mine_text(&b, C::MinionMana), "0/30");

    // 「总是」不看相关卡、「从不」压过相关卡；战棋里相关卡也不拉起
    let mut always = Fx::new();
    for id in five {
        always = always.mode(id, CounterVis::Always, CounterVis::Never);
    }
    always.counters.opp_dragons_synergy = Some(true);
    let b = always.badges();
    for id in five {
        assert!(find(&b, id, MINE).is_some(), "{id:?} 总是照出");
        assert!(find(&b, id, OPP).is_none(), "{id:?} 从不照不出");
    }
    fx.game_type = "GT_BATTLEGROUNDS";
    let b = fx.badges();
    for id in five {
        assert!(find(&b, id, MINE).is_none(), "{id:?} 战棋不出");
        assert!(find(&b, id, OPP).is_none(), "{id:?} 战棋不出");
    }
}

/* ───────────── 数值文案 ───────────── */

/// 各条的数值格式（COUNTER_SPECS 的 value）：本回合括号、本 / 上回合、欠 / 锁、克苏恩身材、青玉下一只、
/// 集齐进度、纳迦巨人费用、圣契减费、无界空宇费用。
#[test]
fn value_formats_per_spec() {
    let mut fx = Fx::new().all_always();
    let c = &mut fx.counters;
    c.my_minions_died = 8;
    c.my_minions_died_this_turn = 2;
    c.my_cards_drawn = 5;
    c.my_spells_this_turn = 1;
    c.my_spells_last_turn = 2;
    c.my_elementals_last_turn = 3;
    c.my_overload_owed = 2;
    c.my_overload_locked = 3;
    c.opp_overload_owed = 2;
    c.my_cthun_atk = 4;
    c.my_cthun_hp = 2;
    c.my_jade = 4;
    c.my_cthun_pieces = 3;
    c.my_elwynn_boars = 7;
    c.my_spell_mana = 7;
    c.my_libram_reduction = 2;
    c.ceaseless = 37;
    c.my_fatigue = 2;
    let b = fx.badges();
    for (id, want) in [
        (C::Died, "8 (2)"),
        (C::Drawn, "5"),
        (C::Spells, "1/2"),
        (C::Elementals, "0/3"),
        (C::Overload, "2/3"),
        (C::Cthun, "10/8"),
        (C::Jade, "5/5"),
        (C::CthunShattered, "3/4"),
        (C::ElwynnBoar, "7/10"),
        (C::Rafaam, "0/9"),
        (C::SpellMana, "7 → 13"),
        (C::LibramReduction, "-2"),
        (C::Ceaseless, "63 (37)"),
        (C::Fatigue, "3"),
        (C::Discovers, "0"),
        (C::DragonsInHand, "0"),
    ] {
        assert_eq!(mine_text(&b, id), want, "{id:?}");
    }
    let opp_overload = find(&b, C::Overload, OPP).expect("对手过载");
    assert_eq!(render(&opp_overload.text, &[]), "2", "锁定为 0 不写");
    // 语义零值覆盖全部格式化零状态（「0/9」「0/30」「+0/+0」「1/1」「6/6」等均标记为 zero: Some(true)）
    assert_eq!(find(&b, C::Rafaam, MINE).expect("拉法姆").zero, Some(true));
    assert_eq!(find(&b, C::Discovers, MINE).expect("发现").zero, Some(true));
}

/// 法术学派 / 万灵节 / 延系的枚举翻译（悬浮层 `tEnum`）：字典缺键原样写 raw，空 raw 的项不写；
/// 学派写「名×次数」以空格连接；万灵节空表是空串（Always 时也不造 0）。
#[test]
fn enum_texts_translate_with_raw_fallback() {
    let dict = [
        ("school.FIRE", "火焰"),
        ("race.MURLOC", "鱼人"),
        ("race.BEAST", "野兽"),
        ("misc.unknown", "未知"),
    ];
    let mut fx = Fx::new().all_always();
    fx.counters.my_spell_schools = vec![
        SpellSchoolCountVM {
            school: "FIRE".to_string(),
            count: 2,
        },
        SpellSchoolCountVM {
            school: "FROST".to_string(),
            count: 1,
        },
        SpellSchoolCountVM {
            school: String::new(),
            count: 1,
        },
    ];
    fx.counters.my_tribes = vec!["MURLOC".to_string(), String::new(), "BEAST".to_string()];
    fx.counters.opp_kindred_schools = Some(vec!["FIRE".to_string(), String::new()]);
    fx.counters.my_kindred_schools = Some(vec![String::new()]);
    let b = fx.badges();
    let schools = find(&b, C::Schools, MINE).expect("学派");
    assert_eq!(render(&schools.text, &dict), "火焰×2 FROST×1");
    let menagerie = find(&b, C::Menagerie, MINE).expect("万灵节");
    assert_eq!(render(&menagerie.text, &dict), "鱼人 野兽");
    assert_eq!(
        render(&find(&b, C::Kindred, MINE).expect("我方延系").text, &dict),
        "",
        "缺 raw 的项不写，也不当成没有（不写 0）"
    );
    let empty = find(&b, C::Menagerie, OPP).expect("对手万灵节（always）");
    assert_eq!(render(&empty.text, &dict), "");
    assert_eq!(empty.zero, Some(true));
    let kindred = find(&b, C::Kindred, OPP).expect("对手延系");
    assert_eq!(render(&kindred.text, &dict), "火焰");
}

/// `card-support-questions.md` Q19：还能让出来的类型写成那张随从的类型集合，以“/”连接。
#[test]
fn menagerie_renders_flexible_types() {
    let dict = [
        ("race.DRAGON", "龙"),
        ("race.BEAST", "野兽"),
        ("race.MURLOC", "鱼人"),
        ("race.ALL", "全部"),
    ];
    let mut fx = Fx::new().all_always();
    fx.counters.my_tribes = vec![
        "DRAGON".to_string(),
        "BEAST/MURLOC".to_string(),
        "ALL".to_string(),
    ];
    let b = fx.badges();
    let menagerie = find(&b, C::Menagerie, MINE).expect("万灵节");
    assert_eq!(render(&menagerie.text, &dict), "龙 野兽/鱼人 全部");
}

/// `card-support-questions.md` Q17：全场阵亡两侧同一个数（本局与本回合），只在本侧有协同牌时自动显示；
/// 鲜血符文只在本侧有戈霍恩时自动显示。
#[test]
fn died_all_and_blood_runes_show_with_their_synergy() {
    use SpecialCounterId as C;
    let mut fx = Fx::new();
    fx.counters.my_minions_died = 3;
    fx.counters.opp_minions_died = 2;
    fx.counters.opp_minions_died_this_turn = 1;
    fx.counters.my_blood_runes = Some(4);
    let b = fx.badges();
    assert!(find(&b, C::DiedAll, MINE).is_none());
    assert!(find(&b, C::BloodRunes, MINE).is_none());
    fx.counters.my_died_all_synergy = Some(true);
    fx.counters.opp_died_all_synergy = Some(true);
    fx.counters.my_blood_runes_synergy = Some(true);
    let b = fx.badges();
    assert_eq!(mine_text(&b, C::DiedAll), "5 (1)");
    let opp = find(&b, C::DiedAll, OPP).expect("对手侧同一个数");
    assert_eq!(render(&opp.text, &[]), "5 (1)");
    assert_eq!(mine_text(&b, C::BloodRunes), "10");
    assert!(find(&b, C::BloodRunes, OPP).is_none());
}

/// `card-support-questions.md` Q17 第 2 批：虚空灵魂、伊森德雷显示下一次的值（次数 + 1），被绑的大法师写 n/4；有次数或本侧有协同牌
/// 时自动显示，大法术只在本侧有奥兰纳时自动显示。
#[test]
fn q17_batch_two_badges_show_next_values() {
    use SpecialCounterId as C;
    let mut fx = Fx::new();
    fx.counters.my_void_soul = Some(2);
    fx.counters.opp_archmage = Some(3);
    fx.counters.my_big_spells = Some(4);
    fx.counters.my_colossus = Some(1);
    let b = fx.badges();
    assert_eq!(mine_text(&b, C::VoidSoul), "3");
    let opp = find(&b, C::Archmage, OPP).expect("对手已有大法师阵亡");
    assert_eq!(render(&opp.text, &[]), "3/4");
    assert!(find(&b, C::Ysondre, MINE).is_none());
    assert!(
        find(&b, C::BigSpells, MINE).is_none(),
        "没有奥兰纳不自动显示"
    );
    assert_eq!(mine_text(&b, C::Colossus), "2×2");
    fx.counters.my_ysondre_synergy = Some(true);
    fx.counters.my_big_spells_synergy = Some(true);
    let b = fx.badges();
    assert_eq!(mine_text(&b, C::Ysondre), "1");
    assert_eq!(mine_text(&b, C::BigSpells), "4");
}

/// `card-support-questions.md` Q17 第 3 批：死亡之翼减费写“-n”，葛拉卡与基尔加丹写“+n/+n”；友方攻击、野兽进场、对角色施法只在本侧有对应卡时
/// 自动显示。连击在补充事实拿不准（缺省）时不显示。
#[test]
fn q17_batch_three_badges() {
    use SpecialCounterId as C;
    let mut fx = Fx::new();
    fx.counters.my_deathwing = Some(7);
    fx.counters.opp_golakka = Some(2);
    fx.counters.my_kiljaeden = Some(4);
    fx.counters.my_friendly_attacks = Some(5);
    fx.counters.my_beasts_summoned = Some(1);
    fx.counters.my_target_spells = Some(3);
    let b = fx.badges();
    assert_eq!(mine_text(&b, C::Deathwing), "-7");
    let opp = find(&b, C::Golakka, OPP).expect("对手葛拉卡有增益");
    assert_eq!(render(&opp.text, &[]), "+2/+2");
    assert_eq!(mine_text(&b, C::Kiljaeden), "+4/+4");
    for id in [C::FriendlyAttacks, C::BeastsSummoned, C::TargetSpells] {
        assert!(find(&b, id, MINE).is_none(), "{id:?} 没有对应卡不自动显示");
    }
    fx.counters.my_friendly_attacks_synergy = Some(true);
    fx.counters.my_combo = Some(2);
    fx.counters.my_combo_synergy = Some(true);
    let b = fx.badges();
    assert_eq!(mine_text(&b, C::FriendlyAttacks), "5");
    assert_eq!(mine_text(&b, C::Combo), "2");
    fx.counters.my_combo = None;
    let b = fx.badges();
    assert!(find(&b, C::Combo, MINE).is_none(), "连击拿不准时不显示");
}

/// `card-support-questions.md` Q17 第 4 批：星界自动机、青玉展品写“+n/+n”，新兵增益写“+攻/+血”；治疗量只在本侧有晶角雄鹿时自动显示。
#[test]
fn q17_batch_four_badges() {
    use SpecialCounterId as C;
    let mut fx = Fx::new();
    fx.counters.my_automaton = Some(2);
    fx.counters.opp_jade_display = Some(3);
    fx.counters.my_recruit_buff_atk = Some(2);
    fx.counters.my_recruit_buff_hp = Some(1);
    fx.counters.my_healed = Some(7);
    let b = fx.badges();
    assert_eq!(mine_text(&b, C::Automaton), "+2/+2");
    let opp = find(&b, C::JadeDisplay, OPP).expect("对手青玉展品有增益");
    assert_eq!(render(&opp.text, &[]), "+3/+3");
    assert_eq!(mine_text(&b, C::RecruitBuff), "+2/+1");
    assert!(
        find(&b, C::Healed, MINE).is_none(),
        "没有晶角雄鹿不自动显示"
    );
    fx.counters.my_healed_synergy = Some(true);
    let b = fx.badges();
    assert_eq!(mine_text(&b, C::Healed), "7");
}

/// `card-support-questions.md` Q17 第 5a 批：星灵减费写“-n”；阿沙隆列进化名，没有进化时不显示；魔网只写大于 0 的段；
/// 小行星写“2+n”，没有加成不自动显示。
#[test]
fn q17_batch_five_a_badges() {
    use SpecialCounterId as C;
    let mut fx = Fx::new();
    fx.counters.my_protoss = Some(3);
    fx.counters.my_ashalon = Some(vec!["风怒".into(), "嘲讽".into()]);
    fx.counters.opp_leyline_cost = Some(4);
    fx.counters.my_leyline_effect = Some(1);
    fx.counters.my_leyline_trigger = Some(2);
    fx.counters.my_asteroid = Some(1);
    let b = fx.badges();
    assert_eq!(mine_text(&b, C::Protoss), "-3");
    assert_eq!(mine_text(&b, C::Ashalon), "风怒 · 嘲讽");
    assert!(find(&b, C::Ashalon, OPP).is_none(), "对手没有进化");
    let opp = find(&b, C::Leyline, OPP).expect("对手有魔网减费");
    assert_eq!(render(&opp.text, &[]), "-4");
    assert_eq!(mine_text(&b, C::Leyline), "+1 · ×2");
    assert_eq!(mine_text(&b, C::Asteroid), "2+1");
    assert!(find(&b, C::Asteroid, OPP).is_none(), "对手没有加成");
    assert_eq!(super::leyline_text(0, 0, 0), "0");
}

/// 弃牌数与邪能法术数是通用对局量，有数没协同不自动显示、有协同才出（0 也出）；雷弗拉尔打出过就出，
/// 对手没打出过也没亮出过则不出。
#[test]
fn r12_discarded_fel_spells_and_renferal_badges() {
    use SpecialCounterId as C;
    let mut fx = Fx::new();
    fx.counters.my_discarded = Some(3);
    fx.counters.opp_discarded = Some(1);
    fx.counters.opp_discarded_synergy = Some(true);
    fx.counters.my_fel_spells_synergy = Some(true);
    fx.counters.opp_fel_spells = Some(4);
    fx.counters.my_renferal = Some(2);
    let b = fx.badges();
    assert!(
        find(&b, C::Discarded, MINE).is_none(),
        "我方弃过牌但没有地狱公爵：不自动显示"
    );
    let opp = find(&b, C::Discarded, OPP).expect("对手有协同牌");
    assert_eq!(render(&opp.text, &[]), "1");
    assert_eq!(mine_text(&b, C::FelSpells), "0", "有协同、还没施放也显示 0");
    assert!(find(&b, C::FelSpells, OPP).is_none(), "对手没有邪能钓鱼者");
    assert_eq!(mine_text(&b, C::Renferal), "2");
    assert!(find(&b, C::Renferal, OPP).is_none(), "对手没打出过雷弗拉尔");
    // 小节：弃牌数、邪能法术数走对局色，雷弗拉尔走卡牌色
    assert_eq!(opp.tone, CounterBadgeTone::Match);
    let renferal = find(&b, C::Renferal, MINE).expect("我方雷弗拉尔");
    assert_eq!(renferal.tone, CounterBadgeTone::Card);
    // 战棋里三枚都不自动显示
    fx.game_type = "GT_BATTLEGROUNDS";
    let b = fx.badges();
    for id in [C::Discarded, C::FelSpells, C::Renferal] {
        assert!(find(&b, id, MINE).is_none(), "{id:?} 战棋不出");
        assert!(find(&b, id, OPP).is_none(), "{id:?} 战棋不出");
    }
}

/// 既定产品自动显示口径：我方协同，对手协同或值超过 2；战棋不出。
/// 对手侧协同牌或值 > 2 任一满足即显示（恰好 2 不显示）；战棋两侧都不出。
#[test]
fn two_mana_auto_follows_visibility_contract() {
    use super::two_mana_auto;
    for (opp, n, synergy, bg, want) in [
        (false, 0, true, false, true),
        (false, 0, false, false, false),
        (false, 9, false, false, false),
        (true, 0, true, false, true),
        (true, 2, false, false, false),
        (true, 3, false, false, true),
        (true, 3, false, true, false),
        (false, 1, true, true, false),
    ] {
        assert_eq!(
            two_mana_auto(opp, n, synergy, bg),
            want,
            "opp={opp} n={n} synergy={synergy} bg={bg}"
        );
    }
}

/// 2 费打出（HDT `CardsPlayedFor2ManaCounter`）：我方有青玉守卫 / 玉莲帮捣蛋鬼才自动显示（0 也显示），没有时
/// 打出再多也不显示；对手侧没亮出协同牌时值 ≤ 2 不显示、> 2 显示；归对局色；Always 连 0 也出。
#[test]
fn two_mana_badges_show_for_synergy_or_opponent_count_above_two() {
    use SpecialCounterId as C;
    let mut fx = Fx::new();
    fx.counters.my_two_mana = Some(5);
    fx.counters.opp_two_mana = Some(2);
    let b = fx.badges();
    assert!(
        find(&b, C::TwoMana, MINE).is_none(),
        "我方 5 张但没有协同牌：不自动显示"
    );
    assert!(
        find(&b, C::TwoMana, OPP).is_none(),
        "对手 2 张、没亮出协同牌：不自动显示"
    );
    fx.counters.my_two_mana_synergy = Some(true);
    fx.counters.opp_two_mana = Some(3);
    let b = fx.badges();
    assert_eq!(mine_text(&b, C::TwoMana), "5");
    let opp = find(&b, C::TwoMana, OPP).expect("对手 3 张：值 > 2 自动显示");
    assert_eq!(render(&opp.text, &[]), "3");
    assert_eq!(opp.tone, CounterBadgeTone::Match);
    // 有协同、还没打出：0 也显示
    let mut fresh = Fx::new();
    fresh.counters.opp_two_mana_synergy = Some(true);
    let b = fresh.badges();
    let opp = find(&b, C::TwoMana, OPP).expect("对手亮出过协同牌");
    assert_eq!(render(&opp.text, &[]), "0");
    assert!(find(&b, C::TwoMana, MINE).is_none());
    // Always：没有数据也出 0
    let b = Fx::new()
        .mode(C::TwoMana, CounterVis::Always, CounterVis::Always)
        .badges();
    assert_eq!(mine_text(&b, C::TwoMana), "0");
    assert!(find(&b, C::TwoMana, OPP).is_some());
    // 战棋不出
    fx.game_type = "GT_BATTLEGROUNDS";
    let b = fx.badges();
    assert!(find(&b, C::TwoMana, MINE).is_none());
    assert!(find(&b, C::TwoMana, OPP).is_none());
}

/// 标签 / 悬停详情 / 小节：标签恒 `counter.<id>`，详情 = `标签 · 数值` 换行接 `counterTip.<id>`；
/// 字典缺解释时解释段为空串（不显示键名）。
#[test]
fn label_tip_and_tone_of_a_badge() {
    let dict = [
        ("counter.fatigue", "疲劳"),
        ("counterTip.fatigue", "下一次疲劳伤害"),
    ];
    let b = Fx::new()
        .mode(C::Fatigue, CounterVis::Always, CounterVis::Never)
        .badges();
    let fatigue = find(&b, C::Fatigue, MINE).expect("疲劳");
    assert_eq!(fatigue.tone, CounterBadgeTone::Resource);
    assert_eq!(render(&fatigue.label, &dict), "疲劳");
    let tip = &fatigue.tip;
    assert_eq!(render(tip, &dict), "疲劳 · 1\n下一次疲劳伤害");
    assert_eq!(render(tip, &[("counter.fatigue", "疲劳")]), "疲劳 · 1\n");
}

/// 线上形状：camelCase、`tip` 恒写、`danger` / `zero` 只写 true、枚举小写。
#[test]
fn badge_wire_shape() {
    let mut fx = Fx::new().mode(C::Fatigue, CounterVis::Always, CounterVis::Never);
    fx.my_deck_left = Some(2);
    let b = fx.badges();
    let v = serde_json::to_value(find(&b, C::Fatigue, MINE).expect("疲劳")).expect("序列化");
    assert_eq!(
        v,
        serde_json::json!({
            "id": "fatigue",
            "side": "mine",
            "tone": "resource",
            "label": { "key": "counter.fatigue" },
            "text": { "raw": "1" },
            "tip": {
                "parts": [
                    { "parts": [{ "key": "counter.fatigue" }, { "raw": "1" }], "sep": " · " },
                    { "key": "counterTip.fatigue", "fallback": { "raw": "" } }
                ],
                "sep": "\n"
            },
            "visible": true,
            "danger": true
        })
    );
    let back: CounterBadgeVM = serde_json::from_value(v).expect("读回");
    assert_eq!(&back, find(&b, C::Fatigue, MINE).expect("疲劳"));
}

/* ───────────── 输入装配 ───────────── */

/// 从本帧快照取：我方牌库读 `deck.totalRemaining`（没有卡组按 99），对手读 `opp.deckCount`，职业各取本侧。
#[test]
fn from_state_reads_the_frame_fields() {
    let settings = BadgeSettings::default();
    let mut state = AppState {
        game: GameVM {
            in_game: true,
            game_type: Some("GT_RANKED".to_string()),
            my_class: Some("PALADIN".to_string()),
            ..GameVM::default()
        },
        opp: OppVM {
            klass: Some("ROGUE".to_string()),
            deck_count: 12,
            ..OppVM::default()
        },
        ..AppState::default()
    };
    let input = BadgeInput::from_state(&state, &settings);
    assert!(input.counters.is_none());
    assert!(input.in_game);
    assert_eq!(input.game_type, Some("GT_RANKED"));
    assert_eq!(input.my_class, Some("PALADIN"));
    assert_eq!(input.opp_class, Some("ROGUE"));
    assert_eq!(input.my_deck_left, None);
    assert_eq!(input.opp_deck_left, 12);
    state.deck = Some(DeckVM {
        total_remaining: 4,
        ..DeckVM::default()
    });
    state.counters = Some(CountersVM::default());
    let input = BadgeInput::from_state(&state, &settings);
    assert_eq!(input.my_deck_left, Some(4));
    assert!(input.counters.is_some());
}

/// 设置 JSON → 三项：缺键 / 类型不符按 false；`counterModes` 逐项覆盖、未知值不覆盖、非对象按全 auto。
#[test]
fn badge_settings_from_settings_json() {
    let s = BadgeSettings::from_settings_json(&serde_json::json!({
        "showCounters": true,
        "clickThroughLocked": "yes",
        "counterModes": { "fatigue": { "mine": "never", "opp": "bogus" } }
    }));
    assert!(s.show_counters);
    assert!(!s.click_through_locked, "类型不符按 false");
    assert_eq!(s.vis(C::Fatigue, MINE), CounterVis::Never);
    assert_eq!(s.vis(C::Fatigue, OPP), CounterVis::Auto, "未知值不覆盖");
    assert_eq!(s.vis(C::Rafaam, MINE), CounterVis::Auto);
    assert_eq!(s.counter_modes.len(), 122);

    let empty = BadgeSettings::from_settings_json(&serde_json::Value::Null);
    assert!(!empty.show_counters);
    assert!(!empty.click_through_locked);
    assert_eq!(empty.counter_modes, default_counter_modes());
}
