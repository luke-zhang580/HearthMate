//! `archive/electron-ts:src/main/trackerCounters.ts` 的机械翻译：`CountersVM` + 协同判定与记忆化。
//!
//! 规则表相关的部分经 [`super::rules_api::RulesProvider`]；吃卡库闭包的计数
//! （`countPlayedWithMechanic` / `countPlayedSpellSchool` / `countPlayedWithType` /
//! `countPlayedOtherClass` / `countHandWithRace` / `uniqueMinionRaces`）逻辑里没有规则表，
//! 直接实现在这里。

use indexmap::IndexMap;

use crate::cards_db::{matches_minion_race, CardData, CardsDb, MechanicFacts};
use crate::counters::badges::UnreachableCounter;
use crate::counters::counter_side_available;
use crate::types::{CountersVM, SpecialCounterId, SPECIAL_COUNTER_IDS};
use hm_contract::ipc::CounterSide;

use super::model::schools_to_list;
use super::rules_api::CounterTable as T;
use super::session::ConstructedSession;
use super::{Side, Tracker};

/// 回合切换时「本回合 → 上一回合」归档（TS `rollTurnCounters`，C-03）。
///
/// `side` 是刚结束回合的一方；出牌 / 抽牌 / 阵亡的「本回合」数两侧都从交接重新计。
pub fn roll_turn_counters(cs: &mut ConstructedSession, side: Side) {
    match side {
        Side::Me => {
            // 元素连击：刚结束的回合打过元素则连续回合 +1，否则归零
            cs.history.elemental_streak.mine = if cs.elementals_this_turn.mine > 0 {
                cs.history.elemental_streak.mine + 1
            } else {
                0
            };
            cs.spells_last_turn.mine = cs.spells_this_turn.mine;
            cs.elementals_last_turn.mine = cs.elementals_this_turn.mine;
            cs.spells_this_turn.mine = 0;
            cs.elementals_this_turn.mine = 0;
            cs.history.kindred.mine.roll();
        }
        Side::Opp => {
            cs.history.elemental_streak.opp = if cs.elementals_this_turn.opp > 0 {
                cs.history.elemental_streak.opp + 1
            } else {
                0
            };
            cs.spells_last_turn.opp = cs.spells_this_turn.opp;
            cs.elementals_last_turn.opp = cs.elementals_this_turn.opp;
            cs.spells_this_turn.opp = 0;
            cs.elementals_this_turn.opp = 0;
            cs.history.kindred.opp.roll();
        }
    }
    cs.cards_played_this_turn.mine = 0;
    cs.cards_played_this_turn.opp = 0;
    cs.cards_drawn_this_turn.mine = 0;
    cs.cards_drawn_this_turn.opp = 0;
    cs.minions_died_this_turn.mine = 0;
    cs.minions_died_this_turn.opp = 0;
    // R12：亚基巨怪 / 狡诈的郊狼的窗口量也从交接重新计
    cs.combo_this_turn.clear();
    cs.combo_unknown_this_turn.clear();
    cs.hero_hits_this_turn.clear();
}

/// 已打出牌里「成功施放」口径：反制与尚未完成的 PLAY 均不计。
fn cast_count(
    played: &IndexMap<String, i64>,
    countered: &IndexMap<String, i64>,
    unconfirmed: &IndexMap<String, i64>,
    count: impl Fn(&IndexMap<String, i64>) -> i64,
) -> i64 {
    count(played)
        .saturating_sub(count(countered))
        .saturating_sub(count(unconfirmed))
        .max(0)
}

/// 非空才给（B2-21 的新计数器缺省即空，见 `CountersVM` 注释）。
fn non_empty(set: &indexmap::IndexSet<String>) -> Option<Vec<String>> {
    if set.is_empty() {
        return None;
    }
    let mut v: Vec<String> = set.iter().cloned().collect();
    v.sort();
    Some(v)
}

/// 非零才给。
fn non_zero(n: i64) -> Option<i64> {
    (n != 0).then_some(n)
}

/// 本局弃掉的牌数（第十二轮 L2b，Firestone `cardsDiscarded`）：墓地里 `collect_grave` 记成「弃牌」的条目
/// （从手牌进墓地且不是打出）按实体数累加，不去重。
fn count_discarded(grave: &IndexMap<String, super::model::GraveEntry>) -> i64 {
    grave
        .values()
        .filter(|g| g.kind == crate::types::GraveKind::Discarded)
        .fold(0_i64, |sum, g| sum.saturating_add(g.count))
}

/// 某学派本局成功施放的次数（第十二轮 L2b，贪婪的邪能钓鱼者读 `FEL`）：学派计数表由 `settle_spell_casts`
/// 按已封口、未反制的施放累加（B2-15），这里只取一项；键按 HSJSON 的大写写，比较不分大小写以防卡库写法不一。
fn school_casts(schools: &IndexMap<String, i64>, school: &str) -> i64 {
    schools
        .iter()
        .filter(|(key, _)| key.eq_ignore_ascii_case(school))
        .fold(0_i64, |sum, (_, n)| sum.saturating_add(*n))
}

/// TS `cthunPiecesCount`。
#[must_use]
pub fn cthun_pieces_count(eye: i64, body: i64, maw: i64, heart: i64) -> i64 {
    i64::from(eye > 0) + i64::from(body > 0) + i64::from(maw > 0) + i64::from(heart > 0)
}

/// 克苏恩技能已触发种数（F1-01）：`cthun_abilities` 位图里四种的已触发数（0–4）。
#[must_use]
pub fn cthun_abilities_count(mask: i64) -> i64 {
    i64::from((mask & 0b1111).count_ones())
}

/// `CTHUN_ABILITYn_USED` → 该种在位图里的位（F1-01；解析器已把数值写法 4527 / 4760 / 4769 / 4770 统一成名字）。
#[must_use]
pub fn cthun_ability_bit(tag: &str) -> Option<i64> {
    Some(match tag {
        "CTHUN_ABILITY1_USED" => 1,
        "CTHUN_ABILITY2_USED" => 2,
        "CTHUN_ABILITY3_USED" => 4,
        "CTHUN_ABILITY4_USED" => 8,
        _ => return None,
    })
}

/// TS `elementalStreakDisplay`。
#[must_use]
pub fn elemental_streak_display(completed: i64, this_turn: i64) -> i64 {
    completed.max(0) + i64::from(this_turn > 0)
}

/// TS `ceaselessEvents`。
#[must_use]
pub fn ceaseless_events(
    my_played: i64,
    opp_played: i64,
    my_drawn: i64,
    opp_drawn: i64,
    my_died: i64,
    opp_died: i64,
) -> i64 {
    my_played + opp_played + my_drawn + opp_drawn + my_died + opp_died
}

/// TS `sumCounts`。
#[must_use]
pub fn sum_counts(map: &IndexMap<String, i64>) -> i64 {
    map.values().sum()
}

/// TS `countPlayedWithMechanic`（调用点一律传 `Map<string, number>`）。
fn count_played_with_mechanic(
    played: &IndexMap<String, i64>,
    mechanic: &str,
    cards: &dyn CardsDb,
) -> i64 {
    played
        .iter()
        .filter(|(id, _)| {
            cards.get_by_alias(id).is_some_and(|c| {
                c.mechanics
                    .as_ref()
                    .is_some_and(|m| m.iter().any(|x| x.eq_ignore_ascii_case(mechanic)))
            })
        })
        .map(|(_, n)| *n)
        .sum()
}

/// 已打出的连击牌张数；打出过补充事实未知、卡面又没有连击的牌时不出数（CDB-2：它可能另带连击）；
/// 卡库查不到的牌同样「不知道」（复审 H-161：以前跳过它，计数可能偏少却当确定值）。
fn count_played_combo(played: &IndexMap<String, i64>, cards: &dyn CardsDb) -> Option<i64> {
    let mut n: i64 = 0;
    for (id, count) in played {
        let Some(card) = cards.get_by_alias(id) else {
            if *count > 0 {
                return None;
            }
            continue;
        };
        if card
            .mechanics
            .as_ref()
            .is_some_and(|m| m.iter().any(|x| x.eq_ignore_ascii_case("COMBO")))
        {
            n = n.saturating_add(*count);
        } else if *count > 0 && cards.mechanic_facts(&card.id) == MechanicFacts::Unknown {
            return None;
        }
    }
    Some(n)
}

/// TS `countPlayedSpellSchool`。
fn count_played_spell_school(
    played: &IndexMap<String, i64>,
    school: &str,
    cards: &dyn CardsDb,
) -> i64 {
    played
        .iter()
        .filter(|(id, _)| {
            cards.get_by_alias(id).is_some_and(|c| {
                c.card_type
                    .as_deref()
                    .is_some_and(|t| t.eq_ignore_ascii_case("SPELL"))
                    && c.spell_school
                        .as_deref()
                        .is_some_and(|s| s.eq_ignore_ascii_case(school))
            })
        })
        .map(|(_, n)| *n)
        .sum()
}

/// TS `countPlayedWithType`。
fn count_played_with_type(
    played: &IndexMap<String, i64>,
    card_type: &str,
    cards: &dyn CardsDb,
    observed_types: &IndexMap<String, String>,
) -> i64 {
    played
        .iter()
        .filter(|(id, _)| {
            observed_types
                .get(*id)
                .map(String::as_str)
                .or_else(|| cards.get_by_alias(id).and_then(|c| c.card_type.as_deref()))
                .unwrap_or("")
                .eq_ignore_ascii_case(card_type)
        })
        .map(|(_, n)| *n)
        .sum()
}

/// TS `countPlayedOtherClass`。
fn count_played_other_class(
    played: &IndexMap<String, i64>,
    klass: Option<&str>,
    cards: &dyn CardsDb,
) -> i64 {
    let Some(klass) = klass.filter(|k| !k.is_empty()) else {
        return 0;
    };
    let mine = klass.to_uppercase();
    played
        .iter()
        .filter(|(id, _)| {
            let Some(card) = cards.get_by_alias(id) else {
                return false;
            };
            let mut classes: Vec<String> = Vec::new();
            if let Some(c) = &card.card_class {
                classes.push(c.to_uppercase());
            }
            if let Some(cs) = &card.classes {
                classes.extend(cs.iter().map(|c| c.to_uppercase()));
            }
            classes.retain(|c| !c.is_empty() && c != "NEUTRAL");
            !classes.is_empty() && !classes.contains(&mine)
        })
        .map(|(_, n)| *n)
        .sum()
}

/// TS `countHandWithRace`。
fn count_hand_with_race(hand: &IndexMap<i64, String>, race: &str, cards: &dyn CardsDb) -> i64 {
    hand.values()
        .filter(|id| !id.is_empty())
        .filter(|id| cards.get_by_alias(id).is_some_and(|c| c.has_race(race)))
        .count() as i64
}

/// 本局用过的鲜血符文（`card-support-questions.md` Q17，HDT `BloodRunesPlayedCounter`）：按卡库符文消耗累加，
/// 打出即算、被反制的那次也算；没用过时缺省。
fn blood_runes_played(played: &IndexMap<String, i64>, cards: &dyn CardsDb) -> Option<i64> {
    let total = played.iter().fold(0i64, |total, (id, count)| {
        let blood = cards
            .get_by_alias(id)
            .and_then(|card| card.rune_cost)
            .map_or(0, |rune| rune.blood);
        total.saturating_add(blood.saturating_mul(*count))
    });
    non_zero(total)
}

/// 已打出牌里卡面法力值消耗不低于 `min_cost` 的法术张数（`card-support-questions.md` Q17，HDT `ExpensiveSpellsPlayedCounter`）；
/// 卡库查不到的牌不算。
fn count_played_spells_costing_at_least(
    played: &IndexMap<String, i64>,
    min_cost: i64,
    cards: &dyn CardsDb,
    observed_types: &IndexMap<String, String>,
) -> i64 {
    played
        .iter()
        .filter(|(id, _)| {
            cards.get_by_alias(id).is_some_and(|card| {
                card.cost >= min_cost
                    && observed_types
                        .get(*id)
                        .map(String::as_str)
                        .or(card.card_type.as_deref())
                        .is_some_and(|t| t.eq_ignore_ascii_case("SPELL"))
            })
        })
        .map(|(_, n)| *n)
        .sum()
}

/// 计入“不同类型”的 12 种随从类型（HDT `MinionTypesPlayedThisGameCounter.MinionTypes`）。
const MINION_TYPES: [&str; 12] = [
    "BEAST",
    "DEMON",
    "DRAENEI",
    "DRAGON",
    "ELEMENTAL",
    "MECHANICAL",
    "MURLOC",
    "NAGA",
    "PIRATE",
    "QUILBOAR",
    "TOTEM",
    "UNDEAD",
];

/// 本局打出的随从与 12 种类型的最大匹配（`card-support-questions.md` Q19，按 HDT 口径）：每张打出的随从
/// 只算它的一种类型，`ALL` 可当任一种；被反制的那次打出不算。
struct TypeMatching {
    minions: Vec<Vec<usize>>,
    held: [Option<usize>; MINION_TYPES.len()],
    /// 有打出的牌卡库查不到：它是不是随从、什么类型都不知道。
    unknown: bool,
}

impl TypeMatching {
    fn new(
        played: &IndexMap<String, i64>,
        countered: &IndexMap<String, i64>,
        cards: &dyn CardsDb,
    ) -> Self {
        let mut minions: Vec<Vec<usize>> = Vec::new();
        let mut unknown = false;
        for (id, count) in played {
            let times = count.saturating_sub(countered.get(id).copied().unwrap_or(0));
            if times <= 0 {
                continue;
            }
            let Some(card) = cards.get_by_alias(id) else {
                unknown = true;
                continue;
            };
            if card
                .card_type
                .as_deref()
                .is_some_and(|t| !t.eq_ignore_ascii_case("MINION"))
            {
                continue;
            }
            let races: Vec<String> = card
                .races
                .as_deref()
                .unwrap_or(&[])
                .iter()
                .map(|r| r.to_uppercase())
                .collect();
            let types: Vec<usize> = if races.iter().any(|r| r == "ALL") {
                (0..MINION_TYPES.len()).collect()
            } else {
                races
                    .iter()
                    .filter_map(|r| MINION_TYPES.iter().position(|t| t == r))
                    .collect()
            };
            if types.is_empty() {
                continue;
            }
            // 同一张牌打出 12 次以上不会再多出类型
            for _ in 0..times.min(MINION_TYPES.len() as i64) {
                minions.push(types.clone());
            }
        }
        let mut held = [None; MINION_TYPES.len()];
        for minion in 0..minions.len() {
            augment(
                &minions,
                minion,
                &mut [false; MINION_TYPES.len()],
                &mut held,
            );
        }
        Self {
            minions,
            held,
            unknown,
        }
    }

    /// 再打出一张这种类型的随从能让计数增加：没被占，或占着它的随从还能改用别的类型。
    fn is_open(&self, ty: usize) -> bool {
        let Some(holder) = self.held[ty] else {
            return true;
        };
        let mut seen = [false; MINION_TYPES.len()];
        seen[ty] = true;
        augment(&self.minions, holder, &mut seen, &mut self.held.clone())
    }
}

