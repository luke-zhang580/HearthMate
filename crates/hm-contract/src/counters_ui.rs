//! 设置页「计数器」组的纯规则（M-08 ①，WASM 重写批 3；台账 `ir2/raw/C.md` §1.1 M-08 行）：
//! 57 个专用计数器 × 我方 / 对手的三态表、待确认写入层（IR-E-22）、按 tone 分的五个小节与「已改动」计数。
//!
//! 原在渲染层 `src/renderer/src/settingsCounters.ts`（表的构建、待确认层、小节标题）与 `src/shared/counters.ts`
//! （tone 分类表、对手侧可得表、`counterVisSelectValue`）、`src/shared/uiMode.ts`（`uiModeCounterModes`）。
//!
//! # 为什么是纯函数而不是宿主 VM
//!
//! 表上每一格的「当前值」= **落盘值 ⊕ 渲染层待确认层**（用户刚改、`set-setting` 还没回流的那几格，TS
//! `pendingCounterModes`）。待确认层只存在于窗口里，宿主看不见；小节标题「已改动 n 项」要跟着本地待确认层先变、
//! 不等 IPC 往返（TS `syncToneFolds` 在 change 里就调）。所以表的派生放在这里：`hm-ui` 持有
//! [`PendingCounterModes`]，每帧调 [`counter_table`]；宿主 `set-ui-mode` 拼专家补丁时读的是同一份
//! [`ui_mode_counter_modes`] / [`counter_side_available`]（`hm_domain::onboarding` 直接调，
//! 口径与 w2-host-status 的计数器补丁是同一份代码），待确认层随请求的 `pendingCounterModes` 带过去
//! （[`PendingCounterModes::overrides`]）。
//!
//! 与本 crate 其余模块同约束：不做 IO、不读时钟；只依赖本 crate 的契约类型。
//!
//! # TS → Rust
//!
//! | TS | Rust |
//! | --- | --- |
//! | `counters.ts` `CounterTone` / `COUNTER_TONES` | [`CounterSection`] / [`COUNTER_SECTIONS`]（改名免得与悬浮层徽章的 tone 撞名；线上字面量同 `data-tone`） |
//! | `counters.ts` `SPECIAL_COUNTER_TONE[id]` | [`counter_section`] |
//! | `counters.ts` `counterSideAvailable` / `SINGLETON_COUNTER_IDS` / `OPP_UNAVAILABLE_COUNTER_IDS` | [`counter_side_available`] |
//! | `counters.ts` `counterVisSelectValue` | [`counter_vis_select_value`] |
//! | `uiMode.ts` `uiModeCounterModes` | [`ui_mode_counter_modes`] |
//! | `settingsCounters.ts` `pendingCounterModes`（`Map<"id.side", CounterVis>`） | [`PendingCounterModes`] |
//! | `settingsCounters.ts` `counterModeValue` | [`PendingCounterModes::value`] |
//! | `visSelect` change 里「以 state ⊕ 待确认层为底重建全表」 | [`PendingCounterModes::merged`] |
//! | `syncCounterModesUi` 里「state 已追平待确认值 → 撤掉该格」 | [`PendingCounterModes::reconcile`] |
//! | 提交失败时 `pendingCounterModes.delete(key)` | [`PendingCounterModes::clear`] |
//! | `toneCounts` / `syncToneFolds` / `sideChanged` | [`counter_table`]（[`CounterTableVM`]） |
//! | `TONE_LABEL_KEYS` / `VIS_LABEL_KEYS` / `sideLabel` / `` `counter.${id}` `` | [`CounterSection::label_key`] / [`vis_label_key`] / [`side_label_key`] / [`counter_label_key`] |
//! | `applyCounterSearch` 的逐行命中 | [`counter_row_matches`] |

use crate::ipc::{CounterModeOverride, CounterSide};
use crate::types::{
    CounterModes, CounterSideModes, CounterVis, SpecialCounterId, UiMode, UiText,
    SPECIAL_COUNTER_IDS,
};

/* ───────────────────────────── 五个小节（tone） ───────────────────────────── */

/// 设置页「计数器」组的五个小节（规范 §5.7：回合 / 对局 / 资源 / 部落 / 卡牌，IR-E-04 / D2-30 #3）。
///
/// TS 叫 `CounterTone`；悬浮层徽章（O-03）另有自己的 tone（把「对局」叫 `game`），这里改叫 section 免得两份类型撞名。
/// [`CounterSection::as_str`] 即 `index.html` 的 `data-tone` 值。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CounterSection {
    Turn,
    Match,
    Resource,
    Tribe,
    Card,
}

