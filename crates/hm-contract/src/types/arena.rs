//! 竞技场：选秀候选与胜率口径、地下竞技场的重抽与对手传说组提示、轮次存档与上限。

use super::*;

/// `ArenaOfferCard.wrKind`：胜率口径。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ArenaWrKind {
    /// 入组胜率
    #[serde(rename = "deck")]
    Deck,
    /// 抽到胜率
    #[serde(rename = "drawn")]
    Drawn,
}

contract! {
    /// 同一竞技场模式、同一英雄技能在所有主职业中的加权样本。
    pub struct ArenaPowerSample {
        pub wr: f64,
        pub n: i64,
    }
}

contract! {
    /// 竞技场三选一里的一张候选牌。
    ///
    /// 这里的数值几乎全是**百分比 / 百分点 / 评分**，一律 `f64`；只有样本量是计数。
    pub struct ArenaOfferCard {
        pub card_id: String,
        pub name: String,
        pub cost: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub wr: Option<f64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub hero_power_global: Option<ArenaPowerSample>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub class_tier: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub wr_kind: Option<ArenaWrKind>,
        /// `wr` 的色阶；`wr` 缺省时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub wr_tone: Option<WrTone>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub n: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub pick_rate: Option<f64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub pick_rate_high_wins: Option<f64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub high_win_threshold: Option<i64>,
        /// Firestone pickRateImpact = 高胜选率 − 0 胜选率（百分点）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub pick_rate_impact: Option<f64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub offered_n: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub wr_lower_bound: Option<f64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub played_wr: Option<f64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub played_n: Option<i64>,
        /// 入组胜率 − 职业平均（Firestone overlay deckImpact，百分点）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub deck_impact: Option<f64>,
        /// 抽到胜率 − 职业平均
        #[serde(skip_serializing_if = "Option::is_none")]
        pub drawn_impact: Option<f64>,
        /// 若选这张：职业胜率 + 当前卡组（含这张）平均 impact
        #[serde(skip_serializing_if = "Option::is_none")]
        pub projected_deck_score: Option<f64>,
        /// 相对已选牌的透明修正（曲线 / 同族 / 重复 / 类型），不进入推荐分
        #[serde(skip_serializing_if = "Option::is_none")]
        pub deck_adj: Option<f64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub rank_score: Option<f64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub recommended: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub synergies: Option<Vec<String>>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub low_data: Option<bool>,
        /// Firestone overlay：礼包子卡
        #[serde(skip_serializing_if = "Option::is_none")]
        pub is_package_card: Option<bool>,
        /// 父选项 cardId（三选一里的那张礼包）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub package_of: Option<String>,
        // ── 传说组整组分，只挂在带礼包子卡的父卡上 ──
        /// 整组（父卡 + 礼包子卡）评分的均值，与 `rankScore` 同口径；组里没有一张有评分时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub package_avg: Option<f64>,
        /// 整组评分最低的那一张
        #[serde(skip_serializing_if = "Option::is_none")]
        pub package_min: Option<f64>,
        /// 整组张数（父卡 + 子卡）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub package_size: Option<i64>,
        /// 其中有评分的张数；小于 `packageSize` 时均值 / 最低只按有数据的几张算
        #[serde(skip_serializing_if = "Option::is_none")]
        pub package_scored: Option<i64>,
        /// 稀有度（卡库原值 `LEGENDARY` / `EPIC` / `RARE` / `COMMON` / `FREE`）：宝石按它着色；卡库查不到时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub rarity: Option<String>,
    }
}

/// `ArenaOfferVM.source` 的线上字面量为 `memory`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ArenaOfferSource {
    #[default]
    #[serde(rename = "memory")]
    Memory,
}

/// `ArenaOfferVM.statsMode`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ArenaStatsMode {
    #[serde(rename = "normal")]
    Normal,
    #[serde(rename = "underground")]
    Underground,
}

/// 竞技场云统计上下文：
/// global 全职业表或 Firestone 职业分表。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ArenaStatContext {
    #[default]
    Global,
    Deathknight,
    Demonhunter,
    Druid,
    Hunter,
    Mage,
    Paladin,
    Priest,
    Rogue,
    Shaman,
    Warlock,
    Warrior,
}

impl ArenaStatContext {
    /// 职业分表对应的职业码（`MAGE` 等，即 `class.<职业码>` 文案键的后半）；全职业表没有职业，回 `None`。
    #[must_use]
    pub const fn class_code(self) -> Option<&'static str> {
        match self {
            Self::Global => None,
            Self::Deathknight => Some("DEATHKNIGHT"),
            Self::Demonhunter => Some("DEMONHUNTER"),
            Self::Druid => Some("DRUID"),
            Self::Hunter => Some("HUNTER"),
            Self::Mage => Some("MAGE"),
            Self::Paladin => Some("PALADIN"),
            Self::Priest => Some("PRIEST"),
            Self::Rogue => Some("ROGUE"),
            Self::Shaman => Some("SHAMAN"),
            Self::Warlock => Some("WARLOCK"),
            Self::Warrior => Some("WARRIOR"),
        }
    }
}