/// 本局打出过的不同随从类型（`card-support-questions.md` Q19）。
///
/// 每一项对应匹配里的一种类型：怎么分配都占着的类型写类型名；还能让出来的写占着它的那张随从的类型集合
/// （`DRAGON/MECHANICAL`，12 种都可以的写 `ALL`）。确定的在前、可让的在后，各自按码点序。
fn unique_minion_races(
    played: &IndexMap<String, i64>,
    countered: &IndexMap<String, i64>,
    cards: &dyn CardsDb,
) -> Vec<String> {
    let matching = TypeMatching::new(played, countered, cards);
    let mut definite = Vec::new();
    let mut flexible = Vec::new();
    for (ty, holder) in matching.held.iter().enumerate() {
        let Some(holder) = *holder else {
            continue;
        };
        if matching.is_open(ty) {
            let types = &matching.minions[holder];
            flexible.push(if types.len() == MINION_TYPES.len() {
                "ALL".to_owned()
            } else {
                types
                    .iter()
                    .map(|t| MINION_TYPES[*t])
                    .collect::<Vec<_>>()
                    .join("/")
            });
        } else {
            definite.push(MINION_TYPES[ty].to_owned());
        }
    }
    definite.sort();
    flexible.sort();
    definite.extend(flexible);
    definite
}

/// 登山地图 `TLC_464` 的“没打出过的类型”：再打出一张就能让 [`unique_minion_races`] 多一项的类型
/// （HDT `MinionTypesPlayedThisGameCounter.GetUnplayedTypes`）。有打出的牌卡库查不到时无从判定。
pub(super) fn open_minion_types(
    played: &IndexMap<String, i64>,
    countered: &IndexMap<String, i64>,
    cards: &dyn CardsDb,
) -> Option<Vec<&'static str>> {
    let matching = TypeMatching::new(played, countered, cards);
    if matching.unknown {
        return None;
    }
    Some(
        (0..MINION_TYPES.len())
            .filter(|ty| matching.is_open(*ty))
            .map(|ty| MINION_TYPES[ty])
            .collect(),
    )
}

/// 匈牙利算法的增广：给 `minion` 找一种没被占的类型，或让占着的随从改用别的类型。
fn augment(
    minions: &[Vec<usize>],
    minion: usize,
    seen: &mut [bool; MINION_TYPES.len()],
    held: &mut [Option<usize>; MINION_TYPES.len()],
) -> bool {
    for &ty in &minions[minion] {
        if std::mem::replace(&mut seen[ty], true) {
            continue;
        }
        if held[ty].is_none_or(|other| augment(minions, other, seen, held)) {
            held[ty] = Some(minion);
            return true;
        }
    }
    false
}

/// 协同判定要看的卡面子集（TS `SynergyCard`）。
#[derive(Debug, Clone, Default)]
struct SynergyCard {
    id: String,
    mechanics: Vec<String>,
    races: Vec<String>,
    card_type: Option<String>,
    spell_school: Option<String>,
}

impl From<&CardData> for SynergyCard {
    fn from(c: &CardData) -> Self {
        Self {
            id: c.id.clone(),
            mechanics: c.mechanics.clone().unwrap_or_default(),
            races: c.races.clone().unwrap_or_default(),
            card_type: c.card_type.clone(),
            spell_school: c.spell_school.clone(),
        }
    }
}

impl SynergyCard {
    fn has_mechanic(&self, m: &str) -> bool {
        self.mechanics.iter().any(|x| x.eq_ignore_ascii_case(m))
    }
    fn has_race(&self, r: &str) -> bool {
        matches_minion_race(&self.races, r)
    }
    fn is_spell_of_school(&self, school: &str) -> bool {
        self.card_type
            .as_deref()
            .is_some_and(|t| t.eq_ignore_ascii_case("SPELL"))
            && self
                .spell_school
                .as_deref()
                .is_some_and(|s| s.eq_ignore_ascii_case(school))
    }
}

/// 本局模式确定得了的卡池（计数器自动档门控用，[`Tracker::unreachable_counters`]）。狂野不裁剪、其余模式确定不了，
/// 都没有对应项——直接不门控。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CounterCardPool {
    /// 构筑 PvP 标准：系列按卡库的标准系列判定（运行期派生，派生失败回落随包常量）
    Standard,
    /// 构筑 PvP 经典：只有 `VANILLA` 系列
    Classic,
    /// 竞技场 / 地下竞技场：系列按卡库的赛季名单判定，名单拿不准时整表按可达
    Arena,
}

/// 每个计数器的相关卡表——与 `apply_synergies` 喂该计数器协同旗的表同一份（动物伙伴的对手侧按塔雅判，塔雅也在它的
/// 表里）；机制 / 种族 / 学派族（`mech` / `race` / `school`）是卡面族、不是相关卡，不列。空表 = 不进模式门控：
/// 与具体卡无关的通用量（疲劳、阵亡、抽牌、出牌、场攻、法力上限、法术、元素、英雄技能、万灵节、
/// 本职业牌、奥秘、神圣）、按本侧职业显示的（残骸两项、过载），以及没有相关卡表的（阿沙隆、小行星——值只有
/// 相关卡用过才非零，本身就是「出现过」）。穷举 [`SpecialCounterId`]：加计数器时必须在这里归类。
fn counter_related_tables(id: SpecialCounterId) -> &'static [T] {
    use SpecialCounterId as C;
    match id {
        C::Fatigue
        | C::Died
        | C::Drawn
        | C::Played
        | C::Atk
        | C::MaxResources
        | C::Spells
        | C::Elementals
        | C::HeroPower
        | C::Menagerie
        | C::ClassPlayed
        | C::Secrets
        | C::Holy
        | C::Corpses
        | C::CorpsesSpent
        | C::Overload
        | C::Ashalon
        | C::Asteroid => &[],
        C::Schools => &[T::SchoolCounterCards],
        C::Dragons => &[T::DragonCounterCards],
        C::TwoMana => &[T::TwoManaCounterCards],
        C::Excavate => &[T::ExcavateCounterCards],
        C::Cthun => &[T::CthunCounterCards],
        C::Jade => &[T::JadeCounterCards],
        C::Galakrond => &[T::GalakrondCounterCards],
        C::CthunShattered => &[T::CthunShatteredCounterCards],
        C::Pogo => &[T::PogoCounterCards],
        C::WatchPost => &[T::WatchPostCounterCards],
        C::Libram => &[T::LibramCounterCards],
        C::Relic => &[T::RelicCounterCards],
        C::AbyssalCurse => &[T::AbyssalCounterCards],
        C::Imbue => &[T::ImbueCounterCards],
        C::Starship | C::StarshipPieces => &[T::StarshipCounterCards],
        C::SpellsPlayed => &[T::SpellsPlayedCounterCards],
        C::Combo => &[T::ComboCounterCards],
        C::OtherClass => &[T::OtherClassCounterCards],
        C::Shuffled => &[T::ShuffledCounterCards],
        C::Discovers => &[T::DiscoverCounterCards],
        C::HeroAttacks => &[T::HeroAttackCounterCards],
        C::ElementalStreak => &[T::ElementalStreakCounterCards],
        C::LocationsUsed => &[T::LocationsUsedCounterCards],
        C::DamageOnTurn => &[T::DamageOnTurnCounterCards],
        C::DragonsSummoned => &[T::DragonsSummonedCounterCards],
        C::PiratesSummoned => &[T::PiratesSummonedCounterCards],
        C::Treants => &[T::TreantCounterCards],
        C::TreantsDead => &[T::TreantDeadCounterCards],
        C::EarthenGolem => &[T::EarthenGolemCounterCards],
        C::VolatileSkeleton => &[T::VolatileSkeletonCounterCards],
        C::ElwynnBoar => &[T::ElwynnBoarIds],
        C::ChaoticTendril => &[T::ChaoticTendrilCounterCards],
        C::Ceaseless => &[T::CeaselessCounterCards],
        C::DragonsInHand => &[T::DragonsInHandCounterCards],
        C::NotInDeck => &[T::NotInDeckCounterCards],
        C::OverloadGame => &[T::OverloadGameCounterCards],
        C::SpellMana => &[T::SpellManaCounterCards],
        C::LibramReduction => &[T::LibramReductionCounterCards],
        C::Herald => &[T::HeraldCounterCards],
        C::Kindred => &[T::KindredCounterCards],
        C::Rafaam => &[T::RafaamCounterCards],
        C::CthunAbilities => &[T::CthunAbilityCounterCards],
        C::DeathrattleSummons => &[T::DeathrattleSummonsCounterCards],
        C::MinionMana => &[T::MinionManaCounterCards],
        C::SecretsTriggered => &[T::SecretsTriggeredCounterCards],
        C::DiedAll => &[T::DiedAllCounterCards],
        C::BloodRunes => &[T::BloodRunesCounterCards],
        C::VoidSoul => &[T::VoidSoulCounterCards],
        C::Archmage => &[T::CapturedArchmageIds],
        C::Ysondre => &[T::YsondreIds],
        C::BigSpells => &[T::BigSpellsCounterCards],
        C::Colossus => &[T::ColossusCounterCards],
        C::Deathwing => &[T::DeathwingCounterCards],
        C::FriendlyAttacks => &[T::FriendlyAttacksCounterCards],
        C::BeastsSummoned => &[T::BeastsSummonedCounterCards],
        C::Golakka => &[T::GolakkaIds],
        C::Kiljaeden => &[T::KiljaedenIds],
        C::TargetSpells => &[T::TargetSpellsCounterCards],
        C::Healed => &[T::AmountHealedCounterCards],
        C::Automaton => &[T::AstralAutomatonCounterCards],
        C::JadeDisplay => &[T::JadeDisplayCounterCards],
        C::RecruitBuff => &[T::RecruitBuffCounterCards],
        C::Protoss => &[T::ProtossCounterCards],
        C::Leyline => &[T::LeylineCounterCards],
        C::ComboThisTurn => &[T::ComboThisTurnCounterCards],
        C::EnemyHeroHitsThisTurn => &[T::EnemyHeroHitsCounterCards],
        C::Discarded => &[T::DiscardedCounterCards],
        C::FelSpells => &[T::FelSpellsCounterCards],
        C::Renferal => &[T::RenferalIds],
        C::AnimalCompanion => &[T::AnimalCompanionCounterCards],
    }
}

impl Tracker {
    /// TS `CountersOps.countersVM`。
    #[must_use]
    pub fn counters_vm(&self) -> Option<CountersVM> {
        let opp_pid = self.resolve_opp_pid(None);
        let mut vm = self.counter_values(opp_pid);
        if !self.cs.game.in_game && counters_all_zero(&vm) {
            return None;
        }
        let (my_ceaseless, opp_ceaseless) = self.apply_synergies(&mut vm);
        // 同上：TS 写的是 `myCeaselessSynergy || oppCeaselessSynergy`，两边都是布尔，
        // 结果恒为布尔（可能是 `false`），不会缺省。
        vm.ceaseless_synergy = Some(my_ceaseless || opp_ceaseless);
        Some(vm)
    }

    /// 该侧有法术的施放结果再也观测不到：依赖施放结果的计数（[`CountersVM`] 只能给下界）不可展示。
    /// 仍在进行中的 PLAY 不算——它的结果随后就会结算。
    #[must_use]
    pub fn spell_results_lost(&self, mine: bool) -> bool {
        let cs = &self.cs;
        let unconfirmed = if mine {
            &cs.history.unconfirmed_spells.mine
        } else {
            &cs.history.unconfirmed_spells.opp
        };
        let in_flight = cs
            .history
            .pending_spell_casts
            .iter()
            .filter(|p| p.mine == mine)
            .count();
        sum_counts(unconfirmed) > i64::try_from(in_flight).unwrap_or(i64::MAX)
    }

    /// 本局历史的缺口（复审 H-152）：客户端内重连、离场后重连、中途接入之后，按事件累计的计数只是下界，
    /// 悬浮层徽章据此不出（[`crate::counters::badges::BadgeInput::with_history_gap`]）；无缺口为 `None`。
    #[must_use]
    pub fn history_gap(&self) -> Option<crate::counters::badges::HistoryGap> {
        self.cs.play_timeline.history_gap()
    }

    /// 「谁是对手」单一判定（TS `isOppController`，C-11）。
    fn is_opp_controller(&self, controller: i64, opp_pid: i64) -> bool {
        if controller == self.cs.my_player_id {
            return false;
        }
        opp_pid <= 0 || controller == opp_pid
    }