/// 五个小节的页面顺序（= 悬浮层徽章优先级 turn > game > resource > tribe > card，§6.6）。
pub const COUNTER_SECTIONS: [CounterSection; 5] = [
    CounterSection::Turn,
    CounterSection::Match,
    CounterSection::Resource,
    CounterSection::Tribe,
    CounterSection::Card,
];

impl CounterSection {
    /// `data-tone` 字面量（`turn` / `match` / `resource` / `tribe` / `card`）。
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            CounterSection::Turn => "turn",
            CounterSection::Match => "match",
            CounterSection::Resource => "resource",
            CounterSection::Tribe => "tribe",
            CounterSection::Card => "card",
        }
    }

    /// 小节名的文案键（TS `TONE_LABEL_KEYS`）。
    #[must_use]
    pub fn label_key(self) -> &'static str {
        match self {
            CounterSection::Turn => "settings.counterTone.turn",
            CounterSection::Match => "settings.counterTone.match",
            CounterSection::Resource => "settings.counterTone.resource",
            CounterSection::Tribe => "settings.counterTone.tribe",
            CounterSection::Card => "settings.counterTone.card",
        }
    }
}

/// 每个计数器归哪一节（TS `SPECIAL_COUNTER_TONE`，取值与悬浮层 `COUNTER_SPECS` 的 tone 逐项一致，`game` ≡ `match`）。
#[must_use]
pub fn counter_section(id: SpecialCounterId) -> CounterSection {
    use CounterSection as S;
    use SpecialCounterId as C;
    match id {
        // R12：亚基巨怪 / 狡诈的郊狼的两个窗口量按回合清零，归回合节
        C::Played | C::Atk | C::Spells | C::ComboThisTurn | C::EnemyHeroHitsThisTurn => S::Turn,
        C::Died
        | C::Drawn
        | C::Schools
        | C::HeroPower
        | C::ClassPlayed
        | C::Secrets
        | C::SecretsTriggered
        | C::Holy
        | C::SpellsPlayed
        | C::Combo
        | C::OtherClass
        | C::Shuffled
        | C::Discovers
        | C::HeroAttacks
        | C::LocationsUsed
        | C::DamageOnTurn
        | C::NotInDeck
        | C::DiedAll
        | C::BigSpells
        | C::FriendlyAttacks
        | C::TargetSpells
        | C::Healed
        | C::Discarded
        | C::FelSpells => S::Match,
        C::Fatigue
        | C::Corpses
        | C::CorpsesSpent
        | C::MaxResources
        | C::Overload
        | C::OverloadGame
        | C::SpellMana => S::Resource,
        C::Dragons
        | C::Elementals
        | C::Menagerie
        | C::ElementalStreak
        | C::DragonsSummoned
        | C::PiratesSummoned
        | C::Treants
        | C::TreantsDead
        | C::EarthenGolem
        | C::DragonsInHand
        | C::Kindred
        | C::BeastsSummoned => S::Tribe,
        C::Excavate
        | C::Cthun
        | C::Jade
        | C::Galakrond
        | C::CthunShattered
        | C::Pogo
        | C::WatchPost
        | C::Libram
        | C::Relic
        | C::AbyssalCurse
        | C::Imbue
        | C::Starship
        | C::StarshipPieces
        | C::VolatileSkeleton
        | C::ElwynnBoar
        | C::ChaoticTendril
        | C::Ceaseless
        | C::LibramReduction
        | C::Herald
        | C::Rafaam
        | C::CthunAbilities
        | C::DeathrattleSummons
        | C::MinionMana
        | C::BloodRunes
        | C::VoidSoul
        | C::Archmage
        | C::Ysondre
        | C::Colossus
        | C::Deathwing
        | C::Golakka
        | C::Kiljaeden
        | C::Automaton
        | C::JadeDisplay
        | C::RecruitBuff
        | C::Protoss
        | C::Ashalon
        | C::Leyline
        | C::Asteroid
        | C::Renferal
        | C::AnimalCompanion => S::Card,
    }
}

/* ───────────────────────────── 单格口径 ───────────────────────────── */

/// 计数器在该侧是否可设置 / 可渲染（TS `counterSideAvailable`）：我方恒可；对手侧排除单例计数器
/// （`SINGLETON_COUNTER_IDS` = 无界空宇，双方合计一份）与对手日志不可得的（`OPP_UNAVAILABLE_COUNTER_IDS` =
/// 发现次数 / 手牌龙数）。`drawn` 的对手抽牌**张数**可得（C-22：设置页此前多禁了这一项）。
#[must_use]
pub fn counter_side_available(id: SpecialCounterId, side: CounterSide) -> bool {
    side == CounterSide::Mine
        || !matches!(
            id,
            SpecialCounterId::Ceaseless
                | SpecialCounterId::Discovers
                | SpecialCounterId::DragonsInHand
        )
}

