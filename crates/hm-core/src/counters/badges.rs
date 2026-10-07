//! 悬浮层计数徽章（WASM 批 4，O-03；台账 `ir2/raw/C.md` §1.1）：两侧徽章「显不显、写什么字、属于哪一节、
//! 默认收起态露不露、要不要上危险色」的宿主口径，产出 [`CounterBadgeVM`] 列表挂到 `AppState.counterBadges`
//! （`hm-app` 的 `compose_frame`）。
//!
//! # TS 出处（行号以 6fd4357b 为准）
//!
//! | TS | Rust |
//! | --- | --- |
//! | `overlayHud.ts:861-1328` `COUNTER_SPECS`（57 条：数值文案 + Auto 口径） | `counter_spec` 逐条（每臂注 TS 行号） |
//! | `overlayHud.ts:815-859` `num` / `flag` / `cardCounter` / `synergyCounter` | `Pick` / `card_counter` / `synergy_counter` |
//! | `overlayHud.ts:1408-1433` `visibleCounters`（侧可得 → 有值 → 三态，id 序即 DOM 序） | `side_badges` |
//! | `overlayHud.ts:1436` / `1450-1455` `COUNTER_MAX_SHOWN` / `counterShownCount`（默认 6 枚，锁定全显） | `COUNTER_MAX_SHOWN` → [`CounterBadgeVM::visible`] |
//! | `overlayHud.ts:1343-1354` `counterSemantics`（疲劳将致命 → `.bad` ▼） | [`CounterBadgeVM::danger`] |
//! | `overlayHud.ts:1373-1381` `applyCounterTone`（值为 `'0'` → `.zero`） | [`CounterBadgeVM::zero`] |
//! | `overlayHud.ts:1356-1358` + `overlay/counters.ts:165-168` `counterTipText` / `counterBadgeTitle` | [`CounterBadgeVM::tip`] |
//! | `overlayHud.ts:1383-1401` `counterBadge`（标签 `counter.<id>`、`tone-*` 类） | [`CounterBadgeVM::label`] / [`CounterBadgeVM::tone`] |
//! | `overlay/counters.ts` 的 Auto / 文案纯函数（`fatigueAutoVisible` …… `overloadLabel`） | 本模块同名私有函数 |
//! | `overlay/panel.ts:10-12` `playedThisTurnVisible`、`:98-107` `i18nEnumValue`（悬浮层 `tEnum`） | `played_this_turn_visible` / `enum_text` |
//! | `counters.ts` `shouldShowCounter` / `counterSideAvailable` / `SPECIAL_COUNTER_TONE` | [`super::should_show_counter`] / [`super::counter_side_available`] / [`super::counter_tone`] |
//!
//! # 仍留在渲染层的
//!
//! - 「+N」展开 / 收起（`countersExpanded`，窗口里的会话记忆，换局复位）：宿主只给 `visible`（默认收起态露不露），
//!   用户展开后渲染层全显；溢出数 = 该侧 `visible == false` 的枚数；锁定穿透时宿主已全给 `true`；
//! - 哪个窗口画哪一侧（独立窗 `soloPanel`）、DOM 增量补丁（`countersPatchPlan`）、高度重测（`counterHostNeedsRefit`）。
//!
//! # 与规范的出入（照 TS 行为）
//!
//! `counters.ts` 的注释说徽章优先级是 turn > game > resource > tribe > card（规范 §6.6），但 TS 实现从未按小节
//! 排序——`visibleCounters` 按 `COUNTER_SPECS` 的顺序出，「最多 6 枚」截的也是这个顺序。这里照 TS 行为。

use crate::game_type::is_battlegrounds_type;
use crate::ipc::CounterSide;
use crate::types::{
    AppState, CounterModes, CounterVis, CountersVM, SpecialCounterId, SpellSchoolCountVM, UiText,
    SPECIAL_COUNTER_IDS,
};

use super::{
    counter_side_available, counter_tone, default_counter_modes, sanitize_counter_modes,
    should_show_counter,
};

pub use hm_contract::badges::{CounterBadgeTone, CounterBadgeVM};

/// 每侧默认最多露出的枚数（`overlayHud.ts:1436` `COUNTER_MAX_SHOWN`，规范 §6.6）；其余进「+N」。
const COUNTER_MAX_SHOWN: usize = 6;

/// 本侧牌库张数不可知时的占位（TS `deck?.totalRemaining ?? 99`）：够大，不触发「≤ 6 / ≤ 3」两条阈值。
const DECK_LEFT_UNKNOWN: i64 = 99;

/// 克苏恩本体身材（Firestone CthunParser：DEFAULT + tag），`overlay/counters.ts` 的 `CTHUN_BASE_ATK/HP`。
const CTHUN_BASE: i64 = 6;