    /// 数值 / 列表类计数（TS `counterValues`）。
    fn counter_values(&self, opp_pid: i64) -> CountersVM {
        let cs = &self.cs;
        let me = cs.my_player_id;
        let my_of = |m: &IndexMap<i64, i64>| m.get(&me).copied().unwrap_or(0);
        let opp_of = |m: &IndexMap<i64, i64>| m.get(&opp_pid).copied().unwrap_or(0);
        // R12 的两个回合窗口量：这一回合从头看到现在才给确定值（见下方 `my_combo_this_turn` 的注释）
        let turn_window_known = !self.bg.bg_mode && cs.unobserved_turn.is_none();
        let combo_window_known =
            |player: i64| turn_window_known && !cs.combo_unknown_this_turn.contains(&player);
        let mut my_board_atk = 0;
        let mut opp_board_atk = 0;
        for (eid, m) in &cs.minions_in_play {
            let atk = cs.board.get(eid).and_then(|b| b.atk).unwrap_or(0);
            // ATK 来自日志，极值下求和饱和而不是溢出（B1-09）
            if m.controller == me {
                my_board_atk = i64::saturating_add(my_board_atk, atk);
            } else if self.is_opp_controller(m.controller, opp_pid) {
                opp_board_atk = i64::saturating_add(opp_board_atk, atk);
            }
        }
        let cards = &*self.cards;
        let r = &*self.rules;
        CountersVM {
            my_fatigue: my_of(&cs.fatigue),
            opp_fatigue: opp_of(&cs.fatigue),
            my_minions_died: cs.history.minions_died.mine,
            opp_minions_died: cs.history.minions_died.opp,
            my_minions_died_this_turn: cs.minions_died_this_turn.mine,
            opp_minions_died_this_turn: cs.minions_died_this_turn.opp,
            my_spell_schools: schools_to_list(&cs.history.spell_schools.mine),
            opp_spell_schools: schools_to_list(&cs.history.spell_schools.opp),
            my_cards_drawn: cs.history.cards_drawn.mine,
            opp_cards_drawn: cs.history.cards_drawn.opp,
            my_cards_drawn_this_turn: cs.cards_drawn_this_turn.mine,
            opp_cards_drawn_this_turn: cs.cards_drawn_this_turn.opp,
            my_board_atk,
            opp_board_atk,
            my_cards_played_this_turn: cs.cards_played_this_turn.mine,
            opp_cards_played_this_turn: cs.cards_played_this_turn.opp,
            my_corpses: my_of(&cs.corpses),
            opp_corpses: opp_of(&cs.corpses),
            my_corpses_spent: my_of(&cs.corpses_spent),
            opp_corpses_spent: opp_of(&cs.corpses_spent),
            my_excavate: my_of(&cs.excavate_tier),
            opp_excavate: opp_of(&cs.excavate_tier),
            my_dragons_played: cs.history.dragons_played.mine,
            opp_dragons_played: cs.history.dragons_played.opp,
            my_class_played: cs.history.class_played.mine,
            opp_class_played: cs.history.class_played.opp,
            my_max_resources: my_of(&cs.max_resources),
            opp_max_resources: opp_of(&cs.max_resources),
            my_overload_owed: my_of(&cs.overload_owed),
            opp_overload_owed: opp_of(&cs.overload_owed),
            my_overload_locked: my_of(&cs.overload_locked),
            opp_overload_locked: opp_of(&cs.overload_locked),
            my_spells_this_turn: cs.spells_this_turn.mine,
            opp_spells_this_turn: cs.spells_this_turn.opp,
            my_spells_last_turn: cs.spells_last_turn.mine,
            opp_spells_last_turn: cs.spells_last_turn.opp,
            my_elementals_this_turn: cs.elementals_this_turn.mine,
            opp_elementals_this_turn: cs.elementals_this_turn.opp,
            my_elementals_last_turn: cs.elementals_last_turn.mine,
            opp_elementals_last_turn: cs.elementals_last_turn.opp,
            my_hero_power: my_of(&cs.hero_power_used),
            opp_hero_power: opp_of(&cs.hero_power_used),
            my_tribes: unique_minion_races(
                &cs.played.mine,
                &cs.history.countered_played.mine,
                cards,
            ),
            opp_tribes: unique_minion_races(
                &cs.played.opp,
                &cs.history.countered_played.opp,
                cards,
            ),
            my_cthun_atk: my_of(&cs.cthun_atk_buff),
            my_cthun_hp: my_of(&cs.cthun_hp_buff),
            opp_cthun_atk: opp_of(&cs.cthun_atk_buff),
            opp_cthun_hp: opp_of(&cs.cthun_hp_buff),
            my_jade: my_of(&cs.jade_golem),
            opp_jade: opp_of(&cs.jade_golem),
            my_galakrond: my_of(&cs.invoke_count),
            opp_galakrond: opp_of(&cs.invoke_count),
            my_cthun_pieces: cthun_pieces_count(
                my_of(&cs.cthun_eye),
                my_of(&cs.cthun_body),
                my_of(&cs.cthun_maw),
                my_of(&cs.cthun_heart),
            ),
            opp_cthun_pieces: cthun_pieces_count(
                opp_of(&cs.cthun_eye),
                opp_of(&cs.cthun_body),
                opp_of(&cs.cthun_maw),
                opp_of(&cs.cthun_heart),
            ),
            my_pogo: r.count_played_against(&cs.played.mine, T::PogoCounterCards),
            opp_pogo: r.count_played_against(&cs.played.opp, T::PogoCounterCards),
            my_watch_post: cs.history.watch_posts_summoned.mine,
            opp_watch_post: cs.history.watch_posts_summoned.opp,
            my_libram: r.count_played_against(&cs.played.mine, T::LibramCards),
            opp_libram: r.count_played_against(&cs.played.opp, T::LibramCards),
            my_relic: r.count_played_against(&cs.played.mine, T::RelicCards),
            opp_relic: r.count_played_against(&cs.played.opp, T::RelicCards),
            my_abyssal_curse: self.abyssal_curse_given(true),
            opp_abyssal_curse: self.abyssal_curse_given(false),
            my_imbue: my_of(&cs.imbue),
            opp_imbue: opp_of(&cs.imbue),
            my_starship: my_of(&cs.starship_discount),
            opp_starship: opp_of(&cs.starship_discount),
            my_secrets: cast_count(
                &cs.played.mine,
                &cs.history.countered_played.mine,
                &cs.history.unconfirmed_spells.mine,
                |m| count_played_with_mechanic(m, "SECRET", cards),
            ),
            opp_secrets: cast_count(
                &cs.played.opp,
                &cs.history.countered_played.opp,
                &cs.history.unconfirmed_spells.opp,
                |m| count_played_with_mechanic(m, "SECRET", cards),
            ),
            // 奥秘触发次数：重连 / 中途接入的缺口期间触发的奥秘没有记录，整局次数无从得知，两侧都不出
            // （复审 B2-3 → H-111，口径同 H-39 的对角色施法计数与 `pools.rs` 的 `SecretsTriggered` 池）；
            // 无缺口时没触发就是 0。战棋不记奥秘触发，照旧缺省（战棋金标不随这项变动）
            my_secrets_triggered: (!self.bg.bg_mode && !cs.play_timeline.has_gap())
                .then(|| cs.history.secret_triggers.get(&me).map_or(0, sum_counts)),
            opp_secrets_triggered: (!self.bg.bg_mode && !cs.play_timeline.has_gap()).then(|| {
                cs.history
                    .secret_triggers
                    .get(&opp_pid)
                    .map_or(0, sum_counts)
            }),
            my_holy: cast_count(
                &cs.played.mine,
                &cs.history.countered_played.mine,
                &cs.history.unconfirmed_spells.mine,
                |m| count_played_spell_school(m, "HOLY", cards),
            ),
            opp_holy: cast_count(
                &cs.played.opp,
                &cs.history.countered_played.opp,
                &cs.history.unconfirmed_spells.opp,
                |m| count_played_spell_school(m, "HOLY", cards),
            ),
            my_starship_pieces: self.starship_pieces(&|c| c == me),
            opp_starship_pieces: self.starship_pieces(&|c| self.is_opp_controller(c, opp_pid)),
            my_spells_played: cast_count(
                &cs.played.mine,
                &cs.history.countered_played.mine,
                &cs.history.unconfirmed_spells.mine,
                |m| count_played_with_type(m, "SPELL", cards, &self.played_card_types),
            ),
            opp_spells_played: cast_count(
                &cs.played.opp,
                &cs.history.countered_played.opp,
                &cs.history.unconfirmed_spells.opp,
                |m| count_played_with_type(m, "SPELL", cards, &self.played_card_types),
            ),
            my_combo: count_played_combo(&cs.played.mine, cards),
            opp_combo: count_played_combo(&cs.played.opp, cards),
            my_other_class: count_played_other_class(
                &cs.played.mine,
                self.class_of_player(me).as_deref(),
                cards,
            ),
            opp_other_class: count_played_other_class(
                &cs.played.opp,
                self.class_of_player(opp_pid).as_deref(),
                cards,
            ),
            my_shuffled: cs.history.shuffled.mine,
            opp_shuffled: cs.history.shuffled.opp,
            my_hero_attacks: cs.history.hero_attacks.mine,
            opp_hero_attacks: cs.history.hero_attacks.opp,
            my_elemental_streak: elemental_streak_display(
                cs.history.elemental_streak.mine,
                cs.elementals_this_turn.mine,
            ),
            opp_elemental_streak: elemental_streak_display(
                cs.history.elemental_streak.opp,
                cs.elementals_this_turn.opp,
            ),
            my_locations_used: cs.history.locations_used.mine,
            opp_locations_used: cs.history.locations_used.opp,
            my_damage_on_turn: cs.history.damage_on_turn.mine,
            opp_damage_on_turn: cs.history.damage_on_turn.opp,
            my_dragons_summoned: cs.history.dragons_summoned.mine,
            opp_dragons_summoned: cs.history.dragons_summoned.opp,
            my_pirates_summoned: cs.history.pirates_summoned.mine,
            opp_pirates_summoned: cs.history.pirates_summoned.opp,
            my_treants: cs.history.treants.mine,
            opp_treants: cs.history.treants.opp,
            my_treants_dead: r.count_died_against(&cs.history.grave.mine, T::TreantTokenIds),
            opp_treants_dead: r.count_died_against(&cs.history.grave.opp, T::TreantTokenIds),
            my_earthen_golems: cs.history.earthen_golems.mine,
            opp_earthen_golems: cs.history.earthen_golems.opp,
            my_volatile_skeletons: r
                .count_died_against(&cs.history.grave.mine, T::VolatileSkeletonIds),
            opp_volatile_skeletons: r
                .count_died_against(&cs.history.grave.opp, T::VolatileSkeletonIds),
            my_elwynn_boars: r.count_died_against(&cs.history.grave.mine, T::ElwynnBoarIds),
            opp_elwynn_boars: r.count_died_against(&cs.history.grave.opp, T::ElwynnBoarIds),
            my_chaotic_tendrils: r.count_played_against(&cs.played.mine, T::ChaoticTendrilIds),
            opp_chaotic_tendrils: r.count_played_against(&cs.played.opp, T::ChaoticTendrilIds),
            // 「非起始卡组牌」打出数，两侧同一口径（IR2-I2-06）：本局生成 / 获得进手的牌打出即计；
            // 幸运币两侧都计——对手侧 setup 阶段 CREATED→HAND 记「生成」，我方开局 CREATED→HAND 的
            // 幸运币登记「获得」。游戏口径（「未在卡组里开局」的牌是否含幸运币）⏳ 真机 / 卡文核实
            my_not_in_deck: cs.history.not_in_deck_played.mine,
            opp_not_in_deck: cs.history.not_in_deck_played.opp,
            my_overload_game: my_of(&cs.overload_this_game),
            opp_overload_game: opp_of(&cs.overload_this_game),
            my_spell_mana: cs.history.spell_mana.mine,
            opp_spell_mana: cs.history.spell_mana.opp,
            my_libram_reduction: r.libram_reduction_total(&cs.played.mine, &cs.history.grave.mine),
            opp_libram_reduction: r.libram_reduction_total(&cs.played.opp, &cs.history.grave.opp),
            my_discovers: cs.history.my_discovers,
            my_dragons_in_hand: count_hand_with_race(&cs.my_hand, "DRAGON", cards),
            ceaseless: ceaseless_events(
                sum_counts(&cs.played.mine),
                sum_counts(&cs.played.opp),
                cs.history.cards_drawn.mine,
                cs.history.cards_drawn.opp,
                cs.history.minions_died.mine,
                cs.history.minions_died.opp,
            ),
            my_herald: non_zero(my_of(&cs.herald)),
            opp_herald: non_zero(opp_of(&cs.herald)),
            my_deathrattle_summons: non_zero(cs.history.deathrattle_summons.mine),
            opp_deathrattle_summons: non_zero(cs.history.deathrattle_summons.opp),
            my_minion_mana: non_zero(cs.history.minion_mana.mine),
            opp_minion_mana: non_zero(cs.history.minion_mana.opp),
            my_cthun_abilities: non_zero(cthun_abilities_count(my_of(&cs.cthun_abilities))),
            opp_cthun_abilities: non_zero(cthun_abilities_count(opp_of(&cs.cthun_abilities))),
            my_kindred_races: non_empty(&cs.history.kindred.mine.races_last_turn),
            opp_kindred_races: non_empty(&cs.history.kindred.opp.races_last_turn),
            my_kindred_schools: non_empty(&cs.history.kindred.mine.schools_last_turn),
            opp_kindred_schools: non_empty(&cs.history.kindred.opp.schools_last_turn),
            my_rafaam: non_zero(self.distinct_played(&cs.played.mine, T::RafaamTokenIds)),
            opp_rafaam: non_zero(self.distinct_played(&cs.played.opp, T::RafaamTokenIds)),
            my_blood_runes: blood_runes_played(&cs.played.mine, cards),
            opp_blood_runes: blood_runes_played(&cs.played.opp, cards),
            my_void_soul: non_zero(cast_count(
                &cs.played.mine,
                &cs.history.countered_played.mine,
                &cs.history.unconfirmed_spells.mine,
                |m| r.count_played_against(m, T::VoidSoulIds),
            )),
            opp_void_soul: non_zero(cast_count(
                &cs.played.opp,
                &cs.history.countered_played.opp,
                &cs.history.unconfirmed_spells.opp,
                |m| r.count_played_against(m, T::VoidSoulIds),
            )),
            my_archmage: non_zero(
                r.count_died_against(&cs.history.grave.mine, T::CapturedArchmageIds),
            ),
            opp_archmage: non_zero(
                r.count_died_against(&cs.history.grave.opp, T::CapturedArchmageIds),
            ),
            my_ysondre: non_zero(r.count_died_against(&cs.history.grave.mine, T::YsondreIds)),
            opp_ysondre: non_zero(r.count_died_against(&cs.history.grave.opp, T::YsondreIds)),
            my_big_spells: non_zero(cast_count(
                &cs.played.mine,
                &cs.history.countered_played.mine,
                &cs.history.unconfirmed_spells.mine,
                |m| count_played_spells_costing_at_least(m, 5, cards, &self.played_card_types),
            )),
            opp_big_spells: non_zero(cast_count(
                &cs.played.opp,
                &cs.history.countered_played.opp,
                &cs.history.unconfirmed_spells.opp,
                |m| count_played_spells_costing_at_least(m, 5, cards, &self.played_card_types),
            )),
            my_colossus: non_zero(cast_count(
                &cs.played.mine,
                &cs.history.countered_played.mine,
                &cs.history.unconfirmed_spells.mine,
                |m| r.count_played_against(m, T::ProtossSpellIds),
            )),
            opp_colossus: non_zero(cast_count(
                &cs.played.opp,
                &cs.history.countered_played.opp,
                &cs.history.unconfirmed_spells.opp,
                |m| r.count_played_against(m, T::ProtossSpellIds),
            )),
            // 死亡之翼 / 葛拉卡 / 基尔加丹：「不知道」（观测作废，复审 H-151）与「没有」在 VM 里都是缺省，
            // 徽章层靠 [`Self::unknown_counters`] 区分
            my_deathwing: self.deathwing_discount(true).and_then(non_zero),
            opp_deathwing: self.deathwing_discount(false).and_then(non_zero),
            my_friendly_attacks: non_zero(cs.history.friendly_attacks.mine),
            opp_friendly_attacks: non_zero(cs.history.friendly_attacks.opp),
            my_beasts_summoned: non_zero(cs.history.beasts_summoned.mine),
            opp_beasts_summoned: non_zero(cs.history.beasts_summoned.opp),
            my_golakka: self
                .latest_of_side(&cs.golakka_buff, true)
                .and_then(non_zero),
            opp_golakka: self
                .latest_of_side(&cs.golakka_buff, false)
                .and_then(non_zero),
            my_kiljaeden: self
                .latest_of_side(&cs.kiljaeden_buff, true)
                .and_then(non_zero),
            opp_kiljaeden: self
                .latest_of_side(&cs.kiljaeden_buff, false)
                .and_then(non_zero),
            // 对角色施法（`card-support-questions.md` Q17，HDT `SpellsPlayedInCharactersCounter`）：整局确定成功的次数，
            // 历史有缺口就不出（复审 H-39）
            my_target_spells: cs
                .play_timeline
                .character_casts(crate::types::MatchSide::Me)
                .and_then(non_zero),
            opp_target_spells: cs
                .play_timeline
                .character_casts(crate::types::MatchSide::Opp)
                .and_then(non_zero),
            my_healed: non_zero(my_of(&cs.amount_healed)),
            opp_healed: non_zero(opp_of(&cs.amount_healed)),
            my_automaton: non_zero(
                self.counter_enchant_count(T::AstralAutomatonEnchantments, true),
            ),
            opp_automaton: non_zero(
                self.counter_enchant_count(T::AstralAutomatonEnchantments, false),
            ),
            my_jade_display: non_zero(self.counter_enchant_count(T::JadeDisplayEnchantments, true)),
            opp_jade_display: non_zero(
                self.counter_enchant_count(T::JadeDisplayEnchantments, false),
            ),
            my_recruit_buff_atk: non_zero(
                self.counter_enchant_count(T::RecruitAttackEnchantments, true),
            ),
            opp_recruit_buff_atk: non_zero(
                self.counter_enchant_count(T::RecruitAttackEnchantments, false),
            ),
            my_recruit_buff_hp: non_zero(
                self.counter_enchant_count(T::RecruitHealthEnchantments, true),
            ),
            opp_recruit_buff_hp: non_zero(
                self.counter_enchant_count(T::RecruitHealthEnchantments, false),
            ),
            my_protoss: non_zero(self.protoss_discount(true)),
            opp_protoss: non_zero(self.protoss_discount(false)),
            my_ashalon: self.ashalon_adapt_names(true),
            opp_ashalon: self.ashalon_adapt_names(false),
            my_leyline_cost: non_zero(self.counter_enchant_count(T::LeylineCostEnchantments, true)),
            opp_leyline_cost: non_zero(
                self.counter_enchant_count(T::LeylineCostEnchantments, false),
            ),
            my_leyline_effect: non_zero(my_of(&cs.leyline_effect_increase)),
            opp_leyline_effect: non_zero(opp_of(&cs.leyline_effect_increase)),
            my_leyline_trigger: non_zero(my_of(&cs.leyline_trigger)),
            opp_leyline_trigger: non_zero(opp_of(&cs.leyline_trigger)),
            my_asteroid: non_zero(my_of(&cs.asteroid_damage)),
            opp_asteroid: non_zero(opp_of(&cs.asteroid_damage)),
            // R12：按打出方记的本回合连击牌数；敌方英雄受击次数按英雄的控制者记，所以两侧对调着取。
            // `None` 只表示不知道（徽章整格不出，H-111 的做法）：重连 / 中途接入所在的回合有一段没看到
            //（`unobserved_turn`，口径同 H-30 的非公平游戏；复审 G2-L2c-2），或这一侧本回合打出过是不是连击说不准的牌
            //（复审 G2-L2c-1）；看全了没打出 / 没受击写 0。战棋不记这两项，照旧缺省（战棋金标不随这项变动）
            my_combo_this_turn: combo_window_known(me).then(|| my_of(&cs.combo_this_turn)),
            opp_combo_this_turn: combo_window_known(opp_pid).then(|| opp_of(&cs.combo_this_turn)),
            my_enemy_hero_hits_this_turn: turn_window_known
                .then(|| opp_of(&cs.hero_hits_this_turn)),
            opp_enemy_hero_hits_this_turn: turn_window_known
                .then(|| my_of(&cs.hero_hits_this_turn)),
            my_discarded: non_zero(self.discarded(true)),
            opp_discarded: non_zero(self.discarded(false)),
            my_fel_spells: non_zero(school_casts(&cs.history.spell_schools.mine, "FEL")),
            opp_fel_spells: non_zero(school_casts(&cs.history.spell_schools.opp, "FEL")),
            my_renferal: non_zero(r.count_played_against(&cs.played.mine, T::RenferalIds)),
            opp_renferal: non_zero(r.count_played_against(&cs.played.opp, T::RenferalIds)),
            // 召唤动物伙伴的牌多召唤的个数（第十二轮第 12 族 / Q17 5b）：游戏给的玩家标签 `EXTRA_ANIMAL_COMPANION`
            //（4629，HDT `ExtraAnimalCompanionCounter` 同源；全量快照会重发，不受断线缺口影响；复审 G2-L5c-2）
            my_animal_companion: non_zero(my_of(&cs.extra_animal_companion)),
            opp_animal_companion: non_zero(opp_of(&cs.extra_animal_companion)),
            // 以恰好 2 费打出的牌数（HDT `CardsPlayedFor2ManaCounter`）：区移动流水线按打出者 PLAY 块的实付记，
            // 战棋不记（`note_two_mana_play`），所以战棋金标不随这项变动
            my_two_mana: non_zero(cs.history.two_mana.mine),
            opp_two_mana: non_zero(cs.history.two_mana.opp),
            ..CountersVM::default()
        }
    }