contract! {
    /// 竞技场逐 pick 评分面板。
    pub struct ArenaOfferVM {
        pub cards: Vec<ArenaOfferCard>,
        pub source: ArenaOfferSource,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub hero_power_choice: Option<bool>,
        /// 相对影响采用了当前职业与英雄技能的联合样本时显示技能、胜率和场次。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub power_baseline: Option<UiText>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub stats_mode: Option<ArenaStatsMode>,
        /// global = 全职业表；mage 等 = Firestone 职业分表
        #[serde(skip_serializing_if = "Option::is_none")]
        pub stats_context: Option<ArenaStatContext>,
        /// 职业平均入组胜率 0–100（Firestone class overview）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub class_wr: Option<f64>,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArenaChoiceKind {
    Card,
    Hero,
    HeroPower,
}

/// 竞技场基础 / 异画 / 经典英雄技能 ID 判定（与普通卡和英雄牌互斥）：
/// - `^HERO_.*(?:bp|hp)[0-9]*(?:_[A-Za-z0-9]+)?$`（兼容 `_gold` / `_Copy` / `_bigglesworth` / `_necro` 等任意单段变体后缀，排除 `bpe`/`bpt`/`hpe`/`hpt` 附魔与衍生物）
/// - 经典基础英雄技能及其英雄皮肤变体：`CS2_017`、`CS2_034`、`CS2_049`、`CS2_056`、`CS2_083b`、`CS2_101`、`CS2_102`、
///   `CS2_*_H*`（含 `_HS*` / `_H*_AT_132`）、`CS1h_001*`、`DS1h_292*`。
#[must_use]
pub fn is_arena_hero_power_id(id: &str) -> bool {
    let trimmed = id.trim();
    if trimmed.is_empty() {
        return false;
    }
    let upper = trimmed.to_ascii_uppercase();
    const CLASSIC_BASE: &[&str] = &[
        "CS2_017", "CS2_034", "CS2_049", "CS2_056", "CS2_083B", "CS2_101", "CS2_102", "CS1H_001",
        "DS1H_292",
    ];
    for base in CLASSIC_BASE {
        if upper == *base {
            return true;
        }
        if let Some(rest) = upper.strip_prefix(base) {
            if rest.starts_with("_H") {
                return true;
            }
        }
    }
    let Some(rest) = upper.strip_prefix("HERO_") else {
        return false;
    };
    let Some(idx) = rest.rfind("BP").into_iter().chain(rest.rfind("HP")).max() else {
        return false;
    };
    let tail = &rest[idx + 2..];
    match tail.split_once('_') {
        None => tail.bytes().all(|b| b.is_ascii_digit()),
        Some((digits, variant)) => {
            digits.bytes().all(|b| b.is_ascii_digit())
                && !variant.is_empty()
                && variant.bytes().all(|b| b.is_ascii_alphanumeric())
        }
    }
}

impl ArenaOfferVM {
    #[must_use]
    pub fn choice_kind(&self) -> ArenaChoiceKind {
        if self.hero_power_choice == Some(true)
            || (self.hero_power_choice.is_none()
                && self.cards.len() == 3
                && self
                    .cards
                    .iter()
                    .all(|c| is_arena_hero_power_id(&c.card_id) && c.is_package_card != Some(true)))
        {
            ArenaChoiceKind::HeroPower
        } else if self.cards.len() == 3
            && self.cards.iter().all(|c| {
                c.card_id.starts_with("HERO_")
                    && !is_arena_hero_power_id(&c.card_id)
                    && c.is_package_card != Some(true)
            })
        {
            ArenaChoiceKind::Hero
        } else {
            ArenaChoiceKind::Card
        }
    }
}

/* ── 地下竞技场辅助：重抽整副排序、对手传说组提示 ── */

contract! {
    /// 重抽参考里的一张牌（`ArenaRedraftVM.cards` 的元素）。
    pub struct ArenaRedraftCardVM {
        pub card_id: String,
        pub name: String,
        pub cost: i64,
        /// 当前牌组里的张数
        pub count: i64,
        /// 云端评分：与三选一 `rankScore` 同口径、按空牌组投影（有入组样本时即入组胜率）；无样本缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub score: Option<f64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub wr: Option<f64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub wr_kind: Option<ArenaWrKind>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub n: Option<i64>,
        /// 入组胜率 − 职业平均（百分点）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub deck_impact: Option<f64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub low_data: Option<bool>,
        /// 标为「可考虑替换」的张数（1..=count）；不在建议之列时缺省。
        /// 只是按分数给的建议：样本不足或无数据的牌一律不标
        #[serde(skip_serializing_if = "Option::is_none")]
        pub replace_count: Option<i64>,
        /// 稀有度（供重抽列表宝石着色）。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub rarity: Option<String>,
        /// 胜率 / 评分色阶（供重抽列表评分着色）。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub wr_tone: Option<WrTone>,
        /// 携带 `CAN_NOT_BE_REDRAFTED`（tag 4620）不可被重抽替换的卡牌。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub unredraftable: Option<bool>,
    }
}

contract! {
    /// 地下竞技场输后重抽的整副排序（`HsVM.arenaRedraft`）。
    ///
    /// 只在进行中的轮次处于重抽（`redrafting`）且有云统计表时给出。
    pub struct ArenaRedraftVM {
        /// 所属轮次（主窗据此挂到对应的轮次卡片上）
        pub run_id: String,
        /// 按评分从低到高；无样本的排在最后
        pub cards: Vec<ArenaRedraftCardVM>,
        /// 本次最多标出几张（地下竞技场每次重抽 5 张）
        pub replace_n: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub stats_mode: Option<ArenaStatsMode>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub stats_context: Option<ArenaStatContext>,
    }
}

contract! {
    /// 对手传说组提示（`OppVM.arenaPackageHints` 的元素）。
    ///
    /// 「传说 → 组卡」表是本机从选秀候选里累积的（`arena-packages.json`），覆盖率随使用增长，
    /// 界面标「本机学习」；对手未必带齐整组，只是「可能还有」。
    pub struct ArenaPackageHintVM {
        /// 传说组面卡（选秀三选一里的那张传说）
        pub face: CardLiteVM,
        /// 本局对手已打出的同组牌（触发这条提示的那几张）
        pub played: Vec<CardLiteVM>,
        /// 同组里对手还没打出的牌
        pub rest: Vec<CardLiteVM>,
    }
}

/* ═════════════════════════ 竞技场轮次存档 ═════════════════════════ */

contract! {
    /// 竞技场一次三选一的结果。
    pub struct ArenaPick {
        pub card_id: String,
        pub name: String,
    }
}

contract! {
    /// 竞技场牌集里的一条（`ArenaRun.deck` 的内联对象）。
    pub struct ArenaDeckEntry {
        pub card_id: String,
        pub count: i64,
    }
}

/// `ArenaRun.mode`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ArenaMode {
    #[default]
    #[serde(rename = "normal")]
    Normal,
    #[serde(rename = "underground")]
    Underground,
}

