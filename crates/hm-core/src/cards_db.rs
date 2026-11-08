//! 卡库查询接口（规格 §1）。
//!
//! `hm-core` 不做 IO，对卡库的全部需求收口在 [`CardsDb`] 这一个 trait 上，由 `hm-data`
//! 实现。测试里用内存实现（`hm-golden::cards_fixture`）即可。
//!
//! # 契约变更（合并时定案）
//!
//! P0-A 的骨架让 `get_by_alias` / `get_by_dbf` 返回 [`crate::types::CardLiteVM`]。
//! `CardLiteVM` 是**渲染契约**（`hm_core::types`，TS 由它生成），只有 9 个字段；而 TS 侧
//! `CardsDb.get*` 返回的是 `archive/electron-ts:src/main/cards.ts` 的 `CardData`（21 个字段），tracker
//! 逐事件路径要读其中的 `dbfId` / `cardClass` / `classes` / `races` / `spellSchool` /
//! `runeCost` / `set` / `collectible` —— 这些在 `CardLiteVM` 里根本不存在，
//! 骨架签名无法支撑状态机。据此：
//!
//! - 新增 [`crate::cards_db::CardData`]（= TS `CardData` 的逐字段翻译）与
//!   [`crate::cards_db::RuneCost`]；
//! - `get_by_alias` / `get_by_dbf` 改返回 `Option<&CardData>`（TS 返回的是索引里的对象引用，
//!   不是拷贝；返回 `&` 才不会让每次查表都克隆七个 `String`）；
//! - 新增 `get`（TS 的精确 id 查表，与 `get_by_alias` 的别名回退是两套语义，调用点逐处区分）；
//! - `related_groups_of` 改返回 [`crate::cards_db::RelatedGroups`]（TS：`{ parents, tokens }`），
//!   原 `Vec<Vec<String>>` 与 TS 形状对不上；
//! - `secrets_of_class` 增加 `format` 参数并返回 `Vec<CardData>`（TS 同名方法的签名）；
//! - `special_pool_key` 改取一组候选 id（TS：`specialPoolKey(ids: readonly string[])`），
//!   新增 `pool_looks_like_dark_gifts`；
//! - `name_of` 改返回 `String`（TS 查不到时回落 cardId 本身，不返回 `undefined`）。
//!
//! `collectible_pool` 的签名已重整成 TS 的
//! `collectiblePool(filter: GenPoolFilter, format, klass?) -> CardData[]`（`GenPoolFilter`
//! 在 [`crate::cards_db::pool_filter`]）。
//!
//! # 战棋随从池
//!
//! [`crate::cards_db::CardData`] 已含 `races` / `tech_level` / `bg_pool` / `attack` / `health`，
//! 战棋单卡直接查 `get`、就地借字段（不先投影成 [`crate::cards_db::BgCard`]，免得多一次克隆）；
//! [`crate::cards_db::CardData::to_bg_card`] 只在分桶建池时用。
//! trait 上只留 `bg_minions_by_tier`：
//! 它要按酒馆等级分桶、按 `cost → 卡名` 排序，还要缓存（调用方按
//! [`crate::cards_db::BgMinionPool`] 的 `Arc` 身份判缓存命中），没法从单卡查询推出来。

use std::sync::Arc;

use indexmap::IndexMap;

pub mod pool_filter;

use self::pool_filter::GenPoolFilter;
use crate::types::CardLiteVM;

/// 死亡骑士符文消耗（TS `CardData.runeCost`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RuneCost {
    pub blood: i64,
    pub frost: i64,
    pub unholy: i64,
}