    /// 本局弃掉的牌数（第十二轮 L2b，Firestone `cardsDiscarded`）：本侧墓地里的弃牌条目之和。战棋里手牌进墓地是酒馆流程
    /// （法术用掉、刷新收回），不是弃牌，按 0 不出（也让战棋金标不随这项变动）。
    fn discarded(&self, mine: bool) -> i64 {
        if self.bg.bg_mode {
            return 0;
        }
        count_discarded(if mine {
            &self.cs.history.grave.mine
        } else {
            &self.cs.history.grave.opp
        })
    }

    /// 星灵随从累计减费（`card-support-questions.md` Q17，HDT `ProtossMinionCostReductionCounter`）：本侧灵能之力之和。
    fn protoss_discount(&self, mine: bool) -> i64 {
        let me = self.cs.my_player_id;
        self.cs
            .protoss_discounts
            .values()
            .filter(|(controller, _)| (*controller == me) == mine)
            .fold(0_i64, |sum, (_, n)| sum.saturating_add(*n))
    }

    /// 阿沙隆的完美异变记下的进化（`card-support-questions.md` Q17，HDT `AshalonRidgeGuardianCounter`）：本侧各附魔两格里的
    /// 卡牌 dbfId 按先后转成卡名；一格也没有时为 `None`，卡库查不到的编号跳过。
    fn ashalon_adapt_names(&self, mine: bool) -> Option<Vec<String>> {
        let me = self.cs.my_player_id;
        let side = || {
            self.cs
                .ashalon_adapts
                .values()
                .filter(move |(controller, _)| (*controller == me) == mine)
        };
        // 任一格是作废观测（−1，H-151）：这一侧的进化名单拿不准，整枚不出
        if side().any(|(_, slots)| slots.iter().any(|dbf| *dbf < 0)) {
            return None;
        }
        let names: Vec<String> = side()
            .flat_map(|(_, slots)| slots.iter().copied())
            .filter(|dbf| *dbf > 0)
            .filter_map(|dbf| self.cards.get_by_dbf(dbf).map(|c| c.name.clone()))
            .collect();
        (!names.is_empty()).then_some(names)
    }

    /// 死亡之翼减费（`card-support-questions.md` Q17，HDT `DeathwingDiscount`）：本侧奥卓克希昂附魔记的减费之和；
    /// 本侧任一张附魔的观测作废（账上值 `None`，复审 H-151）则整个和「不知道」（`None`）。
    fn deathwing_discount(&self, mine: bool) -> Option<i64> {
        let me = self.cs.my_player_id;
        self.cs
            .deathwing_discounts
            .values()
            .filter(|(controller, _)| (*controller == me) == mine)
            .try_fold(0_i64, |sum, (_, value)| Some(sum.saturating_add((*value)?)))
    }

    /// 按控制者记的最近一次值，取本侧的（`card-support-questions.md` Q17：葛拉卡、基尔加丹）：没见过为 `Some(0)`，
    /// 最近一次观测作废（账上值 `None`，复审 H-151）为「不知道」（`None`）。
    fn latest_of_side(&self, values: &IndexMap<i64, Option<i64>>, mine: bool) -> Option<i64> {
        let me = self.cs.my_player_id;
        values
            .iter()
            .filter(|(controller, _)| (**controller == me) == mine)
            .map(|(_, value)| *value)
            .next_back()
            .unwrap_or(Some(0))
    }

    /// 追踪器明确说「不知道」数值的计数（复审 H-151）：`TAG_SCRIPT_DATA_NUM_*` 观测作废后账上只剩作废标记，
    /// 而 [`CountersVM`] 里死亡之翼 / 葛拉卡 / 基尔加丹的 `Option<i64>` 只有「没有」（缺省 = 0）没有「不知道」，
    /// 所以另给悬浮层徽章一张表（[`crate::counters::badges::BadgeInput::with_unknown`]），这些项任何模式都不出；
    /// 深渊诅咒的 `None` 本就是「不知道」，为口径一致也列入；阿沙隆按两格里的 −1 作废标记判。我方在前、对手在后；都知道时为空表。
    #[must_use]
    pub fn unknown_counters(&self) -> Vec<crate::counters::badges::UnknownCounter> {
        use crate::counters::SpecialCounterId as C;
        use hm_contract::ipc::CounterSide;
        let mut out = Vec::new();
        for (side, mine) in [(CounterSide::Mine, true), (CounterSide::Opp, false)] {
            if self.abyssal_curse_given(mine).is_none() {
                out.push((C::AbyssalCurse, side));
            }
            if self.deathwing_discount(mine).is_none() {
                out.push((C::Deathwing, side));
            }
            if self.latest_of_side(&self.cs.golakka_buff, mine).is_none() {
                out.push((C::Golakka, side));
            }
            if self.latest_of_side(&self.cs.kiljaeden_buff, mine).is_none() {
                out.push((C::Kiljaeden, side));
            }
            // 阿沙隆：本侧任一附魔的任一格是作废观测（−1）→ 进化名单拿不准（`ashalon_adapt_names` 同口径回 `None`）
            let me = self.cs.my_player_id;
            if self
                .cs
                .ashalon_adapts
                .values()
                .filter(|(controller, _)| (*controller == me) == mine)
                .any(|(_, slots)| slots.iter().any(|dbf| *dbf < 0))
            {
                out.push((C::Ashalon, side));
            }
        }
        out
    }

    /// 自动档按本局模式的可用卡池收起的（计数器，侧）清单（用户 2026-11-07 裁定，线程 C 转达；悬浮层徽章经
    /// [`crate::counters::badges::BadgeInput::with_unreachable`] 读）：这枚计数器的相关卡在本局模式的卡池里没有
    /// 一张合法，且该侧本局没出现过任何一张相关卡 → 列入，该侧 `auto` 不出；Always / Never 不受影响。
    ///
    /// - 模式 → 卡池只认构筑 PvP（天梯 / 休闲 / 好友对战）的标准与经典，以及竞技场 / 地下竞技场
    ///   （`counter_card_pool`）；狂野、幻变、乱斗、练习、冒险、教程、战棋、未识别、对局元信息还没到——
    ///   一律空表，照现行全显示；
    /// - 相关卡表照 `apply_synergies` 喂协同旗的表（`counter_related_tables`）；通用量、职业门与没有相关卡表的
    ///   计数器不进门控；
    /// - 合法性只看随包集合数据（`counter_table_reachable`）：表里任何一张查不到卡、`set` 缺省或竞技场
    ///   名单拿不准，都按可达不收；
    /// - 「出现过」只用日志已公开的身份（`my_seen_card_ids` / `opp_seen_card_ids`），对手未揭示的牌
    ///   不让计数器露出；信号都是粘性的，出现过之后本局不再收。
    #[must_use]
    pub fn unreachable_counters(&self) -> Vec<UnreachableCounter> {
        let Some(pool) = self.counter_card_pool() else {
            return Vec::new();
        };
        let seen_mine = self.my_seen_card_ids();
        let seen_opp = self.opp_seen_card_ids();
        let mut out = Vec::new();
        for id in SPECIAL_COUNTER_IDS {
            let tables = counter_related_tables(id);
            if tables.is_empty()
                || tables
                    .iter()
                    .any(|table| self.counter_table_reachable(*table, pool))
            {
                continue;
            }
            for (side, seen) in [
                (CounterSide::Mine, &seen_mine),
                (CounterSide::Opp, &seen_opp),
            ] {
                let appeared = tables.iter().any(|table| {
                    seen.iter()
                        .any(|card_id| self.rules.counter_table_contains(*table, card_id))
                });
                if counter_side_available(id, side) && !appeared {
                    out.push(UnreachableCounter { id, side });
                }
            }
        }
        out
    }

    /// 本局模式确定得了的卡池；确定不了（或不该裁剪）的模式回 `None`。与奥秘 / 生成池的 `card_pool_format` 分开判：
    /// 那边把练习 / 冒险带 `FT_STANDARD` 的局也归标准、未识别归狂野，这里只认真实的构筑 PvP 与竞技场。
    fn counter_card_pool(&self) -> Option<CounterCardPool> {
        use crate::game_type::{is_arena_type, FormatType, GameType};
        let game_type = self.cs.meta.game_type.as_deref();
        if is_arena_type(game_type) {
            return Some(CounterCardPool::Arena);
        }
        if !matches!(
            GameType::of(game_type),
            Some(GameType::Ranked | GameType::Casual | GameType::VsFriend)
        ) {
            return None;
        }
        match FormatType::of(self.cs.meta.format_type.as_deref()) {
            Some(FormatType::Standard) => Some(CounterCardPool::Standard),
            Some(FormatType::Classic) => Some(CounterCardPool::Classic),
            Some(FormatType::Wild | FormatType::Twist) | None => None,
        }
    }

    /// 这张相关卡表在本局卡池里可不可达：表里每个 id 按所有同底写法（原 id、`CORE_` / `VAN_` 复刻）查卡库，只看
    /// 可收藏卡的 `set`——有一张合法即可达；任何一张查不到卡、`set` 缺省、竞技场名单拿不准，也按可达（拿不准不
    /// 门控）；只有至少判过一张且全部可收藏卡都明确不合法才算不可达。空表（规则没装上）同样可达。
    fn counter_table_reachable(&self, table: T, pool: CounterCardPool) -> bool {
        let mut judged_illegal = false;
        for id in self.rules.counter_table_ids(table) {
            let mut found = false;
            for key in crate::card_id::card_id_lookup_keys(id) {
                let Some(card) = self.cards.get(&key) else {
                    continue;
                };
                found = true;
                if !card.collectible {
                    continue;
                }
                let Some(set) = card.set.as_deref().filter(|s| !s.is_empty()) else {
                    return true;
                };
                match self.set_legal_in_pool(set, pool) {
                    Some(false) => judged_illegal = true,
                    Some(true) | None => return true,
                }
            }
            if !found {
                return true;
            }
        }
        !judged_illegal
    }

    /// 某系列在本局卡池里合不合法：标准看卡库的标准系列判定，经典只认 `VANILLA`，竞技场看卡库的赛季名单
    /// （名单拿不准时 `None`）。
    fn set_legal_in_pool(&self, set: &str, pool: CounterCardPool) -> Option<bool> {
        match pool {
            CounterCardPool::Standard => Some(self.cards.is_standard_set(set)),
            CounterCardPool::Classic => Some(set == "VANILLA"),
            CounterCardPool::Arena => self.cards.arena_set_legality(set),
        }
    }

