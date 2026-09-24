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
//! | `cthunPiecesCount` | [`cthun_pieces_count`] |
//! | `bgPoolBaseId` / `bgPoolCopiesForTier` / `bgPoolRemaining` | [`bg_pool_base_id`] / [`bg_pool_copies_for_tier`] / [`bg_pool_remaining`] |
//! | `titanAbilitiesUsed` | [`titan_abilities_used`] |
//! | `idsTouchCounter` | [`ids_touch_counter`] |
//! | `countPlayedAgainst` 等计数函数 | 同名 snake_case 自由函数 |
//!
//! # 与 TS 的差异（已登记）
//!
//! TS 的计数函数入参是 `Iterable<string> | Map<string, number>`（运行期判类型）；
//! Rust 侧统一成 `(cardId, count)` 的迭代器——「id 列表」在调用处 `.map(|id| (id, 1))`
//! 即可，语义与 TS 的两个分支完全一致。

use indexmap::{IndexMap, IndexSet};
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

use crate::card_id::strip_set_prefix;

use super::data::{string_set, RuleLoader};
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
}

/// 与 TS `PLAYER_COUNTER_TAG_KINDS` 同集（外加 B2-21 的 `herald`）；未知 kind 丢弃。
pub const PLAYER_COUNTER_TAG_KINDS: [PlayerCounterTagKind; 19] = {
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

const FILE: &str = "specialCounters.json";
/// 规则文件的 schema 标识。
pub const SCHEMA: &str = "hearthmate.rules.specialCounters/1";

/// 计数器协同卡白名单与玩家标签映射（`data/rules/specialCounters.json`）。
#[derive(Debug, Clone, Default)]
pub struct SpecialCounterTables {
    tables: IndexMap<String, IndexSet<String>>,
    player_counter_tags: IndexMap<String, PlayerCounterTagKind>,
    src: String,
    verified: String,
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
        if let Some(serde_json::Value::Object(map)) = raw.and_then(|v| v.get("tables")) {
            for (name, value) in map {
                // 表名拼错：代码按名取表永远取不到，对应计数器静默变空（IR-A-07）
                if !COUNTER_TABLE_NAMES.contains(&name.as_str()) {
                    loader.note(
                        FILE,
                        format!("表名 {name} 不在 COUNTER_TABLE_NAMES 里，已忽略"),
                    );
                    continue;
                }
                if !value.is_array() {
                    loader.note(FILE, format!("表 {name} 不是 id 数组，按空表降级"));
                }
                tables.insert(name.clone(), string_set(Some(value)));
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
        if let Some(serde_json::Value::Object(map)) = raw.and_then(|v| v.get("playerCounterTags")) {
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
        let (src, verified) = super::data::src_and_verified(raw);
        Self {
            tables,
            player_counter_tags,
            src: src.unwrap_or_else(|| "HSJSON enUS cards.json".to_owned()),
            verified: verified.unwrap_or_else(|| "2026-09-09".to_owned()),
        }
    }

    /// 按表名取白名单；表缺失时返回空集（逐表降级）。
    #[must_use]
    pub fn table(&self, name: &str) -> &IndexSet<String> {
        self.tables.get(name).unwrap_or_else(|| empty_set())
    }

    /// 全部白名单（键序 = JSON 键序）。
    #[must_use]
    pub fn tables(&self) -> &IndexMap<String, IndexSet<String>> {
        &self.tables
    }

    /// 文件头登记的数据来源。
    ///
    /// 注意 [`SpecialCounterTables::rule_tables`] **不**用它：TS 侧这批表的 `src` 写死成
    /// `HSJSON enUS cards.json` / `Firestone 18.13.9 counters/impl + …` 两个常量
    ///（id 与卡文都以 HSJSON 为核对源），只有 `verified` 取自文件头。
    #[must_use]
    pub fn src(&self) -> &str {
        &self.src
    }

    /// 文件头登记的逐 id 核对日期。
    #[must_use]
    pub fn verified(&self) -> &str {
        &self.verified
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
        let v = self.verified.as_str();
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
                RuleExpect::name("(?i)shattered"),
            );
            push(
                "JADE_COUNTER_CARDS",
                FS,
                RuleExpect::name_or_text("(?i)jade"),
            );
            // 迦拉克隆流派整套出自「巨龙降临」（DRAGONS）：用系列锁表比卡文更可靠——
            // 涌动的风暴 DRG_216 / 心灵掠夺者卡赫基 DRG_308 的卡文不含 Invoke 字样。
            push("GALAKROND_COUNTER_CARDS", FS, RuleExpect::set("DRAGONS"));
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
                RuleExpect::name_or_text("(?i)tendril"),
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

/// 为 50 张白名单生成 snake_case 访问器（名字与 TS 导出常量一一对应）。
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
        pub const COUNTER_TABLE_NAMES: [&str; 50] = [$($key,)*];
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
    /// 破碎的克苏恩本体（四件套走 `PLAYED_CTHUN_*` 标签）。
    cthun_shattered_counter_cards => "CTHUN_SHATTERED_COUNTER_CARDS",
    /// 青玉魔像召唤卡。
    jade_counter_cards => "JADE_COUNTER_CARDS",
    /// 迦拉克隆本体（含升级）+ 祈求协同。
    galakrond_counter_cards => "GALAKROND_COUNTER_CARDS",
    /// 弹跳机器人（构筑 BOT_283；不含战棋 BGS_028）。
    pogo_counter_cards => "POGO_COUNTER_CARDS",
    /// 岗哨打出计数：三座岗哨本身。
    watch_post_cards => "WATCH_POST_CARDS",
    /// 岗哨 Auto：岗哨 + 卡戈尔。
    watch_post_counter_cards => "WATCH_POST_COUNTER_CARDS",
    /// 圣契打出计数（Firestone `LIBRAM_IDS`，不含剧情 / 佣兵）。
    libram_cards => "LIBRAM_CARDS",
    /// 圣契 Auto：圣契 + 莉亚德琳。
    libram_counter_cards => "LIBRAM_COUNTER_CARDS",
    /// 遗物打出计数（Firestone `RELIC_IDS`）。
    relic_cards => "RELIC_CARDS",
    /// 遗物 Auto：遗物 + 工匠希莫斯。
    relic_counter_cards => "RELIC_COUNTER_CARDS",
    /// 深渊诅咒：希拉克丝邪教徒。
    abyssal_counter_cards => "ABYSSAL_COUNTER_CARDS",
    /// 深渊诅咒手牌衍生物。
    abyssal_curse_tokens => "ABYSSAL_CURSE_TOKENS",
    /// 本局法术总数协同。
    spells_played_counter_cards => "SPELLS_PLAYED_COUNTER_CARDS",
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
    /// 己方回合受伤协同。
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
    /// 混乱触须（只列 YOG_514 + 四张生成源）。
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
    /// 法术法力协同（纳迦巨人）。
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
}

/* ────────────────────────────── 纯函数与常量 ────────────────────────────── */

/// 克苏恩四件套已打出的件数。
#[must_use]
pub fn cthun_pieces_count(eye: i64, body: i64, maw: i64, heart: i64) -> i64 {
    i64::from(eye > 0) + i64::from(body > 0) + i64::from(maw > 0) + i64::from(heart > 0)
}

/// 战棋金卡 / 三连体：一条算 3 张池份，基础 id 去掉 `_G` 后缀。
#[must_use]
pub fn bg_pool_base_id(card_id: &str) -> &str {
    let b = card_id.as_bytes();
    if b.len() >= 2 && b[b.len() - 2] == b'_' && (b[b.len() - 1] | 0x20) == b'g' {
        return &card_id[..card_id.len() - 2];
    }
    card_id
}

/// 战棋共享池每酒馆等级份数（T1–T7）。
///
/// 出处（2026-09-09 核对）：Hearthstone Wiki「Battlegrounds」条目的
/// 「Tavern Tier / Copies of each minion」表，本日抓取实读为
/// 1→15、2→15、3→13、4→11、5→9、6→7、7→5。
/// `@firestone-hs/reference-data` 与 `simulate-bgs-battle` 均未收录该常量，无法交叉核对；
/// 本表为单一来源，改版后需重新核对。旧值把 T1 写成 16（2019 上线口径），现行为 15。
/// 每等级份数（单人与 Duo 同表，D-16）。
pub const BG_POOL_COPIES_BY_TIER: [(i64, i64); 7] =
    [(1, 15), (2, 15), (3, 13), (4, 11), (5, 9), (6, 7), (7, 5)];

/// 表内最高酒馆等级；更高等级视为未知，不再按 T1 口径估计。
pub const BG_POOL_MAX_TIER: i64 = 7;

/// 酒馆等级未知（无 `techLevel`）时的份数：取 T1 口径。
pub const BG_POOL_DEFAULT_COPIES: i64 = BG_POOL_COPIES_BY_TIER[0].1;

/// 某等级的池份数。
///
/// `tier` 缺省 → 默认份数；表外等级（0、8+）→ `None`，
/// 调用方应当隐藏「剩余」而不是拿 T1 份数去减。
#[must_use]
pub fn bg_pool_copies_for_tier(tier: Option<i64>) -> Option<i64> {
    let Some(tier) = tier else {
        return Some(BG_POOL_DEFAULT_COPIES);
    };
    BG_POOL_COPIES_BY_TIER
        .iter()
        .find(|(t, _)| *t == tier)
        .map(|(_, copies)| *copies)
}

/// 剩余份数；份数未知（表外等级）→ `None`，调用方不显示「剩余」。
#[must_use]
pub fn bg_pool_remaining(seen: i64, copies: Option<i64>) -> Option<i64> {
    copies.map(|c| (c - seen.max(0)).max(0))
}

/// 泰坦三个技能里已使用的个数。
#[must_use]
pub fn titan_abilities_used(u1: i64, u2: i64, u3: i64) -> i64 {
    i64::from(u1 > 0) + i64::from(u2 > 0) + i64::from(u3 > 0)
}

/// 这批 id 里是否有任一落在白名单（`CORE_` / `VAN_` 归一后比对）。
pub fn ids_touch_counter<'a>(
    card_ids: impl IntoIterator<Item = &'a str>,
    table: &IndexSet<String>,
) -> bool {
    card_ids
        .into_iter()
        .any(|id| table.contains(strip_set_prefix(id)))
}

/// 已打牌次：`CORE_` / `VAN_` 归一化后累加（Pogo / 岗哨 / 圣契 / 遗物）。
///
/// TS 的「id 列表」分支在这里写成 `.map(|id| (id, 1))`。
pub fn count_played_against<'a>(
    played: impl IntoIterator<Item = (&'a str, i64)>,
    table: &IndexSet<String>,
) -> i64 {
    played
        .into_iter()
        .filter(|(id, _)| table.contains(strip_set_prefix(id)))
        .map(|(_, count)| count)
        .sum()
}

/// 卡是否带该机制（大小写不敏感）。
pub fn card_has_mechanic(mechanics: Option<&[String]>, mechanic: &str) -> bool {
    mechanics
        .unwrap_or_default()
        .iter()
        .any(|m| m.eq_ignore_ascii_case(mechanic))
}

/// 卡是否是元素。
pub fn card_is_elemental(races: Option<&[String]>) -> bool {
    races
        .unwrap_or_default()
        .iter()
        .any(|r| r.eq_ignore_ascii_case("ELEMENTAL"))
}

/// 已打牌次：按卡库 mechanics（奥秘等），id 不做表驱动白名单。
pub fn count_played_with_mechanic<'a>(
    played: impl IntoIterator<Item = (&'a str, i64)>,
    mechanic: &str,
    lookup: impl Fn(&str) -> Option<Vec<String>>,
) -> i64 {
    played
        .into_iter()
        .filter(|(id, _)| card_has_mechanic(lookup(id).as_deref(), mechanic))
        .map(|(_, count)| count)
        .sum()
}

/// 已打出指定学派法术张数。
pub fn count_played_spell_school<'a>(
    played: impl IntoIterator<Item = (&'a str, i64)>,
    school: &str,
    lookup: impl Fn(&str) -> Option<(Option<String>, Option<String>)>,
) -> i64 {
    let want = school.to_uppercase();
    played
        .into_iter()
        .filter(|(id, _)| {
            lookup(id).is_some_and(|(card_type, spell_school)| {
                card_type.unwrap_or_default().to_uppercase() == "SPELL"
                    && spell_school.unwrap_or_default().to_uppercase() == want
            })
        })
        .map(|(_, count)| count)
        .sum()
}

/// 已打牌次：按卡库 type（SPELL / MINION …）。
pub fn count_played_with_type<'a>(
    played: impl IntoIterator<Item = (&'a str, i64)>,
    card_type: &str,
    lookup: impl Fn(&str) -> Option<String>,
) -> i64 {
    let want = card_type.to_uppercase();
    played
        .into_iter()
        .filter(|(id, _)| lookup(id).unwrap_or_default().to_uppercase() == want)
        .map(|(_, count)| count)
        .sum()
}

/// 他职业牌打出次数（Firestone `cards-played-from-another-class` 同口径）：
/// 卡牌职业集非空、非中立，且与本方职业无交集。本方职业未知时不下结论（0）。
pub fn count_played_other_class<'a>(
    played: impl IntoIterator<Item = (&'a str, i64)>,
    klass: Option<&str>,
    lookup: impl Fn(&str) -> Option<(Option<String>, Vec<String>)>,
) -> i64 {
    let Some(mine) = klass.filter(|k| !k.is_empty()).map(str::to_uppercase) else {
        return 0;
    };
    played
        .into_iter()
        .filter(|(id, _)| {
            let Some((card_class, classes)) = lookup(id) else {
                return false;
            };
            let all: Vec<String> = std::iter::once(card_class.unwrap_or_default())
                .chain(classes)
                .map(|c| c.to_uppercase())
                .filter(|c| !c.is_empty() && c != "NEUTRAL")
                .collect();
            !all.is_empty() && !all.contains(&mine)
        })
        .map(|(_, count)| count)
        .sum()
}

/// 墓地一条记账（`kind` / `cardId` / `count`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GraveCountLite<'a> {
    pub card_id: &'a str,
    pub count: i64,
    pub kind: &'a str,
}

/// 墓地阵亡数（`kind = "died"`）按 id 表累加（`CORE_` / `VAN_` 归一）。
pub fn count_died_against<'a>(
    grave: impl IntoIterator<Item = GraveCountLite<'a>>,
    table: &IndexSet<String>,
) -> i64 {
    grave
        .into_iter()
        .filter(|g| g.kind == "died" && table.contains(strip_set_prefix(g.card_id)))
        .map(|g| g.count)
        .sum()
}

