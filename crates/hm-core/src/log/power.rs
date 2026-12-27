//! Power.log 解析器：把炉石输出的 `GameState.DebugPrintPower()` 日志流还原成
//! 实体（entity）/ 标签（tag）状态机，并对外发出语义化事件
//! （[`crate::events::PowerEvent`]）。参考 HearthSim 社区（HDT / Firestone）
//! 对该日志格式的公开研究。
//!
//! 事件出口不走回调、而是追加进调用方的向量，接口与回归边界见 [`super`]。

use std::collections::HashSet;
use std::num::{NonZeroI64, NonZeroU64};
use std::sync::{Arc, LazyLock};

use indexmap::{IndexMap, IndexSet};
use regex::Regex;

use crate::events::{DiscoverChoice, PowerEvent, ZoneBlockCtx};

/* ------------------------------------------------------------ 小工具 */

/// 读取有界十进制前缀：跳过前导空白与可选正负号，先把无符号数字部分解析为 `i64`，
/// 再应用符号。无数字或正数部分溢出时返回 `None`，因此不接受完整的 `i64::MIN` 文本。
#[must_use]
pub fn js_parse_int(s: &str) -> Option<i64> {
    let s = s.trim_start();
    let (neg, rest) = if let Some(r) = s.strip_prefix('-') {
        (true, r)
    } else {
        (false, s.strip_prefix('+').unwrap_or(s))
    };
    let digits: &str = {
        let end = rest
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(rest.len());
        &rest[..end]
    };
    if digits.is_empty() {
        return None;
    }
    digits.parse::<i64>().ok().map(|v| if neg { -v } else { v })
}

/// 严格整数：整个值必须是可选负号加十进制数字（不吃前缀、空白与 `+`），溢出同样失配。
/// 失配返回 `None`，由调用方决定未知的表达，不能当 0。
fn strict_int(s: &str) -> Option<i64> {
    let digits = s.strip_prefix('-').unwrap_or(s);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}

/// 前缀整数解析失败时返回零。
fn int_or_zero(s: &str) -> i64 {
    js_parse_int(s).unwrap_or(0)
}

/// 前缀整数解析失败或结果为零时返回 `None`。
fn int_or_none(s: &str) -> Option<i64> {
    match js_parse_int(s) {
        Some(0) | None => None,
        Some(v) => Some(v),
    }
}

use hm_contract::game_type::is_battlegrounds_type;

mod rewind;

mod entities;

mod players;

mod choices;
mod hand_discovery;
mod lavagorger;
mod lightbugs;
mod replicating_spore;
mod specimen_jar;
mod trust_fall;

mod tags;
use tags::{constructed_play_tags, is_terminal_zone, TagSource};

mod blocks;
mod blocks_effects;
mod blocks_subspell;
mod blocks_zone;
mod cthun_abilities;
mod highfather;
mod kazakus_trials;
mod repackage;

mod game_over;

/// 英雄判定：CARDTYPE 已知时只信标签（避免 id 启发误伤随从）；
/// 无标签时按 id 启发（战棋英雄常为 `TB_BaconShop_HERO_*` / `BGDUO_HERO_*`，不带 `HERO_` 前缀）。
/// 英雄伙伴 Buddy（`TB_BaconShop_HERO_<n>_Buddy`）是随从，显式排除。
#[must_use]
pub fn entity_is_hero(card_id: &str, tags: &IndexMap<String, String>) -> bool {
    static RE_BUDDY: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)_Buddy(?:_G)?$").expect("RE_BUDDY"));
    static RE_HERO_SUFFIX: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"_HERO[0-9]*$").expect("RE_HERO_SUFFIX"));
    // 空串的 CARDTYPE 当作没有，继续走 id 启发。
    if let Some(ct) = tags.get("CARDTYPE").filter(|s| !s.is_empty()) {
        return ct == "HERO";
    }
    if card_id.is_empty() {
        return false;
    }
    if RE_BUDDY.is_match(card_id) {
        return false;
    }
    if card_id.starts_with("HERO_")
        || card_id.starts_with("TB_BaconShop_HERO")
        || card_id.starts_with("BGDUO_HERO")
    {
        return true;
    }
    if card_id.starts_with("BG_Hero") {
        return true;
    }
    card_id.contains("_HERO_") || RE_HERO_SUFFIX.is_match(card_id)
}

/* ------------------------------------------------------------ 常量 */

const UNKNOWN_PLAYER: &str = "UNKNOWN HUMAN PLAYER";

/// 单局内无法识别的行达到该数即视为摄入故障，经 [`PowerLogParser::parse_error_report`] 透出到状态页。
pub const PARSE_ERROR_ALERT_THRESHOLD: u32 = 10;

/// 「本局不记战绩」诊断待取条数上限（宿主每批取走；没人取时只留最近几局，防无界增长）。
const UNRECORDED_NOTES_MAX: usize = 8;

/// `handle_power` 里按前缀分流的结构行：前缀命中而内层正则失配 = 行格式变了。
const STRUCTURAL_POWER_PREFIXES: [&str; 11] = [
    "tag=",
    "GameEntity",
    "Player ",
    "FULL_ENTITY - Creating",
    "FULL_ENTITY - Updating",
    "SHOW_ENTITY",
    "CHANGE_ENTITY",
    "TRANSFORMING_ENTITY",
    "HIDE_ENTITY",
    "TAG_CHANGE",
    "BLOCK_START",
];
/// 局内实体表软上限：超过后在顶层 `BLOCK_END` 回收已进终态区的实体。
const ENTITY_SOFT_CAP: usize = 3000;
/// 终态实体至少跨过这么多个回合才回收（亡语 / CREATOR 引用多在死亡当回合内完成）。
const ENTITY_RECYCLE_TURN_GRACE: i64 = 2;
/// 回收前固化的创建者 cardId。**不是炉石真实标签**：实体表回收时写进快照，
/// 之后 CREATOR 指向的实体已不在表里也能答出「由 X 生成」。
const CREATOR_CARDID_TAG: &str = "HM_CREATOR_CARDID";
/// 块栈深度上限：正常日志嵌套不过十几层，超限只可能是损坏日志漏了 `BLOCK_END`。
const MAX_PLAY_STACK: usize = 64;
/// 特效（`SUB_SPELL`）栈深度上限：真实日志里特效不嵌套，超限只可能是损坏日志漏了 `SUB_SPELL_END`。
const MAX_SUB_SPELL_STACK: usize = 16;
/// 发 [`PowerEvent::PowerBlockEnd`] 的卡号。POWER 块每局几百个，
/// 只发消费侧登记过的，免得撑大金标：`BE_036` 纯净圣母（关时 `Target=` 与手牌站位算减费）、
/// `MEND_304` 塔雅·陆行，以及上古之神的低语（本局持续减费）。
const POWER_BLOCK_END_CARD_IDS: [&str; 5] = [
    "BE_036",
    "MEND_304",
    crate::card_id::WHISPERS_OF_THE_OLD_GODS,
    "BE_728",
    "JAIL_732",
];
/// 发 [`PowerEvent::SubSpellEnd`] 的特效 prefab（`SpellPrefabGUID=` 冒号前的名字）及解析器
/// 依赖的所有客户端特效 prefab 常量。特效每局几千条，只转发消费侧登记过的白名单；补丁日须核对
/// 此处清单（见 `docs/rust/03-补丁日与规则维护.md`）。
pub(crate) const AYA_COIN_TRANSFORM_PREFAB: &str =
    "JAILFX_AyaLotusKingpin_CardInHand_Transform_Super";
pub(crate) const ARCANOMICON_SPAWN: &str = "MEND_505_Arcanomicon_SpawnToHand_Super";
pub(crate) const CHEESE_UPGRADE: &str = "VACFX_Gorgonzormu_Hand_Buff_Super";
pub(crate) const HOGDRIVER_CHARGE_FX: &str = "CFMFX_HogChopper_FX";
pub(crate) const TWILIGHT_MEDIUM_DECK_FX: &str = "ReuseFX_Shadow_DeckAE_DeckBuff_Super";
pub(crate) const SCION_RUNE_PREFABS: [&str; 3] = [
    "ReuseFX_Blood_DeathKnight_BuffImpact_Super",
    "ReuseFX_Frost_BuffImpact_Small_Super",
    "ReuseFX_Necrotic_DeathKnight_BuffImpact_Small_Super",
];
pub(super) const SHATTER_HIDE_PAIR: &str = "CATAFX_Shatter_Conceal_Impact_Super";
pub(super) const SHATTER_SPLIT: &str = "CATAFX_Shattered_Separated_OverrideSpawn_Super";
pub(super) const SHATTER_RECOMBINE: &str = "CATAFX_Shattered_Combined_OverrideSpawn_Super";
pub(super) const ALAKIR_SPAWN_TO_HAND: &str = "CATAFX_Al'Akir_SpawntoHand";
pub(super) const GODFREY_RETURN: &str = "JAILFX_Godfrey_CardsInHand_OverrideSpawn";
pub(super) const IRIDA_SEND: &str = "JAIL_719_IridaSinseeker_FAB_DeckAE_Super";
pub(super) const IRIDA_RETURN: &str = "JAIL_719_IridaSinseeker_FAB_SpawnToHand_Impact_Super";
pub(super) const MECH_SPAWN_TO_HAND: &str = "ReuseFX_Mech_SpawnToHand_Gears_Super";
pub(super) const MERITHRA_SPAWN_TO_HAND: &str = "CATAFX_MerithraoftheDream_SpawntoHand";
pub(super) const FINS_BEYOND_TIME_SPAWN: &str = "TIMEFX_FinsBeyondTime_OverrideSpawn_Super";
pub(super) const GIFT_OF_YSHAARJ_SPAWN_PLAY: &str = "BEFX_GiftofYShaarj_OverrideSpawn_Super";
pub(super) const GIFT_OF_YSHAARJ_SPAWN_HAND: &str = "BEFX_GiftofYShaarj_SpawntoHand";
pub(super) const EXCAVATE_SPAWN_COMMON: &str = "WWFX_Excavate_SpawnToHand_Common_Super";
pub(super) const RELIC_IMPROVEMENT_PREFAB: &str = "REVFX_Relics_RestOfGameAE_Super";
pub(super) const CONCOCTION_MIX_PREFAB: &str = "BARFX_RankedSpell_Upgrade_Impact_Sneaky_Rogue";
pub(super) const ARMOR_GAIN_PREFAB: &str = "ReuseFX_Physical_BuffImpact_Armor_Super_Midair";
pub(super) const LIGHTBUG_SWARM_SPAWN_PREFAB: &str =
    "ReuseFX_Generic_OverrideSpawn_FlyIn_Super_Random_Quick";
pub(super) const LIGHTBUG_BOTTLE_TO_HAND_PREFAB: &str = "ReuseFX_Holy_SpawnToHand_Hero_Super";
const SUB_SPELL_PREFABS: [&str; 11] = [
    SCION_RUNE_PREFABS[0],
    SCION_RUNE_PREFABS[1],
    SCION_RUNE_PREFABS[2],
    "ReuseFX_Generic_DeckAE_DeckBurn_SourceSide_Super",
    "CATAFX_TamePet_Reveal_Super",
    "CATAFX_TamePet_Reveal_Fadeout_Super",
    AYA_COIN_TRANSFORM_PREFAB,
    ARCANOMICON_SPAWN,
    CHEESE_UPGRADE,
    HOGDRIVER_CHARGE_FX,
    TWILIGHT_MEDIUM_DECK_FX,
];
/// 只能由玩家自己排队 / 开局进入 GAMEPLAY 的场景（`SceneMgr.Mode`）：从这些界面进入对局不可能是
/// 在观战（据此清掉陈旧的观战标志，见 [`PowerLogParser::on_scene_change`]）。
const SELF_QUEUE_SCENES: [&str; 6] = [
    "TOURNAMENT",
    "DRAFT",
    "BACON",
    "ADVENTURE",
    "TAVERN_BRAWL",
    "FRIENDLY",
];

/// `CLASS` 的两种写法（客户端认识的标签打名字，不认识的打数值）。
const CLASS_ALIASES: [&str; 2] = ["CLASS", "199"];
/// `SECRET_LOCKED` 的两种写法（HearthDb 2676）。
const SECRET_LOCKED_ALIASES: [&str; 2] = ["SECRET_LOCKED", "2676"];
/// 任务类标签：`QUEST`（462）/ `SIDE_QUEST`（1192，旧名 `SIDEQUEST`）/ `QUESTLINE`（1725）。
const QUEST_TAG_ALIASES: [&str; 7] = [
    "QUEST",
    "462",
    "SIDE_QUEST",
    "SIDEQUEST",
    "1192",
    "QUESTLINE",
    "1725",
];

