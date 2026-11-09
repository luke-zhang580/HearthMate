//! 悬浮层计数徽章：两侧徽章「显不显、写什么字、属于哪一节、
//! 默认收起态露不露、要不要上危险色」的宿主口径，产出 [`hm_contract::badges::CounterBadgeVM`] 列表挂到 `AppState.counterBadges`
//! （`hm-app` 的 `compose_frame`）。
//!
//! # 仍留在渲染层的
//!
//! - 「+N」展开 / 收起（`countersExpanded`，窗口里的会话记忆，换局复位）：宿主只给 `visible`（默认收起态露不露），
//!   用户展开后渲染层全显；溢出数 = 该侧 `visible == false` 的枚数；锁定穿透时宿主已全给 `true`；
//! - 哪个窗口画哪一侧、DOM 更新与高度重测由渲染层负责。
//!
//! # 登记顺序与默认显示上限
//!
//! 徽章按 SPECIAL_COUNTER_IDS 的登记顺序生成，不按小节重新排序。
//! 默认最多显示 6 枚时也按此顺序截取，小节类别不改变该顺序。

use hm_contract::counters::{CounterModes, CounterVis, SpecialCounterId, SPECIAL_COUNTER_IDS};
use hm_contract::game_type::is_battlegrounds_type;
use hm_contract::ipc::CounterSide;
use hm_contract::presentation::UiText;
use hm_contract::types::{AppState, CountersVM, SpellSchoolCountVM};

use super::{
    counter_side_available, counter_tone, default_counter_modes, reads_history,
    sanitize_counter_modes, should_show_counter, HistoryKind,
};

pub use hm_contract::badges::{CounterBadgeTone, CounterBadgeVM};

/// 本局历史的缺口（由 [`crate::tracker::Tracker::history_gap`] 给）：客户端内重连、离场后重连、
/// 中途接入之后，按事件累计的计数只是下界。`turn` 是缺口之后观测到的第一个回合号（缺口止于该回合，该回合及
/// 更早的可能缺记录；还没观测到回合号为 `None`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HistoryGap {
    pub turn: Option<i64>,
}

impl HistoryGap {
    /// 这类计数在当前回合 `turn` 还信不信（拿不准就不显示）。`Tag` 不受影响；`Game` 整局不信；`Turn` 要等到
    /// 缺口回合 `g` + 2 之后——`g+1` / `g+2` 两侧各完整走完一个回合，「本回合 / 上一回合」两段窗口才都落在缺口之后
    ///（上一回合只在本方回合结束时归档，缺口落在哪一方的回合上不可知，按最坏情况等两个回合号）；缺口回合还没
    /// 观测到时一律不信。
    fn trusts(self, kind: HistoryKind, turn: i64) -> bool {
        match kind {
            HistoryKind::Tag => true,
            HistoryKind::Game => false,
            HistoryKind::Turn => self
                .turn
                .is_some_and(|gap_turn| turn > gap_turn.saturating_add(2)),
        }
    }
}

/// 追踪器明确说「不知道」数值的（计数器，侧）（由 [`crate::tracker::Tracker::unknown_counters`] 给）：
/// `TAG_SCRIPT_DATA_NUM_*` 观测作废后账上只剩作废标记，而 [`CountersVM`] 里死亡之翼 / 葛拉卡 / 基尔加丹的
/// `Option<i64>` 只有「没有」（缺省 = 0）没有「不知道」，所以另走这张表：该侧这项任何模式（含 Always）都不出。
pub type UnknownCounter = (SpecialCounterId, CounterSide);

/// 自动档按本局模式的可用卡池收起的（计数器，侧）（由 [`crate::tracker::Tracker::unreachable_counters`] 给）：
/// 这枚计数器的相关卡在本局模式（标准 / 经典 / 竞技场）的卡池里没有一张合法，且该侧本局也没出现过任何一张相关卡
/// （没打出、没抽到、没被生成）。只影响 `auto`：Always 照出、Never 照旧压过一切。模式不明（狂野、乱斗、练习、
/// 未识别、对局元信息还没到）时 tracker 给空表，一切照旧。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnreachableCounter {
    pub id: SpecialCounterId,
    pub side: CounterSide,
}

/// 每侧默认最多露出的枚数，其余进「+N」。
const COUNTER_MAX_SHOWN: usize = 6;

/// 牌库张数未知时使用 99 作为显示判定占位，不触发 ≤ 6 或 ≤ 3 的危险阈值。
const DECK_LEFT_UNKNOWN: i64 = 99;

/// 克苏恩本体身材（Firestone CthunParser：DEFAULT + tag），`overlay/counters.ts` 的 `CTHUN_BASE_ATK/HP`。
const CTHUN_BASE: i64 = 6;

