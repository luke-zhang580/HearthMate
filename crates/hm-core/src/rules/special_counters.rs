//! 声明式专用计数器的表与纯函数（TS: `archive/electron-ts:src/main/hs/specialCounters.ts`）。
//!
//! Auto：职业 / 已观测数值，外加已核实协同卡白名单（卡组或已打出）。
//! 玩家标签名来自 HearthSim GameTag（`CORPSES` / `JADE_GOLEM` / `INVOKE_COUNTER` /
//! `CTHUN_ATTACK_BUFF` / `PLAYED_CTHUN_*` 等），不编造。
//! 克苏恩 / 青玉那串对照 Firestone 18.13.9 `counters/impl`。
//!
//! 协同卡白名单全部外置到 `data/rules/specialCounters.json`（每个新系列都要加卡）。
//! 读不到时**逐表降级为空集**——计数器不显示好过按半份表显示错数。
//!
//! | TS | Rust |
//! | --- | --- |
//! | `counterTable('X')` / 各 `X_COUNTER_CARDS` 常量 | [`SpecialCounterTables`] 的同名 snake_case 方法 |
//! | `PLAYER_COUNTER_TAGS` | [`SpecialCounterTables::player_counter_tags`] |
//! | `defaultCounterModes` / `sanitizeCounterModes` | [`crate::counters`] |
//!
//! 计数逻辑由 `tracker::counters` / `tracker::rules_api` 提供；本模块只保留规则表和常量。

use indexmap::{IndexMap, IndexSet};
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

use super::data::RuleLoader;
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
    /// 兆示层数（`HERALD_COLOSSAL_AMOUNT`，B2-21）。
    Herald,
    /// 克苏恩技能已触发种类（`CTHUN_ABILITY1..4_USED` 四个标签共用，F1-01）。
    CthunAbilities,
    /// 本局恢复的生命值（`AMOUNT_HEALED_THIS_GAME`，`card-support-questions.md` Q17）。
    Healed,
    /// 魔网额外触发次数（`LEYLINE_EXTRA_TRIGGER`，`card-support-questions.md` Q17）。
    LeylineTrigger,
    /// 小行星的额外伤害（`ASTEROID_EXTRA_DAMAGE`，`card-support-questions.md` Q17）。
    Asteroid,
}