/// 挂在实体上、按该实体 CONTROLLER 记到玩家名下的计数（HDT 同口径：只认正值）。定义块里的值等
/// 收尾再发，那时 CONTROLLER 才就位。
const CONTROLLER_COUNTER_TAGS: [&str; 3] = [
    "LEYLINE_EFFECT_INCREASE",
    "LEYLINE_EXTRA_TRIGGER",
    "EXTRA_ANIMAL_COMPANION",
];

/// 拼装随从诊断每局最多记几个实体。
const ASSEMBLE_NOTES_MAX: usize = 20;

/// 拼装随从两半的 dbf 标签：换身份时一并作废，定义收尾后按新身份补发。
const CRAFTABLE_HALF_TAGS: [&str; 2] = ["CRAFTABLE_FIRST_HALF_DBID", "CRAFTABLE_SECOND_HALF_DBID"];

/// 实体定义块内必须等 CARDTYPE/ZONE/CONTROLLER 全部落定后再判定的战斗标签。
/// `FULL_ENTITY` 按 GameTag 数值序输出时，这些标签常早于身份 / 区域标签。
static DEFERRED_COMBAT_TAGS: LazyLock<HashSet<&'static str>> = LazyLock::new(|| {
    [
        "HEALTH",
        "ARMOR",
        "DAMAGE",
        "ATK",
        "TAUNT",
        "DIVINE_SHIELD",
        "POISONOUS",
        "VENOMOUS",
        "WINDFURY",
        "MEGA_WINDFURY",
        "CLEAVE",
        "REBORN",
        "DEATHRATTLE",
        "STEALTH",
        "FROZEN",
        "DORMANT",
        "LIFESTEAL",
        "SILENCED",
        "IMMUNE",
        "CANT_ATTACK",
        "RUSH",
        "CHARGE",
        "ELUSIVE",
        "IMMUNE_WHILE_ATTACKING",
    ]
    .into_iter()
    .collect()
});

/// 只在构筑转发的战斗关键词：战棋事件流不含它们（战棋包不消费）。
const CONSTRUCTED_KEYWORD_TAGS: [&str; 4] = ["RUSH", "CHARGE", "ELUSIVE", "IMMUNE_WHILE_ATTACKING"];

/// Numeric tags a full definition leaves out when they are 0 and whose consumers
/// tell "absent" (unknown) from 0. The entities each one covers:
/// [`PowerLogParser::zero_fill_applies`].
const ZERO_FILL_TAGS: [&str; 10] = [
    "ATK",
    "COST",
    "ARMOR",
    "QUEST_PROGRESS",
    "RESOURCES",
    "TEMP_RESOURCES",
    "RESOURCES_USED",
    "OVERLOAD_LOCKED",
    "CURRENT_SPELLPOWER_BASE",
    "SPELLPOWER_DOUBLE",
];

/// Bit `i` of a [`ZERO_FILL_TAGS`] bit set is entry `i`; widen the type before the list
/// outgrows it.
type ZeroFillBits = u16;
const _: () = assert!(ZERO_FILL_TAGS.len() <= ZeroFillBits::BITS as usize);

/* ------------------------------------------------------------ 正则 */

macro_rules! re {
    ($name:ident, $pat:expr) => {
        static $name: LazyLock<Regex> =
            LazyLock::new(|| Regex::new($pat).expect(concat!("regex ", stringify!($name))));
    };
}

// 金标口径下 `\d` / `\w` 是 ASCII 类，Rust `regex` 默认按 Unicode 解释，故一律写成显式类；
// `\b` 用 `(?-u:\b)` 钉回 ASCII 语义。
/// `DebugPrintPower` 行的结构正则：只作 [`power_payload`] 的等价性对拍口径（测试）。
#[cfg(test)]
static RE_POWER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^GameState\.DebugPrintPower\(\)\s+-\s?(.*)$").expect("regex RE_POWER")
});

/// `GameState.DebugPrintPower() - <payload>` 的 payload（`strip_prefix` 手写，
/// 逐位等价于 `^GameState\.DebugPrintPower\(\)\s+-\s?(.*)$`）：前缀后至少一个空白（整段吃掉）、
/// 一个 `-`、至多再吃一个空白，其余原样是 payload。`rest` 已由 `split_log_line` 保证不含 `\n`，
/// 正则里 `.` 的排除集与此无关。失配（前缀后没有空白 / 没有 `-`）返回 `None`。
fn power_payload(rest: &str) -> Option<&str> {
    let after = rest.strip_prefix("GameState.DebugPrintPower()")?;
    let trimmed = after.trim_start_matches(char::is_whitespace);
    if trimmed.len() == after.len() {
        return None;
    }
    let body = trimmed.strip_prefix('-')?;
    let mut chars = body.chars();
    Some(match chars.next() {
        Some(c) if c.is_whitespace() => chars.as_str(),
        _ => body,
    })
}

/// 实体引用开头的 `Entity=`：只作 [`strip_entity_prefix`] 的等价性对拍口径（测试）。
#[cfg(test)]
static RE_ENTITY_PREFIX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^Entity=").expect("regex RE_ENTITY_PREFIX"));

/// 去掉实体引用开头的一个 `Entity=`（逐位等价于把 `^Entity=` 替换成空串）。
fn strip_entity_prefix(reference: &str) -> &str {
    reference.strip_prefix("Entity=").unwrap_or(reference)
}
re!(RE_GAME_INFO, r"^GameState\.DebugPrintGame\(\)\s+-\s+(.*)$");
re!(
    RE_CHOICES_HEAD,
    r"^GameState\.DebugPrintEntityChoices\(\)\s+-\s+id=([0-9]+)\s+Player=(\[[^\]]*\]|.+?)\s+(?:[A-Za-z][A-Za-z0-9_]*=\S*\s+)*ChoiceType=([0-9A-Za-z_]+)"
);
re!(
    RE_CHOICES_SOURCE,
    r"^GameState\.DebugPrintEntityChoices\(\)\s+-\s+Source=(.+)$"
);
re!(
    RE_CHOICES_ENTITY,
    r"^GameState\.DebugPrintEntityChoices\(\)\s+-\s+Entities\[([0-9]+)\]=(.+)$"
);
re!(
    RE_CHOSEN_HEAD,
    r"^GameState\.DebugPrintEntitiesChosen\(\)\s+-\s+id=([0-9]+)"
);
re!(
    RE_CHOSEN_ENTITY,
    r"^GameState\.DebugPrintEntitiesChosen\(\)\s+-\s+Entities\[[0-9]+\]=(.+)$"
);
re!(RE_GAME_ENTITY, r"^GameEntity EntityID=([0-9]+)");
re!(RE_STEP_TAG, r"^tag=STEP value=(\S+)");
re!(
    RE_META_DATA,
    r"^META_DATA - Meta=([0-9A-Za-z_]+) Data=(\S+) Info(?:Count)?=([0-9]+)"
);
re!(RE_META_INFO, r"^Info\[([0-9]+)\] = (.+)$");
re!(
    RE_SUB_SPELL_START,
    r"^SUB_SPELL_START - SpellPrefabGUID=(\S+) Source=(\S+) TargetCount=(\S+)"
);
re!(RE_SUB_SPELL_TARGET, r"^Targets\[([0-9]+)\] = (.+)$");
re!(
    RE_PLAYER_ENTITY,
    r"^Player EntityID=([0-9]+) PlayerID=([0-9]+)"
);
re!(RE_TAG, r"^tag=(\S+) value=(.+?)\s*$");
re!(
    RE_FULL_CREATE,
    r"^FULL_ENTITY - Creating ID=([0-9]+) CardID=(\S*)\s*$"
);
re!(
    RE_FULL_UPDATE,
    r"^FULL_ENTITY - Updating (.+?) CardID=(\S*)\s*$"
);
re!(RE_SHOW, r"^SHOW_ENTITY - Updating (.+?) CardID=(\S*)\s*$");
re!(
    RE_CHANGE,
    r"^CHANGE_ENTITY - Updating Entity=(.+?) CardID=(\S*)\s*$"
);
re!(
    RE_TRANSFORM,
    r"^TRANSFORMING_ENTITY - (?:Updating (?:Entity=)?)?(?:Entity=|Id=)?(.+?) CardID=(\S*)\s*$"
);
re!(
    RE_HIDE,
    r"^HIDE_ENTITY - Entity=(.+?) tag=(\S+) value=(\S+)"
);
re!(
    RE_TAG_CHANGE,
    r"^TAG_CHANGE Entity=(.+?) tag=(\S+) value=(\S+)"
);
re!(
    RE_BLOCK_START,
    r"^BLOCK_START BlockType=([0-9A-Za-z_]+) Entity=(.+?)(?: EffectCardId=| EffectIndex=|$)"
);
re!(RE_REF_BRACKET_ID, r"(?-u:\b)id=([0-9]+)");
re!(RE_REF_BRACKET_CARD, r"(?-u:\b)cardId=(\S*?)(?:\s|\])");
re!(RE_REF_BRACKET_PLAYER, r"(?-u:\b)player=([0-9]+)");
re!(RE_REF_BRACKET_ZONE, r"(?-u:\b)zone=([0-9A-Za-z_]+)");
re!(RE_ALL_DIGITS, r"^[0-9]+$");
re!(RE_BLOCK_TARGET, r"(?-u:\b)Target=(.+?)(?: SubOption=|$)");
re!(RE_PLAYER_REF_PLAYER, r"(?i)(?-u:\b)player=([0-9]+)");
re!(RE_GI_BUILD, r"^BuildNumber=([0-9]+)");
re!(RE_GI_GAMETYPE, r"^GameType=(\S+)");
re!(RE_GI_FORMAT, r"^FormatType=(\S+)");
re!(RE_GI_SCENARIO, r"^ScenarioID=([0-9]+)");
re!(RE_GI_PLAYERNAME, r"^PlayerID=([0-9]+), PlayerName=(.+)$");

/// 快照头部 `GameEntity` 块里的 `STEP` 值；没有则空串。
fn step_of_snapshot_head(lines: &[String]) -> String {
    let mut in_game_entity = false;
    for line in lines {
        if line.starts_with("GameEntity") {
            in_game_entity = true;
            continue;
        }
        if !in_game_entity {
            continue;
        }
        if let Some(caps) = RE_STEP_TAG.captures(line) {
            return caps[1].to_owned();
        }
    }
    String::new()
}

/// STEP 是否表示「这局已经在打了」。重连快照重发 `CREATE_GAME` 时 `GameEntity` 带的是
/// 当前步骤（`MAIN_*` / `FINAL_*`）；真正的新对局这里是 `INVALID` / `BEGIN_FIRST` / 缺省。
fn is_in_game_step(step: &str) -> bool {
    step.starts_with("MAIN_") || step.starts_with("FINAL_")
}

/* ------------------------------------------------------------ 内部结构 */

#[derive(Debug, Clone)]
struct SuspiciousDiscovery {
    source_card: &'static str,
    play_seq: NonZeroI64,
    original_hand: Option<NonZeroI64>,
}

#[derive(Debug, Clone, Default)]
struct HsEntity {
    /// 仅猜牌标记需要将父级打出动作保留到下一回合。
    suspicious_discovery: Option<Box<SuspiciousDiscovery>>,
    trust_fall: Option<Box<TrustFallMember>>,
    moonlit_copy: Option<Box<MoonlitCopy>>,
    card_id: String,
    /// Ignore incidental bracket references after a concealed hand or deck transformation.
    concealed_face: bool,
    /// `HIDE_ENTITY` 将实体藏入牌库（防后续对手暗抽提前泄露先前已见身份，对齐 Firestone `Obfuscator`）。
    hidden_in_deck: bool,
    /// 本实体曾通过公开 `PowerEvent::RepackagedBox` 确认为「重新打包」礼盒；进牌库隐匿清除 `card_id` 后，
    /// 仍仅用于礼盒复制（`COPIED_FROM_ENTITY_ID`）与开盒回手匹配，绝不向隐藏移区或标签泄露卡面。
    repackaged_box: bool,
    /// 本实体曾离开过 `DECK`（用于 `DECK -> SETASIDE -> GRAVEYARD` 爆牌识别）。
    left_deck: bool,
    omitted_cost: bool,
    pending_assembly: Option<Box<PendingAssembly>>,
    rewind_discarded_card_id: Option<Box<str>>,
    relic_play_entry: Option<NonZeroI64>,
    tags: IndexMap<String, String>,
    origin: crate::events::EntityOriginObservation,
}

#[derive(Debug, Clone, Copy)]
struct MoonlitCopy {
    source: i64,
    source_play: NonZeroI64,
    path: i64,
    original: i64,
    turn: i64,
    played: bool,
}

