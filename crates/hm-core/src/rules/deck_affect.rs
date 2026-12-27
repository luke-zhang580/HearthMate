//! 手牌 / 场面「减费或改牌库」联动。
//!
//! 列出当前仍受影响的牌（剩余牌库或手牌）。只收录能用声明式过滤器编码的卡；
//! 查询 id 不含 `CORE_` / `VAN_`（与抽牌池同口径）。
//!
//! # 来源谓词（`gained` / `copiedFromOpponent` / `otherClass` / `includeDeck`）
//!
//! 卡面过滤器以外，规则还声明来源谓词，区分获得、从对手复制、异职业及是否包含牌库。
//! 查询列表按 `deckAffect.json` 的过滤器与来源条件计算。
//!
//! # 「从对手复制」的证据：creator 表（`copiedFromOpponentCreators`）
//!
//! 日志里没有「这张是复制自对手」的标签，能用的证据是实体的 CREATOR：身份窃贼、思维窃取、
//! 心灵咒术师……这类卡造出来的牌必定是对手牌的复制。同文件的 `copiedFromOpponentCreators`
//! 段登记这些卡（卡牌 id → 说明），tracker 按实体的 CREATOR 查表：手牌侧看手牌实体的创建者，
//! 牌库侧看已知洗入牌逐张记下的创建者（大主教本尼迪塔斯、裂魂者阿扎莉娜……）。
//!
//! 收录口径：卡文说「把对手 / 敌方的牌复制进你的手牌或牌库」（登记表的卡文断言即此）。
//! 不收：复制进场 / 直接施放的（`EX1_345` 心灵游戏、`BT_198` 灵魂之镜等，不在手牌 / 牌库）；
//! 同一张卡造出的牌来源混杂的（`TIME_432` 一张取自己牌库、一张取对手；「可疑的」系列与
//! `JAIL_861` 是把复制给对手，造给自己的是发现选项）——分不清逐张来源的一律不收，宁可少列。
//!
//! # 入场即为永久效果的英雄技能（`passiveHeroPowers`）
//!
//! `playerEffects` 按附魔实体确认玩家效果；拉吉把随从变成的被动英雄技能（`BE_004p` 阳炎耀光）
//! 没有附魔，是英雄技能实体本身进 PLAY 就该作为永久效果显示。这一段登记这类英雄技能（id → 说明），
//! tracker 的 `play_effect_kind` 对 `HERO_POWER` 类型只认表里的（此前写死 `BE_004p`）。
//! # 给手牌赋予机制的附魔：`grantedMechanics` 段
//!
//! 手牌来源的生成池按**印刷**机制筛手牌（HDT / Firestone 同口径），而龙骑士塔瑞萨 `DRG_235`
//! 的亡语会给手牌里的龙挂上 `DRG_235e`——那张龙从此有亡语，印刷上却没有，池会漏列。日志里没有
//! 样本证明手牌实体会同步 `DEATHRATTLE` 标签，所以 tracker 不读标签、不猜：这一段登记
//! 「已知会给宿主赋予某机制」的附魔（机制 → 附魔 id → 说明），某侧手里有实体挂着其中一张时，
//! 判该机制的手牌池整块不出（`tracker::pools`）。
//!
//! 收录口径：附魔卡文自己写着这个机制（`Deathrattle:`），且来源卡卡文说把它给**手牌**里的牌
//! （「in your hand」）。给场上随从的（`BT_025e` 智慧圣契、`UNG_956e` 灵魂回响……）不收——
//! 场上实体不在手牌池里；来源卡自己身上的（`CATA_563e2`）也不收。

use indexmap::IndexMap;
#[cfg(any(test, feature = "test-support"))]
use indexmap::IndexSet;
use serde::{Deserialize, Serialize};

pub use hm_contract::types::AffectKind;

use crate::card_id::strip_set_prefix;

use super::data::RuleLoader;
#[cfg(any(test, feature = "test-support"))]
use super::data::TableSource;
#[cfg(any(test, feature = "test-support"))]
use super::meta::{rule_table, RuleExpect, RuleMetaError, RuleTable};
use super::pools::{
    card_matches_draw_pool, uses_deck_list_keys, uses_deck_only_card_keys, uses_set_keys,
    DrawPoolCard, DrawPoolFilter, DRAW_POOL_FILTER_KEYS,
};

/// [`DeckAffectRule`] 自己的键（过滤器平铺进来的键见 [`DRAW_POOL_FILTER_KEYS`]）。
pub const DECK_AFFECT_OWN_KEYS: [&str; 6] = [
    "affect",
    "source",
    "gained",
    "copiedFromOpponent",
    "otherClass",
    "includeDeck",
];

/// 联动来源：牌库还是手牌。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DeckAffectSource {
    Deck,
    Hand,
}

