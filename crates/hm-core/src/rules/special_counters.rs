//! 声明式专用计数器的表与纯函数。
//!
//! Auto：职业 / 已观测数值，外加已核实协同卡白名单（卡组或已打出）。
//! 玩家标签名来自 HearthSim GameTag（`CORPSES` / `JADE_GOLEM` / `INVOKE_COUNTER` /
//! `CTHUN_ATTACK_BUFF` / `PLAYED_CTHUN_*` 等），不编造。
//! 克苏恩 / 青玉那串对照 Firestone 18.13.9 `counters/impl`。
//!
//! 协同卡白名单全部外置到 `data/rules/specialCounters.json`（每个新系列都要加卡）。
//! 读不到时**逐表降级为空集**——计数器不显示好过按半份表显示错数。
//!
//! 计数逻辑由 `tracker::counters` / `tracker::rules_api` 提供；本模块只保留规则表和常量。

use indexmap::{IndexMap, IndexSet};
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

use super::data::RuleLoader;
#[cfg(any(test, feature = "test-support"))]
use super::data::TableSource;
#[cfg(any(test, feature = "test-support"))]
use super::meta::{rule_table, RuleExpect, RuleMetaError, RuleTable};

/// 日志玩家实体上的计数器标签 → 内部字段。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PlayerCounterTagKind {
    Corpses,
    CorpsesSpent,
    Excavate,
    MaxResources,
    OverloadOwed,
    OverloadLocked,
    OverloadGame,
    HeroPower,
    Jade,
    Invoke,
    CthunAtk,
    CthunHp,
    CthunEye,
    CthunBody,
    CthunMaw,
    CthunHeart,
    Imbue,
    Starship,
    /// 兆示层数（`HERALD_COLOSSAL_AMOUNT`）。
    Herald,
    /// 克苏恩技能已触发种类（`CTHUN_ABILITY1..4_USED` 四个标签共用）。
    CthunAbilities,
    /// 本局恢复的生命值（`AMOUNT_HEALED_THIS_GAME`，`card-support-questions.md` Q17）。
    Healed,
    /// 魔网额外触发次数（`LEYLINE_EXTRA_TRIGGER`，`card-support-questions.md` Q17）。
    LeylineTrigger,
    /// 小行星的额外伤害（`ASTEROID_EXTRA_DAMAGE`，`card-support-questions.md` Q17）。
    Asteroid,
    /// 召唤动物伙伴的牌多召唤的个数（`EXTRA_ANIMAL_COMPANION`，4629；HDT `ExtraAnimalCompanionCounter`，
    /// `card-support-questions.md` Q17 第 5b 批）。
    AnimalCompanion,
    /// 白银之手新兵攻击力加成（`SILVER_HAND_RECRUIT_ATK_BUFF`，4805，37.2 玩家标签）。
    RecruitAtkBuff,
    /// 白银之手新兵生命值加成（`SILVER_HAND_RECRUIT_HP_BUFF`，4806，37.2 玩家标签）。
    RecruitHpBuff,
}

/// 玩家标签计数的已登记种类；未知 kind 丢弃。
pub const PLAYER_COUNTER_TAG_KINDS: [PlayerCounterTagKind; 26] = {
    use PlayerCounterTagKind as K;
    [
        K::Corpses,
        K::CorpsesSpent,
        K::Excavate,
        K::MaxResources,
        K::OverloadOwed,
        K::OverloadLocked,
        K::OverloadGame,
        K::HeroPower,
        K::Jade,
        K::Invoke,
        K::CthunAtk,
        K::CthunHp,
        K::CthunEye,
        K::CthunBody,
        K::CthunMaw,
        K::CthunHeart,
        K::Imbue,
        K::Starship,
        K::Herald,
        K::CthunAbilities,
        K::Healed,
        K::LeylineTrigger,
        K::Asteroid,
        K::AnimalCompanion,
        K::RecruitAtkBuff,
        K::RecruitHpBuff,
    ]
};

impl PlayerCounterTagKind {
    /// 序列化名。
    #[must_use]
    pub fn as_str(self) -> &'static str {
        use PlayerCounterTagKind as K;
        match self {
            K::Corpses => "corpses",
            K::CorpsesSpent => "corpsesSpent",
            K::Excavate => "excavate",
            K::MaxResources => "maxResources",
            K::OverloadOwed => "overloadOwed",
            K::OverloadLocked => "overloadLocked",
            K::OverloadGame => "overloadGame",
            K::HeroPower => "heroPower",
            K::Jade => "jade",
            K::Invoke => "invoke",
            K::CthunAtk => "cthunAtk",
            K::CthunHp => "cthunHp",
            K::CthunEye => "cthunEye",
            K::CthunBody => "cthunBody",
            K::CthunMaw => "cthunMaw",
            K::CthunHeart => "cthunHeart",
            K::Imbue => "imbue",
            K::Starship => "starship",
            K::Herald => "herald",
            K::CthunAbilities => "cthunAbilities",
            K::Healed => "healed",
            K::LeylineTrigger => "leylineTrigger",
            K::Asteroid => "asteroid",
            K::AnimalCompanion => "animalCompanion",
            K::RecruitAtkBuff => "recruitAtkBuff",
            K::RecruitHpBuff => "recruitHpBuff",
        }
    }

    /// 反查；未知 kind 返回 `None`。
    #[must_use]
    pub fn from_key(key: &str) -> Option<Self> {
        PLAYER_COUNTER_TAG_KINDS
            .into_iter()
            .find(|k| k.as_str() == key)
    }
}

pub(super) const FILE: &str = "specialCounters.json";
/// 规则文件的 schema 标识。
pub const SCHEMA: &str = "hearthmate.rules.specialCounters/1";

/// 计数器协同卡白名单与玩家标签映射（`data/rules/specialCounters.json`）。
#[derive(Debug, Clone, Default)]
pub struct SpecialCounterTables {
    tables: IndexMap<String, IndexSet<String>>,
    player_counter_tags: IndexMap<String, PlayerCounterTagKind>,
    icons: IndexMap<String, String>,
    class_icons: IndexMap<String, IndexMap<String, String>>,
    /// 登记头；文件没装上时为 `None`：表不登记。
    #[cfg(any(test, feature = "test-support"))]
    source: Option<TableSource>,
}

fn empty_set() -> &'static IndexSet<String> {
    static EMPTY: OnceLock<IndexSet<String>> = OnceLock::new();
    EMPTY.get_or_init(IndexSet::new)
}

impl SpecialCounterTables {
    pub(super) fn load(loader: &mut RuleLoader) -> Self {
        let file = loader.load_rule_file(FILE, SCHEMA);
        let raw = file.as_ref();
        let mut tables: IndexMap<String, IndexSet<String>> = IndexMap::new();
        // 段形态不对（整段不是对象）同样留痕
        if let Some(map) = loader.object_section(FILE, "tables", raw.and_then(|v| v.get("tables")))
        {
            for (name, value) in map {
                // 表名拼错：代码按名取表永远取不到，对应计数器静默变空
                if !COUNTER_TABLE_NAMES.contains(&name.as_str()) {
                    loader.note(
                        FILE,
                        format!("表名 {name} 不在 COUNTER_TABLE_NAMES 里，已忽略"),
                    );
                    continue;
                }
                // 不是 id 数组、数组里的非字符串项都留痕后按空表 / 丢该项降级
                let ids = loader.string_set_noted(FILE, &format!("tables.{name}"), Some(value));
                tables.insert(name.clone(), ids);
            }
        }
        if raw.is_some() {
            for name in COUNTER_TABLE_NAMES {
                if !tables.contains_key(name) {
                    loader.note(FILE, format!("缺表 {name}，按空表降级"));
                }
            }
        }
        // 未知计数器种类丢弃并留痕
        let mut player_counter_tags: IndexMap<String, PlayerCounterTagKind> = IndexMap::new();
        if let Some(map) = loader.object_section(
            FILE,
            "playerCounterTags",
            raw.and_then(|v| v.get("playerCounterTags")),
        ) {
            for (tag, value) in map {
                match value.as_str().and_then(PlayerCounterTagKind::from_key) {
                    Some(kind) => {
                        player_counter_tags.insert(tag.clone(), kind);
                    }
                    None => loader.note(
                        FILE,
                        format!("玩家标签 {tag} 的计数器种类 {value} 未知，已丢弃"),
                    ),
                }
            }
        }
        let mut icons: IndexMap<String, String> = IndexMap::new();
        if let Some(map) = loader.object_section(FILE, "icons", raw.and_then(|v| v.get("icons"))) {
            for (counter_key, value) in map {
                if let Some(cid) = value.as_str().filter(|s| !s.is_empty()) {
                    icons.insert(counter_key.clone(), cid.to_owned());
                } else {
                    loader.note(FILE, format!("icons.{counter_key} 不是非空字符串，已忽略"));
                }
            }
        }
        let mut class_icons: IndexMap<String, IndexMap<String, String>> = IndexMap::new();
        if let Some(map) =
            loader.object_section(FILE, "classIcons", raw.and_then(|v| v.get("classIcons")))
        {
            for (group, sub_val) in map {
                if let Some(sub_map) =
                    loader.object_section(FILE, &format!("classIcons.{group}"), Some(sub_val))
                {
                    let mut entries = IndexMap::new();
                    for (klass, val) in sub_map {
                        if let Some(cid) = val.as_str().filter(|s| !s.is_empty()) {
                            entries.insert(klass.to_ascii_uppercase(), cid.to_owned());
                        }
                    }
                    class_icons.insert(group.clone(), entries);
                }
            }
        }
        if let Some(doc) = raw {
            loader.verified_noted(FILE, None, Some(doc));
        }
        Self {
            tables,
            player_counter_tags,
            icons,
            class_icons,
            #[cfg(any(test, feature = "test-support"))]
            source: raw.map(|doc| TableSource::of(doc, Some(doc))),
        }
    }

