//! 悬浮层计数徽章（WASM 批 4，O-03；台账 `ir2/raw/C.md` §1.1）：两侧徽章「显不显、写什么字、属于哪一节、
//! 默认收起态露不露、要不要上危险色」的宿主口径，产出 [`hm_contract::badges::CounterBadgeVM`] 列表挂到 `AppState.counterBadges`
//! （`hm-app` 的 `compose_frame`）。
//!
//! # TS 出处（行号以 6fd4357b 为准）
//!
//! | TS | Rust |
//! | --- | --- |
//! | `overlayHud.ts:861-1328` `COUNTER_SPECS`（57 条：数值文案 + Auto 口径） | `counter_spec` 逐条（每臂注 TS 行号） |
//! | `overlayHud.ts:815-859` `num` / `flag` / `cardCounter` / `synergyCounter` | `Pick` / `card_counter` / `synergy_counter` |
//! | `overlayHud.ts:1408-1433` `visibleCounters`（侧可得 → 有值 → 三态，id 序即 DOM 序） | `side_badges` |
//! | `overlayHud.ts:1436` / `1450-1455` `COUNTER_MAX_SHOWN` / `counterShownCount`（默认 6 枚，锁定全显） | `COUNTER_MAX_SHOWN` → [`hm_contract::badges::CounterBadgeVM::visible`] |
//! | `overlayHud.ts:1343-1354` `counterSemantics`（疲劳将致命 → `.bad` ▼） | [`hm_contract::badges::CounterBadgeVM::danger`] |
//! | `overlayHud.ts:1373-1381` `applyCounterTone`（值为 `'0'` → `.zero`） | [`hm_contract::badges::CounterBadgeVM::zero`] |
//! | `overlayHud.ts:1356-1358` + `overlay/counters.ts:165-168` `counterTipText` / `counterBadgeTitle` | [`hm_contract::badges::CounterBadgeVM::tip`] |
//! | `overlayHud.ts:1383-1401` `counterBadge`（标签 `counter.<id>`、`tone-*` 类） | [`hm_contract::badges::CounterBadgeVM::label`] / [`hm_contract::badges::CounterBadgeVM::tone`] |
//! | `overlay/counters.ts` 的 Auto / 文案纯函数（`fatigueAutoVisible` …… `overloadLabel`） | 本模块同名私有函数 |
//! | `overlay/panel.ts:10-12` `playedThisTurnVisible`、`:98-107` `i18nEnumValue`（悬浮层 `tEnum`） | `played_this_turn_visible` / `enum_text` |
//! | `counters.ts` `shouldShowCounter` / `counterSideAvailable` / `SPECIAL_COUNTER_TONE` | [`crate::counters::should_show_counter`] / [`crate::counters::counter_side_available`] / [`crate::counters::counter_tone`] |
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
use crate::types::{
    AppState, CounterModes, CounterVis, CountersVM, SpecialCounterId, SpellSchoolCountVM, UiText,
    SPECIAL_COUNTER_IDS,
};
use hm_contract::ipc::CounterSide;

use super::{
    counter_side_available, counter_tone, default_counter_modes, reads_history,
    sanitize_counter_modes, should_show_counter, HistoryKind,
};

pub use hm_contract::badges::{CounterBadgeTone, CounterBadgeVM};

/// 本局历史的缺口（复审 H-152；由 [`crate::tracker::Tracker::history_gap`] 给）：客户端内重连、离场后重连、
/// 中途接入之后，按事件累计的计数只是下界。`turn` 是缺口之后观测到的第一个回合号（缺口止于该回合，该回合及
/// 更早的可能缺记录；还没观测到回合号为 `None`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HistoryGap {
    pub turn: Option<i64>,
}