/// 下拉回读（TS `counterVisSelectValue`）：只认 `always` / `never`，其余一律当 `auto`。
#[must_use]
pub fn counter_vis_select_value(value: &str) -> CounterVis {
    match value {
        "always" => CounterVis::Always,
        "never" => CounterVis::Never,
        _ => CounterVis::Auto,
    }
}

/// 模式 → `counterModes` 全表（TS `uiMode.ts` 的 `uiModeCounterModes`）：普通一律 `auto`；专家把 `auto`
/// 抬成 `always`、手调的 `never` 保留（IR2-G-03）；对手侧不可得的恒 `auto`。`read` 给出「当前值」
/// （宿主 `set-ui-mode`：落盘 ⊕ 请求带来的待确认层；渲染层：[`PendingCounterModes::value`]）。
#[must_use]
pub fn ui_mode_counter_modes(
    mode: UiMode,
    read: impl Fn(SpecialCounterId, CounterSide) -> CounterVis,
) -> CounterModes {
    let pick = |id: SpecialCounterId, side: CounterSide| {
        if !counter_side_available(id, side) || mode == UiMode::Normal {
            return CounterVis::Auto;
        }
        match read(id, side) {
            CounterVis::Auto => CounterVis::Always,
            other => other,
        }
    };
    SPECIAL_COUNTER_IDS
        .iter()
        .map(|&id| {
            (
                id,
                CounterSideModes {
                    mine: pick(id, CounterSide::Mine),
                    opp: pick(id, CounterSide::Opp),
                },
            )
        })
        .collect()
}

/// 三态下拉的选项（页面顺序）。
pub const COUNTER_VIS_OPTIONS: [CounterVis; 3] =
    [CounterVis::Auto, CounterVis::Always, CounterVis::Never];

/// 选项文案键（TS `VIS_LABEL_KEYS`）。
#[must_use]
pub fn vis_label_key(vis: CounterVis) -> &'static str {
    match vis {
        CounterVis::Auto => "settings.counter.auto",
        CounterVis::Always => "settings.counter.always",
        CounterVis::Never => "settings.counter.never",
    }
}

/// 表头 / 可访问名里的「我方 / 对手」文案键（TS `sideLabel`）。
#[must_use]
pub fn side_label_key(side: CounterSide) -> &'static str {
    match side {
        CounterSide::Mine => "settings.counter.mine",
        CounterSide::Opp => "settings.counter.opp",
    }
}

/// 计数器名的文案键（`counter.<id>`，i18n 审计的动态族 `counter.`）。下拉的可访问名是
/// `t(counter_label_key) + " " + t(side_label_key)`（TS `visSelect` 的 aria-label）。
#[must_use]
pub fn counter_label_key(id: SpecialCounterId) -> String {
    format!("counter.{}", id.as_str())
}

/// 计数器搜索的逐行命中（TS `applyCounterSearch`）：查询去首尾空白、转小写；空查询全中；否则计数器名
/// （已按界面语言取好的 `t(counter.<id>)`）或 id 的小写形式包含查询即中。小节「有命中就展开、无命中整节收起」
/// 由渲染层按行结论汇总。
#[must_use]
pub fn counter_row_matches(id: SpecialCounterId, name: &str, query: &str) -> bool {
    let q = query.trim().to_lowercase();
    q.is_empty() || name.to_lowercase().contains(&q) || id.as_str().to_lowercase().contains(&q)
}

/* ───────────────────────────── 待确认写入层（IR-E-22 / R-16） ───────────────────────────── */

/// 单格改动的本地待确认层（TS `settingsCounters.pendingCounterModes`，R-16）。
///
/// 宿主 `counterModes` 是全键表，每次提交都要重建整张表；连续改两格时，第二次若以尚未回流的落盘值为底，会把
/// 第一格改回旧值。所以表上的「当前值」一律 = 待确认层优先、落盘值其次（[`Self::value`]），提交的整表也按它
/// 拼（[`Self::merged`]）。待确认值在落盘追平（[`Self::reconcile`]）或提交失败（[`Self::clear`]）时撤掉。
///
/// 每格（id × 侧）至多一条；再改同一格原位覆盖（TS `Map.set` 同键不改插入位置）。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PendingCounterModes {
    cells: Vec<CounterModeOverride>,
}