/// 无界空宇基础费用（`overlay/counters.ts` 的 `CEASELESS_BASE_COST`）。
const CEASELESS_BASE_COST: i64 = 100;

/// 纳迦巨人基础费用（`overlay/counters.ts` 的 `NAGA_GIANT_BASE_COST`）。
const NAGA_GIANT_BASE_COST: i64 = 20;

/// 徽章区读的三项设置（TS 读 `state.settings.showCounters` / `.counterModes` / `.clickThroughLocked`）。
///
/// [`Default`] 是「计数器模块关、全 auto、未锁定」；`counter_modes` 里缺的 id 按 `auto` 读
/// （TS `counterModes?.[id]?.[side]` 缺省即 auto）。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct BadgeSettings {
    /// 悬浮层模块「机制计数器」（关着时两侧都不出徽章）
    pub show_counters: bool,
    /// 锁定穿透：徽章点不到「+N」，全部露出
    pub click_through_locked: bool,
    /// 各计数器双方 Auto / Always / Never
    pub counter_modes: CounterModes,
}

impl BadgeSettings {
    /// 从设置的 JSON 形态取（宿主传下发给渲染层的那份脱敏设置分片——三项都不是密钥，与渲染层读到的是同一份）。
    /// 缺键 / 类型不符按 `false`；`counterModes` 不是对象时按全 `auto`，未知值不覆盖（[`sanitize_counter_modes`]）。
    #[must_use]
    pub fn from_settings_json(settings: &serde_json::Value) -> Self {
        let flag = |key: &str| {
            settings
                .get(key)
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(false)
        };
        BadgeSettings {
            show_counters: flag("showCounters"),
            click_through_locked: flag("clickThroughLocked"),
            counter_modes: sanitize_counter_modes(settings.get("counterModes"))
                .unwrap_or_else(default_counter_modes),
        }
    }

    /// 该计数器该侧的三态（缺省 `auto`）。
    fn vis(&self, id: SpecialCounterId, side: CounterSide) -> CounterVis {
        self.counter_modes
            .get(&id)
            .map_or(CounterVis::Auto, |modes| match side {
                CounterSide::Mine => modes.mine,
                CounterSide::Opp => modes.opp,
            })
    }
}

/// 一帧的输入：本帧快照里徽章要读的字段（TS `visibleCounters` 的 `liveState()` 读点）。
#[derive(Debug, Clone, Copy)]
pub struct BadgeInput<'a> {
    /// `state.counters`（无对局数据时 `None`：两侧都不出徽章）
    pub counters: Option<&'a CountersVM>,
    pub settings: &'a BadgeSettings,
    /// `game.inGame`
    pub in_game: bool,
    /// `game.gameType`（战棋局关掉卡牌 / 协同类计数器的 Auto）
    pub game_type: Option<&'a str>,
    /// `game.myClass`（我方死亡骑士 → 尸体两项 Auto；萨满 → 过载 Auto）
    pub my_class: Option<&'a str>,
    /// `opp.klass`
    pub opp_class: Option<&'a str>,
    /// `deck.totalRemaining`（没有卡组时 `None`，按 99）：我方疲劳的 Auto 与危险色按它
    pub my_deck_left: Option<i64>,
    /// `opp.deckCount`：对手疲劳的 Auto 与危险色按它（各自的牌库，WP-4b #12）
    pub opp_deck_left: i64,
}

impl<'a> BadgeInput<'a> {
    /// 从本帧快照取（宿主帧装配：`counters` / `game` / `opp` / `deck` 都已叠好）。
    #[must_use]
    pub fn from_state(state: &'a AppState, settings: &'a BadgeSettings) -> Self {
        BadgeInput {
            counters: state.counters.as_ref(),
            settings,
            in_game: state.game.in_game,
            game_type: state.game.game_type.as_deref(),
            my_class: state.game.my_class.as_deref(),
            opp_class: state.opp.klass.as_deref(),
            my_deck_left: state.deck.as_ref().map(|d| d.total_remaining),
            opp_deck_left: state.opp.deck_count,
        }
    }
}

/// 本帧两侧要画的徽章：我方在前、对手在后，各侧按 [`SPECIAL_COUNTER_IDS`] 的顺序（= TS `COUNTER_SPECS`）。
///
/// 每侧逐个计数器（TS `visibleCounters`）：该侧不可得（单例 / 对手日志不可得）跳过 → 该侧无数据（深渊诅咒缺
/// 标签）跳过、连 Always 也不显示 → 三态判定（never 压过一切、always 连 0 也显示、auto 交给本条口径）。
/// 计数器模块关着、或本帧没有 `counters` 时为空表。
#[must_use]
pub fn counter_badges(input: &BadgeInput<'_>) -> Vec<CounterBadgeVM> {
    let Some(counters) = input.counters.filter(|_| input.settings.show_counters) else {
        return Vec::new();
    };
    let bg = is_battlegrounds_type(input.game_type);
    let mut out = Vec::new();
    for side in [CounterSide::Mine, CounterSide::Opp] {
        side_badges(counters, input, side, bg, &mut out);
    }
    out
}