/// 与 TS `PLAYER_COUNTER_TAG_KINDS` 同集（外加 B2-21 的 `herald`、F1-01 的 `cthunAbilities`）；未知 kind 丢弃。
pub const PLAYER_COUNTER_TAG_KINDS: [PlayerCounterTagKind; 23] = {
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
    /// 文件没装上时为 `None`：表不登记。
    verified: Option<String>,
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
        // 段形态不对（整段不是对象）同样留痕（IR2-I2-07）
        if let Some(map) = loader.object_section(FILE, "tables", raw.and_then(|v| v.get("tables")))
        {
            for (name, value) in map {
                // 表名拼错：代码按名取表永远取不到，对应计数器静默变空（IR-A-07）
                if !COUNTER_TABLE_NAMES.contains(&name.as_str()) {
                    loader.note(
                        FILE,
                        format!("表名 {name} 不在 COUNTER_TABLE_NAMES 里，已忽略"),
                    );
                    continue;
                }
                // 不是 id 数组、数组里的非字符串项都留痕后按空表 / 丢该项降级（IR2-I2-07）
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
        // 未知计数器种类丢弃并留痕（IR-A-07）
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
        let (_, verified) = super::data::src_and_verified(raw);
        Self {
            tables,
            player_counter_tags,
            verified: raw.map(|_| verified.unwrap_or_default()),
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

    /// 规则表登记（C-12）。`src` 以 Firestone `counters/impl` 为准的表也写 HSJSON——
    /// id 与卡文都以 HSJSON 为核对源。
    pub(super) fn rule_tables(&self, game_build: &str) -> Vec<Result<RuleTable, RuleMetaError>> {
        const HSJSON: &str = "HSJSON enUS cards.json";
        const FS: &str = "Firestone 18.13.9 counters/impl + HSJSON enUS cards.json";
        const HDT_HSJSON: &str = "HDT CounterSystem (2026-09) + HSJSON enUS cards.json";
        let Some(v) = self.verified.as_deref() else {
            return Vec::new();
        };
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
                    None,
                    game_build,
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
                HSJSON,
                RuleExpect::name("(?i)^treant$").with_types(&["MINION"]),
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
            // 圣契减费 Auto：圣契本体 + 奥尔多侍从 / 真理追寻者 / 星际旅行者 / 斩星巨刃（IR-A2-08：
            // 此前漏登记，逐表的 id 存在性 / 语义校验都绕过它）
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
            // F1-01：克苏恩，帝国之眼 + 6 张「选择触发一项克苏恩技能」（hsdata `OLD_GOD_CTHUN_TOOLTIP`）
            push(
                "CTHUN_ABILITY_COUNTER_CARDS",
                HSJSON,
                RuleExpect::text("(?i)c'thun"),
            );
            // `card-support-questions.md` Q17：愤怒残魂 / 火山邪木按本回合、矿坑老板雷斯卡按本局（HDT `MinionsDied*`）
            push(
                "DIED_ALL_COUNTER_CARDS",
                HDT_HSJSON,
                RuleExpect::text("(?i)each minion that died this (turn|game)"),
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
                RuleExpect::text("(?i)protoss spells you cast"),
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
                RuleExpect::set("SPACE").with_types(&["MINION", "SPELL", "HERO"]),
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
            None,
            game_build,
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
            None,
            game_build,
        ));
        out
    }
}

/// 为每张白名单生成 snake_case 访问器（名字与 TS 导出常量一一对应）。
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
        pub const COUNTER_TABLE_NAMES: [&str; 83] = [$($key,)*];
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
    /// 灌注协同（B2-14）：HSJSON 里 IMBUE 只在 `referencedTags`，`mechanics` 从来没有——
    /// 按可收藏卡的 `referencedTags ∪ mechanics` 生成。
    imbue_counter_cards => "IMBUE_COUNTER_CARDS",
    /// 星舰协同（B2-14）：`STARSHIP` 只挂在 8 个已发射星舰衍生物上，零件挂 `STARSHIP_PIECE`——
    /// 按可收藏卡的 `STARSHIP_PIECE` 机制或 `referencedTags` 含 STARSHIP / STARSHIP_PIECE 生成。
    starship_counter_cards => "STARSHIP_COUNTER_CARDS",
    /// 兆示协同（B2-21）：卡文带 Herald 的 15 张 + 六职业巨型士兵传说（HDT `HeraldCounter` 同集）。
    herald_counter_cards => "HERALD_COUNTER_CARDS",
    /// Kindred 协同（B2-21）：卡文带 Kindred 的可收藏卡。
    kindred_counter_cards => "KINDRED_COUNTER_CARDS",
    /// 时空大盗拉法姆的 9 个拉法姆（打出不同的几张，B2-21；HDT `TimethiefRafaamCounter` 同集）。
    rafaam_token_ids => "RAFAAM_TOKEN_IDS",
    /// 拉法姆协同：时空大盗拉法姆本体。
    rafaam_counter_cards => "RAFAAM_COUNTER_CARDS",
    /// 克苏恩技能计数的激活牌（F1-01）：`BE_013` 克苏恩，帝国之眼 + 6 张「选择触发一项克苏恩技能」。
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
}

/* ────────────────────────────── 纯函数与常量 ────────────────────────────── */

/// 战棋共享池的份数表与根 id 归一：实现只在 [`crate::bg::pool`] 一处（IR-G3-10：此前这里与
/// `bg::pool` 各抄一份常量表与 `bg_pool_base_id`——一份按正则、一份按字节，改版只改一边就分叉）。
/// 这里原样再导出，`rules::special_counters::*` 的既有调用方（hm-golden 的规则 / 计数器金标）
/// 不用改路径。
pub use crate::bg::pool::{
    bg_pool_base_id, bg_pool_copies_for_tier, bg_pool_remaining, BG_POOL_COPIES_BY_TIER,
    BG_POOL_DEFAULT_COPIES, BG_POOL_MAX_TIER,
};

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
///（C-02 之前只记随从，`GDB_726` 这条是死路径）。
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