impl HistoryGap {
    /// 这类计数在当前回合 `turn` 还信不信（U-7：拿不准就不显示）。`Tag` 不受影响；`Game` 整局不信；`Turn` 要等到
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

/// 追踪器明确说「不知道」数值的（计数器，侧）（复审 H-151；由 [`crate::tracker::Tracker::unknown_counters`] 给）：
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
    /// 该侧有法术的施放结果再也观测不到（[`crate::tracker::Tracker::spell_results_lost`]）：
    /// 依赖施放结果的计数连 Always 也不显示。`AppState` 不携带，由帧装配从 tracker 取。
    pub my_spell_results_lost: bool,
    pub opp_spell_results_lost: bool,
    /// 本局历史的缺口（复审 H-152，[`crate::tracker::Tracker::history_gap`]）：按事件累计的计数
    /// （[`reads_history`] 的 `Game` / `Turn`）两侧连 Always 也不显示，回合窗口类在缺口回合之后重新可信。
    /// `AppState` 不携带，由帧装配从 tracker 取（[`Self::with_history_gap`]）；`None` = 没有缺口。
    pub history_gap: Option<HistoryGap>,
    /// `game.turn`：回合窗口类计数（[`HistoryKind::Turn`]）的缺口门按它判断
    pub turn: i64,
    /// 追踪器明确说「不知道」的（计数器，侧）（复审 H-151，[`crate::tracker::Tracker::unknown_counters`]）：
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

    /// 叠上 tracker 给的本局历史缺口（复审 H-152）。
    #[must_use]
    pub fn with_history_gap(mut self, gap: Option<HistoryGap>) -> Self {
        self.history_gap = gap;
        self
    }