#[derive(Debug, Clone, Copy)]
struct PendingAssembly {
    target: i64,
    source: i64,
    controller: i64,
}

#[derive(Debug, Clone)]
struct PlayerSlot {
    player_id: i64,
    entity_id: i64,
    name: Option<String>,
    /// 仅当 `name` 来自 `DebugPrintGame`（`PlayerID=..., PlayerName=...`）时为真；留牌阶段 `EntitiesChosen` 中的 BattleTag 不得触发本地玩家启发式判定。
    name_from_game_info: bool,
}

#[derive(Debug, Clone)]
struct DarkGiftResolution {
    // Executed effects, their target entities and the publicly revealed spell faces.
    effects: Vec<(i64, i64, String)>,
    linked_target: Option<i64>,
}

#[derive(Debug, Clone)]
struct HandChoice {
    source_card: String,
    options: Vec<i64>,
    assembly_target: Option<i64>,
    selected: Option<i64>,
    entered_hand: bool,
    discount_enchantment: Option<i64>,
}

#[derive(Debug)]
struct PublishedOption {
    source: Box<str>,
    child: i64,
    face: Box<str>,
}

#[derive(Debug, Clone)]
struct TransmogrifierTarget {
    entity: i64,
    changed: bool,
    displayed: bool,
}

#[derive(Debug, Clone)]
struct TrustFallMember {
    before_play: Option<[i64; 2]>,
    partner: i64,
    source: i64,
    controller: i64,
    resolution: i64,
}

#[derive(Debug, Clone, Default)]
struct TitanSpawn {
    minion: Option<i64>,
    hand: Option<i64>,
    ambiguous: bool,
}

#[derive(Debug, Clone, Default)]
struct IvoryDiscovery {
    hand: Option<i64>,
    pending_amount: Option<i64>,
    // Target hero, healing observed, and damage before healing.
    heal: Option<(i64, i64, i64)>,
    // Target hero and armor before and after the Rook sub-spell.
    armor: Option<(i64, i64, i64)>,
    ambiguous: bool,
}

/// `BLOCK_START` 的块类型枚举（入栈解析一次，避免热路径反复做堆分配与字符串比较，见 AR-06）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum BlockType {
    Play,
    Power,
    Trigger,
    Attack,
    GameReset,
    Deaths,
    Rituals,
    Fatigue,
    MoveMinion,
    Other(Box<str>),
}

impl BlockType {
    pub(super) fn from_str_name(s: &str) -> Self {
        match s {
            "PLAY" => Self::Play,
            "POWER" => Self::Power,
            "TRIGGER" => Self::Trigger,
            "ATTACK" => Self::Attack,
            "GAME_RESET" => Self::GameReset,
            "DEATHS" => Self::Deaths,
            "RITUALS" => Self::Rituals,
            "FATIGUE" => Self::Fatigue,
            "MOVE_MINION" => Self::MoveMinion,
            other => Self::Other(other.into()),
        }
    }
}

/// 信任背摔单次结算在手牌中诞生的实体配对状态机（出现第三个不同实体即作废，见 CORE-02）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum TrustFallHands {
    #[default]
    Empty,
    One(TrustFallHand),
    Two(TrustFallHand, TrustFallHand),
    Invalid,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct TrustFallHand {
    id: i64,
    observed_stats: Option<[i64; 2]>,
}

impl TrustFallHands {
    pub(super) fn record(&mut self, id: i64) {
        if id <= 0 {
            return;
        }
        let pick = TrustFallHand {
            id,
            observed_stats: None,
        };
        *self = match *self {
            Self::Empty => Self::One(pick),
            Self::One(first) if first.id == id => Self::One(first),
            Self::One(first) => Self::Two(first, pick),
            Self::Two(first, second) if first.id == id || second.id == id => {
                Self::Two(first, second)
            }
            Self::Two(_, _) | Self::Invalid => Self::Invalid,
        };
    }

    pub(super) fn note_stats(&mut self, id: i64, stats: [i64; 2]) {
        let hand = match self {
            Self::One(hand) | Self::Two(hand, _) if hand.id == id => hand,
            Self::Two(_, hand) if hand.id == id => hand,
            _ => return,
        };
        hand.observed_stats = Some(stats);
    }

    pub(super) fn pair(self) -> Option<(TrustFallHand, TrustFallHand)> {
        match self {
            Self::Two(first, second) => Some((first, second)),
            Self::Empty | Self::One(_) | Self::Invalid => None,
        }
    }
}

/// 块内挂接的全部共享观测句柄（见 CORE-05）。
///
/// 块异常关闭时 [`PlayObservations::abandon`] 通过全字段解构穷举每个字段，
/// 新增观测句柄字段时编译器会强制报错，避免遗漏作废。
#[derive(Debug, Clone)]
struct PlayObservations {
    play_target: crate::events::PlayTargetObservation,
    attack_resolution: Option<crate::events::SecretAction>,
    mana_exhaustion: Option<crate::events::PlayTargetObservation>,
    counted_play: Option<crate::events::PlayTargetObservation>,
    secret_action: Option<crate::events::SecretAction>,
    location_activation: Option<crate::events::LocationActivation>,
}

impl PlayObservations {
    fn abandon(&self) {
        let Self {
            play_target,
            attack_resolution,
            mana_exhaustion,
            counted_play,
            secret_action,
            location_activation,
        } = self;
        play_target.abandon();
        if let Some(attack) = attack_resolution {
            attack.finish(crate::events::SecretActionState::Abandoned);
        }
        if let Some(observation) = mana_exhaustion {
            observation.abandon();
        }
        if let Some(observation) = counted_play {
            observation.abandon();
        }
        if let Some(action) = secret_action {
            action.finish(crate::events::SecretActionState::Abandoned);
        }
        // LocationActivation 初始即为未确认，只有正常块尾见到冷却才 confirm，作废时保持未确认即可。
        let _ = location_activation;
    }
}

/// `PlayFrame` 上按需延迟分配的逐卡临时状态（见 AR-02）：绝大多数普通块不触及任何字段时保持 `None`。
#[derive(Debug, Clone, Default)]
struct CardFrameState {
    /// 当前来源 `POWER` 内已结算的克苏恩技能（跨玩家标签与技能衍生物证据去重）。
    cthun_abilities: Vec<&'static str>,
    /// 外层 `PLAY` 内可包含多个已完成的来源 `POWER` 块。
    completed_cthun_abilities: Vec<&'static str>,
    /// 本次兵主激活期间置位的符文掩码。
    primus_runes_used: u8,
    /// 本次触发中按脚本标签顺序显式刷新的手牌槽位。
    uluu_choice_tags: u8,
    whispers_cost_reads: Vec<i64>,
    /// 等待外层 `PLAY` 无反制闭合后再发布的古神低语 `PowerBlockEnd`。
    deferred_whispers_end: Option<(Option<i64>, Vec<i64>)>,
    /// 本次 `POWER` 期间见到的 `GBL_003e` 减费附魔（不依赖 `ATTACHED` 与入 `HAND` 的先后顺序）。
    gbl_discount_candidates: Vec<i64>,
    /// Local entities first created in hand, in play or set aside during this opposing POWER.
    received_entities: Vec<i64>,
    hand_entries_during_play: Vec<i64>,
    suspicious_births: Vec<i64>,
    titan_spawn: Option<Box<TitanSpawn>>,
    trust_fall_hands: Option<TrustFallHands>,
    lavagorger_dredge: Option<Box<lavagorger::LavagorgerDredge>>,
    lightbug_swarm: Option<Box<lightbugs::LightbugSwarm>>,
    replicating_spore: Option<Box<replicating_spore::SporeResolution>>,
    specimen_jars: Option<Box<specimen_jar::SpecimenJarBatch>>,
    ivory_discovery: Option<Box<IvoryDiscovery>>,
    highfather_heal: Option<Box<highfather::HighfatherHeal>>,
    sabretooth_damage: Option<SabretoothDamage>,
    /// 条件发现牌在本次具体打出期间公开揭示的 `POWERED_UP` 状态。
    discover_discount_active: bool,
    visions_discover_started: bool,
    /// Hand entity and source at the start of the trigger. A shift can remove its
    /// enchantment before CHANGE_ENTITY records the new private face.
    hand_shift: Option<(i64, &'static str)>,
    transmogrifier_target: Option<TransmogrifierTarget>,
    nellie_crew: bool,
    icebelt: Option<Box<IcebeltBattlecry>>,
    /// Latest hand entity explicitly linked to this Scion resolution.
    scion_pick: Option<i64>,
    dark_gift: Option<Box<DarkGiftResolution>>,
    hand_choices: Vec<HandChoice>,
    /// The POWER block is Ascent of Yogg-Saron, the third option of BE_009.
    yogg_ascent: bool,
    /// Shards put aside by this block's recombination animation.
    shatter_pair: Option<[i64; 2]>,
    /// Irida's deck animation has finished in this POWER block.
    irida_void: bool,
    godfrey_queue_dirty: bool,
    slimed: Vec<(i64, i64, String)>,
    informant_offers: Vec<crate::events::DiscoverChoice>,
    discover_products: Option<Box<DiscoverProducts>>,
    hand_discovery: Option<Box<HandDiscovery>>,
    concoction_mix: Option<Box<ConcoctionMix>>,
    symphony: Option<Box<SymphonyResolution>>,
    orion_replaced_secret: Option<String>,
    deck_cast_entities: Vec<i64>,
    /// Explicit replacement faces already published by this deck-transforming POWER.
    deck_transform_reveals: Option<Vec<i64>>,
    /// 拉法姆战吼开始时施法方已有的牌库与手牌实体槽位。
    rafaam_replacements: Option<Vec<(i64, bool)>>,
    /// 黄金狗头人本次战吼内实际被替换的手牌实体集合。
    golden_kobold_replacements: Vec<i64>,
    produced_hand_entries: Vec<i64>,
    drawn_spell_shuffle: Option<DrawnSpellShuffle>,
    drawn_spell: Option<String>,
    /// Physical cards created directly in the deck by this start-of-game trigger.
    opening_deck_entries: Option<Vec<i64>>,
    opening_trigger: bool,
    repackage_entities: Vec<i64>,
    repackage_removed: Vec<(i64, String)>,
    deferred_relic_casts: Vec<(NonZeroI64, bool)>,
    cheese_play_cost: Option<i64>,
    perjury_target_pending: bool,
    perjury_targets: Vec<i64>,
    amalgam_targets: Vec<String>,
    zephrys_tours: Vec<&'static str>,
    tourist_entities: Vec<i64>,
}

static EMPTY_CARD_FRAME: CardFrameState = CardFrameState {
    cthun_abilities: Vec::new(),
    completed_cthun_abilities: Vec::new(),
    primus_runes_used: 0,
    uluu_choice_tags: 0,
    whispers_cost_reads: Vec::new(),
    deferred_whispers_end: None,
    gbl_discount_candidates: Vec::new(),
    received_entities: Vec::new(),
    hand_entries_during_play: Vec::new(),
    suspicious_births: Vec::new(),
    titan_spawn: None,
    trust_fall_hands: None,
    lavagorger_dredge: None,
    lightbug_swarm: None,
    replicating_spore: None,
    specimen_jars: None,
    ivory_discovery: None,
    highfather_heal: None,
    sabretooth_damage: None,
    discover_discount_active: false,
    visions_discover_started: false,
    hand_shift: None,
    transmogrifier_target: None,
    nellie_crew: false,
    icebelt: None,
    scion_pick: None,
    dark_gift: None,
    hand_choices: Vec::new(),
    yogg_ascent: false,
    shatter_pair: None,
    irida_void: false,
    godfrey_queue_dirty: false,
    slimed: Vec::new(),
    informant_offers: Vec::new(),
    discover_products: None,
    hand_discovery: None,
    concoction_mix: None,
    symphony: None,
    orion_replaced_secret: None,
    deck_cast_entities: Vec::new(),
    deck_transform_reveals: None,
    rafaam_replacements: None,
    golden_kobold_replacements: Vec::new(),
    produced_hand_entries: Vec::new(),
    drawn_spell_shuffle: None,
    drawn_spell: None,
    opening_deck_entries: None,
    opening_trigger: false,
    repackage_entities: Vec::new(),
    repackage_removed: Vec::new(),
    deferred_relic_casts: Vec::new(),
    cheese_play_cost: None,
    perjury_target_pending: false,
    perjury_targets: Vec::new(),
    amalgam_targets: Vec::new(),
    zephrys_tours: Vec::new(),
    tourist_entities: Vec::new(),
};

#[derive(Debug, Clone)]
struct SabretoothDamage {
    defender: i64,
    amount: i64,
    attacker_recorded: bool,
    damaged_by_attacker: bool,
    lethal_card: Option<Box<str>>,
}

#[derive(Debug)]
struct CompletedAttackCopy {
    source: i64,
    controller: i64,
    turn: i64,
    defeated: Option<(i64, Box<str>)>,
}

enum AttackCopyFace<'a> {
    Attacker,
    Defender { entity: i64, card: &'a str },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum RelicProgress {
    #[default]
    Unobserved,
    Improved,
    ReportedTotal,
}

#[derive(Debug, Clone)]
struct PlayFrame {
    block_type: BlockType,
    entity_id: i64,
    /// ATTACK 的伤害目标、PLAY 已观察到的目标实体，或 POWER 块 `BLOCK_START` 的 `Target=` 实体
    /// （只读引用里的 id，`Target=0` / 缺省为 `None`；[`PowerLogParser::emit_power_block_end`]）。
    target_entity_id: Option<i64>,
    obs: PlayObservations,
    play_target_conflicted: bool,
    location_in_play: bool,
    location_cooldown: bool,
    /// 块序号（[`PowerLogParser::block_seq`] 单调递增）：同一次效果 = 同一个块。
    seq: i64,
    /// 块开始时发起者的控制者（玩家实体取其 PlayerID；GameEntity / 未知为 0）。
    actor_controller: i64,
    /// PLAY 的实际付款；对手付费后才 SHOW_ENTITY，需到块尾按已公开类型结算。
    payment: Option<(i64, i64, i64)>,
    opening_mana: Option<i64>,
    /// 本次 `PLAY` / `POWER` 从 0 起算的 `SubOption`（用于抉择与古神/泰坦子技能解析）。
    sub_option: Option<u8>,
    /// 本次 `PLAY` 从 0 起算的 `SubOption`；块开始时施放者身份可能仍处于隐藏态。
    choose_one_index: Option<u8>,
    choose_one_face: Option<Box<str>>,
    root_hand_play: bool,
    imp_formant_draw: bool,
    casts_when_drawn: bool,
    resolving_relic: bool,
    relic_progress: RelicProgress,
    hero_power_effect: bool,
    hero_power_effect_finished: bool,
    counted_play_countered: bool,
    /// None before the first Zone; Some(None) freezes an observed Zone without payment.
    first_zone_payment: Option<Option<i64>>,
    payment_cancelled: bool,
    payment_published: bool,
    payment_order: Option<u64>,
    one_mana_payment_order: Option<u64>,
    /// 明确的奥秘触发；空身份等同块 SHOW_ENTITY，发出后清空。
    secret_trigger: Option<String>,
    secret_identity_changed: bool,
    /// 延迟分配的逐卡临时状态。
    card: Option<Box<CardFrameState>>,
}

#[derive(Debug, Clone, Default)]
struct IcebeltBattlecry {
    draws: Vec<i64>,
    water_after_draw: [Vec<i64>; 2],
    incomplete: bool,
}

#[derive(Debug, Clone)]
struct SymphonyResolution {
    play_seq: NonZeroI64,
    movement: i64,
    deck_entities: Vec<i64>,
}

#[derive(Debug, Clone)]
struct DiscoverProducts {
    source: i64,
    play_seq: NonZeroI64,
    options: [i64; 3],
    selected: i64,
    hand: Vec<i64>,
    deck: Vec<i64>,
    board: Vec<i64>,
}

#[derive(Debug, Clone, Default)]
struct HandDiscovery {
    arrivals: Vec<crate::events::HandDiscoveryCard>,
    deck_arrivals: Vec<i64>,
    mixes: Vec<([i64; 2], i64)>,
    moonlit_paths: Vec<i64>,
}

#[derive(Debug, Clone, Default)]
struct ConcoctionMix {
    ingredients: Vec<i64>,
    products: Vec<i64>,
}

#[derive(Debug, Clone, Default)]
struct DrawnSpellShuffle {
    selected: Option<i64>,
    copies: Vec<i64>,
    ambiguous: bool,
}

#[derive(Debug, Clone)]
struct PendingNoxiousBribeCopy {
    source: i64,
    controller: i64,
    gift: i64,
    card_id: String,
}

impl PlayFrame {
    fn abandon(&self) {
        self.obs.abandon();
    }