    /// 我方本局已观察的身份：手牌、出牌、墓地，以及逐事件保留的公开生成、洗入和揭示。
    /// 库存账可能来自初始定义或重连快照，不能直接作为本局观察；导入牌表和备牌区同样不算。
    fn my_seen_card_ids(&self) -> Vec<&str> {
        let cs = &self.cs;
        cs.my_hand
            .values()
            .map(String::as_str)
            .chain(cs.played.mine.keys().map(String::as_str))
            .chain(cs.history.grave.mine.values().map(|g| g.card_id.as_str()))
            .chain(cs.counter_seen.mine.iter().map(String::as_str))
            .filter(|id| !id.is_empty())
            .collect()
    }

    /// 对手本局出现过的牌：已打出的，以及日志曾公开身份的手牌（我方给的、被揭示的）。离手不撤销已见事实，
    /// 导入的对手牌表也不算（不是本局的出现，且可能与赛制不符）。
    fn opp_seen_card_ids(&self) -> Vec<&str> {
        let cs = &self.cs;
        cs.played
            .opp
            .keys()
            .map(String::as_str)
            .chain(cs.opp_hand.values().filter_map(|r| r.card_id.as_deref()))
            .chain(cs.counter_seen.opp.iter().map(String::as_str))
            .filter(|id| !id.is_empty())
            .collect()
    }

    /// 本侧进场过几张表内附魔（`card-support-questions.md` Q17：星界自动机、青玉展品、白银之手新兵增益）。
    fn counter_enchant_count(&self, table: super::rules_api::CounterTable, mine: bool) -> i64 {
        let me = self.cs.my_player_id;
        self.cs
            .counter_enchants
            .values()
            .filter(|(controller, card_id)| {
                (*controller == me) == mine && self.rules.counter_table_contains(table, card_id)
            })
            .count() as i64
    }

    /// 表内**不同**的牌打出过几张（时空大盗拉法姆：9 个拉法姆各算一次，B2-21）。
    fn distinct_played(&self, played: &IndexMap<String, i64>, table: T) -> i64 {
        let mut seen: indexmap::IndexSet<&str> = indexmap::IndexSet::new();
        for (id, n) in played {
            if *n > 0 && self.rules.counter_table_contains(table, id) {
                seen.insert(crate::card_id::strip_set_prefix(id));
            }
        }
        seen.len() as i64
    }

    /// Kindred：记下这次从手牌打出的种族 / 法术学派（B2-21）。
    ///
    /// Kindred 只看「从手牌打出」，召唤不算（wiki）；被反制的法术也是打出过的牌，照记。
    pub(crate) fn note_kindred_play(
        &mut self,
        ev: &super::constructed::ZoneEv<'_>,
        from_mine: bool,
    ) {
        if self.bg.bg_mode
            || ev.from != "HAND"
            || !ev.being_played
            || ev.card_id.is_empty()
            || ev.setup_phase
            || ev.during_mulligan
        {
            return;
        }
        let Some(card) = self.cards.get_by_alias(ev.card_id) else {
            return;
        };
        let races: Vec<String> = if card.card_type.as_deref() == Some("MINION") {
            card.races
                .as_deref()
                .unwrap_or_default()
                .iter()
                .map(|r| r.to_uppercase())
                .filter(|r| !r.is_empty())
                .collect()
        } else {
            Vec::new()
        };
        let school = (card.card_type.as_deref() == Some("SPELL"))
            .then(|| card.spell_school.clone())
            .flatten()
            .map(|s| s.to_uppercase());
        let log = if from_mine {
            &mut self.cs.history.kindred.mine
        } else {
            &mut self.cs.history.kindred.opp
        };
        log.races_this_turn.extend(races);
        if let Some(school) = school {
            log.schools_this_turn.insert(school);
        }
    }

    /// TS `starshipPieces`。
    fn starship_pieces(&self, is_side: &dyn Fn(i64) -> bool) -> i64 {
        self.cs
            .minions_in_play
            .values()
            .filter(|m| is_side(m.controller))
            // 零件挂的是 STARSHIP_PIECE；STARSHIP 只在 8 个已发射星舰衍生物上（B2-14）
            .filter(|m| {
                super::constructed::card_has_mechanic(
                    self.cards.get_by_alias(&m.card_id),
                    "STARSHIP_PIECE",
                )
            })
            .count() as i64
    }

    /// 深渊诅咒（`card-support-questions.md` Q20，按 HDT `AbyssalCurseCounter`）：本侧给对方的诅咒，即对方控制的诅咒最近一次的
    /// 伤害值；没见过时为 0，最近一次观测作废（账上值 `None`，复审 H-151）时「不知道」（`None`，整侧不出）。
    fn abyssal_curse_given(&self, mine: bool) -> Option<i64> {
        let me = self.cs.my_player_id;
        self.cs
            .abyssal_curse_latest
            .iter()
            .filter(|(controller, _)| (**controller == me) != mine)
            .map(|(_, value)| *value)
            .next_back()
            .unwrap_or(Some(0))
    }

    /// 我方已知协同牌：初始牌表 / 备牌区，以及本局进手或已打出的牌。
    fn my_deck_cards(&self) -> Vec<SynergyCard> {
        let mut out: Vec<SynergyCard> = Vec::new();
        for e in self.deck.values() {
            if let Some(c) = self.cards.get_by_dbf(e.dbf_id) {
                out.push(SynergyCard::from(c));
            }
        }
        for card_map in self.sideboards.values() {
            for dbf in card_map.keys() {
                if let Some(c) = self.cards.get_by_dbf(*dbf) {
                    out.push(SynergyCard::from(c));
                }
            }
        }
        // 获得的牌不会加入初始牌表（DeckEntry 只维护 initial / remaining）；
        // 仅看牌表会漏掉发现来的协同牌，且它离手打出后仍应保留本局协同。
        // 战棋沿用原有协同输入，不把酒馆手牌当作构筑协同。
        if self.bg.bg_mode {
            return out;
        }
        for id in self.cs.my_hand.values().chain(self.cs.played.mine.keys()) {
            if id.is_empty() {
                continue;
            }
            match self.cards.get_by_alias(id) {
                Some(c) => out.push(SynergyCard::from(c)),
                None => out.push(SynergyCard {
                    id: id.clone(),
                    ..SynergyCard::default()
                }),
            }
        }
        out
    }

    /// 对手已知卡（TS `oppKnownCards`）：已打出（卡库缺卡时仍保留 id）+ 导入牌表。
    fn opp_known_cards(&self) -> Vec<SynergyCard> {
        let mut out: Vec<SynergyCard> = Vec::new();
        for id in self.cs.played.opp.keys() {
            match self.cards.get_by_alias(id) {
                Some(c) => out.push(SynergyCard::from(c)),
                None => out.push(SynergyCard {
                    id: id.clone(),
                    ..SynergyCard::default()
                }),
            }
        }
        if self.cs.history.opp_deck_imported {
            for e in self.cs.history.opp_deck.values() {
                if let Some(c) = self.cards.get_by_dbf(e.dbf_id) {
                    out.push(SynergyCard::from(c));
                }
            }
        }
        out
    }

    /// 对手已公开的牌：已打出的（卡库缺卡时仍保留 id），加上日志里亮出过身份、此刻还在手里的。
    /// 导入的对手牌表不算公开——那是我方的猜测，对手没有亮出来。亡语召唤数 / 随从法力 / 英雄技能次数 / 龙 /
    /// 法术学派五枚的对手侧自动显示只看这一份（用户 2026-11-08 09:15 裁定（线程 C 转达））；其余协同位
    /// 仍按 [`Self::opp_known_cards`]。
    fn opp_revealed_cards(&self) -> Vec<SynergyCard> {
        self.cs
            .played
            .opp
            .keys()
            .chain(self.cs.opp_hand.values().filter_map(|c| c.card_id.as_ref()))
            .filter(|id| !id.is_empty())
            .map(|id| match self.cards.get_by_alias(id) {
                Some(c) => SynergyCard::from(c),
                None => SynergyCard {
                    id: id.clone(),
                    ..SynergyCard::default()
                },
            })
            .collect()
    }