/// 一侧的徽章（TS `visibleCounters(side)` + `counterShownCount` 的「前 6 枚」）。
fn side_badges(
    c: &CountersVM,
    input: &BadgeInput<'_>,
    side: CounterSide,
    bg: bool,
    out: &mut Vec<CounterBadgeVM>,
) {
    let pick = Pick {
        opp: side == CounterSide::Opp,
    };
    let klass = pick.pick(input.my_class, input.opp_class);
    let ctx = Ctx {
        in_game: input.in_game,
        bg,
        klass,
        is_dk: klass == Some("DEATHKNIGHT"),
        deck_left: pick.pick(
            input.my_deck_left.unwrap_or(DECK_LEFT_UNKNOWN),
            input.opp_deck_left,
        ),
    };
    let mut shown = 0usize;
    for id in SPECIAL_COUNTER_IDS {
        // 对手侧不可得 / 单例：与设置页同表（counterSideAvailable，C-22）
        if !counter_side_available(id, side) {
            continue;
        }
        // 该侧无数据（value() 返回 null）：连 Always 也隐藏
        let Some(spec) = counter_spec(id, c, pick, &ctx) else {
            continue;
        };
        if !should_show_counter(input.settings.vis(id, side), spec.auto) {
            continue;
        }
        let visible = input.settings.click_through_locked || shown < COUNTER_MAX_SHOWN;
        shown += 1;
        out.push(badge(id, side, spec, visible));
    }
}

/// 一条规格在本侧算出的结果（TS `CounterSpec.value` / `.auto` + `counterSemantics`）。
#[derive(Debug)]
struct Spec {
    text: UiText,
    auto: bool,
    danger: bool,
}

/// 本侧上下文（TS `CounterCtx`）。
#[derive(Debug)]
struct Ctx<'a> {
    in_game: bool,
    bg: bool,
    klass: Option<&'a str>,
    is_dk: bool,
    /// 本侧牌库剩余（我方 `deck.totalRemaining ?? 99`、对手 `opp.deckCount`）
    deck_left: i64,
}

/// 按侧取字段（TS `num` / `flag`：`side === 'mine' ? mine : opp`，缺省按 0 / false）。
#[derive(Debug, Clone, Copy)]
struct Pick {
    opp: bool,
}

impl Pick {
    fn pick<T>(self, mine: T, opp: T) -> T {
        if self.opp {
            opp
        } else {
            mine
        }
    }

    /// TS `num`（数值字段）。
    fn n(self, mine: i64, opp: i64) -> i64 {
        self.pick(mine, opp)
    }

    /// TS `num` 读 B2-21 新机制字段（缺省即 0）。
    fn n_opt(self, mine: Option<i64>, opp: Option<i64>) -> i64 {
        self.pick(mine, opp).unwrap_or(0)
    }

    /// TS `flag`（`*Synergy`，缺省即 false）。
    fn on(self, mine: Option<bool>, opp: Option<bool>) -> bool {
        self.pick(mine, opp).unwrap_or(false)
    }
}