    fn card(&self) -> &CardFrameState {
        self.card.as_deref().unwrap_or(&EMPTY_CARD_FRAME)
    }

    fn card_opt_mut(&mut self) -> Option<&mut CardFrameState> {
        self.card.as_deref_mut()
    }

    fn card_mut(&mut self) -> &mut CardFrameState {
        self.card.get_or_insert_with(Box::default)
    }
}

/// 一段进行中的特效（`SUB_SPELL_START` … `SUB_SPELL_END`）。
#[derive(Debug, Clone)]
struct SubSpellFrame {
    /// `SpellPrefabGUID=` 冒号前的名字。
    prefab: String,
    /// `Source=` 的实体；`Source=0` 时是所在块的发起实体，不在块内则为 0。
    source_entity_id: i64,
    /// Expected target count from the header, before individual Targets lines arrive.
    expected_targets: Option<usize>,
    /// 开始时的块栈深度：所在块先于 `SUB_SPELL_END` 结束（损坏日志）时随块丢弃。
    depth: usize,
    jar_first_arrival: Option<usize>,
    scion_pick: Option<i64>,
    excavate_tier: Option<i64>,
    /// The concealed pair consumed by this specific recombination animation.
    shatter_pair: Option<[i64; 2]>,
    /// `Targets[i] = …` 行的实体 id，按行序。
    targets: Vec<i64>,
    /// Arcanomicon's three ordered HISTORY_TARGET slots. Zero is a blocked slot.
    history_targets: Option<Vec<i64>>,
    /// 本子法术窗口内发生过牌库抽牌或爆牌的牌库归属玩家（供 `TheKingslayers` 仅按对手牌库判断空发）。
    deck_draw_or_burn_owners: Vec<i64>,
}

#[derive(Debug, Clone)]
struct PendingZone {
    from: String,
    to: String,
    from_controller: i64,
}

#[derive(Debug, Clone)]
struct PendingPlayZone {
    entity_id: i64,
    /// 所属 PLAY 块；内层可能没有区移动，不能只按挂起列表的 LIFO 出栈。
    block_seq: i64,
    from: String,
    to: String,
    from_controller: Option<i64>,
    /// SHOW 定义中的费用尚未转发；冻结到打出事件发布前，保留 Some(0)。
    cost: Option<i64>,
    /// 挂起期间块内嵌套了奥秘的 TRIGGER（如法术反制）：这次打出已被奥秘响应
    secret_triggered_in_play: bool,
    /// 同一定义块揭示了身份：Reveal 跟在这次 Zone 之后发出，tracker 先见入场再见身份。
    reveal: bool,
    /// 移区那一刻的创建者字段、块上下文与来源观测，与不推迟时发出的同一次移区一致；块内后来的
    /// CREATOR / 控制者等变化不回写。`play_target` 是共享句柄，块尾封口后读者照样看到结果。
    observed: ZoneObservation,
}

/// `Zone` 里随创建者变的字段与块上下文：同一时刻取，推迟发出时一并冻结。
#[derive(Debug, Clone)]
struct ZoneObservation {
    creator_card_id: Option<String>,
    creator_dbf_id: Option<i64>,
    block_ctx: ZoneBlockCtx,
}

#[derive(Debug, Clone, Copy)]
struct PendingCtrl {
    from: i64,
    to: i64,
}

#[derive(Debug, Clone, Copy)]
struct PendingAlarashiTransform {
    controller: i64,
    source: i64,
    play_seq: NonZeroI64,
}

/// 一个实体定义 / 揭示块的延迟事件。头部一次建立，收尾或重置一次消费，
/// 不让上一个实体的区移动、身份与计数标记留到下一块。
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct ZoneEmitFlags {
    pub(super) identity_changed: bool,
    pub(super) synthesized_snapshot: bool,
    pub(super) revealed_by_block: bool,
}

#[derive(Debug, Default)]
struct PendingEntityDefinition {
    powered_up: Option<bool>,
    id: i64,
    is_create: bool,
    origin_fresh: bool,
    synthesized_snapshot: bool,
    /// 实时更新定义的头部事实；创建快照和开局定义不构成新的牌库观察。
    live_deck_reveal: bool,
    revealed: bool,
    /// 本定义头行显式携带了非空 `CardID=`（即便与实体既有缓存卡面同名，如 `SHOW_ENTITY` 公开抽牌/偷牌）。
    explicit_face: bool,
    identity_changed: bool,
    rewind_hidden_option: bool,
    alarashi_transform: Option<PendingAlarashiTransform>,
    /// 全部标签就位后发出；同块换控并入 from_controller。
    zone: Option<PendingZone>,
    ctrl: Option<PendingCtrl>,
    /// 以最终身份 / 区域发出一次，保留日志标签顺序。
    combat_tags: IndexSet<String>,
    /// [`CONTROLLER_COUNTER_TAGS`] values received in this definition, last value per tag;
    /// do not replay an older entity's cached counter.
    controller_counters: Vec<(String, i64)>,
    /// 本定义收到的构筑实体标签（[`PowerLogParser::note_constructed_entity_tag`]），每个标签留最后一个值。
    entity_tags: Vec<(String, i64)>,
    count_dirty: bool,
    /// Full definition (player / `FULL_ENTITY` / `SHOW_ENTITY` / `CHANGE_ENTITY` with a
    /// card id) while [`PowerLogParser::live_definitions`] holds: the client prints every
    /// nonzero tag there, so absent ⇒ 0 for each [`ZERO_FILL_TAGS`] entry.
    zero_fill: bool,
    /// [`ZERO_FILL_TAGS`] bits this definition did print.
    zero_fill_seen: ZeroFillBits,
}

/// 调度期揭示弱启发锁定本地玩家时的那张牌（真机缺陷 #7 / #8 诊断）：与唯一真名玩家不一致时
/// 写进诊断行，下一轮真机据此确认错锁来源。只含实体 id / cardId / 区 / 阶段，不含玩家名。
#[derive(Debug, Clone)]
struct WeakLocalSrc {
    entity_id: i64,
    card_id: String,
    zone: String,
    phase: &'static str,
}

#[derive(Debug, Clone, Default)]
struct PendingCreateGame {
    log_time: Option<String>,
    lines: Vec<String>,
}

#[derive(Debug, Clone, Default)]
struct PendingDiscover {
    id: i64,
    player_id: Option<i64>,
    choice_type: String,
    source_card_id: Option<String>,
    source_entity_id: Option<i64>,
    cards: Vec<DiscoverChoice>,
    // Hidden options can still be correlated by entity without exposing a face.
    option_entities: Vec<i64>,
    hand_choice_frame: Option<i64>,
    deck_effect_play: Option<NonZeroI64>,
}

#[derive(Debug, Clone, Copy)]
struct PendingSphereChoice {
    weapon: i64,
    controller: i64,
    selected: i64,
    inspected: i64,
    turn: i64,
}

#[derive(Debug, Clone, Default)]
struct GameMetaState {
    build_number: Option<i64>,
    game_type: Option<String>,
    format_type: Option<String>,
    scenario_id: Option<i64>,
}

/// 本局解析异常摘要：无法识别行的计数与最后一条原文。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseErrorReport {
    pub count: u32,
    pub last: String,
}

#[derive(Debug, Clone, Copy)]
struct SpellDamageTurn {
    turn: i64,
    published: bool,
}

/* ------------------------------------------------------------ 解析器 */