/// 手牌中命中种族的张数（身份未知的手牌跳过）。
pub fn count_hand_with_race<'a>(
    hand: impl IntoIterator<Item = Option<&'a str>>,
    race: &str,
    lookup: impl Fn(&str) -> Option<Vec<String>>,
) -> i64 {
    let want = race.to_uppercase();
    hand.into_iter()
        .flatten()
        .filter(|id| lookup(id).is_some_and(|races| races.iter().any(|r| r.to_uppercase() == want)))
        .count() as i64
}

/// 本局已打出随从的不重复种族（万灵节 / 动物园）；`ALL` 不计入。结果按码点序。
pub fn unique_minion_races<'a>(
    card_ids: impl IntoIterator<Item = &'a str>,
    lookup: impl Fn(&str) -> Option<(Option<String>, Vec<String>)>,
) -> Vec<String> {
    let mut set: IndexSet<String> = IndexSet::new();
    for id in card_ids {
        let Some((card_type, races)) = lookup(id) else {
            continue;
        };
        if let Some(t) = card_type.filter(|t| !t.is_empty()) {
            if t.to_uppercase() != "MINION" {
                continue;
            }
        }
        for race in races {
            let key = race.to_uppercase();
            if !key.is_empty() && key != "ALL" {
                set.insert(key);
            }
        }
    }
    let mut out: Vec<String> = set.into_iter().collect();
    out.sort_unstable();
    out
}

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