/// 一条联动规则：过滤器表示「它会改 / 抽的那类牌」。
///
/// `#[serde(flatten)]` 将过滤器字段平铺到同一层 JSON。
///
/// `filter` 只能描述**卡面形态**（类型 / 种族 / 费用 / 学派…），
/// 而「不在你的牌库中」「另一个职业的牌」这类卡说的是**来源**——同一张火球术
/// 发现来的受影响、卡组里带的不受影响。四个可选的来源谓词补这一维，
/// 只对 `source: hand` 生效（`source: deck` 走剩余牌库，那里没有来源可谈）。
///
/// 「从对手复制」与「另一职业」是两个谓词：同职业内战里偷来的法师牌不是
/// 「另一职业」，发现来的异职业牌也不是「从对手复制」。原先合成一个 `foreign` 布尔，
/// 两头都错。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DeckAffectRule {
    /// 缺省 = 只说这些牌受影响，不是减费也不是加成（如范达尔·鹿盔、纸板魔像、蒸汽清洁器）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub affect: Option<AffectKind>,
    pub source: DeckAffectSource,
    /// 非本人牌库起始牌：发现 / 生成 / 偷取 / 复制。
    /// 例：`LOOT_537` 魔网操控者「如果你的手牌中有你的套牌之外的牌，则这些牌的
    /// 法力值消耗减少（2）点」。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gained: Option<bool>,
    /// 从对手处复制（来源确定的敌方复制，见 [`HandAffectEntity::copied_from_opponent`]）。
    /// 例：`REV_246` 神秘访客「使你从对手处复制的卡牌的法力值消耗减少（2）点」。
    #[serde(
        default,
        rename = "copiedFromOpponent",
        skip_serializing_if = "Option::is_none"
    )]
    pub copied_from_opponent: Option<bool>,
    /// 另一职业的牌（判定同 tess：多职业卡看 `classes`，中立不算）。
    /// 例：`KAR_070` 虚灵商人「如果你的手牌中有另一职业的卡牌，则其法力值消耗
    /// 减少（2）点」。
    #[serde(
        default,
        rename = "otherClass",
        skip_serializing_if = "Option::is_none"
    )]
    pub other_class: Option<bool>,
    /// 效果不限于手牌：牌库里**已知**的获得牌（`createdCards`）一并列出，
    /// 并给出身份未知的复制数（`unknownCount`）。
    /// 例：`REV_246` 神秘访客「使你从对手处复制的卡牌的法力值消耗减少（2）点」
    /// ——卡文不限区域，裂魂者洗进牌库的那几张同样受影响；
    /// `JAIL_434` 被奴役的影魔写的是「使你**手牌中**……」，就不开这一项。
    #[serde(
        default,
        rename = "includeDeck",
        skip_serializing_if = "Option::is_none"
    )]
    pub include_deck: Option<bool>,
    #[serde(flatten)]
    pub filter: DrawPoolFilter,
}

/// 手牌 / 「获得账」里的一个实体，供来源谓词判定。
///
/// 谓词是实体级的而不是卡级的：同一张卡可以既在卡组里又是发现来的，
/// 只有实体才知道自己的来路。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct HandAffectEntity {
    pub card_id: String,
    /// 非本人牌库起始牌（登记在 `myHandGained` / `created` 上）
    pub gained: bool,
    /// 来源确定的敌方复制：`HandGained.foreign`（裂魂者复制，或从自己牌库抽到却不在卡组码里），
    /// 或实体的 CREATOR 在「复制对手牌」表里（牌库侧的已知洗入牌按逐张记下的
    /// CREATOR 判）。没有证据的一律不算（宁可少列，不猜）。
    pub copied_from_opponent: bool,
    /// 另一职业的牌（`tracker::related::card_is_other_class`；职业未知不算）。
    pub other_class: bool,
    /// 实体就在手牌里；`false` = 只在「获得账」上（已洗入牌库的敌方复制等），
    /// 只有 `includeDeck` 规则看得到
    pub in_hand: bool,
}

/// 实体的**来源**是否满足规则（卡面形态另由 [`card_matches_deck_affect`] 判）。
#[must_use]
pub fn entity_matches_deck_affect(entity: &HandAffectEntity, rule: &DeckAffectRule) -> bool {
    // 不在手牌里的获得牌只对 includeDeck 规则可见：否则「手牌中……」那类卡
    // 会把已经洗进牌库的复制也列出来
    if !entity.in_hand && rule.include_deck != Some(true) {
        return false;
    }
    if rule.gained.is_some_and(|want| want != entity.gained) {
        return false;
    }
    if rule
        .copied_from_opponent
        .is_some_and(|want| want != entity.copied_from_opponent)
    {
        return false;
    }
    if rule
        .other_class
        .is_some_and(|want| want != entity.other_class)
    {
        return false;
    }
    true
}

/// 卡是否落在该联动规则的过滤器里（与抽牌池同口径）。
#[must_use]
pub fn card_matches_deck_affect(card: &DrawPoolCard, rule: &DeckAffectRule) -> bool {
    card_matches_draw_pool(card, &rule.filter)
}

const FILE: &str = "deckAffect.json";
/// 规则文件的 schema 标识。
pub const SCHEMA: &str = "hearthmate.rules.deckAffect/1";

/// 「复制对手牌」creator 表在规则文件里的键。
pub const COPY_CREATORS_KEY: &str = "copiedFromOpponentCreators";

/// 入场即为永久效果的英雄技能表在规则文件里的键。
pub const PASSIVE_HERO_POWERS_KEY: &str = "passiveHeroPowers";

/// creator 表的卡文断言：卡文须说到「复制」与「对手 / 敌方」（登记进 `rule_tables` 由规则表校验核对）。
#[cfg(any(test, feature = "test-support"))]
pub const COPY_CREATOR_TEXT: &str =
    r"(?i)(opponent|enemy).*\bcop(y|ies|ied)\b|\bcop(y|ies|ied)\b.*(opponent|enemy)";

/// `copiedFromOpponentCreators` 段：卡牌 id（去系列前缀）→ 说明。
///
/// 值须是非空字符串（给人看的卡名 + 复制去向）；不是的条目丢弃并留痕（
/// 装表前的非法项一律留痕，不静默吞掉）。
fn copy_creators(
    loader: &mut RuleLoader,
    raw: Option<&serde_json::Value>,
) -> IndexMap<String, String> {
    let mut out = IndexMap::new();
    let Some(raw) = raw else {
        return out;
    };
    let Some(map) = raw.as_object() else {
        loader.note(FILE, format!("{COPY_CREATORS_KEY} 不是对象，已忽略"));
        return out;
    };
    for (id, note) in map {
        match note.as_str().filter(|s| !s.is_empty()) {
            Some(note) => {
                out.insert(strip_set_prefix(id).to_owned(), note.to_owned());
            }
            None => loader.note(
                FILE,
                format!("{COPY_CREATORS_KEY} 条目 {id} 的说明须为非空字符串，已丢弃"),
            ),
        }
    }
    out
}

/// 「给手牌赋予机制的附魔」段在规则文件里的键。
pub const GRANTED_MECHANICS_KEY: &str = "grantedMechanics";
pub const PLAYED_GLOBAL_EFFECTS_KEY: &str = "playedGlobalEffects";