/// 卡库里的一张牌（`archive/electron-ts:src/main/cards.ts` 的 `CardData` 逐字段翻译）。
///
/// 字段名按 TS 同名字段转写；`type` 是 Rust 关键字，改名 `card_type`。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CardData {
    pub id: String,
    pub dbf_id: i64,
    pub name: String,
    pub cost: i64,
    /// TS `type`
    pub card_type: Option<String>,
    pub rarity: Option<String>,
    /// HearthstoneJSON `elite`（传说边框），只在稀有度缺失时保留。
    pub elite: bool,
    pub card_class: Option<String>,
    /// HearthstoneJSON 多职业字段；存在时优先于 `card_class` 判定可用职业。
    pub classes: Option<Vec<String>>,
    pub set: Option<String>,
    pub collectible: bool,
    pub mechanics: Option<Vec<String>>,
    pub spell_school: Option<String>,
    pub rune_cost: Option<RuneCost>,
    /// 酒馆战棋：酒馆等级。
    pub tech_level: Option<i64>,
    pub races: Option<Vec<String>>,
    pub attack: Option<i64>,
    pub health: Option<i64>,
    /// 是否当前随从池成员。
    pub bg_pool: bool,
}

impl CardData {
    /// 可作为构筑主牌的卡面。HSJSON 的初始英雄/皮肤也可能 collectible=true，
    /// HERO_SKINS 只能选作英雄；英雄卡（如 ICC_833）仍可进入主牌。
    #[must_use]
    pub fn is_constructed_card(&self) -> bool {
        self.collectible
            && self.set.as_deref() != Some("HERO_SKINS")
            && self.card_type.as_deref().is_some_and(|kind| {
                ["MINION", "SPELL", "WEAPON", "LOCATION", "HERO"]
                    .iter()
                    .any(|allowed| kind.eq_ignore_ascii_case(allowed))
            })
    }

    /// 规则判定看的稀有度：没有稀有度、带传说边框的衍生牌按传说牌算
    /// （`card-support-questions.md` Q21，与 HDT 弑君者同口径）。
    #[must_use]
    pub fn rule_rarity(&self) -> Option<String> {
        match (&self.rarity, self.elite) {
            (None, true) => Some("LEGENDARY".to_owned()),
            (rarity, _) => rarity.clone(),
        }
    }

    /// 是否带某机制（TS `card.mechanics?.includes(m)`）。
    #[must_use]
    pub fn has_mechanic(&self, mechanic: &str) -> bool {
        self.mechanics
            .as_ref()
            .is_some_and(|m| m.iter().any(|x| x == mechanic))
    }

    /// 是否属某种族；ALL（全部种族）也满足具体种族条件。
    #[must_use]
    pub fn has_race(&self, race: &str) -> bool {
        matches_minion_race(self.races.as_deref().unwrap_or_default(), race)
    }

    /// 转成渲染契约的最小卡牌形状（TS `cardDetailsLite` 同口径：缺攻血/关键词不占位）。
    #[must_use]
    pub fn to_lite(&self) -> CardLiteVM {
        CardLiteVM {
            card_id: self.id.clone(),
            name: self.name.clone(),
            cost: self.cost,
            card_type: self.card_type.clone(),
            rarity: self.rarity.clone(),
            attack: self.attack,
            health: self.health,
            // TS `cardDetailsLite`：`c.mechanics && c.mechanics.length > 0` 才展开，
            // 空表与缺省一样不占位（否则金标里会多出 `"mechanics":[]`）。
            mechanics: self.mechanics.clone().filter(|m| !m.is_empty()),
            pos: None,
        }
    }

    /// 投影成战棋卡面（[`BgCard`]）：`races` 的 `None` 摊平成空表，其余逐字段搬。
    #[must_use]
    pub fn to_bg_card(&self) -> BgCard {
        BgCard {
            id: self.id.clone(),
            name: self.name.clone(),
            cost: self.cost,
            card_type: self.card_type.clone(),
            races: self.races.clone().unwrap_or_default(),
            tech_level: self.tech_level,
            attack: self.attack,
            health: self.health,
        }
    }
}

/// 种族条件匹配：ALL 是全部种族，不能仅按字面名称排除融合怪。
pub(crate) fn matches_minion_race(races: &[String], race: &str) -> bool {
    races
        .iter()
        .any(|r| r.eq_ignore_ascii_case(race) || r.eq_ignore_ascii_case("ALL"))
}

impl From<&CardData> for BgCard {
    fn from(card: &CardData) -> Self {
        card.to_bg_card()
    }
}