/// 无界空宇基础费用。
const CEASELESS_BASE_COST: i64 = 100;

/// 纳迦巨人基础费用。
const NAGA_GIANT_BASE_COST: i64 = 20;

/// 徽章区使用计数器开关、各计数器模式与锁定穿透设置。
///
/// [`Default`] 是「计数器模块关、全 auto、未锁定」；`counter_modes` 里缺的 id 按 `auto` 读
/// 模式表缺少该 id 或侧时使用 auto。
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
    /// 缺键 / 类型不符按 `false`；`counterModes` 不是对象时按全 `auto`，未知值不覆盖（[`crate::counters::sanitize_counter_modes`]）。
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

/// 本帧徽章判定需要的快照字段。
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
    /// `opp.deckCount`：对手疲劳的 Auto 与危险色按它（各自的牌库）
    pub opp_deck_left: i64,
    /// 该侧有法术的施放结果再也观测不到（[`crate::tracker::Tracker::spell_results_lost`]）：
    /// 依赖施放结果的计数连 Always 也不显示。`AppState` 不携带，由帧装配从 tracker 取。
    pub my_spell_results_lost: bool,
    pub opp_spell_results_lost: bool,
    /// 本局历史的缺口（[`crate::tracker::Tracker::history_gap`]）：按事件累计的计数
    /// （[`reads_history`] 的 `Game` / `Turn`）两侧连 Always 也不显示，回合窗口类在缺口回合之后重新可信。
    /// `AppState` 不携带，由帧装配从 tracker 取（[`Self::with_history_gap`]）；`None` = 没有缺口。
    pub history_gap: Option<HistoryGap>,
    /// `game.turn`：回合窗口类计数（[`HistoryKind::Turn`]）的缺口门按它判断
    pub turn: i64,
    /// 追踪器明确说「不知道」的（计数器，侧）（[`crate::tracker::Tracker::unknown_counters`]）：
    /// 任何模式都不出。`AppState` 不携带，由帧装配从 tracker 取（[`Self::with_unknown`]）；空表 = 都知道。
    pub unknown: &'a [UnknownCounter],
    /// 自动档按本局模式的可用卡池收起的（计数器，侧）（[`crate::tracker::Tracker::unreachable_counters`]）：
    /// 只在该侧三态为 `auto` 时不出。`AppState` 不携带，由帧装配从 tracker 取（[`Self::with_unreachable`]）；
    /// 空表 = 不门控。
    pub unreachable: &'a [UnreachableCounter],
}

impl<'a> BadgeInput<'a> {
    /// 从本帧快照取（宿主帧装配：`counters` / `game` / `opp` / `deck` 都已叠好）。
    /// 快照里没有「施放结果丢失」「历史缺口」「不知道的计数」「按模式收起的计数」，这里按未丢失 / 无缺口 /
    /// 都知道 / 不门控给，须再经 [`Self::with_spell_results_lost`] / [`Self::with_history_gap`] /
    /// [`Self::with_unknown`] / [`Self::with_unreachable`] 叠上。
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
            my_spell_results_lost: false,
            opp_spell_results_lost: false,
            history_gap: None,
            turn: state.game.turn,
            unknown: &[],
            unreachable: &[],
        }
    }

    /// 叠上 tracker 给的两侧「施放结果丢失」。
    #[must_use]
    pub fn with_spell_results_lost(mut self, mine: bool, opp: bool) -> Self {
        self.my_spell_results_lost = mine;
        self.opp_spell_results_lost = opp;
        self
    }

    /// 叠上 tracker 给的本局历史缺口。
    #[must_use]
    pub fn with_history_gap(mut self, gap: Option<HistoryGap>) -> Self {
        self.history_gap = gap;
        self
    }

    /// 叠上 tracker 给的「不知道」的计数。
    #[must_use]
    pub fn with_unknown(mut self, unknown: &'a [UnknownCounter]) -> Self {
        self.unknown = unknown;
        self
    }

    /// 叠上 tracker 给的「自动档按本局模式收起」的计数。
    #[must_use]
    pub fn with_unreachable(mut self, unreachable: &'a [UnreachableCounter]) -> Self {
        self.unreachable = unreachable;
        self
    }
}