contract! {
    /// 一轮竞技场（`get-arena-runs` IPC 的元素）。
    pub struct ArenaRun {
        pub id: String,
        /// Arena.log 中 Draft Deck ID 派生的稳定键；旧存档可缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub run_key: Option<String>,
        /// 同一轮在 OnBegin / OnChoicesAndContents 中出现的其他稳定 ID
        #[serde(skip_serializing_if = "Option::is_none")]
        pub run_key_aliases: Option<Vec<String>>,
        pub start_ts: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub hero_card_id: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub hero_power_card_id: Option<String>,
        pub picks: Vec<ArenaPick>,
        /// 权威牌集快照（并入前的主牌区）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub deck: Option<Vec<ArenaDeckEntry>>,
        /// 地下竞技场重抽进行中（OnRedraftBegin 置位）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub redrafting: Option<bool>,
        /// 本轮发生过重抽。用 `Option<bool>` 表达，只写 `Some(true)`
        #[serde(skip_serializing_if = "Option::is_none")]
        pub redrafted: Option<bool>,
        /// 本轮排队进对局用过的开局卡组码（上限 `ARENA_RUN_MAX_DECK_CODES`）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub deck_codes: Option<Vec<String>>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub mode: Option<ArenaMode>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub done: Option<bool>,
        /// 本轮胜负的固化快照：每局竞技场落库后按当时的活动集记一次，只增不减。
        /// 活动集滚动归档之后，现算的胜负少于它时以它为准；旧存档缺省走现算。清除全部战绩时清零（撤销清除时恢复）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub tally: Option<ArenaRunTally>,
        /// 开局码里的备牌区：主牌区之外、随主人一起带进对局的牌。`deck` 存并入前的主牌区，「组卡时并入牌库」类在取数时按份数并入牌表
        #[serde(skip_serializing_if = "Option::is_none")]
        pub sideboards: Option<Vec<ArenaSideboardEntry>>,
    }
}