/// 57 条规格（`overlayHud.ts:861-1328`，每臂注 TS 起始行）：`None` = 该侧无数据（连 Always 也隐藏）。
fn counter_spec(id: SpecialCounterId, c: &CountersVM, s: Pick, x: &Ctx<'_>) -> Option<Spec> {
    use SpecialCounterId as C;
    match id {
        // :862
        C::Fatigue => Some(fatigue(c, s, x)),
        // :871
        C::Died => turn_total(
            s.n(c.my_minions_died, c.opp_minions_died),
            s.n(c.my_minions_died_this_turn, c.opp_minions_died_this_turn),
        ),
        // :883
        C::Drawn => turn_total(
            s.n(c.my_cards_drawn, c.opp_cards_drawn),
            s.n(c.my_cards_drawn_this_turn, c.opp_cards_drawn_this_turn),
        ),
        // :895 结算画面不残留本回合出牌
        C::Played => {
            let n = s.n(c.my_cards_played_this_turn, c.opp_cards_played_this_turn);
            shown(int(n), played_this_turn_visible(x.in_game, n))
        }
        // :903
        C::Atk => {
            let n = s.n(c.my_board_atk, c.opp_board_atk);
            shown(int(n), x.in_game && !x.bg && n > 0)
        }
        // :909
        C::Schools => {
            let list = s.pick(&c.my_spell_schools, &c.opp_spell_schools);
            shown(
                schools_text(list),
                !list.is_empty() || s.on(c.my_schools_synergy, c.opp_schools_synergy),
            )
        }
        // :922
        C::Corpses => corpses(s.n(c.my_corpses, c.opp_corpses), c, s, x),
        // :932
        C::CorpsesSpent => corpses(s.n(c.my_corpses_spent, c.opp_corpses_spent), c, s, x),
        // :942
        C::Excavate => {
            let n = s.n(c.my_excavate, c.opp_excavate);
            shown(
                int(n),
                n > 0 || s.on(c.my_excavate_synergy, c.opp_excavate_synergy),
            )
        }
        // :950
        C::Dragons => {
            let n = s.n(c.my_dragons_played, c.opp_dragons_played);
            shown(
                int(n),
                n > 0 || s.on(c.my_dragons_synergy, c.opp_dragons_synergy),
            )
        }
        // :958
        C::MaxResources => {
            let n = s.n(c.my_max_resources, c.opp_max_resources);
            shown(int(n), x.in_game && !x.bg && n > 0)
        }
        // :964 欠费 / 锁定（锁定为 0 不写）
        C::Overload => {
            let owed = s.n(c.my_overload_owed, c.opp_overload_owed);
            let locked = s.n(c.my_overload_locked, c.opp_overload_locked);
            shown(
                UiText::raw(overload_label(owed, locked)),
                owed > 0
                    || locked > 0
                    || s.on(c.my_overload_synergy, c.opp_overload_synergy)
                    || x.klass == Some("SHAMAN"),
            )
        }
        // :978 本回合 / 上回合
        C::Spells => {
            let now = s.n(c.my_spells_this_turn, c.opp_spells_this_turn);
            let last = s.n(c.my_spells_last_turn, c.opp_spells_last_turn);
            shown(UiText::raw(format!("{now}/{last}")), now > 0 || last > 0)
        }
        // :987
        C::Elementals => {
            let now = s.n(c.my_elementals_this_turn, c.opp_elementals_this_turn);
            let last = s.n(c.my_elementals_last_turn, c.opp_elementals_last_turn);
            shown(
                UiText::raw(format!("{now}/{last}")),
                now > 0 || last > 0 || s.on(c.my_elementals_synergy, c.opp_elementals_synergy),
            )
        }
        // :997
        C::HeroPower => {
            let n = s.n(c.my_hero_power, c.opp_hero_power);
            shown(int(n), hero_power_auto_visible(n))
        }
        // :1003 已打出随从的不重复种族
        C::Menagerie => {
            let tribes = s.pick(&c.my_tribes, &c.opp_tribes);
            shown(
                enum_list("race", tribes),
                menagerie_auto_visible(tribes.len()),
            )
        }
        // :1010
        C::ClassPlayed => {
            let n = s.n(c.my_class_played, c.opp_class_played);
            shown(int(n), class_played_auto_visible(n, x.bg))
        }
        // :1016 本体 6/6 + 加成
        C::Cthun => {
            let atk_buff = s.n(c.my_cthun_atk, c.opp_cthun_atk);
            let hp_buff = s.n(c.my_cthun_hp, c.opp_cthun_hp);
            let (atk, hp) = cthun_body_stats(atk_buff, hp_buff);
            shown(
                UiText::raw(format!("{atk}/{hp}")),
                card_specific_counter_auto(
                    x.bg,
                    atk_buff.max(hp_buff),
                    s.on(c.my_cthun_synergy, c.opp_cthun_synergy),
                ),
            )
        }
        // :1034 下一只青玉 n/n
        C::Jade => {
            let tag = s.n(c.my_jade, c.opp_jade);
            let next = next_jade_size(tag);
            shown(
                UiText::raw(format!("{next}/{next}")),
                card_specific_counter_auto(x.bg, tag, s.on(c.my_jade_synergy, c.opp_jade_synergy)),
            )
        }
        // :1048
        C::Galakrond => card_counter(
            x,
            s.n(c.my_galakrond, c.opp_galakrond),
            s.on(c.my_galakrond_synergy, c.opp_galakrond_synergy),
            plain,
        ),
        // :1056
        C::CthunShattered => card_counter(
            x,
            s.n(c.my_cthun_pieces, c.opp_cthun_pieces),
            s.on(c.my_cthun_shattered_synergy, c.opp_cthun_shattered_synergy),
            |v| format!("{v}/4"),
        ),
        // :1065
        C::Pogo => card_counter(
            x,
            s.n(c.my_pogo, c.opp_pogo),
            s.on(c.my_pogo_synergy, c.opp_pogo_synergy),
            plain,
        ),
        // :1066
        C::WatchPost => card_counter(
            x,
            s.n(c.my_watch_post, c.opp_watch_post),
            s.on(c.my_watch_post_synergy, c.opp_watch_post_synergy),
            plain,
        ),
        // :1074
        C::Libram => card_counter(
            x,
            s.n(c.my_libram, c.opp_libram),
            s.on(c.my_libram_synergy, c.opp_libram_synergy),
            plain,
        ),
        // :1075
        C::Relic => card_counter(
            x,
            s.n(c.my_relic, c.opp_relic),
            s.on(c.my_relic_synergy, c.opp_relic_synergy),
            plain,
        ),
        // :1076
        C::AbyssalCurse => abyssal_curse(c, s, x),
        // :1092
        C::Imbue => card_counter(
            x,
            s.n(c.my_imbue, c.opp_imbue),
            s.on(c.my_imbue_synergy, c.opp_imbue_synergy),
            plain,
        ),
        // :1093
        C::Starship => card_counter(
            x,
            s.n(c.my_starship, c.opp_starship),
            s.on(c.my_starship_synergy, c.opp_starship_synergy),
            plain,
        ),
        // :1101
        C::Secrets => card_counter(
            x,
            s.n(c.my_secrets, c.opp_secrets),
            s.on(c.my_secrets_synergy, c.opp_secrets_synergy),
            plain,
        ),
        // :1109
        C::Holy => card_counter(
            x,
            s.n(c.my_holy, c.opp_holy),
            s.on(c.my_holy_synergy, c.opp_holy_synergy),
            plain,
        ),
        // :1111 星舰零件沿用星舰协同旗
        C::StarshipPieces => card_counter(
            x,
            s.n(c.my_starship_pieces, c.opp_starship_pieces),
            s.on(c.my_starship_synergy, c.opp_starship_synergy),
            plain,
        ),
        // :1120
        C::SpellsPlayed => synergy_counter(
            x,
            s.n(c.my_spells_played, c.opp_spells_played),
            s.on(c.my_spells_played_synergy, c.opp_spells_played_synergy),
            plain,
        ),
        // :1128
        C::Combo => synergy_counter(
            x,
            s.n(c.my_combo, c.opp_combo),
            s.on(c.my_combo_synergy, c.opp_combo_synergy),
            plain,
        ),
        // :1129
        C::OtherClass => synergy_counter(
            x,
            s.n(c.my_other_class, c.opp_other_class),
            s.on(c.my_other_class_synergy, c.opp_other_class_synergy),
            plain,
        ),
        // :1137
        C::Shuffled => synergy_counter(
            x,
            s.n(c.my_shuffled, c.opp_shuffled),
            s.on(c.my_shuffled_synergy, c.opp_shuffled_synergy),
            plain,
        ),
        // :1145 只有我方一份（对手侧不可得，上游已跳过）
        C::Discovers => synergy_counter(
            x,
            c.my_discovers,
            c.my_discovers_synergy.unwrap_or(false),
            plain,
        ),
        // :1151
        C::HeroAttacks => synergy_counter(
            x,
            s.n(c.my_hero_attacks, c.opp_hero_attacks),
            s.on(c.my_hero_attacks_synergy, c.opp_hero_attacks_synergy),
            plain,
        ),
        // :1159 协同卡，或对手已连 ≥ 2 回合
        C::ElementalStreak => {
            let streak = s.n(c.my_elemental_streak, c.opp_elemental_streak);
            shown(
                int(streak),
                elemental_streak_auto(
                    s.opp,
                    streak,
                    s.on(
                        c.my_elemental_streak_synergy,
                        c.opp_elemental_streak_synergy,
                    ),
                    x.bg,
                ),
            )
        }
        // :1172
        C::LocationsUsed => synergy_counter(
            x,
            s.n(c.my_locations_used, c.opp_locations_used),
            s.on(c.my_locations_used_synergy, c.opp_locations_used_synergy),
            plain,
        ),
        // :1180
        C::DamageOnTurn => synergy_counter(
            x,
            s.n(c.my_damage_on_turn, c.opp_damage_on_turn),
            s.on(c.my_damage_on_turn_synergy, c.opp_damage_on_turn_synergy),
            plain,
        ),
        // :1188
        C::DragonsSummoned => synergy_counter(
            x,
            s.n(c.my_dragons_summoned, c.opp_dragons_summoned),
            s.on(
                c.my_dragons_summoned_synergy,
                c.opp_dragons_summoned_synergy,
            ),
            plain,
        ),
        // :1196
        C::PiratesSummoned => synergy_counter(
            x,
            s.n(c.my_pirates_summoned, c.opp_pirates_summoned),
            s.on(
                c.my_pirates_summoned_synergy,
                c.opp_pirates_summoned_synergy,
            ),
            plain,
        ),
        // :1204
        C::Treants => synergy_counter(
            x,
            s.n(c.my_treants, c.opp_treants),
            s.on(c.my_treants_synergy, c.opp_treants_synergy),
            plain,
        ),
        // :1212
        C::TreantsDead => synergy_counter(
            x,
            s.n(c.my_treants_dead, c.opp_treants_dead),
            s.on(c.my_treants_dead_synergy, c.opp_treants_dead_synergy),
            plain,
        ),
        // :1220
        C::EarthenGolem => synergy_counter(
            x,
            s.n(c.my_earthen_golems, c.opp_earthen_golems),
            s.on(c.my_earthen_golems_synergy, c.opp_earthen_golems_synergy),
            plain,
        ),
        // :1229
        C::VolatileSkeleton => card_counter(
            x,
            s.n(c.my_volatile_skeletons, c.opp_volatile_skeletons),
            s.on(
                c.my_volatile_skeletons_synergy,
                c.opp_volatile_skeletons_synergy,
            ),
            plain,
        ),
        // :1237
        C::ElwynnBoar => card_counter(
            x,
            s.n(c.my_elwynn_boars, c.opp_elwynn_boars),
            s.on(c.my_elwynn_boars_synergy, c.opp_elwynn_boars_synergy),
            |v| format!("{v}/10"),
        ),
        // :1246
        C::ChaoticTendril => card_counter(
            x,
            s.n(c.my_chaotic_tendrils, c.opp_chaotic_tendrils),
            s.on(
                c.my_chaotic_tendrils_synergy,
                c.opp_chaotic_tendrils_synergy,
            ),
            plain,
        ),
        // :1254 当前费用 (事件数)；单例，只有我方一份
        C::Ceaseless => shown(
            UiText::raw(ceaseless_label(c.ceaseless)),
            synergy_only_auto(x.bg, c.ceaseless_synergy.unwrap_or(false)),
        ),
        // :1261 只有我方一份
        C::DragonsInHand => shown(
            int(c.my_dragons_in_hand),
            synergy_only_auto(x.bg, c.my_dragons_in_hand_synergy.unwrap_or(false)),
        ),
        // :1267
        C::NotInDeck => synergy_counter(
            x,
            s.n(c.my_not_in_deck, c.opp_not_in_deck),
            s.on(c.my_not_in_deck_synergy, c.opp_not_in_deck_synergy),
            plain,
        ),
        // :1275
        C::OverloadGame => synergy_counter(
            x,
            s.n(c.my_overload_game, c.opp_overload_game),
            s.on(c.my_overload_game_synergy, c.opp_overload_game_synergy),
            plain,
        ),
        // :1283 花费 → 纳迦巨人当前费用
        C::SpellMana => synergy_counter(
            x,
            s.n(c.my_spell_mana, c.opp_spell_mana),
            s.on(c.my_spell_mana_synergy, c.opp_spell_mana_synergy),
            |v| format!("{v} → {}", naga_giant_cost(v)),
        ),
        // :1293
        C::LibramReduction => synergy_counter(
            x,
            s.n(c.my_libram_reduction, c.opp_libram_reduction),
            s.on(
                c.my_libram_reduction_synergy,
                c.opp_libram_reduction_synergy,
            ),
            |v| format!("-{v}"),
        ),
        // :1303 B2-21：字段缺省即 0
        C::Herald => card_counter(
            x,
            s.n_opt(c.my_herald, c.opp_herald),
            s.on(c.my_herald_synergy, c.opp_herald_synergy),
            plain,
        ),
        // :1304 上一回合打出的种族 + 施放的学派
        C::Kindred => shown(
            kindred_text(
                s.pick(
                    c.my_kindred_races.as_deref(),
                    c.opp_kindred_races.as_deref(),
                ),
                s.pick(
                    c.my_kindred_schools.as_deref(),
                    c.opp_kindred_schools.as_deref(),
                ),
            ),
            synergy_only_auto(x.bg, s.on(c.my_kindred_synergy, c.opp_kindred_synergy)),
        ),
        // :1319
        C::Rafaam => card_counter(
            x,
            s.n_opt(c.my_rafaam, c.opp_rafaam),
            s.on(c.my_rafaam_synergy, c.opp_rafaam_synergy),
            |v| format!("{v}/9"),
        ),
    }
}