    /// 把两侧协同标志写进 VM，返回 `(我方 ceaseless, 对手 ceaseless)`。
    ///
    /// TS 里 `mySynergyMemo` / `oppSynergyMemo` 按「卡组版本签名 + 首卡对象引用」
    /// 记忆化（C-05）。Rust 侧 `counters_vm` 取 `&self`，且协同布尔的计算是
    /// O(卡组大小 × 表数) 的**查表**而非扫描（[`super::rules_api::RulesProvider`]
    /// 内部自带索引），不再需要这层缓存；语义完全一致。
    fn apply_synergies(&self, vm: &mut CountersVM) -> (bool, bool) {
        let r = &*self.rules;
        let my_cards = self.my_deck_cards();
        let opp_cards = self.opp_known_cards();
        let ids =
            |cards: &[SynergyCard]| -> Vec<String> { cards.iter().map(|c| c.id.clone()).collect() };
        // 每局一次的牌用掉之后不再算协同（U-8：扎里米用过后不再拉起龙的计数器）
        let unused = |cards: &[SynergyCard], side| -> Vec<String> {
            ids(cards)
                .into_iter()
                .filter(|id| !self.once_per_game_used(side, id))
                .collect()
        };
        let my_ids = unused(&my_cards, crate::types::MatchSide::Me);
        let opp_ids = unused(&opp_cards, crate::types::MatchSide::Opp);
        // 五枚通用对局量的对手侧只认对手亮出过的牌（见 `opp_revealed_cards`）
        let opp_revealed = self.opp_revealed_cards();
        let opp_revealed_ids = unused(&opp_revealed, crate::types::MatchSide::Opp);
        // TS 的 `mySynergies()` / `oppSynergies()` 给每个协同位都赋一个**布尔**
        // （`touches` / `mech` / `race` / `school` 的返回类型就是 `boolean`），
        // `JSON.stringify` 因此把 `false` 也写进 `vm.json`。`CountersVM` 上这些字段
        // 带 `?` 只是为了让 `Pick` 拼得出类型，运行期从不是 `undefined`——
        // 所以这里一律 `Some(...)`，不能写成 `.then_some(true)`（那会让 81 个
        // `false` 变成缺省，和金标逐个对不上）。
        let touches = |ids: &[String], table: T| -> Option<bool> {
            let refs: Vec<&str> = ids.iter().map(String::as_str).collect();
            Some(r.ids_touch_counter(&refs, table))
        };
        let mech = |cards: &[SynergyCard], m: &str| -> Option<bool> {
            Some(cards.iter().any(|c| c.has_mechanic(m)))
        };
        let race = |cards: &[SynergyCard], x: &str| -> Option<bool> {
            Some(cards.iter().any(|c| c.has_race(x)))
        };
        let school = |cards: &[SynergyCard], s: &str| -> Option<bool> {
            Some(cards.iter().any(|c| c.is_spell_of_school(s)))
        };
        let or = |a: Option<bool>, b: Option<bool>| -> Option<bool> {
            Some(a == Some(true) || b == Some(true))
        };

        vm.my_overload_synergy = mech(&my_cards, "OVERLOAD");
        vm.my_elementals_synergy = race(&my_cards, "ELEMENTAL");
        vm.my_dragons_synergy = touches(&my_ids, T::DragonCounterCards);
        vm.my_excavate_synergy = touches(&my_ids, T::ExcavateCounterCards);
        vm.my_corpses_synergy = touches(&my_ids, T::CorpseCounterCards);
        vm.my_schools_synergy = touches(&my_ids, T::SchoolCounterCards);
        vm.my_cthun_synergy = touches(&my_ids, T::CthunCounterCards);
        vm.my_jade_synergy = or(
            touches(&my_ids, T::JadeCounterCards),
            mech(&my_cards, "JADE_GOLEM"),
        );
        vm.my_galakrond_synergy = or(
            touches(&my_ids, T::GalakrondCounterCards),
            mech(&my_cards, "INVOKE"),
        );
        vm.my_cthun_shattered_synergy = touches(&my_ids, T::CthunShatteredCounterCards);
        vm.my_pogo_synergy = touches(&my_ids, T::PogoCounterCards);
        vm.my_watch_post_synergy = touches(&my_ids, T::WatchPostCounterCards);
        vm.my_libram_synergy = or(
            touches(&my_ids, T::LibramCounterCards),
            mech(&my_cards, "LIBRAM"),
        );
        vm.my_relic_synergy = touches(&my_ids, T::RelicCounterCards);
        vm.my_abyssal_synergy = touches(&my_ids, T::AbyssalCounterCards);
        // IMBUE / STARSHIP 在 HSJSON 里不进 `mechanics`（B2-14）：走协同表，mechanics 兜底
        vm.my_imbue_synergy = or(
            touches(&my_ids, T::ImbueCounterCards),
            mech(&my_cards, "IMBUE"),
        );
        vm.my_starship_synergy = or(
            touches(&my_ids, T::StarshipCounterCards),
            mech(&my_cards, "STARSHIP_PIECE"),
        );
        vm.my_secrets_synergy = mech(&my_cards, "SECRET");
        vm.my_secrets_triggered_synergy =
            touches(&my_ids, T::SecretsTriggeredCounterCards).filter(|v| *v);
        vm.my_holy_synergy = school(&my_cards, "HOLY");
        vm.my_spells_played_synergy = touches(&my_ids, T::SpellsPlayedCounterCards);
        vm.my_combo_synergy = touches(&my_ids, T::ComboCounterCards);
        vm.my_other_class_synergy = touches(&my_ids, T::OtherClassCounterCards);
        vm.my_shuffled_synergy = touches(&my_ids, T::ShuffledCounterCards);
        vm.my_hero_attacks_synergy = touches(&my_ids, T::HeroAttackCounterCards);
        vm.my_elemental_streak_synergy = touches(&my_ids, T::ElementalStreakCounterCards);
        vm.my_locations_used_synergy = touches(&my_ids, T::LocationsUsedCounterCards);
        vm.my_damage_on_turn_synergy = touches(&my_ids, T::DamageOnTurnCounterCards);
        vm.my_dragons_summoned_synergy = touches(&my_ids, T::DragonsSummonedCounterCards);
        vm.my_pirates_summoned_synergy = touches(&my_ids, T::PiratesSummonedCounterCards);
        vm.my_treants_synergy = touches(&my_ids, T::TreantCounterCards);
        vm.my_treants_dead_synergy = touches(&my_ids, T::TreantDeadCounterCards);
        vm.my_earthen_golems_synergy = touches(&my_ids, T::EarthenGolemCounterCards);
        vm.my_volatile_skeletons_synergy = touches(&my_ids, T::VolatileSkeletonCounterCards);
        vm.my_elwynn_boars_synergy = touches(&my_ids, T::ElwynnBoarIds);
        vm.my_chaotic_tendrils_synergy = touches(&my_ids, T::ChaoticTendrilCounterCards);
        vm.my_not_in_deck_synergy = touches(&my_ids, T::NotInDeckCounterCards);
        vm.my_overload_game_synergy = touches(&my_ids, T::OverloadGameCounterCards);
        vm.my_spell_mana_synergy = touches(&my_ids, T::SpellManaCounterCards);
        vm.my_libram_reduction_synergy = touches(&my_ids, T::LibramReductionCounterCards);
        vm.my_discovers_synergy = touches(&my_ids, T::DiscoverCounterCards);
        vm.my_dragons_in_hand_synergy = touches(&my_ids, T::DragonsInHandCounterCards);
        let my_ceaseless = touches(&my_ids, T::CeaselessCounterCards) == Some(true);
        // B2-21 的新协同位只在为真时写出（见 `CountersVM` 注释）
        let only_true = |b: Option<bool>| b.filter(|v| *v);
        vm.my_herald_synergy = only_true(touches(&my_ids, T::HeraldCounterCards));
        vm.my_kindred_synergy = only_true(touches(&my_ids, T::KindredCounterCards));
        vm.my_rafaam_synergy = only_true(touches(&my_ids, T::RafaamCounterCards));
        vm.my_cthun_abilities_synergy = only_true(touches(&my_ids, T::CthunAbilityCounterCards));
        // 两位古神的协同表（`specialCounters.json`，TD-E-109；此前写死 BE_017 / BE_784）
        vm.my_deathrattle_summons_synergy = my_ids
            .iter()
            .chain(self.cs.my_hand.values())
            .chain(self.cs.played.mine.keys())
            .any(|id| r.counter_table_contains(T::DeathrattleSummonsCounterCards, id))
            .then_some(true);
        vm.my_minion_mana_synergy = my_ids
            .iter()
            .chain(self.cs.my_hand.values())
            .chain(self.cs.played.mine.keys())
            .any(|id| r.counter_table_contains(T::MinionManaCounterCards, id))
            .then_some(true);

        vm.opp_overload_synergy = mech(&opp_cards, "OVERLOAD");
        vm.opp_elementals_synergy = race(&opp_cards, "ELEMENTAL");
        vm.opp_dragons_synergy = touches(&opp_revealed_ids, T::DragonCounterCards);
        vm.opp_excavate_synergy = touches(&opp_ids, T::ExcavateCounterCards);
        vm.opp_corpses_synergy = touches(&opp_ids, T::CorpseCounterCards);
        vm.opp_schools_synergy = touches(&opp_revealed_ids, T::SchoolCounterCards);
        vm.opp_cthun_synergy = touches(&opp_ids, T::CthunCounterCards);
        vm.opp_jade_synergy = or(
            touches(&opp_ids, T::JadeCounterCards),
            mech(&opp_cards, "JADE_GOLEM"),
        );
        vm.opp_galakrond_synergy = or(
            touches(&opp_ids, T::GalakrondCounterCards),
            mech(&opp_cards, "INVOKE"),
        );
        vm.opp_cthun_shattered_synergy = touches(&opp_ids, T::CthunShatteredCounterCards);
        vm.opp_pogo_synergy = touches(&opp_ids, T::PogoCounterCards);
        vm.opp_watch_post_synergy = touches(&opp_ids, T::WatchPostCounterCards);
        vm.opp_libram_synergy = or(
            touches(&opp_ids, T::LibramCounterCards),
            mech(&opp_cards, "LIBRAM"),
        );
        vm.opp_relic_synergy = touches(&opp_ids, T::RelicCounterCards);
        vm.opp_abyssal_synergy = touches(&opp_ids, T::AbyssalCounterCards);
        vm.opp_imbue_synergy = or(
            touches(&opp_ids, T::ImbueCounterCards),
            mech(&opp_cards, "IMBUE"),
        );
        vm.opp_starship_synergy = or(
            touches(&opp_ids, T::StarshipCounterCards),
            mech(&opp_cards, "STARSHIP_PIECE"),
        );
        vm.opp_secrets_synergy = mech(&opp_cards, "SECRET");
        vm.opp_secrets_triggered_synergy =
            touches(&opp_ids, T::SecretsTriggeredCounterCards).filter(|v| *v);
        vm.opp_holy_synergy = school(&opp_cards, "HOLY");
        vm.opp_spells_played_synergy = touches(&opp_ids, T::SpellsPlayedCounterCards);
        vm.opp_combo_synergy = touches(&opp_ids, T::ComboCounterCards);
        vm.opp_other_class_synergy = touches(&opp_ids, T::OtherClassCounterCards);
        vm.opp_shuffled_synergy = touches(&opp_ids, T::ShuffledCounterCards);
        vm.opp_hero_attacks_synergy = touches(&opp_ids, T::HeroAttackCounterCards);
        vm.opp_elemental_streak_synergy = touches(&opp_ids, T::ElementalStreakCounterCards);
        vm.opp_locations_used_synergy = touches(&opp_ids, T::LocationsUsedCounterCards);
        vm.opp_damage_on_turn_synergy = touches(&opp_ids, T::DamageOnTurnCounterCards);
        vm.opp_dragons_summoned_synergy = touches(&opp_ids, T::DragonsSummonedCounterCards);
        vm.opp_pirates_summoned_synergy = touches(&opp_ids, T::PiratesSummonedCounterCards);
        vm.opp_treants_synergy = touches(&opp_ids, T::TreantCounterCards);
        vm.opp_treants_dead_synergy = touches(&opp_ids, T::TreantDeadCounterCards);
        vm.opp_earthen_golems_synergy = touches(&opp_ids, T::EarthenGolemCounterCards);
        vm.opp_volatile_skeletons_synergy = touches(&opp_ids, T::VolatileSkeletonCounterCards);
        vm.opp_elwynn_boars_synergy = touches(&opp_ids, T::ElwynnBoarIds);
        vm.opp_chaotic_tendrils_synergy = touches(&opp_ids, T::ChaoticTendrilCounterCards);
        vm.opp_not_in_deck_synergy = touches(&opp_ids, T::NotInDeckCounterCards);
        vm.opp_overload_game_synergy = touches(&opp_ids, T::OverloadGameCounterCards);
        vm.opp_spell_mana_synergy = touches(&opp_ids, T::SpellManaCounterCards);
        vm.opp_libram_reduction_synergy = touches(&opp_ids, T::LibramReductionCounterCards);
        let opp_ceaseless = touches(&opp_ids, T::CeaselessCounterCards) == Some(true);
        vm.opp_herald_synergy = only_true(touches(&opp_ids, T::HeraldCounterCards));
        vm.opp_kindred_synergy = only_true(touches(&opp_ids, T::KindredCounterCards));
        vm.opp_rafaam_synergy = only_true(touches(&opp_ids, T::RafaamCounterCards));
        vm.opp_cthun_abilities_synergy = only_true(touches(&opp_ids, T::CthunAbilityCounterCards));
        vm.opp_deathrattle_summons_synergy = only_true(touches(
            &opp_revealed_ids,
            T::DeathrattleSummonsCounterCards,
        ));
        vm.opp_minion_mana_synergy =
            only_true(touches(&opp_revealed_ids, T::MinionManaCounterCards));
        vm.my_died_all_synergy = only_true(touches(&my_ids, T::DiedAllCounterCards));
        vm.opp_died_all_synergy = only_true(touches(&opp_ids, T::DiedAllCounterCards));
        vm.my_blood_runes_synergy = only_true(touches(&my_ids, T::BloodRunesCounterCards));
        vm.opp_blood_runes_synergy = only_true(touches(&opp_ids, T::BloodRunesCounterCards));
        vm.my_void_soul_synergy = only_true(touches(&my_ids, T::VoidSoulCounterCards));
        vm.opp_void_soul_synergy = only_true(touches(&opp_ids, T::VoidSoulCounterCards));
        vm.my_archmage_synergy = only_true(touches(&my_ids, T::CapturedArchmageIds));
        vm.opp_archmage_synergy = only_true(touches(&opp_ids, T::CapturedArchmageIds));
        vm.my_ysondre_synergy = only_true(touches(&my_ids, T::YsondreIds));
        vm.opp_ysondre_synergy = only_true(touches(&opp_ids, T::YsondreIds));
        vm.my_big_spells_synergy = only_true(touches(&my_ids, T::BigSpellsCounterCards));
        vm.opp_big_spells_synergy = only_true(touches(&opp_ids, T::BigSpellsCounterCards));
        vm.my_colossus_synergy = only_true(touches(&my_ids, T::ColossusCounterCards));
        vm.opp_colossus_synergy = only_true(touches(&opp_ids, T::ColossusCounterCards));
        vm.my_deathwing_synergy = only_true(touches(&my_ids, T::DeathwingCounterCards));
        vm.opp_deathwing_synergy = only_true(touches(&opp_ids, T::DeathwingCounterCards));
        vm.my_friendly_attacks_synergy =
            only_true(touches(&my_ids, T::FriendlyAttacksCounterCards));
        vm.opp_friendly_attacks_synergy =
            only_true(touches(&opp_ids, T::FriendlyAttacksCounterCards));
        vm.my_beasts_summoned_synergy = only_true(touches(&my_ids, T::BeastsSummonedCounterCards));
        vm.opp_beasts_summoned_synergy =
            only_true(touches(&opp_ids, T::BeastsSummonedCounterCards));
        vm.my_golakka_synergy = only_true(touches(&my_ids, T::GolakkaIds));
        vm.opp_golakka_synergy = only_true(touches(&opp_ids, T::GolakkaIds));
        vm.my_kiljaeden_synergy = only_true(touches(&my_ids, T::KiljaedenIds));
        vm.opp_kiljaeden_synergy = only_true(touches(&opp_ids, T::KiljaedenIds));
        vm.my_target_spells_synergy = only_true(touches(&my_ids, T::TargetSpellsCounterCards));
        vm.opp_target_spells_synergy = only_true(touches(&opp_ids, T::TargetSpellsCounterCards));
        vm.my_healed_synergy = only_true(touches(&my_ids, T::AmountHealedCounterCards));
        vm.opp_healed_synergy = only_true(touches(&opp_ids, T::AmountHealedCounterCards));
        vm.my_automaton_synergy = only_true(touches(&my_ids, T::AstralAutomatonCounterCards));
        vm.opp_automaton_synergy = only_true(touches(&opp_ids, T::AstralAutomatonCounterCards));
        vm.my_jade_display_synergy = only_true(touches(&my_ids, T::JadeDisplayCounterCards));
        vm.opp_jade_display_synergy = only_true(touches(&opp_ids, T::JadeDisplayCounterCards));
        vm.my_recruit_buff_synergy = only_true(touches(&my_ids, T::RecruitBuffCounterCards));
        vm.opp_recruit_buff_synergy = only_true(touches(&opp_ids, T::RecruitBuffCounterCards));
        vm.my_protoss_synergy = only_true(touches(&my_ids, T::ProtossCounterCards));
        vm.opp_protoss_synergy = only_true(touches(&opp_ids, T::ProtossCounterCards));
        vm.my_leyline_synergy = only_true(touches(&my_ids, T::LeylineCounterCards));
        vm.opp_leyline_synergy = only_true(touches(&opp_ids, T::LeylineCounterCards));
        // `card-support-20261106` R12：两枚现成计数器（英雄技能次数 / 友方随从阵亡）的自动显示表
        vm.my_hero_power_synergy = only_true(touches(&my_ids, T::HeroPowerCounterCards));
        vm.opp_hero_power_synergy = only_true(touches(&opp_revealed_ids, T::HeroPowerCounterCards));
        vm.my_died_synergy = only_true(touches(&my_ids, T::DiedCounterCards));
        vm.opp_died_synergy = only_true(touches(&opp_ids, T::DiedCounterCards));
        // R12：亚基巨怪 / 狡诈的郊狼（Firestone `cards` 门控：牌库 / 手牌 / 已打出有该卡）
        vm.my_combo_this_turn_synergy = only_true(touches(&my_ids, T::ComboThisTurnCounterCards));
        vm.opp_combo_this_turn_synergy = only_true(touches(&opp_ids, T::ComboThisTurnCounterCards));
        vm.my_enemy_hero_hits_this_turn_synergy =
            only_true(touches(&my_ids, T::EnemyHeroHitsCounterCards));
        vm.opp_enemy_hero_hits_this_turn_synergy =
            only_true(touches(&opp_ids, T::EnemyHeroHitsCounterCards));
        vm.my_discarded_synergy = only_true(touches(&my_ids, T::DiscardedCounterCards));
        vm.opp_discarded_synergy = only_true(touches(&opp_ids, T::DiscardedCounterCards));
        vm.my_fel_spells_synergy = only_true(touches(&my_ids, T::FelSpellsCounterCards));
        vm.opp_fel_spells_synergy = only_true(touches(&opp_ids, T::FelSpellsCounterCards));
        vm.my_renferal_synergy = only_true(touches(&my_ids, T::RenferalIds));
        vm.opp_renferal_synergy = only_true(touches(&opp_ids, T::RenferalIds));
        // 动物伙伴（第十二轮第 12 族 / Q17 5b）：我方按牌表拉起；对手侧只在对手亮出（打出）过塔雅时拉起，
        // 不按对手的已知牌表——对手有没有召唤动物伙伴的牌与计数无关，0 次时没有可说的（U-7；复审 G2-L5c-3）
        vm.my_animal_companion_synergy =
            only_true(touches(&my_ids, T::AnimalCompanionCounterCards));
        vm.opp_animal_companion_synergy = only_true(Some(
            r.count_played_against(&self.cs.played.opp, T::TalyaIds) > 0,
        ));
        // 2 费打出（HDT `CardsPlayedFor2ManaCounter.RelatedCards`）：我方按牌表 / 手牌 / 已打出，对手按亮出过的
        // 与导入的牌表；对手侧「值 > 2 也自动显示」在徽章层另判（`counters/badges.rs`）
        vm.my_two_mana_synergy = only_true(touches(&my_ids, T::TwoManaCounterCards));
        vm.opp_two_mana_synergy = only_true(touches(&opp_ids, T::TwoManaCounterCards));

        (my_ceaseless, opp_ceaseless)
    }
}