    /// 按表名取白名单；表缺失时返回空集（逐表降级）。
    #[must_use]
    pub fn table(&self, name: &str) -> &IndexSet<String> {
        self.tables.get(name).unwrap_or_else(|| empty_set())
    }

    /// 全部白名单（键序 = JSON 键序）。
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn tables(&self) -> &IndexMap<String, IndexSet<String>> {
        &self.tables
    }

    /// 玩家实体标签 → 计数器种类（未知 kind 已丢弃）。
    #[must_use]
    pub fn player_counter_tags(&self) -> &IndexMap<String, PlayerCounterTagKind> {
        &self.player_counter_tags
    }

    /// 计数器代表插画卡号（`icons[counter_key]`）。
    #[must_use]
    pub fn icon_of(&self, counter_key: &str) -> Option<&str> {
        self.icons.get(counter_key).map(String::as_str)
    }

    /// 按职业区分的动态插画 / 衍生卡号（`classIcons[group][CLASS]`）。
    #[must_use]
    pub fn class_icon_of(&self, group: &str, klass: &str) -> Option<&str> {
        let sub = self.class_icons.get(group)?;
        sub.get(klass)
            .or_else(|| sub.get(&klass.to_ascii_uppercase()))
            .map(String::as_str)
    }

    /// 某分组全部按职业映射的衍生卡号（如 `classIcons.imbue` 全部 8 个灌注英雄技能）。
    #[must_use]
    pub fn class_icons_of(&self, group: &str) -> Vec<&str> {
        self.class_icons
            .get(group)
            .map(|sub| sub.values().map(String::as_str).collect())
            .unwrap_or_default()
    }