/// `CardsDb.relatedGroupsOf` 的返回形状（TS：`{ parents: CardData[]; tokens: CardData[] }`）。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RelatedGroups {
    /// 会产生这张牌的母卡。
    pub parents: Vec<CardData>,
    /// 这张牌会产生的衍生物 / 相关卡。
    pub tokens: Vec<CardData>,
}

/// TS `CardPoolFormat`（`archive/electron-ts:src/main/cards.ts`）：奥秘候选 / 生成池的格式裁剪档。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CardPoolFormat {
    /// 只取标准合法系列。
    Standard,
    /// 不裁剪。
    #[default]
    Wild,
    /// 不出候选。
    None,
    /// 本赛季竞技场 / 地下竞技场卡池（B2-05；系列由卡库按官方赛季白名单派生）。
    Arena,
    /// 经典模式：只取 `VANILLA` 系列（B2-05；其余格式一律排除 `VANILLA`）。
    Classic,
}

/// 卡池格式准入（奥秘候选与生成 / 发现池共用）：经典只出 `VANILLA` 系列，其余格式都不出它；标准、竞技场
/// 按调用方给的系列白名单判，狂野与经典不设白名单，`None` 档什么都不出。系列缺省或为空串时只有狂野收。
/// 不可生成的系列由调用方另外排除。
#[must_use]
pub fn format_allows(
    format: CardPoolFormat,
    set: Option<&str>,
    in_standard: impl Fn(&str) -> bool,
    in_arena: impl Fn(&str) -> bool,
) -> bool {
    let set = set.filter(|s| !s.is_empty());
    if (set == Some("VANILLA")) != (format == CardPoolFormat::Classic) {
        return false;
    }
    match format {
        CardPoolFormat::Standard => set.is_some_and(in_standard),
        CardPoolFormat::Arena => set.is_some_and(in_arena),
        CardPoolFormat::Wild | CardPoolFormat::Classic => true,
        CardPoolFormat::None => false,
    }
}

/// 日志 `CLASS` 标签值（HearthDb `CardClass` 枚举名或其数值）→ 数值码。
///
/// 解析器把 SECRET 区实体的 `CLASS` 以 `EntityTag` 转发（B2-03），`EntityTag.value` 是整数，
/// 两头都经这张表换算；表外的名字返回 `None`（不转发，候选池退回英雄职业）。
#[must_use]
pub fn card_class_code(raw: &str) -> Option<i64> {
    if let Ok(n) = raw.trim().parse::<i64>() {
        return card_class_name(n).map(|_| n);
    }
    CARD_CLASSES
        .iter()
        .find(|(_, name)| name.eq_ignore_ascii_case(raw.trim()))
        .map(|(code, _)| *code)
}

/// [`card_class_code`] 的反查：数值码 → 卡库 `cardClass` 口径的职业名。
#[must_use]
pub fn card_class_name(code: i64) -> Option<&'static str> {
    CARD_CLASSES
        .iter()
        .find(|(c, _)| *c == code)
        .map(|(_, name)| *name)
}

/// HearthDb `CardClass`（`INVALID` / `DREAM` / `WHIZBANG` 不是奥秘职业，不收）。
const CARD_CLASSES: [(i64, &str); 12] = [
    (1, "DEATHKNIGHT"),
    (2, "DRUID"),
    (3, "HUNTER"),
    (4, "MAGE"),
    (5, "PALADIN"),
    (6, "PRIEST"),
    (7, "ROGUE"),
    (8, "SHAMAN"),
    (9, "WARLOCK"),
    (10, "WARRIOR"),
    (12, "NEUTRAL"),
    (14, "DEMONHUNTER"),
];

/// 战棋追踪读到的卡面（[`CardData`] 的战棋子集）。
///
/// 战棋侧只用得到 `races` / `tech_level` / 攻血这几项，且随从池要按等级分桶后整桶
/// 长期持有（[`BgMinionPool`]）；存整张 [`CardData`] 会把 `mechanics`
/// 等构筑字段一起拖进池里。保留这个投影结构，由 [`CardData::to_bg_card`] 产出。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BgCard {
    /// `CardData.id`
    pub id: String,
    pub name: String,
    pub cost: i64,
    /// `CardData.type`（`MINION` / `HERO` / `SPELL` / `BATTLEGROUND_TRINKET` …）
    pub card_type: Option<String>,
    /// `CardData.races`（无则空表）
    pub races: Vec<String>,
    /// `CardData.techLevel`（酒馆等级）
    pub tech_level: Option<i64>,
    pub attack: Option<i64>,
    pub health: Option<i64>,
}