impl PendingCounterModes {
    /// 记下一格改动（下拉 change）。
    pub fn set(&mut self, id: SpecialCounterId, side: CounterSide, vis: CounterVis) {
        match self.cells.iter_mut().find(|c| c.id == id && c.side == side) {
            Some(cell) => cell.vis = vis,
            None => self.cells.push(CounterModeOverride { id, side, vis }),
        }
    }

    /// 撤掉一格（提交失败：回到落盘值，渲染层随后 toast `settings.saveFailed`）。
    pub fn clear(&mut self, id: SpecialCounterId, side: CounterSide) {
        self.cells.retain(|c| !(c.id == id && c.side == side));
    }

    /// 某一格的待确认值。
    #[must_use]
    pub fn get(&self, id: SpecialCounterId, side: CounterSide) -> Option<CounterVis> {
        self.cells
            .iter()
            .find(|c| c.id == id && c.side == side)
            .map(|c| c.vis)
    }

    /// 当前生效值（TS `counterModeValue`）：待确认层优先，否则落盘值，表里没有的格当 `auto`。
    #[must_use]
    pub fn value(
        &self,
        saved: &CounterModes,
        id: SpecialCounterId,
        side: CounterSide,
    ) -> CounterVis {
        self.get(id, side).unwrap_or_else(|| {
            saved
                .get(&id)
                .map_or(CounterVis::Auto, |m| side_of(m, side))
        })
    }

    /// 「落盘 ⊕ 待确认层」的整张表：单格改动提交 `set-setting { counterModes }` 用（TS `visSelect` 的 change）。
    #[must_use]
    pub fn merged(&self, saved: &CounterModes) -> CounterModes {
        SPECIAL_COUNTER_IDS
            .iter()
            .map(|&id| {
                (
                    id,
                    CounterSideModes {
                        mine: self.value(saved, id, CounterSide::Mine),
                        opp: self.value(saved, id, CounterSide::Opp),
                    },
                )
            })
            .collect()
    }

    /// 新帧到达：落盘值已追平待确认值的格撤掉（TS `syncCounterModesUi`）。落盘值与待确认值不同的格留着——
    /// 那是还没回流的改动，或已被别处改写（下一次提交仍以待确认值为准，与 TS 同）。
    pub fn reconcile(&mut self, saved: &CounterModes) {
        self.cells.retain(|c| {
            let stored = saved
                .get(&c.id)
                .map_or(CounterVis::Auto, |m| side_of(m, c.side));
            stored != c.vis
        });
    }

    /// 待确认层的全部格（插入序）：`set-ui-mode` 入参 `pendingCounterModes` 原样带上（`.to_vec()`），宿主以
    /// 「落盘 ⊕ 这一层」为底拼专家补丁（IR-E-22）。
    #[must_use]
    pub fn overrides(&self) -> &[CounterModeOverride] {
        &self.cells
    }
}

fn side_of(modes: &CounterSideModes, side: CounterSide) -> CounterVis {
    match side {
        CounterSide::Mine => modes.mine,
        CounterSide::Opp => modes.opp,
    }
}

/* ───────────────────────────── 整张表的派生 ───────────────────────────── */

/// 一格（一个计数器的一侧）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CounterCellVM {
    pub side: CounterSide,
    /// 下拉显示值（落盘 ⊕ 待确认层）
    pub value: CounterVis,
    /// 该侧可设置；`false` → 下拉 `disabled`（单例 / 对手不可得，只有对手侧会是 `false`）
    pub available: bool,
    /// 用户逐项手调出来的值：可设置、非 `auto`、也不是当前界面模式开关会写的值（普通 = `auto`、专家 = `always`）
    pub changed: bool,
    /// 这一格的值来自待确认层（还没回流）
    pub pending: bool,
}

/// 一行（一个计数器）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CounterRowVM {
    pub id: SpecialCounterId,
    /// `counter.<id>`
    pub label_key: String,
    pub mine: CounterCellVM,
    pub opp: CounterCellVM,
    /// 两侧任一侧 [`CounterCellVM::changed`]（「已改动 n 项」按行计）
    pub changed: bool,
}

/// 一个小节（`details.fold[data-tone]`）。
#[derive(Debug, Clone, PartialEq)]
pub struct CounterSectionVM {
    pub section: CounterSection,
    /// 本节计数器数
    pub total: usize,
    /// 本节已改动的行数
    pub changed: usize,
    /// `<summary>` 文案：有改动 `fmtPlural('settings.counterTone.summaryChanged', n, {tone, total})`，
    /// 否则 `fmt('settings.counterTone.summary', {tone, total})`
    pub summary: UiText,
    /// 首帧的展开态（规范 §5.7「默认只展开含『已改动』项的小节」）= `changed > 0`；首帧之后尊重用户手动开合，
    /// 渲染层不要每帧按它重置（TS `toneFoldsInitialized`）
    pub default_open: bool,
    /// 本节的行，按 `SPECIAL_COUNTER_IDS` 的顺序
    pub rows: Vec<CounterRowVM>,
}