/// Power.log 解析器。
#[derive(Debug, Default)]
pub struct PowerLogParser {
    option_parent: Option<i64>,
    /// Actor and indentation of the option/suboption that owns subsequent target rows.
    option_spell: Option<(i64, usize)>,
    published_spell_targets: bool,
    /// 等待补齐目标、法术 ID 或物理创建者的共享玩家附魔。
    pending_follow_markers: IndexSet<i64>,
    /// Only the current options packet can identify the order of this hand entity's choices.
    hand_options: IndexMap<(i64, u8), PublishedOption>,
    /// 按本回合实体号索引的顶层动作回滚检查点表（防多根块交错覆写）。
    action_checkpoints: IndexMap<i64, rewind::ActionCheckpoint>,
    /// Entities are shared with `action_checkpoints`; write only through `entity_mut`.
    entities: IndexMap<i64, Arc<HsEntity>>,
    /// 等待首次向追踪器发布的实测 `COST` 标签记录。
    pending_cost_reads: IndexSet<i64>,
    /// Never classify an evicted/reappearing ID as a newly generated entity.
    origin_entity_high_water: i64,
    /// `playerId -> slot`
    players: IndexMap<i64, PlayerSlot>,
    /// counts 增量缓存（controller -> 张数）：由 `set_tag_tracked` 在每次
    /// ZONE/CONTROLLER/CARDTYPE 写入时 ±1 维护，`emit_counts` 直接组装（O(玩家数)），
    /// 免去区变时对全实体表的 O(N) 扫描。计数归零即删键，
    /// 与全表扫描「无实体则无键」的键集合语义保持恒等。
    hand_count: IndexMap<i64, i64>,
    deck_count: IndexMap<i64, i64>,
    game_entity_id: i64,
    pending_entity: Option<PendingEntityDefinition>,
    /// Pending assembly options whose entity reference supplied new public information on this line.
    assembly_refs_to_publish: Vec<i64>,
    /// Definitions closed before `GameType` with the [`ZERO_FILL_TAGS`] bits they left
    /// out: the zeros wait until battlegrounds is ruled out.
    zero_tag_definitions: Vec<(i64, ZeroFillBits)>,
    /// This game's `CREATE_GAME` was read as a new game (not a reconnect snapshot, not
    /// synthesized from a mid-game log) and no rewind has happened since. Parser
    /// `reset` (log truncation, game end) clears it until the next new game.
    live_definitions: bool,
    /// PLAY 块内打出者 HAND→PLAY：等 `BLOCK_END` 再发，避免 ZONE 行先于 DORMANT
    /// 的独立 `TAG_CHANGE` 把起始休眠当成普通打出。
    /// 栈而非单槽：嵌套 PLAY 块时另一实体的挂起不得把前一条静默冲掉。
    pending_play_zones: Vec<PendingPlayZone>,
    /// A visible Bribe gift may precede its explicitly linked pick's HAND move.
    pending_bribe_copies: IndexMap<i64, PendingNoxiousBribeCopy>,
    /// 下一次 `emit_zone_change` 带上 `secret_triggered_in_play`（只由挂起打出区移动置位，发完即清）
    emit_secret_triggered_in_play: bool,
    /// 下一次 `emit_zone_change` 改用这份冻结的观测（只由挂起打出区移动置位，发完即清）
    emit_observed: Option<ZoneObservation>,
    /// 发起方自己的 PLAY 块里被压住的手牌换控：随后的 ZONE=PLAY 带发起方发出；
    /// 块结束时仍没移区才补发。键是被打出的实体。
    suppressed_play_ctrl: IndexMap<i64, PendingCtrl>,
    /// `heroEntityId -> playerId`
    hero_wanted: IndexMap<i64, i64>,
    /// 当前 `HERO_ENTITY`：`playerId → heroEntityId`。旧英雄仍留在 `hero_wanted` 以免被回收。
    current_hero_by_pid: IndexMap<i64, i64>,
    hero_emitted: IndexMap<i64, PublishedHero>,
    local_player_id: i64,
    mulligan_phase: bool,
    /// 各玩家正处于起手换牌发回窗口（`MULLIGAN_STATE=DEALING..DONE`，区分我方与对手）。
    mulligan_dealing: IndexMap<i64, bool>,
    /// Each player's opening choice has its own ID and may arrive before the other player's.
    mulligan_choice_by_player: IndexMap<i64, i64>,
    /// 匿名留牌包头可在确认包上补齐显式 BattleTag；`0` 表示选项控制者不一致或缺失。
    unnamed_mulligan_owners: IndexMap<i64, i64>,
    setup_phase: bool,
    /// 当前是否已在场上有奥秘时进入回合开始窗口（`MAIN_NEXT`/`MAIN_READY`/`MAIN_START_TRIGGERS`），仅此窗口结束才发 `HM_MAIN_START_STEP=1`。
    in_secret_turn_start_window: bool,
    last_turn: i64,
    current_player_id: i64,
    play_stack: Vec<PlayFrame>,
    /// 复制触发可出现在攻击块及中间表现层触发之后。
    completed_attack_copy: Option<CompletedAttackCopy>,
    /// 当前块栈中 `GAME_RESET` 块的嵌套深度（O(1) 判断，替代热路径 41 处线性扫描，见 AR-06）。
    game_reset_depth: usize,
    /// Payment observation clock; delayed outer Zones must not replace newer payments.
    two_mana_payment_order: u64,
    one_mana_payment_order: u64,
    /// Real payer -> latest published or consumed payment (order, PLAY sequence, pending cancel).
    /// Provisional totals stay on their frame; a pre-Zone 2 -> 3 cannot hide an older payment.
    last_two_mana_payment: IndexMap<i64, (u64, i64, bool)>,
    last_one_mana_payment: IndexMap<i64, (u64, i64, bool)>,
    /// 进行中的特效（[`SubSpellFrame`]），`SUB_SPELL_END` 出栈时按白名单 prefab 发事件。
    sub_spells: Vec<SubSpellFrame>,
    results_by_pid: IndexMap<i64, String>,
    meta: GameMetaState,
    running: bool,
    game_over_emitted: bool,
    /// 观战模式。客户端会话级状态：一次观战可跨多局，故 `reset_game` / `reset` 不清除，
    /// 仅标记行与 [`PowerLogParser::reset_spectating`]（日志会话重建）改变它。
    spectating: bool,
    /// 冷启动追赶的观战守卫：与 `spectating` 分开存，收口撤销守卫时
    /// 不会冲掉回放里真实读到的「正在观战」。门禁判 `spectating || catchup_guard`。
    catchup_guard: bool,
    /// 见过的「进入观战」标记数（`Begin Spectating` / `Start Spectator Game`）：场景切换的观战兜底据此判
    /// 「上次场景切换以来有没有新的观战标记」。
    spectate_marks: u64,
    /// 上一次场景切换（[`PowerLogParser::on_scene_change`]）时的 `spectate_marks`。
    spectate_marks_at_scene: u64,
    /// localPlayer 是否由玩家名解析（false = 未解析或仅靠 turn≤1 揭示的弱启发）。
    local_via_names: bool,
    /// 弱启发已在解析器内锁定本地、`localPlayer` 事件暂未发出（真机缺陷 #7）。
    ///
    /// 2026 客户端行序：起手牌的 `SHOW_ENTITY` 在 `CREATE_GAME` 块内，早于 `DebugPrintGame` 的
    /// 名字行（金标 `real-arena-underground-2026-09-10` 第 362 / 501 行）。弱启发若锁错了一方，
    /// 名字到达时还能改认唯一真名者；事件在此之前不发，tracker 按「本地未解析」缓冲整段开局事件，
    /// 等确认 / 更正后的 `localPlayer` 到达再按序重放，不会先把我方起手记成对手手牌。
    /// 名字行到达且本地由名字解析、开局阶段结束（`STEP`）或终局时发出（[`PowerLogParser::flush_deferred_local`]）。
    local_emit_deferred: bool,
    /// 弱启发锁定来源（见 [`WeakLocalSrc`]）。
    weak_local_src: Option<WeakLocalSrc>,
    /// 双方 BattleTag 同批打印（好友局 / 观战）时按「先被命名」暂定本地玩家；调度期只有本地手牌会被
    /// `SHOW_ENTITY` 揭示，若揭示的是另一方即冲突：记下证据 pid，`gameOver` 按证据方给结果且不记战绩。
    local_conflict_pid: i64,
    /// 本局 `DebugPrintGame` 打印出真名（非 `UNKNOWN HUMAN PLAYER`）的玩家行数。
    ///
    /// 「双名局」交叉校验只认这里：天梯 / 休闲 / 竞技场只打印本地一人的 BattleTag，
    /// 对手的名字是调度期 `TAG_CHANGE` 引用时认领来的（`claim_unnamed_opponent`），不是「先被
    /// 命名者暂定为本地」的那种双名。旧口径按已命名的玩家槽数、认领也算进去：天梯局里
    /// 对手认领之后调度期再揭示一张对手的手牌 / 牌库牌（开局效果等）就判冲突，整局静默不记。
    printed_names: u32,
    /// 本局已读到的 `DebugPrintGame` 玩家行数（含 `UNKNOWN HUMAN PLAYER`）。唯一真名改认弱启发
    /// （真机缺陷 #7 / #8）要等每个玩家槽的名字行都到齐，才知道真名是不是「唯一」。
    name_lines_seen: usize,
    /// 本局由重连快照合成（未见 `CREATE_GAME`），战绩不可信。
    synthesized_start: bool,
    /// 本局经客户端内重连快照接续（`CREATE_GAME` 定夺为 reconnect）。
    resumed_from_snapshot: bool,
    /// 「本局不记战绩」诊断：[`PowerLogParser::emit_game_over`] 判
    /// `localResolved=false` 时记一条原因，宿主经 [`PowerLogParser::take_unrecorded_notes`]
    /// 取走写日志。每局至多一条（`game_over_emitted` 守着），有界（[`UNRECORDED_NOTES_MAX`]）；
    /// 只含原因与模式 / 回合 / 时刻，不含玩家名等个人信息。不随局清零。
    unrecorded_notes: Vec<String>,
    /// 其他一次性诊断（本地玩家更正等）：宿主经 [`PowerLogParser::take_diag_notes`] 取走写日志。
    /// 每局至多几条、有界（[`UNRECORDED_NOTES_MAX`]），不含玩家名。不随局清零。
    diag_notes: Vec<String>,
    /// 本局按名字收到过的 37.0 新标签（规范名）。
    be_named_seen: HashSet<&'static str>,
    /// 本局已记过「按数字收到」诊断的新标签（每局每标签一次）。
    be_numeric_noted: HashSet<&'static str>,
    /// 本局已记过「拼装随从」诊断的实体（至多 [`ASSEMBLE_NOTES_MAX`] 个）。
    assemble_noted: HashSet<i64>,
    /// synthesized 初始 `FULL_ENTITY` 枚举；首个真实 POWER/PLAY/TRIGGER 块开始后关闭。
    synthesized_snapshot_active: bool,
    /// 对局中重打的 `CREATE_GAME`（客户端内断线重连）。
    pending_create_game: Option<PendingCreateGame>,
    /// 待接收的 `META_DATA Meta=JOUST` 的 Info 条数（有界，防畸形日志无限吸收）。
    pending_joust_infos: i64,
    /// 探底效果内 `META_DATA Meta=HISTORY_TARGET` 待吸收的 Info 条数。
    pending_dredge_targets: i64,
    /// `META_DATA Meta=TARGET`/`HOLD_DRAWN_CARD` 待吸收的手牌增益目标 `(source_eid, source_card_id, remaining)`。
    pending_hand_buff_targets: Option<(i64, String, i64)>,
    /// DAMAGE 元数据的实际伤害量、后续目标数、整包是否只列了一个目标；跨轮询批次保留。
    pending_damage_meta: Option<(i64, i64, bool)>,
    /// 保留每位施法方最近一次确认的法伤回合，供后续抽到的法术协同牌读取。
    spell_damage_turns: IndexMap<i64, SpellDamageTurn>,
    /// 等下一条 Power 行配对护甲降量的伤害事件与受击前护甲（见 `settle_armor_damage`）；
    /// 跨轮询批次保留。
    armor_damage: Option<(PowerEvent, i64)>,
    /// 当前元数据包已计过伤害的目标，同一目标重复列出只计一次。
    damage_meta_targets: IndexSet<i64>,
    /// 战棋：各玩家最近一次 `NEXT_OPPONENT_PLAYER_ID`（玩家实体或其英雄上都有）。
    /// 本地玩家的那条是交手对手（`gameOver.oppName`、座位改名认领都只认它）；开局 Player 块里
    /// 的值到达时本地玩家往往还没解析，所以按玩家先记下、用时再按本地玩家取。
    bg_next_opp_by_pid: IndexMap<i64, i64>,
    /// 战棋酒馆座位的别名 → 该名字属于哪个大厅玩家（0 = 座位本身 / Bob 皮肤名）。
    ///
    /// 真实日志只有两个 Player 实体，酒馆座位每场战斗都被改名成交手对手的
    /// BattleTag（「Ragnaros, Tikilord」「LadyGagaFTW」…），`TAG_CHANGE Entity=<新名字>` 解析不到，
    /// 座位的 `CURRENT_PLAYER` 因此被丢弃。解析不到的名字映射到唯一的非本地玩家实体，
    /// 战斗回合里第一次出现的新名字记作交手对手的名字。
    bg_seat_alias_owner: IndexMap<String, i64>,
    /// 最近一次给交手对手认领名字的回合（每场战斗只认一次）。
    bg_seat_named_turn: i64,
    /// 进入终态区的实体 → 当时的回合数；顶层 `BLOCK_END` 时按软上限回收。
    terminal_since: IndexMap<i64, i64>,
    /// 上一次发出的 counts（按控制者 id；值未变不重发）。
    last_counts: Option<(IndexMap<i64, i64>, IndexMap<i64, i64>)>,
    /// 上一次发出的 `gameMeta` 快照键（只在 meta 变化时发）。
    last_meta_key: String,
    pending_discover: Option<PendingDiscover>,
    /// 牌库效果的选择结果紧跟在响应头之后的独立行中。
    chosen_deck_effect: Option<PendingDiscover>,
    sphere_choice: Option<PendingSphereChoice>,
    chosen_aya: Option<PendingDiscover>,
    parse_error_count: u32,
    last_parse_error: String,
    /// 「无法识别行」的累计数（不随局清零，只给测试读）。
    #[cfg(any(test, feature = "test-support"))]
    malformed_total: u64,
    /// 本行累积的事件（出口：[`PowerLogParser::handle_line_into`] 把它们追加给调用方）。
    out: Vec<PowerEvent>,
    /// 最近一次 `BLOCK_START` 的序号。**跨局不归零**（`reset_game` / `reset` 都不动它）：
    /// 客户端内重连时 tracker 不清会话，块序号若从头数会与断线前的撞号（tracker 按块序号去重）。
    block_seq: i64,
}