fn libram_per(table: &[(&str, i64)], card_id: &str) -> Option<i64> {
    let base = strip_set_prefix(card_id);
    table
        .iter()
        .find(|(id, _)| *id == base)
        .map(|(_, per)| *per)
}

/// 圣契减费合计：打出表 × 次数 + 亡语表 × 阵亡次数。
pub fn libram_reduction_total<'a>(
    played: impl IntoIterator<Item = (&'a str, i64)>,
    grave: impl IntoIterator<Item = GraveCountLite<'a>>,
) -> i64 {
    let mut total = 0;
    for (id, count) in played {
        if let Some(per) = libram_per(&LIBRAM_REDUCTION_ON_PLAY, id) {
            total += per * count;
        }
    }
    for g in grave {
        if g.kind != "died" {
            continue;
        }
        if let Some(per) = libram_per(&LIBRAM_REDUCTION_ON_DEATH, g.card_id) {
            total += per * g.count;
        }
    }
    total
}

/// 元素连续回合展示值：已完成的连续回合 + 本回合（已打元素则 +1）。
#[must_use]
pub fn elemental_streak_display(completed: i64, this_turn: i64) -> i64 {
    completed.max(0) + i64::from(this_turn > 0)
}

/// 无界空宇本局事件数：双方已打出 + 已抽 + 阵亡随从（Firestone 同口径近似，缺弃 / 磨）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CeaselessInput {
    pub my_played: i64,
    pub opp_played: i64,
    pub my_drawn: i64,
    pub opp_drawn: i64,
    pub my_died: i64,
    pub opp_died: i64,
}