/// 局外且全部计数为空（TS `allZero`）。
///
/// TS 遍历的是 `counterValues()` 的返回对象（**不含**协同布尔）：`counter_values` 产出的
/// `CountersVM` 里协同位全是 `None`（TS 的 `undefined`，`allZero` 跳过），有值才算不空。
/// 穷尽解构：`CountersVM` 新增字段不在这里归类就编不过。
fn counters_all_zero(vm: &CountersVM) -> bool {
    macro_rules! all_zero {
        (
            counts: $($count:ident)*;
            lists: $($list:ident)*;
            optional_counts: $($optional_count:ident)*;
            optional_lists: $($optional_list:ident)*;
            flags: $($flag:ident)*;
        ) => {{
            let CountersVM {
                $($count,)* $($list,)* $($optional_count,)* $($optional_list,)* $($flag,)*
            } = vm;
            $(*$count == 0)&&*
                && $($list.is_empty())&&*
                && $($optional_count.is_none_or(|n| n == 0))&&*
                && $($optional_list.as_ref().is_none_or(Vec::is_empty))&&*
                && $($flag.is_none())&&*
        }};
    }
    all_zero! {
        counts:
            my_fatigue opp_fatigue my_minions_died opp_minions_died my_cards_drawn
            opp_cards_drawn my_board_atk opp_board_atk my_cards_played_this_turn
            opp_cards_played_this_turn my_corpses opp_corpses my_corpses_spent opp_corpses_spent
            my_excavate opp_excavate my_dragons_played opp_dragons_played my_max_resources
            opp_max_resources my_overload_owed opp_overload_owed my_overload_locked
            opp_overload_locked my_spells_this_turn opp_spells_this_turn my_spells_last_turn
            opp_spells_last_turn my_elementals_this_turn opp_elementals_this_turn
            my_elementals_last_turn opp_elementals_last_turn my_hero_power opp_hero_power
            my_class_played opp_class_played my_cthun_atk my_cthun_hp opp_cthun_atk opp_cthun_hp
            my_jade opp_jade my_galakrond opp_galakrond my_cthun_pieces opp_cthun_pieces my_pogo
            opp_pogo my_watch_post opp_watch_post my_libram opp_libram my_relic opp_relic
            my_imbue opp_imbue my_starship opp_starship my_secrets opp_secrets my_holy opp_holy
            my_starship_pieces opp_starship_pieces my_spells_played opp_spells_played
            my_other_class opp_other_class my_shuffled opp_shuffled my_hero_attacks
            opp_hero_attacks my_elemental_streak opp_elemental_streak my_locations_used
            opp_locations_used my_damage_on_turn opp_damage_on_turn my_dragons_summoned
            opp_dragons_summoned my_pirates_summoned opp_pirates_summoned my_treants opp_treants
            my_treants_dead opp_treants_dead my_earthen_golems opp_earthen_golems
            my_volatile_skeletons opp_volatile_skeletons my_elwynn_boars opp_elwynn_boars
            my_chaotic_tendrils opp_chaotic_tendrils my_not_in_deck opp_not_in_deck
            my_overload_game opp_overload_game my_spell_mana opp_spell_mana my_libram_reduction
            opp_libram_reduction my_discovers my_dragons_in_hand ceaseless
            my_minions_died_this_turn opp_minions_died_this_turn my_cards_drawn_this_turn
            opp_cards_drawn_this_turn;
        lists: my_spell_schools opp_spell_schools my_tribes opp_tribes;
        optional_counts:
            my_abyssal_curse opp_abyssal_curse my_secrets_triggered opp_secrets_triggered
            my_combo opp_combo my_herald opp_herald my_rafaam opp_rafaam my_cthun_abilities
            opp_cthun_abilities my_deathrattle_summons opp_deathrattle_summons my_minion_mana
            opp_minion_mana my_blood_runes opp_blood_runes my_void_soul opp_void_soul my_archmage
            opp_archmage my_ysondre opp_ysondre my_big_spells opp_big_spells my_colossus
            opp_colossus my_deathwing opp_deathwing my_friendly_attacks opp_friendly_attacks
            my_beasts_summoned opp_beasts_summoned my_golakka opp_golakka my_kiljaeden
            opp_kiljaeden my_target_spells opp_target_spells my_healed opp_healed my_automaton
            opp_automaton my_jade_display opp_jade_display my_recruit_buff_atk opp_recruit_buff_atk
            my_recruit_buff_hp opp_recruit_buff_hp my_protoss opp_protoss my_leyline_cost
            opp_leyline_cost my_leyline_effect opp_leyline_effect my_leyline_trigger
            opp_leyline_trigger my_asteroid opp_asteroid my_combo_this_turn opp_combo_this_turn
            my_enemy_hero_hits_this_turn opp_enemy_hero_hits_this_turn my_discarded opp_discarded
            my_fel_spells opp_fel_spells my_renferal opp_renferal my_animal_companion
            opp_animal_companion my_two_mana opp_two_mana;
        optional_lists: my_kindred_races opp_kindred_races my_kindred_schools opp_kindred_schools
            my_ashalon opp_ashalon;
        flags:
            my_secrets_triggered_synergy opp_secrets_triggered_synergy my_secrets_synergy
            opp_secrets_synergy my_holy_synergy opp_holy_synergy my_spells_played_synergy
            opp_spells_played_synergy my_combo_synergy opp_combo_synergy my_other_class_synergy
            opp_other_class_synergy my_shuffled_synergy opp_shuffled_synergy
            my_hero_attacks_synergy opp_hero_attacks_synergy my_elemental_streak_synergy
            opp_elemental_streak_synergy my_locations_used_synergy opp_locations_used_synergy
            my_damage_on_turn_synergy opp_damage_on_turn_synergy my_dragons_summoned_synergy
            opp_dragons_summoned_synergy my_pirates_summoned_synergy opp_pirates_summoned_synergy
            my_treants_synergy opp_treants_synergy my_treants_dead_synergy
            opp_treants_dead_synergy my_earthen_golems_synergy opp_earthen_golems_synergy
            my_volatile_skeletons_synergy opp_volatile_skeletons_synergy my_elwynn_boars_synergy
            opp_elwynn_boars_synergy my_chaotic_tendrils_synergy opp_chaotic_tendrils_synergy
            my_not_in_deck_synergy opp_not_in_deck_synergy my_overload_game_synergy
            opp_overload_game_synergy my_spell_mana_synergy opp_spell_mana_synergy
            my_libram_reduction_synergy opp_libram_reduction_synergy my_discovers_synergy
            my_dragons_in_hand_synergy ceaseless_synergy my_overload_synergy opp_overload_synergy
            my_elementals_synergy opp_elementals_synergy my_dragons_synergy opp_dragons_synergy
            my_excavate_synergy opp_excavate_synergy my_corpses_synergy opp_corpses_synergy
            my_schools_synergy opp_schools_synergy my_cthun_synergy opp_cthun_synergy
            my_jade_synergy opp_jade_synergy my_galakrond_synergy opp_galakrond_synergy
            my_cthun_shattered_synergy opp_cthun_shattered_synergy my_pogo_synergy
            opp_pogo_synergy my_watch_post_synergy opp_watch_post_synergy my_libram_synergy
            opp_libram_synergy my_relic_synergy opp_relic_synergy my_abyssal_synergy
            opp_abyssal_synergy my_imbue_synergy opp_imbue_synergy my_starship_synergy
            opp_starship_synergy my_herald_synergy opp_herald_synergy my_kindred_synergy
            opp_kindred_synergy my_rafaam_synergy opp_rafaam_synergy my_cthun_abilities_synergy
            opp_cthun_abilities_synergy my_deathrattle_summons_synergy
            opp_deathrattle_summons_synergy my_minion_mana_synergy opp_minion_mana_synergy
            my_died_all_synergy opp_died_all_synergy my_blood_runes_synergy
            opp_blood_runes_synergy my_void_soul_synergy opp_void_soul_synergy
            my_archmage_synergy opp_archmage_synergy my_ysondre_synergy opp_ysondre_synergy
            my_big_spells_synergy opp_big_spells_synergy my_colossus_synergy opp_colossus_synergy
            my_deathwing_synergy opp_deathwing_synergy my_friendly_attacks_synergy
            opp_friendly_attacks_synergy my_beasts_summoned_synergy opp_beasts_summoned_synergy
            my_golakka_synergy opp_golakka_synergy my_kiljaeden_synergy opp_kiljaeden_synergy
            my_target_spells_synergy opp_target_spells_synergy my_healed_synergy opp_healed_synergy
            my_automaton_synergy opp_automaton_synergy my_jade_display_synergy
            opp_jade_display_synergy my_recruit_buff_synergy opp_recruit_buff_synergy
            my_protoss_synergy opp_protoss_synergy my_leyline_synergy opp_leyline_synergy
            my_hero_power_synergy opp_hero_power_synergy my_died_synergy opp_died_synergy
            my_combo_this_turn_synergy opp_combo_this_turn_synergy
            my_enemy_hero_hits_this_turn_synergy opp_enemy_hero_hits_this_turn_synergy
            my_discarded_synergy opp_discarded_synergy my_fel_spells_synergy
            opp_fel_spells_synergy my_renferal_synergy opp_renferal_synergy
            my_animal_companion_synergy opp_animal_companion_synergy my_two_mana_synergy
            opp_two_mana_synergy;
    }
}

#[cfg(test)]
mod tests {
    use super::{
        blood_runes_played, ceaseless_events, count_played_combo, count_played_other_class,
        count_played_spells_costing_at_least, counters_all_zero, cthun_pieces_count,
        elemental_streak_display, open_minion_types, roll_turn_counters, sum_counts,
        unique_minion_races,
    };
    use crate::tracker::session::ConstructedSession;
    use crate::tracker::Side;
    use indexmap::IndexMap;

    #[test]
    fn unknown_class_does_not_count_every_class_card_as_foreign() {
        let mut cards = crate::test_support::MapCardsDb::default();
        cards.cards.insert(
            "MAGE_CARD".into(),
            crate::cards_db::CardData {
                id: "MAGE_CARD".into(),
                card_class: Some("MAGE".into()),
                ..Default::default()
            },
        );
        let played = IndexMap::from([("MAGE_CARD".into(), 2)]);
        assert_eq!(count_played_other_class(&played, Some(""), &cards), 0);
        assert_eq!(count_played_other_class(&played, Some("ROGUE"), &cards), 2);
    }

    /// `card-support-questions.md` Q19：每张随从只算一种类型，`ALL` 可当任一种，取最大匹配；12 种以外的类型
    /// 与被反制的那次打出都不算。
    #[test]
    fn minion_types_follow_maximum_matching() {
        let minion = |id: &str, races: &[&str]| crate::cards_db::CardData {
            id: id.into(),
            card_type: Some("MINION".into()),
            races: Some(races.iter().map(|r| (*r).to_owned()).collect()),
            ..Default::default()
        };
        let cards = crate::test_support::MapCardsDb::from_cards([
            minion("DM", &["DRAGON", "MECHANICAL"]),
            minion("D", &["DRAGON"]),
            minion("AMALGAM", &["ALL"]),
            minion("ABER", &["ABERRATION"]),
        ]);
        let played = |ids: &[(&str, i64)]| -> IndexMap<String, i64> {
            ids.iter().map(|(id, n)| ((*id).to_owned(), *n)).collect()
        };
        let none = IndexMap::new();
        for (ids, want) in [
            // 双类型随从单独打出只算 1 种，这一种还能让出来
            (&[("DM", 1)][..], &["DRAGON/MECHANICAL"][..]),
            // 再打一张纯龙：双类型随从改算机械，两种都确定；第三张龙不再多算
            (&[("DM", 1), ("D", 1)], &["DRAGON", "MECHANICAL"]),
            (&[("DM", 1), ("D", 2)], &["DRAGON", "MECHANICAL"]),
            (&[("AMALGAM", 1), ("ABER", 1)], &["ALL"]),
            (&[("AMALGAM", 1), ("D", 1)], &["DRAGON", "ALL"]),
        ] {
            assert_eq!(
                unique_minion_races(&played(ids), &none, &cards),
                want,
                "{ids:?}"
            );
        }
        assert!(unique_minion_races(&played(&[("D", 1)]), &played(&[("D", 1)]), &cards).is_empty());
        // 登山地图：还能让计数增加的类型；双类型随从单独打出时两种都还能增加
        let open = |ids: &[(&str, i64)]| open_minion_types(&played(ids), &none, &cards);
        assert_eq!(open(&[("DM", 1)]).map(|types| types.len()), Some(12));
        let after = open(&[("DM", 1), ("D", 1)]).expect("打出的牌都查得到");
        assert_eq!(after.len(), 10);
        assert!(!after.contains(&"DRAGON") && !after.contains(&"MECHANICAL"));
        assert_eq!(open(&[("NOPE", 1)]), None);
    }

    /// `card-support-questions.md` Q17：鲜血符文按卡库符文消耗累加（打出几次算几次），没用过时缺省。
    #[test]
    fn blood_runes_add_up_the_runes_of_played_cards() {
        let dk = |id: &str, blood: i64| crate::cards_db::CardData {
            id: id.into(),
            rune_cost: Some(crate::cards_db::RuneCost {
                blood,
                frost: 0,
                unholy: 0,
            }),
            ..Default::default()
        };
        let cards =
            crate::test_support::MapCardsDb::from_cards([dk("B2", 2), dk("B1", 1), dk("F0", 0)]);
        let played = |ids: &[(&str, i64)]| -> IndexMap<String, i64> {
            ids.iter().map(|(id, n)| ((*id).to_owned(), *n)).collect()
        };
        assert_eq!(
            blood_runes_played(&played(&[("B2", 2), ("B1", 1), ("F0", 3)]), &cards),
            Some(5)
        );
        assert_eq!(blood_runes_played(&played(&[("F0", 1)]), &cards), None);
    }

    /// `card-support-questions.md` Q17：大法术按卡面费用（不低于 5）数已打出的法术，打出几次算几次；随从与卡库查不到的牌不算，
    /// 日志观测到的类型优先于卡库。
    #[test]
    fn big_spells_count_spells_costing_five_or_more() {
        let card = |id: &str, card_type: &str, cost: i64| crate::cards_db::CardData {
            id: id.into(),
            card_type: Some(card_type.into()),
            cost,
            ..Default::default()
        };
        let cards = crate::test_support::MapCardsDb::from_cards([
            card("S5", "SPELL", 5),
            card("S10", "SPELL", 10),
            card("S4", "SPELL", 4),
            card("M7", "MINION", 7),
        ]);
        let played: IndexMap<String, i64> =
            [("S5", 2), ("S10", 1), ("S4", 3), ("M7", 1), ("NOPE", 1)]
                .iter()
                .map(|(id, n)| ((*id).to_owned(), *n))
                .collect();
        let none = IndexMap::new();
        assert_eq!(
            count_played_spells_costing_at_least(&played, 5, &cards, &none),
            3
        );
        let observed: IndexMap<String, String> = [("S10".to_owned(), "MINION".to_owned())]
            .into_iter()
            .collect();
        assert_eq!(
            count_played_spells_costing_at_least(&played, 5, &cards, &observed),
            2
        );
    }