/// 有值的规格（无危险色）。
fn shown(text: UiText, auto: bool) -> Option<Spec> {
    Some(Spec {
        text,
        auto,
        danger: false,
    })
}

/// 疲劳（`overlayHud.ts:862-870` + `counterSemantics` 的疲劳分支）。
fn fatigue(c: &CountersVM, s: Pick, x: &Ctx<'_>) -> Spec {
    let side = s.n(c.my_fatigue, c.opp_fatigue);
    let damage = fatigue_next_damage(side);
    Spec {
        text: int(damage),
        // 任一方疲劳 > 0 或牌库 ≤ 6（fatigueAutoVisible），再按本侧收窄
        auto: fatigue_auto_visible(c.my_fatigue, c.opp_fatigue, x.deck_left)
            && (side > 0 || x.deck_left <= 6),
        // 下次伤害 > 1 或**本侧**牌库 ≤ 3：坏消息（WP-4b #12：此前两侧都读我方牌库）
        danger: damage > 1 || x.deck_left <= 3,
    }
}

/// 「本局累计 (本回合)」两项（死亡 / 抽牌）：任一非零即自动显示。
fn turn_total(total: i64, this_turn: i64) -> Option<Spec> {
    shown(
        UiText::raw(counter_turn_suffix(total, this_turn)),
        total > 0 || this_turn > 0,
    )
}