/// 设置页「计数器」组整张表（TS `ensureCounterModesUi` + `syncCounterModesUi` + `syncToneFolds` 的数据面）。
#[derive(Debug, Clone, PartialEq)]
pub struct CounterTableVM {
    /// 恒五节，页面顺序 [`COUNTER_SECTIONS`]
    pub sections: Vec<CounterSectionVM>,
    /// 全组已改动的行数
    pub changed: usize,
    /// `#counter-modes-changed`：`fmtPlural('settings.counterChanged', changed, {rest})`，`rest` 为未改动项数。
    pub note: UiText,
}

/// 整张表（TS `toneCounts` / `syncToneFolds` / `syncCounterModesUi` 的回显值）。
///
/// - 每格显示值 = [`PendingCounterModes::value`]；
/// - 「已改动」基线 = 当前界面模式开关会写的值（`ui_mode_counter_modes(mode, |_, _| auto)`：普通全 `auto`、专家可设置的
///   一侧 `always`）；一格「已改动」= 可设置 && 值非 `auto` && 值 ≠ 基线（TS `sideChanged`）；
/// - 调用前先 [`PendingCounterModes::reconcile`]（TS 在同一轮 `syncCounterModesUi` 里先撤已追平的格）。
#[must_use]
pub fn counter_table(
    saved: &CounterModes,
    mode: UiMode,
    pending: &PendingCounterModes,
) -> CounterTableVM {
    let baseline = ui_mode_counter_modes(mode, |_, _| CounterVis::Auto);
    let cell = |id: SpecialCounterId, side: CounterSide| {
        let value = pending.value(saved, id, side);
        let available = counter_side_available(id, side);
        let base = baseline
            .get(&id)
            .map_or(CounterVis::Auto, |m| side_of(m, side));
        CounterCellVM {
            side,
            value,
            available,
            changed: available && value != CounterVis::Auto && value != base,
            pending: pending.get(id, side).is_some(),
        }
    };
    let mut changed_all = 0usize;
    let sections: Vec<CounterSectionVM> = COUNTER_SECTIONS
        .iter()
        .map(|&section| {
            let rows: Vec<CounterRowVM> = SPECIAL_COUNTER_IDS
                .iter()
                .filter(|&&id| counter_section(id) == section)
                .map(|&id| {
                    let mine = cell(id, CounterSide::Mine);
                    let opp = cell(id, CounterSide::Opp);
                    CounterRowVM {
                        id,
                        label_key: counter_label_key(id),
                        mine,
                        opp,
                        changed: mine.changed || opp.changed,
                    }
                })
                .collect();
            let changed = rows.iter().filter(|r| r.changed).count();
            changed_all += changed;
            let vars = [
                ("tone", UiText::key(section.label_key())),
                ("total", UiText::raw(rows.len().to_string())),
            ];
            let summary = if changed > 0 {
                UiText::plural(
                    "settings.counterTone.summaryChanged",
                    count_i64(changed),
                    vars,
                )
            } else {
                UiText::with_vars("settings.counterTone.summary", vars)
            };
            CounterSectionVM {
                section,
                total: rows.len(),
                changed,
                summary,
                default_open: changed > 0,
                rows,
            }
        })
        .collect();
    let rest = SPECIAL_COUNTER_IDS.len().saturating_sub(changed_all);
    CounterTableVM {
        sections,
        changed: changed_all,
        note: UiText::plural(
            "settings.counterChanged",
            count_i64(changed_all),
            [("rest", UiText::raw(rest.to_string()))],
        ),
    }
}