    /// 规则表登记。`src` 以 Firestone `counters/impl` 为准的表也写 HSJSON——
    /// id 与卡文都以 HSJSON 为核对源。
    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn rule_tables(&self) -> Vec<Result<RuleTable, RuleMetaError>> {
        const HSJSON: &str = "HSJSON enUS cards.json";
        const FS: &str = "Firestone 18.13.9 counters/impl + HSJSON enUS cards.json";
        const HDT_HSJSON: &str = "HDT CounterSystem (2026-09) + HSJSON enUS cards.json";
        const FS_19: &str = "Firestone 19.3.2 counters/impl + HSJSON enUS cards.json";
        let Some(source) = &self.source else {
            return Vec::new();
        };
        let v = source.verified.as_str();
        let mut out = Vec::new();
        // 闭包借走 `out`，登记完白名单后出作用域再追加两张代码常量表。
        {
            let mut push = |name: &str, src: &str, expect: RuleExpect| {
                out.push(rule_table(
                    name,
                    src,
                    v,
                    self.table(name).iter().cloned(),
                    Some(expect),
                    &source.game_build,
                ));
            };
            push(
                "DRAGON_COUNTER_CARDS",
                HSJSON,
                RuleExpect::text("(?i)dragon"),
            );
            push(
                "EXCAVATE_COUNTER_CARDS",
                HSJSON,
                RuleExpect::text("(?i)excavat"),
            );
            push(
                "CORPSE_COUNTER_CARDS",
                HSJSON,
                RuleExpect::text("(?i)corpse"),
            );
            push(
                "SCHOOL_COUNTER_CARDS",
                HSJSON,
                RuleExpect::text("(?i)spell school"),
            );
            push(
                "CTHUN_COUNTER_CARDS",
                FS,
                RuleExpect::name_or_text("(?i)c'thun"),
            );
            push(
                "CTHUN_SHATTERED_COUNTER_CARDS",
                FS,
                RuleExpect::name_or_text("(?i)shattered|piece.of.c'thun"),
            );
            push(
                "JADE_COUNTER_CARDS",
                FS,
                // 阿雅大佬可选翡翠硬币，主卡文只写 upgraded counterfeit。
                RuleExpect::name_or_text("(?i)jade").with_exceptions(&["JAIL_504"]),
            );
            // 本体（含升级）或祈求来源/协同；仅锁 DRAGONS 系列会漏掉写错 id 的无关随从。
            push(
                "GALAKROND_COUNTER_CARDS",
                FS,
                RuleExpect::name_or_text("(?i)galakrond|invok"),
            );
            push("POGO_COUNTER_CARDS", FS, RuleExpect::name("(?i)pogo"));
            push(
                "WATCH_POST_CARDS",
                FS,
                RuleExpect::name("(?i)watch post").with_types(&["MINION"]),
            );
            push(
                "WATCH_POST_COUNTER_CARDS",
                FS,
                RuleExpect::name_or_text("(?i)watch post"),
            );
            push("LIBRAM_CARDS", FS, RuleExpect::name("(?i)^libram of"));
            // 莉亚德琳复制「本局施放于友方角色的法术」，圣契正是这类；卡文不点名圣契。
            push(
                "LIBRAM_COUNTER_CARDS",
                FS,
                RuleExpect::name_or_text("(?i)libram").with_exceptions(&["BT_334"]),
            );
            push(
                "RELIC_CARDS",
                FS,
                RuleExpect::name("(?i)^relic of").with_types(&["SPELL"]),
            );
            // 遗物流派整套出自「纳斯利亚堡的悬案」（REVENDRETH）；工匠希莫斯三张的 HSJSON
            // 卡文是 {0}{1}{2} 模板占位符，卡文匹配对它们无意义，改用系列锁表。
            push("RELIC_COUNTER_CARDS", FS, RuleExpect::set("REVENDRETH"));
            push(
                "ABYSSAL_COUNTER_CARDS",
                FS,
                RuleExpect::text("(?i)abyssal curse"),
            );
            push(
                "ABYSSAL_CURSE_TOKENS",
                FS,
                RuleExpect::name("(?i)^abyssal curse$"),
            );
            push(
                "SPELLS_PLAYED_COUNTER_CARDS",
                FS,
                RuleExpect::text("(?i)spell"),
            );
            push("COMBO_COUNTER_CARDS", FS, RuleExpect::text("(?i)combo"));
            push(
                "OTHER_CLASS_COUNTER_CARDS",
                FS,
                RuleExpect::text("(?i)class"),
            );
            push("SHUFFLED_COUNTER_CARDS", FS, RuleExpect::text("(?i)shuffl"));
            push(
                "DISCOVER_COUNTER_CARDS",
                FS,
                RuleExpect::text("(?i)discover"),
            );
            push(
                "HERO_ATTACK_COUNTER_CARDS",
                FS,
                RuleExpect::text("(?i)attack"),
            );
            push(
                "ELEMENTAL_STREAK_COUNTER_CARDS",
                FS,
                RuleExpect::text("(?i)elemental"),
            );
            push(
                "LOCATIONS_USED_COUNTER_CARDS",
                FS,
                RuleExpect::text("(?i)location"),
            );
            push(
                "DAMAGE_ON_TURN_COUNTER_CARDS",
                FS,
                RuleExpect::text("(?i)damage"),
            );
            push(
                "DRAGONS_SUMMONED_COUNTER_CARDS",
                FS,
                RuleExpect::text("(?i)dragon"),
            );
            push(
                "PIRATES_SUMMONED_COUNTER_CARDS",
                FS,
                RuleExpect::text("(?i)pirate"),
            );
            push(
                "TREANT_TOKEN_IDS",
                "Firestone card data 256589 isTreant + HSJSON enUS cards.json",
                RuleExpect::name(r"(?i)\btreant\b").with_types(&["MINION"]),
            );
            push("TREANT_COUNTER_CARDS", FS, RuleExpect::text("(?i)treant"));
            push(
                "TREANT_DEAD_COUNTER_CARDS",
                FS,
                RuleExpect::text("(?i)treant"),
            );
            push(
                "EARTHEN_GOLEM_IDS",
                HSJSON,
                RuleExpect::name("(?i)^earthen golem$").with_types(&["MINION"]),
            );
            // 卡文写的是 "Earthen"（衍生物名才是 Earthen Golem），别把 golem 也要求上。
            push(
                "EARTHEN_GOLEM_COUNTER_CARDS",
                FS,
                RuleExpect::name_or_text("(?i)earthen"),
            );
            push(
                "VOLATILE_SKELETON_IDS",
                HSJSON,
                RuleExpect::name("(?i)^volatile skeleton$").with_types(&["MINION"]),
            );
            // 不稳定的骷髅流派整套出自 REVENDRETH；克尔苏加德两形态卡文同为模板占位符。
            push(
                "VOLATILE_SKELETON_COUNTER_CARDS",
                FS,
                RuleExpect::set("REVENDRETH"),
            );
            push(
                "ELWYNN_BOAR_IDS",
                FS,
                RuleExpect::name("(?i)^elwynn boar$").with_types(&["MINION"]),
            );
            push(
                "CHAOTIC_TENDRIL_IDS",
                FS,
                RuleExpect::name("(?i)^chaotic tendril$"),
            );
            push(
                "CHAOTIC_TENDRIL_COUNTER_CARDS",
                FS,
                // 泰坦尤格的 Tentacle Swarm 技能生成触须，主卡文不列技能。
                RuleExpect::name_or_text("(?i)tendril").with_exceptions(&["YOG_516"]),
            );
            push(
                "CEASELESS_COUNTER_CARDS",
                FS,
                RuleExpect::name("(?i)ceaseless expanse"),
            );
            push(
                "DRAGONS_IN_HAND_COUNTER_CARDS",
                FS,
                RuleExpect::text("(?i)dragon"),
            );
            push(
                "NOT_IN_DECK_COUNTER_CARDS",
                FS,
                RuleExpect::text("(?i)didn't start in your deck"),
            );
            push(
                "OVERLOAD_GAME_COUNTER_CARDS",
                FS,
                RuleExpect::text("(?i)overload"),
            );
            push(
                "SPELL_MANA_COUNTER_CARDS",
                FS,
                RuleExpect::text("(?i)spells"),
            );
            // 圣契减费 Auto 的激活牌也登记为规则表，参加 id 与卡文校验。
            push(
                "LIBRAM_REDUCTION_COUNTER_CARDS",
                FS,
                RuleExpect::name_or_text("(?i)libram"),
            );
            push("IMBUE_COUNTER_CARDS", HSJSON, RuleExpect::text("(?i)imbue"));
            push(
                "STARSHIP_COUNTER_CARDS",
                HSJSON,
                RuleExpect::name_or_text("(?i)starship"),
            );
            // 六张巨型士兵传说的卡文写的是 Colossal（兆示召唤 / 升级的正是它们）
            push(
                "HERALD_COUNTER_CARDS",
                HDT_HSJSON,
                RuleExpect::text(r"(?i)\bherald\b|colossal"),
            );
            push(
                "KINDRED_COUNTER_CARDS",
                HSJSON,
                RuleExpect::text("(?i)kindred"),
            );
            push(
                "RAFAAM_TOKEN_IDS",
                HDT_HSJSON,
                RuleExpect::name("(?i)r'?a?faam").with_types(&["MINION"]),
            );
            push(
                "RAFAAM_COUNTER_CARDS",
                HSJSON,
                RuleExpect::name("(?i)^timethief rafaam$"),
            );
            // Sayge / Product 9 / Starstrung Bow（HSJSON 256589：DMF_109 / MIS_914 / TTN_088）
            push(
                "SECRETS_TRIGGERED_COUNTER_CARDS",
                HDT_HSJSON,
                RuleExpect::text("(?i)secret.*trigger"),
            );
            // 克苏恩，帝国之眼 + 6 张「选择触发一项克苏恩技能」（hsdata `OLD_GOD_CTHUN_TOOLTIP`）
            push(
                "CTHUN_ABILITY_COUNTER_CARDS",
                HSJSON,
                RuleExpect::text("(?i)c'thun"),
            );
            // `card-support-questions.md` Q17：愤怒残魂 / 火山邪木按本回合、矿坑老板雷斯卡按本局（HDT `MinionsDied*`）
            push(
                "DIED_ALL_COUNTER_CARDS",
                HDT_HSJSON,
                RuleExpect::text(r"(?i)each\s+minion\s+that('s\s+|\s+)died\s+this\s+(turn|game)"),
            );
            // `card-support-questions.md` Q17：戈霍恩（HDT `BloodRunesPlayedCounter`）
            push(
                "BLOOD_RUNES_COUNTER_CARDS",
                HDT_HSJSON,
                RuleExpect::text("(?i)blood runes you.ve played"),
            );
            // `card-support-questions.md` Q17 第 2 批：虚空灵魂 / 被绑的大法师 / 伊森德雷 / 奥兰纳 / 巨像（HDT 同名计数器）
            push(
                "VOID_SOUL_IDS",
                HDT_HSJSON,
                RuleExpect::name("(?i)^void soul$").with_types(&["SPELL"]),
            );
            push(
                "VOID_SOUL_COUNTER_CARDS",
                HDT_HSJSON,
                RuleExpect::name_or_text("(?i)void soul"),
            );
            push(
                "CAPTURED_ARCHMAGE_IDS",
                HDT_HSJSON,
                RuleExpect::name("(?i)^captured archmage$").with_types(&["MINION"]),
            );
            push(
                "YSONDRE_IDS",
                HDT_HSJSON,
                RuleExpect::name("(?i)^ysondre$").with_types(&["MINION"]),
            );
            push(
                "BIG_SPELLS_COUNTER_CARDS",
                HDT_HSJSON,
                RuleExpect::text(r"(?i)spell you cast this game that costs \(5\) or more"),
            );
            // PROTOSS 是 CardDefs 标签，HSJSON 没有，只能按系列 + 类型核对
            push(
                "PROTOSS_SPELL_IDS",
                HDT_HSJSON,
                RuleExpect::set("SPACE").with_types(&["SPELL"]),
            );
            push(
                "COLOSSUS_COUNTER_CARDS",
                HDT_HSJSON,
                RuleExpect::text("(?i)protoss (spells you cast|minions)"),
            );
            // `card-support-questions.md` Q17 第 3 批：死亡之翼减费 / 友方攻击 / 野兽进场 / 葛拉卡 / 基尔加丹 / 对角色施法（HDT 同名计数器）
            push(
                "DEATHWING_DISCOUNT_ENCHANTMENTS",
                HDT_HSJSON,
                RuleExpect::name("(?i)^ultraxion heralded$").with_types(&["ENCHANTMENT"]),
            );
            push(
                "DEATHWING_COUNTER_CARDS",
                HDT_HSJSON,
                RuleExpect::name_or_text("(?i)deathwing"),
            );
            push(
                "FRIENDLY_ATTACKS_COUNTER_CARDS",
                HDT_HSJSON,
                RuleExpect::text("(?i)each time a friendly character attacked"),
            );
            push(
                "BEASTS_SUMMONED_COUNTER_CARDS",
                HDT_HSJSON,
                RuleExpect::text(r"(?i)each beast you.ve\s+summoned"),
            );
            push(
                "GOLAKKA_IDS",
                HDT_HSJSON,
                RuleExpect::name("(?i)^dive the golakka depths$").with_types(&["SPELL"]),
            );
            push(
                "KILJAEDEN_PORTAL_IDS",
                HDT_HSJSON,
                RuleExpect::name("(?i)^kil.jaeden.s portal$").with_types(&["ENCHANTMENT"]),
            );
            push(
                "KILJAEDEN_IDS",
                HDT_HSJSON,
                RuleExpect::name("(?i)^kil.jaeden$").with_types(&["MINION"]),
            );
            push(
                "TARGET_SPELLS_COUNTER_CARDS",
                HDT_HSJSON,
                RuleExpect::text("(?i)spell you.ve cast on characters"),
            );
            // `card-support-questions.md` Q17 第 4 批：治疗量 / 星界自动机 / 青玉展品 / 白银之手新兵增益（HDT 同名计数器）
            push(
                "AMOUNT_HEALED_COUNTER_CARDS",
                HDT_HSJSON,
                RuleExpect::text("(?i)restored 5 health this game"),
            );
            push(
                "ASTRAL_AUTOMATON_ENCHANTMENTS",
                HDT_HSJSON,
                RuleExpect::name("(?i)^defense matrix online$").with_types(&["ENCHANTMENT"]),
            );
            push(
                "ASTRAL_AUTOMATON_COUNTER_CARDS",
                HDT_HSJSON,
                RuleExpect::name("(?i)^astral automaton$").with_types(&["MINION"]),
            );
            push(
                "JADE_DISPLAY_ENCHANTMENTS",
                HDT_HSJSON,
                RuleExpect::text("(?i)jade displays this game have").with_types(&["ENCHANTMENT"]),
            );
            push(
                "JADE_DISPLAY_COUNTER_CARDS",
                HDT_HSJSON,
                RuleExpect::name("(?i)^jade display$").with_types(&["MINION"]),
            );
            push(
                "RECRUIT_ATTACK_ENCHANTMENTS",
                HDT_HSJSON,
                RuleExpect::text(r"(?i)silver hand recruits have \+1(/\+1| attack)")
                    .with_types(&["ENCHANTMENT"]),
            );
            push(
                "RECRUIT_HEALTH_ENCHANTMENTS",
                HDT_HSJSON,
                RuleExpect::text(r"(?i)silver hand recruits have \+1(/\+1| health)")
                    .with_types(&["ENCHANTMENT"]),
            );
            push(
                "RECRUIT_BUFF_COUNTER_CARDS",
                HDT_HSJSON,
                RuleExpect::text("(?i)give your silver hand recruits"),
            );
            // `card-support-questions.md` Q17 第 5a 批：星灵减费 / 阿沙隆 / 魔网（HDT 同名计数器）
            push(
                "PROTOSS_DISCOUNT_ENCHANTMENTS",
                HDT_HSJSON,
                RuleExpect::name("(?i)^psionic power$").with_types(&["ENCHANTMENT"]),
            );
            push(
                "PROTOSS_DOUBLE_DISCOUNT_CREATORS",
                HDT_HSJSON,
                RuleExpect::name("(?i)^artanis$").with_types(&["HERO"]),
            );
            // PROTOSS 是 CardDefs 标签，HSJSON 没有，只能按系列 + 类型核对（同 `PROTOSS_SPELL_IDS`）
            push(
                "PROTOSS_COUNTER_CARDS",
                HDT_HSJSON,
                RuleExpect::set("SPACE").with_types(&["MINION", "SPELL", "HERO", "LOCATION"]),
            );
            push(
                "PROTOSS_TEMP_DISCOUNT_ENCHANTMENTS",
                FS_19,
                RuleExpect::name("(?i)^warp conduit$").with_types(&["ENCHANTMENT"]),
            );
            push(
                "MENAGERIE_COUNTER_CARDS",
                FS_19,
                RuleExpect::text(r"(?i)(unique|different)\s+types?|type\s+you\s+haven.t\s+played"),
            );
            push(
                "HOLY_COUNTER_CARDS",
                FS_19,
                RuleExpect::text(r"(?i)each\s+holy\s+spell\s+you.ve\s+cast"),
            );
            push(
                "ASHALON_ENCHANTMENTS",
                HDT_HSJSON,
                RuleExpect::name("(?i)^perfect evolution$").with_types(&["ENCHANTMENT"]),
            );
            push(
                "LEYLINE_COST_ENCHANTMENTS",
                HDT_HSJSON,
                RuleExpect::name("(?i)^unblock leyline$").with_types(&["ENCHANTMENT"]),
            );
            push(
                "LEYLINE_COUNTER_CARDS",
                HDT_HSJSON,
                RuleExpect::name_or_text("(?i)leyline"),
            );
            // 英雄技能次数 / 友方随从阵亡两枚现成计数器的自动显示表
            //（Firestone 19.3.2 `hero-power-used.ts` / `friendly-minions-dead-this-game.ts` 的 `cards`）
            push(
                "HERO_POWER_COUNTER_CARDS",
                FS_19,
                RuleExpect::text("(?i)each time you used your hero power this game"),
            );
            push(
                "DIED_COUNTER_CARDS",
                FS_19,
                RuleExpect::text(
                    r"(?i)friendly\s+minions?\s+(that\s+|have\s+)?died\s+this\s+(game|turn)",
                ),
            );
            // 亚基巨怪（Firestone `aqirGoliath`）/ 狡诈的郊狼（Firestone `heroDamageInstancesThisTurn`）
            push(
                "COMBO_THIS_TURN_COUNTER_CARDS",
                FS_19,
                RuleExpect::text("(?i)combo card played this turn"),
            );
            push(
                "ENEMY_HERO_HITS_COUNTER_CARDS",
                FS_19,
                RuleExpect::text("(?i)each time the enemy hero took damage this turn"),
            );
            // 此前写死在 `tracker/counters.rs` / `tracker/views.rs` 的三组古神 id
            push(
                "DEATHRATTLE_SUMMONS_COUNTER_CARDS",
                HSJSON,
                RuleExpect::text("(?i)deathrattle minion you.ve\\s+summoned this game"),
            );
            push(
                "MINION_MANA_COUNTER_CARDS",
                HSJSON,
                RuleExpect::text("(?i)spent 30 mana on minions"),
            );
            push(
                "OLD_GOD_IDS",
                HSJSON,
                RuleExpect::text("(?i)old god").with_types(&["MINION"]),
            );
            // 弃牌、邪能法术与雷弗拉尔激活表，来源为 Firestone 19.3.2
            // cardsDiscarded / felSpells / renferalTheMalignant 计数器。
            push(
                "DISCARDED_COUNTER_CARDS",
                FS_19,
                RuleExpect::text("(?i)card you.ve discarded this game"),
            );
            push(
                "FEL_SPELLS_COUNTER_CARDS",
                FS_19,
                RuleExpect::text("(?i)fel spell you.ve cast this game"),
            );
            push(
                "RENFERAL_IDS",
                FS_19,
                RuleExpect::name("(?i)^renferal, the malignant$").with_types(&["MINION"]),
            );
            // `card-support-questions.md` Q17：塔雅·陆行（对手侧自动显示的依据）与动物伙伴
            //（HDT `ExtraAnimalCompanionCounter` / `AnimalCompanionCounter`、Firestone `animal-companion-buffs.ts`）
            push(
                "TALYA_IDS",
                HDT_HSJSON,
                RuleExpect::name("(?i)^talya earthstrider$").with_types(&["MINION"]),
            );
            // 锐目侦察兵：查询牌库顶单张候选的规则表。
            push(
                "LOOKOUT_IDS",
                HSJSON,
                RuleExpect::text("(?i)i know its name").with_types(&["MINION"]),
            );
            push(
                "ANIMAL_COMPANION_UPGRADE_IDS",
                HDT_HSJSON,
                RuleExpect::text("(?i)replace your future animal companions"),
            );
            push(
                "ANIMAL_COMPANION_COUNTER_CARDS",
                HDT_HSJSON,
                RuleExpect::text("(?i)(animal|beast) companion"),
            );
            // 2 费打出的牌数（HDT `CardsPlayedFor2ManaCounter.RelatedCards`）：两张卡文都写「for 2 Mana」
            push(
                "TWO_MANA_COUNTER_CARDS",
                HDT_HSJSON,
                RuleExpect::text("(?i)for 2 mana"),
            );
            const FS_195: &str = "Firestone 19.5.10 counters/impl + HSJSON enUS cards.json";
            push(
                "DARK_GIFTS_COUNTER_CARDS",
                FS_195,
                RuleExpect::text("(?i)dark gift"),
            );
            push(
                "DARK_GIFT_TOKEN_IDS",
                FS_195,
                RuleExpect::set("EMERALD_DREAM").with_types(&["SPELL"]),
            );
            push(
                "DARK_GIFT_ENCHANTMENT_IDS",
                FS_195,
                RuleExpect::set("EMERALD_DREAM").with_types(&["ENCHANTMENT"]),
            );
            push(
                "WINDRUNNER_SISTERS_IDS",
                FS_195,
                RuleExpect::name("(?i)sylvanas|alleria|vereesa").with_types(&["MINION"]),
            );
            push(
                "BASHANA_IDS",
                FS_195,
                RuleExpect::name("(?i)^bashana runetotem$").with_types(&["MINION"]),
            );
            push(
                "BASHANA_TREANT_IDS",
                FS_195,
                RuleExpect::name("(?i)^treant$").with_types(&["MINION"]),
            );
            push(
                "STARSHIPS_LAUNCHED_COUNTER_CARDS",
                FS_195,
                RuleExpect::text("(?i)launched.*starship|starship.*launched"),
            );
            push(
                "COLOSSUS_OF_THE_COLD_IDS",
                FS_195,
                RuleExpect::name("(?i)^colossus of the cold$").with_types(&["MINION"]),
            );
            push(
                "CTHUN_COST_COUNTER_CARDS",
                FS_195,
                RuleExpect::name_or_text("(?i)c'thun"),
            );
            push(
                "TENTACLE_LASH_IDS",
                FS_195,
                RuleExpect::name("(?i)^tentacle lash$").with_types(&["WEAPON"]),
            );
            push(
                "SPELLWEAVERS_BRILLIANCE_IDS",
                FS_195,
                RuleExpect::text("(?i)damage you dealt with spells this turn"),
            );
            push(
                "DAMAGE_TAKEN_THIS_TURN_COUNTER_CARDS",
                FS_195,
                RuleExpect::text(r"(?i)damage your hero\s+has taken this turn"),
            );
            push(
                "TABLE_FLIP_IDS",
                FS_195,
                RuleExpect::name("(?i)^table flip$").with_types(&["SPELL"]),
            );
            push(
                "QUEENSGUARD_COUNTER_CARDS",
                FS_195,
                RuleExpect::text(
                    r"(?i)spells?\s+you.ve\s+cast(\s+\d+\s+other\s+spells)?\s+this\s+turn|cast\s+3\s+other\s+spells\s+this\s+turn",
                ),
            );
            push(
                "HERO_POWER_DAMAGE_COUNTER_CARDS",
                FS_195,
                RuleExpect::text("(?i)hero power.*damage|dealt.*damage with your hero power"),
            );
            push(
                "TOTEMS_SUMMONED_COUNTER_CARDS",
                FS_195,
                RuleExpect::text("(?i)totem you.ve summoned this game"),
            );
            push(
                "OUTCAST_COUNTER_CARDS",
                FS_195,
                RuleExpect::text("(?i)outcast.*played this game"),
            );
            push(
                "CHAINED_GUARDIAN_IDS",
                FS_195,
                RuleExpect::name("(?i)^chained guardian$").with_types(&["MINION"]),
            );
            push(
                "PLAGUE_TOKEN_IDS",
                FS_195,
                RuleExpect::name("(?i)plague$").with_types(&["SPELL"]),
            );
            push(
                "WEAPONS_EQUIPPED_COUNTER_CARDS",
                FS_195,
                RuleExpect::text("(?i)weapon you.ve equipped this game"),
            );
            push(
                "FROST_SPELLS_COUNTER_CARDS",
                FS_195,
                RuleExpect::text("(?i)frost spell you.ve cast this game"),
            );
            push(
                "FLESH_GIANT_IDS",
                FS_195,
                RuleExpect::name("(?i)^flesh giant$").with_types(&["MINION"]),
            );
            push(
                "GARDENS_GRACE_IDS",
                FS_195,
                RuleExpect::name("(?i)^the garden's grace$").with_types(&["SPELL"]),
            );
            push(
                "SHIRVALLAH_IDS",
                FS_195,
                RuleExpect::name("(?i)^shirvallah, the tiger$").with_types(&["MINION"]),
            );
            push(
                "LIGHTRAY_IDS",
                FS_195,
                RuleExpect::name("(?i)^lightray$").with_types(&["MINION"]),
            );
            push(
                "THIRSTY_DRIFTER_IDS",
                FS_195,
                RuleExpect::name("(?i)^thirsty drifter$").with_types(&["MINION"]),
            );
            push(
                "OVERLOAD_CARDS_PLAYED_COUNTER_CARDS",
                FS_195,
                RuleExpect::text("(?i)overload.*card you played this game"),
            );
            push(
                "OVERDRAFT_IDS",
                FS_195,
                RuleExpect::name("(?i)^overdraft$").with_types(&["SPELL"]),
            );
            push(
                "SPELLS_ON_FRIENDLY_COUNTER_CARDS",
                FS_195,
                RuleExpect::text("(?i)spell you.ve cast on friendly characters"),
            );
            push(
                "NON_CLASS_ADDED_COUNTER_CARDS",
                FS_195,
                RuleExpect::text("(?i)non-rogue class card added to your hand"),
            );
            push(
                "DAMAGE_TO_OPP_THIS_TURN_COUNTER_CARDS",
                FS_195,
                RuleExpect::text("(?i)damage dealt to your opponent this turn"),
            );
            push(
                "BOLNER_IDS",
                FS_195,
                RuleExpect::name("(?i)^bolner hammerbeak$").with_types(&["MINION"]),
            );
            push(
                "BONELORD_FROSTWHISPER_IDS",
                FS_195,
                RuleExpect::name("(?i)^bonelord frostwhisper$").with_types(&["MINION"]),
            );
            push(
                "HODIR_IDS",
                FS_195,
                RuleExpect::name("(?i)^hodir, father of giants$").with_types(&["MINION"]),
            );
            push(
                "HODIR_ENCHANTMENT_IDS",
                FS_195,
                RuleExpect::name("(?i)^giantize!$").with_types(&["ENCHANTMENT"]),
            );
            push(
                "FREEBIRD_IDS",
                FS_195,
                RuleExpect::name("(?i)^freebird$").with_types(&["MINION"]),
            );
            push(
                "KAELTHAS_IDS",
                FS_195,
                RuleExpect::name("(?i)^kael'thas sunstrider$").with_types(&["MINION"]),
            );
            push(
                "CRASH_OF_THUNDER_IDS",
                FS_195,
                RuleExpect::name("(?i)^crash of thunder$").with_types(&["SPELL"]),
            );
            push(
                "CTHUN_BODY_IDS",
                FS_195,
                RuleExpect::name("(?i)^c'thun$").with_types(&["MINION"]),
            );
            push(
                "JADE_GOLEM_TOKEN_IDS",
                FS_195,
                RuleExpect::name("(?i)^jade golem$").with_types(&["MINION"]),
            );
            push(
                "RECRUIT_TOKEN_IDS",
                FS_195,
                RuleExpect::name("(?i)^silver hand recruit$").with_types(&["MINION"]),
            );
            push(
                "ASTEROID_TOKEN_IDS",
                FS_195,
                RuleExpect::name("(?i)^asteroid$").with_types(&["SPELL"]),
            );
            push(
                "ANIMAL_COMPANION_BASE_TOKENS",
                FS_195,
                RuleExpect::name("(?i)^(huffer|misha|leokk)$").with_types(&["MINION"]),
            );
            push(
                "ANACHRONOS_IDS",
                FS_195,
                RuleExpect::name("(?i)^anachronos$").with_types(&["MINION"]),
            );
            push(
                "ANACHRONOS_ENCHANTMENT_IDS",
                FS_195,
                RuleExpect::name("(?i)^time travel$").with_types(&["ENCHANTMENT"]),
            );
            push(
                "RUNI_GUARDIAN_IDS",
                FS_195,
                RuleExpect::name("(?i)^runi, temporal guardian$").with_types(&["MINION"]),
            );
            push(
                "RUNI_GUARDIAN_ENCHANTMENT_IDS",
                FS_195,
                RuleExpect::name("(?i)^temporal traversal$").with_types(&["ENCHANTMENT"]),
            );
            push(
                "ELIZA_GOREBLADE_IDS",
                FS_195,
                RuleExpect::name("(?i)^eliza goreblade$").with_types(&["MINION"]),
            );
            push(
                "ELIZA_GOREBLADE_ENCHANTMENT_IDS",
                FS_195,
                RuleExpect::name("(?i)^vitality shift$").with_types(&["ENCHANTMENT"]),
            );
            push(
                "AZALINA_SOULSEVER_IDS",
                FS_195,
                RuleExpect::name("(?i)^azalina soulsever$").with_types(&["MINION"]),
            );
            push(
                "BONELORD_ENCHANTMENT_IDS",
                FS_195,
                RuleExpect::text("(?i)dies in (3|@) turns").with_types(&["ENCHANTMENT"]),
            );
            push(
                "ANIMAL_COMPANION_SUMMON_CARDS",
                FS_195,
                RuleExpect::text("(?i)(animal|beast) companion"),
            );
            push(
                "DISCOVER_OPP_RELEVANT_CARDS",
                FS_195,
                RuleExpect::text("(?i)discover"),
            );
        }
        {
            let mut icon_ids = IndexSet::new();
            for cid in self.icons.values() {
                icon_ids.insert(cid.clone());
            }
            for sub in self.class_icons.values() {
                for cid in sub.values() {
                    icon_ids.insert(cid.clone());
                }
            }
            if !icon_ids.is_empty() {
                out.push(rule_table(
                    "COUNTER_ICON_CARDS",
                    "Firestone 19.5.10 counters/impl + HSJSON enUS cards.json",
                    v,
                    icon_ids,
                    Some(RuleExpect::types(&[
                        "MINION",
                        "SPELL",
                        "WEAPON",
                        "HERO",
                        "LOCATION",
                        "HERO_POWER",
                    ])),
                    &source.game_build,
                ));
            }
        }
        // 两张「圣契减费来源」表的 id 是代码常量（不来自 JSON），因此不走上面的闭包。
        out.push(rule_table(
            "LIBRAM_REDUCTION_ON_PLAY",
            FS,
            v,
            LIBRAM_REDUCTION_ON_PLAY
                .iter()
                .map(|(id, _)| (*id).to_owned()),
            Some(RuleExpect::text("(?i)libram")),
            &source.game_build,
        ));
        out.push(rule_table(
            "LIBRAM_REDUCTION_ON_DEATH",
            FS,
            v,
            LIBRAM_REDUCTION_ON_DEATH
                .iter()
                .map(|(id, _)| (*id).to_owned()),
            Some(RuleExpect {
                mechanic: Some("DEATHRATTLE".to_owned()),
                text_pattern: Some("(?i)libram".to_owned()),
                ..RuleExpect::default()
            }),
            &source.game_build,
        ));
        out
    }
}