/// 尸体 / 已花费尸体：两项同一条 Auto（死亡骑士，或任一项非零，或有协同）。
fn corpses(n: i64, c: &CountersVM, s: Pick, x: &Ctx<'_>) -> Option<Spec> {
    shown(
        int(n),
        x.is_dk
            || s.n(c.my_corpses, c.opp_corpses) > 0
            || s.n(c.my_corpses_spent, c.opp_corpses_spent) > 0
            || s.on(c.my_corpses_synergy, c.opp_corpses_synergy),
    )
}

/// 深渊诅咒（`overlayHud.ts:1076-1091`）：缺 `TAG_SCRIPT_DATA_NUM_1` 整侧隐藏（含 Always）；协同门控只能让
/// 「已有标签但当前为 0」的一侧亮出来，不会凭空造一个 0（WP-4b #16）。
fn abyssal_curse(c: &CountersVM, s: Pick, x: &Ctx<'_>) -> Option<Spec> {
    let damage = s.pick(c.my_abyssal_curse, c.opp_abyssal_curse)?;
    shown(
        int(damage),
        abyssal_auto_visible(Some(damage), x.bg)
            || synergy_only_auto(x.bg, s.on(c.my_abyssal_synergy, c.opp_abyssal_synergy)),
    )
}

/// 「有数值或有协同」的卡牌专属计数（TS `cardCounter`，Auto = `cardSpecificCounterAuto`）。
fn card_counter(x: &Ctx<'_>, n: i64, synergy: bool, value: fn(i64) -> String) -> Option<Spec> {
    shown(
        UiText::raw(value(n)),
        card_specific_counter_auto(x.bg, n, synergy),
    )
}