    /// CDB-2：打出过补充事实未知、卡面又没有连击的牌，连击计数不出数；卡面上已有连击的未知牌照常算；
    /// 卡库查不到的牌也不出数（复审 H-161）。
    #[test]
    fn combo_is_unknown_after_a_card_with_unknown_facts() {
        let card = |id: &str, mechanics: &[&str]| crate::cards_db::CardData {
            id: id.into(),
            mechanics: Some(mechanics.iter().map(|m| (*m).to_owned()).collect()),
            ..Default::default()
        };
        let mut cards =
            crate::test_support::MapCardsDb::from_cards([card("C1", &["COMBO"]), card("N1", &[])]);
        let played: IndexMap<String, i64> = [("C1", 2), ("N1", 1), ("GONE", 1)]
            .iter()
            .map(|(id, n)| ((*id).to_owned(), *n))
            .collect();
        assert_eq!(
            count_played_combo(&played, &cards),
            None,
            "打出过卡库查不到的 GONE：不知道（H-161）"
        );
        let played: IndexMap<String, i64> = [("C1", 2), ("N1", 1), ("GONE", 0)]
            .iter()
            .map(|(id, n)| ((*id).to_owned(), *n))
            .collect();
        assert_eq!(
            count_played_combo(&played, &cards),
            Some(2),
            "查不到的牌计数 0（没真打出）不影响"
        );
        cards.unknown_facts = vec!["N1".into()];
        assert_eq!(count_played_combo(&played, &cards), None);
        cards.unknown_facts = vec!["C1".into()];
        assert_eq!(
            count_played_combo(&played, &cards),
            Some(2),
            "卡面上已有连击"
        );
    }

    /// `card-support-questions.md` Q17：对角色施法只数 PLAY 封口、未被反制、目标是角色的施放，不分敌我；还没封口的不算。
    #[test]
    fn spells_on_characters_count_sealed_character_targets() {
        use crate::events::{PlayTarget, PlayTargetObservation};
        use crate::types::{MatchSide, MatchTimelinePlay};
        let mut timeline = crate::tracker::model::PlayTimeline::default();
        let mut cast = |side: MatchSide, target: PlayTarget, countered: Option<bool>| {
            let observation = PlayTargetObservation::pending(target);
            if let Some(countered) = countered {
                observation.seal(countered);
            }
            let play = MatchTimelinePlay {
                turn: 3,
                side,
                card_id: "S".into(),
                name: "S".into(),
            };
            timeline.record(play, true, observation, 400);
        };
        let enemy_minion = PlayTarget::Character {
            controller: 2,
            minion: true,
        };
        let own_hero = PlayTarget::Character {
            controller: 1,
            minion: false,
        };
        cast(MatchSide::Me, enemy_minion, Some(false));
        cast(MatchSide::Me, own_hero, Some(false));
        cast(MatchSide::Me, PlayTarget::NoTarget, Some(false));
        cast(
            MatchSide::Me,
            PlayTarget::NonCharacter { controller: 2 },
            Some(false),
        );
        cast(MatchSide::Me, enemy_minion, Some(true));
        cast(MatchSide::Me, enemy_minion, None);
        cast(MatchSide::Opp, own_hero, Some(false));
        assert_eq!(timeline.character_casts(MatchSide::Me), Some(2));
        assert_eq!(timeline.character_casts(MatchSide::Opp), Some(1));
    }

    /// 复审 H-39：整局次数不受施放缓冲上限淘汰；重连等缺口之后不出数；有再也封不了口的施放时那一侧不出数。
    #[test]
    fn spells_on_characters_survive_eviction_and_hide_after_gaps() {
        use crate::events::{PlayTarget, PlayTargetObservation};
        use crate::types::{MatchSide, MatchTimelinePlay};
        let minion = PlayTarget::Character {
            controller: 2,
            minion: true,
        };
        let play = |side: MatchSide, turn: i64| MatchTimelinePlay {
            turn,
            side,
            card_id: "S".into(),
            name: "S".into(),
        };
        let sealed = || {
            let observation = PlayTargetObservation::pending(minion);
            observation.seal(false);
            observation
        };
        let mut timeline = crate::tracker::model::PlayTimeline::default();
        for turn in 1..=5 {
            timeline.record(play(MatchSide::Me, turn), true, sealed(), 2);
        }
        assert_eq!(
            timeline.character_casts(MatchSide::Me),
            Some(5),
            "缓冲只留 2 条"
        );

        let abandoned = PlayTargetObservation::pending(minion);
        abandoned.abandon();
        timeline.record(play(MatchSide::Opp, 6), true, abandoned, 400);
        assert_eq!(timeline.character_casts(MatchSide::Opp), None);
        assert_eq!(timeline.character_casts(MatchSide::Me), Some(5));

        timeline.mark_history_gap();
        timeline.record(play(MatchSide::Me, 7), true, sealed(), 400);
        assert_eq!(
            timeline.character_casts(MatchSide::Me),
            None,
            "重连前的两次加重连后的一次，不能只显示 1"
        );
    }

    #[test]
    fn pure_counter_helpers() {
        assert_eq!(cthun_pieces_count(0, 1, 0, 3), 2);
        assert_eq!(elemental_streak_display(2, 0), 2);
        assert_eq!(elemental_streak_display(2, 1), 3);
        assert_eq!(elemental_streak_display(-5, 0), 0);
        assert_eq!(ceaseless_events(1, 2, 3, 4, 5, 6), 21);
        let mut m = IndexMap::new();
        m.insert("a".to_string(), 2);
        m.insert("b".to_string(), 3);
        assert_eq!(sum_counts(&m), 5);
    }

    #[test]
    fn roll_archives_this_turn_into_last_turn() {
        let mut cs = ConstructedSession {
            spells_this_turn: crate::tracker::session::PerSide { mine: 3, opp: 0 },
            elementals_this_turn: crate::tracker::session::PerSide { mine: 1, opp: 0 },
            history: crate::tracker::session::SessionHistory {
                elemental_streak: crate::tracker::session::PerSide { mine: 2, opp: 0 },
                ..crate::tracker::session::SessionHistory::default()
            },
            cards_played_this_turn: crate::tracker::session::PerSide { mine: 4, opp: 0 },
            ..ConstructedSession::default()
        };
        roll_turn_counters(&mut cs, Side::Me);
        assert_eq!(cs.spells_last_turn.mine, 3);
        assert_eq!(cs.elementals_last_turn.mine, 1);
        assert_eq!(
            cs.history.elemental_streak.mine, 3,
            "本回合打过元素 → 连击 +1"
        );
        assert_eq!(cs.spells_this_turn.mine, 0);
        assert_eq!(cs.cards_played_this_turn.mine, 0);
        // 没打元素的回合归零
        roll_turn_counters(&mut cs, Side::Me);
        assert_eq!(cs.history.elemental_streak.mine, 0);
    }

    /// 回合交接把两侧「本回合」的出牌 / 抽牌 / 阵亡数一起清零，不论交给谁；结算只清出牌数。
    #[test]
    fn turn_flip_resets_both_sides_turn_counts() {
        use crate::events::PowerEvent;
        use crate::test_support::scenario::{empty, ready};
        fn fill(cs: &mut ConstructedSession) {
            cs.cards_played_this_turn.mine = 1;
            cs.cards_played_this_turn.opp = 2;
            cs.cards_drawn_this_turn.mine = 3;
            cs.cards_drawn_this_turn.opp = 4;
            cs.minions_died_this_turn.mine = 5;
            cs.minions_died_this_turn.opp = 6;
        }
        fn counts(cs: &ConstructedSession) -> [i64; 6] {
            [
                cs.cards_played_this_turn.mine,
                cs.cards_played_this_turn.opp,
                cs.cards_drawn_this_turn.mine,
                cs.cards_drawn_this_turn.opp,
                cs.minions_died_this_turn.mine,
                cs.minions_died_this_turn.opp,
            ]
        }
        let mut t = ready(empty(Vec::new()));
        for (turn, current_player_id) in [(4, 2), (5, 1)] {
            fill(&mut t.cs);
            t.on_power(&PowerEvent::Turn {
                turn,
                current_player_id,
            });
            assert_eq!(counts(&t.cs), [0; 6], "交给玩家 {current_player_id}");
        }
        fill(&mut t.cs);
        t.on_power(&PowerEvent::GameOver {
            result: "WON".into(),
            turns: 5,
            my_name: None,
            opp_name: None,
            local_resolved: false,
            log_time: None,
            spectated: None,
        });
        assert_eq!(counts(&t.cs), [0, 0, 3, 4, 5, 6]);
    }

    /// 局外隐藏计数器的「全空」口径：数值为 0、列表为空、可缺省的计数缺省或为 0、可缺省的列表缺省或为空、
    /// 协同位缺省。负数、非空列表、任何一个有值的协同位（不论真假）都不算空。
    #[test]
    fn all_zero_means_zero_counts_empty_lists_and_absent_flags() {
        use crate::types::{CountersVM, SpellSchoolCountVM};
        let zero = CountersVM::default();
        assert!(counters_all_zero(&zero));
        let empty = [
            CountersVM {
                my_combo: Some(0),
                ..zero.clone()
            },
            CountersVM {
                opp_kindred_races: Some(Vec::new()),
                ..zero.clone()
            },
        ];
        for (n, vm) in empty.iter().enumerate() {
            assert!(counters_all_zero(vm), "第 {n} 例应算空");
        }
        let set = [
            CountersVM {
                my_fatigue: 1,
                ..zero.clone()
            },
            CountersVM {
                opp_board_atk: -1,
                ..zero.clone()
            },
            CountersVM {
                ceaseless: 2,
                ..zero.clone()
            },
            CountersVM {
                my_tribes: vec!["BEAST".into()],
                ..zero.clone()
            },
            CountersVM {
                opp_spell_schools: vec![SpellSchoolCountVM {
                    school: "FIRE".into(),
                    count: 0,
                }],
                ..zero.clone()
            },
            CountersVM {
                my_herald: Some(1),
                ..zero.clone()
            },
            CountersVM {
                opp_target_spells: Some(-3),
                ..zero.clone()
            },
            CountersVM {
                my_kindred_schools: Some(vec!["FIRE".into()]),
                ..zero.clone()
            },
            CountersVM {
                my_holy_synergy: Some(false),
                ..zero.clone()
            },
            CountersVM {
                ceaseless_synergy: Some(true),
                ..zero.clone()
            },
        ];
        for (n, vm) in set.iter().enumerate() {
            assert!(!counters_all_zero(vm), "第 {n} 例不该算空");
        }
    }

    /// 第 3 回合我方回合：我方手里法术 100，对手手里法术 200。
    const OPEN: &str = "@1 STEP=MAIN_READY
@1 TURN=3
@2 CURRENT_PLAYER=1
+100 FB
:t=S
:p=1
:z=HAND
+200 FB
:t=S
:p=2
:z=HAND
@1 STEP=MAIN_ACTION";

    /// 两侧「施放结果丢失」与据此出的「本局法术」徽章（两侧都设 Always）。
    fn lost_and_badges(log: &str, chunk: usize) -> ((bool, bool), (bool, bool)) {
        use crate::counters::badges::{counter_badges, BadgeInput, BadgeSettings};
        use crate::test_support::scenario::{card, header, power, ready};
        use crate::types::{CounterSideModes, CounterVis, SpecialCounterId};
        use hm_contract::ipc::CounterSide;

        let cards = crate::test_support::MapCardsDb::from_cards([card("FB", 1, "SPELL")]);
        let mut t = ready(crate::tracker::Tracker::new(Box::new(cards)));
        let mut p = crate::log::power::PowerLogParser::new();
        t.feed_power_events(&header(&mut p), false, true);
        t.feed_power_events(
            &[crate::events::PowerEvent::LocalPlayer {
                player_id: 1,
                name: Some("Alice#111".into()),
            }],
            false,
            true,
        );
        power(&mut p, &mut t, &format!("{OPEN}\n{log}"), chunk);
        let lost = (t.spell_results_lost(true), t.spell_results_lost(false));
        let mut settings = BadgeSettings {
            show_counters: true,
            ..BadgeSettings::default()
        };
        settings.counter_modes.insert(
            SpecialCounterId::SpellsPlayed,
            CounterSideModes {
                mine: CounterVis::Always,
                opp: CounterVis::Always,
            },
        );
        let counters = t.counters_vm().expect("对局中");
        let badges = counter_badges(
            &BadgeInput {
                counters: Some(&counters),
                settings: &settings,
                in_game: true,
                game_type: Some("GT_RANKED"),
                my_class: None,
                opp_class: None,
                my_deck_left: None,
                opp_deck_left: 30,
                my_spell_results_lost: false,
                opp_spell_results_lost: false,
                history_gap: None,
                turn: 3,
                unknown: &[],
                unreachable: &[],
            }
            .with_spell_results_lost(lost.0, lost.1),
        );
        let shown = |side| {
            badges
                .iter()
                .any(|b| b.id == SpecialCounterId::SpellsPlayed && b.side == side)
        };
        (lost, (shown(CounterSide::Mine), shown(CounterSide::Opp)))
    }

    #[test]
    fn spell_counts_are_hidden_once_a_cast_outcome_is_lost() {
        let my_cast = ">PLAY 100 0\n@100 z=PLAY\n@100 z=GRAVEYARD";
        let opp_cast = ">PLAY 200 0\n@200 z=PLAY\n@200 z=GRAVEYARD";
        let to_opp = "@1 TURN=4\n@3 CURRENT_PLAYER=1";
        let to_me = "@1 TURN=5\n@2 CURRENT_PLAYER=1";
        let cases = [
            (format!("{my_cast}\n."), (false, false)),
            (my_cast.to_owned(), (false, false)),
            (format!("{my_cast}\n{to_opp}"), (true, false)),
            (format!("{to_opp}\n{opp_cast}\n.\n{to_me}"), (false, false)),
            (format!("{to_opp}\n{opp_cast}\n{to_me}"), (false, true)),
        ];
        for (log, lost) in cases {
            let [line, batch] = [1, usize::MAX].map(|chunk| lost_and_badges(&log, chunk));
            assert_eq!(line, batch, "{log}");
            assert_eq!(batch, (lost, (!lost.0, !lost.1)), "{log}");
        }
    }

    /// 模式门控的范围：与具体卡无关的通用量、按职业显示的、没有相关卡表的共 18 枚不进门控（空表），其余 71 枚
    /// 各挂着喂自己协同旗的那张表；进门控的表每一张都在规则表里查得到。
    #[test]
    fn mode_gate_exempts_generic_class_and_tableless_counters_only() {
        use crate::tracker::rules_api::COUNTER_TABLES_ALL;
        use crate::types::{SpecialCounterId as C, SPECIAL_COUNTER_IDS};
        let exempt = [
            C::Fatigue,
            C::Died,
            C::Drawn,
            C::Played,
            C::Atk,
            C::MaxResources,
            C::Spells,
            C::Elementals,
            C::HeroPower,
            C::Menagerie,
            C::ClassPlayed,
            C::Secrets,
            C::Holy,
            C::Corpses,
            C::CorpsesSpent,
            C::Overload,
            C::Ashalon,
            C::Asteroid,
        ];
        let mut gated = 0;
        for id in SPECIAL_COUNTER_IDS {
            let tables = super::counter_related_tables(id);
            assert_eq!(
                tables.is_empty(),
                exempt.contains(&id),
                "{} 的门控归类",
                id.as_str()
            );
            gated += usize::from(!tables.is_empty());
            for table in tables {
                assert!(COUNTER_TABLES_ALL.contains(table));
            }
        }
        assert_eq!(gated, 71);
    }
}