/// 机制补充表（hm-data `card-mechanics.json`）按 CardDefs 标签补进 `mechanics` 的关键词。HearthstoneJSON 的
/// `mechanics` 漏了它们（OLD_GOD、PALADIN_AURA、OBJECTIVE、CORRUPTED_CARD、DONT_PICK_FROM_SUBSETS 原生一次都不出现），
/// 补充事实未知的牌上它们有没有都说不准。生成器按这张表取标签。
pub const SUPPLEMENT_TAGS: [&str; 20] = [
    "REWIND",
    "KINDRED",
    "HERALD",
    "FINALE",
    "QUESTLINE",
    "FABLED",
    "FABLED_PLUS",
    "PREPARE",
    "SHATTER",
    "TOURIST",
    "MEGA_WINDFURY",
    "CASTS_WHEN_DRAWN",
    "IMMUNE_WHILE_ATTACKING",
    "IMMUNE",
    "CORRUPT",
    "CORRUPTED_CARD",
    "OBJECTIVE",
    "PALADIN_AURA",
    "OLD_GOD",
    // 标签 676：不从普通随机生成的子集里挑（`card-support-questions.md` Q25）
    "DONT_PICK_FROM_SUBSETS",
];

/// 同上，补充表按英文卡文的祈使句式补的动作关键词（生成器按同序配正则）。
pub const SUPPLEMENT_ACTIONS: [&str; 7] = [
    "ASSEMBLE", "IMBUE", "INVOKE", "ADAPT", "RECRUIT", "COMBO", "DORMANT",
];

/// 只供协同高亮使用的派生标签；普通生成池不读取这张表。
pub const HIGHLIGHT_TAGS: [&str; 31] = [
    "END_OF_TURN",
    "EQUIPS_WEAPON",
    "GIVES_DIVINE_SHIELD",
    "GENERATES_SPELL",
    "GENERATES_ARCANE_SPELL",
    "GENERATES_FEL_SPELL",
    "GENERATES_FIRE_SPELL",
    "GENERATES_FROST_SPELL",
    "GENERATES_HOLY_SPELL",
    "GENERATES_NATURE_SPELL",
    "GENERATES_SHADOW_SPELL",
    "DEAL_DAMAGE",
    "RESTORE_HEALTH",
    "GIVES_HERO_ATTACK",
    "GIVES_ARMOR",
    "COPIES_FROM_OPPONENT",
    "SUMMONS_DEMON",
    "COSTS_HEALTH",
    "SPEND_CORPSE",
    "IMP",
    "PREPARE",
    "KINDRED",
    "PALADIN_AURA",
    "REF_DORMANT",
    "REF_TEMPORARY",
    "REF_DISCOVER",
    "REF_IMBUE",
    "REF_DARK_GIFT",
    "REF_PREPARE",
    "IS_COIN",
    "IS_TREANT",
];

/// 一张牌的补充事实（[`SUPPLEMENT_TAGS`] 与 [`SUPPLEMENT_ACTIONS`]）掌握到什么程度。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MechanicFacts {
    /// 卡库就是审阅过补充事实的 build。
    Reviewed,
    /// 卡记录与上一份审阅过的 build 逐字段相同（dbfId / text / mechanics / referencedTags / type / cost），沿用那份事实。
    Inherited,
    /// 新卡、记录变过的卡，或卡库说不清来历：`mechanics` 里没有这些标签不代表这张牌没有。
    Unknown,
}

/// 拼装统计按哪种模式取（Firestone `assembleModeOf`）：竞技场、乱斗各自统计，其余都算构筑。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AssembleMode {
    Constructed,
    Arena,
    Brawl,
}

impl AssembleMode {
    /// 统计文件里的键。
    #[must_use]
    pub fn key(self) -> &'static str {
        match self {
            Self::Constructed => "constructed",
            Self::Arena => "arena",
            Self::Brawl => "brawl",
        }
    }
}