/// 只有协同卡才自动显示（TS `synergyCounter`，Auto = `synergyOnlyAuto`，Firestone `cards` 门控）。
fn synergy_counter(x: &Ctx<'_>, n: i64, synergy: bool, value: fn(i64) -> String) -> Option<Spec> {
    shown(UiText::raw(value(n)), synergy_only_auto(x.bg, synergy))
}

/// TS 工厂的默认 `format = String`。
fn plain(n: i64) -> String {
    n.to_string()
}

/// 整数原样（JS `String(n)`）。
fn int(n: i64) -> UiText {
    UiText::raw(n.to_string())
}

/// 悬浮层的枚举翻译 `ui.tEnum(prefix, raw)`（`overlay.ts:228` → `i18nEnumValue`）：缺 raw 写 `misc.unknown`，
/// 字典里没有 `<prefix>.<raw>` 时原样写 raw。
fn enum_text(prefix: &str, raw: &str) -> UiText {
    if raw.is_empty() {
        return UiText::key("misc.unknown");
    }
    UiText::key(format!("{prefix}.{raw}")).or_missing(UiText::raw(raw))
}

/// 枚举列表以空格连接（`values.map(tEnum).join(' ')`；空表是空串）。
fn enum_list(prefix: &str, values: &[String]) -> UiText {
    if values.is_empty() {
        return UiText::raw("");
    }
    UiText::join(values.iter().map(|v| enum_text(prefix, v)).collect(), " ")
}

/// 法术学派（`overlayHud.ts:912-916`）：`学派×次数` 以空格连接；一个都没有写 `0`。
fn schools_text(list: &[SpellSchoolCountVM]) -> UiText {
    if list.is_empty() {
        return UiText::raw("0");
    }
    UiText::join(
        list.iter()
            .map(|k| {
                UiText::join(
                    vec![
                        enum_text("school", &k.school),
                        UiText::raw(format!("×{}", k.count)),
                    ],
                    "",
                )
            })
            .collect(),
        " ",
    )
}

/// 延系（`overlayHud.ts:1307-1316`）：上一回合的种族在前、学派在后，以空格连接；一个都没有写 `0`。
fn kindred_text(races: Option<&[String]>, schools: Option<&[String]>) -> UiText {
    let parts: Vec<UiText> = races
        .unwrap_or_default()
        .iter()
        .map(|r| enum_text("race", r))
        .chain(
            schools
                .unwrap_or_default()
                .iter()
                .map(|k| enum_text("school", k)),
        )
        .collect();
    if parts.is_empty() {
        return UiText::raw("0");
    }
    UiText::join(parts, " ")
}