impl PowerLogParser {
    #[must_use]
    pub fn new() -> Self {
        Self {
            setup_phase: true,
            ..Default::default()
        }
    }

    /// 喂一行，返回该行产生的事件（按发出顺序）。只给测试用（金标的畸形行用例逐行看计数）；
    /// 生产走 [`Self::handle_line_into`]。
    #[cfg(any(test, feature = "test-support"))]
    pub fn handle_line(&mut self, raw: &str) -> Vec<PowerEvent> {
        self.dispatch_line(raw);
        std::mem::take(&mut self.out)
    }

    /// 喂一行，把事件**追加**进 `sink`（热路径用，省掉每行一次 `Vec` 分配）。
    ///
    /// 每行的事件当场全部交出，解析器没有批尾钩子：宿主的读取批次不是日志语法边界，
    /// 未读完的 `CREATE_GAME` / GameEntity 头部留在解析器里等后续行收口，再按 STEP 判定
    /// 新局或重连，分批位置不改变对局身份与历史恢复。
    pub fn handle_line_into(&mut self, raw: &str, sink: &mut Vec<PowerEvent>) {
        self.dispatch_line(raw);
        sink.append(&mut self.out);
    }

    /// 本局解析异常摘要：无法识别的行（口径见 `PowerLogParser::note_malformed`）达到
    /// [`PARSE_ERROR_ALERT_THRESHOLD`] 才给出，正常日志偶发的畸形行不打扰。
    ///
    /// 不另设「下游派发抛异常」计数：没有回调出口，下游异常回流不进解析器。
    #[must_use]
    pub fn parse_error_report(&self) -> Option<ParseErrorReport> {
        (self.parse_error_count >= PARSE_ERROR_ALERT_THRESHOLD).then(|| ParseErrorReport {
            count: self.parse_error_count,
            last: self.last_parse_error.clone(),
        })
    }

    /// 释放本局实体表并停止解析。`CREATE_GAME` 走 `reset_game`（保持 `running = true`）；
    /// Tracker 在对局结束 / 会话重置时调用本方法回收内存。
    pub fn reset(&mut self) {
        self.reset_game();
        self.running = false;
    }

    /// 观战状态的显式写入口。
    pub fn set_spectating(&mut self, on: bool) {
        self.spectating = on;
    }

    /// 冷启动追赶的观战守卫：窗口内无法确认观战状态时，本次追赶一律不记战绩。
    pub fn set_catchup_guard(&mut self, on: bool) {
        self.catchup_guard = on;
    }

    /// 清除观战标记。观战是客户端会话级状态（一次观战跨多局），对局级 reset 不清；
    /// 仅在日志会话重建（炉石重启 / 换目录）时调用。
    pub fn reset_spectating(&mut self) {
        self.set_spectating(false);
        self.catchup_guard = false;
        self.spectate_marks_at_scene = self.spectate_marks;
    }

    /// 场景切换（LoadingScreen）的观战兜底：从自己排队的界面（`SELF_QUEUE_SCENES`：
    /// 天梯 / 竞技场选牌 / 酒馆 / 冒险 / 乱斗 / 好友对战）进入 GAMEPLAY、且上次场景切换以来没有新的
    /// 「进入观战」标记时，清掉陈旧的观战标志。返回是否清了。
    ///
    /// 退出观战只认 `End Spectator Mode` 一个 token（`End Spectator Game` 只是单局结束），
    /// 仓库里却没有真实观战日志能证明它必到：好友下线 / 被踢回主界面时若只打了 `End Spectator Game`
    /// （或该行随断线丢失），本次炉石会话内自己的全部对局都会被当成观战、战绩静默不记。
    /// 「标记新不新鲜」挡住在这些界面里点开好友观战的情形（观战标记先于场景切换到达）；
    /// 连看同一好友时下一局从主界面（HUB）被拉进对局，不在兜底范围内。
    ///
    /// 冷启动追赶的守卫（`catchup_guard`，「无法确认是否在观战」，比确知在观战更弱）同样按此撤掉：
    /// 追赶期插进回放的场景切换只有晚于反扫窗口下界的才喂到这里
    /// （宿主 `Engine::feed_catchup_batches`），窗口里没有观战标记，此后的对局就是自己的。
    /// 实时路径上守卫恒为关（追赶收口时已撤），不受影响。
    pub fn on_scene_change(&mut self, prev: Option<&str>, next: &str) -> bool {
        let fresh_mark = self.spectate_marks != self.spectate_marks_at_scene;
        self.spectate_marks_at_scene = self.spectate_marks;
        let self_queued = prev.is_some_and(|p| SELF_QUEUE_SCENES.contains(&p));
        let blocked = self.spectating || self.catchup_guard;
        if next != "GAMEPLAY" || !blocked || fresh_mark || !self_queued {
            return false;
        }
        self.spectating = false;
        self.catchup_guard = false;
        true
    }

    /// 冷启动追赶收口：追赶期 LoadingScreen 先于 Power 整段回放，回放出的观战标记
    /// 一律算「旧的」，此后第一次场景切换照常走 [`PowerLogParser::on_scene_change`] 的兜底。
    pub fn settle_spectate_marks(&mut self) {
        self.spectate_marks_at_scene = self.spectate_marks;
    }

    fn emit(&mut self, ev: PowerEvent) {
        match &ev {
            PowerEvent::Zone {
                entity_id,
                controller,
                from,
                to,
                from_controller,
                identity_changed,
                synthesized_snapshot: false,
                ..
            } if to == "HAND" && (from != to || *identity_changed || from_controller.is_some()) => {
                self.note_hand_entry_during_play(*entity_id, *controller);
            }
            PowerEvent::ControlChange {
                entity_id,
                to_controller,
                zone,
                ..
            }
            | PowerEvent::Reveal {
                entity_id,
                controller: to_controller,
                zone,
                identity_changed: Some(true),
                ..
            } if zone == "HAND" => {
                self.note_hand_entry_during_play(*entity_id, *to_controller);
            }
            _ => {}
        }
        self.out.push(ev);
    }

    /// 延迟发布的打出事件晚于法术将新手牌置入手中到达追踪器时，把这些新入手牌关联到当时打开的打出帧。
    fn note_hand_entry_during_play(&mut self, id: i64, controller: i64) {
        if controller <= 0 || self.is_bg() || self.in_game_reset() {
            return;
        }
        for frame in self.play_stack.iter_mut().filter(|frame| {
            frame.block_type == BlockType::Play
                && frame.actor_controller == controller
                && frame.entity_id != id
                && !frame.payment_published
        }) {
            let entries = &mut frame.card_mut().hand_entries_during_play;
            if !entries.contains(&id) {
                entries.push(id);
            }
        }
    }

    /// 记一行「无法识别」：解析器不抛异常，
    /// 在「已知前缀命中、结构正则失配」处计数——客户端改版微调行格式时，这正是
    /// 解析器静默丢行的地方。超 [`PARSE_ERROR_ALERT_THRESHOLD`] 进 `hs.logIngestError`。
    fn note_malformed(&mut self, what: &str, line: &str) {
        self.parse_error_count = self.parse_error_count.saturating_add(1);
        #[cfg(any(test, feature = "test-support"))]
        {
            self.malformed_total = self.malformed_total.saturating_add(1);
        }
        let snippet: String = line.chars().take(80).collect();
        self.last_parse_error = format!("{what}: {snippet}");
    }

    /// 自解析器建立以来的「无法识别行」总数（本局计数随 `reset_game` 清零）。
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn malformed_lines_total(&self) -> u64 {
        self.malformed_total
    }

    /* -------------------------------------------------- 行分流 */

    /// 压入新块帧并同步维护 `game_reset_depth`。
    fn push_play_frame(&mut self, frame: PlayFrame) {
        if frame.block_type == BlockType::GameReset {
            self.game_reset_depth += 1;
        }
        self.play_stack.push(frame);
    }

    /// 弹出栈顶块帧并同步维护 `game_reset_depth`。
    fn pop_play_frame(&mut self) -> Option<PlayFrame> {
        let frame = self.play_stack.pop()?;
        if frame.block_type == BlockType::GameReset {
            self.game_reset_depth = self.game_reset_depth.saturating_sub(1);
        }
        Some(frame)
    }

    /// 栈深超限时驱逐最外层块帧、作废其句柄并同步 `game_reset_depth`。
    fn evict_oldest_play_frame(&mut self) {
        if self.play_stack.is_empty() {
            return;
        }
        let evicted = self.play_stack.remove(0);
        if evicted.block_type == BlockType::GameReset {
            self.game_reset_depth = self.game_reset_depth.saturating_sub(1);
        }
        evicted.abandon();
    }

    /// 清空全部块帧、作废未封口句柄并归零 `game_reset_depth`。
    fn drain_play_stack(&mut self) {
        for frame in self.play_stack.drain(..) {
            frame.abandon();
        }
        self.game_reset_depth = 0;
    }

    /// 当前是否处于任一 `GAME_RESET` 块内部（O(1)）。
    #[inline]
    fn in_game_reset(&self) -> bool {
        self.game_reset_depth > 0
    }

    /// 统一读取实体的 `CREATOR` 标签整数值（数值写法 `313` 已在入口归一化，见 AR-07）。
    #[inline]
    pub(super) fn tag_creator_int(&self, id: i64) -> i64 {
        self.tag_int(id, "CREATOR")
    }

    fn dispatch_line(&mut self, raw: &str) {
        self.dispatch_payload(raw);
        for option in std::mem::take(&mut self.assembly_refs_to_publish) {
            if !self.is_entity_definition(option) {
                self.publish_pending_assembly(option);
            }
        }
    }

    fn dispatch_payload(&mut self, raw: &str) {
        // BOM 容错：解码出口（logWatcher）已统一剥除，这里兜底防止首行被行首锚定丢掉
        let raw = raw.strip_prefix('\u{feff}').unwrap_or(raw);
        let Some((log_time, rest)) = super::time::split_log_line(raw) else {
            return;
        };
        // 快速路径：PowerTaskList 行约占一半，只解析 GameState 一路。
        // 换通道时收口待定的 CREATE_GAME 和重连快照的最后一条实体定义。
        if rest.starts_with("PowerTaskList.") {
            if self.pending_create_game.is_some() {
                self.settle_pending_create_game();
            }
            if self.synthesized_snapshot_active && self.pending_entity.is_some() {
                self.close_pending();
            }
            return;
        }

        // 观战标记：无 GameState 前缀的独立行（HDT 同款识别）。观战局战绩不可信。
        // token 按 HearthSim hslog：`Begin Spectating 1st/2nd player` /
        // `Start Spectator Game` 进入，`End Spectator Mode` 退出；`End Spectator Game` 只是
        // 单局结束——连看同一好友时下一局只打 `Start Spectator Game`，按子串把它当退出会让
        // 第 2 局起的被观战对局落成自己的战绩
        if rest.starts_with("====") {
            if rest.contains("Begin Spectat") || rest.contains("Start Spectator") {
                self.spectating = true;
                self.spectate_marks = self.spectate_marks.wrapping_add(1);
            } else if rest.contains("End Spectator Mode") {
                self.spectating = false;
            }
            return;
        }

        // 热路径：先粗筛再上正则，避免每行都跑两条完整匹配
        if rest.starts_with("GameState.DebugPrintPower()") {
            if let Some(payload) = power_payload(rest) {
                self.expire_spell_targets();
                self.handle_power(payload, Some(log_time));
            } else {
                self.note_malformed("unrecognized DebugPrintPower line", rest);
            }
            return;
        }
        // 待定的 CREATE_GAME 块只由 Power 行续写；换到别的通道即说明该块已结束
        if self.pending_create_game.is_some() {
            self.settle_pending_create_game();
        }
        if rest.starts_with("GameState.DebugPrintGame()") {
            // 快照末尾可能是刚入手的匿名牌。客户端停在思考阶段时没有下一条 Power 行。
            if self.synthesized_snapshot_active && self.pending_entity.is_some() {
                self.close_pending();
            }
            if let Some(caps) = RE_GAME_INFO.captures(rest) {
                self.handle_game_info(caps.get(1).map_or("", |m| m.as_str()).trim());
            } else {
                self.note_malformed("unrecognized DebugPrintGame line", rest);
            }
            return;
        }
        if rest.starts_with("GameState.DebugPrintEntityChoices()") {
            self.handle_entity_choices(rest);
            return;
        }
        if let Some(payload) = rest.strip_prefix("GameState.DebugPrintOptions() - ") {
            if !self.is_bg() {
                self.observe_hand_options(payload);
            }
            return;
        }
        if let Some(payload) = rest.strip_prefix("GameState.SendChoices() - ") {
            self.handle_local_mulligan_submit(payload);
            return;
        }
        if rest.starts_with("GameState.DebugPrintEntitiesChosen()") {
            self.handle_entities_chosen(rest);
        }
    }

