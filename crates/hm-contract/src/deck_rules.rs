//! 组卡器规则：**纯规则、无 IO**。
//!
//! 提供草稿合法性、份数与总量上限、标准过期提示、法力曲线分桶、职业表、草稿变换与编码前提示。
//!
//! `hm-ui`（Leptos → wasm32）通过本 crate 共用规则，无需引入 `hm-core` 的 ICU / regex 依赖。
//! 宿主侧直接调同一份：`hm-app` 的
//! `encode-deck` / `search-cards` / `hero-dbf-for-class` 入参校验，`hm-data` 卡组分析的曲线分桶。
//!
//! 约束与本 crate 其余模块相同：不做 IO、不读时钟、不查卡库，本模块连 serde 都不用。卡的稀有度 / 费用 /
//! 职业 / dbfId 由调用方从契约回包（[`SearchCardRow`](crate::ipc::SearchCardRow) / [`DecodedDeckCard`](crate::ipc::DecodedDeckCard)）或 VM 里取来传入。
//!
//! # 卡名排序不在这里定口径
//!
//! 草稿行序是「费用 → 卡名」，卡名口径是 ICU `zh-Hans-CN` 默认整理（汉字按拼音、汉字先于拉丁字母），
//! 与宿主 `hm_core::collate::compare_card_name` 相同。ICU 数据不进 wasm，所以 [`sort_draft`](crate::deck_rules::sort_draft) /
//! [`compare_draft_cards`](crate::deck_rules::compare_draft_cards) 只定结构（费用优先、同费按卡名、稳定排序），卡名比较器由调用方注入：
//!
//! - 宿主（和宿主侧单测）传 `hm_core::collate::compare_card_name`；
//! - `hm-ui` 传 `js_sys::Intl::Collator(['zh-Hans-CN','zh'])` 的 `compare`。

use core::cmp::Ordering;

use crate::ipc::{DecodedDeckCard, SearchCardRow};
use crate::types::DeckRunes;

mod sideboards;
pub use sideboards::*;

/// 标准卡组 30 张：`n / cap` 文案在总量 ≤30 时的分母，也是「未完成」判定的门槛。
pub const DECK_STANDARD_SIZE: i64 = 30;

/// 雷纳索尔 40 张卡组：组卡器总量硬上限。
pub const DECK_MAX_SIZE: i64 = 40;

/// 卡组码卡种上限：`encode-deck` 入参校验与组卡器编码前预检同口径。
pub const ENCODE_MAX_KINDS: usize = 120;

/// 卡组码单种张数上限：同上。
pub const ENCODE_MAX_COPIES: i64 = 40;

/// 组卡器格式下拉：0 = 不限格式（兼容默认查询，不套标准过滤也不套狂野禁牌）。
pub const BUILDER_FORMAT_ANY: i64 = 0;

/// 组卡器格式下拉：1 = 狂野。
pub const BUILDER_FORMAT_WILD: i64 = 1;

/// 组卡器格式下拉：2 = 标准（默认）；与 `search-cards` 入参 `format` 同口径。
pub const BUILDER_FORMAT_STANDARD: i64 = 2;

/// `JAIL_509`（36.0.3 起狂野构筑禁用；林地塑型者于 37.0 重制解禁）。
const WILD_BANNED_JAIL_509_DBF: i64 = 126_125;

/// 37.2 狂野构筑禁牌。仅用于组卡器的赛制判定。
#[must_use]
pub fn is_wild_deck_banned(dbf_id: i64) -> bool {
    dbf_id == WILD_BANNED_JAIL_509_DBF
}

/// 中立职业名（卡牌 `cardClass`）：不与任何英雄职业冲突，也不是可选的组卡职业。
pub const NEUTRAL_CLASS: &str = "NEUTRAL";

/// 传说稀有度（卡库原值；比较前先转大写）。
const LEGENDARY: &str = "LEGENDARY";

/// CardDefs 260747 中带 `OLD_GOD=1` 标签的可收藏卡牌。
fn is_black_empire_old_god(dbf_id: i64) -> bool {
    matches!(dbf_id, 132_547 | 132_339 | 128_389 | 131_851)
}

fn known_rarity(dbf_id: i64, rarity: Option<&str>) -> Option<&str> {
    if is_black_empire_old_god(dbf_id) {
        Some(LEGENDARY)
    } else {
        rarity
    }
}

fn main_old_gods(cards: &[DraftCard]) -> impl Iterator<Item = i64> + '_ {
    cards
        .iter()
        .filter(|card| card.count > 0 && is_black_empire_old_god(card.dbf_id))
        .map(|card| card.dbf_id)
}

/// 组卡器职业下拉的全部选项，顺序即下拉顺序。
///
/// 与 [`BASIC_HERO_CARD_ID`] 的职业同集同序（hm-core 单测锁住）。宿主的
/// `search-cards` / `hero-dbf-for-class` 职业白名单 = 本表 + [`NEUTRAL_CLASS`]。
pub const BUILDER_CLASSES: [&str; 11] = [
    "WARRIOR",
    "SHAMAN",
    "ROGUE",
    "PALADIN",
    "HUNTER",
    "DRUID",
    "WARLOCK",
    "MAGE",
    "PRIEST",
    "DEMONHUNTER",
    "DEATHKNIGHT",
];

/// 职业与基础英雄卡图 ID，供卡组编码和头像共用。
pub const BASIC_HERO_CARD_ID: [(&str, &str); 11] = [
    ("WARRIOR", "HERO_01"),
    ("SHAMAN", "HERO_02"),
    ("ROGUE", "HERO_03"),
    ("PALADIN", "HERO_04"),
    ("HUNTER", "HERO_05"),
    ("DRUID", "HERO_06"),
    ("WARLOCK", "HERO_07"),
    ("MAGE", "HERO_08"),
    ("PRIEST", "HERO_09"),
    ("DEMONHUNTER", "HERO_10"),
    ("DEATHKNIGHT", "HERO_11"),
];

/// 按大写职业名查基础英雄卡图 ID。
#[must_use]
pub fn basic_hero_card_id(klass: &str) -> Option<&'static str> {
    BASIC_HERO_CARD_ID
        .iter()
        .find(|(k, _)| *k == klass)
        .map(|(_, v)| *v)
}

/// 是不是组卡器职业（大小写敏感；`NEUTRAL` 与空串都不是）。
#[must_use]
pub fn is_builder_class(klass: &str) -> bool {
    BUILDER_CLASSES.contains(&klass)
}

/// 草稿里的一种牌。
///
/// 规则函数只读 `dbf_id` / `count` / `card_class` / `classes`（份数上限另按调用方给的稀有度），其余字段供渲染与排序。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DraftCard {
    pub construction: Option<crate::ipc::DeckConstructionCard>,
    pub card_type: Option<String>,
    /// 已知卡无符文为全零；缺省表示尚无卡库事实。
    pub rune_cost: Option<DeckRunes>,
    pub deck_eligible: Option<bool>,
    /// cardId；卡库缺这张时是 dbfId 的十进制串
    pub card_id: String,
    /// 卡名；卡库缺这张时是 `#dbfId`（与 Rust 卡组 VM 同口径）
    pub name: String,
    /// 费用（Zilliax 一类由宿主按模块费用之和给出）
    pub cost: i64,
    /// dbfId（草稿按它合并同一张牌）
    pub dbf_id: i64,
    /// 份数
    pub count: i64,
    /// 卡牌职业（`NEUTRAL` 为中立）；卡库查不到时缺省
    pub card_class: Option<String>,
    /// 稀有度（卡库原值 `LEGENDARY` / `EPIC` / …）；卡库查不到时缺省
    pub rarity: Option<String>,
    /// 多职业牌的全部职业（卡库 `classes`）：非空时职业冲突按它判（任一职业命中即
    /// 不冲突，与搜卡按 `classes` 命中同口径），缺省或空时按 `card_class`
    pub classes: Option<Vec<String>>,
    /// 依据宿主现有标准卡池判断；卡池过期或卡牌信息不足时缺省。
    pub standard_legal: Option<bool>,
}

impl DraftCard {
    fn has_format_conflict(&self, format: i64) -> bool {
        match format {
            BUILDER_FORMAT_WILD => is_wild_deck_banned(self.dbf_id),
            BUILDER_FORMAT_STANDARD => self.standard_legal == Some(false),
            _ => false,
        }
    }

    /// `search-cards` 的一行 → 候选牌（份数记 1）。没有 dbfId（缺省或 0）的行不能进草稿，回 `None`
    #[must_use]
    pub fn from_search_row(row: &SearchCardRow) -> Option<Self> {
        let dbf_id = row.dbf_id.filter(|&d| d != 0)?;
        Some(Self {
            construction: row.construction.clone(),
            card_type: row.card_type.clone(),
            rune_cost: Some(row.rune_cost.clone()),
            deck_eligible: Some(row.deck_eligible),
            card_id: row.card_id.clone(),
            name: row.name.clone(),
            cost: row.cost,
            dbf_id,
            count: 1,
            card_class: row.card_class.clone(),
            rarity: row.rarity.clone(),
            classes: row.classes.clone(),
            standard_legal: row.standard_legal,
        })
    }