/// 一枚徽章（TS `counterBadge` + `applyCounterTone` + `counterTipText`）。
fn badge(id: SpecialCounterId, side: CounterSide, spec: Spec, visible: bool) -> CounterBadgeVM {
    let label = UiText::key(format!("counter.{}", id.as_str()));
    // 悬停详情 = `counterBadgeTitle(label, value, tOr('counterTip.<id>', ''))`：`标签 · 数值\n解释`。57 个 id 两份
    // 字典都有解释文案；万一缺键，解释段渲染成空串（TS 那时连换行一起省掉，这里会剩一个结尾换行）
    let tip = UiText::join(
        vec![
            UiText::join(vec![label.clone(), spec.text.clone()], " · "),
            UiText::key(format!("counterTip.{}", id.as_str())).or_missing(UiText::raw("")),
        ],
        "\n",
    );
    let zero = spec.text == UiText::raw("0");
    CounterBadgeVM {
        id,
        side,
        tone: counter_tone(id),
        label,
        text: spec.text,
        tip: Some(tip),
        visible,
        danger: spec.danger.then_some(true),
        zero: zero.then_some(true),
    }
}

/* ───────────── `src/shared/overlay/counters.ts` / `panel.ts` 的 Auto 与文案纯函数（同名平移） ───────────── */

/// `fatigueAutoVisible`：任一方已疲劳或牌库 ≤ 6。
fn fatigue_auto_visible(my_fatigue: i64, opp_fatigue: i64, deck_left: i64) -> bool {
    my_fatigue > 0 || opp_fatigue > 0 || deck_left <= 6
}

/// `fatigueNextDamage`：下一次疲劳伤害。
fn fatigue_next_damage(fatigue: i64) -> i64 {
    fatigue.saturating_add(1)
}

/// `heroPowerAutoVisible`：用过才自动显示。
fn hero_power_auto_visible(count: i64) -> bool {
    count > 0
}

/// `menagerieAutoVisible`：至少两种已打出随从种族。
fn menagerie_auto_visible(tribe_count: usize) -> bool {
    tribe_count >= 2
}

/// `classPlayedAutoVisible`：非战棋且打出过。
fn class_played_auto_visible(count: i64, bg: bool) -> bool {
    !bg && count > 0
}

/// `cardSpecificCounterAuto`：非战棋，有协同或已有数值。
fn card_specific_counter_auto(bg: bool, value: i64, synergy: bool) -> bool {
    !bg && (value > 0 || synergy)
}

/// `abyssalAutoVisible`：只按该侧手牌伤害自动显示；缺数隐藏。
fn abyssal_auto_visible(damage: Option<i64>, bg: bool) -> bool {
    !bg && damage.is_some_and(|d| d > 0)
}

/// `cthunBodyStats`：本体 6/6 + 加成（负加成按 0）。
fn cthun_body_stats(atk_buff: i64, hp_buff: i64) -> (i64, i64) {
    (
        CTHUN_BASE.saturating_add(atk_buff.max(0)),
        CTHUN_BASE.saturating_add(hp_buff.max(0)),
    )
}

/// `nextJadeSize`：`JADE_GOLEM` 标签是已召唤次数，下一只 = tag + 1。
fn next_jade_size(jade_tag: i64) -> i64 {
    jade_tag.max(0).saturating_add(1)
}

/// `counterTurnSuffix`：本局累计 + 本回合（有本回合才加括号）。
fn counter_turn_suffix(total: i64, this_turn: i64) -> String {
    if this_turn > 0 {
        format!("{total} ({this_turn})")
    } else {
        total.to_string()
    }
}

/// `synergyOnlyAuto`：只有协同卡才自动显示。
fn synergy_only_auto(bg: bool, synergy: bool) -> bool {
    !bg && synergy
}

/// `elementalStreakAuto`：协同卡，或对手侧已连续 ≥ 2 回合（Firestone opponent 口径）。
fn elemental_streak_auto(opp_side: bool, streak: i64, synergy: bool, bg: bool) -> bool {
    !bg && (synergy || (opp_side && streak >= 2))
}

/// `ceaselessLabel`：当前费用 (事件数)。
fn ceaseless_label(events: i64) -> String {
    let n = events.max(0);
    format!("{} ({n})", CEASELESS_BASE_COST.saturating_sub(n).max(0))
}

/// `nagaGiantCost`：max(0, 20 − 法术花费法力)。
fn naga_giant_cost(spell_mana: i64) -> i64 {
    NAGA_GIANT_BASE_COST
        .saturating_sub(spell_mana.max(0))
        .max(0)
}

/// `overloadLabel`：欠费 / 锁定（锁定为 0 不写）。
fn overload_label(owed: i64, locked: i64) -> String {
    if locked != 0 {
        format!("{owed}/{locked}")
    } else {
        owed.to_string()
    }
}

/// `playedThisTurnVisible`（`overlay/panel.ts:10-12`）：结算 / 非对局不显示「本回合出牌」。
fn played_this_turn_visible(in_game: bool, played: i64) -> bool {
    in_game && played > 0
}