    /* -------------------------------------------------- 发现 / 三选 */

    fn observe_hand_options(&mut self, line: &str) {
        let indent = line.len() - line.trim_start().len();
        let line = line.trim_start();
        if line.starts_with("id=") {
            self.expire_spell_targets();
            self.hand_options.clear();
            self.option_parent = None;
        } else if line.starts_with("option ") {
            let hand = line
                .split_once(" type=POWER mainEntity=")
                .and_then(|(_, rest)| rest.split_once(" error="))
                .filter(|(actor, _)| !actor.starts_with('[') || actor.contains(" zone=HAND "))
                .and_then(|(actor, _)| Self::ref_entity_id(actor))
                .filter(|&id| self.tag_of(id, "ZONE") == Some("HAND"));
            self.option_parent = hand.filter(|&id| self.tag_of(id, "CHOOSE_ONE") == Some("1"));
            self.option_spell = hand
                .filter(|&id| {
                    self.option_parent.is_none() && self.tag_of(id, "CARDTYPE") == Some("SPELL")
                })
                .map(|id| (id, indent));
        } else if let Some(row) = line.strip_prefix("target ") {
            let Some((spell, owner_indent)) = self.option_spell else {
                return;
            };
            if indent <= owner_indent && (indent != 0 || owner_indent != 0) {
                return;
            }
            let Some((_, rest)) = row.split_once(" entity=") else {
                return;
            };
            let Some((reference, error)) = rest.rsplit_once(" error=") else {
                return;
            };
            if reference.starts_with('[')
                && reference
                    .split_once(" cardId=")
                    .and_then(|(_, field)| field.split([' ', ']']).next())
                    .is_some_and(|face| {
                        !face.is_empty()
                            && crate::card_id::strip_set_prefix(face) != crate::card_id::MYRMIDON
                    })
            {
                return;
            }
            let Some(target) = Self::ref_entity_id(reference) else {
                return;
            };
            if crate::card_id::strip_set_prefix(self.card_id_str(target))
                != crate::card_id::MYRMIDON
                || self.tag_of(target, "ZONE") != Some("PLAY")
                || self.controller_of(target) == 0
                || self.controller_of(target)
                    != self.controller_of(self.option_parent.unwrap_or(spell))
            {
                return;
            }
            let Some(code) = error.split_ascii_whitespace().next() else {
                return;
            };
            if code == "NONE" || code.starts_with("REQ_") {
                self.published_spell_targets = true;
                self.emit(PowerEvent::SpellTargetOption {
                    spell,
                    target,
                    allowed: code == "NONE",
                });
            }
        } else if line.starts_with("subOption ") && self.option_parent.is_none() {
            self.option_spell = None;
        } else if let (Some(parent), Some(option)) =
            (self.option_parent, line.strip_prefix("subOption "))
        {
            self.option_spell = None;
            let Some((index, rest)) = option.split_once(" entity=") else {
                return;
            };
            let Some((reference, error)) = rest.rsplit_once(" error=") else {
                return;
            };
            let Some(child) = Self::ref_entity_id(reference) else {
                return;
            };
            if let Ok(index) = index.parse::<u8>() {
                let source = self.card_id_str(parent);
                let face = self.card_id_str(child);
                if !source.is_empty() && !face.is_empty() {
                    let published = PublishedOption {
                        source: source.into(),
                        child,
                        face: face.into(),
                    };
                    self.hand_options.insert((parent, index), published);
                }
                let owner = self.controller_of(parent);
                if owner > 0
                    && self.tag_of(parent, "CARDTYPE") == Some("SPELL")
                    && self.entities.iter().any(|(&entity, state)| {
                        crate::card_id::strip_set_prefix(&state.card_id) == crate::card_id::MYRMIDON
                            && self.tag_of(entity, "ZONE") == Some("PLAY")
                            && self.controller_of(entity) == owner
                    })
                {
                    // A blank cardId in the current public reference does not name this face.
                    let face = reference
                        .split_once(" cardId=")
                        .and_then(|(_, tail)| tail.split([' ', ']']).next())
                        .unwrap_or_else(|| self.card_id_str(child))
                        .to_owned();
                    self.published_spell_targets = true;
                    self.emit(PowerEvent::SpellTargetBranch {
                        spell: parent,
                        child,
                        card_id: face,
                    });
                    if error.split_ascii_whitespace().next() == Some("NONE") {
                        self.option_spell = Some((child, indent));
                    }
                }
            }
        }
    }

    fn expire_spell_targets(&mut self) {
        self.option_spell = None;
        self.option_parent = None;
        if std::mem::take(&mut self.published_spell_targets) {
            self.emit(PowerEvent::SpellTargetOptionsExpired);
        }
    }

    /* -------------------------------------------------- CREATE_GAME 定夺 */

    /* -------------------------------------------------- 玩家引用 */

    /* -------------------------------------------------- 实体表 */

    /* -------------------------------------------------- counts 增量缓存 */

    /* -------------------------------------------------- 实体回收 */

    fn is_bg(&self) -> bool {
        is_battlegrounds_type(self.meta.game_type.as_deref())
    }
}

/* ------------------------------------------------------------ Power 行状态机 */

impl PowerLogParser {
    fn handle_power(&mut self, payload: &str, log_time: Option<&str>) {
        let t = payload.trim();
        if t.is_empty() {
            return;
        }
        self.settle_armor_damage(t);
        // 只接受紧跟在同一组件的单目标 META_DATA 后面的 Info[0]。
        if self
            .play_stack
            .last_mut()
            .and_then(PlayFrame::card_opt_mut)
            .is_some_and(|card| std::mem::take(&mut card.perjury_target_pending))
        {
            self.note_perjury_target(t);
        }
        let log_time_owned = || log_time.filter(|s| !s.is_empty()).map(str::to_owned);

        if t == "CREATE_GAME" {
            // 重打 CREATE_GAME + 全量实体快照 = 断线重连。是不是重连只看 GameEntity 头部的 STEP，
            // 先缓存该块再定夺。**不看 `running`**：断线后客户端先退回
            // 主界面，tracker 离场时已经 `reset()` 过解析器（running=false），重连快照照样要认出来。
            if self.pending_create_game.is_some() {
                // 连着两行 CREATE_GAME（畸形日志）：前一块按已有内容先定夺，不静默吞掉
                self.settle_pending_create_game();
            }
            self.pending_create_game = Some(PendingCreateGame {
                log_time: log_time_owned(),
                lines: Vec::new(),
            });
            return;
        }
        if self.pending_create_game.is_some() {
            // GameEntity 定义行与它的 tag= 续行属于待定块；其余行标志该块结束
            if t.starts_with("GameEntity") || t.starts_with("tag=") {
                if let Some(p) = self.pending_create_game.as_mut() {
                    p.lines.push(t.to_owned());
                }
                return;
            }
            self.settle_pending_create_game();
            // 不 return：本行继续按常规解析
        }
        if !self.running {
            // 崩溃重连：新会话目录的 Power.log 没有 CREATE_GAME，直接以完整实体快照续写。
            // GameEntity 定义行只出现在每局快照头部，据此合成一次伪对局开始接管快照；
            // 该局战绩不可信（synthesizedStart → gameOver.localResolved=false）。
            if !RE_GAME_ENTITY.is_match(t) {
                return;
            }
            self.reset_game();
            self.running = true;
            self.synthesized_start = true;
            self.synthesized_snapshot_active = true;
            self.emit(PowerEvent::GameStart {
                synthesized: Some(true),
                reconnect: None,
                log_time: log_time_owned(),
            });
            // 不 return：本行继续按 GameEntity 定义解析
        }

        if self.handle_deck_shuffle(t) {
            return;
        }
        // 按前缀分流，避免每行依次跑一串正则（TAG_CHANGE 是热路径）。
        // 注意：前缀命中但内层正则失配时不 return，**落到**下面的 META_DATA 段继续往下分流。
        if t.starts_with("tag=") {
            if let Some(m) = RE_TAG.captures(t) {
                if let Some((def_id, is_create)) =
                    self.pending_entity.as_ref().map(|d| (d.id, d.is_create))
                {
                    self.ensure_entity(def_id);
                    self.apply_tag(def_id, &m[1], &m[2], is_create, TagSource::Log(log_time));
                }
                return;
            }
        } else if t.starts_with("GameEntity") {
            if let Some(m) = RE_GAME_ENTITY.captures(t) {
                self.close_pending();
                let id = js_parse_int(&m[1]).unwrap_or(0);
                self.game_entity_id = id;
                self.ensure_entity(id);
                self.pending_entity = Some(PendingEntityDefinition {
                    id,
                    ..Default::default()
                });
                return;
            }
        } else if t.starts_with("Player ") {
            if let Some(m) = RE_PLAYER_ENTITY.captures(t) {
                self.close_pending();
                let entity_id = js_parse_int(&m[1]).unwrap_or(0);
                let player_id = js_parse_int(&m[2]).unwrap_or(0);
                self.ensure_entity(entity_id);
                match self.players.get_mut(&player_id) {
                    Some(slot) => slot.entity_id = entity_id,
                    None => {
                        self.players.insert(
                            player_id,
                            PlayerSlot {
                                player_id,
                                entity_id,
                                name: None,
                                name_from_game_info: false,
                            },
                        );
                    }
                }
                self.pending_entity = Some(PendingEntityDefinition {
                    id: entity_id,
                    zero_fill: self.live_definitions,
                    ..Default::default()
                });
                return;
            }
        } else if t.starts_with("FULL_ENTITY - Creating") {
            if let Some(m) = RE_FULL_CREATE.captures(t) {
                let id = js_parse_int(&m[1]).unwrap_or(0);
                self.open_entity_creation(id, &m[2]);
                return;
            }
        } else if t.starts_with("FULL_ENTITY - Updating")
            || t.starts_with("SHOW_ENTITY")
            || t.starts_with("CHANGE_ENTITY")
            || t.starts_with("TRANSFORMING_ENTITY")
        {
            let caps = RE_FULL_UPDATE
                .captures(t)
                .or_else(|| RE_SHOW.captures(t))
                .or_else(|| RE_CHANGE.captures(t))
                .or_else(|| RE_TRANSFORM.captures(t));
            if let Some(m) = caps {
                let transforming = t.starts_with("TRANSFORMING_ENTITY");
                let changes_identity = transforming || t.starts_with("CHANGE_ENTITY");
                let reference = strip_entity_prefix(&m[1]);
                let card_id = &m[2];
                if t.starts_with("FULL_ENTITY - Updating") && !card_id.is_empty() {
                    if let Some(id) =
                        Self::ref_entity_id(reference).filter(|&id| self.is_new_rewound_entity(id))
                    {
                        self.open_entity_creation(id, card_id);
                        return;
                    }
                }
                self.open_entity_update(reference, card_id, changes_identity, !transforming);
                return;
            }
        } else if t.starts_with("HIDE_ENTITY") {
            if let Some(m) = RE_HIDE.captures(t) {
                self.close_pending();
                self.handle_hide_entity(&m[1], &m[2], &m[3], log_time);
                return;
            }
        } else if t.starts_with("TAG_CHANGE") {
            if let Some(m) = RE_TAG_CHANGE.captures(t) {
                self.close_pending();
                let (reference, tag, value) = (&m[1], &m[2], &m[3]);
                if tag == "PLAYSTATE" {
                    self.handle_play_state(reference, value);
                }
                if let Some(id) = self.resolve_ref(reference) {
                    if tag == "ZONE"
                        && matches!(value, "PLAY" | "GRAVEYARD")
                        && self.entities.get(&id).is_some_and(|e| e.concealed_face)
                        && self.tag_of(id, "SECRET") != Some("1")
                        && self.tag_of(id, "ZONE") == Some("HAND")
                    {
                        if let Some(face) = RE_REF_BRACKET_CARD
                            .captures(reference)
                            .and_then(|m| m.get(1))
                            .map(|m| m.as_str())
                            .filter(|face| !face.is_empty())
                        {
                            if let Some(entity) = self.entity_mut(id) {
                                entity.card_id = face.to_owned();
                                entity.concealed_face = false;
                            }
                        }
                    }
                    if tag == "BACON_CURRENT_COMBAT_PLAYER_ID" && Some(id) == self.bg_seat_entity()
                    {
                        self.note_bg_combat_player_alias(reference, value);
                    }
                    self.apply_tag(id, tag, value, false, TagSource::Log(log_time));
                }
                return;
            }
        } else if t.starts_with("BLOCK_START") {
            if let Some(m) = RE_BLOCK_START.captures(t) {
                self.handle_block_start(t, &m[1], strip_entity_prefix(&m[2]));
                return;
            }
        } else if t == "BLOCK_END" {
            self.handle_block_end();
            return;
        }
        if self.handle_meta_line(t) {
            return;
        }
        if self.handle_sub_spell_line(t) {
            return;
        }

        // 结构性前缀命中、内层正则却失配（上面各分支都没 return）：Rust 口径的「无法识别行」
        if STRUCTURAL_POWER_PREFIXES.iter().any(|p| t.starts_with(p)) {
            self.note_malformed("unrecognized power line", t);
        }
        // 其他行（特效的 `Source = …` / 畸形前缀）：关闭当前实体定义块
        self.close_pending();
        // RESET_GAME（PowerType 10）：只发回溯标记（⏳ 真实日志）；撤销状态只认带动作来源的
        // GAME_RESET 块（`restore_action`）
        if t == "RESET_GAME" || t.starts_with("RESET_GAME ") {
            self.live_definitions = false;
            self.emit(PowerEvent::Rewind {
                source: "RESET_GAME".to_owned(),
            });
        }
    }