    /// 叠上 tracker 给的「不知道」的计数（复审 H-151）。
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

/// 本帧两侧要画的徽章：我方在前、对手在后，各侧按 [`crate::types::SPECIAL_COUNTER_IDS`] 的顺序（= TS `COUNTER_SPECS`）。
///
/// 每侧逐个计数器（TS `visibleCounters`）：该侧不可得（单例 / 对手日志不可得）跳过 → 该侧施放结果丢失（H-40）
/// 或本局历史有缺口（H-152，`hidden_by_history_gap`）而这项按事件累计的跳过、连 Always 也不显示 → tracker 说
/// 这项「不知道」（H-151，[`BadgeInput::unknown`]）跳过、连 Always 也不显示 → 该侧无数据（深渊诅咒缺标签）跳过、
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
    let results_lost = pick.pick(input.my_spell_results_lost, input.opp_spell_results_lost);
    let mut shown = 0usize;
    for id in SPECIAL_COUNTER_IDS {
        // 对手侧不可得 / 单例：与设置页同表（counterSideAvailable，C-22）
        if !counter_side_available(id, side) {
            continue;
        }
        if results_lost && reads_spell_results(id) {
            continue;
        }
        if hidden_by_history_gap(id, input.history_gap, input.turn) {
            continue;
        }
        // tracker 明确说这项不知道（观测作废，H-151）：连 Always 也隐藏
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
/// （复审 H-40 补了虚空之魂、大法术、巨像、对角色施法）。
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

/// 复审 H-152（写法同 H-40 的 [`reads_spell_results`] 门）：本局历史有缺口时，按事件累计的计数
/// （[`reads_history`] 归 `Game` / `Turn` 的）连 Always 也不显示——缺口期间的事件没看到，数值只是下界；
/// 读标签的不受影响，回合窗口类在缺口回合之后重新可信（[`HistoryGap::trusts`]）。两侧同一道门：缺口是整局的。
fn hidden_by_history_gap(id: SpecialCounterId, gap: Option<HistoryGap>, turn: i64) -> bool {
    gap.is_some_and(|gap| !gap.trusts(reads_history(id), turn))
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
        // TS 无此计数器（激活牌 DMF_109 / MIS_914 / TTN_088，HSJSON 256589）；历史有缺口时上游给 `None`，
        // 整格不出、连 Always 也不显示（复审 B2-3 → H-111，口径同连击）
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
        // F1-01：克苏恩技能已触发种数（4 种全触发后克苏恩，帝国之眼效果三倍）；字段缺省即 0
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
        // 只在真有进化时自动显示——「总是」模式下也要有一枚（IR-G3-02 ②）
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
        //（值缺省 = 这一回合没看全或有说不准的牌，整格不出，连 Always 也不出；复审 G2-L2c-1 / G2-L2c-2）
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
        // 第十二轮 L2b：本局弃牌数是通用对局量，只在本侧有地狱公爵 / 鲜血女王时自动显示（Firestone `cards` 门控）
        C::Discarded => synergy_counter(
            x,
            s.n_opt(c.my_discarded, c.opp_discarded),
            s.on(c.my_discarded_synergy, c.opp_discarded_synergy),
            plain,
        ),
        // 第十二轮 L2b：本局邪能法术施放数同上，只在本侧有贪婪的邪能钓鱼者时自动显示
        C::FelSpells => synergy_counter(
            x,
            s.n_opt(c.my_fel_spells, c.opp_fel_spells),
            s.on(c.my_fel_spells_synergy, c.opp_fel_spells_synergy),
            plain,
        ),
        // 第十二轮 L2b：雷弗拉尔本局打出次数；打出过（值 > 0）或牌在本侧即自动显示（Firestone 对手侧 0 不显示）
        C::Renferal => card_counter(
            x,
            s.n_opt(c.my_renferal, c.opp_renferal),
            s.on(c.my_renferal_synergy, c.opp_renferal_synergy),
            plain,
        ),
        // `card-support-questions.md` Q17 第 5b 批 / 第十二轮第 12 族：每张召唤动物伙伴的牌会召唤几个 =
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
///
/// 亡语召唤数、随从法力、英雄技能次数、龙、法术学派这五枚通用对局量也按此门控（用户 2026-11-08 09:15 裁定
/// （线程 C 转达））：数值照算，自动档只在「这一方有相关卡」时亮——我方看牌表 / 手牌 / 已打出，对手只看已公开的牌
/// （已打出、日志里亮出身份的手牌；导入的对手牌表不算公开，见 `tracker/counters.rs` 的 `opp_revealed_cards`）；
/// 「总是 / 从不」不受影响；友方随从阵亡 `died` 维持「有值或有相关卡」。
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

/// 悬浮层的枚举翻译 `ui.tEnum(prefix, raw)`（`overlay.ts:228` → `i18nEnumValue`）：字典里没有
/// `<prefix>.<raw>` 时原样写 raw。缺 raw 的项不写（U-7）：列表只列确定的项，计数照常。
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

/// 法术学派（`overlayHud.ts:912-916`）：`学派×次数` 以空格连接；一个都没有写 `0`。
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

/// 延系（`overlayHud.ts:1307-1316`）：上一回合的种族在前、学派在后，以空格连接；一个都没有写 `0`。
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

/// 一枚徽章（TS `counterBadge` + `applyCounterTone` + `counterTipText`）。
fn badge(id: SpecialCounterId, side: CounterSide, spec: Spec, visible: bool) -> CounterBadgeVM {
    let label = UiText::key(format!("counter.{}", id.as_str()));
    // 悬停详情 = `counterBadgeTitle(label, value, tOr('counterTip.<id>', ''))`：`标签 · 数值\n解释`。每个 id 两份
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

/// `playedThisTurnVisible`（`overlay/panel.ts:10-12`）：结算 / 非对局不显示「本回合出牌」。
fn played_this_turn_visible(in_game: bool, played: i64) -> bool {
    in_game && played > 0
}

/// TS 用例平移：期望值逐条取自 `src/test/overlayCounters.test.ts`（纯函数）、`overlayHudDom.test.ts`（徽章行为）、
/// `overlayR7Dom.test.ts`「IR2-F-13」（最多 6 枚）、`sharedModules.test.ts`「IR-G3-02」（三态 / 侧可得 / 登记齐全），
/// 用例名写明出处。文案用本模块的 `render` 按 `UiText` 规则渲染（字典给几条中文示意）。
#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{CounterSideModes, DeckVM, GameVM, OppVM};

    use crate::types::SpecialCounterId as C;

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

    /// 一帧的输入夹具（`overlayHudDom.test.ts` 的 `makeState`）：天梯对局中、法师对战士、两侧牌库 30、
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

    /// 复审 H-152：历史有缺口时，按事件累计的计数（整局 / 回合窗口）两侧连 Always 也不出，读标签的照出；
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

    /// 复审 H-152：门与分类表一致——全 Always、有缺口（回合未知）时，我方剩下的恰是 `Tag` 类（按 id 表顺序），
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

    /// 复审 H-151：tracker 说「不知道」的那（计数器，侧）连 Always 也不出，只影响点名的那一侧那一项；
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

    /* ───────────── overlayCounters.test.ts：纯函数 ───────────── */

    /// overlayCounters「playedThisTurnVisible：只在对局中且出过牌时显示」。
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

    /// overlayCounters「menagerie / 卡牌专属 auto 显隐」（英雄技能次数已不再按「用过才显」，见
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

    /// overlayCounters「本回合计数后缀 / 场面攻血 / 法力与武器行」的计数器部分（场面攻血 / 法力 / 武器行
    /// 不是计数徽章，归 O-01 / O-02）。
    #[test]
    fn counter_turn_suffix_only_brackets_this_turn() {
        assert_eq!(counter_turn_suffix(8, 0), "8");
        assert_eq!(counter_turn_suffix(8, 2), "8 (2)");
    }

    /// overlayCounters「2026-09 扩充计数器 Auto 口径与徽章文案」。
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
        assert_eq!(ceaseless_label(0), "100 (0)");
        assert_eq!(ceaseless_label(37), "63 (37)");
        assert_eq!(ceaseless_label(140), "0 (140)");
        assert_eq!(naga_giant_cost(0), 20);
        assert_eq!(naga_giant_cost(7), 13);
        assert_eq!(naga_giant_cost(25), 0);
        assert_eq!(overload_label(2, 0), "2");
        assert_eq!(overload_label(2, 3), "2/3");
    }

    /* ───────────── overlayHudDom.test.ts：徽章行为 ───────────── */

    /// overlayHudDom「计数徽章：疲劳危险色按各自牌库判断」（WP-4b #12）：我方牌库只剩 2 张、对手 30 张，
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

    /// overlayHudDom「深渊诅咒接上协同门控」（WP-4b #16）：有标签但当前为 0，靠协同亮出来；缺标签整侧隐藏，
    /// 协同不得凭空造一个 0。
    #[test]
    fn abyssal_curse_synergy_gate_needs_the_tag() {
        let mut fx = Fx::new();
        fx.counters.my_abyssal_curse = Some(0);
        fx.counters.my_abyssal_synergy = Some(true);
        let b = fx.badges();
        let mine = find(&b, C::AbyssalCurse, MINE).expect("卡组里有深渊诅咒相关卡时该自动显示");
        assert_eq!(render(&mine.text, &[]), "0");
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
            "3"
        );
    }

    /// overlayHudDom「B2-21 新机制（兆示 / 延系 / 拉法姆）按协同出现，字段缺省按 0 / 空读」。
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

    /* ───────────── overlayR7Dom.test.ts「IR2-F-13」：默认最多 6 枚 ───────────── */

    /// 9 枚 always 的我方计数器：默认收起态只露前 6 枚（按计数器表顺序），其余计入「+N」；锁定穿透时全露。
    #[test]
    fn at_most_six_visible_unless_click_through_locked() {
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
        assert!(fx.badges().iter().all(|x| x.visible), "锁定态本就全显");
    }

    /// 两侧各自数 6 枚：我方挤满不占对手的名额。
    #[test]
    fn each_side_counts_its_own_six() {
        let b = Fx::new().all_always().badges();
        let visible_of =
            |side: CounterSide| b.iter().filter(|x| x.side == side && x.visible).count();
        assert_eq!(visible_of(MINE), 6);
        assert_eq!(visible_of(OPP), 6);
        let first_opp = b.iter().position(|x| x.side == OPP).expect("对手侧");
        assert!(
            b[..first_opp].iter().all(|x| x.side == MINE),
            "我方在前、对手在后"
        );
        assert!(b[first_opp..].iter().all(|x| x.side == OPP));
    }

    /* ───────────── sharedModules.test.ts「IR-G3-02」 ───────────── */

    /// IR-G3-02 ②：每个计数器恰好登记一条规格——全 Always、深渊诅咒有标签、连击与奥秘触发有数时，我方 57 枚按 id 表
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
        // R12 的两个回合窗口量：缺省 = 这一回合没看全，连 Always 也不出；看全了写 0
        fx.counters.my_combo_this_turn = Some(0);
        fx.counters.opp_combo_this_turn = Some(0);
        fx.counters.my_enemy_hero_hits_this_turn = Some(0);
        fx.counters.opp_enemy_hero_hits_this_turn = Some(0);
        let b = fx.badges();
        assert_eq!(ids(&b, MINE), SPECIAL_COUNTER_IDS);
        let want_opp: Vec<SpecialCounterId> = SPECIAL_COUNTER_IDS
            .into_iter()
            .filter(|id| !matches!(id, C::Discovers | C::Ceaseless | C::DragonsInHand))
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

    /// IR-G3-02 三态：never 压过 auto=true；always 连 0 也显示（零值降级）；模式表缺这一格按 auto。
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

    /// 模式表缺这一格（TS `counterModes?.[id]?.[side]` 为 undefined）按 auto：与写明 auto 同结果。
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

    /// 计数器模块关着、或本帧没有 counters：两侧都不出（TS `visibleCounters` 开头两个早退）。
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
                "{id:?} 有值没相关卡不自动显示"
            );
            assert!(find(&b, id, OPP).is_none(), "{id:?} 有值没相关卡不自动显示");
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
        assert!(find(&b, C::DeathrattleSummons, OPP).is_none());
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
        // 零值降级只认文案恰为「0」：「0/9」「0/3」不算
        assert_eq!(find(&b, C::Rafaam, MINE).expect("拉法姆").zero, None);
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
        assert_eq!(empty.zero, None);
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
        assert_eq!(mine_text(&b, C::BloodRunes), "4");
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
        assert_eq!(mine_text(&b, C::Colossus), "1");
        fx.counters.my_ysondre_synergy = Some(true);
        fx.counters.my_big_spells_synergy = Some(true);
        let b = fx.badges();
        assert_eq!(mine_text(&b, C::Ysondre), "1");
        assert_eq!(mine_text(&b, C::BigSpells), "4");
    }

    /// `card-support-questions.md` Q17 第 3 批：死亡之翼减费写“-n”，葛拉卡与基尔加丹写“+n/+n”；友方攻击、野兽进场、对角色施法只在本侧有对应卡时
    /// 自动显示。连击在补充事实拿不准（缺省）时不显示（CDB-2）。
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

    /// 第十二轮 L2b：弃牌数与邪能法术数是通用对局量，有数没协同不自动显示、有协同才出（0 也出）；雷弗拉尔打出过就出，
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

    /// 标签 / 悬停详情 / 小节：标签恒 `counter.<id>`，详情 = `标签 · 数值` 换行接 `counterTip.<id>`
    /// （TS `counterBadgeTitle`）；字典缺解释时解释段为空串（不显示键名）。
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
        assert_eq!(s.counter_modes.len(), 89);

        let empty = BadgeSettings::from_settings_json(&serde_json::Value::Null);
        assert!(!empty.show_counters);
        assert!(!empty.click_through_locked);
        assert_eq!(empty.counter_modes, default_counter_modes());
    }
}