/// 机制名须是 CardDefs 标签的写法（`DEATHRATTLE` / `DIVINE_SHIELD`）：大写字母与下划线。
fn is_mechanic_tag(name: &str) -> bool {
    !name.is_empty()
        && name.starts_with(|c: char| c.is_ascii_uppercase())
        && name.chars().all(|c| c.is_ascii_uppercase() || c == '_')
}

/// `grantedMechanics` 段：机制 → （附魔 id（去系列前缀）→ 说明）。
///
/// 机制名不是标签写法、附魔表不是对象、说明不是非空字符串的条目都丢弃并留痕；
/// 登记成空表的机制不留在表里（空表登记不过规则表校验）。
fn granted_mechanics(
    loader: &mut RuleLoader,
    raw: Option<&serde_json::Value>,
) -> IndexMap<String, IndexMap<String, String>> {
    let mut out: IndexMap<String, IndexMap<String, String>> = IndexMap::new();
    let Some(raw) = raw else {
        return out;
    };
    let Some(map) = raw.as_object() else {
        loader.note(FILE, format!("{GRANTED_MECHANICS_KEY} 不是对象，已忽略"));
        return out;
    };
    for (mechanic, entries) in map {
        if !is_mechanic_tag(mechanic) {
            loader.note(
                FILE,
                format!("{GRANTED_MECHANICS_KEY} 的机制 {mechanic} 不是标签写法，已忽略"),
            );
            continue;
        }
        let Some(entries) = entries.as_object() else {
            loader.note(
                FILE,
                format!("{GRANTED_MECHANICS_KEY}.{mechanic} 不是对象，已忽略"),
            );
            continue;
        };
        let mut ids = IndexMap::new();
        for (id, note) in entries {
            match note.as_str().filter(|s| !s.is_empty()) {
                Some(note) => {
                    ids.insert(strip_set_prefix(id).to_owned(), note.to_owned());
                }
                None => loader.note(
                    FILE,
                    format!(
                        "{GRANTED_MECHANICS_KEY}.{mechanic} 条目 {id} 的说明须为非空字符串，已丢弃"
                    ),
                ),
            }
        }
        if !ids.is_empty() {
            out.insert(mechanic.clone(), ids);
        }
    }
    out
}

/// 联动规则表（`data/rules/deckAffect.json`）。
///
/// 与抽牌池重叠时，tracker 在抽牌池结果上挂 affect，不另造一份假列表。
/// `affect` / `source` 非法的条目直接丢弃——错的联动列表比没有更坏。
#[derive(Debug, Clone, Default)]
pub struct DeckAffectTables {
    rules: IndexMap<String, DeckAffectRule>,
    player_effects: IndexMap<String, PlayerEffectRule>,
    /// 「复制对手牌」的生成者（去系列前缀的 id → 说明）。
    copied_from_opponent_creators: IndexMap<String, String>,
    /// 入场即为永久效果的英雄技能（去系列前缀的 id → 说明）。
    passive_hero_powers: IndexMap<String, String>,
    /// 给手牌赋予机制的附魔（机制 → 去系列前缀的附魔 id → 说明）。
    granted_mechanics: IndexMap<String, IndexMap<String, String>>,
    /// 无独立玩家附魔的永久/仪式/对战开始全局效果卡（去系列前缀的卡号 → 规则）。
    played_global_effects: IndexMap<String, GlobalCardEffectRule>,
    /// 登记头；文件没装上时为 `None`：表不登记。
    #[cfg(any(test, feature = "test-support"))]
    source: Option<TableSource>,
}

/// 无独立附魔实体、按打出或对战开始生效的全局/仪式效果卡（如 `BE_728`、`JAIL_504`、`CATA_EVENT_110` 与仪式法术）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GlobalCardEffectRule {
    #[serde(default)]
    pub unique: bool,
    #[serde(default)]
    pub mode: PlayerEffectMode,
    #[serde(default)]
    pub target: PlayerEffectTarget,
    #[serde(default)]
    pub start_of_game: bool,
}

/// 已由公开附魔实体确认的玩家效果。来源卡仅用于显示，不以打出来源卡推断效果生效。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PlayerEffectRule {
    pub card_id: String,
    pub unique: bool,
    #[serde(default)]
    pub mode: PlayerEffectMode,
    #[serde(default)]
    pub target: PlayerEffectTarget,
    /// 倒计时 / 计次类效果的进度（`card-support-questions.md` Q17：艾维娜、泰兰德的计数器走持续效果面板）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub progress: Option<EffectProgressRule>,
}

/// 附魔实体上记进度的数值标签；`countdown` 为 `true` 时值在倒数，进度 = 总数 − 值。
///
/// `total` 可缺省：没有总数的进度把游戏给的脚本值**原样**显示成一个数字（死亡轮盘 `TOY_529e1`，
/// HDT 2698623 `Counters/WheelOfDeathTurnsCounter.cs` 也只显示数字），有总数的写成「x/y」。
/// `countdown` 只对有总数的进度有意义（没有总数就没有「总数 − 值」可算），两者并写的条目装表时丢弃并留痕。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EffectProgressRule {
    pub tag: ScriptDataTag,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total: Option<i64>,
    #[serde(default)]
    pub countdown: bool,
    /// 进度读数 `> 0 && <= danger_le` 时在持续效果行显示致命警示（如死亡轮盘剩余 ≤ 2 回合）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub danger_le: Option<i64>,
    /// 剩余步数 `<= danger_rem_le` 时显示致命警示（适用于向上计数的倒计时，如阿纳克洛斯 `total=2, value=1` 剩 1 回合）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub danger_rem_le: Option<i64>,
}