/// 一张拼装牌被看到生成过的主体与提供过的组件，值为出现局数（`card-support-questions.md` Q3）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AssembleCardPool {
    pub bases: IndexMap<String, i64>,
    pub donors: IndexMap<String, i64>,
}

/// 战棋随从池：酒馆等级 → 该档随从，**组内序即 TS `bgMinionsByTier` 的 `cost → 卡名` 序**。
///
/// 用 [`Arc`] 传出而不是每次重建：TS 侧 `bgMinionsByTier()` 带缓存，调用方
/// （`BgOps::bg_pool_vm`）按 `Map` 身份判定缓存命中；Rust 侧对应 [`Arc::ptr_eq`]。
pub type BgMinionPool = Arc<IndexMap<i64, Vec<BgCard>>>;

/// hm-core 对卡库的唯一需求面。
///
/// 全部方法取 `&self`：卡库在启动后只读，解析线程与 IPC 线程会并发查询。
pub trait CardsDb: Send + Sync {
    /// 按精确 cardId 取卡（TS `CardsDb.get`）。
    ///
    /// **与 [`CardsDb::get_by_alias`] 不是同义词**：TS 在 41 处调用点逐处区分了两者，
    /// `get` 不做 `CORE_`/`VAN_` 回退，翻译时不得互换。
    fn get(&self, card_id: &str) -> Option<&CardData>;

    /// 按 cardId 取卡，精确 id 优先，再试剥 `CORE_`/`VAN_` 与复刻前缀。
    fn get_by_alias(&self, card_id: &str) -> Option<&CardData>;

    /// 按 dbfId 取卡。
    fn get_by_dbf(&self, dbf_id: i64) -> Option<&CardData>;

    /// 该卡的衍生关系组（母卡 ↔ 衍生物）。
    fn related_groups_of(&self, card_id: &str) -> RelatedGroups;

    /// 某职业的全部可收藏奥秘（奥秘助手候选池）；与生成池一样排除不可生成系列。
    fn secrets_of_class(&self, class: &str, format: CardPoolFormat) -> Vec<CardData>;

    /// 生成 / 发现池（TS `CardsDb.collectiblePool(filter, format, klass?)`）。
    ///
    /// **契约变更**：阶段 0 的骨架签名是
    /// `collectible_pool(format: Option<i64>) -> Vec<String>`（只按格式裁剪、返回 id），
    /// 唯一的消费者 `dynamicRelated` 的生成池支要的却是
    /// 「按 [`GenPoolFilter`] 裁剪后的整张卡」。hm-data 当时把真实现放在
    /// `hm_data::cards::db::CardsDb::collectible_pool_filtered` 上等签名收口，
    /// 现在连调用点一起改过来。
    ///
    /// 口径（实现方必须一致，`crates/hm-golden/tests/cards_db_parity.rs` 对拍）：
    /// 可收藏、格式合法、`card_matches_gen_pool(card, filter, klass)`；普通随机生成池
    /// 排除 TITAN、OLD_GOD、FABLED / FABLED_PLUS（Fabled 与其附带卡）、任务、几张点名的单卡与三符文牌；
    /// 显式机制池 / `ids` 按其白名单处理。不可生成系列（`HERO_SKINS`、`CORE_HIDDEN`，即
    /// hm-data 的 `UNGENERATABLE_SETS`）在任何格式下都不进池。
    /// 手牌 / 牌库 / 历史复制不经过此接口；经典格式只含 VANILLA，其余格式排除 VANILLA。
    /// **按卡名去重**，同名多版本优先保留 `CORE` 系列；结果按（费用，卡名）排序。
    /// 只列确定在池里的牌：补充事实未知、在不在池里取决于这些事实的牌不列，个数见
    /// [`CardsDb::collectible_pool_unknown`]。
    fn collectible_pool(
        &self,
        filter: &GenPoolFilter,
        format: CardPoolFormat,
        klass: Option<&str>,
    ) -> Vec<CardData>;