/// 为每张白名单生成 snake_case 访问器。
macro_rules! counter_tables {
    ($($(#[$doc:meta])* $method:ident => $key:literal,)*) => {
        impl SpecialCounterTables {
            $(
                $(#[$doc])*
                #[must_use]
                pub fn $method(&self) -> &IndexSet<String> {
                    self.table($key)
                }
            )*
        }

        /// 全部白名单表名（与 `data/rules/specialCounters.json` 的 `tables` 键同集）。
        pub const COUNTER_TABLE_NAMES: [&str; 154] = [$($key,)*];
    };
}

counter_tables! {
    /// 龙打出计数：Firestone 同源核实卡。
    dragon_counter_cards => "DRAGON_COUNTER_CARDS",
    /// 挖掘层级计数：卡文含 Excavate a treasure / you've Excavated / you Excavate。
    /// 不含仅名字撞车的 Excavated Evil（LOE_111）与 Dredge 的 Excavation Specialist（TSC_911）。
    excavate_counter_cards => "EXCAVATE_COUNTER_CARDS",
    /// 尸体计数协同：非死亡骑士职业也会消耗尸体的已核实卡（DK 本体走职业 Auto）。
    corpse_counter_cards => "CORPSE_COUNTER_CARDS",
    /// 学派计数协同：卡文含 spell school(s) you've cast this game / haven't cast this game。
    school_counter_cards => "SCHOOL_COUNTER_CARDS",
    /// 古神克苏恩（OG / 时光之穴）协同。不含破碎的克苏恩（DMF_254，走碎片计数）。
    cthun_counter_cards => "CTHUN_COUNTER_CARDS",
    /// 破碎的克苏恩本体与四张入手碎片（完成进度走 `PLAYED_CTHUN_*` 标签）。
    cthun_shattered_counter_cards => "CTHUN_SHATTERED_COUNTER_CARDS",
    /// 青玉魔像召唤卡。
    jade_counter_cards => "JADE_COUNTER_CARDS",
    /// 迦拉克隆本体（含升级）+ 祈求协同。
    galakrond_counter_cards => "GALAKROND_COUNTER_CARDS",
    /// 弹跳机器人（构筑 BOT_283；不含战棋 BGS_028）。
    pogo_counter_cards => "POGO_COUNTER_CARDS",
    /// 岗哨召唤计数：三座岗哨本身。
    watch_post_cards => "WATCH_POST_CARDS",
    /// 岗哨 Auto：岗哨 + 卡戈尔。
    watch_post_counter_cards => "WATCH_POST_COUNTER_CARDS",
    /// 圣契打出计数（Firestone `LIBRAM_IDS`，不含剧情 / 佣兵）。
    libram_cards => "LIBRAM_CARDS",
    /// 圣契 Auto：圣契、检索 / 生成 / 减费来源与莉亚德琳。
    libram_counter_cards => "LIBRAM_COUNTER_CARDS",
    /// 遗物打出计数（Firestone `RELIC_IDS`）。
    relic_cards => "RELIC_CARDS",
    /// 遗物 Auto：遗物、工匠希莫斯与遗物宝库。
    relic_counter_cards => "RELIC_COUNTER_CARDS",
    /// 深渊诅咒生成源：邪教徒、深渊波流、拖入深渊与扎库尔。
    abyssal_counter_cards => "ABYSSAL_COUNTER_CARDS",
    /// 深渊诅咒手牌衍生物。
    abyssal_curse_tokens => "ABYSSAL_CURSE_TOKENS",
    /// 本局法术总数协同。
    spells_played_counter_cards => "SPELLS_PLAYED_COUNTER_CARDS",
    /// Sayge / Product 9 / Starstrung Bow：实际触发次数或不同身份。
    secrets_triggered_counter_cards => "SECRETS_TRIGGERED_COUNTER_CARDS",
    /// 连击牌计数协同（Rhyme Spinner）。
    combo_counter_cards => "COMBO_COUNTER_CARDS",
    /// 他职业牌计数协同（Snatch and Grab / Contraband Stash）。
    other_class_counter_cards => "OTHER_CLASS_COUNTER_CARDS",
    /// 洗入牌库次数协同。
    shuffled_counter_cards => "SHUFFLED_COUNTER_CARDS",
    /// 发现次数协同（Alien Encounters）。
    discover_counter_cards => "DISCOVER_COUNTER_CARDS",
    /// 英雄攻击次数协同（哮雷龙鹰 / 裂魔者库尔特鲁斯）。
    hero_attack_counter_cards => "HERO_ATTACK_COUNTER_CARDS",
    /// 元素连续回合协同（补 Lamplighter VAC_442）。
    elemental_streak_counter_cards => "ELEMENTAL_STREAK_COUNTER_CARDS",
    /// 地标使用次数协同（Seaside Giant）。
    locations_used_counter_cards => "LOCATIONS_USED_COUNTER_CARDS",
    /// 己方回合受伤点数的整局合计；不混入受伤次数或任务阶段进度。
    damage_on_turn_counter_cards => "DAMAGE_ON_TURN_COUNTER_CARDS",
    /// 龙召唤数协同（Fye）。
    dragons_summoned_counter_cards => "DRAGONS_SUMMONED_COUNTER_CARDS",
    /// 海盗召唤数协同（Hooktusk）。
    pirates_summoned_counter_cards => "PIRATES_SUMMONED_COUNTER_CARDS",
    /// 树人衍生物全集（HSJSON name=Treant 的随从，含佣兵 / 剧情变体）。
    treant_token_ids => "TREANT_TOKEN_IDS",
    /// 树人召唤协同（Cultivation 栽培）。
    treant_counter_cards => "TREANT_COUNTER_CARDS",
    /// 树人阵亡协同（Splintered Reality / Mulchmuncher）。
    treant_dead_counter_cards => "TREANT_DEAD_COUNTER_CARDS",
    /// 土灵魔像衍生物（TTN_900t）。
    earthen_golem_ids => "EARTHEN_GOLEM_IDS",
    /// 土灵魔像召唤协同。
    earthen_golem_counter_cards => "EARTHEN_GOLEM_COUNTER_CARDS",
    /// 不稳定的骷髅衍生物。
    volatile_skeleton_ids => "VOLATILE_SKELETON_IDS",
    /// 不稳定的骷髅阵亡协同（克尔苏加德两形态）。
    volatile_skeleton_counter_cards => "VOLATILE_SKELETON_COUNTER_CARDS",
    /// 艾尔文野猪（自身即协同：10 只阵亡装备巨剑）。
    elwynn_boar_ids => "ELWYNN_BOAR_IDS",
    /// 混乱触须本体（YOG_514），生成来源走独立协同表。
    chaotic_tendril_ids => "CHAOTIC_TENDRIL_IDS",
    /// 混乱触须协同。
    chaotic_tendril_counter_cards => "CHAOTIC_TENDRIL_COUNTER_CARDS",
    /// 无界空宇（基础费 100，双方抽 / 用 / 毁事件各减 1）。
    ceaseless_counter_cards => "CEASELESS_COUNTER_CARDS",
    /// 手牌龙数协同（Fly Off the Shelves）。
    dragons_in_hand_counter_cards => "DRAGONS_IN_HAND_COUNTER_CARDS",
    /// 非起始卡组牌协同（法力巨人 / 科技恐龙）。
    not_in_deck_counter_cards => "NOT_IN_DECK_COUNTER_CARDS",
    /// 本局过载总量协同（Haywire Hornswog）。
    overload_game_counter_cards => "OVERLOAD_GAME_COUNTER_CARDS",
    /// 纳迦巨人协同；徽章含 20 减法术花费的费用，不能混入基础费 25 的西瓦尔拉。
    spell_mana_counter_cards => "SPELL_MANA_COUNTER_CARDS",
    /// 圣契减费 Auto：圣契本体 + 减费源。
    libram_reduction_counter_cards => "LIBRAM_REDUCTION_COUNTER_CARDS",
    /// 灌注协同：HSJSON 里 IMBUE 只在 `referencedTags`，`mechanics` 从来没有——
    /// 按可收藏卡的 `referencedTags ∪ mechanics` 生成。
    imbue_counter_cards => "IMBUE_COUNTER_CARDS",
    /// 星舰协同：`STARSHIP` 只挂在 8 个已发射星舰衍生物上，零件挂 `STARSHIP_PIECE`——
    /// 按可收藏卡的 `STARSHIP_PIECE` 机制或 `referencedTags` 含 STARSHIP / STARSHIP_PIECE 生成。
    starship_counter_cards => "STARSHIP_COUNTER_CARDS",
    /// 兆示协同：卡文带 Herald 的 15 张 + 六职业巨型士兵传说（HDT `HeraldCounter` 同集）。
    herald_counter_cards => "HERALD_COUNTER_CARDS",
    /// Kindred 协同：卡文带 Kindred 的可收藏卡。
    kindred_counter_cards => "KINDRED_COUNTER_CARDS",
    /// 时空大盗拉法姆的 9 个拉法姆（打出不同的几张，HDT `TimethiefRafaamCounter` 同集）。
    rafaam_token_ids => "RAFAAM_TOKEN_IDS",
    /// 拉法姆协同：时空大盗拉法姆本体。
    rafaam_counter_cards => "RAFAAM_COUNTER_CARDS",
    /// 克苏恩技能计数的激活牌：`BE_013` 克苏恩，帝国之眼 + 6 张「选择触发一项克苏恩技能」。
    cthun_ability_counter_cards => "CTHUN_ABILITY_COUNTER_CARDS",
    /// 全场随从阵亡计数的激活牌（`card-support-questions.md` Q17）：愤怒残魂、火山邪木、矿坑老板雷斯卡。
    died_all_counter_cards => "DIED_ALL_COUNTER_CARDS",
    /// 鲜血符文计数的激活牌（`card-support-questions.md` Q17）：戈霍恩。
    blood_runes_counter_cards => "BLOOD_RUNES_COUNTER_CARDS",
    /// 虚空灵魂本体（打出即提升此后的虚空灵魂）。（`card-support-questions.md` Q17）
    void_soul_ids => "VOID_SOUL_IDS",
    /// 虚空灵魂计数的激活牌：本体与三张获取虚空灵魂的牌。（`card-support-questions.md` Q17）
    void_soul_counter_cards => "VOID_SOUL_COUNTER_CARDS",
    /// 被绑的大法师（自身即协同：另外 4 个阵亡后亡语施放火球术）。（`card-support-questions.md` Q17）
    captured_archmage_ids => "CAPTURED_ARCHMAGE_IDS",
    /// 伊森德雷（自身即协同：亡语按本局死亡次数召唤龙）。（`card-support-questions.md` Q17）
    ysondre_ids => "YSONDRE_IDS",
    /// 大法术计数的激活牌：巨龙召唤者奥兰纳。（`card-support-questions.md` Q17）
    big_spells_counter_cards => "BIG_SPELLS_COUNTER_CARDS",
    /// 星灵法术：hsdata CardDefs 256589 带 PROTOSS 标签的 7 张法术（HSJSON 不带这个标签）。（`card-support-questions.md` Q17）
    protoss_spell_ids => "PROTOSS_SPELL_IDS",
    /// 星灵法术计数的激活牌：巨像。（`card-support-questions.md` Q17）
    colossus_counter_cards => "COLOSSUS_COUNTER_CARDS",
    /// 奥卓克希昂的减费附魔（每张记的就是那一次减的费）。（`card-support-questions.md` Q17）
    deathwing_discount_enchantments => "DEATHWING_DISCOUNT_ENCHANTMENTS",
    /// 死亡之翼减费的激活牌：灭世者死亡之翼与奥卓克希昂。（`card-support-questions.md` Q17）
    deathwing_counter_cards => "DEATHWING_COUNTER_CARDS",
    /// 友方攻击计数的激活牌：穆拉丁的奋战。（`card-support-questions.md` Q17）
    friendly_attacks_counter_cards => "FRIENDLY_ATTACKS_COUNTER_CARDS",
    /// 野兽进场计数的激活牌：两张荒野骑士与霜刃豹头领。（`card-support-questions.md` Q17）
    beasts_summoned_counter_cards => "BEASTS_SUMMONED_COUNTER_CARDS",
    /// 潜入葛拉卡（任务实体本身记增益，自身即协同）。（`card-support-questions.md` Q17）
    golakka_ids => "GOLAKKA_IDS",
    /// 基尔加丹的传送门附魔（记恶魔累计获得的增益）。（`card-support-questions.md` Q17）
    kiljaeden_portal_ids => "KILJAEDEN_PORTAL_IDS",
    /// 基尔加丹（传送门计数的激活牌）。（`card-support-questions.md` Q17）
    kiljaeden_ids => "KILJAEDEN_IDS",
    /// 对角色施法计数的激活牌：海上船歌。（`card-support-questions.md` Q17）
    target_spells_counter_cards => "TARGET_SPELLS_COUNTER_CARDS",
    /// 治疗量计数的激活牌：晶角雄鹿。（`card-support-questions.md` Q17）
    amount_healed_counter_cards => "AMOUNT_HEALED_COUNTER_CARDS",
    /// 星界自动机的计数附魔（每召唤一个星界自动机进场一张）。（`card-support-questions.md` Q17）
    astral_automaton_enchantments => "ASTRAL_AUTOMATON_ENCHANTMENTS",
    /// 星界自动机计数的激活牌。（`card-support-questions.md` Q17）
    astral_automaton_counter_cards => "ASTRAL_AUTOMATON_COUNTER_CARDS",
    /// 青玉展品的增益附魔（每个青玉展品的亡语进场一张）。（`card-support-questions.md` Q17）
    jade_display_enchantments => "JADE_DISPLAY_ENCHANTMENTS",
    /// 青玉展品计数的激活牌。（`card-support-questions.md` Q17）
    jade_display_counter_cards => "JADE_DISPLAY_COUNTER_CARDS",
    /// 给白银之手新兵 +1 攻击力的附魔（砺胆重剑、莽撞的战场军官）。（`card-support-questions.md` Q17）
    recruit_attack_enchantments => "RECRUIT_ATTACK_ENCHANTMENTS",
    /// 给白银之手新兵 +1 生命值的附魔（砺胆重剑、坚定的救援者）。（`card-support-questions.md` Q17）
    recruit_health_enchantments => "RECRUIT_HEALTH_ENCHANTMENTS",
    /// 新兵增益计数的激活牌：莽撞的战场军官、坚定的救援者、砺胆重剑。（`card-support-questions.md` Q17）
    recruit_buff_counter_cards => "RECRUIT_BUFF_COUNTER_CARDS",
    /// 灵能之力：星灵随从减费的附魔（阿塔尼斯给的减 2，其余减 1）。（`card-support-questions.md` Q17）
    protoss_discount_enchantments => "PROTOSS_DISCOUNT_ENCHANTMENTS",
    /// 灵能之力的创建者里减 2 费的：阿塔尼斯（其余来源减 1）。（`card-support-questions.md` Q17）
    protoss_double_discount_creators => "PROTOSS_DOUBLE_DISCOUNT_CREATORS",
    /// 星灵减费计数的激活牌：可收藏的星灵随从、光子炮台与阿塔尼斯。（`card-support-questions.md` Q17）
    protoss_counter_cards => "PROTOSS_COUNTER_CARDS",
    /// 阿沙隆的完美异变（脚本数值记两次进化的卡牌编号）。（`card-support-questions.md` Q17）
    ashalon_enchantments => "ASHALON_ENCHANTMENTS",
    /// 解封魔网：魔网牌减费的附魔，一张减 1。（`card-support-questions.md` Q17）
    leyline_cost_enchantments => "LEYLINE_COST_ENCHANTMENTS",
    /// 魔网计数的激活牌：三张魔网与魔网系列随从、魔网地图。（`card-support-questions.md` Q17）
    leyline_counter_cards => "LEYLINE_COUNTER_CARDS",
    /// 英雄技能次数计数（`heroPower`）的激活牌：明根捕食花、冰霜巨人——有它们时 0 次也自动显示
    ///（Firestone `heroPowerUse` 同集）。
    hero_power_counter_cards => "HERO_POWER_COUNTER_CARDS",
    /// 友方随从阵亡计数（`died`）的激活牌：星涌术、艾森娜、乌祖尔巨人——有它们时 0 个也自动显示
    ///（Firestone `friendlyDeadMinionsThisGame` 同集）。
    died_counter_cards => "DIED_COUNTER_CARDS",
    /// 本回合连击牌计数的激活牌：亚基巨怪 `BE_721`（Firestone `aqirGoliath`）。
    combo_this_turn_counter_cards => "COMBO_THIS_TURN_COUNTER_CARDS",
    /// 敌方英雄本回合受击计数的激活牌：狡诈的郊狼 `TIME_047`（Firestone `heroDamageInstancesThisTurn`）。
    enemy_hero_hits_counter_cards => "ENEMY_HERO_HITS_COUNTER_CARDS",
    /// 亡语随从召唤计数的激活牌：恩佐斯，梦境之末 `BE_017`。
    deathrattle_summons_counter_cards => "DEATHRATTLE_SUMMONS_COUNTER_CARDS",
    /// 随从花费法力计数的激活牌：亚煞极，泰坦杀神 `BE_784`。
    minion_mana_counter_cards => "MINION_MANA_COUNTER_CARDS",
    /// 四古神（黑暗帝国的统治）：各 4 项技能，场面 VM 的 `titanMax` 取 4。
    old_god_ids => "OLD_GOD_IDS",
    /// 弃牌数计数的激活牌：地狱公爵、鲜血女王兰娜瑟尔（Firestone `cardsDiscarded`；核心系列重印靠剥前缀命中）。
    discarded_counter_cards => "DISCARDED_COUNTER_CARDS",
    /// 邪能法术数计数的激活牌：贪婪的邪能钓鱼者（Firestone `felSpells`）。
    fel_spells_counter_cards => "FEL_SPELLS_COUNTER_CARDS",
    /// 雷弗拉尔，恶念巨蛛（自身即协同：每打出一次强化，Firestone `renferalTheMalignant`）。
    renferal_ids => "RENFERAL_IDS",
    /// 塔雅·陆行本体：对手打出过她时对手侧的动物伙伴计数自动显示（计数本身读玩家标签 `EXTRA_ANIMAL_COMPANION`）。
    ///（Q17）
    talya_ids => "TALYA_IDS",
    /// 锐目侦察兵：在我方手里且 `USE_ALTERNATE_CARD_TEXT = 1` 时 `TAG_SCRIPT_DATA_NUM_6` 是牌库顶那张牌。
    lookout_ids => "LOOKOUT_IDS",
    /// 「替换此后的动物伙伴」的三张（驯服宠物 / 迁徙的雷象 / 自由漫步）：`SUB_SPELL_END` 的 `CATAFX_TamePet_Reveal_*`
    /// 来源卡；每次生效把该侧的伙伴费用抬高（加价取各卡 `genPool` 规则的 `relativeCost.offset`）。（Q17 第 5b 批）
    animal_companion_upgrade_ids => "ANIMAL_COMPANION_UPGRADE_IDS",
    /// 动物伙伴计数的激活牌：会召唤动物伙伴的牌（HDT `AnimalCompanionCounter.RelatedCards`）+ 升级三张 + 塔雅。（Q17 第 5b 批）
    animal_companion_counter_cards => "ANIMAL_COMPANION_COUNTER_CARDS",
    /// 2 费打出计数的激活牌：青玉守卫 `JAIL_474`、玉莲帮捣蛋鬼 `JAIL_470`（HDT `CardsPlayedFor2ManaCounter.RelatedCards`）。
    two_mana_counter_cards => "TWO_MANA_COUNTER_CARDS",
    /// 黑暗之赐计数的激活牌：瓦洛 `EDR_487`。
    dark_gifts_counter_cards => "DARK_GIFTS_COUNTER_CARDS",
    /// 黑暗之赐标准衍生法术。
    dark_gift_token_ids => "DARK_GIFT_TOKEN_IDS",
    /// 黑暗之赐随从附魔。
    dark_gift_enchantment_ids => "DARK_GIFT_ENCHANTMENT_IDS",
    /// 风行者三姐妹传说组（`TIME_609` / `t1` / `t2`）。
    windrunner_sisters_ids => "WINDRUNNER_SISTERS_IDS",
    /// 巴莎娜·符文图腾本体（`MEND_046`）。
    bashana_ids => "BASHANA_IDS",
    /// 巴莎娜生成的刻有自然法术的树人（`MEND_046t`）。
    bashana_treant_ids => "BASHANA_TREANT_IDS",
    /// 已发射星舰计数的激活牌：吉姆·雷诺 `SC_400`、雷神 `SC_414`。
    starships_launched_counter_cards => "STARSHIPS_LAUNCHED_COUNTER_CARDS",
    /// 寒冷巨像（`BE_254`）。
    colossus_of_the_cold_ids => "COLOSSUS_OF_THE_COLD_IDS",
    /// 克苏恩帝国之眼费用减免相关牌（`BE_013` / `BE_771`）。
    cthun_cost_counter_cards => "CTHUN_COST_COUNTER_CARDS",
    /// 触须鞭笞武器（`BE_771`）。
    tentacle_lash_ids => "TENTACLE_LASH_IDS",
    /// 织法者的光辉（`CATA_452`）。
    spellweavers_brilliance_ids => "SPELLWEAVERS_BRILLIANCE_IDS",
    /// 本回合英雄受伤计数的激活牌（`BOT_226` / `GDB_125` / `VAC_942`）。
    damage_taken_this_turn_counter_cards => "DAMAGE_TAKEN_THIS_TURN_COUNTER_CARDS",
    /// 掀桌子（`TOY_883`）。
    table_flip_ids => "TABLE_FLIP_IDS",
    /// 本回合施放法术数计数的激活牌（`TSC_213` / `TSC_828` / `DAL_603` / `JAIL_735`）。
    queensguard_counter_cards => "QUEENSGUARD_COUNTER_CARDS",
    /// 本局英雄技能伤害计数的激活牌（`BAR_547` / `TRL_316`）。
    hero_power_damage_counter_cards => "HERO_POWER_DAMAGE_COUNTER_CARDS",
    /// 本局召唤图腾数计数的激活牌（`OG_028` / `REV_838`）。
    totems_summoned_counter_cards => "TOTEMS_SUMMONED_COUNTER_CARDS",
    /// 本局打出流放牌计数的激活牌（`RLK_213`）。
    outcast_counter_cards => "OUTCAST_COUNTER_CARDS",
    /// 锁链守护者（`TTN_459`）。
    chained_guardian_ids => "CHAINED_GUARDIAN_IDS",
    /// 疫病衍生法术（`TTN_450t` / `t2` / `t3`）。
    plague_token_ids => "PLAGUE_TOKEN_IDS",
    /// 本局装备武器数计数的激活牌（`JAM_016`）。
    weapons_equipped_counter_cards => "WEAPONS_EQUIPPED_COUNTER_CARDS",
    /// 本局施放冰霜法术数计数的激活牌（`AV_257`）。
    frost_spells_counter_cards => "FROST_SPELLS_COUNTER_CARDS",
    /// 血肉巨人（`SCH_140`）。
    flesh_giant_ids => "FLESH_GIANT_IDS",
    /// 花园惠景（`TSC_061`）。
    gardens_grace_ids => "GARDENS_GRACE_IDS",
    /// 猛虎之神西瓦尔拉（`TRL_300`）。
    shirvallah_ids => "SHIRVALLAH_IDS",
    /// 光鳐（`TID_077`）。
    lightray_ids => "LIGHTRAY_IDS",
    /// 干渴的流浪者（`WW_387`）。
    thirsty_drifter_ids => "THIRSTY_DRIFTER_IDS",
    /// 本局打出过载牌计数的激活牌（`SW_035`）。
    overload_cards_played_counter_cards => "OVERLOAD_CARDS_PLAYED_COUNTER_CARDS",
    /// 透支（`SW_114`）。
    overdraft_ids => "OVERDRAFT_IDS",
    /// 本局对友方角色施法数计数的激活牌（`SCH_139`）。
    spells_on_friendly_counter_cards => "SPELLS_ON_FRIENDLY_COUNTER_CARDS",
    /// 非本职业牌置入手牌计数的激活牌（`UNG_061` / `AV_298`）。
    non_class_added_counter_cards => "NON_CLASS_ADDED_COUNTER_CARDS",
    /// 本回合对敌方英雄伤害计数的激活牌（`YOD_032`）。
    damage_to_opp_this_turn_counter_cards => "DAMAGE_TO_OPP_THIS_TURN_COUNTER_CARDS",
    /// 伯尔纳·锤喙（`SW_115`）。
    bolner_ids => "BOLNER_IDS",
    /// 白骨领主霜语（`RLK_591`）。
    bonelord_frostwhisper_ids => "BONELORD_FROSTWHISPER_IDS",
    /// 霍迪尔，巨人之父（`TTN_752`）。
    hodir_ids => "HODIR_IDS",
    /// 霍迪尔玩家附魔（`TTN_752e`）。
    hodir_enchantment_ids => "HODIR_ENCHANTMENT_IDS",
    /// 自由飞鸟（`ETC_336`）。
    freebird_ids => "FREEBIRD_IDS",
    /// 凯尔萨斯·逐日者（`BT_255`）。
    kaelthas_ids => "KAELTHAS_IDS",
    /// 雷霆崩鸣（`TTN_831`）。
    crash_of_thunder_ids => "CRASH_OF_THUNDER_IDS",
    /// 古神克苏恩本体（`OG_280`）。
    cthun_body_ids => "CTHUN_BODY_IDS",
    /// 青玉魔像基础衍生物（`CFM_712_t01`）。
    jade_golem_token_ids => "JADE_GOLEM_TOKEN_IDS",
    /// 白银之手新兵基础衍生物（`CS2_101t`）。
    recruit_token_ids => "RECRUIT_TOKEN_IDS",
    /// 小行星法术衍生物（`GDB_430`）。
    asteroid_token_ids => "ASTEROID_TOKEN_IDS",
    /// 动物伙伴基础三兽（霍弗 / 米莎 / 雷欧克）。
    animal_companion_base_tokens => "ANIMAL_COMPANION_BASE_TOKENS",
    /// 阿纳克洛斯（`RLK_919`）。
    anachronos_ids => "ANACHRONOS_IDS",
    /// 阿纳克洛斯时间旅行附魔（`RLK_919e`）。
    anachronos_enchantment_ids => "ANACHRONOS_ENCHANTMENT_IDS",
    /// 露妮，时间守护者（`TIME_EVENT_998`）。
    runi_guardian_ids => "RUNI_GUARDIAN_IDS",
    /// 露妮时空穿越附魔（`TIME_EVENT_998e1`）。
    runi_guardian_enchantment_ids => "RUNI_GUARDIAN_ENCHANTMENT_IDS",
    /// 伊莉扎·刺刃（`VAC_426`）。
    eliza_goreblade_ids => "ELIZA_GOREBLADE_IDS",
    /// 伊莉扎·刺刃玩家永久附魔（`VAC_426e`）。
    eliza_goreblade_enchantment_ids => "ELIZA_GOREBLADE_ENCHANTMENT_IDS",
    /// 裂魂者阿扎莉娜（`JAIL_430`）。
    azalina_soulsever_ids => "AZALINA_SOULSEVER_IDS",
    /// 白骨领主霜语死亡倒计时附魔（`RLK_591e` / `e1`）。
    bonelord_enchantment_ids => "BONELORD_ENCHANTMENT_IDS",
    /// 折跃门临时星灵减费附魔（`SC_751e`，在场期间额外 -3，离场失效）。
    protoss_temp_discount_enchantments => "PROTOSS_TEMP_DISCOUNT_ENCHANTMENTS",
    /// 万灵节 / 多种族随从计数协同牌（`TLC_229` / `TLC_464` / `ETC_408` / `ETC_409`）。
    menagerie_counter_cards => "MENAGERIE_COUNTER_CARDS",
    /// 神圣法术计数协同牌（`MIS_918` / `MIS_918t` 荧光灯机器人）。
    holy_counter_cards => "HOLY_COUNTER_CARDS",
    /// 召唤动物伙伴的 8 张核心法术/随从（去前缀归一化，用于悬停展示动态伙伴池）。
    animal_companion_summon_cards => "ANIMAL_COMPANION_SUMMON_CARDS",
    /// 对手猎人触发发现次数自动显示的关联卡（追踪术 / 观鸟 / 奈丽）。
    discover_opp_relevant_cards => "DISCOVER_OPP_RELEVANT_CARDS",
}

/* ────────────────────────────── 常量 ────────────────────────────── */

/// 圣契减费来源：打出即生效的战吼。
///
/// Firestone 按玩家附魔（`BT_020e` / `BT_026e` / `GDB_726e`）计；本地不跟踪玩家级附魔，
/// 改按「已打出 + 亡语阵亡」近似，`GDB_721` / `GDB_726` 的亡语在其进墓地时再 +1。
pub const LIBRAM_REDUCTION_ON_PLAY: [(&str, i64); 4] = [
    ("BT_020", 1),  // Aldor Attendant 奥尔多侍从
    ("BT_026", 2),  // Aldor Truthseeker 奥尔多真理追寻者
    ("GDB_721", 1), // Interstellar Wayfarer 星际旅行者（战吼）
    ("GDB_726", 1), // Interstellar Starslicer 斩星巨刃（战吼）
];

/// 亡语减费：随从 / 武器进墓地各 +1。
///
/// 武器从 PLAY 进墓地由 `trackerCs.collectGrave` 记成 `kind='died'`
/// 需同时记录法术与随从，才能覆盖 `GDB_726` 对应的协同。
pub const LIBRAM_REDUCTION_ON_DEATH: [(&str, i64); 2] = [("GDB_721", 1), ("GDB_726", 1)];

#[cfg(test)]
mod tests {
    use super::COUNTER_TABLE_NAMES;
    use indexmap::IndexSet;

    #[test]
    fn table_name_list_has_no_duplicates() {
        let set: IndexSet<&str> = COUNTER_TABLE_NAMES.into_iter().collect();
        assert_eq!(set.len(), COUNTER_TABLE_NAMES.len());
    }
}