    /// `decode-deck` 的一张牌 → 草稿行。
    ///
    /// 卡库缺这张时 cardId 回退为 dbfId 的十进制串、卡名回退为 `#dbfId`；稀有度 / 职业为空串时视同缺省。
    #[must_use]
    pub fn from_decoded(card: &DecodedDeckCard) -> Self {
        let dbf_id = card.dbf_id;
        Self {
            construction: card.construction.clone(),
            card_type: card.card_type.clone(),
            rune_cost: card.rune_cost.clone(),
            deck_eligible: card.deck_eligible,
            card_id: if card.card_id.is_empty() {
                dbf_id.to_string()
            } else {
                card.card_id.clone()
            },
            name: if card.name.is_empty() {
                format!("#{dbf_id}")
            } else {
                card.name.clone()
            },
            cost: card.cost,
            dbf_id,
            count: card.count,
            card_class: card.card_class.clone().filter(|k| !k.is_empty()),
            rarity: card.rarity.clone().filter(|r| !r.is_empty()),
            classes: card.classes.clone().filter(|v| !v.is_empty()),
            standard_legal: card.standard_legal,
        }
    }
}

/// 草稿合法性问题。
///
/// 前五个挡编码（[`DraftProblem::blocks_encoding`]），其余保留可编码草稿并说明游戏规则问题。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DraftProblem {
    /// 草稿为空
    Empty,
    /// 没选职业
    NoClass,
    /// 总量超过 [`DECK_MAX_SIZE`]
    TooMany,
    /// 卡种超过 [`ENCODE_MAX_KINDS`]
    TooManyKinds,
    /// 某种牌份数不在 1..=[`ENCODE_MAX_COPIES`]，或 dbfId 不是正数
    BadCount,
    /// 有非中立牌不属于所选职业
    ClassConflict,
    /// 非空但不满足当前主牌的 30/40 张要求
    Incomplete,
    /// 同一 dbfId 聚合后超过已知稀有度的副本上限。
    CopiesExceeded,
    /// 两种不同的黑暗帝国上古之神出现在同一个构筑草稿中。
    OldGodLimit,
    /// 已知不属于所选格式的卡牌。
    FormatConflict,
    /// 三种符文分别取全副牌最高需求后，总数超过三个符文槽。
    RuneConflict,
    /// 初始英雄、英雄技能或其他不可收藏衍生物不能直接放入构筑主牌。
    NotCollectible,
    /// 备牌区模块不完整或不符合对应主牌的组合规则；仍允许保存草稿。
    SideboardIncomplete,
    /// 缺少完整规则或事实，不能宣称通过全部游戏规则。
    UncheckedRules,
}

impl DraftProblem {
    /// 线上字面量（`'empty'` / `'noClass'` / …），对照与诊断用。
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Empty => "empty",
            Self::NoClass => "noClass",
            Self::TooMany => "tooMany",
            Self::TooManyKinds => "tooManyKinds",
            Self::BadCount => "badCount",
            Self::ClassConflict => "classConflict",
            Self::Incomplete => "incomplete",
            Self::CopiesExceeded => "copiesExceeded",
            Self::OldGodLimit => "oldGodLimit",
            Self::FormatConflict => "formatConflict",
            Self::RuneConflict => "runeConflict",
            Self::NotCollectible => "notCollectible",
            Self::SideboardIncomplete => "sideboardIncomplete",
            Self::UncheckedRules => "uncheckedRules",
        }
    }

    /// 这条问题会不会挡住编码。
    #[must_use]
    pub fn blocks_encoding(self) -> bool {
        matches!(
            self,
            Self::Empty | Self::NoClass | Self::TooMany | Self::TooManyKinds | Self::BadCount
        )
    }
}

/// 编码前本地预检的结论（[`DraftProblem`] 前五种里除 `NoClass` 外的四种）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EncodeProblem {
    /// 草稿为空
    Empty,
    /// 总量超过 [`DECK_MAX_SIZE`]
    TooMany,
    /// 卡种超过 [`ENCODE_MAX_KINDS`]
    TooManyKinds,
    /// 份数或 dbfId 不合法
    BadCount,
}

impl From<EncodeProblem> for DraftProblem {
    fn from(p: EncodeProblem) -> Self {
        match p {
            EncodeProblem::Empty => Self::Empty,
            EncodeProblem::TooMany => Self::TooMany,
            EncodeProblem::TooManyKinds => Self::TooManyKinds,
            EncodeProblem::BadCount => Self::BadCount,
        }
    }
}

/// 再加一张的结论。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AddVerdict {
    /// 可以加
    Ok,
    /// 这张已达份数上限（传说 1、其余 2）
    Copies,
    /// 草稿已有另一张黑暗帝国上古之神。
    OldGodLimit,
    /// 总量已满 [`DECK_MAX_SIZE`]
    Full,
}

impl AddVerdict {
    /// 拒绝时 `#builder-msg` 的文案键（err 色）：`Full` 为 `builder.full`（变量 `cap` = [`DECK_MAX_SIZE`]），
    /// `Copies` 为 `builder.copiesCap`；`Ok` 无文案。
    #[must_use]
    pub fn i18n_key(self) -> Option<&'static str> {
        match self {
            Self::Ok => None,
            Self::Copies => Some("builder.copiesCap"),
            Self::OldGodLimit => Some("builder.oldGodLimit"),
            Self::Full => Some("builder.full"),
        }
    }
}

/// 点「编码 / 保存 / 复制」时被本地拦下的原因。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EncodeGate {
    /// 没选职业（优先级最高：空草稿且没选职业时也报这个）
    NeedClass,
    /// 草稿为空
    NeedCards,
    /// 总量或卡种超限
    TooMany,
    /// 其余挡编码的问题（份数 / dbfId 不合法）
    EncodeFail,
}

impl EncodeGate {
    /// `#builder-msg` 的文案键（err 色）。`TooMany` 的 `builder.tooMany` 带变量 `cap` = [`DECK_MAX_SIZE`]。
    #[must_use]
    pub fn i18n_key(self) -> &'static str {
        match self {
            Self::NeedClass => "builder.needClass",
            Self::NeedCards => "builder.needCards",
            Self::TooMany => "builder.tooMany",
            Self::EncodeFail => "builder.encodeFail",
        }
    }
}

/// 草稿总张数（饱和加，异常份数不 panic）。
#[must_use]
pub fn draft_total(cards: &[DraftCard]) -> i64 {
    cards.iter().fold(0_i64, |s, c| s.saturating_add(c.count))
}

/// 单种份数上限：传说 1 张，其余 2 张（稀有度不分大小写，缺省按非传说）。
#[must_use]
pub fn max_copies(rarity: Option<&str>) -> i64 {
    if rarity.is_some_and(|r| r.to_uppercase() == LEGENDARY) {
        1
    } else {
        2
    }
}

/// 主牌目标张数。雷纳索尔本体及核心重印均要求 40 张，不按当前张数猜扩容。
/// 来源：官方卡牌 79767 / 30.6 核心回归公告（24145858）；备牌中的雷纳索尔不改变主牌张数。
#[must_use]
pub fn cap_for(cards: &[DraftCard]) -> i64 {
    if cards.iter().any(|c| {
        c.count > 0
            && (matches!(c.card_id.as_str(), "REV_018" | "CORE_REV_018")
                || matches!(c.dbf_id, 79767 | 111689))
    }) {
        DECK_MAX_SIZE
    } else {
        DECK_STANDARD_SIZE
    }
}

/// 每张牌的符文是准入需求，不按副本数相加；同色取最大值，再检查三个槽是否够用。
/// 来源：官方 Death Knight Deep Dive（23852696）。
#[must_use]
pub fn draft_runes(cards: &[DraftCard]) -> DeckRunes {
    let mut runes = DeckRunes::default();
    for c in cards.iter().filter(|c| c.count > 0) {
        if let Some(r) = &c.rune_cost {
            runes.blood = runes.blood.max(r.blood);
            runes.frost = runes.frost.max(r.frost);
            runes.unholy = runes.unholy.max(r.unholy);
        }
    }
    runes
}

fn matches_dbf_or_reprint(existing: &DraftCard, dbf_id: i64) -> bool {
    existing.dbf_id == dbf_id
        || existing
            .construction
            .as_ref()
            .is_some_and(|c| c.copy_of_card_ids.contains(&dbf_id))
}

/// 按完整候选卡（含其 `copyOfCardIds` 对称重印集）判定再加一张能否放进草稿。
#[must_use]
pub fn can_add_card(cards: &[DraftCard], candidate: &DraftCard) -> AddVerdict {
    if draft_total(cards) >= DECK_MAX_SIZE {
        return AddVerdict::Full;
    }
    let rarity = known_rarity(candidate.dbf_id, candidate.rarity.as_deref());
    let at_cap = cards
        .iter()
        .filter(|c| c.count > 0 && same_deck_card(c, candidate))
        .fold(0_i64, |total, c| total.saturating_add(c.count))
        >= max_copies(rarity);
    if at_cap {
        AddVerdict::Copies
    } else if is_black_empire_old_god(candidate.dbf_id)
        && main_old_gods(cards).any(|id| id != candidate.dbf_id)
    {
        AddVerdict::OldGodLimit
    } else {
        AddVerdict::Ok
    }
}