    /// 与 [`CardsDb::collectible_pool`] 同参数：补充事实未知、因而拿不准在不在池里的牌数（按卡名计，已确定在池里
    /// 的卡名不计）。不为 0 时池的成员与张数都不确定。默认实现只适合卡面即事实的测试替身，转发包装必须转发。
    fn collectible_pool_unknown(
        &self,
        _filter: &GenPoolFilter,
        _format: CardPoolFormat,
        _klass: Option<&str>,
    ) -> usize {
        0
    }

    /// 过去系列的生成池。必须先按已核实的系列筛选，再按名称去重。
    /// 卡库构建或系列范围未知、或有牌因补充事实未知而拿不准在不在池里时返回 None，不能冒充空池或当前格式收藏池。
    fn past_pool(&self, filter: &GenPoolFilter, klass: Option<&str>) -> Option<Vec<CardData>>;

    /// 拼装牌的观测统计（`card-support-questions.md` Q3，照 Firestone `getAssembleCardPool`）；没有数据时 `None`。
    /// 默认实现只适合测试替身，转发包装必须转发。
    fn assemble_card_pool(
        &self,
        card_id: &str,
        mode: AssembleMode,
        class: Option<&str>,
    ) -> Option<AssembleCardPool> {
        let _ = (card_id, mode, class);
        None
    }

    /// 这张牌（精确 id）的补充事实掌握到什么程度；卡库里没有的牌为 `Unknown`。
    ///
    /// 默认实现只适合卡面即事实的测试替身；转发包装必须转发，否则生产卡库的未知会被当成已知。
    fn mechanic_facts(&self, card_id: &str) -> MechanicFacts {
        if self.get(card_id).is_some() {
            MechanicFacts::Reviewed
        } else {
            MechanicFacts::Unknown
        }
    }

    /// 精确卡号的高亮派生标签。表外、构建或身份不匹配时为 None，不能当成空标签集。
    fn highlight_tags(&self, _card_id: &str) -> Option<&[String]> {
        None
    }

    /// 卡牌职业（中立为 `NEUTRAL`）。TS：`getByAlias(cardId)?.cardClass`。
    fn class_of(&self, card_id: &str) -> Option<String>;

    /// 是否噩梦礼品（DARK_GIFTS）。
    fn is_dark_gift(&self, card_id: &str) -> bool;

    /// 这一组候选 id 是否整体看起来像噩梦礼品池。
    fn pool_looks_like_dark_gifts(&self, ids: &[&str]) -> bool;

    /// Firestone 具名生成池键（CONCOCTIONS / 动物伙伴等）；不属于任何具名池时 `None`。
    fn special_pool_key(&self, ids: &[&str]) -> Option<String>;

    /// 该系列是否在标准。
    fn is_standard_set(&self, set: &str) -> bool;

    /// 该系列在本赛季竞技场 / 地下竞技场卡池里是否合法：`Some(true)` / `Some(false)` 是按赛季系列名单下的结论，
    /// `None` = 拿不准（名单派生失败，或卡库里出现名单外的新系列、名单可能已过期）。计数器自动档按本局模式门控
    /// 时只在 `Some(false)` 上收起，拿不准照旧显示。默认实现一律拿不准——只有装了赛季名单的卡库才给结论；
    /// 转发包装必须转发，漏转发会让竞技场局的门控整个失效。
    fn arena_set_legality(&self, set: &str) -> Option<bool> {
        let _ = set;
        None
    }

    /// 卡名（当前语言）；查不到回落 cardId 本身。
    fn name_of(&self, card_id: &str) -> String {
        self.get_by_alias(card_id)
            .map_or_else(|| card_id.to_string(), |c| c.name.clone())
    }

    /// 当前随从池按酒馆等级分组（对应 TS `CardsDb.bgMinionsByTier`）。
    ///
    /// 只含 `isBattlegroundsPoolMinion`（`CardData.bgPool`）且 `techLevel` 有值的随从；
    /// 组内已按 `cost → compare_card_name(name)` 排好，hm-core 侧**原样保序**。
    fn bg_minions_by_tier(&self) -> BgMinionPool;
}