/// 行数 → `fmtPlural` 的 `n`（≤ 57，不会溢出）。
fn count_i64(n: usize) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::default_counter_modes;

    /// settingsR5Dom `expertCounters()`：专家基线（auto → always）上手调两格 never（回合 spells 我方、部落 dragons 对手）。
    fn expert_counters() -> CounterModes {
        let mut modes = ui_mode_counter_modes(UiMode::Expert, |_, _| CounterVis::Auto);
        if let Some(m) = modes.get_mut(&SpecialCounterId::Spells) {
            m.mine = CounterVis::Never;
        }
        if let Some(m) = modes.get_mut(&SpecialCounterId::Dragons) {
            m.opp = CounterVis::Never;
        }
        modes
    }

    fn section(table: &CounterTableVM, s: CounterSection) -> &CounterSectionVM {
        table
            .sections
            .iter()
            .find(|x| x.section == s)
            .expect("五节齐全")
    }

    /// counters.ts 的分类表：五节顺序、每节非空、57 项恰好各归一节；逐节条数与 TS `SPECIAL_COUNTER_TONE` 一致
    ///（rendererR5Units「IR-E-04」与 settingsR5Dom「57 行按 tone 分进五个小节」的数据面）。
    #[test]
    fn sections_partition_all_counters_in_ts_order() {
        assert_eq!(
            COUNTER_SECTIONS.map(CounterSection::as_str),
            ["turn", "match", "resource", "tribe", "card"]
        );
        let table = counter_table(
            &default_counter_modes(),
            UiMode::Normal,
            &PendingCounterModes::default(),
        );
        assert_eq!(table.sections.len(), 5);
        let mut seen: Vec<SpecialCounterId> = Vec::new();
        for s in &table.sections {
            assert!(!s.rows.is_empty(), "{:?} 小节一个计数器都没有", s.section);
            assert_eq!(s.total, s.rows.len());
            for row in &s.rows {
                assert_eq!(counter_section(row.id), s.section);
                seen.push(row.id);
            }
        }
        assert_eq!(
            seen.len(),
            SPECIAL_COUNTER_IDS.len(),
            "有计数器没分进任何小节"
        );
        let totals: Vec<usize> = table.sections.iter().map(|s| s.total).collect();
        assert_eq!(
            totals,
            // F1-01：克苏恩技能、恩佐斯亡语召唤、亚煞极法力归卡牌节；Q17：全场阵亡、大法术、友方攻击、对角色施法、治疗量归对局节，
            // 野兽进场归部落节，鲜血符文、虚空灵魂、被绑的大法师、伊森德雷、巨像、死亡之翼减费、葛拉卡、基尔加丹、
            // 星界自动机、青玉展品、新兵增益、星灵减费、阿沙隆、魔网、小行星归卡牌节；R12：本回合连击牌、
            // 敌方英雄本回合受击归回合节；第十二轮 L2b：弃牌数、邪能法术数归对局节，雷弗拉尔归卡牌节；
            // Q17 第 5b 批动物伙伴（塔雅计次）归卡牌节。
            vec![5, 24, 7, 12, 40],
            "与 TS SPECIAL_COUNTER_TONE 逐节条数一致"
        );
        // 节内行序 = SPECIAL_COUNTER_IDS 的顺序（TS 逐个 append 进所属小节）
        let turn: Vec<SpecialCounterId> = section(&table, CounterSection::Turn)
            .rows
            .iter()
            .map(|r| r.id)
            .collect();
        assert_eq!(
            turn,
            vec![
                SpecialCounterId::Played,
                SpecialCounterId::Atk,
                SpecialCounterId::Spells,
                SpecialCounterId::ComboThisTurn,
                SpecialCounterId::EnemyHeroHitsThisTurn
            ]
        );
        let fatigue = &section(&table, CounterSection::Resource).rows[0];
        assert_eq!(fatigue.id, SpecialCounterId::Fatigue);
        assert_eq!(fatigue.label_key, "counter.fatigue");
    }

    /// settingsR5Dom「D2-30 #3：默认只展开含『已改动』项的小节，标题与组内总述写出改动数」：专家基线上 spells 我方、
    /// dragons 对手改成 never → 只有回合 / 部落两节展开；标题与总述的文案键 / 变量与 TS 断言同。
    #[test]
    fn changed_sections_open_by_default_with_summaries() {
        let saved = expert_counters();
        let table = counter_table(&saved, UiMode::Expert, &PendingCounterModes::default());
        assert!(section(&table, CounterSection::Turn).default_open);
        assert!(section(&table, CounterSection::Tribe).default_open);
        for s in [
            CounterSection::Match,
            CounterSection::Resource,
            CounterSection::Card,
        ] {
            assert!(
                !section(&table, s).default_open,
                "没改动的 {s:?} 小节默认应收起"
            );
        }
        let turn = section(&table, CounterSection::Turn);
        assert_eq!(turn.changed, 1);
        assert_eq!(
            turn.summary,
            UiText::plural(
                "settings.counterTone.summaryChanged",
                1,
                [
                    ("tone", UiText::key("settings.counterTone.turn")),
                    ("total", UiText::raw("5")),
                ],
            )
        );
        assert_eq!(
            section(&table, CounterSection::Match).summary,
            UiText::with_vars(
                "settings.counterTone.summary",
                [
                    ("tone", UiText::key("settings.counterTone.match")),
                    ("total", UiText::raw("24")),
                ],
            )
        );
        assert_eq!(table.changed, 2);
        assert_eq!(
            table.note,
            UiText::plural("settings.counterChanged", 2, [("rest", UiText::raw("86"))])
        );
    }

    /// 「已改动」的基线跟界面模式走（TS `sideChanged` + `uiModeCounterModes(mode, () => 'auto')`）：专家模式下 always 是模式
    /// 默认、不算改动；普通模式下 always 是手调；auto 两档都不算；对手侧不可得的格永不算改动。
    #[test]
    fn changed_baseline_follows_the_ui_mode() {
        let all_always = ui_mode_counter_modes(UiMode::Expert, |_, _| CounterVis::Auto);
        let expert = counter_table(&all_always, UiMode::Expert, &PendingCounterModes::default());
        assert_eq!(expert.changed, 0, "专家模式下 always 是模式默认");
        let normal = counter_table(&all_always, UiMode::Normal, &PendingCounterModes::default());
        assert_eq!(
            normal.changed,
            SPECIAL_COUNTER_IDS.len(),
            "普通模式下 always 全是手调"
        );
        let auto = counter_table(
            &default_counter_modes(),
            UiMode::Expert,
            &PendingCounterModes::default(),
        );
        assert_eq!(auto.changed, 0, "auto 两档都不算改动");
        // 对手侧不可得：落盘写着 never 也不算改动、下拉禁用
        let mut odd = default_counter_modes();
        if let Some(m) = odd.get_mut(&SpecialCounterId::Ceaseless) {
            m.opp = CounterVis::Never;
        }
        let t = counter_table(&odd, UiMode::Normal, &PendingCounterModes::default());
        let row = section(&t, CounterSection::Card)
            .rows
            .iter()
            .find(|r| r.id == SpecialCounterId::Ceaseless)
            .expect("ceaseless 在卡牌节");
        assert!(!row.opp.available && !row.opp.changed && !row.changed);
        assert_eq!(row.opp.value, CounterVis::Never, "显示值照落盘回显");
        assert!(row.mine.available);
    }

    /// settingsR5Dom「改一格：小节标题跟着变……以 state ⊕ 待确认层为底，别的改动不丢」+「宿主回流：待确认层撤掉」：
    /// 待确认层先于落盘生效（标题立刻变、提交的整表叠上别的格），落盘追平后撤掉，提交失败撤回到落盘值。
    #[test]
    fn pending_layer_overrides_saved_until_reconciled() {
        let saved = expert_counters();
        let mut pending = PendingCounterModes::default();
        pending.set(SpecialCounterId::Died, CounterSide::Mine, CounterVis::Never);
        let table = counter_table(&saved, UiMode::Expert, &pending);
        let matched = section(&table, CounterSection::Match);
        assert_eq!(matched.changed, 1, "标题跟本地待确认层先变，不等回流");
        let died = &matched.rows[0];
        assert_eq!(died.id, SpecialCounterId::Died);
        assert!(died.mine.pending && died.mine.changed);
        assert_eq!(died.mine.value, CounterVis::Never);
        let next = pending.merged(&saved);
        assert_eq!(next[&SpecialCounterId::Died].mine, CounterVis::Never);
        assert_eq!(
            next[&SpecialCounterId::Spells].mine,
            CounterVis::Never,
            "以 state ⊕ 待确认层为底，别的改动不丢"
        );
        assert_eq!(next.len(), SPECIAL_COUNTER_IDS.len(), "整表全键");
        // 宿主回流：落盘追平 → 撤掉
        let mut back = saved.clone();
        if let Some(m) = back.get_mut(&SpecialCounterId::Died) {
            m.mine = CounterVis::Never;
        }
        pending.reconcile(&back);
        assert_eq!(pending.get(SpecialCounterId::Died, CounterSide::Mine), None);
        assert!(pending.overrides().is_empty());
        // 没追平的格留着；提交失败撤回落盘值
        pending.set(
            SpecialCounterId::Fatigue,
            CounterSide::Opp,
            CounterVis::Never,
        );
        pending.reconcile(&back);
        assert_eq!(
            pending.value(&back, SpecialCounterId::Fatigue, CounterSide::Opp),
            CounterVis::Never
        );
        pending.clear(SpecialCounterId::Fatigue, CounterSide::Opp);
        assert_eq!(
            pending.value(&back, SpecialCounterId::Fatigue, CounterSide::Opp),
            CounterVis::Always,
            "提交失败回到落盘值"
        );
    }

    /// 同一格改两次原位覆盖（TS `Map.set`）：`overrides` 只留一条、插入序不变；宿主 `ui_mode_plan` 按最后一条读，两边一致。
    #[test]
    fn pending_layer_keeps_one_cell_per_side_in_insertion_order() {
        let mut pending = PendingCounterModes::default();
        pending.set(
            SpecialCounterId::Fatigue,
            CounterSide::Mine,
            CounterVis::Never,
        );
        pending.set(
            SpecialCounterId::Drawn,
            CounterSide::Opp,
            CounterVis::Always,
        );
        pending.set(
            SpecialCounterId::Fatigue,
            CounterSide::Mine,
            CounterVis::Auto,
        );
        assert_eq!(
            pending.overrides(),
            &[
                CounterModeOverride {
                    id: SpecialCounterId::Fatigue,
                    side: CounterSide::Mine,
                    vis: CounterVis::Auto,
                },
                CounterModeOverride {
                    id: SpecialCounterId::Drawn,
                    side: CounterSide::Opp,
                    vis: CounterVis::Always,
                },
            ]
        );
        // 同一 id 的另一侧是另一格
        pending.set(
            SpecialCounterId::Fatigue,
            CounterSide::Opp,
            CounterVis::Never,
        );
        assert_eq!(pending.overrides().len(), 3);
        // 叠在模式补丁上：专家把待确认层里的 auto 抬成 always、never 保留（IR-E-22 / IR2-G-03）
        let saved = default_counter_modes();
        let modes =
            ui_mode_counter_modes(UiMode::Expert, |id, side| pending.value(&saved, id, side));
        assert_eq!(modes[&SpecialCounterId::Fatigue].mine, CounterVis::Always);
        assert_eq!(modes[&SpecialCounterId::Fatigue].opp, CounterVis::Never);
    }

    /// uiMode.test「uiModeCounterModes：专家把 auto 抬成 always，但保留用户手调的 never」；对手侧不可得的恒 auto（C-22）。
    #[test]
    fn ui_mode_counter_modes_matches_ts() {
        let id = SPECIAL_COUNTER_IDS[0];
        let never = ui_mode_counter_modes(UiMode::Expert, |_, _| CounterVis::Never);
        assert_eq!(never[&id].mine, CounterVis::Never);
        let auto = ui_mode_counter_modes(UiMode::Expert, |_, _| CounterVis::Auto);
        assert_eq!(auto[&id].mine, CounterVis::Always);
        assert_eq!(
            ui_mode_counter_modes(UiMode::Normal, |_, _| CounterVis::Never)[&id].mine,
            CounterVis::Auto
        );
        for sole in [
            SpecialCounterId::Ceaseless,
            SpecialCounterId::Discovers,
            SpecialCounterId::DragonsInHand,
        ] {
            assert!(!counter_side_available(sole, CounterSide::Opp));
            assert_eq!(auto[&sole].opp, CounterVis::Auto, "{sole:?} 对手侧不可得");
        }
        assert!(counter_side_available(
            SpecialCounterId::Drawn,
            CounterSide::Opp
        ));
    }

    /// 下拉回读、选项 / 侧别文案键与 TS 表同；搜索命中口径（名称或 id，大小写不敏感，空查询全中）。
    #[test]
    fn labels_select_values_and_search() {
        assert_eq!(counter_vis_select_value("always"), CounterVis::Always);
        assert_eq!(counter_vis_select_value("never"), CounterVis::Never);
        for odd in ["auto", "", "ALWAYS", "sometimes"] {
            assert_eq!(counter_vis_select_value(odd), CounterVis::Auto, "{odd}");
        }
        assert_eq!(
            COUNTER_VIS_OPTIONS.map(vis_label_key),
            [
                "settings.counter.auto",
                "settings.counter.always",
                "settings.counter.never"
            ]
        );
        assert_eq!(side_label_key(CounterSide::Mine), "settings.counter.mine");
        assert_eq!(side_label_key(CounterSide::Opp), "settings.counter.opp");
        assert_eq!(
            COUNTER_SECTIONS.map(CounterSection::label_key)[1],
            "settings.counterTone.match"
        );
        let id = SpecialCounterId::DragonsInHand;
        assert!(counter_row_matches(id, "手牌中的龙", ""));
        assert!(counter_row_matches(id, "手牌中的龙", "   "));
        assert!(counter_row_matches(id, "手牌中的龙", " 龙 "));
        assert!(counter_row_matches(id, "Dragons in hand", "IN HAND"));
        assert!(
            counter_row_matches(id, "手牌中的龙", "dragonsin"),
            "按 id 也中"
        );
        assert!(!counter_row_matches(id, "手牌中的龙", "疲劳"));
    }
}