/// 再加一张 `dbf_id` 能否放进草稿。
///
/// 依次检查总量、同卡（含已知重印）份数，再检查是否已有另一张黑暗帝国上古之神。
/// `rarity` 取候选牌（搜索结果行）的稀有度。
#[must_use]
pub fn can_add(cards: &[DraftCard], dbf_id: i64, rarity: Option<&str>) -> AddVerdict {
    if draft_total(cards) >= DECK_MAX_SIZE {
        return AddVerdict::Full;
    }
    let at_cap = cards
        .iter()
        .filter(|c| c.count > 0 && matches_dbf_or_reprint(c, dbf_id))
        .fold(0_i64, |total, c| total.saturating_add(c.count))
        >= max_copies(known_rarity(dbf_id, rarity));
    if at_cap {
        AddVerdict::Copies
    } else if is_black_empire_old_god(dbf_id) && main_old_gods(cards).any(|id| id != dbf_id) {
        AddVerdict::OldGodLimit
    } else {
        AddVerdict::Ok
    }
}

/// 编码前本地预检：与 `encode-deck` 入参校验的拒绝条件一致，另加总量上限，
/// 避免生成非法卡组码。检查顺序：空 → 卡种 → 逐张份数 / dbfId → 总量。
#[must_use]
pub fn encode_problem(cards: &[DraftCard]) -> Option<EncodeProblem> {
    if cards.is_empty() {
        return Some(EncodeProblem::Empty);
    }
    if cards.len() > ENCODE_MAX_KINDS {
        return Some(EncodeProblem::TooManyKinds);
    }
    let bad = cards
        .iter()
        .any(|c| !(1..=ENCODE_MAX_COPIES).contains(&c.count) || c.dbf_id <= 0);
    if bad {
        return Some(EncodeProblem::BadCount);
    }
    if draft_total(cards) > DECK_MAX_SIZE {
        return Some(EncodeProblem::TooMany);
    }
    None
}

/// 有没有非中立牌不属于所选职业。没选职业时不算冲突。
///
/// 牌的职业集合 = 非空的 `classes`（多职业牌），否则 `card_class`（与宿主搜卡
/// `search_collectible` 的职业命中同口径——双职业牌按 `classes` 搜得到，此前却按单值 `cardClass` 判冲突，
/// 卡库快照里 116 张可收藏双职业牌受影响）。集合里任一职业等于所选职业或中立即不冲突；集合为空（卡库查不到 /
/// 职业为空串）也不冲突。比较不分大小写。
fn class_conflict(cards: &[DraftCard], klass: &str) -> bool {
    let want = klass.trim().to_uppercase();
    if want.is_empty() {
        return false;
    }
    cards.iter().any(|c| card_class_conflicts(c, &want))
}

/// 单张牌是否与所选职业 `want`（已去空白、转大写、非空）冲突，口径见 [`class_conflict`]。
fn card_class_conflicts(card: &DraftCard, want: &str) -> bool {
    let multi: Vec<&str> = card
        .classes
        .iter()
        .flatten()
        .map(String::as_str)
        .filter(|k| !k.is_empty())
        .collect();
    let have: Vec<&str> = if multi.is_empty() {
        card.card_class
            .as_deref()
            .filter(|k| !k.is_empty())
            .into_iter()
            .collect()
    } else {
        multi
    };
    !have.is_empty()
        && !have.iter().any(|k| {
            let k = k.to_uppercase();
            k == want || k == NEUTRAL_CLASS
        })
}

/// 草稿的全部问题：编码成功 ≠ 合法卡组，两者分开判。
///
/// 顺序固定：`NoClass`（职业去空白后为空）→ 编码预检的那一条（[`encode_problem`]）→ `ClassConflict` →
/// `Incomplete`（不满足当前 30/40 张要求）→ 副本问题 → 符文/可收藏限制 → 尚未检查的规则。
#[must_use]
pub fn draft_problems(cards: &[DraftCard], klass: &str) -> Vec<DraftProblem> {
    let mut problems = Vec::new();
    if klass.trim().is_empty() {
        problems.push(DraftProblem::NoClass);
    }
    if let Some(p) = encode_problem(cards) {
        problems.push(p.into());
    }
    if class_conflict(cards, klass) {
        problems.push(DraftProblem::ClassConflict);
    }
    if draft_total(cards) > 0 && draft_total(cards) != cap_for(cards) {
        problems.push(DraftProblem::Incomplete);
    }
    // 草稿至多几十张，直接合计同卡各行；不为 UI 的小表引入另一种有序树实例。
    if cards.iter().any(|c| {
        known_rarity(c.dbf_id, c.rarity.as_deref()).is_some_and(|r| {
            ["FREE", "COMMON", "RARE", "EPIC", "LEGENDARY"]
                .contains(&r.to_ascii_uppercase().as_str())
                && cards
                    .iter()
                    .filter(|other| same_deck_card(other, c))
                    .fold(0_i64, |total, other| total.saturating_add(other.count))
                    > max_copies(Some(r))
        })
    }) {
        problems.push(DraftProblem::CopiesExceeded);
    }
    let runes = draft_runes(cards);
    if klass.trim().eq_ignore_ascii_case("DEATHKNIGHT")
        && runes
            .blood
            .saturating_add(runes.frost)
            .saturating_add(runes.unholy)
            > 3
    {
        problems.push(DraftProblem::RuneConflict);
    }
    if cards
        .iter()
        .any(|c| c.count > 0 && c.deck_eligible == Some(false))
    {
        problems.push(DraftProblem::NotCollectible);
    }
    // 特殊副本、禁用卡与主备牌限制尚未完整覆盖；基础检查通过不宣称全部游戏规则已通过。
    problems.push(DraftProblem::UncheckedRules);
    problems
}

/// 带格式事实的组卡器校验。底层编解码仍按协议处理，不受 UI 支持范围限制。
#[must_use]
pub fn draft_problems_for_format(
    cards: &[DraftCard],
    klass: &str,
    format: i64,
) -> Vec<DraftProblem> {
    draft_problems_with_sideboards(cards, &[], &[], klass, format)
}

/// 带备牌区与格式事实的组卡器校验。
#[must_use]
pub fn draft_problems_with_sideboards(
    cards: &[DraftCard],
    sideboards: &[crate::ipc::DeckSideboardCard],
    details: &[DraftCard],
    klass: &str,
    format: i64,
) -> Vec<DraftProblem> {
    let mut problems = draft_problems(cards, klass);
    if cards.iter().any(|card| card.has_format_conflict(format)) {
        problems.push(DraftProblem::FormatConflict);
    }
    if !problems.contains(&DraftProblem::CopiesExceeded)
        && cards.iter().any(|c| {
            c.count > 0
                && sideboards::sideboard_copy_issue(cards, sideboards, details, c, None)
                    .is_some_and(|issue| {
                        matches!(
                            issue,
                            SideboardIssue::Copies
                                | SideboardIssue::Exclusive
                                | SideboardIssue::MoveMain
                        )
                    })
        })
    {
        // 主牌+备牌合计超上限（例如每边各放 1 张同名传说）
        let mut idx = problems
            .iter()
            .position(|&p| p == DraftProblem::UncheckedRules)
            .unwrap_or(problems.len());
        idx = idx.min(problems.len());
        problems.insert(idx, DraftProblem::CopiesExceeded);
    }
    if matches!(
        format,
        BUILDER_FORMAT_STANDARD | BUILDER_FORMAT_WILD | BUILDER_FORMAT_ANY
    ) && old_god_limit_exceeded(cards, sideboards)
    {
        problems.push(DraftProblem::OldGodLimit);
    }
    problems
}

/// 能不能编码：没有任何挡编码的问题。
#[must_use]
pub fn can_encode(problems: &[DraftProblem]) -> bool {
    !problems.iter().any(|p| p.blocks_encoding())
}

/// 只有全部规则已验证且无问题才通过；`UncheckedRules` 不能显示绿色完整卡组。
#[must_use]
pub fn is_legal_deck(problems: &[DraftProblem]) -> bool {
    problems.is_empty()
}

/// 编码被本地拦下时报哪条；能编码时 `None`。
///
/// 优先级：没选职业 → 空草稿 → 总量 / 卡种超限 → 其余；输入由 [`draft_problems`] 计算。
#[must_use]
pub fn encode_gate(problems: &[DraftProblem]) -> Option<EncodeGate> {
    if can_encode(problems) {
        return None;
    }
    let has = |p: DraftProblem| problems.contains(&p);
    let gate = if has(DraftProblem::NoClass) {
        EncodeGate::NeedClass
    } else if has(DraftProblem::Empty) {
        EncodeGate::NeedCards
    } else if has(DraftProblem::TooMany) || has(DraftProblem::TooManyKinds) {
        EncodeGate::TooMany
    } else {
        EncodeGate::EncodeFail
    };
    Some(gate)
}