/// 本帧两侧要画的徽章：我方在前、对手在后，各侧按 [`hm_contract::counters::SPECIAL_COUNTER_IDS`] 的顺序。
///
/// 每侧逐个计数器：该侧不可得（单例 / 对手日志不可得）跳过 → 该侧施放结果丢失
/// 或本局历史有缺口（`hidden_by_history_gap`）而这项按事件累计的跳过、连 Always 也不显示 → tracker 说
/// 这项「不知道」（[`BadgeInput::unknown`]）跳过、连 Always 也不显示 → 该侧无数据（深渊诅咒缺标签）跳过、
/// 连 Always 也不显示 → 三态判定（never 压过一切、always 连 0 也显示、auto 交给本条口径——但 tracker 说这项
/// 「相关卡在本局模式用不了、该侧也没出现过」（[`BadgeInput::unreachable`]）时 auto 不出）。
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

/// 一侧的徽章与默认可见数量；默认取登记顺序中的前 6 枚。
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
    let results_lost = pick.pick(input.my_spell_results_lost, input.opp_spell_results_lost);
    let mut shown = 0usize;
    for id in SPECIAL_COUNTER_IDS {
        // 对手侧不可得 / 单例：与设置页同表（counterSideAvailable）
        if !counter_side_available(id, side) {
            continue;
        }
        if results_lost && reads_spell_results(id) {
            continue;
        }
        if hidden_by_history_gap(id, input.history_gap, input.turn) {
            continue;
        }
        // tracker 明确说这项不知道（观测作废）：连 Always 也隐藏
        if input.unknown.contains(&(id, side)) {
            continue;
        }
        // 该侧无数据（value() 返回 null）：连 Always 也隐藏
        let Some(spec) = counter_spec(id, c, pick, &ctx) else {
            continue;
        };
        let vis = input.settings.vis(id, side);
        // 自动档按本局模式的可用卡池收起：相关卡在本模式用不了、该侧本局也没出现过（Always / Never 不受影响）
        if vis == CounterVis::Auto
            && input
                .unreachable
                .iter()
                .any(|u| u.id == id && u.side == side)
        {
            continue;
        }
        if !should_show_counter(vis, spec.auto) {
            continue;
        }
        let visible = input.settings.click_through_locked || shown < COUNTER_MAX_SHOWN;
        shown += 1;
        out.push(badge(id, side, spec, visible));
    }
}

/// 只数「成功施放」的计数（反制与结果未知的都不计）：tracker 里经 `cast_count` 或施放目标算的都在这里
/// 包括虚空之魂、大法术、巨像与对角色施法等累计量。
fn reads_spell_results(id: SpecialCounterId) -> bool {
    use SpecialCounterId as C;
    matches!(
        id,
        C::Schools
            | C::Spells
            | C::Secrets
            | C::Holy
            | C::SpellsPlayed
            | C::SpellMana
            | C::VoidSoul
            | C::BigSpells
            | C::Colossus
            | C::TargetSpells
            | C::FelSpells
    )
}

/// 与 [`reads_spell_results`] 使用相同的历史完整性门：本局历史有缺口时，按事件累计的计数
/// （[`reads_history`] 归 `Game` / `Turn` 的）连 Always 也不显示——缺口期间的事件没看到，数值只是下界；
/// 读标签的不受影响，回合窗口类在缺口回合之后重新可信（[`HistoryGap::trusts`]）。两侧同一道门：缺口是整局的。
fn hidden_by_history_gap(id: SpecialCounterId, gap: Option<HistoryGap>, turn: i64) -> bool {
    gap.is_some_and(|gap| !gap.trusts(reads_history(id), turn))
}

/// 一条规格在本侧算出的结果。
#[derive(Debug)]
struct Spec {
    text: UiText,
    auto: bool,
    danger: bool,
}

/// 本侧上下文。
#[derive(Debug)]
struct Ctx<'a> {
    in_game: bool,
    bg: bool,
    klass: Option<&'a str>,
    is_dk: bool,
    /// 本侧牌库剩余（我方 `deck.totalRemaining ?? 99`、对手 `opp.deckCount`）
    deck_left: i64,
}

/// 按侧读取数值或布尔字段，缺省分别按 0 或 false。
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

    /// 按侧读取数值字段。
    fn n(self, mine: i64, opp: i64) -> i64 {
        self.pick(mine, opp)
    }

    /// 按侧读取可缺省的数值字段，缺省为 0。
    fn n_opt(self, mine: Option<i64>, opp: Option<i64>) -> i64 {
        self.pick(mine, opp).unwrap_or(0)
    }

    /// 按侧读取协同标志，缺省为 false。
    fn on(self, mine: Option<bool>, opp: Option<bool>) -> bool {
        self.pick(mine, opp).unwrap_or(false)
    }
}