/// 共享的卡库（`Arc`）照样当卡库用：宿主与金标把同一份卡库同时交给 [`crate::tracker::Tracker`]
/// 和别的读者。
///
/// 每个方法都转发，带默认实现的也一样：`collectible_pool_unknown` / `mechanic_facts` 的默认实现只适合
/// 卡面即事实的测试替身，漏转发会把生产卡库的未知当成已知；`assemble_card_pool` 默认回 `None`，漏转发
/// 会让拼装观测统计整个消失；`arena_set_legality` 默认「拿不准」，漏转发会让竞技场局的计数器门控失效；
/// `bg_minions_by_tier` 返回的 `Arc` 身份是战棋池缓存的判据。
impl<T: CardsDb + ?Sized> CardsDb for Arc<T> {
    fn get(&self, card_id: &str) -> Option<&CardData> {
        T::get(self, card_id)
    }
    fn get_by_alias(&self, card_id: &str) -> Option<&CardData> {
        T::get_by_alias(self, card_id)
    }
    fn get_by_dbf(&self, dbf_id: i64) -> Option<&CardData> {
        T::get_by_dbf(self, dbf_id)
    }
    fn related_groups_of(&self, card_id: &str) -> RelatedGroups {
        T::related_groups_of(self, card_id)
    }
    fn secrets_of_class(&self, class: &str, format: CardPoolFormat) -> Vec<CardData> {
        T::secrets_of_class(self, class, format)
    }
    fn collectible_pool(
        &self,
        filter: &GenPoolFilter,
        format: CardPoolFormat,
        klass: Option<&str>,
    ) -> Vec<CardData> {
        T::collectible_pool(self, filter, format, klass)
    }
    fn collectible_pool_unknown(
        &self,
        filter: &GenPoolFilter,
        format: CardPoolFormat,
        klass: Option<&str>,
    ) -> usize {
        T::collectible_pool_unknown(self, filter, format, klass)
    }
    fn past_pool(&self, filter: &GenPoolFilter, klass: Option<&str>) -> Option<Vec<CardData>> {
        T::past_pool(self, filter, klass)
    }
    fn assemble_card_pool(
        &self,
        card_id: &str,
        mode: AssembleMode,
        class: Option<&str>,
    ) -> Option<AssembleCardPool> {
        T::assemble_card_pool(self, card_id, mode, class)
    }
    fn mechanic_facts(&self, card_id: &str) -> MechanicFacts {
        T::mechanic_facts(self, card_id)
    }
    fn highlight_tags(&self, card_id: &str) -> Option<&[String]> {
        T::highlight_tags(self, card_id)
    }
    fn class_of(&self, card_id: &str) -> Option<String> {
        T::class_of(self, card_id)
    }
    fn is_dark_gift(&self, card_id: &str) -> bool {
        T::is_dark_gift(self, card_id)
    }
    fn pool_looks_like_dark_gifts(&self, ids: &[&str]) -> bool {
        T::pool_looks_like_dark_gifts(self, ids)
    }
    fn special_pool_key(&self, ids: &[&str]) -> Option<String> {
        T::special_pool_key(self, ids)
    }
    fn is_standard_set(&self, set: &str) -> bool {
        T::is_standard_set(self, set)
    }
    fn arena_set_legality(&self, set: &str) -> Option<bool> {
        T::arena_set_legality(self, set)
    }
    fn name_of(&self, card_id: &str) -> String {
        T::name_of(self, card_id)
    }
    fn bg_minions_by_tier(&self) -> BgMinionPool {
        T::bg_minions_by_tier(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 带默认实现的方法都给出与默认实现不同的结果；随从池固定一份，看身份。
    #[derive(Default)]
    struct Probe {
        pool: BgMinionPool,
    }

    impl CardsDb for Probe {
        fn get(&self, _: &str) -> Option<&CardData> {
            None
        }
        fn get_by_alias(&self, _: &str) -> Option<&CardData> {
            None
        }
        fn get_by_dbf(&self, _: i64) -> Option<&CardData> {
            None
        }
        fn related_groups_of(&self, _: &str) -> RelatedGroups {
            RelatedGroups::default()
        }
        fn secrets_of_class(&self, _: &str, _: CardPoolFormat) -> Vec<CardData> {
            Vec::new()
        }
        fn collectible_pool(
            &self,
            _: &GenPoolFilter,
            _: CardPoolFormat,
            _: Option<&str>,
        ) -> Vec<CardData> {
            Vec::new()
        }
        fn collectible_pool_unknown(
            &self,
            _: &GenPoolFilter,
            _: CardPoolFormat,
            _: Option<&str>,
        ) -> usize {
            7
        }
        fn past_pool(&self, _: &GenPoolFilter, _: Option<&str>) -> Option<Vec<CardData>> {
            None
        }
        fn assemble_card_pool(
            &self,
            _: &str,
            _: AssembleMode,
            _: Option<&str>,
        ) -> Option<AssembleCardPool> {
            Some(AssembleCardPool::default())
        }
        fn mechanic_facts(&self, _: &str) -> MechanicFacts {
            MechanicFacts::Inherited
        }
        fn highlight_tags(&self, _: &str) -> Option<&[String]> {
            Some(&[])
        }
        fn class_of(&self, _: &str) -> Option<String> {
            None
        }
        fn is_dark_gift(&self, _: &str) -> bool {
            false
        }
        fn pool_looks_like_dark_gifts(&self, _: &[&str]) -> bool {
            false
        }
        fn special_pool_key(&self, _: &[&str]) -> Option<String> {
            None
        }
        fn is_standard_set(&self, _: &str) -> bool {
            false
        }
        fn arena_set_legality(&self, _: &str) -> Option<bool> {
            Some(true)
        }
        fn name_of(&self, _: &str) -> String {
            "probe".into()
        }
        fn bg_minions_by_tier(&self) -> BgMinionPool {
            Arc::clone(&self.pool)
        }
    }

    /// `Arc` 包着的卡库逐项转发：带默认实现的方法若漏转发，就退回默认实现、丢掉里面那份的结果。
    #[test]
    fn arc_forwards_every_method_with_a_default() {
        let inner = Arc::new(Probe::default());
        let db: Box<dyn CardsDb> = Box::new(Arc::clone(&inner));
        let filter = GenPoolFilter::default();
        assert_eq!(
            db.collectible_pool_unknown(&filter, CardPoolFormat::Wild, None),
            7
        );
        assert!(db
            .assemble_card_pool("X", AssembleMode::Constructed, None)
            .is_some());
        assert_eq!(db.mechanic_facts("X"), MechanicFacts::Inherited);
        assert_eq!(db.highlight_tags("X"), Some(&[][..]));
        assert_eq!(
            db.arena_set_legality("CORE"),
            Some(true),
            "默认实现是拿不准（None），转发后才拿得到里面那份的结论"
        );
        assert_eq!(db.name_of("X"), "probe");
        assert!(
            Arc::ptr_eq(&db.bg_minions_by_tier(), &inner.pool),
            "随从池原样传出"
        );
    }

    /// 经典只出 `VANILLA`、其余格式都不出它；标准 / 竞技场按传入的白名单；系列缺省或空串只有狂野收。
    #[test]
    fn format_allows_follows_the_pool_rules() {
        let standard = |s: &str| s == "CORE";
        let arena = |s: &str| s == "TIME";
        for (format, set, want) in [
            (CardPoolFormat::Classic, Some("VANILLA"), true),
            (CardPoolFormat::Classic, Some("CORE"), false),
            (CardPoolFormat::Wild, Some("VANILLA"), false),
            (CardPoolFormat::Wild, Some("EXPERT1"), true),
            (CardPoolFormat::Wild, None, true),
            (CardPoolFormat::Wild, Some(""), true),
            (CardPoolFormat::Standard, Some("CORE"), true),
            (CardPoolFormat::Standard, Some("VANILLA"), false),
            (CardPoolFormat::Standard, Some("TIME"), false),
            (CardPoolFormat::Standard, Some(""), false),
            (CardPoolFormat::Arena, Some("TIME"), true),
            (CardPoolFormat::Arena, None, false),
            (CardPoolFormat::None, Some("CORE"), false),
        ] {
            assert_eq!(
                format_allows(format, set, standard, arena),
                want,
                "{format:?} {set:?}"
            );
        }
    }
}