/// 事件数合计。
#[must_use]
pub fn ceaseless_events(o: CeaselessInput) -> i64 {
    o.my_played + o.opp_played + o.my_drawn + o.opp_drawn + o.my_died + o.opp_died
}

/// 计数表求和。
#[must_use]
pub fn sum_counts(map: &IndexMap<String, i64>) -> i64 {
    map.values().sum()
}

#[cfg(test)]
mod tests {
    use super::{
        bg_pool_base_id, bg_pool_copies_for_tier, bg_pool_remaining, ceaseless_events,
        count_played_against, cthun_pieces_count, elemental_streak_display, ids_touch_counter,
        libram_reduction_total, titan_abilities_used, unique_minion_races, CeaselessInput,
        GraveCountLite, COUNTER_TABLE_NAMES,
    };
    use indexmap::IndexSet;

    fn table(ids: &[&str]) -> IndexSet<String> {
        ids.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn table_name_list_has_no_duplicates() {
        let set: IndexSet<&str> = COUNTER_TABLE_NAMES.into_iter().collect();
        assert_eq!(set.len(), COUNTER_TABLE_NAMES.len());
    }

    #[test]
    fn bg_pool_tiers_follow_wiki_table() {
        assert_eq!(bg_pool_copies_for_tier(None), Some(15));
        assert_eq!(bg_pool_copies_for_tier(Some(0)), None);
        assert_eq!(bg_pool_copies_for_tier(Some(3)), Some(13));
        assert_eq!(bg_pool_copies_for_tier(Some(8)), None);
        assert_eq!(bg_pool_remaining(0, None), None);
        assert_eq!(bg_pool_remaining(5, Some(18)), Some(13));
        assert_eq!(bg_pool_remaining(20, Some(18)), Some(0));
        assert_eq!(bg_pool_base_id("BGS_001_G"), "BGS_001");
        assert_eq!(bg_pool_base_id("TB_BaconUps_001"), "TB_BaconUps_001");
        assert_eq!(bg_pool_base_id(""), "");
    }

    #[test]
    fn counts_normalize_set_prefix() {
        let t = table(&["BOT_283"]);
        assert!(ids_touch_counter(["CORE_BOT_283"], &t));
        assert!(!ids_touch_counter(["NOT_A_CARD"], &t));
        assert_eq!(count_played_against([("CORE_BOT_283", 2), ("X", 5)], &t), 2);
    }

    #[test]
    fn simple_arithmetic_helpers() {
        assert_eq!(cthun_pieces_count(2, 3, 4, 5), 4);
        assert_eq!(cthun_pieces_count(0, 0, 0, 0), 0);
        assert_eq!(titan_abilities_used(1, 0, 1), 2);
        assert_eq!(elemental_streak_display(-3, 1), 1);
        assert_eq!(ceaseless_events(CeaselessInput::default()), 0);
        assert_eq!(
            ceaseless_events(CeaselessInput {
                my_played: 60,
                opp_played: 60,
                ..CeaselessInput::default()
            }),
            120
        );
    }

    #[test]
    fn libram_reduction_counts_play_and_death() {
        let grave = [
            GraveCountLite {
                card_id: "GDB_726",
                count: 1,
                kind: "died",
            },
            GraveCountLite {
                card_id: "GDB_721",
                count: 1,
                kind: "discarded",
            },
        ];
        assert_eq!(
            libram_reduction_total([("BT_026", 1), ("CORE_BT_020", 2)], grave),
            2 + 2 + 1
        );
    }

    #[test]
    fn unique_races_skip_all_and_non_minions() {
        let races = unique_minion_races(["a", "b", "c"], |id| match id {
            "a" => Some((Some("MINION".to_owned()), vec!["beast".to_owned()])),
            "b" => Some((Some("SPELL".to_owned()), vec!["DRAGON".to_owned()])),
            _ => Some((None, vec!["ALL".to_owned(), "MURLOC".to_owned()])),
        });
        assert_eq!(races, vec!["BEAST", "MURLOC"]);
    }
}