/// 两行草稿的先后：费用升序 → 卡名（`name_cmp` 由调用方注入，见模块头「卡名排序」）。
#[must_use]
pub fn compare_draft_cards(
    a: &DraftCard,
    b: &DraftCard,
    name_cmp: impl FnOnce(&str, &str) -> Ordering,
) -> Ordering {
    a.cost
        .cmp(&b.cost)
        .then_with(|| name_cmp(a.name.as_str(), b.name.as_str()))
}

/// 草稿按 [`compare_draft_cards`] 稳定排序。
/// 费用、卡名都相同的行保持原序。组卡草稿很小，二分插入避免在 WASM 中单态化整套稳定排序引擎，
/// 并将跨 JS 卡名比较次数限制在 O(n log n)。
///
/// 比较口径统一由 [`compare_draft_cards`] 提供。
pub fn sort_draft(cards: &mut [DraftCard], mut name_cmp: impl FnMut(&str, &str) -> Ordering) {
    for i in 1..cards.len() {
        let at = cards[..i].partition_point(|card| {
            compare_draft_cards(card, &cards[i], &mut name_cmp) != Ordering::Greater
        });
        for j in (at..i).rev() {
            cards.swap(j, j + 1);
        }
    }
}

/// 点搜索结果行把 `card` 加一张进草稿。
///
/// 先按 [`can_add`] 判定，拒绝时草稿不动、原样回结论（提示见 [`AddVerdict::i18n_key`]）。放得下时，
/// 草稿里已有同 dbfId 的行就份数加一（不超过 [`max_copies`]），否则**追加到末尾**、份数记 1。加牌不重排，
/// 只有载入卡组码时才排序。
pub fn add_one(cards: &mut Vec<DraftCard>, card: &DraftCard) -> AddVerdict {
    let verdict = can_add_card(cards, card);
    if verdict != AddVerdict::Ok {
        return verdict;
    }
    let rarity = known_rarity(card.dbf_id, card.rarity.as_deref());
    let cap = max_copies(rarity);
    if let Some(exist) = cards.iter_mut().find(|c| c.dbf_id == card.dbf_id) {
        exist.count = cap.min(exist.count.saturating_add(1));
    } else {
        cards.push(DraftCard {
            count: 1,
            ..card.clone()
        });
    }
    AddVerdict::Ok
}

/// 草稿行「−」：第一条同 dbfId 的行份数减一，减到 0 就删掉这一行。
/// 草稿里没有这张时回 `false`、草稿不动。
pub fn remove_one(cards: &mut Vec<DraftCard>, dbf_id: i64) -> bool {
    let Some(i) = cards.iter().position(|c| c.dbf_id == dbf_id) else {
        return false;
    };
    let left = cards[i].count.saturating_sub(1);
    if left <= 0 {
        cards.remove(i);
    } else {
        cards[i].count = left;
    }
    true
}

/// 载入卡组码：`decode-deck` 的牌 → 按 [`sort_draft`] 排好的新草稿（与宿主给的顺序无关）。职业只在 [`is_builder_class`] 时才改下拉、格式照回包，这两步在调用方。
#[must_use]
pub fn draft_from_decoded(
    cards: &[DecodedDeckCard],
    name_cmp: impl FnMut(&str, &str) -> Ordering,
) -> Vec<DraftCard> {
    let mut draft: Vec<DraftCard> = cards.iter().map(DraftCard::from_decoded).collect();
    sort_draft(&mut draft, name_cmp);
    draft
}

/// 搜索起查门槛：去空白后的关键词至少 2 个 UTF-16 码元，或已选职业。
/// 不满足时清空结果区、不发 `search-cards`。
#[must_use]
pub fn search_query_ready(query: &str, card_class: &str) -> bool {
    query.trim().encode_utf16().count() >= 2 || !card_class.is_empty()
}

/// 「标准过滤表可能过期」提示是否显示。
///
/// 只在格式为标准且卡牌库赛季哨兵降级（`AppState.hs.cardSetsDegraded` 为 `true`）时显示；狂野下全部可见，
/// 无需提示。
#[must_use]
pub fn standard_sets_stale_visible(format: i64, card_sets_degraded: Option<bool>) -> bool {
    format == BUILDER_FORMAT_STANDARD && card_sets_degraded == Some(true)
}

/// 法力曲线分桶：0–6 各一桶，7+ 进索引 7；非法或负费按 0。
///
/// 宿主卡组分析与竞技场已选牌曲线（`hm_data::cards::analysis`）用的也是这一份。
#[must_use]
pub fn mana_curve_bucket(cost: f64) -> usize {
    if !cost.is_finite() || cost < 0.0 {
        return 0;
    }
    (cost.floor() as i64).clamp(0, 7) as usize
}