impl EffectProgressRule {
    /// 没有总数却写了倒数：矛盾条目，装表时丢弃。
    fn countdown_without_total(self) -> bool {
        self.countdown && self.total.is_none()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ScriptDataTag {
    #[serde(rename = "TAG_SCRIPT_DATA_NUM_1")]
    Num1,
    #[serde(rename = "TAG_SCRIPT_DATA_NUM_2")]
    Num2,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PlayerEffectMode {
    #[default]
    Permanent,
    /// One live enchantment per charge; TAG_SCRIPT_DATA_NUM_1 is its SpellSchool.
    SpellSchools,
    Conditional,
    Temporary,
}

/// The enchantment controller can differ from the player affected by it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum PlayerEffectTarget {
    #[default]
    #[serde(rename = "self")]
    Controller,
    #[serde(rename = "enemy")]
    Opponent,
    #[serde(rename = "both")]
    Both,
}

impl DeckAffectTables {
    pub(super) fn load(loader: &mut RuleLoader) -> Self {
        let file = loader.load_rule_file(FILE, SCHEMA);
        let raw = file.as_ref();
        // `affect` / `source` 是必填枚举：值非法时 serde 反序列化失败，丢弃该条目并留痕，
        // 只保留登记在 KINDS 中的种类。
        //
        // 键名拼错：过滤器是 `flatten` 平铺进来的，serde 的 `deny_unknown_fields`
        // 管不到这一层，未知键会被静默吞掉、约束随之消失（fail-open）。按两张键表手查，
        // 有未知键的条目整条丢弃并留痕；`any` 子池是直接反序列化的 [`DrawPoolFilter`]，
        // 由它自己的 `deny_unknown_fields` 拒。
        let mut rules = IndexMap::new();
        // 非对象条目与整段形态错不再静默丢弃
        for (key, obj) in
            loader.object_record_noted(FILE, "rules", raw.and_then(|v| v.get("rules")))
        {
            let unknown: Vec<String> = obj
                .keys()
                .filter(|k| {
                    !DECK_AFFECT_OWN_KEYS.contains(&k.as_str())
                        && !DRAW_POOL_FILTER_KEYS.contains(&k.as_str())
                })
                .cloned()
                .collect();
            if !unknown.is_empty() {
                loader.note(
                    FILE,
                    format!(
                        "条目 {key} 含未知键 {unknown:?}，已丢弃（键名拼错会让过滤器静默放宽）"
                    ),
                );
                continue;
            }
            match serde_json::from_value::<DeckAffectRule>(serde_json::Value::Object(obj)) {
                Ok(rule) if uses_deck_list_keys(&rule.filter) => {
                    loader.note(
                        FILE,
                        format!("条目 {key} 用了只有牌库清单支持的按张数判定的键，已丢弃"),
                    );
                }
                Ok(rule)
                    if rule.source == DeckAffectSource::Hand
                        && (uses_set_keys(&rule.filter)
                            || uses_deck_only_card_keys(&rule.filter)) =>
                {
                    loader.note(
                        FILE,
                        format!(
                            "条目 {key} 是手牌来源，不能用只对牌库集合成立的键或只在牌库判定的单卡键，已丢弃"
                        ),
                    );
                }
                Ok(rule) => {
                    rules.insert(key, rule);
                }
                Err(err) => loader.note(FILE, format!("条目 {key} 结构非法（{err}），已丢弃")),
            }
        }
        let copied_from_opponent_creators =
            copy_creators(loader, raw.and_then(|v| v.get(COPY_CREATORS_KEY)));
        // 非字符串说明的条目丢弃并留痕；键按基础 id 存
        let passive_hero_powers: IndexMap<String, String> = loader
            .string_record_noted(
                FILE,
                PASSIVE_HERO_POWERS_KEY,
                raw.and_then(|v| v.get(PASSIVE_HERO_POWERS_KEY)),
            )
            .into_iter()
            .map(|(id, note)| (strip_set_prefix(&id).to_owned(), note))
            .collect();
        let granted_mechanics =
            granted_mechanics(loader, raw.and_then(|v| v.get(GRANTED_MECHANICS_KEY)));
        if let Some(doc) = raw {
            loader.verified_noted(FILE, None, Some(doc));
        }
        let mut player_effects: IndexMap<String, PlayerEffectRule> = loader.typed_record(
            FILE,
            "playerEffects",
            raw.and_then(|v| v.get("playerEffects")),
        );
        // 进度没有总数却写了倒数：没有「总数 − 值」可算，条目自相矛盾，丢弃并留痕
        player_effects.retain(|key, rule| {
            let contradictory = rule
                .progress
                .is_some_and(EffectProgressRule::countdown_without_total);
            if contradictory {
                loader.note(
                    FILE,
                    format!(
                        "playerEffects 条目 {key} 的 progress 没有 total 却写了 countdown，已丢弃"
                    ),
                );
            }
            !contradictory
        });
        let mut played_global_effects: IndexMap<String, GlobalCardEffectRule> = IndexMap::new();
        for (id, rule) in loader.typed_record::<GlobalCardEffectRule>(
            FILE,
            PLAYED_GLOBAL_EFFECTS_KEY,
            raw.and_then(|v| v.get(PLAYED_GLOBAL_EFFECTS_KEY)),
        ) {
            played_global_effects.insert(strip_set_prefix(&id).to_owned(), rule);
        }
        Self {
            rules,
            player_effects,
            copied_from_opponent_creators,
            passive_hero_powers,
            granted_mechanics,
            played_global_effects,
            #[cfg(any(test, feature = "test-support"))]
            source: raw.map(|doc| TableSource::of(doc, Some(doc))),
        }
    }

    /// 外置表（整表只给用例核对；查询走 [`DeckAffectTables::deck_affect_of`]）。
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn rules(&self) -> &IndexMap<String, DeckAffectRule> {
        &self.rules
    }

    /// 查询卡 → 联动规则（id 归一化）。
    #[must_use]
    pub fn deck_affect_of(&self, card_id: &str) -> Option<&DeckAffectRule> {
        self.rules.get(strip_set_prefix(card_id))
    }

    #[must_use]
    pub fn player_effect_of(&self, enchantment_id: &str) -> Option<&PlayerEffectRule> {
        self.player_effects.get(strip_set_prefix(enchantment_id))
    }

    /// CREATOR 是这张卡的实体是不是来源确定的敌方复制（id 归一化）。
    #[must_use]
    pub fn copies_from_opponent(&self, creator_card_id: &str) -> bool {
        self.copied_from_opponent_creators
            .contains_key(strip_set_prefix(creator_card_id))
    }

    /// 入场即为永久效果的英雄技能表（id → 说明）。
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn passive_hero_powers(&self) -> &IndexMap<String, String> {
        &self.passive_hero_powers
    }

    /// 这个英雄技能进 PLAY 就是永久效果（id 归一化）。
    #[must_use]
    pub fn is_passive_hero_power(&self, card_id: &str) -> bool {
        self.passive_hero_powers
            .contains_key(strip_set_prefix(card_id))
    }

    /// 这张附魔是否已知会给宿主赋予印刷上没有的 `mechanic`（`grantedMechanics` 段，id 归一化）。
    /// 表外的附魔一律 `false`：不认识的附魔不当作赋予了机制，也不当作没赋予——调用方只拿它拦已知项。
    #[must_use]
    pub fn grants_mechanic(&self, enchantment_id: &str, mechanic: &str) -> bool {
        self.granted_mechanics
            .get(mechanic)
            .is_some_and(|ids| ids.contains_key(strip_set_prefix(enchantment_id)))
    }

    /// 无独立附魔的全局/仪式效果卡规则（id 归一化）。
    #[must_use]
    pub fn played_global_effect_of(&self, card_id: &str) -> Option<&GlobalCardEffectRule> {
        self.played_global_effects.get(strip_set_prefix(card_id))
    }

    /// 规则表登记。
    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn rule_tables(&self) -> Vec<Result<RuleTable, RuleMetaError>> {
        let Some(source) = &self.source else {
            return Vec::new();
        };
        let mut tables = vec![
            // 表名沿用最初只登记永久效果时的叫法；现登记全部 `playerEffects`
            // （永久、条件、临时与学派份数，见 [`PlayerEffectMode`]）。
            rule_table(
                "PERMANENT_PLAYER_EFFECTS",
                "HearthSim/Hearthstone-Deck-Tracker 2698623 EffectSystem (156 effects), HearthDb 47b0fa0 IDs + CardDefs 256589; BE_337e2 charges verified in local 2026-11-01 Power.log; HDT counters AvianaElunesChosenTurnCounter / TyrandeSpellsPlayedCounter (EDR_895t / EDR_464e2 progress) verified in local 2026-11-01 / 2026-11-05 Power.log; HDT counters WheelOfDeathTurnsCounter / AnachronosTurnCounter (TOY_529e1 / RLK_919e progress, target both) from the counter sources only, no local Power.log sample yet",
                "2026-11-08",
                self.player_effects.keys().cloned(),
                Some(RuleExpect::types(&["ENCHANTMENT"])),
                &source.game_build,
            ),
            rule_table(
                "PLAYER_EFFECT_SOURCES",
                "HearthSim/Hearthstone-Deck-Tracker 2698623 EffectSystem display sources + HearthDb 47b0fa0 IDs + CardDefs 256589",
                "2026-11-05",
                self.player_effects.values().map(|rule| rule.card_id.clone()),
                Some(RuleExpect::types(&["MINION", "SPELL", "LOCATION", "HERO", "WEAPON"])),
                &source.game_build,
            ),
            rule_table(
                "DECK_AFFECT_RULES",
                &source.src,
                &source.verified,
                self.rules.keys().cloned(),
                // 卡文必须真在改费用 / 加身材（`AV_109` 凝冰护盾、`ONY_017` 拉希奥的角
                // 这类错条目只查类型照样过）；`double` 对应「属性值翻倍」（`DEEP_036`）。
                // 不分减费 / 加成的三张各按专有措辞放行：范达尔·鹿盔（抉择两个效果都有）、
                // 纸板魔像（光环持续时间）、蒸汽清洁器（摧毁不在起始套牌的牌）
                Some(RuleExpect {
                    text_pattern: Some(
                        r"(?i)cost|\+\d+/\+\d+|give|double|both effects combined|duration of auras|didn.t start there"
                            .to_owned(),
                    ),
                    ..RuleExpect::types(&["MINION", "SPELL", "WEAPON"])
                }),
                &source.game_build,
            ),
            // 过滤器点名的卡
            rule_table(
                "DECK_AFFECT_NAMED_IDS",
                &source.src,
                &source.verified,
                {
                    let mut named = IndexSet::new();
                    for rule in self.rules.values() {
                        super::pools::draw_filter_ids(&rule.filter, &mut named);
                    }
                    named
                },
                None,
                &source.game_build,
            ),
            // 「复制对手牌」的生成者：卡文须说到复制对手 / 敌方的牌。
            // 含宝藏 / 套牌这类不可收藏 token 与 Copycat 的延时附魔（DED_514e）
            rule_table(
                "COPIED_FROM_OPPONENT_CREATORS",
                &source.src,
                &source.verified,
                self.copied_from_opponent_creators.keys().cloned(),
                Some(RuleExpect {
                    text_pattern: Some(COPY_CREATOR_TEXT.to_owned()),
                    ..RuleExpect::types(&["MINION", "SPELL", "WEAPON", "LOCATION", "ENCHANTMENT"])
                }),
                &source.game_build,
            ),
            // 入场即为永久效果的英雄技能：阳炎耀光的卡文是模板占位符，只能锁类型
            rule_table(
                "PASSIVE_HERO_POWERS",
                &source.src,
                &source.verified,
                self.passive_hero_powers.keys().cloned(),
                Some(RuleExpect::types(&["HERO_POWER"])),
                &source.game_build,
            ),
            rule_table(
                "PLAYED_GLOBAL_EFFECTS",
                "Firestone 19.5.10 global-effects / ritualGlobalEffects + HSJSON enUS cards.json",
                &source.verified,
                self.played_global_effects.keys().cloned(),
                Some(RuleExpect::types(&["MINION", "SPELL"])),
                &source.game_build,
            ),
        ];
        // 给手牌赋予机制的附魔：每种机制一张表 `<机制>_GRANTING_ENCHANTMENTS`；
        // 附魔卡文必须自己写着这个机制（`DEATHRATTLE` → “deathrattle”、`DIVINE_SHIELD` → “divine shield”）。
        for (mechanic, ids) in &self.granted_mechanics {
            tables.push(rule_table(
                &format!("{mechanic}_GRANTING_ENCHANTMENTS"),
                &source.src,
                &source.verified,
                ids.keys().cloned(),
                Some(RuleExpect {
                    text_pattern: Some(format!(
                        "(?i){}",
                        mechanic.to_ascii_lowercase().replace('_', " ")
                    )),
                    ..RuleExpect::types(&["ENCHANTMENT"])
                }),
                &source.game_build,
            ));
        }
        tables
    }
}

#[cfg(test)]
mod tests {
    use super::{
        entity_matches_deck_affect, AffectKind, DeckAffectRule, DeckAffectSource, HandAffectEntity,
    };

    fn rule(json: serde_json::Value) -> DeckAffectRule {
        serde_json::from_value(json).expect("应能反序列化")
    }

    /// `copied`：来源确定的敌方复制；他职业谓词在这组用例里与之取同值（两个谓词的
    /// 独立性由 `copied_and_other_class_are_independent` 单独锁）。
    fn entity(gained: bool, copied: bool, in_hand: bool) -> HandAffectEntity {
        HandAffectEntity {
            card_id: "X".to_owned(),
            gained,
            copied_from_opponent: copied,
            other_class: copied,
            in_hand,
        }
    }

    #[test]
    fn provenance_predicates_round_trip() {
        let r = rule(serde_json::json!({
            "affect": "costReduce", "source": "hand",
            "gained": true, "copiedFromOpponent": true, "otherClass": false,
            "includeDeck": true
        }));
        assert_eq!(r.gained, Some(true));
        assert_eq!(r.copied_from_opponent, Some(true));
        assert_eq!(r.other_class, Some(false));
        assert_eq!(r.include_deck, Some(true));
        let back = serde_json::to_value(&r).expect("应能序列化");
        assert_eq!(back["includeDeck"], true, "落盘键名是 camelCase");
        assert_eq!(back["copiedFromOpponent"], true);
        assert_eq!(back["otherClass"], false);

        // 三项都缺省时不写出来（旧规则的 JSON 一字不变）
        let plain = rule(serde_json::json!({
            "affect": "costReduce", "source": "hand", "type": "SPELL"
        }));
        assert_eq!(
            (
                plain.gained,
                plain.copied_from_opponent,
                plain.other_class,
                plain.include_deck
            ),
            (None, None, None, None)
        );
        let back = serde_json::to_value(&plain).expect("应能序列化");
        assert!(back.get("gained").is_none() && back.get("includeDeck").is_none());
    }

    #[test]
    fn rules_without_predicates_take_every_hand_entity() {
        let r = rule(serde_json::json!({ "affect": "costReduce", "source": "hand" }));
        for (gained, foreign) in [(false, false), (true, false), (false, true), (true, true)] {
            assert!(entity_matches_deck_affect(
                &entity(gained, foreign, true),
                &r
            ));
        }
        assert!(
            !entity_matches_deck_affect(&entity(true, true, false), &r),
            "没开 includeDeck 就看不见牌库侧的获得牌"
        );
    }

    #[test]
    fn gained_and_copied_are_independent_filters() {
        let gained_only = rule(serde_json::json!({
            "affect": "costReduce", "source": "hand", "gained": true
        }));
        assert!(entity_matches_deck_affect(
            &entity(true, false, true),
            &gained_only
        ));
        assert!(!entity_matches_deck_affect(
            &entity(false, true, true),
            &gained_only
        ));

        let copied_only = rule(serde_json::json!({
            "affect": "costReduce", "source": "hand", "copiedFromOpponent": true
        }));
        assert!(entity_matches_deck_affect(
            &entity(false, true, true),
            &copied_only
        ));
        assert!(!entity_matches_deck_affect(
            &entity(true, false, true),
            &copied_only
        ));

        // `false` 是有意义的取值，不等于缺省
        let never_gained = rule(serde_json::json!({
            "affect": "buff", "source": "hand", "gained": false
        }));
        assert!(entity_matches_deck_affect(
            &entity(false, false, true),
            &never_gained
        ));
        assert!(!entity_matches_deck_affect(
            &entity(true, false, true),
            &never_gained
        ));
    }

    /// 「从对手复制」与「另一职业」各判各的——同职业的敌方复制只满足前者，
    /// 发现来的他职业牌只满足后者。
    #[test]
    fn copied_and_other_class_are_independent() {
        let copied = rule(serde_json::json!({
            "affect": "costReduce", "source": "hand", "copiedFromOpponent": true
        }));
        let other = rule(serde_json::json!({
            "affect": "costReduce", "source": "hand", "otherClass": true
        }));
        let same_class_copy = HandAffectEntity {
            card_id: "COPY".to_owned(),
            gained: true,
            copied_from_opponent: true,
            other_class: false,
            in_hand: true,
        };
        let discovered_other_class = HandAffectEntity {
            card_id: "DISC".to_owned(),
            gained: true,
            copied_from_opponent: false,
            other_class: true,
            in_hand: true,
        };
        assert!(entity_matches_deck_affect(&same_class_copy, &copied));
        assert!(!entity_matches_deck_affect(&same_class_copy, &other));
        assert!(!entity_matches_deck_affect(
            &discovered_other_class,
            &copied
        ));
        assert!(entity_matches_deck_affect(&discovered_other_class, &other));
    }

    #[test]
    fn include_deck_opens_the_ledger_side() {
        let r = rule(serde_json::json!({
            "affect": "costReduce", "source": "hand",
            "gained": true, "copiedFromOpponent": true, "includeDeck": true
        }));
        assert!(entity_matches_deck_affect(&entity(true, true, false), &r));
        assert!(entity_matches_deck_affect(&entity(true, true, true), &r));
        assert!(
            !entity_matches_deck_affect(&entity(true, false, false), &r),
            "来源谓词照样要过"
        );
    }

    #[test]
    fn rule_flattens_filter_fields() {
        let rule: DeckAffectRule = serde_json::from_value(serde_json::json!({
            "affect": "costReduce",
            "source": "deck",
            "type": "MINION",
            "race": "DRAGON"
        }))
        .expect("应能反序列化");
        assert_eq!(rule.affect, Some(AffectKind::CostReduce));
        assert_eq!(rule.source, DeckAffectSource::Deck);
        assert_eq!(rule.filter.card_type.as_deref(), Some("MINION"));
        assert_eq!(rule.filter.race.as_deref(), Some("DRAGON"));
        let back = serde_json::to_value(&rule).expect("应能序列化");
        assert_eq!(back["type"], "MINION");
        assert_eq!(back["affect"], "costReduce");
    }

    /// 「复制对手牌」creator 表登记与查询都按去前缀 id；
    /// 说明不是非空字符串的条目丢弃并留痕；登记成一张独立的规则表。
    #[test]
    fn copy_creators_normalize_ids_and_record_bad_entries() {
        let mut texts = indexmap::IndexMap::new();
        texts.insert(
            super::FILE.to_owned(),
            serde_json::json!({
                "schema": super::SCHEMA,
                "src": "test",
                "verified": "2026-11-06",
                "rules": {},
                "copiedFromOpponentCreators": {
                    "EX1_339": "Thoughtsteal",
                    "CORE_REV_253": "Identity Theft",
                    "BAD_1": 1,
                    "BAD_2": ""
                }
            })
            .to_string(),
        );
        let mut loader = crate::rules::data::RuleLoader::from_texts(texts);
        let t = super::DeckAffectTables::load(&mut loader);
        assert!(t.copies_from_opponent("EX1_339"));
        assert!(t.copies_from_opponent("VAN_EX1_339"), "查询剥前缀");
        assert!(t.copies_from_opponent("REV_253"), "登记时同样剥前缀");
        assert!(!t.copies_from_opponent("LOOT_537"));
        assert!(!t.copies_from_opponent("BAD_1"), "说明非法的条目不进表");
        let issues: Vec<String> = loader.issues().iter().map(ToString::to_string).collect();
        assert_eq!(issues.len(), 2, "{issues:?}");
        assert!(
            issues.iter().all(|i| i.contains(super::COPY_CREATORS_KEY)),
            "{issues:?}"
        );
        let tables: Vec<_> = t.rule_tables().into_iter().filter_map(Result::ok).collect();
        let creators = tables
            .iter()
            .find(|table| table.name == "COPIED_FROM_OPPONENT_CREATORS")
            .map(|table| table.ids.clone());
        assert_eq!(
            creators,
            Some(vec!["EX1_339".to_owned(), "REV_253".to_owned()])
        );
        let names: Vec<&str> = tables.iter().map(|table| table.name.as_str()).collect();
        assert_eq!(
            names,
            vec![
                "PERMANENT_PLAYER_EFFECTS",
                "PLAYER_EFFECT_SOURCES",
                "DECK_AFFECT_RULES",
                "DECK_AFFECT_NAMED_IDS",
                "COPIED_FROM_OPPONENT_CREATORS",
                "PASSIVE_HERO_POWERS",
                "PLAYED_GLOBAL_EFFECTS"
            ]
        );
    }

    /// 入场即为永久效果的英雄技能按去前缀 id 登记与查询；说明非法的条目丢弃并留痕。
    #[test]
    fn passive_hero_powers_normalize_ids_and_record_bad_entries() {
        let mut texts = indexmap::IndexMap::new();
        texts.insert(
            super::FILE.to_owned(),
            serde_json::json!({
                "schema": super::SCHEMA,
                "src": "test",
                "verified": "2026-11-07",
                "rules": {},
                "passiveHeroPowers": { "CORE_BE_004p": "Sun's Radiance", "BAD_1": 1 }
            })
            .to_string(),
        );
        let mut loader = crate::rules::data::RuleLoader::from_texts(texts);
        let t = super::DeckAffectTables::load(&mut loader);
        assert!(t.is_passive_hero_power("BE_004p"), "登记时剥前缀");
        assert!(t.is_passive_hero_power("CORE_BE_004p"), "查询剥前缀");
        assert!(!t.is_passive_hero_power("BE_004"));
        assert!(!t.is_passive_hero_power("BAD_1"), "说明非法的条目不进表");
        assert_eq!(t.passive_hero_powers().len(), 1);
        let issues: Vec<String> = loader.issues().iter().map(ToString::to_string).collect();
        assert_eq!(issues.len(), 1, "{issues:?}");
        assert!(
            issues[0].contains(super::PASSIVE_HERO_POWERS_KEY),
            "{issues:?}"
        );
        let ids = t
            .rule_tables()
            .into_iter()
            .filter_map(Result::ok)
            .find(|table| table.name == "PASSIVE_HERO_POWERS")
            .map(|table| table.ids);
        assert_eq!(ids, Some(vec!["BE_004p".to_owned()]));
    }

    /// `grantedMechanics` 按机制分表装入、查询剥前缀；机制名不是标签写法 / 附魔表不是对象 /
    /// 说明非法的条目丢弃并留痕；每种机制登记一张 `<机制>_GRANTING_ENCHANTMENTS`，卡文断言按机制名生成。
    #[test]
    fn granted_mechanics_load_per_mechanic_and_register_tables() {
        let mut texts = indexmap::IndexMap::new();
        texts.insert(
            super::FILE.to_owned(),
            serde_json::json!({
                "schema": super::SCHEMA,
                "src": "test",
                "verified": "2026-11-07",
                "rules": {},
                "grantedMechanics": {
                    "DEATHRATTLE": {
                        "DRG_235e": "Rider Talritha",
                        "CORE_LOOT_500e": "Wielding Val'anyr",
                        "BAD_1": "",
                        "BAD_2": 7
                    },
                    "DIVINE_SHIELD": { "X_1e": "x" },
                    "deathrattle": { "Y_1e": "y" },
                    "TAUNT": ["Z_1e"],
                    "RUSH": { "W_1e": 1 }
                }
            })
            .to_string(),
        );
        let mut loader = crate::rules::data::RuleLoader::from_texts(texts);
        let t = super::DeckAffectTables::load(&mut loader);
        assert!(t.grants_mechanic("DRG_235e", "DEATHRATTLE"));
        assert!(
            t.grants_mechanic("CORE_DRG_235e", "DEATHRATTLE"),
            "查询剥前缀"
        );
        assert!(
            t.grants_mechanic("LOOT_500e", "DEATHRATTLE"),
            "登记时同样剥前缀"
        );
        assert!(t.grants_mechanic("X_1e", "DIVINE_SHIELD"));
        assert!(!t.grants_mechanic("DRG_235e", "TAUNT"), "机制要对得上");
        assert!(
            !t.grants_mechanic("Y_1e", "deathrattle"),
            "小写机制名不是标签写法"
        );
        for (id, mechanic) in [
            ("BAD_1", "DEATHRATTLE"),
            ("BAD_2", "DEATHRATTLE"),
            ("Z_1e", "TAUNT"),
            ("W_1e", "RUSH"),
            ("TTN_401e", "DEATHRATTLE"),
        ] {
            assert!(!t.grants_mechanic(id, mechanic), "{id} 不该在表里");
        }
        let issues: Vec<String> = loader.issues().iter().map(ToString::to_string).collect();
        assert_eq!(issues.len(), 5, "{issues:?}");
        assert!(
            issues
                .iter()
                .all(|i| i.contains(super::GRANTED_MECHANICS_KEY)),
            "{issues:?}"
        );
        let tables: Vec<_> = t
            .rule_tables()
            .into_iter()
            .filter_map(Result::ok)
            .filter(|table| table.name.ends_with("_GRANTING_ENCHANTMENTS"))
            .collect();
        let names: Vec<&str> = tables.iter().map(|table| table.name.as_str()).collect();
        assert_eq!(
            names,
            vec![
                "DEATHRATTLE_GRANTING_ENCHANTMENTS",
                "DIVINE_SHIELD_GRANTING_ENCHANTMENTS"
            ],
            "空表 / 非法机制不登记"
        );
        assert_eq!(
            tables[0].ids,
            vec!["DRG_235e".to_owned(), "LOOT_500e".to_owned()]
        );
        let expect = tables[1].expect.clone().expect("带语义断言");
        assert_eq!(expect.types, Some(vec!["ENCHANTMENT".to_owned()]));
        assert_eq!(expect.text_pattern.as_deref(), Some("(?i)divine shield"));
        // 没有这一段的旧文件：不登记、不认任何附魔
        let mut empty = crate::rules::data::RuleLoader::from_texts(
            [(
                super::FILE.to_owned(),
                serde_json::json!({ "schema": super::SCHEMA, "verified": "2026-11-08", "rules": {} }).to_string(),
            )]
            .into(),
        );
        let t = super::DeckAffectTables::load(&mut empty);
        assert!(!t.grants_mechanic("DRG_235e", "DEATHRATTLE"));
        assert!(empty.issues().is_empty(), "{:?}", empty.issues());
    }

    /// 进度的总数可缺省（原样显示值）；有总数的照旧；没有总数却写了倒数的条目装表时丢弃并留痕。
    /// 落盘时缺省的总数不写出来。
    #[test]
    fn progress_total_is_optional_and_countdown_needs_a_total() {
        use super::{EffectProgressRule, ScriptDataTag};
        let mut texts = indexmap::IndexMap::new();
        texts.insert(
            super::FILE.to_owned(),
            serde_json::json!({
                "schema": super::SCHEMA,
                "src": "test",
                "verified": "2026-11-08",
                "rules": {},
                "playerEffects": {
                    "RAW_1e": {
                        "cardId": "RAW_1", "unique": false, "mode": "temporary", "target": "both",
                        "progress": { "tag": "TAG_SCRIPT_DATA_NUM_1" }
                    },
                    "TOTAL_1e": {
                        "cardId": "TOTAL_1", "unique": false, "mode": "temporary",
                        "progress": { "tag": "TAG_SCRIPT_DATA_NUM_2", "total": 2 }
                    },
                    "DOWN_1e": {
                        "cardId": "DOWN_1", "unique": false, "mode": "temporary",
                        "progress": { "tag": "TAG_SCRIPT_DATA_NUM_1", "total": 3, "countdown": true }
                    },
                    "BAD_1e": {
                        "cardId": "BAD_1", "unique": false, "mode": "temporary",
                        "progress": { "tag": "TAG_SCRIPT_DATA_NUM_1", "countdown": true }
                    }
                }
            })
            .to_string(),
        );
        let mut loader = crate::rules::data::RuleLoader::from_texts(texts);
        let t = super::DeckAffectTables::load(&mut loader);
        let progress = |id: &str| {
            t.player_effect_of(id)
                .unwrap_or_else(|| panic!("{id} 应在表里"))
                .progress
                .expect("带进度")
        };
        assert_eq!(
            progress("RAW_1e"),
            EffectProgressRule {
                tag: ScriptDataTag::Num1,
                total: None,
                countdown: false,
                danger_le: None,
                danger_rem_le: None,
            }
        );
        assert_eq!(
            progress("TOTAL_1e"),
            EffectProgressRule {
                tag: ScriptDataTag::Num2,
                total: Some(2),
                countdown: false,
                danger_le: None,
                danger_rem_le: None,
            }
        );
        assert_eq!(
            progress("DOWN_1e"),
            EffectProgressRule {
                tag: ScriptDataTag::Num1,
                total: Some(3),
                countdown: true,
                danger_le: None,
                danger_rem_le: None,
            }
        );
        assert!(
            t.player_effect_of("BAD_1e").is_none(),
            "没有总数却写了倒数的条目不进表"
        );
        let issues: Vec<String> = loader.issues().iter().map(ToString::to_string).collect();
        assert_eq!(issues.len(), 1, "{issues:?}");
        assert!(
            issues[0].contains("BAD_1e") && issues[0].contains("countdown"),
            "{issues:?}"
        );
        let back = serde_json::to_value(progress("RAW_1e")).expect("应能序列化");
        assert!(back.get("total").is_none(), "缺省的总数不落盘：{back}");
        assert_eq!(back["tag"], "TAG_SCRIPT_DATA_NUM_1");
        let back = serde_json::to_value(progress("TOTAL_1e")).expect("应能序列化");
        assert_eq!(back["total"], 2);
    }
}