/// 57 条规格（每臂注 `overlayHud.ts` 起始行，行号以提交 `6fd4357b` 为准）：
/// `None` = 该侧无数据（连 Always 也隐藏）。
fn counter_spec(id: SpecialCounterId, c: &CountersVM, s: Pick, x: &Ctx<'_>) -> Option<Spec> {
    use SpecialCounterId as C;
    match id {
        // :862
        C::Fatigue => Some(fatigue(c, s, x)),
        // :871 `card-support-20261106` R12：本侧有星涌术 / 艾森娜 / 乌祖尔巨人时 0 也自动显示
        C::Died => turn_total_or_synergy(
            s.n(c.my_minions_died, c.opp_minions_died),
            s.n(c.my_minions_died_this_turn, c.opp_minions_died_this_turn),
            synergy_only_auto(x.bg, s.on(c.my_died_synergy, c.opp_died_synergy)),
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
        // :909 只在本侧有相关卡时自动显示（施放过几种学派不单独拉起；口径见 `synergy_counter`，文案另拼）
        C::Schools => {
            let list = s.pick(&c.my_spell_schools, &c.opp_spell_schools);
            shown(
                schools_text(list),
                synergy_only_auto(x.bg, s.on(c.my_schools_synergy, c.opp_schools_synergy)),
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
        // :950 只在本侧有相关卡时自动显示（打出过几条龙不单独拉起）
        C::Dragons => synergy_counter(
            x,
            s.n(c.my_dragons_played, c.opp_dragons_played),
            s.on(c.my_dragons_synergy, c.opp_dragons_synergy),
            plain,
        ),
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
        // :997 只在本侧有明根捕食花 / 冰霜巨人时自动显示（用过几次不单独拉起）
        C::HeroPower => synergy_counter(
            x,
            s.n(c.my_hero_power, c.opp_hero_power),
            s.on(c.my_hero_power_synergy, c.opp_hero_power_synergy),
            plain,
        ),
        // :1003 已打出随从的不重复种族
        C::Menagerie => {
            let tribes = s.pick(&c.my_tribes, &c.opp_tribes);
            shown(
                spaced(tribes.iter().filter_map(|t| tribe_text(t)).collect()),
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
        // 激活牌为 DMF_109 / MIS_914 / TTN_088（HSJSON 256589）；历史缺口时上游给 None，
        // 整格隐藏，即使 Always 也不显示，与连击的未知状态一致。
        C::SecretsTriggered => card_counter(
            x,
            s.pick(c.my_secrets_triggered, c.opp_secrets_triggered)?,
            s.on(
                c.my_secrets_triggered_synergy,
                c.opp_secrets_triggered_synergy,
            ),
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
            s.pick(c.my_combo, c.opp_combo)?,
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
        // 字段缺省为 0。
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
        // 克苏恩技能已触发种数（4 种全触发后克苏恩，帝国之眼效果三倍）；字段缺省即 0
        C::CthunAbilities => card_counter(
            x,
            s.n_opt(c.my_cthun_abilities, c.opp_cthun_abilities),
            s.on(c.my_cthun_abilities_synergy, c.opp_cthun_abilities_synergy),
            |v| format!("{v}/4"),
        ),
        // 亡语召唤数 / 随从法力：只在本侧有对应古神时自动显示（有数没卡不拉起）
        C::DeathrattleSummons => synergy_counter(
            x,
            s.n_opt(c.my_deathrattle_summons, c.opp_deathrattle_summons),
            s.on(
                c.my_deathrattle_summons_synergy,
                c.opp_deathrattle_summons_synergy,
            ),
            plain,
        ),
        C::MinionMana => synergy_counter(
            x,
            s.n_opt(c.my_minion_mana, c.opp_minion_mana),
            s.on(c.my_minion_mana_synergy, c.opp_minion_mana_synergy),
            |v| format!("{v}/30"),
        ),
        // `card-support-questions.md` Q17：双方合计的阵亡数（本局与本回合），两侧数值相同，各按本侧协同显示
        C::DiedAll => shown(
            UiText::raw(counter_turn_suffix(
                c.my_minions_died.saturating_add(c.opp_minions_died),
                c.my_minions_died_this_turn
                    .saturating_add(c.opp_minions_died_this_turn),
            )),
            synergy_only_auto(x.bg, s.on(c.my_died_all_synergy, c.opp_died_all_synergy)),
        ),
        // `card-support-questions.md` Q17：只在本侧有戈霍恩时自动显示
        C::BloodRunes => synergy_counter(
            x,
            s.n_opt(c.my_blood_runes, c.opp_blood_runes),
            s.on(c.my_blood_runes_synergy, c.opp_blood_runes_synergy),
            plain,
        ),
        // `card-support-questions.md` Q17：显示下一只恶魔的费用（1 + 本局成功施放的虚空灵魂数）
        C::VoidSoul => card_counter(
            x,
            s.n_opt(c.my_void_soul, c.opp_void_soul),
            s.on(c.my_void_soul_synergy, c.opp_void_soul_synergy),
            |v| v.saturating_add(1).to_string(),
        ),
        // `card-support-questions.md` Q17：亡语要另外 4 个被绑的大法师死亡
        C::Archmage => card_counter(
            x,
            s.n_opt(c.my_archmage, c.opp_archmage),
            s.on(c.my_archmage_synergy, c.opp_archmage_synergy),
            |v| format!("{v}/4"),
        ),
        // `card-support-questions.md` Q17：显示下次亡语召唤的龙数（本局死亡次数 + 1）
        C::Ysondre => card_counter(
            x,
            s.n_opt(c.my_ysondre, c.opp_ysondre),
            s.on(c.my_ysondre_synergy, c.opp_ysondre_synergy),
            |v| v.saturating_add(1).to_string(),
        ),
        // `card-support-questions.md` Q17：只在本侧有巨龙召唤者奥兰纳时自动显示
        C::BigSpells => synergy_counter(
            x,
            s.n_opt(c.my_big_spells, c.opp_big_spells),
            s.on(c.my_big_spells_synergy, c.opp_big_spells_synergy),
            plain,
        ),
        // `card-support-questions.md` Q17：本局成功施放的星灵法术数（巨像的提升进度）
        C::Colossus => card_counter(
            x,
            s.n_opt(c.my_colossus, c.opp_colossus),
            s.on(c.my_colossus_synergy, c.opp_colossus_synergy),
            plain,
        ),
        // `card-support-questions.md` Q17：死亡之翼累计减了几费
        C::Deathwing => card_counter(
            x,
            s.n_opt(c.my_deathwing, c.opp_deathwing),
            s.on(c.my_deathwing_synergy, c.opp_deathwing_synergy),
            |v| format!("-{v}"),
        ),
        // `card-support-questions.md` Q17：只在本侧有穆拉丁的奋战时自动显示
        C::FriendlyAttacks => synergy_counter(
            x,
            s.n_opt(c.my_friendly_attacks, c.opp_friendly_attacks),
            s.on(
                c.my_friendly_attacks_synergy,
                c.opp_friendly_attacks_synergy,
            ),
            plain,
        ),
        // `card-support-questions.md` Q17：只在本侧有荒野骑士 / 霜刃豹头领时自动显示
        C::BeastsSummoned => synergy_counter(
            x,
            s.n_opt(c.my_beasts_summoned, c.opp_beasts_summoned),
            s.on(c.my_beasts_summoned_synergy, c.opp_beasts_summoned_synergy),
            plain,
        ),
        // `card-support-questions.md` Q17：此后召唤的鱼人获得 +n/+n
        C::Golakka => card_counter(
            x,
            s.n_opt(c.my_golakka, c.opp_golakka),
            s.on(c.my_golakka_synergy, c.opp_golakka_synergy),
            |v| format!("+{v}/+{v}"),
        ),
        // `card-support-questions.md` Q17：传送门里的恶魔已累计获得 +n/+n
        C::Kiljaeden => card_counter(
            x,
            s.n_opt(c.my_kiljaeden, c.opp_kiljaeden),
            s.on(c.my_kiljaeden_synergy, c.opp_kiljaeden_synergy),
            |v| format!("+{v}/+{v}"),
        ),
        // `card-support-questions.md` Q17：只在本侧有海上船歌时自动显示
        C::TargetSpells => synergy_counter(
            x,
            s.n_opt(c.my_target_spells, c.opp_target_spells),
            s.on(c.my_target_spells_synergy, c.opp_target_spells_synergy),
            plain,
        ),
        // `card-support-questions.md` Q17：只在本侧有晶角雄鹿时自动显示
        C::Healed => synergy_counter(
            x,
            s.n_opt(c.my_healed, c.opp_healed),
            s.on(c.my_healed_synergy, c.opp_healed_synergy),
            plain,
        ),
        // `card-support-questions.md` Q17：下一个星界自动机获得 +n/+n
        C::Automaton => card_counter(
            x,
            s.n_opt(c.my_automaton, c.opp_automaton),
            s.on(c.my_automaton_synergy, c.opp_automaton_synergy),
            |v| format!("+{v}/+{v}"),
        ),
        // `card-support-questions.md` Q17：青玉展品本局获得 +n/+n
        C::JadeDisplay => card_counter(
            x,
            s.n_opt(c.my_jade_display, c.opp_jade_display),
            s.on(c.my_jade_display_synergy, c.opp_jade_display_synergy),
            |v| format!("+{v}/+{v}"),
        ),
        // `card-support-questions.md` Q17：白银之手新兵本局获得 +攻/+血，两项都为 0 时按没有数
        C::RecruitBuff => {
            let atk = s.n_opt(c.my_recruit_buff_atk, c.opp_recruit_buff_atk);
            let hp = s.n_opt(c.my_recruit_buff_hp, c.opp_recruit_buff_hp);
            shown(
                UiText::raw(format!("+{atk}/+{hp}")),
                card_specific_counter_auto(
                    x.bg,
                    atk.max(hp),
                    s.on(c.my_recruit_buff_synergy, c.opp_recruit_buff_synergy),
                ),
            )
        }
        // `card-support-questions.md` Q17：星灵随从累计减了几费
        C::Protoss => card_counter(
            x,
            s.n_opt(c.my_protoss, c.opp_protoss),
            s.on(c.my_protoss_synergy, c.opp_protoss_synergy),
            |v| format!("-{v}"),
        ),
        // `card-support-questions.md` Q17：阿沙隆记下的进化，只列卡名；没有进化时写 0（同亲缘的写法），
        // 只在真有进化时自动显示——「总是」模式下也要有一枚
        C::Ashalon => {
            let names = s
                .pick(c.my_ashalon.as_deref(), c.opp_ashalon.as_deref())
                .unwrap_or_default();
            let text = if names.is_empty() {
                UiText::raw("0")
            } else {
                UiText::raw(names.join(" · "))
            };
            shown(text, !x.bg && !names.is_empty())
        }
        // `card-support-questions.md` Q17：魔网的减费、效果加成、额外触发合一枚
        C::Leyline => {
            let cost = s.n_opt(c.my_leyline_cost, c.opp_leyline_cost);
            let effect = s.n_opt(c.my_leyline_effect, c.opp_leyline_effect);
            let trigger = s.n_opt(c.my_leyline_trigger, c.opp_leyline_trigger);
            shown(
                UiText::raw(leyline_text(cost, effect, trigger)),
                card_specific_counter_auto(
                    x.bg,
                    cost.max(effect).max(trigger),
                    s.on(c.my_leyline_synergy, c.opp_leyline_synergy),
                ),
            )
        }
        // `card-support-questions.md` Q17：小行星伤害写“2+n”，有加成才自动显示
        C::Asteroid => {
            let extra = s.n_opt(c.my_asteroid, c.opp_asteroid);
            shown(UiText::raw(format!("2+{extra}")), !x.bg && extra > 0)
        }
        // R12：亚基巨怪——本回合打出的连击牌数（每张减 (2)），只在本侧有亚基巨怪时自动显示
        //（值缺省 = 这一回合没看全或有说不准的牌，整格不出，连 Always 也不出）
        C::ComboThisTurn => turn_window_counter(
            x,
            s.pick(c.my_combo_this_turn, c.opp_combo_this_turn)?,
            s.on(c.my_combo_this_turn_synergy, c.opp_combo_this_turn_synergy),
        ),
        // R12：狡诈的郊狼——本回合敌方英雄受到伤害的次数（每次减 (1)），只在本侧有狡诈的郊狼时自动显示
        C::EnemyHeroHitsThisTurn => turn_window_counter(
            x,
            s.pick(
                c.my_enemy_hero_hits_this_turn,
                c.opp_enemy_hero_hits_this_turn,
            )?,
            s.on(
                c.my_enemy_hero_hits_this_turn_synergy,
                c.opp_enemy_hero_hits_this_turn_synergy,
            ),
        ),
        // 本局弃牌数是通用对局量，只在本侧有地狱公爵 / 鲜血女王时自动显示（Firestone `cards` 门控）
        C::Discarded => synergy_counter(
            x,
            s.n_opt(c.my_discarded, c.opp_discarded),
            s.on(c.my_discarded_synergy, c.opp_discarded_synergy),
            plain,
        ),
        // 本局邪能法术施放数同上，只在本侧有贪婪的邪能钓鱼者时自动显示
        C::FelSpells => synergy_counter(
            x,
            s.n_opt(c.my_fel_spells, c.opp_fel_spells),
            s.on(c.my_fel_spells_synergy, c.opp_fel_spells_synergy),
            plain,
        ),
        // 雷弗拉尔本局打出次数；打出过（值 > 0）或牌在本侧即自动显示（Firestone 对手侧 0 不显示）
        C::Renferal => card_counter(
            x,
            s.n_opt(c.my_renferal, c.opp_renferal),
            s.on(c.my_renferal_synergy, c.opp_renferal_synergy),
            plain,
        ),
        // `card-support-questions.md` Q17：每张召唤动物伙伴的牌会召唤几个 =
        // 1 + 本局塔雅·陆行的战吼次数（同伊森德雷：VM 存次数，徽章写 n + 1）
        C::AnimalCompanion => card_counter(
            x,
            s.n_opt(c.my_animal_companion, c.opp_animal_companion),
            s.on(
                c.my_animal_companion_synergy,
                c.opp_animal_companion_synergy,
            ),
            |v| v.saturating_add(1).to_string(),
        ),
        // 以恰好 2 费打出的牌数（HDT `CardsPlayedFor2ManaCounter`）：我方只在本侧有青玉守卫 / 玉莲帮捣蛋鬼时
        // 自动显示；对手侧亮出过协同牌、或值已超过 2 时自动显示
        C::TwoMana => {
            let n = s.n_opt(c.my_two_mana, c.opp_two_mana);
            shown(
                int(n),
                two_mana_auto(
                    s.opp,
                    n,
                    s.on(c.my_two_mana_synergy, c.opp_two_mana_synergy),
                    x.bg,
                ),
            )
        }
    }
}

/// 2 费打出的自动显示（HDT `CardsPlayedFor2ManaCounter.ShouldShow`）：我方只看协同牌（本侧牌表 / 手牌 / 已打出有
/// 青玉守卫或玉莲帮捣蛋鬼）；对手侧除协同牌外，值已超过 2 也显示（HDT 的「Counter > 2」）。战棋不出。
fn two_mana_auto(opp_side: bool, n: i64, synergy: bool, bg: bool) -> bool {
    !bg && (synergy || (opp_side && n > 2))
}

/// 按回合清零的窗口量（R12）：Auto 同 [`synergy_counter`]（Firestone `cards` 门控），另加「对局中」——
/// 结算画面上「本回合」已无所指，同 `played_this_turn_visible`。
fn turn_window_counter(x: &Ctx<'_>, n: i64, synergy: bool) -> Option<Spec> {
    shown(int(n), x.in_game && synergy_only_auto(x.bg, synergy))
}

/// 魔网三段（`card-support-questions.md` Q17）：减费“-n”、效果加成“+n”、额外触发“×n”，只写大于 0 的段、用「 · 」连接；
/// 一段也没有时写 0。
fn leyline_text(cost: i64, effect: i64, trigger: i64) -> String {
    let parts: Vec<String> = [(cost, "-"), (effect, "+"), (trigger, "×")]
        .into_iter()
        .filter(|(n, _)| *n > 0)
        .map(|(n, sign)| format!("{sign}{n}"))
        .collect();
    if parts.is_empty() {
        "0".to_owned()
    } else {
        parts.join(" · ")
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

/// 疲劳（`overlayHud.ts` + `counterSemantics` 的疲劳分支）。
fn fatigue(c: &CountersVM, s: Pick, x: &Ctx<'_>) -> Spec {
    let side = s.n(c.my_fatigue, c.opp_fatigue);
    let damage = fatigue_next_damage(side);
    Spec {
        text: int(damage),
        // 任一方疲劳 > 0 或牌库 ≤ 6（fatigueAutoVisible），再按本侧收窄
        auto: fatigue_auto_visible(c.my_fatigue, c.opp_fatigue, x.deck_left)
            && (side > 0 || x.deck_left <= 6),
        // 下次伤害 > 1 或**本侧**牌库 ≤ 3：坏消息（分别读取各侧牌库）
        danger: damage > 1 || x.deck_left <= 3,
    }
}

/// 「本局累计 (本回合)」两项（死亡 / 抽牌）：任一非零即自动显示。
fn turn_total(total: i64, this_turn: i64) -> Option<Spec> {
    turn_total_or_synergy(total, this_turn, false)
}

/// [`turn_total`] 再叠一层协同表（`card-support-20261106` R12 的友方随从阵亡）：有协同卡时 0 也自动显示。
fn turn_total_or_synergy(total: i64, this_turn: i64, synergy: bool) -> Option<Spec> {
    shown(
        UiText::raw(counter_turn_suffix(total, this_turn)),
        total > 0 || this_turn > 0 || synergy,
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

/// 深渊诅咒：缺 `TAG_SCRIPT_DATA_NUM_1` 整侧隐藏（含 Always）；协同门控只能让
/// 「已有标签但当前为 0」的一侧亮出来，不会凭空造一个 0。
fn abyssal_curse(c: &CountersVM, s: Pick, x: &Ctx<'_>) -> Option<Spec> {
    let damage = s.pick(c.my_abyssal_curse, c.opp_abyssal_curse)?;
    shown(
        int(damage),
        abyssal_auto_visible(Some(damage), x.bg)
            || synergy_only_auto(x.bg, s.on(c.my_abyssal_synergy, c.opp_abyssal_synergy)),
    )
}

/// 卡牌专属计数：auto 在有数值或协同时显示。
fn card_counter(x: &Ctx<'_>, n: i64, synergy: bool, value: fn(i64) -> String) -> Option<Spec> {
    shown(
        UiText::raw(value(n)),
        card_specific_counter_auto(x.bg, n, synergy),
    )
}

/// 仅有协同卡时自动显示，使用 Firestone cards 白名单门控。
///
/// 亡语召唤数、随从法力、英雄技能次数、龙、法术学派这五枚通用对局量也按此门控（用户 2026-11-08 09:15 裁定
/// （线程 C 转达））：数值照算，自动档只在「这一方有相关卡」时亮——我方看牌表 / 手牌 / 已打出，对手只看已公开的牌
/// （已打出、日志里亮出身份的手牌；导入的对手牌表不算公开，见 `tracker/counters.rs` 的 `opp_revealed_cards`）；
/// 「总是 / 从不」不受影响；友方随从阵亡 `died` 维持「有值或有相关卡」。
fn synergy_counter(x: &Ctx<'_>, n: i64, synergy: bool, value: fn(i64) -> String) -> Option<Spec> {
    shown(UiText::raw(value(n)), synergy_only_auto(x.bg, synergy))
}

/// 默认数值文本使用整数字符串。
fn plain(n: i64) -> String {
    n.to_string()
}

/// 整数原样（JS `String(n)`）。
fn int(n: i64) -> UiText {
    UiText::raw(n.to_string())
}

/// 悬浮层的枚举翻译 `ui.tEnum(prefix, raw)`：字典里没有
/// `<prefix>.<raw>` 时原样写 raw。缺 raw 的项不写：列表只列确定的项，计数照常。
fn enum_text(prefix: &str, raw: &str) -> Option<UiText> {
    (!raw.is_empty()).then(|| UiText::key(format!("{prefix}.{raw}")).or_missing(UiText::raw(raw)))
}

/// 万灵节的一项：一种类型，或一张多类型随从还能算作的几种类型（`DRAGON/MECHANICAL`，以“/”连接）。
fn tribe_text(raw: &str) -> Option<UiText> {
    if !raw.contains('/') {
        return enum_text("race", raw);
    }
    let parts: Vec<UiText> = raw
        .split('/')
        .filter_map(|t| enum_text("race", t))
        .collect();
    (!parts.is_empty()).then(|| UiText::join(parts, "/"))
}

/// 以空格连接；没有项是空串。
fn spaced(parts: Vec<UiText>) -> UiText {
    if parts.is_empty() {
        return UiText::raw("");
    }
    UiText::join(parts, " ")
}

/// 法术学派：`学派×次数` 以空格连接；一个都没有写 `0`。
fn schools_text(list: &[SpellSchoolCountVM]) -> UiText {
    if list.is_empty() {
        return UiText::raw("0");
    }
    spaced(
        list.iter()
            .filter_map(|k| {
                let school = enum_text("school", &k.school)?;
                Some(UiText::join(
                    vec![school, UiText::raw(format!("×{}", k.count))],
                    "",
                ))
            })
            .collect(),
    )
}

/// 延系：上一回合的种族在前、学派在后，以空格连接；一个都没有写 `0`。
fn kindred_text(races: Option<&[String]>, schools: Option<&[String]>) -> UiText {
    let races = races.unwrap_or_default();
    let schools = schools.unwrap_or_default();
    if races.is_empty() && schools.is_empty() {
        return UiText::raw("0");
    }
    spaced(
        races
            .iter()
            .filter_map(|r| enum_text("race", r))
            .chain(schools.iter().filter_map(|k| enum_text("school", k)))
            .collect(),
    )
}

/// 一枚徽章。
fn badge(id: SpecialCounterId, side: CounterSide, spec: Spec, visible: bool) -> CounterBadgeVM {
    let label = UiText::key(format!("counter.{}", id.as_str()));
    // 悬停详情 = `counterBadgeTitle(label, value, tOr('counterTip.<id>', ''))`：`标签 · 数值\n解释`。每个 id 两份
    // 缺少解释字典键时，解释段为空串；与前段连接后仍保留结尾换行。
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
        tip,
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

/// `playedThisTurnVisible`：结算 / 非对局不显示「本回合出牌」。
fn played_this_turn_visible(in_game: bool, played: i64) -> bool {
    in_game && played > 0
}

/// 徽章判定与文案回归：默认上限、三态、侧可用性与登记完整性。
/// 文案通过本模块 render 按 UiText 规则渲染；不将这些纯函数用例称为 DOM 验收。
#[cfg(test)]
#[path = "badges_tests.rs"]
mod tests;