contract! {
    /// 竞技场开局码里的一条备牌区（`ArenaRun.sideboards`）。
    ///
    /// 36.0 起竞技场可以选到带备牌区的卡（E.T.C. / 奇利亚斯豪华版 3000 / 指挥官贝阿特丽克丝 / 下水道之王…），
    /// 开局码的备牌区段此前整段丢弃。这里原样记下「主人 → 牌 × 张数」；是否进牌库按 `deckModel.json` 的
    /// 类型而定——只有「组卡时并入牌库」类（贝阿特丽克丝）带 `mergeCopies`（每张并入的份数），取数时按份数
    /// 并入牌表（`hm_data::arena::arena_deck_with_sideboards`，用户裁决）；其余类型不进牌库、单列展示。
    pub struct ArenaSideboardEntry {
        pub owner_card_id: String,
        pub card_id: String,
        pub count: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub merge_copies: Option<i64>,
    }
}

contract! {
    /// 一轮竞技场按模式分账的胜负（`ArenaRun.tally`）。
    ///
    /// 只存分账、不存「取哪个模式」：轮次模式可在界面上改（`set-arena-mode`），取数时按当时的
    /// 模式与 `hm_data::arena::runs::arena_run_record_from_split` 同口径重算。
    /// 「清除全部战绩」时清零（用户裁决）；撤销清除换回清除前备份包里的 `arena.json`，一并恢复。
    pub struct ArenaRunTally {
        pub normal_wins: i64,
        pub normal_losses: i64,
        pub underground_wins: i64,
        pub underground_losses: i64,
    }
}

/// 单轮保留的开局码上限。
pub const ARENA_RUN_MAX_DECK_CODES: usize = 8;

/// 轮抽记录滚动上限。
pub const MAX_ARENA_RUNS: usize = 500;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choice_kind_distinguishes_hero_powers_from_heroes_without_explicit_flag() {
        for id in [
            "HERO_01bp",
            "HERO_08bp",
            "HERO_11cbp",
            "HERO_01aabp2",
            "HERO_01bkhp_gold",
            "HERO_02ajbp_Copy",
            "HERO_08cshp_bigglesworth",
            "HERO_08cshp_necro",
            "HERO_11behp_necro",
            "HERO_02cd_metahp",
            "HERO_09ce_metahp2",
            "CS2_017",
            "CS2_034",
            "CS2_049",
            "CS2_056",
            "CS2_083b",
            "CS2_101",
            "CS2_102",
            "CS2_034_H2",
            "CS2_017_HS1",
            "CS2_102_H1_AT_132",
            "CS1h_001",
            "CS1h_001_H1",
            "DS1h_292",
            "DS1h_292_H3_AT_132",
        ] {
            assert!(is_arena_hero_power_id(id), "{id} should be hero power");
        }
        for id in [
            "HERO_01",
            "HERO_08a",
            "HERO_07aq_ZailStarfallen_h",
            "HERO_10bpe",
            "HERO_11bpt",
            "HERO_07amhpe",
            "HERO_07amhpt",
            "HERO_08bpt_gold",
            "HERO_08bp_a_b",
            "CS2_017o",
            "CS2_101t",
            "CS2_029",
        ] {
            assert!(!is_arena_hero_power_id(id), "{id} should not be hero power");
        }
        let offer = |ids: [&str; 3], flag: Option<bool>| ArenaOfferVM {
            hero_power_choice: flag,
            cards: ids
                .into_iter()
                .map(|id| ArenaOfferCard {
                    card_id: id.to_owned(),
                    ..ArenaOfferCard::default()
                })
                .collect(),
            ..ArenaOfferVM::default()
        };
        assert_eq!(
            offer(["HERO_01bp", "HERO_08bp", "HERO_11cbp"], None).choice_kind(),
            ArenaChoiceKind::HeroPower
        );
        // 双职业混杂皮肤（经典皮肤 + 异画 gold/bigglesworth）在 arena.json 重载缺失 hero_power_choice 时仍准确归类为技能三选一
        assert_eq!(
            offer(
                ["CS2_034_H2", "HERO_08cshp_bigglesworth", "HERO_01bkhp_gold"],
                None
            )
            .choice_kind(),
            ArenaChoiceKind::HeroPower
        );
        assert_eq!(
            offer(["HERO_01q", "HERO_08a", "HERO_11"], None).choice_kind(),
            ArenaChoiceKind::Hero
        );
        assert_eq!(
            offer(["CS2_034", "CS2_102", "CS2_056"], Some(true)).choice_kind(),
            ArenaChoiceKind::HeroPower
        );
        assert_eq!(
            offer(["HERO_01bp", "HERO_08bp", "HERO_11cbp"], Some(false)).choice_kind(),
            ArenaChoiceKind::Card
        );
    }
}