    /* -------------------------------------------------- DebugPrintGame */
}

/* ------------------------------------------------------------ 标签应用 */

/* ------------------------------------------------------------ 事件发出 */

#[derive(Clone, Debug)]
struct PublishedHero {
    entity_id: i64,
    card_id: String,
    class: Option<&'static str>,
    starting: bool,
}

impl PowerLogParser {
    fn scrub_concealed_opp_hand_tags(entity: &mut HsEntity, include_card_type: bool) {
        entity.concealed_face = true;
        entity.card_id.clear();
        if include_card_type {
            for tag in ["CARDTYPE", "RARITY"] {
                entity.tags.shift_remove(tag);
            }
        }
        for leaked in [
            "COST",
            "ATK",
            "HEALTH",
            "DURABILITY",
            "PREMIUM",
            "IMMOLATING",
            "IMMOLATESTAGE",
            "SUPPRESS_IMMOLATE_VISUAL_FOR_OPPONENT",
        ] {
            entity.tags.shift_remove(leaked);
        }
        entity
            .tags
            .retain(|k, _| !crate::markers::is_entity_keyword(k));
    }

    fn public_control_change_card_id(
        &self,
        id: i64,
        to_controller: i64,
        revealed_by_block: bool,
    ) -> String {
        // R17.18-01：牌库内未经本块显式揭示且无 `REVEALED=1` 的换控（含明牌洗入的瘟疫/炸弹与拼点已见牌）
        // 均屏蔽缓存卡面，确保 `tags.rs` 与 `game_over.rs` 统一置 `hidden_in_deck = true`。
        let hide = !self.is_bg()
            && self.tag_by_alias(id, &["REVEALED", "410"]) != Some("1")
            && self.entities.get(&id).is_some_and(|e| {
                e.hidden_in_deck
                    || (!revealed_by_block && self.tag_of(id, "ZONE") == Some("DECK"))
                    || (e.concealed_face
                        && (self.local_player_id <= 0 || to_controller != self.local_player_id))
            });
        if hide {
            String::new()
        } else {
            self.card_id_of(id)
        }
    }

    fn handle_hide_entity(
        &mut self,
        reference: &str,
        tag: &str,
        value: &str,
        log_time: Option<&str>,
    ) {
        let Some(id) = self.resolve_ref(reference) else {
            return;
        };
        let is_bg = self.is_bg();
        if let Some(entity) = self.entity_mut(id) {
            entity.tags.shift_remove("REVEALED");
            entity.tags.shift_remove("410");
            if tag == "ZONE" && value == "DECK" {
                entity.hidden_in_deck = true;
                if !is_bg {
                    entity.tags.shift_remove("COST");
                }
            }
        }
        if tag == "ZONE" && value == "DECK" && !self.is_bg() {
            self.pending_cost_reads.shift_remove(&id);
        }
        if tag == "ZONE" && value == "HAND" && !self.is_bg() {
            let controller = self.tag_int(id, "CONTROLLER");
            let is_opp =
                self.local_player_id > 0 && controller > 0 && controller != self.local_player_id;
            if is_opp {
                if let Some(entity) = self.entity_mut(id) {
                    Self::scrub_concealed_opp_hand_tags(entity, false);
                }
                self.emit(PowerEvent::EntityTag {
                    pending_one_mana_cancelled: false,
                    pending_two_mana_cancelled: false,
                    cached_cost: false,
                    whispers_cost_blocks: Vec::new(),
                    entity_id: id,
                    controller,
                    card_id: String::new(),
                    tag: "REVEALED".to_owned(),
                    value: 0,
                    card_type: self.tag_opt(id, "CARDTYPE"),
                    zone: Some("HAND".to_owned()),
                });
            }
        }
        self.apply_tag(id, tag, value, false, TagSource::Log(log_time));
    }

    fn emit_hero(&mut self, player_id: i64, hero_entity_id: i64, hero_card_id: &str) {
        let previous = self.hero_emitted.get(&player_id);
        if previous.is_some()
            && (self.is_bg() || self.current_hero_by_pid.get(&player_id) != Some(&hero_entity_id))
        {
            return;
        }
        // 英雄实体自己的 CLASS 标签：卡库还没收录的新英雄皮肤靠它定职业。
        // NEUTRAL（战棋英雄）不转发——与「没有这个标签」同义
        let card_class = self
            .tag_by_alias(hero_entity_id, &CLASS_ALIASES)
            .and_then(crate::cards_db::card_class_code)
            .and_then(crate::cards_db::card_class_name)
            .filter(|name| *name != "NEUTRAL");
        let same_face =
            |hero: &PublishedHero| hero.entity_id == hero_entity_id && hero.card_id == hero_card_id;
        if previous.is_some_and(|hero| same_face(hero) && hero.class == card_class) {
            return;
        }
        // A delayed first CLASS tag on the original portrait completes the
        // starting hero used by match records, even for an unknown skin.
        let completes_start = previous.is_some_and(|hero| {
            hero.starting && same_face(hero) && hero.class.is_none() && card_class.is_some()
        });
        let was_faction_hero =
            previous.is_some_and(|hero| crate::card_id::starcraft_hero(&hero.card_id).is_some());
        let changed = (previous.is_some() && !completes_start)
            || (!self.is_bg() && self.resumed_from_snapshot);
        let hero_card_id = hero_card_id.to_owned();
        self.hero_emitted.insert(
            player_id,
            PublishedHero {
                entity_id: hero_entity_id,
                card_id: hero_card_id.clone(),
                class: card_class,
                starting: !changed,
            },
        );
        // CardDefs 256589 KEEP_HERO_CLASS=1. The live tag also covers new cards.
        let keeps_class = self
            .tag_by_alias(hero_entity_id, &["KEEP_HERO_CLASS", "3382"])
            .map_or_else(
                || {
                    matches!(
                        crate::card_id::strip_set_prefix(&hero_card_id),
                        "CATA_190h" | "SC_004" | "SC_400" | "SC_754" | "WW_0700"
                    )
                },
                |value| value == "1",
            );
        let keep_prior_class = keeps_class && (!self.resumed_from_snapshot || card_class.is_none());
        if changed
            && keep_prior_class
            && !was_faction_hero
            && crate::card_id::starcraft_hero(&hero_card_id).is_none()
        {
            return;
        }
        let card_class = card_class.map(str::to_owned);
        self.emit(if changed {
            PowerEvent::CurrentHero {
                keep_prior_class,
                player_id,
                hero_card_id,
                card_class,
            }
        } else {
            PowerEvent::Hero {
                player_id,
                hero_card_id,
                card_class,
            }
        });
    }

    fn emit_turn(&mut self) {
        self.emit(PowerEvent::Turn {
            turn: self.last_turn,
            current_player_id: self.current_player_id,
        });
    }

    /// 以规范名转发实体标签（日志里可能是数值写法，tracker 只认名字）。
    /// The first Zone keeps its observed payment even if a later tag increases the frame total.
    /// Before that Zone exists, a provisional total of two can still receive a payer cancellation.
    fn pending_mana_payment(&self, frame: &PlayFrame, target: i64) -> bool {
        if frame.payment_published {
            return false;
        }
        match frame.first_zone_payment {
            Some(payment) => payment == Some(target),
            None => frame.payment.is_some_and(|(_, _, amount)| amount == target),
        }
    }

    fn latest_mana_payment_candidate(&self, payer: i64, target: i64) -> Option<(u64, i64, bool)> {
        let mut latest = if target == 1 {
            self.last_one_mana_payment.get(&payer).copied()
        } else {
            self.last_two_mana_payment.get(&payer).copied()
        };
        for frame in &self.play_stack {
            let Some(order) = (if target == 1 {
                frame.one_mana_payment_order
            } else {
                frame.payment_order
            }) else {
                continue;
            };
            if frame.payment.is_some_and(|(_, entity, _)| entity == payer)
                && self.pending_mana_payment(frame, target)
                && latest.is_none_or(|last| order > last.0)
            {
                latest = Some((order, frame.seq, frame.payment_cancelled));
            }
        }
        latest
    }

    fn apply_pending_mana_cancel_for(
        &mut self,
        payer: i64,
        target: i64,
        latest: (u64, i64, bool),
    ) -> bool {
        let (order, seq, cancelled_pending) = latest;
        // A consumed target stays a barrier rather than falling back to an older payment.
        if cancelled_pending {
            return true;
        }
        let Some(at) = self.play_stack.iter().position(|frame| frame.seq == seq) else {
            return false;
        };
        if !self.pending_mana_payment(&self.play_stack[at], target) {
            return false;
        }
        self.play_stack[at].payment_cancelled = true;
        for pending in &mut self.pending_play_zones {
            let ctx = &mut pending.observed.block_ctx;
            if pending.block_seq == seq
                && ctx.play_payment == Some(target)
                && ctx.play_payment_order.map(NonZeroU64::get) == Some(order)
            {
                ctx.play_payer_cancelled = true;
            }
        }
        if target == 1 {
            self.last_one_mana_payment.insert(payer, (order, seq, true));
        } else {
            self.last_two_mana_payment.insert(payer, (order, seq, true));
        }
        true
    }

    /// Select at most one still-applicable pending payment across the 1-mana and 2-mana channels
    /// by comparing their unified monotonic payment order (never double-cancelling both channels).
    fn note_pending_mana_cancels(&mut self, payer: i64, tag: &str, value: &str) -> (bool, bool) {
        if self.is_bg() || tag != "COUNTER" || strict_int(value).is_none_or(|n| n <= 0) {
            return (false, false);
        }
        let c1 = self.latest_mana_payment_candidate(payer, 1);
        let c2 = self.latest_mana_payment_candidate(payer, 2);
        match (c1, c2) {
            (Some(l1), Some(l2)) if l1.0 > l2.0 => {
                (self.apply_pending_mana_cancel_for(payer, 1, l1), false)
            }
            (Some(_), Some(l2)) => (false, self.apply_pending_mana_cancel_for(payer, 2, l2)),
            (Some(l1), None) => (self.apply_pending_mana_cancel_for(payer, 1, l1), false),
            (None, Some(l2)) => (false, self.apply_pending_mana_cancel_for(payer, 2, l2)),
            (None, None) => (false, false),
        }
    }

    /* -------------------------------------------------- 定义块收尾 */

    /* -------------------------------------------------- 对局结束 */

    /* -------------------------------------------------- 局内状态复位 */
}

#[cfg(test)]
#[path = "power_tests.rs"]
mod tests;