/// 草稿的 0–7+ 八档法力曲线：每种牌按份数计入，份数 ≤0 的行不计。
#[must_use]
pub fn draft_curve(cards: &[DraftCard]) -> [i64; 8] {
    let mut curve = [0_i64; 8];
    for c in cards {
        let bucket = mana_curve_bucket(c.cost as f64);
        curve[bucket] = curve[bucket].saturating_add(c.count.max(0));
    }
    curve
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 只带 dbfId / 份数的草稿行。
    fn card(dbf_id: i64, count: i64) -> DraftCard {
        DraftCard {
            standard_legal: None,
            dbf_id,
            count,
            ..DraftCard::default()
        }
    }

    fn named(name: &str, cost: i64) -> DraftCard {
        DraftCard {
            standard_legal: None,
            name: name.to_string(),
            cost,
            ..DraftCard::default()
        }
    }

    fn names(cards: &[DraftCard]) -> Vec<&str> {
        cards.iter().map(|c| c.name.as_str()).collect()
    }

    /// 单卡份数限制与 40 张总量硬上限。
    #[test]
    fn copies_cap_and_forty_card_hard_limit() {
        assert_eq!(max_copies(Some("LEGENDARY")), 1);
        assert_eq!(max_copies(Some("epic")), 2);
        assert_eq!(max_copies(None), 2);
        let cards = [card(1, 2), card(2, 1)];
        assert_eq!(can_add(&cards, 1, Some("COMMON")), AddVerdict::Copies);
        assert_eq!(can_add(&cards, 2, Some("LEGENDARY")), AddVerdict::Copies);
        assert_eq!(can_add(&cards, 2, Some("COMMON")), AddVerdict::Ok);
        assert_eq!(can_add(&cards, 3, None), AddVerdict::Ok);
        let full: Vec<DraftCard> = (1..=DECK_MAX_SIZE / 2).map(|i| card(i, 2)).collect();
        assert_eq!(draft_total(&full), DECK_MAX_SIZE);
        assert_eq!(can_add(&full, 999, None), AddVerdict::Full);
        assert_eq!(cap_for(&[]), DECK_STANDARD_SIZE);
        assert_eq!(cap_for(&full), DECK_STANDARD_SIZE);
        assert_eq!(cap_for(&[card(79767, 1)]), DECK_MAX_SIZE);
        assert_eq!(
            can_add(&[card(1, 1), card(1, 1)], 1, None),
            AddVerdict::Copies
        );
    }

    /// 稀有度比较不分大小写；空串按非传说。
    #[test]
    fn legendary_check_ignores_case() {
        assert_eq!(max_copies(Some("legendary")), 1);
        assert_eq!(max_copies(Some("Legendary")), 1);
        assert_eq!(max_copies(Some("")), 2);
        assert_eq!(max_copies(Some("RARE")), 2);
    }

    /// 编码预检拒绝空草稿、非法张数、过多卡种与总量超限。
    #[test]
    fn encode_problem_rejects_like_encode_deck_plus_total_cap() {
        assert_eq!(encode_problem(&[]), Some(EncodeProblem::Empty));
        let ok: Vec<DraftCard> = (1..=15).map(|i| card(i, 2)).collect();
        assert_eq!(encode_problem(&ok), None);
        // 41 张（21 种 ×2 − 1）：卡组码本身可编码，组卡器按总量上限拒绝
        let over: Vec<DraftCard> = (1..=21)
            .map(|i| card(i, if i == 21 { 1 } else { 2 }))
            .collect();
        assert_eq!(draft_total(&over), 41);
        assert_eq!(encode_problem(&over), Some(EncodeProblem::TooMany));
        // 卡组码层面非法的形状，本地预检同样拒绝
        assert_eq!(encode_problem(&[card(1, 0)]), Some(EncodeProblem::BadCount));
        assert_eq!(
            encode_problem(&[card(1, 41)]),
            Some(EncodeProblem::BadCount)
        );
        assert_eq!(encode_problem(&[card(0, 1)]), Some(EncodeProblem::BadCount));
        let kinds: Vec<DraftCard> = (1..=121).map(|i| card(i, 1)).collect();
        assert_eq!(encode_problem(&kinds), Some(EncodeProblem::TooManyKinds));
    }

    /// 边界：恰好 40 张、单种恰好 40 张都放行（上限是闭区间）；120 种放过卡种检查、再按总量拒绝。
    #[test]
    fn encode_limits_are_inclusive() {
        let forty: Vec<DraftCard> = (1..=20).map(|i| card(i, 2)).collect();
        assert_eq!(encode_problem(&forty), None);
        assert_eq!(encode_problem(&[card(7, ENCODE_MAX_COPIES)]), None);
        let kinds: Vec<DraftCard> = (1..=120).map(|i| card(i, 1)).collect();
        assert_eq!(encode_problem(&kinds), Some(EncodeProblem::TooMany));
        assert_eq!(
            encode_problem(&[card(-3, 1)]),
            Some(EncodeProblem::BadCount)
        );
    }

    /// 职业冲突与未完成草稿可编码，但不能视为合法卡组。
    #[test]
    fn class_conflict_and_incomplete_are_encodable_but_not_legal() {
        let draft = [DraftCard {
            standard_legal: None,
            card_class: Some("MAGE".to_string()),
            ..card(1, 2)
        }];
        let problems = draft_problems(&draft, "WARRIOR");
        assert!(problems.contains(&DraftProblem::ClassConflict));
        assert!(problems.contains(&DraftProblem::Incomplete));
        assert!(can_encode(&problems));
        assert!(!is_legal_deck(&problems));
        // 问题顺序固定为 noClass → 预检
        assert_eq!(
            draft_problems(&[], ""),
            [
                DraftProblem::NoClass,
                DraftProblem::Empty,
                DraftProblem::UncheckedRules
            ]
        );
        assert!(!can_encode(&[DraftProblem::Empty, DraftProblem::NoClass]));
    }

    /// 合法卡组与问题顺序：中立 / 同职业不冲突、职业比较不分大小写、仅空白的职业算没选。
    #[test]
    fn draft_problems_order_and_legal_deck() {
        let mut legal: Vec<DraftCard> = (1..=15).map(|i| card(i, 2)).collect();
        legal[0].card_class = Some("NEUTRAL".to_string());
        legal[1].card_class = Some("mage".to_string());
        assert_eq!(draft_total(&legal), DECK_STANDARD_SIZE);
        let problems = draft_problems(&legal, "MAGE");
        assert!(!is_legal_deck(&problems), "部分规则未校验：{problems:?}");
        assert_eq!(
            draft_problems(&legal, " mage "),
            [DraftProblem::UncheckedRules]
        );

        let blank = draft_problems(&legal, "   ");
        assert_eq!(blank, [DraftProblem::NoClass, DraftProblem::UncheckedRules]);
        assert!(!can_encode(&blank));

        let mut wrong = legal.clone();
        wrong[2].card_class = Some("ROGUE".to_string());
        wrong.push(card(99, 1));
        let problems = draft_problems(&wrong, "MAGE");
        assert_eq!(
            problems,
            [
                DraftProblem::ClassConflict,
                DraftProblem::Incomplete,
                DraftProblem::UncheckedRules
            ]
        );
        assert!(can_encode(&problems));

        let short = [DraftCard {
            standard_legal: None,
            card_class: Some("ROGUE".to_string()),
            ..card(1, 0)
        }];
        assert_eq!(
            draft_problems(&short, ""),
            [
                DraftProblem::NoClass,
                DraftProblem::BadCount,
                DraftProblem::UncheckedRules
            ],
            "没选职业时不判职业冲突；0 张不算未完成"
        );
    }

    /// 双职业牌（卡库 `classes`）任一职业命中即不冲突——此前只看单值 `cardClass`，
    /// 选死亡骑士搜到的 Mismatched Fossils（HUNTER / [DEATHKNIGHT, HUNTER]）一加进草稿就报职业冲突，编码后给
    /// `builder.encodedDraft` 而不是 `builder.encoded`。多职业列表为空时按单值职业；比较不分大小写。
    #[test]
    fn multi_class_cards_conflict_only_when_no_class_matches() {
        let fossils = |count: i64| DraftCard {
            standard_legal: None,
            card_class: Some("HUNTER".to_string()),
            classes: Some(vec!["DEATHKNIGHT".to_string(), "HUNTER".to_string()]),
            ..card(1, count)
        };
        let filler = card(2, 28);
        let deck = [fossils(2), filler.clone()];
        assert!(
            !class_conflict(&deck, "DEATHKNIGHT"),
            "{:?}",
            draft_problems(&deck, "DEATHKNIGHT")
        );
        assert!(!class_conflict(&deck, "hunter"));
        assert_eq!(
            draft_problems(&deck, "MAGE"),
            [DraftProblem::ClassConflict, DraftProblem::UncheckedRules],
            "两个职业都不是所选职业：照旧冲突"
        );
        // 多职业列表大小写不敏感、空串项忽略
        let lower = [
            DraftCard {
                standard_legal: None,
                card_class: Some("HUNTER".to_string()),
                classes: Some(vec![
                    String::new(),
                    "mage".to_string(),
                    "hunter".to_string(),
                ]),
                ..card(1, 2)
            },
            filler.clone(),
        ];
        assert!(!class_conflict(&lower, " Mage "));
        // 空列表 = 没有多职业信息：回到单值职业
        let empty_list = [
            DraftCard {
                standard_legal: None,
                card_class: Some("ROGUE".to_string()),
                classes: Some(Vec::new()),
                ..card(1, 2)
            },
            filler.clone(),
        ];
        assert_eq!(
            draft_problems(&empty_list, "MAGE"),
            [DraftProblem::ClassConflict, DraftProblem::UncheckedRules]
        );
        // 列表里带中立：不冲突（与单值中立同口径）
        let neutral_listed = [
            DraftCard {
                standard_legal: None,
                classes: Some(vec!["NEUTRAL".to_string()]),
                ..card(1, 2)
            },
            filler,
        ];
        assert!(!class_conflict(&neutral_listed, "PRIEST"));

        // 搜索行 / 卡组码解码行 → 草稿行：多职业原样带上（解码行的空列表视同缺省）
        let row = SearchCardRow {
            standard_legal: None,
            deck_eligible: true,
            card_id: "TST_DUAL".to_string(),
            name: "错配化石".to_string(),
            cost: 2,
            dbf_id: Some(1),
            card_class: Some("HUNTER".to_string()),
            classes: Some(vec!["DEATHKNIGHT".to_string(), "HUNTER".to_string()]),
            ..SearchCardRow::default()
        };
        let from_row = DraftCard::from_search_row(&row).expect("有 dbfId");
        assert_eq!(from_row.classes, row.classes);
        let mut draft = vec![card(2, 28)];
        assert_eq!(add_one(&mut draft, &from_row), AddVerdict::Ok);
        assert_eq!(add_one(&mut draft, &from_row), AddVerdict::Ok);
        assert!(!class_conflict(&draft, "DEATHKNIGHT"));
        let decoded = DraftCard::from_decoded(&DecodedDeckCard {
            standard_legal: None,
            dbf_id: 1,
            count: 2,
            card_class: Some("HUNTER".to_string()),
            classes: Some(vec!["DEATHKNIGHT".to_string(), "HUNTER".to_string()]),
            ..DecodedDeckCard::default()
        });
        assert_eq!(decoded.classes, row.classes);
        let no_list = DraftCard::from_decoded(&DecodedDeckCard {
            standard_legal: None,
            dbf_id: 1,
            count: 1,
            classes: Some(Vec::new()),
            ..DecodedDeckCard::default()
        });
        assert_eq!(no_list.classes, None);
    }

    #[test]
    fn problem_literals_match_ts() {
        let all = [
            DraftProblem::Empty,
            DraftProblem::NoClass,
            DraftProblem::TooMany,
            DraftProblem::TooManyKinds,
            DraftProblem::BadCount,
            DraftProblem::ClassConflict,
            DraftProblem::Incomplete,
        ];
        let lits: Vec<&str> = all.iter().map(|p| p.as_str()).collect();
        assert_eq!(
            lits,
            [
                "empty",
                "noClass",
                "tooMany",
                "tooManyKinds",
                "badCount",
                "classConflict",
                "incomplete"
            ]
        );
        let blocking: Vec<&str> = all
            .iter()
            .filter(|p| p.blocks_encoding())
            .map(|p| p.as_str())
            .collect();
        assert_eq!(
            blocking,
            ["empty", "noClass", "tooMany", "tooManyKinds", "badCount"]
        );
        let from_encode: Vec<DraftProblem> = [
            EncodeProblem::Empty,
            EncodeProblem::TooMany,
            EncodeProblem::TooManyKinds,
            EncodeProblem::BadCount,
        ]
        .into_iter()
        .map(DraftProblem::from)
        .collect();
        assert!(from_encode.iter().all(|p| p.blocks_encoding()));
    }

    /// 费用是第一键，同费交给注入的卡名比较器，稳定排序。真实 ICU 口径的期望顺序在
    /// hm-core `collate::tests::builder_draft_sort_follows_card_name_collation`（本 crate 不带 ICU）。
    #[test]
    fn draft_sort_is_cost_first_then_injected_name_order() {
        let mut cards = [named("b", 2), named("Zap", 1), named("a", 2), named("c", 0)];
        sort_draft(&mut cards, |a, b| a.cmp(b));
        assert_eq!(names(&cards), ["c", "Zap", "a", "b"]);
        // 倒序比较器：同费段整体反过来，费用仍升序
        sort_draft(&mut cards, |a, b| b.cmp(a));
        assert_eq!(names(&cards), ["c", "Zap", "b", "a"]);
        // 稳定：比较器说相等时保持原序
        let mut ties = [named("x", 1), named("y", 1), named("z", 0)];
        sort_draft(&mut ties, |_, _| Ordering::Equal);
        assert_eq!(names(&ties), ["z", "x", "y"]);
        // 多个长度、重复键与反序输入逐项对照标准库的稳定排序，dbfId 锁住同键原序。
        for n in [0, 1, 29, 40, 80, 257] {
            let mut input: Vec<_> = (0..n)
                .rev()
                .map(|i| DraftCard {
                    dbf_id: i,
                    ..named(&format!("card{}", i % 5), i % 7)
                })
                .collect();
            let mut expected = input.clone();
            expected.sort_by(|a, b| compare_draft_cards(a, b, str::cmp));
            sort_draft(&mut input, str::cmp);
            assert_eq!(input, expected);
        }
        assert_eq!(
            compare_draft_cards(&named("a", 3), &named("b", 2), |a, b| a.cmp(b)),
            Ordering::Greater
        );
        assert_eq!(
            compare_draft_cards(&named("a", 2), &named("b", 2), |a, b| a.cmp(b)),
            Ordering::Less
        );
    }

    /// 标准过期提示只在标准格式且赛季哨兵降级时出现。
    #[test]
    fn standard_stale_hint_only_for_standard_and_degraded() {
        assert!(standard_sets_stale_visible(
            BUILDER_FORMAT_STANDARD,
            Some(true)
        ));
        assert!(!standard_sets_stale_visible(
            BUILDER_FORMAT_STANDARD,
            Some(false)
        ));
        assert!(!standard_sets_stale_visible(BUILDER_FORMAT_STANDARD, None));
        assert!(!standard_sets_stale_visible(
            BUILDER_FORMAT_WILD,
            Some(true)
        ));
        assert!(standard_sets_stale_visible(2, Some(true)));
    }

    /// 法力曲线八档与已选牌汇总；草稿按份数展开计入。
    #[test]
    fn mana_curve_buckets_and_draft_curve() {
        assert_eq!(mana_curve_bucket(f64::NAN), 0, "非法费用按 0");
        assert_eq!(mana_curve_bucket(f64::INFINITY), 0);
        assert_eq!(mana_curve_bucket(-3.0), 0);
        assert_eq!(mana_curve_bucket(7.5), 7);
        assert_eq!(mana_curve_bucket(6.9), 6);
        let picks = [0, 1, 1, 6, 7, 25, -1].map(|cost| DraftCard {
            standard_legal: None,
            cost,
            count: 1,
            ..DraftCard::default()
        });
        assert_eq!(draft_curve(&picks), [2, 2, 0, 0, 0, 0, 1, 2]);
        assert_eq!(draft_curve(&[]), [0; 8]);
        let expanded = [
            DraftCard {
                standard_legal: None,
                cost: 3,
                ..card(1, 2)
            },
            DraftCard {
                standard_legal: None,
                cost: 9,
                ..card(2, 1)
            },
            DraftCard {
                standard_legal: None,
                cost: 3,
                ..card(3, -1)
            },
        ];
        assert_eq!(draft_curve(&expanded), [0, 0, 0, 2, 0, 0, 0, 1]);
    }

    #[test]
    fn builder_classes_are_the_eleven_heroes() {
        assert!(is_builder_class("MAGE"));
        assert!(is_builder_class("DEATHKNIGHT"));
        assert!(!is_builder_class("mage"), "与 TS includes 相同，大小写敏感");
        assert!(!is_builder_class(NEUTRAL_CLASS));
        assert!(!is_builder_class(""));
        for klass in BUILDER_CLASSES {
            assert!(is_builder_class(klass), "{klass}");
            assert_eq!(klass, klass.to_uppercase(), "职业名一律大写");
        }
    }

    /// 载入卡组码后按费用排序；卡库没有明细时按 dbfId 建行。
    #[test]
    fn decoded_cards_become_a_sorted_draft_with_fallbacks() {
        let decoded = [
            DecodedDeckCard {
                standard_legal: None,
                dbf_id: 2,
                count: 2,
                card_id: "EX1_002".to_string(),
                name: "雪崩".to_string(),
                cost: 3,
                ..DecodedDeckCard::default()
            },
            DecodedDeckCard {
                standard_legal: None,
                dbf_id: 1,
                count: 1,
                card_id: "EX1_001".to_string(),
                name: "寒冰箭".to_string(),
                cost: 1,
                rarity: Some("COMMON".to_string()),
                ..DecodedDeckCard::default()
            },
        ];
        let draft = draft_from_decoded(&decoded, |a, b| a.cmp(b));
        assert_eq!(names(&draft), ["寒冰箭", "雪崩"], "按费用升序");
        assert_eq!(draft[0].rarity.as_deref(), Some("COMMON"));
        assert_eq!(draft[1].count, 2);

        let missing = DraftCard::from_decoded(&DecodedDeckCard {
            standard_legal: None,
            dbf_id: 12345,
            count: 2,
            rarity: Some(String::new()),
            card_class: Some(String::new()),
            ..DecodedDeckCard::default()
        });
        assert_eq!(missing.name, "#12345", "与 Rust 卡组 VM 的回退名同口径");
        assert_eq!(missing.card_id, "12345");
        assert_eq!(missing.rarity, None);
        assert_eq!(missing.card_class, None);
    }

    /// 搜索结果行 → 草稿：没有 dbfId 的行跳过；加牌合并同 dbfId、追加不重排、带上稀有度。
    #[test]
    fn add_and_remove_follow_the_builder_flow() {
        let row = |dbf: Option<i64>, rarity: Option<&str>| SearchCardRow {
            construction: None,
            rune_cost: DeckRunes::default(),
            deck_eligible: true,
            standard_legal: None,
            card_id: "EX1_021".to_string(),
            name: "传说甲".to_string(),
            cost: 5,
            dbf_id: dbf,
            rarity: rarity.map(str::to_string),
            card_class: Some("NEUTRAL".to_string()),
            card_type: None,
            classes: None,
        };
        assert_eq!(DraftCard::from_search_row(&row(None, None)), None);
        assert_eq!(DraftCard::from_search_row(&row(Some(0), None)), None);
        let legend =
            DraftCard::from_search_row(&row(Some(21), Some("LEGENDARY"))).expect("有 dbfId");
        assert_eq!(legend.count, 1);

        let mut draft = vec![DraftCard {
            standard_legal: None,
            cost: 1,
            ..card(9, 1)
        }];
        assert_eq!(add_one(&mut draft, &legend), AddVerdict::Ok);
        assert_eq!(draft.len(), 2);
        assert_eq!(draft[1].dbf_id, 21, "追加到末尾，加牌不重排");
        assert_eq!(draft[1].rarity.as_deref(), Some("LEGENDARY"));
        assert_eq!(add_one(&mut draft, &legend), AddVerdict::Copies);
        assert_eq!(draft[1].count, 1, "拒绝时草稿不动");

        let common = DraftCard {
            standard_legal: None,
            rarity: Some("COMMON".to_string()),
            ..card(9, 1)
        };
        assert_eq!(add_one(&mut draft, &common), AddVerdict::Ok);
        assert_eq!(draft[0].count, 2, "同 dbfId 合并份数");
        assert_eq!(add_one(&mut draft, &common), AddVerdict::Copies);

        let mut full: Vec<DraftCard> = (1..=20).map(|i| card(i, 2)).collect();
        assert_eq!(add_one(&mut full, &legend), AddVerdict::Full);
        assert_eq!(draft_total(&full), DECK_MAX_SIZE);

        assert!(remove_one(&mut draft, 9));
        assert_eq!(draft[0].count, 1);
        assert!(remove_one(&mut draft, 9));
        assert_eq!(draft.len(), 1, "减到 0 删掉这一行");
        assert_eq!(draft[0].dbf_id, 21);
        assert!(!remove_one(&mut draft, 9), "没有这张时不动");
        assert_eq!(draft.len(), 1);
    }

    /// 编码提示的优先级；能编码但不合法时走 encodedDraft。
    #[test]
    fn encode_gate_priority() {
        assert_eq!(
            encode_gate(&draft_problems(&[], "")),
            Some(EncodeGate::NeedClass)
        );
        assert_eq!(
            encode_gate(&draft_problems(&[], "MAGE")),
            Some(EncodeGate::NeedCards)
        );
        let kinds: Vec<DraftCard> = (1..=121).map(|i| card(i, 1)).collect();
        assert_eq!(
            encode_gate(&draft_problems(&kinds, "MAGE")),
            Some(EncodeGate::TooMany)
        );
        let over: Vec<DraftCard> = (1..=21).map(|i| card(i, 2)).collect();
        assert_eq!(
            encode_gate(&draft_problems(&over, "MAGE")),
            Some(EncodeGate::TooMany)
        );
        assert_eq!(
            encode_gate(&draft_problems(&[card(1, 0)], "MAGE")),
            Some(EncodeGate::EncodeFail)
        );
        let draft_only = draft_problems(&[card(1, 2)], "MAGE");
        assert_eq!(
            draft_only,
            [DraftProblem::Incomplete, DraftProblem::UncheckedRules]
        );
        assert_eq!(encode_gate(&draft_only), None);
        assert!(!is_legal_deck(&draft_only));
        assert_eq!(EncodeGate::TooMany.i18n_key(), "builder.tooMany");
        assert_eq!(AddVerdict::Full.i18n_key(), Some("builder.full"));
        assert_eq!(AddVerdict::Ok.i18n_key(), None);
    }

    /// 本模块给出的文案键两份字典里都有（键名改了这里先红，不等 hm-ui 运行期才发现缺字）。
    #[test]
    fn i18n_keys_exist_in_both_locales() {
        let keys = [
            AddVerdict::Copies.i18n_key(),
            AddVerdict::Full.i18n_key(),
            AddVerdict::OldGodLimit.i18n_key(),
            Some(EncodeGate::NeedClass.i18n_key()),
            Some(EncodeGate::NeedCards.i18n_key()),
            Some(EncodeGate::TooMany.i18n_key()),
            Some(EncodeGate::EncodeFail.i18n_key()),
        ];
        for lang in ["zh-CN", "en-US"] {
            let path = format!("{}/../../locales/{lang}.json", env!("CARGO_MANIFEST_DIR"));
            let text = std::fs::read_to_string(&path).expect("读字典");
            let dict: serde_json::Value = serde_json::from_str(&text).expect("字典是 JSON");
            for key in keys.iter().flatten() {
                assert!(dict.get(*key).is_some(), "{lang} 缺 {key}");
            }
        }
    }

    /// 搜索门槛按 UTF-16 码元计算关键词长度。
    #[test]
    fn search_needs_two_chars_or_a_class() {
        assert!(!search_query_ready("火", ""));
        assert!(search_query_ready("火球", ""));
        assert!(!search_query_ready("  a  ", ""));
        assert!(search_query_ready("", "MAGE"));
        assert!(
            search_query_ready("\u{1F525}", ""),
            "星际平面字符在 JS 里长度为 2"
        );
    }

    #[test]
    fn final_draft_validation_distinguishes_encoding_from_game_rules() {
        for n in [29, 30, 31, 39, 40, 41] {
            let cards: Vec<_> = (1..=n)
                .map(|id| DraftCard {
                    dbf_id: id,
                    count: 1,
                    rarity: Some("COMMON".into()),
                    card_class: Some("NEUTRAL".into()),
                    standard_legal: Some(true),
                    ..DraftCard::default()
                })
                .collect();
            let p = draft_problems_for_format(&cards, "MAGE", BUILDER_FORMAT_STANDARD);
            assert_eq!(can_encode(&p), n <= 40, "{n}");
            assert_eq!(p.contains(&DraftProblem::Incomplete), n != 30, "{n}");
            assert!(!is_legal_deck(&p), "未覆盖的规则不得判通过：{n}");
        }
        for (id, dbf) in [("REV_018", 79767), ("CORE_REV_018", 111689)] {
            let mut cards: Vec<_> = (1..40).map(|n| card(n, 1)).collect();
            cards.push(DraftCard {
                card_id: id.into(),
                ..card(dbf, 1)
            });
            assert_eq!(cap_for(&cards), 40);
            assert!(!draft_problems(&cards, "MAGE").contains(&DraftProblem::Incomplete));
            cards.truncate(30);
            assert_eq!(cap_for(&cards), 30, "移除雷纳索尔即回到30张");
            assert!(!draft_problems(&cards, "MAGE").contains(&DraftProblem::Incomplete));
            cards[0] = DraftCard {
                card_id: id.into(),
                ..card(dbf, 1)
            };
            assert!(draft_problems(&cards, "MAGE").contains(&DraftProblem::Incomplete));
        }
        let mut runes = vec![
            DraftCard {
                rune_cost: Some(DeckRunes {
                    blood: 2,
                    ..DeckRunes::default()
                }),
                ..card(1, 2)
            },
            DraftCard {
                rune_cost: Some(DeckRunes {
                    frost: 1,
                    ..DeckRunes::default()
                }),
                ..card(2, 1)
            },
        ];
        assert!(
            !draft_problems(&runes, "DEATHKNIGHT").contains(&DraftProblem::RuneConflict),
            "同色与副本不累加"
        );
        runes.push(DraftCard {
            rune_cost: Some(DeckRunes {
                unholy: 1,
                ..DeckRunes::default()
            }),
            ..card(3, 1)
        });
        let problems = draft_problems(&runes, "DEATHKNIGHT");
        assert!(problems.contains(&DraftProblem::RuneConflict));
        assert!(can_encode(&problems), "符文冲突仍可保存草稿");
        assert!(
            !draft_problems(&runes, "HUNTER").contains(&DraftProblem::RuneConflict),
            "其他职业不受死亡骑士符文槽限制"
        );
        runes.pop();
        assert!(!draft_problems(&runes, "DEATHKNIGHT").contains(&DraftProblem::RuneConflict));
        let mut hero = DraftCard {
            deck_eligible: Some(false),
            ..card(637, 1)
        };
        assert!(draft_problems(&[hero.clone()], "MAGE").contains(&DraftProblem::NotCollectible));
        hero.deck_eligible = Some(true);
        assert!(!draft_problems(&[hero], "MAGE").contains(&DraftProblem::NotCollectible));
        for (rarity, copies) in [("COMMON", 3), ("LEGENDARY", 2)] {
            let rows: Vec<_> = (0..copies)
                .map(|_| DraftCard {
                    dbf_id: 7,
                    count: 1,
                    rarity: Some(rarity.into()),
                    card_class: Some("ROGUE".into()),
                    standard_legal: Some(false),
                    ..DraftCard::default()
                })
                .collect();
            let p = draft_problems_for_format(&rows, "MAGE", BUILDER_FORMAT_STANDARD);
            for problem in [
                DraftProblem::CopiesExceeded,
                DraftProblem::ClassConflict,
                DraftProblem::FormatConflict,
            ] {
                assert!(p.contains(&problem), "{p:?}");
            }
            assert!(can_encode(&p));
            assert!(
                !draft_problems_for_format(&rows, "ROGUE", BUILDER_FORMAT_WILD)
                    .contains(&DraftProblem::FormatConflict)
            );
        }
        for (id, class, banned) in [(115_809, "DRUID", false), (126_125, "WARLOCK", true)] {
            let draft = [DraftCard {
                card_class: Some(class.into()),
                standard_legal: Some(true),
                ..card(id, 1)
            }];
            assert_eq!(
                draft_problems_for_format(&draft, class, BUILDER_FORMAT_WILD)
                    .contains(&DraftProblem::FormatConflict),
                banned
            );
            assert!(
                !draft_problems_for_format(&draft, class, BUILDER_FORMAT_STANDARD)
                    .contains(&DraftProblem::FormatConflict)
            );
        }
        assert!(
            !draft_problems_for_format(&[card(92_237, 1)], "ROGUE", BUILDER_FORMAT_WILD)
                .contains(&DraftProblem::FormatConflict)
        );
        let unknown = vec![DraftCard {
            dbf_id: 7,
            count: 30,
            ..DraftCard::default()
        }];
        assert!(!is_legal_deck(&draft_problems_for_format(
            &unknown, "MAGE", 4
        )));

        assert_sideboard_configurations();
    }

    #[test]
    fn black_empire_old_gods_are_mutually_exclusive_in_constructed() {
        let gods = [132_547, 132_339, 128_389, 131_851];
        for format in [BUILDER_FORMAT_STANDARD, BUILDER_FORMAT_WILD] {
            for first in gods {
                for second in gods {
                    let mut draft = vec![card(first, 1)];
                    let next = card(second, 1);
                    let (verdict, problem) = if first == second {
                        (AddVerdict::Copies, DraftProblem::CopiesExceeded)
                    } else {
                        (AddVerdict::OldGodLimit, DraftProblem::OldGodLimit)
                    };
                    assert_eq!(add_one(&mut draft, &next), verdict);
                    assert_eq!(draft, [card(first, 1)]);
                    draft.push(next);
                    let problems = draft_problems_for_format(&draft, "MAGE", format);
                    assert!(problems.contains(&problem));
                    assert!(can_encode(&problems));
                    assert_eq!(add_one(&mut draft, &card(38_505, 1)), AddVerdict::Ok);
                }
            }
        }
        let gods = gods.map(|id| card(id, 1));
        assert!(!draft_problems_for_format(&gods, "MAGE", 4).contains(&DraftProblem::OldGodLimit));
    }

    fn assert_sideboard_configurations() {
        let module = |card| crate::ipc::DeckSideboardCard {
            card,
            owner: ZILLIAX_DBF,
            count: 1,
        };
        let mut sideboards = vec![module(104944), module(104951), module(112530)];
        assert!(zilliax_complete(&sideboards), "两个不同功能模块加一个外观");
        sideboards.push(crate::ipc::DeckSideboardCard {
            card: -1,
            owner: 90749,
            count: 99,
        });
        assert!(zilliax_complete(&sideboards), "其他主牌的备牌不参与判定");
        sideboards[1] = module(104944);
        assert!(!zilliax_complete(&sideboards), "重复功能模块不合法");
        sideboards[1] = module(104951);
        sideboards[2] = module(999999);
        assert!(!zilliax_complete(&sideboards), "未知模块不能替代外观");
        sideboards[2] = module(110440);
        for count in [0, 2] {
            sideboards[2].count = count;
            assert!(!zilliax_complete(&sideboards), "模块必须恰好一份");
        }
        sideboards[2].count = 1;
        assert!(!zilliax_complete(&sideboards[..2]), "缺少外观未完成");
        sideboards.push(module(110441));
        assert!(!zilliax_complete(&sideboards), "外观超量未完成");
        assert!(!zilliax_complete(&[]));
        assert_eq!(
            zilliax_module(104944).map(|m| m.card_id),
            Some("TOY_330t92")
        );
        assert!(zilliax_module(999999).is_none());
        assert_eq!(
            DraftProblem::SideboardIncomplete.as_str(),
            "sideboardIncomplete"
        );
        assert!(can_encode(&[DraftProblem::SideboardIncomplete]));
        assert!(!is_legal_deck(&[DraftProblem::SideboardIncomplete]));

        use crate::ipc::{DeckConstructionCard, SideboardRule};
        let owner = |dbf, subset: Option<&str>, max, ignores, exclusive| DraftCard {
            dbf_id: dbf,
            count: 1,
            construction: Some(DeckConstructionCard {
                sideboard: Some(SideboardRule {
                    max_sideboard_cards: max,
                    sideboard_subset: subset.map(str::to_owned),
                    sideboard_ignores_class: ignores,
                    sideboard_cards_count_as_max: exclusive,
                }),
                ..DeckConstructionCard::default()
            }),
            ..DraftCard::default()
        };
        let etc = owner(ETC_DBF, None, 3, false, false);
        let beatrix = owner(BEATRIX_DBF, Some("2-cost-minions"), 1, false, true);
        let king = owner(KING_DBF, Some("non-hunter-beast"), 3, true, false);
        let mut candidate = DraftCard {
            dbf_id: 700,
            count: 1,
            cost: 2,
            card_type: Some("MINION".into()),
            card_class: Some("NEUTRAL".into()),
            rarity: Some("COMMON".into()),
            deck_eligible: Some(true),
            standard_legal: Some(true),
            construction: Some(DeckConstructionCard {
                primary_beast: true,
                copy_of_card_ids: vec![701],
                ..DeckConstructionCard::default()
            }),
            ..DraftCard::default()
        };
        for owner in [&etc, &beatrix, &king] {
            assert_eq!(sideboard_candidate(owner, &candidate, "PALADIN", 2), Ok(()));
        }
        let wild_banned = DraftCard {
            dbf_id: 126_125,
            card_class: Some("WARLOCK".into()),
            ..candidate.clone()
        };
        assert_eq!(
            sideboard_candidate(&etc, &wild_banned, "WARLOCK", BUILDER_FORMAT_WILD),
            Err(SideboardIssue::Format)
        );
        assert_eq!(
            sideboard_candidate(&etc, &wild_banned, "WARLOCK", BUILDER_FORMAT_STANDARD),
            Ok(())
        );
        let grove_shaper = DraftCard {
            dbf_id: 115_809,
            card_class: Some("DRUID".into()),
            ..candidate.clone()
        };
        assert_eq!(
            sideboard_candidate(&etc, &grove_shaper, "DRUID", BUILDER_FORMAT_WILD),
            Ok(())
        );
        candidate.card_class = Some("HUNTER".into());
        assert_eq!(
            sideboard_candidate(&king, &candidate, "HUNTER", 2),
            Err(SideboardIssue::Candidate)
        );
        candidate.card_class = Some("NEUTRAL".into());
        candidate
            .construction
            .as_mut()
            .unwrap()
            .banned_from_sideboard = true;
        assert_eq!(
            sideboard_candidate(&etc, &candidate, "PALADIN", 2),
            Err(SideboardIssue::Banned)
        );
        candidate
            .construction
            .as_mut()
            .unwrap()
            .banned_from_sideboard = false;
        let reprint = DraftCard {
            dbf_id: 701,
            count: 2,
            ..candidate.clone()
        };
        assert_eq!(
            sideboard_copy_issue(
                std::slice::from_ref(&reprint),
                &[],
                &[],
                &candidate,
                Some(ETC_DBF)
            ),
            Some(SideboardIssue::Copies)
        );
        assert_eq!(
            sideboard_copy_issue(&[reprint], &[], &[], &candidate, Some(BEATRIX_DBF)),
            Some(SideboardIssue::MoveMain)
        );
        let row = crate::ipc::DeckSideboardCard {
            card: 700,
            owner: BEATRIX_DBF,
            count: 1,
        };
        assert_eq!(
            sideboard_group_issue(
                &[beatrix],
                std::slice::from_ref(&row),
                &[candidate.clone()],
                BEATRIX_DBF,
                "PALADIN",
                2
            ),
            None
        );
        assert_eq!(
            sideboard_copy_issue(&[], &[row], &[candidate.clone()], &candidate, None),
            Some(SideboardIssue::Exclusive)
        );
        candidate.construction = None;
        assert_eq!(
            sideboard_candidate(&etc, &candidate, "PALADIN", 2),
            Err(SideboardIssue::Unknown)
        );
    }

    #[test]
    fn sideboard_normalizes_hero_guards_counts_and_rune_overflow() {
        let etc = DraftCard {
            dbf_id: ETC_DBF,
            count: 1,
            deck_eligible: Some(true),
            construction: Some(crate::ipc::DeckConstructionCard {
                sideboard: Some(crate::ipc::SideboardRule {
                    max_sideboard_cards: 3,
                    ..crate::ipc::SideboardRule::default()
                }),
                ..crate::ipc::DeckConstructionCard::default()
            }),
            ..DraftCard::default()
        };
        let mut mage_card = DraftCard {
            dbf_id: 9001,
            count: 1,
            card_class: Some("MAGE".to_owned()),
            deck_eligible: Some(true),
            standard_legal: Some(true),
            construction: Some(crate::ipc::DeckConstructionCard::default()),
            ..DraftCard::default()
        };
        // 小写与空白 hero 正常匹配；空 hero 不误拒职业牌
        assert_eq!(sideboard_candidate(&etc, &mage_card, " mage ", 2), Ok(()));
        assert_eq!(sideboard_candidate(&etc, &mage_card, "", 2), Ok(()));
        assert_eq!(
            sideboard_candidate(&etc, &mage_card, "warrior", 2),
            Err(SideboardIssue::Class)
        );

        // 非正 count 报错；超过 cap 报 Full 而非 Incomplete
        let details = [
            mage_card.clone(),
            DraftCard {
                dbf_id: 9002,
                ..mage_card.clone()
            },
            DraftCard {
                dbf_id: 9003,
                ..mage_card.clone()
            },
            DraftCard {
                dbf_id: 9004,
                ..mage_card.clone()
            },
        ];
        assert_eq!(
            sideboard_group_issue(
                std::slice::from_ref(&etc),
                &[crate::ipc::DeckSideboardCard {
                    card: 9001,
                    owner: ETC_DBF,
                    count: 0,
                }],
                &details,
                ETC_DBF,
                "MAGE",
                2
            ),
            Some(SideboardIssue::Copies)
        );
        let four_rows: Vec<_> = (9001..=9004)
            .map(|id| crate::ipc::DeckSideboardCard {
                card: id,
                owner: ETC_DBF,
                count: 1,
            })
            .collect();
        assert_eq!(
            sideboard_group_issue(
                std::slice::from_ref(&etc),
                &four_rows,
                &details,
                ETC_DBF,
                "MAGE",
                2
            ),
            Some(SideboardIssue::Full)
        );

        // 符文求和饱和不溢出；小写 deathknight 照样生效
        mage_card.card_class = Some("DEATHKNIGHT".to_owned());
        mage_card.rune_cost = Some(DeckRunes {
            blood: 200,
            frost: 200,
            unholy: 0,
        });
        assert_eq!(
            sideboard_can_add(
                std::slice::from_ref(&etc),
                &[],
                &[],
                ETC_DBF,
                &mage_card,
                " deathknight ",
                2
            ),
            Err(SideboardIssue::Runes)
        );

        // can_add 识别现有卡记录里的重印 dbfId
        let reprint_in_deck = DraftCard {
            dbf_id: 8001,
            count: 2,
            rarity: Some("COMMON".to_owned()),
            construction: Some(crate::ipc::DeckConstructionCard {
                copy_of_card_ids: vec![8002],
                ..crate::ipc::DeckConstructionCard::default()
            }),
            ..DraftCard::default()
        };
        assert_eq!(
            can_add(&[reprint_in_deck], 8002, Some("COMMON")),
            AddVerdict::Copies
        );
    }
}
